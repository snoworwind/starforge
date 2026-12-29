use super::*;

#[test]
fn sweeps_cross_faces_edges_and_corners_between_endpoints() {
    let tri = [Vec3::ZERO, Vec3::X * 2., Vec3::Z * 2.];
    for p in [
        Vec3::new(0.4, 0., 0.5),
        Vec3::new(1., 0., 1.),
        Vec3::new(2., 0., 0.),
    ] {
        let initial = tri.map(|v| v - p - Vec3::Y * 20.);
        let shape = Vec3::splat(0.1);
        let delta = Vec3::NEG_Y * 80.;
        assert!(swept_triangle(initial, shape, Vec3::ZERO).is_none());
        assert!(swept_triangle(initial.map(|v| v - delta), shape, Vec3::ZERO).is_none());
        let impact = swept_triangle(initial, shape, delta).unwrap();
        assert!((impact - 19.9 / 80.).abs() < 1e-6);
    }
    // Shares the bounds of the face but never reaches its diagonal.
    let near = tri.map(|v| v - Vec3::splat(1.9));
    assert!(swept_triangle(near, Vec3::splat(0.1), Vec3::NEG_Y * 4.).is_none());
}

#[test]
fn four_shells_clear_planar_slopes_and_reject_lateral_outcrops() {
    for variant in 0..4 {
        let parts = columns(variant).collect::<Vec<_>>();
        assert!(parts.len() > 150);
        for part in &parts {
            assert!((part.center.abs() + part.half).length() < 51.);
        }
        for slope in [Vec2::ZERO, Vec2::new(0.27, -0.12), Vec2::new(-0.10, 0.30)] {
            let tilt =
                Quat::from_rotation_arc(Vec3::Y, Vec3::new(-slope.x, 1., -slope.y).normalize());
            let ground = Patch::build(move |x, z| slope.dot(Vec2::new(x, z)));
            let foot = ships::GROUND_CLEARANCE;
            assert!(
                !parts
                    .iter()
                    .any(|&part| ground.crosses(part, tilt, foot + 7., foot, MARGIN))
            );
        }
        let ridge = Patch::build(|x, z| if x == 8. && z == 12. { 9. } else { 0. });
        assert!(parts.iter().any(|&part| ridge.crosses(
            part,
            Quat::IDENTITY,
            180.,
            ships::GROUND_CLEARANCE,
            MARGIN
        )));
    }
}

#[test]
fn every_default_descent_remains_clear_without_modifying_the_ground() {
    for body in 0..5 {
        let p = Position::anchor(body);
        let before = height(body, p.up);
        for variant in 0..4 {
            assert!(!blocked(p, variant), "body {body} variant {variant}");
        }
        assert_eq!(before, height(body, p.up));
    }
}

#[test]
fn edge_contact_is_invariant_to_sweep_partitioning() {
    let mut state = 1931_u32;
    let mut unit = || {
        state = state.wrapping_mul(1664525).wrapping_add(1013904223);
        (state >> 8) as f32 / 16777216.
    };
    let mut point = || Vec3::new(unit(), unit(), unit()) * 6. - Vec3::splat(3.);
    for _ in 0..3000 {
        let tri = [point(), point(), point()];
        let half = point().abs() * 0.5;
        let delta = point() * 5.;
        let full = swept_triangle(tri, half, delta);
        let split = (0..7).find_map(|i| {
            let interval = delta / 7.;
            swept_triangle(tri.map(|p| p - interval * i as f32), half, interval)
                .map(|time| (time + i as f32) / 7.)
        });
        assert_eq!(full.is_some(), split.is_some());
        if let (Some(a), Some(b)) = (full, split) {
            assert!((a - b).abs() < 0.00005);
        }
    }
}

