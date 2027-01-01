//! Resolve the manifest before drawing a suit or a parked ship. A cabin
//! packet describes movement, never permission to board someone else's hull.
use super::*;
use crate::voyage::{
    boarding::{
        LiftRide,
        deck::{self as walkway, INNER, OUTER},
    },
    crew::SIGNAL,
    squad::Cabin,
};

pub(super) fn gather(squad: &Squad, pass: &Passport, pending: &mut Vec<Snapshot>) {
    if squad.peers.is_empty() {
        return;
    }
    let eye = pass.log.eye();
    let me = squad.peer_id().unwrap_or(1);
    let now = Instant::now();
    let party = squad.office.party();
    let assigned = |id, aboard: Option<u32>, c: &Cabin| {
        c.enabled
            && c.aboard == aboard.unwrap_or(0)
            && (aboard.is_none() || party.epochs.get(&id) == Some(&c.epoch))
    };
    let riding = party
        .captain
        .filter(|&id| assigned(me, Some(id), &squad.cabin));
    let captain = riding.unwrap_or(me);

    // The captain's hull is already scene.ship. A visitor can still see
    // their own parked ship through the glass, with its original paint.
    if let Some(id) = riding
        && let (Some(park), Some(lead)) = (squad.cabin.park, squad.peers.get(&id))
    {
        let c = pass.paint.to_srgba();
        let paint = [c.red, c.green, c.blue].map(|v| (v * 255.).round() as u8);
        Snapshot {
            model: Model::Ship(pass.variant, paint),
            ..Snapshot::hull(me, lead).parked(park)
        }
        .queue(eye, pending);
    }

    for (&id, peer) in &squad.peers {
        let p = peer.pose;
        let hull = Snapshot::hull(id, peer);
        let aboard = squad.office.rides(id);
        let report = squad.cabins.get(&id);
        let cabin = report.filter(|(c, t)| {
            assigned(id, aboard, c)
                && now.saturating_duration_since(*t) < SIGNAL
                && now.saturating_duration_since(peer.received) < SIGNAL
        });
        if aboard.is_some() {
            if let Some(park) = cabin.and_then(|(c, _)| c.park) {
                hull.parked(park).queue(eye, pending);
            }
        } else if id != captain {
            hull.queue(eye, pending);
        }

        // Boots on a lift can also be in the planetary packet. A missing
        // or superseded cabin must not turn them into a surface walker.
        let shared = aboard.unwrap_or(id) == captain;
        if shared || aboard.is_some() || report.is_some_and(|(c, _)| c.aboard != 0) {
            let Some(&(state, received)) = cabin else {
                continue;
            };
            if shared && let Some(frame) = on_deck(&state) {
                // A jump can change the body one packet before the pilot.
                Snapshot {
                    model: Model::Crew(captain, p.trim),
                    frame,
                    body: eye.body,
                    received,
                    ..hull
                }
                .queue(eye, pending);
                continue;
            }
            if !state.outside {
                continue;
            }
        }
        if let Some(walker) = p.walker {
            Snapshot {
                model: Model::Suit(p.trim),
                frame: Frame::at(walker, None),
                body: walker.body,
                ..hull
            }
            .queue(eye, pending);
        }
    }
}

// The checkpoint stores the aisle, not the occupant of a chair or a berth.
// Place the hips over the actual seat pan and the helmet on the pillow.
fn on_deck(cabin: &Cabin) -> Option<Frame> {
    let (point, rotation, hip_drop) = if cabin.seated {
        let pilot = ships::COCKPIT.with_y(ships::UPPER_DECK) + Vec3::Z * 0.10;
        (pilot, DQuat::IDENTITY, 0.47)
    } else if let Some((place, phase)) = cabin.motion.or(cabin.rest.map(|place| (place, 255))) {
        let (point, rotation, drop) = place.crew_pose(cabin.local?, phase);
        (point, rotation.as_dquat().normalize(), drop)
    } else {
        let [x, y, z, yaw] = cabin.local?;
        let feet = Vec3::new(x, y, z);
        // The first part of leaving the helm raises the eye in place.
        let seat = ships::COCKPIT.with_y(ships::UPPER_DECK);
        let stand = (feet.distance(seat) / 0.78).min(1.);
        (
            feet,
            DQuat::from_rotation_y(f64::from(yaw)),
            0.47 * (1. - stand),
        )
    };
    Some(Frame {
        point: point.as_dvec3(),
        rotation,
        hip_drop,
    })
}

