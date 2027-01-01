use super::*;

/// JPL gm_de440.tpc, km³/s² converted to m³/s². Nereid is a density
/// estimate. Extrasolar worlds use the Earth mass ratios in nav/SOURCES.md.
pub fn mu(body: usize) -> f64 {
    const GM: [f64; 42] = [
        22031.8685514,
        324858.592,
        398600.435507,
        4902.80011846,
        42828.3736207,
        126686531.90037,
        37931206.23436,
        5793951.25653,
        6835103.14546,
        62.62888864,
        869.61381776,
        105.87998886,
        0.000708754607,
        0.000096155696,
        5959.915466,
        3202.712100,
        9887.832753,
        7179.283403,
        2.50348877,
        7.21036669,
        41.2135315,
        73.116074,
        153.941749,
        8978.13710,
        120.515106,
        4.3195169,
        83.463444,
        85.093381,
        226.943700,
        205.323430,
        1428.495463,
        2.052,
        1.055 * 398600.435507,
        1.374 * 398600.435507,
        1.308 * 398600.435507,
        0.388 * 398600.435507,
        0.692 * 398600.435507,
        1.039 * 398600.435507,
        1.321 * 398600.435507,
        0.326 * 398600.435507,
        0.37049137,
        2.58342238,
    ];
    GM[body] * 1e9
}

pub(super) fn star_mu(body: usize) -> f64 {
    1.3271244004127942e20 * [1., 0.1221, 0.0898][nav::system(body)]
}

pub fn center(b: usize, t: f64) -> (DVec3, DVec3) {
    let p = |dt| nav::solar_position(b, t + dt);
    let h = 15.;
    (
        p(0.),
        (8. * (p(h) - p(-h)) - (p(2. * h) - p(-2. * h))) / (12. * h),
    )
}

pub fn spin(b: usize, t: f64) -> DVec3 {
    let d = nav::body_to_inertial(b, t + 1.) * nav::body_to_inertial(b, t - 1.).inverse();
    // The same rotation has two quaternion representatives. Choose the
    // shortest increment even as a meridian wraps from 360° to 0°.
    let short = if d.w < 0. { -d } else { d };
    short.to_scaled_axis() * 0.5
}

pub fn soi(b: usize, t: f64) -> f64 {
    let p = nav::solar_position(b, t);
    let (r, gm) = match nav::parent(b) {
        Some(primary) => (p.distance(nav::solar_position(primary, t)), mu(primary)),
        None => (p.length(), star_mu(b)),
    };
    (r * (mu(b) / gm).powf(0.4)).max(1.25 * BODIES[b].radius)
}

// A local quadratic ephemeris is sufficient for adjacent physics ticks.
// Long warp steps use direct evaluations, never extrapolation across a passage.
const COUNT: usize = BODIES.len();
type Positions = [DVec3; COUNT];
fn snapshot(body: usize, t: f64) -> Positions {
    std::array::from_fn(|i| {
        if nav::system(i) == nav::system(body) {
            nav::solar_position(i, t)
        } else {
            DVec3::ZERO
        }
    })
}

#[derive(Clone, Copy)]
struct Frame {
    tick: f64,
    system: usize,
    at: Positions,
    nearby: Option<(Positions, Positions)>,
}
impl Frame {
    fn get(&mut self, body: usize, t: f64) -> Positions {
        let u = (t - self.tick) / 2.;
        if self.system != nav::system(body) || u.abs() > 1. {
            self.tick = t;
            self.system = nav::system(body);
            self.at = snapshot(body, t);
            self.nearby = None;
            return self.at;
        }
        if u == 0. {
            return self.at;
        }
        let (lo, hi) = self.nearby.get_or_insert_with(|| {
            (
                snapshot(body, self.tick - 2.),
                snapshot(body, self.tick + 2.),
            )
        });
        std::array::from_fn(|i| {
            let d = hi[i] - self.at[i];
            let e = lo[i] - self.at[i];
            self.at[i] + 0.5 * u * ((d - e) + u * (d + e))
        })
    }
}

fn positions(body: usize, t: f64) -> Positions {
    thread_local! {
        static CACHE:std::cell::RefCell<Frame>=const {
            std::cell::RefCell::new(Frame{tick:0.,system:usize::MAX,at:[DVec3::ZERO;COUNT],nearby:None})
        };
    }
    CACHE.with(|cache| cache.borrow_mut().get(body, t))
}

fn pull(to: DVec3, gm: f64) -> DVec3 {
    let d2 = to.length_squared().max(1.);
    (gm / (d2 * d2.sqrt())) * to
}

/// Direct force minus the indirect term from the translating origin.
/// Avoid cancellation of the centre term by treating it analytically.
fn tides(body: usize, r: DVec3, p: &Positions, heliocentric: bool) -> DVec3 {
    let sys = nav::system(body);
    let origin = if heliocentric { DVec3::ZERO } else { p[body] };
    let mut g = if heliocentric {
        DVec3::ZERO
    } else {
        pull(-origin - r, star_mu(body)) - pull(-origin, star_mu(body))
    };
    for (i, &pos) in p.iter().enumerate() {
        if nav::system(i) != sys || (!heliocentric && i == body) {
            continue;
        }
        let d = pos - origin;
        g += pull(d - r, mu(i)) - pull(d, mu(i));
    }
    g
}

