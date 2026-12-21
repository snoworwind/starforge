//! Procedural 16px material tiles for the origin planet.
use super::{Pixel, Rng, hex, set, shade_p};
type Tile = [Pixel; 256];

pub(super) fn earth(b: &mut Tile, r: &mut Rng, key: &str, col: &str) {
    for x in 0..16 {
        let fringe = 3 + (r.next() * 4.) as i32;
        let grain = r.next() * 0.28;
        for y in 0..16 {
            let mut color = col;
            let mut light = 0.86 + r.next() * 0.28;
            match key {
                "pine_log" => light *= 0.76 + grain + 0.14 * (x % 3) as f32,
                "birch_log" if (x + 3 * (y / 3)) % 13 < 4 && y % 4 == 1 => light *= 0.22,
                "granite" if r.next() < 0.17 => light *= if x % 3 == 0 { 1.7 } else { 0.44 },
                "slate" | "limestone" if (y + x / 7) % 5 == 0 => light *= 0.73,
                "fieldstone" | "shingles" => {
                    let w = if key == "fieldstone" { 8 } else { 4 };
                    if y % 4 == 0 || (x + y / 4 * (w / 2)) % w == 0 {
                        light *= 0.50;
                    } else if y % 4 == 1 {
                        light *= 1.24;
                    }
                }
                _ if key.ends_with("_side") && y >= fringe => color = "765437",
                _ if r.next() < 0.09 => light *= 0.66,
                _ => {}
            }
            set(b, x, y, shade_p(color, light));
        }
    }
}

pub(super) fn canopy(b: &mut Tile, r: &mut Rng, key: &str, col: &str) {
    for y in 0..16 {
        for x in 0..16 {
            let v = r.next();
            if v < 0.13 {
                continue;
            }
            let vein = if key == "needles" {
                (x + y) % 4 == 0
            } else {
                (x / 2 + y / 3) % 3 == 0
            };
            set(
                b,
                x,
                y,
                shade_p(col, 0.52 + v * 0.8 + if vein { 0.37 } else { 0. }),
            );
        }
    }
}

pub(super) fn flower(b: &mut Tile, r: &mut Rng, key: &str, col: &str) {
    let grass = matches!(key, "wildgrass" | "sage" | "reeds");
    if key == "cactus" {
        for x in 2..14 {
            for y in 1..16 {
                if (6..10).contains(&x)
                    || (x < 6 && (5..10).contains(&y) && (x < 4 || y > 7))
                    || (x >= 10 && (3..8).contains(&y) && (x >= 12 || y > 5))
                {
                    set(b, x, y, shade_p(col, 0.6 + (x % 3) as f32 * 0.32));
                }
            }
        }
        return;
    }
    for i in 0..if grass { 11 } else { 3 } {
        let tip = if grass {
            2 + (r.next() * 9.) as i32
        } else {
            3 + (i * 3) % 5
        };
        let dx = if grass { i - 5 } else { (i - 1) * 5 };
        let mut x = 8;
        for y in (tip..16).rev() {
            x = 8 + dx * (15 - y) / (15 - tip);
            set(
                b,
                x,
                y,
                shade_p(
                    if grass { col } else { "549344" },
                    0.57 + (15 - y) as f32 * 0.048 + r.next() * 0.24,
                ),
            );
            if y == 11 + i % 3 {
                set(b, x - 1, y - 1, hex("83ac45"));
                set(b, x + 1, y, hex("4a7e36"));
            }
        }
        if matches!(key, "lavender" | "cattail" | "reeds") {
            for dy in -2..=1 {
                set(b, x, tip + dy, shade_p(col, 1.0 + r.next() * 0.32));
            }
        } else if !grass {
            for (u, v) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                set(b, x + u, tip + v, hex(col));
            }
            set(b, x, tip, hex("ffc047"));
        }
    }
}

// Authored pixel heights shared by the albedo painter and normal atlas.
// Periodic coordinates keep bedding and bark continuous at tile edges.
pub(crate) fn height(key: &str, x: i32, y: i32) -> f32 {
    let bend = [0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 1, 1, 1, 0, 0, 0];
    let strata = (y + bend[x as usize]).rem_euclid(8) as usize;
    let seam = (x + bend[y as usize]).rem_euclid(8) as usize;
    let bed = [-0.25, -0.04, 0.07, 0.09, 0.08, 0.03, -0.06, 0.04];
    let groove = [-0.24, -0.03, 0.14, 0.07, -0.1, 0.01, 0.07, 0.09];
    match key {
        "sandstone" | "basalt_brick" | "obsidian_brick" | "ash_brick" | "fieldstone"
            if y % 4 == 0 || (x + y / 4 * 4) % 8 == 0 =>
        {
            -0.26
        }
        "planks" if y % 4 == 3 || x == [3, 11, 6, 14][y as usize / 4] => -0.15,
        "redbed" | "slate" | "chalk" | "limestone" | "palm_log" => bed[strata],
        "gneiss" | "blue_ice" => bed[(strata + x as usize) % 8] * 0.7,
        "karst" | "granite" | "till" | "coralstone" => {
            if (seam == 0 && strata <= 5) || (strata == 5 && seam < 6) {
                -0.18
            } else {
                0.04
            }
        }
        "log_side" | "pine_log" | "willow_log" | "redwood_log" | "cedar_log" | "larch_log"
        | "mangrove_log" => groove[seam],
        "fell" | "steppe" | "moss" | "scrub" | "heath" | "grass_top" | "meadow" => {
            if (x / 2 + y / 2) % 3 == 0 {
                0.075
            } else {
                -0.035
            }
        }
        _ => 0.,
    }
}

