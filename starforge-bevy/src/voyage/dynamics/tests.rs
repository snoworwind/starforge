use super::*;
const EPOCH: f64 = 1798790400.;
fn start(variant: usize) -> (Journal, Flight) {
    let mut log = Journal::new(2);
    log.utc = EPOCH;
    super::super::land(&mut log);
    let mut f = Flight::default();
    f.guard.variant = variant;
    initialize(&mut log, &mut f);
    (log, f)
}
fn snap(log: &Journal, name: &str) {
    if let Ok(dir) = std::env::var("STARFORGE_FLIGHT_LOG") {
        std::fs::write(
            std::path::Path::new(&dir).join(format!("{name}.json")),
            serde_json::to_vec(log).unwrap(),
        )
        .unwrap()
    }
}
fn run(l: &mut Journal, f: &mut Flight, c: Command) {
    command(l, f, c);
    assert_eq!(l.sim.mode, Mode::Autopilot, "{}", l.sim.status);
    l.sim.warp = 9;
    l.sim.auto_warp = false;
    let start = l.utc;
    let mut last = Stage::Idle;
    let mut recorded = false;
    for i in 0..3000 {
        frame(l, f, &ButtonInput::default(), Vec2::ZERO, 0.1);
        let s = &l.sim;
        let p = l.ship;
        if i % 100 == 0 || last != s.stage {
            println!(
                "{} t={:.1} {:?} {} h={:.1} v={:.2} vr={:.1} exotic_matter={:.2} heat={:.2} to={:.1} {}",
                s.vehicle.variant,
                l.utc - start,
                s.stage,
                p.body,
                p.altitude,
                s.state.v.length(),
                f.velocity.y,
                s.vehicle.exotic_matter,
                s.vehicle.heat,
                s.state.relative(s.target, l.utc).r.length(),
                s.status
            );
            last = s.stage;
        }
        if s.vehicle.variant == 0 {
            if s.target == 3
                && s.duration == 0.
                && p.body == 2
                && p.altitude > 30000000.
                && !recorded
            {
                snap(l, "transfer");
                let mut pass = super::super::Passport::preview("earth", false);
                let path =
                    std::env::temp_dir().join(format!("voyage-lunar-{}.json", std::process::id()));
                pass.test_path = Some(path.clone());
                assert!(pass.write_journal(l));
                drop(pass);
                let restored = super::super::journal::read(&path).unwrap().unwrap();
                std::fs::remove_file(path).unwrap();
                assert!(restored.sim.state.r.distance(l.sim.state.r) < 1e-5);
                assert!(restored.sim.state.v.distance(l.sim.state.v) < 1e-7);
                assert_eq!(restored.sim.stage, l.sim.stage);
                *l = restored;
                *f = Flight::default();
                assert!(l.valid());
                recorded = true;
            } else if p.body == 3
                && s.stage == Stage::Descent
                && p.altitude - terrain::height(3, p.up) < 60.
            {
                snap(l, "landing")
            } else if s.stage == Stage::Launch
                && p.body == 2
                && s.target == 2
                && p.altitude > 80000.
                && p.altitude < 150000.
            {
                snap(l, "ascent")
            }
        }
        if l.sim.stage == Stage::Idle || l.ground() || l.sim.stage == Stage::Docked {
            return;
        }
    }
    panic!("timeout {:?}", l.sim.state)
}
fn orbit(l: &mut Journal, f: &mut Flight) {
    run(
        l,
        f,
        Command::Orbit {
            height: 400000.,
            inclination: 0.9,
            ecc: 0.,
        },
    );
    let el = l.sim.state.elements();
    println!("circularized {el:?}");
    assert!(el.ecc < 0.001 && (el.peri - l.ship.radius() - 400000.).abs() < 1500.);
    if l.sim.vehicle.variant == 0 {
        snap(l, "orbit")
    }
}
#[test]
fn fleet() {
    for i in 0..4 {
        let (mut l, mut f) = start(i);
        let p = l.ship;
        orbit(&mut l, &mut f);
        run(&mut l, &mut f, site(p, true));
        assert!(l.ground());
        assert!(l.ship.up.distance(p.up) * p.radius() < 600.);
    }
}
#[test]
fn lunar() {
    let (mut l, mut f) = start(0);
    let home = l.ship;
    run(&mut l, &mut f, site(Position::anchor(3), true));
    assert_eq!(l.ship.body, 3);
    assert!(l.ground());
    run(&mut l, &mut f, site(home, true));
    assert_eq!(l.ship.body, 2);
    assert!(l.ground())
}
#[test]
fn mars() {
    let (mut l, mut f) = start(0);
    run(&mut l, &mut f, site(Position::anchor(4), false));
    assert_eq!(l.ship.body, 4);
    assert!(l.sim.state.elements().ecc < 0.001)
}
#[test]
fn jovian() {
    let mut l = Journal::new(5);
    l.utc = EPOCH;
    let mut f = Flight::default();
    for b in [15, 16] {
        run(&mut l, &mut f, site(Position::anchor(b), false));
        assert_eq!(l.ship.body, b);
        assert!(l.sim.state.elements().ecc < 0.001)
    }
}
#[test]
fn freefall() {
    let mut results = vec![];
    for fps in [30, 60, 144] {
        let mut l = Journal::new(2);
        l.utc = EPOCH;
        l.ship.altitude = 400000.;
        let mut f = Flight::default();
        command(&mut l, &mut f, Command::Power(false));
        for _ in 0..fps * 10 {
            frame(
                &mut l,
                &mut f,
                &ButtonInput::default(),
                Vec2::ZERO,
                1. / fps as f32,
            )
        }
        println!("{fps} fps fell {:.6} m", 400000. - l.ship.altitude);
        assert!((425.0..440.).contains(&(400000. - l.ship.altitude)));
        results.push(l.sim.state.r)
    }
    assert!(results.iter().all(|p| p.distance(results[0]) < 0.001))
}
fn circular() -> (Journal, Flight) {
    let mut l = Journal::new(2);
    l.utc = EPOCH;
    l.ship.altitude = 400000.;
    let mut f = Flight::default();
    initialize(&mut l, &mut f);
    let s = &mut l.sim.state;
    s.v = s.axes()[0] * (mu(2) / s.r.length()).sqrt();
    l.sim.mode = Mode::Guidance;
    l.sim.aim = Aim::Free;
    (l, f)
}
#[test]
fn dock() {
    for mode in EngineMode::ALL {
        dock_with(mode);
    }
}
fn dock_with(mode: EngineMode) {
    let (mut l, mut f) = circular();
    command(&mut l, &mut f, Command::Engine(mode));
    let start = station(2, l.utc);
    assert!(start.r.distance(l.sim.state.r) > 1_000_000.);
    let exotic_matter = l.sim.vehicle.exotic_matter;
    command(&mut l, &mut f, Command::Dock);
    assert_eq!(l.sim.dock.unwrap().r, start.r);
    command(&mut l, &mut f, Command::Warp(9));
    let mut recorded = false;
    // Final 500 m fly at 1×, with an axial speed capped at 3 m/s.
    for _ in 0..3000 {
        frame(&mut l, &mut f, &ButtonInput::default(), Vec2::ZERO, 0.1);
        let d = station(2, l.utc);
        let range = d.r.distance(l.sim.state.r);
        assert!(l.sim.state.r.length() > BODIES[2].radius + 300_000.);
        if (350.0..600.0).contains(&range) && l.sim.dock_final && !recorded {
            snap(&l, "approach");
            recorded = true;
        }
        if l.sim.stage == Stage::Docked {
            break;
        }
    }
    assert!(recorded && l.sim.vehicle.exotic_matter == exotic_matter);
    assert_eq!(l.sim.stage, Stage::Docked);
    assert!(l.valid());
    snap(&l, "docked");
    let saved = serde_json::to_vec(&l).unwrap();
    l = serde_json::from_slice(&saved).unwrap();
    command(&mut l, &mut f, Command::Mode(Mode::Manual));
    assert_eq!(l.sim.stage, Stage::Docked);
    command(&mut l, &mut f, Command::Warp(6));
    let locked = l.sim.vehicle.exotic_matter;
    for _ in 0..8 {
        frame(&mut l, &mut f, &ButtonInput::default(), Vec2::ZERO, 0.1);
        let d = station(2, l.utc);
        let s = l.sim.state;
        let offset = s.r - d.r;
        assert!((offset.length() - STANDOFF).abs() < 1e-5);
        assert!((port_frame(d) * DVec3::NEG_Z).dot(offset.normalize()) > 0.999999);
        assert!((l.sim.vehicle.attitude * DVec3::Z).dot(offset.normalize()) > 0.999999);
        assert!(d.v.distance(s.v) < 0.2);
    }
    assert!((l.sim.vehicle.exotic_matter - locked).abs() < 1e-5);
    command(&mut l, &mut f, Command::Undock);
    assert_eq!(l.sim.stage, Stage::Rendezvous);
    assert!(l.sim.separating);
    command(&mut l, &mut f, Command::Warp(5));
    for _ in 0..1200 {
        frame(&mut l, &mut f, &ButtonInput::default(), Vec2::ZERO, 0.1);
        if l.sim.stage == Stage::Idle {
            break;
        }
    }
    assert_eq!(l.sim.stage, Stage::Idle);
    let clearance = l.sim.state.r.distance(station(2, l.utc).r);
    assert_eq!(l.sim.vehicle.mode, mode);
    assert_eq!(l.sim.vehicle.program, Program::Pilot);
    assert!((clearance - 500.).abs() < 0.5, "{clearance}");
    assert!(l.sim.vehicle.exotic_matter == locked);
}

