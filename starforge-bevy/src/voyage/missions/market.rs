//! Physical freight. Only a completed interplanetary crossing advances the
//! order books. The preview and the journal transaction use the same fill.
use super::*;
mod panel;
mod routing;
pub(super) use panel::{along, rows, sheet};
pub(super) use routing::stop;

const PORTS: usize = crate::voyage::PORT_COUNT;
pub(in crate::voyage) const GOODS: [&str; 5] = ["净水", "合金坯", "惰性气", "冷却剂", "密封芯"];
const ITEMS: usize = GOODS.len();
pub(in crate::voyage) const EXPORT: [usize; PORTS] = [1, 2, 0, 1, 0, 2, 0, 2, 1];
pub(in crate::voyage) const NEED: [usize; PORTS] = [0, 1, 2, 0, 2, 1, 1, 0, 2];
pub(in crate::voyage) const REFINERY: [usize; PORTS] = [3, 4, 4, 3, 4, 3, 4, 4, 3];
const HOLD_COST: [u32; 3] = [160, 350, 620];
const PORT_COST: [u32; 3] = [70, 170, 320];
const QUOTA: u8 = 6;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Market {
    // For exports pressure means taken from stock, for imports filled demand.
    pressure: [[u8; ITEMS]; PORTS],
    stages: [u8; PORTS],
    supplied: [u32; PORTS],
    hold: u8,
    cargo: [u8; ITEMS],
    // Total paid for each stack including components and processing fees.
    basis: [u32; ITEMS],
    turnover: u64,
    outlay: u64,
    legs: u64,
    revision: u64,
    relief: bool,
}

impl Market {
    pub(super) fn valid(&self, log: &Journal) -> bool {
        if self.revision == self.legs {
            return *self
                == Self {
                    revision: self.revision,
                    legs: self.legs,
                    ..default()
                };
        }
        for (i, min_fee) in [(3, 2), (4, 10)] {
            if self.cargo[i] > 0
                && (usize::from(log.ops.level[1]) < i - 2
                    || self.basis[i] < min_fee * u32::from(self.cargo[i]))
            {
                return false;
            }
        }
        let supplied = self.supplied.iter().map(|&n| u64::from(n)).sum::<u64>();
        let invested = |costs: &[u32], level: u8| {
            costs
                .iter()
                .take(usize::from(level))
                .map(|&n| u64::from(n))
                .sum::<u64>()
        };
        let stations = self
            .stages
            .iter()
            .map(|&n| invested(&PORT_COST, n))
            .sum::<u64>();
        let in_transit = self.basis.iter().map(|&n| u64::from(n)).sum::<u64>();
        self.hold <= 3
            && self.stages.iter().all(|&n| n <= 3)
            && self.cargo.iter().map(|&n| u16::from(n)).sum::<u16>() <= u16::from(self.capacity())
            && self
                .basis
                .iter()
                .zip(self.cargo)
                .all(|(&cost, n)| cost <= u32::from(n) * 256)
            && self.pressure.iter().enumerate().all(|(b, p)| {
                let imports = p
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| *i != EXPORT[b])
                    .map(|(_, &n)| u32::from(n))
                    .sum::<u32>();
                (log.visits & (1 << b) != 0 || (self.supplied[b] == 0 && p[EXPORT[b]] == 0))
                    && imports <= self.supplied[b]
                    && p.iter().enumerate().all(|(i, &n)| n <= self.limit(b, i))
                    && (self.stages[b] == 0 || self.delivered(b))
            })
            && self.revision >= self.legs
            && self.outlay >= invested(&HOLD_COST, self.hold) + stations + in_transit
            && (supplied * 2..=supplied * 168).contains(&self.turnover)
    }
    pub(super) fn delivered(&self, b: usize) -> bool {
        self.supplied.get(b).is_some_and(|&n| n != 0)
    }
    pub(super) fn summary(&self) -> String {
        format!(
            "货舱 {}/{} 箱   ·   已供货 {}/9 港",
            self.used(),
            self.capacity(),
            self.supplied.iter().filter(|&&n| n != 0).count()
        )
    }
    pub(super) fn used(&self) -> u8 {
        self.cargo.iter().sum()
    }
    fn capacity(&self) -> u8 {
        6 + self.hold * 3
    }
    fn limit(&self, b: usize, i: usize) -> u8 {
        QUOTA + if EXPORT[b] == i { self.stages[b] } else { 0 }
    }
    fn available(&self, b: usize, i: usize) -> u8 {
        self.limit(b, i) - self.pressure[b][i]
    }
    fn cross(&mut self) {
        self.revision = self.revision.saturating_add(1);
        self.legs = self.legs.saturating_add(1);
        self.relief = false;
        for p in self.pressure.iter_mut().flatten() {
            *p = p.saturating_sub(1);
        }
    }
    fn unload(&mut self, i: usize, n: u8) -> Option<u32> {
        let left = self.cargo[i].checked_sub(n)?;
        let cost = self.basis[i] * u32::from(n) / u32::from(self.cargo[i]);
        self.basis[i] -= cost;
        self.cargo[i] = left;
        Some(cost)
    }
}

