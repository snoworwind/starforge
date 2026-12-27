//! SOL • independent travel simulation. Crossing commits the outgoing slot
//! first. A mode change tears down the old simulation before loading the other.
mod avionics;
mod boarding;
pub(crate) mod capture;
pub(crate) mod check;
mod clouds;
mod console;
mod entry;
mod formation;
mod gate;
mod handling;
mod helm;
mod hud;
mod instruments;
mod journal;
mod jump;
use jump::initiate as begin_trip;
use nav::solar_position;
mod lighting;
mod nav;
mod planets;
mod radio;
mod reflections;
mod rooms;
mod scene;
mod scope;
mod ships;
mod sites;
mod sky;
mod squad;
mod strata;
mod suit;
mod terrain;
mod touch;

use crate::{GameState, schedule::GameSet};
use bevy::{
    input::mouse::AccumulatedMouseMotion,
    math::{DMat3, DVec3},
    prelude::*,
    window::{CursorGrabMode, CursorOptions},
};
pub(crate) use gate::{Crossing, WindowLens};
use journal::{Journal, Passport};
use nav::{BODIES, Mode, Position, lat_lon};

fn solar_flux(body: usize, utc: f64) -> f32 {
    (nav::AU * nav::AU / solar_position(body, utc).length_squared()) as f32
}

pub(crate) fn has_record(name: &str) -> bool {
    journal::path(name).is_file()
}
pub(crate) fn reserved(name: &str) -> bool {
    let path = journal::path(name.trim());
    path.exists() || path.with_extension("bak").exists()
}

/// Launch a persistent expedition from the title screen. Both this path and
/// the physical wormhole use the same livery mapping and return address.
pub(crate) fn start(
    commands: &mut Commands,
    req: &crate::flow::WorldRequest,
    initial_ship: usize,
) -> Result<(), String> {
    crate::flow::create_return_slot(req, initial_ship)?;
    if !resume(commands, &req.world_name) {
        return Err("返航档已保留，无法创建航程。请检查存档目录后从继续游戏重试".into());
    }
    Ok(())
}

pub(crate) fn preview(app: &mut App, name: &str, walk: bool) {
    // Initial state transitions run before Startup creates the camera. Request
    // a normal transition only once all startup commands have been applied.
    app.insert_resource(Passport::preview(name, walk))
        .add_systems(PostStartup, |mut next: ResMut<NextState<GameState>>| {
            next.set(GameState::Voyage);
        });
    if let Ok(path) = std::env::var("STARFORGE_VOYAGE_SHOT")
        && !path.trim().is_empty()
    {
        let cockpit = std::env::var("STARFORGE_VOYAGE_COCKPIT").is_ok_and(|v| v == "1");
        capture::snapshot(app, std::path::PathBuf::from(path), cockpit);
    }
}
pub(crate) fn depart(
    commands: &mut Commands,
    home: &str,
    appearance: &crate::save::Appearance,
    model: &str,
) -> bool {
    match Passport::open(home, appearance, model) {
        Ok(pass) => {
            commands.insert_resource(pass);
            commands.insert_resource(NextState::Pending(GameState::Voyage));
            true
        }
        Err(e) => {
            warn!("Sol journal open failed: {e}");
            false
        }
    }
}
pub(crate) fn resume(commands: &mut Commands, home: &str) -> bool {
    let Some(world) = crate::save::load_world(home) else {
        return false;
    };
    let Some(player) = world
        .character
        .map(|(_, player)| player)
        .or_else(|| crate::save::character_for_world(home).1)
    else {
        return false;
    };
    depart(
        commands,
        home,
        &player.appearance,
        &player.player_ship.model,
    )
}
pub(crate) fn install(app: &mut App) {
    planets::install(app);
    sky::install(app);
    clouds::install(app);
    strata::install(app);
    entry::install(app);
    app.init_resource::<squad::Squad>()
        .add_systems(OnExit(GameState::Voyage), squad::close);
    reflections::install(app);
    gate::install(app);
    app.add_systems(
        PostUpdate,
        ships::filter_livery.run_if(in_state(GameState::Voyage)),
    );
    app.add_systems(OnEnter(GameState::Voyage), scene::enter)
        .add_systems(OnExit(GameState::Voyage), scene::exit)
        .add_systems(
            Update,
            (
                scene::arrive,
                squad::exchange,
                fly,
                scene::sync,
                formation::sync,
                ships::animate,
                lighting::animate,
                avionics::refresh,
                console::animate,
                suit::animate,
                hud::draw,
            )
                .chain()
                .in_set(GameSet::HudMain)
                .run_if(in_state(GameState::Voyage)),
        );
}

