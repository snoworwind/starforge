//! Planet-specific surface processes and a connected underground drainage network.
use super::*;
use crate::planet_scale::smoothstep as ramp;
use ids::*;

/// Material exposed by escarpments and mining. The depth of the weathered
/// rind follows local relief while the compacted beds follow the regional dip.
pub(super) fn stratum(planet: &str, surface: u8, depth: i32, phase: i32, dirt: u8) -> u8 {
    match planet {
        "desert" if depth < 3 && matches!(surface, SAND | DUNE_SAND) => SAND,
        "desert" | "redmoss" => match phase.rem_euclid(18) {
            0..=1 => CHALK,
            2..=5 => CLAY,
            _ => REDBED,
        },
        "frozen" | "crystal" if surface == SNOW && depth == 1 => SNOW,
        "frozen" | "crystal" => {
            if phase.rem_euclid(11) < 3 {
                BLUE_ICE
            } else {
                ICE
            }
        }
        "volcanic" | "obsidian" => {
            if phase.rem_euclid(13) < 3 {
                OBSIDIAN
            } else {
                BASALT
            }
        }
        "ocean" if surface == CORALSTONE => LIMESTONE,
        "ocean" if surface == LOAM && depth <= 2 => LOAM,
        "ocean" if depth <= 3 => SAND,
        "ferrous" if depth <= 3 => RUST,
        "ashen" if depth <= 3 => ASH,
        "ferrous" | "ashen" => BASALT,
        "murk" if depth <= 3 => PEAT,
        _ if depth <= 2 => dirt,
        _ => STONE,
    }
}

