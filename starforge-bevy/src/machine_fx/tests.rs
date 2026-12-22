use super::*;
use crate::factory::{BeltItem, BeltState, RouterState};

fn machine(kind: MachineKind) -> Machine {
    Machine {
        pos: [-1, 4, -17],
        dir: 0,
        kind,
        active: false,
    }
}

#[test]
fn output_and_filter_branch_follow_factory_in_all_rotations() {
    let mut m = machine(MachineKind::Filter);
    assert_eq!(chunk(&m), (-1, -2));
    let height = data::block_by_key(m.kind.block_key()).lowbox.unwrap();
    let state = MachineState::Router(RouterState {
        filter: Some("iron".into()),
        ..default()
    });
    for dir in 0..4 {
        m.dir = dir;
        let pose = root_pose(&m, height);
        for (item, exit) in [("iron", dir), ("copper", (dir + 1) % 4)] {
            let (x, z) = factory::DIRS[exit as usize];
            let target = origin(&m) + Vec3::new(x as f32 * 0.39, height + 0.006, z as f32 * 0.39);
            let cargo = cargo_pose(
                m.kind,
                &state,
                &BeltItem {
                    item: item.into(),
                    t: 1.,
                },
                height,
            );
            assert!(pose.transform_point(cargo.translation).distance(target) < 0.00001);
        }
    }
}

#[test]
fn stale_progress_and_unpowered_pumps_do_not_emit() {
    let m = machine(MachineKind::Assembler);
    let state = MachineState::Crafter(factory::CrafterState {
        prog: 0.5,
        ..default()
    });
    let status = activity(&m, &state);
    assert!(!status.working);
    assert_eq!(status.signal, Signal::Hold);
    let m = machine(MachineKind::Medbay);
    assert!(
        !activity(
            &m,
            &MachineState::Medbay(factory::MedbayState { heal_acc: 0.8 })
        )
        .working
    );
    let mut pump = machine(MachineKind::Pump);
    let state = MachineState::Belt(BeltState {
        items: vec![BeltItem {
            item: "coolant".into(),
            t: 0.35,
        }],
    });
    assert!(!activity(&pump, &state).working);
    pump.active = true;
    assert!(activity(&pump, &state).working);
}

#[test]
fn furnace_and_reactor_use_their_own_running_flags() {
    let m = machine(MachineKind::Furnace);
    let mut furnace = factory::FurnaceState {
        prog: 0.2,
        ..default()
    };
    assert_eq!(
        activity(&m, &MachineState::Furnace(furnace.clone())).signal,
        Signal::Off
    );
    furnace.on = true;
    assert_eq!(
        activity(&m, &MachineState::Furnace(furnace)).signal,
        Signal::Hot
    );
    let m = machine(MachineKind::Reactor);
    let state = MachineState::Reactor(factory::ReactorState { fuel: 20. });
    assert_eq!(activity(&m, &state).signal, Signal::Ready);
}

#[test]
fn nearest_selection_is_bounded_stable_and_sorted() {
    let mut candidates: Vec<_> = (0..DETAIL_LIMIT * 3)
        .rev()
        .map(|i| ((i % 13) as f32, Entity::from_raw_u32(i as u32).unwrap()))
        .collect();
    let mut other = candidates.clone();
    other.reverse();
    trim_nearest(&mut candidates);
    trim_nearest(&mut other);
    assert_eq!(candidates.len(), DETAIL_LIMIT);
    assert_eq!(candidates, other);
    assert!(candidates.windows(2).all(|w| w[0].0 <= w[1].0));
    assert!(candidates.last().unwrap().0 <= 4.);
}

