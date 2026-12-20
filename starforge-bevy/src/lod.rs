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
//!      reflection shader (`assets/shaders/lod_water_reflection.wgsl`).

use std::collections::{HashMap, HashSet};
use std::time::Instant;

use bevy::asset::RenderAssetUsages;
use bevy::camera::visibility::NoFrustumCulling;
use bevy::light::NotShadowCaster;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;

use crate::materials::TerrainMaterials;
use crate::player::Player;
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
/// Cap root level at 6 (`span = 1024m`, `stride = 64m`) so even coarse fallback
/// tiles retain crisp coastlines, islands, and mountain silhouettes.
const SURFACE_MAX_LEVEL: u8 = 6;
const LOD_RADIUS: f32 = (HORIZON_DISTANCE_CHUNKS * TILE_COLUMNS as u32) as f32;
/// Steady-state per-frame build budget; bursts to 48 during initial load / teleport.
const BUILD_BUDGET_PER_FRAME: usize = 64;
const BURST_BUILD_BUDGET: usize = 160;
const EVICT_AFTER_FRAMES: u64 = 900;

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
pub struct LodMesh;

struct ResidentNode {
    land: Option<(Entity, Handle<Mesh>)>,
    water: Option<(Entity, Handle<Mesh>)>,
    visible: bool,
    last_used_frame: u64,
}

impl ResidentNode {
    fn handle_count(&self) -> usize {
        usize::from(self.land.is_some()) + usize::from(self.water.is_some())
    }

    fn despawn(self, commands: &mut Commands, meshes: &mut Assets<Mesh>) {
        if let Some((entity, mesh)) = self.land {
            commands.entity(entity).despawn();
            meshes.remove(&mesh);
        }
        if let Some((entity, mesh)) = self.water {
            commands.entity(entity).despawn();
            meshes.remove(&mesh);
        }
    }

    fn release_handles(self, meshes: &mut Assets<Mesh>) {
        if let Some((_, mesh)) = self.land {
            meshes.remove(&mesh);
        }
        if let Some((_, mesh)) = self.water {
            meshes.remove(&mesh);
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
    scratch_visible: Vec<LodSectionKey>,
    scratch_visible_set: HashSet<LodSectionKey>,
    scratch_stale: Vec<LodSectionKey>,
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
        self.scratch_visible.clear();
        self.scratch_visible_set.clear();
        self.scratch_stale.clear();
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
        self.scratch_visible.clear();
        self.scratch_visible_set.clear();
        self.scratch_stale.clear();
    }
}

fn cleanup_lod_runtime(mut runtime: ResMut<LodRuntime>, mut meshes: ResMut<Assets<Mesh>>) {
    runtime.release_after_world(&mut meshes);
}

#[derive(Default)]
struct Selection {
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

    if exact_radius > 0
        && ox < camera[0] + exact_radius
        && ox + size > camera[0] - exact_radius
        && oz < camera[1] + exact_radius
        && oz + size > camera[1] - exact_radius
    {
        selection.overlaps_exact.insert(key);
    }

    selection.active.insert(key);
    selection.reach.insert(key, reach);

