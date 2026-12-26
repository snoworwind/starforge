//! A survey visits a fixed number of loaded chunks per frame. No chunk IO,
//! entity or material allocations, and memory is independent of ore density.
use super::{Player, Research, UiState, World, audio, data};
use crate::data::{CHUNK, WORLD_H};
use crate::world::lidx;
use bevy::prelude::*;

const MAX_RETURNS: usize = 24;
const CHUNKS_PER_FRAME: usize = 3;
const LIFETIME: f32 = 25.;
const COOLDOWN: f32 = 6.;
const PULSE_TIME: f32 = 1.4;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(crate) struct Echo {
    // Lexicographic tie break for repeatable selections at equal distance.
    d2: i32,
    pub cell: [i32; 3],
    pub block_id: u8,
}

impl Echo {
    pub fn center(self) -> Vec3 {
        IVec3::from_array(self.cell).as_vec3() + Vec3::splat(0.5)
    }
    fn valid(self, world: &World) -> bool {
        let [x, y, z] = self.cell;
        world.get(x, y, z) == self.block_id
    }
}

struct Sweep {
    origin: IVec3,
    range: i32,
    chunks: Vec<(i32, i32)>,
    targets: [bool; 256],
    closest: [Option<Echo>; 256],
    nearby: Vec<Echo>,
}

impl Sweep {
    fn new(origin: IVec3, range: i32) -> Self {
        let mut chunks = Vec::new();
        for cz in (origin.z - range).div_euclid(CHUNK)..=(origin.z + range).div_euclid(CHUNK) {
            for cx in (origin.x - range).div_euclid(CHUNK)..=(origin.x + range).div_euclid(CHUNK) {
                let dx = origin.x - origin.x.clamp(cx * CHUNK, (cx + 1) * CHUNK - 1);
                let dz = origin.z - origin.z.clamp(cz * CHUNK, (cz + 1) * CHUNK - 1);
                if dx * dx + dz * dz <= range * range {
                    chunks.push((cx, cz));
                }
            }
        }
        let mut targets = [false; 256];
        for b in data::BLOCKS {
            targets[b.id as usize] = b.ore
                || matches!(
                    b.key,
                    "sodium_plant" | "oxygen_plant" | "glow_shroom" | "crystal" | "amber"
                );
        }
        Self {
            origin,
            range,
            chunks,
            targets,
            closest: [None; 256],
            nearby: Vec::with_capacity(MAX_RETURNS + 1),
        }
    }

    fn visit(&mut self, world: &World) -> bool {
        // Clear only slots used by the previous bin. Most bins have 0-2
        // resources, so touching 256 entries per bin would dominate the work.
        let mut local: [Option<Echo>; 256] = [None; 256];
        let mut touched = [0_u8; 256];
        for _ in 0..CHUNKS_PER_FRAME {
            let Some((cx, cz)) = self.chunks.pop() else {
                break;
            };
            let Some(chunk) = world.get_chunk(cx, cz) else {
                continue;
            };
            let lo = (self.origin.y - 24).max(1);
            let hi = (self.origin.y + 16).min(WORLD_H - 1);
            // One representative of each resource per 4x4 column. A solid
            // vein cannot fill the survey with adjacent voxels.
            for z0 in (0..CHUNK).step_by(4) {
                for x0 in (0..CHUNK).step_by(4) {
                    let mut count = 0;
                    for z in z0..z0 + 4 {
                        for x in x0..x0 + 4 {
                            let wx = cx * CHUNK + x;
                            let wz = cz * CHUNK + z;
                            let horizontal =
                                (wx - self.origin.x).pow(2) + (wz - self.origin.z).pow(2);
                            if horizontal > self.range * self.range {
                                continue;
                            }
                            for y in lo..=hi {
                                let id = chunk.cell(lidx(x, y, z));
                                if !self.targets[id as usize] {
                                    continue;
                                }
                                let d2 = horizontal + (y - self.origin.y).pow(2);
                                let hit = Echo {
                                    d2,
                                    cell: [wx, y, wz],
                                    block_id: id,
                                };
                                let slot = &mut local[id as usize];
                                if slot.is_none() {
                                    touched[count] = id;
                                    count += 1;
                                }
                                if slot.is_none_or(|old| hit < old) {
                                    *slot = Some(hit);
                                }
                            }
                        }
                    }
                    for &id in &touched[..count] {
                        if let Some(hit) = local[id as usize].take() {
                            self.offer(hit);
                        }
                    }
                }
            }
        }
        self.chunks.is_empty()
    }

