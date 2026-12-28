//! Optional charts from tools/voyage_local.py. Load a bounded immutable
//! snapshot at startup so flight, terrain workers and contact always agree.
use super::*;
use std::{fs::File, io::Read, sync::OnceLock};

const MAGIC: &[u8] = b"SFSOL06\0";
const LIMIT: usize = 64;
const RADIUS: f64 = 28400.;
static SURVEYS: OnceLock<Surveys> = OnceLock::new();

pub(in crate::voyage) fn install() {
    let Some(path) = std::env::var_os("STARFORGE_EARTH_SURVEYS") else {
        return;
    };
    if SURVEYS.get().is_some() {
        return;
    }
    let mut data = Vec::new();
    let status = File::open(&path).and_then(|file| {
        file.take((MAGIC.len() + LIMIT * RECORD + 1) as u64)
            .read_to_end(&mut data)
    });
    if let Err(err) = status {
        warn!("Cannot load Earth surveys {path:?}: {err}");
    } else if let Some(pack) = Surveys::parse(data) {
        info!("Loaded {} Earth surveys from {path:?}", pack.charts.len());
        let _ = SURVEYS.set(pack);
    } else {
        warn!("Invalid Earth survey pack {path:?}, using the built-in terrain");
    }
}

#[inline]
pub(in crate::voyage::terrain::geology) fn refine(r: &mut Region) {
    if let Some(pack) = SURVEYS.get() {
        pack.apply(r);
    }
}

struct Survey {
    lat: f64,
    lon: f64,
    east: f64,
    offset: usize,
}

struct Surveys {
    bytes: Vec<u8>,
    charts: Vec<Survey>,
    rows: [Vec<usize>; 180],
}

fn band(lat: f64) -> usize {
    ((lat + 90.) as usize).min(179)
}

impl Surveys {
    fn parse(bytes: Vec<u8>) -> Option<Self> {
        let charts = bytes.strip_prefix(MAGIC)?;
        let count = charts.len() / RECORD;
        if !(1..=LIMIT).contains(&count) || !charts.len().is_multiple_of(RECORD) {
            return None;
        }
        let mut rows = std::array::from_fn(|_| Vec::new());
        let mut index = Vec::with_capacity(count);
        for (i, chunk) in charts.as_chunks::<RECORD>().0.iter().enumerate() {
            let [lat, lon, east] = chunk[..24]
                .as_chunks::<8>()
                .0
                .first_chunk::<3>()?
                .map(f64::from_le_bytes);
            let scale = METRES * lat.to_radians().cos();
            if !(-83. ..=83.).contains(&lat)
                || !(-180. ..=180.).contains(&lon)
                || !east.is_finite()
                || (east - scale).abs() > scale * 1e-6
                || chunk[24..]
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .any(|&v| !(-500..=9100).contains(&i16::from_le_bytes(v)))
            {
                return None;
            }
            index.push(Survey {
                lat,
                lon,
                east,
                offset: MAGIC.len() + i * RECORD + 24,
            });
            let extent = RADIUS / METRES;
            for row in &mut rows[band(lat - extent)..=band(lat + extent)] {
                row.push(i);
            }
        }
        Some(Self {
            bytes,
            charts: index,
            rows,
        })
    }

    fn apply(&self, r: &mut Region) {
        // Sum radial kernels, including across the date line. The product of
        // the outer fades keeps overlapping charts independent of file order.
        let mut total = DVec3::ZERO;
        let mut sum = 0.;
        let mut outer = 1.;
        for &i in &self.rows[band(r.lat)] {
            let c = &self.charts[i];
            let y = (c.lat - r.lat) * METRES;
            let dl = r.lon - c.lon;
            let x = (dl - 360. * (dl / 360.).round()) * c.east;
            let d2 = x * x + y * y;
            if d2 >= RADIUS * RADIUS {
                continue;
            }
            let d = d2.sqrt();
            let post = nested(&self.bytes[c.offset..], x, y, d);
            let fade = rise(RADIUS, 17500., d);
            let w = fade / (1. + d2 / 5700_f64.powi(2)).powi(2);
            // GLO-30 gives the sea a flat zero. Even if a coarse coastal
            // cell reports land, leave room below water for the procedural
            // shelf. Fade that correction out before the first positive
            // metre, preserving low islands and the deeper offshore floor.
            let offshore = r.h.min(0.) * rise(5., 0., post.h);
            let shelf = -12. * rise(1., 0., post.h);
            let h = post.h + offshore.min(shelf);
            total += DVec3::new(h, post.grade, post.bowl) * w;
            sum += w;
            outer *= 1. - fade;
        }
        if sum > 0. {
            let local = total / sum;
            r.survey = 1. - outer;
            r.h = r.h.lerp(local.x, 1. - outer);
            r.grade = r.grade.lerp(local.y, 1. - outer);
            r.bowl = r.bowl.lerp(local.z, 1. - outer);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pack(input: &[(f64, i16)]) -> Vec<u8> {
        let mut bytes = MAGIC.to_vec();
        for &(lon, z) in input {
            for f in [0., lon, METRES] {
                bytes.extend(f.to_le_bytes());
            }
            bytes.extend(z.to_le_bytes().repeat(2 * SIDE * SIDE));
        }
        bytes
    }

    fn sample(pack: &Surveys, lon: f64) -> f64 {
        let mut r = Region {
            h: -56.,
            grade: 0.,
            bowl: 0.,
            survey: 0.,
            lat: 0.,
            lon,
        };
        pack.apply(&mut r);
        r.h
    }

    #[test]
    fn rejects_corruption_without_mounting_partial_records() {
        assert!(Surveys::parse(pack(&[])).is_none());
        for bad in [(f64::NAN, 0), (200., 0), (0., i16::MIN)] {
            assert!(Surveys::parse(pack(&[bad])).is_none());
        }
        let mut data = pack(&[(0., 100)]);
        data.pop();
        assert!(Surveys::parse(data).is_none());
    }

    #[test]
    fn sea_posts_inside_a_coarse_headland_stay_submerged() {
        for (z, expected) in [(0, -12.), (1, 1.), (25, 25.)] {
            let pack = Surveys::parse(pack(&[(0., z)])).unwrap();
            let mut r = Region {
                lat: 0.,
                lon: 0.,
                h: 180.,
                grade: 0.2,
                bowl: 0.,
                survey: 0.,
            };
            pack.apply(&mut r);
            assert_eq!(r.h, expected);
            assert_eq!(r.grade, 0.);
            assert_eq!(r.survey, 1.);
        }
    }

    #[test]
    fn nested_charts_wrap_and_mix_in_both_orders() {
        let a = (179.97, 140);
        let b = (-179.97, 240);
        let first = Surveys::parse(pack(&[a, b])).unwrap();
        let second = Surveys::parse(pack(&[b, a])).unwrap();
        assert!((sample(&first, -180.) - 190.).abs() < 1e-7);
        assert_eq!(sample(&first, -177.), -56.);
        for i in -320..=320 {
            let lon = (360. + i as f64 * 0.001) % 360. - 180.;
            assert!((sample(&first, lon) - sample(&second, lon)).abs() < 1e-9);
        }
        let sea = Surveys::parse(pack(&[(180., 0)])).unwrap();
        assert_eq!(sample(&sea, -179.99), -56.);
    }
}
