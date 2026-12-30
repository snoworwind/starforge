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
fn incident(positions: &[[f32; 3]], uv: &[[f32; 2]], tri: [u32; 3]) -> Frame {
    let [a, b, c] = tri.map(|i| Vec3::from_array(positions[i as usize]));
    let [p, q, r] = tri.map(|i| Vec2::from_array(uv[i as usize]));
    let (ab, ac) = (b - a, c - a);
    let (u, v) = (q - p, r - p);
    let area = ab.cross(ac);
    let det = u.perp_dot(v);
    let (along, winding) = if det.abs() > 1e-6 * (u.length_squared() + v.length_squared()) {
        // An orthogonal frame cannot follow both derivatives on a
        // sheared chart. Bisect their angular error instead of making
        // the entire distortion fall on the green normal channel.
        // B = sign * cross(N,T), so V contributes sign * cross(V,N).
        let signed = area.length().copysign(det);
        let du = (ab * v.y - ac * u.y).normalize_or_zero();
        let dv = (ac * u.x - ab * v.x).normalize_or_zero();
        let fit = du * signed + dv.cross(area);
        (fit.normalize_or_zero() * signed.abs(), signed)
    } else {
        (Vec3::ZERO, 0.)
    };

    Frame {
        area,
        along,
        winding,
    }
}
fn frames(batch: &mut Batch) -> impl Iterator<Item = Frame> + use<> {
    let mut frames = vec![Frame::default(); batch.positions.len()];
    let mut split = Vec::new();
    for tri in batch.idx.as_chunks_mut::<3>().0 {
        let Frame {
            area,
            along,
            winding,
        } = incident(&batch.positions, &batch.uv, *tri);
        for index in tri {
            let i = *index as usize;
            let frame = &mut frames[i];
            // A deep undercut can fold a strip back on itself. Averaging
            // across that lip points the normal into the stone. Likewise
            // a mirrored chart must not interpolate opposite signs of W.
            if frame.area.dot(area) < 0. || frame.winding * winding < 0. {
                *index = (frames.len() + split.len()) as u32;
                split.push((
                    i,
                    Frame {
                        area,
                        along,
                        winding,
                    },
                ));
                continue;
            }
            frame.area += area;
            frame.along += along;
            frame.winding += winding;
        }
    }
    // The running area can rotate further as more triangles arrive.
    // Revisit the original faces against the final average. Reserve a
    // small margin for tangent skew before reaching a 90-degree fold.
    // Recompute a tangent only on faces that need an additional split.
    const MIN_COS: f32 = 0.22;
    for tri in batch.idx.as_chunks_mut::<3>().0 {
        let original = tri.map(|i| {
            if (i as usize) < frames.len() {
                i
            } else {
                split[i as usize - frames.len()].0 as u32
            }
        });
        let [a, b, c] = original.map(|i| Vec3::from_array(batch.positions[i as usize]));
        let n = (b - a).cross(c - a);
        let limit = MIN_COS * MIN_COS * n.length_squared();
        for index in tri {
            let i = *index as usize;
            let Some(frame) = frames.get(i) else { continue };
            let dot = n.dot(frame.area);
            if dot < 0. || dot * dot < limit * frame.area.length_squared() {
                *index = (frames.len() + split.len()) as u32;
                split.push((i, incident(&batch.positions, &batch.uv, original)));
            }
        }
    }
    // Append only draw vertices, with identical position and UV. Reserve
    // the exact shortfall rather than doubling the large scatter buffers.
    batch.positions.reserve_exact(split.len());
    batch.colors.reserve_exact(split.len());
    batch.uv.reserve_exact(split.len());
    for &(i, _) in &split {
        batch.positions.push(batch.positions[i]);
        batch.colors.push(batch.colors[i]);
        batch.uv.push(batch.uv[i]);
    }
    // Stream the two runs directly to the packer. Growing the main frame
    // buffer for a handful of creases can copy the entire rock field.
    frames
        .into_iter()
        .chain(split.into_iter().map(|(_, frame)| frame))
}

