//! Simple craters below the DEM footprint. Probe one jittered centre per
//! scale. Neither a nearest-neighbour search nor a longitude chart is needed.
use super::*;

#[derive(Default)]
pub(super) struct Impact {
    pub level: f64,
    pub ejecta: f64,
}

impl Impact {
    // The sphere cuts a thin slab of candidate centres. Project the offset
    // onto the tangent plane, taper the strength through the slab, and sample
    // a compact bowl and rim. With at most 0.14 jitter per coordinate the
    // nearest cell face is 0.36 away. The whole profile fits inside it:
    // sqrt((1.46 * 0.210)^2 + 0.18^2) < 0.36. No cut rims on cell borders.
    #[inline(always)]
    fn add(&mut self, p: DVec3, n: DVec3, span: f64, moon: bool) {
        let q = p * span.recip();
        let (i, delta) = lattice(q + DVec3::new(0.37, -0.16, 0.28));
        let seed = hash(i);
        let jitter = |shift: u32| f64::from((seed >> shift) & 63) * (0.28 / 63.) - 0.14;
        let d = delta - DVec3::new(jitter(0), jitter(6), jitter(12));
        let radial = d.dot(n);
        let r = 0.074 + f64::from((seed >> 18) & 255) * (0.136 / 255.);
        let d2 = d.length_squared() - radial * radial;
        if (radial.abs() >= 0.18) | (d2 >= (1.46 * r).powi(2)) {
            return;
        }
        let t = d2.max(0.).sqrt() / r;
        let age = f64::from(seed >> 26) / 63.;
        self.excavate(q, span * r, t, radial.abs(), age, moon);
    }

    // Keep the more expensive shape evaluation out of the unrolled
    // empty-space tests. It runs only inside an ejecta blanket.
    #[inline(never)]
    fn excavate(&mut self, q: DVec3, radius: f64, t: f64, radial: f64, age: f64, moon: bool) {
        // Old floors fill before the rim is erased. Mercury's intercrater
        // lava plains bury more of these relics. The smallest pits at both
        // sites are quickly gardened by subsequent impacts.
        let gardening = rise(0.3, 7., radius);
        let fresh = (1. - age * age) * (0.57 + 0.43 * gardening);
        let exposure = 1. - rise(0.108, 0.18, radial);
        // Newly excavated rims are higher and narrower. The same angular
        // irregularities stain the ejecta.
        let breccia = texture(q * 16.);
        let x = t + 0.051 * breccia;
        let infill = (1. - fresh) * if moon { 0.65 } else { 0.91 };
        let bowl = (1. - rise(0.08, 1.018, x)).min(1. - infill);
        let rim = 1. - rise(0., 0.35 - 0.15 * fresh, (x - 0.993).abs());
        let blanket = 1. - rise(0.02, 0.408, (x - 1.).abs());
        let strength = exposure * (0.28 + 0.72 * fresh);
        let relief = -0.301 * bowl + 0.054 * rim + 0.018 * blanket * (1. + breccia);
        self.level += radius * strength * relief;
        self.ejecta += strength * (blanket * (0.83 + 0.51 * breccia) - 0.25 * bowl);
    }
}

pub(super) fn field(p: DVec3, n: DVec3, moon: bool) -> Impact {
    let mut impact = Impact::default();
    // Stagger and rotate the two sets so smaller craters do not recur
    // along the same parallels as the larger ones. Rotate normals too.
    for span in [8830., 712., 60.] {
        impact.add(p, n, span, moon);
    }
    if moon {
        impact.add(p, n, 5.4, true);
    }
    let p = turn(p);
    let n = turn(n);
    for span in [2470., 213., 18.] {
        impact.add(p, n, span, moon);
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
            impact.add((centre + DVec3::X * t * 0.074) * span, DVec3::Y, span, moon);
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
}
