//! Near-field outdoor suit contacts. Keep the persistent geographic
//! position on the planet; rock support and the ballistic offset are
//! reconstructed separately so older journals remain usable.
use super::*;

const EXTENT: f32 = 24.;
const ROAM: f32 = 14.;
const SIDE: usize = 16;
const BOOT: f32 = 0.21;
const SHOULDER: f32 = 0.34;
const STEP: f32 = 0.28;
const HEAD: f32 = 1.94;

#[derive(Default)]
pub(in crate::voyage) struct Footpath(Option<Field>);

struct Field {
    origin: Position,
    faces: Vec<Face>,
    bins: Vec<Vec<usize>>,
    trunks: Vec<Trunk>,
}
#[derive(Clone, Copy)]
struct Trunk {
    a: Vec3,
    b: Vec3,
    radius: f32,
}
#[derive(Clone, Copy)]
struct Face {
    v: [Vec3; 3],
    low: Vec2,
    high: Vec2,
    crest: f32,
}
#[derive(Clone, Copy)]
struct Contact {
    point: Vec3,
    normal: Vec2,
    steep: bool,
}

impl Face {
    fn new(v: [Vec3; 3]) -> Self {
        let [a, b, c] = v;
        let top = a.max(b).max(c);
        Self {
            v,
            low: a.min(b).min(c).xz(),
            high: top.xz(),
            crest: top.y,
        }
    }

    // Maximise height over the intersection of a projected triangle
    // and a round boot. The maximum is at a vertex, an edge/circle
    // crossing, or the uphill point of the circle on the triangle plane.
    fn highest(self, q: Vec2, r: f32) -> Option<Contact> {
        if self.low.max(q).min(self.high).distance_squared(q) > r * r {
            return None;
        }
        let [a, b, c] = self.v;
        let normal = (b - a).cross(c - a);
        let mut best = None;
        let mut peak = f32::NEG_INFINITY;
        let mut push = |p: Vec3| {
            if p.y > peak {
                peak = p.y;
                best = Some(Contact {
                    point: p,
                    normal: (q - p.xz()).normalize_or_zero(),
                    steep: normal.xz().length_squared() > (1.24 * normal.y).powi(2),
                });
            }
        };
        for (p, end) in [(a, b), (b, c), (c, a)] {
            let f = p.xz() - q;
            if f.length_squared() <= r * r {
                push(p);
            }
            let d = end.xz() - p.xz();
            let len = d.length_squared();
            if len < 1e-14 {
                continue;
            }
            let mid = -d.dot(f) / len;
            let gap = r * r - (f + d * mid).length_squared();
            if gap < 0. {
                continue;
            }
            let span = (gap / len).sqrt();
            for t in [mid - span, mid + span] {
                if (0. ..=1.).contains(&t) {
                    push(p + (end - p) * t);
                }
            }
        }
        if normal.y.abs() > 1e-8 {
            let slope = -normal.xz() / normal.y;
            let at = q + slope.normalize_or_zero() * r;
            if [(a, b), (b, c), (c, a)].into_iter().all(|(p, end)| {
                let side = (end.xz() - p.xz()).perp_dot(at - p.xz());
                side * normal.y.signum() <= 1e-6 * normal.y.abs()
            }) {
                push(Vec3::new(at.x, a.y + slope.dot(at - a.xz()), at.y));
            }
        }
        // A horizontal face has infinitely many equal-height candidates.
        // A circle/edge crossing is not its normal: using the first one
        // injects a tangential impulse along a straight cliff. Resolve
        // against the closest projected segment, including its endpoints.
        if let Some(hit) = best.as_mut()
            && normal.xz().length_squared() <= 1e-9 * normal.length_squared()
        {
            let mut separation = f32::INFINITY;
            for (p, end) in [(a, b), (b, c), (c, a)] {
                let axis = end.xz() - p.xz();
                let t = (axis.dot(q - p.xz()) / axis.length_squared().max(1e-15)).clamp(0., 1.);
                let away = q - (p.xz() + axis * t);
                if away.length_squared() < separation {
                    separation = away.length_squared();
                    hit.normal = away.normalize_or_zero();
                }
            }
        }
        best
    }
}

