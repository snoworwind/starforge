//! Local hull axes: +X starboard, +Y dorsal, -Z nose. All trajectory-side
//! quantities are SI, f64 and expressed in the active inertial frame.
use bevy::math::{DQuat, DVec3};
use serde::{Deserialize, Serialize};

mod aero;
mod rotation;
mod thermal;
pub(super) use aero::{gas, wind};

const G: f64 = 9.80665;
const MAX_CARGO: f64 = 40_000.;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum EngineMode {
    Economy,
    #[default]
    Standard,
    Boost,
}
impl EngineMode {
    pub const ALL: [Self; 3] = [Self::Economy, Self::Standard, Self::Boost];
    pub fn label(self) -> &'static str {
        match self {
            Self::Economy => "经济",
            Self::Standard => "标准",
            Self::Boost => "极限",
        }
    }
}

// The pilot's selection survives automatic field changes during a route.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Program {
    #[default]
    Pilot,
    Cruise,
    Docking,
}
struct Spec {
    dry: f64,
    drive_mass: f64,
    main: f64,
    vtol: f64,
    reactor: f64,
    reject: f64,
    // Principal moments per kg and projected area in the stock loadout.
    inertia: DVec3,
    area: DVec3,
    servo: f64,
}

impl Spec {
    fn gross(&self) -> f64 {
        self.dry + self.drive_mass + MAX_CARGO
    }
}
const FLEET: [Spec; 4] = [
    Spec {
        dry: 500_000.,
        drive_mass: 310_000.,
        main: 6.,
        vtol: 2.8,
        reactor: 81.25,
        reject: 98.,
        inertia: DVec3::new(374., 463., 126.),
        area: DVec3::new(982., 2511., 622.),
        servo: 0.87,
    },
    Spec {
        dry: 1_200_000.,
        drive_mass: 1_020_000.,
        main: 2.5,
        vtol: 1.6,
        reactor: 77.5,
        reject: 108.,
        inertia: DVec3::new(360., 491., 165.),
        area: DVec3::new(998., 2624., 672.),
        servo: 0.43,
    },
    Spec {
        dry: 690_000.,
        drive_mass: 460_000.,
        main: 9.,
        vtol: 3.5,
        reactor: 148.75,
        reject: 179.,
        inertia: DVec3::new(386., 472., 121.),
        area: DVec3::new(960., 2497., 607.),
        servo: 1.12,
    },
    Spec {
        dry: 1_430_000.,
        drive_mass: 1_120_000.,
        main: 2.,
        vtol: 1.4,
        reactor: 92.5,
        reject: 128.,
        inertia: DVec3::new(388., 481., 128.),
        area: DVec3::new(990., 2547., 618.),
        servo: 0.35,
    },
];

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub(super) struct Vehicle {
    pub variant: usize,
    pub attitude: DQuat,
    pub omega: DVec3,
    // Percentage points in a separate jump reservoir. Its contents have negligible mass.
    #[serde(default = "full_reserve")]
    pub exotic_matter: f64,
    pub cargo: f64,
    pub mode: EngineMode,
    #[serde(default)]
    pub program: Program,
    pub powered: bool,
    pub burn: f64,
    pub main: f64,
    pub heat: f64,
    pub power: f64,
    pub temperature: [f64; 6],
    pub shield: bool,
    // Retract the outer flow diverter during planned aerobraking.
    #[serde(skip)]
    pub aerobraking: bool,
    #[serde(default)]
    pub tripped: bool,
    pub integrity: f64,
    pub mach: f64,
    pub pressure: f64,
    pub heating: f64,
    pub aoa: f64,
    pub slip: f64,
    pub load: f64,
    pub thrust: f64,
    pub jets: DVec3,
    pub torque: DVec3,
    // Energy in the phase-change reservoir, MJ.
    storage: f64,
}
impl Default for Vehicle {
    fn default() -> Self {
        Self::new(0)
    }
}
fn full_reserve() -> f64 {
    100.
}
impl Vehicle {
    pub fn new(variant: usize) -> Self {
        let variant = variant.min(FLEET.len() - 1);
        Self {
            variant,
            attitude: DQuat::IDENTITY,
            omega: DVec3::ZERO,
            exotic_matter: 100.,
            cargo: 0.,
            mode: EngineMode::Standard,
            program: Program::Pilot,
            powered: true,
            burn: 0.,
            main: 0.,
            heat: 0.,
            power: 0.,
            temperature: [480., 370., 289., 294., 290., 300.],
            shield: true,
            aerobraking: false,
            tripped: false,
            integrity: 1.,
            mach: 0.,
            pressure: 0.,
            heating: 0.,
            aoa: 0.,
            slip: 0.,
            load: 0.,
            thrust: 0.,
            jets: DVec3::ZERO,
            torque: DVec3::ZERO,
            storage: 0.,
        }
    }
    pub fn valid(&self) -> bool {
        self.variant < FLEET.len()
            && self.attitude.is_normalized()
            && self.omega.is_finite()
            && self.jets.is_finite()
            && self.torque.is_finite()
            && (0.0..=self.capacity()).contains(&self.exotic_matter)
            && (0.0..=MAX_CARGO).contains(&self.cargo)
            && (0.0..=1.).contains(&self.integrity)
            && self.storage <= self.spec().reject * 48. + 1e-6
            && self.temperature.iter().all(|t| (0.0..=50_000.).contains(t))
            && [
                self.burn,
                self.main,
                self.heat,
                self.power,
                self.mach,
                self.pressure,
                self.heating,
                self.load,
                self.thrust,
                self.storage,
            ]
            .iter()
            .all(|n| n.is_finite() && *n >= 0.)
            && self.aoa.is_finite()
            && self.slip.is_finite()
    }
    fn spec(&self) -> &'static Spec {
        &FLEET[self.variant]
    }
    pub fn jump_cost(&self) -> f64 {
        self.capacity() / 20.
    }
    pub fn capacity(&self) -> f64 {
        100.
    }
    pub fn mass(&self) -> f64 {
        self.spec().dry + self.spec().drive_mass + self.cargo
    }
    pub fn set_cargo(&mut self, kg: f64) {
        self.cargo = kg.clamp(0., MAX_CARGO);
    }
    pub fn jumps_left(&self) -> u8 {
        (self.exotic_matter / self.jump_cost()).floor() as u8
    }
    // Empty hull ratings. Precision and long-duration programs use separate,
    // hull-specific continuous ratings. Cargo never changes installed force.
    fn rated_axes(&self) -> (f64, f64) {
        let spec = self.spec();
        let dry = spec.dry + spec.drive_mass;
        let (forward, vertical) = match self.program {
            Program::Pilot => match self.mode {
                EngineMode::Economy => (10., 5.),
                EngineMode::Standard => (60., 40.),
                EngineMode::Boost => (200., 150.),
            },
            program => {
                let factor = if program == Program::Cruise {
                    0.14
                } else {
                    0.23
                } * spec.gross()
                    / dry;
                (spec.main * factor, spec.vtol * factor)
            }
        };
        let scale = G * self.authority() * dry / self.mass();
        (forward * scale, vertical * scale)
    }
    // Compensation acts only on occupants. Structural loads stay unfiltered.
    pub fn cabin_fraction(&self) -> f64 {
        1. - 0.998 * self.integrity
    }
    pub fn active_label(&self) -> &'static str {
        match self.program {
            Program::Cruise => "深空巡航",
            Program::Docking => "精密对接",
            Program::Pilot => self.mode.label(),
        }
    }
    fn authority(&self) -> f64 {
        if !self.powered || self.tripped {
            return 0.;
        }
        // At protection limit the field shunts the drive bus. Damaged
        // hardware cannot make nameplate thrust even after cooling.
        (1. - (self.heat - 0.84).max(0.) * 3.8).max(0.) * self.integrity
    }
    pub fn max_accel(&self) -> f64 {
        self.rated_axes().0
    }
    pub fn lift_accel(&self) -> f64 {
        self.rated_axes().1
    }
    pub fn rcs_accel(&self) -> f64 {
        self.lift_accel() * 0.90
    }

    /// Mean non-gravitational acceleration over dt. air_velocity is the
    /// velocity relative to rigid co-rotation, before zonal winds.
    #[allow(clippy::too_many_arguments)]
    pub fn advance(
        &mut self,
        dt: f64,
        body: usize,
        altitude: f64,
        up: DVec3,
        east: DVec3,
        air_velocity: DVec3,
        flux: f64,
        request: DVec3,
        turn: DVec3,
    ) -> DVec3 {
        if !dt.is_finite() || dt <= 0. {
            return DVec3::ZERO;
        }
        let gas = gas(body, altitude);
        let air = air_velocity - wind(body, altitude, up, east);
        let (drag, moment) = self.aerodynamics(gas, air, dt);
        let drive = self.propulsion(dt, request, turn, moment);
        let result = drive + drag;
        self.load = result.length() / G;
        self.cool(dt, flux, gas);
        result
    }
}

#[cfg(test)]
mod tests;
