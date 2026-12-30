//! A freely turning waist carriage decouples the load path from the
//! astronaut's view. The drum ends at the moving eye on the rail.
use super::{Boarding, Eva, Line, Vec3};

pub(super) const HEIGHT: f32 = 0.92;
pub(super) const RADIUS: f32 = 0.465;
// Measured over the tucked skin and propulsion unit, at any yaw.
pub(super) const BODY: f32 = 0.416;
const MAX_RATE: f32 = 12.;

pub(super) fn eye(feet: Vec3, guide: Vec3) -> Vec3 {
    (guide - feet).with_y(0.).normalize_or(Vec3::NEG_X) * RADIUS + Vec3::Y * HEIGHT
}

impl Eva {
    // Let the roller stay put under small sideways loads. This also
    // prevents a servo from pumping energy into a taut pendulum.
    pub(super) fn carriage(&self, dt: f32) -> Vec3 {
        self.carriage_at(self.feet, dt)
    }

    // A HUD prediction may shift the feet along a prospective coast.
    // Use the same guide and play limits as a real carriage movement.
    pub(super) fn carriage_at(&self, feet: Vec3, dt: f32) -> Vec3 {
        let guide = if self.request.hull().is_none() && self.cable.count > 1 {
            self.line.points[..self.line.count]
                .iter()
                .rev()
                .find(|p| (**p - feet).with_y(0.).length() > 0.48)
                .copied()
                .unwrap_or(self.cable.last())
        } else {
            self.cable.last()
        };
        self.turn_eye(guide, feet, dt, self.returning() && feet == super::EXIT)
    }

    pub(super) fn dock_eye(&self, dt: f32) -> Vec3 {
        self.turn_eye(super::TETHER_ANCHOR, self.feet, dt, true)
    }

    pub(super) fn centre_eye(&self, dt: f32) -> Vec3 {
        self.turn_eye(self.cable.last(), self.feet, dt, true)
    }

    fn turn_eye(&self, guide: Vec3, feet: Vec3, dt: f32, centre: bool) -> Vec3 {
        let dir = (guide - feet).with_y(0.);
        let last = self.socket_offset.with_y(0.).normalize_or(Vec3::NEG_X);
        let target = dir.normalize_or(last);
        let x = target.dot(last);
        let y = last.cross(target).y;
        // Mechanical play is continuous: move only by the excess
        // angle. Snapping straight towards the guide whenever friction
        // breaks made even slow orbits advance in visible 4.6 cm steps.
        let play = if centre {
            0.
        } else {
            // At the pressure door the cable must leave the drum
            // through its outboard end cap. Centre the eye before the
            // line becomes nearly parallel to the leaves.
            let room = if guide == super::TETHER_ANCHOR && self.request.hull().is_some() {
                ((dir.length() - 1.9) / 1.1).clamp(0., 1.)
            } else {
                ((dir.length() - RADIUS) / 0.25).clamp(0., 1.)
            };
            room * std::f32::consts::FRAC_PI_2 / 6.
        };
        let max = dt * MAX_RATE;
        let turn = y.atan2(x);
        let excess = (turn.abs() - play).max(0.);
        if excess <= 1e-6 && !centre {
            return self.socket_offset;
        }
        if play == 0. && turn.abs() <= max {
            return target * RADIUS + Vec3::Y * HEIGHT;
        }
        let (s, c) = excess.min(max).copysign(turn).sin_cos();
        (last * c + Vec3::Y.cross(last) * s) * RADIUS + Vec3::Y * HEIGHT
    }
}

// Intersect the segment with a finite height interval before finding
// its closest horizontal approach. A line far above the helmet can pass
// over the suit without being caught by an infinite vertical cylinder.
fn clears(a: Vec3, b: Vec3, lo: f32, hi: f32, r: f32) -> bool {
    if a.y.max(b.y) < lo || a.y.min(b.y) > hi {
        return true;
    }
    let d = b - a;
    let (start, end) = if d.y.abs() > 1e-7 {
        let t = (lo - a.y) / d.y;
        let u = (hi - a.y) / d.y;
        (t.min(u).max(0.), t.max(u).min(1.))
    } else {
        (0., 1.)
    };
    let horizontal = d.with_y(0.);
    let t = (-a.dot(horizontal) / horizontal.length_squared().max(1e-15))
        .max(start)
        .min(end);
    (a.with_y(0.) + horizontal * t).length_squared() >= r * r
}