    let distance = (reach as f64).sqrt() as i64;
    if key.level > SURFACE_MIN_LEVEL
        && (distance < detail_blocks + 16 || distance < size * HORIZON_SPLIT_MULTIPLIER)
    {
        selection.split.insert(key);
        for child in key.children_2d() {
            select_horizon_node(child, camera, detail_blocks, exact_radius, range, selection);
        }
    } else {
        selection.targets.insert(key);
    }
}

fn build_selection(player: Vec2, detail_chunks: i32, exact_radius: f32) -> Selection {
    let mut selection = Selection::default();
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
    visible.truncate(start);
    if resident.contains_key(&key) {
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

/// Deterministic distant tree canopy elevation & foliage tint so forested hills
/// display authentic treeline silhouettes instead of bare flat plains.
fn distant_canopy(
    world_x: f32,
    world_z: f32,
    qh: f32,
    sea_y: f32,
    biome_key: &str,
    stride: f32,
) -> Option<(f32, [f32; 3])> {
    if !matches!(
        biome_key,
        "lush" | "forest" | "jungle" | "frozen" | "taiga" | "alien"
    ) {
        return None;
    }
    if qh < sea_y + 2.0 || qh > sea_y + 25.0 {
        return None;
    }
    // Coarse forest grove envelope (~64m cells) so trees cluster into realistic groves.
    let gx = (world_x / 48.0).floor() as i32;
    let gz = (world_z / 48.0).floor() as i32;
    let grove = (hash_u32(gx, gz, 0x5EED_7711) & 0xFF) as f32 / 255.0;
    if grove < 0.32 {
        return None;
    }
    // Fine tree crown placement at column resolution.
    let tx = (world_x / stride.max(2.0)).floor() as i32;
    let tz = (world_z / stride.max(2.0)).floor() as i32;
    let r = (hash_u32(tx, tz, 0x91E3_4421) & 0xFF) as f32 / 255.0;
    let density = if biome_key == "frozen" { 0.42 } else { 0.54 };
    if r > density {
        return None;
    }
    let h_boost = if stride <= 8.0 {
        2.0 + ((hash_u32(tx, tz, 0x3311_9900) & 3) as f32)
    } else {
        0.0
    };
    let shade = 0.78 + ((hash_u32(tx, tz, 0x7722_1188) & 7) as f32) * 0.04;
    let base_foliage = match biome_key {
        "frozen" | "taiga" => [0.045, 0.115, 0.065],
        "alien" => [0.06, 0.22, 0.18],
        _ => {
            if (hash_u32(tx, tz, 0x55AA_1234) & 3) == 0 {
                // Warm sunlit birch / olive crown accent
                [0.14, 0.24, 0.055]
            } else {
                // Deep lush forest green crown
                [0.055, 0.175, 0.048]
            }
        }
    };
    Some((
        h_boost,
        [
            (base_foliage[0] * shade).min(1.0),
            (base_foliage[1] * shade).min(1.0),
            (base_foliage[2] * shade).min(1.0),
        ],
    ))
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
    mesh.insert_indices(Indices::U32(indices));
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
    mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, colors);
    Some(mesh)
}

/// Builds dual-bucket Horizon `16×16` voxel-column meshes:
/// - `land`: crisp flat-shaded terrain + forest canopies + alpine snow/rock +
///   earthy brown/granite vertical cliff walls + perimeter skirts.
/// - `water`: greedy-merged reflective ocean/lake surface with shallow
///   turquoise-aqua coastal reefs transitioning to deep sapphire ocean.
fn build_horizon_tile_meshes(
    world: &World,
    atlas: &crate::textures::Atlas,
    key: LodSectionKey,
) -> (Option<Mesh>, Option<Mesh>) {
    let cols = TILE_COLUMNS;
    let grid = cols + 2; // 18x18: 16x16 interior + 1-column neighbor halo
    let stride = key.cell_size();
    let span = key.span();
    let origin_x = key.x as f32 * span;
    let origin_z = key.z as f32 * span;
    let sea_y = world.g.sea() as f32;
    let biome = world.g.biome;
    let has_water_level = !biome.dry || biome.lava;
    let tile_col_x0 = key.x * cols as i32;
    let tile_col_z0 = key.z * cols as i32;

    let mut land_h = vec![0.0f32; grid * grid];
    let mut land_col = vec![[1.0f32; 4]; grid * grid];
    let mut is_canopy = vec![false; grid * grid];
    let mut is_water = vec![false; grid * grid];
    let mut water_col = vec![[0.02f32, 0.12, 0.24, 1.0]; grid * grid];

    for gz in 0..grid {
        let cz = gz as i32 - 1;
        let wz = origin_z + (cz as f32 + 0.5) * stride;
        for gx in 0..grid {
            let cx = gx as i32 - 1;
            let wx = origin_x + (cx as f32 + 0.5) * stride;
            let raw_ground = world.g.height_at(wx.floor(), wz.floor()) as f32;
            let (raw_h, mut color) = world::far_surface_sample(world, atlas, wx, wz);
            let qh = raw_h.floor();
            let idx = gz * grid + gx;

            if has_water_level && raw_ground < sea_y {
                // Ocean / lake column: place reflective water at sea level with
                // shallow turquoise reef -> deep sapphire navy gradient by depth.
                is_water[idx] = true;
                let depth = (sea_y - raw_ground).max(0.0);
                if biome.lava {
                    water_col[idx] = [0.92, 0.26, 0.03, 1.0];
                } else {
                    let shallow_reef = [0.065, 0.44, 0.42];
                    let mid_teal = [0.025, 0.22, 0.30];
                    let deep_navy = [0.012, 0.055, 0.145];
                    let rgb = if depth < 4.5 {
                        lerp_rgb(shallow_reef, mid_teal, depth / 4.5)
                    } else {
                        lerp_rgb(mid_teal, deep_navy, ((depth - 4.5) / 10.0).min(1.0))
                    };
                    water_col[idx] = [rgb[0], rgb[1], rgb[2], 1.0];
                }
                // Keep submerged seabed slightly below water so coastal cliffs drop cleanly.
                land_h[idx] = raw_ground.floor() - 0.15;
                land_col[idx] = [0.22, 0.20, 0.14, 1.0];
            } else {
                let mut y = qh - 0.15;
                // Warm coastal sandy beaches right at the waterline (matches aerial archipelago reference)
                if has_water_level
                    && !biome.lava
                    && biome.key != "frozen"
                    && raw_ground >= sea_y
                    && raw_ground <= sea_y + 1.5
                {
                    let g = column_grain(tile_col_x0 + cx, tile_col_z0 + cz);
                    color = [
                        (0.64 * g).min(1.0),
                        (0.56 * g).min(1.0),
                        (0.36 * g).min(1.0),
                        1.0,
                    ];
                } else if qh >= sea_y + 26.0 && !biome.lava && biome.key != "desert" {
                    let snow_t = ((qh - (sea_y + 26.0)) / 8.0).clamp(0.0, 1.0);
                    let rock = [0.24, 0.25, 0.27];
                    let snow = [0.76, 0.80, 0.86];
                    let rgb = lerp_rgb(rock, snow, snow_t);
                    color = [rgb[0], rgb[1], rgb[2], 1.0];
                } else if let Some((boost, canopy_rgb)) =
                    distant_canopy(wx, wz, qh, sea_y, biome.key, stride)
                {
                    y += boost;
                    color = [canopy_rgb[0], canopy_rgb[1], canopy_rgb[2], 1.0];
                    is_canopy[idx] = true;
                } else {
                    let g = column_grain(tile_col_x0 + cx, tile_col_z0 + cz);
                    color[0] = (color[0] * g).min(1.0);
                    color[1] = (color[1] * g).min(1.0);
                    color[2] = (color[2] * g).min(1.0);
                }
                land_h[idx] = y;
                land_col[idx] = color;
            }
        }
    }

    // ---- Bucket 1: Crisp flat-shaded Land Mesh ----
    let mut l_pos = Vec::with_capacity(cols * cols * 6);
    let mut l_nrm = Vec::with_capacity(cols * cols * 6);
    let mut l_col = Vec::with_capacity(cols * cols * 6);
    let mut l_idx = Vec::with_capacity(cols * cols * 9);

    let h_at = |gx: usize, gz: usize| land_h[gz * grid + gx];
    let c_at = |gx: usize, gz: usize| land_col[gz * grid + gx];
    let w_at = |gx: usize, gz: usize| is_water[gz * grid + gx];
    let can_at = |gx: usize, gz: usize| is_canopy[gz * grid + gx];

    // 1D greedy-merged top faces on non-water columns
    for cz in 0..cols {
        let gz = cz + 1;
        let z0 = origin_z + cz as f32 * stride;
        let z1 = z0 + stride;
        let mut cx = 0;
        while cx < cols {
            let gx = cx + 1;
            if w_at(gx, gz) {
                cx += 1;
                continue;
            }
            let y = h_at(gx, gz);
            let col = c_at(gx, gz);
            let mut end = cx + 1;
            while end < cols {
                let ngx = end + 1;
                if !w_at(ngx, gz)
                    && (h_at(ngx, gz) - y).abs() < 1e-3
                    && colors_mergeable(c_at(ngx, gz), col)
                {
                    end += 1;
                } else {
                    break;
                }
            }
            let x0 = origin_x + cx as f32 * stride;
            let x1 = origin_x + end as f32 * stride;
            push_quad(
                &mut l_pos,
                &mut l_nrm,
                &mut l_col,
                &mut l_idx,
                [x0, y, z0],
                [x0, y, z1],
                [x1, y, z1],
                [x1, y, z0],
                [0.0, 1.0, 0.0],
                col,
            );
            cx = end;
        }
    }

    // Face-culled vertical cliff/terrace walls + perimeter skirts on land columns
    let skirt_depth = (stride * 0.25).clamp(2.0, 8.0);
    let cliff_wall_color = |top: [f32; 4], drop: f32, canopy: bool, axis_shade: f32| -> [f32; 4] {
        if canopy {
            // Shaded foliage/understory skirt beneath forest canopy crowns
            let k = 0.78 * axis_shade;
            [top[0] * k, top[1] * k, top[2] * k, 1.0]
        } else if drop >= 2.0 {
            // Exposed warm terracotta-earth / granite cliff walls (like reference terraced hills)
            let earth = if biome.key == "volcanic" {
                [0.14, 0.14, 0.16]
            } else if biome.key == "frozen" {
                [0.34, 0.38, 0.44]
            } else if biome.key == "desert" {
                [0.44, 0.34, 0.20]
            } else {
                [0.24, 0.165, 0.105]
            };
            let blend = lerp_rgb([top[0] * 0.82, top[1] * 0.80, top[2] * 0.76], earth, 0.58);
            [
                blend[0] * axis_shade,
                blend[1] * axis_shade,
                blend[2] * axis_shade,
                1.0,
            ]
        } else {
            let k = 0.88 * axis_shade;
            [top[0] * k, top[1] * k * 0.97, top[2] * k * 0.94, 1.0]
        }
    };

    for cz in 0..cols {
        let gz = cz + 1;
        let z0 = origin_z + cz as f32 * stride;
        let z1 = z0 + stride;
        for cx in 0..cols {
            let gx = cx + 1;
            if w_at(gx, gz) {
                continue;
            }
            let x0 = origin_x + cx as f32 * stride;
            let x1 = x0 + stride;
            let y = h_at(gx, gz);
            let col = c_at(gx, gz);
            let canopy = can_at(gx, gz);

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
                let wc = cliff_wall_color(col, y - ny, canopy, 0.88);
                push_quad(
                    &mut l_pos,
                    &mut l_nrm,
                    &mut l_col,
                    &mut l_idx,
                    [x0, y, z0],
                    [x0, ny, z0],
                    [x0, ny, z1],
                    [x0, y, z1],
                    [-1.0, 0.0, 0.0],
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
                let wc = cliff_wall_color(col, y - ny, canopy, 0.94);
                push_quad(
                    &mut l_pos,
                    &mut l_nrm,
                    &mut l_col,
                    &mut l_idx,
                    [x1, y, z1],
                    [x1, ny, z1],
                    [x1, ny, z0],
                    [x1, y, z0],
                    [1.0, 0.0, 0.0],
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
                let wc = cliff_wall_color(col, y - ny, canopy, 0.84);
                push_quad(
                    &mut l_pos,
                    &mut l_nrm,
                    &mut l_col,
                    &mut l_idx,
                    [x1, y, z0],
                    [x1, ny, z0],
                    [x0, ny, z0],
                    [x0, y, z0],
                    [0.0, 0.0, -1.0],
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
                let wc = cliff_wall_color(col, y - ny, canopy, 0.96);
                push_quad(
                    &mut l_pos,
                    &mut l_nrm,
                    &mut l_col,
                    &mut l_idx,
                    [x0, y, z1],
                    [x0, ny, z1],
                    [x1, ny, z1],
                    [x1, y, z1],
                    [0.0, 0.0, 1.0],
                    wc,
                );
            }
        }
    }

    // ---- Bucket 2: Greedy-Merged Reflective Ocean/Lake Water Mesh ----
    let mut w_pos = Vec::new();
    let mut w_nrm = Vec::new();
    let mut w_col = Vec::new();
    let mut w_idx = Vec::new();
    let wy = sea_y - 0.18;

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
            let col = water_col[gz * grid + gx];
            let mut end = cx + 1;
            while end < cols {
                let ngx = end + 1;
                if w_at(ngx, gz) && colors_mergeable(water_col[gz * grid + ngx], col) {
                    end += 1;
                } else {
                    break;
                }
            }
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
            cx = end;
        }
    }

    (
        finish_mesh(l_pos, l_nrm, l_col, l_idx),
        finish_mesh(w_pos, w_nrm, w_col, w_idx),
    )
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
    if let Some((entity, _)) = node.land {
        commands.entity(entity).insert(vis);
    }
    if let Some((entity, _)) = node.water {
        commands.entity(entity).insert(vis);
    }
}

#[allow(clippy::too_many_arguments)]
pub fn hierarchical_lod_system(
    mut commands: Commands,
    settings: Res<Settings>,
    mode: Res<FlightMode>,
    player: Query<&Player>,
    world: Res<World>,
    epoch: Res<crate::visual::WorldEpoch>,
    atlas: Res<crate::textures::AtlasRes>,
    materials: Res<TerrainMaterials>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut runtime: ResMut<LodRuntime>,
    logging: Res<LodLogging>,
    visual_frame: Option<Res<crate::visual::VisualFrame>>,
    mut guards: Option<ResMut<crate::horizon_bridge::HorizonRuntimeGuards>>,
) {
    runtime.frame = runtime.frame.wrapping_add(1);
    if settings.lod_mode != LodMode::Hierarchical || !mode.ground_scene() {
        for node in runtime.nodes.values_mut() {
            set_node_visible(&mut commands, node, false);
        }
        runtime.coverage_ready = false;
        runtime.stats.visible_sections = 0;
        return;
    }
    let Ok(player) = player.single() else { return };
    let player_xz = player.pos.xz();
    if runtime.world_epoch != Some(epoch.0) {
        runtime.clear(&mut commands, &mut meshes);
        runtime.world_epoch = Some(epoch.0);
    }

    let detail_chunks = world.covered_radius.max(0);
    let exact_radius = (detail_chunks as f32 * crate::data::CHUNK as f32 - 8.0).max(0.0);
    let query_key = (
        (player_xz.x / 16.0).floor() as i32,
        (player_xz.y / 16.0).floor() as i32,
        detail_chunks,
    );
    if runtime.last_query == Some(query_key)
        && runtime.coverage_ready
        && !runtime.frame.is_multiple_of(30)
    {
        runtime.stats.generated_this_frame = 0;
        runtime.stats.build_ms = 0.0;
        return;
    }
    if runtime.last_query != Some(query_key) || runtime.cached_selection.is_none() {
        runtime.cached_selection = Some(build_selection(player_xz, detail_chunks, exact_radius));
        runtime.last_query = Some(query_key);
    }
    let Some(selection) = runtime.cached_selection.take() else {
        return;
    };
    let mut missing = std::mem::take(&mut runtime.scratch_missing);
    missing.clear();
    missing.extend(
        selection
            .active
            .iter()
            .copied()
            .filter(|key| !runtime.nodes.contains_key(key)),
    );

    let frustum = visual_frame.as_ref().map(|vf| {
        let f = starforge_cull::ViewFrustum::from_view_proj_cols(vf.view_proj.to_cols_array_2d());
        if let Some(g) = guards.as_deref_mut() {
            g.last_frustum = Some(f);
        }
        f
    });
    let in_view = |k: &LodSectionKey| -> bool {
        let Some(f) = frustum else { return true };
        let span = k.span();
        let x0 = k.x as f32 * span;
        let z0 = k.z as f32 * span;
        f.intersects_aabb([x0, -64.0, z0], [x0 + span, 320.0, z0 + span])
    };
    let root_set: HashSet<LodSectionKey> = selection.roots.iter().copied().collect();
    missing.sort_by_cached_key(|k| {
        let vis = in_view(k);
        let is_root = root_set.contains(k);
        let reach = selection.reach.get(k).copied().unwrap_or(i64::MAX);
        let near_in_view = vis && reach <= 1_800 * 1_800;
        // 1. In-view foreground/midground tiles (<1.8km) nearest-first so terrain hits 1m-4m detail immediately
        // 2. In-view distant roots for zero-void horizon coverage
        // 3. Remaining in-view tiles nearest-first, then off-screen tiles
        (
            !near_in_view,
            !(vis && is_root),
            !vis,
            reach,
            std::cmp::Reverse(k.level),
        )
    });

    let build_start = Instant::now();
    let mut generated = 0;
    let current_frame = runtime.frame;
    let budget = if runtime.nodes.len() < 480 {
        BURST_BUILD_BUDGET
    } else {
        BUILD_BUDGET_PER_FRAME
    };
    for key in missing.iter().take(budget).copied() {
        let (land_mesh, water_mesh) = build_horizon_tile_meshes(&world, &atlas.atlas, key);
        let land = land_mesh.map(|m| {
            let handle = meshes.add(m);
            let entity = commands
                .spawn((
                    Mesh3d(handle.clone()),
                    MeshMaterial3d(materials.lod.clone()),
                    Transform::IDENTITY,
                    Visibility::Hidden,
                    NotShadowCaster,
                    NoFrustumCulling,
                    LodMesh,
                    crate::InGame,
                ))
                .id();
            (entity, handle)
        });
        let water = water_mesh.map(|m| {
            let handle = meshes.add(m);
            let entity = commands
                .spawn((
                    Mesh3d(handle.clone()),
                    MeshMaterial3d(materials.lod_water.clone()),
                    Transform::IDENTITY,
                    Visibility::Hidden,
                    NotShadowCaster,
                    NoFrustumCulling,
                    LodMesh,
                    crate::InGame,
                ))
                .id();
            (entity, handle)
        });
        runtime.nodes.insert(
            key,
            ResidentNode {
                land,
                water,
                visible: false,
                last_used_frame: current_frame,
            },
        );
        generated += 1;
    }

    let mut visible = std::mem::take(&mut runtime.scratch_visible);
    visible.clear();
    let mut fallbacks = 0;
    let mut complete = true;
    for root in &selection.roots {
        complete &= resolve_visible(
            *root,
            &selection,
            &runtime.nodes,
            &mut visible,
            &mut fallbacks,
        );
    }
    let mut visible_set = std::mem::take(&mut runtime.scratch_visible_set);
    visible_set.clear();
    visible_set.extend(visible.iter().copied());
    let frame = runtime.frame;
    for (key, node) in &mut runtime.nodes {
        let show = visible_set.contains(key);
        set_node_visible(&mut commands, node, show);
        if selection.active.contains(key) || show {
            node.last_used_frame = frame;
        }
    }

    let mut stale = std::mem::take(&mut runtime.scratch_stale);
    stale.clear();
    stale.extend(
        runtime
            .nodes
            .iter()
            .filter_map(|(key, node)| {
                (frame.saturating_sub(node.last_used_frame) > EVICT_AFTER_FRAMES).then_some(*key)
            })
            .take(16),
    );
    for key in stale.drain(..) {
        if let Some(node) = runtime.nodes.remove(&key) {
            node.despawn(&mut commands, &mut meshes);
        }
    }

    runtime.coverage_ready = complete && !selection.roots.is_empty();
    runtime.stats = LodStats {
        target_sections: selection.targets.len(),
        resident_sections: runtime.nodes.len(),
        visible_sections: visible.len(),
        queued_sections: missing.len().saturating_sub(generated),
        generated_this_frame: generated,
        build_ms: build_start.elapsed().as_secs_f32() * 1_000.0,
        parent_fallbacks: fallbacks,
    };
    runtime.cached_selection = Some(selection);
    runtime.scratch_missing = missing;
    runtime.scratch_visible = visible;
    runtime.scratch_visible_set = visible_set;
    runtime.scratch_stale = stale;
    if logging.0 && runtime.frame.is_multiple_of(60) {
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
        app.init_resource::<LodRuntime>()
            .init_resource::<LodLogging>()
            .add_systems(
                Update,
                hierarchical_lod_system
                    .in_set(crate::schedule::GameSet::FarLod)
                    .before(crate::schedule::GameSet::FarMesh)
                    .run_if(in_state(crate::schedule::GameState::Playing)),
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
            .filter(|r| !selection.overlaps_exact.contains(r))
            .count();
        assert_eq!(visible.len(), non_overlapping);
        let expected_fallbacks = selection
            .roots
            .iter()
            .filter(|r| selection.split.contains(r) && !selection.overlaps_exact.contains(r))
            .count();
        assert_eq!(fallbacks, expected_fallbacks);
    }

    #[test]
    fn menu_cleanup_releases_resident_mesh_handles() {
        let mut assets = Assets::<Mesh>::default();
        let handle = assets.add(Mesh::from(Cuboid::new(1.0, 1.0, 1.0)));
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
    }
}
