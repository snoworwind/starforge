//! Deterministic sub-grid geology, in metres. The measured reference field
//! supplies both absolute elevation and a regional slope. Each landscape uses
//! distinct processes to bridge that footprint to the same walking surface.
//! Earth also has nested DEM grids at selected inland locations.
use super::*;
use map::Region;
mod earth;
mod impact;
mod map;
mod world;
pub(in crate::voyage) use earth::relief::local::install as install_surveys;

pub(super) struct Sample {
    pub land: f64,
    /// Exposed glacier ice and mobile sand on Earth. Both are measured
    /// from the relief fields, before resampling onto the render grid.
    pub ice: f32,
    pub sand: f32,
    tint: Vec3,
    field: f32,
    grain: f32,
    fines: f32,
}

impl Sample {
    // These two fields are used for pigment warp on other worlds.
    // On Earth they carry floodplain saturation and soil exposure.
    pub fn alluvium(&self) -> Vec2 {
        Vec2::new(self.field, self.grain)
    }

    pub fn pigment(self) -> ([f32; 4], Vec2) {
        // The fields that shape the exposed rock also deform its texture.
        // No further noise probes or camera-relative coordinates.
        let warp = Vec2::new(
            5.8 * self.field + 0.92 * self.grain + 0.11 * self.fines,
            1.1 * self.grain - 3.7 * self.field - 0.15 * self.fines,
        );
        let colour = self.tint * (0.97 + self.field * 0.21 + self.grain * 0.16 + self.fines * 0.17);
        (colour.extend(1.).to_array(), warp)
    }
}

fn rise(low: f64, high: f64, x: f64) -> f64 {
    ease(((x - low) / (high - low)).clamp(0., 1.))
}

// Orthonormal change of axes between scales. Avoid aligned contours and
// coherent projections of the lattice along the equator or prime meridian.
fn turn(v: DVec3) -> DVec3 {
    DVec3::splat((v.x + v.y + v.z) * (2. / 3.)) - DVec3::new(v.y, v.z, v.x)
}

// Split the nearest integer and signed remainder in each coordinate.
// These metre fields are bounded by ±20 million lattice units. In the
// middle of [2^52, 2^53), doubles are one unit apart and their low bits
// are exactly the signed cell index. This avoids three floor() calls and
// three saturating conversions at every scale on baseline desktop CPUs.
fn lattice(p: DVec3) -> (IVec3, DVec3) {
    const BIAS: DVec3 = DVec3::splat(6_755_399_441_055_744.);
    let shifted = p + BIAS;
    let cell = IVec3::new(
        shifted.x.to_bits() as i32,
        shifted.y.to_bits() as i32,
        shifted.z.to_bits() as i32,
    );
    (cell, p - (shifted - BIAS))
}

fn texture(p: DVec3) -> f64 {
    let (i, d) = lattice(p);
    let v = d + DVec3::splat(0.5);
    let s = v * v * (DVec3::splat(3.) - 2. * v);
    // Blend signed integer hashes before the single normalization.
    let sample = |o| f64::from(hash(i + o) as i32);
    let row = |o| sample(o).lerp(sample(o + IVec3::X), s.x);
    let slice = |o| row(o).lerp(row(o + IVec3::Y), s.y);
    slice(IVec3::ZERO).lerp(slice(IVec3::Z), s.z) * (1. / 2_147_483_648.)
}

