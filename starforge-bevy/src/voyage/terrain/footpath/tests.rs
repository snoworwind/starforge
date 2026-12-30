use super::*;

fn empty() -> Field {
    let mut origin = Position::anchor(3);
    origin.altitude = height(origin.body, origin.up);
    Field::empty(origin)
}

fn ledge(h: f32) -> Field {
    let mut field = empty();
    let [a, b, c, d] = [(0., -3.), (1., -3.), (0., 3.), (1., 3.)].map(|(x, z)| Vec3::new(x, h, z));
    field.add(Face::new([a, b, c]));
    field.add(Face::new([c, b, d]));
    field
}

#[test]
fn uphill_contact_and_corner_cover_both_windings_and_vertical_edges() {
    let a = Vec3::new(-4., -2., -4.);
    let b = Vec3::new(4., 2., -4.);
    let c = Vec3::new(0., 0., 4.);
    for tri in [[a, b, c], [b, a, c]] {
        let face = Face::new(tri);
        let hit = face.highest(Vec2::ZERO, 0.2).unwrap();
        assert!((hit.point.y - 0.1).abs() < 1e-6);
        assert!(hit.normal.distance(-Vec2::X) < 1e-5);
        let center = c.xz() + Vec2::Y * 0.05;
        let corner = face.highest(center, 0.1).unwrap().point;
        assert!((corner.xz().distance(center) - 0.1).abs() < 0.00001);
        assert!(corner.y > 0. && corner.z > 3.95);
        assert!(face.highest(c.xz() + Vec2::Y * 0.11, 0.1).is_none());
    }
    let vertical = Face::new([Vec3::ZERO, Vec3::Y * 1.7, Vec3::Z]);
    assert!((vertical.highest(Vec2::new(0.1, 0.), BOOT).unwrap().point.y - 1.7).abs() < 1e-6);
}

#[test]
fn a_low_step_can_be_walked_and_a_high_step_can_be_jumped() {
    let from = -Vec3::X * 0.6;
    let step = Vec2::X * 2.2;
    let low = ledge(0.21);
    let high = ledge(0.51);
    assert!(low.route(from, step, false, 0.).distance(step) < 1e-5);
    assert!((high.route(from, step, false, 0.).x - (0.6 - BOOT)).abs() < 0.00025);
    assert!(
        high.route(from + Vec3::Y * 0.72, step, true, -0.1)
            .distance(step)
            < 1e-5
    );
    let mut p = low.origin;
    p.advance(DVec3::X * 0.3);
    let path = Footpath(Some(low));
    assert!((path.rise(p) - 0.21).abs() < 0.0001);
}

#[test]
fn trunks_are_solid_but_allow_tangential_slide_and_escape() {
    let mut field = empty();
    field.trunks.push(Trunk {
        a: -Vec3::Y,
        b: 5. * Vec3::Y,
        radius: 0.46,
    });
    let centre = -Vec3::X * 2.;
    let stride = field.route(centre, Vec2::X * 4., false, 0.);
    assert!((stride.x - 1.2).abs() < 0.0003, "{stride:?}");
    let out = field.route(Vec3::X * 0.1, Vec2::X, false, 0.);
    assert!((out.x - 1.).abs() < 1e-5);
    let around = field.route(centre, Vec2::new(4., 1.), false, 0.);
    assert!(around.y > 1. && around.x > 1.25, "{around:?}");
    assert!(field.route(centre + Vec3::Y * 2., Vec2::X * 4., true, 0.).x < 1.21);
    assert!(field.route(centre + Vec3::Y * 6., Vec2::X * 4., true, 0.).x > 3.99);
}

#[test]
fn face_cast_is_stable_over_a_wide_range_of_frame_times() {
    let field = ledge(2.1);
    for hz in [10, 15, 30, 60, 120, 144, 240] {
        let mut at = Vec3::new(-2., 0., -1.);
        for _ in 0..hz {
            let d = field.route(at, Vec2::new(5., 1.) / hz as f32, false, 0.);
            at += Vec3::new(d.x, 0., d.y);
        }
        assert!((at.x + SHOULDER).abs() < 0.0003, "hz {hz} pos {at:?}");
        assert!(at.z.abs() < 0.001, "hz {hz} pos {at:?}");
    }
}

