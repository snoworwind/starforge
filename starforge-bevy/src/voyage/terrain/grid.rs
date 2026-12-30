//! Nested 2:1 grids in a fixed tangent chart. A new camera position chooses
//! which cells to draw, never the directions at which terrain is evaluated.
//! All levels are part of one indexed mesh, including the transition strips.
use super::*;
use bevy::math::DVec2;
pub(super) mod shore;

const HALF: i32 = 30;
const SIDE: i32 = HALF * 2;
const STEP: f64 = 0.5;

#[derive(Clone, Copy)]
pub(super) struct Chart {
    axes: DMat3,
    center: DVec2,
    base: DVec2,
    pub phase: Vec2,
}

impl Chart {
    // Project the same prevailing wind that built the dunes. Quantise
    // to complete cycles per 128 UV units (three repeats per chart)
    // so travelling through a wrapped phase never moves the ripples.
    pub(super) fn sand_waves(self) -> Vec4 {
        let vector = (self.axes.transpose() * geology::SAND_DRIFT).xz();
        let dir = vector.try_normalize().unwrap_or(DVec2::X);
        let phase = |cycles: f64| ((dir * (cycles * 128.)).round() / 128.).as_vec2();
        let a = phase(0.9);
        let b = phase(25.);
        Vec4::new(a.x, a.y, b.x, b.y)
    }

    pub fn at(p: Position, previous: Option<Self>) -> Self {
        // The chart is independent of pilot yaw, landing mode and camera.
        // Reproject only after travelling hundreds of kilometres. Retain the
        // grain offset across that change, including at the date line.
        let axes = previous.map_or_else(|| p.frame(), |old| old.axes);
        let q = axes.transpose() * p.up;
        let center = q.xz() * (p.radius() / q.y.max(0.5));
        let base = previous.map_or(DVec2::ZERO, |a| a.base);
        let half = DVec2::splat(1152.);
        let phase = ((base + center + half).rem_euclid(half * 2.) - half).as_vec2();
        if q.y < 0.998 {
            Self {
                axes: p.frame(),
                center: DVec2::ZERO,
                base: phase.as_dvec2(),
                phase,
            }
        } else {
            Self {
                axes,
                center,
                base,
                phase,
            }
        }
    }
}

pub(super) struct Layer {
    origin: Vec2,
    pitch: f32,
    // Prefix sums address each cell's triangles, including shoreline splits.
    indices: Vec<u32>,
}

fn key(x: i32, z: i32) -> usize {
    (z * (SIDE + 1) + x) as usize
}

#[derive(Clone, Copy)]
pub(super) struct Blend {
    i: u32,
    a: u32,
    b: u32,
    weight: f32,
}

fn morph(offset: DVec2) -> f32 {
    let t = (offset.abs().max_element() - f64::from(HALF - 12)) / 11.;
    ease(t.clamp(0., 1.)) as f32
}

#[cfg(test)]
pub(super) fn build(
    ground: &mut Batch,
    chart: Chart,
    radius: f64,
    mut sample: impl FnMut(&mut Batch, DVec3, Vec2),
) -> Vec<Blend> {
    build_step(ground, chart, radius, STEP, |g, n, q, _| sample(g, n, q))
}

/// Absolute integer coordinates in one of the chart's power-of-two lattices.
/// Never reconstruct a key from the translated f32 render positions.
pub(super) struct Cell {
    pub level: usize,
    pub at: IVec2,
}

impl Cell {
    pub const COUNT: usize = ((SIDE + 1) * (SIDE + 1)) as usize;

    pub fn slot(&self) -> usize {
        let wrapped = self.at.rem_euclid(IVec2::splat(SIDE + 1));
        key(wrapped.x, wrapped.y)
    }
}

impl Chart {
    pub fn axes(self) -> DMat3 {
        self.axes
    }
}

