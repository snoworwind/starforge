use super::*;

fn offline_flight() -> App {
    let mut app = simulation();
    app.init_resource::<squad::Squad>()
        .add_systems(Update, squad::exchange.before(fly));
    app
}

#[test]
fn offline_crew_desk_keeps_radio_and_personal_missions_separate() {
    let mut app = offline_flight();
    input(&mut app, Some(F8), 3);
    let f = app.world().resource::<Flight>();
    assert!(f.panel == Panel::Radio && f.bridge.desk);
    assert!(!app.world().resource::<squad::Squad>().online());

    input(&mut app, Some(F8), 1);
    assert!(app.world().resource::<Flight>().panel == Panel::None);
    input(&mut app, Some(KeyK), 1);
    input(&mut app, Some(F8), 1);
    let f = app.world().resource::<Flight>();
    assert!(f.panel == Panel::Missions && !f.bridge.desk);
    input(&mut app, Some(KeyK), 1);

    input(&mut app, Some(KeyO), 1);
    let f = app.world().resource::<Flight>();
    assert!(f.panel == Panel::Radio && !f.bridge.desk);
    input(&mut app, Some(F8), 1);
    let f = app.world().resource::<Flight>();
    assert!(f.panel == Panel::Radio && f.bridge.desk);
    input(&mut app, Some(Escape), 1);
    let f = app.world().resource::<Flight>();
    assert!(f.panel == Panel::None && !f.bridge.desk);
}

#[test]
fn crew_desk_blocks_steering_and_flight_commands_until_closed() {
    let mut app = offline_flight();
    let before = log(&app).ship.world();
    let elapsed = log(&app).elapsed;
    let mut reference = offline_flight();
    reference.world_mut().resource_mut::<Passport>().log = log(&app).clone();
    input(&mut reference, Some(F8), 1);
    input(&mut app, Some(F8), 1);
    for key in [
        ArrowUp,
        ArrowDown,
        ArrowLeft,
        ArrowRight,
        KeyW,
        KeyA,
        KeyS,
        KeyD,
        Space,
        ControlLeft,
        Digit5,
        KeyJ,
        KeyL,
        KeyI,
        KeyR,
    ] {
        input(&mut app, Some(key), 3);
        input(&mut reference, None, 3);
        let f = app.world().resource::<Flight>();
        assert!(f.panel == Panel::Radio && f.bridge.desk, "{key:?}");
        assert!(f.course.is_none() && f.gate.is_none());
        assert_eq!(f.target, 2);
        assert_eq!(f.velocity, reference.world().resource::<Flight>().velocity);
        assert_eq!(log(&app).ship.world(), log(&reference).ship.world());
        assert!(log(&app).elapsed > elapsed);
    }
    input(&mut app, Some(F8), 1);
    input(&mut app, Some(KeyW), 3);
    assert_ne!(log(&app).ship.world(), before);
    assert!(log(&app).elapsed > elapsed);
}

#[test]
fn solo_flight_creates_an_expedition_only_on_request() {
    if !isolated_saves("crew::solo_flight_creates_an_expedition_only_on_request") {
        return;
    }
    let mut app = offline_flight();
    let name = "solo-crew";
    app.world_mut().resource_mut::<Passport>().home = Some(name.into());
    let personal = journal::path(name);
    let expedition = personal.with_extension("expedition");
    input(&mut app, Some(KeyW), 5);
    for key in [KeyK, KeyK, KeyO, Escape, F5] {
        input(&mut app, Some(key), 1);
    }
    let saved = std::fs::read(&personal).unwrap();
    assert!(!expedition.exists());
    assert!(!personal.with_extension("expedition.bak").exists());

    // Exchange runs before fly, so it sees the open desk on the next frame.
    input(&mut app, Some(F8), 2);
    assert!(expedition.is_file());
    assert_eq!(std::fs::read(&personal).unwrap(), saved);
    std::fs::remove_file(&personal).unwrap();
    assert!(reserved(name));
    std::fs::rename(&expedition, personal.with_extension("expedition.bak")).unwrap();
    assert!(reserved(name));
}

#[test]
fn preview_identity_lasts_until_leaving_sol() {
    let mut app = offline_flight();
    input(&mut app, Some(F8), 2);
    let mut squad = app.world_mut().resource_mut::<squad::Squad>();
    let initial = squad.office.token();
    squad.leave();
    assert_eq!(squad.office.token(), initial);
    app.add_systems(Last, squad::close);
    app.update();
    assert_ne!(
        app.world().resource::<squad::Squad>().office.token(),
        initial
    );
}

#[test]
fn real_ledger_survives_relaunch_and_rejects_stale_or_damaged_files() {
    if !isolated_saves("crew::real_ledger_survives_relaunch_and_rejects_stale_or_damaged_files") {
        return;
    }
    let mut pass = Passport::preview("earth", false);
    pass.home = Some("ledger".into());
    let path = journal::path("ledger").with_extension("expedition");
    let backup = path.with_extension("expedition.bak");
    let open = || {
        let mut office = coop::Office::default();
        office.prepare(&pass);
        office.readout(2, 0, false);
        office
    };
    let mut h = open();
    assert!(h.activate());
    let identity = h.token();
    let mut stale = open();
    assert!(stale.activate());
    h.issue(serde_json::json!({"Economy":{"Trade":{"body":2,"item":0,"n":2,"total":34}}}));
    let bought = h.state();
    assert_eq!(bought["pilots"]["1"]["credits"], 166);
    stale.set_role(2);
    assert!(stale.notice.contains("未覆盖"));
    assert_eq!(open().state(), bought);
    h.set_role(3);
    let saved = open();
    assert_eq!(saved.token(), identity);
    assert_eq!(saved.state(), h.state());
    assert!(backup.is_file());
    std::fs::write(&path, b"truncated").unwrap();
    let mut broken = open();
    assert!(!broken.activate());
    assert_eq!(std::fs::read(&path).unwrap(), b"truncated");
    std::fs::copy(&backup, &path).unwrap();
    let mut restored = open();
    assert_eq!(restored.token(), identity);
    assert_eq!(restored.state(), bought);
    restored.set_role(1);
    assert_eq!(open().my_role(), Some(1));
}
