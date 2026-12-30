//! One cycle is two steps. Contact at 0 (left) and 0.5 (right) is shared
//! with the walker's footsteps and the first-person camera.
use super::*;

impl Motion {
    pub(super) fn advance(&mut self, delta: Vec3, yaw: f32, flying: bool, ramp: f32, dt: f32) {
        let flat = delta.with_y(0.);
        let distance = flat.length();
        let speed = distance / dt;
        let ramp = ramp.clamp(0., 1.);
        let weight = 1. - (-dt * 13.).exp();
        if flying && !self.falling {
            // Keep the leading leg through the arc, even if the suit turns at
            // the apex. A standing launch leads with the left knee.
            let forward = Quat::from_rotation_y(-self.bearing) * self.direction;
            self.right_leads = self.gait > 0.25 && self.beat().1 * forward.z > 0.;
        }
        let landed = !flying && self.falling;
        if landed {
            // Critical damping peaks 62 ms after touchdown. Short drops
            // need less absorption. A stationary remote sample can lack vy.
            let impact = if self.ascent < 0. {
                0.38 + 0.62 * smooth(-self.ascent)
            } else {
                1.
            };
            self.compression = 0.103 * 16. * std::f32::consts::E * self.airborne * impact;
        }
        self.falling = flying;
        self.clearance = f32::from(flying);
        let vertical = (delta.y / (dt * 3.)).clamp(-1., 1.);
        self.ascent += (vertical - self.ascent) * weight;
        let settle = (-dt * 16.).exp();
        self.recoil = (self.recoil + self.compression * dt) * settle;
        self.compression *= settle;
        self.climb += (ramp - self.climb) * weight;
        self.turn += ((yaw / dt * 0.33).clamp(-1., 1.) - self.turn) * weight;
        self.airborne += (f32::from(flying) - self.airborne) * weight;
        let run = smooth((speed - 2.25) / 2.35);
        self.run += (run - self.run) * (1. - (-dt * 8.).exp());
        // A change of pace shifts the load through the waist before the
        // shoulders settle. A change of camera yaw alone exerts no force.
        self.pace += (speed.min(6.2) - self.pace) * (1. - (-dt * 22.).exp());
        self.coast += (speed.min(6.2) - self.coast) * (1. - (-dt * 5.).exp());
        let target = if flying || landed {
            0.
        } else {
            smooth((speed + delta.y.abs() / dt * ramp + self.turn.abs() * 0.46) / 0.75)
        };
        self.gait += (target - self.gait) * weight;
        if landed {
            // A frozen phase can be in the flight part of a sprint.
            // Establish both contacts before stepping through it again.
            self.gait = 0.;
        }
        if !flying {
            let goal = flat.try_normalize().unwrap_or(Vec3::ZERO);
            self.direction = if self.gait < 0.15 {
                goal
            } else {
                self.direction.lerp(goal, 1. - (-dt * 23.).exp())
            };
            // Turn the hips into lateral travel. Limit angular speed through
            // a reversal so the legs never whip across the body in one tick.
            if self.direction.z.abs() > 0.26 {
                self.reverse = self.direction.z > 0.;
            }
            let facing = if self.reverse {
                -self.direction
            } else {
                self.direction
            };
            let target = if facing.length_squared() < 0.01 {
                0.
            } else {
                (-facing.x).atan2(-facing.z).clamp(-1.54, 1.54) * self.gait
            };
            self.bearing += ((target - self.bearing) * weight).clamp(-7. * dt, 7. * dt);
            let travel = distance.max(yaw.abs() * 0.25);
            self.phase = (self.phase + (travel / stride(speed, ramp)).min(2.4 * dt)).fract();
        }
    }

    // Start extending about 120 ms above the ground, even on low-gravity
    // bodies or after a drop onto a lower ledge.
    pub(super) fn extend(&mut self, height: f32, vertical_speed: f32) {
        self.clearance = if vertical_speed < 0. {
            smooth(height / (0.045 - 0.12 * vertical_speed))
        } else {
            1.
        };
    }

    pub(super) fn stride(&self) -> f32 {
        stride(self.pace, self.climb)
    }

    pub(super) fn stance(&self) -> f32 {
        // At deck speed, each leg supports just over half a cycle.
        // As the step lengthens, limit extension and allow a flight phase.
        let span = stride(self.pace, 0.);
        let contact = (0.53 * span).min(0.798).lerp(0.62, self.run) / span;
        if self.slope == Vec2::ZERO {
            return contact;
        }
        // Check both ends of the support interval. The downhill boot
        // needs extension, the uphill boot needs room under the knee.
        // Start the swing earlier instead of sliding a planted boot.
        let half = 0.5 * contact * self.stride();
        let along = self.slope.dot(self.direction.xz()).abs() * half;
        let (sin, cos) = self.bearing.sin_cos();
        let cross = 0.116 * (self.slope.x * cos - self.slope.y * sin).abs();
        let centre = BOOT_Y * (1. + self.slope.length_squared()).sqrt();
        let down = reach(half * half, -along, centre - cross - 0.004, 0.);
        let up = reach(half * half, along, centre + cross + 0.004, 0.);
        contact * down.min(up)
    }

