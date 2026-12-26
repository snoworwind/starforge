//! Animated fauna, ruin guards, persistent herd streaming and dropped items.

use crate::data;
use crate::inventory::Slot;
use crate::player::Player;
use crate::rng::Rng;
use crate::schedule::{GameSet, GameState, creature_mode};
use crate::ui::IconMaterials;
use crate::world::World;
use bevy::gltf::GltfAssetLabel;
use bevy::prelude::*;
use bevy::world_serialization::WorldInstanceReady;
use bevy_world_serialization::prelude::WorldAssetRoot;
use std::collections::HashMap;
use std::time::Duration;

// ---------- Creatures（Minecraft 风格兽群系统，JS creatures.js 移植） ----------

/// 24m 生成网格（MC 同款）。
pub const CRE_CELL: f32 = 24.0;
/// 首次踏入一格时建立兽群的几率（≈ MC 区块生成生物的 1/10）。
pub const HERD_CHANCE: f32 = 0.30;
/// 玩家 128m 范围内活跃兽群数量目标（低于此值才周期补足 → 被杀后缓慢恢复）。
pub const TARGET_DENSITY: usize = 20;
/// 活跃生物上限（安全阀）。
pub const CRE_CAP: usize = 28;
/// 生成环内径：距玩家 < 24m 不生成（Minecraft 同款规则）。
pub const SPAWN_MIN: f32 = 24.0;
/// 生成环外径（Minecraft 同款 128m）。
pub const SPAWN_MAX: f32 = 128.0;
/// 距玩家 > 128m：兽群卸载休眠（保留位置/血量，不删除）。
pub const UNLOAD_D: f32 = 128.0;
/// 距玩家 < 96m：休眠兽群重载（迟滞带，避免边界抖动）。
pub const RELOAD_D: f32 = 96.0;
/// 周期生成间隔（秒），每次最多补 1 个兽群。
pub const SPAWN_INTERVAL: f32 = 0.8;
pub const FADE_IN_T: f32 = 1.0;
pub const FADE_OUT_T: f32 = 0.8;
/// 扫描细胞半径（覆盖 96m 物化半径 + 游荡）。
const BUCKET_R: i32 = 10;

#[derive(Component)]
pub struct Creature {
    pub hp: f32,
    pub radius: f32,
    pub height: f32,
    pub shoot_t: f32,
    /// 换向计时
    pub ai_t: f32,
    pub dir: Vec3,
    pub vel: Vec3,
    pub grounded: bool,
    pub home: Vec3,
    /// Brief flight response, distinct from aggression and its cooldown.
    pub(crate) startled: f32,
    surface: Option<SurfaceContact>,
    pub kind: &'static str,
    /// 模型基准缩放。出场、卸载与受击反馈在此基础上叠加。
    pub scale: f32,
    /// 模型原点离脚底的偏移（贴地时 origin.y = 地面 + 1 + foot，脚底正好在方块顶面）
    pub foot: f32,
    /// 所属兽群 nid（None = 哨兵等独立生物）
    pub nid: Option<u64>,
    /// 实际移动速度（物种速度 × 兽群归一化倍率）
    pub speed: f32,
    /// 散步/休息状态（JS state：walk 2~7s → idle 1.5~4.5s 循环）
    pub walking: bool,
    /// 出生动画偏移和累计行走距离，供足迹特效采样。
    pub anim_t: f32,
    /// 淡入计时
    pub spawn_t: f32,
    /// 淡出中（卸载休眠，不视为死亡）
    pub fading: bool,
    pub fade_t: f32,
    /// 受击反馈计时
    pub hit_t: f32,
    /// Neutral creatures retaliate for a short period after being attacked.
    pub aggro_t: f32,
    pub attack_cd: f32,
    pub windup: f32,
}

/// Animation graph prepared before a creature scene is instantiated.
///
/// The glTF scene owns the `AnimationPlayer`, so this component stays on the
/// gameplay root until `WorldInstanceReady` lets us find that player below it.
#[derive(Clone, Component)]
struct CreatureAnimationSetup {
    graph: Handle<AnimationGraph>,
    idle: AnimationNodeIndex,
    walk: AnimationNodeIndex,
    react: AnimationNodeIndex,
    strike: AnimationNodeIndex,
}

#[derive(Resource, Default)]
pub struct CreatureAnimationLibrary {
    by_model: HashMap<&'static str, CreatureAnimationSetup>,
}

/// Link an instantiated animation player back to its gameplay entity. This
/// avoids assuming that the player is a direct child of the creature root.
#[derive(Component)]
pub(crate) struct CreatureAnimationTarget {
    owner: Entity,
    idle: AnimationNodeIndex,
    walk: AnimationNodeIndex,
    react: AnimationNodeIndex,
    strike: AnimationNodeIndex,
    phase: f32,
    previous_hit: f32,
    previous_attack: f32,
    alarmed: bool,
    last_position: Vec3,
}

fn creature_animation_setup(
    model: &'static str,
    asset_server: &AssetServer,
    graphs: &mut Assets<AnimationGraph>,
    library: &mut CreatureAnimationLibrary,
) -> CreatureAnimationSetup {
    library
        .by_model
        .entry(model)
        .or_insert_with(|| {
            // tools/forge_fauna.py exports the same four slots on every rig.
            let (graph, nodes) = AnimationGraph::from_clips([
                asset_server.load(GltfAssetLabel::Animation(0).from_asset(model)),
                asset_server.load(GltfAssetLabel::Animation(1).from_asset(model)),
                asset_server.load(GltfAssetLabel::Animation(2).from_asset(model)),
                asset_server.load(GltfAssetLabel::Animation(3).from_asset(model)),
            ]);
            CreatureAnimationSetup {
                graph: graphs.add(graph),
                idle: nodes[0],
                walk: nodes[1],
                react: nodes[2],
                strike: nodes[3],
            }
        })
        .clone()
}

/// Attach the graph to the player generated inside a creature's glTF scene.
fn creature_animation_ready(
    ready: On<WorldInstanceReady>,
    mut commands: Commands,
    children: Query<&Children>,
    setups: Query<(&CreatureAnimationSetup, &Creature, &Transform)>,
    mut players: Query<&mut AnimationPlayer>,
) {
    let Ok((setup, creature, transform)) = setups.get(ready.entity) else {
        return;
    };
    for child in children.iter_descendants(ready.entity) {
        let Ok(mut player) = players.get_mut(child) else {
            continue;
        };
        // A stable phase offset also differentiates sentinels with anim_t=0.
        let phase =
            (creature.anim_t + creature.home.x * 0.371 + creature.home.z * 0.153).rem_euclid(1.0);
        let mut transitions = AnimationTransitions::new();
        transitions
            .play(&mut player, setup.idle, Duration::ZERO)
            .repeat()
            .set_seek_time(phase * 6.4)
            .set_speed(0.9 + phase * 0.2);
        commands.entity(child).insert((
            AnimationGraphHandle(setup.graph.clone()),
            transitions,
            CreatureAnimationTarget {
                owner: ready.entity,
                idle: setup.idle,
                walk: setup.walk,
                react: setup.react,
                strike: setup.strike,
                phase,
                previous_hit: 0.0,
                previous_attack: 0.0,
                alarmed: false,
                last_position: transform.translation,
            },
        ));
    }
}

/// Playback follows actual horizontal travel. An AI pushing against a cliff
/// should scan its surroundings instead of running in place.
pub fn creature_animation_system(
    time: Res<Time>,
    mut players: Query<(
        &mut AnimationPlayer,
        &mut AnimationTransitions,
        &mut CreatureAnimationTarget,
    )>,
    creatures: Query<(&Creature, &Transform)>,
    observers: Query<&Player>,
) {
    let observer = observers.single().ok();
    let dt = time.delta_secs().max(0.0001);
    for (mut player, mut transitions, mut target) in &mut players {
        let Ok((creature, transform)) = creatures.get(target.owner) else {
            continue;
        };
        let position = transform.translation;
        let speed = position.xz().distance(target.last_position.xz()) / dt;
        target.last_position = position;

        // Rising edges only. The guard recoils once on acquiring a target,
        // then braces its torso and keeps its scanner trained during pursuit.
        let alarmed = observer.is_some_and(|p| {
            if p.creative() {
                return false;
            }
            let d2 = position.distance_squared(p.pos.as_vec3());
            if creature.kind == "sentinel" {
                d2 < 16.0 * 16.0
            } else {
                creature.startled > 0.
            }
        });
        let hurt = creature.hit_t > target.previous_hit;
        let attack = creature.attack_cd > target.previous_attack;
        let startled = alarmed && !target.alarmed;
        target.previous_hit = creature.hit_t;
        target.previous_attack = creature.attack_cd;
        target.alarmed = alarmed;
        let current = transitions.get_main_animation();
        let acting = current.is_some_and(|node| {
            (node == target.react || node == target.strike)
                && player
                    .animation(node)
                    .is_some_and(|clip| !clip.is_finished())
        });
        if attack || (!acting && (hurt || startled)) {
            let action = if attack { target.strike } else { target.react };
            let clip = transitions.play(&mut player, action, Duration::from_millis(60));
            if attack && creature.windup > 0. {
                // Strike contacts at 40% of the authored .56 second clip.
                clip.set_speed((0.224 / creature.windup).clamp(0.5, 1.4));
            }
            continue;
        }
        if acting {
            continue;
        }

        let moving = creature.walking && speed > 0.1;
        let desired = if moving { target.walk } else { target.idle };
        if current != Some(desired) {
            let clip = transitions
                .play(&mut player, desired, Duration::from_millis(150))
                .repeat();
            if moving {
                // Start from the same point on the stride after a reaction.
                clip.set_seek_time((creature.anim_t * 0.61 + target.phase).rem_euclid(0.5));
            } else {
                clip.set_seek_time((time.elapsed_secs() + target.phase * 6.4).rem_euclid(6.4))
                    .set_speed(0.9 + target.phase * 0.2);
            }
        }
        if moving && let Some(clip) = player.animation_mut(desired) {
            let nominal = if creature.kind == "sentinel" {
                SENTINEL_SPEED
            } else {
                species_speed(creature.kind) * 1.8
            };
            let pace = (speed / nominal).clamp(0.5, 1.95);
            let eased = pace + (clip.speed() - pace) * (-14.0 * dt).exp();
            clip.set_speed(eased);
        }
    }
}

