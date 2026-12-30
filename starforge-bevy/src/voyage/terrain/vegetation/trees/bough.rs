//! Persistent branch orders. Build the eleven woody axes first, then
//! their lateral sprays. Children read the actual parent, including its
//! current bend, without resampling a coarser tree or allocating a graph.
use super::*;

pub(super) const LIMBS: u32 = 11;
const BENDS: u32 = 4;
const SPURS: u32 = LIMBS - BENDS;

#[derive(Clone, Copy, Default)]
struct Limb {
    turn: f32,
    level: f32,
    side: f32,
    spur: Vec3,
    back: Vec3,
    elbow: Vec3,
}

struct Growth {
    phase: f32,
    hand: f32,
    offset: f32,
    spreading: bool,
}

impl Growth {
    fn new(seed: u32, kind: Species) -> Self {
        Self {
            phase: TAU * lane(seed, 242),
            hand: if lane(seed, 243) < 0.5 { -1. } else { 1. },
            offset: lane(seed, 244),
            spreading: matches!(
                kind,
                Species::Oak | Species::Fig | Species::Kapok | Species::Acacia | Species::StonePine
            ),
        }
    }

    // Spruce and larch put down successive whorls on one straight
    // leader. Visit different years before returning to the opposite
    // flank of the same year, even when only four arms remain.
    fn leader(&self, tree: Tree, index: u32, k: u32) -> (f32, f32) {
        use Species::*;
        let jitter = lane(k, 1) - 0.5;
        let bud = lane(k, 3);
        let (angle, level) = match tree.kind {
            Spruce | Larch => {
                let years = if tree.kind == Spruce { 8 } else { 10 };
                let rank = index % years;
                // Keep the sparse last whorl off the oldest, widest
                // boughs. The first year's extra spur carries the low fan.
                let year = (rank * 3 + (self.offset * 3.) as u32) % years;
                let count = (BRANCHES - SPURS - rank).div_ceil(years);
                let step = TAU * (index / years) as f32 / count as f32;
                let whorl = rank as f32 * 2.39996 + lane(tree.seed, 260 + year) * 0.82;
                (
                    whorl + step + jitter * 0.42,
                    ((year as f32 + bud) / years as f32).min(1. - f32::EPSILON),
                )
            }
            _ => {
                // The handedness, first fork and height sequence are
                // independent of lean and of the prevailing crown gap.
                let stride = if self.spreading {
                    3. / LIMBS as f32
                } else {
                    0.56984
                };
                (
                    index as f32 * 2.39996 + jitter * if self.spreading { 0.67 } else { 0.92 },
                    (self.offset + stride * index as f32 + 0.085 * bud).fract(),
                )
            }
        };
        (self.phase + self.hand * angle, level)
    }
}

impl Species {
    // Fraction of total height between the crotch and the leafy end.
    // Spreading trees fork well below their leafy floor. The slender
    // fastigiate cypress carries long upright limbs close to the bole.
    fn ascent(self, t: f32, floor: f32, primary: bool, k: u32) -> f32 {
        use Species::*;
        let vigor = lane(k, 71);
        let rise = match self {
            Spruce => -0.025 + 0.052 * t,
            Larch => -0.012 + 0.069 * t,
            Cypress => 0.126 + 0.086 * vigor,
            Aspen => 0.076 + 0.079 * vigor,
            Oak => 0.087 + 0.146 * t,
            StonePine => 0.057 + 0.156 * t,
            Acacia => 0.046 + 0.105 * t,
            Kapok => 0.075 + 0.139 * t,
            Fig => 0.044 + 0.128 * t,
        };
        let crown = floor + (1. - floor) * t;
        let exposed = if primary && self == StonePine {
            (0.38 + 0.14 * vigor) * floor
        } else if primary {
            (0.21 + 0.19 * vigor) * floor
        } else {
            0.
        };
        (rise + exposed).min(crown - 0.067)
    }
}

// A local frame also works on steep leaders. Keeping the section
// perpendicular to the midrib avoids shearing a rolled spray or
// turning a drooping tip back through the preceding fold.
#[derive(Clone, Copy)]
struct Frame {
    along: Vec3,
    side: Vec3,
    up: Vec3,
}

