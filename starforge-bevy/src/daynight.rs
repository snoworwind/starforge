//! Day/night cycle, sky color, sun light, stars & space preview.

mod aurora;

use crate::planet_scale::{PLANET_SCALE, smoothstep};
use crate::player::Player;
use crate::space::FlightMode;
use crate::world::World;
use bevy::asset::RenderAssetUsages;
use bevy::camera::Exposure;
use bevy::light::{
    Atmosphere, AtmosphereEnvironmentMapLight, CascadeShadowConfigBuilder, GlobalAmbientLight,
    NotShadowCaster, SunDisk, VolumetricLight, atmosphere::ScatteringMedium, light_consts::lux,
};
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::pbr::{ContactShadows, DistanceFog, FogFalloff};
use bevy::post_process::bloom::Bloom;
use bevy::prelude::*;
use serde::{Deserialize, Serialize};

/// The local voxel world is a small section of a much larger planet. These
/// radii keep the atmospheric horizon visually close to flat while still
/// giving Bevy's scattering integrator a real shell to march through.
pub const GROUND_ATMOSPHERE_INNER_RADIUS: f32 =
    crate::planet_scale::PLANET_SCALE.local_planet_radius;
pub const GROUND_ATMOSPHERE_OUTER_RADIUS: f32 =
    GROUND_ATMOSPHERE_INNER_RADIUS + crate::planet_scale::PLANET_SCALE.atmosphere_top;
/// The voxel scene is much smaller than Bevy's physical-scale examples, so
/// the physical RAW_SUNLIGHT value needs a strong direct-light boost.
///
/// NOTE: this is now `1.0` — physical sunlight. The old `15.0` boost was
/// tuned against the removed AutoExposure pass, which permanently clamped the
/// exposure to −3 EV (the `-3..3` histogram saturated at its top bin in
/// daylight), so the boost only compensated for that darkening. With the
/// fixed `Exposure { ev100: 13.0 }` baseline (Bevy's atmosphere example
/// configuration), RAW_SUNLIGHT × 1.0 is the correct physical value.
pub const DIRECT_SUNLIGHT_BOOST: f32 = 1.0;
/// Indirect fill keeps shadowed voxel faces and night terrain readable.
/// The runtime F3 values remain multipliers, so saved settings need no
/// migration.
const GROUND_ATMOSPHERE_FILL_BASE: f32 = 0.90;
const GROUND_DAY_EXPOSURE_EV100: f32 = 13.0;
const GROUND_NIGHT_EXPOSURE_BIAS: f32 = 5.5;
const GROUND_SHELTER_EXPOSURE_BIAS: f32 = 2.0;

/// Sample skylight at the camera between voxel centers. Bilinear weights
/// soften the transition at doorways and prevent brief two-stop flashes
/// when the camera crosses a single ceiling block. Read each chunk once.
fn shelter_coverage(world: Option<&World>, position: Vec3) -> f32 {
    use crate::data::{CHUNK, WORLD_H, block_by_id};
    let Some(world) = world else { return 0.0 };
    let first_y = (position.y.floor() as i32 + 1).max(0);
    if first_y >= WORLD_H {
        return 0.0;
    }
    let last_y = (first_y + 64).min(WORLD_H - 1);
    let p = position.xz() - Vec2::splat(0.5);
    let cell = p.floor().as_ivec2();
    let t = p - p.floor();
    let mut coverage = 0.0;
    for (x, wx) in [(cell.x, 1.0 - t.x), (cell.x + 1, t.x)] {
        for (z, wz) in [(cell.y, 1.0 - t.y), (cell.y + 1, t.y)] {
            let Some(chunk) = world.get_chunk(x.div_euclid(CHUNK), z.div_euclid(CHUNK)) else {
                continue;
            };
            let (lx, lz) = (x.rem_euclid(CHUNK), z.rem_euclid(CHUNK));
            for y in first_y..=last_y {
                let block = block_by_id(chunk.cell(crate::world::lidx(lx, y, lz)));
                if block.solid && !block.transparent && !block.liquid {
                    coverage += wx * wz;
                    break;
                }
            }
        }
    }
    coverage.clamp(0.0, 1.0)
}

/// Trace indirect sky light back through face-connected air and glass.
/// Search in increasing path length so even a bent passage admits light,
/// while a single opaque wall or ceiling can seal a room at any altitude.
fn sky_light_at(world: &World, eye: Vec3) -> f32 {
    const R: i32 = 12;
    const SIDE: usize = (2 * R + 1) as usize;
    if eye.y >= crate::data::WORLD_H as f32 {
        return 1.0;
    }
    let origin = eye.floor().as_ivec3();
    const HORIZON: i32 = 6;
    const WIDTH: usize = SIDE + 2 * HORIZON as usize;
    let mut heights = [[-1; WIDTH]; WIDTH];
    let mut height = |p: IVec3| {
        let i = p - origin + IVec3::splat(R + HORIZON);
        let h = &mut heights[i.x as usize][i.z as usize];
        if *h < 0 {
            *h = world.sky_floor(p.x, p.z);
        }
        *h
    };
    let mut visited = [[[false; SIDE]; SIDE]; SIDE];
    let mut queue = std::collections::VecDeque::new();
    let mut best = 0.0_f32;
    queue.push_back((origin, 0));
    visited[R as usize][R as usize][R as usize] = true;
    while let Some((p, distance)) = queue.pop_front() {
        let transmission = (1.0 - distance as f32 / R as f32).powi(2);
        if transmission <= best {
            break;
        }
        if p.y >= height(p) {
            // Estimate visible sky angle from the rim of a narrow shaft.
            // Preserve sub-cell vertical motion while descending.
            let y = p.y as f32 + eye.y.fract();
            let mut aperture = 0.0;
            for dir in [IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z] {
                // A wide shaft can have air on all four adjacent cells.
                // The steepest rim in each direction limits that slice of sky.
                let mut slope = 0.0_f32;
                for step in 1..=HORIZON {
                    let rise = height(p + dir * step) as f32 - y;
                    slope = slope.max(rise / step as f32);
                }
                aperture += 0.25 / (1.0 + (slope / 3.0).powi(2));
            }
            best = best.max(aperture * transmission);
            if best >= 1.0 {
                return 1.0;
            }
        }
        if distance + 1 >= R {
            continue;
        }
        for dir in [
            IVec3::X,
            IVec3::NEG_X,
            IVec3::Y,
            IVec3::NEG_Y,
            IVec3::Z,
            IVec3::NEG_Z,
        ] {
            let next = p + dir;
            let i = next - origin + IVec3::splat(R);
            let seen = &mut visited[i.x as usize][i.y as usize][i.z as usize];
            if *seen || next.y < 0 {
                continue;
            }
            *seen = true;
            let b = crate::data::block_by_id(world.get(next.x, next.y, next.z));
            if !b.solid || b.transparent || b.liquid {
                queue.push_back((next, distance + 1));
            }
        }
    }
    best
}

/// Limit the voxel search to 15 Hz when standing still. Re-sample after
/// edits even if the camera never moves, and blend every rendered frame.
#[derive(Default)]
pub(crate) struct SkyProbe {
    sample: Option<(IVec3, f32)>,
    elapsed: f32,
    enclosure: f32,
}

impl SkyProbe {
    fn update(&mut self, world: &World, eye: Vec3, dt: f32) -> f32 {
        let cell = eye.floor().as_ivec3();
        self.elapsed += dt;
        let target = match self.sample {
            Some((last, target)) if last == cell && self.elapsed < 1.0 / 15.0 => target,
            _ => {
                let target = 1.0 - sky_light_at(world, eye);
                if self.sample.is_none() {
                    self.enclosure = target;
                }
                self.sample = Some((cell, target));
                self.elapsed = 0.0;
                target
            }
        };
        self.enclosure += (target - self.enclosure) * (1.0 - (-6.0 * dt).exp());
        self.enclosure
    }
}

/// Camera gain doubles per stop. Cancel that gain on outdoor light so
/// adapting to the cave cannot brighten the shaft halfway down.
fn sky_transmission(enclosure: f32, stops: f32) -> f32 {
    (1.0 - enclosure) * (-stops).exp2()
}

