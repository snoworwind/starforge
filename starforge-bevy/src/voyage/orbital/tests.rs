use super::*;

const T: f64 = 1_767_225_600.;
fn parking(body: usize, height: f64) -> State {
    let d = BODIES[body].radius + height;
    State {
        body,
        r: DVec3::X * d,
        v: DVec3::NEG_Z * (mu(body) / d).sqrt(),
    }
}

#[test]
fn earth_400km_elements_coast_and_unpowered_fall() {
    let s = parking(2, 400e3);
    let period = s.elements().period;
    let v = s.v.length();
    println!("LEO circular {:.5} m/s, period {:.5} s", v, period);
    assert!((v - 7672.6).abs() < 0.6 && (period - 5544.86).abs() < 1.);
    let mut fall = State {
        v: DVec3::ZERO,
        ..s
    };
    fall.step(T, 10., DVec3::ZERO);
    println!(
        "10 s fall {:.4} m, speed {:.4} m/s",
        s.r.x - fall.r.x,
        fall.v.length()
    );
    assert!((s.r.x - fall.r.x - 434.7).abs() < 1.);
    let mut coast = s;
    let mut fine = s;
    let dt = period / 128.;
    for i in 0..1280 {
        let t = T + dt * i as f64;
        coast.step(t, dt, DVec3::ZERO);
        for j in 0..4 {
            fine.step(t + dt * 0.25 * j as f64, dt * 0.25, DVec3::ZERO);
        }
    }
    let drift = coast.r.length() - s.r.length();
    let miss = coast.r.distance(fine.r);
    println!(
        "10 LEO orbits radius change {:.5} m, 128 vs 512 steps/orbit miss {:.5} m",
        drift, miss
    );
    assert!(drift.abs() < 150. && miss < 5.);
    let energy = |p: State| 0.5 * p.v.length_squared() - mu(p.body) / p.r.length();
    let angular = |p: State| p.r.cross(p.v).length();
    let de = (energy(coast) / energy(s) - 1.).abs();
    let dh = (angular(coast) / angular(s) - 1.).abs();
    println!("10 periods osculating energy change {de:e}, angular momentum change {dh:e}");
    assert!(de < 1e-5 && dh < 1e-5);
}

#[test]
fn reference_round_trip_and_rotation_on_every_world() {
    for b in 0..BODIES.len() {
        let p = Position::anchor(b);
        let state = surface(p, T);
        assert!(state.surface_velocity(T).length() < 1e-9);
        let prior = nav::body_to_inertial(b, T - 0.1) * p.world();
        let next = nav::body_to_inertial(b, T + 0.1) * p.world();
        assert!(state.v.distance((next - prior) * 5.) < 0.1, "spin {b}");
        let other = nav::parent(b).unwrap_or([2, 32, 36][nav::system(b)]);
        let round = state.relative(other, T).relative(b, T);
        assert!(round.r.distance(state.r) < 0.002 && round.v.distance(state.v) < 1e-7);
        assert!(state.gravity(T).is_finite());
    }
    let mut europa = parking(15, 2e5).relative(5, T);
    europa.step(T, 0.1, DVec3::ZERO);
    assert_eq!(europa.body, 15);
    assert!((europa.r.length() - BODIES[15].radius - 2e5).abs() < 1.);
}

#[test]
fn moving_sphere_contact_at_extreme_speed_and_no_tunneling() {
    let mut a = parking(2, 1e6);
    let mut b = a;
    b.r = -a.r;
    let f = impact(a, b, T, 1.).unwrap();
    assert_eq!(f.0, 2);
    assert!((f.1 - 1e6 / (2. * a.r.length())).abs() < 1e-9);
    a.r.y = 8e6;
    b.r.y = 8e6;
    assert!(impact(a, b, T, 1.).is_none());
}

