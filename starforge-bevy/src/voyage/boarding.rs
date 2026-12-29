//! The pilot and both lifts share a local deck frame, transported with
//! the hull in flight. On landing it coincides with the surface frame.
//! Store only supported positions, so reloading needs no animation timeline.
use super::*;
use crate::audio::{Sfx, play};
use std::f32::consts::{PI, TAU};

pub(super) mod deck;
mod eva;
mod posture;
use deck::*;
pub(super) use eva::{CABLE_SEGMENTS, ReelStatus, TETHER_ANCHOR, TETHER_LENGTH};
pub(super) use posture::{Place, aim, aim_ray};

const HOLD: f32 = 0.52;
// Closed pressure door at x=9.01, minus the jamb and suited shoulder.
const SEALED: f32 = 8.45;

fn smooth(x: f32) -> f32 {
    let t = x.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Maneuver {
    Exit,
    Stand,
    Sit,
    OuterUp,
    OuterDown,
    InnerUp,
    InnerDown,
}
impl Maneuver {
    fn available(log: &Journal) -> Option<Self> {
        if log.walker.is_none() {
            return Some(Self::Stand);
        }
        let p = local(log.ship, log.walker?);
        let q = p.xz();
        match Deck::at(p) {
            Deck::Bridge if controls(q) => Some(Self::Sit),
            Deck::Bridge if inner_pad(q) => Some(Self::InnerDown),
            Deck::Passage if inner_pad(q) => Some(Self::InnerUp),
            Deck::Passage if !log.ground() && q.x > 7.25 && (q.y - OUTER.y).abs() < 0.85 => {
                Some(Self::Exit)
            }
            Deck::Passage if log.ground() && outer_pad(q) => Some(Self::OuterDown),
            Deck::Ground if log.ground() && outer_pad(q) && (p.y - APRON).abs() < 0.20 => {
                Some(Self::OuterUp)
            }
            _ => None,
        }
    }

    fn duration(self) -> f32 {
        match self {
            Self::Stand => 1.57,
            Self::Sit => 2.23,
            _ => 3.35,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Exit => "出舱",
            Self::Stand => "离开驾驶座",
            Self::Sit => "进入驾驶座",
            Self::OuterUp => "上升至气闸",
            Self::OuterDown => "下降至地面",
            Self::InnerUp => "上升至舰桥",
            Self::InnerDown => "下降至通道",
        }
    }
}

/// Crew inside the call zone share a car. Its normalized progress never
/// grants a seat, moves an off-pad player, or overrides a launch seal.
#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub(super) enum LiftRide {
    InnerUp,
    InnerDown,
    OuterUp,
    OuterDown,
}

impl LiftRide {
    pub(super) fn destination(self) -> f32 {
        match self {
            Self::InnerUp => BRIDGE,
            Self::InnerDown | Self::OuterUp => TRANSFER,
            Self::OuterDown => APRON,
        }
    }

    fn action(self) -> Maneuver {
        match self {
            Self::InnerUp => Maneuver::InnerUp,
            Self::InnerDown => Maneuver::InnerDown,
            Self::OuterUp => Maneuver::OuterUp,
            Self::OuterDown => Maneuver::OuterDown,
        }
    }
    pub(super) fn valid(self, phase: u8, [x, y, z, _]: [f32; 4]) -> bool {
        let q = Vec2::new(x, z);
        let (pad, from, to) = match self {
            Self::InnerUp => (inner_pad(q), TRANSFER, BRIDGE),
            Self::InnerDown => (inner_pad(q), BRIDGE, TRANSFER),
            Self::OuterUp => (outer_pad(q), APRON, TRANSFER),
            Self::OuterDown => (outer_pad(q), TRANSFER, APRON),
        };
        let t = smooth((f32::from(phase) / 255. - 0.16) / 0.84);
        pad && (y - from.lerp(to, t)).abs() < 0.045
    }
}

#[derive(Clone, Copy)]
struct Transit {
    action: Maneuver,
    start: Vec2,
    slot: Option<usize>,
    yaw: f32,
    pitch: f32,
    time: f32,
}

impl Transit {
    fn progress(self) -> f32 {
        (self.time / self.action.duration()).min(1.)
    }

    // The first half second lets the walker step away from the door jamb.
    fn travel(self) -> f32 {
        smooth((self.progress() - 0.16) / 0.84)
    }

    fn standing(self) -> f32 {
        match self.action {
            Maneuver::Stand => self.progress(),
            Maneuver::Sit => 1. - ((self.time - 0.66) / 1.57).clamp(0., 1.),
            _ => 1.,
        }
    }

    fn eye(self) -> f32 {
        (ships::COCKPIT.y - BRIDGE).lerp(EYE, smooth(self.standing() / 0.31))
    }

    fn pose(self, ship: Position, p: &mut Position) {
        use Maneuver::*;
        match self.action {
            Exit => unreachable!("EVA has its own airlock cycle"),
            Stand | Sit => {
                // Stand, slide past the starboard armrest, turn aft and
                // step behind the chair. Reverse the path when taking it.
                let t = self.standing();
                let mut q = ships::COCKPIT.xz();
                q.x += 1.02 * (smooth((t - 0.10) / 0.31) - smooth((t - 0.69) / 0.31));
                q.y = q.y.lerp(STANDING.y, smooth((t - 0.37) / 0.38));
                p.pitch = -0.13 * (PI * t).sin();
                p.yaw = ship.yaw - PI * smooth((t - 0.02) / 0.87);
                if self.action == Sit && self.time < 0.66 {
                    let a = self.time / 0.66;
                    q = self.start;
                    q.y = q.y.lerp(STANDING.y, smooth(a * 1.8));
                    q.x = q.x.lerp(STANDING.x, smooth((a - 0.45) / 0.55));
                    p.pitch = self.pitch * (1. - smooth(a));
                    let turn = (p.yaw - self.yaw + PI).rem_euclid(TAU) - PI;
                    p.yaw = self.yaw + turn * smooth(a);
                }
                place(ship, p, q, BRIDGE);
            }
            OuterUp | OuterDown | InnerUp | InnerDown => {
                let (centre, from, to) = match self.action {
                    OuterUp => (OUTER, APRON, TRANSFER),
                    OuterDown => (OUTER, TRANSFER, APRON),
                    InnerUp => (INNER, TRANSFER, BRIDGE),
                    _ => (INNER, BRIDGE, TRANSFER),
                };
                let offset = lift_offset(centre == OUTER, self.slot);
                let q = self
                    .start
                    .lerp(centre + offset, smooth(self.progress() / 0.16));
                place(ship, p, q, from.lerp(to, self.travel()));
            }
        }
    }
}

