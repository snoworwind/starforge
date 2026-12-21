//! Planet climate visuals: a depth-aware spherical cloud-shell raymarch,
//! biome weather particles, and procedural cloud shells visible from space.

mod cellular;
mod diag;

#[allow(unused_imports)]
pub use diag::{
    CLOUD_DIAGNOSTICS_SCHEMA_VERSION, CloudDebug, CloudDebugMode, CloudDiagnostics, DensityStats,
    FACE_CULL_MARGIN, ShellIntervals, ShellRegion, ShellSegment, composite_premultiplied,
    density_remap, density_threshold, ray_sphere, shell_intervals, truncate_to_scene,
};

use bevy::asset::RenderAssetUsages;
use bevy::camera::visibility::NoFrustumCulling;
use bevy::ecs::system::SystemParam;
use bevy::image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor};
use bevy::light::NotShadowCaster;
use bevy::mesh::MeshVertexBufferLayoutRef;
use bevy::pbr::{Material, MaterialPipeline, MaterialPipelineKey, MaterialPlugin, MeshPipelineKey};
use bevy::prelude::*;
use bevy::render::render_resource::{
    AsBindGroup, CompareFunction, Extent3d, RenderPipelineDescriptor, ShaderType,
    SpecializedMeshPipelineError, TextureDimension, TextureFormat,
};
use bevy::shader::ShaderRef;
use bevy::tasks::{AsyncComputeTaskPool, Task, futures::check_ready};

use crate::save::Settings;
use crate::space::{FlightMode, SpaceScene};
use crate::visual::{
    CelestialLighting, ResolvedQuality, VisualFrame, VisualLifecycle, VisualOwner, VisualRevision,
    VisualTaskTicket, WorldEpoch,
};
use crate::world::World;

const CLOUD_BOTTOM: f32 = crate::planet_scale::PLANET_SCALE.cloud_bottom;
const CLOUD_TOP: f32 = crate::planet_scale::PLANET_SCALE.cloud_top;
const CLOUD_WIDTH: f32 = 12_288.0;

/// Resolution of the periodic 3D cloud density texture. Horizontal coordinates
/// are mapped from canonical tangent-space distance around the spherical shell;
/// the vertical coordinate spans the shell thickness.
const DENSITY_W: u32 = 192;
const DENSITY_H: u32 = 32;
const DENSITY_D: u32 = 192;

/// World-space speed, independent of the texture period. The old 0.0042 UV/s
/// became ~69 m/s when the texture width was expanded to 16 km.
const WIND_METERS_PER_SEC: Vec2 = Vec2::new(9.0, 1.35);

/// Runtime controls exposed by the in-game cloud tuning panel. The legacy
/// half-resolution render target is gone (native volumetric fog renders at
/// full resolution), but the settings fields are kept for save compatibility.
#[derive(Resource, Clone, Copy, Debug)]
pub struct CloudTuning {
    pub coverage: f32,
    pub density: f32,
    pub raymarch_steps: u32,
    pub render_resolution: UVec2,
}

impl Default for CloudTuning {
    fn default() -> Self {
        Self {
            coverage: 0.61,
            density: 0.09,
            raymarch_steps: 24,
            render_resolution: UVec2::new(1536, 864),
        }
    }
}

impl CloudTuning {
    pub fn from_settings(settings: &Settings) -> Self {
        let mut tuning = Self {
            coverage: settings.cloud_coverage,
            density: settings.cloud_density,
            raymarch_steps: settings.cloud_raymarch_steps,
            render_resolution: UVec2::new(
                settings.cloud_render_width,
                settings.cloud_render_height,
            ),
        };
        tuning.sanitize();
        tuning
    }

    pub fn save_to_settings(self, settings: &mut Settings) {
        settings.cloud_coverage = self.coverage;
        settings.cloud_density = self.density;
        settings.cloud_raymarch_steps = self.raymarch_steps;
        settings.cloud_render_width = self.render_resolution.x;
        settings.cloud_render_height = self.render_resolution.y;
    }

    pub fn sanitize(&mut self) {
        // A05: the runtime panel and the settings file share one registry, so
        // a slider can never accept a value the loader would reject.
        crate::visual::sanitize_cloud_tuning(self, None);
    }
}

#[derive(ShaderType, Clone, Copy, Debug, Default)]
pub struct CloudShellUniform {
    /// xyz = visual planet center, w = terrain radius.
    pub center_radius: Vec4,
    /// x/y = cloud bottom/top radius, z = texture world period, w = elapsed time.
    pub shell: Vec4,
    /// xyz = direction toward sun, w = incident illuminance in lux.
    pub sun: Vec4,
    /// rgb = sun color, w = ambient intensity.
    pub sun_color: Vec4,
    /// rgb = ambient sky color, w = extinction coefficient.
    pub ambient: Vec4,
    /// x = coverage multiplier, y = density multiplier, z = march steps, w = HG g.
    pub quality: Vec4,
    /// xy = periodic wind offset.
    pub wind: Vec4,
    /// x = E01 debug view (0 = shipping path), y = debug scale, zw reserved.
    pub debug: Vec4,
}

#[derive(Asset, TypePath, AsBindGroup, Debug, Clone)]
pub struct CloudShellMaterial {
    #[uniform(0)]
    pub params: CloudShellUniform,
    #[texture(1, dimension = "3d")]
    #[sampler(2)]
    pub density: Handle<Image>,
}

impl Material for CloudShellMaterial {
    fn vertex_shader() -> ShaderRef {
        "shaders/cloud_shell.wgsl".into()
    }

    fn fragment_shader() -> ShaderRef {
        "shaders/cloud_shell.wgsl".into()
    }

    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Premultiplied
    }

    fn depth_bias(&self) -> f32 {
        // Transparent sort uses the mesh center, which is below the camera
        // even when the visible cloud deck is overhead. Draw behind local FX.
        -20_000.0
    }

    fn enable_prepass() -> bool {
        false
    }

    fn enable_shadows() -> bool {
        false
    }

    fn specialize(
        _pipeline: &MaterialPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        _layout: &MeshVertexBufferLayoutRef,
        key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        descriptor.primitive.cull_mode = None;
        // Opaque geometry can be *inside* the volume. Compare against the
        // prepass along the ray instead of rejecting the distant proxy sphere.
        // Without depth prepass retain the conservative hardware depth test.
        if key.mesh_key.contains(MeshPipelineKey::DEPTH_PREPASS)
            && let Some(depth) = &mut descriptor.depth_stencil
        {
            depth.depth_compare = Some(CompareFunction::Always);
            depth.depth_write_enabled = Some(false);
        }
        Ok(())
    }
}

/// Local spherical cloud field.
#[derive(Component)]
pub struct CloudVolume;

#[derive(Component)]
pub struct WeatherParticle {
    speed: f32,
    index: u32,
    generation: u32,
    floor: f32,
}