    fn offer(&mut self, hit: Echo) {
        let slot = &mut self.closest[hit.block_id as usize];
        if slot.is_none_or(|old| hit < old) {
            *slot = Some(hit);
        }
        let i = self.nearby.partition_point(|other| *other < hit);
        if i < MAX_RETURNS {
            self.nearby.insert(i, hit);
            self.nearby.truncate(MAX_RETURNS);
        }
    }

    fn finish(self) -> Vec<Echo> {
        let mut hits: Vec<_> = self.closest.into_iter().flatten().collect();
        hits.sort_unstable();
        hits.truncate(MAX_RETURNS);
        for hit in self.nearby {
            if hits.len() == MAX_RETURNS {
                break;
            }
            if !hits.contains(&hit) {
                hits.push(hit);
            }
        }
        hits.sort_unstable();
        hits
    }
}

#[derive(Resource, Default)]
pub struct ScanState {
    pub cd: f32,
    pub(crate) echoes: Vec<Echo>,
    pub(crate) remaining: f32,
    selected: Option<u8>,
    sweep: Option<Box<Sweep>>,
    origin: Vec3,
    range: f32,
}

impl ScanState {
    pub(crate) fn focus(&self) -> Option<Echo> {
        let id = self.selected?;
        self.echoes.iter().copied().find(|hit| hit.block_id == id)
    }

    // Each press visits a new species of resource in nearest-first order.
    // The last step clears the bearing without discarding the minimap.
    fn cycle(&mut self) {
        let mut visited = [false; 256];
        let mut next = self.selected.is_none();
        for hit in &self.echoes {
            let id = hit.block_id;
            if std::mem::replace(&mut visited[id as usize], true) {
                continue;
            }
            if next {
                self.selected = Some(id);
                return;
            }
            next = self.selected == Some(id);
        }
        self.selected = None;
    }

    pub(crate) fn calibrated(&self, cell: [i32; 3], id: u8) -> bool {
        self.selected == Some(id)
            && self.echoes.iter().any(|echo| {
                echo.block_id == id
                    && (IVec3::from_array(echo.cell) - IVec3::from_array(cell))
                        .as_vec3()
                        .length_squared()
                        <= 9.
            })
    }

    /// xz origin, radius and gain, in the same unwrapped frame as the
    /// streamed surface. The wave travels exactly the researched range.
    pub(crate) fn wave(&self) -> Vec4 {
        let t = (COOLDOWN - self.cd) / PULSE_TIME;
        if !(0.0..1.).contains(&t) || self.range == 0. {
            return Vec4::ZERO;
        }
        Vec4::new(
            self.origin.x,
            self.origin.z,
            self.range * t,
            (1. - t.powi(4)).max(0.),
        )
    }

    pub(crate) fn busy(&self) -> bool {
        self.sweep.is_some()
    }

    fn expire(&mut self, dt: f32, world: &World) {
        self.cd = (self.cd - dt).max(0.);
        self.remaining = (self.remaining - dt).max(0.);
        if self.remaining == 0. {
            self.echoes.clear();
        }
        self.echoes.retain(|hit| hit.valid(world));
        if self.selected.is_some() && self.focus().is_none() {
            self.selected = self.echoes.first().map(|e| e.block_id);
        }
    }
}

