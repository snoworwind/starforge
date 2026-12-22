//! Ordered plots, terraced approaches and chunk-clipped building stamps.
use super::*;
use ids::*;

pub(super) fn lots(g: &WorldGen, x: i32, z: i32, rotation: usize) -> Vec<(i32, i32, i32)> {
    let mut plots = Vec::new();
    let center = g.height_at(x as f32, z as f32);
    if center > TERRAIN_H - 15 {
        return plots;
    }
    for (dx, dz) in [
        (0, -11),
        (11, 11),
        (-11, -11),
        (0, 11),
        (11, -11),
        (-11, 11),
    ] {
        let (dx, dz) = if rotation.is_multiple_of(2) {
            (dx, dz)
        } else {
            (-dx, -dz)
        };
        let (hx, hz) = (x + dx, z + dz);
        let height = |u: i32, v: i32| g.height_at((hx + u) as f32, (hz + v) as f32);
        let h = height(0, 0);
        if h <= g.sea() + 1 || h > TERRAIN_H - 14 || (h - center).abs() > 5 {
            continue;
        }
        if [(-4, -4), (-4, 4), (4, -4), (4, 4), (0, -dz / 2)]
            .iter()
            .all(|&(u, v)| {
                let y = height(u, v);
                y > g.sea() && (y - h).abs() <= 4
            })
        {
            plots.push((hx, hz, h));
        }
    }
    plots
}

// A single world column is owned by exactly one chunk. Build in local floor
// coordinates so foundations, paths and doorways meet across chunk borders.
struct Column<'a> {
    blocks: &'a mut [u8; TERRAIN_CELLS],
    x: i32,
    z: i32,
    floor: i32,
}
impl Column<'_> {
    fn put(&mut self, dy: i32, id: u8) {
        set_local(self.blocks, self.x, self.floor + dy, self.z, id);
    }
    fn grade(&mut self, ground: i32, paving: u8) {
        for dy in (ground - self.floor - 1).min(-1)..0 {
            self.put(dy, DARK_PANEL);
        }
        self.put(0, paving);
        for dy in 1..=(ground - self.floor + 13).max(12) {
            self.put(dy, AIR);
        }
    }
    // Local +v faces the concourse. Clip the pod corners, then wrap the hull
    // around the pressure window. No inert machine blocks are stamped here.
    fn module(&mut self, u: i32, v: i32, kind: usize, cold: bool) {
        let (a, b) = (u.abs(), v.abs());
        let radius = a.max(b).max((a + b - 2).max(0));
        let accent = if cold { ICE_PANEL } else { COPPER_BLOCK };
        let light = CRYSTAL_LAMP;
        let canopy = kind == 2;
        let tower = kind == 0;
        let garden = kind == 4;
        if radius > 4 {
            return;
        }
        if radius == 4 {
            if (a == 4 && b == 1) || (b == 4 && a == 2) {
                for dy in 1..=4 {
                    self.put(dy, if dy == 3 { light } else { DARK_PANEL });
                }
                self.put(5, accent);
            } else if v == 4 && a <= 1 {
                self.put(0, if a == 1 { WARNING_BLOCK } else { GRATING });
                self.put(4, if a == 0 { light } else { WHITE_PANEL });
            }
            return;
        }
        let edge = radius == 3;
        let door = v == 3 && a == 0;
        if edge && !door && (!canopy || a + b == 5) {
            for dy in 1..=4 {
                self.put(
                    dy,
                    match dy {
                        1 => DARK_PANEL,
                        4 => {
                            if a + b == 5 {
                                accent
                            } else {
                                WHITE_PANEL
                            }
                        }
                        _ if a + b == 5 => WHITE_PANEL,
                        _ if v == 3 && a == 1 => light,
                        _ if garden => GLASS,
                        _ => REINFORCED_GLASS,
                    },
                );
            }
        }
        if door {
            self.put(4, light);
        }
        if !edge {
            if garden {
                if a == 1 {
                    self.put(0, WATER);
                }
                if a == 2 {
                    self.put(0, LOAM);
                    self.put(1, if v % 2 == 0 { REEDS } else { LAVENDER });
                }
            } else if v == -2 || (a == 2 && v <= 0) {
                self.put(1, WHITE_PANEL);
                self.put(
                    2,
                    if a == 0 {
                        light
                    } else {
                        if kind == 1 { GRATING } else { ICE_PANEL }
                    },
                );
            } else if canopy && a == 2 {
                self.put(1, METAL);
                self.put(2, AMBER_GLASS);
            } else if kind >= 3 && a == 2 && v == 1 {
                self.put(1, ICE_PANEL);
            }
        }
        self.put(
            5,
            if edge {
                if canopy { accent } else { WHITE_PANEL }
            } else if garden {
                GLASS
            } else if radius == 1 {
                light
            } else {
                DARK_PANEL
            },
        );
        if tower {
            // Narrow lift shaft, cantilevered observation deck, radio mast.
            if radius <= 1 {
                for dy in 6..=7 {
                    self.put(dy, if a == 0 { light } else { METAL });
                }
            }
            self.put(8, if edge { accent } else { DARK_PANEL });
            self.put(
                9,
                if edge && a + b != 5 {
                    REINFORCED_GLASS
                } else if edge {
                    WHITE_PANEL
                } else {
                    AIR
                },
            );
            self.put(10, if edge { WHITE_PANEL } else { DARK_PANEL });
            if a == 0 && b == 0 {
                self.put(11, METAL);
                self.put(12, GRATING);
                self.put(13, light);
            }
            if a == 2 && v == 0 {
                self.put(11, light);
            }
            if b == 0 && a == 1 {
                self.put(11, WHITE_PANEL);
            }
        } else if garden && radius <= 2 {
            self.put(6, if radius == 2 { WHITE_PANEL } else { GLASS });
        } else if kind == 1 && a == 2 && v < 0 {
            for y in 6..=7 {
                self.put(y, GRATING);
            }
            self.put(8, WARNING_BLOCK);
        } else if canopy && radius <= 2 {
            self.put(6, if a == 0 { light } else { ICE_PANEL });
        } else if kind == 3 && radius <= 2 {
            self.put(
                6,
                if a == 2 || b == 2 {
                    WHITE_PANEL
                } else {
                    AMBER_GLASS
                },
            );
        } else if kind == 5 && b <= 1 {
            self.put(6, if a == 0 { GRATING } else { ICE_PANEL });
            if u == 0 && v == 0 {
                self.put(7, METAL);
                self.put(8, light);
            }
        }
    }
}