#[derive(Component)]
pub struct SpaceCloud {
    planet: Entity,
    layer: u8,
    speed: f32,
}

struct DensityJob {
    ticket: VisualTaskTicket,
    task: Task<(Image, DensityStats)>,
}

#[derive(Resource, Default)]
pub struct ClimateRuntime {
    job: Option<DensityJob>,
    revision: u64,
    fade: f32,
    fingerprint: Option<(u64, u32, &'static str, bool)>,
    elapsed: f32,
    wind: Vec2,
    cloud_active: bool,
    density: Option<Handle<Image>>,
    material: Option<Handle<CloudShellMaterial>>,
    volume: Option<Entity>,
    density_stats: DensityStats,
}

impl ClimateRuntime {
    pub(crate) fn active_clouds(&self) -> Option<&Handle<CloudShellMaterial>> {
        self.material.as_ref().filter(|_| self.cloud_active)
    }

    pub(crate) fn lifecycle_owned_handles(&self) -> usize {
        usize::from(self.density.is_some()) + usize::from(self.material.is_some())
    }

    pub(crate) fn pending_jobs(&self) -> usize {
        usize::from(self.job.is_some())
    }

    /// Never hold up precipitation, physics or input for the million-voxel
    /// bake. The worker owns only its seed and biome. Assets stay on the main
    /// thread and are created only after validating the result.
    fn poll_density(
        &mut self,
        lifecycle: &mut VisualLifecycle,
        epoch: WorldEpoch,
        seed: u32,
        biome: &'static str,
    ) -> Option<(Image, DensityStats)> {
        let revision = VisualRevision(self.revision);
        if self.job.is_none() {
            let ticket = lifecycle
                .tasks_mut()
                .issue(VisualOwner::Planet, epoch, revision)?;
            let task = AsyncComputeTaskPool::get()
                .spawn(async move { make_cloud_density_texture(seed, biome) });
            self.job = Some(DensityJob { ticket, task });
        }
        let result = check_ready(&mut self.job.as_mut()?.task)?;
        let job = self.job.take()?;
        lifecycle
            .tasks_mut()
            .submit_result(job.ticket, epoch, revision)
            .ok()?;
        Some(result)
    }

    fn release_after_world(
        &mut self,
        lifecycle: &mut VisualLifecycle,
        images: &mut Assets<Image>,
        materials: &mut Assets<CloudShellMaterial>,
    ) {
        if let Some(job) = self.job.take() {
            lifecycle.tasks_mut().cancel(job.ticket);
        }
        self.revision = self.revision.wrapping_add(1);
        self.fade = 0.0;
        if let Some(handle) = self.density.take() {
            images.remove(&handle);
        }
        if let Some(handle) = self.material.take() {
            materials.remove(&handle);
        }
        self.fingerprint = None;
        self.elapsed = 0.0;
        self.wind = Vec2::ZERO;
        self.cloud_active = false;
        self.volume = None;
        self.density_stats = DensityStats::default();
    }
}

fn cleanup_climate_runtime(
    mut runtime: ResMut<ClimateRuntime>,
    mut lifecycle: ResMut<VisualLifecycle>,
    mut rain: ResMut<RainAudio>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<CloudShellMaterial>>,
) {
    // Flow cleanup despawns every InGame entity first. Drop resource-side
    // handles here so the asset stores can reclaim planet data while in menu.
    runtime.release_after_world(&mut lifecycle, &mut images, &mut materials);
    rain.entity = None;
}

fn invalidate_climate_after_epoch_change(
    epoch: Res<crate::visual::WorldEpoch>,
    mut runtime: ResMut<ClimateRuntime>,
    mut lifecycle: ResMut<VisualLifecycle>,
    mut rain: ResMut<RainAudio>,
    mut commands: Commands,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<CloudShellMaterial>>,
    stale_entities: Query<Entity, Or<(With<CloudVolume>, With<WeatherParticle>)>>,
) {
    let stale = runtime
        .fingerprint
        .is_some_and(|fingerprint| fingerprint.0 != epoch.0);
    if !stale {
        return;
    }
    // Planet switching happens after the regular climate system. Remove the
    // old shell/precipitation in that same frame instead of showing one frame
    // from the previous planet and waiting for next frame's fingerprint pass.
    for entity in &stale_entities {
        commands.entity(entity).despawn();
    }
    if let Some(entity) = rain.entity.take() {
        commands.entity(entity).despawn();
    }
    runtime.release_after_world(&mut lifecycle, &mut images, &mut materials);
}

/// Background rain loop owned by the current in-game climate.
#[derive(Resource, Default)]
pub struct RainAudio {
    pub entity: Option<Entity>,
}

/// Play the exterior rain bed while weather is visible on the ground.
/// It is deliberately non-spatial so it follows the player as ambience.
pub fn rain_audio_system(
    quality: Res<ResolvedQuality>,
    mode: Res<FlightMode>,
    world: Option<Res<World>>,
    storm: Res<crate::storms::StormState>,
    mut rain: ResMut<RainAudio>,
    mut commands: Commands,
    sfx: Res<crate::audio::Sfx>,
) {
    let raining = world.as_deref().is_some_and(|world| {
        quality.weather.effective
            && matches!(*mode, FlightMode::Planet | FlightMode::Seated)
            && precipitation_active(world.biome().key, storm.kind)
            && matches!(
                world.biome().key,
                "lush" | "ocean" | "murk" | "fungal" | "amber"
            )
    });
    if raining && rain.entity.is_none() {
        rain.entity = Some(crate::audio::play_loop(
            &mut commands,
            sfx.rain.clone(),
            0.18,
        ));
    } else if !raining && let Some(entity) = rain.entity.take() {
        commands.entity(entity).despawn();
    }
}

#[derive(Clone, Copy)]
struct WeatherDef {
    color: Color,
    speed: f32,
    count: u32,
    size: Vec3,
}

fn weather_def(key: &str) -> WeatherDef {
    let (rgb, speed, count, size) = match key {
        "ocean" => ((0.56, 0.77, 0.91), 20.0, 300, (0.035, 0.36, 0.035)),
        "murk" => ((0.60, 0.85, 0.69), 14.0, 240, (0.055, 0.16, 0.055)),
        "fungal" => ((0.85, 0.72, 0.94), 12.0, 220, (0.06, 0.14, 0.06)),
        "frozen" => ((0.94, 0.97, 0.98), 5.0, 240, (0.09, 0.09, 0.09)),
        "crystal" => ((0.85, 0.96, 0.98), 5.0, 220, (0.09, 0.09, 0.09)),
        "ashen" => ((0.54, 0.54, 0.54), 7.0, 200, (0.07, 0.08, 0.07)),
        "volcanic" => ((1.0, 0.54, 0.23), 6.0, 160, (0.09, 0.11, 0.09)),
        "desert" => ((0.91, 0.82, 0.63), 9.0, 140, (0.06, 0.08, 0.06)),
        "amber" => ((0.94, 0.78, 0.38), 8.0, 130, (0.06, 0.08, 0.06)),
        "ferrous" => ((0.66, 0.60, 0.88), 16.0, 150, (0.045, 0.28, 0.045)),
        "alien" => ((0.69, 0.44, 0.88), 10.0, 200, (0.07, 0.10, 0.07)),
        "salt" => ((0.96, 0.98, 0.99), 6.0, 160, (0.06, 0.06, 0.06)),
        "obsidian" => ((1.0, 0.42, 0.23), 7.0, 130, (0.08, 0.12, 0.08)),
        "redmoss" => ((0.85, 0.47, 0.41), 10.0, 150, (0.06, 0.08, 0.06)),
        "hive" => ((0.91, 0.72, 0.38), 8.0, 170, (0.06, 0.08, 0.06)),
        _ => ((0.72, 0.86, 0.95), 16.0, 220, (0.035, 0.32, 0.035)),
    };
    WeatherDef {
        color: Color::srgba(rgb.0, rgb.1, rgb.2, 0.62),
        speed,
        count,
        size: Vec3::new(size.0, size.1, size.2),
    }
}

/// Climate particles follow a visible weather event. The setting only
/// controls whether the effect may render; it does not itself mean rain.
fn precipitation_active(biome: &str, storm: crate::storms::StormKind) -> bool {
    use crate::storms::StormKind;
    match biome {
        "desert" | "salt" => storm == StormKind::Sandstorm,
        "frozen" | "crystal" => storm == StormKind::Aurora,
        "alien" | "redmoss" | "hive" => storm == StormKind::MeteorShower,
        _ => storm == StormKind::Lightning,
    }
}

/// Fade the same weather signal into ground illumination and cloud coverage.
/// The sandstorm system owns its own fog, and aurora/meteors need clear sky.
pub(crate) fn storm_cover(storm: Option<&crate::storms::StormState>, altitude: f32) -> f32 {
    let Some(storm) = storm.filter(|s| s.kind == crate::storms::StormKind::Lightning) else {
        return 0.0;
    };
    storm.intensity.clamp(0.0, 1.0)
        * smoothstep(0.0, 4.0, storm.remaining)
        * (1.0 - smoothstep(CLOUD_BOTTOM, CLOUD_TOP, altitude))
}

const WEATHER_RADIUS: f32 = 28.0;

fn particle_position(
    world: &World,
    player: Vec3,
    index: u32,
    generation: u32,
    initial: bool,
) -> (Vec3, f32) {
    let mut rng = crate::rng::Rng::new(
        world.seed ^ index.wrapping_mul(0x9E37_79B9) ^ generation.wrapping_mul(0x85EB_CA6B),
    );
    let x = player.x + (rng.next() - 0.5) * WEATHER_RADIUS * 2.0;
    let z = player.z + (rng.next() - 0.5) * WEATHER_RADIUS * 2.0;
    // Drops fall in a fixed column. Sample once per lifetime instead of
    // evaluating terrain noise every frame; loaded roofs and water count too.
    let floor = (world.top_at(x.floor() as i32, z.floor() as i32) as f32 + 1.0).max(player.y - 8.0);
    let height = if initial {
        rng.next() * 24.0
    } else {
        18.0 + rng.next() * 9.0
    };
    (Vec3::new(x, floor + height, z), floor)
}

#[derive(SystemParam)]
pub struct ClimateAssets<'w> {
    lifecycle: ResMut<'w, VisualLifecycle>,
    qa: Option<Res<'w, crate::visual_qa::VisualQaConfig>>,
    meshes: ResMut<'w, Assets<Mesh>>,
    images: ResMut<'w, Assets<Image>>,
    standard_materials: ResMut<'w, Assets<StandardMaterial>>,
    cloud_materials: ResMut<'w, Assets<CloudShellMaterial>>,
}

