//! Split an octahedron on the unit sphere. Displacing shared directions with
//! the same field keeps craters and mineral seams closed across face boundaries.
use super::geometry::Batch;
use bevy::prelude::*;

const VARIANTS: usize = 5;

#[derive(Default)]
pub(super) struct RockLibrary {
    meshes: [Handle<Mesh>; VARIANTS],
    surface: Handle<StandardMaterial>,
}

impl RockLibrary {
    pub fn new(meshes: &mut Assets<Mesh>, mats: &mut Assets<StandardMaterial>, seed: u32) -> Self {
        Self {
            meshes: std::array::from_fn(|i| meshes.add(build(seed.wrapping_add(i as u32)))),
            surface: mats.add(StandardMaterial {
                perceptual_roughness: 0.86,
                ..default()
            }),
        }
    }

    pub fn parts(&self, angle: f32) -> (Mesh3d, MeshMaterial3d<StandardMaterial>) {
        let index = angle.to_bits() as usize % VARIANTS;
        (
            Mesh3d(self.meshes[index].clone()),
            MeshMaterial3d(self.surface.clone()),
        )
    }
}

pub(super) fn hit(start: Vec3, end: Vec3, tf: &Transform) -> bool {
    if !super::segment_hits_sphere(start, end, tf.translation, tf.scale.max_element()) {
        return false;
    }
    let local = |p| (tf.rotation.inverse() * (p - tf.translation)) / tf.scale;
    super::segment_hits_sphere(local(start), local(end), Vec3::ZERO, 0.95)
}

fn build(seed: u32) -> Mesh {
    let mut rng = crate::rng::Rng::new(seed);
    let impact = Vec3::new(rng.range_f(-1., 1.), 0.5, rng.range_f(-1., 1.)).normalize();
    let crystals = [
        (0x286471, 0x65caca, 0xaffce7),
        (0x785334, 0xeda852, 0xffdf92),
        (0x395789, 0x7ba0d5, 0xb0e0ff),
        (0x6b546f, 0xac86cd, 0xe0bdf1),
    ];
    let (ore, prism, tip) = crystals[rng.range(crystals.len())];
    let field = |p: Vec3, f: f32| crate::rng::vnoise3(p.x * f, p.y * f, p.z * f, 0xA516, seed);
    let shape = |p: Vec3| {
        let basin = (1. - p.distance(impact) / 0.49).max(0.);
        let rim = (1. - (p.distance(impact) - 0.5).abs() * 6.).max(0.);
        p * (0.51 + field(p, 1.49) * 0.34 + field(p, 6.) * 0.11 - basin * 0.26 + rim * 0.04)
    };
    let mut batch = Batch::default();
    let mut triangle = |a: Vec3, b: Vec3, c: Vec3| {
        let mid = (a + b + c) / 3.;
        let seam = mid.y + 0.5 * mid.x + field(mid, 3.) * 0.32;
        let color = if seam.abs() < 0.105 && field(mid, 5.) > 0.33 {
            [ore, prism, ore][rng.range(3)]
        } else if mid.distance(impact) < 0.32 {
            0x403946
        } else {
            let layer = ((seam * 5. + field(mid, 6.)).floor() as i32).rem_euclid(4);
            [0x6d6e79, 0x847770, 0x928679, 0x605860][layer as usize]
        };
        batch.face(&[shape(a), shape(b), shape(c)], color);
    };
    fn split(a: Vec3, b: Vec3, c: Vec3, n: u32, emit: &mut impl FnMut(Vec3, Vec3, Vec3)) {
        if n == 0 {
            emit(a, b, c);
            return;
        }
        let ab = (a + b).normalize();
        let bc = (b + c).normalize();
        let ca = (c + a).normalize();
        for [v, w, u] in [[a, ab, ca], [ab, b, bc], [ca, bc, c], [ab, bc, ca]] {
            split(v, w, u, n - 1, emit);
        }
    }
    let ring = [Vec3::X, Vec3::NEG_Z, Vec3::NEG_X, Vec3::Z, Vec3::X];
    for pair in ring.windows(2) {
        split(Vec3::Y, pair[0], pair[1], 3, &mut triangle);
        split(Vec3::NEG_Y, pair[1], pair[0], 3, &mut triangle);
    }
    // Crystal clusters grow through the seam with pale fractured tips.
    for cluster in 0..3 {
        let angle = cluster as f32 * std::f32::consts::TAU / 3. + 0.55;
        for _ in 0..4 {
            let (s, c) = (angle + rng.range_f(-0.15, 0.15)).sin_cos();
            let dir = Vec3::new(c, -0.5 * c - rng.range_f(0.08, 0.25), s).normalize();
            let rot = Quat::from_rotation_arc(Vec3::Z, dir);
            let r = rng.range_f(0.052, 0.132);
            let length = rng.range_f(0.81, 0.995);
            batch.loft(
                rot,
                &[
                    (dir * 0.53, r * 1.34, r * 1.4, ore),
                    (dir * (length - 0.15), r, r * 1.2, prism),
                    (dir * (length - 0.05), r * 0.85, r, tip),
                    (dir * length, r * 0.24, r * 0.26, tip),
                ],
            );
        }
    }
    batch.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn proxy_respects_axis_and_scale() {
        for seed in 0..VARIANTS {
            super::super::geometry::assert_geometry(&build(seed as u32), Vec3::ONE);
        }
        let tf = Transform::from_scale(Vec3::new(16., 8., 12.));
        let pass = |tf| hit(Vec3::new(0., 10., -30.), Vec3::new(0., 10., 30.), tf);
        assert!(!pass(&tf));
        assert!(pass(&tf.with_rotation(Quat::from_rotation_z(
            std::f32::consts::FRAC_PI_2
        ))));
    }
}
