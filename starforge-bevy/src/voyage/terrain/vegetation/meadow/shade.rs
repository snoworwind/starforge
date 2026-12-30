//! A shared model of light and litter below the actual tree crowns.
//! Build it before branch budgeting so the same habitat drives ground
//! pigment, the ground scan and the mix of living and fallen leaves.
use super::*;

#[derive(Clone, Copy)]
struct Crown {
    root: Vec2,
    offset: Vec2,
    // Affine basis of the crown, in reciprocal metres.
    side: Vec2,
    long: Vec2,
    inv_root: f32,
    // Source mask and gap depth are fixed per crown. Using a zero
    // or one lets the inner loop update both litter layers together.
    needle: f32,
    gap: f32,
}

// Smaller cells reduce point queries in dense stands. Keep the same
// 96 m extent and use the full crown ellipse at every resolution.
const SIDE: usize = 48;
const CELL: f32 = 4.0;
const EXTENT: f32 = CELL * SIDE as f32 * 0.5;

fn bin(p: Vec2) -> [usize; 2] {
    (p / CELL + 0.5 * SIDE as f32)
        .to_array()
        .map(|x| usize::from(x as u8).min(SIDE - 1))
}

pub(in crate::voyage::terrain::vegetation) struct Shade {
    cells: Vec<Vec<Crown>>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Habitat {
    shade: f32,
    drip: f32,
    pub(super) stem: f32,
    fall: [f32; 2],
}

impl Habitat {
    // Litter is mixed in gaps between conifer and broadleaf crowns.
    // Keep this roll on its own geographic stream. Close to an isolated
    // crown's outer rim, let its contribution fade into regional litter.
    pub(super) fn needle_fall(self, seed: u32) -> bool {
        if self.fall[1] <= 0. {
            return false;
        }
        let [leaf, needle] = self.fall.map(smooth);
        fate(seed ^ 0x89f3_b15e)() * (leaf + needle).max(0.08) < needle
    }

    pub(super) fn cover(self, stand: f32) -> f32 {
        // Gaps remain brighter than the regional average. Leaf fall
        // accumulates under both the outer drip line and the root flare.
        (0.47 * stand + 0.59 * self.shade + 0.14 * self.drip + 0.25 * self.stem).min(1.)
    }

    pub(super) fn moisture(self, local: f32, dry: f32) -> f32 {
        // Shelter slows evaporation. Rainfall is concentrated near
        // the edge of the foliage, with much less effect in dry scrub.
        let rain = (0.16 * self.shade + 0.27 * self.drip + 0.09 * self.stem) * (1. - dry);
        // On dry sites the trees draw water from the soil immediately
        // around their roots. A thin rain belt can still support herbs.
        let uptake = 0.18 * self.stem * smooth((dry - 0.23) / 0.61);
        (local + rain - uptake).clamp(-1., 1.)
    }
}

impl Shade {
    pub(in crate::voyage::terrain::vegetation) fn new(trees: &[Tree]) -> Self {
        let mut cells = vec![Vec::new(); SIDE * SIDE];
        for &tree in trees {
            let Some(space) = tree.footprint(EXTENT) else {
                continue;
            };
            // Tree::footprint adds the square of the projection on
            // cross to the ordinary circular distance. Store the same
            // ellipse as two projections for the lobes and drip line.
            let axis = space.cross.normalize() / space.radius;
            let crown = Crown {
                root: space.root,
                offset: space.offset,
                side: axis * (1. + space.cross.length_squared()).sqrt(),
                long: axis.perp(),
                inv_root: space.root_radius.powi(2).recip(),
                needle: f32::from(space.needles),
                gap: if space.needles { 0.46 } else { 1.12 },
            };
            let [left, top] =
                bin((space.root + space.offset - space.radius).min(space.root - space.root_radius));
            let [right, bottom] =
                bin((space.root + space.offset + space.radius).max(space.root + space.root_radius));
            for row in top..=bottom {
                for col in left..=right {
                    // Skip corners of the rectangular bounds that
                    // neither the outer crown nor the roots can touch.
                    // The small pad absorbs rounding at chart seams.
                    let center = (Vec2::new(col as f32, row as f32) + 0.5) * CELL - EXTENT;
                    let touches = |p: Vec2, radius: f32| {
                        let q = ((p - center).abs() - 0.5 * CELL).max(Vec2::ZERO);
                        q.length_squared() <= (radius + 0.002).powi(2)
                    };
                    if touches(space.root + space.offset, space.radius)
                        || touches(space.root, space.root_radius)
                    {
                        cells[row * SIDE + col].push(crown);
                    }
                }
            }
        }
        Self { cells }
    }

