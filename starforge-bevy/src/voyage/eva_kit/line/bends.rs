//! Keep the braid frame continuous over both space and time. Preserve
//! every physical contact; only subdivide straight spans already cleared.
use super::*;

#[derive(Clone, Copy)]
pub(in crate::voyage::eva_kit) struct Frame {
    pub(super) tangent: Vec3,
    pub(super) side: Vec3,
}

impl Default for Frame {
    fn default() -> Self {
        Self {
            tangent: Vec3::X,
            side: Vec3::Y,
        }
    }
}

impl Frame {
    pub(super) fn follow(&mut self, tangent: Vec3) {
        // Rotate the seam by the shortest arc instead of just projecting
        // it onto the new plane. Projection can spin it by a quarter turn
        // if a guide clears with the new tangent near the old seam.
        let u = self.tangent;
        let divisor = 1. + u.dot(tangent);
        if divisor > 1e-4 {
            self.side -= (u + tangent) * (self.side.dot(tangent) / divisor);
        }
        // An antipodal turn has no unique normal. Rotate around the
        // existing seam at that singularity, preserving its direction.
        self.side = self
            .side
            .reject_from_normalized(tangent)
            .try_normalize()
            .unwrap_or_else(|| tangent.any_orthonormal_vector());
        self.tangent = tangent;
    }
}

impl Route {
    /// Without a support ring the bisector at a 90° bend flattens the
    /// jacket all the way down a ten-metre span. Localize that deformation
    /// to a few centimetres on each side. Reserve the plug unconditionally.
    pub(in crate::voyage::eva_kit) fn support(&mut self) {
        debug_assert_eq!(self.socket + 1, self.count);
        let mut remaining = (RINGS - self.count - 1) / 2;
        if self.count < 3 || remaining == 0 {
            return;
        }
        let mut offsets = [0_f32; RINGS];
        let mut scores = [0_f32; RINGS];
        for i in 1..self.socket {
            let a = self.points[i] - self.points[i - 1];
            let b = self.points[i + 1] - self.points[i];
            let span = a.length().min(b.length());
            if span < 5. * RADIUS {
                continue;
            }
            let cosine = a.normalize().dot(b.normalize());
            if cosine > 0.94 {
                continue;
            }
            // The two additions must never swap their order on a short span.
            offsets[i] = (RADIUS * 4.).min(0.35 * span);
            scores[i] = (1. - cosine) * (a.length() + b.length()).min(1.);
        }
        // A dense service loop and optical coverage can compete for slots.
        // Preserve the sharpest bends first without allocating a point array.
        let mut selected = [false; RINGS];
        while remaining > 0 {
            let mut best = 0;
            for i in 1..self.socket {
                if scores[i] > scores[best] {
                    best = i;
                }
            }
            if best == 0 {
                break;
            }
            scores[best] = 0.;
            selected[best] = true;
            remaining -= 1;
        }
        if !selected.iter().any(|&b| b) {
            return;
        }
        let points = self.points;
        let radii = self.radius;
        let mut slot = 1;
        for i in 1..self.socket {
            let mut add = |j: usize| {
                let fraction = if i == j {
                    0.
                } else {
                    offsets[i] / points[i].distance(points[j])
                };
                self.points[slot] = points[i].lerp(points[j], fraction);
                self.radius[slot] = radii[i].lerp(radii[j], fraction);
                slot += 1;
            };
            if selected[i] {
                add(i - 1);
            }
            add(i);
            if selected[i] {
                add(i + 1);
            }
        }
        self.points[slot] = points[self.socket];
        self.radius[slot] = radii[self.socket];
        self.socket = slot;
        self.count = slot + 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn releasing_a_guide_into_the_old_seam_has_a_continuous_braid() {
        for i in -100..=100 {
            let axis = Vec3::new(1e-6, 1., i as f32 * 1e-6).normalize();
            let mut f = Frame::default();
            f.follow(axis);
            assert!(f.side.distance(Vec3::NEG_X) < 0.0002);
            assert!(f.side.dot(axis).abs() < 1e-6);
            f.follow(Vec3::X);
            assert!(f.side.distance(Vec3::Y) < 1e-5);
            f.follow(Vec3::NEG_X);
            assert!(f.side.distance(Vec3::Y) < 1e-5);
        }
    }

    #[test]
    fn a_corner_no_longer_flattens_the_straight_span_or_changes_payout() {
        let path = [Vec3::ZERO, Vec3::X * 12., Vec3::new(12., 4., 0.)];
        let mut r = Route::new(&path, None, |_, _, _| false);
        r.support();
        assert_eq!(r.count, 5);
        assert_eq!(r.points[2], path[1]);
        let mut tube = tube();
        r.write(&mut tube, &mut Frame::default(), 16.);
        let Some(VertexAttributeValues::Float32x3(normals)) =
            tube.attribute(Mesh::ATTRIBUTE_NORMAL)
        else {
            panic!()
        };
        let Some(VertexAttributeValues::Float32x2(uv)) = tube.attribute(Mesh::ATTRIBUTE_UV_0)
        else {
            panic!()
        };
        for i in 0..STRIDE {
            assert!(normals[STRIDE + i][0].abs() < 1e-5);
            assert!(normals[3 * STRIDE + i][1].abs() < 1e-5);
        }
        for (i, u) in [(0, 16.), (2, 4.), (4, 0.)] {
            assert!((uv[i * STRIDE][0] - u).abs() < 1e-5);
        }
    }

    #[test]
    fn crowded_bends_never_cut_a_chord_or_spend_the_connector_slot() {
        for n in 2..PATH {
            let points: Vec<_> = (0..n)
                .map(|i| Vec3::new(i as f32 * 0.3, (i % 2) as f32, 0.))
                .collect();
            let mut r = Route::new(&points, None, |_, _, _| false);
            r.support();
            let length: f32 = r.points[..r.count]
                .windows(2)
                .map(|p| p[1].distance(p[0]))
                .sum();
            assert!((length - (n - 1) as f32 * 1.09_f32.sqrt()).abs() < 0.0001);
            for point in &points {
                assert!(r.points[..r.count].contains(point));
            }
            r.plug(*points.last().unwrap() + Vec3::Z * 0.03);
            assert_eq!(r.socket + 2, r.count);
            assert!(r.count <= RINGS);
        }
    }
}
