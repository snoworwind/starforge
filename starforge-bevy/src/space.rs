//! 太空 · 大气层飞行 · 曲速跃迁 — port of js/space.js + js/main.js flight code.
//! 空间站停靠/站内行走在 station.rs。

use bevy::input::mouse::{
    AccumulatedMouseMotion, MouseScrollPixelsPerLine, MouseScrollUnit, MouseWheel,
};
use bevy::light::{Atmosphere, SunDisk, atmosphere::ScatteringMedium, light_consts::lux};
use bevy::math::DVec3;
use bevy::prelude::*;
use std::collections::HashMap;
#[cfg(test)]
use std::time::Duration;

use crate::creatures::Creature;
use crate::data::{self, Galaxy, PlanetDef};
use crate::daynight::DIRECT_SUNLIGHT_BOOST;
use crate::factory::{self, MachineSave};
use crate::player::Player;
use crate::quests::{BigMessageEvent, FlagEvent};
use crate::save;
use crate::ui::{Panel, UiState};
use crate::world::World as VoxelWorld;

mod cabin;
pub(crate) use cabin::at_stern;
#[cfg(test)]
pub(crate) fn roof_height(data: &ShipData) -> f32 {
    ship_mesh::Bay::new(data).roof()
}
pub(crate) mod deck;
mod drive_fx;
pub use drive_fx::WarpVisuals;
mod geometry;
mod handling;
pub(crate) mod hull;
mod intercept;
mod planet;
pub(crate) use planet::aurora_strength;
mod rocks;
mod ship_mesh;
pub(crate) mod station_mesh;
pub use ship_mesh::ShipLibrary;
mod starfield;

// ---------- 常量（js/main.js + js/space.js） ----------

pub const MAX_SPEED: f32 = 46.0;
pub const BOOST_SPEED: f32 = 110.0;
pub const PULSE_SPEED: f32 = 900.0;
pub const WARP_ENGAGE_SPEED: f32 = 700.0;
pub const SUN_POS: Vec3 = Vec3::new(6000.0, 2400.0, 1800.0);
pub const SUN_R: f32 = 450.0;
pub const EXIT_Y: f32 = crate::planet_scale::PLANET_SCALE.exit_altitude;
pub const HANDOFF_Y: f32 = crate::planet_scale::PLANET_SCALE.reentry_altitude;
/// 地面召回飞船的最大玩家—飞船距离。
pub const SHIP_RECALL_MAX_DISTANCE: f32 = 128.0;
const SHIP_RECALL_DURATION: f32 = 2.4;
/// 相机远平面：需覆盖远景地形（±1536 格）与太空天体（行星 1500~2600u、星光 16000u）
pub const CAM_FAR: f32 = 32_000.0;
// Conservative envelope for the largest ship's wings and for yaw/pitch
// rotations.  The old envelope only covered the central fuselage, allowing
// the wings to enter one-block walls during high-speed flight.
pub const SHIP_BOX: [f32; 3] = [3.8, 1.25, 3.8];
pub const SHIP_R: f32 = 3.0;

/// 飞船根节点中心相对地面方块索引的安全停泊高度。
///
/// `top_at` 返回的是最高方块的 y 索引，方块顶面在 `y + 1`。飞船碰撞
/// 包络的底面还要再向上留出 `SHIP_BOX[1]`，否则降落/起飞时会先与地面
/// 相交，导致船体陷入地形并被碰撞修正卡住。
pub fn parked_ship_y(ground_y: i32) -> f32 {
    ground_y as f32 + 1.0 + SHIP_BOX[1]
}

/// 飞船在 (x, z) 落点的停放高度：取船体碰撞包络范围内**最高**地形，
/// 避免降落在凹陷处导致船体边缘卡进周围地面、起飞时飞不起来。
pub fn parked_y_at(world: &VoxelWorld, x: f64, z: f64) -> f64 {
    let cx = x.floor() as i32;
    let cz = z.floor() as i32;
    let r = (SHIP_BOX[0].max(SHIP_BOX[2]) + 0.5) as i32;
    let mut gy = i32::MIN;
    for dx in -r..=r {
        for dz in -r..=r {
            let wx = cx + dx;
            let wz = cz + dz;
            // Skip tree trunks, leaves, foliage and liquids so parked ships rest
            // on true terrain instead of floating above tree canopies.
            let mut y = world.top_at(wx, wz);
            while y > 0 {
                let d = data::block_by_id(world.get(wx, y, wz));
                if d.solid && !d.liquid && !d.cross && !crate::data::is_tree(d.id) {
                    break;
                }
                y -= 1;
            }
            gy = gy.max(y);
        }
    }
    f64::from(parked_ship_y(gy.max(0)))
}

/// 体素→太空缩放
pub fn voxel_scale(planet: &PlanetDef) -> f32 {
    planet.radius / crate::planet_scale::PLANET_SCALE.local_planet_radius
}
/// 太空→大气 握手高度（球面距离）
pub fn handoff_dist(planet: &PlanetDef) -> f32 {
    (HANDOFF_Y - data::SEA_Y) * voxel_scale(planet)
}

// ---------- 飞行模式 ----------

#[derive(Resource, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum FlightMode {
    /// 地面步行
    #[default]
    Planet,
    /// 坐在降落舱内
    Seated,
    /// 大气层飞行
    Atmo,
    /// 太空
    Space,
    /// 曲速跃迁
    Warping,
    /// 空间站
    Station,
}

impl FlightMode {
    /// 飞船/飞行相机驱动的模式
    pub fn ship_cam(&self) -> bool {
        matches!(
            self,
            Self::Seated | Self::Atmo | Self::Space | Self::Warping | Self::Station
        )
    }
    /// 需要飞船飞行输入的模式
    pub fn flight_input(&self) -> bool {
        matches!(self, Self::Atmo | Self::Space)
    }
    pub(crate) fn allows_cabin(self) -> bool {
        self == Self::Seated || self.flight_input()
    }
    /// 太空场景需要存在的模式
    pub fn space_scene(&self) -> bool {
        matches!(self, Self::Space | Self::Warping | Self::Station)
    }
    /// 地面体素场景可见的模式
    pub fn ground_scene(&self) -> bool {
        matches!(self, Self::Planet | Self::Seated | Self::Atmo)
    }
}

// ---------- 输入 ----------

/// Space combat can kill the pilot while the ground survival system is
/// disabled. Recover at the station exit without mixing voxel/space coords.
pub fn flight_respawn_system(
    time: Res<Time>,
    mut player: Query<&mut Player>,
    mut mode: ResMut<FlightMode>,
    mut ship: ResMut<ShipState>,
    mut game: ResMut<SpaceGame>,
    mut warp: ResMut<WarpAnim>,
    mut input: ResMut<SpaceInput>,
) {
    if !mode.space_scene() {
        return;
    }
    for mut player in &mut player {
        if !player.dead {
            continue;
        }
        player.respawn_timer -= time.delta_secs();
        if player.respawn_timer > 0.0 {
            continue;
        }
        let exit =
            crate::station::station_exit_pos(Vec3::from(game.galaxy.station), game.galaxy.seed);
        player.respawn_at(exit);
        player.toast("紧急救援：外骨骼已在空间站附近重建");
        let hp_max = ship.hp_max;
        let engine_snd = ship.engine_snd;
        *ship = ShipState {
            pos: exit.as_dvec3(),
            hp: hp_max,
            hp_max,
            engine_snd,
            ..default()
        };
        *mode = FlightMode::Space;
        *warp = WarpAnim::default();
        *input = SpaceInput::default();
        game.dock_cd = 5.0;
    }
}

fn cabin_input_enabled(focus: crate::ui::InputFocus, ui: Res<UiState>) -> bool {
    !focus.blocked(&ui)
}

#[derive(Resource, Default)]
pub struct SpaceInput {
    pub lift: f32,
    pub thrust: bool,
    pub brake: bool,
    pub boost: bool,
    pub roll_left: bool,
    pub roll_right: bool,
    pub pulse: bool,
    pub mouse_dx: f32,
    pub mouse_dy: f32,
}

impl SpaceInput {
    /// 失焦清空全部输入（JS window.blur 移植，防 Alt-Tab 卡键）。
    pub fn clear(&mut self) {
        self.lift = 0.;
        self.thrust = false;
        self.brake = false;
        self.boost = false;
        self.roll_left = false;
        self.roll_right = false;
        self.pulse = false;
        self.mouse_dx = 0.0;
        self.mouse_dy = 0.0;
    }
}

// ---------- 飞船状态 ----------

#[derive(Resource, Clone, Debug)]
pub struct ShipState {
    pub pos: DVec3,
    pub yaw: f32,
    pub pitch: f32,
    pub roll: f32,
    pub cam_roll: f32,
    /// NMS 式转向侧倾（太空：鼠标横向转向时的视觉银行，模型/相机整体携带）
    pub vis_bank: f32,
    pub speed: f32,
    pub pulse_charge: f32,
    pub pulsing: bool,
    pub tritium_drain: f32,
    pub engine_on: bool,
    pub gear_down: bool,
    pub gear_extension: f32,
    pub board_yaw: f32,
    pub(crate) deck: Option<deck::Walker>,
    pub(crate) boarding: Option<cabin::Boarding>,
    pub seated_t: f32,
    pub presaved: bool,
    /// 船体生命（JS VIS_HP：C20/B34/A52/S80）
    pub hp: f32,
    pub hp_max: f32,
    /// 开火冷却
    pub fire_cd: f32,
    /// 引擎循环音实体（飞行时播放）
    pub engine_snd: Option<Entity>,
    pub warmed: bool,
    pub pitch_lim: f32,
    pub sun_heat_t: f32,
    pub reentry_t: f32,
}

impl Default for ShipState {
    fn default() -> Self {
        Self {
            pos: DVec3::ZERO,
            yaw: 0.0,
            pitch: 0.0,
            roll: 0.0,
            cam_roll: 0.0,
            vis_bank: 0.0,
            speed: 0.0,
            pulse_charge: 0.0,
            pulsing: false,
            tritium_drain: 0.0,
            engine_on: false,
            gear_down: true,
            gear_extension: 1.,
            board_yaw: 0.0,
            boarding: None,
            deck: None,
            seated_t: 0.0,
            presaved: false,
            hp: 20.0,
            hp_max: 20.0,
            fire_cd: 0.0,
            engine_snd: None,
            warmed: false,
            pitch_lim: 1.2,
            sun_heat_t: 0.0,
            reentry_t: 0.0,
        }
    }
}

pub type ShipData = save::ShipSave;

#[derive(Resource)]
pub struct ShipAsset {
    pub entity: Option<Entity>,
    pub data: ShipData,
}

/// 地面召回飞船的短暂飞行轨迹。
#[derive(Resource, Default)]
pub struct ShipRecall {
    pub from: DVec3,
    pub to: DVec3,
    pub apex_y: f64,
    pub t: f32,
    pub active: bool,
}

// ---------- 飞行相机 ----------

#[derive(Resource, Default)]
pub struct FlightCamera {
    pub pos: Vec3,
    pub rot: Quat,
    pub fov: f32,
}

impl FlightCamera {
    pub fn set(pos: Vec3, rot: Quat, fov: f32) -> Self {
        Self { pos, rot, fov }
    }
}

/// 飞船镜头：第一/第三人称切换、第三人称距离缩放、右键自由视角。
#[derive(Resource)]
pub struct ShipCam {
    pub third: bool,
    /// 第三人称尾随距离（滚轮缩放）。
    pub dist: f32,
    /// 右键自由视角偏移（不改变飞船偏航）。
    pub free_yaw: f32,
    pub free_pitch: f32,
}

impl Default for ShipCam {
    fn default() -> Self {
        Self {
            third: true,
            dist: 11.0,
            free_yaw: 0.0,
            free_pitch: 0.0,
        }
    }
}

/// 计算飞船相机位姿：第一人称（座舱）或第三人称（尾随 + 自由视角）。
fn ship_camera_pose(cam: &ShipCam, ship_pos: Vec3, ship_q: Quat) -> (Vec3, Quat) {
    if !cam.third {
        // 第一人称：座舱内
        let pos = ship_pos + ship_q * cabin::EYE;
        return (pos, ship_q * cabin::look(cam));
    }
    let orbit = Quat::from_euler(EulerRot::YXZ, cam.free_yaw, cam.free_pitch, 0.);
    let rot = ship_q * orbit;
    // One continuous boom through free-look release. Keep the ship framed
    // at maximum zoom, where a fixed 3.2 m offset can crop the wingtips.
    let height = (cam.dist * 0.29).min(3.2);
    (ship_pos + rot * Vec3::new(0., height, cam.dist), rot)
}

/// 飞船镜头输入：F 切换第一/第三人称；第三人称下滚轮缩放、右键自由视角。
pub fn ship_cam_input_system(
    time: Res<Time>,
    keys: Res<ButtonInput<KeyCode>>,
    mouse: Res<ButtonInput<MouseButton>>,
    mut wheel: MessageReader<MouseWheel>,
    pixels_per_line: Res<MouseScrollPixelsPerLine>,
    motion: Res<AccumulatedMouseMotion>,
    mut cam: ResMut<ShipCam>,
    ui: Res<UiState>,
    focus: crate::ui::InputFocus,
    settings: Option<Res<crate::save::Settings>>,
    mode: Res<FlightMode>,
    ship: Res<ShipState>,
    mut player: Query<&mut Player>,
) {
    if focus.blocked(&ui)
        || ship.deck.is_some()
        || ship.boarding.is_some()
        || !matches!(
            *mode,
            FlightMode::Seated | FlightMode::Atmo | FlightMode::Space | FlightMode::Warping
        )
    {
        wheel.clear();
        cam.free_yaw = 0.;
        cam.free_pitch = 0.;
        return;
    }
    if keys.just_pressed(KeyCode::KeyF) {
        cam.third = !cam.third;
        cam.free_yaw = 0.0;
        cam.free_pitch = 0.0;
        if let Ok(mut p) = player.single_mut() {
            p.toast(if cam.third {
                "第三人称镜头"
            } else {
                "第一人称镜头"
            });
        }
    }
    if cam.third {
        for ev in wheel.read() {
            let lines = match ev.unit {
                MouseScrollUnit::Line => ev.y,
                MouseScrollUnit::Pixel => ev.y / *pixels_per_line,
            };
            if lines.is_finite() {
                cam.dist = (cam.dist - lines * 2.5).clamp(6.0, 60.0);
            }
        }
    } else {
        wheel.clear();
    }
    if mouse.pressed(MouseButton::Right) {
        let sens = crate::player::effective_mouse_sens(settings.as_deref());
        cam.free_yaw -= motion.delta.x * 0.0035 * sens;
        cam.free_pitch = (cam.free_pitch - motion.delta.y * 0.0035 * sens).clamp(-1.35, 1.35);
        if !cam.third {
            cam.free_yaw = cam.free_yaw.clamp(-0.86, 0.86);
            cam.free_pitch = cam.free_pitch.clamp(-0.48, 0.50);
        }
    } else {
        let decay = (-12. * time.delta_secs()).exp();
        cam.free_yaw = crate::tween::wrap_angle(cam.free_yaw) * decay;
        cam.free_pitch *= decay;
        if cam.free_yaw.abs() + cam.free_pitch.abs() < 0.0005 {
            cam.free_yaw = 0.;
            cam.free_pitch = 0.;
        }
    }
}
// ---------- 星球档案 / 星系 ----------

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct PlanetArchive {
    pub seed: u32,
    pub biome: String,
    pub ship_pos: [f64; 3],
    pub machines: Vec<MachineSave>,
    /// 已修改区块 RLE（星球离开时归档，返回时恢复）
    #[serde(default)]
    pub mods: std::collections::HashMap<String, Vec<u16>>,
    /// Optional explored natural chunks. Edited chunks are always in mods.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) explored: crate::world::lod_cache::history::Footprint,
    /// 该星球地图标记
    #[serde(default)]
    pub marks: Vec<Mark>,
    /// 该星球兽群（随星球档案持久化）
    #[serde(default)]
    pub creatures: Vec<crate::creatures::HerdSave>,
    /// 兽群细胞占用/被杀位图
    #[serde(default)]
    pub creature_cells: Vec<crate::creatures::CellSave>,
}

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Mark {
    pub x: i32,
    pub z: i32,
    pub y: i32,
    pub label: String,
    pub gal: bool,
}

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct GalaxyArchive {
    pub planets: HashMap<usize, PlanetArchive>,
    pub marks: HashMap<usize, Vec<Mark>>,
    #[serde(default)]
    pub market: HashMap<String, f32>,
    #[serde(default)]
    pub stock: HashMap<String, i32>,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct WarpLock {
    pub seed: u32,
    pub name: String,
}

/// 太空游戏全局状态。
#[derive(Resource)]
pub struct SpaceGame {
    pub galaxy: Galaxy,
    pub current_planet: usize,
    pub galaxy_count: u32,
    pub visited: HashMap<usize, PlanetArchive>,
    pub archives: HashMap<u32, GalaxyArchive>,
    pub warp_lock: Option<WarpLock>,
    pub fuel_loaded: i32,
    pub ship_pos: DVec3,
    pub landed_planet: i32,
    pub play_time: f32,
    /// 机库飞船
    pub garage: Vec<save::ShipSave>,
    /// 当前星球地图标记（JS mapMarks[pid]）
    pub marks: Vec<Mark>,
    /// 离站后禁止立即重新泊入的倒计时（秒）。
    pub dock_cd: f32,
    /// Accumulator for station restocking and market normalization.
    pub economy_t: f32,
}

impl SpaceGame {
    pub fn new(galaxy: Galaxy) -> Self {
        let galaxy = if galaxy.planets.is_empty() {
            // A generated galaxy is never empty, but this keeps a malformed
            // future save or test fixture from turning every planet lookup
            // into an underflow.
            data::home_galaxy()
        } else {
            galaxy
        };
        Self {
            galaxy,
            current_planet: 0,
            galaxy_count: 1,
            visited: HashMap::new(),
            archives: HashMap::new(),
            warp_lock: None,
            fuel_loaded: 0,
            ship_pos: DVec3::ZERO,
            landed_planet: -1,
            play_time: 0.0,
            garage: Vec::new(),
            marks: Vec::new(),
            dock_cd: 0.0,
            economy_t: 0.0,
        }
    }

    pub fn planet(&self) -> &PlanetDef {
        let idx = self.current_planet.min(self.galaxy.planets.len() - 1);
        &self.galaxy.planets[idx]
    }

    pub fn market(&self) -> &HashMap<String, f32> {
        &self.galaxy.market
    }
}

// ---------- 太空场景 ----------

pub struct PlanetVis {
    pub def: PlanetDef,
    pub entity: Entity,
    pub atmo: Option<Entity>,
}

#[derive(Resource)]
pub struct SpaceScene {
    pub planets: Vec<PlanetVis>,
    pub station_pos: Vec3,
    pub station: Entity,
    // ECS 中存活的 Asteroid 是唯一计数来源；这里只保留本星系的补员资源。
    asteroid_model: rocks::RockLibrary,
    asteroid_rng: crate::rng::Rng,
    pub dir_light: Entity,
    pub galaxy_seed: u32,
}

/// 太空星域只有一个网格，不产生碰撞体或逐星实体。
#[derive(Component)]
pub struct SpaceStars;

/// 跟随本帧平滑后的飞行镜头，而非玩家：跃迁期间玩家坐标并不随飞船更新。
/// 只平移，转向和滚转时恒星仍固定在世界方向上。
pub fn space_stars_follow_system(
    camera: Res<FlightCameraFeel>,
    mut stars: Query<&mut Transform, With<SpaceStars>>,
) {
    for mut tf in &mut stars {
        tf.translation = camera.pos.value;
    }
}

#[derive(Component)]
pub struct Asteroid {
    pub spin: Vec3,
}

#[derive(Component, Clone)]
pub struct LaserBolt {
    pub dir: Vec3,
    pub life: f32,
    pub speed: f32,
    pub dmg: f32,
    /// 大气弹与太空弹属于不同渲染/碰撞场景。
    pub space_only: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VisitorPhase {
    Cruise,
    DockIn,
    Parked,
    DockOut,
}

/// 访客飞船：巡航、进港、停泊、离港与战斗目标共享同一实体。
#[derive(Component)]
pub struct VisitorShip {
    pub cls: &'static str,
    pub hp: f32,
    pub hp_max: f32,
    pub target: Vec3,
    pub speed: f32,
    pub phase: VisitorPhase,
    pub path: Vec<Vec3>,
    pub path_index: usize,
    pub pad: Option<usize>,
    pub timer: f32,
    pub hostile: bool,
    pub fire_cd: f32,
}

/// 太空掉落物（击碎小行星 / 击毁访客船）。
#[derive(Component)]
pub struct SpaceDrop {
    pub item: String,
    pub n: i32,
    pub vel: Vec3,
    pub age: f32,
}

/// 访客船补员计时。
#[derive(Resource, Default)]
pub struct VisitorRespawn {
    pub t: f32,
    pub initial_fill_done: bool,
}

#[derive(Resource, Default)]
pub struct VisitorTraffic {
    pub pads: [Option<Entity>; 3],
}

/// 武器参数（JS BOLT_SPECS 简化：(dmg, speedMul)）。
fn weapon_spec(cls_key: &str) -> (f32, f32) {
    match cls_key {
        "B" => (1.0, 1.15),
        "A" => (2.0, 1.9),
        "S" => (4.0, 1.05),
        _ => (1.0, 1.0),
    }
}

/// 访客船体强度（JS VIS_HP）。
pub fn vis_hp(cls_key: &str) -> f32 {
    match cls_key {
        "B" => 34.0,
        "A" => 52.0,
        "S" => 80.0,
        _ => 20.0,
    }
}

/// 击毁战利品（JS PIRATE_LOOT：(item, min, max)）。
fn pirate_loot(cls_key: &str) -> (i32, &'static [(&'static str, i32, i32)]) {
    match cls_key {
        "B" => (2500, &[("tritium", 8, 14), ("circuit", 2, 4)]),
        "A" => (
            6000,
            &[("tritium", 10, 16), ("data", 3, 5), ("gold_ore", 2, 3)],
        ),
        "S" => (
            15000,
            &[("data", 5, 8), ("gold_ore", 3, 5), ("warpcell", 1, 1)],
        ),
        _ => (800, &[("tritium", 6, 10)]),
    }
}

