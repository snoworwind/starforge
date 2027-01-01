use super::super::terminal::Button;
use super::*;

pub(super) fn order(b: usize) -> [usize; ITEMS] {
    let mut ids = [0, 1, 2, 3, 4];
    ids.swap(0, EXPORT[b]);
    ids
}

pub(in crate::voyage::missions) fn rows(log: &Journal) -> Vec<Row> {
    let b = log.ship.body;
    let m = &log.ops.market;
    if b >= PORTS {
        return BODIES[..PORTS]
            .iter()
            .map(|body| Row {
                title: format!("{}港", body.name),
                tag: "远程查看".into(),
                tracked: false,
            })
            .collect();
    }
    let mut out = Vec::with_capacity(20);
    let mut add = |title: String, tag: String, tracked| {
        out.push(Row {
            title,
            tag,
            tracked,
        })
    };
    for i in order(b) {
        let verb = if EXPORT[b] == i { "买" } else { "卖" };
        let left = m.available(b, i);
        let price = if left == 0 {
            "暂停".into()
        } else {
            format!("{verb} {} CR", unit(&log.ops, m, b, i, 0))
        };
        add(
            format!("{}   /   {}箱", GOODS[i], m.cargo[i]),
            format!("{}   ·   {price}", BODIES[b].name),
            false,
        );
    }
    add(
        "货舱改装".into(),
        format!("已装 {} / {} 箱", m.used(), m.capacity()),
        false,
    );
    for i in [3, 4] {
        let [x, y] = materials(i);
        add(
            format!("加工   /   {}", GOODS[i]),
            format!("{} + {}", GOODS[x], GOODS[y]),
            false,
        );
    }
    add(
        format!("{}站建设", BODIES[b].name),
        format!("发展 {} / 3 级", m.stages[b]),
        false,
    );
    add("商贸账簿".into(), format!("累计跨星 {} 次", m.legs), false);
    for (p, body) in BODIES.iter().take(PORTS).enumerate() {
        add(
            format!("{}港   /   {} 级", body.name, m.stages[p]),
            format!("产{}   ·   缺{}", GOODS[EXPORT[p]], GOODS[NEED[p]]),
            log.ops.focus == Focus::Port(p),
        );
    }
    add("航运手册".into(), "起步与补货规则".into(), false);
    out
}

fn button(log: &Journal, label: String, action: Action) -> Button {
    match fill(log, action) {
        Ok(out) => Button::new(label, out.note, Command::Trade(out.trade)).confirm(true),
        Err(reason) => {
            let mut btn = Button::new(label, reason, Command::Open(Page::Market));
            btn.enabled = false;
            btn
        }
    }
}

fn mark(b: usize) -> Button {
    Button::new(
        format!("标记{}港", BODIES[b].name),
        "仅标记。回到驾驶座，对准后按 J",
        Command::Mark(Focus::Port(b)),
    )
}

fn price(o: &Operations, m: &Market, b: usize, i: usize) -> String {
    if m.available(b, i) == 0 {
        "已满额".to_owned()
    } else {
        format!("{} CR", unit(o, m, b, i, 0))
    }
}