pub(super) fn at_port(log: &Journal, b: usize) -> bool {
    log.ship.body == b
        && b < PORTS
        && log.mode == Mode::Flight
        && log.ship.altitude - terrain::height(b, log.ship.up) >= 1000.
}

// The flight controller calls this once at the end of a cross-body leg.
pub(super) fn arrive(log: &mut Journal) {
    log.ops.market.cross();
}

fn depot(o: &Operations, b: usize) -> Option<Plan> {
    [3, 4, 2]
        .iter()
        .position(|&id| id == b)
        .and_then(|n| o.freight.records[n])
}

// Market maker sells only the local speciality. No circular buyback, even
// after a change in price, grid power, development or seed-bank policy.
fn unit(o: &Operations, m: &Market, b: usize, i: usize, offset: u8) -> u32 {
    let depth = u32::from(m.pressure[b][i] + offset);
    let cycle = ((m.legs % 7) as usize + b * 3 + i * 5) as u32 % 7;
    if i == EXPORT[b] {
        return [9, 13, 11][i] + cycle + 4 * depth
            - Plan::DISCOUNT * u32::from(depot(o, b) == Some(Plan::Bulk));
    }
    let peak = i == NEED[b] || i == REFINERY[b];
    [22, 26, 24, 74, 132][i]
        + 12 * u32::from(peak)
        + cycle * 2
        + 2 * u32::from(m.stages[b])
        + o.return_rate(b, i)
        + Plan::BONUS * u32::from(i >= 3 && depot(o, b) == Some(Plan::Reserve))
        - 4 * depth
}

fn total(o: &Operations, m: &Market, b: usize, i: usize, n: u8) -> u32 {
    (0..n).map(|offset| unit(o, m, b, i, offset)).sum()
}

fn materials(i: usize) -> [usize; 2] {
    if i == 3 { [0, 2] } else { [3, 1] }
}

fn fee(o: &Operations, i: usize) -> u32 {
    (if i == 3 { 8 } else { 14 }) - 2 * u32::from(o.power(1))
}

fn requirement(m: &Market, b: usize) -> Option<(usize, u8, u32)> {
    let stage = usize::from(m.stages[b]);
    let cost = *PORT_COST.get(stage)?;
    Some(([NEED[b], 3, 4][stage], 2, cost))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Buy(u8),
    Relief,
    Sell(usize, u8),
    Process(usize),
    Expand,
    Build,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::voyage) struct Trade {
    body: usize,
    revision: u64,
    action: Action,
    amount: u32,
}

struct Fill {
    trade: Trade,
    next: Market,
    balance: u32,
    note: String,
}

