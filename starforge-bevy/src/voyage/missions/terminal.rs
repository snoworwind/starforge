//! The same active objective drives the flight strip, the journal, and the
//! actual chart destination. Reading an entry never accepts or settles it.
use super::Command::{self, *};
use super::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(in crate::voyage) enum Page {
    #[default]
    Story,
    Books,
    Field,
    Market,
    Contracts,
    Projects,
    Archive,
}
pub(in crate::voyage) struct Row {
    pub title: String,
    pub tag: String,
    pub tracked: bool,
}
pub(in crate::voyage) struct Hint {
    pub short: String,
    pub detail: String,
}
pub(in crate::voyage) struct Button {
    pub label: String,
    pub effect: String,
    pub command: Command,
    pub enabled: bool,
    pub confirm: bool,
}
#[derive(Default)]
pub(in crate::voyage) struct Sheet {
    pub title: String,
    pub sender: String,
    pub target: Option<usize>,
    pub brief: String,
    pub goals: Vec<(bool, String)>,
    pub result: String,
    pub original: Option<Original>,
    pub hint: Option<Hint>,
    pub actions: Vec<Button>,
    pub lot_limit: u8,
    pub timing: bool,
}
impl Button {
    pub(super) fn new(
        label: impl Into<String>,
        effect: impl Into<String>,
        command: Command,
    ) -> Self {
        Self {
            label: label.into(),
            effect: effect.into(),
            command,
            enabled: true,
            confirm: false,
        }
    }
    pub(super) fn confirm(mut self, confirm: bool) -> Self {
        self.confirm = confirm;
        self
    }
}

fn objectives(log: &Journal, goals: &[Goal], fresh: Batch) -> Vec<(bool, String)> {
    goals
        .iter()
        .map(|&goal| (goal.met(log, fresh), goal.label()))
        .collect()
}

fn navigation(log: &Journal, f: &Flight, focus: Focus, goal: Goal, s: &mut Sheet) {
    s.hint = Some(guide(log, f, focus, goal));
    let destination = goal.route_goal(log, focus).waypoint(log);
    s.target = destination.map(|(b, _)| b);
    if let Some((b, i)) = destination
        && (log.ship.body != b
            || matches!(goal, Site(..) | Transect(..) | Revisit(..) | Array(..))
                && sites::near(log.eye()) != Some(i)
            || matches!(
                goal,
                Site(..) | Transect(..) | Revisit(..) | Array(..) | Sealed(_)
            ) && terrain::is_water(log.ship))
    {
        let loc = sites::get(b, i);
        s.actions.push(Button::new(
            "标记航点",
            format!("{} · {}，仅指引，不自动跃迁", BODIES[b].name, loc.label),
            Mark(focus),
        ));
    } else if let Supply(b) = goal
        && market::at_port(log, log.ship.body)
    {
        let stop = market::stop(log, b);
        s.actions.push(Button::new(
            "查看商贸",
            stop.short(),
            View(Page::Market, stop.row()),
        ));
    } else if let Build(g) = goal {
        s.actions.push(if log.ops.credits < COST[0] {
            Button::new("查看合约", "补充经费后再投资", Open(Page::Contracts))
        } else {
            Button::new(
                "前往经营",
                format!("查看{}的投资条件", PROJECTS[g].name),
                View(Page::Projects, g),
            )
        });
    } else {
        s.actions.push(Button::new(
            "返回航程",
            "继续跟踪，按现场指引操作",
            Return(focus),
        ));
    }
    let pin = if focus == log.ops.focus {
        Button::new("暂停跟踪", "收起飞行提示，任务仍然有效", Track(Focus::Off))
    } else {
        Button::new("跟踪任务", "将下一步操作显示在飞行界面", Track(focus))
    };
    s.actions.push(pin);
}

