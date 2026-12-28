//! Five measured global elevation fields, plus synthetic metre-scale relief.
//! A nested, indexed lattice evaluates fixed directions on each sphere.
//! The camera chooses resolution without translating the terrain samples.
mod coast;
mod grid;
use grid::{Chart, contact};
mod ocean;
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

fn scramble(mut i: u32) -> u32 {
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
// Warp fluvial divides in planet-fixed metres. Suppress fine rock ribs
// on floodplains and soften the change of relief on the coastal plain.
fn drainage(p: DVec3, elevation: f64) -> f64 {
    if elevation <= 0. {
        return 0.;
    }
    let hills = ease((elevation / 520.).min(1.));
    let warp = noise(p / 1460.) * 590. + noise(p / 365.) * 118. + noise(p / 89.) * 22.;
    let q = p + DVec3::new(0.78, -0.49, 0.93) * warp;
    let valley = noise(q / 2730.).abs();
    let branch = noise(q / 521.).abs();
    let floodplain = ease((valley / 0.23).min(1.));
    let divide = ease((branch / 0.34).min(1.));
    let rib = (0.43 - noise(q / 104.).abs()) * 15. + noise(q / 19.) * 1.6;
    let scale = (0.42 + elevation / 2100.).min(1.6);
    let cut = (floodplain - 0.71) * 117. + floodplain * ((divide - 0.68) * 42. + divide * rib);
    // Resistant beds cut across the drainage network. Foot slopes collect
    // talus, while wind and runoff flute steep walls down to ledge scale.
    // The sign and slope of this field are independent of the camera LOD.
    let rib_axis = q + DVec3::new(-0.48, 0.62, 0.51) * (noise(q / 73.) * 13.);
    let spine = noise(rib_axis / 311.).abs();
    let crag = ease(((0.39 - spine) / 0.34).clamp(0., 1.));
    let highlands = ease(((elevation - 260.) / 1860.).clamp(0., 1.));
    let flutes = (0.36 - noise(rib_axis / 44.).abs()) * 7.5
        + 1.1 * noise(rib_axis / 11.)
        + 0.19 * noise(rib_axis / 1.95);
    let banks = (crag - 0.26) * (22. + 46. * highlands) + (0.4 + crag + highlands) * flutes;
    let relief = cut + 238. * noise(q / 5870.) + floodplain * divide * banks;
    hills * scale * relief
}

fn surface(body: usize, n: DVec3) -> (f64, f64) {
    let h = elevation(body, n);
    let p = n * BODIES[body].radius;
    let mountain = if body == 2 {
        (h.abs() / 2100.).clamp(0.1, 1.5)
    } else if body == 4 {
        0.8
    } else {
        0.63
    };
    let ridge = |d: f64| (0.46 - noise(p / d).abs()) * d;
    let fine = noise(p / 48.) * 3.8
        + noise(p / 8.7) * 0.42
        + noise(p / 1.55) * 0.072
        + noise(p * 3.) * 0.011;
    let delta = (ridge(4200.) * 0.29 + ridge(870.) * 0.24 + ridge(216.) * 0.16 + fine) * mountain;
    if body == 2 {
        let land = coast::level(n, p, h, delta + drainage(p, h));
        (land.max(0.), land)
    } else {
        (h + delta, h + delta)
    }
}
pub(super) fn height(body: usize, n: DVec3) -> f64 {
    if body >= 5 { 0. } else { surface(body, n).0 }
}
pub(super) fn is_water(p: Position) -> bool {
    p.body == 2 && surface(p.body, p.up).1 <= 0.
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
fn bed(body: usize, raw: f64, land: f64) -> f64 {
    if body == 2 && land < 0. {
        land.min(-0.2)
    } else {
        raw
    }
}
pub(super) fn local_height(body: usize, n: DVec3, site: Option<Landing>) -> f64 {
    if body == 2
        && let Some(site) = site
    {
        let (raw, land) = surface(body, n);
        return site.adjust(n, bed(body, raw, land)).max(0.);
    }
    let raw = height(body, n);
    site.map_or(raw, |s| s.adjust(n, raw))
}

fn pigment(body: usize, n: DVec3, land: f64) -> [f32; 4] {
    let p = n * BODIES[body].radius;
    let variation = 0.97 + noise(p / 94.) * 0.23 + noise(p / 8.6) * 0.14;
    let rgb = match body {
        0 => Vec3::new(0.68, 0.60, 0.55),
        1 => Vec3::new(0.80, 0.51, 0.26),
        2 if land < -0.1 => Vec3::new(0.014, 0.089, 0.18),
        2 if land < 155. && n.y.abs() < 0.92 => coast::pigment(p, land),
        2 => {
            let ice = ((land + 2200. * n.y.abs().powi(4) - 3340. + noise(p / 108.) * 400.) / 1150.)
                .clamp(0., 1.) as f32;
            let stone = Vec3::new(0.30, 0.265, 0.25);
            Vec3::new(0.105, 0.24, 0.065)
                .lerp(stone, ((land - 850.) / 1300.).clamp(0., 1.) as f32)
                .lerp(Vec3::new(1.13, 1.14, 1.18), ice)
        }
        3 => Vec3::new(0.85, 0.86, 0.90),
        _ => {
            let bands = (land / 7. + noise(p / 600.) * 3.).sin() as f32;
            Vec3::new(1.32, 0.57, 0.32) * (1. + 0.07 * bands)
        }
    } * variation as f32;
    rgb.extend(1.).to_array()
}
#[derive(Default)]
struct Batch {
    layers: Vec<grid::Layer>,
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
        let mut mesh = Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::RENDER_WORLD,
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, self.positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, self.uv)
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, self.colors)
        .with_inserted_indices(Indices::U32(self.idx))
        .with_computed_area_weighted_normals();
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
}

