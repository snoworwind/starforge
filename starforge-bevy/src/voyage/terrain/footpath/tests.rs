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
    assert!(path.into_wood(outside, inside, 0.));
    assert!(!path.into_wood(inside, outside, 0.));
    assert!(!path.into_wood(origin, inside, 0.));
    assert!(!path.into_wood(outside, inside, 4.));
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