/// Instantaneous Laplace radius. The smallest irregular moons (Phobos)
/// can fill the formal sphere, so include a local shell for surface contact.
fn sphere(b: usize, p: &Positions) -> f64 {
    let (r, gm) = match nav::parent(b) {
        Some(host) => (p[b].distance(p[host]), mu(host)),
        None => (p[b].length(), star_mu(b)),
    };
    (r * (mu(b) / gm).powf(0.4)).max(1.25 * BODIES[b].radius)
}

impl State {
    pub fn gravity(self, t: f64) -> DVec3 {
        let p = positions(self.body, t);
        pull(-self.r, mu(self.body)) + tides(self.body, self.r, &p, false)
    }

    /// The SOI selects coordinates only. A small hysteresis avoids frequent
    /// reference changes at narrow boundaries, without turning gravity on/off.
    fn select(self, p: &Positions) -> usize {
        let current = self.body;
        let beyond = self.r.length() > 1.05 * sphere(current, p);
        let mut body = if beyond {
            nav::parent(current).unwrap_or(current)
        } else {
            current
        };
        // Prefer the nested satellite SOI even if its primary's absolute
        // acceleration is larger. What matters for a local orbit is the tide.
        let mut best = if beyond {
            f64::INFINITY
        } else {
            sphere(current, p)
        };
        for (id, &pos) in p.iter().enumerate() {
            if nav::system(id) != nav::system(current) || id == current {
                continue;
            }
            let radius = sphere(id, p);
            if radius < best && (pos - p[current] - self.r).length_squared() < radius * radius {
                body = id;
                best = radius;
            }
        }
        body
    }

    /// Kick / exact central-force drift / kick. Impulses from all perturbers
    /// and constant thrust are split symmetrically about the Kepler drift.
    /// The caller samples controls and checks impact between safe substeps.
    pub fn step(&mut self, t: f64, dt: f64, thrust: DVec3) {
        if dt == 0. {
            return;
        }
        let b = self.body;
        let first = positions(b, t);
        let last = positions(b, t + dt);
        let deep = self.r.length() > sphere(b, &first);
        let (q, w) = if deep {
            center(b, t)
        } else {
            (DVec3::ZERO, DVec3::ZERO)
        };
        let r = self.r + q;
        let v = self.v + w;
        let gm = if deep { star_mu(b) } else { mu(b) };
        let half = 0.5 * dt;
        let k1 = half * (thrust + tides(b, r, &first, deep));
        let (dr, dv) = super::conic::drift(r, v + k1, gm, dt).unwrap_or_else(|| {
            // A singular radial impact may not have a Kepler continuation.
            // Retain a finite swept segment up to contact using Verlet.
            let mid = v + k1 + half * pull(-r, gm);
            let dx = mid * dt;
            (dx, half * (pull(-r, gm) + pull(-r - dx, gm)))
        });
        let k2 = half * (thrust + tides(b, r + dr, &last, deep));
        self.r += dr;
        self.v += k1 + dv + k2;
        if deep {
            let (end, vel) = center(b, t + dt);
            self.r += q - end;
            self.v += w - vel;
        }
        let body = self.select(&last);
        if body != b {
            *self = self.relative(body, t + dt);
        }
    }

    pub fn max_step(self, t: f64) -> f64 {
        let p = positions(self.body, t);
        let ref_id = self.body;
        let central = p[ref_id] + self.r;
        let stellar = star_mu(ref_id);
        let orbit_speed = (2. * stellar / p[ref_id].length()).sqrt();
        let mut dt = 86_400_f64.min(0.07 * (central.length().powi(3) / stellar).sqrt());
        let local_speed = self.v.length().max(1.);
        dt = dt.min(0.09 * central.length() / (local_speed + orbit_speed));
        for (i, &q) in p.iter().enumerate() {
            if nav::system(i) != nav::system(ref_id) {
                continue;
            }
            let d = (q - p[ref_id] - self.r).length().max(1.);
            let speed = if i == ref_id {
                local_speed
            } else {
                local_speed + orbit_speed + (2. * stellar / q.length()).sqrt()
            };
            dt = dt
                .min(0.09 * d / speed)
                .min(0.08 * (d.powi(3) / mu(i)).sqrt());
        }
        dt.max(1e-6)
    }
}

fn intersection(r: DVec3, d: DVec3, radius: f64) -> Option<f64> {
    let c = r.length_squared() - radius * radius;
    if c <= 0. {
        return Some(0.);
    }
    let b = r.dot(d);
    if b >= 0. {
        return None;
    }
    let det = b * b - d.length_squared() * c;
    if det < 0. {
        return None;
    }
    let f = c / (-b + det.sqrt());
    (f <= 1.).then_some(f)
}

/// Earliest crossing of a moving mean-radius sphere along the step chord.
/// Surface relief and vehicle dimensions remain the terrain contact solver's job.
pub fn impact(a: State, b: State, t: f64, dt: f64) -> Option<(usize, f64)> {
    if nav::system(a.body) != nav::system(b.body) {
        return None;
    }
    let p = positions(a.body, t);
    let q = positions(b.body, t + dt);
    let mut first = None;
    for i in 0..COUNT {
        if nav::system(i) != nav::system(a.body) {
            continue;
        }
        let r = a.r + (p[a.body] - p[i]);
        let end = b.r + (q[b.body] - q[i]);
        if let Some(f) = intersection(r, end - r, BODIES[i].radius) {
            if first.is_none_or(|(_, prior)| f < prior) {
                first = Some((i, f));
            }
        }
    }
    first
}
