//! Three sibling pivots per digit. Propagate each rotation from the palm
//! through the proximal, middle and distal sections in bind space.
use super::*;

const LEFT: usize = 15;
const RIGHT: usize = 30;
const PIVOTS: [[Vec3; 3]; 5] = [
    [
        Vec3::new(0.302, 0.797, -0.124),
        Vec3::new(0.302, 0.755, -0.127),
        Vec3::new(0.29, 0.73, -0.126),
    ],
    [
        Vec3::new(0.302, 0.799, -0.0998),
        Vec3::new(0.302, 0.75322, -0.10307),
        Vec3::new(0.28892, 0.72597, -0.10198),
    ],
    [
        Vec3::new(0.302, 0.801, -0.0756),
        Vec3::new(0.302, 0.759, -0.0786),
        Vec3::new(0.29, 0.734, -0.0776),
    ],
    [
        Vec3::new(0.302, 0.803, -0.0514),
        Vec3::new(0.302, 0.76898, -0.05383),
        Vec3::new(0.29228, 0.74873, -0.05302),
    ],
    [
        Vec3::new(0.286, 0.846, -0.112),
        Vec3::new(0.271, 0.821, -0.136),
        Vec3::new(0.255, 0.801, -0.142),
    ],
];
pub(super) fn bind(b: &mut [Vec3; JOINTS]) {
    for (i, p) in PIVOTS.iter().flatten().enumerate() {
        b[RIGHT + i] = *p;
        b[LEFT + i] = p.with_x(-p.x);
    }
}

// Angles are relative to the glove's already partially curled bind pose.
// The two flat throttle pads need a later bend than the round stick.
const QUADRANT: [[f32; 3]; 5] = [
    [0.342, 0.214, 0.110],
    [0.290, 0.279, 0.204],
    [0.239, 0.173, 0.132],
    [0.184, 0.015, 0.030],
    [0.047, 0.376, 0.271],
];
const STICK: [[f32; 3]; 5] = [
    [0.372, 0.141, -0.041],
    [0.271, 0.214, 0.063],
    [0.195, 0.189, 0.070],
    [0.409, 0.768, 0.552],
    [0.210, 0.347, 0.348],
];
const PRESS: [[f32; 3]; 5] = [
    [0., -0.4475, -0.54],
    [0.93, 0.83, 0.26],
    [1.04, 0.86, 0.31],
    [1.11, 0.84, 0.33],
    [0.36, 0.28, 0.12],
];

fn rotation(side: f32, digit: usize, link: usize, angle: f32) -> Quat {
    if digit == 4 {
        Quat::from_rotation_y(side * angle) * Quat::from_rotation_x(angle)
    } else {
        let spread = if digit == 0 && link == 0 {
            0.07 * angle
        } else {
            0.
        };
        Quat::from_rotation_z(-side * angle) * Quat::from_rotation_x(spread)
    }
}

pub(super) fn pose(
    p: &mut [Transform; JOINTS],
    b: &[Vec3; JOINTS],
    blend: f32,
    reach: [f32; 2],
    dual: bool,
) {
    for (h, (palm, start, side)) in [(5, LEFT, -1.), (11, RIGHT, 1.)].into_iter().enumerate() {
        let grip = if h == 0 && !dual { QUADRANT } else { STICK };
        for digit in 0..5 {
            let mut prev = palm;
            for link in 0..3 {
                let j = start + digit * 3 + link;
                // Open before lifting the palm. The index leads the other digits.
                let u = reach[h];
                let release = smooth(u / 0.23);
                let point = smooth((u - 0.12 - digit as f32 * 0.025) / 0.52);
                let angle = grip[digit][link]
                    .lerp(-0.14, release)
                    .lerp(PRESS[digit][link], point)
                    * blend;
                p[j] = Transform::from_translation(
                    p[prev].translation + p[prev].rotation * (b[j] - b[prev]),
                )
                .with_rotation(p[prev].rotation * rotation(side, digit, link, angle));
                prev = j;
            }
        }
    }
}

