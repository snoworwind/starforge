//! Voxel world: chunk storage, deterministic terrain generation, meshing, raycasting.
pub(crate) mod ecology;
mod foliage;
mod geology;
pub(crate) mod lod_cache;
mod settlement;

use crate::art::catalog::{self, SurfaceMaterialId};
use crate::data::{self, Biome, CHUNK, SEA, WORLD_H, ids};
use crate::rng::{Noise2, Rng, hash2, vnoise3};
use crate::schedule::{GameSet, GameState, ground_scene_mode};
use crate::space::FlightMode;
use crate::structures::{
    DEFAULT_PLAN_CACHE_CAPACITY, GENERATOR_VERSION_LEGACY, LegacyLayout, PlanAabb, PlanCache,
    PlanStats, StreamSeeds, StructurePlan, StructureStream, cell_range_for_rect,
    plan_search_margin,
};
use bevy::camera::primitives::Aabb;
use bevy::camera::visibility::{NoAutoAabb, NoFrustumCulling};
use bevy::math::Vec3;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use std::collections::HashMap;

use bevy::tasks::{AsyncComputeTaskPool, Task, futures::check_ready};
use horizon_core::geometry::{Vec3 as HVec3, VoxelShape};
use horizon_core::position::BlockPos;
use horizon_simd::{Simd, WithSimd};
use horizon_world::world_ray::{RayBlockMode, RayFluidMode, RayResult, RayWorld, clip_world};
use std::sync::Arc;

pub const CHUNK_CELLS: usize = (CHUNK * CHUNK * WORLD_H) as usize;
// Natural terrain and construction share the same vertical range.
const TERRAIN_H: i32 = WORLD_H;
const TERRAIN_CELLS: usize = (CHUNK * CHUNK * TERRAIN_H) as usize;
pub const GEN_R: i32 = 17;
pub const MESH_R: i32 = 16;
pub const UNLOAD_R: i32 = 19;
pub const GEN_BUDGET: usize = 4;
pub const MESH_BUDGET: usize = 2;

/// 结构（村庄/遗迹）生成格尺寸：无限地表下按格确定性子生成（Minecraft 式）。
/// 格远大于结构最大半径（~20 格），查询时 ±1 格边界即可覆盖跨格结构。
pub const STRUCT_CELL_X: i32 = 640;
pub const STRUCT_CELL_Z: i32 = 320;
/// 每格含结构的概率（≈ 原版 ±1300×±440 内 3 个的密度，略密）。
const STRUCT_P: f32 = 0.35;

/// Local streaming coordinates include the unfolded halo of the current face.
pub fn cf(v: impl Into<f64>) -> i32 {
    (v.into() / f64::from(CHUNK)).floor() as i32
}
/// Collision-free 64-bit chunk key packing full i32 (cx, cz) coordinates.
#[inline]
pub fn ckey(cx: i32, cz: i32) -> i64 {
    ((cx as i64) << 32) | (cz as u32 as i64)
}
pub fn strkey(cx: i32, cz: i32) -> String {
    format!("{cx},{cz}")
}
/// Index into chunk data: (lx, y, lz) -> y*256 + lz*16 + lx
#[inline]
pub fn lidx(lx: i32, y: i32, lz: i32) -> usize {
    (y * 256 + lz * 16 + lx) as usize
}

/// Character axes (planet personality) — computed from seed.
#[derive(Clone, Copy, Debug)]
pub struct CharAxes {
    pub rugged: f32,
    pub temp: f32,
    pub wet: f32,
}

/// Shared placement data for settlements and ruins.
pub use crate::structures::LegacyLayout as Structure;

/// Immutable per-world generation context.
pub struct WorldGen {
    pub seed: u32,
    pub biome: &'static Biome,
    pub noise: Noise2,
    pub axes: CharAxes,
    /// 格哈希结构的惰性缓存（G01：有界容量 + 淘汰；键为 cell 坐标）。
    /// 村庄格的 on_land/hut 生成较重，缓存避免每个邻块重复计算。
    struct_cache: PlanCache,
}

/// Horizon SIMD 16-column terrain height clamper (`horizon_simd::WithSimd`).
/// Dispatches to AVX-512 / AVX2 / NEON / scalar at runtime to clamp a full
/// 16-column chunk row into `the build range` in vectorized chunks.
struct ClampHeightRowSimd([f32; 16]);

impl WithSimd for ClampHeightRowSimd {
    type Output = [i32; 16];
    fn with_simd<S: Simd>(self, s: S) -> [i32; 16] {
        let mut out = [0.0f32; 16];
        let lo = s.splat_f32(3.0);
        let hi = s.splat_f32((TERRAIN_H - 8) as f32);
        let lanes = S::F32_LANES;
        let mut i = 0usize;
        while i + lanes <= 16 {
            let v = s.load_f32(&self.0[i..]);
            let v = s.select_f32(s.cmp_lt_f32(v, lo), lo, v);
            let v = s.select_f32(s.cmp_gt_f32(v, hi), hi, v);
            s.store_f32(&mut out[i..], v);
            i += lanes;
        }
        while i < 16 {
            out[i] = self.0[i].clamp(3.0, (TERRAIN_H - 8) as f32);
            i += 1;
        }
        let mut res = [0i32; 16];
        for j in 0..16 {
            res[j] = out[j] as i32;
        }
        res
    }
}

/// Public entry point for SIMD-clamped 16-column terrain rows (also used by `/bench`).
#[inline]
pub fn simd_clamp_height_row(raw: [f32; 16]) -> [i32; 16] {
    horizon_simd::dispatch(ClampHeightRowSimd(raw))
}

impl WorldGen {
    pub fn new(seed: u32, biome: &'static Biome) -> Self {
        let mut rnd = Rng::new(seed ^ 0xA45C1);
        let axes = CharAxes {
            rugged: 0.72 + rnd.next() * 0.56,
            temp: rnd.next(),
            wet: rnd.next(),
        };
        let noise = Noise2::new(seed);
        Self {
            seed,
            biome,
            noise,
            axes,
            struct_cache: PlanCache::new(DEFAULT_PLAN_CACHE_CAPACITY),
        }
    }

    pub fn sea(&self) -> i32 {
        SEA + self.biome.sea_lift
    }

    // ---------- terrain operators ----------

    fn warp_xz(&self, wx: f32, wz: f32, amount: f32) -> (f32, f32) {
        let n = &self.noise;
        (
            wx + n.fbm2(wx * 0.0021 + 7.3, wz * 0.0021 - 2.1, 3, 2.0, 0.5) * amount,
            wz + n.fbm2(wx * 0.0021 - 3.7, wz * 0.0021 + 9.1, 3, 2.0, 0.5) * amount,
        )
    }

    fn crater_field(
        &self,
        wx: f32,
        wz: f32,
        cell: i32,
        chance: f32,
        r0: f32,
        r1: f32,
        rim: f32,
        floor: f32,
    ) -> f32 {
        let cx = (wx / cell as f32).floor();
        let cz = (wz / cell as f32).floor();
        let mut rnd = hash2(cx as i32, cz as i32, 0xCEA7, self.seed);
        if rnd.next() > chance {
            return 0.0;
        }
        let dx = (wx - (cx + 0.15 + rnd.next() * 0.7) * cell as f32) / cell as f32;
        let dz = (wz - (cz + 0.15 + rnd.next() * 0.7) * cell as f32) / cell as f32;
        let r0 = r0 * (0.6 + rnd.next() * 0.8);
        let r1 = r1 * (0.6 + rnd.next() * 0.8);
        let d = (dx * dx + dz * dz).sqrt();
        if d > r1 {
            return 0.0;
        }
        if d < r0 {
            return -floor * (1.0 - (d / r0) * 0.25);
        }
        let t = (d - r0) / (r1 - r0).max(1e-4);
        rim * (t * std::f32::consts::PI).sin()
    }

    fn spire_field(&self, wx: f32, wz: f32, freq: f32, th: f32, gain: f32, cap: f32) -> f32 {
        let b = self.noise.fbm2(wx * freq, wz * freq, 4, 2.0, 0.5);
        let m = (b - th).max(0.0);
        (m * m * gain).min(cap)
    }

    fn hex_dome(&self, wx: f32, wz: f32, cell: f32) -> f32 {
        let q = (0.577_350_26 * wx - wz / 3.0) / cell;
        let r = (0.666_666_7 * wz) / cell;
        let hq = q.round();
        let hr = r.round();
        let d = (q - hq)
            .abs()
            .max((r - hr).abs())
            .max(((q - hq) + (r - hr)).abs());
        let b = (1.0 - d * 1.35).max(0.0);
        b * b * 18.0
    }

    pub(crate) fn float_island_at(&self, wx: f32, wz: f32) -> Option<(i32, i32)> {
        let (wx, wz) = crate::cube::sample(wx, wz);
        let n = &self.noise;
        let mask = n.fbm2(wx * 0.0045, wz * 0.0045, 4, 2.0, 0.5) * 0.5 + 0.5;
        if !(0.62..=0.78).contains(&mask) {
            return None;
        }
        let body = n.fbm2(wx * 0.011 + 31.0, wz * 0.011 - 17.0, 4, 2.0, 0.5) * 0.5 + 0.5;
        let thick = ((body - 0.35).max(0.0) * 14.0 + 3.0) as i32;
        Some(((54.0 + mask * 20.0) as i32, thick))
    }

    /// Terrain height (blocks) at (wx, wz), with headroom for trees.
    pub fn height_at(&self, wx: f32, wz: f32) -> i32 {
        let (wx, wz) = crate::cube::sample(wx, wz);
        if self.biome.key == "lush" {
            return self.origin(wx, wz).0;
        }
        let ch = self.axes;
        let rugged = ch.rugged;
        let t = self.biome.terrain;
        let n = &self.noise;
        let h = match t {
            "dunes" => {
                let (q0, q1) = self.warp_xz(wx, wz, 210.0);
                let base = n.fbm2(q0 * 0.0052, q1 * 0.0052, 5, 2.0, 0.5) * 0.5 + 0.5;
                let ripple = (wx * 0.016 + n.fbm2(wx * 0.004, wz * 0.004, 3, 2.0, 0.5) * 2.6).sin();
                SEA as f32 - 2.0
                    + base * 24.0 * rugged
                    + ripple * ripple * 7.0 * rugged
                    + self.crater_field(wx, wz, 90, 0.12, 0.16, 0.38, 10.0, 10.0)
            }
            "mesa" => {
                let (q0, q1) = self.warp_xz(wx, wz, 150.0);
                let steps = 3.0 + (ch.temp * 2.0).floor();
                let mut v = n.fbm2(q0 * 0.0042, q1 * 0.0042, 5, 2.0, 0.5) * 0.5 + 0.5;
                v = (v * steps).round() / steps;
                SEA as f32 - 8.0
                    + v * 44.0 * rugged
                    + n.fbm2(wx * 0.05, wz * 0.05, 3, 2.0, 0.5) * 2.0
            }
            "volcanic" => {
                let (q0, q1) = self.warp_xz(wx, wz, 130.0);
                let b = n.fbm2(q0 * 0.0065, q1 * 0.0065, 5, 2.0, 0.5);
                let ridge =
                    (1.0 - n.fbm2(q0 * 0.0105 + 40.0, q1 * 0.0105, 4, 2.0, 0.5).abs() * 1.7 - 0.18)
                        .max(0.0);
                let basin = n.fbm2(wx * 0.006 + 55.0, wz * 0.006 - 21.0, 2, 2.0, 0.5) * 0.5 + 0.5;
                SEA as f32 - 10.0
                    + ridge * 26.0 * rugged
                    + b * 10.0
                    + (basin - 0.5) * 20.0
                    + self.spire_field(wx, wz, 0.008, 0.58, 37.0, 24.0) * rugged
                    + self.crater_field(wx, wz, 110, 0.3, 0.14, 0.34, 13.0, 16.0)
            }
            "archipelago" => {
                // Signed shelf height. Keep the shoreline slope continuous and
                // reserve the steeper relief for the interior of large islands.
                let (qx, qz) = self.warp_xz(wx, wz, 48.0);
                let shelf = n.fbm2(qx * 0.0038, qz * 0.0038, 4, 2.0, 0.46);
                let coast = n.fbm2(wx * 0.014, wz * 0.014, 3, 2.0, 0.48);
                let d = shelf - 0.155;
                let inland = d.max(0.0);
                let terrain = d * 33.0 + inland * inland * 28.0 * rugged + coast * 4.0;
                // Ensure the landing search around (96,96) has dry ground.
                // Blend the headland into the noise field below the shoreline.
                let r2 = ((wx - 96.0) / 56.0).powi(2) + ((wz - 96.0) / 44.0).powi(2);
                let headland = 8.0 - 12.0 * r2 + coast * 6.0;
                self.sea() as f32 + terrain.max(headland)
            }
            "glacial" => {
                let b = n.fbm2(wx * 0.0042, wz * 0.0042, 4, 2.0, 0.5) * 0.5 + 0.5;
                let ridge = 1.0 - n.fbm2(wx * 0.008 + 9.0, wz * 0.008, 4, 2.0, 0.5).abs();
                SEA as f32 - 2.0 + b * 14.0 * rugged + ridge.powf(3.0) * 26.0 * rugged
            }
            "flats" => {
                let b = n.fbm2(wx * 0.004, wz * 0.004, 4, 2.0, 0.5) * 0.5 + 0.5;
                SEA as f32 - 1.0
                    + (b - 0.5) * 10.0 * rugged
                    + self.crater_field(wx, wz, 120, 0.22, 0.12, 0.3, 7.0, 9.0)
            }
            "swamp" => {
                let (q0, q1) = self.warp_xz(wx, wz, 180.0);
                let b = n.fbm2(q0 * 0.0038, q1 * 0.0038, 4, 2.0, 0.5) * 0.5 + 0.5;
                let v = n.fbm2(wx * 0.004 + 9.0, wz * 0.004, 2, 2.0, 0.5) * 0.5 + 0.5;
                let m = ((v - 0.48) / 0.19).max(0.0);
                SEA as f32 - 1.0
                    + (b - 0.5) * 10.0 * rugged
                    + (wx * 0.013 + wz * 0.021).sin() * 1.6
                    + m.powf(1.5) * 20.0 * rugged
            }
            "shatter" => {
                let (q0, q1) = self.warp_xz(wx, wz, 90.0);
                let ridge = 1.0 - n.fbm2(q0 * 0.009 + 17.0, q1 * 0.009, 4, 2.0, 0.5).abs();
                let mut v = ridge.powf(1.4) * 40.0 * rugged;
                v = (v / 7.0).round() * 7.0;
                SEA as f32 - 6.0 + v + n.fbm2(wx * 0.05, wz * 0.05, 3, 2.0, 0.5) * 2.0
            }
            "hive" => {
                let b = n.fbm2(wx * 0.004, wz * 0.004, 4, 2.0, 0.5) * 0.5 + 0.5;
                SEA as f32 - 2.0
                    + (b - 0.5) * 12.0 * rugged
                    + self.hex_dome(wx, wz, 34.0) * (0.8 + ch.wet * 0.5)
            }
            "alien" => {
                let (q0, q1) = self.warp_xz(wx, wz, 160.0);
                let b = n.fbm2(q0 * 0.0055, q1 * 0.0055, 5, 2.0, 0.5);
                let spire = (n.fbm2(q0 * 0.012, q1 * 0.012, 4, 2.0, 0.5) - 0.45)
                    .max(0.0)
                    .powf(1.6);
                SEA as f32 - 6.0 + (b * 0.5 + 0.5) * 18.0 * rugged + spire * 44.0 * rugged
            }
            _ => {
                // continental
                let (q0, q1) = self.warp_xz(wx, wz, 72.0);
                let b = n.fbm2(q0 * 0.005, q1 * 0.005, 5, 2.0, 0.5);
                SEA as f32 - 5.0
                    + (b * 0.5 + 0.5) * 30.0 * rugged
                    + n.fbm2(wx * 0.05, wz * 0.05, 3, 2.0, 0.5) * 3.5
            }
        };
        let amp: f32 = match t {
            "continental" => 12.0,
            "dunes" => 8.0,
            "mesa" => 8.0,
            "volcanic" => 4.0,
            "glacial" => 8.0,
            "flats" => 4.0,
            "shatter" => 6.0,
            "hive" => 6.0,
            "alien" => 6.0,
            "archipelago" => 0.0,
            "swamp" => 3.0,
            _ => 12.0,
        };
        let h = h + n.fbm2(wx * 0.0028, wz * 0.0028, 2, 2.0, 0.5) * amp * rugged;
        (crate::cube::elevation(wx, wz, self.relief(wx, wz, h), self.sea(), self.seed) as i32)
            .clamp(3, TERRAIN_H - 9)
    }

    /// Sub-biome index + definition for a column.
    pub fn sub_at(&self, wx: f32, wz: f32) -> Option<(&'static str, f32, f32)> {
        let (wx, wz) = crate::cube::sample(wx, wz);
        if self.biome.key == "lush" {
            return Some(self.origin(wx, wz).1.profile());
        }
        if self.biome.key == "volcanic" {
            // Wind-stretched ash deposits broken by narrower cooled flows.
            // Use the same world field for voxel, map and horizon samples.
            let dust = self.noise.fbm2(
                wx * 0.010 + wz * 0.004,
                wz * 0.018 - wx * 0.008,
                3,
                2.02,
                0.46,
            );
            return Some(if dust > 0.20 {
                ("ash", 0., 0.22)
            } else if dust < -0.29 {
                ("obsidian", 0., 0.)
            } else {
                ("basalt", 0., 0.35)
            });
        }
        let sub = self.biome.sub;
        if sub.is_empty() {
            return None;
        }
        let ch = self.axes;
        let m = self.noise.fbm2(
            wx * 0.0016 + ch.temp * 91.0,
            wz * 0.0016 - ch.wet * 57.0,
            3,
            2.0,
            0.5,
        ) * 0.5
            + 0.5;
        let idx = ((m * sub.len() as f32) as usize).clamp(0, sub.len() - 1);
        let s = sub[idx];
        if s.0.is_empty() && s.1 == 0.0 && s.2 == 0.0 {
            return None;
        }
        Some(s)
    }

    /// Cave test. `cave_type` = biome.caves or default "standard".
    pub fn is_cave(&self, wx: f32, y: f32, wz: f32) -> bool {
        let t = self.biome.caves.unwrap_or("standard");
        match t {
            "lava_tubes" => {
                let a = vnoise3(wx * 0.07, y * 0.11, wz * 0.07, 0xCAFE11, self.seed);
                let b = vnoise3(wx * 0.07, y * 0.11, wz * 0.07, 0xCAFE12, self.seed);
                (a - 0.5).abs() < 0.07 && (b - 0.5).abs() < 0.07
                    || vnoise3(wx * 0.03, y * 0.06, wz * 0.03, 0xCAFE13, self.seed) > 0.88
            }
            "ice" => {
                let a = vnoise3(wx * 0.04, y * 0.06, wz * 0.04, 0xCAFE21, self.seed);
                let b = vnoise3(wx * 0.04, y * 0.06, wz * 0.04, 0xCAFE22, self.seed);
                (a - 0.5).abs() < 0.055 && (b - 0.5).abs() < 0.055
            }
            "geodes" => {
                let cell = 26.0;
                let gx = (wx / cell).floor();
                let gz = (wz / cell).floor();
                let mut rnd = hash2(gx as i32, gz as i32, 0x6E0D, self.seed);
                if rnd.next() > 0.55 {
                    return false;
                }
                let cx = gx * cell + 13.0;
                let cz = gz * cell + 13.0;
                let cy = 18.0 + rnd.next() * 26.0;
                let rad = 3.0 + rnd.next() * 4.0;
                let dx = wx - cx;
                let dy = y - cy;
                let dz = wz - cz;
                dx * dx + dy * dy + dz * dz < rad * rad
            }
            "swamp_caves" => vnoise3(wx * 0.05, y * 0.09, wz * 0.05, 0xCAFE31, self.seed) > 0.8,
            _ => {
                let a = vnoise3(wx * 0.045, y * 0.075, wz * 0.045, 0xCAFE01, self.seed);
                // Sample the second tunnel field only within the first band.
                (a - 0.5).abs() < 0.05
                    && (vnoise3(wx * 0.045, y * 0.075, wz * 0.045, 0xCAFE02, self.seed) - 0.5).abs()
                        < 0.05
                    || vnoise3(wx * 0.024, y * 0.045, wz * 0.024, 0xCAFE03, self.seed) > 0.855
            }
        }
    }

    /// Tree test for a column. Returns (ground h, trunk height, rng) if a tree grows here.
    pub fn tree_at(&self, wx: i32, wz: i32, tree_mul: f32) -> Option<(i32, i32, Rng)> {
        self.tree_sample(wx, wz, tree_mul, None)
    }

    pub(crate) fn tree_probability(&self, tree_mul: f32) -> f32 {
        let density_boost = if self.biome.key == "lush" { 2.2 } else { 1.0 };
        self.biome.trees * tree_mul * density_boost
    }

    /// Secondary anchors in a two-cell LOD footprint must use their own
    /// climate, including where the footprint straddles a biome boundary.
    pub(crate) fn canopy_at(&self, x: i32, z: i32) -> Option<(i32, i32, u8)> {
        if hash2(x, z, 0xABCD, self.seed).next()
            >= self.tree_probability(ecology::MAX_TREE_MULTIPLIER)
        {
            return None;
        }
        let (h, sub) = self.column(x as f32, z as f32);
        let soil = self.surface_block(h, sub.map(|s| s.0));
        self.tree_sample(x, z, sub.map_or(1., |s| s.1), Some((h, soil)))
            .map(|(ground, trunk, _)| (ground, trunk, soil))
    }

    pub(crate) fn tree_sample(
        &self,
        wx: i32,
        wz: i32,
        tree_mul: f32,
        known: Option<(i32, u8)>,
    ) -> Option<(i32, i32, Rng)> {
        let (wx, wz, _) = crate::cube::cell(wx, wz);
        let mut r = hash2(wx, wz, 0xABCD, self.seed);
        if r.next() >= self.tree_probability(tree_mul) {
            return None;
        }
        let (h, surface) = known.unwrap_or_else(|| {
            let (h, sub) = self.column(wx as f32, wz as f32);
            (h, self.surface_block(h, sub.map(|s| s.0)))
        });
        if h <= SEA + self.biome.sea_lift || self.galleries(wx, wz, h).opening {
            return None;
        }
        let base = match surface {
            ids::PODZOL => 7,
            ids::LOAM => 8,
            ids::MEADOW => 5,
            ids::BEACH_SAND => 7,
            ids::SILT => 5,
            ids::CEDAR_DUFF => 9,
            ids::HUMUS => 14,
            ids::LARCH_DUFF => 8,
            ids::TIDAL_MUD => 4,
            ids::MOSS => 9,
            _ => 4,
        };
        let th = (base + (r.next() * 3.0) as i32).min(TERRAIN_H - h - 3);
        Some((h, th, r))
    }

    /// Shared by voxel and horizon columns so snow, sub-biomes and beaches
    /// meet at the same elevations on both sides of a streaming boundary.
    pub(crate) fn surface_block(&self, h: i32, sub: Option<&str>) -> u8 {
        let b = self.biome;
        if b.key == "lush" {
            // Hot path for horizon tiles: avoid scanning all block definitions.
            return match sub.unwrap_or("grass") {
                "sand" => ids::SAND,
                "gravel" => ids::GRAVEL,
                "peat" => ids::PEAT,
                "meadow" => ids::MEADOW,
                "gneiss" => ids::GNEISS,
                "shell_sand" => ids::SHELL_SAND,
                "coralstone" => ids::CORALSTONE,
                "tidal_mud" => ids::TIDAL_MUD,
                "silt" => ids::SILT,
                "dune_sand" => ids::DUNE_SAND,
                "redbed" => ids::REDBED,
                "steppe" => ids::STEPPE,
                "scrub" => ids::SCRUB,
                "heath" => ids::HEATH,
                "cedar_duff" => ids::CEDAR_DUFF,
                "moss" => ids::MOSS,
                "humus" => ids::HUMUS,
                "karst" => ids::KARST,
                "fell" => ids::FELL,
                "till" => ids::TILL,
                "blue_ice" => ids::BLUE_ICE,
                "larch_duff" => ids::LARCH_DUFF,
                "beach_sand" => ids::BEACH_SAND,
                "chalk" => ids::CHALK,

                "prairie" => ids::PRAIRIE,
                "clay" => ids::CLAY,
                "loam" => ids::LOAM,
                "podzol" => ids::PODZOL,
                "granite" => ids::GRANITE,
                "snow" => ids::SNOW,
                _ => ids::GRASS,
            };
        }
        if h <= self.sea()
            && !matches!(
                b.grass,
                "sand" | "basalt" | "ash" | "salt" | "obsidian" | "rust" | "hive" | "amber"
            )
        {
            return ids::SAND;
        }
        match sub {
            Some(key) if !key.is_empty() => data::block_by_key(key).id,
            _ => data::block_by_key(b.grass).id,
        }
    }