fn story_record(ops: &Operations, step: usize) -> Sheet {
    let c = chapter(step, ops.choices);
    let d = &c.options[ops.pick(step)];
    Sheet {
        sender: format!(
            "回执 {:02}   /   {}   ·   +{} CR   ·   {}声望 +1",
            step + 1,
            c.sender,
            c.pay,
            GUILDS[d.guild]
        ),
        title: c.title.into(),
        brief: c.brief.into(),
        goals: vec![(true, format!("已签署   /   {}   ·   {}", d.label, d.effect))],
        result: format!("{}\n\n{}", c.result, d.reply),
        original: original(step, ops.choices),
        ..default()
    }
}
fn story_sheet(log: &Journal, f: &Flight) -> Sheet {
    let o = &log.ops;
    let step = o.step;
    if step == COUNT && !o.receipt {
        return Sheet {
            title: "自由开拓".into(),
            sender: "新境开拓局  /  常设服务".into(),
            brief: "独立开拓许可长期有效。穿过虫洞即可回到故乡，回来时继续你的航程。".into(),
            result: format!(
                "轨道首测已交付 {} 处   ·   营地 {} 处\n按 F4 查看开拓公约与信标。",
                o.reports.count_ones(),
                o.camps.len()
            ),
            actions: vec![
                Button::new("查看委托", "选择轮班任务", Open(Page::Contracts)),
                Button::new("航图网络", "管理各站配送", OpenFreight),
                Button::new("前往商港", "买卖现货", Open(Page::Market)),
            ],
            ..default()
        };
    }
    if o.receipt {
        let mut s = story_record(o, step - 1);
        if step == COUNT {
            let g = o.policy().unwrap();

            s.goals[0]
                .1
                .push_str(&format!("   ·   {}新单 +20%", GUILDS[g]));
        }
        let (label, effect) = if step == COUNT {
            ("保存首航记录", "继续自由开拓，可选航图配送".into())
        } else {
            ("继续测绘", format!("下一站   /   {}", o.chapter().title))
        };
        s.actions.push(Button::new(label, effect, Continue(step)));
        return s;
    }
    let c = o.chapter();
    let mut s = Sheet {
        sender: format!("调查 {:02}   /   {}   ·   {} CR", step + 1, c.sender, c.pay),
        title: c.title.into(),
        brief: c.brief.into(),
        goals: objectives(log, c.goals, o.fresh),
        ..default()
    };
    if let Some(goal) = current(log, Focus::Story) {
        navigation(log, f, Focus::Story, goal, &mut s);
    } else {
        s.timing = step == DIAGNOSIS;
        s.result = if o.retry {
            format!("请重新核算   /   {}\n{}", c.options[1].reply, c.result)
        } else {
            c.result.into()
        };
        for (i, d) in c.options.iter().enumerate() {
            let effect = if step == DIAGNOSIS {
                format!("{} · 可重新计算", d.effect)
            } else if step + 1 == COUNT {
                let service = if d.guild == 2 { "分仓" } else { "整批" };
                format!(
                    "{}。{}声望 +1，报价 +20%，{service}每站减 40 CR",
                    d.effect, GUILDS[d.guild]
                )
            } else {
                format!("{}   ·   {}声望 +1", d.effect, GUILDS[d.guild])
            };
            s.actions.push(
                Button::new(d.label, effect, Decide(step, i))
                    .confirm(c.options.len() > 1 && step != DIAGNOSIS),
            );
        }
    }
    s
}

