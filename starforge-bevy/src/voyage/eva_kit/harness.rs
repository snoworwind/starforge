//! Load tape runs from the existing pressure suit belt to a single
//! articulated swivel. Its outboard eye is the physical cable endpoint;
//! the swept clearance around the suit is not an external metal hoop.
use super::super::boarding::Boarding;
use super::*;

pub(super) const FERRULE: f32 = 0.027;
const H: f32 = Boarding::RAIL_HEIGHT;
const BACK: Vec3 = Vec3::new(0., 1.015, 0.146);
const WEB: [f32; 4] = [0.064, 0.074, 0.080, 1.];
const SELVEDGE: [f32; 4] = [0.27, 0.20, 0.108, 1.];

// Length is normalized along Y, matching along(). Width, binding and seam
// thickness stay in metres as the load direction and jacket pose change.
fn tape(width: f32) -> Fittings {
    let mut kit = Fittings::default();
    let mut panel = |x, y, z, w, h, d, c| {
        let part = Mesh::from(Cuboid::new(w, h, d)).transformed_by(Transform::from_xyz(x, y, z));
        kit.merge(part, c);
    };
    panel(0., 0., 0., width, 1., 0.006, WEB);
    for side in [-1., 1.] {
        panel(
            side * (0.5 * width - 0.002),
            0.,
            0.,
            0.002,
            0.98,
            0.0066,
            SELVEDGE,
        );
        // Sewn turnbacks at both ends and two contrasting bar tacks.
        panel(0., 0.398 * side, 0., width + 0.002, 0.202, 0.009, SEAL);
        for mark in [0.319, 0.344] {
            panel(0., side * mark, 0., width - 0.003, 0.009, 0.0096, SELVEDGE);
        }
    }
    kit
}

pub(super) fn parts() -> [Fittings; 3] {
    let mut yoke = tape(0.041);
    for y in [-0.41, 0.41] {
        yoke.shaft(
            Vec3::new(-0.024, y, 0.),
            Vec3::new(0.024, y, 0.),
            0.006,
            ALLOY,
        );
    }

    let mut shoe = Fittings::default();
    shoe.merge(Sphere::new(0.018).mesh().uv(16, 10), ALLOY);
    shoe.shaft(-Vec3::Z * 0.045, -Vec3::Z * 0.014, 0.014, SEAL);
    shoe.shaft(-Vec3::Z * 0.033, -Vec3::Z * 0.025, 0.016, SAFETY);
    // Captive cross pin, split cheeks and recessed heads.
    for side in [-1., 1.] {
        let ear = Vec3::X * (side * 0.015);
        shoe.shaft(ear - Vec3::Z * 0.036, ear - Vec3::Z * 0.054, 0.005, ALLOY);
        shoe.shaft(ear - Vec3::Z * 0.053, Vec3::Z * -0.053, 0.0055, ALLOY);
        shoe.shaft(ear - Vec3::Z * 0.038, Vec3::Z * -0.038, 0.005, ALLOY);
    }
    let mut link = tape(0.024);
    link.shaft(-Vec3::Y * 0.5, -Vec3::Y * 0.34, 0.020, SEAL);
    link.shaft(-Vec3::Y * 0.36, -Vec3::Y * 0.31, 0.018, ALLOY);
    [yoke, shoe, link]
}

pub(super) fn pose(feet: Vec3, end: Vec3, rotation: Quat, chest: &Transform) -> [Transform; 3] {
    let body = Transform::from_translation(feet).with_rotation(rotation);
    let axis = (end - feet).with_y(0.).normalize_or(rotation * Vec3::Z);
    let yaw = Quat::from_rotation_y(axis.x.atan2(axis.z));
    let shoe = Transform::from_translation(end).with_rotation(yaw);
    let pack = body.transform_point(super::super::suit::CHEST + SOCKET);
    let tip = plug_tip(pack, rotation, chest);
    // Construct a stable transverse axis for the flat tape even when
    // the astronaut rotates independently from the swivel.
    let strap = |base: Vec3, tip: Vec3, frame: Quat| {
        let mut tf = along(base, tip);
        let dir = (tip - base).normalize_or(Vec3::Y);
        let side = (frame * Vec3::X)
            .reject_from_normalized(dir)
            .normalize_or(Vec3::X);
        tf.rotation = Quat::from_mat3(&Mat3::from_cols(side, dir, side.cross(dir)));
        tf
    };
    let yoke = strap(body.transform_point(BACK), tip, rotation);
    // Intersect the direction of pull with the overbelt, allowing for
    // the buckle and pouch. Embed the ferrule root a few mm into it.
    let local = rotation.inverse() * axis;
    let radius = 1. / (local.x / 0.169).hypot(local.z / 0.121);
    let contact = feet + axis * radius + Vec3::Y * (H + 0.093);
    let link = strap(contact, end - axis * 0.053, yaw);
    [yoke, shoe, link]
}

#[test]
fn rotating_tape_joins_the_belt_to_the_physical_swivel() {
    let feet = Vec3::new(11., -3.4, -22.);
    let chest = Transform::from_translation(super::super::suit::CHEST)
        .with_rotation(Quat::from_rotation_y(0.24));
    for i in 0..180 {
        let rot = Quat::from_rotation_y(i as f32 * 0.037);
        let axis = Quat::from_rotation_y(i as f32 * 0.19) * Vec3::Z;
        let end = feet + Vec3::Y * H + axis * Boarding::RAIL_RADIUS;
        let [yoke, shoe, link] = pose(feet, end, rot, &chest);
        assert_eq!(shoe.translation, end);
        assert!(
            link.transform_point(Vec3::Y * 0.5)
                .distance(end - axis * 0.053)
                < 1e-5
        );
        assert!(
            yoke.transform_point(Vec3::Y * 0.5)
                .distance(feet + rot * chest.transform_point(SOCKET))
                < 1e-5
        );
        let root = link.transform_point(Vec3::NEG_Y * 0.5) - feet;
        assert!((0.1209..0.1691).contains(&root.xz().length()));
        assert!(link.rotation.is_normalized() && yoke.rotation.is_normalized());
    }
}

#[cfg(test)]
pub(in crate::voyage) fn vertices() -> Vec<Vec3> {
    let end = Vec3::new(0., H, Boarding::RAIL_RADIUS);
    let chest = Transform::from_translation(super::super::suit::CHEST);
    let poses = pose(Vec3::ZERO, end, Quat::IDENTITY, &chest);
    let mut out = Vec::new();
    for (part, tf) in parts().into_iter().zip(poses) {
        let mesh = part.0.unwrap();
        let Some(bevy::mesh::VertexAttributeValues::Float32x3(vertices)) =
            mesh.attribute(Mesh::ATTRIBUTE_POSITION)
        else {
            panic!()
        };
        out.extend(
            vertices
                .iter()
                .map(|v| tf.transform_point(Vec3::from_array(*v))),
        );
    }
    out
}
