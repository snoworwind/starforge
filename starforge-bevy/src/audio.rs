//! 音效库 — Sonniss GDC 2026 素材（assets/audio/Sonniss.com-*.wav，运行时按需异步加载）。
//! 许可证存于 assets/licenses/sonniss_gdc2026_LICENSE.pdf。
//! 音量主控见 set_master_volume。

mod foley;
mod mix;

use bevy::audio::{AddAudioSource, AudioSource, PlaybackMode, PlaybackSettings};
use bevy::prelude::*;
use std::sync::Arc;
use std::time::Duration;

use crate::schedule::GameSet;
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

#[derive(Resource)]
pub struct Sfx {
    // 原有 12 音（保持调用点兼容）
    pub dig: Handle<AudioSource>,
    pub place: Handle<AudioSource>,
    pub break_block: Handle<AudioSource>,
    pub jump: Handle<AudioSource>,
    pub hurt: Handle<AudioSource>,
    pub pickup: Handle<AudioSource>,
    pub click: Handle<AudioSource>,
    pub craft: Handle<AudioSource>,
    pub jet: Handle<AudioSource>,
    pub laser_hit: Handle<AudioSource>,
    pub error: Handle<AudioSource>,
    pub alarm: Handle<AudioSource>,
    pub rain: Handle<AudioSource>,
    // 新增（JS audio.js 触发点补全）
    pub hover: Handle<AudioSource>,
    pub ui_open: Handle<AudioSource>,
    pub ui_close: Handle<AudioSource>,
    pub explosion: Handle<AudioSource>,
    pub engine_loop: Handle<AudioSource>,
    pub shoot: Handle<AudioSource>,
    pub scan: Handle<AudioSource>,
    pub research: Handle<AudioSource>,
    pub coin: Handle<AudioSource>,
    pub takeoff: Handle<AudioSource>,
    pub land_ship: Handle<AudioSource>,
    pub dock: Handle<AudioSource>,
    pub step: Handle<AudioSource>,
    pub land: Handle<AudioSource>,
    pub creature_die: Handle<AudioSource>,
    pub creature_hit: Handle<AudioSource>,
    pub open_chest: Handle<AudioSource>,
    pub insert: Handle<AudioSource>,
    pub pulse: Handle<AudioSource>,
    pub warp: Handle<AudioSource>,
}

impl Sfx {
    /// Load all SFX lazily at runtime via Bevy's `AssetServer` (avoids embedding ~47 MB of WAVs in the binary).
    pub fn load(asset_server: &AssetServer, volume: f32) -> Self {
        set_master_volume(volume);
        Self {
            dig: asset_server.load("audio/Sonniss.com-dig.wav"),
            place: asset_server.load("audio/Sonniss.com-place.wav"),
            break_block: asset_server.load("audio/Sonniss.com-break-block.wav"),
            jump: asset_server.load("audio/Sonniss.com-jump.wav"),
            hurt: asset_server.load("audio/Sonniss.com-hurt.wav"),
            pickup: asset_server.load("audio/Sonniss.com-pickup.wav"),
            click: asset_server.load("audio/Sonniss.com-click.wav"),
            craft: asset_server.load("audio/Sonniss.com-craft.wav"),
            // Jetpack uses the short hover texture; the ship keeps the
            // separate long engine loop below.
            jet: asset_server.load("audio/Sonniss.com-jet.wav"),
            laser_hit: asset_server.load("audio/Sonniss.com-laser-hit.wav"),
            error: asset_server.load("audio/Sonniss.com-error.wav"),
            alarm: asset_server.load("audio/Sonniss.com-alarm.wav"),
            rain: asset_server.load("audio/Sonniss.com-rain.wav"),
            hover: asset_server.load("audio/Sonniss.com-hover.wav"),
            ui_open: asset_server.load("audio/Sonniss.com-ui-open.wav"),
            ui_close: asset_server.load("audio/Sonniss.com-ui-close.wav"),
            explosion: asset_server.load("audio/Sonniss.com-explosion.wav"),
            engine_loop: asset_server.load("audio/Sonniss.com-engine-loop.wav"),
            shoot: asset_server.load("audio/Sonniss.com-shoot.wav"),
            scan: asset_server.load("audio/Sonniss.com-scan.wav"),
            research: asset_server.load("audio/Sonniss.com-research.wav"),
            coin: asset_server.load("audio/Sonniss.com-coin.wav"),
            takeoff: asset_server.load("audio/Sonniss.com-takeoff.wav"),
            land_ship: asset_server.load("audio/Sonniss.com-land-ship.wav"),
            dock: asset_server.load("audio/Sonniss.com-dock.wav"),
            // Keep the pre-Sonniss footstep asset for the player's ground steps.
            step: asset_server.load("audio/step.ogg"),
            land: asset_server.load("audio/Sonniss.com-land.wav"),
            creature_die: asset_server.load("audio/Sonniss.com-creature-die.wav"),
            creature_hit: asset_server.load("audio/Sonniss.com-creature-hit.wav"),
            open_chest: asset_server.load("audio/Sonniss.com-open-chest.wav"),
            insert: asset_server.load("audio/Sonniss.com-insert.wav"),
            pulse: asset_server.load("audio/Sonniss.com-pulse.wav"),
            warp: asset_server.load("audio/Sonniss.com-warp.wav"),
        }
    }

