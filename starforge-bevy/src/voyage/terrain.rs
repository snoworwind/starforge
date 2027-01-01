//! Five measured global elevation fields, plus synthetic metre-scale relief.
//! A nested, indexed lattice evaluates fixed directions on each sphere.
//! The camera chooses resolution without translating the terrain samples.
mod approach;
mod apron;
pub(super) use approach::{Guard, TRANSFER_CLEARANCE, go_around_blocked, transfer_blocked};
#[cfg(test)]
pub(super) use approach::{check_lift_vertex, check_vertex};
mod coast;
mod footpath;
pub(super) use footpath::Footpath;
mod geology;
pub(super) use geology::install_surveys;
pub(super) use geology::orbital_sample;
mod grid;
pub(super) mod legacy;
mod samples;
use grid::{Chart, contact};
mod ocean;
mod parking;
pub(super) use parking::Pads;
mod rocks;
mod sole;
use sole::tread_points;
mod vegetation;
use super::*;
use bevy::{
    asset::RenderAssetUsages,
    image::ImageAddressMode,
    mesh::{Indices, PrimitiveTopology},
    tasks::{AsyncComputeTaskPool, Task, futures::check_ready},
};
use std::f64::consts::TAU;

const DEM: [&[u8; 1440 * 720 * 2]; 5] = [
    include_bytes!("dem/mercury.bin"),
    include_bytes!("dem/venus.bin"),
    include_bytes!("dem/earth.bin"),
    include_bytes!("dem/moon.bin"),
    include_bytes!("dem/mars.bin"),
];
pub(super) fn elevation(body: usize, n: DVec3) -> f64 {
    if body >= DEM.len() {
        return height(body, n);
    }
    let (lat, lon) = lat_lon(n);
    let x = lon * 4. + 719.5;
    let y = 359.5 - lat * 4.;
    let grid = |x: i32, y: i32| {
        let idx = 2 * (x.rem_euclid(1440) + 1440 * y.clamp(0, 719)) as usize;
        let data = DEM[body];
        i16::from_le_bytes([data[idx], data[idx + 1]]) as f64
    };
    let row = |y| {
        let i = x.floor() as i32;
        grid(i, y).lerp(grid(i + 1, y), x - x.floor())
    };
    let v = row(y.floor() as i32).lerp(row(y.floor() as i32 + 1), y - y.floor());
    // At the poles all meridians meet, including the half pixel past
    // the final measured sample centre.
    if !(0.0..=719.0).contains(&y) {
        let pole = if y < 0. { 0 } else { 719 };
        return grid(0, pole).lerp(v, (1. - (y - pole as f64).abs() * 2.).max(0.));
    }
    v
}

pub(super) fn scramble(mut i: u32) -> u32 {
    i = (i ^ (i >> 16)).wrapping_mul(0x7feb352d);
    i = (i ^ (i >> 15)).wrapping_mul(0x846ca68b);
    i ^ (i >> 16)
}
fn hash(i: IVec3) -> u32 {
    scramble(
        (i.x as u32).wrapping_mul(0x32bd3663)
            ^ (i.y as u32).wrapping_mul(0x70eeca35)
            ^ (i.z as u32).wrapping_mul(0x9e3779b9),
    )
}
fn noise(p: DVec3) -> f64 {
    let i = p.floor().as_ivec3();
    let v = p - p.floor();
    let s = v * v * (DVec3::splat(3.) - 2. * v);
    let sample = |o| hash(i + o) as f64 * (2. / u32::MAX as f64) - 1.;
    let row = |o| sample(o).lerp(sample(o + IVec3::X), s.x);
    let slice = |o| row(o).lerp(row(o + IVec3::Y), s.y);
    slice(IVec3::ZERO).lerp(slice(IVec3::Z), s.z)
}
fn surface(body: usize, n: DVec3) -> (f64, f64) {
    let land = match body {
        0 | 3 => geology::airless_height(body, n),
        4 => geology::mars_height(n),
        _ => geology::sample(body, n).land,
    };
    (if body == 2 { land.max(0.) } else { land }, land)
}

fn survey(body: usize, n: DVec3) -> (f64, [f32; 4], Vec2) {
    let sample = geology::sample(body, n);
    let land = sample.land;
    let (color, warp) = if body == 2 {
        let (mut color, _) = pigment(body, n, land);
        // Keep a signed material weight in the otherwise unused channel
        // until the edge morph has been resolved.
        color[3] = sample.sand.clamp(0., 1.) - sample.ice.clamp(0., 1.);
        (color, sample.alluvium())
    } else {
        sample.pigment()
    };
    (land, color, warp)
}

pub(super) fn height(body: usize, n: DVec3) -> f64 {
    if !nav::landable(body) {
        0.
    } else {
        surface(body, n).0
    }
}

/// One geology query supplies the physical horizon and the colour of
/// diffuse light reflected onto the ship. Never use a render patch here:
/// a camera turn or a late mesh replacement must not change the lighting.
pub(super) struct GroundLight {
    pub height: f64,
    pub albedo: Vec3,
    pub water: f32,
}

pub(super) fn ground_light(p: Position) -> GroundLight {
    let sample = geology::sample(p.body, p.up);
    let height = sample.land;
    if p.body != 2 {
        // The geology tint is a multiplier on the local rock atlas.
        let multiplier = Vec4::from_array(sample.pigment().0).truncate();
        let scale = match p.body {
            0 => Vec3::new(0.27, 0.255, 0.24),
            1 => Vec3::new(0.78, 0.70, 0.48),
            3 => Vec3::new(0.19, 0.188, 0.18),
            4 => Vec3::new(0.446, 0.344, 0.219),
            9.. => Vec3::ONE,
            _ => unreachable!(),
        };
        let mut albedo = multiplier * scale;
        if p.body == 4 {
            // Match the surface shader even on dark, dust-covered ice.
            let frost = geology::frost_cover(multiplier);
            albedo = albedo.lerp(Vec3::new(0.71, 0.76, 0.81), frost);
        }
        return GroundLight {
            height,
            albedo: albedo.clamp(Vec3::splat(0.01), Vec3::splat(0.94)),
            water: 0.,
        };
    }
    let flood = sample.alluvium().x;
    let sea = height <= 0.;
    if sea || flood > 1.26 {
        return GroundLight {
            height: height.max(0.),
            albedo: if sea {
                Vec3::new(0.022, 0.12, 0.24)
            } else {
                Vec3::new(0.053, 0.103, 0.086)
            },
            water: 1.,
        };
    }
    let world = p.up * p.radius();
    let (lat, lon) = lat_lon(p.up);
    let climate = vegetation::Climate::at(lat, lon);
    let dry = climate.aridity(world, height as f32);
    let forest = climate.canopy(world, height as f32, dry);
    let snow = geology::snow_cover(height, geology::snowline(p.up.y.abs(), lat, lon));
    let ice = sample.ice.clamp(0., 1.);
    let pack = snow.max((2.1 * ice).min(1.));
    let bare = Vec4::from_array(pigment(2, p.up, height).0).truncate();
    let grass = ((height as f32 - 3.) / 9.).clamp(0., 1.)
        * (1. - ((height as f32 - 1250.) / 950.).clamp(0., 1.));
    let soil = bare * Vec3::ONE.lerp(climate.ground_tint(world, height as f32, dry), grass);
    let albedo = soil
        .lerp(Vec3::new(0.041, 0.094, 0.034), forest.clamp(0., 1.))
        .lerp(Vec3::new(0.49, 0.333, 0.181), sample.sand.clamp(0., 1.))
        .lerp(Vec3::new(0.088, 0.083, 0.058), flood.clamp(0., 1.))
        .lerp(Vec3::new(0.80, 0.87, 0.94), pack)
        .lerp(Vec3::new(0.36, 0.64, 0.77), ice);
    GroundLight {
        height,
        albedo: albedo.clamp(Vec3::splat(0.01), Vec3::splat(0.94)),
        water: 0.,
    }
}

/// The nearby terrain defines the skyline at touchdown. Treating the
/// mountain below the ship as a planet-wide shell from orbit would bury
/// a visible Sun. Return the same effective radius to lights and probes.
pub(super) fn horizon_radius(p: Position, floor: f64) -> f64 {
    let blend = ease(((p.altitude - floor - 800.) / 31_200.).clamp(0., 1.));
    p.radius() + floor * (1. - blend)
}

pub(super) fn is_water(p: Position) -> bool {
    if p.body != 2 {
        return false;
    }
    let post = geology::sample(2, p.up);
    post.land <= 0. || post.alluvium().x > 1.26
}

// Six shoe centres in the ship's local frame. Keep in step with landing_gear()
// in tools/voyage_ships.py, including the outboard offset of each strut.
const FEET: [Vec2; 6] = [
    Vec2::new(-4.849, -21.975),
    Vec2::new(4.849, -21.975),
    Vec2::new(-7.138, -2.388),
    Vec2::new(7.138, -2.388),
    Vec2::new(-10.842, 20.988),
    Vec2::new(10.842, 20.988),
];

