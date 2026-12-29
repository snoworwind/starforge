//! Dry rock uses StandardMaterial with a tangent-space normal map. Keep the
//! split fracture edges, repeating UVs and bright mineral colours intact.
use super::*;
use bevy::mesh::VertexAttributeValues;

fn pack(v: Vec3, w: f32) -> [i16; 4] {
    (v.extend(w) * i16::MAX as f32)
        .round()
        .to_array()
        .map(|c| c as i16)
}

#[derive(Default, Clone, Copy)]
struct Frame {
    area: Vec3,
    along: Vec3,
    winding: f32,
}

impl Frame {
    fn packed(self) -> ([i16; 4], [i16; 4]) {
        let n = self.area.normalize_or(Vec3::Y);
        let t = (self.along - n * n.dot(self.along))
            .try_normalize()
            .unwrap_or_else(|| n.any_orthonormal_vector());
        let sign = if self.winding > 0. { 1. } else { -1. };
        (pack(n, 0.), pack(t, sign))
    }
}

// Each fracture wall has a different UV chart. Follow U around the
// rock, including mirrored caps and slanted strata. Weight directions by
// geometric area so nearly edge-on or tiny UV triangles cannot dominate.
fn frames(batch: &Batch) -> Vec<Frame> {
    let mut frames = vec![Frame::default(); batch.positions.len()];
    for tri in batch.idx.as_chunks::<3>().0 {
        let [a, b, c] = tri.map(|i| Vec3::from_array(batch.positions[i as usize]));
        let [p, q, r] = tri.map(|i| Vec2::from_array(batch.uv[i as usize]));
        let (ab, ac) = (b - a, c - a);
        let (u, v) = (q - p, r - p);
        let area = ab.cross(ac);
        let det = u.perp_dot(v);
        let (along, winding) = if det.abs() > 1e-6 * (u.length_squared() + v.length_squared()) {
            // Normalizing dP/dU cancels the determinant magnitude. Bevy
            // reconstructs the V axis as sign * cross(normal, tangent).
            let signed = area.length().copysign(det);
            ((ab * v.y - ac * u.y).normalize_or_zero() * signed, signed)
        } else {
            (Vec3::ZERO, 0.)
        };
        for &i in tri {
            let frame = &mut frames[i as usize];
            frame.area += area;
            frame.along += along;
            frame.winding += winding;
        }
    }
    frames
}

pub(in crate::voyage::terrain) fn finish(mut batch: Batch) -> Mesh {
    // Discard scatter growth capacity before allocating the tangent frame.
    batch.positions.shrink_to_fit();
    batch.uv.shrink_to_fit();
    batch.colors.shrink_to_fit();
    let (normals, tangents): (Vec<_>, Vec<_>) =
        frames(&batch).into_iter().map(Frame::packed).unzip();
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, batch.positions)
    .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, batch.uv)
    .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, batch.colors)
    .with_inserted_indices(Indices::U32(batch.idx));
    // Vertex fetch supplies xyz to the vec3 normal input. The vec4 tangent
    // carries the handedness of each local chart in its fourth component.
    for (mut attr, values) in [
        (Mesh::ATTRIBUTE_NORMAL, normals),
        (Mesh::ATTRIBUTE_TANGENT, tangents),
    ] {
        let data = VertexAttributeValues::Snorm16x4(values);
        attr.format = (&data).into();
        mesh.insert_attribute(attr, data);
    }
    mesh.compress_indices();
    mesh
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packed_frames_match_the_normal_mapped_surface() {
        let sample = || {
            let mut batch = Batch::default();
            let p = Vec3::new(43., 21124., -72.);
            for d in [Vec3::ZERO, Vec3::Y, Vec3::Z, Vec3::new(0.8, 1.5, 0.1)] {
                batch.vertex(p + d, [1.13, 0.6, 0.08, 1.], d.yz() - 0.25);
            }
            // A vertical wall and a sloping face share two corners.
            // Their unequal areas must contribute to the packed normal.
            batch.idx.extend([0, 1, 2, 2, 1, 3]);
            batch
        };
        let reference = sample().finish();
        let mesh = finish(sample());
        assert_eq!(mesh.get_vertex_size(), 52);
        assert_eq!(
            mesh.get_index_buffer_bytes(),
            reference.get_index_buffer_bytes()
        );
        for attr in [
            Mesh::ATTRIBUTE_POSITION,
            Mesh::ATTRIBUTE_UV_0,
            Mesh::ATTRIBUTE_COLOR,
        ] {
            assert_eq!(mesh.attribute(attr), reference.attribute(attr));
        }
        let Some(VertexAttributeValues::Snorm16x4(packed)) = mesh.attribute(Mesh::ATTRIBUTE_NORMAL)
        else {
            panic!("missing packed normals");
        };
        let expected = reference
            .attribute(Mesh::ATTRIBUTE_NORMAL)
            .unwrap()
            .as_float3()
            .unwrap();
        for (&[x, y, z, w], n) in packed.iter().zip(expected) {
            assert_eq!(w, 0);
            let v = Vec3::new(x as f32, y as f32, z as f32) / i16::MAX as f32;
            assert!(v.distance(Vec3::from_array(*n)) < 0.00003);
        }
    }

    #[test]
    fn tangent_follows_the_uv_chart_on_mirrored_and_vertical_faces() {
        for (u, v) in [(Vec3::Z, -Vec3::Y), (Vec3::X, Vec3::Z), (Vec3::Y, Vec3::X)] {
            for mirror in [-1., 1., 0.] {
                let mut batch = Batch::default();
                for (p, uv) in [
                    (Vec3::ZERO, Vec2::ZERO),
                    (u, Vec2::X * mirror),
                    (v, Vec2::Y),
                ] {
                    batch.vertex(p, [1.; 4], uv);
                }
                batch.idx.extend([0, 1, 2]);
                let mesh = finish(batch);
                let Some(VertexAttributeValues::Snorm16x4(packed)) =
                    mesh.attribute(Mesh::ATTRIBUTE_TANGENT)
                else {
                    panic!("missing packed tangent frame");
                };
                for &[x, y, z, w] in packed {
                    let tangent = Vec3::new(x as f32, y as f32, z as f32) / i16::MAX as f32;
                    let normal = u.cross(v);
                    assert!(tangent.is_normalized() && tangent.dot(normal).abs() < 1e-5);
                    if mirror != 0. {
                        assert_eq!(tangent, u * mirror);
                        assert_eq!(normal.cross(tangent) * (w as f32).signum(), v);
                    }
                }
            }
        }
    }
}
