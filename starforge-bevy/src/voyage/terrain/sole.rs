//! Five separate octagonal rubber faces under one rigid load spreader.
//! Dimensions follow landing_shoe() and box() in tools/voyage_ships.py.
//! All probes are in shoe coordinates. The load solver needs the highest
//! feature for travel and the pressure centroid for overturning moments.
use super::*;

// Nominal compliance of the tread, independent of the actuator tolerance.
const CONTACT: f32 = 0.003;
const DEPTH: f32 = 0.2885;

#[derive(Clone, Copy)]
struct Pad {
    z: f32,
    width: f32,
    cut: f32,
}

fn pads() -> [Pad; 5] {
    std::array::from_fn(|index| {
        let i = index as i32 - 2;
        let end = i.abs() == 2;
        Pad {
            z: i as f32 * 0.617,
            width: if end { 0.873 } else { 1.073 },
            cut: DEPTH * if end { 0.92 } else { 0.26 },
        }
    })
}

impl Pad {
    fn span(self, z: f32) -> f32 {
        self.width - (z.abs() - (DEPTH - self.cut)).max(0.)
    }

    fn corners(self) -> [Vec3; 8] {
        let w = self.width;
        let d = DEPTH;
        let u = self.cut;
        [
            (-w + u, -d),
            (w - u, -d),
            (w, -d + u),
            (w, d - u),
            (w - u, d),
            (-w + u, d),
            (-w, d - u),
            (-w, -d + u),
        ]
        .map(|(x, z)| Vec3::new(x, 0., self.z + z))
    }

    // Include the exact transition from straight side to chamfer. Equal
    // row spacing would cut off the widest corners of the outer treads.
    // Use an even number of intervals along each chamfer so the fine
    // lattice contains the edge midpoints from the initial solve too.
    fn row(self, i: i32) -> f32 {
        let middle = if self.cut > DEPTH * 0.5 { 2 } else { 4 };
        let edge = DEPTH - self.cut;
        let j = i.abs();
        let z = if j <= middle {
            edge * j as f32 / middle as f32
        } else {
            edge + self.cut * (j - middle) as f32 / (6 - middle) as f32
        };
        z * i.signum() as f32
    }
}

// Initial solve with the 8 vertices, 8 edge midpoints and 3 rib points
// on each pad. Only the final contact needs a full pressure survey.
pub(super) fn tread_points() -> impl Iterator<Item = Vec3> {
    pads().into_iter().flat_map(|pad| {
        let corners = pad.corners();
        let rim = (0..8).flat_map(move |j| {
            let a = corners[j];
            [a, (a + corners[(j + 1) % 8]) * 0.5]
        });
        rim.chain([-0.5, 0., 0.5].map(move |k| Vec3::new(k * pad.width, 0., pad.z)))
    })
}

// The rigid graphite plate extends beyond the chamfers and bridges the
// four 40 mm slots. It is neither a rubber contact nor an empty corner.
// The approach sweep reserves the final half metre for seating, so check
// those exposed surfaces at their actual height after the jack has moved.
pub(super) fn spreader_clear(mut gap: impl FnMut(Vec3) -> f32) -> bool {
    const RISE: f32 = 0.1315; // -10.196 - 0.145 / 2 relative to the sole
    const END: f32 = 1.5365;
    const HALF: f32 = 1.027;
    let pads = pads();
    for row in -25_i32..=25 {
        // One row down the middle of each slot, plus both end edges.
        let z = (row as f32 * 0.0617).clamp(-END, END);
        let width = HALF - (z.abs() - (END - HALF * 0.49)).max(0.);
        let pad = pads[((row + 25) / 10).min(4) as usize];
        let dz = z - pad.z;
        let covered = if dz.abs() > DEPTH { 0. } else { pad.span(dz) };
        let exposed = (width - covered).max(0.);
        let steps = (exposed / 0.075).ceil() as i32;
        for i in 0..=steps {
            let x = width - exposed * (i as f32 / steps.max(1) as f32);
            if gap(Vec3::new(x, RISE, z)) >= 0. || gap(Vec3::new(-x, RISE, z)) >= 0. {
                return false;
            }
        }
    }
    true
}

