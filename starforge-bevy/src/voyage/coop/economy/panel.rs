//! Cards read the replicated book. Prices shown for a remote port assume
//! one more jump, without intervening trades or other arriving pilots.
use super::*;

fn forecast(s: &State, b: usize) -> Port {
    let mut p = s.ports[b].clone();
    p.reset_one();
    p
}

fn offer<const ITEM: usize>(input: String) -> Order {
    let mut parts = input.split_whitespace();
    let n = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let unit = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    Order::Economy(Action::Post {
        item: ITEM,
        n,
        unit: if parts.next().is_none() { unit } else { 0 },
    })
}

const SELL: [fn(String) -> Order; ITEMS] =
    [offer::<0>, offer::<1>, offer::<2>, offer::<3>, offer::<4>];

fn trade_card(w: &World, id: Id, b: usize, i: usize, h: Hold, local: bool) -> Card {
    let s = &w.economy;
    let p = &s.ports[b];
    let good = GOODS[i];
    let buy = i == EXPORT[b];
    let verb = if buy { "买入" } else { "卖出" };
    let price = p.quote(b, i, 1, s.legs);
    let tag = price.map_or_else(
        || "本港额度用尽".to_owned(),
        |v| format!("{verb}首箱 {v} CR"),
    );
    let n = h.cargo[i];
    let free = p.free(b, i);
    let mut limit = free.min(if buy { h.capacity() - h.used() } else { n });
    let cash = w.pilots[&id].credits;
    while buy
        && p.quote(b, i, limit, s.legs)
            .is_some_and(|total| total > cash)
    {
        limit -= 1;
    }
    let relief = buy
        && h.used() == 0
        && price.is_some_and(|v| v > cash)
        && !h.relief
        && !s.offers.iter().any(|o| o.seller == id);
    let supply = if i < 3 {
        let ports = BODIES[..PORTS]
            .iter()
            .enumerate()
            .filter_map(|(b, body)| (EXPORT[b] == i).then_some(body.name))
            .collect::<Vec<_>>()
            .join("、");
        format!("出产港  /  {ports}")
    } else {
        let ([x, y], fee) = p.recipe(i).unwrap();
        format!(
            "加工一箱  /  {}和{}各一箱，费用 {fee} CR",
            GOODS[x], GOODS[y]
        )
    };
    let mut text = format!(
        "{}港{} {free} 箱。舱内 {n} 箱，总成本 {} CR。\n{supply}\n",
        BODIES[b].name,
        if buy { "余货" } else { "还收" },
        h.basis[i],
    );
    let mut destination = None;
    let next = s.legs.saturating_add(1);
    if n > 0 || (buy && (limit > 0 || relief)) {
        let amount = if n > 0 { n } else { limit.clamp(1, 3) };
        let best = (0..PORTS)
            .filter(|&d| d != b && i != EXPORT[d])
            .filter_map(|d| {
                let f = forecast(s, d);
                let sold = f.free(d, i).min(amount);
                f.quote(d, i, sold, next).map(|income| (income, sold, d))
            })
            .max();
        if let Some((income, sold, d)) = best {
            text.push_str(&format!(
                "直飞{}  /  预计卖出 {sold} 箱，收 {income} CR",
                BODIES[d].name
            ));
            let (source, cost) = if n > 0 {
                ("舱内现货", h.basis[i] * u32::from(sold) / u32::from(n))
            } else if relief {
                ("周转货物", 0)
            } else {
                ("新购这批", p.quote(b, i, sold, s.legs).unwrap())
            };
            let margin = i64::from(income) - i64::from(cost);
            text.push_str(&format!("，{source}毛利 {margin:+} CR"));
            text.push_str("。队友到港或交易后请重查。\n");
            destination = Some(d);
        }
    } else if i < 3
        && !buy
        && let Some((cost, d)) = (0..PORTS)
            .filter(|&d| i == EXPORT[d])
            .filter_map(|d| forecast(s, d).quote(d, i, 1, next).map(|price| (price, d)))
            .min()
    {
        text.push_str(&format!(
            "直飞{}  /  预计首箱 {cost} CR。\n",
            BODIES[d].name
        ));
        destination = Some(d);
    }
    if buy {
        text.push_str("每多买一箱涨 4 CR。本港不回购特产。");
        if limit == 0 && !relief {
            text.push_str(if free == 0 {
                "已售罄，跨星后补货。"
            } else if h.used() == h.capacity() {
                "联营舱已满，先卸货或扩舱。"
            } else {
                "经费不足，可售货或取回挂牌货物。"
            });
        }
    } else {
        text.push_str("每多卖一箱少收 4 CR。");
    }
    if n > 0 {
        text.push_str("\n玩家挂牌  /  输入箱数和每箱单价（1～999 CR），以空格隔开。货物立即托管，买家整批提走。撤单需返回本港。");
    }
    let mut card = Card::new(format!("{good}  ·  {n} 箱"), tag, text);
    if let Some(d) = destination {
        card = card.go(d, 0);
    }
    if !local {
        return card;
    }
    for count in 1..=limit {
        let total = p.quote(b, i, count, s.legs).unwrap();
        let effect = if buy {
            format!("装入{good}，共付 {total} CR")
        } else {
            let cost = h.basis[i] * u32::from(count) / u32::from(n);
            let margin = i64::from(total) - i64::from(cost);
            format!("收入 {total} CR，毛利 {margin:+} CR")
        };
        card = card.button(
            format!("{verb} {count} 箱"),
            effect,
            Order::Economy(Action::Trade {
                body: b,
                item: i,
                n: count,
                total,
            }),
        );
    }
    if relief {
        card = card.button(
            "领取周转货物",
            format!("免费装入{good}一箱，每航段一次"),
            Order::Economy(Action::Relief),
        );
    }
    if let Some(([x, y], fee)) = p.recipe(i) {
        card = card.button(
            format!("加工{good}"),
            format!("扣除{}、{}各一箱及 {fee} CR", GOODS[x], GOODS[y]),
            Order::Economy(Action::Refine(i)),
        );
    }
    if n > 0 {
        card = card.prompt(
            format!("挂牌{good}"),
            "填写「箱数 单价」，如 2 30 表示两箱共 60 CR",
            SELL[i],
        );
    }
    card
}

