use super::*;
fn ship(p: Position, landed: bool) -> squad::Pose {
    squad::Pose {
        ship: p,
        walker: None,
        landed,
        variant: 1,
        paint: [1; 3],
        trim: [2; 3],
        bank: 0.,
        utc: 1_767_225_600.,
        velocity: bevy::math::DVec3::ZERO,
        capture_nav: None,
        clock: 0,
        thrust: 0.,
    }
}
#[test]
fn gate_requires_the_same_physical_approach() {
    let mut pass = Passport::preview("earth", false);
    let log = &mut pass.log;
    assert!(approach(log, &ship(log.ship, false)));
    land(log);
    let mut p = log.ship;
    boarding::deck::place(
        log.ship,
        &mut p,
        boarding::deck::OUTER,
        ships::PLATFORM_FLOOR,
    );
    log.walker = Some(p);
    log.mode = Mode::Walk;
    assert!(approach(log, &ship(log.ship, true)));
    assert!(!approach(log, &ship(log.ship, false)));
    p.advance(DVec3::X * 30.);
    log.walker = Some(p);
    assert!(!approach(log, &ship(log.ship, true)));
}

#[test]
fn apron_edge_cannot_travel_as_a_cabin() {
    let mut pass = Passport::preview("earth", false);
    land(&mut pass.log);
    let mut p = pass.log.ship;
    boarding::deck::place(
        pass.log.ship,
        &mut p,
        Vec2::new(8.7, -12.),
        ships::LOWER_DECK,
    );
    pass.log.walker = Some(p);
    pass.log.mode = Mode::Walk;
    assert!(boarding::inside(&pass.log));
    assert!(exposed(&pass.log));
}

#[test]
fn late_clearance_closes_personal_terminal() {
    let mut pass = Passport::preview("earth", false);
    let captain = ship(pass.log.ship, false);
    let mut f = Flight {
        panel: Panel::Missions,
        ..default()
    };
    join(&mut pass, &mut f, 2, &captain, 0);
    assert!(f.panel == Panel::None && f.desk.pending.is_none());
}

#[test]
fn collision_ruling_is_independent_of_packet_order() {
    use boarding::Place::{Port, Starboard};
    let mut claims = [(Port, 3), (Starboard, 1), (Port, 2)];
    assert_eq!(winner(&claims, Port), Some(2));
    claims.reverse();
    assert_eq!(winner(&claims, Port), Some(2));
    assert_eq!(winner(&claims, Starboard), Some(1));
}

#[test]
fn a_held_landing_key_does_not_reengage_after_abort() {
    let mut c = Watch {
        delegated: true,
        ..default()
    };
    let mut k = ButtonInput::default();
    k.press(KeyCode::KeyL);
    c.input(&k, true);
    assert!(c.send.land);
    c.automatic = true;
    c.input(&k, true);
    assert!(!c.send.land);
    c.automatic = false;
    c.input(&k, true);
    assert!(!c.send.land);
    k.release(KeyCode::KeyL);
    c.input(&k, true);
    k.press(KeyCode::KeyL);
    c.input(&k, true);
    assert!(c.send.land);
}

#[test]
fn only_positions_inside_the_pressure_hull_can_acknowledge() {
    assert!(boarding::pressurized([0., 1., -12., 0.]));
    assert!(boarding::pressurized([7.8, ships::LOWER_DECK, -12., 0.]));
    assert!(!boarding::pressurized([10.9, ships::LOWER_DECK, -12., 0.]));
    assert!(!boarding::pressurized([0., -9., -12., 0.]));
}
