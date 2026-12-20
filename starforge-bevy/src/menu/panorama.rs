//! A small, deterministic landscape for the landing selector. Five slices of
//! the actual terrain function, drawn back-to-front with graded aerial haze.
//! This is a stylized preview, not a promise of the exact spawn view.

use super::{CYAN, INK, PALE};
use crate::{data::Biome, rng::Rng, world::WorldGen};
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

fn render(seed: u32, b: &'static Biome) -> egui::ColorImage {
    let world = WorldGen::new(seed, b);
    let mut rng = Rng::new(seed ^ 0xa291);
    let rgb = |rgb: u32| Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8);
    let tone = |(r, g, b): (f32, f32, f32)| {
        Color32::from_rgb((r * 255.0) as u8, (g * 255.0) as u8, (b * 255.0) as u8)
    };
    let sky = tone(b.sky);
    let fog = tone(b.fog).lerp_to_gamma(PALE, 0.18);
    let sun = Color32::from_rgb(255, 231, 176);
    let sx = 141 + rng.range(56) as i32;
    let sy = 8 + rng.range(7) as i32;
    let mut image = egui::ColorImage::filled([WIDTH, HEIGHT], INK);
    for y in 0..HEIGHT {
        let t = (y as f32 / 25.0).min(1.0);
        let zenith = INK.lerp_to_gamma(sky, 0.46 + t * 0.54);
        let air = zenith.lerp_to_gamma(fog, t * t);
        for x in 0..WIDTH {
            let r2 = (sx - x as i32).pow(2) + (sy - y as i32).pow(2);
            image[(x, y)] = if r2 < 39 {
                sun.lerp_to_gamma(Color32::WHITE, 0.7)
            } else if y < 12 && rng.next() < 0.012 {
                air.lerp_to_gamma(PALE, 0.7)
            } else {
                air.lerp_to_gamma(sun, 0.66 / (1.0 + r2 as f32 * 0.01))
            };
        }
    }

    let surface = rgb(b.tint);
    let water = rgb(b.water_tint);
    for layer in 0..5 {
        let depth = layer as f32 * 0.25;
        let z = -260.0 + 65.0 * layer as f32;
        let line = 29 + layer * 5;
        let mut last = line;
        for x in 0..WIDTH {
            let wx = (x as i32 - 120) as f32 * (3.75 - depth * 2.5);
            let h = world.height_at(wx, z) - world.sea();
            let lake = h < 0 && (!b.dry || b.lava);
            let ridge = if lake {
                line
            } else {
                (line - (h as f32 * (0.39 + 0.34 * depth)) as i32).clamp(2, HEIGHT as i32)
            };
            let shade = ((ridge - last) as f32 * 0.07).clamp(-0.15, 0.18);
            let lit = surface.lerp_to_gamma(sun, 0.18 + shade);
            let rock = lit
                .lerp_to_gamma(INK, 0.66 + shade)
                .lerp_to_gamma(fog, (1.0 - depth) * 0.76);
            let grass = lit.lerp_to_gamma(rock, 0.75 - depth * 0.61);
            for y in ridge as usize..HEIGHT {
                image[(x, y)] = if lake {
                    let light = (1.0 - (sx - x as i32).abs() as f32 * 0.05).max(0.0);
                    water.lerp_to_gamma(sun, light * rng.next() * 0.8)
                } else if y as i32 <= ridge + 1 {
                    grass
                } else if (y + x / 9).is_multiple_of(6) {
                    rock.lerp_to_gamma(grass, 0.14)
                } else {
                    rock
                };
            }
            if h > 0
                && layer >= 2
                && x > 2
                && x + 3 < WIDTH
                && ridge >= 10
                && rng.next() < (b.trees * 4.0 + b.crystals).min(0.14)
            {
                let y = ridge as usize;
                let high = 3 + rng.range(5);
                let trunk = rock.lerp_to_gamma(INK, 0.33);
                for i in 1..=high {
                    image[(x, y - i)] = trunk;
                }
                let crown = if b.crystals > b.trees {
                    CYAN
                } else {
                    surface.lerp_to_gamma(trunk, 0.48)
                };
                let radius = if b.mushroom { 2 } else { 1 };
                for xx in x - radius..=x + radius {
                    image[(xx, y - high)] = crown;
                    image[(xx, y - high + 1)] = trunk;
                }
                image[(x, y - high - 1)] = crown;
            }
            last = ridge;
        }
    }
    image
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::BIOMES;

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
