//! Replay each lode in the chunks that it intersects. Strike and dip are
//! chosen once per vein. Every step shares a face with the preceding block.
use super::*;
use ids::*;

const DEPOSITS: [(u8, f32, usize, i32, i32); 6] = [
    (COAL_ORE, 0.70, 8, 4, 40),
    (IRON_ORE, 0.62, 7, 3, 34),
    (COPPER_ORE, 0.62, 7, 3, 34),
    (TITANIUM_ORE, 0.26, 5, 2, 20),
    (GOLD_ORE, 0.17, 4, 2, 16),
    (URANIUM_ORE, 0.11, 4, 2, 12),
];

fn source(g: &WorldGen, cx: i32, cz: i32, mut visit: impl FnMut(i32, i32, i32, u8)) {
    for (id, frequency, extra, low, high) in DEPOSITS {
        // Keep resources independent so balancing coal does not move gold.
        let mut rng = hash2(cx, cz, 0x0DE500 + id as u32, g.seed);
        let rate = frequency * g.biome.ore_mul;
        let count = rate as usize + usize::from(rng.next() < rate.fract());
        for _ in 0..count {
            let mut x = rng.range(CHUNK as usize) as i32;
            let mut z = rng.range(CHUNK as usize) as i32;
            let mut y = low + rng.range((high - low) as usize) as i32;
            let (dx, dz) = [(1, 0), (-1, 0), (0, 1), (0, -1)][rng.range(4)];
            let side = if rng.next() < 0.5 { 1 } else { -1 };
            let dip = if rng.next() < 0.5 { 1 } else { -1 };
            for _ in 0..3 + rng.range(extra) {
                visit(x, y, z, id);
                match rng.range(6) {
                    0 if (low..high).contains(&(y + dip)) => y += dip,
                    1 | 2 => {
                        x += dz * side;
                        z += dx * side;
                    }
                    _ => {
                        x += dx;
                        z += dz;
                    }
                }
            }
        }
    }
}

pub(super) fn stamp(g: &WorldGen, cx: i32, cz: i32, blocks: &mut [u8; TERRAIN_CELLS]) {
    // At most ten steps, so only the immediate halo can contribute.
    for dz in -1..=1 {
        for dx in -1..=1 {
            let (sx, sz, turn) = crate::cube::tile(cx + dx, cz + dz);
            source(g, sx, sz, |x, y, z, id| {
                let (u, v) = crate::cube::index(x, z, (4 - turn) % 4);
                let (lx, lz) = (dx * CHUNK + u, dz * CHUNK + v);
                if (0..CHUNK).contains(&lx) && (0..CHUNK).contains(&lz) {
                    let rock = &mut blocks[lidx(lx, y, lz)];
                    if matches!(*rock, STONE | BASALT | ICE | RUST | REDBED | GRANITE) {
                        *rock = id;
                    }
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lodes_cross_every_border_without_mining_air_or_bedrock() {
        let g = WorldGen::new(11, data::biome_by_key("lush"));
        let mut crossed = [false; 4];
        let mut target = Box::new([STONE; TERRAIN_CELLS]);
        let mut empty = Box::new([AIR; TERRAIN_CELLS]);
        empty[..256].fill(BARRIER);
        stamp(&g, 0, 0, &mut empty);
        assert!(empty[..256].iter().all(|&v| v == BARRIER));
        assert!(empty[256..].iter().all(|&v| v == AIR));
        for i in -12..12 {
            source(&g, i, -3, |x, y, z, id| {
                let dx = x.div_euclid(CHUNK);
                let dz = z.div_euclid(CHUNK);
                let edge = match (dx, dz) {
                    (-1, 0) => 0,
                    (1, 0) => 1,
                    (0, -1) => 2,
                    (0, 1) => 3,
                    _ => return,
                };
                target.fill(STONE);
                stamp(&g, i + dx, -3 + dz, &mut target);
                let ore = target[lidx(x.rem_euclid(CHUNK), y, z.rem_euclid(CHUNK))];
                // An intersecting lode can take precedence.
                assert!(data::block_by_id(ore).ore);
                crossed[edge] |= ore == id;
            });
        }
        assert_eq!(crossed, [true; 4]);
    }
}