fn contract_sheet(log: &Journal, f: &Flight, g: usize, slot: Option<u8>) -> Sheet {
    let o = &log.ops;
    let order = o.orders[g];
    let n = order.delivered;
    let j = slot.map_or_else(|| o.order(g), |k| job(g, contracts::BOOK + u32::from(k)));
    let pay = order.quote.unwrap_or_else(|| o.quote_for(g, j));
    let mut s = Sheet {
        title: j.title.into(),
        sender: format!(
            "{}   /   第 {} 单   ·   {} {} CR   ·   声望 +1",
            GUILDS[g],
            u64::from(n) + 1,
            if order.quote.is_some() {
                "锁定"
            } else {
                "报价"
            },
            pay
        ),
        brief: j.brief.into(),
        goals: objectives(log, &j.goals, order.fresh),
        ..default()
    };
    if n >= contracts::BOOK {
        s.sender = format!(
            "{}   /   第 {} 轮   ·   已交 {}/{}   ·   {} {pay} CR",
            GUILDS[g],
            order.laps(g) + 1,
            order.stamps(g).count_ones(),
            shifts::size(g),
            if order.quote.is_some() {
                "锁定"
            } else {
                "报价"
            }
        );
    }
    if order.quote.is_none() {
        s.result = format!(
            "基础 {} CR   /   声望 +{}%   ·   设施 +{}%   ·   政策 +{}%   ·   港口 +{} CR   ·   外传 +{} CR\n本期任务只认签约后的手动读数。复测时中继站供电，每级每站另加 5 CR。无时限。",
            j.pay,
            o.rep[g].min(10) * 4,
            o.level[g] * 10,
            if o.policy() == Some(g) { 20 } else { 0 },
            o.freight.premium(&j.goals),
            o.partner_pay(g, &j.goals)
        );
        let mut join = Vec::new();
        if n >= contracts::BOOK {
            for b in shifts::stations(j) {
                let shared = shifts::common(o, g, b);
                if shared > 0 {
                    join.push(format!("{}可同测 {} 单", BODIES[b].name, shared + 1));
                }
            }
        }
        s.actions.push(Button::new(
            "签约并跟踪",
            if !join.is_empty() {
                format!("先签再测 · {}", join.join("，"))
            } else if n >= contracts::BOOK {
                "未签站次可向下翻。签约后锁定路线和报价".to_owned()
            } else {
                "锁定本单报价，可同时承接其他机构合约".to_owned()
            },
            slot.map_or(Sign(g, n), |k| Shift(g, n, k)),
        ));
        if n >= contracts::BOOK {
            for b in shifts::stations(j) {
                s.actions.push(Button::new(
                    format!("查{}港", BODIES[b].name),
                    market::along(log, b),
                    View(Page::Market, 10 + b),
                ));
            }
        }
    } else {
        if let Some(goal) = current(log, Focus::Contract(g)) {
            navigation(log, f, Focus::Contract(g), goal, &mut s);
        } else {
            let pay = pay + order.relay;
            s.result = format!(
                "资料齐备。另计中继转发 {} CR，合计 {pay} CR。交付后回信存入「档案」，下一份委托随即开放。",
                order.relay
            );
            s.actions.push(Button::new(
                "交付合约",
                format!("结算 {pay} CR   ·   {}声望 +1", GUILDS[g]),
                Deliver(g, n),
            ));
        }
        s.actions.push(
            Button::new(
                "撤销合约",
                "清空本期读数和转发费，重签可更新报价",
                Cancel(g, n),
            )
            .confirm(true),
        );
    }
    s
}

fn project_sheet(log: &Journal, g: usize) -> Sheet {
    let o = &log.ops;
    let lv = o.level[g];
    let p = &PROJECTS[g];
    let online = o.online == Some(g);
    let mode = o.online.map_or("未分配", |i| PROJECTS[i].name);
    let mut s = Sheet {
        sender: format!("{}   /   LV {}   ·   主供电   /   {}", GUILDS[g], lv, mode),
        title: p.name.into(),
        brief: p.brief.into(),
        goals: vec![
            (
                online,
                format!(
                    "全舰当前效果   /   手动扫描 {:.1} s   ·   副样 {} CR   ·   探针 {:.1} s",
                    o.scan_time(),
                    30 * o.power(1),
                    12. / o.probe_rate()
                ),
            ),
            (
                lv > 0,
                format!("{}新签报价 +{}%   ·   不受供电切换影响", GUILDS[g], lv * 10),
            ),
        ],
        result: concat!(
            "舰载电源可同时带动一项设施，建设后自动接通，随时免费切换。",
            "每级为对应机构的新签合约加价 10%。声望每点再加 4%，最多计 10 点。",
            "经费不足时可在合约页接单。"
        )
        .into(),
        ..default()
    };
    match g {
        1 => s.goals.push((
            true,
            format!(
                "未完成剖面   /   {} 处   ·   每处仅在完工时结算一次",
                sites::TOTAL - o.profiles.count_ones() as usize
            ),
        )),
        2 => s.goals.push((
            true,
            format!(
                "尚可放探针   /   {} 个天体   ·   已有观测的不能重复投放",
                BODIES.len() as u32 - log.orbital.count_ones()
            ),
        )),
        _ => {}
    }
    if let Some(cost) = COST.get(lv as usize) {
        let mut buy = Button::new(
            if lv == 0 {
                "投资建设"
            } else {
                "升级设施"
            },
            format!("支付 {cost} CR   ·   接入 {} 级{}", lv + 1, p.name),
            Invest(g, lv),
        )
        .confirm(true);
        if o.credits < *cost {
            buy.enabled = false;
            buy.effect = format!("需 {cost} CR   ·   尚缺 {} CR", cost - o.credits);
        }
        s.actions.push(buy);
    }
    if lv > 0 {
        let mut b = Button::new(
            if online {
                "运行中"
            } else {
                "切换主供电"
            },
            if online {
                "已启用，其他项目待机"
            } else {
                "本项目运行，其他项目待机"
            },
            Connect(g),
        );
        b.enabled = !online;
        s.actions.push(b);
    }
    s
}

