//! Procedural 16px vegetation and mineral tiles shared by surface worlds.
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
    sprays(b, r, col, key);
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

// The same periodic field drives pigment, Sobel normals and parallax. Use
// the distance to the nearest polyp centre for the porous reef limestone.
fn reef(x: i32, y: i32) -> f32 {
    let mut nearest = i32::MAX;
    for (u, v) in [(0, 1), (6, 2), (12, 5), (3, 8), (9, 11), (1, 14), (13, 15)] {
        let dx = (x - u + 8).rem_euclid(16) - 8;
        let dy = (y - v + 8).rem_euclid(16) - 8;
        nearest = nearest.min(dx * dx + dy * dy);
    }
    match nearest {
        0 => -0.17,
        1..=2 => -0.052,
        3..=5 => 0.095,
        6..=9 => 0.028,
        _ => -0.021,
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
        "coralstone" => reef(x, y),
        "redbed" => bed[strata] * 0.6 + 0.29 * bed[(strata + x as usize / 2) % 8],
        "dune_sand" => [-0.05, -0.024, 0., 0.022, 0.039, 0.049, 0.054, -0.027][strata],
        "sand" | "shell_sand" | "beach_sand" => bed[strata] * 0.15,
        "silt" | "tidal_mud" => bed[strata] * 0.24 + groove[seam] * 0.16,
        "chalk" => bed[strata] * 0.48,
        "slate" | "limestone" | "palm_log" => bed[strata],
        "gneiss" => bed[(strata + x as usize) % 8] * 0.7,
        "blue_ice" => {
            // Refractive blue bands through the main body; a narrow bright
            // ice lip sits beside a darker diagonal fracture.
            match (x + y + bend[y as usize]).rem_euclid(16) {
                0 => -0.16,
                1 => 0.095,
                _ => 0.21 * bed[strata],
            }
        }
        "karst" | "granite" | "till" => {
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
    for (index, pixel) in b.iter_mut().enumerate() {
        let x = (index % 16) as f32 - 7.5;
        let y = (index / 16) as f32 - 7.5;
        if r.next() < (0.98 - 0.006 * (x * x + y * y)) {
            *pixel = shade_p(col, 0.57 + r.next() * 0.34);
        }
    }
    let conifer = matches!(
        key,
        "needles" | "cedar_leaf" | "larch_leaf" | "redwood_leaf"
    );
    for _ in 0..if key == "needles" { 14 } else { 18 } {
        let x = r.range(16) as i32;
        let y = r.range(16) as i32;
        let dir = if r.next() < 0.5 { -1 } else { 1 };
        let glow = 0.85 + 0.24 * r.next();
        let length = match key {
            "willow_leaf" => 6,
            "palm_leaf" => 7,
            "birch_leaf" => 2,
            _ => 3,
        };
        for i in 0..length {
            let dx = if key == "willow_leaf" { i / 4 } else { i };
            let dy = if key == "willow_leaf" {
                i
            } else if conifer {
                -i / 2
            } else {
                i / 2
            };
            let px = x + dir * dx;
            let py = y + dy;
            if !(0..16).contains(&px) || !(0..16).contains(&py) {
                continue;
            }
            set(b, px, py, shade_p(col, glow * (0.85 + 0.11 * i as f32)));
            if conifer && i == 1 && py > 0 {
                set(b, px, (py + 15) % 16, shade_p(col, glow * 1.14));
            } else if !conifer && i < 2 && py < 15 {
                set(b, px, (py + 1) % 16, shade_p(col, glow * 0.74));
            }
        }
    }
}

/// Five-tone ramps follow changes in mineral content across a cut face.
/// Narrow colours are reserved for cracks, shell edges and polished ridges.
fn deposit(tile: &mut Tile, rng: &mut Rng, key: &str) -> bool {
    let palette = match key {
        "blue_ice" => ["447ea6", "6faecd", "8ac2db", "9ad3e2", "d1f3f9"],
        "coralstone" => ["78433c", "985c4b", "b67460", "c4876c", "e7b890"],
        "redbed" => ["773b32", "915036", "b2603e", "be7248", "db9157"],
        "chalk" => ["9f927d", "bfb499", "d6cdb1", "e3ddc7", "f7eed5"],
        "dune_sand" => ["b97d43", "ca904e", "daaa61", "e3b972", "ecc981"],
        "shell_sand" => ["a48463", "bda07e", "d7bd96", "e2ceaa", "fff1d4"],
        "beach_sand" => ["bb8854", "d3ae78", "e5c996", "ecd6a6", "fff4c9"],
        "silt" => ["514827", "675c37", "807448", "948559", "b19f64"],
        "tidal_mud" => ["2e3629", "41472b", "585734", "666643", "92865c"],
        _ => return false,
    }
    .map(hex);
    let threshold = match key {
        "blue_ice" | "coralstone" => 0.078,
        "dune_sand" | "shell_sand" | "beach_sand" => 0.045,
        "silt" | "tidal_mud" => 0.052,
        _ => 0.106,
    };
    for y in 0..16 {
        for x in 0..16 {
            let level = height(key, x, y) + (rng.next() - 0.5) * 0.027;
            let tone = if level <= -threshold {
                0
            } else if level < -threshold * 0.32 {
                1
            } else if level < threshold * 0.32 {
                2
            } else if level < threshold {
                3
            } else {
                4
            };
            set(tile, x, y, palette[tone]);
        }
    }
    match key {
        "shell_sand" | "beach_sand" => {
            for (x, y) in [(3, 3), (11, 8), (4, 13)] {
                set(tile, x, y, palette[4]);
                set(tile, x + 1, y, palette[3]);
                set(tile, x, y + 1, palette[1]);
            }
        }
        "blue_ice" => {
            for (x, y) in [(5, 3), (12, 9), (11, 11), (6, 12)] {
                set(tile, x, y, palette[4]);
                set(tile, x, y + 1, palette[1]);
            }
        }
        _ => {}
    }
    true
}

pub(super) fn relief(b: &mut Tile, r: &mut Rng, kind: &str, col: &str, key: &str) {
    if kind == "leaf" {
        return sprays(b, r, col, key);
    }
    if deposit(b, r, key) {
        return;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sediment_pigment_matches_cracks_and_highlights() {
        for key in [
            "blue_ice",
            "redbed",
            "coralstone",
            "dune_sand",
            "tidal_mud",
            "chalk",
        ] {
            let mut tile = [[0; 4]; 256];
            assert!(deposit(&mut tile, &mut Rng::new(11), key));
            let level = |i: usize| height(key, (i % 16) as i32, (i / 16) as i32);
            let mean = |crest: bool| {
                let mut values = 0;
                let mut sum = 0;
                for (i, p) in tile.iter().enumerate() {
                    assert_eq!(p[3], 255);
                    if level(i).abs() >= 0.025 && (level(i) > 0.) == crest {
                        values += 1;
                        sum += i32::from(p[1]);
                    }
                }
                assert!(values > 0, "{key}");
                sum / values
            };
            assert!(mean(true) > mean(false) + 12, "{key}");
        }
    }
}
