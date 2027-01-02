//! A06 application assembly: the single entry point that parses launch
//! options, bootstraps the asset roots and registers every plugin exactly once.
//!
//! `main.rs` is reduced to `fn main() { app::run() }`. `GameSet` ordering stays
//! owned by [`crate::schedule::configure`] (called from [`GameFlowPlugin`]);
//! this module only decides *which* plugins are added and in what order, so a
//! future tool or test can reuse the same pipeline instead of re-reading
//! `std::env::args()` or duplicating registration.
//!
//! See `docs/art-overhaul/05-EXECUTION-BACKLOG.md` (A06) and
//! `docs/art-overhaul/00-BASELINE-AND-ARCHITECTURE.md` (0.3/0.7).

use std::path::{Path, PathBuf};

use bevy::camera::{Exposure, Hdr, ImageRenderTarget, RenderTarget};
use bevy::core_pipeline::prepass::DepthPrepass;
use bevy::light::{AtmosphereEnvironmentMapLight, DirectionalLightShadowMap};
use bevy::pbr::{
    AtmosphereMode, AtmosphereSettings, ContactShadows, DistanceFog, FogFalloff,
    ScreenSpaceAmbientOcclusion,
};
use bevy::post_process::bloom::{Bloom, BloomPrefilter};
use bevy::prelude::*;
use bevy::render::view::Tonemapping;
use bevy::window::PresentMode;
use bevy_egui::EguiPlugin;

use crate::schedule::GameState;
use crate::visual_qa::{VisualQaConfig, VisualQaPlugin};

// ---------- Launch options ----------

/// Every CLI switch the application understands, parsed once.
///
/// Before A06 `main`, `lod.rs` and `visual_qa` each scanned
/// `std::env::args()` independently. A single parse keeps the flag surface
/// auditable and lets `--lod-log` become a normal resource instead of a lazy
/// process-wide env read inside a hot system.
#[derive(Clone, Debug, Default)]
pub struct LaunchOptions {
    pub smoke: bool,
    pub voyage: Option<String>,
    pub voyage_walk: bool,
    pub capture_tour: Option<PathBuf>,
    pub capture_descent: Option<PathBuf>,
    pub crew_check: Option<PathBuf>,
    pub play: bool,
    pub clouds_off: bool,
    pub climate_on: bool,
    pub legacy_lod: bool,
    pub simulate_low_device: bool,
    pub lod_log: bool,
    pub lod_full_ring: bool,
    pub art_audit: bool,
    pub score_preview: bool,
    /// B03 `--texture-audit`: headless mip/atlas/array audit, no window/GPU.
    pub texture_audit: bool,
    /// Headless `horizon-mcp` JSON-RPC 2.0 telemetry server over stdin/stdout.
    pub mcp_stdio: bool,
    pub terrain_overlay: bool,
    /// D01 `--render-probe <off|false-color|zebra|luminance>`; diagnostic only.
    pub render_probe: Option<String>,
    /// E01 `--cloud-debug <off|density|interval|...>`; diagnostic only.
    pub cloud_debug: Option<String>,
    pub visual_qa: Option<VisualQaConfig>,
    pub playtest: Option<crate::playtest::PlaytestConfig>,
}

impl LaunchOptions {
    pub fn parse(args: &[String]) -> Self {
        let has = |flag: &str| args.iter().any(|arg| arg == flag);
        let value_of = |flag: &str| {
            args.iter()
                .position(|arg| arg == flag)
                .and_then(|index| args.get(index + 1))
                .cloned()
        };
        Self {
            smoke: has("--smoke"),
            voyage: has("--voyage").then(|| value_of("--voyage").unwrap_or_default()),
            voyage_walk: has("--voyage-walk"),
            crew_check: value_of("--crew-check").map(PathBuf::from),
            capture_descent: value_of("--capture-descent").map(PathBuf::from),
            capture_tour: value_of("--capture-tour").map(PathBuf::from),
            play: has("--play"),
            clouds_off: has("--clouds-off"),
            climate_on: has("--climate-on"),
            legacy_lod: has("--legacy-lod"),
            simulate_low_device: has("--simulate-low-device"),
            lod_log: has("--lod-log"),
            lod_full_ring: has("--lod-full-ring"),
            art_audit: has("--art-audit"),
            score_preview: has("--score-preview"),
            texture_audit: has("--texture-audit"),
            mcp_stdio: has("--mcp-stdio"),
            terrain_overlay: has("--terrain-overlay"),
            render_probe: value_of("--render-probe"),
            cloud_debug: value_of("--cloud-debug"),
            visual_qa: VisualQaConfig::parse(args),
            playtest: crate::playtest::PlaytestConfig::parse(args),
        }
    }
}

// ---------- Asset bootstrap ----------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AssetRootSource {
    /// `assets/` beside the executable, as before A06.
    Executable,
    /// `STARFORGE_ASSET_DIR` test hook (isolated cold-install/minimal runs).
    Override,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssetRoot {
    pub path: PathBuf,
    pub source: AssetRootSource,
}

