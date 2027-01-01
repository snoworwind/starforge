//! Match the real order of receive, expedition update, input and broadcast.
use super::tests::{client, host};
use super::*;
use boarding::deck::{OUTER, local, place};
use serde_json::json;

struct Pilot {
    squad: Squad,
    pass: Passport,
    flight: Flight,
}

impl Pilot {
    fn new(squad: Squad) -> Self {
        Self {
            squad,
            pass: Passport::preview("earth", false),
            flight: Flight::default(),
        }
    }

    fn step(&mut self, now: Instant) {
        self.squad.drain(now);
        coop::update_at(&mut self.squad, &mut self.pass, &mut self.flight, now);
        self.squad.publish_frame(&self.pass, &self.flight, now);
    }

    fn stand(&mut self, ship: Position, at: Vec2, height: f32) {
        let mut p = ship;
        place(ship, &mut p, at, height);
        self.pass.log.walker = Some(p);
    }

    fn feet(&self) -> Vec3 {
        local(self.pass.log.ship, self.pass.log.walker.unwrap())
    }
}

fn sync(h: &mut Pilot, g: &mut Pilot, t: &mut Instant) {
    for _ in 0..12 {
        *t += STEP;
        g.step(*t);
        h.step(*t);
    }
    assert!(g.squad.connected() && !g.squad.office.waiting() && !g.squad.office.pending());
    assert_eq!(h.squad.office.state(), g.squad.office.state());
}

fn open(landed: bool) -> (Pilot, Pilot, Instant) {
    let mut h = Pilot::new(host());
    let mut g = Pilot::new(client(&h.squad));
    g.pass.log.ship.advance(DVec3::X * 100.);
    if landed {
        land(&mut h.pass.log);
        land(&mut g.pass.log);
        assert!(disembark(&mut g.pass.log));
    }
    g.squad.join();
    let mut t = Instant::now();
    sync(&mut h, &mut g, &mut t);
    h.squad.office.issue(json!({"Bridge":{"Open":true}}));
    sync(&mut h, &mut g, &mut t);
    assert!(h.flight.crew.open);
    (h, g, t)
}

fn board(h: &mut Pilot, g: &mut Pilot, t: &mut Instant) {
    g.squad.office.issue(json!({"Bridge":{"Board":1}}));
    assert!(g.squad.office.pending());
    sync(h, g, t);
    assert!(g.flight.crew.aboard() && !g.flight.crew.missing);
    assert_eq!(h.flight.crew.manifest.len(), 1);
}

#[test]
fn borrowed_deck_does_not_move_an_owners_docking_target_to_another_system() {
    let (mut h, mut g, mut t) = open(false);
    crate::voyage::dynamics::initialize(&mut g.pass.log, &mut g.flight);
    let home = g.pass.log.sim.state;
    g.pass.log.sim.dock = Some(home);
    board(&mut h, &mut g, &mut t);
    h.pass.log.ship = Position::anchor(32);
    sync(&mut h, &mut g, &mut t);
    assert_eq!(g.pass.log.sim.state.body, 32);
    assert!(g.pass.log.valid() && g.pass.log.sim.dock.is_none());
    let mut checkpoint = g.pass.log.clone();
    checkpoint.return_to_ship();
    assert!(checkpoint.valid());
    assert_eq!(checkpoint.sim.state.body, home.body);
    assert_eq!(checkpoint.sim.dock.unwrap().r, home.r);
}

#[test]
fn launch_lock_uses_the_packet_clock_even_between_receives() {
    let (mut h, mut g, mut t) = open(false);
    board(&mut h, &mut g, &mut t);
    let id = g.squad.peer_id().unwrap();
    let received = h.squad.cabins[&id].1;
    for (age, locked) in [
        (crew::INPUT, false),
        (crew::INPUT + Duration::from_millis(1), true),
    ] {
        coop::update_at(&mut h.squad, &mut h.pass, &mut h.flight, received + age);
        assert_eq!(h.flight.crew.lock, locked);
    }
}

