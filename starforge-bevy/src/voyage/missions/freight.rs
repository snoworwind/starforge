//! The seed-bank routes use money and the flight log. The player approves
//! each manifest once. Surveying or comparing the bids is always free.
use super::afterword::{PORTS, Shipment};
use super::*;

#[derive(Clone, Copy, Default, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(in crate::voyage) enum Plan {
    #[default]
    Bulk,
    Reserve,
}

impl Plan {
    pub(super) const DISCOUNT: u32 = 2;
    pub(super) const BONUS: u32 = 6;
    pub(super) fn terms(self) -> String {
        match self {
            Self::Bulk => format!("本港特产每箱少付 {} CR", Self::DISCOUNT),
            Self::Reserve => format!("本港制成品每箱多收 {} CR", Self::BONUS),
        }
    }

    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Bulk => "整批交库",
            Self::Reserve => "分仓留种",
        }
    }
    pub(super) fn other(self) -> Self {
        match self {
            Self::Bulk => Self::Reserve,
            Self::Reserve => Self::Bulk,
        }
    }
    fn guild(self) -> usize {
        match self {
            Self::Bulk => 1,
            Self::Reserve => 2,
        }
    }
    pub(super) fn premium(self) -> u32 {
        match self {
            Self::Bulk => 15,
            Self::Reserve => 45,
        }
    }
    pub(super) fn price(self, ops: &Operations) -> u32 {
        let base = if self == Self::Bulk { 200 } else { 300 };
        base - 40 * u32::from(ops.policy() == Some(self.guild()))
    }
    pub(super) fn shipment(self, n: usize) -> &'static Shipment {
        match self {
            Self::Bulk => &PORTS[n].bulk,
            Self::Reserve => &PORTS[n].reserve,
        }
    }
}

#[derive(Clone, Default, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Freight {
    pub records: [Option<Plan>; PORTS.len()],
    pub plan: Plan,
    pub receipt: bool,
}
impl Freight {
    // Extra work is contracted by the receiving depot. The packed routes
    // have one receiver, while a split depot needs two independent reports.
    pub(super) fn premium(&self, goals: &[Goal]) -> u32 {
        self.records
            .iter()
            .zip([3, 4, 2])
            .filter_map(|(&record, b)| {
                record
                    .filter(|_| goals.contains(&Repeat(b)))
                    .map(Plan::premium)
            })
            .sum()
    }
    pub fn count(&self) -> usize {
        self.records.iter().take_while(|x| x.is_some()).count()
    }
    pub fn finished(&self) -> bool {
        self.count() == PORTS.len()
    }
    pub fn valid(&self, log: &Journal) -> bool {
        let n = self.count();
        if (self.receipt && n == 0) || self.records[n..].iter().any(Option::is_some) {
            return false;
        }
        if !log.ops.unlocked() {
            return n == 0 && self.plan == Plan::Bulk && log.ops.focus != Focus::Freight;
        }
        self.records
            .iter()
            .flatten()
            .enumerate()
            .all(|(i, p)| missing(log, p.shipment(i).goals, default()).is_none())
    }
    pub fn order(&self, n: usize) -> bool {
        !self.finished() && !self.receipt && self.count() == n
    }
    pub fn report(&self) -> String {
        let reserves = self
            .records
            .iter()
            .filter(|&&p| p == Some(Plan::Reserve))
            .count();
        format!(
            "已签收 {} 站   /   {} 站整批入库   ·   {} 站异地备份",
            self.count(),
            self.count() - reserves,
            reserves
        )
    }
    pub fn letter(&self, policy: usize) -> &'static str {
        let mask = self
            .records
            .iter()
            .enumerate()
            .fold(0u8, |bits, (i, plan)| {
                bits | (u8::from(*plan == Some(Plan::Reserve)) << i)
            });
        afterword::letter(mask, policy)
    }
}

impl Operations {
    pub(super) fn unlocked(&self) -> bool {
        self.step == COUNT && !self.receipt
    }
}

/// The quote shown in the confirmation must still belong to this port and
/// plan. Repeating the same command after a reload cannot pay a second time.
pub(super) fn authorize(log: &mut Journal, n: usize, plan: Plan) -> Option<String> {
    let o = &log.ops;
    if !o.unlocked()
        || !o.freight.order(n)
        || o.freight.plan != plan
        || missing(log, plan.shipment(n).goals, default()).is_some()
    {
        return None;
    }
    let cost = plan.price(o);
    let balance = o.credits.checked_sub(cost)?;
    let o = &mut log.ops;
    o.credits = balance;
    o.freight.records[n] = Some(plan);
    o.freight.receipt = true;
    o.focus = Focus::Freight;
    o.credit(plan.guild(), 0);
    Some(format!(
        "{}   ·   支出 {cost} CR   /   {}声望 +1",
        plan.name(),
        GUILDS[plan.guild()]
    ))
}
