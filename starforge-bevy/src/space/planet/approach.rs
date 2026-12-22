//! Small, independently scheduled tangent map around the radial entry point.
use super::*;
use crate::world::CHUNK_CELLS;
use std::{
    collections::HashMap,
    sync::{Arc, Weak},
};

pub(super) const WIDTH: usize = 256;
pub(super) const HALF: f32 = 0.04;
type Key = (i32, i32);
type Runs = HashMap<Key, Vec<u16>>;
pub(super) type Tops = HashMap<Key, Box<[(u16, u8); 256]>>;

fn nearby(patch: Patch, (cx, cz): Key) -> bool {
    let center = bevy::math::DVec2::new(cx as f64, cz as f64) * 16. + 8.;
    // Circumscribed circle plus a chunk diagonal; also covers adjacent charts.
    (crate::cube::direction(center).as_vec3() - patch.center).length_squared()
        < (HALF * std::f32::consts::SQRT_2 + 0.002).powi(2)
}

// Copy only relevant saved runs. Resident edited columns take precedence over
// older saves. The surface cache is bounded, so also handle an evicted entry.
fn capture(
    patch: Patch,
    live: Option<&VoxelWorld>,
    archive: Option<&super::super::PlanetArchive>,
) -> (Runs, Tops) {
    let mut runs = Runs::new();
    let mut tops = Tops::new();
    if let Some(saved) = live
        .map(|w| &w.saved_mods)
        .or_else(|| archive.map(|a| &a.mods))
    {
        for (name, data) in saved {
            let Some((x, z)) = name.split_once(',') else {
                continue;
            };
            let (Ok(x), Ok(z)) = (x.parse(), z.parse()) else {
                continue;
            };
            if nearby(patch, (x, z)) {
                runs.insert((x, z), data.clone());
            }
        }
    }
    if let Some(w) = live {
        let snapshot = w.surfaces.snapshot();
        for c in w
            .chunks
            .values()
            .filter(|c| c.modified && nearby(patch, (c.cx, c.cz)))
        {
            let key = (c.cx, c.cz);
            let x = c.cx * 16;
            let z = c.cz * 16;
            if snapshot.get(x, z, 0).is_none() {
                runs.insert(key, c.encoded());
                continue;
            }
            runs.remove(&key);
            tops.insert(
                key,
                Box::new(std::array::from_fn(|i| {
                    let s = snapshot
                        .get(x + i as i32 % 16, z + i as i32 / 16, 0)
                        .unwrap();
                    if s.top > s.h {
                        (s.top, s.upper)
                    } else {
                        (s.h, s.block)
                    }
                })),
            );
        }
    }
    (runs, tops)
}

fn restore((runs, mut tops): (Runs, Tops)) -> Tops {
    // Walk compressed layers top down. No chunk allocation or installation.
    for (key, data) in runs {
        if !WorldGen::valid_runs(&data, CHUNK_CELLS) {
            continue;
        }
        let mut columns = Box::new([(0, data::ids::AIR); 256]);
        let mut missing = 256;
        let mut end = CHUNK_CELLS;
        for pair in data.as_chunks::<2>().0.iter().rev() {
            let start = end - pair[0] as usize;
            let id = pair[1] as u8;
            if id != data::ids::AIR && !data::block_by_id(id).cross {
                for i in (start.max(end.saturating_sub(256))..end).rev() {
                    let col = &mut columns[i % 256];
                    if col.1 == data::ids::AIR {
                        *col = ((i / 256) as u16, id);
                        missing -= 1;
                    }
                }
            }
            if missing == 0 {
                break;
            }
            end = start;
        }
        tops.insert(key, columns);
    }
    tops
}
pub(super) fn top(tops: &Tops, x: i32, z: i32) -> Option<(i32, u8)> {
    let c = tops.get(&(x.div_euclid(16), z.div_euclid(16)))?;
    let (y, id) = c[(z.rem_euclid(16) * 16 + x.rem_euclid(16)) as usize];
    Some((y as i32, id))
}

