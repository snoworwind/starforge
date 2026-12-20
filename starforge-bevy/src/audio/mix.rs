//! Admit requests before creating players. No entity, decoder or sink is
//! allocated for a discarded duplicate, even during a backlogged frame.

use bevy::audio::{PlaybackMode, Volume};
use bevy::prelude::*;

use super::foley::{BrokenSurface, Contacts};
use super::{SFX_PEAK, Sfx, master_volume, set_master_volume, unit_gain};
use crate::player::Player;
use crate::quests::{FlagEvent, PlacedEvent};
use crate::space::{FlightMode, ShipState};
use crate::ui::{Panel, UiState};
use crate::world::World as VoxelWorld;

const MAX_VOICES: usize = 24;
const MAX_ATTACKS: usize = 8;
const MAX_SAME: usize = 3;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
enum Priority {
    #[default]
    Detail,
    World,
    Local,
    Action,
    Warning,
}

impl Priority {
    fn for_clip(sfx: &Sfx, clip: &Handle<AudioSource>, spatial: bool) -> Self {
        if clip == &sfx.alarm || clip == &sfx.hurt || clip == &sfx.error {
            Self::Warning
        } else if spatial {
            Self::World
        } else if [
            &sfx.jump,
            &sfx.step,
            &sfx.land,
            &sfx.dig,
            &sfx.break_block,
            &sfx.place,
            &sfx.click,
            &sfx.shoot,
            &sfx.scan,
            &sfx.pulse,
            &sfx.warp,
            &sfx.dock,
        ]
        .contains(&clip)
        {
            Self::Action
        } else {
            Self::Local
        }
    }
}

#[derive(Component)]
pub(super) struct Gain(pub f32);

struct Request {
    clip: Handle<AudioSource>,
    position: Option<Vec3>,
    level: f32,
    pitch: f32,
    priority: Priority,
}

impl Request {
    // Approximate audibility for admission only. Rodio owns panning and final
    // distance attenuation. A distant impact must not steal a nearby hit.
    fn rank(&self, listener: Option<Vec3>) -> f32 {
        match self.position.zip(listener) {
            Some((point, origin)) => self.level / (1.0 + point.distance_squared(origin) / 400.0),
            None => self.level,
        }
    }

    fn compare(&self, other: &Self, listener: Option<Vec3>) -> std::cmp::Ordering {
        self.priority
            .cmp(&other.priority)
            .then_with(|| self.rank(listener).total_cmp(&other.rank(listener)))
    }

    fn duplicate(&self, other: &Self) -> bool {
        self.clip == other.clip
            && match (self.position, other.position) {
                (None, None) => true,
                (Some(a), Some(b)) => a.distance_squared(b) < 16.0,
                _ => false,
            }
    }
}

#[derive(Resource, Default)]
pub struct PendingSounds {
    requests: Vec<Request>,
    listener: Option<Vec3>,
}

/// Rank every request in a frame against one consistent camera position.
pub(super) fn snapshot_listener(
    listener: Query<&GlobalTransform, With<bevy::audio::SpatialListener>>,
    mut pending: ResMut<PendingSounds>,
) {
    pending.listener = listener.single().ok().map(GlobalTransform::translation);
}

impl PendingSounds {
    fn push(&mut self, next: Request) {
        let listener = self.listener;
        if let Some(old) = self.requests.iter_mut().find(|r| next.duplicate(r)) {
            if next.compare(old, listener).is_gt() {
                *old = next;
            }
        } else if self.requests.len() < MAX_VOICES {
            self.requests.push(next);
        } else if let Some(weakest) = self
            .requests
            .iter_mut()
            .min_by(|a, b| a.compare(b, listener))
            && next.compare(weakest, listener).is_gt()
        {
            *weakest = next;
        }
    }

