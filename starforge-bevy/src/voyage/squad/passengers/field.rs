//! Share a lunar station over loopback while keeping the fieldwork in each
//! visitor's own journal. Drive the same key holds and checkpoints as fly.
use super::*;
use crate::voyage::{
    dynamics,
    tests::{input, simulation},
};
use KeyCode::*;

fn controls(p: &mut Pilot, keys: &[(KeyCode, usize)]) {
    let mut app = simulation();
    let mut swap = |app: &mut App| {
        std::mem::swap(
            &mut *app.world_mut().resource_mut::<Passport>(),
            &mut p.pass,
        );
        std::mem::swap(
            &mut *app.world_mut().resource_mut::<Flight>(),
            &mut p.flight,
        );
    };
    swap(&mut app);
    for &(key, frames) in keys {
        input(&mut app, Some(key), frames);
    }
    swap(&mut app);
    assert!(p.pass.log.valid());
}

#[test]
fn slow_frames_age_controls_but_a_present_car_still_carries_its_riders() {
    use boarding::deck::INNER;
    let (mut h, mut g, mut t) = open(false);
    board(&mut h, &mut g, &mut t);
    for p in [&mut h, &mut g] {
        p.stand(p.pass.log.ship, INNER, ships::UPPER_DECK);
    }
    sync(&mut h, &mut g, &mut t);
    controls(&mut h, &[(KeyE, 6)]);
    t += STEP;
    h.step(t);
    g.squad.drain(t + Duration::from_millis(410));
    let cabin = g.squad.cabins.get_mut(&1).unwrap();
    assert_eq!(cabin.0.ride, Some((boarding::LiftRide::InnerDown, 0)));
    cabin.1 = Instant::now() - Duration::from_millis(1700);
    coop::update(&mut g.squad, &mut g.pass, &mut g.flight);
    assert!(!g.flight.boarding.busy());
    g.squad.cabins.get_mut(&1).unwrap().1 = Instant::now() - Duration::from_millis(410);
    coop::update(&mut g.squad, &mut g.pass, &mut g.flight);
    assert!(g.flight.boarding.busy());
}

#[test]
fn one_e_hold_carries_both_riders_on_each_lift_over_udp() {
    use boarding::deck::INNER;
    use ships::{LOWER_DECK, PLATFORM_FLOOR, UPPER_DECK};

    let (mut h, mut g, mut t) = open(false);
    board(&mut h, &mut g, &mut t);
    land(&mut h.pass.log);
    sync(&mut h, &mut g, &mut t);
    h.pass.log.mode = Mode::Walk;
    let mut world = World::new();
    let sfx = crate::audio::Sfx::build(&mut Assets::default(), 1.);
    for (pad, from, to, offset, captain_starts) in [
        (INNER, UPPER_DECK, LOWER_DECK, 0.49, true),
        (OUTER, LOWER_DECK, PLATFORM_FLOOR, 0.41, false),
        (OUTER, PLATFORM_FLOOR, LOWER_DECK, 0.41, true),
        (INNER, LOWER_DECK, UPPER_DECK, 0.49, false),
    ] {
        for p in [&mut h, &mut g] {
            p.stand(p.pass.log.ship, pad, from);
        }
        sync(&mut h, &mut g, &mut t);
        let (starter, rider) = if captain_starts {
            (&mut h, &mut g)
        } else {
            (&mut g, &mut h)
        };
        controls(starter, &[(KeyE, 6)]);
        assert!(starter.flight.boarding.busy() && !rider.flight.boarding.busy());
        sync(&mut h, &mut g, &mut t);
        assert!(h.flight.boarding.busy() && g.flight.boarding.busy());

        // Both release all controls. Check the moving platform and its stop.
        for frame in 1..=34 {
            for p in [&mut h, &mut g] {
                assert!(boarding::interact(
                    &mut p.pass,
                    &mut p.flight,
                    &default(),
                    0.1,
                    Vec2::ZERO,
                    &mut world.commands(),
                    &sfx,
                    None,
                ));
            }
            let (a, b) = (h.feet(), g.feet());
            assert!((a.y - b.y).abs() < 0.001);
            if frame == 17 {
                assert!(from.min(to) < a.y && a.y < from.max(to));
                sync(&mut h, &mut g, &mut t);
            }
            if frame >= 17 {
                assert!((a.z - pad.y + offset).abs() < 0.001);
                assert!((b.z - pad.y - offset).abs() < 0.001);
            }
        }
        sync(&mut h, &mut g, &mut t);
        for p in [&h, &g] {
            assert!(!p.flight.boarding.busy() && p.pass.log.valid());
            assert!((p.feet().y - to).abs() < 0.001);
        }
    }
}

