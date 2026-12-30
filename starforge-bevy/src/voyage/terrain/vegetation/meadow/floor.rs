//! Plants and fallen stems below the grass canopy. Their lifetimes are
//! independent of the tuft directly above them, including at the last LOD.
use super::*;
mod moss;

pub(super) const TREFOIL_DETAIL: f32 = 5.;
const STRAWS: usize = 3;

// Most sites collect only leaves. Occasional broken branches show through
// where the overhead canopy is dense but the herb layer has gaps. Keep
// this roll independent of the tuft range and of the local mesh budget.
pub(super) fn debris(
    cover: f32,
    stand: f32,
    seed: u32,
    needles: bool,
    moisture: f32,
    dry: f32,
) -> Herb {
    let chance = smooth((cover - 0.34) / 0.46) * (0.11 - 0.075 * stand);
    let roll = fate(seed ^ 0x4967_aee1)();
    // Carpets take hold along wet drip lines, with less competition in
    // gaps between the taller plants. Keep the woody population intact.
    let moss = 0.26
        * smooth((cover - 0.38) / 0.40)
        * smooth((moisture - 0.05) / 0.54)
        * (1. - smooth((dry - 0.20) / 0.41))
        * (1. - 0.45 * stand);
    if roll < chance * 0.14 && cover > 0.63 {
        Herb::Deadwood
    } else if roll < chance {
        Herb::Windfall
    } else if roll < chance + moss {
        Herb::Moss
    } else if needles {
        Herb::Needles
    } else {
        Herb::Litter
    }
}

impl Tuft {
    pub(super) fn floor_size(self) -> Option<(usize, usize)> {
        match self.herb {
            // Each stem supports three folded, notched leaflets.
            Herb::Trefoil if self.lod < TREFOIL_DETAIL => Some((28, 38)),
            Herb::Trefoil => Some((4, 9)),
            Herb::Moss => Some(self.moss_size()),
            // Six spans with four faces, two fracture caps and two stubs.
            Herb::Deadwood => {
                let shelves = self.brackets();
                Some((
                    6 * 8 + 2 * 5 + 2 * 5 + 15 * shelves,
                    7 * 5 + 4 * 6 + 13 * shelves,
                ))
            }
            // Only the largest chip needs a bevel around its crown.
            Herb::Gravel => Some((3 * 5 + 10, 3 * 6 + 5)),
            // Three folded lengths share the raised node at the fork.
            Herb::Windfall => Some((15, 14)),
            Herb::Needles | Herb::Thatch => Some((STRAWS * 3, STRAWS * 5)),
            Herb::Litter => Some((
                LITTER_LEAVES * self.litter_sides(),
                LITTER_LEAVES * (self.litter_sides() + 1),
            )),
            _ => None,
        }
    }

    pub(super) fn ground_cover(self, mesh: &mut Batch, ground: &Batch, vigor: f32) {
        match self.herb {
            Herb::Trefoil => self.trefoil(mesh, ground, vigor),
            Herb::Moss => self.moss(mesh, ground, vigor),
            Herb::Deadwood => self.log(mesh, ground, vigor),
            Herb::Gravel => self.gravel(mesh, ground, vigor),
            Herb::Windfall => self.windfall(mesh, ground, vigor),
            Herb::Needles | Herb::Thatch => self.thatch(mesh, ground, vigor),
            Herb::Litter => self.litter(mesh, ground, vigor),
            _ => unreachable!("tuft is not ground cover"),
        }
    }

