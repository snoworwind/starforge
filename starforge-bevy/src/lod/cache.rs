//! Disposable, bounded disk store. No directory scans or IO on the
//! simulation thread. A collision replaces a slot, never its identity.
use super::*;
use std::{
    hash::{Hash, Hasher},
    io::Read,
    sync::atomic::{AtomicU64, Ordering},
};
use xxhash_rust::xxh3::{Xxh3, xxh3_128};
type Parts = (Option<Mesh>, Option<Mesh>, Option<Mesh>);
pub(super) const LIMIT: usize = 128 * 1024;
const RAW: usize = 2 * 1024 * 1024;
const SLOTS: u128 = 8192;
static WRITING: AtomicU64 = AtomicU64::new(0);

const DEFAULT_MIB: u64 = 256;
const MIB: u64 = 1024 * 1024;

// One scan on first use by a mesh worker. Count legacy files and leave
// oversized regions untouched. Water-fill the remaining space between the
// smaller pages so independent file locks enforce the same total budget.
pub(super) fn page_budget(root: &std::path::Path, budget: u64) -> std::io::Result<u64> {
    let mut sizes = [0u64; regions::TILE_PAGES as usize];
    let mut remaining = budget;
    match std::fs::read_dir(root) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Ok(budget / regions::TILE_PAGES);
        }
        Err(e) => return Err(e),
        Ok(files) => {
            for file in files {
                let file = file?;
                let meta = file.metadata()?;
                if !meta.is_file() {
                    continue;
                }
                let name = file.file_name();
                let page = name
                    .to_str()
                    .and_then(|n| n.strip_prefix("r1-"))
                    .and_then(|n| n.strip_suffix(".sfr"))
                    .and_then(|n| usize::from_str_radix(n, 16).ok())
                    .filter(|&i| {
                        i < sizes.len()
                            && name == std::ffi::OsString::from(format!("r1-{i:03x}.sfr"))
                    });
                if let Some(i) = page {
                    sizes[i] = meta.len();
                } else {
                    remaining = remaining.saturating_sub(meta.len());
                }
            }
        }
    }
    sizes.sort_unstable();
    for (i, &size) in sizes.iter().enumerate().rev() {
        let share = remaining / (i + 1) as u64;
        if size <= share {
            return Ok(share);
        }
        remaining = remaining.saturating_sub(size);
    }
    Ok(0)
}

pub(super) struct Store {
    pub(super) session: Option<Arc<crate::save::cache::Session>>,
    atlas: u128,
    budget: u64,
    pub hits: AtomicU64,
    pub misses: AtomicU64,
}
impl Store {
    pub fn new(atlas: &crate::textures::Atlas) -> Self {
        let mut h = Xxh3::new();
        for tile in &atlas.tiles {
            h.write(tile.as_flattened());
        }
        let mut names: Vec<_> = atlas.index.iter().collect();
        names.sort_unstable();
        names.hash(&mut h);
        for option in ["--no-terrain-meshlets", "--no-meshlet-clustering"] {
            std::env::args().any(|arg| arg == option).hash(&mut h);
        }
        let budget = std::env::args()
            .find_map(|a| a.strip_prefix("--terrain-cache-mib=")?.parse::<u64>().ok())
            .unwrap_or(DEFAULT_MIB)
            .min(4096)
            * MIB;
        Self {
            budget: if std::env::args().any(|a| a == "--no-terrain-cache") {
                0
            } else {
                budget
            },
            session: None,
            atlas: h.digest128(),
            hits: default(),
            misses: default(),
        }
    }