// The guard consists of the tucked suit, strap and raised lip.
const GUARD: [(f32, f32, f32); 3] = [
    (-0.08, 1.9, BODY),
    (HEIGHT, 1.165, 0.436),
    (HEIGHT - 0.023, HEIGHT + 0.023, 0.447),
];

pub(super) fn clear_span(a: Vec3, b: Vec3, feet: Vec3, r: f32) -> bool {
    let a = a - feet;
    let b = b - feet;
    GUARD
        .into_iter()
        .all(|(lo, hi, radius)| clears(a, b, lo - r, hi + r, radius + r))
}

// Releasing a guide sweeps out an entire triangle. Its three edges
// can all be outside the suit while the interior passes through it.
// Clip to each height interval. The nearest projected point is on
// an original edge, on a new cap edge, or on the cylinder axis.
pub(super) fn release(a: Vec3, b: Vec3, c: Vec3, feet: Vec3) -> bool {
    let [a, b, c] = [a, b, c].map(|p| p - feet);
    let r = Boarding::CABLE_RADIUS;
    let edges = [(a, b), (b, c), (c, a)];
    let [x, y, z] = [a, b, c].map(|p| p.as_dvec3());
    let weights = [y.cross(z).y, z.cross(x).y, x.cross(y).y];
    // A zero projected area is already covered by the clipped edges.
    let [u, v, w] = weights;
    let area = u + v + w;
    let axis = if area != 0. && weights.iter().all(|&t| t * area >= 0.) {
        Some(((x.y * u + y.y * v + z.y * w) / area) as f32)
    } else {
        None
    };
    for (lo, hi, radius) in GUARD {
        let (lo, hi, radius) = (lo - r, hi + r, radius + r);
        if axis.is_some_and(|height| (lo..=hi).contains(&height))
            || edges.iter().any(|&(p, q)| !clears(p, q, lo, hi, radius))
        {
            return false;
        }
        for cap in [lo, hi] {
            let mut cut = edges
                .into_iter()
                .filter(|(p, q)| (p.y < cap) != (q.y < cap))
                .map(|(p, q)| p.lerp(q, (cap - p.y) / (q.y - p.y)).with_y(0.));
            if let (Some(p), Some(q)) = (cut.next(), cut.next())
                && !clears(p, q, 0., 0., radius)
            {
                return false;
            }
        }
    }
    true
}

// Certify a grazing roller arc against each guard separately. The
// upper guide can move centimetres while the jacket alongside the
// rail moves only microns. Expanding the whole wire by the guide's
// travel would reject even a turn which increases that clearance.
fn clears_roller(a: Vec3, b: Vec3, c: Vec3, d: Vec3, mid: Vec3) -> bool {
    if b.y != HEIGHT || d.y != HEIGHT {
        return false;
    }
    let chord = (a.midpoint(c) - mid).with_y(0.);
    let closest = -mid.dot(chord) / chord.length_squared().max(1e-15);
    let r = Boarding::CABLE_RADIUS;
    GUARD.into_iter().all(|(lo, hi, radius)| {
        // Each inflated guard includes the eye height. This bounds
        // how far along any interpolated span can still be inside it.
        let far = if a.y.min(c.y) > hi + r {
            (hi + r - HEIGHT) / (a.y.min(c.y) - HEIGHT)
        } else if a.y.max(c.y) < lo - r {
            (HEIGHT - lo + r) / (HEIGHT - a.y.max(c.y))
        } else {
            1.
        };
        let axis = (mid + chord * closest.clamp(0., far))
            .with_y(0.)
            .normalize_or_zero();
        // Positive support at both ends also bounds the shorter arc
        // between them. The guide moves linearly in the suit frame.
        let eye = b.dot(axis).min(d.dot(axis));
        let guide = a.dot(axis).min(c.dot(axis));
        let limit = radius + r + 0.00001;
        eye >= limit && eye + far * (guide - eye) >= limit
    })
}

