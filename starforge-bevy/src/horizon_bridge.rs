//! Unified Horizon Engine Bridge Plugin for STARFORGE (PC-focused, Wave 4).
//!
//! Actively wires the absorbed `horizon-rust/horizon` PC subsystems directly into
//! Bevy's ECS, simulation, rendering diagnostics, input, networking, and UI
//! (excluding DualSense adaptive triggers, splitscreen, and anticheat):
//! - `horizon-simd`: runtime ISA detection & 16-column SIMD terrain row clamping
//! - `horizon-threads`: CPU job-pool budget sizing for async chunk gen & meshing
//! - `horizon-world`: `clip_world` voxel + fluid raycasting
//! - `horizon-system`: host hardware/power/CPU/RAM probing & privacy log scrubbing
//! - `horizon-perf-format`: live `.hzperf` slow-frame ring (`SlowRing`) + F9/UI `.hzperf` capture export
//! - `horizon-polytone`: alien planet underwater/lava `FluidFog` & `Environment` color grading
//! - `horizon-narrator`: Exosuit AI Voice Narrator (TTS alerts & status announcements)
//! - `horizon-bench`: in-game `/bench` microbenchmark suite (`Report` + Student-t `Summary`)
//! - `horizon-mcp`: live JSON-RPC 2.0 MCP telemetry server (`/mcp` & `--mcp-stdio`)
//! - `horizon-core::provenance` + `horizon-antidupe`: live WAL `Sink` (`mode = "alert"`) & `Transaction` ledger
//! - `horizon-chat-filter`: Unicode confusable normalizer for multiplayer chat
//! - `horizon-hooks`: seal-once engine extension hook lifecycle
//! - `horizon-theme`: shared UI typography & `DARK` palette tokens (console & 8-slot radial wheel)
//! - `starforge-input`: `HeldActions`, `ClickQueue`, `HotbarQueue`, `MouseLook` (`SmoothDouble`), `ScrollWheelHandler`, & 8-slot `RadialMenu`
//! - `starforge-commands`: Brigadier-style slash-command dispatcher (usable in-game via F8)
//! - `starforge-dynres`: median-window dynamic resolution scale controller
//! - `starforge-cull`: Reverse-Z 6-plane camera frustum culling for LOD selection
//! - `starforge-net-limits`: per-IP/per-subnet token-bucket rate limiter

use std::path::Path;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use bevy::input::mouse::AccumulatedMouseMotion;
use bevy::pbr::{DistanceFog, FogFalloff};
use bevy::prelude::*;
use bevy_egui::{EguiContexts, egui};
use horizon_core::provenance::Flush;
use horizon_perf_format::v1::{Mark, Side, Start, Stop, Unit};
use horizon_perf_format::{CaptureWriter, Field, Interner, SlowRecord, SlowRing};
use horizon_polytone::colors::{Environment as PolytoneEnv, FluidFog, FluidFogs};
use horizon_simd::{Isa, Simd, WithSimd};
use serde_json::{Value, json};
use starforge_commands::Dispatcher;
use starforge_cull::ViewFrustum;
use starforge_dynres::{DynamicResolution, Pace};
use starforge_input::{
    ClickQueue, HeldActions, HotbarQueue, InputSource, MouseLook, QueueLimits, QuickAction,
    RadialMenu, ScrollWheelHandler,
};
use starforge_net_limits::{Limiter, Rates};

struct DetectIsa;
impl WithSimd for DetectIsa {
    type Output = Isa;
    fn with_simd<S: Simd>(self, _s: S) -> Isa {
        S::ISA
    }
}

/// Detected PC hardware, SIMD ISA, thread-pool budget, and power profile.
#[derive(Resource, Debug, Clone)]
pub struct HorizonSystemProfile {
    pub job_pool_threads: usize,
    pub simd_isa: Isa,
    pub simd_name: &'static str,
    pub simd_f32_lanes: usize,
    pub logical_cpus: usize,
    pub power_source: &'static str,
    pub power_limited: bool,
    pub low_power_hint: bool,
}

impl Default for HorizonSystemProfile {
    fn default() -> Self {
        let isa = horizon_simd::dispatch(DetectIsa);
        let logical_cpus = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1);
        let power = horizon_system::power::sample();
        let power_limited = power.limited();
        let job_pool_threads =
            horizon_threads::sizing::for_pool(horizon_threads::sizing::Pool::Jobs);
        let low_power_hint = power_limited || logical_cpus <= 4;
        Self {
            job_pool_threads,
            simd_isa: isa,
            simd_name: isa.as_str(),
            simd_f32_lanes: isa.f32_lanes(),
            logical_cpus,
            power_source: power.source.as_str(),
            power_limited,
            low_power_hint,
        }
    }
}

/// Live frame-pacing telemetry (`horizon-perf-format::SlowRing`) and dynamic resolution controller (`starforge-dynres`).
#[derive(Resource)]
pub struct HorizonPerfState {
    pub slow_frames: SlowRing,
    pub dynres: DynamicResolution,
    pub floor_percent: u32,
    pub target_fps: u32,
    pub last_frame_ms: f32,
    pub elapsed_secs: f64,
    pub slow_frame_count: u64,
    pub total_frames: u64,
    pub last_export_path: Option<String>,
}

impl Default for HorizonPerfState {
    fn default() -> Self {
        Self {
            slow_frames: SlowRing::new(33.333),
            dynres: DynamicResolution::new(),
            floor_percent: 65,
            target_fps: 60,
            last_frame_ms: 16.67,
            elapsed_secs: 0.0,
            slow_frame_count: 0,
            total_frames: 0,
            last_export_path: None,
        }
    }
}

impl HorizonPerfState {
    pub fn record_frame(&mut self, dt_secs: f32) {
        let ms = (dt_secs * 1000.0).clamp(0.1, 1000.0);
        self.last_frame_ms = ms;
        self.elapsed_secs += f64::from(dt_secs);
        self.total_frames = self.total_frames.saturating_add(1);
        if ms >= self.slow_frames.threshold_ms() {
            self.slow_frame_count = self.slow_frame_count.saturating_add(1);
            self.slow_frames.offer(SlowRecord {
                t: self.elapsed_secs,
                unit: Unit::Frame,
                counter: self.total_frames,
                wall_ms: ms,
                cpu_ms: None,
                top: Vec::new(),
            });
        }
        self.dynres
            .observe(None, ms, self.floor_percent, self.target_fps, Pace::Gentle);
    }

    pub fn current_scale_percent(&self) -> u32 {
        self.dynres.scale(self.floor_percent)
    }

    /// Export a real gzip-protobuf `.hzperf` capture under `saves/perf/` using
    /// `horizon-perf-format` + `horizon-system::scrub::Scrubber`.
    pub fn export_hzperf(&mut self, profile: &HorizonSystemProfile) -> Result<String, String> {
        let dir = Path::new("saves/perf");
        let now_secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let (file, path) =
            horizon_perf_format::files::create(dir, now_secs).map_err(|e| e.to_string())?;
        let mut writer = CaptureWriter::new(file).map_err(|e| e.to_string())?;
        let scrubber = horizon_system::scrub::Scrubber::new();

        let mut strings = Interner::default();
        let slow_events = self.slow_frames.snapshot(Side::Client, 0.0, &mut strings);
        let mark_label = scrubber.scrub(&format!(
            "starforge-bevy simd={} cpus={} dynres={}%",
            profile.simd_name,
            profile.logical_cpus,
            self.current_scale_percent()
        ));
        let _mark_id = strings.intern(&mark_label);

        writer
            .write(Field::Start(Start {
                side: Side::Client as i32,
                started_unix_ms: now_secs * 1000,
                build: Some(horizon_perf_format::v1::Build {
                    version: env!("CARGO_PKG_VERSION").to_string(),
                    ..Default::default()
                }),
                ..Start::default()
            }))
            .map_err(|e| e.to_string())?;

        for mut entry in strings.take_new(Side::Client) {
            entry.text = scrubber.scrub(&entry.text);
            writer
                .write(Field::String(entry))
                .map_err(|e| e.to_string())?;
        }
        for ev in slow_events {
            writer
                .write(Field::SlowHistory(ev))
                .map_err(|e| e.to_string())?;
        }
        writer
            .write(Field::Mark(Mark {
                side: Side::Client as i32,
                t: self.elapsed_secs,
                name: mark_label,
            }))
            .map_err(|e| e.to_string())?;
        writer
            .write(Field::Stop(Stop {
                side: Side::Client as i32,
                t: self.elapsed_secs,
                ..Stop::default()
            }))
            .map_err(|e| e.to_string())?;
        let _ = writer.finish().map_err(|e| e.to_string())?;
        let _ = horizon_perf_format::files::retain(
            dir,
            &path,
            horizon_perf_format::files::KEEP_FILES,
            horizon_perf_format::files::KEEP_BYTES,
        );
        let path_str = path.display().to_string();
        self.last_export_path = Some(path_str.clone());
        Ok(path_str)
    }
}

/// Logical player action enum for `starforge-input::HeldActions`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PlayerAction {
    MoveForward,
    MoveBack,
    MoveLeft,
    MoveRight,
    Jump,
    Sprint,
    Sneak,
    PrimaryMine,
    SecondaryPlace,
}

/// Unified PC input state powered by `starforge-input` (queues, smooth look, scroll, radial wheel).
#[derive(Resource)]
pub struct HorizonInputState {
    pub clicks: ClickQueue,
    pub place_clicks: ClickQueue,
    pub hotbar: HotbarQueue,
    pub mouse_look: MouseLook,
    pub scroll: ScrollWheelHandler,
    pub held: HeldActions<PlayerAction>,
    pub radial: RadialMenu,
    pub smooth_camera: bool,
    pub sensitivity: f64,
    pub pending_radial_action: Option<QuickAction>,
    pub sprint_toggle_mode: bool,
    pub sprint_key: horizon_client_input::keymapping::KeyState,
    pub pad_state: horizon_client_input::gamepad::PadState,
    pub gamepad_connected: bool,
    pub gamepad_deadzone: f32,
    pub gamepad_jump_pressed: bool,
}

