//! Factory presentation. The terrain owns the mounting plates and the lifetime
//! of their models. Machine logic (including the moving lumberbot Transform)
//! is read-only here. Only the closest workstations get moving parts.

mod models;
mod signals;

use bevy::prelude::*;
use std::collections::{HashMap, HashSet};
use std::f32::consts::FRAC_PI_2;

use crate::data::{self, CHUNK};
use crate::factory::{self, Machine, MachineKind, MachineState};
use crate::player::Player;
use crate::schedule::{GameSet, GameState};
use crate::space::{FlightMode, ShipState};
use crate::ui::IconMaterials;
use crate::world::{ChunkMesh, World as GameWorld};
use models::Model;
use signals::{Signal, activity};

const DETAIL_RADIUS: f32 = 30.;
const DETAIL_LIMIT: usize = 96;
const NEW_BODIES_PER_FRAME: usize = 128;
const MACHINE_LIGHT_POOL: usize = 4;
const CARGO_SLOTS: usize = 4;

#[derive(Resource)]
struct Kit {
    models: HashMap<MachineKind, Model>,
    casing: Handle<StandardMaterial>,
    lenses: HashMap<Signal, Handle<StandardMaterial>>,
}

#[derive(Component)]
struct MachineLight(usize);

fn setup(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let casing = materials.add(StandardMaterial {
        metallic: 0.24,
        perceptual_roughness: 0.54,
        ..default()
    });
    let mut models = HashMap::new();
    for id in factory::MACHINE_BLOCK_IDS {
        let block = data::block_by_id(id);
        let kind = MachineKind::from_block_key(block.key);
        models.insert(
            kind,
            models::bake(kind, block.lowbox.unwrap_or(1.), &mut meshes),
        );
    }
    let lenses = Signal::ALL
        .into_iter()
        .map(|signal| {
            let tint = signal.tint();
            let material = materials.add(StandardMaterial {
                base_color: tint,
                emissive: tint.to_linear() * if signal == Signal::Off { 0. } else { 1.12 },
                perceptual_roughness: 0.38,
                ..default()
            });
            (signal, material)
        })
        .collect();
    commands.insert_resource(Kit {
        models,
        casing,
        lenses,
    });
    for slot in 0..MACHINE_LIGHT_POOL {
        commands.spawn((
            PointLight {
                intensity: 0.,
                range: 5.5,
                shadow_maps_enabled: false,
                ..default()
            },
            Transform::default(),
            MachineLight(slot),
        ));
    }
}

type Cell = (i32, i32);

fn chunk(m: &Machine) -> Cell {
    (m.pos[0].div_euclid(CHUNK), m.pos[2].div_euclid(CHUNK))
}

fn origin(m: &Machine) -> Vec3 {
    IVec3::from_array(m.pos).as_vec3() + Vec3::new(0.5, 0., 0.5)
}

fn facing(dir: u8) -> Quat {
    Quat::from_rotation_y(-FRAC_PI_2 * (dir % 4) as f32)
}

fn root_pose(m: &Machine, height: f32) -> Transform {
    Transform::from_translation(origin(m))
        .with_rotation(facing(m.dir))
        .with_scale(Vec3::new(1., height, 1.))
}

#[derive(Component)]
struct Body {
    owner: Entity,
    cell: Cell,
}

#[derive(Component)]
struct Detail;

#[derive(Default)]
struct Parts {
    drive: Option<Entity>,
    lens: Option<Entity>,
    cargo: [Option<Entity>; CARGO_SLOTS],
    phase: f32,
    status: signals::Status,
}

struct Rig {
    root: Entity,
    dir: u8,
    // Distant rigs need just a root; don't reserve an entire cargo pool for
    // every single block in a large factory.
    parts: Option<Box<Parts>>,
}

#[derive(Resource, Default)]
struct MachineFx {
    /// Logical machines outlive their chunks. Index once on placement/load,
    /// rather than walking every machine in the save every render frame.
    cells: HashMap<Cell, HashSet<Entity>>,
    dirty: HashSet<Cell>,
    rigs: HashMap<Entity, Rig>,
    near: Vec<Entity>,
    refresh: f32,
    animate: f32,
    sample: bool,
    visible: bool,
}

impl MachineFx {
    fn remove_rig(&mut self, owner: Entity) -> Option<Rig> {
        let rig = self.rigs.remove(&owner)?;
        if rig.parts.is_some() {
            self.near.retain(|&e| e != owner);
        }
        Some(rig)
    }
}

fn track(add: On<Add<Machine>>, machines: Query<&Machine>, mut fx: ResMut<MachineFx>) {
    let Ok(m) = machines.get(add.entity) else {
        return;
    };
    let cell = chunk(m);
    fx.cells.entry(cell).or_default().insert(add.entity);
    fx.dirty.insert(cell);
}

