//! Small, opt-in Sol expeditions on a trusted LAN. Each pilot owns their
//! vehicle. Only the host can assign callsigns, relay poses and publish the
//! shared expedition. A guest contributes requests, never a save or world.
use super::*;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, VecDeque},
    hash::{BuildHasher, RandomState},
    io,
    net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket},
    time::{Duration, Instant},
};

mod cabin;
mod sync;
pub(super) use cabin::Cabin;

const PORT: u16 = 17890;
const VERSION: u8 = 6;
const LIMIT: usize = 8;
const MAX_PACKET: usize = 1200;
const STEP: Duration = Duration::from_millis(66);
const TIMEOUT: Duration = Duration::from_secs(15);
const RETRY: Duration = Duration::from_millis(650);
const REPORT: Duration = Duration::from_millis(260);
const MAX_REQUEST: usize = 460;

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub(super) struct Pose {
    pub ship: Position,
    /// The reference ID is ship.body. Never send velocity independently
    /// of its epoch and origin, even on the frame containing an SOI change.
    #[serde(rename = "u")]
    pub utc: f64,
    // 0 = normal, 1 = requested, 2 = authority running at five times.
    #[serde(default, rename = "q", skip_serializing_if = "no_vote")]
    pub clock: u8,
    #[serde(rename = "v")]
    pub velocity: DVec3,
    pub walker: Option<Position>,
    pub landed: bool,
    pub variant: usize,
    pub paint: [u8; 3],
    pub trim: [u8; 3],
    pub bank: f32,
    // During capture the visible YXZ angles travel in the normal pose
    // fields. Keep the deck's navigation frame in the very same datagram.
    #[serde(default, rename = "a", skip_serializing_if = "Option::is_none")]
    pub capture_nav: Option<[f32; 2]>,
    pub thrust: f32,
}

fn no_vote(v: &u8) -> bool {
    *v == 0
}
pub(super) fn can_accelerate(l: &Journal, f: &Flight) -> bool {
    (l.ground() || l.sim.stage == dynamics::Stage::Docked)
        && l.walker.is_none()
        && f.station.is_none()
        && !f.crew.aboard()
        && !f.boarding.busy()
        && f.course.is_none()
        && f.crew.manifest.is_empty()
}
impl Pose {
    fn local(pass: &Passport, f: &Flight) -> Self {
        let log = &pass.log;
        let rgb = |c: Color| {
            let col = c.to_srgba();
            [col.red, col.green, col.blue].map(|v| (v * 255.).round() as u8)
        };
        let mut ship = log.ship;
        let mut bank = f.bank;
        let capture_nav = if f.alignment.is_some() && log.mode == Mode::Flight && !f.crew.aboard() {
            let navigation = [ship.yaw, ship.pitch];
            // Keep the near-vertical heading stable before rounding to
            // the three single-precision protocol angles.
            let (yaw, pitch, roll) = scene::hull_rotation(ship, log.mode, f)
                .as_dquat()
                .normalize()
                .to_euler(EulerRot::YXZ);
            (ship.yaw, ship.pitch, bank) = (yaw as f32, pitch as f32, roll as f32);
            Some(navigation)
        } else {
            None
        };
        let state = log.sim.state;
        let velocity = if state.body == ship.body && state.r.length_squared() > 1. && !log.ground()
        {
            state.v
        } else {
            orbital::surface(ship, log.utc).v
        };
        Self {
            ship,
            utc: log.utc,
            clock: if f.fast_vote && can_accelerate(log, f) {
                1 + u8::from(f.room_fast)
            } else {
                0
            },
            velocity,
            walker: log
                .walker
                .filter(|_| log.ground() && !boarding::inside(log) && !f.boarding.busy())
                .map(|mut walker| {
                    // Peers draw the feet, not the archival support datum.
                    walker.altitude += f64::from(f.boarding.elevation());
                    walker
                }),
            landed: log.ground(),
            variant: pass.variant,
            paint: rgb(pass.paint),
            trim: rgb(pass.trim),
            bank,
            capture_nav,
            thrust: f.engine_power(log),
        }
    }
    pub(super) fn motion(&self) -> orbital::State {
        orbital::State {
            body: self.ship.body,
            r: nav::body_to_inertial(self.ship.body, self.utc) * self.ship.world(),
            v: self.velocity,
        }
    }

    pub(super) fn deck_frame(&self) -> (Position, Option<Quat>) {
        let mut ship = self.ship;
        let rotation = self.capture_nav.map(|[yaw, pitch]| {
            let q = Quat::from_euler(EulerRot::YXZ, ship.yaw, ship.pitch, self.bank);
            ship.yaw = yaw;
            ship.pitch = pitch;
            q
        });
        (ship, rotation)
    }

    fn valid(&self) -> bool {
        let ship = self.ship;
        ship.valid()
            && self.clock <= 2
            && self.utc.abs() < 1e12
            && self.velocity.length_squared() <= 3.01e8_f64.powi(2)
            && self.capture_nav.is_none_or(|[yaw, pitch]| {
                !self.landed
                    && crate::voyage::nav::landable(ship.body)
                    && Position { yaw, pitch, ..ship }.valid()
            })
            && self.variant < crate::data::SHIP_MODEL_NAMES.len()
            && self.bank.abs() <= std::f32::consts::PI
            && (0.0..=2.).contains(&self.thrust)
            && (!self.landed || crate::voyage::nav::landable(ship.body))
            && (crate::voyage::nav::landable(ship.body) || ship.altitude >= ship.radius() * 0.08)
            && self
                .walker
                .is_none_or(|p| self.landed && p.valid() && p.body == ship.body)
    }
}

pub(super) struct Peer {
    pub name: String,
    pub pose: Pose,
    pub received: Instant,
    pub seq: u64,
}

#[derive(Serialize, Deserialize)]
enum Message {
    Hello {
        version: u8,
        code: String,
        name: String,
        #[serde(default)]
        identity: u64,
    },
    Welcome {
        id: u32,
        key: u64,
        name: String,
    },
    Denied,
    ArchiveFull,
    State {
        seq: u64,
        pose: Pose,
        receipt: Option<sync::Receipt>,
    },
    Request {
        seq: u64,
        body: String,
    },
    Pilot {
        id: u32,
        name: String,
        seq: u64,
        pose: Pose,
    },
    Cabin {
        id: u32,
        seq: u64,
        state: Cabin,
    },
    Say(String),
    Radio(String),
    Gone(u32),
    Leave,
}

#[derive(Serialize, Deserialize)]
struct Packet {
    // Nonce on the handshake, per-connection tag thereafter. Discard delayed
    // packets from an earlier connection at the same address.
    tag: u64,
    msg: Message,
}

struct FrameParts {
    seq: u64,
    at: Instant,
    pose: Option<Pose>,
    request: Option<String>,
}

