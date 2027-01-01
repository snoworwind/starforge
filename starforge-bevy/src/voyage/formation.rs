//! Interpolate ships and walkers relative to the planet, and crew relative
//! to their deck. Only the final pose is expressed in the observer's frame.
use super::{
    Flight, GameState, Passport, Position, ships,
    squad::{Peer, Squad},
    suit, terrain,
};
use bevy::{
    math::{DQuat, DVec3},
    prelude::*,
};
use std::time::Instant;

const SUIT_REACH: f64 = 1100.;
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
            Self::Suit(..) | Self::Crew(..) => SUIT_REACH,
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

    fn hull(p: Position, bank: f32, landed: bool) -> Self {
        let mut frame = Self::at(p, Some(bank));
        if landed && crate::voyage::nav::landable(p.body) {
            frame.rotation = DQuat::from_mat3(&p.frame())
                * DQuat::from_rotation_y(p.yaw as f64)
                * terrain::stance(p).as_dquat();
        }
        frame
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
    lift_shift: f32,
    thrust: f32,
}

impl Snapshot {
    fn hull(id: u32, peer: &Peer) -> Self {
        let p = peer.pose;
        Self {
            id,
            model: Model::Ship(p.variant, p.paint),
            frame: Frame::hull(p.ship, p.bank, p.landed),
            body: p.ship.body,
            seq: peer.seq,
            received: peer.received,
            landed: p.landed,
            lift_shift: if p.landed {
                terrain::lift_shift(p.ship)
            } else {
                0.
            },
            thrust: p.thrust,
        }
    }

    // Only a fresh vertical transit has a fixed footprint. Do not
    // survey passing low flyers or substitute a pilot for a parked hull.
    fn approach(&mut self, squad: &Squad, now: Instant) {
        if self.landed
            || !crate::voyage::nav::landable(self.body)
            || !matches!(self.model, Model::Ship(..))
        {
            return;
        }
        let Some(peer) = squad.peers.get(&self.id) else {
            return;
        };
        let pose = peer.pose;
        let fresh = |t| now.saturating_duration_since(t) < super::crew::SIGNAL;
        if !fresh(peer.received)
            || pose.ship.body != self.body
            || pose.ship.world() != self.frame.point
            || pose.ship.altitude > 40_000.
            || squad.office.rides(self.id).is_some()
        {
            return;
        }
        let (ship, captured) = pose.deck_frame();
        if captured.is_none()
            && !squad.cabins.get(&self.id).is_some_and(|(c, t)| {
                fresh(*t) && c.enabled && c.aboard == 0 && matches!(c.transit, 2 | 3)
            })
        {
            return;
        }
        let weight =
            terrain::tilt_weight((ship.altitude - terrain::height(ship.body, ship.up)) as f32);
        if weight > 0. {
            self.lift_shift = terrain::lift_shift(ship) * weight;
            // During capture the wire angles already include all tilt.
            if captured.is_none() {
                self.frame.rotation = self
                    .frame
                    .rotation
                    .slerp(Frame::hull(ship, 0., true).rotation, f64::from(weight));
            }
        }
    }

