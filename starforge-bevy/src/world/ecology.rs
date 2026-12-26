//! Continuous climate and relief for the home world. No local chunk coordinates
//! enter the field, including when it is sampled by an unloaded horizon tile.
use super::*;
use crate::planet_scale::smoothstep as ramp;
use ids::*;

// A low frequency mantle field on the unit sphere, shared by terrain,
// chart borders, and both orbital resolutions. Keep the starting basin.
fn continental_height(x: f32, z: f32, height: f32, sea: f32, seed: u32) -> f32 {
    let r2 = x * x + z * z;
    if r2 <= 3300. * 3300. {
        return height;
    }
    let d =
        crate::cube::direction(bevy::math::DVec2::new(x as f64 + 0.5, z as f64 + 0.5)).as_vec3();
    let noise = |p: bevy::math::Vec3, k| crate::rng::vnoise3(p.x, p.y, p.z, k, seed) - 0.5;
    let p = d * 3.45 + bevy::math::Vec3::new(6.7, -3.4, 2.1);
    let mass = noise(p, 0x8041)
        + 0.49 * noise(p * 2.26, 0x2754)
        + 0.23 * noise(p * 5.41, 0x7511)
        + 0.105 * noise(p * 12.71, 0x1163);
    let ocean = 1. - ramp(-0.16, 0.11, mass);
    let floor = sea - 20. + mass * 10. + (height - sea).clamp(-20., 40.) * 0.14;
    let land = height + 8. * ramp(0.04, 0.21, mass) * (1. - ramp(sea + 10., sea + 65., height));
    let target = land + (floor - land) * ocean;
    height + (target - height) * ramp(3300., 6200., r2.sqrt())
}

pub(super) const MAX_TREE_MULTIPLIER: f32 = 1.85;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Region {
    Sea,
    River,
    Beach,
    Marsh,
    Meadow,
    Prairie,
    Savanna,
    Desert,
    Oak,
    Birch,
    Rainforest,
    Taiga,
    Tundra,
    Scree,
    Crag,
    Alpine,
    Fjord,
    Lagoon,
    Reef,
    Mangrove,
    Delta,
    Dunes,
    Badlands,
    Steppe,
    Chaparral,
    Heath,
    Cedar,
    CloudForest,
    Redwood,
    Karst,
    AlpineMeadow,
    Moraine,
    Glacier,
    Larch,
    PalmCoast,
    ChalkCliff,
}

impl Region {
    pub(crate) fn name(self) -> &'static str {
        use Region::*;
        match self {
            Sea => "海域",
            River => "河谷",
            Beach => "海岸",
            Marsh => "芦苇湿地",
            Meadow => "花甸",
            Prairie => "温带草原",
            Savanna => "稀树草原",
            Desert => "沙漠",
            Oak => "阔叶林",
            Birch => "白桦林",
            Rainforest => "季雨林",
            Taiga => "针叶林",
            Tundra => "苔原",
            Scree => "高山岩坡",
            Crag => "片麻岩峭壁",
            Alpine => "雪岭",
            Fjord => "冰蚀峡湾",
            Lagoon => "浅海潟湖",
            Reef => "珊瑚礁坪",
            Mangrove => "红树林",
            Delta => "冲积河滩",
            Dunes => "风成沙丘",
            Badlands => "丹霞峡谷",
            Steppe => "干草荒原",
            Chaparral => "硬叶灌丛",
            Heath => "石南荒原",
            Cedar => "山地雪松林",
            CloudForest => "山地云雾林",
            Redwood => "海岸红杉林",
            Karst => "喀斯特峰林",
            AlpineMeadow => "高山草甸",
            Moraine => "冰碛谷",
            Glacier => "蓝冰谷",
            Larch => "落叶松林",
            PalmCoast => "椰林海岸",
            ChalkCliff => "白垩海崖",
        }
    }
    // Surface, tree and understorey multipliers. The same values drive LOD.
    pub(super) fn profile(self) -> (&'static str, f32, f32) {
        use Region::*;
        match self {
            Sea | Beach => ("sand", 0., 0.),
            River => ("gravel", 0., 1.5),
            Marsh => ("peat", 0.28, 8.),
            Meadow => ("meadow", 0.13, 7.5),
            Prairie => ("prairie", 0.035, 4.5),
            Savanna => ("clay", 0.34, 2.1),
            Desert => ("sand", 0., 0.52),
            Oak => ("grass", 1.18, 2.6),
            Birch => ("meadow", 1.02, 3.5),
            Rainforest => ("loam", MAX_TREE_MULTIPLIER, 6.),
            Taiga => ("podzol", 1.32, 2.4),
            Tundra => ("gravel", 0., 1.65),
            Scree => ("granite", 0., 0.),
            Crag => ("gneiss", 0., 0.),
            Alpine => ("snow", 0., 0.),
            Fjord => ("gneiss", 0.0, 0.0),
            Lagoon => ("shell_sand", 0.0, 0.0),
            Reef => ("coralstone", 0.0, 0.0),
            Mangrove => ("tidal_mud", 0.83, 6.0),
            Delta => ("silt", 0.51, 7.0),
            Dunes => ("dune_sand", 0.0, 0.72),
            Badlands => ("redbed", 0.0, 0.86),
            Steppe => ("steppe", 0.02, 3.0),
            Chaparral => ("scrub", 0.31, 4.0),
            Heath => ("heath", 0.07, 6.0),
            Cedar => ("cedar_duff", 1.36, 3.0),
            CloudForest => ("moss", 1.52, 6.0),
            Redwood => ("humus", 0.92, 4.0),
            Karst => ("karst", 0.48, 3.0),
            AlpineMeadow => ("fell", 0.48, 6.0),
            Moraine => ("till", 0.0, 1.0),
            Glacier => ("blue_ice", 0.0, 0.0),
            Larch => ("larch_duff", 1.05, 3.0),
            PalmCoast => ("beach_sand", 0.45, 3.0),
            ChalkCliff => ("chalk", 0.0, 0.4),
        }
    }
}