impl HorizonInputState {
    pub fn is_sprinting(&self) -> bool {
        if self.sprint_toggle_mode {
            self.sprint_key.is_down
        } else {
            self.held.is_held(PlayerAction::Sprint)
        }
    }
}

impl Default for HorizonInputState {
    fn default() -> Self {
        let limits = QueueLimits {
            name: "starforge-input",
            max_len: 16,
            per_tick: 4,
        };
        Self {
            clicks: ClickQueue::new(limits),
            place_clicks: ClickQueue::new(limits),
            hotbar: HotbarQueue::new(limits),
            mouse_look: MouseLook::default(),
            scroll: ScrollWheelHandler::default(),
            held: HeldActions::new(),
            radial: RadialMenu::default(),
            smooth_camera: false,
            sensitivity: 0.45,
            pending_radial_action: None,
            sprint_toggle_mode: false,
            sprint_key: horizon_client_input::keymapping::KeyState::toggle(true, true),
            pad_state: horizon_client_input::gamepad::PadState::default(),
            gamepad_connected: false,
            gamepad_deadzone: 0.18,
            gamepad_jump_pressed: false,
        }
    }
}

/// Active camera 6-plane frustum (`starforge-cull`) & per-IP rate limiter (`starforge-net-limits`).
#[derive(Resource)]
pub struct HorizonRuntimeGuards {
    pub last_frustum: Option<ViewFrustum>,
    pub net_limiter: Limiter,
    pub ui_font_family: &'static str,
    pub hooks_sealed: bool,
    pub wal_active: bool,
}

impl Default for HorizonRuntimeGuards {
    fn default() -> Self {
        Self {
            last_frustum: None,
            net_limiter: Limiter::new(Rates::default(), true),
            ui_font_family: horizon_theme::FONT,
            hooks_sealed: false,
            wal_active: false,
        }
    }
}

/// Exosuit AI Voice Narrator state backed by `horizon-narrator`.
#[derive(Resource)]
pub struct ExosuitNarratorState {
    pub enabled: bool,
    pub last_hp_alert_at: f64,
    pub last_o2_alert_at: f64,
}

impl Default for ExosuitNarratorState {
    fn default() -> Self {
        Self {
            enabled: false,
            last_hp_alert_at: -100.0,
            last_o2_alert_at: -100.0,
        }
    }
}

impl ExosuitNarratorState {
    pub fn set_enabled(&mut self, on: bool) {
        self.enabled = on;
        if on {
            horizon_narrator::init();
            horizon_narrator::set_volume(0.85);
            horizon_narrator::update_status(
                horizon_narrator::Status::System,
                "Exosuit AI voice narrator online",
            );
        } else {
            horizon_narrator::set_status(horizon_narrator::Status::Off);
        }
    }

    pub fn announce(&self, msg: &str) {
        if self.enabled {
            horizon_narrator::say_system_queued(msg);
        }
    }
}

/// Creative `horizon-polytone` alien planet atmosphere & underwater/lava fluid-fog palette.
#[derive(Resource, Clone, Debug)]
pub struct PlanetPolytonePalette {
    pub biome_key: String,
    pub fluid_fogs: FluidFogs,
    pub env: PolytoneEnv,
    pub submerged_fluid: Option<&'static str>,
}

impl Default for PlanetPolytonePalette {
    fn default() -> Self {
        Self::for_biome("lush", 0x226688, false)
    }
}

impl PlanetPolytonePalette {
    pub fn for_biome(biome_key: &str, water_tint: u32, is_lava: bool) -> Self {
        let (water_radius, water_fade) = match biome_key {
            "ocean" => (1.25, 0.85),
            "murk" | "toxic" => (0.55, 1.35),
            "frozen" | "glacial" => (0.95, 1.05),
            _ => (0.85, 1.0),
        };
        let lava_fog = FluidFog {
            color: Some(0xD94B1A),
            radius: 0.35,
            fade: 1.5,
        };
        let water_fog = FluidFog {
            color: Some(water_tint & 0xFF_FFFF),
            radius: water_radius,
            fade: water_fade,
        };
        Self {
            biome_key: biome_key.to_string(),
            fluid_fogs: FluidFogs {
                water: Some(water_fog),
                lava: if is_lava { Some(lava_fog) } else { None },
            },
            env: PolytoneEnv {
                water_fog_brightening: if biome_key == "ocean" { 0.8 } else { 0.4 },
                ..PolytoneEnv::default()
            },
            submerged_fluid: None,
        }
    }
}

/// Mod namespace registry, capability generation tracker, and native hook dispatch table
/// powered by `horizon-mod-runtime`.
#[derive(Resource)]
pub struct StarforgeModRegistry {
    pub requests: horizon_mod_runtime::registry_keys::Requests,
    pub capability_generations: horizon_mod_runtime::capability_generations::CapabilityGenerations,
    pub subscribers: horizon_mod_runtime::subscribers::Subscribers,
}

impl Default for StarforgeModRegistry {
    fn default() -> Self {
        let mut requests = horizon_mod_runtime::registry_keys::Requests::default();
        for blk in [
            "starforge:ore_iron",
            "starforge:ore_copper",
            "starforge:ore_titanium",
            "starforge:conveyor_belt",
            "starforge:smelter",
            "starforge:solar_panel",
        ] {
            let _ = requests.blocks.request("starforge_core", blk);
        }
        for item in [
            "starforge:medkit",
            "starforge:iron_ingot",
            "starforge:copper_wire",
            "starforge:circuit_board",
        ] {
            let _ = requests.items.request("starforge_core", item);
        }
        for eff in [
            "starforge:dash_boost",
            "starforge:medkit_regen",
            "starforge:overcharge",
            "starforge:hazard_exposure",
        ] {
            let _ = requests.effects.request("starforge_core", eff);
        }
        let mut capability_generations =
            horizon_mod_runtime::capability_generations::CapabilityGenerations::default();
        capability_generations.invalidate((0, 0, 0));

        let subscribers = horizon_mod_runtime::subscribers::Subscribers::new(
            4,
            1,
            [
                horizon_mod_runtime::subscribers::Subscription {
                    index: 0,
                    hook: 0,
                    priority: 10,
                    receives_cancelled: false,
                },
                horizon_mod_runtime::subscribers::Subscription {
                    index: 0,
                    hook: 1,
                    priority: 0,
                    receives_cancelled: false,
                },
            ],
        );
        Self {
            requests,
            capability_generations,
            subscribers,
        }
    }
}

impl StarforgeModRegistry {
    pub fn active_hooks(&self) -> usize {
        (0..4).filter(|&h| self.subscribers.contains_any(h)).count()
    }
}

/// Runtime context passed into `starforge-commands::Dispatcher`.
#[derive(Default, Debug, Clone)]
pub struct StarforgeCmdContext {
    pub simd_name: String,
    pub simd_f32_lanes: usize,
    pub logical_cpus: usize,
    pub job_pool_threads: usize,
    pub power_source: String,
    pub last_frame_ms: f32,
    pub dynres_scale_percent: u32,
    pub slow_frame_count: u64,
    pub wal_active: bool,
    pub minted_stacks: u64,
    pub mint_tx: u64,
    pub transfer_tx: u64,
    pub destroy_tx: u64,
    pub provenance_alerts: usize,
    pub async_gen_done: u64,
    pub async_mesh_done: u64,
    pub async_in_flight: usize,
    pub smooth_camera: bool,
    pub narrator_enabled: bool,
    pub toggle_narrator: bool,
    pub request_export_hzperf: bool,
    pub mod_blocks: usize,
    pub mod_items: usize,
    pub mod_effects: usize,
    pub mod_cap_gens: usize,
    pub mod_hooks_active: usize,
    pub effects_summary: String,
    pub optifine_loaded: bool,
    pub optifine_colors: usize,
    pub hud_visible: bool,
    pub discord_enabled: bool,
    pub active_emote: Option<String>,
    pub toggle_hud: bool,
    pub toggle_discord: bool,
    pub request_emote: Option<String>,
    pub gamerules_summary: String,
    pub scoreboard_visible: bool,
    pub toggle_scoreboard: bool,
    pub request_gamerule: Option<(String, Option<String>)>,
    pub server_props_summary: String,
    pub request_prop: Option<(String, Option<String>)>,
    pub request_inspect_hzperf: Option<String>,
    pub sprint_toggle_mode: bool,
    pub toggle_sprint_mode: bool,
    pub gamepad_connected: bool,
    pub gamepad_deadzone: f32,
    pub set_gamepad_deadzone: Option<f32>,
    pub telemetry_summary: String,
    pub request_telemetry_opt_in: Option<bool>,
}

