//! Inland joint sets. Large exposures are anchored to the planet, with
//! progressively smaller detached blocks and fragments on the same seams.
use super::*;

fn ramp(v: f32) -> f32 {
    let t = v.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

const CAP: [[usize; 3]; 4] = [[0, 1, 5], [1, 2, 5], [2, 4, 5], [2, 3, 4]];

fn crown_uv(p: [Vec3; 6]) -> [Vec2; 6] {
    let mut uv = [Vec2::ZERO; 6];
    uv[1] = Vec2::X * p[1].distance(p[0]);
    for [a, b, c] in [[0, 1, 5], [5, 1, 2], [5, 2, 4], [4, 2, 3]] {
        uv[c] = unfold(p[a], p[b], p[c], uv[a], uv[b]);
    }
    uv
}

fn strip(out: &mut Batch, [a, b]: [u32; 2], [c, d]: [u32; 2]) {
    out.idx.extend([a, b, c, c, b, d]);
}

struct Slab {
    foot: Vec3,
    axis: Vec2,
    slope: Vec2,
    length: f32,
    width: f32,
    rise: f32,
    dip: f32,
    stone: Vec3,
    snow: f32,
    damp: f32,
    jointed: bool,
}

// Keep the six contours coincident across UV charts. A scan only needs
// their positions. The paint pass also uses the true height over the local
// ground and the same erosion field that opened the fracture.
#[derive(Default, Clone, Copy)]
struct Edge {
    p: [Vec3; 6],
    relief: [f32; 6],
    wash: f32,
    frost: f32,
    runoff: f32,
    wear: f32,
}

impl Slab {
    fn rows(&self) -> &'static [usize] {
        if self.jointed {
            &[0, 1, 2, 3, 4, 5]
        } else {
            &[0, 4, 5]
        }
    }

    // A clipped parallelogram, sheared with the local bedding. Keeping the
    // same corners through the broken lip gives long planar fracture faces.
    fn cut(&self, ground: Bed, rng: &mut Seed) -> [Edge; 6] {
        let span = self.axis * self.length;
        let cross = -self.axis.perp() * self.width;
        let corners = [
            (1., rng.range(-0.86, -0.12)),
            (rng.range(0.40, 0.94), 1.),
            (rng.range(-0.87, -0.23), rng.range(0.76, 1.)),
            (-1., rng.range(0.02, 0.58)),
            (rng.range(-0.94, -0.33), -1.),
            (rng.range(0.16, 0.79), rng.range(-1., -0.82)),
        ];
        let lip = rng.range(0.27, 0.58);
        let shear = cross * rng.range(-0.27, 0.27) + span * rng.range(-0.18, 0.18);
        let seam = rng.range(0.38, 0.60);
        let pitch = rng.range(-0.32, 0.32);
        // Broad shelves are half buried. Keep a sharper shoulder on
        // detached fragments to catch side light at walking height.
        let embedded = 0.49 + 0.20 * ramp((self.length - 1.5) / 3.0);
        corners.map(|(x, z)| {
            // Detached stones lose their corners first. Project onto an
            // ellipse for loose blocks and a squarer superellipse for
            // bedrock. Both remain convex under bedding shear.
            let radius = if self.jointed {
                (x.powi(4) + z.powi(4)).sqrt().sqrt()
            } else {
                (x * x + z * z).sqrt()
            };
            let (x, z) = (x / radius, z / radius);
            let d = span * x + cross * z;
            let crest = (1. + pitch * z + self.dip * x + rng.range(-0.09, 0.09)) * self.rise;
            let chip = rng.unit();
            let frost = self.snow * (0.13 + chip * 0.48);
            let wash = rng.range(0.78, 1.07);
            let runoff = ramp(0.43 - self.slope.dot(d) / self.length);
            let wear = ramp((1.09 - wash) * 3.5) * (0.54 + 0.46 * runoff);
            let mut edge = Edge {
                wash,
                frost,
                runoff,
                wear,
                ..Edge::default()
            };

            // The friable bed dips across the outcrop and weathers deeper
            // down runoff channels. Its upper and lower lips stay strictly
            // between the toe and shoulder, even at maximum wear and dip.
            let bed = seam + 0.07 * (pitch * z - self.dip * x);
            let roof = bed + 0.05 + wear * 0.04;
            let shoulder = (0.60 + chip * 0.31).max(roof + 0.04);
            let layers = [
                (0., 1.),
                (bed - 0.04 - wear * 0.03, 0.96 - 0.08 * chip),
                (bed, 0.89 - 0.08 * chip - wear * 0.15),
                (roof, 0.98 - 0.08 * chip),
                (shoulder, 0.92 - 0.21 * chip),
                (1., lip),
            ];
            for &k in self.rows() {
                let (h, scale) = layers[k];
                // A chipped corner makes a steeper break below the cap.
                // Keep the cap itself affine so its four triangles retain
                // their winding even on the narrowest exposed ridges.
                let section = if k == 5 {
                    span * (x * (lip + pitch * 0.36) - z * self.dip * 0.31)
                        + cross * (z * (lip - pitch * 0.36) + x * self.dip * 0.31)
                } else {
                    d * scale
                };
                let p = section + shear * h;
                let floor = ground
                    .level(self.foot.xz() + p)
                    .unwrap_or(self.foot.y + self.slope.dot(p));
                let relief = crest * h - self.rise * (embedded - h * 0.33);
                edge.p[k] = Vec3::new(self.foot.x + p.x, floor + relief, self.foot.z + p.y);
                edge.relief[k] = relief;
            }
            edge
        })
    }

    fn paint(&self, edges: &[Edge; 6]) -> [[Vec3; 6]; 6] {
        let mut paint = [[Vec3::ZERO; 6]; 6];
        let patina = Vec3::new(1.29, 0.82, 0.63).lerp(Vec3::new(0.43, 0.61, 0.50), self.damp);
        for (i, edge) in edges.iter().enumerate() {
            let stain = edge.wear * (1. - self.snow);
            let wick = 0.12 + 0.27 * edge.runoff + 0.18 * stain;
            for &k in self.rows() {
                let exposure = [0.87, 0.68, 1., 0.15, 0.56, 0.07][k];
                let stone = self.stone * Vec3::ONE.lerp(patina, exposure * stain);
                // Moist ground darkens the foot independently of bedding
                // height. Oxide and moss persist in the sheltered notch
                // while a fresh, lighter mineral band runs along its roof.
                let damp = self.damp * (1. - self.snow) * (1. - ramp(edge.relief[k] / wick));
                let mut stone = stone * Vec3::ONE.lerp(Vec3::new(0.56, 0.72, 0.63), damp);
                let shade = [0.33, 0.92, 0.56 - 0.30 * edge.wear, 1.15, 0.87, 1.09][k];
                if k == 3 {
                    stone = stone.lerp(Vec3::new(0.74, 0.70, 0.59), 0.04 + 0.15 * edge.wear);
                }
                paint[i][k] = stone * (shade * edge.wash);
            }
        }
        if self.snow > 0. {
            // Snow collects on actual upward-facing facets, not on the
            // underside of a projecting lip. Average at chart boundaries
            // so a vertical UV seam never turns into a snow stripe.
            let mut normals = [Vec3::ZERO; 6];
            for tri in CAP {
                let [a, b, c] = tri.map(|i| edges[i].p[5]);
                let area = (b - a).cross(c - a);
                for i in tri {
                    normals[i] += area;
                }
            }
            for i in 0..6 {
                let edge = edges[i];
                let mut settle = |k: usize, normal: Vec3, amount: f32| {
                    let up = normal.normalize_or_zero().y;
                    let snow = amount * edge.frost * ramp((up - 0.48) * 2.6);
                    paint[i][k] = paint[i][k].lerp(Vec3::new(1.42, 1.80, 2.24), snow);
                };
                settle(5, normals[i], 1.);
                let apron = |k: usize| {
                    let across = edges[(i + 1) % 6].p[k] - edges[(i + 5) % 6].p[k];
                    across.cross(edge.p[k + 1] - edge.p[k])
                };
                settle(4, apron(4), 0.30);
                if self.jointed {
                    settle(1, apron(1), 0.19);
                }
            }
        }
        paint
    }

    fn emit(&self, ground: Bed, out: &mut Batch, rng: &mut Seed) {
        let order = self.rows();
        let edges = self.cut(ground, rng);
        let face = edges.map(|edge| edge.p);
        let offset = Vec2::new(rng.unit(), rng.unit());
        let period = (1.7 + self.length * 0.34).min(6.);
        // Surveys share the exact draw triangulation, without duplicating
        // every fracture edge for shading or computing any texture charts.
        if ground.scan.is_some() {
            let mut index = [[0; 6]; 6];
            for i in 0..6 {
                for &k in order {
                    index[i][k] = out.positions.len() as u32;
                    out.vertex(face[i][k], [1.; 4], Vec2::ZERO);
                }
            }
            for i in 0..6 {
                rng.unit(); // Keep later seeds in lockstep with the draw pass.
                let j = (i + 1) % 6;
                let pair = |k: usize| [index[i][k], index[j][k]];
                for &[lo, hi] in order.array_windows() {
                    strip(out, pair(lo), pair(hi));
                }
            }
            for tri in CAP {
                out.idx.extend(tri.map(|i| index[i][5]));
            }
            return;
        }
        let paint = self.paint(&edges);
        for i in 0..6 {
            let j = (i + 1) % 6;
            let shade = rng.range(0.78, 1.11);
            let origin = offset + Vec2::new(i as f32 * 0.382, 0.);
            let point = |k: usize| [face[i][k], face[j][k]];
            let row = |out: &mut Batch, k: usize, uv: [Vec2; 2]| {
                let base = out.positions.len() as u32;
                for (edge, tex) in [(i, uv[0]), (j, uv[1])] {
                    out.vertex(
                        face[edge][k],
                        (paint[edge][k] * shade).extend(1.).to_array(),
                        origin + tex / period,
                    );
                }
                [base, base + 1]
            };
            let mut uv = [Vec2::ZERO, Vec2::X * face[i][0].distance(face[j][0])];
            let mut prev = row(out, 0, uv);
            for &[lo, hi] in order.array_windows() {
                // Hard fracture lines catch side light. Keep the same
                // texture coordinates across the split, including the lip.
                if self.jointed && matches!(lo, 1 | 3) {
                    prev = row(out, lo, uv);
                }
                let [a, b] = point(lo);
                let [c, d] = point(hi);
                let u = unfold(a, b, c, uv[0], uv[1]);
                let v = unfold(c, b, d, u, uv[1]);
                uv = [u, v];
                let next = row(out, hi, uv);
                strip(out, prev, next);
                prev = next;
            }
        }
        let base = out.positions.len() as u32;
        let cap = face.map(|corner| corner[5]);
        let uv = crown_uv(cap);
        for i in 0..6 {
            out.vertex(
                cap[i],
                paint[i][5].extend(1.).to_array(),
                offset + uv[i] / period,
            );
        }
        for tri in CAP {
            out.idx.extend(tri.map(|i| base + i as u32));
        }
    }
}