// Run with --ignored --nocapture. The independent witness queries the
// continuous geology at the transformed undersides, not at lattice posts.
// SOL_SURVEYS controls the count per landmark. SOL_START resumes the exact
// sequence without changing the displacement, yaw or airframe of a case.
#[test]
#[ignore = "extended terrain survey across all planetary landmarks"]
fn audit_approach_against_dense_ground_truth() {
    use std::time::Instant;
    let param = |key, fallback| {
        std::env::var(key)
            .ok()
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(fallback)
    };
    let start = param("SOL_START", 0);
    let count = param("SOL_SURVEYS", 4);
    let samples = param("SOL_SUBDIV", 1).clamp(1, 24);
    let now = Instant::now();
    let mut attempts = 0;
    let mut accepted = 0;
    let mut obstructed = 0;
    let mut missed = 0;
    let mut probes = 0u64;
    let mut check_us = 0u128;
    for k in start..start + count {
        for body in 0..5 {
            for i in 0..sites::count(body) {
                let mut p = sites::orbit(body, i);
                let variant = (k + i) % 4;
                let phase = k as f64 * 2.399963229728653;
                let dist = if k == 0 {
                    0.
                } else {
                    18. * ((k % 24) as f64 + 1.)
                };
                p.altitude = 0.;
                p.advance(DVec3::new(phase.cos(), 0., phase.sin()) * dist);
                p.yaw = phase.rem_euclid(std::f64::consts::TAU) as f32;
                p.altitude = height(body, p.up) + 80.;
                p.pitch = 0.;
                attempts += 1;
                if is_water(p) || landing_hazard(p).is_some() {
                    continue;
                }
                let clock = Instant::now();
                let deny = blocked(p, variant);
                check_us += clock.elapsed().as_micros();
                if deny {
                    obstructed += 1;
                    continue;
                }
                accepted += 1;
                let rot = Quat::from_rotation_y(p.yaw) * stance(p);
                let frame = p.frame();
                let centre =
                    p.up * (p.radius() + height(body, p.up) + f64::from(ships::GROUND_CLEARANCE));
                let mut minimum = f64::INFINITY;
                for col in shell::leaves(variant) {
                    for x in 0..=samples {
                        for z in 0..=samples {
                            let pos = col.center
                                + Vec3::new(
                                    col.half.x * (2. * x as f32 / samples as f32 - 1.),
                                    -col.half.y,
                                    col.half.z * (2. * z as f32 / samples as f32 - 1.),
                                );
                            let at = centre + frame * (rot * pos).as_dvec3();
                            let gap = at.length() - p.radius() - height(body, at.normalize());
                            minimum = minimum.min(gap);
                            probes += 1;
                        }
                    }
                }
                if minimum < 0. {
                    eprintln!(
                        "negative gap {minimum:.4} body={body} site={i} sample={k} variant={variant}"
                    );
                    missed += 1;
                }
            }
        }
        eprintln!(
            "sample {k} trials={attempts} accepted={accepted} hull_vetoes={obstructed} missed={missed} probes={probes} mean_us={} wall={:.2}s",
            check_us / (accepted + obstructed).max(1) as u128,
            now.elapsed().as_secs_f64()
        );
    }
    assert_eq!(missed, 0);
}

#[test]
fn subcell_martian_ledge_is_rejected_before_touchdown() {
    // Regression from the 31-site survey. A 4 m grid alone cleared
    // the aft shell while the independent underside probe went below it.
    let mut p = sites::orbit(4, 1);
    let phase = 152. * 2.399963229728653_f64;
    p.altitude = 0.;
    p.advance(DVec3::new(phase.cos(), 0., phase.sin()) * 162.);
    p.yaw = phase.rem_euclid(std::f64::consts::TAU) as f32;
    p.altitude = height(4, p.up) + 80.;
    p.pitch = 0.;
    // The wider shoe survey may independently veto this same ledge.
    // Exercise the hull sweep directly even when a foot has no support.
    assert!(blocked(p, 1));
    assert!(approach_hazard(p, 1).is_some());
}