#[test]
fn camera_obeys_rock_and_tree_clearance_even_when_walker_is_stationary() {
    let field = ledge(2.3);
    let mut p = field.origin;
    p.advance(-DVec3::X * 2.);
    let mut path = Footpath(Some(field));
    let rock = path.camera(p, 1.66, Vec3::X * 4.);
    assert!((0.40..0.48).contains(&rock));
    assert_eq!(path.camera(p, 3., Vec3::X * 4.), 1.);
    path.0.as_mut().unwrap().trunks.push(Trunk {
        a: Vec3::NEG_X,
        b: Vec3::new(-1., 7., 0.),
        radius: 0.2,
    });
    let tree = path.camera(p, 3., Vec3::X * 4.);
    assert!((0.10..0.20).contains(&tree));
}

#[test]
fn survey_bins_do_not_miss_real_faces() {
    let mut selected = 0;
    let mut tested = 0;
    for p in [
        Position::anchor(1),
        Position::anchor(3),
        sites::orbit(2, sites::CORSICA),
        Position::anchor(4),
    ] {
        let mut p = p;
        p.altitude = height(p.body, p.up);
        let field = Field::build(p);
        for face in field.faces.iter().step_by(17) {
            let q = face.v[0].xz();
            if q.length() > ROAM {
                continue;
            }
            let full = field
                .faces
                .iter()
                .filter_map(|f| f.highest(q, BOOT))
                .map(|c| c.point.y)
                .fold(f32::NEG_INFINITY, f32::max);
            assert_eq!(
                field.contact(q, BOOT, f32::NEG_INFINITY).unwrap().point.y,
                full
            );
            tested += 1;
        }
        selected += field.faces.len();
    }
    assert!(selected > 0 && tested > 5);
}

#[test]
fn rock_support_survives_recentring_the_survey_during_a_stride() {
    let mut contacts = 0;
    let mut worst = 0_f32;
    for mut origin in [
        Position::anchor(1),
        Position::anchor(3),
        sites::orbit(2, sites::CORSICA),
        Position::anchor(4),
    ] {
        origin.altitude = height(origin.body, origin.up);
        let mut next = origin;
        next.advance(DVec3::new(10., 0., 8.));
        next.altitude = height(next.body, next.up);
        let a = Footpath(Some(Field::build(origin)));
        let b = Footpath(Some(Field::build(next)));
        for face in a.0.as_ref().unwrap().faces.iter().step_by(11) {
            let q = (face.v[0] + face.v[1] + face.v[2]) / 3.;
            if q.xz().length() > ROAM {
                continue;
            }
            let mut sample = origin;
            sample.advance(q.with_y(0.).as_dvec3());
            sample.altitude = height(sample.body, sample.up);
            if b.0.as_ref().unwrap().local(sample).length() > ROAM {
                continue;
            }
            let h = a.rise(sample);
            if h > 0.01 {
                contacts += 1;
                worst = worst.max((h - b.rise(sample)).abs());
            }
        }
    }
    assert!(
        contacts > 0 && worst < 0.003,
        "{contacts} supports, max change {worst} m"
    );
}

#[test]
fn round_boot_height_bounds_an_independent_triangle_raster() {
    let mut seed = 7001u32;
    let mut sample = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        seed as f32 / u32::MAX as f32
    };
    let mut hits = 0;
    for _ in 0..768 {
        let tri = std::array::from_fn(|_| {
            Vec3::new(sample() * 3. - 1.5, sample() * 2., sample() * 3. - 1.5)
        });
        let q = Vec2::new(sample(), sample()) * 2. - Vec2::ONE;
        let face = Face::new(tri);
        let predicted = face.highest(q, BOOT);
        if let Some(c) = predicted {
            assert!(q.distance(c.point.xz()) < BOOT + 0.0001);
            assert!(c.point.y <= face.crest + 0.0001);
        }
        for i in 0..=32 {
            for j in 0..=32 - i {
                let [a, b, c] = tri;
                let p = a + ((b - a) * i as f32 + (c - a) * j as f32) / 32.;
                if p.xz().distance(q) < BOOT - 0.00001 {
                    hits += 1;
                    assert!(predicted.unwrap().point.y + 0.0001 >= p.y);
                }
            }
        }
    }
    assert!(hits > 3000);
}

