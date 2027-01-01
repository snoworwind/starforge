//! Synthetic relief, not a DEM. Landmarks and broad material provinces are
//! anchored in planet-fixed directions. Evaluate the same continuous field for
//! orbital albedo, chart, reflected light, local mesh and landing gear.
use super::*;
use std::sync::OnceLock;

// Linear reflectance of the dark and light end members. Ice, carbonaceous
// rock, tholins and sulphur are deliberately distinct even at grazing angles.
fn materials(id: usize) -> (Vec3, Vec3) {
    let (a, b) = match id {
        9 => (0x423e39, 0x979494),
        10 => (0x713725, 0xe8c99d),
        11 => (0x645c60, 0xbfbfc5),
        12 => (0x2e231e, 0x8a7160),
        13 => (0x41322c, 0x9a8377),
        14 => (0x9a451a, 0xffe495),
        15 => (0xb88764, 0xfff3dc),
        16 => (0x493e35, 0xbdb4a4),
        17 => (0x302722, 0x958575),
        18 => (0x756e67, 0xdedcd9),
        19 => (0xabc4dc, 0xfafaff),
        20 => (0x8e8680, 0xe1dcd3),
        21 => (0x625d5b, 0xe0dace),
        22 => (0x857d74, 0xdbd3c4),
        23 => (0x452819, 0xd79a53),
        24 => (0x312722, 0xe3dace),
        25 => (0x564f4a, 0xd4c9bf),
        26 => (0x5a5758, 0xcccaca),
        27 => (0x3b393c, 0x6b6566),
        28 => (0x504144, 0xbba699),
        29 => (0x40383a, 0xad9286),
        30 => (0x716258, 0xebd4c0),
        31 => (0x423f40, 0x918989),
        32 => (0x493134, 0xb2644a),
        33 => (0x241e22, 0x76534a),
        34 => (0x332322, 0xbb8055),
        35 => (0x683427, 0xefab7b),
        36 => (0x303c3a, 0xc2a679),
        37 => (0x56566b, 0xd7e9ee),
        38 => (0x675d67, 0xe7dbe0),
        39 => (0x4b4351, 0xede5f8),
        40 => (0x452d25, 0xc8a88b),
        41 => (0x242123, 0x756d69),
        _ => unreachable!(),
    };
    (linear(a), linear(b))
}
fn linear(c: u32) -> Vec3 {
    let rgb = Vec3::new((c >> 16) as f32, ((c >> 8) & 255) as f32, (c & 255) as f32) / 255.;
    rgb * rgb
}
fn band(x: f64, w: f64) -> f64 {
    1. - rise(0., w, x.abs())
}

