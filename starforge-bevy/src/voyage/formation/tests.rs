use super::*;
use std::time::Duration;

fn snapshot(p: Position) -> Snapshot {
    Snapshot {
        id: 2,
        model: Model::Ship(0, [0; 3]),
        body: p.body,
        frame: Frame::at(p, Some(0.)),
        seq: 20,
        received: Instant::now(),
        landed: false,
        lift_shift: 0.,
        thrust: 0.,
    }
}

#[test]
fn smooth_in_planet_frame_across_yaw_wrap_and_observer_rebase() {
    let mut p = Position::anchor(2);
    p.yaw = 179_f32.to_radians();
    p.pitch = 0.;
    let first = snapshot(p);
    let mut track = Track {
        from: first.frame,
        to: first,
    };
    let mut next = first;
    next.seq += 1;
    next.received += Duration::from_millis(66);
    let mut other = p;
    other.advance(DVec3::X * 12.);
    other.yaw = -p.yaw;
    next.frame = Frame::at(other, Some(0.));
    track.push(next);
    let (frame, v) = track.sample(next.received + Duration::from_secs_f64(TICK / 2.));
    assert!((frame.relative(p).translation.x - 6.).abs() < 1e-4);
    assert!((frame.relative(other).translation.x + 6.).abs() < 1e-4);
    assert!((frame.relative(p).rotation * Vec3::NEG_Z).z > 0.999);
    assert!((v.length() - 180.).abs() < 1e-4);
    let (stopped, v) = track.sample(next.received + Duration::from_secs(1));
    assert_eq!(stopped.point, other.world());
    assert_eq!(v, DVec3::ZERO);
}

#[test]
fn jump_resets_interpolation_and_peer_replacement_invalidates_rig() {
    let p = Position::anchor(2);
    let first = snapshot(p);
    assert!(!first.visible(first.frame, p, p, Vec3::ZERO));
    let mut track = Track {
        from: first.frame,
        to: first,
    };
    let mut next = first;
    next.seq += 1;
    next.received += Duration::from_millis(66);
    next.frame.point += DVec3::X * 3000.;
    assert!(first.continues(&next));
    assert!(!next.continues(&first));
    track.push(next);
    let (jumped, velocity) = track.sample(next.received);
    assert_eq!(jumped.point, next.frame.point);
    assert_eq!(velocity, DVec3::ZERO);
    assert!(next.visible(jumped, p, p, Vec3::ZERO));
    assert!(!first.continues(&Snapshot { body: 4, ..next }));
    assert!(!first.continues(&Snapshot {
        model: Model::Suit([0; 3]),
        ..next
    }));
    assert!(!first.continues(&Snapshot {
        seq: first.seq,
        ..next
    }));
}

