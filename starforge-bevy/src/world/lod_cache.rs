//! Bounded, world-local surface mipmaps. Keep a detached upper span for
//! roofs, bridges and crowns instead of filling everything beneath them.
use super::{CHUNK, data, ids};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
const LIMIT: usize = 4096;
const OFFSET: [usize; 5] = [0, 256, 320, 336, 340];
const _: () = assert!(CHUNK == 16);
type Key = (i32, i32);
type Pyramid = [Sample; 341];

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Sample {
    pub h: u16,
    pub block: u8,
    pub upper: u8,
    pub bottom: u16,
    pub top: u16,
}

impl Sample {
    fn column(data: &[u8], i: usize) -> Self {
        let mut result = Self::default();
        let mut cells = data
            .iter()
            .skip(i)
            .step_by(256)
            .copied()
            .enumerate()
            .rev()
            .filter(|&(_, id)| id != ids::AIR && !data::block_by_id(id).cross);
        let Some((y, id)) = cells.next() else {
            return result;
        };
        result.h = y as u16;
        result.block = id;
        if id == ids::WATER {
            return result;
        }
        let mut base = y;
        for (below, block) in cells {
            // Limit the walk into a solid massif. A shallow arch is worth
            // keeping, an enclosed cave deep below the surface is not.
            if y - base >= 20 {
                break;
            }
            if below + 1 != base {
                result.upper = id;
                result.top = y as u16;
                result.bottom = base as u16;
                result.h = below as u16;
                result.block = block;
                break;
            }
            base = below;
        }
        result
    }

    fn reduce(mut children: [Self; 4]) -> Self {
        // Select a real surface instead of averaging unrelated material IDs.
        // Keep narrow high structures visible, but reject a single deep pit.
        children.sort_unstable_by_key(|s| s.h);
        let mut surface = children[2];
        if children[3].h > surface.h + 3 && !data::is_tree(children[3].block) {
            surface = children[3];
        }
        let highest = children.iter().max_by_key(|s| s.top).unwrap();
        if highest.top > surface.h {
            surface.upper = highest.upper;
            surface.top = highest.top;
            surface.bottom = highest.bottom.max(surface.h + 1);
        }
        surface
    }
}

fn parent(p: &Pyramid, level: usize, x: usize, z: usize) -> Sample {
    let width = 32 >> level;
    let j = OFFSET[level - 1] + (z * width + x) * 2;
    Sample::reduce([p[j], p[j + 1], p[j + width], p[j + width + 1]])
}

#[derive(Default)]
pub(crate) struct SurfaceCache {
    entries: Arc<HashMap<Key, Arc<Pyramid>>>,
    order: VecDeque<Key>,
    changed: HashSet<Key>,
    overflow: bool,
}

impl SurfaceCache {
    // One immutable generation shared by all workers. The first concurrent edit
    // copies the index and only the affected pyramid, never the whole world.
    pub(crate) fn snapshot(&self) -> SurfaceSnapshot {
        SurfaceSnapshot(self.entries.clone())
    }
    fn mark(&mut self, key: Key) {
        if self.changed.len() < LIMIT {
            self.changed.insert(key);
        } else {
            self.overflow = true;
        }
    }
    pub(super) fn install(&mut self, key: Key, data: &[u8]) {
        let mut p = Box::new([Sample::default(); 341]);
        for (i, s) in p[..256].iter_mut().enumerate() {
            *s = Sample::column(data, i);
        }
        for level in 1..=4 {
            let width = 16 >> level;
            for z in 0..width {
                for x in 0..width {
                    p[OFFSET[level] + z * width + x] = parent(&p, level, x, z);
                }
            }
        }
        if let Some(old) = self.entries.get(&key) {
            if **old == *p {
                return;
            }
        } else {
            if self.order.len() == LIMIT {
                let evicted = self.order.pop_front().unwrap();
                Arc::make_mut(&mut self.entries).remove(&evicted);
                self.mark(evicted);
            }
            self.order.push_back(key);
        }
        Arc::make_mut(&mut self.entries).insert(key, Arc::from(p));
        self.mark(key);
    }
    pub(super) fn edit(&mut self, key: Key, data: &[u8], i: usize) {
        let Some(p) = self.entries.get(&key) else {
            return self.install(key, data);
        };
        let new = Sample::column(data, i);
        if p[i] == new {
            return;
        }
        let p = Arc::make_mut(Arc::make_mut(&mut self.entries).get_mut(&key).unwrap());
        p[i] = new;
        for (level, &offset) in OFFSET.iter().enumerate().skip(1) {
            let (x, z) = ((i % 16) >> level, (i / 16) >> level);
            let j = offset + z * (16 >> level) + x;
            let updated = parent(p, level, x, z);
            if p[j] == updated {
                break;
            }
            p[j] = updated;
        }
        self.mark(key);
    }
    #[cfg(test)]
    fn get(&self, x: i32, z: i32, level: u8) -> Option<Sample> {
        self.snapshot().get(x, z, level)
    }
    pub(crate) fn changes(&mut self) -> (bool, impl Iterator<Item = Key> + '_) {
        (std::mem::take(&mut self.overflow), self.changed.drain())
    }
}

