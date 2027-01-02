use super::*;

fn parked(body: usize) -> Journal {
    let mut log = Journal::new(body);
    land(&mut log);
    log.ship.yaw = 2.247;
    log.mode = Mode::Walk;
    log.walker = Some(log.ship);
    log
}

fn walker(log: &mut Journal, q: Vec2, deck: Deck) {
    let ship = log.ship;
    let p = log.walker.as_mut().unwrap();
    p.yaw = ship.yaw - PI;
    place(ship, p, q, deck.height(q));
}

#[test]
fn the_keel_has_headroom_but_the_six_shoes_and_hoist_are_solid() {
    let ground = Deck::Ground;
    for side in [-1., 1.] {
        for (x, z) in [(4.849, -21.975), (7.138, -2.388), (10.842, 20.988)] {
            let foot = Vec2::new(side * x, z);
            assert!(!ground.clear(foot));
            let mut q = foot + Vec2::Y * 5.;
            for _ in 0..12 {
                q = slide(ground, q, Vec2::NEG_Y * 0.992);
                assert!(ground.clear(q));
            }
            assert!(q.y > z + 1.8 && q.y < z + 2.1);
        }
    }
    let mut q = Vec2::new(0., -37.);
    for _ in 0..80 {
        q = slide(ground, q, Vec2::Y);
    }
    assert!(q.y > 39.);
    assert!(ground.clear(OUTER));
    assert!(!ground.clear(OUTER + Vec2::Y * 1.38));
    assert!(!ground.clear(OUTER - Vec2::X * 1.55));
    let side = slide(ground, OUTER + Vec2::Y * 0.88, Vec2::splat(0.66));
    assert!(side.x > OUTER.x + 0.6 && side.y < OUTER.y + 0.91);
    assert!(camera_length(Vec3::new(0., -8.75, 0.), Vec3::Y * 3.95) < 0.5);
}

#[test]
fn no_leaking_through_seats_or_out_the_open_raised_lift() {
    let mut q = INNER;
    for _ in 0..30 {
        q = slide(Deck::Passage, q, Vec2::X * 0.98);
    }
    assert!(outer_pad(q));
    assert!(q.x <= 12.10 && q.x > 12.);
    assert!(Deck::Bridge.clear(STANDING));
    for centre in [SEAT, Vec2::new(2.418, -17.842), Vec2::new(-2.418, -17.842)] {
        let mut q = Vec2::new(centre.x, -15.63);
        for _ in 0..8 {
            q = slide(Deck::Bridge, q, Vec2::NEG_Y * 0.98);
        }
        assert!(q.y - centre.y > 0.9 && q.y - centre.y < 1.02);
        assert!(Deck::Bridge.clear(q));
    }
}

#[test]
fn the_platform_and_boot_stay_together_on_each_planet() {
    use Maneuver::*;
    for body in 0..5 {
        let mut log = parked(body);
        for (action, q, deck, dest) in [
            (InnerDown, INNER, Deck::Bridge, Deck::Passage),
            (OuterDown, OUTER, Deck::Passage, Deck::Ground),
            (OuterUp, OUTER, Deck::Ground, Deck::Passage),
            (InnerUp, INNER, Deck::Passage, Deck::Bridge),
        ] {
            walker(&mut log, q, deck);
            let mut m = Transit {
                action,
                start: q,
                slot: None,
                yaw: 0.,
                pitch: 0.,
                time: 0.,
            };
            let mut last = deck.height(q);
            for i in 0..=64 {
                m.time = m.action.duration() * i as f32 / 64.;
                m.pose(log.ship, log.walker.as_mut().unwrap());
                let f = Boarding {
                    motion: Some(m),
                    ..default()
                };
                let (outer, inner) = f.lifts(&log);
                let expected = if q == OUTER {
                    APRON.lerp(TRANSFER, outer)
                } else {
                    TRANSFER.lerp(BRIDGE, inner)
                };
                let feet = local(log.ship, log.eye());
                assert!((feet.y - expected).abs() < 0.0002);
                assert!((last - feet.y).abs() < 0.24);
                last = feet.y;
                if i == 32 {
                    assert!(!stable(&log));
                }
            }
            assert!(stable(&log));
            assert_eq!(Deck::at(local(log.ship, log.eye())), dest);
            let saved = serde_json::to_vec(&log).unwrap();
            let loaded: Journal = serde_json::from_slice(&saved).unwrap();
            assert!(loaded.valid());
            assert_eq!(
                Boarding::default().lifts(&loaded),
                Boarding::default().lifts(&log)
            );
        }
    }
}