#[test]
fn station_orbits_do_not_depend_on_the_player() {
    for (body, spec) in BODIES.iter().enumerate() {
        let d = station(body, EPOCH);
        assert!(d.r.length() > spec.radius && d.r.is_finite());
        assert!(d.r.normalize().dot(d.v.normalize()).abs() < 1e-10);
        let expected = d.r.length() * std::f64::consts::TAU / d.v.length();
        let next = station(body, EPOCH + expected);
        assert!(d.r.distance(next.r) < 0.1);
    }
}
#[test]
fn finite_burn() {
    let (mut l, mut f) = circular();
    let n = Node {
        time: EPOCH + 30.,
        dv: DVec3::X * 42.,
    };
    let init = l.sim.state;
    run(&mut l, &mut f, Command::Nodes(vec![n], true));
    let predicted = orbital::predict(init, EPOCH, l.utc - EPOCH, 3, &[n]);
    let v = predicted.samples.last().unwrap().1;
    let dx = v.r.distance(l.sim.state.r);
    let dv = v.v.distance(l.sim.state.v);
    println!("finite burn miss {dx} m / {dv} m/s");
    assert!(dx < 10. && dv < 0.2);
}
#[test]
fn warp() {
    let mut r = None;
    for (warp, rate) in RATES.iter().enumerate() {
        let (mut l, mut f) = circular();
        l.sim.warp = warp;
        l.sim.stop_at = Some(EPOCH + 120.);
        for _ in 0..1210 {
            frame(&mut l, &mut f, &ButtonInput::default(), Vec2::ZERO, 0.1);
            if l.sim.stop_at.is_none() {
                break;
            }
        }
        let miss = l.sim.state.r.distance(*r.get_or_insert(l.sim.state.r));
        println!("warp {rate} miss {miss} m");
        assert!(miss < 2. && (l.utc - EPOCH - 120.).abs() < 0.001)
    }
}
#[test]
fn lambert_flight() {
    let (mut l, mut f) = circular();
    let routes = orbital::windows_from(l.sim.state, 3, l.utc);
    let w = routes.iter().min_by(|a, b| a.dv.total_cmp(&b.dv)).unwrap();
    run(
        &mut l,
        &mut f,
        Command::Transfer {
            body: 3,
            departure: w.departure,
            duration: w.duration,
            injection: w.injection,
        },
    );
    assert_eq!(l.ship.body, 3);
    assert!(l.sim.state.elements().ecc < 0.001)
}