pub(super) fn build_step(
    ground: &mut Batch,
    chart: Chart,
    radius: f64,
    min_step: f64,
    mut sample: impl FnMut(&mut Batch, DVec3, Vec2, Cell),
) -> Vec<Blend> {
    let mut blends = Vec::new();
    let mut step = min_step.max(STEP);
    let mut previous = Vec::new();
    let mut last = IVec2::ZERO;
    loop {
        let level = ((step / STEP) as usize).ilog2() as usize;
        // Even lower corners put every edge on the next coarser lattice.
        let start = (chart.center / (step * 2.)).round().as_ivec2() * 2 - IVec2::splat(HALF);
        let offset = start * 2 - last;
        let min = -offset / 2;
        let max = min + IVec2::splat(HALF);
        let nested = !previous.is_empty();
        let mut ids = Vec::with_capacity(((SIDE + 1) * (SIDE + 1)) as usize);
        for z in 0..=SIDE {
            for x in 0..=SIDE {
                if nested && (min.x..=max.x).contains(&x) && (min.y..=max.y).contains(&z) {
                    ids.push(previous[key(2 * x + offset.x, 2 * z + offset.y)]);
                } else {
                    ids.push(ground.positions.len() as u32);
                    let at = start + IVec2::new(x, z);
                    let q = at.as_dvec2() * step;
                    let n = (chart.axes * DVec3::new(q.x, radius, q.y)).normalize();
                    sample(ground, n, (q - chart.center).as_vec2(), Cell { level, at });
                }
            }
        }
        // Odd fine samples disappear on the next coarser lattice. Fade
        // them to their two endpoints before they reach the shared edge.
        // The diagonal is the same a-c diagonal emitted below.
        for z in 0..=SIDE {
            for x in 0..=SIDE {
                let dx = x % 2;
                let dz = z % 2;
                if dx + dz == 0 || x.min(z).min(SIDE - x).min(SIDE - z) >= 13 {
                    continue;
                }
                // Use the unsnapped eye for morph weights. A two-cell
                // grid shift then changes topology only where the odd
                // samples have already converged on the parent plane.
                let q = (start + IVec2::new(x, z)).as_dvec2() - chart.center / step;
                blends.push(Blend {
                    i: ids[key(x, z)],
                    a: ids[key(x - dx, z - dz)],
                    b: ids[key(x + dx, z + dz)],
                    weight: morph(q),
                });
            }
        }
        let mut indices = Vec::with_capacity((SIDE * SIDE + 1) as usize);
        for z in 0..SIDE {
            for x in 0..SIDE {
                indices.push(ground.idx.len() as u32);
                let in_x = (min.x..max.x).contains(&x);
                let in_z = (min.y..max.y).contains(&z);
                if nested && in_x && in_z {
                    continue;
                }
                let corners = [
                    ids[key(x, z)],
                    ids[key(x, z + 1)],
                    ids[key(x + 1, z + 1)],
                    ids[key(x + 1, z)],
                ];
                let edge = if in_z && x == max.x {
                    Some((0, 0, 1))
                } else if in_x && z + 1 == min.y {
                    Some((1, 1, 2))
                } else if in_z && x + 1 == min.x {
                    Some((2, 2, 1))
                } else if in_x && z == max.y {
                    Some((3, 1, 0))
                } else {
                    None
                };
                if let Some((k, dx, dz)) = edge.filter(|_| nested) {
                    // The midpoint belongs to the fine mesh. Connect it to
                    // both far corners so there is no T-junction or skirt.
                    let m = previous[key(2 * x + offset.x + dx, 2 * z + offset.y + dz)];
                    let [a, b, c, d] = std::array::from_fn(|i| corners[(k + i) % 4]);
                    ground.idx.extend([a, m, d, m, b, c, m, c, d]);
                } else {
                    let [a, b, c, d] = corners;
                    ground.idx.extend([a, b, c, c, d, a]);
                }
            }
        }
        indices.push(ground.idx.len() as u32);
        ground.layers.push(Layer {
            origin: (start.as_dvec2() * step - chart.center).as_vec2(),
            pitch: step as f32,
            indices,
        });
        if step * f64::from(HALF) >= radius * 0.32 {
            break;
        }
        previous = ids;
        last = start;
        step *= 2.;
    }
    blends
}

pub(super) fn blend_edges(ground: &mut Batch, levels: &mut [f64], radius: f64, blends: &[Blend]) {
    for &Blend { i, a, b, weight } in blends {
        if weight == 0. {
            continue;
        }
        let (i, a, b) = (i as usize, a as usize, b as usize);
        let delta = ((levels[a] + levels[b]) * 0.5 - levels[i]) * f64::from(weight);
        levels[i] += delta;
        let pos = Vec3::from_array(ground.positions[i]);
        let up = (pos + Vec3::Y * radius as f32).normalize();
        ground.positions[i] = (pos + up * delta as f32).to_array();
    }
}

