use super::*;

#[test]
fn wing_can_clip_a_crown_even_when_both_endpoints_are_safe() {
    let mut woods = Forest::default();
    woods.insert(Vec3::ZERO, 51., 5., 36., 1.6);
    let wing = Column {
        center: Vec3::ZERO,
        half: Vec3::new(2., 0.38, 1.2),
    };
    let from = Vec3::new(-108., 46., 6.);
    let travel = Vec3::X * 216.;
    let test = |at, delta| woods.crosses(wing, Quat::IDENTITY, at, delta, 0.);
    assert!(!test(from, Vec3::ZERO));
    assert!(!test(from + travel, Vec3::ZERO));
    assert!(test(from, travel));
    assert!(test(from + travel, -travel));
    assert!(!test(from + Vec3::Y * 6., travel));
    assert!(!test(from - Vec3::Y * 12., travel));
    assert!(test(from - Vec3::Y * 12. - Vec3::Z * 6., travel));
}

#[test]
fn crown_is_a_disc_and_vertical_and_horizontal_overlap_must_coincide() {
    let crown = Cylinder {
        axis: Vec2::ZERO,
        bottom: 10.,
        top: 15.,
        radius: 5.,
    };
    let near = Vec3::new(5., 12., 5.);
    assert!(!crown.contact(near, Vec3::ZERO, Vec3::ONE));
    assert!(crown.contact(near - Vec3::X, Vec3::ZERO, Vec3::ONE));
    assert!(!crown.contact(Vec3::new(-20., 10., 0.), Vec3::new(21., 10., 0.), Vec3::ONE));
    assert!(crown.contact(Vec3::new(-20., 10., 0.), Vec3::new(21., 6., 0.), Vec3::ONE));
    assert!(crown.contact(Vec3::new(6., 45., 1.), -Vec3::Y * 60., Vec3::ONE));
    assert!(!crown.contact(Vec3::new(6.01, 45., 1.), -Vec3::Y * 60., Vec3::ONE));
}

#[test]
fn tilted_wing_envelope_contains_all_eight_vertices() {
    for roll in [-0.27, 0., 0.29] {
        let orientation = Quat::from_euler(EulerRot::XYZ, 0.31, 0.52, roll);
        for col in columns(1) {
            let half = col.span(orientation, 0.);
            for i in 0..8 {
                let sign = |mask: i32| if i & mask == 0 { -1. } else { 1. };
                let point = orientation * (Vec3::new(sign(1), sign(2), sign(4)) * col.half);
                assert!(point.abs().cmple(half + Vec3::splat(0.00001)).all());
            }
        }
    }
}

#[test]
fn sweep_survives_time_reversal_and_subdivision() {
    let mut state = 167_u32;
    let mut rand = || {
        state = state.wrapping_mul(1664525).wrapping_add(1013904223);
        ((state >> 8) as f32) / 16777216.
    };
    for _ in 0..15_000 {
        let tree = Cylinder {
            axis: Vec2::new(rand(), rand()) * 30. - Vec2::splat(15.),
            bottom: rand() * 15.,
            top: 16. + rand() * 25.,
            radius: 0.1 + rand() * 7.,
        };
        let half = Vec3::new(rand(), rand(), rand()) * 3.;
        let a = Vec3::new(rand() * 70. - 35., rand() * 60., rand() * 70. - 35.);
        let d = Vec3::new(rand() - 0.5, rand() - 0.5, rand() - 0.5) * 130.;
        let hit = tree.contact(a, d, half);
        assert_eq!(hit, tree.contact(a + d, -d, half));
        let step = d / 13.;
        assert_eq!(
            hit,
            (0..13).any(|i| tree.contact(a + step * i as f32, step, half))
        );
        // Independent point-in-volume oracle for positive contacts.
        if !hit {
            for i in 0..=32 {
                let p = a + d * (i as f32 / 32.);
                if p.y + half.y >= tree.bottom && p.y - half.y <= tree.top {
                    let closest = tree.axis.clamp(p.xz() - half.xz(), p.xz() + half.xz());
                    assert!(closest.distance(tree.axis) > tree.radius);
                }
            }
        }
    }
}