#[derive(Clone, Copy)]
enum Entry {
    Chapter(usize),
    Episode(usize, usize),
    Contract(usize, u32),
    Port(usize),
}
fn contract_label(g: usize, n: u32) -> String {
    if n < contracts::BOOK {
        format!("{}   /   第 {} 单", GUILDS[g], n + 1)
    } else {
        format!("{}   /   轮班 {:02}", GUILDS[g], n - contracts::BOOK + 1)
    }
}
fn archive(o: &Operations) -> Vec<Entry> {
    let mut entries: Vec<_> = (0..o.step).rev().map(Entry::Chapter).collect();
    for (line, b) in o.books.iter().enumerate() {
        entries.extend((0..b.step).rev().map(|n| Entry::Episode(line, n)));
    }
    entries.extend((0..o.freight.count()).rev().map(Entry::Port));
    // One archive entry per distinct return letter, even after many circuits.
    for (g, order) in o.orders.iter().enumerate() {
        for i in (0..shifts::size(g)).rev() {
            if order.read(g) & (1 << i) != 0 {
                entries.push(Entry::Contract(g, contracts::BOOK + i));
            }
        }
        for n in (0..order.delivered.min(contracts::BOOK)).rev() {
            entries.push(Entry::Contract(g, n));
        }
    }
    entries
}

