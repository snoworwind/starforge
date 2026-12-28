//! Pixel-centred NOAA ETOPO 2022 terrain. Each 16 by 16 tile is an
//! independent fixed-width bit stream. A sample reads just the rows that
//! touch its four-point stencil, with no loader, tile locks or allocations.
use super::*;

const ROWS: usize = 21600;
const NORTH: f64 = 6_371_000. * std::f64::consts::PI / ROWS as f64;
const STRIPS: [&[u8]; 8] = [
    include_bytes!("../../dem/world0.bin"),
    include_bytes!("../../dem/world1.bin"),
    include_bytes!("../../dem/world2.bin"),
    include_bytes!("../../dem/world3.bin"),
    include_bytes!("../../dem/world4.bin"),
    include_bytes!("../../dem/world5.bin"),
    include_bytes!("../../dem/world6.bin"),
    include_bytes!("../../dem/world7.bin"),
];
const EDGES: [usize; 9] = [0, 1808, 3600, 7200, 10800, 14400, 18000, 19792, ROWS];
const WIDTH: [usize; 8] = [10800, 21600, 43200, 43200, 43200, 43200, 21600, 10800];

#[inline]
fn strip(y: usize) -> usize {
    match y {
        0..1808 => 0,
        1808..3600 => 1,
        3600..7200 => 2,
        7200..10800 => 3,
        10800..14400 => 4,
        14400..18000 => 5,
        18000..19792 => 6,
        _ => 7,
    }
}

#[derive(Clone, Copy)]
struct Tile {
    bytes: &'static [u8],
    base: f64,
    unit: f64,
    bits: usize,
    mask: u32,
}

impl Tile {
    #[inline]
    fn at(band: usize, row: usize, col: usize) -> Self {
        let data = STRIPS[band];
        let dir = ((row - EDGES[band]) / 16 * (WIDTH[band] / 16) + col / 16) * 4;
        let word = u32::from_le_bytes(data[dir..dir + 4].try_into().unwrap());
        let bits = (word >> 28) as usize;
        if bits == 0 {
            return Self {
                bytes: data,
                base: f64::from(word as i16),
                unit: 0.,
                bits,
                mask: 0,
            };
        }
        let ptr = (word & 0x0fff_ffff) as usize;
        let bytes = &data[ptr..];
        let base = f64::from(i16::from_le_bytes([bytes[0], bytes[1]]));
        let span = f64::from(u16::from_le_bytes([bytes[2], bytes[3]]));
        let mask = (1 << bits) - 1;
        Self {
            bytes: &bytes[4..],
            base,
            unit: span / f64::from(mask),
            bits,
            mask,
        }
    }

    #[inline]
    fn row(self, y: usize, x: usize) -> [f64; 4] {
        if self.bits == 0 {
            return [self.base; 4];
        }
        let bit = ((y & 15) * 16 + (x & 15)) * self.bits;
        let offset = bit / 8;
        // The generator pads the final word. A tap across a tile edge
        // is read again from the adjoining tile before interpolation.
        let packed = u64::from_le_bytes(self.bytes[offset..offset + 8].try_into().unwrap());
        let values = (packed >> (bit & 7)) as u32;
        [0, 1, 2, 3]
            .map(|i| self.base + f64::from((values >> (self.bits * i)) & self.mask) * self.unit)
    }
}

#[inline]
fn longitude(band: usize, lon: f64) -> (usize, f64) {
    // Offset by a complete turn to use positive truncation at -180.
    let cols = WIDTH[band];
    let x = (lon + 540.) * (cols as f64 / 360.) - 0.5;
    let i = x as usize;
    let start = i - 1;
    (
        if start >= cols { start - cols } else { start },
        x - i as f64,
    )
}

