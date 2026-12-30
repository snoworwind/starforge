//! Eighth-metre relief near the swept volume. The parent lattice is
//! shared by all hull and gear tests. Only cells in the near band need
//! extra samples. Keep the high-resolution posts immutable so repeatedly
//! bisecting a turn cannot change a previously surveyed surface.
use super::*;
use std::sync::OnceLock;

// Include the midpoints of the old quarter-metre edges. The old corner
// and centre samples survive as the endpoints of the diagonals.
const N: usize = 8;
const ROUNDING: f32 = 0.00005;
const SIDE: usize = DETAIL * N + 1;
const PITCH: f32 = SPACING / (SIDE - 1) as f32;
// Separate rock faces have their own triangle index. This allowance is
// for unresolved relief in the continuous soil model, not for boulders.
pub(super) const BAND: f32 = 1.25;

#[derive(Default)]
pub(super) struct Detail(OnceLock<Box<Relief>>);

// Neighbouring metre cells use exactly the same boundary samples.
// Keep one lazy 33 x 33 lattice for the whole four-metre tile.
struct Relief {
    samples: [OnceLock<f32>; SIDE * SIDE],
    high: [OnceLock<f32>; DETAIL * DETAIL],
}

impl Default for Relief {
    fn default() -> Self {
        Self {
            samples: [const { OnceLock::new() }; SIDE * SIDE],
            high: [const { OnceLock::new() }; DETAIL * DETAIL],
        }
    }
}

pub(super) struct Cast {
    pub start: Vec3,
    pub inv: Quat,
    pub travel: Vec3,
    pub extent: Vec3,
    pub lo: Vec3,
    pub hi: Vec3,
}

impl Tile {
    pub(super) fn under(&self, surface: &Patch, corner: Vec2, cast: &Cast) -> bool {
        // Clip the integer ranges once. Narrow struts often sweep
        // only a few facets at a corner of a tile.
        let index = |q: Vec2| {
            ((q - corner) / PITCH)
                .floor()
                .clamp(Vec2::ZERO, Vec2::splat((SIDE - 2) as f32))
                .as_uvec2()
        };
        let first = index(cast.lo.xz() - Vec2::splat(ROUNDING));
        let last = index(cast.hi.xz() + Vec2::splat(ROUNDING));
        let top = cast.lo.y - ROUNDING;
        for v in first.y as usize / N..=last.y as usize / N {
            for u in first.x as usize / N..=last.x as usize / N {
                let k = u + v * WIDTH;
                if [k, k + 1, k + WIDTH, k + WIDTH + 1]
                    .into_iter()
                    .all(|i| self.height[i] + BAND < top)
                {
                    continue;
                }
                let fine = self.detail.0.get_or_init(Box::default);
                let high = &fine.high[u + v * DETAIL];
                if high.get().is_some_and(|&h| h < top) {
                    continue;
                }
                let base = UVec2::new(u as u32, v as u32) * N as u32;
                let start = first.max(base);
                let end = last.min(base + UVec2::splat((N - 1) as u32));
                let Some(peak) = fine.clear_peak(surface, self, corner, start, end, cast) else {
                    return true;
                };
                // A partial pass cannot bound unsurveyed ridges.
                if end - start == UVec2::splat((N - 1) as u32) {
                    let _ = high.set(peak);
                }
            }
        }
        false
    }
}

