//! Cockpit glass. One sRGB atlas feeds all seven flight displays. Geometry and
//! hit testing use the same row-major tile order, with (0, 0) at top left.
//! The first 90 scan lines of a primary display remain in view at pilot eye
//! height. Keep the flight-critical readout in that band, above the softkey.

use super::scope;

type Ink = [u8; 3];
const BLACK: Ink = [4, 12, 21];
const WELL: Ink = [9, 28, 41];
const GRID: Ink = [25, 55, 72];
const STEEL: Ink = [116, 161, 182];
const CYAN: Ink = [86, 214, 239];
const ICE: Ink = [225, 247, 252];
const AMBER: Ink = [255, 178, 73];
const GREEN: Ink = [107, 235, 186];

const W: i32 = 384;
const H: i32 = 192;
const STRIDE: usize = W as usize * 4 * 4;

struct Display<'a> {
    pixels: &'a mut [u8],
    start: usize,
}

impl<'a> Display<'a> {
    fn new(pixels: &'a mut [u8], id: usize) -> Self {
        Self {
            pixels,
            start: (id / 4 * H as usize * STRIDE) + id % 4 * W as usize * 4,
        }
    }

    // A bounded span cannot wrap onto an adjacent instrument.
    fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, [r, g, b]: Ink) {
        let left = x.max(0);
        let width = (x + w).min(W) - left;
        if width <= 0 {
            return;
        }
        let len = width as usize * 4;
        for j in y.max(0)..(y + h).min(H) {
            let i = self.start + j as usize * STRIDE + left as usize * 4;
            self.pixels[i..i + len]
                .as_chunks_mut::<4>()
                .0
                .fill([r, g, b, 255]);
        }
    }

    fn cover(&mut self, x: i32, y: i32, colour: Ink, coverage: f32) {
        if coverage <= 0. || !(0..W).contains(&x) || !(0..H).contains(&y) {
            return;
        }
        let i = self.start + y as usize * STRIDE + x as usize * 4;
        let pixel = &mut self.pixels[i..i + 4];
        let a = coverage.min(1.);
        for channel in 0..3 {
            pixel[channel] =
                (pixel[channel] as f32 * (1. - a) + colour[channel] as f32 * a + 0.5) as u8;
        }
        pixel[3] = 255;
    }

    /// Distance to a closed line segment. A one-pixel transition softens
    /// oblique ticks and the chamfered corners of the large numerals.
    fn line(&mut self, a: (f32, f32), b: (f32, f32), width: f32, colour: Ink) {
        let dx = b.0 - a.0;
        let dy = b.1 - a.1;
        let inverse = (dx * dx + dy * dy).max(0.0001).recip();
        let r = width * 0.5 + 0.5;
        let x0 = ((a.0.min(b.0) - r) as i32).max(0);
        let x1 = ((a.0.max(b.0) + r) as i32).min(W - 1);
        let y0 = ((a.1.min(b.1) - r) as i32).max(0);
        let y1 = ((a.1.max(b.1) + r) as i32).min(H - 1);
        for y in y0..=y1 {
            for x in x0..=x1 {
                let u = x as f32 - a.0;
                let v = y as f32 - a.1;
                let t = ((u * dx + v * dy) * inverse).clamp(0., 1.);
                let d = (u - t * dx).powi(2) + (v - t * dy).powi(2);
                if d < r * r {
                    self.cover(x, y, colour, r - d.sqrt());
                }
            }
        }
    }

    fn path(&mut self, points: &[(f32, f32)], width: f32, ink: Ink) {
        for pair in points.windows(2) {
            self.line(pair[0], pair[1], width, ink);
        }
    }

    fn ring(&mut self, centre: (f32, f32), radius: f32, width: f32, ink: Ink) {
        let stroke = width * 0.5 + 0.5;
        let limit = radius + stroke;
        for y in (centre.1 - limit) as i32..=(centre.1 + limit) as i32 {
            for x in (centre.0 - limit) as i32..=(centre.0 + limit) as i32 {
                let dx = x as f32 - centre.0;
                let dy = y as f32 - centre.1;
                let d = (dx * dx + dy * dy).sqrt();
                self.cover(x, y, ink, stroke - (d - radius).abs());
            }
        }
    }

    fn label(&mut self, x: i32, y: i32, text: &str, scale: i32, ink: Ink) {
        for (i, b) in text.bytes().enumerate() {
            let x = x + i as i32 * 6 * scale;
            for (j, bits) in letter(b).iter().enumerate() {
                for k in 0..5 {
                    if bits & (16 >> k) != 0 {
                        self.rect(x + k * scale, y + j as i32 * scale, scale, scale, ink);
                    }
                }
            }
        }
    }

    fn right(&mut self, x: i32, y: i32, text: &str, scale: i32, ink: Ink) {
        self.label(
            x + scale - text.len() as i32 * 6 * scale,
            y,
            text,
            scale,
            ink,
        );
    }

    // A single-stroke, tabular typeface with an open 4 and distinct 6/9.
    // Fit to width for the six-digit distances reached on the outer planets.
    fn number(&mut self, x: i32, y: i32, max_width: i32, height: i32, text: &str, ink: Ink) {
        let units = text.bytes().map(advance).sum::<f32>();
        let scale = (height as f32 / 16.).min(max_width as f32 / units.max(1.));
        let mut left = x as f32 + scale;
        let top = y as f32 + height as f32 - 15. * scale;
        for ch in text.bytes() {
            let at = |x: u8, y: u8| (left + f32::from(x) * scale, top + f32::from(y) * scale);
            let digit: &[(u8, u8)] = match ch {
                b'0' => &[
                    (2, 0),
                    (7, 0),
                    (9, 2),
                    (9, 12),
                    (7, 14),
                    (2, 14),
                    (0, 12),
                    (0, 2),
                    (2, 0),
                ],
                b'1' => &[(1, 3), (5, 0), (5, 14)],
                b'2' => &[
                    (0, 2),
                    (2, 0),
                    (7, 0),
                    (9, 2),
                    (9, 5),
                    (0, 12),
                    (0, 14),
                    (9, 14),
                ],
                b'3' => &[
                    (0, 0),
                    (9, 0),
                    (4, 6),
                    (7, 6),
                    (9, 8),
                    (9, 12),
                    (7, 14),
                    (2, 14),
                    (0, 12),
                ],
                b'4' => &[(7, 14), (7, 0), (0, 9), (0, 10), (9, 10)],
                b'5' => &[
                    (9, 0),
                    (0, 0),
                    (0, 6),
                    (7, 6),
                    (9, 8),
                    (9, 12),
                    (7, 14),
                    (2, 14),
                    (0, 12),
                ],
                b'6' => &[
                    (8, 0),
                    (4, 0),
                    (0, 5),
                    (0, 12),
                    (2, 14),
                    (7, 14),
                    (9, 12),
                    (9, 8),
                    (7, 6),
                    (0, 6),
                ],
                b'7' => &[(0, 0), (9, 0), (3, 14)],
                b'8' => &[
                    (2, 7),
                    (0, 5),
                    (0, 2),
                    (2, 0),
                    (7, 0),
                    (9, 2),
                    (9, 5),
                    (7, 7),
                    (2, 7),
                    (0, 9),
                    (0, 12),
                    (2, 14),
                    (7, 14),
                    (9, 12),
                    (9, 9),
                    (7, 7),
                ],
                b'9' => &[
                    (1, 14),
                    (5, 14),
                    (9, 9),
                    (9, 2),
                    (7, 0),
                    (2, 0),
                    (0, 2),
                    (0, 6),
                    (2, 8),
                    (9, 8),
                ],
                b'.' => &[(0, 13), (0, 14)],
                b'-' | b'+' => &[(0, 7), (6, 7)],
                _ => &[],
            };
            for window in digit.windows(2) {
                let [(a, b), (c, d)] = [window[0], window[1]];
                self.line(at(a, b), at(c, d), scale * 2.1, ink);
            }
            if ch == b'+' {
                self.line(at(3, 4), at(3, 10), 2. * scale, ink);
            }
            left += advance(ch) * scale;
        }
    }
}

