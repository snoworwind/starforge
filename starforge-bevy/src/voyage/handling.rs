//! The mouse moves an attitude target, not the mass of the vessel. Integrate
//! a bounded angular servo in small steps even on a long render frame.
use super::*;

// Braking takes ownership of the translation keys already down. A pilot
// can immediately request another axis without reviving the old one.
#[derive(Default)]
pub(super) struct Interlock {
    blocked: [bool; 6],
}

impl Interlock {
    const KEYS: [KeyCode; 6] = {
        use KeyCode::*;
        [KeyW, KeyS, KeyD, KeyA, Space, ControlLeft]
    };

    pub(super) fn brake(&mut self, keys: &ButtonInput<KeyCode>) {
        self.blocked = Self::KEYS.map(|key| keys.pressed(key));
    }

    // A release and a new press can land in the same frame, even while
    // steering is suspended. Consume releases before any new brake request.
    pub(super) fn release(&mut self, keys: &ButtonInput<KeyCode>) {
        for (blocked, key) in self.blocked.iter_mut().zip(Self::KEYS) {
            *blocked &= keys.pressed(key) && !keys.just_released(key);
        }
    }

    // Autopilot supplies empty controls during seat interactions. Only
    // release() sees the pilot's physical keyboard and can rearm a key.
    pub(super) fn read(&self, keys: &ButtonInput<KeyCode>) -> [bool; 6] {
        std::array::from_fn(|index| keys.pressed(Self::KEYS[index]) && !self.blocked[index])
    }
}

#[derive(Default)]
pub(super) struct Attitude {
    pending: Vec2,
    rate: Vec2,
}

fn retarget(mut pending: f32, input: f32, lead: f32) -> f32 {
    // Counter-steering a long flick should first bleed off the unslewed
    // lead. Leave small aiming corrections linear and let the thrusters
    // arrest the current angular velocity under their usual load limits.
    let excess = pending.abs() - jump::CONE;
    if excess > 0. && pending * input < 0. {
        // The part that reaches the fine zone consumes a quarter of the
        // normal mouse distance. Any input past that point stays 1:1.
        pending -= pending.signum() * 0.75 * excess.min(input.abs() * 4.);
    }
    (pending + input).clamp(-lead, lead)
}

impl Attitude {
    /// Retarget only the pitch servo. Its normal acceleration and slew
    /// limits still apply, even when capturing from a steep dive.
    pub(super) fn level(&mut self, pitch: f32) {
        self.pending.y = (-pitch).clamp(-0.36, 0.36);
    }

    pub(super) fn cancel_level(&mut self) {
        // Revoke the unslewed part of the automatic pitch request. Leave
        // angular velocity to the same damping as a manual mouse input.
        self.pending.y = 0.;
    }

    pub(super) fn advance(&mut self, p: &mut Position, motion: Vec2, speed: f32, dt: f32) -> f32 {
        if dt <= 0. {
            return 0.;
        }
        // Never keep several turns queued after a fast mouse flick.
        let steps = (dt * 240.).ceil().max(1.) as u32;
        let h = dt / steps as f32;
        let delta = motion * (-0.00185 / steps as f32);
        let load = 1. - 0.37 * (speed / 800.).clamp(0., 1.);
        let limit = Vec2::new(0.61, 0.43) * load;
        let acceleration = Vec2::new(0.94, 0.71) * load;
        let mut angle = Vec2::ZERO;
        for _ in 0..steps {
            self.pending.x = retarget(self.pending.x, delta.x, 0.52);
            self.pending.y = retarget(self.pending.y, delta.y, 0.36);
            // Decelerate before the requested heading. A proportional tail
            // settles tiny corrections without alternating the yaw thrusters.
            let stopping = (self.pending.abs() * acceleration * 1.7).max(Vec2::ZERO);
            let stop_rate = Vec2::new(stopping.x.sqrt(), stopping.y.sqrt());
            let cap = limit.min(stop_rate);
            let goal = (self.pending * 6.5).clamp(-cap, cap);
            let previous = self.rate;
            let change = acceleration * h;
            self.rate += (goal - self.rate).clamp(-change, change);
            let step = (previous + self.rate) * (0.5 * h);
            angle += step;
            self.pending -= step;
        }
        p.yaw = (p.yaw + angle.x).rem_euclid(std::f32::consts::TAU);
        let pitch = p.pitch + angle.y;
        p.pitch = pitch.clamp(-1.54, 1.52);
        if p.pitch != pitch {
            self.rate.y = 0.;
            self.pending.y = 0.;
        }
        self.rate.x / limit.x
    }
}