fn untrack(
    remove: On<Remove<Machine>>,
    machines: Query<&Machine>,
    mut fx: ResMut<MachineFx>,
    mut commands: Commands,
) {
    if let Ok(m) = machines.get(remove.entity) {
        let cell = chunk(m);
        if let Some(index) = fx.cells.get_mut(&cell) {
            index.remove(&remove.entity);
            if index.is_empty() {
                fx.cells.remove(&cell);
            }
        }
    }
    if let Some(rig) = fx.remove_rig(remove.entity) {
        commands.entity(rig.root).try_despawn();
    }
}

fn chunk_ready(add: On<Add<ChunkMesh>>, chunks: Query<&ChunkMesh>, mut fx: ResMut<MachineFx>) {
    if let Ok(c) = chunks.get(add.entity) {
        let cell = (c.cx, c.cz);
        if fx.cells.contains_key(&cell) {
            fx.dirty.insert(cell);
        }
    }
}

fn forget_body(remove: On<Remove<Body>>, bodies: Query<&Body>, mut fx: ResMut<MachineFx>) {
    let Ok(body) = bodies.get(remove.entity) else {
        return;
    };
    if fx
        .rigs
        .get(&body.owner)
        .is_some_and(|rig| rig.root == remove.entity)
    {
        fx.remove_rig(body.owner);
        // A remesh can drop just the parent bucket, without evicting the cell.
        if fx.cells.contains_key(&body.cell) {
            fx.dirty.insert(body.cell);
        }
    }
}

/// Chunk meshes have identity transforms and own their descendants. This
/// handles evictions, warp, planet switches (including same-seed worlds) and
/// shared ground-scene visibility without tagging children as InGame twice.
fn parent(world: &GameWorld, (x, z): Cell) -> Option<Entity> {
    let c = world.get_chunk(x, z)?;
    c.mesh
        .or(c.special_mesh)
        .or(c.emissive_mesh)
        .or(c.cutout_mesh)
        .or(c.transparent_mesh)
        .or(c.water_mesh)
}

fn mount(
    commands: &mut Commands,
    world: &GameWorld,
    machines: &Query<&Machine>,
    kit: &Kit,
    fx: &mut MachineFx,
    eye: Vec3,
    pending: &mut Vec<Cell>,
) -> bool {
    pending.clear();
    pending.extend(fx.dirty.drain());
    pending.sort_unstable_by_key(|&(x, z)| {
        let dx = x - crate::world::cf(eye.x);
        let dz = z - crate::world::cf(eye.z);
        dx.saturating_mul(dx).saturating_add(dz.saturating_mul(dz))
    });
    let mut spawned = 0;
    for &cell in pending.iter() {
        let Some(parent) = parent(world, cell) else {
            continue;
        };
        let Some(index) = fx.cells.get(&cell) else {
            continue;
        };
        for &owner in index {
            if fx.rigs.contains_key(&owner) {
                continue;
            }
            if spawned >= NEW_BODIES_PER_FRAME {
                fx.dirty.insert(cell);
                break;
            }
            let Ok(m) = machines.get(owner) else { continue };
            let Some(model) = kit.models.get(&m.kind) else {
                continue;
            };
            if data::block_by_id(world.get(m.pos[0], m.pos[1], m.pos[2])).machine
                != Some(m.kind.block_key())
            {
                continue;
            }
            let root = commands
                .spawn((
                    Mesh3d(model.distant.clone()),
                    MeshMaterial3d(kit.casing.clone()),
                    root_pose(m, model.height),
                    Visibility::Inherited,
                    Body { owner, cell },
                    ChildOf(parent),
                ))
                .id();
            fx.rigs.insert(
                owner,
                Rig {
                    root,
                    dir: m.dir,
                    parts: None,
                },
            );
            spawned += 1;
        }
    }
    spawned > 0
}

fn trim_nearest(candidates: &mut Vec<(f32, Entity)>) {
    let order = |a: &(f32, Entity), b: &(f32, Entity)| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1));
    if candidates.len() > DETAIL_LIMIT {
        candidates.select_nth_unstable_by(DETAIL_LIMIT, order);
        candidates.truncate(DETAIL_LIMIT);
    }
    candidates.sort_unstable_by(order);
}