#[test]
fn conic_families_and_gravity_assist_deflection() {
    let s = parking(5, 30e6);
    let v_inf = 15_000.;
    let peri_speed = (2. * mu(5) / s.r.length() + v_inf * v_inf).sqrt();
    let fly = State {
        v: DVec3::NEG_Z * peri_speed,
        ..s
    };
    let e = fly.elements();
    assert!(e.ecc > 1. && e.period.is_infinite());
    let par = State {
        v: s.v * 2_f64.sqrt(),
        ..s
    };
    assert!(par.elements().apo.is_infinite());
    let mut a = fly;
    let mut b = fly;
    for _ in 0..1000 {
        for (p, sign) in [(&mut a, -1.), (&mut b, 1.)] {
            let dt = sign * 0.035 * p.r.length() / p.v.length();
            let (dr, dv) = conic::drift(p.r, p.v, mu(5), dt).unwrap();
            p.r += dr;
            p.v += dv;
        }
        if a.r.length() > 1e12 {
            break;
        }
    }
    let turn = a.v.angle_between(b.v);
    let expected = 2. * e.ecc.recip().asin();
    println!(
        "Jovian turn {:.4}° theoretical {:.4}°, asymptote Δv {:.1} m/s",
        turn.to_degrees(),
        expected.to_degrees(),
        a.v.distance(b.v)
    );
    assert!((turn - expected).abs() < 1e-4 && a.v.distance(b.v) > 2e4);
}

#[test]
fn lambert_recovers_both_transfer_senses_and_near_parabolic_orbits() {
    let s = parking(2, 400e3);
    let t = s.elements().period;
    for frac in [0.1, 0.25, 0.5, 0.83] {
        let theta = TAU * frac;
        let q = s.r.length() * DVec3::new(theta.cos(), 0., -theta.sin());
        let (initial, last) = lambert::solve(s.r, q, t * frac, mu(2), DVec3::Y).unwrap();
        assert!(initial.distance(s.v) < 1e-6);
        assert!((last.length() - s.v.length()).abs() < 1e-6);
    }
    for scale in [1.2, 2_f64.sqrt(), 2.3] {
        let dt = t * 0.125;
        let v = s.v * scale;
        let (dr, dv) = conic::drift(s.r, v, mu(2), dt).unwrap();
        let (first, last) = lambert::solve(s.r, s.r + dr, dt, mu(2), DVec3::Y).unwrap();
        assert!(first.distance(v) < 1e-5 && last.distance(v + dv) < 1e-5);
    }
}

#[test]
fn moving_target_cost_grid_and_unrelated_system_guard() {
    let s = parking(2, 400e3);
    for target in [3, 4] {
        let grid = windows_from(s, target, T);
        assert_eq!(grid.len(), 96);
        let best = grid.iter().min_by(|a, b| a.dv.total_cmp(&b.dv)).unwrap();
        println!(
            "2→{target} Lambert grid {:.2} m/s duration {:.3} days delay {:.3} days",
            best.dv,
            best.duration / 86400.,
            (best.departure - T) / 86400.
        );
        assert!(best.dv > 2000. && best.dv < 15000.);
        assert!(best.departure >= T && best.duration > 0.);
    }
    assert!(windows_from(s, 33, T).is_empty());
}

#[test]
fn maneuver_plane_apse_and_multi_burn_results_match_expected_elements() {
    let s = parking(2, 400e3);
    let goal = 15e6;
    for (kind, radius, e, tilt) in [
        (Maneuver::Hohmann(goal), goal, 0., 0.),
        (Maneuver::Bielliptic(goal, 3. * goal), goal, 0., 0.),
        (
            Maneuver::Apsis(goal),
            goal,
            (goal - s.r.x) / (goal + s.r.x),
            0.,
        ),
        (Maneuver::Inclination(0.4), s.r.x, 0., 0.4),
        (Maneuver::Plane(DVec3::new(1., 1., 0.)), s.r.x, 0., PI / 4.),
        (Maneuver::Eccentricity(0.2), s.r.x * 1.5, 0.2, 0.),
        (Maneuver::Resonance(1.5), s.r.x, 0., 0.),
    ] {
        let mut k = s;
        let mut t = T;
        let nodes = maneuver(s, t, kind);
        assert!(!nodes.is_empty());
        for node in nodes {
            let (dr, dv) = conic::drift(k.r, k.v, mu(2), node.time - t).unwrap();
            k.r += dr;
            k.v += dv;
            k.v += node.inertial(k);
            t = node.time;
        }
        let el = k.elements();
        assert!(
            (el.apo - radius).abs() < 1.
                && (el.ecc - e).abs() < 1e-7
                && (el.inclination - tilt).abs() < 1e-7,
            "{kind:?} {el:?}"
        );
    }
}