/// Estimate ground clearance for throttle and attitude protection.
pub(super) fn floor(p: Position, bank: f32, apron: Option<terrain::Landing>) -> f64 {
    if !crate::voyage::nav::landable(p.body) {
        return p.radius() * 0.09;
    }
    let ground = terrain::local_height(p.body, p.up, apron);
    if p.altitude - ground > 1_300. {
        ground + f64::from(ships::GROUND_CLEARANCE)
    } else {
        clearance_floor(p, bank, apron)
    }
}

pub(super) struct Envelope {
    clearance: f32,
    air: f32,
    limit: f32,
}

impl Envelope {
    pub(super) fn at(p: Position, bank: f32, apron: Option<terrain::Landing>) -> Self {
        let clearance = (p.altitude - floor(p, bank, apron)).max(0.) as f32;
        // Compress the atmospheric speed envelope continuously. Density
        // depends on the mean sphere, not bumps in the terrain below.
        let (density, scale) = match p.body {
            1 => (1.20, 23_000.),
            2 => (1., 14_000.),
            4 => (0.36, 11_000.),
            10 => (0.006, 49_000.),
            23 => (1.16, 21_000.),
            30 => (0.01, 19_000.),
            32 => (0.69, 6_800.),
            35 => (0.60, 10_000.),
            36 => (0.98, 9_000.),
            37 => (0.54, 6_000.),
            _ => (0., 1.),
        };
        let air = density * (-(p.altitude.max(0.) as f32) / scale).exp();
        let limit = (18. + 3.8 * clearance.sqrt() + 0.44 * clearance) * (1. - 0.28 * air);
        Self {
            clearance,
            air,
            limit,
        }
    }

    pub(super) fn speed(&self, thrust: f32, boost: bool) -> f32 {
        let h = self.clearance;
        let (cap, power) = if boost { (280_000., 3.) } else { (32_000., 1.) };
        let cruise = (22. + 2.5 * h.sqrt() + 0.30 * h).min(cap);
        (cruise * thrust * power * (1. - 0.20 * self.air)).min(self.limit)
    }

    /// Dampen drift during the last few hundred metres of approach. The
    /// vertical loop can capture altitude without changing how quickly the
    /// ship builds horizontal speed. Neither loop adds a terrain query.
    pub(super) fn integrate(&self, f: &mut Flight, target: Vec3, dt: f32) -> DVec3 {
        let low = ((320. - self.clearance) / 240.).clamp(0., 1.);
        let low = low * low * (3. - 2. * low);
        let response = |slowing| {
            if f.avionics.braking {
                4.5 + 3.5 * low
            } else if slowing {
                2.45 + 3.05 * low
            } else {
                2.45
            }
        };
        let horizontal = response(target.xz().length_squared() < f.velocity.xz().length_squared());
        let vertical = if f.avionics.hold.is_some() {
            6.
        } else {
            response(target.y == 0.)
        };
        // During initial acceleration the two terms in displacement
        // nearly cancel, especially at orbital boost on short frames.
        let dt = f64::from(dt);
        let horizontal = f64::from(horizontal);
        let vertical = f64::from(vertical);
        let a = -(-horizontal * dt).exp_m1();
        let b = if horizontal == vertical {
            a
        } else {
            -(-vertical * dt).exp_m1()
        };
        let initial = f.velocity.as_dvec3();
        let error = initial - target.as_dvec3();
        let coast = DVec3::new(a / horizontal, b / vertical, a / horizontal);
        f.velocity = (initial - error * DVec3::new(a, b, a)).as_vec3();
        target.as_dvec3() * dt + error * coast
    }

    const HOVER: f32 = 7.;

    fn sink_limit(&self, clearance: f32) -> f32 {
        (clearance - Self::HOVER).max(0.) * (0.30 - 0.10 * self.air)
    }

