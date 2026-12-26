//! 空间站 — 顶部悬停泊入 / 站内服务（贸易·购船·换船）/ 离站。

use bevy::prelude::*;

use crate::data;
use crate::quests::{BigMessageEvent, FlagEvent};
use crate::space::station_mesh::{self, station_model_for_seed};
use crate::space::{FlightCamera, FlightMode, SHIP_R, ShipAsset, ShipState, SpaceGame};
use crate::ui::{Panel, UiState};

// ---------- 站体停泊（模型顶部悬停泊入） ----------

const DOCK_PAD_YAW: f32 = 0.0;
/// 泊入触发半径（相对站顶停泊点）。
pub(crate) const STATION_DOCK_R: f32 = 48.0;
/// 悬停泊位高出站顶的高度。
pub(crate) const STATION_HOVER_MARGIN: f32 = 18.0;
/// 站顶离站/读档出口的偏移（相对站顶停泊点）。
const DOCK_EXIT: [f32; 3] = [0.0, STATION_DOCK_R + 22.0, 0.0];

/// 站内存档位置：站顶停泊点上方（读档不再重泊入）。
pub fn station_exit_pos(station_pos: Vec3, seed: u32) -> Vec3 {
    let m = station_model_for_seed(seed);
    m.hover_point(station_pos) + Vec3::from(DOCK_EXIT)
}

/// 访客船停靠休息点：环绕站顶悬停区。
pub fn visitor_pad_world(station_pos: Vec3, index: usize, y: f32, seed: u32) -> Vec3 {
    let m = station_model_for_seed(seed);
    let hover = m.hover_point(station_pos);
    let a = index as f32 * std::f32::consts::TAU / 3.0 + 0.7;
    hover + Vec3::new(a.cos() * 46.0, y, a.sin() * 46.0)
}

#[derive(Resource, Default)]
pub struct StationDefense {
    pub remaining: f32,
    pub warn_cd: f32,
}

impl StationDefense {
    pub fn active(&self) -> bool {
        self.remaining > 0.0
    }

    /// Raise or refresh the shield. Returns true only for the initial alarm.
    pub fn raise(&mut self) -> bool {
        let first = !self.active();
        self.remaining = 10.0;
        first
    }
}

#[derive(Component)]
pub struct StationShield;

#[derive(Component)]
pub struct StationGateLight;

/// Visual-only modular station parts. The collision proxy shares the same layout.
#[derive(Component)]
pub struct StationModule;

/// Station collision in metre-sized local coordinates. Leave the spaces
/// between the spokes navigable, even with the largest class of freighter.
pub fn resolve_station_collision(
    pos: &mut Vec3,
    station_pos: Vec3,
    shield_up: bool,
    seed: u32,
) -> bool {
    if shield_up {
        let center = station_pos + Vec3::new(0., 20., -20.);
        let delta = *pos - center;
        if delta.length_squared() < 213.0 * 213.0 {
            *pos = center + delta.try_normalize().unwrap_or(Vec3::Y) * 213.;
            return true;
        }
    }
    let mut local = *pos - station_pos;
    if station_model_for_seed(seed).resolve(&mut local, SHIP_R) {
        *pos = station_pos + local;
        return true;
    }
    false
}

/// Sweep the actual path, clipped to the air above the pad. At pulse speed
/// a frame can cross the entire 96 u capture volume. Contacts underneath
/// the deck must never pull a ship through the tower.
pub(crate) fn dock_entry(from: Vec3, to: Vec3, station_pos: Vec3, seed: u32) -> Option<Vec3> {
    let pad = station_model_for_seed(seed).hover_point(station_pos);
    let min_y = pad.y - STATION_HOVER_MARGIN + SHIP_R;
    if from.y.max(to.y) < min_y {
        return None;
    }
    let start = if from.y < min_y {
        from.lerp(to, (min_y - from.y) / (to.y - from.y))
    } else {
        from
    };
    let fraction = crate::space::entry_fraction(
        start.as_dvec3(),
        to.as_dvec3(),
        pad.as_dvec3(),
        STATION_DOCK_R.into(),
    )?;
    let contact = start.lerp(to, fraction as f32);
    (contact.y >= min_y - 1e-4).then_some(contact)
}

