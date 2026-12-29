//! Geometric positions from JPL DE440s, rotations from the IAU WGCCRE.
//! All public times are Unix UTC seconds. The inertial axes are the J2000
//! ecliptic, mapped into Bevy as (X, Z, -Y). See SOURCES.md for precision,
//! origin conventions and the offline generation of de440.bin.

use bevy::math::{DQuat, DVec3};

pub(crate) const AU: f64 = 149_597_870_700.;
const DAY: f64 = 86_400.;
const J2000: f64 = 946_728_000.; // 2000 Jan 1 12:00 on the indicated time scale
const OBLIQUITY: f64 = 84_381.448 / 3600.;
const FIRST: f64 = -949_060_800.;
const LAST: f64 = 3_787_041_600.;
const EARTH_MOON_MASS_RATIO: f64 = 81.30056822149722;
const DATA: &[u8] = include_bytes!("de440.bin");

/// UTC -> barycentric dynamical time in seconds from JD 2451545.0.
/// Future leap seconds cannot be predicted. Use the last known offset.
fn tdb(utc: f64) -> f64 {
    // Effective midnights from IERS Bulletin C. Before 1972 the last
    // historical UTC drift segment is sufficient for the covered dates.
    const LEAPS: [u32; 27] = [
        78796800, 94694400, 126230400, 157766400, 189302400, 220924800, 252460800, 283996800,
        315532800, 362793600, 394329600, 425865600, 489024000, 567993600, 631152000, 662688000,
        709948800, 741484800, 773020800, 820454400, 867715200, 915148800, 1136073600, 1230768000,
        1341100800, 1435708800, 1483228800,
    ];
    let delta = if utc < 63_072_000. {
        4.21317 + (40587. + utc / DAY - 39126.) * 0.002592
    } else {
        10. + LEAPS.partition_point(|&t| f64::from(t) <= utc) as f64
    };
    let tt = utc - J2000 + delta + 32.184;
    let anomaly = (357.53 + 0.9856003 * tt / DAY).to_radians();
    tt + 0.001658 * anomaly.sin() + 0.000014 * (2. * anomaly).sin()
}

/// Each 20-byte directory entry stores a byte offset, block duration in
/// days, bytes per axis and signed coefficient widths (highest order first).
/// Clenshaw evaluation avoids forming large powers at the ends of a block.
fn series(slot: usize, time: f64) -> DVec3 {
    let entry = &DATA[slot * 20..][..20];
    let start = u32::from_le_bytes(entry[..4].try_into().unwrap()) as usize;
    let stride = usize::from(entry[5]);
    let interval = f64::from(entry[4]) * DAY;
    // Keep a bad host clock or a far-future save inside the kernel. Never
    // extrapolate a Chebyshev polynomial beyond its own [-1, 1] segment.
    let index = (time.clamp(FIRST, LAST - 0.0001) - FIRST) / interval;
    let x = 2. * index.fract() - 1.;
    let mut data = &DATA[start + (index as usize) * stride * 3..];
    let mut component = || {
        let (mut u, mut v) = (0., 0.);
        for &width in &entry[6..] {
            if width == 0 {
                break;
            }
            let width = usize::from(width);
            let mut bytes = [0u8; 8];
            bytes[8 - width..].copy_from_slice(&data[..width]);
            let coefficient = (i64::from_le_bytes(bytes) >> (8 * (8 - width))) as f64;
            data = &data[width..];
            (u, v) = (coefficient + 2. * x * u - v, u);
        }
        u - x * v
    };
    DVec3::new(component(), component(), component())
}

fn ecliptic() -> DQuat {
    DQuat::from_rotation_x(-OBLIQUITY.to_radians())
}

/// Heliocentric metres, without light-time or aberration. All other planets
/// are system barycentres. The Earth and Moon are resolved separately.
pub(crate) fn solar_position(body: usize, utc: f64) -> DVec3 {
    let t = tdb(utc);
    let system = match body {
        2 | 3 => {
            let moon = series(3, t);
            let earth = series(2, t) - moon / (1. + EARTH_MOON_MASS_RATIO);
            if body == 2 { earth } else { earth + moon }
        }
        _ => series(body, t),
    };
    let q = system - series(9, t);
    ecliptic() * DVec3::new(q.x, q.z, -q.y)
}