    pub(super) fn beat(&self) -> (f32, f32) {
        // Centre weight transfer on mid-stance. As contact shortens, the
        // arm drive and lateral shift advance relative to footfall.
        ((self.phase + 0.25 - 0.5 * self.stance()) * TAU).sin_cos()
    }

    pub(super) fn foot(&self, direction: Vec3, bind: Vec3, offset: f32) -> (Vec3, f32) {
        let phase = (self.phase + offset).fract();
        let contact = self.stance();
        let swing = ((phase - contact) / (1. - contact)).clamp(0., 1.);
        let arc = swing * (1. - swing);
        // Linear through support. The return has matching position and
        // velocity at both ends. Shorten overshoot on long running steps
        // without changing the speed of a planted sole.
        let step = self.stride()
            * (contact * 0.5 - phase + smooth(swing)
                - (2. * swing - 1.) * arc * arc * (0.91 * self.run));
        let mut travel = direction * (step * self.gait);
        // During rapid strafing the hips are still turning. Give each sole
        // a lane until the knees align with the new direction of travel.
        let side = bind.x.signum();
        travel.x = side * (travel.x * side).clamp(-0.014, 0.084);
        // Lift the heel early and dorsiflex into contact. The asymmetric
        // bell has zero velocity at both ends, even when moving backwards.
        let bell = (4. * arc).powi(2);
        let width = 0.684 - 0.315 * self.run + 0.087 * swing;
        let lift = bell / (bell + (1. - bell) * width) * self.gait;
        let height = 0.12 + 0.129 * self.run + 0.17 * self.climb;
        let target = bind + travel + Vec3::Y * (lift * height);
        let lead = (offset > 0.) == self.right_leads;
        // The rear heel follows the initial push. At the apex the
        // leading knee draws closer to the torso and the heel releases.
        let apex = 1. - self.ascent.abs();
        let mut tuck = if lead {
            Vec3::new(0.008 * side, 0.205 + 0.049 * apex, -0.164 - 0.048 * apex)
        } else {
            Vec3::new(
                0.012 * side,
                0.119 - 0.024 * apex,
                0.182 + 0.046 * self.ascent,
            )
        };
        // Straighten into the landing while airborne. The torso can keep
        // settling after contact, independently of the planted boots.
        tuck *= 0.54 + 0.46 * smooth(self.ascent + 1.);
        let air = self.airborne * self.clearance;
        let pitch =
            ((swing - 0.64) * (0.72 + 0.54 * self.run) * (-direction.z) - self.run * 0.32) * lift;
        let point = if lead {
            -0.096 - 0.147 * self.ascent
        } else {
            -0.33 - 0.112 * self.ascent
        };
        (target.lerp(bind + tuck, air), pitch.lerp(point, air))
    }
}

// Fraction of the planned horizontal step the leg can reach. For a
// horizontal excursion d the lower ankle limit is -60 mm + 0.47 d²,
// a conservative approximation of the leg's reach near extension.
// Solve for the intersection along the step, including on a traverse
// where dividing by the signed rise would be ill-conditioned.
fn reach(distance_squared: f32, rise: f32, resting: f32, lift: f32) -> f32 {
    let curvature = 0.47 * distance_squared;
    let height = resting + lift + 0.06;
    if curvature > height + rise {
        2. * height / ((rise * rise + 4. * curvature * height).sqrt() - rise)
    } else if resting + rise > 0.37 {
        (0.37 - resting) / rise
    } else {
        1.
    }
}

/// Align the sole with y = slope.x * x + slope.y * z. The ankle is
/// BOOT_Y metres above the tread along its normal, so its vertical offset
/// at a fixed horizontal position is BOOT_Y divided by normal.y.
pub(super) fn plant(feet: &mut [(Vec3, f32); 2], slope: Vec2) -> Quat {
    if slope == Vec2::ZERO {
        return Quat::IDENTITY;
    }
    let up = Vec3::new(-slope.x, 1., -slope.y);
    let scale = up.length();
    for ((ankle, pitch), side) in feet.iter_mut().zip([-1., 1.]) {
        let centre = Vec2::new(0.116 * side, 0.);
        let travel = ankle.xz() - centre;
        let resting = BOOT_Y * scale + slope.dot(centre);
        let rise = slope.dot(travel);
        // Limit overshoot outside stance. Reserve room under the raised
        // knee, and keep the low ankle inside the reach of the trailing leg.
        let lift = ankle.y - BOOT_Y;
        let fraction = reach(travel.length_squared(), rise, resting, lift);
        let flat = centre + travel * fraction;
        ankle.x = flat.x;
        ankle.z = flat.y;
        let surface = resting + rise * fraction;
        // The long toe and shorter heel turn through different arcs.
        // Maintain clearance even near toe-off on a steep cross slope.
        let lever = if *pitch < 0. { 0.211 } else { 0.107 };
        let room = 0.421 - surface;
        let clearance = lever * pitch.sin().abs() * scale;
        if clearance > room {
            // On the upper side of a traverse the ankle has little
            // travel left. Ease the toe toward level instead of folding
            // the knee up into the rigid hip fittings.
            *pitch = pitch.signum() * (room / (lever * scale)).clamp(0., 1.).asin();
        }
        ankle.y = surface + lift.max(clearance).min(room);
    }
    Quat::from_rotation_arc(Vec3::Y, up / scale)
}
