//! Session lifecycle and handoffs between independent gameplay plugins.
use crate::{
    GameSet, GameState, InGame, app, audio, creatures, data, daynight, factory, lod, materials,
    menu, particles, planet_scale, player, quests, rendering, save, space, station, textures, ui,
    visual, visual_qa, world,
};
use bevy::light::atmosphere::ScatteringMedium;
use bevy::math::DVec3;
use bevy::prelude::*;
use bevy_egui::EguiContexts;
use materials::TerrainMaterials;
use player::{Beam, Player};
use space::{FlightCamera, FlightMode, ShipAsset, ShipState, SpaceGame, SpaceInput};
use textures::AtlasRes;
use ui::{Research, UiState};
use world::{ChunkMesh, World};

pub(crate) struct SessionPlugin;
pub(crate) struct PlanetTransitionPlugin;
pub(crate) struct PersistencePlugin;

impl Plugin for SessionPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<menu::Artwork>()
            .add_systems(OnEnter(GameState::Loading), on_enter_loading)
            .add_systems(OnExit(GameState::Loading), on_exit_loading)
            .add_systems(OnExit(GameState::Playing), cleanup_playing)
            .add_systems(
                Update,
                (smoke_boot, menu::menu_system)
                    .chain()
                    .in_set(GameSet::Menu)
                    .run_if(in_state(GameState::Menu)),
            )
            .add_systems(
                Update,
                loading_system
                    .in_set(GameSet::Loading)
                    .run_if(in_state(GameState::Loading)),
            );
    }
}
impl Plugin for PlanetTransitionPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (planet_switch_system, ground_scene_visibility_system)
                .chain()
                .in_set(GameSet::LateSwitchFlow)
                .run_if(in_state(GameState::Playing)),
        );
    }
}
impl Plugin for PersistencePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                (save_settings_system, save_system)
                    .chain()
                    .run_if(not(resource_exists::<visual_qa::tour::Tour>))
                    .in_set(GameSet::SaveWrite),
                (quit_to_menu_system, smoke_exit)
                    .chain()
                    .in_set(GameSet::SaveQuit),
            )
                .run_if(in_state(GameState::Playing)),
        );
    }
}
#[inline]
fn finite_clamp(value: f32, fallback: f32, min: f32, max: f32) -> f32 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        fallback
    }
}

fn safe_player_position(pos: [f64; 3]) -> Option<DVec3> {
    if !pos.iter().all(|value| value.is_finite()) {
        return None;
    }
    Some(DVec3::new(
        pos[0].clamp(-1_000_000.0, 1_000_000.0),
        pos[1].clamp(
            -256.0,
            planet_scale::PLANET_SCALE.atmosphere_top as f64 + 256.0,
        ),
        pos[2].clamp(-1_000_000.0, 1_000_000.0),
    ))
}

/// What the user asked the Loading state to build.
#[derive(Resource)]
pub(crate) struct WorldRequest {
    pub(crate) world_name: String,
    pub(crate) char_name: String,
    pub(crate) seed: u32,
    pub(crate) biome: String,
    pub(crate) difficulty: data::Difficulty,
    pub(crate) load: bool,
    pub(crate) appearance: save::Appearance,
}

fn provision(p: &mut Player) {
    p.inv.add_item("carbon", 20);
    p.inv.add_item("oxygen", 5);
    p.inv.add_item("sodium", 5);
    p.inv.add_item("ration", 3);
}

fn starter_ship() -> save::ShipSave {
    save::ShipSave {
        beds: [None; 4],
        model: "ship".into(),
        cls: "C".into(),
        name: "拓荒者号".into(),
        inv: vec![None; 12],
    }
}

/// A Sol-first player has never stood on the pixel planet. Start its return
/// ship in free space facing the home planet, so a normal in-space save
/// suffices. No placeholder surface position or pixel scene is required.
pub(crate) fn create_return_slot(req: &WorldRequest, initial_ship: usize) -> Result<(), String> {
    let name = req.world_name.as_str();
    let pilot = req.char_name.as_str();
    if req.load || name.trim() != name || pilot.trim() != pilot {
        return Err("请用新世界名和角色名创建航程".into());
    }
    save::validate_new_name(name, false)?;
    save::validate_new_name(pilot, true)?;
    if crate::voyage::reserved(name) {
        return Err("已有同名航程或备份，请选择其他名字".into());
    }
    let &(model, label) = data::SHIP_MODEL_NAMES
        .get(initial_ship)
        .ok_or("未知的舰型")?;
    let mut vessel = starter_ship();
    if model != vessel.model {
        vessel.model = model.into();
        vessel.name = format!("{label}号");
    }
    let world = World::new(req.seed, &req.biome, 3);
    let game = SpaceGame::new(data::home_galaxy());
    let home = game.planet();
    let orbital_distance = home.radius + space::handoff_dist(home) + 600.;
    let ship = ShipState {
        pos: (Vec3::from(home.pos) + Vec3::Z * orbital_distance).as_dvec3(),
        gear_down: false,
        gear_extension: 0.,
        engine_on: true,
        ..default()
    };
    let mut player = Player::new(req.difficulty);
    provision(&mut player);
    player.pos = ship.pos;
    player.appearance = req.appearance.clone();
    let quests = quests::Quests::default();
    if !save::save_char(
        &player,
        pilot,
        Some(name),
        &[],
        &player.appearance,
        game.fuel_loaded,
        &vessel,
        &game.garage,
        quests.idx,
        None,
    ) {
        return Err("无法创建角色档，请检查存档目录权限".into());
    }
    if !save::save_world_full(
        &world,
        name,
        0.30,
        "space",
        game.current_planet,
        true,
        game.galaxy.seed,
        game.galaxy_count,
        &game.galaxy.market,
        &game.galaxy.stock,
        &quests.flags,
        None,
        Some(&space::serialize_ship_state(&ship)),
        None,
        &game.marks,
        None,
        &quests.placed,
        None,
        &quests.frontier,
        &[],
        &game.visited,
        &game.archives,
        &[],
        &[],
        Some(pilot),
    ) {
        // The snapshot writer may have published a recoverable first backup.
        // Never detach its character or remove a pre-existing world.
        if save::load_world(name).is_none()
            && !save::restore_char_file(pilot, &save::SaveFileSnapshot::Missing)
        {
            return Err("返航档创建失败，角色档已保留，请检查存档目录".into());
        }
        return Err("无法写入返航档，请检查磁盘空间或目录权限".into());
    }
    Ok(())
}

