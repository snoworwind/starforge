//! Exercise the crew-deck controls through the normal window, button and
//! camera systems. The fixture has no backing save file.
use super::*;
use rooms::Station;
use touch::Hit;

fn face(log: &mut Journal, feet: Vec3, target: Vec3) {
    let mut p = log.ship;
    let ray = target - feet - Vec3::Y * 1.55;
    p.yaw += (-ray.x).atan2(-ray.z);
    p.pitch = ray.y.atan2(ray.xz().length());
    boarding::deck::place(log.ship, &mut p, feet.xz(), feet.y);
    log.walker = Some(p);
    assert!(log.valid(), "invalid approach at {feet:?}");
}

// Project the model's actual switch offsets independently of the picker's
// ray construction, so a swapped column, deck axis or bank is detectable.
fn screen(log: &Journal, point: Vec3, size: Vec2) -> Vec2 {
    let p = log.walker.unwrap();
    let eye = boarding::deck::local(log.ship, p) + Vec3::Y * 1.55;
    let look = Quat::from_euler(EulerRot::YXZ, p.yaw - log.ship.yaw, p.pitch, 0.);
    let v = look.inverse() * (point - eye);
    assert!(v.z < 0.);
    let scale = -0.5 / (v.z * 36.5_f32.to_radians().tan());
    Vec2::splat(0.5) + Vec2::new(v.x * size.y / size.x, -v.y) * scale
}

fn terminal(s: Station, key: Option<usize>) -> (Vec3, Vec3) {
    let (q, normal) = s.face();
    let n = Vec3::new(normal.x, 0., normal.y);
    let feet = Vec3::new(q.x, ships::LOWER_DECK, q.y) + n * 1.30;
    let glass = Vec3::new(q.x, -1.27, q.y);
    let p = if let Some(k) = key {
        glass + Vec3::Y.cross(n) * ((k as f32 - 2.) * 0.104) - Vec3::Y * 0.187 + n * 0.017
    } else {
        glass + n * 0.004
    };
    (feet, p)
}

fn cursor(app: &mut App, target: Vec3) {
    let world = app.world_mut();
    let mut query = world.query::<&mut Window>();
    let size = query.single(world).unwrap().size();
    let uv = screen(&world.resource::<Passport>().log, target, size);
    assert!(uv.min_element() > 0. && uv.max_element() < 1., "{uv:?}");
    query
        .single_mut(world)
        .unwrap()
        .set_cursor_position(Some(uv * size));
}

fn press(app: &mut App, key: Option<KeyCode>, frames: usize) {
    type Buttons = ButtonInput<MouseButton>;
    app.world_mut()
        .resource_mut::<Buttons>()
        .press(MouseButton::Left);
    input(app, key, 1);
    app.world_mut().resource_mut::<Buttons>().clear();
    if frames > 1 {
        input(app, key, frames - 1);
    }
    app.world_mut().resource_mut::<Buttons>().reset_all();
    input(app, None, 1);
}

#[test]
fn all_six_screens_and_thirty_keys_match_in_a_banked_dive_and_after_landing() {
    let mut journal = Passport::preview("decks", false).log;
    journal.ship.yaw = 2.31;
    for grounded in [false, true] {
        if grounded {
            land(&mut journal);
        }
        let flight = Flight {
            bank: if grounded { 0. } else { -0.34 },
            ..default()
        };
        let size = if grounded {
            Vec2::new(960., 720.)
        } else {
            Vec2::new(2560., 1080.)
        };
        for s in rooms::STATIONS {
            let (feet, glass) = terminal(s, None);
            face(&mut journal, feet, glass);
            for key in [None, Some(0), Some(1), Some(2), Some(3), Some(4)] {
                let (_, target) = terminal(s, key);
                let uv = screen(&journal, target, size);
                let hit = touch::pick(&journal, &flight, uv, size);
                assert_eq!(hit, Some(Hit::Panel(s, key)));
            }
        }
        for uv in [Vec2::splat(f32::NAN), Vec2::new(1.2, 0.5)] {
            assert_eq!(touch::pick(&journal, &flight, uv, size), None);
        }
    }
}