#[test]
fn boot_reaches_a_lip_before_its_centre_and_the_highest_surface_wins() {
    let mut f = ledge(0.23);
    for tri in ledge(0.10).faces {
        f.add(tri);
    }
    let before = Vec2::new(-BOOT - 0.0005, 0.1);
    assert!(f.contact(before, BOOT, 0.).is_none());
    let hit = f.contact(before + Vec2::X * 0.001, BOOT, 0.).unwrap();
    assert!((hit.point.y - 0.23).abs() < 1e-6);
}

#[test]
fn a_low_branch_does_not_block_walkers_above_it() {
    let branch = Trunk {
        a: Vec3::new(0., -0.6, 0.),
        b: Vec3::new(1.4, 2., 0.),
        radius: 0.18,
    };
    assert!(
        branch
            .clearance(Vec2::new(1.1, 0.), 0., HEAD, SHOULDER)
            .unwrap()
            .0
            < 0.
    );
    assert!(
        branch
            .clearance(Vec2::new(1.1, 0.), 2.3, HEAD, SHOULDER)
            .is_none()
    );
}

#[test]
fn terrain_slide_does_not_push_the_shoulders_inside_a_trunk() {
    let mut f = empty();
    let origin = f.origin;
    f.trunks.push(Trunk {
        a: Vec3::ZERO,
        b: Vec3::Y * 3.5,
        radius: 0.31,
    });
    let path = Footpath(Some(f));
    let mut inside = origin;
    inside.advance(DVec3::X * 0.63);
    let mut outside = origin;
    outside.advance(DVec3::X * 0.68);
    assert!(path.enters_wood(outside, inside, 0.));
    assert!(!path.enters_wood(inside, outside, 0.));
    assert!(!path.enters_wood(origin, inside, 0.));
    assert!(!path.enters_wood(outside, inside, 4.));
}

#[test]
fn a_bent_upper_trunk_stops_both_a_stationary_jump_and_a_camera_boom() {
    let mut f = empty();
    let p = f.origin;
    f.trunks.push(Trunk {
        a: Vec3::new(-1.4, 1., 0.),
        b: Vec3::new(0., 4., 0.),
        radius: 0.16,
    });
    let path = Footpath(Some(f));
    let stop = path.ascent(p, 0., 4.);
    let expected = 4. - 3. * (0.16 + SHOULDER) / 1.4 - 0.16 - HEAD;
    assert!((stop - expected).abs() < 0.001, "{stop} vs {expected}");
    assert!(path.camera(p, 2.3, -Vec3::X * 3.) < 0.25);
    assert_eq!(path.ascent(p, 0., 0.1), 0.1);
}

#[test]
fn short_frames_do_not_turn_steep_faces_into_a_staircase() {
    for gradient in [1., 3.] {
        let mut f = empty();
        f.add(Face::new([
            Vec3::new(0., 0., -6.),
            Vec3::new(0., 0., 6.),
            Vec3::new(6., 6. * gradient, 0.),
        ]));
        for hz in [10, 15, 30, 60, 120, 240] {
            let mut p = Vec3::NEG_X * 0.5;
            for _ in 0..hz {
                p.x += f.route(p, Vec2::X * 2.5 / hz as f32, false, 0.).x;
                p.y = f.contact(p.xz(), BOOT, 0.).map_or(0., |c| c.point.y);
            }
            let expected = if gradient > 1.24 { -BOOT } else { 2. };
            assert!((p.x - expected).abs() < 0.001, "{gradient} hz={hz} p={p:?}");
        }
    }
}

#[test]
fn a_rim_requires_clearance_at_the_instant_the_boot_reaches_it() {
    let field = ledge(0.51);
    // The toe reaches the lip at 60% of this interval. Ascending
    // above it only at the endpoint is too late, and on descent the
    // foot can still be above the ledge even if the endpoint is below.
    for (height, dy, clears) in [
        (0.48, 0.04, false),
        (0.49, 0.04, true),
        (0.51, 0., true),
        (0.53, -0.04, false),
        (0.54, -0.04, true),
        (0.509, 0., false),
    ] {
        let from = Vec3::new(-BOOT - 0.03, height, 0.);
        let travel = field.route(from, Vec2::X * 0.05, true, dy);
        let expected = if clears { 0.05 } else { 0.03 };
        assert!(
            (travel.x - expected).abs() < 0.0001,
            "{from:?} {dy} {travel:?}"
        );
    }
}

