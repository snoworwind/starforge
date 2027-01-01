//! Distributed fusion jets. Integrate angular momentum in inertial axes;
//! exhaust removes its own share of angular momentum as the tanks lighten.
use super::*;

impl Vehicle {
    pub fn inertia(&self) -> DVec3 {
        let hull = self.spec();
        // Measured shell, centred tankage and a compact mid-deck cargo bay.
        hull.inertia * hull.dry
            + DVec3::new(212., 313., 111.) * self.fuel
            + DVec3::new(83., 108., 39.) * self.cargo
    }

    fn rotate(&mut self, dt: f64, torque: DVec3, i: DVec3) {
        let before = self.attitude;
        let momentum = before * (i * (before.inverse() * self.omega));
        let delta = torque * dt;
        let mid = momentum + 0.5 * delta;
        // Lie midpoint iteration. The free coast holds L in space, with
        // the angular velocity re-evaluated on a rotating inertia tensor.
        let n = ((mid.length() / i.min_element() * dt) / 0.12)
            .ceil()
            .max(1.) as usize;
        if n <= 1024 {
            let h = dt / n as f64;
            for step in 0..n {
                let l = momentum + delta * ((step as f64 + 0.5) / (n as f64));
                let q = self.attitude;
                let velocity = |spin: DQuat| spin * ((spin.inverse() * l) / i);
                let mut w = velocity(q);
                for _ in 0..3 {
                    w = velocity(DQuat::from_scaled_axis(w * (0.5 * h)) * q);
                }
                self.attitude = (DQuat::from_scaled_axis(w * h) * q).normalize();
            }
        } else {
            // Analytic symmetric-top approximation at high warp. Preserve
            // the direction and magnitude of L, even over millions of turns.
            let lateral = 2. / (i.x + i.y);
            let spin = (before.inverse() * mid).z * (i.z.recip() - lateral);
            self.attitude = (DQuat::from_scaled_axis(mid * (lateral * dt))
                * before
                * DQuat::from_rotation_z(spin * dt))
            .normalize();
        }
        self.omega = self.attitude * ((self.attitude.inverse() * (momentum + delta)) / i);
    }

    pub(super) fn propulsion(
        &mut self,
        dt: f64,
        request: DVec3,
        turn: DVec3,
        external: DVec3,
    ) -> DVec3 {
        let q = self.attitude;
        let i = self.inertia();
        let mass = self.mass();
        let spec = self.spec();
        let authority = self.authority();
        let local = q.inverse() * request;
        let limits = DVec3::new(
            self.rcs_accel(),
            if local.y > 0. {
                self.lift_accel()
            } else {
                self.rcs_accel()
            },
            self.max_accel() * if local.z > 0. { 0.68 } else { 1. },
        );
        // The intersection of the three port budgets is an ellipsoid.
        // Preserve requested direction when vectoring at saturation.
        let demand = if authority > 0. {
            local / limits
        } else {
            DVec3::ZERO
        };
        let mix = demand.clamp_length_max(1.);
        let force = q * (limits * mix) * mass;
        let max_torque = spec.inertia * spec.gross() * spec.servo * DVec3::new(1., 0.9, 1.18);
        let steer = ((q.inverse() * turn) * i / max_torque).clamp_length_max(authority);
        let torque = steer * max_torque;
        // Couples at ±21 m. Their opposite jets cancel translation, not
        // the total mass flow or the reactor power draw.
        let thrust = force.length() + torque.length() / 21.;
        let exhaust = G * self.isp();
        let efficiency = 0.87;
        let watts = 0.5 * thrust * exhaust / efficiency;
        let mut ratio = 1.;
        if thrust > 0. {
            let available = spec.reactor * 1e12 * authority;
            let budget = available / watts;
            let tank = self.fuel * exhaust / (dt * thrust);
            ratio = budget.min(tank).min(1.);
        }
        let dm = (thrust * ratio * dt / exhaust).min(self.fuel);
        self.power = watts * ratio * 1e-12;
        self.thrust = force.length() * ratio;
        self.jets = mix * ratio;
        self.torque = steer * ratio;
        self.main = (-self.jets.z).max(0.);
        self.burn = self.jets.length().max(self.torque.length()).min(1.);
        self.rotate(dt, external + q * (torque * ratio), i);
        self.fuel = (self.fuel - dm).max(0.);
        // Exact rocket equation for averaged acceleration at fixed command.
        // Include attitude propellant in falling mass, exclude its net impulse.
        if thrust == 0. || dm == 0. {
            DVec3::ZERO
        } else {
            (force / thrust) * (-(-dm / mass).ln_1p() * exhaust / dt)
        }
    }
}
