use super::*;

/// Minimize distance on a cubic Hermite segment in target-relative axes.
/// An ordinary straight chord cuts *through* a low circular orbit.
fn closest(a: State, b: State, dt: f64) -> (f64, f64) {
    let start = a.r;
    let delta = b.r - start;
    let v = a.v * dt;
    let w = b.v * dt;
    let quadratic = 3. * delta - 2. * v - w;
    let cubic = v + w - 2. * delta;
    let position = |x: f64| start + x * (v + x * (quadratic + x * cubic));
    let mut best = if a.r.length_squared() < b.r.length_squared() {
        (0., a.r.length())
    } else {
        (1., b.r.length())
    };
    if a.r.dot(v) < 0. && b.r.dot(w) > 0. {
        let (mut left, mut right) = (0., 1.);
        for _ in 0..24 {
            let x = 0.5 * (left + right);
            if position(x).dot(v + x * (2. * quadratic + 3. * x * cubic)) < 0. {
                left = x;
            } else {
                right = x;
            }
        }
        let x = 0.5 * (left + right);
        let radius = position(x).length();
        if radius < best.1 {
            best = (x, radius);
        }
    }
    best
}

/// A chord is an inexpensive broad-phase test. Reintegrate the ingress
/// bracket to reject false contact and locate the first surface crossing.
fn contact(prior: State, ship: State, t: f64, dt: f64) -> Option<(f64, State)> {
    let (body, _) = impact(prior, ship, t, dt)?;
    let a = prior.relative(body, t);
    let b = ship.relative(body, t + dt);
    let radius = BODIES[body].radius;
    if a.r.length() <= radius {
        return Some((0., a));
    }
    let at = |time: f64| {
        let mut s = prior;
        s.step(t, time, DVec3::ZERO);
        s.relative(body, t + time)
    };
    let mut hi = dt;
    let mut entry = b;
    if b.r.length() > radius {
        hi = dt * closest(a, b, dt).0;
        entry = at(hi);
        if entry.r.length() > radius {
            return None;
        }
    }
    let mut lo = 0.;
    for _ in 0..32 {
        let mid = 0.5 * (lo + hi);
        let candidate = at(mid);
        if candidate.r.length() > radius {
            lo = mid;
        } else {
            hi = mid;
            entry = candidate;
        }
    }
    Some((hi, entry))
}

/// Bound both the integration work and the plot size. When the work budget
/// runs out the final timestamp records the actual extent of the prediction.
pub fn predict(start: State, utc: f64, horizon: f64, target: usize, nodes: &[Node]) -> Prediction {
    let mut out = Prediction::default();
    out.samples.push((utc, start));
    if !(horizon > 0. && horizon.is_finite() && utc.is_finite()) {
        return out;
    }
    let mut queue: Vec<_> = nodes
        .iter()
        .copied()
        .filter(|n| n.time >= utc && n.time <= utc + horizon && n.dv.is_finite())
        .collect();
    queue.sort_by(|a, b| a.time.total_cmp(&b.time));
    let mut pending = queue.into_iter().peekable();
    let mut ship = start;
    let mut t = utc;
    let end = t + horizon;
    let spacing = horizon / 256.;
    let track = target < BODIES.len() && nav::system(target) == nav::system(start.body);
    let mut previous = track.then(|| start.relative(target, utc));
    for _ in 0..4096 {
        let mut burn = false;
        while let Some(n) = pending.next_if(|n| n.time <= t) {
            ship.v += n.inertial(ship);
            burn = true;
        }
        if burn {
            out.samples.push((t, ship));
        }
        let stop = pending.peek().map_or(end, |n| n.time);
        let dt = ship.max_step(t).min(stop - t).min(spacing);
        if dt <= 0. || dt + t == t {
            break;
        }
        let prior = ship;
        ship.step(t, dt, DVec3::ZERO);
        let mut elapsed = dt;
        if let Some((crossing, entry)) = contact(prior, ship, t, dt) {
            elapsed = crossing;
            ship = entry;
            out.impact = Some((t + elapsed, ship));
        }
        if let Some(prev) = previous {
            let now = ship.relative(target, t + elapsed);
            let (fraction, distance) = closest(prev, now, elapsed);
            previous = Some(now);
            if out.closest.is_none_or(|(_, best)| distance < best) {
                out.closest = Some((t + elapsed * fraction, distance));
            }
        }
        t += elapsed;
        if out.impact.is_some()
            || t >= end
            || out
                .samples
                .last()
                .is_none_or(|(ts, s)| t - ts >= 0.99 * spacing || s.body != ship.body)
        {
            out.samples.push((t, ship));
        }
        if out.impact.is_some() {
            break;
        }
    }
    if out.samples.last().is_none_or(|(ts, _)| t > *ts) {
        out.samples.push((t, ship));
    }
    out
}
