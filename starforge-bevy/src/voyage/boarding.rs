//! The pilot and both lifts share a local deck frame, transported with
//! the hull in flight. On landing it coincides with the surface frame.
//! Store only supported positions, so reloading needs no animation timeline.
use super::*;
use crate::audio::{Sfx, play};
use std::f32::consts::{PI, TAU};

pub(super) mod deck;
mod eva;
mod free;
mod helmet;
pub(super) use helmet::on_foot;
mod posture;
use deck::*;
pub(super) use eva::{CABLE_SEGMENTS, ReelStatus, TETHER_ANCHOR, TETHER_LENGTH};
#[cfg(test)]
pub(super) use posture::aim;
pub(super) use posture::{Place, aim_ray};

const HOLD: f32 = 0.52;
// The inner trim reaches x=8.853 on all four models. Leave room
// for the 0.49 m lateral sweep even while rotating at the jamb.
const SEALED: f32 = 8.36;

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
            Self::Sit => 1.12,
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
            Maneuver::Sit => 1. - self.progress(),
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
            Sit => {
                // Use the nearer armrest and face forward along the shortest
                // arc. A pilot already beside the chair never steps aft.
                let t = self.progress();
                let side = if self.start.x < 0. { -1. } else { 1. };
                let aisle = side * self.start.x.abs().max(1.02);
                let mut q = self.start;
                q.x = q.x.lerp(aisle, smooth(t / 0.30));
                q.y = q.y.lerp(ships::COCKPIT.z, smooth((t - 0.20) / 0.47));
                q.x = q.x.lerp(ships::COCKPIT.x, smooth((t - 0.54) / 0.43));
                let turn = (ship.yaw - self.yaw + PI).rem_euclid(TAU) - PI;
                p.yaw = self.yaw + turn * smooth(t / 0.86);
                p.pitch = self.pitch * (1. - smooth(t / 0.80)) - 0.065 * (PI * t).sin();
                place(ship, p, q, BRIDGE);
            }
            Stand => {
                // Step around the right armrest to face the lift on exit.
                let t = self.standing();
                let mut q = ships::COCKPIT.xz();
                q.x += 1.02 * (smooth((t - 0.10) / 0.31) - smooth((t - 0.69) / 0.31));
                q.y = q.y.lerp(STANDING.y, smooth((t - 0.37) / 0.38));
                p.pitch = -0.13 * (PI * t).sin();
                p.yaw = ship.yaw - PI * smooth((t - 0.02) / 0.87);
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
    eva_spin: DVec3,
    eva_alpha: DVec3,
    pub(super) jump_height: f32,
    // Camera-only angles. Never transmitted or folded into the walker's attitude.
    gaze: Vec2,
    rocks: f32,
    path: terrain::Footpath,
    held: f32,
    pending: Option<Maneuver>,
    release: bool,
    motion: Option<Transit>,
    companions: Vec<u32>,
    posture: Option<posture::Posture>,
    helmet: helmet::Helmet,
    climb: f32,
}

impl Boarding {
    pub(super) fn pan(
        &mut self,
        walker: Option<Position>,
        held: bool,
        delta: Vec2,
        dt: f32,
    ) -> bool {
        let Some(p) = walker else {
            self.gaze = Vec2::ZERO;
            return false;
        };
        if held {
            if delta.is_finite() {
                self.gaze -= delta.clamp_length_max(800.) * 0.003;
            }
            // Wrap onto the shortest return arc. A full orbit does not
            // wind up either the suit controls or the physical tether.
            if self.gaze.x.abs() > PI {
                self.gaze.x = (self.gaze.x + PI).rem_euclid(TAU) - PI;
            }
            let pitch = self
                .posture
                .map_or(p.pitch, |s| s.view().0.rotation.to_euler(EulerRot::YXZ).1);
            self.gaze.y = self.gaze.y.clamp(-1.535 - pitch, 1.535 - pitch);
        } else {
            self.gaze *= (-10. * dt).exp();
            if self.gaze.length_squared() < 1e-7 {
                self.gaze = Vec2::ZERO;
            }
        }
        held
    }