/// Morph the actual material the fragment shader will receive. In
/// particular, slope, canopy cover and sediment are evaluated *after*
/// height morphing. A vanishing midpoint must converge to the colour
/// and cover of the coarser edge, even where it crossed a narrow creek.
pub(super) fn blend_materials(ground: &mut Batch, blends: &[Blend]) {
    for &Blend { i, a, b, weight } in blends {
        if weight == 0. {
            continue;
        }
        let (i, a, b) = (i as usize, a as usize, b as usize);
        if !ground.ecology.is_empty() {
            let parent = (ground.ecology[a][1] + ground.ecology[b][1]) * 0.5;
            ground.ecology[i][1] = ground.ecology[i][1].lerp(parent, weight);
        } else if !ground.uv.is_empty() {
            // Rocky charts include the original height and a warp.
            // Collapse both with the disappearing vertex. UVs remain
            // unwrapped within a patch, even across the texture seam.
            let uv = |j: usize| Vec2::from_array(ground.uv[j]);
            ground.uv[i] = uv(i).lerp((uv(a) + uv(b)) * 0.5, weight).to_array();
        }
        let color = |j: usize| Vec4::from_array(ground.colors[j]);
        ground.colors[i] = color(i)
            .lerp((color(a) + color(b)) * 0.5, weight)
            .to_array();
    }
}

/// Crown pigment is added after placement. Morph its signed change
/// separately so the regional colour and coverage blend exactly once.
/// Keep the zero mask on excluded ground (snow, bare bars and dunes).
pub(super) fn blend_canopy(delta: &mut [f32], blends: &[Blend]) {
    for &Blend { i, a, b, weight } in blends {
        let i = i as usize;
        if weight > 0. && delta[i] != 0. {
            let parent = (delta[a as usize] + delta[b as usize]) * 0.5;
            delta[i] = delta[i].lerp(parent, weight);
        }
    }
}

/// Samples for props are local to the current patch. The chart and the
/// exact ground projection can differ by part of a cell on sloping terrain,
/// so test the neighbouring triangles too, including across a level seam.
pub(super) fn contact(ground: &Batch, point: Vec2) -> Option<f32> {
    contact_slope(ground, point, Vec2::ZERO).map(|(height, _)| height)
}

/// Also return the rise along `span` if both ends of the segment lie
/// on this face. Otherwise the caller must sample each end separately.
pub(super) fn contact_slope(ground: &Batch, point: Vec2, span: Vec2) -> Option<(f32, Option<f32>)> {
    sample_face::<false, false>(ground, point, span).map(|(h, rise, _)| (h, rise))
}

/// Query the same ice and sand ramps the fragment shader interpolates.
/// Low maritime glaciers can be hundreds of metres below the tree line.
/// Keep the signed deposit from that very face for rushes and sedges.
/// A second search can choose the other side of a fading grid seam.
pub(super) fn plant_contact(ground: &Batch, point: Vec2) -> Option<(f32, f32)> {
    sample_face::<true, true>(ground, point, Vec2::ZERO)
        .and_then(|(h, _, soil)| (soil >= -0.70).then_some((h, soil)))
}

/// Gravel extends beyond the last reeds to the lip of the water.
/// Return the interpolated soil ramp alongside height in one triangle
/// query so the pebbles share the bank's wetness, including at LOD seams.
pub(super) fn loose_contact(ground: &Batch, point: Vec2) -> Option<(f32, f32)> {
    sample_face::<true, false>(ground, point, Vec2::ZERO).map(|(h, _, soil)| (h, soil))
}

