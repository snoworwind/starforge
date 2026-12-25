//! Native screenshots from a disposable world. The field portrait is a
//! staged encounter with live game rigs, not a pre-rendered menu preview.

use crate::{
    GameState,
    char::{NpcArt, spawn_villager},
    creatures::Creature,
    player::Player,
    schedule::GameSet,
    space::{FlightMode, ShipState, SpaceGame},
    ui::{Panel, UiState},
};
use bevy::{
    prelude::*,
    render::view::screenshot::{Screenshot, save_to_disk},
};
use std::{path::PathBuf, time::Duration};

#[derive(Resource)]
pub(crate) struct Tour {
    dir: PathBuf,
    frame: u32,
    clearing: Option<Vec3>,
    record: bool,
}
impl Tour {
    pub fn install(app: &mut App, dir: PathBuf) -> std::io::Result<()> {
        std::fs::create_dir_all(&dir)?;
        let record = std::env::var_os("STARFORGE_TOUR_MOTION").is_some();
        if record {
            std::fs::create_dir_all(dir.join("motion"))?;
        }
        app.insert_resource(Self {
            dir,
            frame: 0,
            clearing: None,
            record,
        })
        // Decouple animation sampling from GPU and file-system speed.
        .insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(
            Duration::from_secs_f64(1.0 / 12.0),
        ));
        if std::env::var_os("STARFORGE_TOUR_FLIGHT").is_some() {
            app.add_systems(
                Update,
                flight_input
                    .in_set(GameSet::LateLook)
                    .before(GameSet::LateSpaceInput)
                    .run_if(in_state(GameState::Playing)),
            )
            .add_systems(
                Update,
                flight_portrait
                    .in_set(GameSet::CameraFx)
                    .after(crate::photo::photo_camera_system)
                    .after(crate::camera_fx::camera_shake_system)
                    .run_if(in_state(GameState::Playing)),
            )
            .add_systems(Last, flight_capture.run_if(in_state(GameState::Playing)));
            return Ok(());
        }
        if std::env::var_os("STARFORGE_TOUR_COCKPIT").is_some() {
            app.add_systems(
                Update,
                cockpit_input
                    .before(crate::space::ship_cam_input_system)
                    .in_set(GameSet::LateSpaceInput)
                    .run_if(in_state(GameState::Playing)),
            )
            .add_systems(Last, cockpit_capture.run_if(in_state(GameState::Playing)));
            return Ok(());
        }
        app.add_systems(
            Update,
            frame_camera
                .in_set(GameSet::CameraFx)
                .after(crate::photo::photo_camera_system)
                .after(crate::camera_fx::camera_shake_system)
                .run_if(in_state(GameState::Playing)),
        )
        .add_systems(Last, capture.run_if(in_state(GameState::Playing)));
        Ok(())
    }
}

// Search for a real patch of dry ground. Never flatten terrain to place actors.
fn clearing(world: &crate::world::World, start: Vec3) -> Option<Vec3> {
    let x0 = start.x.floor() as i32;
    let z0 = start.z.floor() as i32;
    let mut fallback = None;
    for r in 11..=32 {
        for x in x0 - r..=x0 + r {
            for z in [z0 - r, z0 + r] {
                let Some(y) = world.creature_ground_at(x, z) else {
                    continue;
                };
                if (-3..=3).all(|dx| {
                    (-4..=1).all(|dz| {
                        let Some(gy) = world.creature_ground_at(x + dx, z + dz) else {
                            return false;
                        };
                        if dz == 0 {
                            gy == y
                        } else {
                            (gy - y).abs() <= 1
                        }
                    })
                }) {
                    let patch = Vec3::new(x as f32 + 0.5, y as f32 + 1.0, z as f32 + 0.5);
                    fallback.get_or_insert(patch);
                    // Keep flowers and higher foreground blocks out of the
                    // line of sight, including both sides of the strider.
                    if (-2..=2).all(|dx| {
                        (-4..=0).all(|dz| world.get(x + dx, y + 1, z + dz) == crate::data::ids::AIR)
                    }) {
                        return Some(patch);
                    }
                }
            }
        }
    }
    fallback
}

