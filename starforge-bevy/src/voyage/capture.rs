//! Record a disposable flight with the game's normal L-key flight controller.
//! Clock time is independent of rasterization, window focus and disk latency.
use super::*;
use bevy::render::view::screenshot::{Screenshot, ScreenshotCaptured};
use std::{fs, io::Write, path::PathBuf, time::Duration};

const FPS: u32 = 16;
const LEAD: u32 = FPS;
const TAIL: u32 = 2 * FPS;

#[derive(Resource)]
pub(super) struct Reel {
    dir: PathBuf,
    submitted: u32,
    written: u32,
    end: Option<u32>,
    drain: u32,
}

pub(crate) fn install(app: &mut App, dir: PathBuf) -> std::io::Result<()> {
    // Never mix stale frames into a new take or touch a user's journey.
    fs::create_dir_all(&dir)?;
    if dir.read_dir()?.next().is_some() {
        return Err(std::io::Error::other("capture directory must be empty"));
    }
    let mut pass = Passport::preview("earth", false);
    pass.log.ship = sites::orbit(2, sites::CORSICA);
    pass.log.ship.yaw = super::sites::COAST_YAW;
    app.insert_resource(pass)
        .insert_resource(Reel {
            dir,
            submitted: 0,
            written: 0,
            end: None,
            drain: 0,
        })
        .insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(
            Duration::from_secs_f64(1. / f64::from(FPS)),
        ))
        .add_systems(PostStartup, |mut next: ResMut<NextState<GameState>>| {
            next.set(GameState::Voyage);
        })
        .add_systems(
            Update,
            direct
                .after(scene::arrive)
                .before(fly)
                .run_if(in_state(GameState::Voyage)),
        )
        .add_systems(Last, record.run_if(in_state(GameState::Voyage)));
    Ok(())
}

fn direct(reel: Res<Reel>, pass: Res<Passport>, mut f: ResMut<Flight>) {
    if f.arrival.is_some() {
        return;
    }
    if reel.submitted == LEAD {
        f.set_course(Course::Descent {
            from: pass.log.ship,
        });
    }
    // Move the existing orbit camera continuously, from the starboard
    // quarter through the engine view to the seaward side of the landing.
    let t = f64::from(reel.submitted) / f64::from(FPS);
    let descent = Course::Descent {
        from: sites::orbit(2, sites::CORSICA),
    };
    let turn = ease(((t - 0.25) / f64::from(descent.duration())).clamp(0., 1.)) as f32;
    f.inspecting = true;
    f.boom = Vec2::new(0.93 - 1.69 * turn, 0.36 + turn * (0.55 - 0.67 * turn));
    f.zoom = 0.06 - 0.14 * turn;
    // The first exposed frame must already have the inspection FOV.
    f.settle_lens(1.);
    if reel.submitted < LEAD {
        f.notice.clear();
    }
}

fn record(
    mut commands: Commands,
    f: Res<Flight>,
    pass: Res<Passport>,
    mut reel: ResMut<Reel>,
    mut exit: MessageWriter<AppExit>,
) {
    if f.arrival.is_some() {
        return;
    }
    let n = reel.submitted;
    if pass.log.mode == Mode::Landed {
        reel.end.get_or_insert(n + TAIL);
    }
    if reel.end.is_some_and(|end| n >= end) {
        if reel.written == n {
            println!("DESCENT_OK frames={n} fps={FPS}");
            exit.write(AppExit::Success);
        } else {
            reel.drain += 1;
            if reel.drain > 180 {
                eprintln!("Screenshot readback stalled at {} of {n}", reel.written);
                exit.write(AppExit::error());
            }
        }
        return;
    }
    let duration = Course::Descent {
        from: sites::orbit(2, sites::CORSICA),
    }
    .duration();
    if n > LEAD + FPS * (duration.ceil() as u32 + 10) {
        eprintln!("Descent did not reach touchdown");
        exit.write(AppExit::error());
        return;
    }
    let path = reel.dir.join(format!("{n:04}.ppm"));
    let ship = pass.log.ship;
    println!(
        "DESCENT frame={n} altitude_m={:.3} mode={:?}",
        ship.altitude, pass.log.mode
    );
    reel.submitted += 1;
    commands.spawn(Screenshot::primary_window()).observe(
        move |shot: On<ScreenshotCaptured>,
              mut reel: ResMut<Reel>,
              mut exit: MessageWriter<AppExit>| {
            let save = || -> std::io::Result<()> {
                let rgb = shot
                    .image
                    .clone()
                    .try_into_dynamic()
                    .map_err(|_| std::io::Error::other("unsupported capture format"))?
                    .into_rgb8();
                let mut out = fs::File::create_new(&path)?;
                write!(out, "P6\n{} {}\n255\n", rgb.width(), rgb.height())?;
                out.write_all(rgb.as_raw())
            };
            match save() {
                Ok(()) => reel.written += 1,
                Err(e) => {
                    eprintln!("Could not save frame {n}: {e}");
                    exit.write(AppExit::error());
                }
            }
        },
    );
}