#[cfg(test)]
pub fn station_dock_zone(ship_pos: &Vec3, station_pos: Vec3, seed: u32) -> bool {
    dock_entry(*ship_pos, *ship_pos, station_pos, seed).is_some()
}

// ---------- 站内状态 ----------

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum StationPhase {
    #[default]
    Idle,
    Dock,
    Parked,
    Leave,
}

#[derive(Clone, Debug)]
pub struct BuyOffer {
    pub cls: String,
    pub model: String,
    pub price: i32,
    pub pilot_name: String,
}

#[derive(Clone, Debug)]
pub struct PilotNpc {
    pub pos: Vec3,
    pub name: String,
    pub cls: String,
    pub model: String,
    pub price: i32,
    pub entity: Option<Entity>,
    pub ship_entity: Option<Entity>,
    /// 停靠休息剩余秒数；归零即离站。
    pub rest: f32,
}

#[derive(Resource)]
pub struct StationState {
    pub phase: StationPhase,
    pub t: f32,
    start: Vec3,
    entry_attitude: Option<Quat>,
    pub dur: f32,
    pub pad: Vec3,
    pub pad_yaw: f32,
    pub offers: Vec<BuyOffer>,
    pub pilots: Vec<PilotNpc>,
    pub station_pos: Vec3,
    pub seed: u32,
    /// 游商船离站后的补位倒计时。
    pub pilot_respawn: f32,
}

impl Default for StationState {
    fn default() -> Self {
        Self {
            phase: StationPhase::Idle,
            t: 0.0,
            start: Vec3::ZERO,
            entry_attitude: None,
            dur: 1.0,
            pad: Vec3::ZERO,
            pad_yaw: DOCK_PAD_YAW,
            offers: Vec::new(),
            pilots: Vec::new(),
            station_pos: Vec3::ZERO,
            seed: 0,
            pilot_respawn: 0.0,
        }
    }
}

/// 构建泊入状态：飞船靠近站顶即泊入，悬停在站顶上方（不强制进机库/落地）。
pub fn begin_dock(
    mode: &mut FlightMode,
    ship_pos: &Vec3,
    yaw: f32,
    station_pos: Vec3,
    seed: u32,
) -> StationState {
    let m = station_model_for_seed(seed);
    let hover = m.hover_point(station_pos);
    let mut st = StationState {
        phase: StationPhase::Dock,
        t: 0.0,
        station_pos,
        seed,
        pad_yaw: yaw,
        ..default()
    };
    st.pad = hover;
    st.start = *ship_pos;
    st.dur = 1.6;
    st.offers = roll_offers(station_pos);
    st.pilots = build_pilots(&st.offers, station_pos, seed);
    *mode = FlightMode::Station;
    st
}

fn roll_offers(station_pos: Vec3) -> Vec<BuyOffer> {
    let mut rnd = crate::rng::Rng::new(station_pos.x.to_bits() ^ 0xC0FFEE);
    let mut out = Vec::new();
    let names = [
        "游商·卡洛",
        "飞手·薇拉",
        "老练的走私客",
        "星途旅人·顿",
        "佣兵·赤羽",
        "货运队长·穆",
    ];
    for _ in 0..3 {
        let cls = data::roll_ship_class(rnd.next());
        let model = data::SHIP_MODEL_NAMES[rnd.range(data::SHIP_MODEL_NAMES.len())].0;
        let price =
            ((cls.price as f32 * (0.88 + rnd.next() * 0.28) / 100.0).round() * 100.0) as i32;
        out.push(BuyOffer {
            cls: cls.key.to_string(),
            model: model.to_string(),
            price,
            pilot_name: names[rnd.range(names.len())].to_string(),
        });
    }
    out
}

