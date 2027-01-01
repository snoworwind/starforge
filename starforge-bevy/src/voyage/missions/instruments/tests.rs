use super::*;
use KeyCode::{KeyB, KeyV, KeyZ};

fn frames(log: &mut Journal, f: &mut Flight, key: Option<KeyCode>, n: usize) -> u32 {
    let mut input = ButtonInput::default();
    if let Some(k) = key {
        input.press(k);
    }
    let mut saves = 0;
    for _ in 0..n {
        saves += u32::from(update(log, f, &input, 0.1));
        input.clear();
    }
    saves
}

fn aim(log: &mut Journal, f: &Flight) {
    let obs = Observation::at(log, f.instruments.star);
    let d = obs.reticle();
    log.ship.yaw -= d.x.to_radians();
    log.ship.pitch -= d.y.to_radians();
    assert!(Observation::at(log, f.instruments.star).error() < 0.001);
}

fn reload(log: &Journal) -> Journal {
    let copy: Journal = serde_json::from_slice(&serde_json::to_vec(log).unwrap()).unwrap();
    assert!(copy.valid());
    copy
}

#[test]
fn all_nine_skies_can_be_pointed_and_tuned_by_the_controls() {
    for b in 0..9 {
        let mut log = Journal::new(b);
        log.utc = 1_767_225_600.;
        let mut f = Flight::default();
        assert_eq!(frames(&mut log, &mut f, Some(KeyB), 40), 0);
        frames(&mut log, &mut f, Some(KeyV), 1);
        assert_eq!(f.instruments.mode, Some(Signal(b)));
        assert_eq!(frames(&mut log, &mut f, Some(KeyB), 40), 0);
        aim(&mut log, &f);
        f.velocity = Vec3::Y * 6.;
        assert_eq!(frames(&mut log, &mut f, Some(KeyB), 40), 0);
        f.velocity = Vec3::ZERO;
        frames(&mut log, &mut f, Some(KeyB), 15);
        assert!(f.instruments.progress > 0.4);
        log.ship.pitch += 0.008;
        frames(&mut log, &mut f, Some(KeyB), 1);
        assert_eq!(f.instruments.progress, 0.);
        assert_eq!(f.instruments.effective, 0.);
        frames(&mut log, &mut f, Some(KeyB), 15);
        frames(&mut log, &mut f, None, 1);
        assert_eq!(f.instruments.progress, 0.);
        assert_eq!(frames(&mut log, &mut f, Some(KeyB), 70), 1);
        assert!(log.ops.instruments.signal(b));
        let pulse = log.ops.instruments.pulse[b].unwrap();
        assert!((pulse.effective - 3. * gain(pulse.obs.error())).abs() < 1e-5);
        assert!(pulse.effective < 3.);
        assert!(reading(&log, Signal(b)).contains("周期"));
        frames(&mut log, &mut f, Some(KeyV), 1);
        assert_eq!(f.instruments.mode, Some(Spectrum(b)));
        assert_eq!(frames(&mut log, &mut f, None, 50), 0);
        let line = Observation::at(&log, f.instruments.star).shift(Vec3::ZERO);
        let mut input = ButtonInput::default();
        input.press(KeyB);
        for _ in 0..60 {
            if f.instruments.dial >= line - 3. {
                break;
            }
            assert!(!update(&mut log, &mut f, &input, 0.1));
            input.clear();
        }
        assert!((line - f.instruments.dial).abs() < 4.);
        assert_eq!(frames(&mut log, &mut f, None, 10), 0);
        frames(&mut log, &mut f, Some(KeyZ), 1);
        assert_eq!(f.instruments.progress, 0.);
        frames(&mut log, &mut f, Some(KeyB), 1);
        assert_eq!(frames(&mut log, &mut f, None, 40), 1);
        assert!(log.ops.instruments.spectrum(b));
        assert!(reading(&log, Spectrum(b)).contains("km/s"));
        assert_eq!(log.ops.credits, 30);
        assert_eq!((log.orbital, log.samples, log.sites), (0, 0, 0));
        let copy = reload(&log);
        assert!(copy.ops.instruments.signal(b) && copy.ops.instruments.spectrum(b));
        frames(&mut log, &mut f, Some(KeyV), 1);
        assert_eq!(f.instruments.mode, None);
    }
}

#[test]
fn polar_and_retrograde_observers_always_have_a_reachable_target() {
    for b in 0..9 {
        let mut log = Journal::new(b);
        for lat in [-90., -65., -23., 0., 41., 90.] {
            for lon in (0..360).step_by(15) {
                log.ship.up = nav::normal(lat, f64::from(lon));
                log.ship.east = nav::east(log.ship.up);
                let obs = Observation::acquire(&log);
                assert!(obs.valid(b));
                let pitch = log.ship.pitch - obs.reticle().y.to_radians();
                assert!((0.06..1.5).contains(&pitch));
            }
        }
    }
}

