//! New growth at boot distance. A fern unrolls a triangular rachis
//! from the crown. Woody stems put out folded leaves at the three
//! branch joints. Both use 48 triangles, all in the shrub batch.
use super::*;

const RANGE: f32 = 7.;

pub(super) fn cost(distance: f32) -> usize {
    if distance < RANGE { 48 } else { 0 }
}

// Sample a covered patch of the corresponding leaf. Keep a finite
// area on every face, including after UV packing. Constant UVs can
// produce an undefined footprint with anisotropic sampling.
struct Shoot<'a, F> {
    mesh: &'a mut Batch,
    tint: Vec3,
    uv: Vec2,
    flex: F,
}

impl<F: Fn(Vec3) -> f32> Shoot<'_, F> {
    fn vertex(&mut self, pos: Vec3, gain: Vec3, offset: Vec2) -> u32 {
        let index = self.mesh.positions.len() as u32;
        self.mesh.vertex(
            pos,
            (self.tint * gain).extend((self.flex)(pos)).to_array(),
            self.uv + offset / 1024.,
        );
        index
    }

    // Transport the triangular section through the curl with a
    // common binormal. The youngest, innermost pinnae are still
    // wrapped tightly about the advancing tip.
    fn crozier(&mut self, foot: Vec3, dir: Vec3, size: f32) {
        let shape = [
            (0., 0., 0.015),
            (0.04, 0.27, 0.014),
            (0.13, 0.56, 0.013),
            (0.18, 0.78, 0.015),
            (0.24, 0.86, 0.023),
            (0.33, 0.84, 0.029),
            (0.35, 0.76, 0.032),
            (0.29, 0.73, 0.028),
            (0.27, 0.78, 0.003),
        ];
        let points = shape.map(|(x, y, _)| foot + (dir * x + Vec3::Y * y) * size);
        let across = dir.cross(Vec3::Y);
        for (i, p) in points.into_iter().enumerate() {
            let axis = points[(i + 1).min(points.len() - 1)] - points[i.saturating_sub(1)];
            let normal = across.cross(axis).normalize_or(-dir);
            let gain = Vec3::new(0.70, 0.50, 0.29).lerp(Vec3::new(2.32, 1.29, 0.65), i as f32 / 8.);
            let first = self.mesh.positions.len() as u32;
            for (x, y, u) in [(1., 0., -1.), (-0.5, 0.8660254, 0.), (-0.5, -0.8660254, 1.)] {
                self.vertex(
                    p + (across * x + normal * y) * (shape[i].2 * size),
                    gain,
                    Vec2::new(u, i as f32 * 0.25 - 1.),
                );
            }
            if i != 0 {
                for k in 0..3 {
                    let a = first + k;
                    let b = first + (k + 1) % 3;
                    self.mesh.idx.extend([a - 3, b, b - 3, a - 3, a, b]);
                }
            }
        }
    }

    fn flush(&mut self, joint: Vec3, dir: Vec3, size: f32, age: f32) {
        let axis = (dir * (0.41 + 0.38 * age) + Vec3::Y).normalize();
        let across = dir.cross(Vec3::Y);
        let normal = across.cross(axis);
        let step = |x: f32| {
            let (s, c) = x.sin_cos();
            across * c + normal * s
        };
        let bud = joint + axis * (size * 0.73);
        let start = self.vertex(joint, Vec3::new(0.28, 0.18, 0.21), -Vec2::Y);
        let ring = [0., 2.0943952, 4.1887903].map(|angle| {
            self.vertex(
                bud + step(angle) * (size * 0.031),
                Vec3::new(0.52, 0.34, 0.23),
                Vec2::new((angle + 0.36).cos() * 0.72, -0.17),
            )
        });
        let tip = self.vertex(joint + axis * size, Vec3::new(1.12, 0.64, 0.31), Vec2::Y);
        for k in 0..3 {
            let (a, b) = (ring[k], ring[(k + 1) % 3]);
            self.mesh.idx.extend([start, a, b, a, tip, b]);
        }
        // Split the leaf normals from the closed bud. Copy positions
        // and wind weights exactly to keep the petioles attached.
        let bases = ring.map(|i| {
            let v = i as usize;
            let base = self.mesh.positions.len() as u32;
            self.mesh.vertex(
                self.mesh.positions[v].into(),
                self.mesh.colors[v],
                self.mesh.uv[v].into(),
            );
            base
        });
        // The two halves share a raised midrib. Older leaves open
        // wider than the tender, bronzed pair next to the shoot.
        for k in 0..5 {
            let t = k as f32 * 0.25;
            let radial = step(k as f32 * 2.3999631);
            let along = (radial * (1. - 0.51 * t) + axis * (0.18 + 0.84 * t)).normalize();
            let centre = bud + along * (size * (0.23 - 0.08 * t));
            let half = axis.cross(radial) * (size * (0.083 - 0.026 * t));
            let shade = Vec3::new(0.39, 0.53, 0.43).lerp(Vec3::new(1.39, 0.57, 0.33), t * age);
            let a = self.vertex(centre + half, shade, Vec2::new(-1., 0.47));
            let b = self.vertex(centre - half, shade * 0.83, Vec2::new(1., 0.47));
            let end = self.vertex(
                bud + along * (size * (0.43 - 0.14 * t)) + axis * (size * 0.052),
                shade * 1.27,
                Vec2::Y,
            );
            let base = bases[k % 3];
            self.mesh.idx.extend([base, a, end, base, end, b]);
        }
    }
}

pub(super) struct Growth {
    pub(super) size: f32,
    pub(super) tint: Vec3,
    pub(super) heading: [f32; 3],
    pub(super) rect: [f32; 4],
}

impl Growth {
    pub(super) fn add(
        self,
        mesh: &mut Batch,
        nodes: [Vec3; 3],
        distance: f32,
        mut gene: impl FnMut() -> f32,
        flex: impl Fn(Vec3) -> f32,
    ) {
        if cost(distance) == 0 {
            return;
        }
        let size = self.size * smooth((RANGE - distance) / 4.);
        let [l, t, r, b] = self.rect;
        let (u, v) = if self.rect == leaf::SPRIG {
            (0.64, 0.08)
        } else {
            (0.5, 0.065)
        };
        let mut shoot = Shoot {
            mesh,
            tint: self.tint,
            uv: Vec2::new(l.lerp(r, u), t.lerp(b, v)),
            flex,
        };
        if self.rect == leaf::FERN {
            let dir = radial(self.heading[1] + 0.72 + 0.78 * gene());
            // At 3,200 m one vertical f32 step is about 0.24 mm.
            // A tightly coiled tip can flatten before the rest of the
            // stem. Retract the last 3 cm under the root instead.
            let scale = 0.66 + 0.66 * gene();
            let height = size.max(0.03);
            let foot = nodes[0] - Vec3::Y * ((height - size) * scale * 1.2);
            shoot.crozier(foot, dir, height * scale);
        } else {
            // Retain a subpixel socket until the shared cost cutoff.
            let size = size.max(0.004);
            for (node, angle) in nodes.into_iter().zip(self.heading) {
                let age = gene();
                let dir = radial(angle + 1.31 * (gene() - 0.5));
                shoot.flush(node, dir, size * (0.31 + 0.39 * gene()), age);
            }
        }
    }
}
