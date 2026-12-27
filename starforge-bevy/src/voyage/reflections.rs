//! Sol image-based lighting. Only the *directional light field* is stored in
//! cubemaps. The globe reflected in it is a ray/sphere intersection, in the
//! same east/up/south frame as the ship. No extra cameras or scene passes.
use super::{GameState, Passport, Position, nav, sky, terrain};
use bevy::{
    asset::RenderAssetUsages,
    image::ImageSampler,
    light::{AtmosphereEnvironmentMapLight, GeneratedEnvironmentMapLight},
    prelude::*,
    render::render_resource::{
        Extent3d, TextureDimension, TextureFormat, TextureViewDescriptor, TextureViewDimension,
    },
    tasks::{AsyncComputeTaskPool, Task, futures::check_ready},
};

pub(super) fn install(app: &mut App) {
    app.add_systems(OnEnter(GameState::Voyage), enter)
        .add_systems(PostUpdate, refresh.run_if(in_state(GameState::Voyage)))
        .add_systems(OnExit(GameState::Voyage), exit);
}

// The main camera survives both modes. Bevy's atmosphere observer owns its
// generated lights, so let it rebuild them when restoring an atmosphere.
#[derive(Resource)]
struct Reflections {
    camera: Entity,
    atmosphere: Option<AtmosphereEnvironmentMapLight>,
    generated: Option<GeneratedEnvironmentMapLight>,
    original: Option<EnvironmentMapLight>,
    active: Option<Probe>,
    pending: Option<(Probe, Task<(Image, Image)>)>,
}

type Previous = (
    Entity,
    Option<&'static AtmosphereEnvironmentMapLight>,
    Option<&'static GeneratedEnvironmentMapLight>,
    Option<&'static EnvironmentMapLight>,
);

fn enter(mut commands: Commands, camera: Single<Previous, With<Camera3d>>) {
    let (camera, atmosphere, generated, original) = *camera;
    commands.insert_resource(Reflections {
        camera,
        atmosphere: atmosphere.cloned(),
        generated: generated.cloned(),
        original: original.cloned(),
        active: None,
        pending: None,
    });
    commands.entity(camera).remove::<(
        AtmosphereEnvironmentMapLight,
        GeneratedEnvironmentMapLight,
        EnvironmentMapLight,
    )>();
}

fn exit(mut commands: Commands, state: Res<Reflections>) {
    let mut camera = commands.entity(state.camera);
    camera.remove::<EnvironmentMapLight>();
    if let Some(atmosphere) = state.atmosphere.clone() {
        camera.insert(atmosphere);
    } else {
        if let Some(light) = state.generated.clone() {
            camera.insert(light);
        }
        if let Some(light) = state.original.clone() {
            camera.insert(light);
        }
    }
    commands.remove_resource::<Reflections>();
}

fn refresh(
    mut commands: Commands,
    pass: Res<Passport>,
    mut state: ResMut<Reflections>,
    mut images: ResMut<Assets<Image>>,
) {
    let now = Probe::new(pass.log.eye(), pass.log.utc);
    // Never leave an inner-planet exposure bound during an outer-planet jump.
    if state.active.is_some_and(|p| p.body != now.body) {
        commands
            .entity(state.camera)
            .remove::<EnvironmentMapLight>();
        state.active = None;
    }
    if let Some((old, task)) = &mut state.pending {
        if old.body != now.body {
            state.pending = None;
        } else if let Some((diffuse, specular)) = check_ready(task) {
            let baked = *old;
            commands.entity(state.camera).insert(EnvironmentMapLight {
                diffuse_map: images.add(diffuse),
                specular_map: images.add(specular),
                // Match scene::sync's irradiance compensation and EV100.
                intensity: 7200. * super::solar_flux(baked.body, pass.log.utc).clamp(0.004, 6.8),
                ..default()
            });
            state.active = Some(baked);
            state.pending = None;
        }
    }
    if state.pending.is_none() && state.active.is_none_or(|p| !p.matches(now)) {
        state.pending = Some((
            now,
            AsyncComputeTaskPool::get().spawn(async move { bake(now) }),
        ));
    }
}