#[test]
fn direct_alt_and_latched_clicks_control_lamps_without_steering_or_repeating() {
    use bevy::camera::Exposure;
    let mut app = decks();
    app.init_resource::<ButtonInput<MouseButton>>()
        .add_systems(Update, ships::animate.after(fly));
    let (feet, glass) = terminal(Station::Lights, None);
    face(
        &mut app.world_mut().resource_mut::<Passport>().log,
        feet,
        glass,
    );
    let yaw = log(&app).walker.unwrap().yaw;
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
            ships::Spill::Below(100_000., Color::WHITE),
            PointLight::default(),
        ))
        .id();
    let lumens = |app: &App| app.world().get::<PointLight>(lamp).unwrap().intensity;
    press(&mut app, None, 7);
    assert!(app.world().resource::<Flight>().avionics.night);
    assert!((lumens(&app) - 56_000.).abs() < 1.);

    cursor(&mut app, terminal(Station::Lights, Some(2)).1);
    press(&mut app, Some(AltLeft), 2);
    assert!(!app.world().resource::<Flight>().hand.active);
    assert!((lumens(&app) - 2_200.).abs() < 1.);
    input(&mut app, None, 4);
    input(&mut app, Some(KeyC), 1);
    assert!(app.world().resource::<Flight>().hand.active);
    app.world_mut()
        .resource_mut::<AccumulatedMouseMotion>()
        .delta = Vec2::splat(72.);
    cursor(&mut app, terminal(Station::Lights, Some(0)).1);
    press(&mut app, None, 1);
    assert!((lumens(&app) - 100_000.).abs() < 1.);
    cursor(&mut app, terminal(Station::Lights, Some(3)).1);
    press(&mut app, None, 9);
    assert_eq!(log(&app).walker.unwrap().yaw, yaw);
    assert!((app.world().resource::<Flight>().avionics.brightness - 0.9).abs() < 0.001);
    input(&mut app, Some(Escape), 1);
    let flight = app.world().resource::<Flight>();
    assert!(!flight.hand.active && flight.panel == Panel::None);
}

#[test]
fn short_clicks_do_not_move_the_lift_or_take_over_the_helm() {
    let mut app = decks();
    app.init_resource::<ButtonInput<MouseButton>>();
    face(
        &mut app.world_mut().resource_mut::<Passport>().log,
        Vec3::new(0., ships::LOWER_DECK, -12.),
        Vec3::new(-1.17, ships::LOWER_DECK + 1.12, -12.),
    );
    press(&mut app, None, 4);
    assert!(!app.world().resource::<Flight>().boarding.busy());
    press(&mut app, None, 7);
    assert!(app.world().resource::<Flight>().boarding.busy());
    input(&mut app, None, 36);
    assert!(rooms::position(log(&app)).is_none() && log(&app).valid());

    // The head is looking at the starboard seat but the pointer is on
    // the pilot's seat. Its hold must never activate the centre reticle.
    face(
        &mut app.world_mut().resource_mut::<Passport>().log,
        Vec3::new(0.72, ships::UPPER_DECK, -17.),
        Vec3::new(2.02, 5.08, -18.28),
    );
    assert_eq!(boarding::aim(log(&app)), Some(boarding::Place::Starboard));
    cursor(&mut app, Vec3::new(0.28, 5.06, -18.25));
    input(&mut app, Some(KeyC), 1);
    assert_eq!(
        app.world().resource::<Flight>().hand.hover,
        Some(Hit::Pilot)
    );
    press(&mut app, None, 4);
    let flight = app.world().resource::<Flight>();
    assert!(flight.boarding.place().is_none() && !flight.boarding.busy());
    press(&mut app, None, 7);
    input(&mut app, None, 25);
    assert!(log(&app).walker.is_none() && app.world().resource::<Flight>().cockpit);
}

fn complete_rest(app: &mut App) {
    // The stop is an absolute UTC target. Physics advances in bounded
    // batches, including while the pilot is off the bridge.
    for _ in 0..650 {
        if log(app).sim.stop_at.is_none() {
            return;
        }
        input(app, None, 1);
    }
    panic!("rest did not reach requested UTC");
}

