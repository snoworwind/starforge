//! Cold-gas translation and a damped, rate-limited attitude controller.
//! All velocities are ship-relative. Turning the suit never rotates the
//! momentum of a free drift.
use super::{Boarding, Eva, PI, SUIT_SPEED, Vec2, Vec3, reel::DECEL};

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
    // Active guide and temporary destination while easing a snag.
    pub(super) unhook: Option<(usize, Vec3)>,
    error: Vec2,
    angular: Vec2,
    angle_carry: Vec2,
    // At 120 m of payout a single trim pulse can be shorter than the
    // spacing between adjacent ship-local positions.
    pub(super) drift_carry: Vec3,
    pub precision: bool,
    pub thrust: bool,
    pub braking: bool,
    impact: f32,
    hold: f32,
    // Transport the free loop with its span. Ship-relative acceleration
    // swings the loop; a constant coast in vacuum produces no drag.
    span: Vec3,
    bow: Vec3,
    roll_rate: f32,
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
        let aim =
            pack.with_y(0.).normalize_or_zero() - (impulse / (DECEL * dt)).clamp_length_max(1.);
        // Damped roll with bounded angular speed. Suppress the input
        // near a pole, where the projected direction is poorly defined.
        let x = aim.dot(side);
        let y = aim.dot(turn);
        // Analytic critically damped angular response. Retain a finite
        // roll rate after a short jet pulse instead of snapping to rest.
        // Near a pole the target azimuth is undefined, so coast under
        // damping alone. A reversed span has no unique transport axis.
        if divisor <= 1e-4 {
            self.roll_rate = 0.;
        }
        let target = y.atan2(x) * (4. * x.hypot(y)).min(1.);
        let w = 10.;
        let b = self.roll_rate - w * target;
        let decay = (-w * dt).exp();
        let angle = (target * -(-w * dt).exp_m1() + b * dt * decay).clamp(-3. * dt, 3. * dt);
        self.roll_rate = ((self.roll_rate - w * b * dt) * decay).clamp(-3., 3.);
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
        let before = self.error;
        if mouse.is_finite() {
            self.error -= mouse.clamp_length_max(500.) * (0.0023 * gain);
        }
        // Bound the queued rotation and discard impossible head travel
        // at the stops. No delayed reversal after hitting the pitch limit.
        self.error.x = self.error.x.clamp(-PI * 0.5, PI * 0.5);
        self.error.y = self.error.y.clamp(-1.51 - pitch, 1.51 - pitch);

        // Follow a target moving at the measured mouse rate throughout
        // the tick. Giving the whole packet to a stationary target at
        // the start of the tick leads a fast pan by half a tick. The
        // ramp coefficient subtracts two nearly equal terms at high Hz.
        let t = f64::from(RESPONSE) * f64::from(dt);
        let decay = (-t).exp();
        let one_minus = -(-t).exp_m1();
        let ramp = self.error - before;
        let b = self.angular - before * RESPONSE;
        let step = before * one_minus as f32
            + b * (dt * decay as f32)
            + ramp * (1. + decay - 2. * one_minus / t) as f32;
        let free = (self.angular - b * t as f32) * decay as f32
            + ramp * ((one_minus - t * decay) / f64::from(dt)) as f32;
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

    // Keep sub-ULP changes while the attitude controller converges.
    // Wrap only the displayed yaw, never subtract across the seam.
    pub fn orient(&mut self, yaw: &mut f32, pitch: &mut f32, step: Vec2) {
        let delta = step + self.angle_carry;
        let next_yaw = *yaw + delta.x;
        let next_pitch = *pitch + delta.y;
        self.angle_carry = delta - Vec2::new(next_yaw - *yaw, next_pitch - *pitch);
        *yaw = next_yaw.rem_euclid(2. * PI);
        *pitch = next_pitch.clamp(-1.51, 1.51);
        if *pitch != next_pitch {
            self.angle_carry.y = 0.;
        }
    }

    pub fn cancel_yaw(&mut self) {
        self.angle_carry.x = 0.;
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
    approach(v, Vec3::ZERO, DECEL, dt)
}

// Integrate to the speed limit first. Beyond it the governor rejects
// only outward acceleration. Projecting a full impulse at the end of
// each tick would progressively understeer a sustained boosted turn.
pub(super) fn thrust(v: &mut Vec3, acceleration: Vec3, dt: f32) -> Vec3 {
    let before = *v;
    let free = before + acceleration * dt;
    let limit = SUIT_SPEED * SUIT_SPEED;
    if free.length_squared() <= limit || acceleration == Vec3::ZERO {
        *v = free;
        return (before + free) * (0.5 * dt);
    }
    // Positive root of |v + at|² = limit. An initially inward command
    // may spend part of this tick below the cap before crossing again.
    let a2 = acceleration.length_squared();
    let along = before.dot(acceleration);
    let room = (limit - before.length_squared()).max(0.);
    let hit = (((along * along + a2 * room).sqrt() - along) / a2).clamp(0., dt);
    let entry = before + acceleration * hit;
    let turn = dt - hit;
    let mid = (entry + acceleration * (0.5 * turn)).normalize();
    let tangent = acceleration.reject_from_normalized(mid);
    *v = (entry + tangent * turn).normalize() * SUIT_SPEED;
    (before + entry) * (0.5 * hit) + (entry + *v) * (0.5 * turn)
}

