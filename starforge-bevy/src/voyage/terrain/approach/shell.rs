//! Geometry baked from the full-size glTF shell, in hull coordinates.
//! Root columns keep the coarse 4 m pitch. Only a possible hit follows
//! the local quadtree down to clipped, outward-rounded 50 cm cells.
//! No heap work, recursion or mesh reads on subsequent sweeps.
use super::*;
use std::sync::OnceLock;

const WIDTH: usize = 112;
const ROWS: usize = 160;
const STRIDE: usize = WIDTH * ROWS * 4;
const DATA: &[u8; 4 * STRIDE] = include_bytes!("hulls.bin");
const ROOT: usize = 8;
const EMPTY: Column = Column {
    center: Vec3::ZERO,
    half: Vec3::ZERO,
};

// A moving box expressed in the axes of the midpoint orientation. Sweep
// its centre along the chord between the two actual endpoint centres.
// Each corner's own chord lies inside that translated box if its extent
// contains both endpoint offsets. Only the curvature remains to be added.
pub(super) struct Chord {
    first: (Vec3, Quat),
    last: (Vec3, Quat),
    opening: Mat3,
    closing: Mat3,
    bend: Vec3,
    skin: f32,
}

impl Chord {
    pub(super) fn new(
        first: (Vec3, Quat),
        last: (Vec3, Quat),
        rotation: Quat,
        bend: Vec3,
        skin: f32,
    ) -> Self {
        let inverse = rotation.inverse();
        Self {
            first,
            last,
            opening: Mat3::from_quat(inverse * first.1).abs(),
            closing: Mat3::from_quat(inverse * last.1).abs(),
            bend,
            skin,
        }
    }

    pub(super) fn cast(&self, col: Column) -> (Column, Vec3, Vec3) {
        let start = self.first.0 + self.first.1 * col.center;
        let end = self.last.0 + self.last.1 * col.center;
        let extent = col.half + Vec3::splat(self.skin);
        let radius = (col.center.abs() + extent).length();
        let half = (self.opening * extent).max(self.closing * extent) + radius * self.bend;
        (
            Column {
                center: Vec3::ZERO,
                half,
            },
            start,
            end - start,
        )
    }
}

struct Node {
    shape: Column,
    // First index outside this subtree. Empty quadrants consume no space.
    end: usize,
}

fn build(
    nodes: &mut Vec<Node>,
    bytes: &[u8],
    x: usize,
    z: usize,
    size: usize,
) -> Option<(i16, i16)> {
    let at = nodes.len();
    let (low, high) = if size == 1 {
        let i = (z * WIDTH + x) * 4;
        let lo = i16::from_le_bytes([bytes[i], bytes[i + 1]]);
        let hi = i16::from_le_bytes([bytes[i + 2], bytes[i + 3]]);
        if lo > hi {
            return None;
        }
        nodes.push(Node {
            shape: EMPTY,
            end: at + 1,
        });
        (lo, hi)
    } else {
        nodes.push(Node {
            shape: EMPTY,
            end: 0,
        });
        let step = size / 2;
        let mut low = i16::MAX;
        let mut high = i16::MIN;
        for dz in [0, step] {
            for dx in [0, step] {
                if let Some((bottom, top)) = build(nodes, bytes, x + dx, z + dz, step) {
                    low = low.min(bottom);
                    high = high.max(top);
                }
            }
        }
        if low > high {
            nodes.pop();
            return None;
        }
        (low, high)
    };
    let r = size as f32 * 0.25;
    // A small numerical guard at each level keeps rounded parent
    // bounds outside both the children and the baked centimetre limits.
    let shape = Column {
        center: Vec3::new(
            x as f32 * 0.5 - 28. + r,
            (low + high) as f32 * 0.005,
            z as f32 * 0.5 - 40. + r,
        ),
        half: Vec3::new(r, (high - low) as f32 * 0.005 + size as f32 * 0.00001, r),
    };
    nodes[at] = Node {
        shape,
        end: nodes.len(),
    };
    Some((low, high))
}

