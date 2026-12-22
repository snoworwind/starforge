//! Wave 5 Track 2: F7 Modular Tactical HUD (`horizon-pvp-hud`), Discord Rich Presence
//! (`horizon-discord`), and Exosuit Emote Engine (`horizon-cosmetics`).

use std::path::Path;

use bevy::prelude::*;
use bevy_egui::{EguiContexts, egui};
use horizon_cosmetics::{BODY, Bone, Ease, Emote, Key as EmoteKey, Pose, Target, Track};
use horizon_discord::Status as DiscordStatus;
use horizon_platform::hooks::{Dimension, GameMode, Play};
use horizon_pvp_hud::pvp_hud::{
    Clicks, Key as HudKey, Layout as HudLayout, Speed as HudSpeed, WidgetId, facing,
    from_fractions, key_rect, keys_size, tenths,
};

use crate::horizon_bridge::{HorizonInputState, HorizonPerfState, PlayerAction};
use crate::horizon_rpg::{ExosuitAttributes, OptifineVisualPack};

const HUD_LAYOUT_PATH: &str = "saves/starforge-hud.txt";

/// Modular Tactical HUD resource backed by `horizon-pvp-hud`.
#[derive(Resource)]
pub struct ExosuitHudState {
    pub visible: bool,
    pub layout: HudLayout,
    pub clicks_lmb: Clicks,
    pub clicks_rmb: Clicks,
    pub speed: HudSpeed,
    pub speed_tenths: u32,
}

impl Default for ExosuitHudState {
    fn default() -> Self {
        let mut layout = HudLayout::default();
        if let Ok(text) = std::fs::read_to_string(HUD_LAYOUT_PATH) {
            for line in text.lines() {
                if let Some(val) = line.strip_prefix("hudPlace:") {
                    layout.parse(val);
                }
            }
        } else {
            // Default clean PC tactical layout (below top-left vitals panel to avoid overlap)
            layout.get_mut(WidgetId::Coords).at = Some((0.015, 0.30));
            layout.get_mut(WidgetId::Fps).at = Some((0.015, 0.38));
            layout.get_mut(WidgetId::Keys).at = Some((0.88, 0.76));
            layout.get_mut(WidgetId::Effects).at = Some((0.015, 0.46));
        }
        Self {
            visible: false,
            layout,
            clicks_lmb: Clicks::default(),
            clicks_rmb: Clicks::default(),
            speed: HudSpeed::default(),
            speed_tenths: 0,
        }
    }
}

impl ExosuitHudState {
    pub fn save_layout(&self) {
        let mut out = String::new();
        self.layout.serialize(&mut out);
        if let Some(parent) = Path::new(HUD_LAYOUT_PATH).parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Err(err) = horizon_server_files::durable::write(
            std::path::Path::new(HUD_LAYOUT_PATH),
            out.as_bytes(),
        ) {
            bevy::log::warn!("failed to save HUD layout {}: {err}", HUD_LAYOUT_PATH);
        }
    }
}

/// Non-blocking Discord Rich Presence bridge backed by `horizon-discord`.
#[derive(Resource)]
pub struct DiscordPresenceState {
    pub enabled: bool,
    last_summary: String,
    last_state_key: (bool, u8, usize, usize, u8, u8),
}

impl Default for DiscordPresenceState {
    fn default() -> Self {
        horizon_discord::start(false);
        horizon_discord::set(DiscordStatus::Menus);
        Self {
            enabled: horizon_discord::enabled(),
            last_summary: "Menus".to_string(),
            last_state_key: (false, 0, 0, 0, 0, 0),
        }
    }
}

impl DiscordPresenceState {
    pub fn toggle(&mut self) -> bool {
        self.enabled = !self.enabled;
        horizon_discord::set_enabled(self.enabled);
        if !self.enabled {
            horizon_discord::set(DiscordStatus::Off);
        }
        self.enabled
    }
}

