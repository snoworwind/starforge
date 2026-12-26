//! Horizon-style quadtree far-terrain LOD with dual-bucket land & reflective ocean meshes.
//!
//! Architecture grounded in Horizon (`crates/horizon-bots/src/far.rs` &
//! `crates/horizon-world/examples/lod_grid_bench.rs`):
//!
//! - Fixed `16×16` column tiles (`TILE_COLUMNS = 16`, `size = 16 << level`,
//!   `stride = 1 << level` blocks per column, `LEVEL_RANGE = (0, 6)` covering
//!   `512` chunks = `8,192m` so even coarsest roots resolve 64m coastlines and
//!   hills instead of giant flat slabs).
//! - Exact integer quadtree planner (`horizon_plan`) using Horizon's `gap` /
//!   `reach` distance metric, splitting while a tile is closer than
//!   `detail * 16 + 16` or `size * 8`, and scheduling leaf tiles nearest-first.
//! - Dual-bucket crisp flat-shaded voxel-column meshing:
//!   1. **Land mesh** (`materials.lod`): greedy-merged crisp flat tops, distant
//!      forest canopy silhouettes on wooded biomes, alpine rock/snow peaks, and
//!      earthy brown/granite vertical cliff walls with perimeter skirts.
//!   2. **Ocean/Lake mesh** (`materials.lod_water`): greedy-merged water surface
//!      with shallow turquoise-aqua coastal reefs transitioning to deep sapphire
//!      ocean, shaded by the curved Fresnel sky + volumetric cloud + sun-path
//!      reflection shader (`assets/shaders/water_reflection.wesl`).

mod cache;
mod demand;
mod outer;
pub(crate) mod pages;
pub(crate) mod regions;
mod requests;
use demand::Demand;
pub(crate) use demand::FullRing;
pub(crate) use requests::{Requests, Tree};

use bevy::tasks::{AsyncComputeTaskPool, Task, futures::check_ready};
// These tables contain only internal integer tile coordinates.
use bevy::platform::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Instant;

use bevy::asset::RenderAssetUsages;
use bevy::camera::{
    primitives::{Aabb, MeshAabb},
    visibility::NoAutoAabb,
};
use bevy::light::NotShadowCaster;
use bevy::mesh::PrimitiveTopology;
use bevy::prelude::*;

use crate::art::catalog;
use crate::data::{self, ids};
use crate::materials::TerrainMaterials;
use crate::player::PlayerView;
use crate::save::{LodMode, Settings};
use crate::space::FlightMode;
use crate::world::{self, World};

/// Horizon far-terrain tiles are always `16×16` columns.
pub const TILE_COLUMNS: usize = 16;
/// Alias retained for callers/diagnostics expecting the section edge constant.
pub const SECTION_EDGE: usize = TILE_COLUMNS;

/// Horizon far-terrain radius in chunks (`512 * 16 = 8,192` blocks).
pub const HORIZON_DISTANCE_CHUNKS: u32 = 512;
/// Horizon `Plan` split rule: split a tile while it is nearer than 8 of its sides.
pub const HORIZON_SPLIT_MULTIPLIER: i64 = 8;

const SURFACE_MIN_LEVEL: u8 = 0;
// Preserve block faces and cutout crowns within the visible mountain belt.
// Only the two outermost rings use the continuous horizon surface.
const ATLAS_LEVEL: u8 = 3;
const VOXEL_LEVEL: u8 = 4;
/// Cap root level at 6 (`span = 1024m`, `stride = 64m`) so even coarse fallback
/// tiles retain crisp coastlines, islands, and mountain silhouettes.
const SURFACE_MAX_LEVEL: u8 = 6;
const LOD_RADIUS: f32 = (HORIZON_DISTANCE_CHUNKS * TILE_COLUMNS as u32) as f32;
/// Maximum tile upload and eviction rates.
const BUILD_BUDGET_PER_FRAME: usize = 64;
// Keep the coarse cover moving, but leave workers and GPU uploads for
// nearby collision terrain. This never changes the selected tree or LOD.
fn tile_budget(previous: usize, frame_ms: f32, build_ms: f32, warming: bool) -> usize {
    if warming {
        return 48;
    }
    let previous = if previous == 0 { 24 } else { previous };
    if frame_ms > 25.0 || build_ms > 4.0 {
        (previous / 2).max(8)
    } else if frame_ms > 18.0 || build_ms > 2.5 {
        previous.saturating_sub(4).max(12).min(previous)
    } else if frame_ms < 16.9 && build_ms < 1.8 {
        (previous + 4).min(BUILD_BUDGET_PER_FRAME)
    } else {
        previous
    }
}
const EVICT_AFTER_FRAMES: u64 = 180;
const INACTIVE_TILE_BUDGET: usize = 384;

/// C01 diagnostics: public coverage facts for reports and the debug overlay.
pub const COVERAGE_RADIUS_METERS: f32 = LOD_RADIUS;
pub const LEVEL_RANGE: (u8, u8) = (SURFACE_MIN_LEVEL, SURFACE_MAX_LEVEL);

/// `--lod-log` probe. Parsed once by `app::LaunchOptions` and inserted as a
/// resource by the assembly entry.
#[derive(Resource, Clone, Copy, Debug, Default)]
pub struct LodLogging(pub bool);

/// A Horizon far-terrain tile: `x`, `z` its first block, `stride` blocks per
/// column (`16×16` columns per tile, `size = stride * 16`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct HorizonTile {
    pub x: i32,
    pub z: i32,
    pub stride: i32,
}

impl HorizonTile {
    #[inline]
    pub fn size(self) -> i32 {
        self.stride * TILE_COLUMNS as i32
    }

    #[inline]
    pub fn level(self) -> u8 {
        self.stride.max(1).trailing_zeros() as u8
    }
}

/// Quadtree tile coordinate key (`level`, `x`, `z`). `y` is kept at `0` for
/// surface far-terrain compatibility with existing diagnostics and overlays.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LodSectionKey {
    pub level: u8,
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

impl LodSectionKey {
    /// Horizon column stride in blocks (`1 << level`).
    #[inline]
    pub fn cell_size(self) -> f32 {
        (1u32 << self.level) as f32
    }

    /// Horizon tile side length in blocks (`16 << level`).
    #[inline]
    pub fn span(self) -> f32 {
        TILE_COLUMNS as f32 * self.cell_size()
    }

    // A child exists only while its parent is split. Bound its greatest
    // possible distance by the split threshold plus the parent diagonal.
    // Include the 32-chunk detail setting, chunk snapping and crown overhang.
    fn max_reach(self) -> f32 {
        let span = self.span();
        let parent = span * 2.0;
        let diagonal = std::f32::consts::SQRT_2;
        if self.level == SURFACE_MAX_LEVEL {
            LOD_RADIUS + diagonal * span
        } else {
            let split = if demand::extra_detail(self.level + 1) {
                demand::MAX_SPLIT
            } else {
                HORIZON_SPLIT_MULTIPLIER
            };
            (parent * split as f32).max(544.) + diagonal * parent
        }
    }

    // Queue prioritization before we have any mesh data.
    fn curved_bounds(self) -> Aabb {
        let span = self.span();
        let d = self.max_reach() + 64.0;
        let r = crate::planet_scale::PLANET_SCALE.local_planet_radius;
        // sin(a) >= a - a^3/6, 1 - cos(a) <= a^2/2. Interpolating
        // flat and curved coordinates cannot leave their shared envelope.
        let angle = d / r;
        let ceiling = crate::data::WORLD_H as f32 + 16.;
        let pad = 12.0 + d * angle * angle / 6.0 + ceiling * angle;
        let drop = (r + ceiling) * angle * angle * 0.5;
        let (x, z) = self.origin_blocks();
        let origin = Vec3::new(x as f32, 0.0, z as f32);
        Aabb::from_min_max(
            origin + Vec3::new(-pad, -32.0 - drop, -pad),
            origin + Vec3::new(span + pad, ceiling, span + pad),
        )
    }

    // After generation bound only the vertices that this bucket contains.
    fn curved_mesh_bounds(self, flat: Aabb) -> Aabb {
        let span = self.span();
        let lo = Vec3::from(flat.min());
        let hi = Vec3::from(flat.max());
        let (x, z) = self.origin_blocks();
        let origin = Vec2::new(x as f32, z as f32);
        let overhang = (origin - lo.xz())
            .max(hi.xz() - origin - Vec2::splat(span))
            .max(Vec2::ZERO);
        // Include motion within the cached 16-block selection and overhangs.
        let d = self.max_reach() + 64.0 + overhang.length();
        let r = crate::planet_scale::PLANET_SCALE.local_planet_radius;
        let height = (lo.y - data::SEA_Y).abs().max((hi.y - data::SEA_Y).abs());
        // sin(a) >= a - a^3/6 and 1 - cos(a) <= a^2/2. The shader
        // interpolates between these extrema, bending only downwards.
        let angle = d / r;
        let pad = 0.5 + d * angle * angle / 6.0 + height * angle;
        let drop = (r + height) * angle * angle * 0.5;
        Aabb::from_min_max(
            lo - Vec3::new(pad, drop + 0.5, pad),
            hi + Vec3::new(pad, 0.5, pad),
        )
    }

    #[inline]
    pub fn origin_blocks(self) -> (i64, i64) {
        let size = (TILE_COLUMNS as i64) << self.level;
        (i64::from(self.x) * size, i64::from(self.z) * size)
    }

    #[inline]
    pub fn to_horizon_tile(self) -> Option<HorizonTile> {
        let (ox, oz) = self.origin_blocks();
        let stride = 1i64 << self.level;
        Some(HorizonTile {
            x: i32::try_from(ox).ok()?,
            z: i32::try_from(oz).ok()?,
            stride: i32::try_from(stride).ok()?,
        })
    }

    #[inline]
    pub fn from_horizon_tile(tile: HorizonTile) -> Self {
        let level = tile.level();
        let size = (TILE_COLUMNS as i32) << level;
        Self {
            level,
            x: tile.x.div_euclid(size),
            y: 0,
            z: tile.z.div_euclid(size),
        }
    }

    #[inline]
    fn children_2d(self) -> [Self; 4] {
        let level = self.level.saturating_sub(1);
        [
            Self {
                level,
                x: self.x * 2,
                y: self.y,
                z: self.z * 2,
            },
            Self {
                level,
                x: self.x * 2 + 1,
                y: self.y,
                z: self.z * 2,
            },
            Self {
                level,
                x: self.x * 2,
                y: self.y,
                z: self.z * 2 + 1,
            },
            Self {
                level,
                x: self.x * 2 + 1,
                y: self.y,
                z: self.z * 2 + 1,
            },
        ]
    }
}

/// Horizon integer axis distance from `c` to `[lo, lo + size]`.
#[inline]
fn horizon_gap(c: i64, lo: i64, size: i64) -> i64 {
    (lo - c).max(c - lo - size).max(0)
}

/// Horizon's exact far-terrain quadtree planner (`crates/horizon-bots/src/far.rs`):
/// returns the leaf `HorizonTile`s at `camera` for an exact-chunk view of
/// `detail_chunks` chunks and far terrain out to `distance_chunks` chunks,
/// sorted nearest-first. A tile splits while it is nearer than `8` of its sides
/// or inside the detail view (`detail_chunks * 16 + 16`).
pub fn horizon_plan(
    camera: [i32; 2],
    detail_chunks: i32,
    distance_chunks: u32,
) -> Vec<HorizonTile> {
    let camera = camera.map(i64::from);
    let range = i64::from(distance_chunks) * TILE_COLUMNS as i64;
    let mut root_level = 0u8;
    while ((TILE_COLUMNS as i64) << root_level) < range {
        root_level += 1;
    }
    let root_size = (TILE_COLUMNS as i64) << root_level;
    let mut leaves = Vec::new();
    let mut stack = Vec::new();
    for z in (camera[1] - range).div_euclid(root_size)..=(camera[1] + range).div_euclid(root_size) {
        for x in
            (camera[0] - range).div_euclid(root_size)..=(camera[0] + range).div_euclid(root_size)
        {
            stack.push((x * root_size, z * root_size, root_level));
        }
    }
    while let Some((x, z, level)) = stack.pop() {
        let size = (TILE_COLUMNS as i64) << level;
        let (dx, dz) = (
            horizon_gap(camera[0], x, size),
            horizon_gap(camera[1], z, size),
        );
        let reach = dx * dx + dz * dz;
        if reach > range * range {
            continue;
        }
        let distance = (reach as f64).sqrt() as i64;
        if level > 0
            && (distance < i64::from(detail_chunks) * 16 + 16
                || distance < size * HORIZON_SPLIT_MULTIPLIER)
        {
            let half = size / 2;
            for (cx, cz) in [(0, 0), (half, 0), (0, half), (half, half)] {
                stack.push((x + cx, z + cz, level - 1));
            }
        } else {
            let (Ok(tx), Ok(tz), Ok(stride)) = (
                i32::try_from(x),
                i32::try_from(z),
                i32::try_from(size / TILE_COLUMNS as i64),
            ) else {
                continue;
            };
            leaves.push((
                reach,
                HorizonTile {
                    x: tx,
                    z: tz,
                    stride,
                },
            ));
        }
    }
    leaves.sort();
    leaves.into_iter().map(|(_, tile)| tile).collect()
}

#[derive(Component)]
pub struct LodMesh {
    flat: Aabb,
    triangles: usize,
}
mod ridge;

// The outer grid shares vertices across cells. Unlike QUAD_TAG these
// indices are not consecutive, and the GPU must keep both diagonal choices.
// GRID_TAG high byte, 15 bits for the first bounds slot, 9 bits for group
// count. Zero count falls back to normal indexed drawing of the grid.
pub(crate) const GRID_TAG: u32 = 0x48000000;
fn terrain_tag(level: u8, m: &Mesh) -> bevy::mesh::MeshTag {
    if level <= VOXEL_LEVEL {
        return crate::mesh_shader::QUAD_TAG;
    }
    let groups = m.indices().unwrap().len().div_ceil(64);
    let total = m.count_vertices();
    let packed = if groups < 512 && total >= 2 * groups && total - 2 * groups < 32768 {
        ((total - 2 * groups) as u32) << 9 | groups as u32
    } else {
        0
    };
    bevy::mesh::MeshTag::new(GRID_TAG | packed)
}

// Bounds are unindexed; existing triangle order and shared vertices survive
// intact, including shoreline fans and transparent water. Compute them
// before octahedral normal / half-float color conversion.
fn prepare_grid(mesh: &mut Mesh) {
    use bevy::mesh::VertexAttributeValues as Values;
    // Cyclic rotations preserve both triangle order and winding. All three
    // topologies become ABC, BDC. AB and DC are two aligned u16 pairs.
    use bevy::mesh::Indices;
    fn canonical<T: Copy + Eq>(indices: &mut [T]) {
        for q in indices.as_chunks_mut::<6>().0 {
            let [a, b, c, x, y, z] = [q[0], q[1], q[2], q[3], q[4], q[5]];
            if a == b && y == z && x == a && c == z {
                continue;
            }
            if x == a && y == c {
                q.copy_from_slice(&[b, c, a, c, z, a]);
            } else if x == c && y == b {
                q.copy_from_slice(&[a, b, c, b, z, c]);
            } else {
                assert!(x == b && z == c);
            }
        }
    }
    match mesh.indices_mut().unwrap() {
        Indices::U16(v) => canonical(v),
        Indices::U32(v) => canonical(v),
    }
    let indices = mesh.indices().unwrap();
    let groups = indices.len().div_ceil(96);
    let Some(Values::Float32x3(positions)) = mesh.attribute(Mesh::ATTRIBUTE_POSITION) else {
        unreachable!()
    };
    let mut bounds = Vec::with_capacity(groups * 2);
    let mut it = indices.iter();
    for _ in 0..groups {
        let mut lo = Vec3::splat(f32::INFINITY);
        let mut hi = Vec3::splat(f32::NEG_INFINITY);
        for i in it.by_ref().take(96) {
            let v = Vec3::from(positions[i]);
            lo = lo.min(v);
            hi = hi.max(v);
        }
        bounds.extend([lo.to_array(), hi.to_array()]);
    }
    drop(it);
    for (a, values) in mesh.attributes_mut() {
        match values {
            Values::Float32x3(p) if a.id == Mesh::ATTRIBUTE_POSITION.id => {
                p.extend_from_slice(&bounds)
            }
            Values::Float32x3(v) => v.resize(v.len() + bounds.len(), v[0]),
            Values::Float32x4(v) => v.resize(v.len() + bounds.len(), v[0]),
            _ => unreachable!(),
        }
    }
}

// The mandatory mesh pipeline reads the persistent Bevy index slab as
// storage. Compact only after AABB computation and triangle-list caching.
fn resident_quads(m: &mut Mesh) {
    fn compact<T: Copy + Ord + From<u16> + Into<u32>>(v: &mut Vec<T>, extra: std::ops::Range<u32>) {
        let mut last = None;
        let mut face = 0u16;
        assert!(v.len().is_multiple_of(6));
        let faces = v.len() / 6;
        for j in 0..faces {
            let i = j * 6;
            debug_assert!(v[i + 1] == v[i + 3] && v[i + 2] == v[i + 5]);
            // Repeated endpoints survive the cache as valid vertex IDs.
            // Encode face and descriptor only for the mesh shader upload.
            let pair = if v[i] == v[i + 1] && v[i + 4] == v[i + 5] {
                let id = v[i].min(v[i + 4]);
                if last != Some(id) {
                    last = Some(id);
                    face = if v[i] < v[i + 4] { 6 } else { 0 };
                }
                let k = id.into();
                let aux = if extra.contains(&k) {
                    0x4000 | (((k - extra.start) / 2) as u16) << 3
                } else {
                    0
                };
                let op = T::from(0x8000 | aux | face);
                face += 1;
                [op, id, op, id]
            } else {
                [v[i], v[i + 1], v[i + 4], v[i + 5]]
            };
            v[j * 4..j * 4 + 4].copy_from_slice(&pair);
        }
        v.truncate(faces * 4);
    }
    let first = m.count_vertices() - 2 * m.indices().unwrap().len().div_ceil(96);
    let mut extra = 0..0;
    if let Some(bevy::mesh::VertexAttributeValues::Float32x4(c)) =
        m.attribute(Mesh::ATTRIBUTE_COLOR)
    {
        let h = c[first - 1];
        if h[3] < -1. {
            let root = (first - 1) as u32 - h[0] as u32;
            extra = root - 2 * ((-h[3] - 1.) as u32)..root;
        }
    }
    match m.indices_mut().unwrap() {
        bevy::mesh::Indices::U16(v) => compact(v, extra),
        bevy::mesh::Indices::U32(v) => compact(v, extra),
    }
}

struct ResidentNode {
    land: Option<(Entity, Handle<Mesh>)>,
    cutout: Option<(Entity, Handle<Mesh>)>,
    water: Option<(Entity, Handle<Mesh>)>,
    visible: bool,
    last_used_frame: u64,
}

