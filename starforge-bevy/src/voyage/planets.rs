//! Longitude/latitude globes. The parent positions a unit-radius body and
//! supplies sunlight in the camera-relative world frame. All surface queries
//! use the navigation convention (+Y north, +X Greenwich, −Z east).
use bevy::{
    asset::RenderAssetUsages,
    image::{
        CompressedImageFormats, ImageAddressMode, ImageFilterMode, ImageSampler, ImageType,
        TextureError,
    },
    light::NotShadowCaster,
    mesh::{Indices, PrimitiveTopology},
    prelude::*,
    render::render_resource::{AsBindGroup, Extent3d, ShaderType, TextureDimension, TextureFormat},
    shader::ShaderRef,
    transform::TransformSystems,
};

/// Outgoing solar ray in world space and direct irradiance relative to 1 AU.
#[derive(Component, Clone, Copy)]
pub(super) struct Sunlight {
    pub direction: Vec3,
    pub irradiance: f32,
}

#[derive(Component)]
struct Body(usize);

#[derive(Component)]
pub(super) struct Atlas(pub [Handle<Image>; 2]);

pub(super) fn spawn(commands: &mut Commands, index: usize) -> Entity {
    assert!(index < MAPS.len());
    commands
        .spawn((
            Body(index),
            Sunlight {
                direction: Vec3::NEG_X,
                irradiance: 1.,
            },
            Transform::default(),
            Visibility::Inherited,
        ))
        .id()
}

pub(super) fn install(app: &mut App) {
    app.init_resource::<Geometry>()
        .add_plugins(MaterialPlugin::<PlanetMaterial>::default())
        .add_systems(
            PostUpdate,
            (
                build.before(TransformSystems::Propagate),
                illuminate.after(TransformSystems::Propagate),
            ),
        );
}

// Bundled compressed data, decoded on Bevy's asset workers. Only the
// GPU keeps the expanded pixels after upload. No runtime network access.
macro_rules! texture {
    ($file:literal) => {
        include_bytes!(concat!("../../assets/voyage/planets/", $file))
    };
}
const MAPS: [&[u8]; 9] = [
    texture!("mercury.jpg"),
    texture!("venus.jpg"),
    texture!("earth.jpg"),
    texture!("moon.jpg"),
    texture!("mars.jpg"),
    texture!("jupiter.jpg"),
    texture!("saturn.jpg"),
    texture!("uranus.jpg"),
    texture!("neptune.jpg"),
];

// Polar/equatorial ratio. Landable surfaces stay spherical to agree with
// the geodetic flight frame all the way to the last metre of the descent.
const POLAR: [f32; 9] = [1., 1., 1., 1., 1., 0.93513, 0.90204, 0.97707, 0.98292];

// Linear scattered light and exterior shell thickness in equatorial radii.
pub(super) const AIR: [[f32; 4]; 9] = [
    [0.; 4],
    [0.83, 0.51, 0.22, 0.021],
    [0.09, 0.33, 0.95, 0.021],
    [0.; 4],
    [0.72, 0.24, 0.088, 0.019],
    [0.34, 0.37, 0.43, 0.009],
    [0.54, 0.43, 0.26, 0.011],
    [0.15, 0.49, 0.57, 0.014],
    [0.09, 0.25, 0.79, 0.016],
];

#[derive(Clone, Copy, ShaderType, Default, Debug)]
struct Parameters {
    center_radius: Vec4,
    inverse_spin: Vec4,
    sun: Vec4,
    air: Vec4,
    // Body index, polar radius, elapsed seconds, pass.
    shape: Vec4,
    // Terrain detail, reserved, sky limb, reference/mesh radius.
    approach: Vec4,
}

#[derive(Clone, Copy, Debug)]
enum Layer {
    Ground,
    Atmosphere,
    Ring,
}

