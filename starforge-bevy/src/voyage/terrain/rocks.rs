//! Weathered granite on jointed coastal shelves. All blocks, from chips to
//! stacks, share one indexed draw and the same dry-rock material.
use super::*;
mod inland;
mod mesh;
mod regolith;
pub(super) use mesh::finish;
pub(super) use regolith::populate;

pub(super) const MAX_TRIANGLES: usize = 94_000;

// Attenuate the last quarter of each object's own reach. A patch can
// move by several cells at once, so never leave a full-sized outer ring.
fn fringe(distance: f32, reach: f32) -> f32 {
    let t = (4. * (1. - distance / reach)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

// Polar regolith takes over from coastal shelves. Taper each outcrop
// at its own latitude so crossing the boundary cannot remove a patch.
fn shelf(up_y: f64) -> f32 {
    ease(((0.92 - up_y.abs()) / 0.015).clamp(0., 1.)) as f32
}

#[test]
fn fringe_and_shelf_are_smooth_on_both_sides_of_the_equator() {
    assert_eq!(fringe(75., 100.), 1.);
    assert_eq!(fringe(101., 100.), 0.);
    assert_eq!(shelf(0.92), 0.);
    let mut last = 1.;
    for i in 0..=100 {
        let d = 75. + i as f32 / 4.;
        let y = 0.905 + f64::from(i) * 0.00015;
        let next = fringe(d, 100.);
        assert!((0. ..=0.0151).contains(&(last - next)));
        assert!((next - shelf(y)).abs() < 1e-5);
        assert_eq!(shelf(y), shelf(-y));
        last = next;
    }
}

struct Seed(u32);
impl Seed {
    fn unit(&mut self) -> f32 {
        self.0 = scramble(self.0.wrapping_add(0x46c8_731b));
        (self.0 >> 8) as f32 * (1. / 16_777_216.)
    }
    fn range(&mut self, low: f32, high: f32) -> f32 {
        low + (high - low) * self.unit()
    }
}

// Unfold (a,b,c) about its already mapped edge, preserving the metre
// scale even under a shelf or on a cap almost parallel to a cliff.
// Use the cross product for altitude: subtracting squared lengths
// loses precision on thin seams. The same winding applies to every face.
fn unfold(a: Vec3, b: Vec3, c: Vec3, u: Vec2, v: Vec2) -> Vec2 {
    let edge = b - a;
    let leg = c - a;
    let basis = (v - u) / edge.length_squared().max(1e-20);
    u + basis * edge.dot(leg) - basis.perp() * edge.cross(leg).length()
}

/// The draw pass samples the streamed ground. For a collision survey,
/// project the same seeds onto the planet even before a mesh is resident.
/// Positions in a terrain batch are relative to the mean sphere.
#[derive(Clone, Copy)]
struct Bed<'a> {
    mesh: &'a Batch,
    scan: Option<(Position, f32)>,
    anchor: Option<Position>,
    route: Vec2,
}
impl<'a> Bed<'a> {
    fn draw(mesh: &'a Batch) -> Self {
        Self {
            mesh,
            scan: None,
            anchor: None,
            route: Vec2::ZERO,
        }
    }
    fn outside(self, q: Vec2, extent: f32) -> bool {
        let Some((_, reach)) = self.scan else {
            return false;
        };
        if self.route == Vec2::ZERO {
            return q.length_squared() > (reach + extent).powi(2);
        }
        let fraction = (q.dot(self.route) / self.route.length_squared()).clamp(0., 1.);
        // Keep both end caps and a lateral margin for the inflated hull.
        q.distance_squared(self.route * fraction) > (53. + extent).powi(2)
    }
    fn level(self, q: Vec2) -> Option<f32> {
        // Give nearby geometry the same anchor as the physical surface.
        // Fade back to the coarse terrain grid on the outer rings.
        let (p, blend) = if let Some((p, _)) = self.scan {
            (p, None)
        } else if let Some(p) = self.anchor
            && q.length_squared() < 88. * 88.
        {
            let mix = fade_to_grid(q.length());
            (
                p,
                if mix > 0. {
                    Some((contact(self.mesh, q)?, mix))
                } else {
                    None
                },
            )
        } else {
            return contact(self.mesh, q);
        };
        let base = p.up * p.radius();
        let dx = p.frame() * DVec3::new(q.x as f64, 0., q.y as f64);
        let mut n = (base + dx).normalize();
        let mut h = surface(2, n).1;
        if h.abs() * dx.length() > 0.01 * p.radius() {
            n = (p.up * (p.radius() + h) + dx).normalize();
            h = surface(2, n).1;
        }
        let value = ((n * (p.radius() + h) - base).dot(p.up)) as f32;
        Some(blend.map_or(value, |(outer, t)| value.lerp(outer, t)))
    }
}

fn fade_to_grid(radius: f32) -> f32 {
    ease(((radius as f64 - 64.) / 24.).clamp(0., 1.)) as f32
}

struct Block {
    foot: Vec3,
    radius: f32,
    width: f32,
    height: f32,
    yaw: f32,
    dip: f32,
    colour: Vec3,
    sea: f32,
    chipped: bool,
}

// Share capillary rise along each fracture. Contour taper is constant
// from toe to roof, including duplicate vertices along the UV seams.
fn tide_marks(h: f32, taper: f32) -> (f32, f32) {
    let rise = (1. - taper) * 0.65;
    let dry = ((h + 0.09) / (1.56 + rise)).clamp(0., 1.);
    let salt = (1. - (h - 1.46 - rise).abs() / 0.55).max(0.);
    let smooth = |t: f32| t * t * (3. - 2. * t);
    (smooth(dry), smooth(salt))
}

#[test]
fn tide_marks_darken_submerged_granite_and_follow_fractures() {
    for taper in [0.72, 1., 1.18] {
        assert_eq!(tide_marks(-0.1, taper), (0., 0.));
        assert_eq!(tide_marks(3., taper), (1., 0.));
        assert!(tide_marks(1.46 + (1. - taper) * 0.65, taper).1 > 0.999);
    }
    assert!(tide_marks(0.8, 0.72).0 < tide_marks(0.8, 1.18).0);
}

impl Block {
    fn emit(&self, ground: Bed, mesh: &mut Batch, rng: &mut Seed) {
        let rot = Quat::from_rotation_y(self.yaw);
        let r = self.radius;
        // Unequal facet widths, offsets and crest heights give each splinter
        // a different profile even when several follow the same fault.
        let phase = rng.range(-0.39, 0.39);
        let mut contour = [(Vec2::ZERO, 0., 0.); 8];
        let slope = rng.range(-0.40, 0.40);
        for (i, point) in contour.iter_mut().enumerate() {
            let angle = i as f32 * std::f32::consts::FRAC_PI_4 + phase + rng.range(-0.24, 0.24);
            let dir = Vec2::new(angle.cos(), -angle.sin());
            *point = (
                dir * rng.range(0.70, 1.15),
                1. + slope * dir.x + rng.range(-0.18, 0.18),
                rng.range(0.72, 1.18),
            );
        }
        // The unfaded radius fixes the ring topology and random stream.
        let jointed = !self.chipped && rng.unit() < 0.19;
        let joint = rng.range(0.31, 0.61);
        let inset = rng.range(0.77, 0.92);
        let bevel = rng.range(0.35, 0.82);
        let roof = rng.range(0.31, 0.84) * bevel;
        let toe = -(0.72 * r / self.height).max(0.37);
        // Only some strata have a recessed joint, usually at a different
        // elevation and dip to those on neighbouring pieces.
        let layers = [
            (toe, 0.81, 0.48),
            (0.04, 1.13, 0.75),
            (joint - 0.047, rng.range(0.77, 0.97), 0.99),
            (joint, inset, 0.61),
            (joint + 0.052, 0.87, 0.90),
            (rng.range(0.74, 0.87), bevel, 1.03),
            (1., roof, 1.13),
        ];
        let order: &[usize] = if self.chipped {
            &[0, 1, 6]
        } else if jointed {
            &[0, 1, 2, 3, 4, 5, 6]
        } else {
            &[0, 1, 2, 5, 6]
        };
        let drift = Vec2::new(rng.range(-0.48, 0.48), rng.range(-0.31, 0.31));
        let roof_pitch = rng.range(-0.22, 0.22);
        let mut rings = [[Vec3::ZERO; 8]; 7];
        let mut shades = [[Vec3::ZERO; 8]; 7];
        for &layer in order {
            let (z, scale, wear) = layers[layer];
            for (i, (dir, relief, taper)) in contour.into_iter().enumerate() {
                let scale = scale * (1. + (taper - 1.) * z.max(0.));
                let xz = dir * (scale * rng.range(0.94, 1.06)) + drift * z.max(0.);
                let incline = self.dip * xz.x + roof_pitch * xz.y;
                let y = (z * relief + incline + rng.range(-0.012, 0.012)) * self.height;
                let mut pt = self.foot + rot * Vec3::new(xz.x * r, y, xz.y * self.width);
                // A tidal shelf can drop away below the downhill rim.
                // Extend the buried toe to meet the rendered surface.
                if layer == 0
                    && let Some(floor) = ground.level(pt.xz())
                {
                    pt.y = pt.y.min(floor - 0.06 * r);
                }
                let h = pt.y - self.sea;
                let (dry, mineral) = tide_marks(h, taper);
                let wet = Vec3::new(0.28, 0.32, 0.36).lerp(Vec3::ONE, dry);
                // Algae collect in sheltered depressions immediately
                // below the salt line and thin on exposed spines.
                let algae =
                    (1. - (h - 0.33).abs() / 0.61).max(0.) * ((1.15 - taper) * 2.25).clamp(0., 1.);
                let pigment = self
                    .colour
                    .lerp(Vec3::new(0.19, 0.31, 0.12), algae * 0.82)
                    .lerp(Vec3::new(1.48, 1.26, 0.93), mineral * 0.36);
                rings[layer][i] = pt;
                shades[layer][i] = pigment * wet * wear * rng.range(0.85, 1.11);
            }
        }
        // Keep individual mineral grains legible on the largest stacks.
        let repeat = 1. / (2.3 + 0.62 * r).min(8.);
        let offset = Vec2::new(rng.unit(), rng.unit());
        // An affine rotation keeps an unfolded hairline fracture from
        // folding over again. Consume both old draws even on surveys.
        let angle = rng.range(-0.59, 0.59);
        let step = rng.range(0.31, 0.67);
        let axis = Vec2::from_angle(angle) * repeat;
        let draw = ground.scan.is_none();
        // Split vertical joints so Bevy and the off-line export both retain
        // sharp normal breaks. The UV strip follows each fracture wall.
        for k in 0..8 {
            let j = (k + 1) % 8;
            let origin = offset + Vec2::X * (step * k as f32);
            let mut strip = [Vec2::ZERO; 2];
            let quartz = !self.chipped && rng.unit() < 0.18;
            let value = rng.range(0.77, 1.09);
            for (row, &layer) in order.iter().enumerate() {
                let first = mesh.positions.len() as u32;
                let c = rings[layer][k];
                let d = rings[layer][j];
                if draw {
                    if row == 0 {
                        strip[1] = Vec2::new(c.xz().distance(d.xz()), c.y - d.y);
                    } else {
                        let prev = &rings[order[row - 1]];
                        let u = unfold(prev[k], prev[j], c, strip[0], strip[1]);
                        strip = [u, unfold(c, prev[j], d, u, strip[1])];
                    }
                }
                for (corner, tex) in [(k, strip[0]), (j, strip[1])] {
                    let p = rings[layer][corner];
                    let uv = origin + axis.rotate(tex);
                    let mut c = shades[layer][corner] * value;
                    if quartz && layer == 4 {
                        c = c.lerp(Vec3::new(1.22, 1.17, 1.09), 0.44);
                    }
                    mesh.vertex(p, c.extend(1.).to_array(), uv);
                }
                if row > 0 {
                    mesh.idx
                        .extend([first - 2, first - 1, first, first, first - 1, first + 1]);
                }
            }
        }
        // One tilted, chipped top with a weather-bleached sunward rim.
        let center = mesh.positions.len() as u32;
        let crown = rings[6].iter().copied().sum::<Vec3>() / 8.
            + Vec3::Y * (self.height * rng.range(0.03, 0.15));
        let shade = shades[6].iter().copied().sum::<Vec3>() / 8.;
        // Close the fan without a radial seam. Keep the true length of
        // each spoke and spread the angular defect across the whole cap.
        let mut angles = [0.; 8];
        let mut turn = 0.;
        if draw {
            for (k, angle) in angles.iter_mut().enumerate() {
                *angle = turn;
                let a = rings[6][k] - crown;
                let b = rings[6][(k + 1) % 8] - crown;
                turn += a.cross(b).length().atan2(a.dot(b));
            }
        }
        let sweep = -std::f32::consts::TAU / turn.max(1e-6);
        mesh.vertex(crown, shade.extend(1.).to_array(), offset);
        for (k, angle) in angles.into_iter().enumerate() {
            let p = rings[6][k];
            let uv = if draw {
                offset + axis.rotate(Vec2::from_angle(angle * sweep)) * p.distance(crown)
            } else {
                Vec2::ZERO
            };
            mesh.vertex(p, shades[6][k].extend(1.).to_array(), uv);
            mesh.idx.extend([
                center,
                center + 1 + k as u32,
                center + 1 + (k as u32 + 1) % 8,
            ]);
        }
    }
}

#[test]
fn coastal_rims_remain_buried_and_keep_the_same_faces_during_fade() {
    let mut ground = grid::plane();
    for [x, y, z] in &mut ground.positions {
        *y = 7. + 1.78 * *x - 0.53 * *z;
    }
    for seed in 0..48 {
        let sample = |radius| {
            let mut out = Batch::default();
            Block {
                foot: Vec3::Y * 7.,
                radius,
                width: radius * 0.75,
                height: radius * 0.88,
                yaw: 0.75,
                dip: 0.18,
                colour: Vec3::ONE,
                sea: 0.,
                chipped: false,
            }
            .emit(Bed::draw(&ground), &mut out, &mut Seed(seed));
            let stride = (out.positions.len() - 9) / 8;
            for i in (0..8).map(|i| i * stride) {
                let p = Vec3::from_array(out.positions[i]);
                assert!(p.y < contact(&ground, p.xz()).unwrap());
            }
            // Even the thin joint under a pitched lip must not flip
            // the normal map. Wall edges retain the mineral grain scale.
            let period = (2.3 + 0.62 * radius).min(8.);
            for tri in out.idx.as_chunks::<3>().0 {
                let [a, b, c] = tri.map(|i| Vec2::from_array(out.uv[i as usize]));
                assert!((b - a).perp_dot(c - a) < 0.);
                if tri[0] < (stride * 8) as u32 {
                    let [x, y, z] = tri.map(|i| Vec3::from_array(out.positions[i as usize]));
                    assert!((x.distance(y) - a.distance(b) * period).abs() < 1e-4);
                    assert!((y.distance(z) - b.distance(c) * period).abs() < 1e-4);
                    assert!((z.distance(x) - c.distance(a) * period).abs() < 1e-4);
                }
            }
            out.idx
        };
        assert_eq!(sample(3.), sample(0.84));
    }
}

// Geodetic rows locked to the planet, with an integral count per parallel.
// The same stack survives an origin change, including across longitude 180.
pub(super) fn coast(p: Position, ground: &Batch, out: &mut Batch) {
    if p.body != 2 || p.altitude > 14_000. || p.up.y.abs() > 0.92 + 3000. / p.radius() {
        return;
    }
    if out.idx.len() / 3 >= MAX_TRIANGLES {
        return;
    }
    let ground = Bed {
        anchor: Some(p),
        ..Bed::draw(ground)
    };
    inland::outcrops(p, ground, out);
    shelves(p, ground, out);
}

/// Detailed physical rocks exclude sub-decimetre litter. Evaluate
/// unfaded shapes, independent of camera height, triangle budget and LOD.
pub(super) fn obstacles(p: Position, reach: f32) -> Batch {
    corridor(p, reach, Vec2::ZERO)
}

pub(super) fn corridor(mut p: Position, reach: f32, route: Vec2) -> Batch {
    let mut out = Batch::default();
    p.altitude = height(p.body, p.up);
    regolith::obstacles(p, reach, &mut out);
    if p.body != 2 || p.up.y.abs() > 0.92 + (reach as f64 + 3000.) / p.radius() {
        return out;
    }
    let empty = Batch::default();
    let bed = Bed {
        mesh: &empty,
        scan: Some((p, reach)),
        route,
        anchor: None,
    };
    inland::outcrops(p, bed, &mut out);
    shelves(p, bed, &mut out);
    out
}

// A low floodplain is not necessarily a coast. Anchor the ocean test to
// each family of rocks, independently of the observing ship and LOD.
fn tidal_neighbourhood(n: DVec3, radius: f64, wet: impl Fn(DVec3) -> bool) -> bool {
    let east = nav::east(n);
    let north = n.cross(east);
    [240., 880., 2100.].into_iter().any(|distance| {
        (0..8).any(|i| {
            let (sin, cos) = (i as f64 * TAU / 8.).sin_cos();
            wet((n + (east * cos + north * sin) * (distance / radius)).normalize())
        })
    })
}

#[test]
fn tidal_rocks_need_a_nearby_sea_independent_of_patch_extent() {
    let n = DVec3::X;
    assert!(!tidal_neighbourhood(n, 6_371_000., |_| false));
    assert!(tidal_neighbourhood(n, 6_371_000., |q| q.distance(n)
        * 6_371_000.
        > 800.));
}

// A surveyed block must retain its full silhouette over the swept
// route, even when its plot centre is outside the 53 m corridor.
const SHELVES: [(f64, i32, f32); 5] = [
    (201., 11, 0.16),
    (64., 13, 0.17),
    (17., 16, 0.12),
    (4.6, 18, 0.16),
    (1.31, 16, 0.21),
];

#[test]
fn surveyed_shelves_keep_full_scale_across_the_collision_corridor() {
    for (pitch, reach, _) in SHELVES {
        if pitch >= 4. {
            let outer_plot = 53. + 1.6 * pitch as f32;
            assert_eq!(
                fringe(outer_plot, pitch as f32 * reach as f32),
                1.,
                "{pitch}"
            );
        }
    }
}

fn shelves(p: Position, ground: Bed, out: &mut Batch) {
    let mut tides = std::collections::HashMap::new();
    let radius = p.radius();
    let sea = |q: Vec2| -q.length_squared() / (2. * radius as f32);
    let frame = p.frame().transpose();
    let (latitude, longitude) = lat_lon(p.up);
    for (pitch, reach, frequency) in SHELVES {
        if ground.scan.is_some() && pitch < 4. {
            continue;
        }
        let ground = if pitch < 4. {
            Bed::draw(ground.mesh)
        } else {
            ground
        };
        let step = pitch / radius;
        let range = ground
            .scan
            .map_or(reach, |(_, r)| (r / pitch as f32).ceil() as i32 + 4);
        let row = (latitude.to_radians() / step).floor() as i32;
        for y in row - range..=row + range {
            let lat = (y as f64 + 0.5) * step;
            if lat.abs() >= TAU * 0.25 {
                continue;
            }
            let count = (TAU * lat.cos() / step).round().max(1.) as i32;
            let col = (longitude.to_radians() * count as f64 / TAU).floor() as i32;
            for x in (col - range)..=(col + range).min(col - range + count - 1) {
                if ground.scan.is_none() && out.idx.len() / 3 + 104 > MAX_TRIANGLES {
                    return;
                }
                let i = x.rem_euclid(count);
                let mut seed = Seed(hash(IVec3::new(i, y, (pitch * 100.) as i32)));
                if seed.unit() > frequency {
                    continue;
                }
                let a = (y as f64 + seed.range(0.08, 0.92) as f64) * step;
                let b = TAU * (i as f64 + seed.range(0.08, 0.92) as f64) / count as f64;
                let n = DVec3::new(a.cos() * b.cos(), a.sin(), -a.cos() * b.sin());
                let center = (frame * ((n - p.up) * radius)).as_vec3().xz();
                let fade = if ground.scan.is_some() {
                    if ground.outside(center, 1.6 * pitch as f32) {
                        continue;
                    }
                    shelf(n.y)
                } else {
                    fringe(center.length(), pitch as f32 * reach as f32) * shelf(n.y)
                };
                if fade < 0.04 {
                    continue;
                }
                let Some(top) = ground.level(center) else {
                    continue;
                };
                let h = top - sea(center);
                let r = pitch as f32 * seed.range(0.06, 0.32);
                if h < -r * 0.65 || h > 28. + 0.66 * r {
                    continue;
                }
                let zone = (n * (radius / 192.)).round().as_ivec3();
                if !*tides.entry(zone).or_insert_with(|| {
                    tidal_neighbourhood(zone.as_dvec3().normalize(), radius, |v| {
                        surface(2, v).1 < 0.
                    })
                }) {
                    continue;
                }
                let fault = noise(n * (radius / 161.)) as f32;
                let mass = (0.85 + fault * 0.53).clamp(0.42, 1.26);
                let stack = r > 3. && h < 3. && seed.unit() < 0.09;
                let aspect = if stack {
                    seed.range(0.88, 1.30)
                } else {
                    seed.range(0.27, 0.77)
                };
                let east = (frame * nav::east(n)).as_vec3();
                let yaw = -east.z.atan2(east.x) + fault * 0.73 + seed.range(-0.52, 0.52);
                let dip = seed.range(-0.23, 0.23);
                let red = Vec3::new(0.62, 0.30, 0.21);
                let tint = red.lerp(Vec3::new(0.33, 0.30, 0.28), seed.unit().powi(2))
                    * seed.range(0.69, 1.16);
                let pieces = if r > 1.35 {
                    4 + seed.0 % 3
                } else {
                    1 + seed.0 % 3
                };
                for index in 0..pieces {
                    if ground.scan.is_none() && out.idx.len() / 3 + 104 > MAX_TRIANGLES {
                        return;
                    }
                    let mut cut = Seed(scramble(seed.0 ^ index.wrapping_mul(0x3733_78ab)));
                    let full_radius = r
                        * mass
                        * match index {
                            0 => 1.,
                            1 | 2 => cut.range(0.53, 0.89),
                            _ => cut.range(0.08, 0.42),
                        };
                    // Preserve the same number of cuts in the walking mesh.
                    let cuts = if full_radius > 9. {
                        2
                    } else if full_radius > 3.6 {
                        1
                    } else {
                        0
                    };
                    if ground.scan.is_none()
                        && out.idx.len() / 3 + 104 * 4usize.pow(cuts) > MAX_TRIANGLES
                    {
                        continue;
                    }
                    let block_radius = full_radius * fade;
                    let direction = if index == 0 {
                        Vec3::ZERO
                    } else {
                        let sign = if index % 2 == 1 { 1. } else { -1. };
                        Quat::from_rotation_y(yaw)
                            * Vec3::new(sign * cut.range(0.54, 1.46), 0., cut.range(-0.86, 0.86))
                    };
                    let at = center + direction.xz() * (r * mass);
                    if ground.scan.is_some()
                        && (block_radius < 0.10 || ground.outside(at, 2.1 * block_radius))
                    {
                        continue;
                    }
                    let Some(floor) = ground.level(at) else {
                        continue;
                    };
                    let sea = sea(at);
                    let height = block_radius * aspect * cut.range(0.73, 1.22);
                    if floor + height < sea + 0.025 {
                        continue;
                    }
                    let stack_weather = ((full_radius - 3.6) / 7.).clamp(0., 1.);
                    let block = Block {
                        foot: Vec3::new(at.x, floor, at.y),
                        radius: block_radius,
                        width: block_radius * cut.range(0.41, 0.98),
                        height: height * (1. - 0.21 * stack_weather),
                        yaw: yaw + cut.range(-0.57, 0.57),
                        dip,
                        colour: tint * cut.range(0.78, 1.13),
                        sea,
                        chipped: full_radius < 1.45,
                    };
                    // Retain the same topology in the walking survey and
                    // colour mesh. Do not consume any additional seed draws.
                    let start = out.idx.len();
                    block.emit(ground, out, &mut cut);
                    for _ in 0..cuts {
                        weather_faces(out, start, &block);
                    }
                }
            }
        }
    }
}

// Split large faces along chipped edges. Two UV islands need separate
// vertices but identical displacement at the shared position. Evaluate
// the fracture field in block coordinates to keep it attached on rebase.
fn weather_faces(mesh: &mut Batch, start: usize, block: &Block) {
    let original = mesh.idx.split_off(start);
    let mut edges = std::collections::HashMap::new();
    let inverse = Quat::from_rotation_y(-block.yaw);
    for &[a, b, c] in original.as_chunks::<3>().0 {
        let [u, v, w] = [(a, b), (b, c), (c, a)].map(|(i, j)| {
            *edges.entry((i.min(j), i.max(j))).or_insert_with(|| {
                let [i, j] = [i as usize, j as usize];
                let [p, q] = [i, j].map(|k| Vec3::from_array(mesh.positions[k]));
                let mid = (p + q) * 0.5;
                let local = inverse * (mid - block.foot);
                let x = local / block.radius;
                let seam = noise((x * 4.3).as_dvec3()) as f32;
                let fissure = noise((x * 10.7).as_dvec3()) as f32;
                let split = (1. - (seam + 0.24 * fissure).abs() * 6.).max(0.);
                let band = (x.y * 29. + x.z * 6. + seam * 2.).sin();
                let relief = (0.086 + 0.18 * seam + 0.085 * band + 0.13 * fissure - 0.19 * split)
                    * p.distance(q).min(block.radius * 0.74);
                let outward =
                    (mid - block.foot - Vec3::Y * block.height * 0.34).normalize_or_zero();
                let uv = (Vec2::from_array(mesh.uv[i]) + Vec2::from_array(mesh.uv[j])) * 0.5;
                let color =
                    (Vec4::from_array(mesh.colors[i]) + Vec4::from_array(mesh.colors[j])) * 0.5;
                let tint = color.truncate() * (1.04 + 0.36 * seam + 0.21 * band - 0.35 * split);
                let index = mesh.positions.len() as u32;
                mesh.vertex(mid + outward * relief, tint.extend(1.).to_array(), uv);
                index
            })
        });
        mesh.idx.extend([a, u, w, u, b, v, w, v, c, u, v, w]);
    }
}

#[test]
fn weathering_preserves_uv_seams_and_shared_edges() {
    let mut mesh = Batch::default();
    let block = Block {
        foot: Vec3::ZERO,
        radius: 8.,
        width: 6.,
        height: 7.,
        yaw: 0.31,
        dip: 0.,
        colour: Vec3::ONE,
        sea: 0.,
        chipped: false,
    };
    for p in [Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::ONE, Vec3::Y, Vec3::X] {
        mesh.vertex(p, [1.; 4], Vec2::splat(mesh.positions.len() as f32));
    }
    mesh.idx.extend([0, 1, 2, 4, 5, 3]);
    weather_faces(&mut mesh, 0, &block);
    assert_eq!(mesh.idx.len(), 24);
    let a = mesh.idx[5] as usize;
    let b = mesh.idx[13] as usize;
    assert_eq!(mesh.positions[a], mesh.positions[b]);
    assert_ne!(mesh.uv[a], mesh.uv[b]);
    assert!(mesh.positions.iter().flatten().all(|x| x.is_finite()));
}

#[test]
fn long_diversion_skips_only_seeds_outside_the_swept_capsule() {
    let empty = Batch::default();
    let bed = Bed {
        scan: Some((Position::anchor(2), 268.)),
        route: Vec2::new(0., 216.),
        ..Bed::draw(&empty)
    };
    for z in [0., 50., 216.] {
        assert!(!bed.outside(Vec2::new(52., z), 0.));
        assert!(!bed.outside(Vec2::new(-82., z), 30.));
        assert!(bed.outside(Vec2::new(84., z), 30.));
    }
    assert!(!bed.outside(Vec2::Y * 268., 0.));
    assert!(bed.outside(-Vec2::Y * 86., 30.));
}
