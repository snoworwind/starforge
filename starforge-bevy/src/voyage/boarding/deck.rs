//! Walkable surfaces and solid barriers, in ship-local metres. All four
//! airframes use the same undercarriage, transfer deck and pressure cabin.
use super::*;

pub(super) const GROUND: f32 = -ships::GROUND_CLEARANCE;
pub(super) const APRON: f32 = ships::PLATFORM_FLOOR;
pub(super) const TRANSFER: f32 = ships::LOWER_DECK;
pub(super) const BRIDGE: f32 = ships::UPPER_DECK;
pub(in crate::voyage) const INNER: Vec2 = Vec2::new(0., -12.);
pub(in crate::voyage) const OUTER: Vec2 = Vec2::new(10.90, -12.);
pub(super) const STANDING: Vec2 = Vec2::new(0., -17.35);
pub(super) const SEAT: Vec2 = Vec2::new(0., -18.68);
pub(super) const EYE: f32 = 1.55;
const SUIT: f32 = 0.38; // Half width including shoulders and life support.
const GEAR: [(f32, f32); 3] = [(3.723, -22.7), (6.012, -3.113), (9.716, 20.263)];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Deck {
    Ground,
    Passage,
    Bridge,
}

/// Signed distance from the rectangular lip before the boot transition.
pub(in crate::voyage) fn platform_edge(p: Vec2) -> f32 {
    // The handrails narrow the walking corridor, but steel extends
    // to x=12.55. Never lower boots before they pass its outer face.
    let d = (p - OUTER).abs() - Vec2::new(1.65, 1.08);
    d.max_element()
}

pub(in crate::voyage) fn on_platform(log: &Journal) -> bool {
    log.walker
        .is_some_and(|p| platform_edge(local(log.ship, p).xz()) < 0.31)
}

impl Deck {
    pub(super) fn at(p: Vec3) -> Self {
        // Altitude alone cannot distinguish a distant hillside from a cabin.
        if p.x.abs() < 13. && p.z > -21. && p.z < -9. {
            if p.y > (TRANSFER + BRIDGE) * 0.5 {
                return Self::Bridge;
            }
            if p.y > (APRON + TRANSFER) * 0.5 {
                return Self::Passage;
            }
        }
        if p.x.abs() < 7.5 && (-9.0..19.0).contains(&p.z) && (p.y - TRANSFER).abs() < 1. {
            return Self::Passage;
        }
        Self::Ground
    }

    pub(super) fn height(self, p: Vec2) -> f32 {
        match self {
            Self::Ground => {
                // Taper the 17 cm platform lip over the boot's stride.
                APRON.lerp(GROUND, smooth(platform_edge(p) / 0.31))
            }
            Self::Passage => TRANSFER,
            Self::Bridge => BRIDGE,
        }
    }

    pub(super) fn clear(self, q: Vec2) -> bool {
        match self {
            Self::Ground => !undercarriage(q, SUIT),
            Self::Passage => {
                // Keep the suit clear of the door jambs and the outboard rail.
                let dz = (q.y - INNER.y).abs();
                let transfer =
                    (-0.89..=12.10).contains(&q.x) && (dz <= 0.65 || (dz <= 0.89 && q.x <= 1.12));
                let lift_controls = q - Vec2::new(-1.30, -12.);
                (transfer || lower_deck(q)) && !rect(lift_controls, 0.14, 0.28, SUIT)
            }
            Self::Bridge => {
                let x = q.x.abs();
                let in_trunk = x <= 0.79 && (-15.72..=-11.12).contains(&q.y);
                let in_cabin = x <= 4.45 && (-18.05..=-15.62).contains(&q.y);
                let near_controls = x <= 1.38 && (-18.45..=-17.9).contains(&q.y);
                (in_trunk || in_cabin || near_controls)
                    && !rect(q - SEAT, 0.47, 0.54, SUIT)
                    && !rect(Vec2::new(x - 2.418, q.y + 17.842), 0.47, 0.54, SUIT)
            }
        }
    }
}

/// A hillside can share the height of the deck without entering the hull.
/// Include the pads while the lift aligns a passenger with the passage.
pub(in crate::voyage) fn on_lower_deck(p: Vec3) -> bool {
    let q = p.xz();
    (p.y - TRANSFER).abs() < 0.1 && (Deck::Passage.clear(q) || inner_pad(q) || outer_pad(q))
}

