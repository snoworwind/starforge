//! A02/A03 visual contracts: the single read-only frame snapshot, the
//! celestial-light snapshot and the capability/quality resolution shared by
//! rendering workstreams.
//!
//! `sample_visual_frame` runs once per frame in `Last`, after every camera
//! writer and after `planet_scale::update_visual_frame`, so the snapshot
//! contains the finalized camera and the current local planet frame. Consumers
//! in `Update` read the snapshot produced at the end of the previous frame;
//! all of them therefore see the same coherent frame (one-frame latency is the
//! documented contract, and `prev_view_proj` supports reprojection history).

mod antialias;
mod pacing;
pub(crate) use pacing::{FixedCapture, FramePacing};
mod shadows;
pub use antialias::AntiAlias;
mod capabilities;
mod diagnostics;
mod frame;
mod lifecycle;
mod quality;
mod settings;

#[allow(unused_imports)]
pub use capabilities::{CapabilitySimulation, FormatSupport, RenderCapabilities};
pub use diagnostics::{VISUAL_DIAGNOSTICS_SCHEMA_VERSION, VisualDiagnostics};
pub use frame::{CelestialLighting, VisualCameraId, VisualFrame, WorldEpoch};
#[allow(unused_imports)]
pub use lifecycle::{
    TaskSubmitError, VISUAL_OWNERSHIP, VisualLifecycle, VisualLifecycleDiagnostics,
    VisualLifecycleMut, VisualOwner, VisualRevision, VisualTaskRegistry, VisualTaskTicket,
    WorldTransition, advance_world_epoch,
};
pub use quality::{FeatureResolution, QualityProfile, ResolvedQuality, resolve_quality};
#[allow(unused_imports)]
pub use settings::{
    ApplyMode, CorrectionReason, LEGACY_SETTING_KEYS, SanitizeReport, SettingCorrection,
    SettingGroup, SettingSpec, SettingValueKind, SettingsLoadReport, VISUAL_SETTING_SPECS,
    VisualPreset, VisualSettings, apply_mode_for, apply_visual_preset, clamp_f32, clamp_u32,
    detect_visual_preset, reset_visual_settings, sanitize_cloud_tuning, sanitize_lighting_tuning,
    sanitize_settings, spec,
};

use bevy::camera::{Exposure, Hdr};
use bevy::core_pipeline::prepass::DepthPrepass;
use bevy::light::{AtmosphereEnvironmentMapLight, DirectionalLightShadowMap};
use bevy::pbr::{
    AtmosphereSettings, ContactShadows, ScreenSpaceAmbientOcclusion,
    ScreenSpaceAmbientOcclusionQualityLevel as AoQuality,
};
use bevy::post_process::bloom::Bloom;
use bevy::prelude::*;

use crate::planet_scale::PlanetVisualFrame;
use crate::save::Settings;
use crate::schedule::{GameSet, GameState};

