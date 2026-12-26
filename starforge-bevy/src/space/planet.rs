//! One globe per world, retained across the two flight coordinate systems.
mod approach;
use super::{FlightCameraFeel, FlightMode, ShipState, SpaceGame, VoxelWorld};
use crate::{
    data,
    planet_scale::{PLANET_SCALE, smoothstep},
    rng::Noise2,
    world::WorldGen,
};
use bevy::{
    light::NotShadowCaster,
    prelude::*,
    render::render_resource::{AsBindGroup, ShaderType},
    shader::ShaderRef,
    tasks::{AsyncComputeTaskPool, Task, futures::check_ready},
};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

// Linear-light scattering, night-side magnetic activity and cloud pigment.
// All properties share the existing material binding and do not require LUTs.
#[derive(ShaderType, Clone, Copy, Debug)]
struct PlanetLook {
    layers: Vec4,
    air: Vec4,
    cloud: Vec4,
}

impl PlanetLook {
    fn new(key: &str) -> Self {
        // The fourth cloud channel controls optical depth at the limb.
        let (air, cloud) = match key {
            "desert" | "amber" => ([0.91, 0.46, 0.13, 0.], [1., 0.75, 0.49, 0.75]),
            "volcanic" => ([0.91, 0.20, 0.045, 0.], [0.29, 0.19, 0.16, 1.27]),
            "frozen" | "crystal" => ([0.15, 0.60, 0.94, 1.], [0.81, 0.94, 1., 0.8]),
            "alien" | "fungal" => ([0.50, 0.14, 0.94, 0.34], [0.89, 0.62, 1., 1.36]),
            "ferrous" => ([0.73, 0.20, 0.12, 0.87], [0.81, 0.55, 0.46, 1.]),
            "ashen" | "obsidian" => ([0.34, 0.22, 0.29, 0.], [0.56, 0.50, 0.48, 1.48]),
            "murk" => ([0.07, 0.52, 0.40, 0.22], [0.52, 0.86, 0.65, 1.5]),
            "hive" | "redmoss" => ([0.92, 0.33, 0.12, 0.15], [0.87, 0.69, 0.48, 0.7]),
            "ocean" | "salt" => ([0.065, 0.53, 0.89, 0.34], [0.87, 0.98, 1., 1.14]),
            _ => ([0.105, 0.36, 0.98, 0.48], [0.94, 0.97, 1., 1.]),
        };
        Self {
            layers: Vec4::ZERO,
            air: Vec4::from_array(air),
            cloud: Vec4::from_array(cloud),
        }
    }
}

/// Night-side activity shared with the ground sky.
pub(crate) fn aurora_strength(key: &str) -> f32 {
    PlanetLook::new(key).air.w
}

#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
pub(super) struct GlobeMaterial {
    #[texture(0)]
    #[sampler(1)]
    map: Handle<Image>,
    #[texture(2)]
    #[sampler(3)]
    weather_noise: Handle<Image>,
    #[uniform(4)]
    center_radius: Vec4,
    #[uniform(5)]
    rotation: Vec4,
    #[uniform(6)]
    sun_time: Vec4,
    #[uniform(7)]
    params: PlanetLook,
    #[texture(8)]
    detail: Handle<Image>,
    #[uniform(9)]
    patch: Vec4,
    #[uniform(10)]
    east: Vec4,
    #[texture(11)]
    approach: Handle<Image>,
    #[uniform(12)]
    close_tile: Vec4,
    #[uniform(13)]
    close_east: Vec4,
}
impl Material for GlobeMaterial {
    fn fragment_shader() -> ShaderRef {
        "shaders/orbital_planet.wesl".into()
    }
    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Blend
    }
    fn enable_shadows() -> bool {
        false
    }
    fn enable_prepass() -> bool {
        false
    }
}

#[derive(Component)]
pub(super) struct Globe {
    galaxy: u32,
    id: usize,
    seed: u32,
    key: &'static str,
    width: usize,
    task: Option<Task<Image>>,
    detail_task: Option<Task<(Patch, Image)>>,
    detail: Option<(Patch, Handle<Image>)>,
    approach: approach::Approach,
    mat: Option<Handle<GlobeMaterial>>,
}

