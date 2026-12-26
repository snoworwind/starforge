//! Player controller — port of js/player.js (movement, jetpack, liquid, mining laser,
//! placement, hotbar, drops, survival stats).

use crate::audio;
use crate::creatures::{Creature, spawn_drop};
use crate::data::{self, CHARGE_DEFS, Difficulty, DropEntry, ids};
use crate::inventory::{Inventory, Slot};
use crate::schedule::{GameSet, GameState, ground_mode};
use crate::space::FlightMode;
use crate::ui::{Ghost, UiState};
use crate::world::World;
use bevy::ecs::schedule::common_conditions::not;
use bevy::input::mouse::{
    AccumulatedMouseMotion, AccumulatedMouseScroll, MouseScrollPixelsPerLine, MouseScrollUnit,
};
use bevy::math::DVec3;
use bevy::prelude::*;
use bevy::window::{CursorGrabMode, CursorOptions};

pub const W: f32 = 0.3;
pub const H: f32 = 1.8;
pub const EYE: f32 = 1.62;
pub const JETPACK_CEILING: f64 = data::WORLD_H as f64 + 32.0;
const COYOTE_TIME: f32 = 0.12;
const JUMP_BUFFER: f32 = 0.15;
const MINING_PERIOD: f32 = 0.22;
const MAX_PHYSICS_DT: f32 = 0.1;

/// Test launches keep the desktop cursor available instead of capturing it
/// for first-person look. Inserted only for explicit test/play harness modes.
#[derive(Resource, Default)]
pub(crate) struct CursorCaptureDisabled;

#[derive(Clone, Debug)]
pub struct Stats {
    pub hp: f32,
    pub shield: f32,
    pub o2: f32,
    pub haz: f32,
    pub jet: f32,
    pub laser: f32,
    pub satiety: f32,
}

impl Stats {
    pub fn full() -> Self {
        Self {
            hp: 8.0,
            shield: 6.0,
            o2: 100.0,
            haz: 100.0,
            jet: 100.0,
            laser: 100.0,
            satiety: 100.,
        }
    }
    pub fn get(&self, name: &str) -> f32 {
        match name {
            "satiety" => self.satiety,
            "hp" => self.hp,
            "shield" => self.shield,
            "o2" => self.o2,
            "haz" => self.haz,
            "jet" => self.jet,
            _ => self.laser,
        }
    }
    pub fn get_mut(&mut self, name: &str) -> &mut f32 {
        match name {
            "satiety" => &mut self.satiety,
            "hp" => &mut self.hp,
            "shield" => &mut self.shield,
            "o2" => &mut self.o2,
            "haz" => &mut self.haz,
            "jet" => &mut self.jet,
            _ => &mut self.laser,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Mining {
    pub target: [i32; 3],
    pub prog: f32,
    pub dig_sound_t: f32,
    normal: Vec3,
}

impl Mining {
    /// Changing the target resets block damage, but the tool keeps its beat.
    fn advance(
        active: &mut Option<Self>,
        target: [i32; 3],
        normal: Vec3,
        damage: f32,
        dt: f32,
    ) -> (f32, bool) {
        let first = active.is_none();
        let m = active.get_or_insert(Self {
            target,
            normal,
            prog: 0.0,
            dig_sound_t: 0.0,
        });
        if m.target != target {
            m.target = target;
            m.prog = 0.0;
        }
        m.normal = normal;
        m.prog = (m.prog + damage).min(1.0);
        m.dig_sound_t += dt;
        let strike = first || m.dig_sound_t >= MINING_PERIOD;
        m.dig_sound_t %= MINING_PERIOD;
        (m.prog, strike)
    }
}

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Equipment {
    pub suit: Option<String>,
    pub life_support: Option<String>,
    pub tool: Option<String>,
    pub defense: Option<String>,
}

impl Equipment {
    fn slot_mut(&mut self, slot: &str) -> Option<&mut Option<String>> {
        match slot {
            "suit" => Some(&mut self.suit),
            "life_support" => Some(&mut self.life_support),
            "tool" => Some(&mut self.tool),
            "defense" => Some(&mut self.defense),
            _ => None,
        }
    }

    pub fn equipped(&self) -> impl Iterator<Item = &String> {
        [
            self.suit.as_ref(),
            self.life_support.as_ref(),
            self.tool.as_ref(),
            self.defense.as_ref(),
        ]
        .into_iter()
        .flatten()
    }

    pub fn bonus(&self, effect: &str) -> f32 {
        self.equipped()
            .filter_map(|key| data::item_by_key(key))
            .filter_map(|item| item.equipment)
            .filter(|bonus| bonus.effect == effect)
            .map(|bonus| bonus.amount)
            .sum()
    }

    pub fn equip(&mut self, item: &str) -> Result<Option<String>, &'static str> {
        let bonus = data::item_by_key(item)
            .and_then(|item| item.equipment)
            .ok_or("该物品不是装备")?;
        let slot = self.slot_mut(bonus.slot).ok_or("未知装备槽")?;
        Ok(slot.replace(item.to_string()))
    }

    pub fn take_slot(&mut self, slot_name: &str) -> Option<String> {
        self.slot_mut(slot_name).and_then(Option::take)
    }

    pub fn sanitize(&mut self) {
        for (slot_name, equipped) in [
            ("suit", &mut self.suit),
            ("life_support", &mut self.life_support),
            ("tool", &mut self.tool),
            ("defense", &mut self.defense),
        ] {
            let valid = equipped
                .as_deref()
                .and_then(data::item_by_key)
                .and_then(|item| item.equipment)
                .is_some_and(|bonus| bonus.slot == slot_name);
            if !valid {
                *equipped = None;
            }
        }
    }
}

/// Presentation sample after movement, flight and planet transitions. Simulation
/// and save files continue to own the full precision authoritative position.
#[derive(Component, Default, Clone, Copy, PartialEq)]
pub(crate) struct PlayerView {
    pub pos: DVec3,
    pub yaw: f32,
}
/// Small, read-only HUD values. Never copy slots, item strings or ownership IDs.
#[derive(Component, Default, PartialEq)]
pub(crate) struct SupplyView {
    pub medkits: i32,
    pub fuel: i32,
    pub cells: i32,
    pub tritium: i32,
}
#[derive(Component, Default, PartialEq)]
pub(crate) struct VitalView {
    pub dead: bool,
    pub pool: f32,
    pub play_time: f32,
    pub on_ground: bool,
    pub in_liquid: bool,
}
fn publish_view(mut players: Query<(&Player, &mut PlayerView, &mut SupplyView, &mut VitalView)>) {
    for (p, mut view, mut supplies, mut vitals) in &mut players {
        view.set_if_neq(PlayerView {
            pos: p.pos,
            yaw: p.yaw,
        });
        let mut next = SupplyView::default();
        for stack in p.inv.slots.iter().flatten() {
            match stack.item.as_str() {
                "medkit" => next.medkits = next.medkits.saturating_add(stack.n.max(0)),
                "fuel" => next.fuel = next.fuel.saturating_add(stack.n.max(0)),
                "warpcell" => next.cells = next.cells.saturating_add(stack.n.max(0)),
                "tritium" => next.tritium = next.tritium.saturating_add(stack.n.max(0)),
                _ => (),
            }
        }
        supplies.set_if_neq(next);
        vitals.set_if_neq(VitalView {
            dead: p.dead,
            pool: p.stats.hp + p.stats.shield,
            play_time: p.play_time,
            on_ground: p.on_ground,
            in_liquid: p.in_liquid,
        });
    }
}

#[derive(Component, Default)]
pub(crate) struct MotionEffects {
    generation: u64,
    jet_fx_t: f32,
    left_nozzle: bool,
    water_fx_t: f32,
    step_t: f32,
    left_step: bool,
    pub(crate) stride_phase: f32,
    pub(crate) ground_distance: f32,
}
#[derive(Component, Default)]
pub(crate) struct ToolFeedback {
    generation: u64,
    no_laser_t: f32,
}
#[derive(Component, Default)]
pub(crate) struct SurvivalTimers {
    generation: u64,
    dmg_acc: f32,
    haz_beep_t: f32,
}

#[derive(Component)]
#[require(
    PlayerView,
    SupplyView,
    VitalView,
    MotionEffects,
    ToolFeedback,
    SurvivalTimers
)]
pub struct Player {
    pub pos: DVec3,
    pub vel: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    pub on_ground: bool,
    pub was_ground: bool,
    pub in_liquid: bool,
    pub stats: Stats,
    pub inv: Inventory,
    pub equipment: Equipment,
    pub hot_idx: i32, // -1 = mining laser
    pub mining: Option<Mining>,
    /// Shared by the damage pass, the beam and the shoulder camera.
    laser_reach: Option<f32>,
    /// Precision walk protects supported feet at construction edges.
    pub precision_walk: bool,
    control_generation: u64,
    life_generation: u64,
    pub dead: bool,
    pub respawn_timer: f32,
    pub difficulty: Difficulty,
    pub place_dir: Option<u8>,
    pub credits: i32,
    pub jet_entity: Option<Entity>,
    pub toasts: Vec<(String, f32)>,
    pub play_time: f32,
    pub appearance: crate::save::Appearance,
    /// 离开地面后的跳跃宽限时间（土狼时间），让边缘起跳更宽容。
    pub coyote_t: f32,
    /// 落地前按下的跳跃输入缓存。
    pub jump_buffer_t: f32,
    /// 当前脚下材质，用于脚步音效与粒子。
    pub surface: crate::particles::FootSurface,
    pub was_in_liquid: bool,
    /// Speed at actual ground contact, latched for one frame (including buffered hops).
    pub last_fall_speed: f32,
}

impl Player {
    pub fn new(difficulty: Difficulty) -> Self {
        Self {
            pos: DVec3::new(96.5, 42.0, 96.5),
            vel: Vec3::ZERO,
            yaw: 0.0,
            pitch: 0.0,
            on_ground: false,
            was_ground: false,
            in_liquid: false,
            stats: Stats::full(),
            inv: Inventory::default(),
            equipment: Equipment::default(),
            hot_idx: -1,
            mining: None,
            laser_reach: None,
            precision_walk: false,
            control_generation: 0,
            life_generation: 0,
            dead: false,
            respawn_timer: 0.0,
            difficulty,
            place_dir: None,
            credits: 0,
            jet_entity: None,
            toasts: Vec::new(),
            play_time: 0.0,
            appearance: crate::save::Appearance::default(),
            coyote_t: 0.0,
            jump_buffer_t: 0.0,
            surface: crate::particles::FootSurface::Grass,
            was_in_liquid: false,
            last_fall_speed: 0.0,
        }
    }

    pub fn eat(&mut self, index: usize) -> bool {
        if self.dead {
            return false;
        }
        let Some(stack) = self.inv.slots.get(index).and_then(Option::as_ref) else {
            return false;
        };
        let Some((food, heal, air)) = data::nutrition(&stack.item) else {
            return false;
        };
        let max_air = self.stat_max("o2");
        if self.stats.satiety >= 100.
            && (heal == 0. || self.stats.hp >= self.stat_max("hp"))
            && (air == 0. || self.stats.o2 >= max_air)
        {
            return false;
        }
        if self.inv.take_from_slot(index, 1).is_none() {
            return false;
        }
        self.stats.satiety = (self.stats.satiety + food).min(100.);
        self.stats.hp = (self.stats.hp + heal).min(self.stat_max("hp"));
        self.stats.o2 = (self.stats.o2 + air).min(max_air);
        true
    }
    pub fn creative(&self) -> bool {
        self.difficulty == Difficulty::Creative
    }

    pub fn forward(&self) -> Vec3 {
        Vec3::new(-self.yaw.sin(), 0.0, -self.yaw.cos())
    }

    pub(crate) fn firing_laser(&self) -> bool {
        self.laser_reach.is_some()
    }

    pub fn look_dir(&self) -> Vec3 {
        Vec3::new(
            -self.yaw.sin() * self.pitch.cos(),
            self.pitch.sin(),
            -self.yaw.cos() * self.pitch.cos(),
        )
    }

    pub fn eye(&self) -> Vec3 {
        self.eye64().as_vec3()
    }

    pub fn eye64(&self) -> DVec3 {
        self.pos + DVec3::Y * f64::from(EYE)
    }

    /// Auto placement direction from yaw: 0=E(+X),1=S(+Z),2=W(-X),3=N(-Z).
    pub fn auto_dir(&self) -> u8 {
        let fx = -self.yaw.sin();
        let fz = -self.yaw.cos();
        if fx.abs() > fz.abs() {
            if fx > 0.0 { 0 } else { 2 }
        } else if fz > 0.0 {
            1
        } else {
            3
        }
    }

    pub fn effective_dir(&self) -> u8 {
        self.place_dir.unwrap_or_else(|| self.auto_dir())
    }

    pub fn hot_slot(&self) -> Option<usize> {
        if self.hot_idx < 0 {
            None
        } else {
            let idx = self.hot_idx as usize;
            (idx < self.inv.slots.len()).then_some(idx)
        }
    }

    pub fn selected_item(&self) -> Option<&Slot> {
        self.hot_slot().and_then(|i| self.inv.slots[i].as_ref())
    }

    pub fn toast(&mut self, text: impl Into<String>) {
        self.toasts.push((text.into(), 3.0));
    }

    pub fn respawn_at(&mut self, pos: Vec3) {
        self.pos = pos.as_dvec3();
        self.vel = Vec3::ZERO;
        self.stats = Stats::full();
        self.stats.o2 = self.stat_max("o2");
        self.stats.shield = self.stat_max("shield");
        self.dead = false;
        self.respawn_timer = 0.0;
        self.life_generation = self.life_generation.wrapping_add(1);
        self.reset_controls();
        self.on_ground = false;
        self.was_ground = false;
        self.in_liquid = false;
        self.was_in_liquid = false;
    }

