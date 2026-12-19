//! 无下载模型时的巡航艇：机体、座舱、灯光各一批，所有部件在本地坐标中烘焙。

use bevy::prelude::*;

#[derive(Component)]
pub struct Nozzles(pub(super) Vec<Vec3>);

fn painted(mut mesh: Mesh, transform: Transform, color: Color) -> Mesh {
    let tint = color.to_linear().to_f32_array();
    mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, vec![tint; mesh.count_vertices()]);
    mesh.transformed_by(transform)
}

fn panel(size: Vec3, pos: Vec3, rotation: Quat, color: Color) -> Mesh {
    painted(
        Cuboid::from_size(size).into(),
        Transform::from_translation(pos).with_rotation(rotation),
        color,
    )
}

fn join(batch: &mut Mesh, part: Mesh) {
    batch
        .merge(&part)
        .expect("indexed ship primitives share the same vertex layout");
}

pub(super) fn build(key: &str) -> ([Mesh; 3], Nozzles) {
    let (body, nose, span, depth, engines, accent) = super::ship_profile(key);
    let paint = match key {
        "S" => Color::srgb(0.56, 0.41, 0.25),
        "A" => Color::srgb(0.39, 0.35, 0.52),
        "B" => Color::srgb(0.22, 0.43, 0.49),
        _ => Color::srgb(0.52, 0.61, 0.68),
    };
    let carbon = Color::srgb(0.12, 0.16, 0.21);
    let mut hull = panel(body, Vec3::Z * 0.26, Quat::IDENTITY, paint);
    let mut lamps = panel(
        Vec3::new(body.x * 0.68, 0.065, 0.13),
        Vec3::new(0.0, body.y * 0.51, 0.69),
        Quat::IDENTITY,
        accent,
    );
    // Low-poly bow and raised glass; the largest bow stops short of the collision box.
    let bow = Sphere::new(1.0).mesh().uv(12, 6);
    join(
        &mut hull,
        painted(
            bow,
            Transform::from_xyz(0.0, 0.0, -nose * 0.60).with_scale(Vec3::new(
                body.x * 0.48,
                body.y * 0.46,
                body.z * 0.42,
            )),
            paint,
        ),
    );
    let glass = Sphere::new(1.0).mesh().uv(16, 8).transformed_by(
        Transform::from_xyz(0.0, body.y * 0.48, -0.74).with_scale(Vec3::new(
            body.x * 0.29,
            body.y * 0.32,
            body.z * 0.32,
        )),
    );

    for side in [-1.0f32, 1.0] {
        let wing = Vec3::new(side * span * 0.32, -0.09, 0.25);
        let sweep = Quat::from_rotation_y(-side * if key == "B" { 0.43 } else { 0.26 });
        join(
            &mut hull,
            panel(Vec3::new(span * 0.50, 0.20, depth), wing, sweep, paint),
        );
        // Wingtip stripe, position light and twin canted stabilizers, visible in chase view.
        let tip = wing + sweep * Vec3::new(side * span * 0.212, 0.0, 0.0);
        join(
            &mut hull,
            panel(Vec3::new(0.20, 0.22, depth * 1.03), tip, sweep, accent),
        );
        let nav = if side < 0.0 {
            Color::linear_rgb(2.0, 0.06, 0.02)
        } else {
            Color::linear_rgb(0.08, 1.6, 0.48)
        };
        join(
            &mut lamps,
            panel(
                Vec3::new(0.13, 0.13, 0.28),
                tip + sweep * Vec3::new(0.0, 0.13, depth * 0.46),
                sweep,
                nav,
            ),
        );
        let fin = Quat::from_rotation_z(-side * 0.34) * Quat::from_rotation_x(0.32);
        let base = Vec3::new(side * body.x * 0.43, body.y * 0.48, body.z * 0.35);
        join(
            &mut hull,
            panel(Vec3::new(0.14, 0.86, 0.86), base, fin, carbon),
        );
        join(
            &mut hull,
            panel(
                Vec3::new(0.15, 0.11, 0.88),
                base + fin * Vec3::Y * 0.42,
                fin,
                accent,
            ),
        );
        if key == "S" {
            join(
                &mut hull,
                panel(
                    Vec3::new(0.84, 0.70, 1.75),
                    Vec3::new(side * span * 0.44, -0.18, 0.75),
                    Quat::IDENTITY,
                    carbon,
                ),
            );
        }
    }
    // Center a single engine or space pairs/triples symmetrically; the old S
    // layout placed both the second and third nozzle at the same coordinate.
    let mut exhaust = Vec::with_capacity(engines);
    for i in 0..engines {
        let x = (i as f32 - (engines - 1) as f32 * 0.5) * 1.04;
        exhaust.push(Vec3::new(x, -0.07, body.z * 0.5 + 0.90));
        let nozzle = |radius, length, offset, color| {
            painted(
                Cylinder::new(radius, length).mesh().resolution(10).build(),
                Transform::from_xyz(x, -0.07, body.z * 0.5 + offset)
                    .with_rotation(Quat::from_rotation_x(std::f32::consts::FRAC_PI_2)),
                color,
            )
        };
        join(&mut hull, nozzle(0.39, 1.04, 0.29, carbon));
        join(&mut hull, nozzle(0.41, 0.12, 0.58, accent));
        join(
            &mut lamps,
            nozzle(0.28, 0.09, 0.82, Color::linear_rgb(0.02, 0.78, 2.1)),
        );
        join(
            &mut lamps,
            nozzle(0.14, 0.05, 0.87, Color::linear_rgb(1.2, 2.2, 2.8)),
        );
    }
    ([hull, glass, lamps], Nozzles(exhaust))
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::mesh::VertexAttributeValues;

    #[test]
    fn fallback_meshes_fit_ship_envelope_and_have_valid_indices() {
        let bounds = Vec3::from(super::super::SHIP_BOX);
        for class in crate::data::SHIP_CLASSES {
            let (batches, nozzles) = build(class.key);
            assert!(nozzles.0.windows(2).all(|pair| pair[0].x < pair[1].x));
            assert!(nozzles.0.iter().map(|v| v.x).sum::<f32>().abs() < 1e-6);
            for mesh in batches {
                let Some(VertexAttributeValues::Float32x3(vertices)) =
                    mesh.attribute(Mesh::ATTRIBUTE_POSITION)
                else {
                    panic!("missing vertices")
                };
                assert_eq!(vertices.len(), mesh.count_vertices());
                for point in vertices {
                    assert!(
                        Vec3::from(*point).abs().cmple(bounds).all(),
                        "{}: {point:?}",
                        class.key
                    );
                }
                assert!(mesh.indices().unwrap().iter().all(|i| i < vertices.len()));
            }
        }
    }
}
