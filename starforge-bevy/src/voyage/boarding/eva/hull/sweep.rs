//! Continuous sphere and tapered capsule casts against double-sided faces, finite edges and
//! vertices. All coordinates are local metres. Use f64 for grazing roots,
//! especially on long, nearly parallel return paths past thin vanes.
use bevy::math::{DVec3, Vec3};
mod shaft;

pub(super) const WIRE_RADIUS: f64 = 0.016;

#[derive(Clone, Copy, Debug)]
pub(super) struct Hit {
    pub fraction: f32,
    pub normal: Vec3,
}

// A route has to work in both directions, at *any* yaw. Sweep the
// revolution of the tucked EVA posture, measured from the animated
// skin and thruster manifolds. The four spheroids fit soles, gloves,
// pack/shoulders and visor. Flattening them keeps the broad toe box
// without extending a spherical cap far through the deck.
// (height relative to feet + Y, horizontal radius), in metres.
const SUIT: &[(f64, f64)] = &[
    (-0.78, 0.400),
    (-0.08, 0.490),
    (0.40, 0.415),
    (0.715, 0.245),
];
const ASPECT: f64 = 0.75;

#[derive(Clone, Copy)]
pub(super) struct Sweep {
    start: DVec3,
    delta: DVec3,
    inv: DVec3,
    pad: DVec3,
    spheres: &'static [(f64, f64)],
    margin: f64,
    aspect: f64,
}

impl Sweep {
    pub fn suit(start: Vec3, end: Vec3) -> Self {
        Self::new(start, end, SUIT, ASPECT)
    }

    #[cfg(test)]
    pub(super) fn covers(point: Vec3, clearance: f32) -> bool {
        // Minimize the squared sphere inequality on each tapered
        // segment, including the tangent surface between its caps.
        let v = point.as_dvec3() - DVec3::Y;
        SUIT.windows(2).any(|pair| {
            let dy = (pair[1].0 - pair[0].0) / ASPECT;
            let dr = pair[1].1 - pair[0].1;
            let y = (v.y - pair[0].0) / ASPECT;
            let radius = pair[0].1 - f64::from(clearance) / ASPECT;
            let s = ((y * dy + radius * dr) / (dy * dy - dr * dr)).clamp(0., 1.);
            v.x * v.x + v.z * v.z + (y - s * dy).powi(2) <= (radius + s * dr).powi(2)
        })
    }

    pub fn wire(start: Vec3, end: Vec3) -> Self {
        Self::new(start, end, &[(0., WIRE_RADIUS)], 1.)
    }

    pub fn camera(start: Vec3, end: Vec3) -> Self {
        Self::new(start, end, &[(0., 0.18)], 1.)
    }

    fn new(start: Vec3, end: Vec3, spheres: &'static [(f64, f64)], aspect: f64) -> Self {
        let pad = spheres.iter().fold(DVec3::ZERO, |pad, &(y, radius)| {
            pad.max(DVec3::new(radius, radius * aspect + y.abs(), radius))
        });
        let start = start.as_dvec3();
        let delta = end.as_dvec3() - start;
        Self {
            start,
            delta,
            // Parallel slabs use the containment branch below.
            inv: delta.recip(),
            pad,
            spheres,
            margin: 0.,
            aspect,
        }
    }

    pub fn expanded(mut self, margin: f32) -> Self {
        let m = f64::from(margin);
        if self.aspect == 1. {
            self.margin += m;
            self.pad += DVec3::splat(m);
        } else if m > 0. {
            // A spherical margin is not spherical in the stretched
            // frame. Add to both world semi-axes, correcting the worst
            // radial/normal cosine 2√a/(1+a) of an ellipse of aspect a.
            // Use the smallest ball's new aspect for the whole chain:
            // this only increases vertical clearance for larger balls.
            self.margin += m * (1. + ASPECT) / (2. * ASPECT.sqrt());
            let smallest = SUIT[3].1;
            self.aspect = (smallest * ASPECT + self.margin) / (smallest + self.margin);
            self.pad = self.spheres.iter().fold(DVec3::ZERO, |pad, &(y, radius)| {
                let r = radius + self.margin;
                pad.max(DVec3::new(r, r * self.aspect + y.abs(), r))
            });
        }
        self
    }

