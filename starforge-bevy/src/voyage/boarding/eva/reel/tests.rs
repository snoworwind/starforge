use super::super::{
    ButtonInput, EXIT, Eva, Flight, Journal, KeyCode, Line, MOUTH, Recovery, ReelStep, Vec2, Vec3,
    clear, pack_offset, update,
};
use super::*;

fn suit(feet: Vec3) -> (Journal, Flight) {
    let mut log = Journal::new(2);
    log.walker = Some(log.ship);
    let mut f = Flight::default();
    let line = Line::new().route(MOUTH, feet + Vec3::Y, None).unwrap();
    let offset = super::super::harness::eye(feet, line.last());
    f.boarding.eva = Some(Eva {
        feet,
        door: EXIT.with_x(8.),
        cycle: 1.,
        control: Default::default(),
        recovery: Recovery::Free,
        line,
        cable: line,
        reel: Reel::at(line.length(feet + offset)),
        socket_offset: offset,
        request: Default::default(),
    });
    (log, f)
}

#[test]
fn drum_respects_both_speed_limits_and_never_pushes_on_a_slack_line() {
    for steps in [1, 10, 120, 137] {
        let mut reel = Reel::at(30.);
        let dt = 1. / steps as f32;
        for _ in 0..steps {
            reel.wind(110., dt);
            assert_eq!(reel.rate, ReelStatus::MAX_FEED);
        }
        assert!((reel.paid_out - 40.).abs() < 1e-5);
        for _ in 0..steps {
            reel.wind(0., dt);
            assert_eq!(reel.rate, -ReelStatus::MAX_TAKE_UP);
            assert_eq!(reel.constrain(23., 23., 3., 0., dt), (0., 0.));
        }
        assert!((reel.paid_out - 26.).abs() < 1e-5);
        assert_eq!(reel.status(23.).slack, 3.);
    }
    let mut reel = Reel::at(60.);
    let dt = 1. / 120.;
    let extension = reel.constrain(60., 60.1, 1., 0., dt).1;
    assert!(extension > reel.constrain(60., 60.1, 0., 0., dt).1);
    assert_eq!(reel.constrain(60., 60.1, -2., 0., dt).1, 0.);
    let mut full = Reel::at(TETHER_LENGTH);
    assert_eq!(full.constrain(119.9, 119.95, 12., 0., dt), (0., 0.));
}

#[test]
fn boosted_payout_damps_before_the_end_stop_at_different_frame_rates() {
    let mut keys = ButtonInput::default();
    keys.press(KeyCode::KeyD);
    keys.press(KeyCode::ShiftLeft);
    let run = |hz| {
        let (mut log, mut f) = suit(EXIT.with_x(19.));
        let dt = 1. / hz as f32;
        let mut peak = 0_f32;
        let mut snapshots = Vec::new();
        let mut prior = f.boarding.eva_reel().unwrap();
        for i in 1..=hz * 16 {
            update(&mut log, &mut f, &keys, Vec2::ZERO, dt);
            let status = f.boarding.eva_reel().unwrap();
            let length = f.boarding.eva_distance().unwrap();
            assert!(length <= TETHER_LENGTH);
            assert!(length <= status.paid_out + STROKE + 0.00002);
            assert!(status.paid_out - prior.paid_out <= ReelStatus::MAX_FEED * dt + 0.00002);
            assert!((status.paid_out - prior.paid_out - status.rate * dt).abs() < 0.00002);
            assert!(status.tension.is_finite() && status.tension >= 0.);
            assert!(status.tension == 0. || status.slack == 0.);
            peak = peak.max(status.tension);
            if i % hz == 0 {
                snapshots.push((length, f.boarding.velocity.length()));
            }
            prior = status;
        }
        assert!((TETHER_LENGTH - f.boarding.eva_distance().unwrap()).abs() < 0.001);
        assert!((ReelStatus::WARNING..6000.).contains(&peak), "peak {peak}");
        snapshots
    };
    let reference = run(120);
    for hz in [10, 30, 60, 144] {
        for ((length, speed), &(target, drift)) in run(hz).into_iter().zip(&reference) {
            assert!(
                (length - target).abs() < 0.03,
                "{hz} Hz: {length} vs {target}"
            );
            assert!((speed - drift).abs() < 0.04, "{hz} Hz: {speed} vs {drift}");
        }
    }
}

