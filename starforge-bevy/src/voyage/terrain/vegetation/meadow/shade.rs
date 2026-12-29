//! A shared model of light and litter below the actual tree crowns.
//! Build it before branch budgeting so the same habitat drives ground
//! pigment, the ground scan and the mix of living and fallen leaves.
use super::*;

#[derive(Clone, Copy)]
struct Crown {
    root: Vec2,
    offset: Vec2,
    cross: Vec2,
    inv_area: f32,
    inv_root: f32,
    needles: bool,
}

const SIDE: usize = 24;
const CELL: f32 = 8.;
const EXTENT: f32 = CELL * SIDE as f32 * 0.5;

fn bin(p: Vec2) -> [usize; 2] {
    (p / CELL + 0.5 * SIDE as f32)
        .to_array()
        .map(|x| (x as usize).min(SIDE - 1))
}

pub(in crate::voyage::terrain::vegetation) struct Shade {
    cells: Vec<Vec<Crown>>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Habitat {
    shade: f32,
    drip: f32,
    pub(super) stem: f32,
    pub(super) needles: bool,
}

impl Habitat {
    pub(super) fn cover(self, stand: f32) -> f32 {
        // Gaps remain brighter than the regional average. Leaf fall
        // accumulates under both the outer drip line and the root flare.
        (0.47 * stand + 0.59 * self.shade + 0.14 * self.drip + 0.25 * self.stem).min(1.)
    }

    pub(super) fn moisture(self, local: f32, dry: f32) -> f32 {
        // Shelter slows evaporation. Rainfall is concentrated near
        // the edge of the foliage, with much less effect in dry scrub.
        let rain = (0.16 * self.shade + 0.27 * self.drip + 0.09 * self.stem) * (1. - dry);
        (local + rain).clamp(-1., 1.)
    }
}

impl Shade {
    pub(in crate::voyage::terrain::vegetation) fn new(trees: &[Tree]) -> Self {
        let mut cells = vec![Vec::new(); SIDE * SIDE];
        for &tree in trees {
            let Some(space) = tree.footprint(EXTENT) else {
                continue;
            };
            let crown = Crown {
                root: space.root,
                offset: space.offset,
                cross: space.cross,
                inv_area: space.radius.powi(2).recip(),
                inv_root: space.root_radius.powi(2).recip(),
                needles: space.needles,
            };
            let [left, top] =
                bin((space.root + space.offset - space.radius).min(space.root - space.root_radius));
            let [right, bottom] =
                bin((space.root + space.offset + space.radius).max(space.root + space.root_radius));
            for row in top..=bottom {
                for col in left..=right {
                    cells[row * SIDE + col].push(crown);
                }
            }
        }
        Self { cells }
    }

    pub(super) fn sample(&self, p: Vec2) -> Habitat {
        let [x, z] = bin(p);
        let mut shade = [0_f32; 2];
        let mut stem = 0_f32;
        let mut drip = 0_f32;
        // Maxima are order-independent. Adding contributions would turn
        // both a double canopy and a single dense crown into a hard disk.
        for tree in &self.cells[z * SIDE + x] {
            // Subtract the common origin before the sub-metre offset.
            // A translated patch must retain the same crown gradient.
            let local = p - tree.root;
            let v = local - tree.offset;
            let d = (v.length_squared() + v.dot(tree.cross).powi(2)) * tree.inv_area;
            let base = 1. - local.length_squared() * tree.inv_root;
            stem = stem.max(base);
            // Reach zero inside the ellipse used to populate the bins.
            drip = drip.max(1. - (d - 0.71).abs() * 3.45);
            let value = &mut shade[usize::from(tree.needles)];
            *value = value.max((1. - d).max(base));
        }
        let [broad, needles] = shade;
        let shade = smooth(broad.max(needles));
        Habitat {
            shade,
            drip: smooth(drip) * (1. - 0.73 * shade),
            stem: smooth(stem),
            needles: needles > broad,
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
                (a.shade, a.needles)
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