fn commodity(log: &Journal, i: usize, lot: Option<u8>) -> Sheet {
    let o = &log.ops;
    let m = &o.market;
    let b = log.ship.body;
    let buy = EXPORT[b] == i;
    let left = m.available(b, i);
    let held = m.cargo[i];
    let mut next = m.clone();
    next.cross();
    let sellers = (0..PORTS)
        .filter(|&p| EXPORT[p] == i)
        .map(|p| BODIES[p].name)
        .collect::<Vec<_>>()
        .join("、");
    let source = if i < 3 {
        format!("出产地   /   {sellers}")
    } else {
        let [a, c] = materials(i);
        format!("第 2 屏加工   /   {} + {}", GOODS[a], GOODS[c])
    };
    let mut s = Sheet {
        sender: format!(
            "{}港   /   现货   ·   货舱 {} / {} 箱",
            BODIES[b].name,
            m.used(),
            m.capacity()
        ),
        title: format!(
            "{}   /   {} {}",
            GOODS[i],
            if buy { "买入首箱" } else { "卖出首箱" },
            price(o, m, b, i)
        ),
        brief: format!(
            "{source}。\n{}。跨星跃迁后补货。第 2 屏改装加工，第 3、4 屏查各港。",
            if buy {
                "多买一箱单价涨 4 CR，本港不回购。空舱且买不起一箱可免费装箱"
            } else {
                "每多卖一箱，单价降 4 CR"
            }
        ),
        goals: vec![(
            held > 0,
            format!(
                "船上 {held} 箱   ·   总成本 {} CR   /   本港{} {left} 箱",
                m.basis[i],
                if buy { "余货" } else { "还收" }
            ),
        )],
        ..default()
    };
    if !buy && held == 0 && i < 3 {
        let supplier = (0..PORTS)
            .filter(|&p| EXPORT[p] == i)
            .min_by_key(|&p| unit(o, &next, p, i, 0))
            .unwrap();
        s.target = Some(supplier);
        s.result = format!(
            "查找货源   /   直飞{}，首箱 {}，库存 {} 箱。抵达后选第一行装货。",
            BODIES[supplier].name,
            price(o, &next, supplier, i),
            next.available(supplier, i)
        );
        s.actions.push(mark(supplier));
        return s;
    }
    if !buy && held == 0 {
        s.target = None;
        s.result = "船上没有这种制成品。查看原料、工坊等级和本批加工费。".into();
        s.actions.push(Button::new(
            "查看配方",
            "前往舰上加工",
            Command::View(Page::Market, i + 3),
        ));
        return s;
    }
    let mut n = held.min(left);
    let mut added = 0;
    let mut spending = 0;
    if buy {
        n = left.min(m.capacity() - m.used());
        while n > 0 && total(o, m, b, i, n) > o.credits {
            n -= 1;
        }
        if m.used() == 0 && o.credits < unit(o, m, b, i, 0) {
            if fill(log, Action::Relief).is_ok() {
                added = 1;
            }
            s.actions
                .push(button(log, "免费装箱".into(), Action::Relief));
        } else {
            s.lot_limit = n;
            n = lot.unwrap_or(n).min(n).max(1);
            if s.lot_limit > 0 {
                added = n;
                spending = total(o, m, b, i, n);
            }
            s.actions
                .push(button(log, format!("买入 {n} 箱"), Action::Buy(n)));
        }
    } else {
        s.lot_limit = n;
        n = lot.unwrap_or(n).min(n).max(1);
        s.actions
            .push(button(log, format!("卖出 {n} 箱"), Action::Sell(i, n)));
    }
    if held + added == 0 {
        s.target = None;
        s.result = "暂时无法装货。可查现有货物的销路，或先整理货舱。".into();
        s.actions.push(Button::new(
            "查看货舱",
            "核对余量与改装费用",
            Command::View(Page::Market, 5),
        ));
        return s;
    }
    // A captain may prefer to clear the whole hold, or sell one item
    // and keep the rest for processing. Show both routes when they differ.
    let single = (0..PORTS)
        .filter(|&p| p != b && EXPORT[p] != i)
        .max_by_key(|&p| {
            let count = (held + added).min(next.available(p, i));
            (total(o, &next, p, i, count), count, next.available(p, i))
        })
        .unwrap();
    next.cargo[i] += added;
    let mixed = next.used() > held + added;
    let (best, (sold, income)) = (0..PORTS)
        .filter(|&p| p != b)
        .map(|p| (p, proceeds(o, &next, p)))
        .max_by_key(|&(p, (count, cash))| (cash, count, p == single))
        .unwrap();
    s.target = Some(best);
    let want = if EXPORT[best] == i {
        0
    } else {
        next.available(best, i)
    };
    if mixed {
        let premise = if buy {
            "全舱回款最高"
        } else {
            "暂不在本港卖"
        };
        s.goals.push((
            true,
            format!(
                "{premise}   /   {}可卖 {sold} 箱，共 {income} CR，余 {} 箱",
                BODIES[best].name,
                next.used() - sold
            ),
        ));
        let qty = (held + added).min(next.available(single, i));
        s.goals.push((
            true,
            format!(
                "只卖{}   /   {}可卖 {qty} 箱，回款 {} CR",
                GOODS[i],
                BODIES[single].name,
                total(o, &next, single, i, qty)
            ),
        ));
    } else {
        s.goals.push((
            true,
            format!(
                "{}   /   {}首箱 {}   ·   可收 {want} 箱",
                if buy {
                    "整批回款最高"
                } else {
                    "若不在本港卖"
                },
                BODIES[best].name,
                price(o, &next, best, i)
            ),
        ));
    }
    let now = held.min(want);
    let batch = (held + added).min(want);
    let cost = (m.basis[i] + spending) * u32::from(batch) / u32::from(held + added);
    let gross = total(o, &next, best, i, batch);
    let estimate = if added > 0 {
        format!("装 {added} 箱后余 {} CR，", o.credits - spending)
    } else {
        String::new()
    };
    s.result = if mixed {
        let detail = if want == 0 {
            format!("该港不收{}，{} 箱留舱。", GOODS[i], held + added)
        } else {
            format!(
                "{}售 {batch} 箱计 {gross} CR，毛利 {:+} CR。",
                GOODS[i],
                i64::from(gross) - i64::from(cost)
            )
        };
        format!("直飞{}，{estimate}{detail}", BODIES[best].name)
    } else {
        format!(
            "直飞{}，现货 {now} 箱计 {} CR。\n{estimate}售 {batch} 箱计 {gross} CR，毛利 {:+} CR，余 {} 箱。",
            BODIES[best].name,
            total(o, &next, best, i, now),
            i64::from(gross) - i64::from(cost),
            held + added - batch
        )
    };
    s.actions.push(mark(best));
    if single != best {
        s.actions.push(mark(single));
    }
    s
}

