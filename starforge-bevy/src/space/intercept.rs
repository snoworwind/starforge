//! Raiders fly broadside passes, lead the target and commit to a straight
//! tracer. A pilot can break the prediction with lift, braking or cover.
use super::{
    Asteroid, FlightMode, SHIP_R, ShipState, SpaceFeedback, SpaceGame, VisitorPhase, VisitorShip,
    bolt_rotation, geometry::Batch, rocks, segment_hits_sphere, ship_forward,
};
use bevy::prelude::*;

const RANGE: f32 = 260.;
const BOLT_SPEED: f32 = 156.;
const SANCTUARY: f32 = 222.;

#[derive(Component)]
pub(super) struct Tracer {
    previous_ship: Vec3,
    velocity: Vec3,
    life: f32,
    damage: f32,
    class: &'static str,
}

/// Converge to a standoff ring instead of pinning the pilot nose-to-nose.
/// Each fighter stays in its own inclined plane with alternating handedness.
pub(super) fn pursue(tf: &mut Transform, target: Vec3, id: u32, speed: f32, dt: f32) {
    let offset = target - tf.translation;
    let direction = offset.try_normalize().unwrap_or(Vec3::Z);
    let side = if id.is_multiple_of(2) { 1. } else { -1. };
    let axis = Vec3::new(side * 0.4, 1., (id % 5) as f32 * 0.2 - 0.4);
    let across = direction.cross(axis).try_normalize().unwrap_or(Vec3::X);
    let radius = 82. + (id % 4) as f32 * 12.;
    let closing = ((offset.length() - radius) / 55.).clamp(-1., 1.);
    let lateral = (1. - closing.abs()) * side * 0.52;
    tf.translation += (direction * closing + across * lateral) * speed * dt;
    let aim = Transform::IDENTITY.looking_at(direction, Vec3::Y).rotation;
    tf.rotation = tf.rotation.slerp(aim, 1. - (-7. * dt).exp());
}

/// First positive solution to |offset + velocity * t| = projectile_speed * t.
/// Do not fire at a faster escaping ship or past the tracer's range.
fn lead(offset: Vec3, velocity: Vec3) -> Option<Vec3> {
    let a = BOLT_SPEED * BOLT_SPEED - velocity.length_squared();
    let b = offset.dot(velocity);
    let c = offset.length_squared();
    let discriminant = b * b + a * c;
    if discriminant < 0. {
        return None;
    }
    let time = c / (discriminant.sqrt() - b);
    if !(0.0..=2.0).contains(&time) {
        return None;
    }
    (offset + velocity * time).try_normalize()
}

fn tracer_mesh() -> Mesh {
    let mut batch = Batch::default();
    batch.loft(
        Quat::IDENTITY,
        &[
            (Vec3::Z * -0.88, 0.12, 0.12, 0xffefac),
            (Vec3::Z * -0.36, 0.53, 0.53, 0xff7b3a),
            (Vec3::Z * 0.62, 0.31, 0.31, 0xf03521),
            (Vec3::Z * 3.74, 0.035, 0.035, 0x8a172a),
        ],
    );
    batch.finish()
}

