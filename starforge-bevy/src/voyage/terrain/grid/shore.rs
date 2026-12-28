//! The depth test intersects the sea with actual land triangles. Split
//! their long waterline edges before deriving surf, normals and contacts.
use super::*;
use std::collections::HashMap;

const BUDGET: usize = 1800;

struct Shore<'a> {
    ground: &'a mut Batch,
    levels: &'a mut Vec<f64>,
    grain: &'a mut Vec<Vec2>,
    blends: &'a mut Vec<Blend>,
    plan: Plan,
    midpoints: HashMap<[u32; 2], u32>,
}

impl Shore<'_> {
    fn midpoint(&mut self, a: u32, b: u32, reach: f32) -> Option<u32> {
        let key = [a.min(b), a.max(b)];
        // A neighbour must still get this split if it exhausted the budget.
        if let Some(&id) = self.midpoints.get(&key) {
            return Some(id);
        }
        if self.midpoints.len() >= BUDGET {
            return None;
        }
        let (a, b) = (a as usize, b as usize);
        let uv = |i| Vec2::from_array(self.ground.uv[i]);
        let chart = self.plan.chart;
        let mid = (uv(a) + uv(b)) * 0.5 - chart.phase;
        let d = mid.length();
        let ratio = uv(a).distance(uv(b)) / (2. + 0.021 * d);
        if d <= 420. || d >= reach || ratio <= 1. {
            return None;
        }
        // The two passes start on cells at least 8 m wide. Their midpoints
        // still lie on whole metres. Recover the fixed chart coordinate so
        // rebasing the eye cannot resample a slightly different coastline.
        let q = (chart.center + mid.as_dvec2()).round();
        let p = self.plan.p;
        let radius = p.radius();
        let n = (chart.axes * DVec3::new(q.x, radius, q.y)).normalize();
        let (land, color, grain) = survey(2, n);
        let actual = self.plan.pads.adjust(n, bed(2, land));
        // Fade to the parent edge at the distance and spacing cutoffs.
        let weight = ((ratio - 1.) * 3.)
            .min((d - 420.) / 120.)
            .min((reach - d) / (reach * 0.15))
            .min(1.);
        let coarse = (self.levels[a] + self.levels[b]) * 0.5;
        let fade = ease(f64::from(weight));
        let h = coarse.lerp(actual, fade);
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

    fn split(&mut self, tri: [u32; 3], reach: f32) {
        let [x, y, z] = tri.map(|i| self.levels[i as usize] < 0.);
        if x == y && y == z {
            self.ground.idx.extend(tri);
            return;
        }
        // Rotate the odd vertex to A without reversing the winding. Only
        // AB and AC cross the waterline. Each can split once per pass.
        let [a, b, c] = if y == z {
            tri
        } else if x == z {
            [tri[1], tri[2], tri[0]]
        } else {
            [tri[2], tri[0], tri[1]]
        };
        match (self.midpoint(a, b, reach), self.midpoint(a, c, reach)) {
            (Some(m), Some(n)) => self.ground.idx.extend([a, m, n, m, b, c, m, c, n]),
            (Some(m), None) => self.ground.idx.extend([a, m, c, m, b, c]),
            (None, Some(n)) => self.ground.idx.extend([a, b, n, n, b, c]),
            (None, None) => self.ground.idx.extend(tri),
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
    // on both sides of the 420 m to 10 km interval for shared edge splits.
    let eligible = |layer: &Layer| (8.0..=1024.).contains(&layer.pitch);
    let wet = |i: u32| levels[i as usize] < 0.;
    if !ground.layers.iter().filter(|l| eligible(l)).any(|l| {
        let span = l.indices[0] as usize..l.indices[SIDE as usize * SIDE as usize] as usize;
        ground.idx[span]
            .as_chunks::<3>()
            .0
            .iter()
            .any(|&[a, b, c]| wet(a) != wet(b) || wet(a) != wet(c))
    }) {
        return;
    }
    let mut layers = std::mem::take(&mut ground.layers);
    let mut shore = Shore {
        ground,
        levels,
        grain,
        blends,
        plan,
        midpoints: HashMap::new(),
    };
    for reach in [10_000., 2200.] {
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
                    shore.split(tri, reach);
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
            let h = bed(2, surface(2, n).1);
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