#[test]
fn passenger_operates_lights_lands_on_moon_and_returns_to_parked_ship_over_udp() {
    let (mut h, mut g, mut t) = open(false);
    let home = g.pass.log.ship;
    g.flight.plot((4, 1));
    board(&mut h, &mut g, &mut t);
    assert_eq!(
        g.pass.log.berth.as_ref().unwrap().ship.world(),
        home.world()
    );
    assert!(!h.flight.crew.lock && boarding::inside(&g.pass.log));

    let pilot = g.squad.office.me();
    h.squad.office.issue(json!({"Bridge":{"Helm":pilot}}));
    sync(&mut h, &mut g, &mut t);
    assert!(g.flight.crew.delegated);
    assert!(h.flight.crew.remote.is_none());

    // Retransmitted dimmer presses must not apply twice.
    let lights = rooms::Station::Lights;
    let (face, normal) = lights.face();
    g.stand(g.pass.log.ship, face + normal, ships::LOWER_DECK);
    let feet = g.feet();
    rooms::activate(&mut g.pass, &mut g.flight, lights, Some(3));
    sync(&mut h, &mut g, &mut t);
    assert!((h.flight.avionics.brightness - 0.9).abs() < 0.001);
    assert_eq!(h.flight.avionics.brightness, g.flight.avionics.brightness);
    assert!(g.squad.cabin.station.is_none());
    rooms::activate(&mut g.pass, &mut g.flight, lights, Some(1));
    sync(&mut h, &mut g, &mut t);
    assert!(h.flight.avionics.night && g.flight.avionics.night);

    h.pass.log.ship = Position::anchor(3);
    h.pass.log.ship.yaw += 1.;
    land(&mut h.pass.log);
    sync(&mut h, &mut g, &mut t);
    assert_eq!(g.pass.log.mode, Mode::Walk);
    assert_eq!(g.pass.log.walker.unwrap().body, 3);
    assert!(g.feet().distance(feet) < 0.001);
    assert!(!h.flight.crew.lock);

    g.stand(
        g.pass.log.ship,
        OUTER + Vec2::X * 8.,
        -ships::GROUND_CLEARANCE,
    );
    sync(&mut h, &mut g, &mut t);
    assert!(h.flight.crew.lock && !boarding::inside(&g.pass.log));
    g.stand(g.pass.log.ship, feet.xz(), feet.y);
    sync(&mut h, &mut g, &mut t);
    assert!(!h.flight.crew.lock && boarding::inside(&g.pass.log));

    // A launch also needs an acknowledgement for this particular attempt.
    h.flight.liftoff = 0.1;
    h.flight.crew.arm();
    assert!(!h.flight.crew.ready);
    sync(&mut h, &mut g, &mut t);
    assert!(h.flight.crew.ready);
    assert_eq!(g.flight.crew.seal, h.flight.crew.seal);
    h.flight.liftoff = 0.;
    sync(&mut h, &mut g, &mut t);
    assert!(!h.flight.crew.ready && g.flight.crew.seal == 0);

    g.squad.office.issue(json!({"Bridge":"Leave"}));
    sync(&mut h, &mut g, &mut t);
    assert!(h.flight.crew.manifest.is_empty() && h.flight.crew.pilot.is_empty());
    assert!(!g.flight.crew.aboard() && !g.flight.crew.delegated);
    assert!(g.pass.log.berth.is_none() && g.pass.log.walker.is_none());
    assert_eq!(g.pass.log.mode, Mode::Flight);
    assert_eq!(g.pass.log.ship.world(), home.world());
    assert_eq!(g.flight.plotted(), Some((4, 1)));
    assert!(!g.flight.avionics.night && h.flight.avionics.night);
    assert_eq!(g.flight.avionics.brightness, 1.);
    assert_ne!(g.pass.log.visits & (1 << 3), 0);
}

