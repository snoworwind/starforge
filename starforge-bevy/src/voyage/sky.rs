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
    star: Vec4,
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

// Two stages of twilight: the low, sunlit aerosol layer disappears
// before the high, increasingly violet scattering column. Match fog
// and the reflected horizon even once the direct beam is occluded.
fn haze(body: usize, mu: f32) -> Vec3 {
    let (noon, dusk, twilight, night) = match body {
        1 | 23 => (
            Vec3::new(0.94, 0.57, 0.21),
            Vec3::new(0.73, 0.29, 0.071),
            Vec3::new(0.36, 0.116, 0.045),
            Vec3::new(0.0031, 0.0019, 0.0013),
        ),
        2 | 36 | 37 => (
            Vec3::new(0.46, 0.65, 0.86),
            Vec3::new(0.78, 0.38, 0.188),
            Vec3::new(0.159, 0.115, 0.254),
            Vec3::new(0.0012, 0.0028, 0.0061),
        ),
        4 | 35 => (
            Vec3::new(0.76, 0.43, 0.245),
            Vec3::new(0.53, 0.33, 0.253),
            Vec3::new(0.22, 0.172, 0.236),
            Vec3::new(0.0021, 0.0019, 0.0026),
        ),
        10 | 30 => (
            Vec3::new(0.025, 0.07, 0.13),
            Vec3::new(0.1, 0.06, 0.08),
            Vec3::new(0.02, 0.014, 0.032),
            Vec3::ZERO,
        ),
        32 => (
            Vec3::new(0.42, 0.31, 0.52),
            Vec3::new(0.85, 0.24, 0.12),
            Vec3::new(0.18, 0.06, 0.16),
            Vec3::splat(0.001),
        ),
        _ => return Vec3::ZERO,
    };
    let day = ramp(-0.214, 0.103, mu);
    let low = twilight.lerp(dusk, ramp(-0.136, -0.027, mu));
    night.lerp(low.lerp(noon, ramp(-0.017, 0.346, mu)), day * day)
}

// Hemispherical skylight outlasts the direct disc. Return a linear
// tint and a relative intensity at the reference daylight exposure.
// Water and aerial perspective use the warmer horizon separately.
pub(super) fn earth_fill(mu: f32, eclipse: f32, cloud_shade: f32) -> (Vec3, f32) {
    let twilight = ramp(-0.19, 0.055, mu);
    let noon = ramp(-0.012, 0.42, mu);
    let blue = Vec3::new(0.29, 0.43, 0.93);
    let day = Vec3::new(0.56, 0.74, 1.);
    let overcast = Vec3::new(0.81, 0.87, 0.97);
    let tint = blue
        .lerp(day, noon)
        .lerp(overcast, (cloud_shade * 2.7).clamp(0., 1.) * twilight);
    let sky = twilight * (0.54 + 0.46 * noon);
    (tint, 0.22 + 0.78 * sky * eclipse.clamp(0., 1.))
}

// Water and aerial perspective meet on this same, eclipse-dimmed sky.
pub(super) fn horizon_light(body: usize, mu: f32, eclipse: f32) -> Vec3 {
    haze(body, mu) * (0.05 + 0.95 * eclipse.clamp(0., 1.))
}

