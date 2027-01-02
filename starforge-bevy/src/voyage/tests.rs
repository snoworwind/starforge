//! Run the actual input systems on a fixed clock. The preview passport has no
//! backing file, so the test cannot touch an installed game or user profile.
use super::*;
use KeyCode::*;

pub(super) fn input(app: &mut App, key: Option<KeyCode>, frames: usize) {
    for i in 0..frames {
        let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
        if i == 0 {
            keys.reset_all();
            if let Some(key) = key {
                keys.press(key);
            }
        } else {
            keys.clear();
        }
        app.update();
    }
}
pub(super) fn log(app: &App) -> &Journal {
    &app.world().resource::<Passport>().log
}
pub(super) fn simulation() -> App {
    let mut app = App::new();
    let mut time = Time::<()>::default();
    time.advance_by(std::time::Duration::from_millis(100));
    let sfx = crate::audio::Sfx::build(&mut Assets::default(), 1.);
    app.init_resource::<ButtonInput<KeyCode>>()
        .init_resource::<AccumulatedMouseMotion>()
        .init_resource::<NextState<GameState>>()
        .insert_resource(time)
        .insert_resource(Passport::preview("earth", false))
        .insert_resource(Flight {
            target: 2,
            ..default()
        })
        .insert_resource(sfx)
        .add_systems(Update, fly);
    app.world_mut().spawn((
        Window {
            focused: true,
            ..default()
        },
        CursorOptions::default(),
    ));
    app
}

fn point_jump(log: &mut Journal, f: &Flight) {
    let v = jump::solve(log, f).direction;
    log.ship.pitch = v.y.clamp(-1., 1.).asin().clamp(-1.54, 1.52);
    log.ship.yaw = (-v.x).atan2(-v.z);
    log.sim = default();
}
fn await_landing(app: &mut App) {
    for _ in 0..3500 {
        if log(app).ground() {
            return;
        }
        input(app, None, 1);
        if log(app).sim.mode == dynamics::Mode::Autopilot {
            app.world_mut().resource_mut::<Passport>().log.sim.warp = 8;
        }
    }
    panic!(
        "approach failed {:?} {} {:?}",
        log(app).ship,
        log(app).sim.status,
        log(app).sim.stage
    );
}
fn final_approach(app: &mut App) {
    let l = &mut app.world_mut().resource_mut::<Passport>().log;
    l.ship.pitch = 0.;
    l.ship.altitude =
        terrain::height(l.ship.body, l.ship.up) + ships::GROUND_CLEARANCE as f64 + 0.05;
    l.sim = default();
    let c = dynamics::site(l.ship, true);
    app.world_mut().resource_mut::<Flight>().command = Some(c);
}

fn align_jump(app: &mut App) {
    app.world_mut().resource_scope(|world, f: Mut<Flight>| {
        point_jump(&mut world.resource_mut::<Passport>().log, &f);
    });
}

#[test]
fn plotting_a_target_never_engages_drive_and_guidance_can_be_cleared() {
    let mut app = simulation();
    app.world_mut().resource_mut::<Flight>().target = 4;
    align_jump(&mut app);
    input(&mut app, Some(KeyJ), 1);
    assert!(app.world().resource::<Flight>().guidance);
    assert!(app.world().resource::<Flight>().course.is_none());
    input(&mut app, Some(KeyG), 1);
    assert!(!app.world().resource::<Flight>().guidance);
    input(&mut app, Some(KeyM), 1);
    input(&mut app, Some(Tab), 1);
    input(&mut app, Some(KeyG), 1);
    assert!(!app.world().resource::<Flight>().guidance);
    input(&mut app, Some(Tab), 1);
    input(&mut app, Some(Escape), 1);
    assert!(app.world().resource::<Flight>().guidance);
    assert!(app.world().resource::<Flight>().course.is_none());
}
#[test]
fn jump_requires_hull_alignment_and_initial_charge_can_be_aborted() {
    let mut app = simulation();
    input(&mut app, Some(Digit5), 1);
    align_jump(&mut app);
    let p = &mut app.world_mut().resource_mut::<Passport>().log.ship;
    p.yaw += std::f32::consts::PI;
    p.pitch = -p.pitch;
    input(&mut app, Some(KeyJ), 1);
    let f = app.world().resource::<Flight>();
    assert!(f.guidance && f.course.is_none());
    align_jump(&mut app);
    let from = log(&app).ship.world();
    input(&mut app, Some(KeyJ), 1);
    assert!(app.world().resource::<Flight>().course.is_some());
    input(&mut app, Some(KeyX), 1);
    assert!(app.world().resource::<Flight>().course.is_none());
    assert_eq!(from, log(&app).ship.world());
    assert_eq!(log(&app).visits, 1 << 2);
}

#[test]
fn expedition_chart_approach_eva_sample_reboard_and_return() {
    let mut app = simulation();
    input(&mut app, Some(KeyM), 1);
    assert!(app.world().resource::<Flight>().panel == Panel::Chart);
    input(&mut app, Some(Digit5), 1);
    input(&mut app, Some(KeyJ), 1);
    assert!(app.world().resource::<Flight>().course.is_none());
    assert!(app.world().resource::<Flight>().guidance);
    align_jump(&mut app);
    input(&mut app, Some(KeyJ), 1);
    input(&mut app, None, 85);
    assert_eq!(log(&app).ship.body, 4);
    assert_eq!(log(&app).visits, 0b10100);
    assert!(log(&app).kilometres > 54_000_000.);
    input(&mut app, Some(KeyR), 18);
    assert_eq!(log(&app).orbital, 16);
    input(&mut app, Some(KeyL), 1);
    await_landing(&mut app);
    assert_eq!(log(&app).mode, Mode::Landed);
    let site = log(&app).ship;
    assert!(
        (site.altitude - terrain::height(4, site.up) - ships::GROUND_CLEARANCE as f64).abs() < 1e-7
    );
    input(&mut app, Some(KeyL), 8);
    input(&mut app, Some(KeyE), 1);
    assert_eq!(log(&app).mode, Mode::Landed);
    assert_eq!(log(&app).ship.world(), site.world());
    input(&mut app, None, 1);
    input(&mut app, Some(KeyE), 30);
    assert!(boarding::inside(log(&app)));
    assert!(log(&app).valid());
    input(&mut app, Some(KeyR), 20);
    assert_eq!(
        log(&app).samples,
        0,
        "can't sample the planet from the bridge"
    );
    for (key, ticks) in [(KeyW, 32), (KeyE, 45), (KeyA, 65), (KeyE, 45), (KeyA, 26)] {
        input(&mut app, Some(key), ticks);
        assert!(log(&app).valid(), "unstable deck after {key:?}");
    }
    assert!(!boarding::inside(log(&app)));
    input(&mut app, Some(KeyR), 20);
    assert_eq!(log(&app).samples, 16);
    for (key, ticks) in [
        (KeyD, 26),
        (KeyE, 45),
        (KeyD, 65),
        (KeyE, 45),
        (KeyS, 38),
        (KeyE, 35),
    ] {
        input(&mut app, Some(key), ticks);
        assert!(log(&app).valid(), "unstable deck after {key:?}");
    }
    assert_eq!(log(&app).mode, Mode::Landed);
    assert_eq!(log(&app).ship.world(), site.world());
    input(&mut app, Some(Space), 1);
    input(&mut app, None, 10);
    assert_eq!(log(&app).mode, Mode::Landed);
    input(&mut app, Some(Space), 8);
    input(&mut app, None, 290);

    assert_eq!(log(&app).mode, Mode::Flight);
    assert!((log(&app).ship.altitude - site.altitude - 80.).abs() < 0.35);
    // A movement key cannot override the automatic takeoff hover.
    input(&mut app, Some(Space), 3);
    assert_eq!(log(&app).sim.mode, dynamics::Mode::Autopilot);
    input(&mut app, Some(F7), 1);
    assert_eq!(log(&app).sim.mode, dynamics::Mode::Manual);
    input(&mut app, Some(Space), 180);
    input(&mut app, Some(KeyX), 80);
    assert!(log(&app).ship.altitude - site.altitude > 1000.);
    input(&mut app, Some(KeyI), 1);
    assert!(app.world().resource::<Flight>().gate.is_some());
    input(&mut app, Some(KeyW), 83);
    assert!(matches!(
        *app.world().resource::<NextState<GameState>>(),
        NextState::Pending(GameState::Menu)
    ));
    assert!(app.world().get_resource::<crate::world::World>().is_none());
    assert!(
        app.world()
            .get_resource::<crate::space::ShipState>()
            .is_none()
    );
}
#[test]
fn no_landing_on_cloud_tops_and_no_unintended_movement_in_menus() {
    let mut app = simulation();
    for body in 5..9 {
        app.world_mut().resource_mut::<Passport>().log = Journal::new(body);
        input(&mut app, Some(KeyL), 1);
        assert!(app.world().resource::<Flight>().course.is_none());
        assert_eq!(log(&app).mode, Mode::Flight);
        input(&mut app, Some(Escape), 1);
        let p = log(&app).ship.world();
        input(&mut app, Some(KeyW), 20);
        assert_eq!(log(&app).ship.world(), p);
        input(&mut app, Some(Escape), 1);
    }
}
#[test]
fn travel_to_all_nine_bodies_and_checkpoint_only_stable_positions() {
    let mut log = Journal::new(2);
    let mut f = Flight::default();
    for id in 0..9 {
        f.target = id;
        f.guidance = true;
        log.ship.altitude = log
            .ship
            .altitude
            .max(terrain::height(log.ship.body, log.ship.up) + 15000.);
        point_jump(&mut log, &f);
        assert!(begin_trip(&mut f, &log), "body {id}: {}", f.notice);
        for t in 0..=100 {
            trajectory(f.course.unwrap(), &mut log, t as f64 / 100.);
            assert!(log.ship.world().is_finite());
        }
        assert!(log.valid());
        assert_eq!(log.ship.body, id);
        log.record();
        if id < 5 {
            assert!(!terrain::is_water(log.ship));
            land(&mut log);
            disembark(&mut log);
            assert!(log.valid());
            assert!(log.walker.unwrap().world().distance(airlock(log.ship)) < 15.);
            log.record();
            log.mode = Mode::Flight;
            log.walker = None;
        }
    }
    assert_eq!((log.visits, log.orbital, log.samples), (511, 511, 31));
}

