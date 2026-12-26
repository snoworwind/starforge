//! The character editor uses the same greedily meshed surfaces as the world.
//! A small orthographic depth buffer avoids a second Bevy view, lighting pass
//! and render graph. Rebuild geometry on wardrobe edits, project on drag only.
use super::*;
use bevy_egui::egui::{Color32, ColorImage, Rgba};

const W: usize = 176;
const H: usize = 256;

struct Face {
    origin: Vec3,
    u: Vec3,
    v: Vec3,
    normal: Vec3,
    ink: [Vec3; 4],
}

pub(crate) struct Portrait(Vec<Face>);

impl Portrait {
    pub(crate) fn new(a: &Appearance) -> Self {
        let role = NpcRole::Traveler;
        let p = make_palette(a, role);
        let mut body = JointMesh::default();
        let mut head = JointMesh::default();
        let mut eyes = JointMesh::default();
        torso::model(&mut body, &p, role);
        head::model(&mut head, &mut eyes, &p, a, role);
        let outfit = limbs::outfit(&p, role);
        let mut faces = Vec::new();
        let mut place = |mesh: &JointMesh, pos: Vec3, facing: Quat| {
            for (i, quad) in mesh.positions.as_chunks::<4>().0.iter().enumerate() {
                let [a, b, _, d] = quad.map(Vec3::from);
                faces.push(Face {
                    origin: pos + facing * a,
                    u: facing * (b - a),
                    v: facing * (d - a),
                    normal: facing * Vec3::from(mesh.normals[4 * i]),
                    ink: std::array::from_fn(|j| Vec4::from(mesh.colours[4 * i + j]).truncate()),
                });
            }
        };
        let head_pos = Vec3::Y * 1.554;
        place(&head, head_pos, Quat::IDENTITY);
        place(
            &eyes,
            head_pos + Vec3::new(0., 0.025, 0.225),
            Quat::IDENTITY,
        );
        place(&body, Vec3::Y * 1.02, Quat::IDENTITY);
        for (i, s) in [-1., 1.].into_iter().enumerate() {
            let joint = Vec3::new(s * 0.35, 1.29, 0.);
            let angle = Quat::from_rotation_z(s * 0.11);
            place(&outfit.sleeve, joint, angle);
            place(
                &outfit.arms[i],
                joint + angle * (Vec3::NEG_Y * 0.3),
                angle * Quat::from_rotation_x(-0.22),
            );
            let [thigh, shin, boot] = leg_pose(0.82, Vec3::Y * SOLE, 0.);
            let hip = Vec3::new(s * 0.15, 0.82, 0.);
            let knee = hip + thigh * (Vec3::NEG_Y * BONE);
            place(&outfit.thigh, hip, thigh);
            place(&outfit.shin, knee, thigh * shin);
            place(
                &outfit.boot,
                knee + (thigh * shin) * (Vec3::NEG_Y * BONE),
                thigh * shin * boot,
            );
        }
        Self(faces)
    }

    pub(crate) fn render(&self, yaw: f32) -> ColorImage {
        let view = Quat::from_rotation_x(0.135) * Quat::from_rotation_y(yaw);
        let key = Vec3::new(-0.68, 0.83, 0.85).normalize();
        let rim = Vec3::new(1.0, 0.32, -0.35).normalize();
        let mut image = ColorImage::filled([W, H], Color32::TRANSPARENT);
        let mut depth = vec![f32::NEG_INFINITY; W * H];
        for face in &self.0 {
            let n = view * face.normal;
            if n.z < 0.001 {
                continue;
            }
            let light = Vec3::splat(0.52)
                + Vec3::new(1.2, 1.07, 0.89) * n.dot(key).max(0.)
                + Vec3::new(0.31, 0.63, 0.87) * n.dot(rim).max(0.);
            let a = view * (face.origin - Vec3::Y * 0.966) * 110.
                + Vec3::new(W as f32 * 0.5, H as f32 * 0.5, 0.);
            let u = view * face.u * 110.;
            let v = view * face.v * 110.;
            let area = u.truncate().perp_dot(v.truncate());
            let lo = a + u.min(Vec3::ZERO) + v.min(Vec3::ZERO);
            let hi = a + u.max(Vec3::ZERO) + v.max(Vec3::ZERO);
            for y in lo.y as usize..(hi.y.ceil() as usize).min(H) {
                for x in lo.x as usize..(hi.x.ceil() as usize).min(W) {
                    let delta = Vec2::new(x as f32 + 0.5, y as f32 + 0.5) - a.truncate();
                    let s = delta.perp_dot(v.truncate()) / area;
                    let t = u.truncate().perp_dot(delta) / area;
                    if !(0.0..=1.0).contains(&s) || !(0.0..=1.0).contains(&t) {
                        continue;
                    }
                    let index = y * W + x;
                    let z = a.z + u.z * s + v.z * t;
                    if z > depth[index] {
                        depth[index] = z;
                        let [a, b, c, d] = face.ink;
                        let rgb = a.lerp(b, s).lerp(d.lerp(c, s), t) * light;
                        image[(x, H - 1 - y)] = Rgba::from_rgb(rgb.x, rgb.y, rgb.z).into();
                    }
                }
            }
        }
        image
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotating_the_suit_shows_both_sides_inside_the_frame() {
        let mut a = Appearance::random(912);
        a.helmet = true;
        a.hair_style = "pony".into();
        let portrait = Portrait::new(&a);
        let front = portrait.render(0.);
        for i in 1..=8 {
            let side = portrait.render(i as f32 * std::f32::consts::FRAC_PI_4);
            let visible = |color: Color32| color != Color32::TRANSPARENT;
            assert!(side.pixels.iter().filter(|c| visible(**c)).count() > 5_000);
            assert!((0..W).all(|x| !visible(side[(x, 0)]) && !visible(side[(x, H - 1)])));
            assert!((0..H).all(|y| !visible(side[(0, y)]) && !visible(side[(W - 1, y)])));
            if i == 4 {
                assert_ne!(side.pixels, front.pixels);
            }
        }
    }
}