#[test]
fn earth_to_jupiter() {
    let (mut l, mut f) = start(0);
    run(&mut l, &mut f, site(Position::anchor(5), false));
    assert_eq!(l.ship.body, 5);
    assert!(l.sim.state.elements().ecc < 0.001);
}

#[test]
fn hover_and_agl() {
    let mut l = Journal::new(2);
    l.utc = EPOCH;
    l.ship.pitch = 0.;
    l.ship.up = nav::normal(0., -140.);
    l.ship.east = nav::east(l.ship.up);
    l.ship.altitude = 800.;
    let mut f = Flight::default();
    command(
        &mut l,
        &mut f,
        Command::Air {
            heading: 1.,
            height: 500.,
            agl: true,
            speed: 60.,
            vertical: 0.,
        },
    );
    l.sim.warp = 4;
    // Preserve 100 s of simulated flight under the new 5× low-altitude cap.
    for _ in 0..200 {
        frame(&mut l, &mut f, &ButtonInput::default(), Vec2::ZERO, 0.1)
    }
    let h = l.ship.altitude - terrain::height(2, l.ship.up);
    println!(
        "terrain following h={h:.3}m v={:.3}m/s",
        f.velocity.length()
    );
    assert!((h - 500.).abs() < 4. && (f.velocity.length() - 60.).abs() < 2.);
    command(&mut l, &mut f, Command::Hover);
    l.sim.warp = 4;
    for _ in 0..100 {
        frame(&mut l, &mut f, &ButtonInput::default(), Vec2::ZERO, 0.1)
    }
    assert!(f.velocity.length() < 0.1);
    let a = l.ship.altitude;
    command(&mut l, &mut f, Command::Power(false));
    for _ in 0..10 {
        frame(&mut l, &mut f, &ButtonInput::default(), Vec2::ZERO, 0.1)
    }
    assert!(a - l.ship.altitude > 4.);
}

#[test]
fn late_node_replans_one_local_burn_but_stops_an_obsolete_chain() {
    for count in [1, 2] {
        let (mut l, mut f) = circular();
        let n = Node {
            time: EPOCH - 20.,
            dv: DVec3::X * 50.,
        };
        command(&mut l, &mut f, Command::Nodes(vec![n; count], true));
        frame(&mut l, &mut f, &ButtonInput::default(), Vec2::ZERO, 0.1);
        if count == 1 {
            assert_eq!(l.sim.stage, Stage::Nodes);
            assert!((l.sim.nodes[0].time - n.time - 5544.855).abs() < 0.01);
        } else {
            assert_eq!(l.sim.mode, Mode::Guidance);
        }
    }
}

#[test]
fn inertial_save_restores_cockpit_before_first_tick() {
    let (log, _) = circular();
    let mut f = Flight::default();
    restore_readings(&log, &mut f);
    let expected = log.sim.state.surface_velocity(log.utc).length();
    assert!(expected > 7000.);
    assert!((f64::from(f.velocity.length()) - expected).abs() < 0.002);
}

#[test]
fn displayed_clock_rate_uses_complete_physics_ticks() {
    let (mut l, mut f) = circular();
    for i in [0, 1, 2, 0] {
        command(&mut l, &mut f, Command::Warp(i));
        let start = l.utc;
        let elapsed = l.elapsed;
        for _ in 0..120 {
            l.elapsed += 1. / 120.;
            frame(
                &mut l,
                &mut f,
                &ButtonInput::default(),
                Vec2::ZERO,
                1. / 120.,
            );
        }
        assert!((l.sim.actual - RATES[i]).abs() < 0.001);
        assert!((l.utc - start - RATES[i]).abs() < 0.001);
        assert!((l.elapsed - elapsed - RATES[i]).abs() < 0.001);
    }
}

