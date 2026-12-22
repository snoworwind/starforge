// Compare filtered orbital heights to exact columns at the same directions.
// Quantization, tile projection and bilinear interpolation match level zero.
use super::*;
#[test]
fn shoreline_accuracy() {
    let g = WorldGen::new(11, data::biome_by_key("lush"));
    let mut errors = [0usize; 4];
    let mut count = 0;
    for dir in [
        Vec3::X,
        Vec3::Y,
        Vec3::NEG_Y,
        Vec3::NEG_Z,
        Vec3::ONE.normalize(),
        Vec3::new(1., 1., 0.).normalize(),
        Vec3::new(1., 0., 1.).normalize(),
    ] {
        let patch = Patch::new(dir);
        let fine = Patch::at(dir, approach::HALF, 128.);
        let image = projected("lush", 11, &g, approach::WIDTH, Some(fine))
            .data
            .unwrap();
        let level = |u: f32, v: f32| {
            let p = crate::planet_scale::surface_coordinates(
                patch.normal(u / EXTENT, v / EXTENT).as_dvec3(),
            )
            .floor();
            g.column(p.x as f32, p.y as f32).0 - g.sea()
        };
        for i in -32..32 {
            for j in -32..32 {
                let uv = Vec2::new(i as f32 + 0.37, j as f32 + 0.71) * 0.0008;
                let actual = level(uv.x, uv.y);
                if actual.abs() > 6 {
                    continue;
                }
                count += 1;
                for (k, (extent, width)) in [
                    (EXTENT, 512),
                    (EXTENT, 512),
                    (0.08, 256),
                    (approach::HALF, approach::WIDTH),
                ]
                .into_iter()
                .enumerate()
                {
                    let step = 2. * extent / (width - 1) as f32;
                    let q = uv / step - 0.5;
                    let f = q - q.floor();
                    let base = (q.floor() + 0.5) * step;
                    let sample = |x: f32, y: f32| {
                        if k == 3 {
                            let idx =
                                (q.floor() + Vec2::splat(width as f32 / 2.) + Vec2::new(x, y))
                                    .as_uvec2();
                            return image[4 * (idx.y as usize * width + idx.x as usize) + 3] as f32;
                        }
                        let h = level(base.x + x * step, base.y + y * step);
                        let a = if k == 0 {
                            h as f32 - 0.5
                        } else {
                            h as f32 + 0.5
                        };
                        (128. + a.clamp(-38.4, 38.4) * 250. / 80.).floor()
                    };
                    let h = |y| sample(0., y) * (1. - f.x) + sample(1., y) * f.x;
                    errors[k] +=
                        usize::from((h(0.) * (1. - f.y) + h(1.) * f.y < 127.5) != (actual < 0));
                }
            }
        }
    }
    eprintln!("shoreline samples {count}, errors {errors:?}");
    assert!(count > 500 && errors[3] * 3 < errors[1]);
}

#[test]
fn radial_entry_hits_the_same_voxel_as_orbit_across_planets() {
    use crate::space::{entry_fraction, handoff_dist};
    for pd in data::DEFAULT_PLANETS {
        let center = Vec3::from(pd.pos).as_dvec3();
        let r = f64::from(pd.radius + handoff_dist(pd));
        for n in [
            Vec3::X,
            Vec3::NEG_X,
            Vec3::Y,
            Vec3::NEG_Y,
            Vec3::Z,
            Vec3::NEG_Z,
            Vec3::ONE.normalize(),
            Vec3::new(1., 0., 1.).normalize(),
        ] {
            let patch = Patch::at(n, approach::HALF, 128.);
            for x in [55, 127, 128, 200] {
                for y in [60, 127, 128, 190] {
                    let d = patch
                        .normal(2. * x as f32 / 255. - 1., 2. * y as f32 / 255. - 1.)
                        .as_dvec3();
                    let expected = crate::cube::coordinates(d).floor();
                    let from = center + d * (r * 1.5);
                    let to = center + d * (r * 0.75);
                    let t = entry_fraction(from, to, center, r).unwrap();
                    let landed = crate::planet_scale::surface_coordinates(
                        (from.lerp(to, t) - center).normalize(),
                    );
                    assert_eq!(landed.floor(), expected);
                }
            }
        }
    }
}

// Verify the shoreline against generated chunk cells, independently of the
// height-to-water predicate used by the accuracy sweep. Include a real island
// small enough for the old 31-block sampling lattice to miss completely.
#[test]
fn small_island_is_present_in_the_voxels_and_approach_map() {
    use crate::data::ids;
    let g = WorldGen::new(11, data::biome_by_key("lush"));
    let water = |p: IVec2| {
        let c = g.gen_chunk_data(p.x.div_euclid(16), p.y.div_euclid(16));
        c[crate::world::lidx(p.x.rem_euclid(16), g.sea(), p.y.rem_euclid(16))] == ids::WATER
    };
    for n in [
        Vec3::X,
        Vec3::Y,
        Vec3::NEG_Y,
        Vec3::NEG_Z,
        Vec3::ONE.normalize(),
    ] {
        let patch = Patch::at(n, approach::HALF, 128.);
        let image = projected("lush", 11, &g, approach::WIDTH, Some(patch))
            .data
            .unwrap();
        let land = |x: usize, y: usize| image[(y * 256 + x) * 4 + 3] >= 128;
        let cell = |x: usize, y: usize| {
            let d = patch.normal(2. * x as f32 / 255. - 1., 2. * y as f32 / 255. - 1.);
            crate::cube::coordinates(d.as_dvec3()).floor().as_ivec2()
        };
        for y in 50..206 {
            for x in 50..206 {
                if !land(x, y) || !land(x + 1, y) {
                    continue;
                }
                let ring = (x - 3..=x + 3)
                    .flat_map(|i| [(i, y - 3), (i, y + 3)])
                    .chain((y - 2..=y + 2).flat_map(|j| [(x - 3, j), (x + 3, j)]));
                if ring.clone().any(|(i, j)| land(i, j)) {
                    continue;
                }
                let p = cell(x, y);
                assert!(!water(p));
                assert!(!water(cell(x + 1, y)));
                for (i, j) in ring {
                    assert!(water(cell(i, j)));
                }
                eprintln!("sampled island centre {p:?}");
                return;
            }
        }
    }
    panic!("missing small island");
}