#[derive(Default)]
pub(super) struct Boarding {
    pub(super) velocity: Vec3,
    eva: Option<eva::Eva>,
    pub(super) jump_height: f32,
    rocks: f32,
    path: terrain::Footpath,
    held: f32,
    pending: Option<Maneuver>,
    release: bool,
    motion: Option<Transit>,
    companions: Vec<u32>,
    posture: Option<posture::Posture>,
    step: f32,
    left: bool,
    climb: f32,
}

impl Boarding {
    pub(super) fn elevation(&self) -> f32 {
        self.rocks + self.jump_height
    }

    // After a slow render the remote client may already be parked on
    // the destination floor. Retain only verified co-riders still on the
    // pad, never a bystander waiting for the car on that floor.
    pub(super) fn same_lift(&self, id: u32, c: &squad::Cabin) -> bool {
        let Some((car, _)) = self.ride() else {
            return false;
        };
        if let Some((other, _)) = c.ride {
            return other == car;
        }
        self.companions.contains(&id) && c.local.is_some_and(|p| car.valid(255, p))
    }
    pub(super) fn ride(&self) -> Option<(LiftRide, u8)> {
        let m = self.motion?;
        let car = match m.action {
            Maneuver::InnerUp => LiftRide::InnerUp,
            Maneuver::InnerDown => LiftRide::InnerDown,
            Maneuver::OuterUp => LiftRide::OuterUp,
            Maneuver::OuterDown => LiftRide::OuterDown,
            _ => return None,
        };
        Some((car, (m.progress() * 255.).round() as u8))
    }
    fn stride(&self) -> f32 {
        0.72 + 0.53 * (self.velocity.xz().length() / 6.2).powi(2)
    }

    // A partly held key belongs to the old input context. An actual
    // boarding motion, once committed, resumes from its existing pose.
    pub(super) fn interrupt_hold(&mut self, down: bool) {
        self.pending = None;
        self.held = 0.;
        self.release = down;
    }

    pub(super) fn busy(&self) -> bool {
        self.motion.is_some()
    }

    pub(super) fn progress(&self) -> f32 {
        self.motion
            .map_or((self.held / HOLD).min(1.), Transit::progress)
    }

    pub(super) fn climbing(&self) -> f32 {
        self.climb
    }

    /// The platform vertices and boot positions use precisely the same curve.
    /// At rest the approach side always has a platform, including after load.
    pub(super) fn lifts(&self, log: &Journal) -> (f32, f32) {
        if let Some(m) = self.motion {
            let t = m.travel();
            return match m.action {
                Maneuver::OuterUp => (t, 0.),
                Maneuver::OuterDown => (1. - t, 0.),
                Maneuver::InnerUp => (1., t),
                Maneuver::InnerDown => (1., 1. - t),
                _ => (1., 1.),
            };
        }
        match log.walker.map(|p| Deck::at(local(log.ship, p))) {
            Some(Deck::Ground) => (0., 0.),
            Some(Deck::Passage) => (1., 0.),
            _ => (1., 1.),
        }
    }
}

// Pilots may be on different slopes. Compare projected ground
// points in millimetres, then let the owner's lift supply the actual height.
pub(super) fn ground_point(ship: Position, world: DVec3) -> [i64; 3] {
    (world.normalize() * ship.radius() * 1000.)
        .round()
        .as_i64vec3()
        .to_array()
}
pub(super) fn ramp_range(a: [i64; 3], b: [i64; 3]) -> f64 {
    a.iter()
        .zip(b)
        .map(|(x, y)| (*x as f64 - y as f64).powi(2))
        .sum::<f64>()
        .sqrt()
        / 1000.
}
pub(super) fn to_ramp(boots: Position, ship: Position) -> f64 {
    ramp_range(
        ground_point(boots, boots.world()),
        ground_point(ship, pad(ship)),
    )
}
pub(super) fn pad(ship: Position) -> DVec3 {
    global(ship, OUTER, APRON)
}
// A captain verifies the reported support plane, including the interior
// lift shaft, before releasing the landing struts.
pub(super) fn pressurized([x, y, z, _]: [f32; 4]) -> bool {
    let feet = Vec3::new(x, y, z);
    let deck = Deck::at(feet);
    x <= 8.4
        && deck != Deck::Ground
        && ((deck.clear(feet.xz()) && (deck.height(feet.xz()) - y).abs() < 0.08)
            || (inner_pad(feet.xz()) && (TRANSFER - 0.08..=BRIDGE + 0.08).contains(&y)))
}
pub(super) fn inside(log: &Journal) -> bool {
    log.walker
        .is_some_and(|p| Deck::at(local(log.ship, p)) != Deck::Ground)
}

// Blend the rigid lift platform’s short metal lip into the
// actual terrain under the boot, without grading the surrounding hillside.
fn ground_error(p: Position, q: Vec3) -> f64 {
    let lip = smooth(platform_edge(q.xz()) / 0.31);
    f64::from(q.y - APRON).lerp(p.altitude - terrain::height(p.body, p.up), f64::from(lip))
}

