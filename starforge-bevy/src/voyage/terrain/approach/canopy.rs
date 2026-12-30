//! Continuous canopy clearance in the launch site's transported frame.
//! The tree is sampled at its mature size, independent of render LOD.
//! The hull moves against the same tree throughout the entire sweep.
use super::*;
mod branches;
#[cfg(test)]
pub(super) mod oracle;
mod section;
use branches::Plant;
use section::Sweep;
use std::{cell::RefCell, collections::HashMap};

#[derive(Clone, Copy, Debug)]
struct Cylinder {
    axis: Vec2,
    bottom: f32,
    top: f32,
    radius: f32,
}

impl Cylinder {
    // For a translating box, first clip the travel interval against the
    // vertical extent. Its horizontal Minkowski sum with the tree is a
    // rounded rectangle, i.e. two strips and four circular corners.
    fn contact(self, start: Vec3, delta: Vec3, half: Vec3) -> bool {
        let mut t0 = 0.0_f32;
        let mut t1 = 1.0_f32;
        let clip = |x: f32, dx: f32, a: f32, b: f32, lo: &mut f32, hi: &mut f32| {
            if dx.abs() < 1e-8 {
                return x >= a && x <= b;
            }
            let u = (a - x) / dx;
            let v = (b - x) / dx;
            *lo = lo.max(u.min(v));
            *hi = hi.min(u.max(v));
            *lo <= *hi
        };
        if !clip(
            start.y,
            delta.y,
            self.bottom - half.y,
            self.top + half.y,
            &mut t0,
            &mut t1,
        ) {
            return false;
        }
        let q = start.xz() - self.axis;
        let d = delta.xz();
        let h = half.xz();
        let r = self.radius;
        if d == Vec2::ZERO {
            return (q.abs() - h).max(Vec2::ZERO).length_squared() <= r * r;
        }
        let strips = |width: Vec2| {
            let (mut a, mut b) = (t0, t1);
            clip(q.x, d.x, -width.x, width.x, &mut a, &mut b)
                && clip(q.y, d.y, -width.y, width.y, &mut a, &mut b)
        };
        if strips(h + Vec2::X * r) || strips(h + Vec2::Y * r) {
            return true;
        }
        for x in [-h.x, h.x] {
            for z in [-h.y, h.y] {
                let offset = q - Vec2::new(x, z);
                let t = (-offset.dot(d) / d.length_squared().max(1e-20)).clamp(t0, t1);
                if (offset + t * d).length_squared() <= r * r {
                    return true;
                }
            }
        }
        false
    }
}

// Geographic coordinates are identical for repeated visits to a seeded
// plot. Never cache relative root heights or observer-dependent LOD sizes.
type Key = ([u64; 3], u32, bool);
type Tree = (f64, vegetation::MatureTree, f32, f32);
fn tree(p: Position, n: DVec3, seed: u32, dominant: bool) -> Option<Tree> {
    thread_local! {
        static TREES: RefCell<HashMap<Key,Option<Tree>>> = RefCell::default();
    }
    TREES.with(|slot| {
        let mut cache = slot.borrow_mut();
        let key = (n.to_array().map(f64::to_bits), seed, dominant);
        if let Some(&shape) = cache.get(&key) {
            return shape;
        }
        if cache.len() >= 8192 {
            cache.clear();
        }
        let value = vegetation::mature_tree(p, n, seed, dominant).map(|(level, tree)| {
            let (top, radius, _, _) = tree.bounds();
            (level, tree, top, radius)
        });
        cache.insert(key, value);
        value
    })
}

#[derive(Default)]
pub(super) struct Forest {
    // Soil-contact volumes and the facet trees above them are separate:
    // a ship escaping an existing root overlap can still catch a limb.
    bounds: Vec<Cylinder>,
    plants: Vec<Plant>,
    ground: Option<Box<dyn Fn(Vec3) -> f32 + Send + Sync>>,
    yaw: Quat,
    top: f32,
    root_top: f32,
}
impl Forest {
    // The longest horizontal hull radius is <51 m. Allow 75 m for
    // overhanging branches, trunk inclination and root projection.
    const BAND: f32 = 126.;
    pub(super) fn survey(p: Position, level: f64, offset: Vec3) -> Self {
        Self::buffered(p, level, offset, 0.)
    }