pub(super) fn scan_system(
    keys: Res<ButtonInput<KeyCode>>,
    mut state: ResMut<ScanState>,
    time: Res<Time>,
    mut player: Query<&mut Player>,
    ui: Res<UiState>,
    world: Res<World>,
    research: Res<Research>,
    mut commands: Commands,
    sfx: Res<audio::Sfx>,
    mut quests: ResMut<crate::quests::Quests>,
    mut screen: Option<ResMut<crate::screen_fx::ScreenFx>>,
    mode: Res<crate::space::FlightMode>,
    focus: super::InputFocus,
) {
    let Ok(mut p) = player.single_mut() else {
        return;
    };
    // Coordinates discontinuously change when the player crosses a cube
    // face. Never carry the wave or a mining bonus into the new chart.
    if state.range > 0. && state.origin.xz().distance_squared(p.pos.as_vec3().xz()) > 256. * 256. {
        *state = ScanState::default();
    }
    if p.dead || *mode != crate::space::FlightMode::Planet {
        if state.range != 0. {
            *state = ScanState::default();
        }
        return;
    }
    state.expire(time.delta_secs(), &world);
    let can_input = !focus.blocked(&ui)
        && quests.dialog.is_none()
        && quests.side_dialog.is_none()
        && !keys.any_pressed([KeyCode::ControlLeft, KeyCode::ControlRight]);
    if can_input && keys.just_pressed(KeyCode::KeyY) && !state.echoes.is_empty() {
        state.cycle();
        audio::play(&mut commands, sfx.click.clone(), 0.35, Some(1.15));
    }
    if can_input && keys.just_pressed(KeyCode::KeyC) && state.cd <= 0. && !state.busy() {
        let range = if research.techs.iter().any(|t| t == "scan2") {
            80
        } else if research.techs.iter().any(|t| t == "scan1") {
            48
        } else {
            24
        };
        let origin = p.pos.as_vec3();
        *state = ScanState {
            cd: COOLDOWN,
            origin,
            range: range as f32,
            sweep: Some(Box::new(Sweep::new(origin.floor().as_ivec3(), range))),
            ..default()
        };
        if !p.creative() {
            let sample = crate::frontier::Sample {
                seed: world.seed,
                x: origin.x,
                z: origin.z,
            };
            let biome = world.biome();
            if quests.frontier.scan(biome.key, sample) {
                let count = quests.frontier.samples[biome.key].len();
                p.toast(format!("{} · 调查 {count}/3 · L 打开生态图鉴", biome.name));
            }
            if let Some(text) = quests
                .frontier
                .post_scan_hint(world.seed, origin.x, origin.z)
            {
                p.toast(text);
            }
        }
        audio::play(&mut commands, sfx.scan.clone(), 0.6, None);
        if let Some(screen) = screen.as_deref_mut() {
            screen.scanned();
        }
    }
    if let Some(work) = &mut state.sweep
        && work.visit(&world)
        && let Some(work) = state.sweep.take()
    {
        state.echoes = work.finish();
        state.remaining = LIFETIME;
        state.expire(0., &world);
        state.cycle();
        if state.echoes.is_empty() {
            p.toast(format!("{:.0} m 内未探测到资源", state.range));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::ids;

    /// Fixed 11x11 chunk fixture. Generation, logging and initialization
    /// of the percentile arrays stay outside the measured interval.
    #[test]
    #[ignore = "benchmark only, run alone with --release"]
    fn benchmark_survey() {
        use std::{hint::black_box, time::Instant};
        let mut world = World::new(11, "lush", 5);
        for cz in -5..=5 {
            for cx in -5..=5 {
                world.ensure_chunk(cx, cz);
            }
        }
        for y in [35, 18] {
            let origin = IVec3::new(0, y, 0);
            let steps = Sweep::new(origin, 80)
                .chunks
                .len()
                .div_ceil(CHUNKS_PER_FRAME);
            let mut samples = Vec::with_capacity(100 * steps);
            let mut total = Vec::with_capacity(100);
            for i in 0..110 {
                let start = Instant::now();
                let mut previous = start;
                let mut sweep = Sweep::new(origin, 80);
                while !sweep.visit(black_box(&world)) {
                    if i >= 10 {
                        samples.push(previous.elapsed());
                    }
                    previous = Instant::now();
                }
                let hits = black_box(sweep.finish());
                if i >= 10 {
                    samples.push(previous.elapsed());
                    total.push(start.elapsed());
                }
                assert_eq!(hits.len(), MAX_RETURNS);
            }
            assert_eq!(samples.len(), steps * total.len());
            samples.sort_unstable();
            total.sort_unstable();
            println!(
                "survey seed=11 y={y} steps={steps} total_p50={:?} step_p50={:?} step_p95={:?}",
                total[50],
                samples[samples.len() / 2],
                samples[samples.len() * 95 / 100]
            );
        }
    }

    #[test]
    fn dense_fields_preserve_rare_resources_and_stable_ties() {
        let run = |reverse: bool| {
            let mut sweep = Sweep::new(IVec3::ZERO, 80);
            for i in 0..2000 {
                let x = if reverse { 1999 - i } else { i };
                sweep.offer(Echo {
                    cell: [x, 0, 0],
                    d2: x / 2,
                    block_id: ids::IRON_ORE,
                });
            }
            sweep.offer(Echo {
                cell: [0, 0, 70],
                d2: 4900,
                block_id: ids::GOLD_ORE,
            });
            sweep.finish()
        };
        let hits = run(false);
        assert_eq!(hits, run(true));
        assert_eq!(hits.len(), MAX_RETURNS);
        assert_eq!(hits.last().unwrap().block_id, ids::GOLD_ORE);
        assert_eq!(hits.first().unwrap().cell, [0, 0, 0]);
    }

    #[test]
    fn survey_work_is_bounded_and_never_loads_unavailable_chunks() {
        let world = World::new(11, "lush", 5);
        let mut work = Sweep::new(IVec3::new(-17, 470, 15), 80);
        let count = work.chunks.len();
        assert!(count <= 121);
        for i in 1..=count.div_ceil(CHUNKS_PER_FRAME) {
            let done = work.visit(&world);
            assert_eq!(
                work.chunks.len(),
                count.saturating_sub(i * CHUNKS_PER_FRAME)
            );
            assert_eq!(done, work.chunks.is_empty());
        }
        assert!(world.chunks.is_empty());
        assert!(work.finish().is_empty());
    }

    #[test]
    fn survey_handles_negative_coordinates_mining_expiry_and_type_selection() {
        let mut world = World::new(11, "lush", 5);
        world.ensure_chunk(-1, 0);
        world.set(-2, 491, 1, ids::IRON_ORE);
        world.set(-12, 491, 1, ids::IRON_ORE);
        world.set(-9, 491, 2, ids::GOLD_ORE);
        let mut work = Sweep::new(IVec3::new(-1, 492, 1), 24);
        while !work.visit(&world) {}
        let mut scan = ScanState {
            echoes: work.finish(),
            remaining: LIFETIME,
            ..default()
        };
        scan.cycle();
        assert_eq!(scan.focus().unwrap().cell, [-2, 491, 1]);
        assert!(scan.calibrated([-3, 491, 1], ids::IRON_ORE));
        assert!(!scan.calibrated([-3, 491, 1], ids::GOLD_ORE));
        assert!(!scan.calibrated([-6, 491, 1], ids::IRON_ORE));
        scan.cycle();
        assert_eq!(scan.focus().unwrap().block_id, ids::GOLD_ORE);
        scan.cycle();
        assert!(scan.focus().is_none());
        scan.cycle();
        world.set(-2, 491, 1, ids::AIR);
        scan.expire(0.1, &world);
        assert_eq!(scan.focus().unwrap().cell, [-12, 491, 1]);
        scan.expire(LIFETIME, &world);
        assert!(scan.focus().is_none());
        assert!(scan.echoes.is_empty());
    }

    #[test]
    fn visual_front_respects_research_range_and_finishes() {
        let mut scan = ScanState {
            origin: Vec3::new(3., 9., -8.),
            cd: COOLDOWN - PULSE_TIME * 0.5,
            range: 80.,
            ..default()
        };
        assert!(scan.wave().distance(Vec4::new(3., -8., 40., 0.9375)) < 1e-4);
        scan.cd = 0.;
        assert_eq!(scan.wave(), Vec4::ZERO);
    }
}
