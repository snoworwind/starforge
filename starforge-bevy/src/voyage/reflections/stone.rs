//! Reflected sunlight from the cratered worlds. All angles and DEM
//! slopes are evaluated in the body's rotating frame, not the ship's.
use super::{weather::smooth, *};

fn phase(body: usize, cosine: f32, radius: f32) -> (f32, f32) {
    // The finite solar disc softens the narrow opposition surge.
    // A wider backwards lobe describes the particulate substrate.
    let (surge, width, b, level, weight) = match body {
        3 => (0.46, 0.042, 0.19, 0.77, 0.78),
        0 => (0.31, 0.056, 0.15, 0.81, 0.64),
        _ => (0.105, 0.087, 0.08, 0.96, 0.23),
    };
    let c = cosine.clamp(-1., 1.);
    let tan = ((1. - c + 0.5 * radius * radius) / (1. + c).max(1e-6)).sqrt();
    let d = 1. + b * b - 2. * b * c;
    let broad = (1. - b * b) / (d * d.sqrt());
    (level * broad * (1. + surge * width / (width + tan)), weight)
}

fn particulate(mu: f32, eye: f32, weight: f32) -> f32 {
    mu.lerp(2. * mu / (mu + eye + 0.022), weight)
}

// For grazing sunlight at low altitude, a scalar east/west maximum
// cannot describe the skyline along a diagonal ray. Use the same
// curved profile and log spacing as rocky_horizon in the globe shader.
fn horizon(body: usize, n: Vec3, sun: Vec3) -> f32 {
    let radius = nav::BODIES[body].radius;
    let origin = n.as_dvec3().normalize();
    let tangent = origin
        .cross(sun.as_dvec3())
        .cross(origin)
        .normalize_or_zero();
    let h = terrain::elevation(body, origin);
    // Same conservative DEM envelope as rocky_horizon. Once its
    // apparent slope falls below a known ridge no farther tap can win.
    let top = match body {
        3 => 10450.,
        4 => 21150.,
        _ => 4200.,
    };
    let roof = (top - h) / (radius + top);
    let mut rise = 0_f64;
    for step in [0.48, 0.93, 1.4, 2., 2.8, 3.9, 5.5, 7.9, 11.8, 17.5] {
        let k = step * (std::f64::consts::TAU / 1440.);
        let sec = (1. + k * k).sqrt();
        if roof * sec <= k * (rise + k / (1. + sec)) {
            break;
        }
        let z = terrain::elevation(body, (origin + tangent * k) / sec);
        let slope = (z - h) * sec / ((radius + z) * k) - k / (1. + sec);
        rise = rise.max(slope);
    }
    rise as f32
}

// At high latitudes the meridians collapse into a single point.
// Use the globe's Cartesian stencil so neither a fixed meridian nor
// the much smaller angular width of those texels controls the normal.
fn cap_gradient(body: usize, n: Vec3, area: f32) -> Vec3 {
    let p = n.as_dvec3().normalize();
    let a = (bevy::math::DVec3::X - p * p.x).normalize();
    let b = p.cross(a);
    let step = (std::f64::consts::TAU / 1440.).max(f64::from(area));
    let delta = |axis: bevy::math::DVec3| {
        terrain::elevation(body, (p + axis * step).normalize())
            - terrain::elevation(body, (p - axis * step).normalize())
    };
    ((a * delta(a) + b * delta(b)) / (2. * step * nav::BODIES[body].radius)).as_vec3()
}

struct Relief {
    gradient: Vec2,
    east_west: Vec2,
    north_south: Vec2,
    weight: f32,
}

impl Relief {
    fn light(&self, n: Vec3, sun: Vec3, body: usize, radius: f32, area: f32) -> (Vec3, f32, f32) {
        let axis = Vec3::Y.cross(n);
        let span = axis.length();
        let east = axis / span.max(1e-6);
        let north = n.cross(east);
        let pole = smooth(0., 0.055, span);
        let cap = (1. - smooth(0.14, 0.295, span)) * (1. - smooth(0.006, 0.018, area));
        let mut slope = (east * self.gradient.x + north * self.gradient.y) * pole;
        if cap > 0. {
            slope = slope.lerp(cap_gradient(body, n, area), cap);
        }
        let face = (n - slope * (1.48 * self.weight)).normalize_or_zero();
        let grade = slope.length();
        let mu = n.dot(sun);
        if mu >= 0.63 || self.weight <= 0. {
            return (face, 1., grade);
        }
        let horizontal = (1. - mu * mu).max(0.).sqrt();
        let d = Vec2::new(east.dot(sun), north.dot(sun)).normalize_or_zero();
        let edge = |dir: f32, pair: Vec2| if dir >= 0. { pair.x } else { pair.y };
        let rises = Vec2::new(edge(d.x, self.east_west), edge(d.y, self.north_south));
        let mut rise = (d * d).dot(rises) * pole;
        let band = radius + 0.003 + (10.4 * area).min(0.042);
        let resolve = (1. - smooth(0.0027, 0.012, area)) * (1. - smooth(0.31, 0.62, mu));
        if resolve > 0. && mu > -band {
            rise = rise.lerp(horizon(body, n, sun), resolve);
        }
        let open = smooth(-band, band, mu - rise * horizontal);
        (face, open, grade)
    }
}

