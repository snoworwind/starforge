//! North-up projection shared by the survey chart and the HUD. A world-space
//! lattice keeps the sampled terrain fixed while the UV window moves smoothly.
use crate::data::{CHUNK, ids};
use crate::world::{World, WorldGen};
use bevy::math::{IVec2, Vec2};
use bevy_egui::egui::{self, Color32, Pos2, Rect, TextureHandle, TextureOptions, pos2, vec2};
use std::sync::{Arc, Weak};

#[derive(Clone, Copy)]
pub(crate) struct Projection {
    pub frame: Rect,
    pub center: Vec2,
    pub blocks_per_point: f32,
}

impl Projection {
    pub fn at(self, x: f32, z: f32) -> Pos2 {
        self.frame.center() + vec2(x - self.center.x, z - self.center.y) / self.blocks_per_point
    }

    pub fn inverse(self, pos: Pos2) -> Vec2 {
        let offset = (pos - self.frame.center()) * self.blocks_per_point;
        self.center + Vec2::new(offset.x, offset.y)
    }
}

#[derive(Clone, Copy)]
struct Sample {
    pos: IVec2,
    revision: Option<u64>,
    height: i32,
    color: (u8, u8, u8),
}

fn column(world: &World, pos: IVec2, revision: Option<u64>) -> Sample {
    let biome = world.biome();
    let (height, key) = if revision.is_some() {
        let y = world.top_at(pos.x, pos.y);
        let id = world.get(pos.x, y, pos.y);
        let key = if id == ids::WATER && biome.lava {
            "lava"
        } else {
            crate::data::block_by_id(id).key
        };
        (y, key)
    } else {
        // Distant land is estimated without generating chunks. Sea level and
        // lava must agree with WorldGen::gen_chunk_data at the streaming edge.
        let (h, sub) = world.g.skyward_column(pos.x as f32, pos.y as f32);
        let sea = world.g.sea();
        if h < sea && (!biome.dry || biome.lava) {
            (sea, if biome.lava { "lava" } else { "water" })
        } else {
            let block = world.g.surface_block(h, sub.map(|s| s.0));
            (h, crate::data::block_by_id(block).key)
        }
    };
    Sample {
        pos,
        revision,
        height,
        color: crate::minimap::surface_color(key, height),
    }
}

/// Reuse overlapping rows/columns and only rebuild cells whose loaded chunk
/// changed or which crossed the image boundary. A weak identity distinguishes
/// saves using the same seed, without retaining the old world.
#[derive(Default)]
pub(crate) struct Survey {
    generation: Weak<WorldGen>,
    cells: Vec<Option<Sample>>,
    revisions: Vec<Option<u64>>,
    size: [usize; 2],
    origin: IVec2,
    spacing: i32,
    texture: Option<TextureHandle>,
    pending: Option<egui::ColorImage>,
}

impl Survey {
    fn refresh(&mut self, world: &World, origin: IVec2, spacing: i32, size: [usize; 2]) -> usize {
        let [w, h] = size;
        let generation = Arc::downgrade(&world.g);
        let reset =
            !self.generation.ptr_eq(&generation) || self.size != size || spacing != self.spacing;
        let stationary = !reset && self.origin == origin;
        if reset {
            self.cells.clear();
            self.cells.resize(w * h, None);
            self.generation = generation;
        }
        self.size = size;
        self.origin = origin;
        self.spacing = spacing;
        let mut changed = 0;
        // Partition the sample lattice by chunk, including negative coordinates.
        // A stationary map can skip entire rectangles after one revision read.
        let x_end = origin.x + w as i32;
        let y_end = origin.y + h as i32;
        let boundary = |chunk: i32| ((chunk + 1) * CHUNK + spacing - 1).div_euclid(spacing);
        let mut index = 0;
        let mut y = origin.y;
        while y < y_end {
            let cz = (y * spacing).div_euclid(CHUNK);
            let next_y = boundary(cz).min(y_end);
            let mut x = origin.x;
            while x < x_end {
                let cx = (x * spacing).div_euclid(CHUNK);
                let next_x = boundary(cx).min(x_end);
                let revision = world.get_chunk(cx, cz).map(|c| c.mesh_revision);
                if !stationary || self.revisions[index] != revision {
                    for j in y..next_y {
                        let row = j.rem_euclid(h as i32) as usize * w;
                        for i in x..next_x {
                            let pos = IVec2::new(i, j) * spacing;
                            let slot = &mut self.cells[row + i.rem_euclid(w as i32) as usize];
                            if slot.is_some_and(|s| s.pos == pos && s.revision == revision) {
                                continue;
                            }
                            *slot = Some(column(world, pos, revision));
                            changed += 1;
                        }
                    }
                    if index == self.revisions.len() {
                        self.revisions.push(revision);
                    } else {
                        self.revisions[index] = revision;
                    }
                }
                index += 1;
                x = next_x;
            }
            y = next_y;
        }
        self.revisions.truncate(index);
        changed
    }