// The game resolves its save root from a process environment variable.
// Use a child process to avoid sharing that override with any other test.
fn isolated_saves(name: &str) -> bool {
    const CHILD: &str = "STARFORGE_SOL_CHECKPOINT_TEST";
    if std::env::var_os(CHILD).is_some() {
        return true;
    }
    let folder = std::env::temp_dir().join(format!(
        "starforge-{}-{}",
        name.replace("::", "-"),
        std::process::id()
    ));
    std::fs::create_dir(&folder).unwrap();
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", &format!("voyage::tests::{name}"), "--nocapture"])
        .env(CHILD, "1")
        .env("STARFORGE_SAVES_DIR", &folder)
        .status()
        .unwrap();
    let wrote = folder.join("voyage").is_dir();
    std::fs::remove_dir_all(folder).unwrap();
    assert!(status.success() && wrote);
    false
}

#[test]
fn start_in_sol_resume_and_return_to_pixel_space() {
    if !isolated_saves("start_in_sol_resume_and_return_to_pixel_space") {
        return;
    }
    use crate::{data, flow::WorldRequest, save, space};
    let slot = "返航 03";
    let pilot = "飞行员";
    let req = WorldRequest {
        world_name: slot.into(),
        char_name: pilot.into(),
        load: false,
        seed: 771,
        biome: data::BIOMES[0].key.into(),
        difficulty: data::Difficulty::Normal,
        appearance: save::Appearance::random(771),
    };
    let mut menu = App::new();
    start(&mut menu.world_mut().commands(), &req, 1).unwrap();
    menu.world_mut().flush();
    assert!(matches!(
        *menu.world().resource::<NextState<GameState>>(),
        NextState::Pending(GameState::Voyage)
    ));
    assert!(!menu.world().contains_resource::<WorldRequest>());
    assert!(has_record(slot));
    let mut pass = menu.world_mut().remove_resource::<Passport>().unwrap();
    assert_eq!(pass.home.as_deref(), Some(slot));
    assert_eq!(pass.variant, 1);
    assert_eq!(pass.log.ship.body, 2);
    let snapshot = save::load_world(slot).unwrap();
    let (id, player) = snapshot.character.unwrap();
    assert_eq!(id, pilot);
    assert_eq!(player.appearance, req.appearance);
    assert_eq!(player.player_ship.model, "ship_dispatcher");
    assert_eq!(snapshot.state, "space");
    let ship = snapshot.ship_state.unwrap();
    assert!(!ship.gear_down && ship.engine_on == Some(true));
    let home = space::SpaceGame::new(data::home_galaxy());
    let p = home.planet();
    assert!(
        DVec3::from(ship.pos).distance(Vec3::from(p.pos).as_dvec3())
            > f64::from(p.radius + space::handoff_dist(p))
    );
    let read = || {
        [save::world_path(slot), save::char_path(pilot)].map(|path| std::fs::read(path).unwrap())
    };
    let before = read();
    pass.log.elapsed = 29.;
    assert!(pass.checkpoint());
    assert!(start(&mut menu.world_mut().commands(), &req, 1).is_err());
    assert!(resume(&mut menu.world_mut().commands(), slot));
    menu.world_mut().flush();
    let mut sim = simulation();
    sim.insert_resource(menu.world_mut().remove_resource::<Passport>().unwrap());
    assert_eq!(log(&sim).elapsed, 29.);
    input(&mut sim, Some(KeyI), 1);
    input(&mut sim, Some(KeyW), 83);
    let return_req = sim.world().resource::<WorldRequest>();
    assert!(return_req.load && return_req.world_name == slot);
    assert_eq!(read(), before);
    let path = journal::path(slot);
    let backup = path.with_extension("bak");
    std::fs::remove_file(&path).unwrap();
    assert!(reserved(slot) && !has_record(slot));
    let bytes = std::fs::read(&backup).unwrap();
    assert!(!resume(&mut menu.world_mut().commands(), slot));
    assert_eq!(std::fs::read(&backup).unwrap(), bytes);
    assert!(!path.exists());
}

#[test]
fn physical_round_trip_preserves_both_files_and_source_identity() {
    if !isolated_saves("physical_round_trip_preserves_both_files_and_source_identity") {
        return;
    }
    let slot = "sol-return";
    let mut pixel = App::new();
    crate::flow::pixel_checkpoint_fixture(&mut pixel, slot);
    pixel
        .init_resource::<Crossing>()
        .init_resource::<ButtonInput<KeyCode>>()
        .init_resource::<Assets<Mesh>>()
        .init_resource::<Assets<gate::Lens>>()
        .add_systems(Update, gate::pixel.before(GameSet::SaveWrite));
    input(&mut pixel, Some(KeyI), 1);
    {
        let mut ship = pixel.world_mut().resource_mut::<crate::space::ShipState>();
        let forward = crate::space::ship_forward(ship.yaw, ship.pitch);
        ship.pos += forward.as_dvec3() * 220.;
    }
    input(&mut pixel, None, 1);
    let pass = pixel
        .world_mut()
        .remove_resource::<Passport>()
        .expect("pixel save must commit before traversal");
    assert_eq!(pass.variant, 2);
    assert!(has_record(slot));
    let first: Journal =
        serde_json::from_slice(&std::fs::read(journal::path(slot)).unwrap()).unwrap();
    assert_eq!((first.ship.body, first.visits, first.orbital), (2, 4, 0));
    assert!(matches!(
        *pixel.world().resource::<NextState<GameState>>(),
        NextState::Pending(GameState::Voyage)
    ));
    let read = || {
        [crate::save::world_path(slot), crate::save::char_path(slot)]
            .map(|path| std::fs::read(path).unwrap())
    };
    let before = read();
    let mut solar = simulation();
    solar.insert_resource(pass);
    input(&mut solar, Some(KeyR), 20);
    input(&mut solar, Some(KeyK), 1);
    story_action(&mut solar, missions::Command::Decide(0, 0));
    input(&mut solar, Some(KeyK), 1);
    input(&mut solar, Some(KeyI), 1);
    input(&mut solar, Some(KeyW), 83);
    let request = solar.world().resource::<crate::flow::WorldRequest>();
    assert!(request.load && request.world_name == slot);
    assert!(matches!(
        *solar.world().resource::<NextState<GameState>>(),
        NextState::Pending(GameState::Loading)
    ));
    let snapshot = crate::save::load_world(&request.world_name).unwrap();
    assert_eq!(snapshot.state, "space");
    let (_, player) = snapshot.character.unwrap();
    assert_eq!(player.credits, 845);
    let journal = Passport::open(slot, &player.appearance, &player.player_ship.model).unwrap();
    assert_eq!(journal.log.orbital, 4);
    let ops = &journal.log.ops;
    assert_eq!((ops.step, ops.receipt, ops.credits), (1, true, 70));
    assert_eq!(
        missions::rows(&journal.log, missions::Page::Archive).len(),
        1
    );
    assert_eq!(journal.variant, 2);
    assert_eq!(read(), before);
}

#[test]
fn refocusing_and_dismissing_the_chart_ignore_cursor_warps() {
    for chart in [false, true] {
        let mut app = simulation();
        let before = log(&app).ship;
        let focus = |app: &mut App, value| {
            let world = app.world_mut();
            world
                .query::<&mut Window>()
                .single_mut(world)
                .unwrap()
                .focused = value;
        };
        if !chart {
            focus(&mut app, false);
        }
        input(&mut app, chart.then_some(KeyM), 4);
        focus(&mut app, true);
        app.world_mut()
            .resource_mut::<AccumulatedMouseMotion>()
            .delta = Vec2::splat(300.);
        let mut wheel = AccumulatedMouseScroll::default();
        wheel.delta.y = 1.;
        app.insert_resource(wheel);
        input(&mut app, chart.then_some(Escape), 3);
        assert_eq!(log(&app).ship.yaw, before.yaw);
        assert_eq!(log(&app).ship.pitch, before.pitch);
        assert_eq!(app.world().resource::<Flight>().cruise, 0.);
        input(&mut app, None, 1);
        assert_ne!(log(&app).ship.yaw, before.yaw);
        assert!(app.world().resource::<Flight>().cruise > 0.);
    }
}

#[test]
fn cruise_follows_altitude_and_does_not_steer_when_inspecting() {
    let mut sim = simulation();
    let mut wheel = AccumulatedMouseScroll::default();
    wheel.delta.y = 2.;
    sim.insert_resource(wheel);
    input(&mut sim, None, 1);
    assert!(sim.world().resource::<Flight>().cruise > 0.);
    sim.world_mut()
        .resource_mut::<AccumulatedMouseScroll>()
        .delta = Vec2::ZERO;
    input(&mut sim, Some(KeyX), 1);
    assert_eq!(sim.world().resource::<Flight>().cruise, 0.);
    assert!(
        sim.world()
            .resource::<Flight>()
            .notice
            .contains("巡航已取消")
    );
    let before = log(&sim).ship;
    sim.world_mut()
        .resource_mut::<AccumulatedMouseMotion>()
        .delta = Vec2::splat(20.);
    input(&mut sim, Some(KeyP), 2);
    let after = log(&sim).ship;
    assert_eq!((before.yaw, before.pitch), (after.yaw, after.pitch));
    assert_ne!(sim.world().resource::<Flight>().boom, Vec2::ZERO);
    for i in 0..5 {
        let mut ship = Position::anchor(i);
        ship.altitude = terrain::height(i, ship.up) + 30.;
        let floor = clearance_floor(ship, 0.2, None);
        assert!(floor > terrain::height(i, ship.up) + ships::GROUND_CLEARANCE as f64);
    }
}