// Match the resolved colour classes in the orbital shader, keeping
// the site sample authoritative when the observer is on the ground.
fn pigment(body: usize, n: Vec3, soil: Vec3, grade: f32, height: f32, area: f32) -> Vec3 {
    let rough = smooth(0.009, 0.095, grade);
    match body {
        4 => {
            let frost = if n.y > 0. {
                smooth(0.983, 0.996, n.y)
            } else {
                smooth(0.994, 0.999, -n.y)
            };
            let cliff = rough.max(smooth(5200., 15600., height));
            let paint = Vec3::new(1., 0.52, 0.24).lerp(Vec3::new(1., 0.39, 0.28), cliff)
                * soil.x.max(0.094);
            let dust = soil.lerp(paint, 0.48 * (1. - smooth(0.001, 0.0046, area)));
            dust.lerp(Vec3::new(0.67, 0.774, 0.864), 0.81 * frost)
        }
        3 => {
            let low = (1. - smooth(-2150., -450., height)) * smooth(-0.33, 0.56, n.x);
            let mare = (1. - smooth(0.003, 0.011, area))
                * (1. - rough)
                * low
                * (1. - smooth(0.11, 0.26, soil.x));
            soil * Vec3::new(1.017, 1.012, 1.008).lerp(Vec3::new(0.88, 0.96, 1.12), mare)
        }
        _ => {
            let strength = 0.15 + 0.69 * smooth(0.01, 0.29, n.xz().length());
            let soil = Vec3::new(0.100, 0.093, 0.087).lerp(soil, strength);
            soil * Vec3::new(1.06, 1.015, 0.931).lerp(Vec3::new(0.93, 0.97, 1.06), rough)
        }
    }
}

// Match the orbital shader's albedo shoulder. Scale all three channels
// together so bright ice and ejecta keep their hue at opposition.
fn bounded_pigment(body: usize, rgb: Vec3) -> Vec3 {
    let limit = match body {
        3 => 0.405,
        4 => 0.63,
        _ => 0.44,
    };
    let peak = rgb.max_element();
    let base = 0.82 * limit;
    if peak <= base {
        return rgb;
    }
    let tail = peak - base;
    rgb * ((base + tail / (1. + tail / (0.18 * limit))) / peak)
}

struct Dust {
    mu: f32,
    eye: f32,
    cosine: f32,
    altitude: f32,
    density: f32,
    eclipse: f32,
}

impl Dust {
    // Excess distance over the vertical column baked into the atlas.
    // The blue aureole is strongest *towards* a setting Sun on Mars.
    fn apply(&self, light: Vec3, orbital: f32) -> Vec3 {
        let air = sky::atmosphere(4).unwrap();
        let column = |x: f32| sky::Atmosphere::outward(x.clamp(0., 1.), air.scale / 3389500.);
        // Subtract the part of the column beyond a low orbiter.
        let mut view = column(self.eye);
        if self.altitude < 152000. {
            let h = self.altitude.max(0.) / 3389500.;
            let mu = ((h * (2. + h) + self.eye * self.eye).sqrt() / (1. + h)).min(1.);
            let tail = sky::Atmosphere::outward(mu, air.scale / (3389500. * (1. + h)));
            view = (view - (-self.altitude.max(0.) / air.scale).exp() * tail).max(0.);
        }
        let tau = ((column(self.mu) + view) * self.density - 2.).max(0.);
        let direct = (-air.extinction * tau).exp();
        let scatter = Vec3::ONE - (-air.extinction * ((view * self.density - 1.).max(0.))).exp();
        let warm =
            (-11. * (self.mu + 0.022).abs()).exp() * (0.11 + 0.89 * smooth(0.42, 1., self.cosine));
        let day = smooth(-0.168, 0.047, self.mu).powi(2) * self.eclipse;
        let thin = air.zenith * (0.73 + 0.27 * self.cosine * self.cosine);
        let dusk = Vec3::new(0.81, 0.47, 0.21).lerp(Vec3::new(0.23, 0.52, 1.), warm);
        let haze = thin.lerp(
            dusk * (0.39 + 0.58 * self.mu.max(0.) + 0.65 * warm),
            smooth(2., 14., view),
        );
        light.lerp(light * direct + haze * day * scatter, orbital)
    }
}

