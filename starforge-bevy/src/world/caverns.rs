//! Coherent vertical samples of the cave fields. A column traverses only a
//! handful of noise cells, even in the highest massifs. Keep the two active
//! lattice planes on the worker stack and retain the original X/Y/Z lerp order.
use crate::rng::{hash2, lattice3};

struct Field {
    x: i32,
    z: i32,
    fx: f32,
    fz: f32,
    seed: u32,
    layer: i32,
    lower: [f32; 2],
    upper: [f32; 2],
}

#[inline]
fn smooth(t: f32) -> f32 {
    t * t * (3. - 2. * t)
}

#[inline]
fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

impl Field {
    fn new(x: f32, z: f32, scale: f32, seed: u32) -> Self {
        let (x, z) = (x * scale, z * scale);
        Self {
            x: x.floor() as i32,
            z: z.floor() as i32,
            fx: smooth(x - x.floor()),
            fz: smooth(z - z.floor()),
            seed,
            layer: i32::MIN,
            lower: [0.; 2],
            upper: [0.; 2],
        }
    }

    fn plane(&self, y: i32) -> [f32; 2] {
        [self.z, self.z + 1].map(|z| {
            lerp(
                lattice3(self.x, y, z, 0, self.seed),
                lattice3(self.x + 1, y, z, 0, self.seed),
                self.fx,
            )
        })
    }

    #[inline]
    fn sample(&mut self, y: f32) -> f32 {
        let layer = y.floor() as i32;
        if layer != self.layer {
            // A second tunnel band is evaluated sparsely, and tall cliffs
            // skip the middle of the column. Handle jumps in either direction.
            self.lower = if layer == self.layer + 1 {
                self.upper
            } else {
                self.plane(layer)
            };
            self.upper = self.plane(layer + 1);
            self.layer = layer;
        }
        let fy = smooth(y - y.floor());
        lerp(
            lerp(self.lower[0], self.upper[0], fy),
            lerp(self.lower[1], self.upper[1], fy),
            self.fz,
        )
    }
}

enum Shape {
    Network {
        fields: [Field; 2],
        vertical: f32,
        width: f32,
        chamber: Option<(Field, f32, f32)>,
    },
    Swamp(Field),
    Geode {
        center: f32,
        remaining: f32,
    },
    Solid,
}

pub(super) struct Column(Shape);

impl Column {
    pub fn new(kind: Option<&str>, x: f32, z: f32, seed: u32) -> Self {
        let field = |scale, salt| Field::new(x, z, scale, seed ^ salt);
        let network = |scale, vertical, width, salt, chamber| Shape::Network {
            fields: [field(scale, salt), field(scale, salt + 1)],
            vertical,
            width,
            chamber,
        };
        Self(match kind {
            Some("lava_tubes") => network(
                0.07,
                0.11,
                0.07,
                0xCAFE11,
                Some((field(0.03, 0xCAFE13), 0.06, 0.88)),
            ),
            Some("ice") => network(0.04, 0.06, 0.055, 0xCAFE21, None),
            Some("swamp_caves") => Shape::Swamp(field(0.05, 0xCAFE31)),
            Some("geodes") => {
                let (gx, gz) = ((x / 26.).floor(), (z / 26.).floor());
                let mut rng = hash2(gx as i32, gz as i32, 0x6E0D, seed);
                if rng.next() > 0.55 {
                    Shape::Solid
                } else {
                    let center = 18. + rng.next() * 26.;
                    let radius = 3. + rng.next() * 4.;
                    let dx = x - (gx * 26. + 13.);
                    let dz = z - (gz * 26. + 13.);
                    Shape::Geode {
                        center,
                        remaining: radius * radius - dx * dx - dz * dz,
                    }
                }
            }
            _ => network(
                0.045,
                0.075,
                0.05,
                0xCAFE01,
                Some((field(0.024, 0xCAFE03), 0.045, 0.855)),
            ),
        })
    }

    #[inline]
    pub fn contains(&mut self, y: f32) -> bool {
        match &mut self.0 {
            Shape::Network {
                fields,
                vertical,
                width,
                chamber,
            } => {
                let t = y * *vertical;
                ((fields[0].sample(t) - 0.5).abs() < *width
                    && (fields[1].sample(t) - 0.5).abs() < *width)
                    || chamber
                        .as_mut()
                        .is_some_and(|(f, k, threshold)| f.sample(y * *k) > *threshold)
            }
            Shape::Swamp(f) => f.sample(y * 0.09) > 0.8,
            Shape::Geode { center, remaining } => (y - *center).powi(2) < *remaining,
            Shape::Solid => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cached_planes_match_scalar_field_even_across_skipped_layers() {
        for x in [-65123., -16., -1., 0., 512., 44997.] {
            for z in [-173., 0., 7., 1991.] {
                for k in [0.024, 0.03, 0.04, 0.045, 0.05, 0.07] {
                    let mut field = Field::new(x, z, k, 11 ^ 0xCAFE02);
                    for i in (0..72).chain(200..216).chain((0..500).rev().step_by(11)) {
                        let y = i as f32 * 0.075;
                        let reference = crate::rng::vnoise3(x * k, y, z * k, 0xCAFE02, 11);
                        assert_eq!(field.sample(y).to_bits(), reference.to_bits());
                    }
                }
            }
        }
    }
}
