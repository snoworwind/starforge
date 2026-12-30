//! Sample transitions at the animation tick, without a renderer.
use super::*;

#[test]
fn heel_strikes_hold_world_position_and_both_soles_clear_the_deck() {
    for speed in [1.35, 2.1, 2.5, 3.45, 6.2] {
        for hz in [30, 60, 144] {
            let dt = 1. / hz as f32;
            let delta = Vec3::NEG_Z * speed * dt;
            let mut motion = Motion::default();
            let mut last = motion.pose(0.);
            let mut contacts = [0, 0];
            for tick in 0..4 * hz {
                motion.advance(delta, 0., false, 0., dt);
                let pose = motion.pose(tick as f32 * dt);
                for (side, boot) in [8, 14].into_iter().enumerate() {
                    // Outermost points of the actual toe and heel tread.
                    for z in [-0.211, 0.107] {
                        let p = pose[boot].transform_point(Vec3::new(0., -BOOT_Y, z));
                        assert!(p.y > -1e-5, "buried boot {p} at {speed} m/s");
                    }
                    let t = (motion.phase + 0.5 * side as f32).fract();
                    if tick > 2 * hz && t < motion.stance() && t > delta.length() / motion.stride()
                    {
                        contacts[side] += 1;
                        let slip = pose[boot].translation + delta - last[boot].translation;
                        assert!(slip.length() < 1e-5, "{speed} m/s: {slip}");
                    }
                }
                if tick > 2 * hz {
                    if speed <= 2.1 {
                        assert!(pose[8].translation.y.min(pose[14].translation.y) < BOOT_Y + 1e-5);
                    }
                    for knee in [7, 13] {
                        assert!(last[knee].translation.distance(pose[knee].translation) < dt * 8.);
                    }
                }
                last = pose;
            }
            assert!(contacts.into_iter().all(|n| n > 3));
        }
    }
}

#[test]
fn a_reversal_keeps_the_boot_lanes_and_limits_hip_turn() {
    for hz in [30, 60, 144] {
        let dt = 1. / hz as f32;
        let mut motion = Motion::default();
        for axis in [Vec3::X, Vec3::NEG_X, Vec3::NEG_Z, Vec3::Z, Vec3::ZERO] {
            for _ in 0..hz / 2 {
                let last = motion.bearing;
                motion.advance(axis * (6.2 * dt), 0., false, 0., dt);
                assert!((motion.bearing - last).abs() < 7.01 * dt);
                let pose = motion.pose(0.);
                let right = Quat::from_rotation_y(motion.bearing) * Vec3::X;
                let separation = right.dot(pose[14].translation - pose[8].translation);
                assert!(separation > 0.2);
            }
        }
        assert!(motion.gait < 0.002 && motion.bearing.abs() < 0.015);
    }
}

#[test]
fn a_running_jump_keeps_its_lead_and_plants_before_recoil() {
    for (phase, lead, trailing, opposite) in [(0., 8, 14, 11), (0.5, 14, 8, 5)] {
        for hz in [30, 60, 144] {
            let dt = 1. / hz as f32;
            let mut motion = Motion {
                phase,
                gait: 1.,
                direction: Vec3::NEG_Z,
                pace: 6.2,
                coast: 6.2,
                run: 1.,
                ..default()
            };
            for i in 1..hz {
                let t = i as f32 * dt;
                let vy = 3.9 - 7.8 * t;
                motion.advance(Vec3::new(0., vy, -6.2) * dt, 0., true, 0., dt);
                motion.extend(3.9 * t * (1. - t), vy);
                let pose = motion.pose(t);
                assert_eq!(motion.phase, phase);
                if i == hz / 2 {
                    assert!(pose[lead].translation.y > pose[trailing].translation.y + 0.10);
                    assert!(pose[opposite].translation.z < -0.30);
                }
                if i == hz - 1 {
                    assert!(pose[lead].translation.y < BOOT_Y + 0.03);
                }
            }
            motion.advance(Vec3::NEG_Z * (6.2 * dt), 0., false, 0., dt);
            let pose = motion.pose(1.);
            assert!(motion.recoil > 0. && motion.recoil < 0.10);
            for i in [8, 14] {
                assert!((pose[i].translation.y - BOOT_Y).abs() < 1e-5);
            }
        }
    }
}

#[test]
fn cancelled_attachment_and_stowing_keep_both_wrists_continuous() {
    let dt = 1. / 120.;
    let mut motion = Motion::default();
    for duration in [31, 60] {
        let mut last = motion.pose(0.);
        for frame in 1..=duration + 60 {
            let progress = if frame <= duration {
                frame as f32 / 60.
            } else {
                0.
            };
            motion.prepare(progress, dt);
            let pose = motion.pose(0.);
            for wrist in [5, 11] {
                assert!(pose[wrist].translation.distance(last[wrist].translation) < 0.017);
                if progress == 1. {
                    let mounted = Motion::eva(0., 0., default()).pose(0.);
                    assert!(pose[wrist].translation.distance(mounted[wrist].translation) < 1e-5);
                }
            }
            last = pose;
        }
        assert_eq!(motion.gloves, 0.);
    }
}

#[test]
fn coasting_turn_does_not_manufacture_a_jet_impulse() {
    let mut response = FloatResponse::default();
    let dt = 1. / 60.;
    let mut v = Vec3::X * 8.;
    for _ in 0..180 {
        response.follow(v, 0., false, false, 0., dt);
    }
    for _ in 0..120 {
        v = Quat::from_rotation_y(-3. * dt) * v;
        response.follow(v, 3. * dt, false, false, 0., dt);
        assert!(response.drift.distance(response.trail) < 0.0001);
    }
}

