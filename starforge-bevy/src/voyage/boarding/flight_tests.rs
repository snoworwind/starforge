//! In-flight integration tests use the same inputs, clock and systems
//! as surface boarding. No save root or native window is required.
use super::*;

fn feet(app: &App) -> Vec3 {
    let log = log(app);
    boarding::deck::local(log.ship, log.walker.unwrap())
}

fn reach_lower_deck(app: &mut App) {
    for (key, ticks) in [(KeyE, 26), (KeyW, 32), (KeyE, 43)] {
        input(app, Some(key), ticks);
        assert!(log(app).valid());
        assert!(boarding::inside(log(app)));
    }
    let q = feet(app);
    assert!(q.xz().distance(Vec2::new(0., -12.)) < 0.001);
    assert!((q.y - ships::LOWER_DECK).abs() < 0.001);
}

#[test]
fn passage_preserves_the_passenger_frame_across_bodies_and_arrival() {
    let mut app = simulation();
    input(&mut app, Some(Digit7), 1);
    align_jump(&mut app);
    input(&mut app, Some(KeyJ), 1);
    reach_lower_deck(&mut app);
    input(&mut app, Some(KeyA), 60);
    let before = feet(&app);
    assert!((8.3..8.6).contains(&before.x));
    let mut prior = 0.;
    for key in [KeyE, KeyX, Space, KeyL, KeyI] {
        input(&mut app, Some(key), 8);
        let f = app.world().resource::<Flight>();
        assert!(f.course.is_some() && f.progress > prior);
        assert!(!f.boarding.busy() && f.gate.is_none());
        prior = f.progress;
    }
    for _ in 0..900 {
        let log = log(&app);
        let f = app.world().resource::<Flight>();
        let hull = Quat::from_euler(EulerRot::YXZ, log.ship.yaw, log.ship.pitch, f.bank);
        let (cam, _) = boarding::camera(log, f, Transform::IDENTITY, 50.);
        assert!((hull.inverse() * cam.translation).distance(before + Vec3::Y * 1.55) < 0.003);
        assert!((hull.inverse() * cam.rotation * Vec3::NEG_Z).distance(Vec3::Z) < 0.001);
        if f.course.is_none() {
            break;
        }
        input(&mut app, None, 1);
    }
    assert!(app.world().resource::<Flight>().course.is_none());
    assert_eq!(log(&app).ship.body, 6);
    assert!(feet(&app).distance(before) < 0.003);
    let raw = serde_json::to_vec(log(&app)).unwrap();
    let saved: Journal = serde_json::from_slice(&raw).unwrap();
    assert!(saved.valid() && boarding::inside(&saved));
    // It is safe to reload a passenger on a gas giant's orbit, never on
    // the exterior platform or on an imaginary surface.
    for position in [Vec2::new(10.9, -12.), Vec2::new(0., 50.)] {
        let mut bad = saved.clone();
        boarding::deck::place(
            bad.ship,
            bad.walker.as_mut().unwrap(),
            position,
            ships::LOWER_DECK,
        );
        assert!(!bad.valid());
    }
    for (key, ticks) in [(KeyD, 40), (KeyE, 45), (KeyS, 36), (KeyE, 35)] {
        input(&mut app, Some(key), ticks);
    }
    assert_eq!(log(&app).mode, Mode::Flight);
    assert!(log(&app).walker.is_none());
}

#[test]
fn landing_during_a_lift_ride_unlocks_the_airlock_without_ejecting_the_pilot() {
    let mut app = simulation();
    input(&mut app, Some(KeyL), 1);
    input(&mut app, Some(KeyE), 26);
    input(&mut app, Some(KeyX), 4);
    assert!(app.world().resource::<Flight>().course.is_some());
    input(&mut app, Some(KeyW), 32);
    input(&mut app, Some(KeyE), 16);
    assert!(app.world().resource::<Flight>().boarding.busy());
    app.world_mut().resource_mut::<Flight>().progress = 0.99999;
    input(&mut app, None, 1);
    assert_eq!(log(&app).mode, Mode::Walk);
    assert!(app.world().resource::<Flight>().boarding.busy());
    input(&mut app, None, 30);
    assert!(log(&app).valid() && boarding::inside(log(&app)));
    input(&mut app, Some(KeyA), 65);
    assert!(feet(&app).x > 10.);
    input(&mut app, Some(KeyE), 45);
    assert!(log(&app).valid() && !boarding::inside(log(&app)));
}