// A folded ridge has a steep scarp on one side and a long dip slope on
// the other. Track derivatives of the same noise taps used for the shape:
// no neighbouring columns or repeated climate evaluations for snow cover.
#[derive(Default, Clone, Copy)]
struct Relief {
    rise: f32,
    slope: bevy::math::Vec2,
    shelter: f32,
}

impl Relief {
    fn alpine(n: &Noise2, u: f32, v: f32, local: f32, hills: f32) -> Self {
        use bevy::math::{Vec2, vec2};
        // Rotate the strata away from the voxel axes. The along-strike
        // coordinate also controls the narrower cuts below the divide.
        let across = vec2(0.8, 0.6);
        let along = vec2(-0.6, 0.8);
        let p = vec2(u, v);
        let a = p.dot(across);
        let b = p.dot(along);
        let sample = |q: Vec2, du: Vec2, dv: Vec2| {
            let (f, dx, dz) = n.value_gradient(q.x, q.y);
            (f, du * dx + dv * dz)
        };
        let (fault, df) = sample(
            vec2(a * 0.011 + 8.7 + hills * 0.22, b * 0.006 - 11.4),
            across * 0.011,
            along * 0.006,
        );
        let side = if fault < 0. { 34. } else { 53. };
        // Displace tributaries along the parent ridge. Their narrow floors
        // broaden downhill and converge where the two cuts meet.
        // A finite crest radius avoids a cusp where two faults intersect.
        let radius = (fault * fault + 0.105 * 0.105).sqrt();
        let run = radius - 0.105;
        let downhill = df * (fault / radius);
        let (cut, dc) = sample(
            vec2(b * 0.021 + 24.8 + run * 0.78, a * 0.009 - 2.2),
            along * 0.021 + downhill * 0.78,
            across * 0.009,
        );
        let (fork, dk) = sample(
            vec2(b * 0.045 - 4.3 + cut * 0.7, a * 0.023 + 7.1 + local * 0.13),
            along * 0.045 + dc * 0.7,
            across * 0.023,
        );
        let incise = |channel: f32, gradient: Vec2, width: f32| {
            let t = (1. - channel.abs() / width).max(0.);
            (t * t, gradient * (-2. * t * channel.signum() / width))
        };
        let (valley, dv) = incise(cut, dc, 0.31 + 0.38 * run);
        let (rill, dr) = incise(fork, dk, 0.29);
        let erosion = (0.28 + run * 1.7).min(1.);
        let shelter = valley + 0.36 * rill;
        // Oblique joints cut across the fold to form saddles and broken
        // aretes. Keep this short-scale detail out of sheltered valley floors.
        let (joint, dj) = sample(
            vec2(
                0.027 * a + 0.018 * b + 13.2 + 0.4 * cut,
                0.022 * b - 0.014 * a + 2.7,
            ),
            across * 0.027 + along * 0.018 + dc * 0.4,
            along * 0.022 - across * 0.014,
        );
        let exposure = (1. - 0.65 * shelter).max(0.2);
        let relief = 12. - side * run
            + 4. * hills
            + 4. * local
            + exposure * (3. - 11. * joint.abs() - 4. * local.abs())
            - erosion * (12. * valley + 4. * rill);
        let slope = -side * downhill
            - erosion * (12. * dv + 4. * dr)
            - exposure * 11. * joint.signum() * dj;
        Self {
            rise: relief,
            slope,
            shelter,
        }
    }
}