fn port(log: &Journal, b: usize) -> Sheet {
    let here = b == log.ship.body;
    let o = &log.ops;
    let mut m = o.market.clone();
    if !here {
        m.cross();
    }
    let export = EXPORT[b];
    let depot = match depot(o, b) {
        Some(plan) => plan.terms(),
        None => "无复航优惠".into(),
    };
    let mut s = Sheet {
        sender: format!(
            "{}   /   {} 级   ·   已交货 {} 箱",
            if here { "本港" } else { "直飞预报" },
            m.stages[b],
            m.supplied[b]
        ),
        target: Some(b),
        title: format!(
            "{}港   /   优先收{}、{}",
            BODIES[b].name, GOODS[NEED[b]], GOODS[REFINERY[b]]
        ),
        brief: format!(
            "出售{}   /   库存 {} 箱   ·   首箱 {}。{depot}。\n下列为首箱收价和余量。每多卖一箱少收 4 CR，多买一箱多付 4 CR。",
            GOODS[export],
            m.available(b, export),
            price(o, &m, b, export)
        ),
        ..default()
    };
    let imports = order(b);
    for pair in imports[1..].chunks(2) {
        let line = pair
            .iter()
            .map(|&i| {
                format!(
                    "{}   {}   /   {} 箱",
                    GOODS[i],
                    price(o, &m, b, i),
                    m.available(b, i)
                )
            })
            .collect::<Vec<_>>()
            .join("      ·      ");
        s.goals.push((true, line));
    }
    let (_, income) = proceeds(o, &m, b);
    s.result = format!(
        "现有货物在该港最多可收回 {income} CR。{}",
        if here {
            "到第 1 屏买卖，第 2 屏建设。"
        } else {
            "按直飞一段估算，抵达后在第 1 屏逐项卖出。标记只更改导航。"
        }
    );
    if let Some(i) = (0..3).find(|&i| o.return_rate(b, i) > 0) {
        s.result
            .push_str(&format!(" 返空舱 · {}已加 2 CR/箱。", GOODS[i]));
    }
    if !here {
        s.actions.push(mark(b));
    }
    if o.focus == Focus::Port(b) {
        s.actions.push(Button::new(
            "暂停跟踪",
            "停止显示港口提示",
            Command::Track(Focus::Off),
        ));
    } else if !here {
        s.actions.push(Button::new(
            "跟踪港口",
            "改为跟踪此港，其他卷宗保留进度",
            Command::Track(Focus::Port(b)),
        ));
    }
    s
}