fn base_card(w: &World, id: Id, b: usize, here: bool, local: bool) -> Card {
    let s = &w.economy;
    let p = &s.ports[b];
    let own = p.owners.iter().filter(|&&owner| owner == id).count();
    let shares = p
        .owners
        .iter()
        .enumerate()
        .map(|(k, owner)| {
            let phase = if k < p.level() * 2 {
                "投产"
            } else {
                "在建"
            };
            format!("{}  ·  {phase}", w.pilots[owner].name)
        })
        .collect::<Vec<_>>()
        .join("，");
    let mut text = String::new();
    if !here {
        let f = forecast(s, b);
        let goods = GOODS
            .iter()
            .enumerate()
            .map(|(i, good)| {
                let verb = if i == EXPORT[b] { "出售" } else { "收购" };
                let price = f.quote(b, i, 1, s.legs.saturating_add(1)).unwrap();
                format!("{verb}{good}   {price} CR   ·   余 {} 箱", f.free(b, i))
            })
            .collect::<Vec<_>>()
            .join("\n");
        text.push_str(&format!(
            "直飞预报  /  首箱报价，其他船员行动后可能改变。\n{goods}\n\n"
        ));
    }
    text.push_str(&format!(
        "{}基地  /  已建 {} 级，剩余服务 {}/{SERVICE} 箱。每级增加一箱特产库存上限。\n",
        BODIES[b].name,
        p.level(),
        p.service
    ));
    if !shares.is_empty() {
        text.push_str(&format!("你的份额 {own}/{}  /  {shares}\n", p.owners.len()));
    }
    let next = p.next(b);
    if let Some((item, cost)) = next {
        let project = ["转运仓", "低温工坊", "精密船坞"][p.level()];
        text.push_str(&format!(
            "在建  /  {project}，已投 {}/2 份。每份交{}一箱和 {cost} CR，第二份交齐即投产。\n",
            p.owners.len() % 2,
            GOODS[item]
        ));
    }
    text.push_str(&format!("服务期间每级多付卖家 2 CR/箱，加工省 2 CR/批。本港每收一箱进口货消耗一次服务，港方另付每个投产份额 2 CR。\n剩余不超过 4 箱时，任何船员可交一箱{}维护。", GOODS[EXPORT[b]]));
    let mut card = Card::new(
        format!("{}{}", BODIES[b].name, if here { "基地" } else { "港预报" }),
        format!("{} 级  ·  你占 {own} 份", p.level()),
        text,
    );
    if !here {
        return card.go(b, 0);
    }
    if local {
        if let Some((item, cost)) = next {
            card = card.button(
                "投资一份",
                format!("消耗{}一箱及 {cost} CR，产权登记在本人名下", GOODS[item]),
                Order::Economy(Action::Invest(p.owners.len() as u8)),
            );
        }
        if p.level() > 0 && p.service <= 4 {
            card = card.button(
                "维护基地",
                format!("交一箱{}，补至 {SERVICE} 次服务", GOODS[EXPORT[b]]),
                Order::Economy(Action::Maintain),
            );
        }
    }
    card
}