#[test]
fn clearance_uses_planet_fixed_plots_not_camera_lod() {
    let mut p = Position::anchor(2);
    p.up = nav::normal(42.2969, 8.64565);
    p.east = nav::east(p.up);
    let level = height(2, p.up);
    let a = Forest::survey(p, level, Vec3::ZERO);
    assert!(!a.bounds.is_empty());
    p.altitude += 2_500_000.;
    let b = Forest::survey(p, level, Vec3::ZERO);
    assert_eq!(a.bounds.len(), b.bounds.len());
    assert_eq!(a.plants.len(), b.plants.len());
    for (left, right) in a.plants.iter().zip(&b.plants) {
        assert_eq!(left.root, right.root);
        assert_eq!(left.bound.top, right.bound.top);
        assert_eq!(left.bound.radius, right.bound.radius);
        assert!(left.mesh.get().is_none() && right.mesh.get().is_none());
    }
    for (left, right) in a.bounds.iter().zip(b.bounds) {
        assert_eq!(left.axis, right.axis);
        assert_eq!(left.bottom, right.bottom);
        assert_eq!(left.top, right.top);
        assert_eq!(left.radius, right.radius);
    }
    for body in [0, 1, 3, 4] {
        assert!(
            Forest::survey(Position::anchor(body), level, Vec3::ZERO)
                .bounds
                .is_empty()
        );
    }
}

// Independent instantaneous witness for transfers. Their only local
// rotation is pitch. In the YZ section, intersect the four edges of the
// rotated rectangle with the tree's height interval. Horizontal X is
// unchanged, so the resulting XZ footprint is exactly a rectangle.
fn pitch_hit(tree: Cylinder, center: Vec3, rot: Quat, half: Vec3) -> bool {
    let x = ((center.x - tree.axis.x).abs() - half.x).max(0.);
    if x > tree.radius {
        return false;
    }
    let corners = [(-1., -1.), (-1., 1.), (1., 1.), (1., -1.)]
        .map(|(y, z)| center + rot * Vec3::new(0., half.y * y, half.z * z));
    let mut low = f32::INFINITY;
    let mut high = f32::NEG_INFINITY;
    for i in 0..4 {
        let a = corners[i];
        let b = corners[(i + 1) % 4];
        if (tree.bottom..=tree.top).contains(&a.y) {
            low = low.min(a.z);
            high = high.max(a.z);
        }
        for h in [tree.bottom, tree.top] {
            if h > a.y.min(b.y) && h < a.y.max(b.y) {
                let z = a.z + (b.z - a.z) * (h - a.y) / (b.y - a.y);
                low = low.min(z);
                high = high.max(z);
            }
        }
    }
    if low > high {
        return false;
    }
    let z = tree.axis.y - tree.axis.y.clamp(low, high);
    x * x + z * z <= tree.radius * tree.radius
}

