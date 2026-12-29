//! Build a ship-local BVH during the scripted airlock cycle. The source
//! is exactly the currently loaded, full-size GLB shell. No file access,
//! duplicate embedded assets, interior fittings or retracted landing gear.
use crate::voyage::{eva_kit::lock_fittings, ships};
use bevy::{
    gltf::GltfAssetLabel,
    mesh::{Indices, PrimitiveTopology, VertexAttributeValues},
    prelude::*,
    tasks::AsyncComputeTaskPool,
};
use std::sync::{Arc, OnceLock};

mod fan;
mod sweep;
use sweep::{Hit, Sweep};

#[derive(Default)]
pub(super) struct Request {
    ready: Arc<OnceLock<Hull>>,
    active: bool,
    deferred: Option<Box<Deferred>>,
}

// The shell is immutable. While the drum catches up, identical
// geometry has the same cost, even at the 120 m hard stop. Remember
// only the demand; a successful transfer still runs every safety check.
struct Deferred {
    feet: Vec3,
    offset: Vec3,
    route: super::Line,
    cable: super::Line,
    length: f32,
}

impl Request {
    pub fn prepare(commands: &mut Commands, variant: usize) -> Self {
        let result = Self::default();
        let job = PendingShell {
            slot: Arc::downgrade(&result.ready),
            variant,
        };
        commands.queue(move |world: &mut World| {
            if world.contains_resource::<AssetServer>() {
                job.try_start(world);
            }
        });
        result
    }

    // A build can finish well after the lock opens. Check the complete
    // suit route before validating the independently routed thin cable.
    // Only the anchor-to-mouth section is scripted through the open lock.
    fn candidate(&self, line: &super::Line, center: Vec3) -> Option<&Hull> {
        let shell = self.ready.get()?;
        (shell.clear(line.last(), center)
            && line.points[1..line.count]
                .windows(2)
                .all(|p| shell.clear(p[0], p[1])))
        .then_some(shell)
    }

    // A lens needs only the local shell. It need not wait for the
    // winch to pre-feed a longer route around a newly visible fin.
    pub fn loaded(&self) -> Option<&Hull> {
        self.ready.get()
    }

    pub fn hull(&self) -> Option<&Hull> {
        self.loaded().filter(|_| self.active)
    }
}

// The simulation can start before the final GLB primitive arrives.
// Retain only a weak ticket for this particular excursion. Removing
// the ticket before spawning guarantees at most one build per request.
#[derive(Resource)]
struct PendingShell {
    slot: std::sync::Weak<OnceLock<Hull>>,
    variant: usize,
}

impl PendingShell {
    fn try_start(self, world: &mut World) {
        let Some(slot) = self.slot.upgrade() else {
            return;
        };
        if slot.get().is_some() {
            return;
        }
        let Some(parts) = extract(world, self.variant) else {
            world.insert_resource(self);
            return;
        };
        let Some(pool) = AsyncComputeTaskPool::try_get() else {
            return;
        };
        pool.spawn(async move {
            if let Some(hull) = Hull::build(parts) {
                let _ = slot.set(hull);
            }
        })
        .detach();
    }
}

impl super::super::Boarding {
    pub(in crate::voyage) fn poll_shell(&self, commands: &mut Commands) {
        if self
            .eva
            .as_ref()
            .is_some_and(|s| s.request.ready.get().is_none())
        {
            commands.queue(|world: &mut World| {
                if let Some(job) = world.remove_resource::<PendingShell>() {
                    job.try_start(world);
                }
            });
        }
    }
}

struct Part {
    vertices: Vec<[f32; 3]>,
    indices: Indices,
}

