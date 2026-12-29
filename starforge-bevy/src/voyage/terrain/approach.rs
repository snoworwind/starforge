//! A preflight sweep of the *entire* vertical approach. Static terrain and
//! the flight computer's prescribed path make this independent of frame
//! rate. Collision runs on its own local height lattice, never on a
//! camera-dependent render LOD or on modified terrain.
use super::*;
mod canopy;
mod detail;
mod jacks;
#[cfg(test)]
pub(in crate::voyage) use jacks::{check_lift_vertex, check_vertex};
mod manual;
mod stone;
pub(in crate::voyage) use manual::Guard;
mod traverse;
pub(in crate::voyage) use traverse::{TRANSFER_CLEARANCE, transfer_blocked};

mod shell;
#[cfg(test)]
use shell::roots as columns;
const SPACING: f32 = 4.;
const HALF: i32 = 14;
const MARGIN: f32 = 0.12;

#[derive(Clone, Copy, Debug)]
struct Column {
    center: Vec3,
    half: Vec3,
}

impl Column {
    fn span(self, rotation: Quat, pad: f32) -> Vec3 {
        let extent = self.half + Vec3::splat(pad);
        (rotation * Vec3::X).abs() * extent.x
            + (rotation * Vec3::Y).abs() * extent.y
            + (rotation * Vec3::Z).abs() * extent.z
    }
}

// Intersect the time intervals for all 13 separating axes of a box
// and triangle. The triangle is expressed relative to the initial
// centre in box coordinates. A zero-width grazing interval is a hit.
#[cfg(test)]
fn swept_triangle(tri: [Vec3; 3], half: Vec3, travel: Vec3) -> Option<f32> {
    sweep(tri, half, travel, None)
}

// For ground contact extrude the three edges to a closed solid below the
// triangle. A ship can enter a survey with its keel already below the
// safety surface. A two-sided open triangle would let it pass underneath.
fn sweep(tri: [Vec3; 3], half: Vec3, travel: Vec3, up: Option<Vec3>) -> Option<f32> {
    let [a, b, c] = tri;
    let mut enter = 0.0f32;
    let mut leave = 1.0f32;
    let mut overlap = |axis: Vec3| {
        let d = axis.dot(travel);
        let reach = axis.abs().dot(half);
        let [x, y, z] = tri.map(|p| axis.dot(p));
        let mut low = x.min(y).min(z) - reach;
        let mut high = x.max(y).max(z) + reach;
        if let Some(vertical) = up {
            let projection = vertical.dot(axis);
            // Side normals and axes crossed with the vertical have
            // zero projection in exact arithmetic. Treat a residual
            // from their cross product as zero.
            if projection > 1e-6 * axis.length() {
                low = f32::NEG_INFINITY;
            } else if projection < -1e-6 * axis.length() {
                high = f32::INFINITY;
            }
        }
        if d.abs() < 1e-8 {
            return low <= 1e-7 && high >= -1e-7;
        }
        let (first, last) = if d > 0. { (low, high) } else { (high, low) };
        enter = enter.max(first / d);
        leave = leave.min(last / d);
        enter <= leave
    };
    if !overlap((b - a).cross(c - a)) {
        return None;
    }
    for axis in [Vec3::X, Vec3::Y, Vec3::Z] {
        if !overlap(axis) {
            return None;
        }
        for edge in [b - a, c - b, a - c] {
            if !overlap(edge.cross(axis)) {
                return None;
            }
        }
    }
    if let Some(vertical) = up {
        for axis in [b - a, c - b, a - c, Vec3::X, Vec3::Y, Vec3::Z] {
            if !overlap(axis.cross(vertical)) {
                return None;
            }
        }
    }
    Some(enter)
}