#[derive(PartialEq, Eq, Clone, Copy, Default)]
enum Panel {
    #[default]
    None,
    Chart,
    Radio,
    Pause,
}
#[derive(PartialEq, Eq, Clone, Copy)]
enum Action {
    Travel,
    Resume,
    Save,
    Exit,
    Chart,
}

#[derive(Clone, Copy)]
enum Course {
    Passage {
        from: Position,
        to: Position,
        km: f64,
    },
    Descent {
        from: Position,
    },
    Ascent {
        from: Position,
    },
}
impl Course {
    fn duration(self) -> f32 {
        match self {
            Self::Passage { .. } => 8.,
            Self::Descent { from } => handling::descent_duration(from),
            Self::Ascent { .. } => 8.5,
        }
    }
    fn label(self) -> &'static str {
        match self {
            Self::Passage { .. } => "星际跃迁",
            Self::Descent { .. } => "自动降落",
            Self::Ascent { .. } => "垂直起飞",
        }
    }
}

/// Zero-at-rest camera dynamics driven by maneuver G-load, boost/warp FOV,
/// turn look-ahead, atmospheric reentry/thrust buffet, and landing impulse.
#[derive(Default, Clone, Copy)]
pub(super) struct CameraFeel {
    pub accel: Vec3,
    pub fov_delta: f32,
    pub look_yaw: f32,
    pub shake: f32,
    pub phase: f32,
    pub impact: f32,
}

