//! Fit the six independent jacks once per landing site. Pivot faces, nuts,
//! ankle joints and sole plates stay rigid even at the end of the stroke.
use super::super::terrain::MAX_STROKE;
use super::*;
use bevy::mesh::VertexAttributeValues::{Float32x2, Float32x3, Float32x4};
use bevy::mesh::morph::MorphAttributes;

fn leg(x: f32, z: f32) -> usize {
    let pair = if z < -12. {
        0
    } else if z < 8. {
        2
    } else {
        4
    };
    pair + usize::from(x > 0.)
}

// Bound travel by the exported member with the steepest weight gradient.
// Even the shortest fully compressed strut must have a positive Jacobian.
const MAX_GRADIENT: f32 = 0.34;

fn travel_amplitude(load: f32, offset: f32) -> f32 {
    let demand = 0.082 * (load * 6.).clamp(0., 2.).sqrt();
    demand.min(0.10 * (MAX_GRADIENT.recip() - offset.abs()))
}

fn flex(w: f32) -> f32 {
    4. * w * (1. - w)
}

// GPU interpolation is linear over a triangle, even if the displacement
// of its corners was sampled from a quadratic. On hard faces accumulate
// the in-plane gradient of that interpolant, weighted by triangle area.
// Rounded fittings keep their smooth analytic normals at the seams.
fn facet_gradients(mesh: &Mesh) -> Option<Vec<Vec4>> {
    let Some(Float32x3(p)) = mesh.attribute(Mesh::ATTRIBUTE_POSITION) else {
        return None;
    };
    let Some(Float32x3(n)) = mesh.attribute(Mesh::ATTRIBUTE_NORMAL) else {
        return None;
    };
    let Some(Float32x2(rig)) = mesh.attribute(Mesh::ATTRIBUTE_UV_1) else {
        return None;
    };
    let mut sums = vec![Vec4::ZERO; p.len()];
    let mut indices = mesh.indices()?.iter();
    while let (Some(a), Some(b), Some(c)) = (indices.next(), indices.next(), indices.next()) {
        if rig[a][1] == 0. {
            continue;
        }
        let [origin, b_pos, c_pos] = [a, b, c].map(|i| Vec3::from_array(p[i]));
        let u = b_pos - origin;
        let v = c_pos - origin;
        let cross = u.cross(v);
        let area = cross.length();
        if area < 1e-9 {
            continue;
        }
        let axis = cross / area;
        if [a, b, c]
            .into_iter()
            .any(|i| axis.distance_squared(Vec3::from_array(n[i])) > 1e-6)
        {
            continue;
        }
        let [h, hb, hc] = [a, b, c].map(|i| flex(rig[i][0]));
        let gradient = v.cross(axis) * (hb - h) + axis.cross(u) * (hc - h);
        for i in [a, b, c] {
            sums[i] += gradient.extend(area);
        }
    }
    Some(sums)
}

pub(super) fn fit(mesh: &mut Mesh, feet: [f32; 6], loads: [f32; 6]) -> bool {
    let facets = facet_gradients(mesh);
    let Ok(
        [
            Some((_, Float32x3(positions))),
            Some((_, Float32x3(normals))),
            Some((_, Float32x4(tangents))),
            Some((_, Float32x2(rig))),
        ],
    ) = mesh.try_disjoint_attributes_mut([
        &Mesh::ATTRIBUTE_POSITION.id,
        &Mesh::ATTRIBUTE_NORMAL.id,
        &Mesh::ATTRIBUTE_TANGENT.id,
        &Mesh::ATTRIBUTE_UV_1.id,
    ])
    else {
        return false;
    };
    let feet = feet.map(|offset| offset.clamp(-MAX_STROKE, MAX_STROKE));
    // One target flexes six independent linkages. Only its scalar
    // weight changes while the impact spring rings down.
    let amplitudes: [f32; 6] = std::array::from_fn(|i| travel_amplitude(loads[i], feet[i]));
    let mut pivots = Vec::with_capacity(positions.len());
    for (i, ((([x, y, z], normal), tangent), &[weight, slope])) in positions
        .iter_mut()
        .zip(normals)
        .zip(tangents)
        .zip(rig.iter())
        .enumerate()
    {
        let index = leg(*x, *z);
        let offset = feet[index];
        *y += offset * weight;
        // voyage_undercarriage.bind records d(weight)/dy for each shaft.
        // The local Jacobian is diag(1, scale, 1). Use its inverse transpose
        // on normals and the forward map on tangents, keeping handedness.
        let scale = 1. + slope * offset;
        let n = Vec3::from_array(*normal);
        let t = Vec4::from_array(*tangent);
        // Cofactor normals and forward tangents are affine in scale.
        // Divide each delta by its *base* length: normalizing the target
        // separately tilts reflections during partial or negative travel.
        let cofactor = Vec3::new(n.x * scale, n.y, n.z * scale);
        let forward = t.truncate().with_y(t.y * scale);
        let inv_n = cofactor.length_recip();
        let inv_t = forward.length_recip();
        if scale != 1. {
            *normal = (cofactor * inv_n).to_array();
            *tangent = (forward * inv_t).extend(t.w).to_array();
        }
        let amplitude = amplitudes[index];
        let gradient = match facets.as_ref().map(|f| f[i]) {
            Some(g) if g.w > 0. => g.truncate() / g.w,
            _ => Vec3::Y * (4. * slope * (1. - 2. * weight)),
        } * amplitude;
        // Rank-one update J = I + Y ⊗ grad(displacement).
        pivots.push(MorphAttributes::new(
            Vec3::Y * (amplitude * flex(weight)),
            (n * gradient.y - gradient * n.y) * inv_n,
            Vec3::Y * (gradient.dot(t.truncate()) * inv_t),
        ));
    }
    mesh.set_morph_targets(pivots);
    true
}