fn sample_face<const COVER: bool, const PLANT: bool>(
    ground: &Batch,
    point: Vec2,
    span: Vec2,
) -> Option<(f32, Option<f32>, f32)> {
    // Distinguish an empty cell from a hit on barren soil. A root
    // on ice or dunes has a definitive answer, so do not search all
    // neighbouring cells in every coarser ring for the same triangle.
    // Keep the loose-gravel seam search unchanged.
    let sample = |start: u32, end: u32| {
        for tri in ground.idx[start as usize..end as usize].as_chunks::<3>().0 {
            let [a, b, c] = tri.map(|i| Vec3::from_array(ground.positions[i as usize]));
            let x = (b - a).xz();
            let y = (c - a).xz();
            let d = point - a.xz();
            let det = x.perp_dot(y);
            let r = d.perp_dot(y) / det;
            let t = x.perp_dot(d) / det;
            if r >= -1e-5 && t >= -1e-5 && r + t <= 1.00001 {
                let mut deposit = 0.;
                if COVER && !ground.ecology.is_empty() {
                    let [u, v, w] = tri.map(|i| {
                        Vec2::new(ground.ecology[i as usize][1], ground.colors[i as usize][3])
                    });
                    let soil = u + (v - u) * r + (w - u) * t;
                    deposit = soil.y;
                    if soil.x < -0.32 || !(-1.10..=1.42).contains(&deposit) {
                        // Both faces can pass the tolerance test on a
                        // shared edge. Preserve the neighbour search
                        // there, especially across a change in pitch.
                        let interior = r > 1e-4 && t > 1e-4 && r + t < 0.9999;
                        return (PLANT && interior).then_some(None);
                    }
                }
                let h = a.y + (b.y - a.y) * r + (c.y - a.y) * t;
                if span == Vec2::ZERO {
                    return Some(Some((h, Some(0.), deposit)));
                }
                let dr = span.perp_dot(y) / det;
                let dt = x.perp_dot(span) / det;
                let inside = r >= dr.abs() && t >= dt.abs() && r + t + (dr + dt).abs() <= 1.;
                let rise = (b.y - a.y) * dr + (c.y - a.y) * dt;
                return Some(Some((h, inside.then_some(rise), deposit)));
            }
        }
        None
    };
    for layer in &ground.layers {
        let q = ((point - layer.origin) / layer.pitch).floor().as_ivec2();
        if q.min_element() < -1 || q.max_element() > SIDE {
            continue;
        }
        // Almost all blade roots land in the predicted cell. Only probe
        // the surrounding strip when projection or a seam moves its edges.
        if q.min_element() >= 0 && q.max_element() < SIDE {
            let i = (q.y * SIDE + q.x) as usize;
            if let Some(h) = sample(layer.indices[i], layer.indices[i + 1]) {
                return h;
            }
        }
        for z in (q.y - 1).max(0)..=(q.y + 1).min(SIDE - 1) {
            let i = z * SIDE;
            let first = layer.indices[(i + (q.x - 1).max(0)) as usize];
            let end = layer.indices[(i + (q.x + 2).min(SIDE)) as usize];
            if let Some(h) = sample(first, end) {
                return h;
            }
        }
    }
    None
}