// Widely separated impact centres with raised rims, dark basins and
// brighter ejecta. Compact support remains inside the jittered cell.
fn pit(q: DVec3) -> (f64, f64) {
    let (i, d) = lattice(q);
    let h = hash(i);
    let shift = |s: u32| f64::from((h >> s) & 255) * 0.30 / 255. - 0.15;
    let r = (d - DVec3::new(shift(0), shift(8), shift(16))).length()
        / (0.13 + f64::from(h >> 24) * 0.00054);
    let rim = band(r - 0.86, 0.29);
    let hollow = band(r, 0.84);
    (rim * 0.31 - hollow, rim * 0.35 - hollow * 0.29)
}
fn cratered(id: usize) -> bool {
    matches!(id, 9 | 11..=13 | 16..=18 | 20..=22 | 24..=29 | 31 | 38..=41)
}
fn anchor(id: usize) -> DVec3 {
    static CENTRES: OnceLock<[DVec3; BODIES.len()]> = OnceLock::new();
    CENTRES.get_or_init(|| std::array::from_fn(|i| Position::anchor(i).up))[id]
}
pub(in crate::voyage) fn orbital_sample(id: usize, n: DVec3) -> (f64, Vec3) {
    let radius = BODIES[id].radius;
    let q = n + DVec3::new(2.19, 0.47, 1.573) * id as f64;
    let province = detail(q * 0.91);
    let a = detail(q * 2.4);
    let b = detail(turn(q) * 7.);
    let c = detail(q * 22.);
    let f = detail(turn(q) * 71.);
    let grain = detail(q * 190.);
    let h = a + 0.56 * b + 0.29 * c + 0.13 * f + 0.04 * grain;
    let (lo, hi) = materials(id);
    let mut col = lo.lerp(
        hi,
        (0.52 + province * 0.68 + h * 0.43 + 0.11 * f).clamp(0., 1.) as f32,
    );
    let mut level = h * 1.45;
    let site = anchor(id);
    let chord = n.distance(site);
    let ice = linear(0xeffaff);
    let fracture = band(b + 0.28 * c + 0.06 * f, 0.045);
    let seam = band(a + 0.41 * b + 0.047 * c, 0.023);
    // Long arcuate lineae across the ice are distinct from small chaotic cracks.
    let lineae = |axis: DVec3, offset: f64| {
        let distance = (n - 2. * n.dot(site) * site).dot(axis) + offset + 0.038 * a + 0.008 * b;
        band(distance, 0.014) + 0.42 * band(distance - 0.021, 0.006)
    };
    let scar = if matches!(id, 15 | 21 | 26 | 28 | 38) {
        let fault = lineae(DVec3::new(0.71, 0.54, -0.45), 0.26)
            .max(lineae(DVec3::new(0.21, 0.88, 0.42), -0.53))
            .max(lineae(DVec3::new(-0.23, 0.94, -0.26), 0.61))
            .max(lineae(DVec3::new(0.44, 0.78, -0.32), 0.03));
        fault.max(0.55 * fracture).max(0.72 * seam)
    } else {
        0.
    };
    if cratered(id) {
        for (p, k) in [(q * 3.9, 0.64), (turn(q) * 13., 0.42), (q * 45., 0.23)] {
            let (d, t) = pit(p);
            level += k * d;
            col = col.lerp(hi, t.max(0.) as f32) * (1. + t.min(0.) as f32);
        }
    }
    // Radius of the principal crater or basin in kilometres (illustrative
    // for Nereid); longitude and latitude come from the same chart marker.
    let basin = match id {
        9 => 46.,
        12 => 4.5,
        13 => 0.95,
        17 => 1800.,
        18 => 65.,
        20 => 225.,
        22 => 180.,
        27 => 58.,
        29 => 103.,
        41 => 115.,
        31 => 48.,
        35 => 680.,
        _ => 0.,
    };
    if basin > 0. {
        let r = chord * radius / (basin * 1000.) * (1. + 0.08 * f);
        let floor = band(r, 1.);
        let rim = band(r - 0.98, 0.18);
        level = level * (1. - floor * 0.86) - floor * 0.81 + rim * 0.46;
        col = col
            .lerp(lo, (floor * 0.58) as f32)
            .lerp(hi, (rim * 0.75) as f32);
        if matches!(id, 18 | 20 | 29) {
            col = col.lerp(ice, (0.52 * band(r, 0.25)) as f32);
        }
        match id {
            9 => col = col.lerp(ice, band(r, 0.27) as f32),
            17 => {
                let rings = (r * 54. + 0.7 * c).cos() * band(r - 0.63, 0.54);
                level += rings * 0.09;
                col = col.lerp(ice, ((0.26 * floor + 0.07 * rings).max(0.)) as f32);
            }
            27 => col = col.lerp(ice, (0.48 * band(r - 0.58, 0.15)) as f32),
            _ => {
                level += 0.48 * band(r, 0.23);
            }
        }
    }
    match id {
        10 => {
            // The western nitrogen-ice lobe and paler eastern uplands of Tombaugh Regio.
            let dark =
                band(n.y + 0.14 + 0.08 * b + 0.031 * c, 0.37) * rise(-0.49, 0.3, n.z + 0.36 * a);
            col = col.lerp(linear(0x632812), dark as f32);
            let east = nav::east(site);
            let x = n.dot(east);
            let y = n.dot(site.cross(east));
            let lobe = |dx: f64, dy: f64, w: f64| {
                if n.dot(site) < 0. {
                    0.
                } else {
                    band(
                        (((x - dx) / w).powi(2) + ((y - dy) / 0.52).powi(2)).sqrt() + 0.11 * c,
                        1.32,
                    )
                }
            };
            let plain = rise(0.10, 0.43, lobe(0., 0., 0.34));
            let upland = lobe(0.44, 0.03, 0.39);
            col = col.lerp(ice, plain.max(upland * 0.79) as f32);
            level = level.lerp(-0.67 + grain * 0.035, plain);
        }
        11 => col = col.lerp(linear(0x843e2e), rise(0.69, 0.98, n.y + 0.13 * c) as f32),
        12 | 13 => {
            level += 0.68 * (n.x * n.x - n.y * n.y);
            let groove = (n.dot(site) * 126. + 0.74 * b).cos().max(0.).powi(4);
            level -= groove * if id == 12 { 0.17 } else { 0.04 };
        }
        40 => {
            // Hyperion's porous material leaves a honeycomb of steep-walled
            // depressions trapping optically dark material on their floors.
            for p in [q * 6.5, turn(q) * 9., q * 19., turn(q) * 21.] {
                let (bowl, _) = pit(p);
                level += bowl * 1.8;
                col = col.lerp(lo, rise(0.05, 0.74, -bowl) as f32);
            }
            let face = band(chord, 0.44);
            level += face * (rise(-0.05, 0.05, n.dot(nav::east(site))) - 0.5) * 1.8;
        }
        41 => {
            level += 0.51 * (n.x * n.x - n.y * n.y);
            col *= 1. - 0.26 * seam as f32;
        }
        33 => {
            let lava = band(c + 0.32 * f, 0.087) * rise(-0.2, 0.42, b);
            let hot = rise(0.49, 0.98, n.x + 0.42 * province + 0.19 * b);
            col = col.lerp(linear(0xfb5516), (hot * (0.43 + 0.56 * lava)) as f32);
            level = level.lerp(-0.25 + 0.05 * c, hot);
        }
        34 => {
            let plateau = rise(-0.38, 0.64, province + 1.24 * band(chord, 0.4) + 0.28 * c);
            col = col.lerp(linear(0x372933), (plateau * 0.82) as f32);
            level = level * (1. - 0.61 * plateau) + plateau * 0.92;
        }
        14 => {
            let vent = band(chord, 0.18);
            let ejecta = band(chord - 0.29, 0.11);
            let fissure = band(c + 0.22 * f, 0.075) * rise(-0.12, 0.38, b);
            col = col
                .lerp(linear(0xbb361a), ejecta as f32)
                .lerp(linear(0x2a191b), vent as f32);
            col = col.lerp(linear(0xff5613), fissure as f32);
            level += 1.12 * band(chord - 0.061, 0.078) - 0.54 * vent;
        }
        15 | 16 | 19 | 21 | 25 | 26 | 28 | 38 => {
            let streak = if id == 19 {
                let stripe = (n.x * 111. + c * 0.9).cos().max(0.).powi(3) * rise(0.95, 0.991, -n.y);
                stripe.max(fracture * 0.27)
            } else if id == 16 || id == 25 {
                (n.z * 143. + 12. * a + 1.7 * c).sin().max(0.).powi(3) * rise(-0.12, 0.4, b)
            } else {
                scar
            };
            let colour = match id {
                15 => linear(0x8d4225),
                19 => linear(0x5697b6),
                _ => ice,
            };
            col = col.lerp(colour, (streak * 0.79) as f32);
            level = level * if id == 15 || id == 19 { 0.28 } else { 0.83 } - streak * 0.17;
        }
        23 => {
            let polar = rise(0.83, 0.99, n.y.abs());
            let lig = site + nav::east(site) * 0.073;
            let lake =
                polar * (1. - rise(-0.1, 0.13, h)).max(band(n.distance(lig) + 0.017 * c, 0.099));
            let dune = (n.z * 176. + a * 15. + b * 2.).cos() * band(n.y, 0.59);
            let sand =
                band(n.y + 0.19 * province + 0.052 * b, 0.45) * rise(-0.32, 0.21, a + 0.24 * c);
            col = col
                .lerp(linear(0x45240d), sand as f32)
                .lerp(linear(0x231c19), lake as f32)
                * (1. + 0.11 * dune as f32);
            level = level * 0.42 + 0.05 * dune - 0.21 * lake;
        }
        24 => {
            let light = rise(-0.19, 0.29, n.z + 0.34 * n.y.abs() + 0.16 * b);
            col = lo.lerp(hi, light as f32) * (0.91 + 0.18 * h as f32);
            level += 1.51 * band(n.y + 0.004 * f, 0.028) * rise(-0.6, 0.6, n.dot(site));
        }
        30 => {
            let cap = rise(0.25, 0.75, -n.y + 0.25 * b + 0.11 * f);
            col = col.lerp(ice, (0.79 * cap) as f32);
            let plume = rise(0.32, 0.57, detail(q * DVec3::new(112., 13., 34.)));
            col *= 1. - (0.76 * plume * cap) as f32;
        }
        _ => {}
    }
    if matches!(id, 11 | 15 | 16 | 21 | 25 | 26 | 28 | 38) {
        let x = n.dot(nav::east(site));
        let rift = band(x + 0.024 * b, 0.041) * band(chord, 0.59);
        level -= rift * 0.77;
        col *= 1. - 0.32 * rift as f32;
    }
    if (32..=39).contains(&id) {
        // Synchronous rotation scenario. Dark hemisphere and high latitudes
        // retain frost; the inner two TRAPPIST worlds remain bare rock.
        if !matches!(id, 33 | 34) {
            let threshold = match id {
                32 => -0.1,
                35 => -0.7,
                36 => -0.21,
                37 => 0.44,
                38 => 0.64,
                _ => 1.,
            };
            let frost = rise(
                -0.15,
                0.26,
                threshold - n.x + 0.25 * province + 0.14 * b + 0.15 * n.y.abs(),
            );
            col = col.lerp(ice, (frost * (0.81 + 0.16 * province + 0.11 * f)) as f32);
            if id == 37 {
                col = col.lerp(ice, (band(chord, 0.68) * (0.86 + 0.24 * b)) as f32);
            }
        }
    }
    let scale: f64 = match id {
        15 | 19 | 23 => 860.,
        32..=39 => 3600.,
        _ => 2200.,
    };
    let cap = (radius * 0.009).min(5800.);
    let height = cap * (level * (scale.min(cap * 0.61) / cap)).tanh();
    (
        height,
        (col * (1. + (0.124 * f + 0.098 * grain) as f32)).clamp(Vec3::splat(0.005), Vec3::ONE),
    )
}

