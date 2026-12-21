//! 1080p Multi-Scene Visual & Rendering QA Harness (`--visual-1080p <out_dir>`).
//!
//! Captures crisp 1920x1080 screenshots across diverse biomes, camera perspectives,
//! lighting/weather conditions, dense factory/machine clusters, UI panels, atmospheric
//! flight, deep space orbit, and space station docking so automated pixel analyzers
//! and human reviewers can spot real rendering, HUD, lighting, or LOD defects.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;

use crate::data;
use crate::daynight::DayTime;
use crate::player::{Player, PlayerCameraMode};
use crate::quests::Quests;
use crate::space::{FlightMode, ShipState, SpaceGame};
use crate::station::{self, StationPhase, StationState};
use crate::storms::{StormKind, StormState};
use crate::ui::{Panel, UiState};
use crate::world::World;

use super::{PlaytestRecorder, panel_label, place_block_and_machine};

/// Ordered catalog of 1080p visual-QA scenes available within a single world session.
pub const DEFAULT_SCENES: &[&str] = &[
    "lush_day_1p",
    "lush_day_3p",
    "factory_machines",
    "dusk_sunset",
    "night_lightning",
    "ui_tech_tree",
    "ui_frontier_relay",
    "atmo_flight",
    "space_orbit",
    "station_dock",
];

#[derive(Resource, Default)]
pub struct VisualQaDriver {
    pub initialized: bool,
    pub landscape: bool,
    pub queue: Vec<String>,
    pub cursor: usize,
    pub settle_ticks: u32,
    pub factory_built: bool,
    pub cave_carved: bool,
    pub cave_center: [i32; 3],
    pub home_pos: Vec3,
}

#[derive(SystemParam)]
pub struct VisualQaWorld<'w, 's> {
    world: ResMut<'w, World>,
    assets: Res<'w, AssetServer>,
    graphs: ResMut<'w, Assets<AnimationGraph>>,
    library: ResMut<'w, crate::creatures::CreatureAnimationLibrary>,
    ui: ResMut<'w, UiState>,
    cam_mode: ResMut<'w, PlayerCameraMode>,
    day: ResMut<'w, DayTime>,
    storm: ResMut<'w, StormState>,
    quests: ResMut<'w, Quests>,
    mode: ResMut<'w, FlightMode>,
    ship: ResMut<'w, ShipState>,
    game: ResMut<'w, SpaceGame>,
    station_state: ResMut<'w, StationState>,
    screen_fx: ResMut<'w, crate::screen_fx::ScreenFx>,
    _marker: std::marker::PhantomData<&'s ()>,
}