#[test]
fn node_forecast_matches_continuous_coast_around_a_commanded_impulse() {
    let mut s = parking(2, 400e3);
    let node = Node {
        time: T + 301.25,
        dv: DVec3::new(52., 15., -9.),
    };
    let predicted = predict(s, T, 2000., 3, &[node]);
    assert!(predicted.impact.is_none() && predicted.closest.is_some());
    for i in 0..8000 {
        let t = T + i as f64 * 0.25;
        if t == node.time {
            s.v += node.inertial(s);
        }
        s.step(t, 0.25, DVec3::ZERO);
    }
    let &(t, actual) = predicted.samples.last().unwrap();
    let miss = actual.r.distance(s.r);
    println!(
        "Node forecast error at {:.1}s: {:.6} m, {:.8} m/s",
        t - T,
        miss,
        s.v.distance(actual.v)
    );
    assert_eq!(t, T + 2000.);
    assert!(miss < 0.3 && s.v.distance(actual.v) < 0.001);
}

#[test]
fn ephemeris_rebase_preserves_geographic_position_and_local_speed() {
    for (b, body) in BODIES.iter().enumerate() {
        let p = Position::anchor(b);
        let mut s = surface(p, T);
        let q = nav::body_to_inertial(b, T);
        let local = DVec3::new(450., 12., 60.);
        s.v += q * local;
        let time = T + 3.1e6;
        s.retime(T, time);
        let now = nav::body_to_inertial(b, time);
        assert!((now.inverse() * s.r).distance(p.world()) < 1e-5);
        assert!((now.inverse() * s.surface_velocity(time)).distance(local) < 1e-5);
        let angular = TAU / (body.day.abs() * 86400.);
        for k in 0..30 {
            let epoch = T + 0.033 * k as f64 * body.day.abs() * 86400.;
            assert!(spin(b, epoch).length() < 2.5 * angular, "spin jump at {b}");
        }
    }
}

#[test]
fn continuous_transfer_to_lunar_sphere_of_influence() {
    let mut s = parking(2, 400e3);
    let windows = windows_from(s, 3, T);
    let route = windows.iter().min_by(|a, b| a.dv.total_cmp(&b.dv)).unwrap();
    let mut now = T;
    let end = route.departure + route.duration;
    while now < route.departure {
        let dt = (route.departure - now).min(s.max_step(now));
        s.step(now, dt, DVec3::ZERO);
        now += dt;
    }
    // Finite outbound thrust, no direct change to position or velocity.
    let mut dv = route.injection;
    let mut cost = 0.;
    let mut next = now + 120.;
    for _ in 0..10_000 {
        if s.body == 3 || now >= end {
            break;
        }
        if now >= next {
            if let Some(v) = transfer_correction(s, 3, now, end) {
                dv = v - s.v;
            }
            next = now + 1800.;
        }
        let dt = s
            .max_step(now)
            .min(end - now)
            .min(next - now)
            .min(if dv.length() > 0.001 { 2. } else { 600. });
        let impulse = dv.clamp_length_max(40. * dt);
        cost += impulse.length();
        dv -= impulse;
        s.step(now, dt, impulse / dt);
        assert!(s.r.length() > BODIES[s.body].radius);
        now += dt;
    }
    println!(
        "Continuous Moon transfer {:.2} s, Δv {:.2} m/s, distance {:.4} km",
        now - T,
        cost,
        s.r.length() / 1000.
    );
    assert_eq!(s.body, 3);
    assert!(cost < 10_000.);
}