#[derive(Default)]
struct Pressure {
    force: f32,
    moment: Vec2,
}

impl Pressure {
    // Integrate linearly varying pressure (Y) over a triangle in XZ.
    // Both integrals omit the same factor of 1/6. Counting grid posts
    // equally would overweight narrow chamfers and isolated edge hits.
    fn add(&mut self, a: Vec3, b: Vec3, c: Vec3) {
        let area = (b - a).xz().perp_dot((c - a).xz()).abs();
        let sum = a.y + b.y + c.y;
        self.force += area * sum;
        self.moment +=
            (area * 0.25) * ((a + b + c).xz() * sum + (a * a.y + b * b.y + c * c.y).xz());
    }

    // The shoe can press but not pull. Clip the linear pressure field at
    // zero before integration, even for a contact narrower than one cell.
    fn triangle(&mut self, a: Vec3, b: Vec3, c: Vec3) {
        let (a, b, c) = match (a.y > 0., b.y > 0., c.y > 0.) {
            (false, false, false) => return,
            (true, true, true) => return self.add(a, b, c),
            (x, y, _) if x == y => (c, a, b),
            (x, _, z) if x == z => (b, c, a),
            _ => (a, b, c),
        };
        // Vertex a is alone on one side of the zero-pressure line.
        let cut = |p: Vec3| a.lerp(p, a.y / (a.y - p.y)).with_y(0.);
        let u = cut(b);
        let v = cut(c);
        if a.y > 0. {
            self.add(a, u, v);
        } else {
            self.add(b, c, v);
            self.add(b, v, u);
        }
    }
}

struct Face {
    grid: [[Vec3; 21]; 13],
    peak: Vec3,
    crests: Vec<Vec3>,
}

impl Face {
    fn survey(pad: Pad, probe: &mut impl FnMut(Vec3) -> f32) -> Self {
        let mut peak = Vec3::NEG_INFINITY;
        let mut measure = |q: Vec3, best: &mut Vec3| {
            let point = q.with_y(probe(q));
            if point.y > best.y {
                *best = point;
            }
            point
        };
        let grid: [[Vec3; 21]; 13] = std::array::from_fn(|j| {
            let z = pad.row(j as i32 - 6);
            let half = pad.span(z);
            std::array::from_fn(|k| {
                let x = (k as f32 - 10.) * (half * 0.1);
                measure(Vec3::new(x, 0., pad.z + z), &mut peak)
            })
        });
        // The highest grid post need not belong to the highest ridge.
        // Follow each distinct local summit before deciding which parts
        // of this pad can carry load. Break ties on a plateau in scan
        // order and ignore round-off on an already level surface.
        let mut crests = Vec::new();
        let seed = peak;
        let mut peak = Vec3::NEG_INFINITY;
        for (j, row) in grid.iter().enumerate() {
            for (i, &point) in row.iter().enumerate() {
                if point != seed {
                    let mut low = point.y;
                    let higher = (j.saturating_sub(1)..=(j + 1).min(12)).any(|z| {
                        (i.saturating_sub(1)..=(i + 1).min(20)).any(|x| {
                            let h = grid[z][x].y;
                            low = low.min(h);
                            h > point.y || (h == point.y && (z, x) < (j, i))
                        })
                    });
                    if higher || point.y - low < 0.00001 {
                        continue;
                    }
                }
                let mut best = point;
                for step in [
                    0.05, 0.025, 0.0125, 0.00625, 0.003125, 0.0015625, 0.00078125,
                ] {
                    let from = best;
                    for dz in -1..=1 {
                        let z = (from.z - pad.z + dz as f32 * step).clamp(-DEPTH, DEPTH);
                        let half = pad.span(z);
                        for dx in -1..=1 {
                            let x = (from.x + dx as f32 * step).clamp(-half, half);
                            let q = Vec3::new(x, 0., pad.z + z);
                            if q.xz() != from.xz() {
                                measure(q, &mut best);
                            }
                        }
                    }
                }
                if best.y > peak.y {
                    std::mem::swap(&mut peak, &mut best);
                }
                if best.y > peak.y - CONTACT && best != peak {
                    crests.push(best);
                }
            }
        }
        crests.retain(|q| *q != peak && q.y > peak.y - CONTACT);
        Self { grid, peak, crests }
    }

