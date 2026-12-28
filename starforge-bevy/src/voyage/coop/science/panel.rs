use super::*;
use baseline::seconds;
use std::fmt::Write;

impl Task {
    fn label(self) -> &'static str {
        match self {
            Self::Orbit(_) => "轨道观测",
            Self::Pulse(_) => "脉冲定向",
            Self::Hydrogen(_) => "谱线校准",
            Self::Field(..) => "地标取样",
            Self::Array(..) => "三点测线",
        }
    }
    fn where_to(self) -> String {
        let b = self.body();
        let body = BODIES[b].name;
        self.site().map_or_else(
            || format!("{body}上空"),
            |i| format!("{body} · {}", sites::get(b, i).label),
        )
    }
    fn help(self) -> &'static str {
        match self {
            Self::Orbit(_) => {
                "在驾驶座手动飞行，离地至少 1 千米。长按 R 做轨道观测，留在驾驶座提交。"
            }
            Self::Pulse(_) => {
                "在驾驶座离地至少 1 千米，长按 R。尚缺定向时按 X 刹停，V 选脉冲，移动舰首对准金点，按住 B 三秒。"
            }
            Self::Hydrogen(_) => {
                "在驾驶座离地至少 1 千米，长按 R。尚缺谱线时按 X 刹停，V 选频谱，Z / B 左右调谐，双峰对准后松手。"
            }
            Self::Field(..) => {
                "按 L 降落，长按 E 离座，经内梯与右舷外梯到地面。在地标 35 千米内长按 R 取样，站在舱外提交。"
            }
            Self::Array(..) => {
                "按 L 降落，经两座舷梯到地面。长按 R 取样。尚缺测线时在地标附近按 V，按住 B 一秒逐点布设，三边各 28 至 44 米。站在舱外提交。"
            }
        }
    }
}
fn route(case: &Case) -> String {
    case.stations
        .iter()
        .map(|t| format!("{}·{}", t.where_to(), t.label()))
        .collect::<Vec<_>>()
        .join(" / ")
}
fn name(w: &World, id: Id) -> &str {
    w.pilots.get(&id).map_or("未认领", |p| p.name.as_str())
}
// A signed value in seconds at one-millisecond resolution. Keep even
// malformed UI input out of the wire format. The host recomputes the value.
pub(super) fn correction<const I: u8>(text: String) -> Order {
    Order::Science(Action::Correct(I, milliseconds(&text)))
}
fn milliseconds(text: &str) -> i64 {
    text.trim()
        .parse::<f64>()
        .ok()
        .map(|s| s * 1000.)
        .filter(|ms| ms.abs() < 100_000_000. && (ms - ms.round()).abs() < 0.000_001)
        .map_or(i64::MIN, |ms| ms.round() as i64)
}
fn station(w: &World, id: Id, live: &Live, case: &Case, plate: &Plate, i: usize) -> Card {
    let slot = w.science.slots[i];
    let task = case.stations[i];
    let who = name(w, slot.pilot);
    let amount = task.pay();
    let own = slot.pilot == id;
    let free = !slot.filed && !live.online.contains_key(&slot.pilot);
    let status = if slot.filed {
        "已交"
    } else if free {
        "可接"
    } else if own {
        "本舰"
    } else {
        "值守"
    };
    let mut text = format!("{}  /  {who}  /  署名 {amount} CR\n\n", task.where_to());
    let ready = live.online.get(&id).map(|r| task.check(r, slot.since));
    if slot.filed || own {
        if !slot.filed {
            let hint = match ready {
                Some(Ok(())) => "现场核验通过，可提交。",
                Some(Err(msg)) => msg,
                None => "等待舰位。",
            };
            let _ = writeln!(
                text,
                "{hint}\n{}\n\n值守人私笺 · 提交后全组可读",
                task.help()
            );
        }
        let _ = write!(
            text,
            "{}\n\n旧计数带  {}\n钟差  {}  ·  正快负慢",
            case.letters[i],
            seconds(plate.stamp[i]),
            seconds(plate.offset[i])
        );
    } else {
        let _ = write!(
            text,
            "{}\n\n{}\n\n认领后再长按 R。V 仪器可沿用此航程已有读数。完成后在当地重开 F8，选本站交回底片。",
            if free {
                "可在起飞前认领。"
            } else {
                "已有人值守。可联系对方交还，离线后也能直接接手。"
            },
            task.help()
        );
    }
    if slot.clock != 0 {
        let _ = write!(
            text,
            "\n\n校正到时 {}  /  {}  +{CLOCK} CR",
            seconds(plate.corrected(i)),
            name(w, slot.clock)
        );
    }
    let mut card = Card::new(
        format!(
            "{} · {}{}",
            LETTER[i],
            BODIES[task.body()].name,
            task.label()
        ),
        format!("{status} · {amount} CR"),
        text,
    );
    if free {
        card = card.button(
            if slot.pilot == 0 {
                "认领本站"
            } else {
                "接替离线成员"
            },
            "接下值守，本站只认此后取得的 R 读数。",
            Order::Science(Action::Claim(i as u8)),
        );
    }
    if !slot.filed && own && ready == Some(Ok(())) {
        card = card.button(
            "交回底片",
            format!("公开读数与私笺。签发后收入 {amount} CR。"),
            Order::Science(Action::File(i as u8)),
        );
    }
    if !slot.filed && !free && (own || id == 1) {
        card = card.button(
            "交还本站",
            "清除本次认领。下位值守人需重新长按 R。",
            Order::Science(Action::Release(i as u8)),
        );
    }
    if slot.filed && slot.clock == 0 && w.science.analyst == 0 {
        let submit: [fn(String) -> Order; 3] = [correction::<0>, correction::<1>, correction::<2>];
        card=card.prompt("署名校时","可选 · 输入表读数减钟差后的秒数，例 -1.125。校准者从定位费分得 10 CR。也可直接到阵列手算。",submit[i]);
    }
    card.go(task.body(), task.site().unwrap_or(0))
}