#[test]
fn surface_boarding_checks_boot_distance_from_the_starboard_lift_over_udp() {
    let (mut h, mut g, mut t) = open(true);
    let ship = h.pass.log.ship;
    g.stand(ship, OUTER + Vec2::X * 6., -ships::GROUND_CLEARANCE - 12.);
    sync(&mut h, &mut g, &mut t);
    let before = h.squad.office.state();
    g.squad.office.issue(json!({"Bridge":{"Board":1}}));
    assert!(g.squad.office.pending());
    sync(&mut h, &mut g, &mut t);
    assert_eq!(h.squad.office.state(), before);
    assert!(!g.flight.crew.aboard());

    g.stand(ship, OUTER + Vec2::X * 4., -ships::GROUND_CLEARANCE - 12.);
    let boots = g.pass.log.walker.unwrap().world();
    sync(&mut h, &mut g, &mut t);
    g.flight.crew.board_key = true;
    sync(&mut h, &mut g, &mut t);
    assert!(h.flight.crew.lock && boarding::deck::on_platform(&g.pass.log));
    assert!(!h.flight.crew.ground_crew);
    let start = OUTER + boarding::deck::lift_offset(true, Some(1));
    assert!(g.feet().xz().distance(start) < 0.001);
    assert!((g.feet().y - ships::PLATFORM_FLOOR).abs() < 0.001);

    h.squad.office.issue(json!({"Bridge":{"Open":false}}));
    sync(&mut h, &mut g, &mut t);
    assert!(!g.flight.crew.aboard() && !h.flight.crew.lock);
    assert_eq!(g.pass.log.walker.unwrap().world(), boots);
}

#[test]
fn delegated_helm_needs_a_copilot_seat_and_yields_to_the_captain_over_udp() {
    use KeyCode::{KeyS, KeyW};
    let (mut h, mut g, mut t) = open(false);
    board(&mut h, &mut g, &mut t);
    let pilot = g.squad.office.me();
    h.squad.office.issue(json!({"Bridge":{"Helm":pilot}}));
    sync(&mut h, &mut g, &mut t);
    assert!(g.flight.crew.delegated);
    let mut keys = ButtonInput::default();
    keys.press(KeyW);
    g.flight.crew.input(&keys, true);
    sync(&mut h, &mut g, &mut t);
    assert!(h.flight.crew.remote.is_none());

    let seat = boarding::Place::Port;
    g.stand(
        g.pass.log.ship,
        Vec2::new(seat.eye().x, -16.36),
        ships::UPPER_DECK,
    );
    let sfx = crate::audio::Sfx::build(&mut Assets::default(), 1.);
    let mut world = World::new();
    for click in [Some(seat), None] {
        assert!(boarding::interact(
            &mut g.pass,
            &mut g.flight,
            &default(),
            2.,
            Vec2::ZERO,
            &mut world.commands(),
            &sfx,
            click
        ));
    }
    assert!(g.flight.boarding.copilot());
    g.flight.crew.automatic = true;
    g.flight.crew.transit = 2;
    assert!(
        boarding::hints(&g.pass.log, &g.flight)
            .0
            .contains("自动降落")
    );
    g.flight.crew.missing = true;
    assert!(
        boarding::hints(&g.pass.log, &g.flight)
            .0
            .contains("信号中断")
    );
    g.flight.crew.missing = false;
    g.flight.crew.automatic = false;
    g.flight.crew.transit = 0;
    g.flight.crew.input(&default(), true);
    assert!(
        boarding::hints(&g.pass.log, &g.flight)
            .0
            .contains("副驾操纵")
    );
    g.flight.crew.input(&keys, true);
    sync(&mut h, &mut g, &mut t);
    assert!(h.flight.crew.occupied.contains(&seat));
    let combined = |keys| crew::combine(&h.flight, &keys, Vec2::ZERO, 0.05).0;
    assert!(combined(default()).pressed(KeyW));
    let mut captain = ButtonInput::default();
    captain.press(KeyS);
    let manual = combined(captain);
    assert!(manual.pressed(KeyS) && !manual.pressed(KeyW));

    h.squad.office.issue(json!({"Bridge":{"Helm":null}}));
    sync(&mut h, &mut g, &mut t);
    assert!(!g.flight.crew.delegated && h.flight.crew.remote.is_none());
}

