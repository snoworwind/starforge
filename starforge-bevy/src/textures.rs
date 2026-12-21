//! Procedural surface art and item icons. Both art sets share one atlas layout:
//! the original JS painters for pixel mode, and material-specific painters for
//! the default renderer, B03 mip production and B04 PBR maps.

use crate::rng::Rng;
use bevy::prelude::*;
use std::collections::HashMap;

mod supplies;
mod surfaces;
mod terrain_image;

/// The atlas structure (block tiles) shared by meshing + icons.
#[derive(Resource)]
pub struct AtlasRes {
    pub atlas: Atlas,
}

/// Builds the block atlas once at startup (shared by meshing/streaming/UI).
pub struct TexturePlugin;

impl Plugin for TexturePlugin {
    fn build(&self, app: &mut App) {
        // The icon registry consumes this same atlas in Startup. Pixel mode is
        // a restart setting: never rebuild textures in response to a UI edit.
        app.add_systems(
            bevy::app::PreStartup,
            |mut commands: Commands, settings: Option<Res<crate::save::Settings>>| {
                let atlas = if settings.is_some_and(|s| s.pixelated) {
                    Atlas::build_classic()
                } else {
                    Atlas::build()
                };
                commands.insert_resource(AtlasRes { atlas });
            },
        );
    }
}

pub type Pixel = [u8; 4];

fn hex(h: &str) -> Pixel {
    let h = h.trim_start_matches('#');
    let parse = |s: &str| u8::from_str_radix(s, 16).unwrap_or(0);
    match h.len() {
        6 => {
            let r = parse(&h[0..2]);
            let g = parse(&h[2..4]);
            let b = parse(&h[4..6]);
            [r, g, b, 255]
        }
        8 => {
            let r = parse(&h[0..2]);
            let g = parse(&h[2..4]);
            let b = parse(&h[4..6]);
            let a = parse(&h[6..8]);
            [r, g, b, a]
        }
        _ => [0, 0, 0, 255],
    }
}

fn shade_p(h: &str, f: f32) -> Pixel {
    let p = hex(h);
    let c = |v: u8| (v as f32 * f).round().clamp(0.0, 255.0) as u8;
    [c(p[0]), c(p[1]), c(p[2]), p[3]]
}

/// Speckle fill: every pixel uniformly picked from the palette (row-major, seeded stream).
fn speckle(buf: &mut [Pixel; 256], rng: &mut Rng, palette: &[Pixel]) {
    for p in buf.iter_mut() {
        *p = palette[((rng.next() * palette.len() as f32) as usize).min(palette.len() - 1)];
    }
}

fn set(buf: &mut [Pixel; 256], x: i32, y: i32, c: Pixel) {
    if (0..16).contains(&x) && (0..16).contains(&y) {
        buf[(y * 16 + x) as usize] = c;
    }
}

const TS: usize = 16;

/// A painter receives a 16×16 buffer and a deterministic RNG.
type Painter = fn(&mut [Pixel; 256], &mut Rng);

fn ore_inner(
    buf: &mut [Pixel; 256],
    rng: &mut Rng,
    color: Pixel,
    hi: Pixel,
    glow: Option<Pixel>,
    outline: Pixel,
) {
    speckle(
        buf,
        rng,
        &[
            hex("#8c8c8c"),
            hex("#828282"),
            hex("#969696"),
            hex("#7a7a7a"),
        ],
    );
    let clusters = 3 + ((rng.next() * 2.0) as usize);
    for _ in 0..clusters {
        let mut x = 2 + ((rng.next() * 9.0) as i32);
        let mut y = 2 + ((rng.next() * 9.0) as i32);
        let steps = 4 + ((rng.next() * 3.0) as usize);
        let mut cells: Vec<(i32, i32)> = Vec::new();
        for _ in 0..steps {
            if !cells.contains(&(x, y)) {
                cells.push((x, y));
            }
            x += (rng.next() * 3.0) as i32 - 1;
            y += (rng.next() * 3.0) as i32 - 1;
            x = x.clamp(1, 14);
            y = y.clamp(1, 14);
        }
        for &(cx, cy) in &cells {
            for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                set(buf, cx + dx, cy + dy, outline);
            }
        }
        for &(cx, cy) in &cells {
            set(buf, cx, cy, color);
        }
        let top = cells.iter().min_by_key(|c| c.1).copied().unwrap_or((0, 0));
        set(buf, top.0, (top.1 - 1).max(0), hi);
        if let Some(g) = glow
            && rng.next() < 0.7
        {
            set(buf, (top.0 + 1).min(15), top.1, g);
        }
    }
}

macro_rules! ore_painter {
    ($name:ident, $color:literal, $hi:literal, $glow:expr, $outline:literal) => {
        fn $name(buf: &mut [Pixel; 256], rng: &mut Rng) {
            let glow: Option<Pixel> = match $glow {
                Some(g) => Some(hex(g)),
                None => None,
            };
            ore_inner(buf, rng, hex($color), hex($hi), glow, hex($outline));
        }
    };
}

ore_painter!(ore_coal, "#2b2b2b", "#5a5a5a", None, "#1a1a1a");
ore_painter!(ore_iron, "#d8af93", "#f0d2b8", None, "#a87a5e");
ore_painter!(ore_copper, "#d17f4a", "#f0a877", None, "#9a5a2e");
ore_painter!(ore_titanium, "#e6eef4", "#ffffff", None, "#7a8a94");
ore_painter!(
    ore_uranium,
    "#69d436",
    "#a2f078",
    Some("#c6ff9e"),
    "#3a8a18"
);
ore_painter!(ore_gold, "#f5cd3a", "#ffe98a", None, "#b8921a");

#[derive(Clone, Copy)]
struct MaterialCell {
    tile: usize,
    uv: [f32; 4],
}

#[derive(Clone)]
pub struct Atlas {
    classic: bool,
    pub index: HashMap<&'static str, usize>,
    pub tiles: Vec<[Pixel; 256]>,
    /// Stable IDs resolve both UVs and pixels without a key lookup. Slot 0
    /// is the unknown material, never the first tile.
    by_material: Vec<Option<MaterialCell>>,
}

/// (name, painter) in the exact `textures.js` registration order. This list
/// owns the legacy atlas layout only; stable IDs live in `art::catalog`, so
/// reordering it may move UVs but must never move a business key.
pub(crate) mod nature;