/// Built-in procedural Exosuit Emotes evaluated via `horizon-cosmetics::Emote::pose_body`.
#[derive(Resource, Default)]
pub struct ExosuitEmoteState {
    pub active_name: Option<String>,
    pub active_emote: Option<Emote>,
    pub elapsed_ticks: f32,
}

impl ExosuitEmoteState {
    pub fn play(&mut self, name: &str) -> Result<String, String> {
        let key = name.trim().to_ascii_lowercase();
        if key == "stop" || key == "none" {
            self.active_name = None;
            self.active_emote = None;
            self.elapsed_ticks = 0.0;
            return Ok("emote stopped".to_string());
        }
        let emote = build_builtin_emote(&key).ok_or_else(|| {
            format!("unknown emote '{name}' (available: wave, salute, cheer, dance, stop)")
        })?;
        self.active_name = Some(key.clone());
        self.active_emote = Some(emote);
        self.elapsed_ticks = 0.0;
        Ok(format!("playing emote: {key}"))
    }

    /// Evaluate current 6-bone body pose via `horizon_cosmetics::Emote::pose_body`.
    pub fn sample_poses(&self) -> Option<[Pose; 6]> {
        let emote = self.active_emote.as_ref()?;
        let rest = [[0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0]; 6];
        let mut poses = rest;
        let w = emote.weight(self.elapsed_ticks);
        emote.pose_body(self.elapsed_ticks, w, &rest, &mut poses);
        Some(poses)
    }
}

