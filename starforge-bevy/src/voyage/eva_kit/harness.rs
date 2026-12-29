//! The two guide tracks are fixed to the wearer's frame. The traveller
//! runs around the waist independently, while the short pack linkage
//! follows the articulated upper body. All three pieces are ship-local.
use super::super::boarding::Boarding;
use super::*;

pub(super) const TRACK: f32 = Boarding::RAIL_RADIUS - 0.027;
const H: f32 = Boarding::RAIL_HEIGHT;
const POST: Vec3 = Vec3::new(0., 1.14, 0.414);

pub(super) fn parts() -> [Fittings; 3] {
    let mut belt = Fittings::default();
    for (y, colour) in [(H - 0.012, ALLOY), (H + 0.012, SAFETY)] {
        let ring = Torus::new(TRACK - 0.007, TRACK + 0.007)
            .mesh()
            .major_resolution(96)
            .minor_resolution(8)
            .build()
            .transformed_by(Transform::from_xyz(0., y, 0.));
        belt.merge(ring, colour);
    }
    // Load spreader behind the suit, with a split foot below the pack.
    let post = POST - Vec3::Y * 0.115;
    belt.shaft(POST, post, 0.014, SEAL);
    for side in [-1., 1.] {
        let foot = Vec3::new(0.090 * side, H, 0.427);
        belt.shaft(foot, post, 0.011, ALLOY);
        belt.shaft(foot - Vec3::Y * 0.021, foot + Vec3::Y * 0.021, 0.010, SEAL);
    }
    belt.ferrule(POST, Vec3::Z, 0.013, 0.020);
    let mut shoe = Fittings::default();
    shoe.merge(Sphere::new(0.021).mesh().uv(16, 10), SAFETY);
    for side in [-1., 1.] {
        let pin = Vec3::new(0.024 * side, 0., -0.013);
        shoe.shaft(pin - Vec3::Y * 0.021, pin + Vec3::Y * 0.021, 0.009, SEAL);
        shoe.shaft(pin - Vec3::Y * 0.026, pin + Vec3::Y * 0.026, 0.005, ALLOY);
        shoe.shaft(pin, Vec3::ZERO, 0.010, ALLOY);
    }
    let mut link = Fittings::default();
    link.shaft(-Vec3::Y * 0.5, Vec3::Y * 0.5, 0.014, SEAL);
    for s in [-1., 1.] {
        link.shaft(Vec3::Y * (s * 0.31), Vec3::Y * (s * 0.45), 0.017, ALLOY);
    }
    [belt, shoe, link]
}

pub(super) fn pose(feet: Vec3, end: Vec3, rotation: Quat, chest: &Transform) -> [Transform; 3] {
    let belt = Transform::from_translation(feet).with_rotation(rotation);
    let axis = end - feet;
    let shoe =
        Transform::from_translation(end).with_rotation(Quat::from_rotation_y(axis.x.atan2(axis.z)));
    let pack = belt.transform_point(super::super::suit::CHEST + SOCKET);
    let tip = plug_tip(pack, rotation, chest);
    let link = along(belt.transform_point(POST), tip);
    [belt, shoe, link]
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