    #[inline]
    pub(super) fn sample(&self, p: Vec2) -> Habitat {
        let [x, z] = bin(p);
        // All crown coordinates are finite. Branchless comparisons
        // keep the cost of overlapping broadleaf and conifer sites low.
        let larger = |a: f32, b: f32| if a > b { a } else { b };
        let mut fall = [0_f32; 2];
        let mut first = 0_f32;
        let mut second = 0_f32;
        let mut stem = 0_f32;
        let mut drip = 0_f32;
        // Two layers intercept light. Taking the strongest two keeps
        // the result independent of planting and traversal order, even
        // when the stand is dense enough to overlap several times.
        for tree in &self.cells[z * SIDE + x] {
            // Subtract the common origin before the sub-metre offset.
            // A translated patch must retain the same crown gradient.
            let local = p - tree.root;
            let v = local - tree.offset;
            let u = v.dot(tree.side);
            let w = v.dot(tree.long);
            let ellipse = u * u + w * w;
            let base = 1. - local.length_squared() * tree.inv_root;
            stem = larger(base, stem);
            // Leaves fall past the open notches of the crown. Keep a
            // smooth, unbroken source field for litter in those bays.
            let weight = larger(1. - ellipse, base);
            let needle = weight * tree.needle;
            fall[0] = larger(weight - needle, fall[0]);
            fall[1] = larger(needle, fall[1]);
            // Four lobes follow the bole bearing. Indent the gaps
            // progressively toward the outer twigs. This only shortens
            // the ellipse, so neither a bin seam nor the tree's drawing
            // distance can truncate the rain belt.
            let d = ellipse + tree.gap * (u * w).powi(2) * (1. + 0.32 * u - 0.24 * w).max(0.);
            let edge = 1. - (d - 0.71).abs() * 3.45;
            drip = larger(edge, drip);
            let layer = larger(1. - d, base);
            let runner_up = if layer < first { layer } else { first };
            second = larger(runner_up, second);
            first = larger(layer, first);
        }
        let shade = smooth(first);
        let shade = shade + 0.64 * (1. - shade) * smooth(second);
        Habitat {
            shade,
            drip: smooth(drip) * (1. - 0.73 * shade),
            stem: smooth(stem),
            fall,
        }
    }

