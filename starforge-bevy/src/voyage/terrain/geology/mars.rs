//! Martian surface materials. Reuse every relief sample from the height
//! solve, including the phases of the asymmetric dunes and yardangs.
//! A colour change must not rebuild a different landing surface.
use super::*;

pub(super) struct Scarp {
    face: f64,
    toe: f64,
    crest: f64,
    bench: f64,
    channel: f64,
}

impl Scarp {
    pub(super) fn from_profile(wall: f64, block: f64, terrace: f64, seam: f64, crest: f64) -> Self {
        // The middle of each smooth step is a steep exposure. The two
        // scar levels have disjoint supports, so their sum stays in [0,1].
        let step = 4. * (block * (1. - block) + terrace * (1. - terrace));
        let face = wall + (1. - wall) * step;
        let toe = (1. - block) * (1. - 0.82 * face);
        let channel = rise(0.14, 0.68, seam.abs());
        Self {
            face,
            toe,
            crest,
            bench: block * (1. - terrace) * (1. - face),
            channel,
        }
    }

    /// Dust veneers collect at the foot of scarps and in incised hollows.
    /// Wind strips the raised cores of yardangs. The lee side of an
    /// active dune retains lighter fines below the break in slope.
    pub(super) fn deposition(
        &self,
        dust: f64,
        shield: f64,
        phase: f64,
        ripple: f64,
        field: f64,
    ) -> f64 {
        let t = phase - phase.floor();
        let lee = rise(0.68, 0.79, t) * (1. - rise(0.83, 1., t));
        let flow = (dust * (0.90 + 0.22 * lee + 0.11 * ripple) + 0.06 * field).clamp(0., 1.);
        let trap = 0.27 * self.toe + 0.16 * self.channel + 0.11 * self.bench;
        let mobile = flow + (1. - flow) * trap;
        let scour = (1. - 0.71 * self.face) * (1. - 0.53 * self.crest * (1. - flow));
        mobile * scour * (1. - 0.86 * shield)
    }

    pub(super) fn frost(&self, north: f64, sill: f64, field: f64, warp: f64, grain: f64) -> f64 {
        if north.abs() < 0.97 {
            return 0.;
        }
        // Two different residual caps. Wind-scoured dust bands are
        // exposed along slopes and around the margins of the sheets.
        let edge =
            north.abs() + 0.0014 * sill + 0.00062 * field + 0.00041 * warp - 0.00027 * self.face;
        let extent = if north > 0. {
            rise(0.983, 0.996, edge)
        } else {
            rise(0.994, 0.999, edge)
        };
        let exposed = (0.44 * self.face + 0.16 * self.crest)
            * rise(-0.41, 0.37, 0.75 * warp - 0.21 * field + 0.12 * grain);
        extent * (1. - exposed * (1. - 0.84 * extent))
    }

    pub(super) fn reflectance(
        &self,
        sand: f64,
        shield: f64,
        dune: f64,
        flutes: f64,
        warp: f64,
        grain: f64,
    ) -> f64 {
        // Volcanic clinker and erosion-resistant caps darken the lows
        // in a dust streak. A pale exposed bench can cut across both.
        let clinker = shield * rise(-0.44, 0.27, 0.66 * warp + 0.43 * flutes - 0.12 * grain);
        let slab = 0.955 + 0.16 * self.bench
            - 0.079 * self.crest
            - 0.093 * self.face
            - 0.087 * self.channel
            - 0.21 * clinker;
        let fines = 1.315 + 0.078 * dune + 0.071 * self.toe - 0.061 * grain;
        slab.lerp(fines, sand)
    }
}