fn table(case: &Case, s: &State, p: &Plate) -> Card {
    let n = case.stations.len();
    let mut text = format!(
        "第 {} 日  /  2091 年元旦起算  /  单位为秒\n先用各站表读数减钟差，再取乙减甲{}。负值表示先到。\n",
        p.day + 1,
        if n == 3 { "、丙减甲" } else { "" }
    );
    for (i, letter) in LETTER.iter().take(n).enumerate() {
        if s.slots[i].filed {
            let _ = write!(
                text,
                "\n{letter}  表 {}  钟差 {}",
                seconds(p.stamp[i]),
                seconds(p.offset[i])
            );
            if s.slots[i].clock != 0 {
                let _ = write!(text, "  已校正 {}", seconds(p.corrected(i)));
                if i != 0 && s.slots[0].clock != 0 {
                    let _ = write!(
                        text,
                        "  {letter}减甲 {}",
                        seconds(p.corrected(i) - p.corrected(0))
                    );
                }
            }
        } else {
            let _ = write!(text, "\n{letter}  等待底片");
        }
    }
    if s.analyst == 0 && s.slots[..n].iter().any(|v| v.clock == 0) {
        text.push_str(
            "\n\n可直接手算。分工时，在各站交片后输入校正到时，签发时每站从定位费分得 10 CR。",
        );
    }
    text.push_str("\n\n基线光时  /  方向不同时，到时差只占它的一部分。");
    for (i, letter) in LETTER.iter().take(n).enumerate().skip(1) {
        let _ = write!(text, "\n甲{letter}  {:.3} s", p.baseline[i]);
    }
    if s.analyst == 0 && !s.aligned(n) {
        if !s.complete(n) {
            return Card::new("阵列 · 到时差", "待收齐", text);
        }
        let letter = LETTER[n - 1];
        let _ = write!(
            text,
            "\n\n请用{letter}减甲，输入带符号的秒数。若每一站都已署名校时，阵列会自行对时。"
        );
        return Card::new("阵列 · 到时差", "待对时", text).prompt(
            "核对时差",
            format!("{letter}减甲，保留三位小数。核准后再比对候选方向。"),
            |text| Order::Science(Action::Align(milliseconds(&text))),
        );
    }
    for (i, (lon, lat)) in p.directions.iter().enumerate() {
        let _ = write!(
            text,
            "\n\n候选 {}  /  黄经 {:.1}°  黄纬 {lat:+.1}°\n预计 乙减甲 {}",
            i + 1,
            lon,
            seconds(p.predicted[i][1])
        );
        if n == 3 {
            let _ = write!(text, "  丙减甲 {}", seconds(p.predicted[i][2]));
        }
    }
    if n == 3 {
        text.push_str("\n\n两处方向在甲乙基线上的投影相同。请用丙站区分它们。");
    }
    let ready = s.complete(n);
    let tag = if s.analyst != 0 {
        let _ = write!(text, "\n\n已核准候选 {}。\n{}", p.answer + 1, case.finding);
        "已定位"
    } else if ready {
        "待比对"
    } else {
        "待收齐"
    };
    let mut card = Card::new("阵列 · 到时差", tag, text);
    if s.analyst == 0 && ready {
        for i in 0..2 {
            card = card.button(
                format!("报候选 {}", i + 1),
                format!(
                    "比对各站。首次答对者署名，签发得 {} CR。可重试。",
                    s.remaining()
                ),
                Order::Science(Action::Locate(i)),
            );
        }
    }
    card
}