/// glTF uses +Z forward. Slerp picks the shorter arc across the ±π seam.
fn face_toward(rotation: Quat, heading: Vec3, dt: f32) -> Quat {
    if heading.xz().length_squared() < 0.0001 {
        return rotation;
    }
    let yaw = Quat::from_rotation_y(heading.x.atan2(heading.z));
    rotation.slerp(yaw, 1.0 - (-12.0 * dt).exp()).normalize()
}

impl Creature {
    pub fn new(home: Vec3) -> Self {
        Self {
            hp: 3.0,
            radius: 0.5,
            height: 1.0,
            shoot_t: 0.0,
            ai_t: 0.0,
            dir: Vec3::X,
            vel: Vec3::ZERO,
            grounded: false,
            home,
            startled: 0.0,
            surface: None,
            kind: "strider",
            scale: 1.0,
            foot: 0.0,
            nid: None,
            speed: 1.8,
            walking: false,
            anim_t: 0.0,
            spawn_t: 1.0,
            fading: false,
            fade_t: 0.0,
            hit_t: 0.0,
            aggro_t: 0.0,
            attack_cd: 0.0,
            windup: 0.,
        }
    }
}

/// 兽群存档记录（JS serialize herds）。
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct HerdSave {
    pub cx: i32,
    pub cz: i32,
    pub cand: usize,
    pub x: f32,
    pub z: f32,
    pub hp: f32,
    pub home_x: f32,
    pub home_z: f32,
}

/// 细胞占用/被杀位图存档（JS removedMasks：被杀候选不复活）。
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct CellSave {
    pub cx: i32,
    pub cz: i32,
    pub mask: u32,
}

/// 确定性候选点（含行为参数，JS registerCell 同序派生）。
#[derive(Clone)]
struct Cand {
    x: f32,
    z: f32,
    speed: f32,
    dir: f32,
    timer: f32,
    anim_t: f32,
}

#[derive(Clone)]
struct CellState {
    cands: Vec<Cand>,
    mask: u32,
    initialized: bool,
}

#[derive(Clone)]
struct Herd {
    nid: u64,
    cx: i32,
    cz: i32,
    cand: usize,
    x: f32,
    z: f32,
    hp: f32,
    home_x: f32,
    home_z: f32,
    speed: f32,
    dir: f32,
    timer: f32,
    anim_t: f32,
    entity: Option<Entity>,
}

/// 兽群生成器（MC 24m 网格：注册细胞 → 世界生成式掷骰 → 周期物化/卸载休眠）。
#[derive(Resource)]
pub struct CreatureSpawner {
    pub timer: f32,
    maintenance_t: f32,
    cells: HashMap<(i32, i32), CellState>,
    herds: HashMap<u64, Herd>,
}

impl Default for CreatureSpawner {
    fn default() -> Self {
        Self {
            timer: 0.0,
            maintenance_t: 0.0,
            cells: HashMap::new(),
            herds: HashMap::new(),
        }
    }
}

impl CreatureSpawner {
    /// 序列化（存档）：活跃实体回写最新位置/血量。
    pub fn serialize(
        &self,
        q: &Query<(Entity, &mut Creature, &Transform)>,
    ) -> (Vec<HerdSave>, Vec<CellSave>) {
        let mut herds: Vec<HerdSave> = Vec::new();
        for h in self.herds.values() {
            let mut x = h.x;
            let mut z = h.z;
            let mut hp = h.hp;
            if let Some(e) = h.entity
                && let Ok((_, c, tf)) = q.get(e)
            {
                x = tf.translation.x;
                z = tf.translation.z;
                hp = c.hp;
            }
            herds.push(HerdSave {
                cx: h.cx,
                cz: h.cz,
                cand: h.cand,
                x,
                z,
                hp,
                home_x: h.home_x,
                home_z: h.home_z,
            });
        }
        let cells = self
            .cells
            .iter()
            .map(|((cx, cz), c)| CellSave {
                cx: *cx,
                cz: *cz,
                mask: c.mask,
            })
            .collect();
        (herds, cells)
    }

    /// 读档恢复：兽群（位置/血量/领地）与击杀记录全部还原；被杀动物不会复活。
    /// 行为参数由 nid 确定性派生（JS herdParams）；物化时按当前生态取物种。
    pub fn restore(&mut self, world_seed: u32, herds: &[HerdSave], cells: &[CellSave]) {
        self.maintenance_t = 0.0;
        self.timer = 0.0;
        self.cells.clear();
        for c in cells.iter().take(100_000) {
            if c.cx.unsigned_abs() > 1_000_000 || c.cz.unsigned_abs() > 1_000_000 {
                continue;
            }
            self.cells
                .entry((c.cx, c.cz))
                .and_modify(|state| state.mask |= c.mask)
                .or_insert(CellState {
                    cands: Vec::new(),
                    mask: c.mask,
                    initialized: false,
                });
        }
        self.herds.clear();
        for h in herds.iter().take(100_000) {
            if h.cand >= u32::BITS as usize
                || h.cx.unsigned_abs() > 1_000_000
                || h.cz.unsigned_abs() > 1_000_000
            {
                continue;
            }
            let bit = 1u32 << h.cand;
            // A save can be captured after damage but before the regular
            // despawn pass records the kill. Treat non-positive saved HP as
            // dead and repair the cell mask instead of resurrecting it.
            if !h.hp.is_finite() || h.hp <= 0.0 {
                self.cells
                    .entry((h.cx, h.cz))
                    .and_modify(|state| state.mask |= bit)
                    .or_insert(CellState {
                        cands: Vec::new(),
                        mask: bit,
                        initialized: false,
                    });
                continue;
            }
            if self
                .cells
                .get(&(h.cx, h.cz))
                .is_some_and(|state| state.mask & bit != 0)
            {
                continue;
            }
            let nid = crate::rng::batch_seed(world_seed, h.cx, h.cz) as u64 * 64 + h.cand as u64;
            let mut rnd = Rng::new(nid as u32);
            let speed = 1.8 * (0.5 + rnd.next());
            let dir = rnd.next() * std::f32::consts::TAU;
            let timer = 1.0 + rnd.next() * 3.0;
            let anim_t = rnd.next() * 10.0;
            self.herds.insert(
                nid,
                Herd {
                    nid,
                    cx: h.cx,
                    cz: h.cz,
                    cand: h.cand,
                    x: if h.x.is_finite() { h.x } else { 0.0 },
                    z: if h.z.is_finite() { h.z } else { 0.0 },
                    hp: h.hp,
                    home_x: if h.home_x.is_finite() { h.home_x } else { 0.0 },
                    home_z: if h.home_z.is_finite() { h.home_z } else { 0.0 },
                    speed,
                    dir,
                    timer,
                    anim_t,
                    entity: None,
                },
            );
        }
        debug!(
            "CREATURE restore herds={} cells={}",
            herds.len(),
            cells.len()
        );
    }
}

/// All original rigs use metres, +Z forward and the ground as origin.
/// The mantle floats above the ground in the rig itself.
pub fn creature_model(kind: &str) -> (&'static str, f32, f32) {
    let model = match kind {
        "aurora" => "models/creatures/aurora.glb",
        "embercat" => "models/creatures/embercat.glb",
        "ram" => "models/creatures/ram.glb",
        "ibis" => "models/creatures/ibis.glb",
        "skiff" => "models/creatures/skiff.glb",
        "halite" => "models/creatures/halite.glb",

        "hopper" => "models/creatures/hopper.glb",
        "crab" => "models/creatures/crab.glb",
        "beetle" => "models/creatures/beetle.glb",
        "manta" => "models/creatures/manta.glb",
        "blob" => "models/creatures/blob.glb",
        "sentinel" => "models/creatures/sentinel.glb",
        _ => "models/creatures/strider.glb",
    };
    (model, 1.0, 0.0)
}

fn species_speed(kind: &str) -> f32 {
    match kind {
        "halite" | "crab" | "beetle" => 0.7,
        "ibis" => 0.95,
        "ram" | "skiff" => 1.25,
        "hopper" => 1.45,
        "manta" => 1.05,
        "blob" => 0.35,
        _ => 1.8,
    }
}

fn ease_in_out(t: f32) -> f32 {
    if t <= 0.0 {
        0.0
    } else if t >= 1.0 {
        1.0
    } else {
        t * t * (3.0 - 2.0 * t)
    }
}

/// 注册一个候选细胞：出生点与行为参数全部确定性（JS registerCell 同序 RNG 消耗）。
/// 世界生成式兽群掷骰：掷中即产生兽群记录（永久占据名额并计入密度）。
fn register_cell(spawner: &mut CreatureSpawner, world: &World, cx: i32, cz: i32, count: i32) {
    let key = (cx, cz);
    if let Some(cell) = spawner.cells.get(&key)
        && (cell.initialized || cell.mask != 0)
    {
        // A cell only rolls one herd. Never re-roll a saved kill against a
        // different set of candidate columns as chunks stream back in.
        return;
    }
    let seed = crate::rng::batch_seed(world.seed, cx, cz);
    let mut rnd = Rng::new(seed);
    // The low six bits encode the chosen candidate, never the species.
    let marine = world.biome().key == "ocean"
        && fauna_at(world, 0., 0., u64::from(seed) << 6) == Some("skiff");
    let ccx = cx as f32 * CRE_CELL + CRE_CELL / 2.0;
    let ccz = cz as f32 * CRE_CELL + CRE_CELL / 2.0;
    let mut cands: Vec<Cand> = Vec::new();
    for _ in 0..count.min(22) {
        // 出生点：细胞中心 12~92 格随机环（确定性），避开水体与树木顶端
        let mut wx = 0.0f32;
        let mut wz = 0.0f32;
        let mut ok = false;
        for _ in 0..8 {
            let ang = rnd.next() * std::f32::consts::TAU;
            let dist = 12.0 + rnd.next() * 80.0;
            wx = ccx + ang.cos() * dist;
            wz = ccz + ang.sin() * dist;
            let ix = wx.floor() as i32;
            let iz = wz.floor() as i32;
            ok = faunal_surface(world, ix, iz, marine).is_some();
            if ok {
                break;
            }
        }
        // 行为参数（RNG 消耗顺序与 JS 一致）
        let speed = 1.8 * (0.5 + rnd.next());
        let dir = rnd.next() * std::f32::consts::TAU;
        let timer = 1.0 + rnd.next() * 3.0;
        let anim_t = rnd.next() * 10.0;
        if ok {
            cands.push(Cand {
                x: wx,
                z: wz,
                speed,
                dir,
                timer,
                anim_t,
            });
        }
    }
    let roll = rnd.next();
    let herd_roll = !cands.is_empty() && roll < HERD_CHANCE;
    let herd_idx = if cands.is_empty() {
        0
    } else {
        rnd.range(cands.len())
    };
    spawner.cells.insert(
        key,
        CellState {
            cands,
            mask: 0,
            initialized: true,
        },
    );
    if herd_roll {
        let nid = crate::rng::batch_seed(world.seed, cx, cz) as u64 * 64 + herd_idx as u64;
        if !spawner.herds.contains_key(&nid) {
            let c = spawner.cells[&key].cands[herd_idx].clone();
            spawner.herds.insert(
                nid,
                Herd {
                    nid,
                    cx,
                    cz,
                    cand: herd_idx,
                    x: c.x,
                    z: c.z,
                    hp: 4.0,
                    home_x: c.x,
                    home_z: c.z,
                    speed: c.speed,
                    dir: c.dir,
                    timer: c.timer,
                    anim_t: c.anim_t,
                    entity: None,
                },
            );
        }
    }
}

