//! Full Playthrough Completion Test (`--playthrough-test <out_dir>`).
//!
//! Walks through the ENTIRE 34-step dual-chapter main questline (`q_wake` -> `q_colony_online`)
//! while injecting real-world player pitfalls to uncover soft-locks, flag bugs, power stalls,
//! save/load regressions, space-combat respawn bugs, and Colony Core production failures.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;

use crate::data::{self, QuestType};
use crate::daynight::DayTime;
use crate::factory::{self, Machine, MachineKind, MachineState, Power};
use crate::frontier::Sample;
use crate::player::Player;
use crate::quests::{FlagEvent, Quests};
use crate::save;
use crate::space::{FlightMode, LandPlanetEvent, Mark, ShipState, SpaceGame, WarpAnim, WarpLock};
use crate::station::{self, StationPhase, StationState};
use crate::ui::{Research, SaveEvent, UiState};
use crate::world::World;

use super::{PlaytestRecorder, audit_progression_graph, place_block_and_machine};

#[derive(Resource, Default)]
pub struct PlaythroughDriver {
    pub tick: u32,
    pub stage: u32,
    pub stage_ticks: u32,
    pub base_origin: [i32; 3],
    pub colony_ent: Option<Entity>,
    pub awaiting_colony_cycle: bool,
    pub awaiting_warp: bool,
    pub awaiting_space_respawn: bool,
    pub space_respawn_tested: bool,
    pub awaiting_research: Option<String>,
}

#[derive(SystemParam)]
pub struct PlaythroughSpace<'w, 's> {
    mode: ResMut<'w, FlightMode>,
    ship: ResMut<'w, ShipState>,
    game: ResMut<'w, SpaceGame>,
    warp: ResMut<'w, WarpAnim>,
    station_state: ResMut<'w, StationState>,
    land_ev: MessageWriter<'w, LandPlanetEvent>,
    _marker: std::marker::PhantomData<&'s ()>,
}

#[derive(SystemParam)]
pub struct PlaythroughWorld<'w, 's> {
    world: ResMut<'w, World>,
    ui: ResMut<'w, UiState>,
    day: ResMut<'w, DayTime>,
    quests: ResMut<'w, Quests>,
    research: ResMut<'w, Research>,
    power: Res<'w, Power>,
    machines_q: Query<'w, 's, (Entity, &'static Machine, &'static mut MachineState)>,
    save_ev: MessageWriter<'w, SaveEvent>,
    flag_ev: MessageWriter<'w, FlagEvent>,
}

