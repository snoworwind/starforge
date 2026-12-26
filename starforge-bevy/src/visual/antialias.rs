//! Edge smoothing for the 3D pass only. Keep UI text and item icons at native
//! resolution and avoid multisampled depth textures on the SSAO path.
use super::{RenderCapabilities, WorldEpoch};
use bevy::{
    anti_alias::{
        fxaa::Fxaa,
        smaa::{Smaa, SmaaPreset},
        taa::TemporalAntiAliasing,
    },
    core_pipeline::prepass::MotionVectorPrepass,
    prelude::*,
    render::camera::{MipBias, TemporalJitter},
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Default, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AntiAlias {
    Off,
    Fast,
    Sharp,
    Temporal,
    #[default]
    #[serde(other)]
    Auto,
}
impl AntiAlias {
    pub const ALL: [Self; 5] = [
        Self::Auto,
        Self::Sharp,
        Self::Fast,
        Self::Temporal,
        Self::Off,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "自动",
            Self::Sharp => "清晰 SMAA",
            Self::Fast => "快速 FXAA",
            Self::Temporal => "时域 TAA",
            Self::Off => "关闭",
        }
    }

    fn resolve(self, caps: &RenderCapabilities, pixelated: bool) -> Method {
        if pixelated {
            return Method::Off;
        }
        match self {
            // Keep the default projection stationary even on devices with
            // motion vectors. At low frame rates the eight Halton offsets
            // can be visible on fine voxel edges after history rejection.
            Self::Auto | Self::Temporal
                if caps.simulated.is_none()
                    && !caps.adapter.to_ascii_lowercase().contains("llvmpipe")
                    && caps.depth_supported()
                    && caps.hdr_supported()
                    && caps.depth.texture_binding
                    && caps.limits.max_texture_dimension_2d >= 4096 =>
            {
                if self == Self::Temporal {
                    Method::Temporal
                } else {
                    Method::Sharp
                }
            }
            Self::Auto | Self::Temporal | Self::Fast => Method::Fast,
            Self::Sharp => Method::Sharp,
            Self::Off => Method::Off,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Component)]
enum Method {
    Off,
    Fast,
    Sharp,
    Ultra,
    Temporal,
}

#[derive(Clone, Copy)]
struct View {
    entity: Entity,
    eye: Vec3,
    rotation: Quat,
    viewport: Option<UVec2>,
    epoch: u64,
    mode: Option<crate::space::FlightMode>,
    fov: f32,
}

impl View {
    fn cut(self, previous: Self) -> bool {
        self.entity != previous.entity
            || self.epoch != previous.epoch
            || self.mode != previous.mode
            || self.viewport != previous.viewport
            || self.eye.distance_squared(previous.eye) > 12.0 * 12.0
            || self.rotation.dot(previous.rotation).abs() < 0.94
            || (self.fov - previous.fov).abs() > 0.14
    }
}

pub(super) fn install(app: &mut App) {
    app.add_systems(PostUpdate, update);
}

fn update(
    settings: Res<crate::save::Settings>,
    caps: Res<RenderCapabilities>,
    pixel_target: Option<Res<crate::app::PixelTarget>>,
    state: Option<Res<State<crate::GameState>>>,
    epoch: Res<WorldEpoch>,
    mode: Option<Res<crate::space::FlightMode>>,
    mut cameras: Query<
        (
            Entity,
            &Transform,
            &Camera,
            &Projection,
            Option<&Method>,
            Option<&mut TemporalAntiAliasing>,
        ),
        With<Camera3d>,
    >,
    mut inventory: Option<ResMut<crate::rendering::PassInventory>>,
    mut previous: Local<Option<View>>,
    mut commands: Commands,
) {
    let Ok((entity, tf, camera, projection, current, taa)) = cameras.single_mut() else {
        return;
    };
    let view = View {
        entity,
        eye: tf.translation,
        rotation: tf.rotation,
        viewport: camera.physical_viewport_size(),
        epoch: epoch.0,
        mode: mode.as_deref().copied(),
        fov: match projection {
            Projection::Perspective(p) => p.fov,
            _ => 0.0,
        },
    };
    let cut = previous.replace(view).is_none_or(|old| view.cut(old));
    // PixelTarget stays allocated across wormholes. Sol uses the native
    // window even when its source save has the pixelation option enabled.
    let voyage = state.is_some_and(|s| *s.get() == crate::GameState::Voyage);
    let next = match settings
        .anti_alias
        .resolve(&caps, pixel_target.is_some() && !voyage)
    {
        Method::Sharp if voyage => Method::Ultra,
        other => other,
    };
    if current == Some(&next) {
        if cut && let Some(mut taa) = taa {
            taa.reset = true;
        }
        return;
    }
    // Remove TAA-only requirements too, otherwise a switch to FXAA can
    // leave sub-pixel jitter and a motion-vector pass on the camera.
    let mut camera = commands.entity(entity);
    if current == Some(&Method::Temporal) {
        camera.remove::<(
            TemporalAntiAliasing,
            TemporalJitter,
            MotionVectorPrepass,
            MipBias,
        )>();
    }
    camera.remove::<(Fxaa, Smaa)>().insert(next);
    match next {
        Method::Temporal => {
            // The default TAA bias of -1 selects a higher-frequency mip.
            // Keep the native footprint on masked foliage and mineral seams.
            camera.insert((TemporalAntiAliasing::default(), MipBias(0.0)));
        }
        Method::Sharp | Method::Ultra => {
            camera.insert(Smaa {
                preset: if next == Method::Ultra {
                    SmaaPreset::Ultra
                } else {
                    SmaaPreset::High
                },
            });
        }
        Method::Fast => {
            camera.insert(Fxaa::default());
        }
        Method::Off => {}
    }
    if let Some(ref mut passes) = inventory {
        passes.aa.post_process = match next {
            Method::Temporal => "TAA",
            Method::Fast => "FXAA",
            Method::Sharp => "SMAA High",
            Method::Ultra => "SMAA Ultra",
            Method::Off => "Off",
        };
        passes.aa.motion_vectors_active = next == Method::Temporal;
    }
    if std::env::args().any(|a| a == "--frame-profile") {
        println!("STARFORGE aa={next:?} jitter={}", next == Method::Temporal);
    }
    info!("3D anti-aliasing: {next:?}");
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn changing_mode_removes_jitter_without_disabling_ssao_depth() {
        use crate::save::Settings;
        use bevy::core_pipeline::prepass::DepthPrepass;
        let mut app = App::new();
        let mut caps = RenderCapabilities::default();
        caps.limits.max_texture_dimension_2d = 8192;
        caps.hdr_color.render_attachment = true;
        caps.hdr_color.filterable = true;
        caps.depth.render_attachment = true;
        caps.depth.texture_binding = true;
        app.insert_resource(caps)
            .init_resource::<Settings>()
            .init_resource::<WorldEpoch>();
        install(&mut app);
        let camera = app
            .world_mut()
            .spawn((Camera3d::default(), DepthPrepass, Msaa::Off))
            .id();
        assert_eq!(Settings::default().anti_alias, AntiAlias::Auto);
        for setting in [
            AntiAlias::Auto,
            AntiAlias::Temporal,
            AntiAlias::Fast,
            AntiAlias::Sharp,
            AntiAlias::Off,
            AntiAlias::Temporal,
            AntiAlias::Auto,
        ] {
            app.world_mut().resource_mut::<Settings>().anti_alias = setting;
            app.update();
            let view = app.world().entity(camera);
            if setting != AntiAlias::Temporal {
                assert!(!view.contains::<MipBias>());
            }
            assert!(view.contains::<DepthPrepass>());
            assert_eq!(
                view.contains::<TemporalJitter>(),
                setting == AntiAlias::Temporal
            );
            assert_eq!(
                view.contains::<MotionVectorPrepass>(),
                setting == AntiAlias::Temporal
            );
            assert_eq!(
                view.contains::<TemporalAntiAliasing>(),
                setting == AntiAlias::Temporal
            );
            assert_eq!(view.contains::<Fxaa>(), setting == AntiAlias::Fast);
            assert_eq!(
                view.contains::<Smaa>(),
                matches!(setting, AntiAlias::Sharp | AntiAlias::Auto)
            );
        }
    }
    #[test]
    fn a_pixelated_slot_recovers_native_aa_in_sol_only() {
        use crate::{GameState, app::PixelTarget, save::Settings};
        let mut app = App::new();
        app.insert_resource(RenderCapabilities::default())
            .insert_resource(Settings {
                anti_alias: AntiAlias::Sharp,
                ..default()
            })
            .insert_resource(PixelTarget(default()))
            .init_resource::<WorldEpoch>();
        install(&mut app);
        let camera = app.world_mut().spawn((Camera3d::default(), Msaa::Off)).id();
        for mode in [GameState::Playing, GameState::Voyage, GameState::Playing] {
            app.insert_resource(State::new(mode));
            app.update();
            let smaa = app.world().get::<Smaa>(camera);
            if mode == GameState::Voyage {
                assert!(smaa.is_some_and(|aa| aa.preset == SmaaPreset::Ultra));
            } else {
                assert!(smaa.is_none());
            }
        }
    }

    #[test]
    fn auto_keeps_a_fixed_projection_even_with_sampleable_depth() {
        let mut caps = RenderCapabilities::default();
        assert_eq!(AntiAlias::Auto.resolve(&caps, false), Method::Fast);
        caps.hdr_color.render_attachment = true;
        caps.hdr_color.filterable = true;
        caps.limits.max_texture_dimension_2d = 4096;
        caps.depth.render_attachment = true;
        assert_eq!(AntiAlias::Auto.resolve(&caps, false), Method::Fast);
        caps.depth.texture_binding = true;
        assert_eq!(AntiAlias::Auto.resolve(&caps, false), Method::Sharp);
        assert_eq!(AntiAlias::Temporal.resolve(&caps, false), Method::Temporal);
        assert_eq!(AntiAlias::Sharp.resolve(&caps, false), Method::Sharp);
        assert_eq!(AntiAlias::Off.resolve(&caps, false), Method::Off);
        for choice in AntiAlias::ALL {
            assert_eq!(choice.resolve(&caps, true), Method::Off);
        }
    }
    #[test]
    fn orbit_teleports_projection_cuts_and_resizes_invalidate_history() {
        let v = View {
            entity: Entity::PLACEHOLDER,
            eye: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            viewport: Some(UVec2::new(1280, 720)),
            epoch: 3,
            mode: None,
            fov: 1.2,
        };
        assert!(!v.cut(View {
            eye: Vec3::X,
            rotation: Quat::from_rotation_y(0.1),
            ..v
        }));
        assert!(v.cut(View {
            mode: Some(crate::space::FlightMode::Space),
            ..v
        }));
        assert!(v.cut(View {
            eye: Vec3::X * 200.,
            ..v
        }));
        assert!(v.cut(View {
            viewport: None,
            ..v
        }));
        assert!(v.cut(View { epoch: 4, ..v }));
        assert!(v.cut(View { fov: 0.8, ..v }));
    }
}
