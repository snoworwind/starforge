//! Camera-centred celestial sphere. The catalogue rotates in an inertial
//! frame, while cloud decks are anchored to each rotating planet.
use super::nav::{self, BODIES};
use bevy::{
    asset::RenderAssetUsages,
    image::{ImageAddressMode, ImageLoaderSettings, ImageSampler},
    prelude::*,
    render::render_resource::{AsBindGroup, ShaderType},
    shader::ShaderRef,
};

#[derive(Clone, Copy, Debug, ShaderType)]
struct SkyUniform {
    sun: Vec4,          // unit light direction and angular radius in radians
    horizon: Vec4,      // fog colour and atmospheric density at this height
    zenith: Vec4,       // linear colour and daylight factor
    weather: Vec4,      // radius, elevation and two wrapping wind phases
    layers: Vec4,       // density scale, cirrus top, optical depth and sulphur/dust flag
    limb: Vec4,         // scattering tint and share of the atmospheric limb
    inverse: Vec4,      // horizon to body-fixed
    planets: [Vec4; 9], // apparent direction and reflected flux, excluding resolved globes
    sidereal: Vec4,     // horizon to celestial equatorial
}

#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
pub(super) struct Sky {
    #[texture(0)]
    #[sampler(1)]
    stars: Handle<Image>,
    #[texture(2)]
    #[sampler(3)]
    banks: Handle<Image>,
    #[uniform(4)]
    params: SkyUniform,
}

impl Material for Sky {
    fn fragment_shader() -> ShaderRef {
        "voyage/sky/celestial.wesl".into()
    }
    fn enable_prepass() -> bool {
        false
    }
    fn enable_shadows() -> bool {
        false
    }
}

pub(super) fn install(app: &mut App) {
    app.add_plugins(MaterialPlugin::<Sky>::default());
}

pub(super) fn spawn(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    skies: &mut Assets<Sky>,
    server: &AssetServer,
) -> Entity {
    let load = |path: &'static str| {
        server
            .load_builder()
            .with_settings(move |s: &mut ImageLoaderSettings| {
                s.is_srgb = true;
                s.asset_usage = RenderAssetUsages::RENDER_WORLD;
                s.sampler = ImageSampler::linear();
                let sampling = s.sampler.get_or_init_descriptor();
                sampling.address_mode_u = ImageAddressMode::Repeat;
            })
            .load(path)
    };
    let sky = skies.add(Sky {
        stars: load("voyage/sky/catalog.jpg"),
        banks: super::clouds::banks(server),
        params: parameters(2, 1.0e6, Vec3::Y, 0., Quat::IDENTITY),
    });
    let shell = Sphere::new(80_000_000.)
        .mesh()
        .ico(3)
        .expect("icosphere detail fits u16")
        .with_inverted_winding()
        .expect("triangle mesh");
    commands
        .spawn((
            Name::new("Sol celestial sphere"),
            Mesh3d(meshes.add(shell)),
            MeshMaterial3d(sky),
        ))
        .id()
}