    /// Lightweight in-memory stub builder for headless unit tests.
    pub fn build(assets: &mut Assets<AudioSource>, volume: f32) -> Self {
        set_master_volume(volume);
        // Keep distinct asset IDs: the mixer routes and throttles by clip.
        let mut silent = || {
            assets.add(AudioSource {
                bytes: Arc::from(&[][..]),
            })
        };
        Self {
            dig: silent(),
            place: silent(),
            break_block: silent(),
            jump: silent(),
            hurt: silent(),
            pickup: silent(),
            click: silent(),
            craft: silent(),
            jet: silent(),
            laser_hit: silent(),
            error: silent(),
            alarm: silent(),
            rain: silent(),
            hover: silent(),
            ui_open: silent(),
            ui_close: silent(),
            explosion: silent(),
            engine_loop: silent(),
            shoot: silent(),
            scan: silent(),
            research: silent(),
            coin: silent(),
            takeoff: silent(),
            land_ship: silent(),
            dock: silent(),
            step: silent(),
            land: silent(),
            creature_die: silent(),
            creature_hit: silent(),
            open_chest: silent(),
            insert: silent(),
            pulse: silent(),
            warp: silent(),
        }
    }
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
pub struct LoopSound;

/// 启动一个循环音。
pub fn play_loop(commands: &mut Commands, handle: Handle<AudioSource>, volume: f32) -> Entity {
    commands
        .spawn((
            AudioPlayer(handle),
            Gain(unit_gain(volume)),
            PlaybackSettings {
                mode: PlaybackMode::Loop,
                volume: bevy::audio::Volume::Linear(unit_gain(volume) * master_volume()),
                ..default()
            },
            LoopSound,
            crate::InGame,
        ))
        .id()
}

/// Jetpack playback state: start at the beginning, then loop from 7 seconds.
#[derive(Component)]
pub struct JetSound {
    looped: bool,
}

pub fn play_jet(commands: &mut Commands, handle: Handle<AudioSource>, volume: f32) -> Entity {
    let volume = unit_gain(volume);
    commands
        .spawn((
            AudioPlayer(handle),
            Gain(volume),
            PlaybackSettings {
                mode: PlaybackMode::Once,
                volume: bevy::audio::Volume::Linear(volume * master_volume()),
                ..default()
            },
            JetSound { looped: false },
            crate::InGame,
        ))
        .id()
}

/// Switch a held jetpack from its intro into a loop beginning at 7 seconds.
pub fn advance_jet_sounds(
    mut commands: Commands,
    mut jets: Query<(Entity, &mut JetSound, &AudioSink, &mut PlaybackSettings)>,
) {
    for (entity, mut jet, sink, mut playback) in &mut jets {
        // Wait for actual playback, not the asset load or game clock. Bevy
        // only starts a new decoder on players *without* an existing sink.
        if jet.looped || (!sink.empty() && sink.position() < Duration::from_secs(7)) {
            continue;
        }
        jet.looped = true;
        playback.mode = PlaybackMode::Loop;
        playback.start_position = Some(Duration::from_secs(7));
        commands.entity(entity).remove::<AudioSink>();
    }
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
            Gain(unit_gain(volume)),
            Transform::from_translation(position),
            PlaybackSettings {
                mode: PlaybackMode::Loop,
                spatial: true,
                volume: bevy::audio::Volume::Linear(unit_gain(volume) * master_volume()),
                ..default()
            },
            LoopSound,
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

/// Audio plugin: SFX library + one-shot/loop cleanup + jetpack intro→loop.
pub struct GameAudioPlugin;

impl Plugin for GameAudioPlugin {
    fn build(&self, app: &mut App) {
        app.add_audio_source::<foley::ContactSound>()
            .init_resource::<mix::PendingSounds>()
            .init_resource::<foley::BrokenSurface>()
            .add_systems(Startup, (build_sfx, foley::build_contacts))
            .add_systems(Update, advance_jet_sounds.before(GameSet::GroundPlayer))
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
                (limit_one_shots, mix::balance_mix)
                    .chain()
                    .before(bevy::transform::TransformSystems::Propagate),
            );
    }
}
