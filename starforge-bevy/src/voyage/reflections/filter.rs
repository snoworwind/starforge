//! The GGX lobe, cubemap handedness and texel layout do not change with
//! the observer. Resolve their coordinates once per voyage on a worker.
//! Only light values, including the one-texel border, change on each bake.
use super::*;

pub(super) const DIFFUSE: usize = 8;
pub(super) const LAST: usize = 3;

pub(super) struct Filters {
    pub diffuse: Filter,
    pub glossy: Vec<Filter>,
}

impl Filters {
    pub fn new() -> Self {
        let glossy = (1..LEVELS)
            .map(|level| {
                let taps = (16 + 8 * level).min(48);
                let roughness = level as f32 / (LEVELS - 1) as f32;
                Filter::new(
                    SIZE >> (level - 1).min(LAST),
                    SIZE >> level,
                    &kernel(roughness, taps),
                )
            })
            .collect();
        Self {
            diffuse: Filter::new(SIZE >> LAST, DIFFUSE, &kernel(1., 48)),
            glossy,
        }
    }
}

/// Bilinear lookups need the adjacent face along cube edges. Repeat the
/// neighbouring texel in the correct rotation instead of clamping each face.
pub(super) fn bordered(src: &[Vec3], size: usize) -> Vec<Vec3> {
    let pitch = size + 2;
    let mut out = Vec::with_capacity(6 * pitch * pitch);
    for face in 0..6 {
        let edge = |x: usize, y: usize| {
            let axis = |q: usize| (q as f32 - 0.5) * (2. / size as f32) - 1.;
            let (neighbor, u, v) = face_uv(direction(face, axis(x), axis(y)));
            let texel = |t: f32| (((t + 1.) * 0.5 * size as f32) as usize).min(size - 1);
            src[(neighbor * size + texel(v)) * size + texel(u)]
        };
        out.extend((0..pitch).map(|x| edge(x, 0)));
        for y in 0..size {
            let first = (face * size + y) * size;
            out.push(edge(0, y + 1));
            out.extend_from_slice(&src[first..first + size]);
            out.push(edge(pitch - 1, y + 1));
        }
        out.extend((0..pitch).map(|x| edge(x, pitch - 1)));
    }
    out
}

// The largest input is 6 × 130 × 130. Its address and two 7-bit
// sub-texel fractions fit in four bytes instead of storing a float3 ray.
const _: () = assert!(6 * (SIZE + 2) * (SIZE + 2) < (1 << 18));
struct Tap(u32);

impl Tap {
    fn new(d: Vec3, size: usize) -> Self {
        let (face, u, v) = face_uv(d);
        let axis = |t: f32| (t + 1.) * (size as f32 * 0.5) + 0.5;
        // At a seam the two adjacent texel centres are at (1,h,t)
        // and (h,1,t), h=1-1/size. Their mean shortens the first two
        // axes. Shorten t accordingly so a polished edge doesn't bend.
        let boundary = 1. - 1. / size as f32;
        let along = |t: f32, normal: f32| {
            let half = 0.5 * (normal.abs() - boundary).max(0.);
            axis(t * (1. - half * ((1. - t.abs()) * size as f32).clamp(0., 1.)))
        };
        let (x, y) = (along(u, v), along(v, u));
        let pitch = size + 2;
        let start = (face * pitch + y as usize) * pitch + x as usize;
        let fraction = |x: f32| (x.fract() * 127.).round() as u32;
        Self((start as u32) << 14 | fraction(y) << 7 | fraction(x))
    }

    fn read(&self, data: &[Vec3], pitch: usize) -> Vec3 {
        let start = (self.0 >> 14) as usize;
        let tx = (self.0 & 127) as f32 / 127.;
        let ty = ((self.0 >> 7) & 127) as f32 / 127.;
        let row = |i: usize| data[i].lerp(data[i + 1], tx);
        row(start).lerp(row(start + pitch), ty)
    }
}

pub(super) fn sample(data: &[Vec3], ray: Vec3, size: usize) -> Vec3 {
    Tap::new(ray, size).read(data, size + 2)
}

pub(super) struct Filter {
    pitch: usize,
    weights: Vec<f32>,
    taps: Vec<Tap>,
}

impl Filter {
    fn new(source: usize, target: usize, kernel: &[Vec4]) -> Self {
        let mut taps = Vec::with_capacity(6 * target * target * kernel.len());
        for n in (0..6).flat_map(|face| directions(target, face)) {
            let (s, t) = n.any_orthonormal_pair();
            for v in kernel {
                taps.push(Tap::new(s * v.x + t * v.y + n * v.z, source));
            }
        }
        Self {
            pitch: source + 2,
            weights: kernel.iter().map(|s| s.w).collect(),
            taps,
        }
    }

    pub fn face<'a>(&'a self, data: &'a [Vec3], face: usize) -> impl Iterator<Item = Vec3> + 'a {
        let stride = self.taps.len() / 6;
        self.taps[face * stride..(face + 1) * stride]
            .chunks_exact(self.weights.len())
            .map(|group| {
                let mut rgb = Vec3::ZERO;
                for (tap, weight) in group.iter().zip(&self.weights) {
                    rgb += tap.read(data, self.pitch) * *weight;
                }
                rgb
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_same_direction_has_one_colour_across_all_twelve_edges() {
        let size = 32;
        let field: Vec<_> = (0..6).flat_map(|f| directions(size, f)).collect();
        let data = bordered(&field, size);
        for normal in [Vec3::X, Vec3::Y, Vec3::Z] {
            let side = normal.yzx();
            for a in [-1., 1.] {
                for b in [-1., 1.] {
                    for t in -8..=8 {
                        let d = normal * a + side * b + normal.zxy() * (t as f32 / 9.);
                        let read = |v| Tap::new(v, size).read(&data, size + 2);
                        let first = read(d + normal * a * 1e-6);
                        let second = read(d + side * b * 1e-6);
                        assert!(first.distance(second) < 0.001);
                        assert!(first.distance(d.normalize()) < 0.002);
                    }
                }
            }
        }
    }
}