fn advance(ch: u8) -> f32 {
    match ch {
        b'.' => 5.,
        b'-' | b'+' => 10.,
        _ => 13.,
    }
}

pub(super) fn paint_rooms(pixels: &mut [u8], readings: &[super::rooms::Reading; 6]) {
    for (id, r) in readings.iter().enumerate() {
        let mut d = Display::new(pixels, id);
        let accent = [GREEN, CYAN, AMBER][id / 2];
        d.rect(0, 0, W, H, BLACK);
        d.rect(0, 0, W, 42, WELL);
        d.rect(0, 0, 6, 42, accent);
        d.label(14, 10, r.title, 3, accent);
        d.right(W - 14, 10, "D2", 3, STEEL);
        d.label(14, 58, &r.value, 6, ICE);
        d.label(14, 123, &r.detail, 3, STEEL);
        for k in 0..24 {
            let ink = if k * 100 < r.level * 24 { accent } else { GRID };
            d.rect(14 + k as i32 * 15, 164, 12, 9, ink);
        }
        // The bottom row doubles as the emitters above the matching
        // physical keys. Sample this strip in the same terminal mesh.
        for (k, state) in r.keys.iter().enumerate() {
            use super::rooms::Indicator::*;
            let color = match state {
                Off => GRID,
                Active => accent,
                Hover => AMBER,
                Pressed => ICE,
            };
            d.rect(12 + k as i32 * 80, 181, 40, 8, color);
        }
    }
}