/// Resolve where `AssetPlugin` should read from. A non-empty
/// `STARFORGE_ASSET_DIR` override wins so tests and K04 cold-install checks can
/// point at an isolated tree without touching the real package.
pub fn resolve_asset_root(exe_dir: Option<&Path>, override_value: Option<&str>) -> AssetRoot {
    if let Some(value) = override_value
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        return AssetRoot {
            path: PathBuf::from(value),
            source: AssetRootSource::Override,
        };
    }
    AssetRoot {
        path: exe_dir
            .map(|dir| dir.join("assets"))
            .unwrap_or_else(|| PathBuf::from("assets")),
        source: AssetRootSource::Executable,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssetBootstrapReport {
    pub asset_root: PathBuf,
    pub copied_from_source: bool,
    pub missing_required: Vec<String>,
}

impl AssetBootstrapReport {
    pub fn has_required(&self) -> bool {
        self.missing_required.is_empty()
    }
}

/// Synchronize only live files for Cargo builds. Copying entire directories
/// also picked up obsolete asset packs, but silently skipped every WAV.
pub fn bootstrap_assets(asset_root: &Path, source_root: Option<&Path>) -> AssetBootstrapReport {
    let mut report = AssetBootstrapReport {
        asset_root: asset_root.to_owned(),
        copied_from_source: false,
        missing_required: Vec::new(),
    };
    for item in crate::art::builtin_manifest() {
        let dst = asset_root.join(&item.path);
        if let Some(src) = source_root
            && let Ok(bytes) = std::fs::read(src.join(&item.path))
            && std::fs::read(&dst).as_ref().ok() != Some(&bytes)
        {
            let result = std::fs::create_dir_all(dst.parent().unwrap())
                .and_then(|_| std::fs::write(&dst, bytes));
            match result {
                Ok(()) => report.copied_from_source = true,
                Err(err) => eprintln!("asset bootstrap: {}: {err}", dst.display()),
            }
        }
        if !dst.is_file() {
            report.missing_required.push(item.path);
        }
    }
    report
}

fn log_asset_bootstrap(report: &AssetBootstrapReport) {
    if !report.has_required() {
        warn!(
            "asset bootstrap: {} required asset(s) missing under {}: {:?}",
            report.missing_required.len(),
            report.asset_root.display(),
            report.missing_required
        );
    } else if report.copied_from_source {
        info!(
            "asset bootstrap: synchronized models, shaders and audio in {}",
            report.asset_root.display()
        );
    }
}

// ----------------- fail-safe plugin registration ----------

/// Add a plugin unless it is already registered. Bevy panics on duplicate
/// unique plugins, which makes a double registration a crash instead of a
/// visible mistake; this helper turns the A06 "重复注册系统" risk into one
/// warning and a no-op.
pub fn add_plugin_once<P: Plugin>(app: &mut App, plugin: P) {
    if app.is_plugin_added::<P>() {
        warn!(
            "plugin {} already registered; ignoring duplicate add",
            std::any::type_name::<P>()
        );
        return;
    }
    app.add_plugins(plugin);
}

// ---------- Plugin composition ----------

/// 全部游戏模块插件的装配顺序（依赖序）。
pub struct StarForgePlugins {
    settings: crate::save::Settings,
    cloud_tuning: crate::weather::CloudTuning,
    lighting_tuning: crate::daynight::LightingTuning,
}

impl StarForgePlugins {
    pub fn new(
        settings: crate::save::Settings,
        cloud_tuning: crate::weather::CloudTuning,
        lighting_tuning: crate::daynight::LightingTuning,
    ) -> Self {
        Self {
            settings,
            cloud_tuning,
            lighting_tuning,
        }
    }
}

impl PluginGroup for StarForgePlugins {
    fn build(self) -> bevy::app::PluginGroupBuilder {
        use bevy::app::PluginGroupBuilder;
        PluginGroupBuilder::start::<Self>()
            .add(crate::horizon_bridge::HorizonBridgePlugin)
            .add(crate::rng::RngPlugin)
            .add(crate::data::DataPlugin)
            .add(crate::planet_scale::PlanetScalePlugin)
            .add(crate::visual::VisualPlugin)
            .add(crate::rendering::RenderingPlugin)
            .add(crate::inventory::InventoryPlugin)
            .add(crate::save::SaveSettingsPlugin(self.settings))
            .add(crate::audio::GameAudioPlugin)
            .add(crate::music::MusicPlugin)
            .add(crate::textures::TexturePlugin)
            .add(crate::feedback::FeedbackPlugin)
            .add(crate::particles::ParticlePlugin)
            .add(crate::camera_fx::CameraFxPlugin)
            .add(crate::ui::UiPlugin)
            .add(crate::codex::CodexPlugin)
            .add(crate::achievements::AchievementsPlugin)
            .add(crate::blueprint::BlueprintPlugin)
            .add(crate::tutorial::TutorialPlugin)
            .add(crate::minimap::MinimapPlugin)
            .add(crate::photo::PhotoPlugin)
            .add(crate::screen_fx::ScreenFxPlugin)
            .add(crate::quests::QuestsPlugin)
            .add(crate::char::CharPlugin)
            .add(crate::suit::SuitPlugin)
            .add(crate::materials::MaterialsPlugin)
            .add(crate::daynight::DayNightPlugin {
                lighting: self.lighting_tuning,
            })
            .add(crate::weather::WeatherPlugin {
                cloud: self.cloud_tuning,
            })
            .add(crate::player::PlayerPlugin)
            .add(crate::creatures::CreaturesPlugin)
            .add(crate::wildlife::WildlifePlugin)
            .add(crate::factory::FactoryPlugin)
            .add(crate::machine_fx::MachineFxPlugin)
            .add(crate::station::StationPlugin)
            .add(crate::storms::StormPlugin)
            .add(crate::space::SpacePlugin)
            .add(crate::network::NetworkPlugin)
            .add(crate::lod::LodPlugin)
            .add(crate::terrain::TerrainPlugin)
            .add(crate::world::WorldPlugin)
    }
}

/// State ownership and the ordering contract live at the composition root.
pub struct GameFlowPlugin;

impl Plugin for GameFlowPlugin {
    fn build(&self, app: &mut App) {
        app.init_state::<GameState>()
            .add_systems(Startup, startup)
            .add_plugins((
                crate::flow::SessionPlugin,
                crate::flow::PlanetTransitionPlugin,
                crate::flow::PersistencePlugin,
            ));
        crate::schedule::configure(app);
        crate::voyage::install(app);
    }
}

// ---------- Application entry ----------

pub fn run() {
    install_panic_hook();
    let args: Vec<String> = std::env::args().skip(1).collect();
    // Use the game's actual path resolution even for launchers with a
    // different working directory. No window, GPU or directory creation.
    if args.iter().any(|arg| arg == "--print-saves-dir") {
        let root = crate::save::saves_dir();
        println!("{}", std::path::absolute(&root).unwrap_or(root).display());
        return;
    }
    let options = LaunchOptions::parse(&args);
    let gate_check = options.play && std::env::var("STARFORGE_GATE_CHECK").as_deref() == Ok("1");
    if gate_check && !crate::voyage::check::prepare(&options) {
        eprintln!("Gate check needs --play alone and an empty, separate STARFORGE_SAVES_DIR");
        std::process::exit(2);
    }

    let exe_dir = executable_dir();
    let asset_override = std::env::var("STARFORGE_ASSET_DIR").ok();
    let asset_root = resolve_asset_root(exe_dir.as_deref(), asset_override.as_deref());
    // B01 asset audit is filesystem-only and must not open a window or touch
    // saves/GPU state, so it runs before the app is built.
    if options.art_audit {
        let (root, source_tree) = crate::art::audit_root(
            &asset_root.path,
            asset_root.source == AssetRootSource::Override,
        );
        std::process::exit(crate::art::run_audit(&root, source_tree));
    }
    // B03 texture audit is CPU-only (atlas tiles + mips); it also runs before
    // the app so it can report on machines without a working GPU. Low-device
    // simulation lowers the reference array limits to exercise the fallback.
    if options.texture_audit {
        std::process::exit(crate::art::run_texture_audit(options.simulate_low_device));
    }
    if options.score_preview {
        if let Err(err) = crate::music::preview::render() {
            eprintln!("score preview: {err}");
            std::process::exit(2);
        }
        return;
    }
    if options.mcp_stdio {
        std::process::exit(crate::horizon_bridge::run_mcp_stdio());
    }
    // Never overwrite a packaged install or an explicit test/mod asset root.
    let source_assets = exe_dir
        .as_deref()
        .filter(|_| asset_root.source == AssetRootSource::Executable)
        .and_then(|dir| dir.parent())
        .filter(|dir| dir.ends_with("target"))
        .and_then(|target| target.parent())
        .map(|project| project.join("assets"))
        .filter(|path| path.is_dir());
    let bootstrap = bootstrap_assets(&asset_root.path, source_assets.as_deref());

    let (mut settings, settings_load_report) = crate::save::load_settings_reported();
    // Read-only visual probe overrides. They never persist to settings.json.
    if options.visual_qa.is_some() {
        // Visual QA runs the modern render path; pixel mode is a separate
        // art preset and is recorded by its own future scene set.
        settings.pixelated = false;
    }
    if gate_check {
        settings.view_dist = 3;
    }
    if options.clouds_off {
        settings.clouds = false;
    }
    if options.climate_on {
        // Read-only probe: force the climate request on even when the saved
        // settings disabled it, so capability fallbacks can be verified.
        settings.clouds = true;
        settings.weather = true;
    }
    if options.legacy_lod {
        settings.lod_mode = crate::save::LodMode::Legacy;
    }
    let cloud_tuning = crate::weather::CloudTuning::from_settings(&settings);
    let lighting_tuning = crate::daynight::LightingTuning::from_settings(&settings);

    // The unoptimized glTF / texture import path exceeds the platform's
    // default 2 MiB worker stack. Keep Bevy's 25% I/O allocation (1–4
    // workers), reserving more stack only on those asset-loading threads.
    bevy::tasks::IoTaskPool::get_or_init(|| {
        let workers = ((bevy::tasks::available_parallelism() + 2) / 4).clamp(1, 4);
        bevy::tasks::TaskPoolBuilder::new()
            .thread_name("IO Task Pool".to_string())
            .num_threads(workers)
            .stack_size(16 * 1024 * 1024)
            .build()
    });
    let mut app = App::new();
    app.insert_resource(settings_load_report)
        .insert_resource(crate::lod::LodLogging(options.lod_log))
        .insert_resource(crate::lod::FullRing(options.lod_full_ring))
        .insert_resource(ClearColor(Color::srgb(0.05, 0.07, 0.1)))
        .insert_resource(DirectionalLightShadowMap { size: 4096 })
        .add_plugins(
            DefaultPlugins
                .set(bevy::pbr::PbrPlugin {
                    use_gpu_instance_buffer_builder: false,
                    ..default()
                })
                .set(bevy::render::RenderPlugin {
                    // Never photograph a placeholder while compiling the first terrain pipeline.
                    synchronous_pipeline_compilation: options.capture_descent.is_some()
                        || std::env::var_os("STARFORGE_DRIVE_SERIES").is_some()
                        || options
                            .crew_check
                            .as_ref()
                            .is_some_and(|p| p.join("capture").exists())
                        || options.capture_tour.is_some()
                        || options.playtest.is_some(),
                    ..default()
                })
                // The game world spans hundreds of units, while Bevy's
                // spatial mixer attenuates by inverse squared distance.
                // Compress world coordinates before they reach the mixer so
                // nearby combat and wildlife sounds remain audible.
                .set(bevy::audio::AudioPlugin {
                    default_spatial_scale: bevy::audio::SpatialScale::new(0.05),
                    ..default()
                })
                .set(bevy::asset::AssetPlugin {
                    file_path: asset_root.path.to_string_lossy().into_owned(),
                    ..default()
                })
                .set(WindowPlugin {
                    primary_window: Some(Window {
                        // Avoid exposing the native white client area before Bevy presents.
                        visible: false,
                        title: "STARFORGE · 星穹熔炉".into(),
                        resolution: options
                            .playtest
                            .as_ref()
                            .map(|p| p.window_resolution())
                            .unwrap_or(if gate_check || options.crew_check.is_some() {
                                (640, 360)
                            } else {
                                (1280, 720)
                            })
                            .into(),
                        present_mode: PresentMode::AutoVsync,
                        ..default()
                    }),
                    ..default()
                }),
        );
    if options.visual_qa.is_some()
        || options.playtest.is_some()
        || options.capture_tour.is_some()
        || options.capture_descent.is_some()
        || options.crew_check.is_some()
        || options.smoke
    {
        app.insert_resource(crate::visual::FixedCapture);
    }
    let progress = RenderProgress::default();
    app.insert_resource(progress.clone())
        .add_systems(Update, show_first_frame);
    app.sub_app_mut(bevy::render::RenderApp)
        .insert_resource(progress)
        .add_systems(
            bevy::render::Render,
            record_frame.in_set(bevy::render::RenderSystems::Cleanup),
        );
    app.add_plugins(crate::mesh_shader::MeshShaderPlugin);
    // AssetPlugin's root is read during plugin build, but the summary must be
    // logged after DefaultPlugins installed the tracing subscriber.
    if asset_root.source == AssetRootSource::Override {
        warn!(
            "STARFORGE_ASSET_DIR override active: {}",
            asset_root.path.display()
        );
    }
    log_asset_bootstrap(&bootstrap);
    // D01: a diagnostic probe, never persisted to settings.json.
    if let Some(value) = options.render_probe.as_deref() {
        match crate::rendering::ProbeMode::parse(value) {
            Some(mode) => {
                app.insert_resource(crate::rendering::ProbeRequest::enabled(mode));
            }
            None => warn!(
                "--render-probe 的值 `{value}` 无效，已忽略（可选 off/false-color/zebra/luminance）"
            ),
        }
    }
    // E01: cloud-shell debug view, also diagnostic-only.
    if let Some(value) = options.cloud_debug.as_deref() {
        match crate::weather::CloudDebugMode::parse(value) {
            Some(mode) => {
                app.insert_resource(crate::weather::CloudDebug { mode });
            }
            None => warn!(
                "--cloud-debug 的值 `{value}` 无效，已忽略（可选 off/density/interval/transmittance/scattering/steps/depth/light/faces）"
            ),
        }
    }
    add_plugin_once(&mut app, EguiPlugin::default());
    app.add_plugins(StarForgePlugins::new(
        settings,
        cloud_tuning,
        lighting_tuning,
    ));
    add_plugin_once(&mut app, GameFlowPlugin);
    // A03 fallback probe: lower probed limits without touching real settings.
    if options.simulate_low_device {
        app.insert_resource(crate::visual::CapabilitySimulation::low_device());
    }
    // C01 debug overlay: read-only coverage visualization, off by default.
    if options.terrain_overlay {
        app.insert_resource(crate::terrain::TerrainOverlay(true));
    }
    // Visual QA needs its config resource before the plugin is built so the
    // plugin can stay a no-op in normal runs.
    if let Some(config) = options.visual_qa.clone() {
        app.insert_resource(crate::flow::WorldRequest {
            world_name: "visual_qa".into(),
            char_name: "visual_qa".into(),
            seed: config.seed,
            biome: config.biome.clone(),
            difficulty: crate::data::Difficulty::Creative,
            load: false,
            appearance: crate::save::Appearance::random(config.seed),
        });
        app.insert_resource(config);
    }
    add_plugin_once(&mut app, VisualQaPlugin);
    if let Some(dir) = options.capture_tour.clone() {
        if options.smoke || options.visual_qa.is_some() {
            eprintln!("Run --capture-tour separately from --smoke or --visual-qa");
            std::process::exit(2);
        }
        if let Err(err) = crate::visual_qa::tour::Tour::install(&mut app, dir) {
            eprintln!("capture-tour: {err}");
            std::process::exit(2);
        }
    }
    if options.smoke || options.play || options.capture_tour.is_some() {
        // 自动建世界进入游戏（--play 不退出，供交互验证；--smoke 额外自测退出）
        app.insert_resource(crate::flow::WorldRequest {
            world_name: "smoke".into(),
            char_name: "smoker".into(),
            seed: 4242,
            biome: "lush".into(),
            difficulty: crate::data::Difficulty::Normal,
            load: false,
            appearance: crate::save::Appearance::random(4242),
        });
    }
    if let Some(pt) = options.playtest.clone() {
        let (world_name, char_name) = match pt.mode {
            crate::playtest::PlaytestMode::Sandbox => ("sandbox_sim", "sandbox_tester"),
            crate::playtest::PlaytestMode::Playthrough => {
                ("playthrough_test", "playthrough_tester")
            }
            crate::playtest::PlaytestMode::Visual1080p => ("visual_1080p", "visual_qa"),
        };
        app.insert_resource(crate::flow::WorldRequest {
            world_name: world_name.into(),
            char_name: char_name.into(),
            seed: pt.seed,
            biome: pt.biome.clone(),
            difficulty: pt.difficulty,
            load: false,
            appearance: crate::save::Appearance::random(pt.seed),
        });
        app.insert_resource(pt);
    }
    add_plugin_once(&mut app, crate::playtest::PlaytestPlugin);
    if options.smoke {
        app.insert_resource(crate::flow::SmokeFlag { frames: 0 });
    }
    if options.play
        || options.smoke
        || options.visual_qa.is_some()
        || options.capture_tour.is_some()
        || options.playtest.is_some()
    {
        app.insert_resource(crate::player::CursorCaptureDisabled);
    }
    if std::env::args().any(|a| a == "--ecs-audit" || a == "--ecs-timeline") {
        app.add_plugins(crate::ecs_audit::EcsAuditPlugin);
    }
    if gate_check {
        crate::voyage::check::install(&mut app);
    }
    if let Some(ref dir) = options.crew_check {
        if gate_check
            || options.smoke
            || options.play
            || options.playtest.is_some()
            || options.visual_qa.is_some()
            || options.voyage.is_some()
            || options.capture_descent.is_some()
            || options.capture_tour.is_some()
        {
            eprintln!("Run --crew-check separately from other flight modes");
            std::process::exit(2);
        }
        if let Err(error) = crate::voyage::crew_check::install(&mut app, dir) {
            eprintln!("crew-check: {error}");
            std::process::exit(2);
        }
    } else if let Some(dir) = options.capture_descent.clone() {
        if options.play
            || options.smoke
            || options.voyage.is_some()
            || options.capture_tour.is_some()
            || options.visual_qa.is_some()
            || options.playtest.is_some()
        {
            eprintln!("Run --capture-descent separately from other flight or test modes");
            std::process::exit(2);
        }
        if let Err(err) = crate::voyage::capture::install(&mut app, dir) {
            eprintln!("capture-descent: {err}");
            std::process::exit(2);
        }
    } else if let Some(body) = &options.voyage {
        crate::voyage::preview(&mut app, body, options.voyage_walk);
    }
    app.run();
}

fn install_panic_hook() {
    // Silence the expected egui first-frame font bootstrap panic (caught & retried
    // by ui::egui_fonts_ready); keep printing any other panic.
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let msg = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_default();
        if msg.contains("No fonts available until first call to Context::run()") {
            return;
        }
        previous(info);
    }));
}