    pub(super) fn buffered(p: Position, level: f64, offset: Vec3, roam: f32) -> Self {
        // A survey centred at flight altitude often has *all* its tops
        // below zero. Preserve that negative upper bound for early outs.
        let mut result = Self {
            top: f32::NEG_INFINITY,
            root_top: f32::NEG_INFINITY,
            ..default()
        };
        if p.body != 2 {
            return result;
        }
        let frame = p.frame().transpose();
        let yaw = Quat::from_rotation_y(-p.yaw);
        result.yaw = yaw.inverse();
        let base = p.up * (p.radius() + level);
        let chart = p.frame();
        // Return local relief relative to each tree's geological anchor.
        // Offsets are in the unyawed survey frame, never in hull axes.
        result.ground = Some(Box::new(move |v| {
            let world = base + chart * v.as_dvec3();
            let n = world.normalize();
            (n * (p.radius() + height(p.body, n)) - world).dot(p.up) as f32
        }));
        let distance = offset.length();
        let along = offset.xz().normalize_or_zero();
        for (pitch, layer, old) in [(23.8, 3, true), (7.25, 2, false)] {
            vegetation::plots(
                p,
                pitch,
                distance + Self::BAND + roam,
                layer,
                |n, q, _, seed| {
                    let q = (yaw * Vec3::new(q.x, 0., q.y)).xz();
                    let projection = along * q.dot(along).clamp(0., distance);
                    if q.distance_squared(projection) >= (Self::BAND + roam).powi(2) {
                        return true;
                    }
                    if let Some((elevation, plant, height, radius)) = tree(p, n, seed, old) {
                        let root = yaw * (frame * (n * (p.radius() + elevation) - base)).as_vec3();
                        // Discard distant plots only after accounting for the crown.
                        if root.xz().distance_squared(projection) <= (53. + roam + radius).powi(2) {
                            result.plant(root, plant, height, radius);
                        }
                    }
                    true
                },
            );
        }
        result
            .plants
            .sort_unstable_by(|a, b| b.bound.top.total_cmp(&a.bound.top));
        result
    }

    fn plant(&mut self, root: Vec3, tree: vegetation::MatureTree, height: f32, radius: f32) {
        let (base, _, r) = tree.stem()[0];
        // Solid flare around the buried end ring. The extended buttresses
        // and every higher span are resolved by their own geometry.
        let bottom = root.y + base.y - 2.12 * r;
        let flare = Cylinder {
            axis: root.xz(),
            bottom,
            top: root.y + 0.25 * r,
            radius: 2.12 * r,
        };
        self.root_top = self.root_top.max(flare.top);
        self.bounds.push(flare);
        // Include the rotated local safety box of each wind-loaded fan.
        let bound = Cylinder {
            axis: root.xz(),
            bottom: bottom.min(root.y - height),
            top: root.y + height + 0.4,
            radius: radius + 0.5,
        };
        self.top = self.top.max(bound.top);
        self.plants.push(Plant {
            root,
            bound,
            tree,
            mesh: default(),
            roots: default(),
            // The longest kapok toe reaches 7.36 radii. Also include
            // a crooked stem's displaced socket above the collar.
            root_reach: 8. * r + 0.12 * height,
        });
    }

    #[cfg(test)]
    pub(super) fn insert(&mut self, root: Vec3, height: f32, width: f32, floor: f32, stem: f32) {
        let axis = root.xz();
        let top = root.y + height;
        self.top = self.top.max(top);
        self.root_top = self.root_top.max(top);
        self.bounds.push(Cylinder {
            axis,
            bottom: root.y - 0.5,
            top: root.y + floor,
            radius: stem,
        });
        self.bounds.push(Cylinder {
            axis,
            bottom: root.y + floor,
            top,
            radius: width,
        });
    }

    pub(super) fn headroom(&self, variant: usize, origin: Vec3, rot: Quat, rise: f32) -> f32 {
        if self.bounds.is_empty() {
            return rise;
        }
        let mut free = rise;
        let mut visit = |col: Column, leaf: bool| {
            if leaf {
                free = self.lift(origin + rot * col.center, col, rot, free);
                (free <= 0.).then_some(())
            } else {
                // A broad cell may already overlap another branch. Never
                // exempt its descendants on the strength of that overlap.
                self.crosses(col, rot, origin, Vec3::Y * free, MARGIN + 0.012)
                    .then_some(())
            }
        };
        if shell::walk(variant, &mut visit).is_some() || jacks::walk(visit).is_some() {
            return 0.;
        }
        free
    }

