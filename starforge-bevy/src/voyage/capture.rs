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
    path: PathBuf,
    cockpit: bool,
    wait: u32,
    taken: bool,
    done: bool,
    drain: u32,
}

pub(super) fn snapshot(app: &mut App, path: PathBuf, cockpit: bool) {
    app.insert_resource(Shot {
        path,
        cockpit,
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
    mut exit: MessageWriter<AppExit>,
) {
    if shot.cockpit && !f.cockpit {
        f.cockpit = true;
    }
    if f.arrival.is_some() {
        return;
    }
    if shot.done {
        println!("SHOT_OK {}", shot.path.display());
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
