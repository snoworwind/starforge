//! Moss cushions, each with an irregular skirt in contact with the soil.
//! Keep the same centres and outer silhouettes through both mesh tiers.
use super::*;

const LOBES: u32 = 5;
const MOSS_DETAIL: f32 = 5.4;
const POD_DETAIL: f32 = 5.;
const CUSHIONS: usize = 2;

impl Tuft {
    // Retire the millimetre-wide stalk before the remaining shoulder
    // fade can round its two sides onto the same floating-point position.
    fn bears_pod(self) -> bool {
        self.lod < POD_DETAIL
    }

    pub(super) fn moss_size(self) -> (usize, usize) {
        let n = LOBES as usize;
        if self.lod < MOSS_DETAIL {
            // Each sector has a shoulder and a scalloped outer edge.
            // The older of the two cushions bears a capsule.
            let pod = usize::from(self.bears_pod());
            (CUSHIONS * 4 * n + 5 * pod, CUSHIONS * (1 + 3 * n) + 7 * pod)
        } else {
            (CUSHIONS * n, CUSHIONS * (1 + n))
        }
    }

    pub(super) fn moss(self, mesh: &mut Batch, ground: &Batch, vigor: f32) {
        let mut rnd = fate(self.seed ^ 0x83d0_c47f);
        let heading = rnd() * TAU;
        let spread = radial(heading).xz();
        let moist = smooth((self.moisture - self.dry + 0.24) / 0.95);
        let tip = Vec3::new(0.143, 0.144, 0.028).lerp(Vec3::new(0.042, 0.118, 0.021), moist)
            * (0.83 + 0.44 * rnd());
        let pod = Vec3::new(0.194, 0.079, 0.023).lerp(Vec3::new(0.38, 0.249, 0.053), rnd());
        let crown = 0.114 + 0.079 * rnd();
        let spacing = 0.87 + 0.24 * rnd();
        let detailed = self.lod < MOSS_DETAIL;
        let detail = smooth((MOSS_DETAIL - self.lod) / 2.6);

        for i in 0..CUSHIONS {
            // Offspring are smaller and slightly displaced. Scaling the
            // centre by growth, not by the LOD fade, avoids lateral drift.
            let q = self.root + spread * (i as f32 * spacing * crown * self.growth);
            let Some(y) = contact(ground, q) else {
                continue;
            };
            let mut shape = fate(self.seed ^ [0x3d54_b3a7, 0x699f_38c1][i]);
            let spread = if i == 0 {
                spread
            } else {
                radial(heading + 1.34 * shape() - 0.67).xz()
            };
            let phi = TAU * shape();
            let scale = (1. - 0.36 * i as f32) * vigor;
            let h = (0.022 + shape() * 0.013) * scale;
            let width = crown * scale;
            let across = 0.52 + 0.34 * shape();
            let center = Vec3::new(q.x, y + h, q.y);
            let bright = tip * (0.92 + 0.44 * shape());
            let start = mesh.positions.len() as u32;
            // Encode metre coordinates on the cap, keeping UV.x at
            // zero. The pod uses the plain, rigid material instead.
            let vertex = |mesh: &mut Batch, p: Vec3, color: Vec3| {
                let local = p.xz() - q;
                let u = 0.5 + 1.8 * local.dot(spread);
                let v = 0.010 + 0.032 * local.dot(spread.perp());
                mesh.vertex(p, color.extend(u).to_array(), Vec2::new(0., v));
            };
            vertex(mesh, center, bright);
            // Each shoulder collapses onto the centre-to-rim edge as
            // its extra triangles retire. Pigment follows the same blend.
            for j in 0..LOBES {
                let angle = phi + (j as f32 + 0.27 * shape()) * (TAU / LOBES as f32);
                let (s, c) = angle.sin_cos();
                let ray =
                    (spread * c - spread.perp() * (s * across)) * (width * (0.85 + 0.24 * shape()));
                let p = q + ray;
                let rim = Vec3::new(p.x, contact(ground, p).unwrap_or(y) - 0.18 * h, p.y);
                let base = tip * (0.21 + 0.18 * shape());
                let rise = 0.46 + 0.49 * shape();
                let fleck = 0.56 + 0.92 * shape();
                vertex(mesh, rim, base);
                if detailed {
                    let mid = q + ray * 0.56;
                    let shoulder =
                        Vec3::new(mid.x, contact(ground, mid).unwrap_or(y) + rise * h, mid.y);
                    vertex(
                        mesh,
                        center.lerp(rim, 0.56).lerp(shoulder, detail),
                        bright.lerp(base, 0.56).lerp(tip * fleck, detail),
                    );
                }
            }
            for j in 0..LOBES {
                let stride = if detailed { 2 } else { 1 };
                let a = start + 1 + j * stride;
                let b = start + 1 + (j + 1) % LOBES * stride;
                if detailed {
                    // Ease new rim points onto the straight edge of the
                    // coarse fan. The minimum radial factor of 0.74
                    // keeps every notch outside its shoulder at 0.56.
                    let at = |i: u32| Vec3::from_array(mesh.positions[i as usize]);
                    let mid = (at(a) + at(b)) * 0.5;
                    let skirt = if j % 2 == 0 { 0.74 } else { 1.06 } + 0.21 * shape();
                    let p = q + (mid.xz() - q) * skirt;
                    let edge = Vec3::new(p.x, contact(ground, p).unwrap_or(y) - 0.18 * h, p.y);
                    let rgb = |i: u32| Vec4::from_array(mesh.colors[i as usize]).truncate();
                    let color = (rgb(a) + rgb(b)) * 0.5;
                    let k = mesh.positions.len() as u32;
                    vertex(mesh, mid.lerp(edge, detail), color);
                    mesh.idx.extend([
                        start,
                        a + 1,
                        b + 1,
                        a + 1,
                        a,
                        k,
                        a + 1,
                        k,
                        b + 1,
                        b + 1,
                        k,
                        b,
                    ]);
                } else {
                    mesh.idx.extend([start, a, b]);
                }
            }
            if self.bears_pod() && i == 0 {
                // Seat both ends of the stalk in the same triangle,
                // including on the seam between two terrain levels.
                let j = self.seed % LOBES;
                let a = Vec3::from_array(mesh.positions[(start + 2 + 2 * j) as usize]);
                let b =
                    Vec3::from_array(mesh.positions[(start + 2 + 2 * ((j + 1) % LOBES)) as usize]);
                let root = center.lerp((a + b) * 0.5, 0.24);
                let edge = (b - a) * (0.019 * detail);
                // An inner triangle can bridge a terrain crease. Limit
                // the stalk's rise above the actual soil, including
                // 15 mm of lateral lean across a sloping bank.
                let clearance = root.y - contact(ground, root.xz()).unwrap_or(y);
                let headroom = ((0.072 - clearance) / 0.045).max(0.);
                let t = scale.min(headroom) * detail;
                let side = (b - a).normalize_or_zero();
                let forward = side.cross(Vec3::Y).normalize_or_zero();
                let stalk = root + (Vec3::Y * (0.014 + 0.012 * shape()) + forward * 0.004) * t;
                let urn = stalk + (Vec3::Y * 0.004 + forward * 0.005) * t;
                let j = mesh.positions.len() as u32;
                let neck = side * (0.00082 * t);
                for (position, colour) in [
                    (root - edge, pod * 0.48),
                    (root + edge, pod * 0.61),
                    (stalk - neck, pod * 0.95),
                    (stalk + neck, pod * 0.84),
                    (urn - neck * 3.1, pod * 1.18),
                    (urn + neck * 3.1, pod * 1.28),
                    (urn + forward * (0.006 * t), pod * 0.51),
                ] {
                    mesh.vertex(position, colour.extend(1.).to_array(), Vec2::ZERO);
                }
                mesh.idx
                    .extend([0, 1, 2, 2, 1, 3, 2, 3, 4, 4, 3, 5, 4, 5, 6].map(|i| j + i));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moss_colonises_damp_shade_without_displacing_wood_or_open_ground() {
        let mut green = 0;
        for seed in 0..4096 {
            let at = |cover, moisture, dry| debris(cover, 0.24, seed, false, moisture, dry);
            let wet = at(0.9, 0.8, 0.12);
            let dry = at(0.9, 0.8, 0.72);
            assert_ne!(dry, Herb::Moss);
            assert_ne!(at(0.9, -0.12, 0.12), Herb::Moss);
            assert_ne!(at(0.31, 0.8, 0.12), Herb::Moss);
            if wet == Herb::Moss {
                green += 1;
                assert_eq!(dry, Herb::Litter);
            } else {
                assert_eq!(wet, dry);
            }
        }
        assert!((740..1160).contains(&green));
    }

    fn cushion(seed: u32, ground: &Batch, lod: f32) -> Batch {
        let tuft = Tuft {
            root: Vec2::new(15., 0.03),
            herb: Herb::Moss,
            seed,
            dry: 0.19,
            moisture: 0.65,
            growth: 1.,
            rank: 0.12,
            lod,
        };
        let mut batch = Batch::default();
        tuft.emit(&mut batch, ground, 1.);
        assert_eq!(
            tuft.mesh_size(),
            (batch.idx.len() / 3, batch.positions.len())
        );
        assert!(
            batch
                .idx
                .iter()
                .all(|&i| (i as usize) < batch.positions.len())
        );
        assert!(
            batch
                .colors
                .iter()
                .flatten()
                .all(|x| (0.0..=1.).contains(x))
        );
        assert!(batch.uv.iter().all(|uv| uv[0] == 0.));
        batch
    }

    #[test]
    fn moss_follows_the_seam_and_keeps_its_material_separate_from_the_pod() {
        let mut ground = grid::plane();
        for [x, y, z] in &mut ground.positions {
            *y = 41. - 0.27 * *z + 0.44 * (*x - 15.).abs();
        }
        for seed in 0..96 {
            let mesh = cushion(seed, &ground, 1.);
            for (k, p) in mesh.positions.iter().enumerate() {
                let p = Vec3::from_array(*p);
                let dy = p.y - contact(&ground, p.xz()).unwrap();
                if (1 + 3 * LOBES as usize..8 + 3 * LOBES as usize).contains(&k) {
                    assert!((0.0..=0.074).contains(&dy));
                    assert_eq!(mesh.colors[k][3], 1.);
                    assert_eq!(mesh.uv[k], [0., 0.]);
                    continue;
                }
                let j = if k < 1 + 3 * LOBES as usize {
                    k
                } else {
                    k - (8 + 3 * LOBES as usize)
                };
                assert_eq!(j <= 2 * LOBES as usize && j % 2 == 0, dy > 0.);
                assert!((-0.007..=0.0351).contains(&dy));
                // Test the packed values reaching the fragment shader.
                let u = (mesh.colors[k][3] * 255.).round() / 255.;
                let v = (mesh.uv[k][1] * 65535.).round() / 65535.;
                assert!((0.05..=0.95).contains(&u) && (0.002..=0.018).contains(&v));
            }
            for tri in mesh.idx.as_chunks::<3>().0 {
                let [a, b, c] = tri.map(|i| Vec3::from_array(mesh.positions[i as usize]));
                let n = (b - a).cross(c - a);
                assert!(n.length_squared() > 1e-16);
                if mesh.uv[tri[0] as usize][1] > 0. {
                    assert!(n.y > 0.);
                }
            }
        }
    }

    #[test]
    fn moss_shoulders_retract_without_moving_the_outer_skirt() {
        let ground = grid::plane();
        for seed in 0..32 {
            let near = cushion(seed, &ground, MOSS_DETAIL - 0.001);
            let far = cushion(seed, &ground, MOSS_DETAIL);
            for i in 0..CUSHIONS {
                let a = i * (1 + 3 * LOBES as usize);
                let b = i * (1 + LOBES as usize);
                assert_eq!(near.positions[a], far.positions[b]);
                let centre = Vec3::from_array(far.positions[b]);
                for j in 0..LOBES as usize {
                    let ni = a + 1 + 2 * j;
                    let fi = b + 1 + j;
                    assert_eq!(near.positions[ni], far.positions[fi]);
                    assert_eq!(near.uv[ni], far.uv[fi]);
                    assert_eq!(near.colors[ni], far.colors[fi]);
                    let shoulder = Vec3::from_array(near.positions[ni + 1]);
                    let outer = Vec3::from_array(far.positions[fi]);
                    assert!(centre.lerp(outer, 0.56).distance(shoulder) < 1e-6);
                    let notch = Vec3::from_array(near.positions[a + 1 + 2 * LOBES as usize + j]);
                    let right = Vec3::from_array(far.positions[b + 1 + (j + 1) % LOBES as usize]);
                    assert!(outer.lerp(right, 0.5).distance(notch) < 1e-6);
                }
            }
        }
    }

    #[test]
    fn capsules_retire_before_the_last_shoulder_fade_can_collapse_their_faces() {
        let mut ground = grid::plane();
        for height in [35., 2800.] {
            for [_, y, _] in &mut ground.positions {
                *y = height;
            }
            for lod in [
                POD_DETAIL - 0.001,
                POD_DETAIL,
                5.38,
                5.39,
                5.399,
                MOSS_DETAIL,
            ] {
                for seed in 0..64 {
                    let mesh = cushion(seed, &ground, lod);
                    let mut pods = 0;
                    for tri in mesh.idx.as_chunks::<3>().0 {
                        let [a, b, c] = tri.map(|i| Vec3::from_array(mesh.positions[i as usize]));
                        assert!(
                            (b - a).cross(c - a).length_squared() > 0.,
                            "height={height} lod={lod} seed={seed} face={tri:?}"
                        );
                        pods += usize::from(mesh.uv[tri[0] as usize][1] == 0.);
                    }
                    assert_eq!(pods, if lod < POD_DETAIL { 5 } else { 0 });
                }
            }
        }
    }
}
