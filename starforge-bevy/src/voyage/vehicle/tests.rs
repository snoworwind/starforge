use super::*;

fn vacuum(v: &mut Vehicle, dt: f64, command: DVec3, turn: DVec3) -> DVec3 {
    v.advance(
        dt,
        3,
        0.,
        DVec3::Y,
        DVec3::X,
        DVec3::ZERO,
        1.,
        command,
        turn,
    )
}
#[test]
fn curvature_acceleration_is_independent_of_jump_reserve() {
    for (id, (forward, lift)) in [(60., 40.); 4].into_iter().enumerate() {
        let mut v = Vehicle::new(id);
        let empty = v.max_accel();
        assert!((empty / G - forward).abs() < 1e-9);
        assert!((v.lift_accel() / G - lift).abs() < 1e-9);
        let fraction = v.mass() / (v.mass() + MAX_CARGO);
        let (forward, lift) = (forward * fraction, lift * fraction);
        v.set_cargo(40_000.);
        assert!(empty > v.max_accel());
        assert!((v.max_accel() / G - forward).abs() < 1e-10);
        assert!((v.lift_accel() / G - lift).abs() < 1e-10);
        let m = v.mass();
        let reserve = v.exotic_matter;
        let dt = 1.;
        let a = vacuum(&mut v, dt, DVec3::NEG_Z * 2500., DVec3::ZERO);
        assert!((v.thrust / m - forward * G).abs() < 1e-8);
        assert_eq!(v.mass(), m);
        assert_eq!(v.exotic_matter, reserve);
        assert!(v.power <= v.spec().reactor && v.valid());
        v.exotic_matter = 0.;
        let empty = vacuum(&mut v, dt, DVec3::NEG_Z * 2500., DVec3::ZERO);
        assert_eq!(a, empty);
        assert_eq!(v.mass(), m);
        assert!(v.valid());
        v.powered = false;
        assert_eq!(vacuum(&mut v, 1., DVec3::Y, DVec3::Y), DVec3::ZERO);
    }
}

#[test]
fn roll_impulses_and_inertial_spin_conserve_angular_momentum() {
    let mut v = Vehicle::new(0);
    let a = vacuum(&mut v, 1., DVec3::ZERO, DVec3::new(0.4, 0.13, 0.34));
    assert_eq!(a, DVec3::ZERO);
    assert_eq!(v.exotic_matter, v.capacity());
    assert_eq!(v.burn, 0.);
    assert!(v.omega.length() > 0.);
    v.powered = false;
    let momentum = |v: Vehicle| v.attitude * (v.inertia() * (v.attitude.inverse() * v.omega));
    let start = momentum(v);
    let energy = start.dot(v.omega);
    for _ in 0..3600 {
        vacuum(&mut v, 1. / 60., DVec3::ZERO, DVec3::ZERO);
    }
    let err = (momentum(v) - start).length() / start.length();
    let drift = (momentum(v).dot(v.omega) / energy - 1.).abs();
    println!("spin relative error L={err:e} energy={drift:e}");
    assert!(err < 1e-9 && drift < 1e-5);
    vacuum(&mut v, 1e6, DVec3::ZERO, DVec3::ZERO);
    assert!(v.valid() && (momentum(v) - start).length() / start.length() < 1e-9);
}

#[test]
fn heating_drag_and_stall_are_relative_to_the_air() {
    let mut v = Vehicle::new(0);
    v.powered = false;
    let vel = DVec3::new(50., -100., -400.);
    let dt = 1. / 60.;
    let a = v.advance(
        dt,
        2,
        0.,
        DVec3::Y,
        DVec3::X,
        vel,
        1.,
        DVec3::ZERO,
        DVec3::ZERO,
    );
    assert!(v.mach > 1. && a.dot(vel) < 0. && a.y > 0. && v.omega.length() > 0.);
    assert!((v.pressure - 0.5 * 1.225 * vel.length_squared()).abs() < 1e-8);
    assert!(v.aoa > 0. && v.slip > 0.);
    let gust = wind(2, 12500., DVec3::Y, DVec3::X);
    assert_eq!(
        v.advance(
            dt,
            2,
            12500.,
            DVec3::Y,
            DVec3::X,
            gust,
            1.,
            DVec3::ZERO,
            DVec3::ZERO
        ),
        DVec3::ZERO
    );
    assert!(gas(23, 0.).density > gas(2, 0.).density && gas(1, 0.).sound > gas(23, 0.).sound);
    let velocity = DVec3::NEG_Z * 12000.;
    let b = v.advance(
        1.,
        1,
        0.,
        DVec3::Y,
        DVec3::X,
        velocity,
        1.,
        DVec3::ZERO,
        DVec3::ZERO,
    );
    assert!((velocity + b).length() < velocity.length() && (velocity + b).dot(velocity) >= 0.);
}