#[test]
fn autopilot_ignores_stick_and_accelerates_only_on_request() {
    let (mut l, mut f) = circular();
    command(&mut l, &mut f, Command::Dock);
    let mut held = ButtonInput::default();
    for key in [KeyCode::KeyW, KeyCode::Space, KeyCode::Comma] {
        held.press(key);
    }
    frame(&mut l, &mut f, &held, Vec2::splat(250.), 0.05);
    assert_eq!(l.sim.mode, Mode::Autopilot);
    assert_eq!((l.sim.auto_warp, l.sim.warp), (false, 0));
    command(&mut l, &mut f, Command::AutoWarp);
    assert!(l.sim.auto_warp);
    command(&mut l, &mut f, Command::Warp(0));
    assert!(!l.sim.auto_warp);
    held.press(KeyCode::KeyX);
    frame(&mut l, &mut f, &held, Vec2::ZERO, 0.05);
    assert_ne!(l.sim.mode, Mode::Autopilot);
}

#[test]
fn wheels_arrest_unpowered_spin_and_keep_propellant() {
    let (mut l, mut f) = circular();
    command(&mut l, &mut f, Command::Power(false));
    let exotic_matter = l.sim.vehicle.exotic_matter;
    l.sim.vehicle.omega = DVec3::new(0.2, -0.3, 0.4);
    for _ in 0..240 {
        frame(
            &mut l,
            &mut f,
            &ButtonInput::default(),
            Vec2::ZERO,
            1. / 60.,
        );
    }
    assert!(l.sim.vehicle.omega.length() < 0.001);
    assert_eq!(l.sim.vehicle.exotic_matter, exotic_matter);
    assert_eq!(l.sim.vehicle.torque, DVec3::ZERO);
}

#[test]
fn coasting_transfer_turns_prograde() {
    let (mut l, _) = circular();
    l.sim.mode = Mode::Autopilot;
    l.sim.stage = Stage::Transfer;
    let dir = l.sim.state.v.normalize();
    for _ in 0..720 {
        let step = 1. / 60.;
        let turn = l.sim.attitude(l.ship, l.utc, step, DVec3::ZERO);
        l.sim.vehicle.advance(
            step,
            2,
            400000.,
            DVec3::Y,
            DVec3::X,
            DVec3::ZERO,
            1.,
            DVec3::ZERO,
            turn,
        );
    }
    assert!((l.sim.vehicle.attitude * DVec3::NEG_Z).dot(dir) > 0.999);
}

#[test]
fn warp_does_not_integrate_a_whole_orbit_of_residual_spin() {
    let (mut l, mut f) = circular();
    let initial = l.sim.vehicle.attitude;
    l.sim.vehicle.omega = DVec3::Y * 0.25;
    command(&mut l, &mut f, Command::Warp(8));
    frame(&mut l, &mut f, &ButtonInput::default(), Vec2::ZERO, 0.1);
    assert!(l.sim.vehicle.omega.length() < 1e-5);
    assert!(l.sim.vehicle.attitude.angle_between(initial) < 0.35);
}

// Run with --ignored --nocapture for a 60 Hz benchmark, without rendering.
fn ascent_profile(id: usize) {
    for mode in EngineMode::ALL {
        let (mut l, mut f) = start(id);
        let t = l.utc;
        let exotic_matter = l.sim.vehicle.exotic_matter;
        command(&mut l, &mut f, Command::Engine(mode));
        command(
            &mut l,
            &mut f,
            Command::Orbit {
                height: 400000.,
                inclination: 0.9,
                ecc: 0.,
            },
        );
        let (mut q, mut heat, mut load, mut mark) = (0f64, 0f64, 0f64, 0.);
        for _ in 0..26000 {
            frame(&mut l, &mut f, &ButtonInput::default(), Vec2::ZERO, 0.1);
            let v = &l.sim.vehicle;
            q = q.max(v.pressure);
            heat = heat.max(v.heat);
            load = load.max(v.load);
            if mark == 0. && l.ship.altitude >= 100000. {
                mark = l.utc - t;
            }
            assert_eq!(l.sim.warp, 0);
            if l.ground() || l.sim.stage == Stage::Idle {
                break;
            }
        }
        let e = l.sim.state.elements();
        println!(
            "ASCENT {id} {mode:?} 100km={mark:.1}s orbit={:.1}s exotic_matter={:.0}% q={:.1}kPa heat={heat:.3} load={load:.2}g h={:.0} ecc={:.6} {}",
            l.utc - t,
            exotic_matter - l.sim.vehicle.exotic_matter,
            q / 1000.,
            l.ship.altitude,
            e.ecc,
            l.sim.status
        );
        assert!(
            l.sim.stage == Stage::Idle
                && !l.ground()
                && e.ecc < 0.001
                && (l.ship.altitude - 400000.).abs() < 10.
                && exotic_matter == l.sim.vehicle.exotic_matter
                && l.sim.vehicle.integrity > 0.999
        );
    }
}
#[test]
#[ignore = "1x flight benchmark"]
fn profile_striker() {
    ascent_profile(0)
}
#[test]
#[ignore = "1x flight benchmark"]
fn profile_dispatcher() {
    ascent_profile(1)
}
#[test]
#[ignore = "1x flight benchmark"]
fn profile_insurgent() {
    ascent_profile(2)
}
#[test]
#[ignore = "1x flight benchmark"]
fn profile_prospector() {
    ascent_profile(3)
}

