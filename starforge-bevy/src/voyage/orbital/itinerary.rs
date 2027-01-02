//! Patched-conic screening. Each cell keeps an executable pair of asymptotes,
//! rather than an interpolated value from the transfer plot.
use super::super::vehicle::{Vehicle, gas};
use super::*;

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Assist {
    pub body: usize,
    pub at: f64,
    pub radius: f64,
    pub incoming: DVec3,
    pub outgoing: DVec3,
    pub miss: DVec3,
    pub turn: f64,
    pub correction: f64,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct Entry {
    pub altitude: f64,
    pub peak_q: f64,
    pub flux: f64,
    pub loss: f64,
    pub trim: f64,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct Itinerary {
    pub from: usize,
    pub to: usize,
    pub window: Window,
    pub assist: Option<Assist>,
    pub air: Option<Entry>,
}
impl Itinerary {
    pub fn valid(self) -> bool {
        let w = self.window;
        self.from < BODIES.len()
            && self.to < BODIES.len()
            && self.from != self.to
            && nav::system(self.to) == nav::system(self.from)
            && w.departure.is_finite()
            && w.duration.is_finite()
            && w.duration > 0.
            && w.dv.is_finite()
            && w.dv >= 0.
            && w.arrival_speed.is_finite()
            && w.injection.is_finite()
            && w.capture.is_finite()
            && self.assist.is_none_or(|a| {
                a.body < BODIES.len()
                    && a.body != self.from
                    && a.body != self.to
                    && nav::system(a.body) == nav::system(self.to)
                    && a.at > w.departure
                    && a.at < w.departure + w.duration
                    && a.radius > BODIES[a.body].radius
                    && a.radius.is_finite()
                    && a.incoming.is_finite()
                    && a.outgoing.is_finite()
                    && a.miss.is_normalized()
                    && a.turn.is_finite()
                    && a.correction.is_finite()
            })
            && self.air.is_none_or(|e| {
                e.altitude > 0.
                    && e.altitude < 2. * gas(self.to, 0.).top
                    && [e.peak_q, e.flux, e.loss, e.trim]
                        .iter()
                        .all(|v| v.is_finite() && *v >= 0.)
            })
    }
    pub fn first(self) -> usize {
        self.assist.map_or(self.to, |a| a.body)
    }
    pub fn arrival(self) -> f64 {
        self.window.departure + self.window.duration
    }
    pub fn encounter(self, target: usize) -> Option<(f64, Option<DVec3>)> {
        if target == self.to {
            self.air.map(|e| (BODIES[target].radius + e.altitude, None))
        } else {
            self.assist
                .filter(|a| a.body == target)
                .map(|a| (a.radius, Some(a.miss)))
        }
    }
}

fn boost(body: usize, excess: f64) -> f64 {
    let vc = (mu(body) / (1.15 * BODIES[body].radius)).sqrt();
    (excess * excess + 2. * vc * vc).sqrt() - vc
}

/// Integrate a coasting tangent pass through the simulation's actual density
/// column. Frozen hyperbola curvature near periapsis, zero lift, nose first.
/// This is a corridor estimate; the flight model retains 6-DOF aerodynamics.
pub fn entry(b: usize, excess: f64, v: &Vehicle) -> Option<Entry> {
    let top = gas(b, 0.).top;
    if !nav::landable(b)
        || top <= 0.
        || v.tripped
        || v.heat > 0.91
        || v.field_strength() < 0.35
        || excess > 19_000.
    {
        return None;
    }
    let radius = BODIES[b].radius;
    let cd_area = [622., 672., 607., 618.][v.variant] * 0.6 * (1. - 0.48 * v.integrity);
    let target = radius + (0.15 * radius).max(2. * top);
    let mut lo = 12_000.;
    let mut hi = 2. * top;
    let mut best = None;
    for _ in 0..18 {
        let altitude = 0.5 * (lo + hi);
        let rp = radius + altitude;
        let speed = (excess * excess + 2. * mu(b) / rp).sqrt();
        let circular = (2. * mu(b) * target / (rp * (rp + target))).sqrt();
        let curvature = rp / (1. - mu(b) / (rp * speed * speed));
        let dx = (2. * curvature * (2. * top - altitude)).sqrt() / 48.;
        let mut airspeed = speed;
        let mut e = Entry {
            altitude,
            ..Default::default()
        };
        for i in -48..48 {
            let x = (i as f64 + 0.5) * dx;
            let col = gas(b, altitude + x * x / (2. * curvature));
            e.peak_q = e.peak_q.max(0.5 * col.density * airspeed * airspeed);
            // The flight controller retracts the outer diverter during this pass.
            e.flux = e.flux.max(col.flux_mw(airspeed));
            airspeed *= (-0.5 * cd_area * col.density * dx / v.mass()).exp();
        }
        if airspeed < circular || e.peak_q > 48_000. || e.flux > 7. {
            lo = altitude;
        } else {
            hi = altitude;
            e.loss = speed - airspeed;
            // Propulsive trim at exit, then raise periapsis at apoapsis.
            e.trim = airspeed - circular + (mu(b) / target).sqrt() - circular * rp / target;
            if e.loss > 25. && e.trim < boost(b, excess) {
                best = Some(e)
            }
        }
    }
    best
}

/// Evaluate a powered swing-by at a single epoch. The useful unpowered turn
/// is bounded by the terrain, atmosphere and SOI. Charge the full residual
/// vector mismatch at infinity, including any out-of-plane component.
fn flyby(body: usize, at: f64, incoming: DVec3, outgoing: DVec3) -> Option<Assist> {
    let v = incoming.length();
    if v < 50. || outgoing.length() < 50. {
        return None;
    }
    let axis = incoming.cross(outgoing).try_normalize()?;
    let required = incoming.angle_between(outgoing);
    let min =
        (BODIES[body].radius * 1.12).max(BODIES[body].radius + gas(body, 0.).top * 2. + 20_000.);
    let max = soi(body, at) * 0.24;
    if min >= max {
        return None;
    }
    let radius = ((1. / (required * 0.5).sin() - 1.) * mu(body) / (v * v)).clamp(min, max);
    let turn = 2. * (1. / (1. + radius * v * v / mu(body))).asin();
    if turn < 0.015 {
        return None;
    }
    let miss = incoming.normalize().cross(axis);
    let after = incoming * turn.cos() - miss * v * turn.sin();
    let correction = after.distance(outgoing);
    if correction > incoming.distance(outgoing) {
        return None;
    }
    Some(Assist {
        body,
        at,
        radius,
        incoming,
        outgoing,
        miss,
        turn,
        correction,
    })
}

/// Search 12 departure epochs × 8 first-leg durations. Every eligible
/// intermediate primary is tested against eight independent second-leg
/// times. The displayed elapsed time includes both legs.
pub fn search(s: State, to: usize, t: f64, assist: bool, air: bool, v: &Vehicle) -> Vec<Itinerary> {
    let from = s.body;
    if from == to || nav::system(from) != nav::system(to) {
        return vec![];
    }
    let mut grid = Vec::new();
    let finish = |mut plan: Itinerary| {
        if air && plan.window.dv.is_finite() {
            let speed = plan.window.arrival_speed;
            if let Some(e) = entry(to, speed, v) {
                plan.window.dv += e.trim - boost(to, speed);
                plan.air = Some(e);
            } else {
                plan.window.dv = f64::INFINITY;
            }
        }
        plan
    };
    if !assist {
        return windows_from(s, to, t)
            .into_iter()
            .map(|window| {
                finish(Itinerary {
                    from,
                    to,
                    window,
                    ..Default::default()
                })
            })
            .collect();
    }
    let gm = field::star_mu(from);
    for via in 0..BODIES.len() {
        if nav::system(via) != nav::system(from)
            || nav::parent(via).is_some()
            || via == from
            || via == to
            || Some(via) == nav::parent(from)
            || Some(via) == nav::parent(to)
        {
            continue;
        }
        let first = windows_from(s, via, t);
        if grid.is_empty() {
            grid = first
                .iter()
                .map(|w| Itinerary {
                    from,
                    to,
                    window: Window {
                        dv: f64::INFINITY,
                        ..*w
                    },
                    ..Default::default()
                })
                .collect();
        }
        for (slot, w) in grid.iter_mut().zip(first) {
            if !w.dv.is_finite() {
                continue;
            }
            let at = w.departure + w.duration;
            let (p, u) = center(via, at);
            let period =
                PI * ((0.5 * (p.length() + center(to, at).0.length())).powi(3) / gm).sqrt();
            let axis = p.cross(u).normalize();
            for factor in [0.22, 0.4, 0.55, 0.7, 0.85, 1., 1.15, 1.4] {
                let dt = period * factor;
                let (q, z) = center(to, at + dt);
                let Some((start, last)) = lambert::solve(p, q, dt, gm, axis) else {
                    continue;
                };
                if !planning::clears(p, q, start, gm, nav::star_radius(from)) {
                    continue;
                }
                let Some(a) = flyby(via, at, -w.capture, start - u) else {
                    continue;
                };
                let capture = z - last;
                let speed = capture.length();
                let dv = w.dv - boost(via, w.arrival_speed) + a.correction + boost(to, speed);
                let plan = finish(Itinerary {
                    from,
                    to,
                    assist: Some(a),
                    air: None,
                    window: Window {
                        duration: w.duration + dt,
                        dv,
                        capture,
                        arrival_speed: speed,
                        ..w
                    },
                });
                if plan.window.dv < slot.window.dv {
                    *slot = plan;
                }
            }
        }
    }
    grid
}

/// Velocity, not an impulse. Conserve instantaneous energy while targeting
/// the angular momentum of a conic with the requested periapsis.
pub fn approach_velocity(s: State, rp: f64, miss: Option<DVec3>) -> DVec3 {
    let r = s.r.length();
    let u = s.r / r;
    let speed = s.v.length();
    let vt = (rp / r
        * (speed * speed + 2. * mu(s.body) * (1. / rp - 1. / r))
            .max(0.)
            .sqrt())
    .min(speed);
    let tangent =
        s.v.reject_from_normalized(u)
            .try_normalize()
            .unwrap_or_else(|| u.any_orthonormal_vector());
    let side = miss
        .and_then(|m| m.reject_from_normalized(u).try_normalize())
        .unwrap_or(tangent);
    side * vt - u * (speed * speed - vt * vt).max(0.).sqrt()
}

/// Geometric reference arc in the host-star frame. The actual forecast
/// remains independent and incorporates current accelerations and nodes.
pub fn route_arc(route: Itinerary) -> Vec<(usize, Vec<DVec3>)> {
    // A same-primary direct arc was solved in the translating primary
    // frame. Do not misrepresent it as a heliocentric Lambert arc.
    let primary = |b| nav::parent(b).unwrap_or(b);
    if !route.valid() || primary(route.to) == primary(route.from) && route.assist.is_none() {
        return vec![];
    }
    let mut result = Vec::new();
    let mut leg = |from: usize, to: usize, t: f64, end: f64, delta: DVec3| {
        let (p, v) = center(from, t);
        let mut points = Vec::new();
        for i in 0..=96 {
            if let Some((dr, _)) = conic::drift(
                p,
                v + delta,
                field::star_mu(from),
                (end - t) * i as f64 / 96.,
            ) {
                points.push(p + dr);
            }
        }
        result.push((to, points));
    };
    let w = route.window;
    leg(
        route.from,
        route.first(),
        w.departure,
        route.assist.map_or(route.arrival(), |a| a.at),
        w.injection,
    );
    if let Some(a) = route.assist {
        leg(a.body, route.to, a.at, route.arrival(), a.outgoing)
    }
    result
}
