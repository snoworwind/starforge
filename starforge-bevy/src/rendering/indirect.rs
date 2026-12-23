//! Local voxel light transport. Sample loaded chunks on the main thread, then
//! solve in a worker and publish a six-lobe Bevy irradiance volume.
use crate::{
    data::{CHUNK, WORLD_H, block_by_id, ids},
    visual::{CelestialLighting, VisualFrame},
    world::{World as Terrain, lidx},
};
use bevy::{
    asset::RenderAssetUsages,
    light::{FogVolume, IrradianceVolume},
    prelude::*,
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
    tasks::{AsyncComputeTaskPool, Task, futures::check_ready},
};

const UNKNOWN: u8 = u8::MAX;
const N: usize = 28;
const AREA: usize = N * N;
const LEN: usize = AREA * N;
const STRIDES: [isize; 6] = [
    1,
    -1,
    N as isize,
    -(N as isize),
    AREA as isize,
    -(AREA as isize),
];
const DIR: [Vec3; 6] = [
    Vec3::X,
    Vec3::NEG_X,
    Vec3::Y,
    Vec3::NEG_Y,
    Vec3::Z,
    Vec3::NEG_Z,
];

fn index(x: usize, y: usize, z: usize) -> usize {
    x + y * N + z * AREA
}

fn snapshot(world: &Terrain, origin: IVec3) -> Vec<u8> {
    // Unknown columns are closed to sunlight until their chunk arrives.
    let mut cells = vec![UNKNOWN; LEN];
    for z in 0..N {
        for x in 0..N {
            let wx = origin.x + x as i32;
            let wz = origin.z + z as i32;
            let Some(chunk) = world.get_chunk(wx.div_euclid(CHUNK), wz.div_euclid(CHUNK)) else {
                continue;
            };
            for y in 0..N {
                let wy = origin.y + y as i32;
                if wy >= 0 {
                    cells[index(x, y, z)] =
                        chunk.cell(lidx(wx.rem_euclid(CHUNK), wy, wz.rem_euclid(CHUNK)));
                }
            }
        }
    }
    cells
}

fn albedo(id: u8) -> Vec3 {
    match id {
        UNKNOWN => Vec3::ZERO,
        ids::GRASS | ids::LEAVES => Vec3::new(0.23, 0.46, 0.10),
        ids::SAND | ids::SANDSTONE => Vec3::new(0.76, 0.57, 0.30),
        ids::DIRT | ids::LOG | ids::PLANKS => Vec3::new(0.40, 0.19, 0.065),
        ids::SNOW | ids::ICE => Vec3::new(0.66, 0.78, 0.88),
        _ => Vec3::splat(0.32),
    }
}

fn emission(id: u8) -> Vec3 {
    match id {
        ids::LAMP => Vec3::new(1., 0.52, 0.17),
        ids::CRYSTAL_LAMP => Vec3::new(0.18, 0.72, 1.),
        ids::CRYSTAL => Vec3::new(0.04, 0.36, 0.32),
        ids::GLOW_SHROOM => Vec3::new(0.04, 0.30, 0.13),
        _ => Vec3::ZERO,
    }
}

fn blocked(id: u8) -> bool {
    if id == UNKNOWN {
        return true;
    }
    let b = block_by_id(id);
    b.solid && !b.transparent
}

// March from the receiving air cell towards the sun, stopping at the
// boundary of the local field. Half-voxel steps catch thin roofs.
fn sun_visible(cells: &[u8], i: usize, sun: Vec3) -> bool {
    if sun.y <= 0.0 {
        return false;
    }
    let mut p =
        Vec3::new((i % N) as f32, ((i / N) % N) as f32, (i / AREA) as f32) + Vec3::splat(0.5);
    for _ in 0..(4 * N) {
        p += sun * 0.5;
        if p.min_element() < 0. || p.max_element() >= N as f32 {
            return true;
        }
        if blocked(cells[index(p.x as usize, p.y as usize, p.z as usize)]) {
            return false;
        }
    }
    false
}

// Bevy stores +/- directions in two Y rows and XYZ axes in three Z slabs.
fn texel(i: usize, face: usize) -> usize {
    4 * (i % AREA + face % 2 * AREA + (i / AREA + face / 2 * N) * 2 * AREA)
}