    fn reset_controls(&mut self) {
        self.control_generation = self.control_generation.wrapping_add(1);
        self.laser_reach = None;
        self.precision_walk = false;
        self.coyote_t = 0.0;
        self.jump_buffer_t = 0.0;
        self.last_fall_speed = 0.0;
        self.mining = None;
    }

    fn take_jump(&mut self) -> bool {
        if self.jump_buffer_t <= 0.0
            || (!self.on_ground && self.coyote_t <= 0.0)
            || self.dead
            || self.in_liquid
        {
            return false;
        }
        self.vel.y = 7.4;
        self.on_ground = false;
        self.coyote_t = 0.0;
        self.jump_buffer_t = 0.0;
        true
    }

    /// Apply damage: shield first, then hp. Returns true if the player died.
    pub fn damage(&mut self, n: f32) -> bool {
        if self.dead || !n.is_finite() || n <= 0.0 || self.creative() {
            return false;
        }
        let mut rem = n;
        let shield_take = rem.min(self.stats.shield);
        self.stats.shield -= shield_take;
        rem -= shield_take;
        self.stats.hp -= rem;
        if self.stats.hp <= 0.0 {
            self.stats.hp = 0.0;
            self.dead = true;
            self.respawn_timer = 1.8;
            return true;
        }
        false
    }

    /// Charge a system from inventory items (CHARGE_DEFS).
    pub fn can_charge(&self, system: &str) -> bool {
        let Some(def) = CHARGE_DEFS.iter().find(|d| d.0 == system) else {
            return false;
        };
        let max = self.stat_max(system);
        self.stats.get(system) < max - 0.01 && self.inv.count_item(def.1) >= def.2
    }

    pub fn charge(&mut self, system: &str) -> bool {
        let Some(def) = CHARGE_DEFS.iter().find(|d| d.0 == system) else {
            return false;
        };
        if !self.can_charge(system) {
            return false;
        }
        self.inv.remove_item(def.1, def.2);
        let max = self.stat_max(system);
        *self.stats.get_mut(system) = (self.stats.get(system) + def.3).min(max);
        true
    }

    pub fn stat_max(&self, system: &str) -> f32 {
        match system {
            "hp" => 8.0,
            "shield" => 6.0 + self.equipment.bonus("shield_capacity"),
            "o2" => 100.0 + self.equipment.bonus("o2_capacity"),
            _ => 100.0,
        }
    }

    pub fn hazard_resistance(&self, hazard: &str) -> f32 {
        self.equipment
            .bonus(&format!("{hazard}_resist"))
            .clamp(0.0, 0.9)
    }
}

// ---------- Input / look ----------

/// A radial commit still owns its final mouse delta. Without the release check
/// the closing gesture turns the player and can also place a block.
pub(crate) fn ground_controls_active(
    mode: Res<FlightMode>,
    ui: Res<UiState>,
    console: Option<Res<crate::horizon_bridge::HorizonConsoleUi>>,
    input: Option<Res<crate::horizon_bridge::HorizonInputState>>,
    mouse: Option<Res<ButtonInput<MouseButton>>>,
    windows: Query<&Window, With<bevy::window::PrimaryWindow>>,
    players: Query<&Player>,
) -> bool {
    *mode == FlightMode::Planet
        && !ui.locked()
        && !console.as_deref().is_some_and(|c| c.open)
        && !input.as_deref().is_some_and(|hi| hi.radial.open)
        && !mouse
            .as_deref()
            .is_some_and(|m| m.just_released(MouseButton::Middle))
        && windows.iter().all(|w| w.focused)
        && players.single().is_ok_and(|p| !p.dead)
}

fn turn_player(p: &mut Player, dx: f32, dy: f32) {
    if dx.is_finite() && dy.is_finite() {
        p.yaw = crate::tween::wrap_angle(p.yaw - dx);
        // Clamp only the new input. Compressing the absolute pitch on every
        // yaw change used to pull the view away from a block under the feet.
        let limit = std::f32::consts::FRAC_PI_2;
        p.pitch = (p.pitch - dy).clamp(-limit, limit);
    }
}

#[inline]
pub(crate) fn effective_mouse_sens(settings: Option<&crate::save::Settings>) -> f32 {
    settings
        .map(|s| s.mouse_sens)
        .filter(|v| v.is_finite())
        .unwrap_or(1.0)
        .clamp(0.05, 5.0)
}

pub fn look_system(
    time: Res<Time>,
    mouse: Res<AccumulatedMouseMotion>,
    mut q: Query<&mut Player>,
    ui: Res<UiState>,
    settings: Option<Res<crate::save::Settings>>,
    console: Option<Res<crate::horizon_bridge::HorizonConsoleUi>>,
    mut horizon_input: Option<ResMut<crate::horizon_bridge::HorizonInputState>>,
) {
    if ui.locked() || console.as_deref().is_some_and(|c| c.open) {
        return;
    }
    if horizon_input.as_ref().is_some_and(|hi| hi.radial.open) {
        return;
    }
    let delta = if mouse.delta.is_finite() {
        mouse.delta.clamp_length_max(720.0)
    } else {
        Vec2::ZERO
    };
    let sens_mul = effective_mouse_sens(settings.as_deref());
    let (dx, dy) = if let Some(hi) = horizon_input.as_deref_mut() {
        let opts = starforge_input::LookOptions {
            sensitivity: hi.sensitivity,
            smooth_camera: hi.smooth_camera,
            scoping: false,
            invert_x: false,
            invert_y: false,
            yaw_scale: 1.0,
        };
        // Never feed the cinematic integrator all the time spent in a panel,
        // flight or loading screen on the first frame back.
        let now = time.elapsed_secs_f64();
        let _ = hi.mouse_look.handle_accumulated_movement(
            now - time.delta_secs_f64().min(0.1),
            false,
            false,
            opts,
        );
        hi.mouse_look
            .add_motion(f64::from(delta.x), f64::from(delta.y));
        let (dyaw, dpitch) = hi
            .mouse_look
            .handle_accumulated_movement(now, true, true, opts)
            .unwrap_or((0.0, 0.0));
        // MouseLook returns counts scaled by the baseline sensitivity curve
        // (1.0x == ~0.00217 rad/count). Scale linearly by Settings.mouse_sens
        // so the UI multiplier (0.05x..5.0x) takes immediate effect.
        let mut out_dx = dyaw as f32 * 0.15_f32.to_radians() * sens_mul;
        let mut out_dy = dpitch as f32 * 0.15_f32.to_radians() * sens_mul;
        if hi.gamepad_connected {
            let dz = hi.gamepad_deadzone.clamp(0.05, 0.5);
            let Vec2 { x: rx, y: ry } = stick_axis(hi.pad_state.right, dz);
            let dt_s = time.delta_secs().min(0.1);
            out_dx += rx * 2.4 * dt_s;
            out_dy -= ry * 1.9 * dt_s;
        }
        (out_dx, out_dy)
    } else {
        if delta.length_squared() < 1e-6 {
            return;
        }
        (delta.x * 0.0024 * sens_mul, delta.y * 0.0024 * sens_mul)
    };
    if dx.abs() < 1e-7 && dy.abs() < 1e-7 {
        return;
    }
    for mut p in &mut q {
        turn_player(&mut p, dx, dy);
    }
}

// ---------- Movement / physics ----------

fn jump_feedback(
    p: &Player,
    commands: &mut Commands,
    sfx: &audio::Sfx,
    fx: &mut crate::particles::ParticleSystem,
    stats: &mut crate::achievements::PlayerStats,
) {
    stats.add(crate::achievements::Metric::Jumps, 1.0);
    audio::play(commands, sfx.jump.clone(), 0.5, None);
    fx.emit(
        crate::particles::ParticleStyle::Dust,
        p.pos.as_vec3() + Vec3::Y * 0.08,
        crate::particles::EmitOptions::default()
            .count(5)
            .spread(1.6)
            .speed(1.0, 2.4)
            .size_scale(0.9),
    );
}

fn stick_axis([x, y]: [f32; 2], deadzone: f32) -> Vec2 {
    let v = Vec2::new(x, y);
    let dz = deadzone.clamp(0.05, 0.5);
    v.normalize_or_zero() * ((v.length() - dz) / (1.0 - dz)).clamp(0.0, 1.0)
}

/// A tap just above a floor must reach the ground instead of turning into a
/// jetpack burst. Do not delay a real mid-air thrust over open terrain.
fn approaching_floor(p: &Player, voxel: impl Fn(i32, i32, i32) -> u8) -> bool {
    if p.jump_buffer_t <= 0.0 || p.vel.y >= 0.0 {
        return false;
    }
    let down = (-p.vel.y * p.jump_buffer_t + 11.0 * p.jump_buffer_t.powi(2)).min(1.5);
    contact(p.pos - DVec3::Y * f64::from(down), &voxel).is_some()
}

pub fn movement_system(
    time: Res<Time>,
    keys: Res<ButtonInput<KeyCode>>,
    mut q: Query<(&mut Player, &mut MotionEffects)>,
    ui: Res<UiState>,
    world: Res<World>,
    mut commands: Commands,
    sfx: Res<audio::Sfx>,
    mut fx: crate::particles::ParticleSystem,
    mut stats: ResMut<crate::achievements::PlayerStats>,
    console: Option<Res<crate::horizon_bridge::HorizonConsoleUi>>,
    horizon_input: Option<Res<crate::horizon_bridge::HorizonInputState>>,
    exosuit_attrs: Option<Res<crate::horizon_rpg::ExosuitAttributes>>,
) {
    let dt = time.delta_secs().clamp(0.0, MAX_PHYSICS_DT);
    let console_open = console.as_deref().is_some_and(|c| c.open);
    for (mut p, mut timers) in &mut q {
        if timers.generation != p.control_generation {
            *timers = MotionEffects {
                generation: p.control_generation,
                ..default()
            };
        }
        if p.dead
            || ui.locked()
            || console_open
            || horizon_input.as_deref().is_some_and(|hi| hi.radial.open)
        {
            // 面板/死亡时停喷气音
            p.reset_controls();
            if let Some(e) = p.jet_entity.take() {
                commands.entity(e).despawn();
            }
            continue;
        }
        use crate::horizon_bridge::PlayerAction;
        let held = |act: PlayerAction, fallback: bool| -> bool {
            horizon_input
                .as_deref()
                .map(|hi| hi.held.is_held(act))
                .unwrap_or(fallback)
        };
        let sprint = horizon_input
            .as_deref()
            .map(|hi| hi.is_sprinting())
            .unwrap_or_else(|| {
                keys.pressed(KeyCode::ShiftLeft) || keys.pressed(KeyCode::ShiftRight)
            });
        let attr_speed_mult = exosuit_attrs
            .as_deref()
            .map(|a| (a.move_speed.value() as f32).clamp(0.25, 3.0))
            .unwrap_or(1.0);
        let sneak = held(
            PlayerAction::Sneak,
            keys.any_pressed([KeyCode::ControlLeft, KeyCode::ControlRight]),
        );
        p.precision_walk = sneak && p.on_ground && !p.in_liquid;
        let speed = if p.precision_walk {
            1.65
        } else {
            (if sprint { 7.2 } else { 4.5 }) * attr_speed_mult
        };
        let f = p.forward();
        let r = Vec3::new(-f.z, 0.0, f.x);
        // Use the pad's analog magnitude instead of combining its digital
        // direction bits with the same stick a second time.
        let keyboard = Vec2::new(
            (keys.pressed(KeyCode::KeyD) as i8 - keys.pressed(KeyCode::KeyA) as i8) as f32,
            (keys.pressed(KeyCode::KeyW) as i8 - keys.pressed(KeyCode::KeyS) as i8) as f32,
        );
        let stick = horizon_input
            .as_deref()
            .filter(|hi| hi.gamepad_connected)
            .map(|hi| stick_axis(hi.pad_state.left, hi.gamepad_deadzone))
            .unwrap_or_default();
        let input = (keyboard + stick).clamp_length_max(1.0);
        let wish = (f * input.y + r * input.x) * speed;
        let accel = if p.precision_walk {
            24.0
        } else if p.on_ground {
            12.0
        } else {
            5.0
        };
        let k = 1.0 - (-accel * dt).exp();
        p.vel.x += (wish.x - p.vel.x) * k;
        p.vel.z += (wish.z - p.vel.z) * k;

        // liquid test (previous frame pos)
        let x = p.pos.x.floor() as i32;
        let z = p.pos.z.floor() as i32;
        p.was_in_liquid = p.in_liquid;
        p.in_liquid =
            world.in_water(x, p.pos.y + 0.1, z) || world.in_water(x, p.pos.y + f64::from(EYE), z);
        // Dry surface comes from the actual supporting voxel after collision.
        if p.in_liquid {
            p.surface = crate::particles::FootSurface::Water;
        }
        if !p.was_in_liquid && p.in_liquid {
            let fall = (-p.vel.y).max(0.0);
            fx.splash(
                p.pos.as_vec3() + Vec3::Y * 0.2,
                0.7 + (fall / 24.0).min(0.9),
            );
            audio::play(&mut commands, sfx.pulse.clone(), 0.5, Some(0.72));
        }

        let mut jetting = false;
        if p.in_liquid {
            p.coyote_t = 0.0;
            p.jump_buffer_t = 0.0;
            p.vel.x *= (-5.0 * dt).exp();
            p.vel.z *= (-5.0 * dt).exp();
            p.vel.y *= (-3.2 * dt).exp();
            let jump_held = held(PlayerAction::Jump, keys.pressed(KeyCode::Space));
            p.precision_walk = false;
            if jump_held {
                p.vel.y = (p.vel.y + 18.0 * dt).min(5.5);
            } else if sneak {
                p.vel.y = (p.vel.y - 18.0 * dt).max(-5.5);
            }
            p.on_ground = false;
            // 水下气泡
            if p.pos.y + f64::from(EYE) > 0.0 {
                timers.water_fx_t += dt;
                if timers.water_fx_t > 0.55 {
                    timers.water_fx_t = 0.0;
                    fx.emit(
                        crate::particles::ParticleStyle::Bubble,
                        p.eye() - Vec3::Y * 0.25,
                        crate::particles::EmitOptions::default()
                            .count(1)
                            .speed(0.2, 0.7)
                            .size_scale(0.8),
                    );
                }
            }
        } else {
            p.vel.y -= 22.0 * dt;
            p.vel.y = p.vel.y.max(-40.0);
            // Jump buffering + coyote time: a press slightly before landing or
            // slightly after walking off a ledge still jumps.
            let gp_jump_edge = horizon_input
                .as_deref()
                .is_some_and(|hi| hi.gamepad_jump_pressed);
            if keys.just_pressed(KeyCode::Space) || gp_jump_edge {
                p.jump_buffer_t = JUMP_BUFFER;
            }
            let space = held(PlayerAction::Jump, keys.pressed(KeyCode::Space));
            if p.take_jump() {
                jump_feedback(&p, &mut commands, &sfx, &mut fx, &mut stats);
            } else if space
                && !p.on_ground
                && p.stats.jet > 0.0
                && p.pos.y < JETPACK_CEILING
                && !approaching_floor(&p, |x, y, z| world.get(x, y, z))
            {
                jetting = true;
                p.vel.y = (p.vel.y + 33.0 * dt).min(8.5);
                p.stats.jet = (p.stats.jet - 28.0 * dt).max(0.0);
                // 喷气尾焰粒子
                timers.jet_fx_t += dt;
                if timers.jet_fx_t >= 0.035 {
                    timers.jet_fx_t %= 0.035;
                    timers.left_nozzle = !timers.left_nozzle;
                    let side = if timers.left_nozzle { -0.1625 } else { 0.1625 };
                    fx.jetpack(
                        p.pos.as_vec3() + Vec3::Y * 0.82 - f * 0.29 + r * side,
                        p.vel,
                        (p.stats.jet / 100.0).clamp(0.2, 1.0),
                    );
                }
            } else if p.pos.y >= JETPACK_CEILING {
                p.vel.y = p.vel.y.min(0.0);
            }
        }
        // 喷气背包循环音（JS Sound.loops.jet 启停）
        if jetting && p.jet_entity.is_none() {
            let e = audio::play_jet(&mut commands, sfx.jet.clone(), 0.35);
            p.jet_entity = Some(e);
        } else if !jetting && let Some(e) = p.jet_entity.take() {
            commands.entity(e).despawn();
        }
        if p.on_ground {
            p.stats.jet = (p.stats.jet + 40.0 * dt).min(100.0);
        }
        if p.creative() {
            p.stats.jet = 100.0;
        }
    }
}

