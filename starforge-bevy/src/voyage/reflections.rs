//! Sol image-based lighting. Only the *directional light field* is stored in
//! cubemaps. The globe reflected in it is a ray/sphere intersection, in the
//! same east/up/south frame as the ship. No extra cameras or scene passes.
use super::{GameState, Passport, Position, nav, sky, terrain};
use bevy::{
    asset::RenderAssetUsages,
    image::ImageSampler,
    light::{AtmosphereEnvironmentMapLight, GeneratedEnvironmentMapLight},
    prelude::*,
    render::{
        Extract, ExtractSchedule, RenderApp,
        render_asset::RenderAssets,
        render_resource::{
            Extent3d, TextureDimension, TextureFormat, TextureViewDescriptor, TextureViewDimension,
        },
        texture::GpuImage,
    },
    tasks::{AsyncComputeTaskPool, Task, futures::check_ready},
};

use std::sync::{
    Arc, OnceLock,
    atomic::{AtomicBool, Ordering},
};
mod air;
mod atlas;
mod earth;
mod stone;
use atlas::{Albedo, Coast, Location, Polar, Slopes};
mod filter;
mod limb;
use limb::{Horizon, SurfaceHit};
mod rings;
mod weather;
use filter::{DIFFUSE, Filters};
use rings::Rings;
use weather::Weather;
pub(super) use weather::WeatherSource;

const DAYLIGHT: f32 = 117_000. / (7200. * std::f32::consts::PI);

// Aperture seen from the pressure pane in voyage_port.py. Integrate six
// strips of the central light and one per return. Use projected areas on
// the opening plane, not glass surface area. The two factors of cosine
// and inverse-square falloff give cos^4 for a parallel receiver.
fn port_samples() -> &'static [(Vec3, f32); 48] {
    static SAMPLES: OnceLock<[(Vec3, f32); 48]> = OnceLock::new();
    SAMPLES.get_or_init(|| {
        let mut reference = 0.;
        let mut samples = std::array::from_fn(|i| {
            let row = (i / 8) as f32 - 2.5;
            let col = (i % 8) as f32 - 3.5;
            let old = Vec3::new(-6.58, row * 3.5 / 3. - 0.332, col * 4.29 / 4.);
            reference += old.normalize().x.powi(4) * (3.5 / 3.) * (4.29 / 4.);
            let y = row * 3.324 / 3.;
            let rib = 3.085 + 0.235 * y / 3.5;
            let corner = (y.abs() - 3.324 + 0.19 * 3.5).max(0.);
            let (z, width, depth) = if col.abs() > 3. {
                let outer = 4.114 - (y.abs() - 2.881).max(0.);
                let width = outer - rib - 0.176;
                let z = outer - 0.5 * width;
                (col.signum() * z, width, 6.71 - 0.265 * (z - rib))
            } else {
                let width = rib * (1. - 0.176 / 3.085 - corner / 3.5) / 3.;
                (col * width, width, 6.81 - 0.11 * (col / 3.).powi(2))
            };
            let ray = Vec3::new(-depth, y - 0.332, z).normalize();
            (
                ray,
                ray.x.powi(4) * width * (3.324 / 3.) * (6.58 / depth).powi(2),
            )
        });
        // Normalize against the old open aperture, so the metal actually
        // attenuates the flux instead of brightening the remaining glass.
        for (_, w) in &mut samples {
            *w /= reference;
        }
        samples
    })
}

/// Produced by the existing planet texture worker. The last copy drops
/// with the globe or its in-flight lighting job. No persistent world cache.
#[derive(Clone, Component)]
pub(super) struct Globe {
    body: usize,
    map: Arc<OnceLock<Arc<Albedo>>>,
    rings: Arc<OnceLock<Arc<Rings>>>,
    polar: Arc<OnceLock<Arc<Polar>>>,
    rock: Arc<OnceLock<Arc<Slopes>>>,
    coast: Arc<OnceLock<Arc<Coast>>>,
}

impl Globe {
    pub fn new(body: usize) -> Self {
        Self {
            body,
            map: default(),
            rings: default(),
            coast: default(),
            rock: default(),
            polar: default(),
        }
    }

    pub fn publish_coast(self, image: &Image) {
        if let Some(coast) = Coast::from_fields(image) {
            let _ = self.coast.set(Arc::new(coast));
        }
    }

    pub fn publish_polar(self, image: &Image) {
        if let Some(map) = Polar::read(image) {
            let _ = self.polar.set(Arc::new(map));
        }
    }

    pub fn publish_rock(self, image: &Image) {
        if let Some(rock) = Slopes::read(image) {
            let _ = self.rock.set(Arc::new(rock));
        }
    }

    pub fn publish_rings(self, image: &Image) {
        if let Some(rings) = Rings::from_image(image) {
            let _ = self.rings.set(Arc::new(rings));
        }
    }

    pub fn ring_light(&self, pos: Position, sun: Vec3) -> f32 {
        if self.body != 6 || pos.body != 6 {
            return 1.;
        }
        self.rings.get().map_or(1., |rings| {
            let to_sun = pos.frame().as_mat3() * sun;
            rings.sunlight((pos.world() / pos.radius()).as_vec3(), to_sun)
        })
    }