// Same index chain as the rendered mesh, including its rounded fingertip.
pub(in crate::voyage) fn tip(side: f32) -> Vec3 {
    let [_, b, c] = PIVOTS[0];
    let mid = rotation(1., 0, 1, PRESS[0][1]);
    let distal = mid * rotation(1., 0, 2, PRESS[0][2]);
    let end =
        Vec3::new(0.255, 0.707, -0.121) + Vec3::new(-0.018, -0.005, 0.003).normalize() * 0.0098;
    let offset = b + mid * (c - b) + distal * (end - c) - Vec3::new(0.292, 0.882, -0.076);
    offset.with_x(offset.x * side)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voyage::{boarding::PILOT_ROOT, console, ships::hotas::Controls};
    fn pad(p: &[Transform; JOINTS], rest: &[Vec3; JOINTS], left: bool, digit: usize) -> Vec3 {
        let s = if left { -1. } else { 1. };
        let j = if left { LEFT } else { RIGHT } + digit * 3 + 2;
        let tip = if digit == 4 {
            Vec3::new(0.236, 0.78, -0.129)
        } else {
            let scale = [1., 1.09, 1., 0.81][digit];
            PIVOTS[digit][0] + Vec3::new(-0.047, -0.090, 0.003) * scale
        };
        p[j].translation + p[j].rotation * (tip.with_x(tip.x * s) - rest[j])
    }
    #[test]
    fn only_the_extended_index_reaches_the_switch() {
        let rest = super::super::bind();
        let mut c = Controls::default();
        for id in 0..console::COUNT {
            let left = console::center(id).x < 0.;
            c.sample = Some((Vec3::ZERO, Some((id, 0.36))));
            c.step(0., None);
            let mut p = Motion {
                hip_drop: 0.47,
                ..default()
            }
            .pose(1.);
            fly_controls(&mut p, &c, 1.);
            let target = console::touch_point(id) - PILOT_ROOT;
            let index = pad(&p, &rest, left, 0);
            assert!(
                (0.009..0.011).contains(&index.distance(target)),
                "index on {id} {:?}",
                index.distance(target)
            );
            for digit in 1..5 {
                let other = pad(&p, &rest, left, digit);
                assert!(other.distance(target) > 0.052, "key {id}, finger {digit}");
                let normal = if id < 4 {
                    Vec3::new(0., 0.341, 0.94)
                } else if (6..12).contains(&id) {
                    Vec3::Z
                } else {
                    Vec3::Y
                };
                assert!(
                    (other - target).dot(normal) > 0.012,
                    "key {id}, finger {digit}, height {}",
                    (other - target).dot(normal)
                );
            }
        }
    }
    #[test]
    fn closing_fingers_follow_their_grip_at_both_stops() {
        let rest = super::super::bind();
        let mut c = Controls::default();
        for dual in [false, true] {
            c.dual = dual;
            for axes in [Vec3::ZERO, Vec3::ONE, Vec3::new(1., -1., -1.)] {
                c.sample = Some((axes, None));
                c.step(0., None);
                let mut p = Motion {
                    hip_drop: 0.47,
                    ..default()
                }
                .pose(0.);
                fly_controls(&mut p, &c, 1.);
                for left in [true, false] {
                    let (origin, rot, _) = c.wrist(left, PILOT_ROOT);
                    let flat = left && !dual;
                    let half = if flat {
                        Vec3::new(0.060, 0.020, 0.059)
                    } else {
                        Vec3::new(0.038, 0.050, 0.049)
                    };
                    let bevel = if flat { 0.009 } else { 0.015 };
                    for digit in 0..5 {
                        let q = rot.inverse() * (pad(&p, &rest, left, digit) - origin);
                        let q = if flat {
                            Vec3::new(-q.z + 0.0136, -q.x + 0.04684, q.y + 0.07353)
                        } else {
                            Quat::from_rotation_z(0.52)
                                * Quat::from_rotation_x(std::f32::consts::FRAC_PI_2)
                                * Vec3::new(
                                    (if left { -q.x } else { q.x }) + 0.07868,
                                    q.y + 0.08806,
                                    q.z + 0.00018,
                                )
                        };
                        let q = q.abs() - half + Vec3::splat(bevel);
                        let gap = q.max(Vec3::ZERO).length() + q.max_element().min(0.)
                            - bevel
                            - [0.0101, 0.0101, 0.0101, 0.0101, 0.013][digit];
                        assert!(
                            gap.abs() < 0.004,
                            "dual={dual} left={left} finger={digit} gap={gap}"
                        );
                    }
                }
            }
        }
    }
}
