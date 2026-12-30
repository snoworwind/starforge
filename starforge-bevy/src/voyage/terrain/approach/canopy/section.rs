//! A pitched or banked wing only fills part of its world-aligned box.
//! Clip the actual, swept oriented box to the height of one crown or
//! trunk *before* projecting onto the ground. In particular the lower
//! tip of one wing cannot lower the entire outboard edge of the other.
use super::*;
use bevy::math::DVec2;

// Three signed box coordinates plus time give a four-dimensional cube.
// Its image in space is the exact translational sweep. Cutting that cube
// by two parallel height planes leaves only original vertices and cuts
// of original edges. A projection preserves convex combinations, so the
// hull of those candidates is the complete footprint in this slab.
pub(super) struct Sweep {
    vertices: [DVec3; 16],
    moving: bool,
}

impl Sweep {
    pub(super) fn new(center: Vec3, half: Vec3, rotation: Quat, travel: Vec3) -> Self {
        let mut vertices = [DVec3::ZERO; 16];
        let rot = rotation.as_dquat().normalize();
        let [x, y, z] = [Vec3::X, Vec3::Y, Vec3::Z].map(|a| rot * (a * half).as_dvec3());
        vertices[0] = center.as_dvec3() - x - y - z;
        let moving = travel != Vec3::ZERO;
        for (i, axis) in [2. * x, 2. * y, 2. * z, travel.as_dvec3()]
            .into_iter()
            .enumerate()
        {
            if i == 3 && !moving {
                break;
            }
            let stride = 1 << i;
            for j in 0..stride {
                vertices[j + stride] = vertices[j] + axis;
            }
        }
        Self { vertices, moving }
    }

    pub(super) fn intersects(&self, tree: Cylinder) -> bool {
        // Guard the upstream f32 world-to-local conversion. Use double
        // precision from here through clipping and the tangency test.
        const TOLERANCE: f64 = 0.00005;
        let bottom = tree.bottom as f64 - TOLERANCE;
        let top = tree.top as f64 + TOLERANCE;
        let radius = tree.radius as f64 + TOLERANCE;
        let axis = tree.axis.as_dvec2();
        let mut points = [DVec2::ZERO; 16 + 2 * 32];
        let mut count = 0;
        let mut append = |p: DVec3| {
            points[count] = p.xz() - axis;
            count += 1;
        };
        let dimensions = if self.moving { 4 } else { 3 };
        for i in 0..1 << dimensions {
            let a = self.vertices[i];
            if (bottom..=top).contains(&a.y) {
                append(a);
            }
            for bit in 0..dimensions {
                let mask = 1 << bit;
                if i & mask != 0 {
                    continue;
                }
                let b = self.vertices[i | mask];
                for h in [bottom, top] {
                    if a.y.min(b.y) < h && h < a.y.max(b.y) {
                        append(a.lerp(b, (h - a.y) / (b.y - a.y)));
                    }
                }
            }
        }
        disc(&mut points[..count], radius)
    }
}