fn extract(world: &World, variant: usize) -> Option<Vec<Part>> {
    let server = world.get_resource::<AssetServer>()?;
    let meshes = world.get_resource::<Assets<Mesh>>()?;
    let path = ships::MODELS[variant.min(ships::MODELS.len() - 1)];
    // Resolve all references before cloning. A missing final door
    // primitive must not copy an entire vessel every loading frame.
    let parts = ships::SHELL
        .into_iter()
        .map(|primitive| {
            let label = GltfAssetLabel::Primitive { mesh: 0, primitive };
            let handle = server.get_handle::<Mesh>(label.from_asset(path))?;
            let mesh = meshes.get(&handle)?;
            if mesh.primitive_topology() != PrimitiveTopology::TriangleList {
                return None;
            }
            let VertexAttributeValues::Float32x3(vertices) =
                mesh.try_attribute(Mesh::ATTRIBUTE_POSITION).ok()?
            else {
                return None;
            };
            Some((vertices, mesh.try_indices().ok()?))
        })
        .collect::<Option<Vec<_>>>()?;
    Some(
        parts
            .into_iter()
            .map(|(vertices, indices)| Part {
                vertices: vertices.clone(),
                indices: indices.clone(),
            })
            .collect(),
    )
}

type Face = [Vec3; 3];

impl Part {
    // Invalid modded geometry must fall back as a unit. Dropping a single
    // broken face or material batch could leave a hole in the pressure hull.
    fn visit(&self, mut emit: impl FnMut(Face)) -> Option<()> {
        if !self.indices.len().is_multiple_of(3) || self.indices.is_empty() {
            return None;
        }
        let point = |i| self.vertices.get(i).copied().map(Vec3::from_array);
        let mut iter = self.indices.iter();
        while let Some(a) = iter.next() {
            let face = [point(a)?, point(iter.next()?)?, point(iter.next()?)?];
            if !face.iter().all(|v| v.is_finite()) {
                return None;
            }
            emit(face);
        }
        Some(())
    }
}

// Pre-order, stackless traversal. Each branch can skip both children in
// one step. Leaves refer to contiguous batches of at most eight faces.
struct Node {
    lo: Vec3,
    hi: Vec3,
    skip: u32,
    first: u32,
    len: u32,
}

pub(super) struct Hull {
    nodes: Vec<Node>,
    faces: Vec<Face>,
}

// A shaft becomes a capsule by expanding the moving shape by its
// radius and testing the finite axis. Only the line leaving its own
// fairlead may pass through the reel. It still has to clear the rails.
fn fittings(sweep: &Sweep, at_reel: bool) -> impl Iterator<Item = Hit> + '_ {
    static BOUNDS: OnceLock<(Vec3, Vec3)> = OnceLock::new();
    let &(lo, hi) = BOUNDS.get_or_init(|| {
        let mut lo = Vec3::splat(f32::INFINITY);
        let mut hi = Vec3::splat(f32::NEG_INFINITY);
        for part in lock_fittings() {
            let radius = Vec3::splat(part.radius + 0.00001);
            lo = lo.min(part.a.min(part.b) - radius);
            hi = hi.max(part.a.max(part.b) + radius);
        }
        (lo, hi)
    });
    let parts = if sweep.overlaps(lo, hi) {
        lock_fittings()
    } else {
        &[]
    };
    parts.iter().filter_map(move |part| {
        if at_reel && part.reel {
            return None;
        }
        sweep.expanded(part.radius).hit([part.a, part.b, part.b])
    })
}

impl super::super::Boarding {
    pub(in crate::voyage) const CABLE_RADIUS: f32 = sweep::WIRE_RADIUS as f32;

    // Distant, subpixel jacket coverage may grow only inside a verified
    // free capsule. Use the exact same GLB and fitting checks as the reel.
    pub(in crate::voyage) fn eva_jacket_clear(&self, from: Vec3, to: Vec3, radius: f32) -> bool {
        self.eva
            .as_ref()
            .filter(|s| s.cycle == 1. && s.clear_jacket(from, to, radius))
            .and_then(|s| s.request.hull())
            .is_some_and(|h| {
                h.wire_margin(from, to, (radius - Self::CABLE_RADIUS).max(0.) + 0.00004)
            })
    }
}