#[test]
fn doppler_projection_has_physical_units_and_sign() {
    let mut log = Journal::new(2);
    let mut f = Flight::default();
    frames(&mut log, &mut f, Some(KeyV), 1);
    aim(&mut log, &f);
    let obs = Observation::at(&log, f.instruments.star);
    let towards = obs.forward().as_vec3() * 1000.;
    let spread = obs.shift(towards) - obs.shift(-towards);
    assert!((spread - 2. * sky::KHZ_PER_KMS).abs() < 1e-5);
}

fn landed(b: usize, i: usize) -> Journal {
    let mut log = Journal::new(b);
    log.ship = sites::orbit(b, i);
    land(&mut log);
    assert!(disembark(&mut log));
    assert_eq!(sites::near(log.eye()), Some(i));
    log
}

fn walk_to_marker(log: &mut Journal, f: &mut Flight, b: usize, i: usize) {
    let field = log.ops.instruments.stations[slot(b, i)];
    let next = field.target(log.ship, f.instruments.reverse).unwrap();
    assert!(field.ready(next));
    // Follow the heading shown by the dial using the actual suit controls.
    // The pilot is free to stop as soon as the spacing is acceptable.
    let mut boots = ButtonInput::default();
    boots.press(KeyCode::KeyW);
    boots.press(KeyCode::ShiftLeft);
    for _ in 0..120 {
        let (dir, range) = field::compass(log.eye(), next);
        if range < 1.5 {
            break;
        }
        log.walker.as_mut().unwrap().yaw -= dir.x.atan2(-dir.y);
        boarding::walk(log, f, &boots, Vec2::ZERO, 0.1);
        assert!(!update(log, f, &boots, 0.1));
        boots.clear();
    }
    for _ in 0..10 {
        boarding::walk(log, f, &ButtonInput::default(), Vec2::ZERO, 0.1);
    }
    assert!(
        field.ready(log.eye()),
        "body {b} site {i} {}",
        field.spans(log.eye())
    );
    assert!(log.valid());
}

#[test]
fn all_sixteen_sites_allow_a_paused_and_resumed_three_point_survey() {
    for b in 0..5 {
        for i in 0..sites::count(b) {
            let mut log = landed(b, i);
            let mut f = Flight::default();
            frames(&mut log, &mut f, Some(KeyV), 1);
            assert_eq!(f.instruments.mode, Some(Array(b, i)));
            f.boarding.velocity = Vec3::X;
            assert_eq!(frames(&mut log, &mut f, Some(KeyB), 15), 0);
            f.boarding.velocity = Vec3::ZERO;
            assert_eq!(frames(&mut log, &mut f, Some(KeyB), 22), 1);
            assert_eq!(frames(&mut log, &mut f, None, 1), 0);
            assert_eq!(frames(&mut log, &mut f, Some(KeyB), 12), 0);
            let mut log = reload(&log);
            let mut f = Flight::default();
            frames(&mut log, &mut f, Some(KeyV), 1);
            walk_to_marker(&mut log, &mut f, b, i);
            assert_eq!(frames(&mut log, &mut f, Some(KeyB), 12), 1);
            frames(&mut log, &mut f, None, 1);
            frames(&mut log, &mut f, Some(KeyZ), 1);
            frames(&mut log, &mut f, None, 1);
            assert!(f.instruments.reverse);
            walk_to_marker(&mut log, &mut f, b, i);
            assert_eq!(frames(&mut log, &mut f, Some(KeyB), 15), 1);
            assert!(log.ops.instruments.array(b, i));
            assert_eq!(frames(&mut log, &mut f, Some(KeyZ), 20), 0);
            assert_eq!(frames(&mut log, &mut f, Some(KeyB), 20), 0);
            assert_eq!(log.ops.credits, 30);
            assert_eq!((log.samples, log.sites), (0, 0));
            let result = reading(&log, Array(b, i));
            assert!(result.contains("ms") && result.contains("m/s"));
            assert_eq!(result, reading(&reload(&log), Array(b, i)));
        }
    }
}

#[test]
fn reset_only_clears_a_partial_local_survey() {
    let mut log = landed(2, sites::CORSICA);
    testify(&mut log, Array(3, 1));
    let mut f = Flight::default();
    frames(&mut log, &mut f, Some(KeyV), 1);
    frames(&mut log, &mut f, Some(KeyB), 12);
    frames(&mut log, &mut f, None, 1);
    assert_eq!(frames(&mut log, &mut f, Some(KeyZ), 25), 1);
    assert_eq!(log.ops.instruments.stations[15].count(), 0);
    assert!(log.ops.instruments.array(3, 1));
    assert_eq!(log.ops.credits, 0);
}