fn letter(ch: u8) -> [u8; 7] {
    match ch {
        b'A' => [14, 17, 17, 31, 17, 17, 17],
        b'B' => [30, 17, 17, 30, 17, 17, 30],
        b'C' => [15, 16, 16, 16, 16, 16, 15],
        b'D' => [30, 17, 17, 17, 17, 17, 30],
        b'E' => [31, 16, 16, 30, 16, 16, 31],
        b'F' => [31, 16, 16, 30, 16, 16, 16],
        b'G' => [15, 16, 16, 23, 17, 17, 15],
        b'H' => [17, 17, 17, 31, 17, 17, 17],
        b'I' => [31, 4, 4, 4, 4, 4, 31],
        b'J' => [7, 2, 2, 2, 2, 18, 12],
        b'K' => [17, 18, 20, 24, 20, 18, 17],
        b'L' => [16, 16, 16, 16, 16, 16, 31],
        b'M' => [17, 27, 21, 21, 17, 17, 17],
        b'N' => [17, 25, 25, 21, 19, 19, 17],
        b'O' => [14, 17, 17, 17, 17, 17, 14],
        b'P' => [30, 17, 17, 30, 16, 16, 16],
        b'Q' => [14, 17, 17, 17, 21, 18, 13],
        b'R' => [30, 17, 17, 30, 20, 18, 17],
        b'S' => [15, 16, 16, 14, 1, 1, 30],
        b'T' => [31, 4, 4, 4, 4, 4, 4],
        b'U' => [17, 17, 17, 17, 17, 17, 14],
        b'V' => [17, 17, 17, 17, 17, 10, 4],
        b'W' => [17, 17, 17, 21, 21, 21, 10],
        b'X' => [17, 17, 10, 4, 10, 17, 17],
        b'Y' => [17, 17, 10, 4, 4, 4, 4],
        b'Z' => [31, 1, 2, 4, 8, 16, 31],
        b'0' => [14, 17, 19, 21, 25, 17, 14],
        b'1' => [4, 12, 4, 4, 4, 4, 14],
        b'2' => [14, 17, 1, 2, 4, 8, 31],
        b'3' => [30, 1, 1, 14, 1, 1, 30],
        b'4' => [2, 6, 10, 18, 31, 2, 2],
        b'5' => [31, 16, 16, 30, 1, 1, 30],
        b'6' => [14, 16, 16, 30, 17, 17, 14],
        b'7' => [31, 1, 2, 2, 4, 4, 4],
        b'8' => [14, 17, 17, 14, 17, 17, 14],
        b'9' => [14, 17, 17, 15, 1, 1, 14],
        b'/' => [1, 1, 2, 4, 8, 16, 16],
        b'-' => [0, 0, 0, 31, 0, 0, 0],
        b'+' => [0, 4, 4, 31, 4, 4, 0],
        b'%' => [25, 26, 2, 4, 8, 11, 19],
        b'.' => [0, 0, 0, 0, 0, 12, 12],
        b':' => [0, 12, 12, 0, 12, 12, 0],
        _ => [0; 7],
    }
}

#[derive(Default, Clone, PartialEq)]
pub(super) struct Readout {
    pub ball: super::hud::navball::Ball,
    pub reference: &'static str,
    pub afcs: &'static str,
    pub pilot_key: &'static str,
    pub exotic_matter: f32,
    pub power: f32,
    pub powered: bool,
    pub protection: bool,
    pub apsides: [f64; 2],
    pub node: Option<f64>,
    pub eta: f64,
    pub warning: bool,
    pub speed: f32,
    pub climb: f32,
    pub altitude: f64,
    pub heading: f32,
    pub pitch: f32,
    pub roll: f32,
    pub throttle: f32,
    pub vertical: bool,
    pub cruise: f32,
    pub limit: f32,
    pub gear: f32,
    pub touchdown: Option<u32>,
    pub body: &'static str,
    pub target: &'static str,
    pub site: usize,
    pub latitude: f64,
    pub longitude: f64,
    pub gravity: f32,
    pub gate: Option<f64>,
    pub mode: &'static str,
    pub progress: f32,
    pub elapsed: f64,
    pub km: f64,
    pub scan: f32,
    pub surveyed: bool,
    pub systems: [bool; 6],
    pub auto: bool,
    pub water: bool,
    pub zoom: u8,
    pub lights: bool,
    pub guide: bool,
    pub brightness: f32,
    pub heat: f32,
    pub fov: f32,
    pub focus: Option<usize>,
}

impl Readout {
    fn gas_giant(&self) -> bool {
        matches!(self.body, "JUPITER" | "SATURN" | "URANUS" | "NEPTUNE")
    }
}

fn percent(value: f32) -> i32 {
    (100. * value.clamp(0., 1.)).round() as i32
}

