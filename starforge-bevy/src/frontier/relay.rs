//! Star lanterns. Reconnect each damaged relay by turning its junctions.
//! Chapters are append-only: their order and starting masks identify saved runs.

use super::{Frontier, Player, transact};
use serde::{Deserialize, Serialize};

pub struct Station {
    pub name: &'static str,
    pub distress: &'static str,
    pub reply: &'static str,
    pub parts: &'static [(&'static str, i32)],
    pub credits: i32,
    pub data: i32,
    pub rep: u32,
    pub side: usize,
    pub source: usize,
    pub par: u16,
    // Row-major sockets, clockwise from north: N=1 E=2 S=4 W=8.
    ports: &'static [u8],
}

pub const STATIONS: &[Station] = &[
    Station {
        name: "雾港",
        distress: "大雾封了港。引航员把灯接上了备用电源，河面上还有三条船。先接通右上角的弯管。",
        reply: "一长两短。三条船都进了港，最后一条拖着一座漂走的灯塔。",
        parts: &[],
        credits: 100,
        data: 1,
        rep: 3,
        side: 3,
        source: 4,
        par: 3,
        ports: &[0x2, 0xE, 0x6, 0x6, 0x9, 0xA, 0x6, 0x8, 0x1],
    },
    Station {
        name: "沉井",
        distress: "灯塔下的矿井淹了。升降机卡在半路，井口的人在顺着钢索敲信号。接通两条支路，把人拉上来。",
        reply: "矿工们跟着最后一笼矿石回到地面。有人还攥着一把敲弯的扳手。",
        parts: &[("gear", 2)],
        credits: 260,
        data: 2,
        rep: 5,
        side: 4,
        source: 8,
        par: 9,
        ports: &[
            0xC, 0x6, 0x3, 0x3, 0x5, 0x6, 0x9, 0xA, 0x3, 0x7, 0xC, 0x1, 0x2, 0x9, 0x6, 0x8,
        ],
    },
    Station {
        name: "冰镜",
        distress: "矿工们说，雾从山顶的气象站漫下来。让镜阵重新追踪太阳，融掉天线上的冰。留意环路中多出的断口。",
        reply: "镜阵把一束阳光送到了港口。冰壳下的天线收到一艘船的呼救，来自云层上方。",
        parts: &[("glass_b", 4), ("wire", 4)],
        credits: 400,
        data: 3,
        rep: 7,
        side: 4,
        source: 5,
        par: 13,
        ports: &[
            0x2, 0xD, 0x6, 0x4, 0x3, 0xF, 0xE, 0xB, 0xA, 0xE, 0x7, 0x3, 0x9, 0xD, 0xD, 0x8,
        ],
    },
    Station {
        name: "天梯",
        distress: "来的是第一批气象员。他们在轨道上等了整夜。把港口、矿井和气象站接进一张网，点亮降落航道。",
        reply: "舷窗外，一条光路从云顶一直通到码头。气象员下船时，矿工们举起了灯。",
        parts: &[("beacon_b", 1), ("circuit", 2)],
        credits: 900,
        data: 5,
        rep: 12,
        side: 5,
        source: 12,
        par: 23,
        ports: &[
            0x2, 0x7, 0x5, 0x5, 0x3, 0x3, 0x7, 0xB, 0x7, 0xE, 0x1, 0xC, 0x9, 0xE, 0x7, 0x3, 0xF,
            0xB, 0xC, 0x1, 0x9, 0xD, 0x7, 0x5, 0x8,
        ],
    },
];

pub const PAR_BONUS: i32 = 120;

#[derive(Clone, Copy, Default, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Run {
    // Two bits per cell. Topology and connectivity are never read from a save.
    twists: u64,
    pub moves: u16,
    /// Zero until the first successful delivery. A best of par also records
    /// payment of the optional efficiency bonus.
    pub best: u16,
}

pub enum Play {
    Turn { cell: usize, clockwise: bool },
    Reset,
    Submit,
}

