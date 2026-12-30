use super::*;

#[test]
fn buried_stationary_box_and_grazing_sidewall_are_solid() {
    let tri = [Vec3::ZERO, Vec3::Z * 2., Vec3::X * 2.];
    let half = Vec3::splat(0.25);
    let hit = |at, delta| sweep(tri.map(|p| p - at), half, delta, Some(Vec3::Y));
    assert_eq!(hit(Vec3::new(0.5, -80., 0.5), Vec3::ZERO), Some(0.));
    assert_eq!(hit(Vec3::new(0.5, 0.251, 0.5), Vec3::ZERO), None);
    assert_eq!(hit(Vec3::new(-3., -18., 0.5), Vec3::X * 5.), Some(0.55));
    assert!(hit(Vec3::new(1.5, -5., 1.5), Vec3::ZERO).is_none());
    assert!(hit(Vec3::new(-1., 0.25, 0.), Vec3::X * 2.).is_some());
}

#[test]
fn outboard_ridge_between_six_metre_checkpoints_blocks_the_leg() {
    let shape = Column {
        center: Vec3::new(19., 0., 0.),
        half: Vec3::new(1., 0.7, 1.5),
    };
    for z in [3., 51., 105., 183., 213.] {
        let patch = Patch::corridor(216., move |x, v| if x == 19. && v == z { 1. } else { -5. });
        let check = |start, delta| {
            patch.intersects(shape, Quat::IDENTITY, Vec3::Z * start, Vec3::Z * delta, 0.)
        };
        for k in 0..=36 {
            assert!(!check(k as f32 * 6., 0.));
        }
        assert!(check(0., 216.));
        assert!(check(216., -216.));
    }
}

#[test]
fn strip_contains_all_extreme_airframe_rotations_and_track_lengths() {
    for body in 0..5 {
        let mut start = Position::anchor(body);
        start.altitude = 39_999.;
        for distance in [18., 36., 60., 96., 144., 216.] {
            for i in 0..12 {
                let angle = i as f64 * std::f64::consts::TAU / 12.;
                start.pitch = [-1.54, 0., 1.52][i % 3];
                let offset = DVec3::new(angle.sin(), 0., angle.cos()) * distance;
                let path = Track::build(start, offset);
                let mut end = start;
                end.advance(offset * (1. + start.altitude / start.radius()));
                let frame =
                    start.frame() * bevy::math::DMat3::from_rotation_y(offset.x.atan2(offset.z));
                let displacement = frame.transpose() * (end.world() - start.world());
                let err = displacement.distance(path.delta.as_dvec3());
                assert!(err < 0.00002, "body={body} distance={distance} err={err}");
                assert!(path.pad < 0.013);
                for col in columns(i % 4).chain(jacks::airborne()) {
                    let bound = (path.rotation * col.center).abs()
                        + col.span(path.rotation, MARGIN + path.pad);
                    assert!(bound.x < 56. && bound.z < 56.);
                }
            }
        }
    }
}

#[test]
fn lateral_contact_respects_hull_heading_and_vertical_clearance() {
    let shape = Column {
        center: Vec3::new(20., 0., 0.),
        half: Vec3::new(2., 1., 2.),
    };
    let patch = Patch::corridor(144., |x, z| if x == 20. && z == 60. { 1. } else { -12. });
    let check = |yaw, h| {
        patch.intersects(
            shape,
            Quat::from_rotation_y(yaw),
            Vec3::Y * h,
            Vec3::Z * 144.,
            0.,
        )
    };
    assert!(check(0., 1.99));
    assert!(!check(0., 2.01));
    assert!(!check(std::f32::consts::PI, 0.));
}

