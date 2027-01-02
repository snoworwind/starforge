//! SOL / Independent operations log. Goals read actual flight evidence. Only
//! explicit orders, new measurements and signed settlements change the ledger.
use super::*;
use serde::{Deserialize, Serialize};
mod agreements;
mod charts;
mod contracts;
pub(super) mod desk;
mod freight;
mod shift_letters;
mod shifts;
use freight::{Freight, Plan};
mod cycles;
mod expeditions;
mod guide;
pub(super) mod instruments;
mod leaves;
mod market;
pub(super) use market::{EXPORT, GOODS, NEED, REFINERY};
pub(super) fn instruments_mask(log: &Journal) -> (u16, u16, u32) {
    let r = &log.ops.instruments;
    let mut result = (0, 0, 0);
    for b in 0..9 {
        if r.signal(b) {
            result.0 |= 1 << b;
        }
        if r.spectrum(b) {
            result.1 |= 1 << b;
        }
        for i in 0..sites::count(b) {
            if r.array(b, i) {
                result.2 |= sites::flag(b, i);
            }
        }
    }
    result
}
mod notebooks;
pub(super) mod timing;
pub(super) use leaves::Original;
use leaves::original;
pub(super) fn loaded(log: &Journal) -> bool {
    log.ops.market.used() > 0
}

/// The renderer switches reference frames halfway through a passage.
/// Use a detached destination ledger for the entire read-only preview.
pub(super) fn projected(log: &Journal, f: &Flight, page: Page) -> Option<Journal> {
    let Course::Passage { from, to, .. } = f.course? else {
        return None;
    };
    if page != Page::Market || from.body == to.body {
        return None;
    }
    let mut next = log.clone();
    next.ship = to;
    arrive(&mut next);
    Some(next)
}

pub(super) fn arrive(log: &mut Journal) {
    market::arrive(log);
}

mod story;
mod terminal;
use contracts::{Job, job};
use guide::guide;
pub(super) use story::COUNT;
use story::{DIAGNOSIS, chapter};
pub(super) use terminal::*;

pub(super) const GUILDS: [&str; 3] = ["测绘院", "冷链社", "互助台"];

struct Project {
    name: &'static str,
    brief: &'static str,
}
const PROJECTS: [Project; 3] = [
    Project {
        name: "测绘阵列",
        brief: "把闲置的天线接成相干阵列，增大有效接收面积。主供电接入时，飞行观测和舱外取样每级节约 0.2 秒。适合连续跑测线。",
    },
    Project {
        name: "低温工坊",
        brief: "为返航的样管分装留样。主供电接入时，每完成一条新的双点剖面，冷链社按每级 30 经费买走一份副样。首点可以提前布设。每处地标只结一次。",
    },
    Project {
        name: "中继站",
        brief: "为探针租用独立下行时隙。不改变无线电传播速度。主供电接入时，每级提高 50% 回传速率，已在途的探针也会受益。合约指定的每站本期手动复测可同时转发，每级加 5 CR，交付时结算。同单同站只认第一次。",
    },
];
const COST: [u32; 3] = [100, 240, 420];
pub(super) const BASELINE: f64 = 60.;

