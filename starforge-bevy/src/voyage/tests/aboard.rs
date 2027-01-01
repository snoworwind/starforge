//! Exercise a visitor's controls through fly. Only the captain's pose and
//! permissions are supplied directly, without a socket or a second client.
use super::*;
use crate::voyage::crew;

fn board(app: &mut App, landed: bool) {
    let mut captain = Journal::new(3);
    captain.ship.yaw = 0.83;
    if landed {
        land(&mut captain);
    }
    let pose = squad::Pose {
        ship: captain.ship,
        walker: None,
        landed,
        variant: 1,
        paint: [120, 170, 220],
        trim: [32, 64, 96],
        bank: 0.,
        utc: 1_767_225_600.,
        velocity: bevy::math::DVec3::ZERO,
        capture_nav: None,
        clock: 0,
        thrust: 0.,
    };
    app.world_mut().resource_scope(|world, mut f: Mut<Flight>| {
        crew::join(&mut world.resource_mut::<Passport>(), &mut f, 7, &pose, 0);
    });
    assert!(log(app).valid());
    assert_eq!(cabin(app).aboard, 7);
}

fn cabin(app: &App) -> squad::Cabin {
    let frame = crew::advertise(
        app.world().resource::<Flight>(),
        app.world().resource::<Passport>(),
    );
    assert!(frame.valid(), "{frame:?}");
    frame
}

fn feet(app: &App) -> Vec3 {
    let log = log(app);
    boarding::deck::local(log.ship, log.walker.unwrap())
}

fn ride(app: &mut App, floor: f32) {
    let start = feet(app).y;
    input(app, Some(KeyE), 20);
    assert!(app.world().resource::<Flight>().boarding.busy());
    let midway = feet(app).y;
    assert!(start.min(floor) < midway && midway < start.max(floor));
    input(app, None, 25);
    assert!(!app.world().resource::<Flight>().boarding.busy());
    assert!((feet(app).y - floor).abs() < 0.001);
    assert!(log(app).valid());
}

fn bridge() -> App {
    let mut app = simulation();
    board(&mut app, false);
    assert!((feet(&app).y - ships::LOWER_DECK).abs() < 0.001);
    input(&mut app, Some(KeyW), 38);
    assert!(feet(&app).xz().distance(boarding::deck::INNER) < 0.3);
    ride(&mut app, ships::UPPER_DECK);
    app
}

#[test]
fn visitor_can_ride_the_inner_lift_but_cannot_take_the_captains_chair() {
    let mut app = bridge();
    let ship = log(&app).ship.world();
    input(&mut app, Some(KeyD), 26);
    assert!(feet(&app).xz().distance(Vec2::new(0., -17.35)) < 0.2);
    input(&mut app, Some(KeyE), 35);
    assert!(!cabin(&app).seated);
    assert!(boarding::inside(log(&app)));
    for key in [KeyL, KeyJ, KeyI, Space] {
        input(&mut app, Some(key), 8);
        let f = app.world().resource::<Flight>();
        assert!(f.course.is_none() && f.gate.is_none() && !f.cockpit);
        assert_eq!(log(&app).ship.world(), ship);
    }
    input(&mut app, Some(KeyA), 26);
    ride(&mut app, ships::LOWER_DECK);
}