/// Run a live `horizon-bench` microbenchmark suite over Starforge's SIMD row shaper
/// and `starforge-chunk-codec` RLE codec, writing a standard JSON report to `saves/perf/`.
pub fn run_starforge_microbench(profile: &HorizonSystemProfile) -> String {
    let mut report = horizon_bench::Report::new(
        horizon_bench::Kind::Game,
        horizon_bench::App {
            name: "starforge-bevy".to_string(),
            version: env!("CARGO_PKG_VERSION").to_string(),
            commit: None,
            mods: Vec::new(),
        },
    );
    report.conditions.scenario = Some("in-game-microbench".to_string());
    report.conditions.power = Some(profile.power_source.to_string());

    // 1. SIMD 16-column terrain row clamping (2000 rows × 5 repeats)
    let mut simd_samples = Vec::with_capacity(5);
    let raw = [
        -4.0, 2.0, 12.0, 31.5, 42.0, 55.0, 68.0, 89.5, 95.0, 18.0, 24.0, 33.0, 44.0, 51.0, 77.0,
        102.0,
    ];
    for _ in 0..5 {
        let t0 = Instant::now();
        let mut acc = 0i32;
        for _ in 0..2000 {
            let out = crate::world::simd_clamp_height_row(raw);
            acc = acc.wrapping_add(out[0]);
        }
        std::hint::black_box(acc);
        simd_samples.push(t0.elapsed().as_secs_f64() * 1000.0);
    }
    report.metric("micro.simd_2000_rows_ms", &simd_samples);

    // 2. Chunk RLE encode + decode roundtrip (4096 voxels × 5 repeats)
    let mut rle_samples = Vec::with_capacity(5);
    let mut sample_chunk = vec![1u8; 4096];
    for (i, b) in sample_chunk.iter_mut().enumerate() {
        *b = ((i / 37) % 9) as u8;
    }
    let mut decode_buf = vec![0u8; 4096];
    for _ in 0..5 {
        let t0 = Instant::now();
        for _ in 0..50 {
            let enc = crate::world::WorldGen::rle_encode(&sample_chunk);
            let _ = crate::world::WorldGen::rle_decode(&mut decode_buf, &enc);
        }
        rle_samples.push(t0.elapsed().as_secs_f64() * 1000.0);
    }
    report.metric("micro.rle_50x_roundtrip_ms", &rle_samples);

    let simd_sum = horizon_bench::Summary::of(&simd_samples);
    let rle_sum = horizon_bench::Summary::of(&rle_samples);
    let saved = report
        .write_to(Path::new("saves/perf"))
        .map(|p| p.display().to_string())
        .unwrap_or_else(|e| format!("write-err:{e}"));

    format!(
        "bench({}): simd_2k={:.3}ms rle_50x={:.3}ms -> {}",
        profile.simd_name,
        simd_sum.map(|s| s.mean).unwrap_or(0.0),
        rle_sum.map(|s| s.mean).unwrap_or(0.0),
        saved
    )
}

/// Build the `horizon-mcp` server descriptor for STARFORGE telemetry.
pub fn mcp_server() -> horizon_mcp::Server<'static> {
    horizon_mcp::Server::new(
        "starforge-bevy",
        env!("CARGO_PKG_VERSION"),
        concat!(
            "STARFORGE live telemetry MCP server powered by horizon-mcp. ",
            horizon_mcp::untrusted_rule!()
        ),
    )
}

/// Handle a single JSON-RPC 2.0 MCP request line against live engine telemetry.
pub fn handle_mcp_jsonrpc_line(line: &str, ctx: &StarforgeCmdContext) -> String {
    let server = mcp_server();
    let mut handler = |method: &str, params: &Value| -> Result<Value, (i64, String)> {
        match method {
            "tools/list" => Ok(json!({
                "tools": [
                    {
                        "name": "starforge_perf_snapshot",
                        "description": "Return live frame time, dynres scale, SIMD ISA, and async chunk queue telemetry",
                        "inputSchema": { "type": "object", "properties": {} }
                    },
                    {
                        "name": "starforge_provenance_status",
                        "description": "Return live horizon-antidupe WAL ledger status and item transaction counts",
                        "inputSchema": { "type": "object", "properties": {} }
                    },
                    {
                        "name": "starforge_mod_registry",
                        "description": "Return live horizon-mod-runtime registered blocks, items, status effects, and hook counts",
                        "inputSchema": { "type": "object", "properties": {} }
                    },
                    {
                        "name": "starforge_gamerules",
                        "description": "Return active horizon-client-core GameRules summary",
                        "inputSchema": { "type": "object", "properties": {} }
                    },
                    {
                        "name": "starforge_server_props",
                        "description": "Return durable horizon-java-properties host server settings summary",
                        "inputSchema": { "type": "object", "properties": {} }
                    },
                    {
                        "name": "starforge_telemetry_status",
                        "description": "Return opt-in horizon-telemetry consent state and day bucket (no PII)",
                        "inputSchema": { "type": "object", "properties": {} }
                    }
                ]
            })),
            "tools/call" => {
                let tool = params
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let mut payload = match tool {
                    "starforge_perf_snapshot" => json!({
                        "content": [{
                            "type": "text",
                            "text": serde_json::to_string(&json!({
                                "simd": ctx.simd_name,
                                "f32_lanes": ctx.simd_f32_lanes,
                                "cpus": ctx.logical_cpus,
                                "job_pool": ctx.job_pool_threads,
                                "frame_ms": ctx.last_frame_ms,
                                "dynres_percent": ctx.dynres_scale_percent,
                                "slow_frames": ctx.slow_frame_count,
                                "async_gen_done": ctx.async_gen_done,
                                "async_mesh_done": ctx.async_mesh_done,
                                "async_in_flight": ctx.async_in_flight
                            })).unwrap_or_default()
                        }]
                    }),
                    "starforge_provenance_status" => json!({
                        "content": [{
                            "type": "text",
                            "text": serde_json::to_string(&json!({
                                "wal_active": ctx.wal_active,
                                "allocated_stack_ids": ctx.minted_stacks,
                                "mint_tx": ctx.mint_tx,
                                "transfer_tx": ctx.transfer_tx,
                                "destroy_tx": ctx.destroy_tx,
                                "alerts": ctx.provenance_alerts
                            })).unwrap_or_default()
                        }]
                    }),
                    "starforge_mod_registry" => json!({
                        "content": [{
                            "type": "text",
                            "text": serde_json::to_string(&json!({
                                "blocks": ctx.mod_blocks,
                                "items": ctx.mod_items,
                                "effects": ctx.mod_effects,
                                "capability_generations": ctx.mod_cap_gens,
                                "active_hooks": ctx.mod_hooks_active,
                                "optifine_loaded": ctx.optifine_loaded,
                                "optifine_colors": ctx.optifine_colors,
                                "exosuit_effects": ctx.effects_summary
                            })).unwrap_or_default()
                        }]
                    }),
                    "starforge_gamerules" => json!({
                        "content": [{
                            "type": "text",
                            "text": serde_json::to_string(&json!({
                                "gamerules": ctx.gamerules_summary,
                                "scoreboard_visible": ctx.scoreboard_visible
                            })).unwrap_or_default()
                        }]
                    }),
                    "starforge_server_props" => json!({
                        "content": [{
                            "type": "text",
                            "text": serde_json::to_string(&json!({
                                "server_properties": ctx.server_props_summary
                            })).unwrap_or_default()
                        }]
                    }),
                    "starforge_telemetry_status" => json!({
                        "content": [{
                            "type": "text",
                            "text": serde_json::to_string(&json!({
                                "telemetry": ctx.telemetry_summary,
                                "toggle_sprint_mode": ctx.sprint_toggle_mode
                            })).unwrap_or_default()
                        }]
                    }),
                    other => return Err((-32602, format!("unknown tool: {other}"))),
                };
                horizon_mcp::mark_untrusted(&mut payload);
                Ok(payload)
            }
            _ => Err((-32601, format!("method not found: {method}"))),
        }
    };
    match server.handle_line(line, &mut handler) {
        Some(val) => val.to_string(),
        None => "{\"ok\":true,\"notification\":true}".to_string(),
    }
}

/// Run a headless `--mcp-stdio` JSON-RPC 2.0 loop over stdin/stdout (no window/GPU).
pub fn run_mcp_stdio() -> i32 {
    horizon_antidupe::install();
    let wal_active = crate::inventory::init_provenance_wal();
    let profile = HorizonSystemProfile::default();
    let mod_reg = StarforgeModRegistry::default();
    let gamerules = crate::horizon_gameplay::StarforgeGameRules::default();
    let server_props = crate::horizon_ops::StarforgeServerProps::default();
    let telemetry = crate::horizon_security::StarforgeTelemetryState::default();
    let server = mcp_server();
    let mut app = move |method: &str, params: &Value| -> Result<Value, (i64, String)> {
        let (_, stacks, mints, transfers, destroys, alerts) = crate::inventory::provenance_stats();
        let ctx = StarforgeCmdContext {
            simd_name: profile.simd_name.to_string(),
            simd_f32_lanes: profile.simd_f32_lanes,
            logical_cpus: profile.logical_cpus,
            job_pool_threads: profile.job_pool_threads,
            power_source: profile.power_source.to_string(),
            wal_active,
            minted_stacks: stacks,
            mint_tx: mints,
            transfer_tx: transfers,
            destroy_tx: destroys,
            provenance_alerts: alerts,
            mod_blocks: mod_reg.requests.blocks.entries.len(),
            mod_items: mod_reg.requests.items.entries.len(),
            mod_effects: mod_reg.requests.effects.entries.len(),
            mod_cap_gens: mod_reg.capability_generations.len(),
            mod_hooks_active: mod_reg.active_hooks(),
            gamerules_summary: gamerules.summary_line(),
            server_props_summary: server_props.summary_line(),
            telemetry_summary: telemetry.summary_line(),
            ..Default::default()
        };
        let req = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": method,
            "params": params
        });
        let raw = handle_mcp_jsonrpc_line(&req.to_string(), &ctx);
        let parsed: Value = serde_json::from_str(&raw).map_err(|e| (-32603, e.to_string()))?;
        if let Some(res) = parsed.get("result") {
            Ok(res.clone())
        } else if let Some(err) = parsed.get("error") {
            let code = err.get("code").and_then(Value::as_i64).unwrap_or(-32603);
            let msg = err
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("mcp error")
                .to_string();
            Err((code, msg))
        } else {
            Ok(parsed)
        }
    };
    match server.serve(&mut app) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("starforge mcp-stdio error: {e}");
            1
        }
    }
}

/// Slash-command engine powered by `starforge-commands`.
#[derive(Resource)]
pub struct HorizonCommandBus {
    pub dispatcher: Dispatcher<StarforgeCmdContext>,
}