// Interpolate each row at the requested longitude before blending across
// latitude. Adjacent rows may have different physical sample counts.
#[cold]
fn border(y: usize, lon: f64) -> ([f64; 4], f64, usize) {
    let band = strip(y);
    let width = WIDTH[band];
    let (x, u) = longitude(band, lon);
    let tile = Tile::at(band, y, x);
    let mut row = tile.row(y, x);
    let n = 16 - (x & 15);
    if n < 4 {
        let right = if x + n == width { 0 } else { x + n };
        let next = Tile::at(band, y, right).row(y, right);
        row[n..].copy_from_slice(&next[..4 - n]);
    }
    (row, u, width)
}

type Stencil = [[f64; 4]; 4];

// Adjacent samples in a fine ring share the same source posts. Reuse
// only those posts, never the fractional coordinates or contact heights.
#[inline]
fn stencil(band: usize, j: usize, x: usize, lon: f64) -> Stencil {
    const SLOTS: usize = 32;
    thread_local! {
        static CACHE: [std::cell::Cell<(usize, Stencil)>; SLOTS] = const {
            [const { std::cell::Cell::new((0, [[0.; 4]; 4])) }; SLOTS]
        };
    }
    // Absolute rows identify the strip. The top two rows take the polar
    // path, so zero is available as the empty tag. Stagger adjacent rows.
    let key = j * 43_200 + x;
    CACHE.with(|slots| {
        let slot = &slots[(j * 13 + x) % SLOTS];
        let (last, old) = slot.get();
        if last == key {
            return old;
        }
        let first = j - 2;
        let posts = if first & 15 <= 12 && x & 15 <= 12 {
            let tile = Tile::at(band, first, x);
            [0, 1, 2, 3].map(|k| tile.row(first + k, x))
        } else {
            [0, 1, 2, 3].map(|k| border(first + k, lon).0)
        };
        slot.set((key, posts));
        posts
    })
}

