//! Stable ray intersections and selective filtering for the reflected
//! silhouettes. Keep all distances in units of the observer radius.
use super::{Probe, SIZE, direction};
use bevy::prelude::*;

pub(super) struct SurfaceHit {
    pub(super) distance: f32,
    pub(super) globe: Vec3,
    pub(super) normal: Vec3,
}

pub(super) struct Horizon {
    pub(super) rim: f32,
    pub(super) surface: Option<SurfaceHit>,
}

impl Probe {
    // Only supersample texels straddling a planetary limb. A single
    // centre ray would pop between deep space and sunlit rock as soon as
    // the angular radius crosses the centre. The rotated pattern covers
    // eight distinct offsets along either cube axis.
    pub(super) fn pixel(&self, face: usize, u: f32, v: f32) -> Vec3 {
        let ray = direction(face, u, v);
        let hit = self.trace(ray);
        let pitch = 2. / SIZE as f32;
        if hit.rim.abs() > 0.81 * pitch {
            return self.light(ray, hit);
        }
        const PATTERN: [(f32, f32); 8] = [
            (1., -3.),
            (-1., 3.),
            (5., 1.),
            (-5., -1.),
            (-3., -7.),
            (3., 7.),
            (7., -5.),
            (-7., 5.),
        ];
        let mut sum = Vec3::ZERO;
        for (x, y) in PATTERN {
            sum += self.radiance(direction(face, u + x * pitch / 16., v + y * pitch / 16.));
        }
        sum * 0.125
    }