    // A fallen, forked twig. All three ridges taper into the same buried
    // socket, even as the wood shrinks out of view. Sample the margins
    // separately so a fork spanning a crease follows both faces.
    fn windfall(self, mesh: &mut Batch, ground: &Batch, vigor: f32) {
        let Some(floor) = contact(ground, self.root) else {
            return;
        };
        let mut rnd = fate(self.seed);
        let angle = rnd() * TAU;
        let axis = radial(angle).xz();
        let bend = radial(angle + (rnd() - 0.5) * 0.73).xz();
        let turn = if rnd() < 0.5 { -1. } else { 1. };
        let spur = radial(angle + turn * (0.71 + 0.68 * rnd())).xz();
        let len = (0.34 + 0.62 * rnd()) * vigor;
        let r = len * (0.015 + 0.018 * rnd());
        let butt = self.root - axis * len * (0.37 + 0.23 * rnd());
        let end = self.root + bend * len * (0.33 + 0.28 * rnd());
        let broken = self.root + spur * len * (0.14 + 0.21 * rnd());

        let wet = smooth((self.moisture - self.dry + 0.64) / 0.94);
        let bark = Vec3::new(0.15, 0.082, 0.042).lerp(Vec3::new(0.061, 0.038, 0.021), wet)
            * (0.78 + 0.45 * rnd());
        let moss = bark.lerp(Vec3::new(0.069, 0.088, 0.021), wet * rnd());
        let heart = bark.lerp(Vec3::new(0.32, 0.182, 0.068), 0.31 + 0.63 * rnd());
        let j = mesh.positions.len() as u32;
        let mut point = |p: Vec2, rise: f32, color: Vec3, u, v| {
            let y = contact(ground, p).unwrap_or(floor) + r * rise;
            mesh.vertex(
                Vec3::new(p.x, y, p.y),
                color.extend(u).to_array(),
                Vec2::new(0., v),
            );
        };
        for (p, dir, scale, crest, v) in [
            (butt, axis, 1.15, bark * 1.37, 0.56),
            (self.root, axis, 0.87, moss * 1.54, 0.74),
            (end, bend, 0.36, bark * 1.59, 0.98),
        ] {
            let side = dir.perp() * r * scale;
            point(p - side, -0.11, bark * 0.46, 0.33, v);
            point(p, 1.63 * scale, crest, 0.5, v);
            point(p + side, -0.08, moss * 0.68, 0.67, v);
        }
        let side = spur.perp() * r;
        point(self.root - side * 0.57, -0.07, bark * 0.52, 0.37, 0.74);
        point(self.root + side * 0.57, -0.07, bark * 0.62, 0.63, 0.74);
        point(broken - side * 0.36, -0.03, bark * 0.71, 0.37, 0.93);
        point(broken + spur * r * 0.51, 0.76, heart, 0.5, 0.93);
        point(broken + side * 0.38, -0.04, bark * 0.73, 0.63, 0.93);
        for [a, b, c, d, e, f] in [
            [0, 1, 2, 3, 4, 5],
            [3, 4, 5, 6, 7, 8],
            [9, 4, 10, 11, 12, 13],
        ] {
            mesh.idx
                .extend([a, b, d, d, b, e, b, c, e, e, c, f].map(|i| j + i));
        }
        mesh.idx
            .extend([0, 2, 1, 6, 7, 8, 11, 12, 13].map(|i| j + i));
    }

    // Small bracket fungi grow together on damp wood. Keep their
    // count and mounting points independent of the viewer's distance.
    fn brackets(self) -> usize {
        let moist = smooth((self.moisture - self.dry + 0.19) / 0.64);
        let roll = fate(self.seed ^ 0xbae7_312a)();
        if roll < 0.14 * moist {
            3
        } else if roll < 0.54 * moist {
            2
        } else {
            0
        }
    }