pub(in crate::voyage) fn cards(w: &World, id: Id, live: &Live) -> Vec<Card> {
    let Some(r) = live.online.get(&id).filter(|r| r.body < PORTS) else {
        return vec![];
    };
    let b = r.body;
    let s = &w.economy;
    let h = s.holds.get(&id).copied().unwrap_or_default();
    let away = h.used() != 0 && h.body != b;
    let local = r.port && !away;
    let access = if away {
        format!(
            "货舱留在{}。请先返航取货，载货跨星需驾驶本舰完成跃迁。",
            BODIES[h.body].name
        )
    } else if !local {
        "只读  /  请回驾驶座，在离地至少 1 千米的手动飞行状态办理。".into()
    } else {
        format!(
            "{}港  /  出售{}，优先收购{}和{}。",
            BODIES[b].name, GOODS[EXPORT[b]], GOODS[NEED[b]], GOODS[REFINERY[b]]
        )
    };
    let mut overview = Card::new(
        "联营货舱",
        format!("{} / {} 箱", h.used(), h.capacity()),
        format!(
            "{access}\n远征账户 {} CR，累计分红 {} CR，待领 {} CR。此舱与 K 商贸分开。\n\n先选本港特产，买入两三箱，再标记外港。关窗对准航点，按 J 抵达后在同一货种下卖出。\n全队已跨星 {} 次。每次跨星，各港补一箱特产，每种进口货的收货额度恢复一箱。\n\n在有货的条目里输入箱数和单价，可委托港口向其他船员出售。每人最多同时挂牌两批。左栏本港基地下方有 {} 笔挂牌。",
            w.pilots[&id].credits,
            h.dividends,
            h.pending,
            s.legs,
            s.offers.len()
        ),
    );
    if away {
        overview = overview.go(h.body, 0);
    } else if local && let Some(fee) = UPGRADE.get(h.tier as usize) {
        overview = overview.button(
            "改装联营货舱",
            format!("支付 {fee} CR，增加三格舱位"),
            Order::Economy(Action::Expand),
        );
    }
    let mut out = vec![overview];
    let mut order = [0, 1, 2, 3, 4];
    order.swap(0, EXPORT[b]);
    for i in order {
        out.push(trade_card(w, id, b, i, h, local));
    }
    out.push(base_card(w, id, b, true, local));
    for o in s.offers.iter().rev() {
        let total = o.unit * u32::from(o.n);
        let good = GOODS[o.item];
        let name = BODIES[o.body].name;
        let mine = o.seller == id;
        let mut lot = Card::new(
            format!("挂牌 {} · {good} ×{}", o.serial, o.n),
            format!("{name}  ·  {total} CR"),
            format!(
                "{}号单  /  {}在{name}托管{good} {} 箱，单价 {} CR，整批 {total} CR。卖家离线仍可成交。\n须到{name}港办理，预留 {} 格联营舱位。",
                o.serial, w.pilots[&o.seller].name, o.n, o.unit, o.n
            ),
        );
        let free = h.capacity() - h.used();
        let mut blockers = Vec::new();
        if !mine && total > MAX_CREDITS - w.pilots[&o.seller].credits {
            blockers.push("卖家账户余量不足".to_owned());
        }
        if !mine && total > w.pilots[&id].credits {
            blockers.push(format!("还差 {} CR", total - w.pilots[&id].credits));
        }
        if free < o.n {
            blockers.push(format!("请再腾出 {} 格舱位", o.n - free));
        }
        if !blockers.is_empty() {
            lot.tag = format!("{name} · 暂停交接");
            lot.text
                .push_str(&format!("\n\n暂不能交接。{}。", blockers.join("，")));
        } else if b != o.body {
            lot = lot.go(o.body, 0);
        } else if local {
            lot = if mine {
                lot.button(
                    "撤回挂牌",
                    format!("将{}箱{good}取回联营货舱", o.n),
                    Order::Economy(Action::Recall(o.serial)),
                )
            } else {
                lot.button(
                    "整批买入",
                    format!("支付 {total} CR，提取{}箱{good}", o.n),
                    Order::Economy(Action::Take(o.serial)),
                )
            };
        }
        out.push(lot);
    }
    for d in (0..PORTS).filter(|&d| d != b) {
        out.push(base_card(w, id, d, false, false));
    }
    out
}
