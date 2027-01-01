//! The depth test intersects the sea with actual land triangles. Split
//! long waterline and steep upland edges before deriving surf, normals and contacts.
use super::*;
use std::collections::{HashMap, HashSet};

const COAST_BUDGET: usize = 1800;
const BUDGET: usize = COAST_BUDGET + 3200;

struct Shore<'a> {
    ground: &'a mut Batch,
    levels: &'a mut Vec<f64>,
    grain: &'a mut Vec<Vec2>,
    blends: &'a mut Vec<Blend>,
    plan: Plan,
    uplands: bool,
    midpoints: HashMap<[u32; 2], u32>,
    // Remember rejected shoal probes across the two incident triangles.
    checked: HashSet<[u32; 2]>,
}

impl Shore<'_> {
    fn limit(&self) -> usize {
        if self.uplands { BUDGET } else { COAST_BUDGET }
    }

    fn midpoint(&mut self, a: u32, b: u32, reach: f32, crossing: bool) -> Option<u32> {
        let key = [a.min(b), a.max(b)];
        // A neighbour must still get this split if it exhausted the budget.
        if let Some(&id) = self.midpoints.get(&key) {
            return Some(id);
        }
        if self.midpoints.len() >= self.limit() {
            return None;
        }
        let [a, b] = key.map(|i| i as usize);
        let uv = |i| Vec2::from_array(self.ground.uv[i]);
        let chart = self.plan.chart;
        let mid = (uv(a) + uv(b)) * 0.5 - chart.phase;
        let d = mid.length();
        let length = uv(a).distance(uv(b));
        let ratio = length / (2. + 0.016 * d);
        if d <= 420. || d >= reach || ratio <= 1. {
            return None;
        }
        // Use only the endpoints to select ridge edges. The neighbouring
        // triangle must arrive at the same decision across grid rings.
        let mut cliff = 1.;
        if self.uplands {
            let low = self.levels[a].min(self.levels[b]);
            let grade = (self.levels[a] - self.levels[b]).abs() as f32 / length;
            if low <= 24. || grade <= 0.16 {
                return None;
            }
            cliff = ((grade - 0.16) / 0.21).min(1.) * ((low as f32 - 24.) / 35.).min(1.);
        } else if !crossing {
            // A low saddle can contain a channel or a skerry even when
            // both posts are on the same side of the waterline. Look only
            // near the datum and use a separate CPU sampling budget.
            let h = self.levels[a].abs().max(self.levels[b].abs());
            if h > 0.095 * f64::from(length) + 0.5
                || self.checked.len() >= COAST_BUDGET / 5
                || !self.checked.insert(key)
            {
                return None;
            }
        }
        // The passes start on cells at least 8 m wide. Their midpoints
        // still lie on whole metres. Recover the fixed chart coordinate so
        // rebasing the eye cannot resample a slightly different coastline.
        let q = (chart.center + mid.as_dvec2()).round();
        let p = self.plan.p;
        let radius = p.radius();
        let n = (chart.axes * DVec3::new(q.x, radius, q.y)).normalize();
        let (land, color, grain) = survey(2, n);
        // Use the fine-grid separation, including for exposed ridges.
        let actual = render_bed(2, land, 0);
        // Fade to the parent edge at the distance and spacing cutoffs.
        let weight = ((ratio - 1.) * 3.)
            .min((d - 420.) / 120.)
            .min((reach - d) / (reach * 0.15))
            .min(1.);
        let coarse = (self.levels[a] + self.levels[b]) * 0.5;
        let fade = ease(f64::from(weight * cliff));
        let h = coarse.lerp(actual, fade);
        if self.uplands && actual <= 0. || !self.uplands && !crossing && (h < 0.) == (coarse < 0.) {
            return None;
        }
        let pos = p.frame().transpose() * (n * (radius + h) - p.up * radius);
        let id = self.levels.len() as u32;
        self.levels.push(h);
        self.grain.push(grain);
        if fade < 1. {
            self.blends.push(Blend {
                i: id,
                a: a as u32,
                b: b as u32,
                weight: (1. - fade) as f32,
            });
        }
        self.ground.vertex(
            pos.as_vec3(),
            color,
            (q - chart.center).as_vec2() + chart.phase,
        );
        self.midpoints.insert(key, id);
        Some(id)
    }

    fn split(&mut self, tri: [u32; 3], reach: f32, pitch: f32, probe: bool) {
        let wet = tri.map(|i| self.levels[i as usize] < 0.);
        let mixed = wet[0] != wet[1] || wet[1] != wet[2];
        // An unsplit face is at most one grid diagonal wide. Reject
        // elevated inland and deep ocean cells without touching the
        // midpoint cache or projecting every edge into the chart.
        let band = 0.5 + 0.16 * f64::from(pitch);
        if self.uplands {
            if tri
                .iter()
                .filter(|&&i| self.levels[i as usize] > 24.)
                .count()
                < 2
            {
                self.ground.idx.extend(tri);
                return;
            }
        } else if !mixed && (!probe || tri.iter().all(|&i| self.levels[i as usize].abs() > band)) {
            self.ground.idx.extend(tri);
            return;
        }
        let mut cuts = [None; 3];
        for i in 0..3 {
            let j = (i + 1) % 3;
            let crosses = wet[i] != wet[j];
            if crosses || probe {
                cuts[i] = self.midpoint(tri[i], tri[j], reach, crosses);
            }
        }
        match cuts {
            [None, None, None] => self.ground.idx.extend(tri),
            [Some(x), Some(y), Some(z)] => {
                let [a, b, c] = tri;
                self.ground.idx.extend([a, x, z, x, b, y, z, y, c, x, y, z]);
            }
            _ => {
                // Rotate without reversing winding. Arrange two split
                // edges as AB and CA, or a single split as AB.
                let i = (0..3)
                    .find(|&i| cuts[i].is_some() && cuts[(i + 1) % 3].is_none())
                    .unwrap();
                let j = (i + 1) % 3;
                let k = (i + 2) % 3;
                let (a, b, c) = (tri[i], tri[j], tri[k]);
                let m = cuts[i].unwrap();
                if let Some(n) = cuts[k] {
                    let u = |i: u32| Vec2::from_array(self.ground.uv[i as usize]);
                    if u(m).distance_squared(u(c)) < u(n).distance_squared(u(b)) {
                        self.ground.idx.extend([a, m, n, m, b, c, m, c, n]);
                    } else {
                        self.ground.idx.extend([a, m, n, m, b, n, n, b, c]);
                    }
                } else {
                    self.ground.idx.extend([a, m, c, m, b, c]);
                }
            }
        }
    }
}