// Cache a one-metre lattice in four-metre blocks. Every post in a
// block contributes to its upper bound, including isolated pinnacles.
// Sampling lazily avoids querying the corners outside swept footprints.
const DETAIL: usize = 4;
const WIDTH: usize = DETAIL + 1;
struct Tile {
    detail: detail::Detail,
    height: [f32; WIDTH * WIDTH],
    highest: f32,
}
struct Patch {
    stones: stone::Stones,
    sampler: Box<dyn Fn(f32, f32) -> f32 + Sync + Send>,
    posts: Vec<std::sync::OnceLock<f32>>,
    tiles: Vec<std::sync::OnceLock<Tile>>,
    rows: usize,
    half: i32,
    pitch: usize,
}

impl Patch {
    fn build(sample: impl Fn(f32, f32) -> f32 + Sync + Send + 'static) -> Self {
        Self::corridor(0., sample)
    }

    // Orient +Z along the ground track. The strip grows only along
    // the track, never to a large square around a diagonal route.
    fn corridor(length: f32, sample: impl Fn(f32, f32) -> f32 + Sync + Send + 'static) -> Self {
        Self::area(HALF, length, sample)
    }

    fn area(
        half: i32,
        length: f32,
        sample: impl Fn(f32, f32) -> f32 + Sync + Send + 'static,
    ) -> Self {
        let pitch = 2 * half as usize * DETAIL + 1;
        let rows = 2 * half as usize + (length / SPACING).ceil() as usize;
        Self {
            stones: default(),
            sampler: Box::new(sample),
            rows,
            half,
            pitch,
            posts: vec![std::sync::OnceLock::new(); pitch * (rows * DETAIL + 1)],
            tiles: (0..(2 * half as usize) * rows)
                .map(|_| std::sync::OnceLock::new())
                .collect(),
        }
    }

    fn tile(&self, x: usize, z: usize) -> &Tile {
        self.tiles[z * (2 * self.half as usize) + x].get_or_init(|| {
            let height = std::array::from_fn(|i| {
                let u = x * DETAIL + i % WIDTH;
                let v = z * DETAIL + i / WIDTH;
                *self.posts[v * self.pitch + u].get_or_init(|| {
                    let mid = (self.pitch / 2) as f32;
                    let step = SPACING / DETAIL as f32;
                    (self.sampler)((u as f32 - mid) * step, (v as f32 - mid) * step)
                })
            });
            let highest = height.iter().copied().fold(f32::NEG_INFINITY, f32::max);
            Tile {
                height,
                highest,
                detail: default(),
            }
        })
    }

    fn survey(p: Position, level: f64) -> Self {
        let frame = p.frame() * bevy::math::DMat3::from_rotation_y(f64::from(p.yaw));
        let center = p.up * (p.radius() + level);
        Self::build(move |x, z| {
            let n = (center + frame * Vec3::new(x, 0., z).as_dvec3()).normalize();
            let world = n * (p.radius() + height(p.body, n));
            (world - center).dot(p.up) as f32
        })
        .stones(p, level, p.yaw, 0.)
    }

    #[cfg(test)]
    fn crosses(&self, col: Column, attitude: Quat, high: f32, low: f32, pad: f32) -> bool {
        self.intersects(col, attitude, Vec3::Y * high, Vec3::Y * (low - high), pad)
    }

    fn intersects(&self, col: Column, attitude: Quat, origin: Vec3, delta: Vec3, pad: f32) -> bool {
        self.stones.crosses(col, attitude, origin, delta, pad)
            || self.ground(col, attitude, origin, delta, pad)
    }