fn frame_camera(
    tour: Res<Tour>,
    game: Res<SpaceGame>,
    mut camera: Query<(&mut Transform, &mut Projection), With<Camera3d>>,
) {
    let target = game.ship_pos.as_vec3();
    let (eye, focus, fov) = match tour.frame {
        0..=20 => (
            target + Vec3::new(11., 9., -15.),
            target + Vec3::new(-4., -2., 7.),
            59.0_f32,
        ),
        21..=40 => (
            target + Vec3::new(5.6, 3.6, -6.6),
            target - Vec3::Y * 0.35,
            46.0,
        ),
        41..=80 => {
            let Some(c) = tour.clearing else { return };
            (c + Vec3::new(0., 2.18, -4.0), c + Vec3::Y * 0.94, 45.0)
        }
        _ => return,
    };
    if let Ok((mut tf, mut projection)) = camera.single_mut() {
        *tf = Transform::from_translation(eye).looking_at(focus, Vec3::Y);
        if let Projection::Perspective(p) = &mut *projection {
            p.fov = fov.to_radians();
        }
    }
}

fn capture(
    mut tour: ResMut<Tour>,
    mut commands: Commands,
    mut panel: ResMut<UiState>,
    mut player: Query<&mut Player>,
    mut ship: ResMut<ShipState>,
    game: Res<SpaceGame>,
    mut mode: ResMut<FlightMode>,
    mut exit: MessageWriter<AppExit>,
    world: Res<crate::world::World>,
    art: Res<NpcArt>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut animals: Query<(&mut Creature, &mut Transform)>,
    mut day: ResMut<crate::daynight::DayTime>,
) {
    tour.frame += 1;
    let mut f = tour.frame;
    if f == 1 {
        day.0 = 0.38;
        tour.clearing = clearing(&world, game.ship_pos.as_vec3());
        info!(
            "Tour at {:?}, field portrait {:?}",
            game.ship_pos, tour.clearing
        );
    }
    if f == 40
        && let Some(c) = tour.clearing
    {
        // Village seeds 2 and 3 are an engineer and a botanist. They
        // approach the player's gaze at different times as in normal play.
        for (i, (seed, yaw)) in [(2, 0.31), (3, -1.75)].into_iter().enumerate() {
            let mut appearance = crate::save::Appearance::random(683 + i as u32);
            appearance.helmet = i == 0;
            appearance.hair_style = ["short", "pony"][i].into();
            appearance.suit = ["#247189", "#c85c39"][i].into();
            spawn_villager(
                &mut commands,
                &art,
                &mut meshes,
                &appearance,
                c + Vec3::X * (1.86 - i as f32 * 1.38),
                std::f32::consts::PI + yaw,
                seed,
            );
        }
        if let Ok(mut p) = player.single_mut() {
            p.pos = (c - Vec3::Z * 4.0 + Vec3::Y).as_dvec3();
            p.vel = Vec3::ZERO;
            p.yaw = std::f32::consts::PI;
        }
        if let Some((mut animal, mut tf)) = animals
            .iter_mut()
            .find(|(a, _)| a.kind == "strider" && !a.fading)
        {
            let pos = c - Vec3::X * 1.42;
            animal.home = pos;
            animal.dir = Vec3::new(0.72, 0., -0.69).normalize();
            animal.vel = Vec3::ZERO;
            animal.ai_t = 9.;
            animal.walking = false;
            tf.translation = pos;
            tf.rotation = Quat::from_rotation_y(animal.dir.x.atan2(animal.dir.z));
        }
    }
    // A still run skips the remainder of the motion take.
    if f == 51 && !tour.record {
        tour.frame = 81;
        f = 81;
    }
    let name = match f {
        20 => "ground",
        // Let all eight subpixel positions contribute after the camera cut.
        30 => "lander",
        31 => {
            panel.panel = Panel::Inventory;
            return;
        }
        33 => "inventory",
        34 => {
            panel.panel = Panel::Frontier;
            panel.frontier_tab = 4;
            return;
        }
        36 => "relay",
        37 => {
            panel.frontier_tab = 0;
            return;
        }
        39 => "guild",
        40 => {
            panel.close_panel();
            return;
        }
        45..=80 if tour.record => {
            let path = tour.dir.join(format!("motion/{:03}.png", f - 45));
            commands
                .spawn(Screenshot::primary_window())
                .observe(save_to_disk(path));
            return;
        }
        49 if tour.clearing.is_some() => "encounter",
        81 => {
            let home = &game.galaxy.planets[0];
            ship.pos = (Vec3::from(home.pos)
                + Vec3::new(0.9, 0.1, 0.4).normalize() * (home.radius + 400.))
                .as_dvec3();
            ship.yaw = 0.69;
            ship.pitch = -0.065;
            ship.speed = 20.;
            *mode = FlightMode::Space;
            return;
        }
        103 => "orbit",
        111 => {
            exit.write(AppExit::Success);
            return;
        }
        _ => return,
    };
    let path = tour.dir.join(format!("{name}.png"));
    commands
        .spawn(Screenshot::primary_window())
        .observe(save_to_disk(path));
}

