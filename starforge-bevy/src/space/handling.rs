//! Shared flight controls. Mouse motion is already an angle delta, but the
//! amount of banking and trim depends on the angular *rate* in radians/s.

use super::{FlightMode, ShipState, SpaceInput, integrate_attitude, ship_quat};
use crate::tween::exp_approach;
use bevy::prelude::*;

pub(super) fn steer(
    ship: &mut ShipState,
    input: &mut SpaceInput,
    mode: FlightMode,
    sensitivity: f32,
    dt: f32,
) {
    let atmo = mode == FlightMode::Atmo;
    let turn = Vec2::new(input.mouse_dx, input.mouse_dy) * (-0.0022 * sensitivity);
    input.mouse_dx = 0.;
    input.mouse_dy = 0.;
    let roll = if atmo { ship.cam_roll } else { ship.roll };
    let stick = (input.roll_left as i8 - input.roll_right as i8) as f32;
    let (pitch, yaw, roll) =
        integrate_attitude(ship.yaw, ship.pitch, roll, turn.x, turn.y, stick * 1.7 * dt);
    let rate = turn / dt.max(0.001);
    // Dead band only affects the cosmetic lean. A fast mouse flick cannot
    // upend the ship, even when multiple motion events land in one frame.
    let lean = 0.49 * rate.x.signum() * ((rate.x.abs() - 0.055).max(0.) * 0.78).tanh();
    ship.yaw = yaw;
    if atmo {
        // Preserve steep re-entry until the pilot starts levelling out.
        if ship.pitch >= -1.2 {
            ship.pitch_lim = (ship.pitch_lim - dt * 0.45).clamp(1.2, 1.55);
        }
        ship.pitch = pitch.clamp(-ship.pitch_lim, ship.pitch_lim);
        let trim = 0.08 + (rate.length() * 0.17).min(0.7) + if roll.abs() > 0.5 { 1.2 } else { 0. };
        ship.cam_roll = exp_approach(roll, 0., trim, dt);
        ship.roll = exp_approach(ship.roll, lean, 6.8, dt);
    } else {
        ship.pitch = pitch;
        ship.roll = roll;
        ship.cam_roll = exp_approach(ship.cam_roll, 0., 1.5, dt);
        ship.vis_bank = exp_approach(ship.vis_bank, lean * 0.8, 6.8, dt);
    }
}

/// Integrate speed and displacement together for dv/dt = k (target - v).
/// Using the end speed for the entire step changes stopping distance with FPS.
pub(super) fn travel(speed: &mut f32, target: f32, rate: f32, dt: f32) -> f32 {
    let fraction = -(-rate * dt).exp_m1();
    let increase = (target - *speed) * fraction;
    let distance = target * dt - increase / rate;
    *speed += increase;
    if target == 0. && speed.abs() < 0.06 {
        *speed = 0.;
    }
    distance
}

/// Attitude jets stay responsive at zero forward speed for berthing and
/// evasion. Follow the pilot's local up, independent of cosmetic turn lean.
pub(super) fn strafe(ship: &ShipState, lift: f32, dt: f32) -> Vec3 {
    if lift == 0. || ship.pulsing || ship.deck.is_some() {
        return Vec3::ZERO;
    }
    ship_quat(ship.yaw, ship.pitch, ship.roll) * Vec3::Y * (lift * 18. * dt)
}

/// Only the powered part of the charge-up tick consumes fuel. Carry the
/// remainder across taps instead of rounding away a fraction every 0.7s.
pub(super) fn pulse(ship: &mut ShipState, held: bool, dt: f32) -> i32 {
    if !held {
        ship.pulsing = false;
        ship.pulse_charge = (ship.pulse_charge - dt * 2.).max(0.);
        return 0;
    }
    let until_ignition = (1. - ship.pulse_charge) / 0.8;
    ship.pulse_charge = (ship.pulse_charge + dt * 0.8).min(1.);
    ship.pulsing = ship.pulse_charge >= 1.;
    ship.tritium_drain += (dt - until_ignition).max(0.);
    let fuel = (ship.tritium_drain / 0.7).floor();
    ship.tritium_drain -= fuel * 0.7;
    fuel as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turn_and_stopping_distance_match_across_refresh_rates() {
        let run = |fps: i32| {
            let dt = 1. / fps as f32;
            let mut ship = ShipState {
                speed: 98.,
                ..default()
            };
            let mut distance = 0.;
            for _ in 0..fps {
                let mut input = SpaceInput {
                    mouse_dx: 320. * dt,
                    ..default()
                };
                steer(&mut ship, &mut input, FlightMode::Space, 1., dt);
                distance += travel(&mut ship.speed, 0., 3.2, dt);
            }
            Vec3::new(distance, ship.yaw, ship.vis_bank)
        };
        let a = run(30);
        assert!(a.distance(run(144)) < 0.001);
        assert!(a.y < -0.7 && a.z < -0.16);
        assert!((a.x - 98. / 3.2 * (1. - (-3.2f32).exp())).abs() < 1e-4);
    }

    #[test]
    fn lift_rotates_with_the_ship_and_never_runs_in_pulse() {
        let mut ship = ShipState {
            roll: std::f32::consts::FRAC_PI_2,
            ..default()
        };
        assert!(strafe(&ship, 1., 0.5).distance(-Vec3::X * 9.) < 1e-5);
        ship.pulsing = true;
        assert_eq!(strafe(&ship, 1., 0.5), Vec3::ZERO);
    }

    #[test]
    fn pulse_preserves_fuel_fraction_and_cancels_when_empty() {
        for fps in [15, 30, 144] {
            let mut ship = ShipState::default();
            let fuel: i32 = (0..fps * 3)
                .map(|_| pulse(&mut ship, true, 1. / fps as f32))
                .sum();
            assert_eq!(fuel, 2);
            assert!((ship.tritium_drain - 0.35).abs() < 1e-4);
            assert!(ship.pulsing);
            pulse(&mut ship, false, 0.2);
            assert!(!ship.pulsing && ship.pulse_charge < 1.);
        }
    }
}