pub(super) fn sample(id: usize, n: DVec3) -> Sample {
    let radius = BODIES[id].radius;
    let p = n * radius;
    let (height, tint) = orbital_sample(id, n);
    let x = texture(p / 137.);
    let y = texture(turn(p) / 23.);
    let z = texture(p / 3.6);
    let mut relief = 4.2 * x + 0.56 * y + 0.068 * z + 0.009 * detail(turn(p) / 0.44);
    let mut pigment = tint;
    if cratered(id) && radius > 100_000. {
        let craters = impact::field::<true>(p, n, true);
        relief += craters.level * 0.42;
        pigment *= 1. + (0.21 * craters.rays + 0.15 * craters.ejecta) as f32;
    }
    // Preserve a broad, rock-free touchdown bench at each surveyed site.
    // Blend to the local slope instead of cutting a flat disk into the DEM.
    let center = anchor(id);
    let dist = n.distance(center) * radius;
    let mut land = height + relief;
    if dist < 185. {
        let datum = orbital_sample(id, center).0;
        land = datum.lerp(land, rise(49., 185., dist));
    }
    Sample {
        land,
        tint: pigment,
        ice: 0.,
        sand: 0.,
        field: x as f32,
        grain: y as f32,
        fines: z as f32,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_new_globes_have_relief_and_join_at_the_date_line() {
        for body in 9..BODIES.len() {
            let mut low = f64::INFINITY;
            let mut high = f64::NEG_INFINITY;
            for lon in (-180..180).step_by(5) {
                let (z, c) = orbital_sample(body, nav::normal(14., f64::from(lon)));
                assert!(z.is_finite() && c.is_finite());
                low = low.min(z);
                high = high.max(z);
            }
            assert!(high - low > 1., "body {body}");
            let a = orbital_sample(body, nav::normal(14., -180.));
            let b = orbital_sample(body, nav::normal(14., 180.));
            assert!(
                (a.0 - b.0).abs() < 0.01 && a.1.distance(b.1) < 0.001,
                "body {body}"
            );
        }
    }
}