/// Local Greenwich mean sidereal angle on the equator of date. Undo mean
/// precession so that terrestrial sites rotate in the same J2000 frame as
/// the SPK coordinates. UTC stands in for UT1 (< 0.9 s in modern UTC).
fn terrestrial(utc: f64, t: f64) -> DQuat {
    let days = (utc - J2000) / DAY;
    let gmst = 280.46061837 + 360.98564736629 * days + (0.000387933 - t / 38_710_000.) * t * t;
    let zeta = (2306.2181 + (0.30188 + 0.017998 * t) * t) * t / 3600.;
    let z = (2306.2181 + (1.09468 + 0.018203 * t) * t) * t / 3600.;
    let theta = (2004.3109 - (0.42665 + 0.041833 * t) * t) * t / 3600.;
    DQuat::from_rotation_y(-zeta.to_radians())
        * DQuat::from_rotation_z(-theta.to_radians())
        * DQuat::from_rotation_y((gmst - z).rem_euclid(360.).to_radians())
}

// Pole right ascension, declination and prime meridian. Angles in degrees,
// rates per day for d, per Julian century for t. Positive longitude is east
// even on retrograde planets. Keep the physical sign in the spin rate.
fn pole(body: usize, d: f64, t: f64) -> (f64, f64, f64) {
    let sin = |x: f64| x.to_radians().sin();
    let cos = |x: f64| x.to_radians().cos();
    match body {
        0 => {
            let w = 329.5988 + 6.1385108 * d + 0.01067257 * sin(174.7910857 + 4.092335 * d)
                - 0.00112309 * sin(349.5821714 + 8.184670 * d)
                - 0.00011040 * sin(164.3732571 + 12.277005 * d)
                - 0.00002539 * sin(339.1643429 + 16.369340 * d)
                - 0.00000571 * sin(153.9554286 + 20.461675 * d);
            (281.0103 - 0.0328 * t, 61.4155 - 0.0049 * t, w)
        }
        1 => (272.76, 67.16, 160.20 - 1.4813688 * d),
        3 => {
            // IAU lunar physical libration adds periodic pole and spin
            // variations to the optical libration from the Moon’s orbit.
            let mut ra = 269.9949 + 0.0031 * t;
            let mut dec = 66.5392 + 0.0130 * t;
            let mut w = 38.3213 + (13.17635815 - 1.4e-12 * d) * d;
            for (a, b, r, s, p) in [
                (125.045, -0.0529921, -3.8787, 1.5419, 3.5610),
                (250.089, -0.1059842, -0.1204, 0.0239, 0.1208),
                (260.008, 13.0120009, 0.0700, -0.0278, -0.0642),
                (176.625, 13.3407154, -0.0172, 0.0068, 0.0158),
                (357.529, 0.9856003, 0., 0., 0.0252),
                (311.589, 26.4057084, 0.0072, -0.0029, -0.0066),
                (134.963, 13.0649930, 0., 0.0009, -0.0047),
                (276.617, 0.3287146, 0., 0., -0.0046),
                (34.226, 1.7484877, 0., 0., 0.0028),
                (15.134, -0.1589763, -0.0052, 0.0008, 0.0052),
                (119.743, 0.0036096, 0., 0., 0.0040),
                (239.961, 0.1643573, 0., 0., 0.0019),
                (25.053, 12.9590088, 0.0043, -0.0009, -0.0044),
            ] {
                let (sn, cs) = (a + b * d).to_radians().sin_cos();
                ra += r * sn;
                dec += s * cs;
                w += p * sn;
            }
            (ra, dec, w)
        }
        4 => {
            let ra = 317.269202 - 0.10927547 * t
                + 0.000068 * sin(198.991226 + 19139.4819985 * t)
                + 0.000238 * sin(226.292679 + 38280.8511281 * t)
                + 0.000052 * sin(249.663391 + 57420.7251593 * t)
                + 0.000009 * sin(266.183510 + 76560.6367950 * t)
                + 0.419057 * sin(79.398797 + 0.5042615 * t);
            let dec = 54.432516 - 0.05827105 * t
                + 0.000051 * cos(122.433576 + 19139.9407476 * t)
                + 0.000141 * cos(43.058401 + 38280.8753272 * t)
                + 0.000031 * cos(57.663379 + 57420.7517205 * t)
                + 0.000005 * cos(79.476401 + 76560.6495004 * t)
                + 1.591274 * cos(166.325722 + 0.5042615 * t);
            let w = 176.049863
                + 350.891982443297 * d
                + 0.000145 * sin(129.071773 + 19140.0328244 * t)
                + 0.000157 * sin(36.352167 + 38281.0473591 * t)
                + 0.000040 * sin(56.668646 + 57420.9295360 * t)
                + 0.000001 * sin(67.364003 + 76560.2552215 * t)
                + 0.000001 * sin(104.792680 + 95700.4387578 * t)
                + 0.584542 * sin(95.391654 + 0.5042615 * t);
            (ra, dec, w)
        }
        5 => {
            let mut ra = 268.056595 - 0.006499 * t;
            let mut dec = 64.495303 + 0.002413 * t;
            for (a, b, r, s) in [
                (99.360714, 4850.4046, 0.000117, 0.000050),
                (175.895369, 1191.9605, 0.000938, 0.000404),
                (300.323162, 262.5475, 0.001432, 0.000617),
                (114.012305, 6070.2476, 0.000030, -0.000013),
                (49.511251, 64.3000, 0.002150, 0.000926),
            ] {
                let (sn, cs) = (a + b * t).to_radians().sin_cos();
                ra += r * sn;
                dec += s * cs;
            }
            (ra, dec, 284.95 + 870.536 * d)
        }
        6 => (
            40.589 - 0.036 * t,
            83.537 - 0.004 * t,
            38.90 + 810.7939024 * d,
        ),
        7 => (257.311, -15.175, 203.81 - 501.1600928 * d),
        8 => {
            let n = 357.85 + 52.316 * t;
            (
                299.36 + 0.70 * sin(n),
                43.46 - 0.51 * cos(n),
                249.978 + 541.1397757 * d - 0.48 * sin(n),
            )
        }
        _ => unreachable!("Earth is handled by terrestrial()"),
    }
}

