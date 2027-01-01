//! Freight belongs to this expedition. The solo journal contributes the port
//! catalogue only. In particular it is never a source of cash or cargo.
use super::*;
use missions::{EXPORT, GOODS, NEED, REFINERY};
mod panel;
pub(in crate::voyage) use panel::cards;

const PORTS: usize = crate::voyage::PORT_COUNT;
const ITEMS: usize = GOODS.len();
const UPGRADE: [u32; 3] = [160, 350, 620];
const STAKE: [u32; 3] = [35, 85, 160];
const SERVICE: u8 = 18;
const MAX_ASK: u32 = 999;
const LISTINGS: usize = 2;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::voyage) struct State {
    ports: [Port; PORTS],
    holds: BTreeMap<Id, Hold>,
    offers: Vec<Offer>,
    serial: u64,
    legs: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Port {
    // For the export, units taken. For imports, units delivered.
    used: [u8; ITEMS],
    // Two equal stakes commission one module. A pending stake earns
    // nothing until the second delivery makes the module operational.
    owners: Vec<Id>,
    service: u8,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Hold {
    body: usize,
    cargo: [u8; ITEMS],
    basis: [u32; ITEMS],
    tier: u8,
    relief: bool,
    dividends: u64,
    #[serde(default)]
    pending: u64,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Offer {
    serial: u64,
    seller: Id,
    body: usize,
    item: usize,
    n: u8,
    unit: u32,
    basis: u32,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::voyage) enum Action {
    Trade {
        body: usize,
        item: usize,
        n: u8,
        total: u32,
    },
    Relief,
    Refine(usize),
    Expand,
    Invest(u8),
    Maintain,
    Post {
        item: usize,
        n: u8,
        unit: u32,
    },
    Take(u64),
    Recall(u64),
}

impl Hold {
    fn used(self) -> u8 {
        self.cargo.iter().sum()
    }

    fn capacity(self) -> u8 {
        6 + self.tier * 3
    }

    fn load(&mut self, item: usize, n: u8, cost: u32) -> Result<(), String> {
        if n > self.capacity() - self.used() {
            return Err("联营舱位不足，先卸货或扩舱".into());
        }
        self.cargo[item] += n;
        self.basis[item] += cost;
        Ok(())
    }

    fn unload(&mut self, item: usize, n: u8) -> Result<u32, String> {
        let count = self.cargo[item];
        if n == 0 || count < n {
            return Err(format!("联营货舱缺少{}，需 {n} 箱", GOODS[item]));
        }
        let cost = self.basis[item] * u32::from(n) / u32::from(count);
        self.cargo[item] -= n;
        self.basis[item] -= cost;
        Ok(cost)
    }
}

impl Port {
    fn level(&self) -> usize {
        self.owners.len() / 2
    }

    fn next(&self, b: usize) -> Option<(usize, u32)> {
        let stage = self.level();
        STAKE.get(stage).map(|&cost| ([NEED[b], 3, 4][stage], cost))
    }

    fn limit(&self, b: usize, item: usize) -> u8 {
        let extra = if EXPORT[b] == item {
            self.level() as u8
        } else {
            0
        };
        6 + extra
    }

    fn free(&self, b: usize, item: usize) -> u8 {
        self.limit(b, item) - self.used[item]
    }

    fn reset_one(&mut self) {
        for n in &mut self.used {
            *n = n.saturating_sub(1);
        }
    }

    // Identical quote for the helm, the next-stop forecast and the fill.
    // Service can run out in the middle of the lot.
    fn quote(&self, b: usize, item: usize, n: u8, legs: u64) -> Option<u32> {
        if item >= ITEMS || n == 0 || n > self.free(b, item) {
            return None;
        }
        let cycle = ((legs % 7) as usize + 3 * b + 5 * item) as u32 % 7;
        let premium = item == NEED[b] || item == REFINERY[b];
        Some(
            (0..n)
                .map(|offset| {
                    let pressure = 4 * u32::from(self.used[item] + offset);
                    if item == EXPORT[b] {
                        [9, 13, 11][item] + cycle + pressure
                    } else {
                        let bonus = if offset < self.service {
                            2 * self.level() as u32
                        } else {
                            0
                        };
                        [22, 26, 24, 74, 132][item] + 12 * u32::from(premium) + cycle * 2 + bonus
                            - pressure
                    }
                })
                .sum(),
        )
    }

    fn recipe(&self, item: usize) -> Option<([usize; 2], u32)> {
        let discount = if self.service > 0 {
            self.level() as u32 * 2
        } else {
            0
        };
        match item {
            3 => Some(([0, 2], 10 - discount)),
            4 => Some(([3, 1], 16 - discount)),
            _ => None,
        }
    }
}

pub(in crate::voyage) fn loaded(w: &World, id: Id) -> bool {
    w.economy.holds.get(&id).is_some_and(|h| h.used() != 0)
}

// The flight layer reports a *completed* leg. A reconnect, a new reference
// frame during a jump or a rendezvous cannot move a cargo manifest.
pub(in crate::voyage) fn crossing(w: &mut World, id: Id, from: usize, to: usize) {
    if from == to || from >= PORTS || to >= PORTS || !w.pilots.contains_key(&id) {
        return;
    }
    let state = &mut w.economy;
    if let Some(h) = state.holds.get_mut(&id) {
        if h.used() != 0 && h.body != from {
            return;
        }
        h.body = to;
        h.relief = false;
    }
    state.legs = state.legs.saturating_add(1);
    for p in &mut state.ports {
        p.reset_one();
    }
}

pub(in crate::voyage) fn supply(w: &mut World, id: Id, body: usize) -> Result<String, String> {
    let err = "需在现场携带至少一箱净水、惰性气或合金坯";
    let h = w
        .economy
        .holds
        .get_mut(&id)
        .filter(|h| h.body == body)
        .ok_or(err)?;
    let item = [0, 2, 1].into_iter().find(|&i| h.cargo[i] > 0).ok_or(err)?;
    h.unload(item, 1)?;
    Ok(GOODS[item].into())
}

// Maximum basis for a crate acquired on the exchange or manufactured
// entirely from the most expensive intermediate goods, including fees.
fn sound_cost(i: usize, n: u8, basis: u32) -> bool {
    let limit = [
        MAX_ASK,
        MAX_ASK,
        MAX_ASK,
        2 * MAX_ASK + 10,
        3 * MAX_ASK + 26,
    ];
    basis <= limit[i] * u32::from(n)
}

pub(in crate::voyage) fn valid(w: &World) -> bool {
    let s = &w.economy;
    let member = |id: &Id| *id != 0 && w.pilots.contains_key(id);
    s.holds.iter().all(|(id, h)| {
        member(id)
            && h.pending <= h.dividends
            && h.body < PORTS
            && usize::from(h.tier) <= UPGRADE.len()
            && h.cargo.iter().map(|&n| u16::from(n)).sum::<u16>() <= u16::from(h.capacity())
            && h.cargo
                .iter()
                .enumerate()
                .all(|(i, &n)| sound_cost(i, n, h.basis[i]))
            && s.offers.iter().filter(|o| o.seller == *id).count() <= LISTINGS
    }) && s.ports.iter().enumerate().all(|(b, p)| {
        p.owners.len() <= STAKE.len() * 2
            && p.owners.iter().all(|id| s.holds.contains_key(id))
            && p.service <= SERVICE
            && (p.level() != 0 || p.service == 0)
            && p.used.iter().enumerate().all(|(i, &n)| n <= p.limit(b, i))
    }) && s.offers.len() <= LISTINGS * s.holds.len()
        && s.offers
            .windows(2)
            .all(|pair| pair[0].serial < pair[1].serial)
        && s.offers.iter().all(|o| {
            (1..=s.serial).contains(&o.serial)
                && o.body < PORTS
                && o.item < ITEMS
                && (1..=MAX_ASK).contains(&o.unit)
                && s.holds
                    .get(&o.seller)
                    .is_some_and(|h| (1..=h.capacity()).contains(&o.n))
                && sound_cost(o.item, o.n, o.basis)
        })
}

fn debit(w: &mut World, id: Id, amount: u32) -> Result<(), String> {
    let p = w.pilots.get_mut(&id).ok_or("未登记的船员")?;
    p.credits = p.credits.checked_sub(amount).ok_or("远征经费不足")?;
    Ok(())
}

fn credit(w: &mut World, id: Id, amount: u32) -> Result<(), String> {
    let p = w.pilots.get_mut(&id).ok_or("未登记的收款人")?;
    p.credits = p
        .credits
        .checked_add(amount)
        .filter(|&n| n <= MAX_CREDITS)
        .ok_or("收款账户已满")?;
    Ok(())
}

pub(super) fn collect(w: &mut World, id: Id) {
    if let Some(h) = w.economy.holds.get_mut(&id)
        && h.pending > 0
        && let Some(p) = w.pilots.get_mut(&id)
    {
        let paid = h.pending.min(u64::from(MAX_CREDITS - p.credits));
        p.credits += paid as u32;
        h.pending -= paid;
    }
}

fn settle(w: &mut World, b: usize, n: u8) -> Result<u32, String> {
    let port = &mut w.economy.ports[b];
    let served = port.service.min(n);
    port.service -= served;
    let per_share = u32::from(served) * 2;
    let owners = port.owners[..port.level() * 2].to_vec();
    for &owner in &owners {
        let paid = per_share.min(MAX_CREDITS - w.pilots[&owner].credits);
        credit(w, owner, paid)?;
        let h = w.economy.holds.entry(owner).or_default();
        h.pending = h
            .pending
            .checked_add(u64::from(per_share - paid))
            .ok_or("待领分红已满")?;
        h.dividends = h
            .dividends
            .checked_add(u64::from(per_share))
            .ok_or("分红记录已满")?;
    }
    Ok(per_share * owners.len() as u32)
}

// The caller stages and validates a copy of the whole World, so a failed
// second transfer can never commit just the debit or release the escrow.
pub(in crate::voyage) fn apply(
    w: &mut World,
    id: Id,
    live: &Live,
    a: Action,
) -> Result<String, String> {
    let report = live.online.get(&id).ok_or("请先接入编队")?;
    let b = report.body;
    if b >= PORTS || !report.port || !w.pilots.contains_key(&id) {
        return Err("请在本星离地至少 1 千米的交接区办理".into());
    }
    let mut hold = w.economy.holds.get(&id).copied().unwrap_or_default();
    if hold.used() != 0 && hold.body != b {
        return Err(format!("货舱留在{}，请先返航取货", BODIES[hold.body].name));
    }
    hold.body = b;
    let state = &mut w.economy;
    let port = &state.ports[b];
    let name = BODIES[b].name;
    let mut sold = 0;
    let mut note = match a {
        Action::Trade {
            body,
            item,
            n,
            total,
        } => {
            if b != body {
                return Err("已离开报价港，请重查本港行情".into());
            }
            let amount = port
                .quote(b, item, n, state.legs)
                .ok_or("库存或需求不足，请重查报价")?;
            if total != amount {
                return Err("报价已更新，请确认最新金额".into());
            }
            let good = GOODS[item];
            let receipt = if item == EXPORT[b] {
                hold.load(item, n, amount)?;
                debit(w, id, amount)?;
                format!("{name}装入{good} {n} 箱，支出 {amount} CR")
            } else {
                let cost = hold.unload(item, n)?;
                credit(w, id, amount)?;
                sold = n;
                let profit = i64::from(amount) - i64::from(cost);
                format!("{name}售出{good} {n} 箱，收入 {amount} CR，毛利 {profit:+}")
            };
            w.economy.ports[b].used[item] += n;
            receipt
        }
        Action::Relief => {
            let item = EXPORT[b];
            let price = port.quote(b, item, 1, state.legs).ok_or("特产已售罄")?;
            if hold.used() > 0
                || hold.relief
                || w.pilots[&id].credits >= price
                || state.offers.iter().any(|o| o.seller == id)
            {
                return Err("需空舱、无挂牌且买不起本地首箱，每航段一次".into());
            }
            hold.relief = true;
            hold.load(item, 1, 0)?;
            state.ports[b].used[item] += 1;
            format!("{name}领取周转货物，{}一箱", GOODS[item])
        }
        Action::Refine(item) => {
            let ([x, y], fee) = port.recipe(item).ok_or("没有此加工配方")?;
            let cost = hold.unload(x, 1)? + hold.unload(y, 1)? + fee;
            hold.load(item, 1, cost)?;
            debit(w, id, fee)?;
            format!("{name}制成{}一箱，加工费 {fee} CR", GOODS[item])
        }
        Action::Expand => {
            let fee = *UPGRADE
                .get(usize::from(hold.tier))
                .ok_or("联营货舱已满级")?;
            debit(w, id, fee)?;
            hold.tier += 1;
            format!("联营货舱扩至 {} 箱，支出 {fee} CR", hold.capacity())
        }
        Action::Invest(slot) => {
            let (item, cost) = port.next(b).ok_or("基地已完工")?;
            if port.owners.len() != usize::from(slot) {
                return Err("建设进度已更新".into());
            }
            hold.unload(item, 1)?;
            debit(w, id, cost)?;
            let p = &mut w.economy.ports[b];
            p.owners.push(id);
            if p.owners.len().is_multiple_of(2) {
                p.service = SERVICE;
            }
            format!(
                "{name}基地参股，交{}一箱及 {cost} CR，已投 {}/6 份",
                GOODS[item],
                p.owners.len()
            )
        }
        Action::Maintain => {
            if port.level() == 0 || port.service > 4 {
                return Err("建成首级且剩余服务不超过 4 箱时可维护".into());
            }
            let item = EXPORT[b];
            hold.unload(item, 1)?;
            state.ports[b].service = SERVICE;
            format!("{name}基地消耗{}一箱，恢复 {SERVICE} 箱服务", GOODS[item])
        }
        Action::Post { item, n, unit } => {
            if item >= ITEMS || !(1..=MAX_ASK).contains(&unit) || n == 0 {
                return Err("请填写箱数及每箱单价，例如 2 30，单价限 1～999 CR".into());
            }
            if state.offers.iter().filter(|o| o.seller == id).count() >= LISTINGS {
                return Err("每人最多同时挂牌两批，请先撤单".into());
            }
            let basis = hold.unload(item, n)?;
            let serial = state.serial.checked_add(1).ok_or("挂单号已满")?;
            state.serial = serial;
            state.offers.push(Offer {
                serial,
                seller: id,
                body: b,
                item,
                n,
                unit,
                basis,
            });
            format!(
                "{name}托管{} {n} 箱，单价 {unit} CR，单号 {serial}",
                GOODS[item]
            )
        }
        Action::Recall(serial) | Action::Take(serial) => {
            let index = state
                .offers
                .iter()
                .position(|o| o.serial == serial)
                .ok_or("此单已撤回或成交")?;
            let o = state.offers[index];
            if o.body != b {
                return Err("需飞抵挂牌港口交接".into());
            }
            let recall = matches!(a, Action::Recall(_));
            if recall != (o.seller == id) {
                return Err("只能撤回自己的货，或买入他人的货".into());
            }
            let total = o.unit * u32::from(o.n);
            hold.load(o.item, o.n, if recall { o.basis } else { total })?;
            state.offers.remove(index);
            if recall {
                format!("{name}撤回 {serial} 号单，取回{} {} 箱", GOODS[o.item], o.n)
            } else {
                debit(w, id, total)?;
                credit(w, o.seller, total)?;
                format!(
                    "{name}向{}购入{} {} 箱，支付 {total} CR",
                    w.pilots[&o.seller].name, GOODS[o.item], o.n
                )
            }
        }
    };
    w.economy.holds.insert(id, hold);
    if sold != 0 {
        let dividends = settle(w, b, sold)?;
        if dividends > 0 {
            note.push_str(&format!("，股东分红 {dividends} CR"));
        }
    }
    Ok(note)
}

pub(in crate::voyage) fn summary(w: &World, id: Id) -> String {
    let s = &w.economy;
    let h = s.holds.get(&id).copied().unwrap_or_default();
    let levels = s.ports.iter().map(Port::level).sum::<usize>();
    format!(
        "联营舱 {}/{} 箱 · 基地 {levels}/27 级 · 挂牌 {} 单",
        h.used(),
        h.capacity(),
        s.offers.len()
    )
}

#[cfg(test)]
mod tests;