    // A long, partly buried limb. Six short spans follow the ground
    // instead of bridging a hollow with a single straight beam. Keep
    // even the highest crest below the 74 mm step-over size of chips.
    fn log(self, mesh: &mut Batch, ground: &Batch, vigor: f32) {
        let Some(floor) = contact(ground, self.root) else {
            return;
        };
        let mut rnd = fate(self.seed ^ 0xb7cb_9c1d);
        let dir = radial(rnd() * TAU).xz();
        let side = dir.perp();
        // Sink the limb in place at the range limit. Scaling its length
        // would make one broken end slide a metre across the ground.
        let length = (1.26 + 1.44 * rnd()) * self.growth;
        let width = (0.061 + 0.065 * rnd()) * self.growth;
        let height = (0.048 + 0.022 * rnd()) * self.growth;
        let burial = 1.08 * (1. - vigor / self.growth);
        let crook = (rnd() - 0.5) * 0.29;
        let mut damage = fate(self.seed ^ 0xf65e_cc03);
        let mut decay = fate(self.seed ^ 0x9ccf_1523);
        let colony = decay() * 0.68 + 0.16;
        let shaded = if decay() < 0.5 { -1. } else { 1. };
        let scar = 1 + (damage() * 4.) as u32;
        let split_side = if damage() < 0.5 { -1. } else { 1. };
        let wet = smooth((self.moisture - self.dry + 0.64) / 0.94);
        let bark = Vec3::new(0.152, 0.078, 0.032).lerp(Vec3::new(0.061, 0.039, 0.021), wet)
            * (0.71 + 0.46 * rnd());
        let wood = Vec3::new(0.33, 0.193, 0.086).lerp(Vec3::new(0.113, 0.064, 0.032), wet);
        let moss = Vec3::new(0.075, 0.116, 0.026);
        let anchor = |q: Vec2, rise: f32| {
            Vec3::new(
                q.x,
                contact(ground, q).unwrap_or(floor) + height * (rise - burial),
                q.y,
            )
        };
        let first = mesh.positions.len() as u32;
        for i in 0..7 {
            let t = i as f32 / 6.;
            let u = t - 0.5;
            let bend = length * crook * 2. * u * u + width * (damage() - 0.5) * 0.29;
            let center = self.root + length * dir * u + side * bend;
            let warp = (damage() - 0.5) * 0.08;
            let girth = (1. - 0.46 * t) * (0.81 + 0.19 * rnd());
            // A connected moss colony spreads along the damp flank.
            let patch = 1. - smooth(((t - colony).abs() - 0.11) / 0.39);
            let patina = wet * (0.21 + 0.79 * patch) * (0.72 + 0.28 * rnd());
            // Bark at the broken ends projects beyond the pale heart.
            let split = if i == 0 {
                -1.
            } else if i == 6 {
                1.
            } else {
                0.
            };
            for (x, y, value) in [
                (-1., -0.31, 0.42),
                (-0.73, 0.62, 0.89),
                (-0.14, 1., 1.26),
                (0.59, 0.79, 1.08),
                (1., -0.29, 0.39),
            ] {
                let p = center + (side * x + dir * (split * rnd() * 0.67)) * width * girth;
                // A pale torn patch interrupts the grain on one flank.
                let peeled = (scar..=scar + 1).contains(&i) && x * split_side > 0.43 && y > 0.;
                let rise = y * girth * (0.76 + 0.24 * rnd());
                let reach = 0.92 + 0.21 * x * shaded - 0.32 * rnd();
                let surface = bark.lerp(moss, (patina * reach).min(1.));
                let colour = if peeled { wood } else { surface } * (value * (0.85 + 0.39 * rnd()));
                mesh.vertex(
                    anchor(p, rise),
                    colour.extend(0.5 + warp + 0.39 * x).to_array(),
                    Vec2::new(0., 0.56 + 0.42 * t),
                );
            }
            if i > 0 {
                for j in 0..4 {
                    let a = first + (i - 1) * 5 + j;
                    mesh.idx.extend([a, a + 1, a + 5, a + 5, a + 1, a + 6]);
                }
            }
        }
        // Duplicate the rims for the sharp change in normal at the
        // snapped ends. Each cap gets its own radial grain coordinates.
        for end in [0, 30] {
            let base = mesh.positions.len() as u32;
            let mut center = Vec3::ZERO;
            for (k, (x, y)) in [
                (-1., 0.),
                (-0.73, 0.62),
                (-0.14, 1.),
                (0.59, 0.79),
                (1., 0.),
            ]
            .into_iter()
            .enumerate()
            {
                let p = Vec3::from_array(mesh.positions[(first + end) as usize + k]);
                center += p;
                mesh.vertex(
                    p,
                    (wood * (0.64 + 0.34 * rnd()))
                        .extend(0.5 + x * 0.4)
                        .to_array(),
                    Vec2::new(0., 0.45 + y * 0.08),
                );
            }
            mesh.vertex(
                anchor(center.xz() * 0.2, if end == 0 { 0.29 } else { 0.16 }),
                wood.extend(0.5).to_array(),
                Vec2::new(0., 0.47),
            );
            for j in 0..5 {
                let a = base + j;
                let b = base + (j + 1) % 5;
                mesh.idx.extend(if end == 0 {
                    [base + 5, b, a]
                } else {
                    [base + 5, a, b]
                });
            }
        }
        // Two partly buried, opposing branch stubs leave raised knots.
        let near = 1 + (damage() * 3.) as u32;
        let far = 4 + (damage() * 2.) as u32;
        for (row, sign) in [(near, split_side), (far, -split_side)] {
            let start = Vec3::from_array(mesh.positions[(first + row * 5 + 2) as usize]);
            let axis = (side * sign + dir * (0.17 + rnd())).normalize();
            let span = axis.perp() * width * (0.76 + 0.55 * damage());
            let end = start.xz() + axis * length * (0.09 + 0.13 * rnd());
            let base = mesh.positions.len() as u32;
            for (q, scale, v, snapped) in [(start.xz(), 0.44, 0.56, false), (end, 0.27, 0.96, true)]
            {
                for (x, rise) in [(-1., -0.31_f32), (0., 1.11), (1., -0.25)] {
                    let mid = if x == 0. && !snapped {
                        start
                    } else {
                        anchor(q + span * x * scale, rise * scale)
                    };
                    let pigment = if x == 0. && snapped {
                        wood
                    } else {
                        bark * (0.42 + 0.64 * rise.max(0.))
                    };
                    mesh.vertex(
                        mid,
                        pigment.extend(0.5 + x * 0.39).to_array(),
                        Vec2::new(0., v),
                    );
                }
            }
            mesh.idx
                .extend([0, 1, 3, 3, 1, 4, 1, 2, 4, 4, 2, 5, 3, 4, 5].map(|i| base + i));
        }

        // Fan-shaped shelves emerge from an existing bark vertex.
        // Their two growth bands run to a scalloped cream margin.
        // Keep the same ground contact and burial as their support.
        let count = self.brackets();
        if count == 0 {
            return;
        }
        let mut fungus = fate(self.seed ^ 0x5371_e9da);
        let flank = if fungus() < 0.5 { -1. } else { 1. };
        let row = 1 + (fungus() * 3.) as u32;
        let attach = first + 5 * row + if flank < 0. { 1 } else { 3 };
        let heel = Vec3::from_array(mesh.positions[attach as usize]);
        for i in 0..count {
            let size = width * (0.79 + 0.47 * fungus()) * (1. - 0.21 * i as f32);
            // Pivot each shelf around its attachment. Translating only
            // the outer rim would fold the narrow end of the fan.
            let lean = 0.62 * (i as f32 - 0.5 * (count - 1) as f32);
            let outward = (side * flank + dir * lean).normalize();
            let across = -outward.perp();
            let rise = 0.47 - 0.118 * i as f32;
            let ochre = Vec3::new(0.27, 0.092, 0.031).lerp(Vec3::new(0.15, 0.063, 0.024), fungus());
            let rim = Vec3::new(0.46, 0.32, 0.17) * (0.71 + 0.27 * fungus());
            let start = mesh.positions.len() as u32;
            mesh.vertex(heel, (ochre * 0.43).extend(1.).to_array(), Vec2::ZERO);
            for j in 0..6 {
                let tangent = (j as f32 - 2.5) * 0.37;
                let length = (1. - 0.67 * tangent * tangent) * (0.87 + 0.21 * fungus());
                let ray = (across * tangent + outward * length) * size;
                let lifted = rise + (fungus() - 0.5) * 0.09;
                mesh.vertex(
                    anchor(heel.xz() + ray * 0.74, lifted),
                    ochre.extend(1.).to_array(),
                    Vec2::ZERO,
                );
                mesh.vertex(
                    anchor(heel.xz() + ray, lifted - 0.087),
                    rim.extend(1.).to_array(),
                    Vec2::ZERO,
                );
                if j > 0 {
                    let a = start + 2 * j - 1;
                    mesh.idx
                        .extend([start, a, a + 2, a, a + 1, a + 2, a + 2, a + 1, a + 3]);
                }
            }
        }
    }