pub fn playthrough_step_system(
    mut drv: ResMut<PlaythroughDriver>,
    mut rec: ResMut<PlaytestRecorder>,
    mut commands: Commands,
    mut player_q: Query<&mut Player>,
    mut sp: PlaythroughSpace,
    mut pw: PlaythroughWorld,
) {
    if rec.drain_countdown.is_some() {
        return;
    }
    let Ok(mut p) = player_q.single_mut() else {
        return;
    };

    if !drv.awaiting_space_respawn && !p.dead {
        p.stats.o2 = p.stats.o2.max(60.0);
        p.stats.haz = p.stats.haz.max(60.0);
        p.stats.hp = p.stats.hp.max(6.0);
    }

    drv.tick += 1;
    drv.stage_ticks += 1;

    if let Some(target_tech) = drv.awaiting_research.clone() {
        if data::tech_unlocked(&pw.research.techs, &target_tech) {
            rec.record_check(
                format!("research_live_{target_tech}"),
                true,
                format!("Live research timer unlocked `{target_tech}`"),
            );
            drv.awaiting_research = None;
        } else if drv.stage_ticks > 360 {
            rec.record_check(
                format!("research_live_{target_tech}"),
                false,
                format!("Timed out waiting for research `{target_tech}`"),
            );
            pw.research.techs.push(target_tech);
            pw.research.active = None;
            drv.awaiting_research = None;
        }
        return;
    }

    if drv.awaiting_warp {
        if *sp.mode == FlightMode::Space && !sp.warp.active {
            drv.awaiting_warp = false;
            drv.stage_ticks = 0;
        }
        return;
    }

    if drv.awaiting_space_respawn {
        if !p.dead && p.stats.hp > 0.1 {
            rec.record_check(
                "pitfall_E_space_combat_respawn",
                *sp.mode == FlightMode::Space && sp.ship.pos.is_finite() && p.pos.is_finite(),
                format!(
                    "Recovered cleanly after space combat death: hp={:.1} ship_pos={:?}",
                    p.stats.hp, sp.ship.pos
                ),
            );
            drv.awaiting_space_respawn = false;
            drv.stage_ticks = 0;
        } else if drv.stage_ticks > 240 {
            rec.record_check(
                "pitfall_E_space_combat_respawn",
                false,
                "Timed out waiting for flight_respawn_system recovery",
            );
            p.dead = false;
            p.stats.hp = 8.0;
            drv.awaiting_space_respawn = false;
        }
        return;
    }

    if drv.awaiting_colony_cycle {
        let done = pw.quests.idx >= data::QUESTS.len();
        if done {
            rec.record_check(
                "pitfall_F_real_colony_cycle",
                true,
                format!(
                    "ColonyCore completed real production cycle and cleared quest #{} (power sat={:.2})",
                    data::QUESTS.len(),
                    pw.power.sat
                ),
            );
            drv.awaiting_colony_cycle = false;
            drv.stage = 90;
            drv.stage_ticks = 0;
            rec.capture(&mut commands, "ch2_colony_complete", *sp.mode);
        } else if drv.stage_ticks > 600 {
            let mut diag = String::from("no colony entity");
            for (e, m, st) in &pw.machines_q {
                if Some(e) == drv.colony_ent
                    && let MachineState::Colony(c) = st
                {
                    diag = format!(
                        "active={} prog={:.2} habitat={} residents={} cycles={} input={:?} power_sat={:.2}",
                        m.active, c.prog, c.habitat, c.residents, c.cycles, c.input, pw.power.sat
                    );
                }
            }
            rec.record_check(
                "pitfall_F_real_colony_cycle",
                false,
                format!("Timed out waiting for ColonyCore cycle: {diag}"),
            );
            drv.awaiting_colony_cycle = false;
            drv.stage = 90;
            drv.stage_ticks = 0;
        }
        return;
    }

    // ---------------- Stage 0: Pre-flight static progression audit ----------------
    if drv.stage == 0 {
        rec.set_phase("00_static_progression_audit");
        pw.day.0 = 0.36;
        if p.creative() {
            rec.record_warn(
                "difficulty_creative_warning",
                "Playthrough test launched in Creative mode where quests.check() is bypassed; forcing Normal for quest validation",
            );
            p.difficulty = data::Difficulty::Normal;
        }
        for (id, ok, detail) in audit_progression_graph() {
            rec.record_check(id, ok, detail);
        }
        // Pitfall G: verify downstream tech prerequisites are strictly enforced before unlocking
        let col_locked_initially = !data::tech_unlocked(&pw.research.techs, "colonization")
            && data::TECHS
                .iter()
                .find(|t| t.id == "colonization")
                .is_some_and(|t| {
                    !t.req.is_empty()
                        && !t
                            .req
                            .iter()
                            .all(|r| data::tech_unlocked(&pw.research.techs, r))
                });
        rec.record_check(
            "pitfall_G_tech_prereq_enforcement",
            col_locked_initially,
            format!("colonization_locked_initially={col_locked_initially}"),
        );
        // Pitfall H prep: drop a planet map mark before Chapter 1 warp to verify archival
        sp.game.marks.push(Mark {
            x: p.pos.x.floor() as i32,
            y: p.pos.y.floor() as i32,
            z: p.pos.z.floor() as i32,
            label: "PT_HOME_MARK".into(),
            gal: false,
        });
        let bx = p.pos.x.floor() as i32 + 5;
        let bz = p.pos.z.floor() as i32 + 3;
        let by = pw.world.top_at(bx, bz) + 1;
        drv.base_origin = [bx, by, bz];
        rec.capture(&mut commands, "ch1_start_wake", *sp.mode);
        drv.stage = 1;
        drv.stage_ticks = 0;
        return;
    }

    // ---------------- Stage 1: Main Questline 0..34 Driver ----------------
    if drv.stage == 1 {
        let stride = if rec.config.fast { 1 } else { 2 };
        if !drv.stage_ticks.is_multiple_of(stride) {
            return;
        }
        let Some(q) = pw.quests.current_quest() else {
            drv.stage = 90;
            drv.stage_ticks = 0;
            return;
        };

        let qid = q.id;
        rec.set_phase(format!("quest_{:02}_{qid}", pw.quests.idx + 1));

        let [bx, by, bz] = drv.base_origin;
        match qid {
            "q_wake" => {
                pw.flag_ev.write(FlagEvent {
                    flag: "checkedShip".into(),
                });
            }
            "q_carbon" | "q_sodium" | "q_stone" | "q_iron" | "q_fuel" | "q_antimatter"
            | "q_warp" | "q_frontier_metal" | "q_ship_alloy" => {
                if let Some(item) = q.item {
                    let have = p.inv.count_item(item);
                    if have < q.n {
                        p.inv.add_item(item, q.n - have);
                    }
                }
            }
            "q_furnace" => {
                place_block_and_machine(
                    &mut pw.world,
                    &mut commands,
                    &mut pw.quests,
                    [bx, by, bz],
                    "furnace",
                    0,
                );
            }
            "q_repair" => {
                if p.inv.count_item("iron") < 10 {
                    p.inv.add_item("iron", 10);
                }
                if p.inv.count_item("carbon") < 20 {
                    p.inv.add_item("carbon", 20);
                }
                p.inv.remove_item("iron", 10);
                p.inv.remove_item("carbon", 20);
                pw.flag_ev.write(FlagEvent {
                    flag: "shipRepaired".into(),
                });
            }
            "q_tech" => {
                p.inv.add_item("data", 4);
                let start_t = if rec.config.fast {
                    data::TECHS
                        .iter()
                        .find(|t| t.id == "metallurgy")
                        .map(|t| (t.time - 0.15).max(0.0))
                        .unwrap_or(0.0)
                } else {
                    0.0
                };
                pw.research.active = Some(("metallurgy".into(), start_t));
                drv.awaiting_research = Some("metallurgy".into());
                drv.stage_ticks = 0;
            }
            "q_auto" => {
                unlock_tech(&mut pw.research, "automation");
                pw.world
                    .set(bx + 1, by - 1, bz, data::block_by_key("iron_ore").id);
                place_block_and_machine(
                    &mut pw.world,
                    &mut commands,
                    &mut pw.quests,
                    [bx + 1, by, bz],
                    "miner",
                    0,
                );
            }
            "q_belt" => {
                for i in 0..6 {
                    place_block_and_machine(
                        &mut pw.world,
                        &mut commands,
                        &mut pw.quests,
                        [bx + 2 + i, by, bz],
                        "belt",
                        0,
                    );
                }
            }
            "q_power" => {
                unlock_tech(&mut pw.research, "power");
                place_block_and_machine(
                    &mut pw.world,
                    &mut commands,
                    &mut pw.quests,
                    [bx, by, bz + 1],
                    "solar",
                    0,
                );
                place_block_and_machine(
                    &mut pw.world,
                    &mut commands,
                    &mut pw.quests,
                    [bx + 1, by, bz + 1],
                    "solar",
                    0,
                );
            }
            "q_refinery" => {
                unlock_tech(&mut pw.research, "refining");
                place_block_and_machine(
                    &mut pw.world,
                    &mut commands,
                    &mut pw.quests,
                    [bx + 2, by, bz + 1],
                    "refinery",
                    0,
                );
                rec.capture(&mut commands, "ch1_factory_milestone", *sp.mode);
            }
            "q_launch" => {
                pw.save_ev.write(SaveEvent { quit_after: false });
                sp.game.fuel_loaded = 2;
                sp.ship.pos = sp.game.ship_pos + bevy::math::DVec3::Y * 50.0;
                sp.ship.speed = 38.0;
                *sp.mode = FlightMode::Atmo;
                pw.flag_ev.write(FlagEvent {
                    flag: "launched".into(),
                });
                rec.capture(&mut commands, "ch1_launch_atmo", *sp.mode);
            }
            "q_station" => {
                let saved = save::load_world("playthrough_test");
                rec.record_check(
                    "pitfall_A_mid_ch1_save_roundtrip",
                    saved.is_some(),
                    format!("mid_ch1_world_saved={}", saved.is_some()),
                );
                let st_pos = Vec3::from(sp.game.galaxy.station);
                let ship_pos = sp.ship.pos.as_vec3();
                let ship_yaw = sp.ship.yaw;
                let seed = sp.game.galaxy.seed;
                *sp.station_state =
                    station::begin_dock(&mut sp.mode, &ship_pos, ship_yaw, st_pos, seed);
                pw.flag_ev.write(FlagEvent {
                    flag: "docked".into(),
                });
                rec.capture(&mut commands, "ch1_station_docked", *sp.mode);
            }
            "q_trade" => {
                pw.quests.flags.insert("newPlanet".into(), true);
                p.credits = p.credits.saturating_add(1_000);
                pw.flag_ev.write(FlagEvent {
                    flag: "traded".into(),
                });
            }
            "q_explore" => {
                let reset_worked = !pw.quests.flags.get("newPlanet").copied().unwrap_or(false);
                rec.record_check(
                    "pitfall_B_premature_newPlanet_reset",
                    reset_worked,
                    format!(
                        "newPlanet_after_entering_q_explore={:?}",
                        pw.quests.flags.get("newPlanet")
                    ),
                );
                sp.station_state.phase = StationPhase::Idle;
                *sp.mode = FlightMode::Space;
                sp.land_ev.write(LandPlanetEvent {
                    pid: 1.min(sp.game.galaxy.planets.len().saturating_sub(1)),
                    archive_current: true,
                });
                pw.flag_ev.write(FlagEvent {
                    flag: "newPlanet".into(),
                });
            }
            "q_nuclear" => {
                unlock_tech(&mut pw.research, "nuclear");
                *sp.mode = FlightMode::Planet;
                place_block_and_machine(
                    &mut pw.world,
                    &mut commands,
                    &mut pw.quests,
                    [bx, by, bz + 2],
                    "reactor",
                    0,
                );
            }
            "q_leave" => {
                let neighbors = crate::space::neighbor_seeds(sp.game.galaxy.seed);
                let target_seed = neighbors.first().copied().unwrap_or(8888);
                sp.game.warp_lock = Some(WarpLock {
                    seed: target_seed,
                    name: format!("CH2-{target_seed}"),
                });
                let home = &sp.game.galaxy.planets[0];
                sp.ship.pos = (Vec3::from(home.pos) + Vec3::X * (home.radius + 450.0)).as_dvec3();
                *sp.warp = WarpAnim {
                    active: true,
                    t: crate::space::WARP_LAUNCH + crate::space::WARP_RIDE - 0.12,
                    seed: target_seed,
                    yaw: 0.0,
                    pitch: 0.0,
                    v0: 750.0,
                };
                *sp.mode = FlightMode::Warping;
                drv.awaiting_warp = true;
                drv.stage_ticks = 0;
                rec.capture(&mut commands, "ch1_warp_out", *sp.mode);
            }
            "q_local_grid" => {
                pw.save_ev.write(SaveEvent { quit_after: false });
                rec.record_check(
                    "pitfall_C_post_warp_landed_planet_guard",
                    sp.game.landed_planet == -1 && sp.game.galaxy_count >= 2,
                    format!(
                        "galaxy_count={} landed_planet={}",
                        sp.game.galaxy_count, sp.game.landed_planet
                    ),
                );
                *sp.mode = FlightMode::Planet;
                unlock_tech(&mut pw.research, "energy_storage");
                for i in 0..12 {
                    place_block_and_machine(
                        &mut pw.world,
                        &mut commands,
                        &mut pw.quests,
                        [bx + i, by, bz + 3],
                        "cable",
                        0,
                    );
                }
            }
            "q_battery" => {
                place_block_and_machine(
                    &mut pw.world,
                    &mut commands,
                    &mut pw.quests,
                    [bx, by, bz + 4],
                    "battery",
                    0,
                );
            }
            "q_geothermal" => {
                unlock_tech(&mut pw.research, "geothermal");
                pw.world
                    .set(bx + 1, by - 1, bz + 4, data::block_by_key("basalt").id);
                place_block_and_machine(
                    &mut pw.world,
                    &mut commands,
                    &mut pw.quests,
                    [bx + 1, by, bz + 4],
                    "geothermal",
                    0,
                );
                pw.day.0 = 0.88;
                rec.capture(&mut commands, "ch2_grid_geothermal", *sp.mode);
            }
            "q_exosuit" => {
                rec.record_check(
                    "pitfall_D_night_geothermal_power",
                    pw.power.generation >= 40.0 || pw.power.sat >= 0.5,
                    format!(
                        "night power gen={:.1}kW used={:.1}kW sat={:.2}",
                        pw.power.generation, pw.power.used, pw.power.sat
                    ),
                );
                pw.day.0 = 0.38;
                unlock_tech(&mut pw.research, "exosuit");
            }
            "q_defense" => {
                unlock_tech(&mut pw.research, "combat");
            }
            "q_turret" => {
                pw.quests.flags.insert("pirateDefeated".into(), true);
                place_block_and_machine(
                    &mut pw.world,
                    &mut commands,
                    &mut pw.quests,
                    [bx + 2, by, bz + 4],
                    "turret",
                    0,
                );
                rec.capture(&mut commands, "ch2_turret_defense", *sp.mode);
            }
            "q_pirate" => {
                if !drv.space_respawn_tested {
                    let reset_ok = !pw
                        .quests
                        .flags
                        .get("pirateDefeated")
                        .copied()
                        .unwrap_or(false);
                    rec.record_check(
                        "pitfall_E_premature_pirate_reset",
                        reset_ok,
                        format!(
                            "pirateDefeated_after_entering_q_pirate={:?}",
                            pw.quests.flags.get("pirateDefeated")
                        ),
                    );
                }
                if !drv.space_respawn_tested && !drv.awaiting_space_respawn {
                    *sp.mode = FlightMode::Space;
                    p.dead = true;
                    p.stats.hp = 0.0;
                    p.respawn_timer = 0.2;
                    drv.awaiting_space_respawn = true;
                    drv.space_respawn_tested = true;
                    drv.stage_ticks = 0;
                    return;
                }
                pw.flag_ev.write(FlagEvent {
                    flag: "pirateDefeated".into(),
                });
            }
            "q_habitat" => {
                *sp.mode = FlightMode::Planet;
                for dx in 0..4 {
                    for dz in 0..4 {
                        place_block_and_machine(
                            &mut pw.world,
                            &mut commands,
                            &mut pw.quests,
                            [bx + 4 + dx, by - 1, bz + 4 + dz],
                            "habitat_floor",
                            0,
                        );
                    }
                }
            }
            "q_colonization" => {
                unlock_tech(&mut pw.research, "colonization");
            }
            "q_colony_core" => {
                pw.quests.flags.insert("colonyOnline".into(), true);
                pw.world
                    .set(bx + 3, by - 1, bz + 5, data::block_by_key("basalt").id);
                place_block_and_machine(
                    &mut pw.world,
                    &mut commands,
                    &mut pw.quests,
                    [bx + 3, by, bz + 5],
                    "geothermal",
                    0,
                );
                place_block_and_machine(
                    &mut pw.world,
                    &mut commands,
                    &mut pw.quests,
                    [bx + 4, by, bz + 5],
                    "cable",
                    0,
                );
                let ent = place_block_and_machine(
                    &mut pw.world,
                    &mut commands,
                    &mut pw.quests,
                    [bx + 5, by, bz + 5],
                    "colony_core",
                    0,
                );
                drv.colony_ent = ent;
            }
            "q_colony_online" => {
                let reset_ok = !pw
                    .quests
                    .flags
                    .get("colonyOnline")
                    .copied()
                    .unwrap_or(false);
                rec.record_check(
                    "pitfall_F_premature_colony_reset",
                    reset_ok,
                    format!(
                        "colonyOnline_after_entering_q_colony_online={:?}",
                        pw.quests.flags.get("colonyOnline")
                    ),
                );
                for (e, m, mut st) in &mut pw.machines_q {
                    if Some(e) == drv.colony_ent && m.kind == MachineKind::ColonyCore {
                        for _ in 0..3 {
                            factory::machine_insert(m, &mut st, "oxygen_cell");
                            factory::machine_insert(m, &mut st, "medkit");
                            factory::machine_insert(m, &mut st, "biofiber");
                            factory::machine_insert(m, &mut st, "biofiber");
                        }
                        if rec.config.fast
                            && let MachineState::Colony(c) = &mut *st
                        {
                            c.prog = 0.998;
                            c.scan_t = 0.0;
                        }
                    }
                }
                drv.awaiting_colony_cycle = true;
                drv.stage_ticks = 0;
            }
            other => {
                rec.record_warn(
                    format!("unmapped_quest_{other}"),
                    format!(
                        "Quest `{other}` ({:?}) handled by generic fallback",
                        q.qtype
                    ),
                );
                match q.qtype {
                    QuestType::Collect => {
                        if let Some(item) = q.item {
                            p.inv.add_item(item, q.n);
                        }
                    }
                    QuestType::Place => {
                        if let Some(blk) = q.block {
                            for _ in 0..q.n.max(1) {
                                *pw.quests.placed.entry(blk.to_string()).or_insert(0) += 1;
                            }
                        }
                    }
                    QuestType::Tech => {
                        if let Some(t) = q.tech {
                            unlock_tech(&mut pw.research, t);
                        }
                    }
                    QuestType::Event => {
                        if let Some(f) = q.flag {
                            pw.flag_ev.write(FlagEvent { flag: f.into() });
                        }
                    }
                }
            }
        }
        return;
    }

    // ---------------- Stage 90: Frontier Guild & Final Save Verification ----------------
    if drv.stage == 90 {
        rec.set_phase("90_frontier_and_final_save");
        rec.record_check(
            "all_34_main_quests_completed",
            pw.quests.idx >= data::QUESTS.len(),
            format!("quests.idx={} / {}", pw.quests.idx, data::QUESTS.len()),
        );

        let seed = pw.world.seed;
        let rep_before = pw.quests.frontier.reputation;
        let mut order_delivered = false;
        if pw
            .quests
            .frontier
            .accept(0, seed, &pw.research.techs)
            .is_ok()
            && let Some(Some(cid)) = pw.quests.frontier.active.first().cloned()
            && let Some(c) = crate::frontier::CONTRACTS.iter().find(|c| c.id == cid)
        {
            p.inv.slots[35] = None;
            for &(item, n) in c.cargo {
                p.inv.add_item(item, n);
            }
            order_delivered = pw.quests.frontier.finish_order(0, &mut p).is_ok();
        }
        let biome = pw.world.biome().key;
        let s1 = pw.quests.frontier.scan(
            biome,
            Sample {
                seed,
                x: 0.0,
                z: 0.0,
            },
        );
        let s2 = pw.quests.frontier.scan(
            biome,
            Sample {
                seed,
                x: 100.0,
                z: 0.0,
            },
        );
        let s3 = pw.quests.frontier.scan(
            biome,
            Sample {
                seed,
                x: 0.0,
                z: 100.0,
            },
        );
        let mut survey_ok = false;
        if let Some((item, n, _)) = crate::frontier::survey_spec(biome) {
            p.inv.add_item(item, n);
            survey_ok = pw.quests.frontier.submit_survey(biome, &mut p).is_ok();
        }
        rec.record_check(
            "frontier_end_to_end_order_and_survey",
            order_delivered
                && s1
                && s2
                && s3
                && survey_ok
                && pw.quests.frontier.reputation > rep_before,
            format!(
                "order={order_delivered} scans=({s1},{s2},{s3}) survey={survey_ok} rep={rep_before}->{}",
                pw.quests.frontier.reputation
            ),
        );

        // Pitfall H: verify home planet map mark was archived across galaxy warp
        let mark_archived = sp.game.archives.values().any(|ga| {
            ga.marks
                .values()
                .any(|mv| mv.iter().any(|m| m.label == "PT_HOME_MARK"))
                || ga
                    .planets
                    .values()
                    .any(|pa| pa.marks.iter().any(|m| m.label == "PT_HOME_MARK"))
        });
        rec.record_check(
            "pitfall_H_map_marks_archived_across_warp",
            mark_archived,
            format!(
                "mark_archived={mark_archived} galaxies_archived={}",
                sp.game.archives.len()
            ),
        );

        // Pitfall I: Frontier Expedition route start + Starlight Relay turn
        let placed_snap = pw.quests.placed.clone();
        let exp_ok = pw
            .quests
            .frontier
            .start_route("shelter", &placed_snap)
            .is_ok();
        let st0 = &crate::frontier::relay::STATIONS[0];
        let mut relay_ok = false;
        if let Some(cell) = (0..25).find(|&c| st0.movable(c)) {
            relay_ok = pw
                .quests
                .frontier
                .play_relay(
                    0,
                    crate::frontier::relay::Play::Turn {
                        cell,
                        clockwise: true,
                    },
                    &mut p,
                )
                .is_ok();
        }
        rec.record_check(
            "pitfall_I_expedition_and_relay",
            exp_ok && relay_ok,
            format!("expedition_started={exp_ok} relay_turn={relay_ok}"),
        );

        // Pitfall J: Creative-mode isolation guard (must reject relay play and preserve survival state)
        let saved_diff = p.difficulty;
        let saved_rep = pw.quests.frontier.reputation;
        p.difficulty = data::Difficulty::Creative;
        let creative_blocked = pw
            .quests
            .frontier
            .play_relay(
                0,
                crate::frontier::relay::Play::Turn {
                    cell: 0,
                    clockwise: true,
                },
                &mut p,
            )
            .is_err();
        p.difficulty = saved_diff;
        let rep_intact = pw.quests.frontier.reputation == saved_rep;
        rec.record_check(
            "pitfall_J_creative_isolation_guard",
            creative_blocked && rep_intact,
            format!("creative_relay_blocked={creative_blocked} rep_intact={rep_intact}"),
        );

        pw.ui.close_panel();
        pw.save_ev.write(SaveEvent { quit_after: false });
        drv.stage = 95;
        drv.stage_ticks = 0;
        return;
    }

    if drv.stage == 95 && drv.stage_ticks >= 2 {
        let wd = save::load_world("playthrough_test");
        let cd = save::load_char("playthrough_tester");
        let final_save_ok = wd.is_some()
            && cd
                .as_ref()
                .is_some_and(|c| c.quest_idx >= data::QUESTS.len());
        rec.record_check(
            "final_completion_save_roundtrip",
            final_save_ok,
            format!(
                "world_saved={} char_quest_idx={}",
                wd.is_some(),
                cd.as_ref().map(|c| c.quest_idx).unwrap_or(0)
            ),
        );
        rec.begin_drain();
        drv.stage = 100;
    }
}

fn unlock_tech(research: &mut Research, id: &str) {
    if !research.techs.iter().any(|t| t == id) {
        research.techs.push(id.to_string());
    }
}
