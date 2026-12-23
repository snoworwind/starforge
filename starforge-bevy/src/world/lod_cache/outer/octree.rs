//! Sparse surface voxel octree. A leaf references the entire vertical span
//! under a roof voxel. Morton prefixes give contiguous child ranges, so the
//! tree needs no pointers, empty nodes or expansion of solid interiors.
use super::{Feature, Prism};
fn morton(x: u8, y: u16, z: u8) -> u32 {
    let mut code = 0;
    for bit in 0..9 {
        let octant = ((u32::from(x) >> bit) & 1)
            | (((u32::from(y) >> bit) & 1) << 1)
            | (((u32::from(z) >> bit) & 1) << 2);
        code |= octant << (bit * 3);
    }
    code
}
pub(super) fn select(boxes: &[Feature]) -> [Prism; 8] {
    let mut leaves = Vec::new();
    for (i, f) in boxes.iter().enumerate() {
        for x in f.lo[0]..=f.hi[0] {
            for z in f.lo[1]..=f.hi[1] {
                leaves.push((morton(x, f.top, z), i));
            }
        }
    }
    leaves.sort_unstable();
    let mut out = [Prism::default(); 8];
    let mut used = 0;
    // Breadth first. One actual span per occupied node before refining
    // neighbours. Select a span once even if it crosses octant boundaries.
    let mut nodes = vec![leaves.as_slice()];
    let mut next = Vec::new();
    let mut winners = Vec::new();
    for depth in (0..=9).rev() {
        for node in nodes.drain(..) {
            let candidate = node
                .iter()
                .map(|&(_, i)| boxes[i])
                .filter(|&f| !out[..used].contains(&Prism::pack(f)))
                .max_by_key(|f| score(*f));
            let Some(f) = candidate else { continue };
            winners.push(f);
            if depth > 0 && node.iter().any(|p| p.1 != node[0].1) {
                let shift = (depth - 1) * 3;
                next.extend(node.chunk_by(|a, b| a.0 >> shift == b.0 >> shift));
            }
        }
        winners.sort_unstable_by_key(|f| std::cmp::Reverse(score(*f)));
        for f in winners.drain(..) {
            let child = Prism::pack(f);
            if !out[..used].contains(&child) {
                out[used] = child;
                used += 1;
                if used == 8 {
                    return out;
                }
            }
        }
        std::mem::swap(&mut nodes, &mut next);
        if nodes.is_empty() {
            break;
        }
    }
    out
}
fn score(f: Feature) -> (u32, u16) {
    let w = u32::from(f.hi[0] - f.lo[0] + 1);
    let d = u32::from(f.hi[1] - f.lo[1] + 1);
    let h = if f.bottom == 0 {
        1
    } else {
        u32::from(f.top - f.bottom + 1)
    };
    (w * d + (w + d) * h, f.top)
}