#[test]
fn touchdown_during_a_cast_does_not_cancel_the_rest_of_the_stride() {
    let field = ledge(0.51);
    let from = Vec3::new(0.1, 0.52, 0.);
    for distance in [0.04, 0.09, 0.2, 0.7] {
        let step = Vec2::X * distance;
        let admitted = field.route(from, step, true, -0.13);
        assert_eq!(admitted, step);
    }
}

#[test]
fn an_adjacent_flat_stone_cannot_supply_a_midair_step() {
    let mut f = ledge(0.52);
    for face in ledge(0.49).faces {
        f.add(Face::new(face.v.map(|p| p - Vec3::X)));
    }
    let from = Vec3::new(-BOOT - 0.02, 0.50, 0.);
    let stride = Vec2::X * 0.05;
    let short = f.route(from, stride, true, -0.005);
    assert!((short.x - 0.02).abs() < 0.0001, "{short:?}");
    assert_eq!(f.route(from, stride, false, 0.), stride);
}

#[test]
fn a_suit_descending_next_to_a_wall_can_back_out_of_shoulder_overlap() {
    let field = ledge(1.1);
    // A high jumper clears the shoulder but catches the side with
    // the boot. The shoulders become level with the wall on descent.
    let from = Vec3::new(-BOOT - 0.005, 0.3, 0.);
    assert_eq!(
        field.route(from, Vec2::NEG_X * 0.2, true, -0.1),
        Vec2::NEG_X * 0.2
    );
    assert_eq!(field.route(from, Vec2::Y * 0.2, false, 0.), Vec2::Y * 0.2);
    assert!(field.route(from, Vec2::X * 0.2, true, -0.1).x < 0.0001);
}

#[test]
fn survey_margin_crosses_the_bin_boundary() {
    let mut f = empty();
    for face in ledge(1.1).faces {
        f.add(Face::new(face.v.map(|p| p + Vec3::X * 0.38)));
    }
    let q = Vec2::new(-0.01, 0.2);
    assert!(f.contact(q, SHOULDER, 0.).is_none());
    assert!(f.contact(q, SHOULDER + 0.055, 0.).is_some());
}

#[test]
fn unsupported_motion_starts_at_the_last_point_on_a_sloping_lip() {
    let mut f = empty();
    for face in ledge(1.1).faces {
        f.add(Face::new(face.v.map(|p| p.with_y(p.y - 0.5 * p.x))));
    }
    let mut start = f.origin;
    let mut end = start;
    start.advance(DVec3::X * f64::from(1. + BOOT - 0.035));
    end.advance(DVec3::X * f64::from(1. + BOOT + 0.045));
    let path = Footpath(Some(f));
    let (t, change) = path.departure(start, end, path.rise(start));
    assert!((t - 0.035 / 0.08).abs() < 0.0004, "{t}");
    assert!((change + 0.5 * 0.035).abs() < 0.0001, "{change}");
}

// A deterministic planar support for tests of the full walk integrator.
// The underlying journal still follows the real spherical terrain.
impl Footpath {
    pub(in crate::voyage) fn ramp_for_test(origin: Position, y: f32, grade: f32) -> Self {
        let mut f = Field::empty(origin);
        let [a, b, c, d] = [(-2., -4.), (8., -4.), (-2., 4.), (8., 4.)]
            .map(|(x, z)| Vec3::new(x, y + grade * x, z));
        f.add(Face::new([a, b, c]));
        f.add(Face::new([c, b, d]));
        Self(Some(f))
    }
}

#[test]
fn a_redirected_stride_does_not_gain_a_free_step_or_midair_lift() {
    let field = ledge(0.31);
    let mut from = field.origin;
    let mut end = from;
    from.advance(-DVec3::X * 0.24);
    end.advance(-DVec3::X * 0.18);
    let path = Footpath(Some(field));
    assert!(path.blocked_slide(from, end, 0., None));
    assert!(path.blocked_slide(from, end, 0.30, Some(0.)));
    assert!(!path.blocked_slide(from, end, 0.33, Some(-0.02)));
}