#[derive(Resource)]
struct LoadingState {
    world: World,
    world_name: String,
    char_name: String,
    difficulty: data::Difficulty,
    char_data: Option<save::CharData>,
    world_data: Option<save::WorldData>,
    techs: Vec<String>,
    spawn: Option<DVec3>,
    queue: world::ChunkTaskQueue,
    warming: Option<(u64, std::time::Instant)>,
    mats: Option<TerrainMaterials>,
    appearance: save::Appearance,
}

#[derive(Resource)]
struct SaveNames {
    world: String,
    char: String,
}

/// Present only in `--smoke` mode: auto-start a world, run a few seconds, exit.
#[derive(Resource)]
pub(crate) struct SmokeFlag {
    pub(crate) frames: u32,
}

fn smoke_exit(
    flag: Option<ResMut<SmokeFlag>>,
    mut mode: ResMut<FlightMode>,
    mut ship: ResMut<ShipState>,
    game: Option<Res<SpaceGame>>,
    mut save_ev: MessageWriter<ui::SaveEvent>,
    chunks: Query<&Visibility, With<ChunkMesh>>,
    clear: Res<ClearColor>,
    mut ui_state: ResMut<UiState>,
    mut commands: Commands,
) {
    if let Some(mut f) = flag {
        f.frames += 1;
        // Exercise every guild page inside the real egui/render schedule.
        // Optional captures are useful for visual review without UI automation.
        if [20, 40, 60, 80, 100].contains(&f.frames) {
            ui_state.panel = ui::Panel::Frontier;
            ui_state.frontier_tab = ((f.frames - 20) / 20) as usize;
            println!("SMOKE_FRONTIER tab={}", ui_state.frontier_tab);
        }
        if [30, 50, 70, 90, 110].contains(&f.frames)
            && let Ok(dir) = std::env::var("STARFORGE_SMOKE_CAPTURE")
        {
            use bevy::render::view::screenshot::{Screenshot, save_to_disk};
            let path =
                std::path::Path::new(&dir).join(format!("frontier-{}.png", ui_state.frontier_tab));
            commands
                .spawn(Screenshot::primary_window())
                .observe(save_to_disk(path));
        }
        if f.frames == 118 {
            ui_state.close_panel();
        }
        // 自测第二阶段：120 帧后切换到太空，验证太空场景/飞行/相机管线。
        // 出球点取近赤道方向（Y≈0），使旧代码的"按玩家高度算太空因子"必然退化成大气色，
        // 以覆盖"太空背景变大气色"回归。
        if f.frames == 120
            && let Some(g) = game.as_ref()
        {
            let p0 = &g.galaxy.planets[0];
            let center = Vec3::from(p0.pos);
            ship.pos =
                (center + Vec3::new(0.9, 0.1, 0.4).normalize() * (p0.radius + 400.0)).as_dvec3();
            ship.speed = 20.0;
            *mode = FlightMode::Space;
            println!("SMOKE_STAGE space");
        }
        // 太空回归检查：地形区块必须隐藏（平面地形残影/球壳错位）；ClearColor 必须是太空黑
        if f.frames == 200 {
            let n = chunks.iter().count();
            let all_hidden = chunks.iter().all(|v| *v == Visibility::Hidden);
            // daynight 以线性空间写 ClearColor（lerp_color 转 LinearRgba），按线性值断言
            let c = clear.0.to_linear();
            println!(
                "SMOKE_CHECK space mode={mode:?} chunks={n} hidden={all_hidden} clear=({:.4},{:.4},{:.4})",
                c.red, c.green, c.blue
            );
            assert_eq!(
                *mode,
                FlightMode::Space,
                "smoke: expected Space at frame 200"
            );
            assert!(
                n > 0,
                "smoke: no chunk meshes present for space visibility check"
            );
            assert!(
                all_hidden,
                "smoke: chunk terrain must be hidden in space mode"
            );
            assert!(
                c.red < 0.03 && c.green < 0.03 && c.blue < 0.06,
                "smoke: space clear color must be black, got {:?}",
                clear.0
            );
        }
        // 存档路径验证：地面存档 + 太空存档
        if f.frames == 60 || f.frames == 300 {
            save_ev.write(ui::SaveEvent { quit_after: false });
            println!("SMOKE_STAGE save@{}", f.frames);
        }
        if f.frames > 480 {
            println!("SMOKE_OK frames={}", f.frames);
            std::process::exit(0);
        }
    }
}

/// In --smoke/--play mode, immediately leave the menu and start loading a world.
fn smoke_boot(req: Option<Res<WorldRequest>>, mut next: ResMut<NextState<GameState>>) {
    if req.is_some() {
        next.set(GameState::Loading);
    }
}

// ---------- Loading ----------

fn on_enter_loading(
    mut commands: Commands,
    request: Option<Res<WorldRequest>>,
    settings: Res<save::Settings>,
    mut next: ResMut<NextState<GameState>>,
) {
    let Some(req) = request else {
        next.set(GameState::Menu);
        return;
    };
    let (mut world_data, char_name, char_data) = if req.load {
        let Some(mut saved) = save::load_world(&req.world_name) else {
            // Never turn a failed read into a fresh, overwritable world.
            commands.insert_resource(menu::LoadError(req.world_name.clone()));
            next.set(GameState::Menu);
            return;
        };
        let (name, character) = saved
            .character
            .take()
            .map(|(name, ch)| (name, Some(ch)))
            .unwrap_or_else(|| save::character_for_world(&req.world_name));
        (Some(saved), name, character)
    } else {
        (None, req.char_name.clone(), None)
    };
    let mut world = match &world_data {
        Some(wd) => World::new(wd.seed, &wd.biome, settings.view_dist),
        None => World::new(req.seed, &req.biome, settings.view_dist),
    };
    world.surfaces.history.session = save::cache::Session::open(&req.world_name, req.load);
    if let Some(wd) = &mut world_data {
        world.saved_mods = std::mem::take(&mut wd.mods);
        world.restore_history(&wd.explored);
    }
    let techs = char_data
        .as_ref()
        .map(|c| c.techs.clone())
        .unwrap_or_default();
    // Generate an anchor area before searching for a spawn. Without this the
    // initial search saw only AIR and low-view-distance worlds started at y=2.
    let in_space = world_data
        .as_ref()
        .is_some_and(|w| matches!(w.state.as_str(), "space" | "warping"));
    let saved_position = char_data
        .as_ref()
        .filter(|_| !in_space)
        .and_then(|c| safe_player_position(c.pos));
    commands.insert_resource(LoadingState {
        world,
        world_name: req.world_name.clone(),
        char_name,
        difficulty: req.difficulty,
        char_data,
        world_data,
        techs,
        spawn: saved_position,
        queue: default(),
        warming: None,
        mats: None,
        appearance: req.appearance.clone(),
    });
}