#[test]
fn inspection_preserves_cruise_and_keeps_zoom_momentum_off_the_throttle() {
    let mut app = simulation();
    app.world_mut().resource_mut::<Flight>().cruise = 0.4;
    let mut wheel = AccumulatedMouseScroll::default();
    wheel.delta.y = 2.;
    app.insert_resource(wheel);
    let before = log(&app).ship;
    input(&mut app, Some(KeyP), 2);
    assert!(app.world().resource::<Flight>().zoom < 0.);
    app.world_mut()
        .resource_mut::<AccumulatedMouseMotion>()
        .delta = Vec2::splat(200.);
    input(&mut app, Some(KeyP), 1);
    app.world_mut()
        .resource_mut::<AccumulatedMouseMotion>()
        .delta = Vec2::ZERO;
    input(&mut app, None, 4);
    let after = log(&app).ship;
    assert_eq!(app.world().resource::<Flight>().cruise, 0.4);
    assert_eq!((after.yaw, after.pitch), (before.yaw, before.pitch));
    assert!(before.world().distance(after.world()) > 0.5);
    app.world_mut()
        .resource_mut::<AccumulatedMouseScroll>()
        .delta = Vec2::ZERO;
    input(&mut app, None, 2);
    app.world_mut()
        .resource_mut::<AccumulatedMouseScroll>()
        .delta = Vec2::Y;
    input(&mut app, None, 1);
    assert_eq!(app.world().resource::<Flight>().cruise, 0.5);
}

#[test]
fn opposing_keys_cancel_cruise_and_height_hold_even_with_wheel_input() {
    let mut app = simulation();
    let altitude = log(&app).ship.altitude;
    let mut f = app.world_mut().resource_mut::<Flight>();
    f.cruise = 0.5;
    f.avionics.hold = Some(altitude);
    let mut wheel = AccumulatedMouseScroll::default();
    wheel.delta.y = 2.;
    app.insert_resource(wheel);
    for key in [KeyW, KeyS, Space, ControlLeft] {
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(key);
    }
    app.update();
    let f = app.world().resource::<Flight>();
    assert!(f.avionics.hold.is_none());
    assert_eq!(f.cruise, 0.);
    assert!(f.velocity.length() < 0.001);
    assert!(f.notice.contains("巡航已取消"));
    input(&mut app, None, 3);
    assert_eq!(app.world().resource::<Flight>().cruise, 0.);
}

#[test]
fn landing_preserves_the_natural_surface_under_every_foot() {
    for body in 0..5 {
        let mut log = Journal::new(body);
        land(&mut log);
        let p = log.ship;
        let site = terrain::Landing::at(p);
        for x in [-24., 0., 24.] {
            for z in [-39., 0., 39.] {
                let mut gear = p;
                gear.advance(DVec3::new(x, 0., z));
                let y = terrain::local_height(body, gear.up, Some(site));
                assert_eq!(y, terrain::height(body, gear.up));
            }
        }
        let mut distant = p;
        distant.advance(DVec3::X * 200.);
        assert!(
            (terrain::local_height(body, distant.up, Some(site))
                - terrain::height(body, distant.up))
            .abs()
                < 1e-6
        );
    }
}

#[test]
fn low_altitude_approach_never_reverses_or_relaunches() {
    let mut app = simulation();
    app.insert_resource(Passport::preview("coast", false));
    let start = log(&app).ship;
    let floor = terrain::height(start.body, start.up) + f64::from(ships::GROUND_CLEARANCE);
    let mut prior = start.altitude;
    for frame in 0..205 {
        input(
            &mut app,
            [0, 5, 63, 103, 117].contains(&frame).then_some(KeyL),
            1,
        );
        let p = log(&app).ship;
        assert!(p.up.distance(start.up) * p.radius() < 0.05);
        assert!(p.altitude <= prior + 0.05 && p.altitude >= floor - 0.05);

        prior = p.altitude;
    }
    assert_eq!(log(&app).mode, Mode::Landed);
    assert!((prior - floor).abs() < 0.05);
}

#[test]
fn abort_descent_brakes_at_the_current_height() {
    let mut app = simulation();
    input(&mut app, Some(KeyL), 1);
    // Abort after 13 seconds of descent, regardless of automatic time compression.
    app.world_mut().resource_mut::<Flight>().command = Some(dynamics::Command::Warp(0));
    input(&mut app, None, 130);
    let p = log(&app).ship;
    input(&mut app, Some(KeyX), 6);
    assert!(log(&app).ship.altitude < p.altitude);
    assert_eq!(log(&app).sim.mode, dynamics::Mode::Assist);
    input(&mut app, None, 400);
    assert!(app.world().resource::<Flight>().velocity.length() < 0.1);
    assert!(app.world().resource::<Flight>().course.is_none());
    input(&mut app, Some(KeyL), 1);
    input(&mut app, None, 2);
    assert!(log(&app).ship.altitude < p.altitude);
}

#[test]
fn descent_spends_time_in_weather_and_lands_on_all_rocky_bodies() {
    for body in (0..BODIES.len()).filter(|&id| nav::landable(id)) {
        let mut log = Journal::new(body);
        let from = log.ship;
        let course = Course::Descent { from };
        let mut air_ticks = 0;
        let mut previous = from;
        for tick in 0..=500 {
            trajectory(course, &mut log, tick as f64 / 500.);
            let p = log.ship;
            assert!(p.altitude <= previous.altitude + 1e-7);
            assert!((p.pitch - previous.pitch).abs() < 0.02);
            if (10_000.0..=200_000.0).contains(&p.altitude) {
                air_ticks += 1;
            }
            previous = p;
        }
        if body == 2 {
            assert!(air_ticks as f32 * course.duration() / 500. > 5.);
        }
        assert_eq!(log.mode, Mode::Landed);
    }
}

#[test]
fn cockpit_freelook_and_zoom_do_not_steer_or_change_throttle() {
    let mut sim = simulation();
    input(&mut sim, Some(KeyF), 1);
    let before = log(&sim).ship;
    let mut buttons = ButtonInput::default();
    buttons.press(MouseButton::Right);
    let mut wheel = AccumulatedMouseScroll::default();
    wheel.delta.y = -3.;
    sim.insert_resource(wheel).insert_resource(buttons);
    sim.world_mut()
        .resource_mut::<AccumulatedMouseMotion>()
        .delta = Vec2::splat(120.);
    input(&mut sim, None, 5);
    let f = sim.world().resource::<Flight>();
    assert!(f.cockpit && f.head.x < -1.5 && f.head.y < -1.);
    assert_eq!((f.pilot_zoom, f.cruise), (8., 0.));
    sim.world_mut()
        .resource_mut::<AccumulatedMouseScroll>()
        .delta
        .y = 3.;
    input(&mut sim, None, 5);
    let f = sim.world().resource::<Flight>();
    assert_eq!((f.pilot_zoom, f.cruise), (-14., 0.));
    let after = log(&sim).ship;
    assert_eq!((before.yaw, before.pitch), (after.yaw, after.pitch));
    sim.world_mut()
        .resource_mut::<AccumulatedMouseMotion>()
        .delta = Vec2::ZERO;
    sim.world_mut()
        .resource_mut::<AccumulatedMouseScroll>()
        .delta
        .y = 0.;
    sim.world_mut()
        .resource_mut::<ButtonInput<MouseButton>>()
        .reset_all();
    input(&mut sim, None, 15);
    assert_eq!(sim.world().resource::<Flight>().head, Vec2::ZERO);
    input(&mut sim, Some(KeyF), 1);
    let f = sim.world().resource::<Flight>();
    assert!(!f.cockpit && f.pilot_zoom == 0.);
}

// Exercise the physical controls through the same window, key and pointer
// resources used by the player, with no synthetic flight commands.
fn seated() -> App {
    let mut app = simulation();
    app.init_resource::<ButtonInput<MouseButton>>();
    input(&mut app, Some(KeyF), 1);
    input(&mut app, Some(KeyC), 4);
    assert!(app.world().resource::<Flight>().helm.active());
    app
}

fn point_at(app: &mut App, id: usize) {
    let world = app.world_mut();
    let mut query = world.query::<&mut Window>();
    let size = query.single(world).unwrap().size();
    let cursor = world.resource::<Flight>().helm.project(id, size).unwrap() * size;
    query
        .single_mut(world)
        .unwrap()
        .set_cursor_position(Some(cursor));
}

fn click(app: &mut App, id: usize, frames: usize) {
    point_at(app, id);
    let left = MouseButton::Left;
    app.world_mut()
        .resource_mut::<ButtonInput<MouseButton>>()
        .press(left);
    input(app, None, 1);
    assert_eq!(app.world().resource::<Flight>().helm.hover, Some(id));
    app.world_mut()
        .resource_mut::<ButtonInput<MouseButton>>()
        .clear();
    if frames > 1 {
        input(app, None, frames - 1);
    }
    app.world_mut()
        .resource_mut::<ButtonInput<MouseButton>>()
        .release(left);
    input(app, None, 1);
    app.world_mut()
        .resource_mut::<ButtonInput<MouseButton>>()
        .clear();
}

