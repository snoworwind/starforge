//! One reversible suggestion at a time. A consignee accepts any import.
//! An empty ship should not be sent to buy the very product it must sell.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::voyage::missions) enum Stop {
    Load(usize, usize),
    Unload(usize, usize),
    Deliver(usize, usize),
}
impl Stop {
    pub(in crate::voyage::missions) fn port(self) -> usize {
        match self {
            Self::Load(b, _) | Self::Unload(b, _) | Self::Deliver(b, _) => b,
        }
    }
    pub(in crate::voyage::missions) fn row(self) -> usize {
        let (b, i) = match self {
            Self::Load(b, i) | Self::Unload(b, i) | Self::Deliver(b, i) => (b, i),
        };
        panel::order(b).iter().position(|&k| k == i).unwrap()
    }
    pub(in crate::voyage::missions) fn short(self) -> String {
        match self {
            Self::Load(_, i) => format!("商贸 · 先装一箱{}", GOODS[i]),
            Self::Unload(_, i) => format!("先卖{}腾舱或回款", GOODS[i]),
            Self::Deliver(_, i) => format!("商贸 · 卖出{}", GOODS[i]),
        }
    }
    pub(in crate::voyage::missions) fn detail(self, dest: usize) -> String {
        let name = BODIES[dest].name;
        match self {
            Self::Load(b, i) => format!(
                "{}港的{}可以卖到{name}。空舱且买不起首箱时可免费装一箱。装妥后回外传标记{name}。也可自选别的进口货。",
                BODIES[b].name, GOODS[i]
            ),
            Self::Unload(b, i) => format!(
                "{name}不回购本地特产。可在{}港先卖{}，再带一箱{}去{name}。",
                BODIES[b].name, GOODS[i], GOODS[EXPORT[b]]
            ),
            Self::Deliver(_, i) => format!(
                "已装有{name}港收购的{}。调好箱数，选择卖出并确认，随后回外传签字。也可卖出本港收购的其他货品。",
                GOODS[i]
            ),
        }
    }
}

pub(in crate::voyage::missions) fn stop(log: &Journal, dest: usize) -> Stop {
    let b = log.ship.body;
    let o = &log.ops;
    let m = &o.market;
    let mut next = m.clone();
    next.cross();
    let book = |p| if b == p { m } else { &next };
    let accepted = (0..ITEMS)
        .filter(|&i| i != EXPORT[dest] && m.cargo[i] > 0 && book(dest).available(dest, i) > 0);
    if let Some(i) = accepted.max_by_key(|&i| unit(o, book(dest), dest, i, 0)) {
        return Stop::Deliver(dest, i);
    }
    // No delivery on file => no import quota has been used at dest.
    // Any remaining cargo is dest's own export. Every other export zone
    // buys that stack and can provide a compatible load on the way back.
    let mut fallback = None;
    for p in std::iter::once(b)
        .filter(|&p| p < PORTS)
        .chain((0..PORTS).filter(|&p| p != b && EXPORT[p] == NEED[dest]))
    {
        let i = EXPORT[p];
        if i == EXPORT[dest] {
            continue;
        }
        let offer = book(p);
        if offer.available(p, i) > 0
            && m.used() < m.capacity()
            && (o.credits >= unit(o, offer, p, i, 0) || m.used() == 0 && !offer.relief)
        {
            return Stop::Load(p, i);
        }
        if m.cargo[EXPORT[dest]] > 0 && offer.available(p, EXPORT[dest]) > 0 {
            if p == b {
                return Stop::Unload(p, EXPORT[dest]);
            }
            fallback = Some(Stop::Unload(p, EXPORT[dest]));
        }
    }
    fallback.expect("a remote producer always restocks and accepts the outbound cargo")
}
