//! Shared recessed trim and fasteners, with one readable function per panel.

use super::{Ramp, Rng, TS, Tile, dot, rect, swatch};

const STEEL: Ramp = [0x536371, 0x778996, 0x94a4ae, 0xa4b3bb, 0xbecad3];
const RECESS: u32 = 0x1d2b37;

fn panel(tile: &mut Tile, rng: &mut Rng, paint: Ramp) {
    // Tangential brush strokes. Limited wear on two edges instead of a
    // high-frequency gloss pattern across the entire panel.
    for y in 0..TS {
        rect(tile, 0, y, TS, 1, paint[2]);
        if rng.range(3) != 0 {
            rect(tile, rng.range(9), y, 3 + rng.range(5), 1, paint[3]);
        }
    }
    rect(tile, 0, 0, TS, 1, paint[4]);
    rect(tile, 0, 0, 1, TS, paint[3]);
    rect(tile, 0, 15, TS, 1, paint[1]);
    rect(tile, 15, 0, 1, TS, paint[0]);
    rect(tile, 10, 0, 2, 1, paint[3]);
    dot(tile, 0, 7, paint[4]);
    for x in [2, 13] {
        for y in [2, 12] {
            dot(tile, x, y, paint[0]);
            dot(tile, x, y + 1, paint[4]);
        }
    }
}

fn conveyor(tile: &mut Tile, bend: bool, amber: u32) {
    for y in 0..TS {
        for x in 0..TS {
            let lane = if bend {
                let a = 15 - x;
                let b = 15 - y;
                a.max(b) + (a.min(b) * 3) / 8
            } else {
                y
            };
            let tread = if bend { (x + 16 - y) % 5 } else { x % 4 };
            let color = match lane {
                0 | 15 => STEEL[1],
                1 | 14 => RECESS,
                2..=13 => [0x2e373c, 0x464f55, 0x424b50, 0x424b50, 0x3a444a][tread],
                _ => STEEL[0],
            };
            dot(tile, x, y, color);
        }
    }
    if bend {
        for i in 0..6 {
            rect(tile, 4 + i, 15 - i, 2, 1, amber);
        }
        rect(tile, 6, 9, 5, 2, amber);
        rect(tile, 9, 9, 2, 5, amber);
    } else {
        for x in [2, 10] {
            for y in 0usize..8 {
                rect(tile, x + y.min(7 - y), y + 4, 2, 1, amber);
            }
        }
    }
}