#[test]
fn braking_or_reversing_cancels_old_throttle_clicks_and_scroll_tails() {
    for key in [KeyX, KeyS] {
        let mut app = seated();
        point_at(&mut app, 6);
        let left = MouseButton::Left;
        app.world_mut()
            .resource_mut::<ButtonInput<MouseButton>>()
            .press(left);
        input(&mut app, None, 1);
        assert_eq!(app.world().resource::<Flight>().helm.pressed, Some(6));
        app.world_mut()
            .resource_mut::<ButtonInput<MouseButton>>()
            .clear();
        input(&mut app, Some(key), 1);
        app.world_mut()
            .resource_mut::<ButtonInput<MouseButton>>()
            .release(left);
        input(&mut app, None, 1);
        assert_eq!(app.world().resource::<Flight>().cruise, 0.);
        app.world_mut()
            .resource_mut::<ButtonInput<MouseButton>>()
            .clear();

        let mut wheel = AccumulatedMouseScroll::default();
        wheel.delta.y = 1.;
        app.insert_resource(wheel);
        input(&mut app, Some(key), 1);
        input(&mut app, None, 4);
        assert_eq!(app.world().resource::<Flight>().cruise, 0.);
        app.insert_resource(AccumulatedMouseScroll::default());
        input(&mut app, None, 2);
        app.insert_resource(wheel);
        input(&mut app, None, 1);
        assert_eq!(app.world().resource::<Flight>().cruise, 0.05);
    }
}

#[test]
fn trackpad_pixels_accumulate_as_detents_only_on_the_hovered_dial() {
    use bevy::input::mouse::MouseScrollUnit;
    let mut app = seated();
    let mut ratio = MouseScrollPixelsPerLine::default();
    *ratio = 48.;
    app.insert_resource(ratio)
        .insert_resource(AccumulatedMouseScroll {
            unit: MouseScrollUnit::Pixel,
            delta: Vec2::Y * 12.,
        });
    point_at(&mut app, 6);
    input(&mut app, None, 3);
    assert_eq!(app.world().resource::<Flight>().cruise, 0.);
    point_at(&mut app, 8);
    input(&mut app, None, 3);
    assert_eq!(app.world().resource::<Flight>().pilot_zoom, 0.);
    input(&mut app, None, 1);
    assert_eq!(app.world().resource::<Flight>().pilot_zoom, 2.);
    assert_eq!(app.world().resource::<Flight>().cruise, 0.);
}

#[test]
fn flight_deck_mouse_operates_real_thrust_brakes_lights_and_optics() {
    let mut app = seated();
    let before = log(&app).ship;
    app.world_mut()
        .resource_mut::<AccumulatedMouseMotion>()
        .delta = Vec2::new(70., 25.);
    click(&mut app, 6, 1);
    click(&mut app, 13, 1);
    let f = app.world().resource::<Flight>();
    assert!((f.cruise - 0.15).abs() < 1e-5);
    assert!(f.velocity.length() > 0.5);
    click(&mut app, 12, 1);
    assert!((app.world().resource::<Flight>().cruise - 0.05).abs() < 1e-5);
    click(&mut app, 0, 1);
    assert_eq!(app.world().resource::<Flight>().cruise, 0.);
    let speed = app.world().resource::<Flight>().velocity.length();
    click(&mut app, 14, 1);
    assert!(app.world().resource::<Flight>().velocity.length() < speed);
    click(&mut app, 15, 1);
    assert_eq!(app.world().resource::<Flight>().avionics.limit, 0.1);
    click(&mut app, 11, 1);
    assert!(app.world().resource::<Flight>().avionics.limit > 0.1);
    click(&mut app, 1, 1);
    click(&mut app, 5, 1);
    let f = app.world().resource::<Flight>();
    assert!(!f.avionics.guide && !f.avionics.lights);
    click(&mut app, 16, 1);
    click(&mut app, 17, 1);
    click(&mut app, 8, 1);
    let mut wheel = AccumulatedMouseScroll::default();
    wheel.delta.y = -2.;
    app.insert_resource(wheel);
    point_at(&mut app, 7);
    input(&mut app, None, 1);
    let f = app.world().resource::<Flight>();
    assert!(f.avionics.guide && f.avionics.lights);
    assert!((f.avionics.brightness - 0.8).abs() < 1e-5);
    assert_eq!(f.pilot_zoom, 2.);
    assert_eq!(f.cruise, 0.);
    assert_eq!(
        (log(&app).ship.yaw, log(&app).ship.pitch),
        (before.yaw, before.pitch)
    );
    assert!(log(&app).ship.world().distance(before.world()) > 0.2);
    input(&mut app, Some(Escape), 1);
    let f = app.world().resource::<Flight>();
    assert!(!f.helm.active() && f.panel == Panel::None);
}

#[test]
fn keyboard_and_console_brakes_override_held_thrust_until_each_key_is_released() {
    for cockpit in [false, true] {
        let mut app = seated();
        let p = &mut app.world_mut().resource_mut::<Passport>().log.ship;
        p.yaw = 0.;
        p.pitch = 0.;
        input(&mut app, Some(KeyW), 5);
        let speed = app.world().resource::<Flight>().velocity.length();
        assert!(speed > 3.);
        if cockpit {
            point_at(&mut app, 0);
            app.world_mut()
                .resource_mut::<ButtonInput<MouseButton>>()
                .press(MouseButton::Left);
        } else {
            app.world_mut()
                .resource_mut::<ButtonInput<KeyCode>>()
                .press(KeyX);
        }
        app.update();
        assert!(app.world().resource::<Flight>().avionics.braking);
        app.world_mut()
            .resource_mut::<ButtonInput<MouseButton>>()
            .reset_all();
        input(&mut app, Some(KeyW), 9);
        let f = app.world().resource::<Flight>();
        assert!(f.avionics.braking && f.velocity.length() < speed * 0.02);

        // A fresh side command is accepted immediately. The old forward
        // key is still held, so forward velocity must continue decaying.
        let previous = f.velocity.z.abs();
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyD);
        app.update();
        let f = app.world().resource::<Flight>();
        assert!(!f.avionics.braking && f.velocity.x > 0.4);
        assert!(f.velocity.z.abs() < previous);
        input(&mut app, None, 1);
        input(&mut app, Some(KeyW), 1);
        assert!(app.world().resource::<Flight>().velocity.z < -0.4);
    }
}

#[test]
fn abort_while_holding_thrust_or_leaving_the_seat_retains_control_at_hover() {
    let mut app = simulation();
    input(&mut app, Some(KeyL), 30);
    let before = log(&app).ship.world();
    for key in [KeyW, KeyE, KeyX] {
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(key);
    }
    app.update();
    input(&mut app, Some(KeyW), 5);
    assert!(app.world().resource::<Flight>().course.is_none());
    assert!(log(&app).walker.is_none());
    assert!(log(&app).ship.world().distance(before) > 0.);
    assert_eq!(log(&app).sim.mode, dynamics::Mode::Assist);
    assert_eq!(app.world().resource::<Flight>().cruise, 0.);
}

#[test]
fn seat_interaction_does_not_release_braked_keys_during_cruise() {
    let mut app = simulation();
    input(&mut app, Some(KeyW), 3);
    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(KeyX);
    app.update();
    let mut wheel = AccumulatedMouseScroll::default();
    wheel.delta.y = 1.;
    app.insert_resource(wheel);
    input(&mut app, Some(KeyW), 1);
    app.insert_resource(AccumulatedMouseScroll::default());
    assert!(app.world().resource::<Flight>().thrust > 0.);
    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(KeyE);
    app.update();
    input(&mut app, Some(KeyW), 2);
    assert!(log(&app).walker.is_none());
    assert!(app.world().resource::<Flight>().thrust > 0.);
    input(&mut app, None, 1);
    input(&mut app, Some(KeyW), 1);
    assert!(app.world().resource::<Flight>().thrust > 0.);
}

#[test]
fn takeoff_needs_a_fresh_hold_after_touchdown_or_braking() {
    let mut app = simulation();
    final_approach(&mut app);
    // The pilot is still holding lift from before control was handed over.
    let mut held = ButtonInput::default();
    held.press(Space);
    app.world_mut()
        .resource_mut::<Flight>()
        .interlock
        .brake(&held);
    input(&mut app, Some(Space), 1);
    assert!(log(&app).ground());

    input(&mut app, Some(Space), 15);
    assert_eq!(log(&app).mode, Mode::Landed);
    assert_eq!(app.world().resource::<Flight>().liftoff, 0.);
    input(&mut app, None, 1);
    input(&mut app, Some(Space), 4);
    assert!(app.world().resource::<Flight>().liftoff > 0.);
    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(KeyX);
    app.update();
    input(&mut app, Some(Space), 10);
    assert_eq!(log(&app).mode, Mode::Landed);
    assert_eq!(app.world().resource::<Flight>().liftoff, 0.);
    input(&mut app, None, 1);
    input(&mut app, Some(Space), 7);
    assert_eq!(log(&app).sim.stage, dynamics::Stage::Atmosphere);
}

#[test]
fn holding_an_inactive_landing_switch_across_touchdown_cannot_relaunch() {
    let mut app = seated();
    final_approach(&mut app);

    click(&mut app, 20, 12);
    assert_eq!(log(&app).mode, Mode::Landed);
    assert!(app.world().resource::<Flight>().course.is_none());
    click(&mut app, 20, 9);
    assert_eq!(log(&app).sim.stage, dynamics::Stage::Atmosphere);
}