    pub(super) fn hold_target(&self, motion: Vec3, error: f32, cap: f32) -> Vec3 {
        // Don't reserve speed for descent that the terrain guard will veto.
        // Keep some steering authority even while correcting a large error.
        let horizontal = motion.with_y(0.);
        let vertical = if horizontal == Vec3::ZERO {
            cap
        } else {
            cap * 0.9
        };
        let climb = (error * 1.2)
            .clamp(-vertical, vertical)
            .max(-self.sink_limit(self.clearance));
        let lateral = (cap * cap - climb * climb).max(0.).sqrt();
        horizontal.clamp_length_max(lateral).with_y(climb)
    }

    /// Bound entry energy before integrating the entire input frame. The
    /// target envelope brakes earlier than the emergency velocity guard,
    /// so a normal descent slows via the engines even under full boost.
    pub(super) fn protect(&self, p: Position, f: &mut Flight, target: &mut Vec3) -> bool {
        f.velocity = f.velocity.clamp_length_max(self.limit * 1.8);
        f.velocity.y = f.velocity.y.max(-0.68 * self.clearance);
        let mut projected = self.clearance;
        let track = f.velocity.lerp(*target, 0.4).with_y(0.);
        if crate::voyage::nav::landable(p.body)
            && self.clearance < 5_000.
            && track.length_squared() > 0.04
        {
            // Inspect the whole footprint where the ship will coast and
            // where commanded thrust will take it next. Keep the landing
            // pad fixed while advancing in the transported tangent frame.
            for seconds in [0.45, 1.05, 1.85] {
                let mut ahead = p;
                ahead.advance(track.as_dvec3() * seconds);
                projected = projected.min((p.altitude - floor(ahead, f.bank, f.apron)) as f32);
            }
        }
        let rise = self.clearance - projected;
        let sink = self.sink_limit(projected);
        let descending = target.y < -sink;
        target.y = target.y.max(-sink);
        let reserve = Self::HOVER + 0.22 * track.length();
        let conflict = ((reserve - projected) / reserve).clamp(0., 1.);
        if conflict > 0. && rise > 0. {
            // Reduce approach speed into a ridge and feed in lift. Level
            // terrain alone must never lift a ship after an X abort.
            let scale = 1. - 0.94 * conflict * (rise / 3.).min(1.);
            target.x *= scale;
            target.z *= scale;
            target.y = target
                .y
                .max(((reserve - projected) * 0.9).min(rise).min(self.limit));
        }
        (descending && projected < 160.) || (conflict > 0. && rise > 1.)
    }
}

/// Countdown coordinate in seconds above the gear. The two scales give
/// long atmospheric passes and a separate slow final approach, regardless
/// of the altitude where the pilot engaged the landing computer.
fn countdown(height: f64) -> f64 {
    3.4 * (height / 3.).ln_1p() + 1.6 * (height / 440.).ln_1p()
}

fn height_at(seconds: f64) -> f64 {
    // Invert countdown in log-height space. The slope is in [3.4, 5],
    // and seconds / 3.4 is an upper bound even for interplanetary heights.
    let mut x = seconds / 3.4;
    for _ in 0..6 {
        let h = 3. * x.exp_m1();
        let derivative = 3.4 + 1.6 * (h + 3.) / (h + 440.);
        x -= (countdown(h) - seconds) / derivative;
    }
    3. * x.exp_m1()
}

fn ramp_time(seconds: f64) -> f64 {
    // Short hovers do not need the full orbital burn.
    2.5 + 5.5 * ease((seconds / 18.).min(1.))
}

fn span(from: Position) -> f64 {
    let floor = terrain::height(from.body, from.up) + f64::from(ships::GROUND_CLEARANCE);
    (from.altitude - floor).max(0.)
}

pub(super) const HOVER_RISE: f64 = 80.;

