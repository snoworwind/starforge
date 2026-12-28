//! A tree's skeleton and crown live at the same coordinates at every detail
//! level. The crown keeps a permanent overhead surface and adds graded
//! lateral sprays as the ground comes into view. All leaves face fixed
//! directions, irrespective of the camera.
use super::*;
use std::f32::consts::TAU;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Species {
    Spruce,
    Larch,
    Oak,
    Aspen,
    StonePine,
    Cypress,
    Acacia,
    Kapok,
    Fig,
}

struct Habit {
    height: f32,
    spread: f32,
    floor: f32,
    taper: f32,
    tint: Vec3,
}
impl Species {
    fn habit(self) -> Habit {
        use Species::*;
        // Height in metres, crown radius/height, lowest live branch,
        // conicity and linear tint of the sun-facing leaves.
        let (height, spread, floor, taper, tint) = match self {
            Spruce => (23., 0.263, 0.10, 0.92, [0.34, 0.61, 0.62]),
            Larch => (20., 0.241, 0.20, 0.76, [1.08, 1.13, 0.58]),
            Oak => (17., 0.435, 0.31, 0.19, [0.79, 0.98, 0.53]),
            Aspen => (21., 0.21, 0.30, 0.33, [1.09, 1.26, 0.66]),
            StonePine => (13., 0.46, 0.59, 0.11, [0.65, 0.79, 0.54]),
            Cypress => (16., 0.086, 0.13, 0.41, [0.37, 0.58, 0.36]),
            Acacia => (8., 0.61, 0.72, 0.02, [1.35, 1.12, 0.51]),
            Kapok => (42., 0.361, 0.60, 0.06, [0.65, 0.84, 0.49]),
            Fig => (26., 0.448, 0.38, 0.10, [0.34, 0.68, 0.51]),
        };
        Habit {
            height,
            spread,
            floor,
            taper,
            tint: Vec3::from_array(tint),
        }
    }

    fn needle(self) -> bool {
        matches!(
            self,
            Self::Spruce | Self::Larch | Self::StonePine | Self::Cypress
        )
    }
}

// Sample each property independently. Changing the number of visible shoots
// cannot consume a random number that belongs to another branch or tree.
fn lane(seed: u32, n: u32) -> f32 {
    (scramble(seed ^ n.wrapping_mul(0x9e3779b9)) >> 8) as f32 / 16_777_216.
}

// Broad crowns also include spreading umbrella pines.
const SPIRE: f32 = 0.39;

// Wrapping one texture around a closed shell makes the outline opaque
// wherever it crosses the middle of the atlas. The crest and side sprays
// have independent UVs so both end in the irregular fringe of the atlas.
pub(super) fn lobe(
    mesh: &mut Batch,
    center: Vec3,
    size: Vec3,
    tint: Vec3,
    taper: f32,
    seed: u32,
    needle: bool,
    aerial: bool,
) {
    let [left, top, right, bottom] = if needle { NEEDLES } else { LEAVES };
    let mid = Vec2::new(left + right, top + bottom) * 0.5;
    let scale = Vec2::new(right - left, bottom - top) * 0.484;
    let start = mesh.positions.len() as u32;
    let phase = lane(seed, 1) * TAU;
    let direction = radial(phase);
    let point = |mesh: &mut Batch, p: Vec3, light: f32, uv: Vec2| {
        mesh.vertex(
            center + p,
            (tint * light).extend(1.).to_array(),
            mid + uv * scale,
        );
    };
    // Rounded broadleaf crowns and umbrella pines retain four triangles
    // of overhead cover. The same six corners also survive at altitude.
    if taper < SPIRE {
        let mut dir = direction;
        let texture = Vec2::from_angle(TAU * lane(seed, 52));
        for i in 0..6 {
            let top = i % 2 == 1;
            let (r, y, sun) = match i {
                0 => (0.84, -0.42, 0.50),
                1 => (0.74, 0.59, 1.24),
                _ if top => (1.03, 0.24 + 0.34 * lane(seed, i), 1.18),
                _ => (1.04, -0.22 - 0.34 * lane(seed, i), 0.65),
            };
            let spread = r * (0.89 + 0.24 * lane(seed, 11 + i));
            let light = sun * (0.86 + 0.26 * lane(seed, 24 + i));
            point(
                mesh,
                size * (dir * spread + Vec3::Y * y * 0.64),
                light,
                texture.rotate(dir.xz()) * if top { 0.94 } else { 0.98 },
            );
            dir = Vec3::new(
                0.5 * dir.x + 0.8660254 * dir.z,
                0.,
                0.5 * dir.z - 0.8660254 * dir.x,
            );
        }
        mesh.idx
            .extend([1, 3, 5, 1, 2, 3, 3, 4, 5, 5, 0, 1].map(|i| start + i));
        if aerial {
            return;
        }

        // Four folded skirts sweep across the interior at the golden
        // angle. They share paired edges and curl in toward the trunk.
        // The sunlit shoulder is deliberately broader than the foot.
        let mut bearing = direction.xz();
        let turn = Vec2::from_angle(-2.39996);
        for i in 0..=4 {
            let off =
                Vec3::new(bearing.x, 0., bearing.y) * size * (1.14 + 0.16 * lane(seed, 90 + i));
            let x = if i % 2 == 0 { -1. } else { 1. };
            let top = if i == 0 {
                1.
            } else {
                0.87 + 0.19 * lane(seed, 79 + i)
            };
            let low = 0.83 + 0.24 * lane(seed, 82 + i);
            let base = off * (0.64 + 0.17 * lane(seed, 96 + i));
            point(
                mesh,
                off + Vec3::Y * size.y * top,
                1.11 + 0.27 * lane(seed, 105 + i),
                Vec2::new(x, -1.),
            );
            point(mesh, base - Vec3::Y * size.y * low, 0.41, Vec2::new(x, 1.));
            bearing = turn.rotate(bearing);
        }
        for i in 0..4 {
            mesh.idx
                .extend([0, 1, 2, 2, 1, 3].map(|j| start + 6 + 2 * i + j));
        }
        return;
    }

    // Spruces and larches have a sunlit leader and a staggered skirt.
    // Map each face all the way to the clipped ends of a spray. Rotating
    // the darker skirt half a step keeps the base from forming a pyramid.
    let offset = direction * size * 0.16;
    let mut dir = direction;
    point(
        mesh,
        Vec3::Y * size.y + offset,
        1.48,
        Vec2::new(-0.06, 0.98),
    );
    for i in 0..4 {
        let shoulder = 0.05 - 0.47 * taper + 0.35 * (lane(seed, i + 3) - 0.5);
        let p = size * (dir * (0.96 + 0.27 * lane(seed, i + 7)) + Vec3::Y * shoulder);
        let side = if i % 2 == 0 { -1. } else { 1. };
        let uv = Vec2::new(side, -0.67 - 0.32 * lane(seed, i + 16));
        point(mesh, p, 0.64 + lane(seed, 11 + i) * 0.41, uv);
        dir = Vec3::new(dir.z, 0., -dir.x);
        mesh.idx
            .extend([start, start + 1 + i, start + 1 + (i + 1) % 4]);
    }
    if aerial {
        return;
    }
    let apex = start + 5;
    let mut dir = radial(phase + std::f32::consts::FRAC_PI_4);
    point(
        mesh,
        offset * 0.3 + Vec3::Y * size.y * 0.75,
        1.14,
        Vec2::new(0.06, 0.89),
    );
    for i in 0..4 {
        let shoulder = -0.76 - 0.31 * lane(seed, i + 71);
        let p = size * (dir * (0.95 + 0.34 * lane(seed, i + 73)) + Vec3::Y * shoulder);
        let side = if i % 2 == 0 { -1. } else { 1. };
        point(
            mesh,
            p,
            0.43 + lane(seed, 11 + i) * 0.37,
            Vec2::new(side, -0.99),
        );
        dir = Vec3::new(dir.z, 0., -dir.x);
        mesh.idx
            .extend([apex, apex + 1 + (i + 1) % 4, apex + 1 + i]);
    }
}