#[test]
fn cruise_and_walk_use_independent_velocities_and_helm_inputs() {
    let mut app = simulation();
    app.world_mut().resource_mut::<Flight>().cruise = 0.2;
    input(&mut app, None, 12);
    let origin = log(&app).ship;
    reach_lower_deck(&mut app);
    input(&mut app, Some(KeyW), 42);
    assert!(feet(&app).z > -4.);
    for key in [KeyJ, KeyI, KeyL, KeyP, Space, KeyX] {
        input(&mut app, Some(key), 1);
    }
    let f = app.world().resource::<Flight>();
    assert!(f.course.is_none() && f.gate.is_none() && !f.inspecting);
    assert_eq!(f.cruise, 0.2);
    assert!(f.velocity.length() > 1000. && f.boarding.velocity.length() < 0.01);
    assert!(origin.world().distance(log(&app).ship.world()) > 50000.);
    assert_eq!(origin.pitch, log(&app).ship.pitch);
    assert!(log(&app).valid());
}

#[test]
fn returning_to_the_helm_does_not_cancel_a_transfer() {
    let mut app = simulation();
    input(&mut app, Some(Digit4), 1);
    align_jump(&mut app);
    input(&mut app, Some(KeyJ), 1);
    input(&mut app, Some(KeyE), 25);
    let prior = app.world().resource::<Flight>().progress;
    input(&mut app, None, 1);
    input(&mut app, Some(KeyE), 31);
    let f = app.world().resource::<Flight>();
    assert!(log(&app).walker.is_none() && f.cockpit);
    assert!(f.course.is_some() && f.progress > prior);
    input(&mut app, None, 90);
    assert_eq!(log(&app).ship.body, 3);
    assert!(app.world().resource::<Flight>().course.is_none());
}

#[test]
fn leave_the_helm_after_liftoff_and_rest_until_hover() {
    let mut app = simulation();
    land(&mut app.world_mut().resource_mut::<Passport>().log);
    let altitude = log(&app).ship.altitude;
    input(&mut app, Some(Space), 8);
    reach_lower_deck(&mut app);
    input(&mut app, Some(KeyW), 43);
    input(&mut app, Some(KeyD), 25);
    assert_eq!(rooms::nearby(feet(&app).xz()), Some(rooms::Station::Bunk));

    let rate = |app: &App| rooms::course_rate(log(app), app.world().resource::<Flight>());
    let walking = rate(&app);
    input(&mut app, Some(KeyE), 3);
    assert!(rate(&app) > walking);
    input(&mut app, Some(KeyA), 9);
    input(&mut app, None, 2);
    assert_eq!(rate(&app), walking);

    input(&mut app, Some(KeyD), 10);
    input(&mut app, Some(KeyE), 1);
    input(&mut app, None, 30);
    assert!(app.world().resource::<Flight>().course.is_none());
    assert!((log(&app).ship.altitude - altitude - 80.).abs() < 0.001);
    assert!(log(&app).valid() && boarding::inside(log(&app)));
    assert_eq!(rooms::nearby(feet(&app).xz()), Some(rooms::Station::Bunk));
}

#[test]
fn eva_cycles_the_airlock_coasts_brakes_and_returns_to_a_safe_checkpoint() {
    let mut app = simulation();
    reach_lower_deck(&mut app);
    input(&mut app, Some(KeyA), 60);
    let anchor = feet(&app);
    let ship = log(&app).ship;
    input(&mut app, Some(KeyE), 18);
    assert!(app.world().resource::<Flight>().boarding.eva_opening() > 0.99);
    input(&mut app, None, 18);
    let position = |app: &App| {
        app.world()
            .resource::<Flight>()
            .boarding
            .eva_position()
            .unwrap()
    };
    let exterior = position(&app);
    assert!(exterior.x > 15.);
    input(&mut app, Some(Space), 10);
    let rise = position(&app);
    input(&mut app, None, 10);
    assert!(rise.y > exterior.y && position(&app).y > rise.y);
    input(&mut app, Some(KeyX), 12);
    assert!(app.world().resource::<Flight>().boarding.velocity.length() < 0.01);
    input(&mut app, Some(KeyW), 160);
    let f = app.world().resource::<Flight>();
    assert!((f.boarding.eva_distance().unwrap() - boarding::TETHER_LENGTH).abs() < 0.001);
    assert!(!boarding::first_person(log(&app), f));
    assert!(log(&app).valid() && log(&app).ship.world() == ship.world());
    let saved: Journal = serde_json::from_slice(&serde_json::to_vec(log(&app)).unwrap()).unwrap();
    assert!(saved.valid() && boarding::inside(&saved));
    input(&mut app, Some(KeyE), 180);
    assert!(
        app.world()
            .resource::<Flight>()
            .boarding
            .eva_position()
            .is_none()
    );
    assert!(log(&app).valid() && feet(&app).distance(anchor) < 0.01);
}