// Work in the moving suit frame. Each point on the interpolated wire
// moves by at most the larger endpoint excursion from the middle chord.
// The eye follows a circular arc. Its midpoint bisects the shorter arc,
// so the distance to either endpoint also bounds each half of that arc.
fn swept(a: Vec3, b: Vec3, c: Vec3, d: Vec3, roller: bool, depth: u8) -> bool {
    const R: f32 = Boarding::CABLE_RADIUS;
    if a == c && b == d {
        return true;
    }
    // A common separating plane handles the usual outward ray exactly
    // without expanding the eye through its own rail.
    let side = (b + d).with_y(0.).normalize_or_zero();
    if [a, b, c, d]
        .iter()
        .all(|p| p.dot(side) >= 0.447 + R + 0.00001)
    {
        return true;
    }
    let start = a.midpoint(c);
    let mut end = b.midpoint(d);
    if roller {
        let Some(radial) = end.with_y(0.).try_normalize() else {
            return false;
        };
        end = radial * RADIUS + Vec3::Y * HEIGHT;
    }
    let margin = start
        .distance(a)
        .max(start.distance(c))
        .max(end.distance(b))
        .max(end.distance(d));
    if clear_span(start, end, Vec3::ZERO, R + margin + 0.00001)
        || (roller && clears_roller(a, b, c, d, end))
    {
        return true;
    }
    // A stationary socket in the suit frame makes the swept span an
    // exact triangle. Clip that triangle against the guard instead of
    // losing sub-millimetre passages to the subdivision depth limit.
    if b == d {
        return release(a, b, c, Vec3::ZERO);
    }
    depth > 0
        && clear_span(start, end, Vec3::ZERO, R)
        && swept(a, b, start, end, roller, depth - 1)
        && swept(start, end, c, d, roller, depth - 1)
}

impl Line {
    // Check every persistent wire leg between ticks. New or removed
    // contacts have their own triangular sweep during guide selection.
    pub(super) fn clear_move(&self, pilot: &Eva, feet: Vec3, offset: Vec3) -> bool {
        if !self.clears_suit(feet, offset) {
            return false;
        }
        let old = pilot.feet;
        let common = self.points[..self.count]
            .iter()
            .zip(&pilot.cable.points[..pilot.cable.count])
            .take_while(|(a, b)| a == b)
            .count();
        // Release is evaluated at the end of a tick. Keep the old
        // legs until then, including the one about to come loose.
        let dropping = common == self.count
            && self.count < pilot.cable.count
            && pilot.request.hull().is_some();
        let kept = if dropping { pilot.cable.count } else { common };
        if old != feet
            && !pilot.cable.points[..kept].windows(2).all(|pair| {
                swept(
                    pair[0] - old,
                    pair[1] - old,
                    pair[0] - feet,
                    pair[1] - feet,
                    false,
                    8,
                )
            })
        {
            return false;
        }
        if common == pilot.cable.count && self.count > common && pilot.request.hull().is_some() {
            // Split the old span at the selected guide. Its fixed
            // portion stays in place while the rest follows the eye.
            // Sweep both pieces in the moving frame of the suit.
            let anchor = pilot.cable.last();
            let start = self.last();
            return swept(
                anchor - old,
                start - old,
                anchor - feet,
                start - feet,
                false,
                8,
            ) && swept(
                start - old,
                pilot.socket_offset,
                start - feet,
                offset,
                true,
                8,
            );
        }
        (!dropping && self.last() != pilot.cable.last())
            || swept(
                pilot.cable.last() - old,
                pilot.socket_offset,
                pilot.cable.last() - feet,
                offset,
                true,
                8,
            )
    }
}

impl Eva {
    pub(super) fn clear_jacket(&self, a: Vec3, b: Vec3, r: f32) -> bool {
        if clear_span(a, b, self.feet, r) {
            return true;
        }
        if b.distance_squared(self.feet + self.socket_offset) > 4e-10 {
            return false;
        }
        // The last half metre tapers back to 16 mm. The radial distance
        // along this straight span grows at least as fast as its initial
        // horizontal projection, so an outward ray can widen safely.
        let away = (a - b).normalize_or_zero();
        let radial = self.socket_offset.with_y(0.).normalize_or_zero();
        away.dot(radial) >= (r - Boarding::CABLE_RADIUS) / 0.5
            && clear_span(a, b, self.feet, Boarding::CABLE_RADIUS)
    }
}