#[test]
fn cargo_is_reused_and_body_lifetime_follows_its_chunk() {
    let mut app = App::new();
    let mut time = Time::<()>::default();
    time.advance_by(std::time::Duration::from_millis(110));
    let m = machine(MachineKind::Belt);
    let cell = chunk(&m);
    let mut materials = Assets::<StandardMaterial>::default();
    let iron = materials.add(StandardMaterial::default());
    let copper = materials.add(StandardMaterial::default());
    app.insert_resource(time)
        .insert_resource(ShipState {
            pos: origin(&m).as_dvec3(),
            ..default()
        })
        .insert_resource(FlightMode::Atmo)
        .insert_resource(GameWorld::new(7, "lush", 3))
        .insert_resource(IconMaterials {
            quad: default(),
            fallback: default(),
            map: HashMap::from([
                ("iron".into(), iron.clone()),
                ("copper".into(), copper.clone()),
            ]),
        })
        .insert_resource(materials)
        .init_resource::<Assets<Mesh>>()
        .init_resource::<MachineFx>()
        .add_observer(track)
        .add_observer(untrack)
        .add_observer(chunk_ready)
        .add_observer(forget_body)
        .add_systems(Startup, setup)
        .add_systems(Update, (sync_models, animate, signals::effects).chain());
    let key = crate::world::ckey(cell.0, cell.1);
    app.world_mut()
        .resource_mut::<GameWorld>()
        .set(m.pos[0], m.pos[1], m.pos[2], data::ids::BELT);
    let state = |item: &str| {
        MachineState::Belt(BeltState {
            items: vec![BeltItem {
                item: item.into(),
                t: 0.5,
            }],
        })
    };
    let owner = app.world_mut().spawn((m, state("iron"))).id();
    app.update();
    assert!(app.world().resource::<MachineFx>().rigs.is_empty());
    let mount_chunk = |app: &mut App| {
        let parent = app
            .world_mut()
            .spawn((
                ChunkMesh {
                    cx: cell.0,
                    cz: cell.1,
                    world_seed: 7,
                },
                Transform::default(),
                Visibility::Inherited,
            ))
            .id();
        app.world_mut()
            .resource_mut::<GameWorld>()
            .chunks
            .get_mut(&key)
            .unwrap()
            .mesh = Some(parent);
        app.update();
        parent
    };
    let parent = mount_chunk(&mut app);
    let rig = &app.world().resource::<MachineFx>().rigs[&owner];
    let old_body = rig.root;
    let slot = rig.parts.as_ref().unwrap().cargo[0].unwrap();
    let material = |app: &App| {
        app.world()
            .get::<MeshMaterial3d<StandardMaterial>>(slot)
            .unwrap()
            .0
            .clone()
    };
    assert_eq!(material(&app), iron);
    assert_eq!(
        app.world().get::<Visibility>(old_body),
        Some(&Visibility::Inherited)
    );
    assert_eq!(
        app.world().get::<Visibility>(slot),
        Some(&Visibility::Inherited)
    );
    app.insert_resource(FlightMode::Space);
    app.update();
    assert!(!app.world().resource::<MachineFx>().visible);
    app.insert_resource(FlightMode::AtmoLand);
    app.world_mut().entity_mut(owner).insert(state("copper"));
    app.update();
    assert!(app.world().resource::<MachineFx>().visible);
    assert_eq!(material(&app), copper);
    app.world_mut()
        .entity_mut(owner)
        .insert(MachineState::for_kind(MachineKind::Belt));
    app.update();
    assert_eq!(
        app.world().get::<Visibility>(slot),
        Some(&Visibility::Hidden)
    );
    // Far away, the same root must carry only the cheaper silhouette.
    let eye = app.world().resource::<ShipState>().pos;
    app.world_mut().resource_mut::<ShipState>().pos =
        eye + (Vec3::X * (DETAIL_RADIUS + 2.)).as_dvec3();
    app.update();
    let rig = &app.world().resource::<MachineFx>().rigs[&owner];
    assert_eq!(rig.root, old_body);
    assert!(rig.parts.is_none());
    assert!(app.world().get_entity(slot).is_err());
    app.world_mut().resource_mut::<ShipState>().pos = eye;
    app.update();
    assert!(
        app.world().resource::<MachineFx>().rigs[&owner]
            .parts
            .is_some()
    );
    app.world_mut().entity_mut(parent).despawn();
    app.world_mut()
        .resource_mut::<GameWorld>()
        .chunks
        .get_mut(&key)
        .unwrap()
        .mesh = None;
    app.update();
    assert!(app.world().get_entity(old_body).is_err());
    assert!(app.world().resource::<MachineFx>().rigs.is_empty());
    mount_chunk(&mut app);
    let restored = app.world().resource::<MachineFx>().rigs[&owner].root;
    assert_ne!(restored, old_body);
    app.world_mut().entity_mut(owner).despawn();
    app.update();
    assert!(app.world().get_entity(restored).is_err());
    assert!(app.world().resource::<MachineFx>().cells.is_empty());
}
