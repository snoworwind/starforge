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

pub(super) fn fit(mesh: &mut Mesh, feet: [f32; 6]) -> bool {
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
    // One shared morph target translates each leg by its own stroke.
    // It is built once with the private mesh. Only the scalar weight
    // changes while the impact spring rings down.
    let mut pivots = Vec::with_capacity(positions.len());
    for ((([x, y, z], normal), tangent), &[weight, slope]) in positions
        .iter_mut()
        .zip(normals)
        .zip(tangents)
        .zip(rig.iter())
    {
        let offset = feet[leg(*x, *z)];
        *y += offset * weight;
        pivots.push(MorphAttributes::new(
            Vec3::Y * offset,
            Vec3::ZERO,
            Vec3::ZERO,
        ));
        // voyage_undercarriage.bind records d(weight)/dy for each shaft.
        // The local Jacobian is diag(1, scale, 1). Use its inverse transpose
        // on normals and the forward map on tangents, keeping handedness.
        let scale = 1. + slope * offset;
        if scale != 1. {
            let [a, b, c] = *normal;
            *normal = Vec3::new(a, b / scale, c).normalize().to_array();
            let [a, b, c, sign] = *tangent;
            *tangent = Vec3::new(a, b * scale, c)
                .normalize()
                .extend(sign)
                .to_array();
        }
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
    let scale = (deployed - compression).max(0.08);
    transform.scale.y = scale;
    transform.translation.y = -5.96 * (1. - deployed) - GROUND_CLEARANCE * (deployed - scale);
    if let Some(MeshMorphWeights::Value { weights }) = morph {
        // A common scale would shrink the offset of every fitted sole.
        // The GPU applies morphs first, so compensate in unscaled space.
        weights[0] = (deployed - scale) / scale;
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
            let p: &[[f32; 3]] = bytemuck::cast_slice(stream("POSITION"));
            let n: &[[f32; 3]] = bytemuck::cast_slice(stream("NORMAL"));
            let t: &[[f32; 4]] = bytemuck::cast_slice(stream("TANGENT"));
            let rig: &[[f32; 2]] = bytemuck::cast_slice(stream("TEXCOORD_1"));
            assert_eq!([n.len(), t.len(), rig.len()], [p.len(); 3]);
            for sign in [-1., 0., 1.] {
                let feet = [1., -1., 0.25, -0.5, -1., 1.].map(|k| sign * k * limit);
                let mut mesh = Mesh::new(
                    PrimitiveTopology::TriangleList,
                    RenderAssetUsages::default(),
                )
                .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, p.to_vec())
                .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, n.to_vec())
                .with_inserted_attribute(Mesh::ATTRIBUTE_TANGENT, t.to_vec())
                .with_inserted_attribute(Mesh::ATTRIBUTE_UV_1, rig.to_vec());
                assert!(fit(&mut mesh, feet));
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
                for compression in [0., 0.024, 0.048] {
                    let mut transform = Transform::IDENTITY;
                    let mut morph = MeshMorphWeights::Value { weights: vec![0.] };
                    assert!(deploy(&mut transform, 1., compression, Some(&mut morph)));
                    let MeshMorphWeights::Value { weights } = morph else {
                        unreachable!()
                    };
                    for (i, &[x, y, z]) in pos.iter().enumerate() {
                        if (p[i][1] + GROUND_CLEARANCE).abs() < 1e-5 {
                            let shoe = Vec3::new(x, y, z) + pivots[i].position * weights[0];
                            let actual = transform.transform_point(shoe).y;
                            assert!((actual + GROUND_CLEARANCE - feet[leg(x, z)]).abs() < 1e-5);
                        }
                    }
                }
                for j in 0..6 {
                    assert!(knee[j] >= 12 && flex[j] > 0);
                    assert!((lowest[j] + GROUND_CLEARANCE - feet[j]).abs() < 1e-5);
                }
            }
        }
    }
}