#[test]
fn recovery_brakes_outbound_momentum_then_takes_up_every_leg() {
    let mut keys = ButtonInput::default();
    keys.press(KeyCode::KeyE);
    let (mut log, mut f) = suit(Vec3::new(-35., -2., 20.));
    let dt = 1. / 120.;
    f.boarding.velocity = Vec3::NEG_X * 6.;
    let mut braking = false;
    let mut pulling = false;
    let mut legs = f.boarding.eva.as_ref().unwrap().line.count;
    assert!(legs > 2);
    for _ in 0..(30 * 120) {
        let before = f.boarding.eva_position().unwrap();
        let drum = f.boarding.eva_reel().unwrap().paid_out;
        update(&mut log, &mut f, &keys, Vec2::ZERO, dt);
        let Some(s) = f.boarding.eva.as_ref() else {
            break;
        };
        let state = f.boarding.eva_reel().unwrap();
        assert!(drum - state.paid_out <= ReelStatus::MAX_TAKE_UP * dt + 0.00002);
        assert!(state.paid_out - drum <= ReelStatus::MAX_FEED * dt + 0.00002);
        assert_eq!(f.boarding.eva_braking(), s.recovery == Recovery::Braking);
        assert_eq!(f.boarding.eva_winding(), s.recovery == Recovery::Winding);
        if s.recovery == Recovery::Winding {
            assert!(!s.control.braking && !s.control.thrust);
        }
        if s.recovery == Recovery::Braking && !braking {
            assert!(f.boarding.velocity.x < -4.);
            braking = true;
        }
        if s.cycle == 1. {
            assert!(clear(before + Vec3::Y, s.feet + Vec3::Y));
            assert!(s.feet.distance(before) <= SUIT_SPEED * dt + 0.00002);
            assert!(s.line.count <= legs);
            legs = s.line.count;
            pulling |= state.tension > 0. && state.rate < 0.;
        }
    }
    assert!(braking && pulling);
    assert_eq!(legs, 2);
    assert!(f.boarding.eva.is_none());
    assert_eq!(f.boarding.velocity, Vec3::ZERO);
}

#[test]
fn guide_change_waits_for_payout_without_popping_or_teleporting() {
    let (_, mut f) = suit(Vec3::new(0., 0., 60.));
    let s = f.boarding.eva.as_mut().unwrap();
    let before = s.feet;
    let count = s.line.count;
    let length = s.cable.length(before + s.socket_offset);
    // The straight fairlead shortcut is about to be occluded by the wing.
    s.cable = Line::direct();
    let direct = s.cable.length(before + s.socket_offset);
    assert!(direct + 1. < length);
    s.reel = Reel::at(direct);
    s.recovery = Recovery::Winding;
    assert_eq!(
        s.try_reel(s.socket_offset, 0.1, 0., 0.01),
        ReelStep::Feeding
    );
    assert_eq!(s.feet, before);
    assert_eq!(s.line.count, count);
    assert_eq!(s.cable.count, 1);
    assert_eq!(s.reel.rate, ReelStatus::MAX_FEED);
    assert!(s.hints().0.contains("放缆"));
    assert!(f.boarding.eva_reel().unwrap().waiting);
    assert!(f.boarding.eva_returning());
    let s = f.boarding.eva.as_mut().unwrap();
    for _ in 0..1200 {
        if s.feet != before {
            break;
        }
        assert_ne!(
            s.try_reel(s.socket_offset, 0.1, 0., 0.01),
            ReelStep::TooLong
        );
    }
    assert!((s.feet.distance(before) - 0.1).abs() < 1e-5);
    assert!(s.cable.length(s.feet + s.socket_offset) <= s.reel.reach());
    assert!(s.hints().0.contains("自动回舱"));
    assert!(!f.boarding.eva_reel().unwrap().waiting);
}