    /// Flight controllers still emit the legacy jump/laser cues. Replace
    /// only a matching local cue at a mode edge; never stack a second hit.
    fn flight_edge(&mut self, previous: FlightMode, current: FlightMode, sfx: &Sfx) {
        let (old, new) = match (previous, current) {
            (FlightMode::Seated, FlightMode::Atmo) => (&sfx.laser_hit, &sfx.takeoff),
            (FlightMode::AtmoLand, FlightMode::Seated) => (&sfx.jump, &sfx.land_ship),
            (FlightMode::Space, FlightMode::Warping) => (&sfx.laser_hit, &sfx.warp),
            _ => return,
        };
        if let Some(request) = self
            .requests
            .iter_mut()
            .find(|r| r.position.is_none() && &r.clip == old)
        {
            request.clip = new.clone();
            request.priority = Priority::Action;
        }
    }
}

/// The panel hotkeys may already have requested a plain click. Upgrade
/// that request once and give mouse-only transitions the same feedback.
pub(super) fn panel_cues(
    state: Res<State<crate::GameState>>,
    ui: Res<UiState>,
    sfx: Res<Sfx>,
    machines: Query<&crate::factory::Machine>,
    mut previous: Local<Panel>,
    mut pending: ResMut<PendingSounds>,
) {
    if *state.get() != crate::GameState::Playing {
        *previous = Panel::None;
        return;
    }
    if *previous == ui.panel {
        return;
    }
    *previous = ui.panel;
    let (clip, level) = match ui.panel {
        Panel::None => (&sfx.ui_close, 0.32),
        Panel::Machine(e)
            if machines
                .get(e)
                .is_ok_and(|m| m.kind == crate::factory::MachineKind::Chest) =>
        {
            (&sfx.open_chest, 0.48)
        }
        _ => (&sfx.ui_open, 0.39),
    };
    pending
        .requests
        .retain(|r| r.position.is_some() || r.clip != sfx.click);
    pending.push(Request {
        clip: clip.clone(),
        position: None,
        level,
        pitch: 1.0,
        priority: Priority::Action,
    });
}

pub(super) fn queue(
    commands: &mut Commands,
    clip: Handle<AudioSource>,
    position: Option<Vec3>,
    volume: f32,
    pitch: Option<f32>,
) {
    let level = unit_gain(volume);
    if level <= 0.0 || position.is_some_and(|p| !p.is_finite()) {
        return;
    }
    let pitch = pitch
        .filter(|p| p.is_finite())
        .unwrap_or(1.0)
        .clamp(0.5, 2.0);
    commands.queue(move |world: &mut World| {
        let priority = world.get_resource::<Sfx>().map_or(Priority::Local, |sfx| {
            Priority::for_clip(sfx, &clip, position.is_some())
        });
        world.get_resource_or_init::<PendingSounds>().push(Request {
            clip,
            position,
            level,
            pitch,
            priority,
        });
    });
}

/// PlaybackMode::Despawn normally releases a voice. The watchdog also
/// recovers slots if an asset never loads or the device is unavailable.
#[derive(Component, Clone, Copy, Default)]
pub struct OneShotSound {
    age: f32,
    source: Option<AssetId<AudioSource>>,
    position: Option<Vec3>,
    priority: Priority,
}

impl OneShotSound {
    fn from_request(request: &Request) -> Self {
        Self {
            age: 0.0,
            source: Some(request.clip.id()),
            position: request.position,
            priority: request.priority,
        }
    }

    /// Rate-limit across frame boundaries. A new hit may replace the oldest
    /// tail of a cue after its attack has played.
    fn admit(self, voices: &mut Vec<(Entity, Self)>, commands: &mut Commands) -> bool {
        let mut same = 0;
        let mut oldest = None;
        let mut oldest_age = 0.0;
        let cooldown = if self.position.is_some() {
            0.045
        } else {
            0.065
        };
        for (index, (_, other)) in voices.iter().enumerate() {
            if self.source != other.source || self.position.is_some() != other.position.is_some() {
                continue;
            }
            if other.age < cooldown
                && self
                    .position
                    .zip(other.position)
                    .is_none_or(|(a, b)| a.distance_squared(b) < 16.0)
            {
                return false;
            }
            same += 1;
            if other.age > oldest_age {
                oldest = Some(index);
                oldest_age = other.age;
            }
        }
        let victim = if same >= MAX_SAME {
            oldest
        } else if voices.len() >= MAX_VOICES {
            voices
                .iter()
                .enumerate()
                .filter(|(_, (_, v))| v.priority < self.priority)
                .min_by(|(_, (_, a)), (_, (_, b))| {
                    a.priority
                        .cmp(&b.priority)
                        .then_with(|| b.age.total_cmp(&a.age))
                })
                .map(|(index, _)| index)
        } else {
            return true;
        };
        if let Some(index) = victim {
            commands.entity(voices.swap_remove(index).0).despawn();
            true
        } else {
            false
        }
    }
}