#[test]
fn passenger_keeps_the_captains_apron_after_liftoff_and_aborted_descent() {
    let (mut h, mut g, mut t) = open(false);
    board(&mut h, &mut g, &mut t);
    h.pass.log.ship = sites::orbit(3, 1);
    land(&mut h.pass.log);
    let from = h.pass.log.ship;
    h.pass.log.sim.reset_after_jump();
    h.flight.crew.ready = true;
    dynamics::command(&mut h.pass.log, &mut h.flight, dynamics::Command::Hover);
    assert_eq!(h.pass.log.mode, Mode::Flight);
    sync(&mut h, &mut g, &mut t);
    assert_eq!(g.flight.crew.transit, 3);
    let pad = scene::landing_site(&g.pass.log, Some(&g.flight)).unwrap();

    // The first manual pose arrives after some lateral motion.
    // The low-gravity ascent is acceleration limited. Drive through the
    // actual lunar takeoff at the simulation's 100 ms time step.
    controls(&mut h, &[(F13, 300), (KeyX, 1)]);
    assert!(h.pass.log.ship.altitude - from.altitude > 40.);
    h.pass.log.ship.advance(DVec3::X * 12.);
    sync(&mut h, &mut g, &mut t);
    assert_eq!(g.flight.crew.transit, 0);
    assert_eq!(scene::landing_site(&g.pass.log, Some(&g.flight)), Some(pad));
    assert!(h.flight.apron.unwrap().distance(from.up) < 0.001);

    controls(&mut h, &[(KeyL, 1)]);
    sync(&mut h, &mut g, &mut t);
    assert_eq!(g.flight.crew.transit, 2);
    assert!(g.flight.apron.is_none());
    let pad = scene::landing_site(&g.pass.log, Some(&g.flight)).unwrap();
    controls(&mut h, &[(KeyX, 1)]);
    sync(&mut h, &mut g, &mut t);
    assert_eq!(g.flight.crew.transit, 0);
    assert_eq!(scene::landing_site(&g.pass.log, Some(&g.flight)), Some(pad));

    for (distance, height, retained) in [(209., 199., true), (2., 199., false)] {
        let p = &mut h.pass.log.ship;
        p.advance(DVec3::X * distance);
        p.altitude = terrain::height(p.body, p.up) + height;
        h.pass.log.sim.reset_after_jump();
        controls(&mut h, &[(KeyX, 1)]);
        sync(&mut h, &mut g, &mut t);
        assert_eq!(h.flight.apron.is_some(), retained);
        assert_eq!(g.flight.apron, retained.then_some(pad));
    }
    controls(&mut h, &[(KeyL, 1)]);
    sync(&mut h, &mut g, &mut t);
    controls(&mut h, &[(KeyX, 1)]);
    sync(&mut h, &mut g, &mut t);
    assert!(g.flight.apron.is_some());
    h.pass.log.ship.altitude += 2.;
    h.pass.log.sim.reset_after_jump();
    controls(&mut h, &[(KeyX, 1)]);
    sync(&mut h, &mut g, &mut t);
    assert!(h.flight.apron.is_none() && g.flight.apron.is_none());
}