pub(in crate::voyage) fn rows(log: &Journal, page: Page) -> Vec<Row> {
    let o = &log.ops;
    match page {
        Page::Market => market::rows(log),
        Page::Books => o
            .books
            .iter()
            .enumerate()
            .map(|(i, book)| Row {
                title: cycles::TITLES[i].into(),
                tag: book.status(i),
                tracked: o.focus == Focus::Book(i),
            })
            .collect(),
        Page::Field => (0..expeditions::SLOTS)
            .map(|i| {
                let g = expeditions::objective(i).unwrap();
                let (b, s) = g.target().unwrap();
                let name = match g {
                    Signal(_) => "脉冲星定向",
                    Spectrum(_) => "谱线校准",
                    _ => sites::get(b, s).label,
                };
                Row {
                    title: format!("{} · {name}", BODIES[b].name),
                    tag: format!(
                        "{}  /  {}",
                        if i < expeditions::OBS {
                            "飞行"
                        } else {
                            "地面"
                        },
                        if matches!(g, Array(..)) && g.met(log, default()) {
                            "手记已解锁"
                        } else if g.met(log, default()) {
                            "已记录"
                        } else {
                            "待考察"
                        }
                    ),
                    tracked: o.focus == Focus::Field(i),
                }
            })
            .collect(),
        Page::Story => vec![Row {
            title: if o.step == COUNT && !o.receipt {
                "自由开拓"
            } else {
                "新境首航"
            }
            .into(),
            tag: format!("{} / {COUNT}", o.step),
            tracked: o.focus == Focus::Story,
        }],
        Page::Projects => PROJECTS
            .iter()
            .enumerate()
            .map(|(g, p)| Row {
                title: p.name.into(),
                tag: format!(
                    "LV {}   /   {}",
                    o.level[g],
                    if o.online == Some(g) {
                        "供电中"
                    } else if o.level[g] > 0 {
                        "待机"
                    } else {
                        "待建设"
                    }
                ),
                tracked: current(log, o.focus).or_else(|| current(log, Focus::Story))
                    == Some(Build(g)),
            })
            .chain(o.unlocked().then(|| Row {
                title: "航图发行".into(),
                tag: format!("运抵 {} / 3 站", o.freight.count()),
                tracked: managing(log),
            }))
            .collect(),
        Page::Contracts => GUILDS
            .iter()
            .enumerate()
            .map(|(g, name)| {
                let state = if o.orders[g].quote.is_none() {
                    "可签约"
                } else if current(log, Focus::Contract(g)).is_none() {
                    "待交付"
                } else {
                    "履约中"
                };
                Row {
                    title: shifts::route(o.order(g)),
                    tag: if o.orders[g].quote.is_none() && o.orders[g].delivered >= contracts::BOOK
                    {
                        shifts::tag(log, g, o.order(g))
                    } else {
                        format!("{name}   /   {state}")
                    },
                    tracked: o.focus == Focus::Contract(g),
                }
            })
            .chain(shifts::candidates(log).into_iter().map(|(g, k)| Row {
                title: shifts::route(job(g, contracts::BOOK + u32::from(k))),
                tag: shifts::tag(log, g, job(g, contracts::BOOK + u32::from(k))),
                tracked: false,
            }))
            .collect(),
        Page::Archive => archive(o)
            .into_iter()
            .map(|entry| match entry {
                Entry::Episode(line, i) => Row {
                    title: o.books[line].page(line, i).title.into(),
                    tag: format!("{}  /  {:02}", cycles::TITLES[line], i + 1),
                    tracked: false,
                },
                Entry::Chapter(i) => Row {
                    title: chapter(i, o.choices).title.into(),
                    tag: format!(
                        "调查 {:02}   /   {}",
                        i + 1,
                        if original(i, o.choices).is_some() {
                            "附原件"
                        } else {
                            "已归档"
                        }
                    ),
                    tracked: false,
                },
                Entry::Port(i) => Row {
                    title: charts::PORTS[i].title.into(),
                    tag: format!("发行   /   第 {} 站", i + 1),
                    tracked: false,
                },
                Entry::Contract(g, n) => Row {
                    title: job(g, n).title.into(),
                    tag: contract_label(g, n),
                    tracked: false,
                },
            })
            .collect(),
    }
}

pub(in crate::voyage) fn sheet(
    log: &Journal,
    f: &Flight,
    page: Page,
    index: usize,
) -> Option<Sheet> {
    let o = &log.ops;
    let mut s = match page {
        Page::Story => story_sheet(log, f),
        Page::Books => book_sheet(log, f, index)?,
        Page::Field => field_sheet(log, f, index)?,
        Page::Market => market::sheet(log, f, index)?,
        Page::Projects if index < 3 => project_sheet(log, index),
        Page::Projects if index == 3 && o.unlocked() => freight_sheet(log, f),
        Page::Contracts if index < 3 => contract_sheet(log, f, index, None),
        Page::Contracts => {
            let (g, k) = *shifts::candidates(log).get(index - 3)?;
            contract_sheet(log, f, g, Some(k))
        }
        Page::Archive => match *archive(o).get(index)? {
            Entry::Chapter(i) => story_record(o, i),
            Entry::Episode(line, i) => book_record(o, line, i),
            Entry::Port(i) => port_record(o, i),
            Entry::Contract(g, n) => {
                let j = job(g, n);
                Sheet {
                    title: j.title.into(),
                    sender: format!("{}   ·   已交付", contract_label(g, n)),
                    brief: j.brief.into(),
                    goals: j.goals.iter().map(|g| (true, g.label())).collect(),
                    result: j.result.into(),
                    ..default()
                }
            }
        },
        _ => return None,
    };
    let pinned = match page {
        Page::Story => o.focus == Focus::Story,
        Page::Contracts => o.focus == Focus::Contract(index),
        Page::Projects => index == 3 && managing(log),
        Page::Books => o.focus == Focus::Book(index),
        Page::Field => o.focus == Focus::Field(index),
        Page::Market | Page::Archive => false,
    };
    if pinned && s.hint.is_none() && !s.actions.is_empty() && s.actions.len() < 3 {
        s.actions.push(Button::new(
            "暂停跟踪",
            "暂时收起提示，已有证据和来信保留",
            Track(Focus::Off),
        ));
    }
    Some(s)
}