fn sync_room(room: &mut [Pilot], t: &mut Instant) {
    let (host, guests) = room.split_first_mut().unwrap();
    for _ in 0..12 {
        *t += STEP;
        for guest in &mut *guests {
            guest.step(*t);
        }
        host.step(*t);
    }
    let ledger = host.squad.office.state();
    for guest in guests {
        assert!(guest.squad.connected() && !guest.squad.office.waiting());
        assert!(!guest.squad.office.pending());
        assert_eq!(guest.squad.office.state(), ledger);
    }
}

// The last guest owns the ship. Each boarding request needs the revision
// resulting from the previous one, including the host's own request.
fn board_room(size: usize) -> (Vec<Pilot>, Instant) {
    let mut room = vec![Pilot::new(host())];
    for i in 1..size {
        let mut guest = Pilot::new(client(&room[0].squad));
        guest.squad.name = format!("客{i}");
        guest.pass.log.ship.advance(DVec3::X * (100. * i as f64));
        guest.squad.join();
        room.push(guest);
    }
    let mut t = Instant::now();
    sync_room(&mut room, &mut t);
    let cap = size - 1;
    let captain = room[cap].squad.office.me();
    room[cap]
        .squad
        .office
        .issue(json!({"Bridge":{"Open":true}}));
    sync_room(&mut room, &mut t);
    for i in 0..cap {
        room[i]
            .squad
            .office
            .issue(json!({"Bridge":{"Board":captain}}));
        sync_room(&mut room, &mut t);
        assert!(room[i].flight.crew.aboard() && !room[i].flight.crew.missing);
        assert_eq!(
            room[i].pass.log.ship.world(),
            room[cap].pass.log.ship.world()
        );
    }
    assert_eq!(room[cap].flight.crew.manifest.len(), cap);
    assert!(!room[cap].flight.crew.lock);
    (room, t)
}

#[test]
fn guest_captain_transfers_helm_between_two_occupied_seats_over_udp() {
    use boarding::Place::{Port, Starboard};
    let (mut room, mut t) = board_room(3);
    take_seats(&mut room, [Port, Starboard]);
    sync_room(&mut room, &mut t);
    assert_eq!(room[0].flight.crew.occupied, [Starboard]);
    assert_eq!(room[1].flight.crew.occupied, [Port]);
    assert_eq!(room[2].flight.crew.occupied.len(), 2);

    // Leave the previous pilot's throttle pressed during the transfer.
    for (i, key, axis) in [(0, KeyCode::KeyW, 100), (1, KeyCode::KeyS, -100)] {
        let pilot = room[i].squad.office.me();
        room[2].squad.office.issue(json!({"Bridge":{"Helm":pilot}}));
        sync_room(&mut room, &mut t);
        assert!(room[i].flight.crew.delegated);
        assert!(!room[1 - i].flight.crew.delegated);
        assert_eq!(room[2].flight.crew.remote.unwrap().controls[0], 0);
        let mut keys = ButtonInput::default();
        room[i].flight.crew.input(&keys, true);
        keys.press(key);
        room[i].flight.crew.input(&keys, true);
        sync_room(&mut room, &mut t);
        assert_eq!(room[2].flight.crew.remote.unwrap().controls[0], axis);
        let expired = room[2].flight.crew.remote.unwrap().permit;
        room[2].squad.office.issue(json!({"Bridge":{"Helm":null}}));
        sync_room(&mut room, &mut t);
        assert!(room[2].flight.crew.remote.is_none());
        room[2].squad.office.issue(json!({"Bridge":{"Helm":pilot}}));
        sync_room(&mut room, &mut t);
        let fresh = room[2].flight.crew.remote.unwrap();
        assert_ne!(fresh.permit, expired);
        assert_eq!(fresh.controls, [0; 5]);
        room[i].flight.crew.input(&keys, true);
        sync_room(&mut room, &mut t);
        assert_eq!(room[2].flight.crew.remote.unwrap().controls, [0; 5]);
        room[i].flight.crew.input(&default(), true);
        room[i].flight.crew.input(&keys, true);
        sync_room(&mut room, &mut t);
        assert_eq!(room[2].flight.crew.remote.unwrap().controls[0], axis);
    }
}

