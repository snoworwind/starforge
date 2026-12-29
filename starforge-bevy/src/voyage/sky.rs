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
    zenith: Vec4,       // noon colour and solar glare transmission
    weather: Vec4,      // radius, elevation and two wrapping wind phases
    layers: Vec4,       // density scale, cirrus top, optical depth and sulphur/dust flag
    optical: Vec4,      // zenith extinction (RGB), unobscured fraction of Sun
    inverse: Vec4,      // horizon to body-fixed
    planets: [Vec4; 9], // apparent direction and reflected flux, excluding resolved globes
    sidereal: Vec4,     // horizon to celestial equatorial
    occultor: Vec4,
    solar_disc: Vec4,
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
    banks: Handle<Image>,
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
        banks,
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

/// The direct beam, sky and cloud deck use the same exponential atmosphere.
pub(super) struct Atmosphere {
    pub scale: f32,
    pub extinction: Vec3,
    pub zenith: Vec3,
}

pub(super) fn atmosphere(body: usize) -> Option<Atmosphere> {
    let (scale, extinction, zenith) = match body {
        1 => (
            19_700.,
            Vec3::new(0.53, 0.71, 1.04),
            Vec3::new(0.65, 0.398, 0.098),
        ),
        2 => (
            8_400.,
            Vec3::new(0.07, 0.13, 0.28),
            Vec3::new(0.034, 0.183, 0.521),
        ),
        4 => (
            10_800.,
            Vec3::new(0.13, 0.19, 0.27),
            Vec3::new(0.247, 0.124, 0.068),
        ),
        _ => return None,
    };
    Some(Atmosphere {
        scale,
        extinction,
        zenith,
    })
}

impl Atmosphere {
    pub fn density(&self, height: f32) -> f32 {
        (-height.max(0.) / self.scale).exp()
    }

    // Chapman function approximation, also used per ray in celestial.wesl.
    // The inverse slant column approaches mu at the zenith and has slope
    // 2/pi at tangency. Below horizontal, reflect the outward ray about
    // the tangent point. Planet occultation is handled separately.
    pub fn column(&self, radius: f32, height: f32, mu: f32) -> f32 {
        let r = radius + height.max(0.);
        let x = mu.abs().min(1.);
        let curve = std::f32::consts::FRAC_2_PI * self.scale;
        let outward =
            self.density(height) / (0.64 * x + (0.1296 * x * x + (1. - x * x) * curve / r).sqrt());
        if mu >= 0. {
            return outward;
        }
        let tangent = (height - r * x * x / (1. + ((1. - x) * (1. + x)).sqrt())).max(0.);
        let half = self.density(tangent) * ((radius + tangent) / curve).sqrt();
        (2. * half - outward).max(outward)
    }
}

// J2000 ecliptic to equatorial catalogue. X is the vernal equinox,
// Y the celestial pole and -Z the direction of increasing RA.
pub(super) fn equatorial(body: usize, utc: f64) -> Quat {
    Quat::from_rotation_x(23.439291_f32.to_radians()) * nav::body_to_inertial(body, utc).as_quat()
}

fn parameters(body: usize, altitude: f32, sun: Vec3, seconds: f64, tangent: Quat) -> SkyUniform {
    let b = &BODIES[body];
    let radius = b.radius as f32;
    let sun = sun.try_normalize().unwrap_or(Vec3::Y);
    let sun_radius = 0.00465047 * super::solar_flux(body, seconds).sqrt();
    let (noon, density, extinction, layers, glare) = match atmosphere(body) {
        Some(air) => {
            let layers = match body {
                1 => Vec4::new(air.scale, 61_000., 3.1, 1.),
                4 => Vec4::new(air.scale, 30_000., 0.14, 2.),
                _ => Vec4::new(air.scale, 0., 0., 0.),
            };
            // Glare is formed by light from the solar disc. A clear line
            // of sight to a point in the halo does not imply a visible Sun.
            let beam = (-air.extinction * air.column(radius, altitude, sun.y)).exp();
            let glare = beam.dot(Vec3::new(0.213, 0.715, 0.072));
            (
                air.zenith,
                air.density(altitude),
                air.extinction,
                layers,
                glare,
            )
        }
        None => (Vec3::ZERO, 0., Vec3::ZERO, Vec4::ZERO, 1.),
    };
    let inertial = equatorial(body, seconds) * tangent.inverse();
    let shadow = super::shadow::Shadow::new(body, seconds);
    SkyUniform {
        occultor: shadow.occultor,
        solar_disc: shadow.solar_disc,
        sun: sun.extend(sun_radius),
        planets: [Vec4::ZERO; 9],
        horizon: haze(body, sun.y).extend(density),
        zenith: noon.extend(glare),
        weather: Vec4::new(
            radius,
            altitude,
            super::clouds::wind_phase(seconds, 7100),
            super::clouds::wind_phase(seconds, 17900),
        ),
        layers,
        optical: extinction.extend(1.),
        inverse: tangent.inverse().to_array().into(),
        sidereal: inertial.to_array().into(),
    }
}

