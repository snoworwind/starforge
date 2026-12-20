//! Paired cutout quads meet at columns 7–8. Keep roots there, with clear
//! negative space around each crown so its silhouette also reads in the HUD.
use super::{Ramp, Rng, TS, Tile, clumps, dot, rgb};

/// Bottom-aligned pattern. Lowercase is foliage, digits are the flower or
/// fruit, and spaces leave the underlying tile untouched.
fn sprig(tile: &mut Tile, stem: Ramp, crown: Ramp, rows: &[&str]) {
    for (y, row) in rows.iter().enumerate() {
        for (x, mark) in row.bytes().enumerate() {
            let color = match mark {
                b' ' => continue,
                b'a'..=b'e' => stem[(mark - b'a') as usize],
                b'0'..=b'4' => crown[(mark - b'0') as usize],
                _ => unreachable!("unknown botanical swatch"),
            };
            assert!(x < TS);
            tile[(TS - rows.len() + y) * TS + x] = rgb(color);
        }
    }
}

const LEAF: Ramp = [0x183927, 0x28603c, 0x49813b, 0x80b54c, 0xb3d65d];

pub(super) fn paint(key: &str, tile: &mut Tile, rng: &mut Rng) {
    match key {
        "sodium_plant" => sprig(
            tile,
            LEAF,
            [0x9c521f, 0xd88722, 0xffbf30, 0xffdc53, 0xfff5bb],
            &[
                "       43",
                "    43 321 34",
                "    321221231",
                "  4322233322213",
                "   21234443210",
                "    123444321",
                "   32123332121",
                "   01 12211 10",
                "     dc11bc",
                "  ed  cdca  dd",
                "  ddc  db edca",
                "   ccb db cca",
                "    abcdcba",
                "      bca",
                "       ba",
            ],
        ),
        "oxygen_plant" => sprig(
            tile,
            [0x153a35, 0x1a5f50, 0x26815e, 0x59b578, 0xb3d992],
            [0x85253d, 0xb43340, 0xe94745, 0xff7963, 0xffcf96],
            &[
                "         3",
                "        432",
                "       34121",
                "    3  32321",
                "   432  121  3",
                "  34121  c  432",
                "  32221  b 31221",
                "   110  dc  210",
                "    c   db  cb",
                "    bdc db dc",
                " e   accdbcba",
                " ddc   db   ed",
                "  cdcc db edca",
                "    abccbcca",
                "      cba",
                "       ba",
            ],
        ),
        "carbon_fern" => sprig(
            tile,
            LEAF,
            [0x124235, 0x157249, 0x3d9850, 0x7eba4c, 0xcae774],
            &[
                "       4",
                "      432",
                "       31",
                "    43  d 34",
                "     32 d220",
                "      1dc1",
                "  433  db  334",
                "   321 db 321",
                "     012c10",
                " 432  1db   34",
                "  322  db 321",
                "    010cb10",
                "  43  1cb  34",
                "   320 cb 21",
                "     01cb10",
                "       ba",
            ],
        ),
        "glow_shroom" => sprig(
            tile,
            [0x123736, 0x22504d, 0x458375, 0x66bca6, 0xb9ecbb],
            [0x17475b, 0x217878, 0x2cb590, 0x70ebbc, 0xd2fff1],
            &[
                "       333",
                "     3432232",
                "    432232221",
                "   32222221121",
                "   12323333210",
                "    034444410",
                "      0edb",
                "       ecb",
                "   32  dca",
                "  3421 cba",
                " 123321cb  32",
                "  3440 db 3421",
                "   ec  cb 0430",
                "    cb cb cd",
                "     bbcbba",
                "       ba",
            ],
        ),
        "leaves" => {
            // Separate fronds instead of isolated transparent pixels.
            sprig(
                tile,
                LEAF,
                [0x214838, 0x396844, 0x54934a, 0x78ad54, 0xa1c965],
                &[
                    "dcba   3  42  ed",
                    "cba  432 321  dc",
                    "ba   321321  dcb",
                    " 43   2120 dccba",
                    " 322  c10   cbad",
                    "  212 cb  43  ed",
                    "dc  1aa  3321 dc",
                    "cba   ed 210 dc ",
                    "ba ed dc 0 dccba",
                    "  eddcba   ba   ",
                    "  dccb  43   43 ",
                    "dc ba  3321  321",
                    "cba  43210 ed 21",
                    "  43 210  ddc  0",
                    "d 3210   dcb  ed",
                    "ed 21  dcbba edc",
                ],
            );
        }
        "mush_cap" => {
            clumps(
                tile,
                rng,
                [0x552e74, 0x71358d, 0x9045ae, 0xa657c5, 0xb874d0],
            );
            for (x, y) in [(2, 1), (11, 3), (6, 8), (14, 12)] {
                for (dx, dy, ink) in [
                    (1, 0, 0xf1bcef),
                    (2, 0, 0xc98cdb),
                    (0, 1, 0xf1bcef),
                    (1, 1, 0xffeddf),
                    (2, 1, 0xf1bcef),
                    (3, 1, 0xb874d0),
                    (1, 2, 0xc98cdb),
                    (2, 2, 0xb874d0),
                    (2, 3, 0x71358d),
                ] {
                    dot(tile, x + dx, y + dy, ink);
                }
            }
            for (x, y) in [(1, 7), (6, 13), (9, 1), (12, 9)] {
                dot(tile, x, y, 0xffe6d9);
                dot(tile, x, y + 1, 0xc98cdb);
            }
        }
        "mush_stem" => {
            // Fibrous gills twist around small ochre scars.
            let cream = [0x94676c, 0xbd917e, 0xdbbca5, 0xe6cdb7, 0xffebcf];
            let ribs = [2, 3, 4, 3, 1, 2, 4, 3, 3, 2, 1, 3, 4, 3, 3, 2];
            for y in 0..TS {
                for x in 0..TS {
                    let bend = usize::from((y + x / 3) % TS < 7);
                    dot(tile, x, y, cream[ribs[(x + bend) % TS]]);
                }
            }
            for (x, y) in [(4, 1), (9, 9), (15, 5)] {
                dot(tile, x, y, cream[4]);
                dot(tile, x, y + 1, cream[0]);
                dot(tile, x + 1, y + 2, cream[1]);
            }
        }
        "hive" => {
            // Half-cell staggered comb. A sealed cell and a drop of resin
            // interrupt the regular octagonal pattern.
            tile.fill(rgb(0xbb6c2a));
            for (x, y) in [(0, 0), (8, 0), (4, 8), (12, 8)] {
                let wax = [0x713b22, 0x934627, 0x9d5525, 0xe49433, 0xffc857];
                for (dy, row) in [
                    "  4444", " 431113", "43000013", "43001113", "33011123", " 311123", "  3333",
                ]
                .iter()
                .enumerate()
                {
                    for (dx, tone) in row.bytes().enumerate() {
                        if tone != b' ' {
                            dot(tile, x + dx, y + dy, wax[(tone - b'0') as usize]);
                        }
                    }
                }
            }
            for y in 10..13 {
                for x in 6..10 {
                    dot(tile, x, y, if y == 12 { 0xd98129 } else { 0xf5ac3e });
                }
            }
            dot(tile, 6, 10, 0xffefaa);
            dot(tile, 3, 3, 0xffe487);
            dot(tile, 4, 4, 0xf29c32);
        }
        _ => unreachable!("unknown plant surface"),
    }
}