/// Eyes adapt more slowly to shade than to a sudden burst of sunlight.
/// Exponential convergence keeps the result independent of the frame rate.
fn adapt_exposure(current: f32, target: f32, dt: f32) -> f32 {
    let speed = if target > current { 9.0 } else { 3.5 };
    target + (current - target) * (-speed * dt.clamp(0.0, 0.25)).exp()
}

/// Runtime lighting controls exposed by the in-game F3 panel. These are
/// deliberately kept separate from the physical scene setup so artists can
/// tune the presentation without recompiling the renderer.
#[derive(Resource, Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LightingTuning {
    /// Multiplier for direct sunlight at full day.
    pub sunlight_boost: f32,
    /// Visible Raymarched SunDisk intensity.
    pub sun_disk_intensity: f32,
    /// Outdoor atmosphere-to-PBR environment fill.
    pub atmosphere_fill: f32,
    /// Global indirect ambient-light multiplier.
    pub ambient_multiplier: f32,
    /// Atmosphere environment fill used by the orbital scene.
    pub space_atmosphere_fill: f32,
    pub local_exposure: f32,
    pub sharpening: f32,
    /// Bloom spill strength applied to the HDR camera.
    pub bloom_intensity: f32,
    /// Brightness threshold at which Bloom starts contributing.
    pub bloom_threshold: f32,
    /// Soft transition width around the Bloom threshold.
    pub bloom_threshold_softness: f32,
    /// Low-frequency Bloom spill/halo boost.
    pub bloom_low_frequency_boost: f32,
}

impl Default for LightingTuning {
    fn default() -> Self {
        Self {
            sunlight_boost: DIRECT_SUNLIGHT_BOOST,
            sun_disk_intensity: 1.0,
            atmosphere_fill: 1.0,
            ambient_multiplier: 1.0,
            space_atmosphere_fill: 1.0,
            local_exposure: 0.72,
            sharpening: 0.45,
            bloom_intensity: 0.07,
            bloom_threshold: 1.5,
            bloom_threshold_softness: 0.2,
            bloom_low_frequency_boost: 0.35,
        }
    }
}

impl LightingTuning {
    /// Load the runtime lighting controls from the user settings file. Older
    /// settings files deserialize to `Default` because the resource carries
    /// serde defaults for every field.
    pub fn from_settings(settings: &crate::save::Settings) -> Self {
        let mut tuning = settings.lighting;
        tuning.sanitize();
        tuning
    }

    pub fn save_to_settings(self, settings: &mut crate::save::Settings) {
        let mut tuning = self;
        tuning.sanitize();
        settings.lighting = tuning;
    }

    pub fn sanitize(&mut self) {
        // A05: ranges/defaults come from the shared settings registry instead
        // of a second copy in this file.
        crate::visual::sanitize_lighting_tuning(self, None);
    }
}

#[derive(Resource, Clone)]
pub struct AtmosphereAssets {
    pub earth: Handle<ScatteringMedium>,
}

#[derive(Component)]
pub struct GroundAtmosphere;

/// Saved clock in [0,1): midnight 0, sunrise 0.25, noon 0.5, sunset 0.75.
#[derive(Resource)]
pub struct DayTime(pub f32);

/// Space factor 0 (ground) .. 1 (space) — drives star visibility & black sky.
#[derive(Resource, Default)]
pub struct SpaceFactor(pub f32);

#[derive(Component)]
pub struct Sun;

#[derive(Component)]
pub struct GroundMoon;

#[derive(Component)]
pub struct Star;

fn lerp_color(a: Color, b: Color, t: f32) -> Color {
    let a = a.to_linear();
    let b = b.to_linear();
    Color::LinearRgba(LinearRgba {
        red: a.red + (b.red - a.red) * t,
        green: a.green + (b.green - a.green) * t,
        blue: a.blue + (b.blue - a.blue) * t,
        alpha: a.alpha + (b.alpha - a.alpha) * t,
    })
}

/// Day factor: 1.0 at noon, 0.0 at midnight (smooth).
pub fn day_factor(t: f32) -> f32 {
    ((t * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2).sin() * 0.5 + 0.5).clamp(0.0, 1.0)
}

/// Orbit has a stationary star. Rotate the planet, its terrain lookup and
/// the flight basis together. At saved noon the old atlas alignment is exact.
fn spin_axis() -> Vec3 {
    crate::space::SUN_POS
        .cross(Vec3::X)
        .cross(crate::space::SUN_POS)
        .normalize()
}
pub(crate) fn body_from_orbit(t: f32) -> Quat {
    let axis = spin_axis();
    Quat::from_axis_angle(axis, (t - 0.5) * std::f32::consts::TAU)
}
pub(crate) fn body_sun(t: f32) -> Vec3 {
    body_from_orbit(t) * crate::space::SUN_POS.normalize()
}
pub(crate) fn daylight_from_cosine(mu: f32) -> f32 {
    (0.5 + 0.5 * mu / crate::space::SUN_POS.normalize().x).clamp(0., 1.)
}
pub(crate) fn local_clock(t: f32, up: Vec3) -> f32 {
    let noon = crate::space::SUN_POS.normalize();
    let side = Vec3::X.cross(noon).normalize();
    let a = up.dot(noon);
    let b = up.dot(side);
    if a * a + b * b < 1e-10 {
        return t;
    }
    (t - b.atan2(a) / std::f32::consts::TAU).rem_euclid(1.)
}

/// Keep the broad gameplay clock (factory power, music, etc.) independent of
/// the short twilight interval. Don't illuminate undersides from below the
/// planet all night. Allow a brief afterglow for the atmosphere and high clouds.
fn solar_power(daylight: f32) -> f32 {
    daylight * smoothstep(0.36, 0.76, daylight)
}

fn sky_palette(
    biome: Option<&crate::data::Biome>,
    daylight: f32,
    space: f32,
    overcast: f32,
    evening: bool,
) -> (Color, Color) {
    let sky = biome.map_or((0.48, 0.72, 0.95), |b| b.sky);
    let haze = biome.map_or((0.70, 0.85, 1.0), |b| b.fog);
    let day = smoothstep(0.28, 0.82, daylight);
    let dusk = (1.0 - smoothstep(0.0, 0.19, (daylight - 0.5).abs())) * (1.0 - 0.6 * overcast);
    let night = Color::srgb(0.022, 0.034, 0.087);
    // A cool rose sunrise and an amber horizon at day's end. Keeping the
    // upper sky cooler also colors the shaded side of volumetric clouds.
    let (zenith, horizon) = if evening {
        (Color::srgb(0.49, 0.36, 0.67), Color::srgb(1.0, 0.49, 0.22))
    } else {
        (Color::srgb(0.38, 0.50, 0.80), Color::srgb(1.0, 0.61, 0.53))
    };
    let black = Color::srgb(0.005, 0.008, 0.02);
    let mut sky = lerp_color(night, Color::srgb(sky.0, sky.1, sky.2), day);
    // Keep the clear zenith bluer than the aerosol-rich horizon.
    if biome.is_some_and(|b| b.key == "lush") {
        sky = lerp_color(
            sky,
            Color::srgb(0.23, 0.55, 0.93),
            smoothstep(0.58, 0.91, daylight) * (1. - overcast) * 0.85,
        );
    }
    sky = lerp_color(sky, Color::srgb(0.38, 0.45, 0.55), day * overcast * 0.65);
    sky = lerp_color(sky, zenith, dusk * 0.60);
    let haze = lerp_color(sky, Color::srgb(haze.0, haze.1, haze.2), day * 0.55);
    let haze = lerp_color(haze, horizon, dusk * 0.70);
    (
        lerp_color(sky, black, space),
        lerp_color(haze, black, space),
    )
}

fn fog_range(altitude: f32, space_scene: bool, overcast: f32) -> (f32, f32) {
    if space_scene {
        // Bevy divides by (end - start) even when no fog should be visible.
        return (1.0e8, 1.0e9);
    }
    let thin = smoothstep(
        (PLANET_SCALE.cloud_bottom + PLANET_SCALE.cloud_top) * 0.5,
        PLANET_SCALE.sky_space_fade_end,
        altitude,
    );
    (
        (240.0 - 212.64 * overcast) + thin * 1_600.0,
        (3_840.0 - 3_232.8 * overcast) + thin * 6_400.0,
    )
}