#[allow(clippy::too_many_arguments)]
pub(super) fn fire(
    time: Res<Time>,
    mode: Res<FlightMode>,
    game: Res<SpaceGame>,
    defense: Res<crate::station::StationDefense>,
    ship: Res<ShipState>,
    mut pilots: Query<&mut crate::player::Player>,
    mut raiders: Query<(&Transform, &mut VisitorShip), Without<Tracer>>,
    mut tracers: Query<(Entity, &mut Tracer, &mut Transform)>,
    asteroids: Query<&Transform, (With<Asteroid>, Without<Tracer>)>,
    mut assets: Local<Option<(Handle<Mesh>, Handle<StandardMaterial>)>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut feedback: SpaceFeedback,
    sfx: Res<crate::audio::Sfx>,
    mut commands: Commands,
) {
    let target = ship.pos.as_vec3();
    let station = Vec3::from(game.galaxy.station);
    let safe = *mode != FlightMode::Space
        || defense.active()
        || target.distance_squared(station) < SANCTUARY * SANCTUARY;
    let dt = time.delta_secs();
    for (entity, mut bolt, mut tf) in &mut tracers {
        let start = tf.translation;
        let end = start + bolt.velocity * dt;
        if safe
            || segment_hits_sphere(start, end, station, SANCTUARY)
            || asteroids.iter().any(|rock| rocks::hit(start, end, rock))
        {
            commands.entity(entity).despawn();
            continue;
        }
        // Sweep in the pilot's frame. Either body may cross the entire
        // collision diameter during a long frame.
        if segment_hits_sphere(start - bolt.previous_ship, end - target, Vec3::ZERO, SHIP_R) {
            if let Ok(mut pilot) = pilots.single_mut()
                && !pilot.dead
                && !pilot.creative()
            {
                pilot.damage(bolt.damage);
                pilot.toast(format!(
                    "{} 级掠夺者命中 · 用空格或 Ctrl 升降闪避",
                    bolt.class
                ));
                feedback
                    .feel
                    .add_trauma(crate::camera_fx::shake::SHIP_HIT * 0.7);
                feedback
                    .screen
                    .ship_hit(target - bolt.velocity, target, 0.85);
                crate::audio::play(&mut commands, sfx.laser_hit.clone(), 0.35, None);
            }
            commands.entity(entity).despawn();
            continue;
        }
        bolt.life -= dt;
        if bolt.life <= 0. {
            commands.entity(entity).despawn();
        } else {
            tf.translation = end;
            bolt.previous_ship = target;
        }
    }
    for (tf, mut visitor) in &mut raiders {
        if !visitor.hostile || visitor.phase != VisitorPhase::Cruise {
            continue;
        }
        let offset = target - tf.translation;
        if safe
            || offset.length_squared() > RANGE * RANGE
            || segment_hits_sphere(tf.translation, target, station, SANCTUARY)
        {
            visitor.fire_cd = visitor.fire_cd.max(0.65);
            continue;
        }
        visitor.fire_cd -= dt;
        if visitor.fire_cd > 0. {
            continue;
        }
        let velocity = ship_forward(ship.yaw, ship.pitch) * ship.speed;
        let Some(dir) = lead(offset, velocity) else {
            continue;
        };
        let (reload, damage) = match visitor.cls {
            "S" => (0.9, 2.),
            "A" => (1.15, 1.25),
            _ => (1.4, 0.75),
        };
        visitor.fire_cd = reload;
        let (mesh, mat) = assets.get_or_insert_with(|| {
            (
                meshes.add(tracer_mesh()),
                materials.add(StandardMaterial {
                    base_color: Color::linear_rgb(3.5, 2.4, 1.8),
                    unlit: true,
                    ..default()
                }),
            )
        });
        commands.spawn((
            Tracer {
                previous_ship: target,
                velocity: dir * BOLT_SPEED,
                life: 2.,
                damage,
                class: visitor.cls,
            },
            Mesh3d(mesh.clone()),
            MeshMaterial3d(mat.clone()),
            Transform::from_translation(tf.translation + dir * 3.8)
                .with_rotation(bolt_rotation(dir)),
            bevy::light::NotShadowCaster,
            crate::InGame,
        ));
        crate::audio::play_spatial(
            &mut commands,
            sfx.shoot.clone(),
            tf.translation,
            0.35,
            Some(0.72),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn live_fire_has_travel_time_and_clears_when_docked() {
        let mut app = App::new();
        let mut clock = Time::<()>::default();
        clock.advance_by(std::time::Duration::from_millis(100));
        let game = SpaceGame::new(crate::data::home_galaxy());
        let target = Vec3::from(game.galaxy.station) + Vec3::X * 512.;
        app.insert_resource(clock)
            .insert_resource(game)
            .insert_resource(FlightMode::Space)
            .insert_resource(ShipState {
                pos: target.as_dvec3(),
                ..default()
            })
            .insert_resource(crate::audio::Sfx::build(&mut Assets::default(), 1.))
            .init_resource::<crate::station::StationDefense>()
            .init_resource::<Assets<Mesh>>()
            .init_resource::<Assets<StandardMaterial>>()
            .init_resource::<crate::camera_fx::CameraFeel>()
            .init_resource::<crate::screen_fx::ScreenFx>()
            .add_systems(Update, fire);
        let pilot = app
            .world_mut()
            .spawn(crate::player::Player::new(crate::data::Difficulty::Normal))
            .id();
        app.world_mut().spawn((
            Transform::from_translation(target - Vec3::Z * 95.),
            VisitorShip {
                cls: "C",
                hp: 20.,
                hp_max: 20.,
                target,
                speed: 32.,
                phase: VisitorPhase::Cruise,
                path: Vec::new(),
                path_index: 0,
                pad: None,
                timer: 1.,
                hostile: true,
                fire_cd: 0.,
            },
        ));
        let health = |app: &App| {
            let stats = &app
                .world()
                .get::<crate::player::Player>(pilot)
                .unwrap()
                .stats;
            stats.hp + stats.shield
        };
        let before = health(&app);
        app.update();
        assert_eq!(before, health(&app));
        for _ in 0..6 {
            app.update();
        }
        assert!(health(&app) < before);
        for _ in 0..10 {
            app.update();
        }
        let mut bolts = app.world_mut().query::<&Tracer>();
        assert_eq!(bolts.iter(app.world()).count(), 1);
        app.insert_resource(FlightMode::Station);
        app.update();
        assert_eq!(bolts.iter(app.world()).count(), 0);
    }

    #[test]
    fn linear_interception_can_be_dodged() {
        let offset = Vec3::Z * 100.;
        let velocity = Vec3::X * 42.;
        let aim = lead(offset, velocity).unwrap();
        let end = aim * BOLT_SPEED;
        assert!(segment_hits_sphere(
            -offset,
            end - offset - velocity,
            Vec3::ZERO,
            SHIP_R
        ));
        assert!(!segment_hits_sphere(
            -offset,
            end - offset - velocity - Vec3::Y * 18.,
            Vec3::ZERO,
            SHIP_R
        ));
        assert!(lead(offset, Vec3::Z * 900.).is_none());
        assert!(lead(offset, Vec3::X * 900.).is_none());
        super::super::geometry::assert_geometry(&tracer_mesh(), Vec3::splat(4.));
    }

    #[test]
    fn raiders_recover_separation_and_maintain_standoff() {
        for id in 0..4 {
            let mut tf = Transform::from_xyz(0., 0., 6.);
            for _ in 0..600 {
                pursue(&mut tf, Vec3::ZERO, id, 46., 1. / 60.);
            }
            assert!((80.0..120.0).contains(&tf.translation.length()));
            assert!(tf.rotation.is_normalized());
        }
    }
}
