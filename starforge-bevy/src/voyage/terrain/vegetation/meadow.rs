//! Meadow clumps are planted in fixed metre coordinates. Each blade has
//! physical width and taper. Detailed knees converge on the same endpoints
//! as the shorter distant blades, without alpha-tested grass planes.
use super::*;
use std::f32::consts::TAU;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Herb {
    Reed,
    Oat,
    Sedge,
    Tussock,
    Flower,
}

impl Herb {
    fn at(level: f32, dry: f32, shade: f32, wind: f32, gene: f32) -> Self {
        if level < 8. && dry < 0.54 {
            Self::Reed
        } else if shade > 0.60 {
            Self::Sedge
        } else if dry > 0.65 || level > 2150. {
            Self::Tussock
        } else if wind > 0.13 && gene < 0.17 {
            Self::Flower
        } else {
            Self::Oat
        }
    }

    fn shape(self) -> (f32, f32, f32, Vec3) {
        // Stature, blade width, curvature and unbleached colour.
        match self {
            Self::Reed => (2.72, 1.32, 0.34, Vec3::new(0.116, 0.179, 0.031)),
            Self::Oat => (1.28, 0.91, 1., Vec3::new(0.059, 0.156, 0.022)),
            Self::Sedge => (0.95, 2.15, 1.34, Vec3::new(0.031, 0.112, 0.037)),
            Self::Tussock => (0.69, 0.88, 1.45, Vec3::new(0.137, 0.14, 0.049)),
            Self::Flower => (1.38, 1.12, 0.53, Vec3::new(0.052, 0.163, 0.024)),
        }
    }
}

#[derive(Clone, Copy)]
struct Tuft {
    rank: f32,
    root: Vec3,
    lod: f32,
    wind: f32,
    growth: f32,
    dry: f32,
    herb: Herb,
    seed: u32,
}

impl Tuft {
    fn blades(self) -> usize {
        if self.lod < 14. {
            9
        } else if self.lod < 24. {
            5
        } else {
            3
        }
    }
    fn head(self) -> usize {
        if self.lod > 22. || self.growth < 0.56 {
            return 0;
        }
        match self.herb {
            Herb::Flower => 6,
            Herb::Oat if self.wind > 0.15 => 2,
            Herb::Reed => 2,
            _ => 0,
        }
    }
    fn cost(self) -> usize {
        self.blades() + if self.lod < 14. { 8 } else { 0 } + self.head()
    }
    fn emit(self, mesh: &mut Batch, edge: f32) {
        let Tuft {
            rank,
            root,
            lod,
            wind,
            growth,
            dry,
            herb,
            seed,
        } = self;
        let vigor = growth * smooth((edge - rank) / (0.43 * edge));
        if vigor < 0.035 {
            return;
        }
        let mut rnd = fate(seed);
        let (stature, width, curve, fresh) = herb.shape();
        let tint = fresh.lerp(
            Vec3::new(0.36, 0.236, 0.069),
            (dry * 0.66 + wind * 0.32 + 0.15 * rnd()).clamp(0., 1.),
        );
        let extent = (0.22 + 0.23 * rnd() + 0.11 * wind).max(0.14) * vigor * stature;
        let bend_strength = smooth((14. - lod) / 7.);
        for blade in 0..self.blades() {
            let dir = radial(rnd() * TAU);
            let a = root + dir * (rnd() * 0.137) - Vec3::Y * 0.036;
            let len = extent * (0.69 + rnd() * 0.66);
            let spread =
                dir.cross(Vec3::Y) * (0.008 + 0.010 * rnd()) * width * (1. + (lod * 0.026).min(1.));
            let bend = (dir * (0.22 + rnd() * 0.51) + Vec3::X * (0.22 + wind * 0.32)) * len * curve;
            let top = a + Vec3::Y * len + bend;
            let blade_phase = rnd();
            let j = mesh.positions.len() as u32;
            let mut point = |v: Vec3, shade: f32, flex: f32| {
                mesh.vertex(
                    v,
                    (tint * shade).extend(1.).to_array(),
                    Vec2::new(flex, blade_phase),
                )
            };
            point(a - spread, 0.23, 0.);
            point(a + spread, 0.35, 0.);
            if lod < 14. && blade < 4 {
                let knee = a.lerp(top, 0.68) - bend * (0.4 * bend_strength);
                let edge = spread * (0.32 + 0.35 * bend_strength);
                point(knee - edge, 0.87, 0.45);
                point(knee + edge, 1.03, 0.45);
                point(top, 1.31 + rnd() * 0.43, 1.);
                mesh.idx
                    .extend([j, j + 1, j + 2, j + 2, j + 1, j + 3, j + 2, j + 3, j + 4]);
            } else {
                point(top, 1.31 + rnd() * 0.43, 1.);
                mesh.idx.extend([j, j + 1, j + 2]);
            }
            // Colour patches follow the local noise field. Geometry for
            // blossoms and seed heads shares the same opaque meadow draw.
            if blade == 0 {
                let tip_uv = Vec2::new(1., blade_phase);
                match self.head() {
                    6 => {
                        let petal = if wind > 0.50 {
                            Vec3::new(0.94, 0.61, 0.048)
                        } else if wind > 0.31 {
                            Vec3::new(0.49, 0.31, 0.75)
                        } else {
                            Vec3::new(0.89, 0.85, 0.71)
                        };
                        let first = mesh.positions.len() as u32;
                        mesh.vertex(top, [0.70, 0.36, 0.031, 1.], tip_uv);
                        for i in 0..6 {
                            let p = top
                                + (radial(i as f32 * TAU / 6.) + Vec3::Y * 0.31) * (vigor * 0.029);
                            mesh.vertex(p, petal.extend(1.).to_array(), tip_uv);
                            mesh.idx
                                .extend([first, first + i + 1, first + (i + 1) % 6 + 1]);
                        }
                    }
                    2 => {
                        let s = spread * 0.94;
                        let end = top + (Vec3::Y + dir * 0.72) * len * 0.34;
                        let mid = top.lerp(end, 0.38);
                        let ink = tint.lerp(Vec3::new(0.55, 0.39, 0.15), 0.68);
                        let first = mesh.positions.len() as u32;
                        for p in [top, mid - s, mid + s, end] {
                            mesh.vertex(p, ink.extend(1.).to_array(), tip_uv);
                        }
                        mesh.idx.extend([
                            first,
                            first + 1,
                            first + 2,
                            first + 2,
                            first + 1,
                            first + 3,
                        ]);
                    }
                    _ => (),
                }
            }
        }
    }
}