impl Default for HorizonCommandBus {
    fn default() -> Self {
        let mut dispatcher: Dispatcher<StarforgeCmdContext> = Dispatcher::new();
        dispatcher.register(
            "perf",
            "",
            "show live Horizon frame pacing, async chunk queue & dynamic resolution scale",
            false,
            |ctx, _| {
                Ok(format!(
                    "frame={:.2}ms dynres={}% slow_frames={} async_gen={} async_mesh={} in_flight={}",
                    ctx.last_frame_ms,
                    ctx.dynres_scale_percent,
                    ctx.slow_frame_count,
                    ctx.async_gen_done,
                    ctx.async_mesh_done,
                    ctx.async_in_flight
                ))
            },
        );
        dispatcher.register(
            "simd",
            "",
            "show active Horizon SIMD ISA & CPU thread-pool topology",
            false,
            |ctx, _| {
                Ok(format!(
                    "isa={} ({}x f32) cpus={} job_pool={} power={}",
                    ctx.simd_name,
                    ctx.simd_f32_lanes,
                    ctx.logical_cpus,
                    ctx.job_pool_threads,
                    ctx.power_source
                ))
            },
        );
        dispatcher.register(
            "antidupe",
            "",
            "show live Horizon WAL provenance ledger status & transaction counts",
            false,
            |ctx, _| {
                Ok(format!(
                    "wal={} stack_ids={} mint_tx={} transfer_tx={} destroy_tx={} alerts={}",
                    if ctx.wal_active { "active" } else { "memory" },
                    ctx.minted_stacks,
                    ctx.mint_tx,
                    ctx.transfer_tx,
                    ctx.destroy_tx,
                    ctx.provenance_alerts
                ))
            },
        );
        dispatcher.register(
            "narrator",
            "",
            "toggle Exosuit AI Voice Narrator (horizon-narrator)",
            false,
            |ctx, _| {
                ctx.toggle_narrator = true;
                let next = !ctx.narrator_enabled;
                Ok(format!(
                    "exosuit_narrator={}",
                    if next { "on" } else { "off" }
                ))
            },
        );
        dispatcher.register(
            "hzperf",
            "",
            "export scrubbed .hzperf capture to saves/perf/",
            false,
            |ctx, _| {
                ctx.request_export_hzperf = true;
                Ok("queued .hzperf capture export".to_string())
            },
        );
        dispatcher.register(
            "bench",
            "",
            "run live Horizon microbenchmark suite (SIMD + RLE) & save JSON report",
            false,
            |_ctx, _| {
                let profile = HorizonSystemProfile::default();
                Ok(run_starforge_microbench(&profile))
            },
        );
        dispatcher.register(
            "mcp",
            "<jsonrpc>",
            "dispatch a JSON-RPC 2.0 request to the embedded horizon-mcp server",
            false,
            |ctx, args| {
                let raw = args.read_rest().trim();
                let line = if raw.is_empty() {
                    r#"{"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}}"#
                } else {
                    raw
                };
                Ok(handle_mcp_jsonrpc_line(line, ctx))
            },
        );
        dispatcher.register(
            "mods",
            "",
            "show horizon-mod-runtime registry slots, capability generations & hook dispatch state",
            false,
            |ctx, _| {
                Ok(format!(
                    "mod_runtime: blocks={} items={} effects={} cap_gens={} active_hooks={} optifine={}({})",
                    ctx.mod_blocks,
                    ctx.mod_items,
                    ctx.mod_effects,
                    ctx.mod_cap_gens,
                    ctx.mod_hooks_active,
                    if ctx.optifine_loaded { "loaded" } else { "default" },
                    ctx.optifine_colors
                ))
            },
        );
        dispatcher.register(
            "effects",
            "",
            "show live horizon-world exosuit attribute modifiers & timed status effects",
            false,
            |ctx, _| Ok(ctx.effects_summary.clone()),
        );
        dispatcher.register(
            "emote",
            "<wave|salute|cheer|dance|stop>",
            "play an exosuit emote via horizon-cosmetics Emote::pose_body",
            false,
            |ctx, args| {
                let name = args.read_rest().trim();
                let chosen = if name.is_empty() { "wave" } else { name };
                ctx.request_emote = Some(chosen.to_string());
                Ok(format!("queued emote: {chosen}"))
            },
        );
        dispatcher.register(
            "hud",
            "",
            "toggle F7 modular tactical HUD (horizon-pvp-hud)",
            false,
            |ctx, _| {
                ctx.toggle_hud = true;
                let next = !ctx.hud_visible;
                Ok(format!("tactical_hud={}", if next { "on" } else { "off" }))
            },
        );
        dispatcher.register(
            "discord",
            "",
            "toggle Discord Rich Presence (horizon-discord)",
            false,
            |ctx, _| {
                ctx.toggle_discord = true;
                let next = !ctx.discord_enabled;
                Ok(format!("discord_rpc={}", if next { "on" } else { "off" }))
            },
        );
        dispatcher.register(
            "gamerule",
            "[rule] [value]",
            "query or update horizon-client-core planetary GameRules (e.g. advance_time false)",
            false,
            |ctx, args| {
                let raw = args.read_rest().trim();
                if raw.is_empty() {
                    return Ok(ctx.gamerules_summary.clone());
                }
                let mut parts = raw.split_whitespace();
                let rule = parts.next().unwrap_or_default().to_string();
                let val = parts.next().map(str::to_string);
                ctx.request_gamerule = Some((rule.clone(), val.clone()));
                Ok(match val {
                    Some(v) => format!("queued gamerule update: {rule} = {v}"),
                    None => format!("queued gamerule query: {rule}"),
                })
            },
        );
        dispatcher.register(
            "scoreboard",
            "",
            "toggle right-side Colony Scoreboard sidebar (horizon-client-core)",
            false,
            |ctx, _| {
                ctx.toggle_scoreboard = true;
                let next = !ctx.scoreboard_visible;
                Ok(format!(
                    "scoreboard_sidebar={}",
                    if next { "on" } else { "off" }
                ))
            },
        );
        dispatcher.register(
            "prop",
            "[key] [value]",
            "get or durably update saves/starforge-server.properties (horizon-java-properties + durable)",
            false,
            |ctx, args| {
                let raw = args.read_rest().trim();
                if raw.is_empty() {
                    return Ok(ctx.server_props_summary.clone());
                }
                let mut parts = raw.splitn(2, char::is_whitespace);
                let key = parts.next().unwrap_or_default().trim().to_string();
                let val = parts.next().map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
                ctx.request_prop = Some((key.clone(), val.clone()));
                Ok(format!("queued prop: {key}"))
            },
        );
        dispatcher.register(
            "hzperf_inspect",
            "[path]",
            "parse and summarize a saved .hzperf capture using horizon-perf",
            false,
            |ctx, args| {
                ctx.request_inspect_hzperf = Some(args.read_rest().trim().to_string());
                Ok("queued .hzperf inspection".to_string())
            },
        );
        dispatcher.register(
            "gamepad",
            "[deadzone]",
            "inspect PC gamepad status or set stick deadzone (horizon-client-input PadState)",
            false,
            |ctx, args| {
                let raw = args.read_rest().trim();
                if !raw.is_empty() {
                    let Ok(dz) = raw.parse::<f32>() else {
                        return Ok(
                            "invalid deadzone float (usage: /gamepad [0.05..0.90])".to_string()
                        );
                    };
                    if !dz.is_finite()
                        || !(0.05..=horizon_client_input::gamepad::DEADZONE_MAX).contains(&dz)
                    {
                        return Ok(format!(
                            "deadzone must be in 0.05..={:.2}",
                            horizon_client_input::gamepad::DEADZONE_MAX
                        ));
                    }
                    ctx.set_gamepad_deadzone = Some(dz);
                    ctx.gamepad_deadzone = dz;
                    return Ok(format!(
                        "gamepad deadzone={dz:.2} (connected={})",
                        ctx.gamepad_connected
                    ));
                }
                Ok(format!(
                    "PC gamepad (horizon-client-input): connected={} deadzone={:.2}",
                    ctx.gamepad_connected, ctx.gamepad_deadzone
                ))
            },
        );
        dispatcher.register(
            "toggle_sprint",
            "",
            "toggle PC Shift-to-toggle sprint mode (horizon-client-input KeyState)",
            false,
            |ctx, _| {
                ctx.toggle_sprint_mode = true;
                let next = !ctx.sprint_toggle_mode;
                Ok(format!(
                    "toggle_sprint_mode={}",
                    if next { "on" } else { "off" }
                ))
            },
        );
        dispatcher.register(
            "telemetry",
            "[on|off|status]",
            "inspect or update opt-in horizon-telemetry consent (default OFF)",
            false,
            |ctx, args| match args.read_rest().trim().to_ascii_lowercase().as_str() {
                "on" | "true" => {
                    ctx.request_telemetry_opt_in = Some(true);
                    Ok("queued telemetry opt-in: ON".to_string())
                }
                "off" | "false" => {
                    ctx.request_telemetry_opt_in = Some(false);
                    Ok("queued telemetry opt-in: OFF".to_string())
                }
                _ => Ok(ctx.telemetry_summary.clone()),
            },
        );
        dispatcher.register(
            "verify_mods",
            "",
            "scan local mods/ folder using horizon-mod-source",
            false,
            |_ctx, _| Ok(crate::horizon_security::scan_local_mods()),
        );
        dispatcher.register(
            "pack_inspect",
            "[pack.zip]",
            "list or inspect resourcepacks/*.zip using horizon-assets zip-bomb-safe reader",
            false,
            |_ctx, args| {
                let arg = args.read_rest().trim().to_string();
                match crate::horizon_ops::inspect_resource_pack_zip(&arg) {
                    Ok(s) => Ok(s),
                    Err(e) => Ok(format!("pack_inspect error: {e}")),
                }
            },
        );
        dispatcher.register(
            "verify_release",
            "[tag]",
            "verify SHA256SUMS & Ed25519 signature using horizon-release-sign",
            false,
            |_ctx, args| {
                Ok(crate::horizon_security::verify_release_checksums(
                    args.read_rest(),
                ))
            },
        );
        Self { dispatcher }
    }
}