// Replay guidance through a pristine copy of the physical plant. In particular,
// a controller writing an impulse, extra lift or propellant would diverge.
#[test]
fn autopilot_replays_as_actuator_commands() {
    let dt = 1. / 60.;
    for mode in EngineMode::ALL {
        let (mut l, mut f) = circular();
        command(&mut l, &mut f, Command::Engine(mode));
        command(
            &mut l,
            &mut f,
            Command::Orbit {
                height: 600000.,
                inclination: 0.9,
                ecc: 0.,
            },
        );
        for _ in 0..120 {
            let (t, p) = (l.utc, l.ship);
            let b = p.body;
            let mut controller = l.sim.clone();
            let mut body = controller.state;
            let mut plant = controller.vehicle;
            let request = controller.guide(p, t, dt) - controller.drag.clamp_length_max(5.);
            let turn = controller.attitude(p, t, dt, request);
            let east = nav::body_to_inertial(b, t) * nav::east(p.up);
            let sun = nav::solar_position(b, t);
            let distance = (sun + body.r).length().max(nav::star_radius(b));
            let flux = nav::irradiance(b, t) * (sun.length() / distance).powi(2);
            let a = plant.advance(
                dt,
                b,
                p.altitude,
                body.r.normalize(),
                east,
                body.surface_velocity(t),
                flux,
                request,
                turn,
            );
            body.step(t, dt, a);
            frame(
                &mut l,
                &mut f,
                &ButtonInput::default(),
                Vec2::ZERO,
                dt as f32,
            );
            assert_eq!(l.sim.mode, Mode::Autopilot);
            assert_eq!(body.r, l.sim.state.r);
            assert_eq!(body.v, l.sim.state.v);
            let actual = l.sim.vehicle;
            assert_eq!(plant.attitude, actual.attitude);
            assert_eq!(plant.omega, actual.omega);
            assert_eq!(plant.exotic_matter, actual.exotic_matter);
            assert_eq!(plant.heat, actual.heat);
        }
        assert!(l.sim.vehicle.thrust > 0.);
        l.sim.vehicle.exotic_matter = 0.;
        frame(
            &mut l,
            &mut f,
            &ButtonInput::default(),
            Vec2::ZERO,
            dt as f32,
        );
        assert_eq!(l.sim.mode, Mode::Autopilot);
        assert!(l.sim.vehicle.thrust > 0.);
        assert_eq!(l.sim.vehicle.exotic_matter, 0.);
    }
}

#[test]
#[ignore]
fn profile_roundtrips() {
    for id in 0..4 {
        for mode in [EngineMode::Economy, EngineMode::Boost] {
            let (mut l, mut f) = start(id);
            let p = l.ship;
            command(&mut l, &mut f, Command::Engine(mode));
            orbit(&mut l, &mut f);
            run(&mut l, &mut f, site(p, true));
            let miss = l.ship.up.distance(p.up) * p.radius();
            println!(
                "LAND {id} {mode:?} miss={miss:.2}m integrity={}",
                l.sim.vehicle.integrity
            );
            assert!(l.ground() && miss < 600.);
            assert_eq!(l.sim.vehicle.mode, mode);
        }
    }
}

#[test]
fn first_burn_at_zero_reserve_and_active_queue_are_isolated() {
    let (mut l, mut f) = circular();
    let small = Node {
        time: EPOCH + 30.,
        dv: DVec3::X * 42.,
    };
    let huge = Node {
        time: EPOCH + 1000.,
        dv: DVec3::Y * 20000.,
    };
    command(&mut l, &mut f, Command::Nodes(vec![huge, small], false));
    l.sim.vehicle.exotic_matter = 0.;
    command(&mut l, &mut f, Command::Execute(false));
    assert_eq!(l.sim.stage, Stage::Nodes);
    command(&mut l, &mut f, Command::Nodes(vec![], false));
    assert_eq!(l.sim.nodes.len(), 2);
    assert_eq!(l.sim.nodes[0].time, small.time);
    l.sim.warp = 4;
    // The last 40 s before ignition run at 1×.
    for _ in 0..400 {
        frame(&mut l, &mut f, &ButtonInput::default(), Vec2::ZERO, 0.1);
        if l.sim.stage == Stage::Idle {
            break;
        }
    }
    assert_eq!(l.sim.stage, Stage::Idle);
    assert_eq!(l.sim.nodes.len(), 1);
    assert_eq!(l.sim.nodes[0].dv, huge.dv);
}

