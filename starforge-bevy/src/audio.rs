//! Original short cues and continuous beds, rendered by tools/synthesize_audio.py.
//! Bevy loads the bank asynchronously. Material accents are synthesized once at startup.

mod foley;
mod mix;

use bevy::audio::{AddAudioSource, AudioSource, PlaybackMode, PlaybackSettings};
use bevy::prelude::*;
use std::sync::Arc;

use mix::Gain;
pub use mix::limit_one_shots;

// Independent Bevy players are summed by the device mixer. Reserve headroom
// for each bus, even at full master / music / ambience settings.
pub(crate) const MUSIC_PEAK: f32 = 0.34;
pub(crate) const AMBIENCE_PEAK: f32 = 0.16;
const SFX_PEAK: f32 = 0.48;

pub(crate) fn unit_gain(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// 主音量（0..1），f32 位存储以支持原子读写。
static MASTER_VOL: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0x3F80_0000);

pub fn set_master_volume(v: f32) {
    MASTER_VOL.store(unit_gain(v).to_bits(), std::sync::atomic::Ordering::Relaxed);
}

pub fn master_volume() -> f32 {
    f32::from_bits(MASTER_VOL.load(std::sync::atomic::Ordering::Relaxed))
}

// Use a single registry for the asset audit, playback handles and headless tests.
macro_rules! sound_bank {
    ($($cue:ident => $path:literal,)+) => {
        pub(crate) const SFX_PATHS: &[&str] = &[$($path,)+];

        #[derive(Resource)]
        pub struct Sfx {
            $(pub $cue: Handle<AudioSource>,)+
        }

        impl Sfx {
            fn from_bank(mut load: impl FnMut(&'static str) -> Handle<AudioSource>) -> Self {
                Self { $($cue: load($path),)+ }
            }

            pub fn load(asset_server: &AssetServer, volume: f32) -> Self {
                set_master_volume(volume);
                Self::from_bank(|path| asset_server.load(path))
            }

            /// Give each test clip a distinct ID for routing and voice limits.
            pub fn build(assets: &mut Assets<AudioSource>, volume: f32) -> Self {
                set_master_volume(volume);
                Self::from_bank(|_| assets.add(AudioSource { bytes: Arc::from(&[][..]) }))
            }
        }
    };
}

sound_bank! {
    alarm => "audio/alarm.wav",
    break_block => "audio/break-block.wav",
    click => "audio/click.wav",
    coin => "audio/coin.wav",
    craft => "audio/craft.wav",
    creature_die => "audio/creature-die.wav",
    creature_hit => "audio/creature-hit.wav",
    dig => "audio/dig.wav",
    dock => "audio/dock.wav",
    engine_loop => "audio/engine-loop.wav",
    error => "audio/error.wav",
    explosion => "audio/explosion.wav",
    hover => "audio/hover.wav",
    hurt => "audio/hurt.wav",
    insert => "audio/insert.wav",
    jet => "audio/jet.wav",
    jump => "audio/jump.wav",
    land => "audio/land.wav",
    land_ship => "audio/land-ship.wav",
    laser_hit => "audio/laser-hit.wav",
    open_chest => "audio/open-chest.wav",
    pickup => "audio/pickup.wav",
    place => "audio/place.wav",
    pulse => "audio/pulse.wav",
    rain => "audio/rain.wav",
    research => "audio/research.wav",
    scan => "audio/scan.wav",
    shoot => "audio/shoot.wav",
    step => "audio/step.wav",
    takeoff => "audio/takeoff.wav",
    ui_close => "audio/ui-close.wav",
    ui_open => "audio/ui-open.wav",
    warp => "audio/warp.wav",
}

/// Retain the original component path for callers.
pub type OneShotSound = mix::OneShotSound;

/// Play a one-shot sound（音量受主音量缩放）。
pub fn play(commands: &mut Commands, handle: Handle<AudioSource>, volume: f32, pitch: Option<f32>) {
    mix::queue(commands, handle, None, volume, pitch);
}

/// Play a one-shot sound from a world-space position.
///
/// This is intentionally separate from [`play`]: UI and player-local sounds
/// should stay centered, while combat, wildlife, and station sounds should
/// pan according to their position relative to the camera listener.
pub fn play_spatial(
    commands: &mut Commands,
    handle: Handle<AudioSource>,
    position: Vec3,
    volume: f32,
    pitch: Option<f32>,
) {
    mix::queue(commands, handle, Some(position), volume, pitch);
}

/// 循环音实体（despawn 即停）。
#[derive(Component)]
pub struct LoopSound {
    level: f32,
}

/// 启动一个循环音。
pub fn play_loop(commands: &mut Commands, handle: Handle<AudioSource>, volume: f32) -> Entity {
    commands
        .spawn((
            AudioPlayer(handle),
            Gain(0.0),
            PlaybackSettings {
                mode: PlaybackMode::Loop,
                volume: bevy::audio::Volume::Linear(0.0),
                ..default()
            },
            LoopSound {
                level: unit_gain(volume),
            },
            crate::InGame,
        ))
        .id()
}

/// Jet, rain and engine loops start directly on a seamless PCM boundary.
#[derive(Component)]
pub struct JetSound;

pub fn play_jet(commands: &mut Commands, handle: Handle<AudioSource>, volume: f32) -> Entity {
    let entity = play_loop(commands, handle, volume);
    commands.entity(entity).insert(JetSound);
    entity
}

/// Start a looping sound at a world-space position.
pub fn play_loop_spatial(
    commands: &mut Commands,
    handle: Handle<AudioSource>,
    position: Vec3,
    volume: f32,
) -> Entity {
    commands
        .spawn((
            AudioPlayer(handle),
            Gain(0.0),
            Transform::from_translation(position),
            PlaybackSettings {
                mode: PlaybackMode::Loop,
                spatial: true,
                volume: bevy::audio::Volume::Linear(0.0),
                ..default()
            },
            LoopSound {
                level: unit_gain(volume),
            },
            crate::InGame,
        ))
        .id()
}

/// Builds the SFX library once at startup from the settings volume.
fn build_sfx(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    settings: Res<crate::save::Settings>,
) {
    commands.insert_resource(Sfx::load(&asset_server, settings.volume));
}

/// SFX library, contact layers and voice management.
pub struct GameAudioPlugin;

impl Plugin for GameAudioPlugin {
    fn build(&self, app: &mut App) {
        app.add_audio_source::<foley::ContactSound>()
            .init_resource::<mix::PendingSounds>()
            .init_resource::<foley::BrokenSurface>()
            .add_systems(Startup, (build_sfx, foley::build_contacts))
            .add_systems(First, mix::snapshot_listener)
            .add_systems(
                Update,
                foley::capture_break
                    .after(crate::player::mining_system)
                    .before(crate::player::break_system),
            )
            // All gameplay/UI commands have flushed, but Bevy has not yet
            // created sinks or propagated new spatial emitter transforms.
            .add_systems(
                PostUpdate,
                (
                    mix::panel_cues,
                    limit_one_shots,
                    mix::animate_loops,
                    mix::balance_mix,
                )
                    .chain()
                    .before(bevy::transform::TransformSystems::Propagate),
            );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rodio::Source;

    #[test]
    fn shipped_bank_decodes_with_the_game_decoder() {
        let assets = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
        let mut names = std::collections::HashSet::new();
        for &path in SFX_PATHS {
            assert!(names.insert(path), "Duplicate sound: {path}");
            let bytes = std::fs::read(assets.join(path)).unwrap_or_else(|e| panic!("{path}: {e}"));
            let source = AudioSource {
                bytes: bytes.into(),
            };
            let decoder = source.decoder();
            let looping = matches!(
                path,
                "audio/rain.wav" | "audio/jet.wav" | "audio/engine-loop.wav"
            );
            assert_eq!(decoder.sample_rate().get(), 32_000, "{path}");
            assert_eq!(
                decoder.channels().get(),
                if looping { 2 } else { 1 },
                "{path}"
            );
            let mut peak = 0.0_f32;
            for sample in decoder {
                assert!(sample.is_finite(), "{path}");
                peak = peak.max(sample.abs());
            }
            assert!((0.4..0.88).contains(&peak), "{path} peak {peak}");
        }
        assert_eq!(names.len(), 33);
    }
}
