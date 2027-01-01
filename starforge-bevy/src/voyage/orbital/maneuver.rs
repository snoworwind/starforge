use super::*;
use planning::Maneuver;

/// First future intersection of a closed osculating orbit and a target
/// plane. Delta-v is expressed in the frame *there*, not the current one.
fn plane_change(start: State, utc: f64, target: DVec3) -> Option<Node> {
    let [_, n, r] = start.axes();
    let target = target.try_normalize()?;
    let line = n.cross(target);
    let e = start.elements();
    if e.ecc >= 1. {
        return None;
    }
    let dir = if line.length_squared() < 1e-20 {
        r
    } else {
        let line = line.normalize();
        if n.dot(r.cross(line)) < 0. {
            -line
        } else {
            line
        }
    };
    let h = start.r.cross(start.v);
    let gm = mu(start.body);
    let eccentric = start.v.cross(h) / gm - r;
    let pericentre = if e.ecc > 1e-10 {
        eccentric.normalize()
    } else {
        r
    };
    let phase = |d: DVec3| {
        let nu_cos = d.dot(pericentre);
        let nu_sin = n.dot(pericentre.cross(d));
        let anomaly = ((1. - e.ecc * e.ecc).sqrt() * nu_sin).atan2(e.ecc + nu_cos);
        anomaly - e.ecc * anomaly.sin()
    };
    let delta = phase(dir) - phase(r);
    let delay = if delta.abs() < 1e-10 {
        0.
    } else {
        e.period * delta.rem_euclid(TAU) / TAU
    };
    let speed = gm * (1. + eccentric.dot(dir)) / h.length();
    let dv = DVec3::new(
        speed * (n.dot(target) - 1.),
        speed * n.dot(target.cross(dir)),
        0.,
    );
    Some(Node {
        time: utc + delay,
        dv,
    })
}

/// Construct impulsive guidance nodes only. Actual burns are finite thrust
/// commands from the flight controller, not changes made to the live state.
pub fn maneuver(start: State, utc: f64, kind: Maneuver) -> Vec<Node> {
    let r = start.r.length();
    let gm = mu(start.body);
    let [tangent, n, radial] = start.axes();
    let circular = |radius: f64| (gm / radius).sqrt();
    let speed = |radius: f64, other: f64| (gm * (2. / radius - 2. / (radius + other))).sqrt();
    let half_period = |a: f64, b: f64| PI * (((a + b) * 0.5).powi(3) / gm).sqrt();
    let aim = |v: DVec3| {
        let dv = v - start.v;
        Node {
            time: utc,
            dv: DVec3::new(dv.dot(tangent), dv.dot(n), dv.dot(radial)),
        }
    };
    let impulse = |time: f64, dv: f64| Node {
        time,
        dv: DVec3::X * dv,
    };
    let at = |q: f64| aim(tangent * speed(r, q));
    let mut nodes = match kind {
        Maneuver::Circularize => vec![aim(tangent * circular(r))],
        Maneuver::Escape => vec![aim(tangent * (2. * gm / r).sqrt() * 1.001)],
        Maneuver::Match(v) => vec![aim(v)],
        Maneuver::Apsis(q) if q > 0. => vec![at(q)],
        Maneuver::Eccentricity(e) if (0.0..1.).contains(&e) => vec![at(r * (1. + e) / (1. - e))],
        Maneuver::Resonance(ratio) if ratio > 0. => {
            let period = start.elements().period * ratio;
            let other = 2. * (gm * (period / TAU).powi(2)).cbrt() - r;
            if other <= BODIES[start.body].radius || !period.is_finite() {
                return vec![];
            }
            let first = at(other);
            vec![
                first,
                Node {
                    time: utc + period,
                    dv: -first.dv,
                },
            ]
        }
        Maneuver::Inclination(angle) if (0.0..=PI).contains(&angle) => {
            let axis = DVec3::Y.cross(n).try_normalize().unwrap_or(radial);
            let target = DVec3::Y * angle.cos() + axis.cross(DVec3::Y) * angle.sin();
            plane_change(start, utc, target).into_iter().collect()
        }
        Maneuver::Plane(target) => plane_change(start, utc, target).into_iter().collect(),
        Maneuver::Hohmann(q) if q > BODIES[start.body].radius => {
            vec![
                at(q),
                impulse(utc + half_period(r, q), circular(q) - speed(q, r)),
            ]
        }
        Maneuver::Bielliptic(q, high) if q > BODIES[start.body].radius && high > r.max(q) => {
            let mid = utc + half_period(r, high);
            vec![
                at(high),
                impulse(mid, speed(high, q) - speed(high, r)),
                impulse(mid + half_period(high, q), circular(q) - speed(q, high)),
            ]
        }
        _ => vec![],
    };
    if nodes
        .iter()
        .any(|node| !node.time.is_finite() || !node.dv.is_finite())
    {
        nodes.clear();
    }
    nodes
}
