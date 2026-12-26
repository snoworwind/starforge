//! Corner minimap: a cached top-down terrain snapshot with live entity markers.
//!
//! Terrain is sampled from the generative height field plus the loaded chunk
//! voxels. A rolling cache rechecks chunk revisions every 350 ms. Markers are
//! drawn every frame on top. `N` toggles the map on the ground (in space the
//! same key opens the ship computer, so the two never conflict).

use bevy::prelude::*;
use bevy_egui::{EguiContexts, egui};

use crate::player::PlayerView;
use crate::schedule::GameState;
use crate::ui::{
    ScanState, UiState,
    cartography::{Projection, Survey},
};
use egui::{Color32, Rect, Stroke, vec2};

pub const MAP_PIXELS: usize = 132;
const REFRESH_SECONDS: f32 = 0.35;

#[derive(Resource)]
pub struct MinimapState {
    pub visible: bool,
}

#[derive(Resource, Default)]
struct MinimapSurvey {
    refresh_timer: f32,
    survey: Survey,
}

impl Default for MinimapState {
    fn default() -> Self {
        Self { visible: true }
    }
}

/// A compact map leaves room for the centered suit controls and hotbar. Don't
/// sample terrain when there isn't room for even the small instrument.
pub(crate) fn map_size(viewport: Rect) -> f32 {
    if viewport.width() < 480.0 || viewport.height() < 380.0 {
        0.0
    } else {
        ((viewport.width() - 350.0) * 0.42)
            .min(viewport.height() * 0.25)
            .clamp(96.0, 176.0)
            .floor()
    }
}

/// Terrain colour for a surface block. Tuned to read at a glance rather than
/// to be literal.
pub fn surface_color(key: &str, height: i32) -> (u8, u8, u8) {
    let base = match key {
        "grass" => (94, 158, 72),
        "meadow" => (139, 178, 78),
        "gneiss" => (89, 95, 97),
        "shell_sand" => (215, 198, 152),
        "coralstone" => (180, 134, 116),
        "tidal_mud" => (86, 87, 49),
        "silt" => (128, 116, 72),
        "dune_sand" => (220, 173, 101),
        "redbed" => (176, 90, 56),
        "steppe" => (180, 157, 82),
        "scrub" => (135, 131, 65),
        "heath" => (113, 115, 53),
        "cedar_duff" => (97, 82, 52),
        "moss" => (81, 119, 50),
        "humus" => (86, 61, 43),
        "karst" => (135, 145, 107),
        "fell" => (148, 171, 83),
        "till" => (119, 117, 121),
        "blue_ice" => (145, 197, 218),
        "larch_duff" => (134, 112, 61),
        "beach_sand" => (231, 206, 151),
        "chalk" => (217, 209, 184),

        "prairie" => (183, 158, 76),
        "clay" | "shingles" => (169, 86, 55),
        "peat" | "loam" | "podzol" => (94, 75, 48),
        "cedar_leaf" | "redwood_leaf" => (39, 85, 55),
        "larch_leaf" => (184, 161, 55),
        "palm_leaf" | "willow_leaf" | "mangrove_leaf" => (97, 140, 53),
        "palm_log" | "willow_log" | "cedar_log" | "mangrove_log" | "redwood_log" | "larch_log"
        | "pine_log" | "birch_log" => (154, 126, 77),
        "needles" => (33, 82, 68),
        "birch_leaf" => (140, 175, 67),
        "acacia_leaf" => (153, 151, 64),
        "jungle_leaf" => (31, 103, 48),
        "limestone" | "gravel" => (173, 165, 142),
        "redmoss" => (156, 82, 74),
        "dirt" => (122, 90, 60),
        "stone" => (120, 122, 126),
        "sand" | "sandstone" => (206, 186, 130),
        "salt" => (222, 222, 226),
        "snow" => (238, 242, 248),
        "ice" => (188, 220, 240),
        "water" => (58, 106, 190),
        "lava" => (232, 108, 40),
        "log" | "planks" => (128, 92, 54),
        "leaves" => (58, 122, 58),
        "mush_stem" => (150, 118, 96),
        "mush_cap" => (150, 78, 122),
        "basalt" | "obsidian" => (54, 50, 58),
        "ash" => (92, 88, 86),
        "alien" => (118, 84, 148),
        "crystal" | "glow_shroom" => (110, 190, 200),
        "amber" => (196, 142, 58),
        "rust" | "ferrous" => (140, 92, 74),
        "hive" => (190, 156, 70),
        "murk" => (74, 104, 84),
        "metal" | "machine" => (150, 158, 168),
        "concrete" | "white_panel" => (176, 178, 180),
        "planks_b" => (130, 104, 66),
        _ => (104, 108, 112),
    };
    // Height shading: peaks lighter, valleys darker.
    let shade = (((height - 40) as f32) * 0.006).clamp(-0.22, 0.22);
    let adjust = |channel: u8| ((channel as f32 * (1.0 + shade)) as i32).clamp(0, 255) as u8;
    (adjust(base.0), adjust(base.1), adjust(base.2))
}