impl ResidentNode {
    fn parts(&self) -> impl Iterator<Item = &(Entity, Handle<Mesh>)> {
        self.land.iter().chain(&self.cutout).chain(&self.water)
    }
    fn handle_count(&self) -> usize {
        self.parts().count()
    }
    fn despawn(self, commands: &mut Commands, meshes: &mut Assets<Mesh>) {
        for (entity, mesh) in self.parts() {
            commands.entity(*entity).despawn();
            meshes.remove(mesh);
        }
    }
    fn release_handles(self, meshes: &mut Assets<Mesh>) {
        for (_, mesh) in self.parts() {
            meshes.remove(mesh);
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize)]
pub struct LodStats {
    pub target_sections: usize,
    pub resident_sections: usize,
    pub visible_sections: usize,
    pub queued_sections: usize,
    pub generated_this_frame: usize,
    /// Main-thread scheduling and mesh installation, excluding worker execution.
    pub build_ms: f32,
    pub parent_fallbacks: usize,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LodNodeView {
    pub key: LodSectionKey,
    /// World-space AABB center of the tile (absolute block coordinates).
    pub center: Vec3,
    pub span: f32,
    pub visible: bool,
}

type TileMeshes<T = Mesh> = (Option<T>, Option<T>, Option<T>);
type PreparedTile = TileMeshes<(Mesh, Aabb, LodMesh)>;

struct TileAtlas {
    store: cache::Store,
    atlas: crate::textures::Atlas,
    cutouts: Vec<bool>,
}
impl TileAtlas {
    fn new(atlas: &crate::textures::Atlas) -> Self {
        Self {
            store: cache::Store::new(atlas),
            atlas: atlas.clone(),
            cutouts: atlas
                .tiles
                .iter()
                .map(|tile| tile.iter().any(|p| p[3] != 255))
                .collect(),
        }
    }
}

#[derive(Resource, Default)]
pub struct LodRuntime {
    world_epoch: Option<u64>,
    frame: u64,
    nodes: HashMap<LodSectionKey, ResidentNode>,
    pub coverage_ready: bool,
    pub stats: LodStats,
    last_query: Option<(i32, i32, i32)>,
    cached_selection: Option<Selection>,
    scratch_missing: Vec<LodSectionKey>,
    pending: HashMap<LodSectionKey, Task<PreparedTile>>,
    budget: usize,
    atlas: Option<Arc<TileAtlas>>,
    queue_forward: Vec3,
    scratch_visible: Vec<LodSectionKey>,
    scratch_visible_set: HashSet<LodSectionKey>,
    scratch_stale: Vec<LodSectionKey>,
    dirty: HashSet<LodSectionKey>,
}

impl LodRuntime {
    fn clear(&mut self, commands: &mut Commands, meshes: &mut Assets<Mesh>) {
        for (_, node) in self.nodes.drain() {
            node.despawn(commands, meshes);
        }
        self.coverage_ready = false;
        self.stats = LodStats::default();
        self.last_query = None;
        self.cached_selection = None;
        self.scratch_missing.clear();
        self.pending.clear();
        self.atlas = None;
        self.queue_forward = Vec3::ZERO;
        self.budget = 0;
        self.scratch_visible.clear();
        self.scratch_visible_set.clear();
        self.scratch_stale.clear();
        self.dirty.clear();
    }

    /// Sorted snapshot for C01 diagnostics and the debug overlay. HashMap
    /// iteration order is nondeterministic, so sort by tile key.
    pub fn node_views(&self) -> Vec<LodNodeView> {
        let mut views: Vec<LodNodeView> = self
            .nodes
            .iter()
            .map(|(key, node)| LodNodeView {
                key: *key,
                center: Vec3::new(
                    (key.x as f32 + 0.5) * key.span(),
                    0.0,
                    (key.z as f32 + 0.5) * key.span(),
                ),
                span: key.span(),
                visible: node.visible,
            })
            .collect();
        views.sort_by_key(|view| (view.key.level, view.key.x, view.key.z, view.key.y));
        views
    }

    /// Resident tile count per Horizon level (index = level). Sum equals
    /// `stats.resident_sections`; C01 uses it to show the LOD distribution.
    pub fn level_histogram(&self) -> Vec<usize> {
        let mut histogram = vec![0usize; SURFACE_MAX_LEVEL as usize + 1];
        for key in self.nodes.keys() {
            if let Some(slot) = histogram.get_mut(key.level as usize) {
                *slot += 1;
            }
        }
        histogram
    }

    pub fn world_epoch(&self) -> Option<u64> {
        self.world_epoch
    }

    pub(crate) fn lifecycle_owned_handles(&self) -> usize {
        self.nodes.values().map(ResidentNode::handle_count).sum()
    }

    fn release_after_world(&mut self, meshes: &mut Assets<Mesh>) {
        for (_, node) in self.nodes.drain() {
            node.release_handles(meshes);
        }
        self.world_epoch = None;
        self.coverage_ready = false;
        self.stats = LodStats::default();
        self.last_query = None;
        self.cached_selection = None;
        self.scratch_missing.clear();
        self.pending.clear();
        self.atlas = None;
        self.queue_forward = Vec3::ZERO;
        self.budget = 0;
        self.scratch_visible.clear();
        self.scratch_visible_set.clear();
        self.scratch_stale.clear();
        self.dirty.clear();
    }
}

fn cleanup_lod_runtime(mut runtime: ResMut<LodRuntime>, mut meshes: ResMut<Assets<Mesh>>) {
    runtime.release_after_world(&mut meshes);
}

#[derive(Default)]
struct Selection {
    demand: Option<Demand>,
    applied_feedback: bool,
    gpu_refined: bool,
    extra_limit: Option<usize>,
    coverage: HashMap<LodSectionKey, RootCoverage>,
    roots: Vec<LodSectionKey>,
    active: HashSet<LodSectionKey>,
    split: HashSet<LodSectionKey>,
    targets: HashSet<LodSectionKey>,
    /// Nodes whose footprint overlaps the player's loaded exact-chunk region.
    /// These must NEVER be rendered as coarse fallback slabs over exact chunks.
    overlaps_exact: HashSet<LodSectionKey>,
    /// Horizon squared integer distance (`reach`) for nearest-first scheduling.
    reach: HashMap<LodSectionKey, i64>,
}

#[derive(Default)]
struct RootCoverage {
    visible: Vec<LodSectionKey>,
    fallbacks: usize,
    complete: bool,
    valid: bool,
}

impl Selection {
    // Each root has independent sibling fallback decisions. Only keys (not
    // entities, transforms or camera visibility) survive between batches.
    fn invalidate_root(&mut self, key: LodSectionKey) {
        let width = 1_i32 << (SURFACE_MAX_LEVEL - key.level);
        let root = LodSectionKey {
            level: SURFACE_MAX_LEVEL,
            x: key.x.div_euclid(width),
            z: key.z.div_euclid(width),
            y: key.y,
        };
        if let Some(entry) = self.coverage.get_mut(&root) {
            entry.valid = false;
        }
    }

    fn resolve_batch(
        &mut self,
        resident: &HashMap<LodSectionKey, ResidentNode>,
        visible: &mut Vec<LodSectionKey>,
    ) -> (bool, usize) {
        let mut cache = std::mem::take(&mut self.coverage);
        let mut complete = true;
        let mut fallbacks = 0;
        visible.clear();
        for &root in &self.roots {
            let entry = cache.entry(root).or_default();
            if !entry.valid {
                entry.visible.clear();
                entry.fallbacks = 0;
                entry.complete = resolve_visible(
                    root,
                    self,
                    resident,
                    &mut entry.visible,
                    &mut entry.fallbacks,
                );
                entry.valid = true;
            }
            complete &= entry.complete;
            fallbacks += entry.fallbacks;
            visible.extend_from_slice(&entry.visible);
        }
        self.coverage = cache;
        (complete, fallbacks)
    }
}

fn select_horizon_node(
    key: LodSectionKey,
    camera: [i64; 2],
    detail_blocks: i64,
    exact_radius: i64,
    range: i64,
    selection: &mut Selection,
) {
    let size = (TILE_COLUMNS as i64) << key.level;
    let ox = i64::from(key.x) * size;
    let oz = i64::from(key.z) * size;
    let dx = horizon_gap(camera[0], ox, size);
    let dz = horizon_gap(camera[1], oz, size);
    let reach = dx * dx + dz * dz;
    if reach > range * range {
        return;
    }

    // Complete tiles strictly inside the loaded exact-chunk square are omitted.
    if exact_radius > 0
        && ox >= camera[0] - exact_radius
        && ox + size <= camera[0] + exact_radius
        && oz >= camera[1] - exact_radius
        && oz + size <= camera[1] + exact_radius
    {
        return;
    }

    let overlaps_exact = exact_radius > 0
        && ox < camera[0] + exact_radius
        && ox + size > camera[0] - exact_radius
        && oz < camera[1] + exact_radius
        && oz + size > camera[1] - exact_radius;
    if overlaps_exact {
        selection.overlaps_exact.insert(key);
    }

    selection.active.insert(key);
    selection.reach.insert(key, reach);

    let threshold = (detail_blocks + 16).max(size * HORIZON_SPLIT_MULTIPLIER);
    let baseline = reach < threshold * threshold;
    if key.level > SURFACE_MIN_LEVEL
        // The square's corners extend beyond the radial near band. Keep
        // their exact boundary invariant even when turning away from it.
        && (if overlaps_exact { baseline } else {
            selection.demand.map_or(baseline, |d| d.refine(key, reach, baseline))
        })
    {
        selection.split.insert(key);
        for child in key.children_2d() {
            select_horizon_node(child, camera, detail_blocks, exact_radius, range, selection);
        }
    } else {
        selection.targets.insert(key);
    }
}

#[cfg(test)]
fn build_selection(player: Vec2, detail_chunks: i32, exact_radius: f32) -> Selection {
    plan_view(player, detail_chunks, exact_radius, None)
}

fn plan_view(
    player: Vec2,
    detail_chunks: i32,
    exact_radius: f32,
    demand: Option<Demand>,
) -> Selection {
    let mut selection = Selection {
        demand,
        ..default()
    };
    // A view usually selects 4k leaves and ~1.4k ancestors. Capacity
    // hints only: a different split policy or view can grow freely.
    selection.active.reserve(6000);
    selection.reach.reserve(6000);
    selection.split.reserve(1600);
    selection.targets.reserve(4500);
    selection.overlaps_exact.reserve(256);
    selection.roots.reserve(256);
    let camera = [player.x.floor() as i64, player.y.floor() as i64];
    let range = i64::from(HORIZON_DISTANCE_CHUNKS) * TILE_COLUMNS as i64;
    let detail_blocks = i64::from(detail_chunks.max(0)) * TILE_COLUMNS as i64;
    let exact_radius_i = exact_radius.max(0.0).floor() as i64;

    let root_level = SURFACE_MAX_LEVEL;
    let root_size = (TILE_COLUMNS as i64) << root_level;
    let min_x = (camera[0] - range).div_euclid(root_size) as i32;
    let max_x = (camera[0] + range).div_euclid(root_size) as i32;
    let min_z = (camera[1] - range).div_euclid(root_size) as i32;
    let max_z = (camera[1] + range).div_euclid(root_size) as i32;

    for z in min_z..=max_z {
        for x in min_x..=max_x {
            let root = LodSectionKey {
                level: root_level,
                x,
                y: 0,
                z,
            };
            let before = selection.active.len();
            select_horizon_node(
                root,
                camera,
                detail_blocks,
                exact_radius_i,
                range,
                &mut selection,
            );
            if selection.active.len() != before {
                selection.roots.push(root);
            }
        }
    }
    selection
}

/// Resolves a selected subtree atomically. Children are only shown when all
/// required siblings have a GPU-ready mesh; otherwise the ready parent stays
/// visible and covers the complete area.
fn resolve_visible(
    key: LodSectionKey,
    selection: &Selection,
    resident: &HashMap<LodSectionKey, ResidentNode>,
    visible: &mut Vec<LodSectionKey>,
    fallbacks: &mut usize,
) -> bool {
    if !selection.active.contains(&key) {
        return true;
    }
    if !selection.split.contains(&key) {
        if resident.contains_key(&key) {
            visible.push(key);
            return true;
        }
        return false;
    }

    let start = visible.len();
    let mut children_ready = true;
    for child in key.children_2d() {
        children_ready &= resolve_visible(child, selection, resident, visible, fallbacks);
    }
    if children_ready {
        return true;
    }
    // Never fall back to a coarse parent slab that covers the player's exact voxel chunks;
    // keep whichever non-overlapping refined children are already ready instead.
    if selection.overlaps_exact.contains(&key) {
        return false;
    }
    if resident.contains_key(&key) {
        visible.truncate(start);
        visible.push(key);
        *fallbacks += 1;
        true
    } else {
        false
    }
}

#[inline]
fn hash_u32(x: i32, z: i32, salt: u32) -> u32 {
    let mut h = (x as u32).wrapping_mul(374_761_393) ^ (z as u32).wrapping_mul(668_265_263) ^ salt;
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    h ^ (h >> 16)
}

#[inline]
fn column_grain(cx: i32, cz: i32) -> f32 {
    let bucket = (hash_u32(cx, cz, 0xA1B2_C3D4) & 3) as i32;
    0.94 + bucket as f32 * 0.04
}

#[inline]
fn colors_mergeable(a: [f32; 4], b: [f32; 4]) -> bool {
    (a[0] - b[0]).abs() < 0.008 && (a[1] - b[1]).abs() < 0.008 && (a[2] - b[2]).abs() < 0.008
}

#[inline]
fn lerp_rgb(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

#[inline]
fn push_quad(
    positions: &mut Vec<[f32; 3]>,
    normals: &mut Vec<[f32; 3]>,
    colors: &mut Vec<[f32; 4]>,
    indices: &mut Vec<u32>,
    v0: [f32; 3],
    v1: [f32; 3],
    v2: [f32; 3],
    v3: [f32; 3],
    normal: [f32; 3],
    color: [f32; 4],
) {
    let base = positions.len() as u32;
    positions.extend_from_slice(&[v0, v1, v2, v3]);
    normals.extend_from_slice(&[normal; 4]);
    colors.extend_from_slice(&[color; 4]);
    indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
}

// Aggregate trees into groves at coarse levels. Never raise the terrain
// column: a grove must not generate a cliff or change shoreline occlusion.
fn grove_cover(x: i32, z: i32, stride: f32, density: f32, seed: u32) -> f32 {
    let area = stride.min(8.0).powi(2);
    let probability = 1.0 - (-density * area).exp();
    let r = (hash_u32(x, z, seed) & 65535) as f32 / 65536.0;
    if r < probability {
        0.74 + 0.26 * r / probability
    } else {
        0.0
    }
}

// The first four levels retain atlas detail. Distant tiles use the corresponding
// linear mip averages and never allocate UV buffers.
fn tile_uv(atlas: &crate::textures::Atlas, block: u8, face: usize) -> [[f32; 2]; 4] {
    let [u0, v0, u1, v1] = atlas
        .uv_rect_material(catalog::face_material(block, face))
        .unwrap_or_else(|| atlas.uv_rect(catalog::FALLBACK_TILE));
    [[u0, v0], [u0, v1], [u1, v1], [u1, v0]]
}

// Position triples include the meshlet bounds read by compute. Neither these
// nor the atlas coordinates may be quantized. HDR tint needs floating point.
fn pack_attributes(mesh: &mut Mesh) {
    mesh.compress_normals().expect("terrain normals");
    mesh.quantize_colors(bevy::mesh::AttributeQuantization::Float16)
        .expect("terrain colors");
}

fn finish_mesh(
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    colors: Vec<[f32; 4]>,
    indices: Vec<u32>,
) -> Option<Mesh> {
    if indices.is_empty() {
        return None;
    }
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    );
    mesh.insert_indices(world::terrain_indices(positions.len(), indices));
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
    mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, colors);
    Some(mesh)
}

// Filter only the distant terrain. The four columns touching a corner
// share a target height, so a riser and its two caps cannot pull apart.
// Limit displacement at cliffs and leave shorelines and nearby voxels alone.
#[derive(Clone, Copy, Default)]
struct Terrace {
    target: f32,
    amount: f32,
}
impl Terrace {
    fn from_columns(h: [f32; 4], stride: f32) -> Self {
        let low = h.into_iter().fold(f32::INFINITY, f32::min);
        if low < 51. {
            return Self::default();
        }
        let target = (h[0] + h[1] + h[2] + h[3]) * 0.25;
        let amount = crate::planet_scale::smoothstep(51., 79., low)
            * if stride <= 1. {
                0.86
            } else if stride <= 2. {
                0.90
            } else {
                0.93
            };
        Self { target, amount }
    }
    fn project(self, y: f32, stride: f32) -> f32 {
        y + self.amount * (self.target - y).clamp(-1.25 * stride, 1.25 * stride)
    }
}

// A projected forest cell has real silhouette even on the very first coarse
// cover. Four triangles per tuft, sharing the existing curved grid draw.
// Sample the actual triangulated ground, including its optional central peak.
#[derive(Clone, Copy, Default)]
struct Forest {
    color: [f32; 3],
    density: f32,
    seed: u32,
}

impl Forest {
    fn count(self, step: f32) -> usize {
        if self.density <= 0. {
            return 0;
        }
        (self.density * step * step * 0.26).clamp(1., if step >= 64. { 9. } else { 5. }) as usize
    }
}
// Store opposite corners and endpoint tints. Each placeholder face
// references both extrema even across meshlet boundaries. Ascending IDs
// describe a crown, descending IDs a box with an optional underside.
fn shape_faces(faces: &mut Vec<u32>, id: u32, n: usize) {
    let (a, b) = if n == 2 { (id, id + 1) } else { (id + 1, id) };
    for _ in 0..n {
        faces.extend([a, a, b, a, b, b]);
    }
}
fn crowns(
    gpu: bool,
    forest: Forest,
    step: f32,
    corners: [usize; 4],
    middle: Option<usize>,
    pos: &mut Vec<[f32; 3]>,
    normals: &mut Vec<[f32; 3]>,
    tint: &mut Vec<[f32; 4]>,
    faces: &mut Vec<u32>,
) {
    if forest.density <= 0. {
        return;
    }
    let [a, b, c, d] = corners.map(|i| Vec3::from(pos[i]));
    let ac = (a.y - c.y).abs() < (b.y - d.y).abs();
    let center = middle.map_or_else(
        || if ac { (a + c) * 0.5 } else { (b + d) * 0.5 },
        |i| Vec3::from(pos[i]),
    );
    let count = forest.count(step);
    for i in 0..count {
        let bits = hash_u32(i as i32, 19, forest.seed);
        let f = |n: u32| ((bits >> n) & 255) as f32 / 255.;
        let u = (f(0) - 0.5) * 0.82;
        let v = (f(8) - 0.5) * 0.82;
        let (p, q, t) = if u.abs() > v.abs() {
            if u > 0. { (d, c, v) } else { (a, b, v) }
        } else if v > 0. {
            (b, c, u)
        } else {
            (a, d, u)
        };
        let r = u.abs().max(v.abs());
        let ground = center * (1. - 2. * r) + p * (r - t) + q * (r + t);
        let radius = (0.095 * step).min(5.) * (0.74 + 0.48 * f(16));
        let height = 4. + 5. * f(24);
        let start = pos.len() as u32;
        let variation = 0.68 + f(16) * 0.35;
        if gpu {
            let [r, g, b] = forest.color.map(|ch| ch * variation);
            pos.extend([
                (ground - Vec3::new(radius, 1., radius)).to_array(),
                (ground + Vec3::new(radius, height, radius)).to_array(),
            ]);
            normals.extend([[0., 1., 0.]; 2]);
            tint.extend([
                [r * 0.34, g * 0.34, b * 0.34, 1.],
                [r * 1.02, g * 1.02, b * 1.02, 1.],
            ]);
            shape_faces(faces, start, 2);
            continue;
        }
        for [x, y, z] in [
            [-1., 0., -1.],
            [-1., 0., 1.],
            [1., 0., 1.],
            [1., 0., -1.],
            [0., 1., 0.],
        ] {
            pos.push(
                (ground + Vec3::new(x * radius, y * (height + 1.) - 1., z * radius)).to_array(),
            );
            normals.push(Vec3::new(x, 0.65 + y, z).normalize().to_array());
            let [red, green, blue] = forest.color.map(|ch| ch * variation * (0.34 + 0.68 * y));
            tint.push([red, green, blue, 1.]);
        }
        faces.extend([0, 1, 4, 1, 2, 4, 2, 3, 4, 3, 0, 4].map(|j| start + j));
    }
}

// Beyond the voxel rings a single sample spans 8–64 blocks. Reconstruct
// shared vertices from four surrounding columns, including the tile halo.
// Equal-level neighbours evaluate exactly the same taps in the same order.
fn distant_surface(
    key: LodSectionKey,
    heights: &[f32],
    colors: &[[f32; 4]],
    depths: &[u8],
    sea: f32,
    lava: bool,
    forest: &[Forest],
    landmarks: &[outer::Landmark],
    gpu: bool,
    pages: Option<pages::Pages>,
) -> (Option<Mesh>, Option<Mesh>) {
    const N: usize = TILE_COLUMNS + 1;
    const PITCH: usize = N + 1;
    let step = key.cell_size();
    let (ox, oz) = key.origin_blocks();
    let mut pos = Vec::with_capacity(N * N + 4 * N);
    let mut normals = Vec::with_capacity(pos.capacity());
    let mut tint = Vec::with_capacity(pos.capacity());
    let mut faces = Vec::with_capacity(6 * (N * N + 4 * N));
    let mut water = Vec::with_capacity(N * N);
    let mut water_colors = Vec::with_capacity(N * N);
    let mut wet_faces = Vec::new();
    let has_water = depths.iter().any(|&d| d > 0);
    for z in 0..N {
        for x in 0..N {
            let i = z * PITCH + x;
            let taps = [i, i + 1, i + PITCH, i + PITCH + 1];
            let [a, b, c, d] = taps.map(|j| heights[j]);
            let h = (a + b + c + d) * 0.25;
            let normal = Vec3::new(a + c - b - d, 2. * step, a + b - c - d).normalize();
            let color: [f32; 4] =
                std::array::from_fn(|k| taps.iter().map(|&j| colors[j][k]).sum::<f32>() * 0.25);
            let wx = ox as f32 + x as f32 * step;
            let wz = oz as f32 + z as f32 * step;
            pos.push([wx, h, wz]);
            normals.push(normal.to_array());
            tint.push(color);
            water.push([wx, sea, wz]);
            let depth = world::water_vertex_depth(&depths[i..], PITCH) / 15.;
            water_colors.push(if lava {
                [0.92, 0.26, 0.03, 1.]
            } else {
                [1., 1., 1., depth]
            });
        }
    }
    // Preserve the actual column at a ridge, shoreline or material boundary.
    // Append centres after the shared grid so neighbours keep identical edges.
    // Water stays planar and uses only the original grid indices.
    for z in 1..N {
        for x in 1..N {
            let i = z * PITCH + x;
            let j = (z * N + x) as u32;
            let [nw, sw, se, ne] = [j - N as u32 - 1, j - 1, j, j - N as u32];
            let delta = |p: u32, q: u32| (pos[p as usize][1] - pos[q as usize][1]).abs();
            let tris = if delta(nw, se) < delta(sw, ne) {
                [nw, sw, se, nw, se, ne]
            } else {
                [nw, sw, ne, ne, sw, se]
            };
            let corners = [nw, sw, se, ne].map(|v| v as usize);
            let mean = corners.iter().map(|&v| pos[v][1]).sum::<f32>() * 0.25;
            let residual = heights[i] - mean;
            let shore = has_water
                && corners
                    .iter()
                    .any(|&v| (pos[v][1] < sea) != (heights[i] < sea));
            let contrast = (0..3).any(|k| {
                let avg = corners.iter().map(|&v| tint[v][k]).sum::<f32>() * 0.25;
                (colors[i][k] - avg).abs() > 0.055
            });
            let mut middle = None;
            let grove = forest.get(i).copied().unwrap_or_default();
            if shore || residual.abs() > step * 0.065 || contrast || grove.density > 0. {
                middle = Some(pos.len());
                let center = pos.len() as u32;
                let height = if shore {
                    heights[i]
                } else {
                    mean + residual * 0.96
                };
                pos.push([
                    ox as f32 + (x as f32 - 0.5) * step,
                    height,
                    oz as f32 + (z as f32 - 0.5) * step,
                ]);
                normals.push(
                    Vec3::new(
                        heights[i - 1] - heights[i + 1],
                        2. * step,
                        heights[i - PITCH] - heights[i + PITCH],
                    )
                    .normalize()
                    .to_array(),
                );
                let mut color = colors[i];
                let relief = (1. + 0.34 * residual / step).clamp(0.65, 1.09);
                for c in &mut color[..3] {
                    *c *= relief;
                }
                tint.push(color);
                faces.extend([
                    nw, sw, center, sw, se, center, se, ne, center, ne, nw, center,
                ]);
            } else {
                faces.extend(tris);
            }
            if grove.density > 0. && corners.iter().all(|&j| pos[j][1] > sea) {
                crowns(
                    gpu,
                    grove,
                    step,
                    corners,
                    middle,
                    &mut pos,
                    &mut normals,
                    &mut tint,
                    &mut faces,
                );
            }
            if has_water && (heights[i] < sea || corners.iter().any(|&v| pos[v][1] < sea)) {
                wet_faces.extend(tris);
            }
        }
    }
    // GRID_TAG requires ordered triangle pairs. Each pair introduces
    // exactly one vertex beyond the first triangle, including these skirts.
    // Close T-junctions against a coarser ring without extruding every cell.
    for edge in 0..4 {
        let start = pos.len() as u32;
        for k in 0..N {
            let i = match edge {
                0 => k,
                1 => k * N + N - 1,
                2 => N * N - 1 - k,
                _ => (N - 1 - k) * N,
            };
            let [x, h, z] = pos[i];
            pos.push([x, (h - 2. * step).max(-28.), z]);
            normals.push(normals[i]);
            tint.push(tint[i]);
            if k > 0 {
                let prev = match edge {
                    0 => i - 1,
                    1 => i - N,
                    2 => i + 1,
                    _ => i + N,
                } as u32;
                let a = i as u32;
                let b = start + k as u32;
                faces.extend([prev, a, b, prev, b, b - 1]);
            }
        }
    }
    for landmark in landmarks {
        landmark.append(gpu, &mut pos, &mut normals, &mut tint, &mut faces);
    }
    if let Some(p) = pages {
        p.append(
            key.level,
            colors,
            &mut pos,
            &mut normals,
            &mut tint,
            &mut faces,
        );
    }
    (
        finish_mesh(pos, normals, tint, faces),
        finish_mesh(water, vec![[0., 1., 0.]; N * N], water_colors, wet_faces),
    )
}

/// Builds dual-bucket Horizon `16×16` voxel-column meshes:
/// - `land`: crisp flat-shaded terrain + forest canopies + alpine snow/rock +
///   earthy brown/granite vertical cliff walls + perimeter skirts.
/// - `water`: greedy-merged reflective ocean/lake surface with shallow
///   turquoise-aqua coastal reefs transitioning to deep sapphire ocean.
#[cfg(test)]
pub(crate) fn build_horizon_tile_meshes(
    world: &World,
    atlas: &crate::textures::Atlas,
    key: LodSectionKey,
) -> (Option<Mesh>, Option<Mesh>) {
    let (land, _, water) = mesh_tile(&world.g, &world.surfaces.snapshot(), atlas, key, None);
    (land, water)
}

#[derive(Default)]
struct LandQuads {
    pos: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    colors: Vec<[f32; 4]>,
    indices: Vec<u32>,
    uvs: Vec<[f32; 2]>,
}

impl LandQuads {
    // tile_uv starts at the upper left of an exact 16x16 atlas cell.
    // Classify by actual alpha, including roofs and edited foliage spans.
    // Compact opaque faces in place without changing either triangle diagonal.
    fn take_cutouts(&mut self, mask: &[bool]) -> Self {
        let mut foliage = Self::default();
        debug_assert_eq!(self.uvs.len(), self.pos.len());
        debug_assert_eq!(self.indices.len() * 2, self.pos.len() * 3);
        let mut solid = 0;
        for face in 0..self.pos.len() / 4 {
            let v = face * 4;
            let i = face * 6;
            let [u, t] = self.uvs[v];
            let cell = (t * 16.) as usize * 16 + (u * 16.) as usize;
            if mask.get(cell).copied().unwrap_or(true) {
                let base = foliage.pos.len() as u32;
                foliage.pos.extend_from_slice(&self.pos[v..v + 4]);
                foliage.normals.extend_from_slice(&self.normals[v..v + 4]);
                foliage.colors.extend_from_slice(&self.colors[v..v + 4]);
                foliage.uvs.extend_from_slice(&self.uvs[v..v + 4]);
                foliage
                    .indices
                    .extend(self.indices[i..i + 6].iter().map(|&n| n - v as u32 + base));
            } else {
                if solid != face {
                    let base = solid * 4;
                    self.pos.copy_within(v..v + 4, base);
                    self.normals.copy_within(v..v + 4, base);
                    self.colors.copy_within(v..v + 4, base);
                    self.uvs.copy_within(v..v + 4, base);
                    for k in 0..6 {
                        self.indices[solid * 6 + k] = self.indices[i + k] - (v - base) as u32;
                    }
                }
                solid += 1;
            }
        }
        self.pos.truncate(solid * 4);
        self.normals.truncate(solid * 4);
        self.colors.truncate(solid * 4);
        self.uvs.truncate(solid * 4);
        self.indices.truncate(solid * 6);
        foliage
    }

