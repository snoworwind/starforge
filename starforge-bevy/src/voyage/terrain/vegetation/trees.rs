//! A tree's skeleton and crown live at the same coordinates at every detail
//! level. Nested branch whorls grow out of an irregular, closed core. Only the
//! small needle tips use cutout sprays. No camera-facing canopy planes.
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
            Spruce => (20., 0.176, 0.14, 0.91, [0.42, 0.67, 0.66]),
            Larch => (17., 0.165, 0.26, 0.73, [0.93, 1.09, 0.57]),
            Oak => (15., 0.36, 0.35, 0.19, [0.84, 0.98, 0.53]),
            Aspen => (19., 0.18, 0.32, 0.33, [1.09, 1.26, 0.66]),
            StonePine => (13., 0.42, 0.59, 0.11, [0.62, 0.76, 0.42]),
            Cypress => (16., 0.086, 0.13, 0.41, [0.37, 0.58, 0.36]),
            Acacia => (8., 0.61, 0.72, 0.02, [1.35, 1.12, 0.51]),
            Kapok => (39., 0.33, 0.63, 0.06, [0.72, 1.02, 0.39]),
            Fig => (21., 0.41, 0.40, 0.10, [0.46, 0.89, 0.45]),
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

// A closed, asymmetric mass of leaves. UVs run from the core to the
// periphery, where the atlas has an increasingly open canopy. Adjacent
// triangles share normals, unlike a crossed pair of foliage cards.
pub(super) fn lobe(
    mesh: &mut Batch,
    center: Vec3,
    size: Vec3,
    tint: Vec3,
    taper: f32,
    seed: u32,
    needle: bool,
) {
    let [left, top, right, bottom] = if needle { NEEDLES } else { LEAVES };
    let mid = Vec2::new(left + right, top + bottom) * 0.5;
    let scale = Vec2::new(right - left, bottom - top) * 0.484;
    let start = mesh.positions.len() as u32;
    let phase = lane(seed, 1) * TAU;
    let offset = radial(phase) * size * 0.16;
    let mut point = |p: Vec3, light: f32, uv: Vec2| {
        mesh.vertex(
            center + p,
            (tint * light).extend(1.).to_array(),
            mid + uv * scale,
        );
    };
    point(-Vec3::Y * size.y, 0.29, Vec2::new(0.13, -0.07));
    point(Vec3::Y * size.y + offset, 1.48, Vec2::new(-0.11, 0.18));
    for i in 0..4 {
        let dir = radial(phase + i as f32 * TAU * 0.25);
        let shoulder = 0.06 - 0.65 * taper + 0.35 * (lane(seed, i + 3) - 0.5);
        let p = size * (dir * (0.91 + 0.28 * lane(seed, i + 7)) + Vec3::Y * shoulder);
        point(p, 0.64 + lane(seed, 11 + i) * 0.41, dir.xz());
    }
    for i in 0..4 {
        let a = start + 2 + i;
        let b = start + 2 + (i + 1) % 4;
        mesh.idx.extend([start, b, a, start + 1, a, b]);
    }
}

// Four faces enclose a final leafy tuft at the end of a branch. Broad
// crowns retain a scalloped edge from above and against the horizon.
fn tuft(mesh: &mut Batch, c: Vec3, dir: Vec3, radius: f32, tint: Vec3) {
    let side = dir.cross(Vec3::Y);
    let [u, v, r, b] = LEAVES;
    let first = mesh.positions.len() as u32;
    for (p, shade, x, z) in [
        (Vec3::Y, 1.38, 0.52, 0.38),
        (dir - Vec3::Y * 0.28, 0.85, 0.5, 0.04),
        (side - dir * 0.58 - Vec3::Y * 0.63, 0.57, 0.86, 0.78),
        (-side - dir * 0.58 - Vec3::Y * 0.46, 0.68, 0.14, 0.78),
    ] {
        mesh.vertex(
            c + p * radius,
            (tint * shade).extend(1.).to_array(),
            Vec2::new(u + (r - u) * x, v + (b - v) * z),
        );
    }
    mesh.idx
        .extend([0, 1, 2, 0, 2, 3, 0, 3, 1, 3, 2, 1].map(|i| first + i));
}

// Tapered bark cylinders in the actual direction of a limb. At a distance
// their tips converge to a single point, preserving the trunk in silhouette.
fn timber(mesh: &mut Batch, a: Vec3, b: Vec3, radius: f32, end: f32, sides: u32, tint: Vec3) {
    let axis = (b - a).normalize();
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
                a + dir * radius,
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
            a + dir * radius,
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
    lod: f32,
    pub priority: f32,
}

// Each group keeps its full three-dimensional distribution as the outer
// shoots taper away. The expensive twigs and split branches disappear first.
const BRANCHES: u32 = 42;
fn branch_reach(i: u32) -> f32 {
    48. + 336. / (1. + i as f32 * 0.295)
}