pub(crate) struct SurfaceSnapshot(Arc<HashMap<Key, Arc<Pyramid>>>);
impl SurfaceSnapshot {
    pub(crate) fn get(&self, x: i32, z: i32, level: u8) -> Option<Sample> {
        let offset = *OFFSET.get(level as usize)?;
        let p = self.0.get(&(x.div_euclid(CHUNK), z.div_euclid(CHUNK)))?;
        let col = |n: i32| (n.rem_euclid(CHUNK) as usize) >> level;
        Some(p[offset + col(z) * (16 >> level) + col(x)])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::{World, ckey};

    #[test]
    fn in_flight_snapshot_keeps_its_original_columns() {
        let mut w = World::new(11, "lush", 4);
        w.set(-1, 511, -1, ids::LAMP);
        let first = w.surfaces.snapshot();
        w.set(-1, 511, -1, ids::AIR);
        let second = w.surfaces.snapshot();
        for level in 0..=4 {
            assert_eq!(first.get(-1, -1, level).unwrap().top, 511);
            assert!(second.get(-1, -1, level).unwrap().top < 511);
        }
    }

    #[test]
    fn roof_survives_eviction_and_rebuilds_after_edit() {
        let mut w = World::new(11, "lush", 4);
        w.set(-1, 511, -1, ids::LAMP);
        for level in 0..=4 {
            let sample = w.surfaces.get(-1, -1, level).unwrap();
            assert_eq!(
                (sample.upper, sample.bottom, sample.top),
                (ids::LAMP, 511, 511)
            );
            assert!(sample.h < 511);
        }
        w.saved_mods = w.serialize_mods();
        w.chunks.remove(&ckey(-1, -1));
        assert_eq!(w.surfaces.get(-1, -1, 3).unwrap().top, 511);
        w.surfaces.changes().1.for_each(drop);
        w.set(-1, 511, -1, ids::AIR);
        assert_eq!(w.surfaces.changes().1.collect::<Vec<_>>(), vec![(-1, -1)]);
        for level in 0..=4 {
            assert!(w.surfaces.get(-1, -1, level).unwrap().top < 511);
        }
        assert!(w.surfaces.get(0, 0, 0).is_none());
    }

    #[test]
    fn edits_under_solid_rock_do_not_invalidate_the_surface() {
        let mut cache = SurfaceCache::default();
        let mut data = vec![ids::STONE; 256 * 48];
        cache.install((0, 0), &data);
        assert_eq!(cache.changes().1.count(), 1);
        data[0] = ids::AIR;
        cache.edit((0, 0), &data, 0);
        assert_eq!(cache.changes().1.count(), 0);
        data[256 * 47] = ids::BASALT;
        cache.edit((0, 0), &data, 0);
        assert_eq!(cache.get(0, 0, 0).unwrap().block, ids::BASALT);
        assert_eq!(cache.changes().1.count(), 1);
    }
}