#[test]
fn interior_peak_is_not_culled_by_the_corners_of_its_tile() {
    for x in 1..=3 {
        for z in 1..=3 {
            let terrain = Patch::build(move |u, v| {
                if u == x as f32 && v == z as f32 {
                    1.5
                } else {
                    0.
                }
            });
            let column = Column {
                center: Vec3::new(x as f32, 0., z as f32),
                half: Vec3::splat(0.5),
            };
            assert!(terrain.crosses(column, Quat::IDENTITY, 3., 1.6, MARGIN));
        }
    }
}

// Find a heading or small lateral relocation for a curated approach
// without changing the boulders, the landing limits or the terrain.
#[test]
#[ignore = "survey authored landing fixes"]
fn survey_reference_fixes() {
    for (body, i, yaw) in [(3, 1, 0.), (2, sites::CORSICA, 120.), (1, 0, 0.)] {
        let mut origin = sites::orbit(body, i);
        origin.altitude = height(body, origin.up) + 94.;
        let mut found = 0;
        'search: for dist in [0., 2., 4., 7., 11., 16., 25., 40.] {
            for axis in 0..if dist == 0. { 1 } else { 8 } {
                let a = axis as f64 * std::f64::consts::FRAC_PI_4;
                let mut p = origin;
                p.advance(DVec3::new(a.sin(), 0., a.cos()) * dist);
                p.east = nav::east(p.up);
                p.altitude = if body == 2 {
                    height(body, p.up) + 94.
                } else {
                    Position::anchor(body).altitude
                };
                p.pitch = if body == 2 {
                    -13_f32.to_radians()
                } else {
                    Position::anchor(body).pitch
                };
                for turn in [
                    0., 5., -5., 15., -15., 30., -30., 45., -45., 90., -90., 180.,
                ] {
                    p.yaw = ((yaw + turn) as f32).to_radians();
                    if (0..4).all(|v| approach_hazard(p, v).is_none()) {
                        eprintln!(
                            "clear body={body} d={dist} site={:?} yaw={}",
                            lat_lon(p.up),
                            yaw + turn
                        );
                        found += 1;
                        if found == 2 {
                            break 'search;
                        }
                    }
                }
            }
        }
        assert!(found > 0);
    }
}

#[test]
fn authored_approaches_leave_the_original_rocks_in_place() {
    let lunar = sites::orbit(3, 1);
    let mut coast = sites::orbit(2, sites::CORSICA);
    coast.yaw = sites::COAST_YAW;
    let mut low = coast;
    low.altitude = height(2, low.up) + 94.;
    low.pitch = -13_f32.to_radians();
    for p in [lunar, coast, low] {
        for variant in 0..4 {
            assert_eq!(
                approach_hazard(p, variant),
                None,
                "{} {variant} {}",
                p.body,
                p.altitude
            );
        }
    }
    // With the nose pointing north, the original lunar boulder is in
    // the empty part of the port centre brace's rectangular envelope.
    // Prove it is still there, then turn the very same leg into it.
    let mut north = lunar;
    north.yaw = 0.;
    let path = survey(north, 0);
    let landed = path.pose(1.);
    let strikes = |col| {
        path.patch.stones.crosses(
            col,
            landed.rotation,
            Vec3::Y * landed.height,
            Vec3::ZERO,
            0.035,
        )
    };
    assert!(strikes(path.jacks[2].brace));
    assert!(
        path.jacks[2]
            .contact(|col, _| strikes(col).then_some(()))
            .is_none()
    );
    assert!(!path.blocked(Phase::Down));
    assert!(!path.blocked(Phase::Lift));
    for (mut p, heading, part) in [(lunar, -10_f32, Part::Leg(2)), (low, 120_f32, Part::Lift)] {
        p.yaw = heading.to_radians();
        let path = survey(p, 0);
        for phase in [Phase::Down, Phase::Lift] {
            assert_eq!(
                path.collision(phase),
                Some(Impact {
                    obstacle: Obstacle::Rock,
                    part
                })
            );
        }
    }
}