fn solve(cells: Vec<u8>, sun: Vec3, solar: Vec3, lamps: f32) -> Vec<u8> {
    let mut air = Vec::new();
    let mut injection = vec![Vec3::ZERO; LEN];
    for z in 1..N - 1 {
        for y in 1..N - 1 {
            for x in 1..N - 1 {
                let i = index(x, y, z);
                if blocked(cells[i]) {
                    continue;
                }
                air.push(i);
                let mut reflected = Vec3::ZERO;
                for (face, step) in STRIDES.iter().enumerate() {
                    let id = cells[i.wrapping_add_signed(*step)];
                    injection[i] += emission(id) * lamps;
                    if blocked(id) {
                        reflected += albedo(id) * (-DIR[face].dot(sun)).max(0.);
                    }
                }
                if reflected.max_element() > 0.
                    && solar.max_element() > 0.
                    && sun_visible(&cells, i, sun)
                {
                    injection[i] += reflected * solar;
                }
            }
        }
    }
    // Fixed source Jacobi diffusion through open voxels. Solid neighbours
    // contribute zero; never renormalize at walls (would trap energy).
    let mut light = injection.clone();
    let mut next = vec![Vec3::ZERO; LEN];
    for _ in 0..5 {
        for &i in &air {
            let mut sum = Vec3::ZERO;
            for step in STRIDES {
                sum += light[i.wrapping_add_signed(step)];
            }
            next[i] = injection[i] + sum * (0.78 / 6.);
        }
        std::mem::swap(&mut light, &mut next);
    }
    let mut bytes = vec![0u8; LEN * 6 * 4];
    for &i in &air {
        let edge = (i % N)
            .min(i / N % N)
            .min(i / AREA)
            .min(N - 1 - i % N)
            .min(N - 1 - i / N % N)
            .min(N - 1 - i / AREA);
        let fade = (edge as f32 / 4.).min(1.);
        for (face, step) in STRIDES.iter().enumerate() {
            let j = i.wrapping_add_signed(*step);
            // Injection lives in the air cell touching a solid emitter.
            // A forward tap must not outweigh that cell at the next sample.
            let value = (light[i] * 0.72 + light[j] * 0.28) * fade;
            let offset = texel(i, face);
            for c in 0..3 {
                bytes[offset + c] = (value[c] * 255.).round() as u8;
            }
            bytes[offset + 3] = 255;
        }
    }
    bytes
}

#[derive(Component)]
pub(super) struct LocalFog;
#[derive(Component)]
pub(super) struct Bounce;
#[derive(Default)]
pub(super) struct Bake {
    epoch: u64,
    timer: f32,
    task: Option<Task<(IVec3, Vec<u8>)>>,
}

