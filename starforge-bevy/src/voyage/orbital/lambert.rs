//! Single-revolution-free Lambert boundary value problem, using the
//! Lancaster–Blanchard x parameter. The zero-revolution time curve is
//! monotone, so bisection is reliable through the parabolic transition.
use super::*;

fn flight_time(x: f64, l: f64) -> f64 {
    let z = 1. - x * x;
    let y = (1. - l * l * z).max(0.).sqrt();
    if z.abs() < 0.05 {
        // Battin's series avoids catastrophic cancellation near x = +1.
        if x > 0. {
            let eta = y - l * x;
            let s = (1. - l - x * eta) * 0.5;
            let mut term = 1.;
            let mut sum = 1.;
            for i in 0..20 {
                term *= s * (3. + i as f64) / (2.5 + i as f64);
                sum += term;
                if term.abs() < 1e-16 {
                    break;
                }
            }
            return (2. / 3.) * eta.powi(3) * sum + 2. * l * eta;
        }
    }
    let u = z.abs().sqrt();
    let angle = if z > 0. {
        (x * y + l * z).clamp(-1., 1.).acos()
    } else {
        (u * (y - l * x)).asinh()
    };
    (angle / u - x + l * y) / z
}

/// Endpoint velocities for a transfer taking exactly dt seconds. The
/// requested plane normal sets the sense and resolves antipodal endpoints.
pub(super) fn solve(r: DVec3, q: DVec3, dt: f64, gm: f64, pole: DVec3) -> Option<(DVec3, DVec3)> {
    let (a, b, c) = (r.length(), q.length(), r.distance(q));
    if !(dt > 0. && gm > 0. && a > 0. && b > 0. && c > 1e-12 * a.max(b)) {
        return None;
    }
    let s = 0.5 * (a + b + c);
    let target = dt * (2. * gm / s.powi(3)).sqrt();
    let e1 = r / a;
    let e2 = q / b;
    let cross = e1.cross(e2);
    let sign = if cross.dot(pole) < 0. { -1. } else { 1. };
    let l = sign * (1. - c / s).max(0.).sqrt();
    let normal = if cross.length_squared() < 1e-24 {
        (pole - e1 * e1.dot(pole)).try_normalize()?
    } else {
        sign * cross.normalize()
    };
    let mut lo = -1.;
    let mut hi = 1.;
    while flight_time(hi, l) > target {
        hi *= 2.;
        if hi > 1e9 {
            return None;
        }
    }
    for _ in 0..60 {
        let mid = 0.5 * (lo + hi);
        if flight_time(mid, l) > target {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let x = 0.5 * (lo + hi);
    let y = (1. - l * l * (1. - x * x)).max(0.).sqrt();
    let gamma = (gm * s * 0.5).sqrt();
    let rho = ((a - b) / c).clamp(-1., 1.);
    let transverse = gamma * (1. - rho * rho).sqrt() * (y + l * x);
    let p = gamma * (l * y - x);
    let d = rho * gamma * (l * y + x);
    let v1 = (e1 * (p - d) + normal.cross(e1) * transverse) / a;
    let v2 = (-e2 * (p + d) + normal.cross(e2) * transverse) / b;
    (v1.is_finite() && v2.is_finite()).then_some((v1, v2))
}