#[derive(Resource, Default)]
struct Flight {
    arrival: Option<scene::Arrival>,
    target: usize,
    guidance: bool,
    jump_wait: f32,
    waypoint: [usize; 5],
    panel: Panel,
    rendezvous: Option<u32>,
    action: Option<Action>,
    cockpit: bool,
    helm: helm::Helm,
    avionics: avionics::Avionics,
    auto_rates: Vec2,
    head: Vec2,
    pilot_zoom: f32,
    velocity: Vec3,
    notice: String,
    notice_time: f32,
    progress: f32,
    operation: &'static str,
    scan: f32,
    hidden: bool,
    gate: Option<gate::Portal>,
    course: Option<Course>,
    // Preserve the level patch below the hull when the crew stops the
    // approach or lifts off. Removing it here can put a slope inside the ship.
    apron: Option<terrain::Landing>,
    terrain_alert: bool,
    bank: f32,
    checkpoint: f64,
    mouse: Vec2,
    thrust: f32,
    // Persistent cruise control and an independent exterior camera boom.
    cruise: f32,
    inspecting: bool,
    boom: Vec2,
    zoom: f32,
    attitude: handling::Attitude,
    boarding: boarding::Boarding,
    rooms: rooms::Systems,
    hand: touch::Pointer,
    liftoff: f32,
    feel: CameraFeel,
}
impl Flight {
    fn site(&self) -> usize {
        self.waypoint.get(self.target).copied().unwrap_or(0)
    }
    fn cycle(&mut self) {
        if let Some(selected) = self.waypoint.get_mut(self.target) {
            self.guidance = true;
            *selected = (*selected + 1) % sites::count(self.target);
        }
    }
    fn notify(&mut self, msg: impl Into<String>) {
        self.notice = msg.into();
        self.notice_time = 4.5;
    }
    fn reset(&mut self) {
        self.jump_wait = 0.;
        self.gate = None;
        self.velocity = Vec3::ZERO;
        self.mouse = Vec2::ZERO;
        self.attitude = default();
        self.liftoff = 0.;
        self.head = Vec2::ZERO;
        self.bank = 0.;
        self.thrust = 0.;
        self.auto_rates = Vec2::ZERO;
        self.terrain_alert = false;
        self.avionics.braking = false;
        self.avionics.hold = None;
        self.avionics.level = false;
        self.cruise = 0.;
        self.inspecting = false;
        self.scan = 0.;
        self.feel = default();
    }
    fn engine_power(&self, log: &Journal) -> f32 {
        if log.ground() {
            0.
        } else if self.course.is_some() {
            1.6
        } else {
            self.thrust.clamp(0., 2.)
        }
    }
    fn set_course(&mut self, course: Course) {
        self.apron = None;
        self.reset();
        self.progress = 0.;
        self.operation = course.label();
        self.course = Some(course);
    }
    fn save(&mut self, pass: &Passport, manual: bool) -> bool {
        if !pass.checkpoint() {
            self.notify("写入失败，已保留当前旅程。请检查磁盘并按 F5 重试");
            return false;
        }
        self.checkpoint = pass.log.elapsed;
        if manual {
            self.notify(if pass.home.is_some() {
                "已保存太阳系航行记录"
            } else {
                "试航模式不写入存档"
            });
        }
        true
    }
}
fn land(log: &mut Journal) {
    let p = &mut log.ship;
    p.altitude = terrain::height(p.body, p.up) + ships::GROUND_CLEARANCE as f64;
    p.pitch = 0.;
    log.mode = if log.walker.is_some() {
        Mode::Walk
    } else {
        Mode::Landed
    };
}
fn airlock(ship: Position) -> DVec3 {
    ship.world() + ship.frame() * (Quat::from_rotation_y(ship.yaw) * ships::AIRLOCK).as_dvec3()
}
fn disembark(log: &mut Journal) -> bool {
    let landing = terrain::Landing::at(log.ship);
    for offset in [9., 6., 3., 0.] {
        let mut p = log.ship;
        let exit = ships::AIRLOCK.with_y(0.) + Vec3::X * offset;
        p.advance((Quat::from_rotation_y(p.yaw) * exit).as_dvec3());
        p.altitude = terrain::local_height(p.body, p.up, Some(landing));
        if terrain::is_water(p) || p.world().distance(airlock(log.ship)) > 14.75 {
            continue;
        }
        p.pitch = 0.22;
        p.yaw += 2.17;
        log.mode = Mode::Walk;
        log.walker = Some(p);
        return true;
    }
    false
}
/// Static collision plane under the current hull. A projected point is
/// only a reason to slow down, never a reason to teleport the ship upward.
fn clearance_floor(p: Position, bank: f32, apron: Option<terrain::Landing>) -> f64 {
    let rot = Quat::from_euler(EulerRot::YXZ, p.yaw, p.pitch, bank);
    let keel = ships::GROUND_CLEARANCE;
    let mut floor = terrain::local_height(p.body, p.up, apron) + keel as f64;
    for offset in [
        rot * Vec3::new(0., -keel, -ships::LENGTH * 0.49),
        rot * Vec3::new(0., -keel, ships::LENGTH * 0.49),
        rot * Vec3::new(24., -keel, 15.),
        rot * Vec3::new(-24., -keel, 15.),
    ] {
        let here = (p.world() + p.frame() * offset.as_dvec3()).normalize();
        floor = floor.max(terrain::local_height(p.body, here, apron) - offset.y as f64);
    }
    floor
}
fn ease(x: f64) -> f64 {
    x * x * (3. - 2. * x)
}
fn trajectory(course: Course, log: &mut Journal, t: f64) {
    match course {
        Course::Passage { from, to, km } => {
            log.ship = jump::passage(from, to, t);
            if t >= 1. {
                log.kilometres += km;
                log.visits |= 1 << to.body;
            }
        }
        Course::Descent { from } => {
            log.ship = handling::descend(from, t);
            if t >= 1. {
                land(log);
            }
        }
        // L always lands. A separate, deliberate takeoff settles into a
        // low hover, where the pilot decides whether to climb or fly level.
        Course::Ascent { from } => {
            log.ship = from;
            // Meet both the locked struts and the hover with zero speed
            // and acceleration. Peak vertical speed is 17.65 m/s.
            log.ship.altitude += 80. * t.powi(3) * (10. + t * (6. * t - 15.));
        }
    }
}
fn axis(keys: &ButtonInput<KeyCode>, a: KeyCode, b: KeyCode) -> f32 {
    keys.pressed(a) as u8 as f32 - keys.pressed(b) as u8 as f32
}
fn steer(log: &mut Journal, f: &mut Flight, keys: &ButtonInput<KeyCode>, mouse: Vec2, dt: f32) {
    use KeyCode::*;
    let thrust = rooms::thrust(log, f);
    let p = &mut log.ship;
    if f.avionics.level && mouse.y != 0. {
        f.avionics.level = false;
        f.attitude.cancel_level();
    }
    if f.avionics.level {
        f.attitude.level(p.pitch);
    }
    let turn = f.attitude.advance(p, mouse, f.velocity.length(), dt);
    let manual = axis(keys, KeyW, KeyS);
    if manual != 0.
        || f.cruise > 0.
        || keys.any_pressed([KeyA, KeyD, Space, ControlLeft])
        || f.velocity.length_squared() < 0.0001
    {
        f.avionics.braking = false;
    }
    let braking = keys.pressed(KeyX) || f.avionics.braking;
    if manual < 0. || braking {
        f.cruise = 0.;
    }
    let forward = if manual != 0. { manual } else { f.cruise };
    let strafe = axis(keys, KeyD, KeyA);
    let boost = keys.any_pressed([ShiftLeft, ShiftRight]);
    let yaw = Quat::from_rotation_y(p.yaw);
    let pitch = p.pitch;
    let dir = yaw * Quat::from_rotation_x(pitch) * Vec3::new(strafe, 0., -forward);
    let radius = p.radius();
    if f.apron.is_some_and(|a| {
        a.distance(p.up) > 210. || p.altitude - terrain::height(p.body, p.up) > 200.
    }) {
        f.apron = None;
    }
    let envelope = handling::Envelope::at(*p, f.bank, f.apron);
    let speed = if f.gate.is_some() {
        if boost { 176. } else { 82. }
    } else {
        envelope.speed(thrust, boost)
    };
    let vertical = axis(keys, Space, ControlLeft);
    let demand = if braking {
        Vec3::ZERO
    } else {
        (dir + Vec3::Y * vertical).clamp_length_max(1.)
    };
    let mut target = demand * (speed * f.avionics.limit);
    // Reference altitude is measured from the body's mean sphere. The
    // collision sweep below always has priority over this controller.
    if vertical != 0. || braking {
        f.avionics.hold = None;
    }
    if let Some(altitude) = f.avionics.hold {
        let cap = speed * f.avionics.limit;
        target.y = ((altitude - p.altitude) as f32 * 0.9).clamp(-cap, cap);
        target = target.clamp_length_max(cap);
    }
    let alert = envelope.protect(*p, f, &mut target);
    if alert && !f.terrain_alert && f.notice_time <= 0. {
        f.notify("地形接近   ·   自动减速   ·   L 执行降落");
    }
    f.terrain_alert = alert;
    let response: f32 = if braking { 4.5 } else { 2.45 };
    let alpha = 1. - (-response * dt).exp();
    // Integrate velocity exactly over dt for a constant commanded vector.
    let prev_v = f.velocity;
    let delta = (target * dt + (f.velocity - target) * (alpha / response)).as_dvec3();
    f.velocity = f.velocity.lerp(target, alpha);
    let entry_buffet = entry::heat(*p, f.velocity.length());
    let turb = if entry_buffet > 0.05 {
        let t = f.feel.phase;
        ((t * 9.3).sin() * 0.6 + (t * 17.1).cos() * 0.4) * 0.032 * entry_buffet
    } else {
        0.
    };
    let roll = (-strafe * 0.13 + turn * 0.17) * (f.velocity.length() / 32.).clamp(0., 1.) + turb;
    f.bank = f.bank.lerp(roll, 1. - (-3.7 * dt).exp());
    f.thrust = (demand.length() * if boost { 2. } else { 1. }).max(0.12);
    if dt > 1e-5 {
        let rot = Quat::from_euler(EulerRot::YXZ, p.yaw, p.pitch, f.bank);
        let raw_accel = (rot.inverse() * ((f.velocity - prev_v) / dt))
            .clamp(Vec3::splat(-45.), Vec3::splat(45.));
        f.feel.accel = f.feel.accel.lerp(raw_accel, 1. - (-6.5 * dt).exp());
        let target_look = (-turn * 0.048).clamp(-0.08, 0.08);
        f.feel.look_yaw = f.feel.look_yaw.lerp(target_look, 1. - (-5.5 * dt).exp());
        let target_fov = (if boost && demand.length_squared() > 0.01 {
            4.8
        } else {
            0.
        } + (f.thrust - 1.0).max(0.) * 2.2)
            .clamp(0., 7.5);
        f.feel.fov_delta = f.feel.fov_delta.lerp(target_fov, 1. - (-3.2 * dt).exp());
    }
    let before = *p;
    p.advance(delta);
    let floor = handling::floor(*p, f.bank, f.apron);
    let ceiling = radius * 12.;
    if p.altitude < floor || p.altitude > ceiling {
        f.velocity.y = 0.;
        if f.avionics.hold.is_some() {
            f.avionics.hold = Some(p.altitude.clamp(floor, ceiling));
        }
    }
    p.altitude = p.altitude.clamp(floor, ceiling);
    log.kilometres += before.world().distance(p.world()) / 1000.;
}