/// 发布版资源根目录固定在可执行文件旁，避免受启动时当前工作目录或
/// `CARGO_MANIFEST_DIR` 环境变量影响。
fn executable_dir() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(std::path::Path::to_path_buf))
}

// ---------- Startup ----------

// The spawn scene also needs the view-dependent lighting pipeline variants.
// Simulation and input remain gated on Playing.
pub(crate) fn scene_active(
    state: Res<State<crate::GameState>>,
    world: Option<Res<crate::world::World>>,
) -> bool {
    *state.get() == crate::GameState::Playing
        || (*state.get() == crate::GameState::Loading && world.is_some())
}

// One writer in the render world. The main thread never blocks on a GPU
// fence or assumes that a CPU update has already reached presentation.
#[derive(Resource, Clone, Default)]
pub(crate) struct RenderProgress(std::sync::Arc<std::sync::atomic::AtomicU64>);

impl RenderProgress {
    pub(crate) fn snapshot(&self) -> (u64, u8) {
        let value = self.0.load(std::sync::atomic::Ordering::Relaxed);
        (value >> 8, value as u8)
    }

    fn record(&self, idle: bool) {
        let (frame, quiet) = self.snapshot();
        let quiet = if idle { quiet.saturating_add(1) } else { 0 };
        self.0.store(
            ((frame + 1) << 8) | u64::from(quiet),
            std::sync::atomic::Ordering::Relaxed,
        );
    }
}

