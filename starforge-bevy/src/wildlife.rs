//! Wildlife behaviour pass layered on top of the base creature system:
//! herd cohesion, night resting, startle reactions, distance-based
//! vocalizations and footstep dust. The base system owns locomotion; this one
//! only nudges velocity and presentation so both stay deterministic.

use bevy::prelude::*;

use crate::creatures::Creature;
use crate::particles::{EmitOptions, ParticleStyle, ParticleSystem};
use crate::player::Player;
use crate::schedule::GameState;

pub const HERD_RADIUS: f32 = 14.0;
pub const STARTLE_RADIUS: f32 = 5.5;
pub const WAKE_DISTANCE: f32 = 8.0;

/// One creature's steering contribution from its nearest same-species
/// neighbour. Separated for testability.
pub fn cohesion_steer(self_pos: Vec3, neighbour: Vec3, strength: f32) -> Vec3 {
    let offset = neighbour - self_pos;
    let distance = offset.length_squared();
    if !(0.000001..=HERD_RADIUS * HERD_RADIUS).contains(&distance) {
        return Vec3::ZERO;
    }
    let d = distance.sqrt();
    // Gentle separation within body length, space to graze in the middle,
    // reunion at long range. Never pull two animals into the same point.
    let gain = ((d - 2.4) / 1.6).clamp(-2., 1.);
    offset * (strength * gain / d)
}

fn timid(kind: &str) -> bool {
    matches!(kind, "manta" | "blob" | "ibis" | "aurora" | "strider")
}

fn alarm(kind: &str, distance_sq: f32, speed_sq: f32, quiet: bool, hurt: bool) -> bool {
    let radius = if speed_sq > 5.5 * 5.5 {
        STARTLE_RADIUS
    } else if !timid(kind) {
        0.
    } else if quiet {
        1.55
    } else {
        4.
    };
    (hurt && timid(kind)) || distance_sq < radius * radius
}

pub(crate) struct Neighbour {
    entity: Entity,
    position: Vec3,
    kind: &'static str,
    alarm: bool,
}

/// Should a passive creature be resting at this time of day?
pub fn rests_at(night: f32, distance: f32) -> bool {
    night > 0.7 && distance > WAKE_DISTANCE
}

/// Vocal pitch per species: gives each animal a recognizable voice.
pub fn species_voice(kind: &str) -> (f32, f32) {
    match kind {
        "ibis" => (1.51, 1.79),
        "embercat" => (0.55, 0.77),
        "aurora" => (1.08, 1.22),
        "ram" => (0.63, 0.8),
        "halite" => (1.03, 1.12),
        "skiff" => (0.84, 0.98),
        "strider" => (0.72, 0.9),
        "hopper" => (1.25, 1.5),
        "crab" => (0.83, 1.04),
        "beetle" => (0.66, 0.81),
        "manta" => (1.08, 1.28),
        "blob" => (0.92, 1.15),
        "sentinel" => (0.62, 0.69),
        _ => (0.8, 1.1),
    }
}

/// Gameplay-facing state shared with other modules (used by the frontier
/// ecology surveys to know which species live nearby).
#[derive(Resource, Default)]
pub struct WildlifeState {
    pub near_species: Vec<&'static str>,
    pub scan_timer: f32,
}