// Solve d >= (v + w) dt/2 + w²/(2a) for the safe next speed w.
fn trim_limit(gap: f32, closing: f32, dt: f32) -> f32 {
    let left = (gap - 0.5 * dt * closing.max(0.)).max(0.);
    let budget = TRIM_ACCEL * dt * 0.5;
    (2. * TRIM_ACCEL * left + budget * budget).sqrt() - budget
}

impl Eva {
    pub(super) fn trim(&self, v: &mut Vec3, drive: Vec3, dt: f32) -> Vec3 {
        trim_motion(v, drive, dt, |ray| {
            self.request
                .hull()?
                .probe(self.feet + Vec3::Y, ray, STANDOFF)
        })
    }
}

fn trim_motion(
    v: &mut Vec3,
    drive: Vec3,
    dt: f32,
    probe: impl Fn(Vec3) -> Option<(f32, Vec3)>,
) -> Vec3 {
    let mut target = drive * TRIM_SPEED;
    if drive != Vec3::ZERO
        && let Some((distance, normal)) = probe(drive * 0.5)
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
    let fast = (excess / DECEL).clamp(0., dt);
    // A new command can miss the wall entirely while momentum
    // still carries the suit into it. Probe the actual stopping
    // path, including when Q is pressed alone or during a reversal.
    let speed = v.length();
    if speed > 1e-5 {
        // At most 1.35 m/s remains after the initial strong burn.
        // Beyond that, the slower trim profile needs no extra range.
        let tail = speed.min(3. * TRIM_SPEED);
        let reach = (speed * speed - tail * tail) / (2. * DECEL)
            + tail * tail / (2. * TRIM_ACCEL)
            + STANDOFF;
        let dir = *v / speed;
        if let Some((gap, normal)) = probe(dir * reach) {
            // Approaching a seam near full brake distance, following
            // the first bevel normal can steer the suit into the other
            // leaf. Stop along the measured coast before spending
            // thrust on the requested lateral pass.
            let incidence = -normal.dot(dir);
            // Only follow that ray if we can actually stop on it.
            // Even a near-normal drift may otherwise need *all* the
            // available thrust along the panel normal, including on Q
            // without a translation command.
            let coast_stop = speed * speed / (2. * DECEL);
            let urgent = speed > TRIM_SPEED && incidence > 0.5 && gap < coast_stop + STANDOFF;
            let axis = if gap >= coast_stop && (drive == Vec3::ZERO || urgent || incidence > 0.94) {
                dir
            } else {
                -normal
            };
            let closing = axis.dot(*v);
            let clearance = gap * axis.dot(dir);
            // Cutting over to trim power at a fixed speed can lose
            // the last 17 cm of braking room. Retain enough reverse
            // thrust to stop at the expanded surface. Reserve the
            // normal component first, spending only spare impulse
            // on a sideways inspection pass.
            let safe = trim_limit(clearance, closing, dt);
            let requested = axis.dot(target);
            let desired = requested.clamp(0., safe);
            target -= axis * (requested - safe).max(0.);
            if closing > desired {
                let nominal = DECEL * fast + TRIM_ACCEL * (dt - fast);
                // Allow two position ULPs at full payout. A rounded
                // probe near rest should not trigger an extra burn.
                let stop = closing * closing / (2. * TRIM_ACCEL);
                let budget = if stop > clearance + 0.00003 {
                    let needed = closing * closing / (2. * clearance.max(0.000001));
                    nominal.max(needed.min(DECEL) * dt)
                } else {
                    nominal
                };
                let brake = (closing - desired).min(budget);
                let spare = (nominal * nominal - brake * brake).max(0.).sqrt();
                let tangent = (target - *v).reject_from_normalized(axis);
                let before = *v;
                *v += tangent.clamp_length_max(spare) - axis * brake;
                return (before + *v) * (0.5 * dt);
            }
        }
    }
    let travel = approach(v, target, DECEL, fast);
    travel + approach(v, target, TRIM_ACCEL, dt - fast)
}

pub(in crate::voyage) struct Drift {
    pub mode: &'static str,
    pub impact: f32,
    pub distance: Option<f32>,
    /// Full reverse thrust to rest, excluding pilot reaction time.
    pub stop: f32,
    pub moving: bool,
    pub collision: bool,
    pub swing: Vec3,
    pub range: f32,
}

