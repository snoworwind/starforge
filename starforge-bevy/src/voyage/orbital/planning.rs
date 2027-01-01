use super::*;

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct Window {
    pub departure: f64,
    pub duration: f64,
    pub dv: f64,
    pub arrival_speed: f64,
    pub injection: DVec3,
    pub capture: DVec3,
}

#[derive(Clone, Copy, Debug)]
pub enum Maneuver {
    Circularize,
    Escape,
    Apsis(f64),
    Inclination(f64),
    Plane(DVec3),
    Hohmann(f64),
    Bielliptic(f64, f64),
    Resonance(f64),
    Match(DVec3),
    Eccentricity(f64),
}

fn parking(body: usize, dt: f64) -> (DVec3, DVec3) {
    let radius = BODIES[body].radius * 1.15;
    let omega = (mu(body) / radius.powi(3)).sqrt();
    let (s, c) = (omega * dt).sin_cos();
    (
        radius * DVec3::new(c, 0., -s),
        radius * omega * DVec3::new(-s, 0., -c),
    )
}

/// Twelve departure columns × eight flight-time rows, left to right, UTC.
/// Primary → moon launches use the osculating vessel state at departure.
/// Other legs quote v-infinity relative to the departure body and estimate
/// the (scalar) boost from the parking orbit. Capture uses a nominal 1.15 R.
pub fn windows_from(start: State, to: usize, utc: f64) -> Vec<Window> {
    let from = start.body;
    if from == to || nav::system(from) != nav::system(to) {
        return vec![];
    }
    let primary = |b| nav::parent(b).unwrap_or(b);
    let host = (primary(from) == primary(to)).then(|| primary(from));
    let gm = host.map_or_else(|| field::star_mu(from), mu);
    let origin = |b: usize, t: f64| {
        let (p, v) = center(b, t);
        if let Some(parent) = host {
            let (parent_r, parent_v) = center(parent, t);
            (p - parent_r, v - parent_v)
        } else {
            (p, v)
        }
    };
    let elements = start.elements();
    let parked = elements.ecc < 1. && elements.peri > BODIES[from].radius;
    let departure = |dt: f64| {
        if host != Some(from) {
            return origin(from, utc + dt);
        }
        if parked {
            if let Some((dr, dv)) = conic::drift(start.r, start.v, gm, dt) {
                return (start.r + dr, start.v + dv);
            }
        }
        parking(from, dt)
    };
    let arrival = |dt: f64| {
        if host == Some(to) {
            parking(to, dt)
        } else {
            origin(to, utc + dt)
        }
    };
    let r = departure(0.).0.length();
    let q = arrival(0.).0.length();
    let reference = PI * ((0.5 * (r + q)).powi(3) / gm).sqrt();
    let relative_rate = ((gm / r.powi(3)).sqrt() - (gm / q.powi(3)).sqrt()).abs();
    let sweep = if host == Some(from) && parked {
        elements.period
    } else {
        (TAU / relative_rate).min(6. * reference)
    };
    let mut result = Vec::with_capacity(96);
    for factor in [0.10, 0.25, 0.4, 0.55, 0.7, 0.85, 1., 1.15] {
        let duration = reference * factor;
        for col in 0..12 {
            let delay = sweep * (col as f64 / 12.);
            let (p, v) = departure(delay);
            let (q, w) = arrival(delay + duration);
            let pole = p.cross(v).try_normalize().unwrap_or(DVec3::Y);
            let mut cell = Window {
                departure: utc + delay,
                duration,
                dv: f64::INFINITY,
                ..Default::default()
            };
            for axis in [pole, -pole] {
                let Some((first, last)) = lambert::solve(p, q, duration, gm, axis) else {
                    continue;
                };
                let boundary = host.map_or_else(|| nav::star_radius(from), |b| BODIES[b].radius);
                if !clears(p, q, first, gm, boundary) {
                    continue;
                }
                let injection = first - v;
                let capture = w - last;
                let departure_cost = if host == Some(from) {
                    injection.length()
                } else {
                    let radius = start.r.length().max(BODIES[from].radius);
                    let vc = (mu(from) / radius).sqrt();
                    (injection.length_squared() + 2. * vc * vc).sqrt() - vc
                };
                let capture_cost = if host == Some(to) {
                    capture.length()
                } else {
                    let vc = (mu(to) / (BODIES[to].radius * 1.15)).sqrt();
                    (capture.length_squared() + 2. * vc * vc).sqrt() - vc
                };
                let dv = departure_cost + capture_cost;
                if dv < cell.dv {
                    cell = Window {
                        dv,
                        injection,
                        capture,
                        arrival_speed: capture.length(),
                        ..cell
                    };
                }
            }
            result.push(cell);
        }
    }
    result
}