/// Toggleable in-game PC telemetry & command console (press F8).
#[derive(Resource, Default)]
pub struct HorizonConsoleUi {
    pub open: bool,
    pub input: String,
    pub history: Vec<String>,
}

impl HorizonConsoleUi {
    pub fn push_history(&mut self, msg: impl Into<String>) {
        self.history.push(msg.into());
        if self.history.len() > 28 {
            let excess = self.history.len() - 28;
            self.history.drain(0..excess);
        }
    }
}

/// Sync raw Bevy keyboard/mouse state into `HorizonInputState` (`starforge-input`) every frame.
fn horizon_input_sync_system(
    keys: Res<ButtonInput<KeyCode>>,
    mouse: Res<ButtonInput<MouseButton>>,
    motion: Res<AccumulatedMouseMotion>,
    gamepads: Query<&Gamepad>,
    ui: Option<Res<crate::ui::UiState>>,
    console: Option<Res<HorizonConsoleUi>>,
    mut input: ResMut<HorizonInputState>,
    mut prev_gp_lt: Local<bool>,
    mut prev_gp_jump: Local<bool>,
    mut prev_gp_sprint: Local<bool>,
) {
    input.gamepad_jump_pressed = false;
    let locked =
        ui.as_deref().is_some_and(|u| u.locked()) || console.as_deref().is_some_and(|c| c.open);
    if locked {
        input.held.clear();
        input.radial.cancel();
        input.sprint_key.is_down = false;
        input.pad_state = horizon_client_input::gamepad::PadState::default();
        input.gamepad_connected = !gamepads.is_empty();
        *prev_gp_lt = false;
        *prev_gp_jump = false;
        *prev_gp_sprint = false;
        return;
    }

    // Sync held movement & primary/secondary actions via Horizon HeldActions
    let set = |held: &mut HeldActions<PlayerAction>, act: PlayerAction, pressed: bool| {
        held.set(act, InputSource::Keyboard, pressed);
    };
    set(
        &mut input.held,
        PlayerAction::MoveForward,
        keys.pressed(KeyCode::KeyW),
    );
    set(
        &mut input.held,
        PlayerAction::MoveBack,
        keys.pressed(KeyCode::KeyS),
    );
    set(
        &mut input.held,
        PlayerAction::MoveLeft,
        keys.pressed(KeyCode::KeyA),
    );
    set(
        &mut input.held,
        PlayerAction::MoveRight,
        keys.pressed(KeyCode::KeyD),
    );
    set(
        &mut input.held,
        PlayerAction::Jump,
        keys.pressed(KeyCode::Space),
    );
    let shift_pressed = keys.pressed(KeyCode::ShiftLeft) || keys.pressed(KeyCode::ShiftRight);
    set(&mut input.held, PlayerAction::Sprint, shift_pressed);
    let toggle_mode = input.sprint_toggle_mode;
    if keys.just_pressed(KeyCode::ShiftLeft) || keys.just_pressed(KeyCode::ShiftRight) {
        input.sprint_key.key(
            horizon_client_input::keymapping::KeyAction::Press,
            false,
            toggle_mode,
        );
        let _ = input.sprint_key.consume_click();
    } else if (keys.just_released(KeyCode::ShiftLeft) || keys.just_released(KeyCode::ShiftRight))
        && !shift_pressed
    {
        input.sprint_key.key(
            horizon_client_input::keymapping::KeyAction::Release,
            false,
            toggle_mode,
        );
    }
    set(
        &mut input.held,
        PlayerAction::Sneak,
        keys.pressed(KeyCode::ControlLeft) || keys.pressed(KeyCode::ControlRight),
    );
    input.held.set(
        PlayerAction::PrimaryMine,
        InputSource::Mouse,
        mouse.pressed(MouseButton::Left),
    );
    input.held.set(
        PlayerAction::SecondaryPlace,
        InputSource::Mouse,
        mouse.pressed(MouseButton::Right),
    );

    // Standard PC Gamepad sync via `horizon-client-input::gamepad::PadState` (backend-free, zero DualSense)
    if let Some(gp) = gamepads.iter().next() {
        use horizon_client_input::gamepad::{Button as PadBtn, PadState};
        input.gamepad_connected = true;
        let dz = input
            .gamepad_deadzone
            .clamp(0.05, horizon_client_input::gamepad::DEADZONE_MAX);
        let finite_clamp =
            |v: f32, lo: f32, hi: f32| if v.is_finite() { v.clamp(lo, hi) } else { 0.0 };
        let lx = finite_clamp(gp.get(GamepadAxis::LeftStickX).unwrap_or(0.0), -1.0, 1.0);
        let ly = finite_clamp(gp.get(GamepadAxis::LeftStickY).unwrap_or(0.0), -1.0, 1.0);
        let rx = finite_clamp(gp.get(GamepadAxis::RightStickX).unwrap_or(0.0), -1.0, 1.0);
        let ry = finite_clamp(gp.get(GamepadAxis::RightStickY).unwrap_or(0.0), -1.0, 1.0);
        let lt = finite_clamp(gp.get(GamepadButton::LeftTrigger2).unwrap_or(0.0), 0.0, 1.0);
        let rt = finite_clamp(
            gp.get(GamepadButton::RightTrigger2).unwrap_or(0.0),
            0.0,
            1.0,
        );
        let mut pad = PadState {
            left: [lx, ly],
            right: [rx, ry],
            triggers: [lt, rt],
            ..default()
        };
        pad.set(PadBtn::South, gp.pressed(GamepadButton::South));
        pad.set(PadBtn::East, gp.pressed(GamepadButton::East));
        pad.set(PadBtn::LeftStick, gp.pressed(GamepadButton::LeftThumb));
        pad.set(PadBtn::LeftTrigger, lt > 0.35);
        pad.set(PadBtn::RightTrigger, rt > 0.35);
        input.pad_state = pad;

        input
            .held
            .set(PlayerAction::MoveForward, InputSource::Gamepad, ly > dz);
        input
            .held
            .set(PlayerAction::MoveBack, InputSource::Gamepad, ly < -dz);
        input
            .held
            .set(PlayerAction::MoveLeft, InputSource::Gamepad, lx < -dz);
        input
            .held
            .set(PlayerAction::MoveRight, InputSource::Gamepad, lx > dz);
        let gp_jump = gp.pressed(GamepadButton::South);
        let gp_sprint = gp.pressed(GamepadButton::LeftThumb);
        let gp_lt = lt > 0.35;
        if gp_jump && !*prev_gp_jump {
            input.gamepad_jump_pressed = true;
        }
        if gp_lt && !*prev_gp_lt {
            input.place_clicks.press();
        }
        if gp_sprint && !*prev_gp_sprint {
            input.sprint_key.key(
                horizon_client_input::keymapping::KeyAction::Press,
                false,
                toggle_mode,
            );
            let _ = input.sprint_key.consume_click();
        } else if !gp_sprint && *prev_gp_sprint && !shift_pressed {
            input.sprint_key.key(
                horizon_client_input::keymapping::KeyAction::Release,
                false,
                toggle_mode,
            );
        }
        *prev_gp_jump = gp_jump;
        *prev_gp_sprint = gp_sprint;
        *prev_gp_lt = gp_lt;

        input
            .held
            .set(PlayerAction::Jump, InputSource::Gamepad, gp_jump);
        input
            .held
            .set(PlayerAction::Sprint, InputSource::Gamepad, gp_sprint);
        input.held.set(
            PlayerAction::Sneak,
            InputSource::Gamepad,
            gp.pressed(GamepadButton::East),
        );
        input
            .held
            .set(PlayerAction::PrimaryMine, InputSource::Gamepad, rt > 0.35);
        input
            .held
            .set(PlayerAction::SecondaryPlace, InputSource::Gamepad, gp_lt);
    } else if input.gamepad_connected {
        input.gamepad_connected = false;
        *prev_gp_jump = false;
        *prev_gp_sprint = false;
        *prev_gp_lt = false;
        input.pad_state = horizon_client_input::gamepad::PadState::default();
        for act in [
            PlayerAction::MoveForward,
            PlayerAction::MoveBack,
            PlayerAction::MoveLeft,
            PlayerAction::MoveRight,
            PlayerAction::Jump,
            PlayerAction::Sprint,
            PlayerAction::Sneak,
            PlayerAction::PrimaryMine,
            PlayerAction::SecondaryPlace,
        ] {
            input.held.set(act, InputSource::Gamepad, false);
        }
    }

    // Bounded click queues
    if mouse.just_pressed(MouseButton::Left) {
        input.clicks.press();
    }
    if mouse.just_pressed(MouseButton::Right) {
        input.place_clicks.press();
    }

    // Bounded hotbar digit queue (Digit0 -> 9 (laser), Digit1..9 -> 0..8)
    let digits = [
        (KeyCode::Digit0, 9u8),
        (KeyCode::Digit1, 0),
        (KeyCode::Digit2, 1),
        (KeyCode::Digit3, 2),
        (KeyCode::Digit4, 3),
        (KeyCode::Digit5, 4),
        (KeyCode::Digit6, 5),
        (KeyCode::Digit7, 6),
        (KeyCode::Digit8, 7),
        (KeyCode::Digit9, 8),
    ];
    for (k, slot) in digits {
        if keys.just_pressed(k) {
            input.hotbar.push(slot as usize);
        }
    }

    // 8-slot Quick-Action Radial Wheel (Hold Middle Mouse Button; Q stays Exosuit Dash)
    let now = Instant::now();
    if mouse.just_pressed(MouseButton::Middle) {
        input.radial.open_now(now);
    }
    if input.radial.open {
        let d = motion.delta;
        if d.length_squared() > 0.0 {
            input.radial.feed_motion(d.x, d.y, now);
        }
        if (mouse.just_released(MouseButton::Middle) || !mouse.pressed(MouseButton::Middle))
            && let Some(act) = input.radial.commit(now)
        {
            input.pending_radial_action = Some(act);
        }
    }
}