    fn id(
        &self,
        g: &world::WorldGen,
        s: &world::lod_cache::SurfaceSnapshot,
        key: LodSectionKey,
    ) -> u128 {
        let mut h = Xxh3::new();
        // Bump when the generator, color computation or mesh topology changes.
        (
            if key.level > VOXEL_LEVEL { 5u32 } else { 2u32 },
            g.seed,
            g.biome.key,
            self.atlas,
            key,
        )
            .hash(&mut h);
        // Include exactly the observed columns, both aliases at cube seams,
        // and the halo used for culling. Never reuse terrain across an edit.
        if key.level <= VOXEL_LEVEL && !s.empty() {
            let (x, z) = key.origin_blocks();
            let n = 1 << key.level;
            for j in -1..=16 {
                for i in -1..=16 {
                    let a = x as i32 + i * n + n / 2;
                    let b = z as i32 + j * n + n / 2;
                    let (u, v, _) = crate::cube::cell(a, b);
                    s.get(a, b, key.level).hash(&mut h);
                    if (a, b) != (u, v) {
                        s.get(u, v, key.level).hash(&mut h);
                    }
                }
            }
        }
        if key.level > VOXEL_LEVEL {
            s.2.hash_tile(key.x, key.z, key.level, &mut h);
        }
        h.digest128()
    }

    pub fn get(
        &self,
        g: &world::WorldGen,
        s: &world::lod_cache::SurfaceSnapshot,
        key: LodSectionKey,
        build: impl FnOnce() -> Parts,
    ) -> Parts {
        let Some(session) = self.session.as_ref().filter(|_| self.budget > 0) else {
            return build();
        };
        let id = self.id(g, s, key);
        let paths = session.paths();
        let dir = &paths.terrain;
        let path = dir.join(format!("{:04x}.lod", id % SLOTS));
        let limit = *paths.page_limit.get_or_init(|| {
            let limit = page_budget(dir, self.budget).unwrap_or(0);
            if std::env::args().any(|s| s == "--lod-log") {
                println!(
                    "HORIZON-DISK budget_mib={} page_bytes={limit}",
                    self.budget / MIB
                );
            }
            limit
        });
        let region = regions::Region::tile(dir, key, id, limit);
        let read = || {
            if let Some(hit) = region.get(LIMIT).and_then(|b| decode(id, &b)) {
                return Some(hit);
            }
            let mut bytes = Vec::new();
            std::fs::File::open(&path)
                .ok()?
                .take((LIMIT + 1) as u64)
                .read_to_end(&mut bytes)
                .ok()?;
            let parts = decode(id, &bytes)?;
            if limit > 0 {
                region.put(&bytes);
            }
            Some(parts)
        };
        if let Some(parts) = read() {
            self.hits.fetch_add(1, Ordering::Relaxed);
            return parts;
        }
        drop(paths);
        self.misses.fetch_add(1, Ordering::Relaxed);
        let parts = build();
        // Copy the immutable streams, then compress and publish away from
        // terrain workers. Missing a write is preferable to a growing queue.
        if limit > 0
            && WRITING.load(Ordering::Relaxed) < 16
            && let Some(raw) = serialize(&parts)
        {
            let session = session.clone();
            let budget = self.budget;
            let publish = move || {
                let Some(bytes) = compress(id, &raw) else {
                    return;
                };
                let paths = session.paths();
                let limit = *paths
                    .page_limit
                    .get_or_init(|| page_budget(&paths.terrain, budget).unwrap_or(0));
                regions::Region::tile(&paths.terrain, key, id, limit).put(&bytes);
            };
            if !cfg!(test)
                && let Some(pool) = bevy::tasks::IoTaskPool::try_get()
            {
                WRITING.fetch_add(1, Ordering::Relaxed);
                pool.spawn(async move {
                    publish();
                    WRITING.fetch_sub(1, Ordering::Relaxed);
                })
                .detach();
            } else {
                publish();
            }
        }
        parts
    }
}

#[cfg(test)]
fn encode(id: u128, parts: &Parts) -> Option<Vec<u8>> {
    compress(id, &serialize(parts)?)
}