    fn image(&self) -> egui::ColorImage {
        let [w, h] = self.size;
        let mut pixels = Vec::with_capacity(w * h);
        let sample = |x: usize, y: usize| {
            let col = (self.origin.x + x as i32).rem_euclid(w as i32) as usize;
            let row = (self.origin.y + y as i32).rem_euclid(h as i32) as usize;
            self.cells[row * w + col].expect("refresh populates every survey cell")
        };
        for y in 0..h {
            for x in 0..w {
                let s = sample(x, y);
                // Northwest key light. Cap relief at cliffs so a shadow never
                // hides water, lava or vegetation beneath a structure.
                let rise = s.height * 2
                    - sample(x.saturating_sub(1), y).height
                    - sample(x, y.saturating_sub(1)).height;
                let light = 1.0 + (rise as f32 * 0.06).clamp(-0.32, 0.22);
                let tone = |v: u8| (v as f32 * light) as u8;
                let (r, g, b) = s.color;
                pixels.push(Color32::from_rgb(tone(r), tone(g), tone(b)));
            }
        }
        egui::ColorImage {
            size: self.size,
            pixels,
            source_size: vec2(w as f32, h as f32),
        }
    }

    fn uv(&self, view: Projection) -> Rect {
        let [w, h] = self.size;
        let uv = |p| {
            let grid =
                view.inverse(p) / self.spacing as f32 - self.origin.as_vec2() + Vec2::splat(0.5);
            pos2(grid.x / w as f32, grid.y / h as f32)
        };
        Rect::from_min_max(uv(view.frame.min), uv(view.frame.max))
    }

    /// Keep extra texels around the view to absorb motion between checks.
    pub fn draw(
        &mut self,
        painter: &egui::Painter,
        world: &World,
        view: Projection,
        spacing: i32,
        size: [usize; 2],
        due: bool,
        tint: Color32,
    ) {
        self.prepare(world, view, spacing, size, due);
        self.paint(painter, view, tint);
    }

