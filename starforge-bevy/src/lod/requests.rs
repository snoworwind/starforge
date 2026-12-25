//! GPU requests refer to this immutable plan only, never to recycled slots.
use super::*;
use bevy::render::{RenderApp, extract_resource::ExtractResource};
use std::sync::OnceLock;

#[derive(Resource, Default, Clone, ExtractResource)]
#[extract_app(RenderApp)]
pub(crate) struct Requests(pub Option<Arc<Tree>>);

pub(crate) struct Tree {
    pub words: Vec<[u32; 8]>,
    pub result: OnceLock<Vec<u32>>,
    slots: HashMap<LodSectionKey, usize>,
    candidates: Vec<(LodSectionKey, usize)>,
}

impl Tree {
    pub(crate) fn feedback_words(&self) -> usize {
        8 + self.words.len().div_ceil(2)
    }
    fn priority(scores: &[u32], i: usize) -> u32 {
        (scores[8 + i / 2] >> ((i % 2) * 16)) & 65535
    }
    pub(super) fn new(s: &Selection) -> Option<Arc<Self>> {
        if s.demand.is_none()
            || s.split.is_empty()
            || std::env::args().any(|a| a == "--no-lod-feedback")
        {
            return None;
        }
        let mut t = Self {
            candidates: Vec::new(),
            words: Vec::with_capacity(s.split.len() + s.roots.len()),
            slots: HashMap::default(),
            result: OnceLock::new(),
        };
        let roots: Vec<_> = s
            .roots
            .iter()
            .copied()
            .filter(|r| s.split.contains(r))
            .collect();
        if roots.is_empty() {
            return None;
        }
        t.words.resize(roots.len(), [0; 8]);
        t.words[0][7] = roots.len() as u32;
        for (i, k) in roots.into_iter().enumerate() {
            let start = t.words.len();
            t.words[i][3] = start as u32;
            t.visit(s, k);
            t.words[start][7] = t.words.len() as u32;
        }
        // A packed refinement request has a 16-bit node address.
        (t.words.len() <= 65536).then(|| Arc::new(t))
    }
    fn visit(&mut self, s: &Selection, k: LodSectionKey) {
        let leaf = !s.split.contains(&k);
        if leaf {
            if !demand::extra_detail(k.level)
                || !s.targets.contains(&k)
                || s.overlaps_exact.contains(&k)
            {
                return;
            }
            let span = (TILE_COLUMNS as i64) << k.level;
            let reach = s.reach[&k];
            if reach < (span * HORIZON_SPLIT_MULTIPLIER).pow(2)
                || reach >= (span * demand::MAX_SPLIT).pow(2)
            {
                return;
            }
        }
        let idx = self.words.len();
        self.slots.insert(k, idx);
        let b = k.curved_bounds();
        let mut row = [0u32; 8];
        row[..3].copy_from_slice(&b.min().to_array().map(f32::to_bits));
        row[4..7].copy_from_slice(&b.max().to_array().map(f32::to_bits));
        if leaf {
            // Only roots need an end cursor. A terminal probe uses that
            // word to carry its world-space cell size with the high bit set.
            // The all-altitudes curvature envelope is necessary for safety
            // culling, but it strongly overestimates peripheral detail.
            // Only optional probes use a representative terrain band.
            let (x, z) = k.origin_blocks();
            let span = k.span();
            let distance = (s.reach[&k] as f32).sqrt() + span * 0.5;
            let drop =
                0.5 * distance * distance / crate::planet_scale::PLANET_SCALE.local_planet_radius;
            let mid = data::SEA_Y + 24. - drop;
            row[..3].copy_from_slice(&[x as f32, mid - 64., z as f32].map(f32::to_bits));
            row[4..7]
                .copy_from_slice(&[x as f32 + span, mid + 64., z as f32 + span].map(f32::to_bits));
            row[7] = 0x80000000 | (1 << k.level);
            row[3] = idx as u32 + 1;
            self.candidates.push((k, idx));
            self.words.push(row);
            return;
        }
        self.words.push(row);
        for c in k.children_2d() {
            self.visit(s, c);
        }
        self.words[idx][3] = self.words.len() as u32;
    }
    // Additional refinement is additive to the CPU floor. Do not let a
    // camera readback delay initial coverage or displace an urgent repair.
    pub(super) fn refine(
        &self,
        s: &mut Selection,
        snapshot: &world::lod_cache::SurfaceSnapshot,
        eye: Vec2,
        mut enqueue: impl FnMut(LodSectionKey),
    ) -> usize {
        let Some(scores) = self
            .result
            .get()
            .filter(|v| v.len() == self.feedback_words())
        else {
            return 0;
        };
        let mut promoted = 0;
        for &winner in scores.iter().take(s.extra_limit.unwrap_or(8).min(8)) {
            if winner == 0 {
                break;
            }
            let address = (winner & 65535) as usize;
            let Ok(index) = self.candidates.binary_search_by_key(&address, |&(_, i)| i) else {
                continue;
            };
            let k = self.candidates[index].0;
            if !s.targets.contains(&k) {
                continue;
            }
            if k.level == SURFACE_MAX_LEVEL - 1 {
                // The extended history outlives the inner pyramid cache.
                // Don't replace a recorded skyline with seed-only children.
                let mut protected = false;
                snapshot.2.visit(k.x, k.z, k.level, |x, z, _| {
                    if x.div_euclid(32) == k.x && z.div_euclid(32) == k.z {
                        let (u, v, _) = crate::cube::tile(x, z);
                        protected |= snapshot.get(u * 16, v * 16, VOXEL_LEVEL).is_none();
                    }
                });
                if protected {
                    continue;
                }
            }
            s.targets.remove(&k);
            s.split.insert(k);
            s.invalidate_root(k);
            for c in k.children_2d() {
                let size = (TILE_COLUMNS as i64) << c.level;
                let dx = horizon_gap(eye.x.floor() as i64, i64::from(c.x) * size, size);
                let dz = horizon_gap(eye.y.floor() as i64, i64::from(c.z) * size, size);
                s.reach.insert(c, dx * dx + dz * dz);
                s.active.insert(c);
                s.targets.insert(c);
                enqueue(c);
            }
            promoted += 1;
        }
        promoted
    }
    // Return a low-priority budget only after required coverage. Sampling
    // one plan cannot permanently suppress a hidden, recently edited tile.
    pub(super) fn background(&self, k: LodSectionKey, s: &Selection) -> bool {
        if k.level <= 1 || k.level == SURFACE_MAX_LEVEL {
            return false;
        }
        let parent = LodSectionKey {
            x: k.x.div_euclid(2),
            z: k.z.div_euclid(2),
            level: k.level + 1,
            y: 0,
        };
        !s.overlaps_exact.contains(&parent)
            && self.slots.get(&parent).and_then(|&i| {
                self.result
                    .get()
                    .filter(|v| v.len() == self.feedback_words())
                    .map(|v| Self::priority(v, i))
            }) == Some(0)
    }

