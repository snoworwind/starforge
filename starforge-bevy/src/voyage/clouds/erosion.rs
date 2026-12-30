//! Tileable Earth cumulus interiors. This lives in G of the shared 3D
//! texture; R remains the large-scale orbital and planetary field.
use super::SIDE;

pub(super) fn cells() -> Vec<f32> {
    let mut combined = vec![0.; SIDE.pow(3)];
    let mut air = vec![1.; SIDE.pow(3)];
    let mut state = 0x4f5a_e5bdu32;
    let mut sample = || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        (state >> 8) as f32 * (1. / 16_777_216.)
    };
    // Overlapping soft particles, distributed without preferred axes.
    // Accumulating transmittance makes a smooth union rather than seams
    // where two cells are equidistant. Splat into wrapped rows; visiting
    // all nearby particles for every voxel would be much more expensive.
    for (frequency, weight) in [(7usize, 0.49), (15, 0.34), (27, 0.17)] {
        air.fill(1.);
        let pitch = SIDE as f32 / frequency as f32;
        for _ in 0..frequency.pow(3) {
            let [x, y, z] = std::array::from_fn(|_| sample() * SIDE as f32);
            let radius = pitch * (0.726 + 0.43 * sample());
            let strength = 0.64 + 0.36 * sample();
            let r2 = radius * radius;
            let wrap = |v: i32| v as usize & (SIDE - 1);
            let bounds = |p: f32, r: f32| (p - r).ceil() as i32..=(p + r).floor() as i32;
            for k in bounds(z, radius) {
                let dz = k as f32 - z;
                let y2 = (r2 - dz * dz).max(0.);
                for j in bounds(y, y2.sqrt()) {
                    let dy = j as f32 - y;
                    let x2 = (y2 - dy * dy).max(0.);
                    let row = (wrap(k) * SIDE + wrap(j)) * SIDE;
                    for i in bounds(x, x2.sqrt()) {
                        let dx = i as f32 - x;
                        let q = (x2 - dx * dx) / r2;
                        air[row + wrap(i)] *= 1. - strength * q * q;
                    }
                }
            }
        }
        for (value, fraction) in combined.iter_mut().zip(&air) {
            *value += weight * (1. - fraction);
        }
    }
    combined
}
