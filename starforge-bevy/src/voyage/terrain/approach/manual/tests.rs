use super::*;

fn fixture(x: f32, z: f32, peak: f32) -> Chart {
    let mut origin = Position::anchor(3);
    origin.altitude = 0.;
    origin.yaw = 0.;
    origin.pitch = 0.;
    Chart {
        origin,
        patch: Patch::area(
            HALF_TILES,
            0.,
            move |u, v| if u == x && v == z { peak } else { 0. },
        ),
        trees: default(),
    }
}

#[test]
fn lateral_pass_over_a_single_post_catches_the_bow_between_safe_endpoints() {
    let chart = fixture(16., -38., 15.);
    let mut from = chart.origin;
    from.altitude = 16.;
    let path = Move::new(from, from, 0., 0., DVec3::X * 32.);
    for variant in 0..4 {
        assert!(chart.stop(variant, path, 0., 0., 0).is_none());
        assert!(chart.stop(variant, path, 1., 1., 0).is_none());
        let t = chart.stop(variant, path, 0., 1., 0).unwrap();
        assert!((0.08..0.30).contains(&t), "{variant} {t}");
        let interval = (0..37)
            .find_map(|i| chart.stop(variant, path, i as f64 / 37., (i + 1) as f64 / 37., 0))
            .unwrap();
        assert!((interval - t).abs() * 32. < 0.0021);
    }
}

#[test]
fn rotating_bow_clips_pinnacle_at_north_across_yaw_wrap() {
    let chart = fixture(0., -39., 14.);
    let mut from = chart.origin;
    from.altitude = 16.;
    from.yaw = std::f32::consts::TAU - 0.65;
    let mut to = from;
    to.yaw = 0.65;
    let path = Move::new(from, to, 0., 0., DVec3::ZERO);
    assert!((path.angles.x - 1.3).abs() < 1e-5);
    for variant in 0..4 {
        for t in [0., 1.] {
            assert!(chart.stop(variant, path, t, t, 0).is_none());
        }
        assert!(chart.stop(variant, path, 0.5, 0.5, 0).is_some());
        assert!(chart.stop(variant, path, 0., 1., 0).unwrap() < 0.5);
    }
}

#[test]
fn steering_is_truncated_instead_of_raising_the_planet_or_ship() {
    let chart = fixture(16., -38., 15.);
    let mut from = chart.origin;
    from.altitude = 16.;
    let mut guard = Guard {
        variant: 0,
        chart: Some(chart),
        ..default()
    };
    let mut to = from;
    let delta = DVec3::X * 32.;
    to.advance(delta);
    let mut bank = 0.01;
    assert!(guard.limit(from, 0., delta, &mut to, &mut bank, 3.));
    let travelled = from.offset(to.world()).x;
    // The clipped bow extends to x=6.5 at this station. Previously
    // the 4 m column filled the empty region out to x=8. Allow for the
    // 13 cm protective skin and the side of the quarter-metre peak.
    let contact = 16. - 6.5 - MARGIN as f64 - 0.01;
    assert!(
        (contact - 0.09..=contact).contains(&travelled),
        "{travelled}"
    );
    assert_eq!(to.altitude, 16.);
    assert!((bank as f64 - 0.01 * travelled / 32.).abs() < 1e-6);
    let before = to;
    to.advance(DVec3::Y * 5.);
    assert!(!guard.limit(before, bank, DVec3::Y * 5., &mut to, &mut bank, 8.));
    assert_eq!(to.altitude, 21.);
}

#[test]
fn restored_overlap_permits_only_vertical_recovery() {
    let chart = fixture(0., -39., 15.);
    let mut from = chart.origin;
    from.altitude = 16.;
    let mut guard = Guard {
        variant: 0,
        chart: Some(chart),
        ..default()
    };
    let mut to = from;
    let delta = DVec3::new(14., 3., -4.);
    to.advance(delta);
    to.pitch = 0.01;
    let mut bank = 0.03;
    assert!(guard.limit(from, 0., delta, &mut to, &mut bank, 2.));
    assert_eq!(from.up, to.up);
    assert_eq!(bank, 0.);
    assert_eq!(to.pitch, 0.);
    assert_eq!(to.altitude, 19.);
}

#[test]
fn chart_retains_edges_and_rebases_on_a_different_body() {
    let chart = fixture(0., 0., 0.);
    let mut p = chart.origin;
    p.advance(DVec3::X * 39.99);
    assert!(chart.covers(p));
    p.advance(DVec3::X * 0.02);
    assert!(!chart.covers(p));
    p = chart.origin;
    p.body = 2;
    assert!(!chart.covers(p));
    for variant in 0..4 {
        for col in columns(variant).chain(jacks::airborne()) {
            let r = (col.center.abs() + col.half).length();
            let inflate = (MARGIN + 0.01 + r * 0.045) * 3_f32.sqrt();
            assert!(ROAM + r + inflate < HALF_TILES as f32 * SPACING);
            assert!(r + inflate < 52.);
        }
    }
}