/// One uniform path for spawn, re-entry and ongoing tuning.
fn cloud_uniform(
    frame: &VisualFrame,
    light: &CelestialLighting,
    clear: Color,
    tuning: &CloudTuning,
    debug: CloudDebugMode,
    runtime: &ClimateRuntime,
    overcast: f32,
) -> CloudShellUniform {
    let sky = clear.to_linear();
    let color = light.sun_color;
    let coverage = tuning.coverage.clamp(0.0, 1.0);
    let density =
        tuning.density.clamp(0.0, 1.0) * (1.0 - crate::planet_scale::space_fade(frame.eye.y));
    // The shader integrates incident light in lux and applies view.exposure
    // once, as Bevy's atmosphere does. Sky tint is already in linear space.
    let sunlight = light.cloud_energy() * 120_000.0;
    // Preserve the ambient artist multiplier independent of the physical
    // brightness required by the terrain camera or the fallback renderer.
    let reference = crate::daynight::ambient_reference_lux(
        light.daylight,
        crate::planet_scale::space_fade(frame.eye.y),
        light.environment_fill > 0.0,
    );
    let fill = (light.ambient_brightness / reference).clamp(0.0, 2.0);
    let sky_light = Vec3::new(sky.red, sky.green, sky.blue) * (0.11 * sunlight + 850.0)
        + Vec3::new(0.45, 0.60, 1.0) * 5.0;
    CloudShellUniform {
        center_radius: frame.planet.center.extend(frame.planet.radius),
        shell: Vec4::new(
            frame.planet.radius + CLOUD_BOTTOM,
            frame.planet.radius + CLOUD_TOP,
            CLOUD_WIDTH,
            runtime.elapsed,
        ),
        sun: light.to_sun_direction.extend(sunlight),
        sun_color: Vec4::new(color.red, color.green, color.blue, fill),
        ambient: sky_light.extend(0.069),
        quality: Vec4::new(
            coverage + (1.0 - coverage) * coverage * overcast,
            density,
            tuning.raymarch_steps.clamp(4, 64) as f32,
            0.68,
        ),
        wind: Vec4::new(runtime.wind.x, runtime.wind.y, 0.0, 0.0),
        debug: Vec4::new(debug.shader_mode() as f32, 1.0, 0.0, 0.0),
    }
}

fn local_clouds_visible(
    enabled: bool,
    mode: FlightMode,
    density: f32,
    altitude: f32,
    debug: CloudDebugMode,
) -> bool {
    enabled
        && mode.ground_scene()
        && (debug != CloudDebugMode::Off
            || (density > 0.0 && crate::planet_scale::space_fade(altitude) < 1.0))
}

