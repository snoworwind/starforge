//! Bounded region cache. The caller validates the content ID and checksum.
//! Surface entries grow geometrically. Mesh streams use compact slots. A torn write is a miss, never a save edit.
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::Mutex,
};
static STRIPES: [Mutex<()>; 32] = [const { Mutex::new(()) }; 32];

const ENTRY: u64 = 24;
pub(super) const TILE_PAGES: u64 = 128;
#[derive(Default, Clone, Copy)]
struct Entry {
    pos: u64,
    len: usize,
    cap: usize,
    id: u64,
    stamp: u32,
}
pub(crate) struct Region {
    id: u64,
    ways: usize,
    path: PathBuf,
    offset: u64,
    table: u64,
    limit: usize,
    stripe: usize,
    mesh_budget: Option<u64>,
}
impl Region {
    pub fn surface(root: &Path, (x, z): (i32, i32), id: u64) -> Self {
        let mut r = Self::new(root, x, z, 16, 256, 8192, 0);
        r.id = id;
        r
    }
    pub fn tile(root: &Path, k: super::LodSectionKey, id: u128, budget: u64) -> Self {
        let mut r = Self::new(root, k.x, k.z, 8, TILE_PAGES, super::cache::LIMIT, k.level);
        r.id = id as u64;
        r.mesh_budget = Some(budget);
        r
    }
    fn new(root: &Path, x: i32, z: i32, n: i32, pages: u64, limit: usize, level: u8) -> Self {
        let mut key = [0; 9];
        key[..4].copy_from_slice(&x.div_euclid(n).to_le_bytes());
        key[4..8].copy_from_slice(&z.div_euclid(n).to_le_bytes());
        key[8] = level;
        let page = xxhash_rust::xxh3::xxh3_64(&key) % pages;
        let slot = z.rem_euclid(n) * n + x.rem_euclid(n);
        let ways = if n == 16 { 3 } else { 2 };
        let row = ways as u64 * ENTRY;
        Self {
            id: 0,
            ways,
            path: root.join(format!("r1-{page:03x}.sfr")),
            offset: slot as u64 * row,
            table: (n * n) as u64 * row,
            limit,
            mesh_budget: None,
            stripe: page as usize % 32,
        }
    }
    // Read all ways together. Evict the oldest publication on conflict.
    fn entry(&self, f: &mut File, end: u64) -> Option<(u64, Entry, u32)> {
        if end < self.table {
            return Some((self.offset, Entry::default(), 1));
        }
        let mut row = [0; 72];
        f.seek(SeekFrom::Start(self.offset)).ok()?;
        f.read_exact(&mut row[..self.ways * ENTRY as usize]).ok()?;
        let mut entries = [Entry::default(); 3];
        let mut stamp = 0;
        for (e, b) in entries.iter_mut().zip(row.as_chunks::<24>().0) {
            let [pos, len, cap, time] = std::array::from_fn(|i| {
                u32::from_le_bytes(b[i * 4..i * 4 + 4].try_into().unwrap())
            });
            if pos as u64 >= self.table
                && len > 0
                && len <= cap
                && cap as usize <= self.limit
                && (self.mesh_budget.is_some() || cap.is_power_of_two())
                && pos as u64 + cap as u64 <= end
            {
                *e = Entry {
                    pos: pos as u64,
                    len: len as usize,
                    cap: cap as usize,
                    id: u64::from_le_bytes(b[16..].try_into().unwrap()),
                    stamp: time,
                };
                stamp = stamp.max(time);
            }
        }
        let (i, &e) = entries[..self.ways]
            .iter()
            .enumerate()
            .min_by_key(|(_, e)| (e.len == 0 || e.id != self.id, e.stamp))?;
        Some((self.offset + i as u64 * ENTRY, e, stamp.saturating_add(1)))
    }
    pub fn get(&self, max: usize) -> Option<Vec<u8>> {
        let _guard = STRIPES[self.stripe].lock().ok()?;
        let mut f = File::open(&self.path).ok()?;
        f.try_lock_shared().ok()?;
        let end = f.metadata().ok()?.len();
        let (_, Entry { pos, len, id, .. }, _) = self.entry(&mut f, end)?;
        if len == 0 || id != self.id {
            return None;
        }
        f.seek(SeekFrom::Start(pos)).ok()?;
        let mut b = vec![0; len.min(max)];
        f.read_exact(&mut b).ok()?;
        Some(b)
    }
    // On pressure reuse a contiguous range within this page. Invalidate
    // only intersecting slots before overwriting. A crash is a cache miss.
    fn recycle(&self, f: &mut File, cap: usize, budget: u64) -> Option<u64> {
        let mut table = vec![0; self.table as usize];
        f.rewind().ok()?;
        f.read_exact(&mut table).ok()?;
        let pos = self.table + self.id % (budget - self.table - cap as u64 + 1);
        for row in table.as_chunks_mut::<{ ENTRY as usize }>().0 {
            let start = u32::from_le_bytes(row[..4].try_into().ok()?) as u64;
            let size = u32::from_le_bytes(row[8..12].try_into().ok()?) as u64;
            if start < pos + cap as u64 && start + size > pos {
                row.fill(0);
            }
        }
        f.rewind().ok()?;
        f.write_all(&table).ok()?;
        Some(pos)
    }

