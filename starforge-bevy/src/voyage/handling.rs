//! The mouse moves an attitude target, not the mass of the vessel. Integrate
//! a bounded angular servo in small steps even on a long render frame.
use super::*;

#[derive(Default)]
pub(super) struct Attitude {
    pending: Vec2,
    rate: Vec2,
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
            let lead = Vec2::new(0.52, 0.36);
            self.pending = (self.pending + delta).clamp(-lead, lead);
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

/// Hard hull contact is a final fallback, separate from the pilot aids.
pub(super) fn floor(p: Position, bank: f32, apron: Option<terrain::Landing>) -> f64 {
    if p.body >= 5 {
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

    /// Bound entry energy before integrating the entire input frame. The
    /// target envelope brakes earlier than the emergency velocity guard,
    /// so a normal descent slows via the engines even under full boost.
    pub(super) fn protect(&self, p: Position, f: &mut Flight, target: &mut Vec3) -> bool {
        const HOVER: f32 = 7.;
        f.velocity = f.velocity.clamp_length_max(self.limit * 1.8);
        f.velocity.y = f.velocity.y.max(-0.68 * self.clearance);
        let mut projected = self.clearance;
        let track = f.velocity.lerp(*target, 0.4).with_y(0.);
        if p.body < 5 && self.clearance < 5_000. && track.length_squared() > 0.04 {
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
        let sink = (projected - HOVER).max(0.) * (0.30 - 0.10 * self.air);
        let descending = target.y < -sink;
        target.y = target.y.max(-sink);
        let reserve = HOVER + 0.22 * track.length();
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

pub(super) fn descend(from: Position, t: f64) -> Position {
    let mut p = from;
    let span = span(from);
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
    fn full_boost_dive_arrests_above_the_keel_even_on_long_frames() {
        for dt in [0.16, 1. / 30., 1. / 120.] {
            let mut log = Journal::new(2);
            log.ship.pitch = 0.;
            log.ship.altitude = terrain::height(2, log.ship.up);
            let pad = clearance_floor(log.ship, 0., None);
            log.ship.altitude = pad + 1200.;
            let mut f = Flight {
                velocity: Vec3::NEG_Y * 840_000.,
                ..default()
            };
            let mut keys = ButtonInput::default();
            keys.press(KeyCode::ShiftLeft);
            keys.press(KeyCode::ControlLeft);
            for _ in 0..(48. / dt) as usize {
                let previous = log.ship.altitude;
                steer(&mut log, &mut f, &keys, Vec2::ZERO, dt);
                let clearance = log.ship.altitude - pad;
                assert!(clearance > 6.9 && log.ship.altitude <= previous + 1e-6);
                if clearance < 12. {
                    assert!(f.velocity.y > -2.0);
                }
            }
            assert!(f.terrain_alert);
            assert!((log.ship.altitude - pad - 7.).abs() < 0.05);
            assert!(f.velocity.length() < 0.02);
        }
    }

    #[test]
    fn cruise_and_boost_obey_the_same_terrain_guard_in_a_steep_dive() {
        // The Pacific gives a stationary reference for the pitched bow.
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
            assert!(log.ship.altitude - floor(log.ship, f.bank, None) > 3.);
        }
        assert!(f.terrain_alert);
        assert!(f.velocity.y.abs() < 1.);
        assert_eq!(f.cruise, 1.);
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
