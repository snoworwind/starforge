//! A time-of-arrival investigation. Pilots retrieve *archived* coincidences.
//! Their current scans verify the site, never the time of the old burst.
//! No client submits its own arrival times, route, reward or pilot ID.
use super::*;
mod archive;
mod baseline;
mod darkroom;
mod panel;
use archive::{Case, dossier};
use baseline::Plate;

const VOLUME: u32 = 8;
const BACK_ISSUES: usize = 8;
const ANALYSIS: u32 = 45;
const CLOCK: u32 = 10;
const LETTER: [&str; 3] = ["甲", "乙", "丙"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Task {
    Orbit(usize),
    Pulse(usize),
    Hydrogen(usize),
    Field(usize, usize),
    Array(usize, usize),
}
impl Task {
    fn body(self) -> usize {
        match self {
            Self::Orbit(b)
            | Self::Pulse(b)
            | Self::Hydrogen(b)
            | Self::Field(b, _)
            | Self::Array(b, _) => b,
        }
    }
    fn site(self) -> Option<usize> {
        match self {
            Self::Field(_, i) | Self::Array(_, i) => Some(i),
            _ => None,
        }
    }
    fn pay(self) -> u32 {
        match self {
            Self::Orbit(_) => 65,
            Self::Pulse(_) | Self::Hydrogen(_) => 80,
            Self::Field(..) => 105,
            Self::Array(..) => 145,
        }
    }
    // Recheck both where the pilot is now and where the last *new*
    // measurement came from. A probe or an old local atlas won't do.
    fn check(self, r: &Report, since: u32) -> Result<(), &'static str> {
        let b = self.body();
        let bit = 1 << b;
        if r.body != b {
            return Err("请先前往指定天体，再在当地提交。");
        }
        if let Some(i) = self.site() {
            if !r.eva || r.site != Some(i) {
                return Err("请降落并离舰，在指定地标内取样和提交。");
            }
            if r.sites & sites::flag(b, i) == 0 || r.samples & bit == 0 {
                return Err("在指定地标长按 R，采一份地表样。");
            }
        } else {
            if !r.flight || !r.port {
                return Err("请返回驾驶座，结束自动航段，在离地至少 1 千米处提交。");
            }
            if r.orbital & bit == 0 {
                return Err("在驾驶座长按 R 做轨道观测。");
            }
        }
        if r.scans <= since || r.scan_body != Some(b) || r.scan_site != self.site() {
            return Err("认领后须在本站长按一次 R。等读数传回后提交，若换过航程可交还再领。");
        }
        match self {
            Self::Pulse(_) if r.pulse & bit == 0 => Err("本站还缺 V 脉冲定向。"),
            Self::Hydrogen(_) if r.spectrum & bit == 0 => Err("本站还缺 V 谱线校准。"),
            Self::Array(_, i) if r.arrays & sites::flag(b, i) == 0 => Err("本站还缺 V 三点测线。"),
            _ => Ok(()),
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Slot {
    pilot: Id,
    since: u32,
    filed: bool,
    clock: Id,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    round: u32,
    route: u8,
    choice: u8,
    observers: [Id; 3],
    clocks: [Id; 3],
    analyst: Id,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub(in crate::voyage) struct State {
    round: u32,
    slots: [Slot; 3],
    analyst: Id,
    votes: BTreeMap<Id, u8>,
    #[serde(default)]
    first_vote: u64,
    #[serde(default)]
    aligned: bool,
    // Retain the whole narrative, then a sliding shelf of recent surveys.
    book: Vec<Entry>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(in crate::voyage) enum Action {
    Claim(u8),
    Release(u8),
    File(u8),
    Correct(u8, i64),
    Align(i64),
    Locate(u8),
    Vote(u8),
    Seal,
}

impl State {
    pub(super) fn waiting(&self, live: &Live) -> u64 {
        if self.votes.is_empty()
            || live.online.keys().all(|id| self.votes.contains_key(id))
            || live.now < self.first_vote
        {
            return 0;
        }
        60u64.saturating_sub(live.now - self.first_vote)
    }
    fn aligned(&self, n: usize) -> bool {
        self.aligned || self.slots[..n].iter().all(|v| v.clock != 0)
    }
    fn route(&self) -> u8 {
        self.book.last().map_or(0, |e| e.choice)
    }
    fn case(&self) -> Case {
        dossier(self.round, self.route())
    }
    fn complete(&self, n: usize) -> bool {
        self.slots[..n].iter().all(|s| s.filed)
    }
    fn remaining(&self) -> u32 {
        ANALYSIS - CLOCK * self.slots.iter().filter(|s| s.clock != 0).count() as u32
    }
    fn tally(&self) -> [usize; 2] {
        let second = self.votes.values().filter(|&&v| v == 1).count();
        [self.votes.len() - second, second]
    }
    fn outcome(&self) -> Option<u8> {
        let [a, b] = self.tally();
        if a == b {
            // The first successful reduction has priority on a tie. If
            // that pilot abstained, use the lowest voting roster number.
            self.votes
                .get(&self.analyst)
                .or_else(|| self.votes.values().next())
                .copied()
        } else {
            Some(u8::from(b > a))
        }
    }
}

pub(in crate::voyage) fn valid(w: &World) -> bool {
    let s = &w.science;
    let known = |id| id != 0 && w.pilots.contains_key(&id);
    let n = s.case().stations.len();
    let first = s.round.saturating_sub(BACK_ISSUES as u32).max(VOLUME);
    if s.book.len() != (s.round.min(VOLUME) + s.round.saturating_sub(first)) as usize {
        return false;
    }
    for (i, e) in s.book.iter().enumerate() {
        let expected = if i < VOLUME as usize {
            i as u32
        } else {
            first + (i as u32 - VOLUME)
        };
        if e.round != expected
            || e.route > 1
            || e.choice > 1
            || !known(e.analyst)
            || (i == 0 && e.route != 0)
            || (i > 0 && e.round == s.book[i - 1].round + 1 && s.book[i - 1].choice != e.route)
        {
            return false;
        }
        let count = dossier(e.round, e.route).stations.len();
        if !e.observers[..count].iter().all(|&id| known(id))
            || e.observers[count..].iter().any(|&id| id != 0)
            || e.clocks[..count].iter().any(|&id| id != 0 && !known(id))
            || e.clocks[count..].iter().any(|&id| id != 0)
        {
            return false;
        }
    }
    (!s.aligned || s.complete(n))
        && s.slots.iter().enumerate().all(|(i, &v)| {
            v == Slot::default()
                || (i < n
                    && known(v.pilot)
                    && (!v.filed || v.since == 0)
                    && (v.clock == 0 || v.filed && known(v.clock)))
        })
        && (s.analyst == 0 && s.votes.is_empty()
            || known(s.analyst)
                && s.complete(n)
                && s.votes.iter().all(|(&id, &choice)| known(id) && choice < 2))
}

fn awards(case: &Case, e: &Entry) -> BTreeMap<Id, u32> {
    let mut money = BTreeMap::from([(e.analyst, ANALYSIS)]);
    for (task, id) in case.stations.iter().zip(e.observers) {
        *money.entry(id).or_default() += task.pay();
    }
    for clock in e.clocks.into_iter().filter(|&id| id != 0) {
        *money.entry(e.analyst).or_default() -= CLOCK;
        *money.entry(clock).or_default() += CLOCK;
    }
    money
}

pub(in crate::voyage) fn apply(
    w: &mut World,
    id: Id,
    live: &Live,
    a: Action,
) -> Result<String, String> {
    let r = live
        .online
        .get(&id)
        .filter(|_| id != 0 && w.pilots.contains_key(&id))
        .ok_or("请先加入远征。")?;
    let s = &mut w.science;
    let case = s.case();
    let station = |i: u8| {
        let i = usize::from(i);
        case.stations
            .get(i)
            .map(|&task| (i, task))
            .ok_or("本期没有这个台站。")
    };
    match a {
        Action::Claim(i) => {
            let (i, t) = station(i)?;
            let slot = &mut s.slots[i];
            if slot.filed || live.online.contains_key(&slot.pilot) {
                return Err("台站已有值守人或已交卷，请另选一站。".into());
            }
            *slot = Slot {
                pilot: id,
                since: r.scans,
                filed: false,
                clock: 0,
            };
            Ok(format!(
                "接手{}站 · {}。请到现场长按 R。",
                LETTER[i],
                BODIES[t.body()].name
            ))
        }
        Action::Release(i) => {
            let (i, _) = station(i)?;
            let slot = &mut s.slots[i];
            if slot.filed || (slot.pilot != id && (id != 1 || slot.pilot == 0)) {
                return Err("只有值守人或房主能交还尚未录入的台站。".into());
            }
            *slot = Slot::default();
            Ok(format!("交还{}站，其他人可接手。", LETTER[i]))
        }
        Action::File(i) => {
            let (i, t) = station(i)?;
            let slot = &mut s.slots[i];
            if slot.pilot != id || slot.filed {
                return Err("请先认领尚未录入的台站。".into());
            }
            t.check(r, slot.since)?;
            slot.filed = true;
            slot.since = 0;
            Ok(format!(
                "交回{}站 · {}底片，签发时结 {} CR。",
                LETTER[i],
                BODIES[t.body()].name,
                t.pay()
            ))
        }
        Action::Correct(i, ms) => {
            let (i, _) = station(i)?;
            let slot = &mut s.slots[i];
            if s.analyst != 0 || !slot.filed || slot.clock != 0 {
                return Err("请在交回底片后、定位前校时。每站只署名一次。".into());
            }
            let p = Plate::new(s.round, &case);
            if ms != p.corrected(i) {
                return Err(
                    "未对齐。用表读数减钟差，负的钟差要加回。输入秒数，保留到毫秒。".into(),
                );
            }
            slot.clock = id;
            Ok(format!(
                "核准{}站到时 {}，签发时分得 {CLOCK} CR。",
                LETTER[i],
                baseline::seconds(ms)
            ))
        }
        Action::Align(delay) => {
            let n = case.stations.len();
            if !s.complete(n) || s.analyst != 0 || s.aligned(n) {
                return Err("需收齐底片，已对时的阵列无需重复提交。".into());
            }
            let plate = Plate::new(s.round, &case);
            if delay != plate.corrected(n - 1) - plate.corrected(0) {
                return Err(format!(
                    "时差不合。两站各自先减去钟差，再用{}减甲，保留三位小数。",
                    LETTER[n - 1]
                ));
            }
            s.aligned = true;
            Ok("到时差已核准。阵列收到两处候选方向的预测。".into())
        }
        Action::Locate(pick) => {
            if s.analyst != 0 || !s.complete(case.stations.len()) {
                return Err("请收齐本期各站底片，已定位的底片无需重算。".into());
            }
            if !s.aligned(case.stations.len()) {
                return Err("请先在阵列提交时差，或为每一站校时。".into());
            }
            if pick > 1 || Plate::new(s.round, &case).answer != pick {
                return Err(
                    "该方向与到时不合。各站先扣钟差，再减甲站。三站时尤其要查丙减甲。可重试。"
                        .into(),
                );
            }
            s.analyst = id;
            Ok(format!("复原《{}》来向，开放表决。", case.title))
        }
        Action::Vote(choice) => {
            if s.analyst == 0 || choice > 1 || s.votes.get(&id) == Some(&choice) {
                return Err("定位后可投票或改选另一方案。".into());
            }
            if s.votes.is_empty() {
                s.first_vote = live.now;
            }
            s.votes.insert(id, choice);
            Ok(format!("提议「{}」。", case.options[choice as usize].label))
        }
        Action::Seal => {
            if !s.votes.contains_key(&id) {
                return Err("请先投票，再与伙伴商定签发时间。".into());
            }
            let remaining = s.waiting(live);
            if remaining > 0 {
                return Err(format!("等在线队员投齐，或再等 {remaining} 秒。"));
            }
            let choice = s.outcome().ok_or("请先投票。")?;
            let next = s.round.checked_add(1).ok_or("已达底片编号上限。")?;
            let e = Entry {
                round: s.round,
                route: s.route(),
                choice,
                observers: s.slots.map(|v| v.pilot),
                clocks: s.slots.map(|v| v.clock),
                analyst: s.analyst,
            };
            let payments = awards(&case, &e);
            for (&pid, &sum) in &payments {
                let pilot = w.pilots.get_mut(&pid).ok_or("找不到贡献人。")?;
                pilot.credits = pilot.credits.checked_add(sum).ok_or("贡献人余额已满。")?;
            }
            if s.book.len() == VOLUME as usize + BACK_ISSUES {
                s.book.remove(VOLUME as usize);
            }
            s.book.push(e);
            s.round = next;
            s.votes.clear();
            s.first_vote = 0;
            s.aligned = false;
            s.analyst = 0;
            s.slots = default();
            Ok(format!(
                "签发《{}》· {}。{} CR 已按署名入账，回信见联合调查。",
                case.title,
                case.options[choice as usize].label,
                payments.values().sum::<u32>()
            ))
        }
    }
}

pub(in crate::voyage) fn summary(w: &World, id: Id) -> String {
    let s = &w.science;
    let case = s.case();
    let n = case.stations.len();
    let progress = if s.analyst != 0 {
        if s.votes.contains_key(&id) {
            "待签发".into()
        } else {
            "请表决".into()
        }
    } else if s.complete(n) {
        "待定位".into()
    } else {
        format!("底片 {}/{}", s.slots.iter().filter(|x| x.filed).count(), n)
    };
    format!("《{}》 · {progress}", case.title)
}

pub(in crate::voyage) fn cards(w: &World, id: Id, live: &Live) -> Vec<Card> {
    panel::cards(w, id, live)
}

#[cfg(test)]
mod tests;