fn serialize(parts: &Parts) -> Option<Vec<u8>> {
    let mut raw = Vec::new();
    for part in [&parts.0, &parts.1, &parts.2] {
        let Some(m) = part else {
            raw.extend(0u32.to_le_bytes());
            continue;
        };
        let uv = m.attribute(Mesh::ATTRIBUTE_UV_0);
        let indices = m.indices()?;
        raw.extend((m.count_vertices() as u32).to_le_bytes());
        raw.extend((indices.len() as u32).to_le_bytes());
        raw.push(uv.is_some() as u8);
        for a in [
            Mesh::ATTRIBUTE_POSITION,
            Mesh::ATTRIBUTE_NORMAL,
            Mesh::ATTRIBUTE_COLOR,
        ] {
            raw.extend_from_slice(m.attribute(a)?.get_bytes());
        }
        if let Some(v) = uv {
            raw.extend_from_slice(v.get_bytes());
        }
        // The raster path still needs a valid triangle list. On disk store
        // just the two outer words per quad, also used by the mesh shader.
        if let bevy::mesh::Indices::U16(v) = indices
            && v.len().is_multiple_of(6)
            && v.as_chunks::<6>()
                .0
                .iter()
                .all(|q| q[1] == q[3] && q[2] == q[5])
        {
            raw.push(2);
            for q in v.as_chunks::<6>().0 {
                raw.extend_from_slice(bytemuck::cast_slice(&[q[0], q[1], q[4], q[5]]));
            }
        } else {
            raw.push(matches!(indices, bevy::mesh::Indices::U32(_)) as u8);
            raw.extend_from_slice(m.get_index_buffer_bytes()?);
        }
        if raw.len() > RAW {
            return None;
        }
    }
    Some(raw)
}

fn compress(id: u128, raw: &[u8]) -> Option<Vec<u8>> {
    let mut out = id.to_le_bytes().to_vec();
    out.extend(xxh3_128(raw).to_le_bytes());
    out.extend(lz4_flex::compress_prepend_size(raw));
    (out.len() <= LIMIT).then_some(out)
}