    pub fn publish(self, image: &Image) {
        if let Some(map) = Albedo::read(image, self.body) {
            let _ = self.map.set(Arc::new(map));
        }
    }
}

pub(super) fn install(app: &mut App) {
    if let Some(render) = app.get_sub_app_mut(RenderApp) {
        render.add_systems(ExtractSchedule, confirm_upload);
    }
    app.add_systems(OnEnter(GameState::Voyage), enter)
        .add_systems(
            Update,
            refresh
                .after(super::scene::sync)
                .before(super::lighting::animate)
                .run_if(in_state(GameState::Voyage)),
        )
        .add_systems(OnExit(GameState::Voyage), exit);
}

// The main camera survives both modes. Bevy's atmosphere observer owns its
// generated lights, so let it rebuild them when restoring an atmosphere.
#[derive(Resource)]
pub(super) struct Reflections {
    camera: Entity,
    atmosphere: Option<AtmosphereEnvironmentMapLight>,
    generated: Option<GeneratedEnvironmentMapLight>,
    original: Option<EnvironmentMapLight>,
    filters: Arc<OnceLock<Filters>>,
    current: Option<Probe>,
    active: Option<Probe>,
    pending: Option<(Probe, Pending)>,
}

enum Pending {
    Baking(Task<(Image, Image)>),
    Uploading(EnvironmentMapLight, AtomicBool),
}

impl Pending {
    fn poll(&mut self, images: &mut Assets<Image>, intensity: f32) -> Option<EnvironmentMapLight> {
        match self {
            Self::Baking(task) => {
                let (diffuse, specular) = check_ready(task)?;
                *self = Self::Uploading(
                    EnvironmentMapLight {
                        diffuse_map: images.add(diffuse),
                        specular_map: images.add(specular),
                        ..default()
                    },
                    AtomicBool::new(false),
                );
                None
            }
            Self::Uploading(light, ready) => {
                if !ready.load(Ordering::Acquire) {
                    return None;
                }
                // The exposure may have changed during upload.
                light.intensity = intensity;
                Some(light.clone())
            }
        }
    }

    fn confirm(&self, uploaded: impl Fn(&Handle<Image>) -> bool) {
        if let Self::Uploading(light, ready) = self
            && uploaded(&light.diffuse_map)
            && uploaded(&light.specular_map)
        {
            ready.store(true, Ordering::Release);
        }
    }
}

// Bevy gathers camera lighting during extraction, before it prepares new
// images. Keep the current pair bound until both replacements are visible
// to that same lookup. The acknowledgement belongs to just this bake.
fn confirm_upload(state: Extract<Option<Res<Reflections>>>, images: Res<RenderAssets<GpuImage>>) {
    if let Some((_, pending)) = state.as_ref().and_then(|s| s.pending.as_ref()) {
        pending.confirm(|map| images.get(map).is_some());
    }
}

impl Reflections {
    // Samples describe the outside view. Fore (-Z) light enters
    // through the forward half of the bay and travels aft in the cabin.
    pub(super) fn port_halves(&self, body: usize, hull: Quat) -> [Vec3; 2] {
        self.current
            .as_ref()
            .filter(|probe| probe.body == body)
            .map_or([Vec3::ZERO; 2], |probe| probe.port_halves(hull))
    }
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
        filters: default(),
        current: None,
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
    flight: Res<super::Flight>,
    mut lights: Query<&mut EnvironmentMapLight>,
    mut state: ResMut<Reflections>,
    mut images: ResMut<Assets<Image>>,
    globes: Query<&Globe>,
    scene: Res<super::scene::Scene>,
) {
    let mut now = Probe::new(pass.log.eye(), pass.log.utc);
    let intensity = probe_intensity(super::solar_flux(now.body, pass.log.utc), flight.warp());
    if let Ok(mut light) = lights.get_mut(state.camera)
        && light.intensity != intensity
    {
        light.intensity = intensity;
    }
    if let Some(globe) = globes.iter().find(|g| g.body == now.body) {
        now.map = globe.map.get().cloned();
        now.polar = globe.polar.get().cloned();
        now.rock = globe.rock.get().cloned();
        now.rings = globe.rings.get().cloned();
        if now.body == 2 {
            now.coast = globe.coast.get().cloned();
        }
        now.open *= globe.ring_light(pass.log.eye(), now.sun);
    }
    now.apply_weather(scene.local_sky, &scene.weather_source, scene.cloud_shade);
    // Window bounce uses today's orientation and illumination even if
    // the much heavier environment convolution is still in flight.
    state.current = Some(now.clone());
    // Never leave an inner-planet exposure bound during an outer-planet jump.
    if state.active.as_ref().is_some_and(|p| p.body != now.body) {
        commands
            .entity(state.camera)
            .remove::<EnvironmentMapLight>();
        state.active = None;
    }
    if let Some((old, pending)) = &mut state.pending {
        // Recheck the sky during upload too: the planet or cloud quality
        // can change after the CPU job finishes.
        if !old.same_sky(&now) {
            state.pending = None;
        } else if let Some(light) = pending.poll(&mut images, intensity) {
            state.active = Some(old.clone());
            commands.entity(state.camera).insert(light);
            state.pending = None;
        }
    }
    if state.pending.is_none() && state.active.as_ref().is_none_or(|p| !p.matches(&now)) {
        let filters = state.filters.clone();
        state.pending = Some((
            now.clone(),
            Pending::Baking(
                AsyncComputeTaskPool::get()
                    .spawn(async move { bake(&now, filters.get_or_init(Filters::new)) }),
            ),
        ));
    }
}