// The player may touch a voxel face without overlapping its interior. Use the
// same half-open bounds for walking, head clearance and placement previews.
fn body_cells(pos: DVec3) -> (IVec3, IVec3) {
    let (width, height) = (f64::from(W), f64::from(H));
    let half = DVec3::new(width, 0.0, width);
    // (face + W) - W can round just below the face. Without a skin that
    // false contact can kick a player standing alongside a wall onto its roof.
    let skin = DVec3::splat(0.00001);
    let min = (pos - half + skin).floor().as_ivec3();
    let max = (pos + half + DVec3::Y * height - skin).ceil().as_ivec3() - IVec3::ONE;
    (min, max)
}

struct Contact {
    top: f64,
    bottom: f64,
    id: u8,
}

fn contact(pos: DVec3, voxel: &impl Fn(i32, i32, i32) -> u8) -> Option<Contact> {
    let (min, max) = body_cells(pos);
    let mut hit = Contact {
        top: f64::NEG_INFINITY,
        bottom: f64::INFINITY,
        id: ids::AIR,
    };
    for x in min.x..=max.x {
        for z in min.z..=max.z {
            for y in min.y..=max.y {
                let block = data::block_by_id(voxel(x, y, z));
                if !block.solid {
                    continue;
                }
                let top = y as f64 + f64::from(block.lowbox.unwrap_or(1.0));
                if pos.y >= top {
                    continue;
                }
                if top > hit.top {
                    hit.top = top;
                    hit.id = block.id;
                }
                hit.bottom = hit.bottom.min(y as f64);
            }
        }
    }
    (hit.id != ids::AIR).then_some(hit)
}

/// Resolve to the actual contacted face rather than undoing whole substeps.
/// Return whether a queued jump was spent on touchdown. Its effects are
/// emitted exactly once by the caller, independently of the substep count.
#[cfg(test)]
fn move_body(
    p: &mut Player,
    dt: f32,
    fall_damage: bool,
    voxel: impl Fn(i32, i32, i32) -> u8,
) -> bool {
    move_with_ship(p, dt, fall_damage, voxel, None)
}

fn move_with_ship(
    p: &mut Player,
    dt: f32,
    fall_damage: bool,
    voxel: impl Fn(i32, i32, i32) -> u8,
    hull: Option<crate::space::hull::Hull>,
) -> bool {
    let hull_at = |pos| {
        hull.as_ref()
            .and_then(|h| h.contact(pos, W.into(), H.into()))
    };
    let touch = |pos| {
        let solid = contact(pos, &voxel);
        let Some((bottom, top)) = hull_at(pos) else {
            return solid;
        };
        Some(match solid {
            None => Contact {
                bottom,
                top,
                id: ids::METAL,
            },
            Some(hit) => Contact {
                bottom: bottom.min(hit.bottom),
                top: top.max(hit.top),
                id: if top > hit.top { ids::METAL } else { hit.id },
            },
        })
    };
    let dt = dt.clamp(0.0, MAX_PHYSICS_DT);
    p.was_ground = p.on_ground;
    p.last_fall_speed = 0.0;
    // Saved worlds or a remote placement may start us inside a solid. A
    // recovery iteration skips a whole occupied layer, not a 0.05m nudge.
    for _ in 0..data::WORLD_H {
        let Some(hit) = touch(p.pos) else {
            break;
        };
        p.pos.y = hit.top;
        p.vel.y = 0.0;
    }
    let (width, height) = (f64::from(W), f64::from(H));
    let steps = ((p.vel.abs().max_element() * dt / 0.25).ceil() as usize).clamp(1, 32);
    let h = dt / steps as f32;
    let mut jumped = false;
    for _ in 0..steps {
        for axis in [0, 2] {
            let travel = f64::from(p.vel[axis]) * f64::from(h);
            if travel == 0.0 {
                continue;
            }
            let mut next = p.pos;
            next[axis] += travel;
            if let Some(hit) = touch(next) {
                // Low machinery, belts and half slabs are walkable only with
                // headroom along BOTH parts of the step, never in mid-air.
                let lift = DVec3::Y * (hit.top - p.pos.y);
                if p.on_ground
                    && lift.y <= 0.51
                    && touch(p.pos + lift).is_none()
                    && touch(next + lift).is_none()
                {
                    next.y = hit.top;
                } else {
                    if hull_at(next).is_some() {
                        // Oblique wings don't end on a voxel boundary. Resolve
                        // this substep to the last free point on the moving axis.
                        let mut free = p.pos;
                        for _ in 0..10 {
                            let mid = free.lerp(next, 0.5);
                            if touch(mid).is_some() {
                                next = mid
                            } else {
                                free = mid
                            }
                        }
                        next = free;
                    } else {
                        next[axis] = if travel > 0.0 {
                            (next[axis] + width).floor() - width
                        } else {
                            (next[axis] - width).ceil() + width
                        };
                    }
                    p.vel[axis] = 0.0;
                }
            }
            // Check each horizontal axis independently so we can skirt
            // a cliff. Half-height platforms still count as a safe descent.
            if p.precision_walk
                && p.on_ground
                && !p.in_liquid
                && p.vel.y <= 0.0
                && touch(next - DVec3::Y * 0.51).is_none()
            {
                p.vel[axis] = 0.0;
                continue;
            }
            p.pos = next;
        }

        let grounded = p.on_ground;
        p.on_ground = false;
        let target_y = p.pos.y + f64::from(p.vel.y) * f64::from(h);
        let mut time_to_floor = h;
        // Recheck support even after an earlier substep zeroed velocity. A
        // dash can land, slide, then leave the edge all in one render frame.
        let probe_y = if p.vel.y <= 0.0 {
            target_y - 0.0001
        } else {
            target_y
        };
        let probe = DVec3::new(p.pos.x, probe_y, p.pos.z);
        if let Some(hit) = touch(probe) {
            if p.vel.y > 0.0 {
                p.pos.y = hit.bottom - height;
            } else {
                if p.vel.y < 0.0 {
                    time_to_floor =
                        (((p.pos.y - hit.top) / f64::from(-p.vel.y)) as f32).clamp(0.0, h);
                }
                p.pos.y = hit.top;
                p.on_ground = !p.in_liquid;
                if p.on_ground {
                    p.surface = crate::particles::FootSurface::from_block_key(
                        data::block_by_id(hit.id).key,
                    );
                    if !grounded {
                        let speed = -p.vel.y;
                        p.last_fall_speed = p.last_fall_speed.max(speed);
                        if fall_damage && speed >= 16.0 {
                            p.damage(((speed - 12.0) / 4.0).floor());
                        }
                    }
                }
            }
            p.vel.y = 0.0;
        } else {
            p.pos.y = target_y;
        }
        if p.pos.y > JETPACK_CEILING {
            p.pos.y = JETPACK_CEILING;
            p.vel.y = p.vel.y.min(0.0);
        }
        if p.pos.y < -10.0 {
            p.pos.y = 80.0;
            p.vel.y = 0.0;
            p.reset_controls();
            p.damage(2.0);
            break;
        }
        if p.dead {
            break;
        }
        p.coyote_t = if p.on_ground || grounded {
            COYOTE_TIME
        } else {
            (p.coyote_t - h).max(0.0)
        };
        p.jump_buffer_t = (p.jump_buffer_t - time_to_floor).max(0.0);
        if p.on_ground && p.take_jump() {
            jumped = true;
        } else {
            p.jump_buffer_t = (p.jump_buffer_t - (h - time_to_floor)).max(0.0);
        }
    }
    jumped
}

pub fn collision_system(
    parked: crate::space::hull::ParkedShip,
    time: Res<Time>,
    mut q: Query<(&mut Player, &mut MotionEffects)>,
    world: Res<World>,
    mut commands: Commands,
    sfx: Res<audio::Sfx>,
    mut fx: crate::particles::ParticleSystem,
    mut stats: ResMut<crate::achievements::PlayerStats>,
    rules: Option<Res<crate::horizon_gameplay::StarforgeGameRules>>,
    keys: Res<ButtonInput<KeyCode>>,
    input: Option<Res<crate::horizon_bridge::HorizonInputState>>,
) {
    let fall_damage = rules.as_deref().is_none_or(|r| r.bool_rule("fall_damage"));
    let sprint = input
        .as_deref()
        .map(|hi| hi.is_sprinting())
        .unwrap_or_else(|| keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]));
    for (mut p, mut timers) in &mut q {
        if timers.generation != p.control_generation {
            *timers = MotionEffects {
                generation: p.control_generation,
                ..default()
            };
        }
        if p.dead {
            continue;
        }
        let before = p.pos;
        let jumped = move_with_ship(
            &mut p,
            time.delta_secs(),
            fall_damage,
            |x, y, z| world.get(x, y, z),
            parked.near(before),
        );
        if p.last_fall_speed > 5.5 {
            let impact = ((p.last_fall_speed - 5.5) / 22.0).clamp(0.0, 1.0);
            audio::play(
                &mut commands,
                sfx.land.clone(),
                0.35 + impact * 0.45,
                Some(1.05 - impact * 0.25),
            );
        }
        if jumped {
            jump_feedback(&p, &mut commands, &sfx, &mut fx, &mut stats);
        }
        if (p.on_ground || p.dead || jumped)
            && let Some(e) = p.jet_entity.take()
        {
            commands.entity(e).despawn();
        }
        // Distance on the resolved path, not attempted speed. This also
        // prevents footsteps while pushing into a wall or feathering a stick.
        let moved = p.pos.xz().distance(before.xz()) as f32;
        let turn = crate::cube::cross(&mut p.pos);
        if turn != 0 {
            let angle = crate::cube::yaw(turn);
            p.yaw = crate::tween::wrap_angle(p.yaw + angle);
            p.vel = Quat::from_rotation_y(angle) * p.vel;
        }
        timers.ground_distance = 0.0;
        if p.on_ground && p.was_ground && moved > 0.0001 {
            let sprint = sprint && !p.precision_walk;
            timers.ground_distance = moved;
            // One full gait cycle spans two alternating foot contacts.
            timers.step_t += moved / if sprint { 7.2 * 0.28 } else { 4.5 * 0.38 };
            let stride = 1.0;
            if timers.step_t >= stride {
                timers.step_t %= stride;
                let jitter =
                    1.0 + ((p.pos.x * 12.9898).sin() * 0.5 + (p.pos.z * 7.233).sin() * 0.5) * 0.045;
                audio::play(
                    &mut commands,
                    sfx.step.clone(),
                    p.surface.step_volume()
                        * (if p.precision_walk {
                            0.45
                        } else if sprint {
                            1.25
                        } else {
                            1.0
                        }),
                    Some(p.surface.pitch() * jitter as f32),
                );
                timers.left_step = !timers.left_step;
                fx.footstep(p.pos.as_vec3(), p.vel, p.surface, sprint, timers.left_step);
            }
            timers.stride_phase =
                (timers.step_t + if timers.left_step { 1.0 } else { 0.0 }) * std::f32::consts::PI;
        } else {
            timers.step_t = 0.0;
        }
    }
}

