//! Save only exploration bits. Edited chunks are reconstructed from the
//! authoritative snapshot, never from a seed-shared disk slot.
use super::*;
use crate::lod::regions::Region;
use crate::world::{CHUNK_CELLS, World, WorldGen, ckey, strkey};
use bevy::tasks::{AsyncComputeTaskPool, IoTaskPool, Task, futures::check_ready};
use std::{
    io::Read,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};
use xxhash_rust::xxh3::xxh3_64;

pub(crate) type Footprint = Vec<(i32, i32, [u64; 4])>;
const REGIONS: usize = 4096;
const RANGE: i32 = 320;
const RESTORE_LIMIT: usize = 4096;
const STRIDE: usize = 18;
const RAW: usize = 341 * STRIDE + 85;
// Index of each coarse voxel's top-left child, plus the child row stride.
const CHILDREN: [(usize, usize); 85] = {
    let mut table = [(0, 0); 85];
    let mut level = 1;
    while level < 5 {
        let w = 16 >> level;
        let mut j = 0;
        while j < w * w {
            table[OFFSET[level] + j - 256] =
                (OFFSET[level - 1] + ((j / w) * 2 * w + j % w) * 2, 2 * w);
            j += 1;
        }
        level += 1;
    }
    table
};
fn children(i: usize) -> [usize; 4] {
    let (a, w) = CHILDREN[i - 256];
    [a, a + 1, a + w, a + w + 1]
}
const HEADER: usize = 4 + 8 + 3 + 3 * 9 + 8;
const EXTENDED: usize = HEADER + 24;
const DEEP: usize = HEADER + 48;
const MAX_HEADER: usize = DEEP + 48;
fn header_size(b: &[u8]) -> usize {
    if b.starts_with(b"SFP5") {
        let flags = b.get(13).copied().unwrap_or(0);
        HEADER
            + match flags & 0xc0 {
                128 => 24,
                192 => 48,
                _ => 0,
            }
            + if flags & 32 != 0 { 48 } else { 0 }
    } else if b.starts_with(b"SFP4") {
        DEEP
    } else if b.starts_with(b"SFP3") && b.get(13).is_some_and(|n| n & 128 != 0) {
        EXTENDED
    } else {
        HEADER
    }
}
const SLOTS: u64 = 65536;
static WRITES: AtomicUsize = AtomicUsize::new(0);
#[cfg(test)]
static NEXT: AtomicUsize = AtomicUsize::new(0);

#[derive(Default)]
pub(crate) struct History {
    seen: HashMap<Key, [u64; 4]>,
    edits: HashMap<Key, [u64; 4]>,
    center: Option<Key>,
    queue: Vec<Key>,
    pending: HashMap<Key, Task<Option<Arc<Pyramid>>>>,
    pub(crate) session: Option<Arc<crate::save::cache::Session>>,
    restored: usize,
    far: FarQueue,
}