fn build_builtin_emote(name: &str) -> Option<Emote> {
    match name {
        "wave" => Some(Emote {
            length: 40.0,
            looping: false,
            blend: 4.0,
            tracks: vec![Track {
                target: Target::Bone(Bone::RightArm),
                keys: vec![
                    EmoteKey {
                        t: 0.0,
                        offset: [0.0; 3],
                        rotation: [0.0, 0.0, 0.0],
                        scale: 1.0,
                        ease: Ease::Smooth,
                    },
                    EmoteKey {
                        t: 8.0,
                        offset: [0.0; 3],
                        rotation: [-2.6, 0.0, -0.35],
                        scale: 1.0,
                        ease: Ease::Smooth,
                    },
                    EmoteKey {
                        t: 16.0,
                        offset: [0.0; 3],
                        rotation: [-2.6, 0.0, 0.35],
                        scale: 1.0,
                        ease: Ease::Smooth,
                    },
                    EmoteKey {
                        t: 24.0,
                        offset: [0.0; 3],
                        rotation: [-2.6, 0.0, -0.35],
                        scale: 1.0,
                        ease: Ease::Smooth,
                    },
                    EmoteKey {
                        t: 32.0,
                        offset: [0.0; 3],
                        rotation: [-2.6, 0.0, 0.25],
                        scale: 1.0,
                        ease: Ease::Smooth,
                    },
                    EmoteKey {
                        t: 40.0,
                        offset: [0.0; 3],
                        rotation: [0.0, 0.0, 0.0],
                        scale: 1.0,
                        ease: Ease::Smooth,
                    },
                ],
            }],
        }),
        "salute" => Some(Emote {
            length: 45.0,
            looping: false,
            blend: 5.0,
            tracks: vec![
                Track {
                    target: Target::Bone(Bone::RightArm),
                    keys: vec![
                        EmoteKey {
                            t: 0.0,
                            offset: [0.0; 3],
                            rotation: [0.0, 0.0, 0.0],
                            scale: 1.0,
                            ease: Ease::InOut,
                        },
                        EmoteKey {
                            t: 10.0,
                            offset: [0.0; 3],
                            rotation: [-2.2, 0.4, 0.3],
                            scale: 1.0,
                            ease: Ease::InOut,
                        },
                        EmoteKey {
                            t: 35.0,
                            offset: [0.0; 3],
                            rotation: [-2.2, 0.4, 0.3],
                            scale: 1.0,
                            ease: Ease::InOut,
                        },
                        EmoteKey {
                            t: 45.0,
                            offset: [0.0; 3],
                            rotation: [0.0, 0.0, 0.0],
                            scale: 1.0,
                            ease: Ease::InOut,
                        },
                    ],
                },
                Track {
                    target: Target::Bone(Bone::Head),
                    keys: vec![
                        EmoteKey {
                            t: 0.0,
                            offset: [0.0; 3],
                            rotation: [0.0, 0.0, 0.0],
                            scale: 1.0,
                            ease: Ease::Smooth,
                        },
                        EmoteKey {
                            t: 12.0,
                            offset: [0.0; 3],
                            rotation: [-0.08, 0.0, 0.0],
                            scale: 1.0,
                            ease: Ease::Smooth,
                        },
                        EmoteKey {
                            t: 45.0,
                            offset: [0.0; 3],
                            rotation: [0.0, 0.0, 0.0],
                            scale: 1.0,
                            ease: Ease::Smooth,
                        },
                    ],
                },
            ],
        }),
        "cheer" => Some(Emote {
            length: 40.0,
            looping: false,
            blend: 4.0,
            tracks: vec![
                Track {
                    target: Target::Bone(Bone::LeftArm),
                    keys: vec![
                        EmoteKey {
                            t: 0.0,
                            offset: [0.0; 3],
                            rotation: [0.0, 0.0, 0.0],
                            scale: 1.0,
                            ease: Ease::Smooth,
                        },
                        EmoteKey {
                            t: 10.0,
                            offset: [0.0; 3],
                            rotation: [-2.8, 0.0, 0.25],
                            scale: 1.0,
                            ease: Ease::Smooth,
                        },
                        EmoteKey {
                            t: 28.0,
                            offset: [0.0; 3],
                            rotation: [-2.5, 0.0, 0.15],
                            scale: 1.0,
                            ease: Ease::Smooth,
                        },
                        EmoteKey {
                            t: 40.0,
                            offset: [0.0; 3],
                            rotation: [0.0, 0.0, 0.0],
                            scale: 1.0,
                            ease: Ease::Smooth,
                        },
                    ],
                },
                Track {
                    target: Target::Bone(Bone::RightArm),
                    keys: vec![
                        EmoteKey {
                            t: 0.0,
                            offset: [0.0; 3],
                            rotation: [0.0, 0.0, 0.0],
                            scale: 1.0,
                            ease: Ease::Smooth,
                        },
                        EmoteKey {
                            t: 10.0,
                            offset: [0.0; 3],
                            rotation: [-2.8, 0.0, -0.25],
                            scale: 1.0,
                            ease: Ease::Smooth,
                        },
                        EmoteKey {
                            t: 28.0,
                            offset: [0.0; 3],
                            rotation: [-2.5, 0.0, -0.15],
                            scale: 1.0,
                            ease: Ease::Smooth,
                        },
                        EmoteKey {
                            t: 40.0,
                            offset: [0.0; 3],
                            rotation: [0.0, 0.0, 0.0],
                            scale: 1.0,
                            ease: Ease::Smooth,
                        },
                    ],
                },
            ],
        }),
        "dance" => Some(Emote {
            length: 40.0,
            looping: true,
            blend: 4.0,
            tracks: vec![
                Track {
                    target: Target::Bone(Bone::LeftArm),
                    keys: vec![
                        EmoteKey {
                            t: 0.0,
                            offset: [0.0; 3],
                            rotation: [-1.4, 0.0, 0.4],
                            scale: 1.0,
                            ease: Ease::Smooth,
                        },
                        EmoteKey {
                            t: 20.0,
                            offset: [0.0; 3],
                            rotation: [-2.2, 0.0, -0.2],
                            scale: 1.0,
                            ease: Ease::Smooth,
                        },
                        EmoteKey {
                            t: 40.0,
                            offset: [0.0; 3],
                            rotation: [-1.4, 0.0, 0.4],
                            scale: 1.0,
                            ease: Ease::Smooth,
                        },
                    ],
                },
                Track {
                    target: Target::Bone(Bone::RightArm),
                    keys: vec![
                        EmoteKey {
                            t: 0.0,
                            offset: [0.0; 3],
                            rotation: [-2.2, 0.0, 0.2],
                            scale: 1.0,
                            ease: Ease::Smooth,
                        },
                        EmoteKey {
                            t: 20.0,
                            offset: [0.0; 3],
                            rotation: [-1.4, 0.0, -0.4],
                            scale: 1.0,
                            ease: Ease::Smooth,
                        },
                        EmoteKey {
                            t: 40.0,
                            offset: [0.0; 3],
                            rotation: [-2.2, 0.0, 0.2],
                            scale: 1.0,
                            ease: Ease::Smooth,
                        },
                    ],
                },
            ],
        }),
        _ => None,
    }
}