pub(super) fn village(
    g: &WorldGen,
    blocks: &mut [u8; TERRAIN_CELLS],
    chunk: (i32, i32),
    center: (i32, i32, i32),
    plots: &[(i32, i32, i32)],
) {
    let (x, z, h) = center;
    let (x0, z0) = chunk;
    let cold = matches!(
        g.column(x as f32, z as f32).1.map(|s| s.0),
        Some("snow" | "podzol" | "granite")
    );
    for wx in x0.max(x - 15)..=(x0 + CHUNK - 1).min(x + 15) {
        for wz in z0.max(z - 15)..=(z0 + CHUNK - 1).min(z + 15) {
            let (dx, dz) = (wx - x, wz - z);
            let mut col = Column {
                blocks,
                x: wx - x0,
                z: wz - z0,
                floor: h,
            };
            let ground = g.height_at(wx as f32, wz as f32);
            if dx.abs() <= 4 && dz.abs() <= 4 || (dx.abs() <= 12 && dz.abs() <= 1) {
                col.grade(
                    ground,
                    if (dx + dz) % 3 == 0 {
                        GRATING
                    } else {
                        DARK_PANEL
                    },
                );
                if dx == 0 && dz == 0 {
                    col.put(1, DARK_PANEL);
                    col.put(2, REINFORCED_GLASS);
                    col.put(3, LAMP);
                } else if dx.abs() == 3 && dz.abs() == 3 {
                    col.put(1, METAL);
                    col.put(2, CRYSTAL_LAMP);
                }
            }
            for (kind, &(hx, hz, hh)) in plots.iter().enumerate() {
                let u = wx - hx;
                let v = (wz - hz) * (z - hz).signum();
                if u.abs() <= 4 && v.abs() <= 4 {
                    col.floor = hh;
                    col.grade(
                        ground,
                        if u.abs() <= 3 && v.abs() <= 3 {
                            HABITAT_FLOOR
                        } else {
                            GRATING
                        },
                    );
                    col.module(u, v, kind, cold);
                } else if u.abs() <= 1 && (5..=9).contains(&v) {
                    // Five intermediate steps, hence |height change| <= 1.
                    col.floor = h + ((hh - h) as f32 * (10 - v) as f32 / 6.).round() as i32;
                    col.grade(
                        ground,
                        if u == 0 {
                            GRATING
                        } else if v % 3 == 0 {
                            ICE_PANEL
                        } else {
                            WHITE_PANEL
                        },
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn origin_has_buildable_plots_across_seeds() {
        for seed in 1..=32 {
            let g = WorldGen::new(seed, data::biome_by_key("lush"));
            let plan = g.plan_in_cell(0, 0).unwrap();
            let Structure::Village { x, z, huts, .. } = &plan.layout else {
                panic!("missing village for {seed}")
            };
            assert_eq!((*x, *z), (144, 120));
            assert!(huts.len() >= 5, "seed {seed}: {huts:?}");
        }
    }
    #[test]
    fn village_roads_and_roof_survive_chunk_boundaries() {
        let mut w = World::new(11, "lush", 4);
        for cz in 6..=8 {
            for cx in 8..=9 {
                w.ensure_chunk(cx, cz);
            }
        }
        let p = w.g.plan_in_cell(0, 0).unwrap();
        let Structure::Village { x, z, h, huts } = p.layout.clone() else {
            panic!()
        };
        assert_eq!(w.get(x, h + 3, z), LAMP);
        let (tx, tz, th) = huts[0];
        assert_eq!(w.get(tx, th + 13, tz), CRYSTAL_LAMP);
        for &(hx, hz, hh) in &huts {
            let sign = (z - hz).signum();
            for step in 3..=10 {
                let f = if step <= 4 {
                    hh
                } else {
                    h + ((hh - h) as f32 * (10 - step) as f32 / 6.).round() as i32
                };
                let zz = hz + step * sign;
                assert!(data::block_by_id(w.get(hx, f, zz)).solid);
                assert_eq!(w.get(hx, f + 1, zz), AIR);
                assert_eq!(w.get(hx, f + 2, zz), AIR);
            }
        }
    }
}