fn build_pilots(offers: &[BuyOffer], station_pos: Vec3, seed: u32) -> Vec<PilotNpc> {
    let m = station_model_for_seed(seed);
    let hover = m.hover_point(station_pos);
    let mut out = Vec::new();
    for (i, o) in offers.iter().enumerate() {
        // Use alternate sectors. The three radial lanes in visitor_pad_world
        // remain available to independent incoming traffic.
        let a = (i as f32 + 0.5) * std::f32::consts::TAU / 3.0 + 0.7;
        let rest = hover + Vec3::new(a.cos() * 46.0, 6.0 + i as f32 * 5.0, a.sin() * 46.0);
        out.push(PilotNpc {
            pos: rest,
            name: o.pilot_name.clone(),
            cls: o.cls.clone(),
            model: o.model.clone(),
            price: o.price,
            entity: None,
            ship_entity: None,
            rest: 45.0 + i as f32 * 15.0,
        });
    }
    out
}

/// Spawn only the four batched station meshes and the shield.
pub fn spawn_station_model(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    mats: &mut Assets<StandardMaterial>,
    pos: Vec3,
    galaxy_seed: u32,
) -> Entity {
    let root = commands
        .spawn((
            Transform::from_translation(pos),
            Visibility::default(),
            crate::InGame,
        ))
        .id();
    station_model_for_seed(galaxy_seed).spawn(commands, meshes, mats, root);

    let shield = commands
        .spawn((
            Mesh3d(meshes.add(Sphere::new(213.0))),
            MeshMaterial3d(mats.add(StandardMaterial {
                base_color: Color::srgba(0.25, 0.65, 1.0, 0.0),
                emissive: LinearRgba::new(0.1, 0.45, 1.0, 1.0),
                unlit: true,
                alpha_mode: AlphaMode::Add,
                cull_mode: None,
                ..default()
            })),
            Transform::from_xyz(0.0, 20.0, -20.0),
            Visibility::Hidden,
            StationShield,
            crate::InGame,
        ))
        .id();
    commands.entity(root).add_child(shield);

    root
}

/// Shield countdown and visual state. Gate lights switch to a flashing red
/// warning while docking clearance is suspended.
pub fn station_defense_system(
    time: Res<Time>,
    mut defense: ResMut<StationDefense>,
    mut shield: Query<(&MeshMaterial3d<StandardMaterial>, &mut Visibility), With<StationShield>>,
    gates: Query<&MeshMaterial3d<StandardMaterial>, With<StationGateLight>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut big_ev: MessageWriter<BigMessageEvent>,
    mut commands: Commands,
    sfx: Res<crate::audio::Sfx>,
    game: Res<SpaceGame>,
) {
    let was_active = defense.active();
    if defense.remaining > 0.0 {
        defense.remaining = (defense.remaining - time.delta_secs()).max(0.0);
    }
    defense.warn_cd = (defense.warn_cd - time.delta_secs()).max(0.0);
    let active = defense.active();
    let pulse = 0.12 + (time.elapsed_secs() * 6.0).sin() * 0.035;
    // Idle shields must not dirty the material pool every frame.
    if !active && !was_active {
        return;
    }
    for (material, mut visibility) in &mut shield {
        *visibility = if active {
            Visibility::Visible
        } else {
            Visibility::Hidden
        };
        if let Some(mut mat) = materials.get_mut(material.0.id()) {
            mat.base_color.set_alpha(if active { pulse } else { 0.0 });
        }
    }
    for material in &gates {
        if let Some(mut mat) = materials.get_mut(material.0.id()) {
            if active {
                let flash = 0.55 + 0.45 * (time.elapsed_secs() * 9.0).sin();
                mat.base_color = Color::srgb(1.0, 0.18 * flash, 0.12 * flash);
                mat.emissive = LinearRgba::new(1.0, 0.04, 0.02, 1.0) * 2.5;
            } else {
                mat.base_color = Color::linear_rgb(0.08, 1.41, 1.54);
                mat.emissive = LinearRgba::BLACK;
            }
        }
    }
    if was_active && !active {
        big_ev.write(BigMessageEvent {
            title: "空间站防护盾解除".into(),
            sub: "准入已恢复".into(),
            dur: 2.2,
        });
        crate::audio::play_spatial(
            &mut commands,
            sfx.scan.clone(),
            Vec3::from(game.galaxy.station) + Vec3::new(0.0, 20.0, -20.0),
            0.45,
            None,
        );
    }
}