fn region((x, z): Key) -> (Key, usize) {
    (
        (x.div_euclid(16), z.div_euclid(16)),
        (z.rem_euclid(16) * 16 + x.rem_euclid(16)) as usize,
    )
}
fn valid((x, z): Key) -> bool {
    x.unsigned_abs() <= 1_000_000
        && z.unsigned_abs() <= 1_000_000
        && crate::cube::tile(x, z) == (x, z, 0)
}
impl History {
    pub(super) fn new() -> Self {
        Self::default()
    }
    fn visit(&mut self, key: Key) -> bool {
        let (page, i) = region(key);
        if self.seen.len() >= REGIONS && !self.seen.contains_key(&page) {
            return false;
        }
        let bits = &mut self.seen.entry(page).or_default()[i / 64];
        let new = *bits & (1 << (i % 64)) == 0;
        *bits |= 1 << (i % 64);
        new
    }
    pub(in crate::world) fn record(
        &mut self,
        g: &WorldGen,
        key: Key,
        p: &Arc<Pyramid>,
        saved: bool,
    ) {
        self.pending.remove(&key);
        if saved {
            self.edited(key);
            return;
        }
        if !self.visit(key) {
            return;
        }
        let (Some(root), Some(pool)) = (&self.session, IoTaskPool::try_get()) else {
            return;
        };
        if WRITES
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                (n < 16).then_some(n + 1)
            })
            .is_err()
        {
            return;
        }
        let id = identity(g, key);
        let root = root.clone();
        let p = p.clone();
        pool.spawn(async move {
            write(&root.paths().surface, key, id, &p);
            WRITES.fetch_sub(1, Ordering::Relaxed);
        })
        .detach();
    }
    pub(in crate::world) fn edited(&mut self, key: Key) {
        let (page, i) = region(key);
        self.edits.entry(page).or_default()[i / 64] |= 1 << (i % 64);
        self.pending.remove(&key);
    }
    fn modified(&self, key: Key) -> bool {
        let (page, i) = region(key);
        self.edits
            .get(&page)
            .is_some_and(|bits| bits[i / 64] & (1 << (i % 64)) != 0)
    }
    pub(crate) fn footprint(&self) -> Footprint {
        let mut result: Vec<_> = self
            .seen
            .iter()
            .map(|(&(x, z), &mask)| (x, z, mask))
            .collect();
        result.sort_unstable();
        result
    }
    fn plan(&mut self, center: Key, cache: &mut SurfaceCache) {
        if self
            .center
            .is_some_and(|c| World::cheb(c.0, c.1, center.0, center.1) < 8)
        {
            return;
        }
        self.center = Some(center);
        let mut work = Vec::new();
        // Search edited pages first. Stop opening farther pages once even
        // their nearest corner cannot outrank a full window of candidates.
        for (edited, index) in [(true, &self.edits), (false, &self.seen)] {
            if work.len() >= RESTORE_LIMIT {
                break;
            }
            let mut pages = Vec::new();
            let origin = region(center).0;
            let reach = RANGE / 16 + 1;
            let mut consider = |x: i32, z: i32, bits: [u64; 4]| {
                let x = x * 16;
                let z = z * 16;
                let d = World::cheb(x, z, center.0, center.1);
                if d <= RANGE + 15 {
                    pages.push((d, x, z, bits))
                }
            };
            if index.len() < ((2 * reach + 1).pow(2) as usize) {
                for (&(x, z), &bits) in index {
                    consider(x, z, bits)
                }
            } else {
                for x in origin.0 - reach..=origin.0 + reach {
                    for z in origin.1 - reach..=origin.1 + reach {
                        if let Some(&bits) = index.get(&(x, z)) {
                            consider(x, z, bits)
                        }
                    }
                }
            }
            pages.sort_unstable_by_key(|p| p.0);
            let mut stop = RANGE + 15;
            for (d, x, z, page) in pages {
                if d > stop {
                    break;
                }
                for (j, mut bits) in page.into_iter().enumerate() {
                    while bits != 0 {
                        let i = (64 * j + bits.trailing_zeros() as usize) as i32;
                        bits &= bits - 1;
                        let key = (x + i % 16, z + i / 16);
                        let dist = World::cheb(key.0, key.1, center.0, center.1);
                        if dist <= RANGE
                            && (edited || !self.modified(key) && valid(key))
                            && !cache.entries.contains_key(&key)
                        {
                            work.push((!edited, dist, key));
                        }
                    }
                }
                // A page extends fifteen chunks in either distance direction.
                if work.len() >= RESTORE_LIMIT {
                    stop = stop.min(d + 30)
                }
            }
        }
        if work.len() > RESTORE_LIMIT {
            work.select_nth_unstable(RESTORE_LIMIT);
            work.truncate(RESTORE_LIMIT);
        }
        work.sort_unstable_by(|a, b| b.cmp(a));
        let wanted: HashSet<_> = work.iter().map(|w| w.2).collect();
        self.pending.retain(|k, _| wanted.contains(k));
        cache.retain_restored(&wanted);
        self.queue = work
            .into_iter()
            .map(|w| w.2)
            .filter(|k| !cache.restored.contains_key(k) && !self.pending.contains_key(k))
            .collect();
    }
}

impl World {
    pub(crate) fn restore_history(&mut self, footprint: &[(i32, i32, [u64; 4])]) {
        let history = &mut self.surfaces.history;
        for &(x, z, bits) in footprint.iter().take(REGIONS) {
            if x.unsigned_abs() <= 62500 && z.unsigned_abs() <= 62500 {
                history.seen.insert((x, z), bits);
            }
        }
        for name in self.saved_mods.keys() {
            if let Some((x, z)) = name.split_once(',')
                && let (Ok(x), Ok(z)) = (x.parse(), z.parse())
                && valid((x, z))
            {
                history.edited((x, z));
            }
        }
        history.center = None;
        history.far = FarQueue::default();
    }
    pub(crate) fn stream_history(&mut self, covered: bool, log: bool) {
        if self.last_pcx == i32::MAX || self.last_pcz == i32::MAX {
            return;
        }
        let Some(pool) = AsyncComputeTaskPool::try_get() else {
            return;
        };
        let (x, z, _) = crate::cube::tile(self.last_pcx, self.last_pcz);
        if covered {
            self.stream_outer((x, z), pool, log);
        }
        let state = &self.surfaces.history;
        if state.pending.is_empty()
            && state.queue.is_empty()
            && state
                .center
                .is_some_and(|c| World::cheb(c.0, c.1, x, z) < 8)
        {
            return;
        }
        let mut history = std::mem::take(&mut self.surfaces.history);
        history.plan((x, z), &mut self.surfaces);
        let cache = &mut self.surfaces;
        history.pending.retain(|&key, task| {
            let Some(result) = check_ready(task) else {
                return true;
            };
            if let Some(p) = result
                && !cache.entries.contains_key(&key)
            {
                cache.restore(key, p);
                history.restored += 1;
                if log && (history.restored == 1 || history.restored.is_multiple_of(128)) {
                    println!(
                        "HORIZON-RESTORE loaded={} queued={} live={}",
                        history.restored,
                        history.queue.len(),
                        cache.restored.len()
                    );
                }
            }
            false
        });
        // Reserve cold-start workers for the horizon. Restore edits first.
        for _ in 0..16 {
            if history.pending.len() >= if covered { 4 } else { 1 } {
                break;
            }
            let Some(&key) = history.queue.last() else {
                break;
            };
            let edited = history.modified(key);
            if !covered && !edited {
                break;
            }
            history.queue.pop();
            if cache.entries.contains_key(&key) || cache.restored.contains_key(&key) {
                continue;
            }
            let g = self.g.clone();
            let session = history.session.clone();
            let live = self
                .chunks
                .get(&ckey(key.0, key.1))
                .filter(|c| c.modified)
                .map(|c| c.data.clone());
            let runs = if edited && live.is_none() {
                let Some(r) = self.saved_mods.get(&strkey(key.0, key.1)) else {
                    continue;
                };
                Some(r.clone())
            } else {
                None
            };
            history.pending.insert(
                key,
                pool.spawn(async move {
                    if let Some(data) = live {
                        return Some(SurfaceCache::build(&data));
                    }
                    let guard = session.as_ref().map(|s| s.paths());
                    let root = guard.as_ref().map(|p| p.surface.as_path());
                    if let Some(r) = runs {
                        return edited_pyramid(&g, key, &r, root);
                    }
                    Some(natural(&g, key, root))
                }),
            );
        }
        cache.history = history;
    }
}

