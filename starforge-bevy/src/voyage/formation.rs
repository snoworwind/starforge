//! Interpolate ships and walkers relative to the planet, and crew relative
//! to their deck. Only the final pose is expressed in the observer's frame.
use super::{
    Flight, GameState, Passport, Position, scene, ships,
    squad::{Peer, Squad},
    suit, terrain,
};
use bevy::{
    math::{DQuat, DVec3},
    prelude::*,
};
use std::time::Instant;

const TICK: f64 = 1. / 15.;
mod deck;
pub(super) use deck::{Aboard, shared_lifts};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Model {
    Ship(usize, [u8; 3]),
    Suit([u8; 3]),
    Crew(u32, [u8; 3]), // Captain's connection and the wearer's own trim.
}

impl Model {
    fn reach(self) -> f64 {
        match self {
            Self::Ship(..) => 15_000.,
            Self::Suit(..) | Self::Crew(..) => 1100.,
        }
    }
    fn jump(self) -> f64 {
        match self {
            Self::Ship(..) => 1800.,
            Self::Suit(..) | Self::Crew(..) => 6.,
        }
    }
}

#[derive(Clone, Copy)]
struct Frame {
    point: DVec3,
    rotation: DQuat,
    hip_drop: f32,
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
            point: p.world(),
            rotation: DQuat::from_mat3(&p.frame()) * attitude,
            hip_drop: 0.,
        }
    }

    fn relative(self, eye: Position) -> Transform {
        Transform::from_translation(eye.offset(self.point).as_vec3())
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
    fn hull(id: u32, peer: &Peer) -> Self {
        let p = peer.pose;
        Self {
            id,
            model: Model::Ship(p.variant, p.paint),
            frame: Frame::at(p.ship, Some(p.bank)),
            body: p.ship.body,
            seq: peer.seq,
            received: peer.received,
            landed: p.landed,
            thrust: p.thrust,
        }
    }

    fn parked(self, at: Position) -> Self {
        let landed = at.body < 5
            && at.pitch == 0.
            && (at.altitude - terrain::height(at.body, at.up) - f64::from(ships::GROUND_CLEARANCE))
                .abs()
                < 0.01;
        Self {
            frame: Frame::at(at, Some(0.)),
            body: at.body,
            landed,
            thrust: 0.,
            ..self
        }
    }

    fn queue(self, eye: Position, pending: &mut Vec<Self>) {
        if !matches!(self.model, Model::Crew(..)) {
            // Hysteresis keeps a ship skirting the visibility limit resident.
            if self.body != eye.body
                || eye.world().distance(self.frame.point) > 1.07 * self.model.reach()
            {
                return;
            }
            // Keep only one hull for peers sharing an unmodified spawn.
            if matches!(self.model, Model::Ship(..))
                && pending.iter().any(|s| {
                    matches!(s.model, Model::Ship(..))
                        && self.frame.point.distance(s.frame.point) < 50.
                })
            {
                return;
            }
        }
        pending.push(self);
    }

    fn continues(self, next: &Self) -> bool {
        self.id == next.id
            && self.model == next.model
            && self.body == next.body
            && next.received >= self.received
            && (next.seq > self.seq
                || (next.seq == self.seq
                    && (next.received == self.received || matches!(self.model, Model::Crew(..)))))
    }

    // Project only the display pose. Each pilot's landing apron flattens a
    // different patch, and interpolating two corrected heights still cuts
    // through curved ground. Leave the radio samples and gait unchanged.
    fn on_surface(self, mut frame: Frame, eye: Position, site: Option<terrain::Landing>) -> Frame {
        if self.landed && matches!(self.model, Model::Ship(..)) {
            // Feet and the remote ladder share the observer's apron until
            // the actual boarding transaction changes reference frames.
            let foot = frame.point
                + frame.rotation * DVec3::new(10.9, -f64::from(ships::GROUND_CLEARANCE), -12.);
            let up = foot.normalize();
            frame.point +=
                up * (eye.radius() + terrain::local_height(eye.body, up, site) - foot.length());
        } else if matches!(self.model, Model::Suit(..)) {
            let up = frame.point.normalize();
            frame.point = up * (eye.radius() + terrain::local_height(eye.body, up, site));
        }
        frame
    }

    fn visible(self, frame: Frame, own_ship: Position, eye: Position, camera: Vec3) -> bool {
        let delta = eye.offset(frame.point).as_vec3();
        match self.model {
            Model::Ship(..) => {
                // Two pilots can begin at exactly the same orbital anchor.
                // Also keep the external chase camera out of a passing hull.
                // Full length is a safe horizontal separation. In a stack of
                // nearly level ships it would also erase the shuttle left
                // hovering above a landing. Keep a margin on both hull axes.
                let offset = frame.point - own_ship.world();
                let separated = offset.length() > f64::from(ships::LENGTH)
                    || (offset
                        .dot(Frame::at(own_ship, Some(0.)).rotation * DVec3::Y)
                        .abs()
                        > 52.
                        && offset.dot(frame.rotation * DVec3::Y).abs() > 52.);
                separated
                    && ((self.landed && eye.world().distance(own_ship.world()) > 1.)
                        || delta.distance_squared(camera) > 43_f32.powi(2))
            }
            Model::Suit(..) | Model::Crew(..) => {
                // Test the eye against the suit's own axis, including a
                // rolled bridge and a horizontal bunk.
                let local = frame.relative(eye).rotation.inverse() * (camera - delta);
                delta.length_squared() > 0.7_f32.powi(2)
                    && (local.xz().length_squared() > 0.62_f32.powi(2)
                        || (local.y - 0.95).abs() > 1.14)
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
                point: self.from.point.lerp(target.point, t),
                rotation: self.from.rotation.slerp(target.rotation, t),
                hip_drop: self.from.hip_drop.lerp(target.hip_drop, t as f32),
            },
            (target.point - self.from.point) / TICK,
        )
    }

    fn push(&mut self, next: Snapshot) {
        // The authenticated cabin and planetary samples travel in separate
        // datagrams. Receiving one must not restart the other's interpolation.
        if next.received == self.to.received && matches!(next.model, Model::Crew(..)) {
            self.to.seq = next.seq;
            return;
        }
        if next.seq == self.to.seq && !matches!(next.model, Model::Crew(..)) {
            return;
        }
        let current = self.sample(next.received).0;
        self.from = if current.point.distance(next.frame.point) > next.model.jump()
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
    support: deck::Support,
    // Last displayed feet and attitude, in deck or planetary coordinates.
    shown: Frame,
    parts: Option<ships::RemoteParts>,
}

impl Remote {
    // Cabin and surface updates arrive independently. Either can be first
    // at the lift lip, so sequence equality is valid across the boundary.
    fn crossing(&self, next: Snapshot, hull: Frame) -> Option<Frame> {
        let old = self.track.to;
        if old.id != next.id
            || old.body != next.body
            || !old.landed
            || !next.landed
            || next.seq < old.seq
        {
            return None;
        }
        let converted = match (old.model, next.model) {
            (Model::Crew(_, a), Model::Suit(b)) if a == b => {
                Aboard::new(old.id, self.shown).on(hull)
            }
            (Model::Suit(a), Model::Crew(_, b)) if a == b => {
                let inverse = hull.rotation.inverse();
                Frame {
                    point: inverse * (self.shown.point - hull.point),
                    rotation: inverse * self.shown.rotation,
                    hip_drop: self.shown.hip_drop,
                }
            }
            _ => return None,
        };
        (converted.point.distance(next.frame.point) <= next.model.jump()).then_some(converted)
    }

    fn animate(&mut self, actor: &mut suit::Suit, frame: Frame, eye: Position, dt: f32) {
        // The interpolation can finish between two display frames. Integrate
        // the displacement actually drawn, using the animation clock.
        let delta = frame.point - self.shown.point;
        let velocity = if delta.length() <= self.track.to.model.jump() {
            delta / f64::from(dt)
        } else {
            DVec3::ZERO
        };
        if matches!(self.track.to.model, Model::Crew(..)) {
            actor.rebase(self.shown.point.as_vec3(), self.shown.rotation.as_quat());
            actor.velocity = velocity.as_vec3();
        } else {
            let last = self.shown.relative(eye);
            actor.rebase(last.translation, last.rotation);
            actor.velocity = (eye.frame().transpose() * velocity).as_vec3();
        }
        self.shown = frame;
    }
}

/// Roots own all their children and all interpolation state. Thus neither
/// entity IDs nor peer IDs are retained across a leave/rejoin or world exit.
pub(super) fn sync(
    mut commands: Commands,
    squad: Res<Squad>,
    time: Res<Time>,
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
    let dt = time.delta_secs().clamp(0.0001, 0.1);
    let eye = pass.log.eye();
    let own = pass.log.ship;
    let hull = Frame::at(own, Some(flight.as_ref().map_or(0., |f| f.bank)));
    let camera = camera.translation;
    pending.clear();
    deck::gather(&squad, &pass, &mut pending);

    let site = if pending
        .iter()
        .any(|s| s.landed || matches!(s.model, Model::Suit(..)))
    {
        scene::landing_site(&pass.log, flight.as_deref())
    } else {
        None
    };

    let project = |next: Snapshot, mut frame: Frame, support: &mut deck::Support| {
        if matches!(next.model, Model::Crew(..)) {
            // Draw both sets of boots on this client's actual platform.
            // Preserve the lateral walk and never move the network sample.
            if let Some((cabin, _)) = squad.cabins.get(&next.id) {
                let riding = flight.as_ref().and_then(|f| {
                    let (car, _) = f.boarding.ride()?;
                    let walker = pass.log.walker?;
                    f.boarding
                        .same_lift(next.id, cabin)
                        .then(|| (car, super::boarding::deck::local(own, walker).y))
                });
                if let Some(floor) = support.floor(riding, cabin) {
                    frame.point.y = f64::from(floor);
                }
            }
            let member = Aboard::new(next.id, frame);
            (member.on(hull), Some(member))
        } else {
            *support = default();
            (next.on_surface(frame, eye, site), None)
        }
    };
    // An absent ID, a new captain, sequence rollback, new livery or body
    // switch removes the old rig, including all its joints.
    for (entity, mut remote, actor) in &mut roots {
        let found = pending.iter().enumerate().find_map(|(i, next)| {
            if remote.track.to.continues(next) {
                Some((i, None))
            } else if pass.log.ground() {
                remote.crossing(*next, hull).map(|last| (i, Some(last)))
            } else {
                None
            }
        });
        let Some((index, crossing)) = found else {
            commands.entity(entity).despawn();
            continue;
        };
        let next = pending.swap_remove(index);
        if let Some(last) = crossing {
            remote.shown = last;
            remote.track = Track {
                from: last,
                to: next,
            };
        } else {
            remote.track.push(next);
        }
        let mut sample = remote.track.sample(now).0;
        if matches!(next.model, Model::Crew(..))
            && squad.cabins.get(&next.id).is_some_and(|(c, _)| {
                !c.seated && c.rest.is_none() && c.motion.is_none() && c.ride.is_none()
            })
            && remote.shown.hip_drop == 0.
        {
            // A long frame can drain several strides in one update. Keep
            // authority and the network track untouched. Ease only the rig.
            sample.point = super::boarding::deck::catch_up(
                remote.shown.point.as_vec3(),
                sample.point.as_vec3(),
                dt,
            )
            .as_dvec3();
        }
        let (frame, member) = project(next, sample, &mut remote.support);
        if let Some(mut actor) = actor {
            if let Some(member) = member {
                commands.entity(entity).insert(member);
                remote.animate(&mut actor, sample, eye, dt);
            } else {
                if crossing.is_some() {
                    commands.entity(entity).remove::<Aboard>();
                }
                remote.animate(&mut actor, frame, eye, dt);
            }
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
        let mut support = deck::Support::default();
        let (frame, member) = project(next, next.frame, &mut support);
        if eye.world().distance(frame.point) > next.model.reach()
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
            Model::Suit(trim) | Model::Crew(_, trim) => (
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
        let shown = if let Some(member) = member {
            commands.entity(root).insert(member);
            next.frame
        } else {
            frame
        };
        commands.entity(root).insert((
            DespawnOnExit(GameState::Voyage),
            frame.relative(eye),
            Remote {
                support,
                shown,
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
mod tests;
