//! Art for the shipping 16×16 cells. Shape and relief share the same pixels:
//! B04 derives normals and roughness from linear albedo luminance. Keep broad
//! planes quiet, and reserve the largest steps for cuts, seams and inclusions.

use super::{Painter, Pixel, Rng, TS};

mod botany;
mod geology;
mod workshop;

type Tile = [Pixel; TS * TS];
type Ramp = [u32; 5];

// The palette literals are opaque sRGB, never floats in shader color space.
const fn rgb(color: u32) -> Pixel {
    [(color >> 16) as u8, (color >> 8) as u8, color as u8, 255]
}

fn swatch(key: &str) -> u32 {
    let [r, g, b] = crate::art::BASE_PALETTE
        .iter()
        .find(|color| color.key == key)
        .expect("B01 surface swatch")
        .srgb;
    u32::from_be_bytes([0, r, g, b])
}

/// Wrap details across the seam of a repeating block, not into the next cell.
fn dot(tile: &mut Tile, x: usize, y: usize, color: u32) {
    tile[(y % TS) * TS + x % TS] = rgb(color);
}

fn rect(tile: &mut Tile, x: usize, y: usize, w: usize, h: usize, color: u32) {
    debug_assert!(x + w <= TS && y + h <= TS);
    for row in y..y + h {
        let start = row * TS + x;
        tile[start..start + w].fill(rgb(color));
    }
}

/// Periodic, quantized interpolation on a 4×4 lattice. One seed per clump,
/// not 256 unrelated speckles. No sample, heap buffer or asset per block.
fn clumps(tile: &mut Tile, rng: &mut Rng, ramp: Ramp) {
    let field: [usize; 16] = std::array::from_fn(|_| rng.range(9));
    let colors = ramp.map(rgb);
    for y in 0..TS {
        let row = y / 4 * 4;
        let v = y % 4;
        for x in 0..TS {
            let col = x / 4;
            let u = x % 4;
            let blend = |i: usize| field[i + col] * (4 - u) + field[i + (col + 1) % 4] * u;
            let value = blend(row) * (4 - v) + blend((row + 4) % 16) * v;
            tile[y * TS + x] = colors[(value + 12) / 32];
        }
    }
}

pub(super) fn paint(key: &str, tile: &mut Tile, rng: &mut Rng, classic: Painter) {
    match key {
        "grass_top" | "grass_side" | "alien_top" | "alien_side" | "redmoss_top"
        | "redmoss_side" | "murk_top" | "murk_side" | "snow_top" | "snow_side" => {
            ground_cover(key, tile, rng);
        }
        "dirt" | "gravel" | "ash" | "sand" | "salt" | "ice" => sediment(key, tile, rng),
        "stone" | "basalt" | "obsidian" | "rust" | "crystal" | "amber" | "slab" | "concrete"
        | "coal_ore" | "iron_ore" | "copper_ore" | "gold_ore" | "titanium_ore" | "uranium_ore" => {
            geology::paint(key, tile, rng);
        }
        "log_side" | "log_top" | "planks" | "storage_top" | "chest_side" => wood(key, tile, rng),
        "metal" | "metal_dark" | "wind_pole" | "vent" | "miner_top" | "assembler_top"
        | "solar_top" | "medbay_top" | "reactor_side" | "refinery_side" | "furnace_front"
        | "furnace_on" | "lamp_on" | "barrier" | "launchpad_top" | "belt" | "belt_turn" => {
            workshop::paint(key, tile, rng)
        }
        "glow_shroom" | "sodium_plant" | "oxygen_plant" | "carbon_fern" | "leaves" | "mush_cap"
        | "mush_stem" | "hive" => botany::paint(key, tile, rng),
        "glass" => {
            // A very light pane, narrow beveled frame and broken glints.
            tile.fill([162, 218, 223, 12]);
            for i in 0..TS {
                tile[i] = [207, 238, 245, 182];
                tile[i * TS] = [162, 208, 220, 168];
                tile[15 * TS + i] = [86, 135, 158, 160];
                tile[i * TS + 15] = [80, 123, 143, 143];
            }
            for (x, y) in [(1, 1), (1, 14), (14, 1), (14, 14)] {
                dot(tile, x, y, 0x7195a2);
            }
            for (x, y, alpha) in [
                (2, 5, 45),
                (3, 4, 87),
                (4, 3, 114),
                (5, 2, 47),
                (6, 4, 48),
                (5, 5, 30),
                (10, 13, 40),
                (11, 12, 54),
                (12, 11, 69),
            ] {
                tile[y * TS + x] = [242, 255, 255, alpha];
            }
        }
        "water" => {
            // One neutral ripple map serves oceans, brine and lava. The
            // biome's water_tint is carried by the mesh in all three cases.
            let ripple = [0x969699, 0x9ea0a3, 0xa6a9ac, 0xb0b3b6, 0xbfc2c5];
            for y in 0..TS {
                for (x, drift) in DRIFT.iter().enumerate() {
                    let row = (y + drift) % TS;
                    let depth = [2, 1, 1, 2, 3, 3, 2, 2, 1, 1, 2, 2, 3, 3, 2, 2][row];
                    dot(tile, x, y, ripple[depth]);
                }
            }
            for (x, y) in [(1, 3), (4, 2), (8, 12), (11, 11), (14, 4)] {
                dot(tile, x, y, ripple[4]);
                dot(tile, x + 1, y, ripple[3]);
            }
        }
        _ => classic(tile, rng),
    }
}