// Test a disc centred on the origin against the clipped footprint. Visit
// the two monotone hull chains in counter-clockwise order. A duplicated
// or edge-on face may project to a segment, or even to a single point.
fn disc(points: &mut [DVec2], radius: f64) -> bool {
    if points.is_empty() {
        return false;
    }
    let r2 = radius * radius;
    if points.iter().any(|p| p.length_squared() <= r2) {
        return true;
    }
    points.sort_unstable_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    let mut chain = [DVec2::ZERO; 80];
    let mut inside = true;
    let mut edges = 0;
    for backwards in [false, true] {
        let mut len = 0;
        for i in 0..points.len() {
            let p = points[if backwards { points.len() - 1 - i } else { i }];
            if len > 0 && p == chain[len - 1] {
                continue;
            }
            while len >= 2 {
                let a = chain[len - 2];
                let b = chain[len - 1];
                if (b - a).perp_dot(p - b) > 0. {
                    break;
                }
                len -= 1;
            }
            chain[len] = p;
            len += 1;
        }
        for pair in chain[..len].windows(2) {
            let a = pair[0];
            let d = pair[1] - a;
            let t = (-a.dot(d) / d.length_squared()).clamp(0., 1.);
            if (a + t * d).length_squared() <= r2 {
                return true;
            }
            inside &= d.perp_dot(-a) >= 0.;
            edges += 1;
        }
    }
    inside && edges >= 3
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projected_segments_do_not_turn_collinear_extensions_into_hits() {
        for mut points in [
            [DVec2::X, DVec2::X, DVec2::X],
            [DVec2::X, DVec2::X * 2., DVec2::X * 4.],
            [DVec2::ONE, DVec2::ONE, DVec2::ONE * 2.],
        ] {
            assert!(!disc(&mut points, 0.99));
        }
        assert!(disc(&mut [DVec2::NEG_X, DVec2::X], 0.));
        assert!(disc(
            &mut [DVec2::NEG_X, DVec2::Y, DVec2::ONE, -DVec2::ONE],
            0.
        ));
    }

    #[test]
    fn banking_does_not_fill_the_empty_space_under_the_raised_tip() {
        let tree = Cylinder {
            axis: Vec2::new(3., 0.),
            bottom: -3.,
            top: 0.,
            radius: 0.4,
        };
        let half = Vec3::new(4., 0.18, 1.);
        let rot = Quat::from_rotation_z(0.42);
        let start = Vec3::new(0., 0., -6.);
        let delta = Vec3::Z * 12.;
        let span = Column {
            center: Vec3::ZERO,
            half,
        }
        .span(rot, 0.);
        assert!(tree.contact(start, delta, span));
        assert!(!Sweep::new(start, half, rot, delta).intersects(tree));
        assert!(Sweep::new(start, half, rot.inverse(), delta).intersects(tree));
        assert!(Sweep::new(start - Vec3::Y * 1.3, half, rot, delta).intersects(tree));
    }

    #[test]
    fn an_interior_section_can_hit_both_caps_without_a_corner_inside() {
        let half = Vec3::new(4., 3., 2.);
        let rot = Quat::from_euler(EulerRot::YXZ, 1.15, 0.15, 0.2);
        let tree = Cylinder {
            axis: Vec2::ZERO,
            bottom: -0.001,
            top: 0.001,
            radius: 0.01,
        };
        let delta = Vec3::new(173., 12., -90.);
        let start = -delta * 0.316;
        assert!(!Sweep::new(start, half, rot, Vec3::ZERO).intersects(tree));
        assert!(!Sweep::new(start + delta, half, rot, Vec3::ZERO).intersects(tree));
        assert!(Sweep::new(start, half, rot, delta).intersects(tree));
    }

    // Construct two independent certificates at arbitrary orientations.
    // For positives an explicit point on the moving box lies in the
    // cylinder. For negatives a plane separates the two support values.
    #[test]
    fn swept_sections_match_certified_contacts_and_separations() {
        let mut state = 517131_u32;
        let mut random = || {
            state = state.wrapping_mul(1664525).wrapping_add(1013904223);
            (state >> 8) as f32 / 16777216.
        };
        for k in 0..4000 {
            let half = Vec3::new(random(), random(), random()) * 3. + Vec3::splat(0.01);
            let rot = Quat::from_euler(
                EulerRot::YXZ,
                random() * std::f32::consts::TAU,
                random() * 3.,
                random() * std::f32::consts::TAU,
            );
            let d = (Vec3::new(random(), random(), random()) - Vec3::splat(0.5)) * 230.;
            let axis = Vec2::from_angle(random() * std::f32::consts::TAU);
            let r = 0.03 + random() * 4.;
            let h = 0.01 + random() * 12.;
            let tree = Cylinder {
                axis: Vec2::ZERO,
                bottom: -h,
                top: h,
                radius: r,
            };
            let witness = Vec3::new(axis.x * r, h, axis.y * r);
            let corner = rot * (half * Vec3::new(1., -1., 1.));
            let start = witness - corner - random() * d;
            let test = |a, v| Sweep::new(a, half, rot, v).intersects(tree);
            assert!(test(start, d), "missing corner {k}");
            assert!(test(start + d, -d), "reverse corner {k}");
            let n = Vec3::new(axis.x, random() * 1.8, axis.y).normalize();
            let support = witness.dot(n) + (rot.inverse() * n).abs().dot(half);
            let separated = n * (support + 0.001 - d.dot(n).min(0.));
            assert!(!test(separated, d), "spurious hit {k}");
        }
    }
}