#[test]
fn fleet_spawn_cull_and_disconnect_own_only_remote_entities() {
    use super::super::squad::{Peer, Pose};
    use bevy::{asset::AssetPlugin, mesh::skinning::SkinnedMeshInverseBindposes};
    let mut app = App::new();
    let mut pass = Passport::preview("earth", false);
    pass.log.ship.altitude =
        terrain::height(2, pass.log.ship.up) + f64::from(ships::GROUND_CLEARANCE);
    let own = pass.log.ship;
    let mut peer = Peer {
        name: "Test".into(),
        pose: Pose {
            ship: own,
            walker: None,
            landed: false,
            variant: 1,
            paint: [15; 3],
            trim: [56; 3],
            bank: 0.,
            utc: 1_767_225_600.,
            velocity: bevy::math::DVec3::ZERO,
            capture_nav: None,
            clock: 0,
            thrust: 0.5,
        },
        received: Instant::now(),
        seq: 7,
    };
    peer.pose.ship.advance(DVec3::X * 17_000.);
    let mut squad = Squad::default();
    squad.peers.insert(2, peer);
    app.add_plugins((MinimalPlugins, AssetPlugin::default()))
        .init_asset::<Mesh>()
        .init_asset::<bevy::gltf::Gltf>()
        .init_asset::<StandardMaterial>()
        .init_asset::<Image>()
        .init_asset::<SkinnedMeshInverseBindposes>()
        .insert_resource(pass)
        .insert_resource(squad)
        .add_systems(Update, (sync, suit::animate).chain());
    app.world_mut()
        .spawn((Camera3d::default(), Transform::IDENTITY));
    let mut roots = app.world_mut().query_filtered::<Entity, With<Remote>>();
    let mut visuals = app.world_mut().query::<&Mesh3d>();
    app.update();
    assert_eq!(roots.iter(app.world()).count(), 0);
    {
        let mut squad = app.world_mut().resource_mut::<Squad>();
        let p = squad.peers.get_mut(&2).unwrap();
        p.pose.ship = own;
        p.pose.ship.advance(DVec3::X * 150.);
        p.pose.walker = Some(p.pose.ship);
        p.pose.landed = true;
        p.seq += 1;
        p.received = Instant::now();
    }
    app.update();
    let first: Vec<_> = roots.iter(app.world()).collect();
    assert_eq!(first.len(), 2);
    // The remote packet places the boots at ship height. Both the
    // initial spawn and subsequent updates should follow our terrain.
    let mut boots = app
        .world_mut()
        .query_filtered::<&Transform, With<suit::Suit>>();
    for _ in 0..2 {
        let offset = boots.single(app.world()).unwrap().translation.as_dvec3();
        let world = own.world() + own.frame() * offset;
        let floor = terrain::local_height(own.body, world.normalize(), None);
        assert!((world.length() - own.radius() - floor).abs() < 0.001);
        app.update();
    }
    assert!(visuals.iter(app.world()).count() > 0);
    let mut local = app
        .world_mut()
        .query_filtered::<Entity, Or<(With<ships::Drive>, With<PointLight>)>>();
    assert_eq!(local.iter(app.world()).count(), 0);
    {
        let mut squad = app.world_mut().resource_mut::<Squad>();
        let p = squad.peers.get_mut(&2).unwrap();
        p.seq = 1;
        p.received = Instant::now();
        p.pose.walker = None;
    }
    app.update();
    assert_eq!(roots.iter(app.world()).count(), 1);
    assert!(first.iter().all(|&e| app.world().get_entity(e).is_err()));
    // An unsanctioned cabin announcement cannot spawn a passenger.
    use super::super::squad::Cabin;
    app.world_mut().resource_mut::<Squad>().cabins.insert(
        3,
        (
            Cabin {
                enabled: true,
                aboard: 1,
                local: Some([3., ships::LOWER_DECK, -12., 0.]),
                ..default()
            },
            Instant::now(),
        ),
    );
    let mut pose = app.world().resource::<Squad>().peers[&2].pose;
    pose.ship = own;
    pose.ship.advance(DVec3::X * 155.); // Duplicate hull at a common spawn.
    app.world_mut().resource_mut::<Squad>().peers.insert(
        3,
        Peer {
            name: "领航".into(),
            pose,
            received: Instant::now(),
            seq: 1,
        },
    );
    app.update();
    assert_eq!(roots.iter(app.world()).count(), 1);
    assert_eq!(
        app.world_mut()
            .query::<&Remote>()
            .single(app.world())
            .unwrap()
            .track
            .to
            .id,
        2
    );
    app.world_mut().resource_mut::<Squad>().peers.clear();
    app.update();
    assert_eq!(roots.iter(app.world()).count(), 0);
    assert_eq!(visuals.iter(app.world()).count(), 0);
}

fn passenger() -> (Passport, Squad, Position) {
    use crate::voyage::{
        coop,
        squad::{Cabin, Pose},
    };
    use serde_json::json;
    let mut pass = Passport::preview("earth", false);
    let mut s = Squad::default();
    s.office.activate();
    coop::update(&mut s, &mut pass, &mut Flight::default());
    s.office.issue(json!({"Bridge":{"Open":true}}));

    let ship = pass.log.ship;
    let mut park = ship;
    park.advance(DVec3::X * 150.);
    let pose = Pose {
        ship,
        walker: None,
        landed: false,
        variant: 3,
        paint: [32; 3],
        trim: [96; 3],
        bank: 0.,
        utc: 1_767_225_600.,
        velocity: bevy::math::DVec3::ZERO,
        capture_nav: None,
        clock: 0,
        thrust: 0.,
    };
    // Use different permanent and connection IDs. The guest must go
    // through the actual host manifest, including an accepted order.
    let mut guest = coop::Office::default();
    guest.readout(2, 0, true);
    s.office
        .ingest(7, guest.token(), "旅客", &pose, &guest.request().unwrap());
    assert!(guest.install(&s.office.snapshot(7).unwrap().1));
    guest.issue(json!({"Bridge":{"Board":1}}));
    s.office
        .ingest(7, guest.token(), "旅客", &pose, &guest.request().unwrap());
    assert_eq!(s.office.rides(7), Some(1));

    let now = Instant::now();
    s.peers.insert(
        7,
        Peer {
            name: "旅客".into(),
            pose,
            received: now,
            seq: 4,
        },
    );
    let cabin = Cabin {
        enabled: true,
        aboard: 1,
        epoch: s.office.party().epochs[&7],
        park: Some(park),
        local: Some([3.5, ships::LOWER_DECK, -12., 0.5]),
        ..default()
    };
    s.cabins.insert(7, (cabin, now));
    (pass, s, park)
}