/// Shared by the rendered go-around and its interval sweep. Preserve
/// visible pitch, without exposing any pitch hidden by stance blending.
pub(super) fn ascend_over(from: Position, climb: f64, floor: f64) -> Position {
    let mut p = from;
    p.altitude += HOVER_RISE * climb;
    if from.pitch != 0. {
        let visible = |alt: f64| 1. - terrain::tilt_weight((alt - floor) as f32);
        let before = visible(from.altitude);
        let now = visible(p.altitude);
        let fraction = if before == 0. {
            0.
        } else {
            before / now.max(before)
        };
        p.pitch = from.pitch * ((1. - climb as f32) * fraction);
    }
    p
}

pub(super) fn descent_duration(from: Position) -> f32 {
    let seconds = countdown(span(from));
    let ramp = ramp_time(seconds);
    (ramp + seconds.max(ramp)) as f32
}

/// Integral of a smoothstep velocity ramp, mirrored for the flare. At
/// both joins, position, speed and acceleration agree with the cruise.
fn descent_distance(t: f64, ramp: f64) -> f64 {
    let edge = |x: f64| {
        let u = x / ramp;
        ramp * u.powi(3) * (1. - 0.5 * u) / (1. - ramp)
    };
    if t < ramp {
        edge(t)
    } else if t > 1. - ramp {
        1. - edge(1. - t)
    } else {
        (t - ramp * 0.5) / (1. - ramp)
    }
}

/// Signed acceleration along the same trajectory as descend(). The input
/// distance comes from the current AGL, avoiding a second terrain lookup.
pub(super) fn descent_acceleration(drop: f64, remaining: f64, t: f64) -> f32 {
    let h = remaining.max(0.);
    let seconds = countdown((drop + h).max(0.));
    let ramp = ramp_time(seconds);
    let duration = ramp + seconds.max(ramp);
    let u = (t.min(1. - t) * duration / ramp).clamp(0., 1.);
    let rate = seconds / (duration - ramp);
    let slope = 3.4 / (h + 3.) + 1.6 / (h + 440.);
    let curvature = -3.4 / (h + 3.).powi(2) - 1.6 / (h + 440.).powi(2);
    let velocity = -rate * ease(u) / slope;
    let change = 6. * rate * u * (1. - u) / ramp * if t < 0.5 { -1. } else { 1. };
    ((change - curvature * velocity * velocity) / slope) as f32
}

pub(super) fn descend(from: Position, t: f64) -> Position {
    descend_over(from, t, terrain::height(from.body, from.up))
}

// The collision sweep visits many instants above the same ground post.
// Use the identical guidance law without resampling the elevation.
pub(super) fn descend_over(from: Position, t: f64, level: f64) -> Position {
    let mut p = from;
    let span = (from.altitude - (level + f64::from(ships::GROUND_CLEARANCE))).max(0.);
    let seconds = countdown(span);
    let ramp = ramp_time(seconds);
    let distance = descent_distance(t, ramp / (ramp + seconds.max(ramp)));
    let height = height_at(seconds * (1. - distance)).clamp(0., span);
    p.altitude = from.altitude - (span - height);
    // Level the hull before the bow runs out of clearance, even when
    // entering the approach from a low, nose-down hover.
    let approach = (-0.22 * height / (height + 1100.)) as f32;
    p.pitch = from.pitch.lerp(approach, ease((t / 0.42).min(1.)) as f32);
    p
}

/// The flight computer captures a banked or low hovering ship without
/// snapping its wings to the survey attitude. Rotation follows the exact
/// shortest arc tested by the clearance sweep, at constant altitude.
pub(super) struct Alignment {
    start: Quat,
    finish: Quat,
    bank: f32,
    elapsed: f32,
    seconds: f32,
    returning: bool,
}

impl Alignment {
    pub(super) fn new(p: Position, bank: f32) -> Option<Self> {
        let pitch = Quat::from_rotation_x(p.pitch);
        let start = pitch * Quat::from_rotation_z(bank);
        let mut finish = pitch;
        if p.altitude < 40_000. {
            let blend = terrain::tilt_weight((p.altitude - terrain::height(p.body, p.up)) as f32);
            if blend > 0. {
                finish = pitch.slerp(terrain::stance(p), blend);
            }
        }
        let delta = start.inverse() * finish;
        let angle = 2.
            * Vec3::new(delta.x, delta.y, delta.z)
                .length()
                .atan2(delta.w.abs());
        if angle < 1e-5 {
            return None;
        }
        // Quintic easing peaks at 1.875 times mean speed. Respect the
        // manual pitch actuator's 0.43 rad/s slew and 0.71 rad/s² torque.
        let seconds = (1.875 * angle / 0.43)
            .max((5.774 * angle / 0.71).sqrt())
            .max(0.15);
        Some(Self {
            start,
            finish,
            bank,
            elapsed: 0.,
            seconds,
            returning: false,
        })
    }
    pub(super) fn reverse(p: Position, bank: f32) -> Option<Self> {
        let mut a = Self::new(p, bank)?;
        a.elapsed = a.seconds;
        a.returning = true;
        Some(a)
    }