/// The arc stays above the straight-line path, even on a low side entry.
fn approach(start: Vec3, pad: Vec3, t: f32) -> Vec3 {
    let rise = (pad.distance(start) * 0.22).min(9.);
    start.lerp(pad, t) + Vec3::Y * (4. * t * (1. - t) * rise)
}

/// Ease from the chase boom to a high three-quarter view over the pad.
fn dock_camera(pos: Vec3, yaw: f32, reveal: f32) -> FlightCamera {
    let orbit = Quat::from_rotation_y(yaw + reveal * 1.04);
    let offset = orbit * Vec3::new(0., 3.2 + 5.1 * reveal, 11. + reveal * 2.);
    let look = orbit * Quat::from_rotation_x(-0.58 * reveal);
    FlightCamera::set(pos + offset, look, 75. - reveal * 19.)
}

// ---------- 换船 ----------

#[derive(Message)]
pub struct ShipSwitchEvent {
    pub cls: String,
    pub model: String,
    /// Some(i)：与车库第 i 艘交换；None：购买新船（旧船入库）
    pub garage_idx: Option<usize>,
}

pub fn ship_switch_system(
    mut ev: MessageReader<ShipSwitchEvent>,
    mut ship_asset: ResMut<ShipAsset>,
    mut ship_state: ResMut<ShipState>,
    mut game: ResMut<SpaceGame>,
    mut ship_library: ResMut<crate::space::ShipLibrary>,
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
) {
    for e in ev.read() {
        let old = ship_asset.data.clone();
        let new_data = match e.garage_idx {
            Some(i) => {
                let Some(stored) = game.garage.get(i).cloned() else {
                    continue;
                };
                if let Some(slot) = game.garage.get_mut(i) {
                    *slot = old.clone();
                }
                stored
            }
            None => {
                let name = data::SHIP_MODEL_NAMES
                    .iter()
                    .find(|(k, _)| *k == e.model)
                    .map(|(_, n)| n.to_string())
                    .unwrap_or_else(|| "新飞船".into());
                let fresh = crate::save::ShipSave {
                    beds: [None; 4],
                    model: e.model.clone(),
                    cls: e.cls.clone(),
                    name,
                    inv: vec![None; data::ship_class_by_key(&e.cls).slots],
                };
                // Cargo belongs to its ship. Buying a new hull stores the old
                // ship (with its cargo) in the garage and starts with an empty
                // hold instead of duplicating the old cargo into both ships.
                game.garage.push(old.clone());
                fresh
            }
        };
        let cls = data::ship_class_by_key(&new_data.cls);
        let pos = ship_state.pos;
        let yaw = ship_state.yaw;
        if let Some(old_e) = ship_asset.entity.take() {
            commands.entity(old_e).despawn();
        }
        let ent = ship_library.spawn(
            &mut commands,
            &mut meshes,
            &mut mats,
            pos.as_vec3(),
            yaw,
            cls,
            &new_data.model,
        );
        ship_asset.entity = Some(ent);
        ship_asset.data = new_data;
        // 船体生命随等级（JS VIS_HP）
        ship_state.hp = crate::space::vis_hp(cls.key);
        ship_state.hp_max = crate::space::vis_hp(cls.key);
        ship_state.fire_cd = 0.0;
    }
}

// ---------- 主系统 ----------

