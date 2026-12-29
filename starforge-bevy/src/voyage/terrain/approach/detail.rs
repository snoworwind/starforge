//! Quarter-metre relief near the swept volume. The parent lattice is
//! shared by all hull and gear tests. Only cells in the near band need
//! extra samples. Keep the high-resolution posts immutable so repeatedly
//! bisecting a turn cannot change a previously surveyed surface.
use super::*;
use std::sync::OnceLock;

const N: usize = 4;
const SIDE: usize = N + 1;
// Separate rock faces have their own triangle index. This allowance is
// for unresolved relief in the continuous soil model, not for boulders.
pub(super) const BAND: f32 = 1.25;
type Cells = [OnceLock<Relief>; DETAIL * DETAIL];

#[derive(Default)]
pub(super) struct Detail(OnceLock<Box<Cells>>);

struct Relief {
    samples: [f32; SIDE * SIDE],
    high: f32,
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
        let step = SPACING / DETAIL as f32;
        let top = cast.lo.y;
        for v in 0..DETAIL {
            for u in 0..DETAIL {
                let base = corner + Vec2::new(u as f32, v as f32) * step;
                if base.x > cast.hi.x
                    || base.y > cast.hi.z
                    || base.x + step < cast.lo.x
                    || base.y + step < cast.lo.z
                {
                    continue;
                }
                let k = u + v * WIDTH;
                let heights = [k, k + 1, k + WIDTH, k + WIDTH + 1].map(|i| self.height[i]);
                if heights.iter().all(|&h| h + BAND < top) {
                    continue;
                }
                let cells = self
                    .detail
                    .0
                    .get_or_init(|| Box::new(std::array::from_fn(|_| OnceLock::new())));
                let fine = cells[u + DETAIL * v].get_or_init(|| {
                    let samples = std::array::from_fn(|i| {
                        let (x, z) = (i % SIDE, i / SIDE);
                        if x % N == 0 && z % N == 0 {
                            heights[x / N + 2 * (z / N)]
                        } else {
                            let q = base + Vec2::new(x as f32, z as f32) * (step / N as f32);
                            (surface.sampler)(q.x, q.y)
                        }
                    });
                    let high = samples.iter().copied().fold(f32::NEG_INFINITY, f32::max);
                    Relief { samples, high }
                });
                if fine.high >= top && fine.crosses(base, step / N as f32, cast) {
                    return true;
                }
            }
        }
        false
    }
}

impl Relief {
    fn crosses(&self, base: Vec2, pitch: f32, cast: &Cast) -> bool {
        let up = Some(cast.inv * Vec3::Y);
        let vertex = |i: usize| {
            let x = base.x + (i % SIDE) as f32 * pitch;
            let z = base.y + (i / SIDE) as f32 * pitch;
            cast.inv * (Vec3::new(x, self.samples[i], z) - cast.start)
        };
        for v in 0..N {
            for u in 0..N {
                let k = u + v * SIDE;
                let corners = [k, k + 1, k + SIDE, k + SIDE + 1];
                if corners.iter().all(|&i| self.samples[i] < cast.lo.y) {
                    continue;
                }
                let [a, b, c, d] = corners.map(vertex);
                if sweep([a, c, b], cast.extent, cast.travel, up).is_some()
                    || sweep([c, d, b], cast.extent, cast.travel, up).is_some()
                {
                    return true;
                }
            }
        }
        false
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
        assert_eq!(cost, WIDTH * WIDTH + SIDE * SIDE - 4);
        for _ in 0..16 {
            assert!(test(0.09));
        }
        assert_eq!(count.load(Ordering::Relaxed), cost);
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
