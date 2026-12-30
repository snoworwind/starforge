//! Recessed cold-gas valves. A section is revolved from the manifold
//! out to the rolled lip and back into the divergent throat. No flame or
//! light source: the apparent brightness comes from the actual shell.
use super::*;
use bevy::{
    asset::RenderAssetUsages,
    mesh::{Indices, PrimitiveTopology},
};

const N: usize = 16;
const SATIN: [f32; 4] = [0.245, 0.277, 0.305, 1.];
const BORE: [f32; 4] = [0.082, 0.092, 0.102, 1.];
const LIP: [f32; 4] = [0.68, 0.69, 0.67, 1.];

// Axial station and radius in mm; each edge has separate normals so
// the polished rim does not bleed its highlight down into the bore.
const PROFILE: [(f32, f32, [f32; 4]); 12] = [
    (14., 21., SATIN),
    (31., 21., ALLOY),
    (33., 19., SEAL),
    (36., 19., SATIN),
    (38., 21., ALLOY),
    (44., 22., LIP),
    (46., 20., ALLOY),
    (46., 17., SATIN),
    (44., 15., BORE),
    (35., 7., SEAL),
    (33., 6., SEAL),
    (33., 0., SEAL),
];

pub(super) fn bell(center: Vec3, axis: Vec3) -> Mesh {
    let u = axis.any_orthonormal_vector();
    let v = axis.cross(u);
    let radial: [Vec3; N] = std::array::from_fn(|i| {
        let (s, c) = (std::f32::consts::TAU * i as f32 / N as f32).sin_cos();
        u * c + v * s
    });
    let capacity = (PROFILE.len() - 1) * 2 * N;
    let mut positions = Vec::with_capacity(capacity);
    let mut normals = Vec::with_capacity(capacity);
    let mut colours = Vec::with_capacity(capacity);
    let mut indices = Vec::<u32>::with_capacity(3 * capacity);
    for pair in PROFILE.windows(2) {
        let (a, r, colour) = pair[0];
        let (b, t, _) = pair[1];
        let base = positions.len() as u32;
        for (i, &dir) in radial.iter().enumerate() {
            let normal = (dir * (b - a) - axis * (t - r)).normalize();
            positions.push((center + (axis * a + dir * r) * 0.001).to_array());
            normals.push(normal.to_array());
            colours.push(colour);
            let next = (i + 1) % N;
            if t == 0. {
                indices.extend([base + i as u32, base + next as u32, base + N as u32]);
            } else {
                positions.push((center + (axis * b + dir * t) * 0.001).to_array());
                normals.push(normal.to_array());
                colours.push(colour);
                let j = base + 2 * i as u32;
                let k = base + 2 * next as u32;
                indices.extend([j, k, j + 1, j + 1, k, k + 1]);
            }
        }
        if t == 0. {
            positions.push((center + axis * (b * 0.001)).to_array());
            normals.push(axis.to_array());
            colours.push(colour);
        }
    }
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, vec![[0_f32; 2]; positions.len()])
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
    .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, colours)
    .with_inserted_indices(Indices::U32(indices))
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::mesh::VertexAttributeValues;

    #[test]
    fn bores_are_recessed_with_outward_faces_and_no_zero_area_caps() {
        for axis in [Vec3::Y, Vec3::NEG_Y, Vec3::Z, Vec3::new(-0.8, 0., -0.6)] {
            let mesh = bell(Vec3::ZERO, axis);
            let read = |key| {
                let VertexAttributeValues::Float32x3(data) = mesh.attribute(key).unwrap() else {
                    panic!("missing valve data")
                };
                data.iter()
                    .copied()
                    .map(Vec3::from_array)
                    .collect::<Vec<_>>()
            };
            let vertices = read(Mesh::ATTRIBUTE_POSITION);
            let normals = read(Mesh::ATTRIBUTE_NORMAL);
            assert_eq!(
                vertices.len(),
                mesh.attribute(Mesh::ATTRIBUTE_COLOR).unwrap().len()
            );
            let indices: Vec<_> = mesh.indices().unwrap().iter().collect();
            assert_eq!(indices.len(), 3 * N * 21);
            for &[a, b, c] in indices.as_chunks::<3>().0 {
                let n = (vertices[b] - vertices[a]).cross(vertices[c] - vertices[a]);
                assert!(n.length_squared() > 1e-14);
                for i in [a, b, c] {
                    assert!(normals[i].is_normalized() && n.normalize().dot(normals[i]) > 0.97);
                    let p = vertices[i];
                    if p.reject_from_normalized(axis).length() < 0.005 {
                        assert!((p.dot(axis) - 0.033).abs() < 1e-6);
                    }
                }
            }
        }
    }
}