/// Execute committed Quick-Action Radial Wheel actions and F8/F9 shortcuts.
#[allow(clippy::too_many_arguments)]
fn horizon_perf_tick_system(
    time: Res<Time>,
    keys: Res<ButtonInput<KeyCode>>,
    profile: Res<HorizonSystemProfile>,
    mut perf: ResMut<HorizonPerfState>,
    mut console: ResMut<HorizonConsoleUi>,
    mut input: ResMut<HorizonInputState>,
    mut narrator: ResMut<ExosuitNarratorState>,
    mut ui_state: Option<ResMut<crate::ui::UiState>>,
    mut cam_mode: Option<ResMut<crate::player::PlayerCameraMode>>,
    mut players: Query<&mut crate::player::Player>,
) {
    let dt = time.delta();
    if dt > Duration::ZERO {
        perf.record_frame(dt.as_secs_f32());
        // Periodic WAL flush every ~600 active frames
        if perf.total_frames > 0 && perf.total_frames.is_multiple_of(600) {
            crate::inventory::flush_provenance(Flush::Periodic);
        }
    }
    if keys.just_pressed(KeyCode::F8) {
        console.open = !console.open;
    }
    if !console.open && keys.just_pressed(KeyCode::F9) {
        match perf.export_hzperf(&profile) {
            Ok(path) => {
                let msg = format!("[Horizon .hzperf] 已导出: {path}");
                console.push_history(msg.clone());
                narrator.announce("Performance capture exported");
                if let Ok(mut p) = players.single_mut() {
                    p.toast(msg);
                }
            }
            Err(e) => {
                console.push_history(format!("[Horizon .hzperf] 导出失败: {e}"));
            }
        }
    }

    // Exosuit AI Voice Narrator critical suit alerts (rate-limited every 25s)
    if narrator.enabled
        && let Ok(p) = players.single()
    {
        let now = perf.elapsed_secs;
        if !p.dead
            && p.stats.hp > 0.0
            && p.stats.hp < p.stat_max("hp") * 0.35
            && now - narrator.last_hp_alert_at > 25.0
        {
            narrator.last_hp_alert_at = now;
            narrator.announce("Warning: exosuit integrity critical");
        }
        if !p.dead
            && p.stats.o2 > 0.0
            && p.stats.o2 < 20.0
            && now - narrator.last_o2_alert_at > 25.0
        {
            narrator.last_o2_alert_at = now;
            narrator.announce("Warning: oxygen reserves low");
        }
    }

    // Dispatch any committed Radial Wheel action
    if let Some(action) = input.pending_radial_action.take() {
        match action {
            QuickAction::SmoothCamera => {
                input.smooth_camera = !input.smooth_camera;
                let msg = if input.smooth_camera {
                    "Horizon 平滑电影视角：开启"
                } else {
                    "Horizon 平滑电影视角：关闭"
                };
                narrator.announce(if input.smooth_camera {
                    "Smooth camera enabled"
                } else {
                    "Smooth camera disabled"
                });
                if let Ok(mut p) = players.single_mut() {
                    p.toast(msg);
                }
            }
            QuickAction::TogglePerspective => {
                if let Some(cm) = cam_mode.as_deref_mut() {
                    cm.third_person = !cm.third_person;
                    cm.smoothed = false;
                    if let Ok(mut p) = players.single_mut() {
                        p.toast(if cm.third_person {
                            "第三人称视角"
                        } else {
                            "第一人称视角"
                        });
                    }
                }
            }
            QuickAction::PhotoMode => {
                if let Some(u) = ui_state.as_deref_mut() {
                    u.panel = if u.panel == crate::ui::Panel::Photo {
                        crate::ui::Panel::None
                    } else {
                        crate::ui::Panel::Photo
                    };
                }
            }
            QuickAction::Codex => {
                if let Some(u) = ui_state.as_deref_mut() {
                    u.panel = if u.panel == crate::ui::Panel::Codex {
                        crate::ui::Panel::None
                    } else {
                        crate::ui::Panel::Codex
                    };
                }
            }
            QuickAction::BlueprintMode => {
                if let Some(u) = ui_state.as_deref_mut() {
                    u.panel = if u.panel == crate::ui::Panel::Tech {
                        crate::ui::Panel::None
                    } else {
                        crate::ui::Panel::Tech
                    };
                }
            }
            QuickAction::NarratorToggle => {
                let next = !narrator.enabled;
                narrator.set_enabled(next);
                if let Ok(mut p) = players.single_mut() {
                    p.toast(if next {
                        "外骨骼 AI 语音播报：开启"
                    } else {
                        "外骨骼 AI 语音播报：关闭"
                    });
                }
            }
            QuickAction::HorizonConsole => {
                console.open = !console.open;
            }
            QuickAction::ExportHzperf => match perf.export_hzperf(&profile) {
                Ok(path) => {
                    let msg = format!("[Horizon .hzperf] 已导出: {path}");
                    console.push_history(msg.clone());
                    narrator.announce("Performance capture exported");
                    if let Ok(mut p) = players.single_mut() {
                        p.toast(msg);
                    }
                }
                Err(e) => {
                    console.push_history(format!("[Horizon .hzperf] 导出失败: {e}"));
                }
            },
        }
    }
}

/// Creative `horizon-polytone` adapter: modulates camera `DistanceFog` color & falloff
/// when the player's eye is submerged in alien water or lava.
fn polytone_fluid_fog_system(
    world: Option<Res<crate::world::World>>,
    player: Query<&crate::player::Player>,
    mut palette: ResMut<PlanetPolytonePalette>,
    optifine: Res<crate::horizon_rpg::OptifineVisualPack>,
    mode: Option<Res<crate::space::FlightMode>>,
    mut clear_color: Option<ResMut<ClearColor>>,
    mut fog_q: Query<&mut DistanceFog, With<Camera3d>>,
) {
    let Some(world) = world else {
        return;
    };
    let biome = world.biome();
    if palette.biome_key != biome.key {
        *palette = PlanetPolytonePalette::for_biome(biome.key, biome.water_tint, biome.lava);
    }
    let Ok(p) = player.single() else {
        return;
    };
    let eye = p.eye();
    if !world.in_water(eye.x.floor() as i32, f64::from(eye.y), eye.z.floor() as i32) {
        palette.submerged_fluid = None;
        // Apply optional OptiFine color.properties atmospheric fog tint on volcanic/alien worlds (ground only)
        if mode.as_deref().is_none_or(|m| m.ground_scene()) {
            let override_rgb = match biome.key {
                "volcanic" | "ash" => optifine.colors.fog_nether,
                "alien" | "void" | "crystal" => optifine.colors.fog_end,
                _ => None,
            };
            if let Some(rgb) = override_rgb {
                let r = ((rgb >> 16) & 0xFF) as f32 / 255.0;
                let g = ((rgb >> 8) & 0xFF) as f32 / 255.0;
                let b = (rgb & 0xFF) as f32 / 255.0;
                for mut fog in &mut fog_q {
                    fog.color = Color::srgb(r, g, b);
                }
            }
        }
        if mode.as_deref().is_none_or(|m| m.ground_scene())
            && matches!(biome.key, "alien" | "void" | "crystal")
            && let (Some(rgb), Some(cc)) = (optifine.colors.sky_end, clear_color.as_deref_mut())
        {
            let target = Color::srgb(
                ((rgb >> 16) & 0xFF) as f32 / 255.0,
                ((rgb >> 8) & 0xFF) as f32 / 255.0,
                (rgb & 0xFF) as f32 / 255.0,
            )
            .to_srgba();
            let cur = cc.0.to_srgba();
            // Blend 35% OptiFine sky_end tint onto daynight ClearColor so night & altitude fade stay intact
            cc.0 = Color::srgb(
                cur.red * 0.65 + target.red * 0.35,
                cur.green * 0.65 + target.green * 0.35,
                cur.blue * 0.65 + target.blue * 0.35,
            );
        }
        return;
    }
    let active_fog = if biome.lava {
        palette.submerged_fluid = Some("lava");
        palette.fluid_fogs.lava.or(palette.fluid_fogs.water)
    } else {
        palette.submerged_fluid = Some("water");
        palette.fluid_fogs.water
    };
    if let Some(ff) = active_fog {
        let rgb = ff.color.unwrap_or(biome.water_tint);
        let r = ((rgb >> 16) & 0xFF) as f32 / 255.0;
        let g = ((rgb >> 8) & 0xFF) as f32 / 255.0;
        let b = (rgb & 0xFF) as f32 / 255.0;
        let end = (38.0 * ff.radius).clamp(8.0, 96.0);
        let start = (2.0 / ff.fade.max(0.25)).clamp(0.5, end * 0.4);
        for mut fog in &mut fog_q {
            fog.color = Color::srgb(r, g, b);
            fog.falloff = FogFalloff::Linear { start, end };
        }
    }
}