impl Trunk {
    fn clearance(self, q: Vec2, y: f32, h: f32, r: f32) -> Option<(f32, Vec2)> {
        let d = self.b - self.a;
        if y + h < self.a.y - self.radius || y > self.b.y + self.radius {
            return None;
        }
        let fraction = |e: f32| ((e - self.a.y) / d.y.max(1e-6)).clamp(0., 1.);
        let start = self.a.xz() + d.xz() * fraction(y - self.radius);
        let end = self.a.xz() + d.xz() * fraction(y + h + self.radius);
        let axis = end - start;
        let t = (axis.dot(q - start) / axis.length_squared().max(1e-12)).clamp(0., 1.);
        let away = q - (start + axis * t);
        Some((away.length() - r - self.radius, away.normalize_or_zero()))
    }
}

impl Field {
    fn index(q: Vec2) -> (usize, usize) {
        let axis = |v: f32| (((v + EXTENT) * SIDE as f32 / (2. * EXTENT)) as usize).min(SIDE - 1);
        (axis(q.x), axis(q.y))
    }
    fn empty(origin: Position) -> Self {
        Self {
            origin,
            faces: vec![],
            bins: vec![vec![]; SIDE * SIDE],
            trunks: vec![],
        }
    }
    fn add(&mut self, face: Face) {
        let (x, z) = Self::index(face.low - Vec2::splat(SHOULDER));
        let (u, v) = Self::index(face.high + Vec2::splat(SHOULDER));
        for row in z..=v {
            for col in x..=u {
                self.bins[row * SIDE + col].push(self.faces.len());
            }
        }
        self.faces.push(face);
    }
    fn build(origin: Position) -> Self {
        Self::survey(origin, EXTENT)
    }

    fn survey(origin: Position, reach: f32) -> Self {
        let mut field = Self::empty(origin);
        let rocks = rocks::obstacles(origin, reach);
        for tri in rocks.idx.as_chunks::<3>().0 {
            let v = tri.map(|i| {
                let p = Vec3::from_array(rocks.positions[i as usize]);
                p.with_y((p.y as f64 - origin.altitude) as f32)
            });
            field.add(Face::new(v));
        }
        if origin.body == 2 {
            for (spacing, layer, dominant) in [(23.8, 3, true), (7.25, 2, false)] {
                vegetation::plots(origin, spacing, reach + 6., layer, |n, _, _, seed| {
                    if let Some((h, segments)) =
                        vegetation::walking_trunk(origin, n, seed, dominant)
                    {
                        let root = origin.offset(n * (origin.radius() + h)).as_vec3();
                        field.trunks.extend(segments.map(|(a, b, radius)| Trunk {
                            a: a + root,
                            b: b + root,
                            radius,
                        }));
                    }
                    true
                });
            }
        }
        field
    }

    fn local(&self, p: Position) -> Vec3 {
        self.origin.offset(p.world()).as_vec3()
    }
    fn contact(&self, q: Vec2, r: f32, mut floor: f32) -> Option<Contact> {
        let (x, z) = Self::index(q);
        let mut best = None;
        for &i in &self.bins[z * SIDE + x] {
            let face = self.faces[i];
            if face.crest > floor
                && let Some(hit) = face.highest(q, r)
                && hit.point.y > floor
            {
                floor = hit.point.y;
                best = Some(hit);
            }
        }
        best
    }