/// Survival stats: oxygen/hazard drain, regen, lava burn, death respawn.
pub fn survival_system(
    time: Res<Time>,
    mut q: Query<(&mut Player, &mut SurvivalTimers)>,
    world: Res<World>,
    mut commands: Commands,
    sfx: Res<audio::Sfx>,
    ui: Res<crate::ui::UiState>,
    console: Option<Res<crate::horizon_bridge::HorizonConsoleUi>>,
    mut exosuit_attrs: Option<ResMut<crate::horizon_rpg::ExosuitAttributes>>,
    rules: Option<Res<crate::horizon_gameplay::StarforgeGameRules>>,
) {
    let dt = time.delta_secs();
    for (mut p, mut timers) in &mut q {
        if timers.generation != p.life_generation {
            *timers = SurvivalTimers {
                generation: p.life_generation,
                ..default()
            };
        }
        if p.dead {
            let immediate = rules
                .as_deref()
                .map(|r| r.bool_rule("immediate_respawn"))
                .unwrap_or(false);
            p.respawn_timer = if immediate { 0.0 } else { p.respawn_timer - dt };
            if p.respawn_timer <= 0.0 {
                let keep_inv = rules
                    .as_deref()
                    .map(|r| r.bool_rule("keep_inventory"))
                    .unwrap_or(false);
                if !keep_inv && !p.creative() {
                    let mut dropped = 0i32;
                    let losses: Vec<(usize, i32)> = p
                        .inv
                        .slots
                        .iter()
                        .enumerate()
                        .filter_map(|(i, s)| {
                            s.as_ref()
                                .filter(|st| st.n > 3)
                                .map(|st| (i, (st.n / 4).max(1)))
                        })
                        .collect();
                    for (idx, loss) in losses {
                        if p.inv.take_from_slot(idx, loss).is_some() {
                            dropped += loss;
                        }
                    }
                    let spawn = world.find_spawn(96, 96);
                    p.respawn_at(spawn);
                    if let Some(attrs) = exosuit_attrs.as_deref_mut() {
                        attrs.clear_effects();
                    }
                    if dropped > 0 {
                        p.toast(format!("外骨骼重建完成（遗失 {dropped} 份物资，/gamerule keep_inventory true 可保留）"));
                    } else {
                        p.toast("外骨骼已在重生点重建");
                    }
                } else {
                    let spawn = world.find_spawn(96, 96);
                    p.respawn_at(spawn);
                    if let Some(attrs) = exosuit_attrs.as_deref_mut() {
                        attrs.clear_effects();
                    }
                    p.toast("外骨骼已在重生点重建（已保留全部背包物品）");
                }
            }
            continue;
        }
        // 面板打开时冻结生存消耗（JS: Player.update(dt*0)）
        if ui.locked() || console.as_deref().is_some_and(|c| c.open) {
            continue;
        }
        let biome = world.biome();
        // O₂ 无条件消耗（JS player.js:700）——与是否在水中无关
        if !p.creative() {
            let burn = if p.vel.xz().length_squared() > 25. {
                0.125
            } else {
                0.075
            };
            let previous = p.stats.satiety;
            p.stats.satiety = (previous - burn * dt).max(0.);
            if previous > 20. && p.stats.satiety <= 20. {
                p.toast("营养不足 · 背包内可烹饪，快捷栏右键食用");
            }
            if p.stats.satiety <= 0. {
                timers.dmg_acc += dt * 0.10;
            }
            let life_support_mul = if p.equipment.bonus("o2_capacity") > 0.0 {
                0.75
            } else {
                1.0
            };
            p.stats.o2 = (p.stats.o2 - 0.35 * life_support_mul * dt).max(0.0);
            if p.stats.o2 <= 0.0 {
                timers.dmg_acc += dt * 0.5;
            }
            // 危险低值警报（JS: haz<25 每 3s 提示）
            if p.stats.haz < 25.0 {
                timers.haz_beep_t += dt;
                if timers.haz_beep_t > 3.0 {
                    timers.haz_beep_t = 0.0;
                    audio::play(&mut commands, sfx.error.clone(), 0.35, None);
                    p.toast("⚠ 危险防护不足");
                }
            } else {
                timers.haz_beep_t = 0.0;
            }
        }
        if p.creative() {
            let max_o2 = p.stat_max("o2");
            let max_shield = p.stat_max("shield");
            p.stats.satiety = 100.;
            p.stats.haz = 100.0;
            p.stats.o2 = max_o2;
            p.stats.shield = max_shield;
            p.stats.hp = 8.0;
            p.stats.laser = 100.0;
        } else if let Some(hazard) = biome.haz {
            let resist = exosuit_attrs
                .as_deref()
                .map(|a| match hazard {
                    "heat" => a.resist_heat.value() as f32,
                    "cold" => a.resist_cold.value() as f32,
                    "toxic" => a.resist_toxic.value() as f32,
                    "rad" => a.resist_rad.value() as f32,
                    "storm" => a.resist_storm.value() as f32,
                    _ => p.hazard_resistance(hazard),
                })
                .unwrap_or_else(|| p.hazard_resistance(hazard))
                .clamp(0.0, 0.9);
            let exposure = 1.0 - resist;
            p.stats.haz = (p.stats.haz - biome.haz_rate * exposure * dt).max(0.0);
            // Hazards change how the player plans a trip instead of merely
            // presenting five labels for the same meter drain.
            match hazard {
                "heat" if p.stats.haz < 35.0 => {
                    p.stats.jet = (p.stats.jet - 0.35 * exposure * dt).max(0.0);
                }
                "cold" => {
                    p.stats.jet = (p.stats.jet - 0.18 * exposure * dt).max(0.0);
                }
                "toxic" => {
                    p.stats.o2 = (p.stats.o2 - 0.16 * exposure * dt).max(0.0);
                }
                "rad" if p.stats.haz < 20.0 => {
                    timers.dmg_acc += 0.35 * exposure * dt;
                }
                "storm" => {
                    p.stats.shield = (p.stats.shield - 0.12 * exposure * dt).max(0.0);
                }
                _ => {}
            }
        } else {
            p.stats.haz = (p.stats.haz + 2.0 * dt).min(100.0);
        }
        if p.stats.o2 > 20.0 && p.stats.haz > 10.0 {
            let storm_blocks_regen = biome.haz == Some("storm");
            if !storm_blocks_regen {
                let max_shield = exosuit_attrs
                    .as_deref()
                    .map(|a| a.max_shield.value() as f32)
                    .unwrap_or_else(|| p.stat_max("shield"));
                p.stats.shield = (p.stats.shield + 0.15 * dt).min(max_shield);
            }
        }
        if p.stats.haz <= 0.0 && biome.haz.is_some() {
            timers.dmg_acc += dt * 0.4;
        }
        if p.in_liquid && biome.lava {
            timers.dmg_acc += dt * 3.0;
        }
        if timers.dmg_acc >= 1.0 {
            let whole = timers.dmg_acc.floor();
            timers.dmg_acc -= whole;
            let died = p.damage(whole);
            if died {
                audio::play(&mut commands, sfx.alarm.clone(), 0.8, None);
            } else {
                audio::play(&mut commands, sfx.hurt.clone(), 0.7, None);
            }
        }
    }
}

// ---------- Camera ----------

pub fn camera_system(
    time: Res<Time>,
    player: Query<&Player>,
    mut mode: ResMut<PlayerCameraMode>,
    feel: Res<crate::camera_fx::CameraFeel>,
    world: Res<World>,
    mut cam: Query<(&mut Transform, &mut Projection), (With<Camera3d>, Without<Player>)>,
) {
    let Ok(p) = player.single() else { return };
    for (mut tf, mut proj) in &mut cam {
        let yaw = Quat::from_rotation_y(p.yaw);
        let pitch = Quat::from_rotation_x(p.pitch);
        if mode.third_person {
            let look = p.eye();
            let aim = p.look_dir();
            let up = yaw * pitch * Vec3::Y;
            let desired = look - aim * 5.0 + up * 1.45;
            if !mode.smoothed || mode.spring.value.distance_squared(desired) > 8.0 * 8.0 {
                mode.spring.jump(desired);
                mode.smoothed = true;
            }
            // Resolve the actual smoothed path, not just the desired endpoint:
            // retract immediately at walls but spring back out when clear.
            let offset = mode.spring.update(desired, time.delta_secs()) - look;
            let dir = offset.normalize_or_zero();
            let mut position = look + offset;
            if let Some((_, _, hit)) = world.raycast(look, dir, offset.length()) {
                position = look + dir * (hit - 0.32).max(0.0);
                mode.spring.jump(position);
            }
            tf.translation = position;
            let reach = p
                .laser_reach
                .unwrap_or_else(|| world.raycast(look, aim, 22.0).map_or(22.0, |(_, _, d)| d))
                .max(0.1);
            tf.look_at(look + aim * reach, up);
        } else {
            mode.smoothed = false;
            tf.translation = p.eye();
            tf.rotation = yaw * pitch;
        }
        *proj = Projection::Perspective(PerspectiveProjection {
            fov: (75.0 + feel.fov).clamp(30.0, 110.0).to_radians(),
            far: crate::space::CAM_FAR,
            ..default()
        });
    }
}

/// Third-person camera feels: a spring for shoulder position. Toggle resets it
/// through `smoothed`, so switching views never animates across the map.
#[derive(Resource)]
pub struct PlayerCameraMode {
    pub third_person: bool,
    pub smoothed: bool,
    pub spring: crate::tween::SpringVec3,
}

impl Default for PlayerCameraMode {
    fn default() -> Self {
        Self {
            third_person: false,
            smoothed: false,
            spring: crate::tween::SpringVec3::new(Vec3::ZERO, 55.0, 0.92),
        }
    }
}

pub fn camera_toggle_system(
    keys: Res<ButtonInput<KeyCode>>,
    mut mode: ResMut<PlayerCameraMode>,
    mut player: Query<&mut Player>,
) {
    // Ctrl+V belongs to the blueprint clipboard.
    if !keys.just_pressed(KeyCode::KeyV)
        || keys.any_pressed([KeyCode::ControlLeft, KeyCode::ControlRight])
    {
        return;
    }
    mode.third_person = !mode.third_person;
    mode.smoothed = false;
    if let Ok(mut p) = player.single_mut() {
        p.toast(if mode.third_person {
            "第三人称镜头"
        } else {
            "第一人称镜头"
        });
    }
}

// ---------- Mining laser ----------

/// Block breaks queued from the mining system (world mutation must happen in a dedicated system).
#[derive(Resource, Default)]
pub struct BreakQueue(pub Vec<(Entity, [i32; 3], Vec<DropEntry>, f32)>);

/// Intersect the visible surface, not the center of the creature. Keep
/// terrain occlusion even when an idle animation pokes through a wall.
fn laser_contact(to_center: Vec3, dir: Vec3, radius: f32, terrain: f32) -> Option<f32> {
    let along = to_center.dot(dir);
    if !(0.0..=terrain).contains(&along) {
        return None;
    }
    let perpendicular_sq = (to_center - dir * along).length_squared();
    let chord_sq = radius * radius - perpendicular_sq;
    (chord_sq >= 0.0).then(|| (along - chord_sq.sqrt()).max(0.0))
}

