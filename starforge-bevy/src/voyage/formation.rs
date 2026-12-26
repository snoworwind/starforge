//! Other expeditions in the current body's reference frame. Interpolate
//! between the last two radio updates in double precision, then subtract the
//! current eye position. An origin reset must never move a stationary pilot.
use super::{Course, Flight, GameState, Passport, Position, ships, squad::Squad, suit, terrain};
use bevy::{
    math::{DQuat, DVec3},
    prelude::*,
};
use std::time::Instant;

const TICK: f64 = 1. / 15.;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Model {
    Ship(usize, [u8; 3]),
    Suit([u8; 3]),
}

impl Model {
    fn reach(self) -> f64 {
        match self {
            Self::Ship(..) => 15_000.,
            Self::Suit(..) => 1100.,
        }
    }
    fn jump(self) -> f64 {
        match self {
            Self::Ship(..) => 1800.,
            Self::Suit(..) => 6.,
        }
    }
}

#[derive(Clone, Copy)]
struct Frame {
    world: DVec3,
    rotation: DQuat,
}

impl Frame {
    fn at(p: Position, bank: Option<f32>) -> Self {
        let attitude = match bank {
            Some(bank) => {
                DQuat::from_euler(EulerRot::YXZ, p.yaw as f64, p.pitch as f64, bank as f64)
            }
            // EVA pitch is head movement, not a rotation of the whole suit.
            None => DQuat::from_rotation_y(p.yaw as f64),
        };
        Self {
            world: p.world(),
            rotation: DQuat::from_mat3(&p.frame()) * attitude,
        }
    }

    fn relative(self, eye: Position) -> Transform {
        Transform::from_translation(eye.offset(self.world).as_vec3())
            .with_rotation((DQuat::from_mat3(&eye.frame()).inverse() * self.rotation).as_quat())
    }
}

#[derive(Clone, Copy)]
pub(super) struct Snapshot {
    id: u32,
    model: Model,
    body: usize,
    frame: Frame,
    seq: u64,
    received: Instant,
    landed: bool,
    thrust: f32,
}

impl Snapshot {
    fn continues(self, next: &Self) -> bool {
        self.id == next.id
            && self.model == next.model
            && self.body == next.body
            && next.received >= self.received
            && (next.seq > self.seq || (next.seq == self.seq && next.received == self.received))
    }

    // Project only the display pose. Each pilot's landing apron flattens a
    // different patch, and interpolating two corrected heights still cuts
    // through curved ground. Leave the radio samples and gait unchanged.
    fn on_surface(self, mut frame: Frame, eye: Position, site: Option<terrain::Landing>) -> Frame {
        if matches!(self.model, Model::Suit(..)) {
            let up = frame.world.normalize();
            frame.world = up * (eye.radius() + terrain::local_height(eye.body, up, site));
        }
        frame
    }

    fn visible(self, frame: Frame, own_ship: Position, eye: Position, camera: Vec3) -> bool {
        let delta = eye.offset(frame.world).as_vec3();
        match self.model {
            Model::Ship(..) => {
                // Two pilots can begin at exactly the same orbital anchor.
                // Also keep the external chase camera out of a passing hull.
                frame.world.distance(own_ship.world()) > f64::from(ships::LENGTH)
                    && delta.distance_squared(camera) > 43_f32.powi(2)
            }
            Model::Suit(..) => {
                delta.length_squared() > 0.7_f32.powi(2)
                    && (delta.xz().distance_squared(camera.xz()) > 0.62_f32.powi(2)
                        || (delta.y + 0.95 - camera.y).abs() > 1.14)
            }
        }
    }
}

struct Track {
    from: Frame,
    to: Snapshot,
}

impl Track {
    fn sample(&self, now: Instant) -> (Frame, DVec3) {
        let t = now
            .saturating_duration_since(self.to.received)
            .as_secs_f64()
            / TICK;
        let target = self.to.frame;
        // Never extrapolate a missing packet into the ground or through a hull.
        if t >= 1. {
            return (target, DVec3::ZERO);
        }
        (
            Frame {
                world: self.from.world.lerp(target.world, t),
                rotation: self.from.rotation.slerp(target.rotation, t),
            },
            (target.world - self.from.world) / TICK,
        )
    }

    fn push(&mut self, next: Snapshot) {
        if next.seq == self.to.seq {
            return;
        }
        let current = self.sample(next.received).0;
        self.from = if current.world.distance(next.frame.world) > next.model.jump()
            || next.received.duration_since(self.to.received).as_secs_f32() > 0.5
        {
            next.frame
        } else {
            current
        };
        self.to = next;
    }
}

#[derive(Component)]
pub(super) struct Remote {
    track: Track,
    parts: Option<ships::RemoteParts>,
}

