//! Swept clearance for the six moving legs. The complete extended envelope
//! contains every partial deployment. Each strut pivots about y=-5.96,
//! and only the last half metre of strictly vertical travel is reserved
//! for seating the octagonal pressure pads against the exact geology.
use super::*;

// Four signed cell coordinates, then five i16 heights at the stops
// chosen in tools/voyage_contact.py (including maximum rebound).
const STRUT_RECORD: usize = 14;

#[derive(Clone, Copy)]
pub(super) struct Jack {
    stroke: f32,
    pub shoe: Column,
    pub brace: Column,
}

impl Jack {
    pub(super) fn build(foot: Vec2, stroke: f32) -> Self {
        let stroke = stroke.clamp(-MAX_STROKE, MAX_STROKE);
        let floor = -ships::GROUND_CLEARANCE + stroke;
        let volume = |x: f32, bottom: f32, w: f32, d: f32| {
            let half_y = (-5.50 - bottom) * 0.5;
            Column {
                center: Vec3::new(foot.x + x, bottom + half_y, foot.y),
                half: Vec3::new(w, half_y, d),
            }
        };
        Self {
            stroke,
            shoe: volume(0., floor, 1.125, 1.625),
            // The diagonal support and actuator sit on the inboard side.
            brace: volume(-foot.x.signum() * 0.5625, floor + 0.56, 1.6875, 2.375),
        }
    }

    // Inboard supports do not fill the space between the shaft and
    // ground. Resolve coarse hits against the mirrored 125 mm contact
    // map baked from all 24 rigs. The minimum of affine vertex heights
    // is concave, so a chord between sampled strokes is conservative.
    fn sections(self) -> impl Iterator<Item = (Column, f32)> {
        const MAP: &[u8] = include_bytes!("strut.bin");
        const { assert!(MAP.len().is_multiple_of(STRUT_RECORD)) };
        let foot = self.shoe.center.xz();
        let floor = -ships::GROUND_CLEARANCE + self.stroke;
        let span = self.stroke.abs();
        let (inner, outer, t) = if span <= 1.8 {
            (8, if self.stroke < 0. { 6 } else { 10 }, span / 1.8)
        } else {
            let (a, b) = if self.stroke < 0. { (6, 4) } else { (10, 12) };
            (a, b, (span - 1.8) / (MAX_STROKE - 1.8))
        };
        MAP.as_chunks::<STRUT_RECORD>().0.iter().map(move |record| {
            let read = |i: usize| i16::from_le_bytes([record[i], record[i + 1]]) as f32 * 0.01;
            let fitted = read(inner).lerp(read(outer), t).max(floor);
            // Every intermediate deployment is a convex combination of
            // the fitted and retracted bounds about the fixed trunnion.
            let nested = -5.96 * 0.92 + 0.08 * fitted;
            let bottom = fitted.min(nested);
            let local = |i: usize| record[i] as i8 as f32 * 0.125;
            let a = Vec2::new(local(0), local(1));
            let b = Vec2::new(local(2), local(3));
            let r = (b - a) * 0.5;
            let q = foot + (a + r) * Vec2::new(foot.x.signum(), 1.);
            let h = (-5.50 - bottom) * 0.5;
            let col = Column {
                center: Vec3::new(q.x, bottom + h, q.y),
                half: Vec3::new(r.x, h, r.y),
            };
            let stop = if bottom < floor + 0.56 {
                SETTLE
            } else {
                ships::GROUND_CLEARANCE
            };
            (col, stop)
        })
    }

    pub(super) fn contact<T>(self, mut inspect: impl FnMut(Column, f32) -> Option<T>) -> Option<T> {
        if inspect(self.shoe, SETTLE).is_none()
            && inspect(self.brace, ships::GROUND_CLEARANCE).is_none()
        {
            return None;
        }
        self.sections().find_map(|(c, stop)| inspect(c, stop))
    }

    pub(super) fn handoff(self) -> Self {
        Self::build(self.shoe.center.xz(), self.stroke.min(0.))
    }
}