    fn finish(self) -> Option<Mesh> {
        let mut mesh = finish_mesh(self.pos, self.normals, self.colors, self.indices)?;
        if !self.uvs.is_empty() {
            mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, self.uvs);
        }
        Some(mesh)
    }
}

// Cache spatially clustered indices and appended bounds as well as
// positions. Flat bounds are unchanged by appending their own extrema.
fn indexed_tile(
    g: &world::WorldGen,
    s: &world::lod_cache::SurfaceSnapshot,
    atlas: &TileAtlas,
    k: LodSectionKey,
) -> TileMeshes {
    let mut parts = mesh_tile(g, s, &atlas.atlas, k, Some(&atlas.cutouts));
    for (i, m) in [&mut parts.0, &mut parts.1, &mut parts.2]
        .into_iter()
        .enumerate()
    {
        if let Some(mesh) = m {
            if k.level <= VOXEL_LEVEL {
                crate::mesh_shader::meshlet::prepare(mesh, i != 2);
            } else {
                prepare_grid(mesh);
            }
        }
    }
    parts
}

fn mesh_tile(
    g: &world::WorldGen,
    surfaces: &world::lod_cache::SurfaceSnapshot,
    atlas: &crate::textures::Atlas,
    key: LodSectionKey,
    cutouts: Option<&[bool]>,
) -> TileMeshes {
    let cols = TILE_COLUMNS;
    let grid = cols + 2; // 18x18: 16x16 interior + 1-column neighbor halo
    let stride = key.cell_size();
    let span = key.span();
    let origin_x = key.x as f32 * span;
    let origin_z = key.z as f32 * span;
    let sea_y = g.sea() as f32;
    let biome = g.biome;
    let has_water_level = !biome.dry || biome.lava;
    let tile_col_x0 = key.x * cols as i32;
    let tile_col_z0 = key.z * cols as i32;

    let mut land_h = vec![0.0f32; grid * grid];
    let mut land_col = vec![[1.0f32; 4]; grid * grid];
    let mut groves = Vec::new();
    let mut forest = if key.level > VOXEL_LEVEL {
        vec![Forest::default(); grid * grid]
    } else {
        Vec::new()
    };
    let mut is_water = vec![false; grid * grid];
    let mut water_depth = vec![0u8; grid * grid];

    // Cache each tile's linear averages once, not once per column.
    let mut palette = std::collections::HashMap::new();
    let mut albedo = |block, face| {
        let id = catalog::face_material(block, face);
        *palette
            .entry(id)
            .or_insert_with(|| world::far_material_avg(atlas, id))
    };
    let mut side = vec![[0.0; 3]; grid * grid];
    let textured = key.level <= ATLAS_LEVEL;
    let voxel = key.level <= VOXEL_LEVEL;
    let mut blocks = [ids::AIR; (TILE_COLUMNS + 2) * (TILE_COLUMNS + 2)];
    let mut trees = Vec::new();
    let mut spans = Vec::new();
    // Preserve the halo for culling generated island walls on both sides
    // of a tile seam without re-evaluating terrain for each of four faces.
    let mut shelves = if voxel && biome.key == "alien" {
        vec![world::lod_cache::Layer::default(); grid * grid]
    } else {
        Vec::new()
    };
    for gz in 0..grid {
        let cz = gz as i32 - 1;
        let wz = (origin_z + (cz as f32 + 0.5) * stride).floor();
        for gx in 0..grid {
            let cx = gx as i32 - 1;
            let wx = (origin_x + (cx as f32 + 0.5) * stride).floor();
            let (view_x, view_z) = (wx as i32, wz as i32);
            let (sx, sz, _) = crate::cube::cell(view_x, view_z);
            let known = surfaces.get(sx, sz, key.level).or_else(|| {
                if (sx, sz) == (view_x, view_z) {
                    None
                } else {
                    surfaces.get(view_x, view_z, key.level)
                }
            });
            let (wx, wz) = (sx as f32, sz as f32);
            let (h, sub) = if let Some(sample) = known {
                if sample.upper != ids::AIR
                    && (0..cols as i32).contains(&cx)
                    && (0..cols as i32).contains(&cz)
                {
                    spans.extend(sample.layers().map(|r| (cx, cz, r)));
                }
                if sample.block == ids::WATER && sample.h as f32 == sea_y {
                    // Preserve the optical depth of the underlying sea bed.
                    let bed = g.height_at(wx, wz);
                    (bed.min(g.sea() - 1), None)
                } else {
                    (i32::from(sample.h), None)
                }
            } else if !shelves.is_empty() {
                let ground = g.column(wx, wz);
                if let Some((base, top)) = g.island_span(wx, wz, ground.0) {
                    let shelf = world::lod_cache::Layer {
                        upper: ids::ALIEN,
                        bottom: base as u16,
                        top: top as u16,
                    };
                    shelves[gz * grid + gx] = shelf;
                    if (0..cols as i32).contains(&cx) && (0..cols as i32).contains(&cz) {
                        spans.push((cx, cz, shelf));
                    }
                }
                ground
            } else {
                g.skyward_column(wx, wz)
            };
            let idx = gz * grid + gx;
            if has_water_level && h < g.sea() && known.is_none_or(|s| s.block == ids::WATER) {
                is_water[idx] = true;
                let depth = sea_y - h as f32;
                if !voxel {
                    let bed = albedo(g.surface_block(h, sub.map(|s| s.0)), 2);
                    land_col[idx] = [bed[0], bed[1], bed[2], 0.75];
                }
                water_depth[idx] = depth.min(15.0) as u8;
                land_h[idx] = h as f32 + 0.99;
                continue;
            }
            let block = known.map_or_else(|| g.surface_block(h, sub.map(|s| s.0)), |s| s.block);
            blocks[idx] = block;
            let mut rgb = if textured { [1.0; 3] } else { albedo(block, 2) };
            let pigment = world::ecology::landscape_tint(block, wx as i32, h, wz as i32);
            for k in 0..3 {
                rgb[k] *= pigment[k];
            }
            if !textured && voxel {
                side[idx] = albedo(block, 0);
            }
            let grain = column_grain(tile_col_x0 + cx, tile_col_z0 + cz);
            land_col[idx] = [rgb[0], rgb[1], rgb[2], grain];
            land_h[idx] = h as f32 + 0.99;

            if known.is_some() {
                continue;
            }
            if stride <= 2. {
                // Use the voxel generator's tree anchors, including the halo
                // for continuous contact shade at tile edges.
                // For a two-block sample retain one real anchor from the
                // footprint instead of silently discarding three of four trees.
                let n = stride as i32;
                'anchor: for dz in 0..n {
                    for dx in 0..n {
                        let (x, z, _) = crate::cube::cell(view_x - dx, view_z - dz);
                        let anchor = if dx == 0 && dz == 0 {
                            g.tree_sample(x, z, sub.map_or(1., |s| s.1), Some((h, block)))
                                .map(|(ground, trunk, _)| (ground, trunk, block))
                        } else {
                            g.canopy_at(x, z)
                        };
                        if let Some((ground, trunk, soil)) = anchor {
                            trees.push((
                                gx,
                                gz,
                                (view_x - dx) as f32 + 0.5,
                                (view_z - dz) as f32 + 0.5,
                                ground.min(h) as f32 + 0.99,
                                trunk as f32,
                                soil,
                            ));
                            break 'anchor;
                        }
                    }
                }
            } else if biome.trees > 0.0 && h > g.sea() {
                let density = g.tree_probability(sub.map_or(1.0, |s| s.1));
                let shade = grove_cover(wx as i32, wz as i32, stride, density, g.seed);
                if shade > 0.0 {
                    let leaves = if biome.mushroom {
                        ids::MUSH_CAP
                    } else {
                        world::ecology::timber(block).1
                    };
                    let mut foliage = if textured { [1.; 3] } else { albedo(leaves, 2) };
                    let leaf = world::ecology::landscape_tint(leaves, wx as i32, h, wz as i32);
                    for k in 0..3 {
                        foliage[k] *= leaf[k];
                    }
                    if !voxel {
                        forest[idx] = Forest {
                            color: foliage,
                            density,
                            seed: hash_u32(view_x, view_z, g.seed),
                        };
                    }
                    let ground = lerp_rgb(rgb, foliage, if !voxel { 0.62 } else { 0.24 });
                    land_col[idx] = [ground[0] * 0.64, ground[1] * 0.68, ground[2] * 0.67, grain];
                    if voxel && (1..=cols).contains(&gx) && (1..=cols).contains(&gz) {
                        // Split broad crowns into two offset clumps along a seeded
                        // diagonal. Use the same mesh and material as the parent.
                        if stride >= 8. {
                            let bits = hash_u32(wx as i32, wz as i32, g.seed ^ 0x35c1);
                            let dx = 0.21 * stride;
                            let dz = if bits & 1 == 0 { dx } else { -dx };
                            groves.push((wx - dx, wz - dz, land_h[idx], shade, foliage, leaves));
                            groves.push((
                                wx + dx,
                                wz + dz,
                                land_h[idx],
                                shade * 0.88,
                                foliage,
                                leaves,
                            ));
                        } else {
                            groves.push((wx, wz, land_h[idx], shade, foliage, leaves));
                        }
                    }
                }
            }
        }
    }
    if !voxel {
        let mut pages = cutouts.is_some().then(pages::Pages::default);
        let landmarks = outer::apply(
            key,
            surfaces,
            g.sea(),
            &mut land_h,
            &mut land_col,
            &mut water_depth,
            &mut forest,
            pages.as_mut(),
            albedo,
        );
        let (land, water) = distant_surface(
            key,
            &land_h,
            &land_col,
            &water_depth,
            sea_y + world::WATER_HEIGHT - 0.01,
            biome.lava,
            &forest,
            &landmarks,
            cutouts.is_some(),
            pages,
        );
        return (land, None, water);
    }
    for &(gx, gz, ..) in &trees {
        for z in gz.saturating_sub(1)..=(gz + 1).min(grid - 1) {
            for x in gx.saturating_sub(1)..=(gx + 1).min(grid - 1) {
                let shade = &mut land_col[z * grid + x][3];
                *shade = shade.min(0.54 + 0.14 * (gx.abs_diff(x) + gz.abs_diff(z)) as f32);
            }
        }
    }
    let mut uvs = Vec::new();

    // ---- Bucket 1: Crisp flat-shaded Land Mesh ----
    let mut l_pos = Vec::with_capacity(cols * cols * 6);
    let mut l_nrm = Vec::with_capacity(cols * cols * 6);
    let mut l_col = Vec::with_capacity(cols * cols * 6);
    let mut l_idx = Vec::with_capacity(cols * cols * 9);

    let h_at = |gx: usize, gz: usize| land_h[gz * grid + gx];

    let w_at = |gx: usize, gz: usize| is_water[gz * grid + gx];

    let mut slopes = [world::Hillside::default(); (TILE_COLUMNS + 2) * (TILE_COLUMNS + 2)];
    let highlands = matches!(biome.key, "lush" | "volcanic");
    if highlands {
        for gz in 1..=cols {
            for gx in 1..=cols {
                let h = h_at(gx, gz) - 0.99;
                if h < (data::SEA + 3) as f32 || !world::upland_surface(blocks[gz * grid + gx]) {
                    continue;
                }
                let i = gz * grid + gx;
                slopes[i] = world::Hillside::from_grid(h, stride, &land_h, i, grid);
                slopes[i].snow_margin(&blocks, i, grid);
                for channel in &mut land_col[i][..3] {
                    *channel *= slopes[i].tint();
                }
            }
        }
    }
    let c_at = |gx: usize, gz: usize| land_col[gz * grid + gx];
    let hillside = |idx: usize, face| slopes[idx].normal(face);
    let foothill = data::SEA as f32 + 6.;
    let filter = stride >= 4. || (highlands && land_h.iter().any(|&y| y > foothill));
    const CORNERS: usize = TILE_COLUMNS + 1;
    let mut corners = [Terrace::default(); CORNERS * CORNERS];
    let mut lighting = [[0., 1., 0.]; CORNERS * CORNERS];
    if filter {
        for z in 0..=cols {
            for x in 0..=cols {
                let taps = [
                    h_at(x, z),
                    h_at(x + 1, z),
                    h_at(x, z + 1),
                    h_at(x + 1, z + 1),
                ];
                // A shared normal at every projected corner avoids a lighting
                // discontinuity the size of an entire 4/8/16 block sample.
                if stride >= 4. {
                    let [a, b, c, d] = taps.map(|v| v.max(sea_y));
                    lighting[z * CORNERS + x] =
                        Vec3::new(a + c - b - d, 2. * stride, a + b - c - d)
                            .normalize()
                            .to_array();
                }
                corners[z * CORNERS + x] = if stride >= 4. && taps.iter().all(|h| *h >= sea_y + 0.9)
                {
                    Terrace {
                        target: taps.iter().sum::<f32>() * 0.25,
                        amount: if stride >= 8. { 0.93 } else { 0.84 },
                    }
                } else {
                    let mut corner = Terrace::from_columns(taps, stride);
                    // Gradually converge shallow grass ledges in the proxy.
                    // All four columns must agree, including across tile edges.
                    let i = z * grid + x;
                    if highlands
                        && [i, i + 1, i + grid, i + grid + 1]
                            .iter()
                            .all(|&j| world::ecology::turf(blocks[j]))
                    {
                        let low = taps.into_iter().fold(f32::INFINITY, f32::min);
                        let relief = taps.into_iter().fold(f32::NEG_INFINITY, f32::max) - low;
                        if low > foothill && relief <= 2. * stride {
                            corner.target = taps.iter().sum::<f32>() * 0.25;
                            corner.amount = corner
                                .amount
                                .max(0.66 * crate::planet_scale::smoothstep(foothill, 56., low));
                        }
                    }
                    corner
                };
            }
        }
    }
    let land_point = |x: usize, y: f32, z: usize| {
        let h = if filter {
            corners[z * CORNERS + x].project(y, stride)
        } else {
            y
        };
        [
            origin_x + x as f32 * stride,
            h,
            origin_z + z as f32 * stride,
        ]
    };
    // 1D greedy-merged top faces on non-water columns
    for cz in 0..cols {
        let gz = cz + 1;

        let mut cx = 0;
        while cx < cols {
            let gx = cx + 1;
            if w_at(gx, gz) {
                cx += 1;
                continue;
            }
            let y = h_at(gx, gz);
            let mut col = c_at(gx, gz);
            let mut end = cx + 1;
            while end < cols && stride < 4. && !(filter && y >= foothill) {
                let ngx = end + 1;
                if !w_at(ngx, gz)
                    && (h_at(ngx, gz) - y).abs() < 1e-3
                    && (!textured
                        || (end - cx < 2 && blocks[gz * grid + ngx] == blocks[gz * grid + gx]))
                    && colors_mergeable(c_at(ngx, gz), col)
                {
                    end += 1;
                } else {
                    break;
                }
            }

            // A compact approximation of the voxel mesh's contact occlusion.
            let raised = [
                h_at(gx - 1, gz),
                h_at(end + 1, gz),
                h_at(gx, gz - 1),
                h_at(gx, gz + 1),
            ]
            .into_iter()
            .filter(|&other| other > y + 0.5)
            .count();
            col[3] *= 1.0 - 0.09 * raised as f32 * (1. - slopes[gz * grid + gx].blend);
            // AO stored in alpha fades out of the curvature pass. Bake a
            // scale-relative cavity term into RGB for the coarser land rings.
            if stride >= 4. {
                let concavity =
                    (h_at(gx - 1, gz) + h_at(gx + 1, gz) + h_at(gx, gz - 1) + h_at(gx, gz + 1)
                        - 4. * y)
                        / stride;
                // Eight directional sky samples from the existing halo. A ridge
                // above the horizon shades a valley even beyond shadow cascades.
                let i = gz * grid + gx;
                let mut blocked = 0.;
                for (j, weight) in [
                    (i - 1, 1.),
                    (i + 1, 1.),
                    (i - grid, 1.),
                    (i + grid, 1.),
                    (i - grid - 1, 0.707),
                    (i - grid + 1, 0.707),
                    (i + grid - 1, 0.707),
                    (i + grid + 1, 0.707),
                ] {
                    blocked += ((land_h[j] - y) * weight / stride).clamp(0., 1.);
                }
                let gain = (1. - 0.07 * concavity - 0.066 * blocked).clamp(0.5, 1.09)
                    * (0.45 + 0.55 * col[3]);
                for c in &mut col[..3] {
                    *c *= gain;
                }
                col[3] = 1.;
            }
            if textured {
                uvs.extend(tile_uv(atlas, blocks[gz * grid + gx], 2));
            }
            push_quad(
                &mut l_pos,
                &mut l_nrm,
                &mut l_col,
                &mut l_idx,
                land_point(cx, y, cz),
                land_point(cx, y, cz + 1),
                land_point(end, y, cz + 1),
                land_point(end, y, cz),
                hillside(gz * grid + gx, [0.0, 1.0, 0.0]),
                col,
            );
            if stride >= 4. {
                let i = cz * CORNERS + cx;
                let base = l_pos.len() - 4;
                l_nrm[base..].copy_from_slice(&[
                    lighting[i],
                    lighting[i + CORNERS],
                    lighting[i + CORNERS + 1],
                    lighting[i + 1],
                ]);
                // Use the lower height jump across a saddle, preserving a ridge
                // regardless of its compass direction.
                let h = |j: usize| l_pos[base + j][1];
                if (h(1) - h(3)).abs() < (h(0) - h(2)).abs() {
                    let b = base as u32;
                    let j = l_idx.len() - 6;
                    l_idx[j..].copy_from_slice(&[b, b + 1, b + 3, b + 3, b + 1, b + 2]);
                }
            }
            cx = end;
        }
    }

    // Face-culled vertical cliff/terrace walls + perimeter skirts on land columns
    let skirt_depth = (stride * 0.25).clamp(2.0, 8.0);
    let soil = albedo(data::block_by_key(biome.dirt).id, 0);
    let rock = albedo(ids::STONE, 0);
    let mut cliff_wall_color = |idx: usize, drop: f32, axis_shade: f32| -> [f32; 4] {
        let top = land_col[idx];
        let weight = slopes[idx].blend;
        let axis_shade = axis_shade + (1. - axis_shade) * weight;
        let rgb = if textured {
            // At two metres per sample a single riser represents many
            // small turf ledges. Avoid stretching a dirt band across all of them.
            let turf = world::ecology::turf(blocks[idx]);
            let face = if turf && weight > 0.34 && drop <= stride * 1.6 {
                2
            } else {
                0
            };
            uvs.extend(tile_uv(atlas, blocks[idx], face));
            [top[0], top[1], top[2]]
        } else {
            let lower = lerp_rgb(soil, rock, (drop - 3.0) / drop);
            let wall = lerp_rgb(lower, side[idx], (1. / drop).max(weight));
            lerp_rgb(wall, [top[0], top[1], top[2]], weight)
        };
        [
            rgb[0] * axis_shade,
            rgb[1] * axis_shade,
            rgb[2] * axis_shade,
            top[3],
        ]
    };

    for cz in 0..cols {
        let gz = cz + 1;

        for cx in 0..cols {
            let gx = cx + 1;
            if w_at(gx, gz) {
                continue;
            }

            let y = h_at(gx, gz);
            let idx = gz * grid + gx;

            // -X
            let mut ny = if w_at(gx - 1, gz) {
                sea_y - 1.5
            } else {
                h_at(gx - 1, gz)
            };
            if cx == 0 {
                ny = ny.min(y - skirt_depth);
            }
            if y > ny + 0.01 {
                let wc = cliff_wall_color(idx, y - ny, 0.90);
                push_quad(
                    &mut l_pos,
                    &mut l_nrm,
                    &mut l_col,
                    &mut l_idx,
                    land_point(cx, y, cz),
                    land_point(cx, ny, cz),
                    land_point(cx, ny, cz + 1),
                    land_point(cx, y, cz + 1),
                    hillside(idx, [-1.0, 0.0, 0.0]),
                    wc,
                );
            }
            // +X
            let mut ny = if w_at(gx + 1, gz) {
                sea_y - 1.5
            } else {
                h_at(gx + 1, gz)
            };
            if cx + 1 == cols {
                ny = ny.min(y - skirt_depth);
            }
            if y > ny + 0.01 {
                let wc = cliff_wall_color(idx, y - ny, 0.90);
                push_quad(
                    &mut l_pos,
                    &mut l_nrm,
                    &mut l_col,
                    &mut l_idx,
                    land_point(cx + 1, y, cz + 1),
                    land_point(cx + 1, ny, cz + 1),
                    land_point(cx + 1, ny, cz),
                    land_point(cx + 1, y, cz),
                    hillside(idx, [1.0, 0.0, 0.0]),
                    wc,
                );
            }
            // -Z
            let mut ny = if w_at(gx, gz - 1) {
                sea_y - 1.5
            } else {
                h_at(gx, gz - 1)
            };
            if cz == 0 {
                ny = ny.min(y - skirt_depth);
            }
            if y > ny + 0.01 {
                let wc = cliff_wall_color(idx, y - ny, 0.80);
                push_quad(
                    &mut l_pos,
                    &mut l_nrm,
                    &mut l_col,
                    &mut l_idx,
                    land_point(cx + 1, y, cz),
                    land_point(cx + 1, ny, cz),
                    land_point(cx, ny, cz),
                    land_point(cx, y, cz),
                    hillside(idx, [0.0, 0.0, -1.0]),
                    wc,
                );
            }
            // +Z
            let mut ny = if w_at(gx, gz + 1) {
                sea_y - 1.5
            } else {
                h_at(gx, gz + 1)
            };
            if cz + 1 == cols {
                ny = ny.min(y - skirt_depth);
            }
            if y > ny + 0.01 {
                let wc = cliff_wall_color(idx, y - ny, 0.80);
                push_quad(
                    &mut l_pos,
                    &mut l_nrm,
                    &mut l_col,
                    &mut l_idx,
                    land_point(cx, y, cz + 1),
                    land_point(cx, ny, cz + 1),
                    land_point(cx + 1, ny, cz + 1),
                    land_point(cx + 1, y, cz + 1),
                    hillside(idx, [0.0, 0.0, 1.0]),
                    wc,
                );
            }
        }
    }

    // A tapered, offset crown costs five quads per occupied sample.
    // Sloping normals catch sky light on the shaded side of the hillside.
    for (x, z, y, shade, rgb, leaves) in groves {
        let jitter = hash_u32(x as i32, z as i32, g.seed ^ 0x72a9);
        let offset =
            |bits: u32| (((jitter >> bits) & 255) as f32 / 255.0 - 0.5) * stride.min(5.) * 0.45;
        let x = x + offset(0);
        let z = z + offset(8);
        let r = (stride * if stride >= 8. { 0.245 } else { 0.38 } + 1.7) * shade;
        let conifer = matches!(
            leaves,
            ids::NEEDLES | ids::CEDAR_LEAF | ids::LARCH_LEAF | ids::REDWOOD_LEAF
        );
        let top = y + if conifer { 7.2 } else { 4.4 } + offset(16) * 0.75 + shade * 2.0;
        let corners = [(-1., -1.), (-1., 1.), (1., 1.), (1., -1.)];
        let point = |k: usize, radius: f32, height| {
            [x + corners[k].0 * radius, height, z + corners[k].1 * radius]
        };
        let cap = |k| {
            let mut v = point(k, r * if conifer { 0.26 } else { 0.69 }, top);
            v[1] += offset(k as u32 * 6) * 0.30;
            v
        };
        let rim = |k| point(k, r, y - 0.6);
        let tint = |v: f32| [rgb[0] * v * 0.54, rgb[1] * v * 0.57, rgb[2] * v * 0.46, 1.0];
        for (k, normal) in [
            [-1., 0.45, 0.],
            [0., 0.45, 1.],
            [1., 0.45, 0.],
            [0., 0.45, -1.],
        ]
        .into_iter()
        .enumerate()
        {
            let next = (k + 1) % 4;
            if textured {
                uvs.extend(tile_uv(atlas, leaves, 0));
            }
            push_quad(
                &mut l_pos,
                &mut l_nrm,
                &mut l_col,
                &mut l_idx,
                cap(k),
                rim(k),
                rim(next),
                cap(next),
                Vec3::from_array(normal).normalize().to_array(),
                tint(shade),
            );
            // Give the rim a contact gradient with no additional geometry.
            let n = l_col.len();
            l_col[n - 3] = tint(shade * 0.32);
            l_col[n - 2] = tint(shade * 0.32);
        }
        if textured {
            uvs.extend(tile_uv(atlas, leaves, 2));
        }
        push_quad(
            &mut l_pos,
            &mut l_nrm,
            &mut l_col,
            &mut l_idx,
            cap(0),
            cap(1),
            cap(2),
            cap(3),
            [0., 1., 0.],
            tint(shade),
        );
    }

    // A trunk and tapered crown rings share the land draw call. Raising
    // the height field under each leaf used to turn trees into solid pillars.
    for (gx, gz, x, z, base, trunk, soil) in trees {
        if !(1..=cols).contains(&gx) || !(1..=cols).contains(&gz) {
            continue;
        }
        let (log, leaves) = if biome.mushroom {
            (ids::MUSH_STEM, ids::MUSH_CAP)
        } else {
            world::ecology::timber(soil)
        };
        let pine = matches!(
            leaves,
            ids::NEEDLES | ids::CEDAR_LEAF | ids::LARCH_LEAF | ids::REDWOOD_LEAF
        );
        let spread = (hash_u32(x as i32, z as i32, g.seed) & 255) as f32 / 255.0;
        let tint = column_grain(x as i32, z as i32);
        let (drop, width, rise, waist) = match leaves {
            ids::ACACIA_LEAF | ids::PALM_LEAF | ids::MUSH_CAP => (1., 2.85, 1.25, 0.63),
            ids::WILLOW_LEAF => (3.1, 2.65, 1.75, 0.6),
            ids::BIRCH_LEAF => (2.1, 1.85, 2.6, 0.46),
            _ if pine => (3.75, 2.12, 2.1, 0.18),
            _ => (1.65, 2.43, 2., 0.53),
        };
        let crown = base + (trunk - drop).max(0.65);
        let top = base + trunk + rise + spread * 0.48;
        let mid = crown + (top - crown) * waist;
        let radius = width * (0.91 + spread * 0.2);
        for (block, lo, hi, bottom, upper, shade, sides) in [
            (
                log,
                base - if filter { stride } else { 0. },
                mid,
                0.61,
                0.42,
                0.78,
                4,
            ),
            (
                leaves,
                crown,
                mid,
                if pine { 0.65 } else { 0.85 },
                radius,
                0.86,
                6,
            ),
            (leaves, mid, top, radius, 0., 1., 6),
        ] {
            let pigment =
                world::ecology::landscape_tint(block, x.floor() as i32, 0, z.floor() as i32);
            let step = std::f32::consts::TAU / sides as f32;
            let point = |k: usize, y: f32, r: f32| {
                let (sin, cos) = (spread + (k % sides) as f32 * step).sin_cos();
                [x + r * cos, y, z - r * sin]
            };
            for k in 0..sides {
                let (sin, cos) = (spread + (k as f32 + 0.5) * step).sin_cos();
                let normal = Vec3::new(cos, (bottom - upper) / (hi - lo), -sin)
                    .normalize()
                    .to_array();
                uvs.extend(tile_uv(atlas, block, 0));
                push_quad(
                    &mut l_pos,
                    &mut l_nrm,
                    &mut l_col,
                    &mut l_idx,
                    point(k, hi, upper),
                    point(k, lo, bottom),
                    point(k + 1, lo, bottom),
                    point(k + 1, hi, upper),
                    normal,
                    [
                        pigment[0] * 0.88,
                        pigment[1] * 0.9,
                        pigment[2] * 0.94,
                        shade * tint,
                    ],
                );
                if block == leaves && lo == crown {
                    let n = l_col.len();
                    for v in &mut l_col[n - 3..n - 1] {
                        v[0] *= 0.57;
                        v[1] *= 0.63;
                        v[2] *= 0.71;
                    }
                }
            }
        }
    }
    // A separate span keeps sky beneath roofs, bridges and tree crowns.
    // Cull faces covered by the neighbouring interval, including tile seams.
    for (cx, cz, span) in spans {
        let id = span.upper;
        let wx = origin_x + cx as f32 * stride;
        let wz = origin_z + cz as f32 * stride;
        let pigment = world::ecology::landscape_tint(id, wx as i32, span.top as i32, wz as i32);
        let feet = span.bottom as f32;
        let head = span.top as f32 + 0.99;
        let point = |i: usize, h| {
            let (dx, dz) = [(0., 0.), (0., 1.), (1., 1.), (1., 0.)][i];
            [wx + dx * stride, h, wz + dz * stride]
        };
        let mut face = |a, b, c, d, n, side, shade| {
            let id = match side {
                0 if id == ids::ALIEN && biome.key == "alien" => ids::BASALT,
                3 if id == ids::ALIEN && biome.key == "alien" => ids::OBSIDIAN,
                _ => id,
            };
            let rgb = if textured {
                uvs.extend(tile_uv(atlas, id, side));
                [1.; 3]
            } else {
                albedo(id, side)
            };
            push_quad(
                &mut l_pos,
                &mut l_nrm,
                &mut l_col,
                &mut l_idx,
                a,
                b,
                c,
                d,
                n,
                [
                    rgb[0] * pigment[0] * shade,
                    rgb[1] * pigment[1] * shade,
                    rgb[2] * pigment[2] * shade,
                    1.,
                ],
            );
        };
        face(
            point(0, head),
            point(1, head),
            point(2, head),
            point(3, head),
            [0., 1., 0.],
            2,
            1.,
        );
        face(
            point(3, feet),
            point(2, feet),
            point(1, feet),
            point(0, feet),
            [0., -1., 0.],
            3,
            0.48,
        );
        for (k, (dx, dz)) in [(-1., 0.), (0., 1.), (1., 0.), (0., -1.)]
            .into_iter()
            .enumerate()
        {
            let next = (k + 1) % 4;
            let p = (cz + 1) as usize * grid + (cx + 1) as usize;
            let q = [p - 1, p + grid, p + 1, p - grid][k];
            if shelves
                .get(q)
                .is_some_and(|r| r.bottom <= span.bottom && r.top >= span.top)
            {
                continue;
            }
            let neighbor = surfaces.get(
                (wx + dx * stride) as i32,
                (wz + dz * stride) as i32,
                key.level,
            );
            if neighbor.is_some_and(|s| {
                s.h >= span.top
                    || s.layers()
                        .any(|r| r.bottom <= span.bottom && r.top >= span.top)
            }) {
                continue;
            }
            face(
                point(k, head),
                point(k, feet),
                point(next, feet),
                point(next, head),
                [dx, 0., dz],
                0,
                0.78,
            );
        }
    }
    let mut terrain = LandQuads {
        pos: l_pos,
        normals: l_nrm,
        colors: l_col,
        indices: l_idx,
        uvs,
    };
    let cutout = if textured && let Some(mask) = cutouts {
        terrain.take_cutouts(mask).finish()
    } else {
        None
    };
    let land = terrain.finish();

    // ---- Bucket 2: Greedy-Merged Reflective Ocean/Lake Water Mesh ----
    let mut w_pos = Vec::new();
    let mut w_nrm = Vec::new();
    let mut w_col = Vec::new();
    let mut w_idx = Vec::new();
    // Sea is the last filled voxel, not its top. Recess the distant
    // surface slightly to avoid coplanar fragments under exact water.
    let wy = sea_y + world::WATER_HEIGHT - 0.01;

    for cz in 0..cols {
        let gz = cz + 1;
        let z0 = origin_z + cz as f32 * stride;
        let z1 = z0 + stride;
        let mut cx = 0;
        while cx < cols {
            let gx = cx + 1;
            if !w_at(gx, gz) {
                cx += 1;
                continue;
            }
            // A row may merge only while both endpoint depths stay flat.
            // Keep sloping shelves split so interpolation follows the sea floor.
            let edge = |x: usize| {
                if biome.lava {
                    return [1.0; 2];
                }
                [cz, cz + 1]
                    .map(|z| world::water_vertex_depth(&water_depth[z * grid + x..], grid) / 15.0)
            };
            let left = edge(cx);
            let mut end = cx + 1;
            let right = edge(end);
            while end < cols && left == right && w_at(end + 1, gz) && edge(end + 1) == right {
                end += 1;
            }
            let col = if biome.lava {
                [0.92, 0.26, 0.03, 1.0]
            } else {
                [1.0; 4]
            };
            let first = w_col.len();
            let x0 = origin_x + cx as f32 * stride;
            let x1 = origin_x + end as f32 * stride;
            push_quad(
                &mut w_pos,
                &mut w_nrm,
                &mut w_col,
                &mut w_idx,
                [x0, wy, z0],
                [x0, wy, z1],
                [x1, wy, z1],
                [x1, wy, z0],
                [0.0, 1.0, 0.0],
                col,
            );
            for (vertex, alpha) in w_col[first..]
                .iter_mut()
                .zip([left[0], left[1], right[1], right[0]])
            {
                vertex[3] = alpha;
            }
            cx = end;
        }
    }

    (land, cutout, finish_mesh(w_pos, w_nrm, w_col, w_idx))
}