#[derive(Default)]
struct ReportQueue {
    frames: VecDeque<FrameParts>,
    last: Option<(u64, Instant)>,
}
impl ReportQueue {
    // UDP can reorder both halves, even across adjacent pose updates.
    fn pair(
        &mut self,
        seq: u64,
        now: Instant,
        pose: Option<Pose>,
        request: Option<String>,
    ) -> Option<(Pose, String)> {
        if self
            .last
            .is_some_and(|(n, t)| seq <= n || now.duration_since(t) < REPORT / 2)
        {
            return None;
        }
        self.frames.retain(|f| now.duration_since(f.at) <= REPORT);
        if let Some(f) = self.frames.iter_mut().find(|f| f.seq == seq) {
            f.pose = f.pose.or(pose);
            f.request = f.request.take().or(request);
            if let (Some(p), Some(body)) = (f.pose, f.request.as_ref()) {
                let pair = (p, body.clone());
                self.last = Some((seq, now));
                self.frames.retain(|f| f.seq > seq);
                return Some(pair);
            }
        } else {
            if self.frames.len() >= 8 {
                self.frames.pop_front();
            }
            self.frames.push_back(FrameParts {
                seq,
                at: now,
                pose,
                request,
            });
        }
        None
    }
}
struct Member {
    addr: SocketAddr,
    nonce: u64,
    key: u64,
    // Stable across connections. Never relay this through the pilot roster.
    identity: u64,
    name: String,
    seen: Instant,
    last_chat: Option<Instant>,
    reports: ReportQueue,
    world: sync::Sender,
}

enum Role {
    Host {
        members: BTreeMap<u32, Member>,
        next_id: u32,
        retired: VecDeque<u64>,
    },
    Joining {
        addr: SocketAddr,
        nonce: u64,
        since: Instant,
    },
    Guest {
        addr: SocketAddr,
        key: u64,
        id: u32,
        seen: Instant,
        joined: Instant,
        unconfirmed: Option<(u64, Instant)>,
        world: Box<sync::Receiver>,
    },
}

struct Link {
    inactivity: Duration,
    socket: UdpSocket,
    role: Role,
    next: Instant,
    channel: cabin::Channel,
    // IDs never repeat within a room. A delayed snapshot cannot resurrect a
    // wingmate after the host has already announced their departure.
    departed: VecDeque<u32>,
    seq: u64,
}

#[derive(Resource)]
pub(super) struct Squad {
    pub name: String,
    pub address: String,
    pub code: String,
    pub status: String,
    pub peers: BTreeMap<u32, Peer>,
    pub cabin: Cabin,
    pub cabins: BTreeMap<u32, (Cabin, Instant)>,
    pub chat: VecDeque<String>,
    pub draft: String,
    pub recent: f32,
    pub(super) office: coop::Office,
    link: Option<Link>,
}

fn tag() -> u64 {
    RandomState::new().hash_one(Instant::now())
}
fn clean(s: &str, limit: usize) -> String {
    s.chars()
        .filter(|c| !c.is_control())
        .take(limit)
        .collect::<String>()
        .trim()
        .to_owned()
}
impl Default for Squad {
    fn default() -> Self {
        Self {
            name: format!("领航员{:04}", tag() % 10000),
            address: format!("127.0.0.1:{PORT}"),
            code: default(),
            status: "离线".into(),
            peers: default(),
            cabin: default(),
            cabins: default(),
            chat: default(),
            draft: default(),
            recent: 0.,
            office: default(),
            link: None,
        }
    }
}

fn send(socket: &UdpSocket, addr: SocketAddr, tag: u64, msg: Message) {
    if let Ok(bytes) = serde_json::to_vec(&Packet { tag, msg })
        && bytes.len() <= MAX_PACKET
    {
        // A congested link must never block the render or autopilot loop.
        let _ = socket.send_to(&bytes, addr);
    }
}

fn open(port: u16) -> io::Result<UdpSocket> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, port))?;
    socket.set_nonblocking(true)?;
    Ok(socket)
}

// UDP connect only asks the OS for its preferred outbound interface.
fn local_ip() -> Option<Ipv4Addr> {
    let sock = open(0).ok()?;
    sock.connect((Ipv4Addr::new(192, 168, 1, 1), PORT)).ok()?;
    match sock.local_addr().ok()? {
        SocketAddr::V4(a) => Some(*a.ip()),
        _ => None,
    }
}

fn broadcast_chat(socket: &UdpSocket, members: &BTreeMap<u32, Member>, line: &str) {
    for m in members.values() {
        send(socket, m.addr, m.key, Message::Radio(line.into()));
    }
}

impl Squad {
    pub fn peer_id(&self) -> Option<u32> {
        match self.link.as_ref().map(|l| &l.role) {
            Some(Role::Joining { .. }) => None,
            Some(Role::Guest { id, .. }) => Some(*id),
            _ => Some(1),
        }
    }
    pub fn online(&self) -> bool {
        self.link.is_some()
    }
    pub fn is_host(&self) -> bool {
        matches!(self.link.as_ref().map(|l| &l.role), Some(Role::Host { .. }))
    }
    pub fn connected(&self) -> bool {
        self.link
            .as_ref()
            .is_some_and(|l| !matches!(l.role, Role::Joining { .. }))
    }

    /// Find a real hull, excluding the duplicate poses sent by visitors.
    /// An engaged formation loses lock rather than silently switching to
    /// another ship crossing our flight path.
    fn formation_leader(
        &self,
        log: &Journal,
        f: &Flight,
        now: Instant,
    ) -> Option<(u32, orbital::State)> {
        if !self.connected() || f.crew.aboard() {
            return None;
        }
        let locked = log.sim.following;
        let own = nav::body_to_inertial(log.ship.body, log.utc) * log.ship.world();
        self.peers
            .iter()
            .filter_map(|(&id, peer)| {
                let p = peer.pose;
                if locked.is_some_and(|n| n != id || f.leader.map(|(prior, _)| prior) != Some(id))
                    || self.peer_id() == Some(id)
                    || p.landed
                    || p.ship.body != log.ship.body
                    || now.saturating_duration_since(peer.received) > Duration::from_millis(500)
                    || self.cabins.get(&id).is_some_and(|(c, _)| c.aboard != 0)
                {
                    return None;
                }
                let mut state = p.motion();
                // A 66 ms sample interval is already half a kilometre at LEO
                // speed. Extrapolate to this tick, rejecting an unsynced clock.
                let dt = log.utc - p.utc;
                if dt.abs() > 2. {
                    return None;
                }
                state.r += state.v * dt.clamp(-0.5, 0.5);
                let range2 = state.r.distance_squared(own);
                (range2 <= 100_000_f64.powi(2)).then_some((id, state, range2))
            })
            .min_by(|a, b| a.2.total_cmp(&b.2))
            .map(|(id, state, _)| (id, state))
    }

