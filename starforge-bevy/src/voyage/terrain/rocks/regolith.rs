//! One deterministic shell of fracture debris per size class. All scatter
//! lands on the actual rendered triangles, including on graded landing pads.
use super::*;

#[derive(Clone, Copy)]
struct Layer {
    pitch: f64,
    reach: f64,
    density: f32,
}

const LAYERS: [Layer; 4] = [
    Layer {
        pitch: 1.02,
        reach: 46.,
        density: 0.32,
    },
    Layer {
        pitch: 2.6,
        reach: 76.,
        density: 0.32,
    },
    Layer {
        pitch: 10.,
        reach: 245.,
        density: 0.32,
    },
    Layer {
        pitch: 46.,
        reach: 1050.,
        density: 0.24,
    },
];

// Slice a jittered cubic lattice on the dominant axis. There are no
// duplicated rows at the poles. In this small window, a half-cell offset
// on both transverse axes moves the intersection by at most 1.01 cells.
// Shell thickness plus jitter add another 1.25, so five candidates cover
// the whole slice. Only the integer cell determines seed and position.
fn scatter(p: Position, layer: Layer, mut emit: impl FnMut(DVec3, Seed) -> bool) {
    let radius = p.radius() / layer.pitch;
    let a = p.up.abs().max_position();
    let b = (a + 1) % 3;
    let c = (b + 1) % 3;
    let base = (p.up * radius).floor().as_ivec3();
    let reach = layer.reach / layer.pitch;
    let extent = reach.ceil() as i32 + 1;
    let salt = scramble((layer.pitch * 100.) as u32);
    let radius2 = radius * radius;
    let side = p.up[a].signum();
    let threshold = (layer.density * 256.) as u32;
    for y in -extent..=extent {
        let mut cell = base;
        cell[b] += y;
        let u = f64::from(cell[b]) + 0.5;
        for x in -extent..=extent {
            cell[c] = base[c] + x;
            let v = f64::from(cell[c]) + 0.5;
            let slice = ((radius2 - u * u - v * v).sqrt() * side).floor() as i32;
            for z in (slice - 2)..=(slice + 2) {
                cell[a] = z;
                // One byte for admission and three stratified offsets. A
                // separate stream controls fracture, tint and neighbouring chips.
                let key = hash(cell) ^ salt;
                if key >> 24 >= threshold {
                    continue;
                }
                let unit = |shift: u32| (f64::from((key >> shift) & 255) + 0.5) / 256.;
                let q = cell.as_dvec3() + DVec3::new(unit(0), unit(8), unit(16));
                if (q.length_squared() - radius2).abs() > 0.85 * radius {
                    continue;
                }
                let n = q.normalize();
                if n.distance_squared(p.up) * radius2 < reach * reach && !emit(n, Seed(key)) {
                    return;
                }
            }
        }
    }
}

struct Clast {
    foot: Vec3,
    size: f32,
    colour: Vec3,
    body: usize,
    east: Vec2,
}