const SOIL: Ramp = [0x684831, 0x795337, 0x885f3f, 0x966b45, 0xa77c55];
const DRIFT: [usize; 16] = [1, 1, 2, 2, 2, 1, 1, 0, 0, 0, 1, 1, 1, 0, 0, 1];

fn sediment(key: &str, tile: &mut Tile, rng: &mut Rng) {
    let ramp = match key {
        "sand" => [0xc3ac79, 0xd3bd88, 0xdecf98, 0xe7dba7, 0xf2e7b5],
        "gravel" => [0x686361, 0x787575, 0x8c8883, 0xa09b96, 0xb0aba3],
        "ash" => [0x423e41, 0x514e50, 0x5e5957, 0x6a625d, 0x7b6b5b],
        "salt" => [0xc0cad4, 0xd6dfe5, 0xe6ebed, 0xedf2f2, 0xfcfcf7],
        "ice" => [0x79b3d5, 0x8ec6e4, 0xa6d5ed, 0xb6dff3, 0xdaf1fa],
        _ => SOIL,
    };
    clumps(tile, rng, ramp);
    match key {
        "ice" => {
            // Two depths of fracture and trapped air. No white noise across
            // the polished planes; it would also become normal-map glitter.
            for (y, x) in [2, 3, 4, 4, 4, 5, 6, 7, 8, 8, 9, 10, 10, 11, 12, 13]
                .into_iter()
                .enumerate()
            {
                dot(tile, x, y, ramp[3]);
                dot(tile, x + 1, y, if y < 7 { ramp[4] } else { ramp[1] });
            }
            for (x, y) in [(3, 10), (4, 12), (12, 4), (13, 3)] {
                dot(tile, x, y, ramp[4]);
                dot(tile, x, y + 1, ramp[1]);
            }
        }
        "sand" | "ash" => {
            for (x, bend) in DRIFT.into_iter().enumerate() {
                if !(7..=11).contains(&x) {
                    dot(tile, x, 2 + bend, ramp[3]);
                    dot(tile, x, 3 + bend, ramp[1]);
                }
                if (4..13).contains(&x) {
                    dot(tile, x, 10 + bend, ramp[3]);
                }
            }
            for _ in 0..6 {
                dot(tile, rng.range(TS), rng.range(TS), ramp[rng.range(2) * 4]);
            }
        }
        _ => {
            let gravel = key == "gravel";
            for _ in 0..if gravel { 24 } else { 10 } {
                let (x, y) = (rng.range(TS), rng.range(TS));
                let wide = gravel || rng.range(3) == 0;
                dot(tile, x, y, ramp[if wide { 4 } else { 3 }]);
                dot(tile, x + 1, y, ramp[if wide { 3 } else { 1 }]);
                if wide {
                    dot(tile, x + 1, y + 1, ramp[0]);
                    dot(tile, x, y + 1, ramp[1]);
                    if gravel {
                        dot(tile, x + 2, y + 1, ramp[1]);
                    }
                }
            }
        }
    }
}