#[derive(Resource)]
struct Shot {
    next: std::collections::VecDeque<(PathBuf, String)>,
    path: PathBuf,
    cockpit: bool,
    planet_map: bool,
    hands: bool,
    drive_view: Option<usize>,
    wait: u32,
    taken: bool,
    done: bool,
    drain: u32,
}

pub(super) fn snapshot(app: &mut App, path: PathBuf, cockpit: bool) {
    // Optional flight-test roll. Reuse a single renderer and asset cache.
    // The input directory contains real journals from dynamics::tests.
    let mut next = std::collections::VecDeque::new();
    if let Some(folder) = std::env::var_os("STARFORGE_FLIGHT_SERIES") {
        let list: &[&str] = if std::env::var_os("STARFORGE_STATION_SERIES").is_some() {
            &[
                "computer", "planner", "entry", "approach", "docked", "airlock", "gallery",
            ]
        } else {
            &[
                "computer", "cockpit", "ascent", "transfer", "entry", "landing",
            ]
        };
        for &name in list {
            let recording = match name {
                "computer" | "cockpit" | "planner" => "orbit",
                "airlock" | "gallery" => "docked",
                _ => name,
            };
            next.push_back((
                PathBuf::from(&folder).join(format!("{recording}.json")),
                name.to_owned(),
            ));
        }
    }
    app.insert_resource(Shot {
        next,
        path,
        cockpit,
        hands: std::env::var_os("STARFORGE_HANDS").is_some() && cockpit,
        drive_view: std::env::var_os("STARFORGE_DRIVE_SERIES")
            .or_else(|| std::env::var_os("STARFORGE_AFCS_SERIES"))
            .map(|_| 0),
        planet_map: std::env::var("STARFORGE_VOYAGE_MAP").is_ok_and(|v| v == "1"),
        wait: 0,
        taken: false,
        done: false,
        drain: 0,
    })
    .add_systems(Last, take_shot.run_if(in_state(GameState::Voyage)));
}