#[test]
fn full_room_locks_launch_for_one_outside_and_restores_each_berth_on_captain_loss() {
    let (mut room, mut t) = board_room(LIMIT);
    let cap = LIMIT - 1;
    let parked: Vec<_> = room[..cap]
        .iter()
        .map(|r| r.pass.log.berth.as_ref().unwrap().ship.world())
        .collect();
    for p in &room {
        assert_eq!(p.squad.cabins.len(), cap);
    }
    room[cap].pass.log.ship = Position::anchor(3);
    land(&mut room[cap].pass.log);
    sync_room(&mut room, &mut t);
    let ship = room[cap].pass.log.ship;
    let feet = room[1].feet();
    room[1].stand(ship, OUTER + Vec2::X * 8., -ships::GROUND_CLEARANCE);
    room[cap].flight.liftoff = 0.1;
    room[cap].flight.crew.arm();
    sync_room(&mut room, &mut t);
    assert!(room[cap].flight.crew.lock && !room[cap].flight.crew.ready);
    assert!(room[cap].flight.crew.ground_crew && room[0].flight.crew.ground_crew);
    assert_eq!(room[1].flight.crew.seal, 0);
    room[1].stand(ship, feet.xz(), feet.y);
    sync_room(&mut room, &mut t);
    assert!(!room[cap].flight.crew.lock && room[cap].flight.crew.ready);
    assert!(room.iter().all(|p| !p.flight.crew.ground_crew));

    // Drop the socket without a Leave message. The short cabin timeout
    // freezes followers before the longer connection timeout releases them.
    drop(room.pop().unwrap());
    sync_room(&mut room, &mut t); // Drain the final cabin relayed by the host.
    t += Duration::from_secs(2);
    sync_room(&mut room, &mut t);
    for p in &room {
        assert!(p.flight.crew.aboard() && p.flight.crew.missing);
        assert_eq!(p.pass.log.ship.world(), ship.world());
    }
    t += TIMEOUT - Duration::from_secs(2);
    sync_room(&mut room, &mut t);
    for (p, home) in room.iter().zip(parked) {
        assert!(!p.flight.crew.aboard() && !p.flight.crew.missing);
        assert!(p.pass.log.berth.is_none() && p.pass.log.walker.is_none());
        assert_eq!(p.pass.log.ship.world(), home);
        assert_eq!(p.pass.log.mode, Mode::Flight);
        assert!(p.squad.cabins.is_empty());
    }
}
fn take_seats(room: &mut [Pilot], seats: [boarding::Place; 2]) {
    let sfx = crate::audio::Sfx::build(&mut Assets::default(), 1.);
    let mut world = World::new();
    for (rider, seat) in room.iter_mut().zip(seats) {
        rider.stand(
            rider.pass.log.ship,
            Vec2::new(seat.eye().x, -16.36),
            ships::UPPER_DECK,
        );
        for click in [Some(seat), None] {
            assert!(boarding::interact(
                &mut rider.pass,
                &mut rider.flight,
                &default(),
                2.,
                Vec2::ZERO,
                &mut world.commands(),
                &sfx,
                click
            ));
        }
        assert!(rider.flight.boarding.copilot());
    }
}