// Preserve the horizontal deck coordinates while finding the intersection
// with the natural surface. Snapping along planetary up on each frame
// would make a stationary walker slide down a tilted hull.
fn support(ship: Position, p: &mut Position, q: Vec2, mut y: f32) {
    for _ in 0..5 {
        place(ship, p, q, y);
        let error = ground_error(*p, Vec3::new(q.x, y, q.y));
        if error.abs() < 0.0001 {
            return;
        }
        y -= error as f32;
    }
}

// Previous inclined ships had a fixed bottom stop. Only migrate a
// stationary, supported boot. A suspended ride remains invalid.
pub(super) fn restore_apron(ship: Position, p: &mut Position) -> bool {
    let q = rigid(ship, *p);
    if platform_edge(q.xz()) >= 0.31 || !Deck::Ground.clear(q.xz()) {
        return false;
    }
    // Old support began its transition 15 cm inside the steel lip.
    let old = ((q.xz() - OUTER).abs() - Vec2::new(1.50, 1.08)).max_element();
    let terrain_gap = p.altitude - terrain::height(p.body, p.up);
    let gap = f64::from(q.y - APRON).lerp(terrain_gap, f64::from(smooth(old / 0.31)));
    if gap.abs() >= 0.0002 {
        return false;
    }
    support(ship, p, q.xz(), APRON);
    true
}

// Older journals placed a parked ship level. Validate that exact plane
// before moving an occupied deck or lift into the new sloping frame.
pub(super) fn restore_level(ship: Position, moved: Position, p: &mut Position) -> bool {
    let q = (level_axes(ship).transpose() * (p.world() - ship.world())).as_vec3();
    let deck = Deck::at(q);
    if !deck.clear(q.xz()) || (q.y - deck.height(q.xz())).abs() >= 0.035 {
        return false;
    }
    if deck != Deck::Ground || platform_edge(q.xz()) <= 0.31 {
        place(moved, p, q.xz(), deck.height(q.xz()));
        if deck == Deck::Ground {
            support(moved, p, q.xz(), APRON);
        }
    } else {
        p.altitude = terrain::height(p.body, p.up);
    }
    true
}

pub(super) fn stable(log: &Journal) -> bool {
    let Some(p) = log.walker else {
        return log.mode != Mode::Walk;
    };
    let ship = log.ship;
    if (log.ground() && ship.body >= 5) || p.body != ship.body || !p.valid() || !ship.valid() {
        return false;
    }
    let q = local(ship, p);
    if !log.ground() && (Deck::at(q) == Deck::Ground || q.x > SEALED + 0.001) {
        return false;
    }
    if q.length_squared() < 43. * 43. {
        let deck = Deck::at(q);
        if deck == Deck::Ground {
            return deck.clear(q.xz()) && ground_error(p, q).abs() < 0.035;
        }
        return deck.clear(q.xz()) && (q.y - deck.height(q.xz())).abs() < 0.035;
    }
    let floor = terrain::local_height(p.body, p.up, Some(terrain::Landing::at(ship)));
    (p.altitude - floor).abs() < 0.1
}

pub(super) fn target(log: &Journal) -> DVec3 {
    let Some(p) = log.walker else {
        return log.ship.world();
    };
    let q = local(log.ship, p);
    match Deck::at(q) {
        Deck::Ground => {
            let dz = q.z - OUTER.y;
            let waypoint = if q.x < 12.8 && dz.abs() > 0.9 {
                Vec2::new(ships::AIRLOCK.x, OUTER.y + 2.35 * dz.signum())
            } else if dz.abs() > 0.9 || q.x < OUTER.x - 1.45 {
                ships::AIRLOCK.xz()
            } else {
                OUTER
            };
            global(log.ship, waypoint, APRON)
        }
        Deck::Passage if !log.ground() || q.z > -10.5 => global(log.ship, INNER, TRANSFER),
        Deck::Passage => {
            let face = Quat::from_rotation_y(p.yaw - log.ship.yaw) * Vec3::NEG_Z;
            let outward = if face.x.abs() > 0.20 {
                face.x > 0.
            } else {
                q.x < 5.45
            };
            global(log.ship, if outward { OUTER } else { INNER }, TRANSFER)
        }
        Deck::Bridge => {
            let face = Quat::from_rotation_y(p.yaw - log.ship.yaw) * Vec3::NEG_Z;
            global(log.ship, if face.z > 0. { INNER } else { STANDING }, BRIDGE)
        }
    }
}