pub fn visual_1080p_step_system(
    mut drv: ResMut<VisualQaDriver>,
    mut rec: ResMut<PlaytestRecorder>,
    mut commands: Commands,
    mut player_q: Query<&mut Player>,
    mut vw: VisualQaWorld,
) {
    if rec.drain_countdown.is_some() {
        return;
    }
    let Ok(mut p) = player_q.single_mut() else {
        return;
    };

    // Keep player healthy and suppress transient full-screen discovery/level flashes during
    // 1080p lighting QA so random Codex popups do not wash out dark cave measurements.
    p.stats.hp = 8.0;
    p.stats.shield = 6.0;
    p.stats.o2 = 100.0;
    p.stats.haz = 100.0;
    p.dead = false;
    vw.screen_fx.discovery_flash = 0.0;
    vw.screen_fx.level_flash = 0.0;
    vw.screen_fx.damage_flash = 0.0;

    if !drv.initialized {
        drv.initialized = true;
        drv.home_pos = p.pos;
        drv.queue = if rec.config.visual_scenes.is_empty() {
            DEFAULT_SCENES.iter().map(|s| (*s).to_string()).collect()
        } else {
            rec.config.visual_scenes.clone()
        };
        drv.cursor = 0;
        drv.settle_ticks = 0;
        rec.set_phase("visual_1080p_init");
        // Verify the primary window is configured to 1920x1080 (or requested res).
        let (w, h) = rec.config.window_resolution();
        rec.record_check(
            "visual_resolution_target",
            w >= 1920 && h >= 1080,
            format!("target_resolution={w}x{h}"),
        );
        return;
    }

    if drv.cursor >= drv.queue.len() {
        let captured = rec.screenshots.len();
        let ok = captured >= drv.queue.len() || !rec.config.capture_screenshots;
        rec.record_check(
            "visual_all_scenes_captured",
            ok,
            format!("captured={captured} planned={}", drv.queue.len()),
        );
        rec.begin_drain();
        return;
    }

    let scene = drv.queue[drv.cursor].clone();
    if drv.settle_ticks == 0 {
        rec.set_phase(format!("scene_{scene}"));
        drv.landscape = matches!(
            scene.as_str(),
            "terrain_overlook"
                | "relief_pool"
                | "relief_detail"
                | "ocean_overlook"
                | "planet_panorama"
                | "sunlit_coast"
                | "forest_ridge"
                | "origin_village"
                | "massif"
                | "summit"
                | "foothill"
                | "divide"
                | "karst"
                | "estuary"
                | "larches"
                | "redbeds"
                | "origin_market"
                | "fauna"
                | "littoral"
                | "rift"
                | "origin_ranges"
                | "origin_wetlands"
        );
        setup_scene(&scene, &mut drv, &mut p, &mut vw, &mut commands);
        drv.settle_ticks = 1;
        return;
    }

    // Give 2 rendered frames after scene transition so lighting, chunks, egui & camera settle.
    let wait_frames = if drv.landscape {
        // Give the first LOD tiles and the asynchronous weather volume time to arrive.
        16
    } else if scene.starts_with("cave_") {
        4
    } else if rec.config.fast {
        2
    } else {
        4
    };
    if drv.settle_ticks < wait_frames {
        drv.settle_ticks += 1;
        return;
    }

    rec.capture(&mut commands, &scene, *vw.mode);
    rec.record_check(
        format!("scene_captured_{scene}"),
        p.pos.is_finite() && vw.ship.pos.is_finite(),
        format!(
            "scene={scene} mode={:?} panel={} day_t={:.2}",
            *vw.mode,
            panel_label(vw.ui.panel),
            vw.day.0
        ),
    );

    drv.cursor += 1;
    drv.settle_ticks = 0;
}

fn reset_to_ground(drv: &VisualQaDriver, p: &mut Player, vw: &mut VisualQaWorld) {
    vw.ui.close_panel();
    vw.station_state.phase = StationPhase::Idle;
    *vw.mode = FlightMode::Planet;
    vw.cam_mode.third_person = false;
    vw.cam_mode.smoothed = false;
    vw.storm.kind = StormKind::None;
    vw.storm.remaining = 0.0;
    vw.storm.intensity = 0.0;
    p.pos = drv.home_pos;
    p.vel = Vec3::ZERO;
    p.pitch = -0.10;
}

fn ensure_factory_built(
    drv: &mut VisualQaDriver,
    p: &Player,
    vw: &mut VisualQaWorld,
    commands: &mut Commands,
) {
    if drv.factory_built {
        return;
    }
    drv.factory_built = true;
    let bx = p.pos.x.floor() as i32 + 3;
    let bz = p.pos.z.floor() as i32 + 3;
    let by = vw.world.top_at(bx, bz) + 1;
    let layout: [([i32; 3], &str, u8); 14] = [
        ([bx, by, bz], "solar", 0),
        ([bx + 1, by, bz], "solar", 0),
        ([bx + 2, by, bz], "cable", 0),
        ([bx + 3, by, bz], "battery", 0),
        ([bx + 4, by, bz], "burner", 0),
        ([bx + 1, by, bz + 1], "miner", 0),
        ([bx + 2, by, bz + 1], "belt", 0),
        ([bx + 3, by, bz + 1], "furnace", 0),
        ([bx + 4, by, bz + 1], "chest", 0),
        ([bx, by, bz + 2], "pump", 0),
        ([bx + 1, by, bz + 2], "pipe", 0),
        ([bx + 2, by, bz + 2], "tank", 0),
        ([bx + 3, by, bz + 2], "turret", 0),
        ([bx + 4, by, bz + 2], "colony_core", 0),
    ];
    vw.world
        .set(bx + 1, by - 1, bz + 1, data::block_by_key("iron_ore").id);
    for (pos, key, dir) in layout {
        place_block_and_machine(&mut vw.world, commands, &mut vw.quests, pos, key, dir);
    }
}