#[test]
fn passenger_verifies_captains_lunar_station_and_keeps_the_array_over_udp() {
    let (mut h, mut g, mut t) = open(false);
    let home = g.pass.log.ship.world();
    let dir = std::env::temp_dir().join(format!("starforge-lunar-array-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let file = dir.join("passenger.json");
    g.pass.test_path = Some(file.clone());
    board(&mut h, &mut g, &mut t);

    let from = h.pass.log.ship;
    let to = sites::orbit(3, 1);
    let bit = sites::flag(3, 1);
    trajectory(
        Course::Passage {
            from,
            to,
            km: 384400.,
        },
        &mut h.pass.log,
        1.,
    );
    trajectory(Course::Descent { from: to }, &mut h.pass.log, 1.);
    sync(&mut h, &mut g, &mut t);
    assert!(boarding::inside(&g.pass.log));

    // Both pilots take the lifts down. Only the captain has sampled.
    controls(
        &mut h,
        &[
            (KeyE, 30),
            (KeyW, 32),
            (KeyE, 45),
            (KeyA, 65),
            (KeyE, 45),
            (KeyA, 26),
            (KeyR, 20),
            (F8, 1),
        ],
    );
    controls(&mut g, &[(KeyS, 15), (KeyE, 45), (KeyS, 26), (F8, 1)]);
    sync(&mut h, &mut g, &mut t);
    for p in [&h, &g] {
        assert!(p.flight.panel == Panel::Radio && p.flight.bridge.desk);
        assert!(!boarding::inside(&p.pass.log) && !boarding::deck::on_platform(&p.pass.log));
        assert!(p.flight.crew.ground_crew);
        assert_eq!(sites::near(p.pass.log.eye()), Some(1));
    }
    assert!(h.flight.crew.lock);
    assert_eq!(h.pass.log.sites, bit);
    assert_eq!(g.pass.log.sites, 0);
    let name = json!({"Atlas":{"Name":"静海一号"}});
    let initial = h.squad.office.state();
    g.squad.office.issue(name.clone());
    assert!(g.squad.office.pending());
    sync(&mut h, &mut g, &mut t);
    assert_eq!(h.squad.office.state(), initial);
    h.squad.office.issue(name);
    sync(&mut h, &mut g, &mut t);
    let named = g.squad.office.state();
    let key = bit.to_string();
    assert_eq!(named["atlas"]["names"][&key]["name"], "静海一号");
    assert_eq!(named["atlas"]["names"][&key]["author"], h.squad.office.me());

    // A surface sample alone does not qualify for the second signature.
    controls(&mut g, &[(F8, 1), (KeyR, 20), (F8, 1)]);
    sync(&mut h, &mut g, &mut t);
    assert_eq!(g.pass.log.sites, bit);
    let verify = json!({"Atlas":"Verify"});
    g.squad.office.issue(verify.clone());
    assert!(g.squad.office.pending());
    sync(&mut h, &mut g, &mut t);
    assert_eq!(h.squad.office.state(), named);

    // At 2.5 m/s these legs make an approximately 36 m equilateral array.
    controls(
        &mut g,
        &[
            (F8, 1),
            (KeyV, 1),
            (KeyB, 15),
            (KeyS, 144),
            (KeyB, 16),
            (KeyW, 72),
            (KeyD, 125),
            (KeyB, 16),
            (F8, 1),
        ],
    );
    sync(&mut h, &mut g, &mut t);
    assert_eq!(missions::instruments_mask(&g.pass.log).2, bit);
    assert_eq!(missions::instruments_mask(&h.pass.log).2, 0);
    g.squad.office.issue(verify.clone());
    assert!(g.squad.office.pending());
    sync(&mut h, &mut g, &mut t);
    let checked = h.squad.office.state();
    let guest = g.squad.office.me();
    assert_eq!(checked["atlas"]["names"][&key]["checked"], guest);
    assert_eq!(checked["pilots"][guest.to_string()]["credits"], 235);
    g.squad.office.issue(verify);
    assert!(g.squad.office.pending());
    sync(&mut h, &mut g, &mut t);
    assert_eq!(h.squad.office.state(), checked);

    // Automatic checkpoints during EVA already point back at the parked ship.
    let saved = journal::read(&file).unwrap().unwrap();
    g.squad.office.issue(json!({"Bridge":"Leave"}));
    sync(&mut h, &mut g, &mut t);
    assert!(!h.flight.crew.lock && !g.flight.crew.aboard());
    assert_eq!(h.squad.office.state()["atlas"], checked["atlas"]);
    let returned = journal::read(&file).unwrap().unwrap();
    for log in [&saved, &g.pass.log, &returned] {
        assert!(log.berth.is_none() && log.walker.is_none());
        assert_eq!(log.mode, Mode::Flight);
        assert!(log.ship.world().distance(home) < 0.001);
        assert_eq!((log.samples, log.sites), (1 << 3, bit));
        assert_eq!(missions::instruments_mask(log).2, bit);
        assert_eq!(log.ops.credits, 30);
    }
    assert_eq!(h.pass.log.ops.credits, 0);
    std::fs::remove_dir_all(dir).unwrap();
}