#[test]
fn same_frame_claims_do_not_give_two_pilots_one_seat() {
    use boarding::Place::Port;
    let (mut room, mut t) = board_room(3);
    take_seats(&mut room, [Port, Port]);
    let pilot = room[1].squad.office.me();
    room[2].squad.office.issue(json!({"Bridge":{"Helm":pilot}}));
    sync_room(&mut room, &mut t);
    assert!(room[1].flight.crew.delegated && room[1].flight.crew.yield_seat);
    assert!(room[2].flight.crew.remote.is_none());
    let sfx = crate::audio::Sfx::build(&mut Assets::default(), 1.);
    let mut world = World::new();
    for r in &mut room[..2] {
        boarding::interact(
            &mut r.pass,
            &mut r.flight,
            &default(),
            2.,
            Vec2::ZERO,
            &mut world.commands(),
            &sfx,
            None,
        );
    }
    assert!(room[0].flight.boarding.copilot());
    assert!(!room[1].flight.boarding.copilot());
}
mod field;

#[test]
fn footsteps_under_the_lunar_lift_use_the_same_ground_for_both_ships() {
    let (mut h, mut g, mut now) = open(false);
    h.pass.log.ship = sites::orbit(3, 1);
    land(&mut h.pass.log);
    let ship = h.pass.log.ship;
    let mut boots = ship;
    place(ship, &mut boots, OUTER, ships::PLATFORM_FLOOR);
    g.pass.log.ship = ship;
    g.pass.log.ship.advance(DVec3::X * 100.);
    land(&mut g.pass.log);
    boots.altitude = terrain::height(3, boots.up);
    assert_eq!(
        terrain::local_height(3, boots.up, Some(terrain::Landing::at(g.pass.log.ship))),
        boots.altitude
    );
    g.pass.log.mode = Mode::Walk;
    g.pass.log.walker = Some(boots);
    assert!(g.pass.log.valid());
    assert!(boarding::to_ramp(boots, ship) < 0.01);
    sync(&mut h, &mut g, &mut now);
    g.flight.crew.board_key = true;
    sync(&mut h, &mut g, &mut now);
    assert!(g.flight.crew.aboard() && boarding::deck::on_platform(&g.pass.log));
}

#[test]
fn a_lost_gone_packet_does_not_hold_the_last_slot() {
    let (mut room, t) = board_room(LIMIT);
    let lost = room[2].squad.peer_id().unwrap();
    let watcher = room[1].squad.peer_id().unwrap();
    room[0].squad.office.remove(lost);
    let snapshot = room[0].squad.office.snapshot(watcher).unwrap().1;
    let g = &mut room[1].squad;
    let mut departed = VecDeque::new();
    assert!(g.peers.contains_key(&lost) && g.cabins.contains_key(&lost));
    assert!(g.install_manifest(&snapshot, &mut departed));
    assert!(departed.contains(&lost) && !g.cabins.contains_key(&lost));
    let sample = g.peers.get(&1).unwrap().pose;
    g.pose(99, "补班".into(), sample, 1, t);
    assert!(g.peers.contains_key(&99));
}

#[test]
fn reboarding_does_not_replay_a_late_panel_press() {
    let (mut h, mut g, mut t) = open(false);
    board(&mut h, &mut g, &mut t);
    let key = rooms::Station::Lights;
    let (face, normal) = key.face();
    g.stand(g.pass.log.ship, face + normal, ships::LOWER_DECK);
    rooms::activate(&mut g.pass, &mut g.flight, key, Some(3));
    let stale = crew::advertise(&g.flight, &g.pass);
    sync(&mut h, &mut g, &mut t);
    assert!((h.flight.avionics.brightness - 0.9).abs() < 1e-4);
    g.squad.office.issue(json!({"Bridge":"Leave"}));
    sync(&mut h, &mut g, &mut t);
    board(&mut h, &mut g, &mut t);
    assert_ne!(g.squad.cabin.epoch, stale.epoch);
    h.squad
        .cabins
        .insert(g.squad.peer_id().unwrap(), (stale, t));
    coop::update(&mut h.squad, &mut h.pass, &mut h.flight);
    assert!((h.flight.avionics.brightness - 0.9).abs() < 1e-4);
    assert!(h.flight.crew.lock);
}