fn workshop(log: &Journal, index: usize) -> Sheet {
    let b = log.ship.body;
    let o = &log.ops;
    let m = &o.market;
    let mut s = Sheet {
        sender: format!("{}港   /   {}", BODIES[b].name, m.summary()),
        ..default()
    };
    match index {
        5 => {
            s.title = format!("货舱改装   /   {} 级", m.hold);
            s.brief = "每级多装 3 箱。净水、合金坯、惰性气和两种制成品都各占一格。任务样本与观测另行封存。".into();
            s.goals.push((
                true,
                format!(
                    "净水 {}   ·   合金坯 {}   ·   惰性气 {}   ·   冷却剂 {}   ·   密封芯 {}",
                    m.cargo[0], m.cargo[1], m.cargo[2], m.cargo[3], m.cargo[4]
                ),
            ));
            s.result = "改装依次需 160、350、620 CR。初始 6 格，最多 15 格。大批采购前请留意目的港剩余需求。".into();
            s.actions
                .push(button(log, "扩充货舱".into(), Action::Expand));
        }
        6 | 7 => {
            let i = index - 3;
            let [x, y] = materials(i);
            let lv = (i - 2) as u8;
            s.title = format!("加工{}   /   每箱 {} CR", GOODS[i], fee(o, i));
            s.brief = "每种原料用去一箱，得到一箱成品。经营页的低温工坊待机时也可加工，接入主供电后每级少付 2 CR。".into();
            s.goals = vec![
                (
                    o.level[1] >= lv,
                    format!("低温工坊   /   当前 {} 级，需 {lv} 级", o.level[1]),
                ),
                (
                    m.cargo[x] > 0 && m.cargo[y] > 0,
                    format!(
                        "{} {} 箱   +   {} {} 箱   /   已有成品 {} 箱",
                        GOODS[x], m.cargo[x], GOODS[y], m.cargo[y], m.cargo[i]
                    ),
                ),
            ];
            s.result = format!(
                "本港收价   /   {}。制成品成本包括原料和加工费。货舱已满时也可以加工。",
                price(o, m, b, i)
            );
            s.actions
                .push(button(log, "加工 1 箱".into(), Action::Process(i)));
            s.actions.push(Button::new(
                "查看经营",
                "建设低温工坊或切换供电",
                Command::View(Page::Projects, 1),
            ));
        }
        8 => {
            s.title = format!("{}站   /   {} 级", BODIES[b].name, m.stages[b]);
            s.brief = "每级永久增加一箱本港特产库存上限，所有进口品收价每箱提高 2 CR。各港分别建设。建材会从货舱扣除。".into();
            s.goals.push((
                m.delivered(b),
                format!("本港累计售出 {} 箱   /   建设前至少售出一箱", m.supplied[b]),
            ));
            if let Some((i, n, cost)) = requirement(m, b) {
                s.goals.push((
                    m.cargo[i] >= n,
                    format!("需要{} {n} 箱   /   船上 {} 箱", GOODS[i], m.cargo[i]),
                ));
                s.goals
                    .push((o.credits >= cost, format!("建设费 {cost} CR")));
                s.actions
                    .push(button(log, "建设本站".into(), Action::Build));
            }
            s.result = format!(
                "各级建材依次为{}、冷却剂、密封芯，各需 2 箱。本站收价现已加 {} CR。",
                GOODS[NEED[b]],
                2 * m.stages[b]
            );
        }
        9 => {
            s.title = "商贸账簿".into();
            s.brief = "买货、加工、扩舱与建设全部计入支出。销售收入按实收统计。账簿只记录本舰的商贸现金流。".into();
            s.goals = vec![
                (
                    true,
                    format!("累计收入 {} CR   ·   累计支出 {} CR", m.turnover, m.outlay),
                ),
                (
                    true,
                    format!(
                        "现金净额 {:+} CR   ·   在途货物成本 {} CR",
                        i128::from(m.turnover) - i128::from(m.outlay),
                        m.basis.iter().sum::<u32>()
                    ),
                ),
            ];
            s.result = format!(
                "九港建设共 {} / 27 级。第 3、4 屏可查逐港成交箱数与下一航段报价。",
                m.stages.iter().sum::<u8>()
            );
        }
        _ => {
            s.title = "航运手册".into();
            s.brief = "本星飞行离地至少 1 千米，自动航段结束后才能装卸。第 1 屏首项买货，空舱且买不起一箱时可领一箱。地球起步可运净水到月球。".into();
            s.result = "每次跨星抵达，各港恢复一箱特产和各一箱收货额度。原地等待、同星跃迁、读档均不补货。抵达后重新打开商贸第 1 屏卖出。".into();
        }
    }
    s
}