impl Line {
    pub(super) fn clears_suit(&self, feet: Vec3, offset: Vec3) -> bool {
        let end = feet + offset;
        self.points[..self.count]
            .iter()
            .copied()
            .zip(self.points[1..self.count].iter().copied().chain([end]))
            .all(|(a, b)| clear_span(a, b, feet, Boarding::CABLE_RADIUS))
    }

    // Staging positions in the shell-less fallback are for the whole
    // astronaut. Remove a waypoint before it reaches the centre of the
    // suit. The programmed lock crossing is already clear to the drum.
    pub(super) fn fallback(mut self, old: &Self, feet: Vec3, offset: Vec3) -> Self {
        // On a clear route the mouth is only a return checkpoint.
        // Reintroducing it as a fixed pulley 1.1 m above the hatch
        // would instantly demand almost a metre of extra cable and
        // cancel the astronaut's coast. Keep actual detours intact.
        if old.count == 1
            && self.count == 2
            && self.last() == super::MOUTH
            && Self::direct().clears_suit(feet, offset)
        {
            return Self::direct();
        }
        while self.count > 1 && self.last().distance(feet + Vec3::Y) < 1.1 {
            self.count -= 1;
        }
        // A vertical staging leg passes through the astronaut's centre
        // by construction. Lead the wire down its exterior instead.
        if self.count > 1 {
            let last = self.last();
            let radial = offset.with_y(0.);
            let gap = (last - feet).with_y(0.).length();
            if gap < RADIUS {
                self.points[self.count - 1] += radial * (1. - gap / RADIUS);
            }
        }
        self
    }
}

impl Boarding {
    pub(in crate::voyage) const RAIL_HEIGHT: f32 = HEIGHT;
    #[cfg(test)]
    pub(in crate::voyage) const RAIL_RADIUS: f32 = RADIUS;
}

#[cfg(test)]
mod tests {
    use super::super::{Recovery, Reel, TETHER_ANCHOR, THRESHOLD};
    use super::*;

    #[test]
    fn lifting_the_wire_past_the_rail_can_turn_and_translate_together() {
        // A guide below the starboard hatch. The jacket starts about
        // 44 microns clear of the raised lip and lifts away throughout
        // the turn. Holding the old roller while translating would clip.
        let guide = Vec3::new(9.564264, -2.1319566, -12.903275);
        let a = guide - Vec3::new(9.048759, -6.7024236, -12.449286);
        let c = guide - Vec3::new(9.054087, -6.7126923, -12.409861);
        let b = Vec3::new(0.42206547, HEIGHT, 0.19515578);
        let d = Vec3::new(0.43684494, HEIGHT, 0.1593471);
        for i in 0..=256 {
            let t = i as f32 / 256.;
            let eye = b.lerp(d, t).with_y(0.).normalize() * RADIUS + Vec3::Y * HEIGHT;
            assert!(clear_span(
                a.lerp(c, t),
                eye,
                Vec3::ZERO,
                Boarding::CABLE_RADIUS
            ));
        }
        assert!(swept(a, b, c, d, true, 8));
        assert!(!swept(a, b, c, b, true, 8));
    }

    #[test]
    fn guide_release_tests_the_interior_and_cap_edges_of_the_fan() {
        let a = Vec3::new(-0.5, HEIGHT, 15.);
        let b = Vec3::new(-0.5, HEIGHT, -15.);
        let socket = Vec3::new(RADIUS, HEIGHT, 0.);
        for (p, q) in [(a, b), (b, socket), (a, socket)] {
            assert!(clear_span(p, q, Vec3::ZERO, Boarding::CABLE_RADIUS));
        }
        assert!(!release(a, b, socket, Vec3::ZERO));
        assert!(release(a, b, socket, -Vec3::Y));
        // The triangle misses the axis at all suit heights and all
        // three edges miss. The helmet still intersects the cap cut.
        let [p, q, r] = [
            Vec3::new(0.1, 2.1, 0.),
            Vec3::new(1., 0., 7.),
            Vec3::new(1., 0., -7.),
        ];
        for (x, y) in [(p, q), (q, r), (p, r)] {
            assert!(clear_span(x, y, Vec3::ZERO, Boarding::CABLE_RADIUS));
        }
        assert!(!release(p, q, r, Vec3::ZERO));
    }