// Independent of surface area and chunk count. All clients use the same
// sampling grid for a given quality level, visited or unvisited.
const MAP_WIDTH: usize = 1024;
const DISTANT_WIDTH: usize = 256;
// A bounded tangent tile is reprojected through the same six charts as
// the global map. The center is quantized to avoid rebaking on every tick.
const DETAIL_WIDTH: usize = 512;
const EXTENT: f32 = 0.48;
#[derive(Clone, Copy)]
struct Patch {
    center: Vec3,
    east: Vec3,
    extent: f32,
}
impl Patch {
    fn new(dir: Vec3) -> Self {
        Self::at(dir, EXTENT, 16.)
    }
    fn at(dir: Vec3, extent: f32, grid: f32) -> Self {
        let center = (dir * grid).round().normalize_or(Vec3::X);
        let axis = if center.y.abs() > 0.9 {
            Vec3::Z
        } else {
            Vec3::Y
        };
        Self {
            center,
            extent,
            east: center.cross(axis).normalize(),
        }
    }
    fn normal(self, u: f32, v: f32) -> Vec3 {
        (self.center + self.extent * (self.east * u + self.center.cross(self.east) * v)).normalize()
    }
    fn covers(self, dir: Vec3) -> bool {
        self.center.dot(dir) > 0.991
    }
}