    pub(super) fn trace(&self, ray: Vec3) -> Horizon {
        // Intersect the same oblate spheroid as the visible planet. The
        // angle to its limb is measured after scaling along the spin axis.
        let flatten = crate::voyage::planets::POLAR[self.body].recip() - 1.;
        let pole = self.frame.row(1);
        let (eye, dir, scale) = if flatten > 0. {
            let origin = Vec3::Y + pole * (pole.y * flatten);
            let dir = ray + pole * (pole.dot(ray) * flatten);
            let scale = origin.length_recip();
            (origin * scale, dir * scale, scale)
        } else {
            (Vec3::Y, ray, 1.)
        };
        let radius = self.radius * scale;
        let inv_length = if flatten > 0. { dir.length_recip() } else { 1. };
        let unit = dir * inv_length;
        let cosine = eye.dot(unit);
        let limb2 = (1. - radius) * (1. + radius);
        let limb = limb2.max(0.).sqrt();
        // In a tilted ellipsoid the scaled radial components are nearly
        // parallel at long range. Drop the exactly radial term before the
        // transform to avoid subtracting two large cross products.
        let cross = if flatten > 0. && radius < 0.5 {
            let transverse = ray.with_y(0.);
            let scaled = transverse + pole * (pole.dot(transverse) * flatten);
            eye.cross(scaled) * (scale * inv_length)
        } else {
            eye.cross(unit)
        };
        let impact = cross.length();
        // sin(angle from nadir - angular radius). Unlike cos + limb,
        // this stays well-conditioned on small discs and preserves the
        // angular width of the optical filter at all viewing distances.
        let rim = if cosine <= 0. {
            impact * limb + cosine * radius
        } else {
            cosine + limb
        };
        let surface = if rim < 0. {
            let discriminant = if radius < 0.5 {
                (radius - impact) * (radius + impact)
            } else {
                cosine * cosine - limb2
            };
            let half = discriminant.max(0.).sqrt();
            // Rationalized near root avoids subtracting nearly equal
            // distances while walking a few metres above the surface.
            let distance = limb2.max(0.) / (-cosine + half) * inv_length;
            let globe = if radius < 0.5 {
                (unit.cross(cross) - unit * half).normalize_or_zero()
            } else {
                (eye + dir * distance).normalize_or_zero()
            };
            let normal = if flatten > 0. {
                (globe + pole * (globe.dot(pole) * flatten)).normalize_or_zero()
            } else {
                globe
            };
            Some(SurfaceHit {
                distance,
                globe,
                normal,
            })
        } else {
            None
        };
        Horizon { rim, surface }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voyage::{Position, planets::POLAR};
    use bevy::math::DVec3;

    #[test]
    fn trace_matches_double_precision_ellipsoid_over_the_poles_and_equator() {
        for body in [2, 3, 5, 6, 7, 8] {
            let mut p = Probe::new(Position::anchor(body), 0.);
            for tilt in [0., 0.45, 1.57] {
                p.frame = Mat3::from_rotation_x(tilt);
                let pole = p.frame.row(1).as_dvec3().normalize();
                let scale =
                    |v: DVec3| v + pole * (pole.dot(v) * (1. / f64::from(POLAR[body]) - 1.));
                let eye = scale(DVec3::Y);
                for radius in [0.0001, 0.03, 0.45, 0.95, 0.999] {
                    p.radius = radius;
                    for az in 0..12 {
                        let (s, c) = (az as f32 * std::f32::consts::TAU / 12.).sin_cos();
                        for ratio in [0., 0.5, 0.85, 0.96, 0.999, 1.001, 1.02] {
                            let r: f32 = radius * ratio;
                            let ray =
                                Vec3::new(r * c, -(1. - r * r).max(0.).sqrt(), r * s).normalize();
                            let hit = p.trace(ray);
                            let dir = scale(ray.as_dvec3());
                            let half = eye.dot(dir);
                            let disc = half * half
                                - dir.length_squared()
                                    * (eye.length_squared() - f64::from(radius).powi(2));
                            if disc.abs() < 2e-7 * f64::from(radius).powi(2) {
                                continue;
                            }
                            assert_eq!(
                                disc > 0.,
                                hit.surface.is_some(),
                                "{body} {tilt} {radius} {az} {ratio}"
                            );
                            if let Some(h) = hit.surface {
                                let distance = (-half - disc.sqrt()) / dir.length_squared();
                                let normal = scale(eye + distance * dir).normalize();
                                assert!((f64::from(h.distance) - distance).abs() < 1e-5);
                                assert!(
                                    h.normal.as_dvec3().distance(normal) < 0.0002,
                                    "{body} {tilt} {radius} {az} {ratio} expected {normal:?}, got {:?}",
                                    h.normal
                                );
                                assert!(h.globe.is_normalized());
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_distant_polar_disc_smaller_than_a_float_ulp_in_cosine_still_intersects() {
        let mut p = Probe::new(Position::anchor(3), 0.);
        p.radius = 0.00001;
        let ray = |ratio: f32| Vec3::new(ratio * 0.00001, -1., 0.).normalize();
        assert_eq!(ray(0.5).y, ray(1.2).y);
        let near = p.trace(ray(0.5)).surface.unwrap();
        assert!((near.normal.x - 0.5).abs() < 0.0001);
        assert!(p.trace(ray(1.2)).surface.is_none());
    }

    #[test]
    fn partial_coverage_tracks_a_dense_reference_better_than_the_centre_ray() {
        let mut p = Probe::new(Position::anchor(3), 0.);
        p.sun = Vec3::X;
        let mut raw = 0.;
        let mut filtered = 0.;
        let pitch = 2. / SIZE as f32;
        for i in 0..32 {
            let u = 0.49;
            let x = u + pitch * (i as f32 / 32. - 0.5);
            p.radius = x / (1. + x * x).sqrt();
            let mut reference = Vec3::ZERO;
            for y in 0..24 {
                for x in 0..24 {
                    let offset = |k| ((k as f32 + 0.5) / 24. - 0.5) * pitch;
                    reference += p.radiance(direction(3, u + offset(x), offset(y)));
                }
            }
            reference /= 576.;
            raw += reference.distance(p.radiance(direction(3, u, 0.)));
            filtered += reference.distance(p.pixel(3, u, 0.));
        }
        assert!(raw > 1. && filtered < raw * 0.28, "{raw} {filtered}");
    }
}
