//! Two nested local charts per region, independent of the camera and mesh
//! rings. The 32 m posts replace the interior of the 112 m survey. Both
//! boundaries have a broad overlap with a zero derivative at either end.
use super::*;
pub(in crate::voyage) mod local;

const SIDE: usize = 513;
const LAYER: usize = SIDE * SIDE * 2;
const RECORD: usize = 24 + LAYER * 2;
const DATA: &[u8] = include_bytes!("../../../dem/relief.bin");
const METRES: f64 = 6_371_000. * std::f64::consts::PI / 180.;

struct Post {
    h: f64,
    grade: f64,
    bowl: f64,
}

fn sample_grid(bytes: &[u8], x: f64, y: f64, step: f64) -> Post {
    let u = x / step + 256.;
    let v = y / step + 256.;
    let row = (v as usize - 1) * SIDE + u as usize - 1;
    let u = u.fract();
    let v = v.fract();
    let data = bytes.as_chunks::<2>().0;
    let rows = [0, 1, 2, 3].map(|i| {
        let offset = row + SIDE * i;
        let posts = &data[offset..offset + 4];
        [0, 1, 2, 3].map(|j| f64::from(i16::from_le_bytes(posts[j])))
    });
    let line = rows.map(|r| map::cubic(r, u));
    let h = map::cubic(line, v);
    // Interpolate centred gradients and curvature, not the piecewise
    // derivative of a rendered triangle. A LOD change cannot move a glacier.
    let difference = |[a, b, c, d]: [f64; 4]| (c - a).lerp(d - b, u);
    let dx = difference(rows[1]).lerp(difference(rows[2]), v);
    let dy = (line[2] - line[0]).lerp(line[3] - line[1], v);
    let curvature = |[a, b, c, d]: [f64; 4], t| (a + c - 2. * b).lerp(b + d - 2. * c, t);
    let bowl = curvature(line, v) + curvature(rows[1], u).lerp(curvature(rows[2], u), v);
    Post {
        h,
        grade: (dx * dx + dy * dy).sqrt() / (2. * step),
        bowl: bowl / step,
    }
}

fn nested(grid: &[u8], x: f64, y: f64, radius: f64) -> Post {
    let detail = rise(8100., 5700., radius);
    let inner = || sample_grid(&grid[LAYER..], x, y, 32.);
    if detail >= 1. {
        return inner();
    }
    let wide = sample_grid(grid, x, y, 112.);
    if detail == 0. {
        return wide;
    }
    let local = inner();
    Post {
        h: wide.h.lerp(local.h, detail),
        grade: wide.grade.lerp(local.grade, detail),
        bowl: wide.bowl.lerp(local.bowl, detail),
    }
}

