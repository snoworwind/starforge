use super::*;

#[test]
fn one_outboard_shoe_can_clip_a_ridge_before_any_hull_contact() {
    let shoe = Jack::build(FEET[4], -2.6).shoe;
    let q = Vec2::new(-11., 21.);
    let patch = Patch::build(move |x, z| if q == Vec2::new(x, z) { 2.8 } else { 0. });
    let rotation = Quat::IDENTITY;
    assert!(patch.crosses(shoe, rotation, 24., 14., 0.035));
    assert!(!patch.crosses(shoe, rotation, 24., 16., 0.035));
    for variant in 0..4 {
        assert!(columns(variant).all(|c| !patch.crosses(c, rotation, 24., 14., 0.035)));
    }
}

#[test]
fn angled_braces_extend_toward_the_keel() {
    for q in FEET {
        let jack = Jack::build(q, MAX_STROKE);
        assert!(jack.brace.center.x.abs() < jack.shoe.center.x.abs());
        assert!(jack.brace.center.y - jack.brace.half.y > jack.shoe.center.y - jack.shoe.half.y);
        let x = (q.x - 2. * q.x.signum()).round();
        let z = (q.y - 2.).round();
        let patch = Patch::build(move |a, b| if a == x && b == z { 4. } else { -4. });
        assert!(patch.crosses(jack.brace, Quat::IDENTITY, 17., ships::GROUND_CLEARANCE, 0.));
        assert!(!patch.crosses(jack.shoe, Quat::IDENTITY, 17., ships::GROUND_CLEARANCE, 0.));
    }
}

#[test]
fn final_half_metre_has_no_scrub_even_with_pitch_input() {
    for body in 0..5 {
        let mut p = Position::anchor(body);
        let level = height(body, p.up);
        p.altitude = level + f64::from(SETTLE);
        p.pitch = -0.83;
        let path = Approach {
            origin: p,
            level,
            tilt: stance(p),
            patch: Patch::survey(p, level),
            forest: default(),
            lift: 0.,
            jacks: fitted(p),
            variant: 0,
        };
        let end = path.pose(1.);
        for i in 0..=40 {
            let pose = path.pose(i as f64 / 40.);
            for leg in path.jacks {
                let foot = leg.shoe.center - Vec3::Y * leg.shoe.half.y;
                assert!((pose.rotation * foot - end.rotation * foot).length() < 0.00003);
                assert!(pose.height >= end.height - 0.0001);
            }
        }
    }
}