fn decode(id: u128, bytes: &[u8]) -> Option<Parts> {
    if bytes.len() > LIMIT || bytes.get(..16)? != id.to_le_bytes() {
        return None;
    }
    let n = u32::from_le_bytes(bytes.get(32..36)?.try_into().ok()?) as usize;
    if n > RAW {
        return None;
    }
    let raw = lz4_flex::decompress_size_prepended(&bytes[32..]).ok()?;
    if xxh3_128(&raw).to_le_bytes() != bytes[16..32] {
        return None;
    }
    let mut input = raw.as_slice();
    fn word(input: &mut &[u8]) -> Option<usize> {
        Some(u32::from_le_bytes(input.split_off(..4)?.try_into().ok()?) as usize)
    }
    fn vectors<const D: usize>(input: &mut &[u8], n: usize) -> Option<Vec<[f32; D]>> {
        let b = input.split_off(..n.checked_mul(D * 4)?)?;
        let mut v = vec![[0.; D]; n];
        bytemuck::cast_slice_mut::<f32, u8>(v.as_flattened_mut()).copy_from_slice(b);
        if !v.as_flattened().iter().all(|x| x.is_finite()) {
            return None;
        }
        Some(v)
    }
    let mut part = || -> Option<Option<Mesh>> {
        let n = word(&mut input)?;
        if n == 0 {
            return Some(None);
        }
        let l = word(&mut input)?;
        let uv = *input.split_off_first()?;
        if n > RAW / 40 || l > RAW / 4 || l == 0 || l % 6 != 0 || uv > 1 {
            return None;
        }
        let p = vectors::<3>(&mut input, n)?;
        let normals = vectors::<3>(&mut input, n)?;
        let colors = vectors::<4>(&mut input, n)?;
        let coords: Option<Vec<[f32; 2]>> = if uv == 1 {
            Some(vectors(&mut input, n)?)
        } else {
            None
        };
        use bevy::mesh::Indices;
        let indices = match *input.split_off_first()? {
            0 => {
                let mut v = vec![0u16; l];
                bytemuck::cast_slice_mut(&mut v).copy_from_slice(input.split_off(..l * 2)?);
                if v.iter().any(|&i| i as usize >= n) {
                    return None;
                }
                Indices::U16(v)
            }
            2 => {
                let mut v = Vec::with_capacity(l);
                for row in input.split_off(..l / 6 * 8)?.as_chunks::<8>().0 {
                    let [a, b, d, c]: [u16; 4] = bytemuck::pod_read_unaligned(row);
                    if a.max(b).max(c).max(d) as usize >= n {
                        return None;
                    }
                    v.extend_from_slice(&[a, b, c, b, d, c]);
                }
                Indices::U16(v)
            }
            1 => {
                let mut v = vec![0u32; l];
                bytemuck::cast_slice_mut(&mut v).copy_from_slice(input.split_off(..l * 4)?);
                if v.iter().any(|&i| i as usize >= n) {
                    return None;
                }
                Indices::U32(v)
            }
            _ => return None,
        };
        let mut mesh = Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::default(),
        );
        mesh.insert_indices(indices);
        mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, p);
        mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
        mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, colors);
        if let Some(v) = coords {
            mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, v);
        }
        Some(Some(mesh))
    };
    let parts = (part()?, part()?, part()?);
    input.is_empty().then_some(parts)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn bytes(parts: &Parts) -> usize {
        [&parts.0, &parts.1, &parts.2]
            .into_iter()
            .flatten()
            .flat_map(|m| m.attributes().map(|(_, a)| a.get_bytes().len()))
            .sum()
    }
    #[test]
    fn disk_roundtrip_rejects_stale_truncated_and_corrupt_data() {
        let atlas = TileAtlas::new(&crate::textures::Atlas::build());
        let mut w = World::new(11, "lush", 4);
        let mut store = Store::new(&atlas.atlas);
        let dir = std::env::temp_dir().join(format!(
            "sf-lod-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        store.session = Some(crate::save::cache::Session::saved(&dir));
        let key = LodSectionKey::default();
        let s = w.surfaces.snapshot();
        let id = store.id(&w.g, &s, key);
        let parts = store.get(&w.g, &s, key, || {
            mesh_tile(&w.g, &s, &atlas.atlas, key, Some(&atlas.cutouts))
        });
        let packed = encode(id, &parts).unwrap();
        assert!(decode(id + 1, &packed).is_none());
        assert!(decode(id, &packed[..packed.len() / 2]).is_none());
        let mut damaged = packed.clone();
        damaged[18] ^= 1;
        assert!(decode(id, &damaged).is_none());
        let restored = store.get(&w.g, &s, key, || {
            panic!("warm entry should have been loaded")
        });
        assert_eq!(encode(id, &restored).unwrap(), packed);
        let clone = World::new(11, "lush", 4);
        let other = World::new(12, "lush", 4);
        let ocean = World::new(11, "ocean", 4);
        let natural = clone.surfaces.snapshot();
        assert_eq!(id, store.id(&clone.g, &natural, key));
        assert_ne!(id, store.id(&other.g, &natural, key));
        assert_ne!(id, store.id(&ocean.g, &natural, key));
        w.set(1, 511, 1, ids::LAMP);
        assert_ne!(id, store.id(&w.g, &w.surfaces.snapshot(), key));
        assert_eq!(store.hits.load(Ordering::Relaxed), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn gpu_shapes_retain_triangle_count_and_bounds() {
        let atlas = TileAtlas::new(&crate::textures::Atlas::build());
        let w = World::new(11, "lush", 4);
        let snap = w.surfaces.snapshot();
        let (mut cpu, mut gpu, mut faces, mut generated) = (0, 0, 0, 0);
        for level in 5..=6 {
            for x in -2..=2 {
                let k = LodSectionKey {
                    level,
                    x,
                    ..default()
                };
                let mut a = mesh_tile(&w.g, &snap, &atlas.atlas, k, None).0.unwrap();
                prepare_grid(&mut a);
                let mut b = indexed_tile(&w.g, &snap, &atlas, k).0.unwrap();
                assert_eq!(a.indices().unwrap().len(), b.indices().unwrap().len());
                for (u, v) in [
                    (a.get_aabb().unwrap().min(), b.get_aabb().unwrap().min()),
                    (a.get_aabb().unwrap().max(), b.get_aabb().unwrap().max()),
                ] {
                    assert!((u - v).abs().max_element() < 0.0002);
                }
                resident_quads(&mut a);
                resident_quads(&mut b);
                cpu += a.count_vertices() * 24 + a.get_index_buffer_bytes().unwrap().len();
                gpu += b.count_vertices() * 24 + b.get_index_buffer_bytes().unwrap().len();
                let idx = b.indices().unwrap();
                generated += idx.iter().step_by(4).filter(|i| i & 32768 != 0).count();
                faces += idx.len() / 4;
            }
        }
        println!(
            "GPU_SHAPES tiles=10 cpu_bytes={cpu} gpu_bytes={gpu} faces={faces} generated={generated}"
        );
        assert!(generated > 0 && gpu < cpu);
    }
    #[test]
    fn cold_forests_and_packed_vertex_budget() {
        let atlas = TileAtlas::new(&crate::textures::Atlas::build());
        let w = World::new(11, "lush", 4);
        let snapshot = w.surfaces.snapshot();
        let mut total = [0usize; 4];
        for level in 0..=6 {
            for x in -2..=2 {
                let k = LodSectionKey {
                    level,
                    x,
                    ..default()
                };
                let mut parts = mesh_tile(&w.g, &snapshot, &atlas.atlas, k, Some(&atlas.cutouts));
                if level >= 5 {
                    let land = parts.0.as_ref().unwrap();
                    let n = land.count_vertices();
                    // 289 corners + 68 skirt points + at most 256 centers.
                    total[2] += n.saturating_sub(613) / 2;
                }
                total[0] += bytes(&parts);
                for m in [&mut parts.0, &mut parts.1, &mut parts.2]
                    .into_iter()
                    .flatten()
                {
                    let aabb = m.get_aabb().unwrap();
                    pack_attributes(m);
                    assert_eq!(aabb.min(), m.get_aabb().unwrap().min());
                    assert_eq!(aabb.max(), m.get_aabb().unwrap().max());
                    total[3] += m.count_vertices();
                }
                total[1] += bytes(&parts);
            }
        }
        println!(
            "LOD_PACK raw={} packed={} min_tufts={} vertices={}",
            total[0], total[1], total[2], total[3]
        );
        assert!(total[2] > 0);
        assert_eq!(total[0] - total[1], total[3] * 16);
    }

    #[test]
    fn every_grid_group_bounds_references_original_indices() {
        use bevy::mesh::VertexAttributeValues;
        let w = World::new(11, "lush", 4);
        let atlas = crate::textures::Atlas::build();
        let mut groups = 0;
        let mut before = 0;
        let mut after = 0;
        let mut raw = 0;
        let mut packed = 0;
        for level in 5..=6 {
            for x in -2..=2 {
                let k = LodSectionKey {
                    level,
                    x,
                    ..default()
                };
                let (land, water) = build_horizon_tile_meshes(&w, &atlas, k);
                for mut m in [land, water].into_iter().flatten() {
                    let n = m.count_vertices();
                    raw += n * 40;
                    let idx = m.indices().unwrap().iter().collect::<Vec<_>>();
                    prepare_grid(&mut m);
                    // Reconstruct the GPU triangles from just AB and DC.
                    let canonical = m.indices().unwrap().iter().collect::<Vec<_>>();
                    for (q, old) in canonical
                        .as_chunks::<6>()
                        .0
                        .iter()
                        .zip(idx.as_chunks::<6>().0)
                    {
                        let [a, b, _, _, d, c] = *q;
                        assert_eq!(*q, [a, b, c, b, d, c]);
                        for (tri, original) in
                            q.as_chunks::<3>().0.iter().zip(old.as_chunks::<3>().0)
                        {
                            assert!(
                                (0..3).any(|r| (0..3).all(|i| tri[i] == original[(i + r) % 3]))
                            );
                        }
                    }
                    before += m.get_index_buffer_bytes().unwrap().len();
                    resident_quads(&mut m);
                    after += m.get_index_buffer_bytes().unwrap().len();
                    let compact = m.indices().unwrap().iter().collect::<Vec<_>>();
                    assert_eq!(compact.len() * 3, idx.len() * 2);
                    for (q, old) in compact
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .zip(canonical.as_chunks::<6>().0)
                    {
                        let [a, b, d, c] = *q;
                        assert_eq!(*old, [a, b, c, b, d, c]);
                    }
                    let tag = terrain_tag(level, &m).value;
                    assert_eq!(tag >> 24, 0x48);
                    assert_eq!(((tag >> 9) & 32767) as usize, n);
                    assert_eq!((tag & 511) as usize, idx.len().div_ceil(96));
                    pack_attributes(&mut m);
                    packed += m.count_vertices() * 24;
                    let Some(VertexAttributeValues::Float32x3(p)) =
                        m.attribute(Mesh::ATTRIBUTE_POSITION)
                    else {
                        panic!()
                    };
                    for (i, group) in idx.chunks(96).enumerate() {
                        let lo = Vec3::from(p[n + 2 * i]);
                        let hi = Vec3::from(p[n + 2 * i + 1]);
                        for &j in group {
                            assert!(j < n);
                            let point = Vec3::from(p[j]);
                            assert!(point.cmpge(lo).all() && point.cmple(hi).all());
                        }
                        groups += 1;
                    }
                }
            }
        }
        println!("RESIDENT_GRID old_indices={before} new_indices={after}");
        println!("LOD_GRID groups={groups} initial={raw} compact_with_bounds={packed}");
        assert!(groups > 0 && packed < raw);
    }

    #[test]
    #[ignore = "offline comparison of seeded generation and persistent tile reads"]
    fn replay_cache() {
        let w = World::new(11, "lush", 4);
        let atlas = TileAtlas::new(&crate::textures::Atlas::build());
        let mut store = Store::new(&atlas.atlas);
        let dir = std::env::temp_dir().join(format!(
            "sf-replay-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        store.session = Some(crate::save::cache::Session::saved(&dir));
        let s = w.surfaces.snapshot();
        let keys = (0..7)
            .flat_map(|level| {
                (-10..10).map(move |x| LodSectionKey {
                    x,
                    level,
                    ..default()
                })
            })
            .collect::<Vec<_>>();
        let mut first = None;
        for label in ["direct", "cold", "warm"] {
            let start = Instant::now();
            let mut checksum = Xxh3::new();
            for &k in &keys {
                let build = || indexed_tile(&w.g, &s, &atlas, k);
                let parts = if label == "direct" {
                    build()
                } else {
                    store.get(&w.g, &s, k, build)
                };
                for m in [parts.0, parts.1, parts.2].into_iter().flatten() {
                    for (_, v) in m.attributes() {
                        checksum.write(v.get_bytes());
                    }
                    checksum.write(m.get_index_buffer_bytes().unwrap());
                }
            }
            let elapsed = start.elapsed();
            let digest = checksum.digest128();
            assert_eq!(*first.get_or_insert(digest), digest);
            println!(
                "LOD_REPLAY mode={label} jobs={} us={} hits={} misses={}",
                keys.len(),
                elapsed.as_micros(),
                store.hits.swap(0, Ordering::Relaxed),
                store.misses.swap(0, Ordering::Relaxed)
            );
        }
        let files = std::fs::read_dir(dir.join(".terrain-v1")).unwrap().count();
        println!("REGIONS tiles={} files={files}", keys.len());
        assert!((1..=28).contains(&files));
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[cfg(test)]
mod outer_tests {
    use super::*;
    #[test]
    fn outer_cache_tracks_halo_edits_but_reuses_unrelated_tiles() {
        let mut w = World::new(11, "lush", 3);
        let atlas = crate::textures::Atlas::build();
        let store = Store::new(&atlas);
        for level in [5, 6] {
            let k = LodSectionKey { level, ..default() };
            let first = w.surfaces.snapshot();
            let id = store.id(&w.g, &first, k);
            let n = 1 << level;
            let x = (n + n / 16 - 1) * 16;
            w.set(x, 498, 2, ids::LAMP);
            let next = w.surfaces.snapshot();
            let changed = store.id(&w.g, &next, k);
            assert_ne!(id, changed);
            assert_eq!(id, store.id(&w.g, &first, k));
            w.set(x + 16, 478, 2, ids::LAMP);
            assert_eq!(changed, store.id(&w.g, &w.surfaces.snapshot(), k));
        }
    }
    #[test]
    #[ignore = "times the same distant tile before and after restoring observed terrain"]
    fn outer_replay() {
        let mut world = World::new(11, "lush", 3);
        let a = crate::textures::Atlas::build();
        let tiles = TileAtlas::new(&a);
        let before = world.surfaces.snapshot();
        for z in -16..0 {
            for x in 384..400 {
                world.ensure_chunk(x, z);
                if (x + 3 * z) % 17 == 0 {
                    for j in 1..8 {
                        for i in 1..10 {
                            world.set(x * 16 + i, 154, z * 16 + j, ids::CONCRETE);
                        }
                    }
                }
            }
        }
        let after = world.surfaces.snapshot();
        for level in [5, 6] {
            let k = LodSectionKey {
                level,
                x: 384 >> level,
                y: 0,
                z: -1,
            };
            for (name, s) in [("seed", &before), ("restored", &after)] {
                let mut samples = Vec::new();
                let mut count = 0;
                let mut tri = 0;
                let mut bytes = 0;
                for _ in 0..21 {
                    let t = Instant::now();
                    let id = tiles.store.id(&world.g, s, k);
                    let parts = indexed_tile(&world.g, s, &tiles, k);
                    samples.push(t.elapsed().as_micros());
                    let meshes = [parts.0.as_ref(), parts.1.as_ref(), parts.2.as_ref()];
                    count = meshes.iter().flatten().count();
                    tri = meshes
                        .iter()
                        .flatten()
                        .map(|m| m.indices().unwrap().len() / 3)
                        .sum::<usize>();
                    if bytes == 0 {
                        let disk = encode(id, &parts).unwrap();
                        bytes = disk.len();
                        let reloaded = decode(id, &disk).unwrap();
                        assert_eq!(encode(id, &reloaded).unwrap(), disk);
                    }
                }
                samples.sort();
                println!(
                    "OUTER_REPLAY level={level} mode={name} meshes={count} triangles={tri} bytes={bytes} build_key_median_us={}",
                    samples[10]
                );
            }
        }
    }

    #[test]
    fn restored_voxels_and_pages_reach_both_resident_levels() {
        let mut w = World::new(11, "lush", 3);
        let atlas = TileAtlas::new(&crate::textures::Atlas::build());
        let mut data = vec![ids::AIR; 256 * 44];
        data[..256 * 20].fill(ids::STONE);
        for i in [17, 28, 209, 220] {
            for y in 20..26 {
                data[y * 256 + i] = ids::LOG;
            }
            data[26 * 256 + i] = ids::LEAVES;
            for y in 20..23 {
                data[y * 256 + i + 1] = ids::GRANITE;
            }
        }
        for x in -8..0 {
            for z in 0..8 {
                w.surfaces.install((x, z), &data);
            }
        }
        let s = w.surfaces.snapshot();
        for level in [5, 6] {
            let k = LodSectionKey {
                x: -1,
                z: 0,
                level,
                ..default()
            };
            let id = atlas.store.id(&w.g, &s, k);
            let parts = indexed_tile(&w.g, &s, &atlas, k);
            let disk = encode(id, &parts).unwrap();
            let mut m = decode(id, &disk).unwrap().0.unwrap();
            let first = m.count_vertices() - 2 * m.indices().unwrap().len().div_ceil(96);
            let Some(bevy::mesh::VertexAttributeValues::Float32x4(colors)) =
                m.attribute(Mesh::ATTRIBUTE_COLOR)
            else {
                unreachable!()
            };
            let [total, offset, width, count] = colors[first - 1];
            assert_eq!(count, -49.);
            assert!(total > offset && offset > 64.);
            assert_eq!(width, (1 << (level - 2)) as f32);
            resident_quads(&mut m);
            let mut seen = std::collections::BTreeSet::new();
            for op in m
                .indices()
                .unwrap()
                .iter()
                .step_by(4)
                .filter(|i| i & 0xc000 == 0xc000)
            {
                seen.insert((op >> 3) & 2047);
            }
            assert_eq!(seen.len(), 48);
            let tag = terrain_tag(level, &m).value;
            assert_eq!(((tag >> 9) & 32767) as usize, first);
            pack_attributes(&mut m);
            println!(
                "RESIDENT_DB level={level} extras={} tree_rows={} texture_rows={offset} disk={} gpu_bytes={}",
                seen.len(),
                total - offset,
                disk.len(),
                m.get_vertex_buffer_size() + m.get_index_buffer_bytes().unwrap().len()
            );
        }
    }
}
