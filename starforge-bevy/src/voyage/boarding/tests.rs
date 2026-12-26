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
