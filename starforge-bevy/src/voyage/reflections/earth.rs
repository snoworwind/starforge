//! Orbital Earth radiance for the environment cube and pressure window.
//! Integrate broad slopes and the aerial path, omitting individual waves.
use super::weather::{Veil, smooth};
use super::*;

fn fresnel(cosine: f32) -> f32 {
    const IOR: f32 = 1.334;
    let c = cosine.clamp(0., 1.);
    let t = (IOR * IOR - 1. + c * c).sqrt();
    let r = (t - c) / (t + c);
    let p = (IOR * IOR * c - t) / (IOR * IOR * c + t);
    0.5 * (r * r + p * p)
}

// Cox–Munk slope statistics. Integrate over the texel footprint and
// preserve the reflected flux as the lobe widens. The probe's HDR units
// are calibrated against the existing sea-level reflection at noon.
fn glint(point: Vec3, view: Vec3, sun: Vec3, footprint: f32, shelter: f32) -> f32 {
    let v = point.dot(view).min(1.);
    let l = point.dot(sun).min(1.);
    if l <= 0. || v <= 0. {
        return 0.;
    }
    let half = (view + sun).normalize_or_zero();
    let c = point.dot(half).min(1.);
    if c < 0.65 {
        return 0.;
    }
    let c2 = c * c;
    let tilt = 1. - c2;
    let east = Vec3::Y.cross(point);
    let span = east.length();
    let parallel = (east.dot(half) / span.max(0.0001)).powi(2).min(tilt);
    let lat = point.y.abs();
    let storm = smooth(0.34, 0.82, lat) * (1. - smooth(0.84, 0.98, lat));
    let speed = 4.33 + 2.8 * storm - 1.74 * shelter;
    let variance = Vec2::new(0.00316 * speed, 0.003 + 0.00192 * speed)
        + Vec2::splat(footprint.min(1.).powi(2) / 6.);
    let mean = variance.element_sum() * 0.5;
    let spread = Vec2::splat(mean).lerp(variance, smooth(0., 0.22, span));
    let power = (parallel / spread.x + (tilt - parallel) / spread.y) / (2. * c2);
    if power > 19. {
        return 0.;
    }
    let mask = |x: f32| x + (x * x + 2. * mean * (1. - x * x)).sqrt();
    let density = (-power).exp() / ((spread.x * spread.y).sqrt() * c2 * c2);
    // Both projected area and masking are accounted for. The caller
    // supplies the remaining solar cosine, eclipse and cloud mask.
    (0.17 * density * fresnel(view.dot(half)) / fresnel(1.) / (mask(v) * mask(l))).min(42.)
}

const EARTH_RADIUS: f32 = 6_371_000.;

// Only the path in excess of a vertical column. Keep the thin salt
// aerosol separate from the molecular profile above the sea.
fn extra_column(cosine: f32, scale: f32) -> f32 {
    (sky::Atmosphere::outward(cosine.clamp(0., 1.), scale / EARTH_RADIUS) - 1.).max(0.)
}

fn spray(mu: f32, solar: f32) -> Vec3 {
    let slant = extra_column(mu, 1100.) + extra_column(solar, 1100.);
    (-Vec3::new(0.036, 0.042, 0.054) * slant).exp()
}

fn cloud_light(bank: &Veil, sun: Vec3, view: Vec3, eclipse: f32) -> Vec3 {
    let mu = bank.normal.dot(sun);
    let cos = -view.dot(sun);
    let phase = 0.74 + 0.15 * cos * cos + 1.63 * cos.max(0.).powi(12);
    let day = smooth(-0.049, 0.063, mu + 0.02926) * eclipse;
    let dusk = Vec3::new(1.3, 0.49, 0.185);
    let ambient = Vec3::new(0.215, 0.295, 0.425);
    let beam = dusk.lerp(Vec3::new(1.15, 1.09, 0.99), smooth(-0.013, 0.29, mu))
        * (day * (0.34 + 0.66 * smooth(-0.02, 0.27, mu)));
    let twilight = (-11. * (mu + 0.01).abs()).exp() * smooth(0.76, 1., cos);
    let tint = (ambient * Vec3::new(0.80, 1.26, 1.72)).lerp(dusk, twilight);
    let haze = tint * (0.005 + day * (0.39 + 0.58 * mu.max(0.)));
    let crown = 0.39 + 0.47 * smooth(0.035, 0.96, mu);
    let top = (0.29 + 0.44 * bank.lit) * crown + 0.12 * (1. - bank.lit).powi(2);
    let lit = ambient * ((0.59 + 0.09 * bank.lit) * (0.013 + 0.987 * day)) + beam * (phase * top);
    lit.lerp(haze, 0.12169)
}

// The red-channel estimate is only a fallback while the coast map
// loads. Bright shoals and mixed land/water pixels still reflect sky.
fn water_mask(surface: Vec4, fields: Option<Vec2>) -> (f32, f32) {
    match fields {
        Some(f) => ((1. - f.x) * (1. - surface.w), f.y * f.y),
        None => ((1. - 10. * surface.x).clamp(0., 1.) * (1. - surface.w), 0.),
    }
}

impl Probe {
    // Oblique ground rays can leave the 150 km local marcher even
    // before the nadir view enters the orbital handover.
    pub(super) fn bank_weight(&self, distance: f32) -> f32 {
        let far = smooth(96000., 144000., distance * (EARTH_RADIUS + self.altitude));
        self.orbital_weight()
            .max(far * smooth(9000., 24000., self.altitude))
    }