    fn barrier(&self, q: Vec2, feet: f32, step: Vec2, allowance: f32) -> Option<Vec2> {
        for trunk in &self.trunks {
            if let Some((gap, n)) = trunk.clearance(q, feet, HEAD, SHOULDER)
                && gap < 0.
            {
                // Permit a monotone escape from an old save inside wood.
                let (old, _) = trunk.clearance(q - step, feet, HEAD, SHOULDER).unwrap();
                if gap < old {
                    return Some(n);
                }
            }
        }
        if let Some(hit) = self.contact(q, BOOT, feet + 1e-5) {
            // A flat lip consumes a step once. A rising face must not
            // renew a 28 cm step every render frame. Allow descending
            // or traversing a slope after landing on it from a jump.
            if hit.point.y > feet + allowance
                || (hit.steep
                    && hit.normal.dot(step) < -1e-7
                    && self
                        .contact(q - hit.normal * BOOT, BOOT + 0.035, feet + allowance)
                        .is_some())
            {
                return Some(hit.normal);
            }
        }
        self.contact(q, SHOULDER, feet + 0.65).map(|h| h.normal)
    }

    fn route(&self, start: Vec3, travel: Vec2, air: bool, dy: f32) -> Vec2 {
        let count = (travel.length() / 0.055).ceil().max(1.) as u32;
        let step = travel / count as f32;
        let mut q = start.xz();
        for i in 1..=count {
            let feet = if air {
                start.y + dy * (i as f32 / count as f32)
            } else {
                self.contact(q, BOOT, start.y)
                    .map_or(start.y, |c| c.point.y)
            };
            let allowance = if air { 0.035 } else { STEP };
            let Some(mut n) = self.barrier(q + step, feet, step, allowance) else {
                q += step;
                continue;
            };
            // Resolve the last clear fraction to better than 0.25 mm
            // before spending the remaining displacement on sliding.
            let (mut safe, mut hit) = (0., 1.);
            for _ in 0..11 {
                let t = (safe + hit) * 0.5;
                let approach = step * t;
                if let Some(normal) = self.barrier(q + approach, feet, approach, allowance) {
                    n = normal;
                    hit = t;
                } else {
                    safe = t;
                }
            }
            q += step * safe;
            let slide = (step - n * n.dot(step).min(0.)) * (1. - safe);
            if slide.length_squared() > 1e-10
                && self.barrier(q + slide, feet, slide, allowance).is_none()
            {
                q += slide;
            }
        }
        q - start.xz()
    }
}

impl Footpath {
    // Reuse the latest station's neighbourhood for all candidate
    // bearings. Even the longest baseline (44 m) fits this survey.
    pub(in crate::voyage) fn stations(from: Position) -> Self {
        Self(Some(Field::survey(from, 47.)))
    }

    pub(in crate::voyage) fn clear_leg(&self, ship: Position, to: Position) -> bool {
        let Some(field) = &self.0 else {
            return false;
        };
        let from = field.origin;
        if from.body >= 5 || from.body != to.body {
            return false;
        }
        let delta = from.offset(to.world()).with_y(0.);
        let count = (delta.length() / 0.18).ceil().max(1.) as usize;
        let mut previous = None;
        for i in 0..=count {
            let mut p = from;
            p.advance(delta * (i as f64 / count as f64));
            p.altitude = height(p.body, p.up);
            if is_water(p) || previous.is_some_and(|y: f64| (p.altitude - y).abs() > 0.21) {
                return false;
            }
            previous = Some(p.altitude);
            let q = field.local(p);
            let deck = boarding::deck::local(ship, p).xz();
            if boarding::deck::undercarriage(deck, 0.38)
                || (i == count && boarding::deck::platform_edge(deck) < 0.31)
                || field.contact(q.xz(), BOOT + 0.055, q.y + STEP).is_some()
                || field
                    .contact(q.xz(), SHOULDER + 0.055, q.y + 0.60)
                    .is_some()
                || field.trunks.iter().any(|t| {
                    t.clearance(q.xz(), q.y, HEAD, SHOULDER + 0.08)
                        .is_some_and(|(gap, _)| gap < 0.)
                })
            {
                return false;
            }
        }
        true
    }

