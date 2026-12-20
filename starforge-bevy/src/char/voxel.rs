//! Local voxel sculpting for articulated inhabitants. Stamp layers back to
//! front, then extract the visible surface once when the avatar is spawned.
use super::*;

const PITCH: f32 = 0.025;
#[derive(Default)]
pub(super) struct Vox {
    paint: Vec<Stamp>,
    colors: Vec<[f32; 4]>,
}

struct Stamp {
    lo: [i32; 3],
    hi: [i32; 3],
    ink: usize,
}

#[derive(Default, Clone, Copy, PartialEq)]
struct Tile {
    ink: usize,
    light: [u8; 4],
}

impl Vox {
    /// Bounds are inclusive at the lower end and exclusive at the upper end.
    pub(super) fn fill(&mut self, color: Color, lo: [i32; 3], hi: [i32; 3]) {
        let linear = color.to_linear().to_f32_array();
        let i = self
            .colors
            .iter()
            .position(|c| *c == linear)
            .unwrap_or_else(|| {
                self.colors.push(linear);
                self.colors.len() - 1
            });
        self.paint.push(Stamp { lo, hi, ink: i + 1 });
    }
    pub(super) fn dot(&mut self, color: Color, at: [i32; 3]) {
        self.fill(color, at, at.map(|v| v + 1));
    }
    pub(super) fn cut(&mut self, lo: [i32; 3], hi: [i32; 3]) {
        self.paint.push(Stamp { lo, hi, ink: 0 });
    }

    pub(super) fn finish(self, dst: &mut JointMesh) {
        if self.paint.is_empty() {
            return;
        }
        let mut min = [i32::MAX; 3];
        let mut max = [i32::MIN; 3];
        for s in &self.paint {
            for i in 0..3 {
                debug_assert!(
                    s.hi[i] > s.lo[i],
                    "empty voxel stamp {:?}..{:?}",
                    s.lo,
                    s.hi
                );
                min[i] = min[i].min(s.lo[i] - 1);
                max[i] = max[i].max(s.hi[i] + 1);
            }
        }
        // The one-cell border lets each exposed face sample its local
        // neighborhood, even on the top of a hat or the tip of a pick.
        let size: [usize; 3] = std::array::from_fn(|i| (max[i] - min[i]) as usize);
        let stride = [1, size[0], size[0] * size[1]];
        let mut cells = vec![0; size.iter().product()];
        for s in self.paint {
            for z in s.lo[2]..s.hi[2] {
                let plane = (z - min[2]) as usize * stride[2];
                for y in s.lo[1]..s.hi[1] {
                    let row = plane + (y - min[1]) as usize * stride[1];
                    let range = (s.lo[0] - min[0]) as usize..(s.hi[0] - min[0]) as usize;
                    cells[row + range.start..row + range.end].fill(s.ink);
                }
            }
        }
        for axis in 0..3 {
            let u = (axis + 1) % 3;
            let v = (axis + 2) % 3;
            let (width, height) = (size[u] - 2, size[v] - 2);
            let mut mask = vec![Tile::default(); width * height];
            for plane in 1..size[axis] - 1 {
                for forward in [false, true] {
                    let delta = if forward {
                        stride[axis] as isize
                    } else {
                        -(stride[axis] as isize)
                    };
                    for y in 0..height {
                        let row = plane * stride[axis] + (y + 1) * stride[v];
                        for x in 0..width {
                            let index = row + (x + 1) * stride[u];
                            let ink = cells[index];
                            if ink == 0 {
                                continue;
                            }
                            let outside = index.wrapping_add_signed(delta);
                            if cells[outside] != 0 {
                                continue;
                            }
                            let shade = corner_light(&cells, outside, stride[u], stride[v]);
                            mask[x + y * width] = Tile { ink, light: shade };
                        }
                    }
                    // Merge adjacent coplanar cells only when their corner
                    // gradients agree. Narrow shadows stay on the edges.
                    rectangles(&mut mask, width, |tile, x, y, w, h| {
                        let base = Vec3::from(min.map(|n| (n + 1) as f32));
                        let n = Vec3::AXES[axis];
                        let o = base
                            + n * (plane - 1 + usize::from(forward)) as f32
                            + Vec3::AXES[u] * x as f32
                            + Vec3::AXES[v] * y as f32;
                        let du = Vec3::AXES[u] * w as f32;
                        let dv = Vec3::AXES[v] * h as f32;
                        let corners = [o, o + du, o + du + dv, o + dv];
                        let base_color = self.colors[tile.ink - 1];
                        let normal = if forward { n } else { -n };
                        let start = dst.positions.len() as u32;
                        for i in if forward { [0, 1, 2, 3] } else { [0, 3, 2, 1] } {
                            let light = tile.light[i] as f32 / 255.;
                            let [r, g, b, a] = base_color;
                            dst.positions.push((corners[i] * PITCH).to_array());
                            dst.normals.push(normal.to_array());
                            dst.colours.push([r * light, g * light, b * light, a]);
                        }
                        let l = tile.light.map(u16::from);
                        let order = if l[0] + l[2] > l[1] + l[3] {
                            [0, 1, 3, 1, 2, 3]
                        } else {
                            [0, 1, 2, 0, 2, 3]
                        };
                        dst.indices.extend(order.map(|i| start + i));
                    });
                }
            }
        }
    }
}