// Exercise the real boarding controls and cameras in the disposable tour world.
fn boarding_frame(frame: u32) -> u32 {
    match frame {
        26..=43 => 0,
        44..=176 => frame - 18,
        _ => frame,
    }
}
fn cockpit_input(
    mut tour: ResMut<Tour>,
    mut motion: ResMut<bevy::input::mouse::AccumulatedMouseMotion>,
    settings: Option<Res<crate::save::Settings>>,
    mut keys: ResMut<ButtonInput<KeyCode>>,
    mut player: Query<&mut Player>,
    mut game: ResMut<SpaceGame>,
    mut quests: ResMut<crate::quests::Quests>,
    mut day: ResMut<crate::daynight::DayTime>,
) {
    tour.frame += 1;
    match boarding_frame(tour.frame) {
        1 => {
            day.0 = 0.38;
            quests.flags.insert("shipRepaired".into(), true);
            game.fuel_loaded = 1;
            if let Ok(mut p) = player.single_mut() {
                p.pos = game.ship_pos + bevy::math::DVec3::new(-3.1, -1.25, 5.2);
                p.yaw = -0.54;
                p.pitch = -0.064;
            }
        }
        6 => {
            if let Ok(mut p) = player.single_mut() {
                p.pos = game.ship_pos + bevy::math::DVec3::new(0.44, -1.25, 3.82);
                p.yaw = 0.23;
                p.pitch = -0.19;
            }
            keys.press(KeyCode::KeyE);
        }
        55 | 71 | 107 => keys.press(KeyCode::KeyE),
        7 | 56 | 72 | 108 => keys.release(KeyCode::KeyE),
        20 | 32 | 45 | 87 | 121 => keys.press(KeyCode::KeyW),
        30 | 40 | 54 | 106 | 145 => keys.release(KeyCode::KeyW),
        67 | 69 => keys.press(KeyCode::KeyF),
        68 | 70 => keys.release(KeyCode::KeyF),
        _ => {}
    }
    // Simulate turning in place, at the user's configured mouse sensitivity.
    let turn = match boarding_frame(tour.frame) {
        31 => -0.23,
        40 => 1.54,
        42 => -3.08,
        44 => 1.54,
        82 => std::f32::consts::PI - 0.64,
        _ => 0.,
    };
    motion.delta =
        Vec2::new(-turn, 0.) / (0.0035 * crate::player::effective_mouse_sens(settings.as_deref()));
}
fn cockpit_capture(
    tour: Res<Tour>,
    mut commands: Commands,
    mut exit: MessageWriter<AppExit>,
    mode: Res<FlightMode>,
    ship: Res<ShipState>,
) {
    let name = match boarding_frame(tour.frame) {
        4 => "stern",
        12 => "boarding",
        19 => "ramp",
        27 => "threshold",
        110 => "departing",
        129 => "descent",
        31 => "aisle",
        41 => "navigation",
        43 => "garden",
        54 => "chair",
        66 => "pilot",
        68 => "exterior",
        74 => "rise",
        85 => "airlock",
        152 => "exit",
        158 => {
            exit.write(AppExit::Success);
            return;
        }
        _ => return,
    };
    eprintln!("cockpit tour {name} {:?} {:?}", *mode, ship.deck);
    commands
        .spawn(Screenshot::primary_window())
        .observe(save_to_disk(tour.dir.join(format!("{name}.png"))));
}