pub(super) fn hints(log: &Journal, f: &Flight) -> (&'static str, &'static str) {
    if let Some(spacewalk) = &f.boarding.eva {
        return spacewalk.hints();
    }
    if let Some(m) = f.boarding.motion {
        return (m.action.label(), "移动中   ·   请站稳");
    }
    if let Some(posture) = f.boarding.posture {
        if f.crew.aboard() && f.boarding.settled() {
            if f.boarding.copilot() {
                return match &f.crew {
                    c if c.missing => (
                        "舰长信号中断   ·   操纵暂停",
                        "松开飞控键   ·   等待重新同步",
                    ),
                    c if c.seal != 0 => ("已封舱   ·   等待起飞", "保持就座   ·   松开飞控键"),
                    c if c.automatic => (
                        match c.transit {
                            2 => "自动降落   ·   等待起落架锁定",
                            3 => "自动起飞   ·   等待悬停",
                            _ => "自动航段   ·   手动操纵暂停",
                        },
                        "松开飞控键   ·   鼠标环视",
                    ),
                    c if !c.delegated => ("副座   ·   E 离座", "舰长在 F8 选择乘员，授权副座驾驶"),
                    c if c.require_release => ("等待副驾接管", "请先松开全部飞控键"),
                    _ if log.ground() => ("已着陆   ·   E 离座下船", "全员回舱后长按空格起飞"),
                    _ => (
                        "副驾操纵   ·   WASD 平移   方向键转向   X 制动",
                        "空格 / Ctrl 升降   ·   按住 L 着陆   ·   E 离座",
                    ),
                };
            }
            if f.boarding.place().is_some_and(Place::berth) {
                return ("铺位   ·   E 起身", "R   查询日出或航段");
            }
        }
        return posture.hints();
    }
    if let Some(place) = aim(log) {
        return (
            match place {
                Place::Lower => "E   躺入下铺",
                Place::Upper => "E   攀上上铺",
                Place::Forward => "E   坐到餐区前座",
                Place::Aft => "E   坐到餐区后座",
                Place::Port => "E   坐到导航副座",
                Place::Starboard => "E   坐到工程副座",
            },
            "左键操作   ·   鼠标环视",
        );
    }
    match Maneuver::available(log) {
        Some(Maneuver::Exit) => match eva::denied(log, f) {
            Some(reason) => ("气闸锁定", reason),
            None => ("长按 E   出舱行走", "安全索 120 m   ·   舱外长按 E 回舱"),
        },
        Some(Maneuver::Stand) if !log.ground() => {
            ("按住 E   离开驾驶座", "由内梯下至主甲板，右舷气闸出舱")
        }
        Some(Maneuver::Stand) => ("按住 E   离开驾驶座", "按住空格起飞"),
        Some(Maneuver::Sit) if f.crew.aboard() => {
            ("主座由舰长保留", "左右两侧各有一张副座   ·   看向座面按 E")
        }
        Some(Maneuver::Sit) => ("按住 E   入座驾驶", "沿舰桥向后前往内梯"),
        Some(Maneuver::InnerDown) => ("按住 E   下降至主甲板", "内梯   /   舰桥层"),
        Some(Maneuver::InnerUp) if !log.ground() => {
            ("按住 E   上升至舰桥", "向右舷气闸移动可出舱行走")
        }
        Some(Maneuver::InnerUp) => ("按住 E   上升至舰桥", "往船尾   ·   生活舱 / 货舱 / 动力舱"),
        Some(Maneuver::OuterDown) => ("按住 E   降至地面", "沿通道前往舰内升降梯"),
        Some(Maneuver::OuterUp) => ("按住 E   登舰", "右舷外梯   /   地面"),
        None => {
            let q = local(log.ship, log.walker.unwrap_or(log.ship));
            match Deck::at(q) {
                Deck::Bridge => ("前方驾驶席   ·   后方内梯", "WASD   舰桥步行"),
                Deck::Passage => rooms::hints(log, f, q.xz()),
                Deck::Ground => (
                    "空格 跳跃   ·   按住 R 采集样本",
                    "绕到右舷外侧   ·   从两根黄柱间走上平台",
                ),
            }
        }
    }
}

// A standing companion on the same pad travels on the first call.
// A late snapshot cannot pull a player onto a car already in the shaft.
pub(super) fn share_lift(log: &Journal, f: &mut Flight, id: u32, (car, phase): (LiftRide, u8)) {
    let action = car.action();
    let time = f32::from(phase) * action.duration() / 255.;
    if let Some(m) = &mut f.boarding.motion {
        if m.action == action && !f.boarding.companions.contains(&id) {
            f.boarding.companions.push(id);
        }
        // Only catch up. Never play a packet backwards or use the
        // rounded phase of our own reflected command as a new clock.
        if m.action == action && time > m.time + 0.03 {
            // Close a long scheduling gap over several frames. A late
            // update cannot teleport a platform through an entire deck.
            m.time = time.min(m.time + 0.16);
        }
        return;
    }
    if f.boarding.jump_height > 0.
        || phase > 48
        || f.boarding.posture.is_some()
        || f.gate.is_some()
        || f.panel != Panel::None
        || f.crew.lift_slot.is_none()
        || f.crew.missing
        || Maneuver::available(log) != Some(action)
        || (action == Maneuver::OuterDown && f.crew.seal != 0)
    {
        return;
    }
    let Some(p) = log.walker else { return };
    f.boarding.interrupt_hold(true);
    f.boarding.velocity = Vec3::ZERO;
    f.boarding.step = 0.;
    f.boarding.climb = 0.;
    f.scan = 0.;
    f.boarding.companions.clear();
    f.boarding.companions.push(id);
    f.boarding.motion = Some(Transit {
        action,
        time,
        slot: f.crew.lift_slot,
        start: local(log.ship, p).xz(),
        yaw: p.yaw,
        pitch: p.pitch,
    });
    f.notify(action.label());
}

fn finish(pass: &mut Passport, f: &mut Flight, action: Maneuver) {
    let msg = match action {
        Maneuver::Exit => unreachable!("EVA has its own airlock cycle"),
        Maneuver::Stand => "已离座   ·   沿通道走上舰内升降梯",
        Maneuver::Sit => {
            pass.log.walker = None;
            if pass.log.ground() {
                pass.log.mode = Mode::Landed;
                "已就座   ·   按住空格起飞"
            } else if f.course.is_some() || f.cruise > 0. {
                "已就座   ·   继续自动航行"
            } else {
                "已就座   ·   已接管飞船"
            }
        }
        Maneuver::InnerUp if f.crew.aboard() => "抵达舰桥   ·   看向左、右副座按 E 入座",
        Maneuver::InnerUp => "抵达舰桥   ·   前往中央驾驶席",
        Maneuver::InnerDown => "主甲板   ·   往船尾进入生活舱、货舱与动力舱",
        Maneuver::OuterUp => "抵达气闸   ·   沿通道前往舰内升降梯",
        Maneuver::OuterDown => "抵达地面   ·   从平台外侧走下",
    };
    f.boarding.motion = None;
    f.boarding.companions.clear();
    f.cockpit = action == Maneuver::Sit;
    f.boarding.velocity = Vec3::ZERO;
    f.notify(msg);
    if f.course.is_none() {
        f.save(pass, false);
    }
}

