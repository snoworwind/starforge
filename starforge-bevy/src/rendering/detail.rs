//! HDR local exposure followed by Bevy's post-AA contrast adaptive sharpening.
use super::ProbeRequest;
use crate::{app::PixelTarget, daynight::LightingTuning};
use bevy::{
    anti_alias::contrast_adaptive_sharpening::ContrastAdaptiveSharpening,
    camera::Hdr,
    core_pipeline::{
        fullscreen_material::{FullscreenMaterial, FullscreenMaterialPlugin},
        schedule::Core3dSystems,
        tonemapping::tonemapping,
    },
    ecs::{schedule::ScheduleConfigs, system::BoxedSystem},
    post_process::bloom::bloom,
    prelude::*,
    render::{extract_component::ExtractComponent, render_resource::ShaderType},
    shader::ShaderRef,
};

#[derive(Component, Clone, Copy, Default, ExtractComponent, ShaderType)]
#[extract_app(bevy::render::RenderApp)]
struct LocalExposure {
    strength: f32,
    voyage: u32,
}

impl FullscreenMaterial for LocalExposure {
    fn fragment_shader() -> ShaderRef {
        "shaders/visual/local_exposure.wesl".into()
    }
    fn schedule_configs(system: ScheduleConfigs<BoxedSystem>) -> ScheduleConfigs<BoxedSystem> {
        system
            .in_set(Core3dSystems::PostProcess)
            .after(bloom)
            .before(tonemapping)
    }
}

pub(super) fn install(app: &mut App) {
    app.add_plugins(FullscreenMaterialPlugin::<LocalExposure>::default())
        .add_systems(PostUpdate, sync_detail);
}

fn sync_detail(
    mut commands: Commands,
    tuning: Res<LightingTuning>,
    probe: Res<ProbeRequest>,
    pixel: Option<Res<PixelTarget>>,
    state: Option<Res<State<crate::GameState>>>,
    cameras: Query<
        (
            Entity,
            Has<Hdr>,
            Option<&LocalExposure>,
            Option<&ContrastAdaptiveSharpening>,
        ),
        With<Camera3d>,
    >,
) {
    // Leave pixel art and diagnostic luminance readings unmodified.
    let voyage = state.is_some_and(|s| *s.get() == crate::GameState::Voyage);
    let enabled = (pixel.is_none() || voyage) && !probe.is_active();
    for (entity, hdr, local, cas) in &cameras {
        let strength = tuning.local_exposure;
        if enabled && hdr && strength > 0.0 {
            let voyage = u32::from(voyage);
            if local.is_none_or(|old| old.strength != strength || old.voyage != voyage) {
                commands
                    .entity(entity)
                    .insert(LocalExposure { strength, voyage });
            }
        } else if local.is_some() {
            commands.entity(entity).remove::<LocalExposure>();
        }
        let sharpening_strength = tuning.sharpening;
        if enabled && sharpening_strength > 0.0 {
            if cas.is_none_or(|old| old.sharpening_strength != sharpening_strength) {
                commands.entity(entity).insert(ContrastAdaptiveSharpening {
                    sharpening_strength,
                    ..default()
                });
            }
        } else if cas.is_some() {
            commands
                .entity(entity)
                .remove::<ContrastAdaptiveSharpening>();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn effects_can_be_disabled_independently_and_skip_pixel_and_probe_views() {
        let mut app = App::new();
        app.init_resource::<LightingTuning>()
            .init_resource::<ProbeRequest>()
            .add_systems(PostUpdate, sync_detail);
        let camera = app.world_mut().spawn((Camera3d::default(), Hdr)).id();
        let check = |app: &mut App, local: bool, sharp: bool| {
            app.update();
            let view = app.world().entity(camera);
            assert_eq!(view.contains::<LocalExposure>(), local);
            assert_eq!(view.contains::<ContrastAdaptiveSharpening>(), sharp);
        };
        check(&mut app, true, true);
        app.world_mut()
            .resource_mut::<LightingTuning>()
            .local_exposure = 0.;
        check(&mut app, false, true);
        app.insert_resource(LightingTuning {
            sharpening: 0.,
            ..default()
        });
        check(&mut app, true, false);
        app.insert_resource(LightingTuning::default())
            .insert_resource(PixelTarget(default()));
        check(&mut app, false, false);
        app.insert_resource(State::new(crate::GameState::Voyage));
        check(&mut app, true, true);
        let profile = |app: &App| app.world().get::<LocalExposure>(camera).unwrap().voyage;
        assert_eq!(profile(&app), 1);
        app.world_mut().remove_resource::<PixelTarget>();
        app.world_mut().remove_resource::<State<crate::GameState>>();
        check(&mut app, true, true);
        assert_eq!(profile(&app), 0);
        app.world_mut().entity_mut(camera).remove::<Hdr>();
        check(&mut app, false, true);
        app.world_mut().entity_mut(camera).insert(Hdr);
        app.world_mut()
            .resource_mut::<ProbeRequest>()
            .activate(super::super::ProbeMode::Zebra);
        check(&mut app, false, false);
    }
}