    // Slab intersection with the node expanded by the whole suit.
    // Querying with a diagonal sweep's axis-aligned box alone would visit
    // most of the ship when testing a cable across the opposite wing.
    pub fn overlaps(&self, lo: Vec3, hi: Vec3) -> bool {
        self.overlaps_until(lo, hi, 1.)
    }

    // The original cast remains unchanged. Only cull boxes strictly
    // beyond the best witness so far. The slop covers reciprocal
    // rounding where two slabs meet, never enlarging a contact.
    pub fn overlaps_until(&self, lo: Vec3, hi: Vec3, limit: f64) -> bool {
        let lo = lo.as_dvec3() - self.pad - self.start;
        let hi = hi.as_dvec3() + self.pad - self.start;
        let (mut enter, mut exit) = (0_f64, limit);
        for i in 0..3 {
            let v = self.delta[i];
            if v == 0. {
                if lo[i] > 0. || hi[i] < 0. {
                    return false;
                }
            } else {
                let a = lo[i] * self.inv[i];
                let b = hi[i] * self.inv[i];
                enter = enter.max(a.min(b));
                exit = exit.min(a.max(b));
                if enter > exit + 8. * f64::EPSILON {
                    return false;
                }
            }
        }
        true
    }

    pub fn hit(&self, face: [Vec3; 3]) -> Option<Hit> {
        self.hit_until(face, 1.)
    }

    pub fn hit_until(&self, face: [Vec3; 3], mut limit: f64) -> Option<Hit> {
        // A leaf can include small rivets beside a much larger panel.
        // Cull these before computing any of the sphere roots.
        let [a, b, c] = face;
        if !self.overlaps_until(a.min(b).min(c), a.max(b).max(c), limit) {
            return None;
        }
        // In the vertically stretched frame all four caps are balls.
        // Transform the contact normal back by the transpose of this
        // map so that sliding and impact speeds use world metres.
        let scale = DVec3::new(1., self.aspect.recip(), 1.);
        let [a, b, c] = face.map(|v| (v.as_dvec3() - self.start) * scale);
        let delta = self.delta * scale;
        let edges = [(a, b - a), (b, c - b), (c, a - c)];
        let normal = (b - a).cross(c - a).try_normalize();
        // A slanted panel can fill its box while lying completely
        // outside the swept body. In stretched space the support of a
        // whole tapered segment is attained at one of its endpoint balls.
        if let Some(n) = normal {
            let gap = a.dot(n);
            let travel = delta.dot(n) * limit;
            let sign = gap.signum();
            let separation = gap.abs() - (travel * sign).max(0.) - self.margin;
            let projection = sign * n.y * scale.y;
            if self
                .spheres
                .iter()
                .all(|&(y, r)| y * projection + r + 1e-10 < separation)
            {
                return None;
            }
        }
        let mut first = None;
        let mut accept = |t: f64, n: DVec3| {
            if (0.0..=limit).contains(&t) {
                limit = t;
                first = Some(Hit {
                    fraction: t as f32,
                    normal: (n * scale).normalize_or_zero().as_vec3(),
                });
            }
        };
        for &(y, r) in self.spheres {
            let center = DVec3::Y * (y * scale.y);
            let r = r + self.margin;
            // When already in the plane slab, check initial overlap.
            // Entering the face later from outside an edge is covered by
            // the edge and vertex tests below.
            if let Some(n) = normal {
                let gap = (center - a).dot(n);
                let outward = n * gap.signum();
                let t = if gap.abs() <= r {
                    0.
                } else {
                    (r - gap.abs()) / delta.dot(outward)
                };
                if (0.0..=1.).contains(&t) {
                    let p = center + delta * t;
                    if edges.iter().all(|&(v, e)| e.cross(p - v).dot(n) >= 0.) {
                        accept(t, outward);
                    }
                }
            }
            for (v, edge) in edges {
                let from = center - v;
                if let Some(t) = contact(from, delta, r) {
                    accept(t, from + delta * t);
                }
                // Project motion perpendicular to the infinite line and
                // keep only roots on this edge. Zero-length edges are
                // already represented by their endpoint spheres.
                let len2 = edge.length_squared();
                if len2 > 0. {
                    let u = edge.dot(from) / len2;
                    let du = edge.dot(delta) / len2;
                    let offset = from - edge * u;
                    let drift = delta - edge * du;
                    if let Some(t) = contact(offset, drift, r)
                        && (0.0..=1.).contains(&(u + du * t))
                    {
                        accept(t, offset + drift * t);
                    }
                }
            }
        }
        // The support of a tapered capsule against a plane is attained
        // at one of its balls. For finite triangles the connecting cone
        // can additionally hit an edge or vertex between those supports.
        for pair in self.spheres.windows(2) {
            let (y, radius) = pair[0];
            let center = DVec3::Y * (y * scale.y);
            let axis = DVec3::Y * ((pair[1].0 - y) * scale.y);
            let dr = pair[1].1 - radius;
            let radius = radius + self.margin;
            // At t=0 a triangle can bisect the axis with both ball
            // projections outside its boundary.
            if let Some(n) = normal {
                let u = (a - center).dot(n) / axis.dot(n);
                if (0.0..=1.).contains(&u) {
                    let p = center + axis * u;
                    if edges.iter().all(|&(v, e)| e.cross(p - v).dot(n) >= 0.) {
                        accept(0., n * (center - a).dot(n).signum());
                    }
                }
            }
            for (v, edge) in edges {
                let from = center - v;
                if let Some((t, _, n)) = bridge(from, delta, axis, radius, dr) {
                    accept(t, n);
                }
                let len2 = edge.length_squared();
                if len2 > 0. {
                    let u = edge.dot(from) / len2;
                    let du = edge.dot(delta) / len2;
                    let slope = edge.dot(axis) / len2;
                    if let Some((t, s, n)) = bridge(
                        from - edge * u,
                        delta - edge * du,
                        axis - edge * slope,
                        radius,
                        dr,
                    ) && (0.0..=1.).contains(&(u + du * t + slope * s))
                    {
                        accept(t, n);
                    }
                }
            }
        }
        first
    }
}

