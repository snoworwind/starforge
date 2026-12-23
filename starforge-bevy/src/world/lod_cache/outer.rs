//! Sparse, immutable pages for the two outer rings. One record per explored
//! chunk; unlike a full pyramid this survives eviction of the inner window.
use super::*;
use bevy::math::DVec2;
use std::{
    collections::BTreeMap,
    hash::{Hash, Hasher},
    sync::OnceLock,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) struct Feature {
    pub lo: [u8; 2],
    pub hi: [u8; 2],
    pub bottom: u16,
    pub top: u16,
    pub block: u8,
}
impl Feature {
    fn add(&mut self, i: usize, block: u8, bottom: u16, top: u16) {
        if self.block != ids::AIR && top < self.top.saturating_sub(2) {
            return;
        }
        let point = [(i % 16) as u8, (i / 16) as u8];
        if self.block == ids::AIR || top > self.top + 2 {
            *self = Self {
                lo: point,
                hi: point,
                bottom,
                top,
                block,
            };
        } else {
            for (j, c) in point.into_iter().enumerate() {
                self.lo[j] = self.lo[j].min(c);
                self.hi[j] = self.hi[j].max(c);
            }
            if top > self.top {
                self.top = top;
                self.block = block
            }
            self.bottom = self.bottom.min(bottom);
        }
    }
    fn rotate(&mut self, t: i32) {
        let turn = |[x, z]: [u8; 2]| crate::cube::index(x.into(), z.into(), (4 - t) % 4);
        let (a, b) = (turn(self.lo), turn(self.hi));
        self.lo = [a.0.min(b.0) as u8, a.1.min(b.1) as u8];
        self.hi = [a.0.max(b.0) as u8, a.1.max(b.1) as u8];
    }
}
// An exterior voxel prism uses 4 bits per X/Z endpoint, 9 per
// height and 8 for material. Zero denotes an unused child.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Hash)]
pub(super) struct Prism(pub(super) [u8; 6]);
impl Prism {
    fn pack(f: Feature) -> Self {
        let [x, z] = f.lo;
        let [u, v] = f.hi;
        let y = u32::from(f.bottom) | (u32::from(f.top) << 9);
        Self([
            x | (z << 4),
            u | (v << 4),
            y as u8,
            (y >> 8) as u8,
            (y >> 16) as u8,
            f.block,
        ])
    }
    pub(super) fn unpack(self) -> Feature {
        let [a, b, c, d, e, block] = self.0;
        let y = u32::from_le_bytes([c, d, e, 0]);
        Feature {
            lo: [a & 15, a >> 4],
            hi: [b & 15, b >> 4],
            bottom: (y & 511) as u16,
            top: (y >> 9) as u16,
            block,
        }
    }
    fn rotate(&mut self, t: i32) {
        if self.0[5] != ids::AIR {
            let mut f = self.unpack();
            f.rotate(t);
            *self = Self::pack(f)
        }
    }
}