/// A stationary herd should not scan every column from the sky on every
/// tick. Never use cached support for an absent chunk or after a block edit.
#[derive(Clone, Copy)]
struct SurfaceContact {
    at: IVec2,
    revision: u64,
    floor: Option<i32>,
}

impl Creature {
    fn support(&mut self, world: &World, pos: Vec3) -> Option<i32> {
        let at = pos.xz().floor().as_ivec2();
        let Some(chunk) =
            world.get_chunk(at.x.div_euclid(data::CHUNK), at.y.div_euclid(data::CHUNK))
        else {
            self.surface = None;
            return None;
        };
        if let Some(cache) = self.surface
            && cache.at == at
            && cache.revision == chunk.mesh_revision
        {
            return cache.floor;
        }
        let floor = faunal_surface(world, at.x, at.y, self.kind == "skiff");
        self.surface = Some(SurfaceContact {
            at,
            revision: chunk.mesh_revision,
            floor,
        });
        floor
    }
}

// Only the electric ray can clear an open water column, never lava or canopy.
fn faunal_surface(world: &World, x: i32, z: i32, marine: bool) -> Option<i32> {
    if marine && world.biome().key == "ocean" {
        let y = world.top_at(x, z);
        if world.get(x, y, z) == data::ids::WATER {
            return Some(y);
        }
    }
    world.creature_ground_at(x, z)
}

// Use the saved home anchor. Crossing an ecotone cannot change a reloaded animal.
fn fauna_at(world: &World, x: f32, z: f32, nid: u64) -> Option<&'static str> {
    use crate::world::ecology::Region::*;
    let biome = world.biome();
    if biome.haz.is_some() {
        return None;
    }
    let pool: &[&str] = match biome.key {
        "ocean" => &["skiff", "ibis", "crab", "blob"],
        "salt" => &["halite", "manta", "beetle"],
        "lush" => match world.g.origin(x, z).1 {
            Sea | Beach | River | Marsh | Fjord | Lagoon | Reef | Mangrove | Delta | PalmCoast => {
                &["ibis", "crab", "ibis", "blob"]
            }
            Meadow | Birch | Prairie | Steppe | Heath | AlpineMeadow => {
                &["aurora", "strider", "hopper", "aurora"]
            }
            Oak | Rainforest | Taiga | Cedar | Redwood | CloudForest | Karst | Larch => {
                &["embercat", "aurora", "beetle", "strider"]
            }
            Savanna | Desert | Badlands | Chaparral | Dunes => {
                &["hopper", "ram", "embercat", "strider"]
            }
            Tundra | Scree | Crag | Alpine | Moraine | Glacier | ChalkCliff => {
                &["ram", "manta", "ram"]
            }
        },
        _ => return None,
    };
    Some(pool[((nid >> 6) as usize) % pool.len()])
}

#[derive(Clone, Copy, PartialEq)]
enum Strike {
    Pounce,
    Ram,
    Discharge,
    Shards,
    Bite,
}
impl Strike {
    fn windup(self) -> f32 {
        match self {
            Self::Bite => 0.21,
            Self::Pounce => 0.28,
            Self::Ram => 0.38,
            Self::Shards => 0.35,
            Self::Discharge => 0.4,
        }
    }

    fn connects(self, locked: Vec3, delta: Vec3) -> bool {
        if self == Self::Discharge {
            return true;
        }
        let cone = match self {
            Self::Shards => 0.98,
            Self::Ram => 0.88,
            _ => 0.51,
        };
        let offset = delta.xz();
        offset.length_squared() < 0.16 || locked.xz().dot(offset.normalize_or_zero()) >= cone
    }
}

fn tactic(kind: &str, provoked: bool, dist: f32, creative: bool) -> Option<Strike> {
    if creative {
        return None;
    }
    match kind {
        "embercat" if provoked || dist < 8. => Some(Strike::Pounce),
        "ram" if provoked || dist < 4. => Some(Strike::Ram),
        "skiff" if provoked || dist < 4. => Some(Strike::Discharge),
        "halite" if provoked || dist < 7. => Some(Strike::Shards),
        "crab" | "beetle" | "hopper" if provoked => Some(Strike::Bite),
        _ => None,
    }
}

/// 物化兽群（首次生成或卸载后重载）：重校验地形，淡入出场，保留血量。
#[allow(clippy::too_many_arguments)]
fn materialize_herd(
    spawner: &mut CreatureSpawner,
    nid: u64,
    commands: &mut Commands,
    asset_server: &AssetServer,
    graphs: &mut Assets<AnimationGraph>,
    library: &mut CreatureAnimationLibrary,
    world: &World,
) -> bool {
    let Some(h) = spawner.herds.get(&nid) else {
        return false;
    };
    // 物化通过 Commands 延迟写入 ECS，但 Herd.entity 会立即记录返回的
    // Entity。这个幂等保护覆盖同一帧的补足/重载路径，杜绝重复兽群实体。
    if h.entity.is_some() {
        return false;
    }
    let h = h.clone();
    // 地形被破坏（水/树）→ 保持休眠，等恢复
    let ix = h.x.floor() as i32;
    let iz = h.z.floor() as i32;
    let Some(kind) = fauna_at(world, h.home_x, h.home_z, nid) else {
        return false;
    };
    let Some(gy) = faunal_surface(world, ix, iz, kind == "skiff") else {
        return false;
    };
    let (model, scale, y_off) = creature_model(kind);
    // The player ray uses a sphere at 40% of this height. Centre on the
    // solid torso, not on the highest frond or tip of a wing.
    let (height, radius) = match kind {
        "embercat" => (1.6, 0.57),
        "halite" => (1.6, 0.77),
        "skiff" => (2.32, 0.79),
        "aurora" | "ibis" => (2.65, 0.65),
        "hopper" => (1.95, 0.64),
        "crab" => (1.66, 0.76),
        "beetle" => (1.92, 0.72),
        "blob" => (1.42, 0.56),
        "manta" => (2.25, 0.65),
        _ => (2.2, 0.67),
    };
    let animation = creature_animation_setup(model, asset_server, graphs, library);
    let e = commands
        .spawn((
            WorldAssetRoot(asset_server.load(GltfAssetLabel::Scene(0).from_asset(model))),
            Transform::from_translation(Vec3::new(h.x, gy as f32 + 1.0 + y_off, h.z))
                .with_rotation(Quat::from_rotation_y(h.dir.cos().atan2(h.dir.sin())))
                .with_scale(Vec3::splat(0.001)), // 淡入起点
            Visibility::default(),
            Creature {
                hp: h.hp.max(1.0),
                radius,
                height,
                shoot_t: 0.0,
                ai_t: h.timer,
                dir: Vec3::new(h.dir.cos(), 0.0, h.dir.sin()),
                vel: Vec3::ZERO,
                grounded: false,
                home: Vec3::new(h.home_x, gy as f32 + 1.0, h.home_z),
                startled: 0.0,
                surface: None,
                kind,
                scale,
                foot: y_off,
                nid: Some(nid),
                speed: species_speed(kind) * h.speed,
                walking: false, // JS 出生先休息（timer = 1~4s）再开始散步
                anim_t: h.anim_t,
                spawn_t: 0.0,
                fading: false,
                fade_t: 0.0,
                hit_t: 0.0,
                aggro_t: 0.0,
                attack_cd: 0.0,
                windup: 0.,
            },
            crate::InGame,
            animation,
        ))
        .observe(creature_animation_ready)
        .id();
    if let Some(hh) = spawner.herds.get_mut(&nid) {
        hh.entity = Some(e);
    }
    debug!(
        "CREATURE materialize herd {nid} kind={kind} at ({:.1},{:.1})",
        h.x, h.z
    );
    true
}