fn on_exit_loading(mut commands: Commands, mut artwork: ResMut<menu::Artwork>) {
    // Drop the full-screen texture once the landing screen goes away.
    *artwork = default();
    commands.remove_resource::<LoadingState>();
    commands.remove_resource::<WorldRequest>();
}

#[allow(clippy::too_many_arguments)]
fn loading_system(
    mut commands: Commands,
    loading: Option<ResMut<LoadingState>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut stdmats: ResMut<Assets<StandardMaterial>>,
    mut blocks: ResMut<Assets<materials::BlockMaterial>>,
    mut curved_mats: ResMut<Assets<materials::CurvedTerrainMaterial>>,
    mut water_mats: ResMut<Assets<materials::WaterMaterial>>,
    mut lod_water_mats: ResMut<Assets<materials::CurvedWaterMaterial>>,
    mut images: ResMut<Assets<Image>>,
    mut scattering_mediums: ResMut<Assets<ScatteringMedium>>,
    atlas: Res<AtlasRes>,
    mut ship_library: ResMut<space::ShipLibrary>,
    mut contexts: EguiContexts,
    mut next: ResMut<NextState<GameState>>,
    mut artwork: ResMut<menu::Artwork>,
    render: (
        Option<Res<visual_qa::VisualQaConfig>>,
        Res<app::RenderProgress>,
        (
            Res<lod::LodRuntime>,
            Res<save::Settings>,
            Option<Res<FlightMode>>,
            Res<lod::LodLogging>,
            Res<rendering::InitialBouncePending>,
            Res<world::FarJobs>,
        ),
        Query<&Player>,
        Query<&mut Transform, With<Camera3d>>,
    ),
) {
    let Some(mut ls) = loading else { return };
    let (qa, progress, (lod, settings, mode, logging, bounce, far), players, mut cameras) = render;
    if let Some((start, since)) = ls.warming {
        // Warm up from the actual spawn, with the sky and lights installed.
        // Stay in Loading so simulation and controls cannot run behind the UI.
        if let Ok(player) = players.single() {
            for mut camera in &mut cameras {
                camera.translation = player.eye();
                camera.rotation =
                    Quat::from_rotation_y(player.yaw) * Quat::from_rotation_x(player.pitch);
            }
        }
        let (frame, quiet) = progress.snapshot();
        if let Ok(ctx) = contexts.ctx_mut()
            && ui::egui_fonts_ready(ctx)
        {
            menu::loading_screen(
                ctx,
                &mut artwork,
                &ls.world_name,
                ls.world.biome().name,
                1,
                1,
            );
        }
        let covered = settings.lod_mode != save::LodMode::Hierarchical
            || !matches!(mode.as_deref(), Some(FlightMode::Planet))
            || lod.coverage_ready;
        // Slow first-frame compilation can consume the whole timeout. Let the
        // extracted scene reach the render world even on the fallback path.
        // Reset the frame floor while the first lighting volume is baking.
        // A later view-key switch would make every opaque material disappear
        // until its new pipeline had finished compiling.
        let timeout = since.elapsed().as_secs() >= 10;
        if bounce.0 && !timeout {
            ls.warming = Some((frame, since));
        } else if frame.saturating_sub(start) >= 6
            && quiet >= 2
            && (covered || timeout)
            && !far.waiting()
        {
            if logging.0 {
                println!(
                    "STARFORGE landing render_frames={} quiet={} covered={} warmup_ms={}",
                    frame.saturating_sub(start),
                    quiet,
                    covered,
                    since.elapsed().as_millis()
                );
            }
            info!(
                "Landing warmup finished after {} render frames ({} quiet)",
                frame.saturating_sub(start),
                quiet
            );
            next.set(GameState::Playing);
        }
        return;
    }
    // build terrain materials once
    if ls.mats.is_none() {
        let mats = TerrainMaterials::build(
            &mut blocks,
            &mut curved_mats,
            &mut water_mats,
            &mut lod_water_mats,
            &mut images,
            &atlas.atlas,
        );
        commands.insert_resource(mats.clone());
        ls.mats = Some(mats);
    }
    let Some(mats) = ls.mats.clone() else { return };
    // Prepare terrain underfoot first, leaving the outer rings to the regular
    // async streamer. QA still primes its full comparison area deterministically.
    let radius = if qa.is_some() {
        ls.world.view_dist
    } else {
        ls.world.view_dist.min(5)
    };
    let total = (radius * 2 + 1).pow(2) as usize;
    let ready = {
        let LoadingState {
            queue,
            world,
            spawn,
            ..
        } = &mut *ls;
        queue.landing_step(
            world,
            spawn,
            &mut commands,
            &mut meshes,
            &atlas.atlas,
            &mats,
            radius,
        )
    };
    if let Ok(ctx) = contexts.ctx_mut()
        && ui::egui_fonts_ready(ctx)
    {
        menu::loading_screen(
            ctx,
            &mut artwork,
            &ls.world_name,
            ls.world.biome().name,
            ready,
            total,
        );
    }
    if ready == total {
        let Some(spawn) = ls.spawn else { return };
        let difficulty = ls.difficulty;
        let char_data = ls.char_data.take();
        let world_data = ls.world_data.take();
        let techs = std::mem::take(&mut ls.techs);
        let world_name = ls.world_name.clone();
        let char_name = std::mem::take(&mut ls.char_name);
        let seed = ls.world.seed;
        let biome = ls.world.biome().key;
        let view_dist = ls.world.view_dist;
        let world = std::mem::replace(&mut ls.world, World::new(seed, biome, view_dist));
        spawn_scene(
            &mut commands,
            &mut meshes,
            &mut stdmats,
            &mut scattering_mediums,
            &mut ship_library,
            world,
            spawn,
            difficulty,
            ls.appearance.clone(),
            char_data,
            world_data,
            techs,
            world_name,
            char_name,
        );
        ls.warming = Some((progress.snapshot().0, std::time::Instant::now()));
    }
}