const MAX_TILT: f32 = 0.32; // 17.7 degrees
pub(super) const MAX_STROKE: f32 = 2.85;

// Keep the last half metre vertical and fully deployed. This interval
// has no lateral scrub: every support point goes straight to its seat.
const SETTLE: f32 = ships::GROUND_CLEARANCE + 0.5;
pub(super) fn tilt_weight(clearance: f32) -> f32 {
    let t = ((26. - clearance) / (26. - SETTLE)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

// Least squares plane through the six actual shoe locations. Each pair
// is symmetric about the keel, so the two slope terms are independent.
fn grade(levels: [f32; 6]) -> Vec2 {
    let mean_z = FEET.iter().map(|q| q.y).sum::<f32>() / 6.;
    let mut moment = Vec2::ZERO;
    let mut inertia = Vec2::ZERO;
    for (foot, level) in FEET.into_iter().zip(levels) {
        let q = foot - Vec2::Y * mean_z;
        moment += q * level;
        inertia += q * q;
    }
    moment / inertia
}

#[derive(Clone, Copy)]
struct Support {
    lift: Option<f32>,
    exit_safe: bool,
    slope: Vec2,
    tilt: Quat,
    stroke: [f32; 6],
    loads: [f32; 6],
    submerged: bool,
    seated: bool,
    spreader_clear: bool,
}

const CONTACT_TOLERANCE: f32 = 0.00005;

// Move along the tilted strut. Start with the tangent-plane projection,
// then estimate the actual local derivative from two measurements. A
// shallow crossing can converge too slowly with projection alone. If an
// iteration crosses a lip, bisect the bracket and verify the residual:
// a sign change by itself does not imply any real contact.
fn seat_shoe(up: f32, mut gap: impl FnMut(f32) -> f32) -> (f32, bool) {
    let mut shift = 0.;
    let mut residual = gap(shift);
    let mut scale = up;
    for _ in 0..8 {
        if residual.abs() <= CONTACT_TOLERANCE {
            return (shift, true);
        }
        let next = shift + residual * scale;
        if !next.is_finite() {
            return (shift, false);
        }
        let other = gap(next);
        if other.abs() <= CONTACT_TOLERANCE {
            return (next, true);
        }
        if residual.is_sign_positive() != other.is_sign_positive() {
            let (mut low, mut high) = if residual > 0. {
                (shift, next)
            } else {
                (next, shift)
            };
            for _ in 0..20 {
                let mid = (low + high) * 0.5;
                let error = gap(mid);
                if error.abs() <= CONTACT_TOLERANCE {
                    return (mid, true);
                }
                if error > 0. {
                    low = mid;
                } else {
                    high = mid;
                }
            }
            return (high, false);
        }
        let inverse = (next - shift) / (residual - other);
        scale = if inverse.is_finite() && inverse > 0. {
            inverse.min(8.)
        } else {
            up
        };
        shift = next;
        residual = other;
    }
    (shift, false)
}

// Equal-stiffness hydraulic jacks with gravity through the model origin.
// Minimise squared jack loads subject to total vertical force and both
// overturning moments. A negative reaction would require a hold-down
// bolt, so that landing cannot be treated as a six-point support.
fn reactions(points: [Vec2; 6]) -> Option<[f32; 6]> {
    let mean = points.into_iter().sum::<Vec2>() / 6.;
    let local = points.map(|q| q - mean);
    let mut gram = Mat2::ZERO;
    for q in local {
        gram += Mat2::from_cols(q * q.x, q * q.y);
    }
    if gram.determinant() <= 1e-6 {
        return None;
    }
    let correction = gram.inverse() * -mean;
    let loads = local.map(|q| 1. / 6. + q.dot(correction));
    loads
        .iter()
        .all(|&f| f.is_finite() && f > 0.)
        .then_some(loads)
}

pub(super) fn support_loads(p: Position) -> [f32; 6] {
    support_at(p).loads
}

/// Index in FEET order and signed travel left on the limiting jack, in
/// metres. Report the measured demand before clamping the render mesh.
/// An unresolved contact has no meaningful reserve.
pub(super) fn support_limit(p: Position) -> Option<(usize, f32)> {
    if !crate::voyage::nav::landable(p.body) {
        return None;
    }
    support_at(p).limit()
}

impl Support {
    fn limit(self) -> Option<(usize, f32)> {
        if !self.seated {
            return None;
        }
        self.stroke
            .into_iter()
            .enumerate()
            .map(|(i, offset)| (i, MAX_STROKE - offset.abs()))
            .min_by(|a, b| a.1.total_cmp(&b.1))
    }
}

fn survey_feet(p: Position) -> Support {
    let radius = p.radius();
    let floor = height(p.body, p.up);
    let center = p.up * (radius + floor + f64::from(ships::GROUND_CLEARANCE));
    let yaw = Quat::from_rotation_y(p.yaw);
    let frame = p.frame();
    fit_feet(|local, wet| {
        let at = center + frame * (yaw * local).as_dvec3();
        let n = at.normalize();
        let sample = geology::sample(p.body, n);
        if let Some(wet) = wet
            && p.body == 2
            && (sample.land <= 0. || sample.alluvium().x > 1.26)
        {
            *wet = true;
        }
        (sample.land - (at.length() - radius)) as f32
    })
}

// Keep the established deck orientation and datum, including when reading
// old checkpoints. Fit the machinery against the displaced footprints.
fn fit_feet(probe: impl Fn(Vec3, Option<&mut bool>) -> f32) -> Support {
    let mut submerged = false;
    let shoes = FEET.map(|q| Vec3::new(q.x, -ships::GROUND_CLEARANCE, q.y));
    let slope = grade(shoes.map(|foot| probe(foot, None)));
    let bounded = slope.clamp_length_max(MAX_TILT);
    let normal = Vec3::new(-bounded.x, 1., -bounded.y).normalize();
    let tilt = Quat::from_rotation_arc(Vec3::Y, normal);
    // Tilting swings each shoe laterally. Re-sample at the new footprint
    // and iterate along the local strut, not the planet's vertical axis.
    let mut seated = true;
    let mut spreader_clear = true;
    let mut supports = [Vec2::ZERO; 6];
    let stroke = std::array::from_fn(|index| {
        let foot = shoes[index];
        let at = |shift: f32| tilt * (foot + Vec3::Y * shift);
        // Iterations typically retain the same contact feature. Refine
        // that feature first, then verify the whole sole and switch to
        // a higher one if the tilted strut shifted laterally.
        let mut shift = 0.;
        let mut converged = false;
        let mut refine = false;
        for _ in 0..7 {
            let center = at(shift);
            let mut peak = f32::NEG_INFINITY;
            let mut feature = Vec3::ZERO;
            let mut wet = false;
            for q in tread_points() {
                let delta = tilt * q;
                let error = probe(center + delta, Some(&mut wet));
                if error > peak {
                    peak = error;
                    feature = delta;
                }
            }
            if refine || peak.abs() <= CONTACT_TOLERANCE {
                refine = true;
                let contact = sole::measure(
                    |q| probe(center + tilt * q, Some(&mut wet)),
                    CONTACT_TOLERANCE,
                );
                if contact.height > peak {
                    peak = contact.height;
                    feature = tilt * contact.feature;
                }
                if peak.abs() <= CONTACT_TOLERANCE {
                    supports[index] = (center + tilt * contact.centroid).xz();
                    spreader_clear &= sole::spreader_clear(|q| probe(center + tilt * q, None));
                    submerged |= wet;
                    converged = true;
                    break;
                }
            }
            let (correction, ok) = seat_shoe(normal.y, |s| probe(at(shift + s) + feature, None));
            shift += correction;
            if !ok || shift.abs() > MAX_STROKE + 1. {
                break;
            }
        }
        seated &= converged;
        shift
    });
    // An unseated leg has no pressure centroid. Never feed the placeholder
    // at the origin to the load solver or animate a fictitious reaction.
    let loads = if seated && spreader_clear && stroke.iter().all(|d| d.abs() <= MAX_STROKE) {
        reactions(supports).unwrap_or([0.; 6])
    } else {
        [0.; 6]
    };
    let lift = apron::fit(tilt, |at| probe(at, None));
    let exit_safe =
        lift.is_some_and(|d| apron::exit_safe(tilt, d, |at| probe(at, Some(&mut submerged))));
    Support {
        lift,
        exit_safe,
        loads,
        slope,
        tilt,
        stroke,
        submerged,
        seated,
        spreader_clear,
    }
}

fn support_at(p: Position) -> Support {
    if !crate::voyage::nav::landable(p.body) {
        return Support {
            lift: Some(0.),
            exit_safe: true,
            slope: Vec2::ZERO,
            tilt: Quat::IDENTITY,
            stroke: [0.; 6],
            loads: [0.; 6],
            submerged: false,
            seated: true,
            spreader_clear: true,
        };
    }
    // Share the completed support fit with rendering, boarding and
    // instrument systems. A worker must never hold the map lock while
    // sampling the geology or another ship would stall behind it.
    static RECENT: std::sync::Mutex<[Option<(Position, Support)>; 32]> =
        std::sync::Mutex::new([None; 32]);
    let lock = || RECENT.lock().unwrap_or_else(|e| e.into_inner());
    let lookup = |slots: &mut [Option<(Position, Support)>]| {
        for i in 0..slots.len() {
            let Some((old, fit)) = slots[i] else { break };
            if old.body == p.body && old.up == p.up && old.east == p.east && old.yaw == p.yaw {
                slots[..=i].rotate_right(1);
                return Some(fit);
            }
        }
        None
    };
    if let Some(fit) = lookup(&mut lock()[..]) {
        return fit;
    }
    let fit = survey_feet(p);
    let mut recent = lock();
    if let Some(shared) = lookup(&mut recent[..]) {
        return shared;
    }
    recent.rotate_right(1);
    recent[0] = Some((p, fit));
    fit
}

pub(super) fn stance(p: Position) -> Quat {
    support_at(p).tilt
}

pub(super) fn lift_shift(p: Position) -> f32 {
    support_at(p).lift.unwrap_or_default()
}

pub(super) fn footing(p: Position) -> [f32; 6] {
    support_at(p).stroke
}

pub(super) fn approach_hazard(p: Position, variant: usize) -> Option<&'static str> {
    landing_from(p, variant, 0.)
}

pub(super) fn landing_from(p: Position, variant: usize, bank: f32) -> Option<&'static str> {
    landing_hazard(p).or_else(|| approach::obstruction(p, variant, bank))
}