#[derive(Clone, Copy)]
struct Probe {
    body: usize,
    frame: Mat3,
    inertial: Mat3,
    sun: Vec3,
    // Planet angular radius is asin(radius / observer distance).
    radius: f32,
    air: f32,
    horizon: Vec3,
    zenith: Vec3,
    transmission: Vec3,
    bounce: Vec3,
    ground: Vec3,
}

/// Match direct sunlight and the reflected sky across the atmosphere.
/// The altitude law is continuous and the tangent path stays finite.
pub(super) fn sunlight(b: usize, altitude: f64, sun_y: f32) -> (f32, Vec3, Vec3) {
    let scale = match b {
        1 => 19_700.,
        2 => 8400.,
        4 => 10_800.,
        _ => 0.,
    };
    let air = if scale > 0. {
        (-(altitude as f32).max(0.) / scale).exp()
    } else {
        0.
    };
    let (zenith, optical_depth) = match b {
        1 => (Vec3::new(0.65, 0.398, 0.098), Vec3::new(0.53, 0.71, 1.04)),
        2 => (Vec3::new(0.034, 0.183, 0.521), Vec3::new(0.07, 0.13, 0.28)),
        4 => (Vec3::new(0.247, 0.124, 0.068), Vec3::new(0.13, 0.19, 0.27)),
        _ => (Vec3::ZERO, Vec3::ZERO),
    };
    // Beer-Lambert transmission. Finite tangent air mass keeps sunrise
    // continuous as the sun dips below the observer's horizon.
    let path = air / (0.003 + sun_y.max(0.).powi(2)).sqrt();
    let transmission = (-optical_depth * path).exp();
    (air, zenith, transmission)
}

impl Probe {
    fn new(p: Position, seconds: f64) -> Self {
        let b = p.body;
        let frame = p.frame();
        let sun = (frame.transpose() * nav::sun(b, seconds)).as_vec3();
        let height = if b < 5 && p.altitude < 100_000. {
            terrain::height(b, p.up)
        } else {
            0.
        };
        let horizon = sky::ambient_horizon(p, seconds, sun.y)
            .to_linear()
            .to_vec3();
        let (air, zenith, transmission) = sunlight(b, p.altitude, sun.y);
        let eclipse = nav::eclipse(b, p.world(), seconds);
        let transmission = transmission * eclipse;
        let zenith = zenith * (0.05 + 0.95 * eclipse);
        let zenith = zenith * ((sun.y + 0.12) * 5.).clamp(0., 1.);
        let ground = match b {
            0 => Vec3::new(0.17, 0.15, 0.13),
            1 => Vec3::new(0.68, 0.38, 0.14),
            2 if height <= 0. => Vec3::new(0.022, 0.12, 0.24),
            2 => Vec3::new(0.12, 0.21, 0.073).lerp(
                Vec3::new(0.86, 0.93, 1.),
                ((height as f32 - 1900.) / 2200.).clamp(0., 1.),
            ),
            3 => Vec3::new(0.17, 0.16, 0.15),
            4 => Vec3::new(0.46, 0.16, 0.059),
            5 => Vec3::new(0.86, 0.64, 0.44),
            6 => Vec3::new(0.83, 0.69, 0.44),
            7 => Vec3::new(0.25, 0.74, 0.82),
            _ => Vec3::new(0.075, 0.25, 0.81),
        };
        // A Lambertian horizontal surface receives the cosine integral of
        // our quartic horizon gradient. Sum a bounded series of additional
        // bounces between soil and atmosphere, retaining the spectral tint.
        let dome = zenith.lerp(horizon, 1. / 15.) * air;
        let returned = (Vec3::ONE - transmission) * (0.24 * air) * ground;
        let bounce = (dome + 0.002) / (Vec3::ONE - returned);
        let sidereal = Mat3::from_quat(super::sky::equatorial(b, seconds));
        Self {
            body: b,
            frame: frame.as_mat3(),
            inertial: sidereal * frame.as_mat3(),
            sun,
            radius: ((p.radius() + height) / (p.radius() + p.altitude)).min(1.) as f32,
            air,
            horizon,
            zenith,
            transmission,
            bounce,
            ground,
        }
    }

