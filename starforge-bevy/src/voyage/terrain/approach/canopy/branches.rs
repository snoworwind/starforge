//! Narrow phase in the mature plant's own east/up/south frame.
//! Keep one copy of the indexed mesh per touched plot, and reject whole
//! groups of shoots before transforming anything into the ship's frame.
use super::*;
use std::sync::{Arc, OnceLock};

pub(super) struct Plant {
    pub root: Vec3,
    pub bound: Cylinder,
    pub tree: vegetation::MatureTree,
    pub mesh: OnceLock<Arc<Branches>>,
    pub roots: OnceLock<Box<Branches>>,
    pub root_reach: f32,
}

#[derive(Clone, Copy)]
struct Face {
    index: [u16; 3],
    flex: u16,
    radius: f32,
}

#[derive(Clone, Copy)]
struct Node {
    low: Vec3,
    high: Vec3,
    end: u16,
    first: u16,
}

const PACKET: usize = 4;
const PARENT: u16 = u16::MAX;

pub(super) struct Branches {
    vertices: Vec<Vec3>,
    faces: Vec<Face>,
    nodes: Vec<Node>,
}

// Group consecutive facets of the same bough before partitioning. A
// golden-angle emission order alone would put shoots from every compass
// direction on both sides of almost every split.
fn partition(nodes: &mut Vec<Node>, packets: &mut [Node]) {
    if let [leaf] = packets {
        nodes.push(Node {
            end: u16::try_from(nodes.len() + 1).unwrap(),
            ..*leaf
        });
        return;
    }
    let mut parent = Node {
        first: PARENT,
        ..packets[0]
    };
    for p in &packets[1..] {
        parent.low = parent.low.min(p.low);
        parent.high = parent.high.max(p.high);
    }
    let extent = parent.high - parent.low;
    let axis = if extent.x > extent.y.max(extent.z) {
        0
    } else if extent.y > extent.z {
        1
    } else {
        2
    };
    let middle = packets.len() / 2;
    let key = |p: &Node| p.low[axis] + p.high[axis];
    packets.select_nth_unstable_by(middle, |a, b| key(a).total_cmp(&key(b)));
    let i = nodes.len();
    nodes.push(parent);
    let (left, right) = packets.split_at_mut(middle);
    partition(nodes, left);
    partition(nodes, right);
    nodes[i].end = u16::try_from(nodes.len()).unwrap();
}

impl Branches {
    // A diversion samples overlapping charts repeatedly. Reuse only
    // immutable root-relative geometry, keyed by the full mature plant,
    // never its geographic seed alone. Per-worker retention is bounded
    // to roughly 600 KiB, with no lookup after first contact in a chart.
    fn shared(tree: vegetation::MatureTree) -> Arc<Self> {
        type Entry = (vegetation::MatureTree, Arc<Branches>);
        thread_local! {
            static RECENT: RefCell<std::collections::VecDeque<Entry>> = RefCell::default();
        }
        RECENT.with(|slot| {
            let mut cache = slot.borrow_mut();
            if let Some((_, mesh)) = cache.iter().rev().find(|(key, _)| *key == tree) {
                return Arc::clone(mesh);
            }
            let mesh = Arc::new(Self::build(tree.contact_mesh(), tree.stem()));
            if cache.len() >= 16 {
                cache.pop_front();
            }
            cache.push_back((tree, Arc::clone(&mesh)));
            mesh
        })
    }

