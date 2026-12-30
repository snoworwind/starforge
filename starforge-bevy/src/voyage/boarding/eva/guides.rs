//! Ship-local contact history. A new bend starts at the previous socket,
//! then slides down the incoming span. A shorter route around the opposite
//! side of the ship is never an excuse to pass through its skin.
use super::{CABLE_SEGMENTS, Eva, Line, Vec3, hull::Hull};

const RUNNING_CLEARANCE: f32 = 0.025;

impl Line {
    fn push(&mut self, point: Vec3) -> Option<()> {
        *self.points.get_mut(self.count)? = point;
        self.contacts[self.count] = 0;
        self.count += 1;
        Some(())
    }

    // The winch must retrieve the suit on the same side of the hull as
    // its cable. Preserve the lock staging point, unlike a thin wire.
    pub(super) fn track(self, pilot: &Eva, feet: Vec3, offset: Vec3) -> Option<(Self, Self, f32)> {
        let from = pilot.feet + Vec3::Y;
        let to = feet + Vec3::Y;
        let Some(shell) = pilot.request.hull() else {
            let path = self.route(from, to, None)?;
            let wire = path.fallback(&pilot.cable, feet, offset);
            return Some((path, wire, wire.length(feet + offset)));
        };
        let (wire, length) = self.payout(pilot, feet, offset)?;
        let mut path = self;
        if wire.count > pilot.cable.count {
            // A mast can hook the thin line even when the full-width
            // route remains open on the opposite side. Attach the last
            // suit pose before contact to its original validated prefix.
            if !shell.clear(from, to) {
                return None;
            }
            if path.last() != from {
                path.push(from)?;
            }
            path.contacts[path.count - 1] = wire.count as u8;
            return Some((path, wire, length));
        }
        // Freed contact slots may later be reused by unrelated bends.
        // Do not let a cleared checkpoint acquire a new meaning.
        for guard in &mut path.contacts[2..path.count] {
            if *guard as usize > wire.count {
                *guard = 0;
            }
        }
        // A clear hull chord can pass straight under a high guide,
        // forcing the return span through the shoulder or waist ring.
        // Preserve the outbound turn if a shortcut would take the guide
        // inside the rail radius and closer than *either* endpoint.
        // Endpoints already close to a guide must remain escapable.
        let rounds_guide = |point: Vec3, to: Vec3| {
            if wire.count == 1 {
                return true;
            }
            let a = (point - wire.last()).with_y(0.);
            let b = (to - wire.last()).with_y(0.);
            let axis = b - a;
            let t = (-a.dot(axis) / axis.length_squared().max(1e-12)).clamp(0., 1.);
            let limit = a
                .length_squared()
                .min(b.length_squared())
                .min(super::harness::RADIUS.powi(2));
            // About 1 mm of hysteresis at the ring.
            (a + axis * t).length_squared() + 0.001 >= limit
        };
        if !shell.clear(path.last(), to) || (path.last() != from && !rounds_guide(path.last(), to))
        {
            if !shell.clear(from, to) {
                return None;
            }
            // Tight, convex trim can consume a checkpoint every few
            // centimetres even with dozens of metres left on the drum.
            if !path.lift_tail(shell, from, to, rounds_guide) {
                path.push(from)?;
            }
        }
        while path.count > 2 {
            if path.contacts[path.count - 1] != 0 {
                break;
            }
            let previous = path.points[path.count - 2];
            if !rounds_guide(previous, to)
                || !shell.clear(previous, to)
                || !shell.wire_sweep(previous, path.last(), to, 0.)
            {
                break;
            }
            path.count -= 1;
        }
        Some((path, wire, length))
    }