    // Only the authenticated room host (pilot 1) sets the ephemeris epoch.
    // Packet timestamps are monotonic locally, not host wall-clock samples.
    fn sync_clock(&self, f: &mut Flight, now: Instant) {
        f.online = self.online();
        f.clock_sync = None;
        let fresh =
            |p: &Peer| now.saturating_duration_since(p.received) < Duration::from_millis(450);
        // Guests follow only the host. A host must hear from every admitted
        // member, including clients whose first pose has not arrived yet.
        f.room_fast = f.fast_vote
            && match self.link.as_ref().map(|l| &l.role) {
                Some(Role::Host { members, .. }) => {
                    !members.is_empty()
                        && members.keys().all(|id| {
                            self.peers
                                .get(id)
                                .is_some_and(|p| fresh(p) && p.pose.clock != 0)
                        })
                }
                Some(Role::Guest { .. }) => self
                    .peers
                    .get(&1)
                    .is_some_and(|p| fresh(p) && p.pose.clock == 2),
                _ => false,
            };
        if self.connected()
            && !self.is_host()
            && let Some(host) = self.peers.get(&1)
        {
            let age = now.saturating_duration_since(host.received);
            if age < Duration::from_secs(2) {
                f.clock_sync = Some(
                    host.pose.utc
                        + age.as_secs_f64()
                            * if host.pose.clock == 2 && fresh(host) {
                                5.
                            } else {
                                1.
                            },
                );
            }
        }
    }
    fn notice(&mut self, text: String) {
        if self.chat.len() >= 64 {
            self.chat.pop_front();
        }
        self.recent = 6.;
        self.chat.push_back(text);
    }
    fn start(&mut self, host: bool) -> Result<(), String> {
        self.listen(host, false)
    }
    pub(super) fn check_pair(&mut self, host: bool, capture: bool) -> Result<(), String> {
        self.listen(host, true)?;
        // Isolated software-render captures can block in a driver shader
        // compiler. Preserve only membership. Control and cabin freshness
        // never receive a grace period. Re-run with --no-shots for timing.
        if capture && let Some(link) = &mut self.link {
            link.inactivity = Duration::from_secs(180);
        }
        Ok(())
    }
    fn listen(&mut self, host: bool, loopback: bool) -> Result<(), String> {
        if self.online() {
            return Err("请先退出当前房间".into());
        }
        let addr = self
            .address
            .trim()
            .parse::<SocketAddrV4>()
            .map_err(|_| "地址格式为 IPv4:端口")?;
        self.name = clean(&self.name, 16);
        if self.name.is_empty() {
            return Err("请输入呼号".into());
        }
        if !host
            && (addr.port() == 0
                || addr.ip().is_unspecified()
                || addr.ip().is_multicast()
                || addr.ip().is_broadcast())
        {
            return Err("请填写房主的 IPv4 和端口".into());
        }
        self.code = self.code.trim().to_string();
        if !host && (self.code.len() != 6 || !self.code.bytes().all(|b| b.is_ascii_digit())) {
            return Err("请输入六位数字房间码".into());
        }
        if !self.office.activate() {
            return Err(self.office.notice.clone());
        }
        let socket = if loopback {
            UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).and_then(|socket| {
                socket.set_nonblocking(true)?;
                Ok(socket)
            })
        } else {
            open(if host { addr.port() } else { 0 })
        }
        .map_err(|e| format!("无法打开 UDP 端口 · {e}"))?;
        let now = Instant::now();
        let role = if host {
            self.code = format!("{:06}", tag() % 1_000_000);
            self.address = format!(
                "{}:{}",
                if loopback {
                    Ipv4Addr::LOCALHOST
                } else {
                    local_ip().unwrap_or(Ipv4Addr::UNSPECIFIED)
                },
                socket.local_addr().map_err(|e| e.to_string())?.port()
            );
            self.status = "房间已创建".into();
            Role::Host {
                members: default(),
                next_id: 2,
                retired: default(),
            }
        } else {
            self.status = "正在连接房主…".into();
            Role::Joining {
                addr: addr.into(),
                nonce: tag(),
                since: now,
            }
        };
        self.office.disconnect();
        self.chat.clear();
        self.peers.clear();
        self.cabin = default();
        self.cabins.clear();
        self.draft.clear();
        self.recent = 0.;
        self.link = Some(Link {
            inactivity: TIMEOUT,
            socket,
            role,
            next: now,
            channel: default(),
            departed: default(),
            seq: 0,
        });
        Ok(())
    }
    pub fn host(&mut self) {
        if let Err(e) = self.start(true) {
            self.status = e;
        }
    }
    pub fn join(&mut self) {
        if let Err(e) = self.start(false) {
            self.status = e;
        }
    }
    pub fn leave(&mut self) {
        if let Some(l) = self.link.take() {
            match l.role {
                Role::Host { members, .. } => {
                    for m in members.values() {
                        send(&l.socket, m.addr, m.key, Message::Leave);
                    }
                }
                Role::Guest { addr, key, .. } => send(&l.socket, addr, key, Message::Leave),
                Role::Joining { .. } => {}
            }
        }
        self.office.disconnect();
        self.peers.clear();
        self.cabin = default();
        self.cabins.clear();
        self.chat.clear();
        self.draft.clear();
        self.recent = 0.;
        self.status = "已断开连接".into();
    }
    pub fn send_chat(&mut self) {
        let text = clean(&self.draft, 100);
        if text.is_empty() {
            return;
        }
        let Some(l) = &self.link else {
            return;
        };
        match &l.role {
            Role::Joining { .. } => return,
            Role::Guest { addr, key, .. } => send(&l.socket, *addr, *key, Message::Say(text)),
            Role::Host { members, .. } => {
                let line = format!("{}  ·  {text}", self.name);
                broadcast_chat(&l.socket, members, &line);
                self.notice(line);
            }
        }
        self.draft.clear();
    }

    fn pose(&mut self, id: u32, name: String, pose: Pose, seq: u64, now: Instant) {
        if !pose.valid()
            || id == 0
            || self.peers.get(&id).is_some_and(|p| p.seq >= seq)
            || (!self.peers.contains_key(&id) && self.peers.len() >= LIMIT - 1)
        {
            return;
        }
        self.peers.insert(
            id,
            Peer {
                name,
                pose,
                received: now,
                seq,
            },
        );
    }

    fn retire(&mut self, departed: &mut VecDeque<u32>, id: u32) {
        if id <= 1 || departed.contains(&id) {
            return;
        }
        if departed.len() >= 64 {
            departed.pop_front();
        }
        departed.push_back(id);
        self.peers.remove(&id);
        self.cabins.remove(&id);
    }
    fn install_manifest(&mut self, raw: &[u8], departed: &mut VecDeque<u32>) -> bool {
        let previous = self.office.peers().clone();
        if !self.office.install(raw) {
            return false;
        }
        // A peer can send a pose before the first authenticated report.
        // Only retire IDs previously present in the authoritative roster.
        for id in previous.into_keys() {
            if !self.office.peers().contains_key(&id) {
                self.retire(departed, id);
            }
        }
        true
    }
    #[cfg(test)]
    fn poll(&mut self, pose: Pose, now: Instant) {
        self.drain(now);
        self.broadcast(pose, now);
    }
    fn drain(&mut self, now: Instant) {
        let Some(mut l) = self.link.take() else {
            return;
        };
        let mut bytes = [0; MAX_PACKET + 1];
        l.channel.begin_drain(now);
        // Bound work even if the network delivers an entire burst in one tick.
        for _ in 0..96 {
            let (size, source) = match l.socket.recv_from(&mut bytes) {
                Ok(packet) => packet,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    l.channel.drained();
                    break;
                }
                Err(_) => break,
            };
            if size > MAX_PACKET {
                continue;
            }
            if bytes[..size].starts_with(sync::PREFIX) {
                if let Role::Guest {
                    addr, key, world, ..
                } = &mut l.role
                    && *addr == source
                {
                    world.receive(&bytes[..size], *key, now, |raw| {
                        self.install_manifest(raw, &mut l.departed)
                    });
                }
                continue;
            }
            let Ok(packet) = serde_json::from_slice::<Packet>(&bytes[..size]) else {
                continue;
            };
            if let Some(reason) = self.receive(&mut l, source, packet, now) {
                self.leave();
                self.status = reason.into();
                return;
            }
        }
        if let Role::Guest { unconfirmed, .. } = &mut l.role {
            match (self.office.ticket(), *unconfirmed) {
                (Some(id), Some((last, since))) if id == last => {
                    if now.duration_since(since) > TIMEOUT {
                        self.link = Some(l);
                        self.leave();
                        self.status = "回执超时，结果未确认。重连后先查日志与余额".into();
                        self.office.notice = self.status.clone();
                        return;
                    }
                }
                (Some(id), _) => *unconfirmed = Some((id, now)),
                (None, _) => *unconfirmed = None,
            }
        }
        match &mut l.role {
            Role::Joining { since, .. } if now.duration_since(*since) > TIMEOUT => {
                self.leave();
                self.status = "连接超时，请检查地址和 UDP 防火墙".into();
                return;
            }
            Role::Guest { joined, .. }
                if self.office.waiting() && now.duration_since(*joined) > TIMEOUT =>
            {
                self.leave();
                self.status = "未能同步远征档，请房主检查磁盘与名册后重连".into();
                return;
            }
            Role::Guest { seen, .. } if now.duration_since(*seen) > l.inactivity => {
                self.leave();
                self.status = "与房主失去连接".into();
                return;
            }
            Role::Host {
                members, retired, ..
            } => {
                let expired = members
                    .iter()
                    .filter_map(|(&id, m)| {
                        (now.duration_since(m.seen) > l.inactivity).then_some(id)
                    })
                    .collect::<Vec<_>>();
                for id in expired {
                    self.remove(&l.socket, members, retired, id);
                }
            }
            _ => self
                .peers
                .retain(|_, p| now.duration_since(p.received) < l.inactivity),
        }
        l.channel.expire(self, &l.role, now);
        self.link = Some(l);
    }

    fn publish_frame(&mut self, pass: &Passport, f: &Flight, now: Instant) {
        if !self.online() {
            return;
        }
        if !self.is_host() && self.connected() {
            self.office.refresh_beacon(pass, f);
        }
        self.cabin = crew::advertise(f, pass);
        self.broadcast(Pose::local(pass, f), now);
    }
    fn broadcast(&mut self, pose: Pose, now: Instant) {
        let Some(mut l) = self.link.take() else {
            return;
        };
        if now >= l.next {
            l.seq += 1;
            l.next = now + STEP;
            match &mut l.role {
                Role::Joining { addr, nonce, .. } => {
                    send(
                        &l.socket,
                        *addr,
                        *nonce,
                        Message::Hello {
                            version: VERSION,
                            code: self.code.clone(),
                            name: self.name.clone(),
                            identity: self.office.token(),
                        },
                    );
                    l.next = now + RETRY;
                }
                Role::Guest {
                    addr, key, world, ..
                } => {
                    let seq = l.seq;
                    send(
                        &l.socket,
                        *addr,
                        *key,
                        Message::State {
                            seq,
                            pose,
                            receipt: world.receipt(),
                        },
                    );
                    // Pair a report with the exact position just sent. Keeping
                    // it separate leaves room for a full EVA pose on the wire.
                    if world.next_request.is_none_or(|deadline| {
                        now >= deadline || (self.office.pending() && now + REPORT / 2 >= deadline)
                    }) {
                        world.next_request = Some(now + REPORT);
                        if let Some(raw) = self.office.request()
                            && (1..=MAX_REQUEST).contains(&raw.len())
                            && let Ok(body) = String::from_utf8(raw)
                        {
                            send(&l.socket, *addr, *key, Message::Request { seq, body });
                        }
                    }
                }
                Role::Host { members, .. } => {
                    for (&to, m) in members {
                        let relay = |id, name, seq, pose| {
                            send(
                                &l.socket,
                                m.addr,
                                m.key,
                                Message::Pilot {
                                    id,
                                    name,
                                    seq,
                                    pose,
                                },
                            )
                        };
                        relay(1, self.name.clone(), l.seq, pose);
                        for (&id, p) in &self.peers {
                            if id != to {
                                relay(id, p.name.clone(), p.seq, p.pose);
                            }
                        }
                        m.world.publish(&self.office, to, m.key, now, |bytes| {
                            let _ = l.socket.send_to(bytes, m.addr);
                        });
                    }
                }
            }
            l.channel.publish(self, &l.socket, &l.role, l.seq);
        }
        self.link = Some(l);
    }

    fn remove(
        &mut self,
        socket: &UdpSocket,
        members: &mut BTreeMap<u32, Member>,
        retired: &mut VecDeque<u64>,
        id: u32,
    ) {
        self.peers.remove(&id);
        if let Some(m) = members.remove(&id) {
            self.office.remove(id);
            // A delayed handshake must not reserve the departed identity.
            if retired.len() >= 64 {
                retired.pop_front();
            }
            retired.push_back(m.nonce);
            let note = format!("{} 离开了编队", m.name);
            for to in members.values() {
                send(socket, to.addr, to.key, Message::Gone(id));
            }
            broadcast_chat(socket, members, &note);
            self.notice(note);
        }
    }

    fn receive(
        &mut self,
        l: &mut Link,
        source: SocketAddr,
        packet: Packet,
        now: Instant,
    ) -> Option<&'static str> {
        let Packet { tag: token, msg } = packet;
        match &mut l.role {
            Role::Joining { addr, nonce, .. } if *addr == source && token == *nonce => match msg {
                Message::ArchiveFull => {
                    return Some("房主的远征名册已满，请使用已登记的航程或另开远征");
                }
                Message::Denied => return Some("无法加入，请检查房间码、版本或人数上限"),
                Message::Welcome { id, key, name } if id >= 2 => {
                    self.name = clean(&name, 16);
                    self.status = "已加入编队".into();
                    l.role = Role::Guest {
                        addr: source,
                        key,
                        id,
                        seen: now,
                        joined: now,
                        unconfirmed: None,
                        world: default(),
                    };
                    l.next = now;
                }
                _ => {}
            },
            Role::Guest {
                addr,
                key,
                id,
                seen,
                ..
            } if *addr == source && token == *key => match msg {
                Message::Pilot {
                    id: other,
                    name,
                    seq,
                    pose,
                } if other != *id && !l.departed.contains(&other) && pose.valid() => {
                    if other == 1 && self.peers.get(&1).is_none_or(|p| seq > p.seq) {
                        *seen = now;
                    }
                    self.pose(other, clean(&name, 16), pose, seq, now);
                }
                Message::Cabin {
                    id: other,
                    seq,
                    state,
                } if other != *id => {
                    l.channel.receive(self, other, seq, state, now);
                }
                Message::Radio(line) => self.notice(clean(&line, 128)),
                Message::Gone(other) if other > 1 => {
                    self.retire(&mut l.departed, other);
                }
                Message::Leave => return Some("房主已关闭编队"),
                _ => {}
            },
            Role::Host {
                members,
                next_id,
                retired,
            } => {
                if let Message::Hello {
                    version,
                    code,
                    name,
                    identity,
                } = msg
                {
                    let mut name = clean(&name, 16);
                    let existing = members.iter().find(|(_, m)| m.addr == source);
                    if version != VERSION
                        || name.is_empty()
                        || code != self.code
                        || retired.contains(&token)
                        || identity == 0
                        || identity == self.office.token()
                        || members
                            .values()
                            .any(|m| m.identity == identity && m.addr != source)
                        || (members.len() >= LIMIT - 1 && existing.is_none())
                        || existing.is_some_and(|(_, m)| m.nonce != token || m.identity != identity)
                    {
                        send(&l.socket, source, token, Message::Denied);
                        return None;
                    }
                    if !self.office.admits(identity) {
                        send(&l.socket, source, token, Message::ArchiveFull);
                        return None;
                    }
                    // Replayed greetings after a lost welcome are idempotent.
                    let id = if let Some((&id, _)) = existing {
                        id
                    } else {
                        let id = *next_id;
                        *next_id = next_id.checked_add(1)?;
                        let base = clean(&name, 10);
                        let mut suffix = id;
                        while self.name == name || members.values().any(|m| m.name == name) {
                            name = format!("{base}#{suffix}");
                            suffix += 1;
                        }
                        let note = format!("{name} 加入了编队");
                        broadcast_chat(&l.socket, members, &note);
                        self.notice(note);
                        members.insert(
                            id,
                            Member {
                                addr: source,
                                nonce: token,
                                key: tag(),
                                identity,
                                name,
                                seen: now,
                                last_chat: None,
                                reports: default(),
                                world: default(),
                            },
                        );
                        id
                    };
                    let m = &members[&id];
                    send(
                        &l.socket,
                        source,
                        token,
                        Message::Welcome {
                            id,
                            key: m.key,
                            name: m.name.clone(),
                        },
                    );
                    return None;
                }
                let (&id, m) = members
                    .iter_mut()
                    .find(|(_, m)| m.addr == source && m.key == token)?;
                match msg {
                    Message::State { seq, pose, receipt } if pose.valid() => {
                        if self.peers.get(&id).is_none_or(|p| seq > p.seq) {
                            m.seen = now;
                            m.world.receipt = receipt;
                            self.pose(id, m.name.clone(), pose, seq, now);
                        }
                        if let Some((p, body)) = m.reports.pair(seq, now, Some(pose), None) {
                            self.office
                                .ingest(id, m.identity, &m.name, &p, body.as_bytes());
                        }
                    }
                    Message::Request { seq, body } if (1..=MAX_REQUEST).contains(&body.len()) => {
                        if let Some((p, body)) = m.reports.pair(seq, now, None, Some(body)) {
                            self.office
                                .ingest(id, m.identity, &m.name, &p, body.as_bytes());
                        }
                    }
                    Message::Cabin {
                        id: from,
                        seq,
                        state,
                    } if from == id => {
                        l.channel.receive(self, id, seq, state, now);
                    }
                    Message::Say(text)
                        if m.last_chat
                            .is_none_or(|t| now.duration_since(t) > Duration::from_millis(300)) =>
                    {
                        let text = clean(&text, 100);
                        if !text.is_empty() {
                            m.last_chat = Some(now);
                            let line = format!("{}  ·  {text}", m.name);
                            broadcast_chat(&l.socket, members, &line);
                            self.notice(line);
                        }
                    }
                    Message::Leave => self.remove(&l.socket, members, retired, id),
                    _ => {}
                }
            }
            _ => {}
        }
        None
    }
}