#[test]
fn true_impact_is_refined_and_low_orbit_does_not_cut_through_datum() {
    let s = parking(3, 40.);
    let forecast = predict(s, T, 0.45 * s.elements().period, 3, &[]);
    assert!(forecast.impact.is_none());
    assert!(forecast.closest.unwrap().1 > BODIES[3].radius);
    let dropped = State {
        v: DVec3::ZERO,
        ..parking(2, 100e3)
    };
    let (at, contact) = predict(dropped, T, 1e3, 2, &[]).impact.unwrap();
    assert!((contact.r.length() - BODIES[2].radius).abs() < 0.01);
    assert!((140.0..155.).contains(&(at - T)));
}

#[test]
fn moving_jupiter_changes_heliocentric_speed_on_unpowered_flyby() {
    let mut fly = parking(5, 30e6);
    fly.v = DVec3::Y * (2. * mu(5) / fly.r.length() + 15_000_f64.powi(2)).sqrt();
    let leg = |sign: f64| {
        let mut p = fly;
        let mut t = T;
        for _ in 0..5000 {
            if p.r.length() > 1e10 {
                break;
            }
            let dt = sign * p.max_step(t).min(600.);
            p.step(t, dt, DVec3::ZERO);
            t += dt;
            assert_eq!(p.body, 5);
        }
        assert!(p.r.length() > 1e10);
        let host_velocity = center(5, t).1 + p.v;
        (p.v, host_velocity.length())
    };
    let (a, vi) = leg(-1.);
    let (b, vf) = leg(1.);
    let turn = a.angle_between(b);
    let theory = 2. * fly.elements().ecc.recip().asin();
    println!(
        "Restricted flyby Jupiter: turn {:.4}°, stellar speed {:.2} → {:.2} m/s",
        turn.to_degrees(),
        vi,
        vf
    );
    assert!((turn - theory).abs() < 0.02);
    assert!((vi - vf).abs() > 10_000.);
}

#[test]
fn assists_solve_two_real_arcs_and_recover_the_hyperbola() {
    let s = parking(2, 400e3);
    let plans = search(s, 5, 1_770_000_000., true, false, &Default::default());
    assert_eq!(plans.len(), 96);
    let best = plans
        .iter()
        .copied()
        .filter(|a| a.valid())
        .min_by(|a, b| a.window.dv.total_cmp(&b.window.dv))
        .unwrap();
    let a = best.assist.unwrap();
    println!(
        "via {} bend {:.2}° correction {:.1} dv {:.1}",
        a.body,
        a.turn.to_degrees(),
        a.correction,
        best.window.dv
    );
    let arcs = route_arc(best);
    assert_eq!(arcs.len(), 2);
    for ((body, points), t) in arcs.iter().zip([a.at, best.arrival()]) {
        let miss = points.last().unwrap().distance(center(*body, t).0);
        assert!(miss < 1., "miss {miss}");
    }
    let mut q = State {
        body: a.body,
        r: -a.incoming.normalize() * a.radius * 12.,
        v: a.incoming,
    };
    q.v = approach_velocity(q, a.radius, Some(a.miss));
    assert!((q.elements().peri - a.radius).abs() < 1e-3);
    assert!(q.v.dot(q.r) < 0.);
    assert!(a.correction < a.incoming.distance(a.outgoing));
}
#[test]
fn atmospheric_corridor_obeys_shield_and_dynamic_pressure_limits() {
    use super::itinerary::entry;
    let mut v = super::super::vehicle::Vehicle::default();
    v.shield = true;
    for b in [2, 4, 23] {
        let e = entry(b, 3000., &v).unwrap();
        println!(
            "{} h {:.1} loss {:.1} q {:.2} MW {:.2}",
            b, e.altitude, e.loss, e.peak_q, e.flux
        );
        assert!(e.altitude > 12000. && e.loss > 25. && e.peak_q <= 48000. && e.flux <= 7.);
    }
    assert!(entry(3, 3000., &v).is_none());
    v.shield = false;
    assert!(entry(2, 3000., &v).is_none());
}