/// A02 consumer: the cloud shell reads the shared camera/planet snapshot and
/// the celestial-light snapshot instead of querying the sun and player again.
/// This removes the old `direction_to_sun` recomputation that could disagree
/// with the actual directional light (R043).
#[allow(clippy::too_many_arguments)]
pub fn climate_system(
    time: Res<Time>,
    quality: Res<ResolvedQuality>,
    mode: Res<FlightMode>,
    tuning: Res<CloudTuning>,
    debug: Res<CloudDebug>,
    world: Res<World>,
    storm: Res<crate::storms::StormState>,
    epoch: Res<crate::visual::WorldEpoch>,
    frame: Res<VisualFrame>,
    light: Res<CelestialLighting>,
    clear: Res<ClearColor>,
    mut runtime: ResMut<ClimateRuntime>,
    mut commands: Commands,
    mut assets: ClimateAssets,
    volume_clouds: Query<Entity, With<CloudVolume>>,
    mut particles: Query<(Entity, &mut WeatherParticle, &mut Transform)>,
) {
    let show_weather = quality.weather.effective
        && matches!(*mode, FlightMode::Planet | FlightMode::Seated)
        && precipitation_active(world.biome().key, storm.kind);
    // Only cloud capability affects the expensive density field. Toggling
    // precipitation must not rebuild a million voxels or reset the wind.
    let fingerprint = (
        epoch.0,
        world.seed,
        world.biome().key,
        quality.clouds.effective,
    );
    let reset = runtime.fingerprint != Some(fingerprint);
    if reset {
        for (entity, _, _) in &particles {
            commands.entity(entity).despawn();
        }
        for entity in &volume_clouds {
            commands.entity(entity).despawn();
        }
        runtime.release_after_world(
            &mut assets.lifecycle,
            &mut assets.images,
            &mut assets.cloud_materials,
        );
        runtime.fingerprint = Some(fingerprint);
    }

    let dt = time.delta_secs();
    runtime.elapsed += dt;
    let overcast = storm_cover(quality.weather.effective.then_some(&*storm), frame.eye.y);
    let drift = runtime.wind + WIND_METERS_PER_SEC * (dt * (1.0 + overcast) / CLOUD_WIDTH);
    runtime.wind = drift - drift.floor();
    let show_clouds = local_clouds_visible(
        quality.clouds.effective,
        *mode,
        tuning.density,
        frame.eye.y,
        debug.mode,
    );
    runtime.cloud_active = show_clouds;
    if show_clouds {
        let mut params = cloud_uniform(
            &frame, &light, clear.0, &tuning, debug.mode, &runtime, overcast,
        );
        // Fixed-frame diagnostic captures need deterministic first-frame
        // density. Interactive world loads fade the finished field in.
        let capture = assets.qa.is_some();
        if runtime.material.is_some() {
            runtime.fade = (runtime.fade + dt * 2.0).min(1.0);
        }
        if !capture && debug.mode == CloudDebugMode::Off {
            params.quality.y *= smoothstep(0.0, 1.0, runtime.fade);
        }
        if let Some(handle) = &runtime.material {
            if let Some(mut material) = assets.cloud_materials.get_mut(handle) {
                material.params = params;
            }
        } else if let Some((image, stats)) = if capture {
            Some(make_cloud_density_texture(world.seed, world.biome().key))
        } else {
            runtime.poll_density(&mut assets.lifecycle, *epoch, world.seed, world.biome().key)
        } {
            let density = assets.images.add(image);
            let material = assets.cloud_materials.add(CloudShellMaterial {
                params,
                density: density.clone(),
            });
            runtime.volume = Some(spawn_cloud_volume(
                &mut commands,
                &mut assets.meshes,
                &material,
                &frame,
            ));
            runtime.material = Some(material);
            runtime.density = Some(density);
            runtime.density_stats = stats;
        }
    }
    // No pool, visibility writes or terrain lookups during clear weather.
    if !show_weather {
        if !reset {
            for (entity, _, _) in &particles {
                commands.entity(entity).despawn();
            }
        }
        return;
    }
    if reset || particles.is_empty() {
        let def = weather_def(world.biome().key);
        let mesh = assets
            .meshes
            .add(Cuboid::new(def.size.x, def.size.y, def.size.z));
        let material = assets.standard_materials.add(StandardMaterial {
            base_color: def.color,
            unlit: true,
            alpha_mode: AlphaMode::Blend,
            ..default()
        });
        for index in 0..def.count {
            let (position, floor) = particle_position(&world, frame.eye, index, 0, true);
            let speed = def.speed * (0.85 + 0.3 * hash01(index as i32, 0, 0, world.seed, 1));
            commands.spawn((
                Mesh3d(mesh.clone()),
                MeshMaterial3d(material.clone()),
                Transform::from_translation(position),
                WeatherParticle {
                    speed,
                    index,
                    generation: 0,
                    floor,
                },
                NotShadowCaster,
                crate::InGame,
            ));
        }
        return;
    }
    for (_, mut particle, mut transform) in &mut particles {
        transform.translation.y -= particle.speed * dt;
        let moved = (transform.translation.xz() - frame.eye.xz())
            .abs()
            .max_element()
            > WEATHER_RADIUS + 4.0;
        if moved || transform.translation.y < particle.floor {
            particle.generation = particle.generation.wrapping_add(1);
            let (position, floor) = particle_position(
                &world,
                frame.eye,
                particle.index,
                particle.generation,
                moved,
            );
            transform.translation = position;
            particle.floor = floor;
        }
    }
}

/// E01: publish the settings truth check and the center-ray interval model
/// every frame. Values are read back from the live material uniform, so the
/// report cannot claim a request that the shader is not using (R061/R117).
pub fn collect_cloud_diagnostics(
    frame: Res<VisualFrame>,
    runtime: Res<ClimateRuntime>,
    tuning: Res<CloudTuning>,
    debug: Res<CloudDebug>,
    world: Option<Res<World>>,
    materials: Res<Assets<CloudShellMaterial>>,
    mut diagnostics: ResMut<CloudDiagnostics>,
) {
    let shell_inner = crate::planet_scale::PLANET_SCALE.cloud_bottom;
    let shell_outer = crate::planet_scale::PLANET_SCALE.cloud_top;
    let inner_radius = frame.planet.radius + shell_inner;
    let outer_radius = frame.planet.radius + shell_outer;
    let center_ray = diag::visible_intervals(
        frame.eye,
        frame.forward,
        frame.planet.center,
        frame.planet.radius,
        inner_radius,
        outer_radius,
        None,
    );
    let effective = runtime
        .material
        .as_ref()
        .filter(|_| runtime.cloud_active)
        .and_then(|handle| materials.get(handle))
        .map(|material| {
            (
                material.params.quality.x,
                material.params.quality.y,
                material.params.quality.z as u32,
            )
        });
    let (coverage_effective, density_effective, steps_effective) = effective.unwrap_or_default();

    diagnostics.cloud_active = effective.is_some();
    let biome = world.as_deref().map_or("", |world| world.biome().key);
    if diagnostics.biome != biome {
        biome.clone_into(&mut diagnostics.biome);
    }
    diagnostics.world_seed = world.as_deref().map(|world| world.seed).unwrap_or(0);
    diagnostics.coverage_requested = tuning.coverage;
    diagnostics.density_requested = tuning.density;
    diagnostics.steps_requested = tuning.raymarch_steps;
    diagnostics.coverage_effective = coverage_effective;
    diagnostics.density_effective = density_effective;
    diagnostics.steps_effective = steps_effective;
    diagnostics.legacy_render_resolution = [tuning.render_resolution.x, tuning.render_resolution.y];
    diagnostics.effective_render_resolution = [frame.viewport.x, frame.viewport.y];
    diagnostics.render_resolution_inert = true;
    diagnostics.shell_inner_altitude = shell_inner;
    diagnostics.shell_outer_altitude = shell_outer;
    diagnostics.center_ray = center_ray;
    diagnostics.density_stats = runtime.density_stats;
    if diagnostics.debug_mode != debug.mode.key() {
        debug.mode.key().clone_into(&mut diagnostics.debug_mode);
    }
    if diagnostics.notes.is_empty() {
        diagnostics.notes = vec![
            "density stats are computed once, when the 3D texture is built".to_string(),
            "near and far share one budget; the CPU ray includes planet occlusion but not GPU scene depth".to_string(),
            "cloud_render_width/height are legacy save fields and do not resize any render target (R061)".to_string(),
        ];
    }
}

