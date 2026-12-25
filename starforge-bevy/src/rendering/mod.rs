//! Ground rendering adds local voxel irradiance, volumetric sunlight and
//! a copy of opaque HDR colour for water reflections. The lighting probe
//! and pass inventory support isolated QA captures.

mod detail;
mod indirect;
mod inventory;
mod probe;
pub(crate) mod reflections;

#[allow(unused_imports)]
pub use inventory::{
    AaMatrix, CameraRecord, ColorStage, PASS_INVENTORY_SCHEMA_VERSION, PassInventory, PassStage,
};
#[allow(unused_imports)]
pub use probe::{ExposureProbe, PROBE_SHADER_PATH, ProbeMode, ProbeRequest, ProbeStatus};

use bevy::prelude::*;
use serde::Serialize;

use crate::schedule::GameSet;

/// One-effect-at-a-time switch for the D01 capture matrix. `Full` reproduces
/// the shipping look; the other modes let the QA runner store paired images
/// (sun only / ambient only) without touching `Settings` or the save file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub enum LightingProbeMode {
    #[default]
    Full,
    SunOnly,
    AmbientOnly,
    /// Diffuse sky-dominant light with the sun dimmed, used by the B04
    /// material review to judge roughness without a hard key light.
    Overcast,
}

impl LightingProbeMode {
    pub fn key(self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::SunOnly => "sun_only",
            Self::AmbientOnly => "ambient_only",
            Self::Overcast => "overcast",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "full" => Some(Self::Full),
            "sun" | "sun_only" | "direct" => Some(Self::SunOnly),
            "ambient" | "ambient_only" | "env" => Some(Self::AmbientOnly),
            "overcast" | "cloudy" => Some(Self::Overcast),
            _ => None,
        }
    }
}

/// Resource consumed by `daynight_system`. Default is the shipping look.
#[derive(Resource, Clone, Copy, Debug, Default)]
pub struct LightingProbe {
    pub mode: LightingProbeMode,
}

impl LightingProbe {
    pub fn set(&mut self, mode: LightingProbeMode) {
        self.mode = mode;
    }
}

// The first irradiance volume switches the mesh view pipeline key.
// Keep the loading overlay up until the renderer has seen that switch.
#[derive(Resource, Default)]
pub(crate) struct InitialBouncePending(pub bool);

pub struct RenderingPlugin;

impl Plugin for RenderingPlugin {
    fn build(&self, app: &mut App) {
        detail::install(app);
        reflections::install(app);
        app.init_resource::<InitialBouncePending>();
        app.add_systems(
            Update,
            indirect::update
                .after(GameSet::CommonDaynight)
                .run_if(crate::app::scene_active),
        );
        app.init_resource::<ProbeRequest>()
            .init_resource::<ProbeStatus>()
            .init_resource::<LightingProbe>()
            .add_plugins(bevy::core_pipeline::fullscreen_material::FullscreenMaterialPlugin::<
                ExposureProbe,
            >::default())
            .add_systems(
                Startup,
                (probe::load_probe_shader, probe::log_probe_ready).chain(),
            )
            .add_systems(PostStartup, inventory::collect_pass_inventory)
            .add_systems(
                Update,
                (probe::watch_probe_shader, probe::sync_exposure_probe)
                    .chain()
                    .in_set(GameSet::CameraFx),
            );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lighting_probe_modes_parse_and_roundtrip() {
        for mode in [
            LightingProbeMode::Full,
            LightingProbeMode::SunOnly,
            LightingProbeMode::AmbientOnly,
            LightingProbeMode::Overcast,
        ] {
            assert_eq!(LightingProbeMode::parse(mode.key()), Some(mode));
        }
        assert_eq!(
            LightingProbeMode::parse(" DIRECT "),
            Some(LightingProbeMode::SunOnly)
        );
        assert_eq!(
            LightingProbeMode::parse("ambient"),
            Some(LightingProbeMode::AmbientOnly)
        );
        assert_eq!(
            LightingProbeMode::parse("cloudy"),
            Some(LightingProbeMode::Overcast)
        );
        assert_eq!(LightingProbeMode::parse("nope"), None);
        let mut probe = LightingProbe::default();
        assert_eq!(probe.mode, LightingProbeMode::Full);
        probe.set(LightingProbeMode::SunOnly);
        assert_eq!(probe.mode, LightingProbeMode::SunOnly);
    }
}