    // Move only an unpinned recovery waypoint. The physical cable has
    // separate guides and must not be shortened or moved by this step.
    // Both replacement legs must fit the full suit. The three fans prove
    // the new centreline stays on the same side of thin protrusions.
    fn lift_tail(
        &mut self,
        shell: &Hull,
        from: Vec3,
        to: Vec3,
        rounds: impl Fn(Vec3, Vec3) -> bool,
    ) -> bool {
        let i = self.count - 1;
        if self.count < CABLE_SEGMENTS / 2 || self.contacts[i] != 0 || self.last() == from {
            return false;
        }
        let a = self.points[i - 1];
        let b = self.points[i];
        let Some((_, normal)) = shell.probe(b, to - b, 0.) else {
            return false;
        };
        // Lift from the interfering face by a few millimetres. Bound
        // attempts and excursion even when the notch is impassable.
        for rise in [0.004, 0.012, 0.036] {
            let q = b + normal * rise;
            if rounds(a, q)
                && rounds(q, to)
                && shell.clear(q, to)
                && shell.clear(a, q)
                && shell.wire_sweep(a, b, q, 0.)
                && shell.wire_sweep(q, b, from, 0.)
                && shell.wire_sweep(q, from, to, 0.)
            {
                self.points[i] = q;
                return true;
            }
        }
        false
    }

    pub(super) fn payout(self, pilot: &Eva, feet: Vec3, offset: Vec3) -> Option<(Self, f32)> {
        let socket = feet + offset;
        let Some(shell) = pilot.request.hull() else {
            let wire = self.fallback(&pilot.cable, feet, offset);
            return Some((wire, wire.length(socket)));
        };
        let mut wire = pilot.cable;
        if !pilot.clear_wire(shell, wire.last(), feet, offset) {
            let old = pilot.feet + pilot.socket_offset;
            // The pack moves inside the swept volume of the suit. Keep
            // the old ray, then lay down only the short new socket chord.
            if !shell.wire_clear(old, socket) {
                return None;
            }
            // Split the existing span before motion. The old socket
            // moves with the astronaut, so pinning its world position
            // could trap the waist rail when sidestepping. Seed the
            // guide just outside the suit where hardware permits.
            let prior = wire.last();
            let seed = old.lerp(prior, (0.6 / old.distance(prior).max(1.2)).min(0.5));
            let start = if shell.wire_clear(prior, seed)
                && shell.wire_sweep(socket, old, seed, RUNNING_CLEARANCE)
                && super::harness::clear_span(seed, socket, feet, super::Boarding::CABLE_RADIUS)
            {
                seed
            } else {
                old
            };
            wire.push(start)?;
            wire.slide(shell, socket, feet);
            // The seed and slide only verified straight chords. After
            // splitting, the traveller still swings on a circular arc.
            if !pilot.clear_wire(shell, wire.last(), feet, offset) {
                return None;
            }
            // The old span failed the full swept-arc test. A straight
            // chord may still clear the lip by a fraction of a turn.
            // Keep this contact until the next pose, including during
            // any correction of the backpack by the shock absorber.
            return Some((wire, wire.length(socket)));
        }
        // Checking the replacement ray alone would let a line jump a
        // thin mast when both the old and the new legs clear it.
        while wire.count > 1 {
            let previous = wire.points[wire.count - 2];
            // An old guide can still be protecting the suit itself.
            // Keep it until both obstacles are clear, so a rejected
            // shortcut never stalls an otherwise valid recovery leg.
            if !super::harness::release(previous, wire.last(), socket, feet)
                || !shell.wire_clear(previous, socket)
                || !shell.wire_sweep(previous, wire.last(), socket, 0.)
            {
                break;
            }
            // A momentary gap during a turn may close again before the
            // next waypoint. A premature release can hook the opposite
            // lip of a nacelle, so preview the rest of this recovery leg.
            // Also protect recorded bends while the suit is still
            // outbound. A gap at the current pose alone can leave a
            // new contact inside the waist ring on the reverse leg.
            if self.count > 2
                && (pilot.recovery == super::Recovery::Winding
                    || self.contacts[2..self.count].contains(&(wire.count as u8)))
            {
                let target = self.target() + offset;
                if !shell.wire_clear(previous, target)
                    || !shell.wire_sweep(previous, socket, target, 0.)
                {
                    break;
                }
            }
            wire.count -= 1;
        }
        Some((wire, wire.length(socket)))
    }

