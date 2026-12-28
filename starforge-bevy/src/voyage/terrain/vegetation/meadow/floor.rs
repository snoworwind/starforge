//! Plants and fallen stems below the grass canopy. Their lifetimes are
//! independent of the tuft directly above them, including at the last LOD.
use super::*;

pub(super) const TREFOIL_DETAIL: f32 = 5.;
const STRAWS: usize = 3;
const STRAW_DRYNESS: f32 = 0.43;

impl Tuft {
    pub(super) fn floor_size(self) -> Option<(usize, usize)> {
        match self.herb {
            // Each stem supports three folded, notched leaflets.
            Herb::Trefoil if self.lod < TREFOIL_DETAIL => Some((26, 36)),
            Herb::Trefoil => Some((4, 9)),
            Herb::Litter if self.dry > STRAW_DRYNESS => Some((STRAWS * 3, STRAWS * 5)),
            Herb::Litter => Some((
                LITTER_LEAVES * LITTER_SIDES,
                LITTER_LEAVES * (LITTER_SIDES + 1),
            )),
            _ => None,
        }
    }

    pub(super) fn ground_cover(self, mesh: &mut Batch, ground: &Batch, vigor: f32) {
        if self.herb == Herb::Trefoil {
            self.trefoil(mesh, ground, vigor);
        } else if self.dry > STRAW_DRYNESS {
            self.thatch(mesh, ground, vigor);
        } else {
            self.litter(mesh, ground, vigor);
        }
    }

    fn trefoil(self, mesh: &mut Batch, ground: &Batch, vigor: f32) {
        let mut rnd = fate(self.seed);
        let angle = rnd() * TAU;
        let tint = Vec3::new(0.071, 0.147, 0.023).lerp(Vec3::new(0.139, 0.202, 0.036), rnd());
        // Retire the second stem and fold the three notches into a
        // single triangle per leaflet. The first stem keeps its origin,
        // height, azimuth and gust phase on both sides of the handoff.
        let detail = smooth((TREFOIL_DETAIL - self.lod) * 0.5);
        let stems = if self.lod < TREFOIL_DETAIL { 2 } else { 1 };
        for i in 0..stems {
            let vigor = if i == 0 { vigor } else { vigor * detail };
            let dir = radial(angle + i as f32 * 2.40);
            let phase = rnd();
            let q = self.root + dir.xz() * (0.086 + 0.07 * rnd());
            let len = (0.082 + 0.123 * rnd()) * vigor;
            let radius = (0.026 + 0.027 * rnd()) * vigor;
            let span = dir.xz().perp() * (0.0016 * vigor);
            let Some((base, across)) = blade_base(ground, q, span) else {
                continue;
            };
            let top = base + (Vec3::Y + 0.49 * dir) * len;
            let j = mesh.positions.len() as u32;
            for sign in [-1., 1.] {
                mesh.vertex(
                    base + across * sign,
                    (tint * 0.42).extend(0.5).to_array(),
                    Vec2::new(0., phase),
                );
            }
            // The stem tip is shared by the three leaflets. Its squared
            // wind coefficient is proportional to its above-ground length.
            let uv = Vec2::new((0.62 * len).sqrt(), phase);
            mesh.vertex(top, (tint * 0.93).extend(0.5).to_array(), uv);
            mesh.idx.extend([j, j + 1, j + 2]);
            for k in 0..3 {
                let axis = radial(angle + i as f32 + k as f32 * (TAU / 3.));
                let cross = axis.cross(Vec3::Y);
                let axis = axis + Vec3::Y * (0.54 * axis.dot(dir) - 0.08);
                let start = mesh.positions.len() as u32;
                let left = Vec4::new(0.94, 0.46, 0.14, 1.14);
                let right = Vec4::new(0.94, -0.46, 0.14, 1.26);
                let mut edge = |p: Vec4| {
                    let [u, v, h, light] = p.to_array();
                    mesh.vertex(
                        top + (axis * u + cross * v + Vec3::Y * h) * radius,
                        (tint * light).extend(0.5 + v * 0.77).to_array(),
                        uv,
                    );
                };
                if self.lod >= TREFOIL_DETAIL {
                    edge(left);
                    edge(right);
                    mesh.idx.extend([j + 2, start, start + 1]);
                    continue;
                }
                edge(
                    Vec4::new(0.47, 0.23, 0.07, 1.035)
                        .lerp(Vec4::new(0.51, 0.48, 0.17, 0.77), detail),
                );
                edge(left.lerp(Vec4::new(1.03, 0.29, 0.12, 1.24), detail));
                edge(((left + right) * 0.5).lerp(Vec4::new(0.86, 0., 0.04, 1.04), detail));
                edge(right.lerp(Vec4::new(1.01, -0.28, 0.17, 1.39), detail));
                edge(
                    Vec4::new(0.47, -0.23, 0.07, 1.095)
                        .lerp(Vec4::new(0.54, -0.47, 0.19, 0.91), detail),
                );
                for a in start..start + 4 {
                    mesh.idx.extend([j + 2, a, a + 1]);
                }
            }
        }
    }

    // Broken, bleached blades lodge across the slope. Sample the terrain
    // at both margins of each kink so even a narrow crease stays covered.
    fn thatch(self, mesh: &mut Batch, ground: &Batch, vigor: f32) {
        let mut rnd = fate(self.seed);
        let angle = rnd() * TAU;
        for _ in 0..STRAWS {
            let dir = radial(angle + 1.72 * (rnd() - 0.5)).xz();
            let a = self.root + Vec2::new(rnd() - 0.5, rnd() - 0.5) * 0.32;
            let width = dir.perp() * ((0.004 + 0.006 * rnd()) * vigor);
            let len = (0.12 + 0.23 * rnd()) * vigor;
            let tip = a + dir * len;
            let b = a.lerp(tip, 0.56) + width * (rnd() - 0.5) * 8.;
            let Some(floor) = contact(ground, a) else {
                continue;
            };
            let tint = Vec3::new(0.141, 0.076, 0.019).lerp(Vec3::new(0.36, 0.264, 0.093), rnd());
            let arch = len * (0.047 + 0.128 * rnd());
            let j = mesh.positions.len() as u32;
            for (p, dy, light) in [
                (a - width, -0.001, 0.62),
                (a + width, -0.001, 0.58),
                (b - width * 0.78, arch, 0.88),
                (b + width * 0.78, arch * 0.79, 0.71),
                (tip, 0.002, 1.05),
            ] {
                let y = contact(ground, p).unwrap_or(floor) + dy;
                mesh.vertex(
                    Vec3::new(p.x, y, p.y),
                    (tint * light).extend(1.).to_array(),
                    Vec2::ZERO,
                );
            }
            mesh.idx
                .extend([j, j + 1, j + 2, j + 2, j + 1, j + 3, j + 2, j + 3, j + 4]);
        }
    }
}