/// Independent spot check against the ungridded geology. Cover the
/// *admitted prefix* even for a rejected pass, including its terminal pose.
/// SOL_PASSES=12 cargo test audit_manual_sweeps -- --ignored --nocapture
#[test]
#[ignore = "dense low-flight survey"]
fn audit_manual_sweeps() {
    let count = std::env::var("SOL_PASSES")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(2);
    let mut min = f64::INFINITY;
    let mut probes = 0u64;
    let mut blocked = 0;
    let mut trapped = 0;
    let mut trials = 0;
    let mut misses = 0;
    let mut guard = Guard::default();
    let started = std::time::Instant::now();
    for k in 0..count {
        for body in 0..5 {
            for site in 0..sites::count(body) {
                let mut p = sites::orbit(body, site);
                p.altitude = 0.;
                let phi = (k * 17 + site * 5 + body) as f64 * 2.399963229728653;
                let (sin, cos) = phi.sin_cos();
                p.advance(DVec3::new(sin, 0., cos) * ((k % 12) * 23) as f64);
                p.altitude = height(body, p.up) + 12. + ((k + site) % 6) as f64 * 1.8;
                p.pitch = 0.14 * sin as f32;
                p.yaw = phi.rem_euclid(std::f64::consts::TAU) as f32;
                let variant = (site + k) % 4;
                let bank = 0.14 * cos as f32;
                let mut roll = bank - 0.07 * sin as f32;
                let mut q = p;
                let delta = DVec3::new(cos * 23., -4.5, -sin * 23.);
                q.advance(delta);
                q.yaw += 0.095 * cos as f32;
                q.pitch -= 0.064;
                guard.variant = variant;
                let path = Move::new(p, q, bank, roll, delta);
                let denied = guard.limit(p, bank, delta, &mut q, &mut roll, 2.);
                let end = ((q.altitude - p.altitude) / delta.y).clamp(0., 1.);
                trials += 1;
                if denied {
                    blocked += 1;
                }
                if end == 0. {
                    trapped += 1;
                    continue;
                }
                let mut gap = f64::INFINITY;
                for i in 0..=8 {
                    let (point, bank) = path.at(end * i as f64 / 8.);
                    let rot = Quat::from_euler(EulerRot::YXZ, point.yaw, point.pitch, bank);
                    let base = point.world();
                    let frame = point.frame();
                    for col in shell::leaves(variant).chain(jacks::airborne()) {
                        for x in [-1., 0., 1.] {
                            for z in [-1., 0., 1.] {
                                let v = col.center + col.half * Vec3::new(x, -1., z);
                                let world = base + frame * (rot * v).as_dvec3();
                                let clearance =
                                    world.length() - p.radius() - height(body, world.normalize());
                                gap = gap.min(clearance);
                                probes += 1;
                            }
                        }
                    }
                }
                if gap < 0. {
                    eprintln!("penetration {gap:.5} body={body} site={site} k={k} end={end:.5}");
                    misses += 1;
                }
                min = min.min(gap);
            }
        }
        eprintln!(
            "pass {k}: trials={trials} blocked={blocked} at_start={trapped} probes={probes} min={min:.5} misses={misses} elapsed={:.1}s",
            started.elapsed().as_secs_f32()
        );
    }
    assert_eq!(misses, 0);
}

#[test]
fn tree_between_elevated_ends_stays_intact_and_blocks_a_low_pass() {
    let mut chart = fixture(0., 0., 0.);
    chart
        .trees
        .insert(Vec3::new(16., 0., -38.), 19., 1.5, 7., 0.3);
    let mut p = chart.origin;
    p.altitude = 16.;
    for _ in 0..2 {
        for variant in 0..4 {
            let path = Move::new(p, p, 0., 0., DVec3::X * 32.);
            for t in [0., 1.] {
                assert!(chart.stop(variant, path, t, t, 0).is_none());
            }
            assert!(chart.stop(variant, path, 0., 1., 0).unwrap() < 0.3);
            let mut high = p;
            high.altitude = 34.;
            assert!(
                chart
                    .stop(
                        variant,
                        Move::new(high, high, 0., 0., path.delta),
                        0.,
                        1.,
                        0
                    )
                    .is_none()
            );
        }
    }
}

#[test]
fn existing_ground_contact_does_not_waive_overhead_clearance() {
    let mut chart = fixture(0., -39., 15.);
    chart
        .trees
        .insert(Vec3::new(14., 0., -39.), 60., 12., 35., 0.3);
    let mut from = chart.origin;
    from.altitude = 16.;
    let mut guard = Guard {
        variant: 0,
        chart: Some(chart),
        ..default()
    };
    let mut to = from;
    let delta = DVec3::Y * 28.;
    to.advance(delta);
    assert!(guard.limit(from, 0., delta, &mut to, &mut 0., 2.));
    assert!((16.01..35.).contains(&to.altitude), "{:?}", to.altitude);
    let first = to.altitude;
    for _ in 0..20 {
        from = to;
        to.advance(delta);
        assert!(guard.limit(from, 0., delta, &mut to, &mut 0., 2.));
        assert!(to.altitude - first < 0.01);
    }
}