const RATES: [usize; 8] = [15, 30, 60, 83, 120, 144, 240, 500];

fn radial_suit(length: f32, velocity: Vec3) -> (Journal, Flight) {
    let radius = length - Line::new().length(MOUTH);
    let feet = MOUTH + Vec3::X * radius - pack_offset(0.);
    let (log, mut f) = suit(feet);
    f.boarding.velocity = velocity;
    (log, f)
}

#[test]
fn spring_capture_matches_the_continuous_solution_even_after_a_slack_run() {
    // From zero extension the critical damper lets go at t=2/ω, when
    // relative velocity is −u exp(−2). Check both reported force and
    // measured momentum transfer, including contact within a frame.
    let u = SUIT_SPEED - ReelStatus::MAX_FEED;
    let peak = MASS * DAMPER * u;
    let expected = MASS * u * (1. + (-2_f32).exp());
    for slack in [0., ReelStatus::SLACK] {
        for hz in RATES {
            let (mut log, mut f) = radial_suit(60., Vec3::X * SUIT_SPEED);
            f.boarding.eva.as_mut().unwrap().reel = Reel::at(60. + slack);
            let dt = 1. / hz as f32;
            let mut maximum = 0_f32;
            let mut impulse = 0.;
            for frame in 1..=hz {
                let before = f.boarding.velocity.x;
                update(&mut log, &mut f, &ButtonInput::default(), Vec2::ZERO, dt);
                let after = f.boarding.velocity.x;
                let status = f.boarding.eva_reel().unwrap();
                let extension = f.boarding.eva_distance().unwrap() - status.paid_out;
                assert!(extension <= u / (FREQUENCY * std::f32::consts::E) + 0.0003);
                if frame as f32 * dt < slack / u - 1e-5 {
                    assert_eq!(status.impulse, 0.);
                }
                assert!(after <= before && after > 0.);
                assert!((MASS * (before - after) - status.impulse).abs() < 0.001);
                maximum = maximum.max(status.peak);
                impulse += status.impulse;
            }
            assert!(
                (impulse - expected).abs() < 0.06,
                "{hz} Hz {slack} m: {impulse}"
            );
            assert!((maximum - peak).abs() < 0.1, "{hz} Hz {slack} m: {maximum}");
            assert_eq!(f.boarding.eva_reel().unwrap().peak, 0.);
        }
    }
}

#[test]
fn taut_line_preserves_tangent_and_supplies_centripetal_force_until_release() {
    let radius = TETHER_LENGTH - Line::new().length(MOUTH);
    let force = MASS * SUIT_SPEED * SUIT_SPEED / radius;
    for hz in RATES {
        // Beyond one second aft the headless fallback adds a wing guide.
        for (axis, seconds) in [(Vec3::Y, 4), (Vec3::Z, 1)] {
            let (mut log, mut f) = radial_suit(TETHER_LENGTH, axis * SUIT_SPEED);
            let mut impulse = 0.;
            let dt = 1. / hz as f32;
            let mut keys = ButtonInput::default();
            for _ in 0..seconds * hz {
                update(&mut log, &mut f, &keys, Vec2::ZERO, dt);
                let status = f.boarding.eva_reel().unwrap();
                impulse += status.impulse;
                assert!((status.peak - force).abs() < 0.4, "{hz} Hz: {status:?}");
                assert!((f.boarding.eva_distance().unwrap() - TETHER_LENGTH).abs() < 0.0001);
            }
            assert!((f.boarding.velocity.length() - SUIT_SPEED).abs() < 0.0004);
            assert!(
                (impulse - seconds as f32 * force).abs() < 0.2,
                "{hz} Hz: {impulse}"
            );
            keys.press(KeyCode::KeyA);
            keys.press(KeyCode::ShiftLeft);
            for _ in 0..hz / 4 {
                update(&mut log, &mut f, &keys, Vec2::ZERO, dt);
                assert_eq!(f.boarding.eva_reel().unwrap().impulse, 0.);
            }
            assert!(f.boarding.eva_distance().unwrap() < TETHER_LENGTH - 0.1);
        }
    }
}

