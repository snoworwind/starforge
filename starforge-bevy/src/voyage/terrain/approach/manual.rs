//! Low passes share the landing hull, including the gear and tree volumes.
//! Keep the collision lattice stationary across frames. Rebuilding it in
//! ship space every turn would make a narrow ridge move under the pilot.
use super::*;

const ROAM: f32 = 40.;
const SEGMENT: f64 = 32.;
const HALF_TILES: i32 = 26;
const NEAR: f64 = 220.;
// Includes the existing centimetre for the tangent patch, f32 transforms
// and the ship centre's spherical chord error (< 0.2 mm over 32 m).
const SKIN: f32 = MARGIN + 0.01;

#[derive(Default)]
pub(in crate::voyage) struct Guard {
    pub(in crate::voyage) variant: usize,
    chart: Option<Chart>,
    pending: Option<bevy::tasks::Task<Chart>>,
    next: Option<Chart>,
}

struct Chart {
    origin: Position,
    patch: Patch,
    trees: canopy::Forest,
}

#[derive(Clone, Copy)]
struct Move {
    from: Position,
    bank: f32,
    angles: Vec3,
    delta: DVec3,
}

impl Move {
    fn new(from: Position, to: Position, bank: f32, roll: f32, delta: DVec3) -> Self {
        let yaw = to.yaw - from.yaw;
        Self {
            from,
            bank,
            delta,
            angles: Vec3::new(
                yaw.sin().atan2(yaw.cos()),
                to.pitch - from.pitch,
                roll - bank,
            ),
        }
    }

    // On a unit time interval linear interpolation errs by at most
    // max |f''| / 8. Each factor of the rotating frame contributes its
    // angle squared plus mixed terms twice the product of two angles.
    // The pure yaw term is perpendicular to the local vertical. Keep
    // that projection so a level turn cannot invent vertical motion.
    fn bend(self, fraction: f32, mid: (Position, f32)) -> Vec3 {
        let increments = self.angles.abs() * fraction;
        let yaw = increments.x;
        let transport = self.delta.xz().length() as f32 * fraction / 1_600_000.;
        let other = increments.y + increments.z + transport;
        let tilt = Quat::from_rotation_x(mid.0.pitch) * Quat::from_rotation_z(mid.1);
        let up = tilt.inverse() * Vec3::Y;
        // During the interval only parallel transport rotates the yaw
        // axis in world space, by at most half the transport angle.
        let perpendicular = Vec3::new(up.y.hypot(up.z), up.x.hypot(up.z), up.x.hypot(up.y))
            + Vec3::splat(transport * 0.5);
        (perpendicular * (yaw * yaw) + Vec3::splat(other * (other + 2. * yaw))) * 0.125
    }

    fn at(self, t: f64) -> (Position, f32) {
        let mut p = self.from;
        p.advance(self.delta * t);
        p.yaw = (p.yaw + self.angles.x * t as f32).rem_euclid(std::f32::consts::TAU);
        p.pitch += self.angles.y * t as f32;
        (p, self.bank + self.angles.z * t as f32)
    }
}

impl Chart {
    fn new(mut origin: Position) -> Self {
        origin.yaw = 0.;
        origin.pitch = 0.;
        origin.altitude = height(origin.body, origin.up);
        let base = origin.world();
        let frame = origin.frame();
        let patch = Patch::area(HALF_TILES, 0., move |x, z| {
            let n = (base + frame * DVec3::new(x as f64, 0., z as f64)).normalize();
            let world = n * (origin.radius() + height(origin.body, n));
            (world - base).dot(origin.up) as f32
        })
        .stones(origin, origin.altitude, 0., ROAM);
        Self {
            origin,
            patch,
            trees: canopy::Forest::buffered(origin, origin.altitude, Vec3::ZERO, ROAM),
        }
    }

    fn covers(&self, p: Position) -> bool {
        self.origin.body == p.body
            && self.origin.up.dot(p.up) > 0.
            && self.origin.offset(p.world()).xz().length() <= ROAM as f64
    }

    fn pose(&self, (p, bank): (Position, f32)) -> (Vec3, Quat) {
        let frame = self.origin.frame().transpose() * p.frame();
        let orientation = Quat::from_mat3(&frame.as_mat3())
            * Quat::from_euler(EulerRot::YXZ, p.yaw, p.pitch, bank);
        (self.origin.offset(p.world()).as_vec3(), orientation)
    }