#[derive(Default)]
pub struct Circuit {
    pub ports: [u8; 25],
    pub faults: [u8; 25],
    pub online: u32,
}

impl Circuit {
    pub fn solved(&self, station: &Station) -> bool {
        self.online.count_ones() as usize == station.ports.len()
            && self.faults.iter().all(|mask| *mask == 0)
    }
}

impl Station {
    pub fn movable(&self, cell: usize) -> bool {
        cell != self.source
            && self
                .ports
                .get(cell)
                .is_some_and(|mask| matches!(mask.count_ones(), 2 | 3))
    }

    fn neighbor(&self, cell: usize, direction: usize) -> Option<usize> {
        let n = self.side;
        match direction {
            0 => cell.checked_sub(n),
            1 if cell % n != n - 1 => Some(cell + 1),
            2 if cell + n < self.ports.len() => Some(cell + n),
            3 if !cell.is_multiple_of(n) => Some(cell - 1),
            _ => None,
        }
    }

    /// Flood only through matching sockets. A live loop can power every tile
    /// and still have a broken link, so test for loose ends independently.
    pub fn circuit(&self, run: Run) -> Circuit {
        let mut c = Circuit::default();
        for (i, &mask) in self.ports.iter().enumerate() {
            let shift = (run.twists >> (2 * i)) & 3;
            c.ports[i] = ((mask << shift) | (mask >> (4 - shift))) & 15;
        }
        for i in 0..self.ports.len() {
            for d in 0..4 {
                if c.ports[i] & (1 << d) != 0
                    && self
                        .neighbor(i, d)
                        .is_none_or(|j| c.ports[j] & (1 << (d ^ 2)) == 0)
                {
                    c.faults[i] |= 1 << d;
                }
            }
        }
        let mut pending = 1u32 << self.source;
        while pending != 0 {
            let i = pending.trailing_zeros() as usize;
            pending &= pending - 1;
            c.online |= 1 << i;
            for d in 0..4 {
                if (c.ports[i] & !c.faults[i]) & (1 << d) != 0
                    && let Some(j) = self.neighbor(i, d)
                {
                    pending |= (1 << j) & !c.online;
                }
            }
        }
        c
    }
}

impl Frontier {
    pub fn relay_count(&self) -> usize {
        self.relays.iter().take_while(|r| r.best != 0).count()
    }

    pub(super) fn sanitize_relays(&mut self) {
        self.relays
            .truncate((self.relay_count() + 1).min(STATIONS.len()));
        for (run, station) in self.relays.iter_mut().zip(STATIONS) {
            if run.best != 0 {
                run.best = run.best.max(station.par);
            }
            let mut clean = 0;
            let mut minimum = 0;
            for i in 0..station.ports.len() {
                if station.movable(i) {
                    let turns = (run.twists >> (2 * i)) & 3;
                    clean |= turns << (2 * i);
                    minimum += turns.min(4 - turns) as u16;
                }
            }
            run.twists = clean;
            run.moves = run.moves.max(minimum);
        }
    }

