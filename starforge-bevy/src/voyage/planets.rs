//! Longitude/latitude globes. The parent positions a unit-radius body and
//! supplies sunlight in the camera-relative world frame. All surface queries
//! use the navigation convention (+Y north, +X Greenwich, −Z east).
use bevy::{
    asset::RenderAssetUsages,
    camera::visibility::VisibilitySystems,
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
pub(super) struct Body(pub(super) usize);

#[derive(Component)]
pub(super) struct Atlas(pub [Handle<Image>; 3]);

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
                build
                    .before(TransformSystems::Propagate)
                    .run_if(resource_exists::<super::scene::Scene>),
                exterior_limb
                    .after(build)
                    .before(VisibilitySystems::VisibilityPropagate),
                illuminate.after(TransformSystems::Propagate),
            ),
        );
}

// Bundled compressed data, decoded on Bevy's asset workers. Only the
// GPU keeps full resolution after upload. A 256 × 128 copy of one mip
// feeds the reflection probe, without a second decode or disk access.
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
pub(super) const POLAR: [f32; 9] = [1., 1., 1., 1., 1., 0.93513, 0.90204, 0.97707, 0.98292];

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
    // Terrain detail, distant weather, terrain coverage steps, reference/mesh radius.
    // Only the distant Earth repurposes W for the other two wind periods.
    approach: Vec4,
    occultor: Vec4,
    solar_disc: Vec4,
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

#[derive(Clone, Copy)]
enum Channel {
    Linear,
    Srgb,
    Roughness,
}

/// A tiny filter chain avoids shimmer at all distances, including a
/// grazing view along Saturn's rings. Use RMS for sRGB, mean for data.
pub(super) fn mips(image: Image, srgb: bool, repeat: bool) -> Image {
    let rgb = if srgb { Channel::Srgb } else { Channel::Linear };
    filter_mips(image, repeat, [rgb, rgb, rgb, Channel::Linear])
}

/// Bevy squares glTF perceptual roughness after sampling the green channel.
/// Average that squared parameter so unresolved smooth seams do not sharpen
/// highlights on the rough panels around them.
pub(super) fn orm_mips(image: Image) -> Image {
    use Channel::{Linear, Roughness};
    filter_mips(image, true, [Linear, Roughness, Linear, Linear])
}