#[allow(clippy::too_many_arguments)]
pub fn station_system(
    focus: crate::ui::InputFocus,
    time: Res<Time>,
    mut next_mode: ResMut<FlightMode>,
    mut ship: ResMut<ShipState>,
    mut st: ResMut<StationState>,
    keys: Res<ButtonInput<KeyCode>>,
    mut ui_state: ResMut<UiState>,
    mut flight_cam: ResMut<FlightCamera>,
    mut flag_ev: MessageWriter<FlagEvent>,
    mut big_ev: MessageWriter<BigMessageEvent>,
    mut commands: Commands,
    sfx: Res<crate::audio::Sfx>,
) {
    if *next_mode != FlightMode::Station {
        // Do not clear a fresh interaction prompt written by LateSpaceInput.
        if st.phase == StationPhase::Idle && st.pilots.is_empty() {
            return;
        }
        ui_state.prompt = None;
        // 离站清理：游商船全清
        for pil in st.pilots.iter_mut() {
            if let Some(e) = pil.ship_entity.take() {
                commands.entity(e).despawn();
            }
        }
        st.pilots.clear();
        st.phase = StationPhase::Idle;
        return;
    }
    let dt = time.delta_secs();
    // 游商船停靠休息：休息结束离站，稍后补位再来
    st.pilot_respawn -= dt;
    let mut need_respawn = false;
    for pil in st.pilots.iter_mut() {
        if let Some(e) = pil.ship_entity {
            pil.rest -= dt;
            if pil.rest <= 0.0 {
                commands.entity(e).despawn();
                pil.ship_entity = None;
                need_respawn = true;
            }
        }
    }
    if need_respawn {
        st.pilot_respawn = 55.0;
    }
    match st.phase {
        StationPhase::Dock => {
            ui_state.prompt = None;
            st.t += dt / st.dur;
            let t = st.t.min(1.0);
            let ease = t * t * (3.0 - 2.0 * t);
            ship.pos = approach(st.start, st.pad, ease).as_dvec3();
            let entry = *st.entry_attitude.get_or_insert_with(|| {
                crate::space::ship_quat(
                    ship.yaw,
                    ship.pitch,
                    ship.roll + ship.cam_roll + ship.vis_bank,
                )
            });
            ship.speed = 0.;
            ship.pulsing = false;
            ship.pulse_charge = 0.;
            ship.vis_bank = 0.;
            ship.cam_roll = 0.;
            let q = entry.slerp(Quat::from_rotation_y(st.pad_yaw), ease);
            (ship.yaw, ship.pitch, ship.roll) = q.to_euler(EulerRot::YXZ);
            *flight_cam = dock_camera(ship.pos.as_vec3(), st.pad_yaw, ease);
            if t >= 1.0 {
                ship.pos = (st.pad).as_dvec3();
                st.phase = StationPhase::Parked;
                crate::audio::play(&mut commands, sfx.dock.clone(), 0.58, None);
                flag_ev.write(FlagEvent {
                    flag: "docked".into(),
                });
                big_ev.write(BigMessageEvent {
                    title: "已停泊".into(),
                    sub: "E 空间站服务 · W 离站".into(),
                    dur: 2.4,
                });
            }
        }
        StationPhase::Parked => {
            ship.pos = (st.pad).as_dvec3();
            ship.yaw = st.pad_yaw;
            *flight_cam = dock_camera(st.pad, st.pad_yaw, 1.);
            ui_state.prompt = Some("[E] 空间站服务 · W 离站".into());
            if focus.blocked(&ui_state) {
                ui_state.prompt = None;
                return;
            }
            if keys.just_pressed(KeyCode::KeyE) {
                ui_state.panel = Panel::Station;
                crate::audio::play(&mut commands, sfx.click.clone(), 0.5, None);
            } else if keys.just_pressed(KeyCode::KeyW) {
                // 离站升到泊入判定区（半径 48）之外，避免立即再次触发泊入
                st.dur = 1.8;
                st.t = 0.0;
                st.phase = StationPhase::Leave;
            }
        }
        StationPhase::Leave => {
            ui_state.prompt = None;
            st.t += dt / st.dur;
            let t = st.t.min(1.0);
            let ease = t * t * (3.0 - 2.0 * t);
            ship.pos = (st.pad + Vec3::from(DOCK_EXIT) * ease).as_dvec3();
            ship.yaw = st.pad_yaw;
            *flight_cam = dock_camera(ship.pos.as_vec3(), st.pad_yaw, 1. - ease);
            if t >= 1.0 {
                st.phase = StationPhase::Idle;
                ship.speed = 30.0;
                *next_mode = FlightMode::Space;
                crate::audio::play(&mut commands, sfx.takeoff.clone(), 0.5, None);
            }
        }
        StationPhase::Idle => {}
    }
}