pub(super) fn region(n: DVec3) -> Region {
    let (lat, lon) = lat_lon(n);
    let y = (90. - lat) * 120. + 0.5;
    let j = y as usize;
    let v = y - j as f64;
    let first = j.saturating_sub(2);
    let band = strip(first);
    let (x, u) = longitude(band, lon);
    let rows = if j >= 2 && first + 3 < EDGES[band + 1] {
        stencil(band, j, x, lon).map(|r| (r, u, WIDTH[band]))
    } else {
        // Longitude and spacing can differ across latitude strips.
        [0, 1, 2, 3].map(|k| border((j + k).saturating_sub(2).min(ROWS - 1), lon))
    };
    let line = rows.map(|(a, t, _)| map::cubic(a, t));
    let east = |(a, t, w): ([f64; 4], f64, usize)| {
        let [l, b, c, r] = a;
        (c - l).lerp(r - b, t) * (w as f64 / 43200.)
    };
    let curvature =
        |([l, b, c, r], t, _): ([f64; 4], f64, usize)| (l + c - 2. * b).lerp(b + r - 2. * c, t);
    let dx = east(rows[1]).lerp(east(rows[2]), v);
    let dy = (line[2] - line[0]).lerp(line[3] - line[1], v);
    let parallel = (1. - n.y * n.y).max(0.).sqrt();
    let mut h = map::cubic(line, v);
    let north = dy * parallel;
    let mut grade = (dx * dx + north * north).sqrt() / (2. * NORTH * parallel.max(0.015));
    let mut bowl =
        (curvature(rows[1]).lerp(curvature(rows[2]), v) + curvature((line, v, 0))) / NORTH;
    if j == 0 || j == ROWS {
        let row = if j == 0 { 0 } else { ROWS - 1 };
        let pole = Tile::at(strip(row), row, 0).row(row, 0)[0];
        let t = ease(((90. - lat.abs()) * 240.).clamp(0., 1.));
        h = pole.lerp(h, t);
        grade *= t;
        bowl *= t;
    }
    Region {
        h,
        grade,
        bowl,
        survey: 0.,
        lat,
        lon,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packed_posts_match_the_source_on_every_continent() {
        // Direct GDAL reference samples, pixel centres of ETOPO 2022.
        // Includes east-west averaging above 60° and 74.93°.
        for (lat, lon, metres) in [
            (46.84583333333, -121.75416666667, 4032.8),
            (-39.29583333333, 174.0625, 2319.7),
            (-3.07083333333, 37.35416666667, 5758.1),
            (27.22916666667, 100.12916666667, 2270.6),
            (-13.1625, -72.5375, 2122.5),
            (-32.65416666667, -70.0125, 6666.),
            (39.99583333333, -99.99583333333, 688.2),
            (68.99583333333, 27.00833333333, 166.6),
            (-74.00416666667, 139.44166666667, 2716.7),
            (-79.97916666667, 81.31666666667, 3992.6),
            (83.65416666667, -34.25, -1.),
            (60.07916666667, 5.525, -47.6),
            (36.27916666667, 100.32916666667, 2947.1),
            (42.37083333333, 8.6375, 609.7),
            (60.99583333333, 85.00833333333, 142.3),
            (23.99583333333, 15.00416666667, 584.1),
            (-33.9875, 18.40416666667, 654.2),
            (19.47083333333, -155.59583333333, 3988.2),
        ] {
            let h = region(nav::normal(lat, lon)).h;
            assert!((h - metres).abs() < 9., "{lat} {lon} {h} {metres}");
        }
    }

    #[test]
    fn tile_edges_pole_caps_and_antimeridian_are_continuous() {
        let eps = 1e-9;
        let compare = |a, b| {
            let left = region(a);
            let right = region(b);
            assert!(
                (left.h - right.h).abs() < 0.002,
                "{} {} {}",
                left.lat,
                left.h,
                right.h
            );
            assert!((left.grade - right.grade).abs() < 1e-5);
            assert!((left.bowl - right.bowl).abs() < 1e-5);
        };
        for y in (0..ROWS).step_by(16) {
            let lat = 90. - (y as f64 + 0.5) / 120.;
            let w = WIDTH[strip(y)];
            let lon = -180. + 360. * (((y * 47 % w) / 16 * 16) as f64 + 0.5) / w as f64;
            compare(nav::normal(lat, lon - eps), nav::normal(lat, lon + eps));
            compare(nav::normal(lat - eps, lon), nav::normal(lat + eps, lon));
            compare(nav::normal(lat, 180. - eps), nav::normal(lat, -180. + eps));
        }
        for pole in [-90., 90.] {
            compare(nav::normal(pole, 83.), nav::normal(pole, -175.));
        }
    }

    #[test]
    fn cache_collisions_preserve_wrapped_posts() {
        for (band, width) in WIDTH.into_iter().enumerate() {
            let j = EDGES[band] + 17;
            for col in [0, 32, 0, width - 1, width - 33, width - 1] {
                let lon = (col as f64 + 1.75).rem_euclid(width as f64) * 360. / width as f64 - 180.;
                let (x, _) = longitude(band, lon);
                let plain = [0, 1, 2, 3].map(|k| border(j - 2 + k, lon).0);
                assert_eq!(stencil(band, j, x, lon), plain);
                assert_eq!(stencil(band, j, x, lon), plain);
            }
        }
    }

    #[test]
    fn every_tile_is_addressable_even_at_the_last_padded_word() {
        for (b, data) in STRIPS.iter().enumerate() {
            let count = (EDGES[b + 1] - EDGES[b]) * WIDTH[b] / 256;
            let mut size = count * 4 + 8;
            for entry in data[..count * 4].as_chunks::<4>().0 {
                let word = u32::from_le_bytes(*entry);
                let bits = (word >> 28) as usize;
                assert!(bits <= 8);
                if bits > 0 {
                    let j = (word & 0x0fff_ffff) as usize;
                    assert!(j >= count * 4 && j + 4 + bits * 32 + 8 <= data.len());
                    size += 4 + bits * 32;
                }
            }
            assert_eq!(size, data.len());
        }
    }
}