#[test]
fn invalid_archives_cannot_unlock_instrument_objectives() {
    let mut log = Journal::new(2);
    for g in [Signal(2), Spectrum(2), Array(2, 0)] {
        testify(&mut log, g);
    }
    let original = reload(&log);
    log.ops.instruments.pulse[2].as_mut().unwrap().obs.star = usize::MAX;
    assert!(!log.valid());
    log = original.clone();
    log.ops.instruments.lines[2].as_mut().unwrap().dial += 50.;
    assert!(!log.valid());
    log = original.clone();
    log.ops.instruments.stations[6].points.swap(0, 2);
    log.ops.instruments.stations[6].arrivals[0] = 0;
    assert!(!log.valid());
    log = original.clone();
    log.ops.instruments.stations.swap(6, 15);
    assert!(!log.valid());
    log = original.clone();
    log.ops.instruments.stations[6].points[0] = None;
    assert!(!log.valid());
    let mut old = serde_json::to_value(original).unwrap();
    old["ops"].as_object_mut().unwrap().remove("instruments");
    let restored: Journal = serde_json::from_value(old).unwrap();
    assert!(restored.valid());
    assert!(!restored.ops.instruments.signal(2));
}

#[test]
fn menus_hidden_display_and_passengers_cannot_take_readings() {
    let mut log = Journal::new(2);
    let mut f = Flight::default();
    frames(&mut log, &mut f, Some(KeyV), 1);
    f.panel = Panel::Missions;
    frames(&mut log, &mut f, Some(KeyB), 40);
    assert_eq!(f.instruments.mode, Some(Signal(2)));
    assert_eq!(f.instruments.progress, 0.);
    f.panel = Panel::None;
    f.hidden = true;
    frames(&mut log, &mut f, Some(KeyV), 1);
    assert_eq!(f.instruments.mode, Some(Signal(2)));
    f.hidden = false;
    rooms::preview(&mut log);
    frames(&mut log, &mut f, Some(KeyV), 1);
    assert!(f.instruments.mode.is_none());
    assert_eq!(log.ops.credits, 0);
}

#[test]
fn mouse_corrections_drive_the_real_attitude_servo_without_thrust() {
    for b in 0..9 {
        let mut log = Journal::new(b);
        let mut f = Flight::default();
        frames(&mut log, &mut f, Some(KeyV), 1);
        let d = Observation::at(&log, f.instruments.star).reticle();
        let mut remaining = Vec2::new(d.x.to_radians(), d.y.to_radians());
        let origin = log.ship.world();
        let mut keys = ButtonInput::default();
        keys.press(KeyB);
        // A steady drag below the servo rate limit followed by a settling
        // interval. The instrument must neither turn nor brake the hull.
        for _ in 0..280 {
            let change = remaining.clamp_length_max(0.02);
            remaining -= change;
            steer(&mut log, &mut f, &keys, change / 0.00185, 0.1);
            update(&mut log, &mut f, &keys, 0.1);
            keys.clear();
        }
        assert!(log.ship.world().distance(origin) < 0.1);
        assert!(log.ops.instruments.signal(b), "servo at body {b}");
    }
}

#[test]
fn field_geometry_rejects_the_wrong_side_of_the_distance_limits_and_collinearity() {
    let mut a = sites::orbit(3, 0);
    a.altitude = 0.;
    let next = |metres: f64| {
        let mut q = a;
        q.advance(DVec3::X * metres);
        q
    };
    let mut field = Field::default();
    field.place(a, 0);
    assert!(!field.ready(next(27.99)));
    assert!(!field.ready(next(44.01)));
    assert!(field.ready(next(28.01)));
    field.place(next(36.), 0);
    for n in -100..100 {
        assert!(!field.ready(next(f64::from(n))));
    }
    for reverse in [true, false] {
        assert!(field.ready(field.target(a, reverse).unwrap()));
    }
}