/// N toggles the minimap on the ground.
pub fn minimap_hotkey_system(
    keys: Res<ButtonInput<KeyCode>>,
    ui_state: Res<UiState>,
    mode: Res<crate::space::FlightMode>,
    mut minimap: ResMut<MinimapState>,
    console: Option<Res<crate::horizon_bridge::HorizonConsoleUi>>,
) {
    if ui_state.locked()
        || console.as_deref().is_some_and(|c| c.open)
        || !matches!(
            *mode,
            crate::space::FlightMode::Planet | crate::space::FlightMode::Seated
        )
    {
        return;
    }
    if keys.just_pressed(KeyCode::KeyN) {
        minimap.visible = !minimap.visible;
    }
}

// A 132-texel square covers 396 blocks regardless of UI scale.
fn prepare_minimap(
    time: Res<Time>,
    mut map: ResMut<MinimapSurvey>,
    state: Res<State<GameState>>,
    world: Option<Res<crate::world::World>>,
    player: Query<&PlayerView>,
    visible: Res<MinimapState>,
    mode: Res<crate::space::FlightMode>,
    windows: Query<&Window, With<bevy::window::PrimaryWindow>>,
) {
    if !visible.visible
        || !matches!(
            *mode,
            crate::space::FlightMode::Planet | crate::space::FlightMode::Seated
        )
    {
        return;
    }
    let (Some(world), Ok(player)) = (world, player.single()) else {
        return;
    };
    if windows
        .single()
        .is_ok_and(|w| w.width() < 480. || w.height() < 380.)
    {
        return;
    }
    if *state.get() == GameState::Playing {
        map.refresh_timer -= time.delta_secs();
    }
    let due = map.refresh_timer <= 0.;
    if due {
        map.refresh_timer = REFRESH_SECONDS;
    }
    let view = Projection {
        frame: Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::splat(MAP_PIXELS as f32)),
        center: player.pos.as_vec3().xz(),
        blocks_per_point: 3.,
    };
    map.survey
        .prepare(&world, view, 3, [MAP_PIXELS + 16; 2], due);
}

