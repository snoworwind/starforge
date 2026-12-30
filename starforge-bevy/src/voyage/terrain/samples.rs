//! One rolling window per physical cell size. Old and new meshes share
//! most of the outer rings, even after an altitude-band change. Keep
//! immutable geological data only. Apron grading, positions, LOD morphs,
//! contact, exposure and normals always belong to the current patch.
use super::*;

#[derive(Clone, Copy, Default)]
pub(super) struct Sample {
    pub bed: f64,
    pub color: [f32; 4],
    pub uv: Vec2,
}

#[derive(Clone, Copy)]
struct Entry {
    at: IVec2,
    sample: Sample,
}

impl Entry {
    // A chart is rebased long before a coordinate approaches i32::MIN.
    const EMPTY: Self = Self {
        at: IVec2::MIN,
        sample: Sample {
            bed: 0.,
            color: [0.; 4],
            uv: Vec2::ZERO,
        },
    };
}

#[derive(Default)]
pub(super) struct Cache {
    pub(super) forest: vegetation::ForestCache,
    body: usize,
    axes: Option<DMat3>,
    rings: Vec<Vec<Entry>>,
    #[cfg(test)]
    pub misses: usize,
}

impl Cache {
    pub fn begin(&mut self, plan: Plan) {
        let axes = plan.chart.axes();
        if self.body != plan.p.body || self.axes != Some(axes) {
            if self.body != plan.p.body {
                self.forest = vegetation::ForestCache::default();
            }
            self.rings.clear();
            self.body = plan.p.body;
            self.axes = Some(axes);
        }
        #[cfg(test)]
        {
            self.misses = 0;
        }
    }

    pub fn get(&mut self, cell: grid::Cell, n: DVec3) -> Sample {
        if cell.level >= self.rings.len() {
            self.rings.resize_with(cell.level + 1, Vec::new);
        }
        let ring = &mut self.rings[cell.level];
        // Centre the wrapping window on cell zero. The first patch then
        // visits slots in row order. This rotation leaves collisions and
        // the absolute coordinates used to validate each hit unchanged.
        const HALF: i32 = (grid::Cell::COUNT.isqrt() / 2) as i32;
        let at = cell.at;
        let index = grid::Cell {
            at: at + IVec2::splat(HALF),
            ..cell
        }
        .slot();
        if let Some(slot) = ring.get(index)
            && slot.at == at
        {
            return slot.sample;
        }

        #[cfg(test)]
        {
            self.misses += 1;
        }
        let (land, color, uv) = survey(self.body, n);
        let sample = Sample {
            bed: render_bed(self.body, land, cell.level),
            color,
            uv,
        };
        let value = Entry { at, sample };
        if index < ring.len() {
            ring[index] = value;
        } else {
            if ring.is_empty() {
                ring.reserve_exact(grid::Cell::COUNT);
            }
            // The finer grid owns the middle of each outer ring. Only
            // initialise skipped cells, including gaps on a shifted chart.
            if ring.len() < index {
                ring.resize(index, Entry::EMPTY);
            }
            ring.push(value);
        }
        sample
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn earth_cache_keeps_the_catchment_weights_on_misses_and_hits() {
        let mut cache = Cache::default();
        cache.begin(Plan::new(Position::anchor(2), None, None));
        let mut channels = 0;
        for x in -64..64 {
            let n = nav::normal(-3.0, -62.0 + f64::from(x) * 0.002);
            let expected = geology::sample(2, n).alluvium();
            channels += usize::from(expected.x > 0.);
            for _ in 0..2 {
                let cell = grid::Cell {
                    level: 3,
                    at: IVec2::new(x, 0),
                };
                assert_eq!(cache.get(cell, n).uv, expected);
            }
        }
        assert_eq!(cache.misses, 128);
        assert!(channels > 0);
    }

    fn compare(cache: &mut Cache, plan: Plan) -> usize {
        let warm = build_patch(plan, cache);
        let cold = build(plan);
        let a = warm.ground;
        let b = cold.ground;
        for (key, data) in a.attributes() {
            assert_eq!(
                data.get_bytes(),
                b.attribute(key.id).unwrap().get_bytes(),
                "{}",
                key.name
            );
        }
        assert!(matches!(a.indices(), Some(Indices::U16(_))));
        assert!(a.indices().unwrap().iter().eq(b.indices().unwrap().iter()));
        eprintln!(
            "body={} band={} fresh={} total={}",
            plan.p.body,
            plan.band,
            cache.misses,
            a.count_vertices()
        );
        a.count_vertices()
    }

    #[test]
    fn a_cold_ring_starts_at_the_corner_and_fills_skipped_slots_on_demand() {
        let p = Position::anchor(3);
        let mut cache = Cache::default();
        cache.begin(Plan::new(p, None, None));
        let side = grid::Cell::COUNT.isqrt() as i32;
        let corner = IVec2::splat(-(side / 2));
        let read = |cache: &mut Cache, at: IVec2| {
            let n = (p.frame()
                * DVec3::new(f64::from(at.x) * 8., p.radius(), f64::from(at.y) * 8.))
            .normalize();
            let sample = cache.get(grid::Cell { level: 4, at }, n);
            assert_eq!(sample.bed.to_bits(), height(3, n).to_bits());
        };
        read(&mut cache, corner);
        assert_eq!(cache.rings[4].len(), 1);
        read(&mut cache, -corner);
        read(&mut cache, IVec2::ZERO);
        read(&mut cache, IVec2::ZERO);
        assert_eq!(cache.misses, 3);
        read(&mut cache, corner + IVec2::X * side);
        read(&mut cache, corner);
        assert_eq!(cache.misses, 5);
        assert_eq!(cache.rings[4].len(), grid::Cell::COUNT);
    }

    #[test]
    fn moving_and_regrading_a_patch_preserves_exact_samples() {
        let mut cache = Cache::default();
        let mut p = Position::anchor(3);
        p.altitude = height(p.body, p.up) + 72.;
        let a = Plan::new(p, None, None);
        let total = compare(&mut cache, a);
        assert_eq!(cache.misses, total);
        p.advance(DVec3::new(-28., 0., 17.));
        let b = Plan::new(p, None, Some(a));
        compare(&mut cache, b);
        assert!(cache.misses < total / 4);
        let landing = Plan::new(p, Some(Landing::at(p)), Some(b));
        compare(&mut cache, landing);
        assert_eq!(cache.misses, 0);
        p.altitude += 32000.;
        let high = Plan::new(p, None, Some(b));
        compare(&mut cache, high);
        assert!(cache.misses < total / 8);
        p.advance(DVec3::X * 300000.);
        let far = Plan::new(p, None, Some(high));
        let count = compare(&mut cache, far);
        assert_eq!(cache.misses, count);
        let mut earth = sites::orbit(2, sites::CORSICA);
        earth.altitude = 50000.;
        let coast = Plan::new(earth, None, Some(far));
        let count = compare(&mut cache, coast);
        assert_eq!(cache.misses, count);
        earth.advance(DVec3::new(501., 0., -712.));
        let coast = Plan::new(earth, None, Some(coast));
        compare(&mut cache, coast);
        assert!(cache.misses < count / 3);
        let bytes = cache
            .rings
            .iter()
            .map(|v| std::mem::size_of_val(v.as_slice()))
            .sum::<usize>();
        assert!(bytes < 3 * 1024 * 1024);
    }
}
