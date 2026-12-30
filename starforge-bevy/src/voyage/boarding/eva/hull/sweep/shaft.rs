//! A spherical fitting radius does not simply add to the semiaxes of
//! the suit's flattened caps. Solve in a meridian plane in world metres.
//! The closest axis point of a horizontal bar minimizes radial distance.
//! For vertical grips choose the height nearest the widest section.
use super::{DVec3, Hit, SUIT, Sweep, Vec3};

impl Sweep {
    pub fn shaft(&self, a: Vec3, b: Vec3, radius: f32) -> Option<Hit> {
        // Lens and cable are round already. Preserve the enclosing
        // fallback for any future fittings on inclined axes.
        let span = a - b;
        if self.aspect == 1. || span.cmpne(Vec3::ZERO).bitmask().count_ones() > 1 {
            return self.expanded(radius).hit([a, b, b]);
        }
        let lo = a.min(b);
        let hi = a.max(b);
        let pad = Vec3::splat(radius + 0.00001);
        if !self.overlaps(lo - pad, hi + pad) {
            return None;
        }
        let radius = f64::from(radius);
        let mut t = 0.;
        let mut normal = DVec3::ZERO;
        // Conservative advancement. Each separating plane bounds the
        // *whole* convex chain and the finite shaft, including its caps.
        // This also handles entry and exit within a single simulation tick.
        for _ in 0..32 {
            let center = self.start + self.delta * t;
            let nearest = (center + DVec3::Y * SUIT[1].0).clamp(lo.as_dvec3(), hi.as_dvec3());
            let (gap, n) = self.support_gap(nearest - center);
            normal = -n;
            let remaining = gap - radius;
            if remaining <= 1e-10 {
                break;
            }
            let closing = -normal.dot(self.delta);
            if closing <= 0. || remaining > (1. - t) * closing + 1e-10 {
                return None;
            }
            t = (t + remaining / closing).min(1.);
        }
        Some(Hit {
            fraction: t as f32,
            normal: normal.as_vec3(),
        })
    }

    // The tangent generators divide the exterior into straight sides
    // and elliptical arcs. Classify the query by the outward normal rays
    // at both ends of each generator, in increasing order of height.
    fn support_gap(&self, p: DVec3) -> (f64, DVec3) {
        let horizontal = p.with_y(0.);
        let x = horizontal.length();
        let radial = horizontal.normalize_or(DVec3::X);
        let a2 = self.aspect * self.aspect;
        let mut cap = SUIT[0];
        for &(y, radius) in &SUIT[1..] {
            let (base, r) = cap;
            let dy = y - base;
            let dr = radius - r;
            // Normal (1,k) has the same support on both ellipses.
            let k = -dr / (dy * dy - a2 * dr * dr).sqrt();
            let h = (1. + a2 * k * k).sqrt();
            let slope = (a2 - 1.) * k / h;
            let intercept = p.y - k * x;
            if intercept < base + slope * (r + self.margin) {
                break;
            }
            if intercept <= y + slope * (radius + self.margin) {
                let length = (1. + k * k).sqrt();
                let gap = x + k * (p.y - base) - (r + self.margin) * h;
                return (gap / length, (radial + DVec3::Y * k) / length);
            }
            cap = (y, radius);
        }

        // Closest point on the ellipse. Newton's method on the normal
        // multiplier starts at a lower bound, where this decreasing
        // convex function converges from below in a few iterations.
        let r = cap.1 + self.margin;
        let y = p.y - cap.0;
        let u = r * r;
        let v = a2 * u;
        let mut lambda = ((u * x * x + v * y * y).sqrt() - u).max(0.);
        for _ in 0..8 {
            let xx = u * (x / (u + lambda)).powi(2);
            let yy = v * (y / (v + lambda)).powi(2);
            let error = xx + yy - 1.;
            if error <= 1e-13 {
                break;
            }
            lambda += 0.5 * error / (xx / (u + lambda) + yy / (v + lambda));
        }
        let nx = x / (u + lambda);
        let ny = y / (v + lambda);
        let n = (radial * nx + DVec3::Y * ny).normalize_or(radial);
        let reach = r * (1. + (a2 - 1.) * n.y * n.y).sqrt();
        (p.dot(n) - cap.0 * n.y - reach, n)
    }
}