fn minimap_system(
    mut contexts: EguiContexts,
    ui_state: Res<UiState>,
    mode: Res<crate::space::FlightMode>,
    minimap: Res<MinimapState>,
    mut map: ResMut<MinimapSurvey>,
    player: Query<&PlayerView>,
    creatures: Query<(&crate::creatures::Creature, &Transform)>,
    machines: Query<&crate::factory::Machine>,
    scans: Res<ScanState>,
    game: Option<Res<crate::space::SpaceGame>>,
) {
    if ui_state.locked()
        || !minimap.visible
        || !matches!(
            *mode,
            crate::space::FlightMode::Planet | crate::space::FlightMode::Seated
        )
    {
        return;
    }

    let Ok(player) = player.single() else { return };
    let Ok(ctx) = contexts.ctx_mut() else { return };
    if !crate::ui::egui_fonts_ready(ctx) {
        return;
    }
    let viewport = ctx.content_rect();
    let size = map_size(viewport);
    if size == 0.0 {
        return;
    }
    let frame = Rect::from_min_size(
        viewport.left_bottom() + vec2(16.0, -size - 37.0),
        egui::Vec2::splat(size),
    );
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Middle,
        egui::Id::new("minimap"),
    ));
    let shell = Rect::from_min_max(frame.min - vec2(4.0, 4.0), frame.max + vec2(4.0, 25.0));
    let dark = Color32::from_rgba_unmultiplied(6, 20, 34, 232);
    let teal = Color32::from_rgb(102, 238, 216);
    painter.rect(
        shell,
        4,
        dark,
        Stroke::new(1.0, Color32::from_rgb(48, 93, 112)),
        egui::StrokeKind::Inside,
    );
    let view = Projection {
        frame,
        center: Vec2::new(player.pos.as_vec3().x, player.pos.as_vec3().z),
        blocks_per_point: MAP_PIXELS as f32 * 3.0 / size,
    };
    map.survey
        .paint(&painter, view, Color32::from_rgb(208, 224, 235));
    let rect = frame.shrink(3.0);
    let world_to_map = |position: Vec3| view.at(position.x, position.z);
    // 50-m range ring, independent of map size.
    painter.circle_stroke(
        frame.center(),
        50.0 / view.blocks_per_point,
        Stroke::new(1.0, Color32::from_white_alpha(86)),
    );
    // Paint compass points below markers so a due-north return arrow can
    // still be seen. Small maps keep the single north reference.
    for (label, pos) in [
        ("N", frame.center_top() + vec2(0.0, 8.0)),
        ("W", frame.left_center() + vec2(8.0, 0.0)),
        ("E", frame.right_center() - vec2(8.0, 0.0)),
        ("S", frame.center_bottom() - vec2(0.0, 8.0)),
    ] {
        if size < 132.0 && label != "N" {
            continue;
        }
        painter.rect_filled(Rect::from_center_size(pos, vec2(16.0, 16.0)), 2, dark);
        painter.text(
            pos,
            egui::Align2::CENTER_CENTER,
            label,
            egui::FontId::monospace(11.5),
            if label == "N" {
                teal
            } else {
                Color32::from_gray(224)
            },
        );
    }
    // Machines.
    for machine in &machines {
        let position = Vec3::new(
            machine.pos[0] as f32 + 0.5,
            0.0,
            machine.pos[2] as f32 + 0.5,
        );
        let p = world_to_map(position);
        if rect.contains(p) {
            painter.rect(
                Rect::from_center_size(p, vec2(4.0, 4.0)),
                0,
                teal,
                Stroke::new(0.75, dark),
                egui::StrokeKind::Outside,
            );
        }
    }
    // Wildlife (aggressive bright red, passive amber).
    for (creature, transform) in &creatures {
        if creature.hp <= 0.0 {
            continue;
        }
        let p = world_to_map(transform.translation);
        if !rect.contains(p) {
            continue;
        }
        let aggressive = matches!(
            creature.kind,
            "crab" | "beetle" | "hopper" | "skiff" | "halite" | "embercat" | "ram" | "sentinel"
        ) && creature.aggro_t > 0.0;
        let color = if creature.kind == "sentinel" {
            egui::Color32::from_rgb(0xff, 0x55, 0x55)
        } else if aggressive {
            egui::Color32::from_rgb(0xff, 0x8a, 0x40)
        } else {
            egui::Color32::from_rgb(0xff, 0xd9, 0x66)
        };
        painter.circle(p, 2.2, color, Stroke::new(0.9, dark));
    }
    // Live resource echoes use hollow diamonds so they remain distinguishable
    // from factory squares even without colour.
    for scan in &scans.echoes {
        let [x, _, z] = scan.cell;
        let p = view.at(x as f32 + 0.5, z as f32 + 0.5);
        if rect.contains(p) {
            let focused = Some(*scan) == scans.focus();
            let size = if focused { 5.0 } else { 3.0 };
            let up = vec2(0.0, size);
            let right = vec2(size, 0.0);
            painter.add(egui::Shape::convex_polygon(
                vec![p - up, p + right, p + up, p - right],
                dark,
                Stroke::new(
                    1.0,
                    if focused {
                        Color32::from_rgb(255, 203, 111)
                    } else {
                        teal
                    },
                ),
            ));
        }
    }
    if let Some(game) = game.as_deref() {
        for mark in &game.marks {
            let pos = view.at(mark.x as f32, mark.z as f32);
            if rect.shrink(2.0).contains(pos) {
                painter.line_segment([pos, pos - vec2(0.0, 5.0)], Stroke::new(2.0, dark));
                painter.circle(
                    pos - vec2(0.0, 4.0),
                    2.5,
                    Color32::from_rgb(255, 195, 85),
                    Stroke::new(1.0, dark),
                );
            }
        }
        // The home beacon becomes a bearing arrow beyond the survey area.
        let p = world_to_map(game.ship_pos.as_vec3());
        let bounds = frame.shrink(8.0);
        if bounds.contains(p) {
            painter.circle(p, 5.0, dark, Stroke::new(1.5, teal));
            painter.circle_filled(p, 2.5, Color32::WHITE);
        } else {
            let d = p - bounds.center();
            let edge = bounds.center() + d * (bounds.width() * 0.5 / d.x.abs().max(d.y.abs()));
            let dir = d.normalized();
            painter.circle_filled(edge, 7.0, dark);
            painter.arrow(edge - dir * 5.0, dir * 10.0, Stroke::new(2.0, teal));
        }
    }
    // Player arrow (map is north-up, arrow follows yaw).
    let center_p = rect.center();
    let forward = Vec2::new(-player.yaw.sin(), -player.yaw.cos());
    let side = Vec2::new(forward.y, -forward.x);
    let tip = center_p + egui::vec2(forward.x, forward.y) * 7.0;
    let left = center_p + egui::vec2(side.x, side.y) * 4.0 - egui::vec2(forward.x, forward.y) * 3.0;
    let right =
        center_p - egui::vec2(side.x, side.y) * 4.0 - egui::vec2(forward.x, forward.y) * 3.0;
    painter.add(egui::Shape::convex_polygon(
        vec![tip, left, right],
        egui::Color32::from_rgb(0xff, 0xff, 0xff),
        egui::Stroke::new(1.0, egui::Color32::from_rgb(0x10, 0x14, 0x1a)),
    ));
    let caption = frame.left_bottom() + vec2(2.0, 12.0);
    let heading = (-player.yaw.to_degrees()).round().rem_euclid(360.0) as u16;
    painter.text(
        caption,
        egui::Align2::LEFT_CENTER,
        format!("{heading:03}°"),
        egui::FontId::monospace(12.0),
        teal,
    );
    painter.text(
        caption + vec2(size - 4.0, 0.0),
        egui::Align2::RIGHT_CENTER,
        if size >= 132.0 {
            "半径 50 m  ·  N 隐藏"
        } else {
            "N 隐藏"
        },
        egui::FontId::proportional(11.0),
        Color32::from_rgb(193, 220, 234),
    );
}