#[allow(clippy::too_many_arguments)]
pub fn mining_system(
    survey: Option<Res<crate::ui::ScanState>>,
    time: Res<Time>,
    mouse: Res<ButtonInput<MouseButton>>,
    mut commands: Commands,
    mut q: Query<(Entity, &mut Player, &mut ToolFeedback)>,
    mut creatures: ParamSet<(Query<(Entity, &Creature, &Transform)>, Query<&mut Creature>)>,
    world: Res<World>,
    sfx: Res<audio::Sfx>,
    ui: Res<UiState>,
    mut queue: ResMut<BreakQueue>,
    mut fx: crate::particles::ParticleSystem,
    mut horizon_input: Option<ResMut<crate::horizon_bridge::HorizonInputState>>,
    exosuit_attrs: Option<Res<crate::horizon_rpg::ExosuitAttributes>>,
) {
    let dt = time.delta_secs().min(MAX_PHYSICS_DT);
    let primary_held = horizon_input
        .as_deref_mut()
        .map(|hi| {
            let clicked = hi.clicks.take_tick() > 0;
            !hi.radial.open
                && (clicked
                    || hi
                        .held
                        .is_held(crate::horizon_bridge::PlayerAction::PrimaryMine))
        })
        .unwrap_or_else(|| {
            mouse.pressed(MouseButton::Left) || mouse.just_pressed(MouseButton::Left)
        });
    for (pe, mut p, mut timers) in &mut q {
        if timers.generation != p.control_generation {
            *timers = ToolFeedback {
                generation: p.control_generation,
                ..default()
            };
        }
        p.laser_reach = None;
        if p.dead || ui.locked() {
            p.mining = None;
            continue;
        }
        let laser_selected = p.hot_idx == -1;
        timers.no_laser_t = (timers.no_laser_t - dt).max(0.0);
        if !laser_selected || !primary_held {
            if primary_held
                && !laser_selected
                && timers.no_laser_t == 0.0
                && let Some(([x, y, z], _, _)) = world.raycast(p.eye64(), p.look_dir(), 6.0)
                && let hard = data::block_by_id(world.get(x, y, z)).hard
                && hard.is_finite()
                && hard > 0.0
            {
                timers.no_laser_t = 2.5;
                audio::play(&mut commands, sfx.error.clone(), 0.5, None);
                p.toast("需要采矿激光：按 0 或滚轮切换到激光枪");
            }
            p.mining = None;
            continue;
        }
        let origin = p.eye();
        let dir = p.look_dir();
        let tool_bonus = exosuit_attrs
            .as_deref()
            .map(|a| a.laser_efficiency.value() as f32)
            .unwrap_or_else(|| p.equipment.bonus("laser_efficiency"))
            .clamp(0.0, 0.8);
        let mut laser_mul = if p.stats.laser <= 0.0 {
            0.25
        } else {
            1.0 + tool_bonus
        };
        let laser_drain = 1.8 * (1.0 - tool_bonus * 0.7);
        if p.creative() {
            laser_mul = 1.0;
        }
        // Creature fire has a longer reach than block mining, but solid
        // terrain must still occlude it. Without this cap the creature pass
        // happened before the block raycast and allowed shots through walls.
        let block_hit = world.raycast(p.eye64(), dir, 22.0);
        let terrain = block_hit.map_or(22.0, |(_, _, distance)| distance);
        let mut best = terrain;
        let mut hit_ent = None;
        for (ent, c, tf) in creatures.p0().iter() {
            if c.hp <= 0.0 {
                continue;
            }
            let center = tf.translation + Vec3::Y * c.height * 0.4;
            if let Some(t) = laser_contact(center - origin, dir, c.radius, terrain)
                && t < best
            {
                best = t;
                hit_ent = Some(ent);
            }
        }
        p.laser_reach = Some(best);
        if let Some(ent) = hit_ent {
            p.mining = None;
            if let Ok(mut c) = creatures.p1().get_mut(ent) {
                c.shoot_t += dt;
                if c.shoot_t >= 0.28 {
                    c.shoot_t -= 0.28;
                    fx.emit(
                        crate::particles::ParticleStyle::Electric,
                        origin + dir * best,
                        crate::particles::EmitOptions::default()
                            .count(4)
                            .dir(-dir)
                            .speed(1.2, 3.0)
                            .spread(1.4)
                            .size_scale(0.8),
                    );
                    let dmg = if p.creative() {
                        4.0
                    } else if laser_mul < 1.0 {
                        0.5
                    } else {
                        1.0
                    };
                    c.hp -= dmg;
                    c.hit_t = 0.25; // 受击反馈（缩放脉冲）
                    c.aggro_t = 8.0;
                    audio::play(&mut commands, sfx.laser_hit.clone(), 0.5, None);
                }
            }
            if !p.creative() {
                p.stats.laser = (p.stats.laser - laser_drain * dt).max(0.0);
            }
        } else if let Some((cell, face_normal, dist)) = block_hit.filter(|(_, _, d)| *d <= 6.0) {
            let def = data::block_by_id(world.get(cell[0], cell[1], cell[2]));
            let hard = def.hard;
            // machines are mineable too (they drop their machine item)
            if hard.is_finite() && hard > 0.0 {
                let normal = IVec3::from_array(face_normal).as_vec3();
                let calibrated = survey
                    .as_deref()
                    .is_some_and(|s| s.calibrated(cell, def.id));
                let speed = if p.creative() {
                    6.0
                } else if calibrated {
                    1.5 * laser_mul
                } else {
                    laser_mul
                };
                let damage = dt / hard * speed;
                let (progress, strike) = Mining::advance(&mut p.mining, cell, normal, damage, dt);
                if strike && progress < 1.0 {
                    audio::play(&mut commands, sfx.dig.clone(), 0.5, None);
                }
                if strike || progress >= 1.0 {
                    let color = crate::feedback::block_palette(def.key).1.to_srgba();
                    let tint = (color.red, color.green, color.blue);
                    fx.mining(origin + dir * dist, normal, tint, progress);
                }
                if progress >= 1.0 {
                    p.mining = None;
                    queue
                        .0
                        .push((pe, cell, def.drops.to_vec(), p.difficulty.drop_mult()));
                }
                if !p.creative() {
                    p.stats.laser = (p.stats.laser - laser_drain * dt).max(0.0);
                }
            } else {
                p.mining = None;
                let drain = if dist < 6.0 {
                    laser_drain
                } else {
                    laser_drain * 0.5
                };
                if !p.creative() {
                    p.stats.laser = (p.stats.laser - drain * dt).max(0.0);
                }
            }
        } else {
            p.mining = None;
            if !p.creative() {
                p.stats.laser = (p.stats.laser - laser_drain * 0.5 * dt).max(0.0);
            }
        }
    }
}

// ---------- Placement ----------

fn placement_clear(pos: DVec3, cell: [i32; 3], height: f32) -> bool {
    let (min, max) = body_cells(pos);
    let cell = IVec3::from_array(cell);
    !cell.cmpge(min).all() || !cell.cmple(max).all() || pos.y >= cell.y as f64 + f64::from(height)
}

pub fn placement_system(
    parked: crate::space::hull::ParkedShip,
    mouse: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    mut commands: Commands,
    mut q: Query<&mut Player>,
    mut world: ResMut<World>,
    sfx: Res<audio::Sfx>,
    ui: Res<UiState>,
    mut ghost: Query<&mut Ghost>,
    machines: Query<(&crate::factory::Machine, Entity)>,
    mut placed_ev: MessageWriter<crate::quests::PlacedEvent>,
    mut net_ev: MessageWriter<crate::network::BlockChanged>,
    mut stats: ResMut<crate::achievements::PlayerStats>,
    mut horizon_input: Option<ResMut<crate::horizon_bridge::HorizonInputState>>,
) {
    // Consume the edge *before* checking inventory. A click with the laser
    // selected must not place something after a later slot change.
    let place_triggered = horizon_input
        .as_deref_mut()
        .map(|hi| {
            let clicked = hi.place_clicks.take_tick() > 0;
            !hi.radial.open && clicked
        })
        .unwrap_or_else(|| mouse.just_pressed(MouseButton::Right));
    for mut preview in &mut ghost {
        preview.active = false;
    }
    for mut p in &mut q {
        if p.dead || ui.locked() {
            continue;
        }
        let Some(selected_index) = p.hot_slot() else {
            continue;
        };
        let Some(slot) = p.selected_item() else {
            continue;
        };
        if place_triggered && data::nutrition(&slot.item).is_some() {
            if !p.eat(selected_index) {
                p.toast("营养已充足");
            }
            continue;
        }
        let stocked = slot.n > 0 || p.creative();
        let Some(block_key) = data::item_by_key(&slot.item).and_then(|d| d.block) else {
            continue;
        };
        if keys.just_pressed(KeyCode::KeyR) {
            if keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]) {
                p.place_dir = None;
                p.toast("朝向：跟随视角");
            } else {
                let next = (p.effective_dir() + 1) % 4;
                p.place_dir = Some(next);
                p.toast(format!(
                    "朝向：{} · Shift+R 恢复自动",
                    ["东", "南", "西", "北"][next as usize]
                ));
            }
        }
        let b_def = data::block_by_key(block_key);
        let height = b_def.lowbox.unwrap_or(1.0);
        let Some((cell, normal, _)) = world.raycast(p.eye64(), p.look_dir(), 6.0) else {
            continue;
        };
        let t = [
            cell[0] + normal[0],
            cell[1] + normal[1],
            cell[2] + normal[2],
        ];
        let clear = normal != [0; 3]
            && (0..data::WORLD_H).contains(&t[1])
            && world.get(t[0], t[1], t[2]) == ids::AIR
            && placement_clear(p.pos, t, height)
            && parked.near(p.pos).is_none_or(|h| {
                h.contact(
                    DVec3::new(t[0] as f64 + 0.5, t[1] as f64, t[2] as f64 + 0.5),
                    0.5,
                    height.into(),
                )
                .is_none()
            });
        if !place_triggered || !clear || !stocked {
            if let Ok(mut preview) = ghost.single_mut() {
                preview.active = normal != [0; 3];
                preview.ok = clear && stocked;
                preview.pos = Vec3::new(
                    t[0] as f32 + 0.5,
                    t[1] as f32 + height * 0.5,
                    t[2] as f32 + 0.5,
                );
                preview.scale = Vec3::new(1.0, height, 1.0);
            }
            if place_triggered {
                audio::play(&mut commands, sfx.error.clone(), 0.5, None);
                p.toast(if stocked {
                    "空间不足，换个位置放置"
                } else {
                    "物品不足"
                });
            }
            continue;
        }
        if !p.creative() && p.inv.take_from_slot(selected_index, 1).is_none() {
            audio::play(&mut commands, sfx.error.clone(), 0.5, None);
            p.toast("物品状态已变化，请重试");
            continue;
        }
        world.set(t[0], t[1], t[2], b_def.id);
        stats.add(crate::achievements::Metric::BlocksPlaced, 1.0);
        if b_def.machine.is_some() {
            stats.add(crate::achievements::Metric::MachinesPlaced, 1.0);
        }
        net_ev.write(crate::network::BlockChanged {
            x: t[0],
            y: t[1],
            z: t[2],
            id: b_def.id,
            dir: p.effective_dir(),
        });
        if b_def.machine.is_some() {
            // avoid duplicates
            let exists = machines.iter().any(|(m, _)| m.pos == crate::cube::block(t));
            if !exists {
                crate::factory::spawn_machine(&mut commands, t, block_key, p.effective_dir());
            }
        }
        placed_ev.write(crate::quests::PlacedEvent {
            block: block_key.to_string(),
        });
        audio::play(&mut commands, sfx.place.clone(), 0.7, None);
    }
}

// ---------- Hotbar / drop ----------

fn hotbar_selection(
    current: i32,
    keys: &ButtonInput<KeyCode>,
    wheel: &AccumulatedMouseScroll,
    pixels_per_line: MouseScrollPixelsPerLine,
    input: Option<&mut crate::horizon_bridge::HorizonInputState>,
    fallback_scroll: &mut starforge_input::ScrollWheelHandler,
) -> Option<(i32, f32)> {
    let (queued, scroll) = if let Some(hi) = input {
        let slot = hi.hotbar.take_tick().last().copied();
        hi.hotbar.end_tick();
        (slot, &mut hi.scroll)
    } else {
        (None, fallback_scroll)
    };
    // Horizon's HotbarQueue only accepts 0..9 (exclusive): Digit0 is our
    // extra laser slot. Explicit key selections win over a wheel fling.
    let digits = [
        KeyCode::Digit1,
        KeyCode::Digit2,
        KeyCode::Digit3,
        KeyCode::Digit4,
        KeyCode::Digit5,
        KeyCode::Digit6,
        KeyCode::Digit7,
        KeyCode::Digit8,
        KeyCode::Digit9,
    ];
    let digit = if keys.just_pressed(KeyCode::Digit0) {
        Some(-1)
    } else {
        digits
            .iter()
            .rposition(|&key| keys.just_pressed(key))
            .or(queued)
            .map(|i| i as i32)
    };
    if let Some(slot) = digit {
        *scroll = default();
        return Some((slot, 0.35));
    }
    let y = wheel.delta.y;
    // Passing zero to the scroll handler clears its fractional remainder.
    if !y.is_finite() || y == 0.0 {
        return None;
    }
    let lines = match wheel.unit {
        MouseScrollUnit::Line => f64::from(y),
        MouseScrollUnit::Pixel => f64::from(y) / f64::from(*pixels_per_line),
    };
    let steps = scroll.on_mouse_scroll(0.0, lines).1.rem_euclid(10);
    (steps != 0).then(|| ((current + 1 + steps).rem_euclid(10) - 1, 0.3))
}

pub fn hotbar_system(
    keys: Res<ButtonInput<KeyCode>>,
    wheel: Res<AccumulatedMouseScroll>,
    pixels_per_line: Res<MouseScrollPixelsPerLine>,
    mut q: Query<&mut Player>,
    mut commands: Commands,
    sfx: Res<audio::Sfx>,
    ui: Res<UiState>,
    console: Option<Res<crate::horizon_bridge::HorizonConsoleUi>>,
    mut horizon_input: Option<ResMut<crate::horizon_bridge::HorizonInputState>>,
    mut fallback_scroll: Local<starforge_input::ScrollWheelHandler>,
) {
    if console.as_deref().is_some_and(|c| c.open) {
        return;
    }
    for mut p in &mut q {
        if p.dead || ui.locked() {
            continue;
        }
        if let Some((slot, volume)) = hotbar_selection(
            p.hot_idx,
            &keys,
            &wheel,
            *pixels_per_line,
            horizon_input.as_deref_mut(),
            &mut fallback_scroll,
        ) {
            p.hot_idx = slot;
            audio::play(&mut commands, sfx.click.clone(), volume, None);
        }
    }
}

// Only request the world and inventory drop assets on an actual drop edge.
fn drop_selected(
    keys: Res<ButtonInput<KeyCode>>,
    mut q: Query<&mut Player>,
    mut commands: Commands,
    world: Res<World>,
    sfx: Res<audio::Sfx>,
    ui: Res<UiState>,
    console: Option<Res<crate::horizon_bridge::HorizonConsoleUi>>,
    icons: Res<crate::ui::IconMaterials>,
) {
    if ui.locked() || console.as_deref().is_some_and(|c| c.open) {
        return;
    }
    for mut p in &mut q {
        if p.dead {
            continue;
        }
        // G: drop item
        if keys.just_pressed(KeyCode::KeyG) {
            let shift = keys.pressed(KeyCode::ShiftLeft) || keys.pressed(KeyCode::ShiftRight);
            if let Some(i) = p.hot_slot()
                && let Some(s) = p.inv.slots[i].clone()
            {
                let n = if shift { s.n } else { 1 };
                let dir = p.look_dir();
                let reach = world
                    .raycast(p.eye64(), dir, 0.7)
                    .map_or(0.7, |(_, _, d)| (d - 0.18).max(0.0));
                let drop_pos = p.eye() + dir * reach;
                let vel = Vec3::new(dir.x * 6.0, dir.y * 6.0 + 2.2, dir.z * 6.0);
                let Some(taken) = p.inv.take_from_slot(i, n) else {
                    continue;
                };
                spawn_drop(
                    &mut commands,
                    &world,
                    &icons,
                    drop_pos,
                    vel,
                    taken.item,
                    taken.n,
                    1.2,
                );
                audio::play(&mut commands, sfx.insert.clone(), 0.4, Some(0.85));
            }
        }
    }
}