impl WorldGen {
    // One short noise field shared by all local erosion/deposition features.
    pub(super) fn relief(&self, x: f32, z: f32, h: f32) -> f32 {
        let key = self.biome.key;
        let d = h - self.sea() as f32;
        let a = self
            .noise
            .fbm2(x * 0.014 + 61., z * 0.014 - 23., 2, 2.07, 0.46);
        let ridge = (1. - a.abs() * 4.).max(0.);
        let shore = ramp(-6., 4., d);
        let offset = match key {
            // Wind shadows interrupt the trains of dunes. A shared low
            // frequency phase curves long crests into short lee-side hooks.
            "desert" => {
                let drift = self.noise.n2(0.0026 * x - 55.24, 0.0037 * z + 4.2);
                let sand = self.noise.n2(0.0041 * x - 14.2, 0.0024 * z + 6.2);
                let t = (x * 0.0123 + z * 0.0067 + a * 0.21 + drift * 2.34).rem_euclid(1.);
                let crest = ramp(0.06, 0.78, t) - ramp(0.78, 1., t);
                (0.18 + 0.82 * ramp(-0.28, 0.19, sand)) * (8.5 * crest - 2.7)
            }
            // Outwash channels and valley glaciers.
            "frozen" => -ridge.powi(3) * 14. * shore + 2.3 * (z * 0.13 + x * 0.04 + a * 3.).sin(),
            // A sinuous chain of low vents feeds the lava sea.
            "volcanic" => -ridge.powi(2) * (d + 3.).clamp(0., 24.) + a.max(0.) * 9.,
            "alien" => self.hex_dome(x + a * 12., z - a * 9., 23.) * ramp(-0.1, 0.32, a) + 6. * a,
            // Reef lip, shallow lagoon and submerged outer shelf.
            "ocean" => {
                // Wave-cut platforms broken by gaps in the reef. Leave a
                // navigable channel between the barrier and the main island.
                let crest = 1. - ramp(0.15, 2.7, (d + 4.1).abs());
                let channel = 1. - ramp(0., 1.85, (d + 1.95).abs());
                crest * (2.4 + 1.25 * a)
                    - 1.5 * channel
                    - 2.7 * (1. - ((d + 10.) / 4.).abs()).max(0.)
            }
            "crystal" => 24. * ramp(0.23, 0.51, a) + 7. * ridge.powi(4) - 4.,
            "fungal" => 6. * a + 11. * ramp(0.14, 0.28, a) - 6. * ridge,
            "ashen" => self.crater_field(x, z, 73, 0.61, 0.09, 0.24, 4., 7.) + a * 4.,
            "amber" => 5. * ((d + 8. * a) / 5.).floor() - d + 4. * ridge,
            // Parallel iron seams with weathered flanks.
            "ferrous" => (x * 0.127 - z * 0.054 + 2.4 * a).cos().max(0.).powi(3) * 10. + a * 6.,
            "murk" => -5. * ridge + 5. * ramp(0.13, 0.36, a),
            "salt" => (1. - ramp(1., 7., d.abs())) * (-0.68 * d + 1.75 * ridge) + a * 2.,
            "obsidian" => 14. * ridge.powi(3) - 11. * ramp(0.15, 0.32, a),
            "redmoss" => -ridge.powi(2) * (d + 2.).clamp(0., 19.) + 3. * a,
            "hive" => self.hex_dome(x + 21., z - 9., 12.) * 0.41 - 4. * ridge,
            _ => 0.,
        };
        // Expose a small landing shelf even in continuous brine and lava.
        // Keep it submerged beyond the touchdown zone and leave high ground alone.
        let rise = h + offset;
        if key == "ocean" {
            return rise;
        }
        let r2 = (x - 96.).powi(2) + (z - 96.).powi(2);
        if r2 < 64. * 64. {
            rise.max(self.sea() as f32 + 5. + a * 2. - r2 * 0.014)
        } else {
            // A vent can rise from the sea floor. Multiplying by the local
            // shoreline mask would cut the cone into stacks at every fissure.
            let land = ramp(120., 400., r2.sqrt());
            if land == 0. || !matches!(key, "desert" | "frozen" | "volcanic") {
                return rise;
            }
            if key == "volcanic" {
                return self.volcanic_cone(x, z, rise, a, land);
            }
            let range = self
                .noise
                .fbm2(x * 0.00165 + 17., z * 0.00165 - 8., 2, 2., 0.28);
            // Independent drainage and uplift fields allow rivers to incise
            // plateaus. The channel centre and eroded flanks share one grade.
            let axis = self
                .noise
                .n2(0.0024 * x + 0.00065 * z + 13., 0.00164 * z - 5.);
            let across = (axis + 0.055 * a).abs();
            let sea = self.sea() as f32;
            let profile = if key == "desert" {
                let mesa = 42. * ramp(0.12, 0.26, range) + 30. * ramp(0.31, 0.41, range);
                let canyon = ramp(0.009, 0.13, across);
                let ledge = ramp(0.055, 0.072, across);
                let wadi = sea + 1.85 + 8. * range + 1.25 * a;
                // Wind strips the plateau tops: loose sand persists in
                // surrounding flats, with a bare cap above the escarpment.
                let height = rise + mesa - offset * ramp(0., 18., mesa);
                height.min(wadi + (height - wadi).max(0.) * (0.67 * canyon + 0.33 * ledge))
            } else {
                let massif =
                    140. * ramp(-0.02, 0.64, range) - 18. * ramp(0.08, 0.32, range) * ridge.powi(2);
                // Drowned U-shaped valleys floor out below sea level. Along
                // the inland reach they transition into tongues of blue ice.
                let fjord = sea - 14. + 44. * ramp(-0.14, 0.35, range) + 5. * a;
                let height = rise + massif;
                let wall = ramp(0.026, 0.18, across);
                height.min(fjord + (height - fjord).max(0.) * wall)
            };
            rise + land * (profile - rise)
        }
    }