pub(in crate::voyage) fn tracker(log: &Journal, f: &Flight) -> Option<(String, String)> {
    let o = &log.ops;
    let (title, end) = match o.focus {
        Focus::Off => return None,
        Focus::Port(b) => (BODIES[b].name, "已到港 · K 商贸查看现货"),
        Focus::Field(i) => {
            let objective = expeditions::objective(i)?;
            let label = match objective {
                Signal(_) => "脉冲星定向",
                Spectrum(_) => "谱线校准",
                _ => "三点测线",
            };
            (label, "考察完成 · K 查阅读数")
        }
        Focus::Book(i) => (
            cycles::TITLES[i],
            if o.books[i].receipt {
                "外传 · 查收回信"
            } else {
                "外传 · 核对记录并签署"
            },
        ),
        Focus::Freight if o.freight.receipt => ("航图发行", "经营页查收签收单"),
        Focus::Freight if !o.freight.finished() => ("航图发行", "经营页核对经费并批运"),
        Focus::Freight => return None,
        Focus::Story if o.receipt => ("调查回执", "查收回信，继续航程"),
        Focus::Story if o.step < COUNT => (o.chapter().title, "证据齐备，查看调查结果"),
        Focus::Story => return None,
        Focus::Contract(g) => (o.order(g).title, "资料齐备，交付合约"),
    };
    let hint =
        current(log, o.focus).map_or_else(|| end.into(), |g| guide(log, f, o.focus, g).short);
    Some((title.into(), hint))
}

pub(in crate::voyage) fn managing(log: &Journal) -> bool {
    log.ops.focus == Focus::Freight
}

fn port_record(o: &Operations, n: usize) -> Sheet {
    let port = &charts::PORTS[n];
    let plan = o.freight.records[n].unwrap();
    Sheet {
        title: port.title.into(),
        sender: format!(
            "发行签收单   /   第 {} 站   ·   {}   ·   支出 {} CR",
            n + 1,
            plan.name(),
            plan.price(o)
        ),
        brief: port.brief.into(),
        goals: plan
            .shipment(n)
            .goals
            .iter()
            .map(|g| (true, g.label()))
            .collect(),
        result: format!(
            "{}\n\n长期条件   /   {}",
            plan.shipment(n).reply,
            plan.terms()
        ),
        ..default()
    }
}