// Rebuild a fresh upright grove at intermediate positions transported on
// the sphere. No linear travel or initial-frame height enters this oracle.
#[test]
#[ignore = "reproject complete Corsican forest along diversion legs"]
fn audit_forested_diversions() {
    let mut start = Position::anchor(2);
    start.up = nav::normal(42.2969, 8.64565);
    start.east = nav::east(start.up);
    let ground = height(2, start.up);
    let cases = std::env::var("SOL_ROUTES")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(72_usize);
    let mut clear = 0;
    let mut checked = 0_u64;
    for i in 0..cases {
        let a = i as f64 * 2.399963229728653;
        start.yaw = (a * 0.71).rem_euclid(std::f64::consts::TAU) as f32;
        start.pitch = (0.33 * a.sin()) as f32;
        start.altitude = ground + [13., 18., 25., 33., 45., 70., 100., 170.][i % 8];
        let offset = DVec3::new(a.cos(), 0., a.sin()) * [36., 96., 144., 216., 60.][i % 5];
        let variant = i / 3 % 4;
        if transfer_blocked(start, offset, variant) {
            continue;
        }
        clear += 1;
        let rotation = Quat::from_rotation_x(start.pitch);
        let mut boxes = shell::leaves(variant)
            .chain(jacks::airborne())
            .map(|c| (rotation * c.center, c.span(rotation, 0.), c.half))
            .collect::<Vec<_>>();
        // This independent witness uses only a static X interval,
        // never the runtime node hierarchy or sweep. Pitch leaves X fixed.
        boxes.sort_unstable_by(|a, b| a.0.x.total_cmp(&b.0.x));
        let reach = boxes.iter().map(|c| c.1.x).fold(0., f32::max);
        let steps = (offset.length() / 5.).ceil() as usize;
        for k in 0..=steps {
            let mut p = start;
            p.advance(offset * (k as f64 / steps as f64 * (1. + start.altitude / start.radius())));
            let grove = Forest::survey(p, p.altitude, Vec3::ZERO);
            // Rebuild the full-size facets separately. Neither the root
            // flare nor the envelope of the whole plant is its crown.
            for plant in &grove.plants {
                let tree = plant.bound;
                let mut mesh = None;
                let r = reach + tree.radius + 0.0001;
                let first = boxes.partition_point(|c| c.0.x < tree.axis.x - r);
                let end = boxes.partition_point(|c| c.0.x <= tree.axis.x + r);
                for &(center, half, body) in &boxes[first..end] {
                    if center.y - half.y > tree.top
                        || center.y + half.y < tree.bottom
                        || !pitch_hit(tree, center, rotation, body)
                    {
                        continue;
                    }
                    let mesh = mesh.get_or_insert_with(|| {
                        let mut mesh = plant.tree.contact_mesh();
                        let root = grove.yaw * plant.root;
                        let roots = plant.tree.roots(|q| {
                            let mut at = p;
                            at.altitude += f64::from(root.y);
                            let xz = root.xz() + q;
                            at.advance(DVec3::new(xz.x as f64, 0., xz.y as f64));
                            at.altitude = height(at.body, at.up);
                            p.offset(at.world()).y as f32 - root.y
                        });
                        let base = mesh.positions.len() as u32;
                        mesh.positions.extend(roots.positions);
                        mesh.idx.extend(roots.idx.into_iter().map(|i| i + base));
                        mesh
                    });
                    let local = grove.yaw * (center - plant.root);
                    for tri in mesh.idx.as_chunks::<3>().0 {
                        checked += 1;
                        assert!(
                            !oracle::overlap(
                                tri.map(|j| Vec3::from_array(mesh.positions[j as usize])),
                                local,
                                grove.yaw * rotation,
                                body,
                                Vec3::ZERO,
                                false
                            ),
                            "crown case={i} frame={k} box={center:?} tree={tree:?}"
                        );
                    }
                }
            }
            for tree in grove.bounds {
                let r = reach + tree.radius + 0.0001;
                let first = boxes.partition_point(|c| c.0.x < tree.axis.x - r);
                let end = boxes.partition_point(|c| c.0.x <= tree.axis.x + r);
                for &(center, half, body) in &boxes[first..end] {
                    if (tree.axis.y - center.z).abs() > tree.radius + half.z + 0.0001 {
                        continue;
                    }
                    checked += 1;
                    if center.y - half.y > tree.top || center.y + half.y < tree.bottom {
                        continue;
                    }
                    let closest = tree
                        .axis
                        .clamp(center.xz() - half.xz(), center.xz() + half.xz());
                    assert!(
                        tree.axis.distance(closest) > tree.radius
                            || !pitch_hit(tree, center, rotation, body),
                        "case={i} frame={k} box={center:?} tree={tree:?}"
                    );
                }
            }
        }
    }
    eprintln!("routes={cases} clear={clear} instantaneous_checks={checked}");
    assert!(clear > 0 && clear < cases && checked > 0);
}

#[test]
fn inclined_stem_blocks_below_the_first_leaf() {
    let mut woods = Forest::default();
    woods.insert(Vec3::ZERO, 24., 6., 12., 2.1);
    let probe = Column {
        center: Vec3::ZERO,
        half: Vec3::splat(0.1),
    };
    let sweep = |z| {
        woods.crosses(
            probe,
            Quat::IDENTITY,
            Vec3::new(-12., 8., z),
            Vec3::X * 24.,
            0.,
        )
    };
    assert!(sweep(2.));
    assert!(!sweep(2.3));
}

