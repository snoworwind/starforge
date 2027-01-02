//! Shared flight instruments and aerodynamic camera response. The heat
//! shield display uses the same air-relative velocity as the shock mesh.
use super::*;

#[derive(Clone, Copy, Debug)]
pub(super) struct Reading {
    pub load: f32,
    pub flux: f32,
    pub pressure: f32,
    pub gamma: f32,
}

pub(super) fn buffet(load: f32, q: f32) -> f32 {
    load * (0.19 + 0.81 * (q / (q + 26.)).sqrt())
}

impl Reading {
    pub fn sample(log: &Journal, flight: &Flight) -> Option<Self> {
        let wind = entry::wind(log, flight);
        let speed = wind.length();
        let p = log.ship;
        let load = entry::heat(p, speed);
        if !speed.is_finite() || !load.is_finite() || load <= 0. {
            return None;
        }
        Some(Self {
            load,
            flux: entry::flux_mw(p, speed),
            pressure: entry::dynamic_kpa(p, speed),
            // A velocity angle, independent of hull pitch, bank and
            // camera orientation. Preserve vertical automatic descent.
            gamma: wind.y.atan2(wind.xz().length()).to_degrees(),
        })
    }

    // Plasma may already be bright in thin air, with very little
    // mechanical shaking. Blend in pressure smoothly as the air thickens.
    pub fn buffet(self) -> f32 {
        buffet(self.load, self.pressure)
    }

    pub fn phase(self) -> &'static str {
        if self.gamma < -0.5 {
            "再入"
        } else if self.gamma > 0.5 {
            "爬升"
        } else {
            "掠飞"
        }
    }
}

pub(super) fn preview_position(log: &mut Journal) {
    // Cross the evening limb obliquely. Keep the Sun to port, well
    // clear of the pilot's reticle throughout the initial approach.
    let sun = nav::sun(2, log.utc);
    let angle = 84_f64.to_radians();
    let ship = &mut log.ship;
    ship.up = (sun * angle.cos() + nav::east(sun) * angle.sin()).normalize();
    ship.east = nav::east(ship.up);
    ship.altitude = 58_000.;
    let local = ship.frame().transpose() * sun;
    ship.yaw = ((-local.x).atan2(-local.z) - 102_f64.to_radians()) as f32;
    ship.pitch = -2.7_f32.to_radians();
}

pub(super) fn set_cruise(log: &Journal, flight: &mut Flight) {
    let p = log.ship;
    flight.cruise = 0.6;
    // Seed an Earth-return trajectory in m/s. Cruise now commands thrust,
    // independent of airspeed, and X requires a finite retro-burn.
    let forward = Quat::from_euler(EulerRot::YXZ, p.yaw, p.pitch, 0.) * Vec3::NEG_Z;
    flight.velocity = forward * 8_900.;
    flight.notify("再入试航   ·   F 切换视角   ·   X 制动");
}

