//! One bit per completed route in the current circuit. Before free scheduling,
//! clients assigned routes in numerical order. Infer those bits on old saves.
use super::*;
use contracts::BOOK;

pub(super) fn size(g: usize) -> u32 {
    if g == 1 {
        sites::TOTAL as u32
    } else {
        crate::voyage::PORT_COUNT as u32
    }
}
fn low(n: u32) -> u32 {
    (1u32 << n) - 1
}
impl Order {
    pub(super) fn laps(self, g: usize) -> u32 {
        self.delivered.saturating_sub(BOOK) / size(g)
    }
    pub(super) fn stamps(self, g: usize) -> u32 {
        self.round
            .unwrap_or_else(|| low(self.delivered.saturating_sub(BOOK) % size(g)))
    }
    pub(super) fn read(self, g: usize) -> u32 {
        if self.laps(g) > 0 {
            low(size(g))
        } else {
            self.stamps(g)
        }
    }
    pub(super) fn assignment(self, g: usize) -> u32 {
        if self.delivered < BOOK {
            self.delivered
        } else {
            BOOK + self
                .chosen
                .map(u32::from)
                .unwrap_or_else(|| self.stamps(g).trailing_ones())
        }
    }
    pub(super) fn offered(self, g: usize, slot: u8) -> bool {
        self.delivered >= BOOK && u32::from(slot) < size(g) && self.stamps(g) & (1 << slot) == 0
    }
    pub(super) fn valid_schedule(self, g: usize) -> bool {
        if self.delivered < BOOK {
            return self.chosen.is_none() && self.round.is_none();
        }
        let stamps = self.stamps(g);
        stamps & !low(size(g)) == 0
            && stamps.count_ones() == (self.delivered - BOOK) % size(g)
            && self
                .chosen
                .is_none_or(|slot| self.quote.is_some() && self.offered(g, slot))
    }
    pub(super) fn finish(&mut self, g: usize) -> Option<()> {
        let next = self.delivered.checked_add(1)?;
        if self.delivered >= BOOK {
            let stamped = self.stamps(g) | 1 << (self.assignment(g) - BOOK);
            self.round = Some(if stamped == low(size(g)) { 0 } else { stamped });
        }
        self.delivered = next;
        self.chosen = None;
        Some(())
    }
}

pub(super) fn alternatives(o: &Operations) -> impl Iterator<Item = (usize, u8)> + '_ {
    o.orders.iter().copied().enumerate().flat_map(|(g, order)| {
        (0..size(g) as u8)
            .filter(move |&slot| {
                order.quote.is_none()
                    && order.offered(g, slot)
                    && BOOK + u32::from(slot) != order.assignment(g)
            })
            .map(move |slot| (g, slot))
    })
}

// Only *pending* work may share a future reading. An unsigned offer
// cannot stand in for another client or a measurement already on file.
pub(super) fn common(o: &Operations, guild: usize, b: usize) -> usize {
    o.orders
        .iter()
        .enumerate()
        .filter(|&(g, order)| {
            g != guild
                && order.quote.is_some()
                && order.fresh.measured & (1 << b) == 0
                && o.order(g).goals.contains(&Repeat(b))
        })
        .count()
}

pub(super) fn stations(j: &Job) -> impl Iterator<Item = usize> + '_ {
    j.goals
        .iter()
        .filter_map(|goal| if let Repeat(b) = *goal { Some(b) } else { None })
}

pub(super) fn candidates(log: &Journal) -> Vec<(usize, u8)> {
    use std::cmp::Reverse;
    let o = &log.ops;
    let mut offers: Vec<_> = alternatives(o).collect();
    offers.sort_by_cached_key(|&(g, k)| {
        let j = job(g, BOOK + u32::from(k));
        Reverse((
            stations(j).map(|b| common(o, g, b)).sum::<usize>(),
            stations(j).any(|b| b == log.ship.body),
            o.quote_for(g, j),
        ))
    });
    offers
}

pub(super) fn tag(log: &Journal, g: usize, j: &Job) -> String {
    let partners = stations(j)
        .map(|b| common(&log.ops, g, b))
        .max()
        .unwrap_or(0);
    let extra = if partners > 0 {
        format!("同测 {} 单", 1 + partners)
    } else if stations(j).any(|b| b == log.ship.body) {
        "本星".into()
    } else {
        "可签".into()
    };
    format!("{} · {extra} · {} CR", GUILDS[g], log.ops.quote_for(g, j))
}

pub(super) fn route(j: &Job) -> String {
    match j.goals.as_slice() {
        [Repeat(a), Repeat(b), ..] => format!("{} · {}", BODIES[*a].name, BODIES[*b].name),
        [Repeat(b), Revisit(_, i)] => format!("{} · {}", BODIES[*b].name, sites::get(*b, *i).label),
        _ => j.title.into(),
    }
}