pub(in crate::voyage::terrain) fn finish(mut batch: Batch) -> Mesh {
    let frames = frames(&mut batch);
    // Discard growth capacity before allocating packed attributes.
    batch.positions.shrink_to_fit();
    batch.uv.shrink_to_fit();
    batch.colors.shrink_to_fit();
    let (normals, tangents): (Vec<_>, Vec<_>) = frames.map(Frame::packed).unzip();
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
    fn folded_lips_and_mirrored_seams_keep_the_same_triangles() {
        for fold in [false, true] {
            let mut batch = Batch::default();
            let p = if fold {
                Vec3::new(0.2, 0.2, 0.1)
            } else {
                Vec3::X + Vec3::Y
            };
            let uv = if fold { Vec2::ONE } else { Vec2::splat(0.2) };
            for (i, (p, uv)) in [
                (Vec3::ZERO, Vec2::ZERO),
                (Vec3::X, Vec2::X),
                (Vec3::Y, Vec2::Y),
                (p, uv),
            ]
            .into_iter()
            .enumerate()
            {
                batch.vertex(p, [i as f32; 4], uv);
            }
            let original = [0, 1, 2, 2, 1, 3];
            batch.idx.extend(original);
            let frames: Vec<_> = frames(&mut batch).collect();
            assert_eq!(frames.len(), 6);
            for (&new, old) in batch.idx.iter().zip(original) {
                assert_eq!(batch.positions[new as usize], batch.positions[old as usize]);
                assert_eq!(batch.colors[new as usize], batch.colors[old as usize]);
                assert_eq!(batch.uv[new as usize], batch.uv[old as usize]);
            }
            for tri in batch.idx.as_chunks::<3>().0 {
                let [a, b, c] = tri.map(|i| Vec3::from_array(batch.positions[i as usize]));
                let [u, v, w] = tri.map(|i| Vec2::from_array(batch.uv[i as usize]));
                for &i in tri {
                    let frame = frames[i as usize];
                    assert_eq!(frame.area, (b - a).cross(c - a));
                    assert!(frame.winding * (v - u).perp_dot(w - u) > 0.);
                }
            }
        }
    }

    #[test]
    fn later_facets_cannot_turn_earlier_normals_into_the_rock() {
        let mut batch = Batch::default();
        batch.vertex(Vec3::ZERO, [1.; 4], Vec2::ZERO);
        // Each successive face is less than a right angle from the
        // running sum, but the large final face eclipses the first.
        for (angle, weight) in [(0_f32, 1.), (80., 10.), (145., 100.)] {
            let i = batch.positions.len() as u32;
            let (s, c) = angle.to_radians().sin_cos();
            batch.vertex(Vec3::X, [1.; 4], Vec2::X);
            batch.vertex(Vec3::new(0., c, s) * weight, [1.; 4], Vec2::Y * weight);
            batch.idx.extend([0, i, i + 1]);
        }
        let basis: Vec<_> = frames(&mut batch).collect();
        for tri in batch.idx.as_chunks::<3>().0 {
            let face = incident(&batch.positions, &batch.uv, *tri);
            for &i in tri {
                assert!(face.area.dot(basis[i as usize].area) > 0.);
            }
        }
    }

    #[test]
    fn skewed_chart_shares_angular_error_between_both_normal_axes() {
        for mirror in [1., -1.] {
            let mut batch = Batch::default();
            let a = Vec3::X;
            let b = Vec3::X + Vec3::Y;
            for (p, uv) in [
                (Vec3::ZERO, Vec2::ZERO),
                (a, Vec2::X * mirror),
                (b, Vec2::Y),
            ] {
                batch.vertex(p, [1.; 4], uv);
            }
            batch.idx.extend([0, 1, 2]);
            let (_, [x, y, z, w]) = frames(&mut batch).next().unwrap().packed();
            let t = Vec3::new(x as f32, y as f32, z as f32) / i16::MAX as f32;
            let v = Vec3::Z.cross(t) * (w as f32).signum();
            let alignment = (std::f32::consts::FRAC_PI_8).cos();
            assert!((t.dot(a * mirror) - alignment).abs() < 3e-5);
            assert!((v.dot(b.normalize()) - alignment).abs() < 3e-5);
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