    /// Generate one chunk of block data (deterministic).
    pub fn gen_chunk_data(&self, cx: i32, cz: i32) -> Box<[u8; TERRAIN_CELLS]> {
        let (x, z, t) = crate::cube::tile(cx, cz);
        let mut data = self.native_chunk(x, z);
        crate::cube::orient(&mut data[..], t);
        data
    }
    fn native_chunk(&self, cx: i32, cz: i32) -> Box<[u8; TERRAIN_CELLS]> {
        let mut data: Box<[u8; TERRAIN_CELLS]> = vec![0; TERRAIN_CELLS]
            .into_boxed_slice()
            .try_into()
            .unwrap();
        let b = self.biome;
        let dirt_id = data::block_by_key(b.dirt).id;
        let deep_id = data::block_by_key(b.deep).id;
        let stone_id = ids::STONE;
        let x0 = cx * CHUNK;
        let z0 = cz * CHUNK;
        let seab = self.sea();
        let flora_list: &[&str] = match b.key {
            "murk" => &["glow_shroom", "glow_shroom", "oxygen_plant"],
            "salt" => &["sodium_plant", "sodium_plant", "fern"],
            _ => &["sodium_plant", "oxygen_plant", "fern"],
        };

        // Include neighbouring anchors so a canopy is identical whichever
        // chunk is generated first. Reuse the field in all three passes.
        let margin = if b.key == "lush" { 3 } else { 2 };
        let span = CHUNK + 2 * margin;
        let mut columns = Vec::with_capacity((span * span) as usize);
        for z in -margin..CHUNK + margin {
            for x in -margin..CHUNK + margin {
                let (ax, az, _) = crate::cube::cell(x0 + x, z0 + z);
                // Border columns contribute only foliage. Reject impossible
                // anchors using the same roll before evaluating climate.
                if b.key == "lush"
                    && (!(0..CHUNK).contains(&x) || !(0..CHUNK).contains(&z))
                    && hash2(ax, az, 0xABCD, self.seed).next()
                        >= self.tree_probability(ecology::MAX_TREE_MULTIPLIER)
                {
                    columns.push((0, ids::AIR, 0., 0.));
                    continue;
                }
                let (h, sub) = self.column(ax as f32, az as f32);
                let surface = self.surface_block(h, sub.map(|s| s.0));
                columns.push((h, surface, sub.map_or(1., |s| s.1), sub.map_or(1., |s| s.2)));
            }
        }
        let column = |x: i32, z: i32| columns[((z + margin) * span + x + margin) as usize];

        for lz in 0..CHUNK {
            let wz = z0 + lz;
            let mut raw_row = [0.0f32; 16];
            for lx in 0..CHUNK {
                raw_row[lx as usize] = column(lx, lz).0 as f32;
            }
            let h_row = simd_clamp_height_row(raw_row);
            for lx in 0..CHUNK {
                let wx = x0 + lx;
                let h = h_row[lx as usize];
                let (_, surf_id, tree_mul, flower_mul) = column(lx, lz);
                let can_cave = h > seab + 1;
                let fold = (wx as f32 * 0.058 + wz as f32 * 0.035).floor() as i32;
                let gallery = self.galleries(wx, wz, h);
                let mut cr = hash2(wx, wz, 0x51CA, self.seed);
                for y in 0..=h {
                    let mut id = if y == 0 {
                        ids::BARRIER
                    } else if y == h {
                        surf_id
                    } else if b.key == "lush" && y >= h - 4 {
                        ecology::soil(surf_id, h - y, dirt_id)
                    } else if b.key == "lush" && y > 48 {
                        // Exposed strata follow the fold, independent of the eroded surface.
                        match (y + fold).rem_euclid(22) {
                            0..=2 => ids::SLATE,
                            3..=9 => ids::GRANITE,
                            _ if surf_id == ids::REDBED => ids::REDBED,
                            _ if matches!(surf_id, ids::KARST | ids::CHALK) => ids::LIMESTONE,
                            _ => ids::GNEISS,
                        }
                    } else if y > h - 3 {
                        dirt_id
                    } else if y < 10 {
                        deep_id
                    } else {
                        stone_id
                    };
                    if y >= 3
                        && (gallery.contains(y)
                            || (can_cave
                                && y <= h - 3
                                && (y < 72 || y > h - 18)
                                && self.is_cave(wx as f32, y as f32, wz as f32)))
                    {
                        id = ids::AIR;
                    }
                    data[lidx(lx, y, lz)] = id;
                }
                gallery.decorate(&mut data, lx, lz, b.key, hash2(wx, wz, 0xC051, self.seed));
                // water / lava fill
                if h < seab && (!b.dry || b.lava) {
                    for y in h + 1..=seab.min(TERRAIN_H - 1) {
                        data[lidx(lx, y, lz)] = ids::WATER;
                    }
                }
                if h > seab && !gallery.opening {
                    let rv = cr.next();
                    if rv < 0.0015 {
                        let oid = if cr.next() < 0.5 {
                            ids::IRON_ORE
                        } else {
                            ids::COPPER_ORE
                        };
                        data[lidx(lx, h, lz)] = oid;
                        if cr.next() < 0.6 && h > 1 {
                            data[lidx(lx, h - 1, lz)] = oid;
                        }
                    } else if b.crystals > 0.0 && rv < 0.0015 + b.crystals {
                        let ch = 1 + (cr.next() * 3.0) as i32;
                        for dy in 1..=ch {
                            if h + dy < TERRAIN_H {
                                data[lidx(lx, h + dy, lz)] = ids::CRYSTAL;
                            }
                        }
                    } else {
                        if rv < 0.0015 + b.flowers * flower_mul
                            && self
                                .tree_sample(wx, wz, tree_mul, Some((h, surf_id)))
                                .is_none()
                            && data[lidx(lx, h, lz)] == surf_id
                        {
                            data[lidx(lx, h + 1, lz)] = if b.key == "lush" {
                                ecology::plant(surf_id, h - seab, &mut cr)
                            } else {
                                data::block_by_key(flora_list[cr.range(flora_list.len())]).id
                            };
                        }
                    }
                    decor_column(self, &mut data, lx, h, lz, &mut cr);
                } else if b.key == "ocean" && h == seab && cr.next() < 0.045 {
                    // Crossed plants displace a voxel. Keep them on the beach
                    // so shallow water never acquires square air pockets.
                    let pick = if cr.next() < 0.5 {
                        "glow_shroom"
                    } else if cr.next() < 0.5 {
                        "sodium_plant"
                    } else {
                        "fern"
                    };
                    data[lidx(lx, h + 1, lz)] = data::block_by_key(pick).id;
                }
                // floating islands (alien only)
                if b.key == "alien"
                    && let Some((base, thick)) = self.float_island_at(wx as f32, wz as f32)
                {
                    let gh = self.height_at(wx as f32, wz as f32);
                    if gh + 6 <= base {
                        for y in base..base + thick {
                            if y >= TERRAIN_H {
                                break;
                            }
                            let id = if y == base {
                                ids::ALIEN
                            } else if y < base + 3 {
                                dirt_id
                            } else {
                                stone_id
                            };
                            data[lidx(lx, y, lz)] = id;
                        }
                        if base + thick < TERRAIN_H && hash2(wx, wz, 0xF10A, self.seed).next() < 0.4
                        {
                            data[lidx(lx, base + thick, lz)] = ids::ALIEN;
                        }
                    }
                }
            }
        }

        // ore veins
        let mut rng = hash2(cx, cz, 0x0DE5, self.seed);
        let ores: [(u8, f32, f32, i32, i32); 6] = [
            (ids::COAL_ORE, 0.7, 8.0, 4, 40),
            (ids::IRON_ORE, 0.62, 7.0, 3, 34),
            (ids::COPPER_ORE, 0.62, 7.0, 3, 34),
            (ids::TITANIUM_ORE, 0.26, 5.0, 2, 20),
            (ids::GOLD_ORE, 0.17, 4.0, 2, 16),
            (ids::URANIUM_ORE, 0.11, 4.0, 2, 12),
        ];
        for (oid, exp, size, y_min, y_max) in ores {
            let expc = exp * b.ore_mul;
            let mut n = expc.floor() as i32;
            if rng.next() < expc.fract() {
                n += 1;
            }
            while n > 0 {
                n -= 1;
                let mut lx = (rng.next() * 16.0) as i32;
                let mut lz = (rng.next() * 16.0) as i32;
                let mut y = y_min + (rng.next() * (y_max - y_min) as f32) as i32;
                let vein = 3 + (rng.next() * size) as i32;
                for _ in 0..vein {
                    if (0..CHUNK).contains(&lx)
                        && (0..CHUNK).contains(&lz)
                        && (0..TERRAIN_H).contains(&y)
                    {
                        let idx = lidx(lx, y, lz);
                        let cur = data[idx];
                        if cur == stone_id || cur == deep_id {
                            data[idx] = oid;
                        }
                    }
                    lx += (rng.next() * 3.0 - 1.0) as i32; // JS: (rng()*3-1)|0 向零截断
                    y += (rng.next() * 3.0 - 1.0) as i32;
                    lz += (rng.next() * 3.0 - 1.0) as i32;
                }
            }
        }

        // trees / giant mushrooms (extended range so cross-chunk canopies write into existing neighbors)
        for lz in -margin..CHUNK + margin {
            for lx in -margin..CHUNK + margin {
                let wx = x0 + lx;
                let wz = z0 + lz;
                let (ground, surface, mul, _) = column(lx, lz);
                if let Some((h, th, mut tr)) =
                    self.tree_sample(wx, wz, mul, Some((ground, surface)))
                {
                    if b.key == "lush" {
                        ecology::tree(
                            &mut data,
                            lx,
                            lz,
                            h,
                            th,
                            surface,
                            &mut tr,
                            crate::cube::cell(wx, wz).2,
                        );
                        continue;
                    }
                    if self.biome.mushroom {
                        for dy in 1..=th {
                            set_local(&mut data, lx, h + dy, lz, ids::MUSH_STEM);
                        }
                        let ty = h + th + 1;
                        for oz in -2i32..=2 {
                            for ox in -2i32..=2 {
                                if ox.abs() == 2 && oz.abs() == 2 {
                                    continue;
                                }
                                set_local_if_air(&mut data, lx + ox, ty, lz + oz, ids::MUSH_CAP);
                            }
                        }
                        set_local(&mut data, lx, h + th + 2, lz, ids::MUSH_CAP); // JS 无条件覆盖
                    } else {
                        for dy in 1..=th {
                            set_local(&mut data, lx, h + dy, lz, ids::LOG);
                        }
                        set_local(&mut data, lx, h + th + 2, lz, ids::LEAVES);
                        for ly in th - 1..=th + 1 {
                            for oz in -2i32..=2 {
                                for ox in -2i32..=2 {
                                    let dist = ox.abs() + oz.abs() + (ly - th).abs();
                                    if dist > 3 || tr.next() < 0.15 {
                                        continue;
                                    }
                                    set_local_if_air(
                                        &mut data,
                                        lx + ox,
                                        h + ly,
                                        lz + oz,
                                        ids::LEAVES,
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }

        // structures（Minecraft 式：按格哈希查询，结构可跨格戳记）
        for st in self.structures_in_rect(x0, z0, x0 + CHUNK - 1, z0 + CHUNK - 1) {
            stamp_structure(self, &st, cx, cz, &mut data);
        }
        data
    }

    /// RLE encode chunk data (flat [run, id] pairs).
    pub fn rle_encode(data: &[u8]) -> Vec<u16> {
        let mut out = Vec::new();
        if data.is_empty() {
            return out;
        }
        let mut cur = data[0];
        let mut run: u16 = 1;
        for &v in &data[1..] {
            if v == cur && run < 65535 {
                run += 1;
            } else {
                out.push(run);
                out.push(cur as u16);
                cur = v;
                run = 1;
            }
        }
        out.push(run);
        out.push(cur as u16);
        out
    }

    /// RLE decode into data; returns false on corruption/length mismatch.
    /// Uses an O(1) `[bool; 256]` lookup table instead of scanning `BLOCKS` per run.
    pub(crate) fn valid_runs(pairs: &[u16], cells: usize) -> bool {
        static VALID_BLOCK_IDS: std::sync::OnceLock<[bool; 256]> = std::sync::OnceLock::new();
        let valid = VALID_BLOCK_IDS.get_or_init(|| {
            let mut lut = [false; 256];
            for block in crate::data::BLOCKS {
                lut[block.id as usize] = true;
            }
            lut
        });
        let (pairs, remainder) = pairs.as_chunks::<2>();
        if !remainder.is_empty()
            || pairs
                .iter()
                .any(|p| p[0] == 0 || p[1] > u8::MAX as u16 || !valid[p[1] as usize])
        {
            return false;
        }
        let total: u64 = pairs.iter().map(|pair| pair[0] as u64).sum();
        total == cells as u64
    }
    pub fn rle_decode(data: &mut [u8], pairs: &[u16]) -> bool {
        if !Self::valid_runs(pairs, data.len()) {
            return false;
        }
        let mut i = 0usize;
        for p in pairs.as_chunks::<2>().0 {
            data[i..i + p[0] as usize].fill(p[1] as u8);
            i += p[0] as usize;
        }
        true
    }

    /// 矩形内所有结构布局（G01：查询范围由版本化 margin + 真实 AABB 决定，
    /// 不再假设固定 ±1 格覆盖所有未来聚落）。返回布局，供戳记与
    /// 现有玩法消费者使用。
    pub fn structures_in_rect(&self, x0: i32, z0: i32, x1: i32, z1: i32) -> Vec<Structure> {
        let margin = plan_search_margin(GENERATOR_VERSION_LEGACY);
        let range = cell_range_for_rect(x0, z0, x1, z1, margin, STRUCT_CELL_X, STRUCT_CELL_Z);
        let query = PlanAabb::new(x0, z0, x1, z1);
        let mut out = Vec::new();
        for (ccx, ccz) in range.cells() {
            if let Some(plan) = self.plan_in_cell(ccx, ccz)
                && plan.aabb.overlaps(query)
            {
                out.push(plan.layout.clone());
            }
        }
        out
    }

    /// 格坐标 → 结构计划，种子确定性；有界容量缓存（G01）。
    pub fn plan_in_cell(&self, ccx: i32, ccz: i32) -> Option<Arc<StructurePlan>> {
        self.struct_cache
            .get_or_generate((ccx, ccz), || self.plan_in_cell_uncached(ccx, ccz))
    }

    /// 查询单元格内的村庄或遗迹布局。
    pub fn structure_in_cell(&self, ccx: i32, ccz: i32) -> Option<Arc<Structure>> {
        self.plan_in_cell(ccx, ccz)
            .map(|plan| Arc::new(plan.layout.clone()))
    }

    pub fn plan_cache_stats(&self) -> crate::structures::PlanCacheStats {
        self.struct_cache.stats()
    }

    /// Stable cell stream, independent of the order in which chunks load.
    fn plan_in_cell_uncached(&self, ccx: i32, ccz: i32) -> Option<StructurePlan> {
        let sea = self.sea();
        let on_land = |x: f32, z: f32| self.height_at(x, z) > sea + 1;
        // 原点格必出村庄（可居生态）：保证出生地附近有地标
        // （原版出生区必有村庄，村庄支线任务依赖）。
        let guaranteed = ccx == 0 && ccz == 0 && self.biome.haz.is_none();
        let streams = StreamSeeds::for_cell(self.seed, GENERATOR_VERSION_LEGACY, ccx, ccz, 0);
        let mut rnd = streams.rng(StructureStream::Layout);
        if !guaranteed && rnd.next() >= STRUCT_P {
            return None;
        }
        let x0 = ccx * STRUCT_CELL_X;
        let z0 = ccz * STRUCT_CELL_Z;
        let mut rejected = 0u32;
        for attempt in 0..70u32 {
            let candidates = attempt + 1;
            // Keep settlements inside their own cell. Roads and overhangs
            // can then never be overwritten by a neighbouring settlement.
            let inset = if self.biome.haz.is_none() { 18 } else { 0 };
            let (x, z) = if guaranteed && self.biome.key == "lush" && attempt == 0 {
                (144, 120)
            } else {
                (
                    x0 + inset + rnd.range((STRUCT_CELL_X - 2 * inset) as usize) as i32,
                    z0 + inset + rnd.range((STRUCT_CELL_Z - 2 * inset) as usize) as i32,
                )
            };
            if !on_land(x as f32, z as f32) {
                rejected += 1;
                continue;
            }
            let stats = PlanStats {
                site_candidates: candidates,
                rejected_sites: rejected,
                ..Default::default()
            };
            if self.biome.haz.is_none() {
                let huts = settlement::lots(self, x, z, rnd.range(2));
                if huts.len() >= 5 {
                    let layout = LegacyLayout::Village {
                        x,
                        z,
                        h: self.height_at(x as f32, z as f32),
                        huts,
                    };
                    return Some(StructurePlan::from_legacy(
                        self.seed,
                        GENERATOR_VERSION_LEGACY,
                        (ccx, ccz),
                        layout,
                        streams,
                        stats,
                    ));
                }
                rejected += 1;
            } else {
                let kind = (rnd.next() * 3.0) as u32;
                let layout = LegacyLayout::Ruin {
                    x,
                    z,
                    kind,
                    h: self.height_at(x as f32, z as f32),
                    seed: (rnd.next() * 0xFFFF as f32) as u32,
                };
                return Some(StructurePlan::from_legacy(
                    self.seed,
                    GENERATOR_VERSION_LEGACY,
                    (ccx, ccz),
                    layout,
                    streams,
                    stats,
                ));
            }
        }
        None
    }
}

/// Write a block into chunk-local coords if in-bounds and y in range (clamped semantics of g code).
fn set_local(data: &mut [u8; TERRAIN_CELLS], lx: i32, y: i32, lz: i32, id: u8) {
    if (0..CHUNK).contains(&lx) && (0..CHUNK).contains(&lz) && (0..TERRAIN_H).contains(&y) {
        data[lidx(lx, y, lz)] = id;
    }
}

fn set_local_if_air(data: &mut [u8; TERRAIN_CELLS], lx: i32, y: i32, lz: i32, id: u8) {
    if (0..CHUNK).contains(&lx) && (0..CHUNK).contains(&lz) && (0..TERRAIN_H).contains(&y) {
        let idx = lidx(lx, y, lz);
        if data[idx] == 0 {
            data[idx] = id;
        }
    }
}

fn decor_column(
    g: &WorldGen,
    data: &mut [u8; TERRAIN_CELLS],
    lx: i32,
    h: i32,
    lz: i32,
    cr: &mut Rng,
) {
    let b = g.biome;
    let place =
        |data: &mut [u8; TERRAIN_CELLS], dy: i32, id: u8| set_local(data, lx, h + dy, lz, id);
    match b.key {
        "desert" | "amber" => {
            if cr.next() < 0.006 {
                let n = 1 + (cr.next() * 3.0) as i32;
                for i in 1..=n {
                    place(
                        data,
                        i,
                        if b.key == "amber" && i == 1 {
                            ids::AMBER
                        } else {
                            ids::STONE
                        },
                    );
                }
            }
        }
        "frozen" => {
            if cr.next() < 0.007 {
                let n = 1 + (cr.next() * 3.0) as i32;
                for i in 1..=n {
                    place(data, i, if i == n { ids::CRYSTAL } else { ids::ICE });
                }
            }
        }
        "volcanic" | "obsidian" | "ferrous" => {
            if cr.next() < 0.008 {
                let n = 1 + (cr.next() * 3.0) as i32;
                for i in 1..=n {
                    place(data, i, ids::BASALT);
                }
            }
        }
        "ashen" => {
            if cr.next() < 0.01 {
                place(data, 1, ids::LOG);
                if cr.next() < 0.4 {
                    place(data, 2, ids::LOG);
                }
            }
        }
        "salt" => {
            if cr.next() < 0.006 {
                let n = 1 + (cr.next() * 2.0) as i32;
                for i in 1..=n {
                    place(data, i, ids::SALT);
                }
            }
        }
        "murk" => {
            if cr.next() < 0.05 {
                place(data, 1, ids::GLOW_SHROOM);
            }
        }
        "redmoss" => {
            if cr.next() < 0.005 {
                let n = 1 + (cr.next() * 2.0) as i32;
                for i in 1..=n {
                    place(data, i, ids::STONE);
                }
            }
        }
        "crystal" if cr.next() < 0.008 => {
            let n = 2 + (cr.next() * 4.0) as i32;
            for i in 1..=n {
                place(data, i, ids::CRYSTAL);
            }
        }
        _ => {}
    }
}

fn stamp_structure(g: &WorldGen, st: &Structure, cx: i32, cz: i32, data: &mut [u8; TERRAIN_CELLS]) {
    let x0 = cx * CHUNK;
    let z0 = cz * CHUNK;
    let b = g.biome;
    match st {
        Structure::Village { x, z, h, huts } => {
            settlement::village(g, data, (x0, z0), (*x, *z, *h), huts);
        }
        Structure::Ruin {
            x,
            z,
            kind,
            h,
            seed,
        } => {
            for wx in x - 10..=x + 10 {
                for wz in z - 10..=z + 10 {
                    if !in_chunk_abs(wx, wz, x0, z0) {
                        continue;
                    }
                    let lx = wx - x0;
                    let lz = wz - z0;
                    let gh = g.height_at(wx as f32, wz as f32);
                    let dx = wx - x;
                    let dz = wz - z;
                    let mut hr = hash2(wx, wz, *seed, g.seed);
                    // Broken approach steps and paired jambs identify the
                    // entrance, also on the open side of the ruined court.
                    if dz >= 4 && dx.abs() <= 2 {
                        for dy in 1..=5 {
                            set_local(data, lx, gh + dy, lz, ids::AIR);
                        }
                        set_local(
                            data,
                            lx,
                            gh,
                            lz,
                            if dx == 0 { ids::SLATE } else { ids::FIELDSTONE },
                        );
                        if dx.abs() == 2 && dz == 6 {
                            let high = if dx < 0 { 4 } else { 3 };
                            for dy in 1..=high {
                                set_local(
                                    data,
                                    lx,
                                    gh + dy,
                                    lz,
                                    if dy == high {
                                        ids::SLATE
                                    } else {
                                        ids::FIELDSTONE
                                    },
                                );
                            }
                        }
                        continue;
                    }
                    if *kind == 1 && dx.abs().max(dz.abs()) <= 3 {
                        for y in gh.min(*h - 1)..=*h {
                            set_local(data, lx, y, lz, ids::FIELDSTONE);
                        }
                        if dx.abs() == 3 && dz.abs() == 3 {
                            for y in 1..=4 {
                                set_local(
                                    data,
                                    lx,
                                    *h + y,
                                    lz,
                                    if y == 4 {
                                        ids::SLATE
                                    } else {
                                        ids::BASALT_BRICK
                                    },
                                );
                            }
                        }
                    }
                    match kind {
                        0 => {
                            let dist = ((dx * dx + dz * dz) as f32).sqrt();
                            if (dist - 7.0).abs() < 0.7 && hr.next() < 0.7 {
                                // JS: hash2(wx, wz, st.seed + 7) —— 结构种子派生柱高
                                let hh2 = 2
                                    + (hash2(wx, wz, seed.wrapping_add(7), g.seed).next() * 3.0)
                                        as i32;
                                for dy in 1..=hh2 {
                                    let id = if dy == hh2 {
                                        data::block_by_key(b.deep).id
                                    } else {
                                        ids::STONE
                                    };
                                    set_local(data, lx, gh + dy, lz, id);
                                }
                            }
                            if dist < 1.6 {
                                set_local(data, lx, gh + 1, lz, ids::STONE);
                                if dx == 0 && dz == 0 {
                                    set_local(data, lx, gh + 2, lz, ids::LAMP);
                                }
                            }
                        }
                        1 => {
                            let t0 = *h;
                            if dx.abs() <= 1 && dz.abs() <= 1 {
                                for dy in 1..=3 {
                                    set_local(data, lx, t0 + dy, lz, data::block_by_key(b.deep).id);
                                }
                            }
                            if dx.abs() + dz.abs() <= 1 {
                                for dy in 4..=8 {
                                    set_local(data, lx, t0 + dy, lz, ids::STONE);
                                }
                            }
                            if dx == 0 && dz == 0 {
                                for dy in 9..=12 {
                                    set_local(data, lx, t0 + dy, lz, data::block_by_key(b.deep).id);
                                }
                                set_local(data, lx, t0 + 13, lz, ids::LAMP);
                            }
                        }
                        _ => {
                            let interior = dx.abs() <= 8 && dz.abs() <= 6;
                            if interior {
                                let edge = (dx.abs() == 8 && dz.abs() <= 6)
                                    || (dz.abs() == 6 && dx.abs() <= 8);
                                if edge {
                                    let hh2 = (hr.next() * 4.0) as i32;
                                    // JS: for y = 1; y <= hh; y++（含端点）
                                    for dy in 1..=hh2 {
                                        let id = if hr.next() < 0.25 {
                                            data::block_by_key(b.deep).id
                                        } else {
                                            ids::STONE
                                        };
                                        set_local(data, lx, gh + dy, lz, id);
                                    }
                                } else if hr.next() < 0.3 {
                                    set_local(data, lx, gh, lz, ids::STONE);
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

fn in_chunk_abs(wx: i32, wz: i32, x0: i32, z0: i32) -> bool {
    (x0..x0 + CHUNK).contains(&wx) && (z0..z0 + CHUNK).contains(&wz)
}

// ===================== Live world (chunks + streaming) =====================

#[derive(Clone)]
pub struct Chunk {
    pub cx: i32,
    pub cz: i32,
    // Complete horizontal layers. Above the last layer reads as air.
    data: Vec<u8>,
    pub dirty: bool,
    pub mesh_revision: u64,
    mesh_keys: [u128; 6],
    pub modified: bool,
    pub mesh: Option<bevy::prelude::Entity>,
    pub cutout_mesh: Option<bevy::prelude::Entity>,
    pub transparent_mesh: Option<bevy::prelude::Entity>,
    pub emissive_mesh: Option<bevy::prelude::Entity>,
    pub special_mesh: Option<bevy::prelude::Entity>,
    pub water_mesh: Option<bevy::prelude::Entity>,
    pub from_save: bool,
    /// A full-height index now needs 18 bits. Rebuild
    /// these once after RLE restoration, then maintain them on voxel edits.
    machine_cells: Vec<u32>,
    light_cells: Vec<u32>,
    pub machine_scan: bool,
    pub need_save: bool,
}

impl Chunk {
    fn lamp(id: u8) -> bool {
        matches!(
            id,
            ids::LAMP | ids::CRYSTAL_LAMP | ids::CRYSTAL | ids::GLOW_SHROOM
        )
    }

    fn layers(&self) -> i32 {
        self.data.len() as i32 / (CHUNK * CHUNK)
    }
    pub(crate) fn cell(&self, i: usize) -> u8 {
        self.data.get(i).copied().unwrap_or(ids::AIR)
    }
    pub(crate) fn encoded(&self) -> Vec<u16> {
        let mut runs = WorldGen::rle_encode(&self.data);
        // Snapshots always decode into a complete fixed-size generation buffer.
        let mut air = CHUNK_CELLS - self.data.len();
        while air > 0 {
            let count = air.min(u16::MAX as usize);
            runs.extend([count as u16, ids::AIR as u16]);
            air -= count;
        }
        runs
    }
    fn edit_cell(&mut self, i: usize, id: u8) {
        let area = (CHUNK * CHUNK) as usize;
        if i >= self.data.len() {
            self.data.resize((i / area + 1) * area, ids::AIR);
        }
        let old = std::mem::replace(&mut self.data[i], id);
        let was_machine = data::block_by_id(old).machine.is_some();
        let machine = data::block_by_id(id).machine.is_some();
        let patch = |cells: &mut Vec<u32>, was: bool, now: bool| {
            if was && !now {
                cells.retain(|&cell| cell as usize != i);
            }
            if !was && now {
                cells.push(i as u32);
            }
        };
        patch(&mut self.machine_cells, was_machine, machine);
        patch(&mut self.light_cells, Self::lamp(old), Self::lamp(id));
        self.machine_scan |= machine;
        if id == ids::AIR && i + area >= self.data.len() {
            // Demolishing a tower must not keep meshing the sky on every edit.
            while self.data.len() >= area
                && self.data[self.data.len() - area..]
                    .iter()
                    .all(|&v| v == ids::AIR)
            {
                self.data.truncate(self.data.len() - area);
            }
        }
    }

    fn indexed_cell(&self, index: u32) -> ([i32; 3], u8) {
        let i = index as i32;
        (
            [
                self.cx * CHUNK + i % CHUNK,
                i / (CHUNK * CHUNK),
                self.cz * CHUNK + (i / CHUNK) % CHUNK,
            ],
            self.data[index as usize],
        )
    }

    pub(crate) fn lamps(&self) -> impl Iterator<Item = ([i32; 3], u8)> + '_ {
        self.light_cells.iter().map(|&i| self.indexed_cell(i))
    }

    pub(crate) fn machines(&self) -> impl Iterator<Item = ([i32; 3], &'static str)> + '_ {
        self.machine_cells.iter().filter_map(|&i| {
            let (pos, id) = self.indexed_cell(i);
            data::block_by_id(id).machine.map(|key| (pos, key))
        })
    }

    pub(crate) fn has_render_mesh(&self) -> bool {
        self.mesh.is_some()
            || self.cutout_mesh.is_some()
            || self.transparent_mesh.is_some()
            || self.emissive_mesh.is_some()
            || self.special_mesh.is_some()
            || self.water_mesh.is_some()
    }
}

#[derive(Resource)]
pub struct World {
    pub seed: u32,
    pub g: Arc<WorldGen>,
    pub chunks: HashMap<i64, Chunk>,
    /// Owner key to loaded views (cx, cz, quarter turns). Empty inland.
    border_views: HashMap<i64, Vec<(i32, i32, i32)>>,
    pub saved_mods: HashMap<String, Vec<u16>>,
    pub stream_dirty: bool,
    pub last_pcx: i32,
    pub last_pcz: i32,
    pub view_dist: i32,
    /// Fully meshed inner rings, distinct from the requested draw distance.
    /// LOD must cover the gap while geometry is in flight after a jump.
    pub covered_radius: i32,
    pub gen_count: u32,
    pub(crate) surfaces: lod_cache::SurfaceCache,
    pub(crate) orbit_revision: u64,
}

impl World {
    pub fn new(seed: u32, biome_key: &str, view_dist: i32) -> Self {
        let biome = data::biome_by_key(biome_key);
        let g = Arc::new(WorldGen::new(seed, biome));
        Self {
            seed,
            g,
            chunks: HashMap::new(),
            border_views: HashMap::new(),
            saved_mods: HashMap::new(),
            stream_dirty: true,
            last_pcx: i32::MAX,
            last_pcz: i32::MAX,
            view_dist: view_dist.clamp(3, 32),
            covered_radius: 0,
            gen_count: 0,
            surfaces: lod_cache::SurfaceCache::new(),
            orbit_revision: 0,
        }
    }

    pub fn biome(&self) -> &'static Biome {
        self.g.biome
    }

    pub fn get_chunk(&self, cx: i32, cz: i32) -> Option<&Chunk> {
        self.chunks.get(&ckey(cx, cz))
    }

    pub fn ensure_chunk(&mut self, cx: i32, cz: i32) -> &Chunk {
        let key = ckey(cx, cz);
        if !self.chunks.contains_key(&key) {
            let data = self.g.gen_chunk_data(cx, cz);
            self.install_chunk(cx, cz, data);
        }
        self.chunks.get(&key).unwrap()
    }

    /// Both the synchronous safety ring and worker results restore the latest
    /// save snapshot here, on the main thread, never on an old worker copy.
    fn install_chunk(&mut self, cx: i32, cz: i32, data: Box<[u8]>) {
        let mut data = data.into_vec();
        let mut from_save = false;
        let (ox, oz, turn) = crate::cube::tile(cx, cz);
        let alias = (cx, cz) != (ox, oz);
        if alias {
            let views = self.border_views.entry(ckey(ox, oz)).or_default();
            if !views.contains(&(cx, cz, turn)) {
                views.push((cx, cz, turn));
            }
        }
        if alias && let Some(c) = self.chunks.get(&ckey(ox, oz)) {
            data = c.data.to_vec();
            crate::cube::orient(&mut data, turn);
        } else if !self.saved_mods.is_empty() {
            let save_key = strkey(ox, oz);
            if let Some(mods) = self.saved_mods.get(&save_key) {
                data.resize(CHUNK_CELLS, ids::AIR);
                from_save = WorldGen::rle_decode(data.as_mut_slice(), mods);
                if from_save {
                    crate::cube::orient(&mut data, turn);
                } else {
                    // Keep invalid input visible to snapshot validation. Never
                    // replace an unreadable build with generated terrain.
                    bevy::log::error!("Invalid in-memory chunk {save_key}, refusing edits");
                }
            }
        }

        self.commit_chunk(cx, cz, PreparedChunk::build(data), from_save, alias);
    }

    fn accept_generated(&mut self, cx: i32, cz: i32, prepared: PreparedChunk) {
        // A save can arrive while a task is running. Border views must also
        // resolve the current canonical chunk before indexing their cells.
        let (ox, oz, _) = crate::cube::tile(cx, cz);
        if (cx, cz) != (ox, oz)
            || (!self.saved_mods.is_empty() && self.saved_mods.contains_key(&strkey(cx, cz)))
        {
            self.install_chunk(cx, cz, prepared.data.into_boxed_slice());
        } else {
            self.commit_chunk(cx, cz, prepared, false, false);
        }
    }

    fn commit_chunk(
        &mut self,
        cx: i32,
        cz: i32,
        prepared: PreparedChunk,
        from_save: bool,
        alias: bool,
    ) {
        let PreparedChunk {
            data,
            machine_cells,
            light_cells,
            pyramid,
        } = prepared;
        if !alias {
            self.surfaces
                .history
                .record(&self.g, (cx, cz), &pyramid, from_save);
        }
        self.surfaces.publish((cx, cz), pyramid);
        self.gen_count += 1;
        self.chunks.insert(
            ckey(cx, cz),
            Chunk {
                cx,
                cz,
                data,
                dirty: true,
                mesh_revision: 0,
                mesh_keys: [0; 6],
                modified: false,
                mesh: None,
                cutout_mesh: None,
                transparent_mesh: None,
                emissive_mesh: None,
                special_mesh: None,
                water_mesh: None,
                from_save,
                machine_scan: !alias && !machine_cells.is_empty(),
                machine_cells,
                light_cells,
                need_save: false,
            },
        );
        self.stream_dirty = true;
        // Corner AO also depends on the diagonal neighbours.
        for (nx, nz) in chunk_neighbours(cx, cz) {
            if let Some(c) = self.chunks.get_mut(&ckey(nx, nz))
                && c.has_render_mesh()
            {
                c.dirty = true;
                c.mesh_revision = c.mesh_revision.wrapping_add(1);
            }
        }
    }

    /// Block id at world coords (out-of-range → air).
    pub fn get(&self, x: i32, y: i32, z: i32) -> u8 {
        if !(0..WORLD_H).contains(&y) {
            return ids::AIR;
        }
        let cx = x.div_euclid(CHUNK);
        let cz = z.div_euclid(CHUNK);
        let Some(c) = self.chunks.get(&ckey(cx, cz)) else {
            let (ox, oz, _) = crate::cube::cell(x, z);
            if (ox, oz) != (x, z) {
                return self.get(ox, y, oz);
            }
            return ids::AIR;
        };
        c.cell(lidx(x.rem_euclid(CHUNK), y, z.rem_euclid(CHUNK)))
    }

    /// Use the rendered free surface for swimming and the underwater fog.
    pub(crate) fn in_water(&self, x: i32, y: f64, z: i32) -> bool {
        let base = y.floor() as i32;
        self.get(x, base, z) == ids::WATER
            && (y - f64::from(base) < f64::from(WATER_HEIGHT)
                || !free_water_surface(self.get(x, base + 1, z)))
    }

    /// Set block; generates the chunk if needed; marks dirty + neighbors.
    pub fn set(&mut self, x: i32, y: i32, z: i32, id: u8) {
        if !(0..WORLD_H).contains(&y) {
            return;
        }
        let (ox, oz, _) = crate::cube::cell(x, z);
        self.set_local(ox, y, oz, id, true);
        // Mirror loaded border views without ever saving an alias.
        let owner = ckey(ox.div_euclid(CHUNK), oz.div_euclid(CHUNK));
        if let Some(views) = self.border_views.get(&owner).cloned() {
            for (cx, cz, t) in views {
                let (lx, lz) =
                    crate::cube::index(ox.rem_euclid(CHUNK), oz.rem_euclid(CHUNK), (4 - t) % 4);
                self.set_local(cx * CHUNK + lx, y, cz * CHUNK + lz, id, false);
            }
        }
    }
    fn set_local(&mut self, x: i32, y: i32, z: i32, id: u8, owner: bool) {
        // Unknown IDs are never valid voxel data. Network packets and old
        // saves both pass through this boundary, so reject them here too.
        if data::block_by_id(id).id != id {
            return;
        }
        let cx = x.div_euclid(CHUNK);
        let cz = z.div_euclid(CHUNK);
        self.ensure_chunk(cx, cz);
        let key = ckey(cx, cz);
        let lx = x.rem_euclid(CHUNK);
        let lz = z.rem_euclid(CHUNK);
        let Some(c) = self.chunks.get_mut(&key) else {
            return;
        };
        if owner
            && !c.from_save
            && !self.saved_mods.is_empty()
            && self.saved_mods.contains_key(&strkey(cx, cz))
        {
            return;
        }
        if c.cell(lidx(lx, y, lz)) == id {
            return;
        }
        c.edit_cell(lidx(lx, y, lz), id);
        if owner {
            self.surfaces.history.edited((cx, cz));
            self.orbit_revision = self.orbit_revision.wrapping_add(1);
        }
        self.surfaces.edit((cx, cz), &c.data, lidx(lx, 0, lz));
        c.machine_scan &= owner;
        c.modified = owner;
        c.need_save = owner;
        c.dirty = true;
        c.mesh_revision = c.mesh_revision.wrapping_add(1);
        self.stream_dirty = true;
        // Surface lighting sees farther across seams than the AO kernel.
        let offsets = |v: i32| -> &'static [i32] {
            let pad = ChunkNeighborhood::PAD as i32;
            if v < pad {
                &[-1, 0]
            } else if v >= CHUNK - pad {
                &[0, 1]
            } else {
                &[0]
            }
        };
        let x_offsets = offsets(lx);
        let z_offsets = offsets(lz);
        for &dx in x_offsets {
            for &dz in z_offsets {
                if dx != 0 || dz != 0 {
                    self.mark_dirty(cx + dx, cz + dz);
                }
            }
        }
    }

    pub fn mark_dirty(&mut self, cx: i32, cz: i32) {
        if let Some(c) = self.chunks.get_mut(&ckey(cx, cz)) {
            c.dirty = true;
            c.mesh_revision = c.mesh_revision.wrapping_add(1);
            self.stream_dirty = true;
        }
    }

    /// First cell above the highest opaque block, including player edits.
    pub(crate) fn sky_floor(&self, x: i32, z: i32) -> i32 {
        let Some(chunk) = self.get_chunk(x.div_euclid(CHUNK), z.div_euclid(CHUNK)) else {
            let (a, b, _) = crate::cube::cell(x, z);
            return if (a, b) != (x, z) {
                self.sky_floor(a, b)
            } else {
                0
            };
        };
        let (lx, lz) = (x.rem_euclid(CHUNK), z.rem_euclid(CHUNK));
        for y in (0..chunk.layers()).rev() {
            let b = data::block_by_id(chunk.data[lidx(lx, y, lz)]);
            if b.solid && !b.transparent && !b.liquid {
                return y + 1;
            }
        }
        0
    }

    /// Highest solid-or-liquid block y at column (JS topAt：solid‖liquid，兜底 0)。
    pub fn top_at(&self, x: i32, z: i32) -> i32 {
        let Some(chunk) = self.get_chunk(x.div_euclid(CHUNK), z.div_euclid(CHUNK)) else {
            let (a, b, _) = crate::cube::cell(x, z);
            if (a, b) != (x, z) {
                return self.top_at(a, b);
            }
            return 0;
        };
        let (lx, lz) = (x.rem_euclid(CHUNK), z.rem_euclid(CHUNK));
        for y in (0..chunk.layers()).rev() {
            let id = chunk.data[lidx(lx, y, lz)];
            let def = data::block_by_id(id);
            if def.solid || def.liquid {
                return y;
            }
        }
        0
    }

    /// Ground that a walking creature is allowed to stand on.
    ///
    /// `top_at` intentionally includes liquids and decorative tree blocks for
    /// player/raycast compatibility.  AI must use a stricter query: otherwise
    /// a creature can treat a lake, trunk, or canopy as a perfectly valid floor
    /// and teleport straight up to its top.
    pub fn creature_ground_at(&self, x: i32, z: i32) -> Option<i32> {
        let cx = x.div_euclid(CHUNK);
        let cz = z.div_euclid(CHUNK);
        if !self.chunks.contains_key(&ckey(cx, cz)) {
            return None;
        }
        let y = self.top_at(x, z);
        let def = data::block_by_id(self.get(x, y, z));
        if !def.solid || def.liquid || def.cross || crate::data::is_tree(def.id) {
            return None;
        }
        Some(y)
    }

    /// Find a spawn position（JS findSpawn 移植：种子派生、400 次随机逐步扩大搜索、网格兜底）。
    /// 锚定在传入列附近以保证区块已生成（JS 为绝对坐标，此处取相对偏移保持流式中心一致）。
    pub fn find_spawn(&self, x: i32, z: i32) -> Vec3 {
        let seab = data::SEA + self.biome().sea_lift;
        let mut rng = crate::rng::Rng::new(self.seed ^ 0xB00B5);
        let valid = |wx: i32, wz: i32| -> bool {
            let y = self.top_at(wx, wz);
            // 水面以上至少 1 格；表面与脚下都必须是实体陆地（排除水面/悬空/树冠）
            if y <= seab + 1 {
                return false;
            }
            let d = data::block_by_id(self.get(wx, y, wz));
            if !d.solid || d.liquid || crate::data::is_tree(d.id) {
                return false;
            }
            let below = data::block_by_id(self.get(wx, y - 1, wz));
            if !(below.solid && !below.liquid) {
                return false;
            }
            // Ensure player body & eye height are clear of solid blocks
            !data::block_by_id(self.get(wx, y + 1, wz)).solid
                && !data::block_by_id(self.get(wx, y + 2, wz)).solid
        };
        let valid_open = |wx: i32, wz: i32| -> bool {
            if !valid(wx, wz) {
                return false;
            }
            let y = self.top_at(wx, wz);
            // Require at least 3 of 4 cardinal neighbors to be clear at eye level
            // so the player does not spawn staring directly into a sheer cliff wall.
            let mut open_sides = 0;
            for (ox, oz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                if !data::block_by_id(self.get(wx + ox, y + 1, wz + oz)).solid
                    && !data::block_by_id(self.get(wx + ox, y + 2, wz + oz)).solid
                {
                    open_sides += 1;
                }
            }
            open_sides >= 3
        };
        // 就近优先：先找视野开阔的安全平地，再降级到基础合法陆地
        let mut fallback: Option<(i32, i32)> = None;
        for r in 0..120 {
            let range = (8 + r * 2) as f32;
            let wx = x + ((rng.next() * range * 2.0 - range) as i32);
            let wz = z + ((rng.next() * range * 2.0 - range) as i32);
            if valid_open(wx, wz) {
                return Vec3::new(
                    wx as f32 + 0.5,
                    self.top_at(wx, wz) as f32 + 2.0,
                    wz as f32 + 0.5,
                );
            }
            if fallback.is_none() && valid(wx, wz) {
                fallback = Some((wx, wz));
            }
        }
        if let Some((wx, wz)) = fallback {
            return Vec3::new(
                wx as f32 + 0.5,
                self.top_at(wx, wz) as f32 + 2.0,
                wz as f32 + 0.5,
            );
        }
        for gx in (-256..=256).step_by(8) {
            for gz in (-256..=256).step_by(8) {
                let wx = x + gx;
                let wz = z + gz;
                if valid(wx, wz) {
                    return Vec3::new(
                        wx as f32 + 0.5,
                        self.top_at(wx, wz) as f32 + 2.0,
                        wz as f32 + 0.5,
                    );
                }
            }
        }
        // 终极兜底：取锚点附近最高实体地形（尽量不返回水面）
        let mut best: Option<(i32, i32, i32)> = None;
        for gx in (-64..=64).step_by(4) {
            for gz in (-64..=64).step_by(4) {
                let wx = x + gx;
                let wz = z + gz;
                let y = self.top_at(wx, wz);
                let d = data::block_by_id(self.get(wx, y, wz));
                if d.solid && !d.liquid && best.map(|b| y > b.2).unwrap_or(true) {
                    best = Some((wx, wz, y));
                }
            }
        }
        if let Some((wx, wz, y)) = best {
            return Vec3::new(wx as f32 + 0.5, y as f32 + 2.0, wz as f32 + 0.5);
        }
        Vec3::new(
            x as f32 + 0.5,
            self.top_at(x, z) as f32 + 2.0,
            z as f32 + 0.5,
        )
    }

    /// Voxel raycast powered by `horizon_world::world_ray::clip_world`
    /// (JS 语义：命中=非空气且非液体，穿水、中植物).
    pub fn raycast(
        &self,
        origin: impl Into<bevy::math::DVec3>,
        dir: Vec3,
        max_dist: f32,
    ) -> Option<([i32; 3], [i32; 3], f32)> {
        self.raycast_with_fluids(origin.into(), dir, max_dist, RayFluidMode::None)
    }

    /// Fluid-aware raycast powered by `horizon_world::world_ray::clip_world`
    /// (`RayFluidMode::SourceOnly`), enabling liquid scanning and fluid interaction.
    pub fn raycast_fluid(
        &self,
        origin: impl Into<bevy::math::DVec3>,
        dir: Vec3,
        max_dist: f32,
    ) -> Option<([i32; 3], [i32; 3], f32)> {
        self.raycast_with_fluids(origin.into(), dir, max_dist, RayFluidMode::SourceOnly)
    }

    fn raycast_with_fluids(
        &self,
        origin: bevy::math::DVec3,
        dir: Vec3,
        max_dist: f32,
        fluids: RayFluidMode,
    ) -> Option<([i32; 3], [i32; 3], f32)> {
        if !origin.is_finite()
            || !dir.is_finite()
            || origin.abs().max_element() > 1_000_000.0
            || dir.length_squared() < 1e-12
            || !max_dist.is_finite()
            || max_dist <= 0.0
        {
            return None;
        }
        let ndir = dir.as_dvec3().normalize();
        let start = HVec3::new(origin.x, origin.y, origin.z);
        let end = HVec3::new(
            origin.x + ndir.x * f64::from(max_dist),
            origin.y + ndir.y * f64::from(max_dist),
            origin.z + ndir.z * f64::from(max_dist),
        );
        let mut adapter = StarforgeRayWorld { world: self };
        match clip_world(&mut adapter, start, end, RayBlockMode::Outline, fluids, 256) {
            Ok(RayResult { hit, miss: false }) => {
                let dist = hit.location.subtract(start).length() as f32;
                if dist > max_dist {
                    return None;
                }
                let normal = if hit.inside {
                    [0, 0, 0]
                } else {
                    hit.direction.normal()
                };
                Some(([hit.block.x, hit.block.y, hit.block.z], normal, dist))
            }
            _ => None,
        }
    }

    /// Serialize modified chunks: { "cx,cz": rle }
    pub fn serialize_mods(&self) -> HashMap<String, Vec<u16>> {
        // Preserve modifications loaded from an older save even if the player
        // did not touch those chunks during this session.
        let mut out = self.saved_mods.clone();
        for c in self.chunks.values() {
            if c.modified {
                out.insert(strkey(c.cx, c.cz), c.encoded());
            }
        }
        out
    }

    /// Chebyshev distance between two chunk coords.
    pub fn cheb(cx: i32, cz: i32, pcx: i32, pcz: i32) -> i32 {
        (cx - pcx).abs().max((cz - pcz).abs())
    }
}

/// Adapter exposing Starforge's `World` to `horizon_world::world_ray::clip_world`.
struct StarforgeRayWorld<'a> {
    world: &'a World,
}

impl RayWorld for StarforgeRayWorld<'_> {
    type Error = std::convert::Infallible;
    type Block = u8;
    type Fluid = u8;

    fn clip_height(&self) -> Option<std::ops::Range<i32>> {
        Some(0..WORLD_H)
    }

    fn block_state(&mut self, p: BlockPos) -> Result<u8, Self::Error> {
        Ok(self.world.get(p.x, p.y, p.z))
    }

    fn fluid_state(&mut self, p: BlockPos) -> Result<u8, Self::Error> {
        Ok(self.world.get(p.x, p.y, p.z))
    }

    fn block_shape(
        &mut self,
        state: u8,
        _p: BlockPos,
        _mode: RayBlockMode,
    ) -> Result<VoxelShape, Self::Error> {
        let def = data::block_by_id(state);
        if def.id != ids::AIR && !def.liquid {
            Ok(VoxelShape::block())
        } else {
            Ok(VoxelShape::empty())
        }
    }

    fn interaction_shape(&mut self, _state: u8, _p: BlockPos) -> Result<VoxelShape, Self::Error> {
        Ok(VoxelShape::empty())
    }

    fn fluid_is_source(&mut self, state: u8) -> Result<bool, Self::Error> {
        Ok(data::block_by_id(state).liquid)
    }

    fn fluid_is_empty(&mut self, state: u8) -> Result<bool, Self::Error> {
        Ok(!data::block_by_id(state).liquid)
    }

    fn fluid_is_water(&mut self, state: u8) -> Result<bool, Self::Error> {
        Ok(state == ids::WATER)
    }

    fn fluid_shape(&mut self, state: u8, _p: BlockPos) -> Result<VoxelShape, Self::Error> {
        if data::block_by_id(state).liquid {
            Ok(VoxelShape::block())
        } else {
            Ok(VoxelShape::empty())
        }
    }
}

fn chunk_neighbours(cx: i32, cz: i32) -> impl Iterator<Item = (i32, i32)> {
    (-1..=1).flat_map(move |dz| {
        (-1..=1)
            .filter(move |&dx| dx != 0 || dz != 0)
            .map(move |dx| (cx + dx, cz + dz))
    })
}

/// Visit each perimeter once, in the original north-to-south row order.
/// No square-interior scans, temporary vectors or repeated corner visits.
fn chunk_ring(cx: i32, cz: i32, radius: i32) -> impl Iterator<Item = (i32, i32)> {
    (-radius..=radius).flat_map(move |dz| {
        let step = if dz.abs() == radius {
            1
        } else {
            (2 * radius) as usize
        };
        (-radius..=radius)
            .step_by(step)
            .map(move |dx| (cx + dx, cz + dz))
    })
}

// ===================== Mesh building =====================
mod skylight;

#[derive(Default)]
pub struct VoxelMesh {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub tangents: Vec<[f32; 4]>,
    pub uvs: Vec<[f32; 2]>,
    pub aos: Vec<f32>,
    pub material_ids: Vec<u32>,
    pub colors: Vec<[f32; 4]>,
    // Opaque quads only. Packed into the unused alpha channel at upload.
    sky: Vec<[u8; 4]>,
    pub indices: Vec<u32>,
}

impl VoxelMesh {
    fn new() -> Self {
        Self::default()
    }

    fn is_empty(&self) -> bool {
        self.positions.is_empty()
    }

    fn append(&mut self, mut other: Self) {
        let base = self.positions.len() as u32;
        self.positions.append(&mut other.positions);
        self.normals.append(&mut other.normals);
        self.tangents.append(&mut other.tangents);
        self.uvs.append(&mut other.uvs);
        self.aos.append(&mut other.aos);
        self.material_ids.append(&mut other.material_ids);
        self.colors.append(&mut other.colors);
        self.indices
            .extend(other.indices.into_iter().map(|index| index + base));
    }

    /// Deterministic FNV-1a signature over the full vertex/index stream. C01
    /// uses it as the "same seed → same mesh" regression gate around the
    /// MeshBuilder refactor; f32 values are hashed by exact bits so a changed
    /// AO value, UV or winding order cannot pass silently.
    pub fn signature(&self) -> u64 {
        const OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
        const PRIME: u64 = 0x0000_0100_0000_01b3;
        let mut hash = OFFSET_BASIS;
        let write = |hash: &mut u64, bytes: &[u8]| {
            for byte in bytes {
                *hash ^= u64::from(*byte);
                *hash = hash.wrapping_mul(PRIME);
            }
        };
        for position in &self.positions {
            for value in position {
                write(&mut hash, &value.to_bits().to_le_bytes());
            }
        }
        for normal in &self.normals {
            for value in normal {
                write(&mut hash, &value.to_bits().to_le_bytes());
            }
        }
        for tangent in &self.tangents {
            for value in tangent {
                write(&mut hash, &value.to_bits().to_le_bytes());
            }
        }
        for uv in &self.uvs {
            for value in uv {
                write(&mut hash, &value.to_bits().to_le_bytes());
            }
        }
        for ao in &self.aos {
            write(&mut hash, &ao.to_bits().to_le_bytes());
        }
        for material_id in &self.material_ids {
            write(&mut hash, &material_id.to_le_bytes());
        }
        for color in &self.colors {
            for value in color {
                write(&mut hash, &value.to_bits().to_le_bytes());
            }
        }
        for index in &self.indices {
            write(&mut hash, &index.to_le_bytes());
        }
        hash
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MeshBucket {
    Opaque,
    Cutout,
    Transparent,
    Emissive,
    Special,
    Liquid,
}

// Recess only exposed water. A submerged voxel fills its entire layer.
pub(crate) const WATER_HEIGHT: f32 = 7.0 / 8.0;

fn free_water_surface(above: u8) -> bool {
    above != ids::WATER && !data::block_by_id(above).solid
}

fn mesh_bucket(def: &data::Block) -> MeshBucket {
    if def.liquid {
        MeshBucket::Liquid
    } else if def.cross || (def.transparent && def.fancy) {
        MeshBucket::Cutout
    } else if def.transparent {
        MeshBucket::Transparent
    } else if def.glow || def.id == ids::URANIUM_ORE {
        MeshBucket::Emissive
    } else if def.machine.is_some() || def.lowbox.is_some() {
        MeshBucket::Special
    } else {
        MeshBucket::Opaque
    }
}

fn should_emit_face(
    id: u8,
    def: &data::Block,
    neighbor_id: u8,
    neighbor: &data::Block,
    face: usize,
) -> bool {
    // Inset machine chassis no longer cover the neighbouring block's face.
    if neighbor.machine.is_some() || def.machine.is_some() && face != 3 {
        return true;
    }
    if def.liquid {
        return !(neighbor_id == id || (neighbor.solid && !neighbor.transparent));
    }
    if def.lowbox.is_some() && face == 3 {
        return !(neighbor.solid && !neighbor.transparent);
    }
    if def.fancy && neighbor.fancy {
        return false;
    }
    if def.transparent {
        return !(neighbor.solid && !neighbor.transparent) && neighbor_id != id;
    }
    !(neighbor.solid && !neighbor.transparent && !neighbor.cross && neighbor.lowbox.is_none())
}

#[derive(Default)]
pub struct ChunkMeshBuckets<T = VoxelMesh> {
    pub opaque: Option<T>,
    pub cutout: Option<T>,
    pub transparent: Option<T>,
    pub emissive: Option<T>,
    pub special: Option<T>,
    pub liquid: Option<T>,
}

impl ChunkMeshBuckets {
    fn prepare(self) -> ChunkMeshBuckets<PreparedBucket> {
        ChunkMeshBuckets {
            opaque: self.opaque.map(|m| PreparedBucket::new(m, true)),
            cutout: self.cutout.map(|m| PreparedBucket::new(m, true)),
            transparent: self.transparent.map(|m| PreparedBucket::new(m, false)),
            emissive: self.emissive.map(|m| PreparedBucket::new(m, true)),
            special: self.special.map(|m| PreparedBucket::new(m, true)),
            liquid: self.liquid.map(|m| PreparedBucket::new(m, false)),
        }
    }

    fn combined_solid(self) -> Option<VoxelMesh> {
        let mut combined = VoxelMesh::new();
        for mesh in [
            self.opaque,
            self.cutout,
            self.transparent,
            self.emissive,
            self.special,
        ]
        .into_iter()
        .flatten()
        {
            combined.append(mesh);
        }
        (!combined.is_empty()).then_some(combined)
    }
}

/// Face table: dir, shade. Order: +X, -X, +Y, -Y, +Z, -Z.
const FACE_DIRS: [[i32; 3]; 6] = [
    [1, 0, 0],
    [-1, 0, 0],
    [0, 1, 0],
    [0, -1, 0],
    [0, 0, 1],
    [0, 0, -1],
];
// Keep a subtle voxel-face orientation cue without baking most of the scene's
// contrast into vertex color. Real-time sunlight and its shadow map now carry
// more of the lighting relationship, so cast shadows remain visible.
const FACE_SHADE: [f32; 6] = [0.90, 0.90, 1.00, 0.70, 0.80, 0.80];

/// Single meshing seam from a stable [`SurfaceMaterialId`] to an atlas UV
/// rect. The catalog audit guarantees registered blocks resolve; the
/// fallback only covers unknown ids and mirrors the legacy unknown-name path.
fn surface_uv(atlas: &crate::textures::Atlas, material: SurfaceMaterialId) -> [f32; 4] {
    atlas
        .uv_rect_material(material)
        .unwrap_or_else(|| atlas.uv_rect(catalog::FALLBACK_TILE))
}

/// C01 MeshBuilder entry, expanded by C02 into render-compatible buckets.
pub struct ChunkMeshBuilder<'a> {
    hood: &'a ChunkNeighborhood,
    cx: i32,
    cz: i32,
    water_tint: u32,
    atlas: &'a crate::textures::Atlas,
    opaque: VoxelMesh,
    cutout: VoxelMesh,
    transparent: VoxelMesh,
    emissive: VoxelMesh,
    special: VoxelMesh,
    liquid: VoxelMesh,
}

impl<'a> ChunkMeshBuilder<'a> {
    pub fn from_neighborhood(
        hood: &'a ChunkNeighborhood,
        cx: i32,
        cz: i32,
        water_tint: u32,
        atlas: &'a crate::textures::Atlas,
    ) -> Self {
        Self {
            hood,
            cx,
            cz,
            water_tint,
            atlas,
            opaque: VoxelMesh::new(),
            cutout: VoxelMesh::new(),
            transparent: VoxelMesh::new(),
            emissive: VoxelMesh::new(),
            special: VoxelMesh::new(),
            liquid: VoxelMesh::new(),
        }
    }

    pub fn build(mut self) -> ChunkMeshBuckets {
        let hood = self.hood;
        let atlas = self.atlas;
        let cx = self.cx;
        let cz = self.cz;
        let x0 = cx * CHUNK;
        let z0 = cz * CHUNK;
        let water_tint = self.water_tint;
        let tint = [
            ((water_tint >> 16) & 0xFF) as f32 / 255.0,
            ((water_tint >> 8) & 0xFF) as f32 / 255.0,
            (water_tint & 0xFF) as f32 / 255.0,
        ];

        let hillsides = hood.hillsides();
        let skylight = skylight::Skylight::build(hood);
        for y in 0..hood.layers {
            for lz in 0..CHUNK {
                for lx in 0..CHUNK {
                    // The halo keeps the six adjacent cells and all
                    // AO taps in bounds, including the bottom and top layers.
                    let index = ChunkNeighborhood::idx(
                        lx as usize + ChunkNeighborhood::PAD,
                        (y + 1) as usize,
                        lz as usize + ChunkNeighborhood::PAD,
                    );
                    let id = hood.cells[index];
                    if id == ids::AIR {
                        continue;
                    }
                    let def = data::block_by_id(id);
                    // Interior rock is by far the common case. Avoid building
                    // six face descriptors, including their world coordinates.
                    if FULL_CUBE[id as usize] && hood.enclosed(index) {
                        continue;
                    }
                    // All six faces inside a uniform liquid are hidden.
                    // Avoid material, tint and per-face work below the surface.
                    if def.liquid
                        && FACE_STEPS
                            .iter()
                            .all(|&step| hood.cells[index.wrapping_add_signed(step)] == id)
                    {
                        continue;
                    }
                    let bucket = mesh_bucket(def);
                    let wx = x0 + lx;
                    let wz = z0 + lz;
                    if def.cross {
                        let material = catalog::cross_material(id);
                        foliage::tuft(
                            &mut self.cutout,
                            [wx, y, wz],
                            id,
                            material,
                            surface_uv(atlas, material),
                        );
                        continue;
                    }
                    // The animated chassis belongs to machine_fx. Keep only a
                    // textured mounting plate here, without changing hitboxes.
                    let lb = if id == ids::WATER
                        && free_water_surface(hood.cells[index + ChunkNeighborhood::LAYER])
                    {
                        WATER_HEIGHT
                    } else if def.machine.is_some() {
                        0.035
                    } else {
                        def.lowbox.unwrap_or(1.0)
                    };
                    let (y0, y1) = (y as f32, y as f32 + lb);
                    let pigment = ecology::landscape_tint(id, wx, y, wz);
                    for f in 0..6 {
                        let dir = FACE_DIRS[f];
                        let adjacent = index.wrapping_add_signed(FACE_STEPS[f]);
                        let n_id = hood.cells[adjacent];
                        let n_def = data::block_by_id(n_id);
                        let emit = should_emit_face(id, def, n_id, n_def, f);
                        if !emit {
                            continue;
                        }
                        let material = catalog::face_material(id, f);
                        let [u0, v0, u1, v1] = surface_uv(atlas, material);
                        let shade = if def.liquid {
                            0.72 + FACE_SHADE[f] * 0.28
                        } else {
                            FACE_SHADE[f]
                        };
                        let mut corners = face_corners(wx as f32, wz as f32, y0, y1, f);
                        if def.machine.is_some() {
                            for (x, _, z) in &mut corners {
                                *x += if *x == wx as f32 { 0.055 } else { -0.055 };
                                *z += if *z == wz as f32 { 0.055 } else { -0.055 };
                            }
                        }
                        // UV mapping: u across horizontal, v follows y (v0 = tile top, v1 = tile bottom)
                        let uv = face_uvs(f, [u0, v0, u1, v1]);
                        if def.liquid {
                            let depths = if dir[1] > 0 && id == ids::WATER {
                                hood.water_corner_depths(index, y as usize)
                            } else {
                                [1.0; 4]
                            };
                            let cols = depths.map(|depth| {
                                [
                                    tint[0] * shade,
                                    tint[1] * shade,
                                    tint[2] * shade,
                                    depth / 15.0,
                                ]
                            });
                            emit_quad_col(
                                &mut self.liquid,
                                corners,
                                uv,
                                cols,
                                [1.0; 4],
                                dir.map(|v| v as f32),
                                material,
                            );
                        } else {
                            let mut normal = dir.map(|v| v as f32);
                            let mut shade = shade;
                            let mut aos = hood.face_ao(adjacent, f);
                            if y >= SEA + 3
                                && f != 3
                                && let Some(map) = &hillsides
                                && upland_surface(id)
                            {
                                let slope = map[(lz * CHUNK + lx) as usize];
                                if (0..=3).contains(&(slope.height - y)) {
                                    normal = slope.normal(normal);
                                    shade += (1. - shade) * slope.blend;
                                    if slope.height == y || id == ids::SNOW {
                                        shade *= slope.tint();
                                    }
                                    aos = aos.map(|v| v + (1. - v) * slope.blend * 0.8);
                                }
                            }
                            let tint = pigment;
                            let cols = aos.map(|ao| {
                                let value = shade * ao;
                                [value * tint[0], value * tint[1], value * tint[2], 1.0]
                            });
                            if bucket == MeshBucket::Opaque {
                                self.opaque.sky.push(skylight.corners(adjacent, f));
                            }
                            let target = match bucket {
                                MeshBucket::Opaque => &mut self.opaque,
                                MeshBucket::Cutout => &mut self.cutout,
                                MeshBucket::Transparent => &mut self.transparent,
                                MeshBucket::Emissive => &mut self.emissive,
                                MeshBucket::Special => &mut self.special,
                                MeshBucket::Liquid => unreachable!("liquids handled above"),
                            };
                            if matches!(id, ids::LAMP | ids::CRYSTAL_LAMP) {
                                emit_lamp_face(target, corners, normal, material, atlas, shade);
                            } else {
                                emit_quad_col(target, corners, uv, cols, aos, normal, material);
                                if def.fancy {
                                    foliage::shade_leaf(
                                        target,
                                        hood,
                                        index,
                                        [wx, y, wz],
                                        corners,
                                        normal,
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }
        ChunkMeshBuckets {
            opaque: (!self.opaque.is_empty()).then_some(self.opaque),
            cutout: (!self.cutout.is_empty()).then_some(self.cutout),
            transparent: (!self.transparent.is_empty()).then_some(self.transparent),
            emissive: (!self.emissive.is_empty()).then_some(self.emissive),
            special: (!self.special.is_empty()).then_some(self.special),
            liquid: (!self.liquid.is_empty()).then_some(self.liquid),
        }
    }
}

/// Build chunk mesh buckets directly from an owned/borrowed `ChunkNeighborhood`
/// snapshot without touching `World` (used by background async meshing workers).
pub fn build_chunk_mesh_from_neighborhood(
    hood: &ChunkNeighborhood,
    cx: i32,
    cz: i32,
    water_tint: u32,
    atlas: &crate::textures::Atlas,
) -> ChunkMeshBuckets {
    ChunkMeshBuilder::from_neighborhood(hood, cx, cz, water_tint, atlas).build()
}

pub fn build_chunk_mesh_buckets(
    world: &World,
    c: &Chunk,
    atlas: &crate::textures::Atlas,
) -> ChunkMeshBuckets {
    let hood = ChunkNeighborhood::capture(world, c);
    build_chunk_mesh_from_neighborhood(&hood, c.cx, c.cz, world.biome().water_tint, atlas)
}

/// Build solid + water meshes for one chunk. Neighbors must exist.
pub fn build_chunk_meshes(
    world: &World,
    c: &Chunk,
    atlas: &crate::textures::Atlas,
) -> (Option<VoxelMesh>, Option<VoxelMesh>) {
    let mut buckets = build_chunk_mesh_buckets(world, c, atlas);
    let liquid = buckets.liquid.take();
    (buckets.combined_solid(), liquid)
}

/// Corners for a face (4 positions). y0/y1 already account for lowbox height.
fn face_corners(x: f32, z: f32, y0: f32, y1: f32, face: usize) -> [(f32, f32, f32); 4] {
    match face {
        0 => [
            (x + 1.0, y0, z),
            (x + 1.0, y0, z + 1.0),
            (x + 1.0, y1, z),
            (x + 1.0, y1, z + 1.0),
        ], // +X
        1 => [(x, y0, z + 1.0), (x, y0, z), (x, y1, z + 1.0), (x, y1, z)], // -X
        2 => [
            (x, y1, z),
            (x + 1.0, y1, z),
            (x, y1, z + 1.0),
            (x + 1.0, y1, z + 1.0),
        ], // +Y
        3 => [
            (x, y0, z),
            (x + 1.0, y0, z),
            (x, y0, z + 1.0),
            (x + 1.0, y0, z + 1.0),
        ], // -Y
        4 => [
            (x + 1.0, y0, z + 1.0),
            (x, y0, z + 1.0),
            (x + 1.0, y1, z + 1.0),
            (x, y1, z + 1.0),
        ], // +Z
        _ => [(x, y0, z), (x + 1.0, y0, z), (x, y1, z), (x + 1.0, y1, z)], // -Z
    }
}

/// UVs per face: [u0,v_top, u1,v_bottom]; returns 4 corner uvs aligned with face_corners.
fn face_uvs(face: usize, rect: [f32; 4]) -> [[f32; 2]; 4] {
    let [u0, v0, u1, v1] = rect; // v0 = tile top, v1 = tile bottom
    match face {
        2 => [[u0, v0], [u1, v0], [u0, v1], [u1, v1]],
        3 => [[u0, v0], [u1, v0], [u0, v1], [u1, v1]],
        _ => [[u0, v1], [u1, v1], [u0, v0], [u1, v0]],
    }
}

/// Brightness multipliers for ambient occlusion levels 0 (fully occluded
/// corner) through 3 (open corner).
const AO_LEVELS: [f32; 4] = [0.5, 0.68, 0.85, 1.0];

/// The two in-plane axes of a face used for AO sampling.
fn face_tangents(face: usize) -> ([i32; 3], [i32; 3]) {
    match face {
        0 | 1 => ([0, 1, 0], [0, 0, 1]), // ±X spans Y/Z
        2 | 3 => ([1, 0, 0], [0, 0, 1]), // ±Y spans X/Z
        _ => ([1, 0, 0], [0, 1, 0]),     // ±Z spans X/Y
    }
}

// Each entry uses the same orientation as face_corners: moving from
// vertex 0 to 1 changes U, moving from 0 to 2 changes V.
const ROW: isize = ChunkNeighborhood::W as isize;
const LAYER: isize = ChunkNeighborhood::LAYER as isize;
const FACE_STEPS: [isize; 6] = [1, -1, LAYER, -LAYER, ROW, -ROW];
const FACE_UV_STEPS: [(isize, isize); 6] = [
    (ROW, LAYER),
    (-ROW, LAYER),
    (1, ROW),
    (1, ROW),
    (-1, LAYER),
    (1, LAYER),
];

const fn occlusion_table(full_only: bool) -> [bool; 256] {
    let mut flags = [false; 256];
    let mut i = 0;
    while i < data::BLOCKS.len() {
        let def = &data::BLOCKS[i];
        flags[def.id as usize] = def.solid
            && !def.transparent
            && !def.cross
            && def.machine.is_none()
            && (!full_only || def.lowbox.is_none());
        i += 1;
    }
    flags
}
pub(crate) const FULL_CUBE: [bool; 256] = occlusion_table(true);
const AO_OCCLUDER: [bool; 256] = occlusion_table(false);

/// Padded chunk snapshot shared by visibility, ambient occlusion and sky propagation.
/// Provides O(1) cache-friendly block reads for face culling and 8-sample AO
/// without touching `World.chunks: HashMap` inside the meshing triple loop.
pub struct ChunkNeighborhood {
    x0: i32,
    z0: i32,
    layers: i32,
    highland: bool,
    cells: Box<[u8]>,
}

// Keep the voxel silhouette, but let the terraces share the lighting of the
// mountainside underneath. Use the same filter at the streaming boundary.
#[derive(Default, Clone, Copy)]
pub(crate) struct Hillside {
    pub height: i32,
    grade: Vec3,
    pub blend: f32,
    edge_gain: f32,
}

impl Hillside {
    pub(crate) fn from_grid(y: f32, stride: f32, tops: &[f32], i: usize, row: usize) -> Self {
        let neighbours = [tops[i - 1], tops[i + 1], tops[i - row], tops[i + row]];
        if neighbours.contains(&0.) {
            return Self::default();
        }
        // Sobel weights suppress the alternating axis normals along
        // diagonal staircases. Don't filter across an unloaded corner.
        let diag = [
            tops[i - row - 1],
            tops[i - row + 1],
            tops[i + row - 1],
            tops[i + row + 1],
        ];
        let heights = if diag.contains(&0.) {
            neighbours
        } else {
            let [nw, ne, sw, se] = diag;
            let [w, e, n, s] = neighbours;
            [
                (nw + 2. * w + sw) * 0.25,
                (ne + 2. * e + se) * 0.25,
                (nw + 2. * n + ne) * 0.25,
                (sw + 2. * s + se) * 0.25,
            ]
        };
        Self::new(y, stride, heights)
    }

    pub fn new(height: f32, stride: f32, [west, east, north, south]: [f32; 4]) -> Self {
        let grade = Vec3::new(west - east, 2. * stride, north - south).normalize();
        let blend = crate::planet_scale::smoothstep((SEA + 3) as f32, 60., height)
            * if stride <= 1. {
                0.91
            } else if stride <= 2. {
                0.95
            } else {
                0.96
            };
        Self {
            height: height as i32,
            grade,
            blend,
            edge_gain: 0.,
        }
    }

    // Approximate fractional cover at the snow field margin. Both meshes
    // already have a one-cell halo, so no additional terrain samples are needed.
    pub fn snow_margin(&mut self, blocks: &[u8], i: usize, row: usize) {
        use ids::*;
        let id = blocks[i];
        if !matches!(id, SNOW | GRANITE | GNEISS | TILL) {
            return;
        }
        let mut coverage = 0;
        for j in [i - row, i, i + row] {
            for block in &blocks[j - 1..=j + 1] {
                coverage += i32::from(matches!(*block, SNOW | BLUE_ICE));
            }
        }
        self.edge_gain = match id {
            SNOW => -0.82 * (9 - coverage) as f32 / 9.,
            GNEISS => 0.36 * coverage as f32,
            _ => 0.17 * coverage as f32,
        };
    }

    pub fn tint(self) -> f32 {
        1. + self.edge_gain
    }

    pub fn normal(self, face: [f32; 3]) -> [f32; 3] {
        if self.blend == 0. {
            return face;
        }
        let axis = Vec3::from_array(face);
        if axis.dot(self.grade) < 0. {
            return face;
        }
        axis.lerp(self.grade, self.blend).normalize().to_array()
    }
}

pub(crate) fn upland_surface(id: u8) -> bool {
    use ids::*;
    ecology::turf(id)
        || matches!(
            id,
            LOAM | HUMUS
                | GRANITE
                | SLATE
                | GNEISS
                | TILL
                | BLUE_ICE
                | SNOW
                | LARCH_DUFF
                | CEDAR_DUFF
                | PODZOL
                | KARST
                | BASALT
                | ASH
                | OBSIDIAN
        )
}

/// Mean optical depth of the four columns meeting at a water vertex.
/// Dry columns count as zero. Keep at least one block for shoreline opacity.
pub(crate) fn water_vertex_depth(depths: &[u8], row: usize) -> f32 {
    let sum = depths[0] + depths[1] + depths[row] + depths[row + 1];
    f32::from(sum.max(4)) * 0.25
}

impl ChunkNeighborhood {
    // One cell for face corners plus the maximum sky propagation and rim reach.
    const PAD: usize = 1 + skylight::REACH;
    const W: usize = CHUNK as usize + 2 * Self::PAD;

    const LAYER: usize = Self::W * Self::W;

    #[inline]
    fn idx(px: usize, py: usize, pz: usize) -> usize {
        py * Self::LAYER + pz * Self::W + px
    }

    // Sample the four columns touching each +Y vertex in face_corners order.
    // The halo gives both chunks identical values at a shared edge. Dry cells
    // contribute zero depth, with a one-block minimum for shoreline opacity.
    fn water_corner_depths(&self, index: usize, y: usize) -> [f32; 4] {
        let mut depths = [0u8; 9];
        for (i, depth) in depths.iter_mut().enumerate() {
            let column = index - Self::W - 1 + (i / 3) * Self::W + i % 3;
            for offset in 0..=y.min(14) {
                if self.cells[column - offset * Self::LAYER] != ids::WATER {
                    break;
                }
                *depth += 1;
            }
        }
        [0, 1, 3, 4].map(|i| water_vertex_depth(&depths[i..], 3))
    }

    // The halo is already resident. Read only the top natural
    // surface in each column; roofs, caves and placed walls keep hard normals.
    fn hillsides(&self) -> Option<[Hillside; (CHUNK * CHUNK) as usize]> {
        if !self.highland {
            return None;
        }
        let mut tops = [0.; Self::LAYER];
        let mut surfaces = [ids::AIR; Self::LAYER];
        // Grade and snow coverage use a 3x3 stencil, not the wider sky halo.
        let border = Self::PAD - 1;
        let band = border..Self::W - border;
        for z in band.clone() {
            for x in band.clone() {
                let i = Self::idx(x, 0, z);
                for py in (SEA as usize..self.cells.len() / Self::LAYER - 1).rev() {
                    let id = self.cells[py * Self::LAYER + i];
                    if id == ids::AIR || data::is_tree(id) || data::block_by_id(id).cross {
                        continue;
                    }
                    if upland_surface(id) {
                        surfaces[i] = id;
                        tops[i] = (py - 1) as f32;
                    }
                    break;
                }
            }
        }
        let mut result = [Hillside::default(); (CHUNK * CHUNK) as usize];
        for (index, light) in result.iter_mut().enumerate() {
            let i = Self::idx(
                index % CHUNK as usize + Self::PAD,
                0,
                index / CHUNK as usize + Self::PAD,
            );
            let y = tops[i];
            if y < (SEA + 3) as f32 {
                continue;
            }
            *light = Hillside::from_grid(y, 1., &tops, i, Self::W);
            light.snow_margin(&surfaces, i, Self::W);
        }
        Some(result)
    }

    pub fn capture(world: &World, center: &Chunk) -> Self {
        let x0 = center.cx * CHUNK;
        let z0 = center.cz * CHUNK;
        let layers = center.layers();
        // Include the tallest neighbour so even diagnostic edge reads match.
        let height = chunk_neighbours(center.cx, center.cz)
            .filter_map(|(x, z)| world.get_chunk(x, z))
            .map(Chunk::layers)
            .max()
            .unwrap_or(0)
            .max(layers);
        let mut cells = vec![ids::AIR; Self::LAYER * (height as usize + 2)].into_boxed_slice();
        for y in 0..layers {
            let py = (y + 1) as usize;
            for lz in 0..CHUNK {
                let pz = lz as usize + Self::PAD;
                let src_start = lidx(0, y, lz);
                let dst_start = Self::idx(Self::PAD, py, pz);
                cells[dst_start..dst_start + CHUNK as usize]
                    .copy_from_slice(&center.data[src_start..src_start + CHUNK as usize]);
            }
        }
        // Each neighbour contributes one edge or one corner. Lookup once per
        // chunk instead of once per voxel.
        let pad = Self::PAD as i32;
        let span = |delta| match delta {
            -1 => (CHUNK - pad, 0, pad),
            0 => (0, pad, CHUNK),
            _ => (0, CHUNK + pad, pad),
        };
        for (cx, cz) in chunk_neighbours(center.cx, center.cz) {
            let Some(neighbour) = world.get_chunk(cx, cz) else {
                continue;
            };
            let (sx, dx, width) = span(cx - center.cx);
            let (sz, dz, depth) = span(cz - center.cz);
            // Both possible row widths are compile-time constants. Keep the
            // branch outside the loops so small copies inline on the main thread.
            let copy_rows = |cells: &mut [u8], width: usize| {
                for (src_layer, dst_layer) in neighbour
                    .data
                    .as_chunks::<{ (CHUNK * CHUNK) as usize }>()
                    .0
                    .iter()
                    .zip(
                        cells
                            .as_chunks_mut::<{ Self::LAYER }>()
                            .0
                            .iter_mut()
                            .skip(1),
                    )
                {
                    let mut src = lidx(sx, 0, sz);
                    let mut dst = Self::idx(dx as usize, 0, dz as usize);
                    for _ in 0..depth {
                        dst_layer[dst..dst + width].copy_from_slice(&src_layer[src..src + width]);
                        src += CHUNK as usize;
                        dst += Self::W;
                    }
                }
            };
            if width == CHUNK {
                copy_rows(&mut cells, CHUNK as usize);
            } else {
                copy_rows(&mut cells, Self::PAD);
            }
        }
        Self {
            x0,
            z0,
            cells,
            highland: matches!(world.biome().key, "lush" | "volcanic") && layers > SEA + 3,
            layers,
        }
    }

    #[inline]
    pub fn get_world(&self, wx: i32, wy: i32, wz: i32) -> u8 {
        if !(0..WORLD_H).contains(&wy) {
            return ids::AIR;
        }
        let px = wx - self.x0 + Self::PAD as i32;
        let pz = wz - self.z0 + Self::PAD as i32;
        if (0..Self::W as i32).contains(&px) && (0..Self::W as i32).contains(&pz) {
            self.cells
                .get(Self::idx(px as usize, (wy + 1) as usize, pz as usize))
                .copied()
                .unwrap_or(ids::AIR)
        } else {
            ids::AIR
        }
    }

    #[inline]
    fn enclosed(&self, index: usize) -> bool {
        // Check horizontal neighbours first while their cache line is hot.
        let solid = |i: usize| FULL_CUBE[self.cells[i] as usize];
        solid(index - 1)
            && solid(index + 1)
            && solid(index - Self::W)
            && solid(index + Self::W)
            && solid(index - Self::LAYER)
            && solid(index + Self::LAYER)
    }

    /// Sample each edge once for both corners sharing it. Two opaque
    /// neighbours always block the corner, irrespective of the diagonal.
    fn face_ao(&self, adjacent: usize, face: usize) -> [f32; 4] {
        let (u, v) = FACE_UV_STEPS[face];
        let sample = |d| AO_OCCLUDER[self.cells[adjacent.wrapping_add_signed(d)] as usize] as usize;
        let (left, right, bottom, top) = (sample(-u), sample(u), sample(-v), sample(v));
        let level = |a: usize, b: usize, diagonal| {
            if a + b == 2 {
                AO_LEVELS[0]
            } else {
                AO_LEVELS[3 - a - b - sample(diagonal)]
            }
        };
        [
            level(left, bottom, -u - v),
            level(right, bottom, u - v),
            level(left, top, -u + v),
            level(right, top, u + v),
        ]
    }
}

// Keep the housing within the original collision cube. Only exposed faces
// receive a bezel, four inward-facing walls and a recessed luminous panel.
fn emit_lamp_face(
    m: &mut VoxelMesh,
    corners: [(f32, f32, f32); 4],
    normal: [f32; 3],
    panel: SurfaceMaterialId,
    atlas: &crate::textures::Atlas,
    shade: f32,
) {
    let metal = catalog::material_by_key("metal_dark").unwrap().id;
    let n = Vec3::from(normal);
    let outer = [0, 1, 3, 2].map(|i| Vec3::from(corners[i]));
    let center = (outer[0] + outer[2]) * 0.5;
    let inner = outer.map(|v| v.lerp(center, 0.22));
    let back = inner.map(|v| v - n * 0.075);
    let mut face = |q: [Vec3; 4], dir: Vec3, id, brightness| {
        let [u, v, s, t] = surface_uv(atlas, id);
        emit_quad(
            m,
            q.map(|p| p.into()),
            [[u, v], [s, v], [u, t], [s, t]],
            brightness,
            dir.into(),
            id,
        );
    };
    for i in 0..4 {
        let j = (i + 1) % 4;
        face([outer[i], outer[j], inner[i], inner[j]], n, metal, shade);
        let inward = (center - (inner[i] + inner[j]) * 0.5).normalize();
        face(
            [inner[i], inner[j], back[i], back[j]],
            inward,
            metal,
            shade * 0.76,
        );
    }
    face([back[0], back[1], back[3], back[2]], n, panel, 1.);
}

fn emit_quad(
    m: &mut VoxelMesh,
    q: [(f32, f32, f32); 4],
    uv: [[f32; 2]; 4],
    bright: f32,
    n: [f32; 3],
    material: SurfaceMaterialId,
) {
    emit_quad_col(
        m,
        q,
        uv,
        [[bright, bright, bright, 1.0]; 4],
        [1.0; 4],
        n,
        material,
    );
}

fn emit_quad_col(
    m: &mut VoxelMesh,
    q: [(f32, f32, f32); 4],
    uv: [[f32; 2]; 4],
    cols: [[f32; 4]; 4],
    aos: [f32; 4],
    n: [f32; 3],
    material: SurfaceMaterialId,
) {
    let base = m.positions.len() as u32;
    let tangent = quad_tangent(q, uv, n);
    for i in 0..4 {
        m.positions.push([q[i].0, q[i].1, q[i].2]);
        m.normals.push(n);
        m.tangents.push(tangent);
        m.uvs.push(uv[i]);
        m.aos.push(aos[i]);
        m.material_ids.push(u32::from(material.raw()));
        m.colors.push(cols[i]);
    }
    // `face_corners` is ordered for UV continuity rather than uniform
    // winding. Choose the index direction from the declared normal so every
    // bucket can safely use back-face culling where appropriate.
    let geometric = Vec3::new(q[1].0 - q[0].0, q[1].1 - q[0].1, q[1].2 - q[0].2).cross(Vec3::new(
        q[2].0 - q[0].0,
        q[2].1 - q[0].1,
        q[2].2 - q[0].2,
    ));
    // AO-aware quad diagonal flip (Horizon mesher technique): flip the internal
    // triangle diagonal when aos[0] + aos[3] > aos[1] + aos[2] to eliminate
    // voxel ambient-occlusion interpolation anisotropy.
    let flip_ao = aos[0] + aos[3] > aos[1] + aos[2];
    let front_facing = geometric.dot(Vec3::from_array(n)) >= 0.0;
    match (front_facing, flip_ao) {
        (true, false) => {
            m.indices
                .extend_from_slice(&[base, base + 1, base + 2, base + 2, base + 1, base + 3])
        }
        (true, true) => {
            m.indices
                .extend_from_slice(&[base, base + 1, base + 3, base, base + 3, base + 2])
        }
        (false, false) => {
            m.indices
                .extend_from_slice(&[base, base + 2, base + 1, base + 2, base + 3, base + 1])
        }
        (false, true) => {
            m.indices
                .extend_from_slice(&[base, base + 3, base + 1, base, base + 2, base + 3])
        }
    }
}

fn quad_normal(q: [(f32, f32, f32); 4]) -> [f32; 3] {
    let a = Vec3::new(q[1].0 - q[0].0, q[1].1 - q[0].1, q[1].2 - q[0].2);
    let b = Vec3::new(q[2].0 - q[0].0, q[2].1 - q[0].1, q[2].2 - q[0].2);
    let normal = a.cross(b).normalize_or_zero();
    normal.to_array()
}

fn quad_tangent(q: [(f32, f32, f32); 4], uv: [[f32; 2]; 4], normal: [f32; 3]) -> [f32; 4] {
    let edge_a = Vec3::new(q[1].0 - q[0].0, q[1].1 - q[0].1, q[1].2 - q[0].2);
    let edge_b = Vec3::new(q[2].0 - q[0].0, q[2].1 - q[0].1, q[2].2 - q[0].2);
    let duv_a = Vec2::new(uv[1][0] - uv[0][0], uv[1][1] - uv[0][1]);
    let duv_b = Vec2::new(uv[2][0] - uv[0][0], uv[2][1] - uv[0][1]);
    let determinant = duv_a.x * duv_b.y - duv_a.y * duv_b.x;
    if determinant.abs() <= f32::EPSILON {
        return [1.0, 0.0, 0.0, 1.0];
    }
    let inverse = determinant.recip();
    let tangent = ((edge_a * duv_b.y - edge_b * duv_a.y) * inverse).normalize_or_zero();
    // A tilted terrain normal needs an orthogonal tangent for its pixel detail.
    let n = Vec3::from_array(normal);
    let tangent = if n.dot(tangent).abs() > 1e-6 {
        (tangent - n * n.dot(tangent)).normalize_or_zero()
    } else {
        tangent
    };
    let bitangent = ((edge_b * duv_a.x - edge_a * duv_b.x) * inverse).normalize_or_zero();
    let handedness = if Vec3::from_array(normal).cross(tangent).dot(bitangent) < 0.0 {
        -1.0
    } else {
        1.0
    };
    [tangent.x, tangent.y, tangent.z, handedness]
}

// ---------- 远景模拟地形（JS ensureFarMesh / tickFar 移植） ----------
// 流式区块视距之外的地表被一张低细节高度场网格覆盖（纯噪声高度 + 地表瓦片平均色），
// 否则高空视角下地形在视距边缘戛然而止，曲率变形与区块流式边缘完全暴露（巨大闪动/残影）。

pub const FAR_N: usize = 193; // 193×193 顶点（FAR_STEP 16 时覆盖 ±1536 格视距，网格比旧 129×129 细一倍）
pub const FAR_STEP: f32 = 16.0; // 格/单元 → ±1536 格视距
pub const FAR_SNAP: f32 = 64.0; // 中心对齐（格，跨格才重建）
pub const FAR_SINK: f32 = 2.2; // 下沉偏置：近处由真实区块覆盖

/// 远景网格的基准数据（自定义顶点属性）：原始地表色与原始高度。
/// `update_far_hole_alpha` 每帧从基准值重新计算过渡混合（alpha、向雾色
/// 渐隐、高度下沉），避免在已混合的 COLOR/POSITION 上反复叠加造成漂移。
pub const FAR_BASE_COLOR: bevy::mesh::MeshVertexAttribute = bevy::mesh::MeshVertexAttribute::new(
    "Far_Base_Color",
    8,
    bevy::render::render_resource::VertexFormat::Float32x4,
);
pub const FAR_BASE_HEIGHT: bevy::mesh::MeshVertexAttribute = bevy::mesh::MeshVertexAttribute::new(
    "Far_Base_Height",
    9,
    bevy::render::render_resource::VertexFormat::Float32,
);

/// 中心向外行序（96, 97, 95, 98, 94, …）：重建时新旧高度场接缝始终停留在
/// 网格边缘（最远、最不易察觉），不再从一侧到另一侧横扫整个远景。
pub fn far_row_order(i: usize) -> usize {
    let mid = FAR_N / 2;
    if i == 0 {
        mid
    } else if i % 2 == 1 {
        mid + i.div_ceil(2)
    } else {
        mid - i / 2
    }
}

/// 地表材质按透明度加权的平均色，材质缺失时给中性绿。
/// 返回**线性空间** RGB：图集像素是 sRGB，而 Bevy 的网格顶点色是线性值
/// （近处地形走 sRGB 纹理、由采样器自动转线性）。JS 原版 three.js 会为
/// 顶点色做同样的 sRGB→线性转换，Bevy 不会，所以这里必须手动转，
/// 否则远景地表会比近处地形亮约 2.4 倍。
pub(crate) fn far_material_avg(
    atlas: &crate::textures::Atlas,
    material: SurfaceMaterialId,
) -> [f32; 3] {
    let Some(t) = atlas.tile_material(material) else {
        return [0.5, 0.6, 0.4].map(srgb_to_linear);
    };
    // Match the last albedo mip: average linear light, excluding cutout holes.
    static LINEAR: std::sync::LazyLock<[f32; 256]> =
        std::sync::LazyLock::new(|| std::array::from_fn(|i| srgb_to_linear(i as f32 / 255.0)));
    let mut rgb = [0.0; 3];
    let mut weight = 0.0;
    for pixel in t {
        let a = pixel[3] as f32;
        for c in 0..3 {
            rgb[c] += LINEAR[pixel[c] as usize] * a;
        }
        weight += a;
    }
    rgb.map(|v| v / weight.max(1.0))
}

/// sRGB [0,1] → 线性 [0,1]（Bevy 顶点色要求线性空间）。
#[inline]
fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// 填充远景地形网格的行 `[from, to)`（原地修改，其余行保留原值；行序为中心向外）。
/// 高度/地表色与 JS `mapHeightAt` / `mapColorRGB` 同口径（纯噪声高度、海平面抬升、地表瓦片平均色）。
/// 顶点 alpha 恒为 1，挖空环由 `update_far_hole_alpha` 在 CPU 上每帧写入（JS 原版同口径）。
fn fill_far_rows(
    g: &WorldGen,
    atlas: &crate::textures::Atlas,
    cx: f32,
    cz: f32,
    from: usize,
    to: usize,
    mesh: &mut Mesh,
) {
    use bevy::mesh::VertexAttributeValues;
    let n = FAR_N * FAR_N;
    // Take ownership of staging buffers and put them back at the end. These
    // five arrays need not be copied on every 32-row staging pass.
    let mut positions: Vec<[f32; 3]> = match mesh.remove_attribute(Mesh::ATTRIBUTE_POSITION) {
        Some(VertexAttributeValues::Float32x3(v)) => v,
        _ => vec![[0.0; 3]; n],
    };
    let mut colors: Vec<[f32; 4]> = match mesh.remove_attribute(Mesh::ATTRIBUTE_COLOR) {
        Some(VertexAttributeValues::Float32x4(v)) => v,
        _ => vec![[1.0; 4]; n],
    };
    // 基准数据：原始地表色（sRGB→线性后）与原始高度。update_far_hole_alpha
    // 每帧从这些基准值重新计算过渡混合，避免在已混合颜色上反复叠加。
    let mut base_colors: Vec<[f32; 4]> = match mesh.remove_attribute(FAR_BASE_COLOR) {
        Some(VertexAttributeValues::Float32x4(v)) => v,
        _ => vec![[1.0; 4]; n],
    };
    let mut base_heights: Vec<f32> = match mesh.remove_attribute(FAR_BASE_HEIGHT) {
        Some(VertexAttributeValues::Float32(v)) => v,
        _ => vec![0.0; n],
    };
    let b = g.biome;
    let seab = g.sea() as f32;
    let wt = b.water_tint;
    // 与 far_material_avg 同理：水色也是 sRGB 值，转线性后写入顶点色，
    // 否则远景水面会比近处水（sRGB 纹理自动转线性）亮约 2.4 倍。
    let water_rgb = [
        srgb_to_linear(((wt >> 16) & 0xFF) as f32 / 255.0),
        srgb_to_linear(((wt >> 8) & 0xFF) as f32 / 255.0),
        srgb_to_linear((wt & 0xFF) as f32 / 255.0),
    ];
    let mut material_cache = HashMap::new();
    let half = (FAR_N as f32 - 1.0) / 2.0 * FAR_STEP;
    let to = to.min(FAR_N);
    for k in from..to {
        let iz = far_row_order(k);
        let wz = cz - half + iz as f32 * FAR_STEP;
        for ix in 0..FAR_N {
            let wx = cx - half + ix as f32 * FAR_STEP;
            let (height, sub) = g.column(wx.floor(), wz.floor());
            let mut h = height as f32;
            // alien 浮岛（JS mapHeightAt：h+6 <= fl.base → fl.base+fl.thick）
            let mut island_h = None;
            if b.key == "alien"
                && let Some((base, thick)) = g.float_island_at(wx, wz)
                && h + 6.0 <= base as f32
            {
                island_h = Some((base, thick));
                h = base as f32 + thick as f32;
            }
            let (y, col) = if h < seab && (!b.dry || b.lava) && island_h.is_none() {
                let depth = (seab - h).max(0.0);
                let sh = (0.78 - depth * 0.008).clamp(0.0, 1.0);
                (
                    seab + WATER_HEIGHT - 1.0,
                    [water_rgb[0] * sh, water_rgb[1] * sh, water_rgb[2] * sh, 1.0],
                )
            } else {
                let block = g.surface_block(h as i32, sub.map(|s| s.0));
                let material = catalog::face_material(block, 2);
                let avg = *material_cache
                    .entry(material)
                    .or_insert_with(|| far_material_avg(atlas, material));
                (h, [avg[0], avg[1], avg[2], 1.0])
            };
            let i = iz * FAR_N + ix;
            // 高度写入原始噪声高度（不下沉）；下沉量由 update_far_hole_alpha
            // 按过渡带 fade 统一写入：近处贴地、远处沉入 FAR_SINK。
            positions[i] = [wx, y, wz];
            colors[i] = col;
            base_colors[i] = col;
            base_heights[i] = y;
        }
    }
    // 法线：从基准高度场重算（边界行取自身差分，避免越界）。用 base_heights
    // 而非 positions，因为 positions 的 Y 已被过渡带下沉改写。
    let mut normals: Vec<[f32; 3]> = match mesh.remove_attribute(Mesh::ATTRIBUTE_NORMAL) {
        Some(VertexAttributeValues::Float32x3(v)) => v,
        _ => vec![[0.0, 1.0, 0.0]; n],
    };
    let y_at = |ix: usize, iz: usize| base_heights[iz * FAR_N + ix];
    // Only touched rows and their direct neighbours can have new slopes.
    let mut changed = [false; FAR_N];
    for k in from..to {
        let row = far_row_order(k);
        changed[row.saturating_sub(1)..=(row + 1).min(FAR_N - 1)].fill(true);
    }
    for (iz, dirty) in changed.into_iter().enumerate() {
        if !dirty {
            continue;
        }
        for ix in 0..FAR_N {
            let h_l = if ix > 0 {
                y_at(ix - 1, iz)
            } else {
                y_at(ix, iz)
            };
            let h_r = if ix + 1 < FAR_N {
                y_at(ix + 1, iz)
            } else {
                y_at(ix, iz)
            };
            let h_d = if iz > 0 {
                y_at(ix, iz - 1)
            } else {
                y_at(ix, iz)
            };
            let h_u = if iz + 1 < FAR_N {
                y_at(ix, iz + 1)
            } else {
                y_at(ix, iz)
            };
            let norm = Vec3::new(h_l - h_r, 2.0 * FAR_STEP, h_d - h_u).normalize();
            normals[iz * FAR_N + ix] = [norm.x, norm.y, norm.z];
        }
    }
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
    mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, colors);
    mesh.insert_attribute(FAR_BASE_COLOR, base_colors);
    mesh.insert_attribute(FAR_BASE_HEIGHT, base_heights);
}

/// 创建远景地形网格（193×193 高度场，±1536 格视距，顶点色为地表色）。
/// 使用默认 RenderAssetUsages（含 MAIN_WORLD），以便渲染后仍可原地更新顶点。
fn build_far_mesh(g: &WorldGen, atlas: &crate::textures::Atlas, cx: f32, cz: f32) -> Mesh {
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        bevy::asset::RenderAssetUsages::default(),
    );
    let mut indices: Vec<u32> = Vec::with_capacity((FAR_N - 1) * (FAR_N - 1) * 6);
    for iz in 0..(FAR_N as u32 - 1) {
        for ix in 0..(FAR_N as u32 - 1) {
            let a = iz * FAR_N as u32 + ix;
            let b = a + 1;
            let c = a + FAR_N as u32;
            let d = c + 1;
            indices.push(a);
            indices.push(c);
            indices.push(b);
            indices.push(b);
            indices.push(c);
            indices.push(d);
        }
    }
    mesh.insert_indices(Indices::U32(indices));
    fill_far_rows(g, atlas, cx, cz, 0, FAR_N, &mut mesh);
    mesh
}

/// 远景过渡带更新（每帧 / 移动后调用）：从基准属性重算并改写顶点。
///
/// - alpha：`smoothstep(r0², r1², d²)`，玩家周围由真实区块覆盖，远景在
///   r0..r1 间淡出（JS farHoleU 同口径，但 r0/r1 由调用方放宽以加宽过渡带）。
/// - RGB：在过渡带内向雾色（≈天空色）渐隐，让远景"融入天穹"而不是与
///   真实地形的纹理/明暗硬碰（JS 原版有强环境光掩盖，Bevy 物理光照下
///   纯色远景与纹理区块的色差太明显）。
/// - 高度：FAR_SINK 下沉量在过渡带内从 0 渐变到 2.2，消除过渡带边缘
///   真实地面与远景之间的高度台阶（近处贴地，远处沉入避免穿帮）。
///
/// 所有计算基于 FAR_BASE_COLOR / FAR_BASE_HEIGHT 基准值，每帧结果一致，
/// 不会因反复调用而累积漂移。
pub fn update_far_hole_alpha(
    mesh: &mut Mesh,
    px: f32,
    pz: f32,
    r0: f32,
    r1: f32,
    fog_rgb: [f32; 3],
) {
    use bevy::mesh::VertexAttributeValues;
    let (mut pos, mut col, mut base, mut heights) = (None, None, None, None);
    for (attr, values) in mesh.attributes_mut() {
        match values {
            VertexAttributeValues::Float32x3(v) if attr.id == Mesh::ATTRIBUTE_POSITION.id => {
                pos = Some(v)
            }
            VertexAttributeValues::Float32x4(v) => {
                if attr.id == Mesh::ATTRIBUTE_COLOR.id {
                    col = Some(v);
                } else if attr.id == FAR_BASE_COLOR.id {
                    base = Some(v);
                }
            }
            VertexAttributeValues::Float32(v) if attr.id == FAR_BASE_HEIGHT.id => heights = Some(v),
            _ => (),
        }
    }
    let (Some(positions), Some(colors), Some(base_colors), Some(base_heights)) =
        (pos, col, base, heights)
    else {
        return;
    };
    let r0_2 = r0 * r0;
    let r1_2 = r1 * r1;
    let span = (r1_2 - r0_2).max(1.0);
    for i in 0..positions.len() {
        let pos = &mut positions[i];
        let dx = pos[0] - px;
        let dz = pos[2] - pz;
        let d2 = dx * dx + dz * dz;
        let t = ((d2 - r0_2) / span).clamp(0.0, 1.0);
        let fade = t * t * (3.0 - 2.0 * t);
        let base = &base_colors[i];
        // Fade the seam, not the entire horizon to a featureless fog colour.
        // The normal distance-fog pass controls the atmospheric perspective.
        let haze = 0.18 * fade;
        colors[i] = [
            base[0] + (fog_rgb[0] - base[0]) * haze,
            base[1] + (fog_rgb[1] - base[1]) * haze,
            base[2] + (fog_rgb[2] - base[2]) * haze,
            fade,
        ];
        pos[1] = base_heights[i] - FAR_SINK * fade;
    }
}

// ---------- Streaming ----------

/// Chunk terrain meshes (cleared on planet switch).
#[derive(Component)]
pub struct ChunkMesh {
    /// 区块坐标用于流式卸载。
    pub cx: i32,
    pub cz: i32,
    /// Prevents one frame of the previous planet leaking through while its
    /// chunk entities are waiting for deferred despawn.
    pub world_seed: u32,
}

// Soft limit for starting more distant snapshots after collecting completed
// jobs. Never throttle collision generation, the first two rings or completion
// of a job already started. Always allow at least one job to avoid starvation.
fn defer_snapshot(ring: i32, submitted: bool, elapsed: std::time::Duration) -> bool {
    const BUDGET: std::time::Duration = std::time::Duration::from_micros(1500);
    ring > 2 && submitted && elapsed >= BUDGET
}

/// During loading we prime a bounded area. In play the main thread owns
/// only the safety ring, while workers own the outer rings. No redundant
/// full-distance scan or completion check is needed for an interactive frame.
impl ChunkTaskQueue {
    #[allow(clippy::too_many_arguments)]
    fn collect(
        &mut self,
        world: &mut World,
        epoch: u64,
        recentered: Option<(i32, i32)>,
        commands: &mut Commands,
        meshes: &mut Assets<Mesh>,
        mats: &crate::materials::TerrainMaterials,
        gen_budget: usize,
        upload_budget: usize,
        finished_gen: &mut Vec<(i64, GenChunkResult)>,
        finished_mesh: &mut Vec<(i64, MeshChunkResult)>,
    ) {
        let tasks = self;
        // 1. Poll completed Horizon-sized background chunk generation tasks
        finished_gen.clear();
        tasks.in_flight_gen.retain(|&key, task| {
            if finished_gen.len() < gen_budget
                && let Some(res) = check_ready(task)
            {
                finished_gen.push((key, res));
                false
            } else {
                true
            }
        });
        for (key, res) in finished_gen.drain(..) {
            if res.world_epoch != epoch
                || res.world_seed != world.seed
                || world.chunks.contains_key(&key)
            {
                continue;
            }
            world.accept_generated(res.cx, res.cz, res.prepared);
            tasks.completed_async_gen += 1;
        }
        if let Some((pcx, pcz)) = recentered {
            tasks
                .in_flight_gen
                .retain(|&key, _| World::cheb((key >> 32) as i32, key as i32, pcx, pcz) > 1);
        }

        // 2. Poll completed background neighborhood meshing tasks
        finished_mesh.clear();
        tasks.in_flight_mesh.retain(|&key, task| {
            if finished_mesh.len() >= upload_budget {
                return true;
            }
            if let Some(res) = check_ready(task) {
                finished_mesh.push((key, res));
                false
            } else {
                true
            }
        });
        for (key, res) in finished_mesh.drain(..) {
            if res.world_epoch != epoch || res.world_seed != world.seed {
                continue;
            }
            apply_chunk_buckets(
                world,
                key,
                res.cx,
                res.cz,
                res.mesh_revision,
                res.buckets,
                commands,
                meshes,
                mats,
            );
            tasks.completed_async_mesh += 1;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn enqueue(
        &mut self,
        world: &World,
        epoch: u64,
        pcx: i32,
        pcz: i32,
        start: i32,
        radius: i32,
        frame_start: Option<std::time::Instant>,
        atlas: &crate::textures::Atlas,
    ) {
        let tasks = self;
        // The landing screen owns a separate queue. No task can cross a world change.
        let max_in_flight =
            horizon_threads::sizing::for_pool(horizon_threads::sizing::Pool::Jobs).clamp(2, 8) * 2;
        let pool = AsyncComputeTaskPool::get();
        let shared_atlas = tasks
            .shared_atlas
            .get_or_insert_with(|| Arc::new(atlas.clone()))
            .clone();

        'bg_gen: for r in start..=radius + 1 {
            for (cx, cz) in chunk_ring(pcx, pcz, r) {
                if tasks.in_flight_gen.len() >= max_in_flight {
                    break 'bg_gen;
                }
                let key = ckey(cx, cz);
                if world.chunks.contains_key(&key) || tasks.in_flight_gen.contains_key(&key) {
                    continue;
                }
                let gen_arc = Arc::clone(&world.g);
                let world_seed = world.seed;
                let world_epoch = epoch;
                let task = pool.spawn(async move {
                    let data = gen_arc.gen_chunk_data(cx, cz);
                    GenChunkResult {
                        cx,
                        cz,
                        world_seed,
                        world_epoch,
                        prepared: PreparedChunk::build((data as Box<[u8]>).into_vec()),
                    }
                });
                tasks.in_flight_gen.insert(key, task);
            }
        }

        let mut submitted = false;
        'bg_mesh: for r in start..=radius {
            for (cx, cz) in chunk_ring(pcx, pcz, r) {
                if tasks.in_flight_mesh.len() >= max_in_flight {
                    break 'bg_mesh;
                }
                let key = ckey(cx, cz);
                if tasks.in_flight_mesh.contains_key(&key) {
                    continue;
                }
                let Some(c) = mesh_candidate(world, cx, cz) else {
                    continue;
                };
                if frame_start.is_some_and(|start| defer_snapshot(r, submitted, start.elapsed())) {
                    break 'bg_mesh;
                }
                let hood = ChunkNeighborhood::capture(world, c);
                submitted = true;
                let water_tint = world.biome().water_tint;
                let world_seed = world.seed;
                let world_epoch = epoch;
                let mesh_revision = c.mesh_revision;
                let atlas_arc = Arc::clone(&shared_atlas);
                let task = pool.spawn(async move {
                    let buckets =
                        build_chunk_mesh_from_neighborhood(&hood, cx, cz, water_tint, &atlas_arc);
                    MeshChunkResult {
                        cx,
                        cz,
                        world_seed,
                        world_epoch,
                        mesh_revision,
                        buckets: buckets.prepare(),
                    }
                });
                tasks.in_flight_mesh.insert(key, task);
            }
        }
    }

    // During landing, poll without blocking the UI. Generate the complete
    // 5x5 anchor before choosing a spawn, then mesh only with a full halo.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn landing_step(
        &mut self,
        world: &mut World,
        spawn: &mut Option<bevy::math::DVec3>,
        commands: &mut Commands,
        meshes: &mut Assets<Mesh>,
        atlas: &crate::textures::Atlas,
        mats: &crate::materials::TerrainMaterials,
        radius: i32,
    ) -> usize {
        self.collect(
            world,
            0,
            None,
            commands,
            meshes,
            mats,
            12,
            6,
            &mut Vec::new(),
            &mut Vec::new(),
        );
        if spawn.is_none() {
            let center = cf(96.);
            if !(center - 2..=center + 2)
                .all(|z| (center - 2..=center + 2).all(|x| world.get_chunk(x, z).is_some()))
            {
                self.enqueue(world, 0, center, center, 0, 1, None, atlas);
                return 0;
            }
            *spawn = Some(world.find_spawn(96, 96).as_dvec3());
        }
        let pos = spawn.unwrap();
        let (pcx, pcz) = (cf(pos.x), cf(pos.z));
        self.enqueue(world, 0, pcx, pcz, 0, radius, None, atlas);
        let ready = world
            .chunks
            .values()
            .filter(|c| !c.dirty && World::cheb(c.cx, c.cz, pcx, pcz) <= radius)
            .count();
        if ready == ((radius * 2 + 1).pow(2) as usize) {
            world.covered_radius = radius;
        }
        ready
    }
}

fn prime_rings(
    world: &mut World,
    pcx: i32,
    pcz: i32,
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    atlas: &crate::textures::Atlas,
    mats: &crate::materials::TerrainMaterials,
    gen_radius: i32,
    mesh_radius: i32,
    mut gen_left: usize,
    mut mesh_left: usize,
    pending: Option<&ChunkTaskQueue>,
) {
    'generation: for r in 0..=gen_radius {
        for (cx, cz) in chunk_ring(pcx, pcz, r) {
            if gen_left == 0 {
                break 'generation;
            }
            let key = ckey(cx, cz);
            if !world.chunks.contains_key(&key)
                && !pending.is_some_and(|q| q.in_flight_gen.contains_key(&key))
            {
                world.ensure_chunk(cx, cz);
                gen_left -= 1;
            }
        }
    }
    'meshing: for r in 0..=mesh_radius {
        for (cx, cz) in chunk_ring(pcx, pcz, r) {
            if mesh_left == 0 {
                break 'meshing;
            }
            let key = ckey(cx, cz);
            if pending.is_some_and(|q| q.in_flight_mesh.contains_key(&key)) {
                continue;
            }
            let Some(c) = mesh_candidate(world, cx, cz) else {
                continue;
            };
            let revision = c.mesh_revision;
            let buckets = build_chunk_mesh_buckets(world, c, atlas).prepare();
            apply_chunk_buckets(
                world, key, cx, cz, revision, buckets, commands, meshes, mats,
            );
            mesh_left -= 1;
        }
    }
}

fn mesh_candidate(world: &World, cx: i32, cz: i32) -> Option<&Chunk> {
    let chunk = world.get_chunk(cx, cz)?;
    // A completely mined chunk can be clean with zero render entities.
    (chunk.dirty && chunk_neighbours(cx, cz).all(|(x, z)| world.get_chunk(x, z).is_some()))
        .then_some(chunk)
}

/// Dirty meshes remain visible until their replacements are ready. Only
/// missing geometry (not a local edit) should bring the LOD fallback closer.
fn covered_radius(world: &World, pcx: i32, pcz: i32) -> i32 {
    for r in 0..=world.view_dist {
        if chunk_ring(pcx, pcz, r).any(|(cx, cz)| {
            world
                .get_chunk(cx, cz)
                .is_none_or(|c| c.dirty && !c.has_render_mesh())
        }) {
            return (r - 1).max(0);
        }
    }
    world.view_dist
}

fn evict_far_chunks(world: &mut World, pcx: i32, pcz: i32, commands: &mut Commands) {
    // unload far meshes (keep data)
    for c in world.chunks.values_mut() {
        if c.has_render_mesh() && World::cheb(c.cx, c.cz, pcx, pcz) > world.view_dist + 3 {
            if let Some(e) = c.mesh.take() {
                commands.entity(e).despawn();
            }
            if let Some(e) = c.cutout_mesh.take() {
                commands.entity(e).despawn();
            }
            if let Some(e) = c.transparent_mesh.take() {
                commands.entity(e).despawn();
            }
            if let Some(e) = c.emissive_mesh.take() {
                commands.entity(e).despawn();
            }
            if let Some(e) = c.special_mesh.take() {
                commands.entity(e).despawn();
            }
            if let Some(e) = c.water_mesh.take() {
                commands.entity(e).despawn();
            }
            c.dirty = true;
            c.mesh_revision = c.mesh_revision.wrapping_add(1);
        }
    }
    // Persist edits before dropping the expanded vertical columns. A
    // long trip should only retain compressed deltas outside the ring.
    evict_data(world, pcx, pcz);
}

fn evict_data(world: &mut World, pcx: i32, pcz: i32) {
    world.chunks.retain(|_, c| {
        if c.has_render_mesh() || World::cheb(c.cx, c.cz, pcx, pcz) <= world.view_dist + 9 {
            return true;
        }
        if c.modified {
            world.saved_mods.insert(strkey(c.cx, c.cz), c.encoded());
        }
        false
    });
    world.border_views.retain(|_, views| {
        views.retain(|&(cx, cz, _)| world.chunks.contains_key(&ckey(cx, cz)));
        !views.is_empty()
    });
}

/// Local indices are independent of where Bevy places the mesh in a slab.
pub(crate) fn terrain_indices(vertices: usize, indices: Vec<u32>) -> Indices {
    if vertices <= u16::MAX as usize + 1 {
        debug_assert!(indices.iter().all(|&i| (i as usize) < vertices));
        Indices::U16(indices.into_iter().map(|i| i as u16).collect())
    } else {
        Indices::U32(indices)
    }
}

fn prepare_chunk_mesh(mut vm: VoxelMesh, order_independent: bool) -> (Mesh, Aabb) {
    // Chunk vertices are in absolute, uncurved world space. Capture each
    // bucket separately, including high builds and foliage outside the cell.
    let aabb = Aabb::enclosing(vm.positions.iter().copied().map(Vec3::from_array))
        .expect("nonempty chunk mesh bucket");
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        // Immutable: edits replace the handle. Only the voxel grid and the
        // explicit AABB need to remain on the CPU after render extraction.
        bevy::asset::RenderAssetUsages::RENDER_WORLD,
    );
    mesh.insert_indices(terrain_indices(vm.positions.len(), vm.indices));
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, vm.positions);
    mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, vm.normals);
    mesh.insert_attribute(Mesh::ATTRIBUTE_TANGENT, vm.tangents);
    mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, vm.uvs);
    // AO is baked into vertex colors and the diagonal. UVs select the
    // material. Keep the source data for CPU audits only.
    // Alpha above one is a terrain-only signal. Preserve alpha for glass,
    // foliage and liquids. The fragment shader restores opacity before PBR.
    if !vm.sky.is_empty() {
        debug_assert_eq!(vm.sky.len() * 4, vm.colors.len());
        for (color, light) in vm.colors.iter_mut().zip(vm.sky.into_iter().flatten()) {
            color[3] = 1.0 + f32::from(light) / 255.0;
        }
    }
    mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, vm.colors);
    crate::mesh_shader::meshlet::prepare(&mut mesh, order_independent);
    (mesh, aabb)
}

// Hash the final GPU input, including AO, tangents, meshlet data and
// triangulation, on the worker. Never retain a CPU copy of a resident mesh.
struct PreparedBucket {
    mesh: Mesh,
    aabb: Aabb,
    key: u128,
}
impl PreparedBucket {
    fn new(vm: VoxelMesh, order_independent: bool) -> Self {
        let (mesh, aabb) = prepare_chunk_mesh(vm, order_independent);
        let mut hash = xxhash_rust::xxh3::Xxh3::new();
        for (_, attribute) in mesh.attributes() {
            let bytes = attribute.get_bytes();
            hash.update(&bytes.len().to_le_bytes());
            hash.update(bytes);
        }
        hash.update(mesh.get_index_buffer_bytes().unwrap());
        Self {
            mesh,
            aabb,
            key: hash.digest128(),
        }
    }
}

/// Replace a chunk's mesh handle in place when possible. Keeping the entity
/// alive avoids an extraction frame in which the old entity has been removed
/// but the replacement has not reached the renderer yet.
fn upsert_chunk_mesh<M: Material>(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    existing: Option<Entity>,
    cx: i32,
    cz: i32,
    world_seed: u32,
    previous_key: &mut u128,
    prepared: Option<PreparedBucket>,
    mat: Handle<M>,
) -> Option<Entity> {
    let Some(PreparedBucket { mesh, aabb, key }) = prepared else {
        if let Some(entity) = existing {
            commands.entity(entity).despawn();
        }
        return None;
    };
    if existing.is_some() && *previous_key == key {
        return existing;
    }
    *previous_key = key;
    let handle = meshes.add(mesh);
    if let Some(entity) = existing {
        commands.entity(entity).insert((
            Mesh3d(handle),
            crate::mesh_shader::QUAD_TAG,
            MeshMaterial3d(mat),
            aabb,
            NoAutoAabb,
            ChunkMesh { cx, cz, world_seed },
        ));
        Some(entity)
    } else {
        Some(
            commands
                .spawn((
                    Mesh3d(handle),
                    crate::mesh_shader::QUAD_TAG,
                    MeshMaterial3d(mat),
                    // 顶点已是绝对世界坐标（build_chunk_meshes 以 x0+lx / z0+lz 生成），
                    // 不能再叠加区块原点平移，否则每块地形被双倍偏移、块间出现大空洞。
                    Transform::default(),
                    aabb,
                    NoAutoAabb,
                    Visibility::default(),
                    ChunkMesh { cx, cz, world_seed },
                    crate::InGame,
                ))
                .id(),
        )
    }
}

// Pure per-chunk work. Only the commit touches ECS resources or neighbours.
struct PreparedChunk {
    data: Vec<u8>,
    machine_cells: Vec<u32>,
    light_cells: Vec<u32>,
    pyramid: Arc<lod_cache::Pyramid>,
}
impl PreparedChunk {
    fn build(data: Vec<u8>) -> Self {
        let area = (CHUNK * CHUNK) as usize;
        let layers = data
            .rchunks_exact(area)
            .take_while(|row| row.iter().all(|&id| id == ids::AIR))
            .count();
        let data = data[..data.len() - layers * area].to_vec();
        let (mut machine_cells, mut light_cells) = (Vec::new(), Vec::new());
        for (i, &id) in data.iter().enumerate() {
            if id == ids::AIR {
                continue;
            }
            if data::block_by_id(id).machine.is_some() {
                machine_cells.push(i as u32);
            }
            if Chunk::lamp(id) {
                light_cells.push(i as u32);
            }
        }
        let pyramid = lod_cache::SurfaceCache::build(&data);
        Self {
            data,
            machine_cells,
            light_cells,
            pyramid,
        }
    }
}

struct GenChunkResult {
    cx: i32,
    cz: i32,
    world_seed: u32,
    world_epoch: u64,
    prepared: PreparedChunk,
}

struct MeshChunkResult {
    cx: i32,
    cz: i32,
    world_seed: u32,
    world_epoch: u64,
    mesh_revision: u64,
    buckets: ChunkMeshBuckets<PreparedBucket>,
}

/// Async background chunk generation & neighborhood meshing queue powered by
/// `bevy::tasks::AsyncComputeTaskPool` and sized by `horizon_threads::sizing::for_pool(Pool::Jobs)`.
#[derive(Resource, Default)]
pub struct ChunkTaskQueue {
    in_flight_gen: HashMap<i64, Task<GenChunkResult>>,
    in_flight_mesh: HashMap<i64, Task<MeshChunkResult>>,
    shared_atlas: Option<Arc<crate::textures::Atlas>>,
    last_epoch: u64,
    last_view_dist: i32,
    pub completed_async_gen: u64,
    pub completed_async_mesh: u64,
}

impl ChunkTaskQueue {
    pub fn in_flight_total(&self) -> usize {
        self.in_flight_gen.len() + self.in_flight_mesh.len()
    }

    pub fn clear_in_flight(&mut self) {
        self.in_flight_gen.clear();
        self.in_flight_mesh.clear();
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_chunk_buckets(
    world: &mut World,
    key: i64,
    cx: i32,
    cz: i32,
    expected_revision: u64,
    buckets: ChunkMeshBuckets<PreparedBucket>,
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    mats: &crate::materials::TerrainMaterials,
) {
    let Some(c) = world.chunks.get(&key) else {
        return;
    };
    // A delayed result must never overwrite a newer voxel edit, even for
    // one extraction frame. The edit has already set dirty for a retry.
    if c.mesh_revision != expected_revision || !c.dirty {
        return;
    }
    let mut keys = c.mesh_keys;
    let old_solid = c.mesh;
    let old_cutout = c.cutout_mesh;
    let old_transparent = c.transparent_mesh;
    let old_emissive = c.emissive_mesh;
    let old_special = c.special_mesh;
    let old_water = c.water_mesh;
    let solid_entity = upsert_chunk_mesh(
        commands,
        meshes,
        old_solid,
        cx,
        cz,
        world.seed,
        &mut keys[0],
        buckets.opaque,
        mats.solid.clone(),
    );
    let cutout_entity = upsert_chunk_mesh(
        commands,
        meshes,
        old_cutout,
        cx,
        cz,
        world.seed,
        &mut keys[1],
        buckets.cutout,
        mats.cutout.clone(),
    );
    let transparent_entity = upsert_chunk_mesh(
        commands,
        meshes,
        old_transparent,
        cx,
        cz,
        world.seed,
        &mut keys[2],
        buckets.transparent,
        mats.transparent.clone(),
    );
    let emissive_entity = upsert_chunk_mesh(
        commands,
        meshes,
        old_emissive,
        cx,
        cz,
        world.seed,
        &mut keys[3],
        buckets.emissive,
        mats.emissive.clone(),
    );
    let special_entity = upsert_chunk_mesh(
        commands,
        meshes,
        old_special,
        cx,
        cz,
        world.seed,
        &mut keys[4],
        buckets.special,
        mats.special.clone(),
    );
    let water_entity = upsert_chunk_mesh(
        commands,
        meshes,
        old_water,
        cx,
        cz,
        world.seed,
        &mut keys[5],
        buckets.liquid,
        mats.water.clone(),
    );
    if let Some(c) = world.chunks.get_mut(&key) {
        c.mesh_keys = keys;
        c.mesh = solid_entity;
        c.cutout_mesh = cutout_entity;
        c.transparent_mesh = transparent_entity;
        c.emissive_mesh = emissive_entity;
        c.special_mesh = special_entity;
        c.water_mesh = water_entity;
        c.dirty = false;
    }
}

#[allow(clippy::too_many_arguments)]
fn stream_system(
    mut world: ResMut<World>,
    epoch: Res<crate::visual::WorldEpoch>,
    mut tasks: ResMut<ChunkTaskQueue>,
    player: Query<&crate::player::Player>,
    ship: Res<crate::space::ShipState>,
    mode: Res<crate::space::FlightMode>,
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    atlas: Res<crate::textures::AtlasRes>,
    mats: Res<crate::materials::TerrainMaterials>,
    mut finished_gen: Local<Vec<(i64, GenChunkResult)>>,
    mut finished_mesh: Local<Vec<(i64, MeshChunkResult)>>,
) {
    if tasks.last_epoch != epoch.0 {
        tasks.clear_in_flight();
        tasks.last_epoch = epoch.0;
    }
    if crate::space::suspend_ground(*mode, ship.pos.y) {
        return;
    }
    let (px, pz) = if *mode == FlightMode::Atmo {
        (ship.pos.x, ship.pos.z)
    } else {
        match player.single() {
            Ok(p) => (p.pos.x, p.pos.z),
            Err(_) => return,
        }
    };
    let pcx = cf(px);
    let pcz = cf(pz);

    let recentered =
        pcx != world.last_pcx || pcz != world.last_pcz || tasks.last_view_dist != world.view_dist;
    if recentered {
        tasks.last_view_dist = world.view_dist;
        // Discard jobs outside the new footprint before dereferencing any
        // results, so a rapid jump cannot upload terrain from the old valley.
        let distance = |key: i64| World::cheb((key >> 32) as i32, key as i32, pcx, pcz);
        // If a queued job has reached the immediate collision ring, consume
        // any completed result below and cancel only genuinely pending work.
        tasks
            .in_flight_gen
            .retain(|&key, _| distance(key) <= world.view_dist + 2);
        tasks
            .in_flight_mesh
            .retain(|&key, _| distance(key) <= world.view_dist + 1);
    } else if !world.stream_dirty && tasks.in_flight_total() == 0 {
        return;
    }

    let (gen_budget, upload_budget) = if matches!(*mode, FlightMode::Atmo) {
        (8, 3)
    } else {
        (8, 4)
    };
    let stream_start = std::time::Instant::now();
    tasks.collect(
        &mut world,
        epoch.0,
        recentered.then_some((pcx, pcz)),
        &mut commands,
        &mut meshes,
        &mats,
        gen_budget,
        upload_budget,
        &mut finished_gen,
        &mut finished_mesh,
    );
    tasks.enqueue(
        &world,
        epoch.0,
        pcx,
        pcz,
        2,
        world.view_dist + 1,
        Some(stream_start),
        &atlas.atlas,
    );
    // During a teleport or planetary transition always cover the immediate
    // collision neighbourhood before the next player tick. Mesh uploads stay
    // bounded even if the whole worker pool finishes in a single frame.
    let atmo = matches!(*mode, FlightMode::Atmo);
    prime_rings(
        &mut world,
        pcx,
        pcz,
        &mut commands,
        &mut meshes,
        &atlas.atlas,
        &mats,
        1,
        1,
        9,
        if atmo { 1 } else { 2 },
        Some(&tasks),
    );
    if recentered {
        evict_far_chunks(&mut world, pcx, pcz, &mut commands);
    }
    if recentered || world.covered_radius < world.view_dist {
        world.covered_radius = covered_radius(&world, pcx, pcz);
    }
    world.last_pcx = pcx;
    world.last_pcz = pcz;
    // 空闲门控：只统计网格化范围内（≤ view+1）的脏块——view+2 纯数据预载环保持脏状态
    // 但不唤醒扫描（旧实现统计到 view+3，预载环永远脏 → 每帧全环扫描永不空闲）
    world.stream_dirty = world
        .chunks
        .values()
        .any(|c| c.dirty && World::cheb(c.cx, c.cz, pcx, pcz) <= world.view_dist + 1);
}

// ---------- 远景模拟地形（JS farMesh 移植） ----------

/// 远景地形状态：±1536 格低细节高度场，跟随玩家分帧重建；
/// 缺失时高空/远望的地表在视距边缘戛然而止，流式区块边缘完全暴露（巨大闪动/残影）。
#[derive(Clone, Copy, PartialEq, Debug)]
struct FarKey {
    epoch: u64,
    seed: u32,
    center: Vec2,
}
impl FarKey {
    fn new(epoch: u64, seed: u32, eye: Vec2) -> Self {
        Self {
            epoch,
            seed,
            center: (eye / FAR_SNAP).round() * FAR_SNAP,
        }
    }
    fn same_world(self, other: Self) -> bool {
        self.epoch == other.epoch && self.seed == other.seed
    }
}

#[derive(Component)]
pub struct FarMesh {
    key: FarKey,
    staging: bool,
    hole: Vec2,
    radius: i32,
}

#[derive(Resource, Default)]
pub(crate) struct FarJobs {
    pending: Option<(FarKey, Task<Mesh>)>,
    atlas: Option<Arc<crate::textures::Atlas>>,
}
impl FarJobs {
    pub(crate) fn waiting(&self) -> bool {
        self.pending.is_some()
    }

    fn poll(
        &mut self,
        key: FarKey,
        generator: &Arc<WorldGen>,
        atlas: &crate::textures::Atlas,
    ) -> Option<Mesh> {
        if self.pending.as_ref().is_none_or(|(old, _)| *old != key) {
            let generator = generator.clone();
            let atlas = self
                .atlas
                .get_or_insert_with(|| Arc::new(atlas.clone()))
                .clone();
            let task = AsyncComputeTaskPool::get().spawn(async move {
                build_far_mesh(&generator, &atlas, key.center.x, key.center.y)
            });
            self.pending = Some((key, task));
        }
        let mesh = check_ready(&mut self.pending.as_mut()?.1)?;
        self.pending = None;
        Some(mesh)
    }
}

/// C01 diagnostics view of the legacy far mesh (read-only).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FarMeshInfo {
    pub cx: f32,
    pub cz: f32,
    pub seed: u32,
    pub epoch: u64,
    /// Whole-mesh jobs report 0 while pending and FAR_N once complete.
    pub row: usize,
    pub staging: bool,
    pub half_extent_meters: f32,
    pub sink: f32,
}

impl FarMesh {
    pub fn info(&self) -> FarMeshInfo {
        FarMeshInfo {
            cx: self.key.center.x,
            cz: self.key.center.y,
            seed: self.key.seed,
            epoch: self.key.epoch,
            row: if self.staging { 0 } else { FAR_N },
            staging: self.staging,
            half_extent_meters: (FAR_N as f32 - 1.0) * 0.5 * FAR_STEP,
            sink: FAR_SINK,
        }
    }
}

/// 远景挖空环（JS farHoleU 同口径）：玩家周围由真实区块覆盖，远景在 r0..r1 间淡出。
/// 过渡带从 JS 的 90 格加宽到 ~120 格（r0 下限也从 56 降到 30），
/// 让远景淡入更平缓、更不易察觉。
fn far_hole_radii(view_dist: i32) -> (f32, f32) {
    let r1 = (view_dist as f32 * CHUNK as f32 - 8.0).max(8.0);
    let r0 = (r1 - 120.0).max(30.0).min(r1 - 20.0).max(0.0);
    (r0, r1)
}

fn far_mesh_system(
    mut commands: Commands,
    frame: Res<crate::lod::TerrainFrame>,
    epoch: Res<crate::visual::WorldEpoch>,
    player: Query<&crate::player::PlayerView>,
    ship: Res<crate::space::ShipState>,
    mode: Res<FlightMode>,
    settings: Res<crate::save::Settings>,
    lod_runtime: Res<crate::lod::LodRuntime>,
    clear: Res<ClearColor>,
    mut meshes: ResMut<Assets<Mesh>>,
    mats: Res<crate::materials::TerrainMaterials>,
    atlas: Res<crate::textures::AtlasRes>,
    mut jobs: ResMut<FarJobs>,
    mut far_q: Query<(
        &mut FarMesh,
        &mut Mesh3d,
        &mut Visibility,
        &mut MeshMaterial3d<crate::materials::CurvedTerrainMaterial>,
    )>,
) {
    let Some(generator) = frame.generator.as_ref() else {
        return;
    };
    let eye = if matches!(*mode, FlightMode::Atmo) {
        ship.pos
    } else {
        let Ok(player) = player.single() else { return };
        player.pos
    }
    .as_vec3()
    .xz();
    let show = mode.ground_scene()
        && !crate::space::globe_only(*mode, ship.pos.y)
        && (settings.lod_mode == crate::save::LodMode::Legacy || !lod_runtime.coverage_ready);
    let radius = frame.radius.max(1);
    let key = FarKey::new(epoch.0, generator.seed, eye);
    let blend = |mesh: &mut Mesh| {
        let (r0, r1) = far_hole_radii(radius);
        let [r, g, b, _] = clear.0.to_linear().to_f32_array();
        update_far_hole_alpha(mesh, eye.x, eye.y, r0, r1, [r, g, b]);
    };
    let mut current = far_q.single_mut().ok();
    if !show {
        jobs.pending = None;
        if let Some((mut fm, _, mut vis, _)) = current {
            vis.set_if_neq(Visibility::Hidden);
            if fm.staging {
                fm.staging = false;
            }
        }
        return;
    }
    if let Some((fm, mesh, vis, material)) = current.as_mut() {
        // Keep a complete surface visible during recentering, but never show
        // a previous planet, including a planet with an identical seed.
        let valid = fm.key.same_world(key);
        vis.set_if_neq(if valid {
            Visibility::Visible
        } else {
            Visibility::Hidden
        });
        if material.0 != mats.far {
            material.0 = mats.far.clone();
        }
        if valid
            && ((eye - fm.hole).abs().max_element() > 2. || fm.radius != radius)
            && let Some(mut active) = meshes.get_mut(&mesh.0)
        {
            blend(&mut active);
            fm.hole = eye;
            fm.radius = radius;
        }
        if fm.key == key {
            jobs.pending = None;
            if fm.staging {
                fm.staging = false;
            }
            return;
        }
        if !fm.staging {
            fm.staging = true;
        }
    }
    let Some(mut mesh) = jobs.poll(key, generator, &atlas.atlas) else {
        return;
    };
    // Blend with the current camera, weather and exact coverage, not stale
    // values from the frame that dispatched the job.
    blend(&mut mesh);
    let next = FarMesh {
        key,
        staging: false,
        hole: eye,
        radius,
    };
    let handle = meshes.add(mesh);
    if let Some((mut fm, mut mesh, mut vis, _)) = current {
        *fm = next;
        mesh.0 = handle;
        *vis = Visibility::Visible;
    } else {
        commands.spawn((
            Mesh3d(handle),
            MeshMaterial3d(mats.far.clone()),
            Transform::default(),
            Visibility::Visible,
            next,
            bevy::light::NotShadowCaster,
            NoFrustumCulling,
            crate::InGame,
        ));
    }
}

struct FarTerrainPlugin;
impl Plugin for FarTerrainPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<FarJobs>()
            .add_systems(OnExit(GameState::Playing), |mut jobs: ResMut<FarJobs>| {
                *jobs = default()
            })
            .add_systems(
                Update,
                far_mesh_system
                    .in_set(GameSet::FarMesh)
                    .run_if(crate::app::scene_active),
            );
    }
}

// ---------- Plugin ----------

/// World rendering plugin: terrain streaming and the distant-landscape fallback mesh.
pub struct WorldPlugin;

fn clear_chunk_tasks_on_exit(mut tasks: ResMut<ChunkTaskQueue>) {
    tasks.clear_in_flight();
}

impl Plugin for WorldPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(FarTerrainPlugin)
            .init_resource::<ChunkTaskQueue>()
            .add_systems(OnExit(GameState::Playing), clear_chunk_tasks_on_exit)
            .add_systems(
                Update,
                stream_system
                    .in_set(GameSet::GroundStream)
                    .run_if(ground_scene_mode)
                    .run_if(in_state(GameState::Playing)),
            );
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn far_worker_discards_stale_centers_and_equal_seed_planets() {
        AsyncComputeTaskPool::get_or_init(|| {
            bevy::tasks::TaskPoolBuilder::new().num_threads(2).build()
        });
        let mut jobs = FarJobs::default();
        let atlas = crate::textures::Atlas::build();
        let first = World::new(11, "lush", 3);
        let next = World::new(11, "alien", 3);
        let a = FarKey::new(42, 11, Vec2::ZERO);
        let b = FarKey::new(43, 11, Vec2::ZERO);
        let c = FarKey::new(43, 11, Vec2::new(-68., 135.));
        assert!(!a.same_world(b));
        assert!(b.same_world(c));
        assert_eq!(c.center, Vec2::new(-64., 128.));
        let _ = jobs.poll(a, &first.g, &atlas);
        let _ = jobs.poll(b, &next.g, &atlas);
        let start = std::time::Instant::now();
        let mut mesh = loop {
            if let Some(mesh) = jobs.poll(c, &next.g, &atlas) {
                break mesh;
            }
            assert!(start.elapsed().as_secs() < 30);
            std::thread::sleep(std::time::Duration::from_millis(1));
        };
        assert!(!jobs.waiting());
        let mut reference = Mesh::new(PrimitiveTopology::TriangleList, default());
        for row in (0..FAR_N).step_by(32) {
            fill_far_rows(&next.g, &atlas, -64., 128., row, row + 32, &mut reference);
        }
        for target in [&mut reference, &mut mesh] {
            update_far_hole_alpha(target, -68., 135., 30., 120., [0.2, 0.3, 0.4]);
        }
        for attr in [
            Mesh::ATTRIBUTE_POSITION,
            Mesh::ATTRIBUTE_NORMAL,
            Mesh::ATTRIBUTE_COLOR,
            FAR_BASE_COLOR,
            FAR_BASE_HEIGHT,
        ] {
            assert_eq!(
                mesh.attribute(attr.id).unwrap().get_bytes(),
                reference.attribute(attr.id).unwrap().get_bytes()
            );
        }
        assert_eq!(mesh.indices().unwrap().len(), (FAR_N - 1) * (FAR_N - 1) * 6);
    }

    #[test]
    fn worker_chunk_matches_synchronous_commit_and_latest_save() {
        let mut direct = World::new(11, "lush", 5);
        let mut streamed = World::new(11, "lush", 5);
        let mut source = vec![ids::AIR; TERRAIN_CELLS];
        source[0] = ids::STONE;
        source[lidx(7, 11, 8)] = ids::LAMP;
        source[lidx(4, 2, 5)] = data::BLOCKS
            .iter()
            .find(|b| b.machine.is_some())
            .unwrap()
            .id;
        for x in [-2, -1, 0] {
            let prepared = PreparedChunk::build(source.clone());
            if x == 0 {
                let mut saved = vec![ids::AIR; CHUNK_CELLS];
                saved[lidx(3, WORLD_H - 1, 1)] = ids::LAMP;
                for w in [&mut direct, &mut streamed] {
                    w.saved_mods
                        .insert(strkey(x, 0), WorldGen::rle_encode(&saved));
                }
            }
            direct.install_chunk(x, 0, source.clone().into_boxed_slice());
            streamed.accept_generated(x, 0, prepared);
            let a = direct.get_chunk(x, 0).unwrap();
            let b = streamed.get_chunk(x, 0).unwrap();
            assert_eq!(a.data, b.data);
            assert_eq!(a.machine_cells, b.machine_cells);
            assert_eq!(a.light_cells, b.light_cells);
            assert_eq!(a.machine_scan, b.machine_scan);
            assert_eq!(b.from_save, x == 0);
            for level in 0..=4 {
                for column in 0..256 {
                    let wx = x * 16 + column % 16;
                    let z = column / 16;
                    assert_eq!(
                        direct.surfaces.snapshot().get(wx, z, level),
                        streamed.surfaces.snapshot().get(wx, z, level)
                    );
                }
            }
        }
        assert_eq!(streamed.get(3, WORLD_H - 1, 1), ids::LAMP);
    }

    #[test]
    fn lamp_faces_are_recessed_and_wound_outwards() {
        let atlas = crate::textures::Atlas::build();
        for (face, dir) in FACE_DIRS.iter().enumerate() {
            let mut mesh = VoxelMesh::new();
            let normal = dir.map(|c| c as f32);
            let panel = catalog::face_material(ids::LAMP, face);
            emit_lamp_face(
                &mut mesh,
                face_corners(0., 0., 0., 1., face),
                normal,
                panel,
                &atlas,
                1.,
            );
            assert_eq!(mesh.indices.len(), 54);
            assert_eq!(
                mesh.material_ids
                    .iter()
                    .filter(|&&id| id == u32::from(panel.raw()))
                    .count(),
                4
            );
            assert!(
                mesh.positions
                    .iter()
                    .flatten()
                    .all(|v| (0.0..=1.0).contains(v))
            );
            for triangle in mesh.indices.as_chunks::<3>().0 {
                let [a, b, c] = triangle.map(|i| Vec3::from(mesh.positions[i as usize]));
                let n = Vec3::from(mesh.normals[triangle[0] as usize]);
                assert!((b - a).cross(c - a).dot(n) > 0.);
            }
            let depth = (Vec3::from(mesh.positions[0]) - Vec3::from(mesh.positions[32]))
                .dot(Vec3::from(normal));
            assert!((depth - 0.075).abs() < 1e-5);
        }
    }

    #[test]
    #[ignore = "timing only, run alone"]
    fn benchmark_alpine() {
        let atlas = crate::textures::Atlas::build();
        for (cx, cz) in [(-55, 23), (0, 0), (30, 7)] {
            let mut world = World::new(11, "lush", 3);
            let mut times = [(0, 0); 9];
            for z in cz - 2..=cz + 2 {
                for x in cx - 2..=cx + 2 {
                    world.ensure_chunk(x, z);
                }
            }
            for time in &mut times {
                let start = std::time::Instant::now();
                for z in cz - 1..=cz + 1 {
                    for x in cx - 1..=cx + 1 {
                        std::hint::black_box(world.g.gen_chunk_data(x, z));
                    }
                }
                time.0 = start.elapsed().as_micros() / 9;
                let start = std::time::Instant::now();
                for z in cz - 1..=cz + 1 {
                    for x in cx - 1..=cx + 1 {
                        std::hint::black_box(build_chunk_meshes(
                            &world,
                            world.get_chunk(x, z).unwrap(),
                            &atlas,
                        ));
                    }
                }
                time.1 = start.elapsed().as_micros() / 9;
            }
            times.sort_unstable();
            let gen_us = times[4].0;
            times.sort_unstable_by_key(|t| t.1);
            println!(
                "ALPINE ({cx},{cz}) generation {gen_us} mesh {} us/chunk",
                times[4].1
            );
        }
    }
    use super::*;

    #[test]
    fn sparse_sky_roundtrips_at_the_u16_boundary() {
        let mut world = World::new(11, "lush", 3);
        world.install_chunk(0, 0, vec![0; CHUNK_CELLS].into_boxed_slice());
        assert_eq!(world.get_chunk(0, 0).unwrap().layers(), 0);
        let mut buf = vec![1; CHUNK_CELLS];
        assert!(WorldGen::rle_decode(
            &mut buf,
            &world.get_chunk(0, 0).unwrap().encoded()
        ));
        assert!(buf.iter().all(|&v| v == 0));
        world.set(15, 255, 15, ids::LAMP);
        assert_eq!(world.top_at(15, 15), 255);
        assert!(WorldGen::rle_decode(
            &mut buf,
            &world.get_chunk(0, 0).unwrap().encoded()
        ));
        assert_eq!(buf[65535], ids::LAMP);
        world.install_chunk(1, 0, vec![0; CHUNK_CELLS].into_boxed_slice());
        let halo = ChunkNeighborhood::capture(&world, world.get_chunk(1, 0).unwrap());
        assert_eq!(halo.get_world(15, 255, 15), ids::LAMP);
        world.set(15, 255, 15, ids::AIR);
        assert_eq!(world.get_chunk(0, 0).unwrap().layers(), 0);
        assert_eq!(simd_clamp_height_row([218.; 16]), [218; 16]);
    }

    #[test]
    fn border_edits_survive_rotation_and_eviction() {
        let mut w = World::new(11, "lush", 4);
        // Cross from +Z onto the polar face, where chunk rows change axes.
        let p = crate::cube::coordinates(bevy::math::DVec3::Z);
        let x = p.x as i32 + 3;
        let z = crate::cube::coordinates(bevy::math::DVec3::X + bevy::math::DVec3::Y)
            .y
            .round() as i32
            + 6;
        let (a, b, t) = crate::cube::cell(x, z);
        assert!(t == 1 || t == 3);
        let load = |w: &mut World, x: i32, z: i32| {
            w.ensure_chunk(cf(x as f64), cf(z as f64));
        };
        load(&mut w, x, z);
        load(&mut w, a, b);
        for y in 0..WORLD_H {
            assert_eq!(w.get(x, y, z), w.get(a, y, b));
        }
        w.set(x, 511, z, ids::STONE);
        assert_eq!(w.get(a, 511, b), ids::STONE);
        w.set(a, 510, b, ids::STONE);
        assert_eq!(w.get(x, 510, z), ids::STONE);
        assert_eq!(w.serialize_mods().len(), 1);
        evict_data(&mut w, 0, 0);
        assert!(w.chunks.is_empty() && w.border_views.is_empty());
        assert_eq!(w.saved_mods.len(), 1);
        load(&mut w, x, z);
        assert_eq!(w.get(x, 511, z), ids::STONE);
        load(&mut w, a, b);
        assert_eq!(w.get(a, 510, b), ids::STONE);
    }

    #[test]
    fn malformed_chunk_cannot_be_replaced_by_new_terrain() {
        let mut world = World::new(11, "lush", 3);
        world.saved_mods.insert(strkey(0, 0), vec![1, 0]);
        world.set(0, 511, 0, ids::STONE);
        assert_eq!(world.get(0, 511, 0), ids::AIR);
        assert_eq!(world.serialize_mods()[&strkey(0, 0)], vec![1, 0]);
    }

    #[test]
    fn high_builds_survive_streaming_and_raycast() {
        let mut world = World::new(11, "lush", 3);
        for y in [255, 256, 510, 511, 512] {
            world.set(-1, y, 0, ids::LAMP);
        }
        let mut restored = World::new(11, "lush", 3);
        restored.saved_mods = world.serialize_mods();
        restored.ensure_chunk(-1, 0);
        for y in [255, 256, 510, 511] {
            assert_eq!(restored.get(-1, y, 0), ids::LAMP);
        }
        assert_eq!(restored.get(-1, 512, 0), ids::AIR);
        assert_eq!(restored.top_at(-1, 0), 511);
        let eye = bevy::math::DVec3::new(-0.5, 513., 0.5);
        assert_eq!(
            restored.raycast(eye, Vec3::NEG_Y, 4.).unwrap().0,
            [-1, 511, 0]
        );
    }

    #[test]
    fn alpine_chunk_contains_the_high_surface() {
        let g = WorldGen::new(11, data::biome_by_key("lush"));
        let (x, z) = (-873_i32, 386_i32);
        let h = g.height_at(x as f32, z as f32);
        assert!((170..248).contains(&h), "peak {h}");
        let chunk = g.gen_chunk_data(x.div_euclid(CHUNK), z.div_euclid(CHUNK));
        assert_ne!(
            chunk[lidx(x.rem_euclid(CHUNK), h, z.rem_euclid(CHUNK))],
            ids::AIR
        );
    }

    #[test]
    fn rle_roundtrip() {
        let mut data = vec![0u8; CHUNK_CELLS];
        data[0] = 7;
        data[1] = 7;
        data[2] = 3;
        data[CHUNK_CELLS - 1] = 16;
        let enc = WorldGen::rle_encode(&data);
        let mut dec = vec![0u8; CHUNK_CELLS];
        assert!(WorldGen::rle_decode(&mut dec, &enc));
        assert_eq!(data, dec);
    }

    #[test]
    fn rle_rejects_unknown_block_ids() {
        let mut data = vec![0u8; CHUNK_CELLS];
        assert!(!WorldGen::rle_decode(&mut data, &[65535, 255, 1, 255]));
    }

    #[test]
    fn raycast_rejects_invalid_input() {
        let world = World::new(1, "lush", 3);
        assert!(world.raycast(Vec3::ZERO, Vec3::ZERO, 10.0).is_none());
        assert!(world.raycast(Vec3::NAN, Vec3::Z, 10.0).is_none());
        assert!(world.raycast(Vec3::ZERO, Vec3::Z, f32::NAN).is_none());
    }

    #[test]
    fn chunk_gen_deterministic() {
        let biome = data::biome_by_key("lush");
        let g1 = WorldGen::new(12345, biome);
        let g2 = WorldGen::new(12345, biome);
        let a = g1.gen_chunk_data(0, 0);
        let b = g2.gen_chunk_data(0, 0);
        assert_eq!(&*a, &*b);
        // chunk 0,0 of a lush world must have terrain: stone and its climate-specific surface
        assert!(a.contains(&ids::STONE));
        let (h, sub) = g1.column(0., 0.);
        assert!(a.contains(&g1.surface_block(h, sub.map(|s| s.0))));
        // bedrock floor
        assert!(a[lidx(0, 0, 0)] == ids::BARRIER);
    }

    #[test]
    fn heights_in_range() {
        let biome = data::biome_by_key("volcanic");
        let g = WorldGen::new(7777, biome);
        for x in -300..300 {
            for z in -300..300 {
                let h = g.height_at(x as f32 * 1.7, z as f32 * 1.3);
                assert!(
                    (3..=TERRAIN_H - 9).contains(&h),
                    "height {h} out of range at {x},{z}"
                );
            }
        }
    }

    #[test]
    fn ocean_shelves_leave_open_water_and_dry_landing_sites() {
        for seed in [11, 4242, 7777, 12345] {
            let g = WorldGen::new(seed, data::biome_by_key("ocean"));
            let mut submerged = 0;
            let mut highest = 0;
            let mut steepest = 0;
            for x in -64..64 {
                for z in -64..64 {
                    let (x, z) = ((x * 17) as f32, (z * 17) as f32);
                    let h = g.height_at(x, z);
                    submerged += usize::from(h < g.sea());
                    highest = highest.max(h);
                    steepest = steepest.max((h - g.height_at(x + 1.0, z)).abs());
                }
            }
            let water = submerged as f32 / 16384.0;
            assert!((0.65..0.96).contains(&water));
            assert!(highest < WORLD_H - 8);
            assert!(steepest <= 4);
            assert!(g.height_at(96.0, 96.0) > g.sea() + 1);
        }
    }

    #[test]
    fn ocean_world_has_water() {
        let biome = data::biome_by_key("ocean");
        let g = WorldGen::new(4242, biome);
        let d = g.gen_chunk_data(0, 0);
        assert!(d.contains(&ids::WATER));
    }

    #[test]
    fn creature_ground_rejects_water_and_tree_blocks() {
        let mut w = World::new(4242, "lush", 4);
        w.ensure_chunk(0, 0);
        let x = 4;
        let z = 4;
        let y = w.top_at(x, z);
        assert!(w.creature_ground_at(x, z).is_some());

        w.set(x, y + 1, z, ids::WATER);
        assert!(w.creature_ground_at(x, z).is_none());
        w.set(x, y + 1, z, ids::AIR);

        w.set(x, y + 1, z, ids::LOG);
        assert!(w.creature_ground_at(x, z).is_none());
        w.set(x, y + 1, z, ids::AIR);

        w.set(x, y + 1, z, ids::LEAVES);
        assert!(w.creature_ground_at(x, z).is_none());
    }

    #[test]
    fn volcanic_world_has_lava_water() {
        let biome = data::biome_by_key("volcanic");
        let g = WorldGen::new(99, biome);
        let d = g.gen_chunk_data(2, 2);
        // volcanic: dry+lava → water id present (as lava)
        assert!(d.contains(&ids::WATER));
    }

    #[test]
    fn terrain_generator_fingerprints() {
        fn fnv(bytes: &[u8]) -> u64 {
            let mut hash = 0xcbf2_9ce4_8422_2325u64;
            for &byte in bytes {
                hash ^= byte as u64;
                hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
            }
            hash
        }
        // Terrain fingerprints for the 512-layer terrain generator. These cover
        // the guaranteed origin village, negative coordinates, far cells and a
        // hazard biome; they must not change when plans/streams are introduced.
        let expected: [(u32, &str, i32, i32, u64); 20] = [
            (11, "lush", 0, 0, 0x00c8466afe7b71c9),
            (11, "lush", 1, -1, 0x46977bae07063f91),
            (11, "lush", -2, 3, 0x8a16e95a761936c6),
            (11, "lush", 100, 50, 0x03ac53868c17c56a),
            (11, "lush", 40, 20, 0xfd45e2ab380ceea4),
            (11, "lush", -55, 23, 0x2a91c98aab210a9c),
            (11, "lush", 30, 7, 0xa1185dbf73d8a778),
            (11, "lush", -1, -1, 0xe68f1743d6fedae3),
            (11, "ashen", 0, 0, 0x2502f82f5e390880),
            (11, "ashen", 1, -1, 0x5172fd207b88e1a7),
            (11, "ashen", -2, 3, 0x32d973d110acd871),
            (11, "ashen", 100, 50, 0x9ec9afb66af4f5fd),
            (11, "ashen", 40, 20, 0x878d2887597f6c28),
            (11, "ashen", -1, -1, 0x55b8dc80a71940a2),
            (7777, "volcanic", 0, 0, 0xd82c900da09596af),
            (7777, "volcanic", 1, -1, 0xd6f92b6f5939a170),
            (7777, "volcanic", -2, 3, 0x1081b4fc39278a21),
            (7777, "volcanic", 100, 50, 0x4f1e5b3aeb1fa018),
            (7777, "volcanic", 40, 20, 0x1d4d665c1b92de38),
            (7777, "volcanic", -1, -1, 0x3c68f44ef4261153),
        ];
        for (seed, biome, cx, cz, hash) in expected {
            let g = WorldGen::new(seed, data::biome_by_key(biome));
            let data = g.gen_chunk_data(cx, cz);
            assert_eq!(
                fnv(data.as_slice()),
                hash,
                "generator drift: seed={seed} biome={biome} chunk=({cx},{cz})"
            );
        }
    }

    #[test]
    fn structures_query_uses_real_aabb_without_cell_gaps() {
        let g = WorldGen::new(11, data::biome_by_key("lush"));
        let rects = [
            (0, 0, 64, 64),
            (-700, 300, -600, 380),
            (639, 319, 700, 400),
            (-1, -1, 16, 16),
            (10_000, -20_000, 10_100, -19_900),
        ];
        for (x0, z0, x1, z1) in rects {
            let query = PlanAabb::new(x0, z0, x1, z1);
            let mut actual: Vec<String> = g
                .structures_in_rect(x0, z0, x1, z1)
                .iter()
                .map(|layout| format!("{layout:?}"))
                .collect();
            actual.sort();

            // Independent wide scan: every plan whose real footprint touches
            // the rectangle must be in the result, whatever cell it lives in.
            let scan = cell_range_for_rect(
                x0 - 2048,
                z0 - 2048,
                x1 + 2048,
                z1 + 2048,
                0,
                STRUCT_CELL_X,
                STRUCT_CELL_Z,
            );
            let mut expected: Vec<String> = scan
                .cells()
                .filter_map(|(cx, cz)| g.plan_in_cell(cx, cz))
                .filter(|plan| plan.aabb.overlaps(query))
                .map(|plan| format!("{:?}", plan.layout))
                .collect();
            expected.sort();
            assert_eq!(actual, expected, "query gap at rect {query:?}");

            let mut reversed: Vec<String> = g
                .structures_in_rect(x1, z1, x0, z0)
                .iter()
                .map(|layout| format!("{layout:?}"))
                .collect();
            reversed.sort();
            assert_eq!(actual, reversed, "reversed rect must match");
        }
    }

    #[test]
    fn plan_generation_is_query_order_independent() {
        let biome = data::biome_by_key("lush");
        let a = WorldGen::new(12345, biome);
        // The origin cell is the guaranteed village for habitable biomes.
        let direct = a.plan_in_cell(0, 0).expect("plan").plan_fingerprint();
        let b = WorldGen::new(12345, biome);
        // Warm unrelated cells first; plans must not depend on query order.
        for (cx, cz) in [(-9, 9), (100, 100), (1, -1), (-3, 0)] {
            let _ = b.plan_in_cell(cx, cz);
        }
        let after = b.plan_in_cell(0, 0).expect("plan").plan_fingerprint();
        assert_eq!(direct, after);
        assert_eq!(
            a.plan_in_cell(0, 0).expect("cached").id.stable_hash(),
            b.plan_in_cell(0, 0).expect("cached").id.stable_hash()
        );
    }

    #[test]
    fn sampled_legacy_plans_pass_validation() {
        let mut found = 0;
        for (seed, biome) in [(11u32, "lush"), (7777, "volcanic")] {
            let g = WorldGen::new(seed, data::biome_by_key(biome));
            for cx in -4..=4 {
                for cz in -4..=4 {
                    if let Some(plan) = g.plan_in_cell(cx, cz) {
                        assert_eq!(
                            plan.validate(&crate::structures::LEGACY_LIMITS),
                            Ok(()),
                            "plan ({cx},{cz}) seed={seed} biome={biome} violates legacy limits"
                        );
                        found += 1;
                    }
                }
            }
        }
        assert!(found > 0, "sample must contain structures");
    }

    #[test]
    fn plan_cache_reports_hits_and_stays_bounded() {
        let g = WorldGen::new(11, data::biome_by_key("lush"));
        let _ = g.plan_in_cell(0, 0);
        let before = g.plan_cache_stats();
        let _ = g.plan_in_cell(0, 0);
        let after = g.plan_cache_stats();
        assert_eq!(after.hits, before.hits + 1);
        assert_eq!(after.misses, before.misses);
        assert!(after.len <= after.capacity);
        assert!(after.capacity > 0);
    }

    #[test]
    fn terrain_plan_fingerprints() {
        // Terrain affects hut elevations. Future decoration changes must not
        // shift the layout or loot streams.
        let lush = WorldGen::new(11, data::biome_by_key("lush"));
        let lush_expected: [(i32, i32, &str, u64, u64, u64); 2] = [
            (
                0,
                0,
                "village",
                0x28f0_c47a_d440_12e9,
                0xfd6c_41e7_b75c_fae6,
                0x6b98_8eec_b08e_71fb,
            ),
            (
                1,
                -1,
                "village",
                0xd809_74ba_2c6e_1638,
                0xde13_b36b_bf0a_d823,
                0xb9b4_6eaf_c899_eabe,
            ),
        ];
        for (cx, cz, kind, layout_hash, loot_hash, plan_hash) in lush_expected {
            let plan = lush.plan_in_cell(cx, cz).expect("golden plan exists");
            assert_eq!(plan.kind().key(), kind);
            assert_eq!(plan.layout_fingerprint(), layout_hash, "layout ({cx},{cz})");
            assert_eq!(plan.loot_fingerprint(), loot_hash, "loot ({cx},{cz})");
            assert_eq!(plan.plan_fingerprint(), plan_hash, "plan ({cx},{cz})");
        }
        assert!(lush.plan_in_cell(-2, 3).is_none());
        assert!(lush.plan_in_cell(40, 20).is_none());

        let volcanic = WorldGen::new(7777, data::biome_by_key("volcanic"));
        let volcanic_expected: [(i32, i32, &str, u64, u64, u64); 2] = [
            (
                0,
                0,
                "ruin",
                0x6652_1676_6eb5_4537,
                0xaa83_bcb4_bdf5_57da,
                0x0794_27b6_2e44_7ff1,
            ),
            (
                2,
                -3,
                "ruin",
                0x2c11_fb8e_3f06_af4f,
                0x284d_1bc7_9ae4_02ce,
                0x3a26_ee6f_7ef4_b53e,
            ),
        ];
        for (cx, cz, kind, layout_hash, loot_hash, plan_hash) in volcanic_expected {
            let plan = volcanic.plan_in_cell(cx, cz).expect("golden plan exists");
            assert_eq!(plan.kind().key(), kind);
            assert_eq!(plan.layout_fingerprint(), layout_hash, "layout ({cx},{cz})");
            assert_eq!(plan.loot_fingerprint(), loot_hash, "loot ({cx},{cz})");
            assert_eq!(plan.plan_fingerprint(), plan_hash, "plan ({cx},{cz})");
        }
    }

    #[test]
    fn structures_deterministic_and_infinite() {
        // 无限地表：结构按格哈希确定性生成，任意远处都有结构可查。
        let biome = data::biome_by_key("lush");
        let g1 = WorldGen::new(12345, biome);
        let g2 = WorldGen::new(12345, biome);
        // 同种子两次生成一致
        let a = g1.structure_in_cell(0, 0).map(|s| format!("{s:?}"));
        let b = g2.structure_in_cell(0, 0).map(|s| format!("{s:?}"));
        assert_eq!(a, b);
        // 原点格必出村庄（可居生态，出生区地标）
        assert!(matches!(
            g1.structure_in_cell(0, 0).as_deref(),
            Some(Structure::Village { .. })
        ));
        // 远离原点（格 (100, 50) 附近）也能确定性查询到结构
        let x0 = 100 * STRUCT_CELL_X;
        let z0 = 50 * STRUCT_CELL_Z;
        let far = g1.structures_in_rect(x0, z0, x0 + 320, z0 + 160);
        let far2 = g2.structures_in_rect(x0, z0, x0 + 320, z0 + 160);
        assert_eq!(format!("{far:?}"), format!("{far2:?}"));
    }

    #[test]
    fn hazard_biome_origin_cell_is_ruin_or_empty() {
        // 危险生态：原点格绝不出村庄（遗迹或无）
        let g = WorldGen::new(7777, data::biome_by_key("volcanic"));
        let s = g.structure_in_cell(0, 0);
        assert!(
            s.is_none() || matches!(s.as_deref(), Some(Structure::Ruin { .. })),
            "hazard origin cell must not contain a village"
        );
    }

    #[test]
    fn chunk_mesh_uses_absolute_world_coordinates() {
        // 回归：网格顶点必须是绝对世界坐标 —— spawn_chunk_mesh 以恒等变换渲染，
        // 若这里变成区块局部坐标，每块地形会被双倍偏移、块间出现大空洞。
        let atlas = crate::textures::Atlas::build();
        let mut w = World::new(4242, "lush", 8);
        for cz in 4..=6 {
            for cx in 2..=4 {
                w.ensure_chunk(cx, cz);
            }
        }
        let c = w.get_chunk(3, 5).expect("chunk 3,5 generated");
        let (solid, _water) = build_chunk_meshes(&w, c, &atlas);
        let m = solid.expect("chunk 3,5 must contain terrain");
        assert!(!m.positions.is_empty());
        for p in &m.positions {
            // 块面角点可恰好落在区块边界（lx=15 的 +X 面在 x0+16.0），故上界含等号
            assert!(
                (48.0..=64.0).contains(&p[0]),
                "x {:?} outside chunk 3 world footprint [48,64]",
                p
            );
            assert!(
                (80.0..=96.0).contains(&p[2]),
                "z {:?} outside chunk 5 world footprint [80,96]",
                p
            );
            assert!(
                (0.0..=WORLD_H as f32).contains(&p[1]),
                "y {:?} outside world height",
                p
            );
        }
    }

    #[test]
    fn ambient_occlusion_darkens_enclosed_corners() {
        use data::ids;
        let mut w = World::new(7, "lush", 3);
        // A simple pillar: the floor around it must get AO-darkened corners.
        for y in 40..46 {
            w.set(8, y, 8, ids::GRASS);
            w.set(8, y, 9, ids::GRASS);
        }
        let c = w.get_chunk(0, 0).expect("chunk generated");
        let (solid, _) = build_chunk_meshes(&w, c, &crate::textures::Atlas::build());
        let mesh = solid.expect("mesh exists");
        // Fully lit vertices use the face shade (<=1.0); occluded ones drop to
        // 50% of it, so the minimum channel over the mesh must be clearly below
        // the maximum.
        let min = mesh
            .colors
            .iter()
            .map(|c| c[0].min(c[1]).min(c[2]))
            .fold(f32::MAX, f32::min);
        let max = mesh
            .colors
            .iter()
            .map(|c| c[0].max(c[1]).max(c[2]))
            .fold(f32::MIN, f32::max);
        assert!(
            min < max * 0.9,
            "AO did not darken any corner (min {min}, max {max})"
        );
        // AO levels stay inside the configured band.
        assert!(min >= 0.0);
    }

    #[test]
    fn padded_offsets_follow_face_winding_and_occlusion_rules() {
        fn offset([x, y, z]: [i32; 3]) -> isize {
            x as isize + y as isize * LAYER + z as isize * ROW
        }
        for (f, normal) in FACE_DIRS.iter().enumerate() {
            assert_eq!(FACE_STEPS[f], offset(*normal));
            let corners = face_corners(0., 0., 0., 1., f);
            let delta = |i: usize| {
                let (x, y, z) = corners[i];
                offset([
                    (x - corners[0].0) as i32,
                    (y - corners[0].1) as i32,
                    (z - corners[0].2) as i32,
                ])
            };
            assert_eq!(FACE_UV_STEPS[f], (delta(1), delta(2)));
        }
        for def in data::BLOCKS {
            if FULL_CUBE[def.id as usize] {
                assert!(AO_OCCLUDER[def.id as usize]);
                for neighbor in data::BLOCKS {
                    assert_eq!(
                        !should_emit_face(def.id, def, neighbor.id, neighbor, 0),
                        FULL_CUBE[neighbor.id as usize]
                    );
                }
            }
        }
    }

    #[test]
    fn face_tangents_are_perpendicular_to_normals() {
        for (face, normal) in FACE_DIRS.iter().enumerate() {
            let n = *normal;
            let (a, b) = face_tangents(face);
            let dot = |x: [i32; 3], y: [i32; 3]| x[0] * y[0] + x[1] * y[1] + x[2] * y[2];
            assert_eq!(dot(n, a), 0, "face {face}");
            assert_eq!(dot(n, b), 0, "face {face}");
            assert_eq!(dot(a, b), 0, "face {face}");
        }
    }

    #[test]
    fn face_winding_matches_declared_outward_normals() {
        for (face, expected) in FACE_DIRS.iter().enumerate() {
            let q = face_corners(0.0, 0.0, 0.0, 1.0, face);
            let declared = Vec3::from_array(expected.map(|value| value as f32));
            let mut mesh = VoxelMesh::new();
            emit_quad(
                &mut mesh,
                q,
                face_uvs(face, [0.0, 0.0, 1.0, 1.0]),
                1.0,
                declared.to_array(),
                catalog::face_material(ids::GRASS, face),
            );
            let [a, b, c] = [
                mesh.indices[0] as usize,
                mesh.indices[1] as usize,
                mesh.indices[2] as usize,
            ];
            let pa = Vec3::from_array(mesh.positions[a]);
            let pb = Vec3::from_array(mesh.positions[b]);
            let pc = Vec3::from_array(mesh.positions[c]);
            let winding_normal = (pb - pa).cross(pc - pa).normalize();
            assert!(winding_normal.dot(declared) > 0.999, "face {face}");
        }
    }

    #[test]
    fn terrain_indices_preserve_large_and_small_meshes() {
        assert!(
            matches!(terrain_indices(65536,vec![0,65535,1]),Indices::U16(v) if v == [0,65535,1])
        );
        assert!(
            matches!(terrain_indices(65537,vec![0,65536,1]),Indices::U32(v) if v == [0,65536,1])
        );
    }

    #[test]
    fn unchanged_bucket_reuses_asset_and_changed_attributes_replace_it() {
        let atlas = crate::textures::Atlas::build();
        let mut w = World::new(11, "lush", 3);
        w.ensure_chunk(0, 0);
        let build = || {
            build_chunk_mesh_buckets(&w, w.get_chunk(0, 0).unwrap(), &atlas)
                .opaque
                .unwrap()
        };
        let mut ecs = bevy::prelude::World::new();
        let mut meshes = Assets::<Mesh>::default();
        let mut previous = 0;
        let mut entity = None;
        for (i, expected) in [1, 1, 2, 3].into_iter().enumerate() {
            let mut vm = build();
            if i >= 2 {
                vm.colors[0][0] += 0.125;
            }
            if i >= 3 {
                vm.uvs[0][0] += 0.01;
            }
            let old = entity;
            entity = upsert_chunk_mesh(
                &mut ecs.commands(),
                &mut meshes,
                old,
                0,
                0,
                11,
                &mut previous,
                Some(PreparedBucket::new(vm, true)),
                Handle::<StandardMaterial>::default(),
            );
            ecs.flush();
            if old.is_some() {
                assert_eq!(entity, old);
            }
            assert_eq!(meshes.len(), expected);
        }
        let absent = upsert_chunk_mesh(
            &mut ecs.commands(),
            &mut meshes,
            entity,
            0,
            0,
            11,
            &mut previous,
            None,
            Handle::<StandardMaterial>::default(),
        );
        ecs.flush();
        assert!(absent.is_none());
        assert!(ecs.get_entity(entity.unwrap()).is_err());
    }

    #[test]
    fn terrain_quad_layout_covers_alpine_and_coastal_buckets() {
        let atlas = crate::textures::Atlas::build();
        for (biome, x, z) in [("lush", -55, 24), ("ocean", 0, 0)] {
            let mut world = World::new(11, biome, 3);
            for dx in -1..=1 {
                for dz in -1..=1 {
                    world.ensure_chunk(x + dx, z + dz);
                }
            }
            let b = build_chunk_mesh_buckets(&world, world.get_chunk(x, z).unwrap(), &atlas);
            let mut transforms = 0;
            for m in [
                b.opaque,
                b.cutout,
                b.transparent,
                b.emissive,
                b.special,
                b.liquid,
            ]
            .into_iter()
            .flatten()
            {
                crate::mesh_shader::check_quad_stream(m.positions.len(), &m.indices);
                transforms += m.positions.len();
                let n = m.positions.len();
                let (mesh, bounds) = prepare_chunk_mesh(m, false);
                crate::mesh_shader::meshlet::check_bounds(&mesh);
                if n > 64 {
                    let pos = mesh
                        .attribute(Mesh::ATTRIBUTE_POSITION)
                        .unwrap()
                        .as_float3()
                        .unwrap();
                    let pairs = pos[n..].as_chunks::<2>().0;
                    let groups = pairs.len();
                    let tight = pairs
                        .iter()
                        .filter(|p| {
                            Vec3::from(p[0]).distance(Vec3::from(p[1]))
                                <= bounds.half_extents.length()
                        })
                        .count();
                    println!(
                        "{biome} {n} vertices, {tight}/{groups} meshlets at most half the mesh diagonal"
                    );
                }
            }
            assert!(transforms > 0);
            println!(
                "{biome} chunk ({x},{z}) transforms {} -> {transforms}",
                transforms / 4 * 6
            );
        }
    }

    #[test]
    fn leaf_faces_share_the_grid_and_hide_internal_planes() {
        let mut w = World::new(11, "lush", 3);
        for cx in 0..2 {
            w.install_chunk(cx, 0, vec![ids::AIR; CHUNK_CELLS].into_boxed_slice());
        }
        w.set(15, 511, 8, ids::LEAVES);
        w.set(16, 511, 8, ids::LARCH_LEAF);
        let atlas = crate::textures::Atlas::build();
        for cx in 0..2 {
            let mesh = build_chunk_mesh_buckets(&w, w.get_chunk(cx, 0).unwrap(), &atlas)
                .cutout
                .unwrap();
            assert_eq!(mesh.positions.len(), 5 * 4);
            for p in mesh.positions.as_chunks::<4>().0 {
                assert!(p.iter().flatten().all(|x| x.fract() == 0.));
                assert!(!p.iter().all(|v| v[0] == 16.));
            }
            for (n, t) in mesh.normals.iter().zip(&mesh.tangents) {
                let n = Vec3::from_array(*n);
                assert!(n.is_normalized());
                assert!(n.dot(Vec4::from_array(*t).truncate()).abs() < 1e-5);
            }
        }
    }

    #[test]
    fn c02_bucket_classification_is_render_compatible() {
        assert_eq!(
            mesh_bucket(data::block_by_id(ids::GRASS)),
            MeshBucket::Opaque
        );
        assert_eq!(
            mesh_bucket(data::block_by_id(ids::LEAVES)),
            MeshBucket::Cutout
        );
        assert_eq!(
            mesh_bucket(data::block_by_id(ids::GLASS)),
            MeshBucket::Transparent
        );
        assert_eq!(
            mesh_bucket(data::block_by_id(ids::LAMP)),
            MeshBucket::Emissive
        );
        assert_eq!(
            mesh_bucket(data::block_by_id(ids::BELT)),
            MeshBucket::Special
        );
        assert_eq!(
            mesh_bucket(data::block_by_id(ids::WATER)),
            MeshBucket::Liquid
        );

        let glass = data::block_by_id(ids::GLASS);
        assert!(!should_emit_face(ids::GLASS, glass, ids::GLASS, glass, 0));
        assert!(should_emit_face(
            ids::GLASS,
            glass,
            ids::AIR,
            data::block_by_id(ids::AIR),
            0,
        ));
    }

    #[test]
    fn snow_margin_preserves_interiors_and_softens_both_sides() {
        let tint = |cells: [u8; 9]| {
            let mut slope = Hillside::default();
            slope.snow_margin(&cells, 4, 3);
            slope.tint()
        };
        assert_eq!(Hillside::default().tint(), 1.);
        assert_eq!(tint([ids::SNOW; 9]), 1.);
        assert_eq!(tint([ids::GNEISS; 9]), 1.);
        let mut cells = [ids::GNEISS; 9];
        cells[4] = ids::SNOW;
        let isolated = tint(cells);
        cells[..3].fill(ids::SNOW);
        assert!(isolated > 0. && isolated < tint(cells) && tint(cells) < 1.);
        cells[4] = ids::GNEISS;
        assert!(tint(cells) > 1.);
        cells[4] = ids::GRASS;
        assert_eq!(tint(cells), 1.);
    }

    #[test]
    fn grassy_foothills_share_light_but_keep_shores_and_walls_sharp() {
        let slope = |y| Hillside::new(y, 1., [y + 1., y, y, y]);
        assert_eq!(slope(SEA as f32 + 1.).blend, 0.);
        assert!(slope(50.).normal([1., 0., 0.])[1] > 0.45);
        assert!(upland_surface(ids::PRAIRIE));
        assert!(!upland_surface(ids::LAMP));
        assert!(!upland_surface(ids::SAND));
    }

    #[test]
    fn highland_normals_follow_the_same_slope_across_chunk_edges() {
        let mut w = World::new(11, "lush", 2);
        for z in 0..16 {
            for x in 0..32 {
                w.set(x, 240 - x / 2, z, ids::GRANITE);
            }
        }
        for (cx, x) in [(0, 15), (1, 16)] {
            let chunk = w.get_chunk(cx, 0).unwrap();
            let hood = ChunkNeighborhood::capture(&w, chunk);
            let slope = hood.hillsides().unwrap()[8 * 16 + x % 16];
            let top = slope.normal([0., 1., 0.]);
            let side = slope.normal([1., 0., 0.]);
            assert!(top[0] > 0.2 && side[1] > 0.5);
            assert_eq!(top[2], 0.);
            assert_eq!(slope.normal([-1., 0., 0.]), [-1., 0., 0.]);
            for f in [0, 2] {
                let n = slope.normal(FACE_DIRS[f].map(|v| v as f32));
                let t = quad_tangent(
                    face_corners(0., 0., 0., 1., f),
                    face_uvs(f, [0., 0., 1., 1.]),
                    n,
                );
                assert!((Vec3::from_array(n).dot(Vec3::new(t[0], t[1], t[2]))).abs() < 1e-5);
            }
        }
    }

    #[test]
    fn c02_vertex_streams_are_aligned_and_tangent_ready() {
        let atlas = crate::textures::Atlas::build();
        let mut w = World::new(19, "lush", 3);
        for cz in -1..=1 {
            for cx in -1..=1 {
                w.ensure_chunk(cx, cz);
            }
        }
        for (x, id) in [
            (2, ids::LEAVES),
            (4, ids::GLASS),
            (6, ids::LAMP),
            (8, ids::BELT),
            (10, ids::WATER),
        ] {
            w.set(x, WORLD_H - 1, 8, id);
        }
        let chunk = w.get_chunk(0, 0).expect("chunk");
        let buckets = build_chunk_mesh_buckets(&w, chunk, &atlas);
        assert!(buckets.opaque.is_some());
        assert!(buckets.cutout.is_some());
        assert!(buckets.transparent.is_some());
        assert!(buckets.emissive.is_some());
        assert!(buckets.special.is_some());
        assert!(buckets.liquid.is_some());

        for mesh in [
            buckets.opaque,
            buckets.cutout,
            buckets.transparent,
            buckets.emissive,
            buckets.special,
            buckets.liquid,
        ]
        .into_iter()
        .flatten()
        {
            let vertex_count = mesh.positions.len();
            assert_eq!(mesh.normals.len(), vertex_count);
            assert_eq!(mesh.tangents.len(), vertex_count);
            assert_eq!(mesh.uvs.len(), vertex_count);
            assert_eq!(mesh.aos.len(), vertex_count);
            assert_eq!(mesh.material_ids.len(), vertex_count);
            assert_eq!(mesh.colors.len(), vertex_count);
            for ((normal, tangent), material_id) in mesh
                .normals
                .iter()
                .zip(&mesh.tangents)
                .zip(&mesh.material_ids)
            {
                let n = Vec3::from_array(*normal);
                let t = Vec3::from_array([tangent[0], tangent[1], tangent[2]]);
                assert!((n.length() - 1.0).abs() < 1.0e-5);
                assert!((t.length() - 1.0).abs() < 1.0e-5);
                assert!(n.dot(t).abs() < 1.0e-5);
                assert!(SurfaceMaterialId::new(*material_id as u16).is_known());
            }
            assert!(mesh.aos.iter().all(|ao| (0.5..=1.0).contains(ao)));
        }
    }

    #[test]
    fn rings_preserve_priority_without_repeating_corners() {
        for r in 0i32..=34 {
            let mut expected = Vec::new();
            for z in -r..=r {
                for x in -r..=r {
                    if x.abs().max(z.abs()) == r {
                        expected.push((x - 7, z + 3));
                    }
                }
            }
            assert_eq!(chunk_ring(-7, 3, r).collect::<Vec<_>>(), expected);
        }
    }

    #[test]
    fn neighbourhood_edges_and_corners_match_world_in_negative_chunks() {
        let mut w = World::new(13, "lush", 3);
        let (cx, cz) = (-2, -3);
        for (x, z) in chunk_ring(cx, cz, 0).chain(chunk_ring(cx, cz, 1)) {
            let mut data = vec![0; CHUNK_CELLS].into_boxed_slice();
            for (i, id) in data.iter_mut().enumerate() {
                *id = 1 + (i as i32 + x * 7 + z * 11).rem_euclid(12) as u8;
            }
            w.install_chunk(x, z, data);
        }
        for missing in [false, true] {
            if missing {
                w.chunks.remove(&ckey(cx - 1, cz - 1));
                w.chunks.remove(&ckey(cx, cz + 1));
            }
            let hood = ChunkNeighborhood::capture(&w, w.get_chunk(cx, cz).unwrap());
            for y in -1..=WORLD_H {
                let pad = ChunkNeighborhood::PAD as i32;
                for lz in -pad..CHUNK + pad {
                    for lx in -pad..CHUNK + pad {
                        let (x, z) = (cx * CHUNK + lx, cz * CHUNK + lz);
                        assert_eq!(hood.get_world(x, y, z), w.get(x, y, z), "at {x},{y},{z}");
                    }
                }
            }
        }
    }

    #[test]
    fn streaming_budget_protects_nearby_work_and_guarantees_progress() {
        let late = std::time::Duration::from_millis(10);
        assert!(!defer_snapshot(2, true, late));
        assert!(!defer_snapshot(5, false, late));
        assert!(!defer_snapshot(5, true, std::time::Duration::ZERO));
        assert!(defer_snapshot(5, true, late));
    }

    #[test]
    fn landing_workers_keep_spawn_and_complete_the_halo() {
        AsyncComputeTaskPool::get_or_init(|| {
            bevy::tasks::TaskPoolBuilder::new().num_threads(2).build()
        });
        let mut reference = World::new(11, "lush", 3);
        for z in 4..=8 {
            for x in 4..=8 {
                reference.ensure_chunk(x, z);
            }
        }
        let expected = reference.find_spawn(96, 96).as_dvec3();
        let atlas = crate::textures::Atlas::build();
        let mats = crate::materials::TerrainMaterials::build(
            &mut Assets::default(),
            &mut Assets::default(),
            &mut Assets::default(),
            &mut Assets::default(),
            &mut Assets::default(),
            &atlas,
        );
        let mut scene = bevy::prelude::World::new();
        let mut meshes = Assets::default();
        let mut q = ChunkTaskQueue::default();
        let mut world = World::new(11, "lush", 3);
        let mut spawn = None;
        let start = std::time::Instant::now();
        loop {
            let n = q.landing_step(
                &mut world,
                &mut spawn,
                &mut scene.commands(),
                &mut meshes,
                &atlas,
                &mats,
                3,
            );
            scene.flush();
            if n == 49 {
                break;
            }
            assert!(start.elapsed().as_secs() < 60, "stalled at {n}");
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert_eq!(spawn, Some(expected));
        assert_eq!(world.covered_radius, 3);
        assert_eq!(covered_radius(&world, cf(expected.x), cf(expected.z)), 3);
        assert!(q.completed_async_mesh >= 49);
        assert_eq!(q.in_flight_total(), 0);
    }

    #[test]
    fn clean_empty_chunks_count_as_complete_until_edited() {
        let mut w = World::new(1, "lush", 3);
        for r in 0..=2 {
            for (x, z) in chunk_ring(0, 0, r) {
                w.install_chunk(x, z, vec![ids::AIR; CHUNK_CELLS].into_boxed_slice());
            }
        }
        for chunk in w.chunks.values_mut() {
            chunk.dirty = false;
        }
        assert_eq!(covered_radius(&w, 0, 0), 2);
        assert!(mesh_candidate(&w, 0, 0).is_none());
        w.set(8, 10, 8, ids::BELT);
        assert!(mesh_candidate(&w, 0, 0).is_some());
        assert_eq!(covered_radius(&w, 0, 0), 0);
    }

    #[test]
    fn sparse_indices_restore_saved_cells_and_follow_replacements() {
        let mut w = World::new(123, "lush", 3);
        let mut data = vec![ids::AIR; CHUNK_CELLS].into_boxed_slice();
        data[lidx(15, WORLD_H - 1, 15)] = ids::CRYSTAL_LAMP;
        data[lidx(0, 0, 0)] = ids::BELT;
        w.saved_mods
            .insert(strkey(-1, 0), WorldGen::rle_encode(&data[..]));
        w.install_chunk(-1, 0, vec![ids::AIR; CHUNK_CELLS].into_boxed_slice());
        let c = w.get_chunk(-1, 0).unwrap();
        assert_eq!(
            c.lamps().next(),
            Some(([-1, WORLD_H - 1, 15], ids::CRYSTAL_LAMP))
        );
        assert_eq!(c.machines().next(), Some(([-16, 0, 0], "belt")));
        w.set(-1, WORLD_H - 1, 15, ids::LAMP);
        w.set(-16, 0, 0, ids::LAMP);
        assert_eq!(w.get_chunk(-1, 0).unwrap().lamps().count(), 2);
        assert_eq!(w.get_chunk(-1, 0).unwrap().machines().count(), 0);
        w.set(-16, 0, 0, ids::AIR);
        w.set(-1, WORLD_H - 1, 15, ids::BELT);
        let c = w.get_chunk(-1, 0).unwrap();
        assert_eq!(c.lamps().count(), 0);
        assert_eq!(c.machines().next(), Some(([-1, WORLD_H - 1, 15], "belt")));
    }

    #[test]
    fn machine_footprint_is_not_a_second_full_size_body() {
        let mut w = World::new(5, "lush", 3);
        w.install_chunk(0, 0, vec![ids::AIR; CHUNK_CELLS].into_boxed_slice());
        w.set(4, 2, 4, ids::BELT);
        let atlas = crate::textures::Atlas::build();
        let plate = build_chunk_mesh_buckets(&w, w.get_chunk(0, 0).unwrap(), &atlas)
            .special
            .unwrap();
        assert!(!plate.positions.is_empty());
        for &[x, y, z] in &plate.positions {
            assert!(x > 4.0 && x < 5.0 && z > 4.0 && z < 5.0);
            assert!((2.0..=2.036).contains(&y));
        }
        assert_eq!(data::block_by_id(ids::BELT).lowbox, Some(0.2));
    }

    #[test]
    fn legacy_horizon_has_a_valid_fade_even_during_reentry() {
        for radius in 0..=32 {
            let (inner, outer) = far_hole_radii(radius);
            assert!(inner >= 0.0 && inner < outer);
        }
        let mut rows = (0..FAR_N).map(far_row_order).collect::<Vec<_>>();
        rows.sort_unstable();
        assert_eq!(rows, (0..FAR_N).collect::<Vec<_>>());
    }

    #[test]
    fn corner_edits_dirty_the_diagonal_ao_neighbor() {
        let mut w = World::new(23, "lush", 3);
        for cz in -1..=1 {
            for cx in -1..=1 {
                w.ensure_chunk(cx, cz);
            }
        }
        for chunk in w.chunks.values_mut() {
            chunk.dirty = false;
        }
        let old = w.get(0, WORLD_H - 1, 0);
        let replacement = if old == ids::CONCRETE {
            ids::GLASS
        } else {
            ids::CONCRETE
        };
        w.set(0, WORLD_H - 1, 0, replacement);
        assert!(w.get_chunk(0, 0).unwrap().dirty);
        assert!(w.get_chunk(-1, 0).unwrap().dirty);
        assert!(w.get_chunk(0, -1).unwrap().dirty);
        assert!(w.get_chunk(-1, -1).unwrap().dirty);
        assert!(!w.get_chunk(1, 1).unwrap().dirty);
    }

    /// Isolate meshing from noise, atlas generation, and GPU upload. Useful
    /// with cargo test benchmark_neighborhood -- --ignored --nocapture.
    #[test]
    #[ignore = "manual performance comparison, no timing assertion"]
    fn benchmark_neighborhood() {
        let atlas = crate::textures::Atlas::build();
        for biome in ["lush", "ocean"] {
            let mut world = World::new(11, biome, 3);
            for z in -2..=2 {
                for x in -2..=2 {
                    world.ensure_chunk(x, z);
                }
            }
            let hoods: Vec<_> = (-1..=1)
                .flat_map(|z| (-1..=1).map(move |x| (x, z)))
                .map(|(x, z)| {
                    (
                        x,
                        z,
                        ChunkNeighborhood::capture(&world, world.get_chunk(x, z).unwrap()),
                    )
                })
                .collect();
            let tint = world.biome().water_tint;
            let mut times = [0; 11];
            for t in &mut times {
                let start = std::time::Instant::now();
                for _ in 0..5 {
                    for (x, z, hood) in &hoods {
                        std::hint::black_box(build_chunk_mesh_from_neighborhood(
                            hood, *x, *z, tint, &atlas,
                        ));
                    }
                }
                *t = start.elapsed().as_micros() / (5 * hoods.len()) as u128;
            }
            times.sort_unstable();
            println!(
                "{biome} median mesh time {} us/chunk, samples {times:?}",
                times[5]
            );
        }
    }

    /// C01 golden regression: the MeshBuilder refactor must not change the
    /// vertex/index stream for a fixed seed, biome and chunk. The hash covers
    /// absolute positions, normals, tangents, UVs, explicit AO/material data,
    /// colors and winding order. Re-run
    /// this test after every meshing change; if it fails on purpose, update the
    /// constant in the same commit as the visual review evidence.
    #[test]
    fn chunk_mesh_signature_is_stable() {
        let atlas = crate::textures::Atlas::build();
        let mut w = World::new(11, "lush", 3);
        for cz in -1..=1 {
            for cx in -1..=1 {
                w.ensure_chunk(cx, cz);
            }
        }
        let c = w.get_chunk(0, 0).expect("chunk 0,0 generated");
        let (solid, water) = build_chunk_meshes(&w, c, &atlas);
        let solid = solid.expect("solid mesh");
        let water_sig = water.as_ref().map(VoxelMesh::signature).unwrap_or(0);
        let water_verts = water.as_ref().map(|m| m.positions.len()).unwrap_or(0);
        println!(
            "MESH_SIG solid={:#018x} verts={} water={:#018x} verts={}",
            solid.signature(),
            solid.positions.len(),
            water_sig,
            water_verts,
        );
        // Seed 11 with grid-aligned leaf faces and foothill normals.
        assert_eq!(solid.signature(), 0xd8da_a811_8acb_41cc);
        assert_eq!(solid.positions.len(), 8076);
        assert_eq!(water_sig, 0);
    }

    /// C01 golden regression for the water bucket (separate mesh/material
    /// path) so C02's bucket split cannot silently change the liquid output.
    #[test]
    fn adjacent_water_faces_share_depth_across_a_shelf() {
        let mut hood = ChunkNeighborhood {
            x0: 0,
            z0: 0,
            layers: 20,
            highland: false,
            cells: vec![ids::AIR; 22 * ChunkNeighborhood::LAYER].into_boxed_slice(),
        };
        for z in 0..3 {
            for x in 1..=3 {
                let depth = if x == 1 { 2 } else { 20 };
                for y in 0..depth {
                    hood.cells[ChunkNeighborhood::idx(x, 20 - y, z)] = ids::WATER;
                }
            }
        }
        let shallow = hood.water_corner_depths(ChunkNeighborhood::idx(1, 20, 1), 19);
        let deep = hood.water_corner_depths(ChunkNeighborhood::idx(2, 20, 1), 19);
        assert_eq!(shallow, [1., 8.5, 1., 8.5]);
        assert_eq!(deep, [8.5, 15., 8.5, 15.]);
    }

    #[test]
    fn exposed_water_is_recessed_but_stacked_water_has_no_gap() {
        let mut world = World::new(11, "ocean", 3);
        for z in -1..=1 {
            for x in -1..=1 {
                world.ensure_chunk(x, z);
            }
        }
        let y = WORLD_H - 4;
        world.set(4, y, 4, ids::WATER);
        world.set(4, y + 1, 4, ids::WATER);
        let base = f64::from(y);
        assert!(world.in_water(4, base + 0.99, 4));
        assert!(world.in_water(4, base + 1.87, 4));
        assert!(!world.in_water(4, base + 1.875, 4));
        let water = build_chunk_meshes(
            &world,
            world.get_chunk(0, 0).unwrap(),
            &crate::textures::Atlas::build(),
        )
        .1
        .unwrap();
        let mut seam = 0;
        let mut top = 0;
        for &[_, h, _] in &water.positions {
            if h < y as f32 {
                continue;
            }
            if h == y as f32 + 1.0 {
                seam += 1;
            } else if h == y as f32 + 1.875 {
                top += 1;
            } else {
                assert_eq!(h, y as f32);
            }
        }
        assert_eq!((seam, top), (16, 12));
    }

    #[test]
    fn ocean_water_mesh_signature_is_stable() {
        let atlas = crate::textures::Atlas::build();
        let mut w = World::new(11, "ocean", 3);
        for cz in -1..=1 {
            for cx in -1..=1 {
                w.ensure_chunk(cx, cz);
            }
        }
        let c = w.get_chunk(0, 0).expect("chunk 0,0 generated");
        let (solid, water) = build_chunk_meshes(&w, c, &atlas);
        let water = water.expect("ocean chunk 0,0 has a water mesh");
        println!(
            "MESH_SIG ocean_solid={:#018x} water={:#018x} verts={}",
            solid.as_ref().map(VoxelMesh::signature).unwrap_or(0),
            water.signature(),
            water.positions.len(),
        );
        assert_eq!(water.signature(), 0x84e3_b1ae_bc1d_6db9);
        assert_eq!(water.positions.len(), 16 * 16 * 4);
        assert!(
            water
                .colors
                .iter()
                .all(|c| (1.0 / 15.0..=1.0).contains(&c[3]))
        );
    }

    #[test]
    fn mesh_signature_changes_after_an_edit() {
        let atlas = crate::textures::Atlas::build();
        let mut w = World::new(11, "lush", 3);
        for cz in -1..=1 {
            for cx in -1..=1 {
                w.ensure_chunk(cx, cz);
            }
        }
        let before = {
            let c = w.get_chunk(0, 0).expect("chunk");
            build_chunk_meshes(&w, c, &atlas)
                .0
                .expect("solid")
                .signature()
        };
        // Place a marker block high above the terrain: it must add faces.
        let ground = w.top_at(8, 8);
        w.set(8, ground + 2, 8, data::ids::CONCRETE);
        let after = {
            let c = w.get_chunk(0, 0).expect("chunk");
            build_chunk_meshes(&w, c, &atlas)
                .0
                .expect("solid")
                .signature()
        };
        assert_ne!(before, after, "mesh signature ignored a voxel edit");
    }
}