/// Block conflicting manual inputs while using a station, lift or seat.
/// The autopilot continues independently.
pub(super) fn interact(
    pass: &mut Passport,
    f: &mut Flight,
    keys: &ButtonInput<KeyCode>,
    dt: f32,
    mouse: Vec2,
    commands: &mut Commands,
    sfx: &Sfx,
    clicked: Option<Place>,
) -> bool {
    use KeyCode::KeyE;
    let held = keys.pressed(KeyE);
    if !held {
        f.boarding.release = false;
        f.boarding.pending = None;
        f.boarding.held = 0.;
    }
    if f.boarding.eva.is_some() {
        eva::update(&mut pass.log, f, keys, mouse, dt);
        return true;
    }
    if f.boarding.jump_height > 0. {
        return false;
    }
    if let Some(mut m) = f.boarding.motion {
        m.time += dt;
        let ship = pass.log.ship;
        if let Some(p) = &mut pass.log.walker {
            let before = *p;
            m.pose(ship, p);
            if !matches!(m.action, Maneuver::Stand | Maneuver::Sit) {
                look(p, f, mouse, dt);
            }
            f.boarding.velocity = before.offset(p.world()).as_vec3() / dt.max(0.001);
        }
        f.boarding.motion = Some(m);
        if m.progress() >= 1. {
            finish(pass, f, m.action);
            play(commands, sfx.insert.clone(), 0.39, Some(0.81));
        }
        return true;
    }
    let trigger = !f.boarding.release && keys.just_pressed(KeyE);
    let former = f.boarding.place();
    if posture::update(&pass.log, f, trigger, clicked, mouse, dt) {
        if trigger {
            f.boarding.release = true;
        }
        if former != f.boarding.place() {
            play(commands, sfx.step.clone(), 0.25, Some(0.84));
        }
        return true;
    }
    if held && !f.boarding.release {
        if f.gate.is_some() {
            if keys.just_pressed(KeyE) {
                f.notify("请先按 I 关闭虫洞，再离开驾驶座");
            }
            return false;
        }
        if let Some(action) = Maneuver::available(&pass.log) {
            if action == Maneuver::Exit
                && let Some(reason) = eva::denied(&pass.log, f)
            {
                f.boarding.interrupt_hold(true);
                f.notify(reason);
                return false;
            }
            if action == Maneuver::OuterDown && f.crew.seal != 0 {
                if trigger {
                    f.notify("起飞检查中   ·   舱门已锁");
                }
                return false;
            }
            if action == Maneuver::Sit && f.crew.aboard() {
                if trigger {
                    f.notify("主座由舰长保留。请坐左右副座，等舰长在 F8 授予操纵权");
                }
                return false;
            }
            if f.boarding.pending != Some(action) {
                f.boarding.held = 0.;
                f.boarding.pending = Some(action);
            }
            f.boarding.held += dt;
            f.boarding.velocity = Vec3::ZERO;
            f.scan = 0.;
            if f.boarding.held >= HOLD {
                if action == Maneuver::Stand {
                    // A plotted journey or a latched cruise throttle keeps
                    // running. With neither selected, hold this position.
                    if f.course.is_none() && f.cruise == 0. {
                        f.reset();
                    }
                    f.helm.reset();
                    f.attitude = default();
                    f.inspecting = false;
                    f.head = Vec2::ZERO;
                    f.pilot_zoom = 0.;
                }
                f.mouse = Vec2::ZERO;
                f.boarding.release = true;
                f.boarding.held = 0.;
                f.boarding.pending = None;
                f.boarding.climb = 0.;
                f.boarding.step = 0.;
                if action == Maneuver::Exit {
                    eva::start(&mut pass.log, f, pass.variant, commands);
                    play(commands, sfx.dock.clone(), 0.31, Some(0.78));
                    return true;
                }
                let log = &mut pass.log;
                if action == Maneuver::Stand {
                    if log.ground() {
                        log.mode = Mode::Walk;
                    }
                    log.walker = Some(log.ship);
                }
                let p = log.walker.get_or_insert(log.ship);
                let m = Transit {
                    action,
                    start: local(log.ship, *p).xz(),
                    slot: f.crew.lift_slot,
                    yaw: p.yaw,
                    pitch: p.pitch,
                    time: 0.,
                };
                m.pose(log.ship, p);
                f.boarding.companions.clear();
                f.boarding.motion = Some(m);
                f.notify(m.action.label());
                play(commands, sfx.dock.clone(), 0.28, Some(1.14));
            }
            return true;
        }
        if keys.just_pressed(KeyE) {
            if let Some(q) = rooms::position(&pass.log)
                && rooms::interact(pass, f, q)
            {
                f.boarding.release = true;
                f.boarding.velocity = Vec3::ZERO;
                play(commands, sfx.click.clone(), 0.36, Some(1.09));
                if f.course.is_none() {
                    f.save(pass, false);
                }
                return true;
            }
            f.notify(hints(&pass.log, f).1);
        }
    }
    let speed = f.boarding.velocity.xz().length();
    if pass.log.walker.is_some() && speed > 0.25 {
        f.boarding.step += speed * dt;
        let stride = f.boarding.stride();
        if f.boarding.step >= stride {
            f.boarding.step %= stride;
            f.boarding.left = !f.boarding.left;
            let pitch = if inside(&pass.log) { 1.19 } else { 0.97 };
            play(
                commands,
                sfx.step.clone(),
                0.23,
                Some(pitch + if f.boarding.left { 0.035 } else { -0.035 }),
            );
        }
    }
    false
}