/// Samples the finalized primary 3D camera into [`VisualFrame`].
///
/// This system is read-only with respect to the camera and must stay the only
/// writer of `VisualFrame`; camera pose owners keep writing `Transform`/
/// `Projection` exactly as before.
fn sample_visual_frame(
    time: Res<Time>,
    virtual_time: Res<Time<Virtual>>,
    state: Res<State<GameState>>,
    epoch: Res<WorldEpoch>,
    mut lifecycle: ResMut<VisualLifecycle>,
    planet: Res<PlanetVisualFrame>,
    mut frame: ResMut<VisualFrame>,
    camera: Query<(&Camera, &GlobalTransform, &Projection), With<Camera3d>>,
) {
    let Ok((camera, transform, projection)) = camera.single() else {
        return;
    };

    let camera_id = VisualCameraId::PRIMARY;
    let observation = lifecycle.observe_camera(
        camera_id,
        *epoch,
        camera
            .physical_viewport_size()
            .filter(|size| size.x > 0 && size.y > 0),
    );
    let view: Mat4 = transform.affine().inverse().into();
    let projection_matrix = projection.get_clip_from_view();
    let view_proj = projection_matrix * view;
    frame.frame_id = frame.frame_id.wrapping_add(1);
    if observation.reset_history {
        frame.prev_view = view;
        frame.prev_view_proj = view_proj;
    } else {
        frame.prev_view = frame.view;
        frame.prev_view_proj = frame.view_proj;
    }
    frame.view = view;
    frame.projection = projection_matrix;
    frame.view_proj = view_proj;
    frame.eye = transform.translation();
    frame.forward = transform.forward().as_vec3();
    frame.right = transform.right().as_vec3();
    frame.up = transform.up().as_vec3();
    let (fov_y_radians, near, far) = match projection {
        Projection::Perspective(perspective) => {
            (perspective.fov, perspective.near, perspective.far)
        }
        Projection::Orthographic(orthographic) => (0.0, orthographic.near, orthographic.far),
        Projection::Custom(_) => (0.0, 0.1, projection.far()),
    };
    frame.fov_y_radians = fov_y_radians;
    frame.near = near;
    frame.far = far;
    // Keep the last valid size while minimized; future render-target owners
    // use `VisualLifecycleDiagnostics::camera_suspended` to defer allocation.
    frame.viewport = observation.viewport;
    frame.world_epoch = epoch.0;
    let dt = time.delta_secs();
    frame.dt = if dt.is_finite() { dt.max(0.0) } else { 0.0 };
    frame.paused = virtual_time.is_paused() || !matches!(*state.get(), GameState::Playing);
    frame.planet = *planet;
    frame.camera_id = camera_id;
    // `origin_offset` is owned by the precision workstream (C05/D05); the
    // producer must not clobber a value they publish.
}

/// Recompute the effective quality whenever the request or capabilities
/// change. Runs before the climate/lighting chain so weather and daynight read
/// the resolved flags for the current frame.
fn refresh_resolved_quality(
    settings: Res<Settings>,
    capabilities: Res<RenderCapabilities>,
    mut quality: ResMut<ResolvedQuality>,
) {
    if !settings.is_changed() && !capabilities.is_changed() && !quality.is_added() {
        return;
    }
    let profile = QualityProfile::from_settings(&settings);
    let resolved = resolve_quality(&profile, &capabilities);
    if *quality != resolved {
        if resolved.has_downgrades() {
            for reason in &resolved.downgrades {
                warn!("quality downgrade: {reason}");
            }
        }
        *quality = resolved;
    }
}

/// Apply the one-time fallbacks that must happen before rendering starts.
/// Runs in `PostStartup` so the camera entity spawned by the flow plugin
/// already exists.
fn apply_capability_fallbacks(
    capabilities: Res<RenderCapabilities>,
    mut shadow_map: ResMut<DirectionalLightShadowMap>,
    cameras: Query<Entity, With<Camera3d>>,
    mut commands: Commands,
) {
    let size = capabilities.recommended_shadow_map_size(shadow_map.size as u32) as usize;
    if size != shadow_map.size {
        warn!(
            "shadow map downgraded {}→{} (max_texture_dimension_2d={})",
            shadow_map.size, size, capabilities.limits.max_texture_dimension_2d
        );
        shadow_map.size = size;
    }
    if !capabilities.hdr_supported() {
        for entity in &cameras {
            commands
                .entity(entity)
                .remove::<Hdr>()
                .remove::<Bloom>()
                .remove::<AtmosphereSettings>()
                .remove::<AtmosphereEnvironmentMapLight>();
        }
        warn!("HDR target unsupported; camera falls back to LDR without Bloom/atmosphere");
    } else if !capabilities.atmosphere_supported() {
        // On a real device Bevy's AtmospherePlugin refuses to load when the
        // storage-image format is missing; during simulation the adapter still
        // supports it, so remove the components explicitly to exercise the
        // same fallback path (ClearColor + fog sky).
        for entity in &cameras {
            commands
                .entity(entity)
                .remove::<AtmosphereSettings>()
                .remove::<AtmosphereEnvironmentMapLight>();
        }
        warn!("simulated atmosphere downgrade: camera falls back to ClearColor/fog sky");
    }
    if !capabilities.depth_supported() {
        for entity in &cameras {
            commands
                .entity(entity)
                .remove::<DepthPrepass>()
                .remove::<ContactShadows>()
                .remove::<ScreenSpaceAmbientOcclusion>();
        }
        warn!("depth prepass unsupported; camera disables DepthPrepass/ContactShadows/SSAO");
    }
}

