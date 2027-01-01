use super::*;

impl State {
    pub fn elements(self) -> Elements {
        let gm = mu(self.body);
        let radius = self.r.length().max(1.);
        let h = self.r.cross(self.v);
        let p = h.length_squared() / gm;
        let ecc = (self.v.cross(h) / gm - self.r / radius).length();
        let peri = p / (1. + ecc);
        let alpha = 2. / radius - self.v.length_squared() / gm;
        let (apo, period) = if alpha * radius > 1e-13 {
            ((1. + ecc) / alpha, TAU / (gm * alpha.powi(3)).sqrt())
        } else {
            (f64::INFINITY, f64::INFINITY)
        };
        Elements {
            apo,
            peri,
            ecc,
            period,
            inclination: h.x.hypot(h.z).atan2(h.y),
        }
    }
}

/// Entire Stumpff functions C2 and C3, using their series near zero.
/// The same variables cover elliptical, parabolic and hyperbolic orbits.
pub(super) fn stumpff(z: f64) -> (f64, f64) {
    if z.abs() < 1e-3 {
        let c = 0.5 - z * (1. / 24. - z * (1. / 720. - z * (1. / 40320. - z / 3628800.)));
        let s = 1. / 6. - z * (1. / 120. - z * (1. / 5040. - z * (1. / 362880. - z / 39916800.)));
        (c, s)
    } else if z > 0. {
        let u = z.sqrt();
        (2. * (0.5 * u).sin().powi(2) / z, (u - u.sin()) / (u * z))
    } else {
        let u = (-z).sqrt();
        (
            -2. * (0.5 * u).sinh().powi(2) / z,
            (u.sinh() - u) / (-u * z),
        )
    }
}

/// Universal Kepler drift (Lagrange f,g). Return increments, so a metre
/// displacement next to an AU vector never needs to be obtained by subtraction.
pub(super) fn drift(r: DVec3, v: DVec3, gm: f64, dt: f64) -> Option<(DVec3, DVec3)> {
    let radius = r.length();
    let root = gm.sqrt();
    let alpha = 2. / radius - v.length_squared() / gm;
    let beta = r.dot(v) / root;
    let gamma = 1. - alpha * radius;
    let elapsed = root * dt;
    let mut chi = elapsed / radius;
    if alpha > 0. && alpha * radius > 0.01 && chi.abs() > radius.sqrt() {
        chi = elapsed * alpha;
    }
    for _ in 0..20 {
        let z = alpha * chi * chi;
        let (c, s) = stumpff(z);
        let x2c = chi * chi * c;
        let x3s = chi * chi * chi * s;
        let error = radius * chi + beta * x2c + gamma * x3s - elapsed;
        let new_r = radius + beta * chi * (1. - z * s) + gamma * x2c;
        if !new_r.is_finite() || new_r <= 0. {
            return None;
        }
        if error.abs() <= 1e-13 * elapsed.abs().max(1.) {
            let dr = -(x2c / radius) * r + (dt - x3s / root) * v;
            let dv = (root * (alpha * x3s - chi) / (new_r * radius)) * r - (x2c / new_r) * v;
            return Some((dr, dv));
        }
        chi -= error / new_r;
    }
    None
}
