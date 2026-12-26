//! Terrain shared by the physical world, horizon, map and orbital compositor.
use super::*;
use crate::planet_scale::smoothstep as ramp;

impl WorldGen {
    /// Each impact belongs to one source cell, but its ejecta fan may cross
    /// the cell boundary. Query only cells whose maximum radius reaches us.
    pub(super) fn crater_field(
        &self,
        wx: f32,
        wz: f32,
        cell: i32,
        chance: f32,
        r0: f32,
        r1: f32,
        rim: f32,
        floor: f32,
    ) -> f32 {
        let x = wx / cell as f32;
        let z = wz / cell as f32;
        let reach = r1 * 1.4 - 0.15;
        let span = |q: f32| (q - reach).floor() as i32..=(q + reach).floor() as i32;
        let mut relief = 0.;
        for iz in span(z) {
            for ix in span(x) {
                let mut rnd = hash2(ix, iz, 0xCEA7 ^ cell as u32, self.seed);
                if rnd.next() > chance {
                    continue;
                }
                let dx = x - (ix as f32 + 0.15 + rnd.next() * 0.7);
                let dz = z - (iz as f32 + 0.15 + rnd.next() * 0.7);
                let radius = r1 * (0.6 + rnd.next() * 0.8);
                let d2 = dx * dx + dz * dz;
                if d2 >= radius * radius {
                    continue;
                }
                // One shared scale keeps the inner bowl inside its rim.
                let u = d2.sqrt() / radius;
                let knee = r0 / r1;
                let crest = knee + 0.19;
                let bowl = 1. - ramp(knee * 0.35, crest, u);
                let lip = ramp(knee * 0.78, crest, u) * (1. - ramp(crest, 1., u));
                relief += rim * lip - floor * bowl;
            }
        }
        relief
    }

    fn spire_field(&self, wx: f32, wz: f32, freq: f32, th: f32, gain: f32, cap: f32) -> f32 {
        let b = self.noise.fbm2(wx * freq, wz * freq, 4, 2.0, 0.5);
        let m = (b - th).max(0.0);
        (m * m * gain).min(cap)
    }

    pub(super) fn hex_dome(&self, wx: f32, wz: f32, cell: f32) -> f32 {
        let q = (0.577_350_26 * wx - wz / 3.0) / cell;
        let r = (0.666_666_7 * wz) / cell;
        // Measure distance to each of the three pairs of opposite sides of
        // the nearest hexagon. Independent axial rounding cuts off two corners.
        let mut dq = q - q.round();
        let mut dr = r - r.round();
        let ds = -q - r - (-q - r).round();
        if dq.abs() > dr.abs() && dq.abs() > ds.abs() {
            dq = -dr - ds;
        } else if dr.abs() > ds.abs() {
            dr = -dq - ds;
        }
        let edge = (2. * dq + dr)
            .abs()
            .max((dq + 2. * dr).abs())
            .max((dq - dr).abs());
        18. * (1. - ramp(0.18, 1., edge))
    }

    /// Return the bottom Y and distance up to the inclusive living surface.
    /// Thin, tapering shelves spread out from suspended mineral keels.
    pub(crate) fn float_island_at(&self, wx: f32, wz: f32) -> Option<(i32, i32)> {
        let (x, z) = crate::cube::sample(wx, wz);
        let n = &self.noise;
        let mask = n.fbm2(x * 0.0052, z * 0.0052, 3, 2.04, 0.48);
        if mask <= 0.247 {
            return None;
        }
        // Keep the landing corridor clear and taper shelves before the map
        // projection changes direction across a chart edge.
        let landing = (x - 96.).powi(2) + (z - 96.).powi(2);
        let d = crate::cube::direction(bevy::math::DVec2::new(x as f64 + 0.5, z as f64 + 0.5))
            .as_vec3()
            .abs();
        let second = d.x.min(d.y).max(d.y.min(d.z)).max(d.z.min(d.x));
        let mask = mask
            * ramp(48. * 48., 100. * 100., landing)
            * ramp(0.001, 0.013, d.max_element() - second);
        if mask <= 0.247 {
            return None;
        }
        let body = n.fbm2(x * 0.014 + 31., z * 0.014 - 17., 3, 2., 0.45);
        let core = ramp(0.247, 0.55, mask);
        let top = (104. + 21. * n.n2(x * 0.0016, z * 0.0016 + 22.) + 7. * body + core * 5.) as i32;
        let thickness = 2 + (core * (21. + 10. * body)) as i32;
        Some((top - thickness, thickness))
    }