// Queries the unmodified geology in the exact transported frame at each
// location. No cached height post or swept-box code is shared with the
// witness. Set SOL_LEGS to the number of routes per planetary landmark.
#[test]
#[ignore = "cross-check lateral swept hulls against original spherical terrain"]
fn audit_spherical_traverses() {
    let count = std::env::var("SOL_LEGS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(2);
    let mut accepted = 0;
    let mut attempted = 0;
    let mut probes = 0_u64;
    let mut worst = f64::INFINITY;
    let mut missed = 0;
    let start = std::time::Instant::now();
    for k in 0..count {
        for body in 0..5 {
            for i in 0..sites::count(body) {
                let mut p = sites::orbit(body, i);
                let phase = (k * 31 + i + body * 7) as f64 * 2.399963229728653;
                let distance = [18., 36., 60., 96., 144., 216.][(k + 3 * i + body) % 6];
                let bearing = phase * 0.73;
                let offset = DVec3::new(bearing.cos(), 0., bearing.sin()) * distance;
                p.pitch = [0., 0.14, -0.24, 0.39, -0.57][(k + i) % 5];
                p.yaw = phase.rem_euclid(std::f64::consts::TAU) as f32;
                let rot = Quat::from_rotation_y(p.yaw) * Quat::from_rotation_x(p.pitch);
                let variant = (body + i + k) % 4;
                let parts = shell::leaves(variant)
                    .chain(jacks::airborne())
                    .collect::<Vec<_>>();
                let drop = parts
                    .iter()
                    .map(|c| c.span(rot, 0.).y - (rot * c.center).y)
                    .fold(0., f32::max);
                p.altitude = height(body, p.up)
                    + TRANSFER_CLEARANCE
                    + f64::from(drop)
                    + [-1.5, 0., 0.5, 2., 5., 12., 30.][(i + k * 3) % 7];
                attempted += 1;
                if Track::build(p, offset).blocked(variant) {
                    continue;
                }
                accepted += 1;
                let path = offset * (1. + p.altitude / p.radius());
                let samples = (distance / 4.).ceil() as usize;
                let mut gap = f64::INFINITY;
                for j in 0..=samples {
                    let mut at = p;
                    at.advance(path * (j as f64 / samples as f64));
                    let origin = at.world();
                    let basis = at.frame();
                    for c in &parts {
                        let under = c.center - Vec3::Y * c.half.y;
                        for x in [-1., 0., 1.] {
                            for z in [-1., 0., 1.] {
                                let probe = origin
                                    + basis
                                        * (rot
                                            * (under + Vec3::new(c.half.x * x, 0., c.half.z * z)))
                                        .as_dvec3();
                                let h = probe.length()
                                    - at.radius()
                                    - height(body, probe.normalize())
                                    - TRANSFER_CLEARANCE;
                                gap = gap.min(h);
                                probes += 1;
                            }
                        }
                    }
                }
                if gap < 0. {
                    eprintln!("negative gap {gap:.4} body={body} site={i} k={k} variant={variant}");
                    missed += 1;
                }
                worst = worst.min(gap);
            }
        }
        eprintln!(
            "k={k} attempted={attempted} accepted={accepted} missed={missed} probes={probes} worst={worst:.4} time={:.2}",
            start.elapsed().as_secs_f64()
        );
    }
    assert!(accepted > 0 && accepted < attempted);
    assert_eq!(missed, 0);
}

#[test]
fn great_circle_leg_catches_a_short_crest_between_all_guidance_checkpoints() {
    let mut start = Position::anchor(3);
    start.altitude = 64.;
    start.pitch = 0.;
    start.yaw = 0.;
    let mut path = Track::build(start, DVec3::Z * 216.);
    // Only the front starboard shoe reaches this crest. Place it on
    // the seam of two old facets, three metres past a guidance check.
    let crest = Vec2::new(4.75, 89.125);
    for (peak, strike) in [(-10.45, true), (-10.57, false)] {
        path.strip = Patch::corridor(217., move |x, z| {
            let offset = Vec2::new(x, z) - crest;
            (-11.3 + 0.03 * offset.x).max(peak - 5. * offset.length())
        });
        let pose = |distance: f64| {
            let mut at = start;
            at.advance(DVec3::Z * distance * (1. + start.altitude / start.radius()));
            let rotation = Quat::from_mat3(&(start.frame().transpose() * at.frame()).as_mat3());
            (start.offset(at.world()).as_vec3(), rotation)
        };
        let at = |distance| {
            let (origin, rot) = pose(distance);
            shell::airborne(0, |col| {
                path.strip.intersects(col, rot, origin, Vec3::ZERO, MARGIN)
            })
        };
        for k in 0..=36 {
            assert!(!at(6. * k as f64), "checkpoint {k}");
        }
        assert_eq!(at(111.), strike);
        assert_eq!(path.blocked(0), strike);
    }
}