/// Minecraft 风格兽群维护：注册候选细胞 → 周期补足密度 → 卸载休眠/重载。
#[allow(clippy::too_many_arguments)]
pub fn creature_spawn_system(
    time: Res<Time>,
    mut spawner: ResMut<CreatureSpawner>,
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    mut graphs: ResMut<Assets<AnimationGraph>>,
    mut animation_library: ResMut<CreatureAnimationLibrary>,
    mut creatures: Query<(Entity, &mut Creature, &Transform)>,
    world: Res<World>,
    player: Query<&Player>,
    rules: Option<Res<crate::horizon_gameplay::StarforgeGameRules>>,
) {
    let Some(candidates) = world.biome().herd_candidates else {
        // Terrain transitions may overlap the previous world's deferred despawns.
        // A sterile world must never retain a live herd or award kill loot.
        for (e, c, _) in &creatures {
            if c.kind != "sentinel" {
                commands.entity(e).try_despawn();
            }
        }
        return;
    };
    if !rules
        .as_deref()
        .map(|r| r.bool_rule("spawn_mobs"))
        .unwrap_or(true)
    {
        return;
    }
    let dt = time.delta_secs();
    let Ok(p) = player.single() else { return };
    // Streaming and spawning are independent of simulation frame rate. A
    // short maintenance step still lets a player cancel a 0.8s fade-out.
    spawner.timer -= dt;
    spawner.maintenance_t -= dt;
    if spawner.maintenance_t > 0.0 {
        return;
    }
    spawner.maintenance_t = 0.16;
    let active = creatures.iter().count();
    let mut spawned_this_tick = None;
    if spawner.timer <= 0.0 {
        spawner.timer = SPAWN_INTERVAL;
        let pcx = (p.pos.x / f64::from(CRE_CELL)).floor() as i32;
        let pcz = (p.pos.z / f64::from(CRE_CELL)).floor() as i32;
        for dx in -BUCKET_R..=BUCKET_R {
            for dz in -BUCKET_R..=BUCKET_R {
                let (cx, cz) = (pcx + dx, pcz + dz);
                // Never cache an empty cell simply because the terrain is
                // still being streamed. Retry when its centre has loaded.
                let chunk =
                    |i: i32| (i * CRE_CELL as i32 + CRE_CELL as i32 / 2).div_euclid(data::CHUNK);
                if world.get_chunk(chunk(cx), chunk(cz)).is_some() {
                    register_cell(&mut spawner, &world, cx, cz, candidates);
                }
            }
        }
        if active < TARGET_DENSITY.min(CRE_CAP) {
            let mut best: Option<(f32, u64)> = None;
            for (nid, h) in &spawner.herds {
                if h.entity.is_some() {
                    continue;
                }
                let d = Vec2::new(h.x, h.z).distance_squared(p.pos.as_vec3().xz());
                if (SPAWN_MIN * SPAWN_MIN..=SPAWN_MAX * SPAWN_MAX).contains(&d)
                    && best.is_none_or(|b| (d, *nid) < b)
                {
                    best = Some((d, *nid));
                }
            }
            if let Some((_, nid)) = best
                && materialize_herd(
                    &mut spawner,
                    nid,
                    &mut commands,
                    &asset_server,
                    &mut graphs,
                    &mut animation_library,
                    &world,
                )
            {
                spawned_this_tick = Some(nid);
            }
        }
    }

    // 卸载休眠（>128m：回写位置/血量并淡出；实体淡出完成后由 despawn 系统清空 entity）/ 重载（<96m）
    let mut budget = CRE_CAP
        .saturating_sub(active + usize::from(spawned_this_tick.is_some()))
        .min(4);
    let mut to_reload = Vec::new();
    for (nid, h) in &mut spawner.herds {
        if spawned_this_tick == Some(*nid) {
            continue;
        }
        let d = Vec2::new(h.x, h.z).distance_squared(p.pos.as_vec3().xz());
        if let Some(e) = h.entity {
            match creatures.get_mut(e) {
                Ok((_, mut c, tf)) => {
                    let d = tf.translation.xz().distance_squared(p.pos.as_vec3().xz());
                    if d < RELOAD_D * RELOAD_D && c.fading {
                        // 高速穿越时玩家可能在淡出完成前折返；取消卸载，
                        // 否则生物会在眼前消失且要等下一轮生成才能回来。
                        c.fading = false;
                        c.fade_t = 0.0;
                    } else if d > UNLOAD_D * UNLOAD_D && !c.fading {
                        h.x = tf.translation.x;
                        h.z = tf.translation.z;
                        h.hp = c.hp;
                        c.fading = true; // 淡出 0.8s 后卸载（数据已回写）
                        c.fade_t = 0.0;
                    }
                }
                Err(_) => {
                    // 场景切换/区块快速流式时实体可能已被命令队列删除。
                    // 清掉僵尸 Entity 句柄，否则该兽群会永久被认为“已物化”，
                    // 这正是生物偶发消失后不再刷新的根因。
                    h.entity = None;
                    if budget > 0 && d < RELOAD_D * RELOAD_D {
                        to_reload.push((d, *nid));
                    }
                }
            }
        } else if budget > 0 && d < RELOAD_D * RELOAD_D {
            to_reload.push((d, *nid));
        }
    }
    // Stable nearest-first order prevents a large warm save from creating
    // dozens of skinned scenes in one frame or exceeding the population cap.
    to_reload.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    for (_, nid) in to_reload {
        if materialize_herd(
            &mut spawner,
            nid,
            &mut commands,
            &asset_server,
            &mut graphs,
            &mut animation_library,
            &world,
        ) {
            budget -= 1;
            if budget == 0 {
                break;
            }
        }
    }
}

/// Creature AI: 游荡 / 跳跃 / 淡入淡出 / 行走动画（Minecraft 风格：不因距离消失，由兽群系统卸载休眠）。
pub fn creature_system(
    time: Res<Time>,
    mode: Res<crate::space::FlightMode>,
    mut q: Query<(&mut Creature, &mut Transform)>,
    mut fx: crate::particles::ParticleSystem,
    world: Res<World>,
    mut player: Query<&mut Player>,
) {
    let dt = time.delta_secs();
    let Ok(mut p) = player.single_mut() else {
        return;
    };
    let player_pos = p.pos.as_vec3();
    for (mut c, mut tf) in &mut q {
        if c.hp <= 0.0 || world.biome().haz.is_some() || c.speed == 0. {
            continue;
        }
        // 守卫由 sentinel_system 单独驱动
        if c.kind == "sentinel" {
            continue;
        }
        // 淡入 / 淡出计时
        c.spawn_t = (c.spawn_t + dt).min(FADE_IN_T + 1.0);
        if c.fading {
            c.fade_t += dt;
            if c.fade_t >= FADE_OUT_T {
                c.hp = -1.0; // 由 despawn 系统收尾（不视为击杀）
                continue;
            }
        }
        c.hit_t = (c.hit_t - dt).max(0.0);
        c.aggro_t = (c.aggro_t - dt).max(0.0);
        c.attack_cd = (c.attack_cd - dt).max(0.0);
        // 散步/休息状态机（JS tickOne 同口径）：walk 2~7s → idle 1.5~4.5s 循环，
        // 每次开始散步只做小角度转向（±0.75 rad），不再每 1~4s 乱转
        c.ai_t -= dt;
        if c.ai_t <= 0.0 && c.windup <= 0. && c.startled <= 0. {
            let mut rng = Rng::new(
                (c.home.x.floor() as i32 as u32).wrapping_mul(31)
                    ^ (c.home.z.floor() as i32 as u32).wrapping_mul(79)
                    ^ time.elapsed_secs() as u32,
            );
            if c.walking {
                c.walking = false;
                c.ai_t = 1.5 + rng.next() * 3.0; // 休息
                c.vel.x = 0.;
                c.vel.z = 0.;
            } else {
                c.walking = true;
                c.ai_t = 2.0 + rng.next() * 5.0; // 散步
                let turn = (rng.next() - 0.5) * 1.5;
                let yaw = c.dir.x.atan2(c.dir.z) + turn;
                c.dir = Vec3::new(yaw.sin(), 0.0, yaw.cos());
                c.vel.x = c.dir.x * c.speed;
                c.vel.z = c.dir.z * c.speed;
                // strider 跳跃：低概率、初速 4.6（约 0.5 格，避免过高）
                if c.kind == "strider" && c.grounded && rng.next() < 0.05 {
                    c.vel.y = 4.6;
                }
            }
        }
        let mut pos = tf.translation;
        let current_ground = c.support(&world, pos);
        let mut ground = current_ground;
        if c.walking {
            // Horizontal movement is accepted only when the destination is a
            // loaded, dry, non-tree surface and the step is small enough.  The
            // old code sampled `top_at` after moving, so a tree canopy or a
            // water column became an instant elevator.
            // Brake during a sharp turn. This also avoids backwards sliding
            // as the head and body turn away from a blocked column.
            let horizontal = c.vel.xz();
            let alignment = (tf.rotation * Vec3::Z)
                .xz()
                .dot(horizontal.normalize_or_zero());
            let step = dt * alignment.clamp(0.12, 1.);
            let candidate = pos + Vec3::new(c.vel.x * step, 0.0, c.vel.z * step);
            let next_ground = c.support(&world, candidate);
            let step_ok = match (current_ground, next_ground) {
                (Some(from), Some(to)) => (to - from).abs() <= 1,
                _ => false,
            };
            if step_ok {
                pos.x = candidate.x;
                pos.z = candidate.z;
                ground = next_ground;
            } else {
                // Turn away from an impassable column without changing the
                // creature's vertical state.  A short cooldown avoids
                // repeatedly pushing into the same tree/water edge.
                c.dir = -c.dir;
                c.vel.x = c.dir.x * c.speed;
                c.vel.z = c.dir.z * c.speed;
                c.ai_t = c.ai_t.min(0.35);
            }
        }
        let player_delta = player_pos - pos;
        let player_dist = player_delta.xz().length();
        if p.creative() || p.dead || *mode != crate::space::FlightMode::Planet {
            c.aggro_t = 0.;
            c.windup = 0.;
        } else if !c.fading
            && player_delta.y.abs() < 3.
            && player_dist < 16.
            && let Some(action) = tactic(c.kind, c.aggro_t > 0., player_dist, p.creative())
        {
            use crate::particles::{EmitOptions, ParticleStyle};
            use Strike::*;
            let reach = match action {
                Shards => 6.5,
                Discharge => 3.9,
                Ram => 2.1,
                _ => 1.7,
            };
            let aim = player_delta + Vec3::Y * (0.9 - c.height * 0.4);
            let muzzle = pos + Vec3::Y * c.height * 0.4;
            let clear = world
                .raycast(muzzle, aim.normalize_or_zero(), aim.length())
                .is_none();
            if clear {
                if c.aggro_t <= 0. {
                    c.aggro_t = 3.;
                }
                let dir = Vec3::new(player_delta.x, 0., player_delta.z).normalize_or_zero();
                if c.windup <= 0. {
                    c.dir = dir;
                }
                // A visible commitment leaves a real sidestep window.
                let chase = c.windup <= 0. && player_dist > reach * 0.78;
                c.walking = chase;
                let velocity = if chase {
                    c.speed * if action == Ram { 3.2 } else { 1.85 }
                } else {
                    0.
                };
                c.vel.x = dir.x * velocity;
                c.vel.z = dir.z * velocity;
                if action == Pounce
                    && c.grounded
                    && c.attack_cd <= 0.
                    && (1.8..3.4).contains(&player_dist)
                {
                    c.vel.y = 4.9;
                    c.grounded = false;
                }
                if c.attack_cd <= 0. && can_melee_player(*mode, player_delta, reach) {
                    c.attack_cd = if action == Bite { 1.35 } else { 2.55 };
                    c.windup = action.windup();
                    c.walking = false;
                    c.vel.x = 0.;
                    c.vel.z = 0.;
                    let flash = match action {
                        Shards => ParticleStyle::Frost,
                        Ram | Bite => ParticleStyle::Dust,
                        Pounce => ParticleStyle::Ember,
                        Discharge => ParticleStyle::Electric,
                    };
                    fx.emit(
                        flash,
                        muzzle,
                        EmitOptions::default().count(5).dir(dir).speed(0.7, 2.3),
                    );
                    if action == Shards {
                        for i in 1..=4 {
                            fx.emit(
                                flash,
                                muzzle + aim * (i as f32 / 5.),
                                EmitOptions::default().count(1).dir(dir).speed(0.1, 0.25),
                            );
                        }
                    }
                } else if c.windup > 0. {
                    c.windup = (c.windup - dt).max(0.);
                    if c.windup == 0.
                        && can_melee_player(*mode, player_delta, reach)
                        && action.connects(c.dir, player_delta)
                    {
                        match action {
                            Ram => {
                                p.damage(2.);
                                if !p.dead {
                                    p.vel += dir * 7. + Vec3::Y * 4.;
                                }
                            }
                            Pounce => {
                                p.damage(2.5);
                            }
                            Discharge => {
                                p.stats.shield = (p.stats.shield - 2.).max(0.);
                                p.damage(1.);
                            }
                            Bite => {
                                p.damage(if c.kind == "beetle" { 2. } else { 1. });
                            }
                            Shards => {
                                p.damage(1.5);
                            }
                        }
                        if matches!(action, Shards | Discharge) {
                            for i in 0..8 {
                                fx.emit(
                                    if action == Shards {
                                        ParticleStyle::Frost
                                    } else {
                                        ParticleStyle::Electric
                                    },
                                    muzzle + aim * (i as f32 / 8.),
                                    EmitOptions::default().count(2).dir(dir).speed(1., 3.),
                                );
                            }
                        }
                    }
                }
            } else {
                c.windup = 0.;
            }
        } else {
            c.windup = 0.;
        }
        // home 领地（JS 野生生物 26 格外折返）
        if c.windup <= 0. && (pos - c.home).xz().length_squared() > 26.0 * 26.0 {
            let home = c.home - pos;
            c.dir = Vec3::new(home.x, 0., home.z).normalize_or_zero();
            c.vel.x = c.dir.x * c.speed * 0.8;
            c.vel.z = c.dir.z * c.speed * 0.8;
        }
        if !c.grounded {
            c.vel.y -= 22.0 * dt;
        }
        pos += Vec3::Y * c.vel.y * dt;
        // 所有物种以地表为原点，悬浮、跳动交给骨骼动画。
        let Some(ground) = ground else {
            // The streaming ring is still catching up.  Do not snap to an
            // unloaded column (which would otherwise look like a terrain
            // teleport); hold position until the real chunk is available.
            c.vel.y = 0.0;
            continue;
        };
        let floor_y = ground as f32 + 1.0 + c.foot;
        if pos.y <= floor_y + 0.01 {
            pos.y = floor_y + 0.01;
            c.vel.y = 0.0;
            c.grounded = true;
        } else {
            c.grounded = false;
        }
        // Separate along the actual contact normal, never through cover.
        if player_dist < 1. && player_delta.y.abs() < 2. {
            let normal = Vec3::new(player_delta.x, 0., player_delta.z).normalize_or_zero();
            let next = pos - normal * (1. - player_dist).min(dt * 2.);
            if c.support(&world, next) == Some(ground) {
                pos = next;
            }
        }
        let travelled = pos.xz().distance(tf.translation.xz());
        tf.translation = pos;
        let heading = if c.walking {
            c.anim_t += travelled;
            c.vel
        } else {
            c.dir
        };
        tf.rotation = face_toward(tf.rotation, heading, dt);
        // Body compression and recoil are animated locally, not on the collider.
        let fade_in = ease_in_out((c.spawn_t / FADE_IN_T).min(1.0));
        let fade_out = if c.fading {
            (1.0 - ease_in_out((c.fade_t / FADE_OUT_T).min(1.0))).max(0.001)
        } else {
            1.0
        };
        tf.scale = Vec3::splat((c.scale * fade_in * fade_out).max(0.001));
    }
}

