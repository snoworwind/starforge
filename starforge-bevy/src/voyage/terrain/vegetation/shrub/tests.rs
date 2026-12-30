use super::*;
#[test]
fn understory_habits_retain_their_base_and_budget_while_thinning() {
    let ground = grid::plane();
    for seed in 0..128 {
        let mut prev = shrub_cost(0.);
        for distance in [0., 44., 68., 83., 96., 112., 135.] {
            let mut grove = Grove::default();
            grove.shrub(
                &ground,
                Vec3::ZERO,
                1.,
                Lod::at(distance, 0.),
                0.21,
                &mut fate(seed),
            );
            let n = grove.triangles();
            assert_eq!(n, shrub_cost(distance));
            assert!((16..=prev).contains(&n));
            prev = n;
            let mesh = grove.sprays;
            assert!(mesh.positions.iter().any(|p| p[1] <= 0.));
            assert!(
                mesh.idx
                    .iter()
                    .all(|&i| (i as usize) < mesh.positions.len())
            );
            for (p, c) in mesh.positions.iter().zip(&mesh.colors) {
                if p[1] <= 0. {
                    assert_eq!(c[3], 0.);
                }
            }
        }
    }
}

#[test]
fn shrub_sockets_follow_both_sides_of_a_steep_grid_seam() {
    let mut ground = grid::plane();
    for [x, y, z] in &mut ground.positions {
        *y = 72. + 0.56 * (*x - 15.).abs() + 0.24 * *z;
    }
    for seed in 0..96 {
        let fern = fate(seed)() < 0.41 * 0.84;
        let q = Vec2::new(14.94, -0.27);
        let root = Vec3::new(q.x, contact(&ground, q).unwrap(), q.y);
        for distance in [1., 41., 105.] {
            let mut grove = Grove::default();
            grove.shrub(
                &ground,
                root,
                1.32,
                Lod::at(distance, 0.),
                0.16,
                &mut fate(seed),
            );
            let mesh = grove.sprays;
            let socket = |i: usize| {
                let a = Vec3::from_array(mesh.positions[i]);
                let b = Vec3::from_array(mesh.positions[i + 1]);
                for p in [a, b, (a + b) * 0.5] {
                    assert!(p.y < contact(&ground, p.xz()).unwrap());
                }
                assert!(q.distance((a + b).xz() * 0.5) < 1e-5);
                for j in [i, i + 1] {
                    assert_eq!(mesh.colors[j][3], 0.);
                }
            };
            for i in [0, 6, 12] {
                socket(i);
            }
            if fern {
                let mut i = 18;
                for k in 0..shrub_sprays(distance) {
                    socket(i);
                    i += if distance < bend_limit(k) { 5 } else { 4 };
                }
            }
        }
    }
}

#[test]
fn arch_flattens_to_the_same_rolled_diagonal_at_every_handoff() {
    let ground = grid::plane();
    for seed in 0..32 {
        let emit = |distance| {
            let mut grove = Grove::default();
            grove.shrub(
                &ground,
                Vec3::ZERO,
                1.17,
                Lod::at(distance, 0.),
                0.23,
                &mut fate(seed),
            );
            assert_eq!(grove.triangles(), shrub_cost(distance));
            grove.sprays
        };
        let near = emit(0.);
        for k in 0..7 {
            let i = 18 + k * 5;
            let fine = emit(bend_limit(k) - 0.001);
            let coarse = emit(bend_limit(k));
            assert_eq!(fine.positions[i..i + 4], coarse.positions[i..i + 4]);
            assert_eq!(fine.colors[i..i + 4], coarse.colors[i..i + 4]);
            let vertex = |j: usize| Vec3::from_array(coarse.positions[i + j]);
            let uv = |j: usize| Vec2::from_array(coarse.uv[i + j]);
            let mid = (vertex(0) + vertex(2)) * 0.5;
            assert!(mid.distance(Vec3::from_array(fine.positions[i + 4])) < 1e-6);
            assert_eq!((uv(0) + uv(2)) * 0.5, Vec2::from_array(fine.uv[i + 4]));
            let flat = (vertex(0) + vertex(1) + vertex(2) + vertex(3)) * 0.25;
            assert!(near.positions[i + 4][1] > flat.y);
            let power = |j: usize| coarse.colors[i + j][3].powi(2);
            let target = 0.5 * (power(0) + power(2));
            assert!((fine.colors[i + 4][3].powi(2) - target).abs() < 1e-5);
            let normals = |mesh: &Batch| {
                let mut sums = [Vec3::ZERO; 5];
                for tri in mesh.idx.as_chunks::<3>().0 {
                    if !tri.contains(&(i as u32)) && !tri.contains(&((i + 2) as u32)) {
                        continue;
                    }
                    let [a, b, c] = tri.map(|j| Vec3::from_array(mesh.positions[j as usize]));
                    for &j in tri {
                        sums[j as usize - i] += (b - a).cross(c - a);
                    }
                }
                sums.map(Vec3::normalize_or_zero)
            };
            let high = normals(&fine);
            let low = normals(&coarse);
            for j in 0..4 {
                assert!(high[j].distance(low[j]) < 1e-4);
            }
            assert!(high[4].distance(low[0]) < 1e-4);
        }
    }
}