// Greedy X runs followed by Z joins. Only complex samples need a tree.
mod octree;
fn sparse(p: &Pyramid) -> [Prism; 8] {
    let mut boxes = Vec::<Feature>::with_capacity(8);
    for z in 0..16 {
        let mut runs = [Feature::default(); 64];
        let mut n = 0;
        for x in 0..16 {
            let s = p[z * 16 + x];
            let base = Layer {
                upper: s.block,
                bottom: 0,
                top: s.h,
            };
            for l in std::iter::once(base)
                .chain(s.layers())
                .filter(|r| constructed(r.upper))
            {
                let point = [x as u8, z as u8];
                if let Some(prev) = runs[..n].iter_mut().find(|f| {
                    f.hi[0] + 1 == point[0]
                        && f.block == l.upper
                        && f.bottom == l.bottom
                        && f.top == l.top
                }) {
                    prev.hi[0] = point[0];
                } else {
                    runs[n] = Feature {
                        lo: point,
                        hi: point,
                        block: l.upper,
                        bottom: l.bottom,
                        top: l.top,
                    };
                    n += 1;
                }
            }
        }
        for r in &runs[..n] {
            if let Some(prev) = boxes
                .iter_mut()
                .rev()
                .filter(|f| f.hi[1] + 1 >= r.lo[1])
                .find(|f| {
                    f.hi[1] + 1 == r.lo[1]
                        && f.lo[0] == r.lo[0]
                        && f.hi[0] == r.hi[0]
                        && f.block == r.block
                        && f.bottom == r.bottom
                        && f.top == r.top
                })
            {
                prev.hi[1] = r.hi[1];
            } else {
                boxes.push(*r);
            }
        }
    }
    if boxes.len() > 4 {
        return octree::select(&boxes);
    }
    let mut out = [Prism::default(); 8];
    if boxes.len() > 1 {
        for (dst, f) in out.iter_mut().zip(boxes) {
            *dst = Prism::pack(f)
        }
    }
    out
}
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Summary {
    pub h: u16,
    pub block: u8,
    pub roof: Feature,
    pub terrace: Feature,
    pub(super) prisms: [Prism; 8],
    pub crown: Feature,
    // Four 8m quadrants, separately for wood and exposed stone.
    pub(super) instances: [Prism; 8],
}
pub(crate) fn constructed(block: u8) -> bool {
    matches!(block, ids::PLANKS..=ids::LAMP | ids::FURNACE..=ids::BURNER | ids::BEACON..=ids::TURRET)
}
pub(super) fn stone(b: u8) -> bool {
    matches!(
        b,
        ids::STONE
            | ids::BASALT
            | ids::GRANITE
            | ids::LIMESTONE
            | ids::SLATE
            | ids::CHALK
            | ids::FIELDSTONE
    )
}
impl Summary {
    pub(crate) fn details(&self) -> impl Iterator<Item = Feature> {
        self.instances
            .into_iter()
            .filter(|p| p.0[5] != ids::AIR)
            .map(Prism::unpack)
    }
    pub(crate) fn structures(&self) -> impl Iterator<Item = Feature> {
        let detailed = self.prisms[0].0[5] != ids::AIR;
        let coarse = [self.roof, self.terrace]
            .into_iter()
            .filter(move |f| !detailed && f.block != ids::AIR);
        coarse.chain(
            self.prisms
                .into_iter()
                .map(Prism::unpack)
                .take_while(|f| f.block != ids::AIR),
        )
    }
    pub(super) fn build(p: &Pyramid) -> Self {
        let mut out = Self::default();
        // A high roof must not turn the entire footprint into a mountain.
        // Use the median of the sixteen 4m ground samples as a reference.
        let mut heights: [u16; 16] = std::array::from_fn(|i| p[320 + i].h);
        let ground = *heights.select_nth_unstable(8).1;
        let mut detail = [Feature::default(); 8];
        let mut sum = 0u32;
        let mut count = 0;
        let mut best = u16::MAX;
        for (i, s) in p[..256].iter().enumerate() {
            let base = s.block;
            let tree = data::is_tree(base);
            let q = (i % 16) / 8 + (i / 128) * 2;
            if tree {
                detail[q].add(i, base, ground.min(s.h), s.h);
            } else if s.h >= ground + 2 && s.h <= ground + 18 && stone(base) {
                // Keep exposed rock above local soil. Flat bedrock is not a boulder.
                let mut low = s.h;
                for j in [i.wrapping_sub(1), i + 1, i.wrapping_sub(16), i + 16] {
                    if j < 256 && (j % 16).abs_diff(i % 16) <= 1 && p[j].block != ids::AIR {
                        low = low.min(p[j].h);
                    }
                }
                if s.h >= low + 2 {
                    detail[q + 4].add(i, base, low, s.h);
                }
            }
            let made = constructed(base);
            if tree {
                out.crown.add(i, base, ground.min(s.h), s.h);
            } else if made || s.h > ground + 18 && base != ids::WATER {
                out.roof.add(i, base, 0, s.h);
            } else if base != ids::AIR {
                let diff = s.h.abs_diff(ground);
                if diff < best {
                    out.block = base;
                    best = diff
                }
                sum += u32::from(s.h);
                count += 1;
            }
            if s.upper == ids::AIR {
                continue;
            }
            for r in s.layers() {
                if data::is_tree(r.upper) {
                    detail[q].add(i, r.upper, r.bottom, r.top);
                    out.crown.add(i, r.upper, r.bottom, r.top)
                } else if r.upper != ids::WATER {
                    if stone(r.upper) {
                        detail[q + 4].add(i, r.upper, r.bottom, r.top);
                    }
                    out.roof.add(i, r.upper, r.bottom, r.top)
                }
            }
        }
        // A lower wing or bridge should survive a tower in the same chunk.
        // Keep the highest separate storey without expanding ordinary hills.
        if out.roof.block != ids::AIR {
            for (i, s) in p[..256].iter().enumerate() {
                if constructed(s.block) && s.h + 2 < out.roof.top {
                    out.terrace.add(i, s.block, 0, s.h);
                }
                if s.upper != ids::AIR {
                    for r in s.layers() {
                        if r.top + 2 < out.roof.top && constructed(r.upper) {
                            out.terrace.add(i, r.upper, r.bottom, r.top);
                        }
                    }
                }
            }
        }
        if constructed(out.roof.block) {
            out.prisms = sparse(p);
        }
        out.instances = detail.map(Prism::pack);
        out.h = if count > 0 {
            ((sum + count / 2) / count) as u16
        } else {
            ground
        };

        out
    }
}
pub(super) fn address((x, z): Key) -> (Key, u8) {
    (
        (x.div_euclid(16), z.div_euclid(16)),
        (z.rem_euclid(16) * 16 + x.rem_euclid(16)) as u8,
    )
}
#[derive(Default, Clone)]
struct Page {
    records: BTreeMap<u8, Summary>,
    fingerprint: OnceLock<u128>,
}
impl Page {
    fn fingerprint(&self) -> u128 {
        *self.fingerprint.get_or_init(|| {
            let mut h = xxhash_rust::xxh3::Xxh3::new();
            self.records.hash(&mut h);
            h.digest128()
        })
    }
}
#[derive(Default, Clone)]
pub(crate) struct Outer(Arc<HashMap<Key, Arc<Page>>>);
impl Outer {
    pub(super) fn insert(&mut self, k: Key, s: Summary) -> bool {
        let (page, i) = address(k);
        if self.0.get(&page).and_then(|p| p.records.get(&i)) == Some(&s) {
            return false;
        }
        let page = Arc::make_mut(&mut self.0).entry(page).or_default();
        let page = Arc::make_mut(page);
        page.records.insert(i, s);
        page.fingerprint.take();
        true
    }
    pub(super) fn has(&self, k: Key) -> bool {
        let (page, i) = address(k);
        self.0
            .get(&page)
            .is_some_and(|p| p.records.contains_key(&i))
    }
    // Keep a margin outside the view for hysteresis, but do not pin the
    // summaries of the entire planet as the camera travels.
    pub(super) fn trim(&mut self, eye: DVec2) {
        if self.0.len() < 256 {
            return;
        }
        let mut removed = Vec::new();
        for &(x, z) in self.0.keys() {
            let p = DVec2::new(x as f64, z as f64) * 256. + 128.;
            if (crate::cube::unfold(eye, p).0 - eye).abs().max_element() > 704. * 16. {
                removed.push((x, z));
            }
        }
        if !removed.is_empty() {
            let map = Arc::make_mut(&mut self.0);
            for k in removed {
                map.remove(&k);
            }
        }
    }
    pub(crate) fn hash_tile(&self, x: i32, z: i32, level: u8, h: &mut impl Hasher) {
        // Complete pages occupy the whole interior. Border pages contribute
        // only the exact halo. A folded view uses the per-chunk path.
        self.walk(
            x,
            z,
            level,
            |a, b, s, digest| {
                (a, b, s, digest).hash(h);
            },
            true,
        );
    }
    pub(crate) fn visit(&self, x: i32, z: i32, level: u8, mut f: impl FnMut(i32, i32, Summary)) {
        self.walk(x, z, level, |a, b, s, _| f(a, b, s.unwrap()), false)
    }
    // Walk occupied records in stable order, including a one-cell halo.
    // Folding at a cube edge can rotate the axes and split a page.
    fn walk(
        &self,
        x: i32,
        z: i32,
        level: u8,
        mut f: impl FnMut(i32, i32, Option<Summary>, u128),
        hashing: bool,
    ) {
        if self.0.is_empty() {
            return;
        }
        let n = 1 << level;
        let pad = n / 16;
        let (x0, z0) = (x * n - pad, z * n - pad);
        let (x1, z1) = (x * n + n + pad, z * n + n + pad);
        let flat = [x0, x1 - 1].into_iter().all(|a| {
            [z0, z1 - 1]
                .into_iter()
                .all(|b| crate::cube::tile(a, b) == (a, b, 0))
        });
        if !flat {
            for b in z0..z1 {
                for a in x0..x1 {
                    let (u, v, t) = crate::cube::tile(a, b);
                    let (page, i) = address((u, v));
                    if let Some(&s) = self.0.get(&page).and_then(|p| p.records.get(&i)) {
                        let mut s = s;
                        s.crown.rotate(t);
                        s.roof.rotate(t);
                        s.terrace.rotate(t);
                        for child in s.prisms.iter_mut().chain(&mut s.instances) {
                            child.rotate(t)
                        }
                        f(a, b, Some(s), 0)
                    }
                }
            }
            return;
        }
        for j in z0.div_euclid(16)..=(z1 - 1).div_euclid(16) {
            for i in x0.div_euclid(16)..=(x1 - 1).div_euclid(16) {
                let Some(p) = self.0.get(&(i, j)) else {
                    continue;
                };
                if hashing
                    && i * 16 >= x * n
                    && (i + 1) * 16 <= x * n + n
                    && j * 16 >= z * n
                    && (j + 1) * 16 <= z * n + n
                {
                    f(i, j, None, p.fingerprint());
                    continue;
                }
                for (&k, &s) in p.records.iter() {
                    let a = i * 16 + i32::from(k % 16);
                    let b = j * 16 + i32::from(k / 16);
                    if (x0..x1).contains(&a) && (z0..z1).contains(&b) {
                        f(a, b, Some(s), 0)
                    }
                }
            }
        }
    }
}
impl SurfaceCache {
    pub(super) fn remember(&mut self, k: Key, s: Summary) {
        if self.outer.insert(k, s) {
            self.outer_changes.insert(address(k).0);
        }
    }
    pub(crate) fn outer_changes(&mut self, center: (i32, i32)) -> Vec<Key> {
        // Invalidate in the camera's unfolded coordinate system.
        let view = DVec2::new(center.0 as f64, center.1 as f64) * 16. + 8.;
        self.outer_changes
            .drain()
            .map(|(x, z)| {
                let p = DVec2::new(x as f64, z as f64) * 256. + 128.;
                let q = crate::cube::unfold(view, p).0 / 16.;
                (q.x.floor() as i32, q.y.floor() as i32)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn outer_fold_rotates_landmarks_back_into_the_view() {
        use bevy::math::DVec3;
        let mut views = [false; 4];
        let offsets = [(0, 820), (0, -820), (820, 0), (-820, 0)];
        for (a, b) in [
            DVec3::X,
            DVec3::Y,
            DVec3::Z,
            DVec3::NEG_X,
            DVec3::NEG_Y,
            DVec3::NEG_Z,
        ]
        .into_iter()
        .flat_map(|axis| {
            let center = (crate::cube::coordinates(axis) / 16.).as_ivec2();
            offsets.map(|(x, z)| (center.x + x, center.y + z))
        }) {
            let (u, v, t) = crate::cube::tile(a, b);
            assert_ne!((a, b), (u, v));
            views[t as usize] = true;
            let mut outer = Outer::default();
            let (x, z) = crate::cube::index(3, 11, t);
            let point = [x as u8, z as u8];
            let f = Feature {
                lo: point,
                hi: point,
                block: ids::LAMP,
                top: 511,
                bottom: 500,
            };
            outer.insert(
                (u, v),
                Summary {
                    roof: f,
                    crown: f,
                    ..Default::default()
                },
            );
            for level in [5, 6] {
                let mut n = 0;
                outer.visit(a >> level, b >> level, level, |i, j, s| {
                    assert_eq!((i, j), (a, b));
                    assert_eq!(s.roof.lo, [3, 11]);
                    assert_eq!(s.crown.hi, [3, 11]);
                    n += 1;
                });
                assert_eq!(n, 1);
            }
        }
        assert_eq!(views, [true; 4]);
    }
    #[test]
    fn outer_page_fingerprint_survives_snapshot_and_eviction() {
        let mut cache = SurfaceCache::default();
        let mut data = vec![ids::STONE; 256 * 12];
        cache.install((0, 0), &data);
        let old = cache.snapshot();
        let fingerprint = |s: &SurfaceSnapshot| {
            let mut hash = xxhash_rust::xxh3::Xxh3::new();
            s.2.hash_tile(0, 0, 6, &mut hash);
            hash.digest128()
        };
        let first = fingerprint(&old);
        data[11 * 256] = ids::LAMP;
        cache.edit((0, 0), &data, 0);
        assert_ne!(fingerprint(&cache.snapshot()), first);
        assert_eq!(fingerprint(&old), first);
        let expected = fingerprint(&cache.snapshot());
        let p = SurfaceCache::build(&data);
        for x in 0..LIMIT {
            cache.publish((100 + x as i32 % 100, 100 + x as i32 / 100), p.clone());
        }
        assert!(cache.snapshot().get(0, 0, 4).is_none());
        assert_eq!(fingerprint(&cache.snapshot()), expected);
    }
}