/// 站内游商船：停靠站顶周围休息（不再卖船，也不再生成人形 NPC）。
pub fn station_npc_spawn_system(
    mode: Res<FlightMode>,
    mut st: ResMut<StationState>,
    mut ship_library: ResMut<crate::space::ShipLibrary>,
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
) {
    if *mode != FlightMode::Station || st.phase != StationPhase::Parked {
        return;
    }
    if st.pilot_respawn > 0.0 {
        return;
    }
    let pad = st.pad;
    for (i, pil) in st.pilots.iter_mut().enumerate() {
        if pil.ship_entity.is_some() {
            continue;
        }
        let cls = data::ship_class_by_key(&pil.cls);
        let ship_e = ship_library.spawn(
            &mut commands,
            &mut meshes,
            &mut mats,
            pil.pos,
            (pil.pos.x - pad.x).atan2(pil.pos.z - pad.z),
            cls,
            &pil.model,
        );
        pil.ship_entity = Some(ship_e);
        pil.rest = 45.0 + i as f32 * 15.0;
    }
}

// ---------- Plugin ----------

/// Station plugin: docking state machine, defense, visitors and ship switching.
pub struct StationPlugin;

impl Plugin for StationPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<ShipSwitchEvent>()
            .init_resource::<StationState>()
            .init_resource::<StationDefense>()
            .add_systems(
                Update,
                (
                    station_system,
                    station_defense_system,
                    station_mesh::rotate,
                    station_npc_spawn_system,
                    ship_switch_system,
                )
                    .chain()
                    .in_set(crate::schedule::GameSet::LateStation)
                    .run_if(in_state(crate::schedule::GameState::Playing)),
            );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn capture_at_pulse_speed_never_drags_the_ship_through_the_tower() {
        let station = Vec3::new(416., -68., 1800.);
        for seed in [data::HOME_GALAXY_SEED, 0, 1, 2] {
            let model = station_model_for_seed(seed);
            let pad = model.hover_point(station);
            let across = Vec3::X * 126.;
            let hit = dock_entry(pad - across, pad + across, station, seed).unwrap();
            assert!((hit.x - pad.x + STATION_DOCK_R).abs() < 0.001);
            let below = pad - Vec3::Y * (STATION_HOVER_MARGIN + 1.);
            assert!(dock_entry(below - across, below + across, station, seed).is_none());
            let side = below - Vec3::X * 37.;
            let side_entry = dock_entry(side, side + Vec3::Y * 75., station, seed).unwrap();
            for i in 0..=60 {
                let mut point = approach(side_entry, pad, i as f32 / 60.) - station;
                assert!(!model.resolve(&mut point, SHIP_R));
            }
        }
    }

    #[test]
    fn trader_ships_never_overlap_traffic_lanes() {
        let station = Vec3::ZERO;
        let seed = data::HOME_GALAXY_SEED;
        for pilot in build_pilots(&roll_offers(station), station, seed) {
            for lane in 0..3 {
                let pad = visitor_pad_world(station, lane, 3., seed);
                assert!(pilot.pos.xz().distance(pad.xz()) > 2. * SHIP_R);
            }
        }
    }
}
