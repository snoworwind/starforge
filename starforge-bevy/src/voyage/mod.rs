//! SOL • independent travel simulation. Crossing commits the outgoing slot
//! first. A mode change tears down the old simulation before loading the other.
mod aero;
mod avionics;
mod boarding;
pub(crate) mod capture;
pub(crate) mod check;
mod clouds;
mod console;
mod coop;
mod crew;
pub(crate) mod crew_check;
mod diversion;
mod dock;
mod dynamics;
mod entry;
mod eva_kit;
mod formation;
mod frontier;
mod gate;
mod handling;
mod helm;
mod hud;
mod inspection;
mod instruments;
mod journal;
mod jump;
mod orbital;
mod vehicle;
use jump::initiate as begin_trip;
use nav::solar_position;
mod lighting;
mod missions;
mod nav;
mod planets;
mod radio;
mod reflections;
mod rooms;
mod scene;
mod scope;
mod shadow;
mod ships;
mod sites;
mod sky;
mod squad;
mod strata;
mod suit;
mod terrain;
mod touch;
mod wash;

use crate::{GameState, schedule::GameSet};
use bevy::{
    input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll, MouseScrollPixelsPerLine},
    math::{DMat3, DVec3},
    prelude::*,
    window::{CursorGrabMode, CursorOptions},
};
pub(crate) use gate::{Crossing, WindowLens};
use journal::{Journal, Passport};
use nav::{BODIES, Mode, Position, lat_lon};

// The original expedition, economy and contract tables describe nine ports.
const PORT_COUNT: usize = 9;

// Effective distance in solar radii, expressed as the equivalent Sun distance in AU.
fn stellar_distance_au(body: usize, utc: f64) -> f64 {
    solar_position(body, utc).length() / nav::AU * (695_700_000. / nav::star_radius(body))
}

fn star_tint(body: usize) -> Vec3 {
    // Late M dwarfs, partly white-balanced for the pilot's dark adaptation.
    match nav::system(body) {
        1 => Vec3::new(1., 0.61, 0.37),
        2 => Vec3::new(1., 0.47, 0.23),
        _ => Vec3::new(1., 0.966, 0.921),
    }
}

// Resolve a disc as soon as its angular radius reaches roughly one pixel.
fn resolvable(body: usize, id: usize, eye: DVec3, t: f64) -> bool {
    id != body
        && nav::system(id) == nav::system(body)
        && eye.distance(solar_position(id, t)) < BODIES[id].radius * 1100.
}
fn resolved_pair(body: usize, id: usize) -> bool {
    nav::parent(body) == Some(id) || nav::parent(id) == Some(body)
}

fn solar_flux(body: usize, utc: f64) -> f32 {
    nav::irradiance(body, utc) as f32
}

pub(crate) fn has_record(name: &str) -> bool {
    journal::path(name).is_file()
}
pub(crate) fn reserved(name: &str) -> bool {
    let path = journal::path(name.trim());
    path.exists()
        || ["bak", "expedition", "expedition.bak"]
            .iter()
            .any(|ext| path.with_extension(ext).exists())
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
    let mut pass = Passport::preview(name, walk);
    // Render checkpoints recorded by the real AFCS integration tests with
    // the same camera, streaming terrain and instruments as ordinary flight.
    if let Some(path) = std::env::var_os("STARFORGE_FLIGHT_REPLAY") {
        pass.log = journal::read(std::path::Path::new(&path))
            .expect("invalid flight recording")
            .expect("missing flight recording");
        pass.variant = pass.log.sim.vehicle.variant;
        pass.log.sim.warp = 0;
        pass.log.sim.auto_warp = false;
    }
    app.insert_resource(pass)
        .add_systems(PostStartup, |mut next: ResMut<NextState<GameState>>| {
            next.set(GameState::Voyage);
        });
    if name.eq_ignore_ascii_case("entry") && !walk {
        app.add_systems(
            OnEnter(GameState::Voyage),
            aero::preview
                .after(scene::enter)
                .run_if(bevy::ecs::schedule::common_conditions::run_once),
        );
    }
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
    terrain::install_surveys();
    scene::preload(app);
    planets::install(app);
    sky::install(app);
    clouds::install(app);
    strata::install(app);
    entry::install(app);
    ships::install_remote(app);
    ships::cabin::install(app);
    app.add_systems(
        Update,
        (dock::sync, suit::attend.after(dock::sync), frontier::sync)
            .after(fly)
            .run_if(in_state(GameState::Voyage)),
    );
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
                squad::transmit,
                ships::hotas::link,
                scene::sync,
                (ships::refresh_hull, ships::fit_gear).chain(),
                formation::sync,
                ships::animate,
                lighting::animate,
                avionics::refresh,
                console::animate,
                suit::animate,
                eva_kit::connect,
                hud::draw,
            )
                .chain()
                .in_set(GameSet::HudMain)
                .run_if(in_state(GameState::Voyage)),
        );
}

#[derive(PartialEq, Eq, Clone, Copy, Default)]
enum Panel {
    Afcs,
    #[default]
    None,
    Chart,
    Planet,
    Radio,
    Missions,
    Pause,
}
#[derive(PartialEq, Eq, Clone, Copy)]
enum Action {
    Afcs,
    Travel,
    Resume,
    Save,
    Exit,
    Chart,
    Missions,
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
            // Peak downward acceleration of the quintic is 10/√3 times
            // distance / duration². Keep a little lift even in lunar gravity.
            Self::Ascent { from } => {
                let gravity = BODIES[from.body].gravity as f32;
                (800. / (3_f32.sqrt() * 0.94 * gravity)).sqrt().max(8.5)
            }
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
    shutter: f32,
    landing: Option<LandingPulse>,
}

// Separate from the continuous engine oscillator. A touchdown starts at
// zero displacement even at the phase wrap or during a passenger handoff.
#[derive(Clone, Copy)]
struct LandingPulse {
    age: f32,
    gravity: f32,
}

impl CameraFeel {
    // All angular frequencies use tenths of a radian per second.
    // Advance their common clock by whole cycles at the wrap.
    fn advance_phase(&mut self, dt: f32) {
        self.shutter = dt.max(0.);
        self.phase = (self.phase + self.shutter).rem_euclid(std::f32::consts::TAU * 10.);
    }

