//! The expedition is a host-owned ledger alongside, never inside, a personal
//! save. Flight telemetry is the only input from the private simulation.
use super::{
    BODIES, Flight, Journal, Mode, Passport, Position, missions, sites,
    squad::{Pose, Squad},
    terrain,
};
use bevy::prelude::default;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, time::Instant};
mod atlas;
mod authority;
mod bridge;
mod desk;
mod economy;
mod plot;
mod science;
pub(super) use authority::Office;
pub(super) use bridge::{Action as BridgeAction, Bridge};
impl Office {
    pub(super) fn check_order(&mut self, action: BridgeAction) {
        self.submit(Order::Bridge(action), self.view().0.rev);
    }
}
pub(super) use desk::panel;
type Id = u32;
const CAP: usize = 32;
const ROLES: [&str; 4] = ["驾驶", "科研", "工程", "货运"];
const MAX_CREDITS: u32 = 1_000_000_000;

#[derive(Default, Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Track {
    scans: u32,
    last: Option<(usize, Option<usize>)>,
    #[serde(default)]
    last_ground: bool,
    legs: u32,
    via: Option<(usize, usize)>,
}
impl Track {
    pub fn arrival(&mut self, from: usize, to: usize) {
        self.legs = self.legs.saturating_add(1);
        self.via = Some((from, to));
    }
    pub fn observe(&mut self, body: usize, site: Option<usize>, ground: bool) {
        self.last_ground = ground;
        self.scans = self.scans.saturating_add(1);
        self.last = Some((body, site));
    }
    pub fn valid(&self) -> bool {
        (self.last.is_some() == (self.scans > 0))
            && (self.via.is_some() == (self.legs > 0))
            && self
                .via
                .is_none_or(|(a, b)| a < BODIES.len() && b < BODIES.len() && a != b)
            && self
                .last
                .is_none_or(|(b, i)| b < 9 && i.is_none_or(|s| s < sites::count(b)))
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct World {
    rev: u64,
    pilots: BTreeMap<Id, Pilot>,
    science: science::State,
    economy: economy::State,
    fleet: bridge::Fleet,
    atlas: atlas::Atlas,
    notes: Vec<String>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Pilot {
    name: String,
    credits: u32,
    role: u8,
    distance: u32,
    wear: u8,
}
impl Pilot {
    fn new(name: String) -> Self {
        Self {
            name,
            credits: 200,
            ..default()
        }
    }
}
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Report {
    #[serde(rename = "b")]
    body: usize,
    #[serde(rename = "i")]
    site: Option<usize>,
    #[serde(rename = "f")]
    flight: bool,
    #[serde(rename = "l")]
    landed: bool,
    #[serde(rename = "e")]
    eva: bool,
    #[serde(rename = "p")]
    port: bool,
    #[serde(rename = "o")]
    orbital: u16,
    #[serde(rename = "s")]
    samples: u16,
    #[serde(rename = "g")]
    sites: u32,
    #[serde(rename = "a")]
    pulse: u16,
    #[serde(rename = "h")]
    spectrum: u16,
    #[serde(rename = "r")]
    arrays: u32,
    #[serde(rename = "n")]
    scans: u32,
    #[serde(rename = "m")]
    scan_body: Option<usize>,
    #[serde(rename = "d")]
    scan_site: Option<usize>,
    #[serde(rename = "t")]
    utc: u64,
    #[serde(rename = "c")]
    crossings: u32,
    #[serde(rename = "v")]
    via: Option<(usize, usize)>,
    #[serde(rename = "x")]
    xyz: [i64; 3],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    boots: Option<[i64; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pad: Option<[i64; 3]>,
    #[serde(rename = "k")]
    busy: bool,
}
impl Report {
    fn local(log: &Journal, f: &Flight) -> Self {
        let busy = f.course.is_some()
            || f.arrival.is_some()
            || f.boarding.busy()
            || f.boarding.eva_position().is_some()
            || f.gate.is_some()
            || f.liftoff > 0.;
        let (pulse, spectrum, arrays) = missions::instruments_mask(log);
        let eva = log.mode == Mode::Walk && !super::boarding::inside(log) && !f.boarding.busy();
        let flight = !busy && log.mode == Mode::Flight && log.walker.is_none();
        let p = log.ship;
        let mut r = Self {
            body: p.body,
            site: sites::near(log.eye()),
            flight,
            landed: log.ground(),
            eva,
            port: p.body < super::PORT_COUNT
                && flight
                && p.altitude >= 1000.
                && p.altitude - terrain::height(p.body, p.up) >= 1000.,
            orbital: (log.orbital & 511) as u16,
            samples: (log.samples & 31) as u16,
            sites: log.sites,
            pulse,
            spectrum,
            arrays,
            scans: log.track.scans,
            scan_body: log
                .track
                .last
                .filter(|v| !log.track.last_ground || v.1.is_some())
                .map(|v| v.0),
            scan_site: log.track.last.and_then(|v| v.1),
            crossings: log.track.legs,
            via: log.track.via,
            utc: log.utc as u64,
            xyz: [0; 3],
            boots: None,
            pad: None,
            busy,
        };
        r.position(p, log.walker.filter(|_| eva));
        r
    }
    fn position(&mut self, ship: Position, walker: Option<Position>) {
        self.xyz = ship.world().as_i64vec3().to_array();
        self.boots = walker.map(|w| super::boarding::ground_point(w, w.world()));
        self.pad = self
            .landed
            .then(|| super::boarding::ground_point(ship, super::boarding::pad(ship)));
    }
    fn at_ramp(self, target: Self) -> bool {
        self.eva
            && self.landed
            && target.landed
            && !self.busy
            && !target.busy
            && self.body == target.body
            && self
                .boots
                .zip(target.pad)
                .is_some_and(|(a, b)| super::boarding::ramp_range(a, b) <= 5.)
    }
    fn can_board(self, target: Self) -> bool {
        self.near(target) || self.at_ramp(target)
    }
    fn valid(self) -> bool {
        self.body < BODIES.len()
            && self.site.is_none_or(|i| i < sites::count(self.body))
            && self.samples < 32
            && self.pulse < 512
            && self.spectrum < 512
            && self.orbital < 512
            && self.scan_body.is_none_or(|b| b < 9)
            && self
                .scan_site
                .is_none_or(|i| self.scan_body.is_some_and(|b| i < sites::count(b)))
            && self
                .via
                .is_none_or(|(a, b)| a < BODIES.len() && b < BODIES.len() && a != b)
            && !(self.flight && (self.landed || self.eva || self.busy))
            && (!self.port || (self.flight && self.body < super::PORT_COUNT))
            && self.xyz.iter().all(|x| x.unsigned_abs() <= 2_000_000_000)
    }
    fn near(self, other: Self) -> bool {
        self.in_range(other, 25_000_001.)
    }
    fn in_range(self, other: Self, exclusive_squared_meters: f64) -> bool {
        self.body == other.body
            && self.flight
            && other.flight
            && self
                .xyz
                .into_iter()
                .zip(other.xyz)
                .map(|(a, b)| ((a as f64) - (b as f64)).powi(2))
                .sum::<f64>()
                < exclusive_squared_meters
    }
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Live {
    online: BTreeMap<Id, Report>,
    now: u64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
enum Order {
    Role(u8),
    Science(science::Action),
    Economy(economy::Action),
    Bridge(bridge::Action),
    Atlas(atlas::Action),
}
type Prompt = (String, String, fn(String) -> Order);
struct Card {
    title: String,
    tag: String,
    text: String,
    controls: Vec<(String, String, Order)>,
    destinations: Vec<(usize, usize)>,
    input: Option<Prompt>,
}
impl Card {
    fn new(title: impl Into<String>, tag: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            tag: tag.into(),
            text: text.into(),
            controls: vec![],
            destinations: vec![],
            input: None,
        }
    }
    fn button(mut self, label: impl Into<String>, effect: impl Into<String>, order: Order) -> Self {
        self.controls.push((label.into(), effect.into(), order));
        self
    }
    fn go(mut self, b: usize, i: usize) -> Self {
        self.destinations.push((b, i));
        self
    }
    fn prompt(
        mut self,
        label: impl Into<String>,
        effect: impl Into<String>,
        make: fn(String) -> Order,
    ) -> Self {
        self.input = Some((label.into(), effect.into(), make));
        self
    }
}

impl World {
    fn valid(&self) -> bool {
        self.pilots.contains_key(&1)
            && self.pilots.len() <= CAP
            && self.pilots.iter().all(|(&i, p)| {
                i > 0
                    && i as usize <= CAP
                    && p.role < 4
                    && p.wear <= 100
                    && p.credits <= MAX_CREDITS
                    && clean(&p.name, 16)
            })
            && self.notes.len() <= 48
            && self.notes.iter().all(|n| clean(n, 108))
            && atlas::valid(self)
            && bridge::valid(self)
            && science::valid(self)
            && economy::valid(self)
    }
    fn log(&mut self, actor: Id, message: &str, now: u64) {
        let entry = format!(
            "#{:04}    {}    {:02} {}  /  {}",
            self.rev.saturating_add(1),
            utc_stamp(now),
            actor,
            self.pilots[&actor].name,
            message.replace(['\n', '\r'], " ")
        );
        self.notes.insert(
            0,
            entry
                .trim()
                .chars()
                .filter(|c| !c.is_control())
                .take(108)
                .collect::<String>()
                .trim()
                .to_owned(),
        );
        self.notes.truncate(48);
    }
    fn apply(&mut self, id: Id, live: &Live, order: Order) -> Result<String, String> {
        let r = live.online.get(&id).ok_or("未收到舰位")?;
        if r.busy && !matches!(order, Order::Bridge(bridge::Action::Leave)) {
            return Err("等自动航段、通道和登乘动作结束后再签发".into());
        }
        let result = match order {
            Order::Role(k) if k < 4 => {
                if self.pilots[&id].role != k {
                    self.fleet.dismiss(id);
                }
                self.pilots.get_mut(&id).ok_or("成员已离开")?.role = k;
                Ok(format!("值班 · {}", ROLES[k as usize]))
            }
            Order::Science(a) => science::apply(self, id, live, a),
            Order::Economy(a) => economy::apply(self, id, live, a),
            Order::Bridge(a) => bridge::apply(self, id, live, a),
            Order::Atlas(a) => atlas::apply(self, id, live, a),
            _ => Err("无此工位".into()),
        };
        if result.is_ok() {
            economy::collect(self, id);
        }
        result
    }
}
// UTC from a Unix timestamp. Split into 400-year Gregorian cycles,
// beginning each year in March so leap days occur at the end.
fn utc_stamp(now: u64) -> String {
    let day = now / 86400 + 719468;
    let d = day % 146097;
    let y = (d - d / 1460 + d / 36524 - d / 146096) / 365;
    let ordinal = d - (365 * y + y / 4 - y / 100);
    let m = (5 * ordinal + 2) / 153;
    let year = day / 146097 * 400 + y + u64::from(m >= 10);
    let month = (m + 2) % 12 + 1;
    let date = ordinal - (153 * m + 2) / 5 + 1;
    format!(
        "{year:04}-{month:02}-{date:02}  {:02}:{:02} UTC",
        now / 3600 % 24,
        now / 60 % 60
    )
}
fn clean(s: &str, max: usize) -> bool {
    !s.is_empty() && s.trim() == s && s.chars().count() <= max && !s.chars().any(char::is_control)
}

#[cfg(test)]
pub(super) fn update(s: &mut Squad, pass: &mut Passport, f: &mut Flight) {
    update_at(s, pass, f, Instant::now());
}

// Pose, cabin and control leases share the clock that stamped incoming packets.
pub(super) fn update_at(s: &mut Squad, pass: &mut Passport, f: &mut Flight, now: Instant) {
    if !f.bridge.desk || f.panel != super::Panel::Radio {
        s.office.desk.cancel();
    }
    if f.crew.aboard()
        && (!s.connected()
            || s.office.waiting()
            || s.peer_id().and_then(|conn| s.office.rides(conn)).is_none())
    {
        super::crew::leave(pass, f);
    }
    let guest = s.online() && !s.is_host();
    if (s.online() || f.bridge.desk || s.office.active) && s.office.activate() {
        let r = Report::local(&pass.log, f);
        s.office.local_report(r, &s.name, guest);
        if !s.office.waiting() {
            bridge::tick(s, pass, f, now);
            super::crew::tick(s, pass, f, now);
        }
    }
}

#[cfg(test)]
mod tests;