    pub(in crate::voyage) fn prepare(&mut self, p: Position) {
        if self
            .0
            .as_ref()
            .is_none_or(|c| c.origin.body != p.body || c.local(p).length_squared() > ROAM * ROAM)
        {
            self.0 = Some(Field::build(p));
        }
    }
    pub(in crate::voyage) fn rise(&self, p: Position) -> f32 {
        let Some(field) = &self.0 else {
            return 0.;
        };
        let base = field.local(p);
        field
            .contact(base.xz(), BOOT, base.y)
            .map_or(0., |c| c.point.y - base.y)
    }

    pub(in crate::voyage) fn travel(
        &self,
        p: Position,
        offset: f32,
        delta: Vec3,
        air: bool,
        dy: f32,
    ) -> Vec3 {
        let Some(field) = &self.0 else {
            return delta;
        };
        let basis = (field.origin.frame().transpose() * p.frame()).as_mat3();
        let track = (basis * delta).xz();
        let admitted = field.route(field.local(p) + Vec3::Y * offset, track, air, dy);
        if (track - admitted).length_squared() < 1e-10 {
            return delta;
        }
        (basis.transpose() * Vec3::new(admitted.x, 0., admitted.y)).with_y(0.)
    }

    // A slope correction, lift or deck slide can redirect an otherwise
    // legal tangent into a trunk. Verify the resulting clearance using
    // the new support height, allowing only a retreat from an overlap.
    pub(in crate::voyage) fn into_wood(&self, start: Position, end: Position, height: f32) -> bool {
        let Some(field) = &self.0 else { return false };
        let from = field.local(start);
        let to = field.local(end) + Vec3::Y * height;
        field.trunks.iter().any(|t| {
            if let Some((gap, _)) = t.clearance(to.xz(), to.y, HEAD, SHOULDER)
                && gap < -0.0001
                && let Some((old, _)) = t.clearance(from.xz(), to.y, HEAD, SHOULDER)
            {
                return gap < old - 1e-6;
            }
            false
        })
    }

    // Sweep the entire volume gained above the helmet. Extending the
    // cylinder from a fixed bottom makes the predicate monotone even
    // if the branch above a stationary jumper leans away again.
    pub(in crate::voyage) fn ascent(&self, p: Position, feet: f32, mut travel: f32) -> f32 {
        let Some(field) = &self.0 else {
            return travel;
        };
        let q = field.local(p) + Vec3::Y * feet;
        for trunk in &field.trunks {
            let gap = |h| {
                trunk
                    .clearance(q.xz(), q.y, HEAD + h, SHOULDER)
                    .map_or(f32::INFINITY, |(d, _)| d)
            };
            if gap(travel) >= 0. {
                continue;
            }
            let threshold = gap(0.).min(0.);
            if gap(travel) >= threshold {
                continue;
            }
            let (mut free, mut blocked) = (0., travel);
            for _ in 0..13 {
                let mid = (free + blocked) * 0.5;
                if gap(mid) < threshold {
                    blocked = mid;
                } else {
                    free = mid;
                }
            }
            travel = free;
        }
        travel
    }

    pub(in crate::voyage) fn camera(&self, p: Position, eye: f32, offset: Vec3) -> f32 {
        let Some(field) = &self.0 else {
            return 1.;
        };
        if p.body != field.origin.body {
            return 1.;
        }
        let a = field.local(p) + Vec3::Y * eye;
        let d = (field.origin.frame().transpose() * p.frame()).as_mat3() * offset;
        let steps = (d.length() / 0.10).ceil().max(1.) as u32;
        for i in 1..=steps {
            let v = a + d * (i as f32 / steps as f32);
            if field.contact(v.xz(), 0.14, v.y - 0.14).is_some()
                || field.trunks.iter().any(|tree| {
                    tree.clearance(v.xz(), v.y, 0., 0.15)
                        .is_some_and(|(gap, _)| gap <= 0.)
                })
            {
                return (i - 1) as f32 / steps as f32;
            }
        }
        1.
    }
}

#[cfg(test)]
mod tests;