    // Average a mechanical vibration over the frame. Taper frequencies
    // approaching Nyquist to keep long frames from showing a slow beat.
    fn vibration(&self, omega: f32, phase: f32) -> f32 {
        let half = self.shutter * (0.5 * omega);
        if half >= std::f32::consts::FRAC_PI_2 {
            return 0.;
        }
        let sinc = if half < 0.001 { 1. } else { half.sin() / half };
        let t = ((half - 1.) / (std::f32::consts::FRAC_PI_2 - 1.)).clamp(0., 1.);
        (self.phase * omega + phase - half).sin() * sinc * (1. - t * t * (3. - 2. * t))
    }

    fn sway(&self, omega: f32) -> f32 {
        self.vibration(omega, 0.)
    }
    fn heave(&self, omega: f32) -> f32 {
        self.vibration(omega, std::f32::consts::FRAC_PI_2)
    }

    fn touchdown(&mut self, body: usize) {
        let gravity = (BODIES[body].gravity as f32 / 9.81).sqrt().clamp(0.43, 1.1);
        self.landing = Some(LandingPulse { age: 0., gravity });
    }

    fn settle(&mut self, dt: f32) {
        if let Some(pulse) = &mut self.landing {
            pulse.age += dt.max(0.);
            if pulse.age >= 1.6 {
                self.landing = None;
            }
        }
    }

    fn compression(self) -> f32 {
        let Some(LandingPulse { age, gravity }) = self.landing else {
            return 0.;
        };
        // A damped stroke and a smaller signed rebound. Match the camera
        // to the same response instead of rectifying the pilot's motion.
        let amplitude = 0.47 + 0.53 * gravity;
        let omega = 11. + 4. * gravity;
        (amplitude * (omega * age).sin() * (-5.6 * age).exp()).clamp(-1., 1.)
    }
}

#[derive(Resource, Default)]
struct Flight {
    briefing: Option<usize>,
    station: Option<dock::Visit>,
    auto_vertical: bool,
    leader: Option<(u32, orbital::State)>,
    afcs_ui: hud::AfcsUi,
    auto_pace: bool,
    command: Option<dynamics::Command>,
    online: bool,
    fast_vote: bool,
    room_fast: bool,
    clock_sync: Option<f64>,
    arrival: Option<scene::Arrival>,
    target: usize,
    guidance: bool,
    jump_wait: f32,
    waypoint: [usize; 5],
    panel: Panel,
    // An archive screen may inspect the local planet without replacing a route.
    chart_preview: Option<usize>,
    globe: hud::atlas::Globe,
    desk: hud::Desk,
    bridge: coop::Bridge,
    crew: crew::Watch,
    instruments: missions::instruments::Session,
    rendezvous: Option<u32>,
    action: Option<Action>,
    cockpit: bool,
    helm: helm::Helm,
    hotas: ships::hotas::Controls,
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
    release_scan: bool,
    release_lift: bool,
    hidden: bool,
    gate: Option<gate::Portal>,
    course: Option<Course>,
    survey: Option<diversion::Survey>,
    guard: terrain::Guard,
    alignment: Option<handling::Alignment>,
    retracing: bool,
    approach_bank: f32,
    diversion: Option<diversion::Leg>,
    // Retain the streaming reference during an abort or vertical departure.
    // It never modifies the elevations or the plants under the ship.
    apron: Option<terrain::Landing>,
    terrain_alert: bool,
    bank: f32,
    checkpoint: f64,
    // Never serialize an intermediate jump or moving lift. A failed
    // observation checkpoint can be retried even after leaving its site.
    pending_checkpoint: Option<Box<Journal>>,
    mouse: Vec2,
    pointer_guard: u8,
    wheel_guard: f32,
    interlock: handling::Interlock,
    thrust: f32,
    // Persistent cruise control and an independent exterior camera boom.
    cruise: f32,
    inspecting: bool,
    boom: Vec2,
    zoom: f32,
    lens: inspection::Lens,
    attitude: handling::Attitude,
    boarding: boarding::Boarding,
    rooms: rooms::Systems,
    hand: touch::Pointer,
    liftoff: f32,
    feel: CameraFeel,
}
impl Flight {
    fn pause_controls(&mut self, keys: &ButtonInput<KeyCode>) {
        self.instruments.suspend();
        self.boarding.interrupt_hold(keys.pressed(KeyCode::KeyE));
        self.scan = 0.;
        self.liftoff = 0.;
        self.release_scan = keys.pressed(KeyCode::KeyR);
        self.release_lift = keys.pressed(KeyCode::Space);
    }
    fn site(&self) -> usize {
        self.waypoint.get(self.target).copied().unwrap_or(0)
    }
    fn cycle(&mut self, reverse: bool) {
        if let Some(id) = self.chart_preview.take() {
            self.target = id;
        }
        if let Some(selected) = self.waypoint.get_mut(self.target) {
            self.guidance = true;
            let count = sites::count(self.target);
            *selected = (*selected + if reverse { count - 1 } else { 1 }) % count;
        }
    }
    fn notify(&mut self, msg: impl Into<String>) {
        self.survey = None;
        self.notice = msg.into();
        self.notice_time = 4.5;
    }
    fn reset(&mut self) {
        self.alignment = None;
        self.retracing = false;
        self.approach_bank = 0.;
        self.survey = None;
        self.diversion = None;
        self.instruments = default();
        self.jump_wait = 0.;
        self.gate = None;
        self.velocity = Vec3::ZERO;
        self.mouse = Vec2::ZERO;
        self.attitude = default();
        self.interlock = default();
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
        self.lens = default();
        self.zoom = 0.;
        self.scan = 0.;
        self.feel = default();
    }
    fn warp(&self) -> f32 {
        jump::visual_progress(self).map_or(0., jump::envelope)
    }