#[test]
fn thermal_protection_rejects_normal_entry_but_sustained_boost_derates() {
    for id in 0..4 {
        let mut v = Vehicle::new(id);
        let mut naked = v;
        naked.shield = false;
        let mut hot = v;
        hot.mode = EngineMode::Boost;
        let mut peak: f64 = 0.;
        for _ in 0..1800 {
            for state in [&mut v, &mut naked] {
                let velocity = DVec3::NEG_Z * 7700. + wind(2, 50000., DVec3::Y, DVec3::X);
                state.advance(
                    0.1,
                    2,
                    50000.,
                    DVec3::Y,
                    DVec3::X,
                    velocity,
                    1.,
                    DVec3::ZERO,
                    DVec3::ZERO,
                );
            }
            peak = peak.max(v.heat);
        }
        // Observe thermal derating under sustained field load.
        let mut elapsed = 0;
        while elapsed < 3600 && hot.heat < 0.85 {
            vacuum(&mut hot, 1., DVec3::NEG_Z * 2100., DVec3::ZERO);
            elapsed += 1;
        }
        assert!(hot.exotic_matter > 0. && hot.thrust > 0.);
        println!(
            "hull {id}: protected T={:.2?} K peak={peak:.4} unprotected T4={:.2} K boost t={elapsed}s heat={:.3} authority={:.3}",
            v.temperature,
            naked.temperature[4],
            hot.heat,
            hot.authority()
        );
        assert!(peak < 0.84 && v.integrity == 1. && v.temperature[4] < naked.temperature[4]);
        assert!(hot.heat > 0.84 && hot.authority() < 0.97 && hot.valid());
        let before = hot.heat;
        vacuum(&mut hot, 86400., DVec3::ZERO, DVec3::ZERO);
        assert!(hot.heat < before && hot.valid());
    }
}

#[test]
fn vector_limits_rotate_with_ship_and_energy_failure_disables_jets() {
    for id in 0..4 {
        let mut v = Vehicle::new(id);
        v.set_cargo(40000.);
        v.attitude = DQuat::from_rotation_x(0.47) * DQuat::from_rotation_z(1.36);
        let axes = DVec3::new(v.rcs_accel(), v.lift_accel(), v.max_accel() * 0.68);
        let request = v.attitude * axes * 4.;
        let response = vacuum(&mut v, 0.01, request, DVec3::ZERO);
        assert!((response.normalize() - request.normalize()).length() < 1e-10);
        let utilisation = ((v.attitude.inverse() * response) / axes).length();
        assert!((utilisation - 1.).abs() < 1e-5 && v.main == 0.);
        assert!((v.jets - DVec3::ONE.normalize()).length() < 1e-10);
        let exotic_matter = v.exotic_matter;
        v.integrity = 0.;
        assert_eq!(vacuum(&mut v, 0.01, request, DVec3::ONE), DVec3::ZERO);
        assert_eq!((v.power, v.exotic_matter, v.burn), (0., exotic_matter, 0.));
    }
}

#[test]
fn stellar_heating_saturates_reservoir_then_coasting_restores_drive() {
    let mut v = Vehicle::new(0);
    for _ in 0..480 {
        v.advance(
            1.,
            3,
            0.,
            DVec3::Y,
            DVec3::X,
            DVec3::ZERO,
            1600.,
            DVec3::ZERO,
            DVec3::ZERO,
        );
    }
    assert!(v.heat > 1.12 && v.integrity < 1. && v.valid(), "{v:?}");
    assert!(v.storage > 0. && v.max_accel() == 0.);
    vacuum(&mut v, 86400., DVec3::ZERO, DVec3::ZERO);
    assert!(v.heat < 0.64 && v.valid() && v.max_accel() > 0.);
}

#[test]
fn thermal_lock_survives_a_reload_and_only_restarts_after_cooling() {
    let mut v = Vehicle::new(2);
    v.temperature[0] = 1190.;
    vacuum(&mut v, 0.01, DVec3::ZERO, DVec3::ZERO);
    assert!(v.tripped && v.warning() == Some("热保护停机"));
    let raw = serde_json::to_vec(&v).unwrap();
    let mut saved: Vehicle = serde_json::from_slice(&raw).unwrap();
    assert!(saved.tripped && saved.valid());
    saved.temperature[0] = 930.;
    let exotic_matter = saved.exotic_matter;
    let command = -DVec3::Z * 30.;
    assert_eq!(vacuum(&mut saved, 1., command, DVec3::X), DVec3::ZERO);
    assert!(saved.heat < 1. && saved.heat > 0.74 && saved.tripped);
    assert_eq!(saved.exotic_matter, exotic_matter);
    saved.temperature[0] = 700.;
    vacuum(&mut saved, 1., DVec3::ZERO, DVec3::ZERO);
    assert!(!saved.tripped && vacuum(&mut saved, 1., command, DVec3::ZERO).z < -29.);
    let mut old = serde_json::to_value(v).unwrap();
    old.as_object_mut().unwrap().remove("tripped");
    let restored: Vehicle = serde_json::from_value(old).unwrap();
    assert!(!restored.tripped && restored.valid());
}

