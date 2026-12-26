//! Faceted hard surfaces, written directly into one indexed buffer per material.
//! Coordinates are in metres. Profiles run in +Z, anticlockwise as seen from aft.

use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;

pub(super) const STEEL: u32 = 0x3a4758;
pub(super) const CARBON: u32 = 0x172433;
pub(super) const CERAMIC: u32 = 0xd9e2e4;
pub(super) const AMBER: u32 = 0xffb347;
pub(super) const CYAN: u32 = 0x35e0e8;

#[derive(Default)]
pub(super) struct Batch {
    vertices: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    colors: Vec<[f32; 4]>,
    indices: Vec<u32>,
}

impl Batch {
    pub fn face(&mut self, points: &[Vec3], rgb: u32) {
        let color = Color::srgb_u8((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
            .to_linear()
            .to_f32_array();
        self.colored_face(points, |_| color);
    }

    /// End colours are already linear HDR. The renderer interpolates the
    /// falloff along the ribbon, without textures or per-frame vertex writes.
    pub fn ribbon(&mut self, points: [Vec3; 4], start: Vec3, end: Vec3) {
        self.colored_face(&points, |i| {
            if i < 2 { start } else { end }.extend(1.).to_array()
        });
    }

    fn colored_face(&mut self, points: &[Vec3], color: impl Fn(usize) -> [f32; 4]) {
        let normal = (points[1] - points[0])
            .cross(points[2] - points[0])
            .normalize();
        let first = self.vertices.len() as u32;
        for (i, point) in points.iter().enumerate() {
            self.vertices.push(point.to_array());
            self.normals.push(normal.to_array());
            self.colors.push(color(i));
        }
        for i in 2..points.len() as u32 {
            self.indices.extend([first, first + i - 1, first + i]);
        }
    }

    fn bridge<const N: usize>(&mut self, a: [Vec3; N], b: [Vec3; N], rgb: u32) {
        for i in 0..N {
            let j = (i + 1) % N;
            self.face(&[a[i], a[j], b[j], b[i]], rgb);
        }
    }

    pub fn block(&mut self, center: Vec3, size: Vec3, rot: Quat, rgb: u32) {
        let layer = |z| {
            [
                Vec3::new(-1., -1., z),
                Vec3::new(1., -1., z),
                Vec3::new(1., 1., z),
                Vec3::new(-1., 1., z),
            ]
            .map(|v| center + rot * (size * v * 0.5))
        };
        let mut a = layer(-1.);
        let b = layer(1.);
        self.bridge(a, b, rgb);
        a.reverse();
        self.face(&a, rgb);
        self.face(&b, rgb);
    }

    /// Join chamfered cross-sections (centre, width, height, paint toward next section).
    pub fn loft(&mut self, rot: Quat, sections: &[(Vec3, f32, f32, u32)]) {
        let mut last = None;
        for &(center, width, height, color) in sections {
            let ring = [
                (-0.68, -1.),
                (0.68, -1.),
                (1., -0.48),
                (1., 0.48),
                (0.68, 1.),
                (-0.68, 1.),
                (-1., 0.48),
                (-1., -0.48),
            ]
            .map(|(x, y)| center + rot * Vec3::new(x * width, y * height, 0.) * 0.5);
            if let Some((previous, previous_color)) = last {
                self.bridge(previous, ring, previous_color);
            } else {
                let mut cap = ring;
                cap.reverse();
                self.face(&cap, color);
            }
            last = Some((ring, color));
        }
        if let Some((ring, color)) = last {
            self.face(&ring, color);
        }
    }

    pub fn drum<const N: usize>(
        &mut self,
        center: Vec3,
        rot: Quat,
        radius: f32,
        length: f32,
        color: u32,
    ) {
        let layer = |z| {
            std::array::from_fn::<_, N, _>(|i| {
                let (s, c) = (std::f32::consts::TAU * i as f32 / N as f32).sin_cos();
                center + rot * Vec3::new(radius * c, radius * s, z * length * 0.5)
            })
        };
        let mut a = layer(-1.);
        let b = layer(1.);
        self.bridge(a, b, color);
        a.reverse();
        self.face(&a, color);
        self.face(&b, color);
    }

    // Bake soft overhead illumination into the static cabin so that terrain
    // shadows and the day/night cycle cannot extinguish its internal lights.
    pub fn finish_interior(mut self) -> Mesh {
        for (([x, y, z], normal), c) in self
            .vertices
            .iter()
            .zip(&self.normals)
            .zip(&mut self.colors)
        {
            if c[0].max(c[1]).max(c[2]) > 0.97 {
                continue;
            }
            // Soft pools from the overhead strips, instrument spill at
            // the bow, green grow light to starboard and warm hatch lights.
            let n = Vec3::from(*normal);
            let overhead = n.dot(Vec3::new(-x.signum() * 0.46, 0.78, 0.21));
            let base = (0.69 + 0.39 * overhead) * (0.95 + 0.16 * y);
            let pool = |dx: f32, dy: f32, dz: f32| 1. / (1. + dx * dx + dy * dy + dz * dz);
            let strip = pool((x.abs() - 1.28) * 2., (y - 0.91) * 1.65, 0.);
            let screen = pool(x * 0.94, (y + 0.24) * 3., (z + 0.86) * 2.);
            let garden = pool((x - 1.64) * 3., (y - 0.52) * 2., (z - 3.) * 1.4);
            let hatch = pool(x.abs() - 1., *y, (z - 5.42) * 2.);
            c[0] *= base + 0.36 * strip + 0.11 * screen + 0.13 * garden + 0.68 * hatch;
            c[1] *= base * 1.06 + 0.61 * strip + 0.55 * screen + 0.93 * garden + 0.33 * hatch;
            c[2] *= base * 1.18 + 0.83 * strip + 0.92 * screen + 0.44 * garden + 0.09 * hatch;
        }
        self.finish()
    }

    pub fn finish(self) -> Mesh {
        let mut mesh = Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::RENDER_WORLD,
        );
        mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, self.vertices);
        mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, self.normals);
        mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, self.colors);
        mesh.insert_indices(Indices::U32(self.indices));
        mesh
    }
}

#[cfg(test)]
pub(super) fn assert_geometry(mesh: &Mesh, limit: Vec3) {
    use bevy::mesh::VertexAttributeValues;
    let Some(VertexAttributeValues::Float32x3(vertices)) = mesh.attribute(Mesh::ATTRIBUTE_POSITION)
    else {
        panic!("missing positions")
    };
    let Some(VertexAttributeValues::Float32x3(normals)) = mesh.attribute(Mesh::ATTRIBUTE_NORMAL)
    else {
        panic!("missing normals")
    };
    assert!(!vertices.is_empty());
    for point in vertices {
        assert!(Vec3::from(*point).abs().cmple(limit).all(), "{point:?}");
    }
    let indices: Vec<_> = mesh.indices().unwrap().iter().collect();
    for face in indices.as_chunks::<3>().0.iter() {
        let [a, b, c] = [face[0], face[1], face[2]].map(|i| Vec3::from(vertices[i]));
        let n = Vec3::from(normals[face[0]]);
        assert!(n.is_normalized());
        assert!((b - a).cross(c - a).dot(n) > 0.);
    }
}