// Roots normally start below the ground. Only lower a downhill rim
// or projecting tip if the actual triangle has fallen away underneath.
// Ease into the 12 mm allowance so a contact crossing stays continuous.
fn seated(ground: &Batch, mut p: Vec3) -> Vec3 {
    if let Some(y) = contact(ground, p.xz())
        && p.y > y
    {
        p.y = y - (p.y - y).min(0.012);
    }
    p
}

// Tapered bark cylinders in the actual direction of a limb. At a distance
// their tips converge to a single point, preserving the trunk in silhouette.
fn timber(
    mesh: &mut Batch,
    [a, b]: [Vec3; 2],
    radius: f32,
    end: f32,
    sides: u32,
    tint: Vec3,
    ground: Option<&Batch>,
) {
    let foot = |dir: Vec3| {
        let p = a + dir * radius;
        ground.map_or(p, |g| seated(g, p))
    };
    let axis = (b - a).normalize_or(Vec3::Y);
    let u = axis.any_orthonormal_vector();
    let v = axis.cross(u);
    let first = mesh.positions.len() as u32;
    let [left, top, right, bottom] = BARK;
    if end == 0. {
        mesh.vertex(
            b,
            tint.extend(1.).to_array(),
            Vec2::new((left + right) * 0.5, top),
        );
        for i in 0..sides {
            let (s, c) = (TAU * i as f32 / sides as f32).sin_cos();
            let dir = u * c + v * s;
            let x = left + (right - left) * (0.5 + 0.5 * s);
            mesh.vertex(
                foot(dir),
                (tint * 0.56).extend(1.).to_array(),
                Vec2::new(x, bottom),
            );
            mesh.idx
                .extend([first, first + i + 1, first + (i + 1) % sides + 1]);
        }
        return;
    }
    for i in 0..=sides {
        let t = i as f32 / sides as f32;
        let (s, c) = (TAU * t).sin_cos();
        let dir = u * c + v * s;
        let x = left + (right - left) * t;
        mesh.vertex(
            foot(dir),
            (tint * 0.56).extend(1.).to_array(),
            Vec2::new(x, bottom),
        );
        mesh.vertex(b + dir * end, tint.extend(1.).to_array(), Vec2::new(x, top));
        if i < sides {
            let n = first + i * 2;
            mesh.idx.extend([n, n + 2, n + 1]);
            mesh.idx.extend([n + 1, n + 2, n + 3]);
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Tree {
    root: Vec3,
    seed: u32,
    kind: Species,
    height: f32,
    grouping: f32,
    dominant: bool,
    lod: f32,
    pub priority: f32,
}

// Each group keeps its full three-dimensional distribution as the outer
// shoots taper away. The expensive twigs and split branches disappear first.
const BRANCHES: u32 = 38;
fn branch_reach(i: u32) -> f32 {
    48. + 336. / (1. + i as f32 * 0.295)
}

impl Tree {
    pub(super) fn priority(seed: u32, distance: f32, dominant: bool) -> f32 {
        let reach = if dominant {
            1390. + 940. * lane(seed, 20)
        } else {
            345. + 225. * lane(seed, 20)
        };
        distance / reach
    }

    pub(super) fn new(
        root: Vec3,
        seed: u32,
        kind: Species,
        growth: f32,
        distance: f32,
        dominant: bool,
    ) -> Self {
        let age = lane(seed, 18);
        let size = if dominant {
            0.77 + 0.67 * age.powi(2)
        } else {
            // Saplings grow tall before they thicken and spread.
            0.27 + 0.95 * age * (0.62 + 0.38 * age)
        };
        let height = kind.habit().height * size * (0.55 + 0.45 * growth);
        let lod =
            distance * (0.86 + 0.29 * lane(seed, 19)) / (0.62 + height * 0.024).clamp(0.75, 1.24);
        // Beyond the juvenile cohort, a surviving dominant crown also
        // represents the foliage of its nearest neighbours. This is tied
        // to geographic distance, never to branch counts or flying height.
        let grouping = if dominant {
            smooth((distance - 126.) / 347.) * growth
        } else {
            0.
        };
        Self {
            root,
            seed,
            kind,
            height,
            lod,
            grouping,
            dominant,
            priority: Self::priority(seed, distance, dominant),
        }
    }

    fn trunk_sides(self) -> u32 {
        if self.lod < 47. {
            8
        } else if self.lod < 124. {
            5
        } else {
            3
        }
    }

    fn trunk_sections(self) -> u32 {
        if self.lod < 47. {
            3
        } else if self.lod < 106. {
            2
        } else {
            1
        }
    }

    fn branch_count(self) -> u32 {
        if self.lod >= branch_reach(0) {
            return 0;
        }
        if self.lod < branch_reach(BRANCHES - 1) {
            return BRANCHES;
        }
        (0..BRANCHES)
            .take_while(|&i| self.lod < branch_reach(i))
            .count() as u32
    }

    fn forks(self) -> u32 {
        if self.lod < 63. {
            11
        } else if self.lod < 114. {
            5
        } else if self.kind.habit().taper < SPIRE && self.lod < 244. {
            2
        } else {
            0
        }
    }

    fn tips(self) -> u32 {
        if self.lod < 49. {
            3
        } else if self.lod < 86. {
            1
        } else {
            0
        }
    }

    fn has_skirt(self) -> bool {
        matches!(self.kind, Species::Spruce | Species::Larch) && self.lod < 473.
    }

    pub(super) fn triangles(self) -> usize {
        let core = if self.kind.habit().taper < SPIRE || self.has_skirt() {
            12
        } else {
            8
        };
        if self.lod >= branch_reach(0) {
            return core + 3;
        }
        let n = self.branch_count();
        let per_branch = 8 + 4 * self.tips();
        let trunk = self.trunk_sides() * if self.lod < 124. { 2 } else { 1 };
        let roots = if self.lod < 35. { 15 } else { 0 };
        let fork_cost = if self.lod < 63. {
            9
        } else if self.lod < 114. {
            6
        } else {
            3
        };
        (core as u32
            + trunk * self.trunk_sections()
            + roots
            + n * per_branch
            + self.forks().min(n) * fork_cost) as usize
    }

    fn emit(self, mesh: &mut Batch, limit: f32, aerial: bool, ground: &Batch) {
        // Cull by physical height. A percentage alone could discard
        // a metre-tall kapok while it was still visible.
        // The density cap can bring a stand boundary very close. Reserve
        // a wider transition for tall trees, especially the shorter-range
        // cohort. This keeps a single terrain refresh from uncovering
        // several metres of a tropical crown at the new boundary.
        let min_band = if self.dominant {
            0.14 + 0.0026 * self.height
        } else {
            0.205 + 0.0036 * self.height
        };
        let band = (limit * 0.42).max(min_band.min(limit * 0.82));
        let t = ((limit - self.priority) / band).clamp(0., 1.);
        let radius_fade = t * t * t * (10. + t * (6. * t - 15.));
        if self.height * radius_fade < 0.035 {
            return;
        }
        // Approach the edge at a lower height than the culling envelope.
        // The height and crown footprint have zero slope at both ends.
        // A longer tail for width preserves the overhead canopy without
        // growing a stand of tall trees at the next patch boundary.
        let vertical = t * t * t * (2. + t * (1. - 2. * t));
        let height = 0.035 + (self.height - 0.035) * vertical;
        let Tree {
            root,
            seed,
            kind,
            lod,
            ..
        } = self;
        let habit = kind.habit();
        let needle = kind.needle();
        let phase = TAU * lane(seed, 1);
        let bearing = radial(phase);
        let lean = bearing * ((lane(seed, 2) - 0.45) * (0.25 - habit.taper * 0.15));
        let axis = (Vec3::Y + lean) * height;
        let maturity = (0.36 * f32::from(self.dominant) + lane(seed, 18)).min(1.);
        let floor = (habit.floor + (lane(seed, 3) - 0.5) * 0.18 + (0.5 - maturity) * 0.06)
            .clamp(0.08, 0.80);
        let span = 1. - floor;
        let width = height
            * (2. - vertical)
            * habit.spread
            * (0.71 + 0.49 * lane(seed, 4))
            * (0.79 + 0.31 * maturity)
            * (1. + self.grouping * if needle { 0.61 } else { 0.84 });
        let radius = height
            * (0.011 + habit.spread * 0.028)
            * (0.56 + 0.49 * maturity + 0.27 * lane(seed, 53));
        // Compensate for a distant stem narrowing to a subpixel point.
        // Scale from its faded radius so a retiring tree cannot leave
        // a dark stake at the edge of a stand.
        let stem_radius = radius * (1. + 0.66 * smooth((lod - 85.) / 195.));
        let bark = match kind {
            Species::Aspen => Vec3::new(2.7, 3.3, 3.9),
            Species::Spruce | Species::Cypress => Vec3::new(0.64, 0.67, 0.76),
            Species::Larch => Vec3::new(1.12, 0.86, 0.62),
            Species::Fig | Species::Kapok => Vec3::new(1.23, 1.22, 1.01),
            _ => Vec3::ONE,
        } * (0.77 + 0.57 * lane(seed, 37));
        let base = root - Vec3::Y * (radius * 2.0);
        let trunk_top = root + axis * 0.93;
        // Use one bent centreline for both the stem and all its joints.
        // The bend becomes exactly straight before removing its ring.
        let knot = 0.12 + 0.41 * floor;
        let crook = if lod < 106. {
            radial(phase + 1.11)
                * ((lane(seed, 42) - 0.5)
                    * (0.115 - 0.087 * habit.taper)
                    * height
                    * smooth((106. - lod) / 58.))
        } else {
            Vec3::ZERO
        };
        let stem = |t: f32| {
            let bend = (t / knot).min((1. - t) / (1. - knot));
            base.lerp(trunk_top, t) + crook * bend
        };
        let joint = |f: f32| {
            stem(((f * height + 2. * radius) / (0.93 * height + 2. * radius)).clamp(0., 1.))
        };
        if aerial {
            // Above 1.5 km even the widest trunks are about a pixel
            // across. A single fixed bark triangle retains the stem and
            // runs from the same buried foot into the same canopy.
            let edge = bearing * stem_radius;
            let [u, v, r, b] = BARK;
            let first = mesh.positions.len() as u32;
            for (p, uv) in [
                (seated(ground, base - edge), Vec2::new(u, b)),
                (seated(ground, base + edge), Vec2::new(r, b)),
                (trunk_top, Vec2::new((u + r) * 0.5, v)),
            ] {
                mesh.vertex(p, bark.extend(1.).to_array(), uv);
            }
            mesh.idx.extend([first, first + 1, first + 2]);
        } else if self.trunk_sections() == 1 {
            timber(
                mesh,
                [base, trunk_top],
                stem_radius,
                stem_radius * 0.14 * smooth((124. - lod) / 45.),
                self.trunk_sides(),
                bark,
                Some(ground),
            );
        } else {
            // Share rings between segments for smooth fluted bark and
            // a continuous grain running from the root flare to the tip.
            let axis = (trunk_top - base).normalize();
            let u = axis.any_orthonormal_vector();
            let v = axis.cross(u);
            let sides = self.trunk_sides();
            let [left, top, right, bottom] = BARK;
            let flare = smooth((47. - lod) / 21.);
            let end = 0.14 * smooth((124. - lod) / 45.);
            for (row, t) in [0., 0.102, knot, 1.].into_iter().enumerate() {
                if row == 1 && self.trunk_sections() < 3 {
                    continue;
                }
                let first = mesh.positions.len() as u32;
                let center = stem(t);
                // Spend more texels at the eye-level flare, then ease
                // back to the single linear trunk before dropping a ring.
                let h = t.lerp(t.sqrt(), 0.72 * flare);
                let y = bottom.lerp(top, h);
                for side in 0..=sides {
                    let f = side as f32 / sides as f32;
                    let (s, c) = (TAU * f).sin_cos();
                    let ridge = lane(seed, 180 + side % sides) - 0.5;
                    let gain = match row {
                        0 => 0.68 + 0.87 * ridge,
                        1 => 0.33 * ridge,
                        _ => 0.,
                    };
                    let dir = u * c + v * s;
                    let r = stem_radius * (1. + gain * flare) * 1.0f32.lerp(end, t);
                    let light = (0.71 + t * 0.29) * (1. + ridge * flare * 0.52);
                    let point = center + dir * r;
                    mesh.vertex(
                        if row == 0 {
                            seated(ground, point)
                        } else {
                            point
                        },
                        (bark * light).extend(0.).to_array(),
                        Vec2::new(left.lerp(right, f), y),
                    );
                    if row > 0 && side < sides {
                        let b = first + side;
                        let a = b - (sides + 1);
                        mesh.idx.extend([a, a + 1, b, b, a + 1, b + 1]);
                    }
                }
            }
        }
        if lod < 35. {
            let flex = smooth((35. - lod) / 14.);
            for i in 0..5 {
                let side = radial(phase + i as f32 * 2.39996);
                let run = 2.8 + 1.58 * lane(seed, 229 + i);
                // The sunken foot and two cheeks meet along a ridge
                // that retreats into the trunk before the root is culled.
                let lip = 0.046 + lane(seed, 221 + i) * 0.055;
                let tip = seated(
                    ground,
                    root + (side * (run * flex) - Vec3::Y * 1.90) * radius,
                );
                let front = joint(lip * flex) + side * (0.64 * radius * flex);
                let base = root + (side * (1.40 * flex) - Vec3::Y * 0.84) * radius;
                let across =
                    side.cross(Vec3::Y) * (0.42 + 0.27 * lane(seed, 241 + i)) * radius * flex;
                let [u, v, x, y] = BARK;
                let first = mesh.positions.len() as u32;
                for (p, light, s, t) in [
                    (tip, 0.47, 0.52, 1.),
                    (front, 0.92, 0.46, 0.70),
                    (base + across, 0.64, 1., 0.92),
                    (base - across, 0.49, 0., 0.94),
                ] {
                    mesh.vertex(
                        p,
                        (bark * light).extend(0.).to_array(),
                        Vec2::new(u.lerp(x, s), v.lerp(y, t)),
                    );
                }
                mesh.idx
                    .extend([0, 1, 2, 0, 3, 1, 0, 2, 3].map(|j| first + j));
            }
        }
        let warmth = lane(seed, 6) - 0.5;
        // Flushes of lighter new foliage are most conspicuous against
        // the dark mature hardwoods of the tropical understory.
        let flush = if matches!(kind, Species::Fig | Species::Kapok) {
            Vec3::ONE.lerp(Vec3::new(1.47, 1.09, 0.78), lane(seed, 31).powi(4))
        } else {
            Vec3::ONE
        };
        let tint = habit.tint
            * flush
            * (0.66 + lane(seed, 5) * 0.49)
            * Vec3::new(1. + warmth * 0.66, 1., 1. - warmth * 0.56);
        let half = height * span * 0.5;
        let center = root + axis * (floor + span * 0.5);
        let distant = smooth((lod - 22.) / 96.);
        let fullness = if habit.taper >= SPIRE {
            0.495 + 0.645 * distant
        } else {
            0.285 + 0.875 * distant
        };
        // The central mass and branch positions share their height and
        // crown line. At long range it fills the spaces between the limbs.
        lobe(
            mesh,
            center,
            Vec3::new(width * fullness, half, width * fullness * 0.94),
            tint * (0.57 + 0.38 * fullness),
            habit.taper,
            seed,
            needle,
            aerial,
        );
        if self.has_skirt() && !aerial {
            // A second, staggered whorl overhangs the spire. Four
            // drooping, ridged flanks break its outline without adding
            // any geometry to the high-altitude proxy.
            let scale = smooth((473. - lod) / 165.) * (0.56 + 0.44 * distant);
            let apex = mesh.positions.len() as u32;
            let [u, v, x, y] = NEEDLES;
            mesh.vertex(
                center + axis * (span * 0.41),
                (tint * 1.21).extend(0.65).to_array(),
                Vec2::new((u + x) * 0.5, y),
            );
            for i in 0..4 {
                let dir = radial(phase + (i as f32 + 0.47) * TAU * 0.25);
                let depth = 0.09 + 0.18 * lane(seed, 47 + i);
                let wide = width * (0.65 + 0.24 * lane(seed, 58 + i)) * scale;
                let p = center - axis * (span * depth * 0.5) + dir * wide;
                let uv = Vec2::new(
                    u + (x - u) * (0.5 + 0.44 * dir.x),
                    v + (y - v) * (0.17 - 0.11 * dir.z),
                );
                let light = 0.51 + 0.32 * lane(seed, 75 + i);
                mesh.vertex(p, (tint * light).extend(scale).to_array(), uv);
                mesh.idx
                    .extend([apex, apex + 1 + i, apex + 1 + (i + 1) % 4]);
            }
        }
        let depth = if needle {
            0.79 - 0.17 * distant
        } else {
            1. - 0.21 * smooth((lod - 45.) / 45.)
        };
        let branches = self.branch_count();
        let forks = self.forks().min(branches);
        // Spend the same number of three-sided cones at close range:
        // trade the least conspicuous spurs for bends on the main limbs.
        let elbows = if lod < 63. { forks.min(4) } else { 0 };
        for i in 0..branches {
            let k = scramble(seed.wrapping_add(i * 53 + 151));
            let turn = phase + i as f32 * 2.39996 + lane(k, 1) * 0.37;
            let dir = radial(turn);
            let across = dir.cross(Vec3::Y);
            // The same low discrepancy sequence spans the entire tree even
            // when the least conspicuous secondary limbs have faded out.
            // Using the golden angle for height as well as azimuth
            // leaves a single corkscrew with an empty side. Distribute
            // successive layers independently and stagger their tips.
            let t = (0.21 + i as f32 * 0.183503 + 0.069 * lane(k, 3)).fract();
            let taper = 1. - habit.taper * t * 0.94;
            let shape = (0.70 + 0.30 * (t * std::f32::consts::PI).sin()).lerp(1., habit.taper);
            // A dominant limb and its neighbours reach into the same
            // canopy gap, leaving a shorter, sheltered side to this tree.
            let exposure = dir.dot(bearing) * (0.08 + 0.14 * lane(seed, 59));
            let reach = width * shape * taper * (0.78 + lane(k, 2) * 0.41 + exposure);
            let strength = smooth((branch_reach(i) - lod) / (0.47 * branch_reach(i)));
            let line = floor + span * (0.09 + 0.87 * t);
            let lift = (0.12 + 0.18 * t) * (1. - habit.taper) - 0.03 * habit.taper;
            let primary = i < 2 && habit.taper < SPIRE;
            let crotch = if primary { floor * 0.31 } else { 0. };
            let fork = joint((line - lift - crotch).max(0.065));
            let tip = root + axis * line + dir * reach * (0.68 * strength);
            if i < forks {
                // Two supporting limbs remain legible below spreading
                // crowns. Their tips taper to a point at the same
                // distance where the other woody forks have faded.
                let range = if primary {
                    244.
                } else if i < 5 {
                    114.
                } else {
                    63.
                };
                let weight = smooth((range - lod) / (range * 0.37));
                let thickness = stem_radius * weight;
                // Principal limbs turn upward at a woody elbow. Its
                // second segment folds into the end of the first as it
                // recedes, retaining the same connection to the crown.
                let split = smooth((63. - lod) / 28.);
                let bend = i < elbows;
                let elbow = if bend {
                    let sway = (lane(k, 34) - 0.5) * 0.39;
                    let lift = if needle { -0.12 } else { 0.11 };
                    let p = fork.lerp(tip, 0.42 + 0.27 * lane(k, 33));
                    tip.lerp(p + (across * sway + Vec3::Y * lift) * reach, split)
                } else {
                    tip
                };
                let neck = thickness
                    * (0.12 * smooth((114. - lod) / 35.) + if bend { 0.19 * split } else { 0. });
                timber(
                    mesh,
                    [fork, elbow],
                    thickness * (if primary { 0.74 } else { 0.61 } - 0.37 * t),
                    neck,
                    3,
                    bark,
                    None,
                );
                if bend {
                    timber(mesh, [elbow, tip], neck * split, 0., 3, bark, None);
                }
                if lod < 63. && i + elbows < forks {
                    // The spur tapers back into the supporting limb.
                    let join = fork.lerp(elbow, 0.46 + 0.51 * lane(k, 14));
                    let rise = lane(k, 15) - 0.29;
                    let side = across * if lane(k, 16) < 0.5 { -0.26 } else { 0.26 };
                    let spur = dir * 0.23 + side + Vec3::Y * rise * 0.63;
                    timber(
                        mesh,
                        [join, join + spur * reach * split],
                        thickness * 0.21 * split,
                        0.,
                        3,
                        bark * 0.83,
                        None,
                    );
                }
            }
            // As each branch tapers, move the leaves inwards as well.
            // A shrinking tuft centred on the old tip would hang in air.
            let c = root + axis * line + dir * reach * (0.49 * strength);
            let half_height = half * (0.26 + lane(k, 4) * 0.19) * taper;
            let r = width * (if needle { 0.36 } else { 0.45 } + 0.15 * lane(k, 5)) * taper;
            let leaves = tint * (0.71 + 0.43 * t + 0.33 * lane(k, 6));
            let sockets = {
                // Each bough has length, lateral spread and depth.
                // Distant sprays fold into the core before culling.
                // Only the exposed wood extends down to the low crotch.
                // The first leaves on a leader emerge midway to its tip.
                let node = if primary { fork.lerp(tip, 0.63) } else { fork };
                let a = (root + axis * line).lerp(node, strength);
                let droop = if needle {
                    (lane(k, 19) - 0.68) * reach * 0.61
                } else {
                    (lane(k, 19) - 0.45) * half_height * 1.21
                };
                let b = c + (dir * (reach * 0.59) + Vec3::Y * droop) * strength;
                let side = across * r * strength * if needle { 1.50 } else { 1.19 };
                let high = Vec3::Y * half_height * strength * depth;
                let hub = if needle {
                    a.lerp(b, 0.54)
                } else {
                    c + (b - c) * (0.08 + 0.21 * lane(k, 23)) + side * (lane(k, 21) - 0.5) * 0.47
                };
                let start = mesh.positions.len() as u32;
                let [u, v, x, y] = if needle { leaf::WHORL } else { leaf::BOUGH };
                // Keep all four edges on the transparent atlas fringe.
                // Two raised shoulders meet at a neck on the branch.
                // Carrying these three inner points avoids an opaque
                // crease without duplicating a vertex at every tip.
                let tip_flex = strength.sqrt();
                let heel = if needle { a } else { a.lerp(c, 0.36) };
                let roll = (lane(k, 28) - 0.5) * if needle { 1.26 } else { 1.48 };
                let edge = side * (0.94 - roll * roll * 0.46) + Vec3::Y * (r * strength * roll);
                let base = edge * (0.83 + 0.18 * lane(k, 29));
                let end = edge * (0.87 + 0.19 * lane(k, 30)) + high * (lane(k, 39) - 0.5);
                let shoulder = hub + high * (0.44 + 0.24 * lane(k, 31));
                let far = b + (b - c) * (0.04 + 0.36 * lane(k, 37));
                let drop = far - high * if needle { 0.69 } else { 0.41 };
                let neck = heel.lerp(shoulder, 0.58);
                let ridge = shoulder.lerp(far, 0.36);
                let mid = 0.43 + 0.14 * lane(k, 32);
                let left = ridge - edge * 0.5 - high * 0.05;
                let right = ridge + edge * 0.53 - high * 0.16;
                let flex = if needle { 0. } else { 0.17 };
                for (p, light, s, t, flex) in [
                    (heel - base, 0.55, 0., 1., flex),
                    (heel + base, 0.61, 1., 1., flex),
                    (drop - end, 0.94, 0., 0., 0.98),
                    (drop + end, 0.91, 1., 0., 1.),
                    (neck, 0.93, mid, 0.68, 0.36),
                    (left, 1.19, 0.25, 0.34, 0.77),
                    (right, 1.15, 0.76, 0.30, 0.77),
                ] {
                    let uv = if needle {
                        Vec2::new(x.lerp(u, t), v.lerp(y, s))
                    } else {
                        Vec2::new(u.lerp(x, s), v.lerp(y, t))
                    };
                    mesh.vertex(p, (leaves * light).extend(flex * tip_flex).to_array(), uv);
                }
                mesh.idx.extend(
                    [
                        0, 1, 4, 0, 4, 5, 0, 5, 2, 1, 3, 6, 1, 6, 4, 2, 5, 3, 3, 5, 6, 4, 6, 5,
                    ]
                    .map(|i| start + i),
                );
                // The middle spray shares an edge with both side shoots.
                // A common wind weight keeps the three joints attached.
                [left.lerp(right, 0.5), right, left]
            };
            for s in 0..self.tips() {
                let lateral = [0., 0.65, -0.65][s as usize];
                let cutoff = if s == 0 { 86. } else { 49. };
                let taper = strength * smooth((cutoff - lod) / (cutoff * 0.36));
                let base = sockets[s as usize];
                let (cap, rect) = if needle {
                    (1.29 + radius * 0.74, if s == 0 { TWIG } else { SHOOT })
                } else {
                    let rect = if s == 1 { leaf::SPRIG } else { leaf::MIRROR };
                    ((0.64 + radius * 0.27).min(0.97), rect)
                };
                // Cap individual leaves independently of the crown size.
                // Apply the distance fade after the cap so a mature tree
                // cannot lose a metre-long shoot at the detail boundary.
                let r = r.min(cap) * taper;
                let end =
                    base + (dir + across * lateral + Vec3::Y * (lane(k, 11 + s) - 0.61)) * r * 1.57;
                let roll = (lane(k, 22 + s) - 0.5) * 2.6;
                let side =
                    ((across - dir * lateral) * roll.cos() + Vec3::Y * roll.sin()) * r * 0.89;
                let ridge = Vec3::Y * r * (0.13 + 0.19 * lane(k, 16 + s));
                // Fold the sprig along its midrib so both parts have depth
                // and receive sunlight from different angles.
                let flex = strength.sqrt();
                fold(
                    mesh,
                    [
                        (end - side, 0., 0., 1.12, flex),
                        (base - side - ridge, 0., 1., 0.58, 0.77 * flex),
                        (base, 0.5, 1., 0.62, 0.77 * flex),
                        (end + ridge, 0.5, 0., 1.24, flex),
                        (base + side - ridge, 1., 1., 0.58, 0.77 * flex),
                        (end + side, 1., 0., 1.12, flex),
                    ],
                    leaves,
                    rect,
                );
            }
        }
    }
}

// A distant tree needs a trunk (3) and a crown (8 or 12). Reserve these
// before allocating twigs. A dense patch just under the camera must
// never consume the entire forest budget and leave bare hills behind it.
const SKELETON: usize = 15;
const STAND_LIMIT: usize = 5_800;

fn detail_scale(trees: &[Tree], quota: usize) -> f32 {
    let fits = |scale: f32| {
        let mut left = quota;
        for mut tree in trees.iter().copied() {
            tree.lod = (tree.lod + 4.) * scale - 4.;
            let cost = tree.triangles();
            if cost > left {
                return false;
            }
            left -= cost;
        }
        true
    };
    if fits(1.) {
        return 1.;
    }
    // The four-metre bias also bounds the cost of a tree at distance
    // zero. The upper bound has no branches even at that point.
    let mut lower = 1.;
    let mut upper = 2.;
    while upper < 128. && !fits(upper) {
        lower = upper;
        upper *= 2.;
    }
    for _ in 0..8 {
        let mid = 0.5 * (lower + upper);
        if fits(mid) {
            upper = mid;
        } else {
            lower = mid;
        }
    }
    upper
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Layer {
    Full,
    Canopy,
    Aerial,
}

pub(super) fn forest(
    mut trees: Vec<Tree>,
    grove: &mut Grove,
    quota: usize,
    layer: Layer,
    ground: &Batch,
) {
    let high = layer == Layer::Aerial;
    trees.sort_unstable_by(|a, b| a.priority.total_cmp(&b.priority));
    let count = STAND_LIMIT.min(quota / SKELETON);
    let limit = trees.get(count).map_or(1., |tree| tree.priority.max(1e-6));
    trees.truncate(count);
    let scale = if high {
        1.
    } else {
        detail_scale(&trees, quota)
    };
    // Both altitude bands keep the same roots and visible height. Branch
    // detail follows a common continuous scale, not a per-tree cutoff.
    for mut tree in trees {
        if high {
            tree.lod = tree.lod.max(560.);
        } else {
            tree.lod = (tree.lod + 4.) * scale - 4.;
        }
        // Keep the same budget and rank in both bands. Shorter trees
        // share a draw with shrubs and can retire independently while
        // mature trees continue to bridge the gap to the ground scan.
        if tree.dominant {
            tree.emit(&mut grove.overstory, limit, high, ground);
        } else if layer == Layer::Full {
            tree.emit(&mut grove.sprays, limit, false, ground);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn downhill_roots_seat_without_changing_buried_wood() {
        let mut slope = grid::plane();
        for [x, y, _] in &mut slope.positions {
            *y = 1300. - 1.15 * *x;
        }
        let tree = Tree::new(Vec3::Y * 1300., 31, Species::Oak, 1., 4., true);
        let render = |ground: &Batch| {
            let mut mesh = Batch::default();
            tree.emit(&mut mesh, 1., false, ground);
            mesh
        };
        let original = render(&Batch::default());
        let seated = render(&slope);
        assert_eq!(original.idx, seated.idx);
        assert_eq!(original.uv, seated.uv);
        let ring = (tree.trunk_sides() + 1) as usize;
        let start = ring * (tree.trunk_sections() + 1) as usize;
        let mut moved = 0;
        for (i, p) in original.positions.iter().enumerate() {
            let a = Vec3::from_array(*p);
            let b = Vec3::from_array(seated.positions[i]);
            if i < ring || ((start..start + 20).contains(&i) && (i - start) % 4 == 0) {
                let h = contact(&slope, a.xz()).unwrap();
                assert!(b.y <= h);
                if a.y > h {
                    assert_eq!(a.xz(), b.xz());
                    moved += 1;
                    continue;
                }
            }
            assert_eq!(a, b);
        }
        assert!(moved > 0);
    }

    #[test]
    fn spatial_canopies_keep_root_and_tip_across_all_detail_bands() {
        for kind in [
            Species::Spruce,
            Species::Fig,
            Species::Acacia,
            Species::StonePine,
        ] {
            let mut last_tip: Option<f32> = None;
            for d in [2., 50., 99., 141., 236., 400., 740.] {
                let tree = Tree::new(Vec3::ZERO, 43, kind, 1., d, true);
                let mut mesh = Batch::default();
                tree.emit(&mut mesh, 1., false, &Batch::default());
                assert_eq!(tree.triangles(), mesh.idx.len() / 3);
                let roots = if tree.lod < 35. { 20 } else { 0 };
                let core = roots
                    + (if tree.lod < 124. {
                        tree.trunk_sections() + 1
                    } else {
                        1
                    }) as usize
                        * (tree.trunk_sides() + 1) as usize;
                let apex = if kind.habit().taper < SPIRE { 6 } else { 0 };
                let tip = Vec3::from_array(mesh.positions[core + apex]);
                if let Some(previous) = last_tip {
                    assert!((tip.y - previous).abs() < 0.0001);
                }
                last_tip = Some(tip.y);
                let [a, b, c, e] =
                    [0, 1, 2, 3].map(|n| Vec3::from_array(mesh.positions[core + 1 + n]));
                assert!((a - c).cross(b - e).y.abs() > 0.1);
                assert!(mesh.uv.iter().flatten().all(|v| (0.0..=1.).contains(v)));
                assert!(mesh.idx.iter().all(|&i| i < mesh.positions.len() as u32));
            }
        }
    }
    #[test]
    fn forks_shoots_and_bark_rings_stay_within_the_original_cost() {
        for kind in [
            Species::Oak,
            Species::Larch,
            Species::Cypress,
            Species::StonePine,
        ] {
            let mut tree = Tree::new(Vec3::Y * 320., 52, kind, 1., 0., true);
            // Preserve the full-detail budget of 934 triangles.
            let mut previous = 38 * 20 + 11 * 9 + 48 + 15 + 12;
            for cut in [
                0., 35., 47., 49., 63., 86., 106., 114., 124., 244., 384., 473.,
            ] {
                for offset in [-0.001, 0., 0.001] {
                    tree.lod = cut + offset;
                    let mut mesh = Batch::default();
                    tree.emit(&mut mesh, 1., false, &Batch::default());
                    assert_eq!(tree.triangles(), mesh.idx.len() / 3);
                    assert!(tree.triangles() <= previous);
                    previous = tree.triangles();
                    assert!(mesh.positions.iter().flatten().all(|c| c.is_finite()));
                    assert!(
                        mesh.idx
                            .iter()
                            .all(|&i| (i as usize) < mesh.positions.len())
                    );
                }
            }
        }
    }

    #[test]
    fn only_mature_trees_are_needed_above_the_understory_fade() {
        let trees = vec![
            Tree::new(Vec3::ZERO, 17, Species::Oak, 1., 15., true),
            Tree::new(Vec3::X * 100., 23, Species::Oak, 1., 27., false),
        ];
        let mut near = Grove::default();
        let mut far = Grove::default();
        let mut mid = Grove::default();
        forest(
            trees.clone(),
            &mut near,
            225_000,
            Layer::Full,
            &Batch::default(),
        );
        forest(
            trees.clone(),
            &mut mid,
            225_000,
            Layer::Canopy,
            &Batch::default(),
        );
        forest(trees, &mut far, 225_000, Layer::Aerial, &Batch::default());
        assert!(mid.sprays.positions.is_empty());
        assert_eq!(mid.overstory.positions, near.overstory.positions);
        assert_eq!(mid.overstory.idx, near.overstory.idx);
        assert!(near.sprays.positions.iter().any(|p| p[0] > 80.));
        assert!(near.overstory.positions.iter().all(|p| p[0] < 20.));
        assert!(far.sprays.positions.is_empty());
        assert!(!far.overstory.positions.is_empty());
        assert!(far.overstory.positions.iter().all(|p| p[0] < 20.));
    }

    #[test]
    fn aerial_simplification_keeps_exactly_the_same_stand() {
        let trees: Vec<_> = (1..=500)
            .map(|i| {
                Tree::new(
                    Vec3::X * (i * 100) as f32,
                    i,
                    Species::Oak,
                    1.,
                    i as f32,
                    true,
                )
            })
            .collect();
        let mut near = Grove::default();
        let mut far = Grove::default();
        forest(
            trees.clone(),
            &mut near,
            22000,
            Layer::Full,
            &Batch::default(),
        );
        forest(trees, &mut far, 22000, Layer::Aerial, &Batch::default());
        let (near, far) = (near.overstory, far.overstory);
        let roots = |m: &Batch| {
            m.positions
                .iter()
                .map(|p| (p[0] / 100.).round() as u32)
                .collect::<std::collections::BTreeSet<_>>()
        };
        assert!(roots(&near).len() > 15);
        assert_eq!(roots(&near), roots(&far));
        assert!(far.idx.len() * 8 < near.idx.len());
    }

    #[test]
    fn distant_roots_survive_detail_pressure_below_the_observer() {
        // The first 300 trees alone cost more than the entire patch if
        // emitted at full detail. Their twigs must yield to the hill.
        let mut trees = Vec::new();
        for i in 0..7_000 {
            let on_hill = i >= 300;
            let d = if on_hill { 630. + i as f32 * 0.061 } else { 9. };
            let root = Vec3::new((i % 100) as f32 * 100., 0., (i / 100) as f32 * 100.);
            trees.push(Tree::new(root, i, Species::Oak, 1., d, true));
        }
        let quota = 225_000;
        let mut near = Grove::default();
        let mut far = Grove::default();
        forest(
            trees.clone(),
            &mut near,
            quota,
            Layer::Full,
            &Batch::default(),
        );
        forest(trees, &mut far, quota, Layer::Aerial, &Batch::default());
        let (near, far) = (near.overstory, far.overstory);
        assert!(near.idx.len() / 3 <= quota);
        assert!(far.idx.len() / 3 <= STAND_LIMIT * 5);
        // Aerial trees have one trunk triangle each. The first three
        // test rows are underfoot and all remaining rows are distant.
        let distant = far
            .positions
            .iter()
            .filter(|p| p[2] > 250. && p[1] < 0.)
            .count()
            / 2;
        assert!(distant > 3_000);
        assert!(near.positions.iter().any(|p| p[2] > 6_000.));
        assert!(near.positions.iter().flatten().all(|v| v.is_finite()));
    }

    #[test]
    fn removing_undersides_preserves_the_entire_overhead_footprint() {
        for (needle, taper) in [(false, 0.2), (true, 0.11), (true, 0.85)] {
            for seed in 0..64 {
                let projected = |high| {
                    let mut mesh = Batch::default();
                    lobe(
                        &mut mesh,
                        Vec3::ZERO,
                        Vec3::new(3., 5., 2.),
                        Vec3::ONE,
                        taper,
                        seed,
                        needle,
                        high,
                    );
                    assert_eq!(
                        mesh.idx.len() / 3,
                        if high {
                            4
                        } else if taper < SPIRE {
                            12
                        } else {
                            8
                        }
                    );
                    mesh.idx
                        .as_chunks::<3>()
                        .0
                        .iter()
                        .map(|tri| {
                            let [a, b, c] =
                                tri.map(|i| Vec3::from_array(mesh.positions[i as usize]));
                            let y = (b - a).cross(c - a).y;
                            if high {
                                assert!(y > 0.);
                            }
                            0.5 * y.max(0.)
                        })
                        .sum::<f32>()
                };
                assert!((projected(false) - projected(true)).abs() < 1e-4);
            }
        }
    }
    #[test]
    fn thinning_never_grows_or_replaces_distant_trees() {
        let mut height = f32::INFINITY;
        for d in (250..2400).step_by(25) {
            let mut mesh = Batch::default();
            let tree = Tree::new(Vec3::ZERO, 123, Species::Oak, 1., d as f32, true);
            tree.emit(&mut mesh, 1., false, &Batch::default());
            let h = mesh.positions.iter().fold(0f32, |h, p| h.max(p[1]));
            assert!(h <= height + 0.0001);
            height = h;
        }
        assert_eq!(height, 0.);
    }

    #[test]
    fn terminal_shoots_share_their_limb_and_collapse_before_culling() {
        for species in [Species::Spruce, Species::Fig, Species::Kapok] {
            let mut tree = Tree::new(Vec3::ZERO, 47, species, 1., 1., true);
            for lod in [4., 48.99] {
                tree.lod = lod;
                let mut mesh = Batch::default();
                tree.emit(&mut mesh, 1., false, &Batch::default());
                // Isolate the final seven-vertex branch and three shoots.
                let start = mesh.positions.len() - 7 - 3 * 6;
                let point = |i: usize| Vec3::from_array(mesh.positions[start + i]);
                let joints = [point(5).lerp(point(6), 0.5), point(6), point(5)];
                for (i, joint) in joints.into_iter().enumerate() {
                    let socket = 7 + 6 * i + 2;
                    assert_eq!(point(socket), joint);
                    assert_eq!(mesh.colors[start + socket][3], mesh.colors[start + 5][3]);
                    let reach = point(socket + 1).distance(joint);
                    if i > 0 && lod > 48. {
                        assert!(reach < 0.001);
                    } else {
                        assert!(reach > 0.05);
                    }
                }
            }
        }
    }

    #[test]
    fn branches_cover_the_cutout_once_without_folding_the_uvs() {
        for species in [
            Species::Fig,
            Species::Kapok,
            Species::Oak,
            Species::Spruce,
            Species::Cypress,
        ] {
            let [l, t, r, b] = if species.needle() {
                leaf::WHORL
            } else {
                leaf::BOUGH
            };
            let area = (r - l) * (b - t);
            for seed in 0..16 {
                let mut tree = Tree::new(Vec3::ZERO, seed, species, 1., 250., true);
                // Isolate the leaf clusters after the trunk and core.
                tree.lod = 250.;
                assert!(tree.branch_count() > 0 && tree.forks() == 0 && tree.tips() == 0);
                let mut mesh = Batch::default();
                tree.emit(&mut mesh, 1., false, &Batch::default());
                let first = mesh.idx.len() - 24 * tree.branch_count() as usize;
                for branch in mesh.idx[first..].as_chunks::<24>().0 {
                    let mut covered = 0.;
                    for triangle in branch.as_chunks::<3>().0 {
                        let [a, b, c] = triangle.map(|i| Vec2::from_array(mesh.uv[i as usize]));
                        let signed = (b - a).perp_dot(c - a);
                        assert!(signed < 0.);
                        covered -= signed * 0.5;
                    }
                    assert!((covered - area).abs() < 1e-6);
                }
            }
        }
    }

    #[test]
    fn fading_trees_lose_height_before_their_canopy_closes_up() {
        for species in [Species::Kapok, Species::Spruce, Species::Oak] {
            for seed in 0..32 {
                let extent = |priority| {
                    let mut tree = Tree::new(Vec3::ZERO, seed, species, 1., 480., true);
                    tree.priority = priority;
                    let mut mesh = Batch::default();
                    tree.emit(&mut mesh, 1., false, &Batch::default());
                    let mut low = Vec3::splat(f32::INFINITY);
                    let mut high = Vec3::splat(f32::NEG_INFINITY);
                    for point in mesh.positions {
                        let p = Vec3::from_array(point);
                        low = low.min(p);
                        high = high.max(p);
                    }
                    high - low
                };
                // Halfway through the full-budget 42% fade band the
                // tree is low, but its projected crown still fills gaps.
                let fraction = extent(0.79) / extent(0.);
                assert!((0.20..0.33).contains(&fraction.y), "{fraction:?}");
                assert!(fraction.x.min(fraction.z) > 0.35, "{fraction:?}");
            }
        }
    }

    #[test]
    fn tall_juveniles_ease_into_view_at_a_dense_stand_boundary() {
        // Move ten metres per terrain refresh across the shorter range
        // cohort. Tropical hardwoods are the tallest possible entrants.
        for seed in 0..128 {
            let mut visible = false;
            for d in (100..=300).rev().step_by(10) {
                let tree = Tree::new(Vec3::ZERO, seed, Species::Kapok, 1., d as f32, false);
                let mut mesh = Batch::default();
                tree.emit(&mut mesh, 0.5, false, &Batch::default());
                if !mesh.positions.is_empty() {
                    assert!(mesh.positions.iter().all(|p| p[1] < 3.));
                    visible = true;
                    break;
                }
            }
            assert!(visible);
        }
    }
}
