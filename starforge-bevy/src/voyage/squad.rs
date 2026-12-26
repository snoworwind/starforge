//! Small, opt-in Sol expeditions on a trusted LAN. Each pilot owns their
//! vehicle. Only a host can assign callsigns, roster IDs or relay snapshots.
//! No inventory, local save path or editable world data crosses this socket.
use super::*;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, VecDeque},
    hash::{BuildHasher, RandomState},
    io,
    net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket},
    time::{Duration, Instant},
};

const PORT: u16 = 17890;
const VERSION: u8 = 1;
const LIMIT: usize = 8;
const MAX_PACKET: usize = 1200;
const STEP: Duration = Duration::from_millis(66);
const TIMEOUT: Duration = Duration::from_secs(15);
const RETRY: Duration = Duration::from_millis(650);

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub(super) struct Pose {
    pub ship: Position,
    pub walker: Option<Position>,
    pub landed: bool,
    pub variant: usize,
    pub paint: [u8; 3],
    pub trim: [u8; 3],
    pub bank: f32,
    pub thrust: f32,
}

impl Pose {
    fn local(pass: &Passport, f: &Flight) -> Self {
        let log = &pass.log;
        let rgb = |c: Color| {
            let col = c.to_srgba();
            [col.red, col.green, col.blue].map(|v| (v * 255.).round() as u8)
        };
        Self {
            ship: log.ship,
            walker: log
                .walker
                .filter(|_| log.ground() && !boarding::inside(log) && !f.boarding.busy()),
            landed: log.ground(),
            variant: pass.variant,
            paint: rgb(pass.paint),
            trim: rgb(pass.trim),
            bank: f.bank,
            thrust: f.engine_power(log),
        }
    }
    fn valid(&self) -> bool {
        let ship = self.ship;
        ship.valid()
            && self.variant < crate::data::SHIP_MODEL_NAMES.len()
            && self.bank.abs() <= 1.6
            && (0.0..=2.).contains(&self.thrust)
            && (!self.landed || ship.body < 5)
            && (ship.body < 5 || ship.altitude >= ship.radius() * 0.08)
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
    },
    Welcome {
        id: u32,
        key: u64,
        name: String,
    },
    Denied,
    State {
        seq: u64,
        pose: Pose,
    },
    Pilot {
        id: u32,
        name: String,
        seq: u64,
        pose: Pose,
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

struct Member {
    addr: SocketAddr,
    nonce: u64,
    key: u64,
    name: String,
    seen: Instant,
    last_chat: Option<Instant>,
}

enum Role {
    Host {
        members: BTreeMap<u32, Member>,
        next_id: u32,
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
    },
}

struct Link {
    socket: UdpSocket,
    role: Role,
    next: Instant,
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
    pub chat: VecDeque<String>,
    pub draft: String,
    pub recent: f32,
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
            chat: default(),
            draft: default(),
            recent: 0.,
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

    fn notice(&mut self, text: String) {
        if self.chat.len() >= 64 {
            self.chat.pop_front();
        }
        self.recent = 6.;
        self.chat.push_back(text);
    }
    fn start(&mut self, host: bool) -> Result<(), String> {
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
        let socket = open(if host { addr.port() } else { 0 })
            .map_err(|e| format!("无法打开 UDP 端口 · {e}"))?;
        let now = Instant::now();
        let role = if host {
            self.code = format!("{:06}", tag() % 1_000_000);
            self.address = format!(
                "{}:{}",
                local_ip().unwrap_or(Ipv4Addr::UNSPECIFIED),
                socket.local_addr().map_err(|e| e.to_string())?.port()
            );
            self.status = "房间已创建".into();
            Role::Host {
                members: default(),
                next_id: 2,
            }
        } else {
            self.status = "正在连接房主…".into();
            Role::Joining {
                addr: addr.into(),
                nonce: tag(),
                since: now,
            }
        };
        self.chat.clear();
        self.peers.clear();
        self.draft.clear();
        self.recent = 0.;
        self.link = Some(Link {
            socket,
            role,
            next: now,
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
        self.peers.clear();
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

    fn poll(&mut self, pose: Pose, now: Instant) {
        let Some(mut l) = self.link.take() else {
            return;
        };
        let mut bytes = [0; MAX_PACKET + 1];
        // Bound work even if the network delivers an entire burst in one tick.
        for _ in 0..96 {
            let (size, source) = match l.socket.recv_from(&mut bytes) {
                Ok(packet) => packet,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(_) => break,
            };
            if size > MAX_PACKET {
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
        match &mut l.role {
            Role::Joining { since, .. } if now.duration_since(*since) > TIMEOUT => {
                self.status = "连接超时，请检查地址和 UDP 防火墙".into();
                return;
            }
            Role::Guest { seen, .. } if now.duration_since(*seen) > TIMEOUT => {
                self.leave();
                self.status = "与房主失去连接".into();
                return;
            }
            Role::Host { members, .. } => {
                let expired = members
                    .iter()
                    .filter_map(|(&id, m)| (now.duration_since(m.seen) > TIMEOUT).then_some(id))
                    .collect::<Vec<_>>();
                for id in expired {
                    self.remove(&l.socket, members, id);
                }
            }
            _ => self
                .peers
                .retain(|_, p| now.duration_since(p.received) < TIMEOUT),
        }
        if now >= l.next {
            l.seq += 1;
            l.next = now + STEP;
            match &l.role {
                Role::Joining { addr, nonce, .. } => {
                    send(
                        &l.socket,
                        *addr,
                        *nonce,
                        Message::Hello {
                            version: VERSION,
                            code: self.code.clone(),
                            name: self.name.clone(),
                        },
                    );
                    l.next = now + RETRY;
                }
                Role::Guest { addr, key, .. } => {
                    send(&l.socket, *addr, *key, Message::State { seq: l.seq, pose })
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
                    }
                }
            }
        }
        self.link = Some(l);
    }

    fn remove(&mut self, socket: &UdpSocket, members: &mut BTreeMap<u32, Member>, id: u32) {
        self.peers.remove(&id);
        if let Some(m) = members.remove(&id) {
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
                Message::Denied => return Some("无法加入，请检查房间码、版本或人数上限"),
                Message::Welcome { id, key, name } if id >= 2 => {
                    self.name = clean(&name, 16);
                    self.status = "已加入编队".into();
                    l.role = Role::Guest {
                        addr: source,
                        key,
                        id,
                        seen: now,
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
            } if *addr == source && token == *key => match msg {
                Message::Pilot {
                    id: other,
                    name,
                    seq,
                    pose,
                } if other != *id && !l.departed.contains(&other) && pose.valid() => {
                    self.pose(other, clean(&name, 16), pose, seq, now);
                    *seen = now;
                }
                Message::Radio(line) => self.notice(clean(&line, 128)),
                Message::Gone(other) if other > 1 => {
                    if l.departed.len() >= 64 {
                        l.departed.pop_front();
                    }
                    l.departed.push_back(other);
                    self.peers.remove(&other);
                }
                Message::Leave => return Some("房主已关闭编队"),
                _ => {}
            },
            Role::Host { members, next_id } => {
                if let Message::Hello {
                    version,
                    code,
                    name,
                } = msg
                {
                    let mut name = clean(&name, 16);
                    let existing = members.iter().find(|(_, m)| m.addr == source);
                    if version != VERSION
                        || name.is_empty()
                        || code != self.code
                        || (members.len() >= LIMIT - 1 && existing.is_none())
                        || existing.is_some_and(|(_, m)| m.nonce != token)
                    {
                        send(&l.socket, source, token, Message::Denied);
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
                                name,
                                seen: now,
                                last_chat: None,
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
                    Message::State { seq, pose }
                        if pose.valid() && self.peers.get(&id).is_none_or(|p| seq > p.seq) =>
                    {
                        m.seen = now;
                        self.pose(id, m.name.clone(), pose, seq, now);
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
                    Message::Leave => self.remove(&l.socket, members, id),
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
}

pub(super) fn exchange(
    mut s: ResMut<Squad>,
    mut f: ResMut<Flight>,
    mut pass: ResMut<Passport>,
    time: Res<Time>,
) {
    if !s.online() {
        f.rendezvous = None;
        return;
    }
    s.recent = (s.recent - time.delta_secs()).max(0.);
    s.poll(Pose::local(&pass, &f), Instant::now());
    if !s.online() {
        f.rendezvous = None;
        f.notify(s.status.clone());
    } else if let Some(id) = f.rendezvous.take() {
        if let Some(peer) = s.peers.get(&id) {
            if peer.received.elapsed() > Duration::from_secs(2) {
                f.notify("友舰位置已过期，请等待重新连接");
            } else {
                meet(&mut pass, &mut f, &s, peer);
            }
        } else {
            f.notify("友舰已离开");
        }
    }
}

fn meet(pass: &mut Passport, f: &mut Flight, squad: &Squad, peer: &Peer) {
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
    if leader.altitude > leader.radius() * 12. {
        f.notify("友舰正在转移，请在抵达后会合");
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
    f.target = p.body;
    log.visits |= 1 << p.body;
    log.ship = p;
    f.notify(format!("已抵达 {} 附近   ·   手动飞行", peer.name));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host() -> Squad {
        let mut s = Squad {
            address: "127.0.0.1:0".into(),
            name: "晴空".into(),
            ..default()
        };
        s.host();
        assert!(s.is_host(), "{}", s.status);
        s
    }
    fn client(s: &Squad) -> Squad {
        let port = s.link.as_ref().unwrap().socket.local_addr().unwrap().port();
        Squad {
            address: format!("127.0.0.1:{port}"),
            name: s.name.clone(),
            code: s.code.clone(),
            ..default()
        }
    }
    fn pose() -> Pose {
        Pose::local(&Passport::preview("earth", false), &Flight::default())
    }
    // Independent nonblocking loopback sockets. Step the simulation clock
    // without sleeping or reserving a fixed port on the test machine.
    fn ticks(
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