/// Apply queued block breaks (world mutation must not happen in a query loop over World).
pub fn break_system(
    mut queue: ResMut<BreakQueue>,
    mut world: ResMut<World>,
    mut q: Query<&mut Player>,
    machines: Query<(
        Entity,
        &crate::factory::Machine,
        &crate::factory::MachineState,
    )>,
    mut commands: Commands,
    icons: Res<crate::ui::IconMaterials>,
    mut net_ev: MessageWriter<crate::network::BlockChanged>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut feedback: ResMut<crate::feedback::FeedbackAssets>,
    sfx: Res<audio::Sfx>,
    mut stats: ResMut<crate::achievements::PlayerStats>,
) {
    for (player_e, cell, drops, mult) in queue.0.drain(..) {
        stats.add(crate::achievements::Metric::BlocksMined, 1.0);
        let mut rng = crate::rng::Rng::new(
            (cell[0] as u32).wrapping_mul(73856093)
                ^ (cell[2] as u32).wrapping_mul(19349663)
                ^ (cell[1] as u32),
        );
        // 拆机内容返还（JS Factory.remove 退款），实体由 machine_sync_system 兜底清理
        if let Some((e, _m, st)) = machines
            .iter()
            .find(|(_, m, _)| m.pos == crate::cube::block(cell))
        {
            for (item, n) in crate::factory::machine_refund(st) {
                spawn_drop(
                    &mut commands,
                    &world,
                    &icons,
                    Vec3::new(
                        cell[0] as f32 + 0.5,
                        cell[1] as f32 + 0.5,
                        cell[2] as f32 + 0.5,
                    ),
                    Vec3::new((rng.next() - 0.5) * 2.2, 2.6, (rng.next() - 0.5) * 2.2),
                    item,
                    n,
                    0.4,
                );
            }
            commands.entity(e).despawn();
        }
        let broken_id = world.get(cell[0], cell[1], cell[2]);
        crate::feedback::spawn_block_burst(
            &mut commands,
            &mut feedback,
            &mut meshes,
            &mut materials,
            Vec3::new(
                cell[0] as f32 + 0.5,
                cell[1] as f32 + 0.5,
                cell[2] as f32 + 0.5,
            ),
            broken_id,
            (cell[0] as u32).wrapping_mul(73856093) ^ (cell[2] as u32).wrapping_mul(19349663),
        );
        let pitch = match data::block_by_id(broken_id).key {
            "glass" | "ice" => 1.32,
            "metal" | "iron_ore" | "titanium_ore" => 0.78,
            "leaves" | "fern" | "sodium_plant" | "oxygen_plant" => 1.15,
            "sand" | "snow" | "salt" => 1.08,
            _ => 1.0,
        };
        audio::play(&mut commands, sfx.break_block.clone(), 0.7, Some(pitch));
        world.set(cell[0], cell[1], cell[2], ids::AIR);
        net_ev.write(crate::network::BlockChanged {
            x: cell[0],
            y: cell[1],
            z: cell[2],
            id: ids::AIR,
            dir: 0,
        });
        let above = world.get(cell[0], cell[1] + 1, cell[2]);
        if data::block_by_id(above).cross {
            // 上方十字植物一并掉落（JS player.js:968-972）
            let plant = data::block_by_id(above);
            for d in plant.drops {
                if rng.next() <= d.chance {
                    let n = (d.n as f32 * mult).round() as i32;
                    if n > 0 {
                        spawn_drop(
                            &mut commands,
                            &world,
                            &icons,
                            Vec3::new(
                                cell[0] as f32 + 0.5,
                                cell[1] as f32 + 1.5,
                                cell[2] as f32 + 0.5,
                            ),
                            Vec3::new((rng.next() - 0.5) * 2.2, 2.6, (rng.next() - 0.5) * 2.2),
                            d.item.to_string(),
                            n,
                            0.4,
                        );
                    }
                }
            }
            world.set(cell[0], cell[1] + 1, cell[2], ids::AIR);
            net_ev.write(crate::network::BlockChanged {
                x: cell[0],
                y: cell[1] + 1,
                z: cell[2],
                id: ids::AIR,
                dir: 0,
            });
        }
        for d in drops {
            if rng.next() <= d.chance {
                let n = (d.n as f32 * mult).round() as i32;
                if n > 0 {
                    spawn_drop(
                        &mut commands,
                        &world,
                        &icons,
                        Vec3::new(
                            cell[0] as f32 + 0.5,
                            cell[1] as f32 + 0.5,
                            cell[2] as f32 + 0.5,
                        ),
                        Vec3::new((rng.next() - 0.5) * 2.2, 2.6, (rng.next() - 0.5) * 2.2),
                        d.item.to_string(),
                        n,
                        0.4,
                    );
                }
            }
        }
        if let Ok(mut p) = q.get_mut(player_e) {
            p.mining = None;
        }
    }
}

// ---------- Cursor grab management ----------

fn clear_ground_input(input: &mut crate::horizon_bridge::HorizonInputState) {
    input.hotbar.clear();
    input.clicks.clear();
    input.place_clicks.clear();
    input.gamepad_jump_pressed = false;
    input.scroll = default();
    input.mouse_look = default();
}

/// Keep queued flight/UI input out of the next frame on foot. Preserve
/// velocity while a menu is open so a midair pause can't cancel fall damage.
fn suspend_controls(
    mut players: Query<&mut Player>,
    mut commands: Commands,
    mut input: Option<ResMut<crate::horizon_bridge::HorizonInputState>>,
    mut camera: ResMut<PlayerCameraMode>,
    mode: Res<FlightMode>,
) {
    if let Some(hi) = input.as_deref_mut() {
        clear_ground_input(hi);
    }
    for mut p in &mut players {
        p.reset_controls();
        if *mode != FlightMode::Planet {
            p.on_ground = false;
            p.was_ground = false;
            p.in_liquid = false;
            camera.smoothed = false;
        }
        if let Some(e) = p.jet_entity.take() {
            commands.entity(e).despawn();
        }
    }
}

/// Ground-scene visibility can re-show every ground mesh during takeoff.
/// Explicitly hide tool visuals after the final mode switch, even in atmo.
fn hide_ground_tools(
    mut tools: Query<
        (&mut Visibility, Option<&mut Ghost>, Option<&mut PointLight>),
        Or<(With<Beam>, With<Ghost>)>,
    >,
    mode: Res<FlightMode>,
    mut ui: ResMut<UiState>,
) {
    for (mut visibility, ghost, light) in &mut tools {
        if let Some(mut l) = light {
            l.intensity = 0.0;
        }
        *visibility = Visibility::Hidden;
        if let Some(mut ghost) = ghost {
            ghost.active = false;
        }
    }
    if *mode != FlightMode::Station {
        ui.prompt = None;
    }
}

pub fn cursor_system(
    mut q: Query<(&mut Window, &mut CursorOptions), With<bevy::window::PrimaryWindow>>,
    ui: Res<UiState>,
    console: Option<Res<crate::horizon_bridge::HorizonConsoleUi>>,
    horizon_input: Option<Res<crate::horizon_bridge::HorizonInputState>>,
    capture_disabled: Option<Res<CursorCaptureDisabled>>,
) {
    if capture_disabled.is_some() {
        for (_window, mut opts) in &mut q {
            opts.grab_mode = CursorGrabMode::None;
            opts.visible = true;
        }
        return;
    }
    let console_open = console.as_deref().is_some_and(|c| c.open);
    let radial_open = horizon_input.as_deref().is_some_and(|hi| hi.radial.open);
    for (window, mut opts) in &mut q {
        let want_lock = window.focused && !ui.locked() && !console_open && !radial_open;
        let mode = if want_lock {
            CursorGrabMode::Locked
        } else {
            CursorGrabMode::None
        };
        if opts.grab_mode != mode || opts.visible == want_lock {
            opts.grab_mode = mode;
            opts.visible = !want_lock;
        }
    }
}

// ---------- Laser beam & interact prompt (former main.rs gameplay HUD) ----------

#[derive(Component)]
pub enum Beam {
    Core,
    Halo,
    Pulse(f32),
    Focus,
    Hotspot,
    Light,
}

/// Reuse these meshes for the entire session. Every part participates in
/// the same visibility cleanup as the placement ghost during flight.
pub fn spawn_beam(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
) {
    let tube = meshes.add(Cylinder::new(1.0, 1.0));
    let bead = meshes.add(Sphere::new(1.0).mesh().uv(12, 8));
    let ring = meshes.add(Torus::new(0.93, 1.0));
    let mut glow = |r, g, b, a| {
        materials.add(StandardMaterial {
            base_color: Color::linear_rgba(r, g, b, a),
            unlit: true,
            alpha_mode: AlphaMode::Add,
            fog_enabled: false,
            ..default()
        })
    };
    let core = glow(3.4, 1.85, 0.78, 0.94);
    let halo = glow(1.65, 0.31, 0.045, 0.22);
    let accent = glow(2.6, 0.78, 0.12, 0.66);
    for (part, mesh, material) in [
        (Beam::Core, tube.clone(), core.clone()),
        (Beam::Halo, tube, halo),
        (Beam::Pulse(0.0), bead.clone(), accent.clone()),
        (Beam::Pulse(0.5), bead.clone(), accent.clone()),
        (Beam::Focus, ring, accent),
        (Beam::Hotspot, bead, core),
    ] {
        commands.spawn((
            part,
            Mesh3d(mesh),
            MeshMaterial3d(material),
            bevy::light::NotShadowCaster,
            Visibility::Hidden,
            crate::InGame,
        ));
    }
    commands.spawn((
        Beam::Light,
        PointLight {
            color: Color::srgb(1.0, 0.42, 0.12),
            intensity: 0.0,
            range: 1.45,
            radius: 0.065,
            shadow_maps_enabled: false,
            ..default()
        },
        Visibility::Hidden,
        crate::InGame,
    ));
}

pub fn beam_system(
    avatar: Query<
        (&crate::char::NpcRig, &Visibility),
        (With<crate::horizon_hud::LocalEmoteTarget>, Without<Beam>),
    >,
    mut q: Query<(
        &Beam,
        &mut Transform,
        &mut Visibility,
        Option<&mut PointLight>,
    )>,
    player: Query<&Player>,
    time: Res<Time>,
) {
    let active = player
        .single()
        .ok()
        .and_then(|p| p.laser_reach.map(|r| (p, r)));
    let Some((p, reach)) = active else {
        for (_, _, mut vis, mut light) in &mut q {
            *vis = Visibility::Hidden;
            if let Some(l) = light.as_mut() {
                l.intensity = 0.0;
            }
        }
        return;
    };
    let dir = p.look_dir();
    let dist = reach.max(0.03);
    let right = Vec3::Y.cross(-p.forward());
    let muzzle = avatar
        .single()
        .ok()
        .filter(|(_, vis)| **vis != Visibility::Hidden)
        .and_then(|(rig, _)| rig.tool_origin())
        .unwrap_or_else(|| p.eye() + (right * 0.24 - right.cross(dir) * 0.19) * dist.min(1.0));
    let end = p.eye() + dir * dist;
    let beam = end - muzzle;
    let rotation = Quat::from_rotation_arc(Vec3::Y, beam.normalize_or(dir));
    let progress = p.mining.as_ref().map_or(0.0, |m| m.prog);
    let t = time.elapsed_secs_wrapped();
    let phase = p
        .mining
        .as_ref()
        .map_or(t / MINING_PERIOD, |m| m.dig_sound_t / MINING_PERIOD);
    let width = (1.0 + 0.24 * progress + 0.07 * (phase * std::f32::consts::TAU).cos())
        * dist.clamp(0.15, 1.0);
    for (part, mut tf, mut vis, light) in &mut q {
        *vis = Visibility::Visible;
        tf.rotation = rotation;
        match part {
            Beam::Core | Beam::Halo => {
                let radius = width
                    * if matches!(part, Beam::Core) {
                        0.009
                    } else {
                        0.033
                    };
                tf.translation = muzzle + beam * 0.5;
                tf.scale = Vec3::new(radius, beam.length(), radius);
            }
            Beam::Pulse(offset) => {
                let u = (phase * 0.5 + offset).fract();
                let radius = width * 0.026 * (std::f32::consts::PI * u).sin();
                tf.translation = muzzle + beam * u;
                tf.scale = Vec3::new(radius, (beam.length() * u.min(1.0 - u)).min(0.17), radius)
                    .max(Vec3::splat(0.0001));
            }
            Beam::Focus | Beam::Hotspot | Beam::Light => {
                let Some(m) = &p.mining else {
                    *vis = Visibility::Hidden;
                    if let Some(mut l) = light {
                        l.intensity = 0.0;
                    }
                    continue;
                };
                let normal = m.normal.normalize_or(-dir);
                tf.rotation = Quat::from_rotation_arc(Vec3::Y, normal);
                tf.translation = end + normal * 0.012;
                if let Some(mut l) = light {
                    tf.translation += normal * 0.23;
                    l.intensity = 360.0 * width * width;
                } else if matches!(part, Beam::Focus) {
                    tf.scale = Vec3::splat((0.18 - 0.13 * progress) * dist.min(1.0));
                } else {
                    tf.scale = Vec3::new(0.043, 0.018, 0.043) * width;
                }
            }
        }
    }
}