pub(super) fn grow(
    p: Position,
    site: Option<Landing>,
    ground: &Batch,
    climate: Climate,
    grove: &mut Grove,
) {
    let radius = p.radius();
    let mut tufts = Vec::with_capacity(21_000);
    plots(p, 0.264, 61., 0, |n, q, d, seed| {
        let mut rnd = fate(seed ^ 0x494f_2f85);
        let reach = 24. + 37. * rnd().powi(2);
        if d > reach {
            return true;
        }
        let world = n * radius;
        let wind = noise(world / 3.5) as f32;
        let Some(y) = soil(ground, q, 0.31) else {
            return true;
        };
        let dry = climate.aridity(world, y);
        let cover = climate.canopy(world, y);
        let vigour = climate.grass(y, dry, cover);
        if rnd() >= vigour * (1. + 0.42 * wind) {
            return true;
        }
        let land = site.map_or(f32::INFINITY, |a| a.distance(n) as f32);
        let growth =
            vigour.sqrt() * (0.36 + 0.64 * smooth((land - 18.) / 23.)) * smooth((y - 2.4) / 4.);
        if growth > 0.04 {
            tufts.push(Tuft {
                rank: d / reach,
                root: Vec3::new(q.x, y, q.y),
                lod: d * (0.72 + 0.54 * rnd()),
                wind,
                growth,
                dry,
                herb: Herb::at(y, dry, cover, wind, rnd()),
                seed,
            });
        }
        true
    });
    tufts.sort_unstable_by(|a, b| a.rank.total_cmp(&b.rank));
    let mut left = MAX_TRIANGLES - grove.triangles();
    let count = tufts
        .iter()
        .take_while(|t| {
            let cost = t.cost();
            if cost > left {
                return false;
            }
            left -= cost;
            true
        })
        .count();
    let edge = tufts.get(count).map_or(1., |t| t.rank.max(1e-6));
    for t in &tufts[..count] {
        t.emit(&mut grove.solid, edge);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn blades_panicles_and_flowers_follow_the_same_budget_at_all_distances() {
        for herb in [
            Herb::Flower,
            Herb::Reed,
            Herb::Oat,
            Herb::Tussock,
            Herb::Sedge,
        ] {
            for lod in [0., 13.9, 14., 22., 23., 35.] {
                let t = Tuft {
                    rank: 0.21,
                    root: Vec3::ZERO,
                    lod,
                    wind: 0.4,
                    growth: 1.,
                    dry: 0.2,
                    herb,
                    seed: 458,
                };
                let mut mesh = Batch::default();
                t.emit(&mut mesh, 1.);
                assert_eq!(t.cost(), mesh.idx.len() / 3);
                assert!(
                    mesh.idx
                        .iter()
                        .all(|&j| (j as usize) < mesh.positions.len())
                );
            }
        }
    }
}