// A vertical approach never moves the centre of the local grid. Derive
// detail from a separate sampling height so a patch first requested high in
// orbit cannot permanently suppress the forest, rocks and fine shore rings.
// Autoland knows the destination and can prepare the final patch just once.
fn sampling_band(p: Position, site: Option<Landing>) -> u8 {
    if p.body != 2 {
        return 0;
    }
    if site.is_some() {
        return 2;
    }
    if p.altitude > 18_000. {
        0
    } else if p.altitude - height(2, p.up) > 1_500. {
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

fn build(plan: Plan) -> TerrainMeshes {
    let Plan {
        mut p,
        chart,
        band,
        site,
    } = plan;
    let phase = chart.phase;
    match band {
        // Preserve the actual camera and collision coordinates. Only the
        // detail decisions in the mesh generators read this local copy.
        2 => p.altitude = height(2, p.up),
        1 => p.altitude = 9_000.,
        _ => {}
    }
    let frame = p.frame();
    let radius = p.radius();
    let origin = radius * p.up;
    let mut ground = Batch { phase, ..default() };
    let mut levels = Vec::with_capacity(56_000);
    let mut grain = Vec::new();
    let mut ecology = Vec::new();
    let min_step = if site.is_some() || band == 2 {
        0.5
    } else if p.altitude - height(p.body, p.up) > 12_000. {
        8.0
    } else if band == 1 || p.altitude - height(p.body, p.up) > 1_500. {
        2.0
    } else {
        0.5
    };
    let blends = grid::build_step(&mut ground, chart, radius, min_step, |g, n, q| {
        let (h, land) = surface(p.body, n);
        // Navigation uses sea level. The visible seabed continues below it.
        let h = bed(p.body, h, land);
        let h = site.map_or(h, |a| a.adjust(n, h));
        levels.push(h);
        if p.body == 2 {
            grain.push(Vec2::from_array(coast::grain(n * radius)));
        }
        let pos = (frame.transpose() * (n * (radius + h) - origin)).as_vec3();
        let uv = (q + phase) / 9.;
        g.vertex(pos, pigment(p.body, n, land), uv);
    });
    // Blend elevation (not the curved reference sphere) near a change of
    // resolution. The same depths feed surf, slope, rock and plant contact.
    grid::blend_edges(&mut ground, &mut levels, radius, blends);
    let sea = if p.body == 2 {
        water_mesh(&ground, p, &levels)
    } else {
        None
    };
    if p.body == 2 {
        // The actual triangles also determine slope on the transition
        // strips. An assumed radial derivative would misclassify cliffs.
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
            let up = (pos + Vec3::Y * radius as f32).normalize();
            let grade = normal.cross(up).length();
            let n = (frame * up.as_dvec3()).normalize();
            let (lat, lon) = lat_lon(n);
            let climate = vegetation::Climate::at(lat, lon);
            let world = n * radius;
            let forest = climate.canopy(world, h as f32);
            let aridity = climate.aridity(world, h as f32).clamp(0., 1.);
            let hollow = (horizon[i].dot(normal) * 0.16).clamp(0., 0.64);
            let occlusion = 1. - hollow * (0.69 + 0.18 * (1. - aridity));
            let grass = ((h as f32 - 3.) / 9.).clamp(0., 1.)
                * (1. - ((h as f32 - 1250.) / 950.).clamp(0., 1.));
            let a = Vec4::from_array(ground.colors[i]).truncate()
                * Vec3::ONE.lerp(climate.ground_tint(world, h as f32), grass);
            let mottling = (grain[i].x * 0.24 + grain[i].y * 0.07).clamp(-0.44, 0.53);
            let tint = if h < 196. && h > -0.3 && p.up.y.abs() < 0.92 {
                let wet = (h as f32 * 0.35).clamp(0., 1.);
                let strata = (h as f32 * (1. / 1.86 + 0.03) + mottling * 3.2).sin();
                let stain = 0.79 + 0.14 * strata + 0.07 * (strata * 3.).sin();
                let granite =
                    Vec3::new(0.44, 0.295, 0.214) * stain * (0.48 + 0.52 * wet) * (1. + mottling);
                let exposed = ((grade - 0.285 + 0.16 * mottling) * 3.6).clamp(0., 1.);
                a.lerp(granite, exposed)
            } else {
                a.lerp(
                    Vec3::new(0.215, 0.19, 0.175) * (1. + mottling),
                    ((grade - 0.28) * 3.3).clamp(0., 1.),
                )
            };
            let snow =
                ((h as f32 + 2200. * (n.y as f32).abs().powi(4) - 3200.) / 1150.).clamp(0., 1.);
            ecology.push([h as f32, forest - snow]);
            let scale = Vec3::new(1.66, 2.15, 3.48);
            // Terrain is always opaque. Alpha carries continuous aridity
            // for sub-vertex material transitions, never mesh visibility.
            ground.colors[i] = (tint * scale * occlusion).extend(aridity).to_array();
            // Retain the texture phase after streaming. The extra vertical
            // component reduces stretching over steep coastal outcrops.
            ground.uv[i] = ((Vec2::from_array(ground.uv[i]) * 9.
                + grain[i]
                + Vec2::new(0.23, 0.58) * h as f32)
                / 6.)
                .to_array();
        }
    }
    let stones = debris(p, phase, site, &ground);
    let (plants, foliage) = vegetation::grow(p, site, &ground);
    TerrainMeshes {
        sea,
        ground: if p.body == 2 {
            ground
                .finish()
                .with_inserted_attribute(Mesh::ATTRIBUTE_UV_1, ecology)
        } else {
            strata::map(ground.finish(), p)
        },
        rocks: stones,
        plants,
        foliage,
    }
}

/// One draw for angular basalt, impact breccia and talus. Sample the same
/// three-dimensional lattice from every patch, including at the antimeridian.
fn debris(p: Position, phase: Vec2, site: Option<Landing>, ground: &Batch) -> Option<Mesh> {
    let mut rocks = Batch::default();
    let frame = p.frame();
    let origin = p.up * p.radius();
    let chance = if p.body == 2 && p.up.y.abs() < 0.92 && elevation(p.body, p.up) < 2900. {
        0.015
    } else {
        0.38
    };
    for (step, extent) in [(1.35, 18), (9., 18), (74., 14)] {
        let base = (origin / step).floor().as_ivec3();
        for z in -extent..=extent {
            for y in -extent..=extent {
                for x in -extent..=extent {
                    let cell = base + IVec3::new(x, y, z);
                    let d = cell.as_dvec3() * step;
                    if (d.length() - p.radius()).abs() > step * 2. {
                        continue;
                    }
                    let mut seed = hash(cell);
                    let mut rnd = || {
                        seed = scramble(seed.wrapping_add(51));
                        seed as f64 / u32::MAX as f64
                    };
                    if rnd() > chance {
                        continue;
                    }
                    let point = d + DVec3::new(rnd(), rnd(), rnd()) * step;
                    if (point.length() - p.radius()).abs() > step * 0.5 {
                        continue;
                    }
                    let n = point.normalize();
                    let (h, land) = surface(p.body, n);
                    if p.body == 2 && land <= 0. {
                        continue;
                    }
                    let h = site.map_or(h, |a| a.adjust(n, h));
                    let mut c = (frame.transpose() * (n * (p.radius() + h) - origin)).as_vec3();
                    let Some(y) = contact(ground, c.xz()) else {
                        continue;
                    };
                    c.y = y;
                    let scale = (step * (0.026 + 0.32 * rnd().powi(5))) as f32;
                    if site.is_some_and(|a| a.distance(n) < 48. + scale as f64 * 1.55) {
                        continue;
                    }
                    let shape =
                        Vec3::new(1.0, 0.47 + rnd() as f32 * 0.7, 0.62 + rnd() as f32 * 0.35)
                            * scale;
                    let yaw = Quat::from_rotation_y((rnd() * TAU) as f32);
                    let shade = 0.13 + 0.6 * rnd() as f32;
                    let tint = match p.body {
                        4 => Vec3::new(0.97, 0.52, 0.36),
                        1 => Vec3::new(1., 0.78, 0.49),
                        _ => Vec3::new(0.86, 0.89, 0.98),
                    } * shade;
                    let start = rocks.positions.len() as u32;
                    const M: u32 = 7;
                    for (level, (height, radius)) in
                        [(-0.72, 0.82), (0.28, 1.), (0.81, 0.55), (1., 0.18)]
                            .into_iter()
                            .enumerate()
                    {
                        for k in 0..M {
                            let (a, b) = (k as f32 * std::f32::consts::TAU / M as f32).sin_cos();
                            let local = Vec3::new(b * radius, height, -a * radius)
                                * shape
                                * (0.69 + rnd() as f32 * 0.57);
                            let v = c + yaw * local;
                            rocks.vertex(
                                v,
                                tint.extend(1.).to_array(),
                                (v.xz() + phase + Vec2::splat(v.y * 0.33)) / 3.,
                            );
                            let i = start + level as u32 * M + k;
                            let next = start + level as u32 * M + (k + 1) % M;
                            if level > 0 {
                                rocks.idx.extend([i - M, next - M, i, i, next - M, next]);
                            }
                            if level == 3 && k > 0 && k < M - 1 {
                                rocks.idx.extend([start + 3 * M, i, next]);
                            }
                        }
                    }
                }
            }
        }
    }
    rocks::coast(p, site, ground, &mut rocks);
    (!rocks.positions.is_empty()).then(|| rocks.finish())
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
    site: Option<Landing>,
}

impl Plan {
    fn new(mut p: Position, site: Option<Landing>, previous: Option<Self>) -> Self {
        // A crew member walking between the bridge, airlock and landing
        // gear stays on one level apron. Keep its mesh anchored to the ship.
        if let Some(s) = site
            && s.distance(p.up) < 43.
        {
            p.up = s.center;
            p.east = (p.east - p.up * p.up.dot(p.east)).normalize();
        }
        let previous = previous.filter(|old| old.p.body == p.body);
        let chart = Chart::at(p, previous.map(|o| o.chart));
        let mut band = sampling_band(p, site);

        if p.body == 2
            && let Some(old) = previous
        {
            // Separate entry and exit thresholds. A ship holding altitude
            // over a ridge must not request alternating terrain every frame.
            if site.is_none() {
                if old.band >= 1 && band == 0 && p.altitude < 21_000. {
                    band = 1;
                }
                if old.band == 2 && band == 1 && p.altitude - height(2, p.up) < 2_000. {
                    band = 2;
                }
            }
        }
        Self {
            p,
            chart,
            site,
            band,
        }
    }
    fn needs(self, next: Self) -> bool {
        if self.p.body != next.p.body || self.site != next.site || self.band != next.band {
            return true;
        }
        let distance = self.p.up.distance(next.p.up) * next.p.radius();
        if distance <= 10. {
            return false;
        }
        let clearance = (next.p.altitude - height(next.p.body, next.p.up)).max(0.);
        distance > 10. + clearance * 0.25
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
    fn vertical_descent_prepares_surface_detail_without_lateral_motion() {
        let mut p = sites::orbit(2, sites::CORSICA);
        let landing = Some(Landing::at(p));
        p.altitude = 178_000.;
        assert_eq!(sampling_band(p, None), 0);
        assert_eq!(sampling_band(p, landing), 2);
        let patch = generate(p, Vec2::ZERO, landing);
        assert!(patch.plants.is_some() && patch.foliage.is_some());
        assert!(patch.rocks.unwrap().count_vertices() > 3000);
        p.altitude = 12_000.;
        assert_eq!(sampling_band(p, None), 1);
        p.altitude = 480.;
        assert_eq!(sampling_band(p, None), 2);
        assert_eq!(sampling_band(p, landing), 2);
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