fn fly(
    time: Res<Time>,
    mut commands: Commands,
    mut next: ResMut<NextState<GameState>>,
    mut f: ResMut<Flight>,
    mut pass: ResMut<Passport>,
    keys: Res<ButtonInput<KeyCode>>,
    pointer: Res<AccumulatedMouseMotion>,
    wheel: Option<Res<bevy::input::mouse::AccumulatedMouseScroll>>,
    buttons: Option<Res<ButtonInput<MouseButton>>>,
    mut windows: Query<(&Window, &mut CursorOptions)>,
    sfx: Res<crate::audio::Sfx>,
    reel: Option<Res<capture::Reel>>,
) {
    if reel.is_none() {
        pass.log.utc = journal::utc_now();
    } else {
        pass.log.utc += time.delta_secs_f64();
    }
    use KeyCode::*;
    let dt = time.delta_secs().min(0.16);
    let press = |code| keys.just_pressed(code);
    use avionics::Control;
    let mut action = f.action.take();
    let focused = windows.iter().any(|(w, _)| w.focused && w.visible);
    let wheel = wheel.map_or(0., |w| w.delta.y.clamp(-3., 3.));
    let mut command = None;
    let was_active = f.helm.active();
    let seated = f.cockpit && pass.log.walker.is_none() && !f.boarding.busy();
    if press(KeyO) && focused && f.panel == Panel::None && f.arrival.is_none() {
        f.panel = Panel::Radio;
    }
    let close_console = (was_active || f.hand.active) && press(Escape);
    let alt = keys.pressed(AltLeft);
    let on_deck = boarding::inside(&pass.log) && !f.boarding.busy();
    let mut clicked = None;
    let mut latch = false;
    if !on_deck
        || !focused
        || f.panel != Panel::None
        || f.arrival.is_some()
        || close_console
        || keys.any_just_pressed([KeyF, KeyM, KeyP])
    {
        f.hand.cancel(alt);
    } else if let Some((window, _)) = windows.iter().find(|(w, _)| w.focused && w.visible) {
        if f.boarding.place().is_some() {
            // Always allow free look after taking a seat with the pointer.
            f.hand.cancel(alt);
        } else {
            f.hand.update(alt, press(KeyC), dt);
        }
        let size = Vec2::new(window.width(), window.height());
        let uv = if f.hand.active {
            window.cursor_position().map(|p| p / size)
        } else {
            Some(Vec2::splat(0.5))
        };
        f.hand.cursor = uv.unwrap_or(Vec2::splat(0.5));
        f.hand.hover = uv.and_then(|p| touch::pick(&pass.log, &f, p, size));
        let command = f.hand.press(buttons.as_deref());
        let rest = f.boarding.settled()
            && f.boarding.place().is_some_and(boarding::Place::berth)
            && press(KeyR);
        if !keys.pressed(KeyE) {
            let command = if rest {
                Some(touch::Hit::Panel(rooms::Station::Bunk, None))
            } else {
                command
            };
            match command {
                Some(touch::Hit::Panel(station, key)) => {
                    rooms::activate(&mut pass, &mut f, station, key);
                    crate::audio::play(&mut commands, sfx.click.clone(), 0.33, Some(1.07));
                    if f.course.is_none() {
                        f.save(&pass, false);
                    }
                }
                Some(touch::Hit::Furniture(place)) => clicked = Some(place),
                Some(touch::Hit::Lift | touch::Hit::Pilot) => latch = true,
                None => {}
            }
        }
    }
    if !seated
        || !focused
        || f.panel != Panel::None
        || f.arrival.is_some()
        || close_console
        || keys.any_just_pressed([KeyF, KeyP, KeyM])
    {
        f.helm.reset();
    } else if let Some((window, _)) = windows.iter().find(|(w, _)| w.focused && w.visible)
        && let Some((id, steps)) = f.helm.update(
            &keys,
            buttons.as_deref(),
            window.cursor_position(),
            wheel,
            Vec2::new(window.width(), window.height()),
            dt,
        )
    {
        command = avionics::actuate(&mut f, &pass.log, id, steps);
        crate::audio::play(
            &mut commands,
            sfx.click.clone(),
            0.31,
            Some(if (6..12).contains(&id) { 1.28 } else { 0.91 }),
        );
        action = match command {
            Some(Control::Chart) => Some(Action::Chart),
            Some(Control::Transfer) => Some(Action::Travel),
            Some(Control::Save) => Some(Action::Save),
            _ => action,
        };
    }
    // Do not route chat, address or room-code keystrokes to flight controls.
    if f.panel == Panel::Radio {
        f.helm.reset();
        f.hand.cancel(alt);
        f.mouse = Vec2::ZERO;
        if press(Escape) {
            f.panel = Panel::None;
        }
        for (_, mut cursor) in &mut windows {
            cursor.visible = true;
            cursor.grab_mode = CursorGrabMode::None;
        }
        return;
    }
    if press(Escape) && !close_console {
        action = Some(Action::Resume);
        if f.panel == Panel::None {
            f.panel = Panel::Pause;
            action = None;
        }
    } else if press(KeyM) && f.panel != Panel::Pause && f.arrival.is_none() {
        action = Some(if f.panel == Panel::Chart {
            Action::Resume
        } else {
            Action::Chart
        });
    }
    if f.panel != Panel::Pause && f.arrival.is_none() {
        for (i, key) in [
            Digit1, Digit2, Digit3, Digit4, Digit5, Digit6, Digit7, Digit8, Digit9,
        ]
        .into_iter()
        .enumerate()
        {
            if press(key) && f.course.is_none() {
                f.target = i;
                f.guidance = true;
            }
        }
        if press(Tab) && f.course.is_none() && f.panel == Panel::Chart {
            f.cycle();
        }
        if press(KeyG) && f.guidance && focused && f.panel == Panel::None && f.course.is_none() {
            f.guidance = false;
            f.notify("已收起航点   ·   J 恢复");
        }
        if press(KeyJ) && focused {
            action = Some(Action::Travel);
        }
        if press(F5) {
            action = Some(Action::Save);
        }
    }
    match action {
        Some(Action::Resume) => f.panel = Panel::None,
        Some(Action::Chart) => f.panel = Panel::Chart,
        Some(Action::Save) => {
            if f.course.is_none() && !f.boarding.busy() {
                f.save(&pass, true);
            } else {
                f.notify("航行中，抵达后将自动保存");
            }
        }
        Some(Action::Exit) => {
            // Preserve the last stable checkpoint if the user exits mid-course.
            if f.course.is_some() || f.boarding.busy() || f.save(&pass, false) {
                next.set(GameState::Menu);
            }
            return;
        }
        Some(Action::Travel) if focused && f.course.is_none() && begin_trip(&mut f, &pass.log) => {
            crate::audio::play(&mut commands, sfx.warp.clone(), 0.45, None);
        }
        _ => {}
    }
    let playing = f.panel == Panel::None && focused;
    if !playing {
        f.helm.reset();
        f.hand.cancel(alt);
    }
    let using_console = was_active || f.helm.blocks_steering() || f.hand.blocks_look();
    if f.hand.blocks_look() {
        f.mouse = Vec2::ZERO;
    }
    let grab = playing && !f.helm.active() && !f.hand.active;
    for (_, mut cursor) in &mut windows {
        cursor.visible = !grab;
        cursor.grab_mode = if grab {
            CursorGrabMode::Locked
        } else {
            CursorGrabMode::None
        };
    }
    if (!playing && reel.is_none()) || f.arrival.is_some() {
        return;
    }
    if press(KeyH) {
        f.hidden = !f.hidden;
    }
    if press(KeyF) {
        f.cockpit = !f.cockpit;
        f.pilot_zoom = 0.;
        f.head = Vec2::ZERO;
        f.inspecting = false;
        if f.cockpit && pass.log.walker.is_none() {
            f.notify("按住左 Alt 或按 C 操作仪表   ·   右键环视");
        }
    }
    let walking = pass.log.walker.is_some();
    if press(KeyP) && !walking {
        f.inspecting = !f.inspecting;
        f.cockpit = false;
        f.cruise = 0.;
        let inspecting = f.inspecting;
        f.notify(if inspecting {
            "环绕观察   ·   鼠标取景   ·   滚轮变焦   ·   P 退出"
        } else {
            "已返回驾驶视角"
        });
    }
    let right = !using_console && buttons.is_some_and(|b| b.pressed(MouseButton::Right));
    let orbit = !walking && !f.cockpit && (f.inspecting || right);
    let looking = !walking && f.cockpit && right;
    let wheel = if using_console { 0. } else { wheel };
    // The pilot turns their head about the seat eye point, independent
    // of angular momentum, thrust and the exterior inspection boom.
    if looking {
        f.head.x = (f.head.x - pointer.delta.x * 0.003).clamp(-1.65, 1.65);
        f.head.y = (f.head.y - pointer.delta.y * 0.003).clamp(-1.04, 0.84);
        f.pilot_zoom = (f.pilot_zoom - wheel * 2.).clamp(-14., 8.);
    } else {
        f.head *= (-9. * dt).exp();
        if f.head.length_squared() < 1e-7 {
            f.head = Vec2::ZERO;
        }
    }
    if orbit && !using_console {
        f.boom.x -= pointer.delta.x * 0.004;
        f.boom.y = (f.boom.y + pointer.delta.y * 0.003).clamp(-1.12, 1.35);
        f.zoom = (f.zoom - wheel * 0.11).clamp(-0.44, 0.55);
    } else {
        let goal = Vec2::new(0., 0.235);
        f.boom.x = (f.boom.x + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU)
            - std::f32::consts::PI;
        f.boom = f.boom.lerp(goal, 1. - (-4.3 * dt).exp());
        if f.boom.x.abs() < 0.0001 {
            f.boom.x = 0.;
        }
        f.zoom *= (-5. * dt).exp();
        if !looking
            && !walking
            && !pass.log.ground()
            && f.course.is_none()
            && f.gate.is_none()
            && wheel != 0.
        {
            f.cruise = (f.cruise + wheel * 0.1).clamp(0., 1.);
            let rate = (f.cruise * 100.).round();
            f.notify(format!("巡航油门   {rate:.0}%   ·   X 制动"));
        }
    }
    f.notice_time -= dt;
    if f.notice_time <= 0. {
        f.notice.clear();
    }
    pass.log.elapsed += dt as f64;
    rooms::tick(&mut pass.log, &mut f, dt);
    // Advance camera feel phase, decay touchdown impact, and blend reentry/thrust buffet.
    f.feel.phase = (f.feel.phase + dt).rem_euclid(1000.);
    f.feel.impact *= (-4.5 * dt).exp();
    if f.feel.impact < 0.001 {
        f.feel.impact = 0.;
    }
    let thermal = entry::thermal_load(&pass.log, &f);
    let target_shake = match f.course {
        Some(Course::Passage { .. }) => 0.14 + 0.55 * jump::envelope(f.progress),
        Some(Course::Ascent { .. }) => 0.28 * (1. - f.progress * 0.65),
        Some(Course::Descent { .. }) => thermal * 0.85 + 0.08 * (1. - f.progress),
        None if pass.log.mode == Mode::Flight => thermal * 0.90 + (f.thrust - 1.15).max(0.) * 0.18,
        None => 0.,
    };
    f.feel.shake = f.feel.shake.lerp(target_shake, 1. - (-7. * dt).exp());
    if let Some(Course::Passage { .. }) = f.course {
        let warp_fov = 11. * jump::envelope(f.progress);
        f.feel.fov_delta = f.feel.fov_delta.lerp(warp_fov, 1. - (-4.5 * dt).exp());
    } else if pass.log.mode != Mode::Flight || f.course.is_some() {
        f.feel.accel *= (-7. * dt).exp();
        f.feel.look_yaw *= (-7. * dt).exp();
        f.feel.fov_delta *= (-5. * dt).exp();
    }

    // Advance the crew and the autopilot on the same clock. A lift ride,
    // sitting down and using a station never suspend the vessel's motion.
    let mouse = if using_console {
        Vec2::ZERO
    } else {
        pointer.delta
    };
    // The pendant and pilot chair use the very same hold/release logic
    // as the keyboard. Never synthesize a global key for another system.
    let mut held;
    let controls = if latch {
        held = keys.clone();
        held.press(KeyE);
        held.clear_just_pressed(KeyE);
        &held
    } else {
        &*keys
    };
    let occupied = boarding::interact(
        &mut pass,
        &mut f,
        controls,
        dt,
        mouse,
        &mut commands,
        &sfx,
        clicked,
    );
    if occupied {
        f.liftoff = 0.;
    } else if walking {
        boarding::walk(&mut pass.log, &mut f, &keys, mouse, dt);
    }
    if let Some(course) = f.course {
        if matches!(course, Course::Passage { .. })
            && f.progress < jump::IGNITION
            && !walking
            && !occupied
            && (press(KeyX) || command == Some(Control::Brake))
        {
            f.course = None;
            f.progress = 0.;
            f.operation = "";
            f.guidance = true;
            f.notify("跃迁充能已取消");
            return;
        }
        if !walking
            && !occupied
            && matches!(course, Course::Descent { .. })
            && (press(KeyX) || command == Some(Control::Brake))
        {
            f.course = None;
            f.operation = "";
            f.progress = 0.;
            f.auto_rates = Vec2::ZERO;
            f.apron = Some(terrain::Landing::at(pass.log.ship));
            f.notify("已中止降落   ·   手动飞行");
            return;
        }
        let mut step = dt * rooms::course_rate(&pass.log, &f) / course.duration();
        if matches!(course, Course::Passage { .. }) {
            step = step.min(0.055);
            if f.jump_wait > 0. && f.jump_wait < 12. && f.progress <= 0.46 {
                step = step.min(0.46 - f.progress);
            }
        }
        f.progress = (f.progress + step).min(1.);
        let before = pass.log.ship;
        trajectory(course, &mut pass.log, f.progress as f64);
        boarding::carry(&mut pass.log, &mut f, before);
        f.auto_rates = if matches!(course, Course::Passage { .. }) {
            Vec2::ZERO
        } else {
            avionics::rates(before, pass.log.ship, dt)
        };
        if f.progress >= 1. {
            f.course = None;
            f.operation = "";
            f.progress = 0.;
            if pass.log.ground() {
                f.feel.impact = 1.;
                crate::audio::play(&mut commands, sfx.land_ship.clone(), 0.45, None);
                f.notify(if pass.log.walker.is_some() {
                    "已着陆   ·   右舷气闸解锁"
                } else {
                    "起落架已锁定   ·   长按 E 离座"
                });
            } else if matches!(course, Course::Ascent { .. }) {
                f.apron = Some(terrain::Landing::at(pass.log.ship));
                f.notify(if pass.log.walker.is_some() {
                    "起飞完成   ·   自动悬停"
                } else {
                    "低空悬停   ·   空格爬升   ·   L 降落"
                });
            } else {
                let b = &BODIES[pass.log.ship.body];
                let landmark =
                    sites::get(pass.log.ship.body, sites::near(pass.log.ship).unwrap_or(0));
                f.notify(format!("已抵达 {}   /   {}", b.name, landmark.label));
            }
            // The transit completion will checkpoint if we reach the
            // destination while the passenger is between decks.
            if !f.boarding.busy() {
                f.save(&pass, false);
            }
        }
        return;
    }
    if !pass.log.ground() && (walking || occupied) && f.cruise > 0. {
        let before = pass.log.ship;
        steer(
            &mut pass.log,
            &mut f,
            &ButtonInput::default(),
            Vec2::ZERO,
            dt,
        );
        boarding::carry(&mut pass.log, &mut f, before);
    }
    if occupied {
        return;
    }
    let p = pass.log.ship;
    if pass.log.mode == Mode::Landed {
        if press(KeyL) {
            f.notify("已着陆   ·   按住空格垂直起飞");
        }
        f.liftoff = if keys.pressed(Space) {
            f.liftoff + dt
        } else {
            0.
        };
        if f.liftoff >= 0.65 || command == Some(Control::Landing) {
            pass.log.mode = Mode::Flight;
            f.set_course(Course::Ascent { from: p });
            crate::audio::play(&mut commands, sfx.takeoff.clone(), 0.5, None);
        }
        return;
    }
    if !walking
        && (press(KeyL) || command == Some(Control::Landing))
        && pass.log.mode == Mode::Flight
    {
        if p.body >= 5 {
            f.notify("无固体表面   ·   保持安全轨道");
        } else if terrain::is_water(p) {
            f.notify("着陆点位于海面，请移向陆地或在星图标记参考点");
        } else {
            f.set_course(Course::Descent { from: p });
        }
        return;
    }
    if !walking && (press(KeyI) || command == Some(Control::Wormhole)) {
        if pass.log.ground() || p.altitude - terrain::height(p.body, p.up) < 1000. {
            f.notify("请升至离地 1 km 以上再开启虫洞");
        } else if f.gate.take().is_none() {
            f.reset();
            let forward = crate::space::ship_forward(p.yaw, p.pitch);
            f.gate = Some(gate::Portal::ahead(
                p.world(),
                p.frame() * forward.as_dvec3(),
            ));
            f.notify("返航通道已开启   ·   W 驶入光环");
            crate::audio::play(&mut commands, sfx.pulse.clone(), 0.4, None);
        }
    }
    if !walking {
        steer(
            &mut pass.log,
            &mut f,
            &keys,
            if orbit || looking { Vec2::ZERO } else { mouse },
            dt,
        );
    }
    if let Some(portal) = f.gate.as_mut() {
        if portal.cross(pass.log.ship.world()) {
            f.reset();
            if f.save(&pass, false) {
                if let Some(name) = &pass.home {
                    commands.insert_resource(crate::flow::WorldRequest {
                        world_name: name.clone(),
                        char_name: String::new(),
                        seed: 0,
                        biome: "lush".into(),
                        difficulty: crate::data::Difficulty::Normal,
                        load: true,
                        appearance: default(),
                    });
                    next.set(GameState::Loading);
                } else {
                    next.set(GameState::Menu);
                }
            }
            return;
        } else if portal.distance() > 5000. {
            f.gate = None;
        }
    }
    let scanning = keys.pressed(KeyR) || matches!(f.helm.pressed, Some(4 | 22));
    if scanning && pass.log.mode != Mode::Landed && !boarding::inside(&pass.log) {
        let old = f.scan;
        f.scan = (old + dt / 1.6).min(1.);
        if old < 1. && f.scan >= 1. {
            let fresh = pass.log.record();
            let body = &BODIES[p.body];
            f.notify(format!(
                "{}   /   {}",
                if fresh { "新记录" } else { "复测" },
                body.name
            ));
            crate::audio::play(&mut commands, sfx.scan.clone(), 0.45, None);
            f.save(&pass, false);
        }
    } else {
        f.scan = 0.;
    }
    if pass.log.elapsed - f.checkpoint > 90. {
        f.checkpoint = pass.log.elapsed;
        f.save(&pass, false);
    }
}

#[cfg(test)]
mod tests;