struct Chapter {
    title: &'static str,
    sender: &'static str,
    brief: &'static str,
    result: &'static str,
    goals: &'static [Goal],
    pay: u32,
    options: &'static [Decision],
}
struct Decision {
    label: &'static str,
    effect: &'static str,
    reply: &'static str,
    guild: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Goal {
    Orbit(usize),
    Site(usize, usize),
    Transect(usize, usize),
    Revisit(usize, usize),
    Filed(usize),
    Sealed(usize),
    Build(usize),
    Repeat(usize),
    // Manifest entries below always follow the matching field goals.
    SealSites(usize, &'static [usize]),
    SealProfile(usize, usize),
    FileRepeat(usize),
    Signal(usize),
    Spectrum(usize),
    Array(usize, usize),
    Supply(usize),
    Port(usize),
}
use Goal::*;

impl Goal {
    fn label(self) -> String {
        match self {
            Signal(b) => format!("{} · 脉冲星定向", BODIES[b].name),
            Spectrum(b) => format!("{} · 谱线校准", BODIES[b].name),
            Array(b, i) => format!("{} · {} · 三点测线", BODIES[b].name, sites::get(b, i).label),
            Supply(b) => format!("{}港 · 在商贸页出售一批货物", BODIES[b].name),
            Port(b) => format!("{}港 · 轨道交接", BODIES[b].name),
            Orbit(b) => format!("{} · 轨道观测", BODIES[b].name),
            Repeat(b) => format!("{} · 本期手动复测", BODIES[b].name),
            Revisit(b, i) => format!(
                "{} · {} · 本期地标复采",
                BODIES[b].name,
                sites::get(b, i).label
            ),
            Site(b, i) | Transect(b, i) => format!(
                "{} · {} · {}",
                BODIES[b].name,
                sites::get(b, i).label,
                if matches!(self, Site(..)) {
                    "地标取样"
                } else {
                    "双点剖面 ≥ 60 m"
                }
            ),
            Filed(b) => format!("{} · 货舱封存观测", BODIES[b].name),
            Sealed(b) => format!("{} · 货舱封存样本", BODIES[b].name),
            SealSites(b, indices) => format!(
                "{} · 货舱封存{}处指定地标样本",
                BODIES[b].name,
                indices.len()
            ),
            SealProfile(b, i) => format!(
                "{} · 货舱封存{}双点剖面",
                BODIES[b].name,
                sites::get(b, i).label
            ),
            FileRepeat(b) => format!("{} · 货舱封存本期复测", BODIES[b].name),
            Build(i) => format!("经营 · 建设{}", PROJECTS[i].name),
        }
    }
    fn target(self) -> Option<(usize, usize)> {
        match self {
            Site(b, i) | Transect(b, i) | Revisit(b, i) | Array(b, i) => Some((b, i)),
            Orbit(b) | Repeat(b) | Filed(b) | Sealed(b) | Signal(b) | Spectrum(b) | Supply(b)
            | Port(b) => Some((b, 0)),
            Build(_) | SealSites(..) | SealProfile(..) | FileRepeat(_) => None,
        }
    }
    fn waypoint(self, log: &Journal) -> Option<(usize, usize)> {
        match self {
            Filed(b) if log.orbital & (1 << b) != 0 => None,
            Sealed(b) if log.samples & (1 << b) != 0 => None,
            _ => self.target(),
        }
    }
    // Plot the orbital reading above its follow-up field site. Otherwise an
    // orbital survey would often be followed by a second jump on the same body.
    fn route_goal(self, log: &Journal, focus: Focus) -> Self {
        if let Supply(b) = self {
            return Port(market::stop(log, b).port());
        }
        let (Orbit(target) | Repeat(target)) = self else {
            return self;
        };
        let (goals, fresh): (&[Goal], Batch) = match focus {
            Focus::Contract(g) => (&log.ops.order(g).goals, log.ops.orders[g].fresh),
            Focus::Book(i) => {
                let book = &log.ops.books[i];
                if book.step >= cycles::LEN {
                    return self;
                }
                (book.page(i, book.step).goals, default())
            }
            _ => return self,
        };
        goals
            .iter()
            .copied()
            .find(|&goal| {
                matches!(goal,Site(b,_) | Transect(b,_) | Revisit(b,_) | Array(b,_) if b==target)
                    && !goal.met(log, fresh)
            })
            .unwrap_or(self)
    }
    fn met(self, log: &Journal, fresh: Batch) -> bool {
        match self {
            Signal(b) => log.ops.instruments.signal(b),
            Spectrum(b) => log.ops.instruments.spectrum(b),
            Array(b, i) => log.ops.instruments.array(b, i),
            Supply(b) => log.ops.market.delivered(b),
            Port(b) => market::at_port(log, b),
            Orbit(b) => log.orbital & (1 << b) != 0,
            Revisit(b, i) => fresh.sites & sites::flag(b, i) != 0,
            Site(b, i) => log.sites & sites::flag(b, i) != 0,
            Transect(b, i) => log.ops.profiles & sites::flag(b, i) != 0,
            Filed(b) => log.cabin.observations & (1 << b) != 0,
            Sealed(b) => log.cabin.specimens & (1 << b) != 0,
            Build(i) => log.ops.level[i] > 0,
            Repeat(b) => fresh.measured & (1 << b) != 0,
            FileRepeat(b) => fresh.filed & (1 << b) != 0,
            SealSites(b, indices) => indices
                .iter()
                .all(|&i| log.ops.sealed_sites & sites::flag(b, i) != 0),
            SealProfile(b, i) => log.ops.sealed_profiles & sites::flag(b, i) != 0,
        }
    }
}

#[derive(Default, Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub(super) enum Focus {
    #[default]
    Story,
    Contract(usize),
    Book(usize),
    Port(usize),
    Field(usize),
    Freight,
    Off,
}

// A signature starts a new batch. A VAULT visit seals exactly the
// measurements available at that point, independently for each client.
#[derive(Default, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Batch {
    measured: u16,
    filed: u16,
    sites: u32,
}
impl Batch {
    fn valid(self, log: &Journal) -> bool {
        self.sites & !log.sites == 0
            && self.measured & !(log.orbital as u16) == 0
            && self.filed & !(self.measured & log.cabin.observations as u16) == 0
    }
}

