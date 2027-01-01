//! The host serializes transactions. No client sends a balance or a world.
//! Accounts survive a new socket, a different callsign and a host restart.
use super::*;
use std::{
    hash::{BuildHasher, RandomState},
    path::PathBuf,
    time::Instant,
};
fn random() -> u64 {
    RandomState::new().hash_one(Instant::now()).max(1)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Ledger {
    version: u16,
    token: u64,
    world_id: u64,
    keys: BTreeMap<u64, Id>,
    world: World,
}
impl Default for Ledger {
    fn default() -> Self {
        let mut world = World::default();
        world.pilots.insert(1, Pilot::new("本舰".into()));
        Self {
            version: 1,
            token: random(),
            world_id: random(),
            keys: default(),
            world,
        }
    }
}
impl Ledger {
    fn valid(&self) -> bool {
        self.version == 1
            && self.token != 0
            && self.world_id != 0
            && self.world.valid()
            && self.keys.len() + 1 == self.world.pilots.len()
            && self.keys.iter().all(|(&key, &id)| {
                key != 0 && key != self.token && id != 1 && self.world.pilots.contains_key(&id)
            })
            && self
                .keys
                .values()
                .copied()
                .collect::<std::collections::BTreeSet<_>>()
                .len()
                == self.keys.len()
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Ticket {
    n: u64,
    w: u64,
    r: u64,
    a: Order,
}
#[derive(Serialize, Deserialize)]
struct Upload {
    p: Report,
    q: Option<Ticket>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Image {
    version: u64,
    world_id: u64,
    world: World,
    me: Id,
    live: Live,
    peers: BTreeMap<Id, Id>,
    ack: Option<(u64, String)>,
}

pub(in crate::voyage) struct Office {
    local: Ledger,
    prepared: bool,
    home: Option<String>,
    path: Option<PathBuf>,
    broken: bool,
    pub(super) active: bool,
    pub(super) desk: desk::Desk,
    pub(in crate::voyage) notice: String,
    local_live: Live,
    version: u64,
    bindings: BTreeMap<Id, Id>,
    ack: BTreeMap<Id, (u64, String)>,
    remote: Option<Image>,
    pending: Option<Ticket>,
    report: Option<Report>,
    pub(super) guest: bool,
}
impl Default for Office {
    fn default() -> Self {
        Self {
            local: default(),
            prepared: false,
            home: None,
            path: None,
            broken: false,
            active: false,
            desk: default(),
            notice: default(),
            local_live: default(),
            version: 1,
            bindings: BTreeMap::from([(1, 1)]),
            ack: default(),
            remote: None,
            pending: None,
            report: None,
            guest: false,
        }
    }
}
impl Office {
    pub fn prepare(&mut self, pass: &Passport) {
        if self.prepared && self.home == pass.home {
            return;
        }
        let path = pass
            .home
            .as_ref()
            .map(|home| super::super::journal::path(home).with_extension("expedition"));

        if self.prepared {
            *self = default();
        }
        self.prepared = true;
        self.home = pass.home.clone();
        self.path = path;
        let Some(file) = &self.path else {
            return;
        };
        match std::fs::read(file) {
            Ok(bytes) if bytes.len() <= 128 * 1024 => {
                if let Ok(l) = serde_json::from_slice::<Ledger>(&bytes)
                    && l.valid()
                {
                    self.local = l;
                    self.local.world.fleet.clear();
                    return;
                }
            }
            Err(e)
                if e.kind() == std::io::ErrorKind::NotFound
                    && !file.with_extension("expedition.bak").exists() =>
            {
                return;
            }
            _ => {}
        }
        self.broken = true;
        self.notice =
            "远征档不可用。原档已保留，请检查 .expedition 与 .expedition.bak。个人航程不受影响。"
                .into();
    }
    fn store(&self, next: &Ledger) -> Result<(), String> {
        if self.broken {
            return Err("远征档需要恢复，未写入".into());
        }
        if !next.valid() {
            return Err("记录未通过一致性检查，操作已撤回".into());
        }
        let data = serde_json::to_vec(next).map_err(|e| e.to_string())?;
        if data.len() > 80 * 1024 {
            return Err("远征记录超过同步容量，未提交".into());
        }
        if let Some(path) = &self.path {
            let io = |_: std::io::Error| "无法保存远征档，本次操作已撤回。请检查磁盘。".to_string();
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir).map_err(io)?;
            }
            match std::fs::read(path) {
                Ok(bytes) => {
                    let previous: Ledger =
                        serde_json::from_slice(&bytes).map_err(|_| "远征档已损坏，未覆盖")?;
                    if !previous.valid()
                        || previous.world_id != self.local.world_id
                        || previous.world.rev != self.local.world.rev
                    {
                        return Err("远征档已改变，未覆盖。请重新加载航程".into());
                    }
                    horizon_server_files::durable::write(
                        &path.with_extension("expedition.bak"),
                        &bytes,
                    )
                    .map_err(io)?;
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound && self.local.world.rev == 0 => {
                }
                Err(e) => return Err(io(e)),
            }
            horizon_server_files::durable::write(path, &data).map_err(io)?;
        }
        Ok(())
    }
    pub(in crate::voyage) fn activate(&mut self) -> bool {
        if self.broken {
            return false;
        }
        if !self.active {
            if self.path.as_ref().is_some_and(|p| !p.exists())
                && let Err(e) = self.store(&self.local)
            {
                self.notice = e;
                return false;
            }
            self.active = true;
        }
        true
    }
    fn commit(&mut self, mut next: Ledger) -> Result<(), String> {
        next.world.rev = next.world.rev.checked_add(1).ok_or("航海簿已满")?;
        self.store(&next)?;
        self.local = next;
        self.version += 1;
        Ok(())
    }
    pub(super) fn view(&self) -> (&World, &Live, Id) {
        if let Some(r) = &self.remote {
            (&r.world, &r.live, r.me)
        } else {
            (&self.local.world, &self.local_live, 1)
        }
    }
    pub(in crate::voyage) fn peers(&self) -> &BTreeMap<Id, Id> {
        self.remote.as_ref().map_or(&self.bindings, |v| &v.peers)
    }
    pub(in crate::voyage) fn party(&self) -> crate::voyage::crew::Party {
        let (w, _, me) = self.view();
        let f = &w.fleet;
        let chief = f.chief(me);
        let conn = |actor| {
            self.peers()
                .iter()
                .find_map(|(&k, &id)| (id == actor).then_some(k))
        };
        crate::voyage::crew::Party {
            open: f.open.contains(&me),
            epochs: self
                .peers()
                .iter()
                .filter_map(|(&link, actor)| Some((link, *f.embarkation.get(actor)?)))
                .collect(),
            captain: if chief != me { conn(chief) } else { None },
            permit: f.permits.get(&chief).copied().unwrap_or_default(),
            delegated: f.delegates.get(&chief) == Some(&me),
            pilot: f.delegates.get(&me).and_then(|&id| conn(id)),
            passengers: f
                .berths
                .iter()
                .filter_map(|(&id, &k)| if k == chief { conn(id) } else { None })
                .collect(),
        }
    }
    /// Convert connection numbers only through the host-issued manifest.
    pub(in crate::voyage) fn open_ramp(&self, conn: Id) -> Option<Id> {
        let (w, _, me) = self.view();
        let actor = *self.peers().get(&conn)?;
        (w.fleet.open.contains(&actor) && !w.fleet.open.contains(&me) && w.fleet.chief(me) == me)
            .then_some(actor)
    }
    pub(in crate::voyage) fn board_ramp(&mut self, actor: Id) {
        self.submit(
            Order::Bridge(bridge::Action::Board(actor)),
            self.view().0.rev,
        );
    }
    pub(in crate::voyage) fn cancel_boarding(&mut self) {
        if self.pending() {
            return;
        }
        self.submit(Order::Bridge(bridge::Action::Leave), self.view().0.rev);
        self.notice = "登舰条件已变化，已请求退回席位。请重新靠近。".into();
    }
    pub fn rides(&self, conn: Id) -> Option<Id> {
        let pairs = self.peers();
        let id = *pairs.get(&conn)?;
        let chief = self.view().0.fleet.chief(id);
        if chief == id {
            return None;
        }
        pairs.iter().find_map(|(&k, &v)| (v == chief).then_some(k))
    }
    pub fn admits(&self, identity: u64) -> bool {
        !self.broken
            && (self.local.world.pilots.len() < CAP || self.local.keys.contains_key(&identity))
    }
    pub fn token(&self) -> u64 {
        self.local.token
    }
    pub fn loaded(&self) -> bool {
        let (w, _, me) = self.view();
        economy::loaded(w, me)
    }
    pub fn disconnect(&mut self) {
        self.local.world.fleet.clear();
        self.remote = None;
        self.bindings = BTreeMap::from([(1, 1)]);
        self.ack.clear();
        self.pending = None;
        self.guest = false;
        self.report = None;
        self.local_live = default();
        self.desk = default();
        self.version += 1;
    }
    pub(in crate::voyage) fn waiting(&self) -> bool {
        self.guest && self.remote.is_none()
    }
    pub(in crate::voyage) fn ticket(&self) -> Option<u64> {
        self.pending.as_ref().map(|t| t.n)
    }
    pub(in crate::voyage) fn pending(&self) -> bool {
        self.pending.is_some()
    }
    fn record(&mut self, id: Id, mut p: Report) {
        p.utc = self.local_live.now;
        let old = self.local_live.online.get(&id).copied();
        if old.is_some_and(|mut o| {
            o.utc = p.utc;
            o == p
        }) {
            return;
        }
        if old.is_some_and(|o| p.scans > o.scans) {
            self.local.world.fleet.consume(id, 1);
        }
        // Private flights taken before joining do not resupply this world.
        if old.is_none() {
            self.local.world.pilots.get_mut(&id).unwrap().distance = p.crossings;
        }
        if let Some((a, b)) = p.via
            && p.body == b
            && !p.busy
            && p.crossings > self.local.world.pilots[&id].distance
        {
            let mut l = self.local.clone();
            let wear = bridge::wear(&l.world, id);
            l.world.fleet.consume(id, 2);
            let pilot = l.world.pilots.get_mut(&id).unwrap();
            pilot.distance = p.crossings;
            pilot.wear = (pilot.wear + wear).min(100);
            economy::crossing(&mut l.world, id, a, b);
            if let Err(e) = self.commit(l) {
                self.notice = e;
                // Never settle the command following this beacon against
                // the departure port. Retry the leg on the next beacon.
                p.busy = true;
                p.port = false;
                p.flight = false;
            }
        }
        self.local_live.online.insert(id, p);
        self.local.world.fleet.safety(&self.local_live);
        self.version += 1;
    }
    pub(in crate::voyage) fn refresh_beacon(&mut self, pass: &Passport, f: &Flight) {
        self.report = Some(Report::local(&pass.log, f));
    }
    pub(super) fn local_report(&mut self, p: Report, name: &str, guest: bool) {
        self.guest = guest;
        self.report = Some(p);
        if guest {
            return;
        }
        if self.local_live.now != p.utc && self.local.world.science.waiting(&self.local_live) > 0 {
            self.version += 1;
        }
        self.local_live.now = p.utc;
        if clean(name, 16) && self.local.world.pilots[&1].name != name {
            self.local.world.pilots.get_mut(&1).unwrap().name = name.into();
            self.version += 1;
        }
        self.record(1, p);
    }
    pub fn remove(&mut self, conn: Id) {
        if conn > 1
            && let Some(actor) = self.bindings.remove(&conn)
        {
            self.ack.remove(&conn);
            self.local_live.online.remove(&actor);
            bridge::purge(&mut self.local.world, actor);
            self.version += 1;
        }
    }
    fn register(&mut self, id: Id, token: u64, name: &str, report: Report) -> Result<Id, String> {
        if id <= 1 || token == 0 || token == self.token() || !clean(name, 16) {
            return Err("身份无效".into());
        }
        if let Some(&actor) = self.bindings.get(&id) {
            return if self.local.keys.get(&token) == Some(&actor) {
                Ok(actor)
            } else {
                Err("身份不符".into())
            };
        }
        let actor = if let Some(&actor) = self.local.keys.get(&token) {
            actor
        } else {
            if self.local.world.pilots.len() >= CAP {
                return Err("远征名册已满".into());
            }
            let actor = self.local.world.pilots.len() as u32 + 1;
            let mut next = self.local.clone();
            next.keys.insert(token, actor);
            let mut p = Pilot::new(name.to_string());
            p.distance = report.crossings;
            next.world.pilots.insert(actor, p);
            self.commit(next)?;
            actor
        };
        if self.bindings.values().any(|v| *v == actor) {
            return Err("此席位仍在线".into());
        }
        self.bindings.insert(id, actor);
        self.local.world.pilots.get_mut(&actor).unwrap().name = name.into();
        self.version += 1;
        Ok(actor)
    }
    fn transact(&mut self, id: Id, t: Ticket) -> String {
        if t.w != self.local.world_id
            || (t.r != self.local.world.rev && !matches!(t.a, Order::Role(_)))
        {
            return "队友已更新记录，未扣款。请复核新报价与条件。".into();
        }
        let mut next = self.local.clone();
        let outcome = next.world.apply(id, &self.local_live, t.a);
        let message = match outcome {
            Ok(x) => x,
            Err(e) => return e,
        };
        next.world.log(id, &message, self.local_live.now);
        match self.commit(next) {
            Ok(()) => message,
            Err(e) => e,
        }
    }
    pub(super) fn submit(&mut self, a: Order, rev: u64) {
        if self.pending.is_some() || self.waiting() || !self.activate() {
            return;
        }
        let w = self
            .remote
            .as_ref()
            .map_or(self.local.world_id, |r| r.world_id);
        let t = Ticket {
            n: random(),
            w,
            r: rev,
            a,
        };
        if self.guest {
            self.pending = Some(t);
            if self.request().is_none() {
                self.pending = None;
                self.notice = "报文过长，请缩短名称".into();
            } else {
                self.notice = "等待房主回执…".into();
            }
        } else {
            self.notice = self.transact(1, t);
        }
    }
    pub fn request(&self) -> Option<Vec<u8>> {
        let mut p = self.report?;
        p.xyz = [0; 3];
        p.boots = None;
        p.pad = None;
        p.utc = 0;
        serde_json::to_vec(&Upload {
            p,
            q: self.pending.clone(),
        })
        .ok()
        .filter(|b| b.len() <= 460)
    }
    pub fn ingest(&mut self, id: Id, token: u64, name: &str, pose: &Pose, bytes: &[u8]) {
        if bytes.len() > 460 || self.broken || self.guest {
            return;
        }
        let Ok(Upload { mut p, q }) = serde_json::from_slice(bytes) else {
            return;
        };
        if !p.valid()
            || p.body != pose.ship.body
            || p.landed != pose.landed
            || p.eva != pose.walker.is_some()
        {
            return;
        }
        p.position(pose.ship, pose.walker);
        p.site = sites::near(pose.walker.unwrap_or(pose.ship));
        p.port &= p.body < crate::voyage::PORT_COUNT
            && pose.ship.altitude >= 1000.
            && pose.ship.altitude - terrain::height(p.body, pose.ship.up) >= 1000.;
        if !self.activate() {
            return;
        }
        let actor = match self.register(id, token, name, p) {
            Ok(a) => a,
            Err(e) => {
                self.notice = e;
                return;
            }
        };
        self.record(actor, p);
        if let Some(t) = q {
            if self.ack.get(&id).is_some_and(|a| a.0 == t.n) {
                return;
            }
            let n = t.n;
            let reply = self.transact(actor, t);
            self.ack.insert(id, (n, reply));
            self.version += 1;
        }
    }
    pub fn revision(&self, id: Id) -> Option<u64> {
        self.bindings.contains_key(&id).then_some(self.version)
    }
    pub fn snapshot(&self, id: Id) -> Option<(u64, Vec<u8>)> {
        let me = *self.bindings.get(&id)?;
        let image = Image {
            version: self.version,
            world_id: self.local.world_id,
            world: self.local.world.clone(),
            me,
            live: self.local_live.clone(),
            peers: self.bindings.clone(),
            ack: self.ack.get(&id).cloned(),
        };
        Some((self.version, serde_json::to_vec(&image).ok()?))
    }
    pub fn install(&mut self, bytes: &[u8]) -> bool {
        if bytes.len() > 96 * 1024 {
            return false;
        }
        let Ok(r) = serde_json::from_slice::<Image>(bytes) else {
            return false;
        };
        if r.me <= 1
            || !r.world.valid()
            || !r.world.pilots.contains_key(&r.me)
            || !r.live.online.contains_key(&r.me)
            || r.peers.len() > 8
            || r.live.online.len() > 8
            || !r
                .live
                .online
                .iter()
                .all(|(id, p)| p.valid() && r.world.pilots.contains_key(id))
            || !r.peers.values().all(|id| r.world.pilots.contains_key(id))
            || self.remote.as_ref().is_some_and(|v| {
                r.world_id != v.world_id
                    || r.me != v.me
                    || r.version <= v.version
                    || r.world.rev < v.world.rev
            })
        {
            return false;
        }
        if let Some((n, text)) = &r.ack
            && self.pending.as_ref().is_some_and(|q| q.n == *n)
        {
            self.pending = None;
            self.notice = text.clone();
        }
        self.guest = true;
        self.remote = Some(r);
        true
    }
    #[cfg(test)]
    pub fn beacon(&mut self, body: usize) {
        self.active = true;
        self.report = Some(Report {
            body,
            flight: true,
            port: true,
            ..default()
        });
    }
    #[cfg(test)]
    pub fn set_role(&mut self, k: u8) {
        self.submit(Order::Role(k), self.view().0.rev);
    }
    #[cfg(test)]
    pub fn me(&self) -> u32 {
        if self.waiting() { 0 } else { self.view().2 }
    }
    #[cfg(test)]
    pub fn my_role(&self) -> Option<u8> {
        self.view().0.pilots.get(&self.me()).map(|p| p.role)
    }
    #[cfg(test)]
    pub fn crew_roles(&self) -> Vec<u8> {
        self.view().0.pilots.values().map(|p| p.role).collect()
    }
}

#[cfg(test)]
impl Office {
    pub fn issue(&mut self, cmd: serde_json::Value) {
        self.submit(serde_json::from_value(cmd).unwrap(), self.view().0.rev);
    }
    pub fn state(&self) -> serde_json::Value {
        serde_json::to_value(self.view().0).unwrap()
    }
    pub fn readout(&mut self, body: usize, scans: u32, guest: bool) {
        let p = Report {
            body,
            flight: true,
            port: true,
            scans,
            orbital: if scans > 0 { 1 << body } else { 0 },
            scan_body: (scans > 0).then_some(body),
            ..default()
        };
        self.local_report(p, "领航", guest);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn receipt_numbers_are_permanent_across_arrivals() {
        assert_eq!(utc_stamp(951782400), "2000-02-29  00:00 UTC");
        let mut o = Office::default();
        let mut r = Report {
            body: 2,
            flight: true,
            ..default()
        };
        o.local_report(r, "白露", false);
        o.set_role(3);
        let saved = o.view().0.notes[0].clone();
        assert!(saved.starts_with("#0001 "));
        r.body = 3;
        r.via = Some((2, 3));
        r.crossings = 1;
        o.local_report(r, "白露", false);
        o.set_role(2);
        assert!(o.view().0.notes[0].starts_with("#0003 "));
        assert_eq!(o.view().0.notes[1], saved);
    }
    #[test]
    fn a_full_archive_admits_only_returning_identities() {
        let mut o = Office::default();
        for n in 2..=CAP as u32 {
            o.local.world.pilots.insert(n, Pilot::new(format!("船{n}")));
            o.local.keys.insert(u64::from(n), n);
        }
        assert!(o.local.valid());
        assert!(o.admits(2));
        assert!(!o.admits(40));
    }
    #[test]
    fn returning_to_an_expedition_does_not_import_private_crossings() {
        let mut o = Office::default();
        let mut r = Report {
            body: 3,
            flight: true,
            via: Some((2, 3)),
            crossings: 15,
            ..default()
        };
        o.local_report(r, "小满", false);
        assert_eq!(o.view().0.pilots[&1].wear, 0);
        r.crossings += 1;
        r.body = 2;
        r.via = Some((3, 2));
        o.local_report(r, "小满", false);
        assert_eq!(o.view().0.pilots[&1].wear, 12);
        o.disconnect();
        r.crossings += 14;
        o.local_report(r, "小满", false);
        assert_eq!(o.view().0.pilots[&1].wear, 12);
    }

    #[test]
    fn failed_arrival_cannot_confirm_an_order_at_the_previous_port() {
        let mut o = Office::default();
        let mut r = Report {
            body: 2,
            flight: true,
            port: true,
            ..default()
        };
        o.local_report(r, "圆", false);
        o.broken = true;
        r.body = 3;
        r.crossings = 1;
        r.via = Some((2, 3));
        o.local_report(r, "圆", false);
        let mut next = o.view().0.clone();
        assert!(next.apply(1, o.view().1, Order::Role(2)).is_err());
        o.broken = false;
        o.local_report(r, "圆", false);
        assert_eq!(o.view().0.pilots[&1].wear, 12);
    }
}