fn painters() -> &'static [(&'static str, Painter)] {
    const PAINTERS: &[(&str, Painter)] = &[
        ("grass_top", |b, r| {
            speckle(
                b,
                r,
                &[
                    hex("#528b45"),
                    hex("#477d3c"),
                    hex("#64964e"),
                    hex("#3f7538"),
                    hex("#73a45b"),
                ],
            )
        }),
        ("dirt", |b, r| {
            speckle(
                b,
                r,
                &[
                    hex("#8a5f3c"),
                    hex("#7d5535"),
                    hex("#95683f"),
                    hex("#775033"),
                    hex("#8a6039"),
                ],
            )
        }),
        ("grass_side", |b, r| {
            speckle(
                b,
                r,
                &[
                    hex("#8a5f3c"),
                    hex("#7d5535"),
                    hex("#95683f"),
                    hex("#775033"),
                ],
            );
            for x in 0..16 {
                let h = 3 + ((r.next() * 2.4) as i32);
                for y in 0..h {
                    set(
                        b,
                        x,
                        y,
                        [hex("#528b45"), hex("#477d3c"), hex("#64964e")]
                            [((r.next() * 3.0) as usize).min(2)],
                    );
                }
            }
        }),
        ("stone", |b, r| {
            speckle(
                b,
                r,
                &[
                    hex("#8c8c8c"),
                    hex("#828282"),
                    hex("#969696"),
                    hex("#7a7a7a"),
                ],
            );
            for _ in 0..5 {
                let x = (r.next() * 14.0) as i32;
                let y = (r.next() * 14.0) as i32;
                set(b, x, y, hex("#a3a3a3"));
                set(b, x + 1, y, hex("#a3a3a3"));
            }
        }),
        ("sand", |b, r| {
            speckle(
                b,
                r,
                &[
                    hex("#e0d29a"),
                    hex("#d8c98e"),
                    hex("#e8dba6"),
                    hex("#d0c184"),
                ],
            )
        }),
        ("gravel", |b, r| {
            speckle(
                b,
                r,
                &[
                    hex("#8f8b87"),
                    hex("#7c7975"),
                    hex("#a09b96"),
                    hex("#6e6a66"),
                    hex("#95908b"),
                ],
            )
        }),
        ("log_side", |b, r| {
            let bands = [
                hex("#6b502f"),
                hex("#5e4629"),
                hex("#755834"),
                hex("#634a2b"),
            ];
            for x in 0..16 {
                let band = bands[(x % 4) as usize];
                for y in 0..16 {
                    set(
                        b,
                        x,
                        y,
                        if r.next() < 0.85 {
                            band
                        } else {
                            shade_p("#6b502f", 0.8 + r.next() * 0.4)
                        },
                    );
                }
            }
        }),
        ("log_top", |b, r| {
            speckle(b, r, &[hex("#b08d55"), hex("#a5854f")]);
            let mut ring = 7i32;
            while ring >= 1 {
                for a in 0..64 {
                    let x = 8
                        + ((a as f32 / 64.0 * std::f32::consts::TAU).cos() * ring as f32 * 0.9)
                            .round() as i32;
                    let y = 8
                        + ((a as f32 / 64.0 * std::f32::consts::TAU).sin() * ring as f32 * 0.9)
                            .round() as i32;
                    set(b, x, y, hex("#8a6b3d"));
                }
                ring -= 2;
            }
            for i in 0..16 {
                set(b, i, 0, hex("#6b502f"));
                set(b, i, 15, hex("#6b502f"));
                set(b, 0, i, hex("#6b502f"));
                set(b, 15, i, hex("#6b502f"));
            }
        }),
        ("leaves", |b, r| {
            let pal = [
                hex("#4c8134"),
                hex("#3e722d"),
                hex("#629744"),
                hex("#315f28"),
                hex("#78a755"),
            ];
            // Four-pixel patches make the canopy read as leaf clusters instead
            // of a uniform field of independent bright and dark pixels.
            let mut patches = [0usize; 16];
            for patch in &mut patches {
                *patch = ((r.next() * pal.len() as f32) as usize).min(pal.len() - 1);
            }
            for y in 0..16 {
                for x in 0..16 {
                    if r.next() < 0.30 {
                        set(b, x, y, [0, 0, 0, 0]);
                        continue;
                    }
                    let patch = (y / 4 * 4 + x / 4) as usize;
                    let tone = if r.next() < 0.18 {
                        ((r.next() * pal.len() as f32) as usize).min(pal.len() - 1)
                    } else {
                        patches[patch]
                    };
                    set(b, x, y, pal[tone]);
                }
            }
        }),
        ("planks", |b, r| {
            speckle(b, r, &[hex("#a8824f"), hex("#9d7948"), hex("#b28a55")]);
            for y in (3..16).step_by(4) {
                for x in 0..16 {
                    set(b, x, y, hex("#7a5c35"));
                }
            }
            set(b, 4, 1, hex("#7a5c35"));
            set(b, 11, 5, hex("#7a5c35"));
            set(b, 2, 9, hex("#7a5c35"));
            set(b, 13, 13, hex("#7a5c35"));
        }),
        ("water", |b, r| {
            speckle(
                b,
                r,
                &[
                    hex("#3e6bd6"),
                    hex("#3862c7"),
                    hex("#4675e0"),
                    hex("#3455b8"),
                ],
            )
        }),
        ("ice", |b, r| {
            speckle(b, r, &[hex("#a8d4f0"), hex("#9ccbeb"), hex("#b6ddf5")]);
            for (x, y) in [(3, 4), (4, 5), (10, 9), (11, 10), (12, 3)] {
                set(b, x, y, hex("#e0f2fc"));
            }
        }),
        ("snow_top", |b, r| {
            speckle(
                b,
                r,
                &[
                    hex("#f2f6fa"),
                    hex("#e8eef5"),
                    hex("#fafcff"),
                    hex("#e0e8f0"),
                ],
            )
        }),
        ("snow_side", |b, r| {
            // Deep snow on successive risers has a compacted blue-grey
            // core. A repeated brown dirt strip read as contour lines.
            speckle(b, r, &[hex("#dbe4ee"), hex("#d6e1ef"), hex("#e5ebf3")]);
            for x in 0..16 {
                for y in 0..4 {
                    set(
                        b,
                        x,
                        y,
                        [hex("#f2f6fa"), hex("#e8eef5")][((r.next() * 2.0) as usize).min(1)],
                    );
                }
            }
        }),
        ("basalt", |b, r| {
            speckle(
                b,
                r,
                &[
                    hex("#3a3a42"),
                    hex("#33333a"),
                    hex("#42424c"),
                    hex("#2c2c33"),
                ],
            );
            for _ in 0..4 {
                let x = (r.next() * 15.0) as i32;
                let y = (r.next() * 15.0) as i32;
                set(b, x, y, hex("#ff7733"));
                if r.next() < 0.5 {
                    set(b, x + 1, y, hex("#c94f1e"));
                }
            }
        }),
        ("alien_top", |b, r| {
            speckle(
                b,
                r,
                &[
                    hex("#9a5fd0"),
                    hex("#8b52c2"),
                    hex("#a86ddb"),
                    hex("#7d47b3"),
                    hex("#b078e0"),
                ],
            )
        }),
        ("alien_side", |b, r| {
            speckle(b, r, &[hex("#6e4a8a"), hex("#61407c"), hex("#7b5498")]);
            for x in 0..16 {
                let h = 3 + ((r.next() * 2.2) as i32);
                for y in 0..h {
                    set(
                        b,
                        x,
                        y,
                        [hex("#9a5fd0"), hex("#a86ddb")][((r.next() * 2.0) as usize).min(1)],
                    );
                }
            }
        }),
        ("barrier", |b, r| {
            speckle(b, r, &[hex("#2a2a30"), hex("#222228"), hex("#32323a")]);
            for i in 0..16 {
                set(b, i, i, hex("#4a4a55"));
                set(b, 15 - i, i, hex("#4a4a55"));
            }
        }),
        ("crystal", |b, r| {
            speckle(b, r, &[hex("#1a4a50"), hex("#153c42"), hex("#20585e")]);
            for _ in 0..5 {
                let x = 1 + ((r.next() * 12.0) as i32);
                let y = 1 + ((r.next() * 12.0) as i32);
                set(b, x, y, hex("#7fe8e0"));
                set(b, x + 1, y + 1, hex("#aef7f2"));
                set(b, x, y + 1, hex("#5ec8c0"));
                if r.next() < 0.5 {
                    set(b, x + 1, y, hex("#ffffff"));
                }
            }
        }),
        ("mush_stem", |b, r| {
            let bands = [hex("#e8dcc8"), hex("#dccfb8"), hex("#f0e6d4")];
            for x in 0..16 {
                let band = bands[(x % 3) as usize];
                for y in 0..16 {
                    set(b, x, y, if r.next() < 0.9 { band } else { hex("#c4b8a2") });
                }
            }
            for i in 0..16 {
                set(b, 0, i, hex("#b8ab94"));
                set(b, 15, i, hex("#b8ab94"));
            }
        }),
        ("mush_cap", |b, r| {
            speckle(
                b,
                r,
                &[
                    hex("#a04fc8"),
                    hex("#9445ba"),
                    hex("#ad5cd4"),
                    hex("#8a3dad"),
                ],
            );
            for _ in 0..5 {
                let x = 1 + ((r.next() * 12.0) as i32);
                let y = 1 + ((r.next() * 12.0) as i32);
                set(b, x, y, hex("#f0e0f8"));
                set(b, x + 1, y, hex("#f0e0f8"));
                set(b, x, y + 1, hex("#f0e0f8"));
                set(b, x + 1, y + 1, hex("#e0c8ec"));
            }
        }),
        ("ash", |b, r| {
            speckle(
                b,
                r,
                &[
                    hex("#5c5a56"),
                    hex("#524f4c"),
                    hex("#66625e"),
                    hex("#48453f"),
                ],
            );
            for _ in 0..3 {
                let x = (r.next() * 15.0) as i32;
                let y = (r.next() * 15.0) as i32;
                set(
                    b,
                    x,
                    y,
                    if r.next() < 0.5 {
                        hex("#8a4a2a")
                    } else {
                        hex("#3a3a3a")
                    },
                );
            }
        }),
        ("amber", |b, r| {
            speckle(
                b,
                r,
                &[
                    hex("#e0a63a"),
                    hex("#d49830"),
                    hex("#ecb448"),
                    hex("#c88a28"),
                ],
            );
            for _ in 0..4 {
                let x = 1 + ((r.next() * 13.0) as i32);
                let y = 1 + ((r.next() * 13.0) as i32);
                set(b, x, y, hex("#8a5a14"));
                if r.next() < 0.5 {
                    set(b, x + 1, y, hex("#6e4610"));
                }
                set(b, x - 1, y - 1, hex("#f8d878"));
            }
        }),
        ("rust", |b, r| {
            speckle(
                b,
                r,
                &[
                    hex("#9a5a38"),
                    hex("#8a4e30"),
                    hex("#a86a42"),
                    hex("#7c452a"),
                ],
            );
            for _ in 0..5 {
                let x = (r.next() * 15.0) as i32;
                let y = (r.next() * 15.0) as i32;
                set(
                    b,
                    x,
                    y,
                    if r.next() < 0.5 {
                        hex("#c8875a")
                    } else {
                        hex("#5e3520")
                    },
                );
                if r.next() < 0.3 {
                    set(b, x + 1, y, hex("#d8d8dc"));
                }
            }
        }),
        ("salt", |b, r| {
            speckle(
                b,
                r,
                &[
                    hex("#f0f2f4"),
                    hex("#e6e9ec"),
                    hex("#f8fafc"),
                    hex("#dde2e6"),
                ],
            );
            for _ in 0..4 {
                let x = 1 + ((r.next() * 13.0) as i32);
                let y = 1 + ((r.next() * 13.0) as i32);
                set(b, x, y, hex("#c2c9ce"));
                set(b, x + 1, y, hex("#c2c9ce"));
                set(b, x + 1, y + 1, hex("#c2c9ce"));
            }
        }),
        ("obsidian", |b, r| {
            speckle(
                b,
                r,
                &[
                    hex("#1c1a26"),
                    hex("#16141f"),
                    hex("#24202e"),
                    hex("#120f1a"),
                ],
            );
            for _ in 0..3 {
                let x = 1 + ((r.next() * 12.0) as i32);
                let y = 1 + ((r.next() * 12.0) as i32);
                set(b, x, y, hex("#6a5a9a"));
                set(b, x + 1, y + 1, hex("#48406e"));
                if r.next() < 0.4 {
                    set(b, x + 2, y + 2, hex("#8a7ab8"));
                }
            }
        }),
        ("redmoss_top", |b, r| {
            speckle(
                b,
                r,
                &[
                    hex("#b04a38"),
                    hex("#a04230"),
                    hex("#c05642"),
                    hex("#943a2a"),
                    hex("#c86a50"),
                ],
            )
        }),
        ("redmoss_side", |b, r| {
            speckle(b, r, &[hex("#8a5f3c"), hex("#7d5535"), hex("#95683f")]);
            for x in 0..16 {
                let h = 3 + ((r.next() * 2.2) as i32);
                for y in 0..h {
                    set(
                        b,
                        x,
                        y,
                        [hex("#b04a38"), hex("#c05642")][((r.next() * 2.0) as usize).min(1)],
                    );
                }
            }
        }),
        ("hive", |b, r| {
            speckle(b, r, &[hex("#d8862a"), hex("#c87822"), hex("#e69634")]);
            for cy in 0..2i32 {
                for cx in 0..2i32 {
                    let ox = cx * 8 + (cy % 2) * 4;
                    let oy = cy * 8;
                    for a in 0..12 {
                        let x = (ox
                            + 3
                            + ((a as f32 / 12.0 * std::f32::consts::TAU).cos() * 2.6).round()
                                as i32)
                            & 15;
                        let y = (oy
                            + 3
                            + ((a as f32 / 12.0 * std::f32::consts::TAU).sin() * 2.6).round()
                                as i32)
                            & 15;
                        set(b, x, y, hex("#8a5210"));
                    }
                    set(b, (ox + 3) & 15, (oy + 3) & 15, hex("#5e3808"));
                }
            }
        }),
        ("murk_top", |b, r| {
            speckle(
                b,
                r,
                &[
                    hex("#1e5a4c"),
                    hex("#1a4f42"),
                    hex("#246656"),
                    hex("#16453a"),
                ],
            );
            for _ in 0..4 {
                set(
                    b,
                    (r.next() * 15.0) as i32,
                    (r.next() * 15.0) as i32,
                    hex("#4ee8b8"),
                );
            }
        }),
        ("murk_side", |b, r| {
            speckle(b, r, &[hex("#4a4238"), hex("#3f382f"), hex("#554c40")]);
            for x in 0..16 {
                let h = 3 + ((r.next() * 2.0) as i32);
                for y in 0..h {
                    set(
                        b,
                        x,
                        y,
                        [hex("#1e5a4c"), hex("#246656")][((r.next() * 2.0) as usize).min(1)],
                    );
                }
            }
        }),
        ("glow_shroom", |b, _r| {
            set(b, 7, 15, hex("#3a5248"));
            set(b, 8, 14, hex("#2e453c"));
            set(b, 7, 13, hex("#3a5248"));
            set(b, 8, 12, hex("#2e453c"));
            let c = hex("#4ee8b8");
            let h = hex("#b8ffe8");
            let d = hex("#2aa882");
            set(b, 6, 9, c);
            set(b, 7, 9, c);
            set(b, 8, 9, c);
            set(b, 9, 9, c);
            set(b, 5, 10, d);
            set(b, 10, 10, d);
            set(b, 6, 8, h);
            set(b, 7, 7, h);
            set(b, 8, 8, c);
            set(b, 9, 8, d);
            set(b, 7, 10, hex("#e8fff6"));
            set(b, 8, 10, hex("#e8fff6"));
        }),
        ("coal_ore", ore_coal),
        ("iron_ore", ore_iron),
        ("copper_ore", ore_copper),
        ("titanium_ore", ore_titanium),
        ("uranium_ore", ore_uranium),
        ("gold_ore", ore_gold),
        ("sodium_plant", |b, _r| {
            for (x, y) in [(7, 15), (8, 15), (7, 14), (8, 13), (7, 12)] {
                set(
                    b,
                    x,
                    y,
                    if y == 12 {
                        hex("#488a33")
                    } else if (x, y) == (8, 15) {
                        hex("#357024")
                    } else {
                        hex("#3f7d2c")
                    },
                );
            }
            let c = hex("#ffd23e");
            let h = hex("#fff2ae");
            let d = hex("#d9a80f");
            set(b, 7, 8, c);
            set(b, 8, 8, c);
            set(b, 7, 9, c);
            set(b, 8, 9, h);
            set(b, 6, 6, c);
            set(b, 10, 7, d);
            set(b, 7, 5, h);
            set(b, 9, 10, d);
            set(b, 5, 9, c);
            set(b, 9, 5, c);
        }),
        ("oxygen_plant", |b, _r| {
            for (x, y, c) in [
                (8, 15, "#3f7d2c"),
                (8, 14, "#357024"),
                (7, 13, "#3f7d2c"),
                (8, 12, "#488a33"),
            ] {
                set(b, x, y, hex(c));
            }
            let c = hex("#ff5a4e");
            let h = hex("#ffb0a8");
            let d = hex("#c22e24");
            set(b, 7, 8, c);
            set(b, 8, 8, c);
            set(b, 7, 9, c);
            set(b, 8, 9, h);
            set(b, 6, 7, d);
            set(b, 9, 7, c);
            set(b, 6, 10, c);
            set(b, 9, 10, d);
            set(b, 7, 6, h);
            set(b, 8, 11, c);
        }),
        ("carbon_fern", |b, r| {
            let pal = [hex("#2e6420"), hex("#3f7d2c"), hex("#244f19")];
            for _ in 0..12 {
                let x = 3 + ((r.next() * 10.0) as i32);
                let y = 4 + ((r.next() * 11.0) as i32);
                set(b, x, y, pal[((r.next() * 3.0) as usize).min(2)]);
            }
            set(b, 7, 15, hex("#244f19"));
            set(b, 8, 14, hex("#2e6420"));
            set(b, 7, 13, hex("#244f19"));
            set(b, 8, 12, hex("#2e6420"));
        }),
        ("glass", |b, _r| {
            for i in 0..16 {
                set(b, i, 0, hex("#cfeef5"));
                set(b, i, 15, hex("#cfeef5"));
                set(b, 0, i, hex("#cfeef5"));
                set(b, 15, i, hex("#cfeef5"));
            }
            set(b, 3, 3, hex("#ffffffcc"));
            set(b, 4, 4, hex("#ffffff99"));
            set(b, 5, 5, hex("#ffffff66"));
        }),
        ("lamp_on", |b, r| {
            speckle(b, r, &[hex("#ffe9a8"), hex("#fff3c8"), hex("#ffdf8e")]);
            for i in 0..16 {
                set(b, i, 0, hex("#8a6b2d"));
                set(b, i, 15, hex("#8a6b2d"));
                set(b, 0, i, hex("#8a6b2d"));
                set(b, 15, i, hex("#8a6b2d"));
            }
        }),
        ("metal", |b, r| {
            speckle(
                b,
                r,
                &[
                    hex("#9aa7b0"),
                    hex("#909da6"),
                    hex("#a4b1ba"),
                    hex("#8a97a0"),
                ],
            );
            for i in 0..16 {
                set(b, i, 0, hex("#b8c5ce"));
                set(b, 0, i, hex("#b8c5ce"));
                set(b, i, 15, hex("#6a7780"));
                set(b, 15, i, hex("#6a7780"));
            }
            for (x, y) in [(2, 2), (13, 2), (2, 13), (13, 13)] {
                set(b, x, y, hex("#5f6b73"));
            }
        }),
        ("metal_dark", |b, r| {
            speckle(b, r, &[hex("#4e5a63"), hex("#46525b"), hex("#57636c")]);
            for i in 0..16 {
                set(b, i, 0, hex("#68747d"));
                set(b, 0, i, hex("#68747d"));
                set(b, i, 15, hex("#333d44"));
                set(b, 15, i, hex("#333d44"));
            }
        }),
        ("vent", |b, r| {
            speckle(b, r, &[hex("#4e5a63"), hex("#46525b")]);
            for y in (2..14).step_by(3) {
                for x in 2..14 {
                    set(b, x, y, hex("#222a30"));
                    set(b, x, y + 1, hex("#68747d"));
                }
            }
        }),
        ("furnace_front", |b, r| {
            speckle(b, r, &[hex("#8c8c8c"), hex("#828282"), hex("#969696")]);
            for y in 8..14 {
                for x in 4..12 {
                    set(b, x, y, hex("#1d1d1d"));
                }
            }
            for x in 3..13 {
                set(b, x, 7, hex("#5a5a5a"));
                set(b, x, 14, hex("#5a5a5a"));
            }
        }),
        ("furnace_on", |b, r| {
            speckle(b, r, &[hex("#8c8c8c"), hex("#828282"), hex("#969696")]);
            let flame = [
                hex("#ff8c1a"),
                hex("#ffb31a"),
                hex("#ff6600"),
                hex("#ffd21a"),
            ];
            for y in 8..14 {
                for x in 4..12 {
                    set(b, x, y, flame[((r.next() * 4.0) as usize).min(3)]);
                }
            }
            for x in 3..13 {
                set(b, x, 7, hex("#5a5a5a"));
                set(b, x, 14, hex("#5a5a5a"));
            }
        }),
        ("belt", |b, r| {
            speckle(b, r, &[hex("#3a4148"), hex("#333a40"), hex("#424a52")]);
            for x in 0..16 {
                set(b, x, 0, hex("#586269"));
                set(b, x, 15, hex("#586269"));
            }
            for oy in [2i32, 10] {
                set(b, 3, oy, hex("#ffcf4d"));
                set(b, 4, oy + 1, hex("#ffcf4d"));
                set(b, 5, oy + 2, hex("#ffcf4d"));
                set(b, 4, oy + 3, hex("#ffcf4d"));
                set(b, 3, oy + 4, hex("#ffcf4d"));
                set(b, 9, oy, hex("#e6b23a"));
                set(b, 10, oy + 1, hex("#e6b23a"));
                set(b, 11, oy + 2, hex("#e6b23a"));
                set(b, 10, oy + 3, hex("#e6b23a"));
                set(b, 9, oy + 4, hex("#e6b23a"));
            }
        }),
        ("belt_turn", |b, r| {
            speckle(b, r, &[hex("#3a4148"), hex("#333a40"), hex("#424a52")]);
            for x in 0..16 {
                set(b, x, 0, hex("#586269"));
            }
            for y in 0..16 {
                set(b, 0, y, hex("#586269"));
            }
            for a in 0..26 {
                let t = a as f32 / 25.0 * std::f32::consts::FRAC_PI_2;
                let x = (15.0 - t.cos() * 12.0).round() as i32;
                let y = (15.0 - t.sin() * 12.0).round() as i32;
                set(b, x, y, hex("#ffcf4d"));
                let x2 = (15.0 - t.cos() * 6.0).round() as i32;
                let y2 = (15.0 - t.sin() * 6.0).round() as i32;
                set(b, x2, y2, hex("#e6b23a"));
            }
            set(b, 13, 12, hex("#ffcf4d"));
            set(b, 12, 13, hex("#ffcf4d"));
        }),
        ("wind_pole", |b, r| {
            speckle(b, r, &[hex("#c8d2d8"), hex("#bcc6cc"), hex("#d2dce2")]);
            for i in 0..16 {
                set(b, 0, i, hex("#98a2a8"));
                set(b, 15, i, hex("#98a2a8"));
            }
            for (x, y) in [(7, 3), (8, 3), (7, 10), (8, 10)] {
                set(b, x, y, hex("#8a97a0"));
            }
        }),
        ("miner_top", |b, r| {
            speckle(b, r, &[hex("#9aa7b0"), hex("#909da6"), hex("#a4b1ba")]);
            for y in 4..12 {
                for x in 4..12 {
                    set(b, x, y, hex("#333d44"));
                }
            }
            for i in 5..11 {
                set(b, i, i, hex("#ffcf4d"));
                set(b, 16 - i, i, hex("#ffcf4d"));
            }
            for i in 0..16 {
                set(b, i, 0, hex("#b8c5ce"));
                set(b, 0, i, hex("#b8c5ce"));
                set(b, i, 15, hex("#6a7780"));
                set(b, 15, i, hex("#6a7780"));
            }
        }),
        ("assembler_top", |b, r| {
            speckle(b, r, &[hex("#9aa7b0"), hex("#909da6"), hex("#a4b1ba")]);
            for y in 3..13 {
                for x in 3..13 {
                    set(b, x, y, hex("#1a2a38"));
                }
            }
            set(b, 7, 7, hex("#35e0e8"));
            set(b, 8, 7, hex("#35e0e8"));
            set(b, 7, 8, hex("#35e0e8"));
            set(b, 8, 8, hex("#7ff5fa"));
            for i in 0..16 {
                set(b, i, 0, hex("#b8c5ce"));
                set(b, 0, i, hex("#b8c5ce"));
                set(b, i, 15, hex("#6a7780"));
                set(b, 15, i, hex("#6a7780"));
            }
        }),
        ("solar_top", |b, r| {
            let cells = [hex("#16294e"), hex("#1a3160"), hex("#122342")];
            for y in 0..16 {
                for x in 0..16 {
                    if x % 5 == 0 || y % 8 == 7 {
                        set(b, x, y, hex("#8a97a0"));
                    } else {
                        set(b, x, y, cells[((r.next() * 3.0) as usize).min(2)]);
                    }
                }
            }
            for (x, y) in [(3, 2), (8, 4), (12, 9)] {
                set(b, x, y, hex("#4a6dc0"));
            }
        }),
        ("chest_side", |b, r| {
            speckle(b, r, &[hex("#a8824f"), hex("#9d7948"), hex("#b28a55")]);
            for i in 0..16 {
                set(b, i, 0, hex("#7a5c35"));
                set(b, i, 15, hex("#7a5c35"));
                set(b, 0, i, hex("#7a5c35"));
                set(b, 15, i, hex("#7a5c35"));
            }
            for x in 0..16 {
                set(b, x, 6, hex("#63482a"));
            }
            set(b, 7, 6, hex("#d8d8d8"));
            set(b, 8, 6, hex("#d8d8d8"));
            set(b, 7, 7, hex("#b8b8b8"));
            set(b, 8, 7, hex("#b8b8b8"));
        }),
        ("refinery_side", |b, r| {
            speckle(b, r, &[hex("#4e5a63"), hex("#46525b"), hex("#57636c")]);
            for y in 3..13 {
                set(b, 4, y, hex("#ff8c1a"));
                set(b, 5, y, hex("#c9641a"));
                set(b, 10, y, hex("#35e0e8"));
                set(b, 11, y, hex("#1a8a90"));
            }
            for i in 0..16 {
                set(b, i, 0, hex("#68747d"));
                set(b, i, 15, hex("#333d44"));
            }
        }),
        ("reactor_side", |b, r| {
            speckle(b, r, &[hex("#4e5a63"), hex("#46525b"), hex("#57636c")]);
            let core = [hex("#69d436"), hex("#a2f078"), hex("#4caf1e")];
            for y in 4..12 {
                for x in 6..10 {
                    set(b, x, y, core[((r.next() * 3.0) as usize).min(2)]);
                }
            }
            for i in 0..16 {
                set(b, i, 0, hex("#68747d"));
                set(b, 0, i, hex("#68747d"));
                set(b, i, 15, hex("#333d44"));
                set(b, 15, i, hex("#333d44"));
            }
        }),
        ("launchpad_top", |b, r| {
            speckle(b, r, &[hex("#4e5a63"), hex("#46525b")]);
            for i in 0..16 {
                if i % 4 < 2 {
                    set(b, i, 0, hex("#ffcf4d"));
                    set(b, i, 15, hex("#ffcf4d"));
                    set(b, 0, i, hex("#ffcf4d"));
                    set(b, 15, i, hex("#ffcf4d"));
                }
            }
            for a in 0..40 {
                let x = 8 + ((a as f32 / 40.0 * std::f32::consts::TAU).cos() * 5.0).round() as i32;
                let y = 8 + ((a as f32 / 40.0 * std::f32::consts::TAU).sin() * 5.0).round() as i32;
                set(b, x, y, hex("#ffcf4d"));
            }
            for (x, y) in [(7, 8), (8, 8), (8, 7), (7, 7)] {
                set(b, x, y, hex("#ffcf4d"));
            }
        }),
        ("storage_top", |b, r| {
            speckle(b, r, &[hex("#a8824f"), hex("#9d7948")]);
            for i in 0..16 {
                set(b, i, 0, hex("#7a5c35"));
                set(b, i, 15, hex("#7a5c35"));
                set(b, 0, i, hex("#7a5c35"));
                set(b, 15, i, hex("#7a5c35"));
            }
        }),
        ("medbay_top", |b, r| {
            speckle(b, r, &[hex("#4e5a63"), hex("#46525b"), hex("#57636c")]);
            for y in 4..11 {
                set(b, 7, y, hex("#7dff8a"));
                set(b, 8, y, hex("#7dff8a"));
            }
            for x in 4..11 {
                set(b, x, 7, hex("#7dff8a"));
                set(b, x, 8, hex("#7dff8a"));
            }
            for i in 0..16 {
                set(b, i, 0, hex("#68747d"));
                set(b, 0, i, hex("#68747d"));
                set(b, i, 15, hex("#333d44"));
                set(b, 15, i, hex("#333d44"));
            }
        }),
        ("slab", |b, r| {
            speckle(
                b,
                r,
                &[
                    hex("#8c8c8c"),
                    hex("#828282"),
                    hex("#969696"),
                    hex("#7a7a7a"),
                ],
            );
            for i in 0..16 {
                set(b, i, 0, hex("#a8a8a8"));
                set(b, i, 1, hex("#9c9c9c"));
                set(b, i, 15, hex("#5a5a5a"));
            }
            for x in (2..14).step_by(4) {
                set(b, x, 8, hex("#9c9c9c"));
                set(b, x + 1, 9, hex("#9c9c9c"));
            }
        }),
        ("concrete", |b, r| {
            speckle(
                b,
                r,
                &[
                    hex("#9aa3ab"),
                    hex("#8f989f"),
                    hex("#a5aeb6"),
                    hex("#848d94"),
                ],
            );
            for i in 0..16 {
                set(b, i, 0, hex("#b8c0c7"));
                set(b, 0, i, hex("#a8b0b8"));
            }
            for (x, y) in [(3, 4), (4, 5), (11, 9), (12, 10)] {
                set(b, x, y, hex("#7a828a"));
            }
        }),
        ("meadow", |b, r| nature::earth(b, r, "meadow", "85ae4b")),
        ("meadow_side", |b, r| {
            nature::earth(b, r, "meadow_side", "85ae4b")
        }),
        ("prairie", |b, r| nature::earth(b, r, "prairie", "b3a54d")),
        ("prairie_side", |b, r| {
            nature::earth(b, r, "prairie_side", "b3a54d")
        }),
        ("podzol", |b, r| nature::earth(b, r, "podzol", "705436")),
        ("peat", |b, r| nature::earth(b, r, "peat", "514332")),
        ("loam", |b, r| nature::earth(b, r, "loam", "533821")),
        ("clay", |b, r| nature::earth(b, r, "clay", "af6144")),
        ("granite", |b, r| nature::earth(b, r, "granite", "96827b")),
        ("limestone", |b, r| {
            nature::earth(b, r, "limestone", "c2b99a")
        }),
        ("slate", |b, r| nature::earth(b, r, "slate", "535869")),
        ("pine_log", |b, r| nature::earth(b, r, "pine_log", "573c2e")),
        ("birch_log", |b, r| {
            nature::earth(b, r, "birch_log", "e1dcc0")
        }),
        ("needles", |b, r| nature::canopy(b, r, "needles", "245344")),
        ("birch_leaf", |b, r| {
            nature::canopy(b, r, "birch_leaf", "86aa42")
        }),
        ("acacia_leaf", |b, r| {
            nature::canopy(b, r, "acacia_leaf", "a39b35")
        }),
        ("jungle_leaf", |b, r| {
            nature::canopy(b, r, "jungle_leaf", "267238")
        }),
        ("wildgrass", |b, r| {
            nature::flower(b, r, "wildgrass", "91ae46")
        }),
        ("poppy", |b, r| nature::flower(b, r, "poppy", "ed412a")),
        ("daisy", |b, r| nature::flower(b, r, "daisy", "fff1bd")),
        ("lavender", |b, r| {
            nature::flower(b, r, "lavender", "a687dc")
        }),
        ("reeds", |b, r| nature::flower(b, r, "reeds", "ccb370")),
        ("cattail", |b, r| nature::flower(b, r, "cattail", "8f4c20")),
        ("sage", |b, r| nature::flower(b, r, "sage", "a6ac7e")),
        ("cactus", |b, r| nature::flower(b, r, "cactus", "57933e")),
        ("bluebell", |b, r| {
            nature::flower(b, r, "bluebell", "6085de")
        }),
        ("cotton_grass", |b, r| {
            nature::flower(b, r, "cotton_grass", "f6eee4")
        }),
        ("shingles", |b, r| nature::earth(b, r, "shingles", "974c34")),
        ("fieldstone", |b, r| {
            nature::earth(b, r, "fieldstone", "79756b")
        }),
        ("gneiss", |b, r| {
            nature::relief(b, r, "rock", "595f61", "gneiss")
        }),
        ("shell_sand", |b, r| {
            nature::relief(b, r, "sand", "d7c698", "shell_sand")
        }),
        ("coralstone", |b, r| {
            nature::relief(b, r, "rock", "b48674", "coralstone")
        }),
        ("tidal_mud", |b, r| {
            nature::relief(b, r, "soil", "565731", "tidal_mud")
        }),
        ("silt", |b, r| {
            nature::relief(b, r, "soil", "807448", "silt")
        }),
        ("dune_sand", |b, r| {
            nature::relief(b, r, "sand", "dcad65", "dune_sand")
        }),
        ("redbed", |b, r| {
            nature::relief(b, r, "rock", "b05a38", "redbed")
        }),
        ("steppe", |b, r| {
            nature::relief(b, r, "turf", "b49d52", "steppe")
        }),
        ("steppe_side", |b, r| {
            nature::relief(b, r, "fringe", "b49d52", "steppe_side")
        }),
        ("scrub", |b, r| {
            nature::relief(b, r, "turf", "878341", "scrub")
        }),
        ("scrub_side", |b, r| {
            nature::relief(b, r, "fringe", "878341", "scrub_side")
        }),
        ("heath", |b, r| {
            nature::relief(b, r, "turf", "717335", "heath")
        }),
        ("heath_side", |b, r| {
            nature::relief(b, r, "fringe", "717335", "heath_side")
        }),
        ("cedar_duff", |b, r| {
            nature::relief(b, r, "soil", "615234", "cedar_duff")
        }),
        ("moss", |b, r| {
            nature::relief(b, r, "turf", "517732", "moss")
        }),
        ("moss_side", |b, r| {
            nature::relief(b, r, "fringe", "517732", "moss_side")
        }),
        ("humus", |b, r| {
            nature::relief(b, r, "soil", "563d2b", "humus")
        }),
        ("karst", |b, r| {
            nature::relief(b, r, "rock", "87916b", "karst")
        }),
        ("fell", |b, r| {
            nature::relief(b, r, "turf", "94ab53", "fell")
        }),
        ("fell_side", |b, r| {
            nature::relief(b, r, "fringe", "94ab53", "fell_side")
        }),
        ("till", |b, r| {
            nature::relief(b, r, "rock", "777579", "till")
        }),
        ("blue_ice", |b, r| {
            nature::relief(b, r, "ice", "91c5da", "blue_ice")
        }),
        ("larch_duff", |b, r| {
            nature::relief(b, r, "soil", "86703d", "larch_duff")
        }),
        ("beach_sand", |b, r| {
            nature::relief(b, r, "sand", "e7ce97", "beach_sand")
        }),
        ("chalk", |b, r| {
            nature::relief(b, r, "rock", "d9d1b8", "chalk")
        }),
        ("palm_log", |b, r| {
            nature::relief(b, r, "bark", "94714a", "palm_log")
        }),
        ("willow_log", |b, r| {
            nature::relief(b, r, "bark", "665438", "willow_log")
        }),
        ("cedar_log", |b, r| {
            nature::relief(b, r, "bark", "584339", "cedar_log")
        }),
        ("redwood_log", |b, r| {
            nature::relief(b, r, "bark", "87462f", "redwood_log")
        }),
        ("larch_log", |b, r| {
            nature::relief(b, r, "bark", "795135", "larch_log")
        }),
        ("mangrove_log", |b, r| {
            nature::relief(b, r, "bark", "644233", "mangrove_log")
        }),
        ("palm_leaf", |b, r| {
            nature::relief(b, r, "leaf", "629735", "palm_leaf")
        }),
        ("willow_leaf", |b, r| {
            nature::relief(b, r, "leaf", "86a644", "willow_leaf")
        }),
        ("cedar_leaf", |b, r| {
            nature::relief(b, r, "leaf", "275640", "cedar_leaf")
        }),
        ("redwood_leaf", |b, r| {
            nature::relief(b, r, "leaf", "285532", "redwood_leaf")
        }),
        ("larch_leaf", |b, r| {
            nature::relief(b, r, "leaf", "b8a137", "larch_leaf")
        }),
        ("mangrove_leaf", |b, r| {
            nature::relief(b, r, "leaf", "48792b", "mangrove_leaf")
        }),
        ("sea_lavender", |b, r| {
            nature::specimen(b, r, "spray", "ab8edd")
        }),
        ("sea_oats", |b, r| nature::specimen(b, r, "ear", "e1c079")),
        ("marsh_iris", |b, r| {
            nature::specimen(b, r, "bloom", "ffc535")
        }),
        ("rush", |b, r| nature::specimen(b, r, "rush", "8d992e")),
        ("lotus", |b, r| nature::specimen(b, r, "bloom", "ff9cad")),
        ("agave", |b, r| nature::specimen(b, r, "rosette", "75a898")),
        ("yucca", |b, r| nature::specimen(b, r, "spire", "ece2bc")),
        ("prickly", |b, r| nature::specimen(b, r, "pad", "eb574b")),
        ("sagebrush", |b, r| nature::specimen(b, r, "bush", "99a976")),
        ("feather", |b, r| nature::specimen(b, r, "ear", "e6d296")),
        ("rosemary", |b, r| nature::specimen(b, r, "spray", "828be1")),
        ("heather", |b, r| nature::specimen(b, r, "spire", "d579ac")),
        ("bilberry", |b, r| nature::specimen(b, r, "bush", "6360ba")),
        ("foxglove", |b, r| nature::specimen(b, r, "spire", "eb799e")),
        ("sorrel", |b, r| nature::specimen(b, r, "bloom", "e5caeb")),
        ("bracken", |b, r| nature::specimen(b, r, "frond", "6a9b36")),
        ("orchid", |b, r| nature::specimen(b, r, "spray", "ef8fc4")),
        ("banana", |b, r| nature::specimen(b, r, "frond", "6fa93b")),
        ("bromeliad", |b, r| {
            nature::specimen(b, r, "rosette", "ff6846")
        }),
        ("edelweiss", |b, r| {
            nature::specimen(b, r, "bloom", "f7edd1")
        }),
        ("gentian", |b, r| nature::specimen(b, r, "bloom", "4364eb")),
        ("saxifrage", |b, r| {
            nature::specimen(b, r, "spray", "fff4db")
        }),
        ("lichen", |b, r| nature::specimen(b, r, "mat", "a9b67e")),
        ("juniper", |b, r| nature::specimen(b, r, "bush", "466952")),
        ("beargrass", |b, r| {
            nature::specimen(b, r, "spire", "efeac2")
        }),
        ("anemone", |b, r| nature::specimen(b, r, "bloom", "f8f5ea")),
        ("sandstone", |b, r| {
            nature::earth(b, r, "fieldstone", "d1a66c")
        }),
        ("basalt_brick", |b, r| {
            nature::earth(b, r, "fieldstone", "515565")
        }),
        ("obsidian_brick", |b, r| {
            nature::earth(b, r, "fieldstone", "392e4d")
        }),
        ("ash_brick", |b, r| {
            nature::earth(b, r, "fieldstone", "926758")
        }),
    ];
    PAINTERS
}