#[derive(bevy::ecs::system::SystemParam)]
struct HorizonConsoleExtra<'w> {
    hud: ResMut<'w, crate::horizon_hud::ExosuitHudState>,
    discord: ResMut<'w, crate::horizon_hud::DiscordPresenceState>,
    emotes: ResMut<'w, crate::horizon_hud::ExosuitEmoteState>,
    attrs: Res<'w, crate::horizon_rpg::ExosuitAttributes>,
    optifine: Res<'w, crate::horizon_rpg::OptifineVisualPack>,
    mod_reg: Res<'w, StarforgeModRegistry>,
    rules: ResMut<'w, crate::horizon_gameplay::StarforgeGameRules>,
    scoreboard: ResMut<'w, crate::horizon_gameplay::StarforgeScoreboardState>,
    server_props: ResMut<'w, crate::horizon_ops::StarforgeServerProps>,
    telemetry: ResMut<'w, crate::horizon_security::StarforgeTelemetryState>,
}

/// Render the F8 Horizon Telemetry & Command Console AND the 8-slot Quick-Action Radial Wheel.
#[allow(clippy::too_many_arguments)]
fn horizon_console_ui_system(
    mut contexts: EguiContexts,
    profile: Res<HorizonSystemProfile>,
    mut perf: ResMut<HorizonPerfState>,
    guards: Res<HorizonRuntimeGuards>,
    cmd_bus: Res<HorizonCommandBus>,
    mut console: ResMut<HorizonConsoleUi>,
    mut input: ResMut<HorizonInputState>,
    mut narrator: ResMut<ExosuitNarratorState>,
    chunk_tasks: Option<Res<crate::world::ChunkTaskQueue>>,
    palette: Res<PlanetPolytonePalette>,
    extra: HorizonConsoleExtra,
) {
    let HorizonConsoleExtra {
        mut hud,
        mut discord,
        mut emotes,
        attrs,
        optifine,
        mod_reg,
        mut rules,
        mut scoreboard,
        mut server_props,
        mut telemetry,
    } = extra;
    let Ok(ctx) = contexts.ctx_mut() else {
        return;
    };

    // 1. 8-Slot Quick-Action Radial Wheel Overlay (Hold Middle Mouse Button)
    let now = Instant::now();
    if input.radial.should_draw(now) {
        let screen = ctx.content_rect();
        let center = screen.center();
        let radius = input.radial.radius_px;
        let painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::new("horizon_radial_wheel"),
        ));

        let theme = horizon_theme::DARK;
        let rgb_u32 = |c: u32, a: u8| {
            egui::Color32::from_rgba_unmultiplied(
                ((c >> 16) & 0xFF) as u8,
                ((c >> 8) & 0xFF) as u8,
                (c & 0xFF) as u8,
                a,
            )
        };
        let bg = rgb_u32(theme.surface, 224);
        let accent = rgb_u32(theme.accent, 255);
        let border = rgb_u32(theme.rule, 255);
        let text_col = rgb_u32(theme.ink, 255);

        painter.circle_filled(center, radius + 24.0, bg);
        painter.circle_stroke(center, radius + 24.0, egui::Stroke::new(2.0, border));
        painter.circle_stroke(center, 28.0, egui::Stroke::new(1.5, border));

        let wedge = std::f32::consts::TAU / (QuickAction::ALL.len() as f32);
        for (idx, action) in QuickAction::ALL.iter().enumerate() {
            let angle = (idx as f32) * wedge;
            let pos = center
                + egui::vec2(
                    angle.sin() * (radius * 0.72),
                    -angle.cos() * (radius * 0.72),
                );
            let selected = input.radial.selected == Some(idx);
            let pill_col = if selected {
                accent
            } else {
                egui::Color32::from_black_alpha(120)
            };
            let rect = egui::Rect::from_center_size(pos, egui::vec2(84.0, 26.0));
            painter.rect_filled(rect, 6.0, pill_col);
            painter.rect_stroke(
                rect,
                6.0,
                egui::Stroke::new(
                    if selected { 2.0 } else { 1.0 },
                    if selected { text_col } else { border },
                ),
                egui::StrokeKind::Inside,
            );
            painter.text(
                pos,
                egui::Align2::CENTER_CENTER,
                action.label(),
                egui::FontId::proportional(12.0),
                text_col,
            );
        }

        // Pointer nub showing current flick offset
        let nub = center + egui::vec2(input.radial.offset[0] * 0.6, input.radial.offset[1] * 0.6);
        painter.line_segment([center, nub], egui::Stroke::new(2.0, accent));
        painter.circle_filled(nub, 5.0, accent);
    }

    // 2. F8 Telemetry & Command Console
    if !console.open {
        return;
    }

    let (wal_active, stacks, mint_tx, transfer_tx, destroy_tx, alerts) =
        crate::inventory::provenance_stats();
    let (async_gen, async_mesh, in_flight) = chunk_tasks
        .as_deref()
        .map(|q| {
            (
                q.completed_async_gen,
                q.completed_async_mesh,
                q.in_flight_total(),
            )
        })
        .unwrap_or((0, 0, 0));

    egui::Window::new("Horizon Engine Telemetry & Console [F8]")
        .resizable(true)
        .default_width(480.0)
        .show(ctx, |ui| {
            ui.label(format!(
                "SIMD: {} ({}x f32) | CPUs: {} (JobPool: {}) | Power: {}",
                profile.simd_name,
                profile.simd_f32_lanes,
                profile.logical_cpus,
                profile.job_pool_threads,
                profile.power_source
            ));
            ui.label(format!(
                "Frame: {:.2} ms | SlowFrames (>33ms): {} | DynRes Target (advisory): {}%",
                perf.last_frame_ms,
                perf.slow_frame_count,
                perf.current_scale_percent()
            ));
            ui.label(format!(
                "AsyncChunks: gen={} mesh={} in_flight={} | FrustumPriority (LOD): {}",
                async_gen,
                async_mesh,
                in_flight,
                if guards.last_frustum.is_some() {
                    "Active"
                } else {
                    "Idle"
                }
            ));
            ui.label(format!(
                "WAL Ledger: {} | StackIds={} (mint={} xfer={} del={} alerts={})",
                if wal_active { "Live WAL" } else { "Memory" },
                stacks,
                mint_tx,
                transfer_tx,
                destroy_tx,
                alerts
            ));
            ui.label(format!(
                "Polytone: biome={} submerged={} | SmoothCam={} | Narrator={}",
                palette.biome_key,
                palette.submerged_fluid.unwrap_or("none"),
                if input.smooth_camera { "ON" } else { "OFF" },
                if narrator.enabled { "ON" } else { "OFF" }
            ));
            ui.label(format!(
                "Exosuit: {} | HUD[F7]={} | Discord={} | Emote={}",
                attrs.summary_line(),
                if hud.visible { "ON" } else { "OFF" },
                if discord.enabled { "ON" } else { "OFF" },
                emotes.active_name.as_deref().unwrap_or("none")
            ));
            ui.label(format!(
                "ModReg: blocks={} items={} effects={} cap_gens={} hooks={} | OptiFine={}",
                mod_reg.requests.blocks.entries.len(),
                mod_reg.requests.items.entries.len(),
                mod_reg.requests.effects.entries.len(),
                mod_reg.capability_generations.len(),
                mod_reg.active_hooks(),
                if optifine.loaded_overrides > 0 { "Loaded" } else { "Default" }
            ));
            ui.horizontal(|ui| {
                if ui.button("Export .hzperf [F9]").clicked() {
                    match perf.export_hzperf(&profile) {
                        Ok(p) => {
                            console.push_history(format!("[.hzperf] exported: {p}"));
                            narrator.announce("Performance capture exported");
                        }
                        Err(e) => console.push_history(format!("[.hzperf] error: {e}")),
                    }
                }
                if ui.button("Run /bench").clicked() {
                    let res = run_starforge_microbench(&profile);
                    console.push_history(res);
                    narrator.announce("Benchmark complete");
                }
                if ui
                    .button(if input.smooth_camera {
                        "SmoothCam: ON"
                    } else {
                        "SmoothCam: OFF"
                    })
                    .clicked()
                {
                    input.smooth_camera = !input.smooth_camera;
                }
                if ui
                    .button(if narrator.enabled {
                        "Narrator: ON"
                    } else {
                        "Narrator: OFF"
                    })
                    .clicked()
                {
                    let next = !narrator.enabled;
                    narrator.set_enabled(next);
                }
                if ui
                    .button(if hud.visible { "HUD [F7]: ON" } else { "HUD [F7]: OFF" })
                    .clicked()
                {
                    hud.visible = !hud.visible;
                }
                if ui
                    .button(if discord.enabled { "Discord: ON" } else { "Discord: OFF" })
                    .clicked()
                {
                    discord.toggle();
                }
                if ui
                    .button(if scoreboard.visible { "Scoreboard: ON" } else { "Scoreboard: OFF" })
                    .clicked()
                {
                    scoreboard.visible = !scoreboard.visible;
                }
                if ui
                    .button(if input.sprint_toggle_mode { "ToggleSprint: ON" } else { "ToggleSprint: OFF" })
                    .clicked()
                {
                    input.sprint_toggle_mode = !input.sprint_toggle_mode;
                    input.sprint_key.is_down = false;
                }
            });
            ui.separator();
            ui.label("Commands: /perf, /simd, /antidupe, /narrator, /hzperf, /hzperf_inspect, /bench, /mcp, /mods, /effects, /emote, /hud, /discord, /gamerule, /scoreboard, /prop, /toggle_sprint, /gamepad, /telemetry, /verify_mods, /verify_release, /pack_inspect");
            ui.horizontal(|ui| {
                let resp = ui.text_edit_singleline(&mut console.input);
                let run = ui.button("Run").clicked()
                    || (resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)));
                if run && !console.input.trim().is_empty() {
                    let line = console.input.trim().to_string();
                    let mut cctx = StarforgeCmdContext {
                        simd_name: profile.simd_name.to_string(),
                        simd_f32_lanes: profile.simd_f32_lanes,
                        logical_cpus: profile.logical_cpus,
                        job_pool_threads: profile.job_pool_threads,
                        power_source: profile.power_source.to_string(),
                        last_frame_ms: perf.last_frame_ms,
                        dynres_scale_percent: perf.current_scale_percent(),
                        slow_frame_count: perf.slow_frame_count,
                        wal_active,
                        minted_stacks: stacks,
                        mint_tx,
                        transfer_tx,
                        destroy_tx,
                        provenance_alerts: alerts,
                        async_gen_done: async_gen,
                        async_mesh_done: async_mesh,
                        async_in_flight: in_flight,
                        smooth_camera: input.smooth_camera,
                        narrator_enabled: narrator.enabled,
                        toggle_narrator: false,
                        request_export_hzperf: false,
                        mod_blocks: mod_reg.requests.blocks.entries.len(),
                        mod_items: mod_reg.requests.items.entries.len(),
                        mod_effects: mod_reg.requests.effects.entries.len(),
                        mod_cap_gens: mod_reg.capability_generations.len(),
                        mod_hooks_active: mod_reg.active_hooks(),
                        effects_summary: attrs.summary_line(),
                        optifine_loaded: optifine.loaded_overrides > 0,
                        optifine_colors: optifine.loaded_overrides,
                        hud_visible: hud.visible,
                        discord_enabled: discord.enabled,
                        active_emote: emotes.active_name.clone(),
                        toggle_hud: false,
                        toggle_discord: false,
                        request_emote: None,
                        gamerules_summary: rules.summary_line(),
                        scoreboard_visible: scoreboard.visible,
                        toggle_scoreboard: false,
                        request_gamerule: None,
                        server_props_summary: server_props.summary_line(),
                        request_prop: None,
                        request_inspect_hzperf: None,
                        sprint_toggle_mode: input.sprint_toggle_mode,
                        toggle_sprint_mode: false,
                        gamepad_connected: input.gamepad_connected,
                        gamepad_deadzone: input.gamepad_deadzone,
                        set_gamepad_deadzone: None,
                        telemetry_summary: telemetry.summary_line(),
                        request_telemetry_opt_in: None,
                    };
                    console.push_history(format!("> {line}"));
                    let out = match cmd_bus.dispatcher.dispatch(&mut cctx, &line, true) {
                        Ok(msg) => msg,
                        Err(e) => format!("Error: {e}"),
                    };
                    let mut handled_sync = false;
                    if cctx.toggle_narrator {
                        let next = !narrator.enabled;
                        narrator.set_enabled(next);
                    }
                    if cctx.request_export_hzperf {
                        handled_sync = true;
                        match perf.export_hzperf(&profile) {
                            Ok(p) => console.push_history(format!("[.hzperf] exported: {p}")),
                            Err(e) => console.push_history(format!("[.hzperf] error: {e}")),
                        }
                    }
                    if cctx.toggle_hud {
                        hud.visible = !hud.visible;
                    }
                    if cctx.toggle_discord {
                        discord.toggle();
                    }
                    if let Some(em_name) = cctx.request_emote {
                        handled_sync = true;
                        match emotes.play(&em_name) {
                            Ok(msg) => console.push_history(format!("[Emote] {msg}")),
                            Err(e) => console.push_history(format!("[Emote] {e}")),
                        }
                    }
                    if cctx.toggle_scoreboard {
                        scoreboard.visible = !scoreboard.visible;
                    }
                    if let Some((rule, val)) = cctx.request_gamerule {
                        handled_sync = true;
                        match val {
                            Some(v) => match rules.set_rule(&rule, &v) {
                                Ok(msg) => console.push_history(format!("[GameRule] {msg}")),
                                Err(e) => console.push_history(format!("[GameRule] {e}")),
                            },
                            None => match rules.get_display(&rule) {
                                Some(msg) => console.push_history(format!("[GameRule] {msg}")),
                                None => console.push_history(format!("[GameRule] unknown rule '{rule}'")),
                            },
                        }
                    }
                    if let Some((key, val)) = cctx.request_prop {
                        handled_sync = true;
                        match val {
                            Some(v) => match server_props.set_and_save(&key, &v) {
                                Ok(msg) => console.push_history(format!("[Prop] {msg}")),
                                Err(e) => console.push_history(format!("[Prop] error: {e}")),
                            },
                            None => match server_props.get(&key) {
                                Some(v) => console.push_history(format!("[Prop] {key}={v}")),
                                None => console.push_history(format!("[Prop] key '{key}' not set")),
                            },
                        }
                    }
                    if let Some(path_arg) = cctx.request_inspect_hzperf {
                        handled_sync = true;
                        match crate::horizon_ops::inspect_hzperf_capture(&path_arg) {
                            Ok(msg) => console.push_history(format!("[PerfInspect] {msg}")),
                            Err(e) => console.push_history(format!("[PerfInspect] {e}")),
                        }
                    }
                    if let Some(dz) = cctx.set_gamepad_deadzone {
                        input.gamepad_deadzone = dz;
                    }
                    if cctx.toggle_sprint_mode {
                        input.sprint_toggle_mode = !input.sprint_toggle_mode;
                        input.sprint_key.is_down = false;
                    }
                    if let Some(opt_in) = cctx.request_telemetry_opt_in {
                        handled_sync = true;
                        match telemetry.set_opt_in(opt_in) {
                            Ok(msg) => console.push_history(format!("[Telemetry] {msg}")),
                            Err(e) => console.push_history(format!("[Telemetry] {e}")),
                        }
                    }
                    if !handled_sync {
                        console.push_history(out);
                    }
                    if console.history.len() > 28 {
                        let excess = console.history.len() - 28;
                        console.history.drain(0..excess);
                    }
                    console.input.clear();
                }
            });
            for entry in &console.history {
                ui.monospace(entry);
            }
        });
}