    fn engine_power(&self, log: &Journal) -> f32 {
        if log.ground() {
            0.
        } else if matches!(self.course, Some(Course::Passage { .. })) {
            1.6
        } else if self.course.is_some() {
            // A vertical burn uses the belly ports, not the aft drives.
            0.
        } else {
            // All translations energize the same aft curvature field;
            // the forward channel alone is used by helm authority checks.
            (log.sim.vehicle.burn as f32).clamp(0., 1.).sqrt()
        }
    }
    fn set_course(&mut self, course: Course) {
        self.apron = None;
        // The vertical autopilot owns the thrust, not the inspection
        // camera. Keep the same focal length and pan through engagement.
        let hold = (self.inspecting && !matches!(course, Course::Passage { .. }))
            .then(|| (std::mem::take(&mut self.lens), self.zoom));
        self.reset();
        if let Some((lens, zoom)) = hold {
            self.inspecting = true;
            self.lens = lens;
            self.zoom = zoom;
        }
        self.progress = 0.;
        self.operation = course.label();
        self.course = Some(course);
    }
    fn clear_distant_apron(&mut self, ship: Position) {
        if self.apron.is_some_and(|a| {
            a.distance(ship.up) > 210. || ship.altitude - terrain::height(ship.body, ship.up) > 200.
        }) {
            self.apron = None;
        }
    }
    fn plotted(&self) -> Option<(usize, usize)> {
        self.guidance.then(|| (self.target, self.site()))
    }
    fn plot(&mut self, (body, index): (usize, usize)) {
        self.target = body;
        if let Some(site) = self.waypoint.get_mut(body) {
            *site = index;
        }
        self.guidance = true;
    }
    fn restore_chart(&mut self, log: &Journal) {
        self.target = log.ship.body;
        self.guidance = false;
        if let Some(site) = self.waypoint.get_mut(self.target) {
            *site = sites::near(log.ship).unwrap_or(0);
        }
        if let Some(route) = log.plotted {
            self.plot(route);
        }
    }
    fn save(&mut self, pass: &mut Passport, manual: bool) -> bool {
        let route = self.plotted();
        if self.save_chart(pass, manual, route) {
            return true;
        }
        // The terminal uses save_chart directly and rolls back failed
        // orders. Only non-transactional field progress belongs here.
        let mut pending = Box::new(pass.log.clone());
        pending.plotted = route;
        self.pending_checkpoint = Some(pending);
        false
    }
    fn before_exit(&mut self, pass: &mut Passport) -> bool {
        if self.crew.aboard() || (self.course.is_none() && !self.boarding.busy()) {
            return self.save(pass, false);
        }
        if let Some(stable) = self.pending_checkpoint.as_deref() {
            if !pass.write_journal(stable) {
                self.notify("上次记录尚未写入，请检查磁盘后重试退出");
                return false;
            }
            self.pending_checkpoint = None;
        }
        true
    }
    fn save_chart(
        &mut self,
        pass: &mut Passport,
        manual: bool,
        route: Option<(usize, usize)>,
    ) -> bool {
        let previous = pass.log.plotted;
        pass.log.plotted = route;
        if !pass.checkpoint() {
            pass.log.plotted = previous;
            self.notify("写入失败，已保留当前旅程。请检查磁盘并按 F5 重试");
            return false;
        }
        self.checkpoint = pass.log.elapsed;
        self.pending_checkpoint = None;
        if manual {
            self.notify(if pass.home.is_some() {
                "已保存写实宇宙航行记录"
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
    ship.world()
        + ship.frame()
            * (Quat::from_rotation_y(ship.yaw) * terrain::stance(ship) * ships::AIRLOCK).as_dvec3()
}
fn disembark(log: &mut Journal) -> bool {
    let landing = terrain::Landing::at(log.ship);
    for offset in [9., 6., 3., 0.] {
        let mut p = log.ship;
        let exit = terrain::stance(p) * (ships::AIRLOCK + Vec3::X * offset);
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
/// Cheap conservative reference for pilot aids. The controller may brake
/// on these five samples, but only the swept envelope can stop a low pass.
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
                if from.body != to.body {
                    log.track.arrival(from.body, to.body);
                    missions::arrive(log);
                }
            }
        }
        // Old pose fixtures remain useful for swept-volume and rig tests.
        // Only the fictional jump corridor prescribes a path in the game.
        #[cfg(not(test))]
        _ => unreachable!("local flight goes through the AFCS"),
        #[cfg(test)]
        Course::Descent { from } => {
            log.ship = handling::descend(from, t);
            if t >= 1. {
                land(log);
            }
        }
        // L always lands. A separate, deliberate takeoff settles into a
        // low hover, where the pilot decides whether to climb or fly level.
        #[cfg(test)]
        Course::Ascent { from } => {
            let climb = t.powi(3) * (10. + t * (6. * t - 15.));
            let floor = if from.pitch == 0. {
                0.
            } else {
                terrain::height(from.body, from.up)
            };
            log.ship = handling::ascend_over(from, climb, floor);
        }
    }
}
fn axis(keys: &ButtonInput<KeyCode>, a: KeyCode, b: KeyCode) -> f32 {
    keys.pressed(a) as u8 as f32 - keys.pressed(b) as u8 as f32
}
fn steer(log: &mut Journal, f: &mut Flight, keys: &ButtonInput<KeyCode>, mouse: Vec2, dt: f32) {
    dynamics::frame(log, f, keys, mouse, dt)
}

fn advance_course(
    pass: &mut Passport,
    f: &mut Flight,
    course: Course,
    keys: &ButtonInput<KeyCode>,
    brake: bool,
    dt: f32,
) {
    if let Course::Descent { from } | Course::Ascent { from } = course {
        f.course = None;
        f.retracing = false;
        f.alignment = None;
        f.diversion = None;
        f.operation = "";
        f.progress = 0.;
        if brake {
            dynamics::abort(&mut pass.log, f, keys);
            return;
        }
        let cmd = if matches!(course, Course::Descent { .. }) {
            dynamics::site(from, true)
        } else {
            pass.log.mode = Mode::Landed;
            f.interlock.brake(keys);
            dynamics::Command::Hover
        };
        dynamics::command(&mut pass.log, f, cmd);
        return;
    }
    pass.log.utc += dt as f64;
    let mut step = dt * rooms::course_rate(&pass.log, f) / course.duration();
    if matches!(course, Course::Passage { .. }) {
        step = step.min(0.055);
        if f.jump_wait > 0. && f.jump_wait < 12. && f.progress <= 0.46 {
            step = step.min(0.46 - f.progress);
        }
    }
    // The captain pays exactly once on crossing the irreversible threshold.
    if matches!(course, Course::Passage { .. })
        && f.progress < jump::IGNITION
        && f.progress + step >= jump::IGNITION
    {
        let v = &mut pass.log.sim.vehicle;
        let cost = v.jump_cost();
        if v.exotic_matter < cost {
            f.course = None;
            f.progress = 0.;
            f.operation = "";
            f.guidance = true;
            f.notify("跃迁中止 · 奇异物质不足 5%");
            return;
        }
        v.exotic_matter -= cost;
    }
    f.progress = (f.progress + step).min(1.);
    let before = pass.log.ship;
    trajectory(course, &mut pass.log, f.progress as f64);
    boarding::carry(&mut pass.log, f, before);
    f.auto_rates = if matches!(course, Course::Passage { .. }) {
        Vec2::ZERO
    } else {
        avionics::rates(before, pass.log.ship, dt)
    };
    if f.progress >= 1. {
        f.course = None;
        f.operation = "";
        f.progress = 0.;
        {
            pass.log.sim.reset_after_jump();
            f.velocity = Vec3::ZERO;
            f.bank = 0.;
            dynamics::initialize(&mut pass.log, f);
            let b = &BODIES[pass.log.ship.body];
            let landmark = sites::get(pass.log.ship.body, sites::near(pass.log.ship).unwrap_or(0));
            f.notify(format!("已抵达 {}   /   {}", b.name, landmark.label));
        }
        // The transit completion will checkpoint if we reach the
        // destination while the passenger is between decks.
        if !f.boarding.busy() {
            f.save(pass, false);
        }
    }
}

// Panels consume local input, but the vessel and mission share the same clock.
fn panel_tick(pass: &mut Passport, f: &mut Flight, focused: bool, dt: f32) {
    if f.arrival.is_some() || (!f.online && (!focused || f.panel == Panel::Pause)) {
        return;
    }
    let neutral = ButtonInput::default();
    pass.log.elapsed += dt as f64;
    rooms::tick(&mut pass.log, f, dt);
    if let Some(course) = f.course {
        advance_course(pass, f, course, &neutral, false, dt);
    } else {
        dynamics::frame(&mut pass.log, f, &neutral, Vec2::ZERO, dt);
    }
}

fn fly(
    time: Res<Time>,
    mut commands: Commands,
    mut next: ResMut<NextState<GameState>>,
    mut f: ResMut<Flight>,
    mut pass: ResMut<Passport>,
    keys: Res<ButtonInput<KeyCode>>,
    pointer: Res<AccumulatedMouseMotion>,
    wheel: Option<Res<AccumulatedMouseScroll>>,
    pixels_per_line: Option<Res<MouseScrollPixelsPerLine>>,
    buttons: Option<Res<ButtonInput<MouseButton>>>,
    mut windows: Query<(&Window, &mut CursorOptions)>,
    sfx: Res<crate::audio::Sfx>,
    reel: Option<Res<capture::Reel>>,
    scene: Option<Res<scene::Scene>>,
) {
    f.guard.variant = pass.variant;
    if !f.crew.aboard() {
        dynamics::initialize(&mut pass.log, &mut f);
    }
    use KeyCode::*;
    let dt = time.delta_secs().min(0.16);
    let press = |code| keys.just_pressed(code);
    f.interlock.release(&keys);
    use avionics::Control;
    f.crew.clear_input();
    let mut action = f.action.take();
    let focused = windows.iter().any(|(w, _)| w.focused && w.visible);
    if f.arrival.is_none() && (focused || f.briefing.is_some()) {
        let empty = ButtonInput::default();
        if frontier::handle(&mut pass, &mut f, if focused { &keys } else { &empty }) {
            panel_tick(&mut pass, &mut f, focused, dt);
            for (_, mut cursor) in &mut windows {
                cursor.visible = true;
                cursor.grab_mode = CursorGrabMode::None;
            }
            return;
        }
    }
    if f.station.is_some() && f.panel == Panel::None {
        f.command = None;
        if focused && press(Escape) && f.station.as_ref().is_none_or(|v| v.talking.is_none()) {
            f.panel = Panel::Pause;
        }
        let active = focused && f.panel == Panel::None;
        for (_, mut cursor) in &mut windows {
            cursor.visible = !active;
            cursor.grab_mode = if active {
                CursorGrabMode::Locked
            } else {
                CursorGrabMode::None
            };
        }
        if active {
            if press(F5) {
                f.save(&mut pass, true);
            }
            let motion = if f.pointer_guard > 0 {
                f.pointer_guard -= 1;
                Vec2::ZERO
            } else {
                pointer.delta
            };
            dock::update(&mut pass, &mut f, &keys, motion, dt);
        } else if f.online {
            dock::update(&mut pass, &mut f, &ButtonInput::default(), Vec2::ZERO, dt);
        }
        return;
    }
    if f.panel != Panel::Afcs {
        f.afcs_ui.rescue_confirm = false;
    }
    if focused && !f.crew.aboard() && f.arrival.is_none() {
        if f.panel == Panel::None && press(KeyB) && dock::enter(&pass.log, &mut f) {
            f.pointer_guard = 3;
            return;
        }
        if press(KeyY)
            && matches!(
                f.panel,
                Panel::None | Panel::Afcs | Panel::Chart | Panel::Planet
            )
        {
            action = Some(if f.panel == Panel::Afcs {
                Action::Resume
            } else {
                Action::Afcs
            });
        }
        if f.panel == Panel::None && pass.log.walker.is_none() {
            hud::afcs::shortcuts(&keys, &mut f, &pass.log);
            if press(F6) {
                f.command = Some(dynamics::Command::Power(!pass.log.sim.vehicle.powered));
            }
            if press(F7) {
                f.command = Some(dynamics::Command::Mode(
                    if pass.log.sim.mode == dynamics::Mode::Manual {
                        dynamics::Mode::Assist
                    } else {
                        dynamics::Mode::Manual
                    },
                ));
            }
        }
        if let Some(cmd) = f.command.take() {
            dynamics::command(&mut pass.log, &mut f, cmd);
        }
    }
    if f.crew.delegated && (!focused || f.panel != Panel::None) {
        f.crew.require_release = true;
    }
    // Trackpads can deliver dozens of pixels for a fraction of a notch.
    let ratio = pixels_per_line.as_deref().copied().unwrap_or_default();
    let wheel = wheel
        .map(|w| w.to_lines(&ratio).delta.y)
        .filter(|y| y.is_finite())
        .unwrap_or(0.)
        .clamp(-3., 3.);
    // Menus and focus changes unlock the cursor independently of the
    // cockpit and deck. Ignore the warp and two following motion batches.
    f.pointer_guard = if !focused {
        4
    } else if f.panel != Panel::None {
        3
    } else {
        f.pointer_guard.saturating_sub(1)
    };
    let buttons = buttons.as_deref().filter(|_| f.pointer_guard == 0);
    let mut command = None;
    let previous_cruise = f.cruise;
    let was_active = f.helm.active();
    let seated = f.cockpit && pass.log.walker.is_none() && !f.boarding.busy();
    if focused && press(F8) && f.arrival.is_none() && matches!(f.panel, Panel::Radio | Panel::None)
    {
        if f.panel == Panel::Radio && f.bridge.desk {
            f.panel = Panel::None;
            f.bridge.desk = false;
            return;
        }
        f.panel = Panel::Radio;
        f.bridge.desk = true;
    }
    if press(KeyO) && focused && f.panel == Panel::None && f.arrival.is_none() {
        f.bridge.desk = false;
        f.panel = Panel::Radio;
    }
    if (f.bridge.linked() || f.crew.missing) && f.panel == Panel::None {
        f.pause_controls(&keys);
        f.velocity = Vec3::ZERO;
        f.mouse = Vec2::ZERO;
        if press(Escape) || press(KeyK) {
            f.panel = Panel::Radio;
            f.bridge.desk = true;
        }
        return;
    }
    if focused
        && press(F6)
        && f.panel == Panel::None
        && !f.crew.aboard()
        && pass.log.mode == Mode::Walk
        && !f.boarding.busy()
    {
        f.crew.board_key = true;
    }
    let open_desk = focused
        && f.arrival.is_none()
        && ((press(KeyK) && matches!(f.panel, Panel::None | Panel::Pause))
            || action == Some(Action::Missions));
    if open_desk && f.crew.aboard() {
        f.notify("乘舰期间可用 F8 远征，离舰归船后继续个人业务");
        return;
    }
    if open_desk {
        f.panel = Panel::Missions;
        f.desk.open(&pass.log);
        f.notice.clear();
        f.notice_time = 0.;
    }
    // Keep a click on a contract or a route out of the cockpit, even on
    // the frame that closes the desk.
    if f.panel == Panel::Missions {
        panel_tick(&mut pass, &mut f, focused, dt);
        f.pause_controls(&keys);
        f.helm.reset();
        f.hand.cancel(keys.pressed(AltLeft));
        f.mouse = Vec2::ZERO;
        for (_, mut cursor) in &mut windows {
            cursor.visible = true;
            cursor.grab_mode = CursorGrabMode::None;
        }
        if !focused {
            return;
        }
        // A released button belongs to the previous UI frame. A subsequent
        // close key must not swallow the order, or hide a failed transaction.
        if let Some(cmd) = f.desk.pending.take() {
            if !missions::execute(&mut pass, &mut f, cmd) {
                return;
            }
            crate::audio::play(&mut commands, sfx.click.clone(), 0.33, Some(1.07));
        }
        if press(Escape) && f.desk.back() {
            return;
        }
        if !open_desk && (press(KeyK) || press(Escape) || action == Some(Action::Resume)) {
            f.panel = Panel::None;
        }
        return;
    }
    let close_console = (was_active || f.hand.active) && press(Escape);
    let alt = keys.pressed(AltLeft);
    let on_deck =
        boarding::inside(&pass.log) && !f.boarding.busy() && f.boarding.eva_position().is_none();
    let mut clicked = None;
    let mut latch = false;
    if !on_deck
        || !focused
        || f.panel != Panel::None
        || f.arrival.is_some()
        || close_console
        || keys.any_just_pressed([KeyF, KeyM, KeyT, KeyP])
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
        let command = f.hand.press(buttons);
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
                        f.save(&mut pass, false);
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
        || keys.any_just_pressed([KeyF, KeyP, KeyM, KeyT])
    {
        f.helm.reset();
    } else if let Some((window, _)) = windows.iter().find(|(w, _)| w.focused && w.visible)
        && let Some((id, steps)) = f.helm.update(
            &keys,
            buttons,
            window.cursor_position(),
            wheel,
            Vec2::new(window.width(), window.height()),
            dt,
        )
    {
        f.hotas.touch(id);
        command = avionics::actuate(&mut f, &pass.log, id, steps);
        crate::audio::play(
            &mut commands,
            sfx.click.clone(),
            0.31,
            Some(if (6..12).contains(&id) { 1.28 } else { 0.91 }),
        );
        action = match command {
            Some(Control::Autopilot) => {
                if let Some(cmd) = hud::afcs::pilot_key(&pass.log, &f).2 {
                    dynamics::command(&mut pass.log, &mut f, cmd);
                    None
                } else {
                    Some(Action::Afcs)
                }
            }
            Some(Control::Afcs) => Some(Action::Afcs),
            Some(Control::Chart) => Some(Action::Chart),
            Some(Control::Transfer) => Some(Action::Travel),
            Some(Control::Save) => Some(Action::Save),
            _ => action,
        };
        if matches!(action, Some(Action::Afcs | Action::Chart)) {
            let view = f.helm.view(f.head, 82. + f.pilot_zoom);
            f.hotas.open_after_touch(id, view);
        }
    }
    if buttons
        .is_some_and(|b| b.just_pressed(MouseButton::Left) || b.just_pressed(MouseButton::Right))
        && let Some(id) = f.helm.pressed
    {
        f.hotas.touch(id);
    }
    let brake = keys.pressed(KeyX) || press(KeyX) || command == Some(Control::Brake);
    if pass.log.mode == Mode::Landed && (brake || f.panel != Panel::None || !focused) {
        f.interlock.brake(&keys);
        f.liftoff = 0.;
    }
    // A disabled hold must never arm a different action as the flight
    // phase changes, e.g. starting a takeoff with a press from final approach.
    if let Some(id) = f.helm.pressed
        && avionics::control(id).unavailable(&f, &pass.log).is_some()
    {
        f.helm.cancel_press();
    }
    // Do not route chat, address or room-code keystrokes to flight controls.
    if f.panel == Panel::Radio {
        panel_tick(&mut pass, &mut f, focused, dt);
        f.pause_controls(&keys);
        f.helm.reset();
        f.hand.cancel(alt);
        f.mouse = Vec2::ZERO;
        if press(Escape) {
            f.panel = Panel::None;
            f.bridge.desk = false;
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
    } else if press(KeyT)
        && focused
        && f.arrival.is_none()
        && matches!(
            f.panel,
            Panel::None | Panel::Chart | Panel::Planet | Panel::Afcs
        )
    {
        if f.panel == Panel::Planet {
            action = Some(Action::Resume);
        } else {
            f.panel = Panel::Planet;
            f.globe = default();
            action = None;
        }
    } else if press(KeyM) && f.panel != Panel::Pause && f.arrival.is_none() {
        action = Some(if f.panel == Panel::Chart {
            Action::Resume
        } else {
            Action::Chart
        });
    }
    if !matches!(f.panel, Panel::Pause | Panel::Planet) && f.arrival.is_none() {
        for (i, key) in [
            Digit1, Digit2, Digit3, Digit4, Digit5, Digit6, Digit7, Digit8, Digit9,
        ]
        .into_iter()
        .enumerate()
        {
            if i < 3
                && f.panel == Panel::None
                && pass.log.walker.is_none()
                && keys.any_pressed([ShiftLeft, ShiftRight])
            {
                continue;
            }
            if press(key) && f.course.is_none() {
                f.chart_preview = None;
                f.target = i;
                f.guidance = true;
            }
        }
        if press(Tab) && f.course.is_none() && f.panel == Panel::Chart {
            f.cycle(keys.any_pressed([ShiftLeft, ShiftRight]));
        }
        if press(KeyG)
            && f.guidance
            && focused
            && matches!(f.panel, Panel::None | Panel::Chart)
            && f.course.is_none()
        {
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
        Some(Action::Resume) => {
            f.chart_preview = None;
            f.panel = Panel::None;
        }
        Some(Action::Afcs) => f.panel = Panel::Afcs,
        Some(Action::Chart) => f.panel = Panel::Chart,
        Some(Action::Save) => {
            if f.crew.aboard() || (f.course.is_none() && !f.boarding.busy()) {
                f.save(&mut pass, true);
            } else {
                f.notify("航行中，抵达后将自动保存");
            }
        }
        Some(Action::Exit) => {
            // Preserve the last stable checkpoint if the user exits mid-course.
            if f.before_exit(&mut pass) {
                next.set(GameState::Menu);
            }
            return;
        }
        Some(Action::Travel)
            if pass.log.sim.stage != dynamics::Stage::Docked
                && !brake
                && focused
                && f.course.is_none()
                && begin_trip(&mut f, &pass.log) =>
        {
            crate::audio::play(&mut commands, sfx.warp.clone(), 0.45, None);
        }
        _ => {}
    }
    // Resuming a station visit must not also pass that keypress to the helm.
    if f.station.is_some() && f.panel == Panel::None {
        f.pointer_guard = 3;
        return;
    }
    let playing = f.panel == Panel::None && focused;
    if !playing {
        f.helm.reset();
        f.hand.cancel(alt);
    }
    let using_console =
        was_active || f.helm.blocks_steering() || f.hand.blocks_look() || f.pointer_guard > 0;
    if using_console {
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
        f.pause_controls(&keys);
        panel_tick(&mut pass, &mut f, focused, dt);
        return;
    }
    f.release_scan &= keys.pressed(KeyR);
    f.release_lift &= keys.pressed(Space);
    if press(KeyH) {
        f.hidden = !f.hidden;
    }
    if press(KeyF) {
        f.cockpit = !f.cockpit;
        f.pilot_zoom = 0.;
        f.head = Vec2::ZERO;
        f.inspecting = false;
        f.lens = default();
        f.zoom = 0.;
        if f.cockpit && pass.log.walker.is_none() && f.survey.is_none() {
            f.notify("按住左 Alt 或按 C 操作仪表   ·   右键环视");
        }
    }
    let walking = pass.log.walker.is_some();
    if press(KeyP) && !walking {
        f.inspecting = !f.inspecting;
        f.cockpit = false;
        let inspecting = f.inspecting;
        if f.survey.is_none() {
            f.notify(if inspecting {
                "环绕观察  ·  滚轮变焦  ·  右键拖动画面  ·  中键复位  ·  P 退出"
            } else {
                "已返回驾驶视角"
            });
        }
    }
    let right = !using_console && buttons.is_some_and(|b| b.pressed(MouseButton::Right));
    let automatic = !walking && pass.log.sim.mode == dynamics::Mode::Autopilot;
    let reset_view = buttons.is_some_and(|b| b.just_pressed(MouseButton::Middle));
    let free_look = right || (automatic && !using_console);
    let orbit = !walking && !f.cockpit && (f.inspecting || free_look);
    let looking = !walking && f.cockpit && free_look;
    // A zoom or dial gesture may keep sending inertial wheel events after
    // release. Wait for a quiet gap before handing the wheel to cruise.
    let view_change =
        press(KeyP) || press(KeyF) || buttons.is_some_and(|b| b.just_released(MouseButton::Right));
    if wheel == 0. {
        f.wheel_guard = (f.wheel_guard - dt).max(0.);
    } else if f.wheel_guard > 0.
        || looking
        || orbit
        || view_change
        || was_active
        || f.helm.active()
        || brake
        || keys.pressed(KeyS)
    {
        f.wheel_guard = 0.1;
    }
    let wheel = if using_console { 0. } else { wheel };
    // The pilot turns their head about the seat eye point, independent
    // of angular momentum, thrust and the exterior inspection boom.
    if automatic && reset_view && !using_console && !f.inspecting {
        f.head = Vec2::ZERO;
        f.pilot_zoom = 0.;
        f.boom = Vec2::new(0., 0.235);
        f.zoom = 0.;
    }
    if looking && !(automatic && reset_view) {
        f.head.x = (f.head.x - pointer.delta.x * 0.003).clamp(-1.65, 1.65);
        f.head.y = (f.head.y - pointer.delta.y * 0.003).clamp(-1.48, 0.84);
        f.pilot_zoom = (f.pilot_zoom - wheel * 2.).clamp(-14., 8.);
    } else if !automatic {
        f.head *= (-9. * dt).exp();
        if f.head.length_squared() < 1e-7 {
            f.head = Vec2::ZERO;
        }
    }
    if orbit {
        if !using_console && reel.is_none() && (!automatic || !reset_view || f.inspecting) {
            f.orbit(pointer.delta, wheel, right, reset_view);
        }
    } else if !automatic {
        let goal = Vec2::new(0., 0.235);
        f.boom.x = (f.boom.x + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU)
            - std::f32::consts::PI;
        // Open a long inspection lens before swinging back to chase.
        let swing = dt * (1. - f.lens.weight()).powi(2);
        f.boom = f.boom.lerp(goal, 1. - (-4.3 * swing).exp());
        if f.boom.x.abs() < 0.0001 {
            f.boom.x = 0.;
        }
        f.zoom *= (-5. * swing).exp();
        if !looking
            && !automatic
            && !walking
            && !pass.log.ground()
            && f.course.is_none()
            && f.gate.is_none()
            && f.wheel_guard == 0.
            && wheel != 0.
        {
            f.cruise = (f.cruise + wheel * 0.1).clamp(0., 1.);
            let rate = (f.cruise * 100.).round();
            f.notify(format!("巡航油门   {rate:.0}%   ·   X 制动"));
        }
    }
    f.settle_lens(dt);
    f.notice_time -= dt;
    if f.notice_time <= 0. {
        f.notice.clear();
        if f.pending_checkpoint.is_some() {
            f.notice
                .push_str("有记录尚未写入   ·   检查磁盘，停稳后按 F5");
        }
    }
    pass.log.elapsed += dt as f64;
    rooms::tick(&mut pass.log, &mut f, dt);
    // Advance camera feel phase, decay touchdown impact, and blend reentry/thrust buffet.
    f.feel.advance_phase(dt);
    f.feel.settle(dt);
    let buffet = aero::Reading::sample(&pass.log, &f).map_or(0., aero::Reading::buffet);
    let target_shake = match f.course {
        Some(Course::Passage { .. }) => 0.14 + 0.55 * jump::envelope(f.progress),
        Some(Course::Ascent { .. }) => 0.28 * (1. - f.progress * 0.65),
        Some(Course::Descent { .. }) => buffet * 0.85 + 0.08 * (1. - f.progress),
        None if pass.log.mode == Mode::Flight => buffet * 0.90 + (f.thrust - 1.15).max(0.) * 0.18,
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
    let pan = f
        .boarding
        .pan(pass.log.walker, right && reel.is_none(), pointer.delta, dt);
    if pan {
        // Do not feed a previous walk turn into this frame's free look.
        f.mouse = Vec2::ZERO;
    }
    // Mouse motion is accumulated for the whole frame. The last drag
    // packet can arrive on the same frame as button-up.
    let released_pan = walking && buttons.is_some_and(|b| b.just_released(MouseButton::Right));
    let mouse = if using_console || pan || released_pan {
        Vec2::ZERO
    } else {
        pointer.delta
    };
    // The pendant and pilot chair use the very same hold/release logic
    // as the keyboard. Never synthesize a global key for another system.
    let mut held;
    let controls = if !walking && brake && keys.pressed(KeyE) {
        // A brake request has priority while the pilot is still in the seat.
        held = keys.clone();
        held.release(KeyE);
        &held
    } else if latch {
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
    if f.boarding.eva_position().is_some() {
        dynamics::frame(
            &mut pass.log,
            &mut f,
            &ButtonInput::default(),
            Vec2::ZERO,
            dt,
        );
        f.crew.clear_input();
        f.scan = 0.;
        f.instruments = default();
        return;
    }
    let brakes = keys.pressed(KeyX) || command == Some(Control::Brake) || f.avionics.braking;
    let remote_press = f.crew.landing_press();
    f.crew.captain_brake(brakes);
    if !walking
        && keys.any_pressed([KeyW, KeyS, KeyA, KeyD, Space, ControlLeft])
        && let Some(c) = &mut f.crew.remote
    {
        c.brake = false;
        c.boost = false;
        c.landing = false;
    }
    let seated_mate = f.boarding.copilot();
    f.crew.input(&keys, seated_mate);
    if occupied || f.course.is_some() || f.boarding.busy() {
        f.scan = 0.;
        f.instruments = default();
    }
    if occupied {
        f.liftoff = 0.;
    } else if walking {
        boarding::on_foot(&mut pass.log, &mut f, &keys, mouse, dt, &mut commands, &sfx);
    }
    // A cockpit brake, or an abort from an automatic approach, must
    // suppress the same held inputs as X in manual flight.
    if !walking
        && !occupied
        && brake
        && f.course.is_none()
        && matches!(
            pass.log.sim.stage,
            dynamics::Stage::Descent | dynamics::Stage::Approach
        )
    {
        dynamics::abort(&mut pass.log, &mut f, &keys);
        return;
    }
    if !walking && !occupied && f.course.is_none() && command == Some(Control::Brake) {
        f.interlock.brake(&keys);
        f.avionics.braking = true;
    }
    if let Some(course) = f.course {
        if matches!(course, Course::Passage { .. })
            && f.progress < jump::IGNITION
            && !walking
            && !occupied
            && (press(KeyX) || command == Some(Control::Brake))
        {
            f.interlock.brake(&keys);
            f.course = None;
            f.progress = 0.;
            f.operation = "";
            f.guidance = true;
            f.notify("跃迁充能已取消");
            return;
        }
        advance_course(&mut pass, &mut f, course, &keys, brake, dt);
        return;
    }
    let p = pass.log.ship;
    let local_land = !walking && !occupied && (press(KeyL) || command == Some(Control::Landing));
    let delegated = f
        .crew
        .remote
        .filter(|c| remote_press && c.landing && f.gate.is_none())
        .map(|c| (c.epoch, c.permit));
    let intent = if automatic || orbit || looking || view_change {
        Vec2::ZERO
    } else {
        mouse
    };
    let manual_override = !automatic
        && !walking
        && !occupied
        && (keys.any_pressed([KeyW, KeyA, KeyS, KeyD, ControlLeft, Space])
            || intent.length_squared() > 0.);
    let pilot_override = f
        .crew
        .remote
        .is_some_and(|c| c.controls != [0; 5] || c.lift || c.brake);
    // Brake overrides both a ready worker result and a simultaneous
    // confirmation key. A movement command discards any prior survey.
    let veto = brake
        || f.crew.remote.is_some_and(|c| c.brake)
        || (f.survey.is_some() && (manual_override || pilot_override));
    if pass.log.sim.stage != dynamics::Stage::Docked
        && (local_land || delegated.is_some())
        && !veto
        && pass.log.mode == Mode::Flight
        && !matches!(
            pass.log.sim.stage,
            dynamics::Stage::Approach | dynamics::Stage::Descent
        )
    {
        if !crate::voyage::nav::landable(p.body) {
            f.notify("无固体表面   ·   保持安全轨道");
        } else if terrain::is_water(p) {
            f.notify("着陆点位于水面，请移向陆地或在星图标记参考点");
        } else {
            let pool = scene
                .is_some()
                .then(bevy::tasks::AsyncComputeTaskPool::try_get)
                .flatten()
                .map(|pool| &**pool);
            f.request_landing(
                p,
                pass.variant,
                if local_land { None } else { delegated },
                pool,
            );
        }
        return;
    }
    f.survey_step(
        &pass.log,
        pass.variant,
        brake || manual_override || pilot_override,
        scene.is_some(),
    );
    // An asynchronous preflight can engage descent during this update.
    // Do not apply one last frame of manual lateral motion afterwards.
    if f.course.is_some() {
        return;
    }
    f.guard.variant = pass.variant;
    if scene.is_some() && !pass.log.ground() {
        let velocity = f.velocity;
        f.guard.prepare(pass.log.ship, velocity);
    }
    if pass.log.ground() || walking || occupied {
        let (crew_keys, turn) = crew::combine(&f, &ButtonInput::default(), Vec2::ZERO, dt);
        steer(&mut pass.log, &mut f, &crew_keys, turn, dt);
    }
    if occupied {
        return;
    }
    let p = pass.log.ship;
    if pass.log.mode == Mode::Landed {
        if press(KeyL) {
            f.notify("已着陆   ·   按住空格垂直起飞");
        }
        let lift = !brake && (f.interlock.read(&keys)[4] || f.crew.remote.is_some_and(|p| p.lift));
        if f.crew.lock {
            if lift || command == Some(Control::Landing) {
                f.notify("起飞联锁   ·   请全员返回内舱并等待报到");
            }
            f.liftoff = 0.;
            return;
        }
        f.liftoff = if lift && !f.release_lift {
            f.liftoff + dt
        } else {
            0.
        };
        let crewed = !f.crew.manifest.is_empty();
        if crewed {
            if command == Some(Control::Landing) {
                f.notify("同舰起飞   ·   请按住空格，等待全员确认舱门关闭");
            }
            if f.liftoff > 0. {
                f.crew.arm();
            }
            if !f.crew.ready {
                return;
            }
        }
        if !brake && (f.liftoff >= 0.65 || (!crewed && command == Some(Control::Landing))) {
            f.interlock.brake(&keys);
            dynamics::command(&mut pass.log, &mut f, dynamics::Command::Hover);
            crate::audio::play(&mut commands, sfx.takeoff.clone(), 0.5, None);
        }
        return;
    }
    if pass.log.sim.stage == dynamics::Stage::Docked {
        if !walking {
            steer(
                &mut pass.log,
                &mut f,
                &ButtonInput::default(),
                Vec2::ZERO,
                dt,
            );
        }
        return;
    }
    if !walking && !brake && (press(KeyI) || command == Some(Control::Wormhole)) {
        if f.gate.take().is_some() {
            f.notify("返航通道已关闭");
        } else if pass.log.ground() || p.altitude - terrain::height(p.body, p.up) < 1000. {
            f.notify("请升至离地 1 km 以上再开启虫洞");
        } else {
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
    if !walking && !pass.log.ground() {
        if f.crew.remote.is_some() {
            let (combined, turn) = crew::combine(&f, &keys, intent, dt);
            steer(&mut pass.log, &mut f, &combined, turn, dt);
        } else {
            steer(&mut pass.log, &mut f, &keys, intent, dt);
        }
    }
    if !walking && previous_cruise > 0. && f.cruise == 0. && (brake || keys.pressed(KeyS)) {
        f.notify(if brake {
            "巡航已取消   ·   制动"
        } else {
            "巡航已取消"
        });
        f.notice_time = 1.5;
    }
    if let Some(portal) = f.gate.as_mut() {
        if portal.cross(pass.log.ship.world()) {
            f.reset();
            if f.save(&mut pass, false) {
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
    if !f.boarding.busy() && missions::instruments::update(&mut pass.log, &mut f, &keys, dt) {
        f.save(&mut pass, false);
    }
    let scanning =
        (keys.pressed(KeyR) && !f.release_scan) || matches!(f.helm.pressed, Some(4 | 22));
    if scanning
        && f.boarding.jump_height == 0.
        && pass.log.mode != Mode::Landed
        && !boarding::inside(&pass.log)
        && (!f.crew.aboard() || !boarding::deck::on_platform(&pass.log))
    {
        let old = f.scan;
        f.scan = (old + dt * f.bridge.gain.max(1.) / pass.log.ops.scan_time()).min(1.);
        if old < 1. && f.scan >= 1. {
            f.notify(missions::scan(&mut pass.log));
            crate::audio::play(&mut commands, sfx.scan.clone(), 0.45, None);
            f.save(&mut pass, false);
        }
    } else {
        f.scan = 0.;
    }
    if pass.log.elapsed - f.checkpoint > 90. {
        f.checkpoint = pass.log.elapsed;
        f.save(&mut pass, false);
    }
}

#[cfg(test)]
mod tests;