#[allow(clippy::too_many_arguments)]
fn spawn_scene(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    stdmats: &mut Assets<StandardMaterial>,
    scattering_mediums: &mut Assets<ScatteringMedium>,
    ship_library: &mut space::ShipLibrary,
    mut world: World,
    spawn: DVec3,
    difficulty: data::Difficulty,
    appearance: save::Appearance,
    char_data: Option<save::CharData>,
    mut world_data: Option<save::WorldData>,
    techs: Vec<String>,
    world_name: String,
    char_name: String,
) {
    let biome = world.biome();
    let world_seed = world.seed;
    // `on_enter_loading` already generated and selected a valid spawn. Keep
    // it here; recomputing at the hard-coded default would discard a saved
    // position and could place the player in a different part of the world.
    let spawn = if spawn.is_finite() {
        spawn
    } else {
        world.find_spawn(96, 96).as_dvec3()
    };
    // Restore persisted machine state first. Old saves did not store active-
    // planet machine data, so loaded block cells remain a compatibility
    // fallback below. Saved machines in unloaded chunks must be kept: their
    // blocks will be verified when those chunks stream back in.
    let mut restored_machine_positions = std::collections::HashSet::new();
    let mut valid_machine_saves = Vec::new();
    if let Some(saved) = world_data.as_ref().map(|data| data.machines.as_slice()) {
        for machine in saved {
            let pos = [machine.x, machine.y, machine.z];
            let kind = factory::MachineKind::from_block_key(&machine.kind);
            if machine.y < 0
                || machine.y >= data::WORLD_H
                || machine.x.unsigned_abs() > 1_000_000
                || machine.z.unsigned_abs() > 1_000_000
                || kind == factory::MachineKind::Other
                || !restored_machine_positions.insert(pos)
            {
                continue;
            }
            let cx = machine.x.div_euclid(data::CHUNK);
            let cz = machine.z.div_euclid(data::CHUNK);
            if world.get_chunk(cx, cz).is_some()
                && data::block_by_id(world.get(machine.x, machine.y, machine.z)).machine
                    != Some(kind.block_key())
            {
                restored_machine_positions.remove(&pos);
                continue;
            }
            valid_machine_saves.push(machine.clone());
        }
    }
    factory::deserialize_machines(commands, &valid_machine_saves);

    // Spawn default logical state for machine blocks not represented in old
    // or partially recovered saves.
    for chunk in world.chunks.values_mut() {
        for (pos, key) in chunk.machines() {
            if !restored_machine_positions.contains(&pos) {
                factory::spawn_machine(commands, pos, key, 0);
            }
        }
        chunk.machine_scan = false;
    }
    let day_t = world_data.as_ref().map(|saved| saved.day_t).unwrap_or(0.30);
    commands.insert_resource(daynight::DayTime(day_t));
    commands.insert_resource(daynight::SpaceFactor::default());
    let earth_medium = scattering_mediums.add(ScatteringMedium::earth(256, 256));
    commands.insert_resource(daynight::AtmosphereAssets {
        earth: earth_medium.clone(),
    });
    let pool = daynight::spawn_sky(commands, meshes, stdmats, earth_medium);
    commands.insert_resource(materials::LampPool {
        entities: pool,
        timer: 0.0,
    });

    // ---- 角色 / 任务 / 飞船 / 星系 ----
    let saved_difficulty = char_data.as_ref().and_then(|c| match c.difficulty {
        0 => Some(data::Difficulty::Easy),
        1 => Some(data::Difficulty::Normal),
        2 => Some(data::Difficulty::Hard),
        3 => Some(data::Difficulty::Creative),
        _ => None,
    });
    let mut p = Player::new(saved_difficulty.unwrap_or(difficulty));
    p.pos = spawn;
    p.appearance = char_data
        .as_ref()
        .map(|c| c.appearance.clone())
        .unwrap_or(appearance);
    let mut quests = quests::Quests::default();
    let mut game: SpaceGame;
    let mut start_mode = FlightMode::Planet;
    let mut ship_state = ShipState::default();
    let mut warp_anim = space::WarpAnim::default();
    let mut saved_ship_hp = None;
    let mut research_active: Option<(String, f32)> = None;

    if let Some(cd) = char_data.as_ref() {
        p.equipment = cd.equipment.clone();
        p.equipment.sanitize();
        if let Some(saved_position) = safe_player_position(cd.pos) {
            p.pos = saved_position;
        }
        p.yaw = if cd.yaw.is_finite() {
            cd.yaw.clamp(-std::f32::consts::PI, std::f32::consts::PI)
        } else {
            0.0
        };
        p.pitch = if cd.pitch.is_finite() {
            cd.pitch
                .clamp(-std::f32::consts::FRAC_PI_2, std::f32::consts::FRAC_PI_2)
        } else {
            0.0
        };
        let max_shield = p.stat_max("shield");
        let max_o2 = p.stat_max("o2");
        p.stats = player::Stats {
            // A dead flag is not part of the save schema; never reload an
            // alive player with zero health and no respawn timer.
            hp: finite_clamp(cd.stats[0], 8.0, 0.1, 8.0),
            shield: finite_clamp(cd.stats[1], 6.0, 0.0, max_shield),
            o2: finite_clamp(cd.stats[2], 100.0, 0.0, max_o2),
            haz: finite_clamp(cd.stats[3], 100.0, 0.0, 100.0),
            jet: finite_clamp(cd.stats[4], 100.0, 0.0, 100.0),
            satiety: finite_clamp(cd.stats[6], 100., 0., 100.),
            laser: finite_clamp(cd.stats[5], 100.0, 0.0, 100.0),
        };
        p.inv = crate::inventory::Inventory::from_slots(cd.inv.clone());
        p.hot_idx = cd.hot_idx.clamp(-1, 8);
        p.credits = cd.credits.max(0);
        p.play_time = if cd.play_time.is_finite() {
            cd.play_time.max(0.0)
        } else {
            0.0
        };
        quests.idx = cd.quest_idx;
        game = SpaceGame::new(load_galaxy(&world_data));
        game.fuel_loaded = cd.fuel_loaded.max(0);
        game.garage = cd.ship_garage.clone();
        research_active = cd.researching.clone();
    } else {
        provision(&mut p);
        game = SpaceGame::new(load_galaxy(&world_data));
        game.garage = Vec::new();
    }
    // 世界档恢复
    if let Some(wd) = &world_data {
        for (k, v) in &wd.flags {
            quests.flags.insert(k.clone(), *v);
        }
        if !game.galaxy.planets.is_empty() {
            game.current_planet = wd.current_planet.min(game.galaxy.planets.len() - 1);
        }
        game.galaxy_count = wd.galaxy_count.max(1);
        if !wd.market.is_empty() {
            game.galaxy.market = wd.market.clone();
        }
        if !wd.stock.is_empty() {
            game.galaxy.stock = wd.stock.clone();
        }
        if let Some(sp) = wd.ship_pos
            && sp.iter().all(|v| v.is_finite())
        {
            game.ship_pos = DVec3::from_array(sp);
        }
        // 地图标记 / 跃迁锁定 / 跨星系档案 / 放置计数（JS mapMarks/warpLock/galaxyArchives/placedCount）
        game.marks = wd.marks.clone();
        game.warp_lock = wd.warp_lock.clone();
        quests.placed = wd.placed.clone();
        quests.side = wd.side_quest.clone();
        quests.frontier = wd.frontier.clone();
        saved_ship_hp = wd
            .ship_state
            .as_ref()
            .and_then(|state| state.hp)
            .filter(|hp| hp.is_finite());
        start_mode = match wd.state.as_str() {
            "atmo" => FlightMode::Atmo,
            "space" => FlightMode::Space,
            "warping" => FlightMode::Warping,
            _ => FlightMode::Planet,
        };
        if start_mode == FlightMode::Atmo {
            let saved = wd.ship_state.as_ref();
            ship_state.engine_on = saved.and_then(|s| s.engine_on).unwrap_or(true);
            ship_state.gear_down = saved.is_some_and(|s| s.gear_down);
            ship_state.gear_extension = saved.map_or(0., |s| s.gear_extension.clamp(0., 1.));
        }
        if matches!(
            start_mode,
            FlightMode::Atmo | FlightMode::Space | FlightMode::Warping
        ) {
            if let Some(ss) = &wd.ship_state {
                if ss.pos.iter().all(|v| v.is_finite()) {
                    ship_state.pos = if start_mode == FlightMode::Atmo {
                        safe_player_position(ss.pos).unwrap_or_default()
                    } else {
                        DVec3::from_array(ss.pos)
                            .clamp(DVec3::splat(-10_000_000.0), DVec3::splat(10_000_000.0))
                    };
                }
                ship_state.yaw = if ss.yaw.is_finite() {
                    ss.yaw.rem_euclid(std::f32::consts::TAU)
                } else {
                    0.0
                };
                ship_state.pitch = if ss.pitch.is_finite() {
                    ss.pitch.clamp(-1.55, 1.55)
                } else {
                    0.0
                };
                ship_state.roll = if ss.roll.is_finite() {
                    ss.roll.rem_euclid(std::f32::consts::TAU)
                } else {
                    0.0
                };
                ship_state.speed = if ss.speed.is_finite() {
                    ss.speed.clamp(0.0, 4_800.0)
                } else {
                    0.0
                };
            }
            if start_mode == FlightMode::Warping
                && let Some(saved) = &wd.warp_anim
            {
                warp_anim = space::WarpAnim {
                    active: true,
                    t: saved.t,
                    seed: saved.seed,
                    yaw: saved.yaw,
                    pitch: saved.pitch,
                    v0: saved.v0,
                };
            }
        }
    }
    // A save made in space immediately after a cross-galaxy warp still has
    // the departed galaxy's voxel world loaded. That world is also present in
    // the archived galaxy snapshot, which lets old saves (without an explicit
    // owner field) be identified safely. The next landing must rebuild rather
    // than treating it as planet 0 of the destination galaxy.
    let loaded_world_is_archived = world_data.as_ref().is_some_and(|saved| {
        matches!(saved.state.as_str(), "space" | "warping")
            && saved.archives.values().any(|galaxy| {
                galaxy
                    .planets
                    .values()
                    .any(|planet| planet.seed == world.seed && planet.biome == world.biome().key)
            })
    });
    let world_in_current_galaxy = world_data
        .as_ref()
        .and_then(|saved| saved.world_in_current_galaxy)
        .unwrap_or(!loaded_world_is_archived);
    game.landed_planet = if !world_in_current_galaxy {
        -1
    } else {
        game.current_planet as i32
    };

    // The legacy owner check above must inspect the archives before moving them.
    if let Some(wd) = &mut world_data {
        game.visited = std::mem::take(&mut wd.visited);
        game.archives = std::mem::take(&mut wd.archives);
    }
    // 初始飞船
    let active_flight = matches!(
        start_mode,
        FlightMode::Atmo | FlightMode::Space | FlightMode::Warping
    );
    if active_flight && ship_state.pos.is_finite() && ship_state.pos.length_squared() >= 1e-6 {
        p.pos = ship_state.pos;
    }
    let mut ship_data = starter_ship();
    if let Some(cd) = char_data.as_ref()
        && (!cd.player_ship.model.is_empty()
            || !cd.player_ship.cls.is_empty()
            || !cd.player_ship.inv.is_empty())
    {
        ship_data = cd.player_ship.clone();
    }
    let cargo_slots = data::ship_class_by_key(&ship_data.cls).slots;
    ship_data.inv =
        crate::inventory::Inventory::from_slots_with_capacity(ship_data.inv.clone(), cargo_slots)
            .slots;
    // 船放在玩家出生点旁边（太空开局用占位点，船随即被同步到存档太空位置）
    let ship_anchor = if active_flight {
        DVec3::new(96.0, 40.0, 96.0)
    } else {
        p.pos
    };
    let (ship_ent, ship_spawn_pos) = space::spawn_initial_ship(
        commands,
        meshes,
        stdmats,
        ship_library,
        &world,
        ship_anchor,
        &ship_data,
    );
    if game.ship_pos == DVec3::ZERO {
        game.ship_pos = ship_spawn_pos;
    }
    // A space save stores the active ship in ship_state, not in the
    // planetary parking position. Keep that position so loading in space
    // does not teleport the ship back to the planet-side spawn pad.
    if !active_flight || !ship_state.pos.is_finite() || ship_state.pos.length_squared() < 1e-6 {
        ship_state.pos = game.ship_pos;
    }
    ship_state.board_yaw = 0.0;
    ship_state.hp_max = space::vis_hp(&ship_data.cls);
    ship_state.hp = saved_ship_hp
        .unwrap_or(ship_state.hp_max)
        .clamp(0.1, ship_state.hp_max);
    commands.insert_resource(world);
    commands.insert_resource(ShipAsset {
        entity: Some(ship_ent),
        data: ship_data.clone(),
    });
    if world_data.as_ref().is_some_and(|d| d.recovered) {
        p.toast("主存档读取失败，已恢复上一份完整备份，请检查最近的建造进度");
    } else {
        p.toast("欢迎来到星穹熔炉 · W A S D 移动 · Tab 背包");
    }
    let player_pos = p.pos;
    commands.spawn((
        p,
        Transform::from_translation(player_pos.as_vec3()),
        Visibility::default(),
        InGame,
    ));
    // ghost preview
    let ghost_mat = stdmats.add(StandardMaterial {
        base_color: Color::srgba(0.21, 0.88, 0.91, 0.2),
        unlit: true,
        alpha_mode: AlphaMode::Blend,
        cull_mode: None,
        ..default()
    });
    commands.insert_resource(ui::GhostMat(ghost_mat.clone()));
    commands.spawn((
        Mesh3d(meshes.add(Cuboid::new(1.0, 1.0, 1.0))),
        MeshMaterial3d(ghost_mat),
        Transform::default(),
        Visibility::Hidden,
        ui::Ghost {
            pos: Vec3::ZERO,
            scale: Vec3::ONE,
            ok: true,
            active: false,
        },
        InGame,
    ));
    player::spawn_beam(commands, meshes, stdmats);
    // state resources
    commands.insert_resource(UiState::default());
    commands.insert_resource(ui::MapState::default());
    commands.insert_resource(player::BreakQueue::default());
    // 兽群恢复（MC 风格：位置/血量/领地/被杀记录随存档还原）
    {
        let mut spawner = creatures::CreatureSpawner::default();
        if let Some(wd) = &world_data {
            spawner.restore(world_seed, &wd.creatures, &wd.creature_cells);
        }
        commands.insert_resource(spawner);
    }
    commands.insert_resource(ui::ScanState::default());
    commands.insert_resource(Research {
        techs,
        active: research_active,
    });
    commands.insert_resource(SaveNames {
        world: world_name,
        char: char_name,
    });
    commands.insert_resource(game);
    commands.insert_resource(quests);
    commands.insert_resource(ship_state);
    commands.insert_resource(space::ShipRecall::default());
    commands.insert_resource(warp_anim);
    commands.insert_resource(SpaceInput::default());
    commands.insert_resource(FlightCamera::default());
    commands.insert_resource(station::StationState::default());
    commands.insert_resource(factory::Power::default());
    commands.insert_resource(start_mode);
    let _ = biome;
}

