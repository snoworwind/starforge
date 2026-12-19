//! Wave 6 (Round 1): Deep Gameplay Integration powered by `horizon-client-core`.
//!
//! Wires three core Horizon gameplay subsystems directly into STARFORGE:
//! - `horizon_client_core::gamerules::GameRules`: live planet rules (`advance_time`,
//!   `advance_weather`, `keep_inventory`, `natural_health_regeneration`) that genuinely
//!   gate day/night progression, weather/storm updates, and regeneration.
//! - `horizon_client_core::bossbar::BossBars`: dynamic top-center tactical boss/event bars
//!   for active planetary storms and critical suit alarms.
//! - `horizon_client_core::scoreboard::Scoreboard`: live colony telemetry sidebar tracking
//!   exosuit vitals, factory/inventory provenance stacks, async chunks, and co-op players.

use bevy::prelude::*;
use bevy_egui::{EguiContexts, egui};
use horizon_client_core::bossbar::{BossBars, color_rgb};
use horizon_client_core::gamerules::{GameRules, Value as RuleValue};
use horizon_client_core::scoreboard::{RenderType, Scoreboard, literal};

use crate::horizon_rpg::ExosuitAttributes;
use crate::storms::{StormKind, StormState};

/// Live planetary game rules backed by `horizon_client_core::gamerules::GameRules`.
#[derive(Resource)]
pub struct StarforgeGameRules {
    pub rules: GameRules,
}

impl Default for StarforgeGameRules {
    fn default() -> Self {
        Self {
            rules: GameRules::default(),
        }
    }
}

const SUPPORTED_GAMERULES: &[&str] = &[
    "advance_time",
    "advance_weather",
    "keep_inventory",
    "natural_health_regeneration",
    "fall_damage",
    "immediate_respawn",
    "spawn_mobs",
];

impl StarforgeGameRules {
    /// Normalize legacy camelCase aliases into Horizon 26.3 canonical snake_case rule names.
    pub fn canonical_name(name: &str) -> &str {
        match name.trim() {
            "doDaylightCycle" => "advance_time",
            "doWeatherCycle" => "advance_weather",
            "keepInventory" => "keep_inventory",
            "naturalRegeneration" => "natural_health_regeneration",
            "fallDamage" => "fall_damage",
            "doImmediateRespawn" => "immediate_respawn",
            "doMobSpawning" => "spawn_mobs",
            other => other,
        }
    }

    pub fn is_supported(key: &str) -> bool {
        SUPPORTED_GAMERULES.contains(&key)
    }

    pub fn bool_rule(&self, name: &str) -> bool {
        let key = Self::canonical_name(name);
        match self.rules.get(key) {
            Some(RuleValue::Bool(v)) => v,
            _ => true,
        }
    }

    pub fn get_display(&self, name: &str) -> Option<String> {
        let key = Self::canonical_name(name);
        if !Self::is_supported(key) {
            return None;
        }
        self.rules.get(key).map(|v| format!("{key}={v}"))
    }

    pub fn set_rule(&mut self, name: &str, val: &str) -> Result<String, String> {
        let key = Self::canonical_name(name);
        if !Self::is_supported(key) || self.rules.rule(key).is_none() {
            return Err(format!(
                "unsupported gamerule '{name}'; supported: {}",
                SUPPORTED_GAMERULES.join(", ")
            ));
        }
        if self.rules.set_string(key, val.trim()) {
            let cur = self
                .rules
                .get(key)
                .map(|v| v.to_string())
                .unwrap_or_else(|| val.to_string());
            Ok(format!("gamerule {key} = {cur}"))
        } else {
            Err(format!("invalid value '{val}' for gamerule '{key}'"))
        }
    }

    pub fn summary_line(&self) -> String {
        format!(
            "advance_time={} advance_weather={} keep_inventory={} natural_regen={} fall_damage={} immediate_respawn={} spawn_mobs={}",
            self.bool_rule("advance_time"),
            self.bool_rule("advance_weather"),
            self.bool_rule("keep_inventory"),
            self.bool_rule("natural_health_regeneration"),
            self.bool_rule("fall_damage"),
            self.bool_rule("immediate_respawn"),
            self.bool_rule("spawn_mobs"),
        )
    }
}

/// Active planetary event & emergency bars backed by `horizon_client_core::bossbar::BossBars`.
#[derive(Resource, Default)]
pub struct StarforgeBossBarState {
    pub bars: BossBars,
}

/// Live colony objective sidebar backed by `horizon_client_core::scoreboard::Scoreboard`.
#[derive(Resource)]
pub struct StarforgeScoreboardState {
    pub visible: bool,
    pub board: Scoreboard,
    pub cached_entries: Vec<(String, String)>,
    pub dirty: bool,
    sync_acc: f32,
}

impl Default for StarforgeScoreboardState {
    fn default() -> Self {
        let mut board = Scoreboard::default();
        board.add_objective(
            "colony",
            "dummy",
            literal("星穹殖民地指标"),
            RenderType::Integer,
            false,
            None,
        );
        board.set_display_objective("sidebar", Some("colony"));
        Self {
            visible: false,
            board,
            cached_entries: Vec::with_capacity(8),
            dirty: true,
            sync_acc: 0.0,
        }
    }
}

