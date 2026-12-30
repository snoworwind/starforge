//! Ship-local camera arm. A clear line of sight at each endpoint does
//! not imply that the lens can travel between them past a wing or mast.
use super::{EYE, Eva, Quat, Vec3, free_fraction, hull::Hull};

const SHOULDER: Vec3 = Vec3::new(0.55, 0.52, 4.25);
pub(super) const MIN_RANGE: f32 = 1.25;
const HYSTERESIS: f32 = 0.30;
const EXTEND_SPEED: f32 = 5.5;

// The eye is high on the suit. When looking overhead a shortened boom
// can put the lens between the boots even at the normal chase cutoff.
// Leave the suit's widest ring and lower sole clear by one lens radius.
fn cutoff(axis: Vec3) -> f32 {
    if axis.y >= 0. {
        return MIN_RANGE;
    }
    let side = (0.49 + 0.18) / axis.with_y(0.).length().max(1e-6);
    let sole = (EYE + 0.08 + 0.18) / -axis.y;
    MIN_RANGE.max(side.min(sole))
}

pub(super) fn optics(arm: Vec3, head: Quat) -> Option<(f32, f32)> {
    let range = arm.length();
    if range <= cutoff(arm.normalize_or_zero()) {
        return None;
    }
    // Keep the boots in frame as the camera approaches the shoulder.
    // An overhead orbit foreshortens the body, requiring less tilt.
    let near = super::smooth((3. - range) / (3. - MIN_RANGE));
    let height = (head * Vec3::Y).y.max(0.);
    let desired = -0.14 - 0.26 * height * near;
    let fov = 60. + 13. * near;
    // A high sightline also brings the boots closer to the lens.
    // Intersect the two valid pitch intervals in camera space, keeping
    // a small border and a bounded deflection from the user's aim.
    let half = 0.5 * fov.to_radians() - 0.018;
    let (mut min, mut max) = (-0.66_f32, 0.10_f32);
    for y in [-0.08, 1.90] {
        let local = head.inverse() * (Vec3::Y * (y - EYE) - arm);
        let elevation = local.y.atan2(-local.z);
        min = min.max(elevation - half);
        max = max.min(elevation + half);
    }
    if min > max {
        return None;
    }
    let tilt = desired.clamp(min, max);
    let view = Quat::from_rotation_x(-tilt) * head.inverse();
    for y in [-0.08, 1.90] {
        let p = view * (Vec3::Y * (y - EYE) - arm);
        if p.z >= 0. || p.x.abs() > -p.z * half.tan() {
            return None;
        }
    }
    Some((tilt, fov))
}

// Constant extension rate followed by a finite, constant-deceleration
// stop at the desired arm length. Advance in time-to-go coordinates so
// that the final ease is independent of frame subdivision.
fn extend(previous: f32, wanted: f32, dt: f32) -> f32 {
    const BRAKE: f32 = 0.18;
    const RAMP: f32 = EXTEND_SPEED * BRAKE * 0.5;
    let gap = wanted - previous;
    if gap <= 0. {
        return wanted;
    }
    let left = if gap > RAMP {
        BRAKE + (gap - RAMP) / EXTEND_SPEED
    } else {
        BRAKE * (gap / RAMP).sqrt()
    } - dt;
    if left <= 0. {
        wanted
    } else if left < BRAKE {
        wanted - RAMP * (left / BRAKE).powi(2)
    } else {
        previous + dt * EXTEND_SPEED
    }
}

#[derive(Clone, Copy)]
pub(super) struct Boom {
    eye: Vec3,
    request: Vec3,
    range: f32,
    pub(super) tip: Vec3,
    detailed: bool,
}

impl Boom {
    fn chase(last: Option<Self>, eye: Vec3, head: Quat, shell: Option<&Hull>, dt: f32) -> Self {
        let mut next = Self::follow(last, eye, head * SHOULDER, shell, dt);
        if next.tip != eye && optics(next.tip - eye, head).is_none() {
            // A real helmet view must start at the eye. The only allowed
            // intermediate view is an obstruction retreat: a direct cut
            // would sweep through a mast. Keep its verified tip for this
            // frame, then resume the cut once the chord is unobstructed.
            let clear = last.is_none_or(|old| {
                shell.map_or_else(
                    || free_fraction(old.tip, eye) >= 1.,
                    |h| h.camera_path(old.tip, eye),
                )
            });
            if clear {
                next.tip = eye;
            }
        }
        next
    }