#[test]
fn lifting_the_low_tip_obeys_the_local_cap_even_if_the_high_tip_is_above_it() {
    let mut forest = Forest::default();
    forest.bounds.push(Cylinder {
        axis: Vec2::new(-3., 0.),
        bottom: 0.,
        top: 0.35,
        radius: 0.1,
    });
    let col = Column {
        center: Vec3::ZERO,
        half: Vec3::new(4., 0.1, 0.6),
    };
    let rot = Quat::from_rotation_z(0.52);
    let at = Vec3::ZERO;
    let rise = forest.lift(at, col, rot, 7.);
    // Top face at the inboard edge of the cylinder has ordinate
    // -2.9*tan(bank) + padded_half_thickness / cos(bank).
    let expected = 2.9 * 0.52_f32.tan() - (0.1 + MARGIN + 0.011) / 0.52_f32.cos();
    assert!(
        (expected - rise - 0.002).abs() < 0.0003,
        "{rise} {expected}"
    );
    assert_eq!(
        forest.lift(at + Vec3::Y * (expected + 0.04), col, rot, 7.),
        0.
    );
    assert_eq!(forest.lift(at + Vec3::Y * 3., col, rot, 7.), 7.);
}

#[test]
fn inclined_sections_match_independent_pitch_slices() {
    let mut positives = 0;
    let mut discarded = 0;
    for k in 0..12000 {
        let t = k as f32;
        let rot = Quat::from_rotation_x(1.4 * (t * 0.581).sin());
        let half = Vec3::new(2., 0.43, 3.);
        let center = Vec3::new(
            2.4 * (t * 0.231).sin(),
            3.2 * (t * 0.731).cos(),
            3.6 * (t * 0.343).sin(),
        );
        let tree = Cylinder {
            axis: Vec2::ZERO,
            bottom: -1.,
            top: 1.,
            radius: 0.7,
        };
        let coarse = tree.contact(center, Vec3::ZERO, Column { center, half }.span(rot, 0.));
        let exact = Sweep::new(center, half, rot, Vec3::ZERO).intersects(tree);
        let oracle = pitch_hit(tree, center, rot, half);
        if exact != oracle {
            assert!(
                exact
                    && pitch_hit(
                        Cylinder {
                            radius: 0.7002,
                            bottom: -1.0002,
                            top: 1.0002,
                            ..tree
                        },
                        center,
                        rot,
                        half
                    )
            );
        }
        positives += usize::from(oracle);
        discarded += usize::from(coarse && !exact);
    }
    eprintln!("12000 sections: {positives} in contact, {discarded} discarded broad hits");
    assert!(positives > 1000 && discarded > 1000);
}

#[test]
fn hierarchical_headroom_agrees_with_all_independent_shell_cells() {
    for variant in 0..4 {
        for k in 0..6 {
            let mut forest = Forest::default();
            let rot = Quat::from_euler(EulerRot::YXZ, 0.11 * k as f32, -0.18, 0.24);
            let at = Vec3::new(0., 13., 0.);
            for x in [-15., 8., 26.] {
                forest.insert(Vec3::new(x, 0., -20. + k as f32 * 5.), 38., 6., 15., 0.2);
            }
            let all = shell::leaves(variant)
                .chain(jacks::airborne())
                .fold(23., |free, c| {
                    forest.lift(at + rot * c.center, c, rot, free)
                });
            let limited = forest.headroom(variant, at, rot, 23.);
            assert!(
                (all - limited).abs() < 0.0002,
                "{variant} {k}: {all} vs {limited}"
            );
        }
    }
}

