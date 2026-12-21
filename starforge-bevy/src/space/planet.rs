//! Bake equirectangular albedo away from the flight thread. The task belongs
//! to its planet root, so warping cannot install an old map on a new planet.
use super::{PlanetDef, SphereFade, VoxelWorld};
use crate::{
    data,
    planet_scale::{PLANET_SCALE, smoothstep},
    rng::Noise2,
    world::WorldGen,
};
use bevy::{
    prelude::*,
    tasks::{AsyncComputeTaskPool, Task, futures::check_ready},
};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

#[derive(Component)]
pub(super) struct PendingMap(Task<Image>);

pub(super) fn spawn(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    pd: &PlanetDef,
    galaxy: u32,
    sample: Option<&VoxelWorld>,
) -> Entity {
    let terrain = sample.map(|w| w.g.clone());
    let key = pd.biome;
    let seed = galaxy ^ (pd.id as u32).wrapping_mul(0x77af_1385);
    let width = if sample.is_some() || (galaxy == data::HOME_GALAXY_SEED && pd.id == 0) {
        1024
    } else {
        512
    };
    let task = AsyncComputeTaskPool::get()
        .spawn(async move { texture(key, seed, terrain.as_deref(), width) });
    // Bevy UV spheres point north along Z and increase U toward +Y.
    // This turns north onto +Y and aligns U=.5 with longitude 0 (+X).
    let rotation = Quat::from_rotation_y(PI) * Quat::from_rotation_x(-FRAC_PI_2);
    let mesh = Sphere::new(pd.radius).mesh().uv(96, 48);
    commands
        .spawn((
            Mesh3d(meshes.add(mesh)),
            Transform::from_translation(Vec3::from(pd.pos)).with_rotation(rotation),
            PendingMap(task),
            crate::InGame,
        ))
        .id()
}

pub(super) fn finish_maps(
    mut commands: Commands,
    mut tasks: Query<(Entity, &mut PendingMap)>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    for (entity, mut task) in &mut tasks {
        let Some(image) = check_ready(&mut task.0) else {
            continue;
        };
        let mat = materials.add(StandardMaterial {
            base_color_texture: Some(images.add(image)),
            // Keep highlight room for the ice caps under direct stellar light.
            base_color: Color::srgba(0.56, 0.65, 0.78, 0.),
            reflectance: 0.12,
            fog_enabled: false,
            perceptual_roughness: 0.94,
            alpha_mode: AlphaMode::Blend,
            ..default()
        });
        commands
            .entity(entity)
            .remove::<PendingMap>()
            .insert((MeshMaterial3d(mat.clone()), SphereFade { mat, t: 0. }));
    }
}

fn rgb(color: u32) -> Vec3 {
    Vec3::new(
        ((color >> 16) & 255) as f32,
        ((color >> 8) & 255) as f32,
        (color & 255) as f32,
    )
}