pub fn limit_one_shots(
    time: Res<Time>,
    mut commands: Commands,
    mut sounds: Query<(Entity, &mut OneShotSound)>,
    mut active: Local<Vec<(Entity, OneShotSound)>>,
    mut pending: ResMut<PendingSounds>,
    mut variation: Local<u32>,
    sfx: Res<Sfx>,
    contacts: Res<Contacts>,
    broken: Res<BrokenSurface>,
    players: Query<&Player>,
    world: Option<Res<VoxelWorld>>,
    mode: Option<Res<FlightMode>>,
    placed: Option<Res<Messages<PlacedEvent>>>,
    flags: Option<Res<Messages<FlagEvent>>>,
    mut previous_mode: Local<Option<FlightMode>>,
) {
    active.clear();
    for (entity, mut voice) in &mut sounds {
        voice.age += time.delta_secs();
        if voice.age >= 8.0 || active.len() >= MAX_VOICES {
            commands.entity(entity).despawn();
        } else {
            active.push((entity, *voice));
        }
    }
    if let Some(&mode) = mode.as_deref() {
        if let Some(previous) = previous_mode.replace(mode) {
            pending.flight_edge(previous, mode, &sfx);
        }
        if mode == FlightMode::Station
            && flags.as_deref().is_some_and(|events| {
                events
                    .iter_current_update_messages()
                    .any(|ev| ev.flag == "docked")
            })
        {
            pending.push(Request {
                clip: sfx.dock.clone(),
                position: None,
                level: 0.58,
                pitch: 1.0,
                priority: Priority::Action,
            });
        }
    }
    if pending.requests.is_empty() {
        return;
    }
    let placed = placed
        .as_deref()
        .and_then(|events| events.iter_current_update_messages().next())
        .map(|event| crate::data::block_by_key(&event.block).id);
    let player = players
        .single()
        .ok()
        .filter(|_| mode.as_deref().is_none_or(|m| *m == FlightMode::Planet));
    let listener = pending.listener;
    pending
        .requests
        .sort_unstable_by(|a, b| b.compare(a, listener));
    let mut attacks = 0;
    for request in pending.requests.drain(..) {
        if attacks >= MAX_ATTACKS {
            break;
        }
        let voice = OneShotSound::from_request(&request);
        if !voice.admit(&mut active, &mut commands) {
            continue;
        }
        let mut speed = request.pitch;
        let mut level = request.level;
        if voice.position.is_none()
            && attacks + 1 < MAX_ATTACKS
            && active.len() + 1 < MAX_VOICES
            && let Some(player) = player
            && let Some(accent) = contacts.accent(
                &sfx,
                &request.clip,
                player,
                world.as_deref(),
                &broken,
                placed,
                [0.74, -0.58, 0.3, -0.9, 0.96, -0.2][*variation as usize % 6],
            )
        {
            *variation = variation.wrapping_add(1);
            speed *= accent.base_pitch;
            level *= 0.84;
            let detail = OneShotSound::default();
            let entity = commands
                .spawn((
                    AudioPlayer(accent.clip),
                    detail,
                    Gain(request.level * accent.level),
                    PlaybackSettings {
                        mode: PlaybackMode::Despawn,
                        speed: accent.speed,
                        ..default()
                    },
                ))
                .id();
            active.push((entity, detail));
            attacks += 1;
        }
        let mut entity = commands.spawn((
            AudioPlayer(request.clip),
            voice,
            Gain(level),
            PlaybackSettings {
                mode: PlaybackMode::Despawn,
                spatial: voice.position.is_some(),
                speed: speed.clamp(0.5, 2.0),
                ..default()
            },
        ));
        if let Some(position) = request.position {
            entity.insert(Transform::from_translation(position));
        }
        active.push((entity.id(), voice));
        attacks += 1;
    }
}