fn select(
    commands: &mut Commands,
    machines: &Query<&Machine>,
    kit: &Kit,
    fx: &mut MachineFx,
    eye: Vec3,
    candidates: &mut Vec<(f32, Entity)>,
) {
    candidates.clear();
    let radius = (DETAIL_RADIUS / CHUNK as f32).ceil() as i32;
    let (cx, cz) = (crate::world::cf(eye.x), crate::world::cf(eye.z));
    for x in cx - radius..=cx + radius {
        for z in cz - radius..=cz + radius {
            let Some(index) = fx.cells.get(&(x, z)) else {
                continue;
            };
            for &entity in index {
                let Ok(m) = machines.get(entity) else {
                    continue;
                };
                let d = origin(m).distance_squared(eye);
                if d <= DETAIL_RADIUS * DETAIL_RADIUS && fx.rigs.contains_key(&entity) {
                    candidates.push((d, entity));
                }
            }
        }
    }
    trim_nearest(candidates);
    for &owner in &fx.near {
        if candidates.iter().any(|&(_, e)| e == owner) {
            continue;
        }
        let Some(rig) = fx.rigs.get_mut(&owner) else {
            continue;
        };
        let Ok(m) = machines.get(owner) else { continue };
        let model = &kit.models[&m.kind];
        commands
            .entity(rig.root)
            .insert(Mesh3d(model.distant.clone()));
        if let Some(parts) = rig.parts.take() {
            for part in [parts.drive, parts.lens]
                .into_iter()
                .chain(parts.cargo)
                .flatten()
            {
                commands.entity(part).try_despawn();
            }
        }
    }
    fx.near.clear();
    for &(_, owner) in candidates.iter() {
        let Some(rig) = fx.rigs.get_mut(&owner) else {
            continue;
        };
        let Ok(m) = machines.get(owner) else { continue };
        let model = &kit.models[&m.kind];
        if rig.dir != m.dir {
            commands.entity(rig.root).insert(root_pose(m, model.height));
            rig.dir = m.dir;
        }
        if rig.parts.is_none() {
            commands
                .entity(rig.root)
                .insert(Mesh3d(model.shell.clone()));
            let phase = (owner.index().index() % 97) as f32 * 0.137;
            let mut part = |mesh: &Handle<Mesh>, mat: &Handle<StandardMaterial>, transform| {
                commands
                    .spawn((
                        Mesh3d(mesh.clone()),
                        MeshMaterial3d(mat.clone()),
                        transform,
                        Visibility::Inherited,
                        Detail,
                        ChildOf(rig.root),
                    ))
                    .id()
            };
            let drive = model
                .drive
                .as_ref()
                .map(|mesh| part(mesh, &kit.casing, models::drive_pose(m.kind, phase, 0.)));
            let lens = model
                .lens
                .as_ref()
                .map(|mesh| part(mesh, &kit.lenses[&Signal::Off], Transform::default()));
            rig.parts = Some(Box::new(Parts {
                drive,
                lens,
                phase,
                ..default()
            }));
        }
        fx.near.push(owner);
    }
}

#[allow(clippy::too_many_arguments)]
fn sync_models(
    time: Res<Time>,
    mut commands: Commands,
    mode: Res<FlightMode>,
    ship: Res<ShipState>,
    player: Query<&Player>,
    world: Res<GameWorld>,
    machines: Query<&Machine>,
    kit: Res<Kit>,
    mut fx: ResMut<MachineFx>,
    mut pending: Local<Vec<Cell>>,
    mut candidates: Local<Vec<(f32, Entity)>>,
) {
    let was_visible = fx.visible;
    fx.visible = mode.ground_scene();
    fx.sample = false;
    if !fx.visible {
        return;
    }
    let eye = if mode.ship_cam() {
        ship.pos.as_vec3()
    } else if let Ok(p) = player.single() {
        p.pos.as_vec3()
    } else {
        return;
    };
    let installed = !fx.dirty.is_empty()
        && mount(
            &mut commands,
            &world,
            &machines,
            &kit,
            &mut fx,
            eye,
            &mut pending,
        );
    fx.animate += time.delta_secs();
    fx.refresh -= time.delta_secs();
    if !was_visible || fx.refresh <= 0. || installed {
        fx.sample = !was_visible || fx.refresh <= 0.;
        if fx.sample {
            fx.refresh = factory::TICK;
        }
        select(
            &mut commands,
            &machines,
            &kit,
            &mut fx,
            eye,
            &mut candidates,
        );
    }
}

type Details<'w, 's> = Query<
    'w,
    's,
    (
        &'static mut Transform,
        &'static mut MeshMaterial3d<StandardMaterial>,
        &'static mut Visibility,
    ),
    With<Detail>,
>;

/// The filter diverts nonmatching freight to its right. Splitters try three
/// exits in sequence; show their current first choice, not a guessed transfer.
fn cargo_pose(
    kind: MachineKind,
    state: &MachineState,
    item: &factory::BeltItem,
    height: f32,
) -> Transform {
    let t = item.t.clamp(0., 1.);
    let exit = match state {
        MachineState::Router(r) if kind == MachineKind::Filter => {
            if r.filter.as_deref() == Some(item.item.as_str()) {
                Vec3::X
            } else {
                Vec3::Z
            }
        }
        MachineState::Router(r) => [-Vec3::Z, Vec3::X, Vec3::Z][r.route as usize % 3],
        _ => Vec3::X,
    };
    let dir = if t < 0.5 { Vec3::X } else { exit };
    Transform::from_translation(dir * ((t - 0.5) * 0.78) + Vec3::Y * (1. + 0.006 / height))
        .with_scale(Vec3::splat(0.43))
}