fn texture(key: &str, seed: u32, terrain: Option<&WorldGen>, w: usize) -> Image {
    let h = w / 2;
    let mut bytes = Vec::with_capacity(w * h * 4);
    let b = data::biome_by_key(key);
    let (land, sea) = match key {
        "lush" => (rgb(0x4c9363), rgb(0x194996)),
        "ocean" => (rgb(0x398f65), rgb(0x15548a)),
        _ => (rgb(b.tint), rgb(b.water_tint)),
    };
    let noise = Noise2::new(seed);
    let waterline = match key {
        "ocean" => 0.12,
        "lush" => 0.055,
        "desert" | "volcanic" | "ferrous" | "ashen" => -0.23,
        _ => -0.025,
    };
    let longitudes: Vec<_> = (0..w)
        .map(|x| {
            let lon = PI - TAU * x as f32 / (w - 1) as f32;
            (lon, lon.sin_cos())
        })
        .collect();
    for y in 0..h {
        let lat = FRAC_PI_2 - PI * y as f32 / (h - 1) as f32;
        let (s, c) = lat.sin_cos();
        let wz = (lat * PLANET_SCALE.local_planet_radius).floor();
        for &(lon, (sl, cl)) in &longitudes {
            let (x, z) = (cl * c, sl * c);
            // Two tilted projections keep polar detail continuous without
            // mirroring opposite hemispheres or pinching the meridian.
            let drift = noise.n2(3. * x + s, 3. * z - 1.3 * s);
            let shelf = noise.fbm2(2.1 * x + z + drift, 2.2 * s + 0.4 * z, 5, 2.12, 0.54);
            let detail = noise.fbm2(9. * z - 2. * s, 10. * x + 5. * s, 3, 2.11, 0.56);
            let mut level = 0.77 * shelf + 0.23 * detail - waterline;
            let mut cover = land;
            if let Some(g) = terrain {
                let wx = (lon * PLANET_SCALE.local_planet_radius).floor();
                let (h, sub) = g.column(wx, wz);
                let local = (h - g.sea()) as f32;
                // Keep a coherent continental silhouette. Sample voxel
                // relief and substrate for inland shading and coastal detail.
                let weight = smoothstep(0., 0.13, PI - lon.abs()) * smoothstep(0., 0.12, c);
                level += weight * (local / 600.).clamp(-0.016, 0.016);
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
                        "snow" | "ice" => 0xc2deee,
                        "basalt" | "ash" | "stone" => 0x746e72,
                        "obsidian" => 0x453f5a,
                        "murk" => 0x59764f,
                        "redmoss" => 0xad5048,
                        _ => b.tint,
                    };
                    cover = cover.lerp(rgb(soil), 0.24 * weight);
                }
            }
            let ridge = (1. - (detail * 3.4).abs()).max(0.);
            let mut color = if level < 0. && !b.dry {
                let shallow = smoothstep(-0.28, 0., level);
                let reef = smoothstep(-0.065, 0., level);
                (sea * (0.52 + shallow * 0.43 + 0.11 * detail)).lerp(rgb(0x37afb8), 0.72 * reef)
            } else {
                let rock = cover.lerp(rgb(0x96775d), 0.66);
                let cliffs = smoothstep(0.07, 0.27, level) * ridge;
                let mut terrain_color = cover.lerp(rock, cliffs)
                    * (0.77 + 0.25 * drift + 0.31 * detail + 0.28 * cliffs);
                if !b.dry && level < 0.009 {
                    terrain_color = rgb(0xb2a780).lerp(terrain_color, level / 0.009);
                }
                terrain_color
            };
            if !matches!(key, "volcanic" | "desert" | "ashen") {
                let cap = smoothstep(0.86, 0.97, s.abs() + drift * 0.085);
                color = color.lerp(rgb(0xe4f2ff), cap);
            }
            let pixel = color.clamp(Vec3::ZERO, Vec3::splat(255.));
            bytes.extend([pixel.x as u8, pixel.y as u8, pixel.z as u8, 255]);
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
    let mut offset = 0;
    let pixels = image.data.as_mut().expect("orbital albedo");
    pixels.reserve(pixels.len() / 3);
    while width > 2 {
        let next = pixels.len();
        for row in 0..width / 4 {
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
                pixels.push(255);
            }
        }
        width /= 2;
        offset = next;
        image.texture_descriptor.mip_level_count += 1;
    }
    image.sampler = bevy::image::ImageSampler::linear();
    let sampler = image.sampler.get_or_init_descriptor();
    sampler.mipmap_filter = bevy::image::ImageFilterMode::Linear;
    sampler.address_mode_u = bevy::image::ImageAddressMode::Repeat;
    image
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn coherent_orbits_close_the_meridian() {
        const WIDTH: usize = 128;
        let image = texture("lush", 11, None, WIDTH);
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
        assert_ne!(data, texture("lush", 12, None, WIDTH).data.unwrap());
        let ocean = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[2] > p[1])
            .count();
        assert!(ocean > WIDTH && ocean < WIDTH * WIDTH / 2 - WIDTH);
    }
}