fn upsert_bar(bars: &mut BossBars, id: &str, title: &str, color: &str, value: i32, max: i32) {
    if bars.get(id).is_none() {
        bars.add(id, literal(title));
    }
    if let Some(bar) = bars.get_mut(id) {
        if bar.name.as_str() != Some(title) {
            bar.name = literal(title);
        }
        if bar.color != color {
            bar.color.clear();
            bar.color.push_str(color);
        }
        let clamped_max = max.max(1);
        bar.value = value.clamp(0, clamped_max);
        bar.max = clamped_max;
        bar.visible = true;
    }
}

/// Synchronize Horizon BossBars, Scoreboard, and storm/hazard status effects every frame.
#[allow(clippy::too_many_arguments)]
pub fn horizon_gameplay_tick_system(
    time: Res<Time>,
    mut bossbars: ResMut<StarforgeBossBarState>,
    mut scoreboard: ResMut<StarforgeScoreboardState>,
    mut attrs: ResMut<ExosuitAttributes>,
    storm: Option<Res<StormState>>,
    net: Option<Res<crate::network::NetworkState>>,
    chunk_tasks: Option<Res<crate::world::ChunkTaskQueue>>,
    ui: Option<Res<crate::ui::UiState>>,
    players: Query<&crate::player::Player>,
) {
    let dt = time.delta_secs();

    // 2. Drive BossBar & Exosuit `starforge:hazard_exposure` from active planetary storm
    if let Some(s) = storm.as_deref() {
        if s.kind != StormKind::None && s.intensity > 0.05 {
            let (color, label) = match s.kind {
                StormKind::Lightning => ("purple", "⚡ 行星雷暴警报"),
                StormKind::Sandstorm => ("yellow", "🌪 强沙尘暴来袭"),
                StormKind::MeteorShower => ("red", "☄ 流星雨撞击警戒"),
                StormKind::Aurora => ("green", "✦ 极光磁暴现象"),
                StormKind::None => ("white", ""),
            };
            upsert_bar(
                &mut bossbars.bars,
                "starforge:storm",
                label,
                color,
                (s.intensity * 100.0).round() as i32,
                100,
            );

            // Hazardous storms apply movement slow unless storm resistance >= 75%
            let hazardous = matches!(
                s.kind,
                StormKind::Lightning | StormKind::Sandstorm | StormKind::MeteorShower
            );
            if !ui.as_deref().is_some_and(|u| u.locked())
                && hazardous
                && s.intensity > 0.35
                && attrs.resist_storm.value() < 0.75
            {
                if let Some(eff) = attrs.effects.get_mut("starforge:hazard_exposure") {
                eff.details.duration = 40;
            } else {
                attrs.apply_effect("starforge:hazard_exposure", "风暴滞阻", 40, 0, 0xF5_9E_0B);
            }
            }
        } else {
            bossbars.bars.remove("starforge:storm");
        }
    } else {
        bossbars.bars.remove("starforge:storm");
    }

    // 3. Critical suit alarm BossBars (Oxygen / Hull)
    if let Ok(p) = players.single() {
        let max_hp = (attrs.max_hp.value() as f32).max(1.0);
        let max_o2 = (attrs.max_o2.value() as f32).max(1.0);
        if !p.dead && p.stats.hp > 0.0 && p.stats.hp < max_hp * 0.35 {
            upsert_bar(
                &mut bossbars.bars,
                "starforge:hull_critical",
                "⚠ 外骨骼结构危急",
                "red",
                (p.stats.hp * 10.0).round() as i32,
                (max_hp * 10.0).round() as i32,
            );
        } else {
            bossbars.bars.remove("starforge:hull_critical");
        }
        if !p.dead && p.stats.o2 < max_o2 * 0.25 {
            upsert_bar(
                &mut bossbars.bars,
                "starforge:o2_critical",
                "⚠ 氧气储备告急",
                "blue",
                p.stats.o2.round() as i32,
                max_o2.round() as i32,
            );
        } else {
            bossbars.bars.remove("starforge:o2_critical");
        }
    } else {
        bossbars.bars.remove("starforge:hull_critical");
        bossbars.bars.remove("starforge:o2_critical");
    }

    // 4. Sync Scoreboard colony metrics at 2 Hz to avoid per-frame churn
    scoreboard.sync_acc += dt;
    if scoreboard.dirty || scoreboard.sync_acc >= 0.5 {
        scoreboard.dirty = false;
        scoreboard.sync_acc = 0.0;
        if let Ok(p) = players.single() {
            scoreboard
                .board
                .set("外骨骼生命", "colony", (p.stats.hp * 10.0).round() as i32);
            scoreboard
                .board
                .set("护盾能量", "colony", (p.stats.shield * 10.0).round() as i32);
            scoreboard
                .board
                .set("氧气储备", "colony", p.stats.o2.round() as i32);
        }
        let stacks = crate::inventory::allocated_stack_count();
        scoreboard
            .board
            .set("累计分配栈", "colony", stacks.min(i32::MAX as u64) as i32);
        let online = net
            .as_deref()
            .map(|n| if n.connected { n.players.len().max(1) } else { 1 })
            .unwrap_or(1);
        scoreboard.board.set("在线探险家", "colony", online as i32);
        let async_chunks = chunk_tasks
            .as_deref()
            .map(|q| q.completed_async_gen)
            .unwrap_or(0);
        scoreboard.board.set(
            "异步区块数",
            "colony",
            async_chunks.min(i32::MAX as u64) as i32,
        );
        let obj_name = scoreboard
            .board
            .display_objective("sidebar")
            .map(|o| o.name.clone())
            .unwrap_or_else(|| "colony".to_string());
        let entries = scoreboard.board.list_scores(&obj_name);
        scoreboard.cached_entries.clear();
        for e in entries {
            scoreboard.cached_entries.push((e.owner, e.value.to_string()));
        }
    }
}