    /// Occupied interval, inclusive at both ends. The gap below the shelf
    /// must survive every LOD ring that supports disconnected geometry.
    pub(crate) fn island_span(&self, x: f32, z: f32, ground: i32) -> Option<(i32, i32)> {
        if self.biome.key != "alien" {
            return None;
        }
        let (base, thick) = self.float_island_at(x, z)?;
        (ground + 6 <= base).then_some((base, base + thick))
    }

    /// The highest geological surface seen by maps and orbital cameras.
    /// The voxel generator still needs the lower column underneath the shelf.
    pub(crate) fn skyward_column(&self, x: f32, z: f32) -> (i32, Option<(&'static str, f32, f32)>) {
        let ground = self.column(x, z);
        if let Some((_, top)) = self.island_span(x, z, ground.0) {
            (top, Some(("alien", 0., 0.)))
        } else {
            ground
        }
    }

    /// Terrain height (blocks) at (wx, wz), with headroom for trees.
    pub fn height_at(&self, wx: f32, wz: f32) -> i32 {
        let (wx, wz) = crate::cube::sample(wx, wz);
        if self.biome.key == "lush" {
            return self.origin(wx, wz).0;
        }
        self.offworld_height(wx, wz)
    }

    pub(super) fn offworld_height(&self, wx: f32, wz: f32) -> i32 {
        let ch = self.axes;
        let rugged = ch.rugged;
        let t = self.biome.terrain;
        let n = &self.noise;
        let h = match t {
            "dunes" => {
                let (q0, q1) = self.warp_xz(wx, wz, 210.0);
                let base = n.fbm2(q0 * 0.0052, q1 * 0.0052, 5, 2.0, 0.5) * 0.5 + 0.5;
                let ripple = (wx * 0.016 + n.fbm2(wx * 0.004, wz * 0.004, 3, 2.0, 0.5) * 2.6).sin();
                SEA as f32 - 2.0
                    + base * 24.0 * rugged
                    + ripple * ripple * 7.0 * rugged
                    + self.crater_field(wx, wz, 90, 0.12, 0.16, 0.38, 10.0, 10.0)
            }
            "mesa" => {
                let (q0, q1) = self.warp_xz(wx, wz, 150.0);
                let steps = 3.0 + (ch.temp * 2.0).floor();
                let mut v = n.fbm2(q0 * 0.0042, q1 * 0.0042, 5, 2.0, 0.5) * 0.5 + 0.5;
                v = (v * steps).round() / steps;
                SEA as f32 - 8.0
                    + v * 44.0 * rugged
                    + n.fbm2(wx * 0.05, wz * 0.05, 3, 2.0, 0.5) * 2.0
            }
            "volcanic" => {
                let (q0, q1) = self.warp_xz(wx, wz, 130.0);
                let b = n.fbm2(q0 * 0.0065, q1 * 0.0065, 5, 2.0, 0.5);
                let ridge =
                    (1.0 - n.fbm2(q0 * 0.0105 + 40.0, q1 * 0.0105, 4, 2.0, 0.5).abs() * 1.7 - 0.18)
                        .max(0.0);
                let basin = n.fbm2(wx * 0.006 + 55.0, wz * 0.006 - 21.0, 2, 2.0, 0.5) * 0.5 + 0.5;
                SEA as f32 - 10.0
                    + ridge * 26.0 * rugged
                    + b * 10.0
                    + (basin - 0.5) * 20.0
                    + self.spire_field(wx, wz, 0.008, 0.58, 37.0, 24.0) * rugged
                    + self.crater_field(wx, wz, 110, 0.3, 0.14, 0.34, 13.0, 16.0)
            }
            "archipelago" => {
                // Signed shelf height. Keep the shoreline slope continuous and
                // reserve the steeper relief for the interior of large islands.
                let (qx, qz) = self.warp_xz(wx, wz, 48.0);
                let shelf = n.fbm2(qx * 0.0038, qz * 0.0038, 4, 2.0, 0.46);
                let coast = n.fbm2(wx * 0.014, wz * 0.014, 3, 2.0, 0.48);
                let d = shelf - 0.155;
                let inland = d.max(0.0);
                let terrain = d * 33.0 + inland * inland * 28.0 * rugged + coast * 4.0;
                // Ensure the landing search around (96,96) has dry ground.
                // Blend the headland into the noise field below the shoreline.
                let r2 = ((wx - 96.0) / 56.0).powi(2) + ((wz - 96.0) / 44.0).powi(2);
                let headland = 8.0 - 12.0 * r2 + coast * 6.0;
                self.sea() as f32 + terrain.max(headland)
            }
            "glacial" => {
                let b = n.fbm2(wx * 0.0042, wz * 0.0042, 4, 2.0, 0.5) * 0.5 + 0.5;
                let ridge = 1.0 - n.fbm2(wx * 0.008 + 9.0, wz * 0.008, 4, 2.0, 0.5).abs();
                SEA as f32 - 2.0 + b * 14.0 * rugged + ridge.powi(3) * 26.0 * rugged
            }
            "flats" => {
                let b = n.fbm2(wx * 0.004, wz * 0.004, 4, 2.0, 0.5) * 0.5 + 0.5;
                SEA as f32 - 1.0
                    + (b - 0.5) * 10.0 * rugged
                    + self.crater_field(wx, wz, 120, 0.22, 0.12, 0.3, 7.0, 9.0)
            }
            "swamp" => {
                let (q0, q1) = self.warp_xz(wx, wz, 180.0);
                let b = n.fbm2(q0 * 0.0038, q1 * 0.0038, 4, 2.0, 0.5) * 0.5 + 0.5;
                let v = n.fbm2(wx * 0.004 + 9.0, wz * 0.004, 2, 2.0, 0.5) * 0.5 + 0.5;
                let m = ((v - 0.48) / 0.19).max(0.0);
                SEA as f32 - 1.0
                    + (b - 0.5) * 10.0 * rugged
                    + (wx * 0.013 + wz * 0.021).sin() * 1.6
                    + m.powf(1.5) * 20.0 * rugged
            }
            "shatter" => {
                let (q0, q1) = self.warp_xz(wx, wz, 90.0);
                let ridge = 1.0 - n.fbm2(q0 * 0.009 + 17.0, q1 * 0.009, 4, 2.0, 0.5).abs();
                let mut v = ridge.powf(1.4) * 40.0 * rugged;
                v = (v / 7.0).round() * 7.0;
                SEA as f32 - 6.0 + v + n.fbm2(wx * 0.05, wz * 0.05, 3, 2.0, 0.5) * 2.0
            }
            "hive" => {
                let b = n.fbm2(wx * 0.004, wz * 0.004, 4, 2.0, 0.5) * 0.5 + 0.5;
                SEA as f32 - 2.0
                    + (b - 0.5) * 12.0 * rugged
                    + self.hex_dome(wx, wz, 34.0) * (0.8 + ch.wet * 0.5)
            }
            "alien" => {
                let (q0, q1) = self.warp_xz(wx, wz, 160.0);
                let b = n.fbm2(q0 * 0.0055, q1 * 0.0055, 5, 2.0, 0.5);
                let spire = (n.fbm2(q0 * 0.012, q1 * 0.012, 4, 2.0, 0.5) - 0.45)
                    .max(0.0)
                    .powf(1.6);
                SEA as f32 - 6.0 + (b * 0.5 + 0.5) * 18.0 * rugged + spire * 44.0 * rugged
            }
            _ => {
                // continental
                let (q0, q1) = self.warp_xz(wx, wz, 72.0);
                let b = n.fbm2(q0 * 0.005, q1 * 0.005, 5, 2.0, 0.5);
                SEA as f32 - 5.0
                    + (b * 0.5 + 0.5) * 30.0 * rugged
                    + n.fbm2(wx * 0.05, wz * 0.05, 3, 2.0, 0.5) * 3.5
            }
        };
        let amp: f32 = match t {
            "continental" => 12.0,
            "dunes" => 8.0,
            "mesa" => 8.0,
            "volcanic" => 4.0,
            "glacial" => 8.0,
            "flats" => 4.0,
            "shatter" => 6.0,
            "hive" => 6.0,
            "alien" => 6.0,
            "archipelago" => 0.0,
            "swamp" => 3.0,
            _ => 12.0,
        };
        let h = if amp == 0. {
            h
        } else {
            h + n.fbm2(wx * 0.0028, wz * 0.0028, 2, 2.0, 0.5) * amp * rugged
        };
        (crate::cube::elevation(wx, wz, self.relief(wx, wz, h), self.sea(), self.seed) as i32)
            .clamp(3, TERRAIN_H - 9)
    }

    /// Sub-biome index + definition for a column.
    pub fn sub_at(&self, wx: f32, wz: f32) -> Option<(&'static str, f32, f32)> {
        self.column(wx, wz).1
    }

    // Choose a substrate together with its harvestable understory. Heights
    // here are the final, folded voxel heights used by the coastline and LOD.
    pub(super) fn offworld_profile(
        &self,
        wx: f32,
        wz: f32,
        height: i32,
    ) -> Option<(&'static str, f32, f32)> {
        let d = height - self.sea();
        match self.biome.key {
            "desert" if d > 36 => {
                return Some(if d > 76 {
                    ("chalk", 0., 0.4)
                } else {
                    ("redbed", 0., 0.85)
                });
            }
            "desert" if d <= 2 => return Some(("sand", 0., 1.6)),
            "frozen" | "crystal" if d <= 8 => return Some(("blue_ice", 0., 0.45)),
            "frozen" if d > 83 => return Some(("snow", 0., 0.)),
            "ocean" if d <= -12 => return Some(("silt", 0., 0.)),
            "ocean" if d < -1 => return Some(("coralstone", 0., 0.)),
            "ocean" if d <= 1 => return Some(("sand", 0., 1.3)),
            "ocean" if d <= 4 => return Some(("beach_sand", 1.7, 2.4)),
            "ocean" => return Some(("loam", 1.5, 2.8)),
            "murk" if d <= 0 => return Some(("tidal_mud", 0., 0.)),
            "redmoss" if d > 29 => return Some(("redbed", 0., 0.45)),
            "ferrous" if d > 41 => return Some(("basalt", 0., 0.2)),
            "hive" if d <= -3 => return Some(("amber", 0., 0.)),
            "amber" if d <= 5 => return Some(("sand", 0., 0.5)),
            _ => {}
        }
        if self.biome.key == "volcanic" {
            // Wind-stretched ash deposits broken by narrower cooled flows.
            // Use the same world field for voxel, map and horizon samples.
            let dust = self.noise.fbm2(
                wx * 0.010 + wz * 0.004,
                wz * 0.018 - wx * 0.008,
                3,
                2.02,
                0.46,
            );
            return Some(if dust > 0.20 {
                ("ash", 0., 0.22)
            } else if dust < -0.29 {
                ("obsidian", 0., 0.)
            } else {
                ("basalt", 0., 0.35)
            });
        }
        let sub = self.biome.sub;
        if sub.is_empty() {
            return None;
        }
        let ch = self.axes;
        let m = self.noise.fbm2(
            wx * 0.0016 + ch.temp * 91.0,
            wz * 0.0016 - ch.wet * 57.0,
            3,
            2.0,
            0.5,
        ) * 0.5
            + 0.5;
        if self.biome.key == "desert" {
            return Some(if m > 0.63 {
                ("dune_sand", 0., 1.3)
            } else if m < 0.35 {
                ("redbed", 0., 0.75)
            } else {
                ("sand", 0.65, 1.6)
            });
        }
        if self.biome.key == "alien" && m < 0.37 {
            return Some(("murk", 0.55, 2.4));
        }
        let idx = ((m * sub.len() as f32) as usize).min(sub.len() - 1);
        let s = sub[idx];
        if s.0.is_empty() && s.1 == 0.0 && s.2 == 0.0 {
            return None;
        }
        Some(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ejecta_cross_their_source_cell_without_a_cliff() {
        let g = WorldGen::new(7777, data::biome_by_key("volcanic"));
        let field = |x, z| g.crater_field(x, z, 110, 1., 0.14, 0.34, 13., 16.);
        let mut samples = 0;
        for edge in -4..=4 {
            let x = (edge * 110) as f32;
            for i in -128..128 {
                let z = (i * 3) as f32;
                let (a, b) = (field(x - 0.01, z), field(x + 0.01, z));
                assert!((a - b).abs() < 0.25);
                samples += usize::from(a.abs() > 1.);
                assert!((field(z, x - 0.01) - field(z, x + 0.01)).abs() < 0.25);
            }
        }
        assert!(samples > 30);
    }

    #[test]
    fn glacier_outlets_and_dry_channels_have_distinct_water_budgets() {
        for (key, low, high, bed) in [
            ("desert", 0.001, 0.05, ids::SAND),
            ("frozen", 0.07, 0.26, ids::BLUE_ICE),
        ] {
            let g = WorldGen::new(11, data::biome_by_key(key));
            let mut water = 0;
            let mut count = 0;
            for z in -64..64 {
                for x in -64..64 {
                    let (h, sub) = g.column((x * 21) as f32, (z * 21) as f32);
                    if h < g.sea() {
                        assert_eq!(g.surface_block(h, sub.map(|s| s.0)), bed);
                        water += 1;
                    }
                    count += 1;
                }
            }
            let fraction = water as f32 / count as f32;
            assert!(
                (low..high).contains(&fraction),
                "{key} has {fraction} water"
            );
        }
    }

    #[test]
    fn suspended_terrain_has_a_solid_lid_at_the_predicted_altitude() {
        let g = WorldGen::new(11, data::biome_by_key("alien"));
        for seed in 1..=32 {
            let other = WorldGen::new(seed, g.biome);
            assert!(other.float_island_at(96., 96.).is_none());
        }
        let mut checks = 0;
        for cz in -8..=8 {
            for cx in -8..=8 {
                let (x, z) = ((cx * CHUNK + 5) as f32, (cz * CHUNK + 8) as f32);
                if let Some((base, thick)) = g.float_island_at(x, z)
                    && g.height_at(x, z) + 6 <= base
                {
                    let blocks = g.gen_chunk_data(cx, cz);
                    assert_eq!(
                        g.skyward_column(x, z),
                        (base + thick, Some(("alien", 0., 0.)))
                    );
                    assert_eq!(blocks[lidx(5, base + thick, 8)], ids::ALIEN);
                    assert_eq!(blocks[lidx(5, base - 2, 8)], ids::AIR);
                    assert!(
                        (base..=base + thick)
                            .all(|h| data::block_by_id(blocks[lidx(5, h, 8)]).solid)
                    );
                    checks += 1;
                    if checks >= 8 {
                        return;
                    }
                }
            }
        }
        panic!("only found {checks} islands");
    }
}
