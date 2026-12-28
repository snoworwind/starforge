//! Five measured global elevation fields, plus synthetic metre-scale relief.
//! A nested, indexed lattice evaluates fixed directions on each sphere.
//! The camera chooses resolution without translating the terrain samples.
mod coast;
mod geology;
pub(super) use geology::install_surveys;
mod grid;
pub(super) mod legacy;
mod samples;
use grid::{Chart, contact};
mod ocean;
mod parking;
pub(super) use parking::Pads;
mod rocks;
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
    let land = geology::sample(body, n).land;
    (if body == 2 { land.max(0.) } else { land }, land)
}

fn survey(body: usize, n: DVec3) -> (f64, [f32; 4], Vec2) {
    let sample = geology::sample(body, n);
    let land = sample.land;
    let (color, warp) = if body == 2 {
        let (mut color, _) = pigment(body, n, land);
        // Keep a signed material weight in the otherwise unused channel
        // until the edge morph and landing apron have been resolved.
        color[3] = sample.sand.clamp(0., 1.) - sample.ice.clamp(0., 1.);
        (color, sample.alluvium())
    } else {
        sample.pigment()
    };
    (land, color, warp)
}

pub(super) fn height(body: usize, n: DVec3) -> f64 {
    if body >= 5 { 0. } else { surface(body, n).0 }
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

/// A small, level regolith apron for the landing gear. Its centre is the
/// parked vessel, never the walker or the moving render-patch origin.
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
    pub fn adjust(self, n: DVec3, raw: f64) -> f64 {
        let t = ((self.distance(n) - 47.) / 97.).clamp(0., 1.);
        self.level.lerp(raw, ease(t))
    }
}
// Flatten the seabed *before* clipping heights to sea level. Clipping
// earlier produces an invisible shelf between the apron and open water.
fn bed(body: usize, land: f64) -> f64 {
    if body == 2 && land < 0. {
        land.min(-0.2)
    } else {
        land
    }
}
pub(super) fn local_height(body: usize, n: DVec3, site: Option<Landing>) -> f64 {
    if body == 2
        && let Some(site) = site
    {
        let (_, land) = surface(body, n);
        return site.adjust(n, bed(body, land)).max(0.);
    }
    let raw = height(body, n);
    site.map_or(raw, |s| s.adjust(n, raw))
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
                map[i] = sea.vertex(pos, -levels[i] as f32);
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
        pads,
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
        let h = pads.adjust(n, sample.bed);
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
    for site in pads.all() {
        grid::apron::support(&mut ground, &mut levels, &mut grain, p, site);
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
    let stones = debris(p, &pads, &ground, band);
    let (plants, foliage, understory) = vegetation::grow(p, &ground, plan);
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
fn debris(p: Position, site: &Pads, ground: &Batch, band: u8) -> Option<Mesh> {
    // Skip subpixel rubble before visiting its lattice. A landing site
    // always requests the complete patch, even while still in orbit.
    if band == 0 {
        return None;
    }
    let mut rocks = Batch::default();
    rocks::populate(p, site, ground, &mut rocks, band);
    rocks::coast(p, site, ground, &mut rocks);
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
    let (diff, nor) = match body {
        0 | 3 => maps!("moon_01"),
        5 => maps!("rock_boulder_dry"),
        _ => maps!("coast_sand_01"),
    };
    let load = |bytes: &'static [u8], srgb| {
        server.add_async(async move {
            let mut image = planets::decode(bytes, "jpg", srgb, true)?;
            let desc = image.sampler.get_or_init_descriptor();
            desc.address_mode_v = ImageAddressMode::Repeat;
            desc.anisotropy_clamp = 16;
            Ok::<_, bevy::image::TextureError>(image)
        })
    };
    StandardMaterial {
        base_color_texture: Some(load(diff, true)),
        normal_map_texture: Some(load(nor, false)),
        perceptual_roughness: 0.91,
        reflectance: 0.33,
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
fn transition(p: Position) -> f32 {
    let (start, width) = if p.body == 2 {
        (100_000., 55_000.)
    } else {
        (64_000., 26_000.)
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
    fn shoreline_apron_and_walkable_terrain_use_the_same_seabed() {
        let p = Position::anchor(2);
        let n = nav::normal(0., -140.);
        let center = arc(nav::basis(n, nav::east(n)), p.radius(), 98., 0.);
        let site = Landing {
            center,
            level: 15.,
            radius: p.radius(),
        };
        assert!(site.adjust(n, 0.) > 5.);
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
        let TerrainMeshes {
            ground,
            plants: stems,
            foliage: canopy,
            ..
        } = generate(log.ship, Vec2::ZERO, Some(Landing::at(log.ship)));
        assert!(stems.unwrap().count_vertices() > 3000);
        assert!(canopy.unwrap().count_vertices() > 3000);
        let normals = ground
            .attribute(Mesh::ATTRIBUTE_NORMAL)
            .unwrap()
            .as_float3()
            .unwrap();
        assert!(normals.iter().all(|v| Vec3::from_array(*v).is_normalized()));
    }
}