    pub fn play_relay(
        &mut self,
        level: usize,
        play: Play,
        p: &mut Player,
    ) -> Result<(), &'static str> {
        let station = STATIONS.get(level).ok_or("未知站点")?;
        if p.creative() || p.dead {
            return Err("请在生存模式且存活时修复星灯");
        }
        if level > self.relay_count() {
            return Err("请先修复前一座星灯");
        }
        let mut run = self.relays.get(level).copied().unwrap_or_default();
        match play {
            Play::Turn { cell, clockwise } => {
                if !station.movable(cell) {
                    return Err("该节点固定");
                }
                let shift = 2 * cell;
                let turns = ((run.twists >> shift) + if clockwise { 1 } else { 3 }) & 3;
                run.twists = (run.twists & !(3 << shift)) | (turns << shift);
                run.moves = run.moves.saturating_add(1);
            }
            Play::Reset => {
                run.moves = 0;
                run.twists = 0;
            }
            Play::Submit => {
                if run.moves < station.par || !station.circuit(run).solved(station) {
                    return Err("请接通全部节点，并消除所有断口");
                }
                let bonus = if run.moves == station.par {
                    PAR_BONUS
                } else {
                    0
                };
                if run.best == 0 {
                    transact(p, station.parts, station.credits + bonus, station.data)?;
                    self.reputation = self.reputation.saturating_add(station.rep);
                } else if run.moves >= run.best {
                    return Err("本关已结算，重试可刷新最佳步数");
                } else {
                    // Practice never consumes parts or repeats the base payout.
                    p.credits = p.credits.saturating_add(bonus);
                }
                run.best = run.moves;
            }
        }
        if level == self.relays.len() {
            self.relays.push(run);
        } else {
            self.relays[level] = run;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::{self, Difficulty};

    // One-indexed button order, negative for a secondary click.
    const SOLUTIONS: &[&[i8]] = &[
        &[3, 6, -7],
        &[-1, 2, 3, 4, 4, -6, 8, 10, -15],
        &[-2, 3, 5, 7, 7, -8, 9, -10, 11, -12, 13, 14, 15],
        &[
            2, -3, 4, 5, 5, 6, -7, 8, 8, 9, 10, -12, -14, 15, 15, 16, 18, 18, 19, 21, 22, -23, 24,
        ],
    ];

    fn reload(f: &mut Frontier) {
        *f = serde_json::from_slice(&serde_json::to_vec(f).unwrap()).unwrap();
        f.sanitize();
    }

    fn turn(button: i8) -> Play {
        Play::Turn {
            cell: button.unsigned_abs() as usize - 1,
            clockwise: button > 0,
        }
    }

    fn solve(f: &mut Frontier, p: &mut Player, level: usize) {
        for &button in SOLUTIONS[level] {
            f.play_relay(level, turn(button), p).unwrap();
            reload(f);
        }
        assert!(
            STATIONS[level]
                .circuit(f.relays[level])
                .solved(&STATIONS[level])
        );
    }

    #[test]
    fn all_stations_connect_at_par_and_preserve_rewards_across_loads() {
        let mut f = Frontier::default();
        let mut p = Player::new(Difficulty::Normal);
        assert_eq!(STATIONS.len(), SOLUTIONS.len());
        for (level, station) in STATIONS.iter().enumerate() {
            assert_eq!(station.side.pow(2), station.ports.len());
            assert!(station.ports.len() <= 25);
            assert!(!station.circuit(Run::default()).solved(station));
            assert!(f.play_relay(level, Play::Submit, &mut p).is_err());
            let before = (p.credits, p.inv.count_item("data"), f.reputation);
            solve(&mut f, &mut p, level);
            assert_eq!(f.relays[level].moves, station.par);
            if !station.parts.is_empty() {
                assert!(f.play_relay(level, Play::Submit, &mut p).is_err());
                assert_eq!(before, (p.credits, p.inv.count_item("data"), f.reputation));
                for &(item, n) in station.parts {
                    assert!(
                        data::RECIPES
                            .iter()
                            .any(|r| r.output.0 == item && data::recipe_unlocked(&[], r))
                    );
                    p.inv.add_item(item, n);
                }
            }
            f.play_relay(level, Play::Submit, &mut p).unwrap();
            for &(item, _) in station.parts {
                assert_eq!(p.inv.count_item(item), 0);
            }
            reload(&mut f);
            assert_eq!(f.relay_count(), level + 1);
            assert_eq!(f.relays[level].best, station.par);
            assert!(f.play_relay(level, Play::Submit, &mut p).is_err());
            f.play_relay(level, Play::Reset, &mut p).unwrap();
            solve(&mut f, &mut p, level);
            assert!(f.play_relay(level, Play::Submit, &mut p).is_err());
            assert_eq!(p.credits, before.0 + station.credits + PAR_BONUS);
            assert_eq!(p.inv.count_item("data"), before.1 + station.data);
            assert_eq!(f.reputation, before.2 + station.rep);
        }
    }

    #[test]
    fn a_live_loop_with_loose_sockets_does_not_count_as_repaired() {
        let mut f = Frontier::default();
        let mut p = Player::new(Difficulty::Normal);
        for (i, previous) in STATIONS.iter().take(2).enumerate() {
            solve(&mut f, &mut p, i);
            for &(id, n) in previous.parts {
                p.inv.add_item(id, n);
            }
            f.play_relay(i, Play::Submit, &mut p).unwrap();
        }
        let station = &STATIONS[2];
        // Leave the top T-junction facing the wrong way. The loop carries
        // current around the break, so a power-only test would accept it.
        for &step in &SOLUTIONS[2][1..] {
            f.play_relay(2, turn(step), &mut p).unwrap();
        }
        let c = station.circuit(f.relays[2]);
        assert_eq!(c.online.count_ones(), 16);
        assert!(!c.solved(station));
        assert!(c.faults.iter().any(|&mask| mask != 0));
    }

    #[test]
    fn full_inventory_and_practice_never_lose_or_repeat_a_reward() {
        let mut f = Frontier::default();
        let mut p = Player::new(Difficulty::Normal);
        f.play_relay(0, turn(-3), &mut p).unwrap();
        f.play_relay(0, turn(3), &mut p).unwrap();
        solve(&mut f, &mut p, 0);
        p.inv.slots.clear();
        assert!(f.play_relay(0, Play::Submit, &mut p).is_err());
        assert_eq!((p.credits, f.reputation, f.relay_count()), (0, 0, 0));
        p.inv.slots.push(None);
        f.play_relay(0, Play::Submit, &mut p).unwrap();
        assert_eq!(p.credits, STATIONS[0].credits);
        f.play_relay(0, Play::Reset, &mut p).unwrap();
        solve(&mut f, &mut p, 0);
        p.dead = true;
        assert!(f.play_relay(0, Play::Submit, &mut p).is_err());
        p.dead = false;
        f.play_relay(0, Play::Submit, &mut p).unwrap();
        reload(&mut f);
        assert!(f.play_relay(0, Play::Submit, &mut p).is_err());
        assert_eq!(p.credits, STATIONS[0].credits + PAR_BONUS);
        assert_eq!(p.inv.count_item("data"), STATIONS[0].data);
        assert_eq!(f.reputation, STATIONS[0].rep);
    }

    #[test]
    fn fixed_tiles_locked_chapters_and_corrupted_records_are_safe() {
        let mut f: Frontier = serde_json::from_str(r#"{"reputation":9}"#).unwrap();
        let mut p = Player::new(Difficulty::Normal);
        assert!(serde_json::to_value(&f).unwrap().get("relays").is_none());
        for i in [1, 5, 8, 9, 10] {
            assert!(f.play_relay(0, turn(i), &mut p).is_err());
        }
        for i in [1, 2, 3, usize::MAX] {
            assert!(f.play_relay(i, Play::Reset, &mut p).is_err());
        }
        let mut creative = Player::new(Difficulty::Creative);
        assert!(f.play_relay(0, turn(3), &mut creative).is_err());
        assert!(f.relays.is_empty());
        f.relays = vec![
            Run {
                twists: u64::MAX,
                ..Default::default()
            };
            12
        ];
        f.relays[1].best = 1;
        reload(&mut f);
        assert_eq!(f.relays.len(), 1);
        assert_eq!(f.relays[0].moves, 5);
        assert_eq!(f.reputation, 9);
        let c = STATIONS[0].circuit(f.relays[0]);
        for i in [0, 4, 7, 8] {
            assert_eq!(c.ports[i], STATIONS[0].ports[i]);
        }
    }
}