#[derive(Default, Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Order {
    #[serde(default)]
    round: Option<u32>,
    #[serde(default)]
    chosen: Option<u8>,
    delivered: u32,
    quote: Option<u32>,
    relay: u32,
    fresh: Batch,
}

#[derive(Default, Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Operations {
    pub step: usize,
    #[serde(default)]
    pub reports: u64,
    #[serde(default)]
    pub briefed: bool,
    #[serde(default)]
    pub camps: Vec<Position>,
    choices: u16,
    pub receipt: bool,
    retry: bool,
    fresh: Batch,
    pub credits: u32,
    pub rep: [u32; 3],
    orders: [Order; 3],
    focus: Focus,
    freight: Freight,
    level: [u8; 3],
    online: Option<usize>,
    // Flag numbers, including Corsica at 15, never depend on display order.
    bases: [Option<Position>; sites::TOTAL],
    profiles: u32,
    sealed_sites: u32,
    sealed_profiles: u32,
    #[serde(default)]
    books: [expeditions::Book; cycles::TITLES.len()],
    #[serde(default)]
    market: market::Market,
    #[serde(default)]
    instruments: instruments::Records,
}

impl Operations {
    pub(super) fn pause_tracking(&mut self) {
        self.focus = Focus::Off;
    }

    fn pending_readings(&self) -> u16 {
        let mut pending = 0;
        for (g, o) in self.orders.iter().enumerate() {
            let readings = o.fresh.measured & !o.fresh.filed;
            if readings != 0 {
                for &goal in &job(g, o.assignment(g)).goals {
                    if let FileRepeat(b) = goal {
                        pending |= readings & (1 << b);
                    }
                }
            }
        }
        pending
    }
    fn pending_sites(&self, sites: u32) -> u32 {
        (sites & !self.sealed_sites) | (self.profiles & !self.sealed_profiles)
    }
    pub(super) fn file_observations(&mut self) -> u32 {
        let mut records = 0;
        for batch in
            std::iter::once(&mut self.fresh).chain(self.orders.iter_mut().map(|o| &mut o.fresh))
        {
            records |= batch.measured & !batch.filed;
            batch.filed = batch.measured;
        }
        records.count_ones()
    }
    pub(super) fn seal_samples(&mut self, sites: u32) -> u32 {
        let updated = self.pending_sites(sites);
        self.sealed_sites = sites;
        self.sealed_profiles = self.profiles;
        updated.count_ones()
    }
    pub(super) fn valid(&self, log: &Journal) -> bool {
        if !frontier::valid(&self.camps)
            || self.reports & !log.orbital != 0
            || self.step > COUNT
            || (self.receipt && self.step == 0)
            || (self.retry && (self.step != DIAGNOSIS || self.receipt))
            || self.choices >> self.step != 0
            || self.level.iter().any(|&v| v as usize > COST.len())
            || self
                .online
                .is_some_and(|g| self.level.get(g).is_none_or(|&v| v == 0))
            || self.profiles & !log.sites != 0
            || self.sealed_sites & !log.sites != 0
            || self.sealed_profiles & !(self.profiles & self.sealed_sites) != 0
            || (0..5).any(|b| {
                log.cabin.specimens & (1 << b) == 0
                    && (0..sites::count(b)).any(|i| self.sealed_sites & sites::flag(b, i) != 0)
            })
            || !self.fresh.valid(log)
            || self.orders.iter().enumerate().any(|(g, o)| {
                !o.valid_schedule(g)
                    || !o.fresh.valid(log)
                    || o.quote
                        .is_some_and(|pay| pay < self.order(g).pay || pay > self.quote(g))
                    || o.relay > o.fresh.measured.count_ones() * 5 * u32::from(self.level[2])
                    || (o.quote.is_none() && o.fresh != Batch::default())
            })
            || !self.focus.allowed(self)
            || !self.market.valid(log)
            || !self.instruments.valid(log)
            || !self.books.iter().enumerate().all(|(n, b)| b.valid(log, n))
        {
            return false;
        }
        if !self.freight.valid(log) {
            return false;
        }
        for i in 0..self.step {
            let pick = self.pick(i);
            let c = chapter(i, self.choices);
            if pick >= c.options.len()
                || (i == DIAGNOSIS && pick != 0)
                || c.goals.iter().any(|&g| {
                    !g.met(
                        log,
                        Batch {
                            measured: log.orbital as u16,
                            filed: log.cabin.observations as u16,
                            sites: log.sites,
                        },
                    )
                })
            {
                return false;
            }
        }
        for (n, base) in self.bases.iter().enumerate() {
            if let Some(p) = base {
                if !p.valid()
                    || log.sites & (1 << n) == 0
                    || !sites::near(*p).is_some_and(|i| sites::flag(p.body, i) == 1 << n)
                {
                    return false;
                }
            } else if self.profiles & (1 << n) != 0 {
                return false;
            }
        }
        true
    }
    fn pick(&self, i: usize) -> usize {
        usize::from((self.choices >> i) & 1)
    }
    fn chapter(&self) -> Chapter {
        chapter(self.step, self.choices)
    }
    fn order(&self, g: usize) -> &'static Job {
        job(g, self.orders[g].assignment(g))
    }
    fn power(&self, g: usize) -> u8 {
        if self.online == Some(g) {
            self.level[g]
        } else {
            0
        }
    }
    pub(super) fn scan_time(&self) -> f32 {
        1.6 - 0.2 * f32::from(self.power(0))
    }
    pub(super) fn probe_rate(&self) -> f32 {
        1. + 0.5 * f32::from(self.power(2))
    }
    fn policy(&self) -> Option<usize> {
        (self.step == COUNT)
            .then(|| chapter(COUNT - 1, self.choices).options[self.pick(COUNT - 1)].guild)
    }
    fn quote(&self, g: usize) -> u32 {
        // Terms are locked at signature. Reputation affects future work.
        self.quote_for(g, self.order(g))
    }
    fn quote_for(&self, g: usize, job: &Job) -> u32 {
        self.freight.premium(&job.goals)
            + self.partner_pay(g, &job.goals)
            + job.pay
                * (100
                    + 4 * self.rep[g].min(10)
                    + 10 * u32::from(self.level[g])
                    + 20 * u32::from(self.policy() == Some(g)))
                / 100
    }
    fn credit(&mut self, g: usize, pay: u32) {
        self.rep[g] = self.rep[g].saturating_add(1);
        self.credits = self.credits.saturating_add(pay);
    }
    fn baseline(&self, b: usize, i: usize, p: Position) -> Option<f64> {
        let first = (*self
            .bases
            .get(sites::flag(b, i).trailing_zeros() as usize)?)?;
        // Ground track, independent of slopes, pad levelling or suit height.
        Some(first.up.distance(p.up) * first.radius())
    }
}