    // Centimetre-scale gravel grades down from the inland fracture
    // mesh into the grain field. No wind, no new texture or draw call.
    fn gravel(self, mesh: &mut Batch, ground: &Batch, vigor: f32) {
        let Some(floor) = contact(ground, self.root) else {
            return;
        };
        let mut rnd = fate(self.seed ^ 0x304f_56c3);
        let axis = radial(TAU * rnd()).xz();
        let wet = smooth((self.moisture - self.dry + 0.51) / 0.91);
        let colour = Vec3::new(0.119, 0.131, 0.148).lerp(Vec3::new(0.224, 0.147, 0.080), rnd())
            * (1. - 0.55 * wet);
        for i in 0..3 {
            let q = self.root + axis * (0.081 * i as f32) + axis.perp() * ((rnd() - 0.5) * 0.18);
            let span = (0.019 + 0.033 * rnd()) * (1. - 0.24 * i as f32) * vigor;
            let h = span * (0.26 + 0.49 * rnd());
            let tone = colour * (0.69 + 0.52 * rnd());
            let first = mesh.positions.len() as u32;
            let offset = Vec2::new(rnd() - 0.5, rnd() - 0.5) * span * 0.32;
            let pos =
                |v: Vec2, k: f32| Vec3::new(v.x, contact(ground, v).unwrap_or(floor) + h * k, v.y);
            mesh.vertex(
                pos(q + offset, 1.),
                (tone * 1.21).extend(1.).to_array(),
                Vec2::ZERO,
            );
            let mut rim = [Vec2::ZERO; 5];
            for (j, v) in rim.iter_mut().enumerate() {
                let (s, c) = (TAU * (j as f32 + rnd() * 0.37) / 5.).sin_cos();
                *v = (axis * c - axis.perp() * (0.71 * s)) * span * (0.73 + 0.47 * rnd());
            }
            if i == 0 {
                for v in rim {
                    let p = pos(q + offset + v * 0.46, 0.63 + 0.24 * rnd());
                    mesh.vertex(
                        p,
                        (tone * (0.71 + 0.44 * rnd())).extend(1.).to_array(),
                        Vec2::ZERO,
                    );
                }
            }
            for (j, v) in rim.into_iter().enumerate() {
                let p = pos(q + v, -0.23);
                mesh.vertex(
                    p,
                    (tone * (0.32 + 0.36 * rnd())).extend(1.).to_array(),
                    Vec2::ZERO,
                );
                let a = first + 1 + j as u32;
                let b = first + 1 + (j as u32 + 1) % 5;
                mesh.idx.extend([first, a, b]);
                if i == 0 {
                    mesh.idx.extend([a, a + 5, b, b, a + 5, b + 5]);
                }
            }
        }
    }

