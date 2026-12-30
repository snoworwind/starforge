//! Simple craters below the DEM footprint. Probe one jittered centre per
//! scale. Neither a nearest-neighbour search nor a longitude chart is needed.
use super::*;

#[derive(Default)]
pub(super) struct Impact {
    pub level: f64,
    // The compact ejecta blanket. Material outside this support
    // is optically visible but too thin to move a landing foot.
    pub ejecta: f64,
    pub rays: f64,
    pub debris: f64,
    pub melt: f64,
}

// Distances in crater radii, except CELL_FADE which is in cells.
// At the largest permitted jitter the nearest cell wall is 0.36 away.
const CELL_FADE: f64 = 0.357;
const BLANKET: f64 = 1.46;

fn reach(moon: bool) -> f64 {
    if moon { 3.65 } else { 2.75 }
}

impl Impact {
    // The sphere cuts a thin slab of candidate centres. Project the offset
    // onto the tangent plane, taper the strength through the slab, and sample
    // a compact bowl and rim. With at most 0.14 jitter per coordinate the
    // nearest cell face is 0.36 away. The whole profile fits inside it:
    // sqrt((1.46 * 0.210)^2 + 0.18^2) < 0.357. No cut rims on cell borders.
    #[inline(always)]
    fn add<const OPTICS: bool>(&mut self, p: DVec3, n: DVec3, span: f64, moon: bool) {
        let q = p * span.recip();
        let (i, delta) = lattice(q + DVec3::new(0.37, -0.16, 0.28));
        let seed = hash(i);
        let jitter = |shift: u32| f64::from((seed >> shift) & 63) * (0.28 / 63.) - 0.14;
        let d = delta - DVec3::new(jitter(0), jitter(6), jitter(12));
        let radial = d.dot(n);
        let r = 0.074 + f64::from((seed >> 18) & 255) * (0.136 / 255.);
        let d2 = d.length_squared() - radial * radial;
        // Include a translucent apron beyond the raised lip. A spherical
        // fade ensures even the longest filaments end inside their cell.
        let span_radii = if OPTICS { reach(moon) } else { BLANKET };
        if (radial.abs() >= 0.18)
            | (d2 >= (span_radii * r).powi(2))
            | (OPTICS && d.length_squared() >= CELL_FADE * CELL_FADE)
        {
            return;
        }
        let t = d2.max(0.).sqrt() / r;
        let age = f64::from(seed >> 26) / 63.;
        let radius = span * r;
        let fresh = (1. - age * age) * (0.57 + 0.43 * rise(0.3, 7., radius));
        let exposure = 1. - rise(0.108, 0.18, radial.abs());
        if !OPTICS || d2 < (BLANKET * r).powi(2) {
            self.excavate::<OPTICS>(q, radius, t, exposure, fresh, moon);
        }
        if OPTICS && t > 0.77 && radius > 1.35 {
            let direction = (d - n * radial) / (t * r);
            let strength = exposure
                * fresh
                * fresh
                * (1. - rise(0.054, CELL_FADE * CELL_FADE, d.length_squared()));
            let deposit = strength * rays(q, direction, t, radius, moon);
            self.rays += (1. - self.rays) * deposit;
        }
    }

