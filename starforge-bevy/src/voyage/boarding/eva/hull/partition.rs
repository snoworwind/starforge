//! Cluster the tiny fittings separately from the large shell panels.
//! A median of centroids alone tends to put a long strake in the same
//! leaf as the rivets, making a short cast walk both sides of the lock.
use super::{Face, Vec3};

#[derive(Clone, Copy)]
pub(super) struct Bounds {
    pub lo: Vec3,
    pub hi: Vec3,
    count: usize,
}

impl Bounds {
    const EMPTY: Self = Self {
        lo: Vec3::splat(f32::INFINITY),
        hi: Vec3::splat(f32::NEG_INFINITY),
        count: 0,
    };

    fn face([a, b, c]: Face) -> Self {
        Self {
            lo: a.min(b).min(c),
            hi: a.max(b).max(c),
            count: 1,
        }
    }

    pub fn enclosing(faces: &[Face]) -> Self {
        let mut bounds = Self::EMPTY;
        for &face in faces {
            bounds.add(Self::face(face));
        }
        bounds
    }

    fn add(&mut self, other: Self) {
        self.lo = self.lo.min(other.lo);
        self.hi = self.hi.max(other.hi);
        self.count += other.count;
    }

    fn cost(self) -> f32 {
        let size = self.hi - self.lo;
        (size.x * size.y + size.y * size.z + size.z * size.x) * self.count as f32
    }
}

// Fixed scratch space, no per-node allocation. Test the surface area
// heuristic on all three axes. Keep both children bounded even for
// malformed or heavily overlapping replacement meshes.
pub(super) fn split(faces: &mut [Face], bounds: Bounds) -> (usize, Bounds, Bounds) {
    let Bounds { lo, hi, .. } = bounds;
    const N: usize = 8;
    let size = hi - lo;
    let scale = Vec3::splat(N as f32 / 3.) / size.max(Vec3::splat(f32::EPSILON));
    let bin = |p: Vec3, axis: usize| ((p[axis] * scale[axis]) as usize).min(N - 1);
    let mut bins = [[Bounds::EMPTY; N]; 3];
    for &[a, b, c] in faces.iter() {
        let bounds = Bounds::face([a, b, c]);
        let center = (a - lo) + (b - lo) + (c - lo);
        for (axis, row) in bins.iter_mut().enumerate() {
            row[bin(center, axis)].add(bounds);
        }
    }
    let min_size = faces.len().div_ceil(16);
    let mut best = f32::INFINITY;
    let mut cut = None;
    for (axis, row) in bins.iter().enumerate() {
        let mut suffix = *row;
        for i in (1..N - 1).rev() {
            let next = suffix[i + 1];
            suffix[i].add(next);
        }
        let mut left = row[0];
        for i in 1..N {
            let right = suffix[i];
            if left.count >= min_size && right.count >= min_size {
                let cost = left.cost() + right.cost();
                if cost < best {
                    best = cost;
                    cut = Some((axis, i, left, right));
                }
            }
            left.add(row[i]);
        }
    }
    if let Some((axis, split, left, right)) = cut {
        let mid = left.count;
        let on_left = |[a, b, c]: Face| bin((a - lo) + (b - lo) + (c - lo), axis) < split;
        let mut j = mid;
        for i in 0..mid {
            if !on_left(faces[i]) {
                while !on_left(faces[j]) {
                    j += 1;
                }
                faces.swap(i, j);
                j += 1;
            }
        }
        // The bins already enclose the exact children. Reuse them
        // instead of rescanning every vertex at the next depth.
        return (mid, left, right);
    }
    let axis = size.max_position();
    let sum = |p: &Face| p[0][axis] + p[1][axis] + p[2][axis];
    let mid = faces.len() / 2;
    faces.select_nth_unstable_by(mid, |a, b| sum(a).total_cmp(&sum(b)));
    let (a, b) = faces.split_at(mid);
    (mid, Bounds::enclosing(a), Bounds::enclosing(b))
}