pub fn prompt_system(
    mut ui_state: ResMut<UiState>,
    player: Query<&Player>,
    world: Res<World>,
    machines: Query<&crate::factory::Machine>,
    game: Res<crate::space::SpaceGame>,
) {
    if ui_state.locked() {
        ui_state.prompt = None;
        return;
    }
    let Ok(p) = player.single() else {
        ui_state.prompt = None;
        return;
    };
    // 飞船优先（与登船判定半径一致：JS 4.5）
    if p.pos
        .distance(crate::cube::relative(p.pos, game.ship_pos).0)
        <= 4.5
    {
        ui_state.prompt = Some("[E] 检查飞船 / 登船".into());
        return;
    }
    let mut prompt = None;
    if let Some((cell, _n, dist)) = world.raycast(p.eye64(), p.look_dir(), 5.0)
        && dist <= 5.0
        && let Some(m) = machines.iter().find(|m| m.pos == crate::cube::block(cell))
    {
        prompt = Some(format!("[E] 打开{}", m.kind.label()));
    }
    ui_state.prompt = prompt;
}

// ---------- Enter/exit cursor handling ----------

fn on_enter_playing(
    mut windows: Query<&mut CursorOptions, With<bevy::window::PrimaryWindow>>,
    capture_disabled: Option<Res<CursorCaptureDisabled>>,
    mut camera: ResMut<PlayerCameraMode>,
    mut input: Option<ResMut<crate::horizon_bridge::HorizonInputState>>,
) {
    camera.smoothed = false;
    if let Some(hi) = input.as_deref_mut() {
        clear_ground_input(hi);
        hi.radial.cancel();
    }
    for mut opts in &mut windows {
        let capture = capture_disabled.is_none();
        opts.grab_mode = if capture {
            CursorGrabMode::Locked
        } else {
            CursorGrabMode::None
        };
        opts.visible = !capture;
    }
}

/// 返回主菜单时释放鼠标（否则菜单里光标不可见/被锁）。
fn on_exit_playing(mut windows: Query<&mut CursorOptions, With<bevy::window::PrimaryWindow>>) {
    for mut opts in &mut windows {
        opts.grab_mode = CursorGrabMode::None;
        opts.visible = true;
    }
}

// ---------- Plugin ----------

/// Player controller plugin: movement/combat/inventory systems plus the
/// shared camera bootstrap and enter/exit cursor locking.
pub struct PlayerPlugin;

impl Plugin for PlayerPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<PlayerCameraMode>()
            .add_systems(
                Update,
                publish_view
                    .in_set(GameSet::LateSwitchCursor)
                    .run_if(crate::app::scene_active),
            )
            .init_resource::<BreakQueue>()
            .add_systems(OnEnter(GameState::Playing), on_enter_playing)
            .add_systems(OnExit(GameState::Playing), on_exit_playing)
            .add_systems(
                Update,
                (
                    suspend_controls.run_if(not(ground_controls_active)),
                    // Sample aim before movement AND tool raycasts. A slot
                    // selected this frame must own the click this frame.
                    (
                        look_system,
                        movement_system,
                        collision_system.after(crate::suit::suit_input_system),
                    )
                        .chain()
                        .run_if(ground_controls_active),
                    survival_system.run_if(ground_mode),
                    (
                        hotbar_system,
                        drop_selected.run_if(|keys: Res<ButtonInput<KeyCode>>| {
                            keys.just_pressed(KeyCode::KeyG)
                        }),
                        mining_system,
                        break_system.run_if(|queue: Res<BreakQueue>| !queue.0.is_empty()),
                        placement_system,
                    )
                        .chain()
                        .run_if(ground_controls_active),
                )
                    .chain()
                    .in_set(GameSet::GroundPlayer)
                    .run_if(in_state(GameState::Playing)),
            )
            .add_systems(
                Update,
                (
                    camera_toggle_system.run_if(ground_controls_active),
                    camera_system.run_if(ground_mode),
                )
                    .chain()
                    .in_set(GameSet::LateLook)
                    .run_if(in_state(GameState::Playing)),
            )
            .add_systems(
                Update,
                cursor_system
                    .in_set(GameSet::LateSwitchCursor)
                    .run_if(in_state(GameState::Playing)),
            )
            .add_systems(
                Update,
                (
                    (beam_system, prompt_system)
                        .chain()
                        .run_if(ground_controls_active),
                    hide_ground_tools.run_if(not(ground_controls_active)),
                )
                    .in_set(GameSet::HudGhostPlayer)
                    .run_if(in_state(GameState::Playing)),
            );
    }
}

#[cfg(test)]
mod control_tests {
    use super::*;
    use crate::horizon_bridge::{HorizonConsoleUi, HorizonInputState};

    fn player(y: f32) -> Player {
        let mut p = Player::new(Difficulty::Normal);
        p.pos = DVec3::new(0.5, y.into(), 0.5);
        p
    }

    #[test]
    fn sprint_stops_at_hull_and_pilot_can_stand_on_canopy() {
        use crate::space::{ShipAsset, ShipState, hull::Hull};
        let ship = ShipState {
            pos: DVec3::new(96., 41.25, 96.),
            ..default()
        };
        let asset = ShipAsset {
            entity: Some(Entity::PLACEHOLDER),
            data: default(),
        };
        let hull = Hull::new(ship.pos, &ship, &asset).unwrap();
        let mut p = player(40.);
        p.pos = DVec3::new(96., 40., 91.);
        p.vel.z = 65.;
        let grid = |_, y, _| if y < 40 { ids::STONE } else { 0 };
        move_with_ship(&mut p, 0.1, false, grid, Some(hull));
        assert_eq!(p.vel.z, 0.);
        assert!(p.pos.z < 93.2 && p.pos.z > 92.);
        assert!(hull.contact(p.pos, W.into(), H.into()).is_none());
        p.pos = ship.pos + DVec3::new(0., 3., -0.7);
        p.vel = Vec3::NEG_Y * 35.;
        move_with_ship(&mut p, 0.1, false, grid, Some(hull));
        assert!(p.on_ground);
        assert!(
            (p.pos.y - (41.25 + f64::from(crate::space::roof_height(&asset.data)))).abs() < 1e-6
        );
    }

    #[test]
    fn view_tracks_motion_without_rounding_the_simulation() {
        let mut app = App::new();
        app.add_systems(Update, publish_view);
        let entity = app.world_mut().spawn(player(1.)).id();
        for x in [0.5, -900000.125, 900000.125] {
            let mut p = app.world_mut().get_mut::<Player>(entity).unwrap();
            p.pos.x = x;
            p.yaw = 0.75;
            app.update();
            let view = app.world().get::<PlayerView>(entity).unwrap();
            assert_eq!(view.pos.x, x);
            assert_eq!(view.yaw, 0.75);
        }
    }

    #[test]
    fn hud_inventory_and_health_are_published_without_mutating_stacks() {
        let mut app = App::new();
        app.add_systems(Update, publish_view);
        let mut p = player(2.);
        for (i, n) in [3, -1, i32::MAX].into_iter().enumerate() {
            p.inv.slots[i] = Some(crate::inventory::Slot {
                item: "medkit".into(),
                n,
                stack_id: Some(i as u64 + 1),
            });
        }
        let entity = app.world_mut().spawn(p).id();
        app.update();
        let p = app.world().get::<Player>(entity).unwrap();
        assert_eq!(p.inv.slots[0].as_ref().unwrap().stack_id, Some(1));
        assert_eq!(
            p.inv.count_item("medkit"),
            app.world().get::<SupplyView>(entity).unwrap().medkits
        );
        assert_eq!(
            p.stats.hp + p.stats.shield,
            app.world().get::<VitalView>(entity).unwrap().pool
        );
        let mut p = app.world_mut().get_mut::<Player>(entity).unwrap();
        p.inv = default();
        p.dead = true;
        app.update();
        assert!(app.world().get::<VitalView>(entity).unwrap().dead);
        assert_eq!(app.world().get::<SupplyView>(entity).unwrap().medkits, 0);
    }

    #[test]
    fn small_steps_survive_far_from_origin() {
        let mut p = player(1.);
        p.pos.x = 900_000.25;
        p.vel.x = 0.125;
        move_body(&mut p, 1. / 64., false, floor);
        assert_eq!(p.pos.x, 900_000.25 + 1. / 512.);
    }

    fn floor(_: i32, y: i32, _: i32) -> u8 {
        if y == 0 { ids::SAND } else { ids::AIR }
    }

    #[test]
    fn precision_walk_holds_a_ledge_but_allows_sliding_and_jumping() {
        let floor = |x: i32, y: i32, _: i32| if x < 1 && y == 0 { ids::SAND } else { ids::AIR };
        for dt in [0.1, 1.0 / 60.0] {
            let mut p = player(1.);
            p.on_ground = true;
            p.precision_walk = true;
            p.pos.x = 1.28;
            p.vel = Vec3::new(4.0, -0.1, 1.0);
            move_body(&mut p, dt, true, floor);
            assert!(p.on_ground && p.pos.x < 1.3 && p.pos.z > 0.5);
            assert_eq!(p.vel.x, 0.0);
            p.jump_buffer_t = JUMP_BUFFER;
            assert!(p.take_jump());
            p.vel.x = 4.;
            move_body(&mut p, dt, true, floor);
            assert!(!p.on_ground && p.pos.x > 1.3 && p.pos.y > 1.);
        }
    }

    #[test]
    fn sweeping_across_blocks_resets_damage_without_retriggering_every_frame() {
        for fps in [30, 60, 144] {
            let mut active = None;
            let mut strikes = 0;
            for frame in 0..fps {
                let (progress, strike) =
                    Mining::advance(&mut active, [frame, 0, 0], Vec3::Y, 0.1, 1.0 / fps as f32);
                assert_eq!(progress, 0.1);
                strikes += i32::from(strike);
            }
            assert_eq!(strikes, 5);
            let (progress, _) = Mining::advance(&mut active, [fps - 1, 0, 0], Vec3::Z, 0.2, 0.01);
            assert!((progress - 0.3).abs() < 1e-6);
            assert_eq!(active.unwrap().normal, Vec3::Z);
        }
    }

    #[test]
    fn beam_tracks_the_hit_and_releases_the_contact_light() {
        let mut app = App::new();
        app.init_resource::<Time>()
            .init_resource::<Assets<Mesh>>()
            .init_resource::<Assets<StandardMaterial>>()
            .add_systems(
                Startup,
                |mut commands: Commands,
                 mut meshes: ResMut<Assets<Mesh>>,
                 mut mats: ResMut<Assets<StandardMaterial>>| {
                    spawn_beam(&mut commands, &mut meshes, &mut mats);
                },
            )
            .init_resource::<UiState>()
            .insert_resource(FlightMode::Planet)
            .add_systems(
                Update,
                (beam_system, hide_ground_tools.run_if(not(ground_mode))).chain(),
            );
        let mut p = player(1.0);
        p.laser_reach = Some(3.0);
        p.mining = Some(Mining {
            target: [0; 3],
            normal: Vec3::Z,
            prog: 0.5,
            dig_sound_t: 0.0,
        });
        let hit = p.eye() + p.look_dir() * 3.0;
        let id = app.world_mut().spawn(p).id();
        for stage in 0..4 {
            if stage == 3 {
                *app.world_mut().resource_mut::<FlightMode>() = FlightMode::Space;
            }
            app.update();
            let w = app.world_mut();
            let mut shown = 0;
            for (part, tf, vis, light) in w
                .query::<(&Beam, &Transform, &Visibility, Option<&PointLight>)>()
                .iter(w)
            {
                if *vis == Visibility::Visible {
                    shown += 1;
                }
                if matches!(part, Beam::Core) {
                    assert!(tf.transform_point(Vec3::Y * 0.5).distance(hit) < 0.001);
                }
                if let Some(l) = light {
                    assert_eq!(l.intensity > 0.0, stage == 0);
                }
            }
            assert_eq!(shown, [7, 4, 0, 0][stage]);
            let mut p = w.get_mut::<Player>(id).unwrap();
            p.mining = None;
            if stage == 1 {
                p.laser_reach = None;
            } else if stage == 2 {
                p.laser_reach = Some(3.0);
                Mining::advance(&mut p.mining, [0; 3], Vec3::Z, 0.1, 0.016);
            }
        }
    }

    #[test]
    fn laser_stops_at_an_exposed_target_and_never_pierces_cover() {
        let dir = Vec3::NEG_Z;
        assert_eq!(laser_contact(dir * 4., dir, 0.5, 6.), Some(3.5));
        assert_eq!(laser_contact(dir * 4., dir, 0.5, 3.9), None);
        assert_eq!(laser_contact(dir * 4. + Vec3::X, dir, 0.5, 6.), None);
        assert_eq!(laser_contact(-dir, dir, 0.5, 6.), None);
        assert_eq!(laser_contact(dir * 0.2, dir, 0.5, 6.), Some(0.));
    }

    #[test]
    fn short_tap_lands_and_jumps_once_without_holding_or_firing_jet() {
        let mut p = player(1.45);
        p.vel.y = -8.0;
        p.jump_buffer_t = JUMP_BUFFER;
        assert!(approaching_floor(&p, floor));
        assert!(!approaching_floor(&p, |_, _, _| ids::AIR));
        assert!(move_body(&mut p, 0.1, true, floor));
        assert_eq!(p.last_fall_speed, 8.0);
        assert!(!p.on_ground && p.vel.y > 0.0);
        assert_eq!(p.jump_buffer_t, 0.0);
        p.jump_buffer_t = JUMP_BUFFER;
        assert!(!p.take_jump(), "jump must consume coyote time too");
    }