    // Keep the more expensive shape evaluation out of the unrolled
    // empty-space tests. It runs only inside an ejecta blanket.
    #[inline(never)]
    fn excavate<const OPTICS: bool>(
        &mut self,
        q: DVec3,
        radius: f64,
        t: f64,
        exposure: f64,
        fresh: f64,
        moon: bool,
    ) {
        // Old floors fill before the rim is erased. Mercury's intercrater
        // lava plains bury more of these relics. The smallest pits at both
        // sites are quickly gardened by subsequent impacts.
        let breccia = texture(q * 16.);
        let x = t + 0.051 * breccia;
        let infill = (1. - fresh) * if moon { 0.65 } else { 0.91 };
        let bowl = (1. - rise(0.08, 1.018, x)).min(1. - infill);
        let rim = 1. - rise(0., 0.35 - 0.15 * fresh, (x - 0.993).abs());
        let blanket = 1. - rise(0.02, 0.408, (x - 1.).abs());
        let strength = exposure * (0.28 + 0.72 * fresh);
        let relief = -0.301 * bowl + 0.054 * rim + 0.018 * blanket * (1. + breccia);
        self.level += radius * strength * relief;
        if !OPTICS {
            return;
        }
        self.ejecta += strength * (blanket * (0.83 + 0.51 * breccia) - 0.25 * bowl);

        // Blocks slumped from the inner wall lie below a narrow band
        // of exposed bedrock. Impact melt ponds on the floor of larger
        // craters. Its optical contrast disappears as the floor fills in.
        let slump = rise(0.23, 0.69, x) * (1. - rise(0.67, 0.94, x));
        let rock = if radius > 1.8 {
            let cracks = texture(q * 53.7);
            0.5_f64.lerp(
                rise(-0.63, 0.54, 0.52 * breccia + cracks),
                rise(1.8, 5., radius),
            )
        } else {
            0.5
        };
        let clasts = (0.28 + 0.65 * rock) * rim + (0.18 + 0.73 * rock) * slump + 0.13 * blanket;
        let debris = exposure * fresh * clasts * (0.92 + 0.21 * breccia);
        self.debris += (1. - self.debris) * debris.min(1.);
        let melt = exposure * fresh * rise(3., 47., radius) * (1. - rise(0.21, 0.68, x));
        self.melt += (1. - self.melt) * melt;
    }
}

// Sample along a fan of trajectories, not a set of concentric rings.
// A body-fixed vector gives each crater its own azimuthal distribution.
// The smaller-scale term breaks individual rays as more dust is mixed
// in. No unwrapping or arbitrary azimuth at a geographical pole.
#[inline(never)]
fn rays(q: DVec3, direction: DVec3, t: f64, radius: f64, moon: bool) -> f64 {
    // Reduce angular detail on small pits at the 0.5 m landing pitch.
    let resolved = rise(1.35, 8., radius);
    let fan = texture(direction * 2.17 + q * 2.29);
    let plume = texture(turn(direction) * (3.4 + 8.5 * resolved + 1.27 * fan) + q * 8.3);
    let flecks = texture(direction * 5.6 + q * 56.7) * resolved;
    let breccia = 0.53 * fan + 0.54 * plume + 0.49 * flecks;
    let streak = rise(-0.21, 0.89, breccia);
    let filament = rise(-0.063, 0.79, plume + 0.32 * flecks);
    let skirt = rise(0.77, 1.09, t) * (1. - rise(1.23, reach(moon), t));
    skirt * rise(1.35, 4.1, radius) * (0.72 * streak + 0.28 * filament)
}

