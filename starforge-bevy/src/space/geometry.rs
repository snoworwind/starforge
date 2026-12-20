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
        let normal = (points[1] - points[0])
            .cross(points[2] - points[0])
            .normalize();
        let color = Color::srgb_u8((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
            .to_linear()
            .to_f32_array();
        let first = self.vertices.len() as u32;
        for point in points {
            self.vertices.push(point.to_array());
            self.normals.push(normal.to_array());
            self.colors.push(color);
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