    fn build(mesh: Batch, stems: impl IntoIterator<Item = (Vec3, Vec3, f32)>) -> Self {
        // The stem has an open, buried base. Keep a solid centreline too,
        // for a restored ship whose cell is wholly within a bark ring.
        let mut vertices: Vec<_> = mesh.positions.into_iter().map(Vec3::from_array).collect();
        let mut faces = Vec::with_capacity(mesh.idx.len() / 3 + 3);
        for &tri in mesh.idx.as_chunks::<3>().0 {
            let flex = tri
                .map(|i| mesh.colors[i as usize][3])
                .into_iter()
                .fold(0., f32::max);
            // Match packed 6-bit wind weights. With gust <= 1.15 the
            // shader's bend and lift together move a free tip < 0.28 m.
            let flex = (flex.clamp(0., 1.) * 63.).round() as u16;
            faces.push(Face {
                index: tri.map(|i| u16::try_from(i).unwrap()),
                flex,
                radius: 0.,
            });
        }
        for (a, b, r) in stems {
            let i = u16::try_from(vertices.len()).unwrap();
            vertices.extend([a, b]);
            faces.push(Face {
                index: [i, i + 1, i],
                flex: 0,
                radius: r,
            });
        }
        let mut packets = Vec::with_capacity(faces.len().div_ceil(PACKET));
        for (i, chunk) in faces.chunks(PACKET).enumerate() {
            let mut low = Vec3::splat(f32::INFINITY);
            let mut high = Vec3::splat(f32::NEG_INFINITY);
            for f in chunk {
                // Axis-aligned padding in the hull can grow by sqrt(3)
                // in the plant frame at an arbitrary bank and heading.
                let span = Vec3::splat((f.radius + 0.28 * (f.flex as f32 / 63.).powi(2)) * 1.733);
                for j in f.index {
                    let p = vertices[j as usize];
                    low = low.min(p - span);
                    high = high.max(p + span);
                }
            }
            packets.push(Node {
                low,
                high,
                end: 0,
                first: u16::try_from(i * PACKET).unwrap(),
            });
        }
        let mut nodes = Vec::with_capacity(2 * packets.len() - 1);
        partition(&mut nodes, &mut packets);
        Self {
            vertices,
            faces,
            nodes,
        }
    }

    // Limit the requested lift at each individual branch. An existing
    // contact on the upper side may separate, but doesn't exempt the
    // next branch or even another shoot on this same bough.
    fn visit(&self, cast: &Cast, lift: Option<&mut f32>) -> bool {
        let mut lift = lift;
        let mut i = 0;
        while i < self.nodes.len() {
            let node = &self.nodes[i];
            if !cast.reaches(node) {
                i = usize::from(node.end);
                continue;
            }
            i += 1;
            if node.first == PARENT {
                continue;
            }
            let first = usize::from(node.first);
            for face in &self.faces[first..(first + PACKET).min(self.faces.len())] {
                let tri = face
                    .index
                    .map(|j| cast.inv * (self.vertices[j as usize] - cast.start));
                let extent = cast.half
                    + cast.wind * (face.flex * face.flex) as f32
                    + Vec3::splat(face.radius);
                let Some(t) = sweep(tri, extent, cast.motion, None) else {
                    continue;
                };
                let Some(free) = lift.as_deref_mut() else {
                    return true;
                };
                if t > 0. {
                    *free = free.min((t * cast.rise - 0.002).max(0.));
                } else {
                    // Compare vertical escape distances through the
                    // same facet. Translation through a convex obstacle
                    // gives a single closed interval of blocked heights.
                    let reach =
                        tri.iter().map(|p| p.length()).fold(0., f32::max) + extent.length() + 1.;
                    let vertical = cast.inv * Vec3::Y * reach;
                    let distance = |d: Vec3| {
                        sweep(tri.map(|p| p - d), extent, -d, None)
                            .map_or(reach, |u| (1. - u) * reach)
                    };
                    if distance(vertical) > distance(-vertical) + 0.0001 {
                        *free = 0.;
                    }
                }
                if *free <= 0. {
                    return true;
                }
            }
        }
        false
    }
}

struct Cast {
    start: Vec3,
    low: Vec3,
    high: Vec3,
    half: Vec3,
    inv: Quat,
    motion: Vec3,
    wind: Vec3,
    segment: Option<(Vec3, Vec3, Vec3)>,
    rise: f32,
}

impl Cast {
    fn reaches(&self, node: &Node) -> bool {
        if node.low.cmpgt(self.high).any() || node.high.cmplt(self.low).any() {
            return false;
        }
        // A diagonal diversion can cover an entire tree in X and Z while
        // missing most of its branches. Clip all three intervals to the
        // same time. A single-axis descent needs only the bounds above.
        if let Some((lo, hi, reciprocal)) = self.segment {
            let a = (node.low - hi) * reciprocal;
            let b = (node.high - lo) * reciprocal;
            return a.min(b).max_element() <= a.max(b).min_element() + 1e-6;
        }
        true
    }
}