fn segment_hits_sphere(start: Vec3, end: Vec3, center: Vec3, radius: f32) -> bool {
    let segment = end - start;
    let length_squared = segment.length_squared();
    let t = if length_squared > 1e-8 {
        ((center - start).dot(segment) / length_squared).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (start + segment * t).distance_squared(center) <= radius * radius
}

#[derive(bevy::ecs::system::SystemParam)]
pub struct BoltAux<'w, 's> {
    focus: crate::ui::InputFocus<'w, 's>,
    ui: Res<'w, UiState>,
    scene: Option<Res<'w, SpaceScene>>,
    defense: ResMut<'w, crate::station::StationDefense>,
    traffic: ResMut<'w, VisitorTraffic>,
    player: Query<'w, 's, &'static mut Player>,
    big_ev: MessageWriter<'w, BigMessageEvent>,
    flag_ev: MessageWriter<'w, FlagEvent>,
    sfx: Res<'w, crate::audio::Sfx>,
    creatures: Query<
        'w,
        's,
        (Entity, &'static mut Creature, &'static Transform),
        (
            With<Creature>,
            Without<LaserBolt>,
            Without<VisitorShip>,
            Without<Asteroid>,
        ),
    >,
}

/// 太空战斗：左键开火 + 弹道更新 + 命中（访客船/小行星）。
#[allow(clippy::too_many_arguments)]
pub fn bolt_system(
    time: Res<Time>,
    mode: Res<FlightMode>,
    mouse: Res<ButtonInput<MouseButton>>,
    mut ship: ResMut<ShipState>,
    ship_asset: Res<ShipAsset>,
    research: Res<crate::ui::Research>,
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
    mut feedback: ResMut<crate::feedback::FeedbackAssets>,
    mut feel: ResMut<crate::camera_fx::CameraFeel>,
    mut bolt_assets: Local<
        Option<(
            Handle<Mesh>,
            Handle<StandardMaterial>,
            Handle<StandardMaterial>,
        )>,
    >,
    mut bolts: Query<
        (Entity, &mut LaserBolt, &mut Transform),
        (Without<VisitorShip>, Without<Asteroid>, Without<Creature>),
    >,
    mut visitors: Query<
        (Entity, &mut VisitorShip, &Transform),
        (Without<LaserBolt>, Without<Asteroid>, Without<Creature>),
    >,
    asteroids: Query<
        (Entity, &Transform),
        (
            With<Asteroid>,
            Without<LaserBolt>,
            Without<VisitorShip>,
            Without<Creature>,
        ),
    >,
    mut aux: BoltAux,
) {
    if !matches!(*mode, FlightMode::Space | FlightMode::Atmo) {
        return;
    }
    let dt = time.delta_secs();
    ship.fire_cd = (ship.fire_cd - dt).max(0.0);
    if bolt_assets.is_none() {
        let mesh = meshes.add(Cuboid::new(0.16, 0.16, 1.6));
        let mat = mats.add(StandardMaterial {
            base_color: Color::srgb(1.0, 0.55, 0.25),
            emissive: LinearRgba::new(1.0, 0.4, 0.15, 1.0) * 2.5,
            unlit: true,
            ..default()
        });
        let drop_mat = mats.add(StandardMaterial {
            base_color: Color::srgb(0.55, 1.0, 0.85),
            emissive: LinearRgba::new(0.2, 0.9, 0.7, 1.0) * 1.8,
            unlit: true,
            ..default()
        });
        *bolt_assets = Some((mesh, mat, drop_mat));
    }
    let Some((bolt_mesh, bolt_mat, drop_mat)) = bolt_assets.clone() else {
        return;
    };
    // 开火（JS shoot：双发 ±0.9 偏移，聚向准星）
    if ship.deck.is_none()
        && !aux.focus.blocked(&aux.ui)
        && mouse.pressed(MouseButton::Left)
        && ship.fire_cd <= 0.0
    {
        let (cooldown, offsets): (f32, &[f32]) = match ship_asset.data.cls.as_str() {
            "B" => (0.12, &[-0.55, 0.55]),      // rapid twin cannons
            "A" => (0.20, &[-0.95, 0.0, 0.95]), // tri-beam burst
            "S" => (0.48, &[0.0]),              // heavy lance
            _ => (0.22, &[-0.9, 0.9]),
        };
        ship.fire_cd = cooldown;
        feel.add_trauma(crate::camera_fx::shake::WEAPON_FIRE);
        let (base_damage, smul) = weapon_spec(&ship_asset.data.cls);
        let dmg = base_damage
            * if data::tech_unlocked(&research.techs, "combat") {
                1.35
            } else {
                1.0
            };
        let q = cabin::attitude(*mode, &ship);
        let fwd = ship_forward(ship.yaw, ship.pitch);
        for &off in offsets {
            let origin = ship.pos.as_vec3() + q * Vec3::new(off, 0.4, -2.5);
            commands.spawn((
                Mesh3d(bolt_mesh.clone()),
                MeshMaterial3d(bolt_mat.clone()),
                // The projectile mesh is modelled along local -Z, just like
                // the ship.  Keep its nose aligned with the actual travel
                // vector instead of leaving it in the world-axis rotation.
                Transform::from_translation(origin).with_rotation(bolt_rotation(fwd)),
                LaserBolt {
                    dir: fwd,
                    life: 1.6,
                    speed: 500.0 * smul,
                    dmg,
                    space_only: *mode == FlightMode::Space,
                },
                crate::InGame,
            ));
        }
        crate::audio::play(&mut commands, aux.sfx.shoot.clone(), 0.35, None);
    }
    // Commands defer despawns, so pellets from the same burst share a mined list.
    let mut mined = Vec::new();
    for (e, mut b, mut bolt_tf) in &mut bolts {
        let pos = bolt_tf.translation;
        // 场景交接时清掉另一套场景的弹体，避免大气弹残留到太空或地面。
        if b.space_only != (*mode == FlightMode::Space) {
            commands.entity(e).despawn();
            continue;
        }
        let np = pos + b.dir * b.speed * dt;
        let alive = b.life - dt > 0.0;
        // 访客船命中
        let mut hit_vis: Option<Entity> = None;
        for (ve, v, vt) in &visitors {
            if v.hp <= 0.0 {
                continue;
            }
            if segment_hits_sphere(pos, np, vt.translation, 3.4) {
                hit_vis = Some(ve);
                break;
            }
        }
        if let Some(ve) = hit_vis {
            let (cls, pos, pad, was_hostile) = {
                let Ok((_, v, vt)) = visitors.get(ve) else {
                    continue;
                };
                (v.cls, vt.translation, v.pad, v.hostile)
            };
            let dead = {
                let Ok((_, mut v, _)) = visitors.get_mut(ve) else {
                    continue;
                };
                v.hp -= b.dmg;
                v.hp <= 0.0
            };
            if dead {
                if let Some(pad) = pad {
                    aux.traffic.pads[pad] = None;
                }
                // 击毁：战利品直入货仓 + 信用点（JS destroyVisitor）
                let (cr, items) = pirate_loot(cls);
                if let Ok(mut p) = aux.player.single_mut() {
                    p.credits = p.credits.saturating_add(cr);
                    for (item, a, bx) in items {
                        let n = a
                            + (crate::rng::Rng::new(
                                (pos.x as u32).wrapping_mul(31)
                                    ^ (pos.z as u32).wrapping_mul(57)
                                    ^ (pos.y as u32).wrapping_mul(97),
                            )
                            .next()
                                * (bx - a + 1) as f32) as i32;
                        let got = p.inv.add_item(item, n);
                        if got < n {
                            spawn_space_drop(
                                &mut commands,
                                &bolt_mesh,
                                &drop_mat,
                                pos + Vec3::Y * 2.0,
                                item,
                                n - got,
                            );
                        }
                    }
                }
                aux.big_ev.write(BigMessageEvent {
                    title: format!(
                        "☠ 击毁 {} 级{}",
                        cls,
                        if was_hostile {
                            "掠夺者"
                        } else {
                            "访客船"
                        }
                    ),
                    sub: format!("战利品入舱 · 信用点 +{}", cr),
                    dur: 3.5,
                });
                if was_hostile {
                    aux.flag_ev.write(FlagEvent {
                        flag: "pirateDefeated".into(),
                    });
                }
                crate::audio::play_spatial(
                    &mut commands,
                    aux.sfx.explosion.clone(),
                    pos,
                    0.7,
                    None,
                );
                commands.entity(ve).despawn();
            } else {
                if let Ok((_, mut visitor, _)) = visitors.get_mut(ve) {
                    visitor.hostile = true;
                    visitor.phase = VisitorPhase::Cruise;
                    if let Some(pad) = visitor.pad.take() {
                        aux.traffic.pads[pad] = None;
                    }
                }
                crate::audio::play_spatial(
                    &mut commands,
                    aux.sfx.laser_hit.clone(),
                    pos,
                    0.3,
                    None,
                );
            }
            crate::feedback::spawn_block_burst(
                &mut commands,
                &mut feedback,
                &mut meshes,
                &mut mats,
                pos,
                crate::data::ids::METAL,
                time.elapsed_secs() as u32,
            );
            commands.entity(e).despawn();
            continue;
        }
        // 大气层射击也能命中地表生物：用覆盖整个可见身体的球形代理，
        // 避免高速弹丸只擦过脚/头部时漏判；伤害和掉落仍交给统一的
        // creature_despawn_system 处理。
        let mut hit_creature: Option<(Entity, Vec3)> = None;
        for (ce, creature, creature_tf) in &aux.creatures {
            let creature_center =
                creature_tf.translation + Vec3::Y * (creature.height.max(1.0) * 0.5);
            let hit_radius = (creature.radius.max(0.6) * 2.0).max(creature.height.max(1.0) * 0.62);
            if *mode == FlightMode::Atmo
                && creature.hp > 0.0
                && segment_hits_sphere(pos, np, creature_center, hit_radius)
            {
                hit_creature = Some((ce, creature_tf.translation));
                break;
            }
        }
        if let Some((ce, cpos)) = hit_creature {
            if let Ok((_, mut creature, _)) = aux.creatures.get_mut(ce) {
                // Use the same weapon damage as ship-vs-ship combat.  The
                // previous multiplier was not the cause of misses; the
                // overly small body sphere was.  A generous capsule proxy
                // makes fast atmospheric shots reliably register on the
                // visible body without requiring pixel-perfect aim.
                creature.hp -= b.dmg;
                creature.hit_t = 0.25;
                if creature.hp > 0.0 {
                    crate::audio::play_spatial(
                        &mut commands,
                        aux.sfx.creature_hit.clone(),
                        cpos,
                        0.45,
                        None,
                    );
                }
            }
            crate::feedback::spawn_block_burst(
                &mut commands,
                &mut feedback,
                &mut meshes,
                &mut mats,
                cpos,
                crate::data::ids::LEAVES,
                time.elapsed_secs() as u32,
            );
            commands.entity(e).despawn();
            continue;
        }
        // Test the swept bolt against each spinning rock in its own unit frame.
        let mut hit_ast: Option<(Entity, Vec3)> = None;
        for (ae, at) in &asteroids {
            if rocks::hit(pos, np, at) && !mined.contains(&ae) {
                hit_ast = Some((ae, at.translation));
                break;
            }
        }
        if let Some((ae, apos)) = hit_ast {
            mined.push(ae);
            let mut rng = crate::rng::Rng::new(
                (np.x as u32).wrapping_mul(31)
                    ^ (np.z as u32).wrapping_mul(57)
                    ^ (time.elapsed_secs() as u32).wrapping_mul(97),
            );
            let trit = 4 + (rng.next() * 5.0) as i32;
            spawn_space_drop(&mut commands, &bolt_mesh, &drop_mat, apos, "tritium", trit);
            let nickel = 2 + (rng.next() * 4.0) as i32;
            spawn_space_drop(
                &mut commands,
                &bolt_mesh,
                &drop_mat,
                apos + Vec3::X * 1.5,
                "nickel",
                nickel,
            );
            if rng.next() < 0.35 {
                let cobalt = 1 + (rng.next() * 3.0) as i32;
                spawn_space_drop(
                    &mut commands,
                    &bolt_mesh,
                    &drop_mat,
                    apos - Vec3::X * 1.5,
                    "cobalt",
                    cobalt,
                );
            }
            if rng.next() < 0.25 {
                let gold = 1 + (rng.next() * 2.0) as i32;
                spawn_space_drop(
                    &mut commands,
                    &bolt_mesh,
                    &drop_mat,
                    apos + Vec3::Y * 2.0,
                    "gold_ore",
                    gold,
                );
            }
            crate::audio::play_spatial(&mut commands, aux.sfx.break_block.clone(), apos, 0.6, None);
            crate::feedback::spawn_block_burst(
                &mut commands,
                &mut feedback,
                &mut meshes,
                &mut mats,
                apos,
                crate::data::ids::CRYSTAL,
                time.elapsed_secs() as u32,
            );
            commands.entity(ae).despawn();
            commands.entity(e).despawn();
            continue;
        }
        // A stray shot that reaches the station raises its defensive bubble.
        // Once active, the larger shield boundary intercepts subsequent shots.
        if let Some(scene) = aux.scene.as_ref() {
            let center = scene.station_pos + Vec3::new(0.0, 20.0, -20.0);
            let radius = if aux.defense.active() { 213.0 } else { 150.0 };
            if segment_hits_sphere(pos, np, center, radius) {
                let first = aux.defense.raise();
                if first {
                    aux.big_ev.write(BigMessageEvent {
                        title: "⚠ 空间站防护盾激活".into(),
                        sub: "停止攻击 10 秒后恢复准入".into(),
                        dur: 3.0,
                    });
                    crate::audio::play_spatial(
                        &mut commands,
                        aux.sfx.alarm.clone(),
                        center,
                        0.7,
                        None,
                    );
                } else {
                    crate::audio::play_spatial(
                        &mut commands,
                        aux.sfx.laser_hit.clone(),
                        pos,
                        0.35,
                        None,
                    );
                }
                commands.entity(e).despawn();
                continue;
            }
        }
        if alive {
            b.life -= dt;
            bolt_tf.translation = np;
        } else {
            commands.entity(e).despawn();
        }
    }
}

/// 生成太空掉落物（发光小立方）。
fn spawn_space_drop(
    commands: &mut Commands,
    mesh: &Handle<Mesh>,
    mat: &Handle<StandardMaterial>,
    pos: Vec3,
    item: &str,
    n: i32,
) {
    if n <= 0 {
        return;
    }
    commands.spawn((
        Mesh3d(mesh.clone()),
        MeshMaterial3d(mat.clone()),
        Transform::from_translation(pos),
        SpaceDrop {
            item: item.to_string(),
            n,
            vel: Vec3::ZERO,
            age: 0.0,
        },
        crate::InGame,
    ));
}

/// 太空掉落物：磁吸飞船拾取（JS 太空拾取）。
pub fn space_drop_system(
    time: Res<Time>,
    mode: Res<FlightMode>,
    mut commands: Commands,
    mut drops: Query<(Entity, &mut SpaceDrop, &mut Transform)>,
    ship: Res<ShipState>,
    mut player: Query<&mut Player>,
    sfx: Res<crate::audio::Sfx>,
) {
    if *mode != FlightMode::Space {
        return;
    }
    let dt = time.delta_secs();
    for (e, mut d, mut tf) in &mut drops {
        d.age += dt;
        if d.age > 180.0 {
            commands.entity(e).despawn();
            continue;
        }
        let dist = tf.translation.distance(ship.pos.as_vec3());
        if dist < 6.5 {
            let dir = (ship.pos.as_vec3() - tf.translation).normalize_or_zero();
            tf.translation += dir * 24.0 * dt;
            if dist < 1.6
                && let Ok(mut p) = player.single_mut()
            {
                let added = p.inv.add_item(&d.item, d.n);
                if added > 0 {
                    d.n -= added;
                    crate::audio::play(&mut commands, sfx.pickup.clone(), 0.5, None);
                }
                if d.n <= 0 {
                    commands.entity(e).despawn();
                }
            }
        } else {
            tf.translation += d.vel * dt;
            d.vel *= (1.0 - dt).max(0.0);
        }
    }
}

fn random_cruise_target(game: &SpaceGame, rng: &mut crate::rng::Rng) -> Vec3 {
    let planet = &game.galaxy.planets[((rng.next() * game.galaxy.planets.len() as f32) as usize)
        .min(game.galaxy.planets.len() - 1)];
    let angle = rng.next() * std::f32::consts::TAU;
    let elevation = (rng.next() - 0.5) * 0.7;
    let radius = planet.radius + 220.0 + rng.next() * 300.0;
    Vec3::from(planet.pos)
        + Vec3::new(
            angle.cos() * elevation.cos(),
            elevation.sin(),
            angle.sin() * elevation.cos(),
        ) * radius
}

fn move_visitor(transform: &mut Transform, target: Vec3, speed: f32, dt: f32) -> bool {
    let offset = target - transform.translation;
    let distance = offset.length();
    if distance < (speed * dt * 2.0).max(2.0) {
        transform.translation = target;
        return true;
    }
    let direction = offset / distance;
    transform.translation += direction * (speed * dt).min(distance);
    transform.look_to(direction, Vec3::Y);
    false
}

/// Feedback handles used by space actors (kept as one SystemParam because the
/// visitor system already sits at Bevy's parameter limit).
#[derive(bevy::ecs::system::SystemParam)]
pub struct SpaceFeedback<'w> {
    pub feel: ResMut<'w, crate::camera_fx::CameraFeel>,
    pub screen: ResMut<'w, crate::screen_fx::ScreenFx>,
}

