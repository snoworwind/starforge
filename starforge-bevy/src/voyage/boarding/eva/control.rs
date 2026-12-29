//! Cold-gas translation and a damped, rate-limited attitude controller.
//! All velocities are ship-relative. Turning the suit never rotates the
//! momentum of a free drift.
use super::{Boarding, Eva, PI, Vec2, Vec3};

const TRIM_SPEED: f32 = 0.45;
const TRIM_ACCEL: f32 = 1.8;
const STANDOFF: f32 = 0.06;
const RANGE: f32 = 16.;
const TURN_RATE: f32 = 4.;
const RESPONSE: f32 = 22.;
const TORQUE_ACCEL: f32 = 30.;

#[derive(Default)]
pub(super) struct Control {
    pub(super) boom: Option<super::boom::Boom>,
    // Temporary destination while drawing a snag off the lock sill.
    pub(super) unhook: Option<Vec3>,
    error: Vec2,
    angular: Vec2,
    pub precision: bool,
    pub thrust: bool,
    pub braking: bool,
    impact: f32,
    hold: f32,
    // Transport the free loop with its span. Ship-relative acceleration
    // swings the loop; a constant coast in vacuum produces no drag.
    span: Vec3,
    bow: Vec3,
    drift: Vec3,
}

impl Control {
    pub fn loop_direction(&self, axis: Vec3, pack: Vec3) -> Vec3 {
        let normal = |v: Vec3| {
            let side = axis.cross(v).cross(axis);
            (side.length_squared() > 1e-8).then(|| side.normalize())
        };
        normal(self.bow)
            .or_else(|| normal(pack.with_y(0.)))
            .or_else(|| normal(Vec3::Z))
            .unwrap_or_else(|| axis.any_orthonormal_vector())
    }

    pub fn swing_loop(&mut self, span: Vec3, pack: Vec3, velocity: Vec3, dt: f32) {
        let Some(axis) = span.try_normalize() else {
            return;
        };
        // Parallel transport the last normal instead of choosing a new
        // plane every time the fitting rolls through alignment.
        let divisor = 1. + self.span.dot(axis);
        if divisor > 1e-4 {
            self.bow -= (axis + self.span) * (self.bow.dot(axis) / divisor);
        }
        let side = self.loop_direction(axis, pack);
        let turn = axis.cross(side);
        let impulse = if self.span == Vec3::ZERO {
            Vec3::ZERO
        } else {
            velocity - self.drift
        };
        let aim = pack.with_y(0.).normalize_or_zero()
            - (impulse / (super::reel::DECEL * dt)).clamp_length_max(1.);
        // Damped roll with bounded angular speed. Suppress the input
        // near a pole, where the projected direction is poorly defined.
        let x = aim.dot(side);
        let y = aim.dot(turn);
        let gain = 1. - (-5. * dt * (4. * x.hypot(y)).min(1.)).exp();
        let angle = (y.atan2(x) * gain).clamp(-3. * dt, 3. * dt);
        let (sin, cos) = angle.sin_cos();
        self.bow = side * cos + turn * sin;
        self.span = axis;
        self.drift = velocity;
    }

    pub fn turn(&mut self, mouse: Vec2, pitch: f32, dt: f32, fine: bool) -> Vec2 {
        self.hold = (self.hold - dt).max(0.);
        if self.hold == 0. {
            self.impact = 0.;
        }
        let gain = if fine { 0.35 } else { 1. };
        if mouse.is_finite() {
            self.error -= mouse.clamp_length_max(500.) * (0.0023 * gain);
        }
        // Bound the queued rotation and discard impossible head travel
        // at the stops. No delayed reversal after hitting the pitch limit.
        self.error.x = self.error.x.clamp(-PI * 0.5, PI * 0.5);
        self.error.y = self.error.y.clamp(-1.51 - pitch, 1.51 - pitch);
        // Exact critically damped response for a stationary aim point.
        // Saturate the actual displacement as well as the final rate.
        let decay = (-RESPONSE * dt).exp();
        let b = self.angular - self.error * RESPONSE;
        let step = self.error * -(-RESPONSE * dt).exp_m1() + b * (dt * decay);
        let free = (self.angular - b * (RESPONSE * dt)) * decay;
        // Reserve braking travel as the target approaches. A reversal
        // or switching into fine mode cannot instantly reverse angular
        // momentum, even under repeated full-scale mouse input.
        let budget = TORQUE_ACCEL * dt;
        let limit = ((2. * TORQUE_ACCEL * self.error.length() + budget * budget).sqrt() - budget)
            .min(TURN_RATE * gain);
        let desired = free.clamp_length_max(limit);
        let next = self.angular + (desired - self.angular).clamp_length_max(budget);
        let mut step = if desired != free || (free - self.angular).length() > budget {
            (self.angular + next) * (0.5 * dt)
        } else {
            step
        };
        // Both endpoint rates can be under the cap while the analytic
        // velocity peaks between them. Limit the integrated arc as well.
        step = step.clamp_length_max(TURN_RATE * dt);
        self.angular = next;
        let y = step.y.clamp(-1.51 - pitch, 1.51 - pitch);
        if y != step.y {
            self.angular.y = 0.;
            step.y = y;
        }
        self.error -= step;
        step
    }