/// Midcourse guidance re-solves the zero-revolution arc against the moving
/// destination at the requested UTC epoch. The returned vector is a desired
/// velocity relative to the vessel's *current* centre, not a delta-v.
pub fn transfer_correction(s: State, target: usize, t: f64, arrival: f64) -> Option<DVec3> {
    targeted_correction(s, target, t, arrival, 1.15 * BODIES[target].radius, None)
}
pub fn targeted_correction(
    s: State,
    target: usize,
    t: f64,
    arrival: f64,
    capture_radius: f64,
    miss: Option<DVec3>,
) -> Option<DVec3> {
    if target == s.body
        || nav::system(s.body) != nav::system(target)
        || !arrival.is_finite()
        || arrival <= t
    {
        return None;
    }
    let primary = |b| nav::parent(b).unwrap_or(b);
    let host = (primary(s.body) == primary(target)).then(|| primary(s.body));
    let gm = host.map_or_else(|| field::star_mu(s.body), mu);
    let (p, v) = if let Some(b) = host {
        let local = s.relative(b, t);
        (local.r, local.v)
    } else {
        let (r, w) = center(s.body, t);
        (s.r + r, s.v + w)
    };
    let pole = p.cross(v).try_normalize().unwrap_or(DVec3::Y);
    let dt = arrival - t;

    let boundary = host.map_or_else(|| nav::star_radius(s.body), |b| BODIES[b].radius);
    let (q, w) = if host == Some(target) {
        // Meet a chosen tangent point, never the centre of the primary.
        let tangent = pole.cross(p.normalize());
        (tangent * capture_radius, DVec3::ZERO)
    } else {
        let (r, u) = center(target, arrival);
        let (a, b) = host.map_or((DVec3::ZERO, DVec3::ZERO), |id| center(id, arrival));
        (r - a, u - b)
    };
    let mut choice = None;
    let mut minimum = f64::INFINITY;
    for normal in [pole, -pole] {
        let Some((mut first, last)) = lambert::solve(p, q, dt, gm, normal) else {
            continue;
        };
        let mut endpoint = q;
        if host != Some(target) {
            // Aim off-centre in the incoming B-plane. Gravitational focusing
            // converts the planned periapsis to an asymptotic miss distance.
            let incoming = last - w;
            let b = capture_radius
                * (1. + 2. * mu(target) / (capture_radius * incoming.length_squared().max(1.)))
                    .sqrt();
            let side = miss
                .and_then(|dir| {
                    dir.reject_from_normalized(incoming.normalize_or_zero())
                        .try_normalize()
                })
                .unwrap_or_else(|| incoming.cross(pole).normalize_or_zero());
            let aim = q + side * b.min(0.05 * p.distance(q));
            if let Some((next, _)) = lambert::solve(p, aim, dt, gm, normal) {
                first = next;
                endpoint = aim;
            }
        }
        let cost = first.distance_squared(v);
        if cost < minimum && clears(p, endpoint, first, gm, boundary) {
            choice = Some(s.v + (first - v));
            minimum = cost;
        }
    }
    choice
}

/// A below-surface mathematical periapsis matters only if it lies on the
/// flown segment. Wrapping angles preserves long-way outbound solutions.
pub(super) fn clears(p: DVec3, q: DVec3, first: DVec3, gm: f64, boundary: f64) -> bool {
    let h = p.cross(first);
    let eccentric = first.cross(h) / gm - p.normalize();
    let rp = h.length_squared() / (gm * (1. + eccentric.length()));
    let axis = h.normalize_or_zero();
    let angle = |a: DVec3, b: DVec3| axis.dot(a.cross(b)).atan2(a.dot(b)).rem_euclid(TAU);
    rp >= boundary || angle(p, eccentric) >= angle(p, q)
}