/// Rotate body-fixed coordinates (x at zero longitude, y north, -z east)
/// into the frame of solar_position. A camera's local-to-inertial rotation
/// is this rotation times the tangent frame, including at the poles.
pub(crate) fn body_to_inertial(body: usize, utc: f64) -> DQuat {
    let d = tdb(utc) / DAY;
    let t = d / 36_525.;
    let equatorial = if body == 2 {
        terrestrial(utc, t)
    } else {
        let (ra, dec, w) = pole(body, d, t);
        DQuat::from_rotation_y((ra + 90.).to_radians())
            * DQuat::from_rotation_x((90. - dec).to_radians())
            * DQuat::from_rotation_y(w.rem_euclid(360.).to_radians())
    };
    ecliptic() * equatorial
}

pub(crate) fn sun(body: usize, utc: f64) -> DVec3 {
    body_to_inertial(body, utc).inverse() * -solar_position(body, utc).normalize()
}

/// Fraction of the solar disc visible past the Earth or Moon. Apply to
/// direct light at the observer, never to the whole planet. The observer
/// is a body-fixed displacement from the centre in metres (Position::world).
pub(crate) fn eclipse(body: usize, local_eye: DVec3, utc: f64) -> f32 {
    let companion = match body {
        2 => 3,
        3 => 2,
        _ => return 1.,
    };
    let eye = solar_position(body, utc) + body_to_inertial(body, utc) * local_eye;
    let to_companion = solar_position(companion, utc) - eye;
    let distance = to_companion.length();
    let radius = super::BODIES[companion].radius;
    if distance >= eye.length() || to_companion.dot(-eye) <= 0. {
        return 1.;
    }
    let sun_radius = (695_700_000. / eye.length()).asin();
    let shadow_radius = (radius / distance).min(1.).asin();
    // acos of a normalized dot loses the small separation at conjunction.
    let d = to_companion
        .cross(-eye)
        .length()
        .atan2(to_companion.dot(-eye));
    disc_light(sun_radius, shadow_radius, d) as f32
}