impl Clast {
    fn emit(self, out: &mut Batch, rng: &mut Seed) {
        let r = self.size;
        let (width, thickness, bevel) = match self.body {
            0 => (0.66, 0.61, 0.56), // compact weathered breccia
            1 => (0.77, 0.32, 0.79), // platy basalt
            3 => (0.80, 0.76, 0.47), // freshly broken ejecta
            4 => (0.48, 0.46, 0.71), // narrow, wind-cut cap rock
            _ => (0.71, 0.59, 0.64),
        };
        let span = r * width * rng.range(0.65, 1.32);
        let height = r * thickness * rng.range(0.53, 1.28);
        let (s, c) = rng
            .range(-std::f32::consts::PI, std::f32::consts::PI)
            .sin_cos();
        let along = self.east * c + self.east.perp() * s;
        let across = along.perp();
        let shear = Vec2::new(rng.range(-0.17, 0.17), rng.range(-0.17, 0.17));
        let dip = Vec2::new(rng.range(-0.37, 0.37), rng.range(-0.35, 0.35));
        let small = r < 0.38;
        let mut ring = [[Vec3::ZERO; 3]; 6];
        for (i, edge) in ring.iter_mut().enumerate() {
            let theta = i as f32 * std::f32::consts::TAU / 6. + rng.range(-0.24, 0.24);
            let (s, c) = theta.sin_cos();
            let v = Vec2::new(c, s) * rng.range(0.73, 1.21);
            let local = |q: Vec2, y: f32| {
                let d = along * (r * q.x) - across * (span * q.y);
                Vec3::new(d.x, y, d.y)
            };
            let top = v * bevel * rng.range(0.84, 1.13) + shear;
            edge[0] = local(v * 0.87, -1.18 * r);
            edge[1] = local(v, height * rng.range(0.08, 0.35));
            edge[2] = local(
                top,
                height * (1. + dip.dot(top) + rng.range(-0.08, 0.08)).max(0.46),
            );
        }
        // Split the cap from the walls. Larger pieces have separately lit
        // fracture faces and occluded seams at the shoulder. Both UV charts
        // use the clast's axes, so the pattern survives a patch rebase.
        let offset = Vec2::new(rng.unit(), rng.unit());
        let inv = 1. / (1.4 + 1.23 * r);
        let vertex = |out: &mut Batch, d: Vec3, shade: f32| {
            let plane = Vec2::new(along.dot(d.xz()), across.dot(d.xz()));
            let uv = offset + (plane + Vec2::new(-0.35, 0.82) * d.y) * inv;
            out.vertex(
                self.foot + d,
                (self.colour * shade).extend(1.).to_array(),
                uv,
            );
        };
        let start = out.positions.len() as u32;
        for (i, edge) in ring.iter().enumerate() {
            let next = (i + 1) % 6;
            let value = rng.range(0.74, 1.12);
            if small {
                vertex(out, edge[0], 0.35);
                vertex(out, edge[2], value);
                let a = start + 2 * i as u32;
                let b = start + 2 * next as u32;
                out.idx.extend([a, b, a + 1, a + 1, b, b + 1]);
            } else {
                let base = out.positions.len() as u32;
                for (row, stain) in [0.36, 0.75, 1.03].into_iter().enumerate() {
                    vertex(out, edge[row], value * stain);
                    vertex(out, ring[next][row], value * stain);
                    if row > 0 {
                        let j = base + 2 * row as u32;
                        out.idx.extend([j - 2, j - 1, j, j, j - 1, j + 1]);
                    }
                }
            }
        }
        let peak = out.positions.len() as u32;
        let cap = ring.iter().map(|e| e[2]).sum::<Vec3>() / 6.;
        vertex(out, cap + Vec3::Y * height * rng.range(0.03, 0.23), 1.08);
        for (i, edge) in ring.iter().enumerate() {
            vertex(out, edge[2], rng.range(0.92, 1.08));
            out.idx
                .extend([peak, peak + 1 + i as u32, peak + 1 + (i as u32 + 1) % 6]);
        }
    }
}

// The crest is a broken edge rather than a single conical peak. Keep
// the base buried and both ends below the 7.4 cm apron clearance.
pub(super) fn flake(out: &mut Batch, at: Vec3, east: Vec2, r: f32, colour: Vec3, rng: &mut Seed) {
    let a = out.positions.len() as u32;
    let uv = Vec2::new(rng.unit(), rng.unit());
    let (s, c) = rng.range(0., std::f32::consts::TAU).sin_cos();
    let along = (east * c - east.perp() * s) * r;
    let across = -along.perp() * rng.range(0.49, 0.98);
    let mut vertex = |d: Vec2, height: f32, shade: f32| {
        let offset = Vec3::new(d.x, height, d.y);
        out.vertex(
            at + offset,
            (colour * shade).extend(1.).to_array(),
            uv + d * 0.51,
        );
    };
    let h = (r * rng.range(0.21, 0.67)).min(0.074);
    vertex(along * rng.range(0.11, 0.40), h, 1.04);
    vertex(
        -along * rng.range(0.08, 0.34),
        h * rng.range(0.45, 1.),
        0.85,
    );
    for i in 0..5 {
        let theta = i as f32 * std::f32::consts::TAU / 5.;
        let (s, c) = theta.sin_cos();
        let d = (along * c + across * s) * rng.range(0.67, 1.22);
        vertex(d, -0.15 * r, rng.range(0.35, 0.75));
    }
    let [b, c, d, e, f, g] = [1, 2, 3, 4, 5, 6].map(|i| a + i);
    out.idx.extend([
        a, c, d, a, d, e, a, e, b, b, e, f, b, f, g, b, g, a, a, g, c,
    ]);
}