impl WorldGen {
    pub(crate) fn origin(&self, x: f32, z: f32) -> (i32, Region) {
        let n = &self.noise;
        let (u, v) = self.warp_xz(x, z, 54.);
        let f = |k: f32, dx: f32, dz: f32, oct| n.fbm2(u * k + dx, v * k + dz, oct, 2.03, 0.48);
        let mass = f(0.00175, 17.2, 9.4, 4);
        let hills = f(0.008, 7.3, -18.2, 3);
        let local = f(0.033, 1.1, 3.1, 2);
        let temp = f(0.0022, 37.7, -27.3, 3) + 0.15 * (self.axes.temp - 0.5);
        let rain = f(0.0028, -28.4, 54.1, 3) + 0.14 * (self.axes.wet - 0.5);
        let sea = self.sea() as f32;
        let province = f(0.0019, 7.8, 41.4, 2);
        let inland = ramp(-0.12, 0.19, mass);
        // The long wavelength envelope carries the foothills past the main
        // divide. Only the spurs use small-scale noise.
        let uplift = n.fbm2(u * 0.00124 - 9.4, v * 0.00124 + 34.5, 2, 2.03, 0.28);
        let belt = ramp(-0.046, 0.51, uplift) * ramp(-0.29, 0.21, mass);
        let highland = ramp(0.02, 0.48, uplift);
        let coast = 1. - ramp(0.025, 0.13, (mass + 0.1).abs());
        let cold = ramp(0.12, 0.36, -temp);
        let humid = ramp(0.01, 0.18, rain);
        let arid = ramp(0.035, 0.19, temp) * ramp(0.06, 0.23, -rain) * inland;
        let mut y = sea + 5. + mass * 40. + hills * (4. + 10. * inland) + local * 1.55;
        // Folded ranges. Spurs occupy only the flanks of the parent ridge.
        // Skip both octave stacks on plains and offshore.
        let mut parent = bevy::math::Vec2::ZERO;
        if belt > 0. {
            // Differentiate the two existing octaves of each fold. Retain
            // their signs so snow settles on the actual lee side of each spur.
            let fold = |k: f32, dx: f32, dz: f32, scale: f32| {
                let (x, z) = (u * k + dx, v * k + dz);
                let (a, ax, az) = n.value_gradient(x, z);
                let (b, bx, bz) = n.value_gradient(x * 2.03, z * 2.03);
                let t = (a + 0.48 * b) / 1.48;
                // Round the fold only near its axis. Keep the flanks linear.
                let radius = (t * t + 0.055 * 0.055).sqrt();
                let r = (1. - scale * (radius - 0.055)).max(0.);
                let d = bevy::math::vec2(ax + 0.48 * 2.03 * bx, az + 0.48 * 2.03 * bz);
                (
                    r,
                    d * (-scale * k * t / (radius * 1.48)),
                    (1. - scale * t.abs()).max(0.),
                )
            };
            let (ridge, dr, base) = fold(0.0029, 66.1, 13.7, 1.17);
            let (spur, ds, foot) = fold(0.009, -36.1, 9.1, 1.48);
            parent = belt
                * (dr * (208. * ridge + 20. * spur * spur) + ds * (40. * spur * (0.3 + ridge)));
            // Ease from the original foothill profile to widened shoulders
            // above the inhabited lowlands, without lifting the river outlets.
            let toe =
                belt * (48. + base * base * 113. + (0.3 + base) * foot * foot * 29. + local * 8.);
            let crown = belt
                * (65. + ridge * ridge * 104. + (0.3 + ridge) * spur * spur * 20. + local * 6.);
            y += toe + (crown - toe) * ramp(59., 144., y + toe);
        }
        // Dissolution leaves steep limestone pinnacles and enclosed hollows.
        let karst =
            humid * ramp(-0.04, 0.16, temp) * ramp(0.04, 0.23, province) * inland * (1. - belt);
        y += karst * (49. * ramp(0.01, 0.38, hills + 0.19 * local) - 4.);
        let headland = coast * ramp(0.07, 0.25, -province);
        y += headland * 26. * ramp(-0.12, 0.14, hills);
        let badlands = arid * ramp(-0.12, 0.18, province);
        if arid > 0. {
            let dune = (u * 0.136 + v * 0.052 + 3.1 * hills).sin();
            y += (arid - badlands)
                * (4.5 * dune + 1.25 * (u * 0.272 + v * 0.104 + 6.2 * hills).cos());
            let strata = 25. * ramp(-0.14, 0.23, hills + 0.12 * local);
            y += badlands * (strata - 0.8 * (strata * 1.12).sin());
        }
        // Tributaries cut into the local grade. The main stem alone reaches sea level.
        let stream = f(0.002, 24.6, -8.1, 3);
        let course = stream.abs();
        let width = 0.018 + 0.012 * humid;
        let gorge = cold * coast;
        let valley = ramp(width, 0.16 + 0.19 * belt + 0.08 * gorge, course);
        // Perched valleys keep minor drainage from bisecting a whole range.
        let bed = sea - 3.7 + local * 1.4 - 12. * gorge + highland * (y - sea).max(0.) * 0.62;
        y = y.min(bed + (y - bed).max(0.) * valley + 4.5 * ramp(0., width * 1.6, course));
        // Braided deltas. A second thread peels away from the main channel,
        // leaving elongated alluvial bars. Let tidal water reclaim its outer
        // reaches, but keep the inhabited saddle and mountain passes dry.
        let floodplain = (1. - ramp(0.025, 0.38, belt))
            * (1. - ramp(0.04, 0.21, mass.abs()))
            * ramp(-0.08, 0.13, rain)
            * (1. - ramp(0.15, 0.23, course));
        if floodplain > 0. {
            let fork = (stream - 0.24 * hills - 0.034 * local).abs();
            let braid = 1. - ramp(0.006, 0.046, fork);
            let levee =
                (1. - ramp(0.002, 0.019, (fork - 0.044).abs())) * ramp(width, width + 0.03, course);
            let grade = sea - 2.3 + 1.9 * local;
            y += floodplain * (levee * 1.8 - braid * (y - grade).max(0.));
        }
        if belt + badlands > 0.05 {
            let branch = f(0.005, 8.5, 11.5, 2).abs();
            y -= (y - sea - 2.).max(0.)
                * (0.18 * belt + 0.36 * badlands)
                * (1. - ramp(0., 0.129, branch));
        }
        // Keep the landing saddle accessible without cutting a circular wall.
        let dist2 = (x - 119.).powi(2) + (z - 109.).powi(2);
        let blend = ramp(46., 135., dist2.sqrt());
        let saddle = sea + 8. + 4. * hills + local * 1.2;
        y = saddle + (y - saddle) * blend;
        let strength = ramp(58., 137., y) * ramp(0.03, 0.66, belt);
        let relief = if strength > 0. {
            Relief::alpine(n, u, v, local, hills)
        } else {
            Relief::default()
        };
        // Broken talus at the foot of the range, fading out on the plains.
        let rubble = ramp(47., 85., y) * ramp(0., 0.42, belt);
        let mut debris = 0.;
        if rubble > 0. {
            debris = n.n2(0.101 * u + 0.036 * v, 0.102 * v - 0.036 * u);
            y += rubble * (3.4 * debris + 1.8 * local);
        }
        y += strength * relief.rise;
        // Ease the upper slopes into a broad crown without clipping to a plane.
        if y > 178. {
            let rise = y - 178.;
            y = 178. + rise / (1. + 0.007 * rise);
        }
        let y = crate::cube::elevation(x, z, y, self.sea(), self.seed);
        let h =
            (continental_height(x, z, y, sea, self.seed).floor() as i32).clamp(3, TERRAIN_H - 9);
        let above = h - self.sea();
        let cool = temp - 0.006 * (above - 10).max(0) as f32;
        let wet = rain + 0.074 * local;
        // Snow collects on leeward benches and in couloirs. Wind-scoured
        // ribs and near-vertical headwalls expose their bedrock even above
        // the climatic snow line.
        let grade = (relief.slope + parent * (0.45 + 0.42 * valley)) * strength;
        let steep = grade.length();
        let drift = (0.16 * grade.x - 0.12 * grade.y).clamp(-0.24, 0.24);
        let pocket = relief.shelter * strength;
        // Reuse talus pockets to interrupt the snow line at boulder scale.
        let frost = cool + 0.22 * debris + 0.22 * local + 0.14 * hills + drift - 0.31 * pocket;
        let retention = (0.72 + 0.34 * pocket - drift + 0.24 * local - 0.44 * debris
            + 0.23 * (-frost - 0.6))
            .clamp(0.36, 1.42);
        use Region::*;
        let region = if above < 0 {
            if gorge > 0.34 && course < 0.13 {
                Fjord
            } else if course < width * 2. && mass > -0.14 {
                River
            } else if temp > 0.11 && above >= -7 {
                if hills > 0.025 { Reef } else { Lagoon }
            } else {
                Sea
            }
        } else if above > 40 && steep > retention {
            // Where the cap has been stripped, darker basement rock shows
            // through in tilted outcrops rather than horizontal height bands.
            if steep + 0.7 * hills - 0.45 * local > 1.19 {
                Crag
            } else {
                Scree
            }
        } else if above > 49 && frost < -0.52 {
            if pocket > 0.52 && wet > 0. && steep < 0.8 && above < 141 {
                Glacier
            } else {
                Alpine
            }
        } else if above > 41 && (frost < -0.36 || above as f32 > 94. + 24. * local || steep > 0.78)
        {
            if hills < -0.08 && steep < 0.63 {
                Moraine
            } else {
                Scree
            }
        } else if above > 38 && (frost < -0.2 || above > 71) {
            AlpineMeadow
        } else if headland > 0.4 && above > 4 && belt < 0.15 {
            ChalkCliff
        } else if above <= 3 && wet > 0.105 {
            if temp > 0.115 { Mangrove } else { Marsh }
        } else if above <= 2 && course < width * 3. && blend > 0.8 {
            Delta
        } else if above <= 2 && temp > 0.105 {
            PalmCoast
        } else if above <= 1 {
            Beach
        } else if karst > 0.32 && hills > 0.025 {
            Karst
        } else if badlands > 0.31 {
            Badlands
        } else if arid > 0.43 {
            Dunes
        } else if cool < -0.35 {
            Tundra
        } else if cool < -0.16 {
            if wet < -0.11 {
                Heath
            } else if province > 0.095 {
                Larch
            } else {
                Taiga
            }
        } else if above > 29 && wet > 0.09 && temp > 0.05 {
            CloudForest
        } else if above > 25 && wet > -0.03 {
            Cedar
        } else if cool > 0.12 && wet < -0.17 {
            Desert
        } else if cool > 0.12 && wet < -0.045 {
            Savanna
        } else if cool > 0.12 && wet > 0.12 {
            Rainforest
        } else if wet < -0.225 {
            Steppe
        } else if wet < -0.075 && province < -0.12 {
            Chaparral
        } else if wet < -0.115 {
            Prairie
        } else if wet < 0.025 {
            Meadow
        } else if wet > 0.17 && above < 19 {
            Redwood
        } else if cool < -0.04 {
            Birch
        } else {
            Oak
        };
        (h, region)
    }