#[test]
fn empty_tank_rescue_returns_to_a_real_serviceable_port() {
    let (mut l, mut f) = circular();
    l.ship = Position::anchor(4);
    l.sim.state = orbital::surface(l.ship, l.utc);
    command(&mut l, &mut f, Command::Rescue);
    assert_eq!(l.ship.body, 4);
    l.sim.vehicle.exotic_matter = 0.;
    l.sim.nodes.push(Node {
        time: l.utc + 60.,
        dv: DVec3::X,
    });
    l.sim.warp = 8;
    command(&mut l, &mut f, Command::Rescue);
    assert_eq!(l.ship.body, 2);
    assert_eq!(l.sim.stage, Stage::Docked);
    assert!(l.sim.nodes.is_empty() && l.sim.warp == 0 && l.valid());
    frame(&mut l, &mut f, &ButtonInput::default(), Vec2::ZERO, 0.1);
    assert_eq!(l.sim.vehicle.exotic_matter, 0.);
    assert!((l.sim.state.r.distance(station(2, l.utc).r) - STANDOFF).abs() < 1e-5);
    assert!(super::super::dock::enter(&l, &mut f));
}
#[test]
fn manual_and_wait_warp_obey_height_and_entry_risk() {
    let (mut l, mut f) = circular();
    assert_eq!(warp_limit(&l, &f), 6);
    command(&mut l, &mut f, Command::Warp(9));
    assert_eq!(l.sim.warp, 9);
    let t = l.utc;
    frame(&mut l, &mut f, &ButtonInput::default(), Vec2::ZERO, 0.1);
    assert!((l.utc - t - 100.).abs() < 1e-4);
    l.sim.state.v = -l.sim.state.r.normalize() * 8000.;
    assert!(warp_limit(&l, &f) <= 2);
    l.ship.altitude = super::super::terrain::height(2, l.ship.up) + 80.;
    l.sim.state = orbital::surface(l.ship, l.utc);
    let start = l.utc;
    command(&mut l, &mut f, Command::Until(start + 300.));
    frame(&mut l, &mut f, &ButtonInput::default(), Vec2::ZERO, 0.1);
    assert!((l.utc - start - 0.1).abs() < 1e-5);
    l.mode = nav::Mode::Landed;
    assert_eq!(warp_limit(&l, &f), 9);
}

#[test]
fn node_turns_before_ignition_without_spending_delta_v() {
    let (mut l, mut f) = circular();
    let node = Node {
        time: EPOCH + 21.,
        dv: DVec3::Y * 12.,
    };
    command(&mut l, &mut f, Command::Nodes(vec![node], true));
    for _ in 0..150 {
        frame(&mut l, &mut f, &ButtonInput::default(), Vec2::ZERO, 0.1);
    }
    let s = &l.sim;
    assert!(s.aligning_node(l.utc) && s.ignition_in(&node, l.utc) > 0.);
    assert!(s.remaining.is_none() && s.vehicle.burn == 0.);
    let forward = s.vehicle.attitude * DVec3::NEG_Z;
    assert!(forward.dot(node.inertial(s.state).normalize()) > 0.99);
}

#[test]
fn handoff_releases_cruise_and_hold_without_changing_velocity() {
    let (mut l, mut f) = circular();
    command(&mut l, &mut f, Command::Mode(Mode::Assist));
    let old = l.sim.state;
    f.avionics.hold = Some(l.ship.altitude);
    f.avionics.level = true;
    f.cruise = 0.7;
    command(&mut l, &mut f, Command::Mode(Mode::Manual));
    command(&mut l, &mut f, Command::Mode(Mode::Assist));
    assert!(f.avionics.hold.is_none() && !f.avionics.level && f.cruise == 0.);
    assert_eq!(old.v, l.sim.state.v);
    assert_eq!(old.r, l.sim.state.r);
}

#[test]
fn optional_pacing_flies_to_mars_and_returns_to_realtime() {
    let (mut l, mut f) = start(0);
    command(&mut l, &mut f, Command::AutoWarp);
    assert!(f.auto_pace && !l.sim.auto_warp);
    command(&mut l, &mut f, site(Position::anchor(4), false));
    assert!(l.sim.auto_warp);
    let mut peak = 0_f64;
    for _ in 0..6000 {
        frame(&mut l, &mut f, &ButtonInput::default(), Vec2::ZERO, 0.1);
        peak = peak.max(l.sim.actual);
        if l.sim.stage == Stage::Idle {
            break;
        }
    }
    println!("peak {peak}x, {} {}", l.utc - EPOCH, l.sim.status);
    assert!(peak > 10000.);
    assert_eq!(l.ship.body, 4);
    assert_eq!(l.sim.stage, Stage::Idle);
    assert_eq!(l.sim.warp, 0);
    assert!(l.sim.state.elements().ecc < 0.001);
    command(&mut l, &mut f, Command::Warp(0));
    assert!(!f.auto_pace);
}

#[test]
fn node_throttle_changes_burn_lead_and_real_acceleration() {
    let (mut l, mut f) = circular();
    let full = l.sim.node_accel();
    command(&mut l, &mut f, Command::NodePower(25));
    let node = Node {
        time: l.utc + 100.,
        dv: DVec3::X * full * 4.,
    };
    assert!((l.sim.ignition_in(&node, l.utc) - 92.).abs() < 1e-6);
    command(&mut l, &mut f, Command::Nodes(vec![node], true));
    command(&mut l, &mut f, Command::NodePower(100));
    assert_eq!(l.sim.node_power, 25);
    assert_eq!(warp_limit(&l, &f), 9);
    l.utc += 80.;
    assert_eq!(warp_limit(&l, &f), 3);
    l.utc += 12.1;
    assert_eq!(warp_limit(&l, &f), 0);
    let request = l.sim.guide(l.ship, l.utc, 0.1);
    assert!((request.length() - full * 0.25).abs() < 1e-6);
}