#[test]
fn stored_extension_cannot_launch_the_pilot_or_resist_inward_thrust() {
    for hz in RATES {
        let dt = 1. / hz as f32;
        for speed in [-12., -1., -0.01, 0., 0.01, 1., 12.] {
            for swing in [-0.01, 0., 0.01] {
                let mut reel = Reel::at(60.);
                let demand = 60.55 + speed * dt + swing;
                let (correction, impulse) = reel.constrain(60.55, demand, speed, swing, dt);
                assert!((0. ..=speed.max(0.)).contains(&impulse));
                assert!(correction >= 0. && demand - correction <= reel.reach() + 1e-5);
            }
        }
    }
}

#[test]
fn retrieval_integrates_acceleration_through_corners_and_cruise() {
    for hz in RATES {
        let dt = 1. / hz as f32;
        for distance in [0.0001, 0.1, 1.5, 8., 35., 115.] {
            let mut remaining = distance;
            let mut speed = 0.;
            let mut steps = 0;
            while remaining > 0. {
                let (travel, next) = Reel::travel(speed, remaining, dt);
                assert!((0. ..=remaining).contains(&travel));
                assert!((0. ..=ReelStatus::MAX_FEED).contains(&next));
                assert!((speed - next).abs() <= DECEL * dt + 0.0001);
                speed = next;
                remaining -= travel;
                steps += 1;
                assert!(steps < 16 * hz);
            }
            assert_eq!(speed, 0.);
            let peak = (distance * DECEL).sqrt().min(RECOVERY_SPEED);
            let expected = distance / peak + peak / DECEL;
            let elapsed = steps as f32 * dt;
            assert!(elapsed >= expected - 0.002 && elapsed <= expected + dt + 0.002);
        }
    }
}

#[test]
fn rapid_turn_near_the_end_preserves_the_stopping_distance() {
    let dt = 1. / 120.;
    let old = TETHER_LENGTH - 0.08;
    let mut reel = Reel::at(old);
    let speed = (2. * DECEL * (TETHER_LENGTH - old)).sqrt();
    let swing = 0.08;
    let demand = old + speed * dt + swing;
    let before = reel;
    reel.follow(demand, dt);
    let (distance, impulse) = reel.constrain(old, demand, speed, swing, dt);
    let reserve = (speed - impulse).powi(2) / (2. * DECEL);
    assert!(demand - distance + reserve <= TETHER_LENGTH + 0.00001);
    assert!((impulse - DECEL * dt).abs() < 0.0001);
    reel.settle(before, demand - distance, dt);
    assert_eq!(reel.deployed(), demand - distance);
    assert!(reel.tension > 0. && reel.tension < ReelStatus::WARNING);
}

#[test]
fn recovery_can_accelerate_from_rest_below_one_position_ulp() {
    let (mut log, mut f) = suit(EXIT.with_x(129.));
    f.boarding.eva.as_mut().unwrap().recovery = Recovery::Winding;
    for _ in 0..50 {
        update(
            &mut log,
            &mut f,
            &ButtonInput::default(),
            Vec2::ZERO,
            0.0005,
        );
    }
    let elapsed = 0.025;
    assert!((f.boarding.velocity.x + DECEL * elapsed).abs() < 0.0001);
    let travel = 129. - f.boarding.eva_position().unwrap().x;
    assert!((travel - 0.5 * DECEL * elapsed * elapsed).abs() < 0.0001);
}