impl Frame {
    fn new(axis: Vec3, across: Vec3) -> Self {
        let along = axis.normalize_or(Vec3::Y);
        let side = axis.cross(Vec3::Y).normalize_or(across);
        Self {
            along,
            side,
            up: side.cross(along),
        }
    }

    // Unit forward coefficient guarantees both vectors have nonzero
    // length, including for a vertical parent. Compute the yaw separately
    // so both normalizations can proceed independently.
    fn shoot(self, lateral: f32, rise: f32) -> Self {
        let forward = Vec3::Y.cross(self.side);
        let side = (self.side - forward * lateral).normalize();
        let along = (forward + self.side * lateral + Vec3::Y * rise).normalize();
        Self {
            side,
            along,
            up: side.cross(along),
        }
    }

    fn rolled(self, angle: f32) -> (Vec3, Vec3) {
        let (sin, cos) = angle.sin_cos();
        (
            self.side * cos + self.up * sin,
            self.up * cos - self.side * sin,
        )
    }
}

impl Tree {
    pub(super) fn boughs<const MEASURE: bool>(
        self,
        mesh: &mut Batch,
        bounds: &mut CrownBounds,
        bole: &Bole,
        height: f32,
        width: f32,
        stem_radius: f32,
        bark: Vec3,
        tint: Vec3,
        distant: f32,
    ) {
        let branches = self.branch_count();
        if branches == 0 {
            return;
        }
        let Tree {
            seed,
            kind,
            root,
            lod,
            ..
        } = self;
        let Bole {
            bearing,
            floor,
            axis,
            radius,
            ..
        } = *bole;
        let span = 1. - floor;
        let half = height * span * 0.5;
        let habit = kind.habit();
        let needle = kind.needle();
        let flush = kind.flush();
        let growth = Growth::new(seed, kind);
        let mut limbs = [Limb::default(); LIMBS as usize];
        let depth = if needle {
            0.79 - 0.17 * distant
        } else {
            1. - 0.21 * smooth((lod - 45.) / 45.)
        };
        let forks = self.forks().min(branches);
        let split = smooth((63. - lod) / 28.);
        let exposure_bias = 0.08 + 0.14 * lane(seed, 59);
        let damage = smooth((lane(seed, 65) - 0.31) / 0.69);
        for i in 0..branches {
            let k = scramble(seed.wrapping_add(i * 53 + 151));
            let daughter = i >= LIMBS && (growth.spreading || i < LIMBS + SPURS);
            let (turn, level, heel) = if daughter {
                let parent = limbs[(i % LIMBS) as usize];
                let (socket, side) = match i / LIMBS {
                    1 => (parent.spur, parent.side),
                    2 => (parent.elbow, -parent.side),
                    _ => (parent.back, parent.side * 1.52),
                };
                let fork = side * (0.51 + 0.51 * lane(k, 1));
                // Reflect the growth level at both ends so a low branch
                // never wraps around to emerge at the top of the crown.
                let delta = if growth.spreading { 0.48 } else { 0.18 };
                let t = parent.level + (lane(k, 3) - 0.45) * delta;
                (parent.turn + fork, 1. - (1. - t.abs()).abs(), Some(socket))
            } else {
                let rank = if i >= LIMBS { i - SPURS } else { i };
                let (turn, level) = growth.leader(self, rank, k);
                (turn, level, None)
            };
            let dir = radial(turn);
            let across = dir.cross(Vec3::Y);
            let (t, spread) = crown_profile(kind, level, lane(k, 51));
            let taper = 1. - habit.taper * t * 0.94;
            let shape = (0.70 + 0.30 * (t * std::f32::consts::PI).sin()).lerp(1., habit.taper);
            let exposure = dir.dot(bearing) * exposure_bias;
            let gap = smooth((-dir.dot(bearing) - 0.60) * 2.5) * damage;
            let reach = width
                * shape
                * taper
                * spread
                * (1. - 0.43 * gap)
                * (0.78 + lane(k, 2) * 0.41 + exposure);
            let range = branch_reach(i);
            let strength = smooth((range - lod) / (0.43 * range));
            let line = floor + span * (0.087 + 0.86 * t);
            let primary = i < 2 && habit.taper < SPIRE;
            let center = root + axis * line;
            let half_height = half * (0.26 + lane(k, 4) * 0.19) * taper;
            let r = width * (if needle { 0.36 } else { 0.45 } + 0.15 * lane(k, 5)) * taper;
            let weight = lane(k, 19) - 0.5;
            let droop = match kind {
                Species::Spruce => (0.21 * t - 0.26 + 0.26 * weight) * reach,
                Species::Larch => (0.16 * t - 0.14 + 0.33 * weight) * reach,
                Species::Cypress => (0.12 + 0.20 * weight) * half_height,
                Species::Acacia => weight * half_height * 0.42,
                Species::StonePine => (0.12 + weight * 0.57) * half_height,
                Species::Fig => (weight - 0.11) * half_height,
                _ => weight * half_height * 1.04,
            };
            let far = center
                + dir * reach * (1.12 + 0.17 * lane(k, 37))
                + Vec3::Y * droop.max(height * (0.077 - line));
            let heel = if let Some(p) = heel {
                p
            } else {
                // Retract the scaffolding into the stem as wood thins.
                // Surviving daughter sprays follow the moving sockets all
                // the way to the bole instead of hovering over a gap.
                let range = if primary {
                    244.
                } else if i < 5 {
                    114.
                } else {
                    63.
                };
                let support = smooth((range - lod) / (range * 0.37));
                let lift =
                    kind.ascent(t, floor, primary, k) * if growth.spreading { support } else { 1. };
                let fork = bole.joint(height, (line - lift).max(0.065));
                if i < LIMBS && (i < forks || i + LIMBS < branches) {
                    let umbrella = kind == Species::StonePine;
                    let end = center + (far - center) * if umbrella { 0.69 } else { 0.53 };
                    let tip = fork.lerp(end, support);
                    let bend = i < BENDS && lod < 63.;
                    let elbow = if bend {
                        let sway = (lane(k, 34) - 0.5) * 0.39;
                        let pivot = if umbrella { 0.61 } else { 0.42 };
                        let p = fork.lerp(tip, pivot + 0.22 * lane(k, 33));
                        let up = Frame::new(tip - fork, across).up;
                        tip.lerp(p + (across * sway + up * flush.elbow) * reach, split)
                    } else {
                        tip
                    };
                    let join = fork.lerp(elbow, 0.58 + 0.34 * lane(k, 14));
                    let side = if lane(k, 16) < 0.5 { -1. } else { 1. };
                    let spur = if i < SPURS && lod < 63. {
                        let lift = (lane(k, 15) - 0.32) * 0.32;
                        let branch = dir * 0.16 + across * (side * 0.23) + Vec3::Y * lift;
                        join + branch * reach * split
                    } else {
                        join
                    };
                    limbs[i as usize] = Limb {
                        level,
                        turn,
                        side,
                        spur,
                        elbow,
                        back: fork.lerp(elbow, 0.39 + 0.27 * lane(k, 35)),
                    };
                    if i < forks {
                        let thickness = stem_radius * support;
                        let neck = thickness
                            * (0.12 * smooth((114. - lod) / 35.)
                                + if bend { 0.19 * split } else { 0. });
                        let girth = thickness * (if primary { 0.74 } else { 0.61 } - 0.37 * t);

                        if MEASURE {
                            bounds.wood(fork, elbow, girth, neck);
                            if bend {
                                bounds.wood(elbow, tip, neck, 0.);
                            }
                        } else {
                            timber(
                                mesh,
                                [fork, elbow],
                                girth,
                                neck,
                                3,
                                bark,
                                Bark::Limb(k),
                                bend.then_some((tip, split)),
                            );
                        }
                        if lod < 63. && i < SPURS {
                            let r = thickness * 0.21 * split;
                            if MEASURE {
                                bounds.wood(join, spur, r, 0.);
                            } else {
                                timber(
                                    mesh,
                                    [join, spur],
                                    r,
                                    0.,
                                    3,
                                    bark * 0.83,
                                    Bark::Limb(!k),
                                    None,
                                );
                            }
                        }
                    }
                    if umbrella && primary {
                        elbow.lerp(tip, 0.36)
                    } else if growth.spreading {
                        fork.lerp(
                            elbow,
                            if primary {
                                0.88
                            } else {
                                0.48 + 0.24 * lane(k, 41)
                            },
                        )
                    } else {
                        fork
                    }
                } else {
                    fork
                }
            };
            // New growth favours the exposed side of each crown. Deep
            // layers retain cooler pigments rather than dimming uniformly.
            let light = smooth(0.14 + 0.68 * t + exposure + 0.24 * (lane(k, 6) - 0.5));
            let young = if needle {
                Vec3::new(1.18, 1.09, 0.84)
            } else {
                Vec3::new(1.29, 1.14, 0.72)
            };
            let pigment = Vec3::new(0.76, 0.94, 1.12).lerp(young, light);
            let leaves = tint * pigment * (0.71 + 0.43 * t + 0.33 * lane(k, 6));
            // Older sheltered boughs flex less than the sunlit tips.
            // Carry exactly the same weight into all three shoot sockets.
            let tip_flex = strength.sqrt() * (0.78 + light * 0.22);

            let frame = Frame::new(far - heel, across);
            let run = (far - heel) * strength;
            let clearance = (heel.y.min(far.y) - root.y).max(0.);
            let roll = (lane(k, 28) - 0.5)
                * if needle { 1.17 } else { 1.36 }
                * flush.roll
                * smooth(clearance / (1.34 * r));
            let (flank, normal) = frame.rolled(roll);
            let edge = flank * r * strength * if needle { 1.60 } else { 1.23 };
            let loft = (half_height * depth).min((far - heel).length() * 0.47);
            let high = normal * loft.min(0.46 * clearance) * strength;
            let sockets = {
                let start = mesh.positions.len() as u32;
                let [u, v, x, y] = if needle { leaf::WHORL } else { leaf::BOUGH };
                // Keep the middle of the heel edge rigid on its supporting
                // wood. Vary both shoulder stations along the spray, never
                // the UVs where younger shoots plug into that edge.
                // Bow the leading edge and sweep one side of the fork
                // forward. A rectangular outer edge reads as a flat sheet,
                // particularly with low-resolution needle silhouettes.
                let sweep = lane(k, 39) - 0.5;
                let base = edge * (0.71 + 0.31 * lane(k, 29));
                let end =
                    edge * (0.52 + 0.25 * lane(k, 30)) + high * sweep * 0.38 + run * (sweep * 0.38);
                let neck =
                    heel + run * (0.49 + 0.06 * lane(k, 32)) + high * (0.18 + 0.24 * lane(k, 31));
                let ridge =
                    heel + run * (0.61 + 0.11 * lane(k, 23)) + high * (0.36 + 0.38 * lane(k, 21));
                let drop = heel + run - high * if needle { 0.48 } else { 0.29 };
                let [ns, nt] = leaf::neck(needle);
                let hang = if kind == Species::Spruce {
                    0.23 * (1. - t)
                } else {
                    0.
                };
                let left = ridge - edge * 0.45 - high * (hang + 0.04 + 0.32 * lane(k, 42));
                let right = ridge + edge * 0.47 - high * (hang + 0.03 + 0.34 * lane(k, 43));
                let [[ls, lt], [rs, rt]] = leaf::shoulders(needle);
                let points = [
                    (heel - base, 0.55, 0., 1., 0.),
                    (heel + base, 0.61, 1., 1., 0.),
                    (drop - end, 0.94, 0., 0., 0.98),
                    (drop + end, 0.91, 1., 0., 1.),
                    (neck, 0.98, ns, nt, 0.77),
                    (left, 1.19, ls, lt, 0.77),
                    (right, 1.15, rs, rt, 0.77),
                ];
                if MEASURE {
                    for (point, ..) in points {
                        bounds.include(point);
                    }
                } else {
                    // Offset the pigments of the two shoulders, keeping
                    // cooler sky light near the recessed branch collar.
                    let slant = across.dot(bearing) * 0.27 + roll * 0.17;
                    let shade = Vec3::new(0.67, 0.83, 1.01);
                    for (p, light, s, t, flex) in points {
                        let uv = if needle {
                            Vec2::new(x.lerp(u, t), v.lerp(y, s))
                        } else {
                            Vec2::new(u.lerp(x, s), v.lerp(y, t))
                        };
                        let layer = shade.lerp(Vec3::ONE, 1. - t * t);
                        let facing = 1. + (s - 0.5) * slant;
                        mesh.vertex(
                            p,
                            (leaves * layer * (light * facing))
                                .extend(flex * tip_flex)
                                .to_array(),
                            uv,
                        );
                    }
                    mesh.idx.extend(
                        [
                            0, 1, 4, 0, 4, 5, 0, 5, 2, 1, 3, 6, 1, 6, 4, 2, 5, 3, 3, 5, 6, 4, 6, 5,
                        ]
                        .map(|i| start + i),
                    );
                }
                // Nonlinear wind moves the midpoint of a deformed edge
                // differently from a vertex at the original midpoint.
                // Use exact parent vertices for all three sockets.
                [neck, right, left]
            };
            if self.tips() != 0 {
                let spray = Spray {
                    sockets,
                    frame,
                    roll,
                    leaves,
                    tip_flex,
                    strength,
                    r,
                    t,
                    k,
                };
                spray.shoots::<MEASURE>(self, mesh, bounds, i, radius, flush);
            }
        }
    }
}