// Simulate against a private copy. Costs, caps, supply and ingredients
// either change together or not at all, including at integer boundaries.
fn fill(log: &Journal, action: Action) -> Result<Fill, &'static str> {
    let b = log.ship.body;
    if !at_port(log, b) {
        return Err("需在本星飞行，离地至少 1 千米");
    }
    let o = &log.ops;
    let mut m = o.market.clone();
    let revision = m.revision;
    let overflow = "账簿已满";
    m.revision = revision.checked_add(1).ok_or(overflow)?;
    let (amount, note) = match action {
        Action::Buy(_) | Action::Relief => {
            let i = EXPORT[b];
            let n = if let Action::Buy(n) = action { n } else { 1 };
            if n == 0 || n > m.available(b, i) {
                return Err("库存不足，跨星抵达后补货");
            }
            if n > m.capacity() - m.used() {
                return Err("货舱不足，先卸货或扩舱");
            }
            let mut cost = total(o, &m, b, i, n);
            if action == Action::Relief {
                if m.used() != 0 || o.credits >= cost || m.relief {
                    return Err("限空舱且经费不足一箱，每航段一次");
                }
                m.relief = true;
                cost = 0;
            }
            m.pressure[b][i] += n;
            m.cargo[i] += n;
            m.basis[i] += cost;
            (
                cost,
                format!(
                    "装入{} {n} 箱   ·   支出 {cost} CR   ·   余 {} CR",
                    GOODS[i],
                    o.credits.checked_sub(cost).ok_or("经费不足")?
                ),
            )
        }
        Action::Sell(i, n) => {
            if i >= ITEMS || i == EXPORT[b] || n == 0 {
                return Err("本港不收本地特产");
            }
            if n > m.available(b, i) {
                return Err("本港本批需求已满");
            }
            let revenue = total(o, &m, b, i, n);
            let cost = m.unload(i, n).ok_or("货舱中数量不足")?;
            m.pressure[b][i] += n;
            m.supplied[b] = m.supplied[b].checked_add(u32::from(n)).ok_or(overflow)?;
            (
                revenue,
                format!(
                    "售出{} {n} 箱   ·   收入 {revenue} CR   ·   毛利 {:+} CR",
                    GOODS[i],
                    i64::from(revenue) - i64::from(cost)
                ),
            )
        }
        Action::Process(i @ (3 | 4)) => {
            let level = (i - 2) as u8;
            if o.level[1] < level {
                return Err("先在经营页升级低温工坊");
            }
            let [x, y] = materials(i);
            let cost = fee(o, i);
            let a = m.unload(x, 1).ok_or("原料不足，查看配方")?;
            let c = m.unload(y, 1).ok_or("原料不足，查看配方")?;
            m.cargo[i] += 1;
            m.basis[i] += a + c + cost;
            (
                cost,
                format!("制成{} 1 箱   ·   加工费 {cost} CR", GOODS[i]),
            )
        }
        Action::Process(_) => return Err("配方无效"),
        Action::Expand => {
            let cost = *HOLD_COST.get(m.hold as usize).ok_or("货舱已满级")?;
            m.hold += 1;
            (
                cost,
                format!("货舱扩至 {} 箱   ·   支出 {cost} CR", m.capacity()),
            )
        }
        Action::Build => {
            let (i, n, cost) = requirement(&m, b).ok_or("本站已满级")?;
            if !m.delivered(b) {
                return Err("需先向本港售货一次");
            }
            m.unload(i, n).ok_or("建材不足，需实际运抵")?;
            m.stages[b] += 1;
            (
                cost,
                format!(
                    "{}站升至 {} 级   ·   用去{} {n} 箱及 {cost} CR",
                    BODIES[b].name, m.stages[b], GOODS[i]
                ),
            )
        }
    };
    let balance = if matches!(action, Action::Sell(..)) {
        m.turnover = m.turnover.checked_add(u64::from(amount)).ok_or(overflow)?;
        o.credits.checked_add(amount).ok_or("经费将超出上限")?
    } else {
        m.outlay = m.outlay.checked_add(u64::from(amount)).ok_or(overflow)?;
        o.credits.checked_sub(amount).ok_or("经费不足")?
    };
    Ok(Fill {
        trade: Trade {
            body: b,
            revision,
            action,
            amount,
        },
        next: m,
        balance,
        note,
    })
}

pub(super) fn apply(log: &mut Journal, trade: Trade) -> Option<String> {
    let out = fill(log, trade.action).ok()?;
    if trade != out.trade {
        return None;
    }
    log.ops.credits = out.balance;
    log.ops.market = out.next;
    Some(out.note)
}

#[cfg(test)]
mod tests;

#[cfg(test)]
pub(super) fn testify(log: &mut Journal, b: usize) {
    log.visits |= 1 << b;
    log.ops.market.supplied[b] += 1;
    log.ops.market.turnover += 25;
    log.ops.market.revision += 1;
}

pub(super) fn counter(log: &Journal, key: usize) -> (String, Option<Command>) {
    let b = log.ship.body;
    if b >= PORTS || key >= ITEMS {
        return ("本站不在商贸网内".into(), None);
    }
    let i = panel::order(b)[key];
    let action = if key == 0 {
        Action::Buy(1)
    } else {
        Action::Sell(i, 1)
    };
    let label = format!(
        "{}   {} {} × 1",
        key + 1,
        if key == 0 { "购买" } else { "出售" },
        GOODS[i]
    );
    match fill(log, action) {
        Ok(out) => (
            format!("{label}     {} CR", out.trade.amount),
            Some(Command::Trade(out.trade)),
        ),
        Err(reason) => (format!("{label}     {reason}"), None),
    }
}