/// Visitor traffic: cruise between planets, claim one of three non-player
/// hangar pads, fly the full approach, park, and later depart.
#[allow(clippy::too_many_arguments)]
pub fn visitor_system(
    time: Res<Time>,
    mode: Res<FlightMode>,
    mut commands: Commands,
    game: Res<SpaceGame>,
    defense: Res<crate::station::StationDefense>,
    ship: Res<ShipState>,
    mut big_ev: MessageWriter<BigMessageEvent>,
    mut respawn: ResMut<VisitorRespawn>,
    mut traffic: ResMut<VisitorTraffic>,
    mut visitors: Query<(Entity, &mut VisitorShip, &mut Transform)>,
) {
    if !matches!(*mode, FlightMode::Space | FlightMode::Station) {
        return;
    }
    let dt = time.delta_secs();
    for pad in &mut traffic.pads {
        if pad.is_some_and(|entity| visitors.get(entity).is_err()) {
            *pad = None;
        }
    }
    let count = visitors.iter().count();
    if count >= 5 {
        respawn.initial_fill_done = true;
    } else {
        respawn.t -= dt;
        if respawn.t <= 0.0 {
            let mut rng = crate::rng::Rng::new(
                (time.elapsed_secs() * 1000.0) as u32 ^ (count as u32).wrapping_mul(7919) ^ 0x5EED,
            );
            let planet =
                &game.galaxy.planets[game.current_planet.min(game.galaxy.planets.len() - 1)];
            let angle = rng.next() * std::f32::consts::TAU;
            let elevation = (rng.next() - 0.5) * 0.8;
            let radius = planet.radius + 220.0 + rng.next() * 300.0;
            let position = Vec3::from(planet.pos)
                + Vec3::new(
                    angle.cos() * elevation.cos(),
                    elevation.sin(),
                    angle.sin() * elevation.cos(),
                ) * radius;
            let cls = crate::data::roll_ship_class(rng.next());
            let model = data::SHIP_MODEL_NAMES[count % data::SHIP_MODEL_NAMES.len()].0;
            let entity = commands
                .spawn((
                    Transform::from_translation(position)
                        .with_rotation(Quat::from_rotation_y(angle)),
                    Visibility::Inherited,
                    ship_mesh::TrafficVisual::new(model, cls.key),
                    crate::InGame,
                ))
                .id();
            let target = random_cruise_target(&game, &mut rng);
            let hostile = game.galaxy.seed != data::HOME_GALAXY_SEED && rng.next() < 0.32;
            commands.entity(entity).insert(VisitorShip {
                cls: cls.key,
                hp: vis_hp(cls.key),
                hp_max: vis_hp(cls.key),
                target,
                speed: 30.0 + rng.next() * 20.0,
                phase: VisitorPhase::Cruise,
                path: Vec::new(),
                path_index: 0,
                pad: None,
                timer: 8.0 + rng.next() * 20.0,
                hostile,
                fire_cd: 1.0 + rng.next() * 2.0,
            });
            if hostile {
                big_ev.write(BigMessageEvent {
                    title: "⚠ 敌对信号".into(),
                    sub: format!("{} 级掠夺者进入当前行星轨道", cls.key),
                    dur: 3.0,
                });
            }
            if count + 1 >= 5 {
                respawn.initial_fill_done = true;
            }
            respawn.t = if respawn.initial_fill_done {
                35.0 + rng.next() * 30.0
            } else {
                0.15
            };
        }
    }

    let station = Vec3::from(game.galaxy.station);
    let seed = game.galaxy.seed;
    for (entity, mut visitor, mut transform) in &mut visitors {
        let before = transform.translation;
        let pursue = visitor.hostile && *mode == FlightMode::Space && !defense.active();
        if pursue {
            if let Some(pad) = visitor.pad.take() {
                traffic.pads[pad] = None;
            }
            visitor.phase = VisitorPhase::Cruise;
            visitor.path.clear();
            visitor.target = ship.pos.as_vec3();
        }
        match visitor.phase {
            VisitorPhase::Cruise if pursue => {
                intercept::pursue(
                    &mut transform,
                    visitor.target,
                    entity.index().index(),
                    visitor.speed,
                    dt,
                );
                crate::station::resolve_station_collision(
                    &mut transform.translation,
                    station,
                    false,
                    seed,
                );
            }
            VisitorPhase::Cruise => {
                visitor.timer -= dt;
                let target = visitor.target;
                let speed = visitor.speed;
                if move_visitor(&mut transform, target, speed, dt) {
                    let mut rng = crate::rng::Rng::new(
                        entity.index().index().wrapping_mul(31)
                            ^ (time.elapsed_secs() * 100.0) as u32,
                    );
                    visitor.target = random_cruise_target(&game, &mut rng);
                }
                if visitor.timer <= 0.0 && !defense.active() && !visitor.hostile {
                    let free = traffic.pads.iter().position(Option::is_none);
                    let mut rng = crate::rng::Rng::new(
                        entity.index().index().wrapping_mul(97)
                            ^ (time.elapsed_secs() * 10.0) as u32,
                    );
                    if let Some(pad) = free.filter(|_| rng.next() < 0.65) {
                        traffic.pads[pad] = Some(entity);
                        visitor.pad = Some(pad);
                        let rest = crate::station::visitor_pad_world(station, pad, 3.0, seed);
                        visitor.path = vec![rest + Vec3::Y * 22.0, rest + Vec3::Y * 4.0, rest];
                        visitor.path_index = 0;
                        visitor.phase = VisitorPhase::DockIn;
                    } else {
                        visitor.timer = 12.0 + rng.next() * 18.0;
                    }
                }
            }
            VisitorPhase::DockIn => {
                let target = visitor.path[visitor.path_index];
                let speed = if visitor.path_index + 1 == visitor.path.len() {
                    7.0
                } else {
                    24.0
                };
                if move_visitor(&mut transform, target, speed, dt) {
                    visitor.path_index += 1;
                    if visitor.path_index >= visitor.path.len() {
                        visitor.phase = VisitorPhase::Parked;
                        visitor.timer =
                            30.0 + (entity.index().index().wrapping_mul(17) % 40) as f32;
                    }
                }
            }
            VisitorPhase::Parked => {
                visitor.timer -= dt;
                transform.rotation = transform.rotation.slerp(
                    Quat::from_rotation_y(std::f32::consts::PI),
                    (dt * 2.0).min(1.0),
                );
                if visitor.timer <= 0.0 {
                    let pad = visitor.pad.unwrap_or(0);
                    let rest = crate::station::visitor_pad_world(station, pad, 3.0, seed);
                    visitor.path =
                        vec![rest + Vec3::Y * 22.0, station + Vec3::new(0.0, 60.0, 220.0)];
                    visitor.path_index = 0;
                    visitor.phase = VisitorPhase::DockOut;
                }
            }
            VisitorPhase::DockOut => {
                let target = visitor.path[visitor.path_index];
                let speed = if visitor.path_index == 0 { 8.0 } else { 26.0 };
                if move_visitor(&mut transform, target, speed, dt) {
                    visitor.path_index += 1;
                    if visitor.path_index >= visitor.path.len() {
                        if let Some(pad) = visitor.pad.take() {
                            traffic.pads[pad] = None;
                        }
                        let mut rng = crate::rng::Rng::new(
                            entity.index().index().wrapping_mul(193)
                                ^ (time.elapsed_secs() * 10.0) as u32,
                        );
                        visitor.target = random_cruise_target(&game, &mut rng);
                        visitor.timer = 18.0 + rng.next() * 30.0;
                        visitor.path.clear();
                        visitor.path_index = 0;
                        visitor.phase = VisitorPhase::Cruise;
                    }
                }
            }
        }
        if *mode == FlightMode::Space
            && visitor.phase == VisitorPhase::Cruise
            && let Some(hit) = hull::traffic_hit(
                before.as_dvec3(),
                transform.translation.as_dvec3(),
                ship.pos,
            )
        {
            transform.translation = hit.as_vec3();
            if !visitor.hostile {
                visitor.timer = 0.;
            }
        }
    }
}

// ---------- 曲速 ----------

#[derive(Resource, Default)]
pub struct WarpAnim {
    pub active: bool,
    pub t: f32,
    pub seed: u32,
    pub yaw: f32,
    pub pitch: f32,
    pub v0: f32,
}

pub const WARP_LAUNCH: f32 = 6.7;
pub const WARP_RIDE: f32 = 9.0;

/// 曲速抵达事件（重建太空场景 + 切换星系在 warp_system 内完成后由本事件触发场景重建）。
#[derive(Message)]
pub struct WarpArriveEvent;

/// 需要切换星球世界（无缝再入着陆时触发）。
#[derive(Message)]
pub struct LandPlanetEvent {
    pub pid: usize,
    /// False after a cross-galaxy warp: the still-loaded voxel world belongs
    /// to the galaxy that was already archived at warp completion.
    pub archive_current: bool,
}

// ---------- 邻域星系 ----------

pub fn neighbor_seeds(cur: u32) -> Vec<u32> {
    let mut rnd = crate::rng::Rng::new(cur ^ 0x9E37_79B9);
    let mut arr: Vec<u32> = Vec::new();
    for _ in 0..55 {
        arr.push((rnd.next() * 1e9) as u32);
    }
    if cur != data::HOME_GALAXY_SEED {
        arr.push(data::HOME_GALAXY_SEED);
    }
    arr
}

/// 星系精灵方向（种子确定性）。
pub fn galaxy_dir(seed: u32) -> Vec3 {
    let mut rnd = crate::rng::Rng::new(seed);
    let theta = rnd.next() * std::f32::consts::PI * 2.0;
    let elev = (rnd.next() - 0.5) * 1.1;
    Vec3::new(
        elev.cos() * theta.cos(),
        elev.sin(),
        elev.cos() * theta.sin(),
    )
}

// ---------- 颜色/材质辅助 ----------

pub fn parse_hex(hex: &str) -> Option<Color> {
    let h = hex.trim_start_matches('#');
    if h.len() != 6 {
        return None;
    }
    let v = u32::from_str_radix(h, 16).ok()?;
    Some(Color::srgb_u8((v >> 16) as u8, (v >> 8) as u8, v as u8))
}

// ---------- 场景构建 ----------

/// 构建太空场景（恒星/星球/星空/小行星/空间站）。
#[allow(clippy::too_many_arguments)]
pub fn spawn_space_scene(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    mats: &mut Assets<StandardMaterial>,
    galaxy: &Galaxy,
    earth_medium: Handle<ScatteringMedium>,
    sky: &mut starfield::SkyMesh,
) -> SpaceScene {
    starfield::spawn(commands, meshes, mats, galaxy.seed, sky);
    // 太阳方向光。可见太阳盘与大气散射由 Bevy 的 Atmosphere + SunDisk
    // 管线渲染，不再使用旧的球体和透明光晕网格。
    let sun_dir = SUN_POS.normalize();
    let dir_light = commands
        .spawn((
            DirectionalLight {
                color: Color::srgb(1.0, 0.95, 0.82),
                illuminance: lux::RAW_SUNLIGHT * DIRECT_SUNLIGHT_BOOST,
                shadow_maps_enabled: true,
                contact_shadows_enabled: true,
                shadow_depth_bias: 0.005,
                shadow_normal_bias: 0.25,
                ..default()
            },
            SunDisk {
                intensity: 18.0,
                ..SunDisk::EARTH
            },
            Transform::from_rotation(Quat::from_rotation_arc(Vec3::NEG_Z, -sun_dir)),
            crate::InGame,
        ))
        .id();
    // 星球群
    let mut planets = Vec::new();
    for pd in &galaxy.planets {
        let root = commands
            .spawn((
                Transform::from_translation(Vec3::from(pd.pos)),
                crate::InGame,
            ))
            .id();
        let atmo = commands
            .spawn((
                Atmosphere {
                    inner_radius: pd.radius,
                    outer_radius: pd.radius
                        * (1.0
                            + crate::planet_scale::PLANET_SCALE.atmosphere_top
                                / crate::planet_scale::PLANET_SCALE.local_planet_radius),
                    ground_albedo: Vec3::splat(0.3),
                    medium: earth_medium.clone(),
                },
                Transform::IDENTITY,
                crate::InGame,
            ))
            .id();
        commands.entity(root).add_child(atmo);
        planets.push(PlanetVis {
            def: pd.clone(),
            entity: root,
            atmo: Some(atmo),
        });
    }
    // 空间站
    let station = crate::station::spawn_station_model(
        commands,
        meshes,
        mats,
        Vec3::from(galaxy.station),
        galaxy.seed,
    );
    // 保留家园原有分布，其他星系按种子变化。补员继续同一随机序列，
    // 不按整秒重新播种，避免同一秒内补出的陨石重叠。
    let mut asteroid_rng = crate::rng::Rng::new(0xA57E ^ galaxy.seed ^ data::HOME_GALAXY_SEED);
    let asteroid_model = rocks::RockLibrary::new(meshes, mats, galaxy.seed);
    for _ in 0..INITIAL_ASTEROIDS {
        spawn_asteroid(commands, &asteroid_model, &mut asteroid_rng, None);
    }
    SpaceScene {
        planets,
        station_pos: Vec3::from(galaxy.station),
        station,
        asteroid_model,
        asteroid_rng,
        dir_light,
        galaxy_seed: galaxy.seed,
    }
}

const INITIAL_ASTEROIDS: usize = 26;
const MIN_ASTEROIDS: usize = 8;

fn spawn_asteroid(
    commands: &mut Commands,
    model: &rocks::RockLibrary,
    rng: &mut crate::rng::Rng,
    replenish_around: Option<Vec3>,
) {
    let angle = rng.next() * std::f32::consts::TAU;
    let distance = if replenish_around.is_some() {
        rng.range_f(900.0, 2900.0)
    } else {
        rng.range_f(500.0, 3100.0)
    };
    let offset = Vec3::new(
        angle.cos() * distance,
        rng.range_f(-800.0, 800.0),
        angle.sin() * distance,
    );
    let scale = rng.range_f(3.0, 17.0);
    commands.spawn((
        model.parts(angle),
        Transform::from_translation(replenish_around.unwrap_or_default() + offset)
            .with_scale(Vec3::new(scale, scale * 0.7, scale * 0.9)),
        Asteroid {
            spin: Vec3::new(rng.range_f(-0.2, 0.2), rng.range_f(-0.2, 0.2), 0.0),
        },
        crate::InGame,
    ));
}

/// 在弹体命中并提交 despawn 后，按实际存活数一次补足缺额。
pub fn asteroid_spin_system(
    time: Res<Time>,
    mut q: Query<(&Asteroid, &mut Transform)>,
    scene: Option<ResMut<SpaceScene>>,
    ship: Res<ShipState>,
    mut commands: Commands,
) {
    let Some(mut scene) = scene else { return };
    let dt = time.delta_secs();
    let mut alive = 0;
    for (a, mut tf) in &mut q {
        alive += 1;
        tf.rotate(Quat::from_scaled_axis(a.spin * dt));
    }
    for _ in alive..MIN_ASTEROIDS {
        let scene = &mut *scene;
        spawn_asteroid(
            &mut commands,
            &scene.asteroid_model,
            &mut scene.asteroid_rng,
            Some(ship.pos.as_vec3()),
        );
    }
}

// ---------- 输入 ----------

pub fn space_input_system(
    ship: Res<ShipState>,
    mouse: Res<AccumulatedMouseMotion>,
    mouse_btn: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    mut input: ResMut<SpaceInput>,
    mode: Res<FlightMode>,
    ui: Res<UiState>,
    focus: crate::ui::InputFocus,
) {
    let flight = mode.flight_input() && ship.deck.is_none();
    if focus.blocked(&ui) || !flight {
        input.clear();
        return;
    }
    // 右键自由视角：鼠标只驱动镜头（ShipCam），不触发飞船偏航/俯仰
    let delta = if mouse_btn.pressed(MouseButton::Right) {
        Vec2::ZERO
    } else {
        mouse.delta
    };
    if delta.x.abs() < 200.0 && delta.y.abs() < 200.0 {
        input.mouse_dx += delta.x;
        input.mouse_dy += delta.y;
    }
    input.lift = (keys.pressed(KeyCode::Space) as i8
        - (keys.pressed(KeyCode::ControlLeft) || keys.pressed(KeyCode::ControlRight)) as i8)
        as f32;
    input.thrust = keys.pressed(KeyCode::KeyW);
    input.brake = keys.pressed(KeyCode::KeyS);
    input.boost = keys.pressed(KeyCode::ShiftLeft) || keys.pressed(KeyCode::ShiftRight);
    input.roll_left = keys.pressed(KeyCode::KeyA);
    input.roll_right = keys.pressed(KeyCode::KeyD);
    input.pulse = keys.pressed(KeyCode::KeyJ);
}

// ---------- 地面：登船 / 下船 ----------

fn ship_recall_target(world: &VoxelWorld, player: &Player) -> Option<DVec3> {
    let forward = player.forward().normalize_or_zero();
    let right = Vec3::new(-forward.z, 0.0, forward.x);
    let diagonal_a = (forward + right).normalize_or_zero();
    let diagonal_b = (forward - right).normalize_or_zero();
    let directions = [
        forward,
        -forward,
        right,
        -right,
        diagonal_a,
        -diagonal_a,
        diagonal_b,
        -diagonal_b,
    ];
    for radius in [8.0, 10.0, 12.0, 14.0] {
        for direction in directions {
            let candidate = player.pos + direction.as_dvec3() * radius;
            let x = candidate.x.floor() as i32;
            let z = candidate.z.floor() as i32;
            let Some(_) = world.creature_ground_at(x, z) else {
                continue;
            };
            let pos = DVec3::new(
                x as f64 + 0.5,
                parked_y_at(world, x as f64 + 0.5, z as f64 + 0.5),
                z as f64 + 0.5,
            );
            if pos.xz().distance(player.pos.xz()) >= f64::from(SHIP_BOX[0]) + 2.0 {
                return Some(pos);
            }
        }
    }
    None
}

/// H 键召回地面飞船。只有在玩家仍处于飞船的有效通信距离内才允许召回，
/// 召回过程用一条抛物线飞行轨迹把船送到玩家附近的安全地面。
pub fn ship_recall_system(
    keys: Res<ButtonInput<KeyCode>>,
    mode: Res<FlightMode>,
    ui: Res<UiState>,
    focus: crate::ui::InputFocus,
    world: Option<Res<VoxelWorld>>,
    mut player: Query<&mut Player>,
    mut game: ResMut<SpaceGame>,
    mut ship: ResMut<ShipState>,
    mut recall: ResMut<ShipRecall>,
) {
    if *mode != FlightMode::Planet
        || focus.blocked(&ui)
        || !keys.just_pressed(KeyCode::KeyH)
        || recall.active
    {
        return;
    }
    let Some(world) = world else { return };
    let Ok(mut player) = player.single_mut() else {
        return;
    };
    if player.dead {
        return;
    }
    let local = crate::cube::relative(player.pos, game.ship_pos).0;
    let distance = player.pos.distance(local);
    if distance > f64::from(SHIP_RECALL_MAX_DISTANCE) {
        player.toast(format!(
            "距离飞船过远（{distance:.0}/{SHIP_RECALL_MAX_DISTANCE:.0}），无法召回"
        ));
        return;
    }
    let Some(target) = ship_recall_target(&world, &player) else {
        player.toast("附近没有安全的飞船降落位置".to_string());
        return;
    };
    let from = DVec3::new(
        local.x,
        local.y.max(parked_y_at(&world, local.x, local.z)),
        local.z,
    );
    recall.from = from;
    recall.to = target;
    recall.apex_y = from.y.max(target.y) + 12.0;
    recall.t = 0.0;
    recall.active = true;
    game.ship_pos = from;
    ship.pos = from;
    ship.speed = 0.0;
    ship.pulsing = false;
    ship.yaw = player.yaw;
    ship.board_yaw = player.yaw;
    ship.pitch = 0.0;
    ship.roll = 0.0;
    ship.cam_roll = 0.0;
    ship.vis_bank = 0.0;
    player.toast("飞船正在飞来……".to_string());
}

#[allow(clippy::too_many_arguments)]
pub fn ship_interact_system(
    asset: Res<ShipAsset>,
    world: Res<VoxelWorld>,
    recall: Option<Res<ShipRecall>>,
    mut keys: ResMut<ButtonInput<KeyCode>>,
    mut next_mode: ResMut<FlightMode>,
    mut player: Query<&mut Player>,
    mut ship_state: ResMut<ShipState>,
    game: Res<SpaceGame>,
    mut quests: ResMut<crate::quests::Quests>,
    mut flag_ev: MessageWriter<FlagEvent>,
    mut big_ev: MessageWriter<BigMessageEvent>,
    ui: Res<UiState>,
    focus: crate::ui::InputFocus,
    mut commands: Commands,
    sfx: Res<crate::audio::Sfx>,
) {
    if *next_mode != FlightMode::Planet {
        return;
    }
    if !keys.just_pressed(KeyCode::KeyE) || focus.blocked(&ui) {
        return;
    }
    let Ok(mut p) = player.single_mut() else {
        return;
    };
    if p.dead {
        return;
    }
    let ship = crate::cube::relative(p.pos, game.ship_pos).0;
    let dx = p.pos.x - ship.x;
    let dy = p.pos.y - ship.y;
    let dz = p.pos.z - ship.z;
    if recall.is_some_and(|r| r.active) {
        return;
    }
    let ready = p.creative() || quests.flags.get("shipRepaired").copied().unwrap_or(false);
    let stern = ready && at_stern(&p, game.ship_pos, ship_state.yaw);
    if !stern && dx * dx + dy * dy + dz * dz > 20.25 {
        return;
    }
    if !hull::clear_path(&world, p.eye64(), ship) {
        p.toast("通往驾驶舱的路径被挡住了");
        return;
    }
    if !quests.flags.get("checkedShip").copied().unwrap_or(false) {
        quests.flags.insert("checkedShip".into(), true);
        flag_ev.write(FlagEvent {
            flag: "checkedShip".into(),
        });
    }
    if ready && !stern {
        p.toast("请绕到船尾，在两个推进器之间对准气闸登船");
        return;
    }
    if !ready {
        if quests.idx >= 6 && p.inv.count_item("iron") >= 10 && p.inv.count_item("carbon") >= 20 {
            p.inv.remove_item("iron", 10);
            p.inv.remove_item("carbon", 20);
            quests.flags.insert("shipRepaired".into(), true);
            flag_ev.write(FlagEvent {
                flag: "shipRepaired".into(),
            });
            big_ev.write(BigMessageEvent {
                title: "推进器修复完毕".into(),
                sub: "船尾 E 开门 → 沿舷梯走进船舱 → E 入座 → G 启动 → W 起飞（需燃料）".into(),
                dur: 3.0,
            });
            crate::audio::play(&mut commands, sfx.craft.clone(), 0.6, None);
        } else {
            big_ev.write(BigMessageEvent {
                title: "飞船受损".into(),
                sub: "修复需要：铁锭×10 + 碳×20（完成前期任务解锁冶炼）".into(),
                dur: 3.2,
            });
            crate::audio::play(&mut commands, sfx.error.clone(), 0.5, None);
        }
        return;
    }
    board_ship(
        ship_mesh::Bay::new(&asset.data),
        &mut next_mode,
        &mut p,
        &mut ship_state,
        &game,
        &mut commands,
        &sfx,
    );
    // 同上：清掉本帧的 E，避免链内 seated_system 同帧立即下船
    keys.clear_just_pressed(KeyCode::KeyE);
}

fn board_ship(
    bay: ship_mesh::Bay,
    next_mode: &mut FlightMode,
    p: &mut Player,
    ship_state: &mut ShipState,
    game: &SpaceGame,
    commands: &mut Commands,
    sfx: &crate::audio::Sfx,
) {
    *next_mode = FlightMode::Seated;
    ship_state.seated_t = 0.0;
    ship_state.board_yaw = ship_state.yaw;
    ship_state.pos = game.ship_pos;
    let (entry, walker) = cabin::Boarding::start(p, ship_state, bay);
    ship_state.deck = Some(walker);
    ship_state.boarding = Some(entry);
    p.vel = Vec3::ZERO;
    p.mining = None;
    // Ground movement stops running in the cockpit, so it cannot stop a
    // jetpack sound that was active when the player boarded.
    if let Some(entity) = p.jet_entity.take() {
        commands.entity(entity).despawn();
    }
    crate::audio::play(commands, sfx.click.clone(), 0.5, None);
}