    pub(super) fn view(&self, mut p: Position) -> Position {
        p.yaw += self.gaze.x;
        p.pitch = (p.pitch + self.gaze.y).clamp(-1.535, 1.535);
        p
    }

    #[cfg(test)]
    pub(super) fn gaze(&self) -> Vec2 {
        self.gaze
    }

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

    pub(super) fn eva_prepare(&self) -> f32 {
        if self.pending == Some(Maneuver::Exit) {
            self.progress()
        } else {
            0.
        }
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

/// Preserve pre-clearance checkpoints just inside the pressure door.
/// Do not pull an invalid exterior position through a closed hatch.
pub(super) fn restore_clearance(log: &mut Journal) {
    const OLD_LIMIT: f32 = 8.45;
    let Some(mut p) = log.walker else { return };
    if log.mode != Mode::Flight || !log.ship.valid() || !p.valid() || log.ship.body != p.body {
        return;
    }
    let q = local(log.ship, p);
    if q.x <= SEALED + 0.001
        || q.x > OLD_LIMIT + 0.001
        || Deck::at(q) != Deck::Passage
        || !Deck::Passage.clear(q.xz())
        || (q.y - Deck::Passage.height(q.xz())).abs() >= 0.035
    {
        return;
    }
    let pad = Vec2::new(SEALED, q.z);
    if Deck::Passage.clear(pad) {
        place(log.ship, &mut p, pad, Deck::Passage.height(pad));
        log.walker = Some(p);
    }
}

pub(super) fn stable(log: &Journal) -> bool {
    let Some(p) = log.walker else {
        return log.mode != Mode::Walk;
    };
    let ship = log.ship;
    if (log.ground() && !crate::voyage::nav::landable(ship.body))
        || p.body != ship.body
        || !p.valid()
        || !ship.valid()
    {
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
    if inside(log) && !free::gravity(log) && !log.sim.boots {
        return (
            "失重   ·   WASD 推进    空格 / Ctrl 升降",
            "X 制动    ·    落回甲板后可操作舱门",
        );
    }
    if let Some(place) = posture::aim_offset(log, f.boarding.gaze) {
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
                Deck::Bridge => ("前方驾驶席   ·   后方内梯", "WASD 步行   ·   按住右键环视"),
                Deck::Passage => rooms::hints(log, f, q.xz()),
                Deck::Ground => (
                    "空格 跳跃   ·   右键环视   ·   R 采样",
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
    f.boarding.helmet = default();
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
            f.boarding.helmet.rest(dt);
            f.boarding.velocity = Vec3::ZERO;
            f.scan = 0.;
            if f.boarding.held >= HOLD {
                if action == Maneuver::Stand {
                    // Keep the live inertial velocity when leaving the seat.
                    if pass.log.sim.state.r == DVec3::ZERO && f.course.is_none() && f.cruise == 0. {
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
                f.boarding.helmet = default();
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

// Give the slope test a distance, never a step allowance per render frame.
// Natural relief is continuous. Discrete lips belong to the rock solver.
fn walkable_grade(rise: f64, run: f64) -> bool {
    rise.abs() <= f64::from(terrain::Footpath::MAX_GRADE) * run + 1e-8
}

// Test the transverse grade too. After a wall impact, acceleration
// adds just a little uphill motion to the tangent. Testing only the
// requested bearing would renew that climb on every frame.
fn contour_slide(step: DVec3, rise: f64, slope: impl Fn(DVec3) -> f64) -> Option<DVec3> {
    let run = step.length();
    let across = step.cross(DVec3::Y).normalize_or_zero();
    if rise.abs() <= 1e-8
        || (walkable_grade(rise, run) && walkable_grade(rise.hypot(slope(across) * run), run))
    {
        return None;
    }
    let normal = DVec3::new(slope(DVec3::X), 0., slope(DVec3::Z)).normalize_or_zero();
    Some(step - normal * step.dot(normal))
}

fn surface_stride(p: &mut Position, delta: Vec3) {
    let start = *p;
    let sample = |stride: DVec3| {
        let mut next = start;
        next.advance(stride);
        next.altitude = terrain::height(next.body, next.up);
        next
    };
    let step = delta.as_dvec3().with_y(0.);
    let candidate = sample(step);
    let clear = |next: Position, stride: DVec3| {
        walkable_grade(next.altitude - start.altitude, stride.length()) && !terrain::is_water(next)
    };
    if terrain::is_water(candidate) {
        for along in [step.with_z(0.), step.with_x(0.)] {
            let next = sample(along);
            if along.length_squared() > 1e-14 && clear(next, along) {
                *p = next;
                return;
            }
        }
        return;
    }
    // Use a fixed baseline for the local gradient at every speed.
    let slope = |axis: DVec3| (sample(axis * 0.05).altitude - sample(axis * -0.05).altitude) / 0.10;
    let Some(along) = contour_slide(step, candidate.altitude - start.altitude, slope) else {
        *p = candidate;
        return;
    };
    if along.length_squared() > 1e-14 {
        let next = sample(along);
        if clear(next, along) {
            *p = next;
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
    let floating = !free::gravity(log) && !log.sim.boots;
    let Some(p) = log.walker.as_mut() else { return };
    if dt <= 0. || f.boarding.busy() || f.boarding.place().is_some() {
        return;
    }
    look(p, f, mouse, dt);

    let ship = log.ship;
    let start = *p;
    let mut point = local(ship, start);
    let deck = Deck::at(point);
    let outdoor = deck == Deck::Ground && log.mode == Mode::Walk;
    f.boarding.rocks = if outdoor {
        f.boarding.path.prepare(start);
        f.boarding.path.rise(start) * smooth(platform_edge(point.xz()) / 0.31)
    } else {
        0.
    };
    if deck != Deck::Ground && (f.boarding.jump_height > 0. || floating) {
        free::drift(log, f, keys, deck, point, dt);
        return;
    }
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
    let launch =
        outdoor && f.boarding.jump_height == 0. && keys.just_pressed(Space) && !f.release_lift;
    // Bound the distance between support samples. At a low frame rate a
    // single sprint frame can otherwise span an entire rock or turn a
    // smooth downhill stride into a drop. Sample input and launch once.
    let intervals = if outdoor {
        let speed = target.length().max(f.boarding.velocity.xz().length());
        let rate = if launch || f.boarding.jump_height > 0. {
            90.
        } else {
            0.
        };
        (dt * (speed / 0.09).max(rate)).ceil().max(1.) as u32
    } else {
        1
    };
    for i in 0..intervals {
        point = walk_interval(
            log,
            f,
            deck,
            point,
            target,
            launch && i == 0,
            dt / intervals as f32,
        );
    }
}

fn walk_interval(
    log: &mut Journal,
    f: &mut Flight,
    deck: Deck,
    mut point: Vec3,
    target: Vec3,
    launch: bool,
    dt: f32,
) -> Vec3 {
    let Some(p) = log.walker.as_mut() else {
        return point;
    };
    let ship = log.ship;
    let start = *p;
    let outdoor = deck == Deck::Ground && log.mode == Mode::Walk;
    // A frame covers at most one metre. Outside the hull envelope the
    // geographic chart alone suffices for the rest of this frame. Keep
    // the tilted chart only near the actual gear, lift and pressure hull.
    let near_hull = point.x.abs() < 26. && point.z.abs() < 41.;
    let near_gear = !outdoor
        || (point.x.abs() < 14.5 && point.z.abs() < 26.5 && point.length_squared() < 43. * 43.);
    let lift = |q: Vec3| smooth(platform_edge(q.xz()) / 0.31);
    let old_rocks = f.boarding.rocks;
    let v0 = f.boarding.velocity.with_y(0.);
    let grav_scale = if deck == Deck::Ground {
        (BODIES[p.body].gravity as f32 / 9.81)
            .sqrt()
            .clamp(0.45, 1.05)
    } else {
        1.
    };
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
        if near_gear {
            let basis = level_axes(ship).transpose() * start.frame();
            let d = (basis * delta.as_dvec3()).as_vec3().xz();
            support(ship, &mut end, slide(deck, point.xz(), d), point.y);
        } else {
            surface_stride(&mut end, delta);
        }
        let ledge = f.boarding.path.rise(end)
            * if near_gear {
                lift(local(ship, end))
            } else {
                1.
            };
        let rise = (end.altitude - start.altitude) as f32 + (ledge - old_rocks);
        if let Some(hit) = touchdown_time(
            f.boarding.jump_height,
            f.boarding.velocity.y,
            BODIES[p.body].gravity as f32,
            rise,
            delta.length(),
            dt,
        ) {
            (v, delta) = coast_to_ground(v0, hit, grav_scale, dt);
        }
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
        if near_gear {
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
                let run = start.offset(p.world()).xz().length();
                // The support iteration stops within 0.1 mm at each end.
                // Only resample when this uncertainty could change the verdict.
                if terrain::is_water(*p)
                    || (platform_edge(q).min(platform_edge(point.xz())) > 0.31
                        && !walkable_grade((p.altitude - start.altitude).abs() + 0.0002, run)
                        && !walkable_grade(
                            terrain::height(p.body, p.up) - terrain::height(start.body, start.up),
                            run,
                        ))
                {
                    *p = start;
                    v = Vec3::ZERO;
                }
            }
        } else {
            surface_stride(p, delta);
            let actual = start.offset(p.world()).as_vec3().with_y(0.);
            if (actual - delta).length_squared() > 1e-12 {
                let normal = (delta - actual).normalize_or_zero();
                v -= normal * v.dot(normal).max(0.);
            }
        }
        if outdoor {
            // Deck and terrain slides can deflect a tangent towards a
            // different obstacle. Check the resolved endpoint as well.
            let at = if near_hull { local(ship, *p) } else { point };
            let next = f.boarding.path.rise(*p) * lift(at);
            let step = next - old_rocks;
            let rise = (p.altitude - start.altitude) as f32 + step;
            let above = if air {
                next.max(f.boarding.elevation() + travel + (start.altitude - p.altitude) as f32)
            } else {
                next
            };
            let actual = start.offset(p.world()).as_vec3().with_y(0.);
            let allowance = if air {
                f.boarding.jump_height + travel.max(0.)
            } else {
                terrain::Footpath::STEP_HEIGHT
            };
            let redirected = actual.distance_squared(delta) > 1e-8;
            let high = next > 0. && rise > allowance + 0.0001;
            if f.boarding.path.enters_wood(start, *p, above)
                || ((redirected || high)
                    && f.boarding.path.blocked_slide(
                        start,
                        *p,
                        f.boarding.elevation(),
                        air.then_some(travel),
                    ))
                || (next > 0.
                    && at.x.abs() < 24.5
                    && at.z.abs() < 39.
                    && at.y + next + 1.95 > -6.91)
            {
                *p = start;
                v = Vec3::ZERO;
            } else {
                f.boarding.rocks = next;
                point = at;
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
        if air || (old_rocks > 0. && drop > terrain::Footpath::STEP_HEIGHT + 0.0001) {
            let (dt, travel) = if air {
                (dt, travel)
            } else {
                let (fraction, rise) = f.boarding.path.departure(start, *p, old_rocks);
                *height += rise;
                let fall = dt * (1. - fraction);
                (fall, -0.5 * gravity * fall * fall)
            };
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
            if point.x.abs() < 24.5 && point.z.abs() < 39. {
                let feet = physical(ship, point);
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
    let incline = if air || f.boarding.jump_height > 0. {
        0.
    } else {
        let rise = (p.altitude - start.altitude) as f32 + (f.boarding.rocks - old_rocks);
        let run = start.offset(p.world()).xz().length() as f32;
        (rise.abs() / run.max(0.0001)).min(1.)
    };
    f.boarding.climb = f.boarding.climb.lerp(incline, 1. - (-15. * dt).exp());
    point
}

// A discrete lip cannot act as a moving ramp under the entire stride.
// Find the descending root at the new elevation, including when the
// sole starts below the lip but clears it near the apex of the jump.
fn touchdown_time(
    mut clearance: f32,
    mut vy: f32,
    gravity: f32,
    rise: f32,
    run: f32,
    dt: f32,
) -> Option<f32> {
    if rise.abs() > terrain::Footpath::MAX_GRADE * run + 0.0002 {
        clearance -= rise;
    } else {
        vy -= rise / dt;
    }
    let discriminant = vy * vy + 2. * gravity * clearance;
    if discriminant < 0. {
        return None;
    }
    let impact = discriminant.sqrt();
    // Avoid cancellation close to the surface on a fast descent.
    let hit = if vy < 0. {
        2. * clearance / (impact - vy)
    } else {
        (vy + impact) / gravity
    };
    (0. ..dt).contains(&hit).then_some(hit)
}

#[test]
fn a_lip_near_the_apex_uses_the_descending_ballistic_root() {
    let g = 9.81_f32;
    let launch = 3.9_f32;
    let expected = (launch + (launch * launch - 2. * g * 0.775).sqrt()) / g;
    for start in [0.388, 0.395, 0.397] {
        let clearance = (launch - 0.5 * g * start) * start;
        let vy = launch - g * start;
        let hit = |lip| touchdown_time(clearance, vy, g, lip, 0.12, 0.02);
        assert!((start + hit(0.775).unwrap() - expected).abs() < 0.000005);
        assert_eq!(hit(0.776), None);
    }
}

#[test]
fn natural_grade_limit_does_not_renew_a_step_each_frame() {
    for hz in [10, 30, 60, 120, 144, 240, 480] {
        let run = 6.2 / f64::from(hz);
        for direction in [-1., 1.] {
            assert!(walkable_grade(direction * 1.23 * run, run));
            assert!(!walkable_grade(direction * 1.25 * run, run));
        }
    }
}

#[test]
fn an_oblique_wall_keeps_the_tangent_without_creeping_uphill() {
    for bearing in [0.2_f64, 0.75, 1.2, 2.8, 4.5] {
        let normal = DVec3::new(bearing.cos(), 0., bearing.sin());
        let tangent = normal.cross(DVec3::Y);
        let slope = |q: DVec3| 2.5 * q.dot(normal);
        for hz in [10, 30, 60, 144, 240] {
            let along = tangent * (2.1 / f64::from(hz));
            for push in [0.03, 3.5] {
                let step = along + normal * (push / f64::from(hz));
                let slide = contour_slide(step, slope(step), slope).unwrap();
                assert!(slide.distance(along) < 1e-9);
            }
        }
    }
}

#[test]
fn lunar_downhill_and_touchdown_keep_their_footing_across_frame_rates() {
    for hz in [10, 30, 60, 144, 240] {
        for descent in [false, true] {
            let mut log = Journal::new(3);
            land(&mut log);
            let mut origin = log.ship;
            origin.advance(-DVec3::Z * 90.);
            origin.altitude = terrain::height(origin.body, origin.up);
            origin.yaw = 0.;
            log.mode = Mode::Walk;
            log.walker = Some(origin);
            let mut f = Flight::default();
            let mut keys = ButtonInput::default();
            let expected = if descent {
                keys.press(KeyCode::KeyD);
                keys.press(KeyCode::ShiftLeft);
                f.boarding.path = terrain::Footpath::ramp_for_test(origin, 9., -1.);
                f.boarding.velocity = Vec3::X * 6.2;
                6.2
            } else {
                f.boarding.path = terrain::Footpath::ramp_for_test(origin, 1., 0.);
                f.boarding.velocity = Vec3::new(6.2, -3., 0.);
                f.boarding.jump_height = 0.34;
                let g = BODIES[origin.body].gravity;
                let hit = ((9. + 2. * g * 0.34).sqrt() - 3.) / g;
                // Ballistic coast followed by lunar friction at 9/s.
                6.2 * (hit + (1. - (-9. * (1. - hit)).exp()) / 9.)
            };
            for _ in 0..hz {
                walk(&mut log, &mut f, &keys, Vec2::ZERO, 1. / hz as f32);
                if descent {
                    assert_eq!(f.boarding.jump_height, 0., "{hz} Hz");
                }
            }
            let at = origin.offset(log.walker.unwrap().world());
            assert_eq!(f.boarding.jump_height, 0.);
            assert!((at.x - expected).abs() < 0.0005, "{hz} Hz, x={}", at.x);
            if !descent {
                assert!((at.y + f64::from(f.boarding.rocks) - 1.).abs() < 0.0001);
            }
        }
    }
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
    // EVA velocity is in actual hull axes. Only cabin stride velocities
    // are carried in the navigation chart and need the heading correction.
    if f.boarding.eva.is_none() {
        f.boarding.velocity = Quat::from_rotation_y(turn) * f.boarding.velocity;
    }
    place(log.ship, p, q.xz(), q.y);
}

fn boom(log: &Journal, f: &Flight) -> f32 {
    let Some(p) = log.walker else { return 1. };
    let p = f.boarding.view(p);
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

pub(super) const PILOT_ROOT: Vec3 = Vec3::new(SEAT.x, BRIDGE, SEAT.y);

// Use the same support points as the other crew see over the network.
pub(super) fn cabin_body(log: &Journal, f: &Flight) -> Option<(Transform, f32)> {
    let b = &f.boarding;
    if let (Some(which), Some(anchor)) = (b.place(), b.posture_anchor()) {
        let phase = b.posture_motion().map_or(255, |(_, phase)| phase);
        let (at, rot, drop) = which.crew_pose(anchor, phase);
        return Some((Transform::from_translation(at).with_rotation(rot), drop));
    }
    if let Some(p) = log.walker {
        if !inside(log) && b.motion.is_none() && log.ground() {
            return None;
        }
        let facing = Quat::from_rotation_y(p.yaw - log.ship.yaw);
        let drop = b
            .motion
            .map_or(0., |m| 0.47 * (1. - smooth(m.standing() / 0.31)));
        let point =
            rigid(log.ship, p) + Vec3::Y * b.jump_height + facing * Vec3::Z * (0.18 + 0.2 * drop);
        return Some((
            Transform::from_translation(point).with_rotation(facing),
            drop,
        ));
    }
    f.cockpit
        .then(|| (Transform::from_translation(PILOT_ROOT), 0.47))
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
    let body_yaw = p.yaw;
    let p = f.boarding.view(p);
    let mut cam = cam;
    cam.translation.y += f.boarding.elevation();
    let fraction = boom(log, f);
    let lens = f.boarding.helmet.lens(fov, fraction);
    if fraction >= 1. {
        return (cam, lens);
    }
    let eye = if let Some(m) = f.boarding.motion {
        m.eye()
    } else if inside(log) {
        EYE
    } else {
        1.66
    };
    let (bob, lateral, step_roll) = f.boarding.helmet.view();
    if !log.ground() || inside(log) || f.boarding.busy() {
        let ship = log.ship;
        let origin = log.eye();
        let spin = Quat::from_mat3(&(origin.frame().transpose() * ship.frame()).as_mat3());
        let hull = spin * scene::hull_rotation(ship, log.mode, f);
        let head = Quat::from_euler(EulerRot::YXZ, p.yaw - ship.yaw, p.pitch, step_roll);
        let facing = Quat::from_rotation_y(body_yaw - ship.yaw);
        let offset =
            rigid(ship, p) + facing * Vec3::new(lateral, eye + bob + f.boarding.jump_height, 0.);
        return (
            Transform::from_translation(origin.offset(ship.world()).as_vec3() + hull * offset)
                .with_rotation(hull * head),
            lens,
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
                + Quat::from_rotation_y(body_yaw) * Vec3::X * lateral);
    let t = Transform::from_translation(foot_pos.lerp(cam.translation, fraction))
        .with_rotation(foot_rot.slerp(cam.rotation, fraction));
    (t, lens)
}

#[cfg(test)]
mod tests;