    // The absorber may project the proposed socket onto a shorter
    // radius. Revalidate the moving span at that final pose. A new
    // guide is fixed *before* motion, dropped guides only leave after
    // it. Their release fans also change with the corrected endpoint.
    pub(super) fn clear_projection(
        &self,
        pilot: &Eva,
        shell: &Hull,
        feet: Vec3,
        offset: Vec3,
    ) -> bool {
        let old = &pilot.cable;
        if self.count >= old.count {
            return pilot.clear_wire(shell, self.last(), feet, offset);
        }
        let end = feet + offset;
        pilot.clear_wire(shell, old.last(), feet, offset)
            && old.points[self.count - 1..old.count].windows(2).all(|p| {
                super::harness::release(p[0], p[1], end, feet)
                    && shell.wire_sweep(p[0], p[1], end, 0.)
            })
    }

    // A vertical suit checkpoint can sit directly under the pilot.
    // When fitting a late shell, move this provisional guide along
    // its incoming span to the plane tangent to the waist traveller.
    // The previous point was never a physical contact on this wire.
    pub(super) fn shift_outboard(&mut self, shell: &Hull, feet: Vec3, offset: Vec3) -> bool {
        let socket = feet + offset;
        let start = self.last();
        let prior = self.points[self.count - 2];
        let normal = offset.with_y(0.);
        let gap = (socket - start).dot(normal);
        let reach = (prior - start).dot(normal);
        if gap <= 0. || reach <= gap {
            return false;
        }
        let candidate = start.lerp(prior, gap / reach);
        if !shell.wire_sweep(socket, start, candidate, 0.) {
            return false;
        }
        self.points[self.count - 1] = candidate;
        true
    }

    // Pull the new guide toward its predecessor as far as the swept
    // outgoing leg permits. All trial triangles are nested, even on a
    // concave shell, so bisection cannot skip the first obstruction.
    pub(super) fn slide(&mut self, shell: &Hull, socket: Vec3, feet: Vec3) {
        let start = self.last();
        let prior = self.points[self.count - 2];
        let mut low = 0.;
        let mut high = 1.;
        // Leave a small running clearance above the 16 mm jacket.
        // A guide exactly tangent to a bevel would create a new bend
        // on almost every substep and accumulate millimetre-long links.
        // Bound uncertainty in metres. Ten halvings used to leave
        // an 11.7 cm interval on a 120 m line. Sixteen suffice for
        // 2 mm even at full payout. Recheck only the unverified fan.
        let span = start.distance(prior);
        let mut verified = start;
        for _ in 0..16 {
            if span * (high - low) <= 0.002 {
                break;
            }
            let mid = (low + high) * 0.5;
            let trial = start.lerp(prior, mid);
            if super::harness::release(socket, start, trial, feet)
                && shell.wire_sweep(socket, verified, trial, RUNNING_CLEARANCE)
            {
                low = mid;
                verified = trial;
            } else {
                high = mid;
            }
        }
        // A rounded lerp need not land exactly on the old ray.
        if shell.wire_clear(prior, verified) {
            self.points[self.count - 1] = verified;
        }
    }
}

impl Eva {
    // At rest above a checkpoint the suit can see the previous guide
    // yet the wire can still wrap around the far side of a lip. A short
    // controlled slide here prevents a fold over an entire nacelle on
    // the following leg. A failed trial spends no motor time.
    pub(super) fn ease_checkpoint(&mut self, dt: f32) -> bool {
        // A clear next leg is not enough if an earlier checkpoint
        // still needs this bend. Let the suit retrace that turn first.
        if self.line.contacts[2..self.line.count].contains(&(self.cable.count as u8)) {
            return false;
        }
        let socket = self.feet + self.socket_offset;
        let old = self.cable.last();
        let length = self.cable.length(socket);
        if self.ease_guide(dt) {
            let mut drum = self.reel;
            if drum.recover(length, self.cable.length(socket), 0., dt) {
                self.reel = drum;
                return true;
            }
            self.cable.points[self.cable.count - 1] = old;
        }
        self.control.unhook = None;
        false
    }

