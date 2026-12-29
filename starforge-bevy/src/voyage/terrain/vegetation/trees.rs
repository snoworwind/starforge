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

// The last growth flush follows the architecture of its parent limb.
// Positive rise turns the terminal shoots upwards. Fan width is a
// fraction of the parent spray, independent of the observer.
#[derive(Clone, Copy)]
struct Flush {
    rise: f32,
    fan: f32,
    roll: f32,
    elbow: f32,
}
impl Species {
    fn flush(self) -> Flush {
        use Species::*;
        let (rise, fan, roll, elbow) = match self {
            Spruce => (-0.26, 0.87, 0.81, -0.15),
            Larch => (-0.12, 0.74, 0.90, -0.10),
            Cypress => (0.41, 0.52, 0.61, -0.04),
            StonePine => (0.18, 0.95, 0.46, -0.08),
            Oak => (0.06, 0.95, 1.00, 0.13),
            Aspen => (0.32, 0.79, 0.92, -0.06),
            Acacia => (0.02, 1.00, 0.35, 0.18),
            Kapok => (0.20, 0.94, 0.67, 0.08),
            Fig => (-0.31, 1.00, 0.84, 0.15),
        };
        Flush {
            rise,
            fan,
            roll,
            elbow,
        }
    }
}

// Position foliage by growth habit. Conifers retain a few visible years
// of branch whorls, while flat-topped species fan out near the skyline.
// The same profile is sampled by every LOD, independent of branch count.
fn crown_profile(kind: Species, t: f32, gene: f32) -> (f32, f32) {
    use Species::*;
    let dome = 4. * t * (1. - t);
    match kind {
        Spruce | Larch => {
            let layers = if kind == Spruce { 8. } else { 10. };
            let tier = ((t * layers).floor() + 0.31 + 0.38 * gene) / layers;
            (t.lerp(tier, 0.72), 1.10 - 0.26 * t + 0.07 * gene)
        }
        Cypress => (t, 0.72 + 0.24 * dome),
        Acacia | StonePine => {
            let shoulder = 1. - (1. - t) * (1. - t);
            (t.lerp(shoulder, 0.71), 0.77 + 0.32 * shoulder)
        }
        Aspen => (t, 0.67 + 0.39 * dome),
        Fig | Kapok => (t, 1.16 - 0.46 * t * t),
        Oak => (t, 0.83 + 0.21 * dome + 0.10 * (gene - 0.5)),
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

// Keep a small overlap even where a downhill rim touches the soil.
fn seated(ground: &Batch, mut p: Vec3) -> Vec3 {
    if let Some(y) = contact(ground, p.xz()) {
        p.y = p.y.min(y - 0.025);
    }
    p
}

// Preserve each tree's scar height and grain orientation when dropping
// the last intermediate ring. The mossy edge always meets the ground.
fn stem_uv(seed: u32) -> [f32; 4] {
    let [left, top, right, bottom] = BARK;
    let top = top.lerp(bottom, 0.23 * lane(seed, 222));
    if lane(seed, 223) < 0.5 {
        [right, top, left, bottom]
    } else {
        [left, top, right, bottom]
    }
}

// Two copies of the cut edge allow the UV to wrap, but both must be
// shaded by the same normal. Bark has no wind flex, so until mesh packing
// its unused flex lane can point back to the other vertex of the seam.
fn ring_seam(i: u32, sides: u32, stride: u32) -> f32 {
    if i == sides {
        -((sides * stride) as f32)
    } else {
        0.
    }
}

// Fold ten stem rays onto five, then five onto three. Extra rays
// slide to the middle of a chord, retaining proper area, UVs and
// winding all the way through the simplification.
fn stem_ray(side: u32, sides: u32, detail: f32, twist: f32) -> (Vec2, f32) {
    let f = side as f32 / sides as f32;
    let ray = Vec2::from_angle(TAU * f.fract() + twist);
    if detail >= 1. {
        return (ray, f);
    }
    let (j, target) = match sides {
        10 => (side, 5),
        5 => ([0, 1, 2, 4, 5, 6][side as usize], 3),
        _ => return (ray, f),
    };
    let corner = |i: u32| Vec2::from_angle(TAU * ((i % target) as f32 / target as f32));
    let chord = if j % 2 == 0 {
        corner(j / 2)
    } else {
        (corner(j / 2) + corner(j / 2 + 1)) * 0.5
    };
    (
        chord.lerp(ray, detail),
        (j as f32 / (2 * target) as f32).lerp(f, detail),
    )
}

// Rotate the flutes and root fan together. The cut in the bark
// texture remains on the same side across all stem simplifications.
fn bark_axes(axis: Vec3, seed: Option<u32>) -> (Vec3, Vec3) {
    let mut u = axis.any_orthonormal_vector();
    if let Some(seed) = seed {
        let (s, c) = (TAU * lane(seed, 1)).sin_cos();
        u = u * c + axis.cross(u) * s;
    }
    (u, axis.cross(u))
}

enum Bark<'a> {
    Stem(&'a Batch, u32, f32),
    Limb(u32),
}

// Lateral wood samples the dry upper trunk, never the mossy root flare.
// Follow the direct distance to the tip, not the articulated length, so
// simplifying an elbow cannot slide the bark along the surviving limb.
fn limb_uv(seed: u32, length: f32) -> [f32; 4] {
    let [l, t, r, b] = BARK;
    let span = (length * 0.091).clamp(0.038, 0.50);
    let start = lane(seed, 224) * (0.64 - span);
    let top = t.lerp(b, start);
    let bottom = t.lerp(b, start + span);
    if lane(seed, 225) < 0.5 {
        [l, top, r, bottom]
    } else {
        [r, top, l, bottom]
    }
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
    surface: Bark,
    extension: Option<(Vec3, f32)>,
) {
    let (ground, [left, top, right, bottom]) = match surface {
        Bark::Stem(g, seed, detail) => (Some((g, seed, detail)), stem_uv(seed)),
        Bark::Limb(seed) => {
            let tip = extension.map_or(b, |(p, _)| p);
            (None, limb_uv(seed, a.distance(tip)))
        }
    };
    let foot = |dir: Vec3| {
        let p = a + dir * radius;
        ground.map_or(p, |(g, ..)| seated(g, p))
    };
    let axis = (b - a).normalize_or(Vec3::Y);
    let (u, v) = bark_axes(axis, ground.map(|(_, seed, _)| seed));
    let first = mesh.positions.len() as u32;
    if end == 0. {
        mesh.vertex(
            b,
            tint.extend(1.).to_array(),
            Vec2::new((left + right) * 0.5, top),
        );
        let stem = ground.is_some();
        for i in 0..sides + u32::from(stem) {
            let t = i as f32 / sides as f32;
            let (s, c) = (TAU * t.fract()).sin_cos();
            let dir = u * c + v * s;
            let x = left.lerp(right, if stem { t } else { 0.5 + 0.5 * s });
            mesh.vertex(
                foot(dir),
                (tint * 0.56).extend(ring_seam(i, sides, 1)).to_array(),
                Vec2::new(x, bottom),
            );
            if i < sides {
                let next = if stem { i + 1 } else { (i + 1) % sides };
                mesh.idx.extend([first, first + i + 1, first + next + 1]);
            }
        }
        return;
    }
    // The two segments of a bent limb share a closed ring. Reusing
    // its UVs prevents a fresh bark pattern starting at every elbow.
    let joint_v = extension.map_or(top, |(_, w)| top.lerp(bottom, 0.43 * w));
    for i in 0..=sides {
        let (ray, t) = stem_ray(i, sides, ground.map_or(1., |(_, _, detail)| detail), 0.);
        let dir = u * ray.x + v * ray.y;
        let x = left + (right - left) * t;
        mesh.vertex(
            foot(dir),
            (tint * 0.56).extend(ring_seam(i, sides, 2)).to_array(),
            Vec2::new(x, bottom),
        );
        mesh.vertex(
            b + dir * end,
            tint.extend(ring_seam(i, sides, 2)).to_array(),
            Vec2::new(x, joint_v),
        );
        if i < sides {
            let n = first + i * 2;
            mesh.idx.extend([n, n + 2, n + 1]);
            mesh.idx.extend([n + 1, n + 2, n + 3]);
        }
    }
    if let Some((tip, _)) = extension {
        let point = mesh.positions.len() as u32;
        mesh.vertex(
            tip,
            tint.extend(0.).to_array(),
            Vec2::new((left + right) * 0.5, top),
        );
        for i in 0..sides {
            let a = first + 2 * i + 1;
            mesh.idx.extend([a, a + 2, point]);
        }
    }
}

// Four cross-sections with a crest and two buried flanks each,
// ending at a single buried toe. Root and stem share the five flutes.
const ROOTS: u32 = 5;
const ROOT_TRIS: u32 = 14;
const ROOT_VERTICES: usize = 13;
const ROOT_RANGE: f32 = 35.;

impl Species {
    // Lip height, radius of spread and width of the exposed root.
    // Deep-rooted dryland trees show little lateral wood. Shallow conifers
    // have spreading feet; the tall kapok has thinner, taller buttresses.
    fn root_profile(self) -> (f32, f32, f32) {
        use Species::*;
        match self {
            Kapok => (2.58, 1.68, 0.74),
            Fig => (1.79, 1.51, 1.16),
            Spruce | Larch => (0.78, 1.27, 1.19),
            Cypress => (0.88, 1.02, 0.87),
            Acacia | StonePine => (0.67, 1., 0.84),
            Aspen => (0.69, 1.08, 0.91),
            Oak => (1.17, 1.16, 1.12),
        }
    }
}

struct Buttress {
    socket: Vec3,
    side: Vec3,
    radius: f32,
    run: f32,
    girth: f32,
    seed: u32,
}

impl Buttress {
    // Each open edge is buried inside the stem or below the terrain.
    // Sample each flank when the root spans more than one ground face.
    fn emit(self, mesh: &mut Batch, ground: &Batch, root: Vec3, bark: Vec3) {
        let Self {
            socket,
            side,
            radius,
            run,
            girth,
            seed,
        } = self;
        let across = side.cross(Vec3::Y);
        let bend = (lane(seed, 5) - 0.5) * 1.38;
        let vigor = lane(seed, 8);
        let width = girth * (0.61 + 0.32 * lane(seed, 6));
        let arc = |d, turn| root + (side * d + across * (bend * turn)) * radius;
        let depth = 0.012 + radius * 0.39;
        let lift = girth * (0.52 + 0.47 * lane(seed, 7));
        let toe = arc(run, 0.);
        let [u, v, x, y] = stem_uv(seed);
        let first = mesh.positions.len() as u32;
        // The high edge is enclosed by the stem. At the outside of the
        // elbow the grain first bows out, then turns back into the soil.
        for (index, (center, span, h, t)) in [
            (arc(0.32, 0.), width * 0.46, 0., 0.55),
            (arc(1.35, -0.29), width, lift, 0.73),
            (
                arc(0.65 * run, 1.),
                width * 0.71,
                lift * (0.06 + 0.38 * vigor),
                0.86,
            ),
            (
                arc(0.88 * run, 0.26),
                width * 0.53,
                lift * (0.22 * vigor - 0.15),
                0.94,
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let arm = across * (span * radius);
            let (floor, rise) =
                grid::contact_slope(ground, center.xz(), arm.xz()).unwrap_or((root.y, Some(0.)));
            let flank = |sign: f32| {
                let mut p = center + arm * sign;
                let level = rise
                    .map(|r| floor + sign * r)
                    .or_else(|| contact(ground, p.xz()))
                    .unwrap_or(floor);
                p.y = level - depth;
                p
            };
            let ridge = if index == 0 {
                socket
            } else {
                let exposed = (root.y - floor).clamp(0., radius) * (1. - t) * 0.61;
                center.with_y(floor + radius * h + exposed)
            };
            for (point, light, s) in [
                (flank(-1.), 0.41, 0.10),
                (ridge, [1.04, 0.96, 0.87, 0.72][index], 0.49),
                (flank(1.), 0.47, 0.86),
            ] {
                mesh.vertex(
                    point,
                    (bark * light).extend(0.).to_array(),
                    Vec2::new(u.lerp(x, s), v.lerp(y, t)),
                );
            }
        }
        mesh.vertex(
            toe.with_y(contact(ground, toe.xz()).unwrap_or(root.y) - depth),
            (bark * 0.39).extend(0.).to_array(),
            Vec2::new(u.lerp(x, 0.50), y),
        );
        debug_assert_eq!(mesh.positions.len() - first as usize, ROOT_VERTICES);
        for i in [0, 1, 3, 4, 6, 7] {
            let j = first + i;
            mesh.idx.extend([j, j + 1, j + 3, j + 3, j + 1, j + 4]);
        }
        mesh.idx.extend([9, 10, 12, 10, 11, 12].map(|i| first + i));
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

// Accumulate limits directly from the full-size branch sockets. This runs
// before meshes are streamed, so it must not depend on an observer or GPU.
#[derive(Default)]
struct CrownBounds {
    top: f32,
    radius2: f32,
    base: f32,
    // Three trunk spans, five buttresses, eleven limbs and eleven
    // secondary spans (elbows or spurs). No per-tree heap allocation.
    wood: [[Vec2; 2]; 30],
    count: usize,
}

impl CrownBounds {
    fn include(&mut self, p: Vec3) {
        self.top = self.top.max(p.y);
        self.base = self.base.min(p.y);
        self.radius2 = self.radius2.max(p.xz().length_squared());
    }

    // Each end ring fits inside its bounding sphere. Store the maximum
    // radius and lowest height of each end until the leaf floor is known.
    fn wood(&mut self, a: Vec3, b: Vec3, r: f32, s: f32) {
        self.top = self.top.max(a.y + r).max(b.y + s);
        let rim = |p: Vec3, r: f32| Vec2::new(p.xz().length() + r, p.y - r);
        let (a, b) = (rim(a, r), rim(b, s));
        self.radius2 = self.radius2.max(a.x.max(b.x).powi(2));
        self.wood[self.count] = if a.y <= b.y { [a, b] } else { [b, a] };
        self.count += 1;
    }

    fn stem_radius(&self, floor: f32) -> f32 {
        let mut radius = 0f32;
        for &[a, b] in &self.wood[..self.count] {
            if a.y <= floor {
                // The radius along a straight edge is convex. Interpolating
                // endpoint bounds encloses the entire portion below floor,
                // including an inclined limb crossing into the crown.
                let end = if b.y > floor {
                    a.x.lerp(b.x, (floor - a.y) / (b.y - a.y))
                } else {
                    b.x
                };
                radius = radius.max(a.x).max(end);
            }
        }
        radius + 0.002
    }
}

pub(super) struct CrownSpace {
    pub root: Vec2,
    pub offset: Vec2,
    pub radius: f32,
    pub root_radius: f32,
    pub cross: Vec2,
    pub needles: bool,
}

struct Bole {
    base: Vec3,
    trunk_top: Vec3,
    knot: f32,
    crook: Vec3,
    radius: f32,
    axis: Vec3,
    phase: f32,
    bearing: Vec3,
    floor: f32,
}

impl Bole {
    fn at(&self, t: f32) -> Vec3 {
        let bend = (t / self.knot).min((1. - t) / (1. - self.knot));
        self.base.lerp(self.trunk_top, t) + self.crook * bend
    }
}

impl Tree {
    // The nominal bole excludes the fluted root buttresses. Both
    // physical contact and all rings below the first bend follow it.
    fn bole(self, height: f32) -> Bole {
        let Self {
            root,
            seed,
            kind,
            lod,
            ..
        } = self;
        let habit = kind.habit();
        let phase = TAU * lane(seed, 1);
        let bearing = radial(phase);
        let lean = bearing * ((lane(seed, 2) - 0.45) * (0.25 - habit.taper * 0.15));
        let axis = (Vec3::Y + lean) * height;
        let maturity = self.maturity();
        let floor = (habit.floor + (lane(seed, 3) - 0.5) * 0.18 + (0.5 - maturity) * 0.06)
            .clamp(0.08, 0.80);
        let radius = height
            * (0.011 + habit.spread * 0.028)
            * (0.56 + 0.49 * maturity + 0.27 * lane(seed, 53));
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

        Bole {
            base,
            trunk_top,
            knot,
            crook,
            radius,
            axis,
            phase,
            bearing,
            floor,
        }
    }

    pub(super) fn walking_trunk(self) -> [(Vec3, Vec3, f32); 3] {
        let bole = self.bole(self.height);
        let halfway = (bole.knot + 1.) * 0.5;
        let kink = bole.at(bole.knot);
        let middle = bole.at(halfway);
        // The two upper spans follow the same straight axis after the
        // kink. Use the wider end of each linear taper for contact.
        let radius = |t| bole.radius * 1.0_f32.lerp(0.14, t);
        [
            (bole.base, kink, bole.radius),
            (kink, middle, radius(bole.knot)),
            (middle, bole.trunk_top, radius(halfway)),
        ]
    }

    pub(super) fn reach(seed: u32, dominant: bool) -> f32 {
        if dominant {
            1390. + 940. * lane(seed, 20)
        } else {
            345. + 225. * lane(seed, 20)
        }
    }

    pub(super) fn priority(seed: u32, distance: f32, dominant: bool) -> f32 {
        distance / Self::reach(seed, dominant)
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

    fn maturity(self) -> f32 {
        (0.36 * f32::from(self.dominant) + lane(self.seed, 18)).min(1.)
    }

    fn spread(self) -> f32 {
        self.kind.habit().spread
            * (0.71 + 0.49 * lane(self.seed, 4))
            * (0.79 + 0.31 * self.maturity())
    }

    // The dominant direction, lean and crown centre come from the
    // same mature bole as the branch sockets. Long-range clustering
    // and distance-dependent thinning never change this footprint.
    pub(super) fn footprint(self, extent: f32) -> Option<CrownSpace> {
        let root = self.root.xz();
        if root.abs().max_element() > extent + 1.30 * self.height + 1. {
            return None;
        }
        let radius = self.height * self.spread() * 1.16 + 0.38;
        let bole = self.bole(self.height);
        let dir = bole.bearing.xz();
        let offset = bole.axis.xz() * (0.5 + 0.5 * bole.floor)
            + dir * (radius * (0.08 + 0.14 * lane(self.seed, 59)));
        let root_radius = 0.46 + 3.8 * bole.radius;
        if (root + offset).abs().max_element() > extent + radius
            && root.abs().max_element() > extent + root_radius
        {
            return None;
        }
        // Shorten the transverse axis slightly, most on spreading
        // hardwoods. Store the extra term of the ellipse metric.
        let cross = dir.perp() * (0.32 + 0.39 * (1. - self.kind.habit().taper));
        Some(CrownSpace {
            root,
            offset,
            radius,
            root_radius,
            cross,
            needles: self.kind.needle(),
        })
    }

    fn trunk_sides(self) -> u32 {
        if self.lod < 47. {
            10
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
        // Alternate bifurcations and three-way fans. The saved
        // near triangles fund five bent roots and two extra stem ribs.
        let tips = self.tips();
        let shoots = if tips == 3 {
            n * 3 - n.div_ceil(2)
        } else {
            n * tips
        };
        let trunk = self.trunk_sides() * if self.lod < 124. { 2 } else { 1 };
        let roots = if self.lod < ROOT_RANGE {
            ROOTS * ROOT_TRIS
        } else {
            0
        };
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
            + n * 8
            + shoots * 4
            + self.forks().min(n) * fork_cost) as usize
    }

    fn emit(self, mesh: &mut Batch, limit: f32, aerial: bool, ground: &Batch) {
        self.build::<false>(mesh, limit, aerial, ground, &mut CrownBounds::default());
    }

    pub(super) fn crown_bounds(self) -> (f32, f32, f32, f32) {
        debug_assert_eq!(self.root, Vec3::ZERO);
        debug_assert_eq!(self.lod, 0.);
        let mut bounds = CrownBounds {
            base: self.height,
            ..default()
        };
        // In this specialization no vertices or indices are written. These
        // empty batches own no buffers and the optimiser drops them entirely.
        let empty = Batch::default();
        self.build::<true>(&mut Batch::default(), 1., false, &empty, &mut bounds);
        // Allow for the shared wind shader at full gust strength.
        let floor = (bounds.base - 0.12).max(0.);
        (
            bounds.top + 0.12,
            bounds.radius2.sqrt() + 0.32,
            floor,
            bounds.stem_radius(floor),
        )
    }

    fn build<const MEASURE: bool>(
        self,
        mesh: &mut Batch,
        limit: f32,
        aerial: bool,
        ground: &Batch,
        bounds: &mut CrownBounds,
    ) {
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
        let flush = kind.flush();
        let bole = self.bole(height);
        let Bole {
            base,
            trunk_top,
            knot,
            radius,
            axis,
            phase,
            bearing,
            floor,
            ..
        } = bole;
        let maturity = self.maturity();
        let span = 1. - floor;
        let width = height
            * (2. - vertical)
            * self.spread()
            * (1. + self.grouping * if needle { 0.61 } else { 0.84 });
        // Compensate for a distant stem narrowing to a subpixel point.
        // Scale from its faded radius so a retiring tree cannot leave
        // a dark stake at the edge of a stand.
        let stem_radius = radius * (1. + 0.66 * smooth((lod - 85.) / 195.));
        let bark = match kind {
            Species::Aspen => Vec3::new(2.7, 3.3, 3.9),
            Species::Spruce => Vec3::new(0.64, 0.67, 0.76),
            Species::Cypress => Vec3::new(0.86, 0.78, 0.72),
            Species::Larch => Vec3::new(1.12, 0.86, 0.62),
            Species::Fig => Vec3::new(1.23, 1.22, 1.01),
            Species::Kapok => Vec3::new(1.28, 1.29, 1.36),
            Species::StonePine => Vec3::new(1.23, 0.91, 0.75),
            Species::Acacia => Vec3::new(0.79, 0.74, 0.68),
            Species::Oak => Vec3::ONE,
        } * (0.77 + 0.57 * lane(seed, 37));
        // The same soil ramp as the ground shader. Exposed, dry bases
        // bleach warm, while damp buttresses carry a dark moss line.
        let stain = if !MEASURE && lod < 47. {
            let soil = grid::loose_contact(ground, root.xz()).map_or(0.38, |(_, soil)| soil);
            let wet = 1. - smooth((soil + 0.04) / 0.66);
            Vec3::ONE.lerp(
                Vec3::new(1.22, 1.05, 0.88).lerp(Vec3::new(0.48, 0.78, 0.42), wet),
                smooth((47. - lod) / 21.) * (0.64 + 0.36 * lane(seed, 237)),
            )
        } else {
            Vec3::ONE
        };
        let stem = |t: f32| bole.at(t);
        let joint = |f: f32| {
            stem(((f * height + 2. * radius) / (0.93 * height + 2. * radius)).clamp(0., 1.))
        };
        if MEASURE {
            // Same crooked stem, four ring heights and taper as nearby
            // timber. Maximum radial gains include the fluted root flare.
            let ring = |t: f32, gain: f32| stem_radius * gain * 1f32.lerp(0.14, t);
            let lower = stem(0.102);
            let bend = stem(knot);
            bounds.wood(base, lower, ring(0., 2.115), ring(0.102, 1.165));
            bounds.wood(lower, bend, ring(0.102, 1.165), ring(knot, 1.));
            bounds.wood(bend, trunk_top, ring(knot, 1.), ring(1., 1.));
        } else if aerial {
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
                Bark::Stem(ground, seed, smooth((124. - lod) / 18.)),
                None,
            );
        } else {
            // Share rings between segments for smooth fluted bark and
            // a continuous grain running from the root flare to the tip.
            let (u, v) = bark_axes((trunk_top - base).normalize(), Some(seed));
            let sides = self.trunk_sides();
            let [left, top, right, bottom] = stem_uv(seed);
            let flare = smooth((47. - lod) / 21.);
            let detail = if sides == 10 { flare } else { 1. };
            // A slow spiral carries the raised flutes into the crown.
            // Juvenile, smooth-barked aspen have much shallower ridges.
            let relief = match kind {
                Species::Aspen => 0.22,
                Species::Fig | Species::Kapok => 0.56,
                _ => 1.,
            } * (0.59 + maturity * 0.41);
            let spiral = (lane(seed, 178) - 0.5) * 0.81 * relief * flare;
            let foot_light = 0.56f32.lerp(0.71, smooth((106. - lod) / 58.));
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
                    let (ray, f) = stem_ray(side, sides, detail, spiral * t.sqrt());
                    let rib = if side % 2 == 0 { 0.5 } else { -0.5 };
                    let ridge = (lane(seed, 180 + side % sides) - 0.5).lerp(rib, 0.56) * relief;
                    let gain = match row {
                        0 => 0.68 + 0.87 * ridge,
                        1 => 0.33 * ridge,
                        _ => 0.,
                    };
                    let dir = u * ray.x + v * ray.y;
                    let r = stem_radius * (1. + gain * flare) * 1.0f32.lerp(end, t);
                    let light = foot_light.lerp(1., t) * (1. + ridge * flare * 0.52);
                    let edge = Vec3::ONE.lerp(
                        stain,
                        match row {
                            0 => 1.,
                            1 => 0.14 + 0.32 * lane(seed, 191 + side % sides),
                            _ => 0.,
                        },
                    );
                    let point = center + dir * r;
                    mesh.vertex(
                        if row == 0 {
                            seated(ground, point)
                        } else {
                            point
                        },
                        (bark * edge * light)
                            .extend(ring_seam(side, sides, 1))
                            .to_array(),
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
        if lod < ROOT_RANGE {
            let (rise, sweep, girth) = kind.root_profile();
            let flex = smooth((ROOT_RANGE - lod) / 14.);
            let (u, v) = bark_axes((trunk_top - base).normalize(), Some(seed));
            for i in 0..ROOTS {
                let run = (2.48 + 1.90 * lane(seed, 229 + i).powi(2)) * sweep;
                if MEASURE {
                    // The toe bounds every transverse section. Keep its
                    // entire radius in the low-stem collision envelope,
                    // independent of the rendered slope and detail level.
                    bounds.wood(root, root, run * radius, 0.);
                    continue;
                }
                let (s, c) =
                    (i as f32 * TAU / ROOTS as f32 + (lane(seed, 214 + i) - 0.5) * 0.59).sin_cos();
                let side = ((u * c + v * s) * Vec3::new(1., 0., 1.)).normalize();
                let lip = (0.046 + lane(seed, 221 + i) * 0.055) * rise;
                let socket = joint(lip * flex) + side * (0.39 * radius * flex);
                Buttress {
                    socket,
                    side,
                    radius: radius * flex,
                    run,
                    girth,
                    seed: scramble(seed.wrapping_add(i + 420)),
                }
                .emit(mesh, ground, root, bark * stain);
            }
        }
        let warmth = lane(seed, 6) - 0.5;
        // Flushes of lighter new foliage are most conspicuous against
        // the dark mature hardwoods of the tropical understory.
        let young_tint = if matches!(kind, Species::Fig | Species::Kapok) {
            Vec3::ONE.lerp(Vec3::new(1.47, 1.09, 0.78), lane(seed, 31).powi(4))
        } else {
            Vec3::ONE
        };
        let tint = habit.tint
            * young_tint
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
        if MEASURE {
            // The largest central lobe spans 1.30 radii and 1.07 half
            // heights. Include the staggered conifer skirt and stem lean.
            bounds.top = bounds.top.max(center.y + half * 1.07);
            bounds.base = center.y - half * 1.07;
            bounds.radius2 = bounds
                .radius2
                .max((axis.xz().length() + width * (1.30 * fullness).max(0.50)).powi(2));
        } else {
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
            let (t, spread) = crown_profile(kind, t, lane(k, 51));
            let taper = 1. - habit.taper * t * 0.94;
            let shape = (0.70 + 0.30 * (t * std::f32::consts::PI).sin()).lerp(1., habit.taper);
            // A dominant limb and its neighbours reach into the same
            // canopy gap, leaving a shorter, sheltered side to this tree.
            let exposure = dir.dot(bearing) * (0.08 + 0.14 * lane(seed, 59));
            // An irregular gap on the lee side breaks the silhouette. The
            // adjacent limbs share the same damage, not independent jitter.
            let gap =
                smooth((-dir.dot(bearing) - 0.60) * 2.5) * smooth((lane(seed, 65) - 0.31) / 0.69);
            let reach = width
                * shape
                * taper
                * spread
                * (1. - 0.43 * gap)
                * (0.78 + lane(k, 2) * 0.41 + exposure);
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
                    let lift = flush.elbow;
                    let p = fork.lerp(tip, 0.42 + 0.27 * lane(k, 33));
                    tip.lerp(p + (across * sway + Vec3::Y * lift) * reach, split)
                } else {
                    tip
                };
                let neck = thickness
                    * (0.12 * smooth((114. - lod) / 35.) + if bend { 0.19 * split } else { 0. });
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
                if lod < 63. && i + elbows < forks {
                    // The spur tapers back into the supporting limb.
                    let join = fork.lerp(elbow, 0.46 + 0.51 * lane(k, 14));
                    let rise = lane(k, 15) - 0.29;
                    let side = across * if lane(k, 16) < 0.5 { -0.26 } else { 0.26 };
                    let spur = dir * 0.23 + side + Vec3::Y * rise * 0.63;
                    let end = join + spur * reach * split;
                    let r = thickness * 0.21 * split;
                    if MEASURE {
                        bounds.wood(join, end, r, 0.);
                    } else {
                        timber(
                            mesh,
                            [join, end],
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
            // As each branch tapers, move the leaves inwards as well.
            // A shrinking tuft centred on the old tip would hang in air.
            let c = root + axis * line + dir * reach * (0.49 * strength);
            let half_height = half * (0.26 + lane(k, 4) * 0.19) * taper;
            let r = width * (if needle { 0.36 } else { 0.45 } + 0.15 * lane(k, 5)) * taper;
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
            let sockets = {
                // Each bough has length, lateral spread and depth.
                // Distant sprays fold into the core before culling.
                // Only the exposed wood extends down to the low crotch.
                // The first leaves on a leader emerge midway to its tip.
                let node = if primary { fork.lerp(tip, 0.63) } else { fork };
                let a = (root + axis * line).lerp(node, strength);
                let droop = match kind {
                    // Old lower whorls sag under their own weight. The
                    // leader and this year's shoots turn toward the light.
                    Species::Spruce | Species::Larch => {
                        (0.26 * t - 0.27 + 0.36 * (lane(k, 19) - 0.5)) * reach
                    }
                    Species::Cypress => (0.18 + 0.20 * lane(k, 19)) * half_height,
                    Species::Acacia | Species::StonePine => {
                        (lane(k, 19) - 0.36) * half_height * 0.56
                    }
                    _ => (lane(k, 19) - 0.45) * half_height * 1.21,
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
                let heel = if needle { a } else { a.lerp(c, 0.36) };
                let roll = (lane(k, 28) - 0.5) * if needle { 1.26 } else { 1.48 } * flush.roll;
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
                let [[ls, lt], [rs, rt]] = leaf::shoulders(needle);
                let points = [
                    (heel - base, 0.55, 0., 1., flex),
                    (heel + base, 0.61, 1., 1., flex),
                    (drop - end, 0.94, 0., 0., 0.98),
                    (drop + end, 0.91, 1., 0., 1.),
                    (neck, 0.93, mid, 0.68, 0.36),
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
                // The middle spray shares an edge with both side shoots.
                // A common wind weight keeps the three joints attached.
                [left.lerp(right, 0.5), right, left]
            };
            for s in 0..self.tips() {
                // Stagger the surviving side of each bifurcation.
                if i % 2 == 0 && s == 1 + ((i >> 1) & 1) {
                    continue;
                }
                let lateral = [0., 0.65, -0.65][s as usize] * flush.fan;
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
                let r = r.min(cap) * taper;
                if MEASURE {
                    // A tip lies within 2.21 r horizontally of its socket
                    // (the roll axis is perpendicular to the shoot). Skip
                    // the expensive roll if the entire fan is interior.
                    let inside = bounds.radius2.sqrt() - 2.21 * r;
                    if inside > 0.
                        && base.xz().length_squared() <= inside * inside
                        && base.y - 2.2 * r >= bounds.base
                        && base.y + 2.0 * r <= bounds.top
                    {
                        continue;
                    }
                }
                // New needles hang below old spruce whorls, while poplar
                // and cypress leaders turn upwards. Keep the same range
                // of displacement used by the interior bounds test.
                let rise = (flush.rise + (lane(k, 11 + s) - 0.5) * 0.59 + 0.10 * (t - 0.5))
                    .clamp(-0.61, 0.39);
                let end = base + (dir + across * lateral + Vec3::Y * rise) * r * 1.57;
                let roll = (lane(k, 22 + s) - 0.5) * 2.6 * flush.roll;
                let (sin, cos) = roll.sin_cos();
                let side =
                    ((across - dir * lateral) * cos + Vec3::Y * sin) * (r * 0.89 * flush.fan);
                // The two leaf fans twist around a common midrib. Outer
                // leaflets curl down and show their shaded undersides.
                let twist = (lane(k, 86 + s) - 0.5) * r * if needle { 0.24 } else { 0.64 };
                let flank = side * (0.84 + 0.22 * lane(k, 90 + s)) + Vec3::Y * twist;
                let ridge = Vec3::Y * r * (0.13 + 0.19 * lane(k, 16 + s));
                let flush = if needle {
                    Vec3::new(1.10, 1.18, 0.91)
                } else {
                    Vec3::new(1.32, 1.13, 0.78)
                };
                let pigment = leaves * Vec3::ONE.lerp(flush, lane(k, 95 + s).powi(2));
                // Fold the sprig along its midrib so both parts have depth
                // and receive sunlight from different angles.
                let flex = tip_flex;
                let points = [
                    (end - flank, 0., 0., 1.08, flex),
                    (base - side - ridge, 0., 1., 0.58, 0.77 * flex),
                    (base, 0.5, 1., 0.62, 0.77 * flex),
                    (end + ridge, 0.5, 0., 1.24, flex),
                    (base + side - ridge, 1., 1., 0.58, 0.77 * flex),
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
}

// A distant tree needs a trunk (3) and a crown (8 or 12). Reserve these
// before allocating twigs. A dense patch just under the camera must
// never consume the entire forest budget and leave bare hills behind it.
const SKELETON: usize = 15;
const STAND_LIMIT: usize = 5_800;

// Spend pressure on the distance beyond the nearest stems. Scaling
// absolute distance made a few steps in dense woods erase entire
// buttresses. The quadratic shoulder starts with zero added slope.
// Only extreme crowding may tax a trunk directly at the observer.
fn scaled_lod(lod: f32, scale: f32) -> f32 {
    let offset = (lod - 5.).max(0.);
    lod + (scale - 1.) * offset * offset / (offset + 5.) + 4. * (scale - 10.).max(0.)
}

fn detail_scale(trees: &[Tree], quota: usize) -> f32 {
    let fits = |scale: f32| {
        let mut left = quota;
        for mut tree in trees.iter().copied() {
            tree.lod = scaled_lod(tree.lod, scale);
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
    // At scale 128 even a trunk at zero distance uses the terminal
    // skeleton, bounding the search on a fully occupied stand.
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
    let rank = |a: &Tree, b: &Tree| {
        a.priority
            .total_cmp(&b.priority)
            .then_with(|| a.seed.cmp(&b.seed))
    };
    let count = STAND_LIMIT.min(quota / SKELETON);
    let limit = if trees.len() > count {
        // A rainforest can carry several times as many sites as fit.
        // Keep the exact same order statistic without sorting discarded
        // trees. Sort only the retained set for deterministic upload.
        let cutoff = trees.select_nth_unstable_by(count, rank).1.priority;
        trees.truncate(count);
        cutoff.max(1e-6)
    } else {
        1.
    };
    trees.sort_unstable_by(rank);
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
            tree.lod = scaled_lod(tree.lod, scale);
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
    fn pedestrian_centreline_matches_the_rendered_kink_before_the_crown() {
        for kind in [
            Species::Kapok,
            Species::Cypress,
            Species::Acacia,
            Species::Spruce,
        ] {
            for seed in 1..=32 {
                let tree = Tree::new(Vec3::ZERO, seed, kind, 0.75, 0., seed % 2 == 0);
                let [(base, bend, radius), (a, mid, wide), (b, tip, narrow)] = tree.walking_trunk();
                assert_eq!((bend, mid), (a, b));
                assert!(mid.distance(bend.lerp(tip, 0.5)) < 1e-5);
                assert!(radius > wide && wide > narrow && narrow > 0.);
                assert_eq!(base, Vec3::NEG_Y * (2. * radius));
                assert!(bend.y > 0.);
                let mut mesh = Batch::default();
                tree.emit(&mut mesh, 1., false, &Batch::default());
                // Two lower rings include the flutes. The ring at the
                // kink is a regular decagon, with the seam duplicated.
                let n = tree.trunk_sides() as usize;
                let first = 2 * (n + 1);
                let ring = &mesh.positions[first..first + n];
                let center = ring.iter().copied().map(Vec3::from_array).sum::<Vec3>() / n as f32;
                assert!(center.distance(bend) < 1e-5);
                let t = (bend.y - base.y) / (tree.height * 0.93 - base.y);
                for (i, &point) in ring.iter().enumerate() {
                    let vertex = Vec3::from_array(point);
                    let end = Vec3::from_array(mesh.positions[first + n + 1 + i]);
                    let r = vertex.distance(bend);
                    assert!((r - radius * (1. - 0.86 * t)).abs() < 1e-5);
                    // Bound both halves of every rendered bark edge.
                    assert!(r <= wide + 1e-5);
                    assert!(vertex.lerp(end, 0.5).distance(mid) <= narrow + 1e-5);
                    assert!(end.distance(tip) <= narrow + 1e-5);
                }
            }
        }
    }

    #[test]
    fn branch_pressure_preserves_the_nearest_stems_and_always_has_a_budget_floor() {
        for scale in [1., 2., 4., 6., 8., 10.] {
            assert_eq!(scaled_lod(5., scale), 5.);
            assert!(scaled_lod(8., scale) < ROOT_RANGE - 14.);
            assert!((scaled_lod(5.01, scale) - 5.01).abs() < 0.001);
        }
        assert!(scaled_lod(0., 128.) > branch_reach(0));
    }

    #[test]
    fn mature_bounds_enclose_the_full_resolution_crown_for_each_habit() {
        use Species::*;
        for kind in [
            Spruce, Larch, Oak, Aspen, StonePine, Cypress, Acacia, Kapok, Fig,
        ] {
            for dominant in [false, true] {
                for seed in 0..16 {
                    let growth = lane(seed, 251);
                    let tree = Tree::new(Vec3::ZERO, seed, kind, growth, 0., dominant);
                    let (top, radius, base, stem_radius) = tree.crown_bounds();
                    let mut mesh = Batch::default();
                    tree.emit(&mut mesh, 1., false, &Batch::default());
                    assert!(base >= 0. && base < top && radius > 0.);
                    for (&point, uv) in mesh.positions.iter().zip(&mesh.uv) {
                        let p = Vec3::from_array(point);
                        assert!(p.y <= top && p.xz().length() <= radius);
                        if !bark_uv(*uv) {
                            assert!(p.y.max(0.) >= base);
                        } else if p.y <= base {
                            assert!(p.xz().length() <= stem_radius);
                        }
                    }
                    assert!(0. < stem_radius && stem_radius <= radius);
                    for &[a, b, c] in mesh.idx.as_chunks::<3>().0 {
                        if !bark_uv(mesh.uv[a as usize]) {
                            continue;
                        }
                        let [p, q, r] =
                            [a, b, c].map(|i| Vec3::from_array(mesh.positions[i as usize]));
                        for (a, b) in [(p, q), (q, r), (r, p)] {
                            if (a.y < base) != (b.y < base) {
                                let cut = a.lerp(b, (base - a.y) / (b.y - a.y));
                                assert!(cut.xz().length() <= stem_radius);
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn species_profiles_retain_a_closed_height_range_and_distinct_habits() {
        for species in [
            Species::Oak,
            Species::Fig,
            Species::Kapok,
            Species::StonePine,
            Species::Acacia,
            Species::Aspen,
            Species::Spruce,
            Species::Larch,
            Species::Cypress,
        ] {
            for i in 0..1000 {
                let (t, spread) = crown_profile(species, i as f32 / 1000., lane(i, 51));
                assert!((0. ..=1.).contains(&t) && (0.6..1.25).contains(&spread));
            }
        }
        let middle = |kind| crown_profile(kind, 0.5, 0.5);
        assert!(middle(Species::Acacia).0 > middle(Species::Oak).0);
        assert!(middle(Species::Cypress).1 < middle(Species::Aspen).1);
        let whorl = |t| crown_profile(Species::Spruce, t, 0.5).0;
        assert!(whorl(0.51) - whorl(0.49) > whorl(0.54) - whorl(0.52));
    }

    #[test]
    fn every_stem_ring_converges_to_the_next_outline_without_inverting() {
        for (sides, coarse) in [(10, 5), (5, 3)] {
            for i in 0..=32 {
                let detail = i as f32 / 32.;
                let ray = |j| stem_ray(j, sides, detail, detail * 0.4);
                assert_eq!(ray(0).0, ray(sides).0);
                for j in 0..sides {
                    let (a, u) = ray(j);
                    let (b, v) = ray(j + 1);
                    assert!(u < v && a.perp_dot(b) > 0.);
                    if i == 0 {
                        let t = u * coarse as f32;
                        let k = t.floor() as u32;
                        let corner = |j| stem_ray(j, coarse, 1., 0.).0;
                        let target = corner(k).lerp(corner(k + 1), t.fract());
                        assert!(a.distance(target) < 1e-6);
                    }
                }
            }
        }
    }

    #[test]
    fn dry_limb_grain_survives_elbow_removal() {
        let [u, top, v, bottom] = BARK;
        for seed in 0..16 {
            let elbow = Vec3::new(0.2, 1., 0.);
            let tip = Vec3::new(1., 1.8, 0.3);
            let build = |p, reach| {
                let mut mesh = Batch::default();
                timber(
                    &mut mesh,
                    [Vec3::ZERO, p],
                    0.16,
                    0.06,
                    3,
                    Vec3::ONE,
                    Bark::Limb(seed),
                    reach,
                );
                mesh
            };
            let bent = build(elbow, Some((tip, 1.)));
            let simple = build(tip, None);
            for i in (0..8).step_by(2) {
                assert_eq!(bent.uv[i], simple.uv[i]);
                assert_eq!(bent.uv[8][1], simple.uv[i + 1][1]);
                assert!(bent.uv[i + 1][1] > bent.uv[8][1]);
                assert!(bent.uv[i + 1][1] < bent.uv[i][1]);
            }
            for [s, t] in bent.uv {
                assert!((u..=v).contains(&s));
                assert!((top..top.lerp(bottom, 0.65)).contains(&t));
            }
        }
    }

    #[test]
    fn stem_grain_and_tint_survive_ring_removal() {
        for seed in 0..16 {
            let mut tree = Tree::new(Vec3::ZERO, seed, Species::Oak, 1., 100., true);
            let mut near = Batch::default();
            let mut far = Batch::default();
            tree.lod = 105.999;
            tree.emit(&mut near, 1., false, &Batch::default());
            tree.lod = 106.;
            tree.emit(&mut far, 1., false, &Batch::default());
            let n = tree.trunk_sides() as usize + 1;
            for side in 0..n {
                for end in 0..2 {
                    let i = side + 2 * end * n;
                    let j = side * 2 + end;
                    for k in 0..2 {
                        assert!((near.uv[i][k] - far.uv[j][k]).abs() < 1e-6);
                    }
                    for k in 0..3 {
                        assert!((near.colors[i][k] - far.colors[j][k]).abs() < 1e-6);
                    }
                }
            }
        }
    }

    #[test]
    fn tapered_stems_keep_the_root_seam() {
        for seed in 0..16 {
            let mut tree = Tree::new(Vec3::ZERO, seed, Species::Oak, 1., 100., true);
            let mut near = Batch::default();
            let mut far = Batch::default();
            tree.lod = 123.999;
            tree.emit(&mut near, 1., false, &Batch::default());
            tree.lod = 124.;
            tree.emit(&mut far, 1., false, &Batch::default());
            for (a, b) in [(0, 1), (10, 4)] {
                for k in 0..2 {
                    assert!((near.uv[a][k] - far.uv[b][k]).abs() < 1e-6);
                }
            }
        }
    }

    #[test]
    fn downhill_roots_follow_the_actual_mesh_without_moving_the_crown() {
        let mut slope = grid::plane();
        for [x, y, z] in &mut slope.positions {
            *y = 1300. - 1.15 * *x + 0.55 * *z + 0.21 * (*x * 1.7).sin();
        }
        for kind in [
            Species::Spruce,
            Species::Oak,
            Species::Kapok,
            Species::Fig,
            Species::Acacia,
        ] {
            for seed in 0..8 {
                let root = Vec3::Y * contact(&slope, Vec2::ZERO).unwrap();
                let tree = Tree::new(root, seed, kind, 1., 4., true);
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
                let end = start + ROOTS as usize * ROOT_VERTICES;
                assert_eq!(
                    original.positions[ring..start],
                    seated.positions[ring..start]
                );
                assert_eq!(original.positions[end..], seated.positions[end..]);
                for &[x, y, z] in &seated.positions[..ring] {
                    assert!(y <= contact(&slope, Vec2::new(x, z)).unwrap());
                }
                // A root can bridge a hollow even when its endpoints are
                // seated. Check both buried edges between every section.
                for root in seated.positions[start..end].chunks_exact(ROOT_VERTICES) {
                    for side in [0, 2] {
                        for row in 0..4 {
                            let i = 3 * row + side;
                            let a = Vec3::from_array(root[i]);
                            let b = Vec3::from_array(root[(i + 3).min(ROOT_VERTICES - 1)]);
                            for t in [0.25, 0.5, 0.75] {
                                let p = a.lerp(b, t);
                                assert!(p.y < contact(&slope, p.xz()).unwrap());
                            }
                        }
                    }
                }
                let mut changed = 0;
                for i in start..end {
                    let a = Vec3::from_array(original.positions[i]);
                    let b = Vec3::from_array(seated.positions[i]);
                    assert_eq!(a.xz(), b.xz());
                    let floor = contact(&slope, b.xz()).unwrap();
                    match (i - start) % ROOT_VERTICES {
                        1 => assert_eq!(a, b),
                        4 | 7 => assert!(b.y > floor),
                        10 => assert!((b.y - floor).abs() <= 0.02 * tree.height),
                        _ => assert!(b.y < floor),
                    }
                    changed += usize::from(a.y != b.y);
                }
                assert!(changed > ROOTS as usize * 6);
            }
        }
    }

    #[test]
    fn soil_stains_stop_below_the_live_crown_and_fade_with_the_flutes() {
        let mut ground = grid::plane();
        ground.ecology.resize(ground.positions.len(), [1., 0.]);
        let mut render = |lod, soil| {
            ground.colors = vec![[0., 0., 0., soil]; ground.positions.len()];
            let mut tree = Tree::new(Vec3::ZERO, 19, Species::Oak, 1., 0., true);
            tree.lod = lod;
            let mut mesh = Batch::default();
            tree.emit(&mut mesh, 1., false, &ground);
            mesh
        };
        let wet = render(3., 0.02);
        let dry = render(3., 0.87);
        assert_eq!(wet.positions, dry.positions);
        assert_eq!(wet.uv, dry.uv);
        assert!(wet.colors[0][0] < dry.colors[0][0]);
        for (i, uv) in wet.uv.iter().enumerate() {
            if !bark_uv(*uv) {
                assert_eq!(wet.colors[i], dry.colors[i]);
            }
        }
        assert_eq!(render(47., 0.02).colors, render(47., 0.87).colors);
    }

    #[test]
    fn outer_roots_are_inside_the_stem_before_they_retire() {
        for kind in [Species::Spruce, Species::Kapok, Species::Oak] {
            let mut tree = Tree::new(Vec3::ZERO, 37, kind, 1., 0., true);
            tree.lod = ROOT_RANGE - 0.01;
            let mut mesh = Batch::default();
            tree.emit(&mut mesh, 1., false, &Batch::default());
            let start = ((tree.trunk_sides() + 1) * (tree.trunk_sections() + 1)) as usize;
            for root in mesh.positions[start..]
                .chunks_exact(ROOT_VERTICES)
                .take(ROOTS as usize)
            {
                for (i, &p) in root.iter().enumerate() {
                    let p = Vec3::from_array(p);
                    if i != 1 {
                        assert!(p.xz().length() < 0.001);
                    }
                    assert!(p.y < 0.001);
                }
            }
        }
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
                let roots = if tree.lod < ROOT_RANGE {
                    ROOT_VERTICES * ROOTS as usize
                } else {
                    0
                };
                let core = roots
                    + (if tree.lod < 124. {
                        tree.trunk_sections() + 1
                    } else {
                        1
                    }) as usize
                        * (tree.trunk_sides() + 1) as usize;
                let core = core + usize::from(tree.lod >= 124.);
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