    // Check the angular size rather than linear altitude. Walking and
    // turning the camera do not trigger continuous re-filtering.
    fn matches(self, other: Self) -> bool {
        self.body == other.body
            && (self.radius.asin() - other.radius.asin()).abs() < 0.045
            && (self.air - other.air).abs() < 0.085
            && self.sun.distance_squared(other.sun) < 0.025_f32.powi(2)
            && self.transmission.distance_squared(other.transmission) < 0.01
            && self.ground.distance_squared(other.ground) < 0.01
            && self.frame.y_axis.distance_squared(other.frame.y_axis) < 0.0025
            && self.inertial.x_axis.distance_squared(other.inertial.x_axis) < 0.004
    }

    fn albedo(self, n: Vec3) -> Vec3 {
        // Reuse the geodetic Earth relief for ocean/continent silhouettes.
        // At ground scale use the local material underneath the observer.
        if self.body == 2 && self.radius < 0.994 {
            const EARTH: &[u8] = include_bytes!("dem/earth.bin");
            let u = (-n.z).atan2(n.x) / std::f32::consts::TAU + 0.5;
            let v = 0.5 - n.y.clamp(-1., 1.).asin() / std::f32::consts::PI;
            let i = 2 * ((u * 1440.) as usize % 1440 + 1440 * ((v * 720.) as usize).min(719));
            let land = i16::from_le_bytes([EARTH[i], EARTH[i + 1]]);
            let color = if land > 3000 || n.y.abs() > 0.955 {
                Vec3::splat(0.8)
            } else if land > 0 {
                Vec3::new(0.24, 0.28, 0.12)
            } else {
                Vec3::new(0.009, 0.047, 0.125)
            };
            let bank = (19. * n.y + (13. * n.x).sin() + (7. * n.z).sin()).cos();
            let detail = (51. * n.x + (77. * n.z).sin()).sin();
            let cover = (1.36 * bank + 0.19 * detail - 0.47).clamp(0., 1.);
            return color.lerp(Vec3::new(0.68, 0.79, 0.95), cover * cover);
        }
        if self.body == 1 && self.radius < 0.99 {
            return Vec3::new(0.94, 0.81, 0.56);
        }
        if matches!(self.body, 5 | 6) {
            return self.ground * (0.83 + 0.17 * (n.y * 46.).cos() + 0.06 * (n.y * 147.).sin());
        }
        self.ground
    }

    fn radiance(self, ray: Vec3) -> Vec3 {
        let sun = self.sun;
        let cos = ray.dot(sun).max(0.);
        let limb = (1. - self.radius * self.radius).sqrt();
        let rim = ray.y + limb;
        let mut light;
        let mut distance = f32::INFINITY;
        if rim < 0. {
            // Sphere intersection in units of observer distance. Use the
            // illuminated hemisphere, not a constant blue lower hemisphere.
            let t = -ray.y - (ray.y * ray.y - limb * limb).max(0.).sqrt();
            distance = t;
            let n = (Vec3::Y + ray * t).normalize_or_zero();
            let incidence = n.dot(sun).max(0.);
            let soil = self.albedo(self.frame * n);
            let variation = 0.95 + 0.09 * (ray.x * 19. + (ray.z * 31.).sin()).sin();
            // E / pi for a sunlit Lambertian surface at 1 AU. The same
            // inverse-square scaling as the direct light is applied on upload.
            let daylight = 117_000. / (7200. * std::f32::consts::PI);
            light = soil * (self.bounce + self.transmission * (daylight * incidence)) * variation;
            if self.body == 2 {
                // Blue air at grazing incidence and a compact, warm ocean
                // glint. Soil red is lowest over unobscured water, fading the
                // glint continuously under clouds and over ice.
                let edge = (1. - (-ray.dot(n)).max(0.)).powi(3);
                light += Vec3::new(0.12, 0.67, 1.85) * edge * (incidence + 0.015);
                let water = (1. - 10. * soil.x).clamp(0., 1.);
                let spec = ray.reflect(n).dot(sun).max(0.).powi(64);
                light += self.transmission
                    * Vec3::new(1., 0.91, 0.76)
                    * (spec * water * incidence * (6. + 36. * edge));
            }
        } else {
            // Low-order approximation of the same moving Milky Way as the
            // sky catalogue. Equatorial coordinates have +Y north, -Z east.
            let d = self.inertial * ray;
            let latitude = d.dot(Vec3::new(-0.868, 0.456, 0.198));
            let centre = d.dot(Vec3::new(-0.055, -0.484, 0.873)).max(0.);
            let band = (-54. * latitude * latitude).exp();
            let space = Vec3::new(0.0026, 0.0049, 0.0097)
                + Vec3::new(0.016, 0.022, 0.036) * band
                + Vec3::new(0.18, 0.108, 0.057) * (band * centre.powi(8));
            let horizon = (1. - ray.y.max(0.)).powi(4);
            let atmosphere = self.zenith.lerp(self.horizon, horizon);
            light = space.lerp(atmosphere, self.air);
            // A sunlit atmospheric limb subtends less than one texel in
            // orbit. Spread the tangent path into a narrow, filtered arc.
            if self.body == 2 {
                let tangent = sun.y - ray.y * ray.dot(sun);
                let arc = (-rim * 68.).exp() * tangent.max(0.) * self.radius * (1. - self.air);
                light += Vec3::new(0.27, 1.17, 3.1) * arc;
            }
            // Resolve the solar aureole, leaving the disk to the key light.
            let halo = cos.powi(40) * (0.17 + 0.93 * self.air) + cos.powi(320) * 2.45;
            light += self.transmission
                * Vec3::new(1., 0.89, 0.72)
                * halo
                * ((sun.y + limb + 0.08) * 7.).clamp(0., 1.);
        }
        if self.body == 6 {
            // Intersect Saturn's equatorial ring plane in body coordinates.
            let dir = self.frame * ray;
            let eye = self.frame.y_axis;
            if dir.y.abs() > 1e-5 {
                let t = -eye.y / dir.y;
                let d = (eye + dir * t).length() / self.radius;
                if t > 0. && t < distance && (1.11..2.33).contains(&d) && !(1.95..2.03).contains(&d)
                {
                    light = light.lerp(self.ground, 0.43 + 0.2 * (d * 72.).sin());
                }
            }
        }
        light
    }
}

