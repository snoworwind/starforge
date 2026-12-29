//! One continuous sewn jacket. The metre scale starts at the simulated
//! socket, independently of the shorter articulated connector to the pack.
use super::*;
use bevy::{
    asset::RenderAssetUsages,
    image::{ImageAddressMode, ImageSampler},
    mesh::{Indices, PrimitiveTopology, VertexAttributeValues},
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
};

const SIDES: usize = 12;
const STRIDE: usize = SIDES + 1;
pub(super) const LOOP: usize = 16;
pub(super) const PATH: usize = super::super::boarding::CABLE_SEGMENTS + LOOP + 2;
const RADIUS: f32 = super::super::boarding::Boarding::CABLE_RADIUS;
const LONG_SPAN: f32 = 10.;
const RINGS: usize = PATH + 2 * (super::super::boarding::TETHER_LENGTH / LONG_SPAN) as usize;
const VERTICES: usize = STRIDE * RINGS;

#[derive(Clone, Copy)]
pub(super) enum Weave {
    Colour,
    Relief,
    Tracer,
}

pub(super) fn jacket(map: Weave) -> Image {
    // One metre along U, one turn around V. Pair the crossing strands
    // with a shallow relief normal and a reflective tracer in every braid.
    let mut pixels = Vec::with_capacity(512 * 64 * 4);
    for y in 0..64 {
        for x in 0..512 {
            let u = (x as f32 + 0.5) / 512.;
            let v = (y as f32 + 0.5) / 64.;
            let a = 8. * v + 72. * u;
            let b = 8. * v - 72. * u;
            let over = (a.floor() as i32 + b.floor() as i32).rem_euclid(2) == 0;
            let yarn = if over { a } else { b };
            let (crest, slope) = (std::f32::consts::PI * yarn.rem_euclid(1.)).sin_cos();
            let tracer = yarn.floor() as i32 % 8 == 0;
            let tint = match x {
                0..=8 | 25..=32 => Vec3::new(43., 35., 29.),
                9..=24 => Vec3::new(249., 247., 227.),
                _ if tracer => Vec3::new(204., 78., 29.),
                _ => Vec3::new(252., 172., 46.),
            };
            let dye = match map {
                Weave::Colour => tint * (0.73 + 0.32 * crest),
                Weave::Tracer => tint * if tracer || x <= 32 { 1. } else { 0.43 },
                Weave::Relief => {
                    let slope = if x <= 32 { slope * 0.15 } else { slope };
                    let normal =
                        Vec3::new(if over { -0.28 } else { 0.28 } * slope, -0.31 * slope, 1.);
                    (normal.normalize() + Vec3::ONE) * 127.5
                }
            };
            pixels.extend(dye.to_array().map(|c| c as u8));
            pixels.push(255);
        }
    }
    let linear = matches!(map, Weave::Relief);
    let mut image = Image::new(
        Extent3d {
            width: 512,
            height: 64,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        pixels,
        if linear {
            TextureFormat::Rgba8Unorm
        } else {
            TextureFormat::Rgba8UnormSrgb
        },
        RenderAssetUsages::RENDER_WORLD,
    );
    image.sampler = ImageSampler::linear();
    image.sampler.get_or_init_descriptor().address_mode_v = ImageAddressMode::Repeat;
    super::super::planets::mips(image, !linear, true)
}

// Radius of one pixel at unit camera depth, in ship coordinates.
#[derive(Clone, Copy)]
pub(super) struct View {
    pub eye: Vec3,
    pub forward: Vec3,
    pub pixel: f32,
}

impl View {
    fn depth(self, point: Vec3) -> f32 {
        self.forward.dot(point - self.eye)
    }

    fn radius(self, depth: f32) -> f32 {
        (depth * self.pixel * 1.15).clamp(RADIUS, 0.09)
    }

    // Two intermediate rings suffice for a long free span. Keep the
    // physical diameter at every contact and all resolved distances.
    fn coverage(self, a: Vec3, b: Vec3) -> Option<[(Vec3, f32); 2]> {
        let span = a.distance(b);
        let za = self.depth(a);
        let zb = self.depth(b);
        if span < LONG_SPAN || self.radius(za.max(zb)) <= RADIUS {
            return None;
        }
        let padding = 0.5 / span;
        let threshold = RADIUS / (1.15 * self.pixel);
        let mut lo = padding;
        let mut hi = 1. - padding;
        if za < threshold {
            lo = lo.max((threshold - za) / (zb - za));
        }
        if zb < threshold {
            hi = hi.min((threshold - za) / (zb - za));
        }
        if lo >= hi {
            return None;
        }
        Some([lo, hi].map(|t| {
            let p = a.lerp(b, t);
            (p, self.radius(self.depth(p)))
        }))
    }
}

pub(super) fn tube() -> Mesh {
    let mut idx = Vec::with_capacity(6 * SIDES * (RINGS - 1));
    for ring in 0..RINGS - 1 {
        for side in 0..SIDES {
            let a = (ring * STRIDE + side) as u16;
            let b = a + STRIDE as u16;
            idx.extend([a, a + 1, b, b, a + 1, b + 1]);
        }
    }
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, vec![[0.; 3]; VERTICES])
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0., 1., 0.]; VERTICES])
    .with_inserted_attribute(Mesh::ATTRIBUTE_TANGENT, vec![[1., 0., 0., 1.]; VERTICES])
    .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, vec![[0.; 2]; VERTICES])
    .with_inserted_indices(Indices::U16(idx))
}