fn log_first_frame(frame: Res<VisualFrame>, exposure: Query<&Exposure, With<Camera3d>>) {
    if frame.frame_id == 1 {
        let ev100 = exposure
            .single()
            .map(|exposure| exposure.ev100)
            .unwrap_or(0.0);
        info!(
            "visual frame contract ready: camera={:?} viewport={}x{} fov={:.1}deg ev100={:.1} epoch={}",
            frame.camera_id,
            frame.viewport.x,
            frame.viewport.y,
            frame.fov_y_radians.to_degrees(),
            ev100,
            frame.world_epoch,
        );
    }
}

// Keep the same four cascades, outer range and occlusion radius.
// Previously even Low rendered four 4096² maps and 18 AO taps per pixel.
fn ground_budget(preset: VisualPreset) -> (u32, AoQuality, u32) {
    match preset {
        VisualPreset::Low => (2048, AoQuality::Medium, 12),
        VisualPreset::Medium => (
            2048,
            AoQuality::Custom {
                slice_count: 3,
                samples_per_slice_side: 2,
            },
            16,
        ),
        VisualPreset::High | VisualPreset::Custom => (4096, AoQuality::High, 20),
    }
}

fn apply_ground_budget(
    pacing: Res<FramePacing>,
    settings: Res<Settings>,
    caps: Res<RenderCapabilities>,
    mut shadow: ResMut<DirectionalLightShadowMap>,
    mut cameras: Query<
        (
            Option<&mut ScreenSpaceAmbientOcclusion>,
            Option<&mut bevy::light::VolumetricFog>,
        ),
        With<Camera3d>,
    >,
    mut sun: Query<&mut bevy::light::CascadeShadowConfig, With<crate::daynight::Sun>>,
    mut current: Local<Option<(u32, AoQuality, u32)>>,
) {
    if current.is_none() || settings.is_changed() || caps.is_changed() {
        let next = ground_budget(match settings.view_dist {
            ..=7 => VisualPreset::Low,
            8..=13 => VisualPreset::Medium,
            _ => VisualPreset::High,
        });
        if *current != Some(next) && std::env::args().any(|a| a == "--gpu-timings") {
            println!(
                "STARFORGE ground settings shadow={} ao={:?} fog_steps={}",
                caps.recommended_shadow_map_size(next.0),
                next.1,
                next.2
            );
        }
        *current = Some(next);
    }
    let (size, quality, steps) = current.unwrap();
    let steps = pacing.fog_steps(steps);
    let size = caps.recommended_shadow_map_size(size) as usize;
    if shadow.size != size {
        shadow.size = size;
    }
    // Cascades snap to a power-of-two grid. Scale the first split with the
    // texture so nearby objects retain the original world-space texel size.
    let first = (40.0 * size as f32 / 4096.0).max(10.0);
    for mut config in &mut sun {
        if config.bounds.first().copied() != Some(first) {
            *config = bevy::light::CascadeShadowConfigBuilder {
                num_cascades: 4,
                first_cascade_far_bound: first,
                maximum_distance: 1200.0,
                ..default()
            }
            .build();
        }
    }
    for (ao, fog) in &mut cameras {
        if let Some(mut ao) = ao
            && ao.quality_level != quality
        {
            ao.quality_level = quality;
        }
        if let Some(mut fog) = fog
            && fog.step_count != steps
        {
            fog.step_count = steps;
        }
    }
}

#[test]
fn ground_presets_change_expensive_passes() {
    for (preset, size, steps) in [
        (VisualPreset::Low, 2048, 12),
        (VisualPreset::Medium, 2048, 16),
        (VisualPreset::High, 4096, 20),
    ] {
        let mut settings = Settings::default();
        apply_visual_preset(&mut settings, preset);
        let (map, _, fog) = ground_budget(detect_visual_preset(&settings));
        assert!(map.is_power_of_two());
        assert_eq!((map, fog), (size, steps));
    }
    assert_eq!(
        ground_budget(VisualPreset::Custom),
        ground_budget(VisualPreset::High)
    );
}

