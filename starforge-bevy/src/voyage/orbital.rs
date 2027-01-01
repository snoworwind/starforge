//! Restricted multi-body flight in SI units. Positions and velocities are
//! relative to a translating (never rotating) centre, with axes parallel to
//! the host's J2000 ecliptic. No parsec-scale offsets enter these calculations.
use super::nav::{self, BODIES, Position};
use bevy::math::DVec3;
use serde::{Deserialize, Serialize};
use std::f64::consts::{PI, TAU};

mod conic;
mod itinerary;
pub use itinerary::{Itinerary, approach_velocity, route_arc, search};
mod field;
mod lambert;
mod maneuver;
mod planning;
mod prediction;

pub use field::{center, impact, mu, soi, spin};
pub use maneuver::maneuver;
pub use planning::{Maneuver, Window, targeted_correction, transfer_correction, windows_from};
pub use prediction::predict;

/// Osculating two-body elements. Open orbits have infinite apoapsis and period.
#[derive(Clone, Copy, Debug, Default)]
pub struct Elements {
    pub apo: f64,
    pub peri: f64,
    pub inclination: f64,
    pub ecc: f64,
    pub period: f64,
}

/// Samples and encounters are stamped in absolute UTC seconds. The nearest
/// approach is to the centre of the selected body, in metres.
#[derive(Clone, Debug, Default)]
pub struct Prediction {
    pub samples: Vec<(f64, State)>,
    pub impact: Option<(f64, State)>,
    pub closest: Option<(f64, f64)>,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct State {
    pub body: usize,
    pub r: DVec3,
    pub v: DVec3,
}

/// UTC seconds and local transverse / normal / outward radial delta-v (m/s).
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct Node {
    pub time: f64,
    pub dv: DVec3,
}

impl Node {
    pub fn inertial(self, s: State) -> DVec3 {
        let [along, normal, radial] = s.axes();
        self.dv.x * along + self.dv.y * normal + self.dv.z * radial
    }
}

pub fn surface(p: Position, t: f64) -> State {
    let body = p.body;
    let r = nav::body_to_inertial(body, t) * p.world();
    State {
        body,
        r,
        v: spin(body, t).cross(r),
    }
}

impl State {
    /// Rebase a parked vehicle on the host epoch while preserving the
    /// body-fixed position and velocity, including a changing spin vector.
    pub fn retime(&mut self, from: f64, to: f64) -> bevy::math::DQuat {
        let q =
            nav::body_to_inertial(self.body, to) * nav::body_to_inertial(self.body, from).inverse();
        let velocity = self.surface_velocity(from);
        self.r = q * self.r;
        self.v = q * velocity + spin(self.body, to).cross(self.r);
        q
    }

    pub fn surface_velocity(self, t: f64) -> DVec3 {
        self.v - spin(self.body, t).cross(self.r)
    }

    pub fn relative(self, to: usize, t: f64) -> State {
        if self.body == to {
            return self;
        }
        assert_eq!(
            nav::system(self.body),
            nav::system(to),
            "interstellar transfer requires a jump"
        );
        let (p, v) = center(self.body, t);
        let (q, w) = center(to, t);
        State {
            body: to,
            r: self.r + (p - q),
            v: self.v + (v - w),
        }
    }

    /// Right-handed velocity frame, orthogonal even for eccentric motion.
    pub fn axes(self) -> [DVec3; 3] {
        let radial = self.r.try_normalize().unwrap_or(DVec3::X);
        let normal = radial.cross(self.v).try_normalize().unwrap_or_else(|| {
            let east = DVec3::Y
                .cross(radial)
                .try_normalize()
                .unwrap_or(DVec3::NEG_Z);
            radial.cross(east)
        });
        [normal.cross(radial), normal, radial]
    }
}

#[cfg(test)]
mod tests;