#[test]
fn guarded_landing_can_be_aborted_and_held_takeoff_cannot_repeat() {
    let mut app = seated();
    click(&mut app, 2, 4);
    assert!(app.world().resource::<Flight>().course.is_none());
    click(&mut app, 2, 9);
    let f = app.world().resource::<Flight>();
    assert_eq!(log(&app).sim.stage, dynamics::Stage::Approach);
    assert!(f.velocity.y < 0.);

    click(&mut app, 0, 1);
    assert!(app.world().resource::<Flight>().course.is_none());
    click(&mut app, 20, 9);
    await_landing(&mut app);
    assert_eq!(log(&app).mode, Mode::Landed);
    click(&mut app, 2, 4);
    assert_eq!(log(&app).mode, Mode::Landed);
    click(&mut app, 20, 9);
    assert_eq!(log(&app).sim.stage, dynamics::Stage::Atmosphere);

    input(&mut app, None, 90);
    assert_eq!(log(&app).mode, Mode::Flight);
    click(&mut app, 21, 9);
    assert!(app.world().resource::<Flight>().gate.is_none());
}

#[test]
fn navigation_controls_share_scan_gate_save_and_chart_interlocks() {
    let mut app = seated();
    click(&mut app, 4, 6);
    assert_eq!(log(&app).orbital, 0);
    click(&mut app, 22, 19);
    assert_eq!(log(&app).orbital, 1 << 2);
    click(&mut app, 21, 9);
    assert!(app.world().resource::<Flight>().gate.is_some());
    click(&mut app, 21, 9);
    assert!(app.world().resource::<Flight>().gate.is_none());
    click(&mut app, 9, 1);
    click(&mut app, 10, 1);
    let f = app.world().resource::<Flight>();
    assert_eq!((f.target, f.site()), (3, 1));
    align_jump(&mut app);
    click(&mut app, 19, 9);
    assert!(matches!(
        app.world().resource::<Flight>().course,
        Some(Course::Passage { .. })
    ));
    input(&mut app, None, 90);
    assert_eq!(log(&app).ship.body, 3);
    click(&mut app, 23, 1);
    assert!(app.world().resource::<Flight>().notice.contains("试航"));
    for id in [3, 18] {
        point_at(&mut app, id);
        app.world_mut()
            .resource_mut::<ButtonInput<MouseButton>>()
            .press(MouseButton::Left);
        input(&mut app, None, 1);
        let f = app.world().resource::<Flight>();
        assert!(f.panel == Panel::Chart && !f.helm.active());
        app.world_mut()
            .resource_mut::<ButtonInput<MouseButton>>()
            .reset_all();
        input(&mut app, Some(Escape), 1);
        input(&mut app, Some(KeyC), 4);
    }
}

#[test]
fn pedestal_operates_navigation_lights_night_dimmer_and_map_scale() {
    use avionics::FloodMode;
    let mut app = seated();
    let day = app.world().resource::<Flight>().avionics.screen_gain();
    for id in [24, 26, 27, 30] {
        click(&mut app, id, 1);
    }
    let a = &app.world().resource::<Flight>().avionics;
    assert!(a.search && !a.beacon && a.night);
    assert!(a.screen_gain() < day);
    assert_eq!(a.zoom, 1);
    for mode in [FloodMode::On, FloodMode::Off, FloodMode::Auto] {
        click(&mut app, 25, 1);
        assert_eq!(app.world().resource::<Flight>().avionics.flood, mode);
    }
    click(&mut app, 27, 1);
    assert_eq!(app.world().resource::<Flight>().avionics.screen_gain(), day);
    for zoom in [2, 0] {
        click(&mut app, 30, 1);
        assert_eq!(app.world().resource::<Flight>().avionics.zoom, zoom);
    }
}

#[test]
fn pilot_can_hold_elevation_and_take_over_from_the_level_servo() {
    let mut app = seated();
    let start = log(&app).ship;
    click(&mut app, 28, 1);
    click(&mut app, 13, 1);
    input(&mut app, None, 8);
    assert!((log(&app).ship.altitude - start.altitude).abs() < 0.02);
    assert!(log(&app).ship.world().distance(start.world()) > 1.);
    click(&mut app, 29, 1);
    let change = log(&app).ship.pitch - start.pitch;
    assert!(change > 0. && change < 0.1);
    input(&mut app, None, 70);
    assert!(log(&app).ship.pitch.abs() < 0.001);
    input(&mut app, Some(Space), 2);
    assert!(app.world().resource::<Flight>().avionics.hold.is_none());
    assert!(log(&app).ship.altitude > start.altitude);
    input(&mut app, Some(KeyC), 5);
    app.world_mut()
        .resource_mut::<AccumulatedMouseMotion>()
        .delta = Vec2::new(0., 60.);
    input(&mut app, None, 2);
    assert!(!app.world().resource::<Flight>().avionics.level);
    assert!(log(&app).ship.pitch < -0.001);
}

#[test]
fn assists_release_for_the_gate_and_the_landing_controller() {
    for key in [KeyL, KeyI] {
        let mut app = seated();
        click(&mut app, 28, 1);
        click(&mut app, 29, 1);
        input(&mut app, Some(key), 1);
        let f = app.world().resource::<Flight>();
        assert!(f.course.is_some() || f.gate.is_some());
        assert!(f.avionics.hold.is_none() && !f.avionics.level);
        click(&mut app, 28, 1);
        assert!(app.world().resource::<Flight>().avionics.hold.is_none());
    }
}

#[test]
fn releasing_level_drops_the_pending_pitch_command() {
    let mut app = seated();
    click(&mut app, 29, 1);
    click(&mut app, 29, 1);
    let pitch = log(&app).ship.pitch;
    input(&mut app, None, 24);
    assert!((log(&app).ship.pitch - pitch).abs() < 0.25);
}

#[test]
fn lighting_switches_drive_actual_lamps_and_lenses() {
    use bevy::camera::Exposure;
    use lighting::{Lamp, Overhead};
    let mut app = seated();
    app.init_resource::<Assets<StandardMaterial>>();
    let deck = app
        .world_mut()
        .resource_mut::<Assets<StandardMaterial>>()
        .add(StandardMaterial::default());
    app.world_mut()
        .spawn((Overhead, MeshMaterial3d(deck.clone())));
    app.world_mut()
        .spawn((Camera3d::default(), Exposure { ev100: 13.18 }));
    let world = app.world_mut();
    let ship = world.spawn_empty().id();
    world.resource_scope(|w, mut materials: Mut<Assets<StandardMaterial>>| {
        lighting::install(
            &mut w.commands(),
            ship,
            &mut Assets::default(),
            &mut materials,
            0,
        );
    });
    world.flush();
    app.add_systems(Update, lighting::animate.after(fly));
    input(&mut app, None, 1);
    let world = app.world_mut();
    let mut beams = world.query_filtered::<(Entity, &Lamp), With<SpotLight>>();
    let mut beam = |lamp| beams.iter(world).find(|(_, l)| **l == lamp).unwrap().0;
    let nose = beam(Lamp::Forward);
    let belly = beam(Lamp::Approach);
    let mut lenses = world.query::<(Entity, &Lamp, &MeshMaterial3d<StandardMaterial>)>();
    let (lens, _, handle) = lenses
        .iter(world)
        .find(|(_, l, _)| **l == Lamp::Forward)
        .unwrap();
    let handle = handle.0.clone();
    let emission = |app: &App| {
        assert_eq!(
            app.world().get::<Visibility>(lens),
            Some(&Visibility::Inherited)
        );
        app.world()
            .resource::<Assets<StandardMaterial>>()
            .get(&handle)
            .unwrap()
            .emissive
    };
    let color = |app: &App| {
        app.world()
            .resource::<Assets<StandardMaterial>>()
            .get(&deck)
            .unwrap()
            .base_color
            .to_linear()
    };
    let output = |app: &App, id| app.world().get::<SpotLight>(id).unwrap().intensity;
    let day = color(&app);
    assert_eq!(output(&app, nose), 0.);
    assert_eq!(output(&app, belly), 0.);
    assert_eq!(emission(&app), LinearRgba::BLACK);
    click(&mut app, 24, 1);
    click(&mut app, 25, 1);
    click(&mut app, 27, 1);
    assert!(output(&app, nose) > 0. && output(&app, belly) > 0.);
    assert!(emission(&app).blue > 1.);
    let night = color(&app);
    assert!(night.green < day.green / 10. && night.red > 5. * night.blue);
    click(&mut app, 5, 1);
    assert!(color(&app).red < 0.1);
}

#[path = "boarding/flight_tests.rs"]
mod flight_tests;

fn decks() -> App {
    let mut app = simulation();
    app.insert_resource(Passport::preview("decks", false));
    assert!(log(&app).valid());
    app
}

fn operate(app: &mut App, station: rooms::Station) {
    let q = rooms::position(log(app)).unwrap();
    assert_eq!(rooms::nearby(q), Some(station), "location {q:?}");
    assert!(log(app).valid());
    input(app, Some(KeyE), 7);
    input(app, None, 1);
    assert!(log(app).valid());
    assert!(!app.world().resource::<Flight>().boarding.busy());
}

#[test]
fn crew_can_cross_the_aisle_survey_while_away_and_file_cargo() {
    use rooms::Station::*;
    let mut app = decks();
    input(&mut app, Some(KeyW), 26);
    input(&mut app, Some(KeyD), 40);
    let day = log(&app).elapsed;
    operate(&mut app, Bunk);
    for _ in 0..500 {
        if log(&app).sim.stop_at.is_none() {
            break;
        }
        input(&mut app, None, 1);
    }
    assert!(log(&app).elapsed - day > 10000.);
    input(&mut app, Some(KeyW), 18);
    operate(&mut app, Lights);
    assert!(app.world().resource::<Flight>().avionics.night);
    operate(&mut app, Lights);
    assert!(!app.world().resource::<Flight>().avionics.lights);
    operate(&mut app, Lights);
    assert!(app.world().resource::<Flight>().avionics.lights);
    // The bulkhead must block a direct path. Backtrack to the actual door.
    input(&mut app, Some(KeyA), 40);
    assert!(rooms::position(log(&app)).unwrap().x < -2.);
    input(&mut app, Some(KeyS), 18);
    input(&mut app, Some(KeyA), 45);
    operate(&mut app, Archive);
    input(&mut app, Some(KeyW), 18);
    operate(&mut app, ProbeBay);
    assert_eq!(log(&app).orbital, 0);
    let raw = serde_json::to_vec(log(&app)).unwrap();
    let resumed: Journal = serde_json::from_slice(&raw).unwrap();
    assert!(resumed.valid());
    app.world_mut().resource_mut::<Passport>().log = resumed;
    input(&mut app, Some(KeyS), 18);
    input(&mut app, None, 110);
    assert_eq!(log(&app).orbital, 1 << 2);
    assert_eq!(log(&app).samples, 0);
    operate(&mut app, Archive);
    assert_eq!(log(&app).cabin.observations, 1 << 2);
    assert_eq!(log(&app).cabin.specimens, 0);
    let mut bad = log(&app).clone();
    bad.cabin.specimens |= 1 << 2;
    assert!(!bad.valid());
}