fn filter_mips(mut image: Image, repeat: bool, channels: [Channel; 4]) -> Image {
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
        let down = 4 * w * usize::from(h > 1);
        let right = 4 * usize::from(w > 1);
        for y in 0..nh {
            for x in 0..nw {
                let start = offset + 4 * ((2 * y) * w + 2 * x);
                let mut pixel = [0; 4];
                for (i, channel) in channels.iter().enumerate() {
                    let a = u32::from(data[start + i]);
                    let b = u32::from(data[start + right + i]);
                    let c = u32::from(data[start + down + i]);
                    let d = u32::from(data[start + down + right + i]);
                    pixel[i] = match channel {
                        Channel::Linear => ((a + b + c + d + 2) / 4) as u8,
                        Channel::Srgb => {
                            let sum = a * a + b * b + c * c + d * d;
                            (0.5 * (sum as f32).sqrt()).round() as u8
                        }
                        Channel::Roughness => {
                            // Quantize the RMS to the nearest squared value.
                            // The midpoint of n² and (n+1)² is (n+0.5)² + 0.25.
                            let sum = a * a + b * b + c * c + d * d;
                            (0.5 * (sum.saturating_sub(1) as f32).sqrt()).round_ties_even() as u8
                        }
                    };
                }
                data.extend_from_slice(&pixel);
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
    Ok(mips(unfiltered(bytes, extension, srgb)?, srgb, repeat))
}

fn unfiltered(bytes: &[u8], extension: &str, srgb: bool) -> Result<Image, TextureError> {
    Image::from_buffer(
        bytes,
        ImageType::Extension(extension),
        CompressedImageFormats::empty(),
        srgb,
        ImageSampler::linear(),
        RenderAssetUsages::RENDER_WORLD,
    )
}

/// East and north slopes in RG. BA stores the steepest apparent rise to
/// the east and west, so a crater rim can shadow its floor at sunrise.
/// The fall of the spherical surface below its tangent is d²/(2R).
fn slopes(raw: &[u8], radius: f32) -> Image {
    const W: usize = 1440;
    const H: usize = 720;
    assert_eq!(raw.len(), W * H * 2);
    let height = |x: usize, y: usize| {
        let i = 2 * (y * W + x);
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
        let step = metres * cosine;
        let inverse = 1. / step;
        for x in 0..W {
            let center = height(x, y);
            let right = height((x + 1) % W, y);
            let left = height((x + W - 1) % W, y);
            let east = (right - left) * (0.5 * inverse);
            let up = (height(x, north) - height(x, south)) / ((south - north) as f32 * metres);
            let rise = |h: f32, cells: f32| {
                (h - center) * (inverse / cells) - cells * step / (2. * radius)
            };
            let mut dawn = rise(right, 1.);
            let mut dusk = rise(left, 1.);
            for distance in [2, 4, 8] {
                dawn = dawn.max(rise(height((x + distance) % W, y), distance as f32));
                dusk = dusk.max(rise(height((x + W - distance) % W, y), distance as f32));
            }
            let horizon = |slope: f32| (slope * 510.).round().clamp(0., 255.) as u8;
            pixels.extend_from_slice(&[encode(east), encode(up), horizon(dawn), horizon(dusk)]);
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

// Largest 2:1 grid with a one-texel guard inside the existing land mask.
// voyage_orbital.py filters the landing survey offline. The shader reads
// the biased metre pairs at LOD 0 only, leaving the mask and its mips intact.
const ORBITAL_H: usize = 1022;
const ORBITAL_W: usize = 2 * ORBITAL_H;
const ORBITAL_DEM: &[u8; 2 * ORBITAL_W * ORBITAL_H] = include_bytes!("dem/orbital.bin");

fn earth_fields() -> Result<Image, TextureError> {
    let mut image = decode(texture!("earth_fields.png"), "png", false, true)?;
    let stride = 4 * image.width() as usize;
    assert_eq!(image.height() as usize, ORBITAL_H + 2);
    assert!(stride >= 4 * (ORBITAL_W + 2));
    let dem = ORBITAL_DEM.as_chunks::<{ 2 * ORBITAL_W }>().0;
    let rows = image.data.as_mut().unwrap().chunks_exact_mut(stride);
    for (y, row) in rows.take(ORBITAL_H + 2).enumerate() {
        let heights = dem[y.clamp(1, ORBITAL_H) - 1].as_chunks::<2>().0;
        for (pixel, &[lo, hi]) in row[4..].as_chunks_mut::<4>().0.iter_mut().zip(heights) {
            pixel[2] = lo;
            pixel[3] = hi ^ 0x80;
        }
        // Repeat longitude, but only in BA. RG has its own texel centres.
        row.copy_within(4 * ORBITAL_W + 2..4 * ORBITAL_W + 4, 2);
        row.copy_within(6..8, 4 * (ORBITAL_W + 1) + 2);
    }
    Ok(image)
}

// Nested, irregular belts. Bake into the existing maps before mip generation
// so the thinnest features disappear smoothly even at grazing incidence.
fn striations(x: f32) -> f32 {
    let noise = |t: f32| {
        let hash = |i: u32| {
            let n = i.wrapping_mul(0x9e37_79b9);
            let m = (n ^ (n >> 16)).wrapping_mul(0x7feb_352d);
            m as f32 * (2.0 / u32::MAX as f32) - 1.0
        };
        let i = t as u32;
        let f = t.fract();
        hash(i) + (hash(i + 1) - hash(i)) * f * f * (3.0 - 2.0 * f)
    };
    noise(x) * 0.65 + noise(x * 2.73) * 0.49 + noise(x * 7.15) * 0.35 + noise(x * 19.1) * 0.21
}

fn zone_profile(index: usize, pixels: &mut [u8], width: usize) {
    // These low-contrast RGB atlases leave alpha free. Use it for a
    // filtered cloud-deck profile.
    let height = pixels.len() / (4 * width);
    for (y, row) in pixels.chunks_exact_mut(4 * width).enumerate() {
        let t = (y as f32 + 0.5) / height as f32;
        let zone = striations(index as f32 * 57.0 + 34.0 * t);
        let level = (128.0 + 92.0 * zone).round() as u8;
        for a in row[3..].iter_mut().step_by(4) {
            *a = level;
        }
        if index == 8 {
            // Neptune's dark spot and white methane clouds are in the
            // source but faint. Recover local contrast against each
            // latitude's haze, ignoring small JPEG colour fluctuations.
            let mean = |c: usize| {
                row[c..]
                    .iter()
                    .step_by(4)
                    .map(|&v| u32::from(v))
                    .sum::<u32>() as f32
                    / width as f32
            };
            let (red, blue) = (mean(0), mean(2));
            for p in row.as_chunks_mut::<4>().0 {
                let cloud = (f32::from(p[0]) - red - 7.0).max(0.0);
                let vortex = (blue - f32::from(p[2]) - 8.0).max(0.0);
                for (value, gain) in p[..3].iter_mut().zip([2.8, 2.1, 1.1]) {
                    *value = (f32::from(*value) + gain * cloud - 1.45 * vortex).round() as u8;
                }
            }
        }
    }
    // Below this resolution the smallest eddies have sub-texel radii.
    if height >= 128 {
        jet_eddies(index, pixels, width);
    }
}

// Roll up stretches of the 1-D cloud-deck profile. Only touch alpha
// inside each eddy, leaving the atlas and polar rows intact.
fn jet_eddies(index: usize, pixels: &mut [u8], width: usize) {
    let profile: Vec<f32> = pixels
        .chunks_exact(4 * width)
        .map(|r| f32::from(r[3]))
        .collect();
    let height = profile.len() as f32;
    let mut seed = index as u32;
    let mut random = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as f32 / u32::MAX as f32
    };
    for _ in 0..140 {
        // Start one turn to the east so the sampled span stays positive
        // across the date line. Wrap the final texel address.
        let x = (1. + random()) * width as f32;
        let y = (0.09 + random() * 0.82) * height;
        // Increasing span in longitude toward the poles.
        let aspect = (y * std::f32::consts::PI / height).sin().max(0.4);
        let radius = 0.007 + 0.015 * random();
        let ry = radius * height;
        let rx = radius * (0.5 * width as f32) * (1.6 + 2.5 * random()) / aspect;
        let inverse = rx.recip();
        let spin = (0.42 + 3.25 * random().powi(2)).copysign(random() - 0.5);
        let shear = (random() - 0.5) * 1.6;
        let crest = 110. * random() - 16.;
        for j in (y - ry) as usize..=(y + ry) as usize {
            let dy = (j as f32 - y) / ry;
            let center = x + dy * shear * rx;
            let row = &mut pixels[4 * j * width..4 * (j + 1) * width];
            for i in (center - rx) as usize..=(center + rx) as usize {
                let dx = (i as f32 - center) * inverse;
                let edge = 1. - dy * dy - dx * dx;
                if edge <= 0. {
                    continue;
                }
                // Backtrack latitude through a rotation by 2 atan(t).
                // Winding and shear vanish continuously at the edge.
                let t = spin * edge * edge;
                let lat = j as f32 + ry * 2. * t * (dx - t * dy) / (1. + t * t);
                let k = lat as usize;
                let value = profile[k] + (profile[k + 1] - profile[k]) * (lat - k as f32);
                let p = &mut row[4 * (i % width) + 3];
                let core = (4. * edge - 3.).max(0.);
                *p =
                    (f32::from(*p) + (value - profile[j]) * 0.84 + crest * core * core + 0.5) as u8;
            }
        }
    }
}

fn ring_profile(row: &mut [u8]) {
    let step = (OUTER - INNER) * 4.0 / row.len() as f32;
    for (i, p) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let r = INNER + (i as f32 + 0.5) * step;
        let density = f32::from(p[3]) / 255.0;
        let band = striations(r * 25.0) + 0.66 * striations(r * 87.0);
        // Keep the measured gaps open. The source is close to saturation
        // in the B ring and overstates the optical depth of the dusty C
        // ring and Cassini Division when viewed obliquely.
        let scale = match r {
            ..1.409 => 0.27,
            1.409..1.886 => 0.92,
            1.886..1.971 => 0.24,
            _ => 0.76,
        };
        let opacity = density * scale;
        p[3] = (255.0 * opacity * (1.0 + 0.16 * band)).round() as u8;
        let dust = 1.0 - density;
        for (channel, tint) in p[..3].iter_mut().zip([0.08, 0.19, 0.26]) {
            let value = f32::from(*channel) * (0.99 + 0.17 * band - dust * tint);
            *channel = value.round() as u8;
        }
    }
}

pub(super) fn ring_fields(transmission: bool) -> Result<Image, TextureError> {
    let mut image = unfiltered(texture!("rings.png"), "png", !transmission)?;
    let width = image.width() as usize;
    let (row, rest) = image.data.as_mut().unwrap().split_at_mut(width * 4);
    ring_profile(row);
    if transmission {
        // Average the light passing through each gap, not its optical
        // depth. Four incidence cosines share one linear, 32 KiB mip chain.
        for texel in row.as_chunks_mut::<4>().0 {
            let clear = 1. - f32::from(texel[3]) / 255.;
            for (channel, mu) in texel.iter_mut().zip([0.11, 0.25, 0.5, 1.]) {
                *channel = (255. * clear.powf(1. / mu)).round() as u8;
            }
        }
        image.data.as_mut().unwrap().truncate(width * 4);
        image.texture_descriptor.size.height = 1;
        return Ok(mips(image, false, false));
    }
    for target in rest.chunks_exact_mut(width * 4) {
        target.copy_from_slice(row);
    }
    Ok(mips(image, true, false))
}

fn maps(
    server: &AssetServer,
    index: usize,
    reflect: super::reflections::Globe,
) -> (Handle<Image>, Handle<Image>) {
    let ring_probe = reflect.clone();
    let base = server.add_async(async move {
        let mut image = unfiltered(MAPS[index], "jpg", true)?;
        if index >= 6 {
            let width = image.width() as usize;
            zone_profile(index, image.data.as_mut().unwrap(), width);
        }
        let image = mips(image, true, true);
        reflect.publish(&image);
        Ok::<_, TextureError>(image)
    });
    let relief = |raw: &'static [u8], radius: f32| {
        server.add_async(async move { Ok::<_, TextureError>(slopes(raw, radius)) })
    };
    let fields = match index {
        0 => relief(include_bytes!("dem/mercury.bin"), 2_439_700.),
        2 => server.add_async(async { earth_fields() }),
        3 => relief(include_bytes!("dem/moon.bin"), 1_737_400.),
        4 => relief(include_bytes!("dem/mars.bin"), 3_389_500.),
        6 => server.add_async(async move {
            let image = ring_fields(false)?;
            ring_probe.publish_rings(&image);
            Ok::<_, TextureError>(image)
        }),
        _ => base.clone(),
    };
    (base, fields)
}

pub(super) const INNER: f32 = 1.11;
pub(super) const OUTER: f32 = 2.33;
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

// Cap the projected deviation of the diagonal of a spherical quad.
// Each angular pitch is TAU / n. The small-angle sagitta along the
// diagonal is at most pi² / n², in units of the apparent radius.
const SEGMENTS: [u32; 6] = [24, 48, 96, 160, 256, 384];
const PIXEL_ERROR: f32 = 0.32;

fn sphere_lod(pixels: f32, current: usize) -> usize {
    let error = |n: u32| pixels * std::f32::consts::PI.powi(2) / (n * n) as f32;
    let mut level = current;
    while level + 1 < SEGMENTS.len() && error(SEGMENTS[level]) > PIXEL_ERROR {
        level += 1;
    }
    // Only retire geometry once the coarser shell is comfortably in
    // budget. Small changes of FOV or speed must not switch every frame.
    while level > 0 && error(SEGMENTS[level - 1]) <= 0.78 * PIXEL_ERROR {
        level -= 1;
    }
    level
}

#[derive(Default, Resource)]
struct Geometry {
    spheres: Option<[Handle<Mesh>; SEGMENTS.len()]>,
    rings: Option<Handle<Mesh>>,
}

#[derive(Component)]
struct Shell(Entity);

#[derive(Component)]
struct Exterior(usize);

// In the observer's atmosphere the celestial shader evaluates the entire
// curved column, even from orbit. Only distant companions and gas giants
// require a separate exterior shell. Avoid drawing it twice at the limb.
fn exterior_limb(
    pass: Option<Res<super::journal::Passport>>,
    mut shells: Query<(&Exterior, &mut Visibility)>,
) {
    let local = pass.as_deref().map(|p| p.log.eye().body);
    for (&Exterior(index), mut visibility) in &mut shells {
        let hidden = local == Some(index) && super::sky::atmosphere(index).is_some();
        visibility.set_if_neq(if hidden {
            Visibility::Hidden
        } else {
            Visibility::Inherited
        });
    }
}

fn build(
    mut commands: Commands,
    roots: Query<(Entity, &Body), Added<Body>>,
    scene: Res<super::scene::Scene>,
    server: Res<AssetServer>,
    mut geometry: ResMut<Geometry>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<PlanetMaterial>>,
) {
    for (root, &Body(index)) in &roots {
        let sphere = geometry.spheres.get_or_insert_with(|| {
            SEGMENTS.map(|n| meshes.add(Sphere::new(1.).mesh().uv(n, n / 2)))
        })[1]
            .clone();
        let reflect = super::reflections::Globe::new(index);
        let (base, fields) = maps(&server, index, reflect.clone());
        let detail = match index {
            2 => scene.weather.clone(),
            6 => server.add_async(async { ring_fields(true) }),
            _ => fields.clone(),
        };
        commands.entity(root).insert((
            Atlas([base.clone(), fields.clone(), detail.clone()]),
            reflect,
        ));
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
                let mut child = children.spawn((
                    Shell(root),
                    Mesh3d(mesh),
                    MeshMaterial3d(mat),
                    Transform::from_scale(scale),
                    NotShadowCaster,
                ));
                if matches!(layer, Layer::Atmosphere) {
                    child.insert(Exterior(index));
                }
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
    ground: Option<Res<super::terrain::Ground>>,
    roots: Query<(&GlobalTransform, &Sunlight, &Body)>,
    cameras: Query<(&GlobalTransform, &Camera, &Projection), With<Camera3d>>,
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
        let shadow = pass
            .as_deref()
            .map_or_else(super::shadow::Shadow::default, |p| {
                super::shadow::Shadow::new(index, p.log.utc)
            });
        material.params.occultor = shadow.occultor;
        material.params.solar_disc = shadow.solar_disc;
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
                ground
                    .as_deref()
                    .map_or(0., |g| (g.weight(eye) * 16.).round()),
                // The backdrop is sunk below the transparent surface patch
                // during the handoff. Correct its texture coordinates only.
                (eye.radius() as f32 / radius).clamp(1., 1.01),
            )
        } else if index == 2
            && let Some(pass) = pass.as_deref()
        {
            // The Moon has no local cloud pass. Wrap the same UTC winds
            // before narrowing to f32. 112000 and 420000 s share a cycle
            // of 1680000 s. Keep Y positive even as the first phase wraps.
            let utc = pass.log.utc;
            Vec4::new(
                0.,
                1. + super::clouds::wind_phase(utc, 57_900),
                0.,
                utc.rem_euclid(1_680_000.) as f32,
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
            let extent = if matches!(material.layer, Layer::Atmosphere) {
                radius * (1. + AIR[index][3])
            } else {
                radius
            };
            let pixels = cameras
                .iter()
                .filter(|(_, camera, _)| camera.is_active)
                .map(|(tf, camera, projection)| {
                    let height = camera
                        .physical_viewport_size()
                        .map_or(1080., |size| size.y as f32);
                    let Projection::Perspective(view) = projection else {
                        return f32::MAX;
                    };
                    let focal = height * 0.5 / (0.5 * view.fov).tan();
                    // Use the nearest surface, a conservative bound even
                    // if the disc overfills the screen or the eye is inside.
                    let distance = tf.translation().distance(center) / extent;
                    focal / (distance - 1.).max(0.001)
                })
                .fold(0., f32::max);
            let current = spheres.iter().position(|s| *s == mesh.0).unwrap_or(1);
            let level = sphere_lod(pixels, current);
            if current != level {
                mesh.0 = spheres[level].clone();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sphere_detail_follows_screen_coverage_without_boundary_chatter() {
        for (i, &segments) in SEGMENTS.iter().enumerate().take(SEGMENTS.len() - 1) {
            let edge = PIXEL_ERROR * (segments as f32 / std::f32::consts::PI).powi(2);
            assert_eq!(sphere_lod(edge * 1.01, i), i + 1);
            assert_eq!(sphere_lod(edge * 0.99, i + 1), i + 1);
            assert_eq!(sphere_lod(edge * 0.77, i + 1), i);
        }
        assert_eq!(sphere_lod(1., 5), 0);
        assert_eq!(sphere_lod(1e6, 0), 5);
        assert!(sphere_lod(1200., 0) > sphere_lod(500., 0));
    }

    #[test]
    fn orbital_shadows_wrap_and_respect_the_curved_horizon() {
        const W: usize = 1440;
        let mut dem = vec![0u8; W * 720 * 2];
        let pixel = |x| (360 * W + x) * 4;
        let at = pixel(1) / 2;
        dem[at..at + 2].copy_from_slice(&1800_i16.to_le_bytes());
        let far = pixel(108) / 2;
        dem[far..far + 2].copy_from_slice(&900_i16.to_le_bytes());
        let map = slopes(&dem, 1_737_400.).data.unwrap();
        // A peak just east of the date line occludes only the eastern
        // sky for a point two cells west of it, and vice versa.
        assert!(map[pixel(W - 1) + 2] > 50);
        assert_eq!(map[pixel(W - 1) + 3], 0);
        assert_eq!(map[pixel(W - 1) + 2], map[pixel(3) + 3]);
        assert_eq!(map[pixel(3) + 2], 0);
        assert_eq!(&map[pixel(1) + 2..pixel(1) + 4], &[0, 0]);
        assert_eq!(map[pixel(100) + 2], 0);
    }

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
    fn hull_mips_average_squared_roughness_without_changing_other_channels() {
        // Two identical rows. Mix black and white, two half-step ties,
        // and a flat patch. Only the green channel uses perceptual units.
        let pixels = [0, 255, 96, 97, 97, 98, 255, 255]
            .map(|v| [v; 4])
            .as_flattened()
            .repeat(2);
        let map = Image::new(
            Extent3d {
                width: 8,
                height: 2,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            pixels.clone(),
            TextureFormat::Rgba8Unorm,
            RenderAssetUsages::RENDER_WORLD,
        );
        let linear = mips(map.clone(), false, true).data.unwrap();
        let orm = orm_mips(map).data.unwrap();
        assert_eq!(&orm[..pixels.len()], &pixels);
        assert_eq!(orm.len(), linear.len());
        for (i, (&actual, expected)) in orm.iter().zip(&linear).enumerate() {
            if i % 4 != 1 {
                assert_eq!(actual, *expected);
            }
        }
        assert_eq!(
            [0, 1, 2, 3].map(|i| orm[pixels.len() + 4 * i + 1]),
            [180, 96, 98, 255]
        );
    }

    #[test]
    fn orbital_elevation_wraps_the_filtered_survey_without_changing_the_mask() {
        let fields = earth_fields().unwrap();
        let width = fields.width() as usize;
        let height = fields.height() as usize;
        assert_eq!((width, height), (2048, 1024));
        assert_eq!(ORBITAL_H, height - 2);
        let pixels = fields.data.unwrap();
        let raw = unfiltered(texture!("earth_fields.png"), "png", false).unwrap();
        let mask = raw.data.unwrap();
        assert!(
            mask.as_chunks::<4>()
                .0
                .iter()
                .zip(pixels.as_chunks::<4>().0.iter())
                .all(|(a, b)| a[..2] == b[..2])
        );
        assert!(
            pixels[mask.len()..]
                .as_chunks::<4>()
                .0
                .iter()
                .all(|v| v[2..] == [0, 255])
        );
        let at = |x: usize, y: usize| {
            let i = 4 * (width * y + x);
            i32::from(pixels[i + 2]) + 256 * i32::from(pixels[i + 3]) - 32768
        };
        for y in 0..height {
            assert_eq!(at(0, y), at(ORBITAL_W, y));
            assert_eq!(at(ORBITAL_W + 1, y), at(1, y));
        }
        for x in 0..ORBITAL_W + 2 {
            assert_eq!(at(x, 0), at(x, 1));
            assert_eq!(at(x, ORBITAL_H + 1), at(x, ORBITAL_H));
        }
        for (x, y) in [(1, 1), (ORBITAL_W, ORBITAL_H), (755, 191), (1068, 230)] {
            let i = 2 * ((y - 1) * ORBITAL_W + x - 1);
            let h = i16::from_le_bytes([ORBITAL_DEM[i], ORBITAL_DEM[i + 1]]);
            assert_eq!(at(x, y), i32::from(h));
        }
        let metres = |lat: f64, lon: f64| {
            let x = ((0.5 + lon / 360.) * ORBITAL_W as f64) as usize;
            let y = ((0.5 - lat / 180.) * ORBITAL_H as f64) as usize;
            at(x + 1, y + 1)
        };
        assert!(metres(28.02, 86.93) > 5000); // Himalayas
        assert_eq!(metres(-15., -140.), -96); // Open Pacific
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
        let (pixels, remainder) = px.as_chunks::<4>();
        assert!(remainder.is_empty());
        assert!(pixels.iter().all(|v| v[1] == 0));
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
    fn zonal_profile_is_continuous_in_longitude_and_preserves_haze() {
        let mut pixels = [128u8; 4 * 4 * 16];
        zone_profile(7, &mut pixels, 4);
        let rows = pixels.as_chunks::<16>().0;
        for row in rows {
            assert!(row.as_chunks::<4>().0.iter().all(|p| p == &row[..4]));
            assert_eq!(&row[..3], &[128; 3]);
        }
        assert!(rows.iter().any(|row| row[3] != pixels[3]));

        // Dark and bright anomalies should separate further from their
        // latitude's mean, with the uniform background left alone.
        let mut haze = [128u8; 4 * 16];
        haze[2] = 98;
        haze[4] = 158;
        zone_profile(8, &mut haze, 16);
        assert!(haze[2] < 98 && haze[4] > 158);
        assert_eq!(&haze[8..11], &[128; 3]);
    }

    #[test]
    fn cloudy_ovals_wrap_without_changing_the_atlas_or_poles() {
        const W: usize = 1024;
        let mut pixels = vec![128u8; W * (W / 2) * 4];
        zone_profile(7, &mut pixels, W);
        let texels = pixels.as_chunks::<4>().0;
        assert!(texels.iter().all(|p| p[..3] == [128; 3]));
        let rows = texels.as_chunks::<W>().0;
        for pole in [&rows[0], &rows[W / 2 - 1]] {
            assert!(pole.iter().all(|p| p[3] == pole[0][3]));
        }
        // Eddies cross the date line. Their steepest step across that
        // seam should be no larger than one inside the image.
        let seam = rows
            .iter()
            .map(|r| r[0][3].abs_diff(r[W - 1][3]))
            .max()
            .unwrap();
        let interior = rows
            .iter()
            .flat_map(|r| r.windows(2))
            .map(|p| p[0][3].abs_diff(p[1][3]))
            .max()
            .unwrap();
        assert!(seam > 0 && seam <= interior);
    }

    #[test]
    fn saturn_has_a_closed_annulus_and_full_radial_mip_chain() {
        let rings = ring_mesh();
        assert_eq!(rings.count_vertices(), 1024);
        let indices = rings.indices().unwrap();
        assert_eq!(indices.len(), 512 * 12);
        let end = indices.iter().skip(indices.len() - 12).collect::<Vec<_>>();
        assert_eq!(&end[..6], &[1022, 0, 1023, 1023, 0, 1]);
        let fields = ring_fields(false).unwrap();
        assert_eq!(fields.texture_descriptor.mip_level_count, 13);
        assert_eq!((fields.width(), fields.height()), (4096, 16));
        let rgba = fields.data.unwrap();
        let opacity = |r: f32| rgba[((r - INNER) / (OUTER - INNER) * 4096.) as usize * 4 + 3];
        // Dense B, translucent A, smoky C, Cassini Division and outer gap.
        assert!(opacity(1.70) > opacity(2.10));
        assert!(opacity(2.10) > opacity(1.32));
        assert!(opacity(1.94) < 64);
        assert_eq!(opacity(2.29), 0);
        // Check the mip used at a projected scale of about 100 px/radius.
        let offset: usize = (0..5).map(|i| (4096 >> i) * (16 >> i) * 4).sum();
        let mip = &rgba[offset..offset + 128 * 4];
        assert!(mip[62 * 4 + 3] > mip[87 * 4 + 3] + 80);
    }

    #[test]
    fn unresolved_ring_gaps_preserve_mean_transmission() {
        let belt = ring_fields(false).unwrap().data.unwrap();
        let light = ring_fields(true).unwrap();
        assert_eq!((light.width(), light.height()), (4096, 1));
        assert_eq!(light.texture_descriptor.format, TextureFormat::Rgba8Unorm);
        let pixels = light.data.unwrap();
        for (level, channel, mu) in [(6, 0, 0.11), (7, 1, 0.25)] {
            let span = 1 << level;
            let offset = 4 * (8192 - 8192 / span);
            for (i, slab) in belt[..4096 * 4].chunks_exact(span * 4).enumerate() {
                let mean = slab
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|p| (1. - f32::from(p[3]) / 255.).powf(1. / mu))
                    .sum::<f32>()
                    / span as f32;
                let filtered = f32::from(pixels[offset + i * 4 + channel]) / 255.;
                assert!((mean - filtered).abs() < 0.015);
            }
        }
    }
}