// A permanently missing optional shader can otherwise keep Loading open.
// A busy queue is allowed to finish as long as it continues making progress.
#[derive(Default)]
struct PipelineWatch {
    remaining: usize,
    unchanged: u32,
    since: Option<std::time::Instant>,
}

impl PipelineWatch {
    fn idle(&mut self, remaining: usize, now: std::time::Instant) -> bool {
        if remaining == 0 {
            self.remaining = 0;
            return true;
        }
        if remaining != self.remaining {
            self.remaining = remaining;
            self.unchanged = 0;
            self.since = Some(now);
        }
        self.unchanged = self.unchanged.saturating_add(1);
        self.unchanged >= 120
            && self
                .since
                .is_some_and(|t| now.duration_since(t).as_secs() >= 20)
    }
}

fn record_frame(
    mut watch: Local<PipelineWatch>,
    progress: Res<RenderProgress>,
    pipelines: Res<bevy::render::render_resource::PipelineCache>,
) {
    let remaining = pipelines.waiting_pipelines().count();
    progress.record(
        remaining == 0 && watch.remaining == 0 || watch.idle(remaining, std::time::Instant::now()),
    );
}

fn show_first_frame(
    progress: Res<RenderProgress>,
    mut windows: Query<&mut Window, With<bevy::window::PrimaryWindow>>,
    mut shown: Local<bool>,
    mut started: Local<Option<std::time::Instant>>,
) {
    if *shown {
        return;
    }
    let (frames, quiet) = progress.snapshot();
    let elapsed = started
        .get_or_insert_with(std::time::Instant::now)
        .elapsed();
    // A hidden/minimised surface or a missing optional shader must never
    // prevent the user from accessing the window.
    if ((frames >= 3 && quiet > 0) || elapsed.as_secs() >= 3)
        && let Ok(mut window) = windows.single_mut()
    {
        window.visible = true;
        *shown = true;
    }
}

