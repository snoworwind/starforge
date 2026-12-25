//! Reorder independent terrain faces at build time, never alpha-blended meshes.
//! Splits follow the longest centroid axis and align to a mesh workgroup.
use bevy::{
    mesh::{Indices, VertexAttributeValues},
    prelude::*,
};

const FACES: usize = super::meshlet::GROUP / 4;

struct Face {
    center: Vec3,
    source: usize,
}

fn partition(faces: &mut [Face]) {
    if faces.len() <= FACES {
        return;
    }
    let mut lo = faces[0].center;
    let mut hi = lo;
    for f in &faces[1..] {
        lo = lo.min(f.center);
        hi = hi.max(f.center);
    }
    let axis = (hi - lo).max_position();
    let mid = faces.len().div_ceil(FACES) / 2 * FACES;
    faces.select_nth_unstable_by(mid, |a, b| {
        a.center[axis]
            .total_cmp(&b.center[axis])
            .then(a.source.cmp(&b.source))
    });
    let (a, b) = faces.split_at_mut(mid);
    partition(a);
    partition(b);
}

// Surface area is proportional to projected area averaged over directions.
// Include the same padding as the shader so flat strips still have a cost.
fn cost(pos: &[[f32; 3]], faces: &[Face]) -> f32 {
    faces
        .chunks(FACES)
        .map(|group| {
            let mut lo = Vec3::splat(f32::INFINITY);
            let mut hi = Vec3::splat(f32::NEG_INFINITY);
            for f in group {
                for &p in &pos[f.source * 4..f.source * 4 + 4] {
                    lo = lo.min(Vec3::from(p));
                    hi = hi.max(Vec3::from(p));
                }
            }
            let d = hi - lo + Vec3::splat(0.5);
            d.x * d.y + d.y * d.z + d.z * d.x
        })
        .sum()
}

fn reorder<T: Copy>(v: &mut Vec<T>, faces: &[Face]) {
    let mut out = Vec::with_capacity(v.len() + 2 * faces.len().div_ceil(FACES));
    for f in faces {
        out.extend_from_slice(&v[f.source * 4..f.source * 4 + 4]);
    }
    *v = out;
}

fn rebase<T: Copy + TryFrom<usize> + Into<u32>>(v: &mut Vec<T>, faces: &[Face]) {
    let mut out = Vec::with_capacity(v.len());
    for (dst, f) in faces.iter().enumerate() {
        for &idx in &v[f.source * 6..f.source * 6 + 6] {
            let local = idx.into() as usize - f.source * 4;
            debug_assert!(local < 4);
            out.push(
                T::try_from(dst * 4 + local)
                    .ok()
                    .expect("terrain index width"),
            );
        }
    }
    *v = out;
}