    fn stop(&self, variant: usize, path: Move, a: f64, b: f64, depth: u8) -> Option<f64> {
        let mid = (a + b) * 0.5;
        let fraction = (b - a) as f32;
        let linear = path.delta.length() as f32 * fraction;
        let arc = (path.angles.abs().element_sum() * fraction + linear / 1_600_000.) * 0.5;
        let split = || {
            self.stop(variant, path, a, mid, depth + 1)
                .or_else(|| self.stop(variant, path, mid, b, depth + 1))
        };
        if arc > 0.045 && depth < 16 {
            return split();
        }
        let middle = path.at(mid);
        let rotation = self.pose(middle).1;
        let chord = shell::Chord::new(
            self.pose(path.at(a)),
            self.pose(path.at(b)),
            rotation,
            path.bend(fraction, middle),
            SKIN,
        );
        if shell::airborne(variant, |col| {
            let (bounds, start, travel) = chord.cast(col);
            self.patch.intersects(bounds, rotation, start, travel, 0.)
                || self.trees.crosses(bounds, rotation, start, travel, 0.)
        }) {
            if depth >= 20 || linear + 104. * arc < 0.0005 {
                return Some(a);
            }
            return split();
        }
        None
    }
}

impl Guard {
    // Pre-sample the next low-flight footprint on a worker while the
    // current snapshot is still valid. The worker owns only a prediction;
    // it never changes a live ship or replaces an active contact lattice.
    pub(in crate::voyage) fn prepare(&mut self, p: Position, velocity: Vec3) {
        if !crate::voyage::nav::landable(p.body)
            || p.altitude > 40_000.
            || p.altitude - height(p.body, p.up) > NEAR + 120.
        {
            self.next = None;
            self.pending = None;
            return;
        }
        if let Some(job) = &mut self.pending {
            let Some(chart) = bevy::tasks::futures::check_ready(job) else {
                return;
            };
            self.pending = None;
            self.next = Some(chart);
        }
        let mut predicted = p;
        let track = velocity.with_y(0.);
        if let Some(chart) = &self.chart
            && chart.covers(p)
        {
            if track.length_squared() < 0.01 {
                return;
            }
            let mut soon = p;
            soon.advance((track * 0.6).clamp_length_max(24.).as_dvec3());
            if chart.covers(soon) {
                return;
            }
            predicted.advance((track.normalize() * 34.).as_dvec3());
        } else {
            // Inside the guard band a moving frame already needs a
            // synchronous footprint. Do not submit a duplicate task.
            if p.altitude - height(p.body, p.up) <= NEAR + 60. {
                return;
            }
            predicted.advance((track * 0.4).clamp_length_max(22.).as_dvec3());
        }
        if self.next.as_ref().is_some_and(|next| {
            next.covers(predicted) && next.origin.offset(predicted.world()).xz().length() < 16.
        }) {
            return;
        }
        let Some(pool) = bevy::tasks::AsyncComputeTaskPool::try_get() else {
            return;
        };
        let variant = self.variant;
        self.pending = Some(pool.spawn(async move {
            let chart = Chart::new(predicted);
            let path = Move::new(predicted, predicted, 0., 0., DVec3::ZERO);
            chart.stop(variant, path, 0., 0., 0);
            chart
        }));
    }

    pub(in crate::voyage) fn limit(
        &mut self,
        from: Position,
        bank: f32,
        delta: DVec3,
        to: &mut Position,
        roll: &mut f32,
        clearance: f64,
    ) -> bool {
        if !crate::voyage::nav::landable(from.body) || clearance > NEAR + delta.length() {
            return false;
        }
        let path = Move::new(from, *to, bank, *roll, delta);
        if delta == DVec3::ZERO && path.angles == Vec3::ZERO {
            return false;
        }
        let steps = (delta.length() / SEGMENT).ceil().max(1.) as usize;
        for i in 0..steps {
            let a = i as f64 / steps as f64;
            let b = (i + 1) as f64 / steps as f64;
            let p = path.at(a).0;
            let q = path.at(b).0;
            if !self
                .chart
                .as_ref()
                .is_some_and(|c| c.covers(p) && c.covers(q))
            {
                let prepared = self.next.take().filter(|c| c.covers(p) && c.covers(q));
                self.chart = Some(prepared.unwrap_or_else(|| Chart::new(p)));
            }
            let chart = self.chart.as_ref().unwrap();
            if let Some(t) = chart.stop(self.variant, path, a, b, 0) {
                (*to, *roll) = path.at(t);
                // A restored flight can already overlap the protective
                // skin. Permit a vertical escape, never a lateral skip.
                if t == 0. && delta.y > 0. {
                    // An automatic return to level bank must not pin a
                    // wing against the slope when the pilot asks for lift.
                    // Vertical departure only separates from solid ground.
                    // Keep every independent overhead obstruction active.
                    let (origin, rot) = chart.pose((from, bank));
                    let rise = chart
                        .trees
                        .headroom(self.variant, origin, rot, delta.y as f32);
                    to.altitude += if rise == delta.y as f32 {
                        delta.y
                    } else {
                        rise as f64
                    };
                }
                return true;
            }
        }
        false
    }
}

#[cfg(test)]
mod tests;