/// 从世界档恢复星系。
fn load_galaxy(wd: &Option<save::WorldData>) -> data::Galaxy {
    let seed = wd
        .as_ref()
        .map(|w| w.galaxy_seed)
        .unwrap_or(data::HOME_GALAXY_SEED);
    if seed == data::HOME_GALAXY_SEED {
        data::home_galaxy()
    } else {
        data::generate_galaxy(seed)
    }
}

// ---------- 星球切换（无缝再入） ----------

/// 响应 LandPlanetEvent：归档当前星球 → 重建新星球世界和机器。
#[allow(clippy::too_many_arguments)]
fn planet_switch_system(
    mut ev: MessageReader<space::LandPlanetEvent>,
    mut game: ResMut<SpaceGame>,
    mut world: ResMut<World>,
    mut commands: Commands,
    chunk_meshes: Query<Entity, With<ChunkMesh>>,
    machines: Query<(Entity, &factory::Machine, &factory::MachineState)>,
    mut creatures: Query<(Entity, &mut creatures::Creature, &Transform)>,
    mut spawner: ResMut<creatures::CreatureSpawner>,
    mut sent_spawner: ResMut<creatures::SentinelSpawner>,
    mut scan_state: ResMut<ui::ScanState>,
    ground_effects: Query<Entity, Or<(With<creatures::DropItem>, With<particles::Particle>)>>,
    mut visual_lifecycle: visual::VisualLifecycleMut,
) {
    // Only the last requested destination can be presented this frame. Never
    // archive the same entities twice while waiting for deferred commands.
    if let Some(e) = ev.read().last() {
        visual_lifecycle.advance(visual::WorldTransition::PlanetSwitch);
        let pid = e.pid;
        if e.archive_current {
            // 同一星系内换星：归档当前星球。跨星系时旧世界已在
            // warp_system 完成前归档，不能写进目标星系的 visited。
            let cur = game.current_planet;
            let machines_save = factory::serialize_machines(&machines);
            let mut archive = game.visited.remove(&cur).unwrap_or_default();
            archive.machines = machines_save;
            archive.ship_pos = [game.ship_pos.x, game.ship_pos.y, game.ship_pos.z];
            archive.mods = world.serialize_mods();
            archive.explored = world.surfaces.history.footprint();
            archive.seed = world.seed;
            archive.biome = world.biome().key.to_string();
            archive.marks = game.marks.clone();
            // 兽群随星球档案归档（MC 风格：位置/血量/领地/被杀记录）
            let (herds_save, cells_save) = spawner.serialize(&creatures);
            archive.creatures = herds_save;
            archive.creature_cells = cells_save;
            game.visited.insert(cur, archive);
        }
        // 清理当前场景
        for ent in &chunk_meshes {
            commands.entity(ent).despawn();
        }
        for (ent, _, _) in &machines {
            commands.entity(ent).despawn();
        }
        for (ent, mut c, _) in &mut creatures {
            // 先抬血再统一销毁：避免 creature_despawn_system 同帧对
            // hp<=0（淡出/已死）生物重复 despawn 报 Entity invalid。
            c.hp = 1.0;
            commands.entity(ent).despawn();
        }
        for ent in &ground_effects {
            commands.entity(ent).try_despawn();
        }
        *spawner = creatures::CreatureSpawner::default();
        *sent_spawner = creatures::SentinelSpawner::default();
        *scan_state = ui::ScanState::default();
        // 构建新星球世界
        let pd = game
            .galaxy
            .planets
            .iter()
            .find(|p| p.id == pid)
            .cloned()
            .unwrap_or_else(|| game.planet().clone());
        let archive_new = game.visited.get(&pid);
        let seed = archive_new
            .as_ref()
            .map(|a| a.seed)
            .unwrap_or_else(|| game.galaxy.seed ^ (pid as u32).wrapping_mul(0x9E37_79B9));
        let biome = archive_new
            .as_ref()
            .map(|a| a.biome.clone())
            .unwrap_or_else(|| pd.biome.to_string());
        let view_dist = world.view_dist;
        let mut new_world = World::new(seed, &biome, view_dist);
        new_world.surfaces.history.session = world.surfaces.history.session.clone();
        if let Some(a) = archive_new {
            new_world.saved_mods = a.mods.clone();
            new_world.restore_history(&a.explored);
        }
        // Water tint lives in vertex colours. Keep the current albedo, ORM,
        // normal and lighting atlases resident across planetary transitions.
        // 机器恢复 + 兽群恢复（新星球无档案则空）
        if let Some(a) = archive_new {
            factory::deserialize_machines(&mut commands, &a.machines);
            spawner.restore(seed, &a.creatures, &a.creature_cells);
            let pos = DVec3::from_array(a.ship_pos);
            let marks = a.marks.clone();
            game.ship_pos = pos;
            game.marks = marks;
        } else {
            // 新星球：占位停泊点（落地动画会写入真实位置）
            game.ship_pos = DVec3::new(96.0, 40.0, 96.0);
            game.marks = Vec::new();
            spawner.restore(seed, &[], &[]);
        }
        *world = new_world;
        game.current_planet = pid;
    }
}