pub(in crate::voyage::terrain) fn refine(
    ground: &mut Batch,
    levels: &mut Vec<f64>,
    grain: &mut Vec<Vec2>,
    blends: &mut Vec<Blend>,
    plan: Plan,
) {
    // A layer spans roughly 15–30 cells per axis. Include a guard layer
    // on both sides of the 420 m to 13 km interval for shared edge splits.
    let eligible = |layer: &Layer| (8.0..=1024.).contains(&layer.pitch);
    let wet = |i: u32| levels[i as usize] < 0.;
    let coastline = ground.layers.iter().filter(|l| eligible(l)).any(|l| {
        let span = l.indices[0] as usize..l.indices[SIDE as usize * SIDE as usize] as usize;
        ground.idx[span]
            .as_chunks::<3>()
            .0
            .iter()
            .any(|&[a, b, c]| wet(a) != wet(b) || wet(a) != wet(c))
    });
    let mut layers = std::mem::take(&mut ground.layers);
    let mut shore = Shore {
        ground,
        levels,
        grain,
        blends,
        plan,
        uplands: false,
        midpoints: HashMap::new(),
        checked: HashSet::new(),
    };
    // Resolve the main waterline first. Then spend the remaining
    // budget on smaller embayments and hidden crossings.
    for (reach, probe, uplands) in [
        (10_000., false, false),
        (8900., true, false),
        (13_000., true, true),
    ] {
        shore.uplands = uplands;
        if !uplands && (!coastline || shore.midpoints.len() >= COAST_BUDGET) {
            continue;
        }
        let original = std::mem::take(&mut shore.ground.idx);
        shore.ground.idx =
            Vec::with_capacity(original.len() + 6 * (BUDGET - shore.midpoints.len()));
        for layer in &mut layers {
            let mut start = layer.indices[0] as usize;
            if !eligible(layer) {
                let end = *layer.indices.last().unwrap() as usize;
                let delta = (shore.ground.idx.len() - start) as u32;
                for i in &mut layer.indices {
                    *i += delta;
                }
                shore.ground.idx.extend_from_slice(&original[start..end]);
                continue;
            }
            layer.indices[0] = shore.ground.idx.len() as u32;
            for limit in &mut layer.indices[1..] {
                let end = *limit as usize;
                for &tri in original[start..end].as_chunks::<3>().0 {
                    shore.split(tri, reach, layer.pitch, probe);
                }
                *limit = shore.ground.idx.len() as u32;
                start = end;
            }
        }
        if shore.midpoints.len() >= BUDGET {
            break;
        }
    }
    shore.ground.layers = layers;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn submerged_render_samples_preserve_centimetre_relief() {
        for h in [-0.19, -0.07, -0.01, 0., 0.01] {
            for level in 0..=9 {
                assert_eq!(render_bed(2, h, level), h);
            }
        }
        assert_eq!(render_bed(2, -0.0001, 0), -0.005);
        assert_eq!(render_bed(2, -0.0001, 10), -0.01);
        assert_eq!(render_bed(2, -0.0001, 15), -0.2);
        assert_eq!(render_bed(3, -0.0001, 15), -0.0001);
        assert_eq!(bed(2, -0.01), -0.2);
    }

    #[test]
    fn hidden_crossing_samples_the_real_midpoint_once() {
        let p = Position::anchor(2);
        let plan = Plan::new(p, None, None);
        let chart = plan.chart;
        let n = (chart.axes * DVec3::new(600., p.radius(), 0.)).normalize();
        let actual = render_bed(2, surface(2, n).1, 0);
        // Simulate an edge whose endpoints alone would miss this
        // channel or skerry. The projected midpoint is sampled in full.
        let coarse = if actual < 0. { 0.02 } else { -0.02 };
        let mut ground = Batch::default();
        for x in [584., 616.] {
            ground.vertex(Vec3::ZERO, [1.; 4], Vec2::new(x, 0.) + chart.phase);
        }
        let mut levels = vec![coarse; 2];
        let mut grain = vec![Vec2::ZERO; 2];
        let mut blends = Vec::new();
        let mut shore = Shore {
            ground: &mut ground,
            levels: &mut levels,
            grain: &mut grain,
            blends: &mut blends,
            plan,
            uplands: false,
            midpoints: HashMap::new(),
            checked: HashSet::new(),
        };
        assert_eq!(shore.midpoint(0, 1, 8900., false), Some(2));
        assert_eq!(shore.midpoint(1, 0, 8900., false), Some(2));
        assert_eq!(shore.levels.len(), 3);
        assert!((shore.levels[2] - actual).abs() < 1e-6);
        assert_eq!(shore.checked.len(), 1);
        assert_eq!(shore.grain.len(), 3);
    }

    // Inspect the same band of granite points that crosses the 32/64 m
    // grid transition south of the Corsica descent site.
    fn median_edge(g: &Batch, levels: &[f64]) -> f32 {
        let mut lengths = Vec::new();
        for &[a, b, c] in g.idx.as_chunks::<3>().0 {
            for (i, j) in [(a, b), (b, c), (c, a)] {
                if i >= j || (levels[i as usize] < 0.) == (levels[j as usize] < 0.) {
                    continue;
                }
                let [x, y] = [i, j].map(|k| Vec2::from_array(g.uv[k as usize]));
                if (700.0..1500.).contains(&((x + y) * 0.5 - g.phase).length()) {
                    lengths.push(x.distance(y));
                }
            }
        }
        lengths.sort_unstable_by(f32::total_cmp);
        lengths[lengths.len() / 2]
    }

    #[test]
    fn corsica_breaks_up_long_waterlines_without_cracks_or_stale_contact_cells() {
        let mut p = sites::orbit(2, sites::CORSICA);
        p.altitude = 6_000.;
        let mut plan = Plan::new(p, None, None);
        assert_eq!(plan.band, 1);
        // A reprojected chart can retain a nonzero texture phase.
        let phase = Vec2::new(-843.25, 571.125);
        plan.chart.phase = phase;
        let mut g = Batch { phase, ..default() };
        let mut levels = Vec::new();
        let frame = p.frame().transpose();
        let r = p.radius();
        let mut blends = build_step(&mut g, plan.chart, r, 2., |g, n, q, _| {
            let h = render_bed(2, surface(2, n).1, 0);
            levels.push(h);
            let pos = (frame * (n * (r + h) - p.up * r)).as_vec3();
            g.vertex(pos, [1.; 4], q + phase);
        });
        blend_edges(&mut g, &mut levels, r, &blends);
        let (before, indices) = (levels.len(), g.idx.len());
        let old = median_edge(&g, &levels);
        let mut grain = vec![Vec2::ZERO; before];
        refine(&mut g, &mut levels, &mut grain, &mut blends, plan);
        let extra = levels.len() - before;
        let new = median_edge(&g, &levels);
        eprintln!("Corsica: {extra} new vertices; median shore edge {old:.2} -> {new:.2} m");
        assert!((1..=BUDGET).contains(&extra) && new <= old * 0.65);
        // This view contains both a coastline and steep inland ridges.
        assert!(levels[before..].iter().any(|&h| h > 60.));
        assert_eq!(grain.len(), levels.len());
        assert!(grain[before..].iter().all(|uv| (0. ..=1.).contains(&uv.x)));
        assert_eq!(g.idx.len(), indices + 6 * extra);
        for (&v, &uv) in g.positions[before..].iter().zip(&g.uv[before..]) {
            let q = Vec3::from_array(v);
            let offset = Vec2::from_array(uv) - phase;
            assert!(offset.distance(q.xz()) < 2.);
            assert!((contact(&g, q.xz()).unwrap() - q.y).abs() < 0.02);
        }
        let mut edges = HashMap::new();
        for &[a, b, c] in g.idx.as_chunks::<3>().0 {
            for (i, j) in [(a, b), (b, c), (c, a)] {
                *edges.entry((i.min(j), i.max(j))).or_insert(0u8) += 1;
            }
        }
        assert!(edges.values().all(|&n| n <= 2));
        assert_eq!(
            edges.values().filter(|&&n| n == 1).count(),
            4 * SIDE as usize
        );
    }
}