impl Plant {
    pub(super) fn visit(
        &self,
        center: Vec3,
        half: Vec3,
        rot: Quat,
        travel: Vec3,
        forest: &Forest,
        mut lift: Option<&mut f32>,
    ) -> bool {
        let yaw = forest.yaw;
        let start = yaw * (center - self.root);
        let velocity = yaw * travel;
        let local = yaw * rot;
        let inv = local.inverse();
        let half = half + Vec3::splat(0.0001);
        let span = Column {
            center: Vec3::ZERO,
            half,
        }
        .span(local, 0.0001);
        let segment = if velocity
            .abs()
            .cmpgt(Vec3::splat(1e-6))
            .bitmask()
            .count_ones()
            > 1
        {
            // A nearly stationary component is already covered by the
            // broad test. Allow the small drift on either side as well.
            let inv = velocity
                .to_array()
                .map(|d| if d.abs() < 1e-6 { 1e12 } else { d.recip() });
            let wide = span + Vec3::splat(0.0001);
            Some((start - wide, start + wide, Vec3::from_array(inv)))
        } else {
            None
        };
        // At full gust the shader moves a tip by at most 0.26 m
        // horizontally and 0.095 m vertically. Project those limits
        // onto each hull axis, so a level descent does not reserve the
        // entire horizontal sway above or below a branch.
        let up = (inv * Vec3::Y).abs();
        let wind = Vec3::from_array(
            up.to_array()
                .map(|v| (0.26 * (1. - v * v).max(0.).sqrt() + 0.095 * v).min(0.28)),
        ) / (63. * 63.);
        let cast = Cast {
            start,
            low: start.min(start + velocity) - span,
            high: start.max(start + velocity) + span,
            half,
            wind,
            inv,
            motion: inv * velocity,
            segment,
            rise: travel.y,
        };
        if self
            .mesh
            .get_or_init(|| Branches::shared(self.tree))
            .visit(&cast, lift.as_deref_mut())
        {
            return true;
        }
        // Unlike the crown, buried edges and exposed ridges depend on
        // this chart. Sample them once, only for a path near the bole.
        if cast.low.xz().max(-cast.high.xz()).max_element() > self.root_reach {
            return false;
        }
        self.roots
            .get_or_init(|| {
                let origin = yaw * self.root;
                let mesh = self.tree.roots(|q| {
                    forest
                        .ground
                        .as_ref()
                        .map_or(0., |sample| sample(origin + Vec3::new(q.x, 0., q.y)))
                });
                Box::new(Branches::build(mesh, []))
            })
            .visit(&cast, lift)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chart_reuse_distinguishes_habits_with_the_same_seed() {
        let mut plants = vegetation::MatureTree::examples();
        let a = plants.next().unwrap();
        let b = plants.nth(7).unwrap();
        let cached = Branches::shared(a);
        assert!(!Arc::ptr_eq(&cached, &Branches::shared(b)));
        assert!(Arc::ptr_eq(&cached, &Branches::shared(a)));
        let bytes = cached.nodes.capacity() * size_of::<Node>()
            + cached.vertices.capacity() * size_of::<Vec3>()
            + cached.faces.capacity() * size_of::<Face>();
        eprintln!("sampled branch mesh bytes={bytes}");
        assert!(bytes < 48 * 1024);
    }

    #[test]
    fn escape_from_a_lower_fork_cannot_skip_the_next_one() {
        let geometry = Branches {
            vertices: [0., 1.5]
                .into_iter()
                .flat_map(|y| {
                    [
                        Vec3::new(-3., y, -3.),
                        Vec3::new(3., y, -3.),
                        Vec3::new(0., y, 3.),
                    ]
                })
                .collect(),
            faces: [[0, 1, 2], [3, 4, 5]]
                .map(|index| Face {
                    index,
                    flex: 0,
                    radius: 0.,
                })
                .into(),
            nodes: vec![Node {
                low: Vec3::splat(-3.),
                high: Vec3::splat(3.),
                first: 0,
                end: 1,
            }],
        };
        let free = |y| {
            let mut rise = 4.;
            let cast = Cast {
                start: Vec3::Y * y,
                low: Vec3::splat(-1.),
                high: Vec3::splat(5.),
                half: Vec3::splat(0.2),
                inv: Quat::IDENTITY,
                motion: Vec3::Y * rise,
                wind: Vec3::ZERO,
                segment: None,
                rise,
            };
            geometry.visit(&cast, Some(&mut rise));
            rise
        };
        assert_eq!(free(-0.1), 0.);
        assert!((free(0.1) - 1.198).abs() < 1e-5);
        assert_eq!(free(1.6), 4.);
    }
}