// ---------- 太空天空切换 ----------

/// 太空/空间站模式隐藏地面天空（日盘与星光）。
/// JS 原版太空态不渲染 planetScene（独立场景切换），Bevy 单相机下必须显式隐藏，
/// 否则冲出大气后平面地形残影留在宇宙里，与太空星球球形外壳错位同屏。
fn ground_scene_visibility_system(
    ship: Res<space::ShipState>,
    mode: Res<FlightMode>,
    world: Res<World>,
    mut commands: Commands,
    mut q: Query<
        (Entity, Option<&mut Visibility>, Option<&ChunkMesh>),
        Or<(
            With<ChunkMesh>,
            With<creatures::Creature>,
            With<creatures::DropItem>,
            With<ui::Ghost>,
            With<Beam>,
            With<factory::BotVis>,
        )>,
    >,
) {
    let show = mode.ground_scene() && !space::globe_only(*mode, ship.pos.y);
    for (e, v, chunk) in &mut q {
        // Keep the old, already-rendered terrain visible while the next
        // streaming ring is generated.  Hiding it immediately at a chunk
        // boundary exposed the far mesh for a few frames, making the terrain
        // appear to turn into a different biome.  evict_far_chunks still
        // removes meshes outside the unload radius; the seed check only
        // suppresses stale meshes from a previous planet during the handoff.
        let chunk_show = show && chunk.map(|c| c.world_seed == world.seed).unwrap_or(true);
        let vis = if chunk_show {
            Visibility::Visible
        } else {
            Visibility::Hidden
        };
        match v {
            Some(mut v) => {
                if *v != vis {
                    *v = vis;
                }
            }
            None => {
                commands.entity(e).insert(vis);
            }
        }
    }
}