struct Spray {
    sockets: [Vec3; 3],
    frame: Frame,
    roll: f32,
    leaves: Vec3,
    tip_flex: f32,
    strength: f32,
    r: f32,
    t: f32,
    k: u32,
}

impl Spray {
    fn shoots<const MEASURE: bool>(
        self,
        tree: Tree,
        mesh: &mut Batch,
        bounds: &mut CrownBounds,
        i: u32,
        radius: f32,
        flush: Flush,
    ) {
        let Tree {
            root, kind, lod, ..
        } = tree;
        let needle = kind.needle();
        let Self {
            sockets,
            frame,
            roll,
            leaves,
            tip_flex,
            strength,
            r,
            t,
            k,
        } = self;
        for s in 0..tree.tips() {
            // The two sides remain a pair for budgeting, but the
            // missing bud follows this individual branch's seed.
            if i % 2 == 0 && s == 1 + u32::from(lane(k, 61) < 0.5) {
                continue;
            }
            let cutoff = if s == 0 { 86. } else { 49. };
            let taper = strength * smooth((cutoff - lod) / (cutoff * 0.36));
            let base = sockets[s as usize];
            let (cap, rect) = if needle {
                (1.29 + radius * 0.74, if s == 0 { TWIG } else { SHOOT })
            } else {
                // Wide leathery terminal flushes on tropical crowns,
                // mixed with smaller older leaflets on side shoots.
                let [u, v, x, y] = match kind {
                    Species::Oak => leaf::OAK,
                    Species::Kapok | Species::Fig if s == 0 || lane(k, 151 + s) > 0.51 => {
                        leaf::LAUREL
                    }
                    Species::Aspen if s == 0 => leaf::LAUREL,
                    _ => leaf::SPRIG,
                };
                let rect = if s == 1 { [u, v, x, y] } else { [x, v, u, y] };
                ((0.64 + radius * 0.27).min(0.97), rect)
            };
            // Cap individual leaves independently of the crown size.
            // Apply the distance fade after the cap so a mature tree
            // cannot lose a metre-long shoot at the detail boundary.
            let r = r.min(cap).min((base.y - root.y).max(0.) * 0.44) * taper;
            if MEASURE {
                // The longest shoot is 1.87 r, with perpendicular
                // spread <= 1.06 r and twist <= 0.28 r. The same
                // sphere therefore encloses even an upright shoot.
                let margin = 2.18 * r;
                let inside = bounds.radius2.sqrt() - margin;
                if inside > 0.
                    && base.xz().length_squared() <= inside * inside
                    && base.y - margin >= bounds.base
                    && base.y + margin <= bounds.top
                {
                    continue;
                }
            }
            let lateral = match s {
                0 => (lane(k, 101) - 0.5) * 0.28,
                1 => 0.41 + 0.56 * lane(k, 102),
                _ => -0.41 - 0.56 * lane(k, 103),
            } * flush.fan;
            // Keep the bearing and some pitch and roll of the parent.
            // Spruce leaders reach for light above pendant sides,
            // larch shoots hang less and cypress tips turn upright.
            let posture = match (kind, s) {
                (Species::Spruce, 0) => 0.27,
                (Species::Spruce, _) => -0.59 * (1. - t),
                (Species::Larch, 0) => 0.17,
                (Species::Larch, _) => -0.34 * (1. - t),
                (Species::Cypress, _) => 0.31,
                (Species::StonePine, 0) => 0.12,
                (Species::Fig, 1 | 2) => -0.26,
                _ => 0.,
            };
            let rise = flush.rise
                + posture
                + 0.46 * frame.along.y
                + (lane(k, 11 + s) - 0.5) * 0.59
                + 0.10 * (t - 0.5)
                + roll * lateral * 0.55;
            let shoot = frame.shoot(lateral, rise);
            let bank = roll * 0.68 + (lane(k, 22 + s) - 0.5) * 2.17 * flush.roll;
            let (wing, normal) = shoot.rolled(bank);
            let end = base + shoot.along * (r * (1.43 + 0.44 * lane(k, 110 + s)));
            let side = wing * (r * (0.75 + 0.24 * lane(k, 113 + s)) * flush.fan);
            let twist = (lane(k, 86 + s) - 0.5) * r * if needle { 0.24 } else { 0.56 };
            let flank = side * (0.84 + 0.22 * lane(k, 90 + s)) + normal * twist;
            let ridge = normal * r * (0.13 + 0.19 * lane(k, 16 + s));
            let flush = if needle {
                Vec3::new(1.10, 1.18, 0.91)
            } else {
                Vec3::new(1.32, 1.13, 0.78)
            };
            let pigment = leaves * Vec3::ONE.lerp(flush, lane(k, 95 + s).powi(2));
            // A collapsing leaf must also lose its differential wind
            // displacement before the whole fan is removed.
            let base_flex = tip_flex * 0.77;
            let flex = base_flex.lerp(tip_flex, taper);
            let points = [
                (end - flank, 0., 0., 1.08, flex),
                (base - side - ridge, 0., 1., 0.58, base_flex),
                (base, 0.5, 1., 0.62, base_flex),
                (end + ridge, 0.5, 0., 1.24, flex),
                (base + side - ridge, 1., 1., 0.58, base_flex),
                (end + flank, 1., 0., 1.18, flex),
            ];
            if MEASURE {
                for (point, ..) in points {
                    bounds.include(point);
                }
            } else {
                fold(mesh, points, pigment, rect);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Species::*;

    const SPECIES: [Species; 9] = [
        Spruce, Larch, Cypress, Aspen, Oak, Fig, Kapok, Acacia, StonePine,
    ];

    #[test]
    fn tree_specific_bearings_keep_complete_conifer_whorls() {
        for kind in SPECIES {
            let mut mean = [Vec2::ZERO; LIMBS as usize];
            for seed in 0..96 {
                let tree = Tree::new(Vec3::ZERO, seed, kind, 1., 0., true);
                let growth = Growth::new(seed, kind);
                let axis = tree.bole(tree.height).bearing.xz();
                let years = if kind == Spruce { 8 } else { 10 };
                let mut whorls = [0; 10];
                for rank in 0..BRANCHES - SPURS {
                    let i = if rank < LIMBS { rank } else { rank + SPURS };
                    let k = scramble(seed.wrapping_add(i * 53 + 151));
                    let (angle, t) = growth.leader(tree, rank, k);
                    if rank < LIMBS {
                        let dir = radial(angle).xz();
                        mean[rank as usize] += Vec2::new(axis.dot(dir), axis.perp_dot(dir));
                    }
                    if matches!(kind, Spruce | Larch) {
                        whorls[(t * years as f32) as usize] += 1;
                    }
                }
                if matches!(kind, Spruce | Larch) {
                    assert!(whorls[..years].iter().all(|n| (3..=4).contains(n)));
                }
            }
            // An identical spiral merely rotated with the bole scores 1.
            assert!(mean.iter().all(|v| v.length() / 96. < 0.3));
        }
    }

    #[test]
    fn live_sprays_touch_real_wood_and_each_shoot_has_a_matching_wind_vertex() {
        for kind in SPECIES {
            for seed in 0..16 {
                let tree = Tree::new(Vec3::ZERO, seed, kind, 0.9, 0., seed % 2 == 1);
                let bole = tree.bole(tree.height);
                let mut mesh = Batch::default();
                tree.boughs::<false>(
                    &mut mesh,
                    &mut CrownBounds::default(),
                    &bole,
                    tree.height,
                    tree.height * tree.spread(),
                    bole.radius,
                    Vec3::ONE,
                    Vec3::ONE,
                    0.,
                );
                let mut wood: Vec<_> = tree.walking_trunk().map(|(a, b, _)| (a, b)).into();
                let point = |i: usize| Vec3::from_array(mesh.positions[i]);
                let mut j = 0;
                for i in 0..BRANCHES {
                    if i < LIMBS {
                        // Recover the centre lines from the emitted rings,
                        // independently of the procedural attachment code.
                        let ring = |p| (point(p) + point(p + 2) + point(p + 4)) / 3.;
                        let (a, b) = (ring(j), ring(j + 1));
                        wood.push((a, b));
                        j += 8;
                        if i < BENDS {
                            wood.push((b, point(j)));
                            j += 1;
                        }
                        if i < SPURS {
                            let join = (point(j + 1) + point(j + 2) + point(j + 3)) / 3.;
                            wood.push((join, point(j)));
                            j += 4;
                        }
                    }
                    let heel = point(j).lerp(point(j + 1), 0.5);
                    assert!(
                        wood.iter().any(|&(a, b)| {
                            let d = b - a;
                            let u = ((heel - a).dot(d) / d.length_squared()).clamp(0., 1.);
                            heel.distance(a + u * d) < 1e-5
                        }),
                        "{kind:?}, seed {seed}, spray {i}"
                    );
                    let joints = [j + 4, j + 5, j + 6];
                    j += 7;
                    for _ in 0..2 + i % 2 {
                        assert!(joints.iter().any(|&v| point(v) == point(j + 2)
                            && mesh.colors[v][3] == mesh.colors[j + 2][3]));
                        let axis = point(j).lerp(point(j + 5), 0.5) - point(j + 2);
                        let wing = point(j + 4) - point(j + 1);
                        assert!(axis.normalize().dot(wing.normalize()).abs() < 0.0001);
                        j += 6;
                    }
                }
                assert_eq!(j, mesh.positions.len());
            }
        }
    }

    #[test]
    fn every_retiring_arm_loses_both_area_and_differential_wind() {
        for kind in SPECIES {
            let mut tree = Tree::new(Vec3::ZERO, 412, kind, 1., 0., true);
            for i in 0..BRANCHES {
                tree.lod = branch_reach(i) - 0.001;
                assert_eq!(tree.branch_count(), i + 1);
                let mut mesh = Batch::default();
                tree.emit_branches(&mut mesh);
                let start = mesh.positions.len() - 7 - 6 * tree.tips() as usize;
                let socket = Vec3::from_array(mesh.positions[start + 4]);
                for j in start..mesh.positions.len() {
                    assert!(socket.distance(Vec3::from_array(mesh.positions[j])) < 1e-4);
                    assert!(mesh.colors[j][3] < 0.5 / 63.);
                }
            }
        }
    }
}