pub(super) fn landing_hazard(p: Position) -> Option<&'static str> {
    support_hazard(p).or_else(|| tree_hazard(p))
}

// A diversion may inspect hundreds of forested candidates. Reject
// obvious trunks before fitting seven supports, while retaining the
// pilot's more specific warnings on a directly requested approach.
pub(super) fn diversion_clear(p: Position, variant: usize) -> bool {
    !is_water(p)
        && tree_hazard(p).is_none()
        && support_hazard(p).is_none()
        && approach::obstruction(p, variant, 0.).is_none()
}

fn support_hazard(p: Position) -> Option<&'static str> {
    let fit = support_at(p);
    if fit.submerged {
        return Some("支脚或舷梯出口涉水，请向陆地移动");
    }
    if fit.slope.length() > MAX_TILT {
        return Some("坡面过陡，请选择坡度小于 18° 的落点");
    }
    if !fit.seated {
        return Some("支脚未能稳定接地，请避开陡坎");
    }
    if fit.stroke.iter().any(|d| d.abs() > MAX_STROKE) {
        return Some("地面起伏超出支脚行程，请避开沟壑和突起");
    }
    if !fit.spreader_clear {
        return Some("支脚承压板会碰到地面，请避开陡坎");
    }
    if fit.lift.is_none() {
        return Some("舷梯升降台超出行程，请避开台阶和沟壑");
    }
    if !fit.exit_safe {
        return Some("舷梯出口落差过大，请转动船头或移动落点");
    }
    if fit.loads.contains(&0.) {
        return Some("支脚载荷失衡，请选择更稳定的着陆面");
    }
    None
}

fn tree_hazard(p: Position) -> Option<&'static str> {
    if p.body == 2 && vegetation::obstructed(p) {
        return Some("着陆区有树木，请移向天然林间空地");
    }
    None
}

/// Stationary reference for streaming and visitor separation. A parked
/// vessel never changes the local terrain or the collision surface.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Landing {
    center: DVec3,
    level: f64,
    radius: f64,
}
impl Landing {
    pub fn at(p: Position) -> Self {
        Self {
            center: p.up,
            level: height(p.body, p.up),
            radius: p.radius(),
        }
    }
    pub(super) fn distance(self, n: DVec3) -> f64 {
        self.center.distance(n) * self.radius
    }
}
// Retain the original separation when reading old landing aprons.
fn bed(body: usize, land: f64) -> f64 {
    if body == 2 && land < 0. {
        land.min(-0.2)
    } else {
        land
    }
}
// Keep submerged triangles off the water plane without turning the
// intertidal zone into a 20 cm cliff aligned with the grid.
// At fixed chart pitch (level 9 = 256 m), increase the gap only on
// outer rings to preserve separation after the conversion to f32.
// Cache rings are keyed by this level, independent of the altitude band.
fn render_bed(body: usize, land: f64, level: usize) -> f64 {
    if body == 2 && land < 0. {
        let scale = 1_u32 << level.saturating_sub(9).min(6);
        land.min(-(0.005 * f64::from(scale)).min(0.2))
    } else {
        land
    }
}

pub(super) fn local_height(body: usize, n: DVec3, _site: Option<Landing>) -> f64 {
    height(body, n)
}

// Use the sample's own latitude, not the chart centre. The same patch
// can span both warm coves and polar terrain on the outer rings.
fn coastal_weight(up_y: f64, land: f64) -> f32 {
    (ease(((196. - land) / 82.).clamp(0., 1.)) * ease(((0.94 - up_y.abs()) / 0.04).clamp(0., 1.)))
        as f32
}

fn pigment(body: usize, n: DVec3, land: f64) -> ([f32; 4], Vec2) {
    if body != 2 {
        return geology::sample(body, n).pigment();
    }
    if land < -0.1 {
        return ([0.014, 0.089, 0.18, 1.], Vec2::ZERO);
    }
    let p = n * BODIES[body].radius;
    let field = noise(p / 94.) as f32;
    let grain = noise(p / 8.6) as f32;
    let variation = 0.97 + field * 0.23 + grain * 0.14;
    let coast = coastal_weight(n.y, land);
    // This is the underlying soil, visible through gaps in snow and on
    // wind-scoured summits. The shader deposits snow on top only once.
    let stone = Vec3::new(0.326, 0.288, 0.255);
    let upland =
        Vec3::new(0.105, 0.24, 0.065).lerp(stone, ((land - 1340.) / 1790.).clamp(0., 1.) as f32);
    let rgb = if coast > 0. {
        upland.lerp(coast::pigment(p, land), coast)
    } else {
        upland
    };
    ((rgb * variation).extend(1.).to_array(), Vec2::ZERO)
}

#[derive(Default)]
struct Batch {
    layers: Vec<grid::Layer>,
    ecology: Vec<[f32; 2]>,
    phase: Vec2,
    positions: Vec<[f32; 3]>,
    colors: Vec<[f32; 4]>,
    uv: Vec<[f32; 2]>,
    idx: Vec<u32>,
}
impl Batch {
    fn vertex(&mut self, p: Vec3, color: [f32; 4], uv: Vec2) {
        self.positions.push(p.to_array());
        self.colors.push(color);
        self.uv.push(uv.to_array());
    }
    fn finish(self) -> Mesh {
        self.with_normals(None)
    }

    fn with_normals(self, normals: Option<Vec<[f32; 3]>>) -> Mesh {
        // Compact mesh indices on the terrain worker before the upload.
        // Dense tree and debris batches can outgrow a 16-bit vertex range.
        let indices = if self.positions.len() <= usize::from(u16::MAX) {
            Indices::U16(self.idx.into_iter().map(|i| i as u16).collect())
        } else {
            Indices::U32(self.idx)
        };
        let mut mesh = Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::RENDER_WORLD,
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, self.positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, self.uv)
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, self.colors)
        .with_inserted_indices(indices);
        if let Some(normals) = normals {
            mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
        } else {
            mesh.compute_area_weighted_normals();
        }
        // All surface vertices use a common east/south UV basis.
        let tangents = mesh
            .attribute(Mesh::ATTRIBUTE_NORMAL)
            .unwrap()
            .as_float3()
            .unwrap()
            .iter()
            .map(|n| {
                let n = Vec3::from_array(*n);
                (Vec3::X - n * n.x)
                    .try_normalize()
                    .unwrap_or(Vec3::Z)
                    .extend(-1.)
                    .to_array()
            })
            .collect::<Vec<_>>();
        mesh.insert_attribute(Mesh::ATTRIBUTE_TANGENT, tangents);
        mesh
    }
}
/// Return a radial position on the sphere, s metres along the given azimuth.
#[cfg(test)]
fn arc(frame: DMat3, radius: f64, s: f64, theta: f64) -> DVec3 {
    let (a, b) = (s / radius).sin_cos();
    let (sin, cos) = theta.sin_cos();
    frame * DVec3::new(cos * a, b, -sin * a)
}