impl Tree {
    pub(super) fn new(
        root: Vec3,
        seed: u32,
        kind: Species,
        growth: f32,
        distance: f32,
        dominant: bool,
    ) -> Self {
        let size = 0.55 + 0.67 * lane(seed, 18).powi(2) + if dominant { 0.22 } else { 0. };
        let height = kind.habit().height * size * (0.55 + 0.45 * growth);
        let lod =
            distance * (0.86 + 0.29 * lane(seed, 19)) / (0.62 + height * 0.024).clamp(0.75, 1.24);
        let reach = if dominant {
            1390. + 940. * lane(seed, 20)
        } else {
            345. + 225. * lane(seed, 20)
        };
        Self {
            root,
            seed,
            kind,
            height,
            lod,
            priority: distance / reach,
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

    fn branch_count(self) -> u32 {
        (0..BRANCHES)
            .take_while(|&i| self.lod < branch_reach(i))
            .count() as u32
    }

    fn forks(self) -> u32 {
        if self.lod < 63. {
            11
        } else if self.lod < 114. {
            5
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

    pub(super) fn triangles(self) -> usize {
        let n = self.branch_count();
        let trunk = self.trunk_sides() * if self.lod < 124. { 2 } else { 1 };
        let roots = if self.lod < 35. { 15 } else { 0 };
        (8 + trunk + roots + n * (8 + 4 * self.tips()) + self.forks().min(n) * 6) as usize
    }

    pub(super) fn emit(self, mesh: &mut Batch, limit: f32) {
        let radius_fade = smooth((limit - self.priority) / (limit * 0.44));
        if radius_fade < 0.025 {
            return;
        }
        let Tree {
            root,
            seed,
            kind,
            lod,
            ..
        } = self;
        let habit = kind.habit();
        let needle = kind.needle();
        let height = self.height * radius_fade;
        let phase = TAU * lane(seed, 1);
        let lean = radial(phase) * ((lane(seed, 2) - 0.45) * (0.25 - habit.taper * 0.15));
        let axis = (Vec3::Y + lean) * height;
        let floor = habit.floor + (lane(seed, 3) - 0.5) * 0.096;
        let span = 1. - floor;
        let width = height * habit.spread * (0.81 + 0.39 * lane(seed, 4));
        let radius = height * (0.011 + habit.spread * 0.028);
        let bark = if kind == Species::Aspen {
            Vec3::new(2.7, 3.3, 3.9)
        } else {
            Vec3::ONE
        };
        timber(
            mesh,
            root - Vec3::Y * (radius * 1.9),
            root + axis * 0.93,
            radius,
            if lod < 124. { radius * 0.14 } else { 0. },
            self.trunk_sides(),
            bark,
        );
        if lod < 35. {
            for i in 0..5 {
                let side = radial(phase + i as f32 * 2.39996);
                timber(
                    mesh,
                    root + axis * 0.075,
                    root + (side * 3.8 - Vec3::Y * 1.6) * radius,
                    radius * 0.68,
                    0.,
                    3,
                    bark,
                );
            }
        }
        let tint = habit.tint * (0.66 + lane(seed, 5) * 0.52);
        let half = height * span * 0.5;
        let center = root + axis * (floor + span * 0.5);
        let distant = smooth((lod - 55.) / 258.);
        let fullness = if needle {
            0.15 + 0.80 * distant
        } else {
            0.33 + 0.67 * distant
        };
        // The central mass and branch positions share their height and
        // crown line. At long range it fills the spaces between the limbs.
        lobe(
            mesh,
            center,
            Vec3::new(width * fullness, half, width * fullness * 0.94),
            tint * (0.55 + 0.45 * fullness),
            habit.taper,
            seed,
            needle,
        );
        for i in 0..self.branch_count() {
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
            let reach = width * shape * taper * (0.86 + lane(k, 2) * 0.26);
            let strength = smooth((branch_reach(i) - lod) / (0.47 * branch_reach(i)));
            let line = floor + span * (0.09 + 0.87 * t);
            let lift = (0.12 + 0.18 * t) * (1. - habit.taper) - 0.03 * habit.taper;
            let fork = root + axis * (line - lift);
            let tip = root + axis * line + dir * reach * 0.68;
            if i < self.forks() {
                timber(
                    mesh,
                    fork,
                    tip,
                    radius * (0.61 - 0.37 * t),
                    radius * 0.12,
                    3,
                    bark,
                );
            }
            let c = tip - dir * reach * 0.12;
            let half_height = half * (0.26 + lane(k, 4) * 0.19) * taper;
            let r = width * (0.36 + 0.15 * lane(k, 5)) * taper;
            let leaves = tint * (0.73 + 0.43 * t + 0.23 * lane(k, 6));
            if needle {
                // A drooping bough has length, lateral spread and depth.
                // Its root meets the trunk and the four shoulders enclose
                // a broken, sunlit ridge. In the distance each bough grows
                // into the core before leaving the geometry budget.
                let a = fork.lerp(c, 1. - strength);
                let droop = (lane(k, 19) - 0.63) * reach * 0.41;
                let b = c + (dir * (reach * 0.59) + Vec3::Y * droop) * strength;
                let side = across * r * strength * 1.19;
                let high = Vec3::Y * half_height * strength * 0.48;
                let hub = a.lerp(b, 0.54);
                let start = mesh.positions.len() as u32;
                let [u, v, x, y] = NEEDLES;
                for (at, shade, s, h) in [
                    (a, 0.33, 0.5, 1.),
                    (b, 1.12, 0.5, 0.),
                    (hub + side - high * 0.46, 0.81, 0., 0.54),
                    (hub + high, 1.34, 0.47, 0.36),
                    (hub - side - high * 0.19, 0.93, 1., 0.57),
                    (hub - high, 0.45, 0.58, 0.69),
                ] {
                    mesh.vertex(
                        at,
                        (leaves * shade).extend(1.).to_array(),
                        Vec2::new(u + (x - u) * s, v + (y - v) * h),
                    );
                }
                for j in 0..4 {
                    let a = start + 2 + j;
                    let b = start + 2 + (j + 1) % 4;
                    mesh.idx.extend([start, a, b, start + 1, b, a]);
                }
            } else {
                lobe(
                    mesh,
                    c,
                    Vec3::new(r, half_height, r * 0.96) * strength,
                    leaves,
                    habit.taper * 0.32,
                    k,
                    false,
                );
            }
            for s in 0..self.tips() {
                let lateral = [0., 0.65, -0.65][s as usize];
                let cutoff = if s == 0 { 86. } else { 49. };
                let r = r * strength * smooth((cutoff - lod) / (cutoff * 0.36));
                let base =
                    c + across * (lateral * r) + Vec3::Y * half_height * (lane(k, 7 + s) - 0.47);
                if !needle {
                    tuft(mesh, base + dir * r * 0.67, dir, r * 0.62, leaves);
                    continue;
                }
                let end =
                    base + (dir + across * lateral + Vec3::Y * (lane(k, 11 + s) - 0.61)) * r * 1.57;
                let roll = (lane(k, 22 + s) - 0.5) * 2.6;
                let side =
                    ((across - dir * lateral) * roll.cos() + Vec3::Y * roll.sin()) * r * 0.89;
                let ridge = Vec3::Y * r * (0.13 + 0.19 * lane(k, 16 + s));
                let rect = if s == 0 { TWIG } else { SHOOT };
                // Fold the sprig along its midrib so both parts have depth
                // and receive sunlight from different angles.
                let [u, v, r, b] = rect;
                let m = (u + r) * 0.5;
                quad(
                    mesh,
                    [base - side, base + ridge, end + ridge, end - side],
                    leaves,
                    [u, v, m, b],
                );
                quad(
                    mesh,
                    [base + ridge, base + side, end + side, end + ridge],
                    leaves,
                    [m, v, r, b],
                );
            }
        }
    }
}

// Spend the quota on the tallest, closest trees first. A smooth tail is
// determined before emitting any geometry. No square strip of the hillside
// can disappear simply because a ring exhausted the index buffer early.
pub(super) fn forest(mut trees: Vec<Tree>, mesh: &mut Batch, quota: usize) {
    trees.sort_unstable_by(|a, b| a.priority.total_cmp(&b.priority));
    let mut left = quota;
    let count = trees
        .iter()
        .take_while(|tree| {
            let triangles = tree.triangles();
            if triangles > left {
                return false;
            }
            left -= triangles;
            true
        })
        .count();
    let limit = trees.get(count).map_or(1., |tree| tree.priority.max(1e-6));
    for tree in &trees[..count] {
        tree.emit(mesh, limit);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
                tree.emit(&mut mesh, 1.);
                assert_eq!(tree.triangles(), mesh.idx.len() / 3);
                let roots = if tree.lod < 35. { 20 } else { 0 };
                let core = roots
                    + (if tree.lod < 124. { 2 } else { 1 }) * (tree.trunk_sides() + 1) as usize;
                let tip = Vec3::from_array(mesh.positions[core + 1]);
                if let Some(previous) = last_tip {
                    assert!((tip.y - previous).abs() < 0.0001);
                }
                last_tip = Some(tip.y);
                let [a, b, c, e] =
                    [0, 1, 2, 3].map(|n| Vec3::from_array(mesh.positions[core + 2 + n]));
                assert!((a - c).cross(b - e).y.abs() > 0.1);
                assert!(mesh.uv.iter().flatten().all(|v| (0.0..=1.).contains(v)));
                assert!(mesh.idx.iter().all(|&i| i < mesh.positions.len() as u32));
            }
        }
    }
    #[test]
    fn thinning_never_grows_or_replaces_distant_trees() {
        let mut height = f32::INFINITY;
        for d in (250..2400).step_by(25) {
            let mut mesh = Batch::default();
            let tree = Tree::new(Vec3::ZERO, 123, Species::Oak, 1., d as f32, true);
            tree.emit(&mut mesh, 1.);
            let h = mesh.positions.iter().fold(0f32, |h, p| h.max(p[1]));
            assert!(h <= height + 0.0001);
            height = h;
        }
        assert_eq!(height, 0.);
    }
}