    // Stable sorting keeps the original sibling order and repair priority.
    // Hidden subtrees still make progress when the visible queue drains.
    pub(super) fn apply(&self, s: &Selection, queue: &mut [LodSectionKey], logging: bool) -> bool {
        let Some(scores) = self.result.get() else {
            return false;
        };
        if scores.len() != self.feedback_words() {
            return false;
        }
        let mut count = 0;
        queue.sort_by_cached_key(|k| {
            let p = LodSectionKey {
                x: k.x.div_euclid(2),
                z: k.z.div_euclid(2),
                level: k.level + 1,
                y: 0,
            };
            if k.level == SURFACE_MAX_LEVEL || s.overlaps_exact.contains(&p) {
                return u32::MAX;
            }
            let score = self.slots.get(&p).map_or(0, |&i| Self::priority(scores, i));
            count += usize::from(score > 0);
            score.max(u32::from(k.level <= 1))
        });
        if logging {
            println!(
                "HORIZON-GPU branches={} requested={} priority_jobs={} queued={}",
                self.slots.len(),
                (0..self.words.len())
                    .filter(|&i| Self::priority(scores, i) > 0)
                    .count(),
                count,
                queue.len()
            );
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn threaded_subtrees_and_async_priorities_preserve_all_jobs() {
        let mut s = build_selection(Vec2::ZERO, 10, 152.);
        let frame = crate::visual::VisualFrame {
            frame_id: 1,
            viewport: UVec2::new(1920, 1080),
            forward: Vec3::NEG_Z,
            up: Vec3::Y,
            fov_y_radians: 1.,
            ..Default::default()
        };
        s.demand = Demand::new(&frame);
        let t = Tree::new(&s).unwrap();
        let roots = t.words[0][7] as usize;
        assert_eq!(t.words.len(), roots + s.split.len() + t.candidates.len());
        let mut cursor = roots;
        for root in &t.words[..roots] {
            assert_eq!(root[3] as usize, cursor);
            let end = t.words[cursor][7] as usize;
            assert!(end > cursor && end <= t.words.len());
            for (i, word) in t.words.iter().enumerate().take(end).skip(cursor) {
                assert!((i + 1..=end).contains(&(word[3] as usize)));
            }
            cursor = end;
        }
        assert_eq!(cursor, t.words.len());
        let mut queue: Vec<_> = s.active.iter().copied().filter(|k| usable(&s, k)).collect();
        let mut before = queue.clone();
        assert!(!t.apply(&s, &mut queue, false));
        t.result
            .set((0..t.feedback_words() as u32).collect())
            .unwrap();
        assert!(t.apply(&s, &mut queue, false));
        assert_ne!(before, queue);
        before.sort();
        queue.sort();
        assert_eq!(before, queue);
    }

    #[test]
    fn adaptive_lod_needs_visible_gpu_votes_and_preserves_parent_cover() {
        let mut s = build_selection(Vec2::ZERO, 10, 152.);
        let frame = crate::visual::VisualFrame {
            frame_id: 1,
            viewport: UVec2::new(1920, 1080),
            forward: Vec3::NEG_Z,
            up: Vec3::Y,
            fov_y_radians: 1.,
            ..Default::default()
        };
        s.demand = Demand::new(&frame);
        let t = Tree::new(&s).unwrap();
        assert!(t.candidates.len() > 8);
        let world = World::new(11, "lush", 3);
        let snapshot = world.surfaces.snapshot();
        let mut scores = vec![0; t.feedback_words()];
        for &(k, i) in &t.candidates {
            assert!(s.targets.contains(&k));
            assert_eq!(t.words[i][7], 0x80000000 | (1 << k.level));
        }
        let (skip, _) = *t.candidates.last().unwrap();
        for (j, &(_, i)) in t.candidates.iter().take(8).enumerate() {
            scores[j] = 0x80000000 | i as u32;
        }
        let n = s.targets.len();
        assert_eq!(t.refine(&mut s, &snapshot, Vec2::ZERO, |_| panic!()), 0);
        t.result.set(scores).unwrap();
        let mut jobs = Vec::new();
        assert_eq!(t.refine(&mut s, &snapshot, Vec2::ZERO, |k| jobs.push(k)), 8);
        assert_eq!(jobs.len(), 32);
        assert_eq!(s.targets.len(), n + 24);
        assert!(s.targets.contains(&skip));
        for k in jobs {
            assert!(s.targets.contains(&k) && s.active.contains(&k) && s.reach.contains_key(&k));
            let parent = LodSectionKey {
                x: k.x.div_euclid(2),
                z: k.z.div_euclid(2),
                level: k.level + 1,
                y: 0,
            };
            assert!(s.active.contains(&parent) && s.split.contains(&parent) && usable(&s, &parent));
        }
    }
}