#[test]
fn manifest_separates_people_from_parked_hulls_and_clears_removed_crew() {
    use serde_json::json;
    let (mut pass, mut s, park) = passenger();
    let mut pending = Vec::new();
    deck::gather(&s, &pass, &mut pending);
    assert_eq!(pending.len(), 2);
    assert!(matches!(pending[0].model, Model::Ship(3, _)));
    assert_eq!(pending[0].frame.point, park.world());
    assert!(matches!(pending[1].model, Model::Crew(1, _)));
    assert_eq!(pending[1].frame.point.x, 3.5);
    // A body switch transports the crew but leaves the parked ship behind.
    pass.log.ship = Position::anchor(6);
    pending.clear();
    deck::gather(&s, &pass, &mut pending);
    assert_eq!(pending.len(), 1);
    assert!(matches!(pending[0].model, Model::Crew(1, _)));
    assert_eq!(pending[0].body, 6);
    // The late movement packet after a recall is not a boarding permit.
    s.office.issue(json!({"Bridge":{"Recall":2}}));
    assert_eq!(s.office.rides(7), None);
    pending.clear();
    deck::gather(&s, &pass, &mut pending);
    assert!(pending.is_empty());
}

#[test]
fn rolled_deck_uses_local_motion_and_never_snaps_boots_to_terrain() {
    let mut ship = Position::anchor(2);
    let mut start = snapshot(ship);
    start.model = Model::Crew(1, [130; 3]);
    start.frame = Frame {
        point: DVec3::new(0., 0.35, -12.),
        rotation: DQuat::from_rotation_y(0.32),
        hip_drop: 0.,
    };
    let mut track = Track {
        from: start.frame,
        to: start,
    };
    let mut next = start;
    next.received += Duration::from_millis(66);
    next.frame.point.y += 0.25;
    assert!(start.continues(&next)); // Cabin datagram first.
    track.push(next);
    next.seq += 1;
    track.push(next); // Arrival of the pose does not retime the lift.
    let (local, speed) = track.sample(next.received + Duration::from_secs_f64(TICK / 2.));
    assert!(speed.distance(DVec3::Y * 3.75) < 1e-5);
    assert!((local.point.y - 0.475).abs() < 1e-6);
    let member = Aboard::new(7, local);
    for _ in 0..5 {
        ship.advance(DVec3::X * 5_000.);
        ship.yaw += 1.54;
        ship.pitch *= -0.95;
        let hull = Frame::at(ship, Some(1.33));
        let pose = member.on(hull);
        let relative = next
            .on_surface(pose, ship, &terrain::Pads::default())
            .relative(ship);
        let rot = Quat::from_euler(EulerRot::YXZ, ship.yaw, ship.pitch, 1.33);
        assert!((rot.inverse() * relative.translation).distance(local.point.as_vec3()) < 1e-4);
        assert!((relative.rotation * Vec3::Y).distance(rot * Vec3::Y) < 1e-4);
        let camera = relative.transform_point(Vec3::Y * 1.68);
        assert!(!next.visible(pose, ship, ship, camera));
        assert!(next.visible(pose, ship, ship, camera + rot * Vec3::X));
    }
}

#[test]
fn an_open_lift_stays_visible_on_foot() {
    use crate::voyage::boarding;
    let mut ship = Position::anchor(2);
    ship.pitch = 0.; // The deployed lift uses the level landing frame.
    let mut own = ship;
    own.advance(DVec3::X * 150.);
    let mut eye = ship;
    boarding::deck::place(ship, &mut eye, boarding::deck::OUTER, ships::PLATFORM_FLOOR);
    let mut hull = snapshot(ship);
    assert!(!hull.visible(hull.frame, own, eye, Vec3::ZERO));
    hull.landed = true;
    assert!(hull.visible(hull.frame, own, eye, Vec3::ZERO));
    assert!(!hull.visible(hull.frame, ship, eye, Vec3::ZERO));
}