    fn parked(self, at: Position) -> Self {
        let landed = crate::voyage::nav::landable(at.body)
            && at.pitch == 0.
            && (at.altitude - terrain::height(at.body, at.up) - f64::from(ships::GROUND_CLEARANCE))
                .abs()
                < 0.01;
        Self {
            frame: Frame::hull(at, 0., landed),
            body: at.body,
            landed,
            lift_shift: if landed { terrain::lift_shift(at) } else { 0. },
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

    // Reproject the interpolated display pose onto curved ground without
    // changing the radio samples or the walker's gait.
    fn on_surface(self, mut frame: Frame, eye: Position, pads: &terrain::Pads) -> Frame {
        if self.landed && matches!(self.model, Model::Ship(..)) {
            // The centre remains at the captain's ground clearance.
            // Projecting at the ladder would shift all six shoes vertically.
            let up = frame.point.normalize();
            frame.point = up
                * (eye.radius() + pads.height(eye.body, up) + f64::from(ships::GROUND_CLEARANCE));
        } else if matches!(self.model, Model::Suit(..)) {
            let up = frame.point.normalize();
            let floor = eye.radius() + pads.height(eye.body, up);
            // The 3.9 m/s launch rises 4.7 m on the Moon. Leave room
            // for rock support and downhill travel, reject ship-height
            // packets and never sink boots through local soil.
            let rise = frame.point.length() - floor;
            if !(0.0..=6.5).contains(&rise) {
                frame.point = up * floor;
            }
        }
        frame
    }

    fn gear(self, frame: Frame, eye: Position) -> f32 {
        if self.landed {
            return 1.;
        }
        let radius = frame.point.length();
        let altitude = radius - eye.radius();
        if !crate::voyage::nav::landable(eye.body) || altitude > 40_000. {
            return 0.;
        }
        super::scene::gear_extension(altitude - terrain::height(eye.body, frame.point / radius))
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
                if !separated {
                    return false;
                }
                if !self.landed || delta.distance_squared(camera) > 45_f32.powi(2) {
                    return delta.distance_squared(camera) > 43_f32.powi(2);
                }
                // A pedestrian can approach the wing or nose much more
                // closely than the bounding sphere of a ship in flight.
                let q = frame.relative(eye).rotation.inverse() * (camera - delta);
                // The space below the keel is open except for the landing
                // gear and lift. Reuse the same clearance as our own camera.
                if q.y < -7.2 {
                    // An arriving passenger actually stands on the extended car.
                    if (q.xz() - super::boarding::deck::OUTER).length_squared() < 1.15 * 1.15 {
                        return true;
                    }
                    return q.y < -10.5 || !super::boarding::deck::undercarriage(q.xz(), 0.17);
                }
                let beam = if q.z < -11. {
                    11.
                } else if q.z < 3. {
                    16.
                } else {
                    25.5
                };
                q.z.abs() > 40. || q.x.abs() > beam || q.y > 13.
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
    pub(super) parts: Option<ships::RemoteParts>,
}

impl Remote {
    // Phase the crew's breathing by network identity, independent of
    // local entity allocation, camera resets or crossing a lift sill.
    pub(super) fn idle_offset(&self) -> f32 {
        let mixed = self.track.to.id.wrapping_mul(0x9e37_79b9);
        (mixed >> 8) as f32 * (7. / 16777216.)
    }

    // Cabin and surface updates arrive independently. Either can be first
    // at the lift lip, so sequence equality is valid across the boundary.
    fn crossing(&self, next: Snapshot, hull: Frame, own: Position) -> Option<Frame> {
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
                Aboard::new(old.id, self.shown).on_lift(hull, own)
            }
            (Model::Suit(a), Model::Crew(_, b)) if a == b => {
                let inverse = hull.rotation.inverse();
                Frame {
                    point: super::boarding::deck::nominal(
                        own,
                        (inverse * (self.shown.point - hull.point)).as_vec3(),
                    )
                    .as_dvec3(),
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
// A passenger transmits their captain's moving position. Keep the
// passenger's own parked hull on its original terrain footprint.
pub(super) fn stands(squad: &Squad) -> impl Iterator<Item = (Position, bool)> + '_ {
    let parked = |p: Position| (p, crate::voyage::nav::landable(p.body) && p.pitch == 0.);
    squad
        .cabin
        .park
        .map(parked)
        .into_iter()
        .chain(squad.peers.iter().filter_map(move |(&id, peer)| {
            if let Some(captain) = squad.office.rides(id) {
                let (cabin, received) = squad.cabins.get(&id)?;
                (cabin.enabled
                    && cabin.aboard == captain
                    && received.elapsed() < super::crew::SIGNAL)
                    .then_some(cabin.park)
                    .flatten()
                    .map(parked)
            } else {
                Some((peer.pose.ship, peer.pose.landed))
            }
        }))
}

pub(super) fn sync(
    mut commands: Commands,
    squad: Res<Squad>,
    time: Res<Time>,
    pass: Res<Passport>,
    flight: Option<Res<Flight>>,
    ground: Option<Res<terrain::Ground>>,
    camera: Single<(&Transform, &Camera, &Projection), With<Camera3d>>,

    progress: Option<Res<crate::app::RenderProgress>>,
    mut focus: Local<Option<u32>>,

    server: Res<AssetServer>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut roots: Query<(Entity, &mut Remote, Option<&mut suit::Suit>)>,
    mut pending: Local<Vec<Snapshot>>,
) {
    let now = Instant::now();
    let dt = time.delta_secs().clamp(0.0001, 0.1);
    let empty = terrain::Pads::default();
    let pads = ground.as_ref().map_or(&empty, |g| &g.pads);
    let eye = pads.eye(&pass.log);
    let nearby = |world: DVec3| eye.world().distance_squared(world) <= SUIT_REACH * SUIT_REACH;

    let own = pass.log.ship;
    let mut hull = Frame::hull(own, 0., pass.log.ground());
    if let Some(f) = flight.as_deref() {
        hull.rotation = DQuat::from_mat3(&own.frame())
            * super::scene::hull_rotation(own, pass.log.mode, f).as_dquat();
    }
    let (pose, viewport, projection) = *camera;
    let camera = pose.translation;
    let pixels = viewport
        .physical_viewport_size()
        .map_or(1080., |s| s.y as f32);
    let fov = match projection {
        Projection::Perspective(p) => p.fov,
        _ => 49_f32.to_radians(),
    };

    pending.clear();
    deck::gather(&squad, &pass, &mut pending);
    for sample in pending.iter_mut() {
        sample.approach(&squad, now);
        if matches!(sample.model, Model::Suit(..)) {
            // Reject bad endpoints before interpolation as well. A
            // ship-origin placeholder may overlie higher local ground.
            let mut frame = sample.frame;
            if squad
                .peers
                .get(&sample.id)
                .is_some_and(|peer| peer.pose.ship.world() == frame.point)
            {
                let up = frame.point.normalize();
                frame.point = up * (eye.radius() + pads.height(eye.body, up));
            }
            sample.frame = sample.on_surface(frame, eye, pads);
        }
    }

    pending.retain(|s| {
        !s.landed
            || !matches!(s.model, Model::Ship(..))
            || ground.is_none()
            || pads.admits(s.frame.point.normalize(), nearby(s.frame.point))
    });

    // Let the ship under the centre of the inspection lens retain its
    // textured skin. A slight angular preference for the current target
    // prevents two ships crossing the reticle from churning the loader.
    let selected = pending
        .iter()
        .filter_map(|s| {
            if !matches!(s.model, Model::Ship(..)) || !s.visible(s.frame, own, eye, camera) {
                return None;
            }
            let delta = eye.offset(s.frame.point).as_vec3() - camera;
            let cost = 1. - pose.forward().dot(delta.normalize());
            let keep = *focus == Some(s.id);
            let radius = fov * if keep { 0.63 } else { 0.52 } + 43. / delta.length();
            (cost < 1. - radius.cos()).then_some((s.id, cost * if keep { 0.72 } else { 1. }))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|p| p.0);
    *focus = selected;
    let view = |id, frame: Frame| ships::RemoteView {
        distance: eye.offset(frame.point).as_vec3().distance(camera),
        gain: ships::RemoteView::magnification(pixels, fov, selected == Some(id)),
        dt: time.delta_secs(),
        rendered: progress
            .as_deref()
            .map(crate::app::RenderProgress::snapshot),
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
            (member.on_lift(hull, own), Some(member))
        } else {
            *support = default();
            (next.on_surface(frame, eye, pads), None)
        }
    };
    // An absent ID, a new captain, sequence rollback, new livery or body
    // switch removes the old rig, including all its joints.
    for (entity, mut remote, actor) in &mut roots {
        let found = pending.iter().enumerate().find_map(|(i, next)| {
            if remote.track.to.continues(next) {
                Some((i, None))
            } else if pass.log.ground() {
                remote
                    .crossing(*next, hull, own)
                    .map(|last| (i, Some(last)))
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
            parts.update(
                &mut commands,
                &server,
                &mut materials,
                view(next.id, frame),
                if next.landed { 0. } else { next.thrust },
                next.gear(frame, eye),
                next.lift_shift,
            );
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
        // Wait only on first arrival. A ship already in sight must not
        // disappear as the pilot touches down and its apron blends in.
        if next.landed
            && matches!(next.model, Model::Ship(..))
            && nearby(frame.point)
            && ground
                .as_ref()
                .is_some_and(|g| !g.visitor_ready(frame.point.normalize()))
        {
            continue;
        }
        let tint = |[r, g, b]: [u8; 3]| Color::srgb_u8(r, g, b);
        let (root, parts) = match next.model {
            Model::Ship(variant, paint) => {
                let (root, mut parts) =
                    ships::remote(&mut commands, &mut materials, &server, variant, tint(paint));
                parts.update(
                    &mut commands,
                    &server,
                    &mut materials,
                    view(next.id, frame),
                    if next.landed { 0. } else { next.thrust },
                    next.gear(frame, eye),
                    next.lift_shift,
                );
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