impl Relief {
    // Return the surveyed maximum only if no facet intersects.
    fn clear_peak(
        &self,
        surface: &Patch,
        tile: &Tile,
        corner: Vec2,
        first: UVec2,
        last: UVec2,
        cast: &Cast,
    ) -> Option<f32> {
        let up = Some(cast.inv * Vec3::Y);
        let post = |i: usize| {
            let (x, z) = (i % SIDE, i / SIDE);
            let q = corner + Vec2::new(x as f32, z as f32) * PITCH;
            let h = *self.samples[i].get_or_init(|| {
                if x % N == 0 && z % N == 0 {
                    tile.height[x / N + WIDTH * (z / N)]
                } else {
                    (surface.sampler)(q.x, q.y)
                }
            });
            Vec3::new(q.x, h, q.y)
        };
        let mut high = f32::NEG_INFINITY;
        let extent = cast.extent + Vec3::splat(ROUNDING);
        for v in first.y as usize..=last.y as usize {
            let k = first.x as usize + v * SIDE;
            let mut left = [post(k), post(k + SIDE)];
            for u in first.x as usize..=last.x as usize {
                let k = u + v * SIDE + 1;
                let [a, c] = left;
                let [b, d] = [post(k), post(k + SIDE)];
                left = [b, d];
                let peak = a.y.max(b.y).max(c.y.max(d.y));
                high = high.max(peak);
                if peak < cast.lo.y - ROUNDING {
                    continue;
                }
                let [a, b, c, d] = [a, b, c, d].map(|p| cast.inv * (p - cast.start));
                // Both triangles share the old corner-to-centre diagonal.
                // This choice depends only on the lattice, even on a reverse cast.
                let faces = if (u + v) % 2 == 0 {
                    [[a, c, d], [d, b, a]]
                } else {
                    [[a, c, b], [b, c, d]]
                };
                if faces
                    .into_iter()
                    .any(|face| sweep(face, extent, cast.travel, up).is_some())
                {
                    return None;
                }
            }
        }
        Some(high)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pillars_between_posts_stop_both_vertical_and_oblique_motion() {
        let mut checked = 0;
        for ix in -4..=4 {
            for iz in -4..=4 {
                let peak = Vec2::new(ix as f32 * 0.25, iz as f32 * 0.25);
                let p = Patch::build(move |x, z| if Vec2::new(x, z) == peak { 0.80 } else { 0. });
                let col = Column {
                    center: Vec3::ZERO,
                    half: Vec3::new(0.04, 0.06, 0.08),
                };
                let top = Vec3::new(peak.x, 0.70, peak.y);
                let d = Vec3::new(1.1, 0.08, -0.52);
                for tilt in [
                    Quat::IDENTITY,
                    Quat::from_euler(EulerRot::YXZ, 0.2, -0.18, 0.22),
                ] {
                    let crosses = |start, travel| p.intersects(col, tilt, start, travel, 0.);
                    assert!(crosses(top + Vec3::Y * 50., Vec3::NEG_Y * 50.));
                    assert!(!crosses(top - d, Vec3::ZERO));
                    assert!(!crosses(top + d, Vec3::ZERO));
                    assert!(crosses(top - d, d * 2.));
                    assert!(crosses(top + d, -d * 2.));
                    assert!(!crosses(top - d + Vec3::Y * 0.35, d * 2.));
                    checked += 1;
                }
            }
        }
        assert_eq!(checked, 162);
    }

    #[test]
    fn a_ridge_between_quarter_metre_posts_stops_a_sweeping_leg() {
        for i in -8..=8 {
            let x = i as f32 * 0.25 + 0.125;
            let peak = Vec2::new(x, -0.125);
            let patch =
                Patch::build(move |u, v| (0.34 - Vec2::new(u, v).distance(peak) * 2.5).max(0.));
            let col = Column {
                center: Vec3::ZERO,
                half: Vec3::splat(0.024),
            };
            let tilt = Quat::from_rotation_z(0.23);
            let spot = Vec3::new(peak.x, 0.31, peak.y);
            let d = Vec3::new(0.65, 0.055, -0.17);
            for v in [d, -d] {
                assert!(!patch.intersects(col, tilt, spot - v, Vec3::ZERO, 0.));
                assert!(patch.intersects(col, tilt, spot - v, v * 2., 0.));
                assert!(!patch.intersects(col, tilt, spot - v + Vec3::Y * 0.2, v * 2., 0.));
            }
        }
    }

    #[test]
    fn edge_peaks_survive_tile_seams_and_oblique_sweeps_in_either_direction() {
        for seam in [-4., 0., 4.] {
            for peak in [Vec2::new(seam, 0.125), Vec2::new(0.125, seam)] {
                // Both end posts and both old quarter-cell centres see zero.
                let patch =
                    Patch::build(move |x, z| (0.29 - 2.4 * Vec2::new(x, z).distance(peak)).max(0.));
                let col = Column {
                    center: Vec3::ZERO,
                    half: Vec3::splat(0.02),
                };
                let at = Vec3::new(peak.x, 0.28, peak.y);
                let rotation = Quat::from_euler(EulerRot::YXZ, 0.62, 0.31, -0.16);
                let d = Vec3::new(2.3, -0.04, -1.7);
                for step in [d, -d] {
                    assert!(!patch.intersects(col, rotation, at - step, Vec3::ZERO, 0.));
                    assert!(patch.intersects(col, rotation, at - step, step * 2., 0.));
                    assert!(!patch.intersects(
                        col,
                        rotation,
                        at - step + Vec3::Y * 0.14,
                        step * 2.,
                        0.
                    ));
                }
            }
        }
    }

    #[test]
    fn refinement_is_local_and_repeated_sweeps_do_not_resample() {
        use std::sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        };
        let count = Arc::new(AtomicUsize::new(0));
        let counter = count.clone();
        let patch = Patch::build(move |_, _| {
            counter.fetch_add(1, Ordering::Relaxed);
            0.
        });
        let col = Column {
            center: Vec3::new(0.5, 0., 0.5),
            half: Vec3::splat(0.1),
        };
        let test = |y| patch.crosses(col, Quat::IDENTITY, 5., y, 0.);
        assert!(!test(2.));
        assert_eq!(count.load(Ordering::Relaxed), WIDTH * WIDTH);
        assert!(!test(0.3));
        let cost = count.load(Ordering::Relaxed);
        assert_eq!(cost, WIDTH * WIDTH + 9);
        for _ in 0..16 {
            assert!(test(0.09));
        }
        assert_eq!(count.load(Ordering::Relaxed), cost);

        // Adjacent metre cells share the three posts along x=1.
        let seam = Column {
            center: col.center + Vec3::X * 0.5,
            ..col
        };
        assert!(!patch.crosses(seam, Quat::IDENTITY, 5., 0.3, 0.));
        assert_eq!(count.load(Ordering::Relaxed), cost + 9);
    }

