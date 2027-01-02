//! Six thermal nodes with finite energy storage. Energies in MJ, conductance
//! in MW/K, powers in MW. Implicit heat exchange is stable at high warp.
use super::*;
impl Vehicle {
    /// Field coils use an independent safety bus. Cutting thrust does
    /// not switch off the shield. Emitters lose control authority when
    /// the skin overheats or the incident flow overwhelms the magnets.
    pub fn field_strength(&self) -> f64 {
        if !self.shield {
            return 0.;
        }
        let emitters = ((2950. - self.temperature[4]) / 720.).clamp(0., 1.);
        self.integrity * emitters / (1. + self.heating / 75.)
    }

    pub fn storage_fraction(&self) -> f64 {
        (self.storage / (self.spec().reject * 48.)).clamp(0., 1.)
    }

    pub fn warning(&self) -> Option<&'static str> {
        if self.tripped {
            Some("热保护停机")
        } else if self.integrity < 0.16 {
            Some("设备重损")
        } else if self.heat > 0.84 {
            Some("高温限推")
        } else if self.heating > 0.05 && self.field_strength() < 0.35 {
            Some("防护不足")
        } else if self.storage_fraction() > 0.95 {
            Some("储热饱和")
        } else if self.integrity < 0.90 {
            Some("设备受损")
        } else {
            None
        }
    }

    pub fn temperatures_normalized(&self) -> [f64; 6] {
        let t = self.temperature;
        [
            t[0] / 1040.,
            t[1] / 1180.,
            t[2] / 1050.,
            ((t[3] - 290.) / 75.).max(0.),
            t[4] / 2700.,
            t[5] / 820.,
        ]
    }

    fn protection(&mut self) {
        self.heat = self
            .temperatures_normalized()
            .into_iter()
            .fold(0., f64::max);
        // Thermal lockout uses hysteresis. A hot restart command cannot
        // force a damaged engine on and off every frame at the threshold.
        if self.heat >= 1.10 {
            self.tripped = true;
        }
        if self.heat <= 0.74 {
            self.tripped = false;
        }
    }

    /// Coupled to a station's coolant and exotic matter lines. Never edit
    /// the orbit, orientation, angular momentum commands or cargo here.
    pub fn service(&mut self, dt: f64) {
        if !dt.is_finite() || dt <= 0. {
            return;
        }
        let full = self.capacity();
        self.exotic_matter = (self.exotic_matter + dt * (full / 90.)).min(full);
        if full - self.exotic_matter < 1e-6 {
            self.exotic_matter = full
        }
        self.integrity = (self.integrity + dt / 60.).min(1.);
        self.storage = (self.storage - dt * self.spec().reject * 2.).max(0.);
        let nominal = Self::new(self.variant).temperature;
        let decay = (-dt / 8.).exp();
        for (temp, goal) in self.temperature.iter_mut().zip(nominal) {
            // High-capacity station heat exchanger. Near equilibrium
            // modulate the flow rather than stepping past the setpoint.
            let delta = *temp - goal;
            *temp = goal + delta.signum() * ((delta.abs() + 40.) * decay - 40.).max(0.);
        }
        self.power = 0.;
        self.burn = 0.;
        self.main = 0.;
        self.jets = DVec3::ZERO;
        self.torque = DVec3::ZERO;
        self.thrust = 0.;
        // The dock is in orbit. Clear last-flight air data even during
        // frames in which only the service clock is ticking.
        self.mach = 0.;
        self.pressure = 0.;
        self.heating = 0.;
        self.aoa = 0.;
        self.slip = 0.;
        self.load = 0.;
        self.protection();
    }

    pub(super) fn cool(&mut self, dt: f64, flux: f64, gas: aero::Gas) {
        let spec = self.spec();
        let reject = spec.reject;
        let size = spec.dry / 500000.;

        // Most plasma energy leaves in redirected gas. Magnetic protection
        // saturates under extreme stagnation flux or failed emitters.
        let protected = self.field_strength();
        let absorbed = (self.heating * 118. * (1. - 0.962 * protected)).min(2e6);
        let sunlight = (flux.max(0.) * 0.52).min(2e6);
        // The curvature field returns energy to the drive bus. The residual
        // heat leak (parts per million of drive power) is fictional.
        let leak = self.power
            * if self.mode == EngineMode::Boost && self.program == Program::Pilot {
                3.15
            } else {
                1.29
            };
        let energy = [
            0.40 * leak,
            0.60 * leak,
            0.72 * sunlight,
            0.08,
            absorbed + 0.28 * sunlight,
        ];
        let capacity = [28., 39., 160., 12., 22., 102.].map(|x| x * size);
        let transfer = [0.111, 0.125, 0.115, 0.022, 0.16];
        let ambient = gas.temp.max(3.);
        let storage_cap = reject * 48.;
        // Bounded substeps near transients. During very long coasts all
        // source terms are frozen, so settle via implicit relaxation.
        let steps = (dt / 2.).ceil().clamp(1., 48.) as usize;
        let h = dt / steps as f64;
        for _ in 0..steps {
            let t = &mut self.temperature;
            let mut balance = 0.;
            for k in 0..5 {
                let conduct = transfer[k] * size.sqrt();
                let exchange = if k == 2 || k == 4 {
                    0.009 * gas.density.sqrt()
                } else {
                    0.
                };
                let sink = if k == 3 {
                    294. + 0.07 * (t[5] - 490.).max(0.)
                } else {
                    t[5]
                };
                let active = if k == 3 { 1.12 } else { conduct };
                let c = capacity[k] / h;
                let rhs = t[k] * c + energy[k] + active * sink + exchange * ambient;
                let coupling = c + active + exchange;
                let next = if k == 4 {
                    skin_temperature(rhs, coupling)
                } else {
                    rhs / coupling
                };
                t[k] = next.clamp(3., 50000.);
                balance += active * (t[k] - sink);
            }
            // Liquid metal loop and embedded high-temperature radiator.
            // Release latent heat only when the loop has spare capacity.
            let latent = if balance > reject * 0.82 {
                ((balance - reject * 0.82) * h).min(storage_cap - self.storage)
            } else {
                -((reject * 0.82 - balance) * h).min(self.storage)
            };
            self.storage += latent;
            let waste = balance - latent / h;
            let reject_rate = reject * (t[5] / 490.).powi(4).min(1.);
            let radiator = (reject_rate / (t[5] - 270.).max(1.)).min(reject / 180.);
            let c = capacity[5] / h;
            t[5] = ((c * t[5] + waste + radiator * 270.) / (c + radiator)).clamp(269., 50000.);
            self.protection();
            // Damage depends on time above the limit, including a short
            // transient that cools again inside a long coast step.
            let damage = (self.heat - 1.12).max(0.) * 0.0025;
            let overload = ((self.pressure * self.transmission(self.mach).0 / 2.5e6 - 1.).max(0.)
                * (self.load / 45. - 1.).max(0.))
            .min(12.)
                * 0.003;
            let repair = (0.64 - self.heat).max(0.) * 0.00024;
            self.integrity = (self.integrity + (repair - damage - overload) * h).clamp(0., 1.);
        }
    }
}

// Implicit windward surface balance c*T + εσA*T^4 = input (MW).
// Both one-term roots are upper bounds. Newton steps from the smaller
// bound converge monotonically, even with a large time warp or heat pulse.
fn skin_temperature(input: f64, c: f64) -> f64 {
    const A: f64 = 0.84 * 118. * 5.670374419e-14;
    let mut t = (input / c).min((input / A).sqrt().sqrt());
    for _ in 0..5 {
        let loss = A * t * t * t;
        let change = ((c + loss) * t - input) / (c + 4. * loss);
        t -= change;
        if change.abs() < 1e-6 {
            break;
        }
    }
    t
}

#[test]
fn radiative_balance_is_monotone_and_stable_on_long_steps() {
    for coupling in [0.16, 1., 40., 1e3, 1e6] {
        let mut previous = 0.;
        for mw in [0.1, 25., 360., 7000., 1e6, 2e6] {
            let t = skin_temperature(mw, coupling);
            let recovered = coupling * t + 0.84 * 118. * 5.670374419e-14 * t.powi(4);
            assert!(t > previous && (mw - recovered).abs() < 1e-7 * mw);
            previous = t;
        }
    }
}
