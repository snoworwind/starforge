//! Worley erosion for the thin cloud layer. The texture needs just two (four
//! in the second octave) vertical cells. Cache those slices plus a one-cell
//! border instead of re-hashing 54 neighbours for every density sample.
use super::hash01;
use bevy::prelude::Vec3;

struct Layer {
    stride: usize,
    plane: usize,
    frequency: Vec3,
    points: Vec<Vec3>,
}

impl Layer {
    fn new(period: i32, height: i32, seed: u32) -> Self {
        let stride = (period + 2) as usize;
        let plane = stride * (height + 2) as usize;
        let mut points = Vec::with_capacity(plane * stride);
        for z in -1..=period {
            for y in -1..=height {
                for x in -1..=period {
                    // Wrap only the point identity. The border copies live
                    // in the adjacent cell so distance is continuous at seams.
                    let jitter = |channel| {
                        hash01(
                            x.rem_euclid(period),
                            y.rem_euclid(period),
                            z.rem_euclid(period),
                            seed,
                            channel,
                        )
                    };
                    points.push(Vec3::new(
                        x as f32 + jitter(0),
                        y as f32 + jitter(1),
                        z as f32 + jitter(2),
                    ));
                }
            }
        }
        Self {
            stride,
            plane,
            frequency: Vec3::new(period as f32, height as f32, period as f32),
            points,
        }
    }

    #[inline]
    fn sample(&self, uvw: Vec3) -> f32 {
        // Caller uses half-open normalized coordinates, exactly like a
        // repeating sampler. Border shifts local cell (-1,-1,-1) to index 0.
        let p = uvw * self.frequency;
        let start = p.z as usize * self.plane + p.y as usize * self.stride + p.x as usize;
        let mut distance = f32::MAX;
        for dz in 0..3 {
            for dy in 0..3 {
                let row = start + dz * self.plane + dy * self.stride;
                let neighbors = &self.points[row..row + 3];
                distance = distance
                    .min(p.distance_squared(neighbors[0]))
                    .min(p.distance_squared(neighbors[1]))
                    .min(p.distance_squared(neighbors[2]));
            }
        }
        1.0 - (distance.sqrt() / 1.732_050_8).clamp(0.0, 1.0)
    }
}

pub(super) struct CloudErosion {
    coarse: Layer,
    fine: Layer,
}

impl CloudErosion {
    pub(super) fn new(seed: u32) -> Self {
        Self {
            coarse: Layer::new(44, 2, seed),
            fine: Layer::new(88, 4, seed ^ 1301),
        }
    }

    /// UVW coordinates in [0, 1]. Horizontal edges repeat. Include the
    /// vertical endpoint by approaching it from within the final slice.
    #[inline]
    pub(super) fn sample(&self, uvw: Vec3) -> f32 {
        let p = Vec3::new(
            if uvw.x == 1.0 { 0.0 } else { uvw.x },
            uvw.y.min(1.0 - f32::EPSILON),
            if uvw.z == 1.0 { 0.0 } else { uvw.z },
        );
        (self.coarse.sample(p) * 2.0 + self.fine.sample(p)) / 3.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_matches_direct_neighborhoods_at_corners_and_inside() {
        // Independent reference with explicit toroidal distance on each axis.
        for (period, height, seed) in [(44, 2, 537), (88, 4, 973)] {
            let layer = Layer::new(period, height, seed);
            for u in [0.0, 0.317, 0.999] {
                for v in [0.0, 0.647, 0.999] {
                    for w in [0.0, 0.92, 0.999] {
                        let uvw = Vec3::new(u, v, w);
                        let p = uvw * layer.frequency;
                        let mut d2 = f32::MAX;
                        for dz in -1..=1 {
                            for dy in -1..=1 {
                                for dx in -1..=1 {
                                    let x = (p.x as i32 + dx).rem_euclid(period);
                                    let y = (p.y as i32 + dy).rem_euclid(period);
                                    let z = (p.z as i32 + dz).rem_euclid(period);
                                    let delta = Vec3::new(
                                        x as f32 + hash01(x, y, z, seed, 0),
                                        y as f32 + hash01(x, y, z, seed, 1),
                                        z as f32 + hash01(x, y, z, seed, 2),
                                    ) - p;
                                    let d = delta.abs();
                                    d2 = d2.min(
                                        d.min(Vec3::splat(period as f32) - d).length_squared(),
                                    );
                                }
                            }
                        }
                        let reference = 1.0 - d2.sqrt() / 3.0f32.sqrt();
                        assert!((layer.sample(uvw) - reference).abs() < 1e-5);
                    }
                }
            }
        }
    }
}
