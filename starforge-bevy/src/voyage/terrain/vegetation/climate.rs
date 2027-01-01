//! Continuous growing conditions in geographic coordinates. Boundaries are
//! ecotones: a dry woodland can carry grass, shrub and isolated trees from
//! both neighbours. Local windthrow and moisture vary within a biome.
use super::*;

#[derive(Clone, Copy)]
pub(in crate::voyage::terrain) struct Climate {
    grassland: f32,
    dry: f32,
    treeline: f32,
    tropical: f32,
    boreal: f32,
    mediterranean: f32,
    growing: f32,
}

impl Climate {
    pub(in crate::voyage::terrain) fn at(lat: f64, lon: f64) -> Self {
        let band = |x: f64, a: f64, b: f64, edge: f64| {
            smooth(((x - a) / edge) as f32) * smooth(((b - x) / edge) as f32)
        };
        let region =
            |south, north, west, east| band(lat, south, north, 5.) * band(lon, west, east, 6.);
        let latitude = lat.abs() as f32;
        // Continental interiors, rain shadows and dry subtropical belts.
        let desert = region(13., 37., -21., 60.) // Sahara and Arabia
            .max(region(-34., -17., 115., 148.))
            .max(region(-30., -12., -79., -66.))
            .max(region(25., 39., -121., -100.))
            .max(region(36., 48., 78., 114.))
            .max(region(-32., -14., 8., 28.));
        let grassland = region(36., 56., 38., 125.)
            .max(region(29., 54., -112., -94.))
            .max(region(-48., -29., -74., -51.))
            .max(region(-23., -5., -56., -39.))
            .max(region(-29., -5., 12., 45.))
            .max(region(5., 20., -20., 42.));
        let mediterranean = region(30., 49., -12., 42.)
            .max(region(-39., -27., 112., 154.))
            .max(region(31., 44., -128., -115.));
        let tropical = 1. - smooth((latitude - 8.) / 14.);
        let boreal = smooth((latitude - 45.) / 14.);
        // Maritime tundra has a short growing season. Fade out before the
        // end of the scatter lattice, including on low Antarctic coasts.
        let growing = if lat < 0. {
            1. - smooth((latitude - 54.) / 8.)
        } else {
            1. - smooth((latitude - 65.) / 6.)
        };
        let dry = (0.24 - tropical * 0.19
            + 0.30 * grassland
            + 0.39 * mediterranean
            + 0.74 * desert
            + 0.08 * band(lat.abs(), 14., 35., 8.))
        .min(1.);
        let maritime = region(-52., -37., 156., 180.).max(region(-59., -42., -84., -60.));
        let treeline = 3450.
            - maritime * 1020.
            - 1110. * smooth((latitude - 20.) / 22.)
            - 2410. * smooth((latitude - 43.) / 26.);
        Self {
            grassland,
            dry,
            treeline,
            tropical,
            boreal,
            mediterranean,
            growing,
        }
    }

    pub(in crate::voyage::terrain) fn aridity(self, world: DVec3, y: f32) -> f32 {
        let regional = noise(world / 34_100.) as f32;
        let rain = noise(world / 840.) as f32;
        // Even the wettest noise sample in an arid interior cannot
        // produce grassland without orographic relief.
        let variation = 1. - 0.8 * smooth((self.dry - 0.69) / 0.31);
        (self.dry + (regional * 0.12 + rain * 0.09) * variation - smooth(y / 2400.) * 0.09)
            .clamp(0., 1.)
    }

    /// Rainfall noise contributes at most 0.12 + 0.09. Skip both
    /// samples where even that maximum cannot affect floodplain or dune weights.
    pub(in crate::voyage::terrain) fn dune_aridity(self, world: DVec3, y: f32) -> f32 {
        if self.dry < 0.329 {
            0.
        } else {
            self.aridity(world, y)
        }
    }

