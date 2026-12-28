//! Saturn's annulus in the low-resolution image-based lighting probe.
//! Integrate radial strips when the ring asset arrives. Resolved gaps stay
//! transparent, narrower ones transmit their average fraction of light.
use super::super::planets::{INNER, OUTER, POLAR};
use bevy::prelude::*;

const STRIPS: usize = 128;

#[derive(Clone, Copy, Default)]
struct Strip {
    ice: Vec3,
    clear: Vec4,
}

impl Strip {
    fn opacity(self, mu: f32) -> f32 {
        let [a, b, c, d] = self.clear.to_array();
        let t = if mu < 0.25 {
            a.lerp(b, ((mu - 0.11) / 0.14).max(0.))
        } else if mu < 0.5 {
            b.lerp(c, (mu - 0.25) * 4.)
        } else {
            c.lerp(d, (mu - 0.5) * 2.)
        };
        (1. - t).clamp(0., 1.)
    }
}

pub(super) struct Rings(Box<[Strip]>);

impl Rings {
    pub(super) fn from_image(image: &Image) -> Option<Self> {
        let width = image.width() as usize;
        if width < STRIPS || !width.is_multiple_of(STRIPS) {
            return None;
        }
        let row = image.data.as_ref()?.get(..4 * width)?;
        let group = width / STRIPS;
        let strips = row
            .chunks_exact(group * 4)
            .map(|chunk| {
                let mut strip = Strip::default();
                for &[r, g, b, a] in chunk.as_chunks::<4>().0 {
                    let ice = Vec3::new(f32::from(r), f32::from(g), f32::from(b)) / 255.;
                    strip.ice += ice * ice;
                    let clear = 1. - f32::from(a) / 255.;
                    // The four slant paths used by globe.wesl::ring_coverage.
                    strip.clear +=
                        Vec4::new(clear.powf(1. / 0.11), clear.powi(4), clear * clear, clear);
                }
                strip.ice /= group as f32;
                strip.clear /= group as f32;
                strip
            })
            .collect();
        Some(Self(strips))
    }

    fn sample(&self, r: f32) -> Strip {
        let u =
            ((r - INNER) / (OUTER - INNER) * STRIPS as f32 - 0.5).clamp(0., (STRIPS - 1) as f32);
        let i = u as usize;
        let a = self.0[i];
        let b = self.0[(i + 1).min(STRIPS - 1)];
        Strip {
            ice: a.ice.lerp(b.ice, u.fract()),
            clear: a.clear.lerp(b.clear, u.fract()),
        }
    }

    // Ray and positions are in the planet's equatorial frame. A finite
    // limit clips the occulted arc behind the surface of the planet.
    fn crossing(&self, eye: Vec3, dir: Vec3, limit: f32) -> Option<(Vec3, Strip)> {
        if dir.y.abs() < 1e-5 {
            return None;
        }
        let t = -eye.y / dir.y;
        if t <= 0. || t >= limit {
            return None;
        }
        let point = eye + t * dir;
        let r = point.length();
        (INNER..OUTER).contains(&r).then(|| (point, self.sample(r)))
    }

    pub(super) fn sunlight(&self, point: Vec3, sun: Vec3) -> f32 {
        self.crossing(point, sun, f32::INFINITY)
            .map_or(1., |(_, s)| 1. - 0.9 * s.opacity(sun.y.abs()))
    }

    pub(super) fn composite(
        &self,
        background: Vec3,
        eye: Vec3,
        ray: Vec3,
        limit: f32,
        sun: Vec3,
    ) -> Vec3 {
        let Some((point, strip)) = self.crossing(eye, ray, limit) else {
            return background;
        };
        // Project the Sun ray against the oblate globe. Widen the shadow
        // edge to the angular resolution of the reflection cube.
        let axis = sun.with_y(sun.y / POLAR[6]).normalize();
        let closest = point - axis * point.dot(axis).min(0.);
        let visible = ((closest.length() - 0.97) / 0.06).clamp(0., 1.);
        let mu = ray.y.abs().max(0.11);
        let incidence = sun.y.abs().max(0.015);
        let phase = -ray.dot(sun);
        let front = (0.5 - ray.y * sun.y / 0.024).clamp(0., 1.);
        let reflected = (0.85 + 0.45 * phase) * incidence / (incidence + mu);
        let transmitted =
            strip.clear.w.powf(1.19 / (incidence + mu)) * (0.60 + 1.21 * (-phase).max(0.).powi(6));
        let scatter = transmitted.lerp(reflected, front) * (sun.y.abs() / 0.08).min(1.);
        let fill = (0.034 + 0.044 * point.dot(sun).max(0.)) / point.length_squared();
        let ice =
            strip.ice * (Vec3::new(1., 0.89, 0.74) * fill + visible * scatter) * super::DAYLIGHT;
        background.lerp(ice, strip.opacity(mu))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_shadow_and_reflected_cassini_division_share_the_globe_texture() {
        let fields = super::super::super::planets::ring_fields(false).unwrap();
        let rings = Rings::from_image(&fields).unwrap();
        let light = Vec3::new(1., 0.45, 0.).normalize();
        let shine = |x: f32, limit: f32| {
            rings
                .composite(Vec3::ZERO, Vec3::new(x, 2., 0.), Vec3::NEG_Y, limit, light)
                .length()
        };
        assert!(shine(1.72, 3.) > shine(1.94, 3.) * 2.);
        assert!(shine(2.10, 3.) > shine(1.94, 3.));
        assert!(shine(1.72, 3.) > shine(-1.72, 3.) * 5.);
        assert_eq!(shine(1.72, 1.), 0.);
        assert_eq!(shine(2.42, 3.), 0.);
        let through = |x: f32| rings.sunlight(Vec3::X * x - light, light);
        assert!(through(1.94) > through(1.72) + 0.35);
        assert_eq!(through(2.6), 1.);
    }
}