fn scale(value: f64) -> (f64, &'static str) {
    if value.abs() >= 1000. {
        (value / 1000., "KM")
    } else {
        (value, "M")
    }
}

fn decimals(value: f64) -> String {
    if value.abs() >= 99.95 {
        format!("{value:.0}")
    } else if value.abs() >= 9.995 {
        format!("{value:.1}")
    } else {
        format!("{value:.2}")
    }
}

impl Display<'_> {
    fn header(&mut self, title: &str, unit: &str) {
        let w = title.len() as i32 * 12 + 14;
        self.rect(12, 7, w, 22, CYAN);
        self.label(20, 11, title, 2, BLACK);
        self.label(23 + w, 11, unit, 2, STEEL);
    }

    fn key(&mut self, action: &str, focused: bool) {
        let back = if focused { CYAN } else { GRID };
        let ink = if focused { BLACK } else { ICE };
        self.rect(10, 158, 364, 26, back);
        self.label(193 - action.len() as i32 * 6, 164, action, 2, ink);
        for x in [27, 351] {
            self.path(
                &[(x as f32, 166.), (x as f32 + 5., 171.), (x as f32, 176.)],
                2.,
                ink,
            );
        }
        if focused {
            self.rect(2, 2, 380, 3, CYAN);
            self.rect(2, 187, 380, 3, CYAN);
            for x in [2, 379] {
                self.rect(x, 5, 3, 182, CYAN);
            }
        }
    }

    fn bar(&mut self, x: i32, y: i32, w: i32, t: f32, tint: Ink) {
        self.rect(x, y, w, 7, GRID);
        self.rect(x, y, (w as f32 * t.clamp(0., 1.)).round() as i32, 7, tint);
        for i in 1..10 {
            self.rect(x + i * w / 10, y, 2, 7, BLACK);
        }
    }

    fn propulsion(&mut self, r: &Readout) {
        let vertical = r.vertical;
        self.header("WARP", if r.powered { r.mode } else { "OFF" });
        let power = percent(r.throttle);
        let tint = if power >= 98 { AMBER } else { ICE };
        self.number(15, 34, 153, 54, &format!("{power:03}"), tint);
        self.label(164, 55, "%", 4, tint);

        // The needle is continuous even between one-percent digit changes.
        let point = |p: f32, rad: f32| {
            let theta = (p * 264. - 132.).to_radians();
            (297. + theta.sin() * rad, 76. - theta.cos() * rad)
        };
        for k in 0..=50 {
            let p = k as f32 / 50.;
            let ink = if k >= 48 {
                AMBER
            } else if p <= r.throttle {
                CYAN
            } else {
                GRID
            };
            let major = k % 5 == 0;
            self.line(
                point(p, if major { 49. } else { 55. }),
                point(p, 64.),
                if major { 4. } else { 2. },
                ink,
            );
        }
        self.line(point(r.throttle, -6.), point(r.throttle, 44.), 4., ICE);
        self.ring((297., 76.), 6., 5., CYAN);
        self.label(267, 130, if vertical { "VTOL" } else { "FIELD" }, 2, STEEL);
        for (i, label, value, ink) in [
            (
                0,
                "EM",
                r.exotic_matter,
                if r.exotic_matter < 0.05 { AMBER } else { CYAN },
            ),
            (1, "LIMIT", r.limit, AMBER),
        ] {
            let y = 102 + i * 29;
            self.label(14, y, label, 2, STEEL);
            self.bar(100, y + 4, 66, value, ink);
            self.right(228, y, &format!("{}%", percent(value)), 2, ink);
        }
    }

    fn attitude(&mut self, r: &Readout) {
        let measured = if r.reference.is_empty() {
            r.speed
        } else {
            r.ball.speed as f32
        };
        let (speed, unit) = if r.mode == "JUMP" {
            (100. * r.progress, "%")
        } else if measured >= 1000. {
            (measured / 1000., "KM/S")
        } else {
            (measured, "M/S")
        };
        self.header(
            if r.mode == "JUMP" {
                "JUMP"
            } else {
                r.reference
            },
            unit,
        );
        if r.systems[5] {
            self.rect(134, 7, 52, 22, GREEN);
            self.label(143, 11, "LVL", 2, BLACK);
        }
        self.number(13, 35, 180, 52, &decimals(speed as f64), ICE);
        for (y, label, v) in [(102, "PITCH", r.pitch), (130, "BANK", r.roll)] {
            self.label(14, y, label, 2, STEEL);
            self.right(180, y, &format!("{v:+.1}"), 2, ICE);
        }

        // Orthographic hemisphere in hull space, shared marker directions
        // with the AFCS panel. Negative Z faces the pilot.
        for y in 11..148 {
            for x in 218..355 {
                let u = (x as f32 - 286.) / 68.;
                let v = (79. - y as f32) / 68.;
                let z2 = 1. - u * u - v * v;
                if z2 < 0. {
                    continue;
                }
                let q = bevy::math::Vec3::new(u, v, -z2.sqrt());
                let latitude = q.dot(r.ball.up).clamp(-1., 1.);
                let mut ink = if latitude > 0. {
                    [22, 72, 103]
                } else {
                    [86, 60, 46]
                };
                if latitude.abs() < 0.018 {
                    ink = ICE;
                } else if (latitude.abs() - 0.5).abs() < 0.01
                    || (latitude.abs() - 0.866).abs() < 0.01
                {
                    ink = STEEL;
                }
                let i = self.start + y * STRIDE + x * 4;
                self.pixels[i..i + 3].copy_from_slice(&ink);
            }
        }
        self.ring((286., 79.), 68., 2., CYAN);
        for (i, q) in r.ball.directions.iter().enumerate() {
            if q.z > 0. || q.length_squared() < 0.5 {
                continue;
            }
            let ink = [GREEN, [245, 132, 252], CYAN, AMBER, ICE][i / 2];
            let at = (286. + q.x * 68., 79. - q.y * 68.);
            self.ring(at, 5., 2., ink);
            if i % 2 != 0 {
                for sign in [-1., 1.] {
                    self.line(
                        (at.0 - 3., at.1 - 3. * sign),
                        (at.0 + 3., at.1 + 3. * sign),
                        1.5,
                        ink,
                    );
                }
            }
        }
        self.path(
            &[
                (224., 76.),
                (258., 76.),
                (270., 88.),
                (286., 73.),
                (302., 88.),
                (314., 76.),
                (348., 76.),
            ],
            4.,
            AMBER,
        );
        self.rect(283, 81, 7, 6, AMBER);
        for x in [201, 364] {
            self.rect(x, 77, 7, 4, ICE);
        }
    }

    // A fixed landing-pad reference replaces the tape in the last 180 m.
    // Keep the signed vertical speed and centre AGL visible alongside it.
    fn flare(&mut self, gap: f64, gear: f32) {
        let down = gear >= 0.999;
        let ink = if down { GREEN } else { AMBER };
        self.rect(227, 9, 144, 140, WELL);
        self.label(240, 15, "PAD", 2, STEEL);
        self.right(360, 15, &format!("{} M", decimals(gap)), 2, ICE);
        // At 82 degrees the bottom of the windshield cuts this display
        // off near row 128. Keep even the contact line above that edge.
        for x in (241..352).step_by(12) {
            self.line((x as f32, 120.), (x as f32 + 7., 113.), 2., STEEL);
        }
        self.rect(237, 110, 124, 3, CYAN);
        self.label(
            264,
            129,
            if down {
                "LOCKED"
            } else if gear > 0. {
                "EXTEND"
            } else {
                "STOWED"
            },
            2,
            ink,
        );
        // Log scale resolves the final metres. The shoes extend below the
        // hull as the same drive that animates the external struts deploys.
        let y = 80. - 32. * (gap.ln_1p() / 181_f64.ln()) as f32;
        for side in [-1., 1.] {
            let pt = |x: f32, dy: f32| (299. + x * side, y + dy);
            self.path(
                &[
                    pt(0., -10.),
                    pt(13., -10.),
                    pt(24., 0.),
                    pt(50., 4.),
                    pt(50., 9.),
                    pt(0., 9.),
                ],
                2.5,
                ICE,
            );
            let foot = 12. + 17. * gear;
            self.line(pt(20., 10.), pt(29., foot), 3., ink);
            self.line(pt(21., foot), pt(37., foot), 3., ink);
        }
    }

    fn altimeter(&mut self, r: &Readout) {
        let gas = r.gas_giant();
        let (h, unit) = scale(r.altitude.max(0.));
        let warn =
            !gas && r.touchdown.is_none() && r.climb < -3. && r.altitude < f64::from(-r.climb) * 5.;
        let tint = if warn { AMBER } else { ICE };
        self.header(if gas { "ALT" } else { "AGL" }, unit);
        if let Some(seconds) = r.touchdown {
            self.right(209, 11, &format!("T-{seconds} S"), 2, CYAN);
        } else if r.systems[4] {
            self.rect(129, 7, 69, 22, GREEN);
            self.label(140, 11, "HOLD", 2, BLACK);
        }
        self.number(13, 35, 200, 52, &decimals(h), tint);

        self.label(13, 102, "VS", 2, STEEL);
        let (rate, unit) = scale(f64::from(r.climb));
        self.right(203, 102, &format!("{rate:+.1} {unit}/S"), 2, tint);
        self.label(13, 130, "GEAR", 2, STEEL);
        let gear_ink = if r.touchdown.is_some() && r.gear < 0.999 {
            AMBER
        } else {
            GREEN
        };
        self.bar(76, 134, 70, r.gear, gear_ink);
        self.right(208, 130, &format!("{}%", percent(r.gear)), 2, gear_ink);

        let gap = (r.altitude - f64::from(super::ships::GROUND_CLEARANCE)).max(0.);
        if r.touchdown.is_some() && gap <= 180. {
            self.flare(gap, r.gear);
            return;
        }

        // Log-spaced steps maintain a readable tape from metres to orbit.
        let step = 10_f64.powf((h.max(1.) * 0.25).log10().floor());
        let index = (h / step).floor();
        self.rect(227, 9, 144, 140, WELL);
        for i in -8..=8 {
            let tick = index + i as f64;
            let y = 79. + (h / step - tick) * 15.;
            if !(14.0..=143.0).contains(&y) || tick < 0. {
                continue;
            }
            let y = y.round() as i32;
            let major = tick as i32 % 2 == 0;
            self.rect(237, y, if major { 19 } else { 9 }, 2, STEEL);
            if major && y > 16 && y < 142 {
                let mark = if step < 1. {
                    format!("{:.1}", tick * step)
                } else {
                    format!("{:.0}", tick * step)
                };
                self.right(360, y - 7, &mark, 2, STEEL);
            }
        }
        self.path(&[(221., 71.), (233., 79.), (221., 87.)], 3., tint);
        self.rect(237, 77, 26, 3, tint);
    }

    fn navigation(&mut self, r: &Readout) {
        let heading = r.heading.rem_euclid(360.);
        self.header("HDG", "DEG");
        self.number(
            13,
            35,
            139,
            52,
            &format!("{:03}", heading.round() as i32 % 360),
            ICE,
        );
        self.label(173, 11, "TARGET", 2, STEEL);
        if r.site > 0 {
            self.right(368, 11, &format!("WP {:02}", r.site), 2, AMBER);
        }
        let size = (32 / r.target.len().max(1) as i32).clamp(2, 5);
        self.label(173, 58 - size * 3, r.target, size, CYAN);
        self.rect(12, 96, 360, 55, WELL);
        for offset in -11..=11 {
            let k = (heading / 5.).floor() as i32 + offset;
            let x = 192. + (k as f32 * 5. - heading) * 3.5;
            if !(17.0..367.0).contains(&x) {
                continue;
            }
            let x = x.round() as i32;
            self.rect(x, 100, 2, if k % 3 == 0 { 18 } else { 9 }, STEEL);
            if (37..348).contains(&x) && k % 6 == 0 {
                let degrees = (k * 5).rem_euclid(360);
                if degrees % 90 == 0 {
                    self.label(
                        x - 7,
                        125,
                        ["N", "E", "S", "W"][degrees as usize / 90],
                        3,
                        CYAN,
                    );
                } else {
                    self.label(x - 17, 127, &format!("{degrees:03}"), 2, ICE);
                }
            }
        }
        self.path(&[(184., 97.), (192., 108.), (200., 97.)], 4., AMBER);
    }

    fn survey(&mut self, r: &Readout) {
        self.header("LOG", r.body);
        let time = r.elapsed as u64;
        self.label(
            15,
            40,
            &format!("{:02}:{:02}:{:02}", time / 3600, time / 60 % 60, time % 60),
            3,
            ICE,
        );
        for (i, key) in ["AP", "PE"].into_iter().enumerate() {
            let km = r.apsides[i] / 1000.;
            let text = if km.is_finite() {
                format!("{key} {km:.0} KM")
            } else {
                format!("{key} ESC")
            };
            self.label(
                15,
                73 + i as i32 * 27,
                &text,
                if text.len() > 16 { 1 } else { 2 },
                CYAN,
            );
        }
        if let Some(t) = r.node {
            self.label(15, 130, &format!("NODE {:.0}S", t), 2, AMBER);
        } else if r.eta > 0. {
            self.label(15, 130, &format!("ETA {:.0}S", r.eta), 2, GREEN);
        } else {
            self.label(15, 130, &format!("LAT {:+.3}", r.latitude), 2, STEEL);
        }
        for rad in [24., 44., 64.] {
            self.ring((291., 78.), rad, 1.7, GRID);
        }
        self.rect(218, 77, 146, 2, GRID);
        self.rect(290, 10, 2, 136, GRID);
        let sweep = r.scan.clamp(0., 1.);
        let angle = sweep * std::f32::consts::TAU;
        self.line(
            (291., 78.),
            (291. + 64. * angle.sin(), 78. - 64. * angle.cos()),
            2.5,
            CYAN,
        );
        for k in 0..40 {
            let a = k as f32 / 40.;
            let (s, c) = (a * std::f32::consts::TAU).sin_cos();
            self.line(
                (291. + 56. * s, 78. - 56. * c),
                (291. + 62. * s, 78. - 62. * c),
                3.,
                if a < sweep { GREEN } else { STEEL },
            );
        }
        self.rect(252, 62, 79, 32, BLACK);
        let text = if r.surveyed && sweep == 0. {
            "LOG".to_string()
        } else {
            format!("{}%", percent(sweep))
        };
        self.label(
            292 - text.len() as i32 * 9,
            67,
            &text,
            3,
            if r.surveyed { GREEN } else { ICE },
        );
    }

    fn pedestal(&mut self, r: &Readout, map: Option<&scope::Tile>) {
        let names = ["BEAM", "LAND", "NAV", "NIGHT", "ALT", "LEVEL"];
        for (i, label) in names.into_iter().enumerate() {
            let x = if i < 3 { 3 } else { 290 };
            let y = i as i32 % 3 * 64 + 3;
            let hover = r.focus == Some(24 + i);
            let on = r.systems[i];
            let ink = if hover {
                AMBER
            } else if on {
                GREEN
            } else {
                STEEL
            };
            self.rect(x, y, 91, 58, if hover { [65, 44, 24] } else { WELL });
            self.rect(x + 4, y + 5, 4, 48, ink);
            let state = if i == 1 && r.auto {
                "AUTO"
            } else if on {
                "ON"
            } else {
                "OFF"
            };
            self.label(x + 50 - label.len() as i32 * 6, y + 9, label, 2, ICE);
            self.label(x + 50 - state.len() as i32 * 6, y + 35, state, 2, ink);
        }
        if !r.gas_giant()
            && let Some(tile) = map
        {
            for (i, &color) in tile.pixels.iter().enumerate() {
                self.rect(
                    98 + (i % scope::SIZE) as i32 * 3,
                    2 + (i / scope::SIZE) as i32 * 3,
                    3,
                    3,
                    color,
                );
            }
        }
        let center = (192., 96.);
        for radius in [25., 49.] {
            self.ring(center, radius, 1.3, [91, 148, 157]);
        }
        for i in 0..24 {
            let (s, c) = (i as f32 * std::f32::consts::TAU / 24.).sin_cos();
            let l = if i % 3 == 0 { 41. } else { 45. };
            self.line(
                (192. + l * s, 96. - l * c),
                (192. + 49. * s, 96. - 49. * c),
                2.,
                ICE,
            );
        }
        self.rect(97, 30, 190, 16, BLACK);
        self.label(104, 31, "N", 2, CYAN);
        self.label(130, 31, &format!("X{}", 1_u32 << (2 * r.zoom)), 2, STEEL);
        if let Some(tile) = map {
            let (v, u) = scale(tile.range);
            self.right(283, 31, &format!("{} {u}", decimals(v)), 2, ICE);
        }
        let (s, c) = r.heading.to_radians().sin_cos();
        let point = |x: f32, y: f32| (192. + x * c + y * s, 96. + x * s - y * c);
        let arrow = [
            point(0., 14.),
            point(-9., -9.),
            point(0., -5.),
            point(9., -9.),
            point(0., 14.),
        ];
        self.path(&arrow, 6., BLACK);
        self.path(&arrow, 3., AMBER);
        let (msg, ink) = if r.gas_giant() {
            ("NO SURFACE", AMBER)
        } else if r.water {
            ("WATER", AMBER)
        } else if map.is_none() {
            ("MAPPING", STEEL)
        } else {
            ("TERRAIN", CYAN)
        };
        let back = if r.focus == Some(30) { AMBER } else { BLACK };
        self.rect(97, 169, 190, 22, back);
        self.label(
            193 - msg.len() as i32 * 6,
            173,
            msg,
            2,
            if back == BLACK { ink } else { BLACK },
        );
        let key = if r.focus == Some(super::console::AP) {
            AMBER
        } else if r.pilot_key == "AP PAUSE" {
            GREEN
        } else {
            CYAN
        };
        self.rect(98, 2, 188, 28, WELL);
        self.rect(98, 2, 188, 3, key);
        self.label(192 - r.pilot_key.len() as i32 * 9, 7, r.pilot_key, 3, key);
    }

    fn systems(&mut self, r: &Readout) {
        self.header("AFCS", if r.warning { "WARNING" } else { r.afcs });
        self.right(370, 11, r.body, 2, CYAN);
        for (y, name, on) in [(42, "CABIN", r.lights), (81, "GUIDE", r.guide)] {
            self.label(14, y, name, 3, STEEL);
            let colour = if on { GREEN } else { AMBER };
            self.rect(120, y - 4, 72, 29, colour);
            self.label(139, y + 3, if on { "ON" } else { "OFF" }, 2, BLACK);
        }
        self.label(212, 44, "PWR", 2, STEEL);
        self.right(
            370,
            44,
            &format!("{:.1} TW", r.power),
            2,
            if r.powered { ICE } else { AMBER },
        );
        self.label(212, 84, "SHIELD", 2, STEEL);
        self.right(
            370,
            84,
            if r.protection { "ON" } else { "OFF" },
            2,
            if r.protection { GREEN } else { AMBER },
        );
        if let Some(m) = r.gate {
            self.label(14, 128, "GATE", 2, AMBER);
            self.right(367, 128, &format!("{m:.0} M"), 2, ICE);
        } else if r.heat > 0.08 {
            self.label(14, 128, "HEAT", 2, AMBER);
            self.bar(89, 132, 212, r.heat, AMBER);
            self.right(369, 128, &format!("{}%", percent(r.heat)), 2, AMBER);
        } else {
            let busy = r.progress > 0. && r.progress < 1.;
            let t = if busy { r.progress } else { r.brightness };
            self.label(14, 128, if busy { "AUTO" } else { "LCD" }, 2, STEEL);
            self.bar(89, 132, 212, t, CYAN);
            self.right(369, 128, &format!("{}%", percent(t)), 2, ICE);
        }
    }
}