#[allow(clippy::too_many_arguments)]
pub fn wildlife_system(
    time: Res<Time>,
    day: Option<Res<crate::visual::CelestialLighting>>,
    mut state: ResMut<WildlifeState>,
    player: Query<&Player>,
    mut creatures: Query<(Entity, &mut Creature, &mut Transform)>,
    mut fx: ParticleSystem,
    mut positions: Local<Vec<Neighbour>>,
    mode: Res<crate::space::FlightMode>,
) {
    let Ok(player) = player.single() else { return };
    let dt = time.delta_secs().clamp(0.0, 0.1);
    let night = day.as_deref().map(|day| 1.0 - day.daylight).unwrap_or(0.0);

    let on_foot = !player.dead && *mode == crate::space::FlightMode::Planet;
    let player_pos = player.pos.as_vec3();
    let speed_sq = player.vel.xz().length_squared();
    // Snapshot only direct threats. Secondary alarms must never bounce
    // between neighbours and keep a settled herd scared forever.
    positions.clear();
    positions.extend(
        creatures
            .iter()
            .filter(|(_, c, t)| {
                c.hp > 0.0
                    && !c.fading
                    && t.translation.distance_squared(player.pos.as_vec3())
                        <= (56.0 + HERD_RADIUS).powi(2)
            })
            .map(|(e, c, t)| Neighbour {
                entity: e,
                position: t.translation,
                kind: c.kind,
                alarm: on_foot
                    && c.speed > 0.
                    && alarm(
                        c.kind,
                        t.translation.distance_squared(player_pos),
                        speed_sq,
                        player.precision_walk,
                        c.hit_t > 0.,
                    ),
            }),
    );

    state.scan_timer -= dt;
    if state.scan_timer <= 0.0 {
        state.scan_timer = 1.5;
        state.near_species.clear();
        for n in positions.iter() {
            if n.position.distance_squared(player_pos) < 40.0 * 40.0
                && !state.near_species.contains(&n.kind)
            {
                state.near_species.push(n.kind);
            }
        }
    }

    for (entity, mut creature, mut transform) in &mut creatures {
        if creature.hp <= 0.0 || creature.fading {
            continue;
        }
        let distance = transform.translation.distance(player.pos.as_vec3());
        // Only simulate behaviours near the player; distant herds keep their
        // base wander without per-frame cost.
        if distance > 56.0 {
            continue;
        }
        if creature.kind == "sentinel" || creature.speed <= 0. {
            continue;
        }
        let passive = timid(creature.kind);
        let fleeing = passive || creature.aggro_t <= 0.;
        let mut alarmed = false;
        let mut pull = Vec3::ZERO;
        let mut count = 0;
        for other in positions.iter().filter(|n| n.kind == creature.kind) {
            let d2 = transform.translation.distance_squared(other.position);
            if d2 > HERD_RADIUS * HERD_RADIUS {
                continue;
            }
            if other.alarm && (other.entity == entity || passive && d2 < 81.) {
                alarmed = true;
            }
            if other.entity != entity {
                pull += cohesion_steer(transform.translation, other.position, 1.);
                count += 1;
            }
        }
        if !fleeing || !on_foot {
            creature.startled = 0.;
        } else if alarmed {
            if creature.startled <= 0.
                && creature.grounded
                && matches!(creature.kind, "aurora" | "hopper")
            {
                creature.vel.y = 4.6;
                creature.grounded = false;
            }
            creature.startled = if passive { 1.65 } else { 0.85 };
        } else {
            creature.startled = (creature.startled - dt).max(0.);
        }

        if creature.startled > 0. {
            let away = transform.translation - player_pos;
            let desired = Vec3::new(away.x, 0., away.z).normalize_or(creature.dir);
            creature.walking = true;
            creature.dir = desired;
            creature.ai_t = creature.startled;
            let pace = creature.speed * (1. + 0.83 * creature.startled.min(1.));
            creature.vel.x = desired.x * pace;
            creature.vel.z = desired.z * pace;
        } else if passive
            && creature.aggro_t <= 0.
            && on_foot
            && player.precision_walk
            && distance < 5.
        {
            // Precision walking lets a surveyor watch wildlife at close range.
            let face = player_pos - transform.translation;
            creature.dir = Vec3::new(face.x, 0., face.z).normalize_or(creature.dir);
            creature.walking = false;
            creature.ai_t = 0.4;
            creature.vel.x = 0.;
            creature.vel.z = 0.;
        } else if passive && creature.aggro_t <= 0. && rests_at(night, distance) {
            creature.walking = false;
            creature.vel.x = 0.;
            creature.vel.z = 0.;
            creature.ai_t = 0.25;
        } else if creature.walking && count > 0 && creature.aggro_t <= 0. {
            let pace = creature.vel.xz().length().min(creature.speed * 2.2);
            let steering = pull.xz() / count as f32;
            let direction =
                (creature.vel.xz().normalize_or_zero() + steering * dt * 1.7).normalize_or_zero();
            creature.vel.x = direction.x * pace;
            creature.vel.z = direction.y * pace;
        }

        // ---------- Footstep dust ----------
        let horizontal_speed = Vec2::new(creature.vel.x, creature.vel.z).length();
        if creature.grounded
            && creature.walking
            && horizontal_speed > 0.25
            && distance < 28.
            && !matches!(creature.kind, "skiff" | "manta")
        {
            // anim_t is distance travelled. Faster creatures leave more
            // frequent tracks, with a longer pace for the tall strider.
            let stride = match creature.kind {
                "strider" | "hopper" => 1.12,
                _ => 0.72,
            };
            if creature.anim_t % stride < dt * horizontal_speed {
                let dust = match creature.kind {
                    "crab" | "beetle" => ParticleStyle::Sand,
                    "blob" | "halite" => ParticleStyle::Frost,
                    "ram" => ParticleStyle::Snow,
                    _ => ParticleStyle::Dust,
                };
                fx.emit(
                    dust,
                    transform.translation + Vec3::Y * 0.06,
                    EmitOptions::default()
                        .count(1)
                        .speed(0.3, 1.0)
                        .spread(1.6)
                        .size_scale(0.6),
                );
            }
        }

        // Keep transforms finite even if steering pushed something odd.
        if !transform.translation.is_finite() {
            transform.translation = player.pos.as_vec3();
        }
    }
}