// ---------- Save / quit ----------

fn save_settings_system(mut ev: MessageReader<ui::SaveEvent>, settings: Res<save::Settings>) {
    if ev.read().next().is_some() {
        // F5 / pause saves also persist display, cloud and F3 lighting
        // settings; these are independent of the world snapshot.
        let _ = save::save_settings(&settings);
    }
}

#[allow(clippy::too_many_arguments)]
fn save_system(
    mut ev: MessageReader<ui::SaveEvent>,
    mut crossing: Option<ResMut<crate::voyage::Crossing>>,
    mut player: Query<&mut Player>,
    (world, research, day, names): (
        Res<World>,
        Res<Research>,
        Res<daynight::DayTime>,
        Res<SaveNames>,
    ),
    game: ResMut<SpaceGame>,
    (ship, warp_anim, mode, ship_asset): (
        Res<ShipState>,
        Res<space::WarpAnim>,
        Res<FlightMode>,
        Res<ShipAsset>,
    ),
    (quests, station, spawner, sfx): (
        Res<quests::Quests>,
        Option<Res<station::StationState>>,
        Res<creatures::CreatureSpawner>,
        Res<audio::Sfx>,
    ),
    machines: Query<(Entity, &factory::Machine, &factory::MachineState)>,
    creatures_q: Query<(Entity, &mut creatures::Creature, &Transform)>,
    mut commands: Commands,
    mut quit_ev: MessageWriter<ui::QuitToMenuEvent>,
    mut ui_state: ResMut<UiState>,
) {
    for request in ev.read() {
        let Ok(mut p) = player.single_mut() else {
            continue;
        };
        // F5 can be pressed while dragging a stack. The cursor is transient
        // UI state, so return it to persistent inventory before saving.
        if let Some(cursor) = ui_state.cursor.as_ref() {
            if p.inv.room_for(&cursor.item) < cursor.n {
                p.toast("保存前请先放下手持物品，背包空间不足");
                continue;
            }
            p.inv.add_item(&cursor.item, cursor.n);
            ui_state.cursor = None;
        }
        let state_str = match *mode {
            FlightMode::Atmo => "atmo",
            FlightMode::Space | FlightMode::Station => "space",
            FlightMode::Warping => "warping",
            FlightMode::Planet | FlightMode::Seated => "planet",
        };
        let Some(char_snapshot) = save::snapshot_char_file(&names.char) else {
            p.toast("保存失败：无法读取原角色档，已取消本次写入");
            audio::play(&mut commands, sfx.error.clone(), 0.5, None);
            continue;
        };
        let ok_char = save::save_char(
            &p,
            &names.char,
            Some(&names.world),
            &research.techs,
            &p.appearance,
            game.fuel_loaded,
            &ship_asset.data,
            &game.garage,
            quests.idx,
            research.active.as_ref(),
        );
        let ship_pos = if matches!(
            *mode,
            FlightMode::Planet | FlightMode::Seated | FlightMode::Atmo
        ) {
            Some([game.ship_pos.x, game.ship_pos.y, game.ship_pos.z])
        } else {
            None
        };
        let mut ship_state = space::serialize_ship_state(&ship);
        if matches!(*mode, FlightMode::Planet | FlightMode::Seated) {
            ship_state.pos = [game.ship_pos.x, game.ship_pos.y, game.ship_pos.z];
        }
        // 站内存档存机库出口（JS main.js:2770-2775），读档不会重新泊入
        if *mode == FlightMode::Station
            && let Some(st) = station.as_ref()
        {
            let exit = station::station_exit_pos(st.station_pos, st.seed);
            ship_state.pos = exit.as_dvec3().to_array();
        }
        let warp_anim = if *mode == FlightMode::Warping && warp_anim.active {
            Some(save::WarpAnimSave {
                t: warp_anim.t,
                seed: warp_anim.seed,
                yaw: warp_anim.yaw,
                pitch: warp_anim.pitch,
                v0: warp_anim.v0,
            })
        } else {
            None
        };
        let (creatures_save, creature_cells_save) = spawner.serialize(&creatures_q);
        let machines_save = factory::serialize_machines(&machines);
        let ok_world = ok_char
            && save::save_world_full(
                &world,
                &names.world,
                day.0,
                state_str,
                game.current_planet,
                game.landed_planet >= 0,
                game.galaxy.seed,
                game.galaxy_count,
                &game.galaxy.market,
                &game.galaxy.stock,
                &quests.flags,
                ship_pos,
                Some(&ship_state),
                warp_anim.as_ref(),
                &game.marks,
                game.warp_lock.as_ref(),
                &quests.placed,
                quests.side.as_ref(),
                &quests.frontier,
                &machines_save,
                &game.visited,
                &game.archives,
                &creatures_save,
                &creature_cells_save,
                Some(&names.char),
            );
        let rollback_ok =
            !ok_char || ok_world || save::restore_char_file(&names.char, &char_snapshot);
        if ok_char && ok_world {
            audio::play(&mut commands, sfx.pickup.clone(), 0.5, None);
            if request.quit_after {
                quit_ev.write(ui::QuitToMenuEvent);
            } else if let Some(gate) = crossing.as_mut()
                && std::mem::take(&mut gate.pending)
                && !crate::voyage::depart(
                    &mut commands,
                    &names.world,
                    &p.appearance,
                    &ship_asset.data.model,
                )
            {
                p.toast("太阳系档案读取失败，已保留原档并中止穿越");
            }
        } else if rollback_ok {
            p.toast("保存失败：已留在游戏中，请检查磁盘空间或存档目录权限");
            audio::play(&mut commands, sfx.error.clone(), 0.5, None);
        } else {
            p.toast("保存失败且角色档回滚失败：请勿退出，并先备份存档目录");
            audio::play(&mut commands, sfx.error.clone(), 0.8, None);
        }
    }
}