pub(super) fn paint(pixels: &mut [u8], r: &Readout, map: Option<&scope::Tile>) {
    if pixels.len() != STRIDE * H as usize * 2 {
        return;
    }
    let mut table = Display::new(pixels, 6);
    table.rect(0, 0, W, H, BLACK);
    table.pedestal(r, map);
    let actions = [
        if r.mode == "APPROACH" {
            "ABORT LANDING"
        } else if r.mode == "JUMP" && r.progress < super::jump::IGNITION {
            "ABORT JUMP"
        } else {
            "BRAKE"
        },
        if r.guide { "GUIDE OFF" } else { "GUIDE ON" },
        match r.mode {
            "PARK" => "HOLD TO LIFT OFF",
            "APPROACH" | "LIFTOFF" | "JUMP" => "AUTO FLIGHT",
            _ if r.gas_giant() => "NO SURFACE",
            _ if r.water => "WATER / NO LANDING",
            _ => "HOLD TO LAND",
        },
        "L CHART / R AFCS",
        if r.mode == "FLIGHT" {
            "HOLD TO SCAN"
        } else {
            "SCAN INACTIVE"
        },
        if r.lights { "LIGHTS OFF" } else { "LIGHTS ON" },
    ];
    for (i, action) in actions.into_iter().enumerate() {
        let mut d = Display::new(pixels, i);
        d.rect(0, 0, W, H, BLACK);
        match i {
            0 => d.propulsion(r),
            1 => d.attitude(r),
            2 => d.altimeter(r),
            3 => d.navigation(r),
            4 => d.survey(r),
            _ => d.systems(r),
        }
        d.key(action, r.focus == Some(i));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn atlas(r: &Readout) -> Vec<u8> {
        let mut pixels = vec![0; 1536 * 384 * 4];
        paint(&mut pixels, r, None);
        pixels
    }

    fn same_rows(a: &[u8], b: &[u8], id: usize, rows: usize) -> bool {
        let width = W as usize * 4;
        let start = id / 4 * H as usize * STRIDE + id % 4 * width;
        (0..rows).all(|y| {
            let i = start + y * STRIDE;
            a[i..i + width] == b[i..i + width]
        })
    }

    #[test]
    fn approach_changes_the_altimeter_above_the_softkey() {
        let mut r = Readout {
            altitude: 16.,
            gear: 0.5,
            ..Default::default()
        };
        let plain = atlas(&r);
        r.touchdown = Some(7);
        let approach = atlas(&r);
        assert!(!same_rows(&plain, &approach, 2, 90));
        r.gear = 1.;
        let locked = atlas(&r);
        assert!(!same_rows(&locked, &approach, 2, 135));
        r.touchdown = None;
        r.gear = 0.5;
        r.water = true;
        let water = atlas(&r);
        assert!(same_rows(&plain, &water, 2, 156));
        assert!(!same_rows(&plain, &water, 2, 192));
    }

    #[test]
    fn hover_only_changes_the_selected_physical_display() {
        let mut r = Readout::default();
        let plain = atlas(&r);
        for focus in 0..6 {
            r.focus = Some(focus);
            let pixels = atlas(&r);
            for id in 0..8 {
                assert_eq!(same_rows(&pixels, &plain, id, 192), focus != id);
            }
        }
    }

    #[test]
    fn primary_readings_change_above_pilot_sightline() {
        let plain = atlas(&Readout::default());
        let flying = atlas(&Readout {
            throttle: 0.42,
            speed: 218.,
            altitude: 34.,
            heading: 73.,
            ..Default::default()
        });
        for id in 0..4 {
            assert!(!same_rows(&plain, &flying, id, 90));
        }
    }
}
