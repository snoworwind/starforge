//! Whole-hull continuous sweep for the great-circle part of a diversion.
//! The controller keeps pitch and yaw fixed in the transported frame.
//! Its quintic easing is monotone, so geometric distance parameterizes
//! every position between the endpoints, regardless of frame cadence.
use super::*;

pub(in crate::voyage) const TRANSFER_CLEARANCE: f64 = 32.;
const TRANSPORT_PAD: f32 = 0.04;

struct Track {
    strip: Patch,
    rotation: Quat,
    delta: Vec3,
}

impl Track {
    fn build(start: Position, offset: DVec3) -> Self {
        let bearing = offset.x.atan2(offset.z);
        let basis = start.frame() * bevy::math::DMat3::from_rotation_y(bearing);
        let origin = start.world();
        let length = offset.xz().length() * (1. + start.altitude / start.radius());
        // Keep all subtraction at planetary scale in f64. The patch stores
        // the safety surface relative to the start of the actual trajectory.
        let strip = Patch::corridor(length as f32, move |x, z| {
            let n = (origin + basis * DVec3::new(x as f64, 0., z as f64)).normalize();
            let point = n * (start.radius() + height(start.body, n) + TRANSFER_CLEARANCE);
            (point - origin).dot(start.up) as f32
        })
        .stones(
            start,
            start.altitude - TRANSFER_CLEARANCE,
            bearing as f32,
            length as f32,
        );
        Self {
            strip,
            rotation: Quat::from_rotation_y(start.yaw - bearing as f32)
                * Quat::from_rotation_x(start.pitch),
            delta: Vec3::Z * length as f32,
        }
    }

    fn blocked(&self, variant: usize) -> bool {
        // The smallest landable body is the Moon. Over a 216 m arc the
        // centre sags at most 14 mm, and a point at radius 52 m rotates
        // by less than 7 mm. Reserve 40 mm including projection errors.
        shell::airborne(variant, |column| {
            self.strip.intersects(
                column,
                self.rotation,
                Vec3::ZERO,
                self.delta,
                MARGIN + TRANSPORT_PAD,
            )
        })
    }
}

pub(in crate::voyage) fn transfer_blocked(start: Position, offset: DVec3, variant: usize) -> bool {
    if start.body >= 5 || !offset.is_finite() || offset.length() > 216.001 {
        return true;
    }
    if start.altitude > 40_000. {
        return false;
    }
    canopy::transfer_blocked(start, offset, variant) || Track::build(start, offset).blocked(variant)
}

#[cfg(test)]
mod tests;