#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
struct PlanetMaterial {
    #[texture(0)]
    #[sampler(1)]
    base: Handle<Image>,
    #[texture(2)]
    #[sampler(3)]
    fields: Handle<Image>,
    #[uniform(4)]
    params: Parameters,
    #[texture(5)]
    #[sampler(6)]
    detail: Handle<Image>,
    layer: Layer,
}

impl Material for PlanetMaterial {
    fn fragment_shader() -> ShaderRef {
        "voyage/planets/globe.wesl".into()
    }
    fn alpha_mode(&self) -> AlphaMode {
        match self.layer {
            Layer::Ground => AlphaMode::Opaque,
            Layer::Atmosphere => AlphaMode::Add,
            Layer::Ring => AlphaMode::Blend,
        }
    }
    fn enable_prepass() -> bool {
        false
    }
    fn enable_shadows() -> bool {
        false
    }
}

/// A tiny filter chain avoids shimmer at all distances, including a
/// grazing view along Saturn's rings. Use RMS for sRGB, mean for data.
pub(super) fn mips(mut image: Image, srgb: bool, repeat: bool) -> Image {
    let sampler = image.sampler.get_or_init_descriptor();
    sampler.mipmap_filter = ImageFilterMode::Linear;
    sampler.anisotropy_clamp = 16;
    if repeat {
        sampler.address_mode_u = ImageAddressMode::Repeat;
    }
    let (mut w, mut h) = (image.width() as usize, image.height() as usize);
    let data = image.data.as_mut().expect("decoded pixels");
    assert_eq!(data.len(), w * h * 4);
    data.reserve(data.len() / 3 + 128);
    let mut offset = 0;
    while w > 1 || h > 1 {
        let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
        let end = data.len();
        for y in 0..nh {
            let down = 4 * w * usize::from(h > 1);
            for x in 0..nw {
                let right = 4 * usize::from(w > 1);
                let start = offset + 4 * ((2 * y) * w + 2 * x);
                for c in 0..4 {
                    let a = start + c;
                    let taps =
                        [a, a + right, a + down, a + right + down].map(|i| u32::from(data[i]));
                    let v = if srgb && c < 3 {
                        let sum: u32 = taps.map(|x| x * x).into_iter().sum();
                        (0.5 * (sum as f32).sqrt()).round() as u8
                    } else {
                        ((taps.into_iter().sum::<u32>() + 2) / 4) as u8
                    };
                    data.push(v);
                }
            }
        }
        (w, h, offset) = (nw, nh, end);
        image.texture_descriptor.mip_level_count += 1;
    }
    image
}

pub(super) fn decode(
    bytes: &[u8],
    extension: &str,
    srgb: bool,
    repeat: bool,
) -> Result<Image, TextureError> {
    let image = Image::from_buffer(
        bytes,
        ImageType::Extension(extension),
        CompressedImageFormats::empty(),
        srgb,
        ImageSampler::linear(),
        RenderAssetUsages::RENDER_WORLD,
    )?;
    Ok(mips(image, srgb, repeat))
}