/// Despawn dead creatures（击杀 → 掉落 + 兽群标记不复活；淡出完成 → 仅卸载休眠）。
pub fn creature_despawn_system(
    creatures: Query<(Entity, &Creature, &Transform)>,
    mut spawner: ResMut<CreatureSpawner>,
    mut commands: Commands,
    world: Res<World>,
    icons: Res<crate::ui::IconMaterials>,
    sfx: Res<crate::audio::Sfx>,
    mut flags: MessageWriter<crate::quests::FlagEvent>,
    mut stats: ResMut<crate::achievements::PlayerStats>,
) {
    for (e, c, tf) in &creatures {
        if c.hp > 0.0 {
            continue;
        }
        // 淡出完成（卸载休眠）：兽群保留，可重载；无掉落
        if c.fading {
            if let Some(nid) = c.nid {
                if let Some(h) = spawner.herds.get_mut(&nid) {
                    h.entity = None;
                }
                debug!("CREATURE fade-done herd {nid} dormant");
            }
            commands.entity(e).despawn();
            continue;
        }
        let mut rng = crate::rng::Rng::new(
            (tf.translation.x as u32).wrapping_mul(31)
                ^ (tf.translation.z as u32).wrapping_mul(57)
                ^ e.to_bits() as u32,
        );
        if c.kind == "sentinel" {
            flags.write(crate::quests::FlagEvent {
                flag: "sentinelDefeated".into(),
            });
            // 遗迹守卫（JS）：电路板×1 + 装甲板×1(50%)
            spawn_drop(
                &mut commands,
                &world,
                &icons,
                tf.translation + Vec3::Y * 0.4,
                Vec3::new(0.0, 2.2, 0.0),
                "circuit".into(),
                1,
                0.4,
            );
            if rng.next() < 0.5 {
                spawn_drop(
                    &mut commands,
                    &world,
                    &icons,
                    tf.translation + Vec3::Y * 0.8,
                    Vec3::new(0.0, 2.2, 0.0),
                    "plate".into(),
                    1,
                    0.4,
                );
            }
            crate::audio::play_spatial(
                &mut commands,
                sfx.break_block.clone(),
                tf.translation,
                0.7,
                None,
            );
        } else {
            let n = 1 + (rng.next() * 2.0) as i32;
            let harvest = match c.kind {
                "ibis" | "hopper" => "poultry",
                "skiff" | "manta" | "crab" | "halite" => "reef_flesh",
                "blob" | "beetle" => "gel",
                _ => "venison",
            };
            spawn_drop(
                &mut commands,
                &world,
                &icons,
                tf.translation + Vec3::Y * 0.4,
                Vec3::new(0.0, 2.2, 0.0),
                harvest.into(),
                n,
                0.4,
            );
            let biome_loot = match c.kind {
                "aurora" | "ram" => Some(("horn_fiber", n)),
                "embercat" => Some(("enzyme", 1)),
                "ibis" => Some(("plume", n)),
                "skiff" => Some(("volt_sac", 1)),
                "halite" => Some(("salt_gland", 1)),
                "hopper" => Some(("spores", 1 + (rng.next() * 2.0) as i32)),
                "crab" => Some(("chitin", 1 + (rng.next() * 2.0) as i32)),
                "beetle" => Some(("chitin", 2 + (rng.next() * 2.0) as i32)),
                "manta" => Some(("cryocrystal", 1)),
                "blob" => Some(("enzyme", 1)),
                "strider" if rng.next() < 0.45 => Some(("resin", 1)),
                _ => None,
            };
            if let Some((item, amount)) = biome_loot {
                spawn_drop(
                    &mut commands,
                    &world,
                    &icons,
                    tf.translation + Vec3::new(0.25, 0.8, 0.0),
                    Vec3::new(0.5, 2.4, 0.0),
                    item.into(),
                    amount,
                    0.4,
                );
            }
            crate::audio::play_spatial(
                &mut commands,
                sfx.creature_die.clone(),
                tf.translation,
                0.5,
                None,
            );
            // 击杀：细胞掩码记录永久消失（读档不重生）+ 从兽群表移除（补员/重载绝不复活）
            if let Some(nid) = c.nid {
                debug!("CREATURE kill herd {nid} (permanent, mask set)");
                if let Some(h) = spawner.herds.get(&nid) {
                    let (cx, cz, cand) = (h.cx, h.cz, h.cand);
                    if let Some(st) = spawner.cells.get_mut(&(cx, cz)) {
                        st.mask |= 1 << cand;
                    }
                }
                spawner.herds.remove(&nid);
            }
            stats.add(crate::achievements::Metric::CreaturesKilled, 1.0);
        }
        // Sentinels count separately (the sentinel branch above is the first
        // `if`, so detect the kind for the stat).
        if c.kind == "sentinel" {
            stats.add(crate::achievements::Metric::SentinelsKilled, 1.0);
        }
        commands.entity(e).despawn();
    }
}

const SENTINEL_SPEED: f32 = 4.7;

fn guards_ruin(c: &Creature, x: i32, z: i32) -> bool {
    // Ruins are keyed by horizontal location. Comparing a moving guard's 3D
    // position to y=0 used to spawn another every two seconds on high terrain.
    c.kind == "sentinel"
        && c.hp > 0.0
        && c.home.xz().distance_squared(Vec2::new(x as f32, z as f32)) < 30.0 * 30.0
}

/// 遗迹守卫生成计时。
#[derive(Resource, Default)]
pub struct SentinelSpawner {
    pub timer: f32,
}