#[test]
fn humid_thicket_joints_keep_their_positions_and_packed_wind_during_thinning() {
    let shrub = |dry, distance| {
        let mut grove = Grove::default();
        grove.shrub(
            &grid::plane(),
            Vec3::ZERO,
            1.,
            Lod::at(distance, 0.),
            dry,
            &mut || 0.91,
        );
        grove.sprays
    };
    let [l, t, r, b] = leaf::LAUREL;
    let laurel = |&[u, v]: &[f32; 2]| (l..=r).contains(&u) && (t..=b).contains(&v);
    assert!(!shrub(0.93, 1.).uv.iter().any(laurel));
    let near = shrub(0.14, 1.);
    assert!(near.uv.iter().all(laurel));
    for distance in [1., 76., 91., 113.] {
        let mesh = shrub(0.14, distance);
        // Only the outer sprays recede. The three leaders retain
        // the same nodes even after the last side shoot has gone.
        assert_eq!(near.positions[..18], mesh.positions[..18]);
        let pos = |i: usize| Vec3::from_array(mesh.positions[i]);
        let weight = |i: usize| {
            let [u, v] = canopy_uv(mesh.uv[i], mesh.colors[i][3]);
            ((u & 7) << 3) | (v & 7)
        };
        let mut i = 18;
        for k in 0..shrub_sprays(distance) {
            let j = (k % 3) * 6 + 2;
            let leader = (pos(j) + pos(j + 1)) * 0.5;
            let bud = (pos(i) + pos(i + 1)) * 0.5;
            assert!(leader.distance(bud) < 1e-5);
            for v in [j + 1, i, i + 1] {
                assert_eq!(weight(v), weight(j));
            }
            assert!(weight(j) > 0);
            i += if distance < bend_limit(k) { 5 } else { 4 };
        }
    }
}

fn emit(ground: &Batch, seed: u32, dry: f32, distance: f32) -> Grove {
    let mut grove = Grove::default();
    grove.shrub(
        ground,
        Vec3::ZERO,
        1.,
        Lod::at(distance, 0.),
        dry,
        &mut fate(seed),
    );
    assert_eq!(grove.triangles(), shrub_cost(distance));
    grove
}

#[test]
fn rolled_shoots_clear_the_bank_and_branch_out_of_their_own_stems() {
    let mut ground = grid::plane();
    for slope in [Vec2::new(0.6, 0.32), Vec2::new(-0.13, -0.67)] {
        for [x, y, z] in &mut ground.positions {
            *y = Vec2::new(*x, *z).dot(slope);
        }
        for seed in 0..64 {
            let dry = if seed % 2 == 0 { 0.15 } else { 0.87 };
            for d in [0., 10., 44.] {
                let mesh = emit(&ground, seed, dry, d).sprays;
                let p = |i: usize| Vec3::from_array(mesh.positions[i]);
                let height = |v: Vec3| v.y - v.xz().dot(slope);
                for k in 0..7 {
                    let i = 18 + k * if d < 18. { 5 } else { 4 };
                    let a = (p(i) + p(i + 1)) * 0.5;
                    let b = (p(i + 2) + p(i + 3)) * 0.5;
                    assert!(a.xz().dot((b - a).xz()) >= -1e-5);
                    for v in [p(i + 2), p(i + 3)] {
                        assert!(height(v) > 0.04);
                    }
                }
                for (i, color) in mesh.colors.iter().enumerate() {
                    if color[3] > 0. {
                        assert!(height(p(i)) >= -1e-4, "seed={seed} d={d} i={i}");
                    }
                }
            }
        }
    }
}

