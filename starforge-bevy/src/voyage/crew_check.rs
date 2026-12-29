//! Two disposable SOL clients, driven by tools/voyage_crew_check.py. Only
//! input and the rendezvous address use the harness. All motion, authority,
//! replication and screenshots go through the normal game systems.
use super::*;
use bevy::{
    light::DirectionalLightShadowMap,
    render::{
        Extract, ExtractSchedule, RenderApp,
        renderer::{RenderGraph, RenderGraphSystems},
        view::screenshot::{Screenshot, ScreenshotCaptured},
    },
};
use serde::Deserialize;
use std::{
    fs,
    io::{self, BufRead},
    path::{Path, PathBuf},
    sync::{Mutex, mpsc},
    time::Duration,
};

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Step {
    n: u32,
    keys: String,
    frames: u32,
    look: Option<[f32; 2]>,
    shot: bool,
    quit: bool,
}
#[derive(Resource)]
struct Check {
    dir: PathBuf,
    host: bool,
    frame: u32,
    ready: bool,
    linked: bool,
    steps: Mutex<mpsc::Receiver<Step>>,
    active: Step,
    done: u32,
    aim: Vec2,
    pending: u32,
    quitting: bool,
    warm: u32,
    shot_frame: u32,
}

#[derive(Resource, Default)]
struct Sample(bool);

fn sample(mut selected: ResMut<Sample>, check: Extract<Res<Check>>) {
    // A CPU Vulkan adapter can spend much longer than a control lease on
    // one frame. Keep extraction and the UDP loop active between exposures.
    selected.0 = check.frame == check.shot_frame || matches!(check.warm, 1 | 9 | 17 | 25);
}

pub(crate) fn install(app: &mut App, path: &Path) -> io::Result<()> {
    let host = match path.file_name().and_then(|n| n.to_str()) {
        Some("pilot") => true,
        Some("rider") => false,
        _ => {
            return Err(io::Error::other(
                "expected a pilot or rider capture directory",
            ));
        }
    };
    let dir = path.canonicalize()?;
    let mut pass = Passport::preview("moon", false);
    // Pick a sunlit spot at the current time. Round the epoch so both
    // processes start with the same horizon, even with asynchronous launch.
    let ship = &mut pass.log.ship;
    let sun = nav::sun(3, (journal::utc_now() / 3600.).floor() * 3600.);
    ship.up = (sun + nav::east(sun) * 1.1).normalize();
    ship.east = nav::east(ship.up);
    ship.pitch = 0.;
    ship.altitude = terrain::height(3, ship.up) + f64::from(ships::GROUND_CLEARANCE) + 65.;
    if !host {
        pass.trim = Color::srgb(0.1, 0.76, 1.);
    }
    let (tx, rx) = mpsc::sync_channel(8);
    std::thread::spawn(move || {
        for line in io::stdin().lock().lines().map_while(Result::ok) {
            let Ok(step) = serde_json::from_str(&line) else {
                break;
            };
            if tx.send(step).is_err() {
                break;
            }
        }
    });
    app.insert_resource(pass)
        .insert_resource(Check {
            warm: if dir.join("capture").exists() { 0 } else { 28 },
            shot_frame: 0,
            host,
            dir,
            steps: Mutex::new(rx),
            frame: 0,
            linked: false,
            ready: false,
            done: 0,
            active: default(),
            aim: default(),
            pending: 0,
            quitting: false,
        })
        .insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(
            Duration::from_millis(150),
        ))
        .add_systems(PostStartup, |mut next: ResMut<NextState<GameState>>| {
            next.set(GameState::Voyage)
        })
        .add_systems(First, pace)
        .add_systems(
            Update,
            drive
                .after(squad::exchange)
                .before(fly)
                .run_if(in_state(GameState::Voyage)),
        )
        .add_systems(
            Update,
            frame
                .after(fly)
                .before(scene::sync)
                .run_if(in_state(GameState::Voyage)),
        )
        .add_systems(PostUpdate, lightweight)
        .add_systems(Last, report.run_if(in_state(GameState::Voyage)));
    app.sub_app_mut(RenderApp)
        .init_resource::<Sample>()
        .add_systems(ExtractSchedule, sample)
        .configure_sets(
            RenderGraph,
            RenderGraphSystems::Render.run_if(|sample: Res<Sample>| sample.0),
        );
    Ok(())
}

fn lightweight(
    mut shadow: ResMut<DirectionalLightShadowMap>,
    mut cursor: Query<&mut CursorOptions>,
) {
    shadow.size = 512;
    for mut c in &mut cursor {
        c.grab_mode = CursorGrabMode::None;
    }
}