#[test]
fn flight_rejects_geophones_on_the_lift_and_interrupts_reset_on_k() {
    use crate::voyage::tests::{input, log, simulation};
    use boarding::deck;
    let mut app = simulation();
    let mut l = landed(2, sites::CORSICA);
    let ashore = l.walker;
    deck::place(
        l.ship,
        l.walker.as_mut().unwrap(),
        deck::OUTER,
        crate::voyage::ships::PLATFORM_FLOOR,
    );
    assert!(deck::on_platform(&l));
    app.world_mut().resource_mut::<Passport>().log = l;
    let count = |app: &App| log(app).ops.instruments.stations[15].count();
    input(&mut app, Some(KeyV), 1);
    input(&mut app, Some(KeyB), 13);
    assert_eq!(count(&app), 0);
    app.world_mut().resource_mut::<Passport>().log.walker = ashore;
    input(&mut app, None, 2);
    input(&mut app, Some(KeyB), 13);
    assert_eq!(count(&app), 1);
    input(&mut app, None, 1);
    input(&mut app, Some(KeyZ), 14);
    assert!(app.world().resource::<Flight>().instruments.reset > 1.3);
    input(&mut app, Some(KeyCode::KeyK), 1);
    input(&mut app, None, 2);
    input(&mut app, Some(KeyCode::KeyK), 1);
    input(&mut app, Some(KeyZ), 17);
    assert_eq!(count(&app), 1);
    input(&mut app, None, 1);
    input(&mut app, Some(KeyZ), 17);
    assert_eq!(count(&app), 0);
}

#[test]
fn readings_need_a_visit_but_do_not_require_a_conventional_scan() {
    for g in [Signal(3), Spectrum(3), Array(3, 1)] {
        let mut log = Journal::new(2);
        testify(&mut log, g);
        assert!(log.valid() && log.orbital == 0);
        log.visits &= !(1 << 3);
        assert!(!log.valid());
    }
}

#[test]
fn repeat_exposures_preserve_the_best_measurement_and_never_pay_twice() {
    let mut log = Journal::new(2);
    let mut f = Flight::default();
    frames(&mut log, &mut f, Some(KeyV), 1);
    aim(&mut log, &f);
    log.ship.pitch += 0.027;
    assert_eq!(frames(&mut log, &mut f, Some(KeyB), 40), 1);
    let rough = log.ops.instruments.pulse[2].unwrap().effective;
    frames(&mut log, &mut f, Some(KeyCode::KeyN), 1);
    aim(&mut log, &f);
    assert_eq!(frames(&mut log, &mut f, Some(KeyB), 40), 1);
    let mut log = reload(&log);
    let best = log.ops.instruments.pulse[2].unwrap().effective;
    assert!(best > rough && best > 2.99);
    frames(&mut log, &mut f, Some(KeyCode::KeyN), 1);
    log.ship.pitch += 0.028;
    assert_eq!(frames(&mut log, &mut f, Some(KeyB), 40), 0);
    assert_eq!(log.ops.instruments.pulse[2].unwrap().effective, best);
    assert_eq!(log.ops.credits, 15);
    assert_eq!(log.orbital, 0);
    let mut keys = ButtonInput::default();
    keys.press(KeyV);
    keys.press(KeyB);
    update(&mut log, &mut f, &keys, 0.1);
    let dial = f.instruments.dial;
    frames(&mut log, &mut f, Some(KeyB), 10);
    assert_eq!(dial, f.instruments.dial);
    frames(&mut log, &mut f, None, 1);
    frames(&mut log, &mut f, Some(KeyB), 1);
    assert_eq!(dial + 2., f.instruments.dial);
    for offset in [3., 0.4, 1.5] {
        if log.ops.instruments.spectrum(2) {
            frames(&mut log, &mut f, Some(KeyCode::KeyN), 1);
        }
        f.instruments.dial = Observation::at(&log, f.instruments.star).shift(Vec3::ZERO) + offset;
        f.instruments.touched = true;
        frames(&mut log, &mut f, None, 20);
    }
    assert!((log.ops.instruments.lines[2].unwrap().residual() - 0.4).abs() < 1e-5);
    assert_eq!(log.ops.credits, 30);
}
#[test]
fn abandoning_a_second_array_never_erases_the_signed_first_survey() {
    let mut log = landed(3, 1);
    testify(&mut log, Array(3, 1));
    let mut f = Flight::default();
    let before = serde_json::to_vec(&log.ops.instruments).unwrap();
    frames(&mut log, &mut f, Some(KeyV), 1);
    frames(&mut log, &mut f, Some(KeyCode::KeyN), 1);
    assert_eq!(frames(&mut log, &mut f, Some(KeyB), 12), 0);
    assert_eq!(f.instruments.trial.count(), 1);
    f.hidden = true;
    frames(&mut log, &mut f, Some(KeyZ), 20);
    f.hidden = false;
    frames(&mut log, &mut f, Some(KeyZ), 20);
    assert!(f.instruments.retake && f.instruments.trial.count() == 1);
    frames(&mut log, &mut f, None, 1);
    frames(&mut log, &mut f, Some(KeyZ), 20);
    assert_eq!(f.instruments.trial.count(), 0);
    frames(&mut log, &mut f, Some(KeyV), 1);
    assert_eq!(before, serde_json::to_vec(&log.ops.instruments).unwrap());
    assert_eq!(log.ops.credits, 0);
}