    pub(in crate::voyage::terrain) fn ground_tint(self, world: DVec3, y: f32, dry: f32) -> Vec3 {
        let straw = smooth((dry - 0.26) / 0.47) * (1. - 0.38 * self.mediterranean);
        let alpine = smooth((y - self.treeline + 430.) / 570.);
        let tint = Vec3::ONE
            .lerp(Vec3::new(0.66, 0.82, 0.77), self.tropical)
            .lerp(Vec3::new(0.67, 0.77, 1.02), self.boreal)
            .lerp(Vec3::new(1.84, 0.97, 0.78), straw)
            .lerp(Vec3::new(1.27, 0.86, 1.15), alpine);
        // Different mixes of coarse straw, green regrowth and moss are
        // stable in geography, even after the grass draw has faded out.
        let patch = noise(world / 37.) as f32;
        let speckle = Vec3::new(1. + 0.24 * patch, 1. + 0.073 * patch, 1. - 0.18 * patch);
        let lichen = Vec3::new(1.46, 0.66, 1.36);
        Vec3::ONE.lerp(
            lichen.lerp(tint * speckle, self.growing),
            smooth((y - 4.) / 10.),
        )
    }

    fn forest(self, y: f32) -> f32 {
        smooth((self.treeline - y) / 520.) * smooth((y - 4.) / 10.)
    }

    fn stand(self, world: DVec3) -> f32 {
        // Open steppe carries narrow groves, boreal forest breaks into
        // islands, and rainforest has a nearly continuous upper canopy.
        // A shared field shapes both actual stands and the terrain tint.
        // Blend fixed fields, never their frequencies: varying the
        // period with latitude would stretch million-metre coordinates.
        let belt = |a, b| noise(world / a) as f32 + 0.59 * noise(world / b) as f32;
        let conifers = smooth((self.boreal - 0.28) / 0.42);
        let woodland = if conifers <= 0. {
            belt(163., 46.)
        } else if conifers >= 1. {
            belt(123., 37.)
        } else {
            belt(163., 46.).lerp(belt(123., 37.), conifers)
        };
        let opening = noise(world / 19.) as f32;
        let bank = woodland + 0.19 * opening;
        let wet = self.tropical;
        let gaps = 1. - (0.92 - 0.63 * wet) * smooth((opening - 0.24) / 0.43);
        let wood = gaps * smooth((bank + 0.43 + 0.09 * self.boreal + 0.41 * wet) * 1.31);
        let gallery = smooth((bank - 0.185) / 0.47) * smooth((0.48 - opening) / 0.56);
        wood.lerp(0.011 + 0.27 * gallery, self.grassland)
    }

    pub(super) fn density(self, world: DVec3) -> f32 {
        // In the driest interiors the two rainfall terms can subtract
        // at most 0.043, elevation at most 0.09. Even this lower bound
        // is above the tree drought cutoff of 0.86. Avoid three stand
        // noise samples and an elevation survey for every candidate.
        if self.dry >= 0.999 || self.growing == 0. || self.treeline <= 4. {
            return 0.;
        }
        (0.014 + 0.147 * self.boreal) * (1. - self.grassland)
            + (0.956 - 0.086 * self.tropical - 0.285 * self.boreal) * self.stand(world)
    }

    pub(super) fn suitability(self, dry: f32, y: f32) -> f32 {
        let water = 1. - smooth((dry - 0.45) / 0.41);
        water * self.forest(y) * self.growing
    }

    pub(in crate::voyage::terrain) fn canopy(self, world: DVec3, y: f32, dry: f32) -> f32 {
        let habitat = self.suitability(dry, y);
        if habitat <= 0. {
            0.
        } else {
            self.density(world) * habitat
        }
    }

    pub(super) fn species(self, y: f32, dry: f32, gene: f32) -> Species {
        use Species::*;
        let cold = self.boreal.max(smooth((y - self.treeline + 1270.) / 1060.));
        if gene < cold {
            return if gene < cold * 0.65 { Spruce } else { Larch };
        }
        let roll = (gene - cold) / (1. - cold).max(0.001);
        if dry > 0.68 || (self.tropical > 0.34 && self.grassland > 0.41) {
            Acacia
        } else if self.mediterranean > 0.34 && roll < 0.81 {
            if roll < 0.23 { Cypress } else { StonePine }
        } else if self.tropical > 0.48 && dry < 0.42 {
            if roll < 0.16 { Kapok } else { Fig }
        } else if roll < 0.17 {
            Aspen
        } else if roll < 0.35 {
            Spruce
        } else {
            Oak
        }
    }