#[test]
fn fine_growth_has_finite_texture_footprints_and_welded_branch_wind() {
    let ground = grid::plane();
    for seed in 0..80 {
        let dry = if seed % 2 == 0 { 0.12 } else { 0.85 };
        let fern = fate(seed)() < 0.41 * (1. - dry);
        let mesh = emit(&ground, seed, dry, 0.).sprays;
        let uv = |i: usize| canopy_uv(mesh.uv[i], mesh.colors[i][3]);
        for face in mesh.idx.as_chunks::<3>().0 {
            let [a, b, c] =
                face.map(|i| Vec2::from_array(uv(i as usize).map(|v| f32::from(v & !7))));
            assert_ne!((b - a).perp_dot(c - a), 0.);
        }
        if fern {
            continue;
        }
        let power = |i| {
            let [a, b] = uv(i);
            ((a & 7) << 3) | (b & 7)
        };
        // Each of the three woody junctions is now a vertex shared
        // in position and packed stiffness by its emerging laterals.
        for k in 0..3 {
            let i = 6 * k + 2;
            let node = ((Vec3::from_array(mesh.positions[i])
                + Vec3::from_array(mesh.positions[i + 1]))
                * 0.5)
                .to_array();
            let sockets = mesh
                .positions
                .iter()
                .enumerate()
                .filter(|&(j, p)| *p == node && power(j) == power(i))
                .count();
            assert!(sockets > (k..7).step_by(3).count());
        }
    }
}

#[test]
fn rib_transitions_preserve_projected_normals_and_oriented_area() {
    let ground = grid::plane();
    let evaluate = |seed, distance| {
        let grove = emit(&ground, seed, 0.31, distance);
        let mesh = grove.sprays;
        let mut normals = vec![Vec3::ZERO; mesh.positions.len()];
        let mut area = Vec3::ZERO;
        for face in mesh.idx.as_chunks::<3>().0 {
            let [a, b, c] = face.map(|i| Vec3::from_array(mesh.positions[i as usize]));
            let n = (b - a).cross(c - a);
            area += n;
            for &i in face {
                normals[i as usize] += n;
            }
        }
        for rib in &grove.ribs {
            rib.reconcile(&mut normals);
        }
        (normals, area)
    };
    for seed in 0..16 {
        for distance in [14., 12.5, 11.] {
            let (fine, a) = evaluate(seed, distance - 0.0001);
            let (coarse, b) = evaluate(seed, distance);
            assert!(fine.len() > coarse.len());
            assert!(a.distance(b) < 0.0002);
            for (x, y) in fine.iter().zip(coarse) {
                assert!(x.normalize().distance(y.normalize()) < 0.0002);
            }
        }
    }
}

#[test]
fn crowded_understory_preserves_every_base_before_spending_detail() {
    let distances = [
        0., 0.4, 1.2, 2.7, 6.8, 7., 10.25, 11., 12.49, 13.8, 14., 17., 28., 73., 94., 130.,
    ];
    let mut previous = f32::INFINITY;
    for spare in 0..1200 {
        let shift = detail_shift(distances.into_iter(), spare);
        assert!(shift <= previous);
        previous = shift;
        let mut triangles = 0;
        for d in distances {
            let lod = Lod::at(d, shift);
            assert_eq!(base_cost(d), base_cost(lod.distance));
            triangles += rib::cost(lod.detail) + bud::cost(lod.detail);
        }
        assert!(triangles <= spare);
    }
    assert_eq!(previous, 0.);
}