    // CPU-only sampling can run while another system owns the egui context.
    pub(crate) fn prepare(
        &mut self,
        world: &World,
        view: Projection,
        spacing: i32,
        size: [usize; 2],
        due: bool,
    ) {
        let changed = self.size != size
            || self.spacing != spacing
            || !self.generation.ptr_eq(&Arc::downgrade(&world.g));
        if due
            || changed
            || !Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)).contains_rect(self.uv(view))
        {
            let center = (view.center / spacing as f32).round().as_ivec2();
            let origin = center - IVec2::new(size[0] as i32 / 2, size[1] as i32 / 2);
            if self.refresh(world, origin, spacing, size) > 0 {
                self.pending = Some(self.image());
            }
        }
    }

    pub(crate) fn paint(&mut self, painter: &egui::Painter, view: Projection, tint: Color32) {
        if let Some(image) = self.pending.take() {
            if let Some(texture) = &mut self.texture {
                texture.set(image, TextureOptions::NEAREST);
            } else {
                self.texture = Some(painter.ctx().load_texture(
                    "survey",
                    image,
                    TextureOptions::NEAREST,
                ));
            }
        }
        if let Some(texture) = &self.texture {
            painter.image(texture.id(), view.frame, self.uv(view), tint);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn islands_keep_their_altitude_and_pigment_when_streamed_in() {
        let mut world = World::new(11, "alien", 3);
        let mut checked = 0;
        for cz in -8..=8 {
            for cx in -8..=8 {
                let pos = IVec2::new(cx * CHUNK + 5, cz * CHUNK + 8);
                let Some((base, thick)) = world.g.float_island_at(pos.x as f32, pos.y as f32)
                else {
                    continue;
                };
                if world.g.height_at(pos.x as f32, pos.y as f32) + 6 > base {
                    continue;
                }
                let far = column(&world, pos, None);
                world.ensure_chunk(cx, cz);
                let near = column(&world, pos, Some(1));
                assert_eq!(near.height, base + thick);
                assert_eq!(
                    near.color,
                    crate::minimap::surface_color("alien", near.height)
                );
                assert_eq!((far.height, far.color), (near.height, near.color));
                checked += 1;
                if checked == 8 {
                    return;
                }
            }
        }
        panic!("checked only {checked} suspended columns");
    }

    #[test]
    fn unloaded_uplands_match_the_generated_surface() {
        let world = World::new(11, "lush", 3);
        let mut checked = 0;
        for x in (300..640).step_by(13) {
            let pos = IVec2::new(x, 125);
            let (h, region) = world.g.origin(x as f32, 125.);
            if h > world.g.sea() + 27 && region != crate::world::ecology::Region::Alpine {
                let sample = column(&world, pos, None);
                let key = world.g.sub_at(x as f32, 125.).unwrap().0;
                assert_eq!(sample.color, crate::minimap::surface_color(key, h));
                checked += 1;
            }
        }
        assert!(checked > 0);
    }

    #[test]
    fn terrain_moves_one_strip_and_tracks_voxel_edits() {
        let mut world = World::new(42, "lush", 3);
        let mut survey = Survey::default();
        let start = IVec2::new(-8, -8);
        assert_eq!(survey.refresh(&world, start, 3, [16, 16]), 256);
        assert_eq!(survey.refresh(&world, start, 3, [16, 16]), 0);
        let shift = start + IVec2::X;
        assert_eq!(survey.refresh(&world, shift, 3, [16, 16]), 16);
        let mut cold = Survey::default();
        cold.refresh(&world, shift, 3, [16, 16]);
        assert_eq!(survey.image(), cold.image());
        world.ensure_chunk(0, 0);
        assert_eq!(survey.refresh(&world, shift, 3, [16, 16]), 36);
        let before = survey.image();
        world.set(0, crate::data::WORLD_H - 1, 0, ids::WATER);
        assert_eq!(survey.refresh(&world, shift, 3, [16, 16]), 36);
        assert_ne!(before, survey.image());
        let restored = World::new(42, "lush", 3);
        assert_eq!(survey.refresh(&restored, shift, 3, [16, 16]), 256);
    }

    #[test]
    fn diagonal_motion_tracks_only_entering_columns_at_both_chart_scales() {
        let world = World::new(71, "volcanic", 3);
        let mut survey = Survey::default();
        let start = IVec2::new(-50, -4);
        for step in [3, 10] {
            assert_eq!(survey.refresh(&world, start, step, [32, 18]), 32 * 18);
            let shift = start + IVec2::new(2, -1);
            assert_eq!(
                survey.refresh(&world, shift, step, [32, 18]),
                32 * 18 - 30 * 17
            );
            let mut cold = Survey::default();
            cold.refresh(&world, shift, step, [32, 18]);
            assert_eq!(cold.image(), survey.image());
        }
    }

    #[test]
    fn world_markers_match_texel_centers_and_clicks_when_moving() {
        let world = World::new(42, "lush", 3);
        let mut survey = Survey::default();
        survey.refresh(&world, IVec2::splat(-8), 3, [16, 16]);
        for width in [124.0, 176.0, 560.0] {
            let view = Projection {
                center: Vec2::new(-3.61, 1.73),
                frame: Rect::from_min_size(pos2(23.0, 18.0), vec2(width, width)),
                blocks_per_point: 30.0 / width,
            };
            let uv = survey.uv(view);
            let xz = Vec2::new(-6.0, -3.0);
            let mark = view.at(xz.x, xz.y);
            assert!(mark.y < view.frame.center().y);
            assert!(view.inverse(mark).distance(xz) < 1e-4);
            let texel = uv.min + uv.size() * ((mark - view.frame.min) / view.frame.size());
            assert!(texel.distance(pos2(6.5 / 16.0, 7.5 / 16.0)) < 1e-5);
        }
    }
}