/// Roots own all their children and all interpolation state. Thus neither
/// entity IDs nor peer IDs are retained across a leave/rejoin or world exit.
pub(super) fn sync(
    mut commands: Commands,
    squad: Res<Squad>,
    pass: Res<Passport>,
    flight: Option<Res<Flight>>,
    camera: Single<&Transform, With<Camera3d>>,
    server: Res<AssetServer>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut roots: Query<(Entity, &mut Remote, Option<&mut suit::Suit>)>,
    mut pending: Local<Vec<Snapshot>>,
) {
    let now = Instant::now();
    let eye = pass.log.eye();
    let own = pass.log.ship;
    let camera = camera.translation;
    pending.clear();
    for (&id, peer) in &squad.peers {
        let p = peer.pose;
        if p.ship.body != eye.body {
            continue;
        }
        let mut queue = |pos: Position, model: Model, bank| {
            // Hysteresis keeps a ship skirting the visibility limit resident.
            if eye.world().distance(pos.world()) > 1.07 * model.reach() {
                return;
            }
            let frame = Frame::at(pos, bank);
            // Keep only one hull for peers sharing an unmodified spawn.
            if bank.is_some()
                && pending.iter().any(|s| {
                    matches!(s.model, Model::Ship(..)) && frame.world.distance(s.frame.world) < 50.
                })
            {
                return;
            }
            pending.push(Snapshot {
                id,
                model,
                frame,
                body: pos.body,
                seq: peer.seq,
                received: peer.received,
                landed: p.landed,
                thrust: p.thrust,
            });
        };
        queue(p.ship, Model::Ship(p.variant, p.paint), Some(p.bank));
        if let Some(walker) = p.walker {
            queue(walker, Model::Suit(p.trim), None);
        }
    }

    // Match scene::sync, including an interrupted approach or ascent.
    let site = if pending.iter().any(|s| matches!(s.model, Model::Suit(..))) {
        let flight = flight.as_deref();
        (pass.log.ground()
            || matches!(
                flight.and_then(|f| f.course),
                Some(Course::Ascent { .. } | Course::Descent { .. })
            ))
        .then(|| terrain::Landing::at(own))
        .or_else(|| flight.and_then(|f| f.apron))
    } else {
        None
    };

    // Match the bounded roster (seven teammates, two models each). An absent
    // ID, sequence rollback, new livery or body switch removes the old rig.
    for (entity, mut remote, actor) in &mut roots {
        let Some(index) = pending.iter().position(|s| remote.track.to.continues(s)) else {
            commands.entity(entity).despawn();
            continue;
        };
        let next = pending.swap_remove(index);
        remote.track.push(next);
        let (frame, velocity) = remote.track.sample(now);
        let frame = next.on_surface(frame, eye, site);
        if let Some(mut actor) = actor {
            actor.velocity = (eye.frame().transpose() * velocity).as_vec3();
        }
        if let Some(parts) = &mut remote.parts {
            parts.update(&mut commands, next.landed, next.thrust);
        }
        let visibility = if next.visible(frame, own, eye, camera) {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
        commands
            .entity(entity)
            .insert((frame.relative(eye), visibility));
    }

    for next in pending.drain(..) {
        let frame = next.on_surface(next.frame, eye, site);
        if eye.world().distance(frame.world) > next.model.reach()
            || !next.visible(frame, own, eye, camera)
        {
            continue;
        }
        let tint = |[r, g, b]: [u8; 3]| Color::srgb_u8(r, g, b);
        let (root, parts) = match next.model {
            Model::Ship(variant, paint) => {
                let (root, mut parts) =
                    ships::remote(&mut commands, &mut materials, &server, variant, tint(paint));
                parts.update(&mut commands, next.landed, next.thrust);
                (root, Some(parts))
            }
            Model::Suit(trim) => (
                suit::spawn(
                    &mut commands,
                    &mut meshes,
                    &mut materials,
                    &server,
                    tint(trim),
                ),
                None,
            ),
        };
        commands.entity(root).insert((
            DespawnOnExit(GameState::Voyage),
            frame.relative(eye),
            Remote {
                track: Track {
                    from: next.frame,
                    to: next,
                },
                parts,
            },
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn snapshot(p: Position) -> Snapshot {
        Snapshot {
            id: 2,
            model: Model::Ship(0, [0; 3]),
            body: p.body,
            frame: Frame::at(p, Some(0.)),
            seq: 20,
            received: Instant::now(),
            landed: false,
            thrust: 0.,
        }
    }

    #[test]
    fn smooth_in_planet_frame_across_yaw_wrap_and_observer_rebase() {
        let mut p = Position::anchor(2);
        p.yaw = 179_f32.to_radians();
        p.pitch = 0.;
        let first = snapshot(p);
        let mut track = Track {
            from: first.frame,
            to: first,
        };
        let mut next = first;
        next.seq += 1;
        next.received += Duration::from_millis(66);
        let mut other = p;
        other.advance(DVec3::X * 12.);
        other.yaw = -p.yaw;
        next.frame = Frame::at(other, Some(0.));
        track.push(next);
        let (frame, v) = track.sample(next.received + Duration::from_secs_f64(TICK / 2.));
        assert!((frame.relative(p).translation.x - 6.).abs() < 1e-4);
        assert!((frame.relative(other).translation.x + 6.).abs() < 1e-4);
        assert!((frame.relative(p).rotation * Vec3::NEG_Z).z > 0.999);
        assert!((v.length() - 180.).abs() < 1e-4);
        let (stopped, v) = track.sample(next.received + Duration::from_secs(1));
        assert_eq!(stopped.world, other.world());
        assert_eq!(v, DVec3::ZERO);
    }

    #[test]
    fn jump_resets_interpolation_and_peer_replacement_invalidates_rig() {
        let p = Position::anchor(2);
        let first = snapshot(p);
        assert!(!first.visible(first.frame, p, p, Vec3::ZERO));
        let mut track = Track {
            from: first.frame,
            to: first,
        };
        let mut next = first;
        next.seq += 1;
        next.received += Duration::from_millis(66);
        next.frame.world += DVec3::X * 3000.;
        assert!(first.continues(&next));
        assert!(!next.continues(&first));
        track.push(next);
        let (jumped, velocity) = track.sample(next.received);
        assert_eq!(jumped.world, next.frame.world);
        assert_eq!(velocity, DVec3::ZERO);
        assert!(next.visible(jumped, p, p, Vec3::ZERO));
        assert!(!first.continues(&Snapshot { body: 4, ..next }));
        assert!(!first.continues(&Snapshot {
            model: Model::Suit([0; 3]),
            ..next
        }));
        assert!(!first.continues(&Snapshot {
            seq: first.seq,
            ..next
        }));
    }

    #[test]
    fn fleet_spawn_cull_and_disconnect_own_only_remote_entities() {
        use super::super::squad::{Peer, Pose};
        use bevy::{asset::AssetPlugin, mesh::skinning::SkinnedMeshInverseBindposes};
        let mut app = App::new();
        let mut pass = Passport::preview("earth", false);
        pass.log.ship.altitude =
            terrain::height(2, pass.log.ship.up) + f64::from(ships::GROUND_CLEARANCE);
        let own = pass.log.ship;
        let mut peer = Peer {
            name: "Test".into(),
            pose: Pose {
                ship: own,
                walker: None,
                landed: false,
                variant: 1,
                paint: [15; 3],
                trim: [56; 3],
                bank: 0.,
                thrust: 0.5,
            },
            received: Instant::now(),
            seq: 7,
        };
        peer.pose.ship.advance(DVec3::X * 17_000.);
        let mut squad = Squad::default();
        squad.peers.insert(2, peer);
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<Mesh>()
            .init_asset::<StandardMaterial>()
            .init_asset::<Image>()
            .init_asset::<SkinnedMeshInverseBindposes>()
            .insert_resource(pass)
            .insert_resource(squad)
            .add_systems(Update, (sync, suit::animate).chain());
        app.world_mut()
            .spawn((Camera3d::default(), Transform::IDENTITY));
        let mut roots = app.world_mut().query_filtered::<Entity, With<Remote>>();
        let mut visuals = app.world_mut().query::<&Mesh3d>();
        app.update();
        assert_eq!(roots.iter(app.world()).count(), 0);
        {
            let mut squad = app.world_mut().resource_mut::<Squad>();
            let p = squad.peers.get_mut(&2).unwrap();
            p.pose.ship = own;
            p.pose.ship.advance(DVec3::X * 150.);
            p.pose.walker = Some(p.pose.ship);
            p.pose.landed = true;
            p.seq += 1;
            p.received = Instant::now();
        }
        app.update();
        let first: Vec<_> = roots.iter(app.world()).collect();
        assert_eq!(first.len(), 2);
        // The remote packet places the boots at ship height. Both the
        // initial spawn and subsequent updates should follow our terrain.
        let mut boots = app
            .world_mut()
            .query_filtered::<&Transform, With<suit::Suit>>();
        for _ in 0..2 {
            let offset = boots.single(app.world()).unwrap().translation.as_dvec3();
            let world = own.world() + own.frame() * offset;
            let floor = terrain::local_height(own.body, world.normalize(), None);
            assert!((world.length() - own.radius() - floor).abs() < 0.001);
            app.update();
        }
        assert!(visuals.iter(app.world()).count() > 0);
        let mut local = app
            .world_mut()
            .query_filtered::<Entity, Or<(With<ships::Drive>, With<PointLight>)>>();
        assert_eq!(local.iter(app.world()).count(), 0);
        {
            let mut squad = app.world_mut().resource_mut::<Squad>();
            let p = squad.peers.get_mut(&2).unwrap();
            p.seq = 1;
            p.received = Instant::now();
            p.pose.walker = None;
        }
        app.update();
        assert_eq!(roots.iter(app.world()).count(), 1);
        assert!(first.iter().all(|&e| app.world().get_entity(e).is_err()));
        app.world_mut().resource_mut::<Squad>().peers.clear();
        app.update();
        assert_eq!(roots.iter(app.world()).count(), 0);
        assert_eq!(visuals.iter(app.world()).count(), 0);
    }
}