    // At a stationary checkpoint a fold around the end of a railing
    // may obstruct the flat release fan. Draw the contact around
    // the lip first. Both moving legs and the final unwrap have to clear
    // the ship and suit. Never pull a loop through an enclosed eye.
    pub(super) fn ease_guide(&mut self, dt: f32) -> bool {
        let last = self.cable.count - 1;
        // At the lock, both ends are stationary. A fold between two
        // guides can pin the final leg even when that leg itself cannot
        // be shortened. Away from the lock, inner bends may protect an
        // earlier waypoint and must stay fixed.
        let first = if self.feet == super::EXIT && self.line.count == 2 {
            1
        } else {
            last.max(1)
        };
        if let Some((i, target)) = self.control.unhook.take()
            && (first..=last).contains(&i)
        {
            return self.ease_bend(i, Some(target), dt);
        }
        if (first..=last).rev().any(|i| self.ease_bend(i, None, dt)) {
            return true;
        }
        // A pair of adjacent folds may leave no clear shortcut. At
        // the dock, draw the outer bend under tension in short strokes
        // until one of the release fans opens. Require strict progress.
        if first != 1 || last < 3 {
            return false;
        }
        let a = self.cable.points[last - 1];
        let b = self.cable.last();
        let c = self.feet + self.socket_offset;
        let pull = (a - b).normalize_or_zero() + (c - b).normalize_or_zero();
        let step = (super::ReelStatus::MAX_TAKE_UP * dt * 0.5).min(0.016);
        for scale in [1., 0.5, 0.25, 0.125] {
            for axis in [
                pull.normalize_or_zero(),
                Vec3::Y,
                -Vec3::Y,
                Vec3::Z,
                -Vec3::Z,
                Vec3::X,
                -Vec3::X,
            ] {
                let q = b + axis * (step * scale);
                if q.distance(a) + q.distance(c) + 0.0001 < b.distance(a) + b.distance(c)
                    && self.ease_bend(last, Some(q), dt)
                {
                    self.control.unhook = None;
                    return true;
                }
            }
        }
        false
    }

    fn ease_bend(&mut self, i: usize, target: Option<Vec3>, dt: f32) -> bool {
        let Some(shell) = self.request.hull() else {
            return false;
        };
        let a = self.cable.points[i - 1];
        let b = self.cable.points[i];
        let inner = i + 1 < self.cable.count;
        let c = if inner {
            self.cable.points[i + 1]
        } else {
            self.feet + self.socket_offset
        };
        let free =
            |p, q, r| super::harness::release(p, q, r, self.feet) && shell.wire_sweep(p, q, r, 0.);
        let cost = |q: Vec3| q.distance(a) + q.distance(c);
        let length = cost(b);
        // Recheck the whole release fan at the actual rounded pose.
        // Any excess cable becomes slack on the unchanged drum. The
        // last guide is released by payout on its normal motion sweep.
        if inner && shell.wire_clear(a, c) && free(a, b, c) {
            self.cable.points.copy_within(i + 1..self.cable.count, i);
            self.cable.count -= 1;
            return true;
        }
        let goal = if let Some(target) = target {
            target
        } else {
            if !shell.wire_clear(a, c)
                || !super::harness::clear_span(a, c, self.feet, super::Boarding::CABLE_RADIUS)
                || free(a, b, c)
            {
                return false;
            }
            // Do not draw a bend away from an edge it must protect
            // again before reaching the next waypoint.
            if self.feet != super::EXIT
                && !shell.wire_sweep(a, c, self.line.target() + self.socket_offset, 0.)
            {
                return false;
            }
            // Try both sides of the plane of tension, then the
            // three local axes. Require shortening all along
            // the slide: the slope of this convex cost is largest at q.
            let n = (b - a).cross(c - a).normalize_or_zero();
            let pull = (a - b).normalize_or_zero() + (c - b).normalize_or_zero();
            let axes = [
                pull + n,
                pull - n,
                Vec3::Y,
                -Vec3::Y,
                Vec3::Z,
                -Vec3::Z,
                Vec3::X,
                -Vec3::X,
            ];
            let Some(target) = [0.004, 0.008, 0.016, 0.032, 0.064, 0.1, 0.2, 0.4, 0.8, 1.6]
                .into_iter()
                .flat_map(|d| axes.map(|axis| b + axis * d))
                .find(|&q| {
                    let slope = (q - a).normalize_or_zero() + (q - c).normalize_or_zero();
                    cost(q) < length - 0.0001
                        && (q - b).dot(slope) <= 0.
                        && free(a, b, q)
                        && free(c, b, q)
                        && free(a, q, c)
                })
            else {
                return false;
            };
            target
        };
        // Either leg can shorten by the entire displacement. The motor
        // runs once for this tick, independently of trial displacements.
        let step = super::ReelStatus::MAX_TAKE_UP * dt * 0.5;
        let next = if b.distance(goal) <= step {
            goal
        } else {
            b + (goal - b).clamp_length_max(step)
        };
        if b == next || cost(next) > length || !free(a, b, next) || !free(c, b, next) {
            return false;
        }
        self.control.unhook = Some((i, goal));
        self.cable.points[i] = next;
        true
    }
}