/// Only send sea triangles to the GPU. Mixed cells use the same three
/// spherical samples as the seabed so the depth test cuts a continuous shoreline.
fn water_mesh(ground: &Batch, p: Position, levels: &[f64]) -> Option<Mesh> {
    if !levels.iter().any(|h| *h < 0.) {
        return None;
    }
    let radius = p.radius();
    let centre = DVec3::NEG_Y * radius;
    let mut sea = ocean::Surf::default();
    let mut map = vec![u32::MAX; levels.len()];
    for tri in ground.idx.as_chunks::<3>().0 {
        if tri.iter().all(|&i| levels[i as usize] >= 0.) {
            continue;
        }
        let indices = tri.map(|i| {
            let i = i as usize;
            if map[i] == u32::MAX {
                let r = Vec3::from_array(ground.positions[i]).as_dvec3() - centre;
                let pos = (centre + r.normalize() * radius).as_vec3();
                let chart = Vec2::from_array(ground.uv[i]) - ground.phase;
                map[i] = sea.chart_vertex(pos, -levels[i] as f32, chart);
            }
            map[i]
        });
        sea.triangle(indices);
    }
    Some(sea.finish(p, ground.phase))
}

struct TerrainMeshes {
    ground: Mesh,
    sea: Option<Mesh>,
    rocks: Option<Mesh>,
    plants: Option<Mesh>,
    foliage: Option<Mesh>,
    understory: Option<Mesh>,
}

// A vertical approach never moves the centre of the local grid. Derive
// detail from a separate sampling height so a patch first requested high in
// orbit cannot permanently suppress the forest, rocks and fine shore rings.
// Autoland knows the destination and can prepare the final patch just once.
fn sampling_band(p: Position, site: Option<Landing>, old: u8, descent: f64, clearance: f64) -> u8 {
    if site.is_some() {
        return 2;
    }
    // Earth also uses the middle band for forests. On the other bodies
    // measure from local relief so high volcanic plateaus get full detail.
    let exit = if old >= 1 { 3000. } else { 0. };
    if p.body == 2 && p.altitude > 18_000. + if old >= 1 { exit } else { descent.min(2_400.) } {
        return 0;
    }
    let near_limit = if old == 2 {
        2000.
    } else {
        1500. + descent.min(430.)
    };
    if p.body != 2 && clearance > 12_000. + exit {
        0
    } else if clearance > near_limit {
        1
    } else {
        2
    }
}

#[cfg(test)]
fn generate(p: Position, phase: Vec2, site: Option<Landing>) -> TerrainMeshes {
    let mut plan = Plan::new(p, site, None);
    plan.chart.phase = phase;
    build(plan)
}

#[cfg(test)]
fn build(plan: Plan) -> TerrainMeshes {
    build_patch(plan, &mut samples::Cache::default())
}

fn build_patch(plan: Plan, cache: &mut samples::Cache) -> TerrainMeshes {
    let Plan {
        mut p,
        chart,
        band,
        close,
        ..
    } = plan;
    let phase = chart.phase;
    match (p.body, band) {
        // Preserve the actual camera and collision coordinates. Only the
        // detail decisions in the mesh generators read this local copy.
        (2, 2) => {
            let surface = height(2, p.up);
            p.altitude = if close {
                surface
            } else {
                p.altitude.max(surface + 200.)
            };
        }
        (2, 1) => p.altitude = 9_000.,
        _ => {}
    }
    let frame = p.frame();
    let radius = p.radius();
    let origin = radius * p.up;
    let mut ground = Batch { phase, ..default() };
    let mut levels = Vec::with_capacity(56_000);
    let mut grain = Vec::new();
    let min_step = [8., 2., 0.5][usize::from(band)];
    cache.begin(plan);
    let mut blends = grid::build_step(&mut ground, chart, radius, min_step, |g, n, q, cell| {
        let sample = cache.get(cell, n);
        let h = sample.bed;
        levels.push(h);
        if p.body == 2 {
            grain.push(sample.uv);
        }
        let pos = (frame.transpose() * (n * (radius + h) - origin)).as_vec3();
        let uv = if p.body == 2 {
            q + phase
        } else {
            (q + phase + sample.uv + Vec2::new(0.21, 0.45) * h as f32) / 9.
        };
        g.vertex(pos, sample.color, uv);
    });
    // Blend elevation (not the curved reference sphere) near a change of
    // resolution. The same depths feed surf, slope, rock and plant contact.
    grid::blend_edges(&mut ground, &mut levels, radius, &blends);
    if p.body == 2 && band != 0 {
        grid::shore::refine(&mut ground, &mut levels, &mut grain, &mut blends, plan);
    }
    let sea = if p.body == 2 {
        water_mesh(&ground, p, &levels)
    } else {
        None
    };
    let mut surface_normals = None;
    if p.body == 2 {
        // The actual triangles also determine slope on the transition
        // strips. An assumed radial derivative would misclassify cliffs.
        ground.ecology.reserve_exact(levels.len());
        let mut normals = vec![Vec3::ZERO; levels.len()];
        // Integrate the local horizon in the same topology as the colour
        // and shadow meshes. A flat tilted face has zero concavity. Slopes
        // above a hollow reduce its diffuse sky and trap darker wet soil.
        let mut horizon = vec![Vec3::ZERO; levels.len()];
        for tri in ground.idx.as_chunks::<3>().0 {
            let [a, b, c] = tri.map(|j| Vec3::from_array(ground.positions[j as usize]));
            let area = (b - a).cross(c - a);
            let ab = (b - a).normalize_or_zero();
            let ac = (c - a).normalize_or_zero();
            let bc = (c - b).normalize_or_zero();
            for (&j, rays) in tri.iter().zip([ab + ac, bc - ab, -ac - bc]) {
                normals[j as usize] += area;
                horizon[j as usize] += rays;
            }
        }
        for (i, &h) in levels.iter().enumerate() {
            let pos = Vec3::from_array(ground.positions[i]);
            let normal = normals[i].normalize_or_zero();
            normals[i] = normal;
            let up = (pos + Vec3::Y * radius as f32).normalize();
            let grade = normal.cross(up).length();
            let n = (frame * up.as_dvec3()).normalize();
            let (lat, lon) = lat_lon(n);
            let climate = vegetation::Climate::at(lat, lon);
            let world = n * radius;
            let aridity = climate.aridity(world, h as f32);
            let forest = climate.canopy(world, h as f32, aridity);
            let hollow = (horizon[i].dot(normal) * 0.16).clamp(0., 0.64);
            let occlusion = 1. - hollow * (0.69 + 0.18 * (1. - aridity));
            let grass = ((h as f32 - 3.) / 9.).clamp(0., 1.)
                * (1. - ((h as f32 - 1250.) / 950.).clamp(0., 1.));
            let a = Vec4::from_array(ground.colors[i]).truncate()
                * Vec3::ONE.lerp(climate.ground_tint(world, h as f32, aridity), grass);
            let flood = grain[i].x;
            let mottling = (grain[i].y * 0.28 - flood * 0.10).clamp(-0.44, 0.53);
            let inland = a.lerp(
                Vec3::new(0.215, 0.19, 0.175) * (1. + mottling),
                ((grade - 0.28) * 3.3).clamp(0., 1.),
            );
            let coast = coastal_weight(n.y, h);
            let tint = if coast > 0. && h > -0.3 {
                let wet = (h as f32 * 0.35).clamp(0., 1.);
                let strata = (h as f32 * (1. / 1.86 + 0.03) + mottling * 3.2).sin();
                let stain = 0.79 + 0.14 * strata + 0.07 * (strata * 3.).sin();
                let granite =
                    Vec3::new(0.44, 0.295, 0.214) * stain * (0.48 + 0.52 * wet) * (1. + mottling);
                let exposed = ((grade - 0.285 + 0.16 * mottling) * 3.6).clamp(0., 1.);
                inland.lerp(a.lerp(granite, exposed), coast)
            } else {
                inland
            };
            let deposit = ground.colors[i][3];
            let line = geology::snowline(n.y.abs(), lat, lon);
            let (cover, soil) = biome_weights(h, line, forest, aridity, deposit, hollow, mottling);
            let dry = (grain[i].y * 0.83).clamp(-0.65, 0.65);
            let exposure = Vec3::new(1. + 0.52 * dry, 1. - 0.13 * dry, 1. - 0.45 * dry);
            // Negative values extend the same humidity ramp from wet
            // meadow to silty creek bed. No second mesh or decal pass.
            let soil = soil.lerp(-1., flood.min(1.)) - (flood - 1.).max(0.);
            ground
                .ecology
                .push([h as f32, cover * (1. - flood * flood).max(0.)]);
            let scale = Vec3::new(1.66, 2.15, 3.48);
            ground.colors[i] = (tint * scale * exposure * occlusion)
                .extend(soil)
                .to_array();
            // Retain the texture phase after streaming. The extra vertical
            // component reduces stretching over steep coastal outcrops.
            ground.uv[i] = ((Vec2::from_array(ground.uv[i]) + Vec2::new(0.09, 0.12) * h as f32)
                / 6.)
                .to_array();
        }
        grid::blend_materials(&mut ground, &blends);
        // The ecology pass already accumulated each triangle's area
        // normal. Reuse it for PBR and avoid walking the index buffer twice.
        surface_normals = Some(normals.into_iter().map(|n| n.to_array()).collect());
    } else {
        grid::blend_materials(&mut ground, &blends);
        for (color, &h) in ground.colors.iter_mut().zip(&levels) {
            color[3] = strata::encode_height(h);
        }
    }
    let stones = debris(p, &ground, band);
    let (plants, foliage, understory) =
        vegetation::grow(p, &mut ground, &blends, plan, &mut cache.forest);
    let ecology = std::mem::take(&mut ground.ecology);
    TerrainMeshes {
        sea,
        ground: if p.body == 2 {
            ground
                .with_normals(surface_normals)
                .with_inserted_attribute(Mesh::ATTRIBUTE_UV_1, ecology)
        } else {
            strata::map(ground.finish(), p)
        },
        rocks: stones,
        plants,
        foliage,
        understory,
    }
}

