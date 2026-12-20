//! A common host rock makes an exposed seam legible across block boundaries.
//! Each deposit has a distinct silhouette as well as a distinct hue.

use super::{DRIFT, Ramp, Rng, TS, Tile, clumps, dot, rect, swatch};

fn bedrock(tile: &mut Tile, rng: &mut Rng, rock: Ramp) {
    clumps(tile, rng, rock);
    for (x, bend) in DRIFT.into_iter().enumerate() {
        if !(5..=10).contains(&x) {
            dot(tile, x, 3 + bend, rock[1]);
            dot(tile, x, 4 + bend, rock[3]);
        }
        if (3..12).contains(&x) {
            dot(tile, x, 10 + bend, rock[3]);
            dot(tile, x, 11 + bend, if x < 7 { rock[0] } else { rock[1] });
        }
    }
    for (x, y) in [(11, 4), (10, 5), (9, 6), (9, 7), (8, 8), (8, 9)] {
        dot(tile, x, y, rock[0]);
        dot(tile, x + 1, y, rock[3]);
    }
}

// Each row is an authored slice of a mineral vein. Indices in the 5-tone
// ramp denote socket, shadow, body, secondary facet and glint respectively.
fn deposit(tile: &mut Tile, ramp: Ramp, rows: &[&str]) {
    for (y, row) in rows.iter().enumerate() {
        for (x, tone) in row.bytes().enumerate() {
            if tone != b' ' {
                dot(tile, x + 1, y + 1, ramp[(tone - b'0') as usize]);
            }
        }
    }
}

