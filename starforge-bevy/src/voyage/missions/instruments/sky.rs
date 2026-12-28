//! Rounded J2000 radio positions (degrees) and nominal periods (ms).
//! Timing is deliberately illustrative, not a precision pulsar ephemeris.
use super::*;

pub(super) const SOURCES: [(&str, f64, f64, f64); 14] = [
    ("B0531+21", 83.63, 22.01, 33.5),
    ("B0833-45", 128.84, -45.18, 89.3),
    ("B0329+54", 53.25, 54.58, 714.5),
    ("B0950+08", 148.29, 7.93, 253.1),
    ("J0437-4715", 69.32, -47.25, 5.76),
    ("B1919+21", 290.44, 21.88, 1337.3),
    ("J2145-0750", 326.46, -7.84, 16.05),
    ("B1937+21", 294.91, 21.58, 1.56),
    ("B1133+16", 174.01, 15.85, 1187.9),
    ("J1537+1155", 234.38, 11.93, 37.9),
    ("J1744-1134", 266.12, -11.58, 4.07),
    ("B1509-58", 228.48, -59.14, 150.),
    ("J2124-3358", 321.18, -33.98, 4.93),
    ("J1012+5307", 153.14, 53.12, 5.26),
];

fn ray(star: usize) -> DVec3 {
    let (_, ra, dec, _) = SOURCES[star];
    bevy::math::DQuat::from_rotation_x(-23.439291_f64.to_radians()) * nav::normal(dec, ra)
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Observation {
    pub star: usize,
    pub p: Position,
    pub utc: f64,
}

impl Observation {
    pub fn at(log: &Journal, star: usize) -> Self {
        Self {
            star,
            p: log.ship,
            utc: log.utc,
        }
    }

    // Prefer mid-altitude targets. Freeze the selection, but keep tracking
    // the actual body's rotation, even for retrograde or polar observers.
    pub fn acquire(log: &Journal) -> Self {
        let up = nav::body_to_inertial(log.ship.body, log.utc) * log.ship.up;
        let star = (0..SOURCES.len())
            .min_by_key(|&i| ((up.dot(ray(i)) - 33_f64.to_radians().sin()).abs() * 1e7) as u32)
            .unwrap();
        Self::at(log, star)
    }

    pub fn valid(self, b: usize) -> bool {
        self.p.valid()
            && self.p.body == b
            && self.star < SOURCES.len()
            && self.utc.is_finite()
            && self.utc.abs() < 1e12
            && self.local().y > 0.06
    }

    fn local(self) -> DVec3 {
        self.p.frame().transpose()
            * (nav::body_to_inertial(self.p.body, self.utc).inverse() * ray(self.star))
    }

    pub fn forward(self) -> DVec3 {
        let (s, c) = f64::from(self.p.pitch).sin_cos();
        let (u, v) = f64::from(self.p.yaw).sin_cos();
        DVec3::new(-c * u, s, -c * v)
    }

    pub fn error(self) -> f64 {
        self.forward().angle_between(self.local()).to_degrees()
    }

    // Corrections in mouse coordinates, right and down positive.
    pub fn reticle(self) -> Vec2 {
        let d = self.local();
        let yaw = d.x.atan2(-d.z) + f64::from(self.p.yaw);
        let pitch = f64::from(self.p.pitch) - d.y.clamp(-1., 1.).asin();
        Vec2::new(
            yaw.sin().atan2(yaw.cos()).to_degrees() as f32,
            pitch.to_degrees() as f32,
        )
    }

    pub fn shift(self, velocity: Vec3) -> f64 {
        // H I at rest in heliocentric coordinates. The centre of the body,
        // its rotation at ship altitude and the pilot's own motion all count.
        let position = |utc| {
            solar_position(self.p.body, utc)
                + nav::body_to_inertial(self.p.body, utc) * self.p.world()
        };
        let v = (position(self.utc + 2.) - position(self.utc - 2.)) / 4.
            + nav::body_to_inertial(self.p.body, self.utc) * (self.p.frame() * velocity.as_dvec3());
        v.dot(ray(self.star)) / 1000. * KHZ_PER_KMS
    }
}

pub(super) const KHZ_PER_KMS: f64 = 1_420_405.752 / 299_792.458;
pub(super) const SPACING: f64 = 12. * KHZ_PER_KMS;
pub(super) const HALF: f64 = 230.;
pub(super) const TOLERANCE: f64 = 4.;

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SpectrumFit {
    pub obs: Observation,
    pub velocity: Vec3,
    pub dial: f64,
}

impl SpectrumFit {
    pub fn residual(self) -> f64 {
        (self.obs.shift(self.velocity) - self.dial).abs()
    }
    pub fn valid(self, b: usize) -> bool {
        self.obs.valid(b) && self.velocity.length() <= SPEED && self.residual() <= TOLERANCE + 1e-4
    }
}