fn target_ev100(daylight: f32, space: f32, coverage: f32) -> f32 {
    // Do not apply ground night vision to the always-sunlit orbital scene.
    let shelter = coverage * GROUND_SHELTER_EXPOSURE_BIAS;
    let bias =
        ((1.0 - daylight) * GROUND_NIGHT_EXPOSURE_BIAS + shelter).min(GROUND_NIGHT_EXPOSURE_BIAS);
    GROUND_DAY_EXPOSURE_EV100 - (1.0 - space) * bias
}

/// GlobalAmbientLight is multiplied by *physical camera exposure* in the
/// PBR shader. At EV13 the old 72 lux left less than 0.008 before albedo
/// and BRDF, crushing all unlit faces to black without an environment map.
/// Calibrate against the outdoor clock only, so walking behind a wall cannot
/// dim the whole planet. The atmosphere contributes part of this budget.
pub(crate) fn ambient_reference_lux(daylight: f32, space: f32, environment_map: bool) -> f32 {
    let outdoor = Exposure {
        ev100: target_ev100(daylight, space, 0.0),
    };
    let sky = if environment_map { 0.56 } else { 1.05 };
    let terrestrial = 0.34 + (sky - 0.34) * smoothstep(0.18, 0.7, daylight);
    let orbital = if environment_map { 0.18 } else { 0.40 };
    (terrestrial + (orbital - terrestrial) * space) / outdoor.exposure()
}

/// D01 QA helper: per-channel scales for sun / ambient / environment fill.
/// `Full` is the shipping look; the other two modes let the visual QA matrix
/// store paired "sun only" and "ambient only" frames for exposure review.
fn probe_scales(mode: crate::rendering::LightingProbeMode) -> (f32, f32, f32) {
    use crate::rendering::LightingProbeMode as Mode;
    match mode {
        Mode::Full => (1.0, 1.0, 1.0),
        Mode::SunOnly => (1.0, 0.0, 0.0),
        Mode::AmbientOnly => (0.0, 1.0, 1.0),
        // B04 overcast: dim hard sun, lift the sky/environment fill so
        // roughness is judged by broad reflection instead of a key light.
        Mode::Overcast => (0.35, 1.15, 1.0),
    }
}

