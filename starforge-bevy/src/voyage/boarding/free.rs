//! Unsupported cabin motion and relative EVA mechanics. A saved walker
//! remains tied to a valid deck coordinate; displacement above that support
//! occupies the same live channel that carries a planetary jump.
use super::*;

pub(super) fn gravity(log: &Journal) -> bool {
    log.ground() || (log.sim.artificial && log.sim.vehicle.integrity > 0.16)
}

/// Inertial compensation is a cabin system. Nothing in the ship integrator
/// reads the artificial gravity setting, boot state or astronaut velocity.
pub(super) fn drift(
    log: &mut Journal,
    f: &mut Flight,
    keys: &ButtonInput<KeyCode>,
    deck: Deck,
    point: Vec3,
    dt: f32,
) {
    use KeyCode::*;
    let ship = log.ship;
    let boots = log.sim.boots;
    let gravity = gravity(log);
    let compensator = log.sim.vehicle.integrity;
    let residual =
        (log.sim.vehicle.attitude.inverse() * log.sim.acceleration * (1. - 0.996 * compensator))
            .as_vec3();
    let Some(p) = log.walker.as_mut() else { return };
    let frame = Quat::from_rotation_y(ship.yaw);
    let thrust = Quat::from_rotation_y(p.yaw - ship.yaw)
        * Vec3::new(
            axis(keys, KeyD, KeyA),
            axis(keys, Space, ControlLeft),
            axis(keys, KeyS, KeyW),
        );
    let b = &mut f.boarding;
    let mut velocity = frame.inverse() * b.velocity;
    let mut at = point.xz();
    let mut high = b.jump_height;
    let intervals = (dt * 90.).ceil().max(1.) as u32;
    let h = dt / intervals as f32;
    for _ in 0..intervals {
        let acceleration = if gravity {
            Vec3::NEG_Y * 9.80665
        } else if boots {
            Vec3::NEG_Y * 4.
        } else {
            thrust.clamp_length_max(1.) * 1.15 - residual
        };
        let old = velocity;
        if keys.pressed(KeyX) && !gravity && !boots {
            velocity -= velocity.clamp_length_max(2.5 * h);
        } else {
            velocity = (velocity + acceleration * h).clamp_length_max(2.5);
        }
        let delta = (old + velocity) * (0.5 * h);
        let mut target = slide(deck, at, delta.xz());
        if log.mode == Mode::Flight {
            target.x = target.x.min(SEALED);
        }
        let wall = (target - at - delta.xz()).abs();
        if wall.x > 1e-5 {
            velocity.x = 0.;
        }
        if wall.y > 1e-5 {
            velocity.z = 0.;
        }
        at = target;
        // Keep the helmet under the trim above both lift cars.
        let top = if deck == Deck::Bridge { 0.42 } else { 0.36 };
        let next = (high + delta.y).clamp(0., top);
        if next == 0. && velocity.y < 0. || next == top && velocity.y > 0. {
            velocity.y = 0.;
        }
        high = next;
    }
    place(ship, p, at, deck.height(at));
    b.velocity = frame * velocity;
    b.jump_height = high;
    b.climb = 0.;
}

/// Departure with v_rel = 0 inherits v_ship + omega × r at the lock.
/// Common gravitational acceleration cancels. Keep the local gradient
/// plus the fictitious forces of the rotating hull frame; subtract ship
/// thrust and aerodynamic acceleration, not orbital velocity.
pub(super) fn relative(sim: &dynamics::Sim, point: Vec3, velocity: Vec3, alpha: DVec3) -> Vec3 {
    let orbit = sim.state;
    let r = orbit.r;
    if r.length_squared() < 1. {
        return Vec3::ZERO;
    }
    let craft = sim.vehicle;
    let delta = craft.attitude * point.as_dvec3();
    let spin = craft.omega;
    let radial = r.normalize();
    let tidal =
        (3. * radial.dot(delta) * radial - delta) * (orbital::mu(orbit.body) / r.length().powi(3));
    let inertial = tidal
        - sim.acceleration
        - spin.cross(spin.cross(delta))
        - 2. * spin.cross(craft.attitude * velocity.as_dvec3())
        - alpha.cross(delta);
    (craft.attitude.inverse() * inertial).as_vec3()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cabin_push_coasts_before_boot_capture_and_does_not_push_ship() {
        let mut log = Journal::new(2);
        let mut p = log.ship;
        p.pitch = 0.;
        place(log.ship, &mut p, STANDING, BRIDGE);
        log.walker = Some(p);
        log.sim.artificial = false;
        let mut f = Flight::default();
        let mut keys = ButtonInput::default();
        keys.press(KeyCode::Space);
        let before = log.sim.state;
        for _ in 0..10 {
            walk(&mut log, &mut f, &keys, Vec2::ZERO, 0.01);
        }
        keys.reset_all();
        let h = f.boarding.jump_height;
        let v = f.boarding.velocity.y;
        for _ in 0..50 {
            walk(&mut log, &mut f, &keys, Vec2::ZERO, 0.01);
        }
        assert!((f.boarding.jump_height - h - 0.5 * v).abs() < 1e-4 && v > 0.1);
        log.sim.boots = true;
        for _ in 0..40 {
            walk(&mut log, &mut f, &keys, Vec2::ZERO, 0.01);
        }
        assert_eq!(f.boarding.jump_height, 0.);
        assert_eq!(log.sim.state.r, before.r);
        assert_eq!(log.sim.state.v, before.v);
        assert!(stable(&log));
    }
    #[test]
    fn orbital_release_cancels_uniform_gravity_and_retains_tides() {
        let mut log = Journal::new(2);
        let f = Flight {
            velocity: Vec3::X * 7670.,
            ..Default::default()
        };
        log.sim.state = orbital::State {
            body: 2,
            r: DVec3::Y * 6771000.,
            v: DVec3::X * 7670.,
        };
        assert!(eva::denied(&log, &f).is_none());
        let tidal = relative(&log.sim, Vec3::Y * 10., Vec3::ZERO, DVec3::ZERO);
        assert!((2.5e-5..2.7e-5).contains(&tidal.y));
        log.sim.acceleration = DVec3::NEG_Z * 5.;
        assert_eq!(
            relative(&log.sim, Vec3::Y * 10., Vec3::ZERO, DVec3::ZERO).z,
            5.
        );
        assert!(eva::denied(&log, &f).is_some());
        log.sim.acceleration = DVec3::ZERO;
        log.sim.vehicle.omega = DVec3::Z * 0.1;
        let centrifugal = relative(&log.sim, Vec3::Y * 10., Vec3::ZERO, DVec3::ZERO);
        assert!((centrifugal.y - tidal.y - 0.1).abs() < 1e-6);
    }
}