pub(in crate::voyage::missions) fn sheet(log: &Journal, f: &Flight, index: usize) -> Option<Sheet> {
    if log.ship.body >= PORTS {
        return (index < PORTS).then(|| port(log, index));
    }
    Some(match index {
        0..=4 => commodity(log, order(log.ship.body)[index], f.desk.lot),
        5..=9 | 19 => workshop(log, index),
        10..=18 => port(log, index - 10),
        _ => return None,
    })
}

// Use the same one-leg order book as the full port sheet. The hold may
// contain multiple goods, including the destination's unmarketable export.
fn proceeds(o: &Operations, m: &Market, b: usize) -> (u8, u32) {
    (0..ITEMS)
        .filter(|&i| i != EXPORT[b])
        .fold((0, 0), |(count, cash), i| {
            let n = m.cargo[i].min(m.available(b, i));
            (count + n, cash + total(o, m, b, i, n))
        })
}
pub(in crate::voyage::missions) fn along(log: &Journal, b: usize) -> String {
    let here = log.ship.body;
    if here >= PORTS || b >= PORTS {
        return "远征区 · 无贸易港".into();
    }
    let o = &log.ops;
    let m = &o.market;
    let mut next = m.clone();
    if here != b {
        next.cross();
    }
    if m.used() > 0 {
        let (n, cash) = proceeds(o, &next, b);
        return format!("现货可卖 {n} 箱，回款 {cash} CR");
    }
    let i = EXPORT[here];
    if i != EXPORT[b] {
        let limit = next
            .available(b, i)
            .min(m.available(here, i))
            .min(m.capacity());
        // Among equally profitable lots prefer the smaller outlay.
        let best = (1..=limit)
            .rev()
            .filter_map(|n| {
                let trade = fill(log, Action::Buy(n))
                    .or_else(|e| {
                        if n == 1 {
                            fill(log, Action::Relief)
                        } else {
                            Err(e)
                        }
                    })
                    .ok()?;
                let cost = trade.trade.amount;
                Some((
                    n,
                    cost,
                    i64::from(total(o, &next, b, i, n)) - i64::from(cost),
                ))
            })
            .max_by_key(|(_, _, gain)| *gain);
        if let Some((n, cost, gain)) = best {
            let verb = if cost == 0 { "免费领" } else { "买" };
            return format!("直飞试算 · {verb}{} {n} 箱，毛利 {gain:+} CR", GOODS[i]);
        }
    }
    "查收货额度与港口库存".into()
}