// Bevy 0.20 exposes ray length and step count but no contact jitter control.
// Adapt only this function in the embedded library, leaving all other random
// sequences (including TAA) alone. A changed library retains Bevy's original.
fn stable_contact_source(source: &str) -> Option<String> {
    let start = source.find("fn calculate_contact_shadow(")?;
    let body = source.get(start..)?.split_once("\n}")?.0;
    let jitter = "rm.jitter = noise;";
    if !body.contains(jitter)
        || !body.contains("let depth_size =")
        || !body.contains("raymarch::depth_ray_march_to_ws(")
    {
        return None;
    }
    let stable = r#"let delta_px = (rm.ray_end_cs.xy - rm.ray_start_cs.xy) * depth_size * 0.5;
    let span = length(delta_px);
    // A ray shorter than half a pixel cannot resolve a reliable occluder.
    if span <= 0.5 { return 1.0; }
    rm.jitter = utils::interleaved_gradient_noise(frag_coord, 0u);"#;
    let hit = "return clamp((rm_result.hit_penetration_frac - 0.5) / (1.0 - 0.5), 0.0, 1.0);";
    if !body.contains(hit) {
        return None;
    }
    let changed = body.replace(jitter, stable).replace(hit,
        "return mix(1.0, clamp((rm_result.hit_penetration_frac - 0.5) * 2.0, 0.0, 1.0), smoothstep(0.5, 1.5, span));");
    Some(source.replacen(body, &changed, 1))
}

