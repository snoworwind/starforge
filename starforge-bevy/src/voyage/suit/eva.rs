//! The chest carries the propulsion pack. Keep the hips centred in the
//! waist traveller, and draw both gloves above it before it engages.
use super::*;

impl Motion {
    // Keep lowering the hands at a finite rate if the interaction is
    // released early or if the airlock finishes its return cycle.
    pub(super) fn prepare(&mut self, amount: f32, dt: f32) {
        self.gloves = (self.gloves - 2.5 * dt).max(amount);
    }
}

#[derive(Default, Clone, Copy)]
pub(super) struct FloatResponse {
    pub(super) drift: Vec3,
    pub(super) trail: Vec3,
    pub(super) haul: f32,
    pub(super) load: f32,
    pub(super) brake: f32,
}

impl FloatResponse {
    pub(super) fn follow(
        &mut self,
        velocity: Vec3,
        yaw: f32,
        braking: bool,
        returning: bool,
        tension: f32,
        dt: f32,
    ) {
        // Transport both velocity histories into the new suit axes.
        // Yaw at a steady drift cannot impart a sideways jet impulse.
        let axes = Quat::from_rotation_y(-yaw);
        let goal = velocity / (25. + velocity.length_squared()).sqrt();
        let blend = |rate: f32| 1. - (-dt * rate).exp();
        self.drift = (axes * self.drift).lerp(goal, blend(12.));
        self.trail = (axes * self.trail).lerp(goal, blend(3.4));
        self.haul += (f32::from(returning) - self.haul) * blend(5.);
        self.load += (smooth(tension / 1350.) - self.load) * blend(9.);
        self.brake += (f32::from(braking) - self.brake) * blend(if braking { 11. } else { 6. });
    }

    pub(super) fn brace(&self) -> f32 {
        self.haul.max(self.load)
    }
}

#[derive(Default)]
pub(super) struct FloatPose {
    free: f32,
    now: f32,
    roll: f32,
    scull: f32,
    impulse: Vec3,
    travel: Vec3,
    effort: f32,
    brake: f32,
}

impl FloatPose {
    pub(super) fn new(free: f32, response: FloatResponse, now: f32) -> Self {
        if free == 0. {
            return Self::default();
        }
        let roll = (now * 0.91).sin();
        Self {
            free,
            now,
            roll,
            scull: (now * 1.41 + 0.5 * roll).sin(),
            impulse: (response.drift - response.trail).clamp_length_max(0.5),
            travel: response.drift,
            effort: response.brace(),
            brake: response.brake,
        }
    }

    pub(super) fn twist(&self) -> f32 {
        self.free * (0.072 * self.scull + 0.095 * self.travel.x + 0.09 * self.impulse.x)
    }

    // The chest rotates gently around the harness. A braking pulse
    // drives the upper body into the straps, opposite to acceleration.
    pub(super) fn torso(&self) -> Vec3 {
        self.free
            * Vec3::new(
                0.013 * self.roll + 0.019 * self.travel.z - 0.015 * self.effort
                    + 0.041 * self.impulse.z
                    - 0.018 * self.brake,
                0.034 * self.impulse.x,
                0.016 * self.scull - 0.025 * self.travel.x - 0.041 * self.impulse.x,
            )
    }

    pub(super) fn gaze(&self, turn: f32) -> Vec3 {
        self.free
            * Vec3::new(
                0.065 * self.roll + 0.114 * self.travel.y - 0.069 * self.effort - 0.12 * self.brake
                    + 0.085 * self.impulse.y,
                0.155 * (self.now * 0.66).sin() - 0.26 * self.travel.x + 0.12 * self.effort,
                0.031 * self.scull - turn * 0.033 + 0.08 * self.impulse.x,
            )
    }

    pub(super) fn boot(&self, bind: Vec3) -> (Vec3, f32) {
        let side = bind.x.signum();
        let trail = (self.now * 0.97 + 1.1 * side).sin();
        // Relaxed ankles scull out of phase. Brake with a broad stance,
        // then pull the feet in as the reel starts to carry the load.
        let fold =
            (0.145 + 0.062 * side * self.scull * (1. - 0.48 * self.brake) + 0.034 * self.effort
                - 0.028 * self.travel.y
                + 0.032 * self.brake
                - 0.038 * self.impulse.y)
                .clamp(0.088, 0.214);
        // Correlate heel travel and knee flexion. This keeps the shin
        // guard within the forward limit of the collision envelope.
        let aft = (0.083 + (fold - 0.14) * 0.83 + 0.027 * trail
            - 0.039 * self.travel.z
            - 0.052 * self.impulse.z
            - 0.033 * self.brake)
            .clamp((fold - 0.124).max(0.034), 0.153);
        let spread = 0.049 + 0.014 * trail - 0.034 * self.effort + 0.024 * self.brake;
        let sideways = side * spread - 0.012 * self.travel.x - 0.042 * self.impulse.x;
        let pitch =
            -0.18 + 0.15 * trail - 0.1 * self.effort + 0.15 * self.impulse.y + 0.17 * self.brake;
        (
            bind + self.free * Vec3::new(sideways, fold, aft),
            self.free * pitch,
        )
    }

    pub(super) fn arm(&self, upper: Quat, side: f32) -> (Quat, Quat, Quat) {
        let paddle = (self.now * 1.31 + side * 1.33 + 0.41 * self.roll).sin();
        let command = (side * self.travel.x - self.travel.z + self.impulse.y).clamp(-1., 1.);
        let raise = (0.46 * paddle + 0.4 * command + 0.49 * self.effort).clamp(-1., 1.);
        let arm = upper
            * Quat::from_rotation_x(-0.117 + self.free * (0.071 * raise - 0.094 * self.brake))
            * Quat::from_rotation_z(
                side * (0.086
                    + self.free
                        * (0.031 * paddle + 0.062 * self.brake + side * 0.039 * self.impulse.x)),
            );
        // The braking elbows open, then close around the chest as the
        // automatic reel takes up. Keep fingertips clear of the guide.
        let curl = ((0.25 * raise + 0.067 * self.scull * side + 0.125 * self.effort).max(-0.154)
            + 0.295 * self.brake * (1. - 0.76 * self.effort))
            .min(0.38);
        let lower =
            arm * Quat::from_rotation_y(
                side * (0.51
                    + self.free * (0.037 * paddle + 0.017 * self.effort - 0.046 * self.brake)),
            ) * Quat::from_rotation_x(1.56 + self.free * curl);
        let hand = lower
            * Quat::from_rotation_z(
                side * self.free * (0.14 * paddle - 0.05 * self.effort + 0.21 * self.brake),
            )
            * Quat::from_rotation_x(
                self.free
                    * (-0.16 * raise + 0.09 * self.roll + 0.19 * self.impulse.z
                        - 0.14 * self.brake),
            );
        (arm, lower, hand)
    }
}