    pub(super) fn earth_surface(
        &self,
        ray: Vec3,
        point: Vec3,
        n: Vec3,
        footprint: f32,
        weight: f32,
    ) -> (Vec3, Vec3) {
        let orbital = self.orbital_weight();
        let sun = self.frame * self.sun;
        let view = self.frame * (-ray);
        let mu = (-ray.dot(n)).clamp(0., 1.);
        let area = footprint / mu.max(0.035).sqrt();
        let loc = Location::at(point, area);
        let surface = self.material(loc);
        let eclipse = self.shadow.light(point);
        let solar = point.dot(sun);
        let incidence = solar.max(0.) * eclipse * (1. - self.shade);
        let mut soil = surface.truncate();
        let fields = self
            .coast
            .as_ref()
            .filter(|_| orbital > 0.)
            .map(|coast| coast.fractions(loc));
        let (water, shoal) = water_mask(surface, fields);
        let shelter = shoal * orbital;
        let shelf = Vec3::new(0.015, 0.113, 0.151);
        soil = soil.lerp(shelf, shelter * water * 0.56);
        let water = self.local_water.lerp(water, orbital);
        let bank = self
            .weather
            .as_ref()
            .filter(|_| weight > 0.)
            .map(|weather| weather.orbital(point, view, sun, self.wind, area));
        let alpha = self.weather_opacity * weight;
        let shadow = bank.as_ref().map_or(0., |b| b.shadow * alpha);
        let illumination = incidence * (1. - shadow);
        let mut light = soil * (self.bounce + self.reflected_sun * (DAYLIGHT * illumination));
        if water > 0. && illumination > 0. {
            let spec = glint(point, view, sun, area, shelter);
            if spec > 0. {
                let haze = if orbital > 0. {
                    Vec3::ONE.lerp(spray(mu, solar), orbital)
                } else {
                    Vec3::ONE
                };
                light += self.reflected_sun
                    * haze
                    * Vec3::new(1., 0.91, 0.76)
                    * (spec * water * illumination);
            }
        }
        if weight <= 0. && orbital <= 0. {
            return (light, light);
        }

        // At a distant point on Earth use that point's own sun angle.
        // The albedo map already contains the vertical daylight column.
        // Apply only the excess oblique extinction on the two legs.
        let air = sky::atmosphere(2).unwrap();
        let to_eye = extra_column(mu, air.scale);
        let to_sun = extra_column(solar, air.scale);
        let transmission = (-air.extinction * (to_eye + to_sun)).exp();
        let day = smooth(-0.105, 0.154, solar) * eclipse;
        let sky = Vec3::new(0.139, 0.353, 0.721);
        let tint = Vec3::new(0.72, 0.21, 0.069).lerp(sky, smooth(-0.06, 0.18, solar));
        let veil = tint * day * (Vec3::ONE - (-air.extinction * to_eye).exp());
        light = light.lerp(light * transmission + veil, orbital);
        if let Some(bank) = bank {
            let source = cloud_light(
                &bank,
                sun,
                view,
                self.shadow.light(bank.normal * (1. + 7227. / EARTH_RADIUS)),
            );
            return (
                light,
                light.lerp(source, bank.opacity * self.weather_opacity),
            );
        }
        (light, light)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bright_shoals_keep_their_fraction_of_the_specular_lobe() {
        for code in [0., 0.01, 0.45, 1.] {
            let surface = Vec3::splat(code).extend(0.25);
            assert_eq!(
                water_mask(surface, Some(Vec2::new(0.25, 0.5))),
                (0.5625, 0.25)
            );
            assert_eq!(water_mask(surface, Some(Vec2::X)), (0., 0.));
            assert_eq!(water_mask(surface, Some(Vec2::ZERO)), (0.75, 0.));
        }
    }

    #[test]
    fn two_polarisations_meet_at_normal_incidence_and_grazing() {
        assert!((fresnel(1.) - 0.02048).abs() < 0.0001);
        assert_eq!(fresnel(0.), 1.);
        let mut last = fresnel(0.);
        for k in 1..=512 {
            let c = k as f32 / 512.;
            assert!(fresnel(c) <= last + 1e-6);
            last = fresnel(c);
        }
    }

    #[test]
    fn sea_glint_is_reciprocal_and_finite_at_both_poles() {
        for p in [Vec3::X, Vec3::Y, Vec3::NEG_Y, Vec3::Z] {
            let east = p.any_orthonormal_vector();
            for i in 0..=90 {
                let (sin, cos) = (i as f32).to_radians().sin_cos();
                let view = p * cos + east * sin;
                let sun = p * cos - east * sin;
                let g = glint(p, view, sun, 0.01, 0.5);
                assert!((0.0..=42.).contains(&g));
                assert!((g - glint(p, sun, view, 0.01, 0.5)).abs() < 0.001);
                assert_eq!(glint(p, view, -p, 0., 0.), 0.);
            }
            assert!(glint(p, p, p, 0., 0.) > glint(p, p, p, 0.4, 0.));
        }
    }

    #[test]
    fn salt_haze_has_no_vertical_bias_and_is_symmetric() {
        assert_eq!(spray(1., 1.), Vec3::ONE);
        for mu in [0., 0.001, 0.05, 0.42, 0.93] {
            let a = spray(mu, 0.64);
            assert_eq!(a, spray(0.64, mu));
            assert!(a.x < 1. && a.x > a.y && a.y > a.z && a.z > 0.);
        }
        assert!(spray(0., 0.).x < 0.01);
    }

    #[test]
    fn lower_orbit_refreshes_the_atlas_before_crossing_a_texel() {
        let mut p = Position::anchor(2);
        p.altitude = 350000.;
        let a = Probe::new(p, 0.);
        let mut b = a.clone();
        b.frame = Mat3::from_rotation_x(0.0005) * a.frame;
        assert!(a.same_region(&b));
        b.frame = Mat3::from_rotation_x(0.003) * a.frame;
        assert!(!a.same_region(&b));
        assert!(!a.matches(&b));
    }
}