#[test]
fn only_a_seated_and_authorized_visitor_sends_flight_inputs() {
    let mut app = bridge();
    let ship = log(&app).ship.world();
    input(&mut app, Some(KeyD), 21);
    input(&mut app, Some(KeyW), 11);
    // Turn from the airlock heading to look down at the port seat.
    app.world_mut()
        .resource_mut::<AccumulatedMouseMotion>()
        .delta = Vec2::new(341., 109.);
    input(&mut app, None, 2);
    app.world_mut()
        .resource_mut::<AccumulatedMouseMotion>()
        .delta = Vec2::ZERO;
    input(&mut app, None, 3);
    let seat = boarding::Place::Port;
    assert_eq!(boarding::aim(log(&app)), Some(seat));
    app.world_mut()
        .resource_mut::<Flight>()
        .crew
        .occupied
        .push(seat);
    input(&mut app, Some(KeyE), 1);
    assert_eq!(app.world().resource::<Flight>().boarding.place(), None);
    app.world_mut()
        .resource_mut::<Flight>()
        .crew
        .occupied
        .clear();
    input(&mut app, None, 1);
    input(&mut app, Some(KeyE), 20);
    assert_eq!(cabin(&app).rest, Some(seat));
    input(&mut app, Some(KeyW), 2);
    assert_eq!(cabin(&app).controls, [0; 5]);
    app.world_mut().resource_mut::<Flight>().crew.delegated = true;
    input(&mut app, Some(KeyW), 2);
    assert_eq!(cabin(&app).controls, [0; 5]);
    input(&mut app, None, 1);
    input(&mut app, Some(KeyW), 2);
    assert_eq!(cabin(&app).controls, [100, 0, 0, 0, 0]);
    input(&mut app, Some(ArrowLeft), 1);
    assert_eq!(cabin(&app).controls, [0, 0, 0, -100, 0]);
    input(&mut app, Some(KeyE), 20);
    assert_eq!(cabin(&app).rest, None);
    let before = feet(&app);
    input(&mut app, Some(KeyS), 3);
    assert!(feet(&app).distance(before) > 0.2);
    assert_eq!(cabin(&app).controls, [0; 5]);
    assert_eq!(log(&app).ship.world(), ship);
}

#[test]
fn touchdown_unlocks_the_outer_lift_for_a_surface_sample_and_return() {
    let mut app = simulation();
    board(&mut app, false);
    input(&mut app, Some(KeyS), 20);
    assert!((8.3..8.6).contains(&feet(&app).x));
    input(&mut app, Some(KeyE), 10);
    assert!(!app.world().resource::<Flight>().boarding.busy());
    // Deliver the captain's touchdown in the same local frame as the approach.
    app.world_mut().resource_scope(|world, mut f: Mut<Flight>| {
        let log = &mut world.resource_mut::<Passport>().log;
        let before = log.ship;
        land(log);
        boarding::carry(log, &mut f, before);
    });
    let site = log(&app).ship.world();
    assert_eq!(log(&app).mode, Mode::Walk);
    input(&mut app, Some(KeyR), 20);
    assert_eq!(log(&app).samples, 0);
    input(&mut app, Some(KeyS), 12);
    ride(&mut app, ships::PLATFORM_FLOOR);
    assert!(boarding::deck::on_platform(log(&app)));
    input(&mut app, Some(KeyR), 20);
    assert_eq!(log(&app).samples, 0);
    input(&mut app, Some(KeyS), 26);
    assert!(!boarding::deck::on_platform(log(&app)));
    assert!(!boarding::inside(log(&app)));
    let frame = cabin(&app);
    assert!(frame.outside && frame.local.is_none());
    input(&mut app, Some(KeyR), 20);
    assert_eq!(log(&app).samples, 1 << 3);
    input(&mut app, Some(KeyW), 26);
    ride(&mut app, ships::LOWER_DECK);
    assert!(cabin(&app).outside);
    input(&mut app, Some(KeyW), 52);
    assert!(boarding::inside(log(&app)) && !cabin(&app).outside);
    assert_eq!(log(&app).ship.world(), site);
    assert_eq!(log(&app).samples, 1 << 3);
}