/// A blocked axis must not consume the tangent component of a stride.
/// Eight-centimetre substeps keep the capsule on the correct side of railings
/// and chairs even at maximum boost and the game's longest simulation step.
fn slide(deck: Deck, mut q: Vec2, delta: Vec2) -> Vec2 {
    let n = (delta.length() / 0.08).ceil().clamp(1., 16.) as usize;
    let step = delta / n as f32;
    let first = usize::from(step.x.abs() < step.y.abs());
    for _ in 0..n {
        for i in [first, 1 - first] {
            let mut next = q;
            next[i] += step[i];
            if deck.clear(next) {
                q = next;
            }
        }
    }
    q
}

fn surface_stride(ship: Position, p: &mut Position, delta: Vec3) {
    let landing = terrain::Landing::at(ship);
    let n = (delta.length() / 0.21).ceil().clamp(1., 6.) as usize;
    let step = delta.as_dvec3() / n as f64;
    for _ in 0..n {
        let before = *p;
        // If the intended direction is too steep, try walking along the edge.
        for stride in [step, step.with_z(0.), step.with_x(0.)] {
            if stride.length_squared() < 1e-14 {
                continue;
            }
            let mut next = before;
            next.advance(stride);
            next.altitude = terrain::local_height(next.body, next.up, Some(landing));
            if (next.altitude - before.altitude).abs() <= 0.08 + stride.length() * 1.24
                && !terrain::is_water(next)
            {
                *p = next;
                break;
            }
        }
    }
}

fn look(p: &mut Position, f: &mut Flight, mouse: Vec2, dt: f32) {
    f.mouse += mouse.clamp_length_max(500.) * 0.0023;
    let step = f.mouse * (1. - (-31. * dt).exp());
    f.mouse -= step;
    p.yaw = (p.yaw - step.x).rem_euclid(TAU);
    p.pitch = (p.pitch - step.y).clamp(-1.51, 1.48);
}

// Exact horizontal motion over a timestep. With no thrust in midair
// there is no friction, including the frame on which the suit takes off.
fn stride_motion(v: Vec3, target: Vec3, airborne: bool, gravity: f32, dt: f32) -> (Vec3, Vec3) {
    if airborne && target == Vec3::ZERO {
        return (v, v * dt);
    }
    let rate = if airborne {
        2.2
    } else if target == Vec3::ZERO {
        20. * gravity
    } else {
        14. * gravity
    };
    let change = (target - v) * -(-rate * dt).exp_m1();
    (v + change, target * dt - change / rate)
}

fn coast_to_ground(v: Vec3, hit: f32, gravity: f32, dt: f32) -> (Vec3, Vec3) {
    let coast = hit.clamp(0., dt);
    let (speed, walk) = stride_motion(v, Vec3::ZERO, false, gravity, dt - coast);
    (speed, v * coast + walk)
}

#[test]
fn landing_distance_is_independent_of_frame_rate() {
    for fps in [30, 144] {
        let mut v = Vec3::X * 5.;
        let mut x = 0.;
        let dt = 1. / fps as f32;
        for i in 0..fps {
            let (next, d) = coast_to_ground(v, 0.417 - i as f32 * dt, 1., dt);
            x += d.x;
            v = next;
        }
        assert!((x - 5. * (0.417 + 0.05)).abs() < 1e-5);
    }
}

#[test]
fn touchdown_at_the_lift_lip_uses_deck_support() {
    let stop = |fps: usize| {
        let mut log = Passport::preview("earth", true).log;
        let ship = log.ship;
        let mut p = ship;
        support(ship, &mut p, OUTER + Vec2::X * 1.33, APRON);
        log.walker = Some(p);
        let mut f = Flight::default();
        f.boarding.jump_height = 0.25;
        f.boarding.velocity = (ship.frame().transpose() * level_axes(ship) * DVec3::X)
            .as_vec3()
            .with_y(0.)
            .normalize()
            * 3.
            - Vec3::Y * 2.;
        for _ in 0..fps {
            walk(
                &mut log,
                &mut f,
                &ButtonInput::default(),
                Vec2::ZERO,
                1. / fps as f32,
            );
        }
        assert_eq!(f.boarding.jump_height, 0.);
        let at = local(ship, log.walker.unwrap());
        assert!(platform_edge(at.xz()) > 0.);
        at
    };
    assert!(stop(30).distance(stop(144)) < 0.04);
}

#[test]
fn unpowered_jump_preserves_horizontal_momentum() {
    let launch = Vec3::new(3., 0., -4.);
    for dt in [1. / 30., 1. / 144.] {
        let (speed, travel) = stride_motion(launch, Vec3::ZERO, true, 0.45, dt);
        assert_eq!(speed, launch);
        assert_eq!(travel, launch * dt);
        assert!(
            stride_motion(launch, Vec3::ZERO, false, 0.45, dt)
                .0
                .length()
                < 5.
        );
    }
}