fn corner_light(cells: &[usize], at: usize, u: usize, v: usize) -> [u8; 4] {
    let occupied = |d| cells[at.wrapping_add(d)] != 0;
    let nu = u.wrapping_neg();
    let nv = v.wrapping_neg();
    [(nu, nv), (u, nv), (u, v), (nu, v)].map(|(a, b)| {
        let side = usize::from(occupied(a)) + usize::from(occupied(b));
        let shade = if side == 2 {
            3
        } else {
            side + usize::from(occupied(a.wrapping_add(b)))
        };
        [255, 225, 193, 161][shade]
    })
}

fn rectangles(
    mask: &mut [Tile],
    width: usize,
    mut emit: impl FnMut(Tile, usize, usize, usize, usize),
) {
    for i in 0..mask.len() {
        let tile = mask[i];
        if tile.ink == 0 {
            continue;
        }
        let [a, b, c, d] = tile.light;
        let mut w = 1;
        if a == b && c == d {
            while i % width + w < width && mask[i + w] == tile {
                w += 1
            }
        }
        let mut h = 1;
        if a == d && b == c {
            while i + h * width + w <= mask.len()
                && mask[i + h * width..i + h * width + w]
                    .iter()
                    .all(|p| *p == tile)
            {
                h += 1
            }
        }
        emit(tile, i % width, i / width, w, h);
        for k in 0..h {
            mask[i + k * width..i + k * width + w].fill(Tile::default());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn solid_cuboid_has_six_outward_quads_even_after_repainting() {
        let mut v = Vox::default();
        v.fill(Color::WHITE, [-6, -2, -5], [6, 2, 5]);
        v.dot(Color::WHITE, [0, 1, 0]);
        let mut mesh = JointMesh::default();
        v.finish(&mut mesh);
        assert_eq!(mesh.indices.len(), 36);
        for t in mesh.indices.as_chunks::<3>().0 {
            let [a, b, c] = t.map(|i| Vec3::from(mesh.positions[i as usize]));
            let n = (b - a).cross(c - a).normalize();
            assert!(n.dot(a) > 0.);
            assert_eq!(n, Vec3::from(mesh.normals[t[0] as usize]));
        }
    }
    #[test]
    fn a_recess_shades_its_edges_and_does_not_leave_hidden_faces() {
        let mut v = Vox::default();
        v.fill(Color::WHITE, [-2, -2, -2], [2, 2, 2]);
        v.cut([0, 0, 1], [1, 1, 2]);
        let mut m = JointMesh::default();
        v.finish(&mut m);
        assert!(m.colours.iter().any(|c| c[0] < 0.9));
        let area: f32 = m
            .indices
            .as_chunks::<3>()
            .0
            .iter()
            .map(|t| {
                let [a, b, c] = t.map(|i| Vec3::from(m.positions[i as usize]));
                (b - a).cross(c - a).length() * 0.5
            })
            .sum();
        assert!((area / PITCH.powi(2) - 100.).abs() < 0.001);
    }
}