/// Endmember ratios (G/R, B/R) for rock, sand and ice. Each vertex
/// retains actual colour and radiance for ground bounce. The fragment
/// shader inverts this 2x2 mix after interpolation, so brighter pixels
/// do not become sand, nor ice margins a spurious band of ripples.
pub(super) fn mixture(red: f64, sand: f64, ice: f64) -> Vec3 {
    let mobile = sand * (1. - ice);
    let green = 0.39 + 0.13 * mobile + 0.75 * ice;
    let blue = 0.28 - 0.04 * mobile + 1.08 * ice;
    // Round only the final pigment channels. The inverse magnifies
    // differences between green and blue on bright, nearly pure ice.
    let r = red.lerp(1.54, ice);
    Vec3::new(r as f32, (r * green) as f32, (r * blue) as f32)
}

// Mirror the red-normalized inverse in strata.wesl. Interpolating
// across a coarse/fine edge must preserve mixtures of two pure phases.
pub(super) fn cover(rgb: Vec3) -> Vec2 {
    let ratio = Vec2::new(rgb.y, rgb.z) / rgb.x.max(1e-6) - Vec2::new(0.39, 0.28);
    Vec2::new(
        ratio.dot(Vec2::new(1.08, -0.75)),
        ratio.dot(Vec2::new(0.04, 0.13)),
    ) / 0.1704
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ice_and_sand_do_not_alias_through_interpolation_or_grain_tint() {
        for i in 0..=64 {
            let sand = f64::from(i) / 64.;
            for j in 0..=64 {
                let frost = f64::from(j) / 64.;
                let expected = Vec2::new((sand * (1. - frost)) as f32, frost as f32);
                let actual = cover(mixture(0.55 + 0.9 * sand, sand, frost) * (0.43 + frost as f32));
                assert!(actual.distance(expected) < 2e-6);
            }
            let bare = mixture(0.65, 0., 0.);
            let ice = mixture(1.44, 0., 1.);
            let mixed = bare.lerp(ice, sand as f32);
            assert!(cover(mixed).x.abs() < 2e-6);
        }
    }

    #[test]
    fn active_dunes_carry_a_continuous_lee_deposit_and_a_scoured_crest() {
        let flat = Scarp::from_profile(0., 0., 0., 0., 0.);
        let ridge = Scarp::from_profile(0., 0., 0., 0., 1.);
        let deposit = |s: &Scarp, t| s.deposition(0.45, 0., t, 0., 0.);
        let lee = deposit(&flat, 0.80);
        assert!(lee > deposit(&flat, 0.44) + 0.05);
        assert!(lee > deposit(&ridge, 0.80) + 0.1);
        assert!(flat.deposition(0.45, 1., 0.8, 0., 0.) < lee * 0.16);
        for cycle in [-92000., -1., 0., 1., 73000.] {
            assert!((deposit(&flat, cycle - 1e-6) - deposit(&flat, cycle + 1e-6)).abs() < 1e-8);
        }
    }

    #[test]
    fn gear_and_boot_queries_keep_the_full_relief_without_the_material_pass() {
        for y in -30..=30 {
            for x in -45..=45 {
                let n = nav::normal(f64::from(y) * 3., f64::from(x) * 4.);
                let colour = super::super::mars(n, n * BODIES[4].radius, map::region(4, n));
                assert_eq!(
                    super::super::mars_height(n).to_bits(),
                    colour.land.to_bits()
                );
            }
        }
    }

    #[test]
    fn martian_surveys_separate_ash_dunes_and_polar_ice() {
        let at = |lat, lon| {
            let n = nav::normal(lat, lon);
            let (p, _) = super::super::mars(n, n * BODIES[4].radius, map::region(4, n)).pigment();
            cover(Vec3::from_slice(&p))
        };
        let summit = at(18.65, -133.8);
        let trough = at(-13.6, -69.7);
        let cap = at(84., -32.);
        assert!(summit.x < 0.1 && summit.y.abs() < 1e-5);
        assert!(trough.x > 0.5 && trough.y.abs() < 1e-5);
        assert!(cap.y > 0.85 && cap.x < 0.1);
        for lat in [-89.9, -81.4, -13.6, 0., 43., 80., 89.9] {
            assert!(at(lat, -180.).distance(at(lat, 180.)) < 0.0001);
        }
    }
}