#[test]
fn visiting_a_landed_ship_preserves_the_owners_deck_and_chart_on_disk() {
    if !isolated_saves("aboard::visiting_a_landed_ship_preserves_the_owners_deck_and_chart_on_disk")
    {
        return;
    }
    let mut app = decks();
    let name = "parked-ship";
    app.world_mut().resource_mut::<Passport>().home = Some(name.into());
    input(&mut app, Some(Digit5), 1);
    input(&mut app, Some(F5), 1);
    assert_eq!(log(&app).plotted, Some((4, 0)));
    input(&mut app, Some(Digit4), 1);
    let home = log(&app).clone();
    let latest = app.world().resource::<Flight>().plotted();
    assert_eq!(latest, Some((3, 0)));
    board(&mut app, true);
    assert!(boarding::deck::on_platform(log(&app)));
    // Holding E across the transfer must not start the new ship's lift.
    input(&mut app, Some(KeyE), 10);
    assert!(!app.world().resource::<Flight>().boarding.busy());
    input(&mut app, None, 1);
    ride(&mut app, ships::LOWER_DECK);
    input(&mut app, Some(Digit7), 1);
    let elapsed = log(&app).elapsed;
    input(&mut app, Some(F5), 1);
    let saved = journal::read(&journal::path(name)).unwrap().unwrap();
    assert!((saved.elapsed - elapsed).abs() < 1e-6);
    assert!(saved.berth.is_none());
    assert_eq!(saved.plotted, latest);
    assert_eq!(saved.sim.state.body, home.ship.body);
    assert!(saved.ship.world().distance(home.ship.world()) < 0.001);
    assert!(
        saved
            .walker
            .unwrap()
            .world()
            .distance(home.walker.unwrap().world())
            < 0.001
    );
    assert_eq!(log(&app).ship.body, 3);
    assert_eq!(cabin(&app).park.unwrap().body, home.ship.body);
    app.world_mut().resource_scope(|world, mut f: Mut<Flight>| {
        crew::leave(&mut world.resource_mut::<Passport>(), &mut f);
    });
    assert!(!app.world().resource::<Flight>().crew.aboard());
    assert_eq!(
        log(&app).walker.unwrap().world(),
        home.walker.unwrap().world()
    );
    assert_eq!(app.world().resource::<Flight>().plotted(), latest);
}

#[test]
fn captain_brake_requires_remote_release_before_landing() {
    let mut app = simulation();
    let send = |app: &mut App, landing| {
        app.world_mut().resource_mut::<Flight>().crew.remote = Some(squad::Cabin {
            landing,
            ..default()
        })
    };
    send(&mut app, true);
    input(&mut app, Some(KeyX), 3);
    send(&mut app, true);
    input(&mut app, None, 3);
    assert!(app.world().resource::<Flight>().course.is_none());
    assert_eq!(log(&app).sim.stage, dynamics::Stage::Idle);
    send(&mut app, false);
    input(&mut app, None, 1);
    send(&mut app, true);
    input(&mut app, None, 2);
    assert_eq!(log(&app).sim.stage, dynamics::Stage::Approach);
}

#[test]
fn remote_can_land_while_the_captain_walks() {
    let mut app = simulation();
    input(&mut app, Some(KeyE), 50);
    input(&mut app, Some(KeyL), 1);
    assert!(app.world().resource::<Flight>().course.is_none());
    let before = feet(&app);
    app.world_mut().resource_mut::<Flight>().crew.remote = Some(squad::Cabin {
        landing: true,
        ..default()
    });
    input(&mut app, None, 2);
    assert_eq!(log(&app).sim.stage, dynamics::Stage::Approach);
    assert!(before.distance(feet(&app)) < 0.01);
}

#[test]
fn copilot_can_steer_boost_and_brake_but_captain_has_priority() {
    let mut app = simulation();
    app.world_mut().resource_mut::<Passport>().log.ship.pitch = 0.;
    let start = log(&app).ship;
    let thrust = squad::Cabin {
        controls: [100, 100, 100, -100, -100],
        ..default()
    };
    let boosted = squad::Cabin {
        boost: true,
        ..thrust
    };
    let send = |app: &mut App, frame| {
        app.world_mut().resource_mut::<Flight>().crew.remote = Some(frame);
    };
    let speed = |app: &App| app.world().resource::<Flight>().velocity.length();

    let mut normal = simulation();
    normal.world_mut().resource_mut::<Passport>().log.ship.pitch = 0.;
    send(&mut normal, thrust);
    input(&mut normal, None, 5);
    send(&mut app, boosted);
    input(&mut app, None, 5);
    let ship = log(&app).ship;
    assert!((ship.yaw - start.yaw).sin() > 0. && ship.pitch > start.pitch);
    let v = app.world().resource::<Flight>().velocity;
    assert!(v.x > 0. && v.y > 0. && v.z < 0.);
    assert!(ship.altitude > start.altitude);
    assert!(speed(&app) > speed(&normal));

    send(
        &mut app,
        squad::Cabin {
            brake: true,
            ..boosted
        },
    );
    input(&mut app, None, 45);
    assert!(speed(&app) < v.length() * 0.2);

    // The captain can reverse against both the visitor's thrust and brake.
    let forward = squad::Cabin {
        controls: [100, 0, 0, 0, 0],
        boost: true,
        ..default()
    };
    send(
        &mut app,
        squad::Cabin {
            brake: true,
            ..forward
        },
    );
    input(&mut app, Some(KeyS), 10);
    let f = app.world().resource::<Flight>();
    // Reversing under the captain's authority cannot fire the main plume.
    assert!(f.velocity.z > 0.);
    assert_eq!(f.thrust, 0.);
    let reverse_speed = f.velocity.length();
    send(&mut app, forward);
    input(&mut app, Some(KeyX), 45);
    assert!(speed(&app) < reverse_speed * 0.2);
    assert!(app.world().resource::<Flight>().crew.braking);
}