/// Update HUD CPS/speed trackers, F7 toggle, Discord Rich Presence, and Emote playback clock.
#[allow(clippy::too_many_arguments)]
pub fn horizon_hud_tick_system(
    time: Res<Time>,
    keys: Res<ButtonInput<KeyCode>>,
    mouse: Res<ButtonInput<MouseButton>>,
    mut hud: ResMut<ExosuitHudState>,
    mut discord: ResMut<DiscordPresenceState>,
    mut emotes: ResMut<ExosuitEmoteState>,
    state: Option<Res<State<crate::schedule::GameState>>>,
    ui_state: Option<Res<crate::ui::UiState>>,
    net: Option<Res<crate::network::NetworkState>>,
    server_props: Option<Res<crate::horizon_ops::StarforgeServerProps>>,
    world: Option<Res<crate::world::World>>,
    players: Query<&crate::player::Player>,
) {
    let now = time.elapsed_secs_f64();
    let dt = time.delta_secs();

    let ui_locked = ui_state.as_deref().is_some_and(|u| u.locked());
    if !ui_locked && keys.just_pressed(KeyCode::F7) {
        hud.visible = !hud.visible;
        hud.save_layout();
    }
    if mouse.just_pressed(MouseButton::Left) {
        hud.clicks_lmb.press(now);
    }
    if mouse.just_pressed(MouseButton::Right) {
        hud.clicks_rmb.press(now);
    }
    if let Ok(p) = players.single() {
        hud.speed_tenths = hud
            .speed
            .sample(f64::from(p.pos.x), f64::from(p.pos.z), now);
    }

    // Advance active emote at 20 Hz ticks
    if let Some((looping, length)) = emotes.active_emote.as_ref().map(|e| (e.looping, e.length)) {
        emotes.elapsed_ticks += dt * 20.0;
        if looping {
            if length > 0.0 {
                emotes.elapsed_ticks %= length;
            }
        } else if emotes.elapsed_ticks >= length {
            emotes.active_name = None;
            emotes.active_emote = None;
            emotes.elapsed_ticks = 0.0;
        }
    }

    // Update Discord Rich Presence non-blockingly when state changes
    if discord.enabled {
        let in_game = state
            .as_deref()
            .is_some_and(|s| *s.get() == crate::schedule::GameState::Playing);
        let max_p = server_props
            .as_deref()
            .map(|p| p.max_players())
            .unwrap_or(16);
        let (state_key, status) = if !in_game {
            ((false, 0, 0, 0, 0, 0), DiscordStatus::Menus)
        } else {
            let (play_tag, cur_p, cap_p, play) = match net.as_deref() {
                Some(n) if n.connected && n.role == crate::network::ConnectionRole::Host => {
                    let cur = n.players.len().max(1);
                    (
                        2,
                        cur,
                        max_p,
                        Play::Hosting {
                            players: cur,
                            max: max_p,
                        },
                    )
                }
                Some(n) if n.connected => (1, 0, 0, Play::Multiplayer),
                _ => (0, 0, 0, Play::Singleplayer),
            };
            let (dim_tag, dim) = match world.as_deref().map(|w| w.biome().key) {
                Some("volcanic" | "ash") => (1, Dimension::Nether),
                Some("alien" | "void" | "crystal") => (2, Dimension::End),
                _ => (0, Dimension::Overworld),
            };
            let (mode_tag, mode) = match players.single() {
                Ok(p) if p.creative() => (1, GameMode::Creative),
                _ => (0, GameMode::Survival),
            };
            (
                (true, play_tag, cur_p, cap_p, dim_tag, mode_tag),
                DiscordStatus::World {
                    play,
                    dimension: dim,
                    mode,
                },
            )
        };
        if state_key != discord.last_state_key {
            discord.last_state_key = state_key;
            discord.last_summary = if !in_game {
                "Menus".to_string()
            } else {
                format!("{status:?}")
            };
            horizon_discord::set(status);
        }
    }
}