/// The local platform may dock before a companion's last in-flight
/// report arrives. Remember co-ridership on the rig, not on the ship,
/// so a later boarding or a bystander cannot inherit the constraint.
#[derive(Default)]
pub(super) struct Support(Option<(u64, LiftRide, u8)>);

impl Support {
    pub(super) fn floor(&mut self, riding: Option<(LiftRide, f32)>, cabin: &Cabin) -> Option<f32> {
        if let Some((car, y)) = riding {
            self.0 = Some((cabin.epoch, car, cabin.ride.map_or(255, |r| r.1)));
            return Some(y);
        }
        let (epoch, car, last) = self.0.take()?;
        if epoch != cabin.epoch {
            return None;
        }
        let phase = match cabin.ride {
            Some((other, t)) if car == other && t >= last => t,
            None if cabin.local.is_some_and(|p| car.valid(255, p)) => 255,
            _ => return None,
        };
        self.0 = Some((epoch, car, phase));
        Some(car.destination())
    }
}

#[derive(Component)]
pub(in crate::voyage) struct Aboard {
    id: u32,
    local: Frame,
}

impl Aboard {
    pub(super) fn new(id: u32, local: Frame) -> Self {
        Self { id, local }
    }

    pub(super) fn on_lift(&self, ship: Frame, own: Position) -> Frame {
        let mut view = self.local;
        view.point = walkway::physical(own, view.point.as_vec3()).as_dvec3();
        Self::new(self.id, view).on(ship)
    }

    pub(super) fn on(&self, ship: Frame) -> Frame {
        Frame {
            point: ship.point + ship.rotation * self.local.point,
            rotation: ship.rotation * self.local.rotation,
            hip_drop: self.local.hip_drop,
        }
    }

    pub(in crate::voyage) fn pose(&self) -> (Vec3, Quat, f32) {
        (
            self.local.point.as_vec3(),
            self.local.rotation.as_quat(),
            self.local.hip_drop,
        )
    }
}