#[test]
fn holding_forward_against_a_cliff_cannot_accumulate_contact_epsilon() {
    let mut f = empty();
    f.add(Face::new([
        Vec3::new(0., 0., -3.),
        Vec3::new(0., 0., 3.),
        Vec3::new(1., 2., 0.),
    ]));
    let mut from = Vec3::new(-BOOT, 0., 0.2);
    for _ in 0..2400 {
        from.x += f.route(from, Vec2::X * 0.0015, false, 0.).x;
        from.y = f.contact(from.xz(), BOOT, 0.).map_or(0., |c| c.point.y);
    }
    assert!(from.y < 0.0001, "{from:?}");
}

#[test]
fn a_lower_stone_cannot_mask_the_lip_of_an_unrelated_slope() {
    for grade in [-1., -0.65, -1.2] {
        for reverse in [true, false] {
            let mut field = empty();
            for face in ledge(0.52).faces {
                let mut v = face.v.map(|p| p.with_y(p.y + p.x * grade));
                if reverse {
                    v.swap(0, 1);
                }
                field.add(Face::new(v));
            }
            for face in ledge(0.49).faces {
                field.add(Face::new(face.v.map(|p| p - Vec3::X)));
            }
            let start = Vec3::new(-BOOT - 0.02, 0.50, 0.);
            let stride = Vec2::X * 0.05;
            let short = field.route(start, stride, true, -0.005);
            assert!(short.distance(Vec2::X * 0.02) < 0.0001, "{grade} {short:?}");
            assert_eq!(field.route(start, stride, false, 0.), stride);
            assert_eq!(
                field.route(start.with_y(0.524), stride, true, -0.005),
                stride
            );
        }
    }
}

#[test]
fn a_landing_can_follow_a_single_facet_or_cross_a_shared_rock_edge() {
    let a = Vec3::new(0., 0.52, -3.);
    let b = Vec3::new(0., 0.52, 3.);
    for reverse in [false, true] {
        let mut field = empty();
        field.add(Face::new([a, b, Vec3::new(-1., 0.02, 0.)]));
        let mut v = [a, b, Vec3::new(1., 1.22, 0.)];
        if reverse {
            v.swap(0, 1);
        }
        field.add(Face::new(v));
        let stride = Vec2::X * 0.05;
        for x in [-0.07, -0.02] {
            let from = Vec3::new(x - BOOT, 0.525 + x * 0.5, 0.);
            let landed = field.route(from, stride, true, -0.005);
            assert_eq!(landed, stride, "{from:?}");
        }
    }
}

#[test]
fn the_rock_gradient_uses_the_wearers_tangent_frame_and_the_highest_support() {
    let grade = Vec2::new(0.45, -0.23);
    for reverse in [true, false] {
        let mut field = ledge(0.1);
        let mut v = [(-5., -4.), (5., -4.), (0., 6.)]
            .map(|(x, z)| Vec3::new(x, 0.7 + grade.dot(Vec2::new(x, z)), z));
        if reverse {
            v.swap(0, 1);
        }
        field.add(Face::new(v));
        let mut p = field.origin;
        let path = Footpath(Some(field));
        assert!(path.slope(p).unwrap().distance(grade) < 1e-6);
        p.east = p.frame() * DVec3::Z;
        assert!(
            path.slope(p)
                .unwrap()
                .distance(Vec2::new(grade.y, -grade.x))
                < 1e-6
        );
        p.altitude += 2.;
        assert_eq!(path.slope(p), None);
        assert_eq!(path.slope(Position::anchor(4)), None);
        assert_eq!(Footpath::default().slope(p), None);
    }
}

#[test]
fn a_wall_and_its_cap_share_a_lip_but_only_the_cap_supports_the_sole() {
    let mut field = empty();
    let a = Vec3::new(0., 0.52, -3.);
    let b = Vec3::new(0., 0.52, 3.);
    field.add(Face::new([a, b, Vec3::ZERO]));
    field.add(Face::new([a, b, Vec3::new(1., 0.27, 0.)]));
    let p = field.origin;
    let path = Footpath(Some(field));
    assert!((path.rise(p) - 0.52).abs() < 1e-6);
    assert!(path.slope(p).unwrap().distance(Vec2::new(-0.25, 0.)) < 1e-6);
}