#[test]
fn service_replenishes_exotic_matter_and_repairs_without_moving_the_craft() {
    for id in 0..4 {
        let mut v = Vehicle::new(id);
        v.set_cargo(31500.);
        v.attitude = DQuat::from_rotation_z(1.);
        v.omega = DVec3::Z * 0.01;
        v.powered = false;
        v.mode = EngineMode::Economy;
        v.shield = false;
        v.exotic_matter = 0.;
        v.integrity = 0.;
        v.temperature = [50000.; 6];
        v.tripped = true;
        v.storage = v.spec().reject * 48.;
        let mut split = v;
        for _ in 0..120 {
            split.service(0.1);
        }
        v.service(12.);
        assert!((v.exotic_matter - split.exotic_matter).abs() < 1e-7);
        assert!((v.temperature[0] - split.temperature[0]).abs() < 1e-6);
        assert!((v.storage_fraction() - 0.5).abs() < 1e-9);
        assert!((v.integrity - 0.2).abs() < 1e-9 && v.tripped);
        v.service(48.);
        assert!(v.temperature == Vehicle::new(id).temperature && v.integrity == 1. && !v.tripped);
        v.service(30.);
        assert_eq!(v.exotic_matter, v.capacity());
        assert_eq!(v.cargo, 31500.);
        assert_eq!(v.attitude, split.attitude);
        assert_eq!(v.omega, split.omega);
        assert!(!v.powered && !v.shield && v.mode == EngineMode::Economy && v.valid());
    }
}

#[test]
fn reentry_field_remains_on_without_main_engine_and_saturates_at_extremes() {
    let mut v = Vehicle::new(1);
    v.powered = false;
    v.heating = 1.25;
    assert!((0.98..1.).contains(&v.field_strength()));
    v.heating = 75.;
    assert_eq!(v.field_strength(), 0.5);
    v.temperature[4] = 2590.;
    assert_eq!(v.field_strength(), 0.25);
    v.temperature[4] = 2950.;
    assert_eq!(v.field_strength(), 0.);
    assert_eq!(v.warning(), Some("防护不足"));
    let mut overloaded = Vehicle::new(1);
    overloaded.pressure = 5e6;
    overloaded.load = 90.;
    overloaded.cool(2., 1., gas(2, 100.));
    assert!(overloaded.integrity < 0.995 && overloaded.heat < 0.64);
}

#[test]
fn presets_obey_reactor_and_propellant_budget() {
    for i in 0..4 {
        let mut previous = 0.;
        for mode in EngineMode::ALL {
            let mut v = Vehicle::new(i);
            v.set_cargo(MAX_CARGO);
            v.mode = mode;
            let exotic_matter = v.exotic_matter;
            let mass = v.mass();
            let a = vacuum(&mut v, 0.1, DVec3::NEG_Z * 2500., DVec3::ZERO);
            let twr = v.thrust / (G * mass);
            assert!(
                a.z < 0.
                    && twr > previous
                    && v.power <= v.spec().reactor
                    && v.exotic_matter == exotic_matter
            );
            let (main, lift) = match mode {
                EngineMode::Economy => (10., 5.),
                EngineMode::Standard => (60., 40.),
                EngineMode::Boost => (200., 150.),
            };
            let scale = (mass - MAX_CARGO) / mass;
            assert!((twr - main * scale).abs() < 1e-6);
            assert!((v.lift_accel() / G - lift * scale).abs() < 1e-6);
            previous = twr;
        }
    }
}

#[test]
fn field_diverts_hypersonic_flow_but_preserves_dynamic_pressure() {
    let mut v = Vehicle::new(0);
    let mut naked = v;
    naked.shield = false;
    let gas = gas(2, 25000.);
    let air = DVec3::NEG_Z * 6500.;
    let (drag, _) = v.aerodynamics(gas, air, 1. / 60.);
    let (raw, _) = naked.aerodynamics(gas, air, 1. / 60.);
    assert_eq!(v.pressure, naked.pressure);
    assert!(v.heating > 0. && v.heating < naked.heating * 0.05);
    assert!(drag.dot(air) < 0. && drag.length() < raw.length() * 0.1);
    assert!(v.cabin_fraction() * 200. < 0.5);
    v.aerobraking = true;
    assert_eq!(v.transmission(v.mach), (1., 1.));
    v.aerobraking = false;
    v.integrity = 0.;
    assert_eq!(v.cabin_fraction(), 1.);
    assert_eq!(v.transmission(v.mach), (1., 1.));
}