#[test]
fn hovering_shuttle_survives_touchdown_but_never_clips_through_a_camera() {
    let mut own = Position::anchor(3);
    own.pitch = 0.;
    let mut parked = snapshot(own);
    parked.frame.point += own.up * 65.;
    assert!(parked.visible(parked.frame, own, own, Vec3::ZERO));
    assert!(!parked.visible(parked.frame, own, own, Vec3::Y * 45.));
    parked.frame.point -= own.up * 20.;
    assert!(!parked.visible(parked.frame, own, own, Vec3::ZERO));
    parked.frame.point = own.world() + own.east * 65.;
    assert!(!parked.visible(parked.frame, own, own, Vec3::ZERO));
}

#[test]
fn slow_frames_keep_the_same_walking_rig_across_the_outer_lift_in_both_directions() {
    use crate::voyage::{Mode, boarding::deck::place, land};
    use bevy::{
        asset::AssetPlugin, mesh::skinning::SkinnedMeshInverseBindposes, time::TimeUpdateStrategy,
    };
    let (mut pass, mut squad, _) = passenger();
    land(&mut pass.log);
    let ship = pass.log.ship;
    let mut app = App::new();
    let step = Duration::from_millis(100);
    squad.cabins.get_mut(&7).unwrap().0.park = None;
    app.add_plugins((MinimalPlugins, AssetPlugin::default()))
        .init_asset::<Mesh>()
        .init_asset::<bevy::gltf::Gltf>()
        .init_asset::<StandardMaterial>()
        .init_asset::<Image>()
        .init_asset::<SkinnedMeshInverseBindposes>()
        .insert_resource(TimeUpdateStrategy::ManualDuration(step))
        .insert_resource(pass)
        .insert_resource(squad)
        .add_systems(Update, (sync, suit::animate).chain());
    app.world_mut()
        .spawn((Camera3d::default(), Transform::IDENTITY));
    let mut rigs = app
        .world_mut()
        .query_filtered::<Entity, (With<Remote>, With<suit::Suit>)>();
    let mut draw = |app: &mut App, x: f32, deck: bool| {
        // Only the simulation clock is manual. Age each datagram by
        // one complete frame, independent of asset startup or CPU load.
        let stamp = Instant::now() - step;
        {
            let mut s = app.world_mut().resource_mut::<Squad>();
            let (cabin, time) = s.cabins.get_mut(&7).unwrap();
            *time = stamp;
            cabin.local = deck.then_some([x, ships::PLATFORM_FLOOR, -12., 0.]);
            cabin.outside = true;
            let peer = s.peers.get_mut(&7).unwrap();
            peer.received = stamp;
            peer.seq += 1;
            peer.pose.ship = ship;
            peer.pose.landed = true;
            let mut feet = ship;
            place(
                ship,
                &mut feet,
                Vec2::new(x, -12.),
                -ships::GROUND_CLEARANCE,
            );
            peer.pose.walker = Some(feet);
        }
        app.update();
        let id = rigs.single(app.world()).unwrap();
        assert_eq!(app.world().get::<Aboard>(id).is_some(), deck);
        let suit = app.world().get::<suit::Suit>(id).unwrap();
        // Gait follows horizontal travel across the 17 cm lip.
        (id, suit.velocity.xz().length(), suit.gait_phase())
    };
    let (id, _, _) = draw(&mut app, 12.3, true);
    let (crew, speed, phase) = draw(&mut app, 12.6, true);
    assert_eq!(crew, id);
    assert!((speed - 3.).abs() < 0.001 && phase > 0.);
    let (outside, speed, next) = draw(&mut app, 12.9, false);
    assert_eq!(outside, id);
    assert!(speed > 2.9 && next > phase);
    {
        let mut observer = app.world_mut().resource_mut::<Passport>();
        let mut eye = ship;
        eye.advance(DVec3::X * 8.);
        observer.log.walker = Some(eye);
        observer.log.mode = Mode::Walk;
    }
    let (still, speed, phase) = draw(&mut app, 12.9, false);
    assert_eq!(still, id);
    assert!(speed < 0.001 && phase > 0.);
    let (back, speed, phase) = draw(&mut app, 12.6, true);
    assert_eq!(back, id);
    // A positive transmitted height survives the transition back to
    // the lift. Only a sample below real soil is projected up to it.
    let mut ground = ship;
    place(
        ship,
        &mut ground,
        Vec2::new(12.9, -12.),
        -ships::GROUND_CLEARANCE,
    );
    ground.altitude = ground.altitude.max(terrain::height(ground.body, ground.up));
    let to_lift = crate::voyage::boarding::deck::local(ship, ground).xz() - Vec2::new(12.6, -12.);
    let expected = to_lift.length() / step.as_secs_f32();
    assert!(
        (speed - expected).abs() < 0.01 && phase > 0.,
        "{speed} vs {expected}"
    );
    app.world_mut().resource_mut::<Passport>().log.ship.yaw += 0.7;
    assert_eq!(draw(&mut app, 12.6, true).1, 0.);
    assert_ne!(draw(&mut app, 40., false).0, id);
}

