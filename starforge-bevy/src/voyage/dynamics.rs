//! Inertial flight and AFCS. All commands actuate the same vehicle.
pub use super::orbital::Node;
use super::{orbital, vehicle};
use bevy::math::{DQuat, DVec3};
use serde::{Deserialize, Serialize};
pub const RATES: [f64; 10] = [1., 2., 5., 10., 50., 100., 1000., 10000., 100000., 1000000.];
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mode {
    Manual,
    #[default]
    Assist,
    Guidance,
    Autopilot,
}
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Stage {
    #[default]
    Idle,
    Launch,
    Orbit,
    Transfer,
    Brake,
    Approach,
    Descent,
    Nodes,
    Atmosphere,
    Rendezvous,
    Docked,
    Emergency,
}
#[derive(Default, Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Aim {
    Free,
    #[default]
    Surface,
    Kill,
    Hold,
    Prograde,
    Retrograde,
    Normal,
    AntiNormal,
    Radial,
    AntiRadial,
    Target,
    Away,
    Node,
    Custom(f64, f64, f64),
}
#[derive(Clone, Debug)]
pub enum Command {
    Mode(Mode),
    Aim(Aim),
    Power(bool),
    Engine(vehicle::EngineMode),
    Rescue,
    Warp(usize),
    AutoWarp,
    Until(f64),
    Pause,
    Resume,
    Cancel,
    NodePower(u8),
    Nodes(Vec<Node>, bool),
    Execute(bool),
    Orbit {
        height: f64,
        inclination: f64,
        ecc: f64,
    },
    Go {
        body: usize,
        lat: f64,
        lon: f64,
        land: bool,
        hover: bool,
    },
    Itinerary(Box<orbital::Itinerary>),
    Transfer {
        body: usize,
        departure: f64,
        duration: f64,
        injection: DVec3,
    },
    Air {
        heading: f64,
        height: f64,
        agl: bool,
        speed: f64,
        vertical: f64,
    },
    Hover,
    Return,
    Loiter,
    Dock,
    Formation,
    Undock,
    Boots(bool),
    Artificial(bool),
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Sim {
    pub state: orbital::State,
    pub vehicle: vehicle::Vehicle,
    pub mode: Mode,
    pub warp: usize,
    pub auto_warp: bool,
    #[serde(default = "full_burn")]
    pub node_power: u8,
    #[serde(default)]
    pub itinerary: Option<orbital::Itinerary>,
    pub actual: f64,
    pub paused: bool,
    // Retain intent, never a stale trajectory, orbital state or burn window.
    #[serde(skip)]
    route: Option<(usize, Command)>,
    pub nodes: Vec<Node>,
    pub status: String,
    #[serde(skip)]
    pub(super) terrain_alert: Option<&'static str>,
    pub stage: Stage,
    pub aim: Aim,
    pub stop_at: Option<f64>,
    pub boots: bool,
    pub artificial: bool,
    pub dock: Option<orbital::State>,
    pub eta: f64,
    pub acceleration: DVec3,
    pub gear: bool,
    pub following: Option<u32>,
    pub(super) ready: bool,
    leveling: bool,
    tick: f64,
    rounding: f64,
    correction_at: f64,
    hold: DQuat,
    local: DQuat,
    pub(super) target: usize,
    pub(super) site: Option<DVec3>,
    land: bool,
    home: Option<super::Position>,
    pub(super) altitude: f64,
    plane: DVec3,
    ecc: f64,
    pub(super) air: Option<[f64; 5]>,
    time: f64,
    duration: f64,
    injection: DVec3,
    pub(super) remaining: Option<DVec3>,
    all: bool,
    lock: bool,
    #[serde(default)]
    pub(super) dock_final: bool,
    #[serde(default)]
    pub(super) separating: bool,
    drag: DVec3,
    scan: usize,
    departure: usize,
}
use super::{
    Flight, Journal, missions,
    nav::{self, BODIES, Position},
    ships, terrain,
};
use bevy::{
    math::DMat3,
    prelude::{ButtonInput, EulerRot, KeyCode, Vec2, Vec3},
};
use orbital::{State, center, mu, spin};
use vehicle::{EngineMode, Program, Vehicle};
mod guidance;
mod itinerary;
mod runtime;
mod safety;
pub(super) use safety::warp_limit;
mod station;
pub(super) use runtime::{command, frame, initialize, restore_readings};
pub(super) use station::{STANDOFF, port_frame, station};
impl Default for Sim {
    fn default() -> Self {
        Self {
            state: State::default(),
            vehicle: Vehicle::default(),
            mode: Mode::Assist,
            warp: 0,
            auto_warp: false,
            node_power: full_burn(),
            itinerary: None,
            actual: 1.,
            paused: false,
            route: None,
            nodes: vec![],
            status: String::new(),
            terrain_alert: None,
            stage: Stage::Idle,
            aim: Aim::Surface,
            stop_at: None,
            boots: false,
            artificial: true,
            dock: None,
            eta: 0.,
            acceleration: DVec3::ZERO,
            gear: false,
            following: None,
            ready: false,
            leveling: false,
            tick: 0.,
            rounding: 0.,
            correction_at: 0.,
            hold: DQuat::IDENTITY,
            local: DQuat::IDENTITY,
            target: 0,
            site: None,
            land: false,
            home: None,
            altitude: 0.,
            plane: DVec3::ZERO,
            ecc: 0.,
            air: None,
            time: 0.,
            duration: 0.,
            injection: DVec3::ZERO,
            remaining: None,
            all: false,
            lock: false,
            dock_final: false,
            separating: false,
            drag: DVec3::ZERO,
            scan: 0,
            departure: 0,
        }
    }
}
fn frame_at(p: Position, t: f64) -> DQuat {
    nav::body_to_inertial(p.body, t) * DQuat::from_mat3(&p.frame())
}
fn orientation(p: Position, bank: f32) -> DQuat {
    DQuat::from_euler(EulerRot::YXZ, p.yaw as f64, p.pitch as f64, bank as f64)
}
fn parking(b: usize) -> f64 {
    if !nav::landable(b) {
        BODIES[b].radius * 0.23
    } else {
        (BODIES[b].radius * 0.063).clamp(3000., 500000.)
    }
}
pub(super) fn site(p: Position, land: bool) -> Command {
    Command::Go {
        body: p.body,
        lat: p.up.y.asin().to_degrees(),
        lon: (-p.up.z).atan2(p.up.x).to_degrees(),
        land,
        hover: false,
    }
}
fn full_burn() -> u8 {
    100
}
impl Sim {
    pub fn valid(&self) -> bool {
        let ok = |s: State| s.body < BODIES.len() && s.r.is_finite() && s.v.is_finite();
        (5..=100).contains(&self.node_power)
            && ok(self.state)
            && self
                .itinerary
                .is_none_or(|p| p.valid() && nav::system(p.from) == nav::system(self.state.body))
            && (!self.ready || self.state.r.length() > 1.)
            && self.vehicle.valid()
            && self.acceleration.is_finite()
            && self.drag.is_finite()
            && self.plane.is_finite()
            && self.injection.is_finite()
            && self.remaining.is_none_or(|v| v.is_finite())
            && self.air.is_none_or(|a| a.iter().all(|v| v.is_finite()))
            && self.stop_at.is_none_or(f64::is_finite)
            && [
                self.tick,
                self.rounding,
                self.correction_at,
                self.actual,
                self.altitude,
                self.ecc,
                self.time,
                self.duration,
                self.eta,
            ]
            .iter()
            .all(|n| n.is_finite())
            && self.target < BODIES.len()
            && self.departure < BODIES.len()
            && (!self.ready || nav::system(self.target) == nav::system(self.state.body))
            && self.warp < RATES.len()
            && self
                .nodes
                .iter()
                .all(|n| n.time.is_finite() && n.dv.is_finite())
            && self
                .dock
                .is_none_or(|d| ok(d) && nav::system(d.body) == nav::system(self.state.body))
            && self.home.is_none_or(Position::valid)
            && self.site.is_none_or(|u| u.is_normalized())
            && self.hold.is_normalized()
            && self.local.is_normalized()
    }
    pub fn can_resume_route(&self) -> bool {
        self.stage == Stage::Idle && self.route.is_some()
    }
    fn handoff(&mut self, mode: Mode, msg: &str) {
        let route = self.route.take();
        self.stop(mode, msg);
        self.route = route;
    }
    fn stop(&mut self, mode: Mode, msg: &str) {
        self.route = None;
        self.vehicle.program = Program::Pilot;
        self.following = None;
        self.dock = None;
        self.dock_final = false;
        self.separating = false;
        self.itinerary = None;
        self.stage = Stage::Idle;
        self.auto_warp = false;
        self.mode = mode;
        self.paused = false;
        self.warp = 0;
        self.stop_at = None;
        self.site = None;
        self.air = None;
        self.eta = 0.;
        self.remaining = None;
        self.duration = 0.;
        self.time = 0.;
        self.drag = DVec3::ZERO;
        self.aim = if mode == Mode::Assist {
            Aim::Surface
        } else {
            Aim::Free
        };
        self.terrain_alert = None;
        self.status = msg.into();
    }
    fn start(&mut self, p: Position, t: f64, cmd: Command, ground: bool) -> bool {
        use Command::*;
        let b = p.body;
        let u = self.state.r.normalize();
        let axis = DVec3::Y; // Same J2000 ecliptic plane as Elements and the map.
        let east = frame_at(p, t) * DVec3::X;
        let v = &self.vehicle;
        match cmd {
            Power(on) => {
                self.vehicle.powered = on;
                if !on {
                    self.stop(self::Mode::Manual, "曲率驱动已关闭")
                }
            }
            Mode(m) => {
                self.handoff(m, "控制权已切换");
                self.local = frame_at(p, t).inverse() * self.vehicle.attitude;
            }
            Engine(e) => {
                let mut candidate = self.vehicle;
                candidate.mode = e;
                if !ground
                    && self.mode == self::Mode::Autopilot
                    && matches!(
                        self.stage,
                        Stage::Descent | Stage::Approach | Stage::Launch | Stage::Atmosphere
                    )
                    && candidate.lift_accel() < mu(b) / self.state.r.length_squared() * 1.03
                    && candidate.lift_accel() < self.vehicle.lift_accel()
                {
                    return false;
                }
                self.vehicle.mode = e;
            }
            Aim(a) => {
                self.aim = a;
                self.hold = self.vehicle.attitude;
                self.local = frame_at(p, t).inverse() * self.hold;
            }
            AutoWarp => return false, // Session preference handled in runtime::command.
            Rescue => return false,   // Handled by runtime with full crew context.
            Warp(i) => {
                self.auto_warp = false;
                self.warp = i.min(9);
                self.stop_at = None
            }
            Until(x) => {
                if x > t {
                    self.auto_warp = false;
                    self.stop_at = Some(x);
                    self.warp = 9
                }
            }
            Artificial(on) => self.artificial = on,
            Boots(on) => self.boots = on,
            Pause => {
                self.paused = true;
                self.warp = 0
            }
            Resume => self.paused = false,
            Undock => self.undock(),
            Cancel => {
                self.stop(self::Mode::Guidance, "自由滑行");
                self.dock = None
            }
            NodePower(percent) => {
                if self.stage != Stage::Nodes {
                    self.node_power = percent.clamp(5, 100);
                }
            }
            Nodes(mut n, run) => {
                if self.stage == Stage::Nodes
                    || n.len() > 32
                    || n.iter()
                        .any(|n| !n.time.is_finite() || !n.dv.length().is_finite())
                {
                    return false;
                }
                n.sort_by(|a, b| a.time.total_cmp(&b.time));
                self.nodes = n;
                if run {
                    return self.start(p, t, Execute(true), ground);
                }
            }
            Itinerary(plan) => {
                let plan = *plan;
                if !plan.valid()
                    || plan.from != b
                    || plan.arrival() <= t
                    || plan.window.departure + 120. < t
                    || plan.air.is_some() && !v.shield
                    || v.tripped
                {
                    self.status = "航线已失效，请检查热盾、曲率驱动与出发窗口".into();
                    return false;
                }
                let leg = Transfer {
                    body: plan.first(),
                    departure: plan.window.departure,
                    duration: plan
                        .assist
                        .map_or(plan.window.duration, |a| a.at - plan.window.departure),
                    injection: plan.window.injection,
                };
                let launched = self.start(p, t, leg, ground);
                if self.mode == self::Mode::Autopilot
                    && self.target == plan.first()
                    && self.time == plan.window.departure
                    && self.duration > 0.
                {
                    self.itinerary = Some(plan);
                    self.status = if plan.assist.is_some() {
                        "借力航线 · 第一段"
                    } else {
                        "大气辅助捕获 · 转移"
                    }
                    .into();
                }
                return launched;
            }
            Return => {
                if let Some(home) = self.home {
                    return self.start(p, t, site(home, true), ground);
                } else {
                    self.status = "尚未记录起点".into()
                }
            }
            _ => {
                if !v.powered
                    || v.tripped
                    || ground && v.lift_accel() < mu(b) / self.state.r.length_squared() * 1.03
                {
                    self.status = "检查曲率驱动、电源、热保护或垂直推重比".into();
                    return false;
                }
                let target = match cmd {
                    Go { body, .. } | Transfer { body, .. } => body,
                    _ => b,
                };
                if target >= BODIES.len() || nav::system(b) != nav::system(target) {
                    self.status = "跨恒星系请使用跃迁".into();
                    return false;
                }
                if matches!(cmd, Go { land: true, .. }) && !nav::landable(target) {
                    self.status = "无固体表面".into();
                    return false;
                }
                if matches!(cmd, Execute(_)) && (ground || self.nodes.is_empty()) {
                    self.status = "需要在飞行中设置节点".into();
                    return false;
                }
                if ground {
                    self.home = Some(p)
                };
                self.stop(self::Mode::Autopilot, "飞控工作中");
                self.route = match &cmd {
                    Go { .. } | Orbit { .. } | Dock | Air { .. } => Some((b, cmd.clone())),
                    _ => None,
                };
                self.target = target;
                self.departure = b;
                self.land = false;
                self.scan = 0;
                self.injection = DVec3::ZERO;
                self.correction_at = 0.;
                self.plane = u.cross(east);
                self.ecc = 0.;
                self.altitude = parking(b);
                self.aim = self::Aim::Surface;
                self.local = DQuat::from_rotation_y(p.yaw as f64);
                self.stage = match cmd {
                    Orbit {
                        height,
                        inclination,
                        ecc,
                    } => {
                        self.altitude = height.max(parking(b) * 0.55);
                        let horizontal = axis.reject_from_normalized(u);
                        let cos =
                            (inclination.cos() / horizontal.length().max(1e-9)).clamp(-1., 1.);
                        self.plane = horizontal.try_normalize().unwrap_or(u.cross(east)) * cos
                            + axis.cross(u).normalize_or_zero() * (1. - cos * cos).sqrt();
                        self.ecc = ecc.clamp(0., 0.95);
                        Stage::Launch
                    }
                    Go {
                        lat,
                        lon,
                        land,
                        hover,
                        ..
                    } => {
                        self.site = (land || hover).then(|| nav::normal(lat, lon));
                        self.land = land;
                        if b == target && self.site.is_none() {
                            Stage::Orbit
                        } else if b == target {
                            Stage::Approach
                        } else if p.altitude < parking(b) * 0.75 {
                            Stage::Launch
                        } else {
                            Stage::Transfer
                        }
                    }
                    Transfer {
                        departure,
                        duration,
                        injection,
                        ..
                    } => {
                        self.time = departure;
                        self.duration = duration;
                        self.injection = injection;
                        if p.altitude < parking(b) * 0.75 {
                            Stage::Launch
                        } else {
                            Stage::Transfer
                        }
                    }
                    Execute(all) => {
                        self.all = all;
                        self.nodes.sort_by(|a, b| a.time.total_cmp(&b.time));
                        self.aim = self::Aim::Node;
                        Stage::Nodes
                    }
                    Dock | Formation => {
                        self.lock = matches!(cmd, Dock);
                        let port = station(b, t);
                        self.dock = Some(port);
                        self.altitude = port.r.length() - p.radius();

                        self.status = "空间站交会 · 规划进近".into();
                        if ground || p.altitude < self.altitude * 0.5 {
                            Stage::Launch
                        } else {
                            Stage::Rendezvous
                        }
                    }
                    Air {
                        heading,
                        height,
                        agl,
                        speed,
                        vertical,
                    } => {
                        self.air = Some([heading, height, agl as u8 as f64, speed, vertical]);
                        Stage::Atmosphere
                    }
                    Loiter => {
                        self.site = Some(p.up);
                        self.air = Some([0., 500., 1., 80., 0.]);
                        Stage::Atmosphere
                    }
                    _ => {
                        if ground {
                            self.site = Some(p.up);
                        }
                        self.altitude = if ground { p.altitude + 80. } else { p.altitude };
                        Stage::Atmosphere
                    }
                };
                // Each newly armed route starts in real time.
                self.auto_warp = false;
                self.warp = 0;
                return ground;
            }
        }
        false
    }
}
impl Sim {
    pub(super) fn reset_after_jump(&mut self) {
        self.stop(Mode::Assist, "跃迁完成");
        self.ready = false;
        self.dock = None;
        self.nodes.clear();
        self.home = None;
    }
}
#[cfg(test)]
mod tests;

/// Cancel an approach without discarding momentum. Close to the surface,
/// protect the undercarriage before handing control back to the pilot.
pub(super) fn abort(log: &mut Journal, f: &mut Flight, keys: &ButtonInput<KeyCode>) {
    f.interlock.brake(keys);
    f.avionics.braking = false;
    let p = log.ship;
    if p.altitude - terrain::height(p.body, p.up) < 35.
        && !terrain::go_around_blocked(p, f.guard.variant)
    {
        command(log, f, Command::Hover);
        log.sim.altitude = p.altitude + 80.;
        log.sim.site = Some(p.up);
        f.auto_vertical = true;
        f.apron = Some(terrain::Landing::at(p));
        f.notify("复飞 · 垂直爬升");
    } else {
        command(log, f, Command::Mode(Mode::Assist));
        // Match the last vertical pose retained by passengers, even when
        // this approach started beside the previous launch pad.
        f.auto_vertical = false;
        f.apron = Some(terrain::Landing::at(p));
        f.clear_distant_apron(p);
        f.avionics.braking = true;
        f.notify("进近中止 · 推力制动");
    }
}