#[derive(PartialEq)]
pub(super) struct Route {
    points: [Vec3; RINGS],
    radius: [f32; RINGS],
    count: usize,
    socket: usize,
}

impl Route {
    pub fn new(path: &[Vec3], view: Option<View>, clear: impl Fn(Vec3, Vec3, f32) -> bool) -> Self {
        debug_assert!((2..PATH).contains(&path.len()));
        let mut result = Self {
            points: [Vec3::ZERO; RINGS],
            radius: [RADIUS; RINGS],
            count: 1,
            socket: 0,
        };
        result.points[0] = path[0];
        let mut budget = (RINGS - PATH) / 2;
        for segment in path.windows(2) {
            let (a, b) = (segment[0], segment[1]);
            if budget > 0
                && let Some(extra) = view.and_then(|v| v.coverage(a, b))
                && clear(a, b, extra[0].1.max(extra[1].1))
            {
                budget -= 1;
                for (point, radius) in extra {
                    result.points[result.count] = point;
                    result.radius[result.count] = radius;
                    result.count += 1;
                }
            }
            result.points[result.count] = b;
            result.count += 1;
        }
        result.socket = result.count - 1;
        result
    }

    pub fn plug(&mut self, tip: Vec3) {
        if self.points[self.socket].distance_squared(tip) > 1e-8 {
            self.points[self.count] = tip;
            self.radius[self.count] = 0.020;
            self.count += 1;
        }
    }