const ACTIVE_BOSSBAR_IDS: &[&str] = &[
    "starforge:storm",
    "starforge:hull_critical",
    "starforge:o2_critical",
];

/// Render active Horizon BossBars (top-center, ground mode only, zero per-frame allocations)
/// and optional Colony Scoreboard sidebar (right).
pub fn horizon_gameplay_ui_system(
    mut contexts: EguiContexts,
    bossbars: Res<StarforgeBossBarState>,
    scoreboard: Res<StarforgeScoreboardState>,
    mode: Option<Res<crate::space::FlightMode>>,
) {
    let Ok(ctx) = contexts.ctx_mut() else {
        return;
    };
    let screen = ctx.content_rect();

    // 1. Top-center Horizon BossBars (compact 26px stride so <=3 bars stay above toasts at y=90)
    let in_space = mode.as_deref().is_some_and(|m| m.space_scene());
    if !in_space {
        let mut y = screen.top() + 10.0;
        let mut painter: Option<egui::Painter> = None;
        let bar_w = 260.0_f32;
        let bar_h = 8.0_f32;
        let cx = screen.center().x;
        for &id in ACTIVE_BOSSBAR_IDS {
            let Some(bar) = bossbars.bars.get(id) else {
                continue;
            };
            if !bar.visible {
                continue;
            }
            let p = painter.get_or_insert_with(|| {
                ctx.layer_painter(egui::LayerId::new(
                    egui::Order::Foreground,
                    egui::Id::new("horizon_bossbars"),
                ))
            });
            let rgb = color_rgb(&bar.color);
            let fill = egui::Color32::from_rgb(
                ((rgb >> 16) & 0xFF) as u8,
                ((rgb >> 8) & 0xFF) as u8,
                (rgb & 0xFF) as u8,
            );
            let title = bar.name.as_str().unwrap_or(&bar.id);
            p.text(
                egui::pos2(cx, y),
                egui::Align2::CENTER_TOP,
                title,
                egui::FontId::proportional(11.5),
                egui::Color32::WHITE,
            );
            let rect = egui::Rect::from_min_size(
                egui::pos2(cx - bar_w * 0.5, y + 14.0),
                egui::vec2(bar_w, bar_h),
            );
            p.rect_filled(rect, 3.0, egui::Color32::from_black_alpha(180));
            let frac = bar.progress().clamp(0.0, 1.0);
            if frac > 0.0 {
                let fill_rect = egui::Rect::from_min_size(
                    rect.min,
                    egui::vec2(bar_w * frac, bar_h),
                );
                p.rect_filled(fill_rect, 3.0, fill);
            }
            p.rect_stroke(
                rect,
                3.0,
                egui::Stroke::new(1.0, egui::Color32::from_white_alpha(110)),
                egui::StrokeKind::Inside,
            );
            y += 26.0;
        }
    }

    // 2. Right-side Colony Scoreboard sidebar (toggled via `/scoreboard` or F8)
    if scoreboard.visible {
        if let Some(obj) = scoreboard.board.display_objective("sidebar") {
            let title = obj.display_name.as_str().unwrap_or(&obj.name);
            egui::Area::new(egui::Id::new("horizon_scoreboard_sidebar"))
                .fixed_pos(egui::pos2(screen.right() - 210.0, screen.center().y + 20.0))
                .interactable(false)
                .show(ctx, |ui| {
                    egui::Frame::NONE
                        .fill(egui::Color32::from_black_alpha(165))
                        .corner_radius(6.0)
                        .inner_margin(8.0)
                        .show(ui, |ui| {
                            ui.set_min_width(185.0);
                            ui.colored_label(egui::Color32::from_rgb(0xFF, 0xD1, 0x66), title);
                            ui.separator();
                            for (owner, value) in &scoreboard.cached_entries {
                                ui.horizontal(|ui| {
                                    ui.label(owner);
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            ui.colored_label(
                                                egui::Color32::from_rgb(0x7D, 0xFF, 0x8A),
                                                value.as_str(),
                                            );
                                        },
                                    );
                                });
                            }
                        });
                });
        }
    }
}
