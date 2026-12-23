//! Terrain meshlets share the existing 32-triangle dispatch. Store the two
//! corners in unindexed position slots at the end of the same vertex slab.
//! This keeps the allocator, index width, batching and mesh lifetime unchanged.
use bevy::{mesh::VertexAttributeValues, prelude::*};
use std::sync::OnceLock;

pub(super) const GROUP: usize = 64;
const MAX_FACES: u32 = 0x007f_ffff;

pub(crate) fn prepare(mesh: &mut Mesh, order_independent: bool) {
    static SETTINGS: OnceLock<(bool, bool)> = OnceLock::new();
    let &(enabled, cluster) = SETTINGS.get_or_init(|| {
        (
            !std::env::args().any(|a| a == "--no-terrain-meshlets"),
            !std::env::args().any(|a| a == "--no-meshlet-clustering"),
        )
    });
    if enabled {
        append_bounds(mesh, order_independent && cluster);
    }
}

fn append_bounds(mesh: &mut Mesh, cluster: bool) {
    let Some(VertexAttributeValues::Float32x3(pos)) = mesh.attribute(Mesh::ATTRIBUTE_POSITION)
    else {
        return;
    };
    let n = pos.len();
    if n <= GROUP
        || !n.is_multiple_of(4)
        || n / 4 > MAX_FACES as usize
        || mesh.indices().map(|i| i.len()) != Some(n / 4 * 6)
        || !mesh.attributes().all(|(_, a)| {
            a.len() == n
                && matches!(
                    a,
                    VertexAttributeValues::Float32x2(_)
                        | VertexAttributeValues::Float32x3(_)
                        | VertexAttributeValues::Float32x4(_)
                )
        })
    {
        return;
    }
    if cluster {
        super::cluster::apply(mesh);
    }
    let end = n + 2 * n.div_ceil(GROUP);
    for (attribute, values) in mesh.attributes_mut() {
        match values {
            VertexAttributeValues::Float32x3(v) if attribute.id == Mesh::ATTRIBUTE_POSITION.id => {
                v.reserve_exact(end - n);
                for start in (0..n).step_by(GROUP) {
                    let mut lo = Vec3::splat(f32::INFINITY);
                    let mut hi = Vec3::splat(f32::NEG_INFINITY);
                    for &xyz in &v[start..n.min(start + GROUP)] {
                        let p = Vec3::from_array(xyz);
                        lo = lo.min(p);
                        hi = hi.max(p);
                    }
                    v.extend([lo.to_array(), hi.to_array()]);
                }
            }
            VertexAttributeValues::Float32x2(v) => v.resize(end, v[0]),
            VertexAttributeValues::Float32x3(v) => v.resize(end, v[0]),
            VertexAttributeValues::Float32x4(v) => v.resize(end, v[0]),
            _ => unreachable!(),
        }
    }
}

// Bits 8..30 carry the unsplit quad count. A zero field selects the
// whole-mesh fallback. Only QUAD_TAG instances interpret these bits.
pub(super) fn field(indices: u32, vertices: u32) -> u32 {
    let faces = indices / 6;
    if faces > 16
        && faces <= MAX_FACES
        && indices.is_multiple_of(6)
        && vertices == faces * 4 + 2 * faces.div_ceil(16)
    {
        faces << 8
    } else {
        0
    }
}

#[cfg(test)]
pub(crate) fn check_bounds(mesh: &Mesh) {
    let idx = mesh.indices().unwrap();
    let n = idx.len() / 6 * 4;
    let vertices = mesh.count_vertices();
    let packed = field(idx.len() as u32, vertices as u32);
    if n <= GROUP {
        assert_eq!(vertices, n);
        assert_eq!(packed, 0);
        return;
    }
    assert_eq!(packed >> 8, n as u32 / 4);
    let Some(VertexAttributeValues::Float32x3(pos)) = mesh.attribute(Mesh::ATTRIBUTE_POSITION)
    else {
        panic!("missing positions")
    };
    assert!(mesh.attributes().all(|(_, a)| a.len() == vertices));
    let indices: Vec<_> = idx.iter().map(|i| i as u32).collect();
    super::check_quad_stream(n, &indices);
    // Force multiple dispatch splits and reproduce the shader's absolute
    // offset lookup, including the partially filled final workgroup.
    super::dispatch_batches(
        indices.len() as u32 / 3,
        0..1,
        2,
        2,
        |offset, count, _, _| {
            for i in (offset..offset + count).step_by(32) {
                let base = indices[i as usize * 3] as usize;
                let slot = (packed >> 8) as usize * 4 + base / GROUP * 2;
                let lo = Vec3::from(pos[slot]);
                let hi = Vec3::from(pos[slot + 1]);
                let points = &pos[base..n.min(base + GROUP)];
                for axis in 0..3 {
                    assert_eq!(
                        lo[axis],
                        points.iter().map(|p| p[axis]).fold(f32::INFINITY, f32::min)
                    );
                    assert_eq!(
                        hi[axis],
                        points
                            .iter()
                            .map(|p| p[axis])
                            .fold(f32::NEG_INFINITY, f32::max)
                    );
                }
            }
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::mesh::PrimitiveTopology;

    #[test]
    fn bounds_preserve_streams_and_index_width() {
        for faces in [1, 16, 17, 32, 33, 16384, 16385] {
            let n = faces * 4;
            let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, default());
            let pos: Vec<_> = (0..n)
                .map(|i| [-(i as f32), (i % 17) as f32, 1.0])
                .collect();
            mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, pos.clone());
            mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0., 1., 0.]; n]);
            let indices = crate::world::terrain_indices(
                n,
                (0..n as u32)
                    .step_by(4)
                    .flat_map(|i| [i, i + 1, i + 2, i, i + 2, i + 3])
                    .collect(),
            );
            mesh.insert_indices(indices.clone());
            append_bounds(&mut mesh, false);
            check_bounds(&mesh);
            assert_eq!(mesh.indices(), Some(&indices));
            assert_eq!(
                &mesh
                    .attribute(Mesh::ATTRIBUTE_POSITION)
                    .unwrap()
                    .as_float3()
                    .unwrap()[..n],
                pos
            );
            assert_eq!(field(6 * faces as u32, n as u32), 0);
        }
    }

    #[test]
    fn missing_or_truncated_tail_falls_back() {
        assert_eq!(field(102, 71), 0);
        assert_eq!(field(102, 72), 17 << 8);
        assert_eq!(field(103, 72), 0);
        assert_eq!(field(u32::MAX, 0), 0);
    }
}
