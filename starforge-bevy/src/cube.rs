//! Equiangular cubed sphere. Six disjoint, chunk-aligned squares in the
//! save/wire XZ address space. Padding is a temporary unfolded view of a
//! neighbour and never owns voxels. Y stays radial in every chart.
use crate::data::CHUNK;
use bevy::math::{DVec2, DVec3, Mat3, Quat};
const X: DVec3 = DVec3::X;
const Y: DVec3 = DVec3::Y;
const Z: DVec3 = DVec3::Z;

const SLOT: i32 = (HALF as u32 * 4 + 1).next_power_of_two() as i32;
const HALF: i32 = ((crate::planet_scale::PLANET_SCALE.local_planet_radius as f64
    * std::f64::consts::FRAC_PI_4
    / CHUNK as f64
    + 0.5) as i32)
    * CHUNK;
const H: f64 = HALF as f64;
const K: f64 = std::f64::consts::FRAC_PI_4 / H;
const _: () = assert!(HALF > 0 && HALF * 4 < SLOT);
#[derive(Copy, Clone)]
struct Face {
    n: DVec3,
    u: DVec3,
    v: DVec3,
    center: DVec2,
}
const fn face(n: DVec3, u: DVec3, v: DVec3, x: i32, z: i32) -> Face {
    Face {
        n,
        u,
        v,
        center: DVec2::new((x * SLOT) as f64, (z * SLOT) as f64),
    }
}
const FACES: [Face; 6] = [
    face(X, Z, Y, 0, 0),
    face(Z, DVec3::NEG_X, Y, 1, 0),
    face(DVec3::NEG_X, DVec3::NEG_Z, Y, -1, 1),
    face(DVec3::NEG_Z, X, Y, -1, 0),
    face(Y, Z, DVec3::NEG_X, 0, 1),
    face(DVec3::NEG_Y, Z, X, 1, 1),
];
impl Face {
    fn plane(self, p: DVec3) -> DVec2 {
        DVec2::new(p.dot(self.u), p.dot(self.v))
    }
    fn vector(self, p: DVec2) -> DVec3 {
        self.u * p.x + self.v * p.y
    }
    fn turn(self, du: DVec3) -> i32 {
        match self.plane(du).as_ivec2().to_array() {
            [1, 0] => 0,
            [0, 1] => 1,
            [-1, 0] => 2,
            [0, -1] => 3,
            _ => unreachable!(),
        }
    }
}
fn chart(p: DVec2) -> Face {
    let q = (p / SLOT as f64).round().as_ivec2();
    FACES[match (q.x.signum(), q.y > 0) {
        (0, false) => 0,
        (1, false) => 1,
        (-1, true) => 2,
        (-1, false) => 3,
        (0, true) => 4,
        _ => 5,
    }]
}
fn dominant(d: DVec3) -> Face {
    let a = d.abs();
    FACES[if a.x >= a.y && a.x >= a.z {
        if d.x >= 0. { 0 } else { 2 }
    } else if a.y >= a.z {
        if d.y >= 0. { 4 } else { 5 }
    } else if d.z >= 0. {
        1
    } else {
        3
    }]
}
fn inside(q: DVec2) -> bool {
    q.min_element() >= -H && q.max_element() < H
}
pub fn canonical(p: DVec2) -> bool {
    inside(p - chart(p).center)
}
// Fold the local streaming halo over the edge. At a cube vertex there
// are only three quadrants. Always unfold X first for the duplicate one.
pub fn fold(p: DVec2) -> (DVec2, i32) {
    let mut f = chart(p);
    let mut q = p - f.center;
    if inside(q) {
        return (p, 0);
    }
    q = q.clamp(DVec2::splat(-2. * H), DVec2::splat(2. * H));
    let mut turn = 0;
    for _ in 0..2 {
        let (normal, point, du) = if q.x < -H || q.x >= H {
            let s = q.x.signum();
            (s * f.u, f.n * (2. * H - q.x.abs()) + f.v * q.y, -s * f.n)
        } else if q.y < -H || q.y >= H {
            let s = q.y.signum();
            (s * f.v, f.n * (2. * H - q.y.abs()) + f.u * q.x, f.u)
        } else {
            break;
        };
        f = dominant(normal);
        turn = (turn + f.turn(du)) % 4;
        q = f.plane(point);
        // Keep the receiving edge inside the half-open chart.
        if q.x == H {
            q.x -= 1e-8;
        }
        if q.y == H {
            q.y -= 1e-8;
        }
    }
    (
        f.center + q.clamp(DVec2::splat(-H), DVec2::splat(H - 1e-8)),
        turn,
    )
}
pub fn direction(p: DVec2) -> DVec3 {
    let p = fold(p).0;
    let f = chart(p);
    let q = (p - f.center) * K;
    (f.n + f.u * q.x.tan() + f.v * q.y.tan()).normalize()
}
pub fn coordinates(d: DVec3) -> DVec2 {
    if !d.is_finite() || d == DVec3::ZERO {
        return DVec2::ZERO;
    }
    let f = dominant(d);
    let uv = f.plane(d);
    let n = d.dot(f.n);
    let q = DVec2::new(uv.x.atan2(n), uv.y.atan2(n)) / K;
    f.center + q.clamp(DVec2::splat(-H), DVec2::splat(H - 1e-8))
}
pub fn frame(p: DVec2) -> Quat {
    let p = fold(p).0;
    let f = chart(p);
    let up = direction(p);
    // Align to the shared edge tangent at either boundary. Projecting
    // only +X leaves a roll discontinuity where chart axes exchange.
    let du = (f.u - up * up.dot(f.u)).normalize();
    let dv = up.cross(f.v).normalize();
    let margin = DVec2::splat(H) - (p - f.center).abs();
    let weight = margin.y / (margin.x + margin.y).max(1e-9);
    let east = du.lerp(dv, weight).normalize().as_vec3();
    let up = up.as_vec3();
    Quat::from_mat3(&Mat3::from_cols(east, up, east.cross(up))).normalize()
}
pub fn yaw(turn: i32) -> f32 {
    -(turn as f32) * std::f32::consts::FRAC_PI_2
}
pub fn cross(pos: &mut DVec3) -> i32 {
    let (q, t) = fold(DVec2::new(pos.x, pos.z));
    pos.x = q.x;
    pos.z = q.y;
    t
}
pub fn unfold(view: DVec2, p: DVec2) -> (DVec2, i32) {
    let a = chart(view);
    let b = chart(p);
    if a.n.dot(b.n) != 0. {
        return (p, 0);
    }
    let q = b.vector(p - b.center);
    let point = q - a.n * q.dot(a.n) + b.n * (2. * H - q.dot(a.n));
    let du = b.u - (a.n + b.n) * b.u.dot(a.n);
    (a.center + a.plane(point), a.turn(du))
}
pub fn block([x, y, z]: [i32; 3]) -> [i32; 3] {
    let (x, z, _) = cell(x, z);
    [x, y, z]
}
pub fn relative(view: DVec3, mut p: DVec3) -> (DVec3, i32) {
    let (q, t) = unfold(DVec2::new(view.x, view.z), DVec2::new(p.x, p.z));
    p.x = q.x;
    p.z = q.y;
    (p, t)
}
pub fn cell(x: i32, z: i32) -> (i32, i32, i32) {
    if (-HALF..HALF).contains(&x) && (-HALF..HALF).contains(&z) {
        return (x, z, 0);
    }
    let (q, t) = fold(DVec2::new(x as f64 + 0.5, z as f64 + 0.5));
    (q.x.floor() as i32, q.y.floor() as i32, t)
}
pub fn tile(x: i32, z: i32) -> (i32, i32, i32) {
    let (x, z, t) = cell(x * CHUNK + CHUNK / 2, z * CHUNK + CHUNK / 2);
    (x.div_euclid(CHUNK), z.div_euclid(CHUNK), t)
}
pub fn index(x: i32, z: i32, t: i32) -> (i32, i32) {
    let m = CHUNK - 1;
    match t {
        0 => (x, z),
        1 => (m - z, x),
        2 => (m - x, m - z),
        _ => (z, m - x),
    }
}
pub fn orient(data: &mut [u8], t: i32) {
    if t == 0 {
        return;
    }
    const AREA: usize = (CHUNK * CHUNK) as usize;
    let lookup: [usize; AREA] = std::array::from_fn(|i| {
        let (x, z) = index(i as i32 % CHUNK, i as i32 / CHUNK, t);
        (z * CHUNK + x) as usize
    });
    for layer in data.as_chunks_mut::<AREA>().0 {
        let src: [u8; AREA] = (&*layer).try_into().unwrap();
        for (v, &i) in layer.iter_mut().zip(&lookup) {
            *v = src[i]
        }
    }
}
// Blend independent planar noise into the same 3D elevation field at
// both sides of every seam. Leaves the interiors unchanged.
pub fn elevation(x: f32, z: f32, height: f32, sea: i32, seed: u32) -> f32 {
    let p = DVec2::new(x as f64 + 0.5, z as f64 + 0.5);
    let margin = H - (p - chart(p).center).abs().max_element();
    if margin >= 192. {
        return height;
    }
    let d = direction(p);
    let phase = seed as f64 * 0.013;
    let edge = sea as f64
        + 5.
        + 15. * (d.dot(DVec3::new(37., 93., 61.)) + phase).sin()
        + 6. * (d.dot(DVec3::new(243., -125., 177.)) - phase).cos();
    let t = (margin / 192.).clamp(0., 1.) as f32;
    edge as f32 + (height - edge as f32) * t * t * (3. - 2. * t)
}
// Terrain samples are indexed by lower voxel corners. Keep the original
// fractional offset within the cell, including on reversed axes.
pub fn sample(x: f32, z: f32) -> (f32, f32) {
    if x.abs() < H as f32 && z.abs() < H as f32 {
        return (x, z);
    }
    let (a, b) = (x.floor(), z.floor());
    let (i, j, t) = cell(a as i32, b as i32);
    let (u, v) = (x - a, z - b);
    let flip = |f: f32| if f == 0. { 0. } else { 1. - f };
    let (dx, dz) = match t {
        0 => (u, v),
        1 => (flip(v), u),
        2 => (flip(u), flip(v)),
        _ => (v, flip(u)),
    };
    (i as f32 + dx, j as f32 + dz)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_faces_round_trip_including_poles_and_corners() {
        for f in FACES {
            for x in [-H + 0.001, -0.25, 0., H - 0.001] {
                for z in [-H + 0.001, 0., H - 0.001] {
                    let p = f.center + DVec2::new(x, z);
                    let d = direction(p);
                    assert!(coordinates(d * 6371000.).distance(p) < 1e-7);
                    assert!((frame(p) * bevy::math::Vec3::Y).distance(d.as_vec3()) < 1e-5);
                }
            }
        }
        for x in [-1., 1.] {
            for y in [-1., 1.] {
                for z in [-1., 1.] {
                    let d = DVec3::new(x, y, z).normalize();
                    let p = coordinates(d);
                    assert!(canonical(p));
                    assert!(direction(p).distance(d) < 1e-9);
                    assert_eq!(chart(p).n, x * X);
                }
            }
        }
    }

    #[test]
    fn every_directed_edge_is_reversible_for_viewers_and_voxel_layers() {
        for f in FACES {
            for axis in [DVec2::X, DVec2::Y, -DVec2::X, -DVec2::Y] {
                for along in [-H + 8., 8., H - 8.] {
                    let p = f.center + axis * (H + 8.) + axis.perp() * along;
                    let (q, t) = fold(p);
                    assert!(canonical(q));
                    assert_ne!(f.n, chart(q).n);
                    let (back, inv) = unfold(f.center, q);
                    assert_eq!(back, p);
                    assert_eq!((t + inv) % 4, 0);
                    let (cx, cz) = (
                        (p.x as i32).div_euclid(CHUNK),
                        (p.y as i32).div_euclid(CHUNK),
                    );
                    let (ox, oz, r) = tile(cx, cz);
                    assert_eq!(t, r);
                    for x in 0..CHUNK {
                        for z in 0..CHUNK {
                            let (i, j) = index(x, z, t);
                            assert_eq!(
                                cell(cx * CHUNK + x, cz * CHUNK + z),
                                (ox * CHUNK + i, oz * CHUNK + j, t)
                            );
                        }
                    }
                    let edge = p - axis * 8.;
                    assert!(
                        direction(edge - axis * 0.01).distance(direction(edge + axis * 0.01))
                            < 0.000002
                    );
                }
            }
        }
    }

    #[test]
    fn transported_camera_agrees_across_all_edges() {
        for face in FACES {
            for a in [DVec2::X, -DVec2::X, DVec2::Y, -DVec2::Y] {
                for t in [-H + 1., -0.7 * H, 0., 0.7 * H, H - 1.] {
                    let edge = face.center + a * H + a.perp() * t;
                    let before = frame(edge - a * 0.0001);
                    let (p, turn) = fold(edge + a * 0.0001);
                    let after = frame(p) * Quat::from_rotation_y(yaw(turn));
                    assert!(before.dot(after).abs() > 0.999999);
                }
            }
        }
    }
    #[test]
    fn circumnavigation_preserves_heading_and_position() {
        for v in [DVec2::X, DVec2::Y, -DVec2::X, -DVec2::Y] {
            let mut direction = v;
            let mut p = DVec2::new(3.25, 2.5);
            let start = p;
            for _ in 0..4 {
                for step in [H + 4., H - 4.] {
                    let (q, t) = fold(p + direction * step);
                    for _ in 0..t {
                        direction = direction.perp();
                    }
                    p = q;
                    assert!(canonical(p));
                }
            }
            assert_eq!(p, start);
            assert_eq!(direction, v);
        }
    }

    #[test]
    fn corner_halos_are_chunk_aligned() {
        for f in FACES {
            for x in [-1., 1.] {
                for z in [-1., 1.] {
                    let p = f.center + DVec2::new(x, z) * (H + 8.);
                    let (q, t) = fold(p);
                    assert!(canonical(q));
                    let [a, b] = (q - f.center).abs().to_array();
                    assert!(a > H || b > H);
                    for i in [-7.5, 7.5] {
                        for j in [-7.5, 7.5] {
                            let (r, k) = fold(p + DVec2::new(i, j));
                            assert_eq!(t, k);
                            assert_eq!((q - r).abs(), DVec2::splat(7.5));
                        }
                    }
                }
            }
        }
    }
    #[test]
    fn seam_elevation_tracks_same_field() {
        let g = crate::world::WorldGen::new(11, crate::data::biome_by_key("lush"));
        for f in FACES {
            for a in [DVec2::X, -DVec2::X, DVec2::Y, -DVec2::Y] {
                for i in -8..=8 {
                    let p = f.center + a * H + a.perp() * (i as f64 * 1500. + 0.5);
                    let u = (p - a * 0.5).floor();
                    let v = fold(p + a * 0.5).0.floor();
                    let height = |q: DVec2| g.column(q.x as f32, q.y as f32).0;
                    assert!((height(u) - height(v)).abs() <= 1);
                }
            }
        }
    }
}