fn measured(p: DVec3, lat: f64, lon: f64, post: Post) -> Sample {
    let Post { h, grade, bowl } = post;
    let q = turn(p);
    let ledge = texture(q / 51.);
    let fold = detail((p + DVec3::new(0.41, -0.39, 0.70) * (9.7 * ledge)) / 119.);
    let grain = texture(p / 7.1);
    let grainlet = texture(q / 1.8);
    let scarp = rise(0.11, 0.79, grade);
    let drainage = (fold + 0.21 * ledge).abs();
    let spur = 0.29 - (0.42 * fold - ledge + 0.12 * grain).abs();
    // Thin weathered ledges and flutes, down to walking scale. Keep
    // survey silhouettes, valley floors and measured summits intact.
    let rock = (4.6 * spur + 8.7 * (0.28 - drainage) + 1.07 * grain + 0.19 * grainlet) * scarp;
    let mut cover = 0.;
    let mut flood = 0.;
    let mut land = h;
    let mut soil = 0.43 * fold + 0.30 * ledge + 0.24 * grain - 0.49 * bowl;
    let mut skin = 0.48 * ledge + 0.22 * grain + 0.062 * grainlet + rock;
    if lat < 0. && lat > -10. {
        // Low Amazonian floodplain. Suppress the
        // vegetation height bias. Flatten saturated lows to a common
        // water table, with a silty bank above it.
        let canopy = rise(27., 56., h);
        let bed = h - 13. * canopy;
        let edge = bed + 0.39 * ledge + 0.14 * grain;
        let wet = rise(32.9, 30.8, edge);
        flood = 0.95 * rise(39., 31., edge) + 0.65 * wet;
        land = bed.max(32.5);
        skin *= rise(32.5, 35., bed);
        soil -= 0.19 * flood;
    } else if lat > 47. && lat < 50. && lon > 100. {
        // In the steppe, fine incised draws divide broader, wind-scoured
        // slopes. Retain gentle undulation between the measured posts.
        let swale = rise(0.19, 0., drainage);
        flood = 0.38 * swale * rise(0.15, 0., grade);
        skin += 1.7 * fold - 1.04 * swale + 0.46 * ledge;
        soil += 0.51 * texture(q / 227.) - 0.28 * swale;
    } else {
        // Regional equilibrium lines (metres). Ice collects on gentle,
        // concave floors. The same contours expose dark steep headwalls.
        let line = equilibrium(lat, lon);
        let cold = rise(line - 860., line + 170., h + fold * 72.);
        let flat = rise(0.54, 0.105, grade - 0.49 * bowl + 0.042 * ledge);
        let ablation = rise(line + 1100., line - 100., h);
        let glaciated = if lat > 0. && lat < 45. && !(-100. ..=120.).contains(&lon) {
            0.
        } else {
            1.
        };
        cover = cold * flat * (0.45 + 0.55 * ablation) * glaciated * rise(25., 220., h);
        // Break long interpolated rock faces into buttresses. Keep
        // valley floors, glacial tongues and survey summits pinned.
        let buttress = (0.32 - (fold + 0.27 * ledge).abs()) * 27. + 6. * spur + 2.5 * grain;
        skin += buttress.clamp(-15., 12.)
            * scarp
            * rise(120., 620., h)
            * (1. - cover)
            * rise(7800., 7100., h);
        skin *= 1. - 0.74 * cover;
    }
    Sample {
        land: (land + skin * rise(0., 8., land)).max(0.25),
        ice: cover as f32,
        sand: 0.,
        tint: Vec3::ZERO,
        field: flood as f32,
        grain: soil as f32,
        fines: 0.,
    }
}

// The same regional thresholds drive snow retention, glacial flow and
// plant exclusion. Compute them in geographic space, never per mesh ring.
fn equilibrium(lat: f64, lon: f64) -> f64 {
    if lat < -47. {
        1550.
    } else if lat < -40. {
        1930.
    } else if lat > 67. {
        450.
    } else if lat > 60. {
        2300.
    } else if (70. ..100.).contains(&lon) {
        5450.
    } else if lon > 120. {
        3000.
    } else if lon < -100. {
        3800.
    } else {
        2870.
    }
}

struct Chart {
    grid: &'static [u8],
    x: f64,
    y: f64,
    radius: f64,
}

fn chart(lat: f64, lon: f64) -> Option<Chart> {
    // Records sorted from south to north. Skip the rest once outside
    // the latitude strip. Each candidate then needs just one multiply.
    for record in DATA.as_chunks::<RECORD>().0 {
        let number = |i: usize| f64::from_le_bytes(record[i..i + 8].try_into().unwrap());
        let y = (number(0) - lat) * METRES;
        if y >= 28400. {
            break;
        }
        if y <= -28400. {
            continue;
        }
        let x = (lon - number(8)) * number(16);
        let d = x * x + y * y;
        if d < 28400. * 28400. {
            return Some(Chart {
                grid: &record[24..],
                x,
                y,
                radius: d.sqrt(),
            });
        }
    }
    None
}

pub(in crate::voyage::terrain::geology) fn snowline(lat: f64, lon: f64, regional: f64) -> f64 {
    let Some(c) = chart(lat, lon) else {
        return regional;
    };
    regional.lerp(equilibrium(lat, lon), rise(28400., 17500., c.radius))
}

