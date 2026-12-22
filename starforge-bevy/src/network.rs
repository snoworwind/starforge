//! STARFORGE native multiplayer.
//!
//! This is intentionally a Bevy-only protocol. A lightweight authoritative UDP host
//! relays validated player snapshots, chat and voxel edits. It does not implement or
//! depend on the archived browser/Node.js protocol.

use crate::factory::Machine;
use crate::player::Player;
use crate::space::{FlightMode, ShipState, SpaceGame};
use crate::ui::{Panel, UiState};
use crate::world::World;
use bevy::prelude::*;
use bevy_egui::{EguiContexts, egui};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::io::ErrorKind;
use std::net::{SocketAddr, ToSocketAddrs, UdpSocket};
use std::sync::Mutex;
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};

const DEFAULT_ADDR: &str = "127.0.0.1:17889";
// Peers generate untouched chunks locally. A different canopy generator
// changes harvestable voxels even if seed and biome are identical.
const PROTOCOL_VERSION: u16 = 7;
const MAX_PACKET: usize = 60_000;
const MAX_PLAYERS: usize = 32;
const MAX_BLOCK_LOG: usize = 100_000;
const MAX_PENDING_BLOCKS: usize = MAX_BLOCK_LOG;
const MAX_BLOCKS_PER_SECOND: usize = 1_000;
const WORLD_DELTA_PAGE_SIZE: usize = 8;
const WORLD_DELTA_WINDOW: usize = 32;
const MAX_UNACKED_LIVE_BLOCKS: usize = 4_096;
const BLOCK_RETRY_INTERVAL: Duration = Duration::from_millis(300);
const WORLD_DELTA_RETRY_INTERVAL: Duration = Duration::from_millis(500);
const CLIENT_TIMEOUT: Duration = Duration::from_secs(12);

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct NetPlayer {
    pub id: u64,
    pub name: String,
    pub pos: [f64; 3],
    pub yaw: f32,
    /// 0 ground, 1 atmosphere, 2 space/warp, 3 station.
    pub mode: u8,
    pub galaxy: u32,
    pub planet: usize,
    pub seq: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BlockUpdate {
    /// Monotonic server-assigned revision. Client submissions use zero.
    #[serde(default)]
    pub seq: u64,
    pub galaxy: u32,
    pub planet: usize,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub id: u8,
    pub dir: u8,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum ClientPacket {
    Hello {
        version: u16,
        name: String,
        world_id: u64,
        #[serde(default)]
        host_token: Option<u64>,
    },
    State {
        player: NetPlayer,
    },
    Chat {
        text: String,
    },
    Block {
        update: BlockUpdate,
    },
    BlockAck {
        seq: u64,
    },
    WorldDeltaAck {
        transfer_id: u64,
        page: usize,
    },
    Ping,
    Disconnect,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum ServerPacket {
    Welcome {
        id: u64,
        host_name: String,
    },
    Reject {
        reason: String,
    },
    Snapshot {
        seq: u64,
        players: Vec<NetPlayer>,
    },
    Chat {
        name: String,
        text: String,
    },
    Notice {
        text: String,
    },
    Block {
        update: BlockUpdate,
    },
    WorldDelta {
        transfer_id: u64,
        page: usize,
        page_count: usize,
        blocks: Vec<BlockUpdate>,
    },
    Pong,
}

#[derive(Clone, Debug)]
enum ClientCommand {
    Packet(ClientPacket),
    Stop,
}

#[derive(Clone, Debug)]
enum ClientEvent {
    Packet(ServerPacket),
    Error(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConnectionRole {
    Offline,
    Host,
    Client,
}

impl ConnectionRole {
    fn label(self) -> &'static str {
        match self {
            Self::Offline => "离线",
            Self::Host => "主机",
            Self::Client => "成员",
        }
    }
}

#[derive(Component)]
pub struct RemoteAvatar {
    id: u64,
    target: Vec3,
    yaw: f32,
    mode: u8,
    galaxy: u32,
    planet: usize,
}

#[derive(Message, Clone, Copy, Debug)]
pub struct BlockChanged {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub id: u8,
    pub dir: u8,
}

#[derive(Resource)]
pub struct NetworkState {
    pub address: String,
    pub invite_code: String,
    pub name: String,
    pub status: String,
    pub role: ConnectionRole,
    pub connected: bool,
    pub my_id: u64,
    pub players: Vec<NetPlayer>,
    pub chat_input: String,
    pub chat: Vec<String>,
    command: Option<Sender<ClientCommand>>,
    events: Option<Mutex<Receiver<ClientEvent>>>,
    server_stop: Option<Sender<()>>,
    remote_entities: HashMap<u64, Entity>,
    pending_blocks: HashMap<(u32, usize), Vec<BlockUpdate>>,
    pending_block_count: usize,
    block_versions: HashMap<(u32, usize, i32, i32, i32), u64>,
    snapshot_seq: u64,
    send_acc: f32,
    seq: u32,
}

impl Default for NetworkState {
    fn default() -> Self {
        Self {
            address: DEFAULT_ADDR.to_string(),
            invite_code: String::new(),
            name: "探险家".to_string(),
            status: "未连接".to_string(),
            role: ConnectionRole::Offline,
            connected: false,
            my_id: 0,
            players: Vec::new(),
            chat_input: String::new(),
            chat: Vec::new(),
            command: None,
            events: None,
            server_stop: None,
            remote_entities: HashMap::new(),
            pending_blocks: HashMap::new(),
            pending_block_count: 0,
            block_versions: HashMap::new(),
            snapshot_seq: 0,
            send_acc: 0.0,
            seq: 0,
        }
    }
}

impl NetworkState {
    fn send(&self, packet: ClientPacket) {
        if let Some(tx) = &self.command {
            let _ = tx.send(ClientCommand::Packet(packet));
        }
    }

    fn stop_transport(&mut self) {
        if let Some(tx) = self.command.take() {
            let _ = tx.send(ClientCommand::Packet(ClientPacket::Disconnect));
            let _ = tx.send(ClientCommand::Stop);
        }
        if let Some(stop) = self.server_stop.take() {
            let _ = stop.send(());
        }
        self.events = None;
        self.connected = false;
        self.my_id = 0;
        self.role = ConnectionRole::Offline;
        self.players.clear();
        self.pending_blocks.clear();
        self.pending_block_count = 0;
        self.block_versions.clear();
        self.snapshot_seq = 0;
        self.invite_code.clear();
        self.status = "未连接".to_string();
    }

    /// Reset transport and remote-avatar bookkeeping while keeping the
    /// resource alive across menu -> game transitions.
    pub fn reset(&mut self) {
        self.stop_transport();
        self.remote_entities.clear();
    }
}

struct ServerClient {
    id: u64,
    name: String,
    last_seen: Instant,
    state: Option<NetPlayer>,
    is_operator: bool,
    mute: Option<horizon_server_files::chat_guard::Mute>,
    last_chat_at: Option<Instant>,
    block_window: Instant,
    block_count: usize,
    unacked_blocks: HashMap<u64, PendingLiveBlock>,
    live_retry_cursor: u64,
    world_delta: Option<WorldDeltaTransfer>,
}

struct PendingLiveBlock {
    update: BlockUpdate,
    sent_at: Instant,
}

struct WorldDeltaTransfer {
    id: u64,
    updates: Vec<BlockUpdate>,
    sent_at: Vec<Option<Instant>>,
    acknowledged: Vec<bool>,
    next_page: usize,
    in_flight_pages: Vec<usize>,
    retry_cursor: usize,
}

fn clean_name(name: &str) -> String {
    let cleaned: String = name.chars().filter(|c| !c.is_control()).take(24).collect();
    let cleaned = cleaned.trim();
    if cleaned.is_empty() {
        "探险家".to_string()
    } else {
        cleaned.to_string()
    }
}

fn clean_chat(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .take(256)
        .collect::<String>()
        .trim()
        .to_string()
}

fn resolve_addr(address: &str) -> Result<SocketAddr, String> {
    address
        .to_socket_addrs()
        .map_err(|e| format!("地址无效：{e}"))?
        .next()
        .ok_or_else(|| "地址无效".to_string())
}

const LZ4_MAGIC: &[u8; 4] = b"SFLZ";

fn encode<T: Serialize>(packet: &T) -> Option<Vec<u8>> {
    let raw = serde_json::to_vec(packet).ok()?;
    // Transparently LZ4-compress large packets (e.g. WorldDelta) while staying
    // 100% backwards-compatible with raw JSON packets.
    if raw.len() > 512 {
        let compressed = lz4_flex::compress_prepend_size(&raw);
        if compressed.len() + 4 < raw.len() && compressed.len() + 4 <= MAX_PACKET {
            let mut framed = Vec::with_capacity(4 + compressed.len());
            framed.extend_from_slice(LZ4_MAGIC);
            framed.extend_from_slice(&compressed);
            return Some(framed);
        }
    }
    (raw.len() <= MAX_PACKET).then_some(raw)
}

const MAX_DECOMPRESSED_PACKET: usize = 256 * 1024;

fn decode<T: for<'de> Deserialize<'de>>(bytes: &[u8]) -> Option<T> {
    if bytes.len() >= 8 && &bytes[..4] == LZ4_MAGIC {
        let len_bytes: [u8; 4] = bytes[4..8].try_into().ok()?;
        let uncompressed_len = u32::from_le_bytes(len_bytes) as usize;
        if uncompressed_len > MAX_DECOMPRESSED_PACKET {
            return None;
        }
        let decompressed = lz4_flex::decompress(&bytes[8..], uncompressed_len).ok()?;
        serde_json::from_slice(&decompressed).ok()
    } else {
        serde_json::from_slice(bytes).ok()
    }
}

fn send_to(socket: &UdpSocket, addr: SocketAddr, packet: &ServerPacket) {
    if let Some(bytes) = encode(packet) {
        let _ = socket.send_to(&bytes, addr);
    }
}

fn broadcast(
    socket: &UdpSocket,
    clients: &HashMap<SocketAddr, ServerClient>,
    packet: &ServerPacket,
) {
    let Some(bytes) = encode(packet) else { return };
    for addr in clients.keys() {
        let _ = socket.send_to(&bytes, addr);
    }
}

fn unique_name(clients: &HashMap<SocketAddr, ServerClient>, requested: &str) -> String {
    let base = clean_name(requested);
    let used: HashSet<&str> = clients.values().map(|c| c.name.as_str()).collect();
    if !used.contains(base.as_str()) {
        return base;
    }
    for suffix in 2..=99 {
        let candidate = format!("{base} #{suffix}");
        if !used.contains(candidate.as_str()) {
            return candidate;
        }
    }
    format!("{base} #{}", clients.len() + 1)
}

fn valid_player(player: &NetPlayer) -> bool {
    player.mode <= 3
        && (player.mode >= 2
            || crate::cube::canonical(bevy::math::DVec2::new(player.pos[0], player.pos[2])))
        && player.planet < 1024
        && player.yaw.is_finite()
        && player
            .pos
            .iter()
            .all(|v| v.is_finite() && v.abs() <= 1_000_000.0)
}

fn wire_edit(changed: &BlockChanged, galaxy: u32, planet: usize) -> BlockUpdate {
    let (x, z, t) = crate::cube::cell(changed.x, changed.z);
    BlockUpdate {
        seq: 0,
        galaxy,
        planet,
        x,
        y: changed.y,
        z,
        id: changed.id,
        dir: changed.dir.wrapping_add(t as u8) % 4,
    }
}
fn valid_block(update: &BlockUpdate) -> bool {
    update.planet < 1024
        && crate::cube::canonical(bevy::math::DVec2::new(update.x as f64, update.z as f64))
        && update.x.unsigned_abs() <= 1_000_000
        && update.z.unsigned_abs() <= 1_000_000
        && (0..crate::data::WORLD_H).contains(&update.y)
        && crate::data::BLOCKS
            .iter()
            .any(|block| block.id == update.id)
        && update.dir <= 3
}

fn start_server(
    address: SocketAddr,
    host_name: String,
    expected_world_id: u64,
    host_op_token: u64,
    max_players: usize,
    motd: String,
    chat_rate_limit_ms: u64,
) -> Result<Sender<()>, String> {
    let socket = UdpSocket::bind(address).map_err(|e| format!("无法监听 {address}：{e}"))?;
    socket
        .set_nonblocking(true)
        .map_err(|e| format!("无法启动服务器：{e}"))?;
    let (stop_tx, stop_rx) = mpsc::channel::<()>();
    thread::Builder::new()
        .name("starforge-net-host".to_string())
        .spawn(move || {
            let mut clients: HashMap<SocketAddr, ServerClient> = HashMap::new();
            let mut muted_ips: HashMap<(std::net::IpAddr, String), horizon_server_files::chat_guard::Mute> = HashMap::new();
            let mut muted_names: HashMap<String, horizon_server_files::chat_guard::Mute> = HashMap::new();
            let mut ip_limiter = starforge_net_limits::Limiter::new(starforge_net_limits::Rates::default(), true);
            let world_id: u64 = expected_world_id;
            let mut block_log: HashMap<(u32, usize, i32, i32, i32), BlockUpdate> = HashMap::new();
            let mut next_id = 1u64;
            let mut block_seq = 0u64;
            let mut snapshot_seq = 0u64;
            let mut next_transfer_id = 1u64;
            let mut last_snapshot = Instant::now();
            let mut last_live_retry = Instant::now();
            let mut buf = [0u8; MAX_PACKET];
            loop {
                if stop_rx.try_recv().is_ok() {
                    break;
                }
                loop {
                    let (len, addr) = match socket.recv_from(&mut buf) {
                        Ok(value) => value,
                        Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                        Err(_) => break,
                    };
                    if !clients.contains_key(&addr) && !ip_limiter.allow_join(addr.ip(), Instant::now()) {
                        continue;
                    }
                    let Some(packet) = decode::<ClientPacket>(&buf[..len]) else {
                        continue;
                    };
                    match packet {
                        ClientPacket::Hello {
                            version,
                            name,
                            world_id: requested_world,
                            host_token,
                        } => {
                            if version != PROTOCOL_VERSION {
                                send_to(
                                    &socket,
                                    addr,
                                    &ServerPacket::Reject {
                                        reason: "联机协议版本不一致".to_string(),
                                    },
                                );
                                continue;
                            }
                            if world_id != requested_world {
                                send_to(
                                    &socket,
                                    addr,
                                    &ServerPacket::Reject {
                                        reason: "本地世界与主机不一致，请读取相同世界"
                                            .to_string(),
                                    },
                                );
                                continue;
                            }
                            if !clients.contains_key(&addr) && clients.len() >= max_players {
                                send_to(
                                    &socket,
                                    addr,
                                    &ServerPacket::Reject {
                                        reason: "服务器已满".to_string(),
                                    },
                                );
                                continue;
                            }
                            let (id, final_name, joined) = if let Some(client) =
                                clients.get_mut(&addr)
                            {
                                // Hello is retried until Welcome arrives. Keep the active player,
                                // transfer cursor, and assigned name when that retry is received.
                                client.last_seen = Instant::now();
                                (client.id, client.name.clone(), false)
                            } else {
                                let final_name = unique_name(&clients, &name);
                                let id = next_id;
                                next_id = next_id.wrapping_add(1).max(1);
                                let transfer_id = next_transfer_id;
                                next_transfer_id = next_transfer_id.wrapping_add(1).max(1);
                                let delta: Vec<BlockUpdate> = block_log.values().cloned().collect();
                                let page_count = delta.len().div_ceil(WORLD_DELTA_PAGE_SIZE);
                                let world_delta = (page_count > 0).then(|| WorldDeltaTransfer {
                                    id: transfer_id,
                                    sent_at: vec![None; page_count],
                                    acknowledged: vec![false; page_count],
                                    updates: delta,
                                    next_page: 0,
                                    in_flight_pages: Vec::with_capacity(WORLD_DELTA_WINDOW),
                                    retry_cursor: 0,
                                });
                                let now_ms = horizon_server_files::chat_guard::now_millis();
                                muted_ips.retain(|_, m| m.active(now_ms));
                                muted_names.retain(|_, m| m.active(now_ms));
                                let is_op = addr.ip().is_loopback() && host_token == Some(host_op_token);
                                let lower_name = final_name.to_ascii_lowercase();
                                clients.insert(
                                    addr,
                                    ServerClient {
                                        id,
                                        name: final_name.clone(),
                                        last_seen: Instant::now(),
                                        state: None,
                                        is_operator: is_op,
                                        mute: if is_op {
                                            None
                                        } else {
                                            muted_ips
                                                .get(&(addr.ip(), lower_name.clone()))
                                                .or_else(|| muted_names.get(&lower_name))
                                                .cloned()
                                        },
                                        last_chat_at: None,
                                        block_window: Instant::now(),
                                        block_count: 0,
                                        unacked_blocks: HashMap::new(),
                                        live_retry_cursor: 0,
                                        world_delta,
                                    },
                                );
                                (id, final_name, true)
                            };
                            send_to(
                                &socket,
                                addr,
                                &ServerPacket::Welcome {
                                    id,
                                    host_name: host_name.clone(),
                                },
                            );
                            if joined {
                                if !motd.is_empty() {
                                    send_to(
                                        &socket,
                                        addr,
                                        &ServerPacket::Notice {
                                            text: format!("[MOTD] {motd}"),
                                        },
                                    );
                                }
                                broadcast(
                                    &socket,
                                    &clients,
                                    &ServerPacket::Notice {
                                        text: format!("✦ {final_name} 加入了游戏"),
                                    },
                                );
                            }
                        }
                        ClientPacket::Ping => {
                            if let Some(client) = clients.get_mut(&addr) {
                                client.last_seen = Instant::now();
                                send_to(&socket, addr, &ServerPacket::Pong);
                            }
                        }
                        ClientPacket::BlockAck { seq } => {
                            if let Some(client) = clients.get_mut(&addr) {
                                client.unacked_blocks.remove(&seq);
                                client.last_seen = Instant::now();
                            }
                        }
                        ClientPacket::WorldDeltaAck { transfer_id, page } => {
                            if let Some(client) = clients.get_mut(&addr) {
                                if let Some(transfer) = client.world_delta.as_mut()
                                    && transfer.id == transfer_id
                                    && page < transfer.acknowledged.len()
                                {
                                    if !transfer.acknowledged[page] {
                                        transfer
                                            .in_flight_pages
                                            .retain(|&in_flight| in_flight != page);
                                    }
                                    transfer.acknowledged[page] = true;
                                    client.last_seen = Instant::now();
                                }
                                if client.world_delta.as_ref().is_some_and(|transfer| {
                                    transfer.acknowledged.iter().all(|ack| *ack)
                                }) {
                                    client.world_delta = None;
                                }
                            }
                        }
                        ClientPacket::State { mut player } => {
                            let Some(client) = clients.get_mut(&addr) else {
                                continue;
                            };
                            if !valid_player(&player) {
                                continue;
                            }
                            if client
                                .state
                                .as_ref()
                                .is_some_and(|old| player.seq <= old.seq)
                            {
                                continue;
                            }
                            client.last_seen = Instant::now();
                            player.id = client.id;
                            player.name = client.name.clone();
                            client.state = Some(player);
                        }
                        ClientPacket::Chat { text } => {
                            let name = {
                                let Some(client) = clients.get_mut(&addr) else {
                                    continue;
                                };
                                client.last_seen = Instant::now();
                                client.name.clone()
                            };
                            let now_ms = horizon_server_files::chat_guard::now_millis();
                            let (is_operator, active_mute, flood_blocked) = if let Some(client) = clients.get_mut(&addr) {
                                let op = client.is_operator;
                                let mute = client.mute.as_ref().filter(|m| m.active(now_ms)).cloned();
                                let blocked = if !op && chat_rate_limit_ms > 0 {
                                    let too_fast = client.last_chat_at.is_some_and(|t| {
                                        t.elapsed() < Duration::from_millis(chat_rate_limit_ms)
                                    });
                                    if !too_fast {
                                        client.last_chat_at = Some(Instant::now());
                                    }
                                    too_fast
                                } else {
                                    false
                                };
                                (op, mute, blocked)
                            } else {
                                (false, None, false)
                            };
                            let text = clean_chat(&text);
                            if !text.is_empty() {
                                if flood_blocked {
                                    send_to(
                                        &socket,
                                        addr,
                                        &ServerPacket::Notice {
                                            text: "发言/指令过快，请稍后再试".to_string(),
                                        },
                                    );
                                    continue;
                                }
                                static CHAT_FILTER: std::sync::OnceLock<horizon_chat_filter::Filter> =
                                    std::sync::OnceLock::new();
                                let chat_filter = CHAT_FILTER
                                    .get_or_init(horizon_chat_filter::Filter::default_list);
                                if let Some(ref m) = active_mute
                                    && !is_operator {
                                        let msg = match m.until {
                                            Some(u) if u > now_ms => format!(
                                                "你已被临时禁言，剩余 {}",
                                                horizon_server_files::chat_guard::duration_text(u - now_ms)
                                            ),
                                            _ => "你已被主机禁言".to_string(),
                                        };
                                        send_to(&socket, addr, &ServerPacket::Notice { text: msg });
                                        continue;
                                    }
                                if text.starts_with('/') {
                                    let mut parts = text.split_whitespace();
                                    let cmd = parts.next().unwrap_or("");
                                    let reply = match cmd {
                                        "/help" => "命令: /help, /players, /ping, /mute <玩家>, /tempmute <玩家> <分钟>, /unmute <玩家>".to_string(),
                                        "/players" => {
                                            let list: Vec<&str> = clients.values().map(|c| c.name.as_str()).collect();
                                            format!("在线玩家 ({}/{}): {}", list.len(), max_players, list.join(", "))
                                        }
                                        "/ping" => "pong (Horizon LZ4 + RateLimit + UnicodeNorm + MuteGuard 运行中)".to_string(),
                                        "/mute" => {
                                            if !is_operator {
                                                "权限不足：仅房主可执行 /mute".to_string()
                                            } else if let Some(target) = parts.next() {
                                                let mut hit = false;
                                                for (c_addr, c) in clients.iter_mut() {
                                                    if c.name.eq_ignore_ascii_case(target) && !c.is_operator {
                                                        let m = horizon_server_files::chat_guard::Mute {
                                                            uuid: format!("p{}", c.id),
                                                            name: c.name.clone(),
                                                            until: None,
                                                            by: Some(name.clone()),
                                                            reason: Some("host mute".to_string()),
                                                        };
                                                        let lc = c.name.to_ascii_lowercase();
                                                        muted_ips.retain(|_, existing| existing.active(now_ms));
                                                        muted_names.retain(|_, existing| existing.active(now_ms));
                                                        muted_ips.insert((c_addr.ip(), lc.clone()), m.clone());
                                                        muted_names.insert(lc, m.clone());
                                                        c.mute = Some(m);
                                                        hit = true;
                                                    }
                                                }
                                                if hit { format!("已永久禁言玩家 {target}") } else { format!("未找到可禁言玩家 {target}") }
                                            } else {
                                                "用法: /mute <玩家名>".to_string()
                                            }
                                        }
                                        "/tempmute" => {
                                            if !is_operator {
                                                "权限不足：仅房主可执行 /tempmute".to_string()
                                            } else {
                                                match (parts.next(), parts.next().and_then(|m| m.parse::<i64>().ok())) {
                                                    (Some(target), Some(mins)) if mins > 0 => {
                                                        let dur_ms = (mins.saturating_mul(60_000))
                                                            .min(horizon_server_files::duration::MAX_DURATION);
                                                        let until = now_ms.saturating_add(dur_ms);
                                                        let mut hit = false;
                                                        for (c_addr, c) in clients.iter_mut() {
                                                            if c.name.eq_ignore_ascii_case(target) && !c.is_operator {
                                                                let m = horizon_server_files::chat_guard::Mute {
                                                                    uuid: format!("p{}", c.id),
                                                                    name: c.name.clone(),
                                                                    until: Some(until),
                                                                    by: Some(name.clone()),
                                                                    reason: Some("tempmute".to_string()),
                                                                };
                                                                let lc = c.name.to_ascii_lowercase();
                                                                muted_ips.retain(|_, existing| existing.active(now_ms));
                                                                muted_names.retain(|_, existing| existing.active(now_ms));
                                                                muted_ips.insert((c_addr.ip(), lc.clone()), m.clone());
                                                                muted_names.insert(lc, m.clone());
                                                                c.mute = Some(m);
                                                                hit = true;
                                                            }
                                                        }
                                                        let dur_label = horizon_server_files::chat_guard::duration_text(dur_ms);
                                                        if hit { format!("已临时禁言 {target} ({dur_label})") } else { format!("未找到可禁言玩家 {target}") }
                                                    }
                                                    _ => "用法: /tempmute <玩家名> <分钟数>".to_string(),
                                                }
                                            }
                                        }
                                        "/unmute" => {
                                            if !is_operator {
                                                "权限不足：仅房主可执行 /unmute".to_string()
                                            } else if let Some(target) = parts.next() {
                                                let mut hit = false;
                                                let target_lc = target.to_ascii_lowercase();
                                                if muted_names.remove(&target_lc).is_some() {
                                                    hit = true;
                                                }
                                                muted_ips.retain(|(_, uname), m| m.active(now_ms) && uname != &target_lc);
                                                muted_names.retain(|_, m| m.active(now_ms));
                                                for c in clients.values_mut() {
                                                    if c.name.eq_ignore_ascii_case(target) {
                                                        c.mute = None;
                                                        hit = true;
                                                    }
                                                }
                                                if hit { format!("已解除禁言 {target}") } else { format!("未找到玩家 {target}") }
                                            } else {
                                                "用法: /unmute <玩家名>".to_string()
                                            }
                                        }
                                        other => format!("未知命令 '{other}'（输入 /help 查看）"),
                                    };
                                    send_to(&socket, addr, &ServerPacket::Notice { text: reply });
                                } else if let Some(m) = active_mute {
                                    let msg = match m.until {
                                        Some(u) if u > now_ms => format!(
                                            "你已被临时禁言，剩余 {}",
                                            horizon_server_files::chat_guard::duration_text(u - now_ms)
                                        ),
                                        _ => "你已被主机禁言".to_string(),
                                    };
                                    send_to(&socket, addr, &ServerPacket::Notice { text: msg });
                                } else if !text.trim().is_empty() {
                                    if !is_operator && chat_filter.matches(&text) {
                                        send_to(
                                            &socket,
                                            addr,
                                            &ServerPacket::Notice {
                                                text: "消息包含受限词汇，已被过滤".to_string(),
                                            },
                                        );
                                    } else {
                                        broadcast(
                                            &socket,
                                            &clients,
                                            &ServerPacket::Chat { name, text },
                                        );
                                    }
                                }
                            }
                        }
                        ClientPacket::Block { mut update } => {
                            let Some(client) = clients.get_mut(&addr) else {
                                continue;
                            };
                            client.last_seen = Instant::now();
                            if !valid_block(&update) {
                                continue;
                            }
                            if client.block_window.elapsed() >= Duration::from_secs(1) {
                                client.block_window = Instant::now();
                                client.block_count = 0;
                            }
                            if client.block_count >= MAX_BLOCKS_PER_SECOND {
                                continue;
                            }
                            client.block_count += 1;
                            let key = (update.galaxy, update.planet, update.x, update.y, update.z);
                            if !block_log.contains_key(&key) && block_log.len() >= MAX_BLOCK_LOG {
                                continue;
                            }
                            block_seq = block_seq.wrapping_add(1).max(1);
                            update.seq = block_seq;
                            block_log.insert(key, update.clone());
                            let now = Instant::now();
                            let slow_clients: Vec<SocketAddr> = clients
                                .iter()
                                .filter_map(|(addr, client)| {
                                    (client.unacked_blocks.len() >= MAX_UNACKED_LIVE_BLOCKS)
                                        .then_some(*addr)
                                })
                                .collect();
                            for slow_addr in slow_clients {
                                if let Some(slow_client) = clients.remove(&slow_addr) {
                                    send_to(
                                        &socket,
                                        slow_addr,
                                        &ServerPacket::Reject {
                                            reason: "方块同步确认超时，已断开连接".to_string(),
                                        },
                                    );
                                    broadcast(
                                        &socket,
                                        &clients,
                                        &ServerPacket::Notice {
                                            text: format!(
                                                "{} 因同步超时离开了游戏",
                                                slow_client.name
                                            ),
                                        },
                                    );
                                }
                            }
                            for client in clients.values_mut() {
                                client.unacked_blocks.insert(
                                    update.seq,
                                    PendingLiveBlock {
                                        update: update.clone(),
                                        sent_at: now,
                                    },
                                );
                            }
                            broadcast(&socket, &clients, &ServerPacket::Block { update });
                        }
                        ClientPacket::Disconnect => {
                            if let Some(client) = clients.remove(&addr) {
                                broadcast(
                                    &socket,
                                    &clients,
                                    &ServerPacket::Notice {
                                        text: format!("{} 离开了游戏", client.name),
                                    },
                                );
                            }
                        }
                    }
                }

                let now = Instant::now();
                let expired: Vec<SocketAddr> = clients
                    .iter()
                    .filter_map(|(addr, client)| {
                        (now.duration_since(client.last_seen) > CLIENT_TIMEOUT).then_some(*addr)
                    })
                    .collect();
                for addr in expired {
                    clients.remove(&addr);
                }
                if now.duration_since(last_live_retry) >= Duration::from_millis(50) {
                    last_live_retry = now;
                    for (addr, client) in &mut clients {
                        let mut due: Vec<u64> = client
                            .unacked_blocks
                            .iter()
                            .filter_map(|(&seq, pending)| {
                                (pending.sent_at.elapsed() >= BLOCK_RETRY_INTERVAL).then_some(seq)
                            })
                            .collect();
                        due.sort_unstable();
                        if !due.is_empty() {
                            let start = due.partition_point(|&seq| seq <= client.live_retry_cursor);
                            due.rotate_left(start);
                            for seq in due.into_iter().take(32) {
                                if let Some(pending) = client.unacked_blocks.get_mut(&seq) {
                                    send_to(
                                        &socket,
                                        *addr,
                                        &ServerPacket::Block {
                                            update: pending.update.clone(),
                                        },
                                    );
                                    pending.sent_at = Instant::now();
                                    client.live_retry_cursor = seq;
                                }
                            }
                        }
                    }
                }

                for (addr, client) in &mut clients {
                    if let Some(transfer) = client.world_delta.as_mut() {
                        let page_count = transfer.acknowledged.len();
                        let mut sent_this_tick = 0;
                        let retry_count = transfer.in_flight_pages.len();
                        let mut examined = 0;
                        while examined < retry_count && sent_this_tick < 8 {
                            let index = transfer.retry_cursor % transfer.in_flight_pages.len();
                            let page = transfer.in_flight_pages[index];
                            transfer.retry_cursor = (index + 1) % transfer.in_flight_pages.len();
                            examined += 1;
                            if transfer.sent_at[page].is_some_and(|sent_at| {
                                sent_at.elapsed() >= WORLD_DELTA_RETRY_INTERVAL
                            }) {
                                let start = page * WORLD_DELTA_PAGE_SIZE;
                                let end =
                                    (start + WORLD_DELTA_PAGE_SIZE).min(transfer.updates.len());
                                send_to(
                                    &socket,
                                    *addr,
                                    &ServerPacket::WorldDelta {
                                        transfer_id: transfer.id,
                                        page,
                                        page_count,
                                        blocks: transfer.updates[start..end].to_vec(),
                                    },
                                );
                                transfer.sent_at[page] = Some(Instant::now());
                                sent_this_tick += 1;
                            }
                        }
                        while sent_this_tick < 8
                            && transfer.in_flight_pages.len() < WORLD_DELTA_WINDOW
                            && transfer.next_page < page_count
                        {
                            let page = transfer.next_page;
                            transfer.next_page += 1;
                            let start = page * WORLD_DELTA_PAGE_SIZE;
                            let end = (start + WORLD_DELTA_PAGE_SIZE).min(transfer.updates.len());
                            send_to(
                                &socket,
                                *addr,
                                &ServerPacket::WorldDelta {
                                    transfer_id: transfer.id,
                                    page,
                                    page_count,
                                    blocks: transfer.updates[start..end].to_vec(),
                                },
                            );
                            transfer.sent_at[page] = Some(Instant::now());
                            transfer.in_flight_pages.push(page);
                            sent_this_tick += 1;
                        }
                    }
                }
                if now.duration_since(last_snapshot) >= Duration::from_millis(100) {
                    last_snapshot = now;
                    snapshot_seq = snapshot_seq.wrapping_add(1).max(1);
                    let players = clients.values().filter_map(|c| c.state.clone()).collect();
                    broadcast(
                        &socket,
                        &clients,
                        &ServerPacket::Snapshot {
                            seq: snapshot_seq,
                            players,
                        },
                    );
                }
                thread::sleep(Duration::from_millis(4));
            }
        })
        .map_err(|e| format!("无法启动服务器线程：{e}"))?;
    Ok(stop_tx)
}

fn start_client(
    server: SocketAddr,
    name: String,
    world_id: u64,
    host_token: Option<u64>,
) -> Result<(Sender<ClientCommand>, Receiver<ClientEvent>), String> {
    let socket = UdpSocket::bind("0.0.0.0:0").map_err(|e| format!("无法创建联机套接字：{e}"))?;
    socket
        .connect(server)
        .map_err(|e| format!("无法连接 {server}：{e}"))?;
    socket
        .set_nonblocking(true)
        .map_err(|e| format!("无法配置联机套接字：{e}"))?;
    let (command_tx, command_rx) = mpsc::channel::<ClientCommand>();
    let (event_tx, event_rx) = mpsc::channel::<ClientEvent>();
    thread::Builder::new()
        .name("starforge-net-client".to_string())
        .spawn(move || {
            let hello = ClientPacket::Hello {
                version: PROTOCOL_VERSION,
                name,
                world_id,
                host_token,
            };
            if let Some(bytes) = encode(&hello) {
                let _ = socket.send(&bytes);
            }
            let mut buf = [0u8; MAX_PACKET];
            let mut last_receive = Instant::now();
            let mut last_ping = Instant::now();
            let mut last_hello = Instant::now();
            let mut welcomed = false;
            loop {
                loop {
                    match command_rx.try_recv() {
                        Ok(ClientCommand::Packet(packet)) => {
                            if let Some(bytes) = encode(&packet) {
                                let _ = socket.send(&bytes);
                            }
                        }
                        Ok(ClientCommand::Stop) | Err(TryRecvError::Disconnected) => return,
                        Err(TryRecvError::Empty) => break,
                    }
                }
                loop {
                    match socket.recv(&mut buf) {
                        Ok(len) => {
                            last_receive = Instant::now();
                            if let Some(packet) = decode::<ServerPacket>(&buf[..len]) {
                                if matches!(&packet, ServerPacket::Welcome { .. }) {
                                    welcomed = true;
                                    last_ping = Instant::now();
                                }
                                let _ = event_tx.send(ClientEvent::Packet(packet));
                            }
                        }
                        Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                        Err(e) => {
                            let _ = event_tx.send(ClientEvent::Error(format!("联机错误：{e}")));
                            return;
                        }
                    }
                }
                if !welcomed && last_hello.elapsed() >= Duration::from_secs(1) {
                    last_hello = Instant::now();
                    if let Some(bytes) = encode(&hello) {
                        let _ = socket.send(&bytes);
                    }
                } else if welcomed && last_ping.elapsed() >= Duration::from_secs(2) {
                    last_ping = Instant::now();
                    if let Some(bytes) = encode(&ClientPacket::Ping) {
                        let _ = socket.send(&bytes);
                    }
                }
                if last_receive.elapsed() > CLIENT_TIMEOUT {
                    let _ = event_tx.send(ClientEvent::Error("连接超时".to_string()));
                    return;
                }
                thread::sleep(Duration::from_millis(4));
            }
        })
        .map_err(|e| format!("无法启动联机线程：{e}"))?;
    Ok((command_tx, event_rx))
}

fn begin_connection(
    net: &mut NetworkState,
    role: ConnectionRole,
    address: SocketAddr,
    world_id: u64,
    server_props: Option<&crate::horizon_ops::StarforgeServerProps>,
) -> Result<(), String> {
    net.stop_transport();
    let mut host_token: Option<u64> = None;
    let bind_addr = if role == ConnectionRole::Host {
        use std::hash::{BuildHasher, Hasher};
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u32(std::process::id());
        h.write_u64(world_id);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0x5A17_9C3D_1234_5678);
        h.write_u64(nanos);
        let op_token = h.finish().max(1);
        host_token = Some(op_token);
        let port = server_props
            .map(|p| p.server_port())
            .unwrap_or(address.port());
        let addr = if address.port() == 17889 {
            SocketAddr::new(address.ip(), port)
        } else {
            address
        };
        let max_players = server_props.map(|p| p.max_players()).unwrap_or(MAX_PLAYERS);
        let motd = server_props.map(|p| p.motd()).unwrap_or_default();
        let chat_limit = server_props.map(|p| p.chat_rate_limit_ms()).unwrap_or(650);
        net.server_stop = Some(start_server(
            addr,
            clean_name(&net.name),
            world_id,
            op_token,
            max_players,
            motd,
            chat_limit,
        )?);
        addr
    } else {
        address
    };
    let address = bind_addr;
    if role == ConnectionRole::Host {
        let mut endpoints: Vec<SocketAddr> = horizon_friends::reach::interface_addresses(true)
            .into_iter()
            .map(|ip| SocketAddr::new(ip, address.port()))
            .collect();
        if endpoints.is_empty() {
            endpoints.push(SocketAddr::new(
                std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
                address.port(),
            ));
        }
        if let Ok(inv) = horizon_friends::invite::Invite::new(address.port(), endpoints, None) {
            net.invite_code = inv.encode();
            net.chat
                .push(format!("Horizon 联机邀请码：{}", net.invite_code));
        }
    }
    let server = if role == ConnectionRole::Host {
        let ip = if address.ip().is_unspecified() {
            "127.0.0.1".parse().expect("valid loopback")
        } else {
            address.ip()
        };
        SocketAddr::new(ip, address.port())
    } else {
        address
    };
    match start_client(server, clean_name(&net.name), world_id, host_token) {
        Ok((command, events)) => {
            net.command = Some(command);
            net.events = Some(Mutex::new(events));
            net.role = role;
            net.status = format!("正在连接 {server}…");
            net.chat.push(format!("正在连接 Bevy 主机 {server}"));
            Ok(())
        }
        Err(e) => {
            if let Some(stop) = net.server_stop.take() {
                let _ = stop.send(());
            }
            Err(e)
        }
    }
}

fn mode_code(mode: FlightMode) -> u8 {
    match mode {
        FlightMode::Planet | FlightMode::Seated => 0,
        FlightMode::Atmo | FlightMode::AtmoLand => 1,
        FlightMode::Space | FlightMode::Warping => 2,
        FlightMode::Station => 3,
    }
}

fn should_show_remote(
    remote: &RemoteAvatar,
    local_mode: u8,
    local_galaxy: u32,
    local_planet: usize,
) -> bool {
    if remote.galaxy != local_galaxy {
        return false;
    }
    match local_mode {
        0 | 1 => remote.planet == local_planet && remote.mode == local_mode,
        2 => remote.mode == 2,
        3 => remote.mode == 3,
        _ => false,
    }
}

fn apply_block(
    update: &BlockUpdate,
    world: &mut World,
    commands: &mut Commands,
    machines: &mut Query<(Entity, &mut Machine)>,
) {
    if !valid_block(update) {
        return;
    }
    world.set(update.x, update.y, update.z, update.id);
    let pos = [update.x, update.y, update.z];
    let block = crate::data::block_by_id(update.id);
    if let Some((entity, mut machine)) = machines.iter_mut().find(|(_, machine)| machine.pos == pos)
    {
        if block.machine.is_some() && machine.kind.block_key() == block.key {
            machine.dir = update.dir;
            return;
        }
        commands.entity(entity).despawn();
    }
    if block.machine.is_some() {
        crate::factory::spawn_machine(commands, pos, block.key, update.dir);
    }
}

fn queue_pending_block(net: &mut NetworkState, update: BlockUpdate) -> bool {
    if !valid_block(&update) {
        return false;
    }
    let version_key = (update.galaxy, update.planet, update.x, update.y, update.z);
    if update.seq == 0
        || net
            .block_versions
            .get(&version_key)
            .is_some_and(|known| update.seq <= *known)
    {
        return true;
    }
    if !net.block_versions.contains_key(&version_key) && net.block_versions.len() >= MAX_BLOCK_LOG {
        return false;
    }
    let group_key = (update.galaxy, update.planet);
    let existing = net.pending_blocks.get_mut(&group_key).and_then(|updates| {
        updates
            .iter_mut()
            .find(|pending| pending.x == update.x && pending.y == update.y && pending.z == update.z)
    });
    if let Some(existing) = existing {
        // Several UDP updates for one cell can arrive before the next Bevy
        // frame. Only the newest state matters; applying every intermediate
        // replacement against a deferred Commands queue can spawn duplicate
        // logical machine entities.
        *existing = update.clone();
        net.block_versions.insert(version_key, update.seq);
        return true;
    }
    if net.pending_block_count >= MAX_PENDING_BLOCKS {
        // Leave the update unacknowledged so the host retries it after the
        // destination world drains its queued changes.
        return false;
    }
    net.block_versions.insert(version_key, update.seq);
    net.pending_blocks
        .entry(group_key)
        .or_default()
        .push(update);
    net.pending_block_count += 1;
    true
}

fn clear_remote_entities(net: &mut NetworkState, commands: &mut Commands) {
    for entity in net.remote_entities.drain().map(|(_, entity)| entity) {
        commands.entity(entity).despawn();
    }
}

#[allow(clippy::too_many_arguments)]
pub fn network_system(
    time: Res<Time>,
    mut net: ResMut<NetworkState>,
    mut commands: Commands,
    npc_art: Res<crate::char::NpcArt>,
    mut npc_meshes: ResMut<Assets<Mesh>>,
    player: Query<&Player>,
    ship: Res<ShipState>,
    mode: Res<FlightMode>,
    game: Res<SpaceGame>,
    mut world: ResMut<World>,
    mut machines: Query<(Entity, &mut Machine)>,
    mut avatars: Query<(&mut Transform, &mut Visibility, &mut RemoteAvatar)>,
    mut block_events: MessageReader<BlockChanged>,
) {
    let events: Vec<ClientEvent> = net
        .events
        .as_ref()
        .and_then(|rx| rx.lock().ok().map(|rx| rx.try_iter().collect()))
        .unwrap_or_default();
    let mut latest_players: Option<Vec<NetPlayer>> = None;
    for event in events {
        match event {
            ClientEvent::Error(error) => {
                clear_remote_entities(&mut net, &mut commands);
                net.stop_transport();
                net.status = error.clone();
                net.chat.push(format!("⚠ {error}"));
                net.connected = false;
            }
            ClientEvent::Packet(packet) => match packet {
                ServerPacket::Welcome { id, host_name } => {
                    let host_name = clean_name(&host_name);
                    net.my_id = id;
                    net.connected = true;
                    net.status = format!("{} · P{id} · 主机 {host_name}", net.role.label());
                    net.chat.push(format!("已连接到 {host_name}"));
                }
                ServerPacket::Reject { reason } => {
                    let reason = clean_chat(&reason);
                    clear_remote_entities(&mut net, &mut commands);
                    net.stop_transport();
                    net.status = format!("连接被拒绝：{reason}");
                    let status = net.status.clone();
                    net.chat.push(status);
                    net.connected = false;
                }
                ServerPacket::Snapshot { seq, players } => {
                    if seq == 0 || seq <= net.snapshot_seq {
                        continue;
                    }
                    net.snapshot_seq = seq;
                    let mut ids = HashSet::new();
                    latest_players = Some(
                        players
                            .into_iter()
                            .filter(valid_player)
                            .filter(|player| player.id != 0 && ids.insert(player.id))
                            .take(MAX_PLAYERS)
                            .collect(),
                    );
                }
                ServerPacket::Chat { name, text } => {
                    let text = clean_chat(&text);
                    if !text.is_empty() {
                        net.chat.push(format!("{}：{text}", clean_name(&name)));
                    }
                }
                ServerPacket::Notice { text } => {
                    let text = clean_chat(&text);
                    if !text.is_empty() {
                        net.chat.push(text);
                    }
                }
                ServerPacket::Block { update } => {
                    let seq = update.seq;
                    if queue_pending_block(&mut net, update) && seq != 0 {
                        net.send(ClientPacket::BlockAck { seq });
                    }
                }
                ServerPacket::WorldDelta {
                    transfer_id,
                    page,
                    page_count,
                    blocks,
                } => {
                    let max_pages = MAX_BLOCK_LOG.div_ceil(WORLD_DELTA_PAGE_SIZE);
                    if transfer_id == 0
                        || page_count == 0
                        || page_count > max_pages
                        || page >= page_count
                        || blocks.len() > WORLD_DELTA_PAGE_SIZE
                    {
                        continue;
                    }
                    let mut accepted = true;
                    for update in blocks {
                        accepted &= queue_pending_block(&mut net, update);
                    }
                    if accepted {
                        net.send(ClientPacket::WorldDeltaAck { transfer_id, page });
                    }
                }
                ServerPacket::Pong => {}
            },
        }
    }
    while net.chat.len() > 80 {
        net.chat.remove(0);
    }

    if let Some(players) = latest_players {
        let active_ids: HashSet<u64> = players.iter().map(|p| p.id).collect();
        let stale: Vec<u64> = net
            .remote_entities
            .keys()
            .copied()
            .filter(|id| !active_ids.contains(id))
            .collect();
        for id in stale {
            if let Some(entity) = net.remote_entities.remove(&id) {
                commands.entity(entity).despawn();
            }
        }
        for remote in &players {
            if remote.id == net.my_id {
                continue;
            }
            let entity = if let Some(entity) = net.remote_entities.get(&remote.id).copied() {
                entity
            } else {
                let appearance = crate::save::Appearance::random(remote.id as u32);
                let parts = crate::char::spawn_humanoid(
                    &mut commands,
                    &npc_art,
                    &mut npc_meshes,
                    &appearance,
                    bevy::math::DVec3::from(remote.pos).as_vec3(),
                    remote.yaw,
                    crate::char::NpcRole::Traveler,
                );
                commands.entity(parts.root).insert(RemoteAvatar {
                    id: remote.id,
                    target: bevy::math::DVec3::from(remote.pos).as_vec3(),
                    yaw: remote.yaw,
                    mode: remote.mode,
                    galaxy: remote.galaxy,
                    planet: remote.planet,
                });
                net.remote_entities.insert(remote.id, parts.root);
                parts.root
            };
            if let Ok((_tf, _vis, mut avatar)) = avatars.get_mut(entity) {
                avatar.target = bevy::math::DVec3::from(remote.pos).as_vec3();
                avatar.yaw = remote.yaw;
                avatar.mode = remote.mode;
                avatar.galaxy = remote.galaxy;
                avatar.planet = remote.planet;
            }
        }
        net.players = players;
    }

    let local_mode = mode_code(*mode);
    let current_planet = game.current_planet;
    let smooth = 1.0 - (-12.0 * time.delta_secs()).exp();
    for (mut transform, mut visibility, avatar) in &mut avatars {
        *visibility = if should_show_remote(&avatar, local_mode, game.galaxy.seed, current_planet) {
            Visibility::Visible
        } else {
            Visibility::Hidden
        };
        let mut target = avatar.target;
        let mut yaw = avatar.yaw;
        if local_mode <= 1
            && avatar.mode <= 1
            && let Ok(local) = player.single()
        {
            let (p, t) = crate::cube::unfold(local.pos.xz(), target.xz().as_dvec2());
            target.x = p.x as f32;
            target.z = p.y as f32;
            yaw += crate::cube::yaw(t);
        }
        if transform.translation.distance_squared(target) > 1024. * 1024. {
            transform.translation = target;
            transform.rotation = Quat::from_rotation_y(yaw);
        }
        transform.translation = transform.translation.lerp(target, smooth);
        transform.rotation = transform.rotation.slerp(Quat::from_rotation_y(yaw), smooth);
    }

    // A warp changes galaxy identity before replacing the voxel scene.
    // Keep destination updates queued until that scene has been rebuilt.
    if game.landed_planet >= 0
        && let Some(updates) = net
            .pending_blocks
            .remove(&(game.galaxy.seed, current_planet))
    {
        net.pending_block_count = net.pending_block_count.saturating_sub(updates.len());
        for update in updates {
            apply_block(&update, &mut world, &mut commands, &mut machines);
        }
    }

    for changed in block_events.read() {
        if net.connected {
            net.send(ClientPacket::Block {
                update: wire_edit(changed, game.galaxy.seed, current_planet),
            });
        }
    }

    if !net.connected {
        return;
    }
    net.send_acc += time.delta_secs();
    if net.send_acc >= 0.1 {
        net.send_acc = 0.0;
        net.seq = net.seq.wrapping_add(1);
        let Ok(player) = player.single() else { return };
        let pos = match *mode {
            FlightMode::Atmo | FlightMode::AtmoLand | FlightMode::Space | FlightMode::Warping => {
                ship.pos
            }
            _ => player.pos,
        };
        net.send(ClientPacket::State {
            player: NetPlayer {
                id: net.my_id,
                name: clean_name(&net.name),
                pos: pos.to_array(),
                yaw: if local_mode == 0 || local_mode == 3 {
                    player.yaw
                } else {
                    ship.yaw
                },
                mode: local_mode,
                galaxy: game.galaxy.seed,
                planet: current_planet,
                seq: net.seq,
            },
        });
    }
}

pub fn network_ui_system(
    mut contexts: EguiContexts,
    mut ui_state: ResMut<UiState>,
    mut net: ResMut<NetworkState>,
    world: Res<World>,
    game: Res<SpaceGame>,
    mut commands: Commands,
    server_props: Option<Res<crate::horizon_ops::StarforgeServerProps>>,
) {
    if ui_state.panel != Panel::Network {
        return;
    }
    let Ok(ctx) = contexts.ctx_mut() else { return };
    if !crate::ui::egui_fonts_ready(ctx) {
        return;
    }
    // A custom start biome changes the surface even for identical seeds.
    let mut world_id = ((world.seed as u64) << 32) | game.galaxy.seed as u64;
    for byte in world
        .biome()
        .key
        .bytes()
        .chain((game.current_planet as u64).to_le_bytes())
    {
        world_id = (world_id ^ byte as u64).wrapping_mul(0x100000001b3);
    }
    enum Action {
        None,
        Host,
        Join,
        Disconnect,
        SendChat(String),
    }
    let mut action = Action::None;
    let mut open = true;
    egui::Window::new("◉ Bevy 原生联机")
        .open(&mut open)
        .default_width(470.0)
        .default_height(460.0)
        .show(ctx, |ui| {
            ui.label(
                egui::RichText::new(&net.status).color(if net.connected {
                    egui::Color32::from_rgb(0x7d, 0xff, 0x8a)
                } else {
                    egui::Color32::LIGHT_GRAY
                }),
            );
            if !net.connected && net.command.is_none() {
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label("角色名");
                    ui.text_edit_singleline(&mut net.name);
                });
                ui.horizontal(|ui| {
                    ui.label("地址");
                    ui.text_edit_singleline(&mut net.address);
                });
                ui.small("主机填写监听地址（推荐 0.0.0.0:17889）；成员填写主机 IP:端口 或直接粘贴 Horizon 邀请码。双方需读取相同世界。");
                ui.horizontal(|ui| {
                    if ui.button("创建主机").clicked() {
                        action = Action::Host;
                    }
                    if ui.button("加入主机").clicked() {
                        action = Action::Join;
                    }
                });
            } else {
                ui.horizontal(|ui| {
                    ui.label(format!("身份：{}", net.role.label()));
                    ui.label(format!("在线：{}", net.players.len()));
                    if ui.button("断开").clicked() {
                        action = Action::Disconnect;
                    }
                });
                if !net.invite_code.is_empty() {
                    ui.horizontal(|ui| {
                        ui.label("邀请码");
                        let mut code_view = net.invite_code.clone();
                        ui.add(
                            egui::TextEdit::singleline(&mut code_view)
                                .desired_width(240.0)
                                .interactive(false),
                        );
                        if ui.button("复制").clicked() {
                            ui.ctx().copy_text(net.invite_code.clone());
                        }
                    });
                }
                ui.collapsing("在线玩家", |ui| {
                    for player in &net.players {
                        ui.label(format!(
                            "P{} · {} · {}",
                            player.id,
                            player.name,
                            ["地表", "大气层", "太空", "空间站"]
                                .get(player.mode as usize)
                                .copied()
                                .unwrap_or("未知")
                        ));
                    }
                });
            }
            ui.separator();
            egui::ScrollArea::vertical()
                .stick_to_bottom(true)
                .max_height(240.0)
                .show(ui, |ui| {
                    for line in &net.chat {
                        ui.label(line);
                    }
                });
            if net.connected {
                let response = ui.add(
                    egui::TextEdit::singleline(&mut net.chat_input)
                        .hint_text("输入聊天内容，Enter 发送"),
                );
                let enter = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if (enter || ui.button("发送").clicked()) && !net.chat_input.trim().is_empty() {
                    action = Action::SendChat(std::mem::take(&mut net.chat_input));
                }
            }
        });
    if !open {
        ui_state.panel = Panel::None;
    }
    match action {
        Action::None => {}
        Action::Host => match resolve_addr(&net.address) {
            Ok(addr) => {
                if let Err(e) = begin_connection(
                    &mut net,
                    ConnectionRole::Host,
                    addr,
                    world_id,
                    server_props.as_deref(),
                ) {
                    net.status = e;
                }
            }
            Err(e) => net.status = e,
        },
        Action::Join => {
            let target = match horizon_friends::invite::parse_detailed(net.address.trim()) {
                Ok(horizon_friends::invite::Parsed::Long(inv)) => inv
                    .endpoints
                    .first()
                    .copied()
                    .ok_or_else(|| "Horizon 邀请码中不含有效直连端点".to_string()),
                Ok(_) => Err("短码需要中继服务器，请使用完整 Horizon 邀请码或 IP:端口".to_string()),
                Err(_) => resolve_addr(&net.address),
            };
            match target {
                Ok(addr) => {
                    if let Err(e) = begin_connection(
                        &mut net,
                        ConnectionRole::Client,
                        addr,
                        world_id,
                        server_props.as_deref(),
                    ) {
                        net.status = e;
                    }
                }
                Err(e) => net.status = e,
            }
        }
        Action::Disconnect => {
            let entities: Vec<Entity> = net
                .remote_entities
                .drain()
                .map(|(_, entity)| entity)
                .collect();
            net.stop_transport();
            for entity in entities {
                commands.entity(entity).despawn();
            }
        }
        Action::SendChat(text) => net.send(ClientPacket::Chat { text }),
    }
}

pub fn disconnect_system(mut net: ResMut<NetworkState>) {
    net.reset();
}

/// Multiplayer plugin: UDP host/client relay, remote avatars and the panel UI.
pub struct NetworkPlugin;

impl Plugin for NetworkPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<BlockChanged>()
            .init_resource::<NetworkState>()
            .add_systems(
                Update,
                network_system
                    .in_set(crate::schedule::GameSet::CommonNetwork)
                    .run_if(in_state(crate::schedule::GameState::Playing)),
            )
            .add_systems(
                Update,
                network_ui_system
                    .in_set(crate::schedule::GameSet::SaveNetworkUi)
                    .run_if(in_state(crate::schedule::GameState::Playing)),
            )
            .add_systems(
                OnExit(crate::schedule::GameState::Playing),
                disconnect_system,
            );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_views_share_edits_across_a_rotated_polar_seam() {
        let mut a = World::new(11, "lush", 4);
        let mut b = World::new(11, "lush", 4);
        let x = crate::cube::coordinates(bevy::math::DVec3::Z).x as i32 + 7;
        let z = crate::cube::coordinates(bevy::math::DVec3::X + bevy::math::DVec3::Y)
            .y
            .round() as i32
            + 1;
        let event = BlockChanged {
            x,
            y: 500,
            z,
            id: crate::data::ids::STONE,
            dir: 0,
        };
        let packet = wire_edit(&event, 11, 0);
        assert!(valid_block(&packet));
        assert!(matches!(packet.dir, 1 | 3));
        a.ensure_chunk(x.div_euclid(16), z.div_euclid(16));
        a.set(x, event.y, z, event.id);
        b.set(packet.x, packet.y, packet.z, packet.id);
        assert_eq!(a.serialize_mods(), b.serialize_mods());
        let mut reply = packet;
        reply.id = crate::data::ids::AIR;
        a.set(reply.x, reply.y, reply.z, reply.id);
        assert_eq!(a.get(x, event.y, z), reply.id);
    }

    #[test]
    fn wire_cells_have_only_one_owner() {
        let mut u = BlockUpdate {
            seq: 1,
            galaxy: 11,
            planet: 0,
            x: 13000,
            y: 511,
            z: 13,
            id: crate::data::ids::STONE,
            dir: 1,
        };
        assert!(!valid_block(&u));
        (u.x, u.z, _) = crate::cube::cell(u.x, u.z);
        assert!(valid_block(&u));
    }
    #[test]
    fn protocol_round_trip() {
        let packet = ClientPacket::Block {
            update: BlockUpdate {
                seq: 0,
                galaxy: 77,
                planet: 2,
                x: -4,
                y: 42,
                z: 9,
                id: 3,
                dir: 1,
            },
        };
        let bytes = serde_json::to_vec(&packet).unwrap();
        let back: ClientPacket = serde_json::from_slice(&bytes).unwrap();
        match back {
            ClientPacket::Block { update } => {
                assert_eq!(update.planet, 2);
                assert_eq!((update.x, update.y, update.z, update.id), (-4, 42, 9, 3));
            }
            _ => panic!("wrong packet"),
        }
    }

    #[test]
    fn sanitizers_and_validation_are_bounded() {
        assert_eq!(clean_name("  A\0B  "), "AB");
        assert_eq!(clean_chat(" hi\r\nthere "), "hithere");
        assert!(!valid_block(&BlockUpdate {
            seq: 1,
            galaxy: 77,
            planet: 0,
            x: 0,
            y: crate::data::WORLD_H,
            z: 0,
            id: 1,
            dir: 0,
        }));
        assert!(!valid_block(&BlockUpdate {
            seq: 1,
            galaxy: 77,
            planet: 0,
            x: i32::MIN,
            y: 1,
            z: 0,
            id: 1,
            dir: 0,
        }));
        assert!(!valid_block(&BlockUpdate {
            seq: 1,
            galaxy: 77,
            planet: 0,
            x: 0,
            y: 1,
            z: 0,
            id: u8::MAX,
            dir: 0,
        }));
    }

    #[test]
    fn pending_blocks_coalesce_repeated_cells() {
        let mut net = NetworkState::default();
        for (seq, id) in [crate::data::ids::STONE, crate::data::ids::AIR]
            .into_iter()
            .enumerate()
        {
            queue_pending_block(
                &mut net,
                BlockUpdate {
                    seq: seq as u64 + 1,
                    galaxy: 77,
                    planet: 2,
                    x: 3,
                    y: 4,
                    z: 5,
                    id,
                    dir: 0,
                },
            );
        }
        let pending = &net.pending_blocks[&(77, 2)];
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].id, crate::data::ids::AIR);
    }

    #[test]
    fn pending_blocks_ignore_late_older_udp_update() {
        let mut net = NetworkState::default();
        for (seq, id) in [(9, crate::data::ids::AIR), (8, crate::data::ids::STONE)] {
            queue_pending_block(
                &mut net,
                BlockUpdate {
                    seq,
                    galaxy: 77,
                    planet: 2,
                    x: 3,
                    y: 4,
                    z: 5,
                    id,
                    dir: 0,
                },
            );
        }
        let pending = &net.pending_blocks[&(77, 2)];
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].seq, 9);
        assert_eq!(pending[0].id, crate::data::ids::AIR);
    }

    #[test]
    fn matching_remote_machine_update_applies_direction() {
        let mut ecs_world = bevy::ecs::world::World::new();
        let pos = [3, 4, 5];
        let entity = ecs_world
            .spawn(Machine {
                pos,
                kind: crate::factory::MachineKind::Belt,
                dir: 0,
                active: false,
            })
            .id();
        let mut voxel_world = World::new(77, "lush", 3);
        let update = BlockUpdate {
            seq: 1,
            galaxy: 77,
            planet: 0,
            x: pos[0],
            y: pos[1],
            z: pos[2],
            id: crate::data::block_by_key("belt").id,
            dir: 2,
        };
        let mut state =
            bevy::ecs::system::SystemState::<(Commands, Query<(Entity, &mut Machine)>)>::new(
                &mut ecs_world,
            );

        {
            let (mut commands, mut machines) = state.get_mut(&mut ecs_world).unwrap();
            apply_block(&update, &mut voxel_world, &mut commands, &mut machines);
        }
        state.apply(&mut ecs_world);

        assert_eq!(ecs_world.get::<Machine>(entity).unwrap().dir, update.dir);
    }

    #[test]
    fn remote_visibility_is_isolated_by_galaxy() {
        let remote = RemoteAvatar {
            id: 2,
            target: Vec3::ZERO,
            yaw: 0.0,
            mode: 0,
            galaxy: 77,
            planet: 0,
        };
        assert!(should_show_remote(&remote, 0, 77, 0));
        assert!(!should_show_remote(&remote, 0, 78, 0));
    }

    #[test]
    fn native_host_relays_state_chat_and_blocks() {
        let probe = UdpSocket::bind("127.0.0.1:0").unwrap();
        let addr = probe.local_addr().unwrap();
        drop(probe);
        let stop = start_server(
            addr,
            "测试主机".to_string(),
            77,
            12345,
            MAX_PLAYERS,
            String::new(),
            650,
        )
        .unwrap();
        let (c1, e1) = start_client(addr, "甲".to_string(), 77, Some(12345)).unwrap();
        let (c2, e2) = start_client(addr, "乙".to_string(), 77, None).unwrap();

        let wait_for = |rx: &Receiver<ClientEvent>, pred: &dyn Fn(&ServerPacket) -> bool| {
            let deadline = Instant::now() + Duration::from_secs(3);
            while Instant::now() < deadline {
                match rx.recv_timeout(Duration::from_millis(50)) {
                    Ok(ClientEvent::Packet(packet)) if pred(&packet) => return Some(packet),
                    Ok(_) | Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
            None
        };
        assert!(wait_for(&e1, &|p| matches!(p, ServerPacket::Welcome { .. })).is_some());
        assert!(wait_for(&e2, &|p| matches!(p, ServerPacket::Welcome { .. })).is_some());

        for (tx, name, seq) in [(&c1, "甲", 1), (&c2, "乙", 1)] {
            tx.send(ClientCommand::Packet(ClientPacket::State {
                player: NetPlayer {
                    id: 0,
                    name: name.to_string(),
                    pos: [1.0, 42.0, 3.0],
                    yaw: 0.25,
                    mode: 0,
                    galaxy: 77,
                    planet: 0,
                    seq,
                },
            }))
            .unwrap();
        }
        assert!(
            wait_for(&e1, &|p| {
                matches!(p, ServerPacket::Snapshot { players, .. } if players.len() == 2)
            })
            .is_some()
        );

        c1.send(ClientCommand::Packet(ClientPacket::Chat {
            text: "你好".to_string(),
        }))
        .unwrap();
        assert!(
            wait_for(&e2, &|p| {
                matches!(p, ServerPacket::Chat { name, text } if name == "甲" && text == "你好")
            })
            .is_some()
        );

        c1.send(ClientCommand::Packet(ClientPacket::Block {
            update: BlockUpdate {
                seq: 0,
                galaxy: 77,
                planet: 0,
                x: 2,
                y: 40,
                z: 3,
                id: 4,
                dir: 1,
            },
        }))
        .unwrap();
        assert!(
            wait_for(&e2, &|p| {
                matches!(p, ServerPacket::Block { update } if update.x == 2 && update.id == 4)
            })
            .is_some()
        );

        let _ = c1.send(ClientCommand::Stop);
        let _ = c2.send(ClientCommand::Stop);
        let _ = stop.send(());
    }
}

// ---------- Plugin ----------