pub(super) fn paint(key: &str, tile: &mut Tile, rng: &mut Rng) {
    let stone = [
        0x605d5b,
        0x767372,
        swatch("rock_warm_gray"),
        0x99928a,
        0xada49b,
    ];
    match key {
        "basalt" => {
            bedrock(
                tile,
                rng,
                [0x212334, 0x2c303d, 0x383a46, 0x484952, 0x585762],
            );
            for (x, y) in [(5, 12), (6, 12), (7, 11), (9, 7), (10, 5)] {
                dot(tile, x, y, if x == 6 { 0xf5904c } else { 0xad5537 });
            }
        }
        "obsidian" => {
            clumps(
                tile,
                rng,
                [0x171423, 0x1f1a2a, 0x252232, 0x30283e, 0x433458],
            );
            for (x, y, length) in [(1, 8, 5), (5, 1, 4), (10, 7, 6)] {
                for i in 0..length {
                    dot(tile, x + i, y + i, if i == 1 { 0x927bb6 } else { 0x594983 });
                    dot(tile, x + i, y + i + 1, 0x15131f);
                }
            }
        }
        "rust" => {
            bedrock(
                tile,
                rng,
                [0x5f392e, 0x7e472e, 0x945537, 0xa96842, 0xbc8056],
            );
            for (x, y) in [(2, 4), (5, 9), (11, 6), (13, 12)] {
                dot(tile, x, y, 0xbba995);
                dot(tile, x + 1, y, 0x6d5142);
            }
        }
        "concrete" | "slab" => {
            let concrete = key == "concrete";
            let ramp = if concrete {
                [0x838b90, 0x91999f, 0x9ea6aa, 0xabb2b6, 0xbac3c7]
            } else {
                stone
            };
            clumps(tile, rng, ramp);
            rect(tile, 0, 0, TS, 1, ramp[4]);
            rect(tile, 0, 15, TS, 1, ramp[0]);
            if concrete {
                for x in [2, 13] {
                    for y in [3, 12] {
                        dot(tile, x, y, ramp[0]);
                        dot(tile, x, y + 1, ramp[3]);
                    }
                }
            } else {
                for x in [1, 6, 9, 13] {
                    dot(tile, x, 1, ramp[3]);
                    dot(tile, x + 1, 1, ramp[1]);
                }
                rect(tile, 3, 10, 6, 1, ramp[1]);
            }
        }
        "crystal" | "amber" => {
            let (matrix, facets) = if key == "crystal" {
                (
                    [0x113138, 0x17454c, 0x215960, 0x286974, 0x418c92],
                    [0x102e3d, 0x28788b, 0x44b3c1, 0x72dedb, 0xb9fff2],
                )
            } else {
                (
                    [0x99551c, 0xb87423, 0xcf9030, 0xe2ab46, 0xe8bd65],
                    [0x83451f, 0xac5918, 0xe39726, 0xffc74b, 0xffec9a],
                )
            };
            clumps(tile, rng, matrix);
            deposit(
                tile,
                facets,
                &[
                    "       4",
                    "      343",
                    "     34321",
                    "  3  33221",
                    " 432 32221",
                    " 432132211  4",
                    " 332132210 43",
                    "  3223210 4321",
                    "  132210 4321",
                    "   122103321",
                    "  3012102210",
                    " 43 0110100",
                    " 20  000",
                    " 0",
                ],
            );
        }
        _ => {
            bedrock(tile, rng, stone);
            match key {
                "coal_ore" => deposit(
                    tile,
                    [0x22212b, 0x302e37, 0x383740, 0x4d4d58, 0x666672],
                    &[
                        "",
                        " 3430",
                        " 32210   430",
                        " 02110  32210",
                        "  000   21110",
                        "       01000",
                        "    430",
                        "   32210",
                        "  0322210   30",
                        "  012110   210",
                        "   0000    00",
                        "       430",
                        "       010",
                    ],
                ),
                "iron_ore" => deposit(
                    tile,
                    [0x654839, 0xa46a4c, 0xce9975, 0xe3b08d, 0xf3d7b5],
                    &[
                        "",
                        "    430    3",
                        "   43210  210",
                        "   32210   0",
                        "    110",
                        " 43      4330",
                        " 210    432210",
                        " 00     321110",
                        "         0000",
                        "   4330",
                        "  432210   30",
                        "  32110   210",
                        "   000",
                    ],
                ),
                "copper_ore" => deposit(
                    tile,
                    [0x623c31, 0x984827, 0xcb632c, 0xf19450, 0xffbc78],
                    &[
                        "          32",
                        "   3     431",
                        "  320    320",
                        "   210  320  3",
                        "   13204310 32",
                        "    032210 21",
                        "      210320",
                        "  43  32110",
                        "  13232100",
                        "    210",
                        "   430   32",
                        "  320     10",
                        " 21",
                    ],
                ),
                "titanium_ore" => deposit(
                    tile,
                    [0x404e60, 0x6989a2, 0xa0bbce, 0xd3e4f1, 0xf6fcff],
                    &[
                        "         4",
                        "    4   43",
                        "   43  432",
                        "  432 4321",
                        "  321 321   4",
                        "  21 432   43",
                        "  1 4321  432",
                        "    321  4321",
                        "   421   321",
                        "  431   321",
                        "  32    21",
                        "  1    21",
                        "       1",
                    ],
                ),
                "uranium_ore" => deposit(
                    tile,
                    [0x30552c, 0x468831, 0x65c738, 0x99ef53, 0xd4ff93],
                    &[
                        "",
                        "  3       3",
                        " 343     320",
                        "  2   4   1",
                        "     343",
                        "    34321",
                        "   2322210",
                        "    12210  3",
                        "     010  343",
                        "  4   0    21",
                        " 343",
                        "  21    43",
                        "        20",
                    ],
                ),
                "gold_ore" => deposit(
                    tile,
                    [0x755329, 0xb77a20, 0xe6aa28, 0xffcf42, 0xffeb93],
                    &[
                        "",
                        "  43",
                        "  210   4430",
                        "       43210",
                        "    4332100",
                        "   32110",
                        "  210      43",
                        "  0       320",
                        "       43310",
                        "    4432100",
                        "  4332210",
                        "  21000   30",
                        "          1",
                    ],
                ),
                _ => {}
            }
        }
    }
}