// Evaluate actual, untessellated travel against a fresh copy of every
// triangle. No LOD, hierarchy, wind, end-point sampling or stem proxy in
// this reference. Wind and solid bark may still add protective contacts.
fn compare_mature_casts(count: usize) {
    let mut p = Position::anchor(2);
    p.up = nav::normal(42.2969, 8.64565);
    p.east = nav::east(p.up);
    let forest = Forest::survey(p, height(2, p.up), Vec3::ZERO);
    assert!(!forest.plants.is_empty());
    let mut hits = 0;
    let mut coarse_only = 0;
    let mut protected = 0;
    let mut faces = 0;
    for i in 0..count {
        let t = i as f32;
        let tree = forest.plants[(i * 13) % forest.plants.len()].tree;
        let (h, r, floor, stem) = tree.bounds();
        let mut grove = Forest {
            yaw: Quat::from_rotation_y(t * 0.873),
            ..default()
        };
        let root = Vec3::new(-17., -5., 24.);
        grove.plant(root, tree, h, r);
        let mut old = Forest::default();
        old.insert(root, h, r, floor, stem);
        let mesh = tree.rendered(&Batch::default());
        let mut start = Vec3::new(
            (t * 2.31).cos() * r,
            h * (t * 0.38).sin().abs(),
            (t * 0.83).sin() * r,
        );
        let delta = match i % 4 {
            0 => {
                start.y = h + 1.;
                Vec3::NEG_Y * (h + 1.)
            }
            1 => Vec3::ZERO,
            2 => Vec3::new(2., -0.36, -4.),
            _ => {
                start.x = -75.;
                Vec3::X * 142.
            }
        };
        let rot = Quat::from_euler(EulerRot::YXZ, t, 0.27 * t.sin(), 0.29 * t.cos());
        let col = Column {
            center: Vec3::ZERO,
            half: Vec3::new(0.6, 0.19, 0.41),
        };
        let exact = mesh.idx.as_chunks::<3>().0.iter().any(|tri| {
            faces += 1;
            oracle::overlap(
                tri.map(|j| Vec3::from_array(mesh.positions[j as usize])),
                start,
                rot,
                col.half,
                delta,
                false,
            )
        });
        let frame = grove.yaw.inverse();
        let a = root + frame * start;
        let d = frame * delta;
        let orientation = frame * rot;
        let hit = grove.crosses(col, orientation, a, d, 0.);
        let reverse = grove.crosses(col, orientation, a + d, -d, 0.);
        assert!(
            !exact || (hit && reverse),
            "missing mature mesh hit {i} {start:?}"
        );
        let broad = old.crosses(col, orientation, a, d, 0.);
        hits += usize::from(exact);
        coarse_only += usize::from(broad && !hit);
        protected += usize::from(!exact && hit);
    }
    eprintln!(
        "casts={count} faces={faces} bare_mesh={hits} removed_cylinder_hits={coarse_only} added_safety_contacts={protected}"
    );
    assert!(hits > count / 8 && coarse_only > count / 20);
}

#[test]
fn full_size_fans_and_forks_survive_rolled_descent_and_reverse_sweeps() {
    compare_mature_casts(128);
}

#[test]
#[ignore = "compare mature surfaces without any spatial culling"]
fn audit_mature_casts() {
    compare_mature_casts(8192);
}

#[test]
fn tilted_lift_stops_before_the_first_mature_bough() {
    let mut p = Position::anchor(2);
    p.up = nav::normal(42.2969, 8.64565);
    p.east = nav::east(p.up);
    let trees = Forest::survey(p, height(2, p.up), Vec3::ZERO);
    let tree = trees
        .plants
        .iter()
        .max_by(|a, b| a.bound.radius.total_cmp(&b.bound.radius))
        .unwrap()
        .tree;
    let (h, r, _, _) = tree.bounds();
    let mut forest = Forest {
        yaw: Quat::from_rotation_y(0.81),
        ..default()
    };
    forest.plant(Vec3::ZERO, tree, h, r);
    let col = Column {
        center: Vec3::ZERO,
        half: Vec3::new(0.48, 0.11, 0.31),
    };
    let mut overhead = 0;
    for i in 0..144 {
        let t = i as f32;
        let rot = Quat::from_euler(EulerRot::YXZ, t, 0.17, -0.28);
        let start = Vec3::new(
            r * 0.74 * (t * 1.75).cos(),
            0.78,
            r * 0.81 * (t * 1.21).sin(),
        );
        let collides = |d| forest.crosses(col, rot, start, Vec3::Y * d, MARGIN + 0.011);
        if collides(0.) {
            continue;
        }
        let free = forest.lift(start, col, rot, h + 2.);
        assert!(!collides(free), "{i} free={free}");
        if free < h + 2. {
            assert!(collides(free + 0.004), "{i} free={free}");
            overhead += 1;
        }
    }
    assert!(overhead > 5);
}