/// Attack immediately, release over 180ms. The linear sum bounds even
/// coherent sources and does not count looping beds as disposable voices.
fn bus_gain(previous: f32, total: f32, dt: f32) -> f32 {
    let target = SFX_PEAK / total.max(SFX_PEAK);
    if target <= previous || previous == 0.0 {
        target
    } else {
        previous + (target - previous) * (1.0 - (-dt / 0.18).exp())
    }
}

/// Smooth RPM and gain changes on the live sink. This keeps the turbine's
/// phase continuous while accelerating, even at the atmosphere handoff.
fn approach(current: f32, target: f32, dt: f32, time_constant: f32) -> f32 {
    if (current - target).abs() < 0.0001 {
        target
    } else {
        current + (target - current) * (1.0 - (-dt / time_constant).exp())
    }
}

fn engine_settings(speed: f32, pulsing: bool) -> (f32, f32) {
    let throttle = unit_gain(speed.abs() / crate::space::BOOST_SPEED).sqrt();
    let boost = if pulsing { 0.17 } else { 0.0 };
    (
        0.79 + 0.43 * throttle + boost,
        0.39 + 0.36 * throttle + boost,
    )
}

pub(super) fn animate_loops(
    time: Res<Time>,
    settings: Res<crate::save::Settings>,
    sfx: Res<Sfx>,
    ship: Option<Res<ShipState>>,
    players: Query<&Player>,
    ambience: Option<Res<crate::music::AmbienceManager>>,
    mut loops: Query<(
        &AudioPlayer,
        &super::LoopSound,
        &mut Gain,
        &mut PlaybackSettings,
        Option<&AudioSink>,
        Option<&SpatialAudioSink>,
    )>,
) {
    let dt = time.delta_secs();
    for (clip, base, mut gain, mut playback, sink, spatial) in &mut loops {
        let (speed, target, response) = if clip.0 == sfx.rain {
            let sheltered = ambience.as_deref().is_some_and(|a| {
                a.underground || a.kind == crate::music::ambience::AmbienceKind::Submerged
            });
            let rain = unit_gain(settings.ambience_volume);
            (1.0, rain * if sheltered { 0.12 } else { 1.0 }, 0.19)
        } else if clip.0 == sfx.engine_loop
            && let Some(ship) = ship.as_deref()
        {
            let (speed, target) = engine_settings(ship.speed, ship.pulsing);
            (speed, target, 0.14)
        } else if clip.0 == sfx.jet
            && let Ok(player) = players.single()
        {
            let lift = unit_gain(player.vel.y / 8.5);
            (0.92 + 0.25 * lift, 0.66 + 0.15 * lift, 0.047)
        } else {
            (1.0, 0.7, 0.07)
        };
        gain.0 = if target == 0.0 {
            0.0
        } else {
            approach(gain.0, target * base.level, dt, response)
        };
        let speed = approach(playback.speed, speed, dt, response);
        if playback.speed != speed {
            playback.speed = speed;
            if let Some(sink) = sink {
                sink.set_speed(speed);
            }
            if let Some(sink) = spatial {
                sink.set_speed(speed);
            }
        }
    }
}

