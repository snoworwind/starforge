//! Planet-fixed volumetric weather for suborbital flight and walking.
//! The inverted proxy covers the view. Actual boundaries and optical paths
//! are intersections with concentric spheres in metres in low_clouds.wesl.
use super::{GameState, Passport, Position, nav, sky};
use bevy::{
    asset::RenderAssetUsages,
    core_pipeline::prepass::DepthPrepass,
    image::{ImageAddressMode, ImageFilterMode, ImageSampler, TextureError},
    light::{NotShadowCaster, NotShadowReceiver},
    prelude::*,
    render::render_resource::{AsBindGroup, Extent3d, ShaderType, TextureDimension, TextureFormat},
    shader::ShaderRef,
    transform::TransformSystems,
};
use std::sync::{Arc, OnceLock};

pub(super) fn install(app: &mut App) {
    app.add_plugins(MaterialPlugin::<Deck>::default())
        .add_systems(OnEnter(GameState::Voyage), spawn.after(super::scene::enter))
        .add_systems(
            PostUpdate,
            update
                .before(TransformSystems::Propagate)
                .run_if(in_state(GameState::Voyage)),
        );
}

#[derive(Clone, Copy, Debug, Default, ShaderType)]
struct Weather {
    shell: Vec4,       // radius, observer altitude, cloud base, top
    shape: Vec4,       // coverage threshold, extinction / m, bank width, billow width
    sun: Vec4,         // local direction, inverse body radius
    direct: Vec4,      // overhead sunlight colour, max view samples
    dusk: Vec4,        // grazing sunlight colour, inverse atmospheric scale
    ambient: Vec4,     // diffuse fill, distance falloff
    horizon: Vec4,     // local haze, visibility fade at orbital handover
    rotation: Vec4,    // east/up/south to body-fixed
    wind: Vec4,        // independent periodic offsets for map and volume
    circulation: Vec4, // slow synoptic and planetary drift, Earth fronts
    jump: Vec4,        // extinction of the exterior, progress
    to_hull: Vec4,
    sampling: Vec4, // initial spacing, vertical attenuation, texels / m, load pressure
    optics: Vec4,   // local dimming, inverse thickness, optical depth, solar depression
    occultor: Vec4,
    solar_disc: Vec4,
}

#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
struct Deck {
    #[uniform(0)]
    weather: Weather,
    #[texture(1)]
    #[sampler(2)]
    banks: Handle<Image>,
    #[texture(3, dimension = "3d")]
    #[sampler(4)]
    billows: Handle<Image>,
}

impl Material for Deck {
    fn fragment_shader() -> ShaderRef {
        "voyage/sky/low_clouds.wesl".into()
    }
    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Premultiplied
    }
    fn depth_bias(&self) -> f32 {
        // Keep the ship's glass, engine plume and gate in front of the deck.
        -20_000.
    }
    fn enable_prepass() -> bool {
        false
    }
    fn enable_shadows() -> bool {
        false
    }
}

fn repeat() -> ImageSampler {
    let mut sampler = ImageSampler::linear();
    let d = sampler.get_or_init_descriptor();
    d.address_mode_u = ImageAddressMode::Repeat;
    d.address_mode_v = ImageAddressMode::Repeat;
    d.address_mode_w = ImageAddressMode::Repeat;
    sampler
}

mod erosion;

// Periodic three-dimensional turbulence. Four bands of smooth value noise
// are combined once on an asset worker. The GPU needs only one linear tap.
const SIDE: usize = 64;
pub(super) fn billows() -> Vec<u8> {
    let mut values = vec![0f32; SIDE.pow(3)];
    let mut seed = 0x4a83c9b5u32;
    for (period, gain) in [(4, 0.48), (8, 0.27), (16, 0.16), (32, 0.09)] {
        let stride = SIDE / period;
        let lattice: Vec<_> = (0..period.pow(3))
            .map(|_| {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                (seed as f32 / u32::MAX as f32 - 0.5) * gain
            })
            .collect();
        let axis: [_; SIDE] = std::array::from_fn(|i| {
            let t = (i % stride) as f32 / stride as f32;
            (i / stride, (i / stride + 1) % period, t * t * (3. - 2. * t))
        });
        for (z, slice) in values
            .as_chunks_mut::<{ SIDE * SIDE }>()
            .0
            .iter_mut()
            .enumerate()
        {
            let (z0, z1, tz) = axis[z];
            for (y, row) in slice.as_chunks_mut::<SIDE>().0.iter_mut().enumerate() {
                let (y0, y1, ty) = axis[y];
                let a: [_; SIDE] = std::array::from_fn(|x| {
                    let at = |z: usize| {
                        let idx = z * period * period + x % period;
                        lattice[idx + y0 * period].lerp(lattice[idx + y1 * period], ty)
                    };
                    at(z0).lerp(at(z1), tz)
                });
                for (i, sample) in row.iter_mut().enumerate() {
                    let (x0, x1, tx) = axis[i];
                    *sample += a[x0].lerp(a[x1], tx);
                }
            }
        }
    }
    values
        .into_iter()
        .map(|v| (128. + 408. * v) as u8)
        .collect()
}