/// Render the F7 Exosuit Tactical Modular HUD using `horizon-pvp-hud` layout & keystrokes geometry.
#[allow(clippy::too_many_arguments)]
pub fn exosuit_hud_render_system(
    mut contexts: EguiContexts,
    time: Res<Time>,
    mut hud: ResMut<ExosuitHudState>,
    perf: Res<HorizonPerfState>,
    input: Res<HorizonInputState>,
    attrs: Res<ExosuitAttributes>,
    optifine: Res<OptifineVisualPack>,
    emotes: Res<ExosuitEmoteState>,
    world: Option<Res<crate::world::World>>,
    players: Query<&crate::player::Player>,
) {
    if !hud.visible {
        return;
    }
    let Ok(ctx) = contexts.ctx_mut() else {
        return;
    };
    let screen = ctx.content_rect();
    let screen_sz = (screen.width(), screen.height());
    let now = time.elapsed_secs_f64();

    let theme = horizon_theme::DARK;
    let rgb = |c: u32, a: u8| {
        egui::Color32::from_rgba_unmultiplied(
            ((c >> 16) & 0xFF) as u8,
            ((c >> 8) & 0xFF) as u8,
            (c & 0xFF) as u8,
            a,
        )
    };
    let bg = rgb(theme.surface, 205);
    let border = rgb(theme.rule, 220);
    let accent = rgb(theme.accent, 235);
    let ink = rgb(theme.ink, 255);
    let muted = rgb(theme.ink_soft, 230);

    let frame = egui::Frame::NONE
        .fill(bg)
        .stroke(egui::Stroke::new(1.0, border))
        .corner_radius(6.0)
        .inner_margin(egui::Margin::symmetric(8, 6));

    // 1. Coordinates + Compass + Biome Widget
    if let Ok(p) = players.single() {
        let place = hud.layout.get(WidgetId::Coords);
        let (x, y) = from_fractions(place.at.unwrap_or((0.015, 0.02)), (220.0, 56.0), screen_sz);
        let dir = facing(p.yaw.to_degrees());
        let biome = world.as_deref().map(|w| w.biome().key).unwrap_or("orbit");
        egui::Area::new(egui::Id::new("horizon_hud_coords"))
            .fixed_pos(egui::pos2(x, y))
            .interactable(false)
            .show(ctx, |ui| {
                frame.show(ui, |ui| {
                    ui.colored_label(
                        ink,
                        format!("XYZ {:.1} / {:.1} / {:.1}", p.pos.x, p.pos.y, p.pos.z),
                    );
                    ui.colored_label(
                        muted,
                        format!(
                            "DIR {} | BIOME {} | SPD {} m/s",
                            dir.to_ascii_uppercase(),
                            biome,
                            tenths(hud.speed_tenths)
                        ),
                    );
                });
            });
    }

    // 2. FPS + DynRes + CPS Widget
    {
        let place = hud.layout.get(WidgetId::Fps);
        let (x, y) = from_fractions(place.at.unwrap_or((0.015, 0.11)), (220.0, 48.0), screen_sz);
        let fps = (1000.0 / perf.last_frame_ms.max(0.1)).round() as u32;
        let lmb = hud.clicks_lmb.per_second(now);
        let rmb = hud.clicks_rmb.per_second(now);
        egui::Area::new(egui::Id::new("horizon_hud_fps"))
            .fixed_pos(egui::pos2(x, y))
            .interactable(false)
            .show(ctx, |ui| {
                frame.show(ui, |ui| {
                    ui.colored_label(
                        ink,
                        format!(
                            "{fps} FPS ({:.1}ms) | Target {}%{}",
                            perf.last_frame_ms,
                            perf.current_scale_percent(),
                            if input.gamepad_connected {
                                " | PAD"
                            } else {
                                ""
                            }
                        ),
                    );
                    let emote_str = emotes
                        .active_name
                        .as_deref()
                        .map(|e| format!(" | EMOTE {e}"))
                        .unwrap_or_default();
                    ui.colored_label(muted, format!("CPS {lmb} | {rmb}{emote_str}"));
                });
            });
    }

    // 3. Active Exosuit Status Effects & Attributes Widget (OptiFine tinted)
    if !attrs.effects.is_empty() {
        let place = hud.layout.get(WidgetId::Effects);
        let (x, y) = from_fractions(place.at.unwrap_or((0.015, 0.21)), (220.0, 80.0), screen_sz);
        egui::Area::new(egui::Id::new("horizon_hud_effects"))
            .fixed_pos(egui::pos2(x, y))
            .interactable(false)
            .show(ctx, |ui| {
                frame.show(ui, |ui| {
                    ui.colored_label(accent, "EXOSUIT EFFECTS");
                    for eff in attrs.effects.values() {
                        let tint_rgb = optifine
                            .colors
                            .potions
                            .get(&eff.id)
                            .copied()
                            .unwrap_or(eff.color_rgb);
                        let secs = eff.details.duration.max(0) as f32 / 20.0;
                        ui.colored_label(
                            rgb(tint_rgb, 255),
                            format!(
                                "● {} Lv.{} ({secs:.1}s)",
                                eff.label,
                                eff.details.amplifier + 1
                            ),
                        );
                    }
                });
            });
    }

    // 4. Live Keystrokes Widget using `horizon_pvp_hud::pvp_hud::{key_rect, keys_size}`
    {
        let (kw, kh) = keys_size();
        let scale = 1.35f32;
        let box_w = kw * scale;
        let box_h = kh * scale;
        let place = hud.layout.get(WidgetId::Keys);
        let (x, y) = from_fractions(
            place.at.unwrap_or((0.88, 0.76)),
            (box_w + 12.0, box_h + 12.0),
            screen_sz,
        );
        egui::Area::new(egui::Id::new("horizon_hud_keys"))
            .fixed_pos(egui::pos2(x, y))
            .interactable(false)
            .show(ctx, |ui| {
                let (rect, _) =
                    ui.allocate_exact_size(egui::vec2(box_w, box_h), egui::Sense::hover());
                let painter = ui.painter();
                for k in HudKey::ALL {
                    let (kx, ky, w, h) = key_rect(k);
                    let r = egui::Rect::from_min_size(
                        rect.min + egui::vec2(kx * scale, ky * scale),
                        egui::vec2(w * scale, h * scale),
                    );
                    let (pressed, label) = match k {
                        HudKey::Forward => (input.held.is_held(PlayerAction::MoveForward), "W"),
                        HudKey::Left => (input.held.is_held(PlayerAction::MoveLeft), "A"),
                        HudKey::Back => (input.held.is_held(PlayerAction::MoveBack), "S"),
                        HudKey::Right => (input.held.is_held(PlayerAction::MoveRight), "D"),
                        HudKey::Attack => (input.held.is_held(PlayerAction::PrimaryMine), "LMB"),
                        HudKey::Use => (input.held.is_held(PlayerAction::SecondaryPlace), "RMB"),
                        HudKey::Jump => (input.held.is_held(PlayerAction::Jump), "SPACE"),
                    };
                    painter.rect_filled(r, 4.0, if pressed { accent } else { bg });
                    painter.rect_stroke(
                        r,
                        4.0,
                        egui::Stroke::new(1.0, border),
                        egui::StrokeKind::Inside,
                    );
                    painter.text(
                        r.center(),
                        egui::Align2::CENTER_CENTER,
                        label,
                        egui::FontId::proportional(11.0),
                        ink,
                    );
                }
            });
    }
}

