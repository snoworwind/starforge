//! Earth–Moon penumbra in the receiving body's rotating coordinates.
//! An eclipse of the spacecraft says nothing about a cloud on the limb.
use super::*;

const SOLAR_RADIUS: f64 = 695_700_000.;

#[derive(Clone, Copy, Default)]
pub(super) struct Shadow {
    pub occultor: Vec4,
    pub solar_disc: Vec4,
}

impl Shadow {
    pub fn new(body: usize, utc: f64) -> Self {
        let other = match body {
            2 => 3,
            3 => 2,
            10 => 11,
            _ if nav::parent(body).is_some() => nav::parent(body).unwrap(),
            _ => return Self::default(),
        };
        let radius = BODIES[body].radius;
        let sun = -nav::solar_position(body, utc);
        let companion = nav::solar_position(other, utc) + sun;
        // Reject disjoint cones before setting up any local shading.
        let axis = sun.normalize();
        let reach = BODIES[other].radius
            + radius * 1.2
            + (companion.length() + radius * 1.2) * SOLAR_RADIUS / (sun.length() - radius * 1.2);
        if companion.dot(sun) <= 0. || companion.cross(axis).length_squared() > reach * reach {
            return Self::default();
        }
        let inv = nav::body_to_inertial(body, utc).inverse();
        Self {
            occultor: (inv * companion / radius)
                .as_vec3()
                .extend((BODIES[other].radius / radius) as f32),
            solar_disc: (inv * sun / SOLAR_RADIUS)
                .as_vec3()
                .extend((radius / SOLAR_RADIUS) as f32),
        }
    }

    // Point is in equatorial radii. Use the same small-angle circle
    // intersection as voyage/eclipse.wesl in the reflection probe.
    pub fn light(self, point: Vec3) -> f32 {
        if self.occultor.w <= 0. {
            return 1.;
        }
        let moon = self.occultor.truncate() - point;
        let sun = self.solar_disc.truncate() - point * self.solar_disc.w;
        let k = sun.length_recip();
        let r = moon.length() * k;
        let m = self.occultor.w;
        let d = moon.cross(sun).length() * k;
        if d >= r + m {
            return 1.;
        }
        if d <= (r - m).abs() {
            return (1. - (m * m) / (r * r)).max(0.);
        }
        // Four times the triangle area from factored Heron terms. Both arcs
        // share this chord, avoiding cancellation in acos near contact.
        let sum = r + m;
        let diff = (r - m).abs();
        let chord = ((sum - d) * (sum + d) * (d - diff) * (d + diff)).sqrt();
        let delta = (r - m) * sum;
        let covered =
            r * r * chord.atan2(d * d + delta) + m * m * chord.atan2(d * d - delta) - 0.5 * chord;
        (1. - covered / (std::f32::consts::PI * r * r)).clamp(0., 1.)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grazing_and_annular_contacts_are_continuous() {
        for radius in [0.25_f32, 1., 3.65] {
            let light = |d: f32| {
                Shadow {
                    occultor: Vec4::new(d, 0., (10000. - d * d).sqrt(), radius),
                    solar_disc: Vec4::new(0., 0., 100., 0.),
                }
                .light(Vec3::ZERO)
            };
            let inner = (1. - radius).abs();
            assert!((light(inner + 1e-5) - (1. - radius * radius).max(0.)).abs() < 2e-5);
            assert!(light(1. + radius - 1e-5) > 0.99999);
        }
    }

    #[test]
    fn a_total_eclipse_above_egypt_leaves_distant_clouds_sunlit() {
        let utc = 1_817_201_270.;
        let eye = nav::normal(22.083057, 31.665744) * (BODIES[2].radius + 4_587_120.);
        assert!(nav::eclipse(2, eye, utc) < 0.001);
        let shadow = Shadow::new(2, utc);
        let mut covered = 0;
        let mut clear = 0;
        for lat in -80..=80 {
            for lon in (-180..180).step_by(4) {
                let p = nav::normal(f64::from(lat), f64::from(lon)) * (BODIES[2].radius + 6_000.);
                let full = nav::eclipse(2, p, utc);
                let approx = shadow.light((p / BODIES[2].radius).as_vec3());
                assert!(
                    (full - approx).abs() < 0.002,
                    "{lat}/{lon}: {full} vs {approx}"
                );
                covered += u32::from(approx < 0.1);
                clear += u32::from(approx > 0.999);
            }
        }
        assert!(covered > 0 && clear > 10_000);
        assert_eq!(Shadow::new(2, utc + 86_400.).occultor, Vec4::ZERO);
        assert_eq!(Shadow::new(3, utc).occultor, Vec4::ZERO);
    }
}