/// The local walker's supporting surface takes priority. Otherwise, prefer
/// a car in transit, then a rider on the pad. Break ties by connection so
/// that the result does not depend on the ECS query's iteration order.
pub(in crate::voyage) fn shared_lifts<'a>(
    pass: &Passport,
    flight: &Flight,
    occupants: impl Iterator<Item = &'a Aboard>,
) -> (f32, f32, f32, [bool; 2]) {
    let log = &pass.log;
    let own = log.walker.map(|p| walkway::local(log.ship, p));
    let (outer, inner) = flight.boarding.lifts(log);
    // Once a walker leaves the tapered lip, their rig is in planet space
    // and no longer in the Aboard query. Ignore its height on a hillside.
    let away = log.ground() && outer == 0. && !walkway::on_platform(log);
    let ground = log.ground() && (away || flight.crew.ground_crew);
    let mut bridge = own.is_none();
    let mut passage = false;
    let mut call_from_inside = false;
    let mut approach = 0f32;
    let mut lifts = [outer, inner];
    let mut best = [None; 2];
    let mut supported = [false; 2];
    let local = own.filter(|_| !away).map(|p| (None, p));
    let others = occupants.map(|m| (Some(m.id), m.local.point.as_vec3()));
    for (id, feet) in local.into_iter().chain(others) {
        let mut on_inner = false;
        for (i, over_car, low, high) in [
            (
                0,
                walkway::platform_edge(feet.xz()) < 0.31,
                ships::PLATFORM_FLOOR,
                ships::LOWER_DECK,
            ),
            (
                1,
                (feet.xz() - INNER).abs().max_element() <= 1.13,
                ships::LOWER_DECK,
                ships::UPPER_DECK,
            ),
        ] {
            // A boot crossing the downhill edge can be below the
            // nominal bottom stop while still holding the car down.
            let bottom = low - if i == 0 { 0.85 } else { 0.2 };
            if !over_car || !(bottom..=high + 0.2).contains(&feet.y) {
                continue;
            }
            on_inner |= i == 1;
            supported[i] = true;
            let t = if id.is_none() {
                [outer, inner][i]
            } else if i == 0 && walkway::platform_edge(feet.xz()) > 0. && feet.y < low + 0.4 {
                // A boot stepping uphill beyond the steel lip is not
                // evidence of a moving car. Riders stay inside the rails.
                0.
            } else {
                ((feet.y - low) / (high - low)).clamp(0., 1.)
            };
            let key = (id.is_some(), !(0.001..0.999).contains(&t), id);
            if best[i].is_none_or(|k| key < k) {
                best[i] = Some(key);
                lifts[i] = t;
            }
        }
        if !on_inner {
            if feet.y > (ships::UPPER_DECK + ships::LOWER_DECK) * 0.5 {
                bridge = true;
            } else {
                passage = true;
                // Allow the empty car to return before a runner reaches
                // the pressure door, about seven metres down the passage.
                if feet.x >= 2. && (feet.z - OUTER.y).abs() < 1. {
                    call_from_inside = true;
                    approach = approach.max(((feet.x - 2.) / 4.).min(1.));
                }
            }
        }
    }
    // Empty cars serve the same deck on every client. A surface party
    // keeps the outside car down until someone approaches from inside.
    if !supported[0] && ground {
        lifts[0] = f32::from(call_from_inside);
    }
    if !supported[1] {
        lifts[1] = f32::from(bridge && !passage);
    }
    // For a shared ship the pressure door senses the approach along
    // the passage. A timing difference at the far end of the inner shaft
    // must not trigger two different door movements across the ship.
    let door = if flight.crew.lift_slot.is_some() && !supported[0] {
        approach
    } else if passage {
        lifts[0]
    } else {
        lifts[0] * (1. - lifts[1])
    };
    (lifts[0], lifts[1], door, supported)
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::voyage::boarding::Place;

    fn aisle(place: Place) -> [f32; 4] {
        use Place::*;
        match place {
            Port | Starboard => [place.eye().x, ships::UPPER_DECK, -16.36, 0.],
            Forward | Aft => [-3.22, ships::LOWER_DECK, 2.41, 3.],
            Lower | Upper => [-4.81, ships::LOWER_DECK, -4.31, 1.4],
        }
    }

    #[test]
    fn seats_and_berths_use_their_own_floor_and_direction() {
        use Place::*;
        for place in [Port, Starboard, Forward, Aft, Lower, Upper] {
            let cabin = Cabin {
                rest: Some(place),
                local: Some(aisle(place)),
                ..default()
            };
            let frame = on_deck(&cabin).unwrap();
            let (point, rotation, drop) = Aboard::new(2, frame).pose();
            let forward = rotation * Vec3::NEG_Z;
            if place.berth() {
                assert!(forward.dot(Vec3::Y) > 0.999);
                let head = point + rotation * Vec3::Y * 1.66;
                assert!(head.distance(place.eye()) < 0.10);
                assert_eq!(drop, 0.);
            } else {
                let mess = matches!(place, Forward | Aft);
                assert!(forward.dot(if mess { Vec3::NEG_X } else { Vec3::NEG_Z }) > 0.999);
                assert_eq!(
                    point.y,
                    if mess {
                        ships::LOWER_DECK
                    } else {
                        ships::UPPER_DECK
                    }
                );
                assert!(drop >= 0.25);
            }
        }
    }
    #[test]
    fn every_transition_connects_the_aisle_and_rest_without_a_jump() {
        use Place::*;
        for place in [Port, Starboard, Forward, Aft, Lower, Upper] {
            let mut cabin = Cabin {
                local: Some(aisle(place)),
                ..default()
            };
            let mut previous = on_deck(&cabin).unwrap();
            for phase in 0..=255 {
                cabin.motion = Some((place, phase));
                assert!(cabin.valid());
                let next = on_deck(&cabin).unwrap();
                assert!(previous.point.distance(next.point) < 0.08);
                assert!(previous.rotation.angle_between(next.rotation) < 0.06);
                assert!((previous.hip_drop - next.hip_drop).abs() < 0.06);
                assert!(next.point.y >= f64::from(ships::LOWER_DECK) - 0.001);
                previous = next;
            }
            cabin.motion = None;
            cabin.rest = Some(place);
            let end = on_deck(&cabin).unwrap();
            assert_eq!(end.point, previous.point);
            assert_eq!(end.rotation, previous.rotation);
            assert_eq!(end.hip_drop, previous.hip_drop);
        }
    }

    fn at(point: Vec3) -> Passport {
        let mut pass = Passport::preview("moon", false);
        crate::voyage::land(&mut pass.log);
        let mut p = pass.log.ship;
        walkway::place(pass.log.ship, &mut p, point.xz(), point.y);
        pass.log.walker = Some(p);
        pass.log.mode = crate::voyage::Mode::Walk;
        pass
    }

    #[test]
    fn reboarding_needs_a_fresh_cabin_before_showing_the_lift_or_surface_walker() {
        use crate::voyage::{coop, squad::Pose};
        use serde_json::json;
        let mut pass = Passport::preview("moon", false);
        let mut squad = Squad::default();
        squad.office.activate();
        coop::update(&mut squad, &mut pass, &mut Flight::default());
        squad.office.issue(json!({"Bridge":{"Open":true}}));
        let mut pose = Pose {
            ship: pass.log.ship,
            walker: None,
            landed: false,
            variant: 0,
            paint: [0; 3],
            trim: [0; 3],
            bank: 0.,
            utc: 1_767_225_600.,
            velocity: bevy::math::DVec3::ZERO,
            capture_nav: None,
            clock: 0,
            thrust: 0.,
        };
        let mut guest = coop::Office::default();
        guest.readout(3, 0, true);
        squad
            .office
            .ingest(7, guest.token(), "旅客", &pose, &guest.request().unwrap());
        let mut board = |s: &mut Squad| {
            assert!(guest.install(&s.office.snapshot(7).unwrap().1));
            guest.issue(json!({"Bridge":{"Board":1}}));
            s.office
                .ingest(7, guest.token(), "旅客", &pose, &guest.request().unwrap());
            assert_eq!(s.office.rides(7), Some(1));
            s.office.party().epochs[&7]
        };
        let old = board(&mut squad);
        squad.office.issue(json!({"Bridge":{"Recall":2}}));
        let epoch = board(&mut squad);
        assert_ne!(epoch, old);

        crate::voyage::land(&mut pass.log);
        pose.ship = pass.log.ship;
        pose.landed = true;
        pose.walker = at(Vec3::new(OUTER.x, ships::PLATFORM_FLOOR, OUTER.y))
            .log
            .walker;
        let now = Instant::now();
        squad.peers.insert(
            7,
            Peer {
                name: "旅客".into(),
                pose,
                received: now,
                seq: 5,
            },
        );
        let lift = Cabin {
            enabled: true,
            aboard: 1,
            epoch,
            outside: true,
            local: Some([OUTER.x, ships::PLATFORM_FLOOR, OUTER.y, 0.]),
            ..default()
        };
        let mut draw = |report, pose_time| {
            squad.peers.get_mut(&7).unwrap().received = pose_time;
            squad.cabins.clear();
            if let Some(packet) = report {
                squad.cabins.insert(7, packet);
            }
            let mut pending = Vec::new();
            gather(&squad, &pass, &mut pending);
            pending
        };
        assert!(draw(None, now).is_empty());
        assert!(draw(Some((Cabin { epoch: old, ..lift }, now)), now).is_empty());
        assert!(draw(Some((lift, now - SIGNAL)), now).is_empty());
        assert!(draw(Some((lift, now)), now - SIGNAL).is_empty());
        let deck = draw(Some((lift, now)), now);
        assert_eq!(deck.len(), 1);
        assert!(matches!(deck[0].model, Model::Crew(1, _)));
        let ground = draw(
            Some((
                Cabin {
                    local: None,
                    ..lift
                },
                now,
            )),
            now,
        );
        assert_eq!(ground.len(), 1);
        assert!(matches!(ground[0].model, Model::Suit(_)));
    }

    #[test]
    fn solo_platforms_still_meet_the_walkers_deck() {
        let flight = Flight::default();
        for point in [
            Vec3::new(0., ships::UPPER_DECK, -16.),
            Vec3::new(0., ships::UPPER_DECK, INNER.y),
            Vec3::new(0., ships::LOWER_DECK, INNER.y),
            Vec3::new(0., ships::LOWER_DECK, -8.),
            Vec3::new(OUTER.x, ships::LOWER_DECK, OUTER.y),
            Vec3::new(OUTER.x, ships::PLATFORM_FLOOR, OUTER.y),
            ships::AIRLOCK,
        ] {
            let pass = at(point);
            let (a, b) = flight.boarding.lifts(&pass.log);
            let (outer, inner, door, _) = shared_lifts(&pass, &flight, std::iter::empty());
            assert_eq!((outer, inner, door), (a, b, a - b));
        }
    }

    // Rebuild the other player's position from the same cabin data that
    // crosses the wire, including the switch to a planet-space walker.
    fn observer(here: Vec3, there: Vec3) -> (f32, f32, f32, [bool; 2]) {
        let mut flight = Flight::default();
        flight.crew.open = true;
        let other = crate::voyage::crew::advertise(&flight, &at(there));
        flight.crew.ground_crew = other.outside && other.local.is_none();
        let rig = on_deck(&other).map(|frame| Aboard::new(2, frame));
        shared_lifts(&at(here), &flight, rig.iter())
    }

    #[test]
    fn empty_cars_and_airlock_agree_across_decks_and_after_disembarking() {
        let bridge = Vec3::new(0., ships::UPPER_DECK, -16.);
        let passage = Vec3::new(0., ships::LOWER_DECK, -8.);
        let approaching = Vec3::new(3., ships::LOWER_DECK, OUTER.y);
        let ground = ships::AIRLOCK;
        for (here, there, expected) in [
            (bridge, passage, (1., 0., 1., [false; 2])),
            (bridge, ground, (0., 1., 0., [false; 2])),
            (passage, ground, (0., 0., 0., [false; 2])),
            (approaching, ground, (1., 0., 1., [false; 2])),
            (ground, ground + Vec3::X * 5., (0., 0., 0., [false; 2])),
        ] {
            assert_eq!(observer(here, there), expected);
            assert_eq!(observer(there, here), expected);
        }
    }

    #[test]
    fn late_crew_packets_cannot_lift_boots_off_a_docked_car() {
        let mut support = Support::default();
        let car = LiftRide::InnerDown;
        let mut cabin = Cabin {
            ride: Some((car, 160)),
            epoch: 11,
            ..default()
        };
        let dock = ships::LOWER_DECK;
        assert_eq!(support.floor(None, &cabin), None);
        assert_eq!(support.floor(Some((car, -2.66)), &cabin), Some(-2.66));
        assert_eq!(support.floor(None, &cabin), Some(dock));
        cabin.ride = Some((car, 210));
        assert_eq!(support.floor(None, &cabin), Some(dock));
        cabin.ride = None;
        cabin.local = Some([0., dock, -11.51, 0.]);
        assert_eq!(support.floor(None, &cabin), Some(dock));
        cabin.local = Some([1.4, dock, -11.51, 0.]);
        assert_eq!(support.floor(None, &cabin), None);
        for (epoch, direction, phase) in
            [(12, car, 220), (11, LiftRide::InnerUp, 180), (11, car, 20)]
        {
            cabin.epoch = 11;
            cabin.ride = Some((car, 160));
            support.floor(Some((car, 1.)), &cabin);
            cabin.epoch = epoch;
            cabin.ride = Some((direction, phase));
            assert_eq!(support.floor(None, &cabin), None);
        }
    }

    #[test]
    fn inner_arrival_skew_cannot_trigger_the_shared_pressure_door() {
        let mut flight = Flight::default();
        flight.crew.lift_slot = Some(0);
        let call = |x: f32, y: f32| {
            let pass = at(Vec3::new(x, y, INNER.y));
            shared_lifts(&pass, &flight, std::iter::empty()).2
        };
        assert_eq!(call(0., -1.28), 0.);
        assert_eq!(call(0., ships::LOWER_DECK), 0.);
        assert_eq!(call(2., ships::LOWER_DECK), 0.);
        assert!((call(4., ships::LOWER_DECK) - 0.5).abs() < 1e-5);
        assert_eq!(call(6.5, ships::LOWER_DECK), 1.);
        assert_eq!(call(9.01, ships::LOWER_DECK), 1.);
    }

    #[test]
    fn tapered_lip_holds_the_car_until_the_last_boot_leaves() {
        let approaching = Vec3::new(3., ships::LOWER_DECK, OUTER.y);
        let half = (ships::PLATFORM_FLOOR - ships::GROUND_CLEARANCE) * 0.5;
        for (offset, y, held) in [
            (1.655, half, true),
            (1.82, -ships::GROUND_CLEARANCE, true),
            (1.95, ships::PLATFORM_FLOOR - 0.60, true),
            (1.95, ships::PLATFORM_FLOOR + 0.16, true),
            (1.97, -ships::GROUND_CLEARANCE, false),
        ] {
            let feet = Vec3::new(OUTER.x + offset, y, OUTER.y);
            let height = f32::from(!held);
            let expected = (height, 0., height, [held, false]);
            assert_eq!(observer(feet, approaching), expected);
            assert_eq!(observer(approaching, feet), expected);
        }
    }

    #[test]
    fn independent_lifts_follow_interpolated_boots_and_preserve_local_support() {
        let mut pass = Passport::preview("earth", false);
        crate::voyage::land(&mut pass.log);
        let flight = Flight::default();
        let occupant = |id, q: Vec2, y| {
            let cabin = Cabin {
                local: Some([q.x, y, q.y, 0.]),
                ..default()
            };
            Aboard::new(id, on_deck(&cabin).unwrap())
        };
        let outer = occupant(
            3,
            OUTER,
            ships::PLATFORM_FLOOR.lerp(ships::LOWER_DECK, 0.35),
        );
        let inner = occupant(4, INNER, ships::LOWER_DECK.lerp(ships::UPPER_DECK, 0.73));
        let waiting = occupant(2, INNER, ships::LOWER_DECK);
        let crowd = [&waiting, &inner, &outer];
        let (a, b, _, _) = shared_lifts(&pass, &flight, crowd.into_iter());
        assert!((a - 0.35).abs() < 1e-5 && (b - 0.73).abs() < 1e-5);
        let mut me = pass.log.ship;
        walkway::place(
            pass.log.ship,
            &mut me,
            Vec2::new(3., OUTER.y),
            ships::LOWER_DECK,
        );
        pass.log.walker = Some(me);
        pass.log.mode = crate::voyage::Mode::Walk;
        let waiting_above = occupant(1, OUTER, ships::LOWER_DECK);
        let (a, _, door, supported) =
            shared_lifts(&pass, &flight, [&waiting_above, &outer].into_iter());
        assert!(supported[0] && (a - 0.35).abs() < 1e-5);
        assert_eq!(door, a);
        let (_, _, door, _) = shared_lifts(&pass, &flight, std::iter::empty());
        assert_eq!(door, 1.);

        walkway::place(pass.log.ship, &mut me, OUTER, ships::PLATFORM_FLOOR);
        pass.log.walker = Some(me);
        let (a, b, door, _) = shared_lifts(&pass, &flight, crowd.into_iter().rev());
        assert_eq!(a, 0.);
        assert_eq!(door, 0.);
        assert!((b - 0.73).abs() < 1e-5);
    }
}