// Follow the camera's EV ramp and fade the old light field completely
// before the jump changes coordinate systems. Do not rebake for the ramp.
fn probe_intensity(flux: f32, warp: f32) -> f32 {
    let light = flux.clamp(0.004, 6.8);
    if warp == 0. {
        return 7200. * light;
    }
    7200. * (1. - warp) * light.log2().lerp(12.2 - 13.18, warp).exp2()
}

#[derive(Clone)]
struct Probe {
    map: Option<Arc<Albedo>>,
    rings: Option<Arc<Rings>>,
    polar: Option<Arc<Polar>>,
    rock: Option<Arc<Slopes>>,
    solar_radius: f32,
    coast: Option<Arc<Coast>>,
    weather: Option<Arc<Weather>>,
    wind: Vec3,
    weather_opacity: f32,
    layer: weather::Layer,
    cloud_grid: Option<Arc<weather::CloudGrid>>,
    shade: f32,
    altitude: f32,
    eclipse: f32,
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
    open: f32,
    reflected_sun: Vec3,
    shadow: super::shadow::Shadow,
    bounce: Vec3,
    ground: Vec3,
    average: Vec3,
    local_water: f32,
}

/// Match direct sunlight and the reflected sky across the atmosphere.
/// The altitude law is continuous and the tangent path stays finite.
pub(super) fn sunlight(b: usize, altitude: f64, sun: Vec3) -> (f32, Vec3, Vec3) {
    let Some(air) = sky::atmosphere(b) else {
        return (0., Vec3::ZERO, Vec3::ONE);
    };
    let height = altitude as f32;
    let column = air.ray_column(nav::BODIES[b].radius as f32, height, sun);
    (
        air.density(height),
        air.zenith,
        (-air.extinction * column).exp(),
    )
}

impl Probe {
    fn site_limit(p: Position) -> f64 {
        // On smaller worlds the atlas can take over before the local
        // horizon has flattened out. Preserve 32 km of clearance over
        // even a 28 km summit before dropping the terrain query.
        (p.radius() * (1. / 0.986 - 1.)).max(60_000.)
    }

    fn new(p: Position, seconds: f64) -> Self {
        let b = p.body;
        let frame = p.frame();
        let sun = (frame.transpose() * nav::sun(b, seconds)).as_vec3();
        // Match the handoff to the orbital atlas, including while its
        // lower mip is still loading. Above that height a new beach or
        // forest under the ship no longer invalidates the whole probe.
        let site = (crate::voyage::nav::landable(b) && p.altitude < Self::site_limit(p))
            .then(|| terrain::ground_light(p));
        let height = site.as_ref().map_or(0., |s| s.height);
        let radius =
            (terrain::horizon_radius(p, height) / (p.radius() + p.altitude)).min(1.) as f32;
        let orbital = Self::atlas_weight(radius);
        let local_water = site
            .as_ref()
            .filter(|_| orbital < 1.)
            .map_or(0., |s| s.water);
        let horizon = sky::ambient_horizon(p, seconds, sun.y)
            .to_linear()
            .to_vec3();
        let (air, zenith, transmission) = sunlight(b, p.altitude, sun);
        let eclipse = nav::eclipse(b, p.world(), seconds);
        let au = super::stellar_distance_au(b, seconds);
        let open = super::scene::horizon_visibility(p, height, au, sun);
        // At altitude the path from the observer to the Sun may run
        // through the planet. It neither shades the entire visible disc
        // nor describes the optical column above each reflecting point.
        // Orbital albedo already represents the top of the atmosphere.
        let local = ((air - 0.01) / 0.24).clamp(0., 1.);
        let reflected_sun = Vec3::ONE.lerp(transmission, local * local * (3. - 2. * local));
        let transmission = transmission * eclipse;
        let zenith = zenith * (0.05 + 0.95 * eclipse);
        let zenith = zenith * ((sun.y + 0.12) * 5.).clamp(0., 1.);
        let average = match b {
            0 => Vec3::new(0.17, 0.15, 0.13),
            1 => Vec3::new(0.68, 0.38, 0.14),
            2 => Vec3::new(0.022, 0.12, 0.24),
            3 => Vec3::new(0.17, 0.16, 0.15),
            4 => Vec3::new(0.46, 0.16, 0.059),
            5 => Vec3::new(0.86, 0.64, 0.44),
            6 => Vec3::new(0.83, 0.69, 0.44),
            7 => Vec3::new(0.25, 0.74, 0.82),
            8 => Vec3::new(0.075, 0.25, 0.81),
            14 | 23 => Vec3::new(0.63, 0.37, 0.10),
            9 | 12 | 13 | 17 | 31..=34 => Vec3::new(0.14, 0.11, 0.085),
            _ => Vec3::new(0.49, 0.51, 0.53),
        };
        let ground = site.map_or(average, |s| s.albedo);
        let diffuse = ground.lerp(average, orbital);
        // A Lambertian horizontal surface receives the cosine integral of
        // our quartic horizon gradient. Sum a bounded series of additional
        // bounces between soil and atmosphere, retaining the spectral tint.
        let dome = zenith.lerp(horizon, 1. / 15.) * air;
        let returned = (Vec3::ONE - transmission) * (0.24 * air) * diffuse;
        let bounce = (dome + 0.002) / (Vec3::ONE - returned);
        let sidereal = Mat3::from_quat(super::sky::equatorial(b, seconds));
        Self {
            body: b,
            map: None,
            rings: None,
            rock: None,
            polar: None,
            solar_radius: (0.00465047 / au) as f32,
            coast: None,
            weather: None,
            weather_opacity: 0.,
            cloud_grid: None,
            layer: weather::Layer::new(p.altitude as f32, seconds),
            shade: 0.,
            altitude: p.altitude as f32,
            eclipse,
            wind: if b == 2 {
                weather::phase(seconds)
            } else {
                Vec3::ZERO
            },
            frame: frame.as_mat3(),
            inertial: sidereal * frame.as_mat3(),
            sun,
            radius,
            air,
            horizon,
            zenith,
            transmission,
            open,
            reflected_sun,
            shadow: super::shadow::Shadow::new(b, seconds),
            bounce,
            ground,
            average,
            local_water,
        }
    }