/// UV1.y ranges from crowns (+1) through bare ground (0) to snow (-1)
/// and exposed glacier ice (-2). Opaque vertex alpha stores aridity,
/// extending below zero for alluvium and above one for mobile sand.
/// Both ramps can be interpolated
/// across a triangle without decoding bit fields in the pixel shader.
fn biome_weights(
    height: f64,
    line: f64,
    forest: f32,
    aridity: f32,
    deposit: f32,
    hollow: f32,
    mottling: f32,
) -> (f32, f32) {
    let shelter = f64::from(255. * hollow - 115. * mottling);
    let snow = geology::snow_cover(height + shelter, line);
    let ice = (-deposit).max(0.);
    let pack = snow.max((ice * 2.1).min(1.));
    let sand = deposit.max(0.) * (1. - pack);
    let cover = forest * (1. - pack) - pack - ice;
    (cover, aridity.lerp(1., sand) + sand)
}

/// One draw for angular basalt, impact breccia and talus. Sample the same
/// three-dimensional lattice from every patch, including at the antimeridian.
fn debris(p: Position, ground: &Batch, band: u8) -> Option<Mesh> {
    // Skip subpixel rubble before visiting its lattice. A landing site
    // always requests the complete patch, even while still in orbit.
    if band == 0 {
        return None;
    }
    let mut rocks = Batch::default();
    rocks::populate(p, ground, &mut rocks, band);
    rocks::coast(p, ground, &mut rocks);
    (!rocks.positions.is_empty()).then(|| rocks::finish(rocks))
}

macro_rules! maps {
    ($name:literal) => {
        (
            include_bytes!(concat!("../../assets/voyage/surface/", $name, "_diff.jpg")).as_slice(),
            include_bytes!(concat!(
                "../../assets/voyage/surface/",
                $name,
                "_nor_gl.jpg"
            ))
            .as_slice(),
        )
    };
}
fn material(server: &AssetServer, body: usize) -> StandardMaterial {
    // Airless bodies blend their two scan pairs in the extension.
    // Keep the vertex pigment free of the old axis-aligned 9 m tile.
    if matches!(body, 0 | 3 | 9..) {
        return StandardMaterial {
            perceptual_roughness: 0.91,
            reflectance: 0.33,
            ..default()
        };
    }
    let (diff, nor) = match body {
        5 => maps!("rock_boulder_dry"),
        _ => maps!("coast_sand_01"),
    };
    let tile = |mut image: Image| {
        // The mip builders already enable U repeat and anisotropy.
        image.sampler.get_or_init_descriptor().address_mode_v = ImageAddressMode::Repeat;
        Ok::<_, bevy::image::TextureError>(image)
    };
    let rock = body == 5;
    let orm = rock.then(|| {
        server.add_async(async move {
            let bytes = include_bytes!("../../assets/voyage/surface/rock_boulder_dry_orm.png");
            tile(planets::orm_mips(planets::unfiltered(bytes, "png", false)?))
        })
    });
    StandardMaterial {
        base_color_texture: Some(
            server.add_async(async move { tile(planets::decode(diff, "jpg", true, true)?) }),
        ),
        normal_map_texture: Some(server.add_async(async move {
            tile(planets::signed_mips(planets::unfiltered(
                nor, "jpg", false,
            )?))
        })),
        // Both our terrain and rock tangents reconstruct +V (down the
        // image), whereas positive green in these GL maps points up.
        // Unlike Bevy's MikkTSpace path, we haven't negated tangent.w.
        flip_normal_map_y: true,
        occlusion_texture: orm.clone(),
        metallic_roughness_texture: orm,
        perceptual_roughness: if rock { 1. } else { 0.91 },
        reflectance: if rock { 0.43 } else { 0.33 },
        ..default()
    }
}
/// One request owns all decisions for the lifetime of its meshes. Never
/// recompute the live mesh's material from the moving camera.
#[derive(Clone, Copy)]
struct Plan {
    p: Position,
    chart: Chart,
    band: u8,
    pads: Pads,
    close: bool,
    understory: bool,
    // Re-centre on the scale visible from the camera. Flight direction
    // is retained in planet coordinates across local chart changes.
    clearance: f64,
    track: DVec3,
}