impl super::Eva {
    // Publish the detailed body and cable together. An apparently
    // clear suit can have a long, diagonal line straight through a
    // mast. Feeding an alternative route shares the normal motor budget
    // and must not teleport the pilot or apply a spring impulse.
    pub(super) fn adopt_shell(&mut self) {
        self.reel.reserve_wire(0.);
        if self.request.active || self.cycle != 1. {
            return;
        }
        if let Some(wait) = &self.request.deferred
            && wait.length > self.reel.deployed()
            && wait.feet == self.feet
            && wait.offset == self.socket_offset
            && wait.route == self.line
            && wait.cable == self.cable
        {
            self.reel.reserve_wire(wait.length);
            return;
        }
        let Some(shell) = self.request.candidate(&self.line, self.feet + Vec3::Y) else {
            return;
        };
        let socket = self.feet + self.socket_offset;
        let clear = |wire: &super::Line| {
            wire.clears_suit(self.feet, self.socket_offset)
                && shell.wire_clear(wire.last(), socket)
                && wire.points[..wire.count]
                    .windows(2)
                    .all(|p| shell.wire_clear(p[0], p[1]))
        };
        if !clear(&self.cable) {
            let mut wire = self.line.cable(socket, Some(shell));
            if wire.count == 1 && !wire.clears_suit(self.feet, self.socket_offset) {
                wire = self.line;
            }
            let checkpoint = wire.last();
            if wire.count > 1 {
                if !wire.clears_suit(self.feet, self.socket_offset)
                    && !wire.shift_outboard(shell, self.feet, self.socket_offset)
                {
                    return;
                }
                if !clear(&wire) {
                    return;
                }
                // Start on the proven side of the ship and draw the
                // last guide in as far as its swept fan permits.
                wire.slide(shell, socket, self.feet);
            }
            if !clear(&wire) {
                return;
            }
            let length = wire.length(socket);
            if length > super::TETHER_LENGTH
                || length > self.reel.deployed().max(self.cable.length(socket))
            {
                let demand = Deferred {
                    feet: self.feet,
                    offset: self.socket_offset,
                    route: self.line,
                    cable: self.cable,
                    length,
                };
                if let Some(wait) = self.request.deferred.as_deref_mut() {
                    *wait = demand;
                } else {
                    self.request.deferred = Some(Box::new(demand));
                }
                self.reel.reserve_wire(length);
                return;
            }
            // Keep the matching suit waypoint until its contact
            // releases, just as for a bend formed during free flight.
            if wire.count > 1
                && let Some(index) = self.line.points[2..self.line.count]
                    .iter()
                    .rposition(|point| *point == checkpoint)
            {
                self.line.contacts[index + 2] = wire.count as u8;
            }
            self.cable = wire;
        }
        self.request.deferred = None;
        self.request.active = true;
    }
}

impl Hull {
    fn build(parts: Vec<Part>) -> Option<Self> {
        let count = parts.iter().map(|p| p.indices.len() / 3).sum::<usize>();
        if count == 0 || count > u32::MAX as usize / 2 {
            return None;
        }
        let mut faces = Vec::with_capacity(count);
        for part in parts {
            part.visit(|face| faces.push(face))?;
        }
        let mut nodes = Vec::with_capacity(count / 2);
        Self::split(&mut nodes, &mut faces, 0);
        Some(Self { nodes, faces })
    }

    fn split(nodes: &mut Vec<Node>, faces: &mut [Face], first: usize) {
        let mut lo = Vec3::splat(f32::INFINITY);
        let mut hi = Vec3::splat(f32::NEG_INFINITY);
        for &p in faces.iter().flatten() {
            lo = lo.min(p);
            hi = hi.max(p);
        }
        let index = nodes.len();
        nodes.push(Node {
            lo,
            hi,
            skip: 0,
            first: first as u32,
            len: 0,
        });
        if faces.len() <= 8 {
            nodes[index].len = faces.len() as u32;
        } else {
            let axis = (hi - lo).max_position();
            let sum = |p: &Face| p[0][axis] + p[1][axis] + p[2][axis];
            let mid = faces.len() / 2;
            faces.select_nth_unstable_by(mid, |a, b| sum(a).total_cmp(&sum(b)));
            let (a, b) = faces.split_at_mut(mid);
            Self::split(nodes, a, first);
            Self::split(nodes, b, first + mid);
        }
        nodes[index].skip = nodes.len() as u32;
    }