fn freight_sheet(log: &Journal, f: &Flight) -> Sheet {
    let o = &log.ops;
    let freight = &o.freight;
    let n = freight.count();
    if freight.receipt {
        let mut s = port_record(o, n - 1);
        s.actions.push(Button::new(
            if freight.finished() {
                "查看航图网络"
            } else {
                "安排下一站"
            },
            freight.report(),
            Read(n),
        ));
        return s;
    }
    if freight.finished() {
        return Sheet {
            title: "航图发行".into(),
            sender: "新境开拓局   /   常设航图网络".into(),
            brief: freight.report(),
            goals: freight
                .records
                .iter()
                .enumerate()
                .map(|(i, p)| {
                    (
                        true,
                        format!("{}   ·   {}", charts::PORTS[i].title, p.unwrap().name()),
                    )
                })
                .collect(),
            result: "各站持续收购观测数据。随时接取轮班合约，或按 F4 登记自己的营地。".into(),
            actions: vec![
                Button::new("查看委托", "选择新的测绘或补给任务", Open(Page::Contracts)),
                Button::new("查看商港", "查询实时库存", Open(Page::Market)),
            ],
            ..default()
        };
    }
    let port = &charts::PORTS[n];
    let plan = freight.plan;
    let other = plan.other();
    let price = plan.price(o);
    let mut s = Sheet {
        title: port.title.into(),
        sender: format!(
            "航图发行   /   第 {} 站   ·   {}   /   预算 {} CR",
            n + 1,
            plan.name(),
            price
        ),
        brief: format!("{}\n签收后，{}。", port.brief, plan.terms()),
        goals: objectives(log, plan.shipment(n).goals, default()),
        ..default()
    };
    if let Some(goal) = current(log, Focus::Freight) {
        navigation(log, f, Focus::Freight, goal, &mut s);
    } else {
        let (reason, guild) = if plan == Plan::Bulk {
            ("由主站统一校准，节省分发成本。", 1)
        } else {
            ("增设备份，断联期间仍可查阅。", 2)
        };
        s.result = format!(
            "{reason}本次交由{}承运。发行政策已为{}的航次减免 40 CR。今后要求本站手动复测的新合约每单加 {} CR。签收后无法更换。",
            GUILDS[guild],
            GUILDS[o.policy().unwrap()],
            plan.premium()
        );
        if o.credits >= price {
            s.actions.push(
                Button::new(
                    "批准发运",
                    format!(
                        "{} · 支出 {} CR · {}声望 +1 · {}",
                        plan.name(),
                        price,
                        GUILDS[guild],
                        plan.terms()
                    ),
                    Ship(n, plan),
                )
                .confirm(true),
            );
        } else {
            s.actions.push(Button::new(
                "查看合约",
                format!("还差 {} CR，已取得的证据保留", price - o.credits),
                Open(Page::Contracts),
            ));
        }
    }
    s.actions.push(Button::new(
        format!("改看{}", other.name()),
        format!(
            "{} CR · 复测每单 +{} CR · {}",
            other.price(o),
            other.premium(),
            other.terms()
        ),
        Compare(n, other),
    ));
    s
}

fn book_record(o: &Operations, line: usize, i: usize) -> Sheet {
    let book = &o.books[line];
    let c = book.page(line, i);
    let d = &c.options[book.pick(i)];
    Sheet {
        sender: format!(
            "{} {:02} / {}   ·   +{} CR   ·   {}声望 +1",
            cycles::TITLES[line],
            i + 1,
            c.sender,
            c.pay,
            GUILDS[d.guild]
        ),
        title: c.title.into(),
        brief: c.brief.into(),
        goals: vec![(
            true,
            if i + 1 == cycles::LEN {
                format!(
                    "长期合作   /   {}",
                    o.clients(line)
                        .map(|c| c.label())
                        .collect::<Vec<_>>()
                        .join("   ·   ")
                )
            } else {
                format!("已签署   /   {}   ·   {}", d.label, d.effect)
            },
        )],
        result: format!("{}\n\n{}", c.result, d.reply),
        original: leaves::supplement(line, i, book.choices),
        ..default()
    }
}