// The weather projection amplifies a single 8-bit interpolation step
// into kilometres of horizontal displacement. Some drivers quantize
// filtered UNORM samples to that precision. Store the same texels as
// half floats to keep the hardware trilinear path continuous.
fn weather_volume(noise: &[u8], cells: &[f32]) -> Image {
    let lut: [_; 256] = std::array::from_fn(|i| half::f16::from_f32(i as f32 / 255.).to_le_bytes());
    // Preserve the original R field in both passes. The local Earth
    // shader also reads subcell erosion from G without another lookup.

    let mut pixels = Vec::with_capacity(4 * cells.len());
    for (&v, &cell) in noise.iter().zip(cells) {
        pixels.extend_from_slice(&lut[v as usize]);
        pixels.extend_from_slice(&half::f16::from_f32(cell).to_le_bytes());
    }
    let mut image = Image::new(
        Extent3d {
            width: SIDE as u32,
            height: SIDE as u32,
            depth_or_array_layers: SIDE as u32,
        },
        TextureDimension::D3,
        pixels,
        TextureFormat::Rg16Float,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.sampler = repeat();
    image
}

// One weather pyramid shared by the sky, globe and cloud pass. A pixel
// can span tens of kilometres in orbit, far beyond the 210 m base texel.
// Its channels encode moisture and erosion, not sRGB colours. Average
// their linear values so changing mip does not redefine cloud coverage.
fn bank_map(volume: &OnceLock<Vec<u8>>) -> Result<Image, TextureError> {
    let data = include_bytes!("../../assets/voyage/sky/banks.png");
    let mut image = super::planets::decode(data, "png", false, true)?;
    image.sampler = repeat();
    image.sampler.get_or_init_descriptor().mipmap_filter = ImageFilterMode::Linear;
    pack_fronts(&mut image, volume.get_or_init(billows));
    Ok(image)
}

// The distant globe can see this texture but not the 3D volume. Its
// weather_noise() reads two adjacent slices from unused alpha at mip 0.
// Give each slice a wrapped border for bilinear filtering. Leave all
// RGB channels and their mip chain untouched.
fn pack_fronts(map: &mut Image, noise: &[u8]) {
    assert_eq!((map.width(), map.height()), (1024, 1024));
    let pixels = map.data.as_mut().unwrap();
    for z in 0..SIDE {
        let corner = 128 * ((z / 8) * 1024 + z % 8);
        for y in 0..SIDE + 2 {
            let row = corner + y * 1024;
            let src = (z * SIDE + (y + SIDE - 1) % SIDE) * SIDE;
            for x in 0..SIDE + 2 {
                pixels[(row + x) * 4 + 3] = noise[src + (x + SIDE - 1) % SIDE];
            }
        }
    }
}

pub(super) fn banks(
    server: &AssetServer,
) -> (
    Handle<Image>,
    Handle<Image>,
    super::reflections::WeatherSource,
) {
    // The two workers may start in either order. Share generation only
    // for this voyage. The CPU reflection probe reuses the same 256 KiB.
    let volume = Arc::new(OnceLock::new());
    let shared = volume.clone();
    let source = super::reflections::WeatherSource::default();
    let probe = source.clone();
    // The same cellular field defines the visible and reflected bank.
    // Neither asset worker holds the lock while waiting for its sibling.
    let cells = Arc::new(OnceLock::new());
    let shared_cells = cells.clone();
    let map = server.add_async(async move {
        let image = bank_map(&shared)?;
        probe.publish(&image, shared, shared_cells.get_or_init(erosion::cells));
        Ok::<_, TextureError>(image)
    });
    let noise = server.add_async(async move {
        Ok::<_, TextureError>(weather_volume(
            volume.get_or_init(billows),
            cells.get_or_init(erosion::cells),
        ))
    });
    (map, noise, source)
}

fn spawn(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<Deck>>,
    scene: Res<super::scene::Scene>,
) {
    let deck = materials.add(Deck {
        weather: default(),
        banks: scene.weather.clone(),
        billows: scene.billows.clone(),
    });
    let mesh = Sphere::new(72.)
        .mesh()
        .ico(2)
        .unwrap()
        .with_inverted_winding()
        .unwrap();
    commands.spawn((
        Name::new("Sol troposphere"),
        Mesh3d(meshes.add(mesh)),
        MeshMaterial3d(deck),
        Visibility::Hidden,
        NotShadowCaster,
        NotShadowReceiver,
        DespawnOnExit(GameState::Voyage),
    ));
}

// Keep one volume for the entire piloted range (12 Earth radii) and
// the standard orbital view. Only fade on interplanetary transfers.
const EARTH_WEATHER_LIMIT: f32 = 132_000_000.;

pub(super) fn local_weather(body: usize, altitude: f32) -> f32 {
    let (high, low): (f32, f32) = match body {
        2 => (EARTH_WEATHER_LIMIT, 80_000_000.),
        1 => (235_000., 68_000.),
        4 => (150_000., 40_000.),
        _ => return 0.,
    };
    let t = ((high / altitude.max(low)).ln() / (high / low).ln()).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

#[cfg(test)]
fn weather(p: Position, seconds: f64) -> Option<Weather> {
    sampled_weather(p, seconds, 0.)
}

// Reduce UTC before dividing to keep sub-frame motion near a period
// boundary, including before the epoch. The noise volume repeats.
pub(super) fn wind_phase(seconds: f64, period: i32) -> f32 {
    let span = f64::from(period);
    (seconds.rem_euclid(span) / span) as f32
}

fn sampled_weather(p: Position, seconds: f64, pressure: f32) -> Option<Weather> {
    let altitude = p.altitude as f32;
    let opacity = local_weather(p.body, altitude);
    if opacity <= 0. {
        return None;
    }
    let (base, top, shape, noon, dusk, ambient, samples, distance) = match p.body {
        1 => (
            46_000.,
            60_500.,
            Vec4::new(0.245, 0.00089, 378_000., 68_000.),
            Vec3::new(1.21, 0.94, 0.52),
            Vec3::new(1.11, 0.43, 0.1),
            Vec3::new(0.42, 0.27, 0.106),
            22.,
            112_000.,
        ),
        // Most cumuli sit below the 6269 m Himalayan site. The moistest
        // columns build towers high enough to rise above it.
        2 => (
            2_050.,
            10_400.,
            Vec4::new(0.545, 0.00106, 215_000., 14_300.),
            Vec3::new(1.15, 1.09, 0.99),
            Vec3::new(1.3, 0.49, 0.185),
            Vec3::new(0.215, 0.295, 0.425),
            44.,
            123_000.,
        ),
        4 => (
            6_500.,
            24_000.,
            Vec4::new(0.4, 0.000018, 297_000., 76_000.),
            Vec3::new(0.93, 0.49, 0.23),
            Vec3::new(0.55, 0.62, 0.71),
            Vec3::new(0.24, 0.145, 0.096),
            10.,
            132_000.,
        ),
        _ => return None,
    };
    let frame = p.frame();
    let sun = (frame.transpose() * nav::sun(p.body, seconds)).as_vec3();
    let shadow = super::shadow::Shadow::new(p.body, seconds);
    let haze = sky::ambient_horizon(p, seconds, sun.y)
        .to_linear()
        .to_vec3();
    // A downward path from orbit traverses only a few scale heights of
    // actual air. Vacuum beyond the atmosphere contributes no extra haze.
    let scale = sky::atmosphere(p.body)?.scale;
    let layers = ((altitude - (base + top) * 0.5) / scale).max(0.);
    let air = if layers > 0.001 {
        -(-layers).exp_m1() / layers
    } else {
        1.
    };
    // The step widths grow smoothly with altitude. Near-field clouds get
    // denser integration while the orbital pass avoids subpixel sampling.
    let far = ((altitude - top) / 360_000.).clamp(0., 1.);
    let far = far * far * (3. - 2. * far);
    let count = samples * (1. - 0.39 * far);
    // Changing the sample lattice as GPU load fluctuates makes static
    // clouds boil. Only relax secondary lighting and erosion fetches.
    let first = distance * 1.12 * 0.128 / (1.128_f32.powf(count) - 1.);
    let sampling = Vec4::new(first, air, 1024. / shape.z, pressure);
    // Evaluate the solar horizon at representative cloud height. In
    // factored form the sine of its depression is accurate even near
    // sea level, where 1 - (radius / observer_radius)^2 loses precision.
    let thickness = top - base;
    let height = base + 0.32 * thickness;
    let radius = p.radius() as f32;
    let depression = (height * (2. * radius + height)).sqrt() / (radius + height);
    let optics = Vec4::new(0., thickness.recip(), shape.y * thickness, depression);
    let phase = |period| wind_phase(seconds, period);
    Some(Weather {
        shell: Vec4::new(radius, altitude, base, top),
        shape,
        sun: sun.extend(radius.recip()),
        direct: noon.extend(count.ceil()),
        dusk: dusk.extend(1. / scale),
        ambient: ambient.extend(distance),
        horizon: haze.extend(opacity),
        rotation: bevy::math::DQuat::from_mat3(&frame)
            .as_quat()
            .to_array()
            .into(),
        wind: Vec4::new(phase(9230), phase(25_390), phase(1650), phase(3270)),
        circulation: Vec4::new(
            phase(57_900),
            phase(112_000),
            phase(420_000),
            if p.body == 2 { 1. } else { 0. },
        ),
        jump: Vec4::ZERO,
        to_hull: Vec4::W,
        sampling,
        optics,
        occultor: shadow.occultor,
        solar_disc: shadow.solar_disc,
    })
}

fn update(
    pass: Res<Passport>,
    f: Res<super::Flight>,
    time: Res<Time<Real>>,
    settings: Res<crate::save::Settings>,
    quality: Res<crate::visual::ResolvedQuality>,
    capture: Option<Res<crate::visual::FixedCapture>>,
    mut pacing: Local<crate::visual::FramePacing>,
    ground: Res<super::terrain::Ground>,
    scene: Res<super::scene::Scene>,
    eye: Single<(&Transform, Has<DepthPrepass>), (With<Camera3d>, Without<MeshMaterial3d<Deck>>)>,
    mut decks: Query<(&MeshMaterial3d<Deck>, &mut Transform, &mut Visibility)>,
    mut materials: ResMut<Assets<Deck>>,
) {
    let mut conditions = if quality.clouds.effective {
        let adaptive = settings.adaptive_effects && capture.is_none() && f.arrival.is_none();
        let pressure = pacing.voyage_cloud_pressure(time.delta_secs(), adaptive);
        sampled_weather(ground.pads.eye(&pass.log), pass.log.utc, pressure)
    } else {
        None
    };
    if let Some(progress) = super::jump::visual_progress(&f) {
        let ship = pass.log.ship;
        let params = conditions.get_or_insert_with(Weather::default);
        params.jump = Vec4::new(super::jump::envelope(progress), progress, 0., 0.);
        params.to_hull = Quat::from_euler(EulerRot::YXZ, ship.yaw, ship.pitch, f.bank)
            .inverse()
            .to_array()
            .into();
    }
    if let Some(params) = &mut conditions {
        // Terrain in the depth prepass already receives this reduction
        // through the directional light. Only cast the residual shadow.
        params.optics.x = scene.cloud_shade;
    }
    for (handle, mut transform, mut visibility) in &mut decks {
        let Some(params) = conditions else {
            visibility.set_if_neq(Visibility::Hidden);
            continue;
        };
        visibility.set_if_neq(Visibility::Inherited);
        transform.translation = eye.0.translation;
        // Without a depth prepass the actual hull must occlude the proxy.
        // Allow the longest orbit arm plus stern and hot exhaust.
        transform.scale = Vec3::splat(if params.jump.x > 0. {
            480. / 72.
        } else if !eye.1 {
            (eye.0.translation.length() + 62.).max(72.) / 72.
        } else {
            1.
        });
        if let Some(mut material) = materials.get_mut(handle) {
            material.weather = params;
        }
    }
}

#[cfg(test)]
pub(super) fn probe_sample() -> super::reflections::WeatherSource {
    let volume = Arc::new(OnceLock::new());
    let map = bank_map(&volume).unwrap();
    let source = super::reflections::WeatherSource::default();
    source.publish(&map, volume, &erosion::cells());
    source
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weather_phase_is_periodic_on_both_sides_of_epoch() {
        for period in [
            7100, 17900, 9230, 25_390, 1650, 3270, 57_900, 112_000, 420_000,
        ] {
            let span = f64::from(period);
            assert_eq!(wind_phase(-0.25, period), wind_phase(span - 0.25, period));
            assert_eq!(
                wind_phase(1_000_000. * span + 0.125, period),
                wind_phase(0.125, period)
            );
        }
    }

    #[test]
    fn probe_weather_shares_the_loaded_volume_and_is_released_after_exit() {
        let volume = Arc::new(OnceLock::new());
        let weak = Arc::downgrade(&volume);
        let image = bank_map(&volume).unwrap();
        let source = super::super::reflections::WeatherSource::default();
        assert!(source.get().is_none());
        let cells = erosion::cells();
        // A failed asset must not poison the one-shot cache.
        source.publish(&image, volume.clone(), &cells[1..]);
        source.publish(&image, Arc::new(OnceLock::new()), &cells);
        assert!(source.get().is_none());
        source.publish(&image, volume, &cells);
        assert!(source.get().is_some());
        drop(image);
        assert!(weak.upgrade().is_some());
        drop(source);
        assert!(weak.upgrade().is_none());
    }

    #[test]
    fn weather_pyramid_wraps_and_averages_the_full_front() {
        let volume = OnceLock::new();
        let mut image = bank_map(&volume).unwrap();
        assert_eq!(image.texture_descriptor.mip_level_count, 11);
        let descriptor = image.sampler.get_or_init_descriptor();
        assert_eq!(descriptor.address_mode_u, ImageAddressMode::Repeat);
        assert_eq!(descriptor.address_mode_v, ImageAddressMode::Repeat);
        assert_eq!(descriptor.mipmap_filter, ImageFilterMode::Linear);
        let texels = image.data.unwrap();
        let noise = volume.into_inner().unwrap();
        for z in 0..SIDE {
            let u = (z % 8) * 128;
            let v = (z / 8) * 128;
            for (x, y) in [(0, 0), (1, 1), (32, 47), (64, 64), (65, 17), (41, 65)] {
                let i = ((v + y) * 1024 + u + x) * 4 + 3;
                let j = (z * 64 + (y + 63) % 64) * 64 + (x + 63) % 64;
                assert_eq!(texels[i], noise[j]);
            }
        }
        for i in 0..3 {
            let mean = texels[..1024 * 1024 * 4]
                .as_chunks::<4>()
                .0
                .iter()
                .map(|px| u32::from(px[i]))
                .sum::<u32>()
                / (1024 * 1024);
            assert!(mean.abs_diff(u32::from(texels[texels.len() - 4 + i])) < 4);
        }
    }

    #[test]
    fn shells_and_fades_are_in_metres() {
        for body in 0..9 {
            let mut p = Position::anchor(body);
            assert_eq!(weather(p, 0.).is_some(), body == 2);
            p.altitude = 0.;
            let Some(w) = weather(p, 0.) else {
                assert!(!matches!(body, 1 | 2 | 4));
                continue;
            };
            assert!(w.shell.z > 0. && w.shell.w > w.shell.z);
            let thickness = w.shell.w - w.shell.z;
            assert!((w.optics.y * thickness - 1.).abs() < 1e-6);
            assert!((w.optics.y * w.optics.z - w.shape.y).abs() < 1e-9);
            // A ray at this solar depression should graze the solid body.
            let cloud = f64::from(w.shell.x + w.shell.z) + 0.32 * f64::from(thickness);
            let closest = cloud * (1. - f64::from(w.optics.w).powi(2)).sqrt();
            assert!((closest - f64::from(w.shell.x)).abs() < 0.01);
            assert!(w.sun.truncate().is_normalized());
            assert!(w.direct.w <= 44.);
            if body == 2 {
                assert!(w.shell.z < 6269. && w.shell.w > 6269.);
            }
            let limit = match body {
                1 => 235_000.,
                4 => 150_000.,
                _ => f64::from(EARTH_WEATHER_LIMIT),
            };
            p.altitude = limit * 0.9999;
            assert!(weather(p, 0.).unwrap().horizon.w < 0.001);
            p.altitude = limit;
            assert!(weather(p, 0.).is_none());
        }
    }

    #[test]
    fn earth_weather_bridges_the_orbital_and_ground_views() {
        let mut p = Position::anchor(2);
        p.up = nav::normal(52.880, 134.847);
        p.east = nav::east(p.up);
        for h in [
            12. * p.radius(),
            4_600_000.,
            760_000.,
            290_000.,
            86_000.,
            3_000.,
            0.,
        ] {
            p.altitude = h;
            let w = weather(p, 0.).unwrap();
            assert_eq!(w.horizon.w, 1.);
            assert!((w.sampling.z * w.shape.z - 1024.).abs() < 0.001);
        }
    }

    #[test]
    fn sample_budget_tracks_height_and_reaches_the_far_edge() {
        for body in [1, 2, 4] {
            let mut p = Position::anchor(body);
            let mut last = 1.;
            for i in 0..=760 {
                p.altitude = f64::from(i) * 1_000.;
                let weight = local_weather(body, p.altitude as f32);
                assert!(weight <= last && last - weight < 0.03);
                last = weight;
                if let Some(w) = weather(p, 0.) {
                    let coverage = w.sampling.x * (1.128_f32.powf(w.direct.w) - 1.) / 0.128;
                    assert!(coverage >= w.ambient.w * 1.119);
                    assert!(w.direct.w <= 44. && w.sampling.y > 0. && w.sampling.y <= 1.);
                }
            }
            assert_eq!(last, if body == 2 { 1. } else { 0. });
        }
    }

    #[test]
    fn adaptive_clouds_preserve_the_entire_sampling_lattice() {
        let mut pacing = crate::visual::FramePacing::default();
        let mut previous = 0.;
        for frame in 0..360 {
            let pressure = pacing.voyage_cloud_pressure(1. / 34., true);
            if frame < 90 {
                assert_eq!(pressure, 0.);
            }
            assert!((previous..=previous + 0.04).contains(&pressure));
            previous = pressure;
            for body in [1, 2, 4] {
                let mut p = Position::anchor(body);
                p.altitude = f64::from(frame) * 370.;
                let full = weather(p, 0.).unwrap();
                let w = sampled_weather(p, 0., pressure).unwrap();
                assert_eq!(w.sampling.w, pressure);
                assert_eq!(w.sampling.truncate(), full.sampling.truncate());
                assert_eq!(w.direct, full.direct);
            }
        }
        assert!(previous > 0.999);
        assert_eq!(pacing.voyage_cloud_pressure(1. / 20., false), 0.);
    }

    #[test]
    fn volume_has_continuous_edges_and_interior_variation() {
        let v = billows();
        let image = weather_volume(&v, &erosion::cells());
        assert_eq!(image.texture_descriptor.dimension, TextureDimension::D3);
        assert_eq!(image.texture_descriptor.format, TextureFormat::Rg16Float);
        let pixels = image.data.unwrap();
        assert_eq!(pixels.len(), 4 * v.len());
        let mut erosion = Vec::with_capacity(v.len());
        for (&sample, &[r, s, g, t]) in v.iter().zip(pixels.as_chunks::<4>().0) {
            let filtered = half::f16::from_le_bytes([r, s]).to_f32();
            assert!((filtered - f32::from(sample) / 255.).abs() < 0.00025);
            let cell = half::f16::from_le_bytes([g, t]).to_f32();
            assert!((0.0..=1.0).contains(&cell));
            erosion.push(cell);
        }
        let mean = erosion.iter().sum::<f32>() / erosion.len() as f32;
        let variance =
            erosion.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / erosion.len() as f32;
        assert!((0.49..0.51).contains(&mean));
        assert!((0.165..0.19).contains(&variance.sqrt()));
        assert_eq!(v.len(), SIDE.pow(3));
        let mut energy = [0usize; 3];
        let mut seam = [0usize; 3];
        let mut gradient = [0f32; 3];
        let mut boundary = [0f32; 3];
        for i in 0..v.len() {
            for (a, d) in [1, SIDE, SIDE * SIDE].into_iter().enumerate() {
                let wrap = (i / d + 1).is_multiple_of(SIDE);
                let j = if wrap { i + d - SIDE * d } else { i + d };
                let delta = v[i].abs_diff(v[j]) as usize;
                energy[a] += delta;
                let change = (erosion[i] - erosion[j]).powi(2);
                gradient[a] += change;
                if wrap {
                    boundary[a] += change;
                    seam[a] += delta;
                }
            }
        }
        for a in 0..3 {
            assert!(energy[a] > v.len() * 3 && seam[a] * SIDE < energy[a] * 2);
            let rms = (gradient[a] / v.len() as f32).sqrt();
            let ratio = boundary[a] * SIDE as f32 / gradient[a];
            assert!((0.06..0.08).contains(&rms));
            assert!((0.8..1.25).contains(&ratio));
        }
    }
}