#[test]
fn valid_movement_is_independent_of_frame_rate_and_rejects_wall_saves() {
    for hz in [10, 30, 60, 144] {
        let mut log = parked(3);
        walker(&mut log, INNER, Deck::Passage);
        let mut f = Flight::default();
        let mut input = ButtonInput::default();
        input.press(KeyCode::KeyA);
        for _ in 0..hz * 5 {
            walk(&mut log, &mut f, &input, Vec2::ZERO, 1. / hz as f32);
        }
        let q = local(log.ship, log.eye());
        assert!((q.x - 10.35).abs() < 0.002);
        assert!((q.z + 12.).abs() < 0.002);
        assert!(stable(&log));
        assert!(matches!(
            Maneuver::available(&log),
            Some(Maneuver::OuterDown)
        ));
        walker(&mut log, SEAT, Deck::Bridge);
        assert!(!stable(&log));
        walker(&mut log, Vec2::new(8., -12.), Deck::Bridge);
        assert!(!stable(&log));
    }
}

#[test]
fn shared_lifts_keep_eight_suits_clear_of_each_other_and_both_landings() {
    for (centre, opposite) in [(OUTER, Deck::Ground), (INNER, Deck::Bridge)] {
        let offset = |slot| lift_offset(centre == OUTER, slot);
        assert_eq!(offset(None), Vec2::ZERO);
        for index in 0..8 {
            let q = centre + offset(Some(index));
            assert!(Deck::Passage.clear(q) && opposite.clear(q), "{q}");
            for other in 0..index {
                assert!(offset(Some(index)).distance(offset(Some(other))) > 0.75);
            }
        }
    }
}

#[test]
fn an_early_arrival_stays_on_the_same_car_until_our_next_landing() {
    let mut log = parked(3);
    walker(&mut log, INNER, Deck::Bridge);
    let mut f = Flight::default();
    f.crew.lift_slot = Some(1);
    share_lift(&log, &mut f, 2, (LiftRide::InnerDown, 0));
    let mut cabin = squad::Cabin {
        enabled: true,
        local: Some([0., TRANSFER, -12.49, 0.]),
        ..default()
    };
    assert!(f.boarding.same_lift(2, &cabin));
    assert!(!f.boarding.same_lift(3, &cabin));
    cabin.local = Some([2., TRANSFER, -12.49, 0.]);
    assert!(!f.boarding.same_lift(2, &cabin));
    cabin.local = Some([0., BRIDGE, -12.49, 0.]);
    assert!(!f.boarding.same_lift(2, &cabin));
}

#[test]
fn recovering_from_a_stall_walks_the_trunk_without_cutting_across_chairs() {
    // Measured between consecutive pilot frames 297 and 298 in finalpair.
    let mut point = Vec3::new(0., BRIDGE, -11.51);
    let target = Vec3::new(0., BRIDGE, -14.195);
    for _ in 0..3 {
        let next = deck::catch_up(point, target, 0.1);
        assert!((0.8..0.91).contains(&point.distance(next)));
        point = next;
    }
    assert_eq!(point, target);
    let left = Vec3::new(-1.2, BRIDGE, -17.8);
    let right = left.with_x(1.2);
    assert_eq!(deck::catch_up(left, right, 0.1), right);
    let car = target.with_y(BRIDGE - 0.75);
    assert_eq!(deck::catch_up(point, car, 0.1), car);
    assert_eq!(
        deck::catch_up(point, point - Vec3::Z * 5., 0.1),
        point - Vec3::Z * 5.
    );
}

#[test]
fn the_tilted_lift_meets_the_camera_and_stays_registered_after_reload() {
    let mut log = parked(4);
    let ship = log.ship;
    let hull = Quat::from_rotation_y(ship.yaw) * terrain::stance(ship);
    walker(&mut log, OUTER, Deck::Ground);
    let p = log.walker.unwrap();
    let boots = ship.offset(p.world()).as_vec3();
    assert!(
        boots.distance(hull * Vec3::new(OUTER.x, APRON + terrain::lift_shift(ship), OUTER.y))
            < 0.001
    );
    let mut f = Flight::default();
    let (at_rest, _) = camera(&log, &f, Transform::IDENTITY, 49.);
    f.boarding.motion = Some(Transit {
        action: Maneuver::OuterUp,
        start: OUTER,
        slot: None,
        yaw: p.yaw,
        pitch: p.pitch,
        time: 0.,
    });
    let (on_lift, _) = camera(&log, &f, Transform::IDENTITY, 49.);
    assert!(at_rest.translation.distance(on_lift.translation) < 0.001);
    assert!(at_rest.forward().dot(*on_lift.forward()) > 0.99999);
    let dict = serde_json::to_vec(&log).unwrap();
    let loaded: Journal = serde_json::from_slice(&dict).unwrap();
    assert!(loaded.valid());
    assert!(matches!(
        Maneuver::available(&loaded),
        Some(Maneuver::OuterUp)
    ));
}