fn ballot(w: &World, id: Id, case: &Case, live: &Live) -> Card {
    let s = &w.science;
    let mut text = if s.analyst == 0 {
        "收齐底片并在「阵列」核准时差、报出来向后开放表决。".to_string()
    } else {
        format!(
            "{}  /  定位署名 {} CR\n{}",
            name(w, s.analyst),
            s.remaining(),
            case.finding
        )
    };
    for (i, opt) in case.options.iter().enumerate() {
        let next = dossier(s.round.saturating_add(1), i as u8);
        let _ = write!(
            text,
            "\n\n{}  ·  {} 票\n下期《{}》\n{}",
            opt.label,
            s.tally()[i],
            next.title,
            route(&next)
        );
        for (&pid, _) in s.votes.iter().filter(|&(_, &v)| usize::from(v) == i) {
            let _ = write!(text, "\n  · {}", name(w, pid));
        }
    }
    text.push_str("\n\n一人一票，签发前可改。平票取定位人所投，定位人未投时取最小投票席号。在线者投齐或首票满 60 秒，投票人即可签发。离线票保留。");
    let remaining = s.waiting(live);
    if remaining > 0 {
        let names = live
            .online
            .keys()
            .filter(|pid| !s.votes.contains_key(pid))
            .map(|pid| w.pilots[pid].name.as_str())
            .collect::<Vec<_>>()
            .join("、");
        text.push_str(&format!(
            "\n\n尚未投票   {names}   /   还需等 {remaining} 秒，投齐可提前签发。"
        ));
    }
    let mut card = Card::new("去向 · 签发", format!("{} 票", s.votes.len()), text);
    if s.analyst != 0 {
        for (i, opt) in case.options.iter().enumerate() {
            if s.votes.get(&id) != Some(&(i as u8)) {
                card = card.button(
                    opt.label,
                    "投票或改票。签发前可以更改。",
                    Order::Science(Action::Vote(i as u8)),
                );
            }
        }
        if let Some(k) = s.outcome()
            && remaining == 0
            && s.votes.contains_key(&id)
        {
            card = card.button(
                "按现票签发",
                format!(
                    "采用「{}」，按署名结算，立即开启下期。",
                    case.options[usize::from(k)].label
                ),
                Order::Science(Action::Seal),
            );
        }
    }
    card
}