    // A second, distant patch of rubber can carry much of the load even
    // when it is slightly lower than the winning peak. Refine every cell
    // in the contact band where heights vary appreciably. The midpoint
    // samples have the same weight as their actual share of the surface.
    fn cell(
        &self,
        corners: [Vec3; 4],
        floor: f32,
        pressure: &mut Pressure,
        probe: &mut impl FnMut(Vec3) -> Vec3,
        depth: u8,
    ) {
        let [a, b, c, d] = corners;
        let inside = |p: Vec3| {
            p.z >= a.z && p.z <= d.z && {
                let t = (p.z - a.z) / (d.z - a.z);
                p.x >= a.x.lerp(d.x, t) - 1e-6 && p.x <= b.x.lerp(c.x, t) + 1e-6
            }
        };
        let crest = std::iter::once(self.peak)
            .chain(self.crests.iter().copied())
            .filter(|&q| q.y > floor && inside(q))
            .max_by(|p, q| p.y.total_cmp(&q.y));
        let high =
            a.y.max(b.y)
                .max(c.y)
                .max(d.y)
                .max(crest.map_or(f32::NEG_INFINITY, |p| p.y));
        let middle = (a + b + c + d) * 0.25;
        // A cap centred near a grid line can load both neighbouring
        // cells without reaching any of their corner posts.
        let fringe = high <= floor
            && depth > 0
            && std::iter::once(self.peak)
                .chain(self.crests.iter().copied())
                .any(|p| {
                    p.y > floor
                        && p.xz().distance_squared(middle.xz())
                            <= (a.xz().distance_squared(c.xz()))
                                .max(b.xz().distance_squared(d.xz()))
                });
        if high <= floor && !fringe {
            return;
        }
        let low = a.y.min(b.y).min(c.y).min(d.y);
        if depth > 0 && (fringe || high - low > if depth >= 4 { 0.001 } else { 0.0002 }) {
            let center = probe(middle);
            let mut bend = (center.y - middle.y).abs();
            let [ab, bc, cd, da] = [(a, b), (b, c), (c, d), (d, a)].map(|(u, v)| {
                let chord = (u + v) * 0.5;
                let p = probe(chord);
                bend = bend.max((p.y - chord.y).abs());
                p
            });
            // Flat facets integrate exactly. A curved, narrow cap needs
            // a finer area estimate when it competes with another cap.
            let next = if bend > 0.000025 { depth - 1 } else { 0 };
            for part in [
                [a, ab, center, da],
                [ab, b, bc, center],
                [center, bc, c, cd],
                [da, center, cd, d],
            ] {
                self.cell(part, floor, pressure, probe, next);
            }
            return;
        }
        // Insert the refined maximum as a vertex of its own trapezoid.
        let m = crest.unwrap_or(middle);
        let offset = Vec3::Y * floor;
        for (p, q) in [(a, b), (b, c), (c, d), (d, a)] {
            pressure.triangle(m - offset, p - offset, q - offset);
        }
    }

    fn integrate(&self, floor: f32, pressure: &mut Pressure, probe: &mut impl FnMut(Vec3) -> Vec3) {
        if self.peak.y <= floor {
            return;
        }
        for rows in self.grid.windows(2) {
            for i in 0..20 {
                let corners = [rows[0][i], rows[0][i + 1], rows[1][i + 1], rows[1][i]];
                self.cell(corners, floor, pressure, probe, 5);
            }
        }
    }
}

pub(super) struct Contact {
    pub height: f32,
    pub feature: Vec3,
    pub centroid: Vec3,
}

#[cfg(test)]
pub(super) fn profile(probe: impl FnMut(Vec3) -> f32) -> Contact {
    measure(probe, f32::INFINITY)
}