/// Circle against a rounded rectangular footprint. The articulated knee
/// reaches further inboard at head height than its contact shoe does.
fn rect(delta: Vec2, x: f32, z: f32, radius: f32) -> bool {
    let d = (delta.abs() - Vec2::new(x, z)).max(Vec2::ZERO);
    d.length_squared() < radius * radius
}

/// Coordinates match tools/voyage_deck.py and voyage_rooms.py. Rectangular
/// walkable bays include the suit margin and trim. Portal strips overlap the
/// adjoining bays, so diagonal strides can slide along the door returns.
pub(in crate::voyage) fn lower_deck(q: Vec2) -> bool {
    let x = q.x.abs();
    let z = q.y;
    if x <= 0.83 && (-12.0..=6.65).contains(&z) {
        return true;
    }
    if x <= 2.15 && (z + 3.).abs() <= 0.91 {
        return true;
    }
    if x > 6.86 {
        return false;
    }
    // Mirror the port bunk and starboard lockers. The table and aft stacks
    // have their own footprints, set back from the equipment aisle.
    let hits = |cx, cz, hx, hz| rect(Vec2::new(x - cx, z - cz), hx, hz, SUIT);
    if x >= 2.09 && (-6.96..=5.26).contains(&z) {
        // Only the inboard side of the dinette has chairs. Leave the
        // port observation aisle open between the table and glazing.
        let aft = if q.x < 0. {
            hits(3.75, 4.275, 1.45, 1.275)
        } else {
            hits(4.5, 4.275, 2.2, 1.275)
        };
        return !hits(6.675, -2.75, 0.75, 4.75) && !aft;
    }
    // Full walk-around service aisle between the core and the two nacelles.
    (6.54..=18.46).contains(&z)
        && q.distance_squared(Vec2::new(0., 13.)) >= (2.10 + SUIT).powi(2)
        && !hits(0., 11.12, 0.73, 0.35)
        && !hits(6., 13., 1.4, 4.53)
}

pub(in crate::voyage) fn undercarriage(p: Vec2, radius: f32) -> bool {
    let x = p.x.abs();
    if x > 14. || p.y.abs() > 26. {
        return false;
    }
    for (axis, z) in GEAR {
        let shoe = Vec2::new(x - axis - 1.126, p.y - z - 0.725);
        let knee = Vec2::new(x - axis - 0.537, p.y - z - 0.431);
        if rect(shoe, 0.91, 1.37, radius + 0.164) || rect(knee, 0.98, 0.43, radius) {
            return true;
        }
    }
    let lift = p - OUTER;
    // The inboard side is the shaft. The only way onto the pad is between
    // the two yellow stanchions on the right-hand (starboard) side.
    rect(lift + Vec2::new(1.56, 0.), 0.15, 1.47, radius)
        || rect(Vec2::new(lift.x, lift.y.abs() - 1.38), 1.55, 0.10, radius)
}

/// Follow the surface with actual headroom. The static keel is at Y ≥ −6.70.
/// Ground walkers can pass under it, but their offset chase camera cannot.
pub(super) fn camera_length(origin: Vec3, delta: Vec3) -> f32 {
    if origin.x.abs() > 31. || origin.z.abs() > 46. {
        return 1.;
    }
    for i in 1..=32 {
        let p = origin + delta * (i as f32 / 32.);
        if undercarriage(p.xz(), 0.17) || (p.y > -6.91 && p.x.abs() < 24.5 && p.z.abs() < 39.) {
            return ((i - 1) as f32 / 32. - 0.045).max(0.);
        }
    }
    1.
}

pub(super) fn inner_pad(q: Vec2) -> bool {
    (q - INNER).abs().max_element() <= 1.13
}
pub(super) fn outer_pad(q: Vec2) -> bool {
    let d = (q - OUTER).abs();
    d.x <= 1.25 && d.y <= 0.96
}
pub(super) fn controls(q: Vec2) -> bool {
    q.distance_squared(SEAT) < 1.88 * 1.88 && q.x.abs() < 1.48
}

pub(super) fn level_axes(ship: Position) -> DMat3 {
    ship.frame() * DMat3::from_rotation_y(f64::from(ship.yaw))
}

// Only a parked hull transfers its tilt into the planet-fixed boot
// coordinates. During flight the camera and model carry attitude instead.
// The previous position alone must suffice for carry() at touchdown.
pub(super) fn axes(ship: Position) -> DMat3 {
    let level = level_axes(ship);
    if parked_hull(ship) {
        level * DMat3::from_quat(terrain::stance(ship).as_dquat().normalize())
    } else {
        level
    }
}