    pub fn cancel_yaw(&mut self) {
        self.angular.x = 0.;
        self.error.x = 0.;
    }

    pub fn impact(&mut self, speed: f32) {
        if speed > 0.12 && speed >= self.impact {
            self.impact = speed;
            self.hold = 0.65;
        }
    }
}

// Exact piecewise integration includes the coast after reaching a target
// velocity within this timestep. No sign change when braking to rest.
fn approach(v: &mut Vec3, target: Vec3, acceleration: f32, dt: f32) -> Vec3 {
    let delta = target - *v;
    let duration = delta.length() / acceleration;
    let before = *v;
    if duration <= dt {
        *v = target;
        target * dt - delta * (0.5 * duration)
    } else {
        *v += delta * (dt / duration);
        (before + *v) * (0.5 * dt)
    }
}

pub(super) fn brake(v: &mut Vec3, dt: f32) -> Vec3 {
    approach(v, Vec3::ZERO, super::reel::DECEL, dt)
}

// Solve d >= (v + w) dt/2 + w²/(2a) for the safe next speed w.
fn trim_limit(gap: f32, closing: f32, dt: f32) -> f32 {
    let left = (gap - 0.5 * dt * closing.max(0.)).max(0.);
    let budget = TRIM_ACCEL * dt * 0.5;
    (2. * TRIM_ACCEL * left + budget * budget).sqrt() - budget
}

impl Eva {
    pub(super) fn trim(&self, v: &mut Vec3, drive: Vec3, dt: f32) -> Vec3 {
        let mut target = drive * TRIM_SPEED;
        if let Some(shell) = self.request.hull()
            && drive != Vec3::ZERO
            && let Some((distance, normal)) =
                shell.probe(self.feet + Vec3::Y, drive * 0.5, STANDOFF)
        {
            // A nearly head-on approach must not convert a straight
            // command into lateral drift over the bevels of a door seam.
            // Oblique inputs retain the commanded tangent for inspection.
            let dir = drive.normalize();
            let axis = if -normal.dot(dir) > 0.94 {
                dir
            } else {
                -normal
            };
            // The cast expands the actual suit by the working clearance,
            // so rounded lips receive the same standoff as a broad panel.
            let gap = distance * axis.dot(dir);
            let limit = trim_limit(gap, v.dot(axis), dt);
            target -= axis * (target.dot(axis) - limit).max(0.);
        }
        // Entering trim at cruise speed first uses full braking thrust.
        let excess = (*v - target).length() - 2. * TRIM_SPEED;
        let fast = (excess / super::reel::DECEL).clamp(0., dt);
        // A sideways command can miss the wall entirely while momentum
        // still carries the suit into it. Probe the actual stopping path.
        // Allocate the available thrust to normal braking first, leaving
        // only the orthogonal remainder for the requested slide.
        if let Some(shell) = self.request.hull()
            && v.cross(target).length_squared() > 1e-12
        {
            let speed = v.length();
            let reach = (speed * speed / (2. * TRIM_ACCEL) + STANDOFF).min(RANGE);
            if let Some((gap, normal)) =
                shell.probe(self.feet + Vec3::Y, *v * (reach / speed), STANDOFF)
            {
                let closing = -normal.dot(*v);
                let clearance = gap * (closing / speed);
                let safe = trim_limit(clearance, closing, dt);
                let requested = -normal.dot(target);
                let desired = requested.clamp(0., safe);
                target += normal * (requested - safe).max(0.);
                if closing > desired {
                    let budget = super::reel::DECEL * fast + TRIM_ACCEL * (dt - fast);
                    let brake = (closing - desired).min(budget);
                    let spare = (budget * budget - brake * brake).max(0.).sqrt();
                    let tangent = (target - *v).reject_from_normalized(normal);
                    let before = *v;
                    *v += normal * brake + tangent.clamp_length_max(spare);
                    return (before + *v) * (0.5 * dt);
                }
            }
        }
        let travel = approach(v, target, super::reel::DECEL, fast);
        travel + approach(v, target, TRIM_ACCEL, dt - fast)
    }
}

pub(in crate::voyage) struct Drift {
    pub mode: &'static str,
    pub impact: f32,
    pub distance: Option<f32>,
    pub moving: bool,
    pub collision: bool,
    pub swing: Vec3,
    pub range: f32,
}