fn missing(log: &Journal, goals: &[Goal], fresh: Batch) -> Option<Goal> {
    goals.iter().copied().find(|g| !g.met(log, fresh))
}
// Picking a route is separate from deciding whether a contract is done.
// Prefer the place under the player's boots, or an observation possible
// from the current orbit. Never pull a sealing step ahead of its source.
fn next_stop(log: &Journal, goals: &[Goal], fresh: Batch) -> Option<Goal> {
    if goals.len() < 2 {
        return missing(log, goals, fresh);
    }
    let here = log.eye();
    goals
        .iter()
        .copied()
        .filter(|g| !g.met(log, fresh))
        .min_by_key(|g| match *g {
            Site(b, i) | Transect(b, i) | Revisit(b, i) | Array(b, i) if b == here.body => {
                if sites::near(here) == Some(i) {
                    if log.ground() { 0 } else { 1 }
                } else {
                    2
                }
            }
            Supply(b) if market::stop(log, b).port() != here.body => 4,
            Orbit(b) | Repeat(b) | Filed(b) | Signal(b) | Spectrum(b) | Supply(b)
                if b == here.body && g.waypoint(log).is_some() =>
            {
                if log.ground() {
                    1
                } else {
                    0
                }
            }
            _ => 3,
        })
}

fn current(log: &Journal, focus: Focus) -> Option<Goal> {
    let ops = &log.ops;
    match focus {
        Focus::Story if ops.step < COUNT && !ops.receipt => {
            missing(log, ops.chapter().goals, ops.fresh)
        }
        Focus::Freight if ops.unlocked() && ops.freight.order(ops.freight.count()) => next_stop(
            log,
            ops.freight.plan.shipment(ops.freight.count()).goals,
            default(),
        ),
        Focus::Book(i) => ops.books.get(i)?.goal(log, i),
        Focus::Field(n) => expeditions::objective(n).filter(|g| !g.met(log, default())),
        Focus::Port(b) if b < crate::voyage::PORT_COUNT && !market::at_port(log, b) => {
            Some(Port(b))
        }
        Focus::Contract(g) => {
            let order = ops.orders.get(g)?;
            order.quote?;
            next_stop(log, &ops.order(g).goals, order.fresh)
        }
        _ => None,
    }
}