    pub fn put(&self, b: &[u8]) -> Option<()> {
        if b.is_empty()
            || b.len() > self.limit
            || self
                .mesh_budget
                .is_some_and(|n| n < self.table + b.len() as u64)
        {
            return None;
        }
        let _guard = STRIPES[self.stripe].lock().ok()?;
        std::fs::create_dir_all(self.path.parent()?).ok()?;
        let mut f = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&self.path)
            .ok()?;
        f.try_lock().ok()?;
        let end = f.metadata().ok()?.len();
        let bound = self
            .mesh_budget
            .unwrap_or(self.table + self.table / ENTRY * 2 * self.limit as u64);
        if self.mesh_budget.is_some() && end > bound {
            return None;
        }
        let (offset, e, stamp) = self.entry(&mut f, end)?;
        let (pos, cap) = if e.cap >= b.len() && end <= bound {
            (e.pos, e.cap)
        } else if let Some(budget) = self.mesh_budget {
            let pos = if end.max(self.table) + b.len() as u64 <= budget {
                end.max(self.table)
            } else {
                self.recycle(&mut f, b.len(), budget)?
            };
            (pos, b.len())
        } else {
            let cap = b.len().next_power_of_two();
            let pos = if end < self.table || end + cap as u64 > bound {
                f.set_len(0).ok()?;
                self.table
            } else {
                end
            };
            f.set_len(pos + cap as u64).ok()?;
            (pos, cap)
        };
        f.seek(SeekFrom::Start(pos)).ok()?;
        f.write_all(b).ok()?;
        f.seek(SeekFrom::Start(offset)).ok()?;
        let mut record = [0; 24];
        for (dst, v) in record.as_chunks_mut::<4>().0.iter_mut().zip([
            pos as u32,
            b.len() as u32,
            cap as u32,
            stamp,
        ]) {
            dst.copy_from_slice(&v.to_le_bytes());
        }
        record[16..].copy_from_slice(&self.id.to_le_bytes());
        f.write_all(&record).ok()?;
        Some(())
    }
}
#[test]
fn concurrent_page_roundtrip() {
    let dir = std::env::temp_dir().join(format!("sf-region-{}", std::process::id()));
    let slot = |i: i32| Region::surface(&dir, (i % 16 - 16, i / 16), i as u64);
    std::thread::scope(|s| {
        for j in 0..8 {
            s.spawn(move || {
                for i in j * 32..j * 32 + 32 {
                    slot(i).put(&[0]).unwrap();
                    slot(i).put(&[i as u8; 207]).unwrap();
                }
            });
        }
    });
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
    for i in 0..256 {
        assert_eq!(slot(i).get(98).unwrap(), [i as u8; 98]);
    }
    std::fs::write(slot(0).path, [255; 4096]).unwrap();
    assert!(slot(0).get(8192).is_none());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn mesh_budget_recycles_slots_and_preserves_old_files() {
    use super::cache::page_budget;
    let dir = std::env::temp_dir().join(format!("sf-mesh-budget-{}", std::process::id()));
    let budget = TILE_PAGES * 8192;
    assert_eq!(page_budget(&dir, budget).unwrap(), 8192);
    let tile = |i: u32, limit| {
        let key = super::LodSectionKey {
            x: (i % 8) as i32,
            z: ((i / 8) % 8) as i32,
            ..Default::default()
        };
        Region::tile(&dir, key, i as u128 * 17123, limit)
    };
    for i in 1..=256 {
        let region = tile(i, 8192);
        let bytes = vec![i as u8; 500 + i as usize * 7 % 1300];
        region.put(&bytes).unwrap();
        assert_eq!(region.get(4096).unwrap(), bytes);
        assert!(region.path.metadata().unwrap().len() <= 8192);
        for j in 1..i {
            if let Some(data) = tile(j, 8192).get(4096) {
                assert_eq!(data, vec![j as u8; 500 + j as usize * 7 % 1300]);
            }
        }
    }
    let original = std::fs::read(&tile(256, 8192).path).unwrap();
    let legacy = dir.join("0011.lod");
    std::fs::write(&legacy, vec![1; 16384]).unwrap();
    assert!(page_budget(&dir, budget).unwrap() < 8192);
    assert_eq!(page_budget(&dir, 16384).unwrap(), 0);
    assert!(tile(256, 0).put(&[5; 500]).is_none());
    assert!(tile(256, 0).get(4096).is_some());
    assert_eq!(std::fs::read(&tile(256, 8192).path).unwrap(), original);
    std::fs::remove_dir_all(dir).unwrap();
}