/// Marker component tagging the local player's avatar rig for `horizon-cosmetics` emotes.
/// Prevents `/emote` from overwriting world NPC rigs.
#[derive(Component)]
pub struct LocalEmoteTarget;

/// Maintain the local third-person avatar rig (`LocalEmoteTarget`) and apply active
/// `horizon-cosmetics` emote poses onto its joints.
#[allow(clippy::too_many_arguments)]
pub fn exosuit_emote_pose_system(
    mut commands: Commands,
    emotes: Res<ExosuitEmoteState>,
    cam_mode: Option<Res<crate::player::PlayerCameraMode>>,
    flight_mode: Option<Res<crate::space::FlightMode>>,
    npc_art: Option<Res<crate::char::NpcArt>>,
    mut npc_meshes: ResMut<Assets<Mesh>>,
    players: Query<&crate::player::Player>,
    mut rigs: Query<(Entity, &crate::char::NpcRig, &mut Visibility), With<LocalEmoteTarget>>,
    mut transforms: Query<&mut Transform>,
) {
    let Ok(player) = players.single() else {
        return;
    };
    let show_avatar = !player.dead
        && cam_mode.as_deref().is_some_and(|m| m.third_person)
        && flight_mode.as_deref().is_none_or(|m| m.ground_scene());

    if rigs.is_empty() && show_avatar {
        if let Some(art) = npc_art.as_deref() {
            let parts = crate::char::spawn_humanoid(
                &mut commands,
                art,
                &mut npc_meshes,
                &player.appearance,
                player.pos.as_vec3(),
                player.yaw + std::f32::consts::PI,
                crate::char::NpcRole::Traveler,
            );
            commands.entity(parts.root).insert(LocalEmoteTarget);
        }
        return;
    }

    let poses = emotes.sample_poses();
    // Map BODY indices [Head(0), Body(1), RightArm(2), LeftArm(3), RightLeg(4), LeftLeg(5)]
    let _ = BODY;
    for (root_entity, rig, mut vis) in &mut rigs {
        *vis = if show_avatar {
            Visibility::Visible
        } else {
            Visibility::Hidden
        };
        if let Ok(mut root_tf) = transforms.get_mut(root_entity) {
            root_tf.translation = player.pos.as_vec3();
            root_tf.rotation = Quat::from_rotation_y(player.yaw + std::f32::consts::PI);
        }
        if let Some(poses) = poses {
            if let Ok(mut tf) = transforms.get_mut(rig.arm_r_entity()) {
                let p = poses[2];
                tf.rotation = Quat::from_euler(EulerRot::ZYX, p[5], p[4], p[3]);
            }
            if let Ok(mut tf) = transforms.get_mut(rig.arm_l_entity()) {
                let p = poses[3];
                tf.rotation = Quat::from_euler(EulerRot::ZYX, p[5], p[4], p[3]);
            }
            if let Ok(mut tf) = transforms.get_mut(rig.head_entity()) {
                let p = poses[0];
                tf.rotation = Quat::from_euler(EulerRot::ZYX, p[5], p[4], p[3]);
            }
        }
    }
}