#[test]
fn pilot_atmosphere_departure() {
    for mode in EngineMode::ALL {
        let (mut l, mut f) = start(0);
        command(&mut l, &mut f, Command::Engine(mode));
        command(&mut l, &mut f, Command::Hover);
        for _ in 0..1800 {
            frame(
                &mut l,
                &mut f,
                &ButtonInput::default(),
                Vec2::ZERO,
                1. / 60.,
            );
            if l.ship.altitude - terrain::height(2, l.ship.up) > 70. {
                break;
            }
        }
        command(&mut l, &mut f, Command::Mode(Mode::Assist));
        let mut keys = ButtonInput::default();
        keys.press(KeyCode::Space);
        keys.press(KeyCode::ShiftLeft);
        let start = l.utc;
        let mut peak = 0_f64;
        for _ in 0..9000 {
            frame(&mut l, &mut f, &keys, Vec2::ZERO, 1. / 60.);
            peak = peak.max(l.sim.vehicle.heat);
            if l.ship.altitude >= 100000. || l.ground() {
                break;
            }
        }
        println!(
            "PILOT {mode:?} h={} time={} heat={peak} integrity={} v={}",
            l.ship.altitude,
            l.utc - start,
            l.sim.vehicle.integrity,
            l.sim.state.v.length()
        );
        assert!(l.ship.altitude >= 100000. && l.sim.vehicle.integrity > 0.999 && peak < 1.);
    }
}

#[test]
fn direct_mars_route_recovers_after_handoff() {
    // Synthetic inbound and outbound states based on observed Mars approach speeds.
    for (height, speed) in [
        (17836000., 13286.),
        (689000., 2195.),
        (671000., 20000.),
        (671000., -20000.),
    ] {
        let (mut l, mut f) = circular();
        command(&mut l, &mut f, site(Position::anchor(4), false));
        command(&mut l, &mut f, Command::Mode(Mode::Manual));
        assert!(l.sim.can_resume_route());
        l.ship = Position::anchor(4);
        l.ship.altitude = height;
        l.sim.state = orbital::surface(l.ship, l.utc);
        l.sim.state.v = -l.sim.state.r.normalize() * speed;
        let before = l.sim.state;
        command(&mut l, &mut f, Command::Resume);
        assert_eq!(l.sim.state.v, before.v);
        assert_eq!(l.sim.state.r, before.r);
        assert_eq!(l.sim.stage, Stage::Orbit);
        command(&mut l, &mut f, Command::AutoWarp);
        let mut min = height;
        for _ in 0..6000 {
            frame(
                &mut l,
                &mut f,
                &ButtonInput::default(),
                Vec2::ZERO,
                1. / 60.,
            );
            min = min.min(l.ship.altitude);
            if l.sim.stage == Stage::Idle || l.ground() {
                break;
            }
        }
        println!(
            "CAPTURE speed={speed} h={height} min={min} final={} {} ecc={}",
            l.ship.altitude,
            l.sim.status,
            l.sim.state.elements().ecc
        );
        assert_eq!(l.ship.body, 4);
        assert!(
            min > 10000.
                && l.sim.stage == Stage::Idle
                && !l.ground()
                && l.sim.state.elements().ecc < 0.001
                && !l.sim.can_resume_route()
        );
    }
}

#[test]
fn route_does_not_replace_explicit_hover_or_survive_cancel() {
    let (mut l, mut f) = circular();
    command(
        &mut l,
        &mut f,
        Command::Go {
            body: 2,
            lat: 3.,
            lon: 11.,
            hover: true,
            land: false,
        },
    );
    assert_eq!(l.sim.stage, Stage::Approach);
    command(&mut l, &mut f, Command::Mode(Mode::Manual));
    command(&mut l, &mut f, Command::Resume);
    assert_eq!(l.sim.stage, Stage::Approach);
    assert!(l.sim.site.unwrap().distance(nav::normal(3., 11.)) < 1e-8);
    command(&mut l, &mut f, Command::Mode(Mode::Manual));
    command(&mut l, &mut f, Command::Cancel);
    assert!(!l.sim.can_resume_route());
}

#[test]
fn assisted_earth_return() {
    for mode in [EngineMode::Standard, EngineMode::Boost] {
        let (mut l, mut f) = start(0);
        l.mode = nav::Mode::Flight;
        l.ship.altitude = 100000.;
        l.sim.ready = false;
        initialize(&mut l, &mut f);
        command(&mut l, &mut f, Command::Engine(mode));
        command(&mut l, &mut f, Command::Mode(Mode::Assist));
        let mut keys = ButtonInput::default();
        keys.press(KeyCode::ControlLeft);
        keys.press(KeyCode::ShiftLeft);
        let mut peak = 0_f64;
        let mut vmax = 0_f64;
        for _ in 0..6000 {
            frame(&mut l, &mut f, &keys, Vec2::ZERO, 1. / 60.);
            peak = peak.max(l.sim.vehicle.heat);
            vmax = vmax.max(l.sim.state.surface_velocity(l.utc).length());
            if l.ship.altitude - terrain::height(2, l.ship.up) < 80. || l.ground() {
                break;
            }
        }
        let clearance = l.ship.altitude - terrain::height(2, l.ship.up);
        println!(
            "RETURN {mode:?} clearance={clearance} t={} heat={peak} health={} speed={} vmax={vmax}",
            l.utc - EPOCH,
            l.sim.vehicle.integrity,
            l.sim.state.surface_velocity(l.utc).length()
        );
        assert!(
            (0.0..80.).contains(&clearance)
                && l.sim.state.surface_velocity(l.utc).length() < 25.
                && !l.ground()
                && l.sim.vehicle.integrity > 0.999
                && peak < 1.
        );
    }
}