// Layer small, independently oriented sprays over a porous shadow layer.
// Wrap the strokes at tile edges so adjoining crowns have no rectangular frame.
fn sprays(b: &mut Tile, r: &mut Rng, col: &str, key: &str) {
    for pixel in b.iter_mut() {
        if r.next() < 0.59 {
            *pixel = shade_p(col, 0.49 + r.next() * 0.39);
        }
    }
    let conifer = matches!(key, "cedar_leaf" | "larch_leaf" | "redwood_leaf");
    for _ in 0..23 {
        let x = r.range(16) as i32;
        let y = r.range(16) as i32;
        let dir = if r.next() < 0.5 { -1 } else { 1 };
        let glow = 0.88 + 0.35 * r.next();
        let length = if key == "willow_leaf" { 5 } else { 3 };
        for i in 0..length {
            let dx = if key == "willow_leaf" { i / 4 } else { i };
            let dy = if key == "willow_leaf" {
                i
            } else if conifer {
                -i / 2
            } else {
                i / 2
            };
            let px = (x + dir * dx).rem_euclid(16);
            let py = (y + dy).rem_euclid(16);
            set(b, px, py, shade_p(col, glow * (0.85 + 0.11 * i as f32)));
            if conifer && i == 1 {
                set(b, px, (py + 15) % 16, shade_p(col, glow * 1.14));
            } else if !conifer && i < 2 {
                set(b, px, (py + 1) % 16, shade_p(col, glow * 0.74));
            }
        }
    }
}

pub(super) fn relief(b: &mut Tile, r: &mut Rng, kind: &str, col: &str, key: &str) {
    if kind == "leaf" {
        return sprays(b, r, col, key);
    }
    for x in 0..16 {
        // Alpine sod drapes over shallow risers. Vary its torn edge to
        // avoid a continuous dark dirt stripe along the contour.
        let edge = match key {
            "fell_side" | "heath_side" => 10 + r.range(6) as i32,
            _ => 3 + r.range(4) as i32,
        };
        for y in 0..16 {
            let mut tint = col;
            let mut value = 1. + height(key, x, y) * 1.32 + (r.next() - 0.5) * 0.25;
            match kind {
                "ice" => value = 1. + (value - 1.) * 0.5,
                "sand" => {
                    value = 1. + (value - 1.) * 0.48 + if y == (x + 2) / 5 { 0.055 } else { 0. }
                }
                "fringe" if y >= edge => {
                    tint = "77563e";
                    if y == edge {
                        value *= 0.62;
                    }
                }
                "soil" | "rock" if r.next() < 0.11 => value *= if x % 2 == 0 { 0.69 } else { 1.32 },
                _ => (),
            }
            set(b, x, y, shade_p(tint, value));
        }
    }
    if matches!(kind, "turf" | "soil" | "sand") {
        for _ in 0..16 {
            let x = r.range(16) as i32;
            let y = r.range(16) as i32;
            let turf = kind == "turf";
            set(b, x, y, shade_p(col, if turf { 0.69 } else { 0.85 }));
            set(
                b,
                (x + 1) % 16,
                (y + 15) % 16,
                shade_p(col, if turf { 1.28 } else { 1.12 }),
            );
        }
    }
}

pub(super) fn specimen(b: &mut Tile, r: &mut Rng, form: &str, col: &str) {
    let blades = matches!(form, "frond" | "ear" | "rosette" | "rush" | "mat" | "bush");
    let n = if blades { 9 } else { 3 };
    for i in 0..n {
        let dx: i32 = (2 * i + 1 - n) * 6 / (n - 1);
        let tip = match form {
            "mat" => 12 + r.range(3) as i32,
            "pad" | "bush" => 5 + r.range(5) as i32,
            "rosette" | "frond" => 2 + dx.abs() + r.range(3) as i32,
            _ => 2 + r.range(5) as i32,
        };
        for y in (tip..16).rev() {
            let x = 8 + dx * (15 - y) / (15 - tip);
            let leaf = if blades && form != "ear" {
                col
            } else {
                "5e8d38"
            };
            let v = 0.5 + 0.045 * (15 - y) as f32 + r.next() * 0.24;
            let w = match form {
                "pad" if y < tip + 5 => 2,
                "frond" if (y - tip) % 3 == 1 => 2,
                "rosette" | "mat" | "bush" if y > tip => 1,
                _ => 0,
            };
            for k in -w..=w {
                set(b, x + k, y, shade_p(leaf, v - 0.14 * k as f32));
            }
            if matches!(form, "spire" | "ear" | "spray") && y < tip + 5 {
                set(
                    b,
                    x + 2 * (y % 2) - 1,
                    y,
                    shade_p(col, 1.22 - r.next() * 0.3),
                );
                if form != "spray" {
                    set(b, x, y, shade_p(col, 0.94));
                }
            } else if !blades && y > tip + 3 && y % 3 == 1 {
                set(b, x + 1, y - 1, hex("a5bf4d"));
                set(b, x - 1, y, hex("386b29"));
            }
        }
        if matches!(form, "bloom" | "pad" | "spray") {
            for (a, c) in [(-1, 0), (0, -1), (1, 0), (0, 1)] {
                set(b, 8 + dx + a, tip + c, shade_p(col, 1. - c as f32 * 0.14));
            }
            set(b, 8 + dx, tip, hex("ffc941"));
        }
    }
}