    // A seeded vent per active province, with variable aspect, rim and
    // breached caldera. Include adjacent provinces so the toes cross borders.
    fn volcanic_cone(&self, x: f32, z: f32, terrain: f32, detail: f32, apron: f32) -> f32 {
        const SPAN: f32 = 764.;
        let (cx, cz) = ((x / SPAN).floor() as i32, (z / SPAN).floor() as i32);
        let mut surface = terrain;
        for iz in cz - 1..=cz + 1 {
            for ix in cx - 1..=cx + 1 {
                let mut rng = hash2(ix, iz, 0xBA5A, self.seed);
                if rng.next() < 0.26 {
                    continue;
                }
                let dx = x - (ix as f32 + 0.18 + rng.next() * 0.64) * SPAN;
                let dz = z - (iz as f32 + 0.18 + rng.next() * 0.64) * SPAN;
                let radius = 247. + 174. * rng.next();
                let distance = (dx * dx + dz * dz * (0.72 + 0.62 * rng.next())).sqrt() / radius;
                if distance >= 1. {
                    continue;
                }
                let rim = 0.11 + 0.14 * rng.next();
                let angle = dz.atan2(dx);
                let channel = (7. * angle + distance * 3. + detail).sin();
                let t = distance + (0.042 * channel + 0.11 * detail) * distance * (1. - distance);
                let mantle = (1. - (t - rim).max(0.) / (1. - rim)).powi(2);
                let bowl = (1. - ramp(0.35 * rim, rim, t)) * (0.22 + 0.32 * rng.next());
                let height = radius * (0.30 + 0.19 * rng.next());
                let cone = self.sea() as f32 - 9.
                    + height * (mantle - bowl)
                    + mantle * (detail * 16. + 5. * channel * ramp(0., rim, t));
                surface = surface.max(cone);
            }
        }
        terrain + apron * (surface - terrain)
    }

