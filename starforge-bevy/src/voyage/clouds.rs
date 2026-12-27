//! Planet-fixed volumetric weather for suborbital flight and walking.
//! The inverted proxy covers the view. Actual boundaries and optical paths
//! are intersections with concentric spheres in metres in low_clouds.wesl.
use super::{GameState, Passport, Position, nav, sky};
use bevy::{
    asset::RenderAssetUsages,
    image::{ImageAddressMode, ImageLoaderSettings, ImageSampler, TextureError},
    light::{NotShadowCaster, NotShadowReceiver},
    prelude::*,
    render::render_resource::{AsBindGroup, Extent3d, ShaderType, TextureDimension, TextureFormat},
    shader::ShaderRef,
    transform::TransformSystems,
};

pub(super) fn install(app: &mut App) {
    app.add_plugins(MaterialPlugin::<Deck>::default())
        .add_systems(OnEnter(GameState::Voyage), spawn)
        .add_systems(
            PostUpdate,
            update
                .before(TransformSystems::Propagate)
                .run_if(in_state(GameState::Voyage)),
        );
}

#[derive(Clone, Copy, Debug, Default, ShaderType)]
struct Weather {
    shell: Vec4,    // radius, observer altitude, cloud base, top
    shape: Vec4,    // coverage threshold, extinction / m, bank width, billow width
    sun: Vec4,      // local direction, transmitted daylight
    direct: Vec4,   // sunlight colour, max view samples
    ambient: Vec4,  // diffuse fill, distance falloff
    horizon: Vec4,  // local haze, visibility fade at orbital handover
    rotation: Vec4, // east/up/south to body-fixed
    wind: Vec4,     // independent periodic offsets for map and volume
    jump: Vec4,     // extinction of the exterior, progress
    to_hull: Vec4,
    sampling: Vec4, // initial spacing, vertical attenuation, range blur, extinction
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

// Periodic three-dimensional turbulence. Four bands of smooth value noise
// are combined once on an asset worker. The GPU needs only one linear tap.
const SIDE: usize = 64;
fn billows() -> Image {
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
    let mut image = Image::new(
        Extent3d {
            width: SIDE as u32,
            height: SIDE as u32,
            depth_or_array_layers: SIDE as u32,
        },
        TextureDimension::D3,
        values
            .into_iter()
            .map(|v| (128. + 408. * v) as u8)
            .collect(),
        TextureFormat::R8Unorm,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.sampler = repeat();
    image
}

pub(super) fn banks(server: &AssetServer) -> Handle<Image> {
    server
        .load_builder()
        .with_settings(|s: &mut ImageLoaderSettings| {
            s.is_srgb = false;
            s.asset_usage = RenderAssetUsages::RENDER_WORLD;
            s.sampler = repeat();
        })
        .load("voyage/sky/banks.png")
}

fn spawn(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<Deck>>,
    server: Res<AssetServer>,
) {
    let deck = materials.add(Deck {
        weather: default(),
        banks: banks(&server),
        billows: server.add_async(async { Ok::<_, TextureError>(billows()) }),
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

fn weather(p: Position, seconds: f64) -> Option<Weather> {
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
    let day = ((sun.y + 0.082) * 6.5).clamp(0., 1.) * nav::eclipse(p.body, p.world(), seconds);
    let direct = dusk.lerp(noon, (sun.y * 3.5).clamp(0., 1.));
    let haze = sky::ambient_horizon(p, seconds, sun.y)
        .to_linear()
        .to_vec3();
    // A downward path from orbit traverses only a few scale heights of
    // actual air. Vacuum beyond the atmosphere contributes no extra haze.
    let scale = match p.body {
        1 => 19_700.,
        4 => 10_800.,
        _ => 8_400.,
    };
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
    // At 290 km a 1080p pixel spans ~245 m. Keep the kilometre
    // billows resolved, only filter the finer octave.
    let footprint = if p.body == 2 {
        ((altitude - top).max(0.) / 1_850_000.).sqrt().min(1.)
    } else {
        far.sqrt()
    };
    let count = samples * (1. - 0.39 * far);
    let first = distance * 1.12 * 0.128 / (1.128_f32.powf(count) - 1.);
    let sampling = Vec4::new(first, air, footprint, 1.9 / distance);
    let phase = |period| (seconds / period as f64).fract() as f32;
    Some(Weather {
        shell: Vec4::new(p.radius() as f32, altitude, base, top),
        shape,
        sun: sun.extend(day),
        direct: direct.extend(count.ceil()),
        ambient: (ambient * (0.017 + 0.983 * day)).extend(distance),
        horizon: haze.extend(opacity),
        rotation: Quat::from_mat3(&frame.as_mat3()).to_array().into(),
        wind: Vec4::new(phase(9230), phase(25_390), phase(1650), phase(3270)),
        jump: Vec4::ZERO,
        to_hull: Vec4::W,
        sampling,
    })
}

fn update(
    pass: Res<Passport>,
    f: Res<super::Flight>,
    eye: Single<&Transform, (With<Camera3d>, Without<MeshMaterial3d<Deck>>)>,
    mut decks: Query<(&MeshMaterial3d<Deck>, &mut Transform, &mut Visibility)>,
    mut materials: ResMut<Assets<Deck>>,
) {
    let mut conditions = weather(pass.log.eye(), pass.log.utc);
    if matches!(f.course, Some(super::Course::Passage { .. })) {
        let ship = pass.log.ship;
        let params = conditions.get_or_insert_with(Weather::default);
        params.jump = Vec4::new(super::jump::envelope(f.progress), f.progress, 0., 0.);
        params.to_hull = Quat::from_euler(EulerRot::YXZ, ship.yaw, ship.pitch, f.bank)
            .inverse()
            .to_array()
            .into();
    }
    for (handle, mut transform, mut visibility) in &mut decks {
        let Some(params) = conditions else {
            visibility.set_if_neq(Visibility::Hidden);
            continue;
        };
        visibility.set_if_neq(Visibility::Inherited);
        transform.translation = eye.translation;
        transform.scale = Vec3::splat(if params.jump.x > 0. { 480. / 72. } else { 1. });
        if let Some(mut material) = materials.get_mut(handle) {
            material.weather = params;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
            if h <= 290_000. {
                assert!(w.sampling.z < 0.4);
            }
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
    fn volume_has_continuous_edges_and_interior_variation() {
        let image = billows();
        assert_eq!(image.texture_descriptor.dimension, TextureDimension::D3);
        let v = image.data.unwrap();
        assert_eq!(v.len(), SIDE.pow(3));
        let mut energy = [0usize; 3];
        let mut seam = [0usize; 3];
        for i in 0..v.len() {
            for (a, d) in [1, SIDE, SIDE * SIDE].into_iter().enumerate() {
                let wrap = (i / d + 1).is_multiple_of(SIDE);
                let j = if wrap { i + d - SIDE * d } else { i + d };
                let delta = v[i].abs_diff(v[j]) as usize;
                energy[a] += delta;
                if wrap {
                    seam[a] += delta;
                }
            }
        }
        for a in 0..3 {
            assert!(energy[a] > v.len() * 3 && seam[a] * SIDE < energy[a] * 2);
        }
    }
}