#[test]
fn braking_opens_the_elbows_then_recovery_tucks_legs_in() {
    for hz in [10, 30, 60, 144] {
        let mut response = FloatResponse::default();
        let dt = 1. / hz as f32;
        let pose = |r| Motion::eva(1., 0., r).pose(1.);
        let drift = pose(response);
        for _ in 0..hz {
            response.follow(Vec3::ZERO, 0., true, false, 0., dt);
        }
        let brake = pose(response);
        for _ in 0..hz {
            response.follow(Vec3::ZERO, 0., false, true, 850., dt);
        }
        let reel = pose(response);
        for side in [0, 6] {
            assert!(
                brake[4 + side].translation.x.abs() > drift[4 + side].translation.x.abs() + 0.01
            );
            assert!(
                brake[5 + side]
                    .translation
                    .distance(drift[5 + side].translation)
                    > 0.04
            );
            assert!(
                brake[8 + side].translation.x.abs() > reel[8 + side].translation.x.abs() + 0.05
            );
        }
        assert_eq!(drift[0].translation, reel[0].translation);
    }
}

#[test]
fn combined_braking_turn_and_reel_load_keep_the_visor_inside_the_collar_limit() {
    let mut response = FloatResponse::default();
    for frame in 0..720 {
        let time = frame as f32 / 60.;
        let turn = if frame % 120 < 60 { 1. } else { -1. };
        let direction = Vec3::new((time * 2.).sin(), -0.8, (time * 2.).cos());
        response.follow(
            direction.normalize() * 12.,
            turn / 15.,
            frame % 96 < 72,
            frame > 90,
            1800.,
            1. / 60.,
        );
        let free = (time * 2.).min(1.);
        let pose = Motion::eva(free, turn, response).pose(time);
        let visor = pose[2];
        assert!(visor.translation.xz().length() < 0.022);
        assert!((visor.rotation * Vec3::Y).y > 0.21_f32.cos() - 1e-5);
        for wrist in [5, 11] {
            assert!(pose[wrist].translation.y > 1.034);
        }
    }
}

#[test]
fn sloping_support_aligns_the_whole_tread_and_preserves_horizontal_phase() {
    let dt = 1. / 120.;
    for slope in [
        Vec2::new(0., -0.4),
        Vec2::new(0., 0.4),
        Vec2::new(0.31, -0.28),
        Vec2::new(0., -1.24),
        Vec2::new(1.24, 0.),
    ] {
        for axis in [Vec3::NEG_Z, Vec3::Z, Vec3::X] {
            let grade = slope.dot(axis.xz());
            let climb = grade.abs().min(1.);
            for speed in [2.1, 6.2] {
                let delta = axis.with_y(grade) * (speed * dt);
                let mut motion = Motion { slope, ..default() };
                let cycle = speed * dt / stride(speed, climb);
                let mut last = motion.pose(0.);
                let mut contacts = [0, 0];
                for tick in 0..360 {
                    let phase = motion.phase;
                    motion.advance(delta, 0., false, climb, dt);
                    assert!((motion.phase - (phase + cycle).fract()).abs() < 1e-5);
                    let pose = motion.pose(tick as f32 * dt);
                    for (side, ankle) in [8, 14].into_iter().enumerate() {
                        let t = (motion.phase + 0.5 * side as f32).fract();
                        for x in [-0.076, 0.076] {
                            for z in [-0.211, 0.107] {
                                let p = pose[ankle].transform_point(Vec3::new(x, -BOOT_Y, z));
                                let gap = p.y - slope.dot(p.xz());
                                assert!(gap > -1e-5, "buried tread {p}, slope {slope}");
                                if t < motion.stance() {
                                    assert!(gap < 1e-5, "floating tread {p}, slope {slope}");
                                }
                            }
                        }
                        if tick > 240 && t < motion.stance() && t > cycle + 1e-5 {
                            contacts[side] += 1;
                            let slip = pose[ankle].translation + delta - last[ankle].translation;
                            assert!(slip.length() < 1e-5, "slide {slip}, slope {slope}");
                        }
                    }
                    last = pose;
                }
                assert!(contacts.into_iter().all(|n| n > 3));
            }
        }
    }
}

#[test]
fn uphill_knee_guard_stays_clear_and_the_low_leg_stays_connected() {
    let rest = bind();
    for angle in [-0.4_f32, 0., 0.4] {
        let slope = 1.24 * Vec2::new(angle.sin(), -angle.cos());
        for speed in [0., 2.1, 6.2] {
            let mut motion = Motion { slope, ..default() };
            for i in 0..240 {
                motion.advance(Vec3::NEG_Z * (speed / 60.), 0., false, 1., 1. / 60.);
                let pose = motion.pose(i as f32 / 60.);
                assert!(pose[0].translation.y > 0.70);
                for leg in [6, 12] {
                    let knee = pose[leg + 1];
                    let cap = knee.transform_point(Vec3::new(0., 0., -0.096));
                    assert!(cap.y > slope.dot(cap.xz()), "knee {cap}, slope {slope}");
                    for j in [leg, leg + 1] {
                        let tip = pose[j].transform_point(rest[j + 1] - rest[j]);
                        assert!(tip.distance(pose[j + 1].translation) < 0.0001);
                    }
                }
            }
        }
    }
}