    // While Earth is the active body the globe shader delegates all
    // clouds, including orbital views, to the optional volume pass.
    fn apply_weather(&mut self, enabled: bool, source: &WeatherSource, shade: f32) {
        if self.body == 2 && enabled {
            let opacity = super::clouds::local_weather(self.body, self.altitude);
            if opacity > 0.
                && let Some(weather) = source.get()
            {
                self.weather = Some(weather.clone());
                self.shade = shade;
                self.weather_opacity = opacity;
            }
        }
    }

    fn same_sky(&self, other: &Self) -> bool {
        // A survey may finish while an average-colour probe is in
        // flight. Reject that bake before it can replace the active one.
        self.body == other.body
            && self.weather.is_some() == other.weather.is_some()
            && self.map.is_some() == other.map.is_some()
            && self.rings.is_some() == other.rings.is_some()
            && self.polar.is_some() == other.polar.is_some()
            && self.rock.is_some() == other.rock.is_some()
            && self.coast.is_some() == other.coast.is_some()
    }

    // Do not reuse a clear-sky bake across hundreds of kilometres of
    // ocean or ice just because the planet has the same angular size.
    fn same_region(&self, other: &Self) -> bool {
        let delta = self.frame.y_axis.distance_squared(other.frame.y_axis);
        if !matches!(self.body, 0 | 2 | 3 | 4)
            || self.orbital_weight().max(other.orbital_weight()) <= 0.
        {
            return delta < 0.0025;
        }
        let altitude = self.altitude.min(other.altitude).max(0.);
        // Resolve at least four positions per equatorial texel in low
        // orbit. At greater range the cube footprint limits resolution.
        let pitch = (2. / SIZE as f32) * altitude / nav::BODIES[self.body].radius as f32;
        let width = if self.body == 2 {
            atlas::FINE
        } else if self.rock.is_some() || self.polar.is_some() {
            atlas::RELIEF
        } else {
            atlas::ROCK
        };
        let tolerance = (0.25 * (std::f32::consts::TAU / width as f32).max(pitch)).min(0.05);
        delta < tolerance * tolerance
    }

    fn matches(&self, other: &Self) -> bool {
        // The low Sun can cross a crater rim while the old general
        // angular threshold would still consider its direction unchanged.
        let sun_step = if self.rock.is_some() && self.orbital_weight() > 0. {
            (self.solar_radius + 0.003).min(0.025)
        } else {
            0.025
        };
        self.same_sky(other)
            && (self.weather_opacity - other.weather_opacity).abs() < 0.035
            && (self.shade - other.shade).abs() < 0.065
            && (self.weather.is_none()
                || self.orbital_weight().min(other.orbital_weight()) >= 1.
                || self.layer.matches(
                    other.layer,
                    self.frame.y_axis.distance_squared(other.frame.y_axis),
                ))
            && (self.weather.is_none() || self.radius > 0.998 || {
                let phase = self.wind - other.wind;
                (phase - phase.round()).abs().max_element() < 0.008
            })
            && self.shadow.occultor.distance_squared(other.shadow.occultor) < 0.01_f32.powi(2)
            && (self.radius.asin() - other.radius.asin()).abs() < 1.75 / SIZE as f32
            // The orbital texture can gain nearly 20% within one
            // angular tolerance near the middle of the transition.
            && (self.orbital_weight() - other.orbital_weight()).abs() < 0.035
            && (self.air - other.air).abs() < 0.085
            && self.sun.distance_squared(other.sun) < sun_step * sun_step
            && self.transmission.distance_squared(other.transmission) < 0.01
            && (self.open - other.open).abs() < 0.08
            && self.reflected_sun.distance_squared(other.reflected_sun) < 0.01
            && self.horizon.distance_squared(other.horizon) < 0.004
            && self.zenith.distance_squared(other.zenith) < 0.004
            && self.local_water == other.local_water
            && self.ground.distance_squared(other.ground) < 0.01
            && self.same_region(other)
            && self.inertial.x_axis.distance_squared(other.inertial.x_axis) < 0.004
    }