#[test]
fn every_growth_habit_protects_wind_blown_vertices_in_a_rotated_survey() {
    let mut samples = 0;
    for (i, tree) in vegetation::MatureTree::examples().enumerate() {
        let (height, radius, _, _) = tree.bounds();
        let heading = Quat::from_rotation_y(0.83 * i as f32);
        let root = Vec3::new(25., -8., -5.);
        let mut forest = Forest {
            yaw: heading.inverse(),
            ..default()
        };
        forest.plant(root, tree, height, radius);
        let mesh = tree.rendered(&Batch::default());
        assert!(forest.plants[0].mesh.get().is_none());
        let col = Column {
            center: Vec3::ZERO,
            half: Vec3::splat(0.0005),
        };
        for j in (0..mesh.positions.len()).step_by(31) {
            let t = (i + j) as f32;
            let gust = Vec3::new(0.255 * t.cos(), 0.09 * t.sin().signum(), 0.255 * t.sin());
            let weight = (mesh.colors[j][3].clamp(0., 1.) * 63.).round() / 63.;
            let point = Vec3::from_array(mesh.positions[j]) + gust * weight * weight;
            let witness = root + heading * point;
            let rot = Quat::from_euler(EulerRot::YXZ, t, 0.33 * t.cos(), 0.3 * t.sin());
            let travel = Vec3::new(t.cos() * 79., -38., 58. * t.sin());
            let start = witness - travel * 0.47;
            assert!(
                forest.crosses(col, rot, start, travel, 0.),
                "tree={i} vertex={j}"
            );
            assert!(
                forest.crosses(col, rot, start + travel, -travel, 0.),
                "reverse tree={i} vertex={j}"
            );
            samples += 1;
        }
        assert!(forest.plants[0].mesh.get().is_some());
    }
    eprintln!("wind witnesses={samples}");
}

#[test]
fn rendered_buttress_ridges_follow_their_own_slope_outside_the_bole() {
    // Pick a mature kapok. Compare vertices from two actual render passes
    // so the witnesses do not depend on collision topology or root indices.
    let tree = vegetation::MatureTree::examples()
        .max_by(|a, b| a.stem()[0].2.total_cmp(&b.stem()[0].2))
        .unwrap();
    let (h, width, _, _) = tree.bounds();
    let radius = tree.stem()[0].2;
    let mut terrain = grid::plane();
    let level = tree.rendered(&terrain);
    let root = Vec3::new(19., -4., -30.);
    let yaw = Quat::from_rotation_y(1.13);
    let chart = |grade: Vec2| {
        let mut forest = Forest {
            yaw,
            ground: Some(Box::new(move |v| grade.dot((v - yaw * root).xz()))),
            ..default()
        };
        forest.plant(root, tree, h, width);
        forest
    };
    let flat = chart(Vec2::ZERO);
    let col = Column {
        center: Vec3::ZERO,
        half: Vec3::splat(0.003),
    };
    let bank = Quat::from_euler(EulerRot::YXZ, 0.9, -0.16, 0.24);
    let mut seen = 0;
    for grade in [Vec2::new(0.2, 0.), Vec2::new(-0.21, 0.17)] {
        for [x, y, z] in &mut terrain.positions {
            *y = grade.dot(Vec2::new(*x, *z));
        }
        let drawn = tree.rendered(&terrain);
        let hillside = chart(grade);
        assert!(hillside.plants[0].roots.get().is_none());
        let mut exposed = 0;
        let mut ghosts = 0;
        for (&before, &after) in level.positions.iter().zip(&drawn.positions) {
            let q = Vec3::from_array(after);
            if q.xz().length() <= 2.12 * radius
                || (q.y - before[1]).abs() < 0.15
                || q.y <= grade.dot(q.xz()) + 0.01
            {
                continue;
            }
            let point = root + yaw.inverse() * q;
            assert!(
                hillside.crosses(col, bank, point, Vec3::ZERO, 0.),
                "ridge {q:?}"
            );
            if q.y < before[1] {
                let old_point = root + yaw.inverse() * Vec3::from_array(before);
                assert!(flat.crosses(col, bank, old_point, Vec3::ZERO, 0.));
                if !hillside.crosses(col, bank, old_point, Vec3::ZERO, 0.) {
                    ghosts += 1;
                }
                continue;
            }
            let from = point + Vec3::Y * 0.45;
            let travel = Vec3::NEG_Y * 0.9;
            assert!(hillside.crosses(col, bank, from, travel, 0.));
            assert!(hillside.crosses(col, bank, from + travel, -travel, 0.));
            if !flat.crosses(col, bank, point, Vec3::ZERO, 0.) {
                exposed += 1;
            }
        }
        assert!(exposed > 0, "missing raised witness on {grade:?}");
        assert!(
            ghosts > 0,
            "downhill root retained old flat position on {grade:?}"
        );
        eprintln!("slope={grade:?} raised={exposed} cleared_downhill={ghosts}");
        assert!(std::sync::Arc::ptr_eq(
            flat.plants[0].mesh.get().unwrap(),
            hillside.plants[0].mesh.get().unwrap()
        ));
        seen += exposed;
    }
    eprintln!("raised ridges missed by flat geometry={seen}");
}