    // Resolve upward escape one cylinder at a time. A pre-existing hull
    // overlap with a trunk cannot exempt its crown or another tree.
    pub(super) fn lift(&self, center: Vec3, col: Column, rotation: Quat, rise: f32) -> f32 {
        if self.bounds.is_empty() {
            return rise;
        }
        let pad = MARGIN + 0.011;
        let half = col.half + Vec3::splat(pad);
        let broad = col.span(rotation, pad + 0.0001);
        let bottom = center.y - broad.y;
        let top = center.y + broad.y;
        let mut clear = rise;
        let mut initial = None;
        for &tree in &self.bounds {
            if bottom > tree.top
                || top + clear < tree.bottom
                || !tree.contact(center, Vec3::Y * clear, broad)
            {
                continue;
            }
            let stationary =
                initial.get_or_insert_with(|| Sweep::new(center, half, rotation, Vec3::ZERO));
            if stationary.intersects(tree) {
                // Consider only the portion actually inside this trunk's
                // footprint. A raised *opposite* tip above the canopy
                // cannot justify pushing the lower tip up into it.
                let below = stationary.intersects(Cylinder {
                    bottom: bottom - 1.,
                    top: tree.bottom - 0.0002,
                    ..tree
                });
                let above = stationary.intersects(Cylinder {
                    bottom: tree.top,
                    top: top + 1.,
                    ..tree
                });
                if below && !above {
                    return 0.;
                }
                continue;
            }
            // The entire vertical sweep up to h is equivalent to pulling
            // the lower cap down by h. This monotone test still catches
            // thin crowns that lie strictly between the two endpoints.
            let hits = |h| {
                stationary.intersects(Cylinder {
                    bottom: tree.bottom - h,
                    ..tree
                })
            };
            if hits(clear) {
                let mut free = 0.;
                let mut stop = clear;
                for _ in 0..20 {
                    if stop - free < 0.0001 {
                        break;
                    }
                    let mid = 0.5 * (free + stop);
                    if hits(mid) {
                        stop = mid;
                    } else {
                        free = mid;
                    }
                }
                clear = (free - 0.002).max(0.);
            }
        }
        for plant in &self.plants {
            if bottom > plant.bound.top {
                break;
            }
            let travel = Vec3::Y * clear;
            if plant.bound.contact(center, travel, broad)
                && plant.visit(center, half, rotation, travel, self, Some(&mut clear))
            {
                return 0.;
            }
        }
        clear
    }

    pub(super) fn crosses(
        &self,
        col: Column,
        rot: Quat,
        start: Vec3,
        travel: Vec3,
        pad: f32,
    ) -> bool {
        if self.bounds.is_empty() {
            return false;
        }
        let center = rot * col.center + start;
        let half = col.span(rot, pad);
        if center.y + travel.y.min(0.) - half.y > self.top + 0.0001 {
            return false;
        }
        let middle = center.xz() + travel.xz() * 0.5;
        let extent = half.xz() + travel.xz().abs() * 0.5;
        // Share the corner trajectories between all plots that survive
        // the broad phase. Most high-altitude sweeps never build them.
        let mut shape = None;
        let broad = half + Vec3::splat(0.0001);
        let low = center.y + travel.y.min(0.) - broad.y;
        for plant in &self.plants {
            if low > plant.bound.top {
                break;
            }
            let tree = plant.bound;
            if (tree.axis - middle)
                .abs()
                .cmple(extent + Vec2::splat(tree.radius + 0.0001))
                .all()
                && tree.contact(center, travel, broad)
                && plant.visit(center, col.half + Vec3::splat(pad), rot, travel, self, None)
            {
                return true;
            }
        }
        low <= self.root_top
            && self.bounds.iter().any(|tree| {
                tree.top >= low
                    && (tree.axis - middle)
                        .abs()
                        .cmple(extent + Vec2::splat(tree.radius + 0.0001))
                        .all()
                    && tree.contact(center, travel, broad)
                    && shape
                        .get_or_insert_with(|| {
                            Sweep::new(center, col.half + Vec3::splat(pad), rot, travel)
                        })
                        .intersects(*tree)
            })
    }
}

pub(in crate::voyage) fn transfer_blocked(start: Position, offset: DVec3, variant: usize) -> bool {
    if start.body != 2 || start.altitude > 12_000. {
        return false;
    }
    let rotation = Quat::from_rotation_x(start.pitch);
    let sweep = Quat::from_rotation_y(-start.yaw) * offset.as_vec3();
    let forest = Forest::survey(start, start.altitude, sweep);
    // Great-circle chord versus tangent and frame transport add < 2 cm
    // over 216 m. Correct ground distance for altitude along the route.
    let travel = sweep * (1. + (start.altitude / start.radius()) as f32);
    shell::airborne(variant, |c| {
        forest.crosses(c, rotation, Vec3::ZERO, travel, MARGIN + 0.02)
    })
}

#[cfg(test)]
mod tests;