// A smooth service loop clamped tangent to the line at both ends.
// Solve for the length of the actual rendered chords, not the ideal
// continuous curve. The solution increases monotonically with height.
fn bow_height<const N: usize>(shape: &[f32; N], span: f32, spare: f32) -> f32 {
    let step = span / N as f32;
    let mut low = 0.;
    let mut high = (span * 0.35).min(0.55);
    // This also caps folding when a bend suddenly releases many metres
    // of wire. Surplus the free span cannot hold stays in the fairlead.
    for _ in 0..15 {
        let height = (low + high) * 0.5;
        let mut used = 0.;
        let mut previous = 0.;
        for &level in shape.iter().skip(1).chain([&0.]) {
            let dy = height * (level - previous);
            used += (step * step + dy * dy).sqrt() - step;
            previous = level;
        }
        if used <= spare {
            low = height;
        } else {
            high = height;
        }
    }
    low
}

impl super::Boarding {
    // The drum and all HUD distances use the taut path plus free slack.
    // Bow only its final, unsupported portion. No contact is displaced.
    pub(in crate::voyage) fn eva_service_loop<const N: usize>(&self) -> Option<[Vec3; N]> {
        let pilot = self.eva.as_ref()?;
        if pilot.cycle < 1. || N < 4 {
            return None;
        }
        let shell = pilot.request.hull()?;
        let end = pilot.feet + pilot.socket_offset;
        let spare = pilot.reel.deployed() - pilot.cable.length(end);
        let guide = pilot.cable.last();
        let tail = end - guide;
        let span = (tail.length() - 0.25).min(2.4);
        if spare <= 0.00005 || span < 0.4 {
            return None;
        }
        let axis = tail.normalize();
        let start = end - axis * span;
        if !shell.wire_clear(guide, start) {
            return None;
        }
        let side = pilot.control.loop_direction(axis, pilot.socket_offset);
        let shape = std::array::from_fn::<_, N, _>(|i| {
            let t = i as f32 / N as f32;
            (4. * t * (1. - t)).powi(2)
        });
        // Allow for the f32 coordinates at full extension.
        let mut height = bow_height(&shape, span, spare - 0.00004);
        // 16t²(1−t)² / (2 min(t,1−t)) <= 32/27. This triangular
        // fan encloses every chord, and the entire continuous deformation
        // back to taut. An off-plane rib must not flatten the service loop.
        let clear = |h: f32| {
            let apex = start.midpoint(end) + side * (h * (32. / 27.));
            shell.wire_sweep(start, end, apex, 0.00004)
        };
        if !clear(height) {
            let mut low = 0.;
            for _ in 0..6 {
                let mid = (low + height) * 0.5;
                if clear(mid) {
                    low = mid;
                } else {
                    height = mid;
                }
            }
            height = low;
        }
        if height < 0.001 {
            return None;
        }
        for _ in 0..9 {
            let arc = std::array::from_fn(|i| {
                start.lerp(end, i as f32 / N as f32) + side * (height * shape[i])
            });
            let mut previous = guide;
            if arc.iter().copied().chain([end]).all(|point| {
                let safe =
                    super::harness::clear_span(previous, point, pilot.feet, Self::CABLE_RADIUS);
                previous = point;
                safe
            }) {
                return Some(arc);
            }
            height *= 0.5;
        }
        None
    }
}