    fn trefoil(self, mesh: &mut Batch, ground: &Batch, vigor: f32) {
        let mut rnd = fate(self.seed);
        let angle = rnd() * TAU;
        // Wet trefoils spread flatter blades. On dry patches they cup
        // their margins and close slightly along each leaflet's rib.
        let turgor = smooth((self.moisture - self.dry + 0.53) / 0.98);
        let tint = Vec3::new(0.113, 0.137, 0.026).lerp(Vec3::new(0.048, 0.133, 0.033), turgor)
            * (0.81 + 0.66 * rnd());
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
            let top = base + (Vec3::Y + (0.29 + 0.26 * phase) * dir) * len;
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
            let mut variation = fate(self.seed ^ [0xcb6b_5783, 0x021d_3b41][i]);
            for k in 0..3 {
                let yaw = angle + i as f32 + k as f32 * (TAU / 3.);
                let axis = radial(yaw + 0.19 * (variation() - 0.5));
                let cross = axis.cross(Vec3::Y);
                let lift = (0.27 + 0.19 * phase) * axis.dot(dir) + 0.14 - 0.19 * turgor;
                let axis = axis + Vec3::Y * lift;
                let radius = radius * (0.81 + 0.35 * variation());
                let breadth = 0.71 + 0.19 * turgor + 0.21 * variation();
                let twist = 0.46 * (variation() - 0.5);
                let fold = detail * (0.41 - 0.36 * turgor);
                let stripe = Vec3::new(0.168, 0.239, 0.082) * (0.81 + 0.41 * phase);
                let start = mesh.positions.len() as u32;
                let left = Vec4::new(0.94, 0.46, 0.14, 1.14);
                let right = Vec4::new(0.94, -0.46, 0.14, 1.26);
                let mut edge = |p: Vec4| {
                    let [u, v, h, light] = p.to_array();
                    let curl = h + v * twist + v.abs() * fold;
                    let offset = axis * u + cross * (v * breadth) + Vec3::Y * curl;
                    // A pale shoulder fades out along with its vertices.
                    let band = detail * smooth((v.abs() - 0.32) / 0.16);
                    let colour = (tint * light).lerp(stripe, 0.58 * band);
                    mesh.vertex(
                        top + offset * radius,
                        colour.extend(0.5 + v * 0.77).to_array(),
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
            if self.lod < TREFOIL_DETAIL {
                // A single flat stalk vanishes when seen edge-on. Fold
                // its foot into a V, then ease the ridge back onto the
                // original edge before the distant triangle takes over.
                let ridge = mesh.positions.len() as u32;
                mesh.vertex(
                    base - dir * (0.0019 * vigor * detail),
                    (tint * (0.42 + 0.23 * detail)).extend(0.5).to_array(),
                    Vec2::new(0., phase),
                );
                mesh.idx.extend([j, ridge, j + 2, ridge, j + 1, j + 2]);
            } else {
                mesh.idx.extend([j, j + 1, j + 2]);
            }
        }
    }

    // Broken grasses and shed needles lodge across the slope. Sample
    // both margins of each kink so even a narrow crease stays covered.
    fn thatch(self, mesh: &mut Batch, ground: &Batch, vigor: f32) {
        let mut rnd = fate(self.seed);
        let angle = rnd() * TAU;
        let needles = self.herb == Herb::Needles;
        // Many pine needles fall as pairs, with their shallow sheath
        // still attached. Elsewhere keep loose blades and snapped straw.
        let mut bundle = fate(self.seed ^ 0x4cb6_f158);
        let pair = needles && bundle() < 0.62;
        let opening = 0.11 + 0.38 * bundle();
        let sheath = self.root + Vec2::new(bundle() - 0.5, bundle() - 0.5) * 0.23;
        let soaked = smooth((self.moisture - self.dry + 0.46) / 0.97);
        for i in 0..STRAWS {
            let bound = pair && i < 2;
            let yaw = 1.72 * (rnd() - 0.5);
            let loose = self.root + Vec2::new(rnd() - 0.5, rnd() - 0.5) * 0.32;
            let (dir, a) = if bound {
                (radial(angle + (i as f32 - 0.5) * opening).xz(), sheath)
            } else {
                (radial(angle + yaw).xz(), loose)
            };
            let width =
                dir.perp() * ((0.004 + 0.006 * rnd()) * vigor) * if needles { 0.37 } else { 1. };
            let len = (0.12 + 0.23 * rnd()) * vigor * if needles { 0.51 } else { 1. };
            let tip = a + dir * len;
            let bow = if bound {
                (i as f32 - 0.5) * (0.46 + 2.2 * rnd())
            } else {
                (rnd() - 0.5) * 8.
            };
            let b = a.lerp(tip, 0.56) + width * bow;
            let tint = if needles {
                Vec3::new(0.065, 0.049, 0.008).lerp(Vec3::new(0.23, 0.101, 0.027), rnd())
            } else {
                Vec3::new(0.141, 0.076, 0.019).lerp(Vec3::new(0.36, 0.264, 0.093), rnd())
            };
            // Saturated thatch lies flatter and takes a darker stain.
            let tint = tint * (1. - 0.39 * soaked);
            let arch = len
                * (0.047 + 0.128 * rnd())
                * (1. - 0.59 * soaked)
                * if needles { 0.45 } else { 1. };
            // Draw all random values before probing the surface so a
            // missing root on a tile edge never re-rolls adjacent stems.
            let Some(floor) = contact(ground, a) else {
                continue;
            };
            let j = mesh.positions.len() as u32;
            for (p, dy, light) in [
                (a - width, -0.001 * vigor, 0.62),
                (a + width, -0.001 * vigor, 0.58),
                (b - width * 0.78, arch, 0.88),
                (b + width * 0.78, arch * 0.79, 0.71),
                (tip, 0.002 * vigor * (1. - 0.59 * soaked), 1.05),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folded_stalk_survives_an_edge_on_view_and_collapses_into_its_far_base() {
        let ground = grid::plane();
        for seed in 0..32 {
            let emit = |lod| {
                let mut mesh = Batch::default();
                let tuft = Tuft {
                    root: Vec2::ZERO,
                    rank: 0.1,
                    growth: 1.,
                    dry: 0.23,
                    moisture: 0.6,
                    herb: Herb::Trefoil,
                    lod,
                    seed,
                };
                tuft.emit(&mut mesh, &ground, 1.);
                assert_eq!(tuft.mesh_size(), (mesh.idx.len() / 3, mesh.positions.len()));
                mesh
            };
            let near = emit(2.);
            let retract = emit(TREFOIL_DETAIL - 0.001);
            for j in [0, 19] {
                let [left, right, top, ridge] =
                    [j, j + 1, j + 2, j + 18].map(|k| Vec3::from_array(near.positions[k]));
                let n = (ridge - left).cross(top - left);
                let m = (right - ridge).cross(top - ridge);
                for i in 0..32 {
                    let view = radial(TAU * i as f32 / 32.);
                    assert!(n.dot(view).abs() + m.dot(view).abs() > 0.00009);
                }
                assert_eq!(near.uv[j + 18], near.uv[j]);
                let [l, r, c] = [j, j + 1, j + 18].map(|k| Vec3::from_array(retract.positions[k]));
                assert!(c.distance(l.lerp(r, 0.5)) < 1e-6);
            }
        }
    }

    #[test]
    fn wet_litter_settles_in_place_and_shed_needle_pairs_share_their_sheath() {
        let ground = grid::plane();
        let mut pairs = 0;
        for seed in 0..128 {
            for herb in [Herb::Thatch, Herb::Needles] {
                let emit = |moisture| {
                    let mut mesh = Batch::default();
                    Tuft {
                        root: Vec2::ZERO,
                        rank: 0.12,
                        growth: 1.,
                        dry: 0.24,
                        moisture,
                        herb,
                        lod: 1.,
                        seed,
                    }
                    .emit(&mut mesh, &ground, 1.);
                    mesh
                };
                let dry = emit(-1.);
                let wet = emit(1.);
                let pos = |i: usize| Vec3::from_array(dry.positions[i]);
                let a = pos(0).lerp(pos(1), 0.5);
                let b = pos(5).lerp(pos(6), 0.5);
                if a.distance(b) < 1e-6 {
                    assert_eq!(herb, Herb::Needles);
                    assert!((pos(4) - a).cross(pos(9) - b).length() > 0.0003);
                    pairs += 1;
                }
                for i in 0..STRAWS * 5 {
                    let q = Vec3::from_array(wet.positions[i]);
                    assert_eq!(pos(i).xz(), q.xz());
                    assert!(wet.colors[i][0] < dry.colors[i][0]);
                    if i % 5 >= 2 {
                        assert!(q.y < pos(i).y);
                        assert!(q.y > contact(&ground, q.xz()).unwrap());
                    }
                }
            }
        }
        assert!((55..=103).contains(&pairs));
    }

    #[test]
    fn windfall_is_local_to_stands_and_more_visible_in_bare_gaps() {
        let count = |cover, stand| {
            (0..4096)
                .filter(|&seed| debris(cover, stand, seed, false, 0., 0.31) == Herb::Windfall)
                .count()
        };
        assert_eq!(count(0.3, 0.), 0);
        let crowded = count(0.9, 1.);
        let open = count(0.9, 0.);
        assert!(crowded > 0 && open > crowded && open < 4096 / 6);
        let fallen = (0..4096)
            .filter(|&seed| debris(0.91, 0., seed, false, 0., 0.31) == Herb::Deadwood)
            .count();
        assert!(fallen > 0 && fallen < open / 3);
        for seed in 0..128 {
            let litter = debris(0.91, 0.28, seed, false, 0., 0.31);
            let needles = debris(0.91, 0.28, seed, true, 0., 0.31);
            match litter {
                Herb::Windfall | Herb::Deadwood => assert_eq!(needles, litter),
                Herb::Litter => assert_eq!(needles, Herb::Needles),
                _ => panic!("unexpected forest floor species"),
            }
        }
    }

    #[test]
    fn wood_and_chips_are_static_and_shallow_over_a_ring_seam() {
        let mut ground = grid::plane();
        for [x, y, z] in &mut ground.positions {
            *y = 53. + 0.42 * (*x - 15.).abs() - 0.23 * *z;
        }
        for herb in [Herb::Deadwood, Herb::Gravel] {
            for seed in 0..64 {
                let emit = |rank, lod| {
                    let mut mesh = Batch::default();
                    let tuft = Tuft {
                        root: Vec2::new(15., -0.03),
                        rank,
                        lod,
                        moisture: if seed % 2 == 0 { -0.2 } else { 0.82 },
                        growth: 1.,
                        dry: 0.31,
                        herb,
                        seed,
                    };
                    tuft.emit(&mut mesh, &ground, 1.);
                    assert_eq!(tuft.mesh_size(), (mesh.idx.len() / 3, mesh.positions.len()));
                    assert_eq!(mesh.colors.len(), mesh.positions.len());
                    assert_eq!(mesh.uv.len(), mesh.positions.len());
                    assert!(
                        mesh.uv
                            .iter()
                            .all(|&[u, v]| u == 0. && (0.0..=1.).contains(&v))
                    );
                    assert!(mesh.colors.iter().flatten().all(|c| (0.0..=1.).contains(c)));
                    assert!(
                        mesh.idx
                            .iter()
                            .all(|&i| (i as usize) < mesh.positions.len())
                    );
                    mesh.positions
                };
                let full = emit(0.2, 2.);
                assert_eq!(full, emit(0.2, 10.));
                let mut buried = false;
                let mut crest = false;
                for (p, q) in full.into_iter().zip(emit(0.87, 13.)) {
                    let p = Vec3::from_array(p);
                    let q = Vec3::from_array(q);
                    let height = p.y - contact(&ground, p.xz()).unwrap();
                    assert!(
                        (-0.024..=0.074).contains(&height),
                        "{herb:?} {seed} {height}"
                    );
                    buried |= height < 0.;
                    crest |= height > 0.004;
                    if herb == Herb::Deadwood {
                        assert_eq!(q.xz(), p.xz());
                        assert!(q.y < p.y);
                    }
                }
                assert!(buried && crest);
            }
        }
    }

    #[test]
    fn torn_margins_collapse_onto_the_same_leaf_before_removal() {
        let ground = grid::plane();
        for seed in 0..24 {
            let emit = |lod| {
                let mut mesh = Batch::default();
                let tuft = Tuft {
                    root: Vec2::new(2., 0.04),
                    rank: 0.15,
                    lod,
                    moisture: 0.28,
                    growth: 1.,
                    dry: 0.1,
                    herb: Herb::Litter,
                    seed,
                };
                tuft.emit(&mut mesh, &ground, 1.);
                assert_eq!(tuft.mesh_size(), (mesh.idx.len() / 3, mesh.positions.len()));
                mesh
            };
            let fine = emit(DETAIL_RANGE - 0.001);
            let coarse = emit(DETAIL_RANGE);
            for leaf in 0..LITTER_LEAVES {
                let a = leaf * (1 + 2 * LITTER_SIDES);
                let b = leaf * (1 + LITTER_SIDES);
                assert_eq!(fine.positions[a], coarse.positions[b]);
                for j in 0..LITTER_SIDES {
                    let v = a + 1 + 2 * j;
                    let w = b + 1 + j;
                    assert_eq!(fine.positions[v], coarse.positions[w]);
                    assert_eq!(fine.uv[v], coarse.uv[w]);
                    assert_eq!(fine.colors[v], coarse.colors[w]);
                    let start = Vec3::from_array(coarse.positions[w]);
                    let end = Vec3::from_array(coarse.positions[b + 1 + (j + 1) % LITTER_SIDES]);
                    assert!(
                        Vec3::from_array(fine.positions[v + 1]).distance((start + end) * 0.5)
                            < 1e-6
                    );
                }
            }
        }
    }

    #[test]
    fn windfall_follows_a_crease_and_fades_toward_its_fixed_fork() {
        let mut ground = grid::plane();
        for [x, y, z] in &mut ground.positions {
            *y = 53. + 0.42 * (*x - 15.).abs() - 0.23 * *z;
        }
        for seed in 0..32 {
            let tuft = Tuft {
                root: Vec2::new(15., -0.03),
                rank: 0.12,
                lod: 3.,
                moisture: 0.2,
                growth: 1.,
                dry: 0.31,
                herb: Herb::Windfall,
                seed,
            };
            let emit = |growth, lod| {
                let mut mesh = Batch::default();
                Tuft {
                    growth,
                    lod,
                    ..tuft
                }
                .emit(&mut mesh, &ground, 1.);
                assert_eq!(tuft.mesh_size(), (mesh.idx.len() / 3, mesh.positions.len()));
                assert!(
                    mesh.uv
                        .iter()
                        .all(|&[u, v]| u == 0. && (0.56..=0.98).contains(&v))
                );
                assert!(
                    mesh.idx
                        .iter()
                        .all(|&i| (i as usize) < mesh.positions.len())
                );
                mesh.positions
            };
            let full = emit(1., 3.);
            assert_eq!(full, emit(1., 8.));
            for (i, (p, q)) in full.iter().zip(emit(0.25, 3.)).enumerate() {
                let p = Vec3::from_array(*p);
                let q = Vec3::from_array(q);
                let above = |p: Vec3| p.y - contact(&ground, p.xz()).unwrap();
                assert_eq!(above(p) > 0., matches!(i, 1 | 4 | 7 | 12));
                assert!(tuft.root.lerp(p.xz(), 0.25).distance(q.xz()) < 0.00001);
                assert!((above(q) - above(p) * 0.25).abs() < 0.00001);
            }
        }
    }

    #[test]
    fn damp_limbs_keep_fruiting_shelves_attached_to_the_bark() {
        let ground = grid::plane();
        let wet = (0..128)
            .map(|seed| Tuft {
                root: Vec2::ZERO,
                rank: 0.15,
                lod: 1.,
                moisture: 0.98,
                growth: 1.,
                dry: 0.08,
                herb: Herb::Deadwood,
                seed,
            })
            .find(|t| t.brackets() == 3)
            .unwrap();
        let dry = Tuft {
            moisture: -0.8,
            dry: 0.9,
            ..wet
        };
        assert_eq!(dry.brackets(), 0);
        let mut mesh = Batch::default();
        wet.emit(&mut mesh, &ground, 1.);
        assert_eq!(wet.mesh_size(), (mesh.idx.len() / 3, mesh.positions.len()));
        assert!(
            mesh.idx
                .iter()
                .all(|&i| (i as usize) < mesh.positions.len())
        );
        for tri in mesh.idx[3 * dry.mesh_size().0..].as_chunks::<3>().0 {
            let [a, b, c] = tri.map(|i| Vec3::from_array(mesh.positions[i as usize]));
            assert!((b - a).cross(c - a).y > 0.);
        }
        for i in 0..3 {
            let heel = mesh.positions[dry.mesh_size().1 + 13 * i];
            assert!(mesh.positions[..35].contains(&heel));
        }
        let mut far = Batch::default();
        Tuft { lod: 8., ..wet }.emit(&mut far, &ground, 1.);
        assert_eq!(far.positions, mesh.positions);
    }
}
