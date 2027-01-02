//! Piecewise hydrostatic columns, quadratic drag and body lift. The same
//! density, sound speed and airspeed drive the HUD and the entry shader.
use super::*;

#[derive(Clone, Copy, Default)]
pub(in crate::voyage) struct Gas {
    pub density: f64, // kg/m³
    pub temp: f64,    // K
    pub sound: f64,   // m/s
    pub top: f64,     // visible shock cutoff (m)
    heating: f64,
}

impl Gas {
    pub fn flux_mw(self, speed: f64) -> f64 {
        // Blunt nose approximation, effective nose radius 4 m. Extrapolated
        // at very high velocity; no equilibrium chemistry or ablation solver.
        self.heating * (self.density / 4.).sqrt() * speed.max(0.).powi(3) * 1e-6
    }
    pub fn mach(self, speed: f64) -> f64 {
        if self.sound > 0. && self.density > 1e-11 {
            speed / self.sound
        } else {
            0.
        }
    }
}

pub(in crate::voyage) fn gas(body: usize, altitude: f64) -> Gas {
    // rho0, scale height m, temperature K, R_specific, gamma, top m.
    // Exoplanets are explicit atmospheric hypotheses; the last four
    // giants use the 1-bar level and are not landable.
    let (rho, h, t, r, gamma, top): (f64, f64, f64, f64, f64, f64) = match body {
        1 => (64.925, 14500., 737., 188.9, 1.29, 160000.),
        2 => (1.225, 8400., 288.15, 287.05, 1.40, 121000.),
        4 => (0.0196, 11100., 210., 188.9, 1.29, 111000.),
        5 => (0.16, 27000., 165., 3600., 1.41, 184000.),
        6 => (0.19, 59000., 134., 3930., 1.41, 215000.),
        7 => (0.42, 27700., 76., 3140., 1.40, 205000.),
        8 => (0.45, 19700., 72., 3080., 1.40, 190000.),
        10 => (0.00006125, 49000., 44., 296.8, 1.40, 210000.),
        23 => (5.30425, 21000., 94., 304., 1.40, 218000.),
        30 => (0.0001225, 19000., 38., 296.8, 1.40, 140000.),
        32 => (0.4655, 6800., 237., 257., 1.35, 94000.),
        35 => (0.33075, 10000., 306., 203., 1.30, 108000.),
        36 => (1.1515, 9000., 267., 281., 1.39, 120000.),
        37 => (0.2695, 6000., 206., 262., 1.36, 84000.),
        _ => return Gas::default(),
    };
    let z = altitude.max(0.);
    if z > top * 2. {
        return Gas::default();
    }
    // Above the tropopause use a cooler column. The second Earth
    // transition approximates the low-density thermosphere above 100 km.
    let (temp, depth) = match body {
        2 => {
            let kelvin = 288.15 - 0.0065 * z.min(11000.)
                + 0.001 * (z - 20000.).clamp(0., 12000.)
                + 0.0028 * (z - 32000.).clamp(0., 15000.)
                - 0.0024 * (z - 51000.).clamp(0., 34000.)
                + 0.005 * (z - 90000.).max(0.);
            (
                kelvin,
                z.min(11000.) / h
                    + (z - 11000.).clamp(0., 89000.) / 6940.
                    + (z - 100000.).max(0.) / 10500.,
            )
        }
        1 => (
            (t - z * 0.0075).max(175.),
            z.min(48000.) / h + (z - 48000.).max(0.) / 6030.,
        ),
        4 => ((t - z * 0.0012).max(133.), z / h),
        23 => (
            (t - z * 0.0005).max(71.) + 0.00043 * (z - 50000.).max(0.),
            z / h,
        ),
        _ => (t, z / h),
    };
    let tail = ((top * 2. - z) / (0.5 * top)).clamp(0., 1.);
    Gas {
        density: rho * (-depth).exp() * tail,
        temp,
        sound: (gamma * r * temp).sqrt(),
        top,
        heating: match body {
            5..=8 => 1.15e-4,
            10 | 23 | 30 => 1.71e-4,
            _ => 1.83e-4,
        },
    }
}