pub(super) fn deploy(
    transform: &mut Transform,
    extension: f32,
    compression: f32,
    morph: Option<&mut MeshMorphWeights>,
) -> bool {
    // Retract around the trunnions in the ventral wells. Once the shoes
    // touch down, absorb the impact at the top without lifting the soles.
    let travel = extension * extension * (3. - 2. * extension);
    let deployed = 0.08 + 0.92 * travel;
    transform.scale.y = deployed;
    transform.translation.y = -5.96 * (1. - deployed);
    if let Some(MeshMorphWeights::Value { weights }) = morph {
        let impulse = travel * compression.clamp(-1., 1.);
        if weights[0] != impulse {
            weights[0] = impulse;
        }
    }
    travel > 0.001
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::{asset::RenderAssetUsages, mesh::PrimitiveTopology};

    #[test]
    fn exported_rigs_hold_their_axles_and_contact_planes_at_full_travel() {
        let limit = MAX_STROKE;
        for path in MODELS {
            let (doc, data, base) = super::super::tests::glb(path);
            let attrs = &doc["meshes"][0]["primitives"][GEAR]["attributes"];
            let stream = |name: &str| {
                let acc = &doc["accessors"][attrs[name].as_u64().unwrap() as usize];
                assert_eq!(acc["componentType"], 5126);
                let view = &doc["bufferViews"][acc["bufferView"].as_u64().unwrap() as usize];
                let start = base + view["byteOffset"].as_u64().unwrap() as usize;
                &data[start..start + view["byteLength"].as_u64().unwrap() as usize]
            };
            let primitive = &doc["meshes"][0]["primitives"][GEAR];
            let acc = &doc["accessors"][primitive["indices"].as_u64().unwrap() as usize];
            let view = &doc["bufferViews"][acc["bufferView"].as_u64().unwrap() as usize];
            let start = base + view["byteOffset"].as_u64().unwrap() as usize;
            let bytes = &data[start..start + view["byteLength"].as_u64().unwrap() as usize];
            let indices: Vec<u32> = match acc["componentType"].as_u64() {
                Some(5123) => bytemuck::cast_slice::<_, u16>(bytes)
                    .iter()
                    .copied()
                    .map(u32::from)
                    .collect(),
                Some(5125) => bytemuck::cast_slice(bytes).to_vec(),
                _ => panic!("unexpected gear indices"),
            };
            let p: &[[f32; 3]] = bytemuck::cast_slice(stream("POSITION"));
            let n: &[[f32; 3]] = bytemuck::cast_slice(stream("NORMAL"));
            let t: &[[f32; 4]] = bytemuck::cast_slice(stream("TANGENT"));
            let rig: &[[f32; 2]] = bytemuck::cast_slice(stream("TEXCOORD_1"));
            assert_eq!([n.len(), t.len(), rig.len()], [p.len(); 3]);
            for sign in [-1., 0., 1., 1.8 / limit] {
                let feet = [1., -1., 0.25, -0.5, -1., 1.].map(|k| sign * k * limit);
                let mut mesh = Mesh::new(
                    PrimitiveTopology::TriangleList,
                    RenderAssetUsages::default(),
                )
                .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, p.to_vec())
                .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, n.to_vec())
                .with_inserted_attribute(Mesh::ATTRIBUTE_TANGENT, t.to_vec())
                .with_inserted_attribute(Mesh::ATTRIBUTE_UV_1, rig.to_vec());
                mesh.insert_indices(bevy::mesh::Indices::U32(indices.clone()));
                let gradients = facet_gradients(&mesh).unwrap();
                let loads = [0.08, 0.22, 0.23, 0.15, 0.18, 0.14];
                assert!(fit(&mut mesh, feet, loads));
                let Some(Float32x3(pos)) = mesh.attribute(Mesh::ATTRIBUTE_POSITION) else {
                    unreachable!()
                };
                let Some(Float32x3(normals)) = mesh.attribute(Mesh::ATTRIBUTE_NORMAL) else {
                    unreachable!()
                };
                let Some(Float32x4(tangents)) = mesh.attribute(Mesh::ATTRIBUTE_TANGENT) else {
                    unreachable!()
                };
                let mut lowest = [f32::INFINITY; 6];
                let mut knee = [0; 6];
                let mut flex = [0; 6];
                for (i, &[x, y, z]) in pos.iter().enumerate() {
                    let j = leg(x, z);
                    lowest[j] = lowest[j].min(y);
                    for extension in [0.18, 0.5, 1.] {
                        let mut transform = Transform::IDENTITY;
                        assert!(deploy(&mut transform, extension, 0., None));
                        crate::voyage::terrain::check_vertex(
                            j,
                            feet[j],
                            transform.transform_point(Vec3::new(x, y, z)),
                            extension == 1. && (p[i][1] + GROUND_CLEARANCE).abs() < 1e-5,
                        );
                    }
                    assert_eq!([x, z], [p[i][0], p[i][2]]);
                    let [weight, slope] = rig[i];
                    assert!(1. - slope.abs() * limit > 0.);
                    if weight == 0. && slope == 0. {
                        assert_eq!(y, p[i][1]);
                    } else if weight == 0.56 && slope == 0. {
                        knee[j] += 1;
                        assert!((y - p[i][1] - 0.56 * feet[j]).abs() < 1e-5);
                        assert_eq!(normals[i], n[i]);
                    }
                    let normal = Vec3::from_array(normals[i]);
                    let tangent = Vec4::from_array(tangents[i]);
                    assert!(normal.is_normalized() && tangent.truncate().is_normalized());
                    assert!(normal.dot(tangent.truncate()).abs() < 1e-5);
                    assert_eq!(tangent.w, t[i][3]);
                    if slope != 0. {
                        // The fitted normal must also be perpendicular to
                        // the original bitangent after stretching the shaft.
                        let mut b = Vec3::from_array(n[i]).cross(Vec4::from_array(t[i]).truncate());
                        b.y *= 1. + slope * feet[j];
                        assert!(normal.dot(b).abs() < 1e-5);
                        flex[j] += 1;
                    }
                }
                let pivots = mesh.morph_targets().expect("missing impact pivots");
                assert_eq!(pivots.len(), p.len());
                for compression in [-1., -0.2, 0., 0.58, 1.] {
                    let mut transform = Transform::IDENTITY;
                    let mut morph = MeshMorphWeights::Value { weights: vec![0.] };
                    assert!(deploy(&mut transform, 1., compression, Some(&mut morph)));
                    let MeshMorphWeights::Value { weights } = morph else {
                        unreachable!()
                    };
                    for (i, &[x, y, z]) in pos.iter().enumerate() {
                        let [w, gradient] = rig[i];
                        assert!(gradient.abs() <= MAX_GRADIENT);
                        let j = leg(x, z);
                        let stroke = travel_amplitude(loads[j], feet[j]);
                        let dy = 4. * stroke * w * (1. - w);
                        let vertex = transform
                            .transform_point(Vec3::new(x, y, z) + pivots[i].position * weights[0]);
                        assert!((vertex.y - y - compression * dy).abs() < 1e-5);
                        if gradient == 0. && (w == 0. || w == 1.) {
                            assert_eq!(vertex.y, y);
                            assert_eq!(pivots[i].normal, Vec3::ZERO);
                        }
                        let jacobian =
                            1. + gradient * (feet[j] + 4. * stroke * (1. - 2. * w) * compression);
                        assert!(jacobian > 0.02);
                        let deformed_n =
                            Vec3::from_array(normals[i]) + pivots[i].normal * weights[0];
                        let deformed_t = Vec4::from_array(tangents[i]).truncate()
                            + pivots[i].tangent * weights[0];
                        assert!(deformed_n.normalize().dot(deformed_t.normalize()).abs() < 1e-5);
                        if gradients[i].w == 0. {
                            let expected_n = Vec3::from_array(n[i]).with_y(n[i][1] / jacobian);
                            let expected_t =
                                Vec4::from_array(t[i]).truncate().with_y(t[i][1] * jacobian);
                            assert!(deformed_n.normalize().distance(expected_n.normalize()) < 1e-5);
                            assert!(deformed_t.normalize().distance(expected_t.normalize()) < 1e-5);
                        }
                        crate::voyage::terrain::check_vertex(
                            j,
                            feet[j],
                            vertex,
                            (p[i][1] + GROUND_CLEARANCE).abs() < 1e-5,
                        );
                        if (p[i][1] + GROUND_CLEARANCE).abs() < 1e-5 {
                            let shoe = Vec3::new(x, y, z) + pivots[i].position * weights[0];
                            let actual = transform.transform_point(shoe).y;
                            assert!((actual + GROUND_CLEARANCE - feet[leg(x, z)]).abs() < 1e-5);
                        }
                    }
                    // Independent witness: reconstruct geometric normals
                    // from indexed, displaced triangles, with no rig derivative.
                    let mut checked = 0;
                    for face in indices.as_chunks::<3>().0 {
                        let ids = [face[0], face[1], face[2]].map(|i| i as usize);
                        if rig[ids[0]][1] == 0. {
                            continue;
                        }
                        let axis = |[a, b, c]: [Vec3; 3]| (b - a).cross(c - a).normalize_or_zero();
                        let original = axis(ids.map(|i| Vec3::from_array(p[i])));
                        if ids
                            .iter()
                            .any(|&i| original.distance(Vec3::from_array(n[i])) > 0.00087)
                        {
                            continue;
                        }
                        let actual =
                            axis(ids.map(|i| {
                                Vec3::from_array(pos[i]) + pivots[i].position * compression
                            }));
                        for i in ids {
                            let shaded = (Vec3::from_array(normals[i])
                                + pivots[i].normal * compression)
                                .normalize();
                            assert!(
                                actual.distance(shaded) < 0.005,
                                "{path} {ids:?} {sign} {compression} {actual} {shaded}"
                            );
                        }
                        checked += 1;
                    }
                    assert!(checked >= 4800);
                }
                for j in 0..6 {
                    assert!(knee[j] >= 12 && flex[j] > 0);
                    assert!((lowest[j] + GROUND_CLEARANCE - feet[j]).abs() < 1e-5);
                }
            }
        }
    }
}