fn set_node_visible(commands: &mut Commands, node: &mut ResidentNode, visible: bool) {
    if node.visible == visible {
        return;
    }
    node.visible = visible;
    let vis = if visible {
        Visibility::Visible
    } else {
        Visibility::Hidden
    };
    for (entity, _) in node.parts() {
        commands.entity(*entity).insert(vis);
    }
}

// A split node overlapping exact terrain is never eligible as a fallback.
// Its descendants still need to be visited, down to the first usable cover.
fn usable(selection: &Selection, key: &LodSectionKey) -> bool {
    selection.active.contains(key)
        && !(selection.split.contains(key) && selection.overlaps_exact.contains(key))
}

// Sort once per changed view, then pop from the end. A group is a parent
// plus its sibling set. Complete the first usable cover before refining.
// Prefer nearby groups without starving distant high-error silhouettes.
fn order_tiles(
    queue: &mut [LodSectionKey],
    selection: &Selection,
    frustum: Option<starforge_cull::ViewFrustum>,
) {
    queue.sort_by_cached_key(|&k| {
        let group = if k.level == SURFACE_MAX_LEVEL {
            k
        } else {
            LodSectionKey {
                level: k.level + 1,
                x: k.x.div_euclid(2),
                z: k.z.div_euclid(2),
                y: 0,
            }
        };
        let vis = frustum.is_none_or(|f| {
            let b = group.curved_bounds();
            f.intersects_aabb(
                (b.center - b.half_extents).into(),
                (b.center + b.half_extents).into(),
            )
        });
        let reach = selection.reach[&group];
        let cover = k.level == SURFACE_MAX_LEVEL || selection.overlaps_exact.contains(&group);
        let priority = if cover && (vis || reach <= 96 * 96) {
            0
        } else if cover {
            1
        } else if vis && reach <= 1800 * 1800 {
            2
        } else if vis || reach <= 96 * 96 {
            3
        } else {
            4
        };
        std::cmp::Reverse((
            priority,
            // Squared distance divided by squared stride estimates
            // inverse projected area. Process all four siblings together.
            reach >> (2 * k.level),
            std::cmp::Reverse(k.level),
            group.x,
            group.z,
            k,
        ))
    });
}