#[test]
fn surface_jump_is_ballistic_and_requires_a_fresh_space_press() {
    let mut app = simulation();
    app.world_mut()
        .insert_resource(Passport::preview("moon", true));
    {
        let mut pass = app.world_mut().resource_mut::<Passport>();
        let p = pass.log.walker.as_mut().unwrap();
        p.advance(DVec3::X * 80.);
        p.altitude = terrain::height(p.body, p.up);
    }
    let floor = log(&app).eye().altitude;
    input(&mut app, Some(Space), 8);
    let f = app.world().resource::<Flight>();
    assert!(f.boarding.jump_height > 2. && f.boarding.velocity.y > 0.);
    assert!(log(&app).valid());
    input(&mut app, Some(Space), 50);
    let f = app.world().resource::<Flight>();
    assert_eq!(f.boarding.jump_height, 0.);
    assert_eq!(log(&app).eye().altitude, floor);
    assert!(log(&app).valid() && log(&app).mode == Mode::Walk);
    input(&mut app, None, 1);
    input(&mut app, Some(Space), 1);
    assert!(app.world().resource::<Flight>().boarding.jump_height > 0.);
}

#[test]
fn holding_right_mouse_orbits_without_steering_a_walker_or_a_spacewalk() {
    for stage in 0..3 {
        let mut app = simulation();
        if stage == 0 {
            app.insert_resource(Passport::preview("moon", true));
            let mut pass = app.world_mut().resource_mut::<Passport>();
            let p = pass.log.walker.as_mut().unwrap();
            p.advance(DVec3::X * 80.);
            p.altitude = terrain::height(p.body, p.up);
        } else {
            reach_lower_deck(&mut app);
            if stage == 2 {
                input(&mut app, Some(KeyA), 60);
                input(&mut app, Some(KeyE), 18);
                input(&mut app, None, 18);
            }
        }
        input(&mut app, None, 10);
        let pose = |app: &App| {
            let f = app.world().resource::<Flight>();
            let log = log(app);
            let (cam, fov) = scene::camera_pose(log.eye(), log.mode, f, None);
            boarding::camera(log, f, cam, fov).0
        };
        let before = pose(&app);
        let body = log(&app).walker.unwrap();
        let cable = app.world().resource::<Flight>().boarding.eva_distance();
        let mut buttons = ButtonInput::default();
        buttons.press(MouseButton::Right);
        app.insert_resource(buttons);
        app.world_mut()
            .resource_mut::<AccumulatedMouseMotion>()
            .delta = Vec2::new(175., -36.);
        input(&mut app, None, 3);
        let after = log(&app).walker.unwrap();
        assert_eq!((body.yaw, body.pitch), (after.yaw, after.pitch));
        assert_eq!(
            cable,
            app.world().resource::<Flight>().boarding.eva_distance()
        );
        let side = pose(&app);
        assert!(side.forward().dot(*before.forward()) < 0.3, "stage {stage}");
        app.world_mut()
            .resource_mut::<ButtonInput<MouseButton>>()
            .release(MouseButton::Right);
        input(&mut app, None, 1);
        app.world_mut()
            .resource_mut::<ButtonInput<MouseButton>>()
            .clear();
        app.world_mut()
            .resource_mut::<AccumulatedMouseMotion>()
            .delta = Vec2::ZERO;
        input(&mut app, None, 14);
        let returned = log(&app).walker.unwrap();
        assert_eq!((body.yaw, body.pitch), (returned.yaw, returned.pitch));
        assert!(pose(&app).forward().dot(*before.forward()) > 0.9999);
        assert_eq!(app.world().resource::<Flight>().boarding.gaze(), Vec2::ZERO);
    }
}

#[test]
fn ground_freelook_preserves_forward_motion_and_first_person_eye() {
    let mut app = simulation();
    app.insert_resource(Passport::preview("moon", true));
    let mut buttons = ButtonInput::default();
    buttons.press(MouseButton::Right);
    app.insert_resource(buttons);
    app.world_mut().resource_mut::<Flight>().cockpit = true;
    let p = log(&app).eye();
    let f = app.world().resource::<Flight>();
    let a = scene::camera_pose(p, Mode::Walk, f, None).0;
    app.world_mut()
        .resource_mut::<AccumulatedMouseMotion>()
        .delta = Vec2::new(-260., 0.);
    input(&mut app, Some(KeyW), 2);
    let f = app.world().resource::<Flight>();
    let b = scene::camera_pose(p, Mode::Walk, f, None).0;
    assert_eq!(a.translation, b.translation);
    // The walker looks up at the airlock. A yaw orbit preserves that
    // elevation, so the two 3D view directions need not be orthogonal.
    let expected = Quat::from_rotation_y(2. * 260. * 0.003) * a.rotation;
    assert!(b.rotation.angle_between(expected) < 0.001);
    assert!(
        f.boarding
            .velocity
            .xz()
            .normalize_or_zero()
            .dot((Quat::from_rotation_y(p.yaw) * Vec3::NEG_Z).xz())
            > 0.99
    );
}