pub(super) fn close(mut s: ResMut<Squad>) {
    s.leave();
    s.office = default();
}

// Input is released, seats are resolved and movement is integrated between
// receiving and sending. A render stall must not give an old command a fresh timestamp.
pub(super) fn transmit(mut s: ResMut<Squad>, f: Res<Flight>, pass: Res<Passport>) {
    s.publish_frame(&pass, &f, Instant::now());
}

pub(super) fn exchange(
    mut s: ResMut<Squad>,
    mut f: ResMut<Flight>,
    mut pass: ResMut<Passport>,
    time: Res<Time>,
) {
    s.office.prepare(&pass);
    let now = Instant::now();
    let online = s.online();
    if online {
        s.recent = (s.recent - time.delta_secs()).max(0.);
        s.drain(now);
    }
    coop::update_at(&mut s, &mut pass, &mut f, now);
    if !s.connected() || !can_accelerate(&pass.log, &f) {
        f.fast_vote = false;
    }
    if !s.online() && f.online {
        pass.log.sim.warp = 0;
    }
    s.sync_clock(&mut f, now);
    if f.crew.aboard() {
        // A passenger does not integrate the borrowed hull. A host who
        // boards a guest's ship must still remain the sole time authority.
        let log = &mut pass.log;
        let epoch = f
            .clock_sync
            .take()
            .unwrap_or(log.utc + time.delta_secs_f64());
        log.sim.state.retime(log.utc, epoch);
        log.utc = epoch;
    }
    if !s.online() {
        f.rendezvous = None;
        if online {
            f.notify(s.status.clone());
        }
    } else if let Some(id) = f.rendezvous.take() {
        if let Some(peer) = s.peers.get(&id) {
            if now.saturating_duration_since(peer.received) > Duration::from_secs(2) {
                f.notify("友舰位置已过期，请等待重新连接");
            } else {
                meet(&mut pass, &mut f, &s, peer);
            }
        } else {
            f.notify("友舰已离开");
        }
    }
    f.leader = s.formation_leader(&pass.log, &f, now);
}