/// Extract only the immutable generator and surface index, plus the edit
/// journal. Release World before dispatch, visibility and entity updates.
#[derive(Resource, Default)]
pub(crate) struct TerrainFrame {
    pub generator: Option<Arc<world::WorldGen>>,
    session: Option<Arc<crate::save::cache::Session>>,
    pub radius: i32,
    surfaces: Option<world::lod_cache::SurfaceSnapshot>,
    changed: Vec<(i32, i32)>,
    outer: HashSet<(i32, i32)>,
    overflow: bool,
}

fn extract_terrain(
    mut world: ResMut<World>,
    mut frame: ResMut<TerrainFrame>,
    runtime: Option<Res<LodRuntime>>,
    logging: Option<Res<LodLogging>>,
) {
    if let Some(runtime) = runtime {
        if runtime.coverage_ready && runtime.frame.is_multiple_of(16) {
            let center = (world.last_pcx, world.last_pcz);
            if center.0 != i32::MAX && center.1 != i32::MAX {
                frame.outer.extend(
                    world
                        .bypass_change_detection()
                        .surfaces
                        .outer_changes(center),
                );
            }
        }
        world
            .bypass_change_detection()
            .stream_history(runtime.coverage_ready, logging.is_some_and(|l| l.0));
    }
    let frame = &mut *frame;
    frame.generator = Some(world.g.clone());
    frame.session = world.surfaces.history.session.clone();
    frame.radius = world.covered_radius;
    frame.surfaces = Some(world.surfaces.snapshot());
    let (overflow, edits) = world.bypass_change_detection().surfaces.changes();
    frame.overflow |= overflow;
    if !frame.overflow && frame.changed.len() + edits.size_hint().0 <= 4096 {
        frame.changed.extend(edits);
    } else {
        frame.overflow = true;
        frame.changed.clear();
    }
}

#[allow(clippy::too_many_arguments)]
pub fn hierarchical_lod_system(
    mut commands: Commands,
    settings: Res<Settings>,
    mode: Res<FlightMode>,
    player: Query<&PlayerView>,
    ship: Res<crate::space::ShipState>,
    mut frame: ResMut<TerrainFrame>,
    epoch: Res<crate::visual::WorldEpoch>,
    atlas: Res<crate::textures::AtlasRes>,
    materials: Res<TerrainMaterials>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut runtime: ResMut<LodRuntime>,
    (logging, full_ring, mut requests, detail_budget): (
        Res<LodLogging>,
        Res<FullRing>,
        ResMut<Requests>,
        Option<Res<crate::mesh_shader::DetailBudget>>,
    ),
    timing: (Res<Time<Real>>, Res<State<crate::GameState>>),
    visual_frame: Option<Res<crate::visual::VisualFrame>>,
    mut guards: Option<ResMut<crate::horizon_bridge::HorizonRuntimeGuards>>,
) {
    // Do not hold the COW index over the next frame's voxel edits.
    let Some(snapshot) = frame.surfaces.take() else {
        return;
    };
    runtime.frame = runtime.frame.wrapping_add(1);
    let globe_only = crate::space::globe_only(*mode, ship.pos.y);
    if settings.lod_mode != LodMode::Hierarchical
        || !mode.ground_scene()
        || crate::space::suspend_ground(*mode, ship.pos.y)
    {
        for node in runtime.nodes.values_mut() {
            set_node_visible(&mut commands, node, false);
        }
        requests.0 = None;
        runtime.pending.clear();
        runtime.last_query = None;
        runtime.coverage_ready = false;
        runtime.stats.visible_sections = 0;
        return;
    }
    let Ok(player) = player.single() else { return };
    let player_xz = if matches!(*mode, FlightMode::Atmo) {
        ship.pos
    } else {
        player.pos
    }
    .as_vec3()
    .xz();
    if runtime.world_epoch != Some(epoch.0) {
        runtime.clear(&mut commands, &mut meshes);
        runtime.world_epoch = Some(epoch.0);
    }

    let mut refresh = false;
    let mut repairs = Vec::new();
    // Rebuild edited columns and their one-cell halo under the regular
    // streaming budget. Keep the previous mesh visible until replacement.
    {
        let runtime = &mut *runtime;
        let overflow = std::mem::take(&mut frame.overflow);
        let frame = &mut *frame;
        let changed = frame.changed.drain(..);
        if overflow {
            runtime.pending.clear();
            refresh = true;
            runtime.dirty.extend(runtime.nodes.keys().copied());
        }
        let inner = changed.map(|(x, z)| (x, z, 0..=VOXEL_LEVEL, 0, 0));
        // A page spans 16 chunks. Include adjacent tiles sharing its halo.
        let outer = frame
            .outer
            .drain()
            .map(|(x, z)| (x, z, VOXEL_LEVEL + 1..=SURFACE_MAX_LEVEL, 8, 7));
        for (cx, cz, levels, lo, hi) in inner.chain(outer) {
            for level in levels {
                let width = 1_i32 << level;
                let pad = (width / 16).max(1);
                for x in (cx - lo - pad).div_euclid(width)..=(cx + hi + pad).div_euclid(width) {
                    for z in (cz - lo - pad).div_euclid(width)..=(cz + hi + pad).div_euclid(width) {
                        let key = LodSectionKey { x, z, y: 0, level };
                        // Discard stale jobs even when the first mesh has not arrived.
                        let cancelled = runtime.pending.remove(&key).is_some();
                        let dirty = runtime.nodes.contains_key(&key) && runtime.dirty.insert(key);
                        if cancelled || dirty {
                            repairs.push(key);
                        }
                    }
                }
            }
        }
    }
    let detail_chunks = frame.radius.max(0);
    let exact_radius = (detail_chunks as f32 * crate::data::CHUNK as f32 - 8.0).max(0.0);
    let query_key = (
        (player_xz.x / 16.0).floor() as i32,
        (player_xz.y / 16.0).floor() as i32,
        detail_chunks,
    );
    let demand = visual_frame
        .as_deref()
        .filter(|v| !full_ring.0 && v.world_epoch == epoch.0)
        .and_then(Demand::new);
    let limit = detail_budget.as_ref().map_or(8, |b| b.limit);
    let changed = runtime.last_query != Some(query_key)
        || (runtime.coverage_ready
            && runtime.frame.is_multiple_of(60)
            && runtime
                .cached_selection
                .as_ref()
                .is_some_and(|s| s.extra_limit != Some(limit)))
        || runtime
            .cached_selection
            .as_ref()
            .is_none_or(|s| Demand::changed(s.demand, demand));
    if !changed
        && !refresh
        && repairs.is_empty()
        && runtime.coverage_ready
        && runtime.stats.queued_sections == 0
        && !runtime.frame.is_multiple_of(30)
    {
        runtime.stats.generated_this_frame = 0;
        runtime.stats.build_ms = 0.0;
        return;
    }
    let build_start = Instant::now();
    if changed {
        runtime.cached_selection = Some(plan_view(player_xz, detail_chunks, exact_radius, demand));
        runtime.cached_selection.as_mut().unwrap().extra_limit = Some(limit);
        requests.0 = runtime.cached_selection.as_ref().and_then(Tree::new);
        runtime.last_query = Some(query_key);
    }
    let Some(mut selection) = runtime.cached_selection.take() else {
        return;
    };
    let mut missing = std::mem::take(&mut runtime.scratch_missing);
    let forward = visual_frame.as_ref().map_or(Vec3::ZERO, |v| v.forward);
    if changed || refresh || forward.distance_squared(runtime.queue_forward) > 0.035 {
        runtime.pending.retain(|k, _| usable(&selection, k));
        missing.clear();
        missing.extend(selection.active.iter().copied().filter(|k| {
            usable(&selection, k)
                && !runtime.pending.contains_key(k)
                && (!runtime.nodes.contains_key(k) || runtime.dirty.contains(k))
        }));
        let frustum = visual_frame.as_ref().map(|vf| {
            let f =
                starforge_cull::ViewFrustum::from_view_proj_cols(vf.view_proj.to_cols_array_2d());
            if let Some(g) = guards.as_deref_mut() {
                g.last_frustum = Some(f);
            }
            f
        });
        order_tiles(&mut missing, &selection, frustum);
        runtime.queue_forward = forward;
    } else {
        // These keys either had a resident clean mesh or were in flight,
        // so none is already waiting in the queue. Repair only the affected
        // tiles instead of re-sorting the whole horizon on each chunk install.
        missing.extend(repairs.into_iter().filter(|k| usable(&selection, k)));
    }
    // Once the coarse cover is ready, refresh depth-based demand. The
    // first prepass may contain only the sky and the landing platform.
    if runtime.coverage_ready
        && !changed
        && !missing.is_empty()
        && runtime.frame.is_multiple_of(120)
        && selection.applied_feedback
    {
        requests.0 = Tree::new(&selection);
        selection.applied_feedback = false;
    }
    if !selection.applied_feedback
        && let Some(tree) = requests.0.as_ref()
    {
        selection.applied_feedback = tree.apply(&selection, &mut missing, logging.0);
    }
    if runtime.coverage_ready
        && selection.applied_feedback
        && !selection.gpu_refined
        && let Some(tree) = requests.0.as_ref()
    {
        let mut extra = Vec::new();
        let promoted = tree.refine(&mut selection, &snapshot, player_xz, |key| {
            if !runtime.pending.contains_key(&key)
                && (!runtime.nodes.contains_key(&key) || runtime.dirty.contains(&key))
            {
                extra.push(key);
            }
        });
        // pop() serves the original workload first.
        missing.splice(0..0, extra.into_iter().rev());
        selection.gpu_refined = true;
        if logging.0 {
            println!("HORIZON-REFINE parents={promoted} budget={limit}");
        }
    }
    let mut generated = 0;
    let current_frame = runtime.frame;
    let warming = *timing.1.get() == crate::GameState::Loading;
    let budget = tile_budget(
        runtime.budget,
        timing.0.delta_secs() * 1000.,
        runtime.stats.build_ms,
        warming,
    );
    runtime.budget = budget;
    let mut ready = Vec::new();
    runtime.pending.retain(|&key, job| {
        if ready.len() < budget
            && let Some(meshes) = check_ready(job)
        {
            ready.push((key, meshes));
            return false;
        }
        true
    });
    let issue_limit = if runtime.coverage_ready
        && selection.applied_feedback
        && let Some(&next) = missing.last()
        && !runtime.dirty.contains(&next)
        && requests
            .0
            .as_ref()
            .is_some_and(|t| t.background(next, &selection))
    {
        (budget / 4).max(2)
    } else {
        budget
    };
    // Bounded back-pressure. Keep snapshots alive only for submitted work.
    if !missing.is_empty()
        && runtime.pending.len() < issue_limit
        && !(warming && runtime.coverage_ready)
    {
        let pool = AsyncComputeTaskPool::get();
        let shared = runtime
            .atlas
            .get_or_insert_with(|| {
                let mut tiles = TileAtlas::new(&atlas.atlas);
                tiles.store.session = frame.session.clone();
                Arc::new(tiles)
            })
            .clone();
        while runtime.pending.len() < issue_limit
            && let Some(key) = missing.pop()
        {
            let g = frame
                .generator
                .as_ref()
                .expect("extracted generator")
                .clone();
            let surfaces = snapshot.clone();
            let tiles = shared.clone();
            runtime.pending.insert(
                key,
                pool.spawn(async move {
                    let (land, cutout, water) = tiles.store.get(&g, &surfaces, key, || {
                        indexed_tile(&g, &surfaces, &tiles, key)
                    });
                    let prepare = |mut mesh: Mesh| {
                        let flat = mesh.get_aabb().expect("nonempty LOD mesh");
                        // Immutable tiles retain their handle and explicit bounds only.
                        mesh.asset_usage = RenderAssetUsages::RENDER_WORLD;
                        let triangles = mesh.indices().unwrap().len() / 3;
                        if key.level > VOXEL_LEVEL {
                            resident_quads(&mut mesh)
                        }
                        pack_attributes(&mut mesh);
                        (
                            mesh,
                            key.curved_mesh_bounds(flat),
                            LodMesh { flat, triangles },
                        )
                    };
                    (land.map(prepare), cutout.map(prepare), water.map(prepare))
                }),
            );
        }
    }
    // Polling a busy pool must not walk thousands of unchanged descendants.
    if ready.is_empty() && !changed && !runtime.frame.is_multiple_of(30) {
        runtime.stats.queued_sections = missing.len() + runtime.pending.len();
        runtime.stats.generated_this_frame = 0;
        runtime.stats.build_ms = build_start.elapsed().as_secs_f32() * 1000.;
        runtime.cached_selection = Some(selection);
        runtime.scratch_missing = missing;
        return;
    }
    for (key, (land_mesh, cutout_mesh, water_mesh)) in ready {
        let mut spawn_land =
            |(m, bounds, lod): (Mesh, Aabb, LodMesh),
             mat: &Handle<crate::materials::CurvedTerrainMaterial>| {
                let tag = terrain_tag(key.level, &m);
                let handle = meshes.add(m);
                let mut entity = commands.spawn((
                    Mesh3d(handle.clone()),
                    MeshMaterial3d(mat.clone()),
                    Transform::IDENTITY,
                    Visibility::Hidden,
                    lod,
                    crate::InGame,
                ));
                entity.insert((bounds, NoAutoAabb));
                entity.insert(tag);
                // Only the adjacent textured rings participate in shadow cascades.
                if key.level > 1 {
                    entity.insert(NotShadowCaster);
                }
                let entity = entity.id();
                (entity, handle)
            };
        let mat = if key.level <= ATLAS_LEVEL {
            &materials.lod_detail
        } else {
            &materials.lod
        };
        let land = land_mesh.map(|m| spawn_land(m, mat));
        let cutout = cutout_mesh.map(|m| spawn_land(m, &materials.lod_cutout));
        let water = water_mesh.map(|(m, bounds, lod)| {
            let tag = terrain_tag(key.level, &m);
            let handle = meshes.add(m);
            let entity = commands
                .spawn((
                    Mesh3d(handle.clone()),
                    MeshMaterial3d(materials.lod_water.clone()),
                    Transform::IDENTITY,
                    Visibility::Hidden,
                    NotShadowCaster,
                    bounds,
                    NoAutoAabb,
                    lod,
                    crate::InGame,
                ))
                .id();
            commands.entity(entity).insert(tag);
            (entity, handle)
        });
        if runtime.dirty.remove(&key)
            && let Some(old) = runtime.nodes.remove(&key)
        {
            old.despawn(&mut commands, &mut meshes);
        }
        selection.invalidate_root(key);
        runtime.nodes.insert(
            key,
            ResidentNode {
                land,
                cutout,
                water,
                visible: false,
                last_used_frame: current_frame,
            },
        );
        generated += 1;
    }

    let mut visible = std::mem::take(&mut runtime.scratch_visible);
    let (complete, fallbacks) = selection.resolve_batch(&runtime.nodes, &mut visible);
    let mut visible_set = std::mem::take(&mut runtime.scratch_visible_set);
    visible_set.clear();
    visible_set.extend(visible.iter().copied());
    let frame = runtime.frame;
    let mut idle = 0;
    for (key, node) in &mut runtime.nodes {
        let show = visible_set.contains(key);
        set_node_visible(&mut commands, node, show && !globe_only);
        if selection.active.contains(key) || show {
            node.last_used_frame = frame;
        } else {
            idle += 1;
        }
    }

    let mut stale = std::mem::take(&mut runtime.scratch_stale);
    stale.clear();
    // On long flights, reclaim unused detail at least as fast as the
    // streaming budget. Visible ancestors are marked used above.

    let pressure = idle > INACTIVE_TILE_BUDGET;
    let age = if pressure { 4 } else { EVICT_AFTER_FRAMES };
    let limit = if pressure {
        BUILD_BUDGET_PER_FRAME * 2
    } else {
        16
    };
    stale.extend(
        runtime
            .nodes
            .iter()
            .filter_map(|(key, node)| {
                (frame.saturating_sub(node.last_used_frame) > age).then_some(*key)
            })
            .take(limit),
    );
    for key in stale.drain(..) {
        // Only inactive tiles can age out. Recenter replaces the entire selection.
        debug_assert!(!selection.active.contains(&key));
        runtime.dirty.remove(&key);
        if let Some(node) = runtime.nodes.remove(&key) {
            node.despawn(&mut commands, &mut meshes);
        }
    }

    runtime.coverage_ready = complete && !selection.roots.is_empty();
    runtime.stats = LodStats {
        target_sections: selection.targets.len(),
        resident_sections: runtime.nodes.len(),
        visible_sections: if globe_only { 0 } else { visible.len() },
        queued_sections: missing.len() + runtime.pending.len(),
        generated_this_frame: generated,
        build_ms: build_start.elapsed().as_secs_f32() * 1_000.0,
        parent_fallbacks: fallbacks,
    };
    runtime.cached_selection = Some(selection);
    runtime.scratch_missing = missing;
    runtime.scratch_visible = visible;
    runtime.scratch_visible_set = visible_set;
    runtime.scratch_stale = stale;
    if logging.0 && (runtime.frame <= 20 || runtime.frame.is_multiple_of(60)) {
        if let Some(a) = &runtime.atlas {
            use std::sync::atomic::Ordering::Relaxed;
            println!(
                "HORIZON-CACHE hits={} misses={}",
                a.store.hits.load(Relaxed),
                a.store.misses.load(Relaxed)
            );
        }
        let stats = runtime.stats;
        println!(
            "HORIZON-LOD target={} resident={} visible={} queued={} generated={} build_ms={:.2} fallback={} ready={}",
            stats.target_sections,
            stats.resident_sections,
            stats.visible_sections,
            stats.queued_sections,
            stats.generated_this_frame,
            stats.build_ms,
            stats.parent_fallbacks,
            runtime.coverage_ready,
        );
    }
}