    // Keep the original 48 radiance queries. Quadrature follows the clear
    // part of each shield, excluding the web, gasket and corner shoes.
    fn port_halves(&self, hull: Quat) -> [Vec3; 2] {
        let mut halves = [Vec3::ZERO; 2];
        for &(ray, weight) in port_samples() {
            halves[usize::from(ray.z > 0.)] += self.radiance(hull * ray) * (2. * weight);
        }
        halves
    }

    #[cfg(test)]
    fn through_port(&self, hull: Quat) -> Vec3 {
        let [fore, aft] = self.port_halves(hull);
        (fore + aft) * 0.5
    }

    fn orbital_weight(&self) -> f32 {
        Self::atlas_weight(self.radius)
    }

    fn atlas_weight(radius: f32) -> f32 {
        let t = ((0.998 - radius) / 0.012).clamp(0., 1.);
        t * t * (3. - 2. * t)
    }

    #[cfg(test)]
    fn albedo(&self, n: Vec3) -> Vec3 {
        self.material(Location::at(n, 0.)).truncate()
    }

    fn material(&self, loc: Location) -> Vec4 {
        // Keep close soil colour for the ground bounce. In orbit, highlands,
        // cloud belts and ice must face the same way as on the visible world.
        let distant = self.orbital_weight();
        let Some(map) = self.map.as_ref().filter(|_| distant > 0.) else {
            return self.ground.lerp(self.average, distant).extend(0.);
        };
        let pixel = map.colour(loc);
        let c = pixel.truncate();
        let globe = match self.body {
            0 => c * Vec3::new(1.085, 1.028, 0.957),
            1 => c * Vec3::new(0.95, 0.9, 0.83),
            2 => {
                let ocean = Vec3::new(0.009, 0.047, 0.125);
                c.max(ocean * (1. - 5. * c.x).max(0.))
            }
            3 => c * Vec3::new(0.67, 0.67, 0.68),
            4 => c * Vec3::new(1.15, 0.88, 0.79),
            5 => c * Vec3::new(1.52, 1.2, 1.03),
            6 => c * Vec3::new(1.09, 1.12, 1.04),
            7 => c * Vec3::new(0.74, 1.35, 1.54),
            8 => c * Vec3::new(0.38, 0.72, 1.18),
            _ => c,
        };
        self.ground
            .lerp(globe.min(Vec3::ONE), distant)
            .extend(pixel.w * distant)
    }

    fn haze(&self, cos: f32) -> Vec3 {
        // Twilight colour is strongest towards the sun. Across the sky,
        // retain the cooler zenith tint in grazing-angle reflections.
        let dusk = (1. - 5. * self.sun.y.abs()).max(0.);
        self.horizon.lerp(self.zenith, dusk * (1. - cos) * 0.76)
    }

    fn radiance(&self, ray: Vec3) -> Vec3 {
        self.light(ray, self.trace(ray))
    }