pub(super) fn measure(mut probe: impl FnMut(Vec3) -> f32, tolerance: f32) -> Contact {
    let mut faces = pads().map(|pad| Face::survey(pad, &mut probe));
    let mut peak = faces
        .iter()
        .map(|f| f.peak)
        .max_by(|a, b| a.y.total_cmp(&b.y))
        .unwrap();
    // A positive overlap outside tolerance already requires another
    // stroke correction. No moment from this pose will be used.
    if peak.y > tolerance {
        let feature = peak.with_y(0.);
        return Contact {
            height: peak.y,
            feature,
            centroid: feature,
        };
    }
    let mut pressure = Pressure::default();
    // If an adaptive midpoint beats the original maximum, the entire
    // pressure band moves up. Reintegrate from the same observations.
    // The higher cutoff can only remove cells from that first pass.
    for _ in 0..2 {
        let top = peak.y;
        pressure = Pressure::default();
        for face in &mut faces {
            let mut best = face.peak;
            face.integrate(top - CONTACT, &mut pressure, &mut |q| {
                let hit = q.with_y(probe(q.with_y(0.)));
                if hit.y > best.y {
                    best = hit;
                }
                hit
            });
            if best != face.peak && face.peak.y > best.y - CONTACT {
                face.crests.push(face.peak);
            }
            face.peak = best;
            if best.y > peak.y {
                peak = best;
            }
        }
        if peak.y - top < 0.000001 {
            break;
        }
    }
    let feature = peak.with_y(0.);
    let centroid = if pressure.force > 0. {
        let q = pressure.moment / pressure.force;
        Vec3::new(q.x, 0., q.y)
    } else {
        feature
    };
    Contact {
        height: peak.y,
        feature,
        centroid,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fine_lattice_covers_every_probe_used_for_the_initial_stroke() {
        let faces = pads().map(|pad| Face::survey(pad, &mut |_| 0.));
        for q in tread_points() {
            assert!(
                faces
                    .iter()
                    .flat_map(|face| face.grid.iter().flatten())
                    .any(|p| p.distance(q) < 1e-6),
                "missing {q:?}"
            );
        }
    }

    #[test]
    fn flat_treads_share_pressure_by_area_and_exclude_the_open_slots() {
        assert_eq!(tread_points().count(), 95);
        let flat = profile(|_| 0.);
        assert!(flat.centroid.length() < 2e-5);
        // The two end pads have both less width and much larger chamfers.
        // Hold one end and one central pad level, with the other three clear.
        let pair = profile(|p| {
            if p.z.abs() <= DEPTH || p.z > 0.94 {
                0.
            } else {
                -0.01
            }
        });
        let area = |width: f32, cut: f32| 4. * width * DEPTH - 2. * (DEPTH * cut).powi(2);
        let end = area(0.873, 0.92);
        let expected = 1.234 * end / (end + area(1.073, 0.26));
        assert!(
            (pair.centroid.z - expected).abs() < 2e-5,
            "{:?}",
            pair.centroid
        );
        assert!(pair.centroid.x.abs() < 2e-5);
        let slots = profile(|p| {
            if (0.29..0.328).contains(&p.z.abs()) || (p.x.abs() > 0.8 && p.z.abs() > 1.4) {
                1.
            } else {
                0.
            }
        });
        assert_eq!(slots.height, 0.);
    }

    #[test]
    fn a_spur_can_hit_the_rigid_spreader_without_touching_any_pad() {
        for at in [Vec2::new(0., 0.3085), Vec2::new(0.93, 1.05)] {
            let terrain = |p: Vec3| {
                let inside = if at.x == 0. {
                    (p.z - at.y).abs() < 0.018
                } else {
                    p.xz().distance(at) < 0.075
                };
                if inside { 0.14 - p.y } else { -p.y }
            };
            assert_eq!(profile(terrain).height, 0.);
            assert!(!spreader_clear(terrain));
            assert!(spreader_clear(|p| terrain(p) - 0.012));
        }
        // Empty space beyond the chamfer must stay clear.
        assert!(spreader_clear(|p| if p.x > 0.82 && p.z > 1.3 {
            0.5
        } else {
            -p.y
        }));
    }

    #[test]
    fn pressure_on_a_thin_edge_tracks_the_clipped_triangle_not_its_vertex() {
        // At depth u behind the edge, width is 2(a + u) and pressure is
        // proportional to d - u. Integrate both polynomials independently.
        let a = DEPTH * (1. - 0.26);
        for d in [0.002, 0.01, 0.046] {
            let rear = d * (2. * a + d) / (6. * a + 2. * d);
            for side in [-1., 1.] {
                let hit = profile(|q| (side * q.x - 1.073) * CONTACT / d);
                assert!(hit.height.abs() < 1e-6);
                assert!((hit.centroid.x * side - (1.073 - rear)).abs() < 2e-5);
                assert!(hit.centroid.z.abs() < 2e-5);
            }
        }
    }

    #[test]
    fn distant_caps_share_pressure_even_when_only_one_touches_first() {
        // Two disjoint paraboloids under different pads. The integral
        // of max(0, h - k*r²) over either cap is pi*h² / (2*k).
        let first = Vec3::new(-0.68, 0., -0.617);
        let other = Vec3::new(0.49, 0., 0.617);
        let profile = profile(|p| {
            let a = -0.24 * p.distance_squared(first);
            let b = -0.001 - 0.12 * p.distance_squared(other);
            a.max(b)
        });
        let ideal = first.lerp(other, 8. / 17.);
        assert!(profile.feature.distance(first) < 0.003);
        assert!(
            profile.centroid.distance(ideal) < 0.025,
            "{:?} vs {ideal:?}",
            profile.centroid
        );
    }

    #[test]
    fn narrow_rim_between_samples_carries_load_at_the_refined_feature() {
        let crest = Vec3::new(0.264, 0., -0.093);
        let hit = profile(|q| -0.33 * q.distance(crest));
        assert!(hit.height > -0.001);
        assert!(hit.feature.distance(crest) < 0.003);
        assert!(hit.centroid.distance(crest) < 0.01);
    }
    #[test]
    fn a_higher_peak_on_the_same_pad_moves_the_entire_pressure_band() {
        let a = Vec3::new(-0.5365, 0., 0.);
        let b = Vec3::new(0.59015, 0., 0.);
        for shift in [
            Vec3::ZERO,
            Vec3::new(0.031, 0., -0.018),
            Vec3::new(-0.049, 0., 0.035),
        ] {
            let contact = profile(|q| {
                let p = q - shift;
                (-1.5 * p.distance_squared(a)).max(0.001 - 1.5 * p.distance_squared(b))
            });
            // Force on a parabolic cap scales with the square of the
            // depth. The 2 mm and 3 mm caps carry 4/13 and 9/13.
            let expected = a.lerp(b, 9. / 13.) + shift;
            assert!(
                (contact.height - 0.001).abs() < 0.00001,
                "{}",
                contact.height
            );
            assert!(
                contact.centroid.distance(expected) < 0.003,
                "{:?} vs {expected:?}",
                contact.centroid
            );
        }
    }

    #[test]
    fn competing_narrow_caps_survive_lateral_motion_across_grid_lines() {
        let a = Vec3::new(-0.5365, 0., 0.);
        let b = Vec3::new(1.073 * 5. / 11., 0., 0.);
        for i in -5..=5 {
            let shift = Vec3::new(i as f32 * 0.011, 0., i as f32 * 0.007);
            for rise in [0.006, 0.] {
                let contact = profile(|q| {
                    let p = q - shift;
                    (-5. * p.distance_squared(a))
                        .max(rise - 5. * p.distance_squared(b))
                        .max(-0.02)
                });
                let expected = if rise > 0. { b } else { (a + b) * 0.5 } + shift;
                assert!(
                    (contact.height - rise).abs() < 0.00001,
                    "{i} {}",
                    contact.height
                );
                assert!(
                    contact.centroid.distance(expected) < 0.003,
                    "{i} {rise} {:?} vs {expected:?}",
                    contact.centroid
                );
            }
        }
    }
}