pub struct MinimapPlugin;

impl Plugin for MinimapPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<MinimapState>()
            .init_resource::<MinimapSurvey>()
            .add_systems(
                Update,
                (
                    minimap_hotkey_system.run_if(in_state(GameState::Playing)),
                    prepare_minimap.run_if(|ui: Res<UiState>| !ui.locked()),
                    minimap_system.run_if(in_state(GameState::Playing)),
                )
                    .chain()
                    .in_set(crate::schedule::GameSet::HudMain)
                    .run_if(crate::app::scene_active),
            );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_are_distinct_for_key_families() {
        let grass = surface_color("grass", 60);
        let sand = surface_color("sand", 60);
        let water = surface_color("water", 60);
        assert_ne!(grass, sand);
        assert_ne!(sand, water);
        assert_ne!(grass, water);
        // Channels are valid and never fully black.
        for key in ["grass", "sand", "water", "snow", "lava", "alien"] {
            let (r, g, b) = surface_color(key, 60);
            assert!((r as u32 + g as u32 + b as u32) > 30, "{key}");
        }
    }

    #[test]
    fn height_shading_brightens_peaks() {
        let low = surface_color("stone", 10);
        let high = surface_color("stone", 90);
        assert!(high.0 > low.0 && high.1 > low.1);
    }

    #[test]
    fn compact_map_leaves_room_for_centered_ability_keys() {
        for width in [480.0, 640.0, 720.0, 850.0, 1024.0] {
            let frame = Rect::from_min_size(egui::pos2(0.0, 0.0), vec2(width, 720.0));
            assert!(20.0 + map_size(frame) < width * 0.5 - 77.0);
        }
    }
}