// Stage two flight starts in the disposable tour world. All seat transitions
// and deck movement go through the normal input systems and gameplay camera.
fn flight_input(
    mut tour: ResMut<Tour>,
    mut keys: ResMut<ButtonInput<KeyCode>>,
    mut motion: ResMut<bevy::input::mouse::AccumulatedMouseMotion>,
    settings: Res<crate::save::Settings>,
    mut ship: ResMut<ShipState>,
    mut game: ResMut<SpaceGame>,
    mut view: ResMut<crate::space::ShipCam>,
    mut mode: ResMut<FlightMode>,
    mut day: ResMut<crate::daynight::DayTime>,
    mut quests: ResMut<crate::quests::Quests>,
) {
    tour.frame += 1;
    let f = tour.frame;
    let mut look = Vec2::ZERO;
    match f {
        1 => {
            day.0 = 0.38;
            quests.flags.insert("shipRepaired".into(), true);
        }
        12 => {
            ship.pos = game.ship_pos + bevy::math::DVec3::Y * 46.;
            ship.yaw = 0.22;
            ship.pitch = -0.28;
            ship.speed = 27.;
            ship.engine_on = true;
            ship.gear_down = false;
            ship.gear_extension = 0.;
            view.third = false;
            *mode = FlightMode::Atmo;
        }
        59 => {
            let home = &game.galaxy.planets[0];
            ship.pos = (Vec3::from(home.pos)
                + Vec3::new(0.9, 0.1, 0.4).normalize() * (home.radius + 480.))
                .as_dvec3();
            ship.yaw = 0.77;
            ship.pitch = -0.09;
            ship.speed = 42.;
            game.dock_cd = 30.;
            view.third = false;
            *mode = FlightMode::Space;
        }
        18 | 68 => keys.press(KeyCode::KeyE),
        19 | 69 => keys.release(KeyCode::KeyE),
        29 | 79 => {
            look = Vec2::new(-0.64, 0.12);
            keys.press(KeyCode::KeyS);
            keys.press(KeyCode::KeyA);
        }
        34 | 84 => keys.release(KeyCode::KeyA),
        42 => {
            keys.release(KeyCode::KeyS);
            look.x = 1.52;
        }
        45 => look.x = -3.04,
        48 => {
            look.x = 1.52;
            keys.press(KeyCode::KeyS);
        }
        54 | 98 => keys.release(KeyCode::KeyS),
        101 => look.x = std::f32::consts::PI,
        _ => {}
    }
    if f == 59 {
        // Start the independent orbital leg at the controls.
        ship.deck = None;
    }
    motion.delta = -look / (0.0035 * crate::player::effective_mouse_sens(Some(&settings)));
}
fn flight_portrait(
    tour: Res<Tour>,
    ship: Res<ShipState>,
    mut camera: Query<(&mut Transform, &mut Projection), With<Camera3d>>,
) {
    let offset = match tour.frame {
        1..=6 => Vec3::new(6.9, 4.25, -8.2),
        7..=11 => Vec3::new(-6.1, 3.45, 8.3),
        _ => return,
    };
    let target = ship.pos.as_vec3();
    if let Ok((mut tf, mut proj)) = camera.single_mut() {
        *tf = Transform::from_translation(target + Quat::from_rotation_y(ship.yaw) * offset)
            .looking_at(target, Vec3::Y);
        if let Projection::Perspective(p) = &mut *proj {
            p.fov = 39_f32.to_radians();
        }
    }
}
fn flight_capture(
    tour: Res<Tour>,
    ship: Res<ShipState>,
    mode: Res<FlightMode>,
    mut commands: Commands,
    mut exit: MessageWriter<AppExit>,
) {
    let name = match tour.frame {
        5 => "01-bow",
        10 => "02-stern",
        16 => "03-atmo",
        22 => "04-rise",
        28 => "05-hover",
        40 => "06-aisle",
        44 => "07-navigation",
        47 => "08-garden",
        57 => "09-cabin",
        66 => "10-orbit",
        72 => "11-stand",
        78 => "12-cruise",
        91 => "13-walk",
        100 => "14-bridge",
        104 => "15-airlock",
        109 => {
            exit.write(AppExit::Success);
            return;
        }
        _ => return,
    };
    eprintln!(
        "Flight {name} mode={mode:?} speed={:.2} pos={:?} deck={:?}",
        ship.speed, ship.pos, ship.deck
    );
    commands
        .spawn(Screenshot::primary_window())
        .observe(save_to_disk(tour.dir.join(format!("{name}.png"))));
}