fn startup(
    mut commands: Commands,
    mut images: ResMut<Assets<Image>>,
    settings: Res<crate::save::Settings>,
) {
    // persistent camera: created now so bevy_egui's primary context exists in menus too.
    // The player camera system drives it during Playing.
    let cam = commands
        .spawn((
            (Camera3d::default(), Visibility::Inherited),
            Hdr,
            AtmosphereSettings {
                rendering_method: AtmosphereMode::Raymarched,
                ..default()
            },
            // Feed the raymarched sky back into PBR as diffuse environment
            // lighting; without this the small voxel ground can remain nearly
            // black even while the atmospheric sky is bright. Intensity is
            // overwritten each frame by daynight_system from the F3 tuning
            // (default 1.0 = Bevy's atmosphere example value).
            AtmosphereEnvironmentMapLight {
                intensity: 1.0,
                ..default()
            },
            // ContactShadows requires a depth prepass. Add it explicitly so
            // the requirement remains clear even if camera composition
            // changes later.
            DepthPrepass,
            ContactShadows {
                // The default 0.3 world-unit ray is too short for the
                // voxel creatures and machinery; extend it to cover their
                // feet-to-ground contact without turning it into a second
                // long-range shadow system.
                linear_steps: 24,
                thickness: 0.15,
                length: 2.5,
            },
            // Ambient fill alone cannot know that a voxel ceiling is above
            // the camera. SSAO restores local occlusion around terrain and
            // the contact areas that should remain dark.
            ScreenSpaceAmbientOcclusion::default(),
            Bloom {
                // Keep normal materials out of the glow and reserve Bloom
                // for the over-bright sun and genuinely emissive pixels.
                intensity: 0.12,
                low_frequency_boost: 0.35,
                prefilter: BloomPrefilter {
                    threshold: 1.5,
                    threshold_softness: 0.2,
                },
                ..Bloom::NATURAL
            },
            Tonemapping::AgX,
            // Fixed physical daylight exposure (matches Bevy's atmosphere
            // example: RAW_SUNLIGHT at EV100 13). Auto exposure was removed:
            // it normalized the metered region back to middle gray every
            // frame, so the F3 lighting sliders (ambient/sun) had no visible
            // effect — exactly the "ambient max still dark" report. The JS
            // original has no auto exposure either; lighting is manual.
            Exposure { ev100: 13.0 },
            Msaa::Off,
            Projection::Perspective(PerspectiveProjection {
                fov: 75f32.to_radians(),
                far: crate::space::CAM_FAR,
                ..default()
            }),
            Transform::from_xyz(96.0, 90.0, 96.0),
            // Bevy's spatial audio uses the camera as the listener.  The ear
            // gap is expressed in game units and is scaled by AudioPlugin.
            bevy::audio::SpatialListener::new(2.0),
            // 高度雾（JS planetScene.fog 移植）：远景融入天穹，隐藏流式区块边缘；
            // daynight_system 会在爬升时动态收拢雾距（替代原曲率/淡出着色器）
            DistanceFog {
                color: Color::srgb(0.7, 0.85, 1.0),
                directional_light_color: Color::WHITE,
                directional_light_exponent: 1.0,
                falloff: FogFalloff::Linear {
                    start: 90.0,
                    end: 1050.0,
                },
            },
        ))
        .id();
    let mut grade = bevy::render::view::ColorGrading::default();
    grade.global.post_saturation = 1.18;
    grade.midtones.contrast = 1.105;
    commands.entity(cam).insert((
        grade,
        crate::rendering::reflections::SceneColor::default(),
        bevy::light::VolumetricFog {
            step_count: 20,
            ambient_intensity: 0.,
            jitter: 0.16,
            ..default()
        },
    ));
    // 像素风低分辨率渲染：3D 相机渲染到 640×360 目标，UI 相机全屏最近邻放大
    if settings.pixelated {
        let mut lowres = Image::new(
            bevy::render::render_resource::Extent3d {
                width: 640,
                height: 360,
                depth_or_array_layers: 1,
            },
            bevy::render::render_resource::TextureDimension::D2,
            // The camera is HDR because Atmosphere, SunDisk, Bloom and the
            // sunlight exposure all operate before tonemapping. Keep the
            // pixelated render target HDR as well, otherwise the post-process
            // chain would be clipped at 1.0 before it reaches the screen.
            vec![0u8; 640 * 360 * 8],
            bevy::render::render_resource::TextureFormat::Rgba16Float,
            bevy::asset::RenderAssetUsages::RENDER_WORLD,
        );
        // 作为渲染目标必须带 RENDER_ATTACHMENT（Image::new 默认仅绑定/拷贝）
        lowres.texture_descriptor.usage |=
            bevy::render::render_resource::TextureUsages::RENDER_ATTACHMENT;
        lowres.sampler = bevy::image::ImageSampler::nearest();
        let lowres = images.add(lowres);
        commands
            .entity(cam)
            .insert(RenderTarget::Image(ImageRenderTarget {
                handle: lowres.clone(),
                scale_factor: 1.0,
            }));
        commands.insert_resource(PixelTarget(lowres.clone()));
        // UI 相机 + 全屏放大节点
        commands.spawn((
            Camera2d,
            PixelCamera,
            Camera {
                order: 10,
                ..default()
            },
        ));
        commands.spawn((
            Node {
                width: bevy::ui::Val::Percent(100.0),
                height: bevy::ui::Val::Percent(100.0),
                ..default()
            },
            bevy::ui::widget::ImageNode::new(lowres),
            PixelUpscale,
        ));
    }
}