/// 遗迹守卫（JS sentinel）：遗迹附近生成；16 格内追击玩家、接触伤害 2（1.15s CD）；
/// 远离 40 格后消失。生成在 world.g.structures 的 Ruin 处。
#[allow(clippy::too_many_arguments)]
pub fn sentinel_system(
    time: Res<Time>,
    mode: Res<crate::space::FlightMode>,
    mut spawner: ResMut<SentinelSpawner>,
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    mut graphs: ResMut<Assets<AnimationGraph>>,
    mut animation_library: ResMut<CreatureAnimationLibrary>,
    world: Res<World>,
    mut player: Query<&mut Player>,
    mut creatures: Query<(Entity, &mut Creature, &mut Transform)>,
    mut fx: crate::particles::ParticleSystem,
) {
    let dt = time.delta_secs();
    let ppos = player
        .single()
        .map(|p| p.pos.as_vec3())
        .unwrap_or(Vec3::ZERO);
    // 生成
    spawner.timer -= dt;
    if spawner.timer <= 0.0 {
        spawner.timer = 2.0;
        let mut nearest: Option<([i32; 3], f32)> = None;
        let (px, pz) = (ppos.x as i32, ppos.z as i32);
        for s in world
            .g
            .structures_in_rect(px - 48, pz - 48, px + 48, pz + 48)
        {
            if let crate::world::Structure::Ruin { x, z, .. } = s {
                let dx = ppos.x - x as f32;
                let dz = ppos.z - z as f32;
                let d = (dx * dx + dz * dz).sqrt();
                if d < 40.0 && nearest.map(|(_, bd)| d < bd).unwrap_or(true) {
                    nearest = Some(([x, 0, z], d));
                }
            }
        }
        if let Some((cell, _)) = nearest {
            let has = creatures
                .iter()
                .any(|(_, c, _)| guards_ruin(c, cell[0], cell[2]));
            if !has {
                let x = cell[0];
                let z = cell[2];
                let Some(top) = world.creature_ground_at(x, z) else {
                    return;
                };
                let (model, scale, foot) = creature_model("sentinel");
                let animation = creature_animation_setup(
                    model,
                    &asset_server,
                    &mut graphs,
                    &mut animation_library,
                );
                commands
                    .spawn((
                        WorldAssetRoot(
                            asset_server.load(GltfAssetLabel::Scene(0).from_asset(model)),
                        ),
                        Transform::from_translation(Vec3::new(
                            x as f32 + 0.5,
                            top as f32 + 1.0 + foot,
                            z as f32 + 0.5,
                        ))
                        .with_scale(Vec3::splat(scale)),
                        Creature {
                            hp: 10.0,
                            radius: 0.72,
                            height: 1.9,
                            shoot_t: 0.0,
                            ai_t: 0.0,
                            dir: Vec3::X,
                            vel: Vec3::ZERO,
                            grounded: true,
                            home: Vec3::new(x as f32 + 0.5, top as f32 + 1.0, z as f32 + 0.5),
                            startled: 0.0,
                            surface: None,
                            kind: "sentinel",
                            scale,
                            foot,
                            nid: None,
                            speed: SENTINEL_SPEED,
                            walking: false,
                            anim_t: 0.0,
                            spawn_t: 1.0,
                            fading: false,
                            fade_t: 0.0,
                            hit_t: 0.0,
                            aggro_t: 0.0,
                            attack_cd: 0.0,
                            windup: 0.,
                        },
                        crate::InGame,
                        animation,
                    ))
                    .observe(creature_animation_ready);
            }
        }
    }
    // 守卫 AI：追击 + 接触伤害 + 远离消失
    for (entity, mut c, mut tf) in &mut creatures {
        if c.kind != "sentinel" || c.hp <= 0.0 {
            continue;
        }
        c.walking = false;
        c.vel = Vec3::ZERO;
        c.hit_t = (c.hit_t - dt).max(0.);
        c.attack_cd = (c.attack_cd - dt).max(0.);
        let dist = tf.translation.distance(ppos);
        if dist < 16.0
            && player.single().is_ok_and(|p| !p.creative() && !p.dead)
            && *mode == crate::space::FlightMode::Planet
        {
            let delta = ppos - tf.translation;
            if c.windup <= 0. {
                c.dir = Vec3::new(delta.x, 0., delta.z).normalize_or_zero();
            }
            let dir = c.dir;
            let next = tf.translation + dir * c.speed * dt;
            let from_ground = c.support(&world, tf.translation);
            let to_ground = c.support(&world, next);
            if let (Some(from), Some(to)) = (from_ground, to_ground)
                && (to - from).abs() <= 1
                && c.windup <= 0.
                && delta.xz().length_squared() > 1.0
            {
                c.walking = true;
                c.vel = dir * c.speed;
                tf.translation.x = next.x;
                tf.translation.z = next.z;
                tf.translation.y = to as f32 + 1.0;
            }
            tf.rotation = face_toward(tf.rotation, dir, dt);
            let delta = ppos - tf.translation;
            let clear = can_melee_player(*mode, delta, 1.9)
                && world
                    .raycast(
                        tf.translation + Vec3::Y * 0.9,
                        delta.normalize_or_zero(),
                        delta.length(),
                    )
                    .is_none();
            if c.windup > 0. {
                c.windup = (c.windup - dt).max(0.);
                if c.windup == 0.
                    && clear
                    && Strike::Bite.connects(dir, delta)
                    && let Ok(mut pp) = player.single_mut()
                {
                    pp.damage(2.);
                }
            } else if clear && c.attack_cd <= 0. {
                c.attack_cd = 1.15;
                c.windup = 0.34;
                fx.emit(
                    crate::particles::ParticleStyle::Spark,
                    tf.translation + Vec3::Y * 1.14 + dir * 0.45,
                    crate::particles::EmitOptions::default()
                        .count(5)
                        .dir(dir)
                        .speed(0.7, 2.5),
                );
            }
        } else if dist > 40.0 {
            // Unloading a guard must not grant combat loot or quest credit.
            commands.entity(entity).despawn();
        } else {
            c.windup = 0.;
        }
    }
}

// ---------- Dropped items ----------

fn can_melee_player(mode: crate::space::FlightMode, delta: Vec3, reach: f32) -> bool {
    mode == crate::space::FlightMode::Planet
        && delta.xz().length_squared() < reach * reach
        && delta.y.abs() < 2.5
}

#[derive(Component)]
pub struct DropItem {
    pub item: String,
    pub n: i32,
    pub age: f32,
    pub vel: Vec3,
    pub pick_delay: f32,
    pub base_y: f32,
    pub resting: bool,
    pub no_space_t: f32,
}

pub const DROP_CAP: usize = 90;

/// Spawn a dropped item.
pub fn spawn_drop(
    commands: &mut Commands,
    world: &World,
    icon_materials: &IconMaterials,
    pos: Vec3,
    vel: Vec3,
    item: String,
    n: i32,
    pick_delay: f32,
) {
    if n <= 0 {
        return;
    }
    let mat = icon_materials
        .map
        .get(&item)
        .cloned()
        .unwrap_or_else(|| icon_materials.fallback.clone());
    let ground = world.top_at(pos.x.floor() as i32, pos.z.floor() as i32);
    commands.spawn((
        Mesh3d(icon_materials.quad.clone()),
        MeshMaterial3d(mat),
        Transform::from_translation(pos),
        Visibility::default(),
        DropItem {
            item,
            n,
            age: 0.0,
            vel,
            pick_delay,
            base_y: ground as f32 + 1.0 + 0.3,
            resting: false,
            no_space_t: 0.0,
        },
        crate::InGame,
    ));
}