// Minimize |p + t v + s axis|² - (r + s dr)² along the capsule axis.
// For nonpositive curvature the minimum is at a ball. Otherwise the
// minimizer s=(u+t w)/k is linear in time. Multiply through by k to
// avoid an unstable division for edges almost parallel to a generator.
fn bridge(p: DVec3, v: DVec3, axis: DVec3, r: f64, dr: f64) -> Option<(f64, f64, DVec3)> {
    let k = axis.length_squared() - dr * dr;
    if k <= 0. {
        return None;
    }
    let u = r * dr - p.dot(axis);
    let w = -v.dot(axis);
    let c = k * (p.length_squared() - r * r) - u * u;
    // The unbounded double cone also has a negative-radius half.
    // Starting inside that half must not hide a later valid entry.
    let t = if c <= 0. && (0.0..=k).contains(&u) {
        0.
    } else {
        entry(k * v.length_squared() - w * w, k * p.dot(v) - u * w, c)?
    };
    let s = (u + w * t) / k;
    (0.0..=1.)
        .contains(&s)
        .then(|| (t, s, p + v * t + axis * s))
}

// First root of |p + tv|² = r². Rationalize the near root so a fast
// approach beginning just above the paint does not lose its clearance.
fn contact(p: DVec3, v: DVec3, radius: f64) -> Option<f64> {
    let c = p.length_squared() - radius * radius;
    if c <= 0. {
        return Some(0.);
    }
    entry(v.length_squared(), p.dot(v), c)
}

// First entry into a t² + 2 b t + c <= 0. The cone projection
// can yield a concave quadratic even if the original sphere cannot.
fn entry(a: f64, b: f64, c: f64) -> Option<f64> {
    if b >= 0. && a >= 0. {
        return None;
    }
    let d = b * b - c * a;
    if d < 0. {
        return None;
    }
    let t = if b < 0. {
        c / (d.sqrt() - b)
    } else {
        -(b + d.sqrt()) / a
    };
    (0.0..=1.).contains(&t).then_some(t)
}