    fn light(&self, ray: Vec3, hit: Horizon) -> Vec3 {
        let sun = self.sun;
        let cos = ray.dot(sun).clamp(0., 1.);
        let rim = hit.rim;
        let mut light;
        let mut distant = None;
        let mut weight = self.orbital_weight();
        let mut distance = f32::INFINITY;
        if let Some(SurfaceHit {
            distance: t,
            globe,
            normal: n,
        }) = hit.surface
        {
            distance = t;
            let point = self.frame * globe;
            light = if self.body == 2 {
                let footprint = (2. / SIZE as f32) * t / self.radius.max(1e-6);
                weight = self.bank_weight(t);
                let (base, covered) = self.earth_surface(ray, point, n, footprint, weight);
                distant = Some(covered);
                base
            } else if matches!(self.body, 0 | 3 | 4) {
                let footprint = (2. / SIZE as f32) * t / self.radius.max(1e-6);
                self.rock_light(point, -ray, footprint)
            } else {
                let mut incidence = n.dot(sun).max(0.) * self.shadow.light(point);
                if incidence > 0.
                    && let Some(rings) = &self.rings
                {
                    let p = self.frame * (Vec3::Y + ray * t) / self.radius;
                    incidence *= rings.sunlight(p, self.frame * sun);
                }
                let soil = self.material(Location::at(point, 0.)).truncate();
                soil * (self.bounce + self.reflected_sun * (DAYLIGHT * incidence))
            };
            if self.air > 0. {
                let grazing = (1. + ray.dot(n)).clamp(0., 1.).powi(6);
                let haze = self.haze(cos);
                let amount = self.air * grazing;
                light = light.lerp(haze, amount);
                distant = distant.map(|rgb| rgb.lerp(haze, amount));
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
            let atmosphere = self.skylight(ray, ray.dot(sun).clamp(-1., 1.));
            light = space * (1. - self.air) + atmosphere;
            // Resolve the solar aureole, leaving the disk to the key light.
            let halo =
                cos.powi(40) * (0.17 + 0.40 * self.air) + cos.powi(320) * (2.45 - 0.48 * self.air);
            light += self.transmission * Vec3::new(1., 0.89, 0.72) * halo * self.open;
        }
        if let Some(weather) = &self.weather {
            // Crossfade complete radiances against the same background.
            // Stacking two partially faded clouds leaks light at mid-blend.
            let far = distant.unwrap_or(light);
            light = if weight >= 1. {
                far
            } else {
                weather
                    .reflected(self, ray, distance, light)
                    .lerp(far, weight)
            };
        }
        // Spread the sub-texel atmospheric arc across both sides of the
        // silhouette. Airless bodies have no arc. Near the ground the
        // horizon gradient above takes over from the orbital shell.
        let air = Vec4::from_array(super::planets::AIR[self.body]);
        if air.w > 0. && rim.abs() < 0.12 {
            let tangent = sun.y - ray.y * ray.dot(sun);
            let arc = (-rim.abs() * 68.).exp() * tangent.max(0.) * self.radius * (1. - self.air);
            light += air.truncate() * (3.3 * arc);
        }
        if let Some(rings) = &self.rings {
            light = rings.composite(
                light,
                self.frame.y_axis / self.radius,
                self.frame * ray,
                distance / self.radius,
                self.frame * sun,
            );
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

fn bake(probe: &Probe, filters: &Filters) -> (Image, Image) {
    let mut probe = probe.clone();
    if probe.orbital_weight() < 1.
        && let Some(weather) = probe.weather.as_ref()
    {
        probe.cloud_grid = Some(Arc::new(weather::CloudGrid::new(&probe, weather)));
    }
    let probe = &probe;
    let base: Vec<_> = (0..6)
        .flat_map(|face| {
            let uv = |i: usize| (i as f32 + 0.5) * (2. / SIZE as f32) - 1.;
            (0..SIZE * SIZE).map(move |i| probe.pixel(face, uv(i % SIZE), uv(i / SIZE)))
        })
        .collect();
    // Build a pre-filtered box pyramid so wider roughness lobes sample
    // variance-reduced lower mips with fewer taps and better cache locality.
    let mut pyramid = Vec::with_capacity(filter::LAST + 1);
    pyramid.push(filter::bordered(&base, SIZE));
    let mut lower = None;
    for i in 0..filter::LAST {
        let size = SIZE >> i;
        let next = downsample_cube(lower.as_deref().unwrap_or(&base), size);
        pyramid.push(filter::bordered(&next, size / 2));
        lower = Some(next);
    }
    // Image defaults to layer-major order, all levels of one face together.
    let mut diffuse = Vec::with_capacity(6 * DIFFUSE * DIFFUSE * 4);
    let mut specular = Vec::with_capacity(8 * SIZE * SIZE * 4);
    let coarse_mip = pyramid.last().unwrap();
    for face in 0..6 {
        // The distant probe sees a full hemisphere, while a recessed hull
        // receives less diffuse sky and the scene also supplies ambient.
        // Keep the specular chain at full radiance for exposed alloy.
        let indirect = 0.47 + 0.13 * probe.air;
        diffuse.extend(
            filters
                .diffuse
                .face(coarse_mip, face)
                .flat_map(|c| pack(c * indirect)),
        );
        let start = face * SIZE * SIZE;
        specular.extend(
            base[start..start + SIZE * SIZE]
                .iter()
                .flat_map(|&v| pack(v)),
        );
        for (i, filter) in filters.glossy.iter().enumerate() {
            specular.extend(
                filter
                    .face(&pyramid[i.min(filter::LAST)], face)
                    .flat_map(pack),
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
    fn atlas_mip_is_linear_on_the_meridian_and_wraps_at_the_seam() {
        let mut image = Image::new(
            Extent3d {
                width: 512,
                height: 256,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            vec![0; 512 * 256 * 4],
            TextureFormat::Rgba8UnormSrgb,
            RenderAssetUsages::RENDER_WORLD,
        );
        // East and west halves have different radiance. Sample midway
        // across the join to distinguish linear light from encoded sRGB.
        for (i, p) in image
            .data
            .as_mut()
            .unwrap()
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .enumerate()
        {
            *p = if i % 512 < 256 {
                [255, 0, 0, 255]
            } else {
                [0, 0, 255, 255]
            };
        }
        let globe = Globe::new(3);
        let mut probe = Probe::new(Position::anchor(3), 0.);
        let old = probe.clone();
        globe
            .clone()
            .publish(&super::super::planets::mips(image, true, true));
        probe.map = globe.map.get().cloned();
        drop(globe);
        assert!(!probe.matches(&old));
        let map = probe.map.unwrap();
        assert_eq!(map.sample(Vec3::Z), Vec3::X);
        assert_eq!(map.sample(-Vec3::Z), Vec3::Z);
        assert_eq!(map.sample(Vec3::X), Vec3::new(0.5, 0., 0.5));
        assert!(map.sample(-Vec3::X).distance(map.sample(Vec3::X)) < 1e-4);
    }

    #[test]
    fn ship_and_probe_receive_the_same_b_ring_shadow() {
        let globe = Globe::new(6);
        let mut p = Position::anchor(6);
        p.up = nav::normal(1.821749, 86.314367);
        p.east = nav::east(p.up);
        p.altitude = 24_699_437.;
        let s = (p.frame().transpose() * nav::sun(6, 1_796_832_000.)).as_vec3();
        assert_eq!(globe.ring_light(p, s), 1.);
        let texture = super::super::planets::ring_fields(false).unwrap();
        globe.clone().publish_rings(&texture);
        let light = globe.ring_light(p, s);
        assert!((0.09..0.14).contains(&light), "{light}");
        assert_eq!(globe.ring_light(p, -s), 1.);
    }

    #[test]
    fn no_planetary_spill_survives_the_hyperspace_handoff() {
        for flux in [0.001, 0.45, 1., 6.8] {
            for frame in 0..=1000 {
                let t = frame as f32 * 0.001;
                let warp = super::super::jump::envelope(t);
                let value = probe_intensity(flux, warp);
                if (0.49..=0.51).contains(&t) {
                    assert_eq!(value, 0.);
                }
                let ev = (13.18 + flux.clamp(0.004, 6.8).log2()).lerp(12.2, warp);
                let expected = 7200. * (1. - warp);
                assert!((value / (ev - 13.18).exp2() - expected).abs() < 0.02);
            }
        }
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
            // Sample a clear disc, away from both an eclipse and polar night.
            // Keep the original terrestrial latitude so the zenith test
            // measures blue sky outside the direct solar aureole.
            let t = (0..48)
                .map(|h| h as f64 * 3600.)
                .find(|&t| {
                    p.up = if b < super::super::PORT_COUNT {
                        nav::normal(body.lat, nav::lat_lon(nav::sun(b, t)).1)
                    } else {
                        nav::sun(b, t)
                    };
                    nav::eclipse(b, p.world(), t) > 0.99
                })
                .expect("sunlit orbit");
            p.east = nav::east(p.up);
            let orbit = Probe::new(p, t);
            let mut rotated = p;
            rotated.yaw = 2.;
            assert!(orbit.matches(&Probe::new(rotated, t)));
            if nav::system(b) == 0 {
                assert!(!orbit.matches(&Probe::new(p, t + body.day.abs() * 43_200.)));
            }
            assert!(orbit.radius < 0.6);
            assert!(orbit.air < 1e-6, "{}", body.code);
            let sunlit = orbit.radiance(Vec3::NEG_Y);
            assert!(sunlit.is_finite() && sunlit.min_element() > 0.);
            let shadow = Probe {
                sun: Vec3::NEG_Y,
                ..orbit.clone()
            };
            assert!(sunlit.length() > shadow.radiance(Vec3::NEG_Y).length());
            if crate::voyage::nav::landable(b) {
                let mut landed = p;
                landed.altitude = terrain::height(b, p.up);
                let site = Probe::new(landed, t);
                assert!(!site.matches(&orbit));
                assert_eq!(site.radius, 1.);
                assert_eq!(site.air > 0., sky::atmosphere(b).is_some());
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
    fn unloaded_globe_fades_out_local_soil_before_dropping_the_site() {
        for body in 0..5 {
            let mut p = Position::anchor(body);
            let end = Probe::site_limit(p);
            p.altitude = end - 2.;
            let near = Probe::new(p, 0.);
            p.altitude += 4.;
            let far = Probe::new(p, 0.);
            assert!(
                near.albedo(Vec3::Y).distance(far.albedo(Vec3::Y)) < 1e-5,
                "body {body}, weights {} and {}",
                near.orbital_weight(),
                far.orbital_weight()
            );
            assert!((near.radius - far.radius).abs() < 4e-6);
            assert!(far.albedo(Vec3::Y).distance(far.average) < 1e-5);
            assert_eq!(far.local_water, 0.);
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
    fn a_grazing_solar_ray_at_the_ship_does_not_dim_the_planet() {
        let mut p = Position::anchor(4);
        let sun = nav::sun(4, 0.);
        p.up = (nav::east(sun) - sun * 1.5).normalize();
        p.east = nav::east(p.up);
        let probe = Probe::new(p, 0.);
        assert!(probe.transmission.x < 0.5);
        assert_eq!(probe.reflected_sun, Vec3::ONE);
        p.altitude = 100.;
        let low = Probe::new(p, 0.);
        assert!(low.reflected_sun.distance(low.transmission) < 1e-6);
    }

    #[test]
    fn port_samples_clear_the_raked_webs_and_conserve_left_right_balance() {
        let mut flux = 0.;
        for row in port_samples().as_chunks::<8>().0 {
            for (i, &(ray, weight)) in row.iter().enumerate() {
                let (other, w) = row[7 - i];
                assert!(weight > 0. && ray.is_normalized());
                assert_eq!(weight, w);
                assert_eq!(ray.z, -other.z);
                let p = ray * (-6.68 / ray.x);
                let rib = 3.085 + 0.235 * (p.y + 0.332) / 3.5;
                assert!((p.z.abs() - rib).abs() > 0.176);
                assert_eq!(p.z.abs() > rib, i == 0 || i == 7);
                flux += weight;
            }
        }
        assert!((0.72..0.9).contains(&flux), "{flux}");
    }

    #[test]
    fn fore_and_aft_admit_different_hemispheres_without_changing_total_flux() {
        let p = Probe {
            sun: Vec3::Y,
            ..Probe::new(Position::anchor(3), 0.)
        };
        let down = Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
        let tilt = Quat::from_rotation_x(0.36) * down;
        let [fore, aft] = p.port_halves(tilt);
        assert!(aft.length() > 2. * fore.length(), "{fore} {aft}");
        let reference: Vec3 = port_samples()
            .iter()
            .map(|&(ray, w)| p.radiance(tilt * ray) * w)
            .sum();
        assert!(reference.distance((fore + aft) * 0.5) < 1e-5);
        let [a, b] = p.port_halves(tilt * Quat::from_rotation_x(std::f32::consts::PI));
        assert!(a.length() > b.length());
    }

    #[test]
    fn orbital_land_fraction_rejects_mirror_glints_on_dark_inland_soil() {
        let mut p = Probe {
            sun: Vec3::Y,
            ground: Vec3::splat(0.01),
            average: Vec3::splat(0.01),
            ..Probe::new(Position::anchor(2), 0.)
        };
        let baseline = p.radiance(Vec3::NEG_Y);
        let image = Image::new(
            Extent3d {
                width: 256,
                height: 128,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            vec![255; 256 * 128 * 4],
            TextureFormat::Rgba8Unorm,
            RenderAssetUsages::MAIN_WORLD,
        );
        let globe = Globe::new(2);
        globe.clone().publish_coast(&image);
        let old = p.clone();
        p.coast = globe.coast.get().cloned();
        assert!(!p.matches(&old));
        let inland = p.radiance(Vec3::NEG_Y);
        assert!(baseline.min_element() > inland.max_element() + 2.);
        p.radius = 1.;
        let local = p.radiance(Vec3::NEG_Y);
        p.coast = None;
        assert_eq!(local, p.radiance(Vec3::NEG_Y));
    }

    #[test]
    fn the_port_rejects_light_outside_its_aperture() {
        let mars = Probe {
            sun: Vec3::Y,
            ..Probe::new(Position::anchor(4), 0.)
        };
        let down = Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
        let rock = mars.through_port(down);
        assert!(rock.x > 4. * rock.z);
        assert!(rock.length() > 5. * mars.through_port(Quat::IDENTITY).length());
        let dark = Probe {
            sun: Vec3::NEG_Y,
            ..mars.clone()
        };
        assert!(dark.through_port(down).length() < 0.02 * rock.length());
    }

    #[test]
    fn orbital_arcs_follow_atmosphere_colour_and_local_sunlight() {
        for body in [1, 3, 4, 8] {
            let probe = Probe {
                sun: Vec3::X,
                ..Probe::new(Position::anchor(body), 0.)
            };
            let y = -(1. - probe.radius.powi(2)).sqrt() + 0.001;
            let ray = Vec3::new(probe.radius, y, 0.).normalize();
            let arc = probe.radiance(ray);
            if body == 3 {
                assert!(arc.max_element() < 0.25);
            } else {
                assert!(arc.length() > 2. * probe.radiance(ray.with_x(-ray.x)).length());
                assert_eq!(arc.z > arc.x, body == 8);
            }
        }
    }

    #[test]
    fn sunset_leaves_a_cooler_opposite_horizon() {
        let mut p = Position::anchor(2);
        p.up = nav::east(nav::sun(2, 0.));
        p.east = nav::east(p.up);
        p.altitude = terrain::height(2, p.up);
        let dusk = Probe::new(p, 0.);
        let warm = dusk.radiance(dusk.sun);
        let cool = dusk.radiance(-dusk.sun);
        assert!(warm.x > 2. * warm.z && cool.z > cool.x);
        assert!(!dusk.matches(&Probe {
            horizon: Vec3::ZERO,
            ..dusk.clone()
        }));
    }

    #[test]
    fn roughness_mips_and_diffuse_integral_preserve_energy() {
        let mut p = Position::anchor(2);
        p.altitude = terrain::height(2, p.up);
        let probe = Probe::new(p, 0.);
        let (diffuse, specular) = bake(&probe, &Filters::new());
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
    fn reflection_swap_waits_for_both_maps_in_the_same_render_frame() {
        let mut images = Assets::<Image>::default();
        let diffuse = images.add(Image::default());
        let specular = images.add(Image::default());
        let mut pending = Pending::Uploading(
            EnvironmentMapLight {
                diffuse_map: diffuse.clone(),
                specular_map: specular.clone(),
                ..default()
            },
            AtomicBool::new(false),
        );
        assert!(pending.poll(&mut images, 100.).is_none());
        for only in [&diffuse, &specular] {
            pending.confirm(|map| map == only);
            assert!(pending.poll(&mut images, 200.).is_none());
        }
        pending.confirm(|map| map == &diffuse || map == &specular);
        let light = pending.poll(&mut images, 300.).unwrap();
        assert_eq!(light.diffuse_map, diffuse);
        assert_eq!(light.specular_map, specular);
        assert_eq!(light.intensity, 300.);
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