impl Boarding {
    pub(in crate::voyage) const EVA_LOOKAHEAD: f32 = 1.5;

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
        let stop = speed * speed / (2. * DECEL);
        let collision = distance.is_some_and(|range| range <= stop + 0.35 * speed)
            && speed > TRIM_SPEED
            && !pilot.returning()
            && !c.braking;
        let mode = if c.braking {
            "制动"
        } else if pilot.reel.waiting {
            "放缆绕障"
        } else if pilot.returning() {
            "回收"
        } else if c.precision {
            "微推"
        } else if c.thrust {
            "推进"
        } else if moving {
            "惯性漂移"
        } else {
            "悬停"
        };
        // The waist traveller is independent of suit yaw. An unfinished
        // turn, including a pitch stop, cannot forecast extra payout.
        let future = pilot.feet + self.velocity * Self::EVA_LOOKAHEAD;
        Some(Drift {
            mode,
            impact: c.impact,
            distance,
            stop,
            moving,
            collision,
            range: RANGE,
            swing: pilot.carriage_at(future, Self::EVA_LOOKAHEAD) - pilot.socket_offset,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boosted_turn_at_the_speed_cap_preserves_steering_authority() {
        // With constant +Y acceleration constrained to a sphere the
        // normalized velocity is (sech(t), tanh(t)), t = a*time/speed.
        let t = 3. * DECEL / SUIT_SPEED;
        let target = Vec3::new(t.sinh().atan(), t.cosh().ln(), 0.) * SUIT_SPEED.powi(2) / DECEL;
        for hz in [120, 144, 240, 500] {
            let mut v = Vec3::X * SUIT_SPEED;
            let mut pos = Vec3::ZERO;
            for _ in 0..hz * 3 {
                pos += thrust(&mut v, Vec3::Y * DECEL, 1. / hz as f32);
                assert!((v.length() - SUIT_SPEED).abs() < 0.00001);
            }
            assert!(pos.distance(target) < 0.0003, "{hz} Hz: {pos} vs {target}");
        }
    }

    #[test]
    fn a_lateral_command_at_a_door_seam_does_not_follow_the_first_bevel() {
        for hz in [120, 144, 240] {
            let dt = 1. / hz as f32;
            let mut v = Vec3::X * 6.4;
            let limit = v.length_squared() / (2. * DECEL) + 0.006;
            let mut p = Vec3::ZERO;
            for _ in 0..hz * 2 {
                p += trim_motion(&mut v, Vec3::Z, dt, |ray| {
                    [-0.25, 0.25]
                        .into_iter()
                        .filter_map(|slope| {
                            let n = Vec3::new(1., slope, 0.);
                            let gap = limit - n.dot(p);
                            let closing = n.dot(ray);
                            (closing > 0. && closing >= gap)
                                .then(|| (gap.max(0.) * ray.length() / closing, -n.normalize()))
                        })
                        .min_by(|a, b| a.0.total_cmp(&b.0))
                });
                assert!(p.x + 0.25 * p.y.abs() <= limit + 0.0001);
            }
            assert!(p.y.abs() < 0.0001 && p.z > 0.4, "{p}");
            assert!(v.distance(Vec3::Z * TRIM_SPEED) < 0.0001);
        }
    }

    #[test]
    fn entering_trim_while_closing_reserves_reverse_thrust_for_the_panel() {
        for hz in [120, 144, 240, 500] {
            let dt = 1. / hz as f32;
            for incoming in [
                Vec3::new(7.2, 0., 9.6),
                Vec3::new(5.99, 0., 10.38),
                Vec3::new(6.01, 0., 10.38),
                Vec3::new(11.4, 0., 3.7),
                Vec3::X * 1.1,
                Vec3::X * 9.8,
                Vec3::X * 12.,
            ] {
                for drive in [Vec3::ZERO, Vec3::X, Vec3::Z, Vec3::NEG_X] {
                    let mut v = incoming;
                    // Five millimetres beyond a full-power normal stop.
                    // Braking along an oblique drift takes more room.
                    let mut gap = v.x * v.x / (2. * DECEL) + 0.005;
                    for _ in 0..hz * 3 {
                        let before = v;
                        let travel = trim_motion(&mut v, drive, dt, |ray| {
                            (ray.x > 0. && ray.x >= gap)
                                .then(|| (gap.max(0.) * ray.length() / ray.x, Vec3::NEG_X))
                        });
                        gap -= travel.x;
                        assert!(before.distance(v) <= DECEL * dt + 1e-5);
                        assert!(gap >= -0.0001, "{hz} Hz, {incoming} m/s, {drive}, {gap}");
                    }
                    let expected = drive.with_x(drive.x.min(0.)) * TRIM_SPEED;
                    assert!(v.distance(expected) < 0.0001, "{hz} Hz: {v}");
                }
            }
        }
    }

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
    fn jet_pulse_leaves_a_damped_roll_with_no_permanent_spin() {
        for hz in [120, 144, 240, 500] {
            let dt = 1. / hz as f32;
            let mut c = Control::default();
            c.swing_loop(Vec3::X, Vec3::Z, Vec3::ZERO, dt);
            let v = -Vec3::Y * (dt * 4.);
            c.swing_loop(Vec3::X, Vec3::Z, v, dt);
            let first = c.bow.y;
            c.swing_loop(Vec3::X, Vec3::Z, v, dt);
            assert!(first > 0. && c.bow.y > first);
            for _ in 0..2 * hz {
                c.swing_loop(Vec3::X, Vec3::Z, v, dt);
            }
            assert!(c.roll_rate.abs() < 1e-5 && c.bow.distance(Vec3::Z) < 1e-5);
        }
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
