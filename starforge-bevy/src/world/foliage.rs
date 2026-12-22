//! Double-sided tuft geometry. The owning cell remains the unit of editing,
//! collision and storage. No render-time randomness or extra material.
use super::*;
use ids::*;

pub(super) fn tuft(
    mesh: &mut VoxelMesh,
    cell: [i32; 3],
    id: u8,
    material: SurfaceMaterialId,
    rect: [f32; 4],
) {
    let [x, y, z] = cell;
    let (sx, sz, turn) = crate::cube::cell(x, z);
    let mut r = hash2(sx, sz, y as u32, 0x103f + id as u32);
    let [u0, v0, u1, v1] = rect;
    let uv = [[u0, v1], [u1, v1], [u0, v0], [u1, v0]];
    let base = Vec3::new(x as f32 + 0.5, y as f32, z as f32 + 0.5);
    let phase = r.next() * std::f32::consts::TAU + crate::cube::yaw(turn);
    let tone = 0.86 + r.next() * 0.24;
    let tint = ecology::landscape_tint(id, sx, y, sz);
    let (width, height, splay, taper) = match id {
        WILDGRASS | SAGE | FERN => (0.87, 0.57 + r.next() * 0.35, 0.46, 1.1),
        REEDS | CATTAIL => (0.76, 1.1 + r.next() * 0.42, 0.17, 0.85),
        CACTUS | GLOW_SHROOM => (1., 1., 0., 1.),
        _ => (0.86, 0.73 + r.next() * 0.32, 0.16, 0.93),
    };
    let count = if matches!(id, WILDGRASS | SAGE | FERN | REEDS | CATTAIL) {
        3
    } else {
        2
    };
    let pivot = base
        + Quat::from_rotation_y(-crate::cube::yaw(turn))
            * Vec3::new((r.next() - 0.5) * 0.3, 0., (r.next() - 0.5) * 0.3);
    for i in 0..count {
        let angle = phase + i as f32 * std::f32::consts::PI / count as f32;
        let (s, c) = angle.sin_cos();
        let across = Vec3::new(c, 0., s);
        let radial = Vec3::new(-s, 0., c) * if i % 2 == 0 { 1. } else { -1. };
        let half = across * (width * (0.43 + r.next() * 0.11));
        let tilt = radial * splay * (0.56 + 0.44 * r.next());
        let (bottom, top) = (pivot, pivot + Vec3::Y * height + tilt);
        let tip = half * taper;
        let q = [bottom - half, bottom + half, top - tip, top + tip].map(|p| (p.x, p.y, p.z));
        let mut n = Vec3::from_array(quad_normal(q));
        if n.y < 0. {
            n = -n;
        }
        let cols = [0.68, 0.72, 1.11, 1.18].map(|f| {
            let b = tone * f;
            [tint[0] * b, tint[1] * b, tint[2] * b, 1.]
        });
        emit_quad_col(
            mesh,
            q,
            uv,
            cols,
            [0.8, 0.8, 1., 1.],
            n.to_array(),
            material,
        );
    }
}

/// Keep vertices on the voxel grid. Only the lighting rolls around exposed
/// edges. The eight incident cells are identical on both sides of a chunk seam.
pub(super) fn shade_leaf(
    mesh: &mut VoxelMesh,
    hood: &ChunkNeighborhood,
    index: usize,
    [x, y, z]: [i32; 3],
    corners: [(f32, f32, f32); 4],
    normal: [f32; 3],
) {
    let start = mesh.normals.len() - 4;
    let face = Vec3::from_array(normal);
    for (i, (a, b, c)) in corners.into_iter().enumerate() {
        let origin = index.wrapping_add_signed(
            (a as i32 - x - 1) as isize
                + (b as i32 - y - 1) as isize * LAYER
                + (c as i32 - z - 1) as isize * ROW,
        );
        let mut gradient = Vec3::ZERO;
        for dy in 0..2 {
            for dz in 0..2 {
                for dx in 0..2 {
                    let j = origin.wrapping_add_signed(dx + dz * ROW + dy * LAYER);
                    if data::block_by_id(hood.cells[j]).fancy {
                        gradient += Vec3::new(
                            (1 - 2 * dx) as f32,
                            (1 - 2 * dy) as f32,
                            (1 - 2 * dz) as f32,
                        );
                    }
                }
            }
        }
        let slope = gradient - face * face.dot(gradient);
        let n = (face + slope * 0.29).normalize();
        mesh.normals[start + i] = n.to_array();
        let [tx, ty, tz, w] = mesh.tangents[start + i];
        let t = Vec3::new(tx, ty, tz);
        mesh.tangents[start + i] = (t - n * n.dot(t)).normalize().extend(w).to_array();
    }
}