    pub(crate) fn column(&self, x: f32, z: f32) -> (i32, Option<(&'static str, f32, f32)>) {
        let (x, z) = crate::cube::sample(x, z);
        if self.biome.key == "lush" {
            let (h, r) = self.origin(x, z);
            (h, Some(r.profile()))
        } else {
            let h = self.offworld_height(x, z);
            (h, self.offworld_profile(x, z, h))
        }
    }
}

// A continuous pigment field for the exact mesh and all horizon levels.
// Interpolate in integer world cells so negative coordinates meet at seams.
fn patch(x: i32, z: i32, width: i32) -> f32 {
    let (u, v) = (x.div_euclid(width), z.div_euclid(width));
    let weight = |n: i32| ramp(0., width as f32, n.rem_euclid(width) as f32);
    let (dx, dz) = (weight(x), weight(z));
    let row = |j| {
        let sample = |i| hash2(i, j, 0x34a1, width as u32).next() * 2. - 1.;
        sample(u) * (1. - dx) + sample(u + 1) * dx
    };
    row(v) * (1. - dz) + row(v + 1) * dz
}

pub(crate) fn turf(id: u8) -> bool {
    matches!(
        id,
        GRASS | PRAIRIE | MEADOW | HEATH | STEPPE | FELL | MOSS | SCRUB
    )
}

pub(crate) fn landscape_tint(id: u8, x: i32, y: i32, z: i32) -> [f32; 3] {
    if id == REDBED {
        return redbed_tint(x, y, z);
    }
    let leaf = matches!(
        id,
        LEAVES
            | NEEDLES
            | BIRCH_LEAF
            | ACACIA_LEAF
            | JUNGLE_LEAF
            | PALM_LEAF
            | WILLOW_LEAF
            | CEDAR_LEAF
            | REDWOOD_LEAF
            | LARCH_LEAF
            | MANGROVE_LEAF
    );
    if !leaf && !turf(id) && !matches!(id, PODZOL | HUMUS | LARCH_DUFF | CEDAR_DUFF | LOAM) {
        return [1.; 3];
    }
    let wet = patch(x, z, 52);
    let light = patch(x, z, if leaf { 8 } else { 13 });
    // Damp patches are greener and darker. Smaller breaks in the canopy
    // pick up warmer light. Keep variation correlated across all faces.
    let gain = 0.94 + light * 0.18;
    [
        gain * (0.90 - 0.25 * wet),
        gain * (1.01 - 0.055 * wet),
        gain * (0.90 + 0.12 * wet),
    ]
}

// Tilted sedimentary beds are continuous in world space across LOD boundaries.
pub(crate) fn redbed_tint(x: i32, y: i32, z: i32) -> [f32; 3] {
    let phase =
        y as f32 + (x as f32 * 0.036 + z as f32 * 0.017).sin() * 2.2 + (z as f32 * 0.062).sin();
    match (phase.floor() as i32).rem_euclid(27) {
        0..=2 => [0.63, 0.41, 0.37],
        3..=8 => [1.06, 0.82, 0.68],
        9..=10 => [1.23, 1.47, 1.36],
        11..=17 => [0.88, 0.55, 0.44],
        18..=21 => [1.14, 1.18, 0.94],
        _ => [0.76, 0.62, 0.64],
    }
}

pub(super) fn soil(surface: u8, depth: i32, base: u8) -> u8 {
    match surface {
        BLUE_ICE => BLUE_ICE,
        TILL | GNEISS | REDBED | CHALK | CORALSTONE => surface,
        KARST => LIMESTONE,
        TIDAL_MUD | SILT => CLAY,
        HUMUS | MOSS | CEDAR_DUFF | LARCH_DUFF if depth <= 2 => LOAM,
        SAND | CLAY | DUNE_SAND | SHELL_SAND | BEACH_SAND => {
            if depth <= 2 {
                surface
            } else {
                SANDSTONE
            }
        }
        SNOW if depth == 1 => SNOW,
        GRANITE | SNOW => {
            if depth <= 2 {
                GRANITE
            } else {
                SLATE
            }
        }
        GRAVEL => LIMESTONE,
        PEAT => CLAY,
        PODZOL | LOAM | GRASS | MEADOW if depth == 1 => LOAM,
        _ if depth <= 2 => base,
        _ => LIMESTONE,
    }
}

pub(super) fn plant(surface: u8, above: i32, r: &mut Rng) -> u8 {
    // Keep life-support resources harvestable in the new plant communities.
    let v = r.next();
    if v < 0.08 {
        return SODIUM_PLANT;
    }
    if v < 0.16 {
        return OXYGEN_PLANT;
    }
    let pool: &[u8] = match surface {
        TIDAL_MUD => &[RUSH, MARSH_IRIS, REEDS, LOTUS],
        SILT => &[MARSH_IRIS, LOTUS, CATTAIL, RUSH],
        CHALK | BEACH_SAND => &[SEA_LAVENDER, SEA_OATS, SEA_OATS],
        DUNE_SAND | REDBED => &[AGAVE, YUCCA, PRICKLY],
        STEPPE => &[FEATHER, FEATHER, SAGEBRUSH],
        SCRUB => &[ROSEMARY, SAGEBRUSH, AGAVE],
        HEATH => &[HEATHER, HEATHER, BILBERRY, JUNIPER],
        CEDAR_DUFF | LARCH_DUFF => &[BILBERRY, JUNIPER, BEARGRASS, BRACKEN],
        HUMUS => &[BRACKEN, SORREL, FOXGLOVE],
        MOSS | KARST => &[ORCHID, BRACKEN, BANANA, BROMELIAD],
        FELL => &[EDELWEISS, GENTIAN, SAXIFRAGE, ANEMONE],
        TILL => &[LICHEN, SAXIFRAGE],
        PEAT => &[REEDS, REEDS, CATTAIL, CATTAIL, FERN],
        GRAVEL if above <= 2 => &[REEDS, CATTAIL],
        GRAVEL => &[COTTON_GRASS, SAGE],
        PODZOL => &[FERN, BLUEBELL, COTTON_GRASS],
        SAND => &[CACTUS, SAGE],
        PRAIRIE | CLAY => &[WILDGRASS, WILDGRASS, SAGE, LAVENDER],
        LOAM => &[FERN, FERN, GLOW_SHROOM, BLUEBELL],
        MEADOW => &[POPPY, DAISY, BLUEBELL, LAVENDER, WILDGRASS, WILDGRASS],
        _ => &[FERN, WILDGRASS, DAISY, GLOW_SHROOM],
    };
    pool[r.range(pool.len())]
}

pub(crate) fn timber(surface: u8) -> (u8, u8) {
    match surface {
        PODZOL => (PINE_LOG, NEEDLES),
        BEACH_SAND => (PALM_LOG, PALM_LEAF),
        SILT => (WILLOW_LOG, WILLOW_LEAF),
        CEDAR_DUFF => (CEDAR_LOG, CEDAR_LEAF),
        HUMUS => (REDWOOD_LOG, REDWOOD_LEAF),
        LARCH_DUFF => (LARCH_LOG, LARCH_LEAF),
        TIDAL_MUD => (MANGROVE_LOG, MANGROVE_LEAF),
        MOSS => (LOG, JUNGLE_LEAF),
        FELL => (LARCH_LOG, LARCH_LEAF),
        SCRUB => (LOG, ACACIA_LEAF),
        MEADOW | PEAT => (BIRCH_LOG, BIRCH_LEAF),
        CLAY => (LOG, ACACIA_LEAF),
        LOAM => (LOG, JUNGLE_LEAF),
        _ => (LOG, LEAVES),
    }
}

pub(super) fn tree(
    data: &mut [u8; TERRAIN_CELLS],
    x: i32,
    z: i32,
    h: i32,
    trunk: i32,
    surface: u8,
    r: &mut Rng,
    turn: i32,
) {
    let (wood, leaf) = timber(surface);
    // Sample all branch decisions before clipping. Adjacent chunks replay
    // exactly the same crown, even for anchors outside their own borders.
    let mut put = |dx: i32, dy: i32, dz: i32, id: u8| {
        let (dx, dz) = match turn {
            1 => (dz, -dx),
            2 => (-dx, -dz),
            3 => (-dz, dx),
            _ => (dx, dz),
        };
        let (a, b, c) = (x + dx, h + trunk + dy, z + dz);
        if !(0..CHUNK).contains(&a) || !(0..CHUNK).contains(&c) || !(0..TERRAIN_H).contains(&b) {
            return;
        }
        let i = lidx(a, b, c);
        let old = data::block_by_id(data[i]);
        if data[i] == AIR || old.cross || (id == wood && old.fancy) {
            data[i] = id;
        }
    };
    for y in 1..=trunk {
        put(0, y - trunk, 0, wood)
    }
    let phase = r.next() * std::f32::consts::TAU;
    let radial = |angle: f32, d: f32| {
        (
            (angle.cos() * d).round() as i32,
            (angle.sin() * d).round() as i32,
        )
    };
    let roots = matches!(leaf, MANGROVE_LEAF | REDWOOD_LEAF);
    if roots {
        for j in 0..4 {
            let a = phase + j as f32 * std::f32::consts::FRAC_PI_2;
            for level in 1..=3 {
                let (dx, dz) = radial(
                    a,
                    if leaf == MANGROVE_LEAF && level == 1 {
                        1.9
                    } else {
                        1.
                    },
                );
                put(dx, level - trunk, dz, wood);
            }
        }
    }
    if leaf == PALM_LEAF {
        put(0, 1, 0, leaf);
        for j in 0..9 {
            let a = phase + j as f32 * 0.69813;
            let length = if j % 3 == 0 { 2 } else { 3 };
            for i in 1..=length {
                let (dx, dz) = radial(a + 0.09 * i as f32, i as f32);
                put(dx, if i == length { -1 } else { 1 }, dz, leaf);
                if i == length {
                    put(dx, 0, dz, leaf);
                }
            }
        }
    } else if matches!(leaf, NEEDLES | CEDAR_LEAF | REDWOOD_LEAF | LARCH_LEAF) {
        // Spiral whorls with individual descending tips, not solid discs.
        let (depth, radius, arms) = match leaf {
            REDWOOD_LEAF => (9, 3., 7),
            CEDAR_LEAF => (7, 3., 8),
            LARCH_LEAF => (6, 2.4, 5),
            _ => (5, 2.3, 7),
        };
        for dy in -depth..=2 {
            let width = 0.46 + (radius - 0.46) * (2 - dy) as f32 / (depth + 2) as f32;
            if dy > 0 {
                put(0, dy, 0, leaf);
            }
            if dy < 0 && (depth + dy) % 2 == 1 {
                continue;
            }
            for j in 0..arms {
                let a = phase + dy as f32 * 1.27 + j as f32 * std::f32::consts::TAU / arms as f32;
                let length = (width * (0.74 + r.next() * 0.44)).round().min(3.) as i32;
                for i in 1..=length {
                    let (dx, dz) = radial(a, i as f32);
                    let drop = (i > 1 && i == length && r.next() < 0.73) as i32;
                    put(dx, dy - drop, dz, leaf);
                    if i == 1 && dy < 0 && r.next() < 0.68 {
                        put(dx, dy + 1, dz, leaf);
                    }
                }
            }
        }
    } else {
        let (arms, reach, spread, thickness) = match leaf {
            BIRCH_LEAF => (5, 1.2, 1.28, 1.85),
            ACACIA_LEAF => (6, 2.12, 1.77, 0.86),
            WILLOW_LEAF => (7, 1.87, 1.61, 1.24),
            JUNGLE_LEAF => (6, 1.84, 1.91, 1.73),
            MANGROVE_LEAF => (5, 1.73, 1.71, 1.33),
            _ => (5, 1.46, 1.76, 1.49),
        };
        for j in 0..=arms {
            let a = phase + j as f32 * 2.399963;
            let distance = if j == arms {
                0.
            } else {
                reach * (0.74 + 0.31 * r.next())
            };
            let level = if j == arms {
                1
            } else if leaf == ACACIA_LEAF {
                (j % 3 == 0) as i32
            } else {
                r.range(3) as i32 - 1
            };
            if j != arms && leaf != BIRCH_LEAF {
                let (dx, dz) = radial(a, 1.);
                put(dx, level - 2, dz, wood);
                if distance > 1.65 {
                    let (tx, tz) = radial(a, 1.8);
                    put(tx, level - 1, tz, wood);
                }
            }
            let size = spread * (0.86 + 0.24 * r.next());
            for dz in -3..=3 {
                for dx in -3..=3 {
                    let dist = ((dx as f32 - distance * a.cos()).powi(2)
                        + (dz as f32 - distance * a.sin()).powi(2))
                        / (size * size);
                    if dist > 1.18 {
                        continue;
                    }
                    for dy in -1..=1 {
                        if dist + (dy as f32 / thickness).powi(2) < 0.86 + 0.32 * r.next() {
                            put(dx, level + dy, dz, leaf);
                        }
                    }
                    if leaf == WILLOW_LEAF
                        && dx * dx + dz * dz >= 6
                        && dist < 0.88
                        && r.next() < 0.49
                    {
                        for k in 1..=2 + r.range(3) as i32 {
                            put(dx, level - k, dz, leaf);
                        }
                    }
                }
            }
        }
    }
    // Collar joins the branch tips to the leader.
    for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
        put(dx, 0, dz, leaf);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn natural_color_is_continuous_across_negative_coordinates_and_chunk_edges() {
        for id in [GRASS, PRAIRIE, LEAVES, NEEDLES] {
            let mut range = (f32::MAX, f32::MIN);
            for x in -128..128 {
                let a = landscape_tint(id, x, 41, -16);
                let b = landscape_tint(id, x + 1, 41, -16);
                assert_eq!(a, landscape_tint(id, x, 167, -16));
                for k in 0..3 {
                    assert!((a[k] - b[k]).abs() < 0.11);
                    assert!((0.4..1.4).contains(&a[k]));
                }
                range = (range.0.min(a[0]), range.1.max(a[0]));
            }
            assert!(range.1 - range.0 > 0.1);
        }
        for id in [SNOW, STONE, LAMP, WATER] {
            assert_eq!(landscape_tint(id, -13, 28, 5), [1.; 3]);
        }
    }

    #[test]
    fn canopy_matches_unclipped_tree_on_both_sides_of_chunk_edge() {
        for surface in [
            PODZOL, MEADOW, LOAM, CLAY, GRASS, BEACH_SAND, TIDAL_MUD, HUMUS, LARCH_DUFF,
            CEDAR_DUFF, SILT,
        ] {
            let stamp = |x| {
                let mut blocks = Box::new([AIR; TERRAIN_CELLS]);
                tree(&mut blocks, x, 8, 40, 8, surface, &mut Rng::new(17), 0);
                blocks
            };
            let full = stamp(8);
            let west = stamp(CHUNK - 1);
            let east = stamp(-1);
            assert_eq!(east[lidx(0, 48, 8)], timber(surface).1);
            for dx in -3..=3 {
                for z in 5..=11 {
                    for y in 41..=50 {
                        let actual = if dx <= 0 {
                            west[lidx(CHUNK - 1 + dx, y, z)]
                        } else {
                            east[lidx(dx - 1, y, z)]
                        };
                        assert_eq!(actual, full[lidx(8 + dx, y, z)]);
                    }
                }
            }
        }
    }
    #[test]
    fn folded_canopies_replay_the_same_branches_in_all_four_orientations() {
        for soil in [MEADOW, SILT, CEDAR_DUFF, TIDAL_MUD, HUMUS, BEACH_SAND, LOAM] {
            let stamp = |turn| {
                let mut data = Box::new([AIR; TERRAIN_CELLS]);
                tree(&mut data, 8, 8, 40, 10, soil, &mut Rng::new(928), turn);
                data
            };
            let full = stamp(0);
            for t in 1..=3 {
                let other = stamp(t);
                for x in -3..=3 {
                    for z in -3..=3 {
                        let (dx, dz) = match t {
                            1 => (-z, x),
                            2 => (-x, -z),
                            _ => (z, -x),
                        };
                        for y in 40..=53 {
                            assert_eq!(other[lidx(8 + x, y, 8 + z)], full[lidx(8 + dx, y, 8 + dz)]);
                        }
                    }
                }
            }
        }
    }

    // A tall column should be part of a broad highland, even when a
    // tributary or a steep face runs past it on one side.
    #[test]
    fn summits_have_connected_shoulders() {
        for seed in [11, 4242, 7777] {
            let g = WorldGen::new(seed, data::biome_by_key("lush"));
            let mut samples = 0;
            let mut supported = 0;
            for x in -123..=123 {
                for z in -123..=123 {
                    let (x, z) = ((x * 13) as f32, (z * 13) as f32);
                    if g.height_at(x, z) <= 170 {
                        continue;
                    }
                    samples += 1;
                    let shoulders = [(52., 0.), (-52., 0.), (0., 52.), (0., -52.)]
                        .into_iter()
                        .filter(|(i, j)| g.height_at(x + i, z + j) >= 100)
                        .count();
                    supported += usize::from(shoulders >= 3);
                }
            }
            println!("SHOULDERS {seed} {supported}/{samples}");
            assert!(samples > 20 && supported * 10 >= samples * 9);
        }
    }

    #[test]
    fn alpine_flanks_do_not_form_isolated_pillars() {
        // Sample both axes over eight blocks, beyond individual voxel steps.
        for seed in [11, 4242, 7777] {
            let g = WorldGen::new(seed, data::biome_by_key("lush"));
            let mut changes = Vec::new();
            for x in -256..256 {
                for z in -256..256 {
                    let (x, z) = ((x * 7) as f32, (z * 7) as f32);
                    let h = g.height_at(x, z);
                    if h > 170 {
                        changes.push(
                            (g.height_at(x + 8., z) - h)
                                .abs()
                                .max((g.height_at(x, z + 8.) - h).abs()),
                        );
                    }
                }
            }
            changes.sort_unstable();
            assert!(changes.len() > 500);
            assert!(changes[changes.len() * 95 / 100] <= 25);
            assert!(changes.last().unwrap() <= &48);
        }
    }

    #[test]
    fn high_crests_have_width_at_walking_scale() {
        // Broad mountains may still have needle-like tips. Check the last
        // ten metres of relief separately from the regional shoulder test.
        let g = WorldGen::new(11, data::biome_by_key("lush"));
        let mut top = (0, 0, 0);
        for x in -960..-810 {
            for z in 280..430 {
                top = top.max((g.height_at(x as f32, z as f32), x, z));
            }
        }
        let (peak, x, z) = top;
        let mut shelf = 0;
        for i in -10..=10 {
            for j in -10..=10 {
                if i * i + j * j <= 100 && g.height_at((x + i) as f32, (z + j) as f32) >= peak - 10
                {
                    shelf += 1;
                }
            }
        }
        println!("CREST {top:?} shelf={shelf}/317");
        assert!(peak >= 190 && shelf >= 190);
    }

    #[test]
    fn high_cliffs_shed_snow_and_shelves_retain_it() {
        // Measure the actual quantised terrain across the summit camera's
        // massif, independently of the analytic slope used by the generator.
        let g = WorldGen::new(11, data::biome_by_key("lush"));
        let mut shelves = [0usize; 2];
        let mut cliffs = [0usize; 2];
        for x in (-1010..-720).step_by(3) {
            for z in (160..514).step_by(3) {
                let (x, z) = (x as f32, z as f32);
                let (h, r) = g.origin(x, z);
                if h < 155 {
                    continue;
                }
                let dx = g.height_at(x + 2., z) - g.height_at(x - 2., z);
                let dz = g.height_at(x, z + 2.) - g.height_at(x, z - 2.);
                let snow = usize::from(matches!(r, Region::Alpine | Region::Glacier));
                match dx * dx + dz * dz {
                    0..=9 => shelves[snow] += 1,
                    49.. => cliffs[snow] += 1,
                    _ => {}
                }
            }
        }
        println!("SNOW shelves {shelves:?}, cliffs {cliffs:?}");
        assert!(shelves[1] > 100 && cliffs[0] > 100);
        assert!(shelves[1] * cliffs[0] > shelves[0] * cliffs[1]);
    }

    #[test]
    fn orbital_basins_preserve_spawn_and_form_connected_seas() {
        let sea = 32.;
        assert_eq!(continental_height(2400., -1000., 66., sea, 11), 66.);
        for seed in [11, 7777, 4242] {
            let mut water = 0;
            let mut pairs = 0;
            for i in 0..4096 {
                let y = 1. - (i as f64 + 0.5) / 2048.;
                let (s, c) = (i as f64 * 2.39996323).sin_cos();
                let r = (1. - y * y).sqrt();
                let p = crate::cube::coordinates(bevy::math::DVec3::new(r * c, y, r * s));
                let wet = |x| continental_height(x, p.y as f32, 42., sea, seed) < sea;
                if wet(p.x as f32) {
                    water += 1;
                    if wet(p.x as f32 + 128.) {
                        pairs += 1;
                    }
                }
            }
            assert!((1024..3072).contains(&water));
            assert!(pairs * 10 > water * 9);
        }
    }

    #[test]
    fn climate_and_relief_span_the_home_world() {
        // The longer ranges span several kilometres. Sample multiple ranges per seed.
        for seed in [11, 4242, 7777] {
            let g = WorldGen::new(seed, data::biome_by_key("lush"));
            let mut counts = HashMap::new();

            let (mut low, mut high) = (TERRAIN_H, 0);
            for x in -128..128 {
                for z in -128..128 {
                    let (x, z) = (x * 41, z * 41);
                    let (h, region) = g.origin(x as f32, z as f32);
                    *counts.entry(region).or_insert(0) += 1;
                    low = low.min(h);
                    high = high.max(h);
                }
            }
            println!("FIELD {seed} {low}..{high} {counts:?}");
            assert!(counts.len() == 36 && low < SEA - 7 && (200..248).contains(&high));
            assert!(counts[&Region::Sea] > 6000 && counts[&Region::Sea] < 35000);
            assert!(counts[&Region::River] > 200 && counts[&Region::Marsh] > 200);
        }
    }
}