pub(super) fn update(
    mut initial: ResMut<super::InitialBouncePending>,
    mut commands: Commands,
    world: Option<Res<Terrain>>,
    frame: Res<VisualFrame>,
    sky: Res<CelestialLighting>,
    caps: Res<crate::visual::RenderCapabilities>,
    device: Option<Res<bevy::render::renderer::RenderDevice>>,
    mode: Res<crate::space::FlightMode>,
    time: Res<Time>,
    mut bake: Local<Bake>,
    mut images: ResMut<Assets<Image>>,
    probe: Option<Res<super::LightingProbe>>,
    mut volumes: Query<(Entity, &IrradianceVolume, &mut Transform), With<Bounce>>,
    mut fog: Query<(Entity, &mut FogVolume, &mut Transform), (With<LocalFog>, Without<Bounce>)>,
) {
    initial.0 = false;
    let active = mode.ground_scene()
        && caps.hdr_supported()
        && caps.depth_supported()
        && world.is_some()
        && frame.eye.y < WORLD_H as f32 + N as f32
        && probe.as_ref().is_none_or(|p| {
            matches!(
                p.mode,
                super::LightingProbeMode::Full | super::LightingProbeMode::Overcast
            )
        });
    if !active || bake.epoch != frame.world_epoch {
        *bake = Bake {
            epoch: frame.world_epoch,
            ..default()
        };
        for (e, _, _) in &volumes {
            commands.entity(e).despawn();
        }
        for (e, _, _) in &fog {
            commands.entity(e).despawn();
        }
        return;
    }
    let Some(world) = world else { return };
    // An eye-centred, optically thin medium. Bevy samples the directional
    // shadow cascades at each step. Keep its ambient contribution zero.
    let sun = sky.to_sun_direction;
    let low = 1. - sun.y.clamp(0., 1.);
    let density = (0.00038 + 0.00072 * low) * (sky.cloud_energy() * 10.).min(1.);
    let transform = Transform::from_translation(frame.eye).with_scale(Vec3::splat(112.));
    // At zero density both extinction and in-scattering are exactly zero.
    // Remove only this volume, never short-circuit the irradiance bake below.
    if density == 0.0 {
        for (entity, _, _) in &fog {
            commands.entity(entity).despawn();
        }
    } else if let Ok((_, mut volume, mut tf)) = fog.single_mut() {
        volume.density_factor = density;
        *tf = transform;
    } else {
        commands.spawn((
            LocalFog,
            crate::InGame,
            transform,
            FogVolume {
                density_factor: density,
                scattering: 0.62,
                absorption: 0.18,
                scattering_asymmetry: 0.58,
                light_tint: Color::srgb(1., 0.94, 0.84),
                ..default()
            },
        ));
    }
    // Bevy 0.20 uses the clustered light-probe iterator on this path.
    if !device.is_some_and(|d| d.limits().max_storage_buffers_per_shader_stage >= 3)
        || caps.limits.max_texture_dimension_3d < (3 * N) as u32
    {
        return;
    }
    initial.0 = volumes.is_empty();
    if let Some((center, bytes)) = bake.task.as_mut().and_then(check_ready) {
        bake.task = None;
        if (center.as_vec3() - frame.eye).abs().max_element() < N as f32 * 0.5 {
            let transform =
                Transform::from_translation(center.as_vec3()).with_scale(Vec3::splat(N as f32));
            if let Ok((_, volume, mut tf)) = volumes.single_mut() {
                if let Some(mut image) = images.get_mut(&volume.voxels) {
                    image.data = Some(bytes);
                }
                *tf = transform;
            } else {
                let image = Image::new(
                    Extent3d {
                        width: N as u32,
                        height: (N * 2) as u32,
                        depth_or_array_layers: (N * 3) as u32,
                    },
                    TextureDimension::D3,
                    bytes,
                    TextureFormat::Rgba8Unorm,
                    RenderAssetUsages::default(),
                );
                commands.spawn((
                    Bounce,
                    crate::InGame,
                    transform,
                    IrradianceVolume {
                        voxels: images.add(image),
                        intensity: 3400.,
                        ..default()
                    },
                ));
            }
        }
    }
    bake.timer -= time.delta_secs();
    if bake.timer > 0. || bake.task.is_some() {
        return;
    }
    bake.timer = 0.20;
    let center = frame.eye.round().as_ivec3();
    let cells = snapshot(&world, center - IVec3::splat(N as i32 / 2));
    let color = sky.sun_color;
    let solar = Vec3::new(color.red, color.green, color.blue) * sky.cloud_energy() * 0.94;
    let lamps = (0.085
        / (bevy::camera::Exposure {
            ev100: sky.exposure_ev100,
        }
        .exposure()
            * 3400.))
        .clamp(0., 0.42);
    bake.task = Some(
        AsyncComputeTaskPool::get().spawn(async move { (center, solve(cells, sun, solar, lamps)) }),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atlas_packs_all_six_directions_without_overlap() {
        let mut seen = vec![false; LEN * 6];
        for i in 0..LEN {
            for f in 0..6 {
                let cell = texel(i, f) / 4;
                assert!(!seen[cell]);
                seen[cell] = true;
            }
        }
    }

    #[test]
    fn roofs_and_unknown_cells_block_sun() {
        let mut cells = vec![ids::AIR; LEN];
        let i = index(12, 12, 12);
        assert!(sun_visible(&cells, i, Vec3::Y));
        assert!(!sun_visible(&cells, i, Vec3::NEG_Y));
        for roof in [ids::STONE, UNKNOWN] {
            cells[i + 2 * N] = roof;
            assert!(!sun_visible(&cells, i, Vec3::Y));
        }
        assert_eq!(albedo(UNKNOWN), Vec3::ZERO);
    }

    #[test]
    fn lamp_bounce_attenuates_and_stops_at_a_wall() {
        let mut cells = vec![ids::AIR; LEN];
        cells[index(12, 12, 12)] = ids::LAMP;
        for y in 0..N {
            for z in 0..N {
                cells[index(14, y, z)] = ids::STONE;
            }
        }
        let volume = solve(cells, Vec3::NEG_Y, Vec3::ZERO, 0.4);
        let red = |x| volume[texel(index(x, 12, 12), 0)];
        assert!(red(11) > red(10) && red(10) > 0);
        assert!(red(13) > 0);
        assert_eq!(red(15), 0);
    }
}