fn entry(w: &World, e: &Entry) -> Card {
    let case = dossier(e.round, e.route);
    let choice = &case.options[usize::from(e.choice)];
    let mut text = format!(
        "{}\n\n{}\n\n{}\n\n定位 · {}",
        choice.reply,
        case.finding,
        case.brief,
        name(w, e.analyst)
    );
    for (i, task) in case.stations.iter().enumerate() {
        let _ = write!(
            text,
            "\n\n{}站  {}  /  {}\n{}",
            LETTER[i],
            task.where_to(),
            name(w, e.observers[i]),
            case.letters[i]
        );
        if e.clocks[i] != 0 {
            let _ = write!(text, "\n校时 · {}", name(w, e.clocks[i]));
        }
    }
    text.push_str("\n\n已入账");
    for (pid, pay) in awards(&case, e) {
        let _ = write!(text, "\n{}  +{pay} CR", name(w, pid));
    }
    Card::new(
        format!("回信 · {}", case.title),
        format!("{:02} · {}", e.round + 1, choice.label),
        text,
    )
}

pub(super) fn cards(w: &World, id: Id, live: &Live) -> Vec<Card> {
    let s = &w.science;
    let case = s.case();
    let p = Plate::new(s.round, &case);
    let n = case.stations.len();
    let total = case.stations.iter().map(|t| t.pay()).sum::<u32>() + ANALYSIS;
    let hint = if s.analyst != 0 {
        "去「去向」投票，约好后由一位投票人签发。"
    } else if s.complete(n) {
        "打开「阵列」，比较校时后的到时差。"
    } else {
        "选甲、乙等台站认领。在现场长按 R，返回本站提交。可分头飞，也可一人逐站完成。"
    };
    let mut text = format!(
        "{}\n\n{hint}\n\n{}\n\n本期合计 {total} CR。各站报酬归提交者，校时和定位共分 {ANALYSIS} CR，兼任累加。签发时入远征账，离线也计。",
        case.brief,
        route(&case)
    );
    if let Some(last) = s.book.last() {
        let _ = write!(
            text,
            "\n\n上期回信\n{}",
            dossier(last.round, last.route).options[last.choice as usize].reply
        );
    }
    let mut out = vec![Card::new(
        case.title,
        if s.round < VOLUME {
            format!("底片背面 · {}/8", s.round + 1)
        } else {
            format!("巡检 · {}", s.round - VOLUME + 1)
        },
        text,
    )];
    for i in 0..n {
        out.push(station(w, id, live, &case, &p, i));
    }
    out.push(table(&case, s, &p));
    out.push(ballot(w, id, &case, live));
    out.push(Card::new("值班手册","操作与模型","认领 → 现场长按 R → 交回底片 → 核对时差 → 阵列定位 → 投票 → 签发。\n\n各站可以同时认领。只核对认领后最后一次 R 的地点。地标站须在舱外，轨道站须在驾驶座。V 仪器可沿用原记录。换档后计数若退回，交还再领。\n\n故事里的伽马计数带取自各地旧库。今天的飞行观测、频标与地勘是借卷条件。伽马闪光与钟差为模拟，计数带已归算到台站所在天体的中心。\n\n在底片当日正午冻结 DE440s 星历，光速取 299792458 米每秒。来向与基线越接近平行，两站到时差的绝对值越接近基线光时。候选天区由旧目录提供，无法凭两三站唯一确定任意天区。\n\n八章回信长期保留。结卷后继续巡检，保留最近八份巡检回信。"));
    if s.book.len() >= VOLUME as usize {
        let choices = std::array::from_fn(|i| s.book[i].choice);
        out.push(Card::new(
            "暗房",
            "八卷之后 · 邵菱",
            darkroom::letter(choices),
        ));
    }
    out.extend(s.book.iter().rev().map(|e| entry(w, e)));
    out
}