/// Carves a fully sealed underground cavern (~18 blocks below surface, >=12 solid stone roof)
/// so 1080p visual QA can test skylight leakage, exposure bias, and artificial lamp lighting.
fn ensure_cave_carved(drv: &mut VisualQaDriver, vw: &mut VisualQaWorld) {
    if drv.cave_carved {
        return;
    }
    drv.cave_carved = true;
    let cx = drv.home_pos.x.floor() as i32 + 12;
    let cz = drv.home_pos.z.floor() as i32 + 12;
    let surf = vw.world.top_at(cx, cz);
    let cy = (surf - 18).max(8);
    drv.cave_center = [cx, cy, cz];

    let stone = data::block_by_key("stone").id;
    let air = data::ids::AIR;
    let iron = data::block_by_key("iron_ore").id;
    let coal = data::block_by_key("coal_ore").id;

    // 1. Seal an outer stone shell (ensures 100% enclosed cavern with zero sky holes)
    for dy in -2..=7 {
        for dz in -7..=7 {
            for dx in -7..=7 {
                vw.world.set(cx + dx, cy + dy, cz + dz, stone);
            }
        }
    }
    // Also ensure thick overhead cap up to surf - 2 so roof is truly underground
    for y in (cy + 8)..=(surf - 2).max(cy + 8) {
        for dz in -5i32..=5 {
            for dx in -5i32..=5 {
                if vw.world.get(cx + dx, y, cz + dz) == air {
                    vw.world.set(cx + dx, y, cz + dz, stone);
                }
            }
        }
    }
    // 2. Carve interior room (11x5x11)
    for dy in 0..=4 {
        for dz in -5i32..=5 {
            for dx in -5i32..=5 {
                // Slightly vaulted corners for realistic cave silhouette
                if dy == 4 && (dx.abs() >= 4 || dz.abs() >= 4) {
                    continue;
                }
                vw.world.set(cx + dx, cy + dy, cz + dz, air);
            }
        }
    }
    // 3. Add ore veins on the far wall so texture/contrast readability is easy to judge
    vw.world.set(cx - 2, cy + 1, cz + 6, iron);
    vw.world.set(cx - 1, cy + 2, cz + 6, iron);
    vw.world.set(cx + 2, cy + 1, cz + 6, coal);
    vw.world.set(cx + 3, cy + 2, cz + 6, coal);
    // Add a central stone pillar to test cast shadows & bounce light inside the cave
    for dy in 0..=3 {
        vw.world.set(cx + 1, cy + dy, cz + 2, stone);
    }
}

fn set_cave_lights(drv: &VisualQaDriver, vw: &mut VisualQaWorld, enabled: bool) {
    let [cx, cy, cz] = drv.cave_center;
    let air = data::ids::AIR;
    if enabled {
        vw.world.set(cx - 2, cy, cz + 3, data::ids::LAMP);
        vw.world
            .set(cx + 3, cy + 3, cz + 3, data::ids::CRYSTAL_LAMP);
        vw.world.set(cx - 3, cy, cz + 1, data::ids::GLOW_SHROOM);
        vw.world.set(cx + 3, cy, cz + 1, data::ids::GLOW_SHROOM);
    } else {
        vw.world.set(cx - 2, cy, cz + 3, air);
        vw.world.set(cx + 3, cy + 3, cz + 3, air);
        vw.world.set(cx - 3, cy, cz + 1, air);
        vw.world.set(cx + 3, cy, cz + 1, air);
    }
}