impl Plan {
    fn new(p: Position, pads: impl Into<Pads>, previous: Option<Self>) -> Self {
        Self::forecast(p, pads.into(), previous, 0.)
    }
    // Keep the physical clearance for every mesh builder. A rapid
    // descent can skip an entire level between streaming jobs. Bound
    // each entry threshold by its own exit even when this happens.
    fn forecast(p: Position, pads: Pads, previous: Option<Self>, descent: f64) -> Self {
        Self::over_track(p, pads, previous, descent, None)
    }
    fn over_track(
        mut p: Position,
        pads: Pads,
        previous: Option<Self>,
        descent: f64,
        eye_clearance: Option<f64>,
    ) -> Self {
        let site = pads.home;
        // Keep indoor movement on the same mesh, then ease the fine rings
        // out with the walker. Snapping 43 m at the edge of the apron
        // used to change all nearby grass and shrub LODs in one update.
        if let Some(s) = site
            && s.center != p.up
            && s.distance(p.up) < 43.
        {
            let t = if p.body == 2 {
                ease(((s.distance(p.up) - 19.) / 24.).clamp(0., 1.))
            } else {
                0.
            };
            p.up = if t == 0. {
                s.center
            } else {
                s.center.lerp(p.up, t).normalize()
            };
            p.east = (p.east - p.up * p.up.dot(p.east)).normalize();
        }
        let previous = previous.filter(|old| old.p.body == p.body);
        let chart = Chart::at(p, previous.map(|o| o.chart));
        // Crossing a cliff edge can take the forecast centre over a
        // deep valley while the camera is still skimming the rim. Keep
        // both ends of that segment covered by the finer layout. This
        // changes sampling only, never the pilot or the contact height.
        let ahead = (p.altitude - height(p.body, p.up)).max(0.);
        let clearance = ahead.min(eye_clearance.unwrap_or(ahead));
        let band = sampling_band(p, site, previous.map_or(0, |o| o.band), descent, clearance);
        // Grass blades and centimetre scree are far below pixel size
        // during a low pass. Request them independently of the 0.5 m
        // terrain grid. Autoland still prebuilds its final footprint.
        let limit = if previous.is_some_and(|o| o.close) {
            245.
        } else {
            185. + descent.min(54.)
        };
        // The understory is fully transparent at 355 m. Keep a reserve
        // for the next descent, without building, uploading and priming
        // a second forest mesh throughout the entire 2 km terrain band.
        let shrubs = if previous.is_some_and(|o| o.understory) {
            620.
        } else {
            460. + descent.min(145.)
        };
        let (close, understory) = if p.body == 2 && band == 2 {
            (
                site.is_some() || clearance < limit,
                site.is_some() || clearance < shrubs,
            )
        } else {
            (false, false)
        };
        Self {
            p,
            chart,
            pads,
            band,
            close,
            understory,
            clearance: eye_clearance.unwrap_or(ahead),
            track: DVec3::ZERO,
        }
    }
    fn same_layout(self, next: Self) -> bool {
        self.p.body == next.p.body
            && self.pads == next.pads
            && self.band == next.band
            && self.close == next.close
            && self.understory == next.understory
    }
    fn needs(self, next: Self) -> bool {
        if !self.same_layout(next) {
            return true;
        }
        let distance = self.p.up.distance(next.p.up) * next.p.radius();
        // At walking height a ten-metre step can replace more than half
        // the grass in a dense forest. Limit this extra work to close
        // Earth patches. Above 110 m the original spacing takes over.
        let close = next.p.body == 2 && next.close;
        if distance <= if close { 4.5 } else { 10. } {
            return false;
        }
        let clearance = next.clearance;
        let step = 10. + clearance * 0.25;
        distance
            > if close {
                step.min(4.5 + clearance * 0.30)
            } else {
                step
            }
    }
    // A job can finish after a brake, reversal or pull-up. If the
    // resident still covers the new target, avoid uploading a different
    // layout or flying backwards through a redundant crossfade. Never
    // skip the first completed improvement during steady forward travel.
    fn stale(self, active: Self, goal: Self) -> bool {
        if self.p.body != 2 || self.pads != active.pads {
            return false;
        }
        if !active.needs(goal) {
            return !self.same_layout(goal)
                || self.p.up.distance_squared(goal.p.up) > active.p.up.distance_squared(goal.p.up);
        }
        // A sharp reversal can put the new target beyond the opposite
        // edge of the resident. A completed job on the wrong side would
        // increase the gap for an entire handoff. Preserve layout changes.
        self.track.dot(goal.track) < -0.25
            && self.same_layout(active)
            && active.same_layout(goal)
            && (self.p.up - active.p.up).dot(goal.p.up - active.p.up) < 0.
    }
}
// At the handover the tangent patch must reach beyond the horizon,
// including on the 6 km Deimos where an Earth-scale fade clips the disc.
pub(super) fn transition_start(p: Position) -> f64 {
    match p.body {
        2 => 100_000.,
        9.. => (0.03 * p.radius()).min(64_000.),
        _ => 64_000.,
    }
}
fn transition(p: Position) -> f32 {
    let start = transition_start(p);
    let width = if p.body == 2 {
        55_000.
    } else {
        start * (26. / 64.)
    };
    ease(((start - p.altitude) / width).clamp(0., 1.)) as f32
}
mod stream;
pub(super) use ocean::Sea;
pub(super) use stream::coverage_bundle;
pub(super) use stream::{Ground, install};
pub(super) use vegetation::Foliage;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stone_shares_the_orm_handle_and_both_surfaces_use_gl_normals() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
            .init_asset::<Image>();
        let server = app.world().resource::<AssetServer>();
        let stone = material(server, 5);
        let soil = material(server, 2);
        for mat in [&stone, &soil] {
            assert!(mat.normal_map_texture.is_some() && mat.flip_normal_map_y);
            assert_ne!(mat.base_color_texture, mat.normal_map_texture);
        }
        assert!(stone.occlusion_texture.is_some());
        assert_eq!(stone.occlusion_texture, stone.metallic_roughness_texture);
        assert_ne!(stone.occlusion_texture, stone.normal_map_texture);
        assert_eq!(stone.perceptual_roughness, 1.);
        assert!(soil.occlusion_texture.is_none());
        assert!(soil.metallic_roughness_texture.is_none());
    }

    #[test]
    fn reflected_ground_uses_the_flight_surface_and_distinguishes_water_from_ice() {
        let sample = |body, lat, lon| {
            let mut p = Position::anchor(body);
            p.up = nav::normal(lat, lon);
            p.east = nav::east(p.up);
            let bounce = ground_light(p);
            assert_eq!(bounce.height, height(body, p.up));
            assert_eq!(bounce.water > 0., is_water(p));
            assert!(bounce.albedo.min_element() > 0. && bounce.albedo.max_element() <= 1.);
            bounce.albedo
        };
        let pacific = sample(2, -15., -140.);
        assert!(pacific.z > pacific.x * 4.);
        let summit = sample(2, 28.02, 86.93);
        assert!(summit.min_element() > 0.3 && summit.z > summit.x);
        let cap = sample(4, 89.99, 0.);
        let rust = sample(4, 0., 0.);
        assert!(cap.z > rust.z * 3.);
        assert!(rust.x > rust.z * 3.);
        for body in 0..5 {
            for lat in [-80., -45., 0., 49., 80.] {
                for lon in [-177., -30., 71., 140.] {
                    sample(body, lat, lon);
                }
            }
        }
    }

    #[test]
    fn maps_have_the_right_seams_polar_order_and_units() {
        for i in 0..5 {
            for lat in [-90., -51., 0., 36., 90.] {
                assert!(
                    (height(i, nav::normal(lat, -180.)) - height(i, nav::normal(lat, 180.))).abs()
                        < 1e-5
                );
            }
            assert!(height(i, nav::normal(90., 0.)).is_finite());
        }
        assert!(elevation(4, nav::normal(18.65, -133.8)) > 18000.);
        assert!(elevation(4, nav::normal(-42., 70.)) < -5000.);
        assert!(elevation(2, nav::normal(28., 86.9)) > 4000.);
        assert!(elevation(1, nav::normal(65.2, 3.2)) > 5000.);
        assert!(is_water(Position {
            up: nav::normal(0., -140.),
            ..Position::anchor(2)
        }));
    }
    #[test]
    fn landing_preflight_respects_tree_roots_and_suspension_travel() {
        for body in 0..5 {
            assert_eq!(landing_hazard(Position::anchor(body)), None, "body {body}");
        }
        assert_eq!(landing_hazard(sites::orbit(2, sites::CORSICA)), None);
        let mut p = Passport::preview("coast", false).log.ship;
        assert_eq!(landing_hazard(p), None);
        p.up = nav::normal(42.2969, 8.64565);
        p.east = nav::east(p.up);
        assert!(vegetation::obstructed(p));
        assert!(landing_hazard(p).is_some());
        assert!(landing_hazard(sites::orbit(1, 1)).is_some()); // steep Venus ridge
        assert!(landing_hazard(sites::orbit(4, 2)).is_some()); // rough trough
    }

    #[test]
    fn crew_footprints_keep_their_own_geography_and_yaw() {
        let ships = std::array::from_fn::<_, 18, _>(|i| {
            let mut p = Position::anchor(i % 5);
            p.yaw += (i / 5) as f32 * 0.5;
            (p, survey_feet(p))
        });
        for (mut p, fit) in ships.into_iter().chain(ships.into_iter().rev()) {
            p.altitude += 400.;
            p.pitch += 0.15;
            let active = support_at(p);
            assert_eq!(active.stroke, fit.stroke);
            assert_eq!(active.tilt, fit.tilt);
            assert_eq!(active.seated, fit.seated);
            assert_eq!(active.submerged, fit.submerged);
        }
    }

    #[test]
    fn shoes_require_contact_even_within_stroke_limits() {
        for gradient in [0.15, 0.25, 0.55, 1.8, 2.4, 4.2, 7.7] {
            for target in [-0.31, 0.27] {
                let gap = |s: f32| (target - s) * gradient;
                let (stroke, ok) = seat_shoe(0.94, gap);
                assert!(ok && gap(stroke).abs() <= 0.0005);
            }
        }
        let (shift, contact) = seat_shoe(0.96, |s| 1.75 - 0.92 * s);
        assert!(contact && (1.75 - 0.92 * shift).abs() <= 0.0005);
        let (shift, contact) = seat_shoe(1., |s| if s < 0.5 { 1. } else { -1. });
        assert!(!contact && shift.abs() < MAX_STROKE);
    }

    #[test]
    fn six_independent_terraces_recover_the_plane_and_balance_under_gravity() {
        let grade = Vec2::new(0.14, -0.08);
        let normal = Vec3::new(-grade.x, 1., -grade.y).normalize();
        let h = ships::GROUND_CLEARANCE;
        for relief in [0., 1.8, -2.4, 3.125] {
            // Paired offsets cancel both slope moments. The complete
            // tilted footprint of each pad stays on its own terrace.
            let mid = relief * FEET[0].x / FEET[2].x;
            let offsets = [-relief, relief, mid, -mid, 0., 0.];
            let fit = fit_feet(|v, _| {
                let dz = FEET
                    .iter()
                    .position(|p| p.distance(v.xz()) < 4.5)
                    .map_or(0., |i| offsets[i]);
                grade.dot(v.xz()) + dz - h - v.y
            });
            assert!(fit.seated && fit.spreader_clear);
            assert!(fit.slope.distance(grade) < 1e-6);
            assert!((fit.tilt * Vec3::Y).distance(normal) < 1e-6);
            let target = offsets.map(|d| h + (d - h) * normal.y);
            let mut moment = Vec2::ZERO;
            for i in 0..6 {
                assert!((fit.stroke[i] - target[i]).abs() < 0.00006);
                let foot = Vec3::new(FEET[i].x, target[i] - h, FEET[i].y);
                moment += (fit.tilt * foot).xz() * fit.loads[i];
            }
            let (index, left) = fit.limit().unwrap();
            assert!((left - (MAX_STROKE - target[index].abs())).abs() < 0.00006);
            if relief > 3. {
                assert!(left < 0. && index == 1);
                assert_eq!(fit.loads, [0.; 6]);
            } else {
                assert!(left > 0.);
                assert!(fit.loads.iter().all(|&load| load > 0.));
                assert!((fit.loads.into_iter().sum::<f32>() - 1.).abs() < 1e-5);
                assert!(moment.length() < 0.0002, "{moment:?}");
            }
        }
    }

    #[test]
    fn a_rigid_spreader_strike_cannot_be_used_as_a_seventh_support() {
        let ridge = FEET[1] + Vec2::Y * 0.3085;
        let fit = fit_feet(|v, _| {
            let q = v.xz() - ridge;
            let h = if q.x.abs() < 0.4 && q.y.abs() < 0.017 {
                0.16
            } else {
                0.
            };
            h - ships::GROUND_CLEARANCE - v.y
        });
        assert!(fit.seated);
        assert_eq!(fit.stroke, [0.; 6]);
        assert!(!fit.spreader_clear);
        assert_eq!(fit.loads, [0.; 6]);
    }

    #[test]
    fn limiting_jack_tracks_each_site_and_heading_before_mesh_clamping() {
        assert_eq!(support_limit(Position::anchor(5)), None);
        let mut limiting = [false; 6];
        for body in 0..5 {
            for heading in [0., 1.4, 3.8] {
                let mut p = Position::anchor(body);
                p.yaw = heading;
                let (i, reserve) = support_limit(p).unwrap();
                let offsets = footing(p);
                assert_eq!(reserve, MAX_STROKE - offsets[i].abs());
                assert!(offsets.into_iter().all(|d| d.abs() <= offsets[i].abs()));
                limiting[i] = true;
            }
        }
        assert!(limiting.into_iter().filter(|&v| v).count() > 1);
    }

    #[test]
    fn tilted_landing_places_each_shoe_on_the_original_surface() {
        let plane = Vec2::new(0.21, -0.08);
        let fit = grade(FEET.map(|q| plane.dot(q) + 193.));
        assert!(fit.distance(plane) < 1e-5);
        for body in 0..5 {
            let mut p = Position::anchor(body);
            let tilt = stance(p);
            p.altitude = height(body, p.up) + f64::from(ships::GROUND_CLEARANCE);
            assert_eq!(stance(p), tilt);
            assert!(tilt.is_normalized() && (tilt * Vec3::Y).y < 0.99999);
            for (q, shift) in FEET.into_iter().zip(footing(p)) {
                let local = Vec3::new(q.x, shift - ships::GROUND_CLEARANCE, q.y);
                let gap = tread_points()
                    .map(|offset| {
                        let at = p.world()
                            + p.frame()
                                * (Quat::from_rotation_y(p.yaw) * tilt * (local + offset))
                                    .as_dvec3();
                        at.length() - p.radius() - height(body, at.normalize())
                    })
                    .fold(f64::INFINITY, f64::min);
                assert!(gap >= -0.0006, "body {body} at {q:?}: {gap}");
                let contact = sole::profile(|offset| {
                    let at = p.world()
                        + p.frame()
                            * (Quat::from_rotation_y(p.yaw) * tilt * (local + offset)).as_dvec3();
                    (height(body, at.normalize()) - (at.length() - p.radius())) as f32
                });
                assert!((gap as f32).min(-contact.height).abs() < 0.0006);
            }
        }
        assert_eq!(tilt_weight(ships::GROUND_CLEARANCE), 1.);
        assert_eq!(tilt_weight(SETTLE), 1.);
        assert_eq!(tilt_weight(26.), 0.);
        let mut previous = 1.;
        for step in 0..300 {
            let current = tilt_weight(step as f32 * 0.1);
            assert!((0.0..=previous).contains(&current));
            assert!(previous - current < 0.01);
            previous = current;
        }
    }

    #[test]
    fn parking_near_a_shoreline_does_not_raise_the_seabed() {
        let p = Position::anchor(2);
        let n = nav::normal(0., -140.);
        let center = arc(nav::basis(n, nav::east(n)), p.radius(), 98., 0.);
        let site = Landing {
            center,
            level: 15.,
            radius: p.radius(),
        };
        assert_eq!(local_height(2, center, Some(site)), height(2, center));
        assert_eq!(local_height(2, n, Some(site)), 0.);
    }
    #[test]
    fn exponential_patch_has_curvature_and_no_face_edges() {
        let p = Position::anchor(2);
        for a in 0..64 {
            let n = arc(p.frame(), p.radius(), 120000., a as f64 * TAU / 64.);
            assert!((p.up.angle_between(n) * p.radius() - 120000.).abs() < 1e-6);
            let local = p.frame().transpose() * ((n - p.up) * p.radius());
            assert!(local.y < -1100. && local.y > -1200.);
        }
    }
}