// Sweep both strokes of the boarding car separately. The horizontal
// slide into the lock can only occur at the upper stop. Include the
// inboard hydraulic guides in the vertical envelope.
pub(super) fn lift(shift: f32) -> [Column; 3] {
    let bounds = |lo: Vec3, hi: Vec3| Column {
        center: (lo + hi) * 0.5,
        half: (hi - lo) * 0.5,
    };
    let floor = -ships::GROUND_CLEARANCE + shift;
    [
        bounds(
            Vec3::new(9.25, floor, -13.52),
            Vec3::new(12.56, -1.23, -10.48),
        ),
        bounds(
            Vec3::new(9.16, floor + 0.14, -13.59),
            Vec3::new(9.75, -2.67, -10.41),
        ),
        bounds(
            Vec3::new(5.59, -2.84, -13.52),
            Vec3::new(12.56, -1.23, -10.48),
        ),
    ]
}

// Lateral transfers fly with the neutral rig and no per-foot stroke.
// Cover all deployment states with the same measured dimensions.
#[cfg(test)]
pub(super) fn airborne() -> impl Iterator<Item = Column> {
    FEET.into_iter()
        .flat_map(|q| Jack::build(q, 0.).sections().map(|(col, _)| col))
        .chain(lift(0.))
}

// Interior hits only open a branch. A leaf can stop the whole walk
// when a contact is confirmed or the available escape height reaches zero.
pub(super) fn walk(mut inspect: impl FnMut(Column, bool) -> Option<()>) -> Option<()> {
    for q in FEET {
        let leg = Jack::build(q, 0.);
        if inspect(leg.shoe, false).is_some() || inspect(leg.brace, false).is_some() {
            for (col, _) in leg.sections() {
                if inspect(col, true).is_some() {
                    return Some(());
                }
            }
        }
    }
    lift(0.).into_iter().find_map(|col| inspect(col, true))
}

pub(super) fn blocked(mut hit: impl FnMut(Column) -> bool) -> bool {
    walk(|col, _| hit(col).then_some(())).is_some()
}

pub(super) fn fitted(p: Position) -> [Jack; 6] {
    let shifts = footing(p);
    std::array::from_fn(|i| Jack::build(FEET[i], shifts[i]))
}

#[cfg(test)]
mod tests;

#[cfg(test)]
pub(in crate::voyage) fn check_vertex(i: usize, shift: f32, vertex: Vec3, on_sole: bool) {
    let jack = Jack::build(FEET[i], shift);
    let contained = |col: Column| {
        (vertex - col.center)
            .abs()
            .cmple(col.half + Vec3::splat(1e-5))
            .all()
    };
    assert!(
        contained(jack.shoe) || contained(jack.brace),
        "leg={i} shift={shift} point={vertex:?}"
    );
    if on_sole {
        let local = vertex.xz() - FEET[i];
        assert!(
            tread_points().any(|v| v.xz().distance(local) < 0.00002),
            "missing pad vertex {local:?}"
        );
    }
}

#[cfg(test)]
pub(in crate::voyage) fn check_lift_vertex(platform: bool, vertex: Vec3) {
    let contains = |col: Column, at: Vec3| {
        assert!(
            (at - col.center)
                .abs()
                .cmple(col.half + Vec3::splat(1e-5))
                .all(),
            "car vertex {vertex:?} moved to {at:?}, outside {col:?}"
        );
    };
    // Each deployment phase moves along a segment in a convex box.
    // Checking the two endpoints therefore covers every intermediate pose.
    for shift in [apron::MIN, 0., apron::MAX] {
        let [plate, guide, slide] = lift(shift);
        if platform {
            contains(plate, vertex + Vec3::Y * shift);
            let upper = vertex + Vec3::Y * (ships::LOWER_DECK - ships::PLATFORM_FLOOR);
            contains(plate, upper);
            contains(slide, upper);
            contains(slide, upper - Vec3::X * 3.66);
        } else {
            let weight = ((-2.68 - vertex.y) / 7.552).clamp(0., 1.);
            contains(guide, vertex + Vec3::Y * shift * weight);
        }
    }
}