pub(super) fn preview(pass: Res<Passport>, mut flight: ResMut<Flight>) {
    set_cruise(&pass.log, &mut flight);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vibrations_integrate_over_the_frame_and_cross_the_clock_seam() {
        let mut a = CameraFeel::default();
        a.advance_phase(1. / 30.);
        for rate in [
            9.3_f32, 17.1, 19.3, 23.7, 25.3, 27.1, 29.1, 31.3, 31.7, 41.3, 47.9,
        ] {
            let x = rate * a.shutter;
            assert!((a.sway(rate) - (1. - x.cos()) / x).abs() < 1e-6);
            assert!((a.heave(rate) - x.sin() / x).abs() < 1e-6);
            let mut b = CameraFeel {
                phase: std::f32::consts::TAU * 10. - 0.01,
                ..default()
            };
            b.advance_phase(0.02);
            assert!(b.phase < 0.011 && b.sway(rate).abs() < 0.0002);
        }
        a.advance_phase(0.1);
        assert_eq!(a.sway(47.9), 0.);
        assert_eq!(a.heave(41.3), 0.);
    }

    #[test]
    fn preview_is_a_real_sunlit_glide_at_every_season() {
        for day in (0..366).step_by(17) {
            let mut log = Journal::new(2);
            log.utc = 1_767_225_600. + f64::from(day) * 86400.;
            preview_position(&mut log);
            let mut f = Flight::default();
            set_cruise(&log, &mut f);
            let sun = log.ship.frame().transpose() * nav::sun(2, log.utc);
            let local = Quat::from_rotation_y(-log.ship.yaw) * sun.as_vec3();
            assert!(local.x < -0.9 && (0.09..0.12).contains(&local.y));
            assert!(log.ship.valid());
            let a = Reading::sample(&log, &f).unwrap();
            assert!(a.load > 0.15 && (5.0..180.).contains(&a.pressure), "{a:?}");
            assert!((a.gamma + 2.7).abs() < 0.01 && a.phase() == "再入");
            assert!(a.buffet() > 0. && a.buffet() < a.load);
            assert_eq!(f.cruise, 0.6);
            assert!(f.course.is_none() && f.avionics.hold.is_none());
        }
    }

    #[test]
    fn glide_and_brake_drive_the_real_steering_and_thermal_state() {
        let mut final_height = None;
        for hz in [24, 60, 144] {
            let mut log = Journal::new(2);
            log.mode = Mode::Flight;
            preview_position(&mut log);
            let mut f = Flight::default();
            set_cruise(&log, &mut f);
            let mut input = ButtonInput::default();
            let dt = 1. / hz as f32;
            for step in 0..3 * hz {
                if step == hz {
                    assert!(log.ship.altitude < 57_980.);
                    assert_eq!(Reading::sample(&log, &f).unwrap().phase(), "再入");
                    input.press(KeyCode::KeyX);
                }
                f.feel.advance_phase(dt);
                steer(&mut log, &mut f, &input, Vec2::ZERO, dt);
                input.reset_all();
            }
            // Braking from orbital velocity for two seconds must leave
            // substantial kinetic energy and a visible shock.
            assert!((8000.0..8890.).contains(&f.velocity.length()) && f.cruise == 0.);
            assert!(log.sim.vehicle.exotic_matter == log.sim.vehicle.capacity());
            assert!(Reading::sample(&log, &f).is_some());
            let reference = *final_height.get_or_insert(log.ship.altitude);
            assert!((log.ship.altitude - reference).abs() < 5.);
        }
    }

    #[test]
    fn instruments_follow_velocity_through_pitch_reversal_and_vacuum() {
        let mut log = Journal::new(2);
        log.ship.altitude = 47000.;
        log.ship.pitch = -0.8;
        let mut f = Flight::default();
        assert!(Reading::sample(&log, &f).is_none());
        for (heading, label, gamma) in [
            (Vec3::X, "掠飞", 0.),
            (Vec3::Y, "爬升", 90.),
            (Vec3::NEG_Y, "再入", -90.),
        ] {
            f.velocity = heading * 8000.;
            let a = Reading::sample(&log, &f).unwrap();
            assert_eq!(a.phase(), label);
            assert!((a.gamma - gamma).abs() < 0.001);
            f.velocity *= 1.5;
            let b = Reading::sample(&log, &f).unwrap();
            assert!((b.flux / a.flux - 3.375).abs() < 0.001);
            assert!((b.pressure / a.pressure - 2.25).abs() < 0.001);
            assert!(b.buffet() > a.buffet());
        }
        for body in [0, 3, 5, 6, 7, 8] {
            log.ship.body = body;
            assert!(Reading::sample(&log, &f).is_none());
        }
    }
}

// Integrated emission seen through two openings in the pressure hull.
// The windward lip is brighter than the trailing wake. Both halves
// share the slowly passing shock and retain a smaller local ripple.
#[derive(Clone, Copy, Default)]
pub(super) struct Spill {
    pub canopy: Vec3,
    pub port: [Vec3; 2],
    pub skin: [Vec3; 4],
}

