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
                "{} t={:.1} {:?} {} h={:.1} v={:.2} vr={:.1} fuel={:.2} heat={:.2} to={:.1} {}",
                s.vehicle.variant,
                l.utc - start,
                s.stage,
                p.body,
                p.altitude,
                s.state.v.length(),
                f.velocity.y,
                s.vehicle.fuel,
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
    let (mut l, mut f) = circular();
    let start = station(2, l.utc);
    assert!(start.r.distance(l.sim.state.r) > 1_000_000.);
    let fuel = l.sim.vehicle.fuel;
    command(&mut l, &mut f, Command::Dock);
    assert_eq!(l.sim.dock.unwrap().r, start.r);
    command(&mut l, &mut f, Command::Warp(9));
    let mut recorded = false;
    for _ in 0..1000 {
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
    assert!(recorded && l.sim.vehicle.fuel < fuel);
    assert_eq!(l.sim.stage, Stage::Docked);
    assert!(l.valid());
    snap(&l, "docked");
    let saved = serde_json::to_vec(&l).unwrap();
    l = serde_json::from_slice(&saved).unwrap();
    command(&mut l, &mut f, Command::Mode(Mode::Manual));
    assert_eq!(l.sim.stage, Stage::Docked);
    command(&mut l, &mut f, Command::Warp(6));
    let locked = l.sim.vehicle.fuel;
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
    assert!((l.sim.vehicle.fuel - locked).abs() < 1e-5);
    command(&mut l, &mut f, Command::Undock);
    assert_eq!(l.sim.stage, Stage::Rendezvous);
    assert!(l.sim.separating);
    command(&mut l, &mut f, Command::Warp(5));
    for _ in 0..100 {
        frame(&mut l, &mut f, &ButtonInput::default(), Vec2::ZERO, 0.1);
        if l.sim.stage == Stage::Idle {
            break;
        }
    }
    assert_eq!(l.sim.stage, Stage::Idle);
    let clearance = l.sim.state.r.distance(station(2, l.utc).r);
    assert!((clearance - 500.).abs() < 0.5, "{clearance}");
    assert!(l.sim.vehicle.fuel < locked);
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
    for _ in 0..20 {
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
    for _ in 0..10 {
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