/// Distant terrain plugin: Horizon quadtree far-terrain LOD.
pub struct LodPlugin;

impl Plugin for LodPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PostUpdate,
            ridge::filter
                .after(bevy::camera::visibility::VisibilitySystems::CheckVisibility)
                .run_if(in_state(crate::GameState::Playing))
                .run_if(|mode: Option<Res<FlightMode>>| {
                    matches!(mode.as_deref(), Some(FlightMode::Planet))
                }),
        );
        app.init_resource::<LodRuntime>()
            .init_resource::<TerrainFrame>()
            .add_systems(
                OnExit(crate::GameState::Playing),
                |mut frame: ResMut<TerrainFrame>| *frame = default(),
            )
            .init_resource::<LodLogging>()
            .init_resource::<FullRing>()
            .init_resource::<Requests>()
            .add_systems(
                Update,
                (extract_terrain, hierarchical_lod_system)
                    .chain()
                    .in_set(crate::schedule::GameSet::FarLod)
                    .before(crate::schedule::GameSet::FarMesh)
                    .run_if(crate::app::scene_active),
            )
            .add_systems(
                OnExit(crate::schedule::GameState::Playing),
                cleanup_lod_runtime,
            );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracted_surfaces_hold_edits_until_consumed() {
        let mut app = App::new();
        app.insert_resource(World::new(11, "lush", 3))
            .init_resource::<TerrainFrame>()
            .add_systems(Update, extract_terrain);
        for x in [-1, 17] {
            app.world_mut()
                .resource_mut::<World>()
                .set(x, 511, -1, ids::LAMP);
            app.update();
        }
        let frame = app.world().resource::<TerrainFrame>();
        assert!(frame.changed.contains(&(-1, -1)));
        assert!(frame.changed.contains(&(1, -1)));
        for x in [-1, 17] {
            let sample = frame.surfaces.as_ref().unwrap().get(x, -1, 0).unwrap();
            assert_eq!((sample.upper, sample.top), (ids::LAMP, 511));
            assert!(sample.h < sample.top);
        }
        assert!(!frame.overflow);
    }

    #[test]
    fn streaming_recovers_after_slow_frames_without_starving() {
        let mut n = tile_budget(0, 45., 8., true);
        assert_eq!(n, 48);
        for _ in 0..16 {
            n = tile_budget(n, 40., 5., false);
        }
        assert_eq!(n, 8);
        for _ in 0..20 {
            n = tile_budget(n, 11., 1., false);
        }
        assert_eq!(n, BUILD_BUDGET_PER_FRAME);
        assert!(tile_budget(n, 11., 5., false) < n);
    }

    #[test]
    fn split_keeps_every_textured_triangle_and_only_masks_cutouts() {
        use bevy::mesh::VertexAttributeValues;
        // Compare the full indexed stream, not just triangle counts. This
        // catches accidental changes to UVs, colours, winding and diagonals.
        fn streams(mesh: &Mesh, mask: &[bool]) -> [Vec<[u32; 12]>; 2] {
            let Some(VertexAttributeValues::Float32x3(p)) =
                mesh.attribute(Mesh::ATTRIBUTE_POSITION)
            else {
                panic!()
            };
            let Some(VertexAttributeValues::Float32x3(n)) = mesh.attribute(Mesh::ATTRIBUTE_NORMAL)
            else {
                panic!()
            };
            let Some(VertexAttributeValues::Float32x2(u)) = mesh.attribute(Mesh::ATTRIBUTE_UV_0)
            else {
                panic!()
            };
            let Some(VertexAttributeValues::Float32x4(c)) = mesh.attribute(Mesh::ATTRIBUTE_COLOR)
            else {
                panic!()
            };
            let indices: Vec<_> = mesh.indices().unwrap().iter().map(|i| i as u32).collect();
            crate::mesh_shader::check_quad_stream(p.len(), &indices);
            let mut out = [vec![], vec![]];
            for q in indices.as_chunks::<6>().0 {
                let start = q[0] as usize;
                let mid = (Vec2::from(u[start]) + Vec2::from(u[start + 2])) * 8.;
                let k = usize::from(mask[mid.y as usize * 16 + mid.x as usize]);
                for &idx in q {
                    let i = idx as usize;
                    let mut record = [0.; 12];
                    record[..3].copy_from_slice(&p[i]);
                    record[3..6].copy_from_slice(&n[i]);
                    record[6..8].copy_from_slice(&u[i]);
                    record[8..].copy_from_slice(&c[i]);
                    out[k].push(record.map(f32::to_bits));
                }
            }
            out
        }
        let world = World::new(11, "lush", 10);
        for atlas in [
            crate::textures::Atlas::build(),
            crate::textures::Atlas::build_classic(),
        ] {
            let tiles = TileAtlas::new(&atlas);
            let mut counts = [0; 2];
            for level in 0..=ATLAS_LEVEL {
                for x in -2..=2 {
                    let key = LodSectionKey {
                        x,
                        z: 1,
                        y: 0,
                        level,
                    };
                    let (combined, _) = build_horizon_tile_meshes(&world, &atlas, key);
                    let (rock, plants, _) = mesh_tile(
                        &world.g,
                        &world.surfaces.snapshot(),
                        &atlas,
                        key,
                        Some(&tiles.cutouts),
                    );
                    let expected = combined
                        .map(|m| streams(&m, &tiles.cutouts))
                        .unwrap_or_default();
                    for (i, m) in [rock, plants].into_iter().enumerate() {
                        let actual = m.map(|m| streams(&m, &tiles.cutouts)).unwrap_or_default();
                        assert!(actual[1 - i].is_empty());
                        assert_eq!(expected[i], actual[i]);
                        counts[i] += actual[i].len() / 3;
                    }
                }
            }
            println!("solid/masked triangles {counts:?}");
            assert!(counts.iter().all(|&n| n > 0));
        }
    }

    #[test]
    fn overlook_culls_offscreen_coarse_tiles() {
        let eye = Vec3::new(103.5, 104.0, 89.5);
        let rotation = Quat::from_euler(EulerRot::YXZ, -2.35, -0.50, 0.0);
        let view = Mat4::from_rotation_translation(rotation, eye).inverse();
        let proj =
            bevy::math::proj::perspective_infinite_reverse(75f32.to_radians(), 16.0 / 9.0, 0.1);
        let frustum =
            starforge_cull::ViewFrustum::from_view_proj_cols((proj * view).to_cols_array_2d());
        let selection = build_selection(eye.xz(), 10, 152.0);
        let mut total = 0;
        let mut visible = 0;
        for key in selection.targets.into_iter().filter(|key| key.level >= 2) {
            let aabb = key.curved_bounds();
            total += 1;
            visible += usize::from(frustum.intersects_aabb(
                (aabb.center - aabb.half_extents).to_array(),
                (aabb.center + aabb.half_extents).to_array(),
            ));
        }
        println!("Overlook coarse tiles within frustum {visible}/{total}");
        assert!(visible > 0 && visible * 2 < total);
    }

    // One terrain-only main-view pass. Includes occluded geometry inside
    // the frustum, excludes exact chunks, shadows, fallback parents and UI.
    #[test]
    #[ignore = "generates a full horizon for an offline workload comparison"]
    fn benchmark_lod_view_workload() {
        let world = World::new(11, "lush", 10);
        let atlas = crate::textures::Atlas::build();
        let eye = Vec3::new(103.5, 104., 89.5);
        let proj =
            bevy::math::proj::perspective_infinite_reverse(75f32.to_radians(), 16. / 9., 0.1);
        let views = [-2.35, -2.35 + std::f32::consts::PI].map(|yaw| {
            let rotation = Quat::from_euler(EulerRot::YXZ, yaw, -0.50, 0.);
            let view = Mat4::from_rotation_translation(rotation, eye).inverse();
            starforge_cull::ViewFrustum::from_view_proj_cols((proj * view).to_cols_array_2d())
        });
        let mut before = [[0usize; 3]; 2];
        let mut after = before;
        for key in build_selection(eye.xz(), 10, 152.).targets {
            let (land, water) = build_horizon_tile_meshes(&world, &atlas, key);
            for (mesh, is_land) in [(land, true), (water, false)] {
                let Some(mesh) = mesh else { continue };
                let flat = mesh.get_aabb().unwrap();
                let old = if is_land && key.level <= 1 {
                    flat
                } else {
                    key.curved_bounds()
                };
                let new = key.curved_mesh_bounds(flat);
                let n = mesh.indices().unwrap().len();
                for (i, f) in views.iter().enumerate() {
                    for (b, stats, transforms) in [
                        (old, &mut before[i], n),
                        (
                            new,
                            &mut after[i],
                            if key.level <= VOXEL_LEVEL {
                                mesh.count_vertices()
                            } else {
                                n / 3 * 2
                            },
                        ),
                    ] {
                        if f.intersects_aabb(b.min().to_array(), b.max().to_array()) {
                            stats[0] += 1;
                            stats[1] += n / 3;
                            stats[2] += transforms;
                        }
                    }
                }
            }
        }
        println!("[meshes, triangles, vertex transforms] {before:?} -> {after:?}");
        for i in 0..2 {
            assert!(after[i][2] > 0 && after[i][2] < before[i][2]);
        }
    }

    #[test]
    fn culling_encloses_curved_water_skirts_and_trees() {
        use crate::planet_scale::{PlanetVisualFrame, curved_surface_position};
        for focus in [Vec2::new(-398.0, 500.0), Vec2::new(16.0, -0.5)] {
            let mut frame = PlanetVisualFrame {
                focus,
                ..Default::default()
            };
            frame.center.x = focus.x;
            frame.center.z = focus.y;
            for key in build_selection(focus, 32, 504.0).active {
                let bounds = key.curved_bounds();
                let (x, z) = key.origin_blocks();
                for dx in [-8.0, key.span() + 8.0] {
                    for dz in [-8.0, key.span() + 8.0] {
                        for y in [-10., 135.] {
                            let flat = Vec3::new(x as f32 + dx, y, z as f32 + dz);
                            let p = curved_surface_position(flat, frame);
                            let offset = (p - Vec3::from(bounds.center)).abs();
                            assert!(
                                offset.cmple(bounds.half_extents.into()).all(),
                                "{key:?} {p:?}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn terrain_quad_layout_and_bounds_cover_generated_tiles() {
        use crate::planet_scale::{PlanetVisualFrame, curved_surface_position};
        let atlas = crate::textures::Atlas::build();
        let mut total = 0;
        for biome in ["lush", "ocean"] {
            let world = World::new(11, biome, 10);
            for level in 0..=SURFACE_MAX_LEVEL {
                let key = LodSectionKey {
                    level,
                    x: -2,
                    z: 1,
                    y: 0,
                };
                let (land, water) = build_horizon_tile_meshes(&world, &atlas, key);
                for mesh in [land, water].into_iter().flatten() {
                    if level <= VOXEL_LEVEL {
                        let indices: Vec<u32> =
                            mesh.indices().unwrap().iter().map(|i| i as u32).collect();
                        crate::mesh_shader::check_quad_stream(mesh.count_vertices(), &indices);
                        total += mesh.count_vertices();
                        let mut packed = mesh.clone();
                        crate::mesh_shader::meshlet::prepare(&mut packed, true);
                        crate::mesh_shader::meshlet::check_bounds(&packed);
                    }
                    let bounds = key.curved_mesh_bounds(mesh.get_aabb().unwrap());
                    let Some(bevy::mesh::VertexAttributeValues::Float32x3(pos)) =
                        mesh.attribute(Mesh::ATTRIBUTE_POSITION)
                    else {
                        panic!("expected tile positions")
                    };
                    for curvature in [0.055, 1.] {
                        let frame = PlanetVisualFrame {
                            curvature,
                            ..default()
                        };
                        for &v in pos {
                            let bent = curved_surface_position(Vec3::from_array(v), frame);
                            assert!(
                                (bent - Vec3::from(bounds.center))
                                    .abs()
                                    .cmple(bounds.half_extents.into())
                                    .all(),
                                "{key:?} {bent:?}"
                            );
                        }
                    }
                }
            }
        }
        assert!(total > 0);
        println!("LOD 0–4 transforms {} -> {total}", total / 4 * 6);
    }

    #[test]
    fn groves_are_seeded_and_respect_tree_density() {
        let count = |density| {
            (0..1024)
                .filter(|x| grove_cover(*x, -45, 4.0, density, 11) > 0.0)
                .count()
        };
        assert_eq!(count(0.0), 0);
        assert!(count(0.005) < count(0.026));
        assert!((240..440).contains(&count(0.026)));
    }

    #[test]
    fn alpine_corner_retains_steps_without_folding_or_moving_shores() {
        for stride in [1., 2., 4., 16., 64.] {
            let corner = Terrace::from_columns([96., 96., 97., 97.], stride);
            let low = corner.project(96., stride);
            let high = corner.project(97., stride);
            assert!(low > 96. && high < 97. && high > low);
            let shore = Terrace::from_columns([32., 34., 110., 99.], stride);
            assert_eq!(shore.project(32., stride), 32.);
            assert_eq!(shore.project(110., stride), 110.);
            let cliff = Terrace::from_columns([80., 81., 212., 217.], stride);
            assert!((cliff.project(80., stride) - 80.).abs() <= 1.25 * stride);
        }
    }

    #[test]
    fn alien_islands_have_the_same_roof_and_keel_before_and_after_streaming() {
        use bevy::mesh::VertexAttributeValues;
        let mut world = World::new(11, "alien", 4);
        let atlas = crate::textures::Atlas::build();
        let key = LodSectionKey {
            x: -1,
            z: 4,
            ..Default::default()
        };
        let h = world.g.height_at(-11., 72.);
        let (base, top) = world.g.island_span(-11., 72., h).unwrap();
        for loaded in [false, true] {
            if loaded {
                world.ensure_chunk(-1, 4);
            }
            let land = build_horizon_tile_meshes(&world, &atlas, key).0.unwrap();
            let Some(VertexAttributeValues::Float32x3(vertices)) =
                land.attribute(Mesh::ATTRIBUTE_POSITION)
            else {
                panic!()
            };
            let Some(VertexAttributeValues::Float32x2(uv)) = land.attribute(Mesh::ATTRIBUTE_UV_0)
            else {
                panic!()
            };
            let face = |y: f32, block, side| {
                vertices
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .zip(uv.as_chunks::<4>().0)
                    .any(|(quad, tex)| {
                        *tex == tile_uv(&atlas, block, side)
                            && quad.iter().all(|v| (v[1] - y).abs() < 0.001)
                            && quad.iter().any(|v| v[0] == -11. && v[2] == 72.)
                    })
            };
            assert!(face(top as f32 + 0.99, ids::ALIEN, 2));
            assert!(face(base as f32, ids::OBSIDIAN, 3));
        }
    }

    #[test]
    fn explored_overhang_retains_real_voxel_faces_and_uvs() {
        use bevy::mesh::VertexAttributeValues;
        let mut world = World::new(11, "lush", 4);
        let atlas = crate::textures::Atlas::build();
        world.set(5, 511, 6, ids::LAMP);
        for level in 0..=VOXEL_LEVEL {
            let key = LodSectionKey {
                level,
                ..Default::default()
            };
            let land = build_horizon_tile_meshes(&world, &atlas, key).0.unwrap();
            let Some(VertexAttributeValues::Float32x3(vertices)) =
                land.attribute(Mesh::ATTRIBUTE_POSITION)
            else {
                panic!()
            };
            assert!(vertices.iter().any(|v| (v[1] - 511.99).abs() < 0.001));
            assert!(vertices.iter().any(|v| v[1] == 511.));
            if level <= ATLAS_LEVEL {
                let Some(VertexAttributeValues::Float32x2(uv)) =
                    land.attribute(Mesh::ATTRIBUTE_UV_0)
                else {
                    panic!()
                };
                assert_eq!(vertices.len(), uv.len());
                assert!(
                    uv.as_chunks::<4>()
                        .0
                        .iter()
                        .any(|q| *q == tile_uv(&atlas, ids::LAMP, 2))
                );
            }
        }
    }

    #[test]
    fn distant_neighbors_share_geometry_and_shading() {
        use bevy::mesh::VertexAttributeValues;
        let world = World::new(11, "lush", 4);
        let atlas = crate::textures::Atlas::build();
        for level in VOXEL_LEVEL + 1..=SURFACE_MAX_LEVEL {
            let build = |x| {
                build_horizon_tile_meshes(
                    &world,
                    &atlas,
                    LodSectionKey {
                        level,
                        x,
                        y: 0,
                        z: 0,
                    },
                )
                .0
                .unwrap()
            };
            let (left, right) = (build(-1), build(0));
            let n = TILE_COLUMNS + 1;
            let base = n * n + 4 * n;
            // One optional center and up to nine 5-vertex crowns per cell.
            assert!(
                (base..=base + 46 * TILE_COLUMNS * TILE_COLUMNS).contains(&left.count_vertices())
            );
            for attribute in [
                Mesh::ATTRIBUTE_POSITION,
                Mesh::ATTRIBUTE_NORMAL,
                Mesh::ATTRIBUTE_COLOR,
            ] {
                let a = left.attribute(attribute.id).unwrap();
                let b = right.attribute(attribute.id).unwrap();
                for z in 0..n {
                    let (i, j) = (z * n + n - 1, z * n);
                    match (a, b) {
                        (
                            VertexAttributeValues::Float32x3(a),
                            VertexAttributeValues::Float32x3(b),
                        ) => assert_eq!(a[i], b[j]),
                        (
                            VertexAttributeValues::Float32x4(a),
                            VertexAttributeValues::Float32x4(b),
                        ) => assert_eq!(a[i], b[j]),
                        _ => panic!("unexpected terrain vertex format"),
                    }
                }
            }
        }
    }

    #[test]
    fn distant_grid_refines_only_features_and_preserves_small_lakes() {
        use bevy::mesh::VertexAttributeValues;
        const GRID: usize = TILE_COLUMNS + 2;
        let key = LodSectionKey {
            level: 5,
            ..default()
        };
        let build = |height, color, depth| {
            let mut heights = [40.; GRID * GRID];
            let mut colors = [[0.4; 4]; GRID * GRID];
            let mut depths = [0; GRID * GRID];
            let i = GRID * 2 + 2;
            heights[i] = height;
            colors[i] = color;
            depths[i] = depth;
            distant_surface(
                key,
                &heights,
                &colors,
                &depths,
                33.,
                false,
                &[],
                &[],
                false,
                None,
            )
        };
        let base = (TILE_COLUMNS + 1).pow(2) + 4 * (TILE_COLUMNS + 1);
        assert_eq!(build(40., [0.4; 4], 0).0.unwrap().count_vertices(), base);
        let rock = build(40., [0.1; 4], 0).0.unwrap();
        assert!(rock.count_vertices() > base);
        let peak = build(72., [0.4; 4], 0).0.unwrap();
        let Some(VertexAttributeValues::Float32x3(vertices)) =
            peak.attribute(Mesh::ATTRIBUTE_POSITION)
        else {
            panic!()
        };
        assert!(
            vertices
                .iter()
                .any(|p| p[0] == 48. && p[2] == 48. && p[1] > 66.)
        );
        // At 30, all four averaged corners are dry (37.5).
        let (land, water) = build(30., [0.4; 4], 3);
        let land = land.unwrap();
        let Some(VertexAttributeValues::Float32x3(vertices)) =
            land.attribute(Mesh::ATTRIBUTE_POSITION)
        else {
            panic!()
        };
        assert!(vertices.contains(&[48., 30., 48.]));
        let water = water.unwrap();
        assert_eq!(water.indices().unwrap().len(), 6);
        assert!(
            water
                .indices()
                .unwrap()
                .iter()
                .all(|i| i < water.count_vertices())
        );
    }

    #[test]
    fn distant_sea_only_covers_wet_tiles() {
        let key = LodSectionKey {
            level: 4,
            x: 0,
            y: 0,
            z: 0,
        };
        let len = (TILE_COLUMNS + 2).pow(2);
        let build = |depth| {
            distant_surface(
                key,
                &vec![20.; len],
                &vec![[1.; 4]; len],
                &vec![depth; len],
                33.,
                false,
                &[],
                &[],
                false,
                None,
            )
        };
        assert!(build(0).1.is_none());
        assert!(build(13).1.is_some());
    }

    #[test]
    fn land_lod_matches_voxel_tops_and_atlas_colors() {
        use bevy::mesh::VertexAttributeValues;
        let world = World::new(11, "lush", 4);
        let atlas = crate::textures::Atlas::build();
        let key = LodSectionKey {
            level: 0,
            x: 0,
            y: 0,
            z: 0,
        };
        let land = build_horizon_tile_meshes(&world, &atlas, key).0.unwrap();
        let Some(VertexAttributeValues::Float32x3(pos)) = land.attribute(Mesh::ATTRIBUTE_POSITION)
        else {
            panic!("missing land positions");
        };
        let Some(VertexAttributeValues::Float32x2(uvs)) = land.attribute(Mesh::ATTRIBUTE_UV_0)
        else {
            panic!("missing land UVs")
        };
        assert_eq!(pos.len(), uvs.len());
        let mut checked = 0;
        for i in (0..pos.len()).step_by(4) {
            let [x, y, z] = pos[i];
            if pos[i + 2][1] != y {
                continue; // wall
            }
            let h = world.g.height_at(x, z);
            if data::BLOCKS
                .iter()
                .any(|b| b.fancy && uvs[i..i + 4] == tile_uv(&atlas, b.id, 2))
            {
                continue; // canopy
            }
            assert!((y - (h + 1) as f32).abs() < 0.02);
            let sub = world.g.sub_at(x, z);
            let block = world.g.surface_block(h, sub.map(|s| s.0));
            assert_eq!(uvs[i..i + 4], tile_uv(&atlas, block, 2));
            checked += 1;
        }
        assert!(checked > 0);
    }

    #[test]
    fn water_columns_match_exact_mesh_at_the_lod_boundary() {
        use bevy::mesh::VertexAttributeValues;
        let mut world = World::new(4242, "ocean", 4);
        let atlas = crate::textures::Atlas::build();
        for z in -1..=1 {
            for x in -1..=1 {
                world.ensure_chunk(x, z);
            }
        }
        let exact = world::build_chunk_mesh_buckets(&world, world.get_chunk(0, 0).unwrap(), &atlas)
            .liquid
            .unwrap();
        let key = LodSectionKey {
            level: 0,
            x: 0,
            y: 0,
            z: 0,
        };
        let far = build_horizon_tile_meshes(&world, &atlas, key).1.unwrap();
        let Some(VertexAttributeValues::Float32x3(pos)) = far.attribute(Mesh::ATTRIBUTE_POSITION)
        else {
            panic!("missing water positions");
        };
        let Some(VertexAttributeValues::Float32x4(colors)) = far.attribute(Mesh::ATTRIBUTE_COLOR)
        else {
            panic!("missing water depth");
        };
        let mut checked = 0;
        for i in (0..exact.positions.len()).step_by(4) {
            if exact.normals[i][1] < 0.99 {
                continue;
            }
            let [x, y, z] = exact.positions[i..i + 4]
                .iter()
                .copied()
                .reduce(|a, b| [a[0].min(b[0]), a[1], a[2].min(b[2])])
                .unwrap();
            let j = (0..pos.len())
                .step_by(4)
                .find(|&j| pos[j][2] == z && pos[j][0] <= x && x < pos[j + 2][0])
                .expect("missing ocean column");
            assert!((y - pos[j][1]).abs() < 0.02);
            assert_eq!(exact.colors[i][3], colors[j][3]);
            checked += 1;
        }
        assert!(checked > 0);
    }

    #[test]
    fn horizon_tile_sizes_follow_16_shift_level() {
        let l0 = LodSectionKey {
            level: 0,
            x: 1,
            y: 0,
            z: -2,
        };
        let l5 = LodSectionKey { level: 5, ..l0 };
        assert_eq!(l0.cell_size(), 1.0);
        assert_eq!(l0.span(), 16.0);
        assert_eq!(l5.cell_size(), 32.0);
        assert_eq!(l5.span(), 512.0);
        let tile = l5.to_horizon_tile().unwrap();
        assert_eq!(
            tile,
            HorizonTile {
                x: 512,
                z: -1024,
                stride: 32
            }
        );
        assert_eq!(LodSectionKey::from_horizon_tile(tile), l5);
    }

    #[test]
    fn horizon_plan_matches_8x_side_split_and_nearest_first_order() {
        let camera = [96, -48];
        let tiles = horizon_plan(camera, 8, 64);
        assert!(!tiles.is_empty());

        let mut prev_reach = 0i64;
        for tile in &tiles {
            let size = i64::from(tile.size());
            let dx = horizon_gap(i64::from(camera[0]), i64::from(tile.x), size);
            let dz = horizon_gap(i64::from(camera[1]), i64::from(tile.z), size);
            let reach = dx * dx + dz * dz;
            assert!(
                reach >= prev_reach,
                "horizon_plan must emit tiles nearest-first ({reach} < {prev_reach})"
            );
            prev_reach = reach;

            let dist = (reach as f64).sqrt() as i64;
            if tile.stride > 1 {
                assert!(
                    dist >= size * HORIZON_SPLIT_MULTIPLIER && dist >= 8 * 16 + 16,
                    "coarser tile {:?} should have split at distance {dist}",
                    tile
                );
            }
        }
    }

    #[test]
    fn horizon_selection_excludes_inner_exact_chunks_and_stays_in_range() {
        let selection = build_selection(Vec2::new(96.0, 96.0), 10, 152.0);
        assert!(!selection.targets.is_empty());
        assert!(
            selection
                .targets
                .iter()
                .all(|key| (SURFACE_MIN_LEVEL..=SURFACE_MAX_LEVEL).contains(&key.level))
        );
        for key in &selection.targets {
            let (ox, oz) = key.origin_blocks();
            let size = (TILE_COLUMNS as i64) << key.level;
            let strictly_inside =
                ox >= 96 - 152 && ox + size <= 96 + 152 && oz >= 96 - 152 && oz + size <= 96 + 152;
            assert!(
                !strictly_inside,
                "tile {:?} should be culled inside exact square",
                key
            );
        }
    }

    #[test]
    fn cached_coverage_matches_full_traversal_during_streaming() {
        use std::time::Duration;
        let mut full_time = Duration::ZERO;
        let mut cached_time = Duration::ZERO;
        let mut rounds = 0;
        for (eye, distance) in [(Vec2::new(103.5, 89.5), 10), (Vec2::new(-1024.5, -0.25), 5)] {
            let mut plan = build_selection(eye, distance, (distance * 16 - 8) as f32);
            let mut keys: Vec<_> = plan
                .active
                .iter()
                .copied()
                .filter(|k| usable(&plan, k))
                .collect();
            order_tiles(&mut keys, &plan, None);
            keys.reverse();
            let mut resident = HashMap::new();
            let mut expected = vec![];
            let mut actual = vec![];
            for batch in keys.chunks(48) {
                for &k in batch {
                    resident.insert(
                        k,
                        ResidentNode {
                            land: None,
                            cutout: None,
                            water: None,
                            visible: false,
                            last_used_frame: 1,
                        },
                    );
                }
                let t = Instant::now();
                for &k in batch {
                    plan.invalidate_root(k);
                }
                let result = plan.resolve_batch(&resident, &mut actual);
                cached_time += t.elapsed();
                let t = Instant::now();
                expected.clear();
                let mut fallbacks = 0;
                let mut complete = true;
                for &root in &plan.roots {
                    complete &=
                        resolve_visible(root, &plan, &resident, &mut expected, &mut fallbacks);
                }
                full_time += t.elapsed();
                rounds += 1;
                assert_eq!(result, (complete, fallbacks));
                assert_eq!(actual, expected);
            }
            assert_eq!(actual.len(), plan.targets.len());
        }
        println!(
            "ECS_LOD batches={rounds} full_us={} cached_us={}",
            full_time.as_micros(),
            cached_time.as_micros()
        );
    }

    fn demand_camera(
        eye: Vec3,
        yaw: f32,
        pitch: f32,
        degrees: f32,
        height: u32,
    ) -> crate::visual::VisualFrame {
        let rotation = Quat::from_euler(EulerRot::YXZ, yaw, pitch, 0.);
        let view = Mat4::from_rotation_translation(rotation, eye).inverse();
        let projection =
            bevy::math::proj::perspective_infinite_reverse(degrees.to_radians(), 16. / 9., 0.1);
        crate::visual::VisualFrame {
            eye,
            view,
            projection,
            view_proj: projection * view,
            forward: rotation * Vec3::NEG_Z,
            up: rotation * Vec3::Y,
            frame_id: 1,
            viewport: UVec2::new(height * 16 / 9, height),
            fov_y_radians: degrees.to_radians(),
            ..default()
        }
    }

    #[test]
    #[ignore = "runs the 1080p camera plan on WGPU with clear reverse-Z depth"]
    fn adaptive_view_replay() {
        let eye = Vec3::new(103.5, 104., 89.5);
        let frame = demand_camera(eye, -2.35, -0.5, 75., 1080);
        let demand = Demand::new(&frame).unwrap();
        let mut s = plan_view(eye.xz(), 10, 152., Some(demand));
        let before = s.targets.clone();
        let t = Tree::new(&s).unwrap();
        use wgpu::{util::DeviceExt, *};
        let instance = Instance::default();
        let adapter =
            bevy::tasks::block_on(instance.request_adapter(&RequestAdapterOptions::default()))
                .unwrap();
        let (dev, q) =
            bevy::tasks::block_on(adapter.request_device(&DeviceDescriptor::default())).unwrap();
        let module = dev.create_shader_module(ShaderModuleDescriptor {
            label: None,
            source: ShaderSource::Wgsl(include_str!("mesh_shader/horizon.wgsl").into()),
        });
        let pipeline = dev.create_compute_pipeline(&ComputePipelineDescriptor {
            label: None,
            layout: None,
            module: &module,
            entry_point: Some("traverse"),
            compilation_options: default(),
            cache: None,
        });
        let tex = dev.create_texture(&TextureDescriptor {
            label: None,
            size: Extent3d {
                width: 960,
                height: 540,
                depth_or_array_layers: 1,
            },
            mip_level_count: 10,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: TextureFormat::R32Float,
            usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let floats = |v: &[f32]| v.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>();
        let init = |usage, bytes: &[u8]| {
            dev.create_buffer_init(&util::BufferInitDescriptor {
                label: None,
                contents: bytes,
                usage,
            })
        };

        let camera = init(
            BufferUsages::UNIFORM,
            &floats(&frame.view_proj.to_cols_array()),
        );
        let tree = init(BufferUsages::STORAGE, bytemuck::cast_slice(&t.words));
        let size = t.feedback_words() * 4;
        let out = init(
            BufferUsages::STORAGE | BufferUsages::COPY_SRC | BufferUsages::COPY_DST,
            &vec![0; size],
        );
        let read = init(
            BufferUsages::COPY_DST | BufferUsages::MAP_READ,
            &vec![0; size],
        );
        let view = tex.create_view(&default());
        let bindings = [
            camera.as_entire_binding(),
            BindingResource::TextureView(&view),
            tree.as_entire_binding(),
            out.as_entire_binding(),
        ];
        let group = dev.create_bind_group(&BindGroupDescriptor {
            label: None,
            layout: &pipeline.get_bind_group_layout(0),
            entries: &bindings
                .into_iter()
                .enumerate()
                .map(|(i, resource)| BindGroupEntry {
                    binding: i as u32,
                    resource,
                })
                .collect::<Vec<_>>(),
        });
        let mut enc = dev.create_command_encoder(&default());
        enc.clear_buffer(&out, 0, None);
        {
            let mut pass = enc.begin_compute_pass(&default());
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(t.words[0][7].div_ceil(32), 1, 1);
        }
        enc.copy_buffer_to_buffer(&out, 0, &read, 0, size as u64);
        q.submit([enc.finish()]);
        read.slice(..).map_async(MapMode::Read, |r| r.unwrap());
        dev.poll(PollType::wait_indefinitely()).unwrap();
        let bytes = read.slice(..).get_mapped_range().unwrap();

        let scores: Vec<u32> = bytemuck::cast_slice(&bytes).to_vec();
        let votes = scores[..8].iter().filter(|&&v| v != 0).count();
        assert!(
            scores[..8]
                .windows(2)
                .all(|pair| pair[0] > pair[1] || pair[0] == 0 && pair[1] == 0)
        );
        println!(
            "LOD_FEEDBACK old_bytes={} compact_bytes={size}",
            t.words.len() * 4
        );
        t.result.set(scores).unwrap();
        drop(bytes);
        read.unmap();
        let world = super::World::new(11, "lush", 10);
        let snap = world.surfaces.snapshot();
        let atlas = TileAtlas::new(&crate::textures::Atlas::build());
        let n = t.refine(&mut s, &snap, eye.xz(), |_| {});
        let count = |a: &HashSet<LodSectionKey>, b: &HashSet<LodSectionKey>| {
            let mut all = 0;
            let mut visible = 0;
            let mut meshes = 0;
            for &key in a.difference(b) {
                let (l, c, w) = indexed_tile(&world.g, &snap, &atlas, key);
                for m in [l, c, w].into_iter().flatten() {
                    let triangles = m.indices().unwrap().len() / 3;
                    all += triangles;
                    let bb = key.curved_mesh_bounds(m.get_aabb().unwrap());
                    if demand
                        .frustum
                        .intersects_aabb(bb.min().to_array(), bb.max().to_array())
                    {
                        visible += triangles;
                        meshes += 1;
                    }
                }
            }
            (all, visible, meshes)
        };
        println!(
            "ADAPTIVE_VIEW votes={votes} promoted={n} old={:?} new={:?}",
            count(&before, &s.targets),
            count(&s.targets, &before)
        );
        let (_, visible, meshes) = count(&s.targets, &before);
        assert!(visible > 0 && meshes >= n);
        assert!((1..=8).contains(&n));
        assert_eq!(s.targets.len(), before.len() + 3 * n);
    }
    #[test]
    fn demand_keeps_visible_detail_shadows_and_turn_coverage() {
        let mut total = [0; 4];
        for (eye, radius, pitch) in [
            (Vec3::new(103.5, 104., 89.5), 10, -0.50),
            (Vec3::new(-1024.5, 71., -0.25), 5, 0.),
            (Vec3::new(40., 340., 180.), 32, -0.85),
        ] {
            let exact = (radius * 16 - 8) as f32;
            let old = build_selection(eye.xz(), radius, exact);
            let jobs = |s: &Selection| s.active.iter().filter(|k| usable(s, k)).count();
            let mut last_queue = vec![];
            for n in 0..8 {
                let yaw = -2.35 + n as f32 * std::f32::consts::FRAC_PI_4;
                let camera = demand_camera(eye, yaw, pitch, 75., 1080);
                let d = Demand::new(&camera).unwrap();
                let plan = plan_view(eye.xz(), radius, exact, Some(d));
                assert_eq!(old.roots, plan.roots);
                assert!(plan.active.is_subset(&old.active));
                let mut queue: Vec<_> = plan
                    .active
                    .iter()
                    .copied()
                    .filter(|k| usable(&plan, k))
                    .collect();
                order_tiles(&mut queue, &plan, Some(d.frustum));
                let final_tiles = coverage_after(&plan, &queue, queue.len()).unwrap();
                assert_eq!(final_tiles.len(), plan.targets.len());
                if !last_queue.is_empty() {
                    // New view, no new jobs completed yet.
                    assert!(coverage_after(&plan, &last_queue, last_queue.len()).is_some());
                }
                last_queue = queue;
                for delta in [-0.115, 0., 0.115] {
                    let other = demand_camera(eye, yaw + delta, pitch, 75., 1080);
                    let f = Demand::new(&other).unwrap().frustum;
                    for &k in &old.targets {
                        let b = k.curved_bounds();
                        if k.level <= 1 || f.intersects_aabb(b.min().to_array(), b.max().to_array())
                        {
                            assert!(
                                plan.targets.contains(&k),
                                "missing {k:?}, {eye:?}, {yaw}, {delta}"
                            );
                        }
                    }
                }
                let counts = [
                    old.targets.len(),
                    plan.targets.len(),
                    jobs(&old),
                    jobs(&plan),
                ];
                for (v, c) in total.iter_mut().zip(counts) {
                    *v += c;
                }
                println!(
                    "LOD_DEMAND radius={radius} yaw={n} leaves={} demand={} jobs={} issued={}",
                    counts[0], counts[1], counts[2], counts[3]
                );
            }
        }
        println!("LOD_TOTAL {total:?}");
        assert!(total[3] * 100 < total[2] * 85);
    }

    #[test]
    fn demand_zoom_adds_detail_and_invalidates_idle_plan() {
        let eye = Vec3::new(106., 76., -100.);
        let make = |yaw, fov, height| Demand::new(&demand_camera(eye, yaw, 0., fov, height));
        let normal = make(0., 75., 1080);
        assert!(!Demand::changed(normal, make(0.05, 75., 1080)));
        assert!(Demand::changed(normal, make(0.2, 75., 1080)));
        assert!(Demand::changed(normal, make(0., 50., 1080)));
        assert!(Demand::changed(normal, make(0., 75., 2160)));
        assert!(Demand::new(&default()).is_none());
        let old = build_selection(eye.xz(), 10, 152.);
        for d in [make(0., 50., 1080), make(0., 75., 2160)] {
            let plan = plan_view(eye.xz(), 10, 152., d);
            let f = d.unwrap().frustum;
            let mut refined = 0;
            for &k in &old.targets {
                let b = k.curved_bounds();
                if f.intersects_aabb(b.min().to_array(), b.max().to_array()) {
                    assert!(plan.active.contains(&k));
                    if plan.split.contains(&k) {
                        refined += 1;
                        assert!(demand::extra_detail(k.level));
                        assert!(k.children_2d().iter().all(|c| plan.targets.contains(c)));
                    }
                }
            }
            println!(
                "LOD_DETAIL refined={refined} targets={} old={}",
                plan.targets.len(),
                old.targets.len()
            );
            assert!(refined > 0);
        }
    }
    #[test]
    #[ignore = "builds every resident mesh in a 512-chunk horizon"]
    fn demand_mesh_workload() {
        let world = World::new(11, "lush", 10);
        let atlas = TileAtlas::new(&crate::textures::Atlas::build());
        let snapshot = world.surfaces.snapshot();
        let eye = Vec3::new(103.5, 104., 89.5);
        let camera = demand_camera(eye, -2.35, -0.5, 75., 1080);
        let demand = Demand::new(&camera).unwrap();
        let old = build_selection(eye.xz(), 10, 152.);
        let new = plan_view(eye.xz(), 10, 152., Some(demand));
        let mut counters = [[0usize; 5]; 2];
        let mut seen: [HashSet<(LodSectionKey, usize)>; 2] =
            [HashSet::default(), HashSet::default()];
        for &key in old.active.union(&new.active) {
            if !usable(&old, &key) && !usable(&new, &key) {
                continue;
            }
            let (land, cutout, water) =
                mesh_tile(&world.g, &snapshot, &atlas.atlas, key, Some(&atlas.cutouts));
            for (bucket, mesh) in [land, cutout, water].into_iter().enumerate() {
                let Some(mesh) = mesh else { continue };
                let b = key.curved_mesh_bounds(mesh.get_aabb().unwrap());
                let triangles = mesh.indices().unwrap().len() / 3;
                for (i, plan) in [&old, &new].into_iter().enumerate() {
                    if !usable(plan, &key) {
                        continue;
                    }
                    counters[i][0] += 1;
                    counters[i][1] += triangles;
                    if !plan.targets.contains(&key) {
                        continue;
                    }
                    counters[i][2] += triangles;
                    if demand
                        .frustum
                        .intersects_aabb(b.min().to_array(), b.max().to_array())
                    {
                        seen[i].insert((key, bucket));
                        counters[i][3] += 1;
                        counters[i][4] += triangles;
                    }
                }
            }
        }
        println!(
            "LOD_MESH [resident meshes, resident triangles, target triangles, in-view meshes, in-view triangles] {counters:?}"
        );
        assert!(counters[1][1] < counters[0][1]);
        assert_eq!(seen[0], seen[1]);
        assert_eq!(counters[0][4], counters[1][4]);
    }

    // One cold camera plus a reverse turn. Run individually on an idle
    // machine. Count the same generated tile once for each plan needing it,
    // avoiding order-dependent differences in worker time for shared keys.
    #[test]
    #[ignore = "times mesh construction and meshlet preparation for a full view"]
    fn demand_streaming_profile() {
        use std::time::Duration;
        let world = World::new(11, "lush", 10);
        let atlas = TileAtlas::new(&crate::textures::Atlas::build());
        let snapshot = world.surfaces.snapshot();
        let eye = Vec3::new(103.5, 104., 89.5);
        let view = |angle, height| Demand::new(&demand_camera(eye, angle, -0.5, 75., height));
        let plans = [
            None,
            view(-2.35, 1080),
            view(-2.35 + std::f32::consts::PI, 1080),
            view(-2.35, 2160),
        ]
        .map(|d| plan_view(eye.xz(), 10, 152., d));
        let mut keys: Vec<_> = plans
            .iter()
            .flat_map(|s| s.active.iter().copied().filter(|k| usable(s, k)))
            .collect();
        keys.sort_unstable();
        keys.dedup();
        let mut costs = [[Duration::ZERO; 2]; 5];
        let mut counts = [0usize; 5];
        for key in keys {
            let start = Instant::now();
            let (land, cutout, water) =
                mesh_tile(&world.g, &snapshot, &atlas.atlas, key, Some(&atlas.cutouts));
            let generated = start.elapsed();
            let start = Instant::now();
            for (n, mesh) in [land, cutout, water].into_iter().enumerate() {
                let Some(mut mesh) = mesh else { continue };
                let bounds = key.curved_mesh_bounds(mesh.get_aabb().unwrap());
                if key.level <= VOXEL_LEVEL {
                    crate::mesh_shader::meshlet::prepare(&mut mesh, n != 2);
                }
                std::hint::black_box((mesh, bounds));
            }
            let prepared = start.elapsed();
            let needed = |i: usize| usable(&plans[i], &key);
            for (i, include) in [
                needed(0),
                needed(1),
                needed(2),
                needed(3),
                needed(2) && !needed(1),
            ]
            .into_iter()
            .enumerate()
            {
                if include {
                    counts[i] += 1;
                    costs[i][0] += generated;
                    costs[i][1] += prepared;
                }
            }
        }
        for (i, name) in ["full", "1080p", "reverse", "2160p", "reverse_new"]
            .into_iter()
            .enumerate()
        {
            println!(
                "LOD_WORK {name} jobs={} generate_us={} prepare_us={}",
                counts[i],
                costs[i][0].as_micros(),
                costs[i][1].as_micros()
            );
        }
        assert!(counts[1] < counts[0]);
        assert!(counts[1] + counts[4] <= counts[0]);
    }
    fn coverage_after(
        selection: &Selection,
        queue: &[LodSectionKey],
        count: usize,
    ) -> Option<Vec<LodSectionKey>> {
        let resident = queue
            .iter()
            .rev()
            .take(count)
            .map(|&key| {
                (
                    key,
                    ResidentNode {
                        land: None,
                        cutout: None,
                        water: None,
                        visible: false,
                        last_used_frame: 1,
                    },
                )
            })
            .collect();
        let mut visible = Vec::new();
        let mut fallbacks = 0;
        for &root in &selection.roots {
            if !resolve_visible(root, selection, &resident, &mut visible, &mut fallbacks) {
                return None;
            }
        }
        Some(visible)
    }

    #[test]
    fn cold_start_covers_horizon_before_refining_and_finishes_at_exact_targets() {
        for (eye, radius) in [
            (Vec2::new(-478., 655.), 3),
            (Vec2::ZERO, 0),
            (Vec2::new(105., -55.), 16),
        ] {
            let selection = build_selection(eye, radius, (radius * 16 - 8).max(0) as f32);
            let mut queue: Vec<_> = selection
                .active
                .iter()
                .copied()
                .filter(|k| usable(&selection, k))
                .collect();
            order_tiles(&mut queue, &selection, None);
            let mut shuffled = queue.clone();
            shuffled.reverse();
            order_tiles(&mut shuffled, &selection, None);
            assert_eq!(shuffled, queue);
            // Count the minimal cover independently. At a large exact radius
            // the perimeter needs more fine tiles than a fixed frame budget.
            fn required(key: LodSectionKey, s: &Selection) -> usize {
                if !s.active.contains(&key) {
                    return 0;
                }
                if !s.split.contains(&key) || !s.overlaps_exact.contains(&key) {
                    return 1;
                }
                key.children_2d()
                    .into_iter()
                    .map(|child| required(child, s))
                    .sum()
            }
            let count = selection
                .roots
                .iter()
                .map(|&k| required(k, &selection))
                .sum();
            assert!(coverage_after(&selection, &queue, count).is_some());
            assert!(coverage_after(&selection, &queue, count - 1).is_none());
            let visible = coverage_after(&selection, &queue, queue.len()).unwrap();
            assert_eq!(visible.len(), selection.targets.len());
            assert!(visible.iter().all(|k| selection.targets.contains(k)));
        }
    }

    #[test]
    fn larger_projected_cells_take_priority_and_siblings_stay_together() {
        let small = LodSectionKey {
            level: 1,
            x: 5,
            ..default()
        };
        let large = LodSectionKey {
            level: 4,
            x: 3,
            ..default()
        };
        let mut selection = Selection::default();
        selection.reach.insert(small, 140 * 140);
        selection.reach.insert(large, 700 * 700);
        let mut queue = small.children_2d().to_vec();
        queue.extend(large.children_2d());
        order_tiles(&mut queue, &selection, None);
        for _ in 0..4 {
            assert_eq!(queue.pop().unwrap().level, 3);
        }
        assert!(queue.iter().all(|k| k.level == 0));
    }

    #[test]
    fn loaded_child_stays_visible_while_parent_and_siblings_stream() {
        let root = LodSectionKey {
            level: 1,
            ..Default::default()
        };
        let children = root.children_2d();
        let mut selection = Selection::default();
        selection.active.extend(children);
        selection.active.insert(root);
        selection.split.insert(root);
        let resident = HashMap::from([(
            children[0],
            ResidentNode {
                land: None,
                cutout: None,
                water: None,
                visible: false,
                last_used_frame: 1,
            },
        )]);
        let mut visible = Vec::new();
        let mut fallbacks = 0;
        assert!(!resolve_visible(
            root,
            &selection,
            &resident,
            &mut visible,
            &mut fallbacks
        ));
        assert_eq!(visible, vec![children[0]]);
        assert_eq!(fallbacks, 0);
    }

    #[test]
    fn parent_fallback_covers_when_children_are_not_resident() {
        let selection = build_selection(Vec2::new(0.0, 0.0), 8, 120.0);
        assert!(!selection.roots.is_empty());

        let mut ecs_world = bevy::ecs::world::World::new();
        let mut assets = Assets::<Mesh>::default();
        let mut resident = HashMap::new();
        for &root in &selection.roots {
            resident.insert(
                root,
                ResidentNode {
                    land: Some((
                        ecs_world.spawn_empty().id(),
                        assets.add(Mesh::from(Cuboid::new(1.0, 1.0, 1.0))),
                    )),
                    cutout: None,
                    water: None,
                    visible: false,
                    last_used_frame: 1,
                },
            );
        }

        let mut visible = Vec::new();
        let mut fallbacks = 0;
        for &root in &selection.roots {
            let ok = resolve_visible(root, &selection, &resident, &mut visible, &mut fallbacks);
            if selection.overlaps_exact.contains(&root) {
                assert!(
                    !ok,
                    "root overlapping exact chunks must not render as a coarse fallback slab"
                );
            } else {
                assert!(
                    ok,
                    "non-overlapping resident root must cover its horizon area"
                );
            }
        }
        let non_overlapping = selection
            .roots
            .iter()
            .filter(|&r| !selection.overlaps_exact.contains(r))
            .count();
        assert_eq!(visible.len(), non_overlapping);
        let expected_fallbacks = selection
            .roots
            .iter()
            .filter(|&r| selection.split.contains(r) && !selection.overlaps_exact.contains(r))
            .count();
        assert_eq!(fallbacks, expected_fallbacks);
    }

    #[test]
    fn menu_cleanup_releases_resident_mesh_handles() {
        let mut assets = Assets::<Mesh>::default();
        let handle = assets.add(Mesh::from(Cuboid::new(1.0, 1.0, 1.0)));
        let cutout_handle = assets.add(Mesh::from(Cuboid::new(1., 1., 1.)));
        let water_handle = assets.add(Mesh::from(Cuboid::new(1.0, 1.0, 1.0)));
        let mut ecs_world = bevy::ecs::world::World::new();
        let entity = ecs_world.spawn_empty().id();
        let water_entity = ecs_world.spawn_empty().id();
        let key = LodSectionKey {
            level: 0,
            x: 0,
            y: 0,
            z: 0,
        };
        let mut runtime = LodRuntime {
            world_epoch: Some(4),
            ..Default::default()
        };
        runtime.nodes.insert(
            key,
            ResidentNode {
                land: Some((entity, handle.clone())),
                cutout: Some((ecs_world.spawn_empty().id(), cutout_handle.clone())),
                water: Some((water_entity, water_handle.clone())),
                visible: true,
                last_used_frame: 7,
            },
        );

        runtime.release_after_world(&mut assets);

        assert!(runtime.nodes.is_empty());
        assert_eq!(runtime.world_epoch, None);
        assert!(assets.get(&handle).is_none());
        assert!(assets.get(&water_handle).is_none());
        assert!(assets.get(&cutout_handle).is_none());
    }
}