// The outer stream never fills the 4096-entry inner cache. One background
// batch at a time, independently of mesh uploads and the initial cover.
type Batch = Vec<(Key, outer::Summary)>;
#[derive(Default)]
struct FarQueue {
    center: Option<Key>,
    pages: Vec<(Key, [u64; 4])>,
    task: Option<Task<Batch>>,
    total: usize,
}
impl World {
    fn stream_outer(&mut self, center: Key, pool: &AsyncComputeTaskPool, log: bool) {
        let cache = &mut self.surfaces;
        let h = &mut cache.history;
        if h.far
            .center
            .is_none_or(|c| World::cheb(c.0, c.1, center.0, center.1) >= 32)
        {
            let eye = bevy::math::DVec2::new(center.0 as f64, center.1 as f64) * 16. + 8.;
            cache.outer.trim(eye);
            let mut pages = Vec::new();
            for (natural, index) in [(false, &h.edits), (true, &h.seen)] {
                for (&page, &bits) in index {
                    let p = bevy::math::DVec2::new(page.0 as f64, page.1 as f64) * 256. + 128.;
                    let dist =
                        ((crate::cube::unfold(eye, p).0 - eye).abs().max_element() / 16.) as i32;
                    // Radius, root overlap, motion hysteresis and halo.
                    if dist <= 624 {
                        pages.push((natural, dist, page, bits))
                    }
                }
            }
            pages.sort_unstable_by(|a, b| b.cmp(a));
            h.far.pages = pages.into_iter().map(|(_, _, p, b)| (p, b)).collect();
            h.far.center = Some(center);
        }
        if let Some(job) = h.far.task.as_mut() {
            let Some(result) = check_ready(job) else {
                return;
            };
            h.far.task = None;
            for (key, s) in result {
                // A newly generated or edited chunk has already published
                // its own summary. A delayed disk result can never win.
                if !cache.outer.has(key) {
                    cache.outer.insert(key, s);
                    cache.outer_changes.insert(outer::address(key).0);
                    h.far.total += 1;
                }
            }
            if log && (h.far.total <= 16 || h.far.pages.is_empty()) {
                println!(
                    "HORIZON-OUTER restored={} pages={}",
                    h.far.total,
                    h.far.pages.len()
                );
            }
        }
        let mut work = Vec::new();
        let mut bytes = 0;
        for _ in 0..128 {
            let Some((page, words)) = h.far.pages.last_mut() else {
                break;
            };
            let Some(j) = words.iter().position(|w| *w != 0) else {
                h.far.pages.pop();
                continue;
            };
            let i = (64 * j + words[j].trailing_zeros() as usize) as i32;
            words[j] &= words[j] - 1;
            let key = (page.0 * 16 + i % 16, page.1 * 16 + i / 16);
            if cache.outer.has(key) || !valid(key) || h.pending.contains_key(&key) {
                continue;
            }
            let runs = if h.modified(key) {
                let Some(r) = self.saved_mods.get(&strkey(key.0, key.1)) else {
                    continue;
                };
                bytes += r.len() * 2;
                Some(r.clone())
            } else {
                None
            };
            work.push((key, runs));
            if work.len() == 16 || bytes >= 256 * 1024 {
                break;
            }
        }
        if work.is_empty() {
            return;
        }
        let g = self.g.clone();
        let session = h.session.clone();
        h.far.task = Some(pool.spawn(async move {
            work.into_iter()
                .filter_map(|(key, runs)| {
                    let guard = session.as_ref().map(|s| s.paths());
                    let root = guard.as_ref().map(|p| p.surface.as_path());
                    let summary = distant(&g, key, runs.as_deref(), root)?;
                    Some((key, summary))
                })
                .collect()
        }));
    }
}

fn from_runs(runs: &[u16]) -> Option<Arc<Pyramid>> {
    let mut data = vec![ids::AIR; CHUNK_CELLS];
    if !WorldGen::rle_decode(&mut data, runs) {
        return None;
    }
    let n = data
        .iter()
        .rposition(|&v| v != ids::AIR)
        .map_or(0, |i| (i / 256 + 1) * 256);
    Some(SurfaceCache::build(&data[..n]))
}