    pub(super) fn grass(self, y: f32, dry: f32, shade: f32) -> f32 {
        let rain = 1. - smooth((dry - 0.62) / 0.34);
        let light = 1. - shade * 0.62;
        let alpine = smooth((self.treeline + 690. - y) / 750.);
        (0.79 + 0.32 * self.grassland + 0.11 * self.tropical) * rain * light * alpine * self.growing
    }

    pub(super) fn scrub(self, y: f32, dry: f32) -> f32 {
        let drought = 1. - 0.88 * smooth((dry - 0.69) / 0.29);
        let heath = smooth((self.treeline + 370. - y) / 460.);
        drought * heath * (1. - 0.68 * self.grassland) * self.growing
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejected_desert_stands_cannot_reach_the_rainfall_threshold() {
        let mut desert = Climate::at(24., 15.);
        assert!(desert.dry >= 0.999);
        for dry in [1., 0.999] {
            desert.dry = dry;
            let wettest = dry - 0.21 * (1. - 0.8 * smooth((dry - 0.69) / 0.31)) - 0.09;
            assert_eq!(desert.suitability(wettest, 1500.), 0.);
            assert_eq!(desert.density(DVec3::ONE), 0.);
        }
    }
    #[test]
    fn frozen_lowlands_thin_out_before_the_last_scatter_row() {
        for lat in [-83., -63., 71.5, 87.] {
            let climate = Climate::at(lat, 30.);
            assert_eq!(climate.canopy(DVec3::ZERO, 15., 0.2), 0.);
            assert_eq!(climate.grass(15., 0.2, 0.), 0.);
            assert_eq!(climate.scrub(15., 0.2), 0.);
        }
        for start in [-54., 65.] {
            let mut last = 1.;
            for i in 0..=80 {
                let lat = start + (i as f64 * 0.1) * f64::signum(start);
                let value = Climate::at(lat, 30.).growing;
                assert!(value <= last && last - value < 0.026);
                last = value;
            }
            assert_eq!(last, 0.);
        }
    }

    #[test]
    fn skipping_rainfall_samples_preserves_floodplain_and_dune_weights() {
        for lat in (-90..=90).step_by(5) {
            for lon in (-180..=180).step_by(5) {
                let (lat, lon) = (f64::from(lat), f64::from(lon));
                let climate = Climate::at(lat, lon);
                let p = nav::normal(lat, lon) * BODIES[2].radius;
                for h in [120., 1370., 2900.] {
                    assert_eq!(
                        climate.dune_aridity(p, h).max(0.54),
                        climate.aridity(p, h).max(0.54)
                    );
                }
            }
        }
    }

    #[test]
    fn continental_biomes_have_distinct_canopies_and_ground_cover() {
        let w = DVec3::ZERO;
        let amazon = Climate::at(-3., -62.);
        let steppe = Climate::at(48.3, 118.3);
        let desert = Climate::at(24., 15.);
        let taiga = Climate::at(61., 85.);
        let coast = Climate::at(42.375, 8.639);
        assert!(amazon.aridity(w, 100.) < 0.2);
        assert!(desert.aridity(w, 100.) > 0.85);
        assert!(steppe.grass(670., 0.52, 0.) > 0.95);
        assert_eq!(desert.canopy(w, 100., desert.aridity(w, 100.)), 0.);
        assert_eq!(taiga.canopy(w, 2300., taiga.aridity(w, 2300.)), 0.);
        assert_eq!(taiga.species(150., 0.25, 0.42), Species::Spruce);
        assert_eq!(amazon.species(100., 0.08, 0.42), Species::Fig);
        assert_eq!(coast.species(70., 0.63, 0.42), Species::StonePine);
        assert!(
            steppe.ground_tint(w, 600., steppe.aridity(w, 600.)).x
                > amazon.ground_tint(w, 600., amazon.aridity(w, 600.)).x
        );
    }
}