pub(super) fn walk(
    log: &mut Journal,
    f: &mut Flight,
    keys: &ButtonInput<KeyCode>,
    mouse: Vec2,
    dt: f32,
) {
    use KeyCode::*;
    let Some(p) = log.walker.as_mut() else { return };
    if dt <= 0. || f.boarding.busy() || f.boarding.place().is_some() {
        return;
    }
    look(p, f, mouse, dt);

    let ship = log.ship;
    let start = *p;
    let point = local(ship, start);
    let deck = Deck::at(point);
    let outdoor = deck == Deck::Ground && log.mode == Mode::Walk;
    let lift = |q: Vec3| smooth(platform_edge(q.xz()) / 0.31);
    f.boarding.rocks = if outdoor {
        f.boarding.path.prepare(start);
        f.boarding.path.rise(start) * lift(point)
    } else {
        0.
    };
    let old_rocks = f.boarding.rocks;
    let boost = keys.any_pressed([ShiftLeft, ShiftRight]);
    let speed = match deck {
        Deck::Ground => {
            if boost {
                6.2
            } else {
                2.5
            }
        }
        _ => {
            if boost {
                3.45
            } else {
                2.1
            }
        }
    };
    let input = Vec3::new(axis(keys, KeyD, KeyA), 0., axis(keys, KeyS, KeyW));
    let target = Quat::from_rotation_y(p.yaw) * input.clamp_length_max(1.) * speed;
    let v0 = f.boarding.velocity.with_y(0.);
    let grav_scale = if deck == Deck::Ground {
        (BODIES[p.body].gravity as f32 / 9.81)
            .sqrt()
            .clamp(0.45, 1.05)
    } else {
        1.
    };
    let launch = deck == Deck::Ground
        && log.mode == Mode::Walk
        && f.boarding.jump_height == 0.
        && keys.just_pressed(Space)
        && !f.release_lift;
    let (mut v, mut delta) = stride_motion(
        v0,
        target,
        launch || f.boarding.jump_height > 0.,
        grav_scale,
        dt,
    );
    // Estimate touchdown against the support under the proposed stride.
    // Split the coast and grounded portions before resolving collisions.
    if f.boarding.jump_height > 0. && target == Vec3::ZERO && dt > 0. && v0 != Vec3::ZERO {
        let mut end = start;
        if point.length_squared() < 43. * 43. {
            let basis = level_axes(ship).transpose() * start.frame();
            let d = (basis * delta.as_dvec3()).as_vec3().xz();
            support(ship, &mut end, slide(deck, point.xz(), d), point.y);
        } else {
            surface_stride(ship, &mut end, delta);
        }
        let ledge = f.boarding.path.rise(end) * lift(local(ship, end));
        let rise = end.altitude - start.altitude + f64::from(ledge - old_rocks);
        let vy = f.boarding.velocity.y - rise as f32 / dt;
        let g = BODIES[p.body].gravity as f32;
        let hit = (vy + (vy * vy + 2. * g * f.boarding.jump_height).sqrt()) / g;
        (v, delta) = coast_to_ground(v0, hit, grav_scale, dt);
    }
    let air = launch || f.boarding.jump_height > 0.;
    let gravity = BODIES[p.body].gravity as f32;
    let vy = if launch { 3.9 } else { f.boarding.velocity.y };
    let travel = (vy - gravity * dt * 0.5) * dt;
    if outdoor && delta.length_squared() > 1e-14 {
        let free = f.boarding.path.travel(
            start,
            f.boarding.elevation(),
            delta,
            air,
            if air { travel } else { 0. },
        );
        if free != delta {
            let normal = (delta - free).normalize_or_zero();
            v -= normal * v.dot(normal).max(0.);
            delta = free;
        }
    }
    if delta.length_squared() > 1e-14 {
        if point.length_squared() < 43. * 43. {
            let basis = level_axes(ship).transpose() * p.frame();
            let d = (basis * delta.as_dvec3()).as_vec3().xz();
            let mut q = slide(deck, point.xz(), d);
            if log.mode == Mode::Flight {
                q.x = q.x.min(SEALED);
            } else if f.crew.seal != 0 && point.x <= 8.4 && deck != Deck::Ground {
                q.x = q.x.min(8.35);
            }
            let blocked = (q - point.xz() - d).abs();
            let mut local_velocity = basis * v.as_dvec3();
            if blocked.x > 0.0001 {
                local_velocity.x = 0.;
            }
            if blocked.y > 0.0001 {
                local_velocity.z = 0.;
            }
            v = (basis.transpose() * local_velocity).as_vec3();
            if deck != Deck::Ground {
                place(ship, p, q, deck.height(q));
            } else {
                support(ship, p, q, point.y);
                if terrain::is_water(*p)
                    || ((p.altitude - start.altitude).abs() > 0.08 + 1.24 * f64::from(d.length())
                        && platform_edge(q).min(platform_edge(point.xz())) > 0.31)
                {
                    *p = start;
                    v = Vec3::ZERO;
                }
            }
        } else {
            surface_stride(ship, p, delta);
            let actual = start.offset(p.world()).as_vec3();
            if (actual - delta).xz().length_squared() > 0.0001 {
                v = actual / dt;
            }
        }
        if outdoor {
            // Deck and terrain slides can deflect a tangent towards a
            // different obstacle. Check the resolved endpoint as well.
            let at = local(ship, *p);
            let next = f.boarding.path.rise(*p) * lift(at);
            let step = next - old_rocks;
            let rise = (p.altitude - start.altitude) as f32 + step;
            let above = if air {
                next.max(f.boarding.elevation() + travel + (start.altitude - p.altitude) as f32)
            } else {
                next
            };
            if f.boarding.path.into_wood(start, *p, above)
                || (step > 0.
                    && rise
                        > if air {
                            f.boarding.jump_height + travel.max(0.) + 0.04
                        } else {
                            0.29 + delta.length() * 1.24
                        })
                || (next > 0.
                    && at.x.abs() < 24.5
                    && at.z.abs() < 39.
                    && at.y + next + 1.95 > -6.91)
            {
                *p = start;
                v = Vec3::ZERO;
            } else {
                f.boarding.rocks = next;
            }
        }
        log.kilometres += start.world().distance(p.world()) / 1000.;
    }
    // Keep a valid support point in the journal, integrate height above it
    // ballistically, including any change of elevation during the stride.
    let mut vertical = 0.;
    if deck == Deck::Ground && log.mode == Mode::Walk {
        let height = &mut f.boarding.jump_height;
        let drop = (start.altitude - p.altitude) as f32 + old_rocks - f.boarding.rocks;
        if air || (old_rocks > 0. && drop > 0.28) {
            *height += drop;
            let allowed = if travel > 0. {
                f.boarding
                    .path
                    .ascent(*p, f.boarding.rocks + *height, travel)
            } else {
                travel
            };
            *height += allowed;
            vertical = if allowed < travel {
                0.
            } else {
                vy - gravity * dt
            };
            let feet = rigid(ship, *p);
            if feet.x.abs() < 24.5 && feet.z.abs() < 39. {
                let headroom = (-6.91 - 1.95 - feet.y - f.boarding.rocks).max(0.);
                if *height > headroom {
                    *height = headroom;
                    vertical = vertical.min(0.);
                }
            }
            if *height <= 0. {
                *height = 0.;
                vertical = 0.;
            }
        }
    }
    f.boarding.velocity = v.with_y(vertical);
    let incline = ((p.altitude - start.altitude).abs() as f32 / delta.length().max(0.01)).min(1.);
    f.boarding.climb = f.boarding.climb.lerp(incline, 1. - (-15. * dt).exp());
}