// The route survey reaches 53 m to either side. A detached block can
// extend another 6 m from its plot centre. Keep the whole family at full
// size over that corridor, then stagger the fade over at least 10 m.
fn block_fade(distance: f32, reach: f32, rank: f32) -> f32 {
    let end = reach * (1. - 0.24 * rank);
    let start = (0.75 * end).max(59.);
    ramp((end - distance) / (end - start))
}

// Survey the largest escarpments independently of the current grid level.
// Changing the screen resolution must not move a whole row of buttresses.
fn gradient(world: DVec3, east: DVec3, frame: DMat3, probe: f64) -> Vec2 {
    let rise = |axis: DVec3| {
        let h = |off: f64| height(2, (world + axis * off).normalize());
        (h(probe) - h(-probe)) / (2. * probe)
    };
    let south = east.cross(world.normalize());
    (frame * (east * rise(east) + south * rise(south)))
        .as_vec3()
        .xz()
}

pub(super) fn outcrops(p: Position, ground: Bed, out: &mut Batch) {
    let radius = p.radius();
    let frame = p.frame().transpose();
    let limit = (out.idx.len() / 3 + 46_000).min(MAX_TRIANGLES);
    let agl = p.altitude - height(2, p.up);
    // Longest-lived silhouettes first. A random reach per family staggers
    // the fade, without re-rolling its fracture pattern as the camera moves.
    for (layer, pitch, reach, rate) in [
        (14, 72., 1260., 0.135),
        (13, 21., 425., 0.18),
        (12, 4.1, 91., 0.206),
        (11, 0.72, 31., 0.156),
    ] {
        let micro = layer == 11;
        let large = layer == 14;
        if (micro && agl >= 200.) || (layer == 12 && agl > 2000.) {
            continue;
        }
        if micro && ground.scan.is_some() {
            continue;
        }
        let ground = if micro {
            Bed::draw(ground.mesh)
        } else {
            ground
        };
        let range = ground.scan.map_or(reach, |(_, distance)| {
            distance
                + match layer {
                    14 => 40.,
                    13 => 20.,
                    _ => 7.,
                }
        });
        vegetation::plots(p, pitch, range, layer, |n, q, d, seed| {
            if ground.scan.is_none() && out.idx.len() / 3 + 64 > limit {
                return false;
            }
            let mut rng = Seed(seed);
            let rank = rng.unit() / rate;
            if rank >= 1. {
                return true;
            }
            let fade = if ground.scan.is_some() {
                shelf(n.y)
            } else if layer == 12 {
                block_fade(d, reach, rank) * shelf(n.y)
            } else {
                fringe(d, reach * (1. - 0.34 * rank)) * shelf(n.y)
            };
            if fade < 0.035 {
                return true;
            }
            // Bedding is visible as shallow ribs. Individual blocks
            // remain much smaller than the ridge-scale terrain relief.
            let spread = rng.unit().powi(2);
            let r = match layer {
                14 => 3.4 + 5.8 * spread,
                13 => 1.3 + 3.1 * spread,
                12 => 0.28 + 1.08 * spread,
                _ => 0.075 + 0.18 * spread,
            };
            if ground.outside(q, 4.3 * r + 1.) {
                return true;
            }
            let Some(y) = ground.level(q) else {
                return true;
            };
            let h = y + q.length_squared() / (2. * radius as f32);
            if h < 0.3 || (!micro && h < 34.) {
                return true;
            }
            // Project to the elevated surface to keep a boulder stationary
            // across high-altitude patch rebases.
            let (h, mantle) = if micro {
                (h, 0.)
            } else {
                let sample = geology::sample(2, n);
                let mantle = ramp(sample.ice.max(sample.sand) * 1.4 + sample.alluvium().x);
                (sample.land as f32, mantle)
            };
            let q = q * (1. + h / radius as f32);
            let world = n * radius;
            let east = nav::east(n);
            let axis = (frame * east).as_vec3().xz().normalize_or_zero();
            let vein = geology::outcrop(2, world);
            let fault = noise(world / 327.) as f32;
            let chips = noise(world / (pitch * 2.7)) as f32;
            let (lat, lon) = lat_lon(n);
            let dry = vegetation::Climate::at(lat, lon).aridity(world, h);
            let desert = ramp((dry - 0.60) * 3.2);
            let snow = geology::snow_cover(f64::from(h), geology::snowline(n.y.abs(), lat, lon));
            let tone = ramp(0.4 + 0.57 * vein + 0.47 * fault);
            let stone = Vec3::new(0.21, 0.25, 0.32)
                .lerp(Vec3::new(0.59, 0.60, 0.57), tone)
                .lerp(
                    Vec3::new(0.73, 0.37, 0.17) * (0.65 + tone * 0.62),
                    desert * (1. - snow),
                );
            let seam = 0.57 * vein + 0.36 * fault + 0.48 * chips;
            if micro {
                // Leave soft snowfields and grasses mostly clean. Scatter
                // little splinters in pockets, including in the dry washes.
                let density = ramp(0.39 + seam * 1.5 + desert * 0.24 - snow * 0.36);
                if rng.unit() >= density {
                    return true;
                }
                // Probe the rendered cover as well as the altitude: a
                // flooded channel can lie many metres above sea level.
                for i in 0..=rng.0 % 4 {
                    let mut cut = Seed(scramble(seed ^ i.wrapping_mul(0x4249_b841)));
                    let at = if i == 0 {
                        q
                    } else {
                        q + axis * cut.range(-0.54, 0.54) + axis.perp() * cut.range(-0.18, 0.18)
                    };
                    if let Some((y, soil)) = grid::loose_contact(ground.mesh, at)
                        && y > 0.15
                    {
                        // Fine shingle grades into submerged silt. The
                        // last chips taper away before reflective water.
                        let bank = ramp((-soil - 0.57) / 0.61);
                        let wet = bank.max(1. - ramp((y + 0.09) / 1.56));
                        let scale = 1. - ramp((-soil - 0.77) / 0.33);
                        if scale < 0.02 {
                            continue;
                        }
                        let stone = stone * Vec3::ONE.lerp(Vec3::new(0.42, 0.49, 0.56), wet);
                        let size = r * fade * scale * cut.range(0.21, 0.83);
                        regolith::flake(
                            ground.mesh,
                            out,
                            Vec3::new(at.x, y, at.y),
                            axis,
                            size,
                            stone * cut.range(0.63, 1.27),
                            &mut cut,
                        );
                    }
                }
                return true;
            }
            // Avoid emerging from shifting sand, the main ice stream or a
            // silt-filled reach. Fixed samples survive terrain simplification.
            let ticket = rng.unit();
            let base = 0.022 + 0.13 * desert + 0.50 * seam - 0.74 * mantle;
            if ticket >= base + 0.75 {
                return true;
            }
            let slope = gradient(world, east, frame, pitch * 0.31);
            let grade = slope.length();
            let bare = ramp((grade - 0.046) * 3.3);
            // Above the angle of repose, loose blocks collect farther
            // downslope. Only the jointed ridges persist on a headwall.
            let cliff = ramp((grade - 0.42) / 0.48);
            let wash = if large { 0.92 } else { 1. };
            let exposure = (base + 0.75 * bare - snow * (1. - bare) * 0.16) * (1. - cliff * wash);
            let strength = ramp((exposure - ticket) * 5.);
            if strength * fade < 0.04 {
                return true;
            }
            let (s, c) = (fault * 1.83 + rng.range(-0.29, 0.29)).sin_cos();
            let strike = axis * c + axis.perp() * s;
            let contour = slope.perp().normalize_or_zero();
            let contour = if contour.dot(strike) < 0. {
                -contour
            } else {
                contour
            };
            let along = strike.lerp(contour, 0.79 * bare).normalize_or_zero();
            let down = -along.perp() * along.perp_dot(slope).signum();
            let dip = vein * 0.25 + rng.range(-0.11, 0.11);
            let aspect = if large {
                rng.range(0.24, 0.41)
            } else {
                rng.range(0.31, 0.66)
            };
            let lift = if large {
                rng.range(0.14, 0.26)
            } else {
                rng.range(0.28, 0.63)
            };
            let count = if large { 4 + rng.0 % 3 } else { 2 + rng.0 % 3 };
            for i in 0..count {
                if ground.scan.is_none() && out.idx.len() / 3 + 64 > limit {
                    return false;
                }
                let mut cut = Seed(scramble(seed ^ i.wrapping_mul(0x135f_b8d7)));
                let side = if i % 2 == 0 { 1. } else { -1. };
                let scale = if i == 0 {
                    1.
                } else if i <= 2 {
                    cut.range(0.43, 0.91)
                } else {
                    cut.range(0.12, 0.48)
                };
                let at = if i == 0 {
                    q
                } else {
                    q + (along * side * cut.range(0.54, 1.63)
                        + down * cut.range(-0.26, 0.42 + i as f32 * 0.16))
                        * r
                };
                let len = r * scale * fade * strength;
                if ground.scan.is_some() && (len < 0.10 || ground.outside(at, 2.1 * len)) {
                    continue;
                }
                let Some(y) = ground.level(at) else {
                    continue;
                };
                if y < 1. {
                    continue;
                }
                let (s, c) = cut.range(-0.28, 0.28).sin_cos();
                Slab {
                    foot: Vec3::new(at.x, y, at.y),
                    axis: along * c + along.perp() * s,
                    slope: slope.clamp_length_max(0.88),
                    length: len,
                    width: len * aspect * cut.range(0.73, 1.22),
                    rise: len * lift * cut.range(0.75, 1.18),
                    dip,
                    stone: stone * cut.range(0.70, 1.21),
                    snow: snow * (1. - 0.82 * bare),
                    damp: ramp((0.70 - dry) * 2.1),
                    jointed: (large && i <= 2) || (layer == 13 && i == 0),
                }
                .emit(ground, out, &mut cut);
            }
            true
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(jointed: bool) -> Slab {
        Slab {
            foot: Vec3::new(5., 0., -2.),
            axis: Vec2::X,
            slope: Vec2::new(0.52, -0.68),
            length: 3.7,
            width: 1.24,
            rise: 1.31,
            dip: -0.31,
            stone: Vec3::splat(0.46),
            snow: 0.97,
            damp: 0.23,
            jointed,
        }
    }

    #[test]
    fn detached_blocks_stay_full_size_over_the_survey_corridor() {
        for rank in [0., 0.33, 0.67, 1.] {
            let mut last = 1.;
            for i in 0..=364 {
                let d = i as f32 * 0.25;
                let fade = block_fade(d, 91., rank);
                if d <= 59. {
                    assert_eq!(fade, 1.);
                }
                assert!((0. ..=0.038).contains(&(last - fade)));
                last = fade;
            }
            assert_eq!(last, 0.);
        }
    }

    #[test]
    fn survey_and_draw_use_the_same_triangles_and_seed_stream() {
        let ground = Batch::default();
        let up = nav::normal(46.53, 10.04);
        let p = Position {
            up,
            east: nav::east(up),
            ..Position::anchor(2)
        };
        let draw = Bed {
            anchor: Some(p),
            ..Bed::draw(&ground)
        };
        let scan = Bed {
            scan: Some((p, 52.)),
            ..Bed::draw(&ground)
        };
        let (mut mesh, mut survey) = (Batch::default(), Batch::default());
        let (mut a, mut b) = (Seed(3764), Seed(3764));
        for jointed in [true, false, true] {
            let slab = sample(jointed);
            slab.emit(draw, &mut mesh, &mut a);
            slab.emit(scan, &mut survey, &mut b);
            assert_eq!(a.0, b.0);
        }
        assert_eq!(mesh.idx.len(), (64 + 28 + 64) * 3);
        assert_eq!(mesh.idx.len(), survey.idx.len());
        assert_eq!(survey.positions.len(), 36 + 18 + 36);
        for (&i, &j) in mesh.idx.iter().zip(&survey.idx) {
            assert_eq!(mesh.positions[i as usize], survey.positions[j as usize]);
        }
    }

    #[test]
    fn hard_lips_share_uninterrupted_uv_and_colour() {
        let ground = Batch::default();
        let mut mesh = Batch::default();
        sample(true).emit(Bed::draw(&ground), &mut mesh, &mut Seed(7731));
        for side in 0..6 {
            let triangles = &mesh.idx[side * 30..];
            for k in [1, 3] {
                let edge = k * 6;
                for (lo, hi) in [(edge - 3, edge), (edge - 1, edge + 1)] {
                    let i = triangles[lo] as usize;
                    let j = triangles[hi] as usize;
                    assert_ne!(i, j);
                    assert_eq!(mesh.positions[i], mesh.positions[j]);
                    assert_eq!(mesh.uv[i], mesh.uv[j]);
                    assert_eq!(mesh.colors[i], mesh.colors[j]);
                }
            }
        }
    }

    #[test]
    fn snow_clings_to_flat_caps_but_sheds_from_steep_ones() {
        let ground = Batch::default();
        let mut slab = sample(true);
        let mut edges = slab.cut(Bed::draw(&ground), &mut Seed(73291));
        for grade in [0., 4.] {
            for edge in &mut edges {
                edge.p[5].y = edge.p[5].x * grade;
            }
            slab.snow = 1.;
            let snowy = slab.paint(&edges);
            for edge in &mut edges {
                edge.frost = 0.;
            }
            let bare = slab.paint(&edges);
            for i in 0..6 {
                assert_eq!(snowy[i][3], bare[i][3]);
                if grade == 0. {
                    assert!(snowy[i][5].y > bare[i][5].y);
                } else {
                    assert_eq!(snowy[i][5], bare[i][5]);
                }
                edges[i].frost = 0.5;
            }
        }
    }

    #[test]
    fn cut_faces_are_buried_and_caps_face_outward_at_both_detail_levels() {
        let mut rng = Seed(73291);
        let ground = Batch::default();
        let foot = Vec3::new(-185., 7312., 441.);
        for jointed in [false, true] {
            for _ in 0..128 {
                let (s, c) = rng.range(-3., 3.).sin_cos();
                let length = rng.range(0.31, 39.);
                let slope = Vec2::new(0.42, -0.71);
                let slab = Slab {
                    foot,
                    axis: Vec2::new(c, s),
                    slope,
                    length,
                    width: length * rng.range(0.23, 0.73),
                    rise: length * rng.range(0.22, 0.74),
                    dip: rng.range(-0.34, 0.34),
                    stone: Vec3::ONE,
                    snow: rng.unit(),
                    damp: 0.63,
                    jointed,
                };
                let mut out = Batch::default();
                slab.emit(Bed::draw(&ground), &mut out, &mut rng);
                let rows = if jointed { 6 } else { 3 };
                assert_eq!(out.idx.len() / 3, if jointed { 64 } else { 28 });
                assert!(out.uv.iter().flatten().all(|v| v.is_finite()));
                for side in 0..6 {
                    let toe = out.idx[side * 6 * (rows - 1)];
                    let d = Vec3::from_array(out.positions[toe as usize]) - foot;
                    assert!(d.y < slope.dot(d.xz()));
                }
                for point in &out.positions {
                    let d = Vec3::from_array(*point) - foot;
                    let protrusion = d.y - slope.dot(d.xz());
                    assert!(protrusion <= 1.61 * slab.rise + 0.001);
                }
                let cap = out.positions.len() - 6;
                for tri in out.idx.as_chunks::<3>().0 {
                    let [a, b, c] = tri.map(|i| Vec3::from_array(out.positions[i as usize]));
                    let [u, v, w] = tri.map(|i| Vec2::from_array(out.uv[i as usize]));
                    assert!((v - u).perp_dot(w - u) < 0.);
                    let period = (1.7 + slab.length * 0.34).min(6.);
                    for (edge, uv) in [(b - a, v - u), (c - a, w - u), (c - b, w - v)] {
                        let stretch = period * uv.length() / edge.length();
                        assert!((stretch - 1.).abs() < 0.002, "{stretch}");
                    }
                    let n = (b - a).cross(c - a);
                    assert!(n.length_squared() > 0.);
                    if tri[0] as usize >= cap {
                        assert!(n.y > 0.);
                    }
                }
            }
        }
    }
}