impl Boarding {
    pub(in crate::voyage) fn eva_drift(&self, forward: Vec3) -> Option<Drift> {
        let pilot = self.eva.as_ref()?;
        if pilot.cycle < 1. {
            return None;
        }
        let c = &pilot.control;
        let speed = self.velocity.length();
        let moving = speed >= 0.01;
        let dir = if moving {
            self.velocity / speed
        } else {
            forward
        };
        let distance = pilot.request.hull().map(|shell| {
            shell
                .probe(pilot.feet + Vec3::Y, dir * RANGE, 0.)
                .map_or(RANGE, |(d, _)| d)
        });
        let stop = speed * speed / (2. * super::reel::DECEL);
        let collision = distance.is_some_and(|range| range <= stop + 0.35 * speed)
            && speed > TRIM_SPEED
            && !pilot.returning()
            && !c.braking;
        let mode = if pilot.returning() {
            "回收"
        } else if c.braking {
            "制动"
        } else if c.precision {
            "微推"
        } else if c.thrust {
            "推进"
        } else if moving {
            "惯性漂移"
        } else {
            "悬停"
        };
        let offset = pilot.socket_offset;
        Some(Drift {
            mode,
            impact: c.impact,
            distance,
            moving,
            collision,
            range: RANGE,
            swing: super::Quat::from_rotation_y(c.error.x) * offset - offset,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attitude_limits_peak_rate_and_settles_on_the_requested_heading() {
        for hz in [120, 144, 240, 480] {
            let dt = 1. / hz as f32;
            let mut c = Control::default();
            let mut actual = Vec2::ZERO;
            let mouse = Vec2::new(420., -240.);
            for i in 0..hz {
                let previous = c.angular;
                let step = c.turn(if i == 0 { mouse } else { Vec2::ZERO }, actual.y, dt, false);
                assert!(c.angular.distance(previous) <= TORQUE_ACCEL * dt + 1e-5);
                assert!(step.length() <= TURN_RATE * dt + 1e-6);
                actual += step;
            }
            assert!(actual.distance(-mouse * 0.0023) < 0.0001, "{actual}");
            assert!(c.angular.length() < 0.0001);
        }
    }

    #[test]
    fn reverse_torque_brakes_before_turning_and_trim_reduces_gain() {
        let dt = 1. / 120.;
        let mut c = Control::default();
        let flick = Vec2::X * 400.;
        let mut yaw = c.turn(flick, 0., dt, false).x;
        for _ in 1..10 {
            yaw += c.turn(Vec2::ZERO, 0., dt, false).x;
        }
        let rate = c.angular.x;
        yaw += c.turn(-flick, 0., dt, false).x;
        assert!(rate < c.angular.x && c.angular.x < 0.);
        for _ in 0..180 {
            yaw += c.turn(Vec2::ZERO, 0., dt, false).x;
        }
        assert!(yaw.abs() < 0.0001);
        let mut fine = c.turn(flick, 0., dt, true).x;
        for _ in 0..180 {
            fine += c.turn(Vec2::ZERO, 0., dt, true).x;
        }
        assert!((fine + 400. * 0.0023 * 0.35).abs() < 0.0001);
    }

    #[test]
    fn pitch_stops_and_rejected_yaw_do_not_store_a_delayed_input() {
        let mut c = Control::default();
        let dt = 1. / 120.;
        for _ in 0..60 {
            let step = c.turn(Vec2::new(90., -100.), 1.51, dt, false);
            assert_eq!(step.y, 0.);
        }
        c.cancel_yaw();
        let reverse = c.turn(Vec2::new(0., 90.), 1.51, dt, false);
        assert_eq!(reverse.x, 0.);
        assert!(reverse.y < 0.);
    }

    #[test]
    fn free_loop_responds_to_acceleration_without_drag_or_pole_flips() {
        let mut previous = None;
        for hz in [120, 144, 240, 500] {
            let dt = 1. / hz as f32;
            let mut c = Control::default();
            let span = Vec3::X * 2.;
            let idle = Vec3::Y * 4.;
            for _ in 0..hz {
                c.swing_loop(span, Vec3::Z, idle, dt);
                assert!(c.bow.distance(Vec3::Z) < 1e-5);
            }
            for i in 1..=hz {
                let before = c.bow;
                c.swing_loop(span, Vec3::Z, idle - Vec3::Y * (i as f32 * dt * 4.), dt);
                assert!(c.bow.distance(before) <= 3. * dt + 1e-5);
            }
            assert!(c.bow.y > 0.43);
            if let Some(last) = previous {
                assert!(c.bow.distance(last) < 0.0002);
            }
            previous = Some(c.bow);
            for i in 0..=hz {
                let t = (i as f32 * dt - 0.5) * PI;
                let pack = Vec3::new(t.cos(), 1., t.sin());
                let before = c.bow;
                c.swing_loop(span, pack, Vec3::ZERO, dt);
                assert!(c.bow.distance(before) <= 3. * dt + 1e-5);
                assert!(c.bow.is_normalized() && c.bow.dot(span).abs() < 1e-5);
            }
        }
    }
}