    #[test]
    fn a_long_graze_on_an_inclined_plane_has_the_same_result_in_reverse() {
        let normal = Vec3::new(-0.24, 1., 0.018);
        let patch = Patch::corridor(216., move |x, z| -(normal.x * x + normal.z * z));
        let col = Column {
            center: Vec3::ZERO,
            half: Vec3::new(0.06, 0.12, 0.03),
        };
        let delta = Vec3::new(0., -normal.z * 216., 216.);
        for i in 0..6 {
            let rotation = Quat::from_euler(EulerRot::YXZ, i as f32 * 0.73, 0.17, -0.22);
            let support = (rotation.inverse() * normal).abs().dot(col.half);
            for (gap, hit) in [(0.0002, false), (0., true), (-0.0002, true)] {
                let a = Vec3::Y * (support + gap);
                for (start, motion) in [(a, delta), (a + delta, -delta)] {
                    assert_eq!(
                        patch.intersects(col, rotation, start, motion, 0.),
                        hit,
                        "i={i} gap={gap} motion={motion}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_partial_survey_cannot_hide_a_crest_at_the_far_corner() {
        let patch = Patch::build(|x, z| if x == 0.875 && z == 0.875 { 0.52 } else { 0. });
        let test = |p| {
            patch.crosses(
                Column {
                    center: Vec3::new(p, 0., p),
                    half: Vec3::splat(0.05),
                },
                Quat::IDENTITY,
                5.,
                0.4,
                0.,
            )
        };
        assert!(!test(0.125));
        assert!(test(0.875));
        assert!(!test(0.125));
    }

    #[test]
    fn refinement_does_not_bridge_a_gap_in_a_rock_shelf() {
        // A one-metre interpolation of the end points forms a false
        // bridge across this 50 cm notch. Test both sides of the seam.
        for x in [-4., 0., 4.] {
            let patch = Patch::build(move |u, _| if (u - x - 0.5).abs() <= 0.25 { 0. } else { 1. });
            let col = Column {
                center: Vec3::new(x + 0.5, 0., 0.),
                half: Vec3::splat(0.12),
            };
            assert!(!patch.crosses(col, Quat::IDENTITY, 3., 0.35, 0.));
            assert!(patch.crosses(col, Quat::IDENTITY, 3., 0.10, 0.));
        }
    }
}