fn identity(g: &WorldGen, (x, z): Key) -> u64 {
    // Increment for changes to generation, material IDs or surface extraction.
    let mut key = b"SF-surface-1".to_vec();
    key.extend(g.seed.to_le_bytes());
    key.extend(x.to_le_bytes());
    key.extend(z.to_le_bytes());
    key.extend(g.biome.key.as_bytes());
    xxh3_64(&key)
}
fn slot(root: &Path, id: u64) -> PathBuf {
    root.join(format!("{:02x}", (id % SLOTS) >> 8))
        .join(format!("{:02x}.col", id & 255))
}
// Cache only after immutable RLE has been captured. Two saves sharing
// geography but with different edits must never share the same identity.
fn revision(g: &WorldGen, key: Key, runs: &[u16]) -> u64 {
    xxhash_rust::xxh3::xxh3_64_with_seed(
        bytemuck::cast_slice(runs),
        identity(g, key) ^ 0x736665646974,
    )
}
fn edited_pyramid(
    g: &WorldGen,
    key: Key,
    runs: &[u16],
    root: Option<&Path>,
) -> Option<Arc<Pyramid>> {
    let Some(root) = root else {
        return from_runs(runs);
    };
    let id = revision(g, key, runs);
    if let Some(p) = read(root, key, id) {
        return Some(p);
    }
    let p = from_runs(runs)?;
    write(root, key, id, &p);
    Some(p)
}
fn distant(
    g: &WorldGen,
    key: Key,
    runs: Option<&[u16]>,
    root: Option<&Path>,
) -> Option<outer::Summary> {
    if let Some(root) = root {
        let id = runs.map_or_else(|| identity(g, key), |r| revision(g, key, r));
        if let Some(bytes) = Region::surface(root, key, id).get(MAX_HEADER)
            && bytes.starts_with(b"SFP5")
            && let Some(s) = header(id, &bytes)
        {
            return Some(s);
        }
    }
    let p = match runs {
        Some(r) => edited_pyramid(g, key, r, root)?,
        None => natural(g, key, root),
    };
    Some(outer::Summary::build(&p))
}

