//! Interpolate the measured 0.25° relief and estimate how rugged it is.
//! Keep the original signed bilinear shoreline, including its polar cap.
use super::*;

pub(super) struct Region {
    pub h: f64,
    /// Metres per metre, derived from the observation grid alone.
    pub grade: f64,
    /// Signed curvature of the global Earth survey. Positive in hollows.
    pub bowl: f64,
    /// Fraction of shorter-baseline relief supplied by an optional local chart.
    pub survey: f64,
    pub lat: f64,
    pub lon: f64,
}

// Monotone Hermite. At either side of a grid line the tangent belongs to
// the same measured node. Limit it to the smaller of the two secants so a
// basin floor cannot ring below its lowest sample.
pub(super) fn cubic([a, b, c, d]: [f64; 4], t: f64) -> f64 {
    let tangent = |x: f64, y: f64| x.min(y).max(0.) + x.max(y).min(0.);
    let u = tangent(b - a, c - b);
    let v = tangent(c - b, d - c);
    b.lerp(c, ease(t)) + t * (1. - t) * (u * (1. - t) - v * t)
}

pub(super) fn region(body: usize, n: DVec3) -> Region {
    let (lat, lon) = lat_lon(n);
    // Offset the global row and column indices into positive space so
    // truncation and floor are identical, even west of the last centre.
    let x = lon * 4. + 2159.5;
    let y = 360.5 - lat * 4.;
    let i = x as usize;
    let j = y as usize;
    let u = x - i as f64;
    let v = y - j as f64;
    let start = (i - 1) % 1440;
    let data = DEM[body].as_chunks::<2>().0;
    let row = |slot: usize| {
        let offset = slot.saturating_sub(2).min(719) * 1440;
        let id = offset + start;
        if start <= 1436 {
            let bytes = &data[id..id + 4];
            [
                f64::from(i16::from_le_bytes(bytes[0])),
                f64::from(i16::from_le_bytes(bytes[1])),
                f64::from(i16::from_le_bytes(bytes[2])),
                f64::from(i16::from_le_bytes(bytes[3])),
            ]
        } else {
            [0, 1, 2, 3].map(|k| f64::from(i16::from_le_bytes(data[offset + (start + k) % 1440])))
        }
    };
    let top = row(j + 1);
    let bottom = row(j + 2);
    let rows = [
        cubic(row(j), u),
        cubic(top, u),
        cubic(bottom, u),
        cubic(row(j + 3), u),
    ];
    let mut h = cubic(rows, v);
    if body == 2 {
        let row = |r: [f64; 4]| r[1].lerp(r[2], u);
        let coast = row(top).lerp(row(bottom), v);
        h = coast.lerp(h, rise(460., 900., coast.abs()));
    }
    // Interpolate central secants instead of differentiating the synthetic
    // hills. A DEM cell boundary must not change the character of the rock.
    let east = |[a, b, c, d]: [f64; 4]| (c - a).lerp(d - b, u);
    let dx = east(top).lerp(east(bottom), v);
    let dy = (rows[2] - rows[0]).lerp(rows[3] - rows[1], v);
    let parallel = (1. - n.y * n.y).max(0.).sqrt();
    let step = BODIES[body].radius * (TAU / 1440.);
    // Meridians converge to a few metres per column at the polar caps.
    // Keep the full measured relief. Fade its control over the amplitudes
    // of kilometre-scale ridges before a single column can form a cliff.
    let east = dx / parallel.max(0.035);
    let mut grade = (east * east + dy * dy).sqrt() / (2. * step) * rise(0.002, 0.045, parallel);
    if !(1.0..=720.).contains(&y) {
        let row = if y < 1. { 0 } else { 719 };
        let k = row * 1440;
        let pole = i16::from_le_bytes(data[k]) as f64;
        let proximity = (1. - (y - 1. - row as f64).abs() * 2.).max(0.);
        h = pole.lerp(
            h,
            if body == 2 {
                proximity
            } else {
                ease(proximity)
            },
        );
        grade *= ease(proximity);
    }
    Region {
        h,
        grade,
        bowl: 0.,
        survey: 0.,
        lat,
        lon,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn polar_meridians_do_not_amplify_small_dem_slopes_into_cliffs() {
        let n = nav::normal(89.875, -13.0812309255);
        let along = nav::east(n);
        let point = |x: f64| (n * BODIES[4].radius + along * x).normalize();
        for d in [0.10, 5.] {
            let a = point(-d);
            let b = point(d);
            assert!((region(4, a).h - region(4, b).h).abs() < d);
            assert!((height(4, a) - height(4, b)).abs() < d);
        }
    }
    #[test]
    fn interpolation_does_not_invent_a_higher_or_lower_extremum() {
        for a in -3..=3 {
            for b in -3..=3 {
                for c in -3..=3 {
                    for d in -3..=3 {
                        let values = [a, b, c, d].map(f64::from);
                        let mut last = values[1];
                        for k in 0..=24 {
                            let value = cubic(values, f64::from(k) / 24.);
                            assert!((value - last) * f64::from(c - b) >= -1e-12);
                            last = value;
                        }
                        assert_eq!(last, values[2]);
                    }
                }
            }
        }
    }
}
