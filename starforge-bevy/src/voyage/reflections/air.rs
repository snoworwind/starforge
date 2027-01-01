//! Broad atmospheric features seen by the environment cube and the
//! pressure pane. Keep the horizon, depressed sky and colour order in
//! sync with scattering.wesl; direct specular remains a separate lobe.
use super::*;

fn ramp(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

fn twilight(base: Vec3, elevation: f32, mu: f32, cosine: f32, density: f32, light: f32) -> Vec3 {
    if !(-0.22..0.28).contains(&mu) || elevation <= 0. {
        return base;
    }
    let window = ramp(-0.18, -0.05, mu) * (1. - ramp(-0.028, 0.066, mu));
    let weight = window * ramp(0.26, 0.98, -cosine) * density * ramp(0., 0.065, elevation);
    let mut sky = base;
    if weight > 0. {
        let arc = (elevation - 0.082 - 1.18 * (-mu).max(0.)) / 0.079;
        let edge = 1. - ramp(-mu - 0.057, -mu + 0.054, elevation);
        sky = sky.lerp(Vec3::new(0.056, 0.116, 0.26) * light, edge * weight * 0.88);
        sky = sky.lerp(
            Vec3::new(0.68, 0.29, 0.32) * light,
            (-arc * arc).exp() * weight * 0.57,
        );
    }
    let dusk = ramp(-0.22, -0.035, mu) * (1. - ramp(0.044, 0.28, mu));
    let weight = dusk * ramp(-0.48, 0.98, cosine) * density * ramp(0., 0.029, elevation);
    if weight > 0. {
        let path = 1. / (0.041 + 0.56 * (elevation + mu.max(0.)));
        let amber = Vec3::new(1., (-0.084 * path).exp(), (-0.22 * path).exp());
        sky *= Vec3::ONE.lerp(amber, 0.68 * weight);
        let z = (elevation - 0.21 + 0.48 * mu) / 0.135;
        let violet = (-z * z).exp() * (1. - ramp(0., 0.14, mu));
        let secondary = Vec3::new(0.142, 0.042, 0.198) * violet;
        sky += (amber * ((-6.4 * elevation).exp() * 1.36) + secondary) * (weight * light);
    }
    sky
}

impl Probe {
    pub(super) fn skylight(&self, ray: Vec3, cosine: f32) -> Vec3 {
        let Some(atmosphere) = sky::atmosphere(self.body) else {
            return Vec3::ZERO;
        };
        let horizon = self.haze(cosine.max(0.));
        let height = self.altitude.max(0.);
        let scale = atmosphere.scale;
        let distant = ramp(0.6, 3.8, height / scale);
        // The local column already contains density at the eye. Only
        // scale the inexpensive orbital approximation by that density.
        let orbital = self.zenith.lerp(horizon, (1. - ray.y.max(0.)).powi(4)) * self.air;
        if distant >= 1. {
            return orbital;
        }
        let radius = nav::BODIES[self.body].radius as f32;
        let r = radius + height;
        let column = atmosphere.ray_column(radius, height, ray);
        let shift = 0.68 * column * scale / r;
        let mu = self.sun.y + (cosine - ray.y * self.sun.y) * shift;
        let lift = (2. * (height + 0.72 * scale) / radius).sqrt();
        let day = ramp(-0.206, 0.085, mu + 0.56 * lift).powi(2);
        let direct = day * (0.05 + 0.95 * self.eclipse);
        let scatter = (Vec3::ONE - (-atmosphere.extinction * column).exp())
            / (Vec3::ONE - (-atmosphere.extinction).exp());
        let molecular = atmosphere.zenith
            * (1.55 * scatter / (1. + 0.55 * scatter))
            * ((0.73 + 0.27 * cosine * cosine) * direct);
        let night = Vec3::new(0.0008, 0.0017, 0.0045) * (1. - day) * column.min(1.);
        let path = (-0.153 * column * column / (column + 1.5)).exp();
        let mut air = horizon.lerp(molecular + night, path);
        if self.body == 2 {
            let elevation = ray.y + (height * (r + radius)).sqrt() / r;
            air = twilight(air, elevation, self.sun.y, cosine, self.air, direct);
        }
        let gap = (2. - 2. * cosine).max(0.).sqrt();
        let dusk = (-(mu + 0.32 * lift).abs() * 11.).exp();
        let tint = if self.body == 4 {
            Vec3::new(0.23, 0.52, 1.)
        } else {
            Vec3::new(1., 0.258, 0.054)
        };
        let beam = Vec3::new(1., 0.92, 0.78).lerp(tint, dusk);
        air += beam
            * ((0.34 * (-4.6 * gap).exp() * column.min(1.)
                + 0.76 * (-height / (scale * 0.34) - 10.8 * gap).exp())
                * direct);
        air.lerp(orbital, distant)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn afterglow_stays_above_the_shadow_and_on_the_correct_side() {
        let original = Vec3::splat(0.3);
        let sky = |y, c| twilight(original, y, -0.05, c, 1., 1.);
        let arc = sky(0.141, -1.);
        assert!(arc.x > arc.z && arc.x > arc.y);
        let shadow = sky(0.05, -1.);
        assert!(shadow.z > shadow.x);
        assert_eq!(sky(0., -1.), original);
        assert!(sky(0.06, 1.).x > sky(0.06, 1.).z);
        for mu in [-1., -0.3, 0.4, 1.] {
            assert_eq!(twilight(original, 0.141, mu, 1., 1., 1.), original);
        }
        assert_eq!(twilight(original, 0.141, -0.05, -1., 0., 1.), original);
    }

    #[test]
    fn climbing_one_scale_height_does_not_apply_zenith_extinction_twice() {
        let mut p = Position::anchor(2);
        let blue = |p: Position| {
            let mut a = Probe::new(p, 0.);
            a.sun = Vec3::X;
            a.eclipse = 1.;
            a.horizon = Vec3::ZERO;
            a.zenith = Vec3::new(0.034, 0.183, 0.521);
            a.radiance(Vec3::Y).z
        };
        p.altitude = 0.;
        let low = blue(p);
        p.altitude = 8400.;
        let ratio = blue(p) / low;
        assert!((0.38..0.65).contains(&ratio), "{ratio}");
    }

    #[test]
    fn no_negative_or_singular_scattered_light_over_the_rim() {
        for body in [0, 1, 2, 3, 4, 6] {
            let mut p = Position::anchor(body);
            for h in [0., 10., 3800., 15500., 54000., 123000.] {
                p.altitude = h;
                let mut probe = Probe::new(p, 0.);
                for y in [-0.2, -0.04, 0., 0.06, 0.9] {
                    probe.sun = Vec3::new(0., y, -(1. - y * y).sqrt());
                    for i in -20..=100 {
                        let v = i as f32 * 0.01;
                        let ray = Vec3::new(0., v, (1. - v * v).max(0.).sqrt());
                        let c = probe.skylight(ray, ray.dot(probe.sun));
                        assert!(c.is_finite() && c.min_element() >= 0. && c.max_element() < 5.);
                        if ![1, 2, 4].contains(&body) {
                            assert_eq!(c, Vec3::ZERO);
                        }
                    }
                }
            }
        }
    }
}