// Two consecutive z slices per texel. Hardware bilinear filtering plus a
// single interpolation gives continuous 3D weather noise across all faces.
fn noise_lut(seed: u32) -> Image {
    let mut rng = crate::rng::Rng::new(seed ^ 0xb791512d);
    let layer: Vec<_> = (0..65536).map(|_| (rng.next() * 255.) as u8).collect();
    let mut data = Vec::with_capacity(131072);
    for y in 0..256 {
        for x in 0..256 {
            data.extend([
                layer[y * 256 + x],
                layer[((y + 17) % 256) * 256 + (x + 37) % 256],
            ]);
        }
    }
    use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
    let mut im = Image::new(
        Extent3d {
            width: 256,
            height: 256,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        data,
        TextureFormat::Rg8Unorm,
        bevy::asset::RenderAssetUsages::RENDER_WORLD,
    );
    im.sampler = bevy::image::ImageSampler::linear();
    let desc = im.sampler.get_or_init_descriptor();
    desc.address_mode_u = bevy::image::ImageAddressMode::Repeat;
    desc.address_mode_v = bevy::image::ImageAddressMode::Repeat;
    im
}

// A camera-centred uniform scale preserves projected size while keeping
// the curved surface in front of the flat streaming terrain during the fade.
fn local_sphere(eye: Vec3, ship: Vec3) -> Vec4 {
    let r = PLANET_SCALE.local_planet_radius;
    let center = Vec3::new(ship.x, data::SEA_Y - r, ship.z);
    eye.lerp(center, 0.10).extend(r * 0.10)
}

fn orbital_shift(offset: Vec3, radius: f32, chase: Vec3, scale: f32) -> Vec3 {
    let near = 1.
        - smoothstep(
            PLANET_SCALE.orbit_blend_start(),
            1.8,
            offset.length() / radius,
        );
    chase * (1. - scale) * near
}

pub(super) fn sync(
    mut commands: Commands,
    game: Res<SpaceGame>,
    mode: Res<FlightMode>,
    world: Option<Res<VoxelWorld>>,
    ship: Res<ShipState>,
    feel: Res<FlightCameraFeel>,
    time: Res<Time>,
    quality: Res<crate::visual::ResolvedQuality>,
    clock: Option<Res<crate::daynight::DayTime>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut images: ResMut<Assets<Image>>,
    mut mats: ResMut<Assets<GlobeMaterial>>,
    mut globes: Query<(Entity, &mut Globe, &mut Transform, &mut Visibility)>,
    mut mesh: Local<Option<Handle<Mesh>>>,
) {
    let space = mode.space_scene();
    let phase = clock.as_deref().map_or(0.5, |t| t.0);
    let spin = crate::daynight::body_from_orbit(phase);
    let blend = if *mode == FlightMode::Atmo {
        super::altitude_blend(ship.pos.as_vec3().y)
    } else {
        0.
    };
    let galaxy = game.galaxy.seed;
    for (e, g, _, _) in &globes {
        if g.galaxy != galaxy {
            commands.entity(e).despawn();
        }
    }
    for pd in &game.galaxy.planets {
        let id = pd.id;
        let current = id == game.current_planet && game.landed_planet == id as i32;
        let live = world.as_deref().filter(|_| current);
        let (seed, key) = if let Some(w) = live {
            (w.seed, w.biome().key)
        } else if let Some(a) = game.visited.get(&id) {
            (a.seed, data::biome_by_key(&a.biome).key)
        } else {
            (galaxy ^ (id as u32).wrapping_mul(0x9E37_79B9), pd.biome)
        };
        let visible = space || (current && blend > 0.);
        // In atmosphere the ship position is a face address. Only compare
        // orbital distances in space. Retained maps shrink after departure.
        let near = if space {
            ship.pos.as_vec3().distance(Vec3::from(pd.pos)) <= 4. * pd.radius
        } else {
            current
        };
        let width = if near { MAP_WIDTH } else { DISTANT_WIDTH };
        let existing = globes
            .iter_mut()
            .find(|(_, g, _, _)| g.galaxy == galaxy && g.id == id);
        if let Some((e, mut g, mut tf, mut vis)) = existing {
            if g.seed != seed || g.key != key {
                commands.entity(e).despawn();
            } else {
                *vis = if visible {
                    Visibility::Inherited
                } else {
                    Visibility::Hidden
                };
                let mut result = g.task.as_mut().and_then(check_ready);
                if result.is_some() {
                    g.task = None;
                }
                // Do not queue multiple full globe jobs while crossing the
                // threshold repeatedly. Keep the old material until ready.
                let range = ship.pos.as_vec3().distance(Vec3::from(pd.pos)) / pd.radius;
                let downgrade = width < g.width && (!space || range > 4.5);
                if (width > g.width || downgrade) && g.task.is_none() {
                    g.width = width;
                    g.task = Some(AsyncComputeTaskPool::get().spawn(async move {
                        texture(
                            key,
                            seed,
                            &WorldGen::new(seed, data::biome_by_key(key)),
                            width,
                        )
                    }));
                }
                if !visible
                    && result.is_none()
                    && g.detail.is_none()
                    && g.detail_task.is_none()
                    && !(current && *mode == FlightMode::Atmo)
                {
                    continue;
                }
                let focus = if space {
                    spin * (ship.pos.as_vec3() - Vec3::from(pd.pos)).normalize_or(Vec3::X)
                } else {
                    crate::cube::direction(ship.pos.xz()).as_vec3()
                };
                let wants_detail = if space {
                    range < 1.65
                } else {
                    current && *mode == FlightMode::Atmo
                };
                let close = if space {
                    range < 1.42
                } else {
                    wants_detail && ship.pos.y > PLANET_SCALE.cloud_bottom as f64
                };
                if close {
                    g.approach.update(
                        focus,
                        live,
                        game.visited.get(&id),
                        (seed, key),
                        &mut images,
                        time.delta_secs(),
                    );
                } else if !space || range > 1.5 {
                    g.approach = default();
                }
                if wants_detail {
                    if let Some((patch, image)) = g.detail_task.as_mut().and_then(check_ready) {
                        g.detail_task = None;
                        if patch.center.dot(focus) > 0.96 {
                            g.detail = Some((patch, images.add(image)));
                        }
                    }
                    if g.detail_task.is_none()
                        && g.detail.as_ref().is_none_or(|(p, _)| !p.covers(focus))
                    {
                        let patch = Patch::new(focus);
                        g.detail_task = Some(AsyncComputeTaskPool::get().spawn(async move {
                            let terrain = WorldGen::new(seed, data::biome_by_key(key));
                            (
                                patch,
                                projected(key, seed, &terrain, DETAIL_WIDTH, Some(patch)),
                            )
                        }));
                    }
                } else if !space || range > 1.8 {
                    g.detail_task = None;
                    g.detail = None;
                }
                if visible && g.mat.is_none() && result.is_none() {
                    // Small fallback prevents distant planets disappearing
                    // on cold orbital loads. No voxel chunks are installed.
                    let terrain = live
                        .map(|w| w.g.clone())
                        .unwrap_or_else(|| WorldGen::new(seed, data::biome_by_key(key)).into());
                    result = Some(texture(key, seed, &terrain, if near { 64 } else { 16 }));
                }
                if let Some(map) = result {
                    let map = images.add(map);
                    if let Some(mut mat) = g.mat.as_ref().and_then(|h| mats.get_mut(h)) {
                        mat.map = map;
                    } else {
                        let mat = mats.add(GlobeMaterial {
                            approach: map.clone(),
                            close_tile: Vec4::ZERO,
                            close_east: Vec4::ZERO,
                            detail: map.clone(),
                            map,
                            weather_noise: images.add(noise_lut(seed)),
                            center_radius: Vec4::ZERO,
                            rotation: Vec4::W,
                            sun_time: Vec4::ZERO,
                            params: PlanetLook::new(key),
                            patch: Vec4::ZERO,
                            east: Vec4::ZERO,
                        });
                        commands.entity(e).insert(MeshMaterial3d(mat.clone()));
                        g.mat = Some(mat);
                    }
                }
                let Some(mut mat) = g.mat.as_ref().and_then(|h| mats.get_mut(h)) else {
                    continue;
                };
                g.approach.bind(
                    &mut mat,
                    if space {
                        1. - smoothstep(1.22, 1.42, range)
                    } else {
                        1.
                    },
                );
                if let Some((tile, image)) = &g.detail {
                    mat.detail = image.clone();
                    mat.patch = tile.center.extend(EXTENT);
                    mat.east = tile.east.extend(if space {
                        1. - smoothstep(1.37, 1.65, range)
                    } else {
                        1.
                    });
                } else {
                    mat.detail = mat.map.clone();
                    mat.patch = Vec4::ZERO;
                }
                if !visible {
                    continue;
                }
                let eye = feel.pos.value;
                let sun = crate::daynight::body_sun(phase);
                let frame = if space {
                    let center = Vec3::from(pd.pos);

                    // Chase distance is expressed in blocks on the local side.
                    let shift = orbital_shift(
                        ship.pos.as_vec3() - center,
                        pd.radius,
                        eye - ship.pos.as_vec3(),
                        super::voxel_scale(pd),
                    );
                    mat.center_radius = (center + shift).extend(pd.radius);
                    spin
                } else {
                    mat.center_radius = local_sphere(eye, ship.pos.as_vec3());
                    crate::cube::frame(ship.pos.xz())
                };
                mat.rotation = Vec4::from_array(frame.to_array());
                mat.sun_time = sun.extend(time.elapsed_secs());
                mat.params.layers = Vec4::new(
                    if space { 1. } else { blend },
                    if quality.clouds.effective {
                        1.42 - crate::weather::cloud_threshold(key)
                    } else {
                        0.
                    },
                    (key == "volcanic") as u8 as f32,
                    data::biome_by_key(key).dry as u8 as f32,
                );
                tf.translation = mat.center_radius.truncate();
                tf.scale = Vec3::splat(mat.center_radius.w * 1.031);
                continue;
            }
        }
        if !current && !space {
            continue;
        }
        let terrain = live.map(|w| w.g.clone());
        let task = AsyncComputeTaskPool::get().spawn(async move {
            if let Some(g) = terrain {
                texture(key, seed, &g, width)
            } else {
                texture(
                    key,
                    seed,
                    &WorldGen::new(seed, data::biome_by_key(key)),
                    width,
                )
            }
        });
        let mesh = mesh.get_or_insert_with(|| meshes.add(crate::weather::orbital_cloud_mesh(1.)));
        commands.spawn((
            Mesh3d(mesh.clone()),
            Transform::default(),
            Visibility::Hidden,
            NotShadowCaster,
            Globe {
                galaxy,
                id,
                seed,
                key,
                width,
                task: Some(task),
                detail: None,
                detail_task: None,
                approach: default(),
                mat: None,
            },
            crate::InGame,
        ));
    }
}

fn rgb(color: u32) -> Vec3 {
    Vec3::new(
        ((color >> 16) & 255) as f32,
        ((color >> 8) & 255) as f32,
        (color & 255) as f32,
    )
}

fn texture(key: &str, seed: u32, g: &WorldGen, w: usize) -> Image {
    projected(key, seed, g, w, None)
}
fn projected(key: &str, seed: u32, g: &WorldGen, w: usize, patch: Option<Patch>) -> Image {
    bake(key, seed, g, w, patch, &default())
}
fn bake(
    key: &str,
    seed: u32,
    g: &WorldGen,
    w: usize,
    patch: Option<Patch>,
    tops: &approach::Tops,
) -> Image {
    let h = if patch.is_some() { w } else { w / 2 };
    let mut bytes = Vec::with_capacity(w * h * 4);
    let b = data::biome_by_key(key);
    let (land, sea) = match key {
        "lush" => (rgb(0x395e42), rgb(0x092c4d)),
        "ocean" => (rgb(0x398f65), rgb(0x15548a)),
        "desert" => (rgb(0xc8844d), rgb(0x246465)),
        "frozen" => (rgb(0xb6dae8), rgb(0x154065)),
        "alien" => (rgb(0x79559e), rgb(0x432775)),
        "volcanic" => (rgb(0x473836), rgb(b.water_tint)),
        _ => (rgb(b.tint), rgb(b.water_tint) * 0.54),
    };
    let shallows = match key {
        "frozen" | "crystal" => rgb(0x83ccd6),
        "alien" | "fungal" | "obsidian" => rgb(0xc47df4),
        "desert" | "amber" => rgb(0x80c7a9),
        "murk" | "hive" | "ashen" | "redmoss" | "ferrous" => rgb(b.water_tint),
        _ => rgb(0x44bdb8),
    };
    let noise = Noise2::new(seed);
    let longitudes: Vec<_> = (0..w)
        .map(|x| {
            let lon = PI - TAU * x as f32 / (w - 1) as f32;
            if x == 0 || x == w - 1 {
                (0., -1.)
            } else {
                lon.sin_cos()
            }
        })
        .collect();
    for y in 0..h {
        let lat = FRAC_PI_2 - PI * y as f32 / (h - 1) as f32;
        let (s, c) = lat.sin_cos();
        for (i, &(sl, cl)) in longitudes.iter().enumerate() {
            let [x, s, z] = if let Some(p) = patch {
                p.normal(
                    2. * i as f32 / (w - 1) as f32 - 1.,
                    2. * y as f32 / (h - 1) as f32 - 1.,
                )
                .to_array()
            } else if y == 0 || y == h - 1 {
                [0., s, 0.]
            } else {
                [cl * c, s, sl * c]
            };
            // Two tilted projections keep polar detail continuous without
            // mirroring opposite hemispheres or pinching the meridian.
            let drift = noise.n2(3. * x + s, 3. * z - 1.3 * s);
            let detail = noise.fbm2(9. * z - 2. * s, 10. * x + 5. * s, 3, 2.11, 0.56);
            let fine = noise.fbm2(58. * x - 21. * z + drift, 54. * s + 27. * z, 4, 2.05, 0.55);
            let p = crate::cube::coordinates(Vec3::new(x, s, z).as_dvec3()).floor();
            let (height, sub) = g.skyward_column(p.x as f32, p.y as f32);
            // gen_chunk_data fills liquid strictly below sea level.
            let edit = if tops.is_empty() {
                None
            } else {
                approach::top(tops, p.x as i32, p.y as i32)
            };
            let relative = match edit {
                Some((_, data::ids::WATER)) => (height - g.sea()).min(-1),
                Some((y, _)) => (y - g.sea()).max(0),
                None => height - g.sea(),
            };
            let level = ((relative as f32 + 0.5) / 80.).clamp(-0.48, 0.48);
            let mut cover = land;
            if let Some((kind, _, _)) = sub {
                let soil = match kind {
                    "sand" => 0xd6b978,
                    "clay" | "prairie" => 0xbc924d,
                    "meadow" => 0x91ac49,
                    "gneiss" => 0x595f61,
                    "shell_sand" => 0xd7c698,
                    "coralstone" => 0xb48674,
                    "tidal_mud" => 0x565731,
                    "silt" => 0x807448,
                    "dune_sand" => 0xdcad65,
                    "redbed" => 0xb05a38,
                    "steppe" => 0xb49d52,
                    "scrub" => 0x878341,
                    "heath" => 0x717335,
                    "cedar_duff" => 0x615234,
                    "moss" => 0x517732,
                    "humus" => 0x563d2b,
                    "karst" => 0x87916b,
                    "fell" => 0x94ab53,
                    "till" => 0x777579,
                    "blue_ice" => 0x91c5da,
                    "larch_duff" => 0x86703d,
                    "beach_sand" => 0xe7ce97,
                    "chalk" => 0xd9d1b8,

                    "peat" | "podzol" | "loam" => 0x235b46,
                    "gravel" | "granite" => 0x938a80,
                    "snow" => 0xe2f2ff,
                    "ice" => 0x92bed2,
                    "basalt" => 0x47454e,
                    "ash" => 0x876f64,
                    "stone" => 0x746e72,
                    "alien" => 0xb873df,
                    "amber" => 0xe2a63b,
                    "grass" => 0x598346,
                    "rust" => 0x995336,
                    "obsidian" => 0x453f5a,
                    "murk" => 0x59764f,
                    "redmoss" => 0xad5048,
                    _ => b.tint,
                };
                let pigment = match kind {
                    "snow" | "blue_ice" | "ice" => 0.9,
                    "gneiss" | "granite" | "redbed" | "chalk" => 0.78,
                    "" => 0.,
                    _ if key == "lush" => 0.52,
                    _ => 0.64,
                };
                cover = cover.lerp(rgb(soil), pigment);
            }
            let mut color = if level < 0. && !b.dry {
                // Carry the sampled bathymetry and planet-specific pigment all
                // the way through the shader, including above submerged reefs.
                let shallow = smoothstep(-0.28, 0., level);
                let reef = smoothstep(-0.10, 0., level);
                (sea * (0.55 + shallow * 0.46 + 0.11 * detail)).lerp(shallows, 0.64 * reef)
            } else {
                let light = 0.92 + 0.19 * drift + 0.27 * detail + 0.28 * fine;
                cover * light.clamp(0.6, 1.27)
            };
            if let Some((y, id)) = edit
                && id != data::ids::WATER
                && (y != height || id != g.surface_block(height, sub.map(|s| s.0)))
            {
                let (r, g, b) = crate::minimap::surface_color(data::block_by_id(id).key, y);
                color = Vec3::new(r as f32, g as f32, b as f32);
            }
            let pixel = color.clamp(Vec3::ZERO, Vec3::splat(255.));
            bytes.extend([
                pixel.x as u8,
                pixel.y as u8,
                pixel.z as u8,
                (128. + level * 250.).clamp(0., 255.) as u8,
            ]);
        }
    }
    let mut image = Image::new(
        bevy::render::render_resource::Extent3d {
            width: w as u32,
            height: h as u32,
            depth_or_array_layers: 1,
        },
        bevy::render::render_resource::TextureDimension::D2,
        bytes,
        bevy::render::render_resource::TextureFormat::Rgba8UnormSrgb,
        bevy::asset::RenderAssetUsages::RENDER_WORLD,
    );
    // Downsample once on this same worker. The orbit camera covers a huge
    // scale range, and thin beaches otherwise sparkle at subpixel sizes.
    let mut width = w;
    let mut height = h;
    let mut offset = 0;
    let pixels = image.data.as_mut().expect("orbital albedo");
    pixels.reserve(pixels.len() / 3);
    while height > 1 {
        let next = pixels.len();
        for row in 0..height / 2 {
            for col in 0..width / 2 {
                let start = offset + (2 * row * width + 2 * col) * 4;
                for channel in 0..3 {
                    let byte = start + channel;
                    let sum = [byte, byte + 4, byte + width * 4, byte + width * 4 + 4]
                        .into_iter()
                        .map(|i| f32::from(pixels[i]).powi(2))
                        .sum::<f32>();
                    pixels.push((0.25 * sum).sqrt().round() as u8);
                }
                let alpha = start + 3;
                pixels.push(
                    ([alpha, alpha + 4, alpha + width * 4, alpha + width * 4 + 4]
                        .into_iter()
                        .map(|i| u32::from(pixels[i]))
                        .sum::<u32>()
                        / 4) as u8,
                );
            }
        }
        width /= 2;
        height /= 2;
        offset = next;
        image.texture_descriptor.mip_level_count += 1;
    }
    image.sampler = bevy::image::ImageSampler::linear();
    let sampler = image.sampler.get_or_init_descriptor();
    sampler.mipmap_filter = bevy::image::ImageFilterMode::Linear;
    if patch.is_none() {
        sampler.address_mode_u = bevy::image::ImageAddressMode::Repeat;
    }
    image
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn atmospheres_distinguish_the_five_home_planets() {
        let mut colors = std::collections::HashSet::new();
        for pd in data::DEFAULT_PLANETS {
            let look = PlanetLook::new(pd.biome);
            assert!(look.air.is_finite() && look.cloud.is_finite());
            assert!((0.0..=1.).contains(&aurora_strength(pd.biome)));
            assert!(colors.insert(look.air.truncate().to_array().map(f32::to_bits)));
        }
        assert!(aurora_strength("frozen") > aurora_strength("lush"));
        assert_eq!(aurora_strength("volcanic"), 0.);
    }

    #[test]
    fn orbital_fragment_and_look_uniform_validate_without_an_adapter() {
        // Substitute only the three imported view types and the group macro.
        // Run actual branch, derivative and layout validation on the shader.
        use wgpu::naga::{
            front::wgsl,
            valid::{Capabilities, ValidationFlags, Validator},
        };
        let (_, body) = include_str!("../../assets/shaders/orbital_planet.wesl")
            .split_once("};")
            .expect("orbital view imports");
        let source = String::from(
            "struct View { world_position: vec3f };
             @group(0) @binding(0) var<uniform> view: View;
             struct VertexOutput { @location(0) world_position: vec4f };
             struct FragmentOutput { @location(0) color: vec4f };",
        ) + &body.replace("constants::MATERIAL_BIND_GROUP", "2");
        let module = wgsl::parse_str(&source)
            .map_err(|error| error.emit_to_string(&source))
            .unwrap();
        Validator::new(ValidationFlags::all(), Capabilities::all())
            .validate(&module)
            .map_err(|error| error.emit_to_string(&source))
            .unwrap();
        let binding = module
            .global_variables
            .iter()
            .find(|(_, var)| {
                var.binding
                    .is_some_and(|slot| slot.group == 2 && slot.binding == 7)
            })
            .expect("planet look binding")
            .1;
        let wgpu::naga::TypeInner::Struct { span, .. } = &module.types[binding.ty].inner else {
            panic!("expected a planet look uniform");
        };
        assert_eq!(u64::from(*span), PlanetLook::min_size().get());
    }

    #[test]
    fn same_limb_and_attitude_on_both_sides_of_handoff() {
        use crate::space::{EXIT_Y, HANDOFF_Y, ship_quat, tangent_frame, voxel_scale};
        for pd in data::DEFAULT_PLANETS {
            let s = voxel_scale(pd);
            for y in [EXIT_Y, HANDOFF_Y] {
                for xz in [
                    Vec2::ZERO,
                    Vec2::new(12863., -7034.),
                    crate::planet_scale::planet_direction_to_local(Vec3::Y),
                    crate::planet_scale::planet_direction_to_local(Vec3::NEG_Y),
                    crate::planet_scale::planet_direction_to_local(Vec3::NEG_X),
                ] {
                    let frame = tangent_frame(xz);
                    let up = crate::planet_scale::local_to_planet_direction(xz.x, xz.y);
                    assert!((frame * Vec3::Y).distance(up) < 1e-5);
                    let q = ship_quat(0.85, -0.54, 1.13);
                    let (yaw, pitch, roll) = (frame * q).to_euler(EulerRot::YXZ);
                    let recovered = frame.inverse() * ship_quat(yaw, pitch, roll);
                    assert!(q.dot(recovered).abs() > 0.99999);
                    let ship = Vec3::new(xz.x, y, xz.y);
                    let orbit = up * (pd.radius + (y - data::SEA_Y) * s);
                    for distance in [0., 11., 60.] {
                        let offset = q * Vec3::Z * distance;
                        let eye = ship + offset;
                        let globe = local_sphere(eye, ship);
                        let ray = frame * (eye - globe.truncate()) / globe.w;
                        let chase = frame * offset;
                        let center = orbital_shift(orbit, pd.radius, chase, s);
                        assert!(ray.distance((orbit + chase - center) / pd.radius) < 0.00001);
                    }
                }
            }
        }
    }

    #[test]
    fn near_surface_throttle_matches_both_flight_scales() {
        use crate::space::{EXIT_Y, PULSE_SPEED, orbital_limit, voxel_scale};
        for pd in data::DEFAULT_PLANETS {
            for boost in [true, false] {
                let s = voxel_scale(pd);
                let d = pd.radius + (EXIT_Y - data::SEA_Y) * s;
                let launch = crate::planet_scale::atmospheric_max_speed(EXIT_Y, boost) * s;
                let mut last = orbital_limit(pd, d, boost, PULSE_SPEED);
                assert!((last - launch).abs() < 0.0001);
                for i in 1..=100 {
                    let next =
                        orbital_limit(pd, d + pd.radius * i as f32 / 100., boost, PULSE_SPEED);
                    assert!(next >= last - 0.001);
                    last = next;
                }
                assert_eq!(last, PULSE_SPEED);
            }
        }
    }

    #[test]
    fn orbital_relief_tracks_the_voxel_sea_level() {
        let g = WorldGen::new(11, data::biome_by_key("lush"));
        let map = texture("lush", 11, &g, 128).data.unwrap();
        for y in 8..56 {
            for x in 4..124 {
                let lon = PI - TAU * x as f32 / 127.;
                let lat = FRAC_PI_2 - PI * y as f32 / 63.;
                let d = Vec3::new(lon.cos() * lat.cos(), lat.sin(), lon.sin() * lat.cos());
                let p = crate::planet_scale::surface_coordinates(d.as_dvec3()).floor();
                let (height, _) = g.column(p.x as f32, p.y as f32);
                assert_eq!(map[(y * 128 + x) * 4 + 3] < 128, height < g.sea());
            }
        }
    }

    #[test]
    fn orbit_bake_has_fixed_budget_and_never_installs_chunks() {
        let w = crate::world::World::new(11, "lush", 4);
        let image = texture("lush", w.seed, &w.g, MAP_WIDTH);
        let bytes = image.data.unwrap().len();
        assert_eq!(bytes, 2796200);
        assert_eq!(w.gen_count, 0);
        assert!(w.chunks.is_empty());
    }
    #[test]
    fn tangent_tile_inverts_through_every_chart_and_pole() {
        let world = crate::world::World::new(11, "lush", 4);
        for n in [
            Vec3::X,
            Vec3::NEG_X,
            Vec3::Y,
            Vec3::NEG_Y,
            Vec3::Z,
            Vec3::NEG_Z,
            Vec3::ONE.normalize(),
        ] {
            let tile = Patch::new(n);
            assert!(tile.covers(n));
            let map = projected("lush", 11, &world.g, 32, Some(tile));
            assert_eq!(map.texture_descriptor.mip_level_count, 6);
            let data = map.data.unwrap();
            assert_eq!(data.len(), 5460);
            for x in 0..32 {
                for y in 0..32 {
                    let u = x as f32 * 2. / 31. - 1.;
                    let v = y as f32 * 2. / 31. - 1.;
                    let d = tile.normal(u, v);
                    let scale = d.dot(tile.center) * EXTENT;
                    assert!((d.dot(tile.east) / scale - u).abs() < 1e-5);
                    assert!((d.dot(tile.center.cross(tile.east)) / scale - v).abs() < 1e-5);
                    let p = crate::cube::coordinates(d.as_dvec3()).floor();
                    let (h, _) = world.g.column(p.x as f32, p.y as f32);
                    assert_eq!(data[(y * 32 + x) * 4 + 3] < 128, h < world.g.sea());
                }
            }
        }
        assert!(world.chunks.is_empty());
    }
    #[test]
    fn weather_lut_wraps_between_z_slices() {
        let bytes = noise_lut(11).data.unwrap();
        for i in 0..65536 {
            let next = ((i / 256 + 17) % 256) * 256 + ((i % 256 + 37) % 256);
            assert_eq!(bytes[2 * i + 1], bytes[2 * next]);
        }
    }
    #[test]
    fn coherent_orbits_close_the_meridian() {
        const WIDTH: usize = 128;
        let image = texture(
            "lush",
            11,
            &WorldGen::new(11, data::biome_by_key("lush")),
            WIDTH,
        );
        assert_eq!(image.texture_descriptor.mip_level_count, WIDTH.ilog2());
        let data = image.data.unwrap();
        assert_eq!(
            data.len(),
            (0..WIDTH.ilog2())
                .map(|shift| (WIDTH >> shift).pow(2) * 2)
                .sum::<usize>()
        );
        let bytes = &data[..WIDTH * WIDTH * 2];
        for row in bytes.as_chunks::<{ WIDTH * 4 }>().0.iter() {
            for i in 0..3 {
                assert!(row[i].abs_diff(row[row.len() - 4 + i]) <= 1);
            }
        }
        assert_ne!(
            data,
            texture(
                "lush",
                12,
                &WorldGen::new(12, data::biome_by_key("lush")),
                WIDTH
            )
            .data
            .unwrap()
        );
        let ocean = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[2] > p[1])
            .count();
        assert!(ocean > WIDTH && ocean < WIDTH * WIDTH / 2 - WIDTH);
    }
}

#[cfg(test)]
mod accuracy;