// Tetrahedral gradient field for the broad geological structure. Compact
// support vanishes before the opposite face of a simplex. No axis-aligned
// terraces, even with the eye directly above the equator.
fn detail(p: DVec3) -> f64 {
    let (i, f) = lattice(p + DVec3::splat((p.x + p.y + p.z) / 3. - 0.5));
    let d = f + DVec3::splat(0.25 - (f.x + f.y + f.z) / 6.);
    let xy = i32::from(d.x >= d.y);
    let yz = i32::from(d.y >= d.z);
    let zx = i32::from(d.z > d.x);
    let a = IVec3::new(xy * (1 - zx), yz * (1 - xy), zx * (1 - yz));
    let b = IVec3::new(1 - zx * (1 - xy), 1 - xy * (1 - yz), 1 - yz * (1 - zx));
    let corner = |id: IVec3, delta: DVec3| {
        let weight = (0.5 - delta.length_squared()).max(0.);
        let seed = hash(i + id);
        let axis = |shift: u32| f64::from((seed >> shift) & 1023) * (2. / 1023.) - 1.;
        let gradient = DVec3::new(axis(0), axis(10), axis(20));
        weight * weight * weight * gradient.dot(delta)
    };
    (corner(IVec3::ZERO, d)
        + corner(a, d - a.as_dvec3() + DVec3::splat(1. / 6.))
        + corner(b, d - b.as_dvec3() + DVec3::splat(1. / 3.))
        + corner(IVec3::ONE, d - DVec3::splat(0.5)))
        * 29.
}

/// Cohorts of fragments follow a persistent local stratum. These
/// coefficients match the fields used for the metre-scale surface.
pub(super) fn outcrop(body: usize, p: DVec3) -> f32 {
    match body {
        0 | 3 => texture(p / 117.) as f32,
        4 => texture(turn(p) / 103.) as f32,
        1 => texture(turn(p) / 3040.) as f32,
        _ => noise(p / 88.) as f32,
    }
}

pub(super) fn sample(body: usize, n: DVec3) -> Sample {
    let region = if body == 2 {
        world::region(n)
    } else {
        map::region(body, n)
    };
    let p = n * BODIES[body].radius;
    match body {
        0 | 3 => airless(body, n, p, region),
        1 => venus(p, region),
        2 => earth::current(n, p, region),
        4 => mars(n, p, region),
        _ => unreachable!(),
    }
}

fn airless(body: usize, n: DVec3, p: DVec3, r: Region) -> Sample {
    let moon = body == 3;
    let rugged = rise(0.007, if moon { 0.103 } else { 0.056 }, r.grade);
    let q = turn(p);
    let hummock = texture(q / 702.);
    let field = texture(p / 117.);
    let grain = texture(q / 9.7);
    let fines = texture(turn(q) / 1.65);
    let craters = impact::field(p, n, moon);
    let fresh = craters.ejecta.clamp(-0.37, 1.25);
    let (broad, strength, tint) = if moon {
        // Smooth, dark basalt mostly flooded near-side lows. A low floor
        // inside a rugged highland crater need not be a mare.
        let plain = rise(-450., -2150., r.h) * rise(-0.33, 0.56, n.x) * (1. - rugged);
        let highland = Vec3::new(0.97, 0.95, 0.91);
        let basalt = Vec3::new(0.52, 0.55, 0.61);
        let tint = highland.lerp(basalt, plain as f32)
            * (1. + 0.58 * fresh as f32 + 0.09 * hummock as f32);
        let mass = texture((p + DVec3::new(215., -310., 103.) * hummock) / 3170.);
        let floor = (0.68 + 0.73 * rugged - 0.34 * plain) * (189. * mass + 83. * hummock);
        (floor, 0.79 + 0.21 * rugged, tint)
    } else {
        // Mercury's compression scarps have a short, steep thrust face and
        // a long back slope. Small impacts overprint those older structures.
        let axis = p + DVec3::new(236., -389., 163.) * hummock;
        let fault = detail(axis / 9320.);
        let thrust = rise(-0.159, 0.126, fault) * (1. - rise(0.08, 0.65, fault));
        let floor = 201. * (thrust - 0.31) + 123. * fault + 92. * hummock;
        let cover = rise(-0.37, 0.42, fault + 0.17 * hummock);
        let tint = Vec3::new(0.45, 0.44, 0.46).lerp(Vec3::new(0.75, 0.67, 0.59), cover as f32)
            * (1. + 0.29 * fresh as f32 + 0.09 * thrust as f32);
        ((0.68 + 0.61 * rugged) * floor, 0.62 + 0.24 * rugged, tint)
    };

    let cover = (8.1 * field + 0.63 * grain + 0.094 * fines) * (0.74 + 0.41 * rugged);
    Sample {
        land: r.h + broad + strength * craters.level + cover,
        ice: 0.,
        sand: 0.,
        tint,
        field: field as f32,
        grain: grain as f32,
        fines: fines as f32,
    }
}