#[test]
fn copilot_lands_and_can_only_take_off_after_everyone_is_inside_and_acknowledges() {
    let mut app = simulation();
    {
        let p = &mut app.world_mut().resource_mut::<Passport>().log.ship;
        p.pitch = 0.;
        p.altitude = terrain::height(p.body, p.up) + 160.;
    }
    app.world_mut().resource_mut::<Flight>().crew.remote = Some(squad::Cabin {
        landing: true,
        ..default()
    });
    input(&mut app, None, 1);
    assert!(matches!(
        app.world().resource::<Flight>().course,
        Some(Course::Descent { .. })
    ));
    app.world_mut().resource_mut::<Flight>().crew.remote = None;
    input(&mut app, None, 1);
    assert_eq!(log(&app).sim.stage, dynamics::Stage::Approach);
    for _ in 0..1000 {
        input(&mut app, None, 1);
        if log(&app).ground() {
            break;
        }
    }
    assert_eq!(log(&app).mode, Mode::Landed);
    let site = log(&app).ship;

    // Stand in for the network's per-frame manifest and seal acknowledgements.
    {
        let mut f = app.world_mut().resource_mut::<Flight>();
        f.crew.manifest = vec!["Copilot".into(), "Explorer".into()];
        f.crew.lock = true;
        f.crew.remote = Some(squad::Cabin {
            controls: [0, 0, 100, 0, 0],
            lift: true,
            ..default()
        });
    }
    input(&mut app, None, 10);
    let f = app.world().resource::<Flight>();
    assert_eq!(log(&app).mode, Mode::Landed);
    assert!(f.course.is_none() && f.liftoff == 0. && f.crew.seal == 0);

    app.world_mut().resource_mut::<Flight>().crew.lock = false;
    input(&mut app, None, 10);
    let f = app.world().resource::<Flight>();
    assert_ne!(f.crew.seal, 0);
    assert!(!f.crew.ready && f.course.is_none());
    assert_eq!(log(&app).mode, Mode::Landed);
    assert_eq!(log(&app).ship.world(), site.world());

    app.world_mut().resource_mut::<Flight>().crew.ready = true;
    input(&mut app, None, 1);
    assert_eq!(log(&app).sim.stage, dynamics::Stage::Atmosphere);
    app.world_mut().resource_mut::<Flight>().crew.remote = None;
    input(&mut app, None, 300);
    assert_eq!(log(&app).mode, Mode::Flight);
    assert!(app.world().resource::<Flight>().course.is_none());
    assert!((log(&app).ship.altitude - site.altitude - 80.).abs() < 1.);
    assert!(log(&app).valid());
}

#[test]
fn a_rider_between_two_decks_is_already_behind_the_seal() {
    let mut app = bridge();
    app.world_mut().resource_scope(|world, mut f: Mut<Flight>| {
        let mut pass = world.resource_mut::<Passport>();
        let ship = pass.log.ship;
        land(&mut pass.log);
        boarding::carry(&mut pass.log, &mut f, ship);
        f.crew.seal = 7;
    });
    input(&mut app, Some(KeyE), 18);
    assert!(app.world().resource::<Flight>().boarding.busy());
    assert!(!cabin(&app).outside);
    assert_eq!(cabin(&app).seal, 7);
    input(&mut app, Some(F5), 1);
    assert!(app.world().resource::<Flight>().checkpoint > 0.);
}