pub(in crate::voyage::terrain::geology) fn lookup(p: DVec3, r: &Region) -> Option<(Sample, f64)> {
    if r.h <= 4. {
        return None;
    }
    let c = chart(r.lat, r.lon)?;
    let post = nested(c.grid, c.x, c.y, c.radius);
    // Preserve the signed global coastline. Never weight by local height:
    // a fjord at 0 m must not jump back up to the surrounding plateau.
    let coast = if r.lat < 0. && r.lat > -10. { 18. } else { 85. };
    let weight = rise(28400., 17500., c.radius) * rise(4., coast, r.h);
    Some((measured(p, r.lat, r.lon, post), weight))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_grids_retain_summits_and_never_cross_their_borders() {
        assert_eq!(DATA.len(), 14 * RECORD);
        let mut south = -90.;
        for r in DATA.as_chunks::<RECORD>().0 {
            let lat = f64::from_le_bytes(r[..8].try_into().unwrap());
            assert!(lat >= south);
            south = lat;
        }
        for (lat, lon, sea_level) in [
            (27.988, 86.925, 8848.86),
            (-43.595, 170.142, 3724.),
            (35.361, 138.727, 3776.),
            (45.833, 6.865, 4806.),
            (63.069, -151.007, 6190.),
            (35.881, 76.514, 8611.),
        ] {
            let summit = nav::normal(lat, lon);
            let east = nav::east(summit);
            let north = summit.cross(east);
            let mut peak = 0_f64;
            for i in -9..=9 {
                for j in -9..=9 {
                    let p = summit * BODIES[2].radius
                        + (east * f64::from(i) + north * f64::from(j)) * 32.;
                    peak = peak.max(super::super::super::sample(2, p.normalize()).land);
                }
            }
            // Survey peaks are spatial averages. Even a 32 m cell may
            // miss the tip of a steep arete.
            assert!((peak - sea_level).abs() < 165., "{lat} {lon} {peak}");
        }
    }

    #[test]
    fn moving_across_each_survey_overlap_preserves_height_and_ice() {
        let radius = BODIES[2].radius;
        for record in DATA.as_chunks::<RECORD>().0 {
            let lat = f64::from_le_bytes(record[..8].try_into().unwrap());
            let lon = f64::from_le_bytes(record[8..16].try_into().unwrap());
            let east = f64::from_le_bytes(record[16..24].try_into().unwrap());
            for step in [5700., 8100., 17500., 28400.] {
                for (dx, dy) in [(0., 1.), (-1., 0.), (0.6, -0.8), (0.8, 0.6)] {
                    let at = |d| {
                        let n = nav::normal(lat + dy * d / METRES, lon + dx * d / east);
                        current(n, n * radius, world::region(n))
                    };
                    let a = at(step - 0.001);
                    let b = at(step + 0.001);
                    assert!((a.land - b.land).abs() < 0.03, "{lat} {lon} {step}");
                    assert!((a.ice - b.ice).abs() < 0.001);
                    assert!((a.alluvium() - b.alluvium()).length() < 0.01);
                }
            }
        }
    }

    #[test]
    fn fjord_floors_stay_low_and_snowlines_track_the_fine_survey() {
        let n = nav::normal(69.236827, -49.657255);
        let region = map::region(2, n);
        assert!(region.h > 350.);
        assert!(super::super::super::sample(2, n).land < 50.);
        for (lat, lon, line) in [
            (46.53, 10.04, 2870.),
            (-43.63, 170.13, 1930.),
            (-49.30, -73.11, 1550.),
            (27.99, 86.93, 5450.),
        ] {
            let n = nav::normal(lat, lon);
            let actual = super::super::super::snowline(n.y.abs(), lat, lon);
            assert!((line - actual).abs() < 0.01);
        }
    }

    #[test]
    fn floodplain_low_water_and_forest_bank_are_distinct() {
        let at = |lat, lon| Position {
            up: nav::normal(lat, lon),
            ..Position::anchor(2)
        };
        let river = at(-3.151, -62.159);
        assert!(is_water(river));
        assert!(!is_water(at(-3.1, -62.1)));
        let a = height(2, river.up);
        let mut b = river;
        b.east = nav::east(b.up);
        b.advance(DVec3::X * 2.);
        assert_eq!(a, height(2, b.up));
    }
}