pub(super) fn update(
    skies: &mut Assets<Sky>,
    p: nav::Position,
    sun: Vec3,
    seconds: f64,
    tangent: Quat,
    open: f32,
) {
    let body = p.body;
    let observer = p.world();
    let mut params = parameters(body, p.altitude as f32, sun, seconds, tangent);
    params.zenith.w *= open;
    let visible = nav::eclipse(body, observer, seconds);
    let attenuation = Vec4::splat(0.05 + 0.95 * visible).with_w(1.);
    params.optical.w = visible;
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
    fn curved_columns_match_integrated_density_from_the_surface_to_orbit() {
        for body in [1, 2, 4] {
            let air = atmosphere(body).unwrap();
            let radius = BODIES[body].radius;
            let scale = f64::from(air.scale);
            // Numerical quadrature is test-only. No marching in the sky pass.
            for altitude in [0., 5_000., 23_000., 90_000., 160_000., 360_000., 3_000_000.] {
                let r = radius + altitude;
                let dip = (1. - (radius / r).powi(2)).sqrt();
                for mu in [
                    -dip,
                    -0.95 * dip,
                    -0.5 * dip,
                    0.,
                    0.003,
                    0.01,
                    0.03,
                    0.06,
                    0.10,
                    0.37,
                    0.8,
                    1.,
                ] {
                    let approx = f64::from(air.column(radius as f32, altitude as f32, mu as f32));
                    let closest = r * (1. - mu * mu).sqrt();
                    let path = ((radius + 24. * scale).powi(2) - closest * closest)
                        .max(0.)
                        .sqrt();
                    let start = (r * mu).max(-path);
                    if start >= path {
                        assert!(approx < 1e-6);
                        continue;
                    }
                    let step = (path - start) / 4096.;
                    let exact = (0..4096)
                        .map(|i| {
                            let along = start + (f64::from(i) + 0.5) * step;
                            ((radius - closest.hypot(along)) / scale).exp()
                        })
                        .sum::<f64>()
                        * step
                        / scale;
                    assert!(
                        (approx - exact).abs() < 0.025 * exact + 1e-6,
                        "{body} {altitude} {mu}: {approx} / {exact}"
                    );
                }
            }
        }
    }

    #[test]
    fn grazing_sunlight_survives_the_orbital_shell_crossing_without_a_step() {
        for body in [1, 2, 4] {
            let r = BODIES[body].radius as f32;
            let air = atmosphere(body).unwrap();
            let tangent = air.scale * 1.4;
            let mut previous = Vec3::ZERO;
            for i in 0..=700 {
                let h = 70_000. + i as f32 * 700.;
                let mu = -(1. - ((r + tangent) / (r + h)).powi(2)).sqrt();
                let beam = (-air.extinction * air.column(r, h, mu)).exp();
                assert!(beam.x > beam.z);
                if i > 0 {
                    assert!(previous.distance(beam) < 0.002);
                }
                previous = beam;
            }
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

#[test]
fn orbital_shaders_validate_without_a_gpu() {
    use wgpu::naga::{
        front::wgsl,
        valid::{Capabilities, ValidationFlags, Validator},
    };
    // Supply only the imported Bevy stage interfaces. Keep eclipse and
    // material functions intact so derivative and control-flow checks run.
    let interface = "
        struct View { world_position: vec3f, view_from_world: mat4x4f }
        @group(0) @binding(0) var<uniform> view: View;
        struct VertexOutput {
            @builtin(position) position: vec4f,
            @location(0) world_position: vec4f,
            @location(1) world_normal: vec3f,
            @location(2) uv: vec2f,
        }
        struct FragmentOutput { @location(0) color: vec4f }
    ";
    for shader in [
        include_str!("../../assets/voyage/sky/celestial.wesl"),
        include_str!("../../assets/voyage/planets/globe.wesl"),
    ] {
        let (_, body) = shader
            .split_once("import package::voyage::eclipse::disc_light;")
            .unwrap();
        let source = interface.to_owned()
            + include_str!("../../assets/voyage/eclipse.wesl")
            + &body.replace("constants::MATERIAL_BIND_GROUP", "2");
        let module = wgsl::parse_str(&source)
            .unwrap_or_else(|error| panic!("{}", error.emit_to_string(&source)));
        Validator::new(ValidationFlags::all(), Capabilities::all())
            .validate(&module)
            .unwrap_or_else(|error| panic!("{}", error.emit_to_string(&source)));
    }
}
