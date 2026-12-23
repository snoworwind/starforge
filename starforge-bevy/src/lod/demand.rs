//! Limit distant subdivision before issuing terrain jobs. The parent remains
//! a normal target, so turning never depends on a GPU readback for coverage.
use super::*;
use crate::visual::VisualFrame;
use starforge_cull::ViewFrustum;

#[derive(Resource, Default)]
pub(crate) struct FullRing(pub bool);

// Only levels 3..5 can refine beyond the original ring. Mesh AABBs must
// remain valid when reused after a zoom, resize or change of camera.
pub(super) const MAX_SPLIT: i64 = 10;
pub(super) const fn extra_detail(level: u8) -> bool {
    level >= 3 && level < SURFACE_MAX_LEVEL
}

#[derive(Clone, Copy)]
pub(super) struct Demand {
    pub frustum: ViewFrustum,
    eye: Vec3,
    forward: Vec3,
    up: Vec3,
    lens: Vec2,
    viewport: UVec2,
    split: f32,
}

impl Demand {
    pub fn new(v: &VisualFrame) -> Option<Self> {
        if v.frame_id == 0
            || v.viewport.min_element() <= 1
            || v.fov_y_radians <= 0.
            || !v.view_proj.is_finite()
            || !v.eye.is_finite()
            || !v.forward.is_normalized()
            || !v.up.is_normalized()
        {
            return None;
        }
        let lens = Vec2::new(v.projection.x_axis.x, v.projection.y_axis.y);
        if !lens.is_finite() || lens.min_element() <= 0. {
            return None;
        }
        // Approximate the apparent size of one cell at the nearest horizontal
        // distance. Preserve the old floor; limit zoom to 25% extra reach.
        let focal = 0.5 * lens.y * v.viewport.y as f32;
        let split = (focal / (6. * TILE_COLUMNS as f32))
            .clamp(HORIZON_SPLIT_MULTIPLIER as f32, MAX_SPLIT as f32);
        Some(Self {
            frustum: ViewFrustum::from_view_proj_cols(v.view_proj.to_cols_array_2d()),
            eye: v.eye,
            forward: v.forward,
            up: v.up,
            lens,
            viewport: v.viewport,
            split,
        })
    }

    pub fn changed(old: Option<Self>, new: Option<Self>) -> bool {
        match (old, new) {
            (Some(a), Some(b)) => {
                a.eye.distance_squared(b.eye) > 32. * 32.
                    || a.forward.distance_squared(b.forward) > 0.0144
                    || a.up.distance_squared(b.up) > 0.0144
                    || a.viewport != b.viewport
                    || (a.lens / b.lens - Vec2::ONE).abs().max_element() > 0.04
            }
            (None, None) => false,
            _ => true,
        }
    }

    pub fn refine(self, key: LodSectionKey, reach: i64, baseline: bool) -> bool {
        // Preserve all near terrain and potential shadow casters in every
        // direction. Exact-region corners are separately protected by the planner.
        if reach <= 544 * 544 {
            return baseline;
        }
        let span = (TILE_COLUMNS as i64) << key.level;
        if !baseline
            && (!extra_detail(key.level) || reach as f32 >= (self.split * span as f32).powi(2))
        {
            return false;
        }
        // The children cannot travel as far as their parent. Their union
        // uses the child's curvature envelope over the parent's footprint.
        // All four have identical padding and increase in x/z order.
        let children = key.children_2d();
        let lo = children[0].curved_bounds().min();
        let hi = children[3].curved_bounds().max();
        // Dilate normalized planes, not each AABB axis independently.
        // Includes cached translation, rotation and small lens changes.
        let far = (Vec3::from(lo) - self.eye)
            .abs()
            .max((Vec3::from(hi) - self.eye).abs())
            .length();
        let mut padded = self.frustum;
        for plane in &mut padded.planes {
            plane.d += 40. + 0.18 * far;
        }
        if padded.intersects_aabb(lo.to_array(), hi.to_array()) {
            return true;
        }
        // A coarse fallback can intersect the view solely because its
        // curvature envelope is wider. Avoid submitting it in place of
        // four children that the renderer could otherwise discard.
        let parent = key.curved_bounds();
        baseline
            && self
                .frustum
                .intersects_aabb(parent.min().to_array(), parent.max().to_array())
    }
}