#[test]
fn ascent_uses_the_same_attitude_as_the_rendered_ship_at_every_height() {
    for body in 0..5 {
        let mut log = Journal::new(body);
        let mut p = log.ship;
        let level = height(body, p.up);
        p.altitude = level + ships::GROUND_CLEARANCE as f64;
        p.pitch = 0.;
        let path = Approach {
            origin: p,
            level,
            tilt: stance(p),
            patch: Patch::build(|_, _| 0.),
            forest: default(),
            lift: 0.,
            jacks: jacks::fitted(p),
            variant: 0,
        };
        let course = Course::Ascent { from: p };
        let f = Flight {
            course: Some(course),
            ..default()
        };
        for i in 0..=250 {
            trajectory(course, &mut log, i as f64 / 250.);
            let reverse = 1. - (log.ship.altitude - p.altitude) / handling::HOVER_RISE;
            let pose = path.at(Phase::Lift, reverse);
            let actual = scene::hull_rotation(log.ship, Mode::Flight, &f);
            assert!((pose.height - (log.ship.altitude - level) as f32).abs() < 0.00001);
            assert!(rotation_distance(actual, pose.rotation) < 0.00001);
        }
    }
}

#[test]
fn usable_touchdown_must_also_leave_a_way_out() {
    let mut p = Position::anchor(3);
    p.altitude = 24.;
    p.pitch = 0.;
    let mut path = Approach {
        origin: p,
        level: 0.,
        tilt: Quat::IDENTITY,
        patch: Patch::build(|_, _| 0.),
        forest: default(),
        lift: 0.,
        jacks: jacks::fitted(p),
        variant: 0,
    };
    // A spreading crown overhangs the bow; its trunk misses the hull.
    path.forest
        .insert(Vec3::new(0., 0., -45.), 65., 10., 45., 0.4);
    for variant in 0..4 {
        path.variant = variant;
        assert!(!path.blocked(Phase::Down));
        assert!(path.blocked(Phase::Lift));
        assert_eq!(
            path.collision(Phase::Lift).unwrap().obstacle,
            Obstacle::Tree
        );
    }
}

#[test]
fn load_distribution_closes_both_moments_and_rejects_tipping() {
    assert!(reactions([Vec2::ZERO; 6]).is_none());
    assert!(reactions(FEET.map(|q| q + 100. * Vec2::X)).is_none());
    for i in 0..720 {
        let t = i as f32 * std::f32::consts::TAU / 720.;
        let points = FEET.map(|q| q + 3.3 * Vec2::new(t.cos(), t.sin()));
        let loads = reactions(points).unwrap();
        assert!((loads.into_iter().sum::<f32>() - 1.).abs() < 1e-5);
        let moment: Vec2 = loads.into_iter().zip(points).map(|(w, q)| q * w).sum();
        assert!(moment.length() < 0.00001);
    }
    for body in 0..5 {
        let loads = support_loads(Position::anchor(body));
        assert!(loads.into_iter().all(|v| v > 0.));
        assert!((loads.into_iter().sum::<f32>() - 1.).abs() < 1e-5);
    }
}

#[test]
fn residual_pitch_go_around_uses_exact_ascent_pose_and_sweeps_overhang() {
    let mut log = Journal::new(3);
    let mut p = log.ship;
    let level = height(3, p.up);
    p.altitude = level + 23.;
    p.pitch = 0.31;
    p.yaw = 0.6;
    let mut path = survey(p, 0);
    let course = Course::Ascent { from: p };
    let f = Flight {
        course: Some(course),
        ..default()
    };
    for i in 0..=120 {
        trajectory(course, &mut log, i as f64 / 120.);
        let t = 1. - (log.ship.altitude - p.altitude) / handling::HOVER_RISE;
        let pose = path.at(Phase::GoAround, t);
        let actual = scene::hull_rotation(log.ship, Mode::Flight, &f);
        let predicted = Quat::from_rotation_y(p.yaw) * pose.rotation;
        assert!(rotation_distance(predicted, actual) < 1e-5);
    }
    path.patch = Patch::build(|_, _| 0.);
    path.forest = default();
    assert!(!path.blocked(Phase::GoAround));
    path.forest
        .insert(Vec3::new(0., 0., -45.), 74., 12., 53., 0.3);
    assert!(path.blocked(Phase::GoAround));
}