fn take_shot(
    mut commands: Commands,
    mut f: ResMut<Flight>,
    mut shot: ResMut<Shot>,
    windows: Query<&Window>,
    mut pass: ResMut<Passport>,
    mut exit: MessageWriter<AppExit>,
) {
    if shot.cockpit && !f.cockpit {
        f.cockpit = true;
    }
    if f.arrival.is_some() {
        return;
    }
    // Orbit the live ship without reloading or forcing its drive state.
    if let Some(index) = shot.drive_view {
        const VIEWS: [(&str, f32, f32, f32); 4] = [
            ("stern", 0., 0.14, 0.16),
            ("quarter", 0.74, 0.20, 0.32),
            ("profile", 1.47, 0.12, 0.23),
            ("above", -0.55, 0.57, 0.49),
        ];
        let afcs = std::env::var_os("STARFORGE_AFCS_SERIES").is_some();
        let views = if afcs {
            [
                ("dashboard", 0., 0., 0.),
                ("nodes", 0., 0., 0.),
                ("clock", 0., 0., 0.),
                ("pilot", 0., 0., 0.),
            ]
        } else if shot.hands {
            [
                ("grip", 0., -1.35, 0.),
                ("turn", 0., -1.35, 0.),
                ("press", 0., -0.95, 0.),
                ("switch", 0.61, -0.98, 0.),
            ]
        } else if shot.cockpit {
            [
                ("forward", 0., 0., 0.),
                ("panel", 0., -0.73, 0.),
                ("lap", 0., -1.43, 0.),
                ("side", 0.95, -1.08, 0.),
            ]
        } else {
            VIEWS
        };
        let i = index + usize::from(shot.done);
        if shot.done {
            println!("SHOT_OK {}", shot.path.display());
            if i >= VIEWS.len() {
                exit.write(AppExit::Success);
                return;
            }
            shot.drive_view = Some(i);
            shot.path.set_file_name(format!("{}.png", views[i].0));
            shot.wait = 4;
            shot.drain = 0;
            shot.done = false;
            shot.taken = false;
        }
        let (_, yaw, pitch, zoom) = views[i];
        if afcs {
            f.panel = Panel::Afcs;
            f.target = 4;
            f.afcs_ui.tab = [0, 1, 4, 3][i];
        }
        if shot.cockpit {
            f.head = Vec2::new(yaw, pitch);
            let mut keys = ButtonInput::default();
            if shot.hands {
                // Hold a reproducible frame of the real linkage for the
                // asynchronous renderer without changing the flight state.
                f.hotas.sample = Some(match i {
                    0 => (Vec3::ZERO, None),
                    1 => (Vec3::new(1., 1., -0.85), None),
                    2 => (Vec3::new(0.5, 0., 0.), Some((super::console::AP, 0.36))),
                    _ => (Vec3::ZERO, Some((14, 0.36))),
                });
            } else if i == 1 {
                keys.press(KeyCode::AltLeft);
            }
            if let Some(window) = windows.iter().next() {
                f.helm.update(&keys, None, None, 0., window.size(), 0.15);
            }
        } else {
            f.boom = Vec2::new(yaw, pitch);
            f.zoom = zoom;
        }
        f.afcs_ui.pro = true;
    }
    if shot.done {
        println!("SHOT_OK {}", shot.path.display());
        if let Some((file, name)) = shot.next.pop_front() {
            let entry = name == "entry";
            let log = if entry {
                Passport::preview("entry", false).log
            } else {
                let Ok(Some(log)) = journal::read(&file) else {
                    eprintln!("Invalid checkpoint {}", file.display());
                    exit.write(AppExit::error());
                    return;
                };
                log
            };
            if log.sim.vehicle.variant != pass.variant {
                exit.write(AppExit::error());
                return;
            }
            let reload = pass.log.ship.body != log.ship.body;
            pass.log = log;
            pass.log.sim.warp = 0;
            pass.log.sim.auto_warp = false;
            *f = Flight {
                target: if name == "landing" { 2 } else { 3 },
                boom: Vec2::new(0., if name == "ascent" { 0.54 } else { 0.235 }),
                arrival: reload.then(scene::Arrival::default),
                ..default()
            };
            if entry {
                aero::set_cruise(&pass.log, &mut f)
            }
            dynamics::restore_readings(&pass.log, &mut f);
            f.afcs_ui.pro = true;
            match name.as_str() {
                "computer" => f.panel = Panel::Afcs,
                "planner" => {
                    f.panel = Panel::Afcs;
                    f.afcs_ui.tab = 2;
                    f.target = 5;
                    hud::assist_preview(&mut f);
                }
                "approach" => {
                    f.boom = Vec2::new(0.18, 0.21);
                    f.zoom = 0.56;
                }
                "airlock" => {
                    dock::enter(&pass.log, &mut f);
                }
                "gallery" => dock::tour(&mut pass.log, &mut f),
                _ => (),
            }
            shot.cockpit = name == "cockpit";
            f.cockpit = shot.cockpit;
            shot.path.set_file_name(format!("{name}.png"));
            shot.wait = 1;
            shot.drain = 0;
            shot.done = false;
            shot.taken = false;
            return;
        }
        exit.write(AppExit::Success);
        return;
    }
    if shot.taken {
        shot.drain += 1;
        if shot.drain > 180 {
            eprintln!("Snapshot readback stalled");
            exit.write(AppExit::error());
        }
        return;
    }
    if shot.wait == 0
        && let Ok(page) = std::env::var("STARFORGE_AFCS_TAB")
    {
        f.afcs_ui.pro = true;
        f.target = 3;
        if let Ok(index) = page.parse::<usize>()
            && index < 5
        {
            f.panel = Panel::Afcs;
            f.afcs_ui.tab = index;
        }
    }
    if shot.planet_map && shot.wait == 0 {
        f.panel = Panel::Planet;
    }
    // Headless X servers may never focus the disposable preview. Run the
    // same physics clock with neutral controls while the live pilot is paused.
    if f.afcs_ui.pro && !windows.iter().any(|w| w.focused && w.visible) {
        let dt = 1. / 12.;
        pass.log.elapsed += f64::from(dt);
        dynamics::frame(
            &mut pass.log,
            &mut f,
            &ButtonInput::default(),
            Vec2::ZERO,
            dt,
        );
    }
    shot.wait += 1;
    // Wait a few frames after arrival reveal so IBL reflections and clouds settle.
    if shot.wait < 8 {
        return;
    }
    f.notice.clear();
    shot.taken = true;
    let path = shot.path.clone();
    commands.spawn(Screenshot::primary_window()).observe(
        move |ev: On<ScreenshotCaptured>,
              mut shot: ResMut<Shot>,
              mut exit: MessageWriter<AppExit>| {
            let save = || -> Result<(), String> {
                let dyn_img = ev
                    .image
                    .clone()
                    .try_into_dynamic()
                    .map_err(|_| "unsupported capture format".to_string())?;
                dyn_img.save(&path).map_err(|e| e.to_string())
            };
            match save() {
                Ok(()) => shot.done = true,
                Err(e) => {
                    eprintln!("Could not save snapshot: {e}");
                    exit.write(AppExit::error());
                }
            }
        },
    );
}