/// 像素风渲染目标（设置开启时在 startup 创建）。
#[derive(Resource)]
pub(crate) struct PixelTarget(pub Handle<Image>);

#[derive(Component)]
pub(crate) struct PixelUpscale;

#[derive(Component)]
pub(crate) struct PixelCamera;

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct DummyPlugin;

    impl Plugin for DummyPlugin {
        fn build(&self, _app: &mut App) {}
    }

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|item| item.to_string()).collect()
    }

    #[test]
    fn launch_options_parse_every_flag() {
        let options = LaunchOptions::parse(&args(&[
            "--smoke",
            "--play",
            "--clouds-off",
            "--climate-on",
            "--legacy-lod",
            "--simulate-low-device",
            "--lod-log",
            "--lod-full-ring",
            "--art-audit",
            "--score-preview",
            "--texture-audit",
            "--terrain-overlay",
            "--render-probe",
            "zebra",
            "--cloud-debug",
            "density",
        ]));
        assert!(options.smoke);
        assert!(options.play);
        assert!(options.clouds_off);
        assert!(options.climate_on);
        assert!(options.legacy_lod);
        assert!(options.simulate_low_device);
        assert!(options.lod_log);
        assert!(options.lod_full_ring);
        assert!(options.art_audit);
        assert!(options.score_preview);
        assert!(options.texture_audit);
        assert!(options.terrain_overlay);
        assert_eq!(options.render_probe.as_deref(), Some("zebra"));
        assert_eq!(options.cloud_debug.as_deref(), Some("density"));
        assert!(options.visual_qa.is_none());
    }

    #[test]
    fn capture_tour_uses_a_separate_disposable_world() {
        let options = LaunchOptions::parse(&args(&["--capture-tour", "release shots"]));
        assert_eq!(options.capture_tour, Some(PathBuf::from("release shots")));
        assert!(!options.smoke);
        assert!(options.visual_qa.is_none());
    }

    #[test]
    fn launch_options_delegate_visual_qa_parsing() {
        let options = LaunchOptions::parse(&args(&[
            "--visual-qa",
            "--visual-qa-seed",
            "1337",
            "--visual-qa-no-capture",
        ]));
        let config = options.visual_qa.expect("visual qa enabled");
        assert_eq!(config.seed, 1337);
        assert!(!config.capture);
        assert!(!options.smoke);
    }

    #[test]
    fn duplicate_plugin_registration_is_ignored() {
        let mut app = App::new();
        add_plugin_once(&mut app, DummyPlugin);
        add_plugin_once(&mut app, DummyPlugin);
        assert!(app.is_plugin_added::<DummyPlugin>());
    }

    #[test]
    fn asset_root_override_wins() {
        let exe = Path::new("C:/game");
        let root = resolve_asset_root(Some(exe), Some("  D:/cold-install/assets "));
        assert_eq!(root.path, PathBuf::from("D:/cold-install/assets"));
        assert_eq!(root.source, AssetRootSource::Override);

        let empty = resolve_asset_root(Some(exe), Some("   "));
        assert_eq!(empty.path, exe.join("assets"));
        assert_eq!(empty.source, AssetRootSource::Executable);

        let fallback = resolve_asset_root(None, None);
        assert_eq!(fallback.path, PathBuf::from("assets"));
    }

    #[test]
    fn bootstrap_refreshes_only_live_files_including_audio() {
        let root = std::env::temp_dir().join(format!("starforge-a06-boot-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let src = root.join("src");
        let dst = root.join("assets");
        for item in crate::art::builtin_manifest() {
            let path = src.join(item.path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, b"original").unwrap();
        }
        std::fs::write(src.join("audio/obsolete.ogg"), b"unused").unwrap();
        let cold = bootstrap_assets(&dst, Some(&src));
        assert!(cold.has_required() && cold.copied_from_source);
        assert!(!dst.join("audio/obsolete.ogg").exists());
        assert!(!bootstrap_assets(&dst, Some(&src)).copied_from_source);
        let clip = crate::audio::SFX_PATHS[0];
        std::fs::write(src.join(clip), b"new wave").unwrap();
        std::fs::remove_file(dst.join("shaders/cloud_shell.wesl")).unwrap();
        assert_eq!(
            bootstrap_assets(&dst, None).missing_required,
            ["shaders/cloud_shell.wesl"]
        );
        assert_eq!(std::fs::read(dst.join(clip)).unwrap(), b"original");
        let update = bootstrap_assets(&dst, Some(&src));
        assert!(update.copied_from_source && update.has_required());
        assert_eq!(std::fs::read(dst.join(clip)).unwrap(), b"new wave");
        std::fs::remove_dir_all(&root).unwrap();
    }
}

#[test]
fn render_progress_requires_consecutive_completed_frames() {
    let main = RenderProgress::default();
    let render = main.clone();
    for _ in 0..300 {
        render.record(true);
    }
    assert_eq!(main.snapshot(), (300, 255));
    render.record(false);
    assert_eq!(main.snapshot(), (301, 0));
    render.record(true);
    assert_eq!(main.snapshot(), (302, 1));
}

#[test]
fn landing_waits_while_pipeline_compilation_progresses() {
    use std::time::{Duration, Instant};
    let mut watch = PipelineWatch::default();
    let start = Instant::now();
    for i in 0..150 {
        assert!(!watch.idle(200 - i, start + Duration::from_secs(i as u64)));
    }
    let later = start + Duration::from_secs(180);
    for _ in 0..120 {
        assert!(!watch.idle(1, later));
    }
    assert!(watch.idle(1, later + Duration::from_secs(21)));
    assert!(!watch.idle(2, later + Duration::from_secs(22)));
    assert!(watch.idle(0, later + Duration::from_secs(23)));
}