/// VAULT counts pending field locations, including a second sample taken
/// after the first was sealed. An off-site sample still gets a body entry.
pub(super) fn pending_files(log: &Journal) -> u32 {
    let readings = (log.orbital & !log.cabin.observations) | u64::from(log.ops.pending_readings());
    let sites = log.ops.pending_sites(log.sites);
    let mut other = log.samples & !log.cabin.specimens;
    for b in 0..5 {
        if (0..sites::count(b)).any(|i| sites & sites::flag(b, i) != 0) {
            other &= !(1 << b);
        }
    }
    readings.count_ones() + sites.count_ones() + other.count_ones()
}

pub(super) fn chart_observation(log: &Journal, b: usize) -> &'static str {
    if u64::from(log.ops.pending_readings()) & (1 << b) != 0 {
        "复测待封"
    } else if log.cabin.observations & (1 << b) != 0 {
        "已归档"
    } else {
        "观测待封"
    }
}
pub(super) fn chart_sample(log: &Journal, b: usize, i: usize) -> &'static str {
    let bit = sites::flag(b, i);
    if bit == 0 {
        return if log.cabin.specimens & (1 << b) != 0 {
            "已归档"
        } else if log.samples & (1 << b) != 0 {
            "样本待封"
        } else {
            "未收录"
        };
    }
    if log.sites & bit == 0 {
        "未收录"
    } else if log.ops.pending_sites(log.sites) & bit == 0 {
        "已归档"
    } else if log.ops.profiles & bit != 0 {
        "剖面待封"
    } else {
        "样本待封"
    }
}

/// The chart and the flight strip refer to the same measured baseline.
pub(super) fn field_log(log: &Journal, b: usize, i: usize) -> &'static str {
    let bit = sites::flag(b, i);
    if bit == 0 {
        return "自由考察";
    }
    if log.ops.profiles & bit != 0 {
        "剖面 2/2"
    } else if log.ops.bases[bit.trailing_zeros() as usize].is_some() {
        "剖面 1/2"
    } else {
        "剖面 0/2"
    }
}