// Independent witness: raster the actual octagonal contact area at a
// finer pitch than the support solver. The dynamic check reconstructs
// the shoe height from the rendering deploy curve and the pilot's pitch.
#[test]
#[ignore = "detailed pressure-pad touchdown survey"]
fn audit_swept_tread_clearance() {
    let count = std::env::var("SOL_JACKS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(3);
    let mut attempts = 0;
    let mut allowed = 0;
    let mut missed = 0;
    let mut penetrations = 0;
    let mut worst = f64::INFINITY;
    let mut sampled = 0_u64;
    let mut raster = Vec::new();
    for block in -2_i32..=2 {
        let (w, bevel) = if block.abs() == 2 {
            (0.873, 0.92)
        } else {
            (1.073, 0.26)
        };
        for row in -3_i32..=3 {
            let z = row as f32 * 0.2885 / 3.;
            let side = w - (z.abs() - 0.2885 * (1. - bevel)).max(0.);
            for col in -10_i32..=10 {
                raster.push(Vec3::new(
                    col as f32 * side / 10.,
                    0.,
                    z + block as f32 * 0.617,
                ));
            }
        }
    }
    for k in 0..count {
        for body in 0..5 {
            for site in 0..sites::count(body) {
                attempts += 1;
                let mut p = sites::orbit(body, site);
                let phase = (k * 31 + site) as f64 * 2.399963229728653;
                p.altitude = 0.;
                p.advance(DVec3::new(phase.cos(), 0., phase.sin()) * 18. * (k % 19) as f64);
                p.yaw = phase.rem_euclid(std::f64::consts::TAU) as f32;
                p.pitch = [0., -0.18, 0.27, -0.48, 0.53][(site + k) % 5];
                let level = height(body, p.up);
                p.altitude = level + [16., 25., 43., 71., 113.][(site + k * 3) % 5];
                if is_water(p) || approach_hazard(p, (site + k) % 4).is_some() {
                    continue;
                }
                allowed += 1;
                let tilt = stance(p);
                let shift = footing(p);
                let basis = p.frame() * bevy::math::DMat3::from_rotation_y(f64::from(p.yaw));
                for j in 0..=24 {
                    let pos = handling::descend_over(p, j as f64 / 24., level);
                    let agl = pos.altitude - level;
                    let final_pose = j == 24;
                    if agl > 72. || (!final_pose && agl <= f64::from(SETTLE)) {
                        continue;
                    }
                    let rot = Quat::from_rotation_x(pos.pitch).slerp(tilt, tilt_weight(agl as f32));
                    let e = scene::gear_extension(agl);
                    let deployed = 0.08 + 0.92 * e * e * (3. - 2. * e);
                    let origin = pos.world();
                    for (i, q) in FEET.iter().enumerate() {
                        let sole = (-ships::GROUND_CLEARANCE + shift[i]) * deployed
                            - 5.96 * (1. - deployed);
                        let foot = Vec3::new(q.x, sole, q.y);
                        let mut closest = f64::INFINITY;
                        let mut witness = |v: Vec3| {
                            let point = origin + basis * (rot * (foot + v)).as_dvec3();
                            let gap =
                                point.length() - pos.radius() - height(body, point.normalize());
                            closest = closest.min(gap);
                            sampled += 1;
                        };
                        if final_pose {
                            raster.iter().copied().for_each(&mut witness);
                        } else {
                            tread_points().for_each(&mut witness);
                        }
                        if closest < -0.005 {
                            if final_pose {
                                penetrations += 1;
                            } else {
                                missed += 1;
                            }
                            if closest < worst {
                                eprintln!(
                                    "gap={closest:.6} k={k} body={body} site={site} leg={i} sample={j}"
                                );
                            }
                        }
                        worst = worst.min(closest);
                    }
                }
            }
        }
        eprintln!(
            "sample={k} attempts={attempts} allowed={allowed} probes={sampled} premature={missed} deep_contact={penetrations} worst={worst:.6}"
        );
    }
    assert!(allowed > 0);
    assert_eq!(missed, 0);
    assert_eq!(penetrations, 0);
}

#[test]
fn final_abort_keeps_slope_pose_and_raises_all_six_soles_before_leveling() {
    use crate::voyage::tests::{input, log, simulation};
    for body in 0..5 {
        let mut app = simulation();
        let mut p = Position::anchor(body);
        let level = height(p.body, p.up);
        p.altitude = level + f64::from(ships::GROUND_CLEARANCE) + 0.1;
        p.pitch = 0.;
        app.world_mut().resource_mut::<Passport>().log.ship = p;
        use crate::voyage::dynamics;
        app.world_mut().resource_scope(|world, mut f: Mut<Flight>| {
            let log = &mut world.resource_mut::<Passport>().log;
            dynamics::command(log, &mut f, dynamics::site(p, true));
            log.sim.warp = 0;
            f.auto_vertical = true;
        });
        let phase = |app: &App| {
            scene::hull_rotation(
                log(app).ship,
                Mode::Flight,
                app.world().resource::<Flight>(),
            )
        };
        let before = phase(&app);
        let feet = footing(p);
        input(&mut app, Some(KeyCode::KeyX), 1);
        assert_eq!(log(&app).ship.world(), p.world());
        assert_eq!(before, phase(&app));
        assert!(app.world().resource::<Flight>().auto_vertical);
        assert_eq!(log(&app).sim.stage, dynamics::Stage::Atmosphere);
        let mut previous = p.altitude;
        for _ in 0..320 {
            // Wait for settling, not the first zero velocity above target.
            if (previous - p.altitude - 80.).abs() < 0.2
                && app.world().resource::<Flight>().velocity.length() < 0.2
            {
                break;
            }
            input(&mut app, None, 1);
            let ship = log(&app).ship;
            let drift = ship.up.distance(p.up) * p.radius();
            assert!(
                drift < 0.2,
                "body={body} drift={drift} rise={}",
                ship.altitude - p.altitude
            );
            // Tiny settling reversals are possible with finite thrust.
            assert!((-0.12..2.0).contains(&(ship.altitude - previous)));
            previous = ship.altitude;
            if ship.altitude - level > 26. {
                continue;
            }
            let rot = phase(&app);
            // The bow and tail must not dip as the slope blend unlocks.
            for col in columns(0).filter(|c| c.center.z.abs() >= 28.) {
                for dx in [-col.half.x, col.half.x] {
                    for dz in [-col.half.z, col.half.z] {
                        let local = col.center + Vec3::new(dx, -col.half.y, dz);
                        let at = ship.world() + ship.frame() * (rot * local).as_dvec3();
                        assert!(
                            at.length() - p.radius() > height(body, at.normalize()),
                            "body={body} {local:?}"
                        );
                    }
                }
            }
            if ship.altitude - level <= f64::from(SETTLE) {
                assert!((rot * Vec3::Z - before * Vec3::Z).length() < 1e-5);
            }
            for (i, q) in FEET.into_iter().enumerate() {
                let foot = Vec3::new(q.x, feet[i] - ships::GROUND_CLEARANCE, q.y);
                for point in tread_points().step_by(8) {
                    let at = ship.world() + ship.frame() * (rot * (foot + point)).as_dvec3();
                    assert!(
                        at.length() - p.radius() - height(body, at.normalize()) > 0.,
                        "body={body} leg={i}"
                    );
                }
            }
        }
        assert!(app.world().resource::<Flight>().course.is_none());
        assert!(
            (log(&app).ship.altitude - p.altitude - 80.).abs() < 0.5,
            "body={body} rise={}",
            log(&app).ship.altitude - p.altitude
        );
        assert!(log(&app).ship.pitch.abs() < 0.001);
    }
}

#[test]
fn raised_ridge_under_the_starboard_car_is_a_separate_contact() {
    let mut p = Position::anchor(4);
    p.pitch = 0.;
    p.altitude = 27.;
    for variant in 0..4 {
        let mut path = Approach {
            origin: p,
            level: 0.,
            tilt: Quat::IDENTITY,
            patch: Patch::build(|x, z| if x == 12. && z == -12. { 1.23 } else { -1. }),
            forest: default(),
            jacks: FEET.map(|q| Jack::build(q, 0.)),
            lift: 0.,
            variant,
        };
        let hit = path.collision(Phase::Down).unwrap();
        assert_eq!(hit.part, Part::Lift);
        assert_eq!(hit.obstacle, Obstacle::Ground);
        assert!(hit.warning().contains("升降台"));
        path.lift = 1.25;
        assert!(!path.blocked(Phase::Down));
        assert!(!path.blocked(Phase::Lift));
    }
}

#[test]
fn fine_strut_map_respects_retraction_and_the_coarse_test_at_every_stroke() {
    let bytes = include_bytes!("../strut.bin");
    assert_eq!(bytes.len() % STRUT_RECORD, 0);
    for q in FEET {
        let mut previous = vec![f32::NEG_INFINITY; bytes.len() / STRUT_RECORD];
        for step in -32..=32 {
            let jack = Jack::build(q, step as f32 * MAX_STROKE / 32.);
            for (i, (col, stop)) in jack.sections().enumerate() {
                let parent = if stop == SETTLE {
                    jack.shoe
                } else {
                    jack.brace
                };
                assert!(
                    ((col.center - parent.center).abs() + col.half)
                        .cmple(parent.half + Vec3::splat(0.00001))
                        .all(),
                    "{q} {step} {col:?}"
                );
                let bottom = col.center.y - col.half.y;
                assert!(bottom + 0.00001 >= previous[i], "handoff {step} {col:?}");
                previous[i] = bottom;
            }
        }
    }
}

#[test]
fn the_open_corner_under_a_brace_clears_a_spur_but_the_pad_cannot() {
    for q in FEET {
        let jack = Jack::build(q, 0.);
        let hit = |xz: Vec2| {
            let p = Vec3::new(xz.x, -9.58, xz.y);
            let touch = |c: Column| ((p - c.center).abs().cmple(c.half)).all();
            assert!(touch(jack.brace) || touch(jack.shoe));
            jack.contact(|c, _| touch(c).then_some(())).is_some()
        };
        assert!(!hit(q + Vec2::new(-q.x.signum() * 1.85, 1.94)));
        assert!(hit(q + Vec2::new(0.8, 0.02)));
    }
}

#[test]
fn overhead_passes_skip_disjoint_struts_and_stop_at_zero_clearance() {
    let mut counts = [0; 2];
    let clear = walk(|_, leaf| {
        counts[leaf as usize] += 1;
        None
    });
    assert!(clear.is_none());
    assert_eq!(counts, [12, 3]);
    let mut visited = 0;
    assert!(
        walk(|_, _| {
            visited += 1;
            Some(())
        })
        .is_some()
    );
    assert_eq!(visited, 2);
}