fn setup_scene(
    scene: &str,
    drv: &mut VisualQaDriver,
    p: &mut Player,
    vw: &mut VisualQaWorld,
    commands: &mut Commands,
) {
    match scene {
        "relief_pool" | "relief_detail" => {
            use crate::data::ids;
            reset_to_ground(drv, p, vw);
            vw.day.0 = 0.36;
            p.pos = Vec3::new(96.5, 65.01, 100.5);
            p.yaw = 0.;
            p.pitch = -0.21;
            for dx in -9i32..=9 {
                for z in 89..=103 {
                    let pool = dx.abs() < 5 && (92..100).contains(&z);
                    for y in 61..=70 {
                        let id = if y == 61 {
                            ids::SANDSTONE
                        } else if y <= 64 && pool {
                            ids::WATER
                        } else if y <= 64 {
                            if z >= 100 {
                                ids::PLANKS
                            } else {
                                ids::SANDSTONE
                            }
                        } else if z == 91 && dx.abs() <= 7 && y <= 68 {
                            match (dx.abs() % 4, y) {
                                (0, 66) if dx < 0 => ids::CRYSTAL_LAMP,
                                (0, 66) => ids::LAMP,
                                (0, _) => ids::LOG,
                                (_, 68) => ids::PLANKS,
                                (1, _) => ids::BASALT_BRICK,
                                (2, _) => ids::SANDSTONE,
                                _ => ids::COPPER_ORE,
                            }
                        } else if dx.abs() == 5 && (92..100).contains(&z) && z % 3 == 0 && y <= 68 {
                            if y == 67 {
                                ids::LAMP
                            } else {
                                ids::BASALT_BRICK
                            }
                        } else if dx.abs() <= 5 && z % 3 == 0 && (92..100).contains(&z) && y == 69 {
                            ids::LOG
                        } else {
                            ids::AIR
                        };
                        vw.world.set(96 + dx, y, z, id);
                    }
                }
            }
            if scene == "relief_detail" {
                vw.world.set(97, 65, 93, ids::PLANKS);
                p.pos = Vec3::new(97.55, 66.01, 93.7);
                p.pitch = -0.49;
                p.yaw = 0.38;
            }
        }
        "ocean_overlook" | "terrain_overlook" | "planet_panorama" => {
            reset_to_ground(drv, p, vw);
            vw.day.0 = 0.36;
            p.pos.y = p.pos.y.max(68.0) + 36.0;
            p.yaw = -2.35;
            p.pitch = -0.50;
            if scene == "planet_panorama" {
                p.pos.y -= 20.0;
                p.pitch = -0.31;
            }
        }
        "rift" => {
            reset_to_ground(drv, p, vw);
            vw.day.0 = 0.44;
            p.pos = Vec3::new(-80.5, 8., 169.5);
            p.yaw = std::f32::consts::PI;
            p.pitch = 0.62;
        }
        "fauna" | "littoral" => {
            reset_to_ground(drv, p, vw);
            vw.day.0 = 0.39;
            let x = if scene == "fauna" { 116 } else { 96 };
            p.pos = Vec3::new(x as f32 + 0.5, 50., 135.3);
            p.yaw = 0.;
            p.pitch = -0.128;
            for dx in -8..=8 {
                for z in 125..139 {
                    vw.world.set(
                        x + dx,
                        49,
                        z,
                        if z == 126 || dx % 4 == 2 {
                            data::ids::GRATING
                        } else {
                            data::ids::HABITAT_FLOOR
                        },
                    );
                }
            }
            let kinds = if scene == "fauna" {
                ["aurora", "embercat", "ram"]
            } else {
                ["ibis", "skiff", "halite"]
            };
            for (i, kind) in kinds.into_iter().enumerate() {
                let pos = Vec3::new(x as f32 + 0.5 + (i as f32 - 1.) * 2.85, 50., 130.5);
                crate::creatures::showcase(
                    commands,
                    &vw.assets,
                    &mut vw.graphs,
                    &mut vw.library,
                    kind,
                    pos,
                );
            }
        }
        "cargo" => {
            reset_to_ground(drv, p, vw);
            p.stats.satiety = 63.;
            for k in [
                "greens",
                "venison",
                "poultry",
                "reef_flesh",
                "gel",
                "plume",
                "horn_fiber",
                "volt_sac",
                "salt_gland",
                "roast",
                "smoked",
                "chowder",
                "jelly",
                "broth",
                "banquet",
                "habitat_floor_b",
                "reinforced_glass_b",
                "white_panel_b",
                "circuit",
            ] {
                p.inv.add_item(k, 3);
            }
            vw.ui.panel = Panel::Inventory;
        }
        "massif" | "summit" | "foothill" | "divide" | "karst" | "estuary" | "larches"
        | "redbeds" => {
            reset_to_ground(drv, p, vw);
            vw.day.0 = 0.37;
            let (eye, target) = match scene {
                "summit" => (Vec3::new(-733., 215., 491.), Vec3::new(-880., 148., 346.)),
                "foothill" => (Vec3::new(-817., 86., 573.), Vec3::new(-884., 112., 362.)),
                "divide" => (Vec3::new(542., 143., 231.), Vec3::new(460., 96., 93.)),
                "massif" => (Vec3::new(779., 153., 361.), Vec3::new(709., 132., 222.)),
                "karst" => (Vec3::new(-108., 96., 387.), Vec3::new(-52., 55., 325.)),
                "estuary" => (Vec3::new(-109., 73., 16.), Vec3::new(-122., 37., -64.)),
                "larches" => (Vec3::new(-13., 49., -286.), Vec3::new(9., 44., -303.)),
                _ => (Vec3::new(235., 92., 1220.), Vec3::new(169., 56., 1300.)),
            };
            let d = target - eye;
            p.pos = eye;
            p.yaw = (-d.x).atan2(-d.z);
            p.pitch = d.normalize().y.asin();
        }
        "origin_village" | "origin_market" | "origin_ranges" | "origin_wetlands" => {
            reset_to_ground(drv, p, vw);
            vw.day.0 = 0.39;
            let (eye, yaw, pitch) = match scene {
                "origin_village" => (Vec3::new(116., 62., 101.), -2.16, -0.46),
                "origin_market" => (Vec3::new(160., 65., 152.), 0.46, -0.49),
                "origin_ranges" => (Vec3::new(130., 97., 104.), -0.86, -0.35),
                _ => (Vec3::new(6., 61., 139.), 0.53, -0.36),
            };
            p.pos = eye;
            p.yaw = yaw;
            p.pitch = pitch;
        }
        "sunlit_coast" | "forest_ridge" => {
            reset_to_ground(drv, p, vw);
            vw.day.0 = 0.36;
            if scene == "sunlit_coast" {
                // Look towards the sun from just off the beach to expose
                // glint aliasing and reflected clouds across the mesh seam.
                p.pos += Vec3::new(76.0, 0.0, 83.0);
                p.pos.y = 126.0;
                p.yaw = -0.88;
                p.pitch = -0.59;
            } else {
                p.pos.y += 24.0;
                p.yaw = -1.67;
                p.pitch = -0.14;
            }
        }
        "lush_day_1p" | "frozen_biome" | "volcanic_biome" | "desert_biome" => {
            reset_to_ground(drv, p, vw);
            vw.day.0 = 0.36;
            p.yaw = 0.4;
            p.pitch = -0.08;
        }
        "lush_day_3p" => {
            reset_to_ground(drv, p, vw);
            vw.day.0 = 0.40;
            vw.cam_mode.third_person = true;
            vw.cam_mode.smoothed = false;
            p.yaw = 0.7;
            p.pitch = -0.15;
        }
        "factory_machines" => {
            reset_to_ground(drv, p, vw);
            ensure_factory_built(drv, p, vw, commands);
            vw.day.0 = 0.42;
            // Stand slightly elevated and look directly at the 14-machine industrial cluster.
            p.pos = drv.home_pos + Vec3::new(-1.5, 3.5, -1.5);
            p.yaw = -2.35;
            p.pitch = -0.38;
        }
        "dusk_sunset" => {
            reset_to_ground(drv, p, vw);
            ensure_factory_built(drv, p, vw, commands);
            vw.day.0 = 0.72;
            p.yaw = 1.2;
            p.pitch = -0.04;
        }
        "night_lightning" => {
            reset_to_ground(drv, p, vw);
            ensure_factory_built(drv, p, vw, commands);
            vw.day.0 = 0.90;
            vw.storm.kind = StormKind::Lightning;
            vw.storm.remaining = 30.0;
            vw.storm.intensity = 0.9;
            p.yaw = -2.35;
            p.pitch = -0.22;
        }
        "ui_tech_tree" => {
            reset_to_ground(drv, p, vw);
            vw.day.0 = 0.38;
            vw.ui.panel = Panel::Tech;
        }
        "ui_frontier_relay" => {
            reset_to_ground(drv, p, vw);
            vw.day.0 = 0.38;
            vw.ui.panel = Panel::Frontier;
            vw.ui.frontier_tab = 4;
        }
        "atmo_flight" => {
            vw.ui.close_panel();
            vw.day.0 = 0.38;
            vw.storm.kind = StormKind::None;
            vw.game.fuel_loaded = 2;
            vw.ship.pos = vw.game.ship_pos + Vec3::Y * 75.0;
            vw.ship.speed = 36.0;
            vw.ship.pitch = 0.12;
            *vw.mode = FlightMode::Atmo;
        }
        "space_orbit" => {
            vw.ui.close_panel();
            let home = &vw.game.galaxy.planets[0];
            vw.ship.pos = Vec3::from(home.pos)
                + Vec3::new(0.82, 0.20, 0.54).normalize() * (home.radius + 420.0);
            vw.ship.speed = 42.0;
            vw.ship.pitch = 0.0;
            *vw.mode = FlightMode::Space;
        }
        "cave_day_unlit" => {
            reset_to_ground(drv, p, vw);
            ensure_cave_carved(drv, vw);
            set_cave_lights(drv, vw, false);
            let [cx, cy, cz] = drv.cave_center;
            vw.day.0 = 0.38;
            p.pos = Vec3::new(cx as f32 + 0.5, cy as f32 + 0.1, cz as f32 - 3.5);
            p.vel = Vec3::ZERO;
            p.yaw = std::f32::consts::PI; // Look toward +Z (far ore wall & central pillar)
            p.pitch = -0.05;
        }
        "cave_day_lit" => {
            reset_to_ground(drv, p, vw);
            ensure_cave_carved(drv, vw);
            set_cave_lights(drv, vw, true);
            let [cx, cy, cz] = drv.cave_center;
            vw.day.0 = 0.38;
            p.pos = Vec3::new(cx as f32 + 0.5, cy as f32 + 0.1, cz as f32 - 3.5);
            p.vel = Vec3::ZERO;
            p.yaw = std::f32::consts::PI;
            p.pitch = -0.05;
        }
        "cave_night_lit" => {
            reset_to_ground(drv, p, vw);
            ensure_cave_carved(drv, vw);
            set_cave_lights(drv, vw, true);
            let [cx, cy, cz] = drv.cave_center;
            vw.day.0 = 0.92;
            p.pos = Vec3::new(cx as f32 + 0.5, cy as f32 + 0.1, cz as f32 - 3.5);
            p.vel = Vec3::ZERO;
            p.yaw = std::f32::consts::PI;
            p.pitch = -0.05;
        }
        "station_dock" => {
            vw.ui.close_panel();
            let st_pos = Vec3::from(vw.game.galaxy.station);
            let ship_pos = st_pos + Vec3::new(0.0, 20.0, 120.0);
            let seed = vw.game.galaxy.seed;
            *vw.station_state = station::begin_dock(&mut vw.mode, &ship_pos, 0.0, st_pos, seed);
        }
        _ => {
            reset_to_ground(drv, p, vw);
            vw.day.0 = 0.36;
        }
    }
}