/// Species calls: quiet, spatial and rare. Aggressive creatures growl when
/// they acquire a target.
pub fn wildlife_audio_system(
    time: Res<Time>,
    sfx: Res<crate::audio::Sfx>,
    mut commands: Commands,
    mut timer: Local<f32>,
    player: Query<&Player>,
    creatures: Query<(&Creature, &Transform)>,
) {
    let Ok(player) = player.single() else { return };
    *timer -= time.delta_secs();
    if *timer > 0.0 {
        return;
    }
    let mut rng = crate::rng::Rng::new((time.elapsed_secs() * 60.0) as u32 ^ 0x51A7);
    *timer = 3.5 + rng.next() * 6.0;
    // Anger first: an aggroed creature is the most important cue.
    let mut chosen: Option<(&'static str, Vec3, bool)> = None;
    for (creature, transform) in &creatures {
        if creature.hp <= 0.0 || creature.fading {
            continue;
        }
        let distance = transform.translation.distance(player.pos.as_vec3());
        if distance > 42.0 {
            continue;
        }
        let angry = creature.aggro_t > 0.0;
        if angry {
            chosen = Some((creature.kind, transform.translation, true));
            break;
        } else if chosen.is_none() && distance < 26.0 {
            chosen = Some((creature.kind, transform.translation, false));
        }
    }
    let Some((kind, position, angry)) = chosen else {
        return;
    };
    let (low, high) = species_voice(kind);
    let pitch = if angry {
        low * 0.85
    } else {
        low + rng.next() * (high - low)
    };
    crate::audio::play_spatial(
        &mut commands,
        if angry {
            sfx.creature_hit.clone()
        } else {
            sfx.hover.clone()
        },
        position + Vec3::Y * 0.8,
        if angry { 0.22 } else { 0.12 },
        Some(pitch.clamp(0.62, 1.5)),
    );
}

pub struct WildlifePlugin;

impl Plugin for WildlifePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<WildlifeState>().add_systems(
            Update,
            (wildlife_system, wildlife_audio_system)
                .chain()
                .in_set(crate::schedule::GameSet::LateCreatures)
                .before(crate::creatures::creature_despawn_system)
                .run_if(in_state(GameState::Playing))
                .run_if(crate::schedule::creature_mode),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cohesion_pulls_toward_nearby_neighbour() {
        let steer = cohesion_steer(Vec3::ZERO, Vec3::new(4.0, 0.0, 0.0), 0.25);
        assert!(steer.x > 0.0);
        assert!(cohesion_steer(Vec3::ZERO, Vec3::new(40.0, 0.0, 0.0), 0.25) == Vec3::ZERO);
        assert_eq!(cohesion_steer(Vec3::ZERO, Vec3::ZERO, 0.25), Vec3::ZERO);
    }

    #[test]
    fn herd_alarm_is_one_hop_and_expires_without_relaying() {
        let mut app = App::new();
        let mut time = Time::<()>::default();
        time.advance_by(std::time::Duration::from_millis(100));
        app.insert_resource(time)
            .insert_resource(crate::space::FlightMode::Planet)
            .init_resource::<WildlifeState>()
            .add_systems(Update, wildlife_system);
        let mut surveyor = Player::new(crate::data::Difficulty::Normal);
        surveyor.pos = Vec3::ZERO.as_dvec3();
        let player = app.world_mut().spawn(surveyor).id();
        let herd = [2., 8., 15.].map(|x| {
            let pos = Vec3::X * x;
            let mut animal = Creature::new(pos);
            animal.kind = "aurora";
            app.world_mut()
                .spawn((animal, Transform::from_translation(pos)))
                .id()
        });
        app.update();
        let fleeing =
            |app: &App| herd.map(|e| app.world().get::<Creature>(e).unwrap().startled > 0.);
        assert_eq!(fleeing(&app), [true, true, false]);
        app.world_mut()
            .get_mut::<Player>(player)
            .unwrap()
            .precision_walk = true;
        for _ in 0..20 {
            app.update();
        }
        assert_eq!(fleeing(&app), [false; 3]);
        let nearest = app.world().get::<Creature>(herd[0]).unwrap();
        assert!(!nearest.walking);
        assert_eq!(nearest.dir, Vec3::NEG_X);
    }

    #[test]
    fn close_animals_separate_and_sneaking_has_a_limit() {
        assert!(cohesion_steer(Vec3::ZERO, Vec3::X, 1.).x < 0.);
        assert!(alarm("aurora", 9., 1., false, false));
        assert!(!alarm("aurora", 9., 1., true, false));
        assert!(alarm("aurora", 1., 1., true, false));
        assert!(alarm("aurora", 100., 0., true, true));
        assert!(alarm("hopper", 20., 40., false, false));
        assert!(!alarm("hopper", 20., 5., false, false));
    }

    #[test]
    fn resting_follows_night() {
        assert!(!rests_at(0.1, 12.0));
        assert!(rests_at(0.9, 12.0));
        assert!(!rests_at(0.9, 4.0));
    }

    #[test]
    fn voices_are_ordered_by_size() {
        let (beetle_low, beetle_high) = species_voice("beetle");
        let (manta_low, _manta_high) = species_voice("manta");
        assert!(beetle_high < manta_low);
        assert!(beetle_low > 0.0);
        assert!(species_voice("unknown").0 > 0.0);
    }
}