/// East and north gradients from the same signed metre grids used for
/// navigation. Account for shrinking longitude arcs on the way to the poles.
fn slopes(raw: &[u8], radius: f32) -> Image {
    const W: usize = 1440;
    const H: usize = 720;
    assert_eq!(raw.len(), W * H * 2);
    let height = |x: usize, y: usize| {
        let i = 2 * (y * W + x % W);
        f32::from(i16::from_le_bytes([raw[i], raw[i + 1]]))
    };
    let metres = radius * std::f32::consts::TAU / W as f32;
    let mut pixels = Vec::with_capacity(W * H * 4);
    let encode = |gradient: f32| (128. + gradient * 240.).round().clamp(1., 255.) as u8;
    for y in 0..H {
        let cosine = ((y as f32 + 0.5) * std::f32::consts::PI / H as f32)
            .sin()
            .max(0.04);
        let (north, south) = (y.saturating_sub(1), (y + 1).min(H - 1));
        for x in 0..W {
            let east = (height(x + 1, y) - height(x + W - 1, y)) / (2. * metres * cosine);
            let up = (height(x, north) - height(x, south)) / ((south - north) as f32 * metres);
            pixels.extend_from_slice(&[encode(east), encode(up), 0, 255]);
        }
    }
    let mut image = Image::new(
        Extent3d {
            width: W as u32,
            height: H as u32,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        pixels,
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.sampler = ImageSampler::linear();
    mips(image, false, true)
}

// Pack the exact signed metre grid into the unused B/A channels of the
// full-resolution land mask. No new allocations or texture slots.
// A one-texel guard band reproduces the elevation sampler at the date line.
// Reading at LOD 0 with linear filtering interpolates both bytes together.
fn earth_fields() -> Result<Image, TextureError> {
    const WIDTH: usize = 1440;
    const HEIGHT: usize = 720;
    let dem = include_bytes!("dem/earth.bin");
    let mut image = decode(texture!("earth_fields.png"), "png", false, true)?;
    let row = image.width() as usize;
    let bytes = image.data.as_mut().unwrap();
    for y in 0..HEIGHT + 2 {
        let j = y.clamp(1, HEIGHT) - 1;
        for x in 0..WIDTH + 2 {
            let i = (x + WIDTH - 1) % WIDTH;
            let at = 2 * (j * WIDTH + i);
            let dst = 4 * (y * row + x);
            bytes[dst + 2] = dem[at];
            bytes[dst + 3] = dem[at + 1] ^ 0x80;
        }
    }
    Ok(image)
}

fn maps(server: &AssetServer, index: usize) -> (Handle<Image>, Handle<Image>) {
    let base = server.add_async(async move { decode(MAPS[index], "jpg", true, true) });
    let relief = |raw: &'static [u8], radius: f32| {
        server.add_async(async move { Ok::<_, TextureError>(slopes(raw, radius)) })
    };
    let fields = match index {
        0 => relief(include_bytes!("dem/mercury.bin"), 2_439_700.),
        2 => server.add_async(async { earth_fields() }),
        3 => relief(include_bytes!("dem/moon.bin"), 1_737_400.),
        4 => relief(include_bytes!("dem/mars.bin"), 3_389_500.),
        6 => server.add_async(async { decode(texture!("rings.png"), "png", true, false) }),
        _ => base.clone(),
    };
    (base, fields)
}

const INNER: f32 = 1.11;
const OUTER: f32 = 2.33;
fn ring_mesh() -> Mesh {
    const SEGMENTS: u32 = 512;
    let mut pos = Vec::new();
    let mut uv = Vec::new();
    let mut indices = Vec::new();
    for i in 0..SEGMENTS {
        let (s, c) = (std::f32::consts::TAU * i as f32 / SEGMENTS as f32).sin_cos();
        for r in [INNER, OUTER] {
            pos.push([c * r, 0., s * r]);
            uv.push([c * r, s * r]);
        }
        let a = i * 2;
        let b = (i + 1) % SEGMENTS * 2;
        // Two windings so that each physical point blends exactly once.
        indices.extend_from_slice(&[a, b, a + 1, a + 1, b, b + 1, a + 1, b, a, b + 1, b, a + 1]);
    }
    let normals = vec![[0., 1., 0.]; pos.len()];
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, pos)
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
    .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uv)
    .with_inserted_indices(Indices::U32(indices))
}

#[derive(Default, Resource)]
struct Geometry {
    spheres: Option<[Handle<Mesh>; 3]>,
    rings: Option<Handle<Mesh>>,
}

#[derive(Component)]
struct Shell(Entity);