#[test]
fn outer_car_keeps_real_boot_heights_and_normalized_crew_coordinates() {
    for body in 0..5 {
        let mut log = Journal::new(body);
        land(&mut log);
        let ship = log.ship;
        let mut walker = ship;
        let delta = terrain::lift_shift(ship);
        let frame = ship.frame()
            * DMat3::from_rotation_y(ship.yaw as f64)
            * DMat3::from_quat(terrain::stance(ship).as_dquat().normalize());
        for slot in 0..8 {
            let q = OUTER + lift_offset(true, Some(slot));
            for i in 0..=40 {
                let phase = i as f32 / 40.;
                let passenger = APRON.lerp(TRANSFER, phase);
                let plate = (APRON + delta).lerp(TRANSFER, phase);
                place(ship, &mut walker, q, passenger);
                let expected = ship.world() + frame * Vec3::new(q.x, plate, q.y).as_dvec3();
                assert!(expected.distance(walker.world()) < 0.00001);
                let decoded = local(ship, walker);
                assert!(decoded.distance(Vec3::new(q.x, passenger, q.y)) < 0.00001);
            }
        }
        let mut last = APRON;
        for i in (0..=90).chain((0..90).rev()) {
            let q = OUTER + Vec2::X * (1.3 + i as f32 * 0.01);
            support(ship, &mut walker, q, last);
            let coord = local(ship, walker);
            assert!(ground_error(walker, coord).abs() < 0.001);
            let boot = frame.transpose() * (walker.world() - ship.world());
            if i <= 35 {
                // Measured top surface of the actual steel mesh. This
                // comparison deliberately bypasses both deck mappings.
                assert!(boot.y >= -10.241 + f64::from(delta));
                assert!((boot.y - f64::from(APRON + delta)).abs() < 0.0002);
            }
            if i >= 67 {
                assert!((walker.altitude - terrain::height(body, walker.up)).abs() < 0.001);
            }
            assert!(coord.xz().distance(q) < 0.00001);
            last = coord.y;
        }
    }
}

#[test]
fn old_lock_checkpoints_move_only_the_last_centimetres_on_the_passage() {
    for body in 0..BODIES.len() {
        for (x, y, correct) in [
            (8.449, TRANSFER, true),
            (8.46, TRANSFER, false),
            (8.44, TRANSFER + 0.2, false),
            (8.31, TRANSFER, false),
        ] {
            let mut log = Journal::new(body);
            let mut p = log.ship;
            place(log.ship, &mut p, Vec2::new(x, OUTER.y), y);
            log.walker = Some(p);
            restore_clearance(&mut log);
            let next = log.walker.unwrap();
            if correct {
                assert!(stable(&log) && Maneuver::available(&log) == Some(Maneuver::Exit));
                assert!((local(log.ship, next).x - SEALED).abs() < 1e-4);
                let saved = next.world();
                restore_clearance(&mut log);
                assert_eq!(log.walker.unwrap().world(), saved);
            } else {
                assert_eq!(next.world(), p.world());
            }
        }
    }
}

#[test]
fn pilot_slides_in_from_either_side_with_no_yaw_detour() {
    let log = parked(2);
    for side in [-1., 1.] {
        let start = Vec2::new(side * 1.04, -18.32);
        assert!(Deck::Bridge.clear(start) && controls(start));
        let mut p = log.ship;
        let mut last = start;
        let mut m = Transit {
            action: Maneuver::Sit,
            start,
            slot: None,
            yaw: log.ship.yaw + side * 0.5,
            pitch: 0.,
            time: 0.,
        };
        for step in 0..=80 {
            m.time = m.action.duration() * step as f32 / 80.;
            m.pose(log.ship, &mut p);
            let q = local(log.ship, p).xz();
            assert!(q.y <= last.y + 0.001 && q.x.abs() <= last.x.abs() + 0.001);
            assert!((p.yaw - log.ship.yaw).abs() <= 0.501);
            last = q;
        }
        assert!(last.distance(ships::COCKPIT.xz()) < 0.001);
    }
}