    fn ground(&self, col: Column, attitude: Quat, origin: Vec3, delta: Vec3, pad: f32) -> bool {
        let start = attitude * col.center + origin;
        let end = start + delta;
        let extent = col.half + Vec3::splat(pad);
        let span = col.span(attitude, pad);
        let lo = start.min(end) - span;
        let hi = start.max(end) + span;
        let bottom = lo.y;
        let cell = |k: f32, count: usize| {
            ((k / SPACING).floor() as i32 + self.half).clamp(0, count as i32 - 1) as usize
        };
        let inv = attitude.inverse();
        let travel = inv * delta;
        let cast = detail::Cast {
            start,
            inv,
            travel,
            extent,
            lo,
            hi,
        };
        for z in cell(lo.z, self.rows)..=cell(hi.z, self.rows) {
            for x in cell(lo.x, 2 * self.half as usize)..=cell(hi.x, 2 * self.half as usize) {
                let tile = self.tile(x, z);
                if tile.highest + detail::BAND < bottom {
                    continue;
                }
                let wx = (x as i32 - self.half) as f32 * SPACING;
                let wz = (z as i32 - self.half) as f32 * SPACING;
                if tile.under(self, Vec2::new(wx, wz), &cast) {
                    return true;
                }
            }
        }
        false
    }
}

#[derive(Clone, Copy)]
struct Pose {
    height: f32,
    level: f32,
    pitch: f32,
    blend: f32,
    rotation: Quat,
}

struct Approach {
    origin: Position,
    level: f64,
    tilt: Quat,
    patch: Patch,
    forest: canopy::Forest,
    lift: f32,
    jacks: [jacks::Jack; 6],
    variant: usize,
}

// Parameterize each phase from its highest to its lowest point. The
// launch check therefore walks the actual ascent in reverse. This keeps
// the contact interval at the end and makes it independent of frame time.
#[derive(Clone, Copy)]
enum Phase {
    Engage { start: Quat, finish: Quat },
    Down,
    Lift,
    GoAround,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Obstacle {
    Ground,
    Rock,
    Tree,
}

// Report a witness only when the interval survives angular refinement.
// An expanded parent box is not evidence of contact with a specific part.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    Hull,
    Leg(usize),
    Lift,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Impact {
    obstacle: Obstacle,
    part: Part,
}

impl Impact {
    fn warning(self) -> &'static str {
        match (self.obstacle, self.part) {
            (Obstacle::Tree, Part::Lift) => "树木阻挡舷梯升降台，请移向空地",
            (Obstacle::Rock, Part::Lift) => "岩石阻挡舷梯升降台，请移动落点",
            (Obstacle::Ground, Part::Lift) => "舷梯升降台会提前触地，请移动落点",
            (Obstacle::Tree, Part::Hull) => "树冠侵入船体下降路径，请移向空地",
            (Obstacle::Rock, Part::Hull) => "岩石侵入船体下降路径，请移开船身",
            (Obstacle::Ground, Part::Hull) => "坡面侵入船体下降路径，请移向缓坡",
            (Obstacle::Tree, Part::Leg(_)) => "起落架会碰到树木，请移向空地",
            (Obstacle::Rock, Part::Leg(i)) => [
                "左前支脚会碰到岩石，请移动落点",
                "右前支脚会碰到岩石，请移动落点",
                "左中支脚会碰到岩石，请移动落点",
                "右中支脚会碰到岩石，请移动落点",
                "左后支脚会碰到岩石，请移动落点",
                "右后支脚会碰到岩石，请移动落点",
            ][i],
            (Obstacle::Ground, Part::Leg(i)) => [
                "左前支脚会提前触地，请移动落点",
                "右前支脚会提前触地，请移动落点",
                "左中支脚会提前触地，请移动落点",
                "右中支脚会提前触地，请移动落点",
                "左后支脚会提前触地，请移动落点",
                "右后支脚会提前触地，请移动落点",
            ][i],
        }
    }
}

impl Approach {
    fn pose(&self, t: f64) -> Pose {
        self.at(Phase::Down, t)
    }