/// Zonal jets relative to co-rotation, reduced at the poles and the
/// terrain. east is geographic east expressed in the inertial frame.
pub(in crate::voyage) fn wind(body: usize, z: f64, up: DVec3, east: DVec3) -> DVec3 {
    let peak = match body {
        1 => -96.,
        2 => 36.,
        4 => 29.,
        5 => 130.,
        6 => 435.,
        7 => 225.,
        8 => 425.,
        10 => 8.,
        23 => 83.,
        30 => 15.,
        32 => 55.,
        35 => 31.,
        36 => 44.,
        37 => 29.,
        _ => return DVec3::ZERO,
    };
    let profile = match body {
        1 | 23 => (z / 60000.).clamp(0., 1.),
        _ => (z / 8100.).clamp(0., 1.) * (-((z - 12500.) / 18500.).powi(2)).exp(),
    };
    (east - up * east.dot(up)) * peak * profile
}

impl Vehicle {
    fn flow_diversion(&self, mach: f64) -> f64 {
        if !self.shield || self.aerobraking {
            return 0.;
        }
        let x = ((mach - 0.8) / 3.).clamp(0., 1.);
        let emitters = ((2950. - self.temperature[4]) / 720.).clamp(0., 1.);
        x * x * (3. - 2. * x) * emitters * self.integrity
    }
    // Fractions of ambient pressure and heat flux that reach the hull.
    pub(in crate::voyage) fn transmission(&self, mach: f64) -> (f64, f64) {
        let diverted = self.flow_diversion(mach);
        (1. - 0.92 * diverted, 1. - 0.985 * diverted)
    }
    pub(super) fn aerodynamics(&mut self, gas: Gas, velocity: DVec3, dt: f64) -> (DVec3, DVec3) {
        let speed = velocity.length();
        self.pressure = 0.5 * gas.density * speed * speed;
        self.mach = gas.mach(speed);
        // The outer field diverts the hypersonic flow before it reaches the
        // inner heat shield. Keep ambient q for telemetry and safety checks.
        let (pressure_fraction, thermal_fraction) = self.transmission(self.mach);
        self.heating = gas.flux_mw(speed) * thermal_fraction;
        self.aoa = 0.;
        self.slip = 0.;
        if self.pressure < 1e-10 {
            return (DVec3::ZERO, DVec3::ZERO);
        }
        let u = self.attitude.inverse() * (velocity / speed);
        self.aoa = (-u.y).atan2(-u.z);
        self.slip = u.x.clamp(-1., 1.).asin();
        let area = (u * self.spec().area).length();
        let wave = 0.31 * (-((self.mach - 1.12) / 0.38).powi(2)).exp();
        let hypersonic = (self.mach / 5.).min(1.);
        let field = self.field_strength();
        // Active plasma flow control reduces, but never cancels, drag.
        let cd = (0.38 + wave + 0.33 * u.y * u.y + 0.19 * u.x * u.x + 0.22 * hypersonic)
            * (1. - field * (0.20 + 0.28 * hypersonic));
        let lift = 0.41 * (2. * self.aoa).sin() * (1. - u.x * u.x);
        let side = -0.17 * u.x;
        let normal = DVec3::new(side, lift, 0.);
        let lateral = normal - u * normal.dot(u);
        // Exact quadratic drag for frozen density and direction. Rotate
        // that shortened vector for lift, which may not inject energy.
        let resistance = cd * area * self.pressure * pressure_fraction / self.mass();
        let ratio = dt * resistance / speed;
        let deflection = ratio.ln_1p() * lateral.length() / cd;
        let out = (u * deflection.cos() + lateral.normalize_or_zero() * deflection.sin())
            * (speed / (1. + ratio));
        let dv = (out - u * speed) / dt;
        let accel = self.attitude * dv;
        // Mean pressure centre slightly behind COM. At very high q the
        // magnetic envelope moves the centre inboard to unload the hull.
        let arm = 1.15 * (1. - 0.76 * field) * (1. - 0.96 * self.flow_diversion(self.mach));
        let weathercock = DVec3::Z.cross(dv * self.mass()) * arm;
        let damping = self.omega * (area * self.pressure * 140. / speed);
        let i = self.inertia();
        let brake = damping.clamp_length_max(self.omega.length() * i.min_element() / dt);
        (accel, self.attitude * weathercock - brake)
    }
}
