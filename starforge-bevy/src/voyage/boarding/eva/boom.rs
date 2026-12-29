//! Ship-local camera arm. A clear line of sight at each endpoint does
//! not imply that the lens can travel between them past a wing or mast.
use super::{EYE, Eva, Quat, Vec3, free_fraction, hull::Hull};

const SHOULDER: Vec3 = Vec3::new(0.55, 0.52, 4.25);
pub(super) const MIN_RANGE: f32 = 1.25;
const RETURN_RANGE: f32 = 1.55;
const EXTEND_SPEED: f32 = 5.5;

#[derive(Clone, Copy)]
pub(super) struct Boom {
    eye: Vec3,
    request: Vec3,
    range: f32,
    pub(super) tip: Vec3,
    detailed: bool,
}

impl Boom {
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
            range = range.min(previous.range + dt * EXTEND_SPEED);
        }
        let cutoff = if last.is_some_and(|b| b.tip == b.eye) {
            RETURN_RANGE
        } else {
            MIN_RANGE
        };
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
            Some(Boom::follow(
                self.control.boom,
                self.feet + Vec3::Y * EYE,
                head * SHOULDER,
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
            .unwrap_or_else(|| Boom::follow(None, eye, request, self.request.loaded(), 0.))
            .tip
    }
}