#[test]
fn retry_clears_only_the_previous_recovery_notice() {
    let mut keys = ButtonInput::default();
    keys.press(KeyCode::KeyE);
    for msg in [super::super::RETURN_BLOCKED, "外部提醒"] {
        let (mut log, mut f) = suit(EXIT.with_x(28.));
        f.notify(msg);
        f.boarding.held = super::super::HOLD;
        update(&mut log, &mut f, &keys, Vec2::ZERO, 0.01);
        assert!(f.boarding.eva_returning());
        assert_eq!(f.notice.is_empty(), msg == super::super::RETURN_BLOCKED);
    }
}

#[test]
fn a_fast_turn_cannot_stall_retrieval_or_spend_two_motor_ticks() {
    let (_, mut f) = suit(EXIT.with_x(40.));
    let pilot = f.boarding.eva.as_mut().unwrap();
    pilot.recovery = Recovery::Winding;
    let original = pilot.reel;
    let before = pilot.feet;
    let yaw = pack_offset(1.1);
    let dt = 1. / 120.;
    assert_eq!(pilot.try_reel(yaw, 0.05, 0., dt), ReelStep::Feeding);
    pilot.reel = original;
    assert_eq!(pilot.retrieve(yaw, 0.05, 0., dt), ReelStep::Advanced);
    assert_eq!(pilot.socket_offset, pack_offset(0.));
    assert!((before.distance(pilot.feet) - 0.05).abs() < 1e-5);
    assert!(!pilot.reel.waiting);
    assert!(pilot.reel.rate < 0.);
    assert!((pilot.reel.deployed() - original.deployed() - pilot.reel.rate * dt).abs() < 1e-5);
}

#[test]
fn releasing_trim_finishes_the_stop_while_free_flight_preserves_momentum() {
    for hz in [15, 60, 120, 144] {
        let dt = 1. / hz as f32;
        let feet = EXIT.with_x(30.);
        let (mut log, mut f) = suit(feet);
        let mut keys = ButtonInput::default();
        keys.press(KeyCode::KeyQ);
        keys.press(KeyCode::KeyD);
        keys.press(KeyCode::ShiftLeft);
        for _ in 0..hz {
            update(&mut log, &mut f, &keys, Vec2::ZERO, dt);
        }
        assert!((f.boarding.velocity.x - 0.45).abs() < 1e-5);
        let rest = ButtonInput::default();
        for _ in 0..hz {
            update(&mut log, &mut f, &rest, Vec2::ZERO, dt);
        }
        assert_eq!(f.boarding.velocity, Vec3::ZERO);
        assert!((f.boarding.eva_position().unwrap().x - feet.x - 0.45).abs() < 0.0005);
        let mut drive = ButtonInput::default();
        drive.press(KeyCode::KeyD);
        for _ in 0..hz {
            update(&mut log, &mut f, &drive, Vec2::ZERO, dt);
        }
        let velocity = f.boarding.velocity;
        assert!((velocity.x - 3.).abs() < 0.0001);
        for _ in 0..hz {
            update(&mut log, &mut f, &rest, Vec2::new(3., 0.), dt);
        }
        assert_eq!(f.boarding.velocity, velocity);
    }
}