fn quit_to_menu_system(
    mut ev: MessageReader<ui::QuitToMenuEvent>,
    mut next: ResMut<NextState<GameState>>,
) {
    if ev.read().count() != 0 {
        next.set(GameState::Menu);
    }
}

/// SaveQuit is not the last system: the smoke probe, LOD and the render
/// fallback still read world resources that frame. Tear them down on exit.
fn cleanup_playing(mut commands: Commands, in_game: Query<Entity, With<InGame>>) {
    for e in &in_game {
        commands.entity(e).try_despawn();
    }
    commands.remove_resource::<World>();
    commands.remove_resource::<TerrainMaterials>();
    commands.remove_resource::<daynight::DayTime>();
    commands.remove_resource::<daynight::SpaceFactor>();
    commands.remove_resource::<materials::LampPool>();
    commands.remove_resource::<creatures::CreatureSpawner>();
    commands.remove_resource::<ui::GhostMat>();
    commands.remove_resource::<SaveNames>();
    commands.remove_resource::<SpaceGame>();
    commands.remove_resource::<ShipAsset>();
    commands.remove_resource::<space::SpaceScene>();
    // Match the startup contract of the player, flight, station, factory
    // and UI plugins. A nested run condition may evaluate even when its
    // outer Playing set is skipped. PostUpdate also reads ShipState before
    // testing whether a ground player exists. Discard values, not resources.
    commands.insert_resource(player::BreakQueue::default());
    commands.insert_resource(ShipState::default());
    commands.insert_resource(SpaceInput::default());
    commands.insert_resource(FlightCamera::default());
    commands.insert_resource(station::StationState::default());
    commands.insert_resource(factory::Power::default());
    commands.insert_resource(ui::ScanState::default());
    commands.insert_resource(creatures::SentinelSpawner::default());
    commands.insert_resource(space::VisitorRespawn::default());
    commands.insert_resource(space::VisitorTraffic::default());
    commands.insert_resource(station::StationDefense::default());
    commands.insert_resource(factory::TickAcc::default());
    commands.insert_resource(space::WarpAnim::default());
    commands.insert_resource(space::WarpVisuals::default());
    commands.insert_resource(Research::default());
    commands.insert_resource(UiState::default());
    commands.insert_resource(FlightMode::default());
    commands.insert_resource(quests::Quests::default());
    commands.insert_resource(particles::ParticleCache::default());
}

/// Exercise the real two-file checkpoint writer from the dimension tests.
#[cfg(test)]
pub(crate) fn pixel_checkpoint_fixture(app: &mut App, slot: &str) {
    app.init_resource::<Research>()
        .init_resource::<UiState>()
        .init_resource::<creatures::CreatureSpawner>()
        .init_resource::<quests::Quests>()
        .init_resource::<space::WarpAnim>()
        .init_resource::<ShipState>()
        .insert_resource(SpaceGame::new(data::home_galaxy()))
        .insert_resource(ShipAsset {
            entity: None,
            data: save::ShipSave {
                model: "ship_insurgent".into(),
                cls: "A".into(),
                name: "Sol test".into(),
                ..default()
            },
        })
        .insert_resource(daynight::DayTime(0.42))
        .insert_resource(SaveNames {
            world: slot.to_owned(),
            char: slot.to_owned(),
        })
        .insert_resource(World::new(51, "lush", 4))
        .insert_resource(FlightMode::Space)
        .insert_resource(audio::Sfx::build(&mut Assets::default(), 1.))
        .add_message::<ui::SaveEvent>()
        .add_message::<ui::QuitToMenuEvent>()
        .add_systems(Update, save_system.in_set(GameSet::SaveWrite));
    let mut player = Player::new(data::Difficulty::Normal);
    player.credits = 845;
    app.world_mut().spawn(player);
}

#[cfg(test)]
mod exit_tests {
    use super::*;
    use bevy::state::app::StatesPlugin;

    #[test]
    fn playing_exit_resets_resources_read_outside_gameplay() {
        for dest in [GameState::Voyage, GameState::Menu] {
            let mut app = App::new();
            app.add_plugins((MinimalPlugins, StatesPlugin))
                .insert_state(GameState::Playing)
                .add_plugins((player::PlayerPlugin, planet_scale::PlanetScalePlugin))
                .init_resource::<UiState>()
                .init_resource::<ButtonInput<KeyCode>>()
                .init_resource::<ShipState>()
                .insert_resource(FlightMode::Space)
                .add_systems(OnExit(GameState::Playing), cleanup_playing);
            let e = app.world_mut().spawn(InGame).id();
            app.world_mut()
                .resource_mut::<player::BreakQueue>()
                .0
                .push((e, [2, 3, 4], vec![], 0.1));
            app.world_mut().resource_mut::<ShipState>().speed = 107.;
            app.world_mut()
                .resource_mut::<NextState<GameState>>()
                .set(dest);
            app.update();
            app.update();
            assert_eq!(*app.world().resource::<State<GameState>>().get(), dest);
            assert!(app.world().get_entity(e).is_err());
            assert!(app.world().resource::<player::BreakQueue>().0.is_empty());
            assert_eq!(
                app.world().resource::<ShipState>().speed,
                ShipState::default().speed
            );
            assert!(!app.world().contains_resource::<World>());
        }
    }
}