#[test]
fn frond_margins_follow_a_ridge_beyond_the_root_tangent_plane() {
    let mut ground = grid::plane();
    for [x, y, z] in &mut ground.positions {
        // The root sits on a flat patch. No local grade estimate
        // at its socket detects the second face past x = 0.5 m.
        *y = (*x - 0.5).max(0.) * 0.92 - 0.07 * (*z);
    }
    for seed in 0..48 {
        let mesh = emit(&ground, seed, 0.13, 0.).sprays;
        let point = |i: usize| Vec3::from_array(mesh.positions[i]);
        for k in 0..7 {
            let a = point(18 + 5 * k + 2);
            let b = point(18 + 5 * k + 3);
            for p in [a, b, (a + b) * 0.5] {
                assert!(p.y - contact(&ground, p.xz()).unwrap() > 0.049);
            }
        }
    }
}

#[test]
fn crowded_walks_keep_unshifted_bank_clearance_and_stiffness() {
    let mut ground = grid::plane();
    for [x, y, z] in &mut ground.positions {
        *y = (*x - 0.5).max(0.) * 0.92 - 0.07 * *z;
    }
    let shift = detail_shift([1.].into_iter(), 0);
    for seed in 0..48 {
        let reference = emit(&ground, seed, 0.13, 1.).sprays;
        let mut crowded = Grove::default();
        crowded.shrub(
            &ground,
            Vec3::ZERO,
            1.,
            Lod::at(1., shift),
            0.13,
            &mut fate(seed),
        );
        assert_eq!(crowded.triangles(), base_cost(1.));
        let base = crowded.sprays;
        let n = base.positions.len();
        assert_eq!(n, 53);
        assert_eq!(reference.positions[..n], base.positions);
        assert_eq!(reference.colors[..n], base.colors);
        assert_eq!(reference.uv[..n], base.uv);
    }
}

fn young_growth(rect: [f32; 4], distance: f32, root: Vec3, seed: u32) -> Batch {
    let growth = bud::Growth {
        size: 0.31,
        tint: Vec3::ONE,
        heading: [0.12, 2.17, 4.42],
        rect,
    };
    let mut mesh = Batch::default();
    growth.add(&mut mesh, [root; 3], distance, fate(seed), |p| {
        smooth(p.y - root.y)
    });
    assert_eq!(mesh.idx.len(), 3 * bud::cost(distance));
    mesh
}

#[test]
fn curled_stems_and_terminal_buds_face_out_and_keep_separate_leaf_normals() {
    for rect in [leaf::FERN, leaf::SPRIG, leaf::LAUREL] {
        let mesh = young_growth(rect, 0., Vec3::ZERO, 7);
        let p = |i: usize| Vec3::from_array(mesh.positions[i]);
        let faces = mesh.idx.as_chunks::<3>().0;
        let outward = |face: [u32; 3], inside: Vec3| {
            let [a, b, c] = face.map(|i| p(i as usize));
            assert!((b - a).cross(c - a).dot(a - inside) > 0.);
        };
        if rect == leaf::FERN {
            for (i, tube) in faces.as_chunks::<6>().0.iter().enumerate() {
                let centre = (0..6).map(|j| p(3 * i + j)).sum::<Vec3>() / 6.;
                for &face in tube {
                    outward(face, centre);
                }
            }
        } else {
            for bud in faces.as_chunks::<16>().0 {
                let base = bud[0][0] as usize;
                let centre = (p(base + 1) + p(base + 2) + p(base + 3)) / 3.;
                for &face in &bud[..6] {
                    outward(face, centre);
                }
                for leaf in bud[6..].as_chunks::<2>().0 {
                    let j = leaf[0][0] as usize;
                    assert!(j > base + 4 && j <= base + 7);
                    assert_eq!(p(j), p(j - 4));
                    assert_eq!(mesh.colors[j], mesh.colors[j - 4]);
                }
            }
        }
    }
}

#[test]
fn buds_retire_without_collapsing_at_high_elevation() {
    for rect in [leaf::FERN, leaf::SPRIG, leaf::LAUREL] {
        for d in [6.99, 6.999, 7.] {
            for seed in 0..512 {
                let root = Vec3::new(3., if seed % 2 == 0 { 1820. } else { 3199. }, 4.);
                let mesh = young_growth(rect, d, root, seed);
                for tri in mesh.idx.as_chunks::<3>().0 {
                    let [a, b, c] = tri.map(|i| Vec3::from_array(mesh.positions[i as usize]));
                    assert!(
                        (b - a).cross(c - a).length_squared() > 0.,
                        "{seed} {d} {rect:?} {tri:?}"
                    );
                }
            }
        }
    }
}