fn ramp(low: f32, high: f32, value: f32) -> f32 {
    let t = ((value - low) / (high - low)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

fn haze(body: usize, height: f32) -> Vec3 {
    let (noon, dusk) = match body {
        1 => (Vec3::new(0.94, 0.57, 0.21), Vec3::new(0.73, 0.19, 0.034)),
        2 => (Vec3::new(0.46, 0.65, 0.86), Vec3::new(0.86, 0.32, 0.135)),
        4 => (Vec3::new(0.76, 0.43, 0.245), Vec3::new(0.29, 0.345, 0.45)),
        _ => return Vec3::ZERO,
    };
    let day = ramp(-0.158, 0.076, height);
    let colour = dusk.lerp(noon, ramp(-0.017, 0.346, height));
    Vec3::new(0.0012, 0.0028, 0.0061).lerp(colour, day)
}

/// Shared with the terrain's distance fog to avoid a discontinuous skyline.
pub(super) fn ambient_horizon(p: nav::Position, utc: f64, mu: f32) -> Color {
    let c = haze(p.body, mu) * (0.05 + 0.95 * nav::eclipse(p.body, p.world(), utc));
    Color::linear_rgb(c.x, c.y, c.z)
}

/// Move the limb from the forward-facing atmosphere mesh onto the sky
/// before the eye passes inside the shell, where backface culling hides it.
pub(super) fn limb_weight(body: usize, altitude: f32) -> f32 {
    let shell = BODIES[body].radius as f32 * super::planets::AIR[body][3];
    if !matches!(body, 1 | 2 | 4) {
        return 0.;
    }
    1. - ramp(shell * 1.18, shell * 3.45, altitude)
}

// J2000 ecliptic to equatorial catalogue. X is the vernal equinox,
// Y the celestial pole and -Z the direction of increasing RA.
pub(super) fn equatorial(body: usize, utc: f64) -> Quat {
    Quat::from_rotation_x(23.439291_f32.to_radians()) * nav::body_to_inertial(body, utc).as_quat()
}

fn parameters(body: usize, altitude: f32, sun: Vec3, seconds: f64, tangent: Quat) -> SkyUniform {
    let b = &BODIES[body];
    let radius = b.radius as f32;
    let (noon, scale, layers) = match body {
        1 => (
            Vec3::new(0.65, 0.398, 0.098),
            19_700.,
            Vec4::new(19_700., 61_000., 3.1, 1.),
        ),
        2 => (
            Vec3::new(0.034, 0.183, 0.521),
            8_400.,
            Vec4::new(8_400., 0., 0., 0.),
        ),
        4 => (
            Vec3::new(0.247, 0.124, 0.068),
            10_800.,
            Vec4::new(10_800., 30_000., 0.14, 2.),
        ),
        _ => (Vec3::ZERO, 0., Vec4::ZERO),
    };
    let density = if scale > 0. {
        (-altitude.max(0.) / scale).exp()
    } else {
        0.
    };
    let sun = sun.try_normalize().unwrap_or(Vec3::Y);
    let day = ramp(-0.18, 0.19, sun.y);
    let zenith = Vec3::new(0.0008, 0.0017, 0.0045).lerp(noon, day);
    let inertial = equatorial(body, seconds) * tangent.inverse();
    SkyUniform {
        sun: sun.extend(0.00465047 * super::solar_flux(body, seconds).sqrt()),
        planets: [Vec4::ZERO; 9],
        horizon: haze(body, sun.y).extend(density),
        zenith: zenith.extend(day),
        weather: Vec4::new(
            radius,
            altitude,
            (seconds / 7100.).fract() as f32,
            (seconds / 17900.).fract() as f32,
        ),
        layers,
        limb: Vec4::from_array(super::planets::AIR[body]).with_w(limb_weight(body, altitude)),
        inverse: tangent.inverse().to_array().into(),
        sidereal: inertial.to_array().into(),
    }
}

pub(super) fn update(
    skies: &mut Assets<Sky>,
    body: usize,
    altitude: f32,
    sun: Vec3,
    seconds: f64,
    tangent: Quat,
    observer: bevy::math::DVec3,
) {
    let mut params = parameters(body, altitude, sun, seconds, tangent);
    let visible = nav::eclipse(body, observer, seconds);
    let attenuation = Vec4::splat(0.05 + 0.95 * visible).with_w(1.);
    params.zenith *= attenuation;
    params.horizon *= attenuation;
    let spin = nav::body_to_inertial(body, seconds);
    let eye = nav::solar_position(body, seconds) + spin * observer;
    for (id, b) in BODIES.iter().enumerate() {
        if id == body || matches!((body, id), (2, 3) | (3, 2)) {
            continue;
        }
        let centre = nav::solar_position(id, seconds);
        let delta = centre - eye;
        let direction = tangent * (spin.inverse() * delta.normalize()).as_vec3();
        let phase = centre
            .normalize()
            .dot(delta.normalize())
            .clamp(-1., 1.)
            .acos();
        let lambert =
            (phase.sin() + (std::f64::consts::PI - phase) * phase.cos()) / std::f64::consts::PI;
        let albedo = [0.14, 0.69, 0.43, 0.12, 0.17, 0.54, 0.50, 0.49, 0.44][id];
        let flux = (b.radius / delta.length()).powi(2)
            * albedo
            * lambert
            * super::solar_flux(id, seconds) as f64;
        params.planets[id] = direction.extend((flux * 2.1e9).clamp(0., 12.) as f32);
    }

    for (_, sky) in skies.iter_mut() {
        sky.params = params;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sky_has_no_air_on_the_moon_or_mercury_and_fades_by_orbit() {
        for i in 0..BODIES.len() {
            let sky = |h| parameters(i, h, Vec3::Y, 0., Quat::IDENTITY);
            assert_eq!(sky(0.).horizon.w > 0., matches!(i, 1 | 2 | 4));
            assert!(sky(800_000.).horizon.w < 0.00001);
            assert!(sky(0.).sun.w > 0.);
        }
    }

    #[test]
    fn the_sky_owns_the_limb_before_crossing_the_outer_shell() {
        for body in [1, 2, 4] {
            let h = BODIES[body].radius as f32 * super::super::planets::AIR[body][3];
            assert_eq!(limb_weight(body, h + 2000.), 1.);
            assert_eq!(limb_weight(body, h * 4.), 0.);
            assert!((0.4..0.8).contains(&limb_weight(body, h * 2.)));
        }
    }

    #[test]
    fn celestial_direction_survives_ground_spin_and_parallel_transport() {
        for (i, b) in BODIES.iter().enumerate() {
            let t = 1_700_000_000. + b.day.abs() * 86_400. * 0.37;
            let tangent = Quat::from_rotation_z(1.37);
            let params = parameters(i, 100., Vec3::Y, t, tangent);
            let direction = tangent * super::super::nav::sun(i, t).as_vec3();
            let fixed = Quat::from_array(params.sidereal.to_array()) * direction;
            let expected = Quat::from_rotation_x(23.439291_f32.to_radians())
                * (-nav::solar_position(i, t)).normalize().as_vec3();
            assert!(fixed.distance(expected) < 1.0e-5);
        }
    }
}
