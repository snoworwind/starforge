//! Broad phase for a long span pivoting about a guide. Inflating an
//! incoming ray by the full arc chord can enclose the entire vessel.
//! Test each BVH node against the fan plane and three side planes too.
use super::Face;
use bevy::math::{DVec3, Vec3};

pub(super) struct Fan {
    lo: DVec3,
    hi: DVec3,
    axes: [(DVec3, f64, f64); 4],
}

impl Fan {
    pub fn new(sheet: Face, sag: f32) -> Self {
        let [a, b, c] = sheet.map(|p| p.as_dvec3());
        let mut n = (b - a).cross(c - a);
        // Reeling straight in or out collapses the fan to a segment.
        // Its zero cross product would disable *all four* slab tests,
        // making a diagonal coast visit the whole vessel. Any plane
        // through the line supplies the missing transverse directions.
        if n == DVec3::ZERO && b != c {
            n = (c - b).any_orthogonal_vector();
        }
        let margin = super::sweep::WIRE_RADIUS + f64::from(sag) + 0.00002;
        let axes = [n, n.cross(b - a), n.cross(c - b), n.cross(a - c)].map(|d| {
            let (x, y, z) = (a.dot(d), b.dot(d), c.dot(d));
            let pad = margin * d.length();
            (d, x.min(y).min(z) - pad, x.max(y).max(z) + pad)
        });
        Self {
            lo: a.min(b).min(c) - DVec3::splat(margin),
            hi: a.max(b).max(c) + DVec3::splat(margin),
            axes,
        }
    }

    pub fn overlaps(&self, lo: Vec3, hi: Vec3) -> bool {
        let (lo, hi) = (lo.as_dvec3(), hi.as_dvec3());
        if lo.cmpgt(self.hi).any() || hi.cmplt(self.lo).any() {
            return false;
        }
        let center = (lo + hi) * 0.5;
        let half = (hi - lo) * 0.5;
        self.axes.iter().all(|&(d, min, max)| {
            let r = half.dot(d.abs());
            let s = center.dot(d);
            s + r >= min && s - r <= max
        })
    }
}