const SIZE: usize = 128;
const LEVELS: usize = SIZE.ilog2() as usize + 1;

// WebGPU faces +X,-X,+Y,-Y,+Z,-Z. Bevy's environment_map.wesl flips Z
// when it samples the left-handed cube, so invert that here as well.
fn direction(face: usize, u: f32, v: f32) -> Vec3 {
    match face {
        0 => Vec3::new(1., -v, u),
        1 => Vec3::new(-1., -v, -u),
        2 => Vec3::new(u, 1., -v),
        3 => Vec3::new(u, -1., v),
        4 => Vec3::new(u, -v, -1.),
        _ => Vec3::new(-u, -v, 1.),
    }
    .normalize()
}

fn face_uv(d: Vec3) -> (usize, f32, f32) {
    let a = d.abs();
    if a.x >= a.y.max(a.z) {
        (usize::from(d.x < 0.), d.z / d.x, -d.y / a.x)
    } else if a.y > a.z {
        (2 + usize::from(d.y < 0.), d.x / a.y, -d.z / d.y)
    } else {
        (4 + usize::from(d.z > 0.), -d.x / d.z, -d.y / a.z)
    }
}

#[cfg_attr(not(test), allow(dead_code))]
fn lookup(d: Vec3) -> usize {
    let (face, u, v) = face_uv(d);
    let texel = |x| (((x + 1.) * (SIZE as f32 / 2.)) as usize).min(SIZE - 1);
    (face * SIZE + texel(v)) * SIZE + texel(u)
}

fn sample_level(mip: &[Vec3], size: usize, d: Vec3) -> Vec3 {
    let (face, u, v) = face_uv(d);
    let fx = ((u + 1.) * (size as f32 * 0.5) - 0.5).clamp(0., (size - 1) as f32);
    let fy = ((v + 1.) * (size as f32 * 0.5) - 0.5).clamp(0., (size - 1) as f32);
    let x0 = fx.floor() as usize;
    let y0 = fy.floor() as usize;
    let x1 = (x0 + 1).min(size - 1);
    let y1 = (y0 + 1).min(size - 1);
    let tx = fx - x0 as f32;
    let ty = fy - y0 as f32;
    let off = face * size * size;
    let c00 = mip[off + y0 * size + x0];
    let c10 = mip[off + y0 * size + x1];
    let c01 = mip[off + y1 * size + x0];
    let c11 = mip[off + y1 * size + x1];
    c00.lerp(c10, tx).lerp(c01.lerp(c11, tx), ty)
}