impl Probe {
    pub(super) fn rock_light(&self, n: Vec3, view: Vec3, footprint: f32) -> Vec3 {
        let sun = self.frame * self.sun;
        let eye = self.frame * view;
        let cos_eye = eye.dot(n).clamp(0., 1.);
        let mu = n.dot(sun);
        let orbital = self.orbital_weight();
        let area = footprint / cos_eye.max(0.035).sqrt();
        let loc = Location::at(n, area);
        let mut soil = self.material(loc).truncate();
        let eclipse = self.shadow.light(n);
        let gain = orbital * (1. - smooth(0.015, 0.19, area));
        let day = smooth(-self.solar_radius, self.solar_radius, mu);
        let (face, open, grade) = if gain > 0.
            && let Some(map) = &self.rock
        {
            let fields = map.readout(loc);
            let north_south = self.polar.as_ref().map_or(Vec2::ZERO, |a| a.readout(loc));
            Relief {
                gradient: fields.xy(),
                east_west: fields.zw(),
                north_south,
                weight: gain,
            }
            .light(n, sun, self.body, self.solar_radius, area)
        } else {
            (n, day, 0.)
        };
        // Relief visibility already includes the solar disc.
        let visible = day.lerp(open, gain);
        let (lobe, weight) = phase(self.body, sun.dot(eye), self.solar_radius);
        let incidence = face.dot(sun).clamp(0., 1.);
        let diffuse = particulate(incidence, face.dot(eye).clamp(0., 1.), weight);
        let direct = diffuse * lobe * visible * eclipse;
        let height = if orbital > 0.
            && ((self.body == 3 && area < 0.011) || (self.body == 4 && area < 0.009))
        {
            terrain::elevation(self.body, n.as_dvec3()) as f32
        } else {
            0.
        };
        if orbital > 0. && self.map.is_some() {
            let atlas = pigment(self.body, n, soil, grade, height, area);
            soil = soil.lerp(atlas, orbital);
        }
        soil = bounded_pigment(self.body, soil);
        let diffuse_fill = if self.body == 4 { 0.102 } else { 0.009 };
        let fill = diffuse_fill * orbital * smooth(-0.01, 0.17, mu) * eclipse;
        let light = soil * (self.bounce + self.reflected_sun * (DAYLIGHT * (direct + fill)));
        if self.body == 4 && orbital > 0. {
            let local = smooth(0., 0.11, cos_eye) * (1. - smooth(0.002, 0.009, area));
            Dust {
                mu,
                eye: cos_eye,
                cosine: -sun.dot(eye),
                altitude: self.altitude,
                density: (-height * local / 10800.).exp(),
                eclipse,
            }
            .apply(light, orbital)
        } else {
            light
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn forward_and_backward_paths_are_reciprocal_and_opposition_is_resolved() {
        for b in [0, 3, 4] {
            let mut prev = 0.;
            for i in 0..=2000 {
                let (k, w) = phase(b, i as f32 / 1000. - 1., 0.0047);
                assert!((prev..3.).contains(&k));
                prev = k;
                let x = (i + 1) as f32 / 2002.;
                let y = 1. - x;
                assert!((particulate(x, y, w) * y - particulate(y, x, w) * x).abs() < 1e-6);
            }
            assert!(phase(b, 1., 0.003).0 > phase(b, 1., 0.013).0);
            assert!(phase(b, 1., 0.003).0 > 1.2 * phase(b, 0., 0.003).0);
        }
    }
    #[test]
    fn bright_rock_preserves_hue_and_bounds_hemispherical_reflectance() {
        for (body, radius) in [(0, 0.012), (3, 0.00465), (4, 0.00305)] {
            let hue = Vec3::new(0.5, 1., 0.82);
            let mut peak = 0.;
            for i in 0..=1024 {
                let rgb = hue * (i as f32 / 256.);
                let out = bounded_pigment(body, rgb);
                assert!(out.y >= peak && out.y <= rgb.y);
                assert!((out - hue * out.y).length() < 1e-6);
                if rgb.y < 0.32 {
                    assert_eq!(out, rgb);
                }
                peak = out.y;
            }
            // Equal solid angle bins. Divide out projected incident
            // flux and integrate the direct lobe with the exit cosine.
            for elev in [0.2_f32, 3., 15., 45., 90.] {
                let mu = elev.to_radians().sin();
                let mut flux = 0_f64;
                for y in 0..64 {
                    let eye = (y as f32 + 0.5) / 64.;
                    let tangent = ((1. - mu * mu) * (1. - eye * eye)).sqrt();
                    for x in 0..128 {
                        let phi = (x as f32 + 0.5) * std::f32::consts::TAU / 128.;
                        let (k, w) = phase(body, mu * eye + tangent * phi.cos(), radius);
                        flux += f64::from(k * particulate(mu, eye, w) * eye / mu);
                    }
                }
                let reflected = flux * f64::from(peak) * 2. / (64. * 128.);
                assert!((0.0..=1.).contains(&reflected), "{body} {elev} {reflected}");
            }
        }
    }
    #[test]
    fn east_west_horizons_follow_body_longitude_but_vanish_at_the_poles() {
        for i in 0..360 {
            let n = nav::normal(0., i as f64).as_vec3();
            let east = Vec3::Y.cross(n);
            let info = Relief {
                gradient: Vec2::new(0.1, -0.025),
                east_west: Vec2::new(0.18, 0.01),
                north_south: Vec2::new(0.21, 0.001),
                weight: 1.,
            };
            let ray = |dir: Vec3| info.light(n, (dir + n * 0.078).normalize(), 3, 0.004, 0.014);
            let (face, open, _) = ray(east);
            assert!(face.dot(east) < -0.14 && open < 0.01);
            assert!(ray(-east).1 > 0.99);
            assert!(ray(Vec3::Y).1 < 0.01 && ray(Vec3::NEG_Y).1 > 0.99);
            assert_eq!(
                info.light(Vec3::Y, Vec3::Y, 3, 0.004, 0.02),
                (Vec3::Y, 1., 0.)
            );
        }
    }
    #[test]
    fn bright_local_soil_is_limited_before_the_atlas_arrives() {
        for body in [0, 3, 4] {
            let mut p = Probe::new(Position::anchor(body), 0.);
            p.radius = 1.;
            p.frame = Mat3::IDENTITY;
            p.sun = Vec3::Y;
            p.ground = Vec3::new(0.83, 0.74, 0.63);
            p.bounce = Vec3::ONE;
            p.reflected_sun = Vec3::ZERO;
            let reflected = p.rock_light(Vec3::Y, Vec3::Y, 0.);
            assert_eq!(reflected, bounded_pigment(body, p.ground));
            assert!(reflected.x < 0.63);
        }
    }

    #[test]
    fn cap_normals_converge_in_all_meridians() {
        for body in [0, 3, 4] {
            for pole in [Vec3::Y, Vec3::NEG_Y] {
                let gradient = cap_gradient(body, pole, 0.001);
                assert_eq!(gradient.y, 0.);
                for i in 0..72 {
                    let (s, c) = (i as f32 * 5.).to_radians().sin_cos();
                    let n = pole + Vec3::new(c, 0., s) * 1e-7;
                    assert!(cap_gradient(body, n, 0.001).distance(gradient) < 1e-4);
                }
            }
        }
    }

    #[test]
    fn martian_dust_preserves_vertical_albedo_and_reddens_low_sun() {
        let mars_column = |light, mu, eye, w, eclipse| {
            Dust {
                mu,
                eye,
                cosine: 0.,
                altitude: 200000.,
                density: 1.,
                eclipse,
            }
            .apply(light, w)
        };
        let c = Vec3::ONE;
        assert_eq!(mars_column(c, 1., 1., 1., 1.), c);
        assert_eq!(mars_column(c, 0., 0., 0., 1.), c);
        let d = mars_column(c, 0.04, 1., 1., 1.);
        assert!(d.x > d.y && d.y > d.z && d.z > 0.);
        let night = mars_column(Vec3::ZERO, -0.5, 0., 1., 1.);
        assert_eq!(night, Vec3::ZERO);
        let rim = |cosine| {
            Dust {
                mu: 0.,
                eye: 0.,
                cosine,
                altitude: 200000.,
                density: 1.,
                eclipse: 1.,
            }
            .apply(Vec3::ZERO, 1.)
        };
        assert!(rim(1.).z > rim(1.).x && rim(-1.).x > rim(-1.).z);
    }
    #[test]
    fn smaller_southern_cap_and_cool_lunar_basalt_use_geographic_coordinates() {
        let n = Vec3::new((1. - 0.992_f32.powi(2)).sqrt(), 0.992, 0.);
        let pigment_at = |body, n, h| pigment(body, n, Vec3::splat(0.1), 0., h, 0.003);
        assert!(pigment_at(4, n, 0.).z > pigment_at(4, -n, 0.).z + 0.32);
        let basalt = pigment_at(3, Vec3::X, -3200.);
        let highland = pigment_at(3, Vec3::X, 2300.);
        assert!(basalt.x < highland.x && basalt.z > highland.z);
    }
}