pub fn daynight_system(
    time: Res<Time>,
    mut day: ResMut<DayTime>,
    mut sun_q: Query<
        (
            &mut Transform,
            &mut DirectionalLight,
            &mut SunDisk,
            Option<&Sun>,
        ),
        Without<GroundMoon>,
    >,
    mut moon_q: Query<(&mut Transform, &mut DirectionalLight), With<GroundMoon>>,
    weather: (
        Option<Res<crate::storms::StormState>>,
        Option<Res<crate::visual::ResolvedQuality>>,
        Option<Res<State<crate::GameState>>>,
        Option<Res<crate::space::ShipState>>,
    ),
    frame: Res<crate::visual::VisualFrame>,
    mut celestial: ResMut<crate::visual::CelestialLighting>,
    mut clear: ResMut<ClearColor>,
    (world, mut probe_sky): (Option<Res<World>>, Local<SkyProbe>),
    mut ambient: ResMut<GlobalAmbientLight>,
    // Capability fallback and QA NoPost remove individual components. A missing
    // environment map or Bloom must not freeze fog, exposure or the other pass.
    mut cameras: Query<
        (
            Option<&mut AtmosphereEnvironmentMapLight>,
            Option<&mut Bloom>,
            Option<&mut DistanceFog>,
            Option<&mut Exposure>,
            Option<&mut ContactShadows>,
        ),
        (With<Camera3d>, Without<Player>),
    >,
    mut space: ResMut<SpaceFactor>,
    mode: Res<FlightMode>,
    tuning: Res<LightingTuning>,
    probe: Option<Res<crate::rendering::LightingProbe>>,
    rules: Option<Res<crate::horizon_gameplay::StarforgeGameRules>>,
) {
    let advance_time = rules
        .as_deref()
        .map(|r| r.bool_rule("advance_time"))
        .unwrap_or(true);
    if advance_time
        && !weather
            .2
            .as_deref()
            .is_some_and(|state| *state.get() == crate::GameState::Loading)
    {
        day.0 = (day.0 + time.delta_secs() / 480.0) % 1.0; // JS DAY_LEN=480s 全周期
    }
    let xz = weather
        .3
        .as_deref()
        .filter(|_| matches!(*mode, FlightMode::Atmo))
        .map_or(frame.eye.xz().as_dvec2(), |ship| ship.pos.xz());
    let basis = crate::cube::frame(xz);
    let sun_direction = -(basis.inverse() * body_sun(day.0));
    let f = if mode.space_scene() {
        day_factor(day.0)
    } else {
        daylight_from_cosine(-sun_direction.y)
    };
    let cam_y = frame.eye.y;
    let home = mode.ground_scene() && world.as_deref().is_some_and(|w| w.biome().key == "lush");
    let sf = if mode.space_scene() {
        1.0
    } else {
        crate::planet_scale::space_fade(cam_y)
    };
    space.0 = sf;
    let storm = weather
        .0
        .as_deref()
        .filter(|_| weather.1.as_deref().is_some_and(|q| q.weather.effective));
    let overcast = crate::weather::storm_cover(storm, cam_y) * (1.0 - sf);

    // D01 QA matrix: one-effect-at-a-time scales. `Full` is the shipping look;
    // the probe never touches `Settings` or the save file.
    let (sun_scale, ambient_scale, environment_scale) =
        probe_scales(probe.as_deref().map(|probe| probe.mode).unwrap_or_default());

    let enclosure = if let Some(w) = world.as_deref().filter(|_| mode.ground_scene()) {
        probe_sky.update(w, frame.eye, time.delta_secs())
    } else {
        *probe_sky = SkyProbe::default();
        0.0
    };
    let sheltered = if mode.ground_scene() {
        shelter_coverage(world.as_deref(), frame.eye)
    } else {
        0.0
    };
    let outdoor_exposure = target_ev100(f, sf, sheltered);
    let cave_exposure = GROUND_DAY_EXPOSURE_EV100 - GROUND_NIGHT_EXPOSURE_BIAS;
    let target_exposure = outdoor_exposure + (cave_exposure - outdoor_exposure) * enclosure;
    // Compensate the gain actually applied this frame. Using the destination
    // EV here causes a flash when emerging from a dark room into daylight.
    let mut exposure_ev100 = target_exposure;
    for (_, _, _, exposure, _) in &mut cameras {
        if let Some(mut exposure) = exposure {
            exposure.ev100 = adapt_exposure(exposure.ev100, target_exposure, time.delta_secs());
            exposure_ev100 = exposure.ev100;
        }
    }
    let extra_gain = if mode.ground_scene() {
        (target_ev100(f, sf, 0.0) - exposure_ev100).max(0.0)
    } else {
        0.0
    };
    let sky_vis = sky_transmission(enclosure, extra_gain);
    let sunlight_boost = tuning.sunlight_boost.max(0.0);
    let power = solar_power(f) * (1.0 - 0.52 * overcast) * sky_vis;
    // Broad diffuse return from sunlit rock and snow. Exchange a fraction
    // of the direct key for cool skylight to soften repeated riser shadows.
    // A continuous elevation envelope avoids probing terrain every frame.
    let alpine_fill = if home {
        smoothstep(43., 95., cam_y) * (1. - sf) * 0.10
    } else {
        0.
    };
    let key_lux = lux::RAW_SUNLIGHT * power * sunlight_boost * 0.64;
    celestial.daylight = f;
    celestial.ground_sun_visible = false;
    for (mut tf, mut light, mut disk, ground_sun) in &mut sun_q {
        // At night the ground atmosphere should not receive a visible solar
        // beam or disk. The orbital sun remains visible because it is outside
        // the day/night horizon model.
        let ground_daylight = ground_sun.is_some();
        let probe_ambient_only = sun_scale <= 0.0;
        disk.intensity = if probe_ambient_only {
            0.0
        } else {
            tuning.sun_disk_intensity.max(0.0) * if ground_daylight { power } else { 1.0 }
        };
        if ground_sun.is_none() {
            // The orbital sun is a separate directional-light entity, but it
            // uses the same live direct-light control as the ground sun.
            light.illuminance = lux::RAW_SUNLIGHT * sunlight_boost * sun_scale;
            if !mode.space_scene() {
                continue;
            }
        } else {
            // The spin axis is perpendicular to the solar orbit. Local Y
            // becomes singular at zenith and used to flip the cascade grid.
            tf.look_to(sun_direction, basis.inverse() * spin_axis());
            // Most of the offset follows the cascade texel size. Keep the
            // depth term small and stable while walking across elevation bands.
            light.shadow_normal_bias = 1.4 + 4.0 * alpine_fill;
            light.shadow_depth_bias = 0.012;
            // Leave highlight headroom on sand and snow without changing the
            // orbital light, night exposure or indirect light in the shade.
            // Bevy also uses this light for the atmosphere seen through
            // openings. Keep a shadow-tested key outside even in a dark room.
            // Without cascades the fallback must not shine through ceilings.
            let exterior = if light.shadow_maps_enabled {
                0.22 * enclosure
                    * sky_transmission(0.0, extra_gain)
                    * solar_power(f)
                    * (1.0 - 0.52 * overcast)
                    * lux::RAW_SUNLIGHT
                    * sunlight_boost
                    * 0.64
            } else {
                0.0
            };
            light.illuminance = (key_lux + exterior) * sun_scale * (1. - alpine_fill);
            light.color = lerp_color(
                Color::srgb(1.0, 0.55, 0.28),
                Color::srgb(1.0, 0.97, 0.9),
                smoothstep(0.48, 0.83, f),
            );
            if !mode.ground_scene() {
                continue;
            }
            if *mode == FlightMode::Atmo && cam_y > PLANET_SCALE.upper_sky_start() {
                let weight = smoothstep(
                    PLANET_SCALE.upper_sky_start(),
                    crate::space::HANDOFF_Y,
                    cam_y,
                );
                light.illuminance +=
                    (lux::RAW_SUNLIGHT * sunlight_boost * sun_scale - light.illuminance) * weight;
                light.color = lerp_color(light.color, Color::srgb(1., 0.95, 0.82), weight);
            }
            celestial.ground_sun_visible = light.illuminance > 0.0;
        }
        // A02: publish the active light, never a hidden ground sun in orbit.
        let travel = tf.rotation * Vec3::NEG_Z;
        celestial.travel_direction = travel;
        celestial.to_sun_direction = -travel;
        celestial.sun_color = light.color.to_linear();
        celestial.sun_illuminance_lux = light.illuminance;
        celestial.sun_disk_intensity = disk.intensity;
    }

    // Moonlight comes from above the horizon, independently of the sun's
    // below-horizon direction. A low blue key light keeps terrain and PBR
    // surfaces readable without lifting the whole night sky.
    let moon_direction = Vec3::new(
        -sun_direction.x,
        (-sun_direction.y).min(-0.28),
        -sun_direction.z,
    )
    .normalize();
    for (mut transform, mut light) in &mut moon_q {
        transform.look_to(
            moon_direction,
            if moon_direction.y.abs() > 0.9999 {
                Vec3::Z
            } else {
                Vec3::Y
            },
        );
        light.illuminance =
            lux::RAW_SUNLIGHT * 0.0045 * (1.0 - smoothstep(0.1, 0.53, f)) * sun_scale * sky_vis;
        light.color = Color::srgb(0.58, 0.70, 1.0);
    }

    let (sky, fog_color) = sky_palette(
        world.as_deref().map(World::biome),
        f,
        sf,
        overcast,
        local_clock(day.0, basis * Vec3::Y) >= 0.5,
    );
    let cave_dark = Color::srgb(0.012, 0.015, 0.022);
    // An unobstructed line of sight to the sky stays bright at any depth.
    clear.0 = sky;
    celestial.zenith = clear.0.to_linear();
    let horizon = lerp_color(fog_color, cave_dark, enclosure);
    celestial.horizon = horizon.to_linear();
    let grazing = (1.0 - smoothstep(0.50, 0.76, f)) * (1.0 - overcast) * (1.0 - sf);
    let (start, end) = fog_range(cam_y, mode.space_scene(), overcast);

    // Keep these as scene-wide artist controls. Occlusion must be evaluated by
    // the shadow/occlusion passes per surface; changing them from camera roof
    // detection would incorrectly darken outdoor objects visible through a
    // doorway or window.
    let atmosphere_fill = if mode.space_scene() {
        tuning.space_atmosphere_fill.max(0.0)
    } else {
        GROUND_ATMOSPHERE_FILL_BASE * tuning.atmosphere_fill.max(0.0) * sky_vis
    } * environment_scale;
    let mut effective_fill = 0.0;
    let mut has_environment = false;
    for (fill, bloom, fog, _, contacts) in &mut cameras {
        // A long screen-space trace double-counts cast shadows between
        // successive steps. Trace less than one voxel on the home planet.
        if let Some(mut trace) = contacts {
            let (steps, thickness, length) = if home {
                (8, 0.045, 0.22)
            } else {
                (24, 0.15, 2.5)
            };
            if (trace.linear_steps, trace.thickness, trace.length) != (steps, thickness, length) {
                trace.linear_steps = steps;
                trace.thickness = thickness;
                trace.length = length;
            }
        }
        if let Some(mut fog) = fog {
            fog.falloff = FogFalloff::Linear { start, end };
            fog.color = horizon;
            // Bevy multiplies this by the exposed light energy. A white alpha
            // of 1 wipes out the horizon and samples shadows even in orbit.
            // Block solar fog scatter in sealed spaces.
            let scatter =
                0.035 * (1.0 - sf) * (1.0 - overcast) * smoothstep(0.38, 0.52, f) * sky_vis;
            // Broaden the forward lobe through the longer optical path at dusk.
            fog.directional_light_color = Color::linear_rgba(
                1.0,
                0.94 - 0.10 * grazing,
                0.87 - 0.20 * grazing,
                scatter * (1.0 + 0.65 * grazing),
            );
            fog.directional_light_exponent = 12.0 - 7.0 * grazing;
        }
        if let Some(mut fill) = fill {
            has_environment = true;
            fill.intensity = atmosphere_fill;
            effective_fill = atmosphere_fill;
        }
        if let Some(mut bloom) = bloom {
            bloom.intensity = tuning.bloom_intensity.max(0.0);
            bloom.low_frequency_boost = tuning.bloom_low_frequency_boost.max(0.0);
            bloom.prefilter.threshold = tuning.bloom_threshold.max(0.0);
            bloom.prefilter.threshold_softness = tuning.bloom_threshold_softness.clamp(0.0, 1.0);
        }
    }

    let day_amb = Color::srgb(0.80, 0.86, 0.96);
    let night_amb = Color::srgb(0.40, 0.48, 0.68);
    let fill_day = f + (1.0 - f) * sf;
    let bounce = lerp_color(day_amb, sky, 0.28 * (1.0 - sf));
    let bounce = lerp_color(bounce, Color::srgb(0.55, 0.69, 0.98), 0.42 * grazing);
    let outdoor_amb_color = lerp_color(night_amb, bounce, fill_day);
    let cave_amb_color = Color::srgb(0.32, 0.38, 0.50);
    ambient.color = lerp_color(outdoor_amb_color, cave_amb_color, enclosure);
    // 夜间保留暗部层次，并为阴影中的地形留出可辨识的亮度；
    // 深入封闭地下洞穴时与地表昼夜脱钩，收敛至恒定微弱洞穴底光，避免日光穿墙和昼夜漂移。
    // Reserve part of the daylight fill for directional voxel bounce.
    let sky_budget = 1.0 - 0.32 * (1.0 - sf) * smoothstep(0.28, 0.76, f);
    let outdoor_amb_lux = ambient_reference_lux(f, sf, has_environment) * sky_budget;
    let cave_amb_lux = 0.045
        / (Exposure {
            ev100: cave_exposure,
        })
        .exposure();
    ambient.brightness =
        (outdoor_amb_lux * sky_vis + cave_amb_lux * enclosure + alpine_fill * key_lux)
            * tuning.ambient_multiplier.max(0.0)
            * ambient_scale;

    // Terrain has its own sky access. Supply only the missing diffuse
    // component in the shader, after camera exposure, before fog/tonemapping.
    let outdoor = outdoor_amb_color.to_linear();
    let diffuse = (0.055 + 0.58 * f)
        * (1.0 - 0.48 * overcast)
        * tuning.ambient_multiplier.max(0.0)
        * ambient_scale;
    celestial.terrain_sky =
        (Vec3::new(outdoor.red, outdoor.green, outdoor.blue) * diffuse).extend(1.0 - enclosure);
    celestial.ambient_color = ambient.color.to_linear();
    celestial.ambient_brightness = ambient.brightness;
    celestial.environment_fill = effective_fill;
    celestial.exposure_ev100 = exposure_ev100;
}