fn build(
    mut commands: Commands,
    roots: Query<(Entity, &Body), Added<Body>>,
    server: Res<AssetServer>,
    mut geometry: ResMut<Geometry>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<PlanetMaterial>>,
) {
    for (root, &Body(index)) in &roots {
        let sphere = geometry.spheres.get_or_insert_with(|| {
            [48, 144, 384].map(|n| meshes.add(Sphere::new(1.).mesh().uv(n, n / 2)))
        })[1]
            .clone();
        let (base, fields) = maps(&server, index);
        let detail = if index == 2 {
            super::clouds::banks(&server)
        } else {
            fields.clone()
        };
        commands
            .entity(root)
            .insert(Atlas([base.clone(), fields.clone()]));
        commands.entity(root).with_children(|children| {
            let mut attach = |layer: Layer, mesh: Handle<Mesh>, scale: Vec3| {
                let mat = materials.add(PlanetMaterial {
                    base: base.clone(),
                    fields: fields.clone(),
                    detail: detail.clone(),
                    layer,
                    params: Parameters {
                        air: Vec4::from_array(AIR[index]),
                        ..default()
                    },
                });
                children.spawn((
                    Shell(root),
                    Mesh3d(mesh),
                    MeshMaterial3d(mat),
                    Transform::from_scale(scale),
                    NotShadowCaster,
                ));
            };
            let scale = Vec3::new(1., POLAR[index], 1.);
            attach(Layer::Ground, sphere.clone(), scale);
            if AIR[index][3] > 0. {
                attach(Layer::Atmosphere, sphere, scale * (1. + AIR[index][3]));
            }
            if index == 6 {
                let rings = geometry
                    .rings
                    .get_or_insert_with(|| meshes.add(ring_mesh()));
                attach(Layer::Ring, rings.clone(), Vec3::ONE);
            }
        });
    }
}

