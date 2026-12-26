//! Weathered granite on jointed coastal shelves. All blocks, from chips to
//! stacks, share one indexed draw and the existing dry-rock texture pair.
use super::*;

const MAX_TRIANGLES: usize = 94_000;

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

struct Block {
    foot: Vec3,
    radius: f32,
    width: f32,
    height: f32,
    yaw: f32,
    dip: f32,
    colour: Vec3,
    sea: f32,
}

impl Block {
    fn emit(&self, mesh: &mut Batch, rng: &mut Seed) {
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
        let chipped = r < 1.45;
        let jointed = !chipped && rng.unit() < 0.19;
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
        let order: &[usize] = if chipped {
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
                let pt = self.foot + rot * Vec3::new(xz.x * r, y, xz.y * self.width);
                let h = pt.y - self.sea;
                let dry = ((h + 0.09) / 1.56).clamp(0., 1.);
                let wet = Vec3::new(0.28, 0.32, 0.36).lerp(Vec3::ONE, dry);
                let mineral = (1. - (h - 1.46).abs() / 0.55).max(0.);
                let pigment = self
                    .colour
                    .lerp(Vec3::new(1.48, 1.26, 0.93), mineral * 0.36);
                rings[layer][i] = pt;
                shades[layer][i] = pigment * wet * wear * rng.range(0.85, 1.11);
            }
        }
        let repeat = 1. / (3.7 + 0.81 * r).min(52.);
        let offset = Vec2::new(rng.unit(), rng.unit());
        // Keep broad mineral stains across a whole block, decorrelate the
        // strata between fragments and shear them over the broken facets.
        let angle = rng.range(-0.59, 0.59);
        let u = Vec2::new(angle.cos(), angle.sin());
        let v = u.perp() + u * rng.range(-0.34, 0.34);
        let project = |p: Vec2| {
            let q = p * repeat;
            let warp = (q.y * 4.6 + 2.5 * q.x).sin() * 0.044;
            offset + u * (q.x + warp) + v * (q.y - warp * 0.67)
        };
        // Split vertical joints so Bevy and the off-line export both retain
        // sharp normal breaks. The UV strip follows each fracture wall.
        for k in 0..8 {
            let j = (k + 1) % 8;
            let s = (rings[1][j] - rings[1][k]).xz().normalize_or_zero();
            let quartz = !chipped && rng.unit() < 0.18;
            let value = rng.range(0.77, 1.09);
            for (row, &layer) in order.iter().enumerate() {
                let first = mesh.positions.len() as u32;
                for corner in [k, j] {
                    let p = rings[layer][corner];
                    let local = p - self.foot;
                    let uv = project(Vec2::new(local.xz().dot(s), -local.y));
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
        let top = |p: Vec3| project((p - self.foot).xz());
        mesh.vertex(crown, shade.extend(1.).to_array(), top(crown));
        for k in 0..8 {
            let p = rings[6][k];
            mesh.vertex(p, shades[6][k].extend(1.).to_array(), top(p));
            mesh.idx.extend([
                center,
                center + 1 + k as u32,
                center + 1 + (k as u32 + 1) % 8,
            ]);
        }
    }
}

/// Five-sided fractured stone chips. At walking distance a few millimetres
/// of relief and a sharp upper rim catch the grazing sun. The lower ring
/// penetrates the slope to avoid floating slivers between grid levels.
fn chip(out: &mut Batch, foot: Vec3, r: f32, tint: Vec3, rng: &mut Seed) {
    let j = out.positions.len() as u32;
    let phase = rng.range(-3., 3.);
    let uv = Vec2::new(rng.unit(), rng.unit());
    let peak = foot + Vec3::Y * (r * rng.range(0.31, 0.94));
    let tint = tint * rng.range(0.72, 1.26);
    out.vertex(peak, tint.extend(1.).to_array(), uv);
    for i in 0..5 {
        let theta = phase + i as f32 * std::f32::consts::TAU / 5.;
        let x = theta.cos() * r;
        let z = -theta.sin() * r;
        let v = Vec3::new(x, -r * 0.53, z) * rng.range(0.67, 1.28);
        out.vertex(foot + v, (tint * 0.46).extend(1.).to_array(), uv + v.xz());
        out.idx.extend([j, j + i + 1, j + (i + 1) % 5 + 1]);
    }
}

/// Scree and exposed ledges on inland slopes have their own budget. In
/// particular an entirely dry tile is not a reason to omit all detail.
fn outcrops(p: Position, site: Option<Landing>, ground: &Batch, out: &mut Batch) {
    let radius = p.radius();
    let frame = p.frame().transpose();
    let limit = (out.idx.len() / 3 + 20_000).min(MAX_TRIANGLES);
    let low = p.altitude - height(p.body, p.up) < 200.;
    for (layer, pitch, reach) in [(11, 0.65, 25.), (12, 4.1, 114.), (13, 23., 554.)] {
        let micro = layer == 11;
        if micro && !low {
            continue;
        }
        vegetation::plots(p, pitch, reach, layer, |n, q, d, seed| {
            if out.idx.len() / 3 + 104 > limit {
                return false;
            }
            let mut rng = Seed(seed);
            if rng.unit() > (1. - d / reach).min(0.4) * 0.72 {
                return true;
            }
            let Some(y) = contact(ground, q) else {
                return true;
            };
            let sea = -q.length_squared() / (2. * radius as f32);
            let h = y - sea;
            if h < 0.16 || (!micro && h < 34.) {
                return true;
            }
            let apron = site.map_or(f64::INFINITY, |s| s.distance(n)) as f32;
            let p3 = n * radius;
            let vein = noise(p3 / 88.) as f32;
            let fault = noise(p3 / 319.) as f32;
            let ochre = Vec3::new(0.82, 0.55, 0.32);
            let slate = Vec3::new(0.28, 0.33, 0.39);
            let tint = slate.lerp(ochre, (0.51 + 0.48 * vein + 0.29 * fault).clamp(0., 1.));
            if micro {
                if apron < 9. || noise(p3 / 3.7) < -0.39 {
                    return true;
                }
                let size = rng.range(0.013, 0.087);
                chip(out, Vec3::new(q.x, y, q.y), size, tint, &mut rng);
                if rng.unit() < 0.53 {
                    let at = q + Vec2::new(rng.range(-0.16, 0.16), rng.range(-0.16, 0.16));
                    if let Some(y) = contact(ground, at)
                        && y > sea + 0.13
                    {
                        chip(out, Vec3::new(at.x, y, at.y), size * 0.66, tint, &mut rng);
                    }
                }
                return true;
            }
            let r = pitch as f32 * rng.range(0.037, 0.194);
            if apron < 49. + 3.1 * r {
                return true;
            }
            let probe = r.max(0.95);
            let slope = Vec2::new(
                contact(ground, q + Vec2::X * probe).unwrap_or(y) - y,
                contact(ground, q + Vec2::Y * probe).unwrap_or(y) - y,
            ) / probe;
            let grade = slope.length();
            // Avoid floating ledges on cliffs and preserve open meadows.
            let exposure =
                (grade * 1.44 + vein * 0.42 + (h / 3500.).min(0.4) - 0.19).clamp(0.027, 0.92);
            if grade > 0.93 || rng.unit() > exposure {
                return true;
            }
            let east = (frame * nav::east(n)).as_vec3();
            let yaw = if grade > 0.21 {
                slope.x.atan2(slope.y)
            } else {
                -east.z.atan2(east.x) + fault
            };
            Block {
                foot: Vec3::new(q.x, y, q.y),
                radius: r,
                width: r * rng.range(0.41, 0.93),
                height: r * rng.range(0.21, 0.63),
                yaw: yaw + rng.range(-0.23, 0.23),
                dip: rng.range(-0.14, 0.14),
                colour: tint,
                sea,
            }
            .emit(out, &mut rng);
            true
        });
    }
}

// Geodetic rows locked to the planet, with an integral count per parallel.
// The same stack survives an origin change, including across longitude 180.
pub(super) fn coast(p: Position, site: Option<Landing>, ground: &Batch, out: &mut Batch) {
    if p.body != 2 || p.altitude > 14_000. || p.up.y.abs() > 0.92 {
        return;
    }
    let radius = p.radius();
    let sea = |q: Vec2| -q.length_squared() / (2. * radius as f32);
    let mut shore = false;
    let mut dry = false;
    for v in &ground.positions {
        let q = Vec3::from_array(*v);
        if q.xz().length_squared() > 2_900_f32.powi(2) {
            continue;
        }
        if q.y < sea(q.xz()) {
            shore = true;
        } else {
            dry = true;
        }
        if shore && dry {
            break;
        }
    }
    if !dry || out.idx.len() / 3 >= MAX_TRIANGLES {
        return;
    }
    outcrops(p, site, ground, out);
    if !shore {
        return;
    }
    let frame = p.frame().transpose();
    let (latitude, longitude) = lat_lon(p.up);
    for (pitch, reach, frequency) in [
        (201., 11, 0.16),
        (64., 13, 0.17),
        (17., 16, 0.12),
        (4.6, 14, 0.16),
        (1.31, 16, 0.21),
    ] {
        let step = pitch / radius;
        let row = (latitude.to_radians() / step).floor() as i32;
        for y in row - reach..=row + reach {
            let lat = (y as f64 + 0.5) * step;
            if lat.abs() >= TAU * 0.25 {
                continue;
            }
            let count = (TAU * lat.cos() / step).round().max(1.) as i32;
            let col = (longitude.to_radians() * count as f64 / TAU).floor() as i32;
            for x in (col - reach)..=(col + reach).min(col - reach + count - 1) {
                if out.idx.len() / 3 + 104 > MAX_TRIANGLES {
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
                if center.length() > pitch as f32 * reach as f32 {
                    continue;
                }
                let Some(top) = contact(ground, center) else {
                    continue;
                };
                let h = top - sea(center);
                let r = pitch as f32 * seed.range(0.06, 0.32);
                if h < -r * 0.65 || h > 28. + 0.66 * r {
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
                    if out.idx.len() / 3 + 104 > MAX_TRIANGLES {
                        return;
                    }
                    let mut cut = Seed(scramble(seed.0 ^ index.wrapping_mul(0x3733_78ab)));
                    let block_radius = r
                        * mass
                        * match index {
                            0 => 1.,
                            1 | 2 => cut.range(0.53, 0.89),
                            _ => cut.range(0.08, 0.42),
                        };
                    let direction = if index == 0 {
                        Vec3::ZERO
                    } else {
                        let sign = if index % 2 == 1 { 1. } else { -1. };
                        Quat::from_rotation_y(yaw)
                            * Vec3::new(sign * cut.range(0.54, 1.46), 0., cut.range(-0.86, 0.86))
                    };
                    let at = center + direction.xz() * (r * mass);
                    if site.is_some_and(|s| s.distance(n) < 49. + 4.3 * (r * mass) as f64) {
                        continue;
                    }
                    let Some(floor) = contact(ground, at) else {
                        continue;
                    };
                    let sea = sea(at);
                    let height = block_radius * aspect * cut.range(0.73, 1.22);
                    if floor + height < sea + 0.025 {
                        continue;
                    }
                    let block = Block {
                        foot: Vec3::new(at.x, floor, at.y),
                        radius: block_radius,
                        width: block_radius * cut.range(0.41, 0.98),
                        height,
                        yaw: yaw + cut.range(-0.57, 0.57),
                        dip,
                        colour: tint * cut.range(0.78, 1.13),
                        sea,
                    };
                    block.emit(out, &mut cut);
                }
            }
        }
    }
}