    pub fn write(&self, mesh: &mut Mesh, radial: &mut Vec3, paid_out: f32) {
        let path = &self.points[..self.count];
        let mut lengths = [0.; RINGS];
        for i in (1..=self.socket).rev() {
            lengths[i - 1] = lengths[i] + path[i].distance(path[i - 1]);
        }
        // Elastic extension spaces the stitched marks farther apart.
        // Chest motion belongs to the fitting, not to cable payout.
        let stretch = (paid_out / lengths[0].max(1e-6)).clamp(0., 1.);
        let mut positions = [[0.; 3]; VERTICES];
        let mut normals = [[0.; 3]; VERTICES];
        let mut tangents = [[0.; 4]; VERTICES];
        let mut uv = [[0.; 2]; VERTICES];
        let circle: [(f32, f32); STRIDE] = std::array::from_fn(|j| {
            (std::f32::consts::TAU * (j % SIDES) as f32 / SIDES as f32).sin_cos()
        });
        let mut incoming = (path[1] - path[0]).normalize_or(Vec3::X);
        let mut last = incoming;
        let mut side = *radial;
        for (i, &p) in path.iter().enumerate() {
            let next = path
                .get(i + 1)
                .map_or(incoming, |q| (*q - p).normalize_or(incoming));
            let tangent = if i == self.socket {
                incoming
            } else {
                (incoming + next).normalize_or(next)
            };
            // Parallel transport prevents a quarter-turn seam at a bend.
            let divisor = 1. + last.dot(tangent);
            if i > 0 && divisor > 1e-4 {
                side -= (last + tangent) * (side.dot(tangent) / divisor);
            }
            side = tangent
                .cross(side)
                .cross(tangent)
                .try_normalize()
                .unwrap_or_else(|| tangent.any_orthonormal_vector());
            if i == 0 {
                *radial = side;
            }
            let binormal = tangent.cross(side);
            for (j, &(s, c)) in circle.iter().enumerate() {
                let index = i * STRIDE + j;
                let n = side * c + binormal * s;
                positions[index] = (p + self.radius[i] * n).to_array();
                normals[index] = n.to_array();
                tangents[index] = (-tangent).extend(1.).to_array();
                uv[index] = [lengths[i] * stretch, j as f32 / SIDES as f32];
            }
            incoming = next;
            last = tangent;
        }
        // Unused rings coincide with the last ring, collapsing their triangles.
        let last = (path.len() - 1) * STRIDE;
        for i in path.len()..RINGS {
            positions.copy_within(last..last + STRIDE, i * STRIDE);
            normals.copy_within(last..last + STRIDE, i * STRIDE);
            tangents.copy_within(last..last + STRIDE, i * STRIDE);
            uv.copy_within(last..last + STRIDE, i * STRIDE);
        }
        for (a, v) in mesh.attributes_mut() {
            match v {
                VertexAttributeValues::Float32x3(p) if a.id == Mesh::ATTRIBUTE_POSITION.id => {
                    p.copy_from_slice(&positions)
                }
                VertexAttributeValues::Float32x3(n) if a.id == Mesh::ATTRIBUTE_NORMAL.id => {
                    n.copy_from_slice(&normals)
                }
                VertexAttributeValues::Float32x4(t) if a.id == Mesh::ATTRIBUTE_TANGENT.id => {
                    t.copy_from_slice(&tangents)
                }
                VertexAttributeValues::Float32x2(t) if a.id == Mesh::ATTRIBUTE_UV_0.id => {
                    t.copy_from_slice(&uv)
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn metre_marks_retract_from_the_fairlead_and_survive_bends() {
        let mut mesh = tube();
        let mut radial = Vec3::ZERO;
        let p = [Vec3::ZERO, Vec3::X * 3., Vec3::new(3., 4., 0.)];
        Route::new(&p, None, |_, _, _| false).write(&mut mesh, &mut radial, 7.);
        let Some(VertexAttributeValues::Float32x2(uv)) = mesh.attribute(Mesh::ATTRIBUTE_UV_0)
        else {
            panic!()
        };
        assert_eq!([uv[0][0], uv[STRIDE][0], uv[2 * STRIDE][0]], [7., 4., 0.]);
        for count in [3, 2] {
            Route::new(&p[..count], None, |_, _, _| false).write(&mut mesh, &mut radial, 7.);
            let Some(VertexAttributeValues::Float32x3(pos)) =
                mesh.attribute(Mesh::ATTRIBUTE_POSITION)
            else {
                panic!()
            };
            for i in 0..RINGS {
                let k = i.min(count - 1);
                assert_eq!(pos[i * STRIDE], pos[i * STRIDE + SIDES]);
                for j in 0..STRIDE {
                    let point = Vec3::from_array(pos[i * STRIDE + j]);
                    assert!((point.distance(p[k]) - RADIUS).abs() < 1e-5);
                    if i >= count {
                        assert_eq!(pos[i * STRIDE + j], pos[k * STRIDE + j]);
                    }
                }
            }
        }
    }

    #[test]
    fn jacket_repeats_and_has_filtered_tracers() {
        let image = jacket(Weave::Colour);
        assert_eq!(image.texture_descriptor.mip_level_count, 10);
        let bytes = image.data.unwrap();
        assert!(bytes.chunks_exact(4).all(|px| px[3] == 255));
        assert!(bytes[4 * 16 + 2] > bytes[4 * 32 + 2] + 100);
    }

    #[test]
    fn subpixel_coverage_respects_hardware_and_clearance_limits() {
        for fov in [60_f32, 73.] {
            let view = View {
                eye: Vec3::ZERO,
                forward: Vec3::X,
                pixel: (fov.to_radians() * 0.5).tan() / 1080.,
            };
            let close = [2. * Vec3::X, 15. * Vec3::X];
            let near = Route::new(&close, Some(view), |_, _, _| {
                panic!("unnecessary hull cast")
            });
            assert_eq!(near.count, 2);
            for path in [
                [124. * Vec3::X, 4. * Vec3::X],
                [4. * Vec3::X, 124. * Vec3::X],
            ] {
                let blocked = Route::new(&path, Some(view), |_, _, _| false);
                assert_eq!(blocked.count, 2);
                assert!(blocked.radius.iter().all(|&r| r == RADIUS));
                let free = Route::new(&path, Some(view), |a, b, r| {
                    assert_eq!([a, b], path);
                    assert!((RADIUS..=0.09).contains(&r));
                    true
                });
                assert_eq!(free.count, 4);
                assert_eq!(free.radius[0], RADIUS);
                assert_eq!(free.radius[3], RADIUS);
                let k = if path[0].x > path[1].x { 1 } else { 2 };
                let inscribed = (std::f32::consts::PI / SIDES as f32).cos();
                assert!(free.radius[k] * inscribed / (view.pixel * free.points[k].x) >= 1.);
                assert!(RADIUS / (view.pixel * free.points[k].x) < 0.25);
            }
        }
    }

    #[test]
    fn articulation_and_optical_rings_do_not_slide_the_metre_marks() {
        let mut mesh = tube();
        let mut radial = Vec3::ZERO;
        let path = [Vec3::X * 104., Vec3::X * 4.];
        let view = View {
            eye: Vec3::ZERO,
            forward: Vec3::X,
            pixel: 0.0006,
        };
        let mut line = Route::new(&path, Some(view), |_, _, _| true);
        line.plug(path[1] + Vec3::Y * 0.045);
        line.write(&mut mesh, &mut radial, 99.6);
        let Some(VertexAttributeValues::Float32x2(uv)) = mesh.attribute(Mesh::ATTRIBUTE_UV_0)
        else {
            panic!()
        };
        for (i, p) in line.points[..=line.socket].iter().enumerate() {
            assert!((uv[i * STRIDE][0] - p.distance(path[1]) * 0.996).abs() < 0.00002);
        }
        assert_eq!(uv[(line.count - 1) * STRIDE][0], 0.);
        let Some(VertexAttributeValues::Float32x3(normals)) =
            mesh.attribute(Mesh::ATTRIBUTE_NORMAL)
        else {
            panic!()
        };
        let Some(VertexAttributeValues::Float32x4(tangents)) =
            mesh.attribute(Mesh::ATTRIBUTE_TANGENT)
        else {
            panic!()
        };
        for (&n, &t) in normals.iter().zip(tangents) {
            let (n, t) = (Vec3::from_array(n), Vec4::from_array(t).truncate());
            assert!(n.is_normalized() && t.is_normalized());
            assert!(n.dot(t).abs() < 1e-5);
        }
    }

    #[test]
    fn woven_normals_and_reflective_tracers_survive_mip_filtering() {
        let map = jacket(Weave::Relief);
        assert_eq!(map.texture_descriptor.format, TextureFormat::Rgba8Unorm);
        let pixels = map.data.unwrap();
        assert!(pixels.chunks_exact(4).all(|p| p[2] > 235 && p[3] == 255));
        assert!(pixels.chunks_exact(4).any(|p| p[0] < 106 && p[1] > 148));
        let tracer = jacket(Weave::Tracer).data.unwrap();
        let last = &tracer[tracer.len() - 4..];
        assert!(last[0] > 100 && last[0] > last[1] && last[1] > last[2]);
    }

    #[test]
    fn folded_line_at_full_ring_budget_keeps_all_contacts_and_the_plug() {
        let path: [Vec3; PATH - 1] = std::array::from_fn(|i| {
            if i <= 12 {
                Vec3::X * (100. + 10. * (i % 2) as f32)
            } else {
                Vec3::X * 100. + Vec3::Z * ((i - 12) as f32 * 0.012)
            }
        });
        let view = View {
            eye: Vec3::ZERO,
            forward: Vec3::X,
            pixel: 0.0006,
        };
        let mut line = Route::new(&path, Some(view), |_, _, _| true);
        let tip = path[PATH - 2] + 0.03 * Vec3::Y;
        line.plug(tip);
        assert_eq!(line.count, RINGS);
        assert_eq!(line.points[RINGS - 1], tip);
        assert!(path.iter().all(|p| line.points.contains(p)));
        let mut mesh = tube();
        let mut radial = Vec3::X;
        line.write(&mut mesh, &mut radial, 120.);
        let Some(VertexAttributeValues::Float32x3(vertices)) =
            mesh.attribute(Mesh::ATTRIBUTE_POSITION)
        else {
            panic!()
        };
        for (i, ring) in vertices.chunks_exact(STRIDE).enumerate() {
            for v in ring {
                let point = Vec3::from_array(*v);
                assert!((point.distance(line.points[i]) - line.radius[i]).abs() < 0.00002);
            }
        }
    }
}