pub(super) fn paint(key: &str, tile: &mut Tile, rng: &mut Rng) {
    let blue = [
        0x202c39,
        0x2d3a49,
        swatch("metal_deep_blue_gray"),
        0x45566a,
        0x607589,
    ];
    let amber = swatch("energy_amber");
    let cyan = swatch("interact_cyan");
    if matches!(key, "belt" | "belt_turn") {
        conveyor(tile, key == "belt_turn", amber);
        return;
    }
    let light = matches!(key, "metal" | "wind_pole" | "miner_top" | "assembler_top");
    if matches!(key, "furnace_on" | "furnace_front") {
        // Toggling heat must not move wear or brush marks on the housing.
        panel(tile, &mut Rng::new(0xf04e), blue);
    } else {
        panel(tile, rng, if light { STEEL } else { blue });
    }
    match key {
        "metal" | "metal_dark" => {
            let trim = if light { STEEL } else { blue };
            for x in 5..11 {
                dot(tile, x, 2, trim[1]);
                dot(tile, x, 13, trim[3]);
            }
            for x in [3, 12] {
                rect(tile, x, 6, 1, 4, trim[1]);
            }
        }
        "wind_pole" => {
            rect(tile, 3, 0, 10, TS, 0xb8c6cb);
            rect(tile, 4, 0, 2, TS, 0xd6dddc);
            for y in [3, 11] {
                rect(tile, 7, y, 2, 1, STEEL[0]);
            }
        }
        "vent" => {
            rect(tile, 2, 4, 12, 8, RECESS);
            for y in [4, 7, 10] {
                rect(tile, 3, y, 10, 1, STEEL[1]);
                rect(tile, 3, y + 1, 10, 1, blue[3]);
            }
            rect(tile, 5, 2, 3, 1, blue[4]);
        }
        "furnace_on" | "furnace_front" => {
            for y in [2, 4] {
                rect(tile, 4, y, 8, 1, RECESS);
            }
            rect(tile, 2, 6, 12, 8, STEEL[0]);
            rect(tile, 3, 7, 10, 6, 0x23252b);
            for (i, height) in [2, 3, 2, 4, 5, 3, 2, 4, 3, 2].into_iter().enumerate() {
                if key == "furnace_on" {
                    rect(tile, 3 + i, 13 - height, 1, height, 0xe77127);
                    rect(tile, 3 + i, 14 - height, 1, height - 1, amber);
                    if height > 2 {
                        rect(tile, 3 + i, 12, 1, 1, 0xffe796);
                    }
                } else if i % 2 == 0 {
                    dot(tile, 3 + i, 12, blue[3]);
                }
            }
        }
        "lamp_on" => {
            // Leave a non-emitting cage around warm panels, including in
            // the B04 luminance-threshold mask. No baked bloom or halo.
            rect(tile, 2, 2, 12, 12, 0x996531);
            for x in [3, 9] {
                rect(tile, x, 3, 4, 10, 0xffd478);
                rect(tile, x + 1, 4, 2, 8, 0xffefb4);
            }
        }
        "barrier" => {
            for i in 3..13 {
                for x in [i, 15 - i] {
                    dot(
                        tile,
                        x,
                        i,
                        if (6..10).contains(&i) {
                            0x96dcff
                        } else {
                            0x4585ac
                        },
                    );
                }
            }
        }
        "solar_top" => {
            for y in [1, 8] {
                for x in [1, 6, 11] {
                    rect(tile, x, y, 4, 6, 0x16335d);
                    rect(tile, x + 1, y, 1, 6, 0x294d7d);
                    rect(tile, x, y + 2, 4, 1, 0x234576);
                    dot(tile, x + 1, y + 2, 0x4d77a9);
                }
            }
        }
        "reactor_side" | "refinery_side" => {
            let reactor = key == "reactor_side";
            for (x, tint, gleam) in [(4, 0xc66c28, amber), (9, 0x22858c, cyan)] {
                let (body, rim) = if reactor {
                    (0x4da15a, 0x9ae774)
                } else {
                    (tint, gleam)
                };
                rect(tile, x - 1, 2, 5, 12, RECESS);
                rect(tile, x, 3, 3, 10, body);
                rect(tile, x, 3, 1, 10, rim);
                for y in [4, 11] {
                    rect(tile, x - 1, y, 5, 1, STEEL[0]);
                }
            }
            if reactor {
                rect(tile, 6, 5, 4, 6, 0x5aba55);
                rect(tile, 7, 6, 2, 4, 0xaff283);
            }
        }
        "miner_top" | "assembler_top" | "medbay_top" => {
            rect(tile, 3, 3, 10, 10, RECESS);
            for (x, y) in [(4, 4), (4, 11), (11, 4), (11, 11)] {
                dot(tile, x, y, blue[4]);
            }
            match key {
                "miner_top" => {
                    for i in 4..12 {
                        dot(tile, i, i, amber);
                        dot(tile, 15 - i, i, amber);
                    }
                    rect(tile, 6, 6, 4, 4, STEEL[1]);
                    rect(tile, 7, 7, 2, 2, RECESS);
                }
                "assembler_top" => {
                    for i in [5, 10] {
                        rect(tile, 6, i, 4, 1, 0x267481);
                        rect(tile, i, 6, 1, 4, 0x267481);
                    }
                    rect(tile, 7, 7, 2, 2, cyan);
                }
                _ => {
                    rect(tile, 6, 4, 4, 8, 0x73dc9c);
                    rect(tile, 4, 6, 8, 4, 0x73dc9c);
                    rect(tile, 7, 7, 2, 2, 0xbaf4bb);
                }
            }
        }
        "launchpad_top" => {
            for i in 0..TS {
                if i % 4 < 2 {
                    for edge in [0, 15] {
                        dot(tile, i, edge, amber);
                        dot(tile, edge, i, amber);
                    }
                }
                let edge = i.min(15 - i);
                if edge >= 3 {
                    let rim = 3 + 5usize.saturating_sub(edge);
                    for j in [rim, 15 - rim] {
                        dot(tile, i, j, amber);
                        dot(tile, j, i, amber);
                    }
                }
            }
            rect(tile, 7, 7, 2, 2, amber);
        }
        _ => unreachable!("workshop surface {key}"),
    }
}