fn book_sheet(log: &Journal, f: &Flight, line: usize) -> Option<Sheet> {
    let book = log.ops.books.get(line)?;
    let i = book.step;
    if book.receipt || i == cycles::LEN {
        let mut s = book_record(&log.ops, line, i - 1);
        if book.receipt {
            let (label, detail) = if i == cycles::LEN {
                ("合卷", "在档案页重读本次航程的选择和回信")
            } else {
                ("接收下一封", book.page(line, i).title)
            };
            s.actions.push(Button::new(label, detail, Next(line, i)));
        }
        return Some(s);
    }
    let c = book.page(line, i);
    let mut s = Sheet {
        sender: format!(
            "{}  {:02} / {:02}   ·   {}   ·   {} CR",
            cycles::TITLES[line],
            i + 1,
            cycles::LEN,
            c.sender,
            c.pay
        ),
        title: c.title.into(),
        brief: c.brief.into(),
        goals: objectives(log, c.goals, default()),
        ..default()
    };
    if let Some(g) = book.goal(log, line) {
        navigation(log, f, Focus::Book(line), g, &mut s);
    } else {
        s.result = c.result.into();
        for (p, d) in c.options.iter().enumerate() {
            s.actions.push(
                Button::new(
                    d.label,
                    if let Some(client) = agreements::offer(line, i, p) {
                        format!(
                            "{} · {}声望 +1\n结卷后{}",
                            d.effect,
                            GUILDS[d.guild],
                            client.label()
                        )
                    } else {
                        format!("{}   ·   {}声望 +1", d.effect, GUILDS[d.guild])
                    },
                    Bind(line, i, p),
                )
                .confirm(c.options.len() > 1),
            );
        }
    }
    Some(s)
}

fn field_sheet(log: &Journal, f: &Flight, index: usize) -> Option<Sheet> {
    let goal = expeditions::objective(index)?;
    let (body, _) = goal.target()?;
    let pay = if matches!(goal, Array(..)) { 30 } else { 15 };
    let done = goal.met(log, default());
    let mut s=Sheet{
        title:goal.label(),
        sender:format!("自由考察   /   {}   ·   首次 {} CR",instruments::overview(log),pay),
        brief:match goal {
            Signal(_)=>"射电脉冲经过漫长的传播，抵达接收机时还保持着周期。用舰首天线寻找可见脉冲源，保持指向，积累几个周期的信号。",
            Spectrum(_)=>"同一条氢谱线从不同速度的船上看，落在不同的频率上。在飞行中调谐接收机，找出偏移后的谱峰。",
            _=>"两只检波器，一次敲击。在地表选三处布点，量出振动走过两段路的时间。地势会改变实际传播距离。",
        }.into(),
        goals:vec![(done,if done {"数据已归档，可用于其他调查"}else{"现场操作 V · 无需签约，R 常规扫描不能替代"}.into())],
        target:Some(body),
        ..default()
    };
    if let Array(b, i) = goal
        && let Some(note) = notebooks::note(b, i)
    {
        s.brief = format!(
            "{}\n前队手记《{}》 · {}。{}",
            sites::get(b, i).field,
            note.title,
            if done {
                "已解锁，点「查阅原件」"
            } else {
                "在此完成三点测线解锁"
            },
            "手记来自周边踏勘，波速为本地模拟值。"
        );
        if done {
            s.original = Some(note);
        }
    }
    if done {
        s.result = format!(
            "{}\n\nV 打开对应仪器，按 N 挑战记录。复测保留较好结果，不重复计酬。",
            instruments::reading(log, goal)
        );
    } else {
        navigation(log, f, Focus::Field(index), goal, &mut s);
    }
    if done && log.ops.focus == Focus::Field(index) {
        s.actions
            .push(Button::new("结束跟踪", "保留考察结果", Track(Focus::Off)));
    }
    Some(s)
}

pub(in crate::voyage) fn local_observation(log: &Journal) -> usize {
    let b = log.ship.body;
    if b >= PORT_COUNT {
        return 0;
    }
    if let Some(i) = sites::near(log.eye())
        && let Some(slot) = (expeditions::OBS..expeditions::SLOTS)
            .find(|&n| expeditions::objective(n) == Some(Array(b, i)))
    {
        return slot;
    }
    2 * b + usize::from(log.ops.instruments.signal(b) && !log.ops.instruments.spectrum(b))
}

pub(in crate::voyage) fn pinned_page(log: &Journal) -> Page {
    match log.ops.focus {
        Focus::Book(_) => Page::Books,
        Focus::Contract(_) => Page::Contracts,
        Focus::Field(_) => Page::Field,
        Focus::Port(_) => Page::Market,
        Focus::Freight => Page::Projects,
        _ => Page::Story,
    }
}
pub(in crate::voyage) fn trade_summary(log: &Journal) -> String {
    log.ops.market.summary()
}