impl Atlas {
    /// Default art set. All maps, icons and mip levels start from these pixels.
    pub fn build() -> Self {
        Self::from_painters(painters(), false)
    }

    /// Keep the original 16×16 painters and seeds for the pixel-art preset.
    pub fn build_classic() -> Self {
        Self::from_painters(painters(), true)
    }

    /// Painter keys in registration order; used by the B02 catalog audit to
    /// detect painters that were never registered as surface materials.
    pub(crate) fn painter_keys() -> Vec<&'static str> {
        painters().iter().map(|&(name, _)| name).collect()
    }

    /// Test hook: build an atlas whose registration order is `order` (a
    /// permutation of `0..painter_keys().len()`), used to prove that atlas
    /// order is not an ID source.
    #[cfg(test)]
    pub(crate) fn build_with_order(order: &[usize]) -> Option<Self> {
        let painters = painters();
        if order.len() != painters.len() {
            return None;
        }
        let mut seen = vec![false; painters.len()];
        let mut permuted: Vec<(&'static str, Painter)> = Vec::with_capacity(order.len());
        for &index in order {
            if index >= painters.len() || seen[index] {
                return None;
            }
            seen[index] = true;
            permuted.push(painters[index]);
        }
        Some(Self::from_painters(&permuted, false))
    }

    fn from_painters(painters: &[(&'static str, Painter)], classic: bool) -> Self {
        let index = painters
            .iter()
            .enumerate()
            .map(|(i, &(key, _))| (key, i))
            .collect();
        let mut atlas = Self {
            classic,
            index,
            tiles: vec![[Pixel::default(); TS * TS]; painters.len()],
            by_material: vec![None; crate::art::catalog::MATERIAL_COUNT + 1],
        };
        // B02 froze the original 1-based IDs. Derive each independent seed
        // from that ID, not the physical cell (even cutouts survive a repack).
        for material in crate::art::catalog::SURFACE_MATERIALS {
            let Some(&tile) = atlas.index.get(material.key) else {
                continue;
            };
            atlas.by_material[material.id.slot()] = Some(MaterialCell {
                tile,
                uv: Self::rect_at(tile),
            });
            let seed = (u32::from(material.id.raw()) - 1) * 7919 + 13;
            let mut rng = Rng::new(seed);
            let buf = &mut atlas.tiles[tile];
            let legacy = painters[tile].1;
            if classic {
                legacy(buf, &mut rng);
            } else {
                surfaces::paint(material.key, buf, &mut rng, legacy);
            }
        }
        debug_assert!(
            atlas.catalog_gaps().is_empty(),
            "B02 catalog/atlas mismatch: {:?}",
            atlas.catalog_gaps()
        );
        atlas
    }

    fn rect_at(index: usize) -> [f32; 4] {
        let col = index % 16;
        let row = index / 16;
        [
            col as f32 / 16.0,
            row as f32 / 16.0,
            (col + 1) as f32 / 16.0,
            (row + 1) as f32 / 16.0,
        ]
    }

    /// Registered materials with no painter, plus painters with no material
    /// row. Both directions matter: one is a broken block, the other a broken
    /// asset (R020).
    pub fn catalog_gaps(&self) -> Vec<String> {
        let mut gaps = Vec::new();
        for material in crate::art::catalog::SURFACE_MATERIALS {
            if !self.index.contains_key(material.key) {
                gaps.push(format!("material {} has no painter", material.key));
            }
        }
        for key in self.index.keys() {
            if crate::art::catalog::material_by_key(key).is_none() {
                gaps.push(format!("painter {key} has no material"));
            }
        }
        gaps.sort();
        gaps
    }

    /// UV rect for a stable surface-material ID.
    pub fn uv_rect_material(&self, id: crate::art::catalog::SurfaceMaterialId) -> Option<[f32; 4]> {
        Some(self.by_material.get(id.slot())?.as_ref()?.uv)
    }

    /// Atlas layer for a stable surface-material ID.
    pub fn tile_material(
        &self,
        id: crate::art::catalog::SurfaceMaterialId,
    ) -> Option<&[Pixel; 256]> {
        let cell = self.by_material.get(id.slot())?.as_ref()?;
        self.tiles.get(cell.tile)
    }

    pub fn tile_idx(&self, name: &str) -> usize {
        self.index
            .get(name)
            .copied()
            .unwrap_or_else(|| self.index[crate::art::catalog::FALLBACK_TILE])
    }

    pub fn tile(&self, name: &str) -> &[Pixel; 256] {
        &self.tiles[self.tile_idx(name)]
    }

    /// UV rect for a tile in Bevy convention (v=0 is image top, no flip).
    /// Returns [u0, v0, u1, v1] with v0 = top, v1 = bottom.
    pub fn uv_rect(&self, name: &str) -> [f32; 4] {
        Self::rect_at(self.tile_idx(name))
    }

    /// Flatten the atlas into an RGBA8 image (256×256).
    pub fn to_image(&self) -> Vec<u8> {
        let mut out = vec![0u8; 256 * 256 * 4];
        for (ti, tile) in self.tiles.iter().enumerate() {
            let col = ti % 16;
            let row = ti / 16;
            for (y, scanline) in tile.as_chunks::<TS>().0.iter().enumerate() {
                let d = ((row * TS + y) * 256 + col * TS) * 4;
                out[d..d + TS * 4].copy_from_slice(scanline.as_flattened());
            }
        }
        out
    }
}

// ================= Item icons (32×32) =================

fn provision(key: &str) -> Option<IconBuf> {
    let (color, id, meal) = match key {
        "greens" => ("7dd984", 0, false),
        "venison" => ("db5861", 1, false),
        "poultry" => ("f0956b", 2, false),
        "reef_flesh" => ("ef87ae", 3, false),
        "gel" => ("92a7ff", 4, false),
        "salt_gland" => ("d8bcfc", 5, false),
        "plume" => ("7cdbff", 6, false),
        "horn_fiber" => ("ffcf8f", 7, false),
        "volt_sac" => ("58f7ef", 8, false),
        "ration" => ("93db73", 0, true),
        "roast" => ("ff8853", 1, true),
        "smoked" => ("ffd563", 2, true),
        "chowder" => ("61dcfc", 3, true),
        "jelly" => ("b1a4ff", 4, true),
        "broth" => ("ef91db", 5, true),
        "banquet" => ("fff4ae", 6, true),
        _ => return None,
    };
    let mut b = [[[0; 4]; 32]; 32];
    let accent = hex(color);
    let rim = hex("182738");
    let steel = hex("95beca");
    if meal {
        // Vacuum meal pouch with a heat seal, inspection window and lot marks.
        for (x, y, w, h, c) in [
            (5, 4, 22, 24, rim),
            (7, 6, 18, 19, steel),
            (8, 8, 16, 16, hex("284052")),
            (9, 10, 14, 11, accent),
            (7, 5, 18, 2, accent),
            (8, 25, 16, 1, accent),
            (10, 11, 2, 8, hex("edfeff")),
        ] {
            icon_set(&mut b, x, y, w, h, c);
        }
        for j in 0..=id {
            icon_set(&mut b, 10 + j * 2, 22, 1, 2, steel);
        }
        for j in 0..3 {
            icon_set(&mut b, 14 + j * 3, 13 + j % 2, 2, 5, rim);
        }
    } else {
        for y in 3i32..29 {
            let t = y - 16;
            let w = if matches!(id, 0 | 6 | 7) {
                (14 - t.abs()) / 2 + 1
            } else {
                (162. - (t * t) as f32).max(0.).sqrt() as i32
            };
            let x = 16 - t / 3;
            icon_set(&mut b, x - w, y, w * 2 + 1, 1, rim);
            if w >= 2 {
                icon_set(
                    &mut b,
                    x - w + 1,
                    y,
                    w * 2 - 1,
                    1,
                    mul_p(accent, if y < 18 { 1. } else { 0.7 }),
                );
            }
            if w >= 4 {
                icon_set(&mut b, x - w + 2, y, 2, 1, mul_p(accent, 1.48));
            }
            if y % 5 == 0 {
                icon_set(&mut b, x, y, w, 1, rim);
            }
        }
    }
    Some(b)
}
pub type IconBuf = [[Pixel; 32]; 32];

fn icon_set(buf: &mut IconBuf, x: i32, y: i32, w: i32, h: i32, c: Pixel) {
    for yy in y..y + h {
        for xx in x..x + w {
            if (0..32).contains(&xx) && (0..32).contains(&yy) {
                buf[yy as usize][xx as usize] = c;
            }
        }
    }
}

/// scale/multiply an RGB pixel by f (source-atop darken).
fn mul_p(c: Pixel, f: f32) -> Pixel {
    let m = |v: u8| (v as f32 * f).round().clamp(0.0, 255.0) as u8;
    [m(c[0]), m(c[1]), m(c[2]), c[3]]
}

/// drawImage with a 2×2 affine matrix, nearest-neighbor, from a 16×16 tile scaled to (sx, sy).
fn affine_blit(
    dst: &mut IconBuf,
    src: &[Pixel; 256],
    m: [[f32; 2]; 2],
    tx: f32,
    ty: f32,
    sx: f32,
    sy: f32,
    darken: f32,
) {
    for sy_ in 0..TS {
        for sx_ in 0..TS {
            let u = sx_ as f32 / TS as f32 * sx;
            let v = sy_ as f32 / TS as f32 * sy;
            let dx = (m[0][0] * u + m[0][1] * v + tx).round() as i32;
            let dy = (m[1][0] * u + m[1][1] * v + ty).round() as i32;
            if (0..32).contains(&dx) && (0..32).contains(&dy) {
                let p = src[sy_ * TS + sx_];
                dst[dy as usize][dx as usize] = if darken < 1.0 { mul_p(p, darken) } else { p };
            }
        }
    }
}

/// Isometric block icon (blockIcon), resolved through stable material IDs.
fn block_icon(
    atlas: &Atlas,
    top: crate::art::catalog::SurfaceMaterialId,
    side: crate::art::catalog::SurfaceMaterialId,
    side2: crate::art::catalog::SurfaceMaterialId,
) -> IconBuf {
    let layer = |id| {
        atlas
            .tile_material(id)
            .unwrap_or_else(|| atlas.tile(crate::art::catalog::FALLBACK_TILE))
    };
    let mut buf = IconBuf::default();
    // top (unshaded)
    affine_blit(
        &mut buf,
        layer(top),
        [[1.0, -1.0], [0.5, 0.5]],
        16.0,
        1.0,
        15.0,
        15.0,
        1.0,
    );
    // left (25% black)
    affine_blit(
        &mut buf,
        layer(side),
        [[1.0, 0.0], [0.5, 1.0]],
        1.0,
        8.5,
        15.0,
        15.5,
        0.75,
    );
    // right (45% black)
    affine_blit(
        &mut buf,
        layer(side2),
        [[1.0, 0.0], [-0.5, 1.0]],
        16.0,
        16.0,
        15.0,
        15.5,
        0.55,
    );
    buf
}

/// Flat 2× nearest upscale (flatIcon), resolved through a stable material ID.
fn flat_icon(atlas: &Atlas, material: crate::art::catalog::SurfaceMaterialId) -> IconBuf {
    let mut buf = IconBuf::default();
    let src = atlas
        .tile_material(material)
        .unwrap_or_else(|| atlas.tile(crate::art::catalog::FALLBACK_TILE));
    for y in 0..TS {
        for x in 0..TS {
            let p = src[y * TS + x];
            for yy in 0..2 {
                for xx in 0..2 {
                    buf[y * 2 + yy][x * 2 + xx] = p;
                }
            }
        }
    }
    buf
}

fn ingot_icon(c1: &str, c2: &str) -> IconBuf {
    let mut buf = IconBuf::default();
    let dark = shade_p(c1, 0.6);
    let hi = hex(c2);
    icon_set(&mut buf, 6, 16, 20, 8, dark);
    icon_set(&mut buf, 4, 14, 20, 8, hex(c1));
    icon_set(&mut buf, 4, 12, 20, 3, hi);
    icon_set(&mut buf, 6, 24, 20, 1, shade_p(c1, 0.45));
    icon_set(&mut buf, 5, 13, 8, 1, hex("#ffffff88"));
    buf
}

fn crystal_icon(c1: &str, c2: &str) -> IconBuf {
    let mut buf = IconBuf::default();
    let d = shade_p(c1, 0.55);
    icon_set(&mut buf, 14, 4, 4, 4, hex(c2));
    icon_set(&mut buf, 12, 8, 8, 10, hex(c1));
    icon_set(&mut buf, 10, 12, 4, 8, d);
    icon_set(&mut buf, 18, 10, 6, 12, hex(c1));
    icon_set(&mut buf, 8, 18, 6, 8, hex(c1));
    icon_set(&mut buf, 20, 6, 2, 4, hex(c2));
    icon_set(&mut buf, 15, 9, 2, 5, hex("#ffffffaa"));
    icon_set(&mut buf, 6, 26, 20, 2, d);
    buf
}

fn chunk_icon(c1: &str) -> IconBuf {
    let mut buf = IconBuf::default();
    let d = shade_p(c1, 0.6);
    let h = shade_p(c1, 1.35);
    icon_set(&mut buf, 8, 10, 10, 9, hex(c1));
    icon_set(&mut buf, 16, 14, 8, 8, d);
    icon_set(&mut buf, 10, 18, 8, 6, d);
    icon_set(&mut buf, 12, 8, 4, 3, h);
    icon_set(&mut buf, 20, 12, 3, 2, h);
    icon_set(&mut buf, 7, 14, 3, 5, d);
    buf
}

fn fill_circle(buf: &mut IconBuf, cx: i32, cy: i32, r: f32, c: Pixel) {
    let r2 = r * r;
    for y in (cy as f32 - r).floor() as i32..=(cy as f32 + r).ceil() as i32 {
        for x in (cx as f32 - r).floor() as i32..=(cx as f32 + r).ceil() as i32 {
            let dx = x as f32 + 0.5 - cx as f32;
            let dy = y as f32 + 0.5 - cy as f32;
            if dx * dx + dy * dy <= r2 && (0..32).contains(&x) && (0..32).contains(&y) {
                buf[y as usize][x as usize] = c;
            }
        }
    }
}

fn gear_icon() -> IconBuf {
    let mut buf = IconBuf::default();
    let g = hex("#aab6bf");
    let d = hex("#77848d");
    let h = hex("#d5dde2");
    for a in 0..8 {
        let x = 16 + ((a as f32 / 8.0 * std::f32::consts::TAU).cos() * 11.0).round() as i32 - 2;
        let y = 16 + ((a as f32 / 8.0 * std::f32::consts::TAU).sin() * 11.0).round() as i32 - 2;
        icon_set(&mut buf, x, y, 5, 5, d);
    }
    fill_circle(&mut buf, 16, 16, 9.0, g);
    fill_circle(&mut buf, 14, 14, 4.0, h);
    fill_circle(&mut buf, 16, 16, 4.0, hex("#2c353b"));
    buf
}

fn circuit_icon() -> IconBuf {
    let mut buf = IconBuf::default();
    icon_set(&mut buf, 5, 7, 22, 18, hex("#1d7a3c"));
    icon_set(&mut buf, 5, 7, 22, 3, hex("#25914a"));
    icon_set(&mut buf, 9, 12, 5, 5, hex("#ffd24d"));
    icon_set(&mut buf, 19, 16, 6, 4, hex("#2c353b"));
    icon_set(&mut buf, 7, 20, 16, 1, hex("#d17f4a"));
    icon_set(&mut buf, 7, 10, 1, 11, hex("#d17f4a"));
    icon_set(&mut buf, 14, 14, 8, 1, hex("#d17f4a"));
    icon_set(&mut buf, 24, 9, 1, 8, hex("#d17f4a"));
    icon_set(&mut buf, 11, 22, 2, 3, hex("#c0c0c0"));
    icon_set(&mut buf, 17, 22, 2, 3, hex("#c0c0c0"));
    buf
}

fn data_icon() -> IconBuf {
    let mut buf = IconBuf::default();
    icon_set(&mut buf, 6, 6, 20, 20, hex("#122c48"));
    icon_set(&mut buf, 6, 6, 20, 4, hex("#1a3d63"));
    icon_set(&mut buf, 10, 13, 12, 2, hex("#35e0e8"));
    icon_set(&mut buf, 10, 17, 8, 2, hex("#35e0e8"));
    icon_set(&mut buf, 10, 21, 10, 1, hex("#2596a0"));
    icon_set(&mut buf, 24, 12, 2, 2, hex("#7dff8a"));
    for i in 0..4 {
        icon_set(&mut buf, 8 + i * 5, 3, 2, 3, hex("#8a97a0"));
        icon_set(&mut buf, 8 + i * 5, 26, 2, 3, hex("#8a97a0"));
    }
    buf
}

fn fuel_icon() -> IconBuf {
    let mut buf = IconBuf::default();
    icon_set(&mut buf, 10, 6, 12, 4, hex("#8a97a0"));
    icon_set(&mut buf, 8, 10, 16, 16, hex("#c0392b"));
    icon_set(&mut buf, 8, 10, 16, 5, hex("#e74c3c"));
    icon_set(&mut buf, 12, 15, 8, 7, hex("#f8d347"));
    icon_set(&mut buf, 14, 17, 4, 3, hex("#c0392b"));
    icon_set(&mut buf, 8, 26, 16, 2, hex("#7f2418"));
    icon_set(&mut buf, 13, 3, 6, 3, hex("#5f6b73"));
    buf
}

fn oxygen_icon() -> IconBuf {
    let mut buf = IconBuf::default();
    fill_circle(&mut buf, 13, 14, 8.0, hex("#c2392b"));
    fill_circle(&mut buf, 20, 20, 6.0, hex("#e74c3c"));
    fill_circle(&mut buf, 10, 11, 3.0, hex("#ffb3ab"));
    fill_circle(&mut buf, 19, 18, 2.0, hex("#ff8a80"));
    buf
}

fn wire_icon() -> IconBuf {
    let mut buf = IconBuf::default();
    // approximate arcs with circles/rings
    fill_circle(&mut buf, 16, 16, 10.0, hex("#d17f4a"));
    fill_circle(&mut buf, 16, 16, 6.5, [0, 0, 0, 0]);
    fill_circle(&mut buf, 16, 16, 9.0, hex("#f0a877"));
    fill_circle(&mut buf, 16, 16, 7.5, [0, 0, 0, 0]);
    buf
}

fn plate_icon() -> IconBuf {
    let mut buf = IconBuf::default();
    icon_set(&mut buf, 6, 8, 20, 16, hex("#8a97a0"));
    icon_set(&mut buf, 6, 8, 20, 4, hex("#aab6bf"));
    icon_set(&mut buf, 6, 22, 20, 2, hex("#5f6b73"));
    for (x, y) in [(9, 11), (21, 11), (9, 19), (21, 19)] {
        icon_set(&mut buf, x, y, 2, 2, hex("#4a545b"));
    }
    buf
}

fn warp_icon() -> IconBuf {
    let mut buf = IconBuf::default();
    // radial gradient approximation: nested filled circles
    let stops = [
        hex("#3a1d66"),
        hex("#6a3aa0"),
        hex("#8a55c8"),
        hex("#a872e0"),
        hex("#c090f0"),
        hex("#d8b8f8"),
        hex("#e0d0ff"),
    ];
    for (i, s) in stops.iter().enumerate() {
        let r = 12.0 * (1.0 - i as f32 / stops.len() as f32);
        fill_circle(&mut buf, 16, 16, r, *s);
    }
    fill_circle(&mut buf, 16, 16, 3.0, hex("#e0d0ff"));
    buf
}

fn antimatter_icon() -> IconBuf {
    let mut buf = IconBuf::default();
    let stops = [
        hex("#401030"),
        hex("#2a0a20"),
        hex("#1a0a2e"),
        hex("#120612"),
        hex("#000000"),
    ];
    for (i, s) in stops.iter().enumerate() {
        let r = 12.0 * (1.0 - i as f32 / stops.len() as f32);
        fill_circle(&mut buf, 16, 16, r, *s);
    }
    fill_circle(&mut buf, 16, 16, 5.0, hex("#e838a8"));
    fill_circle(&mut buf, 16, 16, 2.0, hex("#000000"));
    icon_set(&mut buf, 15, 15, 2, 2, hex("#ffffff"));
    buf
}

/// Mining laser icon (from ui.js laserIcon).
pub fn laser_icon() -> IconBuf {
    let mut buf = IconBuf::default();
    icon_set(&mut buf, 6, 14, 16, 6, hex("#4e5a63"));
    icon_set(&mut buf, 8, 12, 12, 2, hex("#68747d"));
    icon_set(&mut buf, 20, 15, 8, 4, hex("#333d44"));
    icon_set(&mut buf, 27, 14, 2, 6, hex("#c9641a"));
    icon_set(&mut buf, 9, 20, 3, 6, hex("#333d44"));
    icon_set(&mut buf, 10, 15, 5, 3, hex("#35e0e8"));
    icon_set(&mut buf, 5, 15, 2, 4, hex("#c9641a"));
    buf
}

/// Build the 32×32 icon for an item id. `laser` special-cases the mining laser.
pub fn item_icon(atlas: &Atlas, item_key: &str) -> IconBuf {
    if item_key == "laser" {
        return laser_icon();
    }
    let Some(def) = crate::data::item_by_key(item_key) else {
        return IconBuf::default();
    };
    if let Some(bkey) = def.icon_block {
        let b = crate::data::block_by_key(bkey);
        if b.cross {
            return flat_icon(atlas, crate::art::catalog::cross_material(b.id));
        }
        // Same stable IDs as the mesher: top (+Y), side (+X), front (+Z).
        let top = crate::art::catalog::face_material(b.id, 2);
        let side = crate::art::catalog::face_material(b.id, 0);
        let front = crate::art::catalog::face_material(b.id, 4);
        return block_icon(atlas, top, side, front);
    }
    // Several equipment recipes recycle their ingredient's icon_fn. Give
    // each actual module its own glyph before resolving those aliases.
    if def.equipment.is_some()
        && let Some(icon) = supplies::equipment(item_key)
    {
        return icon;
    }
    if let Some(icon) = provision(item_key) {
        return icon;
    }
    match def.icon_fn {
        Some("carbon") => crystal_icon("#3a3a3a", "#6e6e6e"),
        Some("iron_ore") => chunk_icon("#d8af93"),
        Some("copper_ore") => chunk_icon("#d17f4a"),
        Some("titanium_ore") => chunk_icon("#cdd6dd"),
        Some("gold_ore") => chunk_icon("#f5cd3a"),
        Some("iron") => ingot_icon("#b8c4cc", "#e2eaef"),
        Some("copper") => ingot_icon("#d17f4a", "#f0a877"),
        Some("titanium") => ingot_icon("#dfe8ee", "#ffffff"),
        Some("gold") => ingot_icon("#f5cd3a", "#ffe98a"),
        Some("gear") => gear_icon(),
        Some("wire") => wire_icon(),
        Some("circuit") => circuit_icon(),
        Some("plate") => plate_icon(),
        Some("data") => data_icon(),
        Some("fuel") => fuel_icon(),
        Some("warp") => warp_icon(),
        Some("antimatter") => antimatter_icon(),
        Some("oxygen") => oxygen_icon(),
        Some("coal") => chunk_icon("#2f2f2f"),
        Some("sodium") => crystal_icon("#ffd23e", "#fff2ae"),
        Some("uranium") => crystal_icon("#69d436", "#c6ff9e"),
        Some("tritium") => crystal_icon("#4da6ff", "#b3dbff"),
        Some("basalt_shard") => chunk_icon("#3a3a42"),
        Some("cryocrystal") => crystal_icon("#69dce8", "#d8fbff"),
        Some("sulfur") => crystal_icon("#d8c63a", "#fff38a"),
        Some("resin") => crystal_icon("#d69232", "#ffd478"),
        Some("ferrite") => chunk_icon("#9a5a38"),
        Some("spores") => crystal_icon("#9a5fd0", "#e0b8ff"),
        Some("enzyme") => crystal_icon("#2e8a72", "#7dffcf"),
        Some("chitin") => chunk_icon("#d8862a"),
        Some("obsidian_shard") => crystal_icon("#24242d", "#7a6aa8"),
        Some("salt_crystal") => crystal_icon("#dce8ee", "#ffffff"),
        Some("silica") | Some("silicon_wafer") => crystal_icon("#96a8b8", "#e2f2ff"),
        Some("nickel") => chunk_icon("#91a58f"),
        Some("cobalt") => chunk_icon("#356ec8"),
        Some("polymer") | Some("biofiber") => plate_icon(),
        Some("acid") => crystal_icon("#b8d932", "#ecff82"),
        Some("coolant") => crystal_icon("#35bfe0", "#b8f4ff"),
        Some("heat_alloy") | Some("ship_alloy") => ingot_icon("#596673", "#d8e2ea"),
        Some("superconductor") => wire_icon(),
        Some("battery_cell") => supplies::battery(false),
        Some("hazard_cell") => supplies::battery(true),
        Some("filter_core") | Some("advanced_circuit") => circuit_icon(),
        Some("fluid_canister") => supplies::canister(false),
        Some("oxygen_cell") => supplies::canister(true),
        Some("medkit") => supplies::medkit(),
        Some("laser") => laser_icon(),
        _ => crystal_icon("#888888", "#cccccc"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::art::catalog;

    fn opaque_pixels(icon: &IconBuf) -> usize {
        icon.iter()
            .flat_map(|row| row.iter())
            .filter(|pixel| pixel[3] > 0)
            .count()
    }

    #[test]
    fn classic_pixels_and_uvs_survive_the_full_art_update() {
        let classic = Atlas::build_classic();
        let modern = Atlas::build();
        assert_eq!(classic.index, modern.index);
        for (cell, &(key, paint)) in painters().iter().enumerate() {
            let mut reference = [[0; 4]; TS * TS];
            paint(&mut reference, &mut Rng::new(cell as u32 * 7919 + 13));
            assert_eq!(classic.tile(key), &reference, "original {key} changed");
            assert_eq!(classic.uv_rect(key), modern.uv_rect(key));
            if cell < 62 {
                assert_ne!(
                    modern.tile(key),
                    &reference,
                    "missing default art for {key}"
                );
            } else {
                // New materials have a single painter shared by both packs.
                assert!(modern.tile(key).iter().any(|p| p[3] > 0), "empty {key}");
            }
            let cutout = crate::data::BLOCKS.iter().any(|b| {
                (b.cross || b.fancy) && catalog::material_key(catalog::cross_material(b.id)) == key
            });
            if key != "glass" && !cutout {
                assert!(
                    modern.tile(key).iter().all(|p| p[3] == 255),
                    "hole in {key}"
                );
            }
        }
    }

    #[test]
    fn canopy_and_harvestables_have_distinct_grounded_silhouettes() {
        let atlas = Atlas::build();
        let mut shapes = std::collections::HashSet::new();
        for key in [
            "leaves",
            "sodium_plant",
            "oxygen_plant",
            "carbon_fern",
            "glow_shroom",
        ] {
            let tile = atlas.tile(key);
            let alpha = tile.map(|p| p[3]);
            assert!(alpha.iter().all(|&a| a == 0 || a == 255));
            assert!(shapes.insert(alpha), "{key} only changed hue");
            let covered = alpha.iter().filter(|&&a| a == 255).count();
            if key == "leaves" {
                assert!((145..195).contains(&covered));
            } else {
                assert!((70..128).contains(&covered));
                assert_eq!(
                    &alpha[15 * TS + 7..15 * TS + 9],
                    &[255, 255],
                    "roots of {key}"
                );
                assert!(
                    alpha
                        .as_chunks::<TS>()
                        .0
                        .iter()
                        .skip(1)
                        .all(|row| row.contains(&255)),
                    "{key} detached crown"
                );
            }
        }
        assert!(
            atlas
                .tile("water")
                .iter()
                .all(|&[r, g, b, _]| r.abs_diff(b) < 10 && g.abs_diff(b) < 10)
        );
    }

    #[test]
    fn repacking_preserves_seeds_and_uploads_the_right_scanlines() {
        let atlas = Atlas::build();
        let order: Vec<_> = (0..painters().len()).rev().collect();
        let repacked = Atlas::build_with_order(&order).unwrap();
        let upload = repacked.to_image();
        assert_eq!(upload.len(), 256 * 256 * 4);
        for mat in catalog::SURFACE_MATERIALS {
            let tile = repacked.tile_material(mat.id).unwrap();
            assert_eq!(tile, atlas.tile(mat.key), "seed moved for {}", mat.key);
            let cell = repacked.index[mat.key];
            for (y, row) in tile.as_chunks::<TS>().0.iter().enumerate() {
                let start = ((cell / 16 * TS + y) * 256 + cell % 16 * TS) * 4;
                assert_eq!(&upload[start..start + TS * 4], row.as_flattened());
            }
        }
        assert_eq!(repacked.tile("missing"), atlas.tile(catalog::FALLBACK_TILE));
        for id in [
            catalog::SurfaceMaterialId::UNKNOWN,
            catalog::SurfaceMaterialId::new(u16::MAX),
        ] {
            assert!(repacked.tile_material(id).is_none());
            assert!(repacked.uv_rect_material(id).is_none());
        }
    }

    #[test]
    fn b03_mips_use_the_selected_art_and_preserve_cutout_coverage() {
        use crate::art::build_catalog_chains;
        let modern = Atlas::build();
        let classic = Atlas::build_classic();
        let mips = build_catalog_chains(&modern).unwrap();
        let original = build_catalog_chains(&classic).unwrap();
        assert_eq!(mips.len(), catalog::MATERIAL_COUNT);
        for (chain, old) in mips.iter().zip(&original) {
            assert_eq!(chain.material, old.material);
            let tile = modern.tile_material(chain.material).unwrap();
            assert_eq!(chain.levels[0].pixels.as_slice(), tile.as_flattened());
            assert_eq!(
                old.levels[0].pixels.as_slice(),
                classic.tile_material(old.material).unwrap().as_flattened()
            );
            if catalog::material_key(chain.material) == "glass" {
                let mean = |pixels: &[u8]| {
                    pixels
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .map(|p| p[3] as f32)
                        .sum::<f32>()
                        / (pixels.len() / 4) as f32
                };
                let expected = mean(&chain.levels[0].pixels);
                assert!((20.0..80.0).contains(&expected));
                for level in &chain.levels {
                    assert!((mean(&level.pixels) - expected).abs() < 2.0);
                }
            }
        }
        let stats = crate::art::coverage_stats(&mips);
        assert_eq!(stats.len(), 51);
        for stat in stats {
            assert!(stat.worst_step <= 0.15, "cutout coverage drift {stat:?}");
        }
    }

    #[test]
    fn ore_seams_read_as_different_shapes_even_without_hue() {
        let atlas = Atlas::build();
        let mut masks = std::collections::HashSet::new();
        for key in [
            "coal_ore",
            "iron_ore",
            "copper_ore",
            "titanium_ore",
            "uranium_ore",
            "gold_ore",
        ] {
            let mut mask = [0u16; TS];
            for (i, &[r, g, b, _]) in atlas.tile(key).iter().enumerate() {
                // Host rock is neutral warm grey. Coal is darker than the
                // host's deepest cut; metallic facets have stronger chroma.
                if r < 90 || r.max(g).max(b) - r.min(g).min(b) > 24 || r > 195 {
                    mask[i / TS] |= 1 << (i % TS);
                }
            }
            let area: u32 = mask.iter().map(|row| row.count_ones()).sum();
            assert!((20..=100).contains(&area), "{key} area: {area}");
            assert!(masks.insert(mask), "{key} only changed hue");
        }
    }

    #[test]
    fn art_produces_localized_b04_emission_and_relief() {
        use crate::art::pbr;
        let atlas = Atlas::build();
        for material in catalog::SURFACE_MATERIALS {
            let tile = atlas.tile_material(material.id).unwrap();
            let profile = pbr::surface_pbr(material);
            let mask = pbr::build_emission_map(tile, &profile);
            let lit = mask.as_chunks::<4>().0.iter().filter(|p| p[0] != 0).count();
            assert_eq!(
                lit > 0,
                material.emission.is_some(),
                "{} mask",
                material.key
            );
            assert!(lit < TS * TS / 2, "{} lost its housing", material.key);
        }
        let off = atlas.tile("furnace_front");
        let on = atlas.tile("furnace_on");
        assert_ne!(off, on);
        for i in 0..TS * TS {
            if !(3..13).contains(&(i % TS)) || !(7..13).contains(&(i / TS)) {
                assert_eq!(off[i], on[i], "furnace housing changed when lit");
            }
        }
        for key in ["dirt", "grass_top", "stone", "planks", "vent", "metal"] {
            let profile = pbr::surface_pbr(catalog::material_by_key(key).unwrap());
            let normals = pbr::build_normal_map(atlas.tile(key), profile.normal_strength);
            assert!(
                normals.as_chunks::<4>().0.iter().any(|n| n[2] < 255),
                "flat {key}"
            );
            let orm = pbr::build_orm_map(atlas.tile(key), &profile);
            assert!(
                orm.as_chunks::<4>().0.iter().any(|p| p[1] != orm[1]),
                "flat roughness on {key}"
            );
            assert!(
                orm.as_chunks::<4>()
                    .0
                    .iter()
                    .all(|p| p[0] == 255 && (p[2] > 128) == (key == "metal"))
            );
        }
    }

    #[test]
    fn suit_and_supply_icons_do_not_alias_their_ingredients() {
        let atlas = Atlas::build();
        let mut images = std::collections::HashSet::new();
        for key in [
            "oxygen",
            "oxygen_cell",
            "fluid_canister",
            "battery_cell",
            "hazard_cell",
            "medkit",
            "laser",
        ] {
            let icon = item_icon(&atlas, key);
            assert!(opaque_pixels(&icon) > 0 && images.insert(icon), "{key}");
        }
        for item in crate::data::ITEMS
            .iter()
            .filter(|item| item.equipment.is_some())
        {
            let icon = item_icon(&atlas, item.key);
            assert!(
                opaque_pixels(&icon) > 0 && images.insert(icon),
                "{}",
                item.key
            );
            assert_ne!(icon, item_icon(&atlas, item.icon_fn.unwrap()));
        }
    }

    #[test]
    fn atlas_resolves_every_catalog_material() {
        let atlas = Atlas::build();
        assert!(
            atlas.catalog_gaps().is_empty(),
            "{:?}",
            atlas.catalog_gaps()
        );
        for material in catalog::SURFACE_MATERIALS {
            assert!(
                atlas.uv_rect_material(material.id).is_some(),
                "{} has no UV",
                material.key
            );
            assert!(
                atlas.tile_material(material.id).is_some(),
                "{} has no layer",
                material.key
            );
        }
    }

    #[test]
    fn block_item_icons_resolve_through_catalog_ids() {
        let atlas = Atlas::build();
        let mut block_items = 0;
        for item in crate::data::ITEMS {
            let Some(block_key) = item.icon_block else {
                continue;
            };
            block_items += 1;
            let icon = item_icon(&atlas, item.key);
            assert!(
                opaque_pixels(&icon) > 0,
                "{} ({block_key}) produced an empty icon",
                item.key
            );
        }
        assert!(block_items >= 40, "expected the block/machine item set");
        assert!(opaque_pixels(&item_icon(&atlas, "laser")) > 0);
    }

    #[test]
    fn cross_icons_use_the_side_layer() {
        let atlas = Atlas::build();
        let fern = crate::data::block_by_key("fern");
        assert!(fern.cross, "fixture must be a cross block");
        let expected = atlas
            .tile_material(catalog::cross_material(fern.id))
            .expect("fern material");
        let flat = flat_icon(&atlas, catalog::cross_material(fern.id));
        for y in 0..TS {
            for x in 0..TS {
                assert_eq!(flat[y * 2][x * 2], expected[y * TS + x]);
            }
        }
    }
}