#[test]
fn fast_turn_across_a_slope_stops_at_the_first_contact_at_any_cadence() {
    let mut chart = fixture(0., 0., 0.);
    chart.patch = Patch::area(HALF_TILES, 0., |_, z| -0.28 * z);
    let mut from = chart.origin;
    from.altitude = 16.8;
    from.yaw = std::f32::consts::TAU - 1.24;
    let mut to = from;
    to.yaw = 1.24;
    let path = Move::new(from, to, 0., 0., DVec3::X * 19.);
    // Independent support function of each leaf against the infinite
    // plane. No terrain posts, broad boxes or triangle tests are used.
    let normal = Vec3::new(0., 1., 0.28);
    let mut guard = Guard {
        chart: Some(chart),
        ..default()
    };
    for variant in 0..4 {
        guard.variant = variant;
        let clearance = |guard: &Guard, pose| {
            let (origin, rot) = guard.chart.as_ref().unwrap().pose(pose);
            let n = rot.inverse() * normal;
            let drop = shell::leaves(variant)
                .chain(jacks::airborne())
                .map(|c| n.abs().dot(c.half + Vec3::splat(SKIN)) - n.dot(c.center))
                .fold(f32::NEG_INFINITY, f32::max);
            normal.dot(origin) - drop
        };
        assert!(clearance(&guard, path.at(0.)) > 0.);
        assert!(clearance(&guard, path.at(1.)) > 0.);
        assert!(clearance(&guard, path.at(0.5)) < 0.);
        let mut reference = None;
        for frames in [1, 7, 30, 60, 144] {
            let mut p = from;
            let delta = path.delta / frames as f64;
            let mut bank = 0.;
            let hit = (1..=frames).any(|i| {
                let initial = p;
                p.advance(delta);
                p.yaw = path.at(i as f64 / frames as f64).0.yaw;
                guard.limit(initial, bank, delta, &mut p, &mut bank, 3.)
            });
            assert!(hit);
            let t = from.offset(p.world()).x / path.delta.x;
            let gap = clearance(&guard, (p, bank));
            assert!(
                (-0.0001..0.001).contains(&gap),
                "variant={variant} frames={frames} gap={gap} t={t}"
            );
            let first = *reference.get_or_insert(t);
            assert!(
                (first - t).abs() < 0.0002,
                "variant={variant} frames={frames} t={t} first={first}"
            );
        }
    }
}

#[test]
fn level_turn_preserves_a_submillimetre_gap_above_the_skin() {
    let chart = fixture(0., 0., 0.);
    for (offset, strike) in [(0.0004, false), (-0.0004, true)] {
        let mut from = chart.origin;
        from.altitude = f64::from(ships::GROUND_CLEARANCE + SKIN) + offset;
        let mut to = from;
        to.yaw = 1.3;
        let path = Move::new(from, to, 0., 0., DVec3::ZERO);
        assert_eq!(chart.stop(0, path, 0., 1., 0).is_some(), strike);
    }
}

#[test]
fn chords_enclose_rotating_corners_during_radial_and_lateral_motion() {
    let chart = fixture(0., 0., 0.);
    let mut from = chart.origin;
    from.altitude = 38.;
    from.yaw = std::f32::consts::TAU - 0.032;
    for i in 0..24 {
        let angle = i as f32 * 2.3999632;
        from.pitch = angle.sin() * 1.48;
        let bank = angle.cos() * 0.31;
        let mut to = from;
        to.yaw = (from.yaw + 0.039 * angle.cos()).rem_euclid(std::f32::consts::TAU);
        to.pitch += 0.026 * angle.sin();
        let delta = DVec3::new(19., 18. * angle.sin() as f64, -17.);
        let path = Move::new(from, to, bank, bank - 0.024, delta);
        let middle = path.at(0.5);
        let rotation = chart.pose(middle).1;
        let chord = shell::Chord::new(
            chart.pose(path.at(0.)),
            chart.pose(path.at(1.)),
            rotation,
            path.bend(1., middle),
            SKIN,
        );
        let samples = (0..=8)
            .map(|j| {
                let t = j as f64 / 8.;
                let (origin, rot) = chart.pose(path.at(t));
                (t as f32, origin, rot)
            })
            .collect::<Vec<_>>();
        for col in columns(i % 4)
            .step_by(9)
            .chain(jacks::airborne().step_by(31))
        {
            let (bound, start, travel) = chord.cast(col);
            for &(t, origin, rot) in &samples {
                for x in [-1., 1.] {
                    for y in [-1., 1.] {
                        for z in [-1., 1.] {
                            let offset = Vec3::new(x, y, z) * (col.half + Vec3::splat(MARGIN));
                            let corner = origin + rot * (col.center + offset);
                            let local = rotation.inverse() * (corner - (start + t * travel));
                            assert!(
                                local.abs().cmple(bound.half).all(),
                                "{i} {t} {col:?} {local:?} {bound:?}"
                            );
                        }
                    }
                }
            }
        }
    }
}