pub(super) fn deck_pin(log: &Journal) -> Option<Vec2> {
    let g = current(log, log.ops.focus)?;
    match g {
        Filed(_) | Sealed(_) | SealSites(..) | SealProfile(..) | FileRepeat(_)
            if g.waypoint(log).is_none() =>
        {
            Some(rooms::Station::Archive.face().0)
        }
        Transect(b, i) | Site(b, i) | Revisit(b, i) | Array(b, i)
            if log.ground() && log.ship.body == b && sites::near(log.ship) == Some(i) =>
        {
            Some(boarding::deck::OUTER)
        }
        Sealed(b) if log.ground() && log.ship.body == b => Some(boarding::deck::OUTER),
        _ if guide::probe_station(log, g) => Some(rooms::Station::ProbeBay.face().0),
        Orbit(b) | Filed(b) if log.cabin.probe().is_some_and(|(body, _)| body == b) => None,
        Build(_) => None,
        _ => Some(boarding::deck::INNER),
    }
}

pub(super) fn field_marker(log: &Journal) -> Option<(Position, bool)> {
    let p = log.walker?;
    if log.mode != Mode::Walk || boarding::inside(log) {
        return None;
    }
    let i = sites::near(p)?;
    let flag = sites::flag(p.body, i);
    if log.ops.profiles & flag != 0 {
        return None;
    }
    let first = (*log.ops.bases.get(flag.trailing_zeros() as usize)?)?;
    Some((
        first,
        current(log, log.ops.focus) == Some(Transect(p.body, i)),
    ))
}