#[test]
fn full_return_shares_acceleration_with_the_winch_then_brakes_unopposed() {
    for hz in RATES {
        let (mut log, mut f) = radial_suit(100., Vec3::ZERO);
        f.boarding.eva.as_mut().unwrap().recovery = Recovery::Winding;
        let dt = 1. / hz as f32;
        let mut speed = 0.;
        let mut impulse = 0.;
        let mut peak = 0_f32;
        for _ in 0..12 * hz {
            update(&mut log, &mut f, &ButtonInput::default(), Vec2::ZERO, dt);
            let status = f.boarding.eva_reel().unwrap();
            let next = f.boarding.velocity.length();
            assert!((next - speed).abs() <= (DECEL + 0.01) * dt);
            if next < speed - 0.0001 {
                assert!(status.peak < 0.001);
            }
            peak = peak.max(status.peak);
            impulse += status.impulse;
            speed = next;
            if f.boarding.eva.as_ref().unwrap().cycle < 1. {
                break;
            }
        }
        assert!(f.boarding.eva.as_ref().unwrap().cycle < 1.);
        assert_eq!(speed, 0.);
        // The return path aims the feet at EXIT. The socket sits a
        // few decimetres behind that axis, so the projection is < 1.
        assert!((peak - MASS * DECEL * 0.5).abs() < 0.01, "{hz} Hz: {peak}");
        let expected = 0.5 * MASS * RECOVERY_SPEED;
        assert!((impulse - expected).abs() < 0.1, "{hz} Hz: {impulse}");
    }
}

#[test]
fn alternating_yaw_at_the_end_stop_preserves_the_braking_impulse() {
    let mut shortest = TETHER_LENGTH;
    let mut longest = 0_f32;
    for hz in RATES {
        let (mut log, mut f) = radial_suit(TETHER_LENGTH - 0.07, Vec3::X);
        let dt = 1. / hz as f32;
        let mut last = 0.;
        let mut impulse = 0.;
        let mut peak = 0_f32;
        for i in 1..=2 * hz {
            // Integrate the same mouse motion, even at odd frame rates.
            let target = -300. * (std::f32::consts::TAU * i as f32 * dt).sin();
            let mouse = Vec2::X * (target - last);
            last = target;
            let before = f.boarding.velocity.length();
            update(&mut log, &mut f, &ButtonInput::default(), mouse, dt);
            let status = f.boarding.eva_reel().unwrap();
            assert!(f.boarding.velocity.length() <= before + 0.000001);
            peak = peak.max(status.peak);
            assert!(f.boarding.eva_distance().unwrap() <= TETHER_LENGTH);
            impulse += status.impulse;
        }
        assert!((peak - MASS * DECEL).abs() < 0.02, "{hz} Hz: {peak}");
        assert!((impulse - MASS).abs() < 0.001);
        assert!(f.boarding.velocity.length() < 0.0001);
        let end = f.boarding.eva_distance().unwrap();
        shortest = shortest.min(end);
        longest = longest.max(end);
    }
    assert!(longest - shortest < 0.01);
}

#[test]
fn an_inward_turn_releases_braking_room_and_a_hard_stop_removes_only_radial_momentum() {
    let mut reel = Reel::at(TETHER_LENGTH);
    let dt = 1. / 120.;
    let swing = -0.008;
    let speed = 0.2;
    let demand = TETHER_LENGTH + swing + speed * dt;
    reel.follow(demand, dt);
    assert_eq!(
        reel.constrain(TETHER_LENGTH, demand, speed, swing, dt),
        (0., 0.)
    );

    for hz in RATES {
        let (mut log, mut f) = radial_suit(TETHER_LENGTH, Vec3::new(6., 8., 0.));
        let dt = 1. / hz as f32;
        update(&mut log, &mut f, &ButtonInput::default(), Vec2::ZERO, dt);
        let status = f.boarding.eva_reel().unwrap();
        assert!((f.boarding.velocity.length() - 8.).abs() < 0.0001);
        assert!(f.boarding.eva_distance().unwrap() <= TETHER_LENGTH);
        // Include the small centripetal impulse after the impact.
        assert!(
            (MASS * 6. ..MASS * (6. + dt)).contains(&status.impulse),
            "{hz} Hz: {status:?}"
        );
    }
}