/// Angular-circle overlap. Resolve disjoint, total and annular geometries
/// first so the partial-overlap formula never divides by zero at conjunction.
fn disc_light(sun: f64, shadow: f64, distance: f64) -> f64 {
    if distance >= sun + shadow {
        return 1.;
    }
    if distance <= (sun - shadow).abs() {
        return (1. - (shadow / sun).powi(2)).max(0.);
    }
    let sum = sun + shadow;
    let diff = (sun - shadow).abs();
    let chord =
        ((sum - distance) * (sum + distance) * (distance - diff) * (distance + diff)).sqrt();
    let delta = (sun - shadow) * sum;
    let covered = sun * sun * chord.atan2(distance * distance + delta)
        + shadow * shadow * chord.atan2(distance * distance - delta)
        - 0.5 * chord;
    (1. - covered / (std::f64::consts::PI * sun * sun)).clamp(0., 1.)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NEW_YEAR: f64 = 1_767_225_600.; // 2026-01-01T00:00:00Z

    #[test]
    fn positions_match_full_precision_de440s_at_2026_new_year() {
        // Independent double-precision evaluation of the source SPK, taking
        // 399 and 301 separately and using NumPy's polynomial.chebyshev.
        let points = [
            [-32191353112., -2050306155., 61217993962.],
            [13298235713., -2250692691., 107973827982.],
            [-26074199361., -8892833., -144774300472.],
            [-25929943116., 22860529., -145103725412.],
            [50951685810., -5597567532., 207492004369.],
            [-253420112423., 2606948808., -737350107298.],
            [1422278267978., -57286349082., -38557791071.],
            [1478074120483., -9831535886., -2513246749899.],
            [4468805541613., -104578968453., -77632616910.],
        ];
        for (id, point) in points.into_iter().enumerate() {
            let position = solar_position(id, NEW_YEAR);
            let error = position.distance(DVec3::from_array(point));
            assert!(error < 20., "body {id} error {error} m");
            let light = body_to_inertial(id, NEW_YEAR) * sun(id, NEW_YEAR);
            assert!(light.distance(-position.normalize()) < 1e-12);
        }
        assert!((tdb(NEW_YEAR) - (NEW_YEAR - J2000) - 69.184).abs() < 0.002);
        assert!((tdb(J2000) - 64.184).abs() < 0.002);
    }

    #[test]
    fn late_light_dispatch_times_use_moving_receivers() {
        // 2093-02-28 08:00 UTC. Keep a common barycentric origin across the
        // emission and reception epochs (the Sun itself also moves).
        let start = 3_886_646_400.;
        let light_time = |from, to, t| {
            let emit = series(from, tdb(t));
            let mut delay = 0.;
            for _ in 0..5 {
                let arrival = tdb(t + delay);
                let mut receiver = series(to, arrival);
                if to == 2 {
                    receiver -= series(3, arrival) / (1. + EARTH_MOON_MASS_RATIO);
                }
                delay = emit.distance(receiver) / 299_792_458.;
            }
            delay
        };
        let relay = light_time(8, 6, start);
        let down = light_time(6, 2, start + relay + 480.);
        let direct = light_time(8, 2, start + 360.);
        let legs = [relay, down, direct].map(|x| x.round() as i32);
        assert_eq!(legs, [11848, 4200, 14551]);
        assert_eq!(legs[0] + 480 + legs[1] - 360 - legs[2], 26 * 60 + 57);
    }

    #[test]
    fn record_boundaries_and_clock_limits_are_safe() {
        for slot in 0..10 {
            let step = f64::from(DATA[slot * 20 + 4]) * DAY;
            let at = FIRST + step * ((tdb(NEW_YEAR) - FIRST) / step).floor();
            let gap = series(slot, at - 0.000001).distance(series(slot, at));
            assert!(gap < 20., "slot {slot} gap {gap}");
            assert_eq!(series(slot, -1e12), series(slot, FIRST));
            assert_eq!(series(slot, 1e12), series(slot, LAST));
        }
    }

    #[test]
    fn earth_light_tracks_greenwich_seasons_and_eccentricity() {
        let march = 1_774_008_000.; // 2026-03-20 12:00 UTC near equinox
        let june = 1_782_043_200.;
        let december = 1_797_854_400.;
        let noon = sun(2, march);
        assert!(noon.x > 0.99 && noon.y.abs() < 0.002);
        assert!(sun(2, march + DAY / 2.).x < -0.99);
        let longitude = (-noon.z).atan2(noon.x).to_degrees();
        assert!((longitude - 1.86).abs() < 0.03);
        assert!((sun(2, june).y.asin().to_degrees() - 23.44).abs() < 0.03);
        assert!((sun(2, december).y.asin().to_degrees() + 23.44).abs() < 0.03);
        assert!(solar_position(2, NEW_YEAR).length() < 0.984 * AU);
        assert!(solar_position(2, NEW_YEAR + 182. * DAY).length() > 1.016 * AU);
    }

    #[test]
    fn spin_and_lunar_libration_have_the_expected_sign_and_scale() {
        for body in 0..9 {
            let r = body_to_inertial(body, NEW_YEAR);
            let next = body_to_inertial(body, NEW_YEAR + 3600.);
            assert!(r.is_normalized());
            let local = r.inverse() * (next * DVec3::X);
            assert_eq!(local.z > 0., matches!(body, 1 | 7));
        }
        let mut near = f64::MAX;
        let mut far = 0f64;
        for day in 0..35 {
            let time = NEW_YEAR + f64::from(day) * DAY;
            let earth = solar_position(2, time) - solar_position(3, time);
            near = near.min(earth.length());
            far = far.max(earth.length());
            let facing = body_to_inertial(3, time) * DVec3::X;
            assert!(facing.dot(earth.normalize()) > 0.98);
        }
        assert!(near < 370e6 && far > 395e6);
    }

    #[test]
    fn total_partial_and_annular_eclipses_use_observer_parallax() {
        // 2024 Apr 8 18:42 UTC. The path of totality crossed Dallas,
        // whereas the same Sun remained partially visible from New York.
        let april = 1_712_601_720.;
        let site = |lat, lon| super::super::normal(lat, lon) * super::super::BODIES[2].radius;
        let dallas = site(32.78, -96.80);
        let ny = site(40.71, -74.01);
        assert!(eclipse(2, dallas, april) < 0.02);
        assert!((0.1..0.99).contains(&eclipse(2, ny, april)));
        assert_eq!(eclipse(2, dallas, april + DAY), 1.);
        // Total lunar eclipse on 2022 Nov 8, as seen from the near side.
        assert_eq!(eclipse(3, DVec3::X * 1_737_400., 1_667_905_140.), 0.);
        assert_eq!(disc_light(1., 0.5, 0.), 0.75);
        assert_eq!(disc_light(1., 1., 0.), 0.);
        assert_eq!(disc_light(1., 1., 2.), 1.);
        for shadow in [0.97_f64, 1.03] {
            let tangent = (1. - shadow).abs();
            let at = disc_light(1., shadow, tangent);
            let just = disc_light(1., shadow, tangent + 1e-9);
            assert!(just >= at && just - at < 1e-11);
        }
        // Equal apparent diameters expose a thin crescent at conjunction.
        let r = 0.00465;
        let d = 1e-10;
        assert!((disc_light(r, r, d) - 2. * d / (std::f64::consts::PI * r)).abs() < 1e-13);
    }
}