/// A single inward-facing mesh, not hundreds of independent planes stuck at
/// the world origin. The angular distribution and colors are fixed in world
/// space. A transparent, non-depth-writing background lets clouds cover stars.
fn star_dome() -> Mesh {
    const FIELD: usize = 640;
    const COUNT: usize = FIELD + 720;
    const RADIUS: f32 = 12_000.0;
    let mut rng = crate::rng::Rng::new(0x57A1);
    let mut positions = Vec::with_capacity(COUNT * 4);
    let mut normals = Vec::with_capacity(COUNT * 4);
    let mut colors = Vec::with_capacity(COUNT * 4);
    let mut indices = Vec::with_capacity(COUNT * 6);
    // Fainter stars trace an inclined galactic plane. Offset the two arms
    // on either side of a sinuous dust lane, using the same mesh and draw.
    let tilt = Quat::from_rotation_y(0.85) * Quat::from_rotation_x(0.91);
    for i in 0..COUNT {
        let band = i >= FIELD;
        let (direction, right) = if band {
            let angle = rng.next() * std::f32::consts::PI;
            let side = if i % 2 == 0 { 1.0 } else { -1.0 };
            let offset = side * (0.018 + rng.next().powi(2) * 0.17) + (angle * 7.0).sin() * 0.028;
            let direction = (tilt * Vec3::new(angle.cos(), offset, -angle.sin())).normalize();
            if direction.y < 0.015 {
                continue;
            }
            (direction, tilt * Vec3::new(-angle.sin(), 0.0, -angle.cos()))
        } else {
            let azimuth = rng.next() * std::f32::consts::TAU;
            let y = 0.015 + rng.next() * 0.985;
            let horizontal = (1.0 - y * y).sqrt();
            (
                Vec3::new(azimuth.cos() * horizontal, y, azimuth.sin() * horizontal),
                Vec3::new(-azimuth.sin(), 0.0, azimuth.cos()),
            )
        };
        let up = direction.cross(right);
        let magnitude = rng.next().powi(3) * if band { 0.46 } else { 1.0 };
        let radius = RADIUS * (0.0009 + 0.0013 * magnitude);
        let tint = Vec3::new(0.64, 0.8, 1.0).lerp(Vec3::new(1.0, 0.84, 0.64), rng.next());
        let intensity = (0.28 + magnitude) * smoothstep(0.015, 0.20, direction.y);
        let a = positions.len() as u32;
        for corner in [right, -up, -right, up] {
            positions.push((direction * RADIUS + corner * radius).to_array());
            normals.push((-direction).to_array());
            colors.push((tint * intensity).extend(1.0).to_array());
        }
        indices.extend_from_slice(&[a, a + 1, a + 2, a, a + 2, a + 3]);
    }
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    );
    mesh.insert_indices(Indices::U32(indices));
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
    mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, colors);
    mesh
}

/// Spawn the sun, stars and lamp pool lights.
pub fn spawn_sky(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    earth_medium: Handle<ScatteringMedium>,
) -> Vec<Entity> {
    // Bevy's atmosphere pass renders both the Raymarched sky and the visible
    // SunDisk. The old emissive sun mesh is intentionally gone so there is a
    // single physically-sized sun in ground and atmospheric flight.
    commands.spawn((
        Atmosphere {
            inner_radius: GROUND_ATMOSPHERE_INNER_RADIUS,
            outer_radius: GROUND_ATMOSPHERE_OUTER_RADIUS,
            ground_albedo: Vec3::splat(0.3),
            medium: earth_medium,
        },
        Transform::from_xyz(
            0.0,
            crate::data::SEA_Y - GROUND_ATMOSPHERE_INNER_RADIUS,
            0.0,
        ),
        GroundAtmosphere,
        crate::InGame,
    ));

    // directional sunlight
    let mut sunlight = commands.spawn((
        DirectionalLight {
            illuminance: lux::RAW_SUNLIGHT * DIRECT_SUNLIGHT_BOOST,
            shadow_maps_enabled: !std::env::args().any(|a| a == "--no-sun-cascades"),
            contact_shadows_enabled: !std::env::args().any(|a| a == "--no-sun-contact"),
            // The voxel terrain is small relative to the 4096px cascade.
            // Keep the bias tight so nearby casters do not detach from the
            // ground and make their shadows appear to be missing.
            shadow_depth_bias: 0.005,
            shadow_normal_bias: 0.25,
            ..default()
        },
        SunDisk::EARTH,
        CascadeShadowConfigBuilder {
            num_cascades: 4,
            first_cascade_far_bound: 40.0,
            maximum_distance: 1200.0,
            ..default()
        }
        .build(),
        Transform::IDENTITY,
        Sun,
        crate::InGame,
    ));
    if !std::env::args().any(|a| a == "--no-sun-volumetric") {
        sunlight.insert(VolumetricLight);
    }
    commands.spawn((
        DirectionalLight {
            illuminance: 0.0,
            shadow_maps_enabled: false,
            ..default()
        },
        // A missing disk defaults to the full-strength Earth sun in Bevy.
        // The blue night key needs a larger, dimmer disk, not a second sun.
        SunDisk {
            angular_size: 0.018,
            intensity: 0.0008,
        },
        Transform::IDENTITY,
        GroundMoon,
        crate::InGame,
    ));
    let star_mat = materials.add(StandardMaterial {
        base_color: Color::WHITE,
        alpha_mode: AlphaMode::Add,
        // Sort behind the local transparent cloud shell, whatever the view
        // direction. Unlike opaque geometry, stars must not truncate rays.
        depth_bias: -50_000.0,
        unlit: true,
        fog_enabled: false,
        ..default()
    });
    commands.spawn((
        Mesh3d(meshes.add(star_dome())),
        MeshMaterial3d(star_mat),
        Visibility::Hidden,
        NotShadowCaster,
        Star,
        crate::InGame,
    ));
    aurora::spawn(commands, meshes, materials);
    // lamp pool (6 point lights)
    let mut pool = Vec::new();
    for _ in 0..6 {
        let e = commands
            .spawn((
                PointLight {
                    color: Color::srgb(1.0, 0.85, 0.62),
                    intensity: 0.0,
                    range: 11.0,
                    ..default()
                },
                crate::InGame,
            ))
            .id();
        pool.push(e);
    }
    pool
}

/// Day/night, sky & atmosphere plugin. Tuning is captured from settings in
/// `main` and passed in (no resource lookup during plugin build).
pub struct DayNightPlugin {
    pub lighting: LightingTuning,
}

fn sync_ground_atmosphere(
    mode: Res<FlightMode>,
    visual_frame: Res<crate::planet_scale::PlanetVisualFrame>,
    mut atmosphere: Query<&mut Transform, With<GroundAtmosphere>>,
    mut lights: Query<
        (
            &DirectionalLight,
            Has<Sun>,
            Has<GroundMoon>,
            &mut Visibility,
        ),
        With<SunDisk>,
    >,
) {
    // Orbital lights spawn and FlightMode can switch *after* CommonDaynight.
    // Gate both keys on the final mode before visibility propagation, so a
    // launch never gets a double sun and a landing never loses a frame of light.
    for (light, sun, moon, mut visibility) in &mut lights {
        let local = sun || moon;
        let visible = local == mode.ground_scene() && light.illuminance > 0.0;
        let wanted = if visible {
            Visibility::Visible
        } else {
            Visibility::Hidden
        };
        if *visibility != wanted {
            *visibility = wanted;
        }
    }
    // Bevy selects the nearest atmosphere regardless of Visibility. Move this
    // proxy after the final flight-mode and planet-frame updates, only once.
    let center = if mode.ground_scene() {
        visual_frame.center
    } else {
        Vec3::new(0.0, 1.0e9, 0.0)
    };
    for mut transform in &mut atmosphere {
        if transform.translation != center {
            transform.translation = center;
        }
    }
}