#[derive(Default)]
pub(super) struct Approach {
    live: Option<Weak<WorldGen>>,
    revision: u64,
    task: Option<Task<(Patch, Image)>>,
    ready: Option<(Patch, Handle<Image>)>,
    fade: f32,
}
impl Approach {
    pub(super) fn update(
        &mut self,
        focus: Vec3,
        live: Option<&VoxelWorld>,
        archive: Option<&super::super::PlanetArchive>,
        terrain: (u32, &'static str),
        images: &mut Assets<Image>,
        dt: f32,
    ) {
        let source = live.map(|w| Arc::downgrade(&w.g));
        let revision = live.map_or(0, |w| w.orbit_revision);
        if !match (&self.live, &source) {
            (Some(a), Some(b)) => a.ptr_eq(b),
            (None, None) => true,
            _ => false,
        } || self.revision != revision
        {
            *self = Self {
                live: source,
                revision,
                ..default()
            };
        }
        self.fade = (self.fade + dt * 4.).min(1.);
        if let Some((patch, image)) = self.task.as_mut().and_then(check_ready) {
            self.task = None;
            if patch.center.distance(focus) < HALF * 0.85 {
                if self.ready.is_none() {
                    self.fade = 0.;
                }
                self.ready = Some((patch, images.add(image)));
            }
        }
        if self.task.is_none()
            && self
                .ready
                .as_ref()
                .is_none_or(|(p, _)| p.center.distance(focus) > HALF * 0.42)
        {
            let patch = Patch::at(focus, HALF, 128.);
            let saved = capture(patch, live, archive);
            let (seed, key) = terrain;
            self.task = Some(AsyncComputeTaskPool::get().spawn(async move {
                let g = WorldGen::new(seed, data::biome_by_key(key));
                (
                    patch,
                    bake(key, seed, &g, WIDTH, Some(patch), &restore(saved)),
                )
            }));
        }
    }
    pub(super) fn bind(&self, mat: &mut GlobeMaterial, strength: f32) {
        if let Some((p, image)) = &self.ready {
            mat.approach = image.clone();
            mat.close_tile = p.center.extend(HALF);
            mat.close_east = p.east.extend(strength * self.fade);
        } else {
            mat.approach = mat.map.clone();
            mat.close_tile = Vec4::ZERO;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::ids;
    #[test]
    fn saved_roof_live_demolition_and_unloaded_archive_agree() {
        let mut w = VoxelWorld::new(11, "lush", 4);
        let patch = Patch::at(Vec3::X, HALF, 128.);
        let (x, z) = (-3, -3);
        w.set(x, 511, z, ids::LAMP);
        w.set(4096, 511, 0, ids::LAMP);
        let initial = restore(capture(patch, Some(&w), None));
        assert_eq!(initial.len(), 1);
        assert_eq!(top(&initial, x, z), Some((511, ids::LAMP)));
        let archive = crate::space::PlanetArchive {
            mods: w.serialize_mods(),
            ..default()
        };
        let loaded = restore(capture(patch, None, Some(&archive)));
        assert_eq!(initial, loaded);
        let mut w = VoxelWorld::new(11, "lush", 4);
        w.saved_mods = archive.mods.clone();
        w.ensure_chunk(-1, -1);
        let rev = w.orbit_revision;
        w.set(x, 511, z, ids::AIR);
        assert_ne!(rev, w.orbit_revision);
        let new = restore(capture(patch, Some(&w), Some(&archive)));
        assert!(top(&new, x, z).unwrap().0 < 511);
        let mut fresh = VoxelWorld::new(11, "lush", 4);
        fresh.saved_mods = w.serialize_mods();
        fresh.saved_mods.insert("1,1".into(), vec![1, 0]);
        assert_eq!(restore(capture(patch, Some(&fresh), None)), new);
        assert_eq!(fresh.gen_count, 0);
        assert!(fresh.chunks.is_empty());
    }
    #[test]
    fn construction_changes_actual_texel_on_both_sides_of_a_seam() {
        let patch = Patch::at(Vec3::new(1., 0., 1.).normalize(), HALF, 128.);
        let mut w = VoxelWorld::new(11, "lush", 4);
        let mut pixels = vec![];
        for i in [127, 128] {
            let n = patch.normal(2. * i as f32 / 255. - 1., 2. * 127. / 255. - 1.);
            let p = crate::cube::coordinates(n.as_dvec3()).floor().as_ivec2();
            w.set(p.x, 511, p.y, ids::LAMP);
            pixels.push((i, p));
        }
        assert!((pixels[0].1.x - pixels[1].1.x).abs() > 10000);
        let tops = restore(capture(patch, Some(&w), None));
        let img = bake("lush", 11, &w.g, WIDTH, Some(patch), &tops)
            .data
            .unwrap();
        assert_eq!(img.len(), 349524);
        for (i, _) in pixels {
            let start = (127 * WIDTH + i) * 4;
            let (r, g, b) = crate::minimap::surface_color("lamp", 511);
            assert_eq!(&img[start..start + 4], &[r, g, b, 248]);
        }
    }
}