#[test]
fn handoff_rechecks_power_and_disallows_stale_local_orders() {
    let (mut l, mut f) = circular();
    command(&mut l, &mut f, Command::Dock);
    command(&mut l, &mut f, Command::Mode(Mode::Manual));
    l.sim.vehicle.tripped = true;
    command(&mut l, &mut f, Command::Resume);
    assert!(l.sim.can_resume_route());
    l.sim.vehicle.tripped = false;
    l.ship = Position::anchor(4);
    l.sim.state = orbital::surface(l.ship, l.utc);
    command(&mut l, &mut f, Command::Resume);
    assert_eq!(l.sim.stage, Stage::Idle);
    assert!(f.notice.contains("引力中心"));
}

#[test]
fn head_on_obstruction_deflects_without_changing_state() {
    let (mut l, mut f) = circular();
    l.ship.altitude = 9_000_000.;
    l.sim.state = orbital::surface(l.ship, l.utc);
    let u = l.sim.state.r.normalize();
    l.sim.state.v = -u * 20000.;
    command(&mut l, &mut f, site(Position::anchor(4), false));
    let state = l.sim.state;
    let request = l.sim.guide(l.ship, l.utc, 0.1);
    assert!(request.is_finite() && request.reject_from_normalized(u).length() > 1.);
    assert!(l.sim.terrain_alert.is_some());
    assert_eq!(l.sim.state.v, state.v);
    assert_eq!(l.sim.state.r, state.r);
}

#[test]
fn failed_drive_under_height_hold_is_ballistic() {
    let (mut l, mut f) = circular();
    command(&mut l, &mut f, Command::Mode(Mode::Assist));
    l.sim.vehicle.powered = false;
    f.avionics.hold = Some(l.ship.altitude + 500.);
    frame(&mut l, &mut f, &ButtonInput::default(), Vec2::ZERO, 0.1);
    assert_eq!(l.sim.vehicle.thrust, 0.);
    assert!(l.valid());
}

#[test]
#[ignore = "extended interplanetary handoff benchmark"]
fn deep_space_handoff_matrix() {
    let (mut first, mut pilot) = start(0);
    command(&mut first, &mut pilot, Command::AutoWarp);
    command(&mut first, &mut pilot, site(Position::anchor(4), false));
    let step = |l: &mut Journal, f: &mut Flight| {
        frame(l, f, &ButtonInput::default(), Vec2::ZERO, 1. / 60.)
    };
    for _ in 0..3000 {
        step(&mut first, &mut pilot);
        if first.sim.state.r.length() > 1e10 {
            break;
        }
    }
    assert_eq!(first.sim.stage, Stage::Transfer);
    for label in ["manual", "lateral", "reverse", "offset"] {
        let mut l = first.clone();
        let mut f = Flight {
            auto_pace: true,
            ..Default::default()
        };
        command(&mut l, &mut f, Command::Mode(Mode::Manual));
        let rel = l.sim.state.relative(4, l.utc);
        let u = rel.r.normalize();
        let side = u.cross(DVec3::Y).normalize();
        match label {
            "lateral" => l.sim.state.v += side * 50000.,
            "reverse" => l.sim.state.v += u * 20000. - rel.v,
            "offset" => l.sim.state.r += side * 1e9,
            _ => {}
        }
        for _ in 0..60 {
            step(&mut l, &mut f);
        }
        command(&mut l, &mut f, Command::Resume);
        for _ in 0..6000 {
            step(&mut l, &mut f);
            if l.sim.stage == Stage::Idle {
                break;
            }
        }
        println!(
            "HANDOFF {label} body={} altitude={} ecc={} {}",
            l.ship.body,
            l.ship.altitude,
            l.sim.state.elements().ecc,
            l.sim.status
        );
        assert!(
            l.ship.body == 4 && l.sim.stage == Stage::Idle && l.sim.state.elements().ecc < 0.001
        );
    }
}

#[test]
fn sustained_assisted_turn_crosses_heading_wrap_without_reversing() {
    for (sign, fps) in [(1., 30), (-1., 60), (1., 120)] {
        let (mut l, mut f) = start(0);
        l.mode = nav::Mode::Flight;
        l.ship.altitude = 12000.;
        l.ship.yaw = -sign * 3.12;
        l.ship.pitch = 0.;
        l.sim.ready = false;
        initialize(&mut l, &mut f);
        command(&mut l, &mut f, Command::Mode(Mode::Assist));
        let mut total = 0.;
        for _ in 0..fps * 13 {
            let before = l.ship.yaw;
            frame(
                &mut l,
                &mut f,
                &ButtonInput::default(),
                Vec2::new(sign * 500., 0.),
                1. / fps as f32,
            );
            let d = before - l.ship.yaw;
            let step = d.sin().atan2(d.cos()) * sign;
            assert!(step >= -0.00001, "fps={fps} step={step} total={total}");
            total += step;
        }
        assert!(total > std::f32::consts::TAU, "fps={fps} total={total}");
    }
}