fn downsample_cube(src: &[Vec3], size: usize) -> Vec<Vec3> {
    let next = (size / 2).max(1);
    let mut out = Vec::with_capacity(6 * next * next);
    for face in 0..6 {
        let base = face * size * size;
        for y in 0..next {
            let y0 = (2 * y).min(size - 1);
            let y1 = (y0 + 1).min(size - 1);
            for x in 0..next {
                let x0 = (2 * x).min(size - 1);
                let x1 = (x0 + 1).min(size - 1);
                let sum = src[base + y0 * size + x0]
                    + src[base + y0 * size + x1]
                    + src[base + y1 * size + x0]
                    + src[base + y1 * size + x1];
                out.push(sum * 0.25);
            }
        }
    }
    out
}

fn directions(size: usize, face: usize) -> impl Iterator<Item = Vec3> {
    let coordinate = move |i| (i as f32 + 0.5) * (2. / size as f32) - 1.;
    (0..size * size).map(move |i| direction(face, coordinate(i % size), coordinate(i / size)))
}

// RGB9E5 holds HDR radiance in four bytes without an extra half-float crate.
// Pick the smallest shared exponent that admits the rounded peak mantissa.
fn pack(rgb: Vec3) -> [u8; 4] {
    let rgb = rgb.clamp(Vec3::ZERO, Vec3::splat(65408.));
    let peak = rgb.max_element();
    let mut e = (peak.to_bits() >> 23).saturating_sub(111);
    let scale = |e: u32| f32::from_bits((151 - e) << 23);
    if peak * scale(e) >= 511.5 {
        e += 1;
    }
    let q = (rgb * scale(e) + 0.5).as_uvec3();
    (q.x | q.y << 9 | q.z << 18 | e << 27).to_le_bytes()
}

// Importance-sample the GGX half vector for V=N, then reflect V about it.
// At roughness 1 this reduces to a cosine-weighted diffuse convolution.
// Accumulating in direction space allows every kernel to cross face seams.
fn kernel(roughness: f32, count: usize) -> Vec<Vec4> {
    let alpha2 = roughness.powi(4);
    let mut sum = 0.;
    let mut samples = Vec::with_capacity(count);
    for k in 0..count {
        let u = (k as f32 + 0.5) / (count as f32 * (1. + alpha2));
        let z = 2. * (1. - u) / (1. + (alpha2 - 1.) * u) - 1.;
        let r = (1. - z * z).max(0.).sqrt();
        let (s, c) = (k as f32 * 2.399_963_1).sin_cos();
        samples.push(Vec4::new(c * r, s * r, z, z));
        sum += z;
    }
    for sample in &mut samples {
        sample.w /= sum;
    }
    samples
}

