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
        let dry = (0.24 - tropical * 0.19
            + 0.30 * grassland
            + 0.39 * mediterranean
            + 0.74 * desert
            + 0.08 * band(lat.abs(), 14., 35., 8.))
        .min(1.);
        let treeline =
            3450. - 1110. * smooth((latitude - 20.) / 22.) - 2410. * smooth((latitude - 43.) / 26.);
        Self {
            grassland,
            dry,
            treeline,
            tropical,
            boreal,
            mediterranean,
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

    pub(in crate::voyage::terrain) fn ground_tint(self, world: DVec3, y: f32) -> Vec3 {
        let dry = self.aridity(world, y);
        let straw = smooth((dry - 0.26) / 0.47);
        let alpine = smooth((y - self.treeline + 430.) / 570.);
        let tint = Vec3::ONE
            .lerp(Vec3::new(0.66, 0.82, 0.77), self.tropical)
            .lerp(Vec3::new(0.67, 0.77, 1.02), self.boreal)
            .lerp(Vec3::new(1.84, 0.97, 0.78), straw)
            .lerp(Vec3::new(1.27, 0.86, 1.15), alpine);
        let patch = noise(world / 37.) as f32;
        Vec3::ONE.lerp(tint * (1. + patch * 0.16), smooth((y - 4.) / 10.))
    }

    fn forest(self, y: f32) -> f32 {
        smooth((self.treeline - y) / 520.) * smooth((y - 4.) / 10.)
    }

    fn stand(self, world: DVec3) -> f32 {
        let patch = noise(world / 126.) as f32 + 0.57 * noise(world / 38.) as f32;
        let opening = noise(world / 17.) as f32;
        let gaps = 1. - 0.86 * smooth((opening - 0.25) / 0.38);
        gaps * smooth((patch + 0.49 + self.tropical * 0.32) * 1.14)
    }

    pub(super) fn density(self, world: DVec3) -> f32 {
        (0.04 + 0.94 * self.stand(world)) * (1. - 0.935 * self.grassland)
    }

    pub(super) fn suitability(self, dry: f32, y: f32) -> f32 {
        let water = 1. - smooth((dry - 0.45) / 0.41);
        water * self.forest(y)
    }

    pub(in crate::voyage::terrain) fn canopy(self, world: DVec3, y: f32) -> f32 {
        self.density(world) * self.suitability(self.aridity(world, y), y)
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
        (0.79 + 0.32 * self.grassland + 0.11 * self.tropical) * rain * light * alpine
    }

    pub(super) fn scrub(self, y: f32, dry: f32) -> f32 {
        let drought = 1. - 0.88 * smooth((dry - 0.69) / 0.29);
        let heath = smooth((self.treeline + 370. - y) / 460.);
        drought * heath * (1. - 0.68 * self.grassland)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
        assert_eq!(desert.canopy(w, 100.), 0.);
        assert_eq!(taiga.canopy(w, 2300.), 0.);
        assert_eq!(taiga.species(150., 0.25, 0.42), Species::Spruce);
        assert_eq!(amazon.species(100., 0.08, 0.42), Species::Fig);
        assert_eq!(coast.species(70., 0.63, 0.42), Species::StonePine);
        assert!(steppe.ground_tint(w, 600.).x > amazon.ground_tint(w, 600.).x);
    }
}