// The base BRDF is multiplied by saturate(dot(N,L)). Transmission and
// clear coat have different normals, so keep those paths untouched.
// Fog uses max(dot(view,L),0)^exponent, independent of the surface normal.
fn skip_unlit_samples(source: &str) -> Option<String> {
    let key = "let light = &view_bindings::lights.directional_lights[i];";
    let fog = "let light = view_bindings::lights.directional_lights[i];";
    let distance = "let distance = length(view_to_world);";
    let brdf =
        "var light_contrib = lighting::directional_light(i, &lighting_input, enable_diffuse);";
    if source.matches(distance).count() != 1
        || source.matches(brdf).count() != 1
        || !source.contains("fog_params.mode == mesh_view_types::FOG_MODE_LINEAR")
        || source.matches(key).count() != 1
        || source.matches(fog).count() != 1
        || !source.contains("lighting_input.layers[LAYER_BASE].N = in.N;")
        || !source.contains("dot(view_to_world_normalized, light.direction_to_light)")
    {
        return None;
    }
    let s=source.replacen(key,&format!(r#"{key}
        @if(!STANDARD_MATERIAL_CLEARCOAT && !STANDARD_MATERIAL_DIFFUSE_TRANSMISSION && !DIRECTIONAL_LIGHT_SHADOW_MAP_DEBUG_CASCADES && !LIGHT_TEXTURES) {{
            if dot(lighting_input.layers[LAYER_BASE].N, (*light).direction_to_light) <= 0.0 {{ continue; }}
        }}"#),1);
    // Linear fog has exactly zero opacity up to its start distance.
    // Avoid a second shadow lookup on all nearby ground pixels.
    let s = s.replacen(
        distance,
        &format!(
            r#"{distance}
    if fog_params.mode == mesh_view_types::FOG_MODE_LINEAR &&
        fog_params.be.y > fog_params.be.x && distance <= fog_params.be.x {{
        return input_color;
    }}"#
        ),
        1,
    );
    // Do this after contact shadows. Transmission has its own visibility.
    let s = s.replacen(brdf, &format!(r#"@if(!STANDARD_MATERIAL_DIFFUSE_TRANSMISSION && !DIRECTIONAL_LIGHT_SHADOW_MAP_DEBUG_CASCADES && !LIGHT_TEXTURES) {{
            if shadow == 0.0 {{ continue; }}
        }}
        {brdf}"#), 1);
    Some(s.replacen(
        fog,
        &format!(
            r#"{fog}
            if fog_params.directional_light_exponent > 0.0 &&
                dot(view_to_world_normalized,light.direction_to_light) <= 0.0 {{ continue; }}"#
        ),
        1,
    ))
}

fn stabilize_contacts(mut shaders: ResMut<Assets<Shader>>, mut loaded: Local<bool>) {
    if *loaded {
        return;
    }
    let Some(id) = shaders.iter().find_map(|(id, shader)| {
        shader
            .path
            .ends_with("bevy_pbr/render/pbr_functions.wesl")
            .then_some(id)
    }) else {
        return;
    };
    *loaded = true;
    if let Some(mut shader) = shaders.get_mut(id)
        && let bevy::shader::Source::Wesl(source) = &mut shader.source
        && let Some(updated) = stable_contact_source(source)
    {
        let mut updated = updated;
        if !std::env::args().any(|a| a == "--no-solar-culling") {
            if let Some(optimized) = skip_unlit_samples(&updated) {
                updated = optimized;
                if std::env::args().any(|a| a == "--lod-log" || a == "--gpu-timings") {
                    println!("STARFORGE solar culling active");
                }
            } else {
                warn!("Unrecognized directional lighting source, retaining original samples");
            }
        }
        *source = updated.into();
        if std::env::args().any(|a| a == "--gpu-timings") {
            println!("STARFORGE stable contact shadows active");
        }
    } else {
        warn!("Unknown PBR contact shader, retaining engine sampling");
    }
}

// Diagnostic snapshots clone capability/settings data and collect task
// counters. Gameplay reads the live VisualFrame, only the overlay needs
// these copies. Keep QA captures and transition frames exact.
fn diagnostic_tick(
    frame: Res<VisualFrame>,
    epoch: Res<WorldEpoch>,
    settings: Res<Settings>,
    diagnostics: Res<VisualDiagnostics>,
    capture: Option<Res<FixedCapture>>,
) -> bool {
    capture.is_some()
        || frame.frame_id <= 1
        || frame.frame_id.is_multiple_of(15)
        || epoch.0 != diagnostics.camera.world_epoch
        || settings.is_changed()
}

pub struct VisualPlugin;

impl Plugin for VisualPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<FramePacing>()
            .add_systems(PreUpdate, pacing::observe);
        antialias::install(app);
        shadows::install(app);
        app.add_systems(PreUpdate, stabilize_contacts)
            .add_systems(Update, apply_ground_budget);
        app.init_resource::<WorldEpoch>()
            .init_resource::<VisualLifecycle>()
            .init_resource::<VisualLifecycleDiagnostics>()
            .init_resource::<VisualFrame>()
            .init_resource::<CelestialLighting>()
            .init_resource::<RenderCapabilities>()
            .init_resource::<ResolvedQuality>()
            .init_resource::<VisualDiagnostics>()
            .add_systems(OnEnter(GameState::Loading), lifecycle::begin_loading_epoch)
            .add_systems(OnExit(GameState::Playing), lifecycle::finish_playing_epoch)
            .add_systems(
                Startup,
                (
                    capabilities::collect_render_capabilities,
                    settings::configure_visual_settings,
                ),
            )
            .add_systems(PostStartup, apply_capability_fallbacks)
            .add_systems(Update, refresh_resolved_quality.in_set(GameSet::CommonUi))
            .add_systems(
                Last,
                (
                    sample_visual_frame,
                    (
                        lifecycle::collect_lifecycle_diagnostics,
                        diagnostics::collect_visual_diagnostics,
                    )
                        .chain()
                        .run_if(diagnostic_tick),
                    log_first_frame,
                )
                    .chain(),
            );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visual_frame_defaults_are_safe_for_consumers() {
        let frame = VisualFrame::default();
        assert!(frame.paused, "default frame must not pretend to simulate");
        assert_eq!(frame.viewport, UVec2::ONE);
        assert_eq!(
            frame.planet.radius,
            crate::planet_scale::PLANET_SCALE.local_planet_radius
        );
    }

    #[test]
    fn celestial_default_is_a_valid_noonside_fallback() {
        let light = CelestialLighting::default();
        assert!(light.daylight > 0.9);
        assert!((light.to_sun_direction + light.travel_direction).length() < 1e-5);
        assert!(light.environment_fill > 0.0);
    }

    #[test]
    fn default_capabilities_do_not_claim_unsupported_features() {
        let capabilities = RenderCapabilities::default();
        assert!(!capabilities.hdr_supported());
        assert!(!capabilities.clouds_supported());
        assert_eq!(capabilities.recommended_shadow_map_size(4096), 256);
    }
}