fn spawn_cloud_volume(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    material: &Handle<CloudShellMaterial>,
    frame: &VisualFrame,
) -> Entity {
    commands
        .spawn((
            Mesh3d(
                meshes.add(
                    // Keep the inscribed facets outside the analytic shell;
                    // ico(5) lost ~100 m at this radius on high-altitude views.
                    Sphere::new(frame.planet.radius + CLOUD_TOP + FACE_CULL_MARGIN)
                        .mesh()
                        .ico(24)
                        .expect("cloud shell sphere"),
                ),
            ),
            MeshMaterial3d(material.clone()),
            Transform::from_translation(frame.planet.center),
            Visibility::Visible,
            NoFrustumCulling,
            CloudVolume,
            crate::InGame,
        ))
        .id()
}

fn sync_cloud_visual_frame(
    mode: Res<FlightMode>,
    frame: Res<crate::planet_scale::PlanetVisualFrame>,
    runtime: Res<ClimateRuntime>,
    mut materials: ResMut<Assets<CloudShellMaterial>>,
    mut clouds: Query<(&mut Transform, &mut Visibility), With<CloudVolume>>,
) {
    let Some(volume) = runtime.volume else {
        return;
    };
    let Ok((mut transform, mut visibility)) = clouds.get_mut(volume) else {
        return;
    };
    // Flight mode can change after CommonWeather. Never submit a local
    // shell in orbital coordinates, even on the hand-off frame.
    let show = runtime.cloud_active && mode.ground_scene();
    let wanted = if show {
        Visibility::Visible
    } else {
        Visibility::Hidden
    };
    if *visibility != wanted {
        *visibility = wanted;
    }
    if !show {
        return;
    }
    if transform.translation != frame.center {
        transform.translation = frame.center;
    }
    if let Some(mut material) = runtime
        .material
        .as_ref()
        .and_then(|handle| materials.get_mut(handle))
    {
        material.params.center_radius = frame.center.extend(frame.radius);
        material.params.shell.x = frame.radius + CLOUD_BOTTOM;
        material.params.shell.y = frame.radius + CLOUD_TOP;
    }
}

fn repeat_sampler() -> ImageSampler {
    let mut descriptor = ImageSamplerDescriptor::linear();
    descriptor.address_mode_u = ImageAddressMode::Repeat;
    descriptor.address_mode_v = ImageAddressMode::ClampToEdge;
    descriptor.address_mode_w = ImageAddressMode::Repeat;
    descriptor.mag_filter = ImageFilterMode::Linear;
    ImageSampler::Descriptor(descriptor)
}

// Warp an elongated weather front with two toroidally repeating fields.
// All frequencies are integral so advection crosses the texture seam smoothly.
fn bank_profile(p: Vec2, seed: u32, threshold: f32) -> (f32, f32) {
    let bank = worley_fbm2_periodic(p * 6.0, 6.0, seed ^ 0xb4a9);
    let curl = worley_fbm2_periodic(p * 11.0, 11.0, seed ^ 0x7273);
    let q = (Vec2::new(p.x, p.y * 2.0 - p.x) + Vec2::new(curl - 0.7, bank - 0.7) * 0.24)
        .rem_euclid(Vec2::ONE);
    let cell = worley_fbm2_periodic(q * 10.0, 10.0, seed ^ 0x51a7);
    let moisture = cell + 0.75 * (bank - 0.72) + 0.30 * (curl - 0.70);
    let cover = smoothstep(threshold + 0.015, threshold + 0.26, moisture);
    let top = 0.24 + 0.18 * cover + 0.21 * smoothstep(0.60, 0.91, curl);
    (cover, top)
}