/// Called once per completed manual scan, never by a passing probe, menu,
/// rendezvous, or time skip. Fresh data can serve all *already signed* orders.
pub(super) fn scan(log: &mut Journal) -> String {
    let new = log.record();
    if log.ship.body >= PORT_COUNT {
        let what = if log.mode == Mode::Walk {
            "地表样本"
        } else {
            "轨道观测"
        };
        return format!(
            "{} · {what}{}",
            BODIES[log.ship.body].name,
            if new { "已记录" } else { "已复核" }
        );
    }
    let site = if log.mode == Mode::Walk {
        sites::near(log.eye())
    } else {
        None
    };
    log.track
        .observe(log.ship.body, site, log.mode == Mode::Walk);
    let b = log.ship.body;
    let ops = &mut log.ops;
    if log.mode == Mode::Flight {
        if !ops.receipt && ops.step < COUNT && ops.chapter().goals.contains(&Repeat(b)) {
            ops.fresh.measured |= 1 << b;
        }
        let relay = 5 * u32::from(ops.power(2));
        let mut extra = 0;
        for (g, o) in ops.orders.iter_mut().enumerate() {
            if o.quote.is_some()
                && o.fresh.measured & (1 << b) == 0
                && job(g, o.assignment(g)).goals.contains(&Repeat(b))
            {
                o.fresh.measured |= 1 << b;
                o.relay += relay;
                extra += relay;
            }
        }
        if extra > 0 {
            return format!(
                "{}复测已转发   /   合约交付时另付 {extra} CR",
                BODIES[b].name
            );
        }
    } else if let Some(p) = log.walker
        && let Some(i) = sites::near(p)
    {
        let flag = sites::flag(b, i);
        let mut retested = false;
        for (g, o) in ops.orders.iter_mut().enumerate() {
            if o.quote.is_some()
                && o.fresh.sites & flag == 0
                && job(g, o.assignment(g)).goals.contains(&Revisit(b, i))
            {
                o.fresh.sites |= flag;
                retested = true;
            }
        }
        let label = sites::get(b, i).label;
        if ops.profiles & flag == 0 {
            let Some(d) = ops.baseline(b, i, p) else {
                ops.bases[flag.trailing_zeros() as usize] = Some(p);
                if retested {
                    return format!("{label}本期复采已登记   /   另记剖面首点");
                }
                return format!(
                    "{}  ·  首样已定位，走出 60 m 可再按 R 做剖面",
                    sites::get(b, i).label
                );
            };
            if d < BASELINE {
                if retested {
                    return format!("{label}本期复采已登记   /   另做剖面需间距 60 m");
                }
                return format!(
                    "距首样 {:.1} m  ·  再走 {} m 后松开重按 R",
                    (d * 10.).floor() / 10.,
                    (BASELINE - d).ceil()
                );
            }
            ops.profiles |= flag;
            let pay = 30 * u32::from(ops.power(1));
            ops.credits = ops.credits.saturating_add(pay);
            let bonus = if pay > 0 {
                format!("   /   副样 +{pay}")
            } else {
                String::new()
            };
            if retested {
                return format!("{label}本期复采已登记   /   剖面完成 {d:.1} m{bonus}");
            }
            return format!("双点剖面完成   /   基线 {d:.1} m{bonus}");
        }
        if retested {
            return format!("{label}本期复采已登记   /   该地剖面已完成");
        }
    }
    format!(
        "{}   /   {}",
        if new { "新记录" } else { "复测" },
        BODIES[b].name
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Command {
    Decide(usize, usize),
    Bind(usize, usize, usize),
    Next(usize, usize),
    Trade(market::Trade),
    Report(usize),
    Continue(usize),
    Sign(usize, u32),
    Shift(usize, u32, u8),
    Deliver(usize, u32),
    Cancel(usize, u32),
    Invest(usize, u8),
    Connect(usize),
    Track(Focus),
    Mark(Focus),
    Return(Focus),
    Open(Page),
    View(Page, usize),
    OpenFreight,
    Compare(usize, Plan),
    Ship(usize, Plan),
    Read(usize),
}

fn transact(log: &mut Journal, cmd: Command) -> Option<String> {
    use self::Command::*;
    let ops = &log.ops;
    match cmd {
        Bind(i, s, p) => expeditions::sign(log, i, s, p),
        Next(i, s) => expeditions::read(log, i, s),
        Trade(t) => market::apply(log, t),
        Report(b)
            if b == log.ship.body
                && log.sim.stage == dynamics::Stage::Docked
                && desk::report(log).1 == Some(cmd) =>
        {
            log.ops.credits = ops.credits.checked_add(40)?;
            log.ops.reports |= 1 << b;
            Some("本站首测入档   ·   +40 CR".into())
        }
        Decide(s, pick) if s == ops.step && s < COUNT && !ops.receipt => {
            let c = ops.chapter();
            let d = c.options.get(pick)?;
            if missing(log, c.goals, ops.fresh).is_some() {
                return None;
            }
            let ops = &mut log.ops;
            if s == DIAGNOSIS && pick == 1 {
                ops.retry = true;
                return Some(String::new());
            }
            ops.choices |= (pick as u16) << s;
            ops.credit(d.guild, c.pay);
            ops.step += 1;
            ops.fresh = default();
            ops.retry = false;
            ops.receipt = true;
            ops.focus = Focus::Story;
            Some(String::new())
        }
        Continue(s) if s == ops.step && ops.receipt => {
            log.ops.receipt = false;
            log.ops.focus = if s == COUNT { Focus::Off } else { Focus::Story };
            Some(String::new())
        }
        Sign(g, n) | Shift(g, n, _)
            if ops
                .orders
                .get(g)
                .is_some_and(|o| o.delivered == n && o.quote.is_none()) =>
        {
            if let Shift(_, _, slot) = cmd {
                if !ops.orders[g].offered(g, slot) {
                    return None;
                }
                log.ops.orders[g].chosen = Some(slot);
            }
            let pay = log.ops.quote(g);
            log.ops.orders[g].quote = Some(pay);
            log.ops.focus = Focus::Contract(g);
            Some(format!("签约成功   /   报价锁定 {pay}   ·   已跟踪"))
        }
        Deliver(g, n) | Cancel(g, n)
            if ops
                .orders
                .get(g)
                .is_some_and(|o| o.delivered == n && o.quote.is_some()) =>
        {
            let order = ops.orders[g];
            let mut note = "已撤销   ·   观测与样本保留，本单复测清零".into();
            if matches!(cmd, Deliver(..)) {
                let j = ops.order(g);
                if missing(log, &j.goals, order.fresh).is_some() {
                    return None;
                }
                let pay = order.quote? + order.relay;
                note = format!("{}   /   +{pay}   ·   声望 +1", j.title);
                log.ops.orders[g].finish(g)?;
                log.ops.credit(g, pay);
            }
            log.ops.orders[g].chosen = None;
            log.ops.orders[g].fresh = default();
            log.ops.orders[g].relay = 0;
            log.ops.orders[g].quote = None;
            if log.ops.focus == Focus::Contract(g) {
                log.ops.focus = if log.ops.step == COUNT && !log.ops.receipt {
                    Focus::Off
                } else {
                    Focus::Story
                };
            }
            Some(note)
        }
        Invest(g, lv) if ops.level.get(g) == Some(&lv) => {
            let cost = *COST.get(lv as usize)?;
            log.ops.credits = ops.credits.checked_sub(cost)?;
            log.ops.level[g] += 1;
            log.ops.online = Some(g);
            Some(format!(
                "{}   /   已接入主供电   ·   支出 {cost}",
                PROJECTS[g].name
            ))
        }
        Connect(g) if ops.level.get(g).is_some_and(|&lv| lv > 0) => {
            log.ops.online = Some(g);
            Some(format!("主供电已切至{}", PROJECTS[g].name))
        }
        Compare(n, plan) if ops.unlocked() && ops.freight.order(n) => {
            log.ops.freight.plan = plan;
            log.ops.focus = Focus::Freight;
            Some(String::new())
        }
        Ship(n, plan) => freight::authorize(log, n, plan),
        Read(n) if ops.freight.receipt && ops.freight.count() == n => {
            log.ops.freight.receipt = false;
            log.ops.focus = if log.ops.freight.finished() {
                Focus::Off
            } else {
                Focus::Freight
            };
            Some(String::new())
        }
        Track(focus) | Mark(focus) | Return(focus) => {
            if !focus.allowed(ops) {
                return None;
            }
            if !matches!(cmd, Mark(Focus::Port(_)))
                || matches!(ops.focus, Focus::Off | Focus::Port(_))
            {
                log.ops.focus = focus;
            }
            Some(String::new())
        }
        _ => None,
    }
}

/// Do not checkpoint transient ship/walker transforms. A failed durable write
/// rolls back the whole transaction, including the tracking pin and reply.
pub(super) fn execute(pass: &mut Passport, f: &mut Flight, cmd: Command) -> bool {
    if f.crew.aboard() {
        f.notify("请先回到个人飞船，再办理私人业务");
        return false;
    }
    if f.course.is_some() || f.boarding.busy() {
        f.notify("请先关闭终端，等航段或登乘动作结束后再操作");
        return false;
    }
    if let Command::View(page, index) = cmd {
        if index >= rows(&pass.log, page).len() {
            return false;
        }
        f.desk.select(page, index);
        f.notice.clear();
        f.notice_time = 0.;
        return true;
    }
    if matches!(cmd, Command::Open(_) | Command::OpenFreight) {
        if let Command::Open(page) = cmd {
            f.desk.switch(&pass.log, page);
        } else if pass.log.ops.unlocked() {
            f.desk.select(Page::Projects, 3);
        } else {
            return false;
        }
        f.notice.clear();
        f.notice_time = 0.;
        return true;
    }
    let route = if let Command::Mark(which) = cmd {
        let Some(dest) = current(&pass.log, which)
            .and_then(|g| g.route_goal(&pass.log, which).waypoint(&pass.log))
        else {
            return false;
        };
        Some(dest)
    } else {
        None
    };
    let previous = pass.log.ops.clone();
    let Some(message) = transact(&mut pass.log, cmd) else {
        f.notify("条件未满足，请核对目标与可用经费");
        return false;
    };
    if !f.save_chart(pass, false, route.or_else(|| f.plotted())) {
        pass.log.ops = previous;
        f.notify("写入失败，本次操作已撤回。请检查磁盘后重新操作");
        return false;
    }
    f.notice.clear();
    f.notice_time = 0.;
    if !message.is_empty() {
        f.notify(message);
    }
    if let Command::Shift(g, ..) = cmd {
        f.desk.select(Page::Contracts, g);
    }
    if matches!(cmd, Command::Return(_)) {
        f.hidden = false;
        f.panel = Panel::None;
    }
    if let Some((body, i)) = route {
        f.plot((body, i));
        f.hidden = false;
        f.inspecting = false;
        f.panel = Panel::None;
        f.notify(format!(
            "已标记   /   {}   ·   {}",
            BODIES[body].name,
            sites::get(body, i).label
        ));
    }
    true
}

#[cfg(test)]
mod tests;
pub(super) fn cargo_kg(log: &Journal) -> f64 {
    log.ops.market.used() as f64 * 1000.
}