fn venus(p: DVec3, r: Region) -> Sample {
    let q = turn(p);
    let bend = texture(q / 3040.);
    let disturbance = detail(p / 1470.);
    // Two oblique systems of shortening and extension cross in the
    // elevated tesserae. The same faults emerge as subdued wrinkle ridges
    // through the more recently resurfaced volcanic lowlands.
    let high = rise(140., 2850., r.h + 620. * bend);
    let deformation = high.max(rise(0.005, 0.032, r.grade));
    let warp = 760. * bend + 104. * disturbance;
    let folded = p + DVec3::new(0.64, -0.38, 0.82) * warp;
    let cross = q + DVec3::new(-0.73, 0.5, 0.25) * warp;
    let anticline = texture(folded * DVec3::new(1. / 1280., 1. / 7160., 1. / 5350.));
    let graben = texture(cross * DVec3::new(1. / 2350., 1. / 3040., 1. / 411.));
    let ridge = 1. - rise(0., 0.39, anticline.abs());
    let rift = 1. - rise(0., 0.28, graben.abs());
    let structure = 185. * (ridge - 0.39) - 42. * (rift - 0.28) + 64. * disturbance;
    let flow = texture(folded / 1930.);
    let tongue = rise(-0.14, 0.04, flow);
    let basalt = flow * 74. + (tongue - 0.5) * 44.;
    let field = texture(cross * DVec3::new(1. / 152., 1. / 76., 1. / 205.));
    let grain = texture(turn(cross) / 12.);
    let seams = field + 0.063 * grain;
    let fines = texture(q / 1.73);
    let crust = (0.31 - (seams * seams + 0.0025).sqrt()) * 9. + grain * 0.84 + 0.11 * fines;
    let land = r.h
        + basalt * (1. - 0.7 * deformation)
        + (0.21 + 0.83 * deformation) * structure
        + (0.52 + ridge * 0.46 + 0.53 * deformation) * crust;
    let dust = (0.43 + 0.23 * tongue + 0.28 * rift - 0.36 * deformation * ridge).clamp(0., 1.);
    let tint = Vec3::new(0.49, 0.31, 0.19).lerp(Vec3::new(1.03, 0.67, 0.32), dust as f32);
    Sample {
        land,
        ice: 0.,
        sand: 0.,
        tint,
        field: field as f32,
        grain: grain as f32,
        fines: fines as f32,
    }
}

// Dune crests are continuous across a period, with a longer stoss slope
// than slip face. Bend the wave with the same wind field at both scales.
fn drift(phase: f64) -> f64 {
    let t = phase - phase.floor();
    ease((t / 0.69).min((1. - t) / 0.31)) - 0.5
}