fn tree(variant: usize) -> &'static [Node] {
    static MODELS: [OnceLock<Box<[Node]>>; 4] = [const { OnceLock::new() }; 4];
    let model = variant.min(3);
    MODELS[model].get_or_init(|| {
        let mut nodes = Vec::with_capacity(WIDTH * ROWS);
        let bytes = &DATA[model * STRIDE..(model + 1) * STRIDE];
        for z in (0..ROWS).step_by(ROOT) {
            for x in (0..WIDTH).step_by(ROOT) {
                build(&mut nodes, bytes, x, z, ROOT);
            }
        }
        nodes.into_boxed_slice()
    })
}

// The callback must use a containment-preserving test at interior nodes.
// Return a witness only from the leaf that actually intersected. A rock
// in a coarse column need not be the obstacle touching its children.
pub(super) fn contact<T>(
    variant: usize,
    mut inspect: impl FnMut(Column) -> Option<T>,
) -> Option<T> {
    walk(variant, |col, _| inspect(col))
}

// For a reduction, an interior hit permits descent but must not itself
// tighten the bound. Only a leaf has enough information to do that.
pub(super) fn walk<T>(
    variant: usize,
    mut inspect: impl FnMut(Column, bool) -> Option<T>,
) -> Option<T> {
    let nodes = tree(variant);
    let mut i = 0;
    while i < nodes.len() {
        let node = &nodes[i];
        if let Some(hit) = inspect(node.shape, node.end == i + 1) {
            i += 1;
            if i == node.end {
                return Some(hit);
            }
        } else {
            i = node.end;
        }
    }
    None
}

pub(super) fn airborne(variant: usize, mut hit: impl FnMut(Column) -> bool) -> bool {
    contact(variant, |col| hit(col).then_some(())).is_some() || jacks::blocked(hit)
}

#[cfg(test)]
pub(super) fn leaves(variant: usize) -> impl Iterator<Item = Column> {
    tree(variant)
        .iter()
        .enumerate()
        .filter_map(|(i, n)| (n.end == i + 1).then_some(n.shape))
}

#[cfg(test)]
pub(super) fn roots(variant: usize) -> impl Iterator<Item = Column> {
    let nodes = tree(variant);
    let mut i = 0;
    std::iter::from_fn(move || {
        let n = nodes.get(i)?;
        i = n.end;
        Some(n.shape)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_baked_cell_is_reachable_and_nested_inside_its_parent() {
        for model in 0..4 {
            let nodes = tree(model);
            let mut visited = vec![false; WIDTH * ROWS];
            for (i, n) in nodes.iter().enumerate() {
                assert!((i + 1..=nodes.len()).contains(&n.end));
                let c = n.shape;
                if n.end == i + 1 {
                    assert_eq!(c.half.x, 0.25);
                    let x = ((c.center.x + 28.) * 2.) as usize;
                    let z = ((c.center.z + 40.) * 2.) as usize;
                    assert!(!std::mem::replace(&mut visited[z * WIDTH + x], true));
                }
                for child in &nodes[i + 1..n.end] {
                    let r = child.shape;
                    assert!(child.end <= n.end);
                    assert!(((r.center - c.center).abs() + r.half).cmple(c.half).all());
                }
            }
            let bytes = &DATA[model * STRIDE..(model + 1) * STRIDE];
            for (raw, found) in bytes.as_chunks::<4>().0.iter().zip(visited) {
                let low = i16::from_le_bytes([raw[0], raw[1]]);
                let high = i16::from_le_bytes([raw[2], raw[3]]);
                assert_eq!(low <= high, found);
            }
            let mut count = 0;
            let clear = contact::<()>(model, |_| {
                count += 1;
                None
            });
            assert!(clear.is_none());
            assert_eq!(count, roots(model).count());
            assert!(count * 40 < leaves(model).count());
        }
    }

    #[test]
    fn an_empty_bow_corner_does_not_obstruct_the_adjacent_skin() {
        // x=7.75 is in the coarse bow envelope but beyond the actual
        // starboard skin on these three models. The miner has a drill here.
        for model in 0..3 {
            let needle = |x| Vec3::new(x, 0., -38.25);
            let under = |c: Column, x| {
                let d = (needle(x) - c.center).abs();
                d.x < c.half.x && d.z < c.half.z
            };
            assert!(roots(model).any(|c| under(c, 7.75)));
            assert!(contact(model, |c| under(c, 7.75).then_some(())).is_none());
            assert!(contact(model, |c| under(c, 5.75).then_some(())).is_some());
        }
    }
}