fn connect(s: &mut squad::Squad, f: &Flight, c: &mut Check) {
    use coop::BridgeAction::*;
    if !c.linked {
        let dock = c.dir.parent().unwrap().join("dock");
        if c.host {
            s.name = "Sable".into();
            s.check_pair(true, c.dir.join("capture").exists())
                .expect("local host");
            fs::write(dock, format!("{} {}", s.address, s.code)).expect("local dock");
        } else {
            let Ok(info) = fs::read_to_string(dock) else {
                return;
            };
            let Some((addr, code)) = info.split_once(' ') else {
                return;
            };
            if !addr.starts_with("127.0.0.1:") || code.len() != 6 {
                return;
            }
            s.name = "Rime".into();
            s.address = addr.into();
            s.code = code.into();
            s.check_pair(false, c.dir.join("capture").exists())
                .expect("local rider");
        }
        c.linked = true;
        return;
    }
    if !s.connected() || s.office.waiting() || s.office.pending() {
        return;
    }
    if c.host {
        if !f.crew.open {
            s.office.check_order(Open(true));
        } else if !f.crew.manifest.is_empty() && s.office.party().pilot.is_none() {
            s.office.check_order(Helm(Some(2)));
        }
        c.ready = s.office.party().pilot.is_some() && !f.crew.lock;
    } else if !f.crew.aboard() {
        if s.office.open_ramp(1).is_some() {
            s.office.check_order(Board(1));
        }
    } else {
        c.ready = f.crew.delegated && !f.crew.missing;
    }
}

fn pace(
    c: Res<Check>,
    mut previous: Local<Option<std::time::Instant>>,
    device: Res<bevy::render::renderer::RenderDevice>,
) {
    if c.pending > 0 {
        device
            .poll(wgpu::PollType::Poll)
            .expect("screenshot readback");
    }
    if c.linked
        && let Some(last) = *previous
    {
        std::thread::sleep(Duration::from_millis(112).saturating_sub(last.elapsed()));
    }
    *previous = Some(std::time::Instant::now());
}

fn drive(
    mut c: ResMut<Check>,
    mut s: ResMut<squad::Squad>,
    mut f: ResMut<Flight>,
    mut pass: ResMut<Passport>,
    mut keys: ResMut<ButtonInput<KeyCode>>,
    mut mouse: ResMut<AccumulatedMouseMotion>,
    mut window: Single<&mut Window>,
    mut commands: Commands,
) {
    use KeyCode::*;
    window.focused = true;
    mouse.delta = Vec2::ZERO;
    keys.clear();
    c.frame += 1;
    if f.arrival.is_some() {
        return;
    }
    if !c.ready {
        f.cockpit = c.host;
        // Both machines must finish shader compilation before starting
        // the handshake. The capture-only idle grace starts on connect.
        if c.warm < 28 {
            c.warm += 1;
            return;
        }
        if c.warm == 28 {
            fs::write(c.dir.join("warm"), b"ready").expect("warm signal");
            c.warm += 1;
        }
        if !c.linked
            && !c
                .dir
                .parent()
                .unwrap()
                .join(if c.host { "rider" } else { "pilot" })
                .join("warm")
                .exists()
        {
            return;
        }
        connect(&mut s, &f, &mut c);
        return;
    }
    if c.active.frames == 0 {
        keys.reset_all();
        if c.done != c.active.n {
            c.done = c.active.n;
            return;
        }
        let next = c.steps.lock().unwrap().try_recv();
        match next {
            Ok(step) => c.active = step,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => {
                c.quitting = true;
                return;
            }
        }
        if c.active.quit {
            c.quitting = true;
            return;
        }
        if let Some([yaw, pitch]) = c.active.look {
            if let Some(mut p) = pass.log.walker {
                p.yaw = pass.log.ship.yaw + yaw;
                p.pitch = pitch;
                pass.log.walker = Some(p);
            } else {
                c.aim = Vec2::new(yaw, pitch);
            }
        }
        if c.active.shot {
            let path = c.dir.join(format!("{}.png", c.active.n));
            c.shot_frame = c.frame;
            c.pending += 1;
            commands.spawn(Screenshot::primary_window()).observe(
                move |ev: On<ScreenshotCaptured>, mut check: ResMut<Check>| {
                    let image = ev.image.clone().try_into_dynamic().expect("screenshot");
                    image.save(&path).expect("cannot save frame");
                    check.pending -= 1;
                },
            );
        }
        let key = match c.active.keys.as_str() {
            "W" => KeyW,
            "A" => KeyA,
            "S" => KeyS,
            "D" => KeyD,
            "X" => KeyX,
            "L" => KeyL,
            "E" => KeyE,
            "R" => KeyR,
            "Space" => Space,
            "Right" => ArrowRight,
            "Left" => ArrowLeft,
            "F" => KeyF,
            "H" => KeyH,
            "" => {
                c.active.frames = c.active.frames.saturating_sub(1);
                return;
            }
            _ => panic!("unsupported rehearsal key"),
        };
        keys.press(key);
    }
    c.active.frames = c.active.frames.saturating_sub(1);
}
fn frame(c: Res<Check>, mut f: ResMut<Flight>, pass: Res<Passport>) {
    if pass.log.walker.is_none() {
        f.head = c.aim;
    }
}