    #[test]
    fn fixed_traveller_keeps_a_grazing_wire_clear_at_the_boot() {
        let socket = Vec3::new(RADIUS, HEIGHT, 0.);
        for gap in [-0.00002, 0.00002] {
            let a = Vec3::new(BODY + Boarding::CABLE_RADIUS + gap, 0.05, -0.05);
            let c = a.with_z(0.05);
            for end in [a, c] {
                assert!(clear_span(end, socket, Vec3::ZERO, Boarding::CABLE_RADIUS));
            }
            assert_eq!(swept(a, socket, c, socket, true, 8), gap > 0.);
        }
    }

    #[test]
    fn traveller_follows_a_continuous_orbit_without_cutting_a_corner() {
        for hz in [120, 144, 240, 500] {
            let mut pilot = Eva {
                feet: TETHER_ANCHOR + Vec3::X * 3. - Vec3::Y * HEIGHT,
                door: THRESHOLD,
                cycle: 1.,
                recovery: Recovery::Free,
                line: Line::direct(),
                cable: Line::direct(),
                control: Default::default(),
                reel: Reel::at(3.),
                socket_offset: Vec3::NEG_X * RADIUS + Vec3::Y * HEIGHT,
                request: Default::default(),
            };
            let dt = 1. / hz as f32;
            for i in 1..=4 * hz {
                let angle = i as f32 * dt * std::f32::consts::PI;
                let (s, c) = angle.sin_cos();
                let next = pilot.carriage(dt);
                // No ratcheting at the edge of the free-play sector.
                assert!(
                    next.distance(pilot.socket_offset)
                        <= std::f32::consts::PI * dt * RADIUS + 0.00001
                );
                assert!((next.with_y(0.).length() - RADIUS).abs() < 1e-6);
                pilot.socket_offset = next;
                pilot.feet = TETHER_ANCHOR + Vec3::new(c * 3., s * 1.2 - HEIGHT, s * 3.);
                assert!(pilot.cable.clears_suit(pilot.feet, next));
            }
        }
    }

    #[test]
    fn every_leg_must_clear_the_suit_even_if_the_last_eye_faces_outward() {
        let feet = TETHER_ANCHOR + Vec3::X * 2. - Vec3::Y * HEIGHT;
        let mut wire = Line::direct();
        let offset = eye(feet, TETHER_ANCHOR);
        assert!(wire.clears_suit(feet, offset));
        assert!(!wire.clears_suit(feet, offset.with_x(RADIUS)));
        wire.points[1] = TETHER_ANCHOR + Vec3::X * 4.;
        wire.count = 2;
        assert!(!wire.clears_suit(feet, offset.with_x(RADIUS)));
        let end = feet + offset;
        for y in [-1., 3.] {
            assert!(!clear_span(
                end,
                feet + Vec3::Y * y,
                feet,
                Boarding::CABLE_RADIUS
            ));
            assert!(clear_span(
                end,
                end + Vec3::Y * y,
                feet,
                Boarding::CABLE_RADIUS
            ));
        }
    }
}

#[test]
fn moving_past_a_fixed_span_cannot_slice_through_the_edge_of_the_rail() {
    // A 10 cm boost tick. The endpoint poses miss by 1.7 mm, but the
    // centre passes 1 mm inside the swept jacket at the waist.
    let post = Vec3::X * 0.462;
    let a = post + Vec3::Z * 0.05;
    let b = a + Vec3::Y * 2.;
    let c = post - Vec3::Z * 0.05;
    let d = c + Vec3::Y * 2.;
    assert!(clear_span(a, b, Vec3::ZERO, Boarding::CABLE_RADIUS));
    assert!(clear_span(c, d, Vec3::ZERO, Boarding::CABLE_RADIUS));
    assert!(!swept(a, b, c, d, false, 8));
    let free = Vec3::X * 0.002;
    assert!(swept(a + free, b + free, c + free, d + free, false, 8));
}