#[test]
fn routing_power_changes_propulsion_and_the_live_screens() {
    use rooms::Station::*;
    let mut app = decks();
    input(&mut app, Some(KeyW), 110);
    let q = rooms::position(log(&app)).unwrap();
    assert!(q.y < 10.40 && q.y > 10.29);
    operate(&mut app, Reactor);
    input(&mut app, Some(KeyS), 14);
    input(&mut app, Some(KeyA), 27);
    operate(&mut app, Booster);
    let f = app.world().resource::<Flight>();
    let journal = log(&app);
    let screens = rooms::readings(journal, f);
    assert_eq!(screens[4].value, "TRANSIT");
    assert_eq!(screens[5].value, "ONLINE");
    let mut atlas = vec![0; 1536 * 384 * 4];
    instruments::paint_rooms(&mut atlas, &screens);
    for id in 0..6 {
        let i = ((id / 4 * 192 + 16) * 1536 + id % 4 * 384 + 6) * 4;
        assert_eq!(atlas[i + 3], 255);
    }
    let speed = |mut journal: Journal| {
        journal.walker = None;
        let mut f = Flight::default();
        let mut keys = ButtonInput::default();
        keys.press(KeyW);
        steer(&mut journal, &mut f, &keys, Vec2::ZERO, 0.1);
        f.velocity.length()
    };
    let saved: Journal = serde_json::from_slice(&serde_json::to_vec(journal).unwrap()).unwrap();
    assert!(saved.valid());
    let boosted = speed(saved.clone());
    let mut normal = saved;
    normal.cabin = default();
    assert!((boosted / speed(normal) - 1.625).abs() < 0.001);
}

#[test]
fn room_lights_and_the_airlock_follow_the_crew_and_landing_state() {
    use bevy::camera::Exposure;
    let mut app = decks();
    app.world_mut()
        .spawn((Camera3d::default(), Exposure { ev100: 13.18 }));
    let ship = app
        .world_mut()
        .spawn((ships::Target::default(), ships::Drive::default()))
        .id();
    let lamp = app
        .world_mut()
        .spawn((
            ChildOf(ship),
            ships::Spill::Below(240000., Color::WHITE),
            PointLight::default(),
        ))
        .id();
    let door = app
        .world_mut()
        .spawn((
            ChildOf(ship),
            ships::Moving::Door(1.),
            Transform::IDENTITY,
            Visibility::Inherited,
        ))
        .id();
    app.add_systems(Update, ships::animate.after(fly));
    input(&mut app, None, 1);
    let open = |a: &App| a.world().get::<Transform>(door).unwrap().translation.z;
    let lumens = |a: &App| a.world().get::<PointLight>(lamp).unwrap().intensity;
    assert!(lumens(&app) > 230000.);
    assert_eq!(open(&app), 0.);
    land(&mut app.world_mut().resource_mut::<Passport>().log);
    let mut pass = app.world_mut().resource_mut::<Passport>();
    rooms::preview(&mut pass.log);
    input(&mut app, None, 1);
    assert!(open(&app) > 1.2);
    app.insert_resource(Passport::preview("earth", false));
    input(&mut app, None, 1);
    assert_eq!(open(&app), 0.);
    assert_eq!(lumens(&app), 0.);
    assert_eq!(
        app.world().get::<Visibility>(lamp),
        Some(&Visibility::Hidden)
    );
}

#[test]
fn vault_files_surface_samples_without_assigning_unvisited_landmarks() {
    let mut app = decks();
    let mut pass = app.world_mut().resource_mut::<Passport>();
    pass.log.samples = (1 << 2) | (1 << 4);
    pass.log.orbital = (1 << 2) | (1 << 7);
    input(&mut app, Some(KeyW), 26);
    input(&mut app, Some(KeyA), 40);
    for _ in 0..2 {
        operate(&mut app, rooms::Station::Archive);
        assert_eq!(log(&app).cabin.specimens, log(&app).samples);
        assert_eq!(log(&app).cabin.observations, log(&app).orbital);
        assert_eq!(log(&app).sites, 0);
    }
}

mod crew;
#[path = "touch_tests.rs"]
mod touch_tests;

#[test]
fn radio_blocks_flight_commands_while_editing_text() {
    let mut app = simulation();
    let mut reference = simulation();
    reference.world_mut().resource_mut::<Passport>().log = log(&app).clone();
    input(&mut reference, Some(KeyO), 1);
    input(&mut app, Some(KeyO), 1);

    for key in [KeyW, KeyO, KeyK, KeyM, KeyJ, KeyI, KeyL, Digit5, Enter] {
        input(&mut app, Some(key), 2);
        input(&mut reference, None, 2);
        let f = app.world().resource::<Flight>();
        assert!(f.panel == Panel::Radio && f.course.is_none() && f.gate.is_none());
        assert_eq!(log(&reference).ship.world(), log(&app).ship.world());
    }
    input(&mut app, Some(Escape), 1);
    assert!(app.world().resource::<Flight>().panel == Panel::None);
    input(&mut app, Some(KeyM), 1);
    assert!(app.world().resource::<Flight>().panel == Panel::Chart);
}

#[test]
fn mission_desk_owns_keyboard_while_the_local_flight_continues() {
    let mut app = simulation();
    input(&mut app, Some(KeyL), 4);
    let before = log(&app).ship.world();
    let elapsed = log(&app).elapsed;
    input(&mut app, Some(KeyK), 1);
    for key in [KeyW, KeyX, KeyM, KeyJ, KeyO, KeyI, Digit5, KeyL, KeyE, KeyR] {
        input(&mut app, Some(key), 2);
        let f = app.world().resource::<Flight>();
        assert!(f.panel == Panel::Missions && log(&app).sim.stage == dynamics::Stage::Approach);
        assert_eq!(f.target, 2);
        assert_ne!(before, log(&app).ship.world());
        assert!(log(&app).elapsed > elapsed);
    }
    input(&mut app, Some(Escape), 1);
    assert!(app.world().resource::<Flight>().panel == Panel::None);
    input(&mut app, None, 1);
    assert!(log(&app).elapsed > elapsed);
    input(&mut app, Some(Escape), 1);
    app.world_mut().resource_mut::<Flight>().action = Some(Action::Missions);
    input(&mut app, None, 1);
    assert!(app.world().resource::<Flight>().panel == Panel::Missions);
    input(&mut app, Some(KeyK), 1);
    assert!(app.world().resource::<Flight>().panel == Panel::None);
}

// Click only an action the real terminal offers, then let fly consume it
// on the next update just as it would after an egui frame.
fn story_action(app: &mut App, command: missions::Command) {
    let f = app.world().resource::<Flight>();
    assert!(f.panel == Panel::Missions);
    let sheet = missions::sheet(log(app), f, missions::Page::Story, 0).unwrap();
    assert!(
        sheet
            .actions
            .iter()
            .any(|a| a.enabled && a.command == command),
        "missing {command:?} on {}",
        sheet.title
    );
    app.world_mut().resource_mut::<Flight>().desk.pending = Some(command);
    input(app, None, 1);
    assert!(app.world().resource::<Flight>().desk.pending.is_none());
}

#[test]
fn story_from_earth_record_to_mare_tranquillitatis_field_sample() {
    use missions::Command::{Continue, Decide, Mark};
    let mut app = simulation();
    input(&mut app, Some(KeyR), 18);
    assert_eq!(log(&app).orbital, 1 << 2);
    input(&mut app, Some(KeyK), 1);
    story_action(&mut app, Decide(0, 0));
    assert!(log(&app).ops.receipt);
    story_action(&mut app, Continue(1));
    assert!(!log(&app).ops.receipt);
    story_action(&mut app, Mark(missions::Focus::Story));
    let f = app.world().resource::<Flight>();
    assert!(f.panel == Panel::None && f.guidance && f.course.is_none());
    assert_eq!((f.target, f.site()), (3, 1));
    assert_eq!(log(&app).ship.body, 2);

    align_jump(&mut app);
    input(&mut app, Some(KeyJ), 1);
    assert!(matches!(
        app.world().resource::<Flight>().course,
        Some(Course::Passage { .. })
    ));
    input(&mut app, None, 85);
    assert_eq!(log(&app).ship.body, 3);
    assert_eq!(sites::near(log(&app).ship), Some(1));
    input(&mut app, Some(KeyL), 1);
    await_landing(&mut app);
    assert_eq!(log(&app).mode, Mode::Landed);
    for (key, ticks) in [
        (KeyE, 30),
        (KeyW, 32),
        (KeyE, 45),
        (KeyA, 65),
        (KeyE, 45),
        (KeyA, 26),
    ] {
        input(&mut app, Some(key), ticks);
    }
    assert_eq!(log(&app).mode, Mode::Walk);
    assert!(!boarding::inside(log(&app)));
    assert_eq!(log(&app).sites, 0);
    input(&mut app, Some(KeyR), 18);
    assert_eq!(log(&app).sites, sites::flag(3, 1));
    input(&mut app, Some(KeyK), 1);
    story_action(&mut app, Decide(1, 0));
    let ops = &log(&app).ops;
    assert_eq!((ops.step, ops.receipt, ops.credits), (2, true, 180));
    assert!(log(&app).valid());
    story_action(&mut app, Continue(2));
    input(&mut app, Some(KeyK), 1);
    // Traverse 65 m on the actual surface, return to the airlock and walk
    // from the outer lift to the cargo cabinet without moving the ship.
    input(&mut app, Some(KeyA), 260);
    input(&mut app, Some(KeyR), 18);
    assert_eq!(missions::field_log(log(&app), 3, 1), "剖面 2/2");
    input(&mut app, Some(KeyD), 286);
    input(&mut app, Some(KeyE), 45);
    assert!(boarding::inside(log(&app)));
    input(&mut app, Some(KeyD), 52);
    input(&mut app, Some(KeyW), 43);
    input(&mut app, Some(KeyA), 28);
    operate(&mut app, rooms::Station::Archive);
    let saved = serde_json::to_vec(log(&app)).unwrap();
    app.world_mut().resource_mut::<Passport>().log = serde_json::from_slice(&saved).unwrap();
    assert!(log(&app).valid());
    input(&mut app, Some(KeyK), 1);
    story_action(&mut app, Decide(2, 1));
    assert_eq!(log(&app).ops.step, 3);
}

