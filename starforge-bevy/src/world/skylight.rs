//! Static sky access for terrain faces. Evaluated on the meshing worker,
//! independent of the player's position, time of day and exposure.
use super::{ChunkNeighborhood as Hood, FACE_UV_STEPS};
use crate::data;
use std::collections::VecDeque;

const W: usize = Hood::W;
const AREA: usize = Hood::LAYER;
const BLOCKED: u8 = 255;
const OPEN: u8 = 240;
const LOSS: u8 = 48;
const RIM: usize = 2;
pub(super) const REACH: usize = (OPEN as usize - 1) / LOSS as usize + RIM;

// Compact lookup for the hot scan. Unlike FULL_CUBE, partial opaque
// solids (e.g. machines) still block skylight.
const MASK: [u8; 256] = {
    let mut mask = [0; 256];
    let mut index = 0;
    while index < data::BLOCKS.len() {
        let b = &data::BLOCKS[index];
        if b.id != data::ids::AIR && b.solid && !b.transparent && !b.liquid {
            mask[b.id as usize] = BLOCKED;
        }
        index += 1;
    }
    mask
};

pub(super) struct Skylight(Vec<u8>);

impl Skylight {
    pub fn build(hood: &Hood) -> Self {
        let mut levels = vec![0; hood.cells.len()];
        let mut roof = [0; AREA];
        // The bottom padding must never provide a path under bedrock.
        levels[..AREA].fill(BLOCKED);
        // Traverse contiguous layers. No block descriptor loads or index
        // division per voxel, and the all-air top padding needs no lookup.
        for (y, (cells, layer)) in hood
            .cells
            .as_chunks::<AREA>()
            .0
            .iter()
            .zip(levels.as_chunks_mut::<AREA>().0)
            .enumerate()
            .skip(1)
            .take(hood.cells.len() / AREA - 2)
        {
            for c in 0..AREA {
                let mask = MASK[cells[c] as usize];
                layer[c] = mask;
                if mask == BLOCKED {
                    roof[c] = y;
                }
            }
        }
        let height = levels.len() / AREA;
        let mut queue = VecDeque::new();
        // Only the boundary between a sky column and a covered one needs
        // flooding. A narrow shaft admits less light as its rim recedes.
        for c in 0..AREA {
            let mut rim = [0; 4];
            let x = c % W;
            let z = c / W;
            for (d, (stride, count)) in [
                (1, W - 1 - x),
                (-1, x),
                (W as isize, W - 1 - z),
                (-(W as isize), z),
            ]
            .into_iter()
            .enumerate()
            {
                for step in 1..=count.min(RIM) {
                    let top = roof[c.wrapping_add_signed(stride * step as isize)];
                    if top > roof[c] {
                        rim[d] = top;
                        break;
                    }
                }
            }
            let edge = rim.into_iter().max().unwrap_or(0);
            for y in roof[c] + 1..height {
                let i = y * AREA + c;
                levels[i] = if y > edge {
                    OPEN
                } else {
                    let mut sum = 0.0;
                    for top in rim {
                        let depth = (top + 1).saturating_sub(y) as f32;
                        sum += 1.0 / (1.0 + (depth / 3.0).powi(2));
                    }
                    queue.push_back(i);
                    (sum * (OPEN as f32 / 4.0)).round() as u8
                };
            }
        }
        // Six-connected propagation allows bounced light around corners
        // without admitting light diagonally through a sealed shell.
        while let Some(i) = queue.pop_front() {
            let next = levels[i].saturating_sub(LOSS);
            if next == 0 {
                continue;
            }
            let mut visit = |j: usize| {
                if levels[j] < next {
                    levels[j] = next;
                    queue.push_back(j);
                }
            };
            if i % W > 0 {
                visit(i - 1);
            }
            if i % W < W - 1 {
                visit(i + 1);
            }
            if i % AREA >= W {
                visit(i - W);
            }
            if i % AREA < AREA - W {
                visit(i + W);
            }
            visit(i - AREA);
            if i / AREA + 1 < height {
                visit(i + AREA);
            }
        }
        Self(levels)
    }

    pub fn corners(&self, i: usize, face: usize) -> [u8; 4] {
        let center = self.0[i];
        if center == BLOCKED {
            return [0; 4];
        }
        let (u, v) = FACE_UV_STEPS[face];
        let sample = |step| self.0[i.wrapping_add_signed(step)];
        [(-u, -v), (u, -v), (-u, v), (u, v)].map(|(a, b)| {
            // Shared vertices use the same four cells on both sides of a seam.
            // Do not sample through a closed diagonal corner.
            let edges = [sample(a), sample(b)];
            let mut sum = center as u32;
            let mut count = 1;
            if edges != [BLOCKED; 2] {
                for value in [edges[0], edges[1], sample(a + b)] {
                    if value != BLOCKED {
                        sum += value as u32;
                        count += 1;
                    }
                }
            }
            (sum * 255 / (count * OPEN as u32)) as u8
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{data::ids, world::World};

    #[test]
    fn light_at_a_distant_window_crosses_a_chunk_seam_and_stops_when_sealed() {
        let mut world = World::new(4, "lush", 2);
        let y = 180;
        // Window in the west wall, two cells before the seam. Observer
        // stands at x=30 beyond the camera sky search radius.
        for x in 14..=32 {
            for z in 4..=8 {
                for h in 0..=4 {
                    let shell = x == 14 || x == 32 || z == 4 || z == 8 || h == 0 || h == 4;
                    world.set(x, y + h, z, if shell { ids::STONE } else { ids::AIR });
                }
            }
        }
        let sample = |world: &World, cx: i32, x: i32| {
            let hood = Hood::capture(world, world.get_chunk(cx, 0).unwrap());
            let i = Hood::idx(
                (x - hood.x0 + Hood::PAD as i32) as usize,
                (y + 3) as usize,
                Hood::PAD + 6,
            );
            Skylight::build(&hood).corners(i, 2)
        };
        assert_eq!(sample(&world, 1, 16), [0; 4]);
        for c in world.chunks.values_mut() {
            c.dirty = false;
        }
        world.set(14, y + 2, 6, ids::GLASS);
        assert!(world.get_chunk(1, 0).unwrap().dirty);
        let window = sample(&world, 0, 14);
        let left = sample(&world, 0, 15);
        let right = sample(&world, 1, 16);
        assert!(window[0] > left[0] && left[0] > right[0] && right[0] > 0);
        assert_eq!(left[1], right[0]);
        assert_eq!(sample(&world, 1, 30), [0; 4]);
        world.set(14, y + 2, 6, ids::STONE);
        assert_eq!(sample(&world, 1, 16), [0; 4]);
    }

    #[test]
    fn sky_mask_matches_block_definitions() {
        for id in 0..=u8::MAX {
            let b = data::block_by_id(id);
            assert_eq!(
                MASK[id as usize] == BLOCKED,
                id != ids::AIR && b.solid && !b.transparent && !b.liquid,
                "id {id}"
            );
        }
    }

    #[test]
    fn fully_open_sky_uses_the_entire_vertex_range() {
        let light = Skylight(vec![OPEN; AREA * 3]);
        assert_eq!(light.corners(AREA + W + 1, 2), [255; 4]);
    }
}