fn parked_hull(ship: Position) -> bool {
    ship.pitch == 0.
        && crate::voyage::nav::landable(ship.body)
        && ship.altitude < 40_000.
        && (ship.altitude
            - terrain::height(ship.body, ship.up)
            - f64::from(ships::GROUND_CLEARANCE))
        .abs()
            < 0.001
}

// Keep deck heights and lift phases in crew packets independent of the
// lower stop. The upper lock is fixed, and the entire ground transition
// stays in one local chart. Outside it, fade to the ordinary hull frame.
fn stop_delta(ship: Position, q: Vec2) -> f32 {
    let edge = platform_edge(q);
    if edge >= 0.62 || !parked_hull(ship) {
        return 0.;
    }
    terrain::lift_shift(ship) * (1. - smooth((edge - 0.31) / 0.31))
}

pub(in crate::voyage) fn physical(ship: Position, mut point: Vec3) -> Vec3 {
    if point.y < TRANSFER {
        let travel = ((TRANSFER - point.y) / (TRANSFER - APRON)).min(1.);
        point.y += travel * stop_delta(ship, point.xz());
    }
    point
}

pub(in crate::voyage) fn nominal(ship: Position, mut point: Vec3) -> Vec3 {
    if point.y < TRANSFER {
        let shift = stop_delta(ship, point.xz());
        let travel = ((TRANSFER - point.y) / (TRANSFER - APRON - shift)).min(1.);
        point.y -= travel * shift;
    }
    point
}

pub(super) fn rigid(ship: Position, p: Position) -> Vec3 {
    (axes(ship).transpose() * (p.world() - ship.world())).as_vec3()
}

pub(in crate::voyage) fn local(ship: Position, p: Position) -> Vec3 {
    nominal(ship, rigid(ship, p))
}

pub(super) fn global(ship: Position, q: Vec2, y: f32) -> DVec3 {
    ship.world() + axes(ship) * physical(ship, Vec3::new(q.x, y, q.y)).as_dvec3()
}

/// The deck is a plane, even on a small moon. Solve for the exact spherical
/// point under the boot, including curvature, then parallel-transport east.
pub(in crate::voyage) fn place(ship: Position, p: &mut Position, q: Vec2, y: f32) {
    let v = global(ship, q, y);
    p.up = v.normalize();
    p.east = (p.east - p.up * p.up.dot(p.east)).normalize();
    p.altitude = v.length() - ship.radius();
}

/// Spread a short correction over a few rendered steps. Limit the
/// correction to a clear path on one level. A join, a lift movement or
/// an unseen turn around furniture cannot be replayed as a straight walk.
pub(in crate::voyage) fn catch_up(start: Vec3, end: Vec3, dt: f32) -> Vec3 {
    let distance = start.distance(end);
    let stride = (dt * 9.).clamp(0.20, 0.90);
    if distance <= stride || distance > 3.8 || (start.y - end.y).abs() > 0.01 {
        return end;
    }
    let deck = Deck::at(end);
    if deck == Deck::Ground || (deck.height(end.xz()) - end.y).abs() > 0.01 {
        return end;
    }
    let steps = (distance / 0.12).ceil() as u32;
    if (0..=steps).any(|i| !deck.clear(start.xz().lerp(end.xz(), i as f32 / steps as f32))) {
        return end;
    }
    start.lerp(end, stride / distance)
}

/// A pair can walk straight through the pressure door on separate sides.
/// Larger crews stand in staggered rows to clear the shaft and stanchions.
pub(in crate::voyage) fn lift_offset(outer: bool, slot: Option<usize>) -> Vec2 {
    let Some(slot) = slot else { return Vec2::ZERO };
    if outer {
        let (x, dz) = [(-0.28, 0.41), (0.45, 0.64), (-1., 0.64), (1.18, 0.41)][(slot / 2) % 4];
        Vec2::new(x, if slot % 2 == 0 { -dz } else { dz })
    } else {
        let (x, z) = [
            (0., -0.49),
            (0., 0.49),
            (-0.77, -0.76),
            (0.77, 0.76),
            (-0.77, 0.76),
            (0.77, -0.76),
            (-0.77, 0.),
            (0.77, 0.),
        ][slot % 8];
        Vec2::new(x, z)
    }
}