/// Shared with the terrain's distance fog to avoid a discontinuous skyline.
pub(super) fn ambient_horizon(p: nav::Position, utc: f64, mu: f32) -> Color {
    let c = horizon_light(p.body, mu, nav::eclipse(p.body, p.world(), utc));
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
        10 | 30 => (
            if body == 10 { 49_000. } else { 19_000. },
            Vec3::new(0.001, 0.002, 0.004),
            Vec3::new(0.001, 0.004, 0.009),
        ),
        23 => (
            21_000.,
            Vec3::new(0.66, 1.09, 1.91),
            Vec3::new(0.51, 0.23, 0.036),
        ),
        // Hypothetical atmospheres, not detected compositions.
        32 => (
            6_800.,
            Vec3::new(0.09, 0.12, 0.16),
            Vec3::new(0.16, 0.086, 0.21),
        ),
        35 => (
            10_000.,
            Vec3::new(0.09, 0.14, 0.18),
            Vec3::new(0.31, 0.129, 0.12),
        ),
        36 => (
            9_000.,
            Vec3::new(0.09, 0.13, 0.24),
            Vec3::new(0.06, 0.2, 0.36),
        ),
        37 => (
            6_000.,
            Vec3::new(0.04, 0.06, 0.11),
            Vec3::new(0.085, 0.145, 0.225),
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

    // Rational Chapman approximation, mirrored by celestial.wesl.
    // x is the cosine of the zenith angle, e = scale height / radius.
    // The leading half-chord term is sqrt(pi/2e)*(1+3e/8) at the
    // horizon and one at the zenith. Near the horizon the derivative
    // of the inverse column is 2/pi. Fit the remaining coefficients to
    // quadrature on 0 <= e <= 0.00326 (Earth, Mars and Venus).
    pub(super) fn outward(x: f32, e: f32) -> f32 {
        const Q: f32 = std::f32::consts::FRAC_2_PI;
        let b2 = Q * e * (1. - x * x);
        let b = b2.sqrt();
        let xb = x * b;
        let x2 = x * x;
        let d = b * (b2 + 0.20649 * x2) + x * ((1.32261 - Q) * b2 + Q * 0.04420 * x2);
        let curvature = e * b * (0.375 * b2 + 0.40882 * xb - 0.01650 * x2);
        (d + curvature) / (x * d + b2 * (b2 + 0.32261 * xb + 0.04420 * x2))
    }

    #[cfg(test)]
    fn column(&self, radius: f32, height: f32, mu: f32) -> f32 {
        self.ray_column(
            radius,
            height,
            Vec3::new(((1. - mu) * (1. + mu)).max(0.).sqrt(), mu, 0.),
        )
    }

    // Reflect an inward ray about its tangent point, removing the
    // column behind the eye. Planet occultation is handled separately.
    pub fn ray_column(&self, radius: f32, height: f32, dir: Vec3) -> f32 {
        let mu = dir.y;
        let r = radius + height.max(0.);
        let x = mu.abs().min(1.);
        let outward = self.density(height) * Self::outward(x, self.scale / r);
        if mu >= 0. {
            return outward;
        }
        // Near nadir the vertical component may round all the way to
        // -1. Preserve the small transverse component of the input.
        let radial = dir.xz().length();
        let tangent = if mu < -0.72 {
            r.mul_add(radial, -radius)
        } else {
            height - r * x * x / (1. + radial)
        }
        .max(0.);
        let e = self.scale / (radius + tangent);
        let half =
            self.density(tangent) * (1. + 0.375 * e) / (std::f32::consts::FRAC_2_PI * e).sqrt();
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
    let sun_radius = (0.00465047 / super::stellar_distance_au(body, seconds)) as f32;
    let (noon, density, extinction, layers, glare) = match atmosphere(body) {
        Some(air) => {
            let layers = match body {
                1 => Vec4::new(air.scale, 61_000., 3.1, 1.),
                4 => Vec4::new(air.scale, 30_000., 0.14, 2.),
                _ => Vec4::new(air.scale, 0., 0., 0.),
            };
            // Glare is formed by light from the solar disc. A clear line
            // of sight to a point in the halo does not imply a visible Sun.
            let beam = (-air.extinction * air.ray_column(radius, altitude, sun)).exp();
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
        star: super::star_tint(body).extend(1.),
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
    params.optical.w = visible;
    params.horizon = horizon_light(body, sun.y, visible).extend(params.horizon.w);
    let spin = nav::body_to_inertial(body, seconds);
    let eye = nav::solar_position(body, seconds) + spin * observer;
    params.sun.w = (nav::star_radius(body) / eye.length()).min(1.).asin() as f32;
    for (id, b) in BODIES.iter().enumerate() {
        if id == body
            || nav::system(id) != nav::system(body)
            || super::resolved_pair(body, id)
            || super::resolvable(body, id, eye, seconds)
        {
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
        let albedo = [0.14, 0.69, 0.43, 0.12, 0.17, 0.54, 0.50, 0.49, 0.44]
            .get(id)
            .copied()
            .unwrap_or(0.35);
        let flux = (b.radius / delta.length()).powi(2)
            * albedo
            * lambert
            * super::solar_flux(id, seconds) as f64;
        // Keep the brightest unresolved objects in the fixed GPU budget.
        let intensity = (flux * 2.1e9).clamp(0., 12.) as f32;
        if let Some(dim) = params.planets.iter_mut().min_by(|a, b| a.w.total_cmp(&b.w))
            && intensity > dim.w
        {
            *dim = direction.extend(intensity);
        }
    }

    for (_, sky) in skies.iter_mut() {
        sky.params = params;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn earth_fill_retains_blue_twilight_and_dims_during_totality() {
        let (blue, dusk) = earth_fill(-0.05, 1., 0.);
        let (day, noon) = earth_fill(1., 1., 0.);
        let (cloud, _) = earth_fill(1., 1., 0.30);
        assert!(blue.z / blue.x > day.z / day.x);
        assert!(cloud.z / cloud.x < day.z / day.x);
        assert!(earth_fill(-0.23, 1., 0.).1 < dusk && dusk < noon);
        assert!(earth_fill(1., 0., 0.).1 < dusk);
        assert!((noon - 1.).abs() < 1e-6);
    }

    #[test]
    fn sky_has_no_air_on_the_moon_or_mercury_and_fades_by_orbit() {
        for i in 0..BODIES.len() {
            let sky = |h| parameters(i, h, Vec3::Y, 0., Quat::IDENTITY);
            assert_eq!(sky(0.).horizon.w > 0., atmosphere(i).is_some());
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
                        (approx - exact).abs() < 0.00035 * exact + 1e-6,
                        "{body} {altitude} {mu}: {approx} / {exact}"
                    );
                }
            }
        }
    }

    #[test]
    fn distant_grazing_sun_keeps_its_tangent_height() {
        let air = atmosphere(2).unwrap();
        let radius = BODIES[2].radius;
        let tangent = 11760.;
        let expected = 2. * air.ray_column(radius as f32, tangent as f32, Vec3::X);
        for i in 0..2048 {
            let h = 12. * radius - i as f64 * 73.;
            let x = (radius + tangent) / (radius + h);
            let d = Vec3::new(x as f32, -(1. - x * x).sqrt() as f32, 0.);
            let column = air.ray_column(radius as f32, h as f32, d);
            assert!(
                (column / expected - 1.).abs() < 0.00025,
                "{h} {column} {expected}"
            );
        }
    }

    #[test]
    fn curved_air_reaches_the_tangent_without_a_density_jump() {
        for body in [1, 2, 4] {
            let air = atmosphere(body).unwrap();
            let r = BODIES[body].radius as f32;
            for h in [0., 100., 8_000., 32_000., 100_000.] {
                let tangent = air.column(r, h, 0.);
                let above = air.column(r, h, 1e-6);
                let below = air.column(r, h, -1e-6);
                assert!(above < tangent && tangent < below);
                assert!((below - above) < 0.0001 * tangent);
                assert!((air.column(r, h, 1.) - air.density(h)).abs() < 1e-6);
            }
        }
    }

    #[test]
    fn the_fog_palette_preserves_twilight_and_scales_an_eclipse_once() {
        for body in [1, 2, 4] {
            let horizon = |deg: f32| horizon_light(body, deg.to_radians().sin(), 1.);
            let energy = |deg| horizon(deg).dot(Vec3::new(0.213, 0.715, 0.072));
            let mut previous = energy(-18.);
            for i in -179..=30 {
                let d = i as f32 * 0.1;
                let current = energy(d);
                assert!(current >= previous - 1e-6);
                assert!(current - previous < 0.012);
                previous = current;
            }
            assert!(energy(-6.) > energy(-12.) * 2.);
            assert!(energy(0.) > energy(-6.) * 4.);
            for mu in [-0.4, -0.08, 0., 0.4] {
                let c = horizon_light(body, mu, 1.);
                assert!(c.min_element() > 0.);
                assert!(horizon_light(body, mu, 0.).distance(c * 0.05) < 1e-6);
                assert!(horizon_light(body, mu, 0.5).distance(c * 0.525) < 1e-6);
            }
        }
        assert_eq!(horizon_light(3, 1., 1.), Vec3::ZERO);
        let earth = horizon_light(2, -0.15, 1.);
        assert!(earth.z > earth.x);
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
        struct View { world_position: vec3f, view_from_world: mat4x4f, viewport: vec4f }
        @group(0) @binding(1) var depth_prepass_texture: texture_depth_2d;
        fn position_ndc_to_world(p: vec3f) -> vec3f { return p; }
        @group(0) @binding(0) var<uniform> view: View;
        struct VertexOutput {
            @builtin(position) position: vec4f,
            @location(0) world_position: vec4f,
            @location(1) world_normal: vec3f,
            @location(2) uv: vec2f,
        }
        struct FragmentOutput { @location(0) color: vec4f }
    ";
    let deck = include_str!("../../assets/voyage/sky/low_clouds.wesl");
    // Exercise both specializations of the conditional depth read. Naga
    // consumes WGSL, so resolve the one WESL block before parsing.
    let (before, rest) = deck.split_once("@if(DEPTH_PREPASS) {").unwrap();
    let (depth, after) = rest.split_once("\n    }").unwrap();
    let with_depth = format!("{before}{{{depth}\n    }}{after}");
    let without_depth = format!("{before}{after}");
    for shader in [
        with_depth.as_str(),
        without_depth.as_str(),
        include_str!("../../assets/voyage/sky/celestial.wesl"),
        include_str!("../../assets/voyage/planets/globe.wesl"),
    ] {
        let (_, body) = shader
            .split_once("import package::voyage::eclipse::disc_light;")
            .unwrap();
        let source = interface.to_owned()
            + include_str!("../../assets/voyage/sky/fronts.wesl")
            + include_str!("../../assets/voyage/eclipse.wesl")
            + include_str!("../../assets/voyage/sky/scattering.wesl")
            + &body.replace("constants::MATERIAL_BIND_GROUP", "2");
        let module = wgsl::parse_str(&source)
            .unwrap_or_else(|error| panic!("{}", error.emit_to_string(&source)));
        Validator::new(ValidationFlags::all(), Capabilities::all())
            .validate(&module)
            .unwrap_or_else(|error| panic!("{}", error.emit_to_string(&source)));
    }
}
