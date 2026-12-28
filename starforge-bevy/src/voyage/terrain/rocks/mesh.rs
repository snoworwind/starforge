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

pub(in crate::voyage::terrain) fn finish(mut batch: Batch) -> Mesh {
    // Discard scatter growth capacity before allocating the tangent frame.
    batch.positions.shrink_to_fit();
    batch.uv.shrink_to_fit();
    batch.colors.shrink_to_fit();
    let mut areas = vec![Vec3::ZERO; batch.positions.len()];
    for tri in batch.idx.as_chunks::<3>().0 {
        let [a, b, c] = tri.map(|i| Vec3::from_array(batch.positions[i as usize]));
        let area = (b - a).cross(c - a);
        for &i in tri {
            areas[i as usize] += area;
        }
    }
    // Use the same area weighting and east/south basis as Batch::finish.
    // Build both directions from the full-precision normal before rounding.
    let mut tangents = Vec::with_capacity(areas.len());
    let normals = areas
        .into_iter()
        .map(|area| {
            let n = area.normalize_or_zero();
            let t = (Vec3::X - n * n.x).normalize_or(Vec3::Z);
            tangents.push(pack(t, -1.));
            pack(n, 0.)
        })
        .collect();
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, batch.positions)
    .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, batch.uv)
    .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, batch.colors)
    .with_inserted_indices(Indices::U32(batch.idx));
    // Vertex fetch supplies xyz to the vec3 normal input. The vec4 tangent
    // also carries handedness, exactly -1 on every rock.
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
            // The first face needs the vertical tangent fallback. Shared
            // corners smooth the two faces with unequal areas.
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
        for (attr, w) in [
            (Mesh::ATTRIBUTE_NORMAL, 0),
            (Mesh::ATTRIBUTE_TANGENT, -i16::MAX),
        ] {
            let Some(VertexAttributeValues::Snorm16x4(packed)) = mesh.attribute(attr) else {
                panic!("missing packed tangent frame");
            };
            let original = reference.attribute(attr).unwrap();
            for (i, &[x, y, z, sign]) in packed.iter().enumerate() {
                assert_eq!(sign, w);
                let v = Vec3::new(x as f32, y as f32, z as f32) / i16::MAX as f32;
                let expected = match original {
                    VertexAttributeValues::Float32x3(n) => Vec3::from_array(n[i]),
                    VertexAttributeValues::Float32x4(t) => Vec4::from_array(t[i]).truncate(),
                    _ => unreachable!(),
                };
                assert!(v.distance(expected) < 0.00003);
            }
        }
    }
}