impl Spill {
    pub fn sample(log: &Journal, f: &Flight, hull: Quat) -> Self {
        let Some(a) = Reading::sample(log, f) else {
            return Self::default();
        };
        let face = hull.inverse() * entry::wind(log, f).normalize_or_zero();
        let colour = entry::heat_tint(log.ship.body, a.load);
        let mut spill = Self::from_wind(face, a, colour, log.elapsed);
        let v = log.sim.vehicle;
        let field = v.field_strength() as f32;
        let cold = Vec3::new(0.18, 0.39, 1.0) * field * a.load.powi(2);
        let flicker = |delay: f64| {
            let time = log.elapsed - delay;
            1. + a.buffet() * ((time * 13.2).sin() * 0.13 + (time * 26.8).sin() * 0.09) as f32
        };
        // The limiters on the pilot's visor only affect transmitted
        // light. The rails and glareshield still catch a cool return
        // from the upstream ion sheet, offset from the red wake.
        let front = (-face.z).max(0.);
        spill.canopy += cold * (0.09 + 0.33 * front) * flicker(0.);
        spill.port[0] += cold * (0.15 + 0.22 * front) * flicker(0.16);
        spill.port[1] += cold * 0.08 * flicker(0.22);
        for (i, sample) in spill.skin.iter_mut().enumerate() {
            let side = if i % 2 == 0 { -1. } else { 1. };
            let fore = i < 2;
            let component = if fore { front } else { face.z.max(0.) };
            let angle = (side * face.x + 0.6 * component).clamp(-1., 1.);
            let gain = (0.70 + 0.52 * angle) * (0.82 + 0.33 * a.buffet());
            let warm = colour * Vec3::new(1., 0.56, 0.11) * a.load.powf(1.52);
            let pulse = flicker((i as f64) * 0.069);
            *sample = if fore {
                (0.42 * warm + 1.12 * cold) * gain * pulse
            } else {
                (warm + 0.12 * cold) * gain * pulse
            };
        }
        spill
    }

    fn from_wind(face: Vec3, a: Reading, colour: Vec3, time: f64) -> Self {
        let pulse = |offset: f64| {
            let wave =
                (time * 13.2 + offset).sin() * 0.071 + (time * 21.9 - offset * 0.6).cos() * 0.036;
            let surge = (time * 5.8).sin() * 0.064;
            (1. + surge as f32) + (wave as f32) * a.buffet()
        };
        let exposure = |dot: f32| {
            let x = (0.5 + 0.5 * dot).clamp(0., 1.);
            0.09 + 0.91 * x * x * (3. - 2. * x)
        };
        let radiance = colour * a.load.powi(2);
        Self {
            skin: [Vec3::ZERO; 4],
            canopy: radiance * exposure(face.dot(Vec3::new(0., 0.28, -0.96))) * pulse(0.),
            port: [1., -1.].map(|side| {
                let outward = Vec3::new(-0.96, 0., -side * 0.28);
                radiance * (1.7 * exposure(face.dot(outward)) * pulse(2.1 + 0.48 * f64::from(side)))
            }),
        }
    }
}

#[cfg(test)]
mod spill_tests {
    use super::*;

    #[test]
    fn light_moves_across_the_aperture_and_dims_in_the_wake() {
        let a = Reading {
            load: 0.8,
            flux: 4.,
            pressure: 75.,
            gamma: -9.,
        };
        let sample = |v| Spill::from_wind(v, a, Vec3::ONE, 101.);
        let nose = sample(Vec3::NEG_Z);
        let tail = sample(Vec3::Z);
        assert!(nose.canopy.x > 6. * tail.canopy.x);
        assert!(nose.port[0].x > nose.port[1].x);
        assert!(tail.port[0].x < tail.port[1].x);
        assert!(sample(Vec3::NEG_X).port[0].x > 6. * sample(Vec3::X).port[0].x);
        let log = Journal::new(2);
        let dark = Spill::sample(&log, &Flight::default(), Quat::IDENTITY);
        assert_eq!(dark.port, [Vec3::ZERO; 2]);
        assert_eq!(dark.canopy, Vec3::ZERO);
    }
}

#[test]
fn forward_shield_cools_the_rim_colour_and_side_slip_illuminates_the_windward_side() {
    let mut log = Journal::new(2);
    log.ship.altitude = 58000.;
    let mut f = Flight {
        velocity: Vec3::NEG_Z * 8900.,
        ..default()
    };
    let hot = Spill::sample(&log, &f, Quat::IDENTITY);
    assert!(hot.canopy.x > 0.1 && hot.skin[2].x > hot.skin[2].z);
    assert!(hot.skin[0].z > 0.2 && hot.skin[0].z > hot.skin[2].z);
    log.sim.vehicle.shield = false;
    let bare = Spill::sample(&log, &f, Quat::IDENTITY);
    assert!(bare.skin[0].z < 0.2 * hot.skin[0].z && bare.canopy.z < hot.canopy.z);
    f.velocity = Vec3::X * 8900.;
    let right = Spill::sample(&log, &f, Quat::IDENTITY);
    assert!(right.skin[3].x > 3. * right.skin[2].x);
    log.ship.body = 3;
    assert_eq!(
        Spill::sample(&log, &f, Quat::IDENTITY).skin,
        [Vec3::ZERO; 4]
    );
}