fn mars(n: DVec3, p: DVec3, r: Region) -> Sample {
    let q = turn(p);
    let warp = texture(p / 870.);
    let sill = detail((q + DVec3::new(580., -270., 237.) * warp) / 9190.);
    let mesa = rise(-0.155, 0.138, sill);
    let wall = 4. * mesa * (1. - mesa);
    let grade = rise(0.006, 0.058, r.grade);
    let shield = rise(7100., 16500., r.h);
    let exposure = (0.47 + grade * 0.67) * (1. - 0.48 * shield);
    let stratum = (mesa - 0.5) * 222. + 118. * sill + 61. * warp;
    let field = texture(q / 103.);
    let grain = texture(turn(q) / 8.3);
    let fines = texture(q / 1.35);
    let wind = p.dot(DVec3::new(0.49, -0.23, 0.841));
    let dune = drift(wind / 74. + 0.59 * field + 0.44 * warp);
    let ripple = drift(wind / 7.3 + 1.38 * field + 0.22 * grain);
    let dust = rise(-0.47, 0.24, -warp + 0.21 * field - 0.19 * sill)
        * (1. - 0.79 * wall)
        * (1. - 0.73 * shield);
    // Erosion cuts along a plateau edge. Valley floors retain mobile sand,
    // exposed cliffs and high volcanic slopes show more resistant ledges.
    let flutes = texture(p * DVec3::new(1. / 205., 1. / 630., 1. / 514.));
    let scar = detail((q + DVec3::new(177., 91., -73.) * warp) / 1710.) + 0.17 * field;
    let block = rise(-0.22, 0.12, scar);
    let terrace = rise(0.23, 0.44, scar);
    let cap = 42. * (block - 0.55) + 16. * (terrace - 0.24);
    let seam = flutes + 0.14 * field + 0.041 * grain;
    let ledge = (0.29 - (seam * seam + 0.0025).sqrt()) * (43. + 43. * wall);
    // Low, parallel yardangs survive on windswept surfaces. Keep their
    // mobile sand cover in the lee, with only the crest exposed.
    let grooves = texture(turn(q) * DVec3::new(1. / 28., 1. / 151., 1. / 103.));
    let crest = 1. - rise(0., 0.42, (grooves + 0.21 * field).abs());
    let windward = (crest - 0.36) * (1. - dust) * (1. - 0.62 * shield);
    let rubble = 7.4 * field + 0.64 * grain + 0.085 * fines;
    let land = r.h
        + exposure * (stratum + ledge)
        + cap * (1.06 - dust * 0.59)
        + (1. - 0.51 * dust) * rubble
        + dust * (6.4 * dune + 0.50 * ripple)
        + 3.8 * windward;
    let tint = Vec3::new(0.83, 0.34, 0.21).lerp(
        Vec3::new(1.36, 0.67, 0.37),
        ((0.36 + 0.51 * dust - 0.31 * wall + 0.13 * block - 0.24 * windward + dust * dune * 0.18)
            .clamp(0., 1.)) as f32,
    );
    let ice = n.y.abs() + 0.0014 * sill + 0.00062 * field;
    let frost = if n.y > 0. {
        rise(0.983, 0.996, ice)
    } else {
        rise(0.994, 0.999, ice)
    };
    let tint = tint.lerp(Vec3::new(1.54, 1.75, 2.1), frost as f32);
    Sample {
        land,
        ice: 0.,
        sand: 0.,
        tint,
        field: field as f32,
        grain: grain as f32,
        fines: fines as f32,
    }
}

/// Signed Earth elevation used by the preceding checkpoint revision.
pub(super) fn earth_03(n: DVec3) -> f64 {
    earth::sample::<true>(n, n * BODIES[2].radius, map::region(2, n)).land
}

pub(super) const SAND_DRIFT: DVec3 = DVec3::new(-0.27, 0.65, 0.71);

pub(super) fn snow_cover(height: f64, line: f64) -> f32 {
    ease(((height - line + 630.) / 980.).clamp(0., 1.)) as f32
}

/// Effective snow line in the elevation model. Narrow, wet ranges
/// lose most summit height in the quarter-degree DEM. Lower the
/// threshold along their axes, feathering it out into the valleys.
pub(super) fn snowline(abs_y: f64, lat: f64, lon: f64) -> f64 {
    let line = 4440. - 4580. * abs_y.powi(4);
    let regional = if (42. ..51.).contains(&lat) && (3. ..18.).contains(&lon) {
        let spine = 46.4 + 0.13 * (lon - 9.);
        let ridge = rise(2.35, 0.52, (lat - spine).abs()) * rise(6., 3.2, (lon - 9.5).abs());
        line - 885. * ridge
    } else if (-49. ..-39.).contains(&lat) && (165. ..175.).contains(&lon) {
        let spine = -43.84 + 0.68 * (lon - 170.);
        let ridge = rise(1.58, 0.42, (lat - spine).abs()) * rise(3.7, 1.65, (lon - 170.).abs());
        line - 2070. * ridge
    } else {
        line
    };
    earth::relief::snowline(lat, lon, regional)
}

#[cfg(test)]
mod tests;
