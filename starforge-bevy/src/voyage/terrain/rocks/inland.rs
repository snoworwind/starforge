//! Inland joint sets. Large exposures are anchored to the planet, with
//! progressively smaller detached blocks and fragments on the same seams.
use super::*;

fn ramp(v: f32) -> f32 {
    let t = v.clamp(0., 1.);
    t * t * (3. - 2. * t)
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

impl Slab {
    // A clipped parallelogram, sheared with the local bedding. Keeping the
    // same corners through the broken lip gives long planar fracture faces.
    fn emit(&self, ground: Bed, out: &mut Batch, rng: &mut Seed) {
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
        let seam = rng.range(0.29, 0.57);
        let mut face = [[Vec3::ZERO; 6]; 6];
        let mut paint = [[Vec3::ZERO; 6]; 6];
        let order: &[usize] = if self.jointed {
            &[0, 1, 2, 3, 4, 5]
        } else {
            &[0, 4, 5]
        };
        let layers = [
            (0., 1., 0.33),
            (seam - 0.05, 0.96, 0.92),
            (seam, 0.81, 0.42),
            (seam + 0.09, 0.98, 1.20),
            (0.78, 0.90, 0.87),
            (1., lip, 1.09),
        ];
        let pitch = rng.range(-0.32, 0.32);
        // Broad shelves are half buried. Keep a sharper shoulder on
        // detached fragments to catch side light at walking height.
        let embedded = 0.49 + 0.20 * ramp((self.length - 1.5) / 3.0);
        for (i, (x, z)) in corners.into_iter().enumerate() {
            let d = span * x + cross * z;
            let crest = (1. + pitch * z + self.dip * x + rng.range(-0.09, 0.09)) * self.rise;
            let frost = self.snow * rng.range(0.13, 0.61);
            let wash = rng.range(0.78, 1.07);
            // The downhill face catches runoff. A recessed bed dries
            // more slowly than the ledge just above it. Carry the same
            // streak through the split UVs of adjacent fracture faces.
            let downhill = ramp(0.43 - self.slope.dot(d) / self.length);
            let stain = downhill * ramp((1.09 - wash) * 3.5) * (1. - self.snow);
            let patina = Vec3::new(1.29, 0.82, 0.63).lerp(Vec3::new(0.43, 0.61, 0.50), self.damp);
            for &k in order {
                let (h, scale, shade) = layers[k];
                let p = d * scale + shear * h;
                // Trace every exposed contour on the rendered slope.
                // Interpolating the toe and cap alone lifts the broad
                // shoulder above a steep downhill face.
                let floor = ground
                    .level(self.foot.xz() + p)
                    .unwrap_or(self.foot.y + self.slope.dot(p));
                let y = floor + crest * h - self.rise * (embedded - h * 0.33);
                face[i][k] = Vec3::new(self.foot.x + p.x, y, self.foot.z + p.y);
                let snow = if k == 5 {
                    frost
                } else if k == 4 {
                    frost * 0.12
                } else {
                    0.
                };
                let exposure = [0.87, 0.68, 1., 0.15, 0.56, 0.07][k];
                let stone = self.stone * Vec3::ONE.lerp(patina, exposure * stain);
                // Moist ground darkens the foot independently of bedding
                // height. Keep the highest sun-facing fractures dry.
                let wick = 0.12 + 0.27 * downhill + 0.18 * stain;
                let damp = self.damp * (1. - self.snow) * (1. - ramp((y - floor) / wick));
                let stone = stone * Vec3::ONE.lerp(Vec3::new(0.56, 0.72, 0.63), damp);
                paint[i][k] = (stone * (shade * wash)).lerp(Vec3::new(1.42, 1.80, 2.24), snow);
            }
        }
        let offset = Vec2::new(rng.unit(), rng.unit());
        let period = (1.7 + self.length * 0.34).min(6.);
        for i in 0..6 {
            let j = (i + 1) % 6;
            let along = (face[j][0] - face[i][0]).xz().normalize_or_zero();
            let shade = rng.range(0.78, 1.11);
            for (row, &k) in order.iter().enumerate() {
                let a = out.positions.len() as u32;
                for edge in [i, j] {
                    let p = face[edge][k];
                    let local = p - self.foot;
                    let uv = Vec2::new(along.dot(local.xz()), -local.y) / period;
                    out.vertex(
                        p,
                        (paint[edge][k] * shade).extend(1.).to_array(),
                        uv + offset,
                    );
                }
                if row > 0 {
                    out.idx.extend([a - 2, a - 1, a, a, a - 1, a + 1]);
                }
            }
        }
        // Split the broad cap from the walls. A separate UV projection
        // avoids vertical stretching across the weathered top.
        let a = out.positions.len() as u32;
        for i in 0..6 {
            let p = face[i][5];
            let d = p.xz() - self.foot.xz();
            let uv = Vec2::new(self.axis.dot(d), self.axis.perp_dot(d)) / period;
            out.vertex(p, paint[i][5].extend(1.).to_array(), offset + uv);
        }
        out.idx.extend([
            a,
            a + 1,
            a + 5,
            a + 1,
            a + 2,
            a + 5,
            a + 2,
            a + 4,
            a + 5,
            a + 2,
            a + 3,
            a + 4,
        ]);
    }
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
                    let d = Vec3::from_array(out.positions[side * 2 * rows]) - foot;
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
