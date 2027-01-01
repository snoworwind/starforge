//! Whole-hull continuous sweep for the great-circle part of a diversion.
//! The controller keeps pitch and yaw fixed in the transported frame.
//! Its quintic easing is monotone, so geometric distance parameterizes
//! every position between the endpoints, regardless of frame cadence.
use super::*;

pub(in crate::voyage) const TRANSFER_CLEARANCE: f64 = 32.;

struct Track {
    strip: Patch,
    rotation: Quat,
    delta: Vec3,
    arc: f32,
    pad: f32,
}

impl Track {
    fn build(start: Position, offset: DVec3) -> Self {
        let bearing = offset.x.atan2(offset.z);
        let basis = start.frame() * bevy::math::DMat3::from_rotation_y(bearing);
        let origin = start.world();
        let radius = start.radius() + start.altitude;
        let angle = offset.xz().length() / start.radius();
        let length = angle * radius;
        // Rotate +Y towards +Z around the strip's X axis. Use the half
        // angle for the small vertical drop even on a very short leg.
        let drop = 2. * radius * (angle * 0.5).sin().powi(2);
        let end = DVec3::new(0., -drop, radius * angle.sin());
        // The tangent chart samples along rays. At a contact point its
        // horizontal coordinates differ from the chart by at most
        // |xz| |y| / (radius + y), with |y| < 53 m over this whole arc.
        // Add the centre's chord error and half a millimetre for f32.
        let projection = (length + 53.) * 53. / (radius - 53.);
        let sag = radius * angle * angle * 0.125;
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
            delta: end.as_vec3(),
            arc: angle as f32,
            pad: (projection + sag + 0.0005) as f32,
        }
    }

    fn blocked(&self, variant: usize) -> bool {
        let mid = Quat::from_rotation_x(self.arc * 0.5) * self.rotation;
        let end = Quat::from_rotation_x(self.arc) * self.rotation;
        let chord = shell::Chord::new(
            (Vec3::ZERO, self.rotation),
            (self.delta, end),
            mid,
            Vec3::splat(self.arc * self.arc * 0.125),
            MARGIN + self.pad,
        );
        shell::airborne(variant, |column| {
            let (bounds, start, travel) = chord.cast(column);
            self.strip.intersects(bounds, mid, start, travel, 0.)
        })
    }
}

pub(in crate::voyage) fn transfer_blocked(start: Position, offset: DVec3, variant: usize) -> bool {
    if !crate::voyage::nav::landable(start.body)
        || !offset.is_finite()
        || offset.y != 0.
        || offset.length() > 216.001
    {
        return true;
    }
    if start.altitude > 40_000. {
        return false;
    }
    canopy::transfer_blocked(start, offset, variant) || Track::build(start, offset).blocked(variant)
}

#[cfg(test)]
mod tests;
