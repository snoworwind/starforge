//! Reduce the 2x2 or 4x4 chunk footprint, including partial observations.
//! Sparse landmarks share the grid draw and its meshlet bounds.
use super::*;
use world::lod_cache::outer::Feature;

#[derive(Clone, Copy, Default)]
struct Cell {
    count: u8,
    water: u8,
    height: u32,
    color: [f32; 3],
}
#[derive(Clone, Copy)]
pub(super) struct Landmark {
    x: i32,
    z: i32,
    feature: Feature,
    color: [f32; 3],
    tree: bool,
    rank: u32,
    ground: u16,
}
const ROOFS: usize = 16;
const CROWNS: usize = 8;
impl Landmark {
    fn new(x: i32, z: i32, feature: Feature, color: [f32; 3], tree: bool, h: u16) -> Self {
        let area =
            (feature.hi[0] - feature.lo[0] + 1) as u32 * (feature.hi[1] - feature.lo[1] + 1) as u32;
        let rise = u32::from(feature.top.saturating_sub(h));
        // Prefer built materials to rocks and overhangs of comparable size.
        let built = world::lod_cache::outer::constructed(feature.block);
        let rank =
            (u32::from(built) << 31) | ((area + rise * 8) << 16) | (hash_u32(x, z, 11) & 65535);
        Self {
            x,
            z,
            feature,
            color,
            tree,
            rank,
            ground: h,
        }
    }
    pub(super) fn append(
        &self,
        gpu: bool,
        pos: &mut Vec<[f32; 3]>,
        normal: &mut Vec<[f32; 3]>,
        tint: &mut Vec<[f32; 4]>,
        faces: &mut Vec<u32>,
    ) {
        let f = self.feature;
        let left = (self.x * 16 + i32::from(f.lo[0])) as f32;
        let right = (self.x * 16 + i32::from(f.hi[0]) + 1) as f32;
        let near = (self.z * 16 + i32::from(f.lo[1])) as f32;
        let far = (self.z * 16 + i32::from(f.hi[1]) + 1) as f32;
        let top = f.top as f32 + 0.99;
        let bottom = if f.bottom == 0 {
            self.ground.min(f.top).saturating_sub(6) as f32
        } else {
            f.bottom as f32
        };
        let corners = [[left, near], [left, far], [right, far], [right, near]];
        let start = pos.len() as u32;
        let [r, g, b] = self.color;
        if self.tree {
            let x = (left + right) * 0.5;
            let z = (near + far) * 0.5;
            for [a, c] in corners {
                pos.push([a, bottom.min(top - 2.), c]);
                normal.push(Vec3::new(a - x, 1., c - z).normalize().to_array());
                tint.push([r * 0.5, g * 0.5, b * 0.5, 1.]);
            }
            pos.push([x, top, z]);
            normal.push([0., 1., 0.]);
            tint.push([r, g, b, 1.]);
            faces.extend([0, 1, 4, 1, 2, 4, 2, 3, 4, 3, 0, 4].map(|i| start + i));
            return;
        }
        if gpu {
            pos.extend([[left, bottom, near], [right, top, far]]);
            normal.extend([[0., 1., 0.]; 2]);
            tint.extend([[r * 0.55, g * 0.55, b * 0.55, 1.], [r, g, b, 1.]]);
            shape_faces(faces, start, if f.bottom == 0 { 5 } else { 6 });
            return;
        }
        // Eight corners. Keep the lid bright and use a darker base for
        // wall shading. Pairs share indices as required by GRID_TAG.
        for (height, scale) in [(bottom, 0.55), (top, 1.)] {
            for [a, c] in corners {
                pos.push([a, height, c]);
                normal.push(if height == top {
                    [0., 1., 0.]
                } else {
                    Vec3::new(a - (left + right) * 0.5, 0., c - (near + far) * 0.5)
                        .normalize()
                        .to_array()
                });
                tint.push([r * scale, g * scale, b * scale, 1.]);
            }
        }
        for j in 0..4 {
            let next = (j + 1) % 4;
            faces.extend([j, next, next + 4, j, next + 4, j + 4].map(|k| start + k));
        }
        faces.extend([4, 5, 6, 4, 6, 7].map(|k| start + k));
        if f.bottom != 0 {
            faces.extend([0, 3, 2, 0, 2, 1].map(|k| start + k));
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn apply(
    key: LodSectionKey,
    s: &world::lod_cache::SurfaceSnapshot,
    sea: i32,
    heights: &mut [f32],
    colors: &mut [[f32; 4]],
    depths: &mut [u8],
    forest: &mut [Forest],
    mut pages: Option<&mut pages::Pages>,
    mut albedo: impl FnMut(u8, usize) -> [f32; 3],
) -> Vec<Landmark> {
    let pitch = TILE_COLUMNS + 2;
    let n = 1i32 << (key.level - 4);
    let mut cells = [Cell::default(); (TILE_COLUMNS + 2) * (TILE_COLUMNS + 2)];
    let mut roofs = Vec::new();
    let mut crowns = Vec::new();
    let mut touched = Vec::new();
    s.2.visit(key.x, key.z, key.level, |x, z, sample| {
        let gx = (x.div_euclid(n) - key.x * 16 + 1) as usize;
        let gz = (z.div_euclid(n) - key.z * 16 + 1) as usize;
        let i = gz * pitch + gx;
        let c = &mut cells[i];
        let rgb = |block, mut rgb: [f32; 3]| {
            let pigment =
                world::ecology::landscape_tint(block, x * 16 + 8, sample.h.into(), z * 16 + 8);
            for k in 0..3 {
                rgb[k] *= pigment[k]
            }
            rgb
        };
        if sample.block != ids::AIR {
            if c.count == 0 {
                touched.push(i)
            }
            c.count += 1;
            let water = sample.block == ids::WATER;
            c.water += u8::from(water);
            c.height += if water {
                (heights[i].floor().min((sea - 1) as f32)).max(0.) as u32
            } else {
                sample.h.into()
            };
            let color = if water {
                albedo(ids::SAND, 2)
            } else {
                rgb(sample.block, albedo(sample.block, 2))
            };
            for (out, v) in c.color.iter_mut().zip(color) {
                *out += v;
            }
        }
        if !(1..=16).contains(&gx) || !(1..=16).contains(&gz) {
            return;
        }
        let mut crown = sample.crown;
        if let Some(p) = pages.as_deref_mut() {
            if !matches!(sample.block, ids::AIR | ids::WATER) {
                p.paint(key, x, z, rgb(sample.block, albedo(sample.block, 2)));
            }
            // One real crown stays visible at every distance. Remaining
            // records are additive and never replace roofs or a bridge.
            if let Some(best) = sample
                .details()
                .filter(|f| crate::data::is_tree(f.block))
                .max_by_key(|f| (f.top, f.hi[0] - f.lo[0] + f.hi[1] - f.lo[1]))
            {
                crown = best;
            }
            for f in sample.details() {
                if f == crown || f == sample.roof {
                    continue;
                }
                p.object(
                    x,
                    z,
                    f,
                    rgb(f.block, albedo(f.block, 2)),
                    sample.h,
                    crate::data::is_tree(f.block),
                );
            }
        }
        for (f, tree) in sample
            .structures()
            .map(|f| (f, false))
            .chain(std::iter::once((crown, true)))
        {
            if f.block == ids::AIR {
                continue;
            }
            let color = rgb(f.block, albedo(f.block, 2));
            let ground = if sample.block == ids::AIR {
                heights[i].max(0.) as u16
            } else {
                sample.h
            };
            let item = Landmark::new(x, z, f, color, tree, ground);
            if tree {
                crowns.push(item)
            } else {
                roofs.push(item)
            }
        }
    });
    if touched.is_empty() && roofs.is_empty() && crowns.is_empty() {
        return Vec::new();
    }
    let mut reclaimed = 0;
    let seed_heights = heights.to_vec();
    for i in touched {
        let c = cells[i];
        let weight = c.count as f32 / (n * n) as f32;
        let avg = c.height as f32 / c.count as f32 + 0.99;
        heights[i] += (avg - heights[i]) * weight;
        let wet = if weight < 1. {
            heights[i] < sea as f32
        } else {
            c.water * 2 >= c.count
        };
        if wet {
            heights[i] = heights[i].min(sea as f32 - 0.01);
            depths[i] = depths[i].max(1);
        } else {
            depths[i] = 0;
        }
        for k in 0..3 {
            colors[i][k] += (c.color[k] / c.count as f32 - colors[i][k]) * weight
        }
        let old = forest[i].count(key.cell_size());
        forest[i].density *= 1. - weight;
        // Only reclaim tufts that the original shoreline test actually
        // emitted. Four corner averages use the unmodified seed grid.
        if old > 0
            && (1..=16).contains(&(i % pitch))
            && (1..=16).contains(&(i / pitch))
            && [i - pitch - 1, i - pitch, i - 1, i].iter().all(|&j| {
                seed_heights[j]
                    + seed_heights[j + 1]
                    + seed_heights[j + pitch]
                    + seed_heights[j + pitch + 1]
                    > 4. * (sea as f32 + world::WATER_HEIGHT - 0.01)
            })
        {
            reclaimed += old.saturating_sub(forest[i].count(key.cell_size()));
        }
    }
    for (items, budget) in [(&mut roofs, ROOFS), (&mut crowns, CROWNS + reclaimed)] {
        if items.len() > budget {
            items.select_nth_unstable_by_key(budget, |p| {
                std::cmp::Reverse((p.rank, p.x, p.z, p.feature.top))
            });
            if let Some(p) = pages.as_deref_mut() {
                for t in &items[budget..] {
                    p.object(t.x, t.z, t.feature, t.color, t.ground, t.tree);
                }
            }
            items.truncate(budget);
        }
    }
    roofs.extend(crowns);
    // Neighbouring silhouettes stay in the same 32-triangle meshlet.
    roofs.sort_unstable_by_key(|p| (p.z.div_euclid(4), p.x, p.z, p.tree, p.feature.top));
    roofs
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::mesh::VertexAttributeValues;
    use std::time::{Duration, Instant};
    fn key(x: i32, z: i32, level: u8) -> LodSectionKey {
        LodSectionKey {
            x: x >> level,
            z: z >> level,
            level,
            y: 0,
        }
    }
    fn assert_roof(mut m: Mesh, x: i32, z: i32, h: u16) {
        let n = m.count_vertices();
        prepare_grid(&mut m);
        let Some(VertexAttributeValues::Float32x3(p)) = m.attribute(Mesh::ATTRIBUTE_POSITION)
        else {
            panic!()
        };
        assert!(p[..n].iter().any(|v| v[0] == x as f32
            && v[2] == z as f32
            && (v[1] - h as f32 - 0.99).abs() < 0.001));
        let indices = m.indices().unwrap().iter().collect::<Vec<_>>();
        for pair in indices.chunks_exact(6) {
            let [a, b, c, x, y, z]: [usize; 6] = pair.try_into().unwrap();
            assert!((x == a && y == c) || (x == c && y == b) || (x == b && z == c));
        }
        for (i, group) in indices.chunks(96).enumerate() {
            let lo = Vec3::from(p[n + 2 * i]);
            let hi = Vec3::from(p[n + 2 * i + 1]);
            for &j in group {
                let v = Vec3::from(p[j]);
                assert!(v.cmpge(lo).all() && v.cmple(hi).all());
            }
        }
    }
    #[test]
    fn cold_outer_roof_beyond_inner_window_and_late_edits() {
        AsyncComputeTaskPool::get_or_init(|| {
            bevy::tasks::TaskPoolBuilder::new().num_threads(2).build()
        });
        let (cx, cz) = (413, -47);
        let (x, z) = (cx * 16 + 2, cz * 16 + 4);
        let mut old = World::new(11, "lush", 3);
        for a in x..x + 7 {
            for b in z..z + 5 {
                old.set(a, 451, b, ids::METAL)
            }
        }
        old.ensure_chunk(cx + 1, cz);
        let mut w = World::new(11, "lush", 3);
        w.saved_mods = old.serialize_mods();
        w.restore_history(&old.surfaces.history.footprint());
        w.last_pcx = 0;
        w.last_pcz = 0;
        w.stream_history(false, false);
        let cold = w.surfaces.snapshot();
        let mut seeded = 0;
        cold.2.visit(6, -1, 6, |_, _, _| seeded += 1);
        assert_eq!(seeded, 0);
        let start = Instant::now();
        loop {
            w.stream_history(true, false);
            let mut n = 0;
            w.surfaces.snapshot().2.visit(6, -1, 6, |_, _, _| n += 1);
            if n == 2 {
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(10));
            std::thread::yield_now();
        }
        assert!(w.chunks.is_empty() && w.surfaces.snapshot().get(x, z, 4).is_none());
        let atlas = crate::textures::Atlas::build();
        let restored = w.surfaces.snapshot();
        for level in [5, 6] {
            let k = key(cx, cz, level);
            let build = |s: &world::lod_cache::SurfaceSnapshot| {
                mesh_tile(&w.g, s, &atlas, k, None).0.unwrap()
            };
            let base = build(&cold);
            let m = build(&restored);
            println!(
                "OUTER restored level={level} before={} after={} meshes=1",
                base.indices().unwrap().len() / 3,
                m.indices().unwrap().len() / 3
            );
            assert_roof(m, x, z, 451);
            let expected = build(&old.surfaces.snapshot());
            assert_eq!(
                expected.get_index_buffer_bytes(),
                build(&restored).get_index_buffer_bytes()
            );
            for ((_, a), (_, b)) in expected.attributes().zip(build(&restored).attributes()) {
                assert_eq!(a.get_bytes(), b.get_bytes())
            }
        }
        for a in x..x + 7 {
            for b in z..z + 5 {
                w.set(a, 451, b, ids::AIR)
            }
        }
        for level in [5, 6] {
            let k = key(cx, cz, level);
            assert_roof(
                mesh_tile(&w.g, &restored, &atlas, k, None).0.unwrap(),
                x,
                z,
                451,
            );
            let m = mesh_tile(&w.g, &w.surfaces.snapshot(), &atlas, k, None)
                .0
                .unwrap();
            assert!(m.get_aabb().unwrap().max().y < 450.);
        }
    }

    #[test]
    fn outer_terrain_coverage_and_landmark_caps() {
        let mut w = World::new(11, "lush", 3);
        let mut data = vec![ids::STONE; 256 * 50];
        data.resize(256 * 104, ids::AIR);
        data[103 * 256 + 17] = ids::LAMP;
        data[81 * 256 + 1] = ids::PINE_LOG;
        for j in 0..16 {
            for i in 0..16 {
                w.surfaces.install((i, j), &data)
            }
        }
        let snap = w.surfaces.snapshot();
        let atlas = crate::textures::Atlas::build();
        for level in [5, 6] {
            let k = key(0, 0, level);
            let mut h = vec![19.; 324];
            let mut c = vec![[0.; 4]; 324];
            let mut depth = vec![1; 324];
            let mut forest = vec![Forest::default(); 324];
            let land = apply(
                k,
                &snap,
                32,
                &mut h,
                &mut c,
                &mut depth,
                &mut forest,
                None,
                |_, _| [1.; 3],
            );
            assert_eq!(land.iter().filter(|l| !l.tree).count(), ROOFS);
            assert_eq!(land.iter().filter(|l| l.tree).count(), CROWNS);
            assert_eq!(h[19], 50. - 0.01);
            assert_eq!(depth[19], 0);
            assert_eq!(h[0], 19.);
            let m = mesh_tile(&w.g, &snap, &atlas, k, None).0.unwrap();
            let l = land.iter().find(|l| !l.tree).unwrap();
            assert_roof(m, l.x * 16 + 1, l.z * 16 + 1, 103);
        }
    }

    #[test]
    fn resident_twin_towers_never_bridge_the_gap() {
        let mut w = World::new(11, "lush", 3);
        let mut data = vec![ids::AIR; 256 * 512];
        data[..256 * 20].fill(ids::STONE);
        for z in 4..9 {
            for x in [1, 2, 3, 12, 13, 14] {
                for y in 500..512 {
                    data[y * 256 + z * 16 + x] = ids::METAL;
                }
            }
            for x in 1..15 {
                data[496 * 256 + z * 16 + x] = ids::CONCRETE;
            }
        }
        let (cx, cz) = (413, -47);
        w.surfaces.install((cx, cz), &data);
        let snap = w.surfaces.snapshot();
        let atlas = TileAtlas::new(&crate::textures::Atlas::build());
        for level in [5, 6] {
            let mut mesh = indexed_tile(&w.g, &snap, &atlas, key(cx, cz, level))
                .0
                .unwrap();
            pack_attributes(&mut mesh);
            resident_quads(&mut mesh);
            let Some(VertexAttributeValues::Float32x3(p)) =
                mesh.attribute(Mesh::ATTRIBUTE_POSITION)
            else {
                panic!()
            };
            let indices = mesh.indices().unwrap().iter().collect::<Vec<_>>();
            let mut faces = Vec::new();
            for q in indices.chunks_exact(4) {
                if q[0] < 32768 || q[0] >= 32774 {
                    continue;
                }
                let lo = p[q[1]];
                let hi = p[q[1] + 1];
                let face = q[0] & 7;
                let quad = [0usize, 1, 2, 3].map(|j| {
                    let point = match face {
                        4 => (j + 1) % 4 + 4,
                        5 => 3 - j,
                        _ => (face + usize::from(j < 2)) % 4 + 4 * usize::from(j == 1 || j == 2),
                    };
                    let x = if point % 4 >= 2 { hi[0] } else { lo[0] };
                    let z = if matches!(point % 4, 1 | 2) {
                        hi[2]
                    } else {
                        lo[2]
                    };
                    [
                        x - (cx * 16) as f32,
                        if point >= 4 { hi[1] } else { lo[1] },
                        z - (cz * 16) as f32,
                    ]
                });
                if !quad.iter().all(|v| v[1] >= 496.) {
                    continue;
                }
                if quad.iter().any(|v| v[1] >= 500.) {
                    assert!(quad.iter().all(|v| v[0] <= 4.) || quad.iter().all(|v| v[0] >= 12.));
                }
                faces.push(quad);
            }
            assert_eq!(faces.len(), 18);
            println!(
                "RESIDENT_TOWERS level={level} quads={}",
                serde_json::to_string(&faces).unwrap()
            );
        }
    }
}
