//! Two telescopic lift rams share one mesh with the flexible guide beams.
//! Stage ends move with travel. The machined collars and cross braces
//! keep their physical thickness until they nest inside the coaming.
use super::*;
use bevy::mesh::{VertexAttributeValues, morph::MorphAttributes};

const MOUNT: f32 = -2.68;
const TIP: f32 = -10.232;
// The walking surface (between the tread ridges) is 11 mm higher
// than the steel under the rams. Sink both collars into the plate by
// 4 mm so its edge does not show a 9 mm slit from a low angle.
const SEAT: f32 = -10.245;
const COLLARS: [f32; 3] = [-5.923, -8.342, TIP];
const BRACE_STEP: f32 = 6.884 * 0.177;

fn station(y: f32, plane: f32) -> bool {
    (y - plane).abs() < 0.0001
}

// The three tubes in voyage_ships.airlock have 10 mm and 2 mm gaps.
// Seat the thinner sections 12 mm inside the preceding sleeve. Only the
// straight axial walls get longer, leaving their tangent frames intact.
fn joint(y: &mut f32) -> f32 {
    for (start, end) in [(-5.933, COLLARS[0]), (-8.344, COLLARS[1])] {
        if station(*y, start) {
            *y = end + 0.012;
            return 0.;
        }
    }
    for bottom in COLLARS {
        if station(*y, bottom + 0.092) {
            return 0.092;
        }
    }
    // Six shoes per guide, each anchored at its own centre.
    for i in 0..6 {
        let dy = *y - (-3.162 - BRACE_STEP * i as f32);
        if station(dy.abs(), 0.0805) {
            return dy;
        }
    }
    0.
}

pub(super) fn fit(mesh: &mut Mesh) -> bool {
    let Some(VertexAttributeValues::Float32x3(points)) =
        mesh.attribute_mut(Mesh::ATTRIBUTE_POSITION)
    else {
        return false;
    };
    let offsets = points
        .iter_mut()
        .map(|p| MorphAttributes::new(Vec3::Y * joint(&mut p[1]), Vec3::ZERO, Vec3::ZERO))
        .collect();
    mesh.set_morph_targets(offsets);
    true
}

pub(super) fn position(transform: &mut Transform, offset: f32) -> bool {
    let tip = SEAT + offset;
    let scale = (MOUNT - tip) / (MOUNT - TIP);
    transform.scale.y = scale.max(0.001);
    transform.translation.y = MOUNT * (1. - transform.scale.y);
    scale > 0.001
}

pub(super) fn weight(scale: f32) -> f32 {
    // Morph precedes scale. Below 20% travel the twelve braces start
    // nesting, bounding displacement and keeping neighbours separate.
    scale.max(0.2).recip() - 1.
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::{asset::RenderAssetUsages, mesh::PrimitiveTopology};

    #[test]
    fn terrace_shift_never_moves_a_stowed_lift_or_its_mount() {
        for i in 0..=100 {
            let extension = i as f32 / 100.;
            let mut flat = Transform::IDENTITY;
            let mut shifted = Transform::IDENTITY;
            for outer in [0., 0.5, 1.] {
                lift(&mut flat, extension, outer, true);
                for shift in [-1.2, 1.6] {
                    shifted_lift(&mut shifted, extension, outer, true, shift);
                    assert_eq!(flat.translation.x, shifted.translation.x);
                    if extension <= 0.31 || outer == 1. {
                        assert_eq!(flat.translation.y, shifted.translation.y);
                    }
                    let mut ram = Transform::IDENTITY;
                    if shifted_lift(&mut ram, extension, outer, false, shift) {
                        let at = |h| ram.transform_point(Vec3::Y * h).y;
                        assert!(station(at(MOUNT), MOUNT));
                        assert!(station(at(TIP), SEAT + shifted.translation.y));
                    }
                }
            }
        }
    }

    #[test]
    fn exported_rams_stay_seated_and_braces_keep_clear() {
        for path in MODELS {
            let (doc, data, base) = super::super::tests::glb(path);
            let part = &doc["meshes"][0]["primitives"][PISTONS];
            let acc = &doc["accessors"][part["attributes"]["POSITION"].as_u64().unwrap() as usize];
            let view = &doc["bufferViews"][acc["bufferView"].as_u64().unwrap() as usize];
            let start = base + view["byteOffset"].as_u64().unwrap() as usize;
            let end = start + view["byteLength"].as_u64().unwrap() as usize;
            let original: &[[f32; 3]] = bytemuck::cast_slice(&data[start..end]);
            let mut mesh = Mesh::new(
                PrimitiveTopology::TriangleList,
                RenderAssetUsages::default(),
            )
            .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, original.to_vec());
            assert!(fit(&mut mesh));
            let Some(VertexAttributeValues::Float32x3(points)) =
                mesh.attribute(Mesh::ATTRIBUTE_POSITION)
            else {
                unreachable!()
            };
            let offsets = mesh.morph_targets().unwrap();
            assert_eq!(points.len(), offsets.len());
            for shift in [-1.2, 0., 1.6] {
                for i in 1..=100 {
                    let mut ram = Transform::IDENTITY;
                    let mut deck = Transform::IDENTITY;
                    let outer = 1. - i as f32 * 0.01;
                    assert!(shifted_lift(&mut ram, 1., outer, false, shift));
                    assert!(shifted_lift(&mut deck, 1., outer, true, shift));
                    let height = LOWER_DECK * outer + (PLATFORM_FLOOR + shift) * (1. - outer);
                    assert!(station(deck.translation.y + PLATFORM_FLOOR, height));
                    let scale = ram.scale.y;
                    let y = |height| {
                        let j = original
                            .iter()
                            .position(|p| station(p[1], height))
                            .unwrap_or_else(|| panic!("{path}: missing station {height}"));
                        ram.transform_point(
                            Vec3::from_array(points[j]) + offsets[j].position * weight(scale),
                        )
                        .y
                    };
                    assert!(station(y(MOUNT), MOUNT));
                    assert!(station(y(TIP), deck.translation.y + SEAT));
                    assert!(y(-5.933) > y(COLLARS[0]));
                    assert!(y(-8.344) > y(COLLARS[1]));
                    let retained = (scale / 0.2).min(1.);
                    for end in COLLARS {
                        assert!(station(y(end + 0.092) - y(end), 0.092 * retained));
                    }
                    let mut previous = y(MOUNT);
                    for j in 0..6 {
                        let centre = -3.162 - j as f32 * BRACE_STEP;
                        let top = y(centre + 0.0805);
                        let bottom = y(centre - 0.0805);
                        assert!(top < previous && bottom > y(TIP));
                        assert!(station(top - bottom, 0.161 * retained));
                        previous = bottom;
                    }
                }
            }
        }
    }
}