#[cfg(test)]
pub(super) fn plane() -> Batch {
    let mut batch = Batch::default();
    let chart = Chart::at(Position::anchor(2), None);
    build(&mut batch, chart, 100., |g, _, q| {
        g.positions.push([q.x, 0., q.y])
    });
    batch
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_disappearing_leaf_patch_inherits_only_the_change_in_cover() {
        let mut delta = [0.375, -0.125, -0.25, 0.];
        let seam = |i, weight| Blend {
            i,
            a: 0,
            b: 1,
            weight,
        };
        blend_canopy(&mut delta, &[seam(2, 0.5), seam(3, 1.)]);
        assert_eq!(delta, [0.375, -0.125, -0.0625, 0.]);
        blend_canopy(&mut delta, &[seam(2, 1.)]);
        assert_eq!(delta[2], 0.125);
    }

    #[test]
    fn disappearing_rock_inherits_unwrapped_parent_uv_and_pigment() {
        for weight in [0., 0.5, 1.] {
            let mut ground = Batch {
                uv: vec![[255., -1.], [257., 3.], [254., 5.]],
                colors: vec![[0.; 4], [1.; 4], [0.; 4]],
                ..default()
            };
            blend_materials(
                &mut ground,
                &[Blend {
                    i: 2,
                    a: 0,
                    b: 1,
                    weight,
                }],
            );
            assert_eq!(ground.uv[2], [254. + 2. * weight, 5. - 4. * weight]);
            assert_eq!(ground.colors[2], [0.5 * weight; 4]);
        }
    }

    #[test]
    fn a_disappearing_creek_sample_inherits_parent_soil_and_cover() {
        let mut ground = Batch {
            colors: vec![[0.; 4], [1.; 4], [0., 0., 0., -1.]],
            ecology: vec![[2., 0.5], [4., 1.], [3., 0.]],
            ..default()
        };
        for weight in [0., 0.5, 1.] {
            ground.colors[2] = [0., 0., 0., -1.];
            ground.ecology[2][1] = 0.;
            blend_materials(
                &mut ground,
                &[Blend {
                    i: 2,
                    a: 0,
                    b: 1,
                    weight,
                }],
            );
            assert_eq!(ground.colors[2][0], weight * 0.5);
            assert_eq!(ground.colors[2][3], -1. + 1.5 * weight);
            assert_eq!(ground.ecology[2], [3., 0.75 * weight]);
        }
    }

    #[test]
    fn dune_ripples_follow_local_transport_across_chart_wraps() {
        for (lat, lon) in [(24., 15.), (22.95, 53.8), (-25., 138.), (-23., -69.)] {
            let mut p = Position::anchor(2);
            p.up = nav::normal(lat, lon);
            p.east = nav::east(p.up);
            let map = Chart::at(p, None);
            let waves = map.sand_waves();
            let desired = (p.frame().transpose() * geology::SAND_DRIFT)
                .xz()
                .normalize()
                .as_vec2();
            for dir in [waves.xy(), waves.zw()] {
                assert!(dir.normalize().dot(desired) > 0.9999);
                assert_eq!((dir * 384.).fract(), Vec2::ZERO);
            }
            p.advance(DVec3::new(3268., 0., -3705.));
            assert_eq!(Chart::at(p, Some(map)).sand_waves(), waves);
        }
    }

    #[test]
    fn ice_and_dunes_support_rocks_but_exclude_roots() {
        let mut ground = plane();
        let n = ground.positions.len();
        for (cover, soil, can_grow) in [
            (0., 0.55, true),
            (-1.7, 0.5, false),
            (-0.9, 0., false),
            (0., 1.9, false),
        ] {
            ground.ecology = vec![[0., cover]; n];
            ground.colors = vec![[1., 1., 1., soil]; n];
            let at = Vec2::new(0.41, 0.27);
            assert_eq!(contact(&ground, at), Some(0.));
            assert_eq!(plant_contact(&ground, at).is_some(), can_grow);
        }
    }

    #[test]
    fn gravel_follows_the_bare_bar_but_never_the_river_bed() {
        let mut ground = plane();
        ground.ecology = vec![[0., 0.]; ground.positions.len()];
        ground.colors = ground
            .positions
            .iter()
            .map(|[x, _, _]| [1., 1., 1., -x])
            .collect();
        for (x, roots, grains) in [
            (0.65, true, true),
            (0.91, false, true),
            (1.09, false, true),
            (1.20, false, false),
            (1.49, false, false),
        ] {
            let q = Vec2::new(x, 0.36);
            let root = plant_contact(&ground, q);
            assert_eq!(root.is_some(), roots);
            if roots {
                assert_eq!(root, loose_contact(&ground, q));
            }
            let contact = loose_contact(&ground, q);
            assert_eq!(contact.is_some(), grains);
            if let Some((h, soil)) = contact {
                assert_eq!(h, 0.);
                assert!((soil + x).abs() < 1e-5);
            }
        }
    }

    #[test]
    fn odd_samples_reach_the_parent_before_the_ring_moves() {
        for side in [-1., 1.] {
            for i in -100..=100 {
                let shift = i as f64 / 100.;
                let edge = f64::from(HALF) + shift;
                assert_eq!(morph(DVec2::new(edge * side, 0.)), 1.);
                assert_eq!(morph(DVec2::new(0., edge * side)), 1.);
                assert_eq!(morph(DVec2::new(16.0 * side + shift, 16.)), 0.);
            }
        }
        let mut prev = 0.;
        for i in 0..=300 {
            let t = morph(DVec2::new(i as f64 * 0.1, 0.));
            assert!(t >= prev && t - prev < 0.014);
            prev = t;
        }
    }

    #[test]
    fn every_interior_edge_is_shared_even_after_a_diagonal_shift() {
        use std::collections::HashMap;
        let mut p = sites::orbit(2, sites::CORSICA);
        p.altitude = 94.;
        let first = Chart::at(p, None);
        p.advance(DVec3::new(11.22, 0., -17.42));
        let mut grid = Batch::default();
        build(
            &mut grid,
            Chart::at(p, Some(first)),
            p.radius(),
            |g, _, q| {
                g.positions.push([q.x, q.x * 0.31 - q.y * 0.13, q.y]);
            },
        );
        let mut edges = HashMap::new();
        for &[a, b, c] in grid.idx.as_chunks::<3>().0 {
            let [x, y, z] = [a, b, c].map(|i| Vec3::from_array(grid.positions[i as usize]));
            assert!((y - x).cross(z - x).y > 0.);
            for (u, v) in [(a, b), (b, c), (c, a)] {
                *edges.entry((u.min(v), u.max(v))).or_insert(0) += 1;
            }
        }
        assert!(grid.positions.len() < 56_000);
        assert!(edges.values().all(|&n| n == 1 || n == 2));
        assert_eq!(
            edges.values().filter(|&&n| n == 1).count(),
            (4 * SIDE) as usize
        );
        // A support ray traverses each fine/coarse seam twice.
        for i in -1200..=1200 {
            let q = Vec2::new(i as f32 * 1.17, i as f32 * 0.473);
            let h = contact(&grid, q).expect("no gap in the ground");
            assert!((h - (q.x * 0.31 - q.y * 0.13)).abs() < 0.001);
        }
    }

    #[test]
    fn changing_the_eye_preserves_shared_samples_and_uv_phase() {
        let mut p = sites::orbit(2, sites::CORSICA);
        p.altitude = height(2, p.up) + 8.;
        let a = Chart::at(p, None);
        let mut first = Batch::default();
        let mut fixed = Vec::new();
        build(&mut first, a, p.radius(), |g, n, q| {
            fixed.push(n);
            g.positions.push([q.x, 0., q.y]);
        });
        p.advance(DVec3::new(11.1, 0., -3.21));
        let b = Chart::at(p, Some(a));
        let mut second = Batch::default();
        let mut shared = 0;
        build(&mut second, b, p.radius(), |g, n, q| {
            let v = q + b.phase;
            if v.abs().max_element() < 8. {
                let k = (v / (STEP as f32)).round().as_ivec2() + IVec2::splat(HALF);
                let i = key(k.x, k.y);
                assert!((Vec3::from_array(first.positions[i]).xz() - v).length() < 0.00001);
                assert_eq!(fixed[i], n);
                shared += 1;
            }
            g.positions.push([q.x, 0., q.y]);
        });
        assert!(shared > 500);
    }

    #[test]
    fn an_autoland_then_walking_through_the_cabin_keeps_one_mesh() {
        let mut from = sites::orbit(2, sites::CORSICA);
        from.altitude = 168_000.;
        let apron = Some(Landing::at(from));
        let first = Plan::new(from, apron, None);
        for i in 1..=720 {
            let p = handling::descend(from, i as f64 / 720.);
            assert!(!first.needs(Plan::new(p, Some(Landing::at(p)), Some(first))));
        }
        let mut p = handling::descend(from, 1.);
        for delta in [
            (-2., -19.),
            (2., 7.),
            (-6., 15.),
            (6., 10.),
            (0., -25.),
            (17., 0.),
        ] {
            p.advance(DVec3::new(delta.0, 0., delta.1));
            assert!(!first.needs(Plan::new(p, apron, Some(first))));
        }
        p.advance(DVec3::new(50., 0., 0.));
        assert!(first.needs(Plan::new(p, apron, Some(first))));
    }

    #[test]
    fn slow_flight_and_hover_do_not_churn_at_detail_boundaries() {
        let mut p = sites::orbit(2, sites::CORSICA);
        for altitude in [height(2, p.up) + 1499., 17_999.] {
            p.altitude = altitude;
            let active = Plan::new(p, None, None);
            for i in 0..180 {
                p.altitude = altitude + 10. * (i as f64).sin();
                assert!(!active.needs(Plan::new(p, None, Some(active))));
            }
        }
        p.altitude = height(2, p.up) + 20.;
        let mut active = Plan::new(p, None, None);
        let mut swaps = 0;
        for _ in 0..600 {
            p.advance(DVec3::new(0.05, 0., 0.));
            let next = Plan::new(p, None, Some(active));
            if active.needs(next) {
                active = next;
                swaps += 1;
            }
        }
        assert!((1..=3).contains(&swaps));
    }
}
