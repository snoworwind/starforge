//! The flight deck consumes the same ship, journal and guidance state as
//! manual flight. Controls request actions here, not edits to the save file.
use super::{
    BODIES, Course, Flight, Journal, Passport, Position, console, instruments, nav, rooms, scope,
    ships, sites, terrain,
};
use bevy::{
    asset::RenderAssetUsages,
    image::ImageSampler,
    prelude::*,
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Control {
    Brake,
    Guide,
    Landing,
    Chart,
    Afcs,
    Scan,
    Lights,
    Throttle,
    Dimmer,
    Lens,
    Destination,
    Site,
    Limiter,
    Slower,
    Faster,
    Precision,
    Transfer,
    Wormhole,
    Save,
    Search,
    Flood,
    Beacon,
    Night,
    Hold,
    Level,
    Range,
    Autopilot,
}
use Control::*;

/// LCDs, then the two sets of rotary encoders, then the two six-key banks.
/// Each bank is numbered from the ship's centreline out.
const CONTROLS: [Control; console::COUNT] = [
    Brake,
    Guide,
    Landing,
    Chart,
    Scan,
    Lights,
    Throttle,
    Dimmer,
    Lens,
    Destination,
    Site,
    Limiter,
    Slower,
    Faster,
    Brake,
    Precision,
    Guide,
    Lights,
    Chart,
    Transfer,
    Landing,
    Wormhole,
    Scan,
    Save,
    Search,
    Flood,
    Beacon,
    Night,
    Hold,
    Level,
    Range,
    Autopilot,
];

pub(super) fn control(id: usize) -> Control {
    CONTROLS[id]
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum FloodMode {
    #[default]
    Auto,
    On,
    Off,
}
impl FloodMode {
    pub fn enabled(self, clearance: f64) -> bool {
        match self {
            Self::Auto => clearance < 160.,
            Self::On => true,
            Self::Off => false,
        }
    }
}

pub(super) struct Avionics {
    pub search: bool,
    pub flood: FloodMode,
    pub beacon: bool,
    pub night: bool,
    pub hold: Option<f64>,
    pub level: bool,
    pub zoom: u8,
    pub lights: bool,
    pub guide: bool,
    pub brightness: f32,
    pub limit: f32,
    pub braking: bool,
    pub dials: [f32; 6],
    indicators: u32,
}
impl Default for Avionics {
    fn default() -> Self {
        Self {
            search: false,
            flood: FloodMode::Auto,
            beacon: true,
            night: false,
            hold: None,
            level: false,
            zoom: 0,
            lights: true,
            guide: true,
            brightness: 1.,
            limit: 1.,
            braking: false,
            dials: [0.; 6],
            indicators: 0,
        }
    }
}
impl Avionics {
    pub fn screen_gain(&self) -> f32 {
        self.brightness * if self.night { 0.52 } else { 1. }
    }
    pub fn active(&self, id: usize) -> bool {
        self.indicators & (1 << id) != 0
    }
}

impl Control {
    /// Suppress the confirmation cue whenever the command would be refused.
    pub fn unavailable(self, f: &Flight, log: &Journal) -> Option<&'static str> {
        let manual = f.course.is_none() && !log.ground();
        if log.sim.mode == super::dynamics::Mode::Autopilot
            && matches!(
                self,
                Throttle | Slower | Faster | Precision | Limiter | Hold | Level
            )
        {
            return Some("自动驾驶中，按 F7 手动接管");
        }
        match self {
            Autopilot if log.sim.stage == super::dynamics::Stage::Docked => {
                Some("已锁定 · 请先解除对接")
            }
            Autopilot if f.gate.is_some() => Some("请先关闭虫洞"),
            Autopilot | Landing | Transfer | Wormhole | Scan if f.course.is_some() => {
                Some("自动航行中，暂不可用")
            }
            Landing if log.ground() => None,
            Landing
                if matches!(
                    log.sim.stage,
                    super::dynamics::Stage::Approach | super::dynamics::Stage::Descent
                ) =>
            {
                Some("正在自动降落，按 X 中止")
            }
            Landing if !crate::voyage::nav::landable(log.ship.body) => Some("无固体表面，无法降落"),
            Landing if terrain::is_water(log.ship) => Some("水面无法降落，请移向陆地"),
            Brake if matches!(f.course, Some(Course::Descent { .. })) => None,
            Brake
                if matches!(f.course, Some(Course::Passage { .. }))
                    && f.progress < super::jump::IGNITION =>
            {
                None
            }
            Brake | Throttle | Slower | Faster | Precision | Limiter | Scan if !manual => {
                Some("请在手动飞行时操作")
            }
            Throttle | Slower | Faster if f.gate.is_some() => Some("虫洞引导中，请用 W 驶入"),
            Hold | Level if !manual || f.gate.is_some() => Some("请在手动飞行时操作"),
            Destination | Site if f.course.is_some() => Some("请在航行结束后更改目标"),
            _ => None,
        }
    }

    pub fn label(self, f: &Flight, log: &Journal) -> String {
        let a = &f.avionics;
        let pct = |v: f32| (v * 100.).round() as u32;
        let state = |v| if v { "开" } else { "关" };
        match self {
            Brake if matches!(f.course, Some(Course::Descent { .. })) => "中止自动降落".into(),
            Brake if matches!(f.course, Some(Course::Passage { .. })) => "取消跃迁充能".into(),
            Brake => "制动并清零巡航油门".into(),
            Guide => format!("飞行指引  ·  {}", state(a.guide)),
            Landing if log.ground() => "按住起飞至低空悬停".into(),
            Landing => "按住启动自动降落".into(),
            Chart => "左键星图  ·  右键飞控计算机".into(),
            Afcs => "飞控计算机".into(),
            Autopilot => format!(
                "自动驾驶 · 左键{} / 右键飞控",
                super::hud::afcs::pilot_key(log, f).0
            ),
            Scan => "按住观测当前天体".into(),
            Lights => format!("舱内照明  ·  {}", state(a.lights)),
            Throttle => format!("巡航油门  ·  {}%", pct(f.cruise)),
            Dimmer => format!("仪表亮度  ·  {}%", pct(a.brightness)),
            Lens => format!("驾驶视野  ·  {:.0}°", 82. + f.pilot_zoom),
            Destination => format!("目标天体  ·  {}", BODIES[f.target].name),
            Site => format!("参考点  ·  {}", sites::get(f.target, f.site()).label),
            Limiter => format!("限速  ·  {}%", pct(a.limit)),
            Slower => format!("减小油门  ·  当前 {}%", pct(f.cruise)),
            Faster => format!("增加油门  ·  当前 {}%", pct(f.cruise)),
            Precision if a.limit < 1. => "恢复全速".into(),
            Precision => "精细操纵  ·  限速 10%".into(),
            Transfer => format!(
                "对准后按住跃迁  ·  {}",
                sites::get(f.target, f.site()).label
            ),
            Wormhole if f.gate.is_some() => "按住关闭虫洞".into(),
            Wormhole => "按住开启返航虫洞".into(),
            Save => "保存当前航程".into(),
            Search => format!("前向探照灯  ·  {}", state(a.search)),
            Flood => format!(
                "着陆泛光灯  ·  {}",
                match a.flood {
                    FloodMode::Auto => "自动（160 米以下）",
                    FloodMode::On => "开",
                    FloodMode::Off => "关",
                }
            ),
            Beacon => format!("航行灯与防撞闪灯  ·  {}", state(a.beacon)),
            Night => format!("夜航红光与仪表减光  ·  {}", state(a.night)),
            Hold => a.hold.map_or_else(
                || "保持当前海拔".into(),
                |h| format!("解除定高  ·  {h:.0} 米"),
            ),
            Level => format!("俯仰回平  ·  {}", state(a.level)),
            Range => format!("北向地形图  ·  {} 倍", 1_u32 << (a.zoom * 2)),
        }
    }
}

/// The hardware and the keyboard share the very same state transitions.
pub(super) fn toggle_hold(f: &mut Flight, log: &Journal) {
    if let Some(reason) = Hold.unavailable(f, log) {
        f.notify(reason);
    } else if log.sim.mode != super::dynamics::Mode::Assist {
        f.notify("按 F7 切换到辅助驾驶后再定高");
    } else if f.avionics.hold.take().is_none() {
        f.avionics.hold = Some(log.ship.altitude);
        f.avionics.braking = false;
        f.notify("定高已接通 · U、空格或左 Ctrl 解除");
    } else {
        f.notify("已解除定高");
    }
}

/// Return the command to feed through the regular flight interlocks.
pub(super) fn actuate(f: &mut Flight, log: &Journal, id: usize, steps: i32) -> Option<Control> {
    let key = control(id);
    // A fast drag can traverse the entire throttle in one rendered frame.
    let delta = steps.clamp(-20, 20);
    if let Some(reason) = key.unavailable(f, log) {
        f.notify(reason);
        return None;
    }
    match key {
        Brake if f.course.is_some() => return Some(Brake),
        Brake => {
            f.cruise = 0.;
            f.avionics.braking = true;
            f.avionics.hold = None;
            return Some(Brake);
        }
        Throttle | Slower | Faster => {
            let amount = match key {
                Slower => -0.1,
                Faster => 0.1,
                _ => delta as f32 * 0.05,
            };
            f.cruise = (f.cruise + amount).clamp(0., 1.);
            f.avionics.braking = false;
        }
        Search => f.avionics.search = !f.avionics.search,
        Flood => {
            f.avionics.flood = match f.avionics.flood {
                FloodMode::Auto => FloodMode::On,
                FloodMode::On => FloodMode::Off,
                FloodMode::Off => FloodMode::Auto,
            }
        }
        Beacon => f.avionics.beacon = !f.avionics.beacon,
        Night => f.avionics.night = !f.avionics.night,
        Hold => toggle_hold(f, log),
        Level => {
            f.avionics.level = !f.avionics.level;
            if f.avionics.level {
                f.notify("正在回平   ·   上下移动鼠标接管俯仰");
            } else {
                f.attitude.cancel_level();
            }
        }
        Range => {
            f.avionics.zoom = (i32::from(f.avionics.zoom) + delta.signum()).rem_euclid(3) as u8
        }
        Guide => f.avionics.guide = !f.avionics.guide,
        Lights => f.avionics.lights = !f.avionics.lights,
        Dimmer => {
            f.avionics.brightness = (f.avionics.brightness + delta as f32 * 0.1).clamp(0.25, 1.)
        }
        Lens => f.pilot_zoom = (f.pilot_zoom + delta as f32 * 2.).clamp(-14., 8.),
        Limiter => f.avionics.limit = (f.avionics.limit + delta as f32 * 0.05).clamp(0.05, 1.),
        Precision => f.avionics.limit = if f.avionics.limit < 1. { 1. } else { 0.1 },
        Destination => {
            f.guidance = true;
            f.target = (f.target as i32 + delta).rem_euclid(BODIES.len() as i32) as usize
        }
        Site => {
            f.guidance = true;
            if let Some(s) = f.waypoint.get_mut(f.target) {
                *s = (*s as i32 + delta).rem_euclid(sites::count(f.target) as i32) as usize;
            } else {
                f.notify("此天体仅有轨道观测点");
            }
        }
        Autopilot if steps < 0 => return Some(Afcs),
        Autopilot => return Some(Autopilot),
        Chart if steps < 0 => return Some(Afcs),
        Chart | Afcs | Landing | Transfer | Wormhole | Save | Scan => return Some(key),
    }
    None
}

#[derive(Component)]
pub(super) struct Screens {
    atlas: Handle<Image>,
    last: Option<instruments::Readout>,
    terminals: Handle<Image>,
    deck: Option<[rooms::Reading; 6]>,
    deck_next: f64,
    deck_input: (Option<super::touch::Hit>, Option<super::touch::Hit>),
    next: f64,
    nearby: bool,
    map: scope::Scanner,
}

pub(super) fn install(
    commands: &mut Commands,
    ship: Entity,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    images: &mut Assets<Image>,
) {
    let mut atlas = Image::new_fill(
        Extent3d {
            width: 1536,
            height: 384,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        &[3, 10, 16, 255],
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    );
    atlas.sampler = ImageSampler::linear();
    let terminals = images.add(atlas.clone());
    let atlas = images.add(atlas);
    console::spawn(
        commands,
        ship,
        meshes,
        materials,
        atlas.clone(),
        terminals.clone(),
    );
    commands.entity(ship).insert(Screens {
        atlas,
        last: None,
        terminals,
        deck: None,
        deck_next: 0.,
        deck_input: (None, None),
        next: 0.,
        nearby: false,
        map: default(),
    });
}

fn indicators(f: &mut Flight, log: &Journal) {
    let site = f.site() as f32;
    let a = &mut f.avionics;
    a.dials = [
        f.cruise,
        (a.brightness - 0.25) / 0.75,
        (f.pilot_zoom + 14.) / 22.,
        f.target as f32 / (BODIES.len() - 1) as f32,
        site / (sites::count(f.target).max(2) - 1) as f32,
        a.limit,
    ];
    a.indicators = 0;
    for (i, key) in CONTROLS.iter().enumerate() {
        let on = match key {
            Autopilot => log.sim.mode == super::dynamics::Mode::Autopilot && !log.sim.paused,
            Brake => a.braking,
            Guide => a.guide,
            Lights => a.lights,
            Throttle | Faster => f.cruise > 0.,
            Precision | Limiter => a.limit < 1.,
            Landing => {
                log.ground()
                    || matches!(
                        log.sim.stage,
                        super::dynamics::Stage::Approach | super::dynamics::Stage::Descent
                    )
                    || matches!(
                        f.course,
                        Some(Course::Descent { .. } | Course::Ascent { .. })
                    )
            }
            Search => a.search,
            Flood => a
                .flood
                .enabled(log.ship.altitude - terrain::height(log.ship.body, log.ship.up)),
            Beacon => a.beacon,
            Night => a.night,
            Hold => a.hold.is_some(),
            Level => a.level,
            Transfer => matches!(f.course, Some(Course::Passage { .. })),
            Wormhole => f.gate.is_some(),
            Scan => f.scan > 0. || log.orbital & (1 << log.ship.body) != 0,
            _ => false,
        };
        if on {
            a.indicators |= 1 << i;
        }
    }
}

/// Automatic flight moves the ship along a trajectory instead of integrating
/// a manual velocity. Measure in the current planet frame, never across
/// the discontinuity where an interplanetary transfer changes origin.
pub(super) fn rates(old: Position, new: Position, dt: f32) -> Vec2 {
    if dt <= 0. || old.body != new.body {
        return Vec2::ZERO;
    }
    Vec2::new(
        (new.world().distance(old.world()) / dt as f64) as f32,
        ((new.altitude - old.altitude) / dt as f64) as f32,
    )
}

/// Time along the actual planned path, including its terminal flare. The
/// crew can change the simulation rate by leaving the seat or resting.
pub(super) fn touchdown_seconds(f: &Flight, log: &Journal) -> Option<u32> {
    if log.sim.stage == super::dynamics::Stage::Descent && log.sim.eta > 0. {
        return Some(log.sim.eta.ceil() as u32);
    }
    let course @ Course::Descent { .. } = f.course? else {
        return None;
    };
    let remaining = (course.duration() * (1. - f.progress)
        + f.diversion.map_or(0., |leg| leg.remaining()))
        / rooms::course_rate(log, f);
    Some(remaining.ceil() as u32)
}

fn readout(f: &Flight, log: &Journal, drive: &ships::Drive) -> instruments::Readout {
    let p = log.ship;
    let body = &BODIES[p.body];
    let (latitude, longitude) = nav::lat_lon(p.up);
    let (mode, speed, climb) = match f.course {
        Some(course) => (
            match course {
                Course::Descent { .. } => "APPROACH",
                Course::Ascent { .. } => "LIFTOFF",
                Course::Passage { .. } => "JUMP",
            },
            f.auto_rates.x,
            f.auto_rates.y,
        ),
        None if log.ground() => ("PARK", 0., 0.),
        None => ("FLIGHT", f.velocity.length(), f.velocity.y),
    };
    let altitude = if crate::voyage::nav::landable(p.body) {
        p.altitude - terrain::height(p.body, p.up)
    } else {
        p.altitude
    };
    let lift = super::wash::lift(f, log, altitude).filter(|_| f.course.is_some() || f.thrust == 0.);
    // The rendered hull leans onto its struts during the final flare.
    // Derive the horizon from that same pose, including while parked.
    let (yaw, pitch, roll) =
        if crate::voyage::nav::landable(p.body) && terrain::tilt_weight(altitude as f32) > 0. {
            super::scene::hull_rotation(p, log.mode, f).to_euler(EulerRot::YXZ)
        } else {
            (p.yaw, p.pitch, f.bank)
        };
    let a = &f.avionics;
    let ball = super::hud::navball::vectors(log, f);
    let v = log.sim.vehicle;
    let el = log.sim.state.elements();
    instruments::Readout {
        reference: f.afcs_ui.reference.label(),
        afcs: super::hud::afcs::mode(log.sim.mode),
        pilot_key: super::hud::afcs::pilot_key(log, f).1,
        powered: v.powered,
        exotic_matter: (v.exotic_matter / v.capacity()) as f32,
        power: v.power as f32,
        protection: v.shield,
        apsides: [el.apo - body.radius, el.peri - body.radius],
        node: log
            .sim
            .nodes
            .first()
            .map(|node| (node.time - log.utc).max(0.).ceil()),
        eta: log.sim.eta,
        warning: log.sim.stage == super::dynamics::Stage::Emergency || v.heat > 0.9,
        ball,
        vertical: lift.is_some(),
        speed,
        climb,
        altitude: altitude.max(0.),
        heading: Position { yaw, ..p }.heading() as f32,
        pitch: pitch.to_degrees(),
        roll: roll.to_degrees(),
        throttle: if f.course.is_none() {
            v.burn as f32
        } else {
            lift.unwrap_or_else(|| drive.thrust.clamp(0., 1.))
        },
        cruise: f.cruise,
        gear: drive.extension,
        touchdown: touchdown_seconds(f, log),
        body: body.code,
        target: BODIES[super::hud::navball::destination(log, f)].code,
        site: if log.sim.site.is_none()
            && super::hud::navball::destination(log, f) == f.target
            && crate::voyage::nav::landable(f.target)
        {
            f.site() + 1
        } else {
            0
        },
        latitude,
        longitude,
        gravity: (body.gravity * (body.radius / (body.radius + p.altitude)).powi(2)) as f32,
        gate: f.gate.as_ref().map(|gate| gate.distance()),
        mode,
        progress: if f.course.is_some() { f.progress } else { 0. },
        elapsed: log.elapsed.floor(),
        km: log.kilometres,
        scan: f.scan,
        surveyed: log.orbital & (1 << p.body) != 0,
        lights: a.lights,
        guide: a.guide,
        brightness: a.screen_gain(),
        heat: v.heat as f32,
        systems: [
            a.search,
            a.active(25),
            a.beacon,
            a.night,
            a.hold.is_some(),
            a.level,
        ],
        auto: a.flood == FloodMode::Auto,
        water: p.body == 2 && terrain::is_water(p),
        zoom: a.zoom,
        fov: 82. + f.pilot_zoom,
        limit: a.limit,
        focus: f.helm.hover.filter(|id| *id < 6 || *id >= 24),
    }
}

pub(super) fn refresh(
    pass: Res<Passport>,
    mut f: ResMut<Flight>,
    mut images: ResMut<Assets<Image>>,
    panels: Single<(&mut Screens, &ships::Drive, &ships::Target)>,
) {
    let log = &pass.log;
    indicators(&mut f, log);
    let (mut screens, drive, target) = panels.into_inner();
    if target.cabin_hidden {
        // Skip the off-screen atlas upload, even at the distant 1 Hz rate.
        // Re-check the full readout on the very first frame back.
        screens.next = log.elapsed;
        screens.nearby = false;
        return;
    }
    let lower = rooms::position(log).is_some();
    // Keep the slow, distant cockpit update from delaying the first
    // terminal interaction after loading a save on the crew deck.
    if lower {
        let input = (f.hand.hover, f.hand.flash.map(|(hit, _)| hit));
        if !screens.nearby && log.elapsed < screens.deck_next && input == screens.deck_input {
            return;
        }
        screens.deck_input = input;
        let data = rooms::readings(log, &f);
        if screens.deck.as_ref() != Some(&data)
            && let Some(mut image) = images.get_mut(&screens.terminals)
            && let Some(buffer) = image.data.as_mut()
        {
            instruments::paint_rooms(buffer, &data);
            screens.deck = Some(data);
        }
        screens.nearby = false;
        screens.deck_next = log.elapsed + 0.1;
        return;
    }
    let visible = f.cockpit || super::boarding::inside(log);
    // Keep the same GPU allocation. Repaint at up to 20 Hz in the cockpit
    // and only once a second at distance. Idle frames need no image upload.
    let hover = f.helm.hover.filter(|id| *id < 6 || *id >= 24);
    if screens.nearby == visible
        && log.elapsed < screens.next
        && screens.last.as_ref().is_some_and(|r| r.focus == hover)
    {
        return;
    }
    if visible && !screens.nearby {
        screens.map.reset_if_stale(log.ship);
    }
    screens.nearby = visible;
    screens.next = log.elapsed + if visible { 0.05 } else { 1. };
    let r = readout(&f, log, drive);
    let redraw = visible
        && screens.map.refresh(
            log.ship,
            r.altitude,
            r.zoom,
            f.velocity.xz().length(),
            log.elapsed,
        );
    if !redraw && screens.last.as_ref() == Some(&r) {
        return;
    }
    if let Some(mut image) = images.get_mut(&screens.atlas)
        && let Some(buffer) = image.data.as_mut()
    {
        instruments::paint(buffer, &r, screens.map.tile());
        screens.last = Some(r);
    }
}

#[cfg(test)]
mod deck_tests {
    use super::*;
    use crate::voyage::touch::Hit;

    #[test]
    fn parked_horizon_tracks_the_actual_slope() {
        let mut log = Journal::new(2);
        log.ship = Position::anchor(2);
        log.ship.altitude = terrain::height(2, log.ship.up) + f64::from(ships::GROUND_CLEARANCE);
        log.mode = crate::voyage::Mode::Landed;
        let r = readout(&Flight::default(), &log, &ships::Drive::default());
        let tilt = terrain::stance(log.ship);
        assert!((tilt * Vec3::Y).y < 0.99999);
        let pose = Quat::from_rotation_y(log.ship.yaw) * tilt;
        let nose = log.ship.frame() * (pose * Vec3::NEG_Z).as_dvec3();
        let east = crate::voyage::nav::east(log.ship.up);
        let heading = nose.dot(east).atan2(nose.dot(log.ship.up.cross(east)));
        assert!((heading - f64::from(r.heading).to_radians()).cos() > 1. - 1e-10);
        assert!((r.pitch.to_radians().sin() - (pose * Vec3::NEG_Z).y).abs() < 1e-6);
        let measured = r.pitch.to_radians().cos() * r.roll.to_radians().cos();
        assert!((measured - (tilt * Vec3::Y).y).abs() < 1e-6);
    }

    #[test]
    fn landing_timer_follows_the_course_and_clears_on_abort() {
        let mut log = Passport::preview("earth", false).log;
        let mut flight = Flight::default();
        let course = Course::Descent { from: log.ship };
        flight.set_course(course);
        let eta = |f: &Flight, log: &Journal| readout(f, log, &ships::Drive::default()).touchdown;
        assert_eq!(eta(&flight, &log), Some(course.duration().ceil() as u32));
        flight.progress = 0.5;
        let half = eta(&flight, &log).unwrap();
        assert_eq!(half, (course.duration() * 0.5).ceil() as u32);
        log.walker = Some(log.ship);
        assert!(eta(&flight, &log).unwrap() > half * 9);
        flight.course = None;
        assert_eq!(eta(&flight, &log), None);
    }

    #[test]
    fn first_frame_after_deck_load_never_waits_for_the_distant_helm() {
        let mut app = App::new();
        let ship = app
            .world_mut()
            .spawn((ships::Drive::default(), ships::Target::default()))
            .id();
        let mut images = Assets::default();
        install(
            &mut app.world_mut().commands(),
            ship,
            &mut Assets::default(),
            &mut Assets::default(),
            &mut images,
        );
        app.world_mut().flush();
        app.insert_resource(images)
            .insert_resource(Passport::preview("decks", false))
            .insert_resource(Flight::default())
            .add_systems(Update, refresh);
        app.update();
        app.update();
        let button = Hit::Panel(rooms::Station::Lights, Some(1));
        let mut f = app.world_mut().resource_mut::<Flight>();
        f.hand.hover = Some(button);
        f.hand.flash = Some((button, 0.18));
        f.avionics.night = true;
        app.update();
        let screens = app.world().get::<Screens>(ship).unwrap();
        assert!(screens.last.is_none());
        let lights = &screens.deck.as_ref().unwrap()[1];
        assert_eq!(lights.value, "NIGHT");
        assert!(lights.keys[1] == rooms::Indicator::Pressed);
    }
}