    // Applied only to the final material stream. The geological cache
    // and every placement or collision query keep their original input.
    // Retire the local field well inside the spatial index. Long views
    // then return to the continuous regional forest on the outer grid.
    pub(in crate::voyage::terrain::vegetation) fn stain(
        &self,
        ground: &mut Batch,
        blends: &[grid::Blend],
    ) {
        let mut delta = vec![0.; ground.ecology.len()];
        for ((([x, _, z], [height, cover]), color), change) in ground
            .positions
            .iter()
            .zip(&ground.ecology)
            .zip(&ground.colors)
            .zip(&mut delta)
        {
            let p = Vec2::new(*x, *z);
            let d2 = p.length_squared();
            let soil = color[3];
            if d2 >= EXTENT * EXTENT
                || *cover <= 0.
                || *height <= 4.
                || !(-0.70..=0.92).contains(&soil)
            {
                continue;
            }
            let local = self.sample(p);
            let forest = local.cover(*cover);
            // Negative values include seasonally damp woodland. Retire
            // the stain at the same low bank as plant_contact().
            let inland = smooth((*height - 4.) / 10.)
                * smooth((soil + 0.70) / 0.57)
                * (1. - smooth((soil - 0.71) / 0.21));
            let blend = 1. - smooth((d2.sqrt() - 31.) / (EXTENT - 31.));
            *change = (forest - *cover) * (blend * inland);
        }
        grid::blend_canopy(&mut delta, blends);
        for ([_, cover], change) in ground.ecology.iter_mut().zip(delta) {
            if change != 0. {
                *cover = (*cover + change).clamp(0., 1.);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crown_shade_is_independent_of_cell_boundaries_draw_order_and_lod() {
        let sample = |offset: Vec2, d, reverse| {
            let mut trees = [(-3., Species::Spruce), (4., Species::Oak)].map(|(x, kind)| {
                let q = offset + Vec2::X * x;
                Tree::new(Vec3::new(q.x, 70., q.y), 84731, kind, 0.74, d, true)
            });
            if reverse {
                trees.reverse();
            }
            let shade = Shade::new(&trees);
            [-3., -2., 0., 4., 21.].map(|x| {
                let a = shade.sample(offset + Vec2::X * x);
                (a.shade, a.needle_fall(72))
            })
        };
        let floor = sample(Vec2::ZERO, 0., false);
        assert_eq!(floor[0], (1., true));
        assert_eq!(floor[3], (1., false));
        assert_eq!(floor[4], (0., false));
        assert_eq!(sample(Vec2::new(7.5, -8.), 450., true), floor);
        assert_eq!(sample(Vec2::new(-61., 61.), 59., true), floor);
    }

    #[test]
    fn the_second_canopy_layer_darkens_gaps_and_mixes_fallen_leaves() {
        let tree = |kind, seed, d: f32| {
            let place = |q: Vec2| Tree::new(Vec3::new(q.x, 43., q.y), seed, kind, 1., 0., true);
            let c = place(Vec2::ZERO).footprint(EXTENT).unwrap();
            place(-c.offset - c.cross.perp().normalize() * c.radius * d.sqrt())
        };
        let oak = tree(Species::Oak, 32, 0.5);
        let pine = tree(Species::StonePine, 76, 0.5);
        let oak_only = Shade::new(&[oak]).sample(Vec2::ZERO);
        let pine_only = Shade::new(&[pine]).sample(Vec2::ZERO);
        let mixed = Shade::new(&[oak, pine]).sample(Vec2::ZERO);
        assert!(mixed.shade > oak_only.shade.max(pine_only.shade) + 0.1);
        assert!(mixed.shade < 0.9);
        let sample = |a: Habitat| (0..4096).filter(|&seed| a.needle_fall(seed)).count();
        assert_eq!(sample(oak_only), 0);
        assert_eq!(sample(pine_only), 4096);
        assert!((1880..2200).contains(&sample(mixed)));
        let mut last = 4096;
        for i in 0..=10 {
            let pine = tree(Species::StonePine, 76, 0.1 * i as f32);
            let pair = Shade::new(&[oak, pine]).sample(Vec2::ZERO);
            assert_eq!(pair, Shade::new(&[pine, oak]).sample(Vec2::ZERO));
            let count = sample(pair);
            assert!(count <= last);
            last = count;
        }
        assert_eq!(last, 0);
    }

    #[test]
    fn drought_reverses_the_moisture_gradient_close_to_the_roots() {
        let oak = Tree::new(Vec3::ZERO, 184, Species::Oak, 0.81, 0., true);
        let stand = Shade::new(&[oak]);
        let trunk = stand.sample(Vec2::ZERO);
        let gap = stand.sample(Vec2::splat(27.));
        assert!(trunk.moisture(0., 0.25) > gap.moisture(0., 0.25));
        assert!(trunk.moisture(0., 0.93) < gap.moisture(0., 0.93));
        assert_eq!(trunk.moisture(-1., 1.), -1.);
        assert_eq!(trunk.moisture(1., 0.), 1.);
    }

    #[test]
    fn overlapping_drip_lines_are_stable_across_geographic_bins() {
        let stand = |shift: Vec2, reverse: bool| {
            let mut trees = [
                Species::Spruce,
                Species::Aspen,
                Species::Oak,
                Species::StonePine,
            ]
            .map(|kind| {
                let c = Vec2::new((kind as u32 % 3) as f32 - 1., 1.) + shift;
                Tree::new(Vec3::new(c.x, 40., c.y), 56, kind, 0.95, 0., true)
            });
            if reverse {
                trees.reverse();
            }
            Shade::new(&trees)
        };
        let anchor = Vec2::new(41., -6.);
        let a = stand(Vec2::ZERO, false);
        let b = stand(anchor, true);
        for i in -44..=44 {
            for j in -44..=44 {
                let p = Vec2::new(i as f32, j as f32) * 0.25;
                let h = a.sample(p);
                assert_eq!(h, b.sample(p + anchor));
                for x in [h.shade, h.drip, h.stem, h.cover(0.79), h.moisture(0.7, 0.1)] {
                    assert!((0.0..=1.).contains(&x));
                }
            }
        }
    }

    #[test]
    fn clipped_bins_match_the_full_crown_list_at_outer_grid_seams() {
        let trees = [
            (73.5, -87., Species::Kapok),
            (80., -76., Species::Cypress),
            (97., -77., Species::Oak),
            (72., -95., Species::Spruce),
        ]
        .map(|(x, z, kind)| Tree::new(Vec3::new(x, 0., z), 31, kind, 0.88, 0., true));
        let clipped = Shade::new(&trees);
        let all: Vec<_> = trees
            .iter()
            .map(|t| {
                Shade::new(std::slice::from_ref(t))
                    .cells
                    .into_iter()
                    .flatten()
                    .next()
                    .unwrap()
            })
            .collect();
        let full = Shade {
            cells: vec![all; SIDE * SIDE],
        };
        for i in 0..=144 {
            for j in 0..=144 {
                let p = Vec2::new(EXTENT - 0.25 * i as f32, 0.25 * j as f32 - EXTENT);
                assert_eq!(clipped.sample(p), full.sample(p));
            }
        }
    }

    #[test]
    fn ground_pigment_tracks_gaps_without_altering_geology_or_coastal_masks() {
        let tree = Tree::new(Vec3::ZERO, 79, Species::Oak, 0.74, 0., true);
        let shade = Shade::new(&[tree]);
        let mut ground = Batch::default();
        for (x, height, cover, soil) in [
            (0., 42., 0.48, 0.22),
            (24., 42., 0.48, 0.22),
            (0., 42., 0.48, -0.23),
            (95.999, 42., 0.48, 0.22),
            (97., 42., 0.48, 0.22),
            (-10., 42., -0.7, 0.3),
            (0., 43., 0.4, -0.8),
            (0., 43., 0.4, 1.7),
            (0., 3., 0.4, 0.4),
            (0., 43., 0.4, 0.99),
        ] {
            ground.positions.push([x, height, 0.]);
            ground.ecology.push([height, cover]);
            ground.colors.push([0.1, 0.2, 0.3, soil]);
        }
        let old = ground.ecology.clone();
        let pos = ground.positions.clone();
        let colors = ground.colors.clone();
        shade.stain(&mut ground, &[]);
        assert!(ground.ecology[0][1] > 0.95 && ground.ecology[1][1] < 0.3);
        assert!(ground.ecology[2][1] > 0.7);
        assert!((ground.ecology[3][1] - old[3][1]).abs() < 1e-6);
        assert_eq!(ground.ecology[4..], old[4..]);
        assert_eq!(pos, ground.positions);
        assert_eq!(colors, ground.colors);
        assert!(ground.ecology.iter().zip(old).all(|(a, b)| a[0] == b[0]));
    }

    #[test]
    fn rain_collects_below_elliptical_crown_edges_at_every_detail_level() {
        let tree = |distance| Tree::new(Vec3::ZERO, 184, Species::Oak, 0.82, distance, true);
        let space = tree(0.).footprint(EXTENT).unwrap();
        let center = space.root + space.offset;
        let axis = space.cross.perp().normalize() * space.radius;
        let p = center + axis * 0.71f32.sqrt();
        let shade = Shade::new(&[tree(0.)]);
        let edge = shade.sample(p);
        let gap = shade.sample(Vec2::splat(42.));
        assert_eq!(edge, Shade::new(&[tree(390.)]).sample(p));
        assert!(edge.drip > 0.7 && edge.moisture(0., 0.1) > gap.moisture(0., 0.1) + 0.17);
        assert!(edge.moisture(0., 0.1) > edge.moisture(0., 0.8));
        assert!(
            shade.sample(center + axis.perp() * 0.95).shade
                < shade.sample(center + axis * 0.95).shade
        );
    }
}
