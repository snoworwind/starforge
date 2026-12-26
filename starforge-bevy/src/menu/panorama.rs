//! A small, deterministic landscape for the landing selector. Five slices of
//! the actual terrain function, drawn back-to-front with graded aerial haze.
//! The nearest slice crosses the landing anchor. Heights are compressed
//! to keep the skyline visible on mountain worlds.

use super::{CYAN, INK, PALE};
use crate::{
    data::{self, Biome, ids},
    rng::{Rng, hash2},
    world::WorldGen,
};
use bevy_egui::egui::{self, Color32, Rect, TextureHandle, TextureOptions, pos2, vec2};

const WIDTH: usize = 240;
const HEIGHT: usize = 52;

#[derive(Default)]
pub(super) struct Preview {
    key: Option<(u32, &'static str)>,
    texture: Option<TextureHandle>,
}

impl Preview {
    pub fn show(&mut self, ui: &mut egui::Ui, biome: &'static Biome, seed: u32) {
        if self.key != Some((seed, biome.key)) {
            let image = render(seed, biome);
            if let Some(texture) = &mut self.texture {
                texture.set(image, TextureOptions::NEAREST);
            } else {
                self.texture = Some(ui.ctx().load_texture(
                    "landing_view",
                    image,
                    TextureOptions::NEAREST,
                ));
            }
            self.key = Some((seed, biome.key));
        }
        let width = ui.available_width().clamp(1.0, 520.0);
        let height = (width * HEIGHT as f32 / WIDTH as f32).clamp(58.0, 105.0);
        let (rect, _) = ui.allocate_exact_size(vec2(width, height), egui::Sense::hover());
        if let Some(texture) = &self.texture {
            let crop = (width / height * HEIGHT as f32 / WIDTH as f32).min(1.0);
            let x = (1.0 - crop) * 0.65;
            let uv = Rect::from_min_max(pos2(x, 0.0), pos2(x + crop, 1.0));
            ui.painter().image(texture.id(), rect, uv, Color32::WHITE);
        }
        ui.painter().rect_stroke(
            rect,
            0,
            egui::Stroke::new(1.0, Color32::from_white_alpha(50)),
            egui::StrokeKind::Inside,
        );
    }
}

const SUN: Color32 = Color32::from_rgb(255, 216, 152);
const LAYERS: usize = 5;

fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

fn tone((r, g, b): (f32, f32, f32)) -> Color32 {
    Color32::from_rgb((r * 255.) as u8, (g * 255.) as u8, (b * 255.) as u8)
}

/// Paint in local pixel coordinates so that trees, pendants and hill crests
/// can leave the frame naturally even on the shortest, steepest slices.
fn dot(image: &mut egui::ColorImage, x: i32, y: i32, color: Color32) {
    if (0..WIDTH as i32).contains(&x) && (0..HEIGHT as i32).contains(&y) {
        image[(x as usize, y as usize)] = color;
    }
}

fn sky(image: &mut egui::ColorImage, g: &WorldGen, fog: Color32) -> i32 {
    let mut rng = Rng::new(g.seed ^ g.biome.tint ^ 0xa291);
    let sx = 141 + rng.range(56) as i32;
    let sy = 9 + rng.range(5) as i32;
    let moon = 38 + rng.range(45) as i32;
    let air = tone(g.biome.sky);
    let aurora = crate::space::aurora_strength(g.biome.key).powi(2);
    let zenith = INK.lerp_to_gamma(air, 0.45 - aurora * 0.35);
    for x in 0..WIDTH {
        let u = x as f32;
        let ribbon = 8. + 6. * g.noise.n2(u * 0.024, 7.2);
        let curtain = aurora * (0.64 + g.noise.n2(u * 0.117, 0.4) * 0.39);
        for y in 0..30 {
            let t = (y as f32 / 23.).min(1.);
            let mut col = zenith.lerp_to_gamma(air, t).lerp_to_gamma(fog, t * t);
            let d = ribbon - y as f32;
            if (-1. ..=8.).contains(&d) {
                col = col.lerp_to_gamma(CYAN, curtain * (1. - d.abs() / 8.));
            }
            let (dx, dy) = (x as i32 - moon, y as i32 - 9);
            if dx * dx + dy * dy <= 18 {
                let lit = (dx + 2).pow(2) + (dy - 1).pow(2) >= 17;
                col =
                    col.lerp_to_gamma(if lit { PALE } else { INK }, if lit { 0.67 } else { 0.19 });
            } else if y < 11 && rng.next() < 0.013 {
                col = col.lerp_to_gamma(PALE, 0.65);
            }
            let r2 = (sx - x as i32).pow(2) + (sy - y as i32).pow(2);
            col = if r2 <= 24 {
                SUN.lerp_to_gamma(Color32::WHITE, 0.87)
            } else {
                col.lerp_to_gamma(SUN, 0.72 / (1. + r2 as f32 * 0.008))
            };
            if y > 5 && y < 21 {
                let cloud = g.noise.n2(u * 0.032, y as f32 * 0.41)
                    + 0.35 * g.noise.n2(u * 0.086, y as f32 * 0.62);
                if cloud > 0.19 {
                    let light = PALE.lerp_to_gamma(SUN, (1. - cloud).max(0.));
                    col = col.lerp_to_gamma(light, (cloud * 0.75).min(0.5));
                }
            }
            image[(x, y)] = col;
        }
    }
    sx
}

#[derive(Clone, Copy)]
struct Column {
    block: u8,
    altitude: i32,
    trees: f32,
    shelf: Option<(i32, i32)>,
    ridge: i32,
    flooded: bool,
}

fn sample(g: &WorldGen, layer: usize, x: usize) -> Column {
    let stride = [6, 4, 3, 2, 1][layer];
    let wx = 96 + (x as i32 - WIDTH as i32 / 2) * stride;
    let wz = 96 - [464, 283, 157, 64, 0][layer];
    let (h, region) = g.column(wx as f32, wz as f32);
    let block = g.surface_block(h, region.map(|r| r.0));
    let altitude = h - g.sea();
    let flooded = altitude < 0 && (!g.biome.dry || g.biome.lava);
    let sea = 26 + 6 * layer as i32;
    // The reciprocal shoulder preserves the scale of shallow banks without
    // letting taller glaciers eat the entire strip. Keep suspended shelves
    // detached even when their world-space thickness falls below one pixel.
    let project = |dy: i32| {
        let rise = dy as f32 * (0.64 + 0.14 * layer as f32);
        sea - (rise / (1. + rise.abs() / sea as f32)).round() as i32
    };
    let ridge = if flooded { sea } else { project(altitude) };
    let shelf = g
        .island_span(wx as f32, wz as f32, h)
        .and_then(|(base, top)| {
            let lid = project(top - g.sea());
            let keel = (lid + 1 + (top - base) / 3).min(ridge - 3);
            (keel > lid).then_some((lid, keel))
        });
    Column {
        block,
        altitude,
        trees: g.tree_probability(region.map_or(1., |r| r.1)),
        shelf,
        ridge,
        flooded,
    }
}

fn liquid(g: &WorldGen, altitude: i32) -> Color32 {
    let tint = rgb(g.biome.water_tint);
    if g.biome.lava {
        return tint.lerp_to_gamma(rgb(0xffcb48), 0.65);
    }
    let shoal = match g.biome.key {
        "frozen" | "crystal" | "salt" => PALE,
        "alien" | "fungal" | "obsidian" => rgb(0xef8ff1),
        "ashen" | "ferrous" | "amber" => SUN,
        _ => CYAN,
    };
    let depth = (-altitude as f32 / 18.).clamp(0., 1.);
    tint.lerp_to_gamma(shoal, 0.64 * (1. - depth))
        .lerp_to_gamma(INK, depth * 0.35)
}

fn plant(
    image: &mut egui::ColorImage,
    g: &WorldGen,
    p: Column,
    x: usize,
    layer: usize,
    fog: Color32,
) {
    if layer < 1 || p.altitude <= 0 {
        return;
    }
    // Project a small footprint onto each pixel, keeping treeless regions
    // bare. Crown shape and density come from the sampled ground material.
    let mut rng = hash2(x as i32, layer as i32, 0xCA19, g.seed);
    let crystal = g.biome.crystals > p.trees;
    if rng.next() >= ((p.trees + g.biome.crystals) * (10 - layer) as f32).min(0.26) {
        return;
    }
    let trunk = INK.lerp_to_gamma(fog, (4 - layer) as f32 * 0.167);
    let h = 1 + layer as i32 + rng.range(3) as i32;
    let x = x as i32;
    let top = p.ridge - h;
    let mut put = |dx, dy, color| dot(image, x + dx, top + dy, color);
    for y in 0..h {
        put(0, y, trunk);
    }
    let green = rgb(0x37705a).lerp_to_gamma(trunk, 0.56);
    let tip = green.lerp_to_gamma(SUN, 0.4);
    if crystal {
        for y in 0..h {
            put(0, y, if y < h / 2 { PALE } else { CYAN });
            if y > 0 {
                put(1, y, rgb(0x426794));
            }
        }
        put(-1, h - 2, CYAN);
    } else if g.biome.mushroom || g.biome.key == "alien" {
        let color = if g.biome.key == "murk" {
            CYAN
        } else {
            rgb(0xf592dc)
        };
        for dx in -2..=2 {
            put(dx, 0, trunk);
            if dx != -2 && dx != 2 {
                put(dx, -1, color);
            }
        }
        put(1, 1, color);
    } else if p.block == ids::BEACH_SAND || g.biome.key == "ocean" {
        for dx in -3i32..=3 {
            put(dx, dx.abs() / 2, green);
        }
        put(1, -1, tip);
        put(-1, -1, green);
    } else if matches!(
        p.block,
        ids::SNOW | ids::PODZOL | ids::CEDAR_DUFF | ids::LARCH_DUFF
    ) {
        for y in 0..h - 1 {
            let r = (y + 1) / 3;
            for dx in -r..=r {
                put(
                    dx,
                    y,
                    if dx == r && p.block == ids::SNOW {
                        PALE
                    } else {
                        trunk
                    },
                );
            }
        }
    } else {
        for dy in -1i32..=1 {
            let r = if layer < 3 { 1 } else { 2 } - dy.abs();
            for dx in -r..=r {
                put(dx, dy, if dx == r && dy <= 0 { tip } else { green });
            }
        }
    }
}

fn render(seed: u32, b: &'static Biome) -> egui::ColorImage {
    let g = WorldGen::new(seed, b);
    let mut image = egui::ColorImage::filled([WIDTH, HEIGHT], INK);
    let fog = tone(b.fog).lerp_to_gamma(PALE, 0.19);
    let sx = sky(&mut image, &g, fog);
    for layer in 0..LAYERS {
        let slice: [Column; WIDTH] = std::array::from_fn(|x| sample(&g, layer, x));
        let haze = (4 - layer) as f32 * 0.182;
        for (x, p) in slice.iter().copied().enumerate() {
            let mut rng = hash2(x as i32, layer as i32, 0x4E2A, seed);
            // No column behind the next sea plane can remain visible.
            let bottom = (26 + 6 * (layer + 1)).min(HEIGHT);
            if p.flooded {
                let deep = liquid(&g, p.altitude).lerp_to_gamma(fog, haze * 0.48);
                let glint = (1. - (sx - x as i32).abs() as f32 / 13.).max(0.);
                let shore =
                    !slice[(x + 1).min(WIDTH - 1)].flooded || !slice[x.saturating_sub(1)].flooded;
                for y in p.ridge as usize..bottom {
                    let back = image[(x, (2 * p.ridge as usize).saturating_sub(y + 1))];
                    let flicker = rng.next();
                    let ripple =
                        hash2((x as i32 + (y as i32 % 3)) / 4, y as i32, 0xF72, seed).next();
                    let glint = (glint * ripple + if shore { 0.35 } else { 0. }).min(1.);
                    image[(x, y)] = if b.lava {
                        deep.lerp_to_gamma(rgb(0xae2715), (flicker + ripple) * 0.40)
                    } else {
                        deep.lerp_to_gamma(back, 0.13 + 0.30 * ripple)
                            .lerp_to_gamma(SUN, glint * (0.18 + flicker * 0.80))
                    };
                }
                continue;
            }
            let (red, green, blue) =
                crate::minimap::surface_color(data::block_by_id(p.block).key, p.altitude + g.sea());
            let soil = Color32::from_rgb(red, green, blue);
            let slope = slice[(x + 2).min(WIDTH - 1)].ridge - slice[x.saturating_sub(2)].ridge;
            let light =
                (0.12 + slope as f32 * (sx - x as i32).signum() as f32 * 0.063).clamp(0., 0.46);
            let cap = soil.lerp_to_gamma(SUN, light).lerp_to_gamma(fog, haze);
            let wall = soil
                .lerp_to_gamma(INK, 0.76 - light)
                .lerp_to_gamma(fog, haze);
            let fold = (5. * g.noise.n2(x as f32 * 0.046, layer as f32 + 0.3)) as i32;
            for y in p.ridge as usize..bottom {
                let depth = y - p.ridge as usize;
                let seam = (y as i32 + fold).rem_euclid(8) == 0;
                image[(x, y)] = if depth == 0 {
                    cap
                } else if depth == 1 || seam {
                    wall.lerp_to_gamma(cap, if depth == 1 { 0.49 } else { 0.13 })
                } else {
                    wall.lerp_to_gamma(INK, 0.13 * rng.next())
                };
            }
        }
        // Draw crowns after the entire slice so later columns do not cut
        // through the right half of silhouettes.
        for (x, p) in slice.into_iter().enumerate() {
            plant(&mut image, &g, p, x, layer, fog);
            if let Some((lid, keel)) = p.shelf {
                let cap = rgb(0xe685d9).lerp_to_gamma(fog, haze);
                let rock = rgb(0x362459).lerp_to_gamma(fog, haze);
                dot(&mut image, x as i32, lid, cap);
                for y in lid + 1..=keel {
                    dot(&mut image, x as i32, y, rock);
                }
                if hash2(x as i32, layer as i32, 0xF10A, seed).next() < 0.05 {
                    dot(&mut image, x as i32, keel + 1, CYAN);
                }
            }
        }
    }
    image
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::BIOMES;

    #[test]
    fn near_slice_crosses_the_landing_anchor_with_real_surface_and_sea() {
        for b in BIOMES {
            let g = WorldGen::new(11, b);
            for x in [0, 45, WIDTH / 2, WIDTH - 1] {
                let col = sample(&g, LAYERS - 1, x);
                let wx = 96 + x as i32 - WIDTH as i32 / 2;
                let h = g.height_at(wx as f32, 96.);
                let sub = g.sub_at(wx as f32, 96.);
                assert_eq!(col.altitude, h - g.sea());
                assert_eq!(col.block, g.surface_block(h, sub.map(|s| s.0)));
                assert_eq!(col.flooded, h < g.sea() && (!b.dry || b.lava));
            }
        }
    }

    #[test]
    fn water_has_bathymetry_and_shelves_leave_visible_air() {
        let ocean = WorldGen::new(11, data::biome_by_key("ocean"));
        let lava = WorldGen::new(11, data::biome_by_key("volcanic"));
        assert_ne!(liquid(&ocean, -2), liquid(&ocean, -18));
        assert_ne!(liquid(&ocean, -2), liquid(&lava, -2));
        let alien = WorldGen::new(11, data::biome_by_key("alien"));
        let mut shelves = 0;
        for layer in 0..LAYERS {
            for x in 0..WIDTH {
                let p = sample(&alien, layer, x);
                if let Some((lid, keel)) = p.shelf {
                    assert!(lid < keel && keel + 2 < p.ridge);
                    shelves += 1;
                }
            }
        }
        assert!(shelves > 10);
    }

    #[test]
    fn landscape_follows_seed_and_biome() {
        let first = render(42, &BIOMES[0]);
        assert_eq!(first, render(42, &BIOMES[0]));
        assert_ne!(first, render(43, &BIOMES[0]));
        for biome in &BIOMES[1..] {
            let image = render(42, biome);
            assert_eq!(image.size, [WIDTH, HEIGHT]);
            assert_ne!(first, image);
            assert!(image.pixels.iter().all(|px| px.a() == 255));
        }
    }
}