#[test]
fn the_upper_bunk_accepts_a_click_rests_once_and_returns_to_the_aisle() {
    let mut app = decks();
    app.init_resource::<ButtonInput<MouseButton>>();
    let feet = Vec3::new(-4.81, ships::LOWER_DECK, -4.31);
    face(
        &mut app.world_mut().resource_mut::<Passport>().log,
        feet,
        Vec3::new(-6.06, -0.64, -4.34),
    );
    press(&mut app, None, 1);
    input(&mut app, Some(KeyW), 32);
    let b = &app.world().resource::<Flight>().boarding;
    assert!(b.settled() && b.place() == Some(boarding::Place::Upper));
    let before = log(&app).utc;
    input(&mut app, Some(KeyR), 22);
    complete_rest(&mut app);
    let elapsed = log(&app).utc - before;
    assert!((10799.9..10802.3).contains(&elapsed), "{elapsed}");
    assert_eq!(log(&app).orbital, 0);
    input(&mut app, Some(KeyE), 1);
    input(&mut app, None, 32);
    assert!(app.world().resource::<Flight>().boarding.place().is_none());
    assert!(rooms::position(log(&app)).unwrap().distance(feet.xz()) < 0.001);
    assert!(log(&app).valid());
}

#[test]
fn physical_keys_cancel_probes_file_channels_separately_and_route_power() {
    use Station::*;
    let mut app = decks();
    app.init_resource::<ButtonInput<MouseButton>>();
    let tap = |app: &mut App, station, key| {
        let (feet, point) = terminal(station, Some(key));
        face(
            &mut app.world_mut().resource_mut::<Passport>().log,
            feet,
            point,
        );
        press(app, None, 1);
        assert_eq!(
            app.world().resource::<Flight>().hand.hover,
            Some(Hit::Panel(station, Some(key)))
        );
    };
    tap(&mut app, ProbeBay, 4);
    tap(&mut app, ProbeBay, 3);
    input(&mut app, None, 130);
    assert_eq!(log(&app).orbital, 0);
    tap(&mut app, ProbeBay, 4);
    tap(&mut app, Bunk, 0);
    complete_rest(&mut app);
    assert_eq!(log(&app).orbital, 1 << 2);
    app.world_mut().resource_mut::<Passport>().log.samples = 1 << 2;
    tap(&mut app, Archive, 0);
    assert_eq!(log(&app).cabin.observations, 1 << 2);
    assert_eq!(log(&app).cabin.specimens, 0);
    tap(&mut app, Archive, 1);
    assert_eq!(log(&app).cabin.specimens, 1 << 2);

    tap(&mut app, Reactor, 2);
    tap(&mut app, Booster, 1);
    tap(&mut app, Booster, 2);
    let flight = app.world().resource::<Flight>();
    assert_eq!(flight.avionics.limit, 0.25);
    assert!((rooms::thrust(log(&app), flight) - 0.45 * 1.25).abs() < 0.001);
    assert!(log(&app).valid());
}

#[test]
fn observation_preview_uses_a_walkable_aisle_and_the_actual_planet_limb() {
    let pass = Passport::preview("window", false);
    let log = &pass.log;
    assert!(pass.home.is_none() && log.valid() && boarding::inside(log));
    let (camera, fov) = boarding::camera(log, &Flight::default(), Transform::IDENTITY, 73.);
    let radius = BODIES[log.ship.body].radius;
    let horizon = -(radius / (radius + log.ship.altitude)).acos() as f32;
    let pitch = camera.forward().y.asin();
    assert!(horizon < pitch && horizon > pitch - fov.to_radians() * 0.5);
    let left = Quat::from_rotation_y(log.ship.yaw) * Vec3::NEG_X;
    assert!(camera.forward().dot(left) > 0.97);
    assert!(rooms::position(log).unwrap().x < -5.);
}

#[test]
fn observation_preview_preserves_utc_and_keeps_the_port_limb_lit() {
    for month in 0..12 {
        for hour in 0..24 {
            let mut log = Journal::new(2);
            let utc = 1_735_689_600. + f64::from(month * 30 * 24 + hour) * 3600.;
            log.utc = utc;
            rooms::window_preview(&mut log);
            assert_eq!(log.utc, utc);
            assert!(log.valid() && boarding::inside(&log));
            let sun = nav::sun(2, utc);
            let angle = (log.ship.radius() / (log.ship.radius() + log.ship.altitude)).acos();
            let tangent = log.ship.up * angle.cos() - log.ship.east * angle.sin();
            assert!(sun.dot(tangent) > 0.71);
            assert!(sun.dot(log.ship.up) > 0.58);
        }
    }
}
