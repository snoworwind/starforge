use super::*;

fn at(station: Station) -> [f32; 4] {
    let (face, normal) = station.face();
    let p = face + normal;
    [p.x, ships::LOWER_DECK, p.y, 0.]
}

#[test]
fn shared_controls_change_the_actual_ship_and_all_six_screens() {
    let mut captain = Passport::preview("earth", false);
    let mut flight = Flight::default();
    for (station, key) in [(1, 1), (1, 3), (4, 1), (5, 1), (5, 3)] {
        let local = at(STATIONS[station as usize]);
        assert!(execute(&mut captain, &mut flight, local, station, key));
    }
    assert!(flight.avionics.night);
    assert_eq!(flight.avionics.limit, 0.5);
    assert!((flight.avionics.brightness - 0.9).abs() < 0.001);
    assert!((thrust(&captain.log, &flight) - 1.625).abs() < 0.001);
    flight.set_course(Course::Passage {
        from: captain.log.ship,
        to: Position::anchor(3),
        km: 380_000.,
    });
    assert_eq!(course_rate(&captain.log, &flight), 1.5);
    let mut visitor = Passport::preview("decks", false);
    let mut view = Flight::default();
    let original = serde_json::to_vec(&visitor.log).unwrap();
    let bytes = serde_json::to_vec(&snapshot(&captain, &flight)).unwrap();
    mirror(
        &mut visitor,
        &mut view,
        serde_json::from_slice(&bytes).unwrap(),
    );
    assert_eq!(view.avionics.limit, 0.5);
    assert!(view.avionics.night && auxiliary(&visitor.log, &view));
    assert!(readings(&visitor.log, &view) == readings(&captain.log, &flight));
    assert_eq!(serde_json::to_vec(&visitor.log).unwrap(), original);
}

#[test]
fn remote_press_rejects_bad_indices_wrong_deck_and_private_controls() {
    let mut p = Passport::preview("earth", false);
    let mut f = Flight::default();
    let original = serde_json::to_vec(&p.log).unwrap();
    let [x, y, z, yaw] = at(Lights);
    for (target, station, key) in [
        (at(Lights), 6, 0),
        (at(Lights), 255, 255),
        (at(Lights), 1, 5),
        (at(Lights), 1, 254),
        (at(Lights), 4, 0),
        ([x, ships::UPPER_DECK, z, yaw], 1, 1),
        ([x - 2., y, z, yaw], 1, 1),
        ([x - 0.95, y, z, yaw], 1, 1), // In front of the glass, inside the cabinet.
        ([x + 2., y, z, yaw], 1, 1),
        ([x, y, z, f32::NAN], 1, 1),
        ([x, f32::NAN, z, yaw], 1, 1),
        (at(Bunk), 0, 3),
        (at(ProbeBay), 3, 2),
        (at(Archive), 2, 4),
    ] {
        assert!(!execute(&mut p, &mut f, target, station, key));
    }
    assert!(!f.avionics.night && f.avionics.lights && f.panel == Panel::None);
    assert_eq!(serde_json::to_vec(&p.log).unwrap(), original);
}

#[test]
fn only_the_captain_simulates_and_files_one_probe_return() {
    let mut p = Passport::preview("coast", false);
    let mut f = Flight::default();
    let track = serde_json::to_vec(&p.log.track).unwrap();
    let deploy = |p: &mut Passport, f: &mut Flight| execute(p, f, at(ProbeBay), 3, 255);
    assert!(!deploy(&mut p, &mut f));
    p.log.ship = Position::anchor(2);
    f.course = Some(Course::Descent { from: p.log.ship });
    assert!(!deploy(&mut p, &mut f));
    f.course = None;
    assert!(deploy(&mut p, &mut f));
    tick(&mut p.log, &mut f, SURVEY / 2.);
    assert!(!deploy(&mut p, &mut f));
    assert!(!execute(&mut p, &mut f, at(ProbeBay), 3, 3));

    let mut visitor = Passport::preview("decks", false);
    let mut view = Flight::default();
    activate(&mut visitor, &mut view, ProbeBay, None);
    assert!(visitor.log.cabin.probe.is_some());
    let original = serde_json::to_vec(&visitor.log).unwrap();
    mirror(&mut visitor, &mut view, snapshot(&p, &f));
    assert_eq!(readings(&visitor.log, &view)[3].level, 50);
    tick(&mut visitor.log, &mut view, 20.);
    activate(&mut visitor, &mut view, ProbeBay, Some(3));
    activate(&mut visitor, &mut view, Bunk, Some(2));
    activate(&mut visitor, &mut view, Archive, Some(4));
    assert!(view.panel == Panel::None);
    assert_eq!(serde_json::to_vec(&visitor.log).unwrap(), original);

    tick(&mut p.log, &mut f, SURVEY / 2.);
    assert_eq!(p.log.orbital, 1 << 2);
    assert!(!deploy(&mut p, &mut f));
    assert!(execute(&mut p, &mut f, at(Archive), 2, 255));
    assert_eq!(p.log.cabin.observations, 1 << 2);
    assert_eq!(serde_json::to_vec(&p.log.track).unwrap(), track);
    let after = serde_json::to_vec(&p.log).unwrap();
    execute(&mut p, &mut f, at(Archive), 2, 255);
    assert_eq!(serde_json::to_vec(&p.log).unwrap(), after);
    assert!(p.log.valid());
    mirror(&mut visitor, &mut view, snapshot(&p, &f));
    assert_eq!(
        readings(&visitor.log, &view)[2].value,
        format!("01 / {FILE_COUNT}")
    );
    assert_eq!(serde_json::to_vec(&visitor.log).unwrap(), original);
}

#[test]
fn equal_height_outside_does_not_activate_the_deck_map_or_lighting() {
    let mut pass = Passport::preview("decks", false);
    let ship = pass.log.ship;
    for (q, inside) in [
        (deck::INNER, true),
        (deck::OUTER, true),
        (Vec2::new(7.9, -12.), true),
        (Vec2::new(-5.42, 2.55), true),
        (Vec2::new(4.5, -3.), true),
        (Vec2::new(0., 8.4), true),
        (Vec2::new(-12., 3.), false),
        (Vec2::new(93., -12.), false),
        (Vec2::new(0., -75.), false),
    ] {
        deck::place(
            ship,
            pass.log.walker.as_mut().unwrap(),
            q,
            ships::LOWER_DECK,
        );
        assert_eq!(position(&pass.log).is_some(), inside, "{q:?}");
    }
    deck::place(
        ship,
        pass.log.walker.as_mut().unwrap(),
        deck::INNER,
        ships::UPPER_DECK,
    );
    assert!(position(&pass.log).is_none());
}