fn illuminate(
    time: Res<Time>,
    pass: Option<Res<super::journal::Passport>>,
    roots: Query<(&GlobalTransform, &Sunlight, &Body)>,
    cameras: Query<&GlobalTransform, With<Camera3d>>,
    mut shells: Query<(&Shell, &MeshMaterial3d<PlanetMaterial>, &mut Mesh3d)>,
    geometry: Res<Geometry>,
    mut materials: ResMut<Assets<PlanetMaterial>>,
) {
    let Some(spheres) = &geometry.spheres else {
        return;
    };
    for (&Shell(root), handle, mut mesh) in &mut shells {
        let Ok((tf, light, &Body(index))) = roots.get(root) else {
            continue;
        };
        let Some(mut material) = materials.get_mut(&handle.0) else {
            continue;
        };
        let (scale, spin, center) = tf.to_scale_rotation_translation();
        let radius = scale.x.abs().max(1.0e-7);
        let to_sun = spin.inverse() * (-light.direction).try_normalize().unwrap_or(Vec3::X);
        material.params.sun = to_sun.extend(light.irradiance.max(0.));
        material.params.center_radius = center.extend(radius);
        material.params.inverse_spin = Vec4::from_array(spin.inverse().to_array());
        let eye = pass
            .as_deref()
            .map(|p| p.log.eye())
            .filter(|p| p.body == index);
        material.params.approach = if let Some(eye) = eye {
            let altitude = eye.altitude as f32;
            let t = ((1_050_000. - altitude) / 917_000.).clamp(0., 1.);
            Vec4::new(
                t * t * (3. - 2. * t),
                0.,
                super::sky::limb_weight(index, altitude),
                // The backdrop is sunk below the transparent surface patch
                // during the handoff. Correct its texture coordinates only.
                (eye.radius() as f32 / radius).clamp(1., 1.01),
            )
        } else {
            Vec4::W
        };
        material.params.shape = Vec4::new(
            index as f32,
            POLAR[index],
            pass.as_deref()
                .map_or_else(|| time.elapsed_secs(), |p| p.log.elapsed as f32),
            material.layer as u8 as f32,
        );
        if !matches!(material.layer, Layer::Ring) {
            let distance = cameras
                .iter()
                .map(|cam| cam.translation().distance(center) / radius)
                .fold(f32::MAX, f32::min);
            let level = if distance < 4. {
                2
            } else if distance < 28. {
                1
            } else {
                0
            };
            if mesh.0 != spheres[level] {
                mesh.0 = spheres[level].clone();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mips_continue_along_one_axis_and_keep_opacity_linear() {
        for (width, height) in [(4, 1), (1, 4)] {
            let pixels = vec![
                0, 0, 0, 0, 255, 255, 255, 255, 0, 0, 0, 0, 255, 255, 255, 255,
            ];
            let map = Image::new(
                Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                TextureDimension::D2,
                pixels,
                TextureFormat::Rgba8UnormSrgb,
                RenderAssetUsages::RENDER_WORLD,
            );
            let srgb = mips(map.clone(), true, false);
            assert_eq!(srgb.texture_descriptor.mip_level_count, 3);
            assert_eq!(&srgb.data.unwrap()[24..], &[180, 180, 180, 128]);
            let raw = mips(map, false, true);
            assert_eq!(&raw.data.unwrap()[24..], &[128; 4]);
        }
    }

    #[test]
    fn orbital_elevation_matches_the_landing_grid_at_the_seam_and_poles() {
        let fields = earth_fields().unwrap();
        let pixels = fields.data.unwrap();
        let dem = include_bytes!("dem/earth.bin");
        for (x, y) in [
            (0, 0),
            (1441, 721),
            (1, 720),
            (755, 191),
            (1068, 230),
            (1440, 1),
        ] {
            let i = 4 * (2048 * y + x);
            let j = 2 * (1440 * (y.clamp(1, 720) - 1) + (x + 1439) % 1440);
            let h = i32::from(pixels[i + 2]) + 256 * i32::from(pixels[i + 3]) - 32768;
            assert_eq!(h, i32::from(i16::from_le_bytes([dem[j], dem[j + 1]])));
        }
    }

    #[test]
    fn coastal_mask_has_north_up_and_east_to_the_right() {
        let data = Image::from_buffer(
            texture!("earth_fields.png"),
            ImageType::Extension("png"),
            CompressedImageFormats::empty(),
            false,
            ImageSampler::linear(),
            RenderAssetUsages::MAIN_WORLD,
        )
        .unwrap();
        assert_eq!((data.width(), data.height()), (2048, 1024));
        let px = data.data.unwrap();
        assert!(px.as_chunks::<4>().0.iter().all(|v| v[1] == 0));
        let land = |lat: f32, lon: f32| {
            let x = ((0.5 + lon / 360.) * 2048.) as usize;
            let y = ((0.5 - lat / 180.) * 1024.) as usize;
            px[(y * 2048 + x) * 4] > 127
        };
        assert!(land(28.02, 86.93)); // Himalayas
        assert!(!land(28.02, -160.));
        assert!(land(-25., 134.)); // Australia
        assert!(!land(-25., -134.));
        assert!(land(-86., 0.));
        assert!(!land(86., 0.));
    }

    #[test]
    fn saturn_has_a_closed_annulus_and_full_radial_mip_chain() {
        let rings = ring_mesh();
        assert_eq!(rings.count_vertices(), 1024);
        let indices = rings.indices().unwrap();
        assert_eq!(indices.len(), 512 * 12);
        let end = indices.iter().skip(indices.len() - 12).collect::<Vec<_>>();
        assert_eq!(&end[..6], &[1022, 0, 1023, 1023, 0, 1]);
        let fields = decode(texture!("rings.png"), "png", true, false).unwrap();
        assert_eq!(fields.texture_descriptor.mip_level_count, 13);
        assert_eq!((fields.width(), fields.height()), (4096, 16));
        let rgba = fields.data.unwrap();
        let opacity = |r: f32| rgba[((r - INNER) / (OUTER - INNER) * 4096.) as usize * 4 + 3];
        assert!(opacity(1.70) > opacity(1.94));
    }
}