    fn any(&self, sweep: &Sweep, visit: impl FnMut(Face) -> bool) -> bool {
        self.query(|lo, hi| sweep.overlaps(lo, hi), visit)
    }

    fn query(
        &self,
        overlaps: impl Fn(Vec3, Vec3) -> bool,
        mut visit: impl FnMut(Face) -> bool,
    ) -> bool {
        let mut i = 0;
        while let Some(node) = self.nodes.get(i) {
            if !overlaps(node.lo, node.hi) {
                i = node.skip as usize;
                continue;
            }
            let start = node.first as usize;
            for &face in &self.faces[start..start + node.len as usize] {
                if visit(face) {
                    return true;
                }
            }
            i += 1;
        }
        false
    }

    fn nearest(&self, sweep: &Sweep) -> Option<Hit> {
        self.first_hit(sweep, |_| true)
    }

    fn first_hit(&self, sweep: &Sweep, blocks: impl Fn(Hit) -> bool) -> Option<Hit> {
        let mut first = fittings(sweep, false)
            .filter(|&h| blocks(h))
            .min_by(|a, b| a.fraction.total_cmp(&b.fraction));
        self.any(sweep, |face| {
            if let Some(hit) = sweep.hit(face)
                && blocks(hit)
                && first.is_none_or(|h| hit.fraction < h.fraction)
            {
                first = Some(hit);
            }
            false
        });
        first
    }

    pub fn clear(&self, from: Vec3, to: Vec3) -> bool {
        let sweep = Sweep::suit(from, to);
        fittings(&sweep, false).next().is_none()
            && !self.any(&sweep, |face| sweep.hit(face).is_some())
    }

    pub fn wire_clear(&self, from: Vec3, to: Vec3) -> bool {
        self.wire_margin(from, to, 0.)
    }

    fn wire_margin(&self, from: Vec3, to: Vec3, margin: f32) -> bool {
        let sweep = Sweep::wire(from, to).expanded(margin);
        // The mouth is on the +X end cap. An inward ray would run
        // through the drum, even when it begins at the correct point.
        let own = (from == super::TETHER_ANCHOR && to.x >= from.x)
            || (to == super::TETHER_ANCHOR && from.x >= to.x);
        fittings(&sweep, own).next().is_none()
            && !self.any(&sweep, |face| sweep.hit(face).is_some())
    }

    // With the same fairlead, moving the backpack sweeps a triangle.
    // Both end rays can miss a thin antenna between them. Include the
    // socket's yaw arc as extra clearance around the linear sweep.
    pub fn wire_sweep(&self, guide: Vec3, before: Vec3, after: Vec3, sag: f32) -> bool {
        if before == after && sag == 0. {
            return self.wire_clear(guide, after);
        }
        let sheet = [guide, before, after];
        let rim = |a, b| Sweep::wire(a, b).expanded(sag);
        let sides = [rim(guide, before), rim(guide, after), rim(before, after)];
        let outgoing = guide == super::TETHER_ANCHOR && before.x.min(after.x) >= guide.x;
        for part in lock_fittings() {
            if !(outgoing && part.reel)
                && rim(part.a, part.b)
                    .expanded(part.radius)
                    .hit(sheet)
                    .is_some()
            {
                return false;
            }
        }
        let contact = |face: Face| {
            sides.iter().any(|side| side.hit(face).is_some())
                || (0..3).any(|i| rim(face[i], face[(i + 1) % 3]).hit(sheet).is_some())
        };
        let chord = before.distance(after);
        if chord < 0.25 {
            // The entire fan lies within half a chord of its middle
            // ray. Both ends are included, with room for f32 rounding.
            let broad = rim(guide, before.midpoint(after)).expanded(chord * 0.5 + 0.00002);
            return !self.any(&broad, |face| broad.hit(face).is_some() && contact(face));
        }
        let fan = fan::Fan::new(sheet, sag);
        !self.query(
            |lo, hi| fan.overlaps(lo, hi),
            |face| {
                let [a, b, c] = face;
                fan.overlaps(a.min(b).min(c), a.max(b).max(c)) && contact(face)
            },
        )
    }