#[cfg(test)]
mod handover {
    use super::*;

    #[test]
    fn walking_off_the_apron_advances_the_fine_rings_without_a_jump() {
        let p = sites::orbit(2, sites::CORSICA);
        let pad = Landing::at(p);
        let mut old = Plan::new(p, Some(pad), None);
        for i in 1..=60 {
            let mut walker = p;
            walker.altitude = pad.level;
            walker.advance(DVec3::X * f64::from(i));
            let next = Plan::new(walker, Some(pad), Some(old));
            let advance = p.radius() * next.p.up.distance(old.p.up);
            assert!(advance < 3.);
            if i < 19 {
                assert!(pad.distance(next.p.up) < 0.001);
            }
            if i >= 43 {
                assert!(next.p.up.distance(walker.up) < 1e-8);
            }
            old = next;
        }
    }

    #[test]
    fn deposit_masks_preserve_rock_snow_glacier_and_sand_ramps() {
        let cover = |h, d| biome_weights(h, 4300., 0., 0.93, d, 0., 0.);
        assert_eq!(cover(350., 0.), (0., 0.93));
        assert_eq!(cover(350., 1.), (0., 2.));
        assert_eq!(cover(5100., 0.).0, -1.);
        assert_eq!(cover(5100., -1.).0, -2.);
        let mut previous = cover(5000., -1.).0;
        for i in 0..=100 {
            let weight = cover(5000., -1. + i as f32 / 100.).0;
            assert!((previous..=previous + 0.011).contains(&weight));
            previous = weight;
        }
        assert_eq!(biome_weights(42., 4400., 0.9, 0.1, 0., 0., 0.), (0.9, 0.1));
    }

    #[test]
    fn walking_triggers_smaller_steps_only_inside_the_meadow_band() {
        let needs = |agl, d| {
            let mut p = sites::orbit(2, sites::CORSICA);
            p.altitude = height(2, p.up) + agl;
            let current = Plan::new(p, None, None);
            p.advance(DVec3::X * d);
            p.altitude = height(2, p.up) + agl;
            current.needs(Plan::new(p, None, Some(current)))
        };
        assert!(!needs(1.7, 4.9));
        assert!(needs(1.7, 5.1));
        assert!(!needs(145., 46.));
        assert!(needs(145., 47.));
    }

    #[test]
    fn understory_has_upload_headroom_without_churning_over_the_canopy() {
        let p = sites::orbit(2, 2);
        let base = height(2, p.up);
        let at = |h| Position {
            altitude: base + h,
            ..p
        };
        let high = Plan::new(at(610.), None, None);
        assert!(!high.understory && !high.close);
        let down = Plan::new(at(459.), None, Some(high));
        assert!(high.needs(down) && down.understory && !down.close);
        assert!(!down.needs(Plan::new(at(610.), None, Some(down))));
        assert!(down.needs(Plan::new(at(625.), None, Some(down))));
        let fast = Plan::forecast(at(600.), Pads::default(), Some(high), 500.);
        assert!(fast.understory && !fast.close);
        assert!(!fast.needs(Plan::new(at(600.), None, Some(fast))));
        assert!(Plan::new(at(610.), Some(Landing::at(p)), None).understory);
    }

    #[test]
    fn vertical_flight_does_not_rebuild_grass_at_the_terrain_threshold() {
        let mut p = sites::orbit(2, sites::CORSICA);
        let baseline = height(2, p.up);
        p.altitude = baseline + 1499.;
        let low = Plan::new(p, None, None);
        assert_eq!(low.band, 2);
        assert!(!low.close);
        assert!(Plan::new(p, Some(Landing::at(p)), None).close);
        p.altitude = baseline + 184.;
        let near = Plan::new(p, None, Some(low));
        assert!(low.needs(near) && near.close);
        p.altitude = baseline + 225.;
        assert!(!near.needs(Plan::new(p, None, Some(near))));
        // From 1,499 m the descent crosses the understory boundary
        // first. At 225 m tree uploads are needed, grass still is not.
        let shrubs = Plan::new(p, None, Some(low));
        assert!(low.needs(shrubs) && shrubs.understory && !shrubs.close);
        assert!(!shrubs.needs(Plan::new(p, None, Some(shrubs))));
        p.altitude = baseline + 246.;
        let leaving = Plan::new(p, None, Some(near));
        assert!(near.needs(leaving) && !leaving.close && leaving.understory);
    }

    #[test]
    fn lunar_descent_has_three_bounded_mesh_builds() {
        let mut p = Position::anchor(3);
        let ground = height(3, p.up);
        let mut previous = None;
        let mut costs = Vec::new();
        // A stationary descent from 45 km to a low hover. Count actual
        // mesh submissions, including the seams between the 2:1 rings.
        for agl in (10..=45_000).rev().step_by(10) {
            p.altitude = ground + f64::from(agl);
            let next = Plan::new(p, None, previous);
            if previous.is_some_and(|o| !o.needs(next)) {
                continue;
            }
            let patch = build(next);
            assert!(patch.sea.is_none() && patch.plants.is_none() && patch.foliage.is_none());
            let count = |mesh: &Mesh| mesh.indices().unwrap().len() / 3;
            let terrain = count(&patch.ground);
            let rocks = patch.rocks.as_ref().map_or(0, count);
            assert!(rocks <= rocks::MAX_TRIANGLES);
            eprintln!("Luna {agl} m AGL: {terrain} terrain + {rocks} rock triangles");
            costs.push(terrain);
            previous = Some(next);
        }
        assert_eq!(costs, [73_440, 84_480, 95_520]);
    }

