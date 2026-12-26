//! Opt-in round trip in the running game. Put a test ship in orbit, then
//! exercise both controls, the normal flight systems and the save boundary.
use super::*;
use crate::space::{FlightMode, ShipState, SpaceGame};
use bevy::window::PrimaryWindow;

pub(crate) fn prepare(opts: &crate::app::LaunchOptions) -> bool {
    if opts.smoke
        || opts.voyage.is_some()
        || opts.capture_tour.is_some()
        || opts.capture_descent.is_some()
        || opts.playtest.is_some()
        || opts.visual_qa.is_some()
        || std::env::var("STARFORGE_SAVES_DIR").map_or(true, |d| d.trim().is_empty())
    {
        return false;
    }
    let root = crate::save::saves_dir();
    std::fs::create_dir_all(&root).is_ok()
        && std::fs::read_dir(root).is_ok_and(|mut entries| entries.next().is_none())
}

#[derive(Resource, Default)]
struct Check {
    pixel: u32,
    sol: u32,
    assets_ready: bool,
    returned: u32,
    home: Option<DVec3>,
}

pub(crate) fn install(app: &mut App) {
    app.init_resource::<Check>()
        .add_systems(
            Update,
            pixel
                .in_set(GameSet::LateLook)
                .run_if(in_state(GameState::Playing)),
        )
        .add_systems(
            Update,
            checkpoint
                .in_set(GameSet::FrontierProgress)
                .after(gate::pixel)
                .run_if(in_state(GameState::Playing)),
        )
        .add_systems(
            Update,
            solar
                .after(scene::arrive)
                .before(fly)
                .run_if(in_state(GameState::Voyage)),
        );
}

fn checkpoint(mut test: ResMut<Check>, gate: Res<Crossing>, ship: Res<ShipState>) {
    if gate.pending {
        test.home = Some(ship.pos);
        println!("GATE_CHECK crossing");
    }
}

fn pixel(
    mut test: ResMut<Check>,
    mut keys: ResMut<ButtonInput<KeyCode>>,
    mut mode: ResMut<FlightMode>,
    mut ship: ResMut<ShipState>,
    mut game: ResMut<SpaceGame>,
    mut ui: ResMut<crate::ui::UiState>,
    mut window: Single<&mut Window, With<PrimaryWindow>>,
    mut exit: MessageWriter<AppExit>,
) {
    window.focused = true;
    if test.sol != 0 {
        keys.release(KeyCode::KeyW);
        let home = test.home.expect("source checkpoint");
        assert_eq!(*mode, FlightMode::Space);
        assert!(home.distance(ship.pos) < 0.1, "lost source position");
        test.returned += 1;
        if test.returned == 4 {
            let log = journal::read(&journal::path("smoke"))
                .unwrap()
                .expect("Sol save");
            assert!(log.elapsed > 0. && log.ship.body == 2);
            println!(
                "GATE_CHECK_OK restored pixel flight, Sol elapsed={}",
                log.elapsed
            );
            exit.write(AppExit::Success);
        }
        return;
    }
    test.pixel += 1;
    match test.pixel {
        1 => {
            let planet = &game.galaxy.planets[0];
            ship.pos = (Vec3::from(planet.pos) + Vec3::X * (planet.radius + 1500.)).as_dvec3();
            ship.speed = 0.;
            ship.yaw = 0.;
            ship.pitch = 0.;
            ship.engine_on = true;
            game.dock_cd = 30.;
            *mode = FlightMode::Space;
            println!("GATE_CHECK pixel space");
        }
        4 => {
            ui.close_panel();
            keys.press(KeyCode::KeyI);
            println!("GATE_CHECK open pixel wormhole");
        }
        5 => keys.release(KeyCode::KeyI),
        9..=3600 => keys.press(KeyCode::KeyW),
        3601 => panic!("pixel gate did not commit the source checkpoint"),
        _ => {}
    }
}

fn solar(
    mut test: ResMut<Check>,
    f: Res<Flight>,
    pass: Res<Passport>,
    mut keys: ResMut<ButtonInput<KeyCode>>,
    mut window: Single<&mut Window, With<PrimaryWindow>>,
) {
    window.focused = true;
    if let Some(a) = &f.arrival {
        keys.release(KeyCode::KeyW);
        test.assets_ready |= a.submitted.is_some();
        return;
    }
    test.sol += 1;
    match test.sol {
        1 => {
            assert!(
                test.assets_ready,
                "Sol arrival timed out waiting for assets"
            );
            assert_eq!(pass.home.as_deref(), Some("smoke"));
            assert_eq!(pass.log.ship.body, 2);
            println!("GATE_CHECK Sol ready");
        }
        4 => {
            keys.press(KeyCode::KeyI);
            println!("GATE_CHECK open return wormhole");
        }
        5 => keys.release(KeyCode::KeyI),
        9..=3600 => keys.press(KeyCode::KeyW),
        3601 => panic!("Sol gate did not initiate return"),
        _ => {}
    }
}