#[test]
fn a_turn_across_the_position_precision_boundary_stays_within_reach() {
    // A measured yaw step near x=129 m. The first projection can miss
    // by two ULPs of cable length, even when the final span is straight.
    let base = Vec3::new(128.8786, 4.9395323, -12.329779);
    let feet = base + Vec3::new(0.22548991, 1.1399999, -0.24774845) - pack_offset(-0.55);
    let (_, mut f) = suit(feet);
    let s = f.boarding.eva.as_mut().unwrap();
    s.socket_offset = pack_offset(-0.55);
    s.reel = Reel::at(TETHER_LENGTH);
    let offset = pack_offset(-0.575);
    let mut velocity = Vec3::new(-0.34431008, 5.04769, 0.003812599);
    let dt = 0.0067633847;
    let travel = velocity * dt;
    assert!(s.fly(&mut velocity, travel, offset, dt));
    assert!(s.cable.length(s.feet + offset) <= s.reel.reach());
    assert!(velocity.y > 5.);
}

#[test]
fn winch_load_begins_only_after_taking_up_the_last_slack() {
    for hz in [120, 144, 240, 500] {
        let dt = 1. / hz as f32;
        for drift in [0., 2., 9.75] {
            let mut reel = Reel::at(80. + ReelStatus::SLACK);
            let catch = (reel.deployed() - 80.) / (ReelStatus::MAX_TAKE_UP - drift);
            let mut impulse = 0_f64;
            let mut old = 80.;
            for tick in 1..=hz {
                let t = tick as f32 * dt;
                let length = 80. - drift * t;
                let prior = reel;
                assert!(reel.recover(old, length, DECEL, dt));
                let mut load = FrameLoad::default();
                load.sample(reel);
                reel.finish_frame(prior, dt, load);
                let status = reel.status(length);
                impulse += f64::from(status.impulse);
                let active = (t - catch).max(0.);
                let expected = 0.5 * MASS * DECEL * active;
                assert!((impulse - f64::from(expected)).abs() < 0.001);
                if t < catch - 0.00001 {
                    assert_eq!(status.tension, 0.);
                    assert_eq!(status.peak, 0.);
                }
                if active > 0.00001 {
                    let extension = 0.5 * DECEL / SPRING * (1. - (-SPRING * active / DAMPER).exp());
                    assert_eq!(status.tension, 0.5 * MASS * DECEL);
                    assert!((length - status.paid_out - extension).abs() < 0.00001);
                }
                old = length;
            }
        }
    }
}

#[test]
fn coasting_onto_the_brake_curve_integrates_only_the_loaded_fraction() {
    for hz in [120, 144, 240, 500] {
        let dt = 1. / hz as f32;
        for speed in [0.25, 2., 6., 9.] {
            for fraction in [0.1, 0.25, 0.5, 0.75, 0.9] {
                let stopping = speed * speed / (2. * DECEL);
                let old = TETHER_LENGTH - stopping - speed * dt * fraction;
                let coast = (TETHER_LENGTH - old - stopping) / speed;
                let active = dt - coast;
                let demand = old + speed * dt;
                let mut reel = Reel::at(old);
                reel.follow(demand, dt);
                let (correction, impulse) = reel.constrain(old, demand, speed, 0., dt);
                let mut load = FrameLoad::default();
                load.sample(reel);
                assert!((correction - 0.5 * DECEL * active * active).abs() < 0.000005);
                assert!((impulse - DECEL * active).abs() < 1e-6);
                assert!((load.impulse - MASS * DECEL * active).abs() < 0.0001);
                assert_eq!(load.peak, MASS * DECEL);
            }
        }
    }
}

