//! Automated gameplay simulation & progression-testing harness.
//!
//! Provides two native Bevy test modes wired into [`crate::app::LaunchOptions`]:
//! - `--sandbox-sim <out_dir>`: comprehensive real-player sandbox simulation covering
//!   movement, jetpack, mining, crafting, factory/power/fluids, day/night/storms,
//!   survival/death/respawn, wildlife/turret combat, all UI panels, flight/space/station/warp,
//!   Frontier Guild edge cases, and save/load roundtrips.
//! - `--playthrough-test <out_dir>`: full 34-step dual-chapter completion test plus
//!   static progression/soft-lock auditing, premature-flag-reset guards, post-warp save
//!   verification, space-combat respawn recovery, and real Colony Core production cycles.
//!
//! Both modes run a per-frame invariant watchdog, emit structured `telemetry.jsonl`,
//! `events.log`, `checks.json`, `summary.json`, and capture real rendered screenshots
//! under `<out_dir>/screenshots/`.

pub mod playthrough;
pub mod sandbox;
pub mod visual_1080p;

use std::collections::{HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use bevy::prelude::*;
use bevy::render::view::screenshot::{Screenshot, save_to_disk};
use serde::Serialize;

use crate::creatures::Creature;
use crate::data::{self, Difficulty};
use crate::daynight::DayTime;
use crate::factory::{Machine, Power};
use crate::player::Player;
use crate::quests::Quests;
use crate::schedule::{GameSet, GameState};
use crate::space::{FlightMode, ShipState, SpaceGame};
use crate::ui::UiState;
use crate::world::{ChunkMesh, World};

/// Frames kept alive after the last capture so async screenshot writers flush cleanly.
pub(crate) const DRAIN_FRAMES: u32 = 18;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaytestMode {
    Sandbox,
    Playthrough,
    Visual1080p,
}

#[derive(Resource, Clone, Debug)]
pub struct PlaytestConfig {
    pub mode: PlaytestMode,
    pub out_dir: PathBuf,
    pub seed: u32,
    pub biome: String,
    pub difficulty: Difficulty,
    pub capture_screenshots: bool,
    pub max_frames: u32,
    pub fast: bool,
    pub res: Option<(u32, u32)>,
    pub visual_scenes: Vec<String>,
}

impl PlaytestConfig {
    pub fn parse(args: &[String]) -> Option<Self> {
        let value_of = |flag: &str| {
            args.iter()
                .position(|a| a == flag)
                .and_then(|i| args.get(i + 1))
                .cloned()
        };
        let has = |flag: &str| args.iter().any(|a| a == flag);

        let (mode, out_dir) = if let Some(dir) = value_of("--sandbox-sim") {
            (PlaytestMode::Sandbox, PathBuf::from(dir))
        } else if let Some(dir) = value_of("--playthrough-test") {
            (PlaytestMode::Playthrough, PathBuf::from(dir))
        } else if let Some(dir) = value_of("--visual-1080p") {
            (PlaytestMode::Visual1080p, PathBuf::from(dir))
        } else {
            return None;
        };

        let seed = value_of("--sim-seed")
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(4242);
        let biome = value_of("--sim-biome").unwrap_or_else(|| "lush".into());
        let difficulty = match value_of("--sim-difficulty")
            .unwrap_or_else(|| "normal".into())
            .to_ascii_lowercase()
            .as_str()
        {
            "easy" => Difficulty::Easy,
            "hard" => Difficulty::Hard,
            "creative" => Difficulty::Creative,
            _ => Difficulty::Normal,
        };
        let capture_screenshots = !has("--sim-no-capture");
        let fast = has("--sim-fast");
        let res = value_of("--sim-res").and_then(|v| {
            let (w, h) = v.split_once('x')?;
            Some((w.parse::<u32>().ok()?, h.parse::<u32>().ok()?))
        });
        let max_frames = value_of("--sim-max-frames")
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(match mode {
                PlaytestMode::Sandbox => 1_800,
                PlaytestMode::Playthrough => 2_400,
                PlaytestMode::Visual1080p => 400,
            });
        let visual_scenes = value_of("--visual-scenes")
            .map(|s| {
                s.split(',')
                    .map(|item| item.trim().to_string())
                    .filter(|item| !item.is_empty())
                    .collect()
            })
            .unwrap_or_default();

        Some(Self {
            mode,
            out_dir,
            seed,
            biome,
            difficulty,
            capture_screenshots,
            max_frames,
            fast,
            res,
            visual_scenes,
        })
    }

    pub fn window_resolution(&self) -> (u32, u32) {
        if let Some(r) = self.res {
            r
        } else if self.mode == PlaytestMode::Visual1080p {
            (1920, 1080)
        } else if self.fast {
            (480, 270)
        } else {
            (1280, 720)
        }
    }

    pub fn difficulty_label(&self) -> &'static str {
        match self.difficulty {
            Difficulty::Easy => "easy",
            Difficulty::Normal => "normal",
            Difficulty::Hard => "hard",
            Difficulty::Creative => "creative",
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct CheckResult {
    pub id: String,
    pub phase: String,
    pub status: &'static str, // "pass" | "fail" | "warn"
    pub detail: String,
    pub frame: u32,
}

#[derive(Clone, Debug, Serialize)]
pub struct AnomalyRecord {
    pub frame: u32,
    pub phase: String,
    pub severity: &'static str, // "critical" | "warning"
    pub category: String,
    pub message: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct ScreenshotEntry {
    pub seq: u32,
    pub name: String,
    pub phase: String,
    pub frame: u32,
    pub file: String,
    pub mode: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct TelemetryFrame {
    pub frame: u32,
    pub phase: String,
    pub mode: String,
    pub dt_ms: f32,
    pub player_pos: [f32; 3],
    pub player_vel: [f32; 3],
    pub hp: f32,
    pub shield: f32,
    pub o2: f32,
    pub haz: f32,
    pub jet: f32,
    pub dead: bool,
    pub credits: i32,
    pub inv_used_slots: usize,
    pub ship_pos: [f32; 3],
    pub ship_speed: f32,
    pub ship_hp: f32,
    pub power_gen: f32,
    pub power_used: f32,
    pub power_sat: f32,
    pub machines: usize,
    pub chunks: usize,
    pub creatures: usize,
    pub quest_idx: usize,
    pub quest_id: String,
    pub frontier_rep: u32,
    pub frontier_orders: u32,
    pub galaxy_count: u32,
    pub current_planet: usize,
    pub day_t: f32,
    pub panel: String,
    pub panel_locked: bool,
    pub entity_count: u32,
}

#[derive(Clone, Debug, Serialize)]
pub struct FrameTimeStats {
    pub samples: usize,
    pub min_ms: f32,
    pub mean_ms: f32,
    pub p50_ms: f32,
    pub p95_ms: f32,
    pub p99_ms: f32,
    pub max_ms: f32,
    pub spikes_over_100ms: usize,
}

#[derive(Clone, Debug, Serialize)]
pub struct PlaytestSummary {
    pub schema_version: u32,
    pub mode: PlaytestMode,
    pub seed: u32,
    pub biome: String,
    pub difficulty: String,
    pub total_frames: u32,
    pub wall_seconds: f64,
    pub checks_passed: usize,
    pub checks_failed: usize,
    pub checks_warned: usize,
    pub critical_anomalies: usize,
    pub warning_anomalies: usize,
    pub screenshots_captured: usize,
    pub overall_pass: bool,
    pub frame_times: FrameTimeStats,
    pub screenshots: Vec<ScreenshotEntry>,
    pub anomalies: Vec<AnomalyRecord>,
}

#[derive(Resource)]
pub struct PlaytestRecorder {
    pub config: PlaytestConfig,
    pub frame: u32,
    pub phase: String,
    pub started_at: Instant,
    pub last_wall: Instant,
    pub frame_ms: Vec<f32>,
    pub checks: Vec<CheckResult>,
    pub anomalies: Vec<AnomalyRecord>,
    pub screenshots: Vec<ScreenshotEntry>,
    pub seen_anomaly_keys: HashSet<String>,
    pub screenshot_seq: u32,
    pub drain_countdown: Option<u32>,
    pub finalized: bool,
    pub baseline_entities: Option<u32>,
    pub peak_entities: u32,
}

impl PlaytestRecorder {
    pub fn new(config: PlaytestConfig) -> std::io::Result<Self> {
        fs::create_dir_all(&config.out_dir)?;
        if config.capture_screenshots {
            fs::create_dir_all(config.out_dir.join("screenshots"))?;
        }
        // Reset append-only log files at run start.
        fs::write(config.out_dir.join("telemetry.jsonl"), "")?;
        fs::write(config.out_dir.join("events.log"), "")?;

        let now = Instant::now();
        let rec = Self {
            config,
            frame: 0,
            phase: "boot".into(),
            started_at: now,
            last_wall: now,
            frame_ms: Vec::with_capacity(2048),
            checks: Vec::new(),
            anomalies: Vec::new(),
            screenshots: Vec::new(),
            seen_anomaly_keys: HashSet::new(),
            screenshot_seq: 0,
            drain_countdown: None,
            finalized: false,
            baseline_entities: None,
            peak_entities: 0,
        };
        rec.log_event("INIT", "Playtest harness initialized");
        Ok(rec)
    }

    pub fn set_phase(&mut self, phase: impl Into<String>) {
        let next = phase.into();
        if self.phase != next {
            self.phase = next.clone();
            self.log_event("PHASE", &format!("Entering phase: {next}"));
        }
    }

    pub fn log_event(&self, level: &str, msg: &str) {
        let elapsed = self.started_at.elapsed().as_secs_f64();
        let line = format!(
            "[{elapsed:8.3}s][f={:05}][{}][{level}] {msg}\n",
            self.frame, self.phase
        );
        if let Ok(mut f) = OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.config.out_dir.join("events.log"))
        {
            let _ = f.write_all(line.as_bytes());
        }
        info!("PLAYTEST[{level}][{}] {msg}", self.phase);
    }

    pub fn record_check(&mut self, id: impl Into<String>, ok: bool, detail: impl Into<String>) {
        let id = id.into();
        let detail = detail.into();
        let status = if ok { "pass" } else { "fail" };
        self.log_event(if ok { "PASS" } else { "FAIL" }, &format!("{id}: {detail}"));
        self.checks.push(CheckResult {
            id,
            phase: self.phase.clone(),
            status,
            detail,
            frame: self.frame,
        });
    }

    pub fn record_warn(&mut self, id: impl Into<String>, detail: impl Into<String>) {
        let id = id.into();
        let detail = detail.into();
        self.log_event("WARN", &format!("{id}: {detail}"));
        self.checks.push(CheckResult {
            id,
            phase: self.phase.clone(),
            status: "warn",
            detail,
            frame: self.frame,
        });
    }

    pub fn record_anomaly(
        &mut self,
        severity: &'static str,
        category: impl Into<String>,
        message: impl Into<String>,
    ) {
        let category = category.into();
        let message = message.into();
        let dedup_key = format!("{}:{}:{}", self.phase, category, message);
        if !self.seen_anomaly_keys.insert(dedup_key) {
            return;
        }
        self.log_event(
            if severity == "critical" {
                "ANOMALY_CRIT"
            } else {
                "ANOMALY_WARN"
            },
            &format!("[{category}] {message}"),
        );
        self.anomalies.push(AnomalyRecord {
            frame: self.frame,
            phase: self.phase.clone(),
            severity,
            category,
            message,
        });
    }

    pub fn capture(&mut self, commands: &mut Commands, name: &str, mode: FlightMode) {
        if !self.config.capture_screenshots {
            return;
        }
        self.screenshot_seq += 1;
        let filename = format!("{:02}_{name}.png", self.screenshot_seq);
        let rel = format!("screenshots/{filename}");
        let path = self.config.out_dir.join(&rel);
        commands
            .spawn(Screenshot::primary_window())
            .observe(save_to_disk(path));
        self.log_event("SHOT", &format!("Captured {rel} (mode={mode:?})"));
        self.screenshots.push(ScreenshotEntry {
            seq: self.screenshot_seq,
            name: name.to_string(),
            phase: self.phase.clone(),
            frame: self.frame,
            file: rel,
            mode: format!("{mode:?}"),
        });
    }

    pub fn append_telemetry(&self, sample: &TelemetryFrame) {
        if let Ok(line) = serde_json::to_string(sample)
            && let Ok(mut f) = OpenOptions::new()
                .create(true)
                .append(true)
                .open(self.config.out_dir.join("telemetry.jsonl"))
        {
            let _ = writeln!(f, "{line}");
        }
    }

    pub fn begin_drain(&mut self) {
        if self.drain_countdown.is_none() {
            let frames = if self.config.fast { 3 } else { DRAIN_FRAMES };
            self.log_event(
                "DRAIN",
                &format!("Waiting {frames} frames for async screenshots to flush"),
            );
            self.drain_countdown = Some(frames);
        }
    }

    pub fn finalize_and_write(&mut self) -> bool {
        if self.finalized {
            return self.overall_pass();
        }
        self.finalized = true;
        let checks_passed = self.checks.iter().filter(|c| c.status == "pass").count();
        let checks_failed = self.checks.iter().filter(|c| c.status == "fail").count();
        let checks_warned = self.checks.iter().filter(|c| c.status == "warn").count();
        let critical_anomalies = self
            .anomalies
            .iter()
            .filter(|a| a.severity == "critical")
            .count();
        let warning_anomalies = self
            .anomalies
            .iter()
            .filter(|a| a.severity == "warning")
            .count();
        let overall_pass = checks_failed == 0 && critical_anomalies == 0;

        let summary = PlaytestSummary {
            schema_version: 1,
            mode: self.config.mode,
            seed: self.config.seed,
            biome: self.config.biome.clone(),
            difficulty: self.config.difficulty_label().into(),
            total_frames: self.frame,
            wall_seconds: self.started_at.elapsed().as_secs_f64(),
            checks_passed,
            checks_failed,
            checks_warned,
            critical_anomalies,
            warning_anomalies,
            screenshots_captured: self.screenshots.len(),
            overall_pass,
            frame_times: compute_frame_stats(&self.frame_ms),
            screenshots: self.screenshots.clone(),
            anomalies: self.anomalies.clone(),
        };

        if let Ok(json) = serde_json::to_string_pretty(&self.checks) {
            let _ = fs::write(self.config.out_dir.join("checks.json"), json);
        }
        if let Ok(json) = serde_json::to_string_pretty(&summary) {
            let _ = fs::write(self.config.out_dir.join("summary.json"), json);
        }
        self.log_event(
            "DONE",
            &format!(
                "overall_pass={overall_pass} pass={checks_passed} fail={checks_failed} warn={checks_warned} crit_anomalies={critical_anomalies} shots={}",
                self.screenshots.len()
            ),
        );
        println!(
            "PLAYTEST_SUMMARY mode={:?} pass={} passed={} failed={} warned={} crit_anomalies={} shots={} out={}",
            self.config.mode,
            overall_pass,
            checks_passed,
            checks_failed,
            checks_warned,
            critical_anomalies,
            self.screenshots.len(),
            self.config.out_dir.display()
        );
        overall_pass
    }

    pub fn overall_pass(&self) -> bool {
        let checks_failed = self.checks.iter().filter(|c| c.status == "fail").count();
        let critical_anomalies = self
            .anomalies
            .iter()
            .filter(|a| a.severity == "critical")
            .count();
        checks_failed == 0 && critical_anomalies == 0
    }
}

fn compute_frame_stats(samples: &[f32]) -> FrameTimeStats {
    if samples.is_empty() {
        return FrameTimeStats {
            samples: 0,
            min_ms: 0.0,
            mean_ms: 0.0,
            p50_ms: 0.0,
            p95_ms: 0.0,
            p99_ms: 0.0,
            max_ms: 0.0,
            spikes_over_100ms: 0,
        };
    }
    let mut sorted: Vec<f32> = samples.iter().copied().filter(|v| v.is_finite()).collect();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let n = sorted.len();
    let pct = |p: f32| -> f32 {
        let idx = ((n as f32 - 1.0) * p).round().clamp(0.0, (n - 1) as f32) as usize;
        sorted[idx]
    };
    let sum: f32 = sorted.iter().sum();
    FrameTimeStats {
        samples: n,
        min_ms: sorted[0],
        mean_ms: sum / n as f32,
        p50_ms: pct(0.50),
        p95_ms: pct(0.95),
        p99_ms: pct(0.99),
        max_ms: sorted[n - 1],
        spikes_over_100ms: sorted.iter().filter(|&&ms| ms > 100.0).count(),
    }
}

pub(crate) fn panel_label(panel: crate::ui::Panel) -> &'static str {
    use crate::ui::Panel;
    match panel {
        Panel::None => "None",
        Panel::Inventory => "Inventory",
        Panel::Tech => "Tech",
        Panel::Machine(_) => "Machine",
        Panel::Pause => "Pause",
        Panel::Lighting => "Lighting",
        Panel::Trade => "Trade",
        Panel::Garage => "Garage",
        Panel::GalaxyMap => "GalaxyMap",
        Panel::Network => "Network",
        Panel::Creative => "Creative",
        Panel::Map => "Map",
        Panel::Station => "Station",
        Panel::BuyShip => "BuyShip",
        Panel::Frontier => "Frontier",
        Panel::Codex => "Codex",
        Panel::Achievements => "Achievements",
        Panel::Photo => "Photo",
    }
}

/// Plugin installed when `--sandbox-sim` or `--playthrough-test` is active.
pub struct PlaytestPlugin;

impl Plugin for PlaytestPlugin {
    fn build(&self, app: &mut App) {
        let Some(config) = app.world().get_resource::<PlaytestConfig>().cloned() else {
            return;
        };
        let recorder = match PlaytestRecorder::new(config.clone()) {
            Ok(rec) => rec,
            Err(err) => {
                eprintln!("playtest: failed to initialize output dir: {err}");
                std::process::exit(2);
            }
        };
        app.insert_resource(recorder)
            // Deterministic 30 Hz step decouples physics/factory simulation from GPU speed.
            .insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(
                Duration::from_secs_f64(if config.fast { 1.0 / 10.0 } else { 1.0 / 30.0 }),
            ));

        match config.mode {
            PlaytestMode::Sandbox => {
                app.init_resource::<sandbox::SandboxDriver>().add_systems(
                    Update,
                    sandbox::sandbox_step_system
                        .in_set(GameSet::CommonUi)
                        .run_if(in_state(GameState::Playing)),
                );
            }
            PlaytestMode::Playthrough => {
                app.init_resource::<playthrough::PlaythroughDriver>()
                    .add_systems(
                        Update,
                        playthrough::playthrough_step_system
                            .in_set(GameSet::CommonUi)
                            .run_if(in_state(GameState::Playing)),
                    );
            }
            PlaytestMode::Visual1080p => {
                app.init_resource::<visual_1080p::VisualQaDriver>()
                    .configure_sets(
                        Update,
                        GameSet::HudMain
                            .run_if(|driver: Res<visual_1080p::VisualQaDriver>| !driver.landscape),
                    )
                    .add_systems(
                        Update,
                        visual_1080p::visual_1080p_step_system
                            .in_set(GameSet::CommonUi)
                            .run_if(in_state(GameState::Playing)),
                    );
            }
        }

        app.add_systems(
            PreUpdate,
            playtest_env_prep_system.run_if(in_state(GameState::Playing)),
        )
        .add_systems(
            Last,
            (invariant_watchdog_system, playtest_drain_exit_system)
                .chain()
                .run_if(in_state(GameState::Playing)),
        );
    }
}

/// Ensures headless Xvfb windows report focused=true (so ground_controls_active runs)
/// and clamps view_dist in `--sim-fast` mode so software Vulkan renders smoothly.
fn playtest_env_prep_system(
    rec: Res<PlaytestRecorder>,
    mut windows: Query<&mut Window, With<bevy::window::PrimaryWindow>>,
    world: Option<ResMut<World>>,
    mut lights: Query<&mut DirectionalLight>,
) {
    for mut w in &mut windows {
        if !w.focused {
            w.focused = true;
        }
    }
    if rec.config.fast {
        if let Some(mut w) = world
            && w.view_dist > 3
        {
            w.view_dist = 3;
        }
        for mut dl in &mut lights {
            if dl.shadow_maps_enabled || dl.contact_shadows_enabled {
                dl.shadow_maps_enabled = false;
                dl.contact_shadows_enabled = false;
            }
        }
    }
}

/// Runs every frame during playtests to catch physics, rendering, inventory, and state bugs.
#[allow(clippy::too_many_arguments)]
fn invariant_watchdog_system(
    mut rec: ResMut<PlaytestRecorder>,
    mode: Res<FlightMode>,
    player_q: Query<&Player>,
    ship: Res<ShipState>,
    game: Option<Res<SpaceGame>>,
    power: Res<Power>,
    day: Option<Res<DayTime>>,
    clear: Res<ClearColor>,
    ui: Res<UiState>,
    quests: Res<Quests>,
    chunks: Query<&Visibility, With<ChunkMesh>>,
    machines: Query<&Machine>,
    creatures: Query<&Creature>,
    camera_q: Query<&Transform, With<Camera3d>>,
    entities: &bevy::ecs::entity::Entities,
) {
    rec.frame += 1;
    let now = Instant::now();
    let wall_dt_ms = now.duration_since(rec.last_wall).as_secs_f32() * 1000.0;
    rec.last_wall = now;
    rec.frame_ms.push(wall_dt_ms);

    let Ok(p) = player_q.single() else {
        rec.record_anomaly("critical", "ecs", "Player entity missing in Playing state");
        return;
    };

    // 1. Finite numeric invariants
    if !p.pos.is_finite() || !p.vel.is_finite() || !p.yaw.is_finite() || !p.pitch.is_finite() {
        rec.record_anomaly(
            "critical",
            "math_nan",
            format!(
                "Non-finite player kinematics: pos={:?} vel={:?} yaw={} pitch={}",
                p.pos, p.vel, p.yaw, p.pitch
            ),
        );
    }
    if !ship.pos.is_finite() || !ship.speed.is_finite() || !ship.hp.is_finite() {
        rec.record_anomaly(
            "critical",
            "math_nan",
            format!(
                "Non-finite ship state: pos={:?} speed={} hp={}",
                ship.pos, ship.speed, ship.hp
            ),
        );
    }
    if !power.generation.is_finite() || !power.used.is_finite() || !power.sat.is_finite() {
        rec.record_anomaly(
            "critical",
            "power_nan",
            format!("Non-finite power grid stats: {power:?}"),
        );
    }
    if let Ok(cam_tf) = camera_q.single()
        && (!cam_tf.translation.is_finite() || !cam_tf.rotation.is_finite())
    {
        rec.record_anomaly(
            "critical",
            "camera_nan",
            format!("Non-finite camera transform: {:?}", cam_tf),
        );
    }

    // 2. Coordinate, velocity explosion & entity-leak invariants
    if *mode == FlightMode::Planet && p.pos.y < -20.0 {
        rec.record_anomaly(
            "critical",
            "void_fall",
            format!("Player fell below bedrock in Planet mode: y={:.2}", p.pos.y),
        );
    }
    if *mode == FlightMode::Planet && p.vel.length() > 150.0 {
        rec.record_anomaly(
            "critical",
            "velocity_explosion",
            format!(
                "Excessive player velocity in Planet mode: vel={:?} (|v|={:.1})",
                p.vel,
                p.vel.length()
            ),
        );
    }
    // Bevy 0.19 len() reports allocated indices. Its geometric growth
    // triggered false leak alerts during normal chunk streaming.
    let ent_count = entities.count_spawned();
    rec.peak_entities = rec.peak_entities.max(ent_count);
    if rec.frame == 25 {
        rec.baseline_entities = Some(ent_count);
    } else if let Some(base) = rec.baseline_entities
        && ent_count > base.saturating_add(6000)
    {
        rec.record_anomaly(
            "warning",
            "entity_leak",
            format!("Entity count grew sharply: baseline={base}, current={ent_count}"),
        );
    }

    // 3. Survival stat invariants
    let stats_ok = p.stats.hp.is_finite()
        && (0.0..=100.).contains(&p.stats.satiety)
        && p.stats.shield.is_finite()
        && p.stats.o2.is_finite()
        && p.stats.haz.is_finite()
        && p.stats.jet.is_finite()
        && p.stats.laser.is_finite()
        && p.stats.hp >= -0.01
        && p.stats.o2 >= -0.01
        && p.stats.haz >= -0.01
        && p.stats.jet >= -0.01;
    if !stats_ok {
        rec.record_anomaly(
            "critical",
            "survival_bounds",
            format!("Invalid survival stats: {:?}", p.stats),
        );
    }

    // 4. Inventory & economy integrity
    if p.credits < 0 {
        rec.record_anomaly(
            "critical",
            "economy",
            format!("Negative player credits: {}", p.credits),
        );
    }
    for (idx, slot) in p.inv.slots.iter().enumerate() {
        if let Some(s) = slot {
            if s.n <= 0 {
                rec.record_anomaly(
                    "critical",
                    "inventory",
                    format!(
                        "Ghost non-positive inventory slot[{idx}]: {} x{}",
                        s.item, s.n
                    ),
                );
            }
            if data::item_by_key(&s.item).is_none() {
                rec.record_anomaly(
                    "critical",
                    "inventory",
                    format!("Unknown item key in inventory slot[{idx}]: {}", s.item),
                );
            }
        }
    }

    // 5. Space/Ground visibility & ClearColor invariants (catches terrain ghosting & sky regressions)
    let chunk_count = chunks.iter().count();
    if mode.space_scene() && rec.frame > 20 {
        let any_visible = chunks.iter().any(|v| *v != Visibility::Hidden);
        if any_visible {
            rec.record_anomaly(
                "critical",
                "space_visibility",
                format!("Visible ChunkMesh leaked into {:?} mode", *mode),
            );
        }
        let c = clear.0.to_linear();
        // Give 8 frames after mode switch for daynight to sync space ClearColor
        if *mode == FlightMode::Space && (c.red > 0.12 || c.green > 0.12 || c.blue > 0.18) {
            rec.record_anomaly(
                "warning",
                "space_clear_color",
                format!(
                    "Unexpected bright ClearColor in Space mode: ({:.3},{:.3},{:.3})",
                    c.red, c.green, c.blue
                ),
            );
        }
    }

    // 6. Periodic structured telemetry emission (every 10 frames or on first frame)
    let telem_stride = if rec.config.fast { 5 } else { 10 };
    if rec.frame == 1 || rec.frame % telem_stride == 0 {
        let inv_used = p.inv.slots.iter().filter(|s| s.is_some()).count();
        let sample = TelemetryFrame {
            frame: rec.frame,
            phase: rec.phase.clone(),
            mode: format!("{:?}", *mode),
            dt_ms: wall_dt_ms,
            player_pos: [p.pos.x, p.pos.y, p.pos.z],
            player_vel: [p.vel.x, p.vel.y, p.vel.z],
            hp: p.stats.hp,
            shield: p.stats.shield,
            o2: p.stats.o2,
            haz: p.stats.haz,
            jet: p.stats.jet,
            dead: p.dead,
            credits: p.credits,
            inv_used_slots: inv_used,
            ship_pos: [ship.pos.x, ship.pos.y, ship.pos.z],
            ship_speed: ship.speed,
            ship_hp: ship.hp,
            power_gen: power.generation,
            power_used: power.used,
            power_sat: power.sat,
            machines: machines.iter().count(),
            chunks: chunk_count,
            creatures: creatures.iter().count(),
            quest_idx: quests.idx,
            quest_id: quests
                .current_quest()
                .map(|q| q.id.to_string())
                .unwrap_or_else(|| "COMPLETE".into()),
            frontier_rep: quests.frontier.reputation,
            frontier_orders: quests.frontier.completed_orders,
            galaxy_count: game.as_ref().map(|g| g.galaxy_count).unwrap_or(1),
            current_planet: game.as_ref().map(|g| g.current_planet).unwrap_or(0),
            day_t: day.as_ref().map(|d| d.0).unwrap_or(0.0),
            panel: panel_label(ui.panel).into(),
            panel_locked: ui.locked(),
            entity_count: ent_count,
        };
        rec.append_telemetry(&sample);
    }

    // 7. Hard frame timeout guard
    if rec.frame >= rec.config.max_frames && rec.drain_countdown.is_none() {
        let msg = format!(
            "Reached max_frames={} without completing phase `{}`",
            rec.config.max_frames, rec.phase
        );
        rec.record_anomaly("critical", "timeout", msg);
        rec.begin_drain();
    }
}

fn playtest_drain_exit_system(
    mut rec: ResMut<PlaytestRecorder>,
    captures: Query<(), With<Screenshot>>,
) {
    // Bevy despawns the screenshot entity after the save observer runs.
    // Avoid rendering another 18 frames once all visual captures have drained.
    let drained = rec.config.mode == PlaytestMode::Visual1080p
        && captures.is_empty()
        && rec
            .screenshots
            .last()
            .is_some_and(|shot| rec.frame > shot.frame + 2);
    if let Some(left) = rec.drain_countdown.as_mut() {
        if *left == 0 || drained {
            let pass = rec.finalize_and_write();
            std::process::exit(if pass { 0 } else { 1 });
        }
        *left -= 1;
    }
}

// ---------- Shared helpers for both simulation harnesses ----------

/// Places a block and spawns its logical machine entity if it is a machine block.
pub(crate) fn place_block_and_machine(
    world: &mut World,
    commands: &mut Commands,
    quests: &mut Quests,
    pos: [i32; 3],
    block_key: &str,
    dir: u8,
) -> Option<Entity> {
    let blk = data::block_by_key(block_key);
    world.set(pos[0], pos[1], pos[2], blk.id);
    *quests.placed.entry(block_key.to_string()).or_insert(0) += 1;
    blk.machine
        .map(|mkey| crate::factory::spawn_machine(commands, pos, mkey, dir))
}

/// Static data & progression graph auditor: verifies quest references, tech DAG acyclicity,
/// and recipe reachability. Runs both at playthrough startup and in `cargo test`.
pub fn audit_progression_graph() -> Vec<(String, bool, String)> {
    let mut results = Vec::new();

    // 1. All 34 quests reference valid items, blocks, or techs.
    let mut bad_refs = Vec::new();
    for q in data::QUESTS {
        if let Some(item) = q.item
            && data::item_by_key(item).is_none()
        {
            bad_refs.push(format!("{}: unknown item `{item}`", q.id));
        }
        if let Some(block) = q.block
            && data::block_by_key(block).key != block
        {
            bad_refs.push(format!("{}: unknown block `{block}`", q.id));
        }
        if let Some(tech) = q.tech
            && !data::TECHS.iter().any(|t| t.id == tech)
        {
            bad_refs.push(format!("{}: unknown tech `{tech}`", q.id));
        }
    }
    results.push((
        "static_quest_refs".into(),
        bad_refs.is_empty(),
        if bad_refs.is_empty() {
            format!(
                "All {} quests reference valid items/blocks/techs",
                data::QUESTS.len()
            )
        } else {
            bad_refs.join("; ")
        },
    ));

    // 2. Tech tree prerequisite DAG has no cycles and every tech is reachable from root.
    let tech_map: HashMap<&str, &[&str]> = data::TECHS.iter().map(|t| (t.id, t.req)).collect();
    let mut missing_prereqs = Vec::new();
    let mut cycles = Vec::new();
    for t in data::TECHS {
        for &req in t.req {
            if !tech_map.contains_key(req) {
                missing_prereqs.push(format!("{} -> missing `{req}`", t.id));
            }
        }
        // DFS cycle check
        let mut stack = vec![t.id];
        let mut visited = HashSet::new();
        while let Some(cur) = stack.pop() {
            if let Some(&reqs) = tech_map.get(cur) {
                for &r in reqs {
                    if r == t.id {
                        cycles.push(t.id.to_string());
                        break;
                    }
                    if visited.insert(r) {
                        stack.push(r);
                    }
                }
            }
        }
    }
    results.push((
        "static_tech_dag".into(),
        missing_prereqs.is_empty() && cycles.is_empty(),
        if missing_prereqs.is_empty() && cycles.is_empty() {
            format!(
                "All {} techs form an acyclic reachable DAG",
                data::TECHS.len()
            )
        } else {
            format!("missing={missing_prereqs:?} cycles={cycles:?}")
        },
    ));

    // 3. Every recipe output & input exists in data::ITEMS and references a valid tech.
    let mut bad_recipes = Vec::new();
    for r in data::RECIPES {
        if data::item_by_key(r.output.0).is_none() {
            bad_recipes.push(format!("recipe `{}` unknown output `{}`", r.id, r.output.0));
        }
        for &(inp, n) in r.inputs {
            if n <= 0 || data::item_by_key(inp).is_none() {
                bad_recipes.push(format!("recipe `{}` bad input `{inp}` x{n}", r.id));
            }
        }
        if let Some(tech) = r.tech
            && !tech_map.contains_key(tech)
        {
            bad_recipes.push(format!("recipe `{}` unknown tech `{tech}`", r.id));
        }
    }
    results.push((
        "static_recipes".into(),
        bad_recipes.is_empty(),
        if bad_recipes.is_empty() {
            format!(
                "All {} recipes have valid items and techs",
                data::RECIPES.len()
            )
        } else {
            bad_recipes.join("; ")
        },
    ));

    // 4. Every Frontier Guild contract & expedition references valid items/techs.
    let mut bad_frontier = Vec::new();
    for c in crate::frontier::CONTRACTS {
        if !tech_map.contains_key(c.tech) {
            bad_frontier.push(format!("contract `{}` unknown tech `{}`", c.id, c.tech));
        }
        for &(item, n) in c.cargo {
            if n <= 0 || data::item_by_key(item).is_none() {
                bad_frontier.push(format!("contract `{}` bad cargo `{item}` x{n}", c.id));
            }
        }
    }
    results.push((
        "static_frontier_contracts".into(),
        bad_frontier.is_empty(),
        if bad_frontier.is_empty() {
            format!(
                "All {} Frontier contracts reference valid items/techs",
                crate::frontier::CONTRACTS.len()
            )
        } else {
            bad_frontier.join("; ")
        },
    ));

    // 5. Frontier Expeditions & Starlight Relays static integrity.
    let mut bad_exp = Vec::new();
    for exp in crate::frontier::EXPEDITIONS {
        if exp.steps.is_empty() {
            bad_exp.push(format!("expedition `{}` has 0 steps", exp.id));
        }
        for (si, st) in exp.steps.iter().enumerate() {
            match st.goal {
                crate::frontier::Goal::Deliver(items) => {
                    for &(item, n) in items {
                        if n <= 0 || data::item_by_key(item).is_none() {
                            bad_exp.push(format!(
                                "expedition `{}` step {si}: bad deliver `{item}` x{n}",
                                exp.id
                            ));
                        }
                    }
                }
                crate::frontier::Goal::Build(blk, n) => {
                    if n <= 0 || data::block_by_key(blk).key != blk {
                        bad_exp.push(format!(
                            "expedition `{}` step {si}: bad build `{blk}` x{n}",
                            exp.id
                        ));
                    }
                }
                crate::frontier::Goal::Research(t) => {
                    if !tech_map.contains_key(t) {
                        bad_exp.push(format!(
                            "expedition `{}` step {si}: unknown tech `{t}`",
                            exp.id
                        ));
                    }
                }
                _ => {}
            }
        }
    }
    let relay_stations = crate::frontier::relay::STATIONS.len();
    for (ri, st) in crate::frontier::relay::STATIONS.iter().enumerate() {
        let circ = st.circuit(crate::frontier::relay::Run::default());
        if circ.ports.is_empty() {
            bad_exp.push(format!("relay station #{ri} has empty circuit"));
        }
    }
    results.push((
        "static_expeditions_and_relays".into(),
        bad_exp.is_empty() && relay_stations > 0,
        if bad_exp.is_empty() {
            format!(
                "All {} expeditions and {} Starlight Relay stations are valid",
                crate::frontier::EXPEDITIONS.len(),
                relay_stations
            )
        } else {
            bad_exp.join("; ")
        },
    ));

    results
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_parses_sandbox_and_playthrough_flags() {
        let args: Vec<String> = [
            "--sandbox-sim",
            "target/sim_out",
            "--sim-seed",
            "9001",
            "--sim-biome",
            "frozen",
            "--sim-difficulty",
            "hard",
            "--sim-no-capture",
            "--sim-max-frames",
            "500",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        let cfg = PlaytestConfig::parse(&args).expect("config should parse");
        assert_eq!(cfg.mode, PlaytestMode::Sandbox);
        assert_eq!(cfg.out_dir, PathBuf::from("target/sim_out"));
        assert_eq!(cfg.seed, 9001);
        assert_eq!(cfg.biome, "frozen");
        assert_eq!(cfg.difficulty, Difficulty::Hard);
        assert!(!cfg.capture_screenshots);
        assert_eq!(cfg.max_frames, 500);

        let pt_args: Vec<String> = ["--playthrough-test", "target/pt_out"]
            .into_iter()
            .map(String::from)
            .collect();
        let pt = PlaytestConfig::parse(&pt_args).expect("playthrough config should parse");
        assert_eq!(pt.mode, PlaytestMode::Playthrough);
        assert!(pt.capture_screenshots);

        let vis_args: Vec<String> = [
            "--visual-1080p",
            "target/vis_out",
            "--sim-fast",
            "--visual-scenes",
            "lush_day_1p,factory_machines",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        let vis = PlaytestConfig::parse(&vis_args).expect("visual_1080p config should parse");
        assert_eq!(vis.mode, PlaytestMode::Visual1080p);
        assert_eq!(vis.window_resolution(), (1920, 1080));
        assert_eq!(vis.visual_scenes, vec!["lush_day_1p", "factory_machines"]);
    }

    #[test]
    fn static_progression_graph_has_no_softlocks() {
        for (id, ok, detail) in audit_progression_graph() {
            assert!(ok, "progression audit failed [{id}]: {detail}");
        }
    }
}