/// Carry a walker through touchdown and launch in deck coordinates.
/// The old and new frames may have different terrain slopes.
/// A transfer can replace the entire planetary tangent frame in one tick.
pub(super) fn carry(log: &mut Journal, f: &mut Flight, before: Position) {
    let Some(p) = &mut log.walker else { return };
    let q = local(before, *p);
    let turn = log.ship.yaw - before.yaw;
    p.body = log.ship.body;
    p.east = log.ship.east;
    p.yaw += turn;
    if let Some(motion) = &mut f.boarding.motion {
        motion.yaw += turn;
    }
    f.boarding.velocity = Quat::from_rotation_y(turn) * f.boarding.velocity;
    place(log.ship, p, q.xz(), q.y);
}

fn boom(log: &Journal, f: &Flight) -> f32 {
    let Some(p) = log.walker else { return 1. };
    if f.cockpit || f.boarding.busy() {
        return 0.;
    }
    let ship = log.ship;
    let q = local(ship, p);
    if Deck::at(q) != Deck::Ground {
        return 0.;
    }
    let lift = smooth((q.xz().distance(OUTER) - 1.6) / 2.8);
    let rot = Quat::from_euler(EulerRot::YXZ, p.yaw, p.pitch, 0.);
    let offset = rot * Vec3::new(0.59, 0.41, 3.92) - Vec3::Y * 0.31;
    let field = f
        .boarding
        .path
        .camera(p, 1.66 + f.boarding.elevation(), offset);
    let offset = (axes(ship).transpose() * p.frame() * offset.as_dvec3()).as_vec3();
    field.min(lift).min(camera_length(
        q + Vec3::Y * (1.66 + f.boarding.elevation()),
        offset,
    ))
}

pub(super) fn first_person(log: &Journal, f: &Flight) -> bool {
    eva::camera(log, f).map_or_else(|| boom(log, f) < 0.28, |(_, _, third)| !third)
}

pub(super) fn camera(log: &Journal, f: &Flight, cam: Transform, fov: f32) -> (Transform, f32) {
    if let Some((view, fov, _)) = eva::camera(log, f) {
        return (view, fov);
    }
    let Some(p) = log.walker else {
        return (cam, fov);
    };
    if let Some(posture) = f.boarding.posture {
        return posture.camera(log, f);
    }
    let mut cam = cam;
    cam.translation.y += f.boarding.elevation();
    let fraction = boom(log, f);
    if fraction >= 1. {
        return (cam, fov);
    }
    let eye = if let Some(m) = f.boarding.motion {
        m.eye()
    } else if inside(log) {
        EYE
    } else {
        1.66
    };
    let speed = f.boarding.velocity.xz().length();
    let stride = f.boarding.stride();
    let sway = f.boarding.step / stride * TAU;
    let moving = if f.boarding.busy() || f.boarding.jump_height > 0. {
        0.
    } else {
        (speed / 2.1).min(1.25)
    };
    let bob = 0.013 * moving * sway.sin();
    let lateral = 0.007 * moving * (sway * 0.5).cos();
    let step_roll = 0.0045 * moving * (sway * 0.5).sin();
    let sprint_fov = ((speed - 2.6).max(0.) * 0.65).min(2.6);
    if !log.ground() || inside(log) || f.boarding.busy() {
        let ship = log.ship;
        let origin = log.eye();
        let spin = Quat::from_mat3(&(origin.frame().transpose() * ship.frame()).as_mat3());
        let hull = spin * scene::hull_rotation(ship, log.mode, f);
        let head = Quat::from_euler(EulerRot::YXZ, p.yaw - ship.yaw, p.pitch, step_roll);
        let offset = rigid(ship, p) + Vec3::new(lateral, eye + bob, 0.);
        return (
            Transform::from_translation(origin.offset(ship.world()).as_vec3() + hull * offset)
                .with_rotation(hull * head),
            73. + sprint_fov,
        );
    }
    // Keep the camera level with the lift at both ends of a ride.
    // Return to local gravity gradually when stepping off the platform.
    let ship = log.ship;
    let edge = platform_edge(local(ship, p).xz());
    let weight = 1. - smooth(edge / 1.1);
    let alignment = if weight > 0. {
        let tilted = Quat::from_mat3(&(p.frame().transpose() * axes(ship)).as_mat3())
            * Quat::from_rotation_y(-ship.yaw);
        Quat::IDENTITY.slerp(tilted, weight)
    } else {
        Quat::IDENTITY
    };
    let foot_rot = alignment * Quat::from_euler(EulerRot::YXZ, p.yaw, p.pitch, step_roll);
    let foot_pos = Vec3::Y * f.boarding.elevation()
        + alignment
            * (Vec3::Y * (eye.lerp(EYE, weight) + bob)
                + Quat::from_rotation_y(p.yaw) * Vec3::X * lateral);
    let t = Transform::from_translation(foot_pos.lerp(cam.translation, fraction))
        .with_rotation(foot_rot.slerp(cam.rotation, fraction));
    (t, (73. + sprint_fov).lerp(fov + sprint_fov * 0.5, fraction))
}

#[cfg(test)]
mod tests;