#[test]
fn tight_turn_load_includes_the_radial_catch_and_the_entire_arc() {
    let dt = 1. / 120.;
    let mut reel = Reel::at(TETHER_LENGTH);
    // A deflection adds a component normal to the plane of the turn.
    // Only the original in-plane component contributes to the arc.
    let mut velocity = Vec3::new(3., 8., 6.);
    let from = Vec3::X * 0.2;
    let to = from + velocity.with_z(0.) * dt;
    let angle = to.y.atan2(to.x);
    assert!(reel.redirect(from, to, &mut velocity, dt));
    assert!(velocity.dot(to).abs() < 1e-6);
    assert!((velocity.length() - 10.).abs() < 1e-6);
    let mut load = FrameLoad::default();
    load.sample(reel);
    assert_eq!(velocity.z, 6.);
    assert!((load.impulse - MASS * (3. + 8. * angle)).abs() < 0.0002);
}

#[test]
fn loaded_absorber_stops_at_maximum_extension_without_rebound() {
    let dt = 1. / 120.;
    let stretch = 0.55;
    let speed = 0.15;
    let (impulse, correction, _) = absorb(stretch, stretch + speed * dt, speed, speed, dt);
    // On a fixed drum the first maximum occurs at x'(t) = 0.
    let b = speed + FREQUENCY * stretch;
    let stop = speed / (FREQUENCY * b);
    let maximum = (stretch + b * stop) * (-FREQUENCY * stop).exp();
    assert!(stop < dt);
    assert_eq!(impulse, speed);
    assert!((stretch + speed * dt - correction - maximum).abs() < 1e-7);
}

#[test]
fn a_projection_releasing_slack_keeps_the_impulse_but_clears_live_tension() {
    let dt = 1. / 120.;
    let before = Reel::at(60.);
    let mut reel = before;
    let mut velocity = Vec3::X;
    assert!(reel.redirect(Vec3::X, Vec3::X, &mut velocity, dt));
    reel.settle(before, 59.5, dt);
    let mut load = FrameLoad::default();
    load.sample(reel);
    reel.finish_frame(before, dt, load);
    let status = reel.status(59.5);
    assert!(status.slack > 0.);
    assert_eq!(status.tension, 0.);
    assert_eq!(status.impulse, MASS);
    assert_eq!(status.peak, MASS / dt);
    assert_eq!(status.rate, -ReelStatus::MAX_TAKE_UP);
}

#[test]
fn saturated_recovery_payout_integrates_until_the_clutch_opens() {
    // An outward leg near the feed limit leaves only 63/128 m/s
    // to unload the initial 1/8 m stretch. Tension falls linearly
    // from 20 N to zero at 1/252 s, then remains zero.
    let dt = 1. / 128.;
    let start = 64.;
    let length = start + (ReelStatus::MAX_FEED - 63. / 128.) * dt;
    let mut reel = Reel::at(start - 0.125);
    assert!(reel.recover(start, length, 0., dt));
    let status = reel.status(length);
    assert_eq!(status.rate, ReelStatus::MAX_FEED);
    assert_eq!(status.tension, 0.);
    assert_eq!(status.peak, 20.);
    assert!((status.impulse - 10. / 252.).abs() < 1e-6);
}

#[test]
fn stowing_the_service_loop_matches_the_drum_speed_at_both_ends() {
    for speed in [-8., 8.] {
        for hz in [128, 256, 512, 1024] {
            let dt = 1. / hz as f32;
            let start = if speed > 0. { 107. } else { 111. };
            let mut reel = Reel::at(start);
            reel.follow(start, 1.);
            let mut rate = speed;
            for tick in 1..=hz / 2 {
                let length = start + tick as f32 * dt * speed;
                reel.follow(length, dt);
                assert!((reel.rate - rate).abs() <= 24. * dt);
                assert!(reel.rate.abs() >= 0.82 * speed.abs() - 1e-4);
                assert!(reel.rate.abs() <= speed.abs() + 1e-4);
                let slack = reel.status(length).slack;
                if length <= 108. {
                    assert!((slack - ReelStatus::SLACK).abs() < 1e-5);
                } else if length >= 110. {
                    assert_eq!(slack, 0.);
                }
                rate = reel.rate;
            }
        }
    }
}