pub(in crate::voyage::terrain) fn populate(
    p: Position,
    site: &Pads,
    ground: &Batch,
    out: &mut Batch,
    band: u8,
) {
    let radius = p.radius();
    // The inland pass owns all non-polar Earth debris, including alpine
    // moraine. Avoid enumerating four redundant lattices outside the overlap.
    if p.body == 2 && p.up.y.abs() + 1100. / radius < 0.905 {
        return;
    }
    let frame = p.frame().transpose();
    let origin = height(p.body, p.up);
    for (layer, settings) in LAYERS.into_iter().enumerate() {
        if band == 1 && layer < 2 {
            continue;
        }
        scatter(p, settings, |n, mut rng| {
            if out.idx.len() / 3 + 30 > MAX_TRIANGLES {
                return false;
            }
            if p.body == 2 && rng.unit() < shelf(n.y) {
                return true;
            }
            let fade = if p.body == 2 {
                fringe((p.up.distance(n) * radius) as f32, settings.reach as f32)
            } else {
                1.
            };
            if fade < 0.04 {
                return true;
            }
            let r = settings.pitch as f32 * (0.027 + 0.102 * rng.unit().powi(3));
            let clearance = if layer == 0 { 10. } else { 48. + 2. * r };
            if site.distance(n) < f64::from(clearance) {
                return true;
            }
            let r = r * fade;
            let chip_size = 0.067 * fade + 1.53 * r;
            // Colour and density vary together along striations in the
            // local rock. Keep eligibility independent of the mesh gradient.
            let rock = geology::outcrop(p.body, n * radius);
            let ticket = rng.unit();
            if p.body == 2 {
                // Polar erratics follow broken moraine bands. Leave the
                // clean glacier tongue clear, even on the Greenland sheet.
                let rubble = 0.30 + 0.91 * rock + 0.49 * noise(n * (radius / 19.)) as f32;
                if ticket >= rubble || ticket >= rubble - 1.35 * geology::sample(2, n).ice {
                    return true;
                }
            } else if ticket > (0.76 + 0.52 * rock).clamp(0.18, 1.) {
                return true;
            }
            let q = (frame * ((n - p.up) * (radius + origin))).as_vec3();
            let Some(y) = contact(ground, q.xz()) else {
                return true;
            };
            // Project the radial ray onto the actual patch. On the highest
            // volcanoes forgetting elevation can move a boulder several metres.
            // No second traversal if the estimated foot is within 2 mm.
            let correction = q.xz() * ((y - origin as f32 - q.y) / (radius as f32 + q.y));
            let (at, y) = if correction.length_squared() > 4e-6 {
                let at = q.xz() + correction;
                let Some(y) = contact(ground, at) else {
                    return true;
                };
                (at, y)
            } else {
                (q.xz(), y)
            };
            if p.body == 2 && y + at.length_squared() / (2. * radius as f32) <= 0. {
                return true;
            }
            let colour = match p.body {
                0 => Vec3::new(0.69, 0.60, 0.57),
                1 => Vec3::new(0.86, 0.57, 0.36),
                2 => Vec3::new(0.44, 0.53, 0.65),
                3 => Vec3::new(0.84, 0.85, 0.93),
                4 => Vec3::new(1.12, 0.55, 0.32)
                    .lerp(Vec3::new(0.29, 0.23, 0.23), rng.unit().powi(2)),
                _ => Vec3::new(0.70, 0.65, 0.61),
            } * (0.63 + 0.24 * rock)
                * rng.range(0.59, 1.28);
            let foot = Vec3::new(at.x, y, at.y);
            let east = (frame * nav::east(n)).as_vec3().xz();
            if layer == 0 {
                flake(out, foot, east, chip_size, colour, &mut rng);
                // Smaller clasts remain beside their parent. The apron is
                // still clear for the hull and airlock, and all boot and
                // gear heights continue to use the unchanged support plane.
                if site.distance(n) < 43. {
                    for _ in 0..rng.0 % 3 {
                        let d =
                            east * rng.range(-0.63, 0.63) + east.perp() * rng.range(-0.29, 0.29);
                        let size = chip_size * rng.range(0.29, 0.91);
                        let satellite = foot + Vec3::new(d.x, 0., d.y);
                        flake(out, satellite, east, size, colour * 0.85, &mut rng);
                    }
                }
            } else {
                Clast {
                    foot,
                    size: r,
                    colour,
                    body: p.body,
                    east,
                }
                .emit(out, &mut rng);
            }
            true
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn candidate_cells_are_unique_and_survive_axis_changes_and_poles() {
        let points = |up: DVec3| {
            let p = Position {
                up,
                east: nav::east(up),
                ..Position::anchor(3)
            };
            let mut cells = Vec::new();
            scatter(p, LAYERS[2], |n, seed| {
                cells.push((seed.0, n.to_array().map(f64::to_bits)));
                true
            });
            cells.sort_unstable();
            assert!(cells.len() > 240);
            assert!(cells.windows(2).all(|pair| pair[0] != pair[1]));
            cells
        };
        let either = |d| DVec3::new(1., 1. + d, 0.17).normalize();
        assert_eq!(points(either(-1e-13)), points(either(1e-13)));
        for lat in [-90., 0., 90.] {
            assert_eq!(
                points(nav::normal(lat, -180.)),
                points(nav::normal(lat, 180.))
            );
        }
    }

    #[test]
    fn apron_flakes_sit_below_the_boot_and_face_outward() {
        let mut rng = Seed(972);
        let mut out = Batch::default();
        let foot = Vec3::new(21., 21124., -12.);
        for _ in 0..100 {
            let radius = rng.range(0.03, 0.27);
            flake(&mut out, foot, Vec2::Y, radius, Vec3::ONE, &mut rng);
        }
        assert_eq!(out.positions.len(), 700);
        for group in out.positions.as_chunks::<7>().0 {
            // Allow half a step of the f32 altitude at Olympus Mons.
            assert!(
                group[..2]
                    .iter()
                    .all(|v| v[1] > foot.y && v[1] <= foot.y + 0.075)
            );
            assert!(group[2..].iter().all(|v| v[1] < foot.y));
        }
        for tri in out.idx.as_chunks::<3>().0 {
            let [a, b, c] = tri.map(|id| Vec3::from_array(out.positions[id as usize]));
            assert!((b - a).cross(c - a).y > 0.);
        }
    }

    #[test]
    fn clasts_remain_non_degenerate_at_high_volcanic_elevations() {
        for body in 0..5 {
            let mut rng = Seed(41);
            let mut out = Batch::default();
            let foot = Vec3::new(-481., 21124., 242.);
            for r in [0.072, 0.32, 0.71, 2.8, 5.82] {
                for _ in 0..25 {
                    Clast {
                        foot,
                        size: r,
                        colour: Vec3::ONE,
                        body,
                        east: Vec2::X,
                    }
                    .emit(&mut out, &mut rng);
                }
            }
            assert_eq!(out.uv.len(), out.positions.len());
            assert!(out.uv.iter().flatten().all(|x| x.is_finite()));
            for tri in out.idx.as_chunks::<3>().0 {
                let [a, b, c] = tri.map(|id| Vec3::from_array(out.positions[id as usize]));
                assert!((b - a).cross(c - a).length_squared() > 1e-12);
            }
        }
    }
}