    pub(super) fn attitude(&self) -> Quat {
        let t = (self.elapsed / self.seconds) as f64;
        let weight = t.powi(3) * (10. + t * (6. * t - 15.));
        self.start.slerp(self.finish, weight as f32)
    }
}

impl Flight {
    pub(super) fn align_for_descent(
        &mut self,
        abort: bool,
        keys: &ButtonInput<KeyCode>,
        dt: f32,
    ) -> bool {
        let Some(a) = &mut self.alignment else {
            return false;
        };
        if abort && !a.returning {
            self.interlock.brake(keys);
            self.operation = "撤销调平";
            a.returning = true;
        }
        self.auto_rates = Vec2::ZERO;
        if a.returning {
            a.elapsed = (a.elapsed - dt).max(0.);
            if a.elapsed == 0. {
                self.bank = a.bank;
                self.alignment = None;
                self.diversion = None;
                self.course = None;
                self.operation = "";
                self.notify("已撤销调平   ·   手动飞行");
            }
        } else {
            a.elapsed = (a.elapsed + dt).min(a.seconds);
            if a.elapsed >= a.seconds {
                self.alignment = None;
                self.operation = if self.diversion.is_some() {
                    "转移至备降点"
                } else {
                    "自动降落"
                };
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orbital_descent_resolves_the_atmosphere_and_flare_in_real_time() {
        let from = Position::anchor(2);
        let duration = f64::from(descent_duration(from));
        let pad = from.altitude - span(from);
        let mut before = from;
        let mut atmosphere = 0.;
        let mut approach = 0.;
        let dt = duration / 4000.;
        for frame in 1..=4000 {
            let p = descend(from, frame as f64 / 4000.);
            let height = p.altitude - pad;
            let sink = (before.altitude - p.altitude) / dt;
            assert!(sink >= 0.);
            if (1000.0..100_000.).contains(&height) {
                atmosphere += dt;
            }
            if height <= 1000. {
                approach += dt;
            }
            if height < 10. {
                assert!(sink < 4.);
            }
            if height < 1. {
                assert!(sink < 0.75);
            }
            before = p;
        }
        assert!((65.0..76.).contains(&duration));
        assert!((21.0..26.).contains(&atmosphere));
        assert!((24.0..27.).contains(&approach));
        assert!((before.altitude - pad).abs() < 1e-6);
    }

    #[test]
    fn short_boost_frame_advances_by_the_integrated_acceleration() {
        let envelope = Envelope::at(Position::anchor(2), 0., None);
        let mut flight = Flight::default();
        let dt = 0.00001_f32;
        let step = envelope.integrate(&mut flight, Vec3::X * 840_000., dt);
        let leading = 0.5 * 840_000. * 2.45 * f64::from(dt).powi(2);
        assert!((step.x / leading - 1.).abs() < 0.00001);
        assert!(flight.velocity.x > 20.);
    }

    #[test]
    fn assisted_hover_preserves_exotic_matter_to_cancel_horizontal_drift() {
        for dt in [0.16, 1. / 30., 1. / 144.] {
            for (height, brake) in [(20., false), (20., true), (500., false)] {
                let mut log = Journal::new(2);
                log.ship.up = nav::normal(0., -140.);
                log.ship.east = nav::east(log.ship.up);
                log.ship.pitch = 0.;
                log.ship.altitude = clearance_floor(log.ship, 0., None) + height;
                let start = log.ship.world();
                let mut f = Flight {
                    velocity: Vec3::X * 20.,
                    ..default()
                };
                let mut keys = ButtonInput::default();
                if brake {
                    keys.press(KeyCode::KeyX);
                }
                for _ in 0..(7. / dt) as usize {
                    steer(&mut log, &mut f, &keys, Vec2::ZERO, dt);
                }
                let distance = log.ship.world().distance(start);
                // Assisted deceleration is capped at 12 m/s² down to
                // 12 m/s, followed by an exponential tail of 12 m.
                // X reaches lateral thruster saturation before settling.
                let expected = if brake { 7.0..11.0 } else { 22.0..23.0 };
                assert!(
                    expected.contains(&distance),
                    "dt={dt} brake={brake} d={distance}"
                );
                assert!(f.velocity.length() < 0.1);
                assert!(log.sim.vehicle.exotic_matter == log.sim.vehicle.capacity());
            }
        }
    }

    #[test]
    fn altitude_capture_limits_overshoot_while_building_forward_speed() {
        for dt in [0.16, 1. / 30., 1. / 144.] {
            for initial in [-10., 10.] {
                let mut log = Journal::new(2);
                log.ship.pitch = 0.;
                let reference = log.ship.altitude;
                let mut f = Flight {
                    velocity: Vec3::Y * initial,
                    cruise: 1.,
                    ..default()
                };
                f.avionics.hold = Some(reference);
                // The vertical servo shares finite thrust with the
                // acceleration to cruise. Allow a real settling interval.
                let mut peak = 0_f64;
                for _ in 0..(40. / dt) as usize {
                    steer(&mut log, &mut f, &ButtonInput::default(), Vec2::ZERO, dt);
                    peak = peak.max((log.ship.altitude - reference).abs());
                }
                // With 10 m/s initial sink or climb, even the full 12 m/s²
                // budget needs >4 m. Holding altitude takes priority over cruise.
                assert!((4.0..8.0).contains(&peak), "dt={dt} peak={peak}");
                assert!((log.ship.altitude - reference).abs() < 0.6);
                assert!((250.0..345.).contains(&f.velocity.xz().length()));
            }
        }
    }

    #[test]
    fn impossible_braking_distance_triggers_impact_without_tunnelling() {
        for dt in [0.16, 1. / 30., 1. / 120.] {
            let mut log = Journal::new(2);
            log.ship.pitch = 0.;
            // Over water the contact must never become a soft landing.
            log.ship.up = nav::normal(0., -140.);
            log.ship.east = nav::east(log.ship.up);
            log.ship.altitude = terrain::height(2, log.ship.up) + 1200.;
            let mut f = Flight {
                velocity: Vec3::NEG_Y * 840_000.,
                ..default()
            };
            for _ in 0..4 {
                steer(&mut log, &mut f, &ButtonInput::default(), Vec2::ZERO, dt);
                let height = terrain::height(2, log.ship.up);
                assert!(log.ship.altitude >= height && log.ship.valid());
                if f.terrain_alert {
                    break;
                }
            }
            // No hovering 7 m above the ground after a 840 km/s strike.
            assert!(f.terrain_alert && !log.ground());
            assert!(log.sim.vehicle.heating > 0. || log.sim.vehicle.temperature[4] > 290.);
            assert!(log.sim.vehicle.valid());
        }
    }

    #[test]
    fn cruise_dive_checks_pitched_bow_and_cuts_cruise_at_water_contact() {
        let mut log = Journal::new(2);
        log.ship.up = nav::normal(0., -140.);
        log.ship.east = nav::east(log.ship.up);
        log.ship.pitch = -1.54;
        log.ship.altitude = clearance_floor(log.ship, 0., None) + 100.;
        let mut f = Flight {
            cruise: 1.,
            ..default()
        };
        let mut keys = ButtonInput::default();
        keys.press(KeyCode::ShiftLeft);
        for _ in 0..200 {
            steer(&mut log, &mut f, &keys, Vec2::ZERO, 0.1);
            assert!(log.ship.altitude >= terrain::height(2, log.ship.up));
            if f.terrain_alert {
                break;
            }
        }
        assert!(f.terrain_alert && !log.ground());
        assert!(f.velocity.y.abs() < 1.);
        assert_eq!(f.cruise, 0.);
    }

    #[test]
    fn turn_acceleration_and_speed_are_bounded_on_a_mouse_flick() {
        let mut p = Position::anchor(2);
        let mut attitude = Attitude::default();
        attitude.advance(&mut p, Vec2::splat(-5000.), 0., 1. / 60.);
        assert!(p.yaw > 0. && p.yaw < 0.001);
        for _ in 0..180 {
            let previous = p.yaw;
            attitude.advance(&mut p, Vec2::ZERO, 0., 1. / 60.);
            assert!((p.yaw - previous).abs() <= 0.61 / 60. + 1e-5);
        }
        assert!(p.yaw < 0.54 && attitude.rate.length() < 0.002);
    }

    #[test]
    fn counter_steering_cancels_a_flick_but_preserves_fine_aim() {
        assert!((retarget(0.04, -0.01, 0.52) - 0.03).abs() < 1e-6);
        for fps in [30, 60, 144, 240] {
            let mut p = Position::anchor(2);
            let mut controller = Attitude::default();
            let dt = 1. / fps as f32;
            controller.advance(&mut p, Vec2::X * -500., 0., dt);
            controller.advance(&mut p, Vec2::X * 80., 0., dt);
            for _ in 0..fps * 2 {
                let rate = controller.rate.x;
                controller.advance(&mut p, Vec2::ZERO, 0., dt);
                assert!((controller.rate.x - rate).abs() <= 0.94 * dt + 1e-5);
            }
            assert!(p.yaw < jump::CONE && controller.rate.x.abs() < 0.001);
        }
    }

    #[test]
    fn precision_reduces_angular_travel_without_changing_its_direction() {
        let angle = |limit: f32| {
            let mut log = Journal::new(2);
            let mut f = Flight::default();
            f.avionics.limit = limit;
            let keys = ButtonInput::default();
            let pitch = log.ship.pitch;
            steer(&mut log, &mut f, &keys, Vec2::splat(-30.), 0.1);
            for _ in 0..25 {
                steer(&mut log, &mut f, &keys, Vec2::ZERO, 0.1);
            }
            Vec2::new(log.ship.yaw, log.ship.pitch - pitch)
        };
        let full = angle(1.);
        assert!(full.min_element() > 0.05);
        assert!(angle(0.1).distance(full * 0.4) < 0.001);
    }

    #[test]
    fn the_same_one_second_mouse_sweep_tracks_at_low_and_high_frame_rates() {
        let heading = |fps: usize| {
            let mut p = Position::anchor(2);
            let mut attitude = Attitude::default();
            let dt = 1. / fps as f32;
            for _ in 0..fps {
                attitude.advance(&mut p, Vec2::new(-410., 127.) * dt, 45., dt);
            }
            Vec2::new(p.yaw, p.pitch)
        };
        let baseline = heading(60);
        for fps in [30, 60, 144, 240] {
            assert!(heading(fps).distance(baseline) < 0.003, "frame rate {fps}");
        }
    }
}

#[cfg(test)]
mod capture_tests {
    use super::*;

    #[test]
    fn bank_capture_can_retrace_the_swept_arc_at_any_frame_rate() {
        for hz in [15, 30, 60, 120, 240] {
            let dt = 1. / hz as f32;
            let p = Position::anchor(3);
            let bank = 0.19;
            let alignment = Alignment::new(p, bank).unwrap();
            let mut f = Flight {
                course: Some(Course::Descent { from: p }),
                alignment: Some(alignment),
                ..default()
            };
            let mut samples = vec![];
            let keys = ButtonInput::default();
            for _ in 0..hz / 2 {
                samples.push(scene::hull_rotation(p, Mode::Flight, &f));
                assert!(f.align_for_descent(false, &keys, dt));
                assert!(f.alignment.is_some());
            }
            for expected in samples.into_iter().rev() {
                assert!(f.align_for_descent(true, &keys, dt));
                let actual = scene::hull_rotation(p, Mode::Flight, &f);
                assert!(actual.dot(expected).abs() > 0.999999);
            }
            f.align_for_descent(false, &keys, dt);
            assert!(f.course.is_none() && f.alignment.is_none());
            assert_eq!(f.bank, bank);
        }
    }
}