fn report(
    c: Res<Check>,
    f: Res<Flight>,
    pass: Res<Passport>,
    s: Res<squad::Squad>,
    actors: Query<
        (
            Entity,
            &Transform,
            &Visibility,
            Option<&formation::Aboard>,
            &suit::Suit,
        ),
        With<formation::Remote>,
    >,
    parts: Query<(&ships::Moving, &Transform)>,
    mut exit: MessageWriter<AppExit>,
) {
    let log = &pass.log;
    let ship = log.ship;
    let eye = log.eye();
    let local = log
        .walker
        .map(|p| boarding::deck::local(ship, p).to_array());
    let mut rig = None;
    let mut id = None;
    let mut gait = None;
    let mut hips = None;
    for (e, t, v, member, suit) in &actors {
        if *v == Visibility::Hidden {
            continue;
        }
        let point = member.map_or_else(
            || {
                let feet = eye.world() + eye.frame() * t.translation.as_dvec3();
                (DMat3::from_rotation_y(-f64::from(ship.yaw)) * ship.offset(feet)).as_vec3()
            },
            |m| m.pose().0,
        );
        gait = Some(suit.gait_phase());
        hips = member.map(|m| m.pose().2);
        rig = Some(point.to_array());
        id = Some(e.to_bits());
    }
    let info = crew::advertise(&f, &pass);
    let course = match f.course {
        Some(Course::Passage { .. }) => 1,
        Some(Course::Descent { .. }) => 2,
        Some(Course::Ascent { .. }) => 3,
        None => f.crew.transit,
    };
    let seat = if f.boarding.settled() {
        format!("{:?}", f.boarding.place().unwrap())
    } else {
        String::new()
    };
    let mut actuators = [None; 3];
    for (part, t) in &parts {
        use ships::*;
        match part {
            Moving::Transfer(0.) => {
                actuators[0] = Some(t.translation.y / (UPPER_DECK - LOWER_DECK))
            }
            Moving::Lift => {
                let shift = if log.ground() {
                    terrain::lift_shift(ship)
                } else {
                    0.
                };
                actuators[1] =
                    Some((t.translation.y - shift) / (LOWER_DECK - PLATFORM_FLOOR - shift))
            }
            Moving::Door(_) => actuators[2] = Some(t.translation.z.abs() / 1.285),
            _ => {}
        }
    }
    let peer = s.cabins.values().next();
    let peer_outside = peer.is_some_and(|(p, t)| p.outside && t.elapsed() < crew::SIGNAL);
    let status = serde_json::json!({
        "gait":gait,"hips":hips,"peer_outside":peer_outside,"ride":info.ride,
        "shot":(c.shot_frame==c.frame).then_some(c.active.n),
        "frame":c.frame,"done":c.done,"ready":c.ready,"local":local,"rig":rig,"entity":id,
        "seat":seat,"busy":f.boarding.busy(),"landed":log.ground(),"course":course,
        "altitude":ship.altitude-terrain::height(ship.body,ship.up)-f64::from(ships::GROUND_CLEARANCE),
        "yaw":ship.yaw,"pitch":ship.pitch,"remote":f.crew.remote.is_some(),"aboard":f.crew.aboard(),
        "outside":info.outside,"samples":log.samples,"lock":f.crew.lock,"missing":f.crew.missing,
        "linked":s.connected(),"status":s.status,"warm":c.warm,"pending":c.pending,"peers":s.peers.len(),"time":journal::utc_now(),
        "actuators":actuators,"arrival":f.arrival.is_some(),"lift":f.boarding.lifts(log)
    });
    println!("SOL_FRAME {status}");
    if c.quitting && c.pending == 0 {
        exit.write(AppExit::Success);
    }
}