impl Plugin for DayNightPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(self.lighting)
            .add_systems(
                Update,
                daynight_system
                    .in_set(crate::schedule::GameSet::CommonDaynight)
                    .run_if(crate::app::scene_active),
            )
            .add_systems(
                Update,
                (sync_orbital_background, space_sky_sync_system, aurora::sync)
                    .chain()
                    .in_set(crate::schedule::GameSet::LateSwitchSky)
                    .run_if(in_state(crate::schedule::GameState::Playing)),
            )
            .add_systems(
                PostUpdate,
                sync_ground_atmosphere
                    .after(crate::planet_scale::update_visual_frame)
                    .before(bevy::transform::TransformSystems::Propagate),
            );
    }
}
// The flight systems run after CommonDaynight. A crossing can still
// change coordinate systems before the renderer extracts ClearColor.
fn sync_orbital_background(
    mode: Res<FlightMode>,
    ship: Res<crate::space::ShipState>,
    mut clear: ResMut<ClearColor>,
    mut space: ResMut<SpaceFactor>,
) {
    if mode.space_scene()
        || (*mode == FlightMode::Atmo && ship.pos.as_vec3().y >= PLANET_SCALE.sky_space_fade_end)
    {
        clear.0 = sky_palette(None, 1., 1., 0., false).0;
        space.0 = 1.;
    }
}

fn space_sky_sync_system(
    ship: Option<Res<crate::space::ShipState>>,
    mode: Res<crate::space::FlightMode>,
    day: Res<DayTime>,
    space: Res<SpaceFactor>,
    frame: Res<crate::visual::VisualFrame>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut stars: Query<
        (
            &mut Visibility,
            &mut Transform,
            &MeshMaterial3d<StandardMaterial>,
        ),
        With<Star>,
    >,
) {
    let daylight = daylight_from_cosine(
        crate::cube::direction(frame.eye.xz().as_dvec2())
            .as_vec3()
            .dot(body_sun(day.0)),
    );
    let upper = if *mode == FlightMode::Atmo {
        PLANET_SCALE.upper_sky_weight(ship.map_or(frame.eye.y, |s| s.pos.y as f32))
    } else {
        0.
    };
    let fade = star_fade(space.0, daylight) * (1. - upper);
    let show = mode.ground_scene() && fade > 0.0;
    for (mut vis, mut transform, handle) in &mut stars {
        let wanted = if show {
            Visibility::Visible
        } else {
            Visibility::Hidden
        };
        if *vis != wanted {
            *vis = wanted;
        }
        if !show {
            continue;
        }
        if transform.translation != frame.eye {
            transform.translation = frame.eye;
        }
        if materials
            .get(&handle.0)
            .is_some_and(|m| m.base_color.alpha() != fade)
            && let Some(mut mat) = materials.get_mut(&handle.0)
        {
            mat.base_color.set_alpha(fade);
        }
    }
}