/// Drop physics: gravity, landing, magnet pickup, despawn, merge & cap.
pub fn drops_system(
    time: Res<Time>,
    mut commands: Commands,
    mut drops: Query<(Entity, &mut DropItem, &mut Transform)>,
    mut player: Query<&mut Player>,
    world: Res<World>,
    sfx: Res<crate::audio::Sfx>,
    mut stats: ResMut<crate::achievements::PlayerStats>,
) {
    let dt = time.delta_secs();
    let Ok(mut p) = player.single_mut() else {
        return;
    };
    let player_chest = p.pos.as_vec3() - Vec3::Y * 1.0;
    let mut pickup_sound = false;
    let all: Vec<Entity> = drops.iter().map(|(e, _, _)| e).collect();
    let mut snap: Vec<(Entity, DropItem, Vec3)> = Vec::new();
    for e in &all {
        if let Ok((_, d, tf)) = drops.get(*e) {
            snap.push((
                *e,
                DropItem {
                    item: d.item.clone(),
                    n: d.n,
                    age: d.age,
                    vel: d.vel,
                    pick_delay: d.pick_delay,
                    base_y: d.base_y,
                    resting: d.resting,
                    no_space_t: d.no_space_t,
                },
                tf.translation,
            ));
        }
    }
    // 同类合并（JS: dist²<1.2 合并，n 相加、age 重置）
    let mut merged_mask = vec![false; snap.len()];
    let mut merged_count = 0usize;
    let mut removed = std::collections::HashSet::new();
    for i in 0..snap.len() {
        if merged_mask[i] {
            continue;
        }
        for j in (i + 1)..snap.len() {
            if merged_mask[j] {
                continue;
            }
            let (_, di, pi) = &snap[i];
            let (_, dj, pj) = &snap[j];
            if di.item == dj.item && di.age >= di.pick_delay && dj.age >= dj.pick_delay {
                let d2 = (pi.x - pj.x).powi(2) + (pi.y - pj.y).powi(2) + (pi.z - pj.z).powi(2);
                if d2 < 1.44
                    && let Some(total) = di.n.checked_add(dj.n)
                {
                    snap[i].1.n = total;
                    snap[i].1.age = 0.0;
                    commands.entity(snap[j].0).despawn();
                    removed.insert(snap[j].0);
                    merged_mask[j] = true;
                    merged_count += 1;
                }
            }
        }
    }
    // 掉落上限（JS DROP_CAP 90：超限最旧入包）
    let surviving_count = snap.len().saturating_sub(merged_count);
    if surviving_count > DROP_CAP {
        // Entries already merged into an earlier drop are pending despawn.
        // Counting/collecting one of those entries again can duplicate its
        // items because the surviving entry already includes its quantity.
        let mut order: Vec<usize> = (0..snap.len()).filter(|idx| !merged_mask[*idx]).collect();
        order.sort_by(|a, b| {
            snap[*b]
                .1
                .age
                .partial_cmp(&snap[*a].1.age)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        for &idx in order.iter().take(surviving_count - DROP_CAP) {
            let (e, d, _) = &mut snap[idx];
            let added = p.inv.add_item(&d.item, d.n);
            d.n -= added;
            if d.n <= 0 {
                commands.entity(*e).despawn();
                removed.insert(*e);
            }
        }
    }
    // 合并结果写回实体（幸存者数量/年龄）
    for (e, d, _) in &snap {
        if removed.contains(e) {
            continue;
        }
        if let Ok((_, mut dd, _)) = drops.get_mut(*e) {
            dd.n = d.n;
            dd.age = d.age;
        }
    }
    for (e, mut d, mut tf) in &mut drops {
        // Despawns are deferred until this system returns. Never magnet-
        // collect an entity already merged or collected by the cap pass.
        if removed.contains(&e) {
            continue;
        }
        d.age += dt;
        if d.age > 240.0 {
            commands.entity(e).despawn();
            continue;
        }
        if d.vel.length_squared() > 0.0001 {
            d.vel.y -= 16.0 * dt;
            let mut np = tf.translation + d.vel * dt;
            // land
            let below = data::block_by_id(world.get(
                np.x.floor() as i32,
                (np.y - 0.28).floor() as i32,
                np.z.floor() as i32,
            ));
            if below.solid {
                let fy = (np.y - 0.28).floor();
                d.base_y = fy + 1.0 + 0.3;
                np.y = d.base_y;
                d.vel = Vec3::ZERO;
                d.resting = true;
            }
            if np.y < -8.0 {
                let top = world.top_at(np.x.floor() as i32, np.z.floor() as i32);
                np.y = top as f32 + 0.4;
                d.vel = Vec3::ZERO;
                d.resting = true;
                d.base_y = np.y;
            }
            tf.translation = np;
        }
        if d.resting {
            // re-fall if support removed
            let below = world.get(
                tf.translation.x.floor() as i32,
                (d.base_y - 0.4).floor() as i32,
                tf.translation.z.floor() as i32,
            );
            if !data::block_by_id(below).solid {
                d.vel.y = -0.5;
                d.resting = false;
            } else {
                let bob = d.base_y + (d.age * 2.2).sin() * 0.06 + 0.06;
                tf.translation.y = bob;
            }
        }
        // spin + billboard toward player
        tf.rotate_y(dt * 1.6);
        // pickup
        if d.age > d.pick_delay && d.no_space_t <= 0.0 {
            let dist = tf.translation.distance(player_chest);
            if dist < 6.5 {
                let room = p.inv.room_for(&d.item);
                if room <= 0 {
                    d.no_space_t = 1.5;
                } else if dist > 1.05 {
                    let dir = (player_chest - tf.translation).normalize();
                    let spd = (8.0 + (6.5 - dist) * 4.0).min(26.0);
                    tf.translation += dir * spd * dt;
                    d.resting = false;
                } else {
                    let take = d.n.min(room);
                    let added = p.inv.add_item(&d.item, take);
                    d.n -= added;
                    stats.add(crate::achievements::Metric::ItemsPicked, added as f64);
                    if d.n <= 0 {
                        commands.entity(e).despawn();
                        pickup_sound = true;
                        continue;
                    }
                }
            }
        } else if d.no_space_t > 0.0 {
            d.no_space_t -= dt;
        }
    }
    if pickup_sound {
        crate::audio::play(&mut commands, sfx.pickup.clone(), 0.5, None);
    }
    let _ = &mut p;
}

/// Empty helper for callers that need a Slot (keeps API symmetry).
pub fn slot(item: &str, n: i32) -> Slot {
    Slot {
        item: item.to_string(),
        n,
        stack_id: None,
    }
}

// ---------- Plugin ----------

/// Creatures plugin: herd spawner/AI, drops, sentinel spawner and animation cache.
pub struct CreaturesPlugin;

impl Plugin for CreaturesPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<CreatureAnimationLibrary>()
            .init_resource::<SentinelSpawner>()
            .add_systems(
                Update,
                (
                    creature_spawn_system.run_if(creature_mode),
                    creature_system.run_if(creature_mode),
                    sentinel_system.run_if(creature_mode),
                    creature_animation_system.run_if(creature_mode),
                )
                    .chain()
                    .in_set(GameSet::GroundCreatures)
                    .run_if(in_state(GameState::Playing)),
            )
            .add_systems(
                Update,
                (
                    creature_despawn_system.run_if(creature_mode),
                    drops_system.run_if(creature_mode),
                )
                    .chain()
                    .in_set(GameSet::LateCreatures)
                    .run_if(in_state(GameState::Playing)),
            );
    }
}