    pub(super) fn follow(
        last: Option<Self>,
        eye: Vec3,
        request: Vec3,
        shell: Option<&Hull>,
        dt: f32,
    ) -> Self {
        let detailed = shell.is_some();
        // Keep a verified arm across publication. Discarding its
        // history could jump the lens through a newly loaded mast.
        let last = last.filter(|v| {
            v.detailed == detailed || shell.is_some_and(|h| h.camera_path(v.eye, v.tip))
        });
        let wanted = shell.map_or_else(
            || request * free_fraction(eye, eye + request),
            |h| h.camera(eye, request),
        );
        let axis = request.normalize_or_zero();
        // Shorten immediately on contact. After clearing an edge, extend
        // at a bounded speed instead of popping back several metres.
        let mut range = wanted.length();
        if let Some(previous) = last {
            range = extend(previous.range, range, dt);
        }
        let mut cutoff = cutoff(axis);
        if last.is_some_and(|b| b.tip == b.eye) {
            cutoff += HYSTERESIS;
        }
        let mut tip = if range > cutoff {
            eye + axis * range
        } else {
            eye
        };
        if let Some(previous) = last
            && previous.tip != tip
        {
            let free = |from: Vec3, to: Vec3| {
                shell.map_or_else(
                    || free_fraction(from, to) >= 1.,
                    |h| h.camera_path(from, to),
                )
            };
            if !free(previous.tip, tip) {
                if tip != eye && free(previous.tip, eye) {
                    // Every accepted sample has its own verified lens
                    // sweep. Occlusion need not be monotonic on the ray.
                    let mut hi = range;
                    let mut lo = 0.;
                    for _ in 0..9 {
                        let mid = (lo + hi) * 0.5;
                        if free(previous.tip, eye + axis * mid) {
                            lo = mid;
                        } else {
                            hi = mid;
                        }
                    }
                    range = lo;
                    tip = if range > cutoff {
                        eye + axis * range
                    } else {
                        eye
                    };
                } else {
                    // Sidestepping around a lip can even occlude the
                    // direct switch to helmet view. Retreat along the
                    // last clear arm first. The next frame can then
                    // collapse the remaining visible chord safely.
                    // Never select a known blocked chord, even if
                    // every sampled tip is occluded. The old lens
                    // position is safe to hold until a path opens.
                    tip = previous.tip;
                    range = previous.range;
                    for step in 1..=16 {
                        let candidate = previous.tip.lerp(previous.eye, step as f32 / 16.);
                        let distance = candidate.distance(eye);
                        // The normal third-person cutoff must not
                        // exclude a short, verified intermediate step.
                        if distance <= previous.range + dt * EXTEND_SPEED
                            && free(previous.tip, candidate)
                            && free(eye, candidate)
                        {
                            tip = candidate;
                            range = distance;
                            break;
                        }
                    }
                }
            }
        }
        Self {
            eye,
            request,
            range,
            tip,
            detailed,
        }
    }
}

impl Eva {
    pub(super) fn frame_camera(&mut self, head: Quat, cockpit: bool, dt: f32) {
        self.control.boom = if cockpit || self.cycle != 1. {
            None
        } else {
            Some(Boom::chase(
                self.control.boom,
                self.feet + Vec3::Y * EYE,
                head,
                self.request.loaded(),
                dt,
            ))
        };
    }

    pub(super) fn camera_tip(&self, eye: Vec3, head: Quat) -> Vec3 {
        let request = head * SHOULDER;
        self.control
            .boom
            .filter(|b| b.eye == eye && b.request == request)
            .unwrap_or_else(|| Boom::chase(None, eye, head, self.request.loaded(), 0.))
            .tip
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reextension_eases_to_rest_and_retracts_immediately() {
        for hz in [10, 30, 60, 120, 144, 240, 500] {
            let dt = 1. / hz as f32;
            let mut arm = 1.6;
            for i in 1..=hz {
                let next = extend(arm, 4.3, dt);
                assert!(next >= arm && next <= arm + EXTEND_SPEED * dt + 1e-6);
                assert!((next - extend(1.6, 4.3, i as f32 * dt)).abs() < 0.00005);
                arm = next;
            }
            assert_eq!(arm, 4.3);
            assert_eq!(extend(arm, 0.8, dt), 0.8);
        }
    }

    #[test]
    fn pitch_and_range_keep_both_ends_visible_or_select_the_actual_eye() {
        let eye = Vec3::new(60., 40., 0.);
        for i in -150..=150 {
            let head = Quat::from_rotation_y(0.9) * Quat::from_rotation_x(i as f32 * 0.01);
            let ray = head * SHOULDER;
            for n in 0..=65 {
                let range = 1.1 + n as f32 * 0.05;
                let previous = Boom {
                    eye,
                    request: ray,
                    range,
                    tip: eye + ray.normalize() * range,
                    detailed: false,
                };
                let b = Boom::chase(Some(previous), eye, head, None, 0.);
                let Some((tilt, fov)) = optics(b.tip - eye, head) else {
                    assert_eq!(b.tip, eye);
                    continue;
                };
                let view = (head * Quat::from_rotation_x(tilt)).inverse();
                for y in [-0.08, 1.9] {
                    let p = view * ((eye - b.tip) + Vec3::Y * (y - EYE));
                    assert!(p.z < 0. && p.y.abs().atan2(-p.z) < 0.5 * fov.to_radians());
                }
            }
        }
    }

    #[test]
    fn shortened_arm_frames_the_boots_and_avoids_the_suit_overhead() {
        let forward = SHOULDER.normalize();
        for i in 1..=300 {
            let arm = forward * (MIN_RANGE + i as f32 * 0.01);
            let (tilt, fov) = optics(arm, Quat::IDENTITY).unwrap();
            let view = Quat::from_rotation_x(-tilt);
            for y in [-0.08, 1.9] {
                let p = view * (Vec3::Y * (y - EYE) - arm);
                assert!(p.y.abs().atan2(-p.z) < fov.to_radians() * 0.5, "{arm}");
            }
        }
        let overhead = Quat::from_rotation_x(1.50);
        assert!(optics(overhead * forward * 1.6, overhead).is_none());
        assert!(optics(overhead * forward * 2.2, overhead).is_some());
    }
}