    fn at(&self, phase: Phase, t: f64) -> Pose {
        let p = match phase {
            Phase::GoAround => handling::ascend_over(self.origin, 1. - t, self.level),
            Phase::Down => handling::descend_over(self.origin, t, self.level),
            Phase::Lift => {
                let mut p = self.origin;
                p.pitch = 0.;
                p.altitude =
                    self.level + ships::GROUND_CLEARANCE as f64 + handling::HOVER_RISE * (1. - t);
                p
            }
            Phase::Engage { start, finish } => {
                return Pose {
                    height: (self.origin.altitude - self.level) as f32,
                    pitch: self.origin.pitch,
                    level: 0.,
                    blend: 0.,
                    rotation: start.slerp(finish, t as f32),
                };
            }
        };
        let height = (p.altitude - self.level) as f32;
        let blend = tilt_weight(height);
        let rotation = Quat::from_rotation_x(p.pitch).slerp(self.tilt, blend);
        Pose {
            height,
            level: ease((t / 0.42).min(1.)) as f32,
            pitch: p.pitch,
            blend,
            rotation,
        }
    }

    #[cfg(test)]
    fn intersects(&self, t0: f64, t1: f64, a: Pose, b: Pose, depth: u8) -> bool {
        self.interval(Phase::Down, t0, t1, a, b, depth).is_some()
    }

    fn blocked(&self, phase: Phase) -> bool {
        self.collision(phase).is_some()
    }

    fn collision(&self, phase: Phase) -> Option<Impact> {
        self.interval(phase, 0., 1., self.at(phase, 0.), self.at(phase, 1.), 0)
    }

    fn interval(
        &self,
        phase: Phase,
        t0: f64,
        t1: f64,
        a: Pose,
        b: Pose,
        depth: u8,
    ) -> Option<Impact> {
        // Keep the orbital cruise outside the local collision patch.
        // 1,300 m is also the manual flight terrain guard cutover.
        if b.height > 1_300. {
            return None;
        }
        // Each interpolation weight is monotone. Bound pitch variation
        // even when levelling and the downward trim have opposite signs.
        let trim = |h: f32| {
            let h = (h - ships::GROUND_CLEARANCE).max(0.);
            -0.22 * h / (1100. + h)
        };
        let pitch_span = (self.origin.pitch.abs() + 0.22) * (b.level - a.level)
            + (trim(b.height) - trim(a.height)).abs() * b.level;
        // Hull orientations are well inside the short arc (< 2 rad).
        // The spherical interpolation magnifies endpoint error by
        // at most 1/sinc(1), so 1.25 bounds the first term.
        let arc = match phase {
            Phase::Engage { start, finish } => rotation_distance(start, finish) * (t1 - t0) as f32,
            Phase::GoAround => {
                // Pitch magnitude decreases monotonically as we climb.
                // Bound the changing blend separately from the pitch.
                let span = (b.pitch - a.pitch).abs();
                1.25 * span * (1. - a.blend)
                    + (b.blend - a.blend)
                        * (rotation_distance(self.tilt, Quat::IDENTITY) + a.pitch.abs() + span)
            }
            Phase::Lift => (b.blend - a.blend) * rotation_distance(Quat::IDENTITY, self.tilt),
            Phase::Down => {
                1.25 * pitch_span * (1. - a.blend)
                    + (b.blend - a.blend)
                        * (rotation_distance(self.tilt, Quat::IDENTITY)
                            + a.pitch.abs()
                            + pitch_span)
            }
        };
        let split = || {
            let mid = (t0 + t1) * 0.5;
            let m = self.at(phase, mid);
            self.interval(phase, t0, mid, a, m, depth + 1)
                .or_else(|| self.interval(phase, mid, t1, m, b, depth + 1))
        };
        if depth < 16 && (arc > 0.09 || a.height - b.height > 100.) {
            return split();
        }
        let origin = Vec3::Y * a.height;
        let travel = Vec3::Y * (b.height - a.height);
        let inspect = |col: Column, padding: f32, stop: f32| {
            // A moving point at radius r cannot leave its chord tube of
            // radius r*arc. Trees and rocks stay solid even during seating.
            let pad = padding + (col.center.abs() + col.half).length() * arc;
            if self.forest.crosses(col, a.rotation, origin, travel, pad) {
                return Some(Obstacle::Tree);
            }
            if self
                .patch
                .stones
                .crosses(col, a.rotation, origin, travel, pad)
            {
                return Some(Obstacle::Rock);
            }
            // The last half metre is reserved for vertically seating the
            // soles. Never waive soil contact during an angular handoff.
            let stop = if matches!(phase, Phase::Engage { .. }) {
                f32::NEG_INFINITY
            } else {
                stop
            };
            let to = Vec3::Y * (b.height.max(stop) - a.height);
            (a.height >= stop && self.patch.ground(col, a.rotation, origin, to, pad))
                .then_some(Obstacle::Ground)
        };
        // Resolve possible rotation-induced contacts to about 2.6 mm at
        // a 51 m wingtip, or conservatively reject at the recursion cap.
        let resolve = |obstacle, part| {
            if depth >= 18 || arc < 0.00005 {
                Some(Impact { obstacle, part })
            } else {
                split()
            }
        };
        if let Some(hit) =
            shell::contact(self.variant, |col| inspect(col, MARGIN, f32::NEG_INFINITY))
        {
            return resolve(hit, Part::Hull);
        }
        // Fully deployed envelopes contain every retraction state.
        for (i, jack) in self.jacks.iter().enumerate() {
            let leg = if matches!(phase, Phase::Engage { .. }) {
                jack.handoff()
            } else {
                *jack
            };
            if let Some(hit) = leg.contact(|col, stop| inspect(col, 0.035, stop)) {
                return resolve(hit, Part::Leg(i));
            }
        }
        // Include the neutral stop during the handoff from manual flight.
        let shift = if matches!(phase, Phase::Engage { .. }) {
            self.lift.min(0.)
        } else {
            self.lift
        };
        for col in jacks::lift(shift) {
            if let Some(hit) = inspect(col, 0.02, SETTLE) {
                return resolve(hit, Part::Lift);
            }
        }
        None
    }
}