    pub fn camera_path(&self, from: Vec3, to: Vec3) -> bool {
        let sweep = Sweep::camera(from, to).expanded(0.001);
        fittings(&sweep, false).next().is_none()
            && !self.any(&sweep, |face| sweep.hit(face).is_some())
    }

    pub fn camera(&self, eye: Vec3, arm: Vec3) -> Vec3 {
        // Leave a little room even at grazing angles, where backing up
        // along the viewing ray alone would barely separate the lens.
        self.nearest(&Sweep::camera(eye, eye + arm).expanded(0.004))
            .map_or(arm, |hit| arm * hit.fraction)
    }

    fn blocking_contact(&self, from: Vec3, delta: Vec3, margin: f32) -> Option<Hit> {
        let sweep = Sweep::suit(from, from + delta).expanded(margin);
        // Rounded coordinates can put a resting suit just inside a face.
        // Reject non-inward contacts during traversal, so another panel
        // ahead can still stop the slide. Keep future contacts strict.
        let tolerance = 4. * f32::EPSILON * delta.length();
        self.first_hit(&sweep, |hit| {
            let threshold = if hit.fraction == 0. { tolerance } else { 0. };
            -hit.normal.dot(delta) > threshold
        })
    }

    // Free distance for the complete pressure suit, not a point ray.
    pub fn probe(&self, from: Vec3, delta: Vec3, margin: f32) -> Option<(f32, Vec3)> {
        // A long HUD cast through the lock would visit every panel on
        // the opposite side as well. Test short prefixes first at close
        // range, without skipping a seam between successive probes.
        let range = delta.length();
        for r in [0.5, 2.] {
            if r >= range {
                break;
            }
            if let Some(hit) = self.blocking_contact(from, delta * (r / range), margin) {
                return Some((hit.fraction * r, hit.normal));
            }
        }
        self.blocking_contact(from, delta, margin)
            .map(|hit| (hit.fraction * range, hit.normal))
    }

    pub fn travel(&self, from: Vec3, delta: Vec3, velocity: &mut Vec3) -> Vec3 {
        let mut planes = [Vec3::ZERO; 3];
        let mut candidate = delta;
        let mut safe = Vec3::ZERO;
        for i in 0..planes.len() {
            // Recast from the original pose after each projection. The
            // rendered chord and the cable route must clear the same hull.
            let Some(hit) = self.blocking_contact(from, candidate, 0.) else {
                return candidate;
            };
            let into = -hit.normal.dot(candidate);
            // Preserve 2 mm normal separation, also at shallow incidence.
            let t = (hit.fraction - 0.002 / into).max(0.);
            safe = candidate * t;
            let slide = |v: Vec3| {
                let tangent = v - hit.normal * v.dot(hit.normal).min(0.);
                // A second projection may push back into an earlier
                // panel. Keep the approach already allowed by that cast
                // and remove only the additional inward component.
                let allowed = |p: Vec3| p.dot(v).min(0.);
                let Some(prior) = planes[..i]
                    .iter()
                    .copied()
                    .find(|&p| p.dot(tangent) < allowed(p) - 1e-6)
                else {
                    return tangent;
                };
                let outward = prior - hit.normal * prior.dot(hit.normal);
                if outward.length_squared() < 1e-10 {
                    return Vec3::ZERO;
                }
                let along = tangent
                    + outward * ((allowed(prior) - prior.dot(tangent)) / outward.length_squared());
                if planes[..i]
                    .iter()
                    .all(|&p| p.dot(along) >= allowed(p) - 1e-6)
                {
                    along
                } else {
                    Vec3::ZERO
                }
            };
            *velocity = slide(*velocity);
            candidate = safe + slide(candidate - safe);
            planes[i] = hit.normal;
        }
        if self.blocking_contact(from, candidate, 0.).is_none() {
            candidate
        } else {
            *velocity = Vec3::ZERO;
            safe
        }
    }
}

#[cfg(test)]
mod tests;
