//! Bounded, world-local surface mipmaps. Keep a detached upper span for
//! roofs, bridges and crowns instead of filling everything beneath them.
pub(crate) mod history;
pub(crate) mod outer;
use super::{CHUNK, data, ids};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
const LIMIT: usize = 4096;
const OFFSET: [usize; 5] = [0, 256, 320, 336, 340];
const _: () = assert!(CHUNK == 16);
type Key = (i32, i32);
pub(super) type Pyramid = [Sample; 341];

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Sample {
    pub h: u16,
    pub block: u8,
    pub upper: u8,
    pub bottom: u16,
    pub top: u16,
    extra: [Layer; 2],
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Layer {
    pub upper: u8,
    pub bottom: u16,
    pub top: u16,
}

impl Sample {
    pub(crate) fn layers(self) -> impl Iterator<Item = Layer> {
        [
            Layer {
                upper: self.upper,
                top: self.top,
                bottom: self.bottom,
            },
            self.extra[0],
            self.extra[1],
        ]
        .into_iter()
        .filter(|r| r.upper != ids::AIR)
    }

    fn set_layers(&mut self, runs: [Layer; 3]) {
        self.upper = runs[0].upper;
        self.bottom = runs[0].bottom;
        self.top = runs[0].top;
        self.extra = [runs[1], runs[2]];
    }

    // Run-length encoded exterior voxels. Stop at solid bedrock, not at
    // the first air gap, so a canopy over a roof over a bridge survives.
    fn column(data: &[u8], i: usize) -> Self {
        let mut s = Self::default();
        let mut cells = data
            .iter()
            .skip(i)
            .step_by(256)
            .copied()
            .enumerate()
            .rev()
            .filter(|&(_, id)| id != ids::AIR && !data::block_by_id(id).cross);
        let Some((y, id)) = cells.next() else {
            return s;
        };
        let mut run = Layer {
            upper: id,
            top: y as u16,
            bottom: y as u16,
        };
        let mut layers = [Layer::default(); 3];
        let mut n = 0;
        if id != ids::WATER {
            for (below, block) in cells {
                // Deep floating shelves can be up to 33 blocks thick.
                // Stopping inside one fills in the air beneath it.
                let limit = if run.upper == ids::ALIEN { 34 } else { 20 };
                if run.top - run.bottom >= limit {
                    break;
                }
                if below + 1 == run.bottom as usize {
                    run.bottom = below as u16;
                    continue;
                }
                if n == layers.len() {
                    break;
                }
                layers[n] = run;
                n += 1;
                run = Layer {
                    upper: block,
                    top: below as u16,
                    bottom: below as u16,
                };
                if block == ids::WATER {
                    break;
                }
            }
        }
        s.h = run.top;
        s.block = run.upper;
        s.set_layers(layers);
        s
    }

    // Decimate X/Z by two and Y into dyadic bins. Coalesce occupancy
    // overlapping the same vertical voxel, but retain real end heights.
    fn reduce(mut children: [Self; 4], level: usize) -> Self {
        children.sort_unstable_by_key(|s| s.h);
        let mut surface = children[2];
        if children[3].h > surface.h + 3 && !data::is_tree(children[3].block) {
            surface = children[3];
        }
        if children.iter().all(|s| s.upper == ids::AIR) {
            return surface;
        }
        let mut runs = [Layer::default(); 12];
        let mut n = 0;
        for mut r in children.into_iter().flat_map(Self::layers) {
            if r.top <= surface.h {
                continue;
            }
            r.bottom = r.bottom.max(surface.h + 1);
            runs[n] = r;
            n += 1;
        }
        runs[..n].sort_unstable_by_key(|r| std::cmp::Reverse((r.top, r.bottom, r.upper)));
        let mut out = [Layer::default(); 3];
        let mut used = 0;
        for r in &runs[..n] {
            if used > 0 && (out[used - 1].bottom >> level) <= (r.top >> level) {
                out[used - 1].bottom = out[used - 1].bottom.min(r.bottom);
            } else if used < out.len() {
                out[used] = *r;
                used += 1;
            }
        }
        surface.set_layers(out);
        surface
    }
}

fn parent(p: &Pyramid, level: usize, x: usize, z: usize) -> Sample {
    let width = 32 >> level;
    let j = OFFSET[level - 1] + (z * width + x) * 2;
    Sample::reduce([p[j], p[j + 1], p[j + width], p[j + width + 1]], level)
}

#[derive(Default)]
pub(crate) struct SurfaceCache {
    entries: Arc<HashMap<Key, Arc<Pyramid>>>,
    pub(crate) history: history::History,
    restored: Arc<HashMap<Key, Arc<Pyramid>>>,
    outer: outer::Outer,
    outer_changes: HashSet<Key>,
    order: VecDeque<Key>,
    changed: HashSet<Key>,
    overflow: bool,
}

impl SurfaceCache {
    pub(super) fn new() -> Self {
        Self {
            history: history::History::new(),
            ..Self::default()
        }
    }
    fn restore(&mut self, key: Key, p: Arc<Pyramid>) {
        self.remember(key, outer::Summary::build(&p));
        Arc::make_mut(&mut self.restored).insert(key, p);
        self.mark(key);
    }
    fn retain_restored(&mut self, wanted: &HashSet<Key>) {
        let removed: Vec<_> = self
            .restored
            .keys()
            .filter(|k| !wanted.contains(k))
            .copied()
            .collect();
        for key in removed {
            Arc::make_mut(&mut self.restored).remove(&key);
            self.mark(key);
        }
    }
    // One immutable generation shared by all workers. The first concurrent edit
    // copies the index and only the affected pyramid, never the whole world.
    pub(crate) fn snapshot(&self) -> SurfaceSnapshot {
        SurfaceSnapshot(
            self.entries.clone(),
            self.restored.clone(),
            self.outer.clone(),
        )
    }
    fn mark(&mut self, key: Key) {
        if self.changed.len() < LIMIT {
            self.changed.insert(key);
        } else {
            self.overflow = true;
        }
    }
    pub(crate) fn install(&mut self, key: Key, data: &[u8]) {
        self.publish(key, Self::build(data));
    }
    pub(super) fn build(data: &[u8]) -> Arc<Pyramid> {
        let mut p = Box::new([Sample::default(); 341]);
        for (i, s) in p[..256].iter_mut().enumerate() {
            *s = Sample::column(data, i);
        }
        Self::reduce(p)
    }
    fn reduce(mut p: Box<Pyramid>) -> Arc<Pyramid> {
        for level in 1..=4 {
            let width = 16 >> level;
            for z in 0..width {
                for x in 0..width {
                    p[OFFSET[level] + z * width + x] = parent(&p, level, x, z);
                }
            }
        }
        Arc::from(p)
    }
    pub(super) fn publish(&mut self, key: Key, p: Arc<Pyramid>) {
        if self.restored.contains_key(&key) {
            Arc::make_mut(&mut self.restored).remove(&key);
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
        if crate::cube::tile(key.0, key.1) == (key.0, key.1, 0) {
            self.remember(key, outer::Summary::build(&p));
        }
        Arc::make_mut(&mut self.entries).insert(key, p);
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
        if crate::cube::tile(key.0, key.1) == (key.0, key.1, 0) {
            let s = outer::Summary::build(p);
            self.remember(key, s);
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

#[derive(Clone)]
pub(crate) struct SurfaceSnapshot(
    Arc<HashMap<Key, Arc<Pyramid>>>,
    Arc<HashMap<Key, Arc<Pyramid>>>,
    pub(crate) outer::Outer,
);
impl SurfaceSnapshot {
    pub(crate) fn empty(&self) -> bool {
        self.0.is_empty() && self.1.is_empty()
    }
    pub(crate) fn get(&self, x: i32, z: i32, level: u8) -> Option<Sample> {
        let offset = *OFFSET.get(level as usize)?;
        let key = (x.div_euclid(CHUNK), z.div_euclid(CHUNK));
        let p = self.0.get(&key).or_else(|| self.1.get(&key))?;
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
    fn multiple_air_gaps_survive_downsampling_and_local_edits() {
        let mut cache = SurfaceCache::default();
        let mut data = vec![ids::AIR; 256 * 128];
        data[..256 * 12].fill(ids::STONE);
        for y in [37, 68, 105] {
            data[y * 256] = ids::LAMP;
        }
        cache.install((-1, 0), &data);
        for level in 0..=4 {
            let s = cache.get(-16, 0, level).unwrap();
            assert_eq!(s.h, 11);
            assert_eq!(s.layers().map(|r| r.top).collect::<Vec<_>>(), [105, 68, 37]);
        }
        let before = cache.snapshot();
        data[68 * 256] = ids::AIR;
        cache.edit((-1, 0), &data, 0);
        assert_eq!(before.get(-16, 0, 4).unwrap().layers().count(), 3);
        assert_eq!(cache.get(-16, 0, 4).unwrap().layers().count(), 2);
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