    #[test]
    fn buffered_jump_uses_contact_time_not_end_of_slow_frame() {
        for (remaining, jumps) in [(0.035, true), (0.01, false)] {
            let mut p = player(1.05);
            p.jump_buffer_t = remaining;
            p.vel.y = -2.0;
            assert_eq!(move_body(&mut p, 0.1, true, floor), jumps);
            assert_eq!(p.on_ground, !jumps);
        }
    }

    #[test]
    fn ledge_grace_is_short_and_single_use() {
        let ledge = |x, y, z| if x == 0 { floor(x, y, z) } else { ids::AIR };
        for wait in [0.02, 0.16] {
            let mut p = player(1.0);
            p.on_ground = true;
            p.vel.x = 10.0;
            move_body(&mut p, 0.1, true, ledge);
            assert!(!p.on_ground && p.was_ground);
            for _ in 0..2 {
                move_body(&mut p, wait * 0.5, true, ledge);
            }
            p.jump_buffer_t = JUMP_BUFFER;
            assert_eq!(p.take_jump(), wait < COYOTE_TIME);
            assert!(!p.take_jump());
        }
    }

    #[test]
    fn low_fps_fall_snaps_to_surface_and_damages_only_once() {
        for damage in [false, true] {
            let mut p = player(2.9);
            p.vel = Vec3::new(7.2, -40.0, 0.0);
            move_body(&mut p, 0.4, damage, floor);
            assert!(p.on_ground && !p.was_ground);
            assert_eq!(p.surface, crate::particles::FootSurface::Sand);
            assert_eq!(p.pos.y, 1.0);
            assert!((p.pos.x - 1.22).abs() < 1e-4);
            assert_eq!(p.last_fall_speed, 40.0);
            move_body(&mut p, 0.1, damage, floor);
            assert!(p.on_ground && p.was_ground);
            assert_eq!(p.last_fall_speed, 0.0);
            assert_eq!(p.stats.hp + p.stats.shield, if damage { 7.0 } else { 14.0 });
        }
    }

    #[test]
    fn step_up_needs_headroom_and_does_not_climb_full_walls() {
        for (block, roof, height) in [
            (ids::BELT, false, 1.2),
            (ids::SLAB, false, 1.45),
            (ids::SLAB, true, 1.0),
            (ids::STONE, false, 1.0),
        ] {
            let mut p = player(1.0);
            p.on_ground = true;
            p.vel.x = 8.0;
            move_body(&mut p, 0.1, true, |x, y, z| {
                if x == 1 && y == 1 {
                    block
                } else if y == 3 && roof {
                    ids::STONE
                } else {
                    floor(x, y, z)
                }
            });
            assert!((p.pos.y - height).abs() < f64::from(f32::EPSILON));
            assert_eq!(p.pos.x > 1.0, height > 1.0);
            assert!(p.on_ground);
        }
    }

    #[test]
    fn placement_and_collision_share_face_and_slab_clearance() {
        let pos = DVec3::new(1.0 - f64::from(W), 1.45, 0.5);
        assert!(placement_clear(pos, [1, 1, 0], 1.0));
        assert!(placement_clear(pos, [0, 1, 0], 0.45));
        assert!(!placement_clear(pos, [0, 1, 0], 1.0));
        assert!(!placement_clear(pos, [0, 3, 0], 1.0));
    }

    #[test]
    fn wall_contact_does_not_trigger_spawn_recovery_on_next_frame() {
        let wall = |x, y, z| {
            if x == 0 && (1..=3).contains(&y) {
                ids::STONE
            } else {
                floor(x, y, z)
            }
        };
        let mut p = player(1.0);
        p.pos.x = 1.5;
        p.on_ground = true;
        for _ in 0..5 {
            p.vel = Vec3::new(-7.2, -0.4, 1.0);
            move_body(&mut p, 0.1, true, wall);
            assert!((p.pos.x - (1.0 + f64::from(W))).abs() < 1e-5);
            assert_eq!(p.pos.y, 1.0);
            assert!(p.on_ground);
        }
        assert!(p.pos.z > 0.9);
    }

    #[test]
    fn respawn_clears_transient_motion_not_inventory_selection() {
        let mut p = player(2.0);
        p.hot_idx = 6;
        p.last_fall_speed = 40.0;
        p.on_ground = true;
        p.in_liquid = true;
        p.jump_buffer_t = JUMP_BUFFER;
        p.coyote_t = COYOTE_TIME;
        p.respawn_at(Vec3::ZERO);
        assert!(!p.in_liquid && !p.on_ground);
        assert_eq!(p.last_fall_speed + p.coyote_t + p.jump_buffer_t, 0.0);
        assert_eq!(p.hot_idx, 6);
    }

    #[test]
    fn wheel_handles_idle_frames_pixel_units_and_multiple_notches() {
        let keys = ButtonInput::default();
        let mut scroll = default();
        let mut pixels_per_line = MouseScrollPixelsPerLine::default();
        *pixels_per_line = 50.0;
        let mut select = |unit, y| {
            let wheel = AccumulatedMouseScroll {
                unit,
                delta: Vec2::new(0.0, y),
            };
            hotbar_selection(-1, &keys, &wheel, pixels_per_line, None, &mut scroll).map(|s| s.0)
        };
        assert_eq!(select(MouseScrollUnit::Pixel, 40.0), None);
        assert_eq!(select(MouseScrollUnit::Line, 0.0), None);
        assert_eq!(select(MouseScrollUnit::Pixel, 10.0), Some(0));
        assert_eq!(select(MouseScrollUnit::Line, -2.0), Some(7));
        assert_eq!(select(MouseScrollUnit::Line, 3.0), Some(2));
        assert_eq!(select(MouseScrollUnit::Line, f32::NAN), None);
    }

    #[test]
    fn laser_shortcut_wins_over_digit_queue_and_scroll() {
        let mut hi = HorizonInputState::default();
        hi.hotbar.push(1);
        hi.hotbar.push(9);
        let mut keys = ButtonInput::default();
        keys.press(KeyCode::Digit0);
        let wheel = AccumulatedMouseScroll {
            delta: Vec2::Y,
            ..default()
        };
        assert_eq!(
            hotbar_selection(3, &keys, &wheel, default(), Some(&mut hi), &mut default()),
            Some((-1, 0.35))
        );
        assert!(hi.hotbar.is_empty());
    }

    #[test]
    fn yaw_does_not_pull_vertical_aim_away_from_feet() {
        let mut p = player(1.0);
        turn_player(&mut p, 0.0, 2.0);
        for _ in 0..100 {
            turn_player(&mut p, 0.3, 0.0);
        }
        assert!(p.yaw.abs() <= std::f32::consts::PI);
        assert!(p.look_dir().distance(-Vec3::Y) < 1e-5);
        assert_eq!(stick_axis([0.1, 0.1], 0.18), Vec2::ZERO);
        assert!((stick_axis([0.6, 0.0], 0.2).x - 0.5).abs() < 1e-5);
    }

    #[test]
    fn cockpit_console_and_radial_discard_ground_edges_and_keep_saved_selection() {
        let mut app = App::new();
        app.init_resource::<HorizonInputState>()
            .init_resource::<HorizonConsoleUi>()
            .init_resource::<PlayerCameraMode>()
            .init_resource::<FlightMode>()
            .init_resource::<UiState>()
            .add_systems(Update, suspend_controls.run_if(not(ground_controls_active)));
        let entity = app.world_mut().spawn(player(4.0)).id();
        for (mode, console, wheel, active) in [
            (FlightMode::Planet, false, false, true),
            (FlightMode::Planet, true, false, false),
            (FlightMode::Planet, false, true, false),
            (FlightMode::Seated, false, false, false),
            (FlightMode::Space, false, false, false),
        ] {
            *app.world_mut().resource_mut::<FlightMode>() = mode;
            app.world_mut().resource_mut::<HorizonConsoleUi>().open = console;
            let mut hi = app.world_mut().resource_mut::<HorizonInputState>();
            hi.radial.open = wheel;
            hi.hotbar.push(3);
            hi.place_clicks.press();
            let mut p = app.world_mut().get_mut::<Player>(entity).unwrap();
            p.hot_idx = 5;
            p.jump_buffer_t = JUMP_BUFFER;
            p.vel.y = -9.0;
            app.update();
            let hi = app.world().resource::<HorizonInputState>();
            let p = app.world().get::<Player>(entity).unwrap();
            assert_eq!(hi.hotbar.is_empty(), !active);
            assert_eq!(hi.place_clicks.count() != 0, active);
            assert_eq!(p.jump_buffer_t > 0.0, active);
            assert_eq!(p.hot_idx, 5);
            assert_eq!(p.vel.y, -9.0);
        }
    }

    #[test]
    fn mouse_sens_scales_ground_look_proportionally() {
        fn run_look(mouse_sens: f32, with_horizon_input: bool) -> (f32, f32) {
            let mut app = App::new();
            let mut time = Time::<()>::default();
            time.advance_by(std::time::Duration::from_millis(16));
            app.insert_resource(time)
                .insert_resource(AccumulatedMouseMotion {
                    delta: Vec2::new(40.0, -20.0),
                })
                .init_resource::<UiState>()
                .insert_resource(crate::save::Settings {
                    mouse_sens,
                    ..Default::default()
                })
                .add_systems(Update, look_system);
            if with_horizon_input {
                app.init_resource::<HorizonInputState>();
            }
            let entity = app.world_mut().spawn(player(4.0)).id();
            app.update();
            let p = app.world().get::<Player>(entity).unwrap();
            (p.yaw, p.pitch)
        }

        for with_hi in [true, false] {
            let (yaw_half, pitch_half) = run_look(0.5, with_hi);
            let (yaw_one, pitch_one) = run_look(1.0, with_hi);
            let (yaw_double, pitch_double) = run_look(2.0, with_hi);
            assert!(yaw_one.abs() > 1e-4, "with_hi={with_hi}: yaw must move");
            assert!(pitch_one.abs() > 1e-4, "with_hi={with_hi}: pitch must move");
            assert!(
                (yaw_half / yaw_one - 0.5).abs() < 1e-3,
                "with_hi={with_hi}: expected 0.5x yaw, got {} vs {}",
                yaw_half,
                yaw_one
            );
            assert!(
                (pitch_half / pitch_one - 0.5).abs() < 1e-3,
                "with_hi={with_hi}: expected 0.5x pitch, got {} vs {}",
                pitch_half,
                pitch_one
            );
            assert!(
                (yaw_double / yaw_one - 2.0).abs() < 1e-3,
                "with_hi={with_hi}: expected 2.0x yaw, got {} vs {}",
                yaw_double,
                yaw_one
            );
            assert!(
                (pitch_double / pitch_one - 2.0).abs() < 1e-3,
                "with_hi={with_hi}: expected 2.0x pitch, got {} vs {}",
                pitch_double,
                pitch_one
            );
        }
    }

    #[test]
    fn blueprint_paste_does_not_switch_perspective() {
        let mut app = App::new();
        let mut keys = ButtonInput::default();
        keys.press(KeyCode::ControlRight);
        keys.press(KeyCode::KeyV);
        app.insert_resource(keys)
            .init_resource::<PlayerCameraMode>()
            .add_systems(Update, camera_toggle_system);
        app.update();
        assert!(!app.world().resource::<PlayerCameraMode>().third_person);
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .release(KeyCode::ControlRight);
        app.update();
        assert!(app.world().resource::<PlayerCameraMode>().third_person);
    }
}

#[cfg(test)]
mod equipment_tests {
    use super::*;

    #[test]
    fn equipment_replaces_only_its_slot_and_changes_caps() {
        let mut player = Player::new(crate::data::Difficulty::Normal);
        assert_eq!(player.stat_max("o2"), 100.0);
        assert!(player.equipment.equip("oxygen_tank").unwrap().is_none());
        assert_eq!(player.stat_max("o2"), 180.0);
        assert!(player.equipment.equip("thermal_module").unwrap().is_none());
        let previous = player.equipment.equip("cryo_module").unwrap();
        assert_eq!(previous.as_deref(), Some("thermal_module"));
        assert_eq!(player.hazard_resistance("cold"), 0.65);
        assert_eq!(player.hazard_resistance("heat"), 0.0);
    }

    #[test]
    fn equipment_sanitizer_removes_wrong_slot_items() {
        let mut equipment = Equipment {
            suit: Some("oxygen_tank".into()),
            tool: Some("laser_mk2".into()),
            ..default()
        };
        equipment.sanitize();
        assert!(equipment.suit.is_none());
        assert_eq!(equipment.tool.as_deref(), Some("laser_mk2"));
    }
}

#[cfg(test)]
mod nutrition_tests {
    use super::*;
    #[test]
    fn meals_pay_once_and_clamp_recovery() {
        let mut p = Player::new(Difficulty::Normal);
        p.inv.add_item("banquet", 2);
        let i = p
            .inv
            .slots
            .iter()
            .position(|s| s.as_ref().is_some_and(|s| s.item == "banquet"))
            .unwrap();
        assert!(!p.eat(i));
        p.stats.hp = 7.;
        p.stats.o2 = 95.;
        p.stats.satiety = 50.;
        assert!(p.eat(i));
        assert_eq!((p.stats.hp, p.stats.o2, p.stats.satiety), (8., 100., 100.));
        assert_eq!(p.inv.count_item("banquet"), 1);
        assert!(!p.eat(i));
    }
    #[test]
    fn galley_uses_harvest_and_fuel() {
        let mut p = Player::new(Difficulty::Normal);
        let recipe = data::RECIPES
            .iter()
            .find(|r| r.id == "cook_ration")
            .unwrap();
        p.inv.add_item("greens", 1);
        assert!(!p.inv.pay_items(recipe.inputs));
        assert_eq!(p.inv.count_item("greens"), 1);
        p.inv.add_item("carbon", 1);
        assert!(p.inv.pay_items(recipe.inputs));
        assert!(data::nutrition(recipe.output.0).is_some());
    }
}