fn cube(size: usize, levels: usize, data: Vec<u8>) -> Image {
    let mut image = Image::new_uninit(
        Extent3d {
            width: size as u32,
            height: size as u32,
            depth_or_array_layers: 6,
        },
        TextureDimension::D2,
        TextureFormat::Rgb9e5Ufloat,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.data = Some(data);
    image.texture_descriptor.mip_level_count = levels as u32;
    image.texture_view_descriptor = Some(TextureViewDescriptor {
        dimension: Some(TextureViewDimension::Cube),
        ..default()
    });
    image.sampler = ImageSampler::linear();
    image
}

fn bake(probe: Probe) -> (Image, Image) {
    const DIFFUSE: usize = 8;
    let base: Vec<_> = (0..6)
        .flat_map(|face| directions(SIZE, face))
        .map(|ray| probe.radiance(ray))
        .collect();
    // Build a pre-filtered box pyramid so wider roughness lobes sample
    // variance-reduced lower mips with fewer taps and better cache locality.
    let mut pyramid = Vec::with_capacity(4);
    pyramid.push((SIZE, base));
    for _ in 0..3 {
        let (prev_size, prev_data) = pyramid.last().unwrap();
        let next = downsample_cube(prev_data, *prev_size);
        pyramid.push(((*prev_size / 2).max(1), next));
    }
    let kernels: Vec<_> = (1..LEVELS)
        .map(|level| {
            let taps = (16 + 8 * level).min(48);
            kernel(level as f32 / (LEVELS - 1) as f32, taps)
        })
        .collect();
    let cosine = kernels.last().unwrap();
    let filtered = |src: &[Vec3], src_size: usize, n: Vec3, taps: &[Vec4]| {
        let (s, t) = n.any_orthonormal_pair();
        let mut color = Vec3::ZERO;
        for sample in taps {
            color +=
                sample_level(src, src_size, s * sample.x + t * sample.y + n * sample.z) * sample.w;
        }
        color
    };
    // Image defaults to layer-major order, all levels of one face together.
    let mut diffuse = Vec::with_capacity(6 * DIFFUSE * DIFFUSE * 4);
    let mut specular = Vec::with_capacity(8 * SIZE * SIZE * 4);
    let (coarse_size, coarse_mip) = pyramid.last().unwrap();
    for face in 0..6 {
        // The distant probe sees a full hemisphere, while a recessed hull
        // receives less diffuse sky and the scene also supplies ambient.
        // Keep the specular chain at full radiance for exposed alloy.
        let indirect = 0.47 + 0.13 * probe.air;
        diffuse.extend(
            directions(DIFFUSE, face)
                .flat_map(|n| pack(filtered(coarse_mip, *coarse_size, n, cosine) * indirect)),
        );
        let (_, base_mip) = &pyramid[0];
        let start = face * SIZE * SIZE;
        specular.extend(
            base_mip[start..start + SIZE * SIZE]
                .iter()
                .flat_map(|&v| pack(v)),
        );
        for (i, taps) in kernels.iter().enumerate() {
            let (src_size, src_mip) = &pyramid[i.min(pyramid.len() - 1)];
            specular.extend(
                directions(SIZE >> (i + 1), face)
                    .flat_map(|n| pack(filtered(src_mip, *src_size, n, taps))),
            );
        }
    }
    (cube(DIFFUSE, 1, diffuse), cube(SIZE, LEVELS, specular))
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::ecs::system::RunSystemOnce;

    fn unpack(bytes: &[u8]) -> Vec3 {
        let v = u32::from_le_bytes(bytes.try_into().unwrap());
        let channel = |shift: u32| ((v >> shift) & 511) as f32;
        Vec3::new(channel(0), channel(9), channel(18)) * 2_f32.powi((v >> 27) as i32 - 24)
    }

    #[test]
    fn handedness_and_hdr_encoding() {
        for face in 0..6 {
            for (i, d) in directions(SIZE, face).enumerate() {
                assert_eq!(lookup(d), face * SIZE * SIZE + i);
            }
        }
        assert_eq!(direction(4, 0., 0.), Vec3::NEG_Z);
        assert_eq!(direction(3, 0., 0.), Vec3::NEG_Y);
        for peak in [0., 0.00001, 0.019, 0.9999, 1., 17., 65408.] {
            let color = Vec3::new(peak, 0.42 * peak, 0.09 * peak);
            assert!(color.distance(unpack(&pack(color))) <= peak / 240. + 1e-7);
        }
    }

    #[test]
    fn planet_size_daylight_and_ground_tints_follow_the_observer() {
        for (b, body) in nav::BODIES.iter().enumerate() {
            // Reference sites can now be at night. Put the observer on
            // the illuminated meridian for the day vs shadow comparison.
            let mut p = Position::anchor(b);
            p.up = nav::normal(body.lat, nav::lat_lon(nav::sun(b, 0.)).1);
            p.east = nav::east(p.up);
            let orbit = Probe::new(p, 0.);
            let mut rotated = p;
            rotated.yaw = 2.;
            assert!(orbit.matches(Probe::new(rotated, 0.)));
            assert!(!orbit.matches(Probe::new(p, body.day.abs() * 43_200.)));
            assert!(orbit.radius < 0.6);
            assert_eq!(orbit.air, 0.);
            let sunlit = orbit.radiance(Vec3::NEG_Y);
            assert!(sunlit.is_finite() && sunlit.min_element() > 0.);
            let shadow = Probe {
                sun: Vec3::NEG_Y,
                ..orbit
            };
            assert!(sunlit.length() > shadow.radiance(Vec3::NEG_Y).length());
            if b < 5 {
                let mut landed = p;
                landed.altitude = terrain::height(b, p.up);
                let site = Probe::new(landed, 0.);
                assert!(!site.matches(orbit));
                assert_eq!(site.radius, 1.);
                assert_eq!(site.air > 0., matches!(b, 1 | 2 | 4));
                let ground = site.radiance(Vec3::NEG_Y);
                if b == 4 {
                    assert!(ground.x > 4. * ground.z);
                }
                if b == 2 {
                    assert!(site.radiance(Vec3::Y).z > 3. * site.radiance(Vec3::Y).x);
                }
            }
        }
    }

    #[test]
    fn orbit_separates_the_sunlit_limb_from_deep_space() {
        let probe = Probe {
            sun: Vec3::X,
            ..Probe::new(Position::anchor(2), 0.)
        };
        let limb = (1. - probe.radius * probe.radius).sqrt();
        let arc = probe.radiance(Vec3::new(probe.radius, -limb + 0.001, 0.).normalize());
        let space = probe.radiance(Vec3::Y);
        assert!(arc.z > 4. * arc.x && arc.z > 10. * space.z);
        assert!(probe.radiance(Vec3::X).x > 2.);
        assert!(probe.radiance(Vec3::NEG_X).max_element() < 0.25);
    }

    #[test]
    fn roughness_mips_and_diffuse_integral_preserve_energy() {
        let mut p = Position::anchor(2);
        p.altitude = terrain::height(2, p.up);
        let probe = Probe::new(p, 0.);
        let (diffuse, specular) = bake(probe);
        assert_eq!(specular.texture_descriptor.mip_level_count as usize, LEVELS);
        assert_eq!(specular.texture_descriptor.size.depth_or_array_layers, 6);
        assert_eq!(
            specular.texture_descriptor.format,
            TextureFormat::Rgb9e5Ufloat
        );
        assert_eq!(
            specular.texture_view_descriptor.unwrap().dimension,
            Some(TextureViewDimension::Cube)
        );
        let data = specular.data.unwrap();
        let stride = 4 * (0..LEVELS).map(|m| (SIZE >> m).pow(2)).sum::<usize>();
        assert_eq!(data.len(), 6 * stride);
        for face in 0..6 {
            let off = face * stride;
            let expected = probe.radiance(directions(SIZE, face).next().unwrap());
            assert!(expected.distance(unpack(&data[off..off + 4])) < 0.01);
        }
        let irradiance = diffuse.data.unwrap();
        assert_eq!(irradiance.len(), 6 * 8 * 8 * 4);
        assert!(
            irradiance
                .as_chunks::<4>()
                .0
                .iter()
                .map(|v| unpack(v))
                .all(|v| v.is_finite() && v.max_element() > 0.)
        );
        for level in 1..LEVELS {
            let taps = kernel(level as f32 / (LEVELS - 1) as f32, 24 * level);
            assert!(
                taps.iter()
                    .all(|v| v.z >= 0. && v.truncate().is_normalized())
            );
            assert!((taps.iter().map(|v| v.w).sum::<f32>() - 1.).abs() < 1e-5);
        }
    }

    #[test]
    fn restores_the_camera_and_releases_the_cache() {
        let mut world = World::new();
        let camera = world
            .spawn((
                Camera3d::default(),
                EnvironmentMapLight {
                    intensity: 87.,
                    ..default()
                },
            ))
            .id();
        world.run_system_once(enter).unwrap();
        assert!(world.get::<EnvironmentMapLight>(camera).is_none());
        world
            .entity_mut(camera)
            .insert(EnvironmentMapLight::default());
        world.run_system_once(exit).unwrap();
        assert_eq!(
            world.get::<EnvironmentMapLight>(camera).unwrap().intensity,
            87.
        );
        assert!(!world.contains_resource::<Reflections>());

        world
            .entity_mut(camera)
            .insert(AtmosphereEnvironmentMapLight {
                intensity: 0.37,
                ..default()
            });
        world.run_system_once(enter).unwrap();
        assert!(world.get::<AtmosphereEnvironmentMapLight>(camera).is_none());
        world.run_system_once(exit).unwrap();
        assert_eq!(
            world
                .get::<AtmosphereEnvironmentMapLight>(camera)
                .unwrap()
                .intensity,
            0.37
        );
    }
}