#[test]
fn the_side_of_a_parked_wing_remains_visible_on_foot() {
    let mut eye = Position::anchor(1);
    eye.altitude = terrain::height(1, eye.up) + f64::from(ships::GROUND_CLEARANCE);
    eye.pitch = 0.;
    eye.yaw = 0.;
    let mut home = eye;
    home.advance(DVec3::X * 180.);
    let mut other = snapshot(eye);
    other.landed = true;
    assert!(other.visible(other.frame, home, eye, Vec3::X * 41.));
    assert!(!other.visible(other.frame, home, eye, Vec3::X * 4.));
    for x in [-20., 0., 20.] {
        assert!(other.visible(other.frame, home, eye, Vec3::new(x, -8.72, 8.)));
    }
    assert!(!other.visible(other.frame, home, eye, Vec3::new(5., -8.72, -22.)));
    assert!(!other.visible(other.frame, home, eye, Vec3::new(9.34, -8.72, -12.)));
    other.landed = false;
    assert!(!other.visible(other.frame, home, eye, Vec3::X * 41.));
    let mut last = 1.;
    for dy in 0..80 {
        let mut p = eye;
        p.altitude += f64::from(dy);
        let gear = other.gear(Frame::at(p, Some(0.)), eye);
        assert!(gear <= last && last - gear < 0.025);
        last = gear;
    }
    assert_eq!(last, 0.);
}

#[test]
fn surface_suits_keep_jump_and_rock_elevation_but_reject_invalid_heights() {
    let mut p = Position::anchor(3);
    let pads = terrain::Pads::default();
    let floor = pads.height(p.body, p.up);
    let mut sample = snapshot(p);
    sample.model = Model::Suit([0; 3]);
    for (height, want) in [
        (0.33, 0.33),
        (4.69, 4.69),
        (-0.4, 0.),
        (10.4, 0.),
        (2_000., 0.),
    ] {
        p.altitude = floor + height;
        let frame = sample.on_surface(Frame::at(p, None), p, &pads);
        assert!((frame.point.length() - p.radius() - floor - want).abs() < 0.0001);
    }
}

#[test]
fn remote_lift_uses_only_fresh_vertical_courses_and_never_double_tilts_capture() {
    use crate::voyage::squad::{Cabin, Pose};
    let mut ship = Position::anchor(2);
    ship.pitch = 0.;
    ship.altitude = terrain::height(ship.body, ship.up) + 16.;
    let now = Instant::now();
    let mut squad = Squad::default();
    squad.peers.insert(
        2,
        Peer {
            name: "test".into(),
            seq: 1,
            received: now,
            pose: Pose {
                ship,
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
            },
        },
    );
    let sample = |s: &Squad, t| {
        let mut frame = Snapshot::hull(2, &s.peers[&2]);
        frame.approach(s, t);
        frame
    };
    assert_eq!(sample(&squad, now).lift_shift, 0.);
    let expected = terrain::tilt_weight(16.) * terrain::lift_shift(ship);
    for transit in [2, 3] {
        squad.cabins.insert(
            2,
            (
                Cabin {
                    enabled: true,
                    transit,
                    ..default()
                },
                now,
            ),
        );
        assert!((sample(&squad, now).lift_shift - expected).abs() < 1e-5);
        assert_eq!(
            sample(&squad, now + crate::voyage::crew::SIGNAL).lift_shift,
            0.
        );
    }
    let pose = &mut squad.peers.get_mut(&2).unwrap().pose;
    pose.capture_nav = Some([ship.yaw, ship.pitch]);
    pose.ship.yaw += 0.3;
    pose.bank = 0.12;
    let rotation = Frame::at(pose.ship, Some(pose.bank)).rotation;
    let visible = sample(&squad, now);
    assert_eq!(visible.frame.rotation, rotation);
    assert!((visible.lift_shift - expected).abs() < 1e-5);
}