// Called only after meshlet::prepare has checked the stream layout.
pub(super) fn apply(mesh: &mut Mesh) {
    let Some(VertexAttributeValues::Float32x3(pos)) = mesh.attribute(Mesh::ATTRIBUTE_POSITION)
    else {
        return;
    };
    let mut faces: Vec<_> = pos
        .as_chunks::<4>()
        .0
        .iter()
        .enumerate()
        .map(|(source, q)| Face {
            source,
            center: (Vec3::from(q[0]) + Vec3::from(q[1]) + Vec3::from(q[2]) + Vec3::from(q[3]))
                * 0.25,
        })
        .collect();
    let before = cost(pos, &faces);
    partition(&mut faces);
    if cost(pos, &faces) >= before {
        return;
    }
    // Preserve the original order inside each output group.
    for group in faces.chunks_mut(FACES) {
        group.sort_unstable_by_key(|f| f.source);
    }
    match mesh.indices_mut().unwrap() {
        Indices::U16(v) => rebase(v, &faces),
        Indices::U32(v) => rebase(v, &faces),
    }
    for (_, values) in mesh.attributes_mut() {
        match values {
            VertexAttributeValues::Float32x2(v) => reorder(v, &faces),
            VertexAttributeValues::Float32x3(v) => reorder(v, &faces),
            VertexAttributeValues::Float32x4(v) => reorder(v, &faces),
            _ => unreachable!(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::mesh::PrimitiveTopology;

    // Interleave two distant patches. Each vertex carries a unique UV and
    // color, and the faces alternate diagonals. Include a short last group.
    fn strips(wide: bool) -> Mesh {
        let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, default());
        let mut pos = Vec::new();
        let mut idx = Vec::new();
        for f in 0..35u32 {
            let x = (f % 2) as f32 * 100.;
            let y = (f / 2) as f32;
            pos.extend([
                [x, y, 0.],
                [x + 1., y, 0.],
                [x + 1., y + 1., 0.],
                [x, y + 1., 0.],
            ]);
            let offsets = if f % 2 == 0 {
                [0, 1, 2, 0, 2, 3]
            } else {
                [0, 1, 3, 1, 2, 3]
            };
            idx.extend(offsets.map(|i| f * 4 + i));
        }
        let uv: Vec<_> = (0..pos.len()).map(|i| [i as f32, 1.]).collect();
        let color: Vec<_> = (0..pos.len()).map(|i| [0., 0., 0., i as f32]).collect();
        mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, pos);
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uv);
        mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, color);
        mesh.insert_indices(if wide {
            Indices::U32(idx)
        } else {
            crate::world::terrain_indices(140, idx)
        });
        mesh
    }

    fn stream(mesh: &Mesh) -> Vec<[u32; 5]> {
        let VertexAttributeValues::Float32x2(uv) = mesh.attribute(Mesh::ATTRIBUTE_UV_0).unwrap()
        else {
            unreachable!()
        };
        let VertexAttributeValues::Float32x4(colors) =
            mesh.attribute(Mesh::ATTRIBUTE_COLOR).unwrap()
        else {
            unreachable!()
        };
        let pos = mesh
            .attribute(Mesh::ATTRIBUTE_POSITION)
            .unwrap()
            .as_float3()
            .unwrap();
        mesh.indices()
            .unwrap()
            .iter()
            .map(|i| {
                [
                    pos[i][0].to_bits(),
                    pos[i][1].to_bits(),
                    pos[i][2].to_bits(),
                    uv[i][0].to_bits(),
                    colors[i][3].to_bits(),
                ]
            })
            .collect()
    }

    #[test]
    fn clustering_preserves_all_oriented_faces() {
        for wide in [false, true] {
            let mut mesh = strips(wide);
            let before = stream(&mesh);
            let mut blended = mesh.clone();
            super::super::meshlet::prepare(&mut blended, false);
            assert_eq!(stream(&blended), before);
            super::super::meshlet::prepare(&mut mesh, true);
            super::super::meshlet::check_bounds(&mesh);
            let after = stream(&mesh);
            assert_ne!(before, after);
            let mut a: Vec<_> = before.as_chunks::<6>().0.iter().collect();
            let mut b: Vec<_> = after.as_chunks::<6>().0.iter().collect();
            a.sort_unstable();
            b.sort_unstable();
            assert_eq!(a, b);
        }
    }

    #[test]
    fn alpine_cluster_footprint() {
        use crate::world::{World, build_chunk_mesh_buckets};
        let mut world = World::new(11, "lush", 3);
        for x in -56..=-54 {
            for z in 23..=25 {
                world.ensure_chunk(x, z);
            }
        }
        let m = build_chunk_mesh_buckets(
            &world,
            world.get_chunk(-55, 24).unwrap(),
            &crate::textures::Atlas::build(),
        )
        .opaque
        .unwrap();
        let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, default());
        let n = m.positions.len();
        mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, m.positions);
        mesh.insert_indices(crate::world::terrain_indices(n, m.indices));
        let measure = |mut mesh: Mesh, cluster| {
            super::super::meshlet::prepare(&mut mesh, cluster);
            super::super::meshlet::check_bounds(&mesh);
            let pos = mesh
                .attribute(Mesh::ATTRIBUTE_POSITION)
                .unwrap()
                .as_float3()
                .unwrap();
            let faces: Vec<_> = (0..n / 4)
                .map(|source| Face {
                    source,
                    center: Vec3::ZERO,
                })
                .collect();
            let area = cost(pos, &faces);
            // Sweep the right edge of an orthographic light view across
            // this chunk. The other edges lie outside the mesh.
            let min_x = pos[..n].iter().map(|p| p[0]).fold(f32::INFINITY, f32::min);
            let mut rejected = 0;
            for step in 1..16 {
                let edge = min_x + step as f32 + 2. * 80. / 4096.;
                for (group, pair) in pos[n..].as_chunks::<2>().0.iter().enumerate() {
                    if pair[0][0] - 0.25 > edge {
                        let start = group * 64;
                        let end = (start + 64).min(n);
                        assert!(pos[start..end].iter().all(|p| p[0] > edge));
                        rejected += end - start;
                    }
                }
            }
            println!(
                "cluster={cluster} half_area={area} rejected_vertices={rejected}/{}",
                n * 15
            );
            area
        };
        let before = measure(mesh.clone(), false);
        let after = measure(mesh, true);
        assert!(after < before);
    }
}