    /// Shared by both strata and the surface sinkholes. Two warped families
    /// of galleries meet in tall chambers, with a lower route down the fault.
    pub(super) fn galleries(&self, x: i32, z: i32, h: i32) -> Gallery {
        let (x, z) = (x as f32, z as f32);
        let phase = (self.seed % 997) as f32;
        let a = self
            .noise
            .fbm2(x * 0.016 + 23., z * 0.016 - 17., 2, 2., 0.5);
        let b = self
            .noise
            .fbm2(x * 0.013 - 61., z * 0.013 + 38., 2, 2., 0.5);
        let u = ((x + phase + 20. * a + 11. * b + 0.17 * z).rem_euclid(91.) - 45.5).abs();
        let v = ((z - phase + 19. * b - 12. * a - 0.09 * x).rem_euclid(113.) - 56.5).abs();
        let node = (1. - (u * u + v * v) / 144.).max(0.);
        let spine = (1. - u / 4.6).max(0.);
        let cross = (1. - v / 3.8).max(0.);
        let fault = spine * ramp(0.08, 0.28, b);
        let middle = 17. + 8. * a + 4. * b;
        let radius = (spine.max(cross) * 10.).sqrt() + node * 5.;
        let protected = (x - 119.).powi(2) + (z - 109.).powi(2) < 59. * 59.;
        let ceiling = if h > self.sea() + 5 && !protected && fault > 0.55 {
            h
        } else {
            h - 4
        };
        let roof = (middle + radius + fault * 75.).floor() as i32;
        Gallery {
            floor: (middle - radius - 8. * fault).ceil() as i32,
            roof: if radius > 0. { roof.min(ceiling) } else { -1 },
            deep: if v < 3. && a < 0.09 && h >= 16 {
                (8. + b * 4.) as i32
            } else {
                -20
            },
            opening: roof >= h && ceiling == h,
        }
    }
}
pub(super) struct Gallery {
    floor: i32,
    roof: i32,
    deep: i32,
    pub opening: bool,
}
impl Gallery {
    pub(super) fn contains(&self, y: i32) -> bool {
        (self.floor..=self.roof).contains(&y) || (y - self.deep).abs() <= 2
    }
    // Anchored minerals and stalactites, with headroom in the main passage.
    pub(super) fn decorate(
        &self,
        blocks: &mut [u8; TERRAIN_CELLS],
        x: i32,
        z: i32,
        planet: &str,
        mut rng: Rng,
    ) {
        let floor = self.floor.max(3);
        if self.roof - floor < 5 {
            return;
        }
        if blocks[lidx(x, floor - 1, z)] != AIR {
            let roll = rng.next();
            if roll < 0.036 {
                blocks[lidx(x, floor, z)] = match planet {
                    "frozen" => ICE,
                    "fungal" | "murk" => GLOW_SHROOM,
                    "hive" => HIVE,
                    "amber" => AMBER,
                    "ferrous" => IRON_ORE,
                    "volcanic" => OBSIDIAN,
                    "salt" => SALT,
                    _ => CRYSTAL,
                };
            } else if roll < 0.073 && floor > 4 {
                blocks[lidx(x, floor - 1, z)] = if floor < 12 { TITANIUM_ORE } else { COPPER_ORE };
            }
        }
        if !self.opening && rng.next() < 0.055 && blocks[lidx(x, self.roof + 1, z)] != AIR {
            let tooth = match planet {
                "frozen" => ICE,
                "volcanic" | "obsidian" => BASALT,
                "crystal" => CRYSTAL,
                _ => LIMESTONE,
            };
            for i in 0..=rng.range(3) as i32 {
                blocks[lidx(x, self.roof - i, z)] = tooth;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn calderas_are_broad_and_continuous_across_province_edges() {
        let g = WorldGen::new(11, data::biome_by_key("volcanic"));
        let cone = |x: f32, z: f32| g.volcanic_cone(x, z, 20., 0., 1.);
        let mut peak = (0, 0, 0);
        for i in -128..128 {
            for j in -128..128 {
                let (x, z) = (i * 10, j * 10);
                peak = peak.max((cone(x as f32, z as f32) as i32, x, z));
            }
        }
        let (height, x, z) = peak;
        assert!(height > 150);
        for (dx, dz) in [(-36, 0), (36, 0), (0, -36), (0, 36)] {
            assert!(cone((x + dx) as f32, (z + dz) as f32) > height as f32 * 0.4);
        }
        for i in -3..=3 {
            let edge = (i * 764) as f32;
            for j in -128..128 {
                let t = (j * 11) as f32;
                assert!((cone(edge - 0.01, t) - cone(edge + 0.01, t)).abs() < 0.25);
                assert!((cone(t, edge - 0.01) - cone(t, edge + 0.01)).abs() < 0.25);
            }
        }
    }

    #[test]
    fn fissures_reach_open_air_and_bedrock_survives() {
        let g = WorldGen::new(11, data::biome_by_key("lush"));
        let mut openings = 0;
        for z in -200..200 {
            for x in -200..200 {
                let h = g.height_at(x as f32, z as f32);
                let section = g.galleries(x, z, h);
                if section.opening {
                    assert!(h > g.sea() + 5);
                    openings += 1;
                    if openings <= 5 {
                        let blocks = g.gen_chunk_data(x.div_euclid(CHUNK), z.div_euclid(CHUNK));
                        let read = |y| blocks[lidx(x.rem_euclid(CHUNK), y, z.rem_euclid(CHUNK))];
                        assert_eq!(read(0), BARRIER);
                        assert_eq!(read(h), AIR);
                        assert_eq!(read(h - 3), AIR);
                    }
                }
            }
        }
        assert!(openings > 20 && openings < 4000, "{openings}");
    }
    #[test]
    fn distinct_planet_profiles_have_safe_landing_terrain() {
        let mut traces = std::collections::HashSet::new();
        for b in data::BIOMES {
            let g = WorldGen::new(11, b);
            let trace: Vec<_> = (-30..30)
                .map(|i| g.height_at((i * 13) as f32, (i * 19) as f32))
                .collect();
            assert!(trace.iter().all(|&h| (3..=TERRAIN_H - 9).contains(&h)));
            assert!(traces.insert(trace), "{}", b.key);
            assert!(
                (-10..=10).any(|x| (-10..=10)
                    .any(|z| g.height_at(96. + x as f32 * 4., 96. + z as f32 * 4.) > g.sea() + 1)),
                "{}",
                b.key
            );
        }
    }
}