/// Builds the 3D cloud density texture for a biome/seed.
///
/// The texture maps exactly once over the fog box, so every octave is
/// *toroidal*: cell indices wrap around the texture and the
/// Worley distance is measured on the circle, which keeps the box edges and
/// the wind scroll free of seams. Coverage comes from 2D Worley FBM in the
/// x/z plane (a few large weather systems), erosion from 3D Worley FBM, and a
/// vertical profile makes the deck soft at the bottom and top.
///
/// Returns the texture plus its statistics (E01): scanning the bytes here is
/// free compared to rescanning 1.2M voxels every frame for diagnostics.
fn make_cloud_density_texture(seed: u32, biome: &str) -> (Image, DensityStats) {
    let biome_seed = seed
        ^ biome.bytes().fold(0u32, |value, byte| {
            value.wrapping_mul(33).wrapping_add(byte as u32)
        });
    // 2D Worley peaks much higher than the orbital value noise. Using the
    // same threshold for both made desert and volcanic skies fully overcast.
    let threshold = deck_threshold(biome);
    let mut bytes = vec![0u8; (DENSITY_W * DENSITY_H * DENSITY_D) as usize];
    let erosion = cellular::CloudErosion::new(biome_seed ^ 0xC011);
    let mut columns = [(0.0, 0.0); DENSITY_W as usize];
    for z in 0..DENSITY_D {
        let pz = z as f32 / DENSITY_D as f32;
        // One coverage lookup per column, not one per voxel. Larger connected
        // groups drive silhouette; the 3D field only carves their edges.
        for x in 0..DENSITY_W {
            let p = Vec2::new(x as f32 / DENSITY_W as f32, pz);
            // Cluster small cells into banks and clearings. Both frequencies
            // wrap at the volume boundary and are baked once per world.
            let (cover, top) = bank_profile(p, biome_seed, threshold);
            columns[x as usize] = (cover, top);
        }
        for y in 0..DENSITY_H {
            let py = y as f32 / (DENSITY_H - 1) as f32;
            // vertical profile: soft bottom/top, densest mid band
            let bottom = smoothstep(0.09, 0.15, py);
            if bottom == 0.0 || py >= 0.96 {
                continue;
            }
            for x in 0..DENSITY_W {
                let px = x as f32 / DENSITY_W as f32;
                let (cover, top) = columns[x as usize];
                if cover == 0.0 || py >= top {
                    continue;
                }
                // A 360 m deck cannot resolve ninety cells vertically. Keep
                // erosion coherent between layers rather than aliasing noise.
                let profile = bottom * (1.0 - smoothstep(top - 0.15, top, py));
                let detail = erosion.sample(Vec3::new(px, py, pz));
                let detail = smoothstep(0.54, 0.83, detail);
                // Preserve a solid core while letting erosion break up the rim.
                let core = cover * profile;
                let density = core * (1.0 - (1.0 - detail) * (0.92 - 0.32 * core));
                let at = ((z * DENSITY_H + y) * DENSITY_W + x) as usize;
                bytes[at] = (density * 255.0) as u8;
            }
        }
    }
    let stats = DensityStats::from_bytes(&bytes);
    let mut image = Image::new(
        Extent3d {
            width: DENSITY_W,
            height: DENSITY_H,
            depth_or_array_layers: DENSITY_D,
        },
        TextureDimension::D3,
        bytes,
        TextureFormat::R8Unorm,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.sampler = repeat_sampler();
    (image, stats)
}

#[inline]
fn smoothstep(edge0: f32, edge1: f32, value: f32) -> f32 {
    let t = ((value - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn hash01(x: i32, y: i32, z: i32, seed: u32, channel: u32) -> f32 {
    let mut h = seed
        ^ (x as u32).wrapping_mul(0x9E37_79B9)
        ^ (y as u32).wrapping_mul(0x85EB_CA6B)
        ^ (z as u32).wrapping_mul(0xC2B2_AE35)
        ^ channel.wrapping_mul(0x27D4_EB2D);
    h ^= h >> 16;
    h = h.wrapping_mul(0x7FEB_352D);
    h ^= h >> 15;
    h = h.wrapping_mul(0x846C_A68B);
    h ^= h >> 16;
    h as f32 / u32::MAX as f32
}

/// Circular distance on a line of length `period` (toroidal wrap).
#[inline]
fn circular_dist(a: f32, b: f32, period: f32) -> f32 {
    let d = (a - b).abs();
    d.min(period - d)
}

fn worley2_periodic(p: Vec2, period: f32, seed: u32) -> f32 {
    let period_i = period as i32;
    let cell = p.floor();
    let mut distance = f32::MAX;
    for dy in -1..=1i32 {
        for dx in -1..=1i32 {
            let cx = (cell.x as i32 + dx).rem_euclid(period_i);
            let cy = (cell.y as i32 + dy).rem_euclid(period_i);
            let fx = cx as f32 + hash01(cx, cy, 0, seed, 0);
            let fy = cy as f32 + hash01(cx, cy, 0, seed, 1);
            let ddx = circular_dist(fx, p.x, period);
            let ddy = circular_dist(fy, p.y, period);
            distance = distance.min(ddx * ddx + ddy * ddy);
        }
    }
    1.0 - (distance.sqrt() / std::f32::consts::SQRT_2).clamp(0.0, 1.0)
}

fn worley_fbm2_periodic(p: Vec2, base_period: f32, seed: u32) -> f32 {
    let mut frequency = 1.0;
    let mut amplitude = 0.58;
    let mut sum = 0.0;
    let mut norm = 0.0;
    for octave in 0..3 {
        sum += worley2_periodic(
            p * frequency,
            base_period * frequency,
            seed ^ (octave * 977),
        ) * amplitude;
        norm += amplitude;
        frequency *= 2.0;
        amplitude *= 0.5;
    }
    sum / norm
}

/// A higher threshold means fewer clouds. Dry air keeps a broad sunlit
/// sky, while swamps and cinder worlds have more connected cloud banks.
fn cloud_threshold(key: &str) -> f32 {
    match key {
        "desert" | "salt" => 0.62,
        "amber" | "crystal" => 0.57,
        "frozen" | "redmoss" => 0.51,
        "hive" | "obsidian" => 0.48,
        "alien" | "ferrous" => 0.45,
        "lush" => 0.42,
        "volcanic" | "fungal" => 0.39,
        "ocean" => 0.36,
        "ashen" | "murk" => 0.30,
        _ => 0.42,
    }
}

fn deck_threshold(key: &str) -> f32 {
    0.40 + 0.48 * cloud_threshold(key)
}

fn cloud_texture(images: &mut Assets<Image>, key: &str, seed: u32) -> Handle<Image> {
    let (width, height) = (256usize, 128usize);
    let noise = crate::rng::Noise2::new(seed);
    let threshold = cloud_threshold(key) + 0.045;
    let stormy = matches!(key, "ferrous" | "murk");
    let mut bytes = vec![0u8; width * height * 4];
    for y in 0..height {
        for x in 0..width {
            let seam = x as f32 / width as f32;
            let sample = |x: f32, y: f32| {
                let warp_x = noise.fbm2(x * 0.018 + 19.0, y * 0.024 - 7.0, 3, 2.0, 0.5) * 8.0;
                let warp_y = noise.fbm2(x * 0.021 - 11.0, y * 0.017 + 5.0, 3, 2.0, 0.5) * 6.0;
                noise.fbm2((x + warp_x) * 0.042, (y + warp_y) * 0.068, 5, 2.0, 0.5) * 0.5 + 0.5
            };
            let a = sample(x as f32, y as f32);
            // Stitch only the final quarter, with zero blend slope at both
            // ends. The other three quarters need a single warped FBM.
            let mut value = if seam <= 0.75 {
                a
            } else {
                let b = sample(x as f32 - width as f32, y as f32);
                a + (b - a) * smoothstep(0.75, 1.0, seam)
            };
            let v = y as f32 / height as f32;
            value *= 0.88 + (1.0 - (v * 2.0 - 1.0).abs()) * 0.12;
            if stormy {
                value += (seam * std::f32::consts::TAU * 3.0).sin() * 0.16;
            }
            // All longitudes meet at the poles. Suppress pinwheel streaks.
            let polar_fade = smoothstep(0.0, 0.09, v.min(1.0 - v));
            let opacity = polar_fade * smoothstep(threshold, threshold + 0.26, value);
            let offset = (y * width + x) * 4;
            bytes[offset..offset + 3].fill(255);
            bytes[offset + 3] = (opacity * 220.0) as u8;
        }
    }
    let mut image = Image::new(
        bevy::render::render_resource::Extent3d {
            width: width as u32,
            height: height as u32,
            depth_or_array_layers: 1,
        },
        bevy::render::render_resource::TextureDimension::D2,
        bytes,
        bevy::render::render_resource::TextureFormat::Rgba8UnormSrgb,
        bevy::asset::RenderAssetUsages::RENDER_WORLD,
    );
    image.sampler = repeat_sampler();
    images.add(image)
}

/// Clouds and the underlying map both need a duplicate vertex at U=0/1.
/// A spherical projection of a regular icosphere interpolates across the
/// entire texture on triangles that straddle the antimeridian.
fn orbital_cloud_mesh(radius: f32) -> Mesh {
    Sphere::new(radius).mesh().uv(96, 48)
}

/// Adds two translucent cloud shells to every space-scene planet and rotates
/// them at slightly different speeds so the globe reads as layered, living
/// clouds instead of a flat sticker. Low opacity lets the surface show through.
#[allow(clippy::too_many_arguments)]
pub fn space_cloud_system(
    time: Res<Time>,
    quality: Res<ResolvedQuality>,
    scene: Option<Res<SpaceScene>>,
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    existing: Query<(Entity, &SpaceCloud)>,
    mut clouds: Query<(&SpaceCloud, &mut Transform)>,
) {
    if !quality.clouds.effective {
        for (entity, _) in &existing {
            commands.entity(entity).despawn();
        }
        return;
    }
    let Some(scene) = scene else { return };
    for planet in &scene.planets {
        for layer in 0..2u8 {
            if existing
                .iter()
                .any(|(_, cloud)| cloud.planet == planet.entity && cloud.layer == layer)
            {
                continue;
            }
            // 双层云壳：内层较密、外层稀薄，不同转速形成视差
            let (radius_k, alpha, seed, speed) = if layer == 0 {
                (
                    1.013f32,
                    0.34f32,
                    90_210 + planet.def.id as u32 * 777,
                    0.010,
                )
            } else {
                (1.024, 0.17, 371_015 + planet.def.id as u32 * 913, -0.007)
            };
            let texture = cloud_texture(
                &mut images,
                planet.def.biome,
                (seed + planet.def.biome.len() as u32 * 131) ^ scene.galaxy_seed,
            );
            let material = materials.add(StandardMaterial {
                base_color_texture: Some(texture),
                // Single-sided, cool cloud tops. Back faces used to add
                // a second warm halo against the black beyond the limb.
                base_color: Color::srgba(0.48, 0.59, 0.72, alpha),
                alpha_mode: AlphaMode::Blend,
                reflectance: 0.08,
                perceptual_roughness: 1.0,
                fog_enabled: false,
                ..default()
            });
            let entity = commands
                .spawn((
                    Mesh3d(meshes.add(orbital_cloud_mesh(planet.def.radius * radius_k))),
                    MeshMaterial3d(material),
                    NotShadowCaster,
                    Transform::from_rotation(Quat::from_rotation_z(
                        planet.def.id as f32 * 1.7 + layer as f32 * 2.4,
                    )),
                    SpaceCloud {
                        planet: planet.entity,
                        layer,
                        speed,
                    },
                    crate::InGame,
                ))
                .id();
            commands.entity(planet.entity).add_child(entity);
        }
    }
    for (cloud, mut transform) in &mut clouds {
        // Parent planet maps local +Z onto world north.
        transform.rotate_z(cloud.speed * time.delta_secs());
    }
}

/// Weather/clouds plugin. Tuning is captured from settings in `main` and
/// passed in (no resource lookup during plugin build).
pub struct WeatherPlugin {
    pub cloud: CloudTuning,
}

impl Plugin for WeatherPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(MaterialPlugin::<CloudShellMaterial>::default())
            .insert_resource(self.cloud)
            .init_resource::<ClimateRuntime>()
            .init_resource::<RainAudio>()
            .init_resource::<CloudDebug>()
            .init_resource::<CloudDiagnostics>()
            .add_systems(
                Update,
                (climate_system, rain_audio_system, collect_cloud_diagnostics)
                    .chain()
                    .after(crate::storms::storm_director_system)
                    .in_set(crate::schedule::GameSet::CommonWeather)
                    .run_if(in_state(crate::schedule::GameState::Playing)),
            )
            .add_systems(
                Update,
                // 与 JS 原版一致：云壳独立于地面天气链，逐一注册
                space_cloud_system
                    .after(crate::schedule::GameSet::LateSpaceScene)
                    .run_if(in_state(crate::schedule::GameState::Playing)),
            )
            .add_systems(
                Update,
                invalidate_climate_after_epoch_change
                    .after(crate::schedule::GameSet::LateSwitchFlow)
                    .run_if(in_state(crate::schedule::GameState::Playing)),
            )
            .add_systems(
                PostUpdate,
                sync_cloud_visual_frame
                    .after(crate::planet_scale::update_visual_frame)
                    .before(bevy::transform::TransformSystems::Propagate),
            )
            .add_systems(
                OnExit(crate::schedule::GameState::Playing),
                cleanup_climate_runtime,
            );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_orbital_cloud_triangle_crosses_the_texture_seam() {
        use bevy::mesh::VertexAttributeValues;
        let mesh = orbital_cloud_mesh(150.);
        let Some(VertexAttributeValues::Float32x2(uv)) = mesh.attribute(Mesh::ATTRIBUTE_UV_0)
        else {
            panic!("missing UVs")
        };
        let indices: Vec<_> = mesh.indices().unwrap().iter().collect();
        for tri in indices.as_chunks::<3>().0 {
            for i in 0..3 {
                let a = uv[tri[i]][0];
                let b = uv[tri[(i + 1) % 3]][0];
                assert!((a - b).abs() < 0.011);
            }
        }
    }

    #[test]
    fn cloud_visibility_respects_downgrade_altitude_and_debug_views() {
        let ceiling = crate::planet_scale::PLANET_SCALE.sky_space_fade_end;
        for mode in [
            FlightMode::Planet,
            FlightMode::Seated,
            FlightMode::Atmo,
            FlightMode::AtmoLand,
        ] {
            assert!(local_clouds_visible(
                true,
                mode,
                0.1,
                CLOUD_TOP,
                CloudDebugMode::Off
            ));
            assert!(!local_clouds_visible(
                true,
                mode,
                0.1,
                ceiling,
                CloudDebugMode::Off
            ));
            assert!(!local_clouds_visible(
                true,
                mode,
                0.0,
                CLOUD_TOP,
                CloudDebugMode::Off
            ));
            assert!(local_clouds_visible(
                true,
                mode,
                0.0,
                CLOUD_TOP,
                CloudDebugMode::Faces
            ));
            assert!(!local_clouds_visible(
                false,
                mode,
                0.1,
                CLOUD_TOP,
                CloudDebugMode::Faces
            ));
        }
        for mode in [FlightMode::Space, FlightMode::Warping, FlightMode::Station] {
            assert!(!local_clouds_visible(
                true,
                mode,
                1.0,
                0.0,
                CloudDebugMode::Interval
            ));
        }
    }

    #[test]
    fn cloud_uniform_uses_both_wind_axes_lux_and_one_altitude_fade() {
        let mut frame = VisualFrame::default();
        let runtime = ClimateRuntime {
            wind: Vec2::new(0.4, 0.15),
            ..default()
        };
        let mut light = CelestialLighting::default();
        let tuning = CloudTuning {
            raymarch_steps: 128,
            ..default()
        };
        let make = |frame: &VisualFrame, light: &CelestialLighting, overcast| {
            cloud_uniform(
                frame,
                light,
                Color::WHITE,
                &tuning,
                CloudDebugMode::Light,
                &runtime,
                overcast,
            )
        };
        let clear = make(&frame, &light, 0.0);
        assert_eq!(clear.wind.xy(), runtime.wind);
        assert_eq!(clear.sun.truncate(), light.to_sun_direction);
        assert_eq!(clear.sun.w, light.sun_illuminance_lux);
        assert_eq!(clear.debug.x, 7.0);
        assert_eq!(clear.quality.z, 64.0);
        assert_eq!(clear.quality.y, tuning.density);
        let stormy = make(&frame, &light, 1.0);
        assert!(stormy.quality.x > clear.quality.x && stormy.quality.x <= 1.0);
        frame.eye.y = crate::planet_scale::PLANET_SCALE.sky_space_fade_end;
        light.sun_illuminance_lux = 0.0;
        let night = make(&frame, &light, 0.0);
        assert_eq!(night.sun.w, 0.0);
        assert_eq!(night.quality.y, 0.0);
    }

    #[test]
    fn storms_fade_below_the_cloud_top_and_before_the_event_ends() {
        use crate::storms::{StormKind, StormState};
        let mut storm = StormState {
            kind: StormKind::Lightning,
            intensity: 1.0,
            remaining: 8.0,
            ..default()
        };
        assert_eq!(storm_cover(None, 0.0), 0.0);
        assert_eq!(storm_cover(Some(&storm), CLOUD_BOTTOM), 1.0);
        assert_eq!(storm_cover(Some(&storm), CLOUD_TOP), 0.0);
        storm.remaining = 2.0;
        assert_eq!(storm_cover(Some(&storm), 0.0), 0.5);
        storm.kind = StormKind::Sandstorm;
        assert_eq!(storm_cover(Some(&storm), 0.0), 0.0);
        assert!(precipitation_active("salt", storm.kind));
        assert!(!precipitation_active("lush", storm.kind));
    }

    #[test]
    fn precipitation_recycles_above_the_loaded_roof_in_its_column() {
        let mut world = World::new(4242, "lush", 3);
        let eye = Vec3::new(64.5, 35.0, -42.5);
        let (drop, _) = particle_position(&world, eye, 10, 3, false);
        let roof = crate::data::WORLD_H - 1;
        world.set(
            drop.x.floor() as i32,
            roof,
            drop.z.floor() as i32,
            crate::data::ids::STONE,
        );
        let (next, floor) = particle_position(&world, eye, 10, 3, false);
        assert_eq!(next.xz(), drop.xz());
        assert_eq!(floor, (roof + 1) as f32);
        assert!(next.y > floor);
    }

    #[test]
    fn every_biome_has_weather_and_cloud_density() {
        for biome in crate::data::BIOMES {
            let weather = weather_def(biome.key);
            assert!(weather.count >= 100);
            assert!(weather.speed > 0.0);
            assert!((0.0..=1.0).contains(&cloud_threshold(biome.key)));
        }
    }

    #[test]
    fn bank_profile_wraps_in_both_directions() {
        for k in 0..32 {
            let p = Vec2::new(k as f32 / 32.0, 0.0);
            for (a, b) in [(p, p + Vec2::Y), (p.yx(), p.yx() + Vec2::X)] {
                let (ca, ha) = bank_profile(a, 123, 0.58);
                let (cb, hb) = bank_profile(b, 123, 0.58);
                assert!((ca - cb).abs() + (ha - hb).abs() < 0.0001);
            }
        }
    }

    #[test]
    fn arid_decks_leave_more_sky_than_wet_ones() {
        let mut count = [0usize; 3];
        for x in 0..32 {
            for z in 0..32 {
                let p = Vec2::new(x as f32, z as f32) * (22.0 / 32.0);
                let cover = worley_fbm2_periodic(p, 22.0, 0x51a7);
                for (i, key) in ["desert", "lush", "murk"].iter().enumerate() {
                    count[i] += usize::from(cover > deck_threshold(key) + 0.11);
                }
            }
        }
        assert!(
            count[0] > 0 && count[0] < count[1] && count[1] < count[2] && count[2] < 1024,
            "{count:?}"
        );
    }

    #[test]
    fn disabling_clouds_releases_pending_ticket_and_assets_once() {
        let mut lifecycle = VisualLifecycle::default();
        let mut runtime = ClimateRuntime::default();
        let pool = bevy::tasks::TaskPoolBuilder::new().num_threads(1).build();
        let ticket = lifecycle
            .tasks_mut()
            .issue(VisualOwner::Planet, WorldEpoch(2), VisualRevision(0))
            .unwrap();
        let task = pool.spawn(async { (Image::default(), DensityStats::default()) });
        runtime.job = Some(DensityJob { ticket, task });
        let mut images = Assets::<Image>::default();
        runtime.density = Some(images.add(Image::default()));
        let mut materials = Assets::<CloudShellMaterial>::default();
        for _ in 0..2 {
            runtime.release_after_world(&mut lifecycle, &mut images, &mut materials);
            assert_eq!(runtime.pending_jobs(), 0);
            assert_eq!(lifecycle.task_stats().pending, 0);
            assert_eq!(lifecycle.task_stats().cancelled, 1);
            assert!(images.is_empty());
        }
    }

    #[test]
    fn density_texture_is_toroidal() {
        // The field must be periodic at the wrap point: sampling exactly at
        // u=0 and u=1 (×period, the seam) must give identical neighborhoods
        // and therefore identical values.
        let seed = 0x5EED;
        for period in [4.0f32, 8.0, 16.0] {
            let a = worley_fbm2_periodic(Vec2::new(0.0, 0.5) * period, period, seed);
            let b = worley_fbm2_periodic(Vec2::new(1.0, 0.5) * period, period, seed);
            assert!(
                (a - b).abs() < 1e-4,
                "2D seam at period {period}: {a} vs {b}"
            );
        }
        let field = cellular::CloudErosion::new(seed);
        let at = |x, z| field.sample(Vec3::new(x, 0.5, z));
        assert_eq!(at(0.0, 0.3), at(1.0, 0.3));
        assert_eq!(at(0.2, 1.0), at(0.2, 0.0));
        assert!((at(0.00001, 0.3) - at(0.99999, 0.3)).abs() < 0.002);
    }
}