    #[test]
    fn descending_in_place_refines_every_rocky_world_without_band_chatter() {
        for body in [0, 1, 3, 4] {
            let mut p = Position::anchor(body);
            let terrain = height(body, p.up);
            p.altitude = terrain + 20_000.;
            let high = Plan::new(p, None, None);
            assert_eq!(high.band, 0);
            p.altitude = terrain + 8000.;
            let mid = Plan::new(p, None, Some(high));
            assert!(high.needs(mid) && mid.band == 1);
            p.altitude = terrain + 13_000.;
            assert!(!mid.needs(Plan::new(p, None, Some(mid))));
            p.altitude = terrain + 600.;
            let near = Plan::new(p, None, Some(mid));
            assert!(mid.needs(near) && near.band == 2);
            p.altitude = terrain + 1750.;
            assert!(!near.needs(Plan::new(p, None, Some(near))));
            p.altitude = terrain + 2300.;
            assert!(near.needs(Plan::new(p, None, Some(near))));
        }
    }

    #[test]
    fn marsh_walk_has_tall_growth_on_the_silt_ramp_not_on_open_water() {
        use bevy::mesh::VertexAttributeValues;
        let log = Passport::preview("marsh", false).log;
        let walker = log.walker.unwrap();
        let plan = Plan::new(walker, Some(Landing::at(log.ship)), None);
        let patch = build(plan);
        let Some(VertexAttributeValues::Float32x4(colors)) =
            patch.ground.attribute(Mesh::ATTRIBUTE_COLOR)
        else {
            panic!("missing floodplain deposit");
        };
        let vertices = patch
            .ground
            .attribute(Mesh::ATTRIBUTE_POSITION)
            .unwrap()
            .as_float3()
            .unwrap();
        let root = vertices
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| {
                let radius = |p: &[f32; 3]| p[0] * p[0] + p[2] * p[2];
                radius(a).total_cmp(&radius(b))
            })
            .unwrap()
            .0;
        assert!((-0.70..-0.20).contains(&colors[root][3]));
        let meadow = patch.plants.as_ref().expect("missing riparian meadow");
        let Some(VertexAttributeValues::Unorm16x2(uv)) = meadow.attribute(Mesh::ATTRIBUTE_UV_0)
        else {
            panic!("missing grass motion");
        };
        assert_eq!(uv.len(), meadow.count_vertices());
        // Count flexible, tall tips only. Tree or shrub vertices and
        // the rough microtopography of the bank must not satisfy this.
        let tall = meadow
            .attribute(Mesh::ATTRIBUTE_POSITION)
            .unwrap()
            .as_float3()
            .unwrap()
            .iter()
            .zip(uv)
            .filter(|(p, w)| {
                p[0] * p[0] + p[2] * p[2] < 16. && p[1] > vertices[root][1] + 1.25 && w[0] > 30000
            })
            .count();
        assert!(
            tall > 64,
            "only {tall} tall riparian vertices within four metres"
        );
    }

    #[test]
    fn cliff_and_scrub_pigments_have_no_coastal_colour_step() {
        let n = nav::normal(42., 8.7);
        let tint = |h| Vec4::from_array(pigment(2, n, h).0);
        for h in [114., 155., 196.] {
            assert!(tint(h - 0.01).distance(tint(h + 0.01)) < 0.001);
        }
        assert!(coastal_weight(0.92, 40.) > 0. && coastal_weight(0.92, 40.) < 1.);
    }

    #[test]
    fn remote_lunar_patch_omits_debris_and_encodes_terrain_not_eye_height() {
        use bevy::mesh::VertexAttributeValues;
        let mut p = Position::anchor(3);
        p.altitude = 45_000.;
        let mesh = generate(p, Vec2::ZERO, None);
        assert!(mesh.rocks.is_none());
        let Some(VertexAttributeValues::Float32x4(colors)) =
            mesh.ground.attribute(Mesh::ATTRIBUTE_COLOR)
        else {
            panic!("missing regolith elevation");
        };
        let positions = mesh
            .ground
            .attribute(Mesh::ATTRIBUTE_POSITION)
            .unwrap()
            .as_float3()
            .unwrap();
        let (point, color) = positions
            .iter()
            .zip(colors)
            .find(|(v, _)| v[0].abs() < 0.1 && v[2].abs() < 0.1)
            .unwrap();
        let decoded = (color[3] - 0.5) * 65536.;
        assert!((decoded - point[1]).abs() < 0.004);
        assert!((f64::from(decoded) - height(3, p.up)).abs() < 0.004);
    }

    #[test]
    fn vertical_descent_prepares_surface_detail_without_lateral_motion() {
        let mut p = sites::orbit(2, sites::CORSICA);
        let landing = Some(Landing::at(p));
        p.altitude = 178_000.;
        assert_eq!(Plan::new(p, None, None).band, 0);
        assert_eq!(Plan::new(p, landing, None).band, 2);
        let patch = generate(p, Vec2::ZERO, landing);
        assert!(patch.plants.is_some() && patch.foliage.is_some());
        assert!(patch.rocks.unwrap().count_vertices() > 3000);
        p.altitude = 12_000.;
        assert_eq!(Plan::new(p, None, None).band, 1);
        p.altitude = 480.;
        assert_eq!(Plan::new(p, None, None).band, 2);
        assert_eq!(Plan::new(p, landing, None).band, 2);
    }

    #[test]
    fn orbit_and_surface_have_a_wide_overlap() {
        for body in 0..5 {
            let mut p = Position::anchor(body);
            let mut last = 1.;
            for altitude in (0..125_000).step_by(100) {
                p.altitude = altitude as f64;
                let alpha = transition(p);
                assert!((0.0..=last).contains(&alpha));
                assert!(last - alpha < 0.006);
                last = alpha;
            }
            assert_eq!(last, 0.);
        }
    }
    #[test]
    fn sea_is_radial_and_excludes_land_cells() {
        let mut bed = Batch::default();
        for point in [
            Vec3::new(0., 1., 0.),
            Vec3::new(10., -4., 0.),
            Vec3::new(0., 0., -7.),
            Vec3::new(-3., 1., 0.),
        ] {
            // Outside the breaker zone there is no displacement or refinement.
            bed.vertex(point + Vec3::X * 600., [1.; 4], Vec2::ZERO);
        }
        bed.idx.extend([0, 1, 2, 0, 2, 3]);
        let p = Position::anchor(2);
        let r = p.radius();
        assert!(water_mesh(&bed, p, &[1.; 4]).is_none());
        let sea = water_mesh(&bed, p, &[1., -4., 0., 1.]).unwrap();
        assert_eq!(sea.count_vertices(), 3);
        for point in sea
            .attribute(Mesh::ATTRIBUTE_POSITION)
            .unwrap()
            .as_float3()
            .unwrap()
        {
            let q = Vec3::from_array(*point).as_dvec3() + DVec3::Y * r;
            assert!((q.length() - r).abs() < 0.001);
        }
    }
    #[test]
    fn earth_lowland_streams_vegetation_and_valid_normals() {
        let mut log = Journal::new(2);
        log.ship = sites::orbit(2, 2);
        land(&mut log);
        let after = generate(log.ship, Vec2::ZERO, Some(Landing::at(log.ship)));
        let before = generate(log.ship, Vec2::ZERO, None);
        fn positions(mesh: &Mesh) -> &[[f32; 3]] {
            mesh.attribute(Mesh::ATTRIBUTE_POSITION)
                .unwrap()
                .as_float3()
                .unwrap()
        }
        for (landed, flying) in [
            (
                after.plants.as_ref().unwrap(),
                before.plants.as_ref().unwrap(),
            ),
            (
                after.foliage.as_ref().unwrap(),
                before.foliage.as_ref().unwrap(),
            ),
            (
                after.understory.as_ref().unwrap(),
                before.understory.as_ref().unwrap(),
            ),
            (&after.ground, &before.ground),
        ] {
            assert!(landed.count_vertices() > 3000);
            assert!(positions(landed) == positions(flying));
        }
        // A landing cannot silently repartition or suppress rocks.
        // This site may also be a natural gap in the rock population.
        assert_eq!(after.rocks.is_some(), before.rocks.is_some());
        if let (Some(landed), Some(flying)) = (&after.rocks, &before.rocks) {
            assert!(positions(landed) == positions(flying));
            assert_eq!(landed.indices().is_some(), flying.indices().is_some());
            if let (Some(a), Some(b)) = (landed.indices(), flying.indices()) {
                assert!(a.iter().eq(b.iter()));
            }
        }
        let normals = after
            .ground
            .attribute(Mesh::ATTRIBUTE_NORMAL)
            .unwrap()
            .as_float3()
            .unwrap();
        assert!(normals.iter().all(|v| Vec3::from_array(*v).is_normalized()));
    }
}
