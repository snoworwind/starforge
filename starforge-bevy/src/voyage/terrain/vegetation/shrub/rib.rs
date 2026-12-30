//! Resolve the centre line of a shoot at walking distance. Split each
//! edge once, including the shared diagonal. Every added vertex can
//! then return to a specific edge, even on a twisted, tapered panel.
use super::*;

// Stagger the three leaders. Each brings its own lateral sprays with
// it. All seven outer panels still have their central vertex here.
const RANGE: [f32; 3] = [14., 12.5, 11.];
pub(super) const REACH: f32 = RANGE[0];

pub(super) fn cost(distance: f32) -> usize {
    RANGE
        .into_iter()
        .zip([3, 2, 2])
        .filter(|&(range, _)| distance < range)
        .map(|(_, buds)| 12 + 4 * buds)
        .sum()
}

// The geometric normal of a new midpoint belongs to one or two
// faces. Near collapse it should instead interpolate the two old
// endpoint normals. Temporary, CPU-only data for the transition.
pub(in super::super) struct RibNormal {
    vertex: u32,
    edge: [u32; 2],
    detail: f32,
}

impl RibNormal {
    pub(in super::super) fn reconcile(&self, normals: &mut [Vec3]) {
        let read = |i: u32| normals[i as usize].normalize_or(Vec3::Y);
        let [a, b] = self.edge.map(read);
        normals[self.vertex as usize] = ((a + b) * 0.5).lerp(read(self.vertex), self.detail);
    }
}

struct Rib<'a> {
    mesh: &'a mut Batch,
    bank: &'a Bank<'a>,
    normals: &'a mut Vec<RibNormal>,
    detail: f32,
}

impl Rib<'_> {
    fn point(&self, i: u32) -> Vec3 {
        Vec3::from_array(self.mesh.positions[i as usize])
    }

    fn midpoint(&mut self, a: u32, b: u32, offset: Vec3) -> u32 {
        let id = self.mesh.positions.len() as u32;
        let [u, v] = [a, b].map(|i| Vec2::from_array(self.mesh.uv[i as usize]));
        let [l, r] = [a, b].map(|i| Vec4::from_array(self.mesh.colors[i as usize]));
        // The wind field uses squared mobility. Preserve the exact
        // packed stiffness where a bud joins a horizontal crease.
        let flex = if l.w == r.w {
            l.w
        } else {
            (0.5 * (l.w * l.w + r.w * r.w)).sqrt()
        };
        let coarse = (self.point(a) + self.point(b)) * 0.5;
        let pos = if offset == Vec3::ZERO {
            coarse
        } else {
            let margin = self.point(a).distance(self.point(b)) * 0.04;
            let tip = self.bank.clear(coarse + offset, Vec3::ZERO, margin);
            coarse.lerp(
                tip.with_y(tip.y.max(self.bank.root.y + margin)),
                self.detail,
            )
        };
        self.mesh
            .vertex(pos, ((l + r) * 0.5).with_w(flex).to_array(), (u + v) * 0.5);
        if self.detail < 1. {
            self.normals.push(RibNormal {
                vertex: id,
                edge: [a, b],
                detail: self.detail,
            });
        }
        id
    }

    // Each source corner retains 1/4 of its triangle's area as the
    // spine flattens. This preserves area-weighted normals along the
    // crease even when the lower and upper panels have unequal areas.
    fn split(&mut self, idx: usize, [a, b, c]: [u32; 3], [ab, bc, ca]: [u32; 3]) {
        let out = &mut self.mesh.idx;
        debug_assert_eq!(&out[idx..idx + 3], &[a, b, c]);
        out[idx..idx + 3].copy_from_slice(&[a, ab, ca]);
        out.extend([ab, b, bc, ca, bc, c, ab, bc, ca]);
    }

    fn leader(&mut self, first: u32, idx: usize, fern: bool) -> u32 {
        let [l, r, b, a, f, e] = [0, 1, 2, 3, 4, 5].map(|i| first + i);
        let [base, knee, tip] =
            [[l, r], [a, b], [e, f]].map(|[i, j]| self.midpoint(i, j, Vec3::ZERO));
        let axis = self.point(tip) - self.point(base);
        let span = self.point(b) - self.point(a);
        // The two quarter points follow a quadratic through the
        // anchored foot, shoulder and apex. Pinnae hang below the
        // ridge. The stiffer evergreen leaves carry less camber.
        let bend =
            ((self.point(knee) - self.point(base)) + (self.point(knee) - self.point(tip))) * 0.125;
        let wing = span.cross(axis).normalize_or_zero()
            * (span.length().min(axis.length()) * if fern { 0.108 } else { 0.064 });
        for (i, [p, q, s, t], lo, hi) in [
            (idx, [l, r, b, a], base, knee),
            (idx + 6, [a, b, f, e], knee, tip),
        ] {
            let right = self.midpoint(q, s, bend - wing);
            let left = self.midpoint(t, p, bend - wing);
            // A tapering panel's diagonal midpoint can be well off
            // its axis. Centre the rachis on the actual midline.
            let delta = ((self.point(lo) - self.point(p)) + (self.point(hi) - self.point(s))) * 0.5;
            let spine = self.midpoint(p, s, bend + delta);
            self.split(i, [p, q, s], [lo, right, spine]);
            self.split(i + 3, [p, s, t], [spine, hi, left]);
        }
        knee
    }

    fn lateral(&mut self, first: u32, idx: usize, joint: Option<u32>) {
        let centre = first + 4;
        let [a, b, c, d] = [0, 1, 2, 3].map(|i| self.point(first + i));
        let arch = self.point(centre) - ((a + b) + (c + d)) * 0.25;
        for j in 0..4 {
            let u = first + j;
            let v = first + (j + 1) % 4;
            let offset = if j % 2 == 1 { arch * 0.66 } else { Vec3::ZERO };
            let mid = self.midpoint(u, v, offset);
            if j == 0
                && let Some(socket) = joint
            {
                // Share position and motion exactly, but not UV,
                // colour or normal. Even a one-bin wind difference
                // otherwise opens a fine crack across the woody fork.
                let i = mid as usize;
                self.mesh.positions[i] = self.mesh.positions[socket as usize];
                self.mesh.colors[i][3] = self.mesh.colors[socket as usize][3];
            }
            let i = idx + 3 * j as usize;
            debug_assert_eq!(&self.mesh.idx[i..i + 3], &[u, v, centre]);
            self.mesh.idx[i + 1] = mid;
            self.mesh.idx.extend([mid, v, centre]);
        }
    }
}

pub(super) fn resolve(
    grove: &mut Grove,
    first: u32,
    idx: usize,
    distance: f32,
    fern: bool,
    bank: &Bank<'_>,
) {
    if distance >= RANGE[0] {
        return;
    }
    // Refine in place after all coarse shoots have been emitted.
    // Original vertices keep their order as detail recedes.
    for (i, range) in RANGE.into_iter().enumerate() {
        if distance >= range {
            break;
        }
        let mut rib = Rib {
            mesh: &mut grove.sprays,
            bank,
            normals: &mut grove.ribs,
            detail: smooth((range - distance) / 7.),
        };
        let knee = rib.leader(first + i as u32 * 6, idx + i * 12, fern);
        for k in (i..7).step_by(3) {
            rib.lateral(
                first + 18 + k as u32 * 5,
                idx + 36 + k * 12,
                (!fern).then_some(knee),
            );
        }
    }
}