fn cargo(
    commands: &mut Commands,
    details: &mut Details,
    icons: &IconMaterials,
    rig: &mut Rig,
    m: &Machine,
    state: &MachineState,
    height: f32,
) {
    let items = match state {
        MachineState::Belt(b) if matches!(m.kind, MachineKind::Belt | MachineKind::Pump) => {
            &b.items
        }
        MachineState::Router(r) => &r.items,
        _ => return,
    };
    let Some(parts) = &mut rig.parts else { return };
    for (slot, entity) in parts.cargo.iter_mut().enumerate() {
        let Some(item) = items.get(slot) else {
            if let Some(e) = *entity
                && let Ok((_, _, mut visible)) = details.get_mut(e)
                && *visible != Visibility::Hidden
            {
                *visible = Visibility::Hidden;
            }
            continue;
        };
        let icon = icons.map.get(&item.item).unwrap_or(&icons.fallback);
        let pose = cargo_pose(m.kind, state, item, height);
        if let Some(e) = *entity {
            if let Ok((mut transform, mut material, mut visible)) = details.get_mut(e) {
                if *transform != pose {
                    *transform = pose;
                }
                // Queue order can change while slot count stays constant.
                if &material.0 != icon {
                    material.0 = icon.clone();
                }
                if *visible != Visibility::Inherited {
                    *visible = Visibility::Inherited;
                }
            }
        } else {
            *entity = Some(
                commands
                    .spawn((
                        Mesh3d(icons.quad.clone()),
                        MeshMaterial3d(icon.clone()),
                        pose,
                        Visibility::Inherited,
                        Detail,
                        ChildOf(rig.root),
                    ))
                    .id(),
            );
        }
    }
}

fn animate(
    mut commands: Commands,
    mut fx: ResMut<MachineFx>,
    kit: Res<Kit>,
    icons: Res<IconMaterials>,
    machines: Query<(&Machine, &MachineState)>,
    mut details: Details,
) {
    let fx = &mut *fx;
    if !fx.visible || (!fx.sample && fx.animate < 1. / 30.) {
        return;
    }
    let dt = fx.animate.min(0.1);
    fx.animate = 0.;
    for &owner in &fx.near {
        let Some(rig) = fx.rigs.get_mut(&owner) else {
            continue;
        };
        let Ok((m, state)) = machines.get(owner) else {
            continue;
        };
        let Some(parts) = &mut rig.parts else {
            continue;
        };
        // Tank fill, routing, fuel and cooling change at simulation cadence;
        // share the sample with particle and lighting assignment as well.
        if fx.sample {
            parts.status = activity(m, state);
        }
        let status = &parts.status;
        if let Some(drive) = parts.drive
            && let Ok((mut pose, _, _)) = details.get_mut(drive)
        {
            if status.working {
                parts.phase += dt;
            }
            let next = models::drive_pose(m.kind, parts.phase, status.recoil);
            if *pose != next {
                *pose = next;
            }
        }
        if !fx.sample {
            continue;
        }
        if let Some(lens) = parts.lens
            && let Ok((mut pose, mut material, _)) = details.get_mut(lens)
        {
            let next = &kit.lenses[&status.signal];
            if &material.0 != next {
                material.0 = next.clone();
            }
            if matches!(m.kind, MachineKind::Tank | MachineKind::Battery) {
                let level = status.level.max(0.02);
                if pose.scale.y != level || pose.translation.y != 0.23 {
                    pose.scale.y = level;
                    pose.translation.y = 0.23;
                }
            }
        }
        cargo(
            &mut commands,
            &mut details,
            &icons,
            rig,
            m,
            state,
            kit.models[&m.kind].height,
        );
    }
}

fn reset(mut fx: ResMut<MachineFx>, mut lights: Query<&mut PointLight, With<MachineLight>>) {
    *fx = MachineFx::default();
    for mut light in &mut lights {
        light.intensity = 0.;
    }
}

pub struct MachineFxPlugin;

impl Plugin for MachineFxPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<MachineFx>()
            .add_observer(track)
            .add_observer(untrack)
            .add_observer(chunk_ready)
            .add_observer(forget_body)
            .add_systems(Startup, setup)
            .add_systems(
                Update,
                (sync_models, animate, signals::effects)
                    .chain()
                    .in_set(GameSet::LateSwitchSky)
                    .run_if(in_state(GameState::Playing)),
            )
            .add_systems(OnExit(GameState::Playing), reset);
    }
}

#[cfg(test)]
mod tests;