// acos(dot) rounds small rotations to zero in f32, enough for a
// centimetre of motion at a wingtip. Use the relative vector instead.
fn rotation_distance(a: Quat, b: Quat) -> f32 {
    let q = a.inverse() * b;
    2. * Vec3::new(q.x, q.y, q.z).length().atan2(q.w.abs())
}

#[cfg(test)]
pub(super) fn blocked(p: Position, variant: usize) -> bool {
    obstruction(p, variant, 0.).is_some()
}

pub(in crate::voyage) fn go_around_blocked(p: Position, variant: usize) -> bool {
    survey(p, variant).blocked(Phase::GoAround)
}
fn survey(p: Position, variant: usize) -> Approach {
    let level = height(p.body, p.up);
    Approach {
        origin: p,
        level,
        tilt: stance(p),
        patch: Patch::survey(p, level),
        forest: canopy::Forest::survey(p, level, Vec3::ZERO),
        lift: lift_shift(p),
        jacks: jacks::fitted(p),
        variant,
    }
}

pub(super) fn obstruction(p: Position, variant: usize, bank: f32) -> Option<&'static str> {
    let path = survey(p, variant);
    let handoff = path.pose(0.);
    if handoff.height < ships::GROUND_CLEARANCE - 0.0001 {
        return Some("舰腹净空不足，请先垂直爬升");
    }
    let start = Quat::from_rotation_x(p.pitch) * Quat::from_rotation_z(bank);
    if handoff.height <= 1300.
        && rotation_distance(start, handoff.rotation) > 1e-6
        && path.blocked(Phase::Engage {
            start,
            finish: handoff.rotation,
        })
    {
        return Some("调平时船体或起落架会碰到障碍，请先爬升");
    }
    if let Some(impact) = path.collision(Phase::Down) {
        return Some(impact.warning());
    }
    if path.blocked(Phase::Lift) {
        return Some("落点上方净空不足，无法垂直起飞");
    }
    None
}

#[cfg(test)]
mod tests;