fn ground_cover(key: &str, tile: &mut Tile, rng: &mut Rng) {
    let (kind, face) = key.split_once('_').expect("cover has a top or side");
    let (cover, earth) = match kind {
        "alien" => (
            [0x643a92, 0x8048b8, 0x975ac8, 0xb170db, 0xd99af2],
            [0x4c335f, 0x5c3d70, 0x6e4a8a, 0x815595, 0x925fa2],
        ),
        "murk" => (
            [0x103d38, 0x174b43, 0x20584b, 0x2b7160, 0x45ae88],
            [0x312f2c, 0x403a33, 0x4b4339, 0x564d40, 0x625a46],
        ),
        "redmoss" => ([0x802f2a, 0x983b32, 0xb24d39, 0xc46145, 0xe78760], SOIL),
        "snow" => ([0xc3d5e6, 0xd6e3ef, 0xe8eff6, 0xf1f6fa, 0xfafcff], SOIL),
        _ => ([0x35643a, 0x43793d, 0x548845, 0x679b4a, 0x90b95e], SOIL),
    };
    let snow = kind == "snow";
    // A cross-section of the snowpack shows compressed blue-grey firn.
    // Exposing brown dirt on each step striped an entire alpine face.
    if snow && face == "side" {
        clumps(
            tile,
            rng,
            [0x9eb4ce, 0xafc4db, 0xc6d6e8, 0xd6e3ef, 0xe4ecf5],
        );
        for (x, bend) in DRIFT.into_iter().enumerate() {
            for y in 0..=2 + bend {
                dot(tile, x, y, cover[2]);
            }
            dot(tile, x, 10 + bend, 0xb4c7db);
        }
        return;
    }
    clumps(tile, rng, cover);
    if face == "side" {
        let mut soil = [[0; 4]; TS * TS];
        clumps(&mut soil, rng, earth);
        for (x, bend) in DRIFT.into_iter().enumerate() {
            // Scalloped cap, thin root mat, occasional longer roots. Only
            // the side gets the section cut, never a frame on the top face.
            let base = 3 + bend + usize::from(rng.range(4) == 0);
            for y in base..TS {
                tile[y * TS + x] = soil[y * TS + x];
            }
            dot(tile, x, base - 1, cover[0]);
            dot(tile, x, base, earth[0]);
            if rng.range(4) == 0 {
                dot(tile, x, base, cover[1]);
                dot(tile, x, base + 1, earth[4]);
                dot(tile, x + 1, 1, cover[3]);
            }
            if rng.range(2) == 0 {
                dot(tile, x, 8 + rng.range(7), earth[4]);
            }
        }
    } else if snow {
        for (x, bend) in DRIFT.into_iter().enumerate().take(11).skip(2) {
            dot(tile, x, 6 + bend, cover[3]);
            dot(tile, x, 7 + bend, cover[4]);
        }
    } else {
        // Stagger tufts rather than scattering isolated high-contrast dots.
        for (i, (x, y)) in [
            (1, 2),
            (7, 0),
            (12, 3),
            (4, 5),
            (10, 7),
            (15, 9),
            (2, 12),
            (7, 10),
            (10, 14),
        ]
        .into_iter()
        .enumerate()
        {
            let x = x + rng.range(2);
            dot(tile, x, y + 1, cover[1]);
            dot(tile, x + 1, y, cover[4]);
            match kind {
                "redmoss" => {
                    dot(tile, x + 2, y + 1, cover[3]);
                    dot(tile, x + 1, y + 1, cover[3]);
                }
                "alien" => {
                    dot(tile, x + 2, y + 1, cover[3]);
                    dot(tile, x + 1, y + 2, cover[0]);
                }
                "murk" if i % 3 == 0 => dot(tile, x + 1, y, 0x88ffce),
                _ => {
                    dot(tile, x, y, cover[3]);
                    dot(tile, x + 2, y + 1, cover[0]);
                }
            }
        }
    }
}

fn wood(key: &str, tile: &mut Tile, rng: &mut Rng) {
    let oak = [0x684529, 0x865c36, swatch("wood_warm"), 0xbe915a, 0xd2ad72];
    if key == "log_top" {
        for y in 0..TS {
            for x in 0..TS {
                let dx = x.abs_diff(7);
                let dy = y.abs_diff(8);
                let radius = dx.max(dy) * 2 + dx.min(dy);
                let ink = if x == 0 || x == 15 || y == 0 || y == 15 {
                    oak[rng.range(2)]
                } else if radius < 3 || (x > 10 && y == x - 4) {
                    oak[0]
                } else {
                    oak[[1, 2, 3, 4, 3][radius % 5]]
                };
                dot(tile, x, y, ink);
            }
        }
        return;
    }
    if key == "log_side" {
        let bark = [0x473327, 0x573e2c, 0x694c31, 0x795937, 0x91693e];
        for y in 0..TS {
            for x in 0..TS {
                let shift = DRIFT[(y + x / 5) % TS] / 2;
                let grain = [0, 3, 3, 2, 1, 2, 4, 2, 0, 2, 3, 2, 1, 3, 2, 2][(x + shift) % TS];
                dot(tile, x, y, bark[if rng.range(9) == 0 { 2 } else { grain }]);
            }
        }
        for (y, x) in [7, 6, 6, 6, 7].into_iter().enumerate() {
            dot(tile, x, y + 5, bark[0]);
            dot(tile, 15 - x, y + 5, bark[4]);
        }
        return;
    }
    // Quarter-sawn boards: long fibres, staggered end joints and dark pins.
    for (board, join) in [3, 11, 6, 14].into_iter().enumerate() {
        let y = board * 4;
        rect(tile, 0, y, TS, 3, oak[2]);
        rect(tile, 0, y + 3, TS, 1, oak[0]);
        for x in 0..TS {
            if rng.range(5) != 0 {
                dot(tile, x, y, oak[3]);
            }
            if (x + board * 3) % 9 < 4 {
                dot(tile, x, y + 2, oak[1]);
            }
        }
        rect(tile, join, y, 1, 3, oak[0]);
        dot(tile, join + 2, y + 1, oak[1]);
    }
    if key != "planks" {
        for (edge, strap) in [(0, 2), (15, 13)] {
            rect(tile, edge, 0, 1, TS, oak[0]);
            rect(tile, 0, edge, TS, 1, oak[0]);
            rect(tile, strap, 1, 1, 14, 0x564438);
        }
        if key == "chest_side" {
            rect(tile, 0, 7, TS, 1, 0x483629);
            rect(tile, 6, 5, 4, 5, 0x514335);
            rect(tile, 7, 5, 2, 4, 0xc2c9c5);
            rect(tile, 7, 7, 2, 1, 0x766957);
        }
    }
}