#[test]
fn bank_capture_and_abort_follow_the_captain_without_sliding_on_the_deck() {
    let (mut h, mut g, mut t) = open(false);
    board(&mut h, &mut g, &mut t);
    let feet = g.feet();
    let mut p = Position::anchor(4);
    p.altitude = terrain::height(p.body, p.up) + f64::from(ships::GROUND_CLEARANCE) + 0.25;
    p.pitch = -0.16;
    p.yaw = 5.7;
    h.pass.log.ship = p;
    h.flight.set_course(Course::Descent { from: p });
    h.flight.alignment = handling::Alignment::new(p, 0.26);
    let keys = ButtonInput::default();
    for abort in [false, false, true, true] {
        assert!(h.flight.align_for_descent(abort, &keys, 0.1));
        sync(&mut h, &mut g, &mut t);
        let capture = h.flight.alignment.is_some();
        assert_eq!(g.flight.crew.capture.is_some(), capture);
        assert_eq!(g.flight.crew.automatic, capture);
        assert_eq!(g.flight.crew.transit, if capture { 2 } else { 0 });
        let ship = g.pass.log.ship;
        assert_eq!((ship.yaw, ship.pitch), (p.yaw, p.pitch));
        assert!(ship.world().distance(p.world()) < 1e-6);
        assert!(g.feet().distance(feet) < 0.001);
        let captain = scene::hull_rotation(p, Mode::Flight, &h.flight);
        let guest = scene::hull_rotation(ship, Mode::Flight, &g.flight);
        let remote = g.squad.peers[&1].pose;
        let observed = Quat::from_euler(
            EulerRot::YXZ,
            remote.ship.yaw,
            remote.ship.pitch,
            remote.bank,
        );
        for axis in [Vec3::X, Vec3::Y, Vec3::Z] {
            assert!((captain * axis).distance(guest * axis) < 1e-5);
            assert!((captain * axis).distance(observed * axis) < 1e-5);
        }
    }
    assert!(g.flight.crew.capture.is_none());
    assert_eq!(g.flight.bank, 0.26);
}

#[test]
fn capture_angle_extension_is_optional_bounded_and_stays_inside_one_packet() {
    let mut pose = super::tests::pose();
    let bytes = serde_json::to_vec(&pose).unwrap();
    assert!(
        !serde_json::from_slice::<serde_json::Value>(&bytes)
            .unwrap()
            .as_object()
            .unwrap()
            .contains_key("a")
    );
    assert!(
        serde_json::from_slice::<Pose>(&bytes)
            .unwrap()
            .capture_nav
            .is_none()
    );
    pose.ship = Position::anchor(2);
    pose.landed = false;
    pose.walker = None;
    pose.capture_nav = Some([6.1, -0.65]);
    assert!(pose.valid());
    let packet = Packet {
        tag: u64::MAX,
        msg: Message::Pilot {
            id: u32::MAX,
            name: "员".repeat(24),
            seq: u64::MAX,
            pose,
        },
    };
    let bytes = serde_json::to_vec(&packet).unwrap();
    assert!(bytes.len() < MAX_PACKET);
    let Message::Pilot { pose: copy, .. } = serde_json::from_slice::<Packet>(&bytes).unwrap().msg
    else {
        panic!()
    };
    assert_eq!(copy.capture_nav, pose.capture_nav);
    pose.landed = true;
    assert!(!pose.valid());
    pose.landed = false;
    for angles in [[f32::NAN, 0.], [0., f32::INFINITY], [0., 1.6]] {
        pose.capture_nav = Some(angles);
        assert!(!pose.valid());
    }
}