pub struct HorizonBridgePlugin;

impl Plugin for HorizonBridgePlugin {
    fn build(&self, app: &mut App) {
        horizon_antidupe::install();
        let wal_active = crate::inventory::init_provenance_wal();
        horizon_hooks::engine::seal();
        let profile = HorizonSystemProfile::default();
        let guards = HorizonRuntimeGuards {
            hooks_sealed: true,
            wal_active,
            ..default()
        };
        info!(
            "Horizon Bridge (PC Wave 8) initialized: SIMD={} ({}x f32), CPUs={} (JobPool={}), power={} (limited={}), WAL={}",
            profile.simd_name,
            profile.simd_f32_lanes,
            profile.logical_cpus,
            profile.job_pool_threads,
            profile.power_source,
            profile.power_limited,
            wal_active
        );
        app.insert_resource(profile)
            .insert_resource(guards)
            .init_resource::<HorizonPerfState>()
            .init_resource::<HorizonInputState>()
            .init_resource::<ExosuitNarratorState>()
            .init_resource::<PlanetPolytonePalette>()
            .init_resource::<StarforgeModRegistry>()
            .init_resource::<crate::horizon_rpg::ExosuitAttributes>()
            .init_resource::<crate::horizon_rpg::OptifineVisualPack>()
            .init_resource::<crate::horizon_hud::ExosuitHudState>()
            .init_resource::<crate::horizon_hud::DiscordPresenceState>()
            .init_resource::<crate::horizon_hud::ExosuitEmoteState>()
            .init_resource::<crate::horizon_gameplay::StarforgeGameRules>()
            .init_resource::<crate::horizon_gameplay::StarforgeBossBarState>()
            .init_resource::<crate::horizon_gameplay::StarforgeScoreboardState>()
            .init_resource::<crate::horizon_ops::StarforgeServerProps>()
            .init_resource::<crate::horizon_security::StarforgeTelemetryState>()
            .init_resource::<HorizonCommandBus>()
            .init_resource::<HorizonConsoleUi>()
            .add_systems(
                OnExit(crate::schedule::GameState::Playing),
                |mut attrs: ResMut<crate::horizon_rpg::ExosuitAttributes>,
                 mut guards: ResMut<HorizonRuntimeGuards>,
                 mut console: ResMut<HorizonConsoleUi>| {
                    attrs.clear_effects();
                    guards.last_frustum = None;
                    console.open = false;
                },
            )
            .add_systems(
                PreUpdate,
                horizon_input_sync_system
                    .after(bevy::input::InputSystems)
                    .run_if(in_state(crate::schedule::GameState::Playing)),
            )
            .add_systems(
                Update,
                (
                    horizon_perf_tick_system.before(crate::schedule::GameSet::GroundPlayer),
                    polytone_fluid_fog_system.after(crate::schedule::GameSet::CommonWeather),
                    crate::horizon_gameplay::horizon_gameplay_tick_system
                        .after(crate::schedule::GameSet::CommonWeather)
                        .before(crate::horizon_rpg::exosuit_attributes_tick_system),
                    crate::horizon_rpg::exosuit_attributes_tick_system
                        .before(crate::schedule::GameSet::GroundPlayer),
                    crate::horizon_hud::horizon_hud_tick_system,
                    crate::horizon_hud::exosuit_emote_pose_system
                        // Keep updating existing rigs even after leaving third person.
                        .run_if(|camera: Option<Res<crate::player::PlayerCameraMode>>,
                                 rigs: Query<(), With<crate::horizon_hud::LocalEmoteTarget>>| {
                            camera.is_some_and(|mode| mode.third_person) || !rigs.is_empty()
                        })
                        .after(crate::schedule::GameSet::CommonNpc),
                )
                    .run_if(in_state(crate::schedule::GameState::Playing)),
            )
            .add_systems(
                Update,
                (
                    horizon_console_ui_system,
                    crate::horizon_hud::exosuit_hud_render_system,
                    crate::horizon_gameplay::horizon_gameplay_ui_system,
                )
                    .after(crate::schedule::GameSet::HudMain)
                    .before(crate::schedule::GameSet::UiEndPass)
                    .run_if(in_state(crate::schedule::GameState::Playing)),
            );
    }
}