pub(super) fn balance_mix(
    time: Res<Time>,
    settings: Res<crate::save::Settings>,
    mut scale: Local<f32>,
    mut voices: Query<(
        &Gain,
        Option<&OneShotSound>,
        &mut PlaybackSettings,
        Option<&mut AudioSink>,
        Option<&mut SpatialAudioSink>,
    )>,
) {
    if settings.is_changed() {
        set_master_volume(settings.volume);
    }
    let master = master_volume();
    let level = |gain: &Gain, voice: Option<&OneShotSound>| {
        if let Some(voice) = voice {
            let tail = ((voice.age - 0.28) * 1.9).clamp(0.0, 0.78);
            let weight = match voice.priority {
                Priority::World => 0.54,
                Priority::Warning => 1.12,
                _ => 1.0,
            };
            gain.0 * weight * (1.0 - tail)
        } else {
            gain.0
        }
    };
    let total = voices
        .iter()
        .map(|(gain, voice, ..)| level(gain, voice))
        .sum();
    *scale = bus_gain(*scale, total, time.delta_secs());
    for (gain, voice, mut playback, sink, spatial) in &mut voices {
        let volume = Volume::Linear(level(gain, voice) * *scale * master);
        if playback.volume == volume {
            continue;
        }
        playback.volume = volume;
        if let Some(mut sink) = sink {
            sink.set_volume(volume);
        }
        if let Some(mut sink) = spatial {
            sink.set_volume(volume);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::foley::{ContactSound, build_contacts};
    use crate::audio::{AMBIENCE_PEAK, MUSIC_PEAK, play, play_spatial};

    #[test]
    fn close_spatial_hits_survive_a_full_queue() {
        let sfx = Sfx::build(&mut Assets::default(), 1.0);
        let origin = Vec3::splat(500.0);
        let mut pending = PendingSounds {
            listener: Some(origin),
            ..default()
        };
        let hit = |point, level| Request {
            clip: sfx.laser_hit.clone(),
            position: Some(point),
            level,
            pitch: 1.0,
            priority: Priority::World,
        };
        for i in 0..MAX_VOICES {
            pending.push(hit(Vec3::X * (5 * i) as f32, 0.9));
        }
        pending.push(hit(origin, 0.2));
        assert_eq!(pending.requests.len(), MAX_VOICES);
        assert!(pending.requests.iter().any(|r| r.position == Some(origin)));
    }

    #[test]
    fn engine_pitch_tracks_throttle_and_slews_independently_of_frame_rate() {
        let drift = engine_settings(0.0, false);
        let cruise = engine_settings(crate::space::MAX_SPEED, false);
        let pulse = engine_settings(crate::space::PULSE_SPEED, true);
        assert!(drift.0 < cruise.0 && cruise.0 < pulse.0);
        assert!(drift.1 < cruise.1 && cruise.1 < pulse.1);
        assert_eq!(engine_settings(f32::NAN, false), drift);
        let full = approach(drift.0, pulse.0, 0.1, 0.14);
        let half = approach(drift.0, pulse.0, 0.05, 0.14);
        assert!(drift.0 < half && half < full && full < pulse.0);
        assert!((full - approach(half, pulse.0, 0.05, 0.14)).abs() < 1e-6);
    }

    #[test]
    fn panel_edges_upgrade_clicks_and_leave_held_panels_silent() {
        let mut app = App::new();
        let sfx = Sfx::build(&mut Assets::default(), 1.0);
        let click = sfx.click.clone();
        let open = sfx.ui_open.clone();
        let close = sfx.ui_close.clone();
        let chest = sfx.open_chest.clone();
        app.insert_resource(sfx)
            .insert_resource(State::new(crate::GameState::Playing))
            .init_resource::<UiState>()
            .init_resource::<PendingSounds>()
            .add_systems(PostUpdate, panel_cues);
        let machine = app
            .world_mut()
            .spawn(crate::factory::Machine {
                pos: [0; 3],
                kind: crate::factory::MachineKind::Chest,
                dir: 0,
                active: false,
            })
            .id();
        for (panel, expected) in [
            (Panel::Inventory, open),
            (Panel::None, close),
            (Panel::Machine(machine), chest),
        ] {
            let world = app.world_mut();
            world.resource_mut::<UiState>().panel = panel;
            play(&mut world.commands(), click.clone(), 0.45, None);
            world.flush();
            app.update();
            let mut pending = app.world_mut().resource_mut::<PendingSounds>();
            assert_eq!(pending.requests.len(), 1);
            assert_eq!(pending.requests.pop().unwrap().clip, expected);
            app.update();
            assert!(app.world().resource::<PendingSounds>().requests.is_empty());
        }
    }

    #[test]
    fn peak_budget_attacks_immediately_and_recovers_smoothly() {
        let hot = bus_gain(1.0, 12.0, 0.016);
        assert!((12.0 * hot - SFX_PEAK).abs() < 1e-6);
        assert!(12.0 * hot + MUSIC_PEAK + AMBIENCE_PEAK < 1.0);
        let released = bus_gain(hot, 0.24, 0.016);
        assert!(released > hot && released < 0.2);
        assert_eq!(unit_gain(f32::NAN), 0.0);
        assert_eq!(unit_gain(2.0), 1.0);
    }

    #[test]
    fn flight_edges_replace_only_the_local_placeholder() {
        let sfx = Sfx::build(&mut Assets::default(), 1.0);
        let mut pending = PendingSounds::default();
        for position in [Some(Vec3::X), None] {
            pending.push(Request {
                clip: sfx.laser_hit.clone(),
                position,
                level: 0.6,
                pitch: 1.0,
                priority: Priority::Local,
            });
        }
        pending.flight_edge(FlightMode::Space, FlightMode::Warping, &sfx);
        assert_eq!(pending.requests.len(), 2);
        assert_eq!(pending.requests[0].clip, sfx.laser_hit);
        assert_eq!(pending.requests[1].clip, sfx.warp);
    }

    #[test]
    fn burst_is_bounded_before_playback_and_warning_survives() {
        let mut app = App::new();
        let mut assets = Assets::<AudioSource>::default();
        let sfx = Sfx::build(&mut assets, 1.0);
        let warning = sfx.alarm.clone();
        let mut time = Time::<()>::default();
        time.advance_by(std::time::Duration::from_millis(16));
        app.insert_resource(time)
            .insert_resource(sfx)
            .init_resource::<crate::save::Settings>()
            .init_resource::<Assets<ContactSound>>()
            .init_resource::<BrokenSurface>()
            .init_resource::<PendingSounds>()
            .add_systems(Startup, build_contacts)
            .add_systems(PostUpdate, (limit_one_shots, balance_mix).chain());
        let clips: Vec<_> = (0..64)
            .map(|_| {
                assets.add(AudioSource {
                    bytes: std::sync::Arc::from(&[][..]),
                })
            })
            .collect();
        {
            let mut commands = app.world_mut().commands();
            for clip in clips {
                play_spatial(&mut commands, clip, Vec3::ONE, 0.7, None);
            }
            for _ in 0..32 {
                play(&mut commands, warning.clone(), 0.8, Some(f32::NAN));
            }
        }
        app.world_mut().flush();
        assert_eq!(
            app.world().resource::<PendingSounds>().requests.len(),
            MAX_VOICES
        );
        app.update();
        {
            let world = app.world_mut();
            let mut query = world.query::<(&OneShotSound, &PlaybackSettings)>();
            assert_eq!(query.iter(world).count(), MAX_ATTACKS);
            assert_eq!(
                query
                    .iter(world)
                    .filter(|(v, _)| v.source == Some(warning.id()))
                    .count(),
                1
            );
            let sum: f32 = query.iter(world).map(|(_, p)| p.volume.to_linear()).sum();
            assert!(sum <= SFX_PEAK + 1e-6);
            assert!(query.iter(world).all(|(_, p)| p.speed.is_finite()));
            play(&mut world.commands(), warning.clone(), 0.8, None);
            world.flush();
        }
        app.update();
        let world = app.world_mut();
        let mut query = world.query::<&OneShotSound>();
        assert_eq!(
            query
                .iter(world)
                .filter(|v| v.source == Some(warning.id()))
                .count(),
            1
        );
    }
}