pub(super) fn field<const OPTICS: bool>(p: DVec3, n: DVec3, moon: bool) -> Impact {
    let mut impact = Impact::default();
    // Stagger and rotate the two sets so smaller craters do not recur
    // along the same parallels as the larger ones. Rotate normals too.
    for span in [8830., 712., 60.] {
        impact.add::<OPTICS>(p, n, span, moon);
    }
    if moon {
        impact.add::<OPTICS>(p, n, 5.4, true);
    }
    let p = turn(p);
    let n = turn(n);
    for span in [2470., 213., 18.] {
        impact.add::<OPTICS>(p, n, span, moon);
    }
    impact
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_simple_crater_has_a_bowl_bright_rim_and_finite_ejecta_blanket() {
        // Cell zero has seed zero, a fresh crater at the minimum jitter.
        let sample = |t: f64, span: f64, moon: bool| {
            let centre = DVec3::splat(-0.14) - DVec3::new(0.37, -0.16, 0.28);
            let mut impact = Impact::default();
            impact.add::<true>((centre + DVec3::X * t * 0.074) * span, DVec3::Y, span, moon);
            impact
        };
        let floor = sample(0., 100., true);
        let rim = sample(1., 100., true);
        let beyond = sample(1.5, 100., true);
        assert!(floor.level < -1.9 && floor.ejecta < 0.);
        assert!(rim.level > 0.2 && rim.ejecta > 0.);
        assert_eq!((beyond.level, beyond.ejecta), (0., 0.));
        let small = sample(0., 5., true).level;
        assert!(small > floor.level * 0.05);
        assert!(sample(0., 5., false).level > small);
    }

    #[test]
    fn exposed_wall_blocks_and_distal_rays_do_not_raise_the_surface() {
        let centre = DVec3::splat(-0.14) - DVec3::new(0.37, -0.16, 0.28);
        let at = |moon, t: f64, angle: f64| {
            let (u, v) = angle.sin_cos();
            let p = (centre + DVec3::new(u, 0., v) * (t * 0.074)) * 712.;
            let mut a = Impact::default();
            let mut b = Impact::default();
            a.add::<true>(p, DVec3::Y, 712., moon);
            b.add::<false>(p, DVec3::Y, 712., moon);
            assert_eq!(a.level.to_bits(), b.level.to_bits());
            a
        };
        let pool = at(true, 0., 0.);
        assert_eq!(pool.melt, 1.);
        assert_eq!(pool.debris, 0.);
        let mut dark = 0;
        let mut bright = 0;
        let mut outer = 0.;
        for k in 0..256 {
            let angle = TAU * f64::from(k) / 256.;
            let rim = at(true, 1., angle);
            assert!(rim.debris > 0.2 && rim.melt == 0.);
            let ray = at(true, 1.62, angle);
            assert_eq!((ray.level, ray.ejecta, ray.debris), (0., 0., 0.));
            dark += i32::from(ray.rays < 0.05);
            bright += i32::from(ray.rays > 0.31);
            outer += at(true, 3., angle).rays;
            assert_eq!(at(false, 3., angle).rays, 0.);
            assert_eq!(at(true, 3.65, angle).rays, 0.);
        }
        assert!(dark > 9 && bright > 9 && outer > 0.);
    }

    #[test]
    fn pigment_and_collision_share_one_profile_through_overlaps_and_poles() {
        for body in [0, 3] {
            for k in 0..=1024 {
                let y = f64::from(k) / 512. - 1.;
                let (u, v) = (f64::from(k) * 2.399963).sin_cos();
                let r = (1. - y * y).sqrt();
                let n = DVec3::new(r * u, y, r * v);
                let survey = sample(body, n);
                assert_eq!(survey.land.to_bits(), airless_height(body, n).to_bits());
                let ([red, green, blue, _], warp) = survey.pigment();
                assert!(warp.is_finite() && red > 0. && green > 0. && blue > 0.);
                // Also check the inverse used in the terrain fragment shader.
                let continuum = if body == 3 {
                    0.67 + 0.33 * blue / red
                } else {
                    0.60 + 0.38 * blue / red
                };
                let fresh = (green / red - continuum) / 0.042;
                assert!((-0.00002..=1.00002).contains(&fresh));
            }
        }
    }

    #[test]
    fn no_footprint_or_pigment_jump_at_an_impact_cell_face() {
        let shift = DVec3::new(0.37, -0.16, 0.28);
        for i in -4..=4 {
            let centre = DVec3::new(0.5, f64::from(i), 0.) - shift;
            for n in [DVec3::Y, DVec3::X, DVec3::ONE.normalize()] {
                for x in [-1e-6, 0., 1e-6] {
                    let mut a = Impact::default();
                    a.add::<true>((centre + x * DVec3::X) * 713., n, 713., true);
                    assert_eq!([a.level, a.rays, a.ejecta, a.debris, a.melt], [0.; 5]);
                }
            }
        }
    }
}