/// 停泊时 E 操作附近的座椅或舱门，只有入座后才能点火。
#[allow(clippy::too_many_arguments)]
pub fn seated_system(
    asset: Option<Res<ShipAsset>>,
    keys: Res<ButtonInput<KeyCode>>,
    mut next_mode: ResMut<FlightMode>,
    mut player: Query<&mut Player>,
    mut ship_state: ResMut<ShipState>,
    mut game: ResMut<SpaceGame>,
    mut flag_ev: MessageWriter<FlagEvent>,
    mut big_ev: MessageWriter<BigMessageEvent>,
    ui: Res<UiState>,
    focus: crate::ui::InputFocus,
    world: Res<VoxelWorld>,
    mut commands: Commands,
    sfx: Res<crate::audio::Sfx>,
) {
    if *next_mode != FlightMode::Seated {
        return;
    }
    if focus.blocked(&ui) {
        return;
    }
    let Ok(mut p) = player.single_mut() else {
        return;
    };
    if let Some(trip) = ship_state.boarding {
        if trip.closing && ship_state.seated_t <= 0. {
            ship_state.boarding = None;
            if trip.leaving {
                let walker = ship_state.deck.take().unwrap();
                *next_mode = FlightMode::Planet;
                ship_state.engine_on = false;
                p.pos = trip.site;
                p.vel = Vec3::ZERO;
                let turn = crate::cube::cross(&mut p.pos);
                p.yaw = ship_state.board_yaw + walker.yaw + crate::cube::yaw(turn);
                p.pitch = walker.pitch;
            } else {
                p.pos = game.ship_pos;
            }
            crate::audio::play(&mut commands, sfx.click.clone(), 0.46, Some(0.75));
        }
        return;
    }
    if keys.just_pressed(KeyCode::KeyE) {
        let Some(w) = ship_state.deck.as_mut() else {
            ship_state.deck = Some(deck::Walker::rise());
            return;
        };
        if w.busy() {
            return;
        }
        if w.near_chair() {
            w.sit();
            return;
        }
        if !w.at_exit() {
            p.toast("靠近驾驶座入座，或走到后舱气闸开门");
            return;
        }
        let Some(site) = asset
            .as_deref()
            .and_then(|a| hull::exit_site(&ship_state, a, &world))
        else {
            p.toast("舱外没有安全落脚点，请移动飞船");
            return;
        };
        if let Some(w) = ship_state.deck {
            ship_state.boarding = Some(cabin::Boarding::exit(site, &ship_state, w));
            ship_state.seated_t = 0.;
            crate::audio::play(&mut commands, sfx.click.clone(), 0.45, None);
        }
        return;
    }
    if ship_state.deck.is_some() {
        return;
    }
    if keys.just_pressed(KeyCode::KeyG) {
        ship_state.engine_on = !ship_state.engine_on;
        crate::audio::play(&mut commands, sfx.click.clone(), 0.45, None);
        return;
    }
    if keys.just_pressed(KeyCode::KeyW) {
        if !ship_state.engine_on {
            p.toast("先按 G 启动主引擎");
            return;
        }
        attempt_takeoff(
            &mut next_mode,
            &mut p,
            &mut ship_state,
            &mut game,
            &mut flag_ev,
            &mut big_ev,
            &world,
            &mut commands,
            &sfx,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn attempt_takeoff(
    next_mode: &mut FlightMode,
    p: &mut Player,
    ship_state: &mut ShipState,
    game: &mut SpaceGame,
    flag_ev: &mut MessageWriter<FlagEvent>,
    big_ev: &mut MessageWriter<BigMessageEvent>,
    world: &VoxelWorld,
    commands: &mut Commands,
    sfx: &crate::audio::Sfx,
) {
    if p.creative() {
        launch(next_mode, ship_state, game, flag_ev, world, commands, sfx);
        return;
    }
    let on_pad = data::block_by_id(world.get(
        game.ship_pos.x.floor() as i32,
        (game.ship_pos.y - f64::from(SHIP_BOX[1])).round() as i32 - 1,
        game.ship_pos.z.floor() as i32,
    ))
    .key == "launchpad";
    if game.fuel_loaded < 1 && !on_pad {
        if p.inv.count_item("fuel") > 0 {
            p.inv.remove_item("fuel", 1);
            game.fuel_loaded = 1;
            crate::audio::play(commands, sfx.pickup.clone(), 0.5, None);
            big_ev.write(BigMessageEvent {
                title: "燃料已加注".into(),
                sub: "再次按 W 起飞".into(),
                dur: 2.0,
            });
            return;
        }
        crate::audio::play(commands, sfx.error.clone(), 0.5, None);
        big_ev.write(BigMessageEvent {
            title: "燃料不足".into(),
            sub: "需要发射燃料×1（碳×25+氧×10 合成）或将飞船停在发射平台".into(),
            dur: 3.0,
        });
        return;
    }
    launch(next_mode, ship_state, game, flag_ev, world, commands, sfx);
}

fn launch(
    next_mode: &mut FlightMode,
    ship_state: &mut ShipState,
    game: &mut SpaceGame,
    flag_ev: &mut MessageWriter<FlagEvent>,
    world: &VoxelWorld,
    commands: &mut Commands,
    sfx: &crate::audio::Sfx,
) {
    if game.fuel_loaded > 0 {
        game.fuel_loaded -= 1;
    }
    flag_ev.write(FlagEvent {
        flag: "launched".into(),
    });
    start_atmo(false, ship_state, game, world);
    *next_mode = FlightMode::Atmo;
    crate::audio::play(commands, sfx.laser_hit.clone(), 0.7, None);
}

/// 进入大气飞行（from_space: 太空再入）。
pub fn start_atmo(from_space: bool, ship: &mut ShipState, game: &SpaceGame, world: &VoxelWorld) {
    ship.engine_on = true;
    ship.gear_down = false;
    ship.gear_extension = if from_space { 0. } else { 1. };
    if from_space {
        let gy = world.top_at(ship.pos.x.floor() as i32, ship.pos.z.floor() as i32);
        ship.pos.y = f64::from(HANDOFF_Y.max(gy as f32 + 40.0));
        ship.yaw = crate::rng::Rng::new(game.galaxy.seed ^ 0x11).next() * std::f32::consts::TAU;
        ship.pitch = -0.18;
        ship.speed = 24.0;
    } else {
        // 起飞时抬高 1 单位：避免停在地形凹陷/贴地时，起飞瞬间刮地卡住飞不起来
        ship.pos = game.ship_pos + DVec3::Y * 1.0;
        ship.yaw = ship.board_yaw;
        ship.pitch = 0.42;
        ship.speed = 14.0;
    }
    ship.roll = 0.0;
    ship.cam_roll = 0.0;
    ship.vis_bank = 0.0;
    ship.warmed = false;
    ship.presaved = false;
    ship.pitch_lim = 1.2;
    ship.pulsing = false;
    ship.pulse_charge = 0.0;
}

// ---------- 大气层飞行 ----------

fn ship_voxel_collision(ship: &mut ShipState, world: &VoxelWorld, _dt: f32) -> bool {
    let p = ship.pos;
    let half = SHIP_BOX.map(f64::from);
    let x0 = (p.x - half[0]).floor() as i32;
    let x1 = (p.x + half[0]).floor() as i32;
    let y0 = (p.y - half[1]).floor() as i32;
    let y1 = (p.y + half[1]).floor() as i32;
    let z0 = (p.z - half[2]).floor() as i32;
    let z1 = (p.z + half[2]).floor() as i32;
    let mut best: Option<(i32, f64, f64)> = None; // (axis, amt, push)
    let mut hit_below = false;
    for by in y0..=y1 {
        for bz in z0..=z1 {
            for bx in x0..=x1 {
                let d = data::block_by_id(world.get(bx, by, bz));
                if !d.solid || d.liquid || d.cross || d.fancy {
                    continue;
                }
                let top = match d.lowbox {
                    Some(h) => by as f64 + f64::from(h),
                    None => by as f64 + 1.0,
                };
                let pen_x = (p.x + half[0]).min(bx as f64 + 1.0) - (p.x - half[0]).max(bx as f64);
                if pen_x <= 0.0 {
                    continue;
                }
                let pen_y = (p.y + half[1]).min(top) - (p.y - half[1]).max(by as f64);
                if pen_y <= 0.0 {
                    continue;
                }
                let pen_z = (p.z + half[2]).min(bz as f64 + 1.0) - (p.z - half[2]).max(bz as f64);
                if pen_z <= 0.0 {
                    continue;
                }
                let (axis, amt, push) = if pen_x <= pen_y && pen_x <= pen_z {
                    (0, pen_x, if p.x < bx as f64 + 0.5 { -pen_x } else { pen_x })
                } else if pen_y <= pen_z {
                    (
                        1,
                        pen_y,
                        if p.y < by as f64 + (top - by as f64) * 0.5 {
                            -pen_y
                        } else {
                            pen_y
                        },
                    )
                } else {
                    (2, pen_z, if p.z < bz as f64 + 0.5 { -pen_z } else { pen_z })
                };
                if best.map(|b| amt < b.1).unwrap_or(true) {
                    best = Some((axis, amt, push));
                    if axis == 1 && push > 0.0 {
                        hit_below = true;
                    }
                }
            }
        }
    }
    if let Some((axis, _amt, push)) = best {
        let normal = match axis {
            0 => Vec3::new(push.signum() as f32, 0.0, 0.0),
            1 => Vec3::new(0.0, push.signum() as f32, 0.0),
            _ => Vec3::new(0.0, 0.0, push.signum() as f32),
        };
        match axis {
            0 => ship.pos.x += push,
            1 => ship.pos.y += push,
            _ => ship.pos.z += push,
        }
        let fwd = ship_forward(ship.yaw, ship.pitch);
        // A correction without cancelling the component that entered the
        // block produces the classic one-frame forward/backward jitter.  Stop
        // at the contact plane; the pilot can turn away and resume smoothly.
        if fwd.dot(normal) * ship.speed.signum() < -0.05 {
            ship.speed = 0.0;
            if hit_below && ship.pitch < 0.0 {
                ship.pitch = 0.0;
            }
        }
        true
    } else {
        false
    }
}

pub fn ship_forward(yaw: f32, pitch: f32) -> Vec3 {
    Quat::from_euler(EulerRot::YXZ, yaw, pitch, 0.0) * Vec3::NEG_Z
}

/// Transport camera roll and pitch with the surface frame, including the poles.
pub(crate) fn tangent_frame(xz: Vec2) -> Quat {
    crate::cube::frame(xz.as_dvec2())
}

// At full globe opacity no planar geometry should protrude through
// the limb. Resume streaming before the globe starts fading on descent.
pub(crate) fn globe_only(mode: FlightMode, y: f64) -> bool {
    mode == FlightMode::Atmo && y >= f64::from(crate::planet_scale::PLANET_SCALE.sky_space_fade_end)
}
pub(crate) fn suspend_ground(mode: FlightMode, y: f64) -> bool {
    mode == FlightMode::Atmo && y > f64::from(HANDOFF_Y)
}
fn altitude_blend(y: f32) -> f32 {
    crate::planet_scale::smoothstep(
        crate::planet_scale::PLANET_SCALE.cloud_bottom + 200.,
        crate::planet_scale::PLANET_SCALE.sky_space_fade_end,
        y,
    )
}

// The orbital unit is about a hundred surface blocks. Ramp up cruise
// speed with clearance instead of imposing a minimum launch velocity.
fn orbital_limit(pd: &PlanetDef, distance: f32, boost: bool, cruise: f32) -> f32 {
    let scale = voxel_scale(pd);
    let gap = (distance - pd.radius - (EXIT_Y - data::SEA_Y) * scale).max(0.);
    let launch = crate::planet_scale::atmospheric_max_speed(EXIT_Y, boost) * scale;
    let near = launch + gap * if boost { 1.55 } else { 0.87 };
    let mix = crate::planet_scale::smoothstep(pd.radius * 0.25, pd.radius * 0.85, gap);
    near.min(cruise) * (1. - mix) + cruise * mix
}

/// Returns true when a movement segment starts inside or crosses a sphere.
/// Space flight can move farther than the scaled atmosphere shell in one
/// frame, especially while pulsing, so an end-point distance check can tunnel
/// through the entire hand-off band.
#[cfg(test)]
fn segment_intersects_sphere(
    from: impl Into<DVec3>,
    to: impl Into<DVec3>,
    center: impl Into<DVec3>,
    radius: impl Into<f64>,
) -> bool {
    let (from, to, center, radius) = (from.into(), to.into(), center.into(), radius.into());
    entry_fraction(from, to, center, radius).is_some()
}
pub(crate) fn entry_fraction(from: DVec3, to: DVec3, center: DVec3, radius: f64) -> Option<f64> {
    let start = from - center;
    if start.length_squared() <= radius * radius {
        return Some(0.);
    }
    let delta = to - from;
    let a = delta.length_squared();
    if a <= f64::EPSILON {
        return None;
    }
    let b = 2.0 * start.dot(delta);
    let c = start.length_squared() - radius * radius;
    let discriminant = b * b - 4.0 * a * c;
    if discriminant < 0.0 {
        return None;
    }
    let root = discriminant.sqrt();
    let near = (-b - root) / (2.0 * a);
    (0.0..=1.0).contains(&near).then_some(near)
}

/// The fastest pulse step can cross a whole habitat. Bound substeps to
/// the ship radius, and only pay for them in the vicinity of the station.
fn sweep_station(from: Vec3, to: &mut Vec3, station: Vec3, shield: bool, seed: u32) -> bool {
    if !segment_hits_sphere(from, *to, station, 250.) {
        return false;
    }
    let steps = (from.distance(*to) / SHIP_R).ceil().clamp(1., 128.) as u32;
    for step in 1..=steps {
        let mut point = from.lerp(*to, step as f32 / steps as f32);
        if crate::station::resolve_station_collision(&mut point, station, shield, seed) {
            *to = point;
            return true;
        }
    }
    false
}

fn bolt_rotation(dir: Vec3) -> Quat {
    Quat::from_rotation_arc(Vec3::NEG_Z, dir.normalize_or_zero())
}

/// 机体姿态四元数。注意：glam 的 `from_euler(YXZ, a, b, c)` = Ry(a)·Rx(b)·Rz(c)，
/// 第一个参数绕 Y（偏航）、第二个绕 X（俯仰）——与 three.js Euler(pitch,yaw,roll,'YXZ')
/// 的参数含义相反，因此这里必须传 (yaw, pitch, roll) 才能得到 Ry(yaw)·Rx(pitch)·Rz(roll)。
pub fn ship_quat(yaw: f32, pitch: f32, roll: f32) -> Quat {
    Quat::from_euler(EulerRot::YXZ, yaw, pitch, roll)
}

/// NMS 式姿态积分（与 JS `Space.update` / `updateAtmo` 同口径）：
/// 鼠标俯仰/偏航与 A/D 滚转合成到机体本地轴（`q * dq`，delta 作用于机体局部坐标）。
/// 输入当前 (yaw, pitch, roll) 与增量 (d_yaw, d_pitch, d_roll)，返回新的 (pitch, yaw, roll)。
pub fn integrate_attitude(
    yaw: f32,
    pitch: f32,
    roll: f32,
    d_yaw: f32,
    d_pitch: f32,
    d_roll: f32,
) -> (f32, f32, f32) {
    // Avoid numerical steering (and Euler ambiguity at the poles) in free flight.
    if d_yaw == 0. && d_pitch == 0. && d_roll == 0. {
        return (pitch, yaw, roll);
    }
    let q = ship_quat(yaw, pitch, roll);
    let dq = Quat::from_euler(EulerRot::YXZ, d_yaw, d_pitch, d_roll);
    let nq = (q * dq).normalize();
    // to_euler(YXZ) 返回 (yaw, pitch, roll)（与 from_euler 参数顺序一致）
    let (ny, np, nr) = nq.to_euler(EulerRot::YXZ);
    (np, ny, nr)
}

// The same extension drives the visual struts and the touchdown interlock.
fn atmo_controls(
    keys: Res<ButtonInput<KeyCode>>,
    mode: Res<FlightMode>,
    mut ship: ResMut<ShipState>,
    ui: Res<UiState>,
    focus: crate::ui::InputFocus,
    time: Res<Time>,
    mut commands: Commands,
    sfx: Res<crate::audio::Sfx>,
) {
    if *mode != FlightMode::Atmo {
        return;
    }
    if ship.deck.is_none() && !focus.blocked(&ui) {
        if keys.just_pressed(KeyCode::KeyG) {
            ship.engine_on = !ship.engine_on;
            crate::audio::play(&mut commands, sfx.click.clone(), 0.45, None);
        }
        if keys.just_pressed(KeyCode::KeyU) {
            ship.gear_down = !ship.gear_down;
            crate::audio::play(&mut commands, sfx.click.clone(), 0.5, Some(0.75));
        }
    }
    let step = time.delta_secs() / 0.68;
    ship.gear_extension =
        (ship.gear_extension + if ship.gear_down { step } else { -step }).clamp(0., 1.);
}

// Resolve the swept bottom face before the generic minimum-penetration
// solver. At a tile edge its shortest axis can be sideways even for a
// perfectly vertical approach. Each flight substep crosses at most one layer.
fn floor_contact(pos: DVec3, next: DVec3, world: &VoxelWorld) -> Option<f64> {
    let [hx, hy, hz] = SHIP_BOX.map(f64::from);
    let plane = (pos.y - hy).floor();
    if next.y >= pos.y || next.y - hy > plane {
        return None;
    }
    let y = plane as i32 - 1;
    if !(0..data::WORLD_H).contains(&y) {
        return None;
    }
    for x in (next.x - hx).floor() as i32..(next.x + hx).ceil() as i32 {
        for z in (next.z - hz).floor() as i32..(next.z + hz).ceil() as i32 {
            let block = data::block_by_id(world.get(x, y, z));
            if block.liquid
                || (block.solid
                    && !block.cross
                    && !block.fancy
                    && (block.lowbox.is_none() || block.key == "launchpad"))
            {
                return Some(plane + hy);
            }
        }
    }
    None
}

// Test a downward crossing of the actual support plane. Never choose a
// destination from altitude or snap the ship sideways to a nearby site.
fn touchdown_y(ship: &ShipState, world: &VoxelWorld, next: DVec3) -> Option<f64> {
    if !ship.engine_on
        || !ship.gear_down
        || ship.gear_extension < 1.
        || ship.deck.is_some()
        || ship.speed.abs() > 3.
        || ship.pitch.abs() > 0.24
        || ship.cam_roll.abs() > 0.24
        || next.y >= ship.pos.y
    {
        return None;
    }
    let feet = ship.pos.y - f64::from(SHIP_BOX[1]);
    let plane = feet.floor();
    if next.y - f64::from(SHIP_BOX[1]) > plane {
        return None;
    }
    let floor = plane as i32 - 1;
    landing_site_at(next, ship.yaw, world, floor).then_some(f64::from(parked_ship_y(floor)))
}

/// HUD prediction at the present horizontal position. The physics substep
/// uses the same checks at its destination, including any forward drift.
pub(crate) fn landing_site_clear(ship: &ShipState, world: &VoxelWorld, floor: i32) -> bool {
    landing_site_at(ship.pos, ship.yaw, world, floor)
}

fn landing_site_at(center: DVec3, yaw: f32, world: &VoxelWorld, floor: i32) -> bool {
    if !(0..data::WORLD_H).contains(&floor) {
        return false;
    }
    let x = center.x.floor() as i32;
    let z = center.z.floor() as i32;
    let ground = data::block_by_id(world.get(x, floor, z));
    if !ground.solid || ground.liquid || data::is_tree(ground.id) || world.top_at(x, z) != floor {
        return false;
    }
    // The launch pad is a dedicated support surface even when raised.
    if ground.key != "launchpad" {
        let q = Quat::from_rotation_y(yaw);
        for side in [-1., 1.] {
            for end in [-1.12, 1.06] {
                let foot = center + (q * Vec3::new(1.11 * side, 0., end)).as_dvec3();
                let (x, z) = (foot.x.floor() as i32, foot.z.floor() as i32);
                let support = world.top_at(x, z);
                let block = data::block_by_id(world.get(x, support, z));
                if !(floor - 1..=floor).contains(&support)
                    || !block.solid
                    || block.liquid
                    || data::is_tree(block.id)
                {
                    return false;
                }
            }
        }
    }
    parked_y_at(world, center.x, center.z) <= f64::from(parked_ship_y(floor))
}

fn settle(ship: &mut ShipState, game: &mut SpaceGame, mode: &mut FlightMode) {
    ship.speed = 0.;
    ship.pitch = 0.;
    ship.roll = 0.;
    ship.cam_roll = 0.;
    ship.vis_bank = 0.;
    ship.board_yaw = ship.yaw;
    ship.seated_t = 0.;
    game.ship_pos = ship.pos;
    game.landed_planet = game.current_planet as i32;
    *mode = FlightMode::Seated;
}

#[allow(clippy::too_many_arguments)]
pub fn atmo_system(
    clock: Option<Res<crate::daynight::DayTime>>,
    time: Res<Time>,
    mut next_mode: ResMut<FlightMode>,
    mut ship: ResMut<ShipState>,
    mut input: ResMut<SpaceInput>,
    mut game: ResMut<SpaceGame>,
    mut ship_fx: crate::particles::ParticleSystem,
    mut big_ev: MessageWriter<BigMessageEvent>,
    world: Option<Res<VoxelWorld>>,
    settings: Res<save::Settings>,
    mut player: Query<&mut Player>,
    mut flight_cam: ResMut<FlightCamera>,
    cam: Res<ShipCam>,
    mut commands: Commands,
    sfx: Res<crate::audio::Sfx>,
) {
    if *next_mode != FlightMode::Atmo {
        return;
    }
    let dt = time.delta_secs();
    let Some(world) = world else { return };
    handling::steer(
        &mut ship,
        &mut input,
        FlightMode::Atmo,
        crate::player::effective_mouse_sens(Some(&settings)),
        dt,
    );
    // 速度：油门→满速；刹车→0（可完全停下）；松键→缓速滑行至停止
    let max_s = crate::planet_scale::atmospheric_max_speed(ship.pos.y as f32, input.boost);
    let (target, k) = if !ship.engine_on {
        (0., 4.)
    } else if input.brake {
        (0., 3.4)
    } else if input.thrust {
        (max_s, 2.2)
    } else {
        (0.0, 0.5)
    };
    let travel = handling::travel(&mut ship.speed, target, k, dt);
    let fwd = ship_forward(ship.yaw, ship.pitch);
    let lift = if ship.engine_on && ship.deck.is_none() {
        input.lift
    } else {
        0.
    };
    let vertical = if ship.gear_down { 3.0 } else { 8.0 };
    let mut motion = fwd * travel + Vec3::Y * (lift * vertical * dt);
    // Independent hover jets maintain altitude while the main engine coasts down.
    if !ship.engine_on {
        motion.y = 0.;
    }
    let dist = motion.length();
    let mut landed = false;
    // Above the highest buildable layer an entire sweep is empty. Preserve
    // the 0.5 m anti-tunnelling substeps as soon as either end can touch it.
    let clear = ship.pos.y + f64::from(motion.y.min(0.) - SHIP_BOX[1]) >= f64::from(data::WORLD_H);
    let steps = if clear {
        ship.pos += motion.as_dvec3();
        0
    } else {
        (dist / 0.5).ceil().max(1.0) as u32
    };
    for _ in 0..steps {
        let next = ship.pos + motion.as_dvec3() / f64::from(steps);
        if let Some(y) = touchdown_y(&ship, &world, next) {
            ship.pos = next.with_y(y);
            landed = true;
            break;
        }
        if let Some(y) = floor_contact(ship.pos, next, &world) {
            ship.pos.y = y;
            ship.speed = 0.;
            break;
        }
        ship.pos = next;
        if ship_voxel_collision(&mut ship, &world, dt) && ship.speed <= 0.0 {
            break;
        }
    }
    let turn = crate::cube::cross(&mut ship.pos);
    ship.yaw = crate::tween::wrap_angle(ship.yaw + crate::cube::yaw(turn));
    if !clear {
        ship_voxel_collision(&mut ship, &world, dt);
    }
    if landed {
        settle(&mut ship, &mut game, &mut next_mode);
        if let Ok(mut p) = player.single_mut() {
            p.pos = ship.pos;
            p.vel = Vec3::ZERO;
        }
        crate::audio::play(&mut commands, sfx.jump.clone(), 0.6, None);
        ship_fx.landing(ship.pos.as_vec3() - Vec3::Y * SHIP_BOX[1], 0.85);
        big_ev.write(BigMessageEvent {
            title: "起落架已接地".into(),
            sub: "G 主引擎开关 · E 离座 · 后舱开门下船".into(),
            dur: 2.2,
        });
        return;
    }
    // 相机：携带 A/D 滚转微调（模型与镜头整体横滚，缓慢自动回正——JS camQ * trim 同口径）
    let cam_q = ship_quat(ship.yaw, ship.pitch, 0.0) * Quat::from_rotation_z(ship.cam_roll);
    let (mut cam_pos, cam_rot) = ship_camera_pose(&cam, ship.pos.as_vec3(), cam_q);
    if ship.reentry_t > 0.0 {
        ship.reentry_t -= dt;
        let shake = ship.reentry_t.min(1.0) * 0.35;
        cam_pos.x +=
            (crate::rng::Rng::new((time.elapsed_secs() * 1000.0) as u32).next() - 0.5) * shake;
        cam_pos.y +=
            (crate::rng::Rng::new((time.elapsed_secs() * 997.0) as u32).next() - 0.5) * shake;
    }
    *flight_cam = FlightCamera::set(
        cam_pos,
        cam_rot,
        70.0 + (2.0 + ship.speed * 0.15) * (1.0 - altitude_blend(ship.pos.y as f32)),
    );
    // 玩家镜像（HUD/星空因子）
    if let Ok(mut p) = player.single_mut() {
        p.pos = ship.pos;
    }
    // 出大气
    if ship.pos.y > f64::from(EXIT_Y) {
        exit_to_space(
            crate::daynight::body_from_orbit(clock.as_deref().map_or(0.5, |t| t.0)),
            &mut next_mode,
            &mut ship,
            &game,
            &mut commands,
            &sfx,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn exit_to_space(
    spin: Quat,
    mode: &mut FlightMode,
    ship: &mut ShipState,
    game: &SpaceGame,
    commands: &mut Commands,
    sfx: &crate::audio::Sfx,
) {
    let planet = game.planet();
    let s = voxel_scale(planet);
    let dir =
        spin.inverse().as_dquat() * crate::planet_scale::surface_direction(ship.pos.x, ship.pos.z);
    let q = spin.inverse()
        * crate::cube::frame(ship.pos.xz())
        * ship_quat(ship.yaw, ship.pitch, ship.cam_roll);
    (ship.yaw, ship.pitch, ship.roll) = q.to_euler(EulerRot::YXZ);
    ship.pos = Vec3::from(planet.pos).as_dvec3()
        + dir * (f64::from(planet.radius) + (ship.pos.y - f64::from(data::SEA_Y)) * f64::from(s));
    ship.speed *= s;
    ship.warmed = false;
    ship.presaved = false;
    ship.cam_roll = 0.0;
    ship.vis_bank = 0.0;
    *mode = FlightMode::Space;
    crate::audio::play(commands, sfx.laser_hit.clone(), 0.5, None);
}

// ---------- 太空飞行 ----------

/// space_system 参数组（超出 16 参数元组上限，聚合为 SystemParam）。
#[derive(bevy::ecs::system::SystemParam)]
pub struct SpaceSysParams<'w, 's> {
    focus: crate::ui::InputFocus<'w, 's>,
    clock: Option<Res<'w, crate::daynight::DayTime>>,
    pub time: Res<'w, Time>,
    pub next_mode: ResMut<'w, FlightMode>,
    pub ship: ResMut<'w, ShipState>,
    pub input: ResMut<'w, SpaceInput>,
    pub game: ResMut<'w, SpaceGame>,
    pub scene: Option<Res<'w, SpaceScene>>,
    pub settings: Res<'w, save::Settings>,
    pub player: Query<'w, 's, &'static mut Player>,
    pub keys: Res<'w, ButtonInput<KeyCode>>,
    pub big_ev: MessageWriter<'w, BigMessageEvent>,
    pub flag_ev: MessageWriter<'w, FlagEvent>,
    pub land_ev: MessageWriter<'w, LandPlanetEvent>,
    pub ui_state: ResMut<'w, UiState>,
    pub flight_cam: ResMut<'w, FlightCamera>,
    pub commands: Commands<'w, 's>,
    pub sfx: Res<'w, crate::audio::Sfx>,
    pub warp_anim: ResMut<'w, WarpAnim>,
    pub station_defense: ResMut<'w, crate::station::StationDefense>,
    pub ship_cam: Res<'w, ShipCam>,
    pub traffic: Query<'w, 's, (&'static Transform, &'static VisitorShip)>,
    pub rocks: Query<'w, 's, &'static Transform, With<Asteroid>>,
}

pub fn space_system(mut p: SpaceSysParams) {
    if *p.next_mode != FlightMode::Space {
        return;
    }
    // atmo_system has already integrated the launch frame.
    let dt = if p.scene.is_none() {
        0.
    } else {
        p.time.delta_secs()
    };
    let previous_pos = p.ship.pos;
    // 离站冷却：避免刚离站又撞进泊入区被拉回来
    p.game.dock_cd = (p.game.dock_cd - dt).max(0.0);
    handling::steer(
        &mut p.ship,
        &mut p.input,
        FlightMode::Space,
        crate::player::effective_mouse_sens(Some(&p.settings)),
        dt,
    );
    let max_s = if p.input.boost {
        BOOST_SPEED
    } else {
        MAX_SPEED
    };
    // 油门→满速；刹车→0（可完全停下）；松键→缓速滑行至停止
    let (mut target, k) = if p.ship.deck.is_some() {
        (p.ship.speed.clamp(0., MAX_SPEED), 3.2)
    } else if p.input.brake {
        (0.0, 3.2)
    } else if p.input.thrust {
        (max_s, 2.5)
    } else {
        (0.0, 0.55)
    };
    let armed = p.input.pulse
        && !p.input.brake
        && p.player
            .single()
            .is_ok_and(|pl| pl.inv.count_item("tritium") > 0);
    let tritium_use = handling::pulse(&mut p.ship, armed, dt);
    if p.ship.pulsing {
        target = PULSE_SPEED;
    }
    if tritium_use > 0
        && let Ok(mut pl) = p.player.single_mut()
    {
        pl.inv.remove_item("tritium", tritium_use);
    }
    let mut clearance = 1.0_f32;
    for pd in &p.game.galaxy.planets {
        let distance = p.ship.pos.distance(Vec3::from(pd.pos).as_dvec3()) as f32;
        clearance = clearance.min(crate::planet_scale::smoothstep(
            crate::planet_scale::PLANET_SCALE.orbit_blend_start(),
            1.85,
            distance / pd.radius,
        ));
        let limit = orbital_limit(pd, distance, true, PULSE_SPEED);
        target = target.min(orbital_limit(pd, distance, p.input.boost, target));
        p.ship.speed = p.ship.speed.min(limit);
    }
    let rate = if p.ship.pulsing { 1.2 } else { k };
    let travel = handling::travel(&mut p.ship.speed, target, rate, dt);
    let fwd = ship_forward(p.ship.yaw, p.ship.pitch);
    let lift = handling::strafe(&p.ship, p.input.lift, dt);
    p.ship.pos += (fwd * travel + lift).as_dvec3();
    if let Some(sc) = p.scene.as_ref() {
        let mut station_pos = p.ship.pos.as_vec3();
        let station_hit = sweep_station(
            previous_pos.as_vec3(),
            &mut station_pos,
            sc.station_pos,
            p.station_defense.active(),
            p.game.galaxy.seed,
        );
        if station_hit {
            p.ship.pos = station_pos.as_dvec3();
            // The next frame must not immediately re-enter the same wall or
            // shield boundary, otherwise high-speed flight visibly jitters.
            p.ship.speed = 0.0;
            p.ship.pulsing = false;
            p.ship.pulse_charge = 0.;
            if p.station_defense.active() && p.station_defense.warn_cd <= 0. {
                p.station_defense.warn_cd = 2.5;
                p.big_ev.write(BigMessageEvent {
                    title: "泊入请求被拒绝".into(),
                    sub: format!(
                        "防护盾开启 · 停火 {:.0} 秒后恢复准入",
                        p.station_defense.remaining.ceil()
                    ),
                    dur: 2.2,
                });
                crate::audio::play(&mut p.commands, p.sfx.error.clone(), 0.5, None);
            }
        }
        let impact = p
            .rocks
            .iter()
            .filter_map(|tf| hull::rock_hit(previous_pos, p.ship.pos, tf))
            .chain(
                p.traffic
                    .iter()
                    .filter(|(_, v)| v.phase == VisitorPhase::Cruise)
                    .filter_map(|(tf, _)| {
                        hull::traffic_hit(previous_pos, p.ship.pos, tf.translation.as_dvec3())
                    }),
            )
            .min_by(|a, b| {
                a.distance_squared(previous_pos)
                    .total_cmp(&b.distance_squared(previous_pos))
            });
        if let Some(point) = impact {
            p.ship.pos = point;
            p.ship.speed = 0.;
            p.ship.pulsing = false;
            p.ship.pulse_charge = 0.;
        }
        let sun_d = p.ship.pos.distance(SUN_POS.as_dvec3()) as f32;
        if sun_d < SUN_R + 40.0 {
            let mut v = p.ship.pos - SUN_POS.as_dvec3();
            if v.length_squared() < 1e-4 {
                v = DVec3::Y;
            }
            p.ship.pos = SUN_POS.as_dvec3() + v.normalize() * f64::from(SUN_R + 40.0);
            p.ship.speed = p.ship.speed.min(24.0);
        }
        if sun_d < SUN_R * 2.2 {
            p.ship.sun_heat_t += dt;
            if p.ship.sun_heat_t > 0.6 {
                p.ship.sun_heat_t = 0.0;
                if let Ok(mut pl) = p.player.single_mut()
                    && !pl.creative()
                    && pl.stats.hp + pl.stats.shield > 1.0
                {
                    pl.damage(1.0);
                }
                p.big_ev.write(BigMessageEvent {
                    title: "⚠ 恒星高温".into(),
                    sub: "船体过热，立即远离！".into(),
                    dur: 0.9,
                });
            }
        } else {
            p.ship.sun_heat_t = 0.0;
        }
    }
    // 相机（真实滚转 + 转向银行 + 换系滚转微调整体携带，与 JS Space.update 一致）
    let ship_q = ship_quat(p.ship.yaw, p.ship.pitch, p.ship.roll)
        * Quat::from_rotation_z(p.ship.cam_roll + p.ship.vis_bank);
    let (cam_pos, cam_rot) = ship_camera_pose(&p.ship_cam, p.ship.pos.as_vec3(), ship_q);
    let target_fov = 70.0
        + clearance * ((p.ship.speed / PULSE_SPEED) * 40.0 + if p.input.boost { 6.0 } else { 0.0 });
    *p.flight_cam = FlightCamera::set(cam_pos, cam_rot, target_fov);
    if let Ok(mut pl) = p.player.single_mut() {
        pl.pos = p.ship.pos;
    }
    // 星球无缝再入
    // A pulse can traverse an entire atmosphere in a single tick. Use
    // the first inbound hit, independent of planet iteration order.
    // The actual sweep may now be driven entirely by lift jets.
    let course = (p.ship.pos - previous_pos)
        .as_vec3()
        .try_normalize()
        .unwrap_or(fwd);
    let entering = p.scene.as_ref().and_then(|sc| {
        sc.planets
            .iter()
            .filter_map(|pv| {
                let center = Vec3::from(pv.def.pos).as_dvec3();
                let radius = f64::from(pv.def.radius + handoff_dist(&pv.def));
                let t = entry_fraction(previous_pos, p.ship.pos, center, radius)?;
                let hit = previous_pos.lerp(p.ship.pos, t);
                (course.dot((center - hit).normalize_or_zero().as_vec3()) > -0.5)
                    .then_some((t, pv.def.id, hit))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
    });
    if let Some((_, pid, hit)) = entering {
        deck::return_to_controls(&mut p.ship, &mut p.ui_state);
        p.ship.pos = hit;
        enter_planet(
            crate::daynight::body_from_orbit(p.clock.as_deref().map_or(0.5, |t| t.0)),
            &mut p.next_mode,
            &mut p.ship,
            &mut p.game,
            pid,
            &mut p.flag_ev,
            &mut p.big_ev,
            &mut p.land_ev,
            &mut p.commands,
            &p.sfx,
        );
        // The space camera has already run. Never present its coordinates
        // together with the local terrain for the first frame of reentry.
        let q = ship_quat(p.ship.yaw, p.ship.pitch, p.ship.cam_roll);
        let (pos, rot) = ship_camera_pose(&p.ship_cam, p.ship.pos.as_vec3(), q);
        *p.flight_cam = FlightCamera::set(pos, rot, 70.);
        if let Ok(mut player) = p.player.single_mut() {
            player.pos = p.ship.pos;
        }
        return;
    }
    if let Some(sc) = p.scene.as_ref()
        && p.game.dock_cd <= 0.
        && !p.station_defense.active()
        && let Some(contact) = crate::station::dock_entry(
            previous_pos.as_vec3(),
            p.ship.pos.as_vec3(),
            sc.station_pos,
            p.game.galaxy.seed,
        )
    {
        deck::return_to_controls(&mut p.ship, &mut p.ui_state);
        p.ship.pos = contact.as_dvec3();
        p.ship.speed = 0.;
        p.ship.pulsing = false;
        p.ship.pulse_charge = 0.;
        let st = crate::station::begin_dock(
            &mut p.next_mode,
            &contact,
            p.ship.yaw,
            sc.station_pos,
            p.game.galaxy.seed,
        );
        let (pos, rot) = ship_camera_pose(&ShipCam::default(), contact, ship_q);
        *p.flight_cam = FlightCamera::set(pos, rot, 75.);
        // 泊入后 8 秒内不重复触发（离站后飞行缓冲）
        p.game.dock_cd = 8.0;
        p.commands.insert_resource(st);
        crate::audio::play(&mut p.commands, p.sfx.click.clone(), 0.6, None);
        return;
    }
    if p.ship.deck.is_some() || p.focus.blocked(&p.ui_state) {
        return;
    }
    // 星系地图
    if p.keys.just_pressed(KeyCode::KeyM) {
        p.ui_state.panel = Panel::GalaxyMap;
    }
    // 扫描
    if p.keys.just_pressed(KeyCode::KeyC) {
        let mut best: Option<(String, f32)> = None;
        if let Some(sc) = p.scene.as_ref() {
            for pv in &sc.planets {
                let d = p.ship.pos.as_vec3().distance(Vec3::from(pv.def.pos)) - pv.def.radius;
                if best.as_ref().map(|b| d < b.1).unwrap_or(true) {
                    best = Some((pv.def.name.to_string(), d));
                }
            }
            let ds = p.ship.pos.as_vec3().distance(sc.station_pos);
            if best.as_ref().map(|b| ds < b.1).unwrap_or(true) {
                best = Some(("空间站".to_string(), ds));
            }
        }
        if let Some((name, d)) = best {
            p.big_ev.write(BigMessageEvent {
                title: format!("◈ {name}"),
                sub: format!("距离 {:.0} u", d),
                dur: 2.0,
            });
        }
    }
    // 曲速自动跃迁
    tick_warp_auto(
        &mut p.next_mode,
        &mut p.ship,
        &p.game,
        &mut p.player,
        &mut p.big_ev,
        &mut p.commands,
        &p.sfx,
        &mut p.warp_anim,
    );
}

#[allow(clippy::too_many_arguments)]
fn tick_warp_auto(
    mode: &mut FlightMode,
    ship: &mut ShipState,
    game: &SpaceGame,
    player: &mut Query<&mut Player>,
    big_ev: &mut MessageWriter<BigMessageEvent>,
    commands: &mut Commands,
    sfx: &crate::audio::Sfx,
    warp_anim: &mut WarpAnim,
) {
    let Some(lock) = game.warp_lock.clone() else {
        return;
    };
    if lock.seed == game.galaxy.seed {
        return;
    }
    if !ship.pulsing || ship.speed < WARP_ENGAGE_SPEED {
        return;
    }
    let dir = galaxy_dir(lock.seed);
    let fwd = ship_forward(ship.yaw, ship.pitch);
    if fwd.dot(dir) < 0.94 {
        return;
    }
    let Ok(mut p) = player.single_mut() else {
        return;
    };
    if p.inv.count_item("warpcell") < 1 {
        big_ev.write(BigMessageEvent {
            title: "缺少曲率电池".into(),
            sub: "跃迁需曲率电池×1 — 精炼厂合成或空间站购买".into(),
            dur: 2.6,
        });
        crate::audio::play(commands, sfx.error.clone(), 0.5, None);
        return;
    }
    p.inv.remove_item("warpcell", 1);
    ship.pulsing = false;
    ship.pulse_charge = 0.0;
    let yaw = (-dir.x).atan2(-dir.z);
    let pitch = dir.y.clamp(-1.0, 1.0).asin();
    *warp_anim = WarpAnim {
        active: true,
        t: 0.0,
        seed: lock.seed,
        yaw,
        pitch,
        v0: ship.speed,
    };
    *mode = FlightMode::Warping;
    big_ev.write(BigMessageEvent {
        title: "⟠ 曲速引擎点火".into(),
        sub: "脉冲全速突破 · 跃迁通道展开".into(),
        dur: 3.0,
    });
    crate::audio::play(commands, sfx.laser_hit.clone(), 0.8, None);
}

// ---------- 曲速动画 ----------

#[allow(clippy::too_many_arguments)]
pub fn warp_system(
    time: Res<Time>,
    mut next_mode: ResMut<FlightMode>,
    mut ship: ResMut<ShipState>,
    mut anim: ResMut<WarpAnim>,
    mut game: ResMut<SpaceGame>,
    mut flag_ev: MessageWriter<FlagEvent>,
    mut big_ev: MessageWriter<BigMessageEvent>,
    mut arrive_ev: MessageWriter<WarpArriveEvent>,
    mut flight_cam: ResMut<FlightCamera>,
    mut feel: ResMut<crate::camera_fx::CameraFeel>,
    world: Res<VoxelWorld>,
    machines: Query<(Entity, &factory::Machine, &factory::MachineState)>,
    spawner: Res<crate::creatures::CreatureSpawner>,
    creatures: Query<(Entity, &mut Creature, &Transform)>,
    ship_cam: Res<ShipCam>,
) {
    if *next_mode != FlightMode::Warping {
        return;
    }
    if !anim.active {
        return;
    }
    let dt = time.delta_secs();
    anim.t += dt;
    // One hard kick on ignition, then a low continuous rumble while the drive
    // is spinning up.
    if anim.t < dt * 1.5 {
        feel.add_trauma(crate::camera_fx::shake::WARP);
    }
    if anim.t < WARP_LAUNCH {
        feel.sustain_trauma(0.16);
    }
    let total = WARP_LAUNCH + WARP_RIDE;
    if anim.t < WARP_LAUNCH {
        let ak = (anim.t / (WARP_LAUNCH * 0.7)).clamp(0.0, 1.0);
        let ease = 1.0 - (1.0 - ak) * (1.0 - ak);
        let blend = 1. - (-18. * ease * dt).exp();
        ship.yaw += crate::tween::wrap_angle(anim.yaw - ship.yaw) * blend;
        ship.pitch += (anim.pitch - ship.pitch) * blend;
        let vk = (anim.t / WARP_LAUNCH).clamp(0.0, 1.0);
        let ve = 1.0 - (1.0 - vk) * (1.0 - vk);
        ship.speed = anim.v0 + (4800.0 - anim.v0) * ve;
    } else {
        ship.yaw = anim.yaw;
        ship.pitch = anim.pitch;
        ship.speed = 4800.0;
    }
    ship.roll = 0.0;
    ship.cam_roll = 0.0;
    ship.vis_bank = 0.0;
    let q = ship_quat(ship.yaw, ship.pitch, ship.roll);
    let fwd = ship_forward(ship.yaw, ship.pitch);
    let sp = ship.speed;
    ship.pos += fwd.as_dvec3() * f64::from(sp) * f64::from(dt);
    let cam_off = q * Vec3::new(0.0, 3.4, 12.0);
    *flight_cam = FlightCamera::set(ship.pos.as_vec3() + cam_off, q, 111.0);
    if anim.t >= total {
        anim.active = false;
        snapshot_current_planet(&mut game, &world, &machines, &spawner, &creatures);
        finish_warp(
            &mut next_mode,
            &mut game,
            anim.seed,
            &mut flag_ev,
            &mut big_ev,
            &mut arrive_ev,
            &mut ship,
        );
        // 切换模式会在本帧重置镜头弹簧，不能再以旧星系的曲速终点为初值。
        let q = ship_quat(ship.yaw, ship.pitch, ship.roll);
        let (pos, rot) = ship_camera_pose(&ship_cam, ship.pos.as_vec3(), q);
        *flight_cam = FlightCamera::set(pos, rot, 70.0 + ship.speed / PULSE_SPEED * 40.0);
    }
}

fn snapshot_current_planet(
    game: &mut SpaceGame,
    world: &VoxelWorld,
    machines: &Query<(Entity, &factory::Machine, &factory::MachineState)>,
    spawner: &crate::creatures::CreatureSpawner,
    creatures: &Query<(Entity, &mut Creature, &Transform)>,
) {
    // After a warp, the voxel world still belongs to the departed galaxy
    // until a landing rebuilds it. Another warp must not archive it again.
    if game.landed_planet < 0 {
        return;
    }
    let current = game.current_planet;
    let mut archive = game.visited.get(&current).cloned().unwrap_or_default();
    archive.seed = world.seed;
    archive.biome = world.biome().key.to_string();
    archive.ship_pos = [game.ship_pos.x, game.ship_pos.y, game.ship_pos.z];
    archive.mods = world.serialize_mods();
    archive.explored = world.surfaces.history.footprint();
    archive.machines = factory::serialize_machines(machines);
    archive.marks = game.marks.clone();
    let (herds, cells) = spawner.serialize(creatures);
    archive.creatures = herds;
    archive.creature_cells = cells;
    game.visited.insert(current, archive);
}

fn finish_warp(
    next_mode: &mut FlightMode,
    game: &mut SpaceGame,
    target_seed: u32,
    flag_ev: &mut MessageWriter<FlagEvent>,
    big_ev: &mut MessageWriter<BigMessageEvent>,
    arrive_ev: &mut MessageWriter<WarpArriveEvent>,
    ship: &mut ShipState,
) {
    let prev_seed = game.galaxy.seed;
    let leaving_home = prev_seed == data::HOME_GALAXY_SEED;
    // 旧星系：档案含该星系全部星球 + 当前星球标记（JS galaxyArchives[seed] + _marks）
    let mut prev_archive = GalaxyArchive {
        planets: game.visited.clone(),
        marks: HashMap::new(),
        market: game.galaxy.market.clone(),
        stock: game.galaxy.stock.clone(),
    };
    prev_archive
        .marks
        .insert(game.current_planet, std::mem::take(&mut game.marks));
    game.archives.insert(prev_seed, prev_archive);
    let gal = if target_seed == data::HOME_GALAXY_SEED {
        data::home_galaxy()
    } else {
        data::generate_galaxy(target_seed)
    };
    let mut restored = game.archives.remove(&target_seed).unwrap_or_default();
    game.galaxy = gal;
    if !restored.market.is_empty() {
        game.galaxy.market = restored.market.clone();
    }
    if !restored.stock.is_empty() {
        game.galaxy.stock = restored.stock.clone();
    }
    game.visited = restored.planets;
    game.marks = restored
        .marks
        .remove(&0)
        .or_else(|| game.visited.get(&0).map(|archive| archive.marks.clone()))
        .unwrap_or_default();
    game.current_planet = 0;
    game.landed_planet = -1;
    game.galaxy_count += 1;
    game.warp_lock = None;
    // 定位到第一个行星附近
    let p0 = game.galaxy.planets[0].clone();
    let center = Vec3::from(p0.pos);
    let dir = Vec3::new(0.1, 0.8, 0.6).normalize();
    ship.pos = (center + dir * (p0.radius + 85.0)).as_dvec3();
    ship.speed = 20.0;
    ship.yaw = 0.0;
    ship.pitch = 0.0;
    ship.roll = 0.0;
    ship.cam_roll = 0.0;
    ship.vis_bank = 0.0;
    ship.pulsing = false;
    ship.pulse_charge = 0.0;
    flag_ev.write(FlagEvent {
        flag: "warpedOut".into(),
    });
    if leaving_home {
        big_ev.write(BigMessageEvent {
            title: "第一章 完结".into(),
            sub: "起源星系在身后化为一粒尘埃。宇宙没有边界——继续前进吧，旅行者。".into(),
            dur: 5.0,
        });
    } else {
        big_ev.write(BigMessageEvent {
            title: format!("抵达 {}", game.galaxy.name),
            sub: format!("{} 颗星球等待探索", game.galaxy.planets.len()),
            dur: 4.0,
        });
    }
    arrive_ev.write(WarpArriveEvent);
    *next_mode = FlightMode::Space;
}

// ---------- 无缝再入星球 ----------

#[allow(clippy::too_many_arguments)]
fn enter_planet(
    spin: Quat,
    mode: &mut FlightMode,
    ship: &mut ShipState,
    game: &mut SpaceGame,
    pid: usize,
    flag_ev: &mut MessageWriter<FlagEvent>,
    big_ev: &mut MessageWriter<BigMessageEvent>,
    land_ev: &mut MessageWriter<LandPlanetEvent>,
    commands: &mut Commands,
    sfx: &crate::audio::Sfx,
) {
    let Some(pd) = game.galaxy.planets.iter().find(|p| p.id == pid).cloned() else {
        return;
    };
    let was_new = !game.visited.contains_key(&pid) && game.landed_planet != pid as i32;
    let s = voxel_scale(&pd);
    // 太空→体素换系
    let center = Vec3::from(pd.pos).as_dvec3();
    let offset = ship.pos - center;
    let dir = if offset.length_squared() > 1e-8 {
        offset.normalize()
    } else {
        // Corrupt/legacy coordinates can put the ship exactly at a planet's
        // center. A stable radial fallback prevents NaNs from poisoning the
        // local landing coordinates and every later transform.
        DVec3::Y
    };
    let local = crate::planet_scale::surface_coordinates(spin.as_dquat() * dir);
    let ex = local.x;
    let ez = local.y;
    let alt =
        f64::from(data::SEA_Y) + (ship.pos.distance(center) - f64::from(pd.radius)) / f64::from(s);
    // 保守兜底高度（同星球再入时 alt 已足够；新星球地形加载后由区块流式接管）
    let gy = f64::from(data::SEA_Y);
    ship.pos = DVec3::new(ex, alt.max(gy + 40.0), ez);
    let q = crate::cube::frame(local).inverse()
        * spin
        * ship_quat(
            ship.yaw,
            ship.pitch,
            ship.roll + ship.cam_roll + ship.vis_bank,
        );
    (ship.yaw, ship.pitch, ship.cam_roll) = q.to_euler(EulerRot::YXZ);
    ship.pitch_lim = if ship.pitch < -1.2 {
        std::f32::consts::FRAC_PI_2
    } else {
        ship.pitch.abs().clamp(1.2, 1.55)
    };
    ship.speed = (ship.speed / s).min(crate::planet_scale::atmospheric_max_speed(alt as f32, true));
    ship.roll = 0.0;
    ship.vis_bank = 0.0;
    ship.warmed = false;
    ship.presaved = false;
    ship.pulsing = false;
    ship.pulse_charge = 0.0;
    ship.engine_on = true;
    ship.gear_down = false;
    ship.gear_extension = 0.;
    ship.reentry_t = 2.6;
    if was_new {
        flag_ev.write(FlagEvent {
            flag: "newPlanet".into(),
        });
    }
    // 异球再入：发换球事件（planet_switch_system 用旧 current_planet 归档并重建场景）；
    // 同球再入：无需切换世界
    if let Some(archive_current) =
        planet_switch_policy(game.current_planet, game.landed_planet, pid)
    {
        land_ev.write(LandPlanetEvent {
            pid,
            archive_current,
        });
    } else {
        game.current_planet = pid;
    }
    game.landed_planet = pid as i32;
    *mode = FlightMode::Atmo;
    let b = data::biome_by_key(pd.biome);
    big_ev.write(BigMessageEvent {
        title: pd.name.to_string(),
        sub: format!("{} — E 离座 · U 起落架 · Ctrl 下降 · G 主引擎", b.name),
        dur: 4.0,
    });
    crate::audio::play(commands, sfx.laser_hit.clone(), 0.5, None);
}

fn planet_switch_policy(current_planet: usize, landed_planet: i32, target: usize) -> Option<bool> {
    if landed_planet < 0 {
        // A warp changed galaxies while the old voxel world stayed loaded.
        Some(false)
    } else if target != current_planet {
        Some(true)
    } else {
        None
    }
}

/// Engine exhaust, reentry sparks and in-flight rumble. Runs in the space
/// presentation set so it always sees the final ship pose for the frame.
pub fn ship_fx_system(
    mode: Res<FlightMode>,
    ship: Res<ShipState>,
    ship_asset: Res<ShipAsset>,
    procedural: Query<(&ship_mesh::Nozzles, &Transform)>,
    time: Res<Time>,
    mut emission: Local<f32>,
    mut feel: ResMut<crate::camera_fx::CameraFeel>,
    mut fx: crate::particles::ParticleSystem,
) {
    if !matches!(*mode, FlightMode::Atmo | FlightMode::Space) {
        return;
    }
    let q = cabin::attitude(*mode, &ship);
    let fwd = ship_forward(ship.yaw, ship.pitch);
    let speed_ratio = (ship.speed.abs() / 130.0).clamp(0.0, 1.8);
    let warm = ship.hp < ship.hp_max * 0.35;
    // The attached jets supply continuous thrust. Budget the loose wake by
    // elapsed time rather than multiplying the particle count by frame rate.
    *emission += time.delta_secs() * 28.;
    let emit = *emission >= 1.;
    *emission = emission.fract();
    if (*mode == FlightMode::Space || ship.engine_on) && (speed_ratio > 0.05 || ship.pulsing) {
        let power = speed_ratio * 0.85 + if ship.pulsing { 0.7 } else { 0.0 };
        if emit
            && let Some((nozzles, pose)) = ship_asset.entity.and_then(|e| procedural.get(e).ok())
        {
            // Use the actual ship transform, including visual banking, not the unbanked aim.
            for &offset in &nozzles.main {
                fx.thruster(pose.transform_point(offset), -fwd, power, warm);
            }
        }
        // A light rumble keeps the cockpit feeling alive; pulse drive is
        // noticeably stronger.
        let rumble = 0.004 + speed_ratio * 0.012;
        feel.sustain_trauma(rumble * if ship.pulsing { 9.0 } else { 6.0 });
    }
    if ship.reentry_t > 0.0 {
        let strength = ship.reentry_t.min(1.0);
        feel.sustain_trauma(0.42 * strength);
        if !emit {
            return;
        }
        let side = q * Vec3::X;
        let back = -fwd;
        fx.emit(
            crate::particles::ParticleStyle::Spark,
            ship.pos.as_vec3() + side * 1.4 + back * 1.2 + Vec3::Y * 0.3,
            crate::particles::EmitOptions::default()
                .count(2)
                .dir(back)
                .speed(3.0, 8.0)
                .spread(1.2)
                .size_scale(1.3),
        );
        fx.emit(
            crate::particles::ParticleStyle::Spark,
            ship.pos.as_vec3() - side * 1.4 + back * 1.2 - Vec3::Y * 0.2,
            crate::particles::EmitOptions::default()
                .count(2)
                .dir(back)
                .speed(3.0, 8.0)
                .spread(1.2)
                .size_scale(1.3),
        );
    }
}

pub fn seated_camera_system(
    asset: Res<ShipAsset>,
    ship: Res<ShipState>,
    mut view: ResMut<ShipCam>,
    mut flight_cam: ResMut<FlightCamera>,
) {
    let q = Quat::from_rotation_y(ship.board_yaw);
    if let Some(entry) = ship.boarding {
        view.third = false;
        view.free_yaw = 0.;
        view.free_pitch = 0.;
        *flight_cam = entry.camera(&ship, ship_mesh::Bay::new(&asset.data));
    } else if let Some(w) = ship.deck {
        view.third = false;
        let (eye, rot) = w.pose();
        *flight_cam = FlightCamera::set(
            ship.pos.as_vec3() + q * ship_mesh::Bay::new(&asset.data).point(eye),
            q * rot,
            75.,
        );
    } else {
        let (pos, rot) = ship_camera_pose(&view, ship.pos.as_vec3(), q);
        *flight_cam = FlightCamera::set(pos, rot, 75.);
    }
}

// ---------- 相机驱动 ----------

/// 飞行相机（Atmo/Space/Warping/Station 由各自系统写 FlightCamera，本系统应用）。
/// Smooths the ship camera so rigid-body flight reads as weight instead of
/// teleporting. Snaps on mode changes to avoid cross-scene swoops.
#[derive(Resource)]
pub struct FlightCameraFeel {
    was_rigid: bool,
    pos: crate::tween::SpringVec3,
    anchor: DVec3,
    rot: Quat,
    fov: f32,
    last_mode: FlightMode,
    initialized: bool,
}

impl Default for FlightCameraFeel {
    fn default() -> Self {
        Self {
            was_rigid: false,
            anchor: DVec3::ZERO,
            pos: crate::tween::SpringVec3::new(Vec3::ZERO, 260.0, 0.95),
            rot: Quat::IDENTITY,
            fov: 75.0,
            last_mode: FlightMode::Planet,
            initialized: false,
        }
    }
}

pub fn flight_camera_system(
    asset: Res<ShipAsset>,
    view: Res<ShipCam>,
    clock: Option<Res<crate::daynight::DayTime>>,
    ship: Res<ShipState>,
    game: Res<SpaceGame>,
    time: Res<Time>,
    mode: Res<FlightMode>,
    flight_cam: Res<FlightCamera>,
    mut feel: ResMut<FlightCameraFeel>,
    mut cam: Query<(&mut Transform, &mut Projection), (With<Camera3d>, Without<Player>)>,
) {
    if !mode.ship_cam() {
        feel.initialized = false;
        return;
    }
    let dt = time.delta_secs().clamp(0.0, 0.1);
    // Spring the boom relative to the ship, never its full world position.
    // A 0.2s delay in world space used to leave the camera ~180 units behind
    // during pulse and almost a kilometre behind in warp.
    if feel.initialized && feel.last_mode == *mode {
        let delta = ship.pos - feel.anchor;
        if delta.length_squared() > 1024. * 1024. {
            feel.initialized = false;
        } else {
            feel.pos.value += delta.as_vec3();
        }
    }
    feel.anchor = ship.pos;
    // Position is in different units after a handoff. Carry the camera's
    // angular lag through the same change of basis as the ship.
    if feel.initialized && feel.last_mode != *mode {
        let spin = crate::daynight::body_from_orbit(clock.as_deref().map_or(0.5, |t| t.0));
        let basis = match (feel.last_mode, *mode) {
            (FlightMode::Atmo, FlightMode::Space) => Some(
                spin.inverse()
                    * tangent_frame(crate::planet_scale::planet_direction_to_local(
                        spin * (ship.pos.as_vec3() - Vec3::from(game.planet().pos)),
                    )),
            ),
            (FlightMode::Space, FlightMode::Atmo) => {
                Some(crate::cube::frame(ship.pos.xz()).inverse() * spin)
            }
            _ => None,
        };
        if let Some(q) = basis {
            feel.rot = q * feel.rot;
            feel.pos.jump(flight_cam.pos);
            feel.last_mode = *mode;
        }
    }
    // Never let the trailing spring fly through the canopy on F or lag
    // behind the pilot during boost. Docking uses its own station camera.
    let rigid = cabin::inside(*mode, &view) || ship.boarding.is_some();
    let target = if mode.flight_input()
        && let Some(w) = ship.deck
    {
        let (eye, rot) = w.pose();
        let q = cabin::attitude(*mode, &ship);
        FlightCamera::set(
            ship.pos.as_vec3() + q * ship_mesh::Bay::new(&asset.data).point(eye),
            q * rot,
            75.,
        )
    } else if rigid && ship.boarding.is_none() && ship.deck.is_none() {
        let q = cabin::attitude(*mode, &ship);
        let (pos, rot) = ship_camera_pose(&view, ship.pos.as_vec3(), q);
        FlightCamera::set(pos, rot, 75.)
    } else {
        FlightCamera::set(flight_cam.pos, flight_cam.rot, flight_cam.fov)
    };
    let flight_cam = &target;
    if rigid || feel.was_rigid != rigid {
        feel.initialized = false;
    }
    feel.was_rigid = rigid;
    if !feel.initialized || feel.last_mode != *mode {
        feel.pos.jump(flight_cam.pos);
        feel.rot = flight_cam.rot;
        feel.fov = flight_cam.fov;
        feel.initialized = true;
    }
    feel.last_mode = *mode;
    let position = feel.pos.update(flight_cam.pos, dt);
    let blend = 1.0 - (-16.0 * dt).exp();
    feel.rot = feel.rot.slerp(flight_cam.rot, blend);
    feel.fov += (flight_cam.fov - feel.fov) * blend;
    for (mut tf, mut proj) in &mut cam {
        tf.translation = position;
        tf.rotation = feel.rot;
        *proj = Projection::Perspective(PerspectiveProjection {
            fov: feel.fov.to_radians(),
            near: if rigid { 0.035 } else { 0.1 },
            far: CAM_FAR,
            ..default()
        });
    }
}

// ---------- 太空场景生命周期 ----------

/// 所有动态根实体随星系一起退出。只查 ECS 中仍存活的实体，避免二次销毁。
type SpaceExtras = Or<(
    With<SpaceStars>,
    With<Asteroid>,
    With<VisitorShip>,
    With<SpaceDrop>,
    With<LaserBolt>,
    With<intercept::Tracer>,
)>;

/// 再入大气或跃迁抵达共用一次清理；同帧多个抵达通知也只触发一次重建。
/// 和下面的创建系统链式执行，确保旧场景的延迟命令先提交。
fn despawn_space_scene(
    mut commands: Commands,
    mode: Res<FlightMode>,
    mut arrivals: MessageReader<WarpArriveEvent>,
    scene: Option<Res<SpaceScene>>,
    extras: Query<Entity, SpaceExtras>,
) {
    let arrived = !arrivals.is_empty();
    arrivals.clear();
    let Some(scene) = scene else { return };
    if mode.space_scene() && !arrived {
        return;
    }
    for planet in &scene.planets {
        commands.entity(planet.entity).despawn();
    }
    commands.entity(scene.station).despawn();
    commands.entity(scene.dir_light).despawn();
    for entity in &extras {
        commands.entity(entity).despawn();
    }
    commands.remove_resource::<SpaceScene>();
    commands.insert_resource(VisitorTraffic::default());
    commands.insert_resource(VisitorRespawn::default());
}

/// 进入太空、读取飞行存档和曲速抵达共用唯一的创建路径。
#[allow(clippy::too_many_arguments)]
pub fn space_scene_sync_system(
    mode: Res<FlightMode>,
    scene: Option<Res<SpaceScene>>,
    atmosphere: Res<crate::daynight::AtmosphereAssets>,
    mut sky: ResMut<starfield::SkyMesh>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
    game: Res<SpaceGame>,
    mut commands: Commands,
) {
    if mode.space_scene() && scene.is_none() {
        let sc = spawn_space_scene(
            &mut commands,
            &mut meshes,
            &mut mats,
            &game.galaxy,
            atmosphere.earth.clone(),
            &mut sky,
        );
        commands.insert_resource(sc);
    }
}

// ---------- 船体实体同步 ----------

pub fn ship_sync_system(
    player: Query<&Player>,
    ship: Res<ShipState>,
    ship_asset: Res<ShipAsset>,
    mut q: Query<(Entity, &mut Transform)>,
    mode: Res<FlightMode>,
) {
    let Some(e) = ship_asset.entity else { return };
    let Ok((_, mut tf)) = q.get_mut(e) else {
        return;
    };
    tf.translation = ship.pos.as_vec3();
    // 模型姿态与相机同源（JS shipGroup.quaternion 口径）：
    // 大气层：Euler(pitch, yaw, roll)（鼠标侧倾银行：右转右倾、左转左倾，与太空模式一致）
    //        + A/D 滚转微调整体携带；
    // 太空：真实滚转 + 转向银行 + 换系滚转微调。
    // 注：JS 原版 atmo 模型对 roll 取反（Euler z = -atmo.roll），导致大气层内转向时
    // 机身朝转弯反方向侧倾（太空模式却不取反，朝转弯方向侧倾）——移植版修正为与太空一致。
    tf.rotation = cabin::attitude(*mode, &ship);
    if *mode == FlightMode::Planet
        && let Ok(p) = player.single()
    {
        let (local, t) = crate::cube::relative(p.pos, ship.pos);
        tf.translation = local.as_vec3();
        tf.rotation = Quat::from_rotation_y(crate::cube::yaw(t)) * tf.rotation;
    }
}

/// 地面模式时飞船停泊在 ship_pos。
pub fn ship_parked_system(
    time: Res<Time>,
    mode: Res<FlightMode>,
    mut game: ResMut<SpaceGame>,
    mut ship_state: ResMut<ShipState>,
    mut recall: ResMut<ShipRecall>,
    world: Option<Res<VoxelWorld>>,
    mut last_check: Local<DVec3>,
) {
    if *mode != FlightMode::Planet && *mode != FlightMode::Seated {
        return;
    }
    if recall.active {
        recall.t = (recall.t + time.delta_secs() / SHIP_RECALL_DURATION).min(1.0);
        let eased = recall.t * recall.t * (3.0 - 2.0 * recall.t);
        let horizontal = recall.from.lerp(recall.to, eased.into());
        let arc = (std::f64::consts::PI * f64::from(recall.t)).sin()
            * (recall.apex_y - recall.from.y.max(recall.to.y));
        game.ship_pos = DVec3::new(horizontal.x, horizontal.y + arc, horizontal.z);
        ship_state.pos = game.ship_pos;
        ship_state.speed = 0.0;
        ship_state.pulsing = false;
        if recall.t >= 1.0 {
            game.ship_pos = recall.to;
            let turn = crate::cube::cross(&mut game.ship_pos);
            ship_state.yaw += crate::cube::yaw(turn);
            ship_state.board_yaw = ship_state.yaw;
            ship_state.pos = game.ship_pos;
            recall.active = false;
        }
        return;
    }
    // 降落/泊入后船位与状态资源同步
    ship_state.pos = game.ship_pos;
    ship_state.speed = 0.0;
    ship_state.pulsing = false;
    if let Some(w) = world {
        // 位置未变化时复用上次结果（top_at 需整列扫描，避免每帧重复计算）
        if last_check.distance_squared(game.ship_pos) > 0.25 {
            let safe_y = parked_y_at(&w, game.ship_pos.x, game.ship_pos.z);
            if game.ship_pos.y < safe_y {
                // 修复旧存档/旧版本落点过低的问题，并同步游戏状态；只修正
                // 下陷位置，不强行抬高合法的发射平台或特殊停泊点。
                game.ship_pos.y = safe_y;
                ship_state.pos.y = safe_y;
            }
            *last_check = game.ship_pos;
        }
    }
}

// ---------- 初始飞船 ----------

pub fn spawn_initial_ship(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    mats: &mut Assets<StandardMaterial>,
    ship_library: &mut ShipLibrary,
    world: &VoxelWorld,
    anchor: DVec3,
    ship_data: &ShipData,
) -> (Entity, DVec3) {
    // 船放在玩家出生点旁边，避免独立 find_spawn 与玩家存档位置脱节
    let pos = DVec3::new(
        anchor.x + 4.0,
        parked_y_at(world, anchor.x + 4.0, anchor.z + 4.0),
        anchor.z + 4.0,
    );
    let cls = data::ship_class_by_key(&ship_data.cls);
    let e = ship_library.spawn(
        commands,
        meshes,
        mats,
        pos.as_vec3(),
        0.0,
        cls,
        &ship_data.model,
    );
    (e, pos)
}

// ---------- 飞船引擎循环音 ----------

/// 大气/太空飞行时循环播放引擎音（JS Sound.loops.engine 移植）。
pub fn engine_loop_system(
    mode: Res<FlightMode>,
    mut ship: ResMut<ShipState>,
    mut commands: Commands,
    sfx: Res<crate::audio::Sfx>,
) {
    let flying = matches!(*mode, FlightMode::Space | FlightMode::Warping)
        || (matches!(*mode, FlightMode::Atmo | FlightMode::Seated) && ship.engine_on);
    if flying && ship.engine_snd.is_none() {
        // This is the player's own engine, so keep it centered and reliable
        // instead of attenuating it as a distant world emitter.
        let e = crate::audio::play_loop(&mut commands, sfx.engine_loop.clone(), 0.32);
        ship.engine_snd = Some(e);
    } else if !flying && let Some(e) = ship.engine_snd.take() {
        commands.entity(e).despawn();
    }
}

// ---------- 保存辅助 ----------

pub fn serialize_ship_state(ship: &ShipState) -> save::ShipStateSave {
    save::ShipStateSave {
        pos: ship.pos.to_array(),
        yaw: ship.yaw,
        pitch: ship.pitch,
        roll: ship.roll,
        speed: ship.speed,
        hp: Some(ship.hp),
        engine_on: Some(ship.engine_on),
        gear_down: ship.gear_down,
        gear_extension: ship.gear_extension,
    }
}

// ---------- 测试 ----------

// ---------- Plugin ----------

/// Space plugin: flight modes, ship movement/warp, orbital scene and visitors.
pub struct SpacePlugin;

impl Plugin for SpacePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(bevy::pbr::MaterialPlugin::<planet::GlobeMaterial>::default())
            .add_systems(
                Update,
                planet::sync
                    .in_set(crate::schedule::GameSet::LateSwitchSky)
                    .run_if(in_state(crate::schedule::GameState::Playing)),
            )
            .add_message::<LandPlanetEvent>()
            .add_message::<WarpArriveEvent>()
            .insert_resource(FlightMode::default())
            .insert_resource(ShipState::default())
            .insert_resource(ShipRecall::default())
            .insert_resource(SpaceInput::default())
            .insert_resource(FlightCamera::default())
            .init_resource::<FlightCameraFeel>()
            .insert_resource(ShipCam::default())
            .insert_resource(WarpAnim::default())
            .insert_resource(WarpVisuals::default())
            .insert_resource(VisitorRespawn::default())
            .insert_resource(VisitorTraffic::default())
            .init_resource::<ShipLibrary>()
            .init_resource::<starfield::SkyMesh>()
            .add_systems(
                Update,
                (
                    deck::interact.run_if(cabin_input_enabled),
                    deck::grow,
                    space_input_system,
                    ship_cam_input_system,
                    ship_interact_system,
                    ship_recall_system,
                    deck::walk.run_if(cabin_input_enabled),
                    seated_system.run_if(|m: Res<FlightMode>| matches!(*m, FlightMode::Seated)),
                    atmo_controls,
                )
                    .chain()
                    .in_set(crate::schedule::GameSet::LateSpaceInput)
                    .run_if(in_state(crate::schedule::GameState::Playing)),
            )
            .add_systems(
                Update,
                (
                    // Evaluate per system, after the preceding mode writer.
                    // A single condition on the chain would miss transitions.
                    flight_respawn_system,
                    atmo_system.run_if(|m: Res<FlightMode>| matches!(*m, FlightMode::Atmo)),
                    seated_camera_system
                        .run_if(|m: Res<FlightMode>| matches!(*m, FlightMode::Seated)),
                    space_system.run_if(|m: Res<FlightMode>| matches!(*m, FlightMode::Space)),
                    warp_system.run_if(|m: Res<FlightMode>| matches!(*m, FlightMode::Warping)),
                )
                    .chain()
                    .in_set(crate::schedule::GameSet::LateSpaceFlight)
                    .run_if(in_state(crate::schedule::GameState::Playing)),
            )
            .add_systems(
                Update,
                (despawn_space_scene, space_scene_sync_system)
                    .chain()
                    .in_set(crate::schedule::GameSet::LateSpaceScene)
                    .run_if(in_state(crate::schedule::GameState::Playing)),
            )
            .add_systems(
                Update,
                (
                    visitor_system.run_if(|m: Res<FlightMode>| {
                        matches!(*m, FlightMode::Space | FlightMode::Station)
                    }),
                    bolt_system.run_if(|m: Res<FlightMode>| {
                        matches!(*m, FlightMode::Space | FlightMode::Atmo)
                    }),
                    ship_mesh::traffic_lod,
                    intercept::fire.run_if(|m: Res<FlightMode>| m.space_scene()),
                    asteroid_spin_system,
                    space_drop_system.run_if(|m: Res<FlightMode>| matches!(*m, FlightMode::Space)),
                )
                    .chain()
                    .in_set(crate::schedule::GameSet::LateSpaceActors)
                    .run_if(in_state(crate::schedule::GameState::Playing)),
            )
            .add_systems(
                Update,
                (
                    ship_parked_system,
                    drive_fx::warp,
                    drive_fx::jets,
                    engine_loop_system,
                    ship_sync_system,
                    ship_mesh::undercarriage,
                    ship_fx_system,
                    flight_camera_system,
                    cabin::present,
                    starfield::upper_sky,
                    space_stars_follow_system,
                )
                    .chain()
                    .in_set(crate::schedule::GameSet::LateSpacePresentation)
                    .run_if(in_state(crate::schedule::GameState::Playing)),
            );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn airborne_switches_require_the_pilot_and_do_not_land() {
        let mut app = App::new();
        let mut time = Time::<()>::default();
        time.advance_by(std::time::Duration::from_millis(100));
        let mut world = VoxelWorld::new(11, "lush", 3);
        world.set(96, 180, 96, data::ids::STONE);
        let pos = DVec3::new(96.5, 195., 96.5);
        app.insert_resource(time)
            .insert_resource(world)
            .insert_resource(ShipState {
                speed: 32.,
                pos,
                ..default()
            })
            .insert_resource(FlightMode::Atmo)
            .insert_resource(crate::audio::Sfx::build(&mut Assets::default(), 1.))
            .init_resource::<ShipCam>()
            .init_resource::<UiState>()
            .init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<AccumulatedMouseMotion>()
            .add_message::<BigMessageEvent>()
            .add_systems(Update, (deck::interact, deck::walk, atmo_controls).chain());
        app.world_mut().spawn(Player::new(data::Difficulty::Normal));
        let tick = |app: &mut App, key: KeyCode| {
            let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
            keys.reset_all();
            keys.press(key);
            app.update();
            app.world_mut()
                .resource_mut::<ButtonInput<KeyCode>>()
                .reset_all();
            for _ in 0..9 {
                app.update();
            }
        };
        tick(&mut app, KeyCode::KeyE);
        assert_eq!(*app.world().resource::<FlightMode>(), FlightMode::Atmo);
        let ship = app.world().resource::<ShipState>();
        assert_eq!(ship.speed, 0.);
        assert!(ship.deck.unwrap().near_chair());
        tick(&mut app, KeyCode::KeyG);
        assert_eq!(*app.world().resource::<FlightMode>(), FlightMode::Atmo);
        tick(&mut app, KeyCode::KeyE);
        assert!(app.world().resource::<ShipState>().deck.is_none());
        assert_eq!(*app.world().resource::<FlightMode>(), FlightMode::Atmo);
        tick(&mut app, KeyCode::KeyG);
        assert!(app.world().resource::<ShipState>().engine_on);
        tick(&mut app, KeyCode::KeyU);
        let ship = app.world().resource::<ShipState>();
        assert!(!ship.gear_down);
        assert_eq!(ship.gear_extension, 0.);
        assert_eq!(ship.pos, pos);
        assert_eq!(*app.world().resource::<FlightMode>(), FlightMode::Atmo);
    }

    #[test]
    fn overlays_block_thrust_and_toggles_while_the_landing_gear_keeps_moving() {
        use crate::horizon_bridge::{HorizonConsoleUi, HorizonInputState};
        let mut app = App::new();
        let mut clock = Time::<()>::default();
        clock.advance_by(Duration::from_millis(100));
        app.insert_resource(clock)
            .insert_resource(FlightMode::Atmo)
            .insert_resource(ShipState {
                engine_on: true,
                gear_down: true,
                gear_extension: 0.,
                ..default()
            })
            .insert_resource(crate::audio::Sfx::build(&mut Assets::default(), 0.))
            .init_resource::<UiState>()
            .init_resource::<HorizonInputState>()
            .init_resource::<HorizonConsoleUi>()
            .init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<ButtonInput<MouseButton>>()
            .init_resource::<AccumulatedMouseMotion>()
            .init_resource::<SpaceInput>()
            .add_systems(Update, (space_input_system, atmo_controls).chain());
        for stage in 0..4 {
            let w = app.world_mut();
            w.resource_mut::<HorizonConsoleUi>().open = stage == 0;
            w.resource_mut::<HorizonInputState>().radial.open = stage == 1;
            let mut mouse = w.resource_mut::<ButtonInput<MouseButton>>();
            mouse.reset_all();
            if stage == 2 {
                mouse.press(MouseButton::Middle);
                mouse.release(MouseButton::Middle);
            }
            let mut keys = w.resource_mut::<ButtonInput<KeyCode>>();
            keys.reset_all();
            for key in [KeyCode::KeyW, KeyCode::KeyG, KeyCode::KeyU] {
                keys.press(key);
            }
            w.resource_mut::<AccumulatedMouseMotion>().delta = Vec2::X * 4.;
            let previous = w.resource::<ShipState>().gear_extension;
            app.update();
            let ship = app.world().resource::<ShipState>();
            let input = app.world().resource::<SpaceInput>();
            assert_eq!(input.thrust, stage == 3);
            assert_eq!(input.mouse_dx, if stage == 3 { 4. } else { 0. });
            assert_eq!(ship.engine_on, stage != 3);
            assert_eq!(ship.gear_down, stage != 3);
            assert_eq!(ship.gear_extension > previous, stage != 3);
        }
    }

    #[test]
    fn manual_descent_stops_on_release_and_touchdown_preserves_the_pilot() {
        let mut app = App::new();
        let mut time = Time::<()>::default();
        time.advance_by(std::time::Duration::from_millis(100));
        let mut world = VoxelWorld::new(11, "lush", 3);
        for x in 90..103 {
            for z in 90..103 {
                world.set(x, 180, z, data::ids::STONE);
            }
        }
        let pos = DVec3::new(96.5, 186., 96.5);
        app.insert_resource(time)
            .insert_resource(world)
            .insert_resource(ShipState {
                pos,
                engine_on: true,
                gear_down: false,
                gear_extension: 0.,
                yaw: 0.7,
                ..default()
            })
            .insert_resource(FlightMode::Atmo)
            .insert_resource(SpaceGame::new(data::home_galaxy()))
            .insert_resource(crate::audio::Sfx::build(&mut Assets::default(), 1.))
            .init_resource::<ShipCam>()
            .init_resource::<FlightCamera>()
            .init_resource::<save::Settings>()
            .init_resource::<UiState>()
            .init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<ButtonInput<MouseButton>>()
            .init_resource::<AccumulatedMouseMotion>()
            .init_resource::<SpaceInput>()
            .add_message::<BigMessageEvent>()
            .add_message::<FlagEvent>()
            .add_systems(
                Update,
                (
                    space_input_system,
                    seated_system,
                    atmo_controls,
                    atmo_system.run_if(|m: Res<FlightMode>| *m == FlightMode::Atmo),
                )
                    .chain(),
            );
        let pilot = app
            .world_mut()
            .spawn(Player::new(data::Difficulty::Normal))
            .id();
        let hold = |app: &mut App, key: Option<KeyCode>, n: usize| {
            let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
            keys.reset_all();
            if let Some(k) = key {
                keys.press(k);
            }
            for _ in 0..n {
                app.update();
                app.world_mut()
                    .resource_mut::<ButtonInput<KeyCode>>()
                    .clear();
            }
        };
        hold(&mut app, Some(KeyCode::KeyG), 1);
        hold(&mut app, Some(KeyCode::ControlLeft), 10);
        assert_eq!(app.world().resource::<ShipState>().pos, pos);
        hold(&mut app, Some(KeyCode::KeyG), 1);
        hold(&mut app, Some(KeyCode::ControlLeft), 10);
        assert_eq!(*app.world().resource::<FlightMode>(), FlightMode::Atmo);
        assert_eq!(app.world().resource::<ShipState>().pos, pos.with_y(182.25));
        hold(&mut app, Some(KeyCode::Space), 5);
        hold(&mut app, Some(KeyCode::KeyU), 8);
        let altitude = app.world().resource::<ShipState>().pos.y;
        assert!(altitude > 185.);
        hold(&mut app, Some(KeyCode::ControlLeft), 4);
        let mid = app.world().resource::<ShipState>().pos.y;
        assert!(mid < altitude && mid > 183.);
        hold(&mut app, None, 12);
        assert_eq!(app.world().resource::<ShipState>().pos.y, mid);
        hold(&mut app, Some(KeyCode::ControlLeft), 15);
        assert_eq!(*app.world().resource::<FlightMode>(), FlightMode::Seated);
        let ship = app.world().resource::<ShipState>();
        assert!(ship.deck.is_none() && ship.boarding.is_none() && ship.engine_on);
        assert_eq!(ship.pos, pos.with_y(182.25));
        assert_eq!(ship.board_yaw, ship.yaw);
        assert_eq!(ship.pos, app.world().resource::<SpaceGame>().ship_pos);
        assert_eq!(ship.pos, app.world().get::<Player>(pilot).unwrap().pos);
        app.world_mut().resource_mut::<SpaceGame>().fuel_loaded = 1;
        hold(&mut app, Some(KeyCode::KeyG), 1);
        hold(&mut app, Some(KeyCode::KeyW), 1);
        assert_eq!(*app.world().resource::<FlightMode>(), FlightMode::Seated);
        assert_eq!(app.world().resource::<SpaceGame>().fuel_loaded, 1);
        hold(&mut app, Some(KeyCode::KeyE), 1);
        assert!(app.world().resource::<ShipState>().deck.is_some());
    }

    #[test]
    fn touchdown_rejects_unsafe_approaches() {
        let mut world = VoxelWorld::new(11, "lush", 3);
        for x in 94..99 {
            for z in 94..99 {
                world.set(x, 180, z, data::ids::STONE);
            }
        }
        let mut ship = ShipState {
            pos: DVec3::new(96.5, 182.35, 96.5),
            engine_on: true,
            ..default()
        };
        let next = ship.pos - DVec3::Y * 0.2;
        assert_eq!(touchdown_y(&ship, &world, next), Some(182.25));
        ship.gear_extension = 0.99;
        assert!(touchdown_y(&ship, &world, next).is_none());
        ship.gear_extension = 1.;
        ship.speed = 5.;
        assert!(touchdown_y(&ship, &world, next).is_none());
        ship.speed = 0.;
        ship.pitch = -0.6;
        assert!(touchdown_y(&ship, &world, next).is_none());
        ship.pitch = 0.;
        world.set(96, 180, 96, data::ids::WATER);
        assert!(touchdown_y(&ship, &world, next).is_none());
    }

    #[test]
    fn landing_prediction_and_touchdown_share_rotated_feet_and_wing_clearance() {
        let mut world = VoxelWorld::new(11, "lush", 3);
        for x in 94..99 {
            for z in 94..99 {
                world.set(x, 450, z, data::ids::STONE);
            }
        }
        let mut ship = ShipState {
            pos: DVec3::new(96.5, 452.35, 96.5),
            engine_on: true,
            ..default()
        };
        let next = ship.pos - DVec3::Y * 0.2;
        let check = |ship: &ShipState, world: &VoxelWorld, expected| {
            assert_eq!(landing_site_clear(ship, world, 450), expected);
            assert_eq!(touchdown_y(ship, world, next).is_some(), expected);
        };
        check(&ship, &world, true);
        world.set(98, 450, 96, data::ids::WATER);
        check(&ship, &world, true);
        ship.yaw = std::f32::consts::FRAC_PI_4;
        check(&ship, &world, false);
        // A raised launch pad supports the gear but cannot clear a wing obstacle.
        world.set(96, 450, 96, data::ids::LAUNCHPAD);
        check(&ship, &world, true);
        world.set(99, 451, 96, data::ids::STONE);
        check(&ship, &world, false);
    }

    #[test]
    fn moving_touchdown_checks_the_end_of_the_sweep() {
        let mut world = VoxelWorld::new(11, "lush", 3);
        for x in 94..99 {
            for z in 94..99 {
                world.set(x, 450, z, data::ids::STONE);
            }
        }
        let ship = ShipState {
            pos: DVec3::new(96.5, 452.35, 96.5),
            engine_on: true,
            ..default()
        };
        world.set(98, 450, 97, data::ids::WATER);
        assert!(landing_site_clear(&ship, &world, 450));
        let next = ship.pos + DVec3::new(0.45, -0.2, 0.);
        assert!(touchdown_y(&ship, &world, next).is_none());
    }

    // Exercise the actual teardown, refill and camera systems without loading
    // production assets, generating planet textures or starting a renderer.
    fn orbital_app() -> App {
        let mut app = App::new();
        app.insert_resource(FlightMode::Space)
            .insert_resource(Time::<()>::default())
            .insert_resource(ShipState::default())
            .init_resource::<FlightCameraFeel>()
            .add_message::<WarpArriveEvent>()
            .add_systems(
                Update,
                (
                    despawn_space_scene,
                    asteroid_spin_system,
                    space_stars_follow_system,
                )
                    .chain(),
            );
        app
    }

    fn install_orbit(world: &mut World, seed: u32) -> Entity {
        let mut meshes = Assets::<Mesh>::default();
        let mut materials = Assets::<StandardMaterial>::default();
        let mut scene = SpaceScene {
            planets: Vec::new(),
            station_pos: Vec3::ZERO,
            station: world.spawn_empty().id(),
            dir_light: world.spawn_empty().id(),
            galaxy_seed: seed,
            asteroid_model: rocks::RockLibrary::default(),
            asteroid_rng: crate::rng::Rng::new(seed),
        };
        let mut commands = world.commands();
        starfield::spawn(
            &mut commands,
            &mut meshes,
            &mut materials,
            seed,
            &mut default(),
        );
        for _ in 0..INITIAL_ASTEROIDS {
            spawn_asteroid(
                &mut commands,
                &scene.asteroid_model,
                &mut scene.asteroid_rng,
                None,
            );
        }
        commands.insert_resource(scene);
        world.flush();
        let mut stars = world.query_filtered::<Entity, With<SpaceStars>>();
        let star = stars.single(world).unwrap();
        assert!(world.get::<Children>(star).is_none());
        assert!(world.get::<Mesh3d>(star).is_some());
        assert!(world.get::<Asteroid>(star).is_none());
        assert!(world.get::<crate::InGame>(star).is_some());
        assert_eq!(meshes.len(), 1);
        assert_eq!(materials.len(), 1);
        star
    }

    #[test]
    fn orbital_scene_survives_docking_but_not_arrival_or_reentry() {
        let mut app = orbital_app();
        let eye = Vec3::new(52_000.0, -15.0, 123.0);
        app.world_mut()
            .resource_mut::<FlightCameraFeel>()
            .pos
            .jump(eye);
        for seed in 1..=3 {
            let star = install_orbit(app.world_mut(), seed);
            for mode in [FlightMode::Station, FlightMode::Space, FlightMode::Warping] {
                app.insert_resource(mode);
                app.update();
                let tf = app.world().get::<Transform>(star).unwrap();
                assert_eq!(tf.translation, eye);
                assert_eq!(tf.rotation, Quat::IDENTITY);
            }
            let scene = app.world().resource::<SpaceScene>();
            let roots = [star, scene.station, scene.dir_light];
            if seed < 3 {
                app.insert_resource(FlightMode::Space);
                app.world_mut().write_message(WarpArriveEvent);
                app.world_mut().write_message(WarpArriveEvent);
            } else {
                app.insert_resource(FlightMode::Atmo);
            }
            app.update();
            let world = app.world_mut();
            assert!(!world.contains_resource::<SpaceScene>());
            assert!(roots.iter().all(|&e| world.get_entity(e).is_err()));
            let mut extras = world.query_filtered::<Entity, SpaceExtras>();
            assert_eq!(extras.iter(world).count(), 0);
        }
    }

    #[test]
    fn asteroid_refill_counts_live_rocks_and_never_stacks_replacements() {
        let mut app = orbital_app();
        let ship = Vec3::new(100.0, 0.0, -260.0);
        let world = app.world_mut();
        world.resource_mut::<ShipState>().pos = ship.as_dvec3();
        install_orbit(world, 21);
        let mut rocks = world.query_filtered::<(Entity, &Transform), With<Asteroid>>();
        let initial: Vec<Entity> = rocks.iter(world).map(|(e, _)| e).collect();
        assert_eq!(initial.len(), 26);
        for &e in &initial[5..] {
            world.despawn(e);
        }
        app.update();
        let updated: Vec<Vec3> = rocks
            .iter(app.world())
            .filter(|(e, _)| !initial.contains(e))
            .map(|(_, tf)| tf.translation)
            .collect();
        assert_eq!(updated.len(), 3);
        for (i, pos) in updated.iter().enumerate() {
            assert!(pos.distance(ship) > 800.0);
            assert!(!updated[..i].contains(pos));
        }
        app.update();
        assert_eq!(rocks.iter(app.world()).count(), 8);
    }

    #[test]
    fn boarding_ship_stops_jetpack_sound() {
        for difficulty in [data::Difficulty::Normal, data::Difficulty::Creative] {
            for jetting in [false, true] {
                let mut app = App::new();
                let mut time = Time::<()>::default();
                time.advance_by(Duration::from_millis(16));
                let mut audio_assets = Assets::<AudioSource>::default();
                let sfx = crate::audio::Sfx::build(&mut audio_assets, 1.0);
                let mut game = SpaceGame::new(data::home_galaxy());
                game.ship_pos = DVec3::new(96.0, 40.0, 96.0);
                game.fuel_loaded = 1;
                let mut player = Player::new(difficulty);
                player.pos = game.ship_pos + DVec3::new(0., -1.25, 3.75);
                let mut quests = crate::quests::Quests::default();
                quests.flags.insert("shipRepaired".into(), true);
                let mut keys = ButtonInput::<KeyCode>::default();
                if jetting {
                    keys.press(KeyCode::Space);
                }
                app.insert_resource(ShipAsset {
                    entity: None,
                    data: default(),
                })
                .init_resource::<AccumulatedMouseMotion>()
                .insert_resource(time)
                .insert_resource(sfx)
                .insert_resource(game)
                .insert_resource(quests)
                .insert_resource(keys)
                .insert_resource(UiState::default())
                .insert_resource(VoxelWorld::new(42, "lush", 3))
                .insert_resource(FlightMode::Planet)
                .insert_resource(ShipState::default())
                .init_resource::<crate::achievements::PlayerStats>()
                .add_message::<FlagEvent>()
                .add_message::<BigMessageEvent>()
                .add_systems(
                    Update,
                    (
                        crate::player::movement_system.run_if(crate::schedule::ground_mode),
                        ship_interact_system,
                        deck::walk,
                        seated_system,
                    )
                        .chain(),
                );
                let entity = app.world_mut().spawn(player).id();
                app.update();
                let jet = app.world().get::<Player>(entity).unwrap().jet_entity;
                assert_eq!(jet.is_some(), jetting);
                if let Some(jet) = jet {
                    assert!(app.world().get::<crate::audio::JetSound>(jet).is_some());
                }

                app.world_mut()
                    .resource_mut::<ButtonInput<KeyCode>>()
                    .press(KeyCode::KeyE);
                app.update();
                assert_eq!(*app.world().resource::<FlightMode>(), FlightMode::Seated);
                if let Some(jet) = jet {
                    assert!(
                        app.world().get_entity(jet).is_err(),
                        "boarding must despawn the active jetpack sound"
                    );
                }
                assert!(
                    app.world()
                        .get::<Player>(entity)
                        .unwrap()
                        .jet_entity
                        .is_none()
                );
                let outside = app.world().get::<Player>(entity).unwrap().pos;
                for _ in 0..120 {
                    app.update();
                }
                assert_eq!(app.world().get::<Player>(entity).unwrap().pos, outside);
                assert_eq!(app.world().resource::<ShipState>().seated_t, cabin::OPEN);
                assert!(app.world().resource::<ShipState>().boarding.is_some());
                app.world_mut()
                    .resource_mut::<ButtonInput<KeyCode>>()
                    .press(KeyCode::KeyW);
                for _ in 0..160 {
                    app.update();
                }
                let ship = app.world().resource::<ShipState>();
                assert!(ship.boarding.is_none());
                assert!(ship.deck.is_some());
                // Ground movement no longer runs in the cockpit, so boarding
                // must finish cleanup without waiting for another ground frame.
                app.update();
                assert_eq!(*app.world().resource::<FlightMode>(), FlightMode::Seated);
                assert_eq!(app.world().resource::<SpaceGame>().fuel_loaded, 1);
                assert!(
                    app.world()
                        .get::<Player>(entity)
                        .unwrap()
                        .jet_entity
                        .is_none()
                );
            }
        }
    }

    #[test]
    fn galaxy_generation_deterministic() {
        let g1 = data::generate_galaxy(12345);
        let g2 = data::generate_galaxy(12345);
        assert_eq!(g1.planets.len(), g2.planets.len());
        for (a, b) in g1.planets.iter().zip(g2.planets.iter()) {
            assert_eq!(a.biome, b.biome);
            assert_eq!(a.pos, b.pos);
            assert_eq!(a.radius, b.radius);
        }
        assert_eq!(g1.station, g2.station);
        assert_eq!(g1.market, g2.market);
    }

    #[test]
    fn galaxy_has_carbon_planet_and_station_clearance() {
        for seed in 1..200u32 {
            let g = data::generate_galaxy(seed);
            assert!(
                g.planets
                    .iter()
                    .any(|p| matches!(p.biome, "lush" | "ocean" | "fungal" | "alien")),
                "seed {seed} 缺少富碳星球"
            );
            for p in &g.planets {
                let c = Vec3::from(p.pos);
                let st = Vec3::from(g.station);
                assert!(st.distance(c) > p.radius + 150.0, "seed {seed} 空间站太近");
            }
        }
    }

    #[test]
    fn neighbor_seeds_deterministic() {
        let a = neighbor_seeds(7777);
        let b = neighbor_seeds(7777);
        assert_eq!(a, b);
        assert!(!a.is_empty());
        let c = neighbor_seeds(999);
        assert!(c.contains(&data::HOME_GALAXY_SEED));
    }

    #[test]
    fn planet_switch_policy_never_archives_old_world_into_new_galaxy() {
        assert_eq!(planet_switch_policy(0, -1, 0), Some(false));
        assert_eq!(planet_switch_policy(0, -1, 3), Some(false));
        assert_eq!(planet_switch_policy(0, 0, 3), Some(true));
        assert_eq!(planet_switch_policy(3, 3, 3), None);
    }

    #[test]
    fn consecutive_warps_preserve_each_galaxys_planet_archive() {
        use bevy::ecs::system::SystemState;
        let mut ecs = bevy::prelude::World::new();
        let mut state: SystemState<(
            Query<(Entity, &factory::Machine, &factory::MachineState)>,
            Query<(Entity, &mut Creature, &Transform)>,
        )> = SystemState::new(&mut ecs);
        let (machines, creatures) = state.get_mut(&mut ecs).unwrap();
        let mut game = SpaceGame::new(data::generate_galaxy(54321));
        game.visited.insert(
            0,
            PlanetArchive {
                seed: 999,
                ..default()
            },
        );
        let world = VoxelWorld::new(42, "lush", 3);
        let spawner = crate::creatures::CreatureSpawner::default();
        // The old scene is not a planet in the current galaxy.
        snapshot_current_planet(&mut game, &world, &machines, &spawner, &creatures);
        assert_eq!(game.visited[&0].seed, 999);
        // Once landed, normal snapshots must still update the archive.
        game.landed_planet = 0;
        snapshot_current_planet(&mut game, &world, &machines, &spawner, &creatures);
        assert_eq!(game.visited[&0].seed, 42);
    }

    #[test]
    fn dead_pilot_recovers_from_space_and_interrupted_warp() {
        for mode in [FlightMode::Space, FlightMode::Warping] {
            let mut app = App::new();
            let mut time = Time::<()>::default();
            time.advance_by(Duration::from_secs(2));
            let game = SpaceGame::new(data::home_galaxy());
            let exit =
                crate::station::station_exit_pos(Vec3::from(game.galaxy.station), game.galaxy.seed);
            app.insert_resource(time)
                .insert_resource(game)
                .insert_resource(mode)
                .insert_resource(ShipState {
                    pulsing: true,
                    speed: 900.0,
                    ..default()
                })
                .insert_resource(WarpAnim {
                    active: true,
                    ..default()
                })
                .insert_resource(SpaceInput {
                    thrust: true,
                    ..default()
                })
                .add_systems(Update, flight_respawn_system);
            let mut player = Player::new(data::Difficulty::Normal);
            player.equipment.equip("oxygen_tank").unwrap();
            assert!(player.damage(100.0));
            let entity = app.world_mut().spawn(player).id();
            app.update();
            let player = app.world().get::<Player>(entity).unwrap();
            assert!(!player.dead);
            assert_eq!(player.pos, exit.as_dvec3());
            assert_eq!(player.stats.o2, 180.0);
            assert_eq!(player.stats.hp, 8.0);
            assert_eq!(*app.world().resource::<FlightMode>(), FlightMode::Space);
            let ship = app.world().resource::<ShipState>();
            assert_eq!(ship.pos, exit.as_dvec3());
            assert_eq!(ship.speed, 0.0);
            assert!(!ship.pulsing);
            assert!(!app.world().resource::<WarpAnim>().active);
            assert!(!app.world().resource::<SpaceInput>().thrust);
        }
    }

    #[test]
    fn ship_class_roll() {
        assert_eq!(data::roll_ship_class(0.0).key, "C");
        assert_eq!(data::roll_ship_class(0.6).key, "B");
        assert_eq!(data::roll_ship_class(0.85).key, "A");
        assert_eq!(data::roll_ship_class(0.99).key, "S");
    }

    #[test]
    fn parked_ship_clears_ground_collision_envelope() {
        let ground_y = 10;
        let y = parked_ship_y(ground_y);
        let ground_top = ground_y as f32 + 1.0;
        assert!(y - SHIP_BOX[1] >= ground_top);
    }

    #[test]
    fn glam_euler_yxz_matches_threejs() {
        // three.js r128 实测：Euler(pitch=0.4, yaw=0.5, roll=0.2, 'YXZ')
        // 生成 q = (0.215738, 0.222044, 0.045896, 0.949762)（= Ry(yaw)*Rx(pitch)*Rz(roll)）
        // glam from_euler(YXZ, yaw, pitch, roll) 必须与之逐分量一致，否则模型滚转方向/合成顺序与 JS 不一致。
        let q = ship_quat(0.5, 0.4, 0.2);
        let expected = Quat::from_xyzw(0.215738, 0.222044, 0.045896, 0.949762);
        let d = (q - expected).length();
        assert!(
            d < 1e-4,
            "glam YXZ mismatch: got {:?} expected {:?} (d={})",
            q,
            expected,
            d
        );
        // 反向：roll 取负（JS 模型 Euler z = -roll）后与 three.js 对照
        let q2 = ship_quat(0.5, 0.4, -0.2);
        let expected2 = Quat::from_xyzw(0.167325, 0.260478, -0.143708, 0.939948);
        let d2 = (q2 - expected2).length();
        assert!(
            d2 < 1e-4,
            "glam YXZ(-roll) mismatch: got {:?} expected {:?} (d={})",
            q2,
            expected2,
            d2
        );
    }

    #[test]
    fn galaxy_name_home() {
        assert_eq!(data::galaxy_name(data::HOME_GALAXY_SEED), "起源星系");
    }

    #[test]
    fn projectile_nose_follows_travel_direction() {
        for dir in [Vec3::NEG_Z, Vec3::X, Vec3::Y, Vec3::new(1.0, 2.0, -3.0)] {
            let dir = dir.normalize();
            let nose = bolt_rotation(dir) * Vec3::NEG_Z;
            assert!(nose.distance(dir) < 1e-5, "{nose:?} vs {dir:?}");
        }
    }

    #[test]
    fn handoff_roundtrip() {
        // 体素坐标 → 太空球面 → 体素坐标（无星球自转时精确互逆）
        let pd = data::DEFAULT_PLANETS[0].clone();
        let s = voxel_scale(&pd);
        let vx = 123.4f32;
        let vz = -45.6f32;
        let vy = 160.0f32;
        let dir = crate::planet_scale::local_to_planet_direction(vx, vz);
        let center = Vec3::from(pd.pos);
        let sp = center + dir * (pd.radius + (vy - data::SEA_Y) * s);
        // 逆映射
        let d = (sp - center).normalize();
        let local = crate::planet_scale::planet_direction_to_local(d);
        let x2 = local.x;
        let z2 = local.y;
        assert!((x2 - vx).abs() < 0.01, "x {x2} vs {vx}");
        assert!((z2 - vz).abs() < 0.01, "z {z2} vs {vz}");
    }

    #[test]
    fn pulse_step_stops_on_station_wall_or_shield() {
        let from = Vec3::new(0., 0., 180.);
        let mut to = Vec3::new(0., 0., -40.);
        assert!(sweep_station(
            from,
            &mut to,
            Vec3::ZERO,
            false,
            data::HOME_GALAXY_SEED
        ));
        assert!(to.z > 86.);
        let mut to = Vec3::new(0., 0., 80.);
        assert!(sweep_station(
            Vec3::Z * 280.,
            &mut to,
            Vec3::ZERO,
            true,
            data::HOME_GALAXY_SEED
        ));
        assert!(to.z > 180.);
    }

    #[test]
    fn ground_prewarms_before_globe_fades() {
        let mode = FlightMode::Atmo;
        assert!(suspend_ground(mode, EXIT_Y.into()));
        assert!(!suspend_ground(mode, HANDOFF_Y.into()));
        assert!(globe_only(mode, HANDOFF_Y.into()));
        assert_eq!(altitude_blend(HANDOFF_Y), 1.);
        assert!(!globe_only(mode, 1100.));
        assert!(!suspend_ground(FlightMode::Planet, 9999.));
    }
    #[test]
    fn swept_reentry_cannot_tunnel_through_shell() {
        assert_eq!(
            entry_fraction(DVec3::X * 20., -DVec3::X * 20., DVec3::ZERO, 5.),
            Some(0.375)
        );
        let center = Vec3::new(10.0, -3.0, 4.0);
        assert!(segment_intersects_sphere(
            center + Vec3::X * 20.0,
            center - Vec3::X * 20.0,
            center,
            5.0,
        ));
        assert!(!segment_intersects_sphere(
            center + Vec3::new(20.0, 10.0, 0.0),
            center + Vec3::new(-20.0, 10.0, 0.0),
            center,
            5.0,
        ));
    }

    #[test]
    fn attitude_roll_is_pure_roll() {
        // A/D 滚转：水平姿态下是纯 roll，不污染俯仰/偏航
        let (np, ny, nr) = integrate_attitude(0.0, 0.0, 0.0, 0.0, 0.0, 0.1);
        assert!(
            np.abs() < 1e-5 && ny.abs() < 1e-5 && (nr - 0.1).abs() < 1e-4,
            "{np} {ny} {nr}"
        );
        // 已有横滚/俯仰时继续滚转仍是纯 roll
        let (np, ny, nr) = integrate_attitude(0.5, 0.3, 0.7, 0.0, 0.0, 0.1);
        assert!(
            (np - 0.3).abs() < 1e-4 && (ny - 0.5).abs() < 1e-4 && (nr - 0.8).abs() < 1e-3,
            "{np} {ny} {nr}"
        );
    }

    #[test]
    fn attitude_mouse_acts_on_local_axes() {
        // 鼠标俯仰作用于机体本地轴：水平姿态下保持正交
        let (np, ny, nr) = integrate_attitude(0.0, 0.0, 0.0, 0.05, 0.1, 0.0);
        assert!(
            (np - 0.1).abs() < 1e-4 && (ny - 0.05).abs() < 1e-4 && nr.abs() < 1e-4,
            "{np} {ny} {nr}"
        );
        // 横滚 90° 后（左滚），本地俯仰增量在欧拉分解中表现为偏航（机头向左）——而非污染 roll
        let (np, ny, nr) =
            integrate_attitude(0.0, 0.0, std::f32::consts::FRAC_PI_2, 0.0, 0.05, 0.0);
        assert!((ny - 0.05).abs() < 2e-3, "yaw {ny}");
        assert!(np.abs() < 2e-3, "pitch {np}");
        assert!((nr - std::f32::consts::FRAC_PI_2).abs() < 2e-3, "roll {nr}");
    }

    #[test]
    fn quat_convention_probe() {
        // 回归：glam `from_euler(YXZ, a, b, c)` = Ry(a)·Rx(b)·Rz(c) ——
        // ship_quat 必须传 (yaw, pitch, roll) 才能与 three.js Euler(pitch,yaw,roll,'YXZ') 一致。
        // （此前传 (pitch, yaw, roll) 导致鼠标俯仰/偏航轴互换、飞行操控错乱）
        let q = Quat::from_euler(EulerRot::YXZ, 0.05, 0.0, 0.0);
        let (axis, ang) = q.to_axis_angle();
        assert!(
            axis.distance(Vec3::Y) < 1e-4 && (ang - 0.05).abs() < 1e-4,
            "{axis:?} {ang}"
        );
        let q2 = Quat::from_euler(EulerRot::YXZ, 0.0, 0.05, 0.0);
        let (axis2, ang2) = q2.to_axis_angle();
        assert!(
            axis2.distance(Vec3::X) < 1e-4 && (ang2 - 0.05).abs() < 1e-4,
            "{axis2:?} {ang2}"
        );
        let q3 = Quat::from_euler(EulerRot::YXZ, 0.0, 0.0, 0.05);
        let (axis3, ang3) = q3.to_axis_angle();
        assert!(
            axis3.distance(Vec3::Z) < 1e-4 && (ang3 - 0.05).abs() < 1e-4,
            "{axis3:?} {ang3}"
        );
        // ship_quat：机头方向与地面 look_dir 公式一致（yaw 绕世界 Y、pitch 绕本地 X）
        let fwd = ship_quat(0.3, 0.2, 0.0) * Vec3::NEG_Z;
        let expect = Vec3::new(
            -0.3f32.sin() * 0.2f32.cos(),
            0.2f32.sin(),
            -0.3f32.cos() * 0.2f32.cos(),
        );
        assert!(fwd.distance(expect) < 1e-4, "{fwd:?} vs {expect:?}");
    }

    #[test]
    fn attitude_mouse_delta_signs() {
        // 鼠标右移 → 偏航减小（与地面 look_system 方向一致）；鼠标上移 → 俯仰增大
        let (_, ny, _) = integrate_attitude(0.0, 0.0, 0.0, -0.01, 0.0, 0.0);
        assert!(ny < 0.0, "right mouse should decrease yaw, got {ny}");
        let (np, _, _) = integrate_attitude(0.0, 0.0, 0.0, 0.0, 0.01, 0.0);
        assert!(np > 0.0, "mouse up should increase pitch, got {np}");
        // A（rollLeft）正 → 向左滚转；D（rollRight）负 → 向右滚转
        let (_, _, nr_a) = integrate_attitude(0.0, 0.0, 0.0, 0.0, 0.0, 0.01);
        let (_, _, nr_d) = integrate_attitude(0.0, 0.0, 0.0, 0.0, 0.0, -0.01);
        assert!(
            nr_a > 0.0 && nr_d < 0.0,
            "A positive roll, D negative roll: {nr_a} {nr_d}"
        );
    }
}