#[test]
fn failed_settlement_keeps_the_ledger_and_the_unreadable_file_intact() {
    if !isolated_saves("failed_settlement_keeps_the_ledger_and_the_unreadable_file_intact") {
        return;
    }
    let mut pass = Passport::preview("earth", false);
    pass.home = Some("late-light".into());
    let file = journal::path("late-light");
    missions::scan(&mut pass.log);
    assert!(pass.checkpoint());
    let before = std::fs::read(&file).unwrap();
    std::fs::write(&file, b"damaged").unwrap();
    let mut flight = Flight::default();
    let decision = missions::Command::Decide(0, 0);
    assert!(!missions::execute(&mut pass, &mut flight, decision));
    assert_eq!(pass.log.ops.step, 0);
    assert_eq!(pass.log.ops.credits, 0);
    assert_eq!(pass.log.ops.rep, [0; 3]);
    assert!(!pass.log.ops.receipt);
    assert_eq!(std::fs::read(&file).unwrap(), b"damaged");
    std::fs::write(&file, before).unwrap();
    assert!(missions::execute(&mut pass, &mut flight, decision));
    assert_eq!(journal::read(&file).unwrap().unwrap().ops.credits, 70);
    assert!(!missions::execute(&mut pass, &mut flight, decision));
}

#[test]
fn closing_the_desk_preserves_a_submitted_order_and_shows_failures() {
    let mut app = simulation();
    input(&mut app, Some(KeyR), 18);
    input(&mut app, Some(KeyK), 1);
    app.world_mut().resource_mut::<Flight>().desk.pending = Some(missions::Command::Decide(0, 0));
    input(&mut app, Some(KeyK), 1);
    assert_eq!(log(&app).ops.step, 1);
    assert!(app.world().resource::<Flight>().panel == Panel::None);
    input(&mut app, Some(KeyK), 1);
    app.world_mut().resource_mut::<Flight>().desk.pending = Some(missions::Command::Decide(0, 0));
    input(&mut app, Some(Escape), 1);
    let f = app.world().resource::<Flight>();
    assert!(f.panel == Panel::Missions && !f.notice.is_empty());
    assert_eq!(log(&app).ops.credits, 70);
}

#[test]
fn return_gate_can_always_be_closed_below_opening_height() {
    let mut app = simulation();
    let p = &mut app.world_mut().resource_mut::<Passport>().log.ship;
    let ground = terrain::height(p.body, p.up);
    p.altitude = ground + 1100.;
    input(&mut app, Some(KeyI), 1);
    assert!(app.world().resource::<Flight>().gate.is_some());
    app.world_mut().resource_mut::<Passport>().log.ship.altitude = ground + 900.;
    app.world_mut().resource_mut::<Passport>().log.sim = default();
    input(&mut app, Some(KeyI), 1);
    assert!(app.world().resource::<Flight>().gate.is_none());
    input(&mut app, Some(KeyI), 1);
    assert!(app.world().resource::<Flight>().gate.is_none());
}

#[test]
fn a_plotted_mission_survives_save_resume_and_explicit_clear() {
    use missions::Command::{Continue, Decide, Mark};
    if !isolated_saves("a_plotted_mission_survives_save_resume_and_explicit_clear") {
        return;
    }
    let mut app = simulation();
    let name = "charted";
    app.world_mut().resource_mut::<Passport>().home = Some(name.into());
    let file = journal::path(name);
    input(&mut app, Some(KeyR), 18);
    input(&mut app, Some(KeyK), 1);
    story_action(&mut app, Decide(0, 0));
    story_action(&mut app, Continue(1));
    story_action(&mut app, Mark(missions::Focus::Story));
    assert_eq!(journal::read(&file).unwrap().unwrap().plotted, Some((3, 1)));
    input(&mut app, Some(F5), 1);
    let mut restored = journal::read(&file).unwrap().unwrap();
    let mut f = Flight::default();
    f.restore_chart(&restored);
    assert_eq!(f.plotted(), Some((3, 1)));
    assert!(f.course.is_none());
    input(&mut app, Some(KeyG), 1);
    input(&mut app, Some(F5), 1);
    restored = journal::read(&file).unwrap().unwrap();
    f.restore_chart(&restored);
    assert_eq!(f.plotted(), None);
    assert_eq!(f.target, 2);
    for route in [(BODIES.len(), 0), (3, 3), (8, 1), (usize::MAX, usize::MAX)] {
        restored.plotted = Some(route);
        assert!(!restored.valid());
    }
}

#[test]
fn a_new_signature_cannot_inherit_exposure_time_from_before_opening_the_desk() {
    let mut app = simulation();
    input(&mut app, Some(KeyR), 15);
    assert!(app.world().resource::<Flight>().scan > 0.9);
    input(&mut app, Some(KeyK), 1);
    app.world_mut().resource_mut::<Flight>().desk.pending = Some(missions::Command::Sign(2, 0));
    input(&mut app, Some(KeyK), 1);
    input(&mut app, Some(KeyR), 2);
    assert_eq!(log(&app).orbital, 0);
    input(&mut app, Some(KeyR), 15);
    assert_ne!(log(&app).orbital, 0);
}

#[test]
fn opening_cabin_records_does_not_move_the_saved_waypoint() {
    for (station, key) in [(rooms::Station::Archive, 4), (rooms::Station::ProbeBay, 2)] {
        let mut p = Passport::preview("earth", false);
        let mut f = Flight::default();
        f.plot((3, 2));
        rooms::activate(&mut p, &mut f, station, Some(key));
        assert_eq!(f.chart_preview, Some(2));
        assert!(f.save(&mut p, false));
        assert_eq!(p.log.plotted, Some((3, 2)));
        let mut reloaded = Flight::default();
        reloaded.restore_chart(&p.log);
        assert_eq!(reloaded.plotted(), Some((3, 2)));
    }
}

#[test]
fn a_pause_separates_two_holds_and_an_archive_key_is_not_a_scan() {
    let mut app = simulation();
    land(&mut app.world_mut().resource_mut::<Passport>().log);
    for (key, frames) in [(Space, 6), (KeyE, 5)] {
        input(&mut app, Some(key), frames);
        input(&mut app, Some(KeyK), 1);
        input(&mut app, None, 1);
        input(&mut app, Some(KeyK), 1);
        input(&mut app, Some(key), 1);
        let f = app.world().resource::<Flight>();
        assert!(f.course.is_none() && !f.boarding.busy());
        assert_eq!(log(&app).mode, Mode::Landed);
        input(&mut app, None, 1);
    }
    input(&mut app, Some(Space), 7);
    assert_eq!(log(&app).sim.stage, dynamics::Stage::Atmosphere);

    let mut app = simulation();
    input(&mut app, Some(KeyK), 1);
    input(&mut app, Some(KeyR), 1);
    let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
    keys.clear();
    keys.press(KeyK);
    app.update();
    input(&mut app, Some(KeyR), 22);
    assert_eq!(log(&app).orbital, 0);
    input(&mut app, None, 1);
    input(&mut app, Some(KeyR), 22);
    assert_ne!(log(&app).orbital, 0);
}
mod aboard;

#[test]
fn terrain_guard_does_not_spend_the_strafe_budget_on_a_blocked_descent() {
    let mut app = simulation();
    let mut p = Position::anchor(3);
    p.altitude = terrain::height(p.body, p.up) + f64::from(ships::GROUND_CLEARANCE) + 7.;
    p.pitch = 0.;
    let mut f = app.world_mut().resource_mut::<Flight>();
    f.apron = Some(terrain::Landing::at(p));
    f.avionics.hold = Some(p.altitude - 3.);
    f.avionics.limit = 0.1;
    app.world_mut().resource_mut::<Passport>().log.ship = p;
    input(&mut app, Some(KeyD), 3);
    let v = app.world().resource::<Flight>().velocity;
    assert!(v.xz().length() > 0.8 && v.y.abs() < 0.8, "{v}");
}

