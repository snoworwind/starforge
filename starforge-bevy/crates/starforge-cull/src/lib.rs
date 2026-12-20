//! Camera-relative 6-plane frustum culling adapted from `horizon-client-render/src/gfx/view_frustum.rs`.
//!
//! Uses column-major 4x4 clip matrices (`[[f32; 4]; 4]`) so it works directly with
//! `glam::Mat4::to_cols_array_2d()` without version-locking `glam`.

#[derive(Clone, Copy, Debug)]
pub struct Plane {
    pub nx: f32,
    pub ny: f32,
    pub nz: f32,
    pub d: f32,
}

impl Plane {
    #[inline]
    pub fn from_vec4(x: f32, y: f32, z: f32, w: f32) -> Self {
        let len = (x * x + y * y + z * z).sqrt();
        if len > 1e-12 {
            Self {
                nx: x / len,
                ny: y / len,
                nz: z / len,
                d: w / len,
            }
        } else {
            Self {
                nx: 0.0,
                ny: 0.0,
                nz: 0.0,
                d: 0.0,
            }
        }
    }
}

/// Six Gribb-Hartmann frustum planes pointing inward.
#[derive(Clone, Copy, Debug)]
pub struct ViewFrustum {
    pub planes: [Plane; 6],
}

impl ViewFrustum {
    /// Extract 6 inward-facing planes from a column-major view-projection matrix
    /// (supporting Bevy reverse-Z `[0, 1]` NDC clip space).
    pub fn from_view_proj_cols(m: [[f32; 4]; 4]) -> Self {
        let row = |r: usize| [m[0][r], m[1][r], m[2][r], m[3][r]];
        let r0 = row(0);
        let r1 = row(1);
        let r2 = row(2);
        let r3 = row(3);
        let add = |a: [f32; 4], b: [f32; 4]| {
            Plane::from_vec4(a[0] + b[0], a[1] + b[1], a[2] + b[2], a[3] + b[3])
        };
        let sub = |a: [f32; 4], b: [f32; 4]| {
            Plane::from_vec4(a[0] - b[0], a[1] - b[1], a[2] - b[2], a[3] - b[3])
        };
        Self {
            planes: [
                add(r3, r0),                                  // left:   w + x >= 0
                sub(r3, r0),                                  // right:  w - x >= 0
                add(r3, r1),                                  // bottom: w + y >= 0
                sub(r3, r1),                                  // top:    w - y >= 0
                Plane::from_vec4(r2[0], r2[1], r2[2], r2[3]), // z >= 0 (far in reverse-Z)
                sub(r3, r2),                                  // w - z >= 0 (near in reverse-Z)
            ],
        }
    }

    /// Test whether an axis-aligned bounding box `[min, max]` intersects or lies inside the frustum.
    #[inline]
    pub fn intersects_aabb(&self, min: [f32; 3], max: [f32; 3]) -> bool {
        for p in &self.planes {
            let px = if p.nx >= 0.0 { max[0] } else { min[0] };
            let py = if p.ny >= 0.0 { max[1] } else { min[1] };
            let pz = if p.nz >= 0.0 { max[2] } else { min[2] };
            if p.nx * px + p.ny * py + p.nz * pz + p.d < 0.0 {
                return false;
            }
        }
        true
    }

    /// Test whether a bounding sphere `(center, radius)` intersects or lies inside the frustum.
    #[inline]
    pub fn intersects_sphere(&self, center: [f32; 3], radius: f32) -> bool {
        for p in &self.planes {
            let dist = p.nx * center[0] + p.ny * center[1] + p.nz * center[2] + p.d;
            if dist < -radius {
                return false;
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_clip_cube_culling() {
        let id = [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ];
        let f = ViewFrustum::from_view_proj_cols(id);
        assert!(f.intersects_aabb([-0.5, -0.5, 0.1], [0.5, 0.5, 0.9]));
        assert!(!f.intersects_aabb([2.0, 2.0, 0.1], [3.0, 3.0, 0.9]));
        assert!(f.intersects_sphere([0.0, 0.0, 0.5], 0.25));
        assert!(!f.intersects_sphere([5.0, 0.0, 0.5], 0.5));
    }
}