fn header(id: u64, bytes: &[u8]) -> Option<outer::Summary> {
    let len = header_size(bytes);
    let b = bytes.get(..len)?;
    if (&b[..4] != b"SFP2" && &b[..4] != b"SFP3" && &b[..4] != b"SFP4" && &b[..4] != b"SFP5")
        || b[4..12] != id.to_le_bytes()
        || b[len - 8..] != xxh3_64(&b[..len - 8]).to_le_bytes()
    {
        return None;
    }
    let modern = b.starts_with(b"SFP5");
    let extra = modern && b[13] & 32 != 0;
    if modern && (b[13] & 0xc0 == 64 || b[13] & 30 != 0) {
        return None;
    }
    let base_len = len - if extra { 48 } else { 0 };
    let h = u16::from_le_bytes([
        b[12],
        if modern {
            b[13] & 1
        } else if len >= EXTENDED {
            b[13] & 127
        } else {
            b[13]
        },
    ]);
    let block = b[14];
    if h >= data::WORLD_H as u16 || data::block_by_id(block).id != block {
        return None;
    }
    let mut s = outer::Summary {
        h,
        block,
        ..Default::default()
    };
    for (f, row) in [&mut s.roof, &mut s.terrace, &mut s.crown]
        .into_iter()
        .zip(b[15..HEADER - 8].as_chunks::<9>().0)
    {
        f.lo = [row[0], row[1]];
        f.hi = [row[2], row[3]];
        f.bottom = u16::from_le_bytes([row[4], row[5]]);
        f.top = u16::from_le_bytes([row[6], row[7]]);
        f.block = row[8];
        if (0..2).any(|i| f.lo[i] > f.hi[i] || f.hi[i] >= 16)
            || f.bottom > f.top
            || f.top >= data::WORLD_H as u16
            || data::block_by_id(f.block).id != f.block
        {
            return None;
        }
    }
    if base_len >= EXTENDED {
        let mut empty = false;
        for (child, data) in s
            .prisms
            .iter_mut()
            .zip(b[HEADER - 8..base_len - 8].as_chunks::<6>().0)
        {
            child.0.copy_from_slice(data);
            if child.0 == [0; 6] {
                empty = true;
                continue;
            }
            let f = child.unpack();
            if empty
                || !outer::constructed(f.block)
                || f.top >= 512
                || f.bottom > f.top
                || f.lo[0] > f.hi[0]
                || f.lo[1] > f.hi[1]
            {
                return None;
            }
        }
        if s.prisms[1].0 == [0; 6] {
            return None;
        }
    }
    if extra {
        for (i, row) in b[base_len - 8..len - 8]
            .as_chunks::<6>()
            .0
            .iter()
            .enumerate()
        {
            let child = &mut s.instances[i];
            child.0.copy_from_slice(row);
            if child.0 == [0; 6] {
                continue;
            }
            let f = child.unpack();
            if f.top >= 512
                || f.bottom > f.top
                || f.lo[0] > f.hi[0]
                || f.lo[1] > f.hi[1]
                || !(if i < 4 {
                    data::is_tree(f.block)
                } else {
                    outer::stone(f.block)
                })
            {
                return None;
            }
        }
    }
    Some(s)
}
fn encode(id: u64, p: &Pyramid) -> Vec<u8> {
    let s = outer::Summary::build(p);
    let mut bytes = b"SFP5".to_vec();
    bytes.extend(id.to_le_bytes());
    bytes.extend(s.h.to_le_bytes());
    bytes.push(s.block);
    for f in [s.roof, s.terrace, s.crown] {
        bytes.extend(f.lo);
        bytes.extend(f.hi);
        bytes.extend(f.bottom.to_le_bytes());
        bytes.extend(f.top.to_le_bytes());
        bytes.push(f.block);
    }
    if s.prisms[0].0 != [0; 6] {
        bytes[13] |= 128;
        let count = if s.prisms[4].0 != [0; 6] {
            bytes[13] |= 64;
            8
        } else {
            4
        };
        for child in &s.prisms[..count] {
            bytes.extend(child.0)
        }
    }
    if s.details().next().is_some() {
        bytes[13] |= 32;
        for item in s.instances {
            bytes.extend(item.0)
        }
    }
    bytes.extend(xxh3_64(&bytes).to_le_bytes());
    debug_assert_eq!(bytes.len(), header_size(&bytes));
    let mut raw = Vec::with_capacity(RAW);
    for (i, s) in p.iter().enumerate() {
        // Preserve each reduction decision. A merged span which is not
        // identical to any of its children is stored as a literal.
        if i >= 256 {
            if let Some(k) = children(i).iter().position(|&j| p[j] == *s) {
                raw.push(k as u8);
                continue;
            }
            raw.push(4);
        }
        raw.extend(s.h.to_le_bytes());
        raw.push(s.block);
        for r in s
            .layers()
            .chain(std::iter::repeat(Layer::default()))
            .take(3)
        {
            raw.push(r.upper);
            raw.extend(r.bottom.to_le_bytes());
            raw.extend(r.top.to_le_bytes());
        }
    }
    bytes.extend(lz4_flex::block::compress(&raw));
    bytes.extend(xxh3_64(&bytes).to_le_bytes());
    bytes
}
fn decode(id: u64, bytes: &[u8]) -> Option<Arc<Pyramid>> {
    let (frame, sum) = bytes.split_at_checked(bytes.len().checked_sub(8)?)?;
    if xxh3_64(frame).to_le_bytes() != sum {
        return None;
    }
    let (start, n) = if header(id, frame).is_some() {
        (header_size(frame), RAW)
    } else if frame.get(..8)? == id.to_le_bytes() {
        (8, 256 * STRIDE)
    } else {
        return None;
    };
    let mut raw = [0; RAW];
    let used = lz4_flex::block::decompress_into(&frame[start..], &mut raw[..n]).ok()?;
    let mut input = &raw[..used];
    let mut p = Box::new([Sample::default(); 341]);
    for i in 0..if n == RAW { 341 } else { 256 } {
        if i >= 256 {
            let code = *input.split_off_first()?;
            if code != 4 {
                p[i] = p[*children(i).get(code as usize)?];
                continue;
            }
        }
        let row = input.split_off(..STRIDE)?;
        let s = &mut p[i];
        let height = |i: usize| u16::from_le_bytes([row[i], row[i + 1]]);
        s.h = height(0);
        s.block = row[2];
        if s.h >= data::WORLD_H as u16 || data::block_by_id(s.block).id != s.block {
            return None;
        }
        if row[3..] == [0; 15] {
            continue;
        }
        let mut layers = [Layer::default(); 3];
        let mut ceiling = data::WORLD_H as u16;
        for (i, r) in layers.iter_mut().enumerate() {
            let j = 3 + i * 5;
            *r = Layer {
                upper: row[j],
                bottom: height(j + 1),
                top: height(j + 3),
            };
            if r.upper == ids::AIR {
                if *r != Layer::default() {
                    return None;
                }
                ceiling = 0;
            } else {
                if r.top >= ceiling
                    || r.bottom > r.top
                    || r.bottom <= s.h
                    || data::block_by_id(r.upper).id != r.upper
                {
                    return None;
                }
                ceiling = r.bottom;
            }
        }
        s.set_layers(layers);
    }
    if !input.is_empty() {
        return None;
    }
    Some(if n == RAW {
        Arc::from(p)
    } else {
        SurfaceCache::reduce(p)
    })
}
fn write(root: &Path, key: Key, id: u64, p: &Pyramid) {
    Region::surface(root, key, id).put(&encode(id, p));
}
fn read(root: &Path, key: Key, id: u64) -> Option<Arc<Pyramid>> {
    if let Some(b) = Region::surface(root, key, id).get(8192)
        && let Some(p) = decode(id, &b)
    {
        if !b.starts_with(b"SFP5") {
            write(root, key, id, &p);
        }
        return Some(p);
    }
    let file = std::fs::File::open(slot(root, id)).ok()?;
    let mut bytes = Vec::new();
    file.take(8192).read_to_end(&mut bytes).ok()?;
    let p = decode(id, &bytes)?;
    write(root, key, id, &p);
    Some(p)
}
fn natural(g: &WorldGen, key: Key, root: Option<&Path>) -> Arc<Pyramid> {
    let id = identity(g, key);
    if let Some(p) = root.and_then(|r| read(r, key, id)) {
        return p;
    }
    let data = g.gen_chunk_data(key.0, key.1);
    let p = SurfaceCache::build(&data[..]);
    if let Some(root) = root {
        write(root, key, id, &p)
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn drain(w: &mut World) {
        AsyncComputeTaskPool::get_or_init(|| {
            bevy::tasks::TaskPoolBuilder::new().num_threads(2).build()
        });
        let start = Instant::now();
        loop {
            w.stream_history(true, false);
            let h = &w.surfaces.history;
            if h.queue.is_empty() && h.pending.is_empty() {
                return;
            }
            assert!(start.elapsed() < Duration::from_secs(15));
            std::thread::yield_now();
        }
    }
    #[test]
    fn surface_disk_rejects_wrong_world_damage_and_rebuilds_all_mips() {
        let root = std::env::temp_dir().join(format!(
            "starforge-surface-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let w = World::new(11, "lush", 3);
        let key = (-17, 3);
        let id = identity(&w.g, key);
        let p = natural(&w.g, key, Some(&root));
        let r = Region::surface(&root, key, id);
        let mut bytes = r.get(8192).unwrap();
        assert_eq!(decode(id, &bytes).unwrap(), p);
        assert!(decode(identity(&World::new(11, "ocean", 3).g, key), &bytes).is_none());
        assert!(decode(identity(&World::new(12, "lush", 3).g, key), &bytes).is_none());
        assert!(decode(id + SLOTS, &bytes).is_none());
        for n in 0..bytes.len() {
            assert!(decode(id, &bytes[..n]).is_none())
        }
        bytes[9] ^= 1;
        assert!(decode(id, &bytes).is_none());
        r.put(&bytes).unwrap();
        assert_eq!(natural(&w.g, key, Some(&root)), p);
        assert_eq!(decode(id, &r.get(8192).unwrap()).unwrap(), p);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn edited_roofs_win_even_when_natural_disk_cache_is_absent() {
        let mut old = World::new(11, "lush", 3);
        old.ensure_chunk(-17, 3);
        old.set(17, 410, -3, ids::LAMP);
        old.set(17, 490, -3, ids::STONE);
        let mut w = World::new(11, "lush", 3);
        w.saved_mods = old.serialize_mods();
        w.restore_history(&old.surfaces.history.footprint());
        w.last_pcx = 0;
        w.last_pcz = 0;
        drain(&mut w);
        assert!(w.chunks.is_empty());
        assert_eq!(w.gen_count, 0);
        for level in 0..=4 {
            for (x, z) in [(-17 * 16, 48), (17, -3)] {
                assert_eq!(w.surfaces.get(x, z, level), old.surfaces.get(x, z, level));
            }
        }
        let before = w.surfaces.snapshot();
        w.set(17, 490, -3, ids::AIR);
        assert_eq!(w.surfaces.get(17, -3, 0).unwrap().top, 410);
        assert_eq!(before.get(17, -3, 0).unwrap().top, 490);
        assert!(!w.surfaces.restored.contains_key(&(1, -1)));
        assert!(from_runs(&[1, 0]).is_none());
    }
    #[test]
    fn cancelled_old_edits_never_overwrite_live_chunk_and_legacy_save_needs_no_map() {
        AsyncComputeTaskPool::get_or_init(|| {
            bevy::tasks::TaskPoolBuilder::new().num_threads(2).build()
        });
        let mut old = World::new(11, "lush", 3);
        old.set(17, 490, -3, ids::STONE);
        let mut w = World::new(11, "lush", 3);
        w.saved_mods = old.serialize_mods();
        w.restore_history(&[]);
        w.last_pcx = 0;
        w.last_pcz = 0;
        w.stream_history(false, false);
        assert_eq!(w.surfaces.history.pending.len(), 1);
        w.set(17, 490, -3, ids::LAMP);
        drain(&mut w);
        assert_eq!(w.surfaces.get(17, -3, 0).unwrap().upper, ids::LAMP);
        assert!(w.surfaces.restored.is_empty());
    }
    #[test]
    fn distant_history_is_paged_and_edits_take_priority() {
        let mut h = History::default();
        let mut cache = SurfaceCache::default();
        for x in -40..40 {
            for z in -40..40 {
                h.visit((x, z));
            }
        }
        h.edited((100, 0));
        h.edited((-500, 0));
        h.plan((0, 0), &mut cache);
        assert_eq!(h.queue.len(), RESTORE_LIMIT);
        assert_eq!(h.queue.last(), Some(&(100, 0)));
        assert!(!h.queue.contains(&(-500, 0)));
        h.plan((-500, 0), &mut cache);
        assert_eq!(h.queue, vec![(-500, 0)]);
    }
    #[test]
    fn dense_window_keeps_the_same_nearest_chunks_as_a_full_sort() {
        let mut h = History::default();
        let mut cache = SurfaceCache::default();
        let mut all = Vec::new();
        for x in -110..115 {
            for z in -105..127 {
                let key = (x, z);
                let edit = (x * 17 + z * 31) % 43 == 0;
                if edit {
                    h.edited(key);
                }
                h.visit(key);
                all.push((!edit, World::cheb(x, z, -7, 15), key));
            }
        }
        all.sort_unstable();
        h.plan((-7, 15), &mut cache);
        assert!(
            h.queue
                .iter()
                .rev()
                .copied()
                .eq(all.iter().take(RESTORE_LIMIT).map(|w| w.2))
        );
    }
    #[test]
    fn surface_history_replay() {
        let mut w = World::new(11, "lush", 3);
        let mut blobs = Vec::new();
        let start = Instant::now();
        for x in -4..4 {
            for z in -4..4 {
                w.ensure_chunk(x, z);
                let p = w.surfaces.entries[&(x, z)].clone();
                let id = identity(&w.g, (x, z));
                blobs.push((id, encode(id, &p), p));
            }
        }
        let elapsed = start.elapsed();
        let bytes = blobs.iter().map(|b| b.1.len()).sum::<usize>();
        let start = Instant::now();
        for (id, b, p) in &blobs {
            assert_eq!(decode(*id, b).unwrap(), *p);
        }
        let replay = start.elapsed();
        let start = Instant::now();
        let headers = blobs
            .iter()
            .map(|(id, b, _)| header(*id, &b[..header_size(b)]).unwrap())
            .collect::<Vec<_>>();
        let fast = start.elapsed();
        let mut legacy = Vec::new();
        for ((id, b, p), h) in blobs.iter().zip(headers) {
            assert_eq!(h, outer::Summary::build(p));
            let raw = lz4_flex::block::decompress(&b[header_size(b)..b.len() - 8], RAW).unwrap();
            let mut old = id.to_le_bytes().to_vec();
            old.extend(lz4_flex::block::compress(&raw[..256 * STRIDE]));
            old.extend(xxh3_64(&old).to_le_bytes());
            legacy.push(old);
        }
        let old_bytes: usize = legacy.iter().map(|b| b.len()).sum();
        let start = Instant::now();
        for ((id, _, p), old) in blobs.iter().zip(legacy) {
            assert_eq!(decode(*id, &old).unwrap(), *p);
        }
        println!(
            "MIP_REPLAY legacy_bytes={old_bytes} current_bytes={bytes} legacy_us={} current_us={} headers_us={}",
            start.elapsed().as_micros(),
            replay.as_micros(),
            fast.as_micros()
        );
        let meta = serde_json::to_vec(&w.surfaces.history.footprint()).unwrap();
        println!(
            "SURFACE_REPLAY chunks=64 bytes={bytes} metadata={} pyramid_bytes={} generate_index_encode_us={} decode_reduce_us={}",
            meta.len(),
            std::mem::size_of::<Pyramid>() * 64,
            elapsed.as_micros(),
            replay.as_micros()
        );
    }

    #[test]
    fn pyramid_migrates_old_files_and_isolates_edited_skyline() {
        let root = std::env::temp_dir().join(format!(
            "sf-mips-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let mut w = World::new(11, "lush", 3);
        let key = (401, -3);
        let id = identity(&w.g, key);
        let p = natural(&w.g, key, None);
        let bytes = encode(id, &p);
        let raw =
            lz4_flex::block::decompress(&bytes[header_size(&bytes)..bytes.len() - 8], RAW).unwrap();
        let mut old = id.to_le_bytes().to_vec();
        old.extend(lz4_flex::block::compress(&raw[..256 * STRIDE]));
        old.extend(xxh3_64(&old).to_le_bytes());
        let path = slot(&root, id);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, &old).unwrap();
        assert_eq!(natural(&w.g, key, Some(&root)), p);
        assert_eq!(std::fs::read(&path).unwrap(), old);
        let migrated = Region::surface(&root, key, id).get(8192).unwrap();
        assert_eq!(migrated, bytes);
        assert_eq!(
            header(id, &bytes[..header_size(&bytes)]),
            Some(outer::Summary::build(&p))
        );
        for idx in 0..HEADER {
            let mut bad = bytes.clone();
            bad[idx] ^= 1;
            assert_eq!(header(id, &bad), None);
        }
        let x = key.0 * 16;
        let z = key.1 * 16;
        w.set(x, 455, z, ids::METAL);
        let first = w.serialize_mods()[&strkey(key.0, key.1)].clone();
        w.set(x + 7, 390, z, ids::CONCRETE);
        let second = w.serialize_mods()[&strkey(key.0, key.1)].clone();
        assert_ne!(revision(&w.g, key, &first), revision(&w.g, key, &second));
        let a = distant(&w.g, key, Some(&first), Some(&root)).unwrap();
        let b = distant(&w.g, key, Some(&second), Some(&root)).unwrap();
        assert_eq!(a.roof.top, 455);
        assert_eq!(b.roof.top, 455);
        assert_eq!(b.terrace.top, 390);
        assert_ne!(a, b);
        assert_eq!(distant(&w.g, key, Some(&first), Some(&root)), Some(a));
        assert_eq!(
            read(&root, key, revision(&w.g, key, &second)),
            from_runs(&second)
        );
        println!(
            "PYRAMID old={} new={} distant_header={HEADER}",
            old.len(),
            bytes.len()
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn sparse_spans_keep_twin_towers_bridge_and_open_air() {
        let mut data = vec![ids::AIR; 256 * 512];
        data[..256 * 20].fill(ids::STONE);
        for z in 4..9 {
            for x in [1, 2, 3, 12, 13, 14] {
                for y in 504..512 {
                    data[y * 256 + z * 16 + x] = ids::METAL;
                }
            }
            for x in 1..15 {
                data[420 * 256 + z * 16 + x] = ids::CONCRETE;
            }
        }
        let pyramid = SurfaceCache::build(&data);
        let bytes = encode(17, &pyramid);
        assert_eq!(header_size(&bytes), EXTENDED);
        let s = header(17, &bytes[..EXTENDED]).unwrap();
        assert_eq!(decode(17, &bytes), Some(pyramid.clone()));
        assert_eq!(s, outer::Summary::build(&pyramid));
        assert_eq!(s.structures().count(), 3);
        for y in [419, 420, 421, 503, 504, 511] {
            for z in 0..16 {
                for x in 0..16 {
                    let hit = s.structures().find(|f| {
                        (f.lo[0]..=f.hi[0]).contains(&(x as u8))
                            && (f.lo[1]..=f.hi[1]).contains(&(z as u8))
                            && (f.bottom..=f.top).contains(&(y as u16))
                    });
                    assert_eq!(
                        hit.map_or(ids::AIR, |f| f.block),
                        data[y * 256 + z * 16 + x]
                    );
                }
            }
        }
        for i in 0..EXTENDED {
            let mut bad = bytes.clone();
            bad[i] ^= 1;
            assert!(header(17, &bad).is_none());
            assert!(header(17, &bytes[..i]).is_none());
        }
        // Reconstruct a previous-generation file and verify the full surface
        // is still sufficient to upgrade without generating another chunk.
        let mut old = bytes[..HEADER - 8].to_vec();
        old[..4].copy_from_slice(b"SFP2");
        old[13] &= 127;
        old.extend(xxh3_64(&old).to_le_bytes());
        old.extend_from_slice(&bytes[EXTENDED..bytes.len() - 8]);
        old.extend(xxh3_64(&old).to_le_bytes());
        assert_eq!(decode(17, &old), Some(pyramid));
        println!("SPARSE_VOXELS header={EXTENDED} children=3 samples=1536");
    }

    #[test]
    fn octree_preserves_separate_roofs_and_voids() {
        let root = std::env::temp_dir().join(format!("sf-deep-{}", std::process::id()));
        let w = World::new(11, "lush", 3);
        for n in [5, 8, 16] {
            let mut data = vec![ids::AIR; 256 * 512];
            data[..256 * 20].fill(ids::STONE);
            for i in 0..n {
                let x = i % 4 * 4;
                let z = i / 4 * 4;
                for y in 400..=400 + i {
                    data[y * 256 + z * 16 + x] = ids::METAL;
                }
            }
            let p = SurfaceCache::build(&data);
            let bytes = encode(42, &p);
            assert_eq!(header_size(&bytes), DEEP);
            let s = header(42, &bytes[..DEEP]).unwrap();
            assert_eq!(s, outer::Summary::build(&p));
            let key = (-401, n as i32);
            write(&root, key, identity(&w.g, key), &p);
            assert_eq!(distant(&w.g, key, None, Some(&root)), Some(s));
            assert_eq!(decode(42, &bytes), Some(p));
            let mut seen = std::collections::HashSet::new();
            for f in s.structures() {
                assert_eq!(f.lo, f.hi);
                assert!(seen.insert(f.lo));
                assert_eq!(f.bottom, 400);
                assert_eq!(f.top, 400 + u16::from(f.lo[0] / 4 + f.lo[1]));
                assert_eq!(f.block, ids::METAL);
            }
            assert_eq!(seen.len(), n.min(8));
            assert!(header(42, &bytes[..DEEP - 1]).is_none());
            println!("OCTREE spans={n} restored={} header={DEEP}", seen.len());
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn trees_and_rocks_survive_region_reopen_and_edits() {
        let root = std::env::temp_dir().join(format!("sf-instances-{}", std::process::id()));
        let w = World::new(11, "lush", 3);
        let key = (-77, 8);
        let mut data = vec![ids::AIR; 256 * 512];
        data[..256 * 20].fill(ids::STONE);
        for i in [17, 28, 209, 220] {
            for y in 20..25 {
                data[y * 256 + i] = ids::LOG;
            }
            data[25 * 256 + i] = ids::LEAVES;
            for y in 20..23 {
                data[y * 256 + i + 1] = ids::GRANITE;
            }
        }
        let p = SurfaceCache::build(&data);
        let id = identity(&w.g, key);
        write(&root, key, id, &p);
        let s = distant(&w.g, key, None, Some(&root)).unwrap();
        assert_eq!(s.details().filter(|f| data::is_tree(f.block)).count(), 4);
        assert_eq!(s.details().filter(|f| f.block == ids::GRANITE).count(), 4);
        let bytes = Region::surface(&root, key, id).get(8192).unwrap();
        let n = header_size(&bytes);
        assert!(header(id, &bytes[..n - 1]).is_none());
        let mut bad = bytes.clone();
        bad[n - 9] ^= 1;
        assert!(header(id, &bad).is_none());
        assert_eq!(decode(id, &bytes), Some(p));
        data[256 * 20..].fill(ids::AIR);
        write(&root, key, id, &SurfaceCache::build(&data));
        assert_eq!(
            distant(&w.g, key, None, Some(&root))
                .unwrap()
                .details()
                .count(),
            0
        );
        std::fs::remove_dir_all(root).unwrap();
    }
}