#[test]
fn braking_at_ignition_does_not_steal_the_next_authorized_climb() {
    let mut app = simulation();
    land(&mut app.world_mut().resource_mut::<Passport>().log);
    input(&mut app, Some(Space), 7);

    let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
    keys.press(Space);
    keys.press(KeyX);
    app.update();
    assert!(
        !app.world()
            .resource::<Flight>()
            .interlock
            .read(app.world().resource::<ButtonInput<KeyCode>>())[4]
    );
    input(&mut app, None, 1);
    // Braking at ignition can settle the ship back onto the gear. In that
    // case a fresh launch requires the full guarded hold before thrust builds.
    input(&mut app, Some(Space), 10);
    let f = app.world().resource::<Flight>();
    assert!(!log(&app).ground() && f.course.is_none() && f.velocity.y > 0.);
}

#[test]
fn same_frame_repress_unlocks_translation_but_a_new_brake_wins() {
    for brake in [false, true] {
        let mut app = simulation();
        let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
        keys.press(KeyW);
        keys.press(KeyX);
        app.update();
        let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
        keys.clear();
        keys.release(KeyX);
        keys.release(KeyW);
        keys.press(KeyW);
        if brake {
            keys.press(KeyX);
        }
        app.update();
        assert_eq!(
            app.world().resource::<Flight>().velocity.length() < 0.001,
            brake
        );
    }
}

#[test]
fn late_abort_commands_a_physical_climb_without_teleporting() {
    let mut app = simulation();
    let mut p = Position::anchor(3);
    p.pitch = 0.;
    p.altitude = terrain::height(3, p.up) + 24.;
    app.world_mut().resource_mut::<Passport>().log.ship = p;
    input(&mut app, Some(KeyL), 1);
    input(&mut app, Some(KeyX), 1);
    assert!(log(&app).ship.world().distance(p.world()) < 0.1);
    assert_eq!(log(&app).sim.stage, dynamics::Stage::Atmosphere);
    input(&mut app, None, 280);
    assert!((log(&app).ship.altitude - p.altitude - 80.).abs() < 0.35);
    assert!(log(&app).ship.up.distance(p.up) * p.radius() < 0.1);
}

#[test]
fn local_map_preserves_course_and_ignores_travel_keys() {
    let mut app = simulation();
    input(&mut app, Some(KeyT), 1);
    assert!(app.world().resource::<Flight>().panel == Panel::Planet);
    for key in [Digit5, KeyJ, Tab] {
        input(&mut app, Some(key), 1);
    }
    let f = app.world().resource::<Flight>();
    assert!(f.course.is_none() && f.target == 2 && f.panel == Panel::Planet);
    input(&mut app, Some(KeyM), 1);
    assert!(app.world().resource::<Flight>().panel == Panel::Chart);
    input(&mut app, Some(KeyT), 1);
    input(&mut app, Some(Escape), 1);
    assert!(app.world().resource::<Flight>().panel == Panel::None);
}

#[test]
fn expedition_archives_survive_footfall_and_remote_trade_forecasts() {
    let f = Flight::default();
    let mut log = Journal::new(2);
    for (b, body) in BODIES.iter().enumerate().skip(PORT_COUNT) {
        log.ship = Position::anchor(b);
        log.mode = Mode::Flight;
        log.walker = None;
        log.visits |= 1 << b;
        missions::scan(&mut log);
        assert!(log.orbital & (1 << b) != 0);
        let page = missions::Page::Market;
        let rows = missions::rows(&log, page);
        assert_eq!(rows.len(), PORT_COUNT);
        for n in 0..rows.len() {
            assert!(missions::sheet(&log, &f, page, n).is_some());
        }
        land(&mut log);
        assert!(disembark(&mut log), "{}", body.code);
        assert!(missions::field_marker(&log).is_none());
        missions::scan(&mut log);
        assert!(log.samples & (1 << b) != 0);
        assert!(log.valid(), "{}", body.code);
    }
    assert_eq!(
        missions::pending_files(&log),
        2 * (BODIES.len() - PORT_COUNT) as u32
    );
    log.cabin.observations = log.orbital;
    log.cabin.specimens = log.samples;
    assert_eq!(missions::pending_files(&log), 0);
    let saved: Journal = serde_json::from_slice(&serde_json::to_vec(&log).unwrap()).unwrap();
    assert!(saved.valid() && saved.samples == log.samples);
}

#[test]
fn automatic_flight_holds_both_camera_angles_until_middle_click() {
    for cockpit in [false, true] {
        let mut app = simulation();
        app.init_resource::<ButtonInput<MouseButton>>();
        app.world_mut().resource_mut::<Flight>().command = Some(dynamics::Command::Dock);
        input(&mut app, None, 2);
        if cockpit {
            input(&mut app, Some(KeyF), 1);
        }
        app.world_mut()
            .resource_mut::<AccumulatedMouseMotion>()
            .delta = Vec2::new(60., 30.);
        input(&mut app, Some(KeyW), 2);
        let angle = |app: &App| {
            let f = app.world().resource::<Flight>();
            if cockpit { f.head } else { f.boom }
        };
        let held = angle(&app);
        assert!(held.x.abs() > 0.1);
        app.world_mut()
            .resource_mut::<AccumulatedMouseMotion>()
            .delta = Vec2::ZERO;
        input(&mut app, None, 60);
        assert_eq!(angle(&app), held);
        app.world_mut()
            .resource_mut::<ButtonInput<MouseButton>>()
            .press(MouseButton::Middle);
        input(&mut app, None, 1);
        assert_eq!(
            angle(&app),
            if cockpit {
                Vec2::ZERO
            } else {
                Vec2::new(0., 0.235)
            }
        );
        assert_eq!(log(&app).sim.mode, dynamics::Mode::Autopilot);
    }
}

#[test]
fn engine_shortcuts_keep_route_and_clock() {
    let mut app = simulation();
    app.world_mut().resource_mut::<Flight>().command = Some(dynamics::Command::Dock);
    input(&mut app, None, 2);
    let target = app.world().resource::<Flight>().target;
    for (digit, mode) in [Digit1, Digit2, Digit3]
        .into_iter()
        .zip(vehicle::EngineMode::ALL)
    {
        let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
        keys.reset_all();
        keys.press(ShiftLeft);
        keys.press(digit);
        app.update();
        let s = &log(&app).sim;
        assert_eq!(s.vehicle.mode, mode);
        assert_eq!(s.mode, dynamics::Mode::Autopilot);
        assert_eq!(s.warp, 0);
        assert_eq!(app.world().resource::<Flight>().target, target);
    }
}

#[test]
fn jump_charges_exactly_one_twentieth_at_ignition() {
    let mut app = simulation();
    input(&mut app, Some(Digit5), 1);
    align_jump(&mut app);
    let cost = log(&app).sim.vehicle.capacity() / 20.;
    app.world_mut()
        .resource_mut::<Passport>()
        .log
        .sim
        .vehicle
        .exotic_matter = cost - 1.;
    input(&mut app, Some(KeyJ), 1);
    assert!(app.world().resource::<Flight>().course.is_none());
    align_jump(&mut app);
    app.world_mut()
        .resource_mut::<Passport>()
        .log
        .sim
        .vehicle
        .exotic_matter = cost;
    input(&mut app, Some(KeyJ), 1);
    assert!(app.world().resource::<Flight>().course.is_some());
    assert_eq!(log(&app).sim.vehicle.exotic_matter, cost);
    input(&mut app, Some(KeyX), 1);
    assert_eq!(log(&app).sim.vehicle.exotic_matter, cost);
    // The charge was cancelled before leaving the original heading.
    input(&mut app, Some(KeyJ), 1);
    input(&mut app, None, 85);
    assert_eq!(log(&app).ship.body, 4);
    assert_eq!(log(&app).sim.vehicle.exotic_matter, 0.);
    app.world_mut().resource_mut::<Flight>().command = Some(dynamics::Command::Rescue);
    input(&mut app, None, 2);
    assert_eq!(log(&app).sim.stage, dynamics::Stage::Docked);
    assert_eq!(log(&app).ship.body, 2);
    input(&mut app, Some(KeyB), 1);
    input(&mut app, Some(KeyW), 100);
    input(&mut app, Some(KeyA), 19);
    input(&mut app, Some(KeyE), 2);
    assert!(log(&app).sim.vehicle.exotic_matter > 0.);
}

#[test]
fn pilot_key_engages_pauses_and_resumes_from_the_console() {
    let mut app = seated();
    click(&mut app, console::AP, 1);
    assert_eq!(log(&app).sim.mode, dynamics::Mode::Autopilot);
    assert_eq!(log(&app).sim.stage, dynamics::Stage::Atmosphere);
    click(&mut app, console::AP, 1);
    assert!(log(&app).sim.paused);
    click(&mut app, console::AP, 1);
    assert!(!log(&app).sim.paused);
    assert!(app.world().resource::<Flight>().panel == Panel::None);
}

#[test]
fn right_click_on_pilot_key_opens_planning_without_engaging() {
    let mut app = seated();
    point_at(&mut app, console::AP);
    app.world_mut()
        .resource_mut::<ButtonInput<MouseButton>>()
        .press(MouseButton::Right);
    input(&mut app, None, 1);
    assert!(app.world().resource::<Flight>().panel == Panel::Afcs);
    assert_ne!(log(&app).sim.mode, dynamics::Mode::Autopilot);
}

#[test]
fn only_escape_menu_freezes_both_clocks_during_local_flight() {
    let mut app = simulation();
    input(&mut app, Some(KeyL), 3);
    for panel in [
        Panel::Afcs,
        Panel::Chart,
        Panel::Planet,
        Panel::Radio,
        Panel::Missions,
        Panel::Pause,
    ] {
        app.world_mut().resource_mut::<Flight>().panel = panel;
        let (utc, met) = (log(&app).utc, log(&app).elapsed);
        input(&mut app, None, 3);
        let expected = if panel == Panel::Pause { 0. } else { 0.3 };
        assert!((log(&app).utc - utc - expected).abs() < 1e-5);
        assert!((log(&app).elapsed - met - expected).abs() < 1e-5);
    }
}