#[test]
fn each_landing_leg_reports_its_own_offset_soil_contact() {
    let mut p = Position::anchor(3);
    p.altitude = 22.;
    p.pitch = 0.;
    for (i, foot) in FEET.into_iter().enumerate() {
        // Avoid all one-metre posts. The soil bump will engage the
        // shoe just before its permitted half-metre seating interval.
        let peak = foot.floor() + Vec2::splat(0.5);
        let path = Approach {
            origin: p,
            level: 0.,
            tilt: Quat::IDENTITY,
            patch: Patch::build(move |x, z| if Vec2::new(x, z) == peak { 0.51 } else { 0. }),
            forest: default(),
            lift: 0.,
            jacks: FEET.map(|q| jacks::Jack::build(q, 0.)),
            variant: i % 4,
        };
        for phase in [Phase::Down, Phase::Lift] {
            let impact = path.collision(phase).expect("unreported soil contact");
            assert_eq!(impact.part, Part::Leg(i));
            assert_eq!(impact.obstacle, Obstacle::Ground);
            assert!(
                impact
                    .warning()
                    .contains(["左前", "右前", "左中", "右中", "左后", "右后"][i])
            );
        }
    }
}

// Check the coarse rejection band on the steepest sampled metre at
// each authored site, including terrain unsuitable for touchdown.
// This measures a regression set, not a global bound on all geology.
#[test]
fn finest_posts_fit_the_relief_band_on_steep_landmark_slopes() {
    let mut worst = 0_f32;
    let mut sampled = 0;
    for body in 0..5 {
        for i in 0..sites::count(body) {
            let p = sites::orbit(body, i);
            let base = p.up * (p.radius() + height(body, p.up));
            let frame = p.frame();
            let sample = |q: Vec2| {
                let n = (base + frame * DVec3::new(q.x as f64, 0., q.y as f64)).normalize();
                ((n * (p.radius() + height(body, n)) - base).dot(p.up)) as f32
            };
            let mut steepest = -1_f32;
            let mut at = Vec2::ZERO;
            for x in -5..=5 {
                for z in -5..=5 {
                    let a = Vec2::new(x as f32 * 7., z as f32 * 7.);
                    let h = sample(a);
                    let slope =
                        Vec2::new(sample(a + Vec2::X) - h, sample(a + Vec2::Y) - h).length();
                    if slope > steepest {
                        steepest = slope;
                        at = a;
                    }
                }
            }
            for x in -2..=2 {
                for z in -2..=2 {
                    let q = at + Vec2::new(x as f32, z as f32);
                    let max = [Vec2::ZERO, Vec2::X, Vec2::Y, Vec2::ONE]
                        .into_iter()
                        .map(|k| sample(q + k))
                        .fold(f32::NEG_INFINITY, f32::max);
                    for u in 0..=4 {
                        for v in 0..=4 {
                            let error = sample(q + Vec2::new(u as f32, v as f32) * 0.25) - max;
                            assert!(
                                error <= detail::BAND,
                                "body {body} site {i} at {q:?} excess={error}"
                            );
                            worst = worst.max(error);
                            sampled += 1;
                        }
                    }
                }
            }
        }
    }
    eprintln!("fine posts={sampled} max positive residual={worst}m");
    assert!(sampled >= 18_750);
}