fn meet(pass: &mut Passport, f: &mut Flight, squad: &Squad, peer: &Peer) {
    if f.bridge.linked() || f.crew.aboard() {
        f.notify("请先离开同舰席位或释放拖缆，再会合");
        return;
    }
    let log = &mut pass.log;
    if log.ground()
        || log.walker.is_some()
        || f.boarding.busy()
        || f.gate.is_some()
        || f.course.is_some()
    {
        f.notify("请回到驾驶座，在自由飞行时会合");
        return;
    }
    // A requested rendezvous never puts the visitor inside the host or
    // lands them automatically. Keep a clear view of the wing leader.
    let leader = peer.pose.ship;
    // Preserve free crew rendezvous, but a loaded freighter must actually
    // cross the distance. An empty rendezvous never replenishes the market.
    if squad.office.waiting() {
        f.notify("等远征名册与货舱同步后再会合");
        return;
    }
    if log.ship.body != leader.body && (missions::loaded(log) || squad.office.loaded()) {
        f.plot((leader.body, sites::near(leader).unwrap_or(0)));
        f.hidden = false;
        f.inspecting = false;
        f.notify("已标记友舰所在天体   ·   载货时请先跃迁，抵达后再会合");
        return;
    }
    let seat = match squad.link.as_ref().map(|l| &l.role) {
        Some(Role::Guest { id, .. }) => squad.peers.range(2..*id).count(),
        _ => LIMIT - 1,
    };
    // Give simultaneous arrivals different stations and skip seats occupied by
    // earlier arrivals. This also works when everyone starts on the same axis.
    let stations = [
        (90., 165.),
        (-90., 165.),
        (205., 265.),
        (-205., 265.),
        (65., 310.),
        (-65., 310.),
        (155., 425.),
        (-155., 425.),
    ];
    let yaw = f64::from(leader.yaw);
    let rotation = bevy::math::DQuat::from_rotation_y(yaw);
    let free = (0..stations.len()).find_map(|i| {
        let (side, aft) = stations[(seat + i) % stations.len()];
        let mut p = leader;
        p.advance(rotation * DVec3::new(side, 0., aft));
        p.yaw += side.atan2(aft) as f32;
        p.pitch = 0.;
        p.altitude = p.altitude.max(handling::floor(p, 0., None) + 90.);
        p.pitch = ((leader.altitude - p.altitude).atan2(side.hypot(aft)) as f32).max(-0.9);
        p.altitude = p.altitude.max(handling::floor(p, 0., None) + 90.);
        squad
            .peers
            .values()
            .all(|m| m.pose.ship.body != p.body || m.pose.ship.world().distance(p.world()) > 100.)
            .then_some(p)
    });
    let Some(p) = free else {
        f.notify("友舰周围没有安全间距");
        return;
    };
    if log.ship.body != p.body || log.ship.world().distance(p.world()) > 10_000. {
        f.arrival = Some(default());
    }
    f.reset();
    f.apron = None;
    // Meeting a crew changes the ship's position, not an independently
    // plotted expedition. A loaded cross-world request returns above.
    if !f.guidance {
        f.target = p.body;
    }
    log.visits |= 1 << p.body;
    log.ship = p;
    // This explicit LAN fast rendezvous inherits the leader's velocity.
    // It is separate from AFCS powered rendezvous.
    log.sim.reset_after_jump();
    dynamics::initialize(log, f);
    if !peer.pose.landed {
        let mut motion = peer.pose.motion();
        motion.retime(peer.pose.utc, log.utc);
        log.sim.state.v = motion.v;
        f.velocity = (p.frame().transpose()
            * (nav::body_to_inertial(p.body, log.utc).inverse()
                * log.sim.state.surface_velocity(log.utc)))
        .as_vec3();
    }
    f.notify(format!("已抵达 {} 附近   ·   手动飞行", peer.name));
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) fn host() -> Squad {
        let mut s = Squad {
            address: "127.0.0.1:0".into(),
            name: "晴空".into(),
            ..default()
        };
        s.host();
        assert!(s.is_host(), "{}", s.status);
        s
    }
    pub(super) fn client(s: &Squad) -> Squad {
        let port = s.link.as_ref().unwrap().socket.local_addr().unwrap().port();
        Squad {
            address: format!("127.0.0.1:{port}"),
            name: s.name.clone(),
            code: s.code.clone(),
            ..default()
        }
    }
    pub(super) fn pose() -> Pose {
        Pose::local(&Passport::preview("earth", false), &Flight::default())
    }
    // Independent nonblocking loopback sockets. Step the simulation clock
    // without sleeping or reserving a fixed port on the test machine.
    pub(super) fn ticks(
        host: &mut Squad,
        guests: &mut [Squad],
        local: Pose,
        remote: Pose,
        time: &mut Instant,
    ) {
        for _ in 0..8 {
            *time += STEP + Duration::from_millis(8);
            for g in &mut *guests {
                g.poll(remote, *time);
            }
            host.poll(local, *time);
        }
    }

    #[test]
    fn formation_locks_one_fresh_flying_captain_and_never_switches_on_loss() {
        let mut s = host();
        let mut f = Flight::default();
        let mut log = Journal::new(2);
        let now = Instant::now();
        let mut p = pose();
        p.ship = log.ship;
        p.utc = log.utc;
        p.velocity = DVec3::X * 7_500.;
        p.ship.altitude += 2_000.;
        s.pose(2, "lead".into(), p, 1, now);
        f.leader = s.formation_leader(&log, &f, now);
        assert_eq!(f.leader.unwrap().0, 2);
        p.ship.altitude -= 1_000.;
        s.pose(3, "crossing".into(), p, 1, now);
        assert_eq!(s.formation_leader(&log, &f, now).unwrap().0, 3);
        log.sim.following = Some(2);
        log.utc += 0.125;
        let (id, predicted) = s.formation_leader(&log, &f, now).unwrap();
        assert_eq!(id, 2);
        assert_eq!(predicted.r, f.leader.unwrap().1.r + p.velocity * 0.125);
        s.peers.get_mut(&2).unwrap().pose.landed = true;
        assert!(s.formation_leader(&log, &f, now).is_none());
        log.sim.following = None;
        assert!(
            s.formation_leader(&log, &f, now + Duration::from_secs(1))
                .is_none()
        );
        s.cabins.insert(
            3,
            (
                Cabin {
                    aboard: 2,
                    ..default()
                },
                now,
            ),
        );
        assert!(s.formation_leader(&log, &f, now).is_none());
        s.cabins.clear();
        s.peers.get_mut(&3).unwrap().pose.ship.altitude += 110_000.;
        assert!(s.formation_leader(&log, &f, now).is_none());
        s.peers.get_mut(&3).unwrap().pose.ship = Position::anchor(32);
        assert!(s.formation_leader(&log, &f, now).is_none());
    }

    #[test]
    fn port_clock_requires_unanimous_fresh_votes_over_udp() {
        let mut h = host();
        let mut g = client(&h);
        g.join();
        let mut t = Instant::now();
        let mut local = pose();
        let mut remote = pose();
        local.clock = 1;
        let mut captain = Flight {
            fast_vote: true,
            ..default()
        };
        let mut visitor = Flight {
            fast_vote: true,
            ..default()
        };
        ticks(&mut h, std::slice::from_mut(&mut g), local, remote, &mut t);
        h.sync_clock(&mut captain, t);
        assert!(!captain.room_fast);
        remote.clock = 1;
        ticks(&mut h, std::slice::from_mut(&mut g), local, remote, &mut t);
        h.sync_clock(&mut captain, t);
        assert!(captain.room_fast);
        g.sync_clock(&mut visitor, t);
        assert!(!visitor.room_fast);
        local.clock = 2;
        ticks(&mut h, std::slice::from_mut(&mut g), local, remote, &mut t);
        g.sync_clock(&mut visitor, t);
        assert!(visitor.room_fast);
        h.sync_clock(&mut captain, t + Duration::from_secs(1));
        assert!(!captain.room_fast);
        remote.clock = 0;
        ticks(&mut h, std::slice::from_mut(&mut g), local, remote, &mut t);
        h.sync_clock(&mut captain, t);
        assert!(!captain.room_fast);
    }

    #[test]
    fn room_epoch_and_soi_velocity_are_one_ordered_snapshot() {
        let mut h = host();
        let mut g = client(&h);
        g.join();
        let mut t = Instant::now();
        let mut captain = pose();
        captain.utc = 1_770_100_000.;
        captain.velocity = DVec3::new(134., -23., 7560.);
        let mut visitor = pose();
        visitor.utc = captain.utc + 20_000.;
        ticks(
            &mut h,
            std::slice::from_mut(&mut g),
            captain,
            visitor,
            &mut t,
        );
        let mut f = Flight::default();
        h.sync_clock(&mut f, t);
        assert!(f.online && f.clock_sync.is_none());
        g.sync_clock(&mut f, t);
        assert!(f.online && (f.clock_sync.unwrap() - captain.utc).abs() < 0.15);
        let old = g.peers[&1].seq;
        captain.ship = Position::anchor(15);
        captain.utc += 0.8;
        captain.velocity = DVec3::new(17.125, 26., -1210.);
        ticks(
            &mut h,
            std::slice::from_mut(&mut g),
            captain,
            visitor,
            &mut t,
        );
        g.pose(1, "late".into(), visitor, old, t);
        let frame = g.peers[&1].pose;
        assert_eq!(frame.utc, captain.utc);
        assert_eq!(frame.motion().body, 15);
        assert_eq!(frame.motion().v, captain.velocity);
        assert!((frame.motion().r.length() - captain.ship.world().length()).abs() < 1e-6);
        let mut invalid = captain;
        invalid.velocity.x = f64::INFINITY;
        assert!(!invalid.valid());
        invalid = captain;
        invalid.utc = f64::NAN;
        assert!(!invalid.valid());
        g.sync_clock(&mut f, t + Duration::from_secs(3));
        assert!(f.clock_sync.is_none());
        g.leave();
        g.sync_clock(&mut f, t);
        assert!(!f.online && f.clock_sync.is_none());
    }

    #[test]
    fn peer_sees_physical_feet_without_lifting_the_checkpoint() {
        let pass = Passport::preview("moon", true);
        let before = pass.log.eye();
        let mut f = Flight::default();
        f.boarding.jump_height = 2.25;
        let wire = Pose::local(&pass, &f);
        assert!(wire.valid());
        assert_eq!(wire.walker.unwrap().altitude, before.altitude + 2.25);
        assert_eq!(pass.log.eye().altitude, before.altitude);
        assert!(pass.log.valid());
    }

    #[test]
    fn relay_movement_eva_chat_disconnect_and_rejoin_over_udp() {
        let mut h = host();
        let mut g = [client(&h), client(&h)];
        for c in &mut g {
            c.join();
        }
        let mut t = Instant::now();
        let p = pose();
        ticks(&mut h, &mut g, p, p, &mut t);
        assert!(g.iter().all(|c| c.connected() && c.peers.len() == 2));
        assert_ne!(g[0].name, g[1].name);
        assert_ne!(g[1].name, h.name);
        let mut player = Passport::preview("earth", true);
        player.variant = 3;
        let eva = Pose::local(&player, &Flight::default());
        assert!(eva.valid() && eva.walker.is_some());
        let mut moved = p;
        moved.ship.advance(DVec3::new(300., 0., 80.));
        g[0].draft = "收到\n信号".into();
        g[0].send_chat();
        ticks(&mut h, &mut g, eva, moved, &mut t);
        for c in &g {
            assert!(c.chat.back().unwrap().ends_with("收到信号"));
            assert!(c.peers[&1].pose.walker.is_some());
            assert_eq!(c.peers[&1].pose.variant, 3);
            assert!(
                c.peers
                    .values()
                    .any(|peer| peer.pose.ship.world().distance(moved.ship.world()) < 0.001)
            );
        }
        let old_id = match g[0].link.as_ref().unwrap().role {
            Role::Guest { id, .. } => id,
            _ => unreachable!(),
        };
        g[0].leave();
        ticks(&mut h, &mut g, p, p, &mut t);
        assert_eq!(g[1].peers.len(), 1);
        assert_eq!(h.peers.len(), 1);
        assert!(g[0].peers.is_empty());
        g[0].join();
        ticks(&mut h, &mut g, p, p, &mut t);
        assert_eq!(g[1].peers.len(), 2);
        assert!(!h.peers.contains_key(&old_id));
        h.leave();
        ticks(&mut h, &mut g, p, p, &mut t);
        assert!(g.iter().all(|c| !c.online() && c.peers.is_empty()));
    }

    #[test]
    fn capacity_room_code_and_stale_connections_are_enforced() {
        let mut h = host();
        let mut t = Instant::now();
        let mut wrong = client(&h);
        wrong.code = if h.code == "111111" {
            "000000"
        } else {
            "111111"
        }
        .into();
        wrong.join();
        let p = pose();
        ticks(&mut h, std::slice::from_mut(&mut wrong), p, p, &mut t);
        assert!(h.peers.is_empty() && !wrong.online() && wrong.status.contains("房间码"));
        let mut g: Vec<_> = (0..LIMIT)
            .map(|_| {
                let mut c = client(&h);
                c.join();
                c
            })
            .collect();
        ticks(&mut h, &mut g, p, p, &mut t);
        assert_eq!(h.peers.len(), LIMIT - 1);
        assert_eq!(
            g.iter()
                .filter(|c| c.connected() && c.peers.len() == LIMIT - 1)
                .count(),
            LIMIT - 1
        );
        assert_eq!(g.iter().filter(|c| !c.online()).count(), 1);
        t += TIMEOUT + STEP;
        h.poll(p, t);
        assert!(h.peers.is_empty() && h.is_host());
        // A vanished host sends no graceful shutdown.
        h.link = None;
        for c in &mut g {
            c.poll(p, t);
            c.poll(p, t + TIMEOUT + STEP);
            assert!(!c.online());
        }
    }

    #[test]
    fn reject_invalid_snapshots_and_ignore_delayed_or_stale_frames() {
        let mut s = Squad::default();
        let now = Instant::now();
        let p = pose();
        s.pose(2, "A".into(), p, 2, now);
        let mut broken = p;
        broken.ship.body = usize::MAX;
        assert!(!broken.valid());
        s.pose(2, "B".into(), broken, 3, now);
        broken = p;
        broken.thrust = f32::NAN;
        assert!(!broken.valid());
        s.pose(2, "C".into(), p, 1, now);
        assert_eq!(s.peers[&2].name, "A");
        assert_eq!(s.peers[&2].seq, 2);
    }

    #[test]
    fn expedition_prioritizes_a_pending_order() {
        let mut h = host();
        let mut g = client(&h);
        let p = pose();
        let mut t = Instant::now();
        g.join();
        h.office.beacon(2);
        g.office.beacon(2);
        ticks(&mut h, std::slice::from_mut(&mut g), p, p, &mut t);
        t += REPORT;
        g.poll(p, t);
        h.poll(p, t);
        g.office.set_role(2);
        t += 2 * STEP;
        g.poll(p, t);
        h.poll(p, t);
        assert_eq!(h.office.crew_roles(), [0, 2]);
    }
    #[test]
    fn expedition_pairs_reversed_reports_exactly_once() {
        let mut q = ReportQueue::default();
        let mut t = Instant::now();
        let p = pose();
        for seq in [2, 4, 6] {
            assert!(q.pair(seq, t, None, Some(seq.to_string())).is_none());
            assert_eq!(q.pair(seq, t, Some(p), None).unwrap().1, seq.to_string());
            t += REPORT;
            assert!(q.pair(seq, t, None, Some("duplicate".into())).is_none());
            assert!(q.pair(seq, t, Some(p), None).is_none());
        }
        for seq in [7, 8] {
            q.pair(seq, t, Some(p), None);
        }
        assert_eq!(
            q.pair(7, t, None, Some("delayed".into())).unwrap().1,
            "delayed"
        );
        assert!(
            q.pair(8, t + 2 * REPORT, None, Some("expired".into()))
                .is_none()
        );
        for seq in 10..100 {
            q.pair(seq, t + 2 * REPORT, Some(p), None);
        }
        assert_eq!(q.frames.len(), 8);
    }

    #[test]
    fn expedition_survives_lost_requests_and_replies_and_rejoins_by_identity() {
        let mut h = host();
        let mut g = [client(&h), client(&h)];
        let mut t = Instant::now();
        let p = pose();
        h.office.beacon(2);
        for c in &mut g {
            c.join();
            assert_eq!(c.peer_id(), None);
            c.office.beacon(2);
        }
        ticks(&mut h, &mut g, p, p, &mut t);
        let me = g[0].office.me();
        let other = g[1].office.me();
        assert!(me > 1 && other > 1 && me != other);
        let old = g[0].peer_id().unwrap();
        g[0].office.set_role(1);
        g[1].office.set_role(2);

        // Discard one outbound report, then the first reply after it retries.
        let drain = |s: &Squad, want_world: bool| {
            let mut bytes = [0; MAX_PACKET + 1];
            let mut found = false;
            while let Ok((n, _)) = s.link.as_ref().unwrap().socket.recv_from(&mut bytes) {
                assert!(n <= MAX_PACKET);
                found |= if want_world {
                    bytes[..n].starts_with(sync::PREFIX)
                } else {
                    matches!(
                        serde_json::from_slice::<Packet>(&bytes[..n]),
                        Ok(Packet {
                            msg: Message::Request { .. },
                            ..
                        })
                    )
                };
            }
            assert!(found);
        };
        t += REPORT;
        g[0].poll(p, t);
        drain(&h, false);
        g[1].poll(p, t);
        h.poll(p, t);
        assert_eq!(h.office.crew_roles()[me as usize - 1], 0);
        t += REPORT;
        for c in &mut g {
            c.poll(p, t);
        }
        h.poll(p, t);
        drain(&g[0], true);
        assert_eq!(g[0].office.my_role(), Some(0));
        ticks(&mut h, &mut g, p, p, &mut t);
        let roles = h.office.crew_roles();
        assert_eq!(roles[me as usize - 1], 1);
        assert_eq!(roles[other as usize - 1], 2);
        assert!(g.iter().all(|c| c.office.crew_roles() == roles));

        let identity = g[0].office.token();
        g[0].leave();
        assert_eq!(g[0].office.crew_roles(), [0]);
        ticks(&mut h, &mut g, p, p, &mut t);
        g[0].name = "返航".into();
        g[0].join();
        g[0].office.beacon(2);
        ticks(&mut h, &mut g, p, p, &mut t);
        assert_ne!(g[0].peer_id(), Some(old));
        assert_eq!(g[0].office.token(), identity);
        assert_eq!(g[0].office.me(), me);
        assert_eq!(g[0].office.my_role(), Some(1));
        assert_eq!(h.office.crew_roles(), roles);
        h.leave();
        ticks(&mut h, &mut g, p, p, &mut t);
        assert!(
            g.iter()
                .all(|c| !c.online() && c.office.crew_roles() == [0])
        );
    }

    #[test]
    fn active_identity_is_bound_and_old_connection_cannot_reopen_a_seat() {
        let mut h = host();
        let mut g = client(&h);
        let host_addr = g.address.parse().unwrap();
        let mut t = Instant::now();
        let p = pose();
        g.join();
        let nonce = match g.link.as_ref().unwrap().role {
            Role::Joining { nonce, .. } => nonce,
            _ => unreachable!(),
        };
        ticks(&mut h, std::slice::from_mut(&mut g), p, p, &mut t);
        let code = h.code.clone();
        let hello = |identity| Message::Hello {
            version: VERSION,
            code: code.clone(),
            name: "备用机".into(),
            identity,
        };
        let impostor = open(0).unwrap();
        let secret = g.office.token();
        let old = g.link.as_ref().unwrap();
        let key = match old.role {
            Role::Guest { key, .. } => key,
            _ => unreachable!(),
        };
        send(&impostor, host_addr, tag(), hello(secret));
        send(&old.socket, host_addr, nonce, hello(secret ^ 1));
        h.poll(p, t);
        let Role::Host { members, .. } = &h.link.as_ref().unwrap().role else {
            unreachable!()
        };
        assert_eq!(members.len(), 1);
        assert_eq!(members[&g.peer_id().unwrap()].identity, secret);
        g.leave();
        h.poll(p, t);
        send(&impostor, host_addr, nonce, hello(secret));
        h.poll(p, t);
        g.join();
        ticks(&mut h, std::slice::from_mut(&mut g), p, p, &mut t);
        assert!(g.connected());
        let id = g.peer_id().unwrap();
        send(
            &g.link.as_ref().unwrap().socket,
            host_addr,
            key,
            Message::Leave,
        );
        h.poll(p, t);
        assert!(h.peers.contains_key(&id));
    }

    #[test]
    fn loaded_meet_refuses_to_move_a_parked_or_towed_ship() {
        let mut s = Squad::default();
        let wing = Passport::preview("mars", false);
        s.pose(
            1,
            "A".into(),
            Pose::local(&wing, &Flight::default()),
            1,
            Instant::now(),
        );
        for tow in [true, false] {
            let mut pass = Passport::preview("earth", false);
            let mut f = Flight::default();
            let target = f.target;
            f.bridge.tow = tow;
            f.bridge.suspended = !tow;
            let before = serde_json::to_vec(&pass.log).unwrap();
            meet(&mut pass, &mut f, &s, &s.peers[&1]);
            assert_eq!(target, f.target);
            assert_eq!(before, serde_json::to_vec(&pass.log).unwrap());
        }
    }
    #[test]
    fn loaded_meet_plots_only_and_empty_meet_never_advances_the_market() {
        let mut s = Squad::default();
        let wing = Passport::preview("mars", false);
        s.pose(
            1,
            "A".into(),
            Pose::local(&wing, &Flight::default()),
            1,
            Instant::now(),
        );
        for loaded in [true, false] {
            let mut pass = Passport::preview("earth", false);
            let mut f = Flight::default();
            if loaded {
                let cmd = missions::sheet(&pass.log, &f, missions::Page::Market, 0)
                    .unwrap()
                    .actions[0]
                    .command;
                assert!(missions::execute(&mut pass, &mut f, cmd));
            }
            assert_eq!(missions::loaded(&pass.log), loaded);
            let before = serde_json::to_vec(&pass.log.ops).unwrap();
            meet(&mut pass, &mut f, &s, &s.peers[&1]);
            assert_eq!(f.target, wing.log.ship.body);
            assert_eq!(
                pass.log.ship.body,
                if loaded { 2 } else { wing.log.ship.body }
            );
            assert_eq!(before, serde_json::to_vec(&pass.log.ops).unwrap());
        }
    }

    #[test]
    fn meeting_a_friend_keeps_the_remote_site_through_a_save_and_resume() {
        let mut squad = Squad::default();
        let wing = Passport::preview("earth", false);
        squad.pose(
            1,
            "A".into(),
            Pose::local(&wing, &Flight::default()),
            1,
            Instant::now(),
        );
        for start in ["earth", "moon"] {
            let mut pass = Passport::preview(start, false);
            let mut f = Flight::default();
            let site = (4, 1);
            f.plot(site);
            meet(&mut pass, &mut f, &squad, &squad.peers[&1]);
            assert_eq!(pass.log.ship.body, 2);
            assert!(pass.log.ship.world().distance(wing.log.ship.world()) > 100.);
            assert_eq!(f.plotted(), Some(site));
            assert!(f.save(&mut pass, true));
            let log: Journal =
                serde_json::from_slice(&serde_json::to_vec(&pass.log).unwrap()).unwrap();
            assert!(log.valid());
            let mut resumed = Flight::default();
            resumed.restore_chart(&log);
            assert_eq!(resumed.plotted(), Some(site));
        }
    }

    #[test]
    fn rendezvous_is_optional_spaced_and_does_not_copy_progress() {
        let mut s = Squad::default();
        let mut wing = Passport::preview("earth", true);
        wing.log.kilometres = 2000.;
        let target = Pose::local(&wing, &Flight::default());
        s.pose(1, "A".into(), target, 1, Instant::now());
        for id in 2..=LIMIT as u32 {
            let mut pass = Passport::preview("mars", false);
            let km = pass.log.kilometres;
            let mut f = Flight::default();
            meet(&mut pass, &mut f, &s, &s.peers[&1]);
            assert!(pass.log.valid() && f.arrival.is_some());
            assert_eq!(pass.log.kilometres, km);
            let ship = pass.log.ship;
            assert_eq!(ship.body, 2);
            assert!(ship.altitude >= handling::floor(ship, 0., None) + 89.);
            assert!(
                s.peers
                    .values()
                    .all(|other| other.pose.ship.world().distance(ship.world()) > 100.)
            );
            s.pose(
                id,
                id.to_string(),
                Pose::local(&pass, &f),
                1,
                Instant::now(),
            );
        }
        let was = wing.log.ship.world();
        meet(&mut wing, &mut Flight::default(), &s, &s.peers[&1]);
        assert_eq!(wing.log.ship.world(), was);
    }
}

#[cfg(test)]
mod expedition_tests;

#[cfg(test)]
mod passengers;