/// Stars are hidden in full daylight, but remain visible at night and through
/// the dim dusk/dawn transition when the atmosphere is thin.
fn star_fade(space_factor: f32, daylight: f32) -> f32 {
    let night = 1.0 - smoothstep(0.12, 0.4, daylight);
    let high = smoothstep(0.55, 0.95, space_factor) * (1.0 - smoothstep(0.42, 0.65, daylight));
    night.max(high)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rendering::LightingProbeMode;

    #[test]
    fn clear_weather_extends_sight_without_lifting_storm_fog() {
        let (start, end) = fog_range(32., false, 1.);
        assert!((start - 27.36).abs() < 0.001 && (end - 607.2).abs() < 0.001);
        let clear = fog_range(32., false, 0.);
        assert_eq!(clear, fog_range(512., false, 0.));
        assert!(clear.0 > start && clear.1 > end);
    }

    #[test]
    fn shadow_grid_is_continuous_through_local_zenith() {
        let up = body_sun(0.5);
        let basis = crate::cube::frame(crate::planet_scale::surface_coordinates(up.as_dvec3()));
        let mut tf = Transform::IDENTITY;
        for frame in -120..=120 {
            let prev = tf.rotation;
            let to_sun = basis.inverse() * body_sun(0.5 + frame as f32 / (480.0 * 30.0));
            tf.look_to(-to_sun, basis.inverse() * spin_axis());
            assert!(tf.rotation.is_finite());
            assert!((tf.rotation * Vec3::Z).distance(to_sun) < 1e-5);
            if frame > -120 {
                assert!(prev.dot(tf.rotation).abs() > 0.999999);
            }
        }
    }

    #[test]
    fn orbital_limb_matches_sun_and_ship_through_every_handoff() {
        let sun = crate::space::SUN_POS.normalize();
        let mut checked = 0;
        for i in 0..32 {
            let t = i as f32 / 32.;
            let spin = body_from_orbit(t);
            for radial in [
                Vec3::X,
                -Vec3::X,
                Vec3::Y,
                -Vec3::Y,
                Vec3::Z,
                -Vec3::Z,
                sun,
                -sun,
                Vec3::new(-1., 1., 0.99).normalize(),
                Vec3::new(1., 1., 1.).normalize(),
            ] {
                let xz = crate::planet_scale::surface_coordinates((spin * radial).as_dvec3());
                let frame = crate::cube::frame(xz);
                let local = frame.inverse() * body_sun(t);
                let mu = radial.dot(sun);
                assert!((local.y - mu).abs() < 2e-5);
                assert_eq!(local.y > 0., mu > 0.);
                let back = spin.inverse() * crate::cube::direction(xz).as_vec3();
                assert!(back.distance(radial) < 2e-5);
                let view = Quat::from_euler(EulerRot::YXZ, 0.7, -0.38, 0.12);
                let landed = frame.inverse() * spin * view;
                assert!((spin.inverse() * frame * landed).dot(view).abs() > 0.99999);
                assert!((daylight_from_cosine(local.y) - daylight_from_cosine(mu)).abs() < 2e-5);
                checked += 1;
            }
            assert!((local_clock(t, Vec3::X) - t).abs() < 1e-6);
            assert!((daylight_from_cosine(body_sun(t).x) - day_factor(t)).abs() < 1e-5);
        }
        println!("SOLAR_HANDOFF cases={checked}");
    }

    fn sealed_room() -> (World, i32) {
        use crate::data::ids;
        let mut world = World::new(4, "lush", 1);
        let y = crate::data::WORLD_H - 8;
        for x in 1..=7 {
            for z in 1..=7 {
                for h in 0..=4 {
                    let wall = x == 1 || x == 7 || z == 1 || z == 7 || h == 0 || h == 4;
                    world.set(x, y + h, z, if wall { ids::PLANKS } else { ids::AIR });
                }
            }
        }
        (world, y)
    }

    #[test]
    fn sealed_surface_room_only_receives_sky_light_through_openings() {
        use crate::data::ids;
        let (mut world, y) = sealed_room();
        let eye = Vec3::new(4.5, y as f32 + 2.5, 4.5);
        assert_eq!(sky_light_at(&world, eye), 0.0);
        let mut probe = SkyProbe::default();
        assert_eq!(probe.update(&world, eye, 0.0), 1.0);
        world.set(1, y + 2, 4, ids::GLASS);
        let window = sky_light_at(&world, eye);
        assert!(window > 0.0 && window < sky_light_at(&world, eye - Vec3::X * 2.0));
        let opening = probe.update(&world, eye, 0.1);
        assert!(opening > 1.0 - window && opening < 1.0);
        world.set(1, y + 2, 4, ids::PLANKS);
        assert!(probe.update(&world, eye, 0.1) > opening);
        assert_eq!(sky_light_at(&world, eye), 0.0);
        world.set(4, y + 4, 4, ids::AIR);
        assert!(sky_light_at(&world, eye) > window);
    }

    #[test]
    fn a_lamp_can_light_a_sealed_room_without_admitting_daylight() {
        use crate::data::ids;
        use crate::materials::{LampPool, lamp_pool_system};
        let (mut world, y) = sealed_room();
        world.set(4, y + 3, 4, ids::LAMP);
        let eye = Vec3::new(4.5, y as f32 + 2.0, 4.5);
        assert_eq!(sky_light_at(&world, eye), 0.0);
        let mut app = App::new();
        let mut player = Player::new(crate::data::Difficulty::Normal);
        player.pos = eye.as_dvec3();
        app.world_mut().spawn(player);
        let lamp = app.world_mut().spawn(PointLight::default()).id();
        app.insert_resource(world)
            .insert_resource(LampPool {
                entities: vec![lamp],
                timer: 0.0,
            })
            .init_resource::<Time>()
            .init_resource::<crate::visual::ResolvedQuality>()
            .init_resource::<crate::visual::WorldEpoch>()
            .insert_resource(FlightMode::Planet)
            .add_systems(Update, lamp_pool_system);
        app.update();
        let light = app.world().get::<PointLight>(lamp).unwrap();
        let source = app.world().get::<Transform>(lamp).unwrap().translation;
        assert!(light.intensity > 0.0 && source.distance(eye) < light.range);
        assert!(source.y > eye.y && source.y < (y + 3) as f32);
        app.world_mut()
            .resource_mut::<World>()
            .set(4, y + 3, 4, ids::AIR);
        app.world_mut().resource_mut::<LampPool>().timer = 0.0;
        app.update();
        assert_eq!(app.world().get::<PointLight>(lamp).unwrap().intensity, 0.0);
    }

    #[test]
    fn shaft_light_fades_without_cutting_off_open_sky() {
        let mut world = World::new(4, "lush", 1);
        let top = crate::data::WORLD_H - 2;
        for x in -1..=1 {
            for z in -1..=1 {
                // Keep the bottom opening beyond the indirect light search radius.
                for y in top - 26..top {
                    world.set(
                        x,
                        y,
                        z,
                        if x == 0 && z == 0 {
                            crate::data::ids::AIR
                        } else {
                            crate::data::ids::STONE
                        },
                    );
                }
            }
        }
        let mut last = 0.0;
        for i in 0..=48 {
            let depth = i as f32 * 0.25;
            let e = 1.0 - sky_light_at(&world, Vec3::new(0.5, top as f32 - depth, 0.5));
            assert!(
                e >= last && e - last < 0.06,
                "depth={depth}, previous={last}, current={e}"
            );
            assert!(sky_transmission(e, 5.5) > 0.0);
            last = e;
        }
        assert!(last > 0.9 && last < 1.0);
        assert_eq!(sky_transmission(1.0, 5.5), 0.0);
    }

    #[test]
    fn wider_shafts_admit_more_light_but_still_dim_with_depth() {
        use crate::data::ids;
        let mut world = World::new(4, "lush", 1);
        let top = crate::data::WORLD_H - 2;
        let mut previous = 0.0;
        for radius in 1..=3 {
            for x in -radius..=radius {
                for z in -radius..=radius {
                    let wall = i32::abs(x) == radius || i32::abs(z) == radius;
                    for y in top - 26..top {
                        world.set(x, y, z, if wall { ids::STONE } else { ids::AIR });
                    }
                }
            }
            let at = |d| sky_light_at(&world, Vec3::new(0.5, top as f32 - d, 0.5));
            assert!(at(12.0) > previous && at(12.0) < at(6.0) && at(6.0) < at(1.0));
            previous = at(12.0);
        }
    }

    #[test]
    fn saved_clock_twilight_and_exposure_keep_their_reference_points() {
        for (t, expected) in [(0.0, 0.0), (0.25, 0.5), (0.5, 1.0), (0.75, 0.5), (1.0, 0.0)] {
            let f = day_factor(t);
            let direction = -(crate::cube::frame(Default::default()).inverse() * body_sun(t));
            assert!((daylight_from_cosine(-direction.y) - f).abs() < 1e-5);
            assert!((f - expected).abs() < 1e-5);
            assert!((direction.length() - 1.0).abs() < 1e-5);
            if expected == 0.5 {
                assert!(direction.y.abs() < 1e-5);
            }
        }
        assert_eq!(solar_power(0.25), 0.0);
        assert!(solar_power(0.5) > 0.0 && solar_power(0.5) < 0.5);
        assert_eq!(solar_power(1.0), 1.0);
        assert_eq!(target_ev100(1.0, 0.0, 0.0), 13.0);
        assert_eq!(target_ev100(1.0, 0.0, 1.0), 11.0);
        assert_eq!(target_ev100(0.0, 0.0, 1.0), 7.5);
        assert_eq!(target_ev100(0.0, 1.0, 1.0), 13.0);
        assert!(target_ev100(0.0, 0.5, 0.0) > target_ev100(0.0, 0.0, 0.0));
    }

    #[test]
    fn fallback_preserves_sky_fill_at_physical_exposure() {
        for t in [0.25, 0.30, 0.5, 0.65] {
            let day = day_factor(t);
            let exposure = Exposure {
                ev100: target_ev100(day, 0.0, 0.0),
            }
            .exposure();
            let low = ambient_reference_lux(day, 0.0, false) * exposure;
            let high = ambient_reference_lux(day, 0.0, true) * exposure;
            assert!((0.70..1.1).contains(&low));
            assert!((0.41..low).contains(&high));
        }
    }

    #[test]
    fn exposure_changes_gradually_at_doors_and_respects_transparent_roofs() {
        let mut world = World::new(4, "lush", 1);
        let y = crate::data::WORLD_H - 1;
        world.set(-1, y, 0, crate::data::ids::STONE);
        world.set(0, y, 0, crate::data::ids::GLASS);
        let at = |x| shelter_coverage(Some(&world), Vec3::new(x, y as f32 - 1.0, 0.5));
        assert_eq!(at(-0.5), 1.0);
        assert_eq!(at(0.0), 0.5);
        assert_eq!(at(0.5), 0.0);
        assert!((at(-0.001) - at(0.001)).abs() < 0.003);
        let dim = adapt_exposure(13.0, 11.0, 0.1);
        let bright = adapt_exposure(11.0, 13.0, 0.1);
        assert!(bright - 11.0 > 13.0 - dim);
        assert!((11.0..13.0).contains(&dim) && (11.0..13.0).contains(&bright));
        assert!((adapt_exposure(dim, 11.0, 0.1) - adapt_exposure(13.0, 11.0, 0.2)).abs() < 1e-5);
    }

    #[test]
    fn emerging_into_daylight_does_not_overexpose_the_sky() {
        let mut time = Time::<()>::default();
        time.advance_by(std::time::Duration::from_millis(16));
        let mut app = App::new();
        app.insert_resource(time)
            .insert_resource(DayTime(0.5))
            .insert_resource(FlightMode::Planet)
            .init_resource::<crate::visual::VisualFrame>()
            .init_resource::<crate::visual::CelestialLighting>()
            .init_resource::<GlobalAmbientLight>()
            .init_resource::<LightingTuning>()
            .init_resource::<ClearColor>()
            .init_resource::<SpaceFactor>()
            .add_systems(Update, daynight_system);
        // Simulate a camera still adapted to a sealed room at noon.
        let camera = app
            .world_mut()
            .spawn((Camera3d::default(), Exposure { ev100: 7.5 }))
            .id();
        let mut first = None;
        for _ in 0..48 {
            app.update();
            let exposure = app.world().get::<Exposure>(camera).unwrap();
            let brightness =
                app.world().resource::<GlobalAmbientLight>().brightness * exposure.exposure();
            let baseline = *first.get_or_insert(brightness);
            assert!(brightness > 0.0 && (brightness - baseline).abs() < 0.001);
        }
    }

    #[test]
    fn dawn_and_dusk_diverge_only_inside_the_atmosphere_at_twilight() {
        let sky = |day, space, pm| sky_palette(None, day, space, 0.0, pm);
        assert_ne!(sky(0.5, 0.0, false), sky(0.5, 0.0, true));
        assert_eq!(sky(1.0, 0.0, false), sky(1.0, 0.0, true));
        let (upper, haze) = sky(0.5, 0.0, true);
        let upper = upper.to_linear();
        let haze = haze.to_linear();
        assert!(haze.red > haze.blue && upper.blue > upper.red);
        let (_, storm) = sky_palette(None, 0.5, 0.0, 1.0, true);
        assert!(storm.to_linear().red < haze.red);
        let (morning, _) = sky(0.5, 1.0, false);
        let (evening, _) = sky(0.5, 1.0, true);
        assert!((morning.to_linear().red - evening.to_linear().red).abs() < 1e-6);
    }

    #[test]
    fn no_post_or_atmosphere_still_updates_fog_exposure_and_one_active_sun() {
        let mut time = Time::<()>::default();
        time.advance_by(std::time::Duration::from_millis(16));
        let mut app = App::new();
        app.insert_resource(time)
            .insert_resource(DayTime(0.0))
            .insert_resource(FlightMode::Planet)
            .init_resource::<crate::visual::VisualFrame>()
            .init_resource::<crate::visual::CelestialLighting>()
            .init_resource::<crate::planet_scale::PlanetVisualFrame>()
            .init_resource::<GlobalAmbientLight>()
            .init_resource::<LightingTuning>()
            .init_resource::<ClearColor>()
            .init_resource::<SpaceFactor>()
            .add_systems(Update, (daynight_system, sync_ground_atmosphere).chain());
        let camera = app
            .world_mut()
            .spawn((
                Camera3d::default(),
                DistanceFog::default(),
                Exposure { ev100: 13.0 },
            ))
            .id();
        let sun = app.world_mut().spawn((Sun, SunDisk::EARTH)).id();
        let moon = app.world_mut().spawn((GroundMoon, SunDisk::EARTH)).id();
        let orbital = app.world_mut().spawn(SunDisk::EARTH).id();
        app.insert_resource(State::new(crate::GameState::Loading));
        app.update();
        assert_eq!(app.world().resource::<DayTime>().0, 0.0);
        app.insert_resource(State::new(crate::GameState::Playing));
        let night_ev = app.world().get::<Exposure>(camera).unwrap().ev100;
        assert!((7.5..13.0).contains(&night_ev));
        let light = app.world().resource::<crate::visual::CelestialLighting>();
        assert_eq!(light.exposure_ev100, night_ev);
        assert_eq!(
            light.zenith,
            app.world().resource::<ClearColor>().0.to_linear()
        );
        assert_eq!(
            light.horizon,
            app.world()
                .get::<DistanceFog>(camera)
                .unwrap()
                .color
                .to_linear()
        );
        assert_eq!(light.environment_fill, 0.0);
        assert_eq!(
            *app.world().get::<Visibility>(moon).unwrap(),
            Visibility::Visible
        );
        assert_eq!(
            *app.world().get::<Visibility>(sun).unwrap(),
            Visibility::Hidden
        );
        assert_eq!(
            *app.world().get::<Visibility>(orbital).unwrap(),
            Visibility::Hidden
        );
        assert!(
            matches!(&app.world().get::<DistanceFog>(camera).unwrap().falloff,
            FogFalloff::Linear { start, end } if *start == 240.0 && *end == 3_840.0)
        );

        *app.world_mut().resource_mut::<FlightMode>() = FlightMode::Space;
        app.update();
        assert!(app.world().get::<Exposure>(camera).unwrap().ev100 > night_ev);
        assert_eq!(
            *app.world().get::<Visibility>(moon).unwrap(),
            Visibility::Hidden
        );
        assert_eq!(
            *app.world().get::<Visibility>(orbital).unwrap(),
            Visibility::Visible
        );
        assert!(
            matches!(&app.world().get::<DistanceFog>(camera).unwrap().falloff,
            FogFalloff::Linear { start, end } if *start > crate::space::CAM_FAR && end > start)
        );
        *app.world_mut().resource_mut::<FlightMode>() = FlightMode::Atmo;
        app.world_mut().resource_mut::<DayTime>().0 = 0.5;
        app.update();
        assert_eq!(
            *app.world().get::<Visibility>(sun).unwrap(),
            Visibility::Visible
        );
        assert_eq!(
            *app.world().get::<Visibility>(orbital).unwrap(),
            Visibility::Hidden
        );
        assert!(
            app.world()
                .resource::<crate::visual::CelestialLighting>()
                .ground_sun_visible
        );
    }

    #[test]
    fn lighting_probe_scales_isolate_one_source_at_a_time() {
        assert_eq!(probe_scales(LightingProbeMode::Full), (1.0, 1.0, 1.0));
        assert_eq!(probe_scales(LightingProbeMode::SunOnly), (1.0, 0.0, 0.0));
        assert_eq!(
            probe_scales(LightingProbeMode::AmbientOnly),
            (0.0, 1.0, 1.0)
        );
        let (sun, ambient, environment) = probe_scales(LightingProbeMode::Overcast);
        assert!(sun < 0.5 && ambient > 1.0 && environment == 1.0);
    }

    #[test]
    fn stars_follow_night_and_thin_atmosphere_without_showing_in_daylight() {
        assert_eq!(star_fade(0.0, 1.0), 0.0);
        assert_eq!(star_fade(0.0, 0.0), 1.0);
        assert!((0.0..1.0).contains(&star_fade(0.8, 0.5)));
        assert_eq!(star_fade(0.8, 0.9), 0.0);
    }

    #[test]
    fn ground_stars_sync_across_daylight_and_flight_transitions() {
        let mut app = App::new();
        let eye = Vec3::new(0.0, 900.0, 0.0);
        app.insert_resource(FlightMode::Planet)
            .insert_resource(DayTime(0.0))
            .insert_resource(SpaceFactor(0.0))
            .insert_resource(crate::visual::VisualFrame { eye, ..default() })
            .init_resource::<Assets<StandardMaterial>>()
            .add_systems(Update, space_sky_sync_system);
        let mat = app
            .world_mut()
            .resource_mut::<Assets<StandardMaterial>>()
            .add(StandardMaterial::default());
        let star = app
            .world_mut()
            .spawn((
                Star,
                Transform::IDENTITY,
                MeshMaterial3d(mat.clone()),
                Visibility::Hidden,
            ))
            .id();
        let unrelated = app.world_mut().spawn(Visibility::Visible).id();

        let cases = [
            (FlightMode::Planet, 0.0, 0.0, Visibility::Visible),
            (FlightMode::Planet, 0.5, 0.0, Visibility::Hidden),
            (FlightMode::Atmo, 0.25, 0.8, Visibility::Visible),
            (FlightMode::Atmo, 0.25, 0.0, Visibility::Hidden),
            (FlightMode::Space, 0.0, 1.0, Visibility::Hidden),
            (FlightMode::Warping, 0.0, 1.0, Visibility::Hidden),
            (FlightMode::Station, 0.0, 1.0, Visibility::Hidden),
            (FlightMode::Seated, 0.0, 0.0, Visibility::Visible),
        ];
        for (mode, day, space, expected) in cases {
            *app.world_mut().resource_mut::<FlightMode>() = mode;
            app.world_mut().resource_mut::<DayTime>().0 = day;
            app.world_mut().resource_mut::<SpaceFactor>().0 = space;
            app.update();
            if expected == Visibility::Visible {
                assert_eq!(app.world().get::<Transform>(star).unwrap().translation, eye);
                let materials = app.world().resource::<Assets<StandardMaterial>>();
                let alpha = materials.get(&mat).unwrap().base_color.alpha();
                assert!((alpha - star_fade(space, day_factor(day))).abs() < 1e-5);
            }
            assert_eq!(
                *app.world().get::<Visibility>(star).unwrap(),
                expected,
                "mode={mode:?}, day={day}, space={space}",
            );
            assert_eq!(
                *app.world().get::<Visibility>(unrelated).unwrap(),
                Visibility::Visible,
            );
        }
        // The orbital sky is already fully visible at reentry height.
        *app.world_mut().resource_mut::<FlightMode>() = FlightMode::Atmo;
        app.world_mut().resource_mut::<DayTime>().0 = 0.;
        app.world_mut()
            .resource_mut::<crate::visual::VisualFrame>()
            .eye
            .y = PLANET_SCALE.reentry_altitude;
        app.update();
        assert_eq!(
            *app.world().get::<Visibility>(star).unwrap(),
            Visibility::Hidden
        );
        // At the same global dawn, a western location still sees stars.
        *app.world_mut().resource_mut::<FlightMode>() = FlightMode::Atmo;
        app.world_mut().resource_mut::<DayTime>().0 = 0.25;
        app.world_mut()
            .resource_mut::<crate::visual::VisualFrame>()
            .eye = Vec3::new(6000.0, 900.0, 500.0);
        app.update();
        assert_eq!(
            *app.world().get::<Visibility>(star).unwrap(),
            Visibility::Visible
        );
    }
}