#[cfg(test)]
mod touchdown {
    use super::*;
    use crate::voyage::CameraFeel;

    #[test]
    fn touchdown_is_independent_of_engine_phase_and_frame_intervals() {
        for body in 0..5 {
            let mut reference = CameraFeel::default();
            reference.touchdown(body);
            assert_eq!(reference.compression(), 0.);
            reference.settle(0.1);
            let peak = reference.compression();
            assert!((0.3..0.65).contains(&peak));
            for steps in [1, 3, 6, 12, 14, 24, 50] {
                let mut feel = CameraFeel {
                    phase: 999.999,
                    ..default()
                };
                feel.touchdown(body);
                for _ in 0..steps {
                    feel.settle(0.1 / steps as f32);
                }
                assert!((feel.compression() - peak).abs() < 1e-6);
                feel.settle(0.24);
                assert!(feel.compression() < 0.);
                feel.touchdown(body);
                assert_eq!(feel.compression(), 0.);
                feel.settle(2.);
                assert_eq!(feel.compression(), 0.);
            }
        }
    }

    #[test]
    fn loaded_dampers_move_independently_and_respect_the_end_stops() {
        assert_eq!(travel_amplitude(0., 0.), 0.);
        assert!(travel_amplitude(0.08, 0.) < travel_amplitude(0.21, 0.));
        for offset in [-MAX_STROKE, 0., MAX_STROKE] {
            for i in 0..=100 {
                let load = i as f32 * 0.01;
                let d = travel_amplitude(load, offset);
                assert!((0. ..0.117).contains(&d));
                assert!(MAX_GRADIENT * (offset.abs() + 4.2 * d) < 1.);
            }
        }
    }
}