/// Posed lineup for the opt-in visual regression scene, using gameplay clips.
pub(crate) fn showcase(
    commands: &mut Commands,
    assets: &AssetServer,
    graphs: &mut Assets<AnimationGraph>,
    library: &mut CreatureAnimationLibrary,
    kind: &'static str,
    pos: Vec3,
) {
    let (model, _, _) = creature_model(kind);
    let mut animal = Creature::new(pos);
    animal.ai_t = 120.;
    animal.speed = 0.;
    animal.kind = kind;
    animal.dir = Vec3::new(0.36, 0., 0.93);
    commands
        .spawn((
            WorldAssetRoot(assets.load(GltfAssetLabel::Scene(0).from_asset(model))),
            Transform::from_translation(pos).with_rotation(Quat::from_rotation_y(0.36)),
            Visibility::default(),
            animal,
            crate::InGame,
            creature_animation_setup(model, assets, graphs, library),
        ))
        .observe(creature_animation_ready);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skiff_crosses_water_without_enabling_land_animals_or_lava() {
        for biome in ["ocean", "volcanic"] {
            let mut world = World::new(11, biome, 3);
            world.set(0, 90, 0, data::ids::WATER);
            assert_eq!(
                faunal_surface(&world, 0, 0, true),
                (biome == "ocean").then_some(90)
            );
            assert_eq!(faunal_surface(&world, 0, 0, false), None);
        }
    }
    #[test]
    fn habitat_and_creative_rules() {
        for b in data::BIOMES {
            let world = World::new(11, b.key, 3);
            assert_eq!(b.herd_candidates.is_some(), b.haz.is_none(), "{}", b.key);
            for seed in 0..12 {
                assert_eq!(
                    fauna_at(&world, 144., 120., seed * 64).is_none(),
                    b.haz.is_some()
                );
            }
        }
        for kind in [
            "embercat", "ram", "skiff", "halite", "crab", "beetle", "hopper",
        ] {
            assert!(tactic(kind, true, 1., true).is_none());
            assert!(tactic(kind, true, 1., false).is_some());
        }
    }
    #[test]
    fn each_species_has_its_own_self_contained_motion_and_reaction_rig() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
        for kind in [
            "aurora", "embercat", "ram", "ibis", "skiff", "halite", "strider", "hopper", "crab",
            "beetle", "manta", "blob", "sentinel",
        ] {
            let (model, scale, foot) = creature_model(kind);
            assert_eq!(model, format!("models/creatures/{kind}.glb"));
            assert_eq!((scale, foot), (1.0, 0.0));
            let file = std::fs::read(root.join(model)).unwrap();
            let word = |start: usize| {
                u32::from_le_bytes(file[start..start + 4].try_into().unwrap()) as usize
            };
            assert_eq!(&file[..4], b"glTF");
            assert_eq!(word(4), 2);
            assert_eq!(word(8), file.len());
            let json: serde_json::Value = serde_json::from_slice(&file[20..20 + word(12)]).unwrap();
            assert_eq!(json["meshes"].as_array().unwrap().len(), 1);
            assert_eq!(json["skins"].as_array().unwrap().len(), 1);
            assert!(json["buffers"][0]["uri"].is_null());
            for (i, name) in ["Idle", "Walk", "React", "Strike"].into_iter().enumerate() {
                let clip = &json["animations"][i];
                assert_eq!(clip["name"], name);
                assert!(!clip["channels"].as_array().unwrap().is_empty());
            }
        }
    }

    #[test]
    fn steering_uses_the_short_arc_and_is_frame_rate_independent() {
        let initial = Quat::from_rotation_y(3.1);
        let target = Quat::from_rotation_y(-3.1) * Vec3::Z;
        let mut rotation = initial;
        for _ in 0..12 {
            rotation = face_toward(rotation, target, 1.0 / 120.0);
            assert!((rotation * Vec3::Z).z < -0.99);
        }
        let one = face_toward(initial, target, 0.1);
        assert!(one.dot(rotation).abs() > 0.99999);
        assert_eq!(face_toward(one, Vec3::Y, 0.1), one);
    }

    #[test]
    fn a_high_ruin_only_needs_one_sentinel() {
        let mut guard = Creature::new(Vec3::new(32.5, 81.0, -23.5));
        guard.kind = "sentinel";
        assert!(guards_ruin(&guard, 32, -24));
        assert!(!guards_ruin(&guard, 32, 100));
        guard.hp = 0.0;
        assert!(!guards_ruin(&guard, 32, -24));
    }

    #[test]
    fn streamed_cell_preserves_saved_kill_mask() {
        let world = test_world(51);
        let mut spawner = CreatureSpawner::default();
        spawner.restore(
            world.seed,
            &[],
            &[CellSave {
                cx: 2,
                cz: -1,
                mask: 4,
            }],
        );
        register_cell(&mut spawner, &world, 2, -1, 10);
        assert_eq!(spawner.cells[&(2, -1)].mask, 4);
        assert!(spawner.herds.is_empty());
    }

    #[test]
    fn edits_invalidate_a_stationary_creatures_floor() {
        let mut world = World::new(11, "lush", 3);
        let pos = Vec3::new(2.5, 201., 4.5);
        let mut c = Creature::new(pos);
        assert_eq!(c.support(&world, pos), None);
        world.set(2, 200, 4, data::ids::STONE);
        assert_eq!(c.support(&world, pos), Some(200));
        assert_eq!(c.support(&world, pos + Vec3::X * 0.25), Some(200));
        world.set(2, 201, 4, data::ids::WATER);
        assert_eq!(c.support(&world, pos), None);
        world.set(2, 201, 4, data::ids::AIR);
        assert_eq!(c.support(&world, pos), Some(200));
    }

    #[test]
    fn sidesteps_interrupt_aimed_but_not_area_attacks() {
        let forward = Vec3::Z;
        for action in [Strike::Ram, Strike::Shards, Strike::Pounce, Strike::Bite] {
            assert!(action.connects(forward, forward));
            assert!(!action.connects(forward, Vec3::X));
            assert!(!action.connects(forward, -forward));
        }
        assert!(Strike::Discharge.connects(forward, Vec3::X));
    }

    #[test]
    fn shard_damage_respect_creative_and_cover() {
        use crate::data::{Difficulty, ids};
        for (difficulty, cover, hurt) in [
            (Difficulty::Normal, false, true),
            (Difficulty::Normal, true, false),
            (Difficulty::Creative, false, false),
        ] {
            let mut app = App::new();
            let mut clock = Time::<()>::default();
            clock.advance_by(Duration::from_millis(50));
            let mut world = World::new(11, "salt", 3);
            for x in 2..=7 {
                world.set(x, 87, 5, ids::STONE);
            }
            if cover {
                world.set(4, 88, 5, ids::STONE);
            }
            app.insert_resource(clock)
                .insert_resource(world)
                .insert_resource(crate::space::FlightMode::Planet)
                .add_systems(Update, creature_system);
            let mut p = Player::new(difficulty);
            p.pos = (Vec3::new(6.5, 88., 5.5)).as_dvec3();
            let player = app.world_mut().spawn(p).id();
            let pos = Vec3::new(2.5, 88., 5.5);
            let mut animal = Creature::new(pos);
            animal.kind = "halite";
            animal.ai_t = 5.;
            animal.aggro_t = 4.;
            let entity = app
                .world_mut()
                .spawn((animal, Transform::from_translation(pos)))
                .id();
            for _ in 0..9 {
                app.update();
            }
            assert_eq!(
                app.world().get::<Player>(player).unwrap().stats.shield < 6.,
                hurt
            );
            assert_eq!(
                app.world().get::<Creature>(entity).unwrap().attack_cd > 0.,
                hurt
            );
        }
    }

    fn drop_test_app() -> App {
        let mut app = App::new();
        let mut time = Time::<()>::default();
        time.advance_by(std::time::Duration::from_millis(16));
        app.insert_resource(time)
            .insert_resource(World::new(42, "lush", 3))
            .insert_resource(crate::audio::Sfx::build(&mut Assets::default(), 0.0))
            .init_resource::<crate::achievements::PlayerStats>()
            .add_systems(Update, drops_system);
        app
    }

    #[test]
    fn ground_melee_cannot_hit_cockpits_or_players_far_above() {
        use crate::space::FlightMode;
        assert!(can_melee_player(FlightMode::Planet, Vec3::X, 1.5));
        assert!(!can_melee_player(FlightMode::Planet, Vec3::Y * 20.0, 1.5));
        for mode in [FlightMode::Seated, FlightMode::Atmo] {
            assert!(!can_melee_player(mode, Vec3::X, 1.5));
        }
    }

    fn test_drop(item: &str, n: i32, age: f32) -> DropItem {
        DropItem {
            item: item.into(),
            n,
            age,
            vel: Vec3::ZERO,
            pick_delay: 0.0,
            base_y: 0.0,
            resting: false,
            no_space_t: 0.0,
        }
    }

    #[test]
    fn merged_drops_are_not_picked_up_twice_in_the_same_frame() {
        let mut app = drop_test_app();
        let mut player = Player::new(crate::data::Difficulty::Normal);
        player.pos = (Vec3::Y).as_dvec3();
        let entity = app.world_mut().spawn(player).id();
        app.world_mut()
            .spawn((test_drop("iron", 3, 1.0), Transform::default()));
        app.world_mut()
            .spawn((test_drop("iron", 4, 1.0), Transform::default()));
        app.update();
        assert_eq!(
            app.world()
                .get::<Player>(entity)
                .unwrap()
                .inv
                .count_item("iron"),
            7
        );
        assert_eq!(
            app.world_mut()
                .query::<&DropItem>()
                .iter(app.world())
                .count(),
            0
        );
    }

    #[test]
    fn ordinary_drops_merge_only_after_their_pickup_delay() {
        let mut app = drop_test_app();
        app.world_mut()
            .spawn(Player::new(crate::data::Difficulty::Normal));
        for n in [3, 4] {
            let mut drop = test_drop("iron", n, 0.0);
            drop.pick_delay = 0.4;
            app.world_mut()
                .spawn((drop, Transform::from_xyz(100.0, 10.0, 0.0)));
        }
        app.update();
        assert_eq!(
            app.world_mut()
                .query::<&DropItem>()
                .iter(app.world())
                .count(),
            2
        );
        for _ in 0..30 {
            app.update();
        }
        let mut query = app.world_mut().query::<&DropItem>();
        let drops: Vec<_> = query.iter(app.world()).collect();
        assert_eq!(drops.len(), 1);
        assert_eq!(drops[0].n, 7);
    }

    #[test]
    fn drop_cap_partial_pickup_preserves_total_quantity() {
        let mut app = drop_test_app();
        let mut player = Player::new(crate::data::Difficulty::Normal);
        for slot in &mut player.inv.slots {
            *slot = Some(Slot {
                item: "iron".into(),
                n: 250,
                stack_id: None,
            });
        }
        player.inv.slots[0].as_mut().unwrap().n = 249;
        let entity = app.world_mut().spawn(player).id();
        let oldest = app
            .world_mut()
            .spawn((
                test_drop("iron", 3, 100.0),
                Transform::from_xyz(100.0, 10.0, 0.0),
            ))
            .id();
        for index in 0..DROP_CAP {
            app.world_mut().spawn((
                test_drop("copper", 1, 1.0),
                Transform::from_xyz(100.0 + index as f32 * 3.0, 10.0, 10.0),
            ));
        }
        app.update();
        assert_eq!(
            app.world()
                .get::<Player>(entity)
                .unwrap()
                .inv
                .count_item("iron"),
            9000
        );
        assert_eq!(app.world().get::<DropItem>(oldest).unwrap().n, 2);
        app.update();
        assert_eq!(app.world().get::<DropItem>(oldest).unwrap().n, 2);
    }

    fn test_world(seed: u32) -> World {
        let biome = data::biome_by_key("lush");
        World::new(seed, biome.key, 6)
    }

    #[test]
    fn batch_seed_deterministic() {
        let a = crate::rng::batch_seed(7777, 3, -4);
        let b = crate::rng::batch_seed(7777, 3, -4);
        let c = crate::rng::batch_seed(7777, 3, -5);
        assert_eq!(a, b);
        assert_ne!(a, c);
        // 与 JS creatures.js batchSeedOf 黄金值一致（node 实测）
        assert_eq!(crate::rng::batch_seed(7777, 0, 0), 0xE28E_0574);
        assert_eq!(crate::rng::batch_seed(7777, 3, -4), 0xAB3A_6E5C);
    }

    #[test]
    fn register_cell_deterministic_and_herd_roll() {
        let world = test_world(4242);
        let mut s1 = CreatureSpawner::default();
        let mut s2 = CreatureSpawner::default();
        // 同一世界同一种子：细胞注册结果完全一致（候选 + 兽群掷骰）
        for (cx, cz) in [(0, 0), (1, 0)] {
            register_cell(&mut s1, &world, cx, cz, 10);
        }
        for (cx, cz) in [(0, 0), (1, 0)] {
            register_cell(&mut s2, &world, cx, cz, 10);
        }
        assert_eq!(s1.cells.len(), s2.cells.len());
        assert_eq!(s1.herds.len(), s2.herds.len());
        // 兽群 nid 一致
        let nids1: Vec<u64> = s1.herds.keys().copied().collect();
        let nids2: Vec<u64> = s2.herds.keys().copied().collect();
        assert_eq!(nids1, nids2);
        // 候选点非空且与兽群位置一致
        for nid in &nids1 {
            let h = &s1.herds[nid];
            assert!(!s1.cells[&(h.cx, h.cz)].cands.is_empty());
            assert_eq!(s1.cells[&(h.cx, h.cz)].cands[h.cand].x, h.x);
        }
    }

    #[test]
    fn herd_serialize_restore_roundtrip() {
        let world = test_world(1234);
        // 手动构造存档数据（serialize 的 Query 部分由集成验证）
        let herds = vec![
            HerdSave {
                cx: 0,
                cz: 0,
                cand: 1,
                x: 10.5,
                z: 20.5,
                hp: 3.5,
                home_x: 12.0,
                home_z: 18.0,
            },
            HerdSave {
                cx: 2,
                cz: -1,
                cand: 3,
                x: -40.25,
                z: 66.75,
                hp: 4.0,
                home_x: -40.25,
                home_z: 66.75,
            },
        ];
        let cells = vec![
            CellSave {
                cx: 0,
                cz: 0,
                mask: 0b101,
            },
            CellSave {
                cx: 2,
                cz: -1,
                mask: 0b0100,
            },
        ];
        let mut s = CreatureSpawner::default();
        s.restore(world.seed, &herds, &cells);
        assert_eq!(s.herds.len(), 2);
        assert_eq!(s.cells.len(), 2);
        for (k, v) in &s.cells {
            let c = cells.iter().find(|c| c.cx == k.0 && c.cz == k.1).unwrap();
            assert_eq!(v.mask, c.mask);
        }
        for h in &herds {
            let nid = crate::rng::batch_seed(world.seed, h.cx, h.cz) as u64 * 64 + h.cand as u64;
            let h2 = &s.herds[&nid];
            assert_eq!(h.x, h2.x);
            assert_eq!(h.z, h2.z);
            assert_eq!(h.hp, h2.hp);
            assert_eq!(h.home_x, h2.home_x);
            assert_eq!(h.cand, h2.cand);
            assert!(h2.entity.is_none());
        }
        // 确定性：同一存档恢复两次结果一致
        let mut s3 = CreatureSpawner::default();
        s3.restore(world.seed, &herds, &cells);
        for (nid, h) in &s.herds {
            let h3 = &s3.herds[nid];
            assert_eq!(h.speed, h3.speed);
            assert_eq!(h.timer, h3.timer);
            assert_eq!(h.anim_t, h3.anim_t);
        }
    }

    #[test]
    fn restore_does_not_resurrect_dead_or_masked_herds() {
        let world = test_world(1234);
        let herds = vec![
            HerdSave {
                cx: 0,
                cz: 0,
                cand: 1,
                x: 1.0,
                z: 1.0,
                hp: 0.0,
                home_x: 1.0,
                home_z: 1.0,
            },
            HerdSave {
                cx: 0,
                cz: 0,
                cand: 2,
                x: 2.0,
                z: 2.0,
                hp: 3.0,
                home_x: 2.0,
                home_z: 2.0,
            },
        ];
        let cells = vec![CellSave {
            cx: 0,
            cz: 0,
            mask: 1 << 2,
        }];
        let mut spawner = CreatureSpawner::default();
        spawner.restore(world.seed, &herds, &cells);
        assert!(spawner.herds.is_empty());
        assert_eq!(spawner.cells[&(0, 0)].mask & 0b110, 0b110);
    }
}
