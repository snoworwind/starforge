//! The starboard boarding car is a seventh, independent terrain contact.
//! Solve along the inclined guides, not along planetary up. Keep the
//! terrain unchanged and reserve a small air gap under the moving plate.
use super::*;

pub(super) const MIN: f32 = -1.20;
pub(super) const MAX: f32 = 1.60;
const AIR: f32 = 0.012;
const EDGE: Vec2 = Vec2::new(9.25, -13.52);
const SIZE: Vec2 = Vec2::new(3.31, 3.04);

pub(super) fn fit(tilt: Quat, probe: impl Fn(Vec3) -> f32) -> Option<f32> {
    let axis = tilt * Vec3::Y;
    let bottom = |q: Vec2| tilt * Vec3::new(q.x, -ships::GROUND_CLEARANCE, q.y);
    let mut shift = (probe(bottom(EDGE + SIZE * 0.5)) + AIR) * axis.y;
    // Moving the car horizontally on a slope can change the supporting
    // feature. Re-evaluate the complete footprint after each correction.
    for _ in 0..7 {
        if !shift.is_finite() || shift.abs() > 4. {
            return None;
        }
        let offset = shift * axis;
        let mut peak = f32::NEG_INFINITY;
        let mut point = EDGE;
        let mut visit = |q: Vec2| {
            let gap = probe(bottom(q) + offset);
            if gap > peak {
                peak = gap;
                point = q;
            }
        };
        for i in 0..=20 {
            for j in 0..=20 {
                visit(EDGE + SIZE * (Vec2::new(i as f32, j as f32) / 20.));
            }
        }
        for step in [0.08, 0.04, 0.02] {
            let best = point;
            for i in -1..=1 {
                for j in -1..=1 {
                    let q = best + step * Vec2::new(i as f32, j as f32);
                    let q = q.clamp(EDGE, EDGE + SIZE);
                    let gap = probe(bottom(q) + offset);
                    if gap > peak {
                        peak = gap;
                        point = q;
                    }
                }
            }
        }
        if (peak + AIR).abs() < 0.0005 {
            return (MIN..=MAX).contains(&shift).then_some(shift);
        }
        shift += (peak + AIR) * axis.y;
    }
    None
}

// A flat underside can be fully clear but leave a drop beyond the
// starboard opening. Check the first boot landing across the whole gap
// between the handrails. These are vertical heights above the terrain.
pub(super) fn exit_safe(tilt: Quat, shift: f32, mut probe: impl FnMut(Vec3) -> f32) -> bool {
    for i in 0..=3 {
        for j in -5..=5 {
            let q = Vec3::new(
                12.56 + i as f32 * 0.08,
                ships::PLATFORM_FLOOR + shift,
                -12. + j as f32 * 0.16,
            );
            let step = -probe(tilt * q);
            if !(-0.18..=0.65).contains(&step) {
                return false;
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_open_plate_can_hide_an_unwalkable_drop_beyond_its_lip() {
        for relief in [-1., 0.13, 0.32, 0.89] {
            let surface = |p: Vec3| {
                let drop = if p.x > 12.60 && p.z < -12.54 {
                    relief
                } else {
                    0.
                };
                -ships::GROUND_CLEARANCE - p.y - drop
            };
            let shift = fit(Quat::IDENTITY, surface).unwrap();
            assert_eq!(
                exit_safe(Quat::IDENTITY, shift, surface),
                (0.0..0.45).contains(&relief)
            );
        }
    }

    #[test]
    fn tilted_slide_rechecks_the_corner_that_carries_the_car() {
        let tilt = Quat::from_rotation_z(-0.29);
        let normal = tilt * Vec3::Y;
        for offset in [-0.84, 0.17, 1.26] {
            let ridge = tilt * Vec3::new(12.56, -ships::GROUND_CLEARANCE, -10.48);
            let gap = |v: Vec3| {
                let d = v - ridge;
                offset + 0.2 * d.x + 0.3 * d.z - d.y
            };
            let expected = (offset + AIR) / (normal.y - 0.2 * normal.x);
            let actual = fit(tilt, gap).unwrap();
            assert!((actual - expected).abs() < 0.001);
        }
        for offset in [-1.23, 1.62] {
            assert!(fit(Quat::IDENTITY, |p| offset - p.y - ships::GROUND_CLEARANCE).is_none());
        }
    }

    #[test]
    fn all_five_anchors_clear_the_real_plate_with_a_small_gap() {
        for body in 0..5 {
            let mut ship = Position::anchor(body);
            ship.pitch = 0.;
            ship.altitude = height(body, ship.up) + f64::from(ships::GROUND_CLEARANCE);
            let shift = lift_shift(ship);
            let basis = ship.frame()
                * bevy::math::DMat3::from_rotation_y(ship.yaw as f64)
                * bevy::math::DMat3::from_quat(stance(ship).as_dquat().normalize());
            let mut min = f64::INFINITY;
            for col in 0..=66 {
                for row in 0..=60 {
                    let v = Vec3::new(
                        9.26 + 3.29 * col as f32 / 66.,
                        -ships::GROUND_CLEARANCE + shift,
                        -13.514 + 3.028 * row as f32 / 60.,
                    );
                    let world = ship.world() + basis * v.as_dvec3();
                    let gap = world.length() - ship.radius() - height(body, world.normalize());
                    min = min.min(gap);
                }
            }
            eprintln!("body={body} shift={shift:.5} gap={min:.5}");
            assert!((0.005..0.03).contains(&min));
        }
    }
}
