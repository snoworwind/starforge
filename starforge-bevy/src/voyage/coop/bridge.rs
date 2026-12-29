//! The host assigns berths and delegation. The vessel owner integrates
//! flight inputs. Each traveler walks in the owner's local hull frame.
use super::*;
use std::time::Duration;
#[derive(Default)]
pub(in crate::voyage) struct Bridge {
    pub desk: bool,

    pub suspended: bool,

    pub tow: bool,

    pub gain: f32,
    pub link: String,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Fleet {
    pub(super) open: Vec<Id>,
    #[serde(default)]
    marks: BTreeMap<Id, (usize, usize)>,
    pub(super) berths: BTreeMap<Id, Id>,
    #[serde(default)]
    pub(super) embarkation: BTreeMap<Id, u64>,
    #[serde(default)]
    pub(super) delegates: BTreeMap<Id, Id>,
    #[serde(default)]
    pub(super) permits: BTreeMap<Id, u64>,
    power: BTreeMap<Id, u8>,
    #[serde(default)]
    prepared: BTreeMap<Id, Id>,
    sos: Vec<Id>,
    tugs: BTreeMap<Id, Id>,
    tow: BTreeMap<Id, Id>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(in crate::voyage) enum Action {
    Share(usize, usize),
    Unshare,
    Open(bool),
    Board(Id),
    Helm(Option<Id>),
    Leave,
    Power(Id, u8),
    Prepare(Id, u8),
    Recall(Id),
    Call(bool),
    Aid(Id),
    Offer(Id),
    Accept(Id),
    Release(Id),
    Service(Id),
    Manual,
}
use Action::*;
const SYSTEMS: [&str; 3] = ["均衡", "接收阵", "冷却回路"];
impl Fleet {
    pub(super) fn clear(&mut self) {
        *self = default();
    }
    fn remove(&mut self, id: Id) {
        self.marks.remove(&id);
        self.sos.retain(|&a| a != id);
        self.open.retain(|&a| a != id);
        for map in [
            &mut self.prepared,
            &mut self.berths,
            &mut self.delegates,
            &mut self.tugs,
            &mut self.tow,
        ] {
            map.retain(|&a, b| a != id && *b != id);
        }
        self.embarkation
            .retain(|rider, _| self.berths.contains_key(rider));
        self.power.remove(&id);
        self.permits
            .retain(|cap, _| self.delegates.contains_key(cap));
    }
    pub(super) fn safety(&mut self, live: &Live) {
        let pair = |a: &Id, b: &Id| live.online.get(a).zip(live.online.get(b));
        self.tow
            .retain(|a, b| pair(a, b).is_some_and(|(p, q)| p.in_range(*q, 36_000_000.)));
        self.tugs
            .retain(|a, b| pair(a, b).is_some_and(|(p, q)| p.near(*q)));
    }
    pub(super) fn dismiss(&mut self, id: Id) {
        self.prepared.retain(|_, operator| *operator != id);
    }
    pub(super) fn consume(&mut self, id: Id, mode: u8) {
        if self.power.get(&id) == Some(&mode) {
            self.prepared.remove(&id);
        }
    }
    fn can_prepare(&self, cap: Id, id: Id, role: u8, mode: u8) -> bool {
        self.power.get(&cap) == Some(&mode)
            && !self.prepared.contains_key(&cap)
            && (cap == id && !self.berths.values().any(|&c| c == cap)
                || cap != id && matches!((role, mode), (1, 1) | (3, 2)))
    }
    pub(super) fn parked(&self, id: Id) -> bool {
        self.berths.contains_key(&id) || self.tow.contains_key(&id)
    }
    pub(super) fn chief(&self, id: Id) -> Id {
        self.berths.get(&id).copied().unwrap_or(id)
    }
    fn towing(&self, id: Id) -> bool {
        self.tow.contains_key(&id) || self.tow.values().any(|&i| i == id)
    }
}
pub(super) fn valid(w: &World) -> bool {
    let f = &w.fleet;
    let known = |id| w.pilots.contains_key(id);
    f.embarkation.len() <= CAP
        && f.embarkation.keys().all(known)
        && f.permits.len() <= CAP
        && f.permits.keys().all(known)
        && f.open.len() <= CAP
        && f.marks
            .iter()
            .all(|(id, &(b, i))| known(id) && valid_mark(b, i))
        && f.delegates
            .iter()
            .all(|(cap, pilot)| f.berths.get(pilot) == Some(cap))
        && f.sos.len() <= CAP
        && f.open.iter().chain(&f.sos).all(known)
        && [&f.berths, &f.tow, &f.tugs]
            .iter()
            .all(|m| m.iter().all(|(a, b)| a != b && known(a) && known(b)))
        && f.prepared.iter().all(|(cap, op)| {
            known(cap)
                && known(op)
                && f.chief(*op) == *cap
                && matches!(f.power.get(cap), Some(1 | 2))
        })
        && f.power.iter().all(|(k, &v)| known(k) && v < 3)
        && f.berths
            .iter()
            .all(|(k, v)| !f.open.contains(k) && f.open.contains(v))
}
fn valid_mark(b: usize, i: usize) -> bool {
    b < BODIES.len() && i < sites::count(b).max(1)
}
pub(super) fn marks(w: &World, me: Id) -> Vec<Card> {
    w.fleet.marks.iter().map(|(&id,&(b,i))|{
        let site=sites::get(b,i).label;
        let mut card=Card::new(format!("航标 · {}",w.pilots[&id].name),format!("{} · {site}",BODIES[b].name),
            "编队建议航点。由驾驶员决定是否标记，仍需亲自对准并按 J。发布者撤回或断线后，此处的提议消失，已采纳的航点保留。").go(b,i);
        if me==id{card=card.button("撤回航标","移除本人的共享航标",Order::Bridge(Unshare));}
        card
    }).collect()
}
pub(super) fn apply(w: &mut World, id: Id, live: &Live, a: Action) -> Result<String, String> {
    let p = live.online[&id];
    let close = |i: Id| i != id && live.online.get(&i).is_some_and(|&r| p.near(r));
    let f = &mut w.fleet;
    let cap = f.chief(id);
    match a {
        Share(b, i)
            if live.online.len() > 1 && valid_mark(b, i) && f.marks.get(&id) != Some(&(b, i)) =>
        {
            f.marks.insert(id, (b, i));
            Ok(format!(
                "建议前往{} · {}，见值班台",
                BODIES[b].name,
                sites::get(b, i).label
            ))
        }
        Unshare if f.marks.remove(&id).is_some() => Ok("已撤回航标".into()),
        Open(true)
            if (p.flight || p.landed) && cap == id && !f.open.contains(&id) && !f.towing(id) =>
        {
            f.open.push(id);
            Ok("开放登舰。飞行中在 5 千米内对接，着陆后可从右舷外梯登舰".into())
        }
        Open(false) if f.open.contains(&id) => {
            f.open.retain(|&k| k != id);
            f.berths.retain(|_, v| *v != id);
            f.delegates.remove(&id);
            f.power.remove(&id);
            f.prepared.remove(&id);
            Ok("同舰席位已收回".into())
        }
        Board(other)
            if id != other
                && live.online.get(&other).is_some_and(|&r| p.can_board(r))
                && f.open.contains(&other)
                && !f.open.contains(&id)
                && cap == id
                && !f.towing(id)
                && !f.sos.contains(&id) =>
        {
            f.prepared.remove(&id);
            f.berths.insert(id, other);
            f.embarkation.insert(id, w.rev.saturating_add(1));
            Ok(format!(
                "登上 {} 的飞船。个人飞船和货物留在原地。",
                w.pilots[&other].name
            ))
        }
        Helm(Some(other))
            if f.berths.get(&other) == Some(&id) && live.online.contains_key(&other) =>
        {
            f.delegates.insert(id, other);
            f.permits.insert(id, w.rev.saturating_add(1));
            Ok(format!(
                "{} 可从副座协同驾驶。舰长输入优先。",
                w.pilots[&other].name
            ))
        }
        Helm(None) if f.delegates.remove(&id).is_some() => Ok("副座操纵已解除".into()),
        Leave if cap != id => {
            f.delegates.retain(|_, v| *v != id);
            f.dismiss(id);
            f.berths.remove(&id);
            Ok("已返回本舰".into())
        }
        Recall(other) if f.berths.get(&other) == Some(&id) => {
            f.delegates.retain(|_, v| *v != other);
            f.dismiss(other);
            f.berths.remove(&other);
            Ok("已收回该席位".into())
        }
        Prepare(expected, k)
            if cap == expected
                && matches!(k, 1 | 2)
                && f.can_prepare(cap, id, w.pilots[&id].role, k)
                && w.pilots[&cap].wear < 96
                && live.online.get(&cap).is_some_and(|r| !r.busy) =>
        {
            f.prepared.insert(cap, id);
            Ok(if k == 1 {
                "已校相，下次 R 扫描提速 40%"
            } else {
                "已预冷，下一航段损耗 3%"
            }
            .into())
        }
        Power(expected, k)
            if cap == expected
                && k < 3
                && (cap == id || w.pilots[&id].role == 2)
                && live.online.contains_key(&cap) =>
        {
            if k > 0 && w.pilots[&cap].wear >= 96 {
                return Err("回路已过热。请维护，或切回均衡供电。".into());
            }
            if f.power.get(&cap) != Some(&k) {
                f.prepared.remove(&cap);
            }
            f.power.insert(cap, k);
            Ok(format!(
                "{} · 供电转入{}",
                w.pilots[&cap].name, SYSTEMS[k as usize]
            ))
        }
        Call(true) if cap == id && p.flight && !f.sos.contains(&id) && !f.towing(id) => {
            f.sos.push(id);
            Ok(format!("{}上空发出求援信标", BODIES[p.body].name))
        }
        Call(false) if f.sos.contains(&id) => {
            f.sos.retain(|&a| a != id);
            f.tugs.remove(&id);
            Ok("求援已撤回".into())
        }
        Offer(target)
            if close(target)
                && cap == id
                && !f.towing(id)
                && f.sos.contains(&target)
                && !f.towing(target) =>
        {
            f.tugs.insert(target, id);
            Ok("已递交拖带申请，等待对方接缆".into())
        }
        Accept(tug)
            if close(tug)
                && f.tugs.get(&id) == Some(&tug)
                && f.sos.contains(&id)
                && !f.towing(id)
                && !f.towing(tug)
                && f.chief(tug) == tug
                && cap == id =>
        {
            f.tow.insert(id, tug);
            f.tugs.remove(&id);
            f.sos.retain(|&t| t != id);
            Ok("拖缆已接。任一方可释放，限同星飞行".into())
        }
        Release(t) if (id == t && f.tow.contains_key(&t)) || f.tow.get(&t) == Some(&id) => {
            f.tow.remove(&t);
            Ok("拖缆已释放".into())
        }
        Aid(target)
            if close(target)
                && cap == id
                && f.sos.contains(&target)
                && w.pilots[&target].wear > 0 =>
        {
            let material = economy::supply(w, id, p.body)?;
            w.pilots.get_mut(&target).unwrap().wear = 0;
            w.fleet.sos.retain(|&a| a != target);
            w.fleet.tugs.remove(&target);
            Ok(format!(
                "送达一箱{material}。{} 的回路恢复",
                w.pilots[&target].name
            ))
        }
        Service(expected)
            if cap == expected
                && w.pilots[&cap].wear > 0
                && (cap == id || w.pilots[&id].role == 2) =>
        {
            let payer = w.pilots.get_mut(&id).unwrap();
            payer.credits = payer
                .credits
                .checked_sub(12)
                .ok_or("需 12 CR，可改用应急检修")?;
            w.pilots.get_mut(&cap).unwrap().wear = 0;
            Ok("更换热沉，回路损耗归零".into())
        }
        Manual if cap == id && w.pilots[&id].wear >= 72 => {
            w.pilots.get_mut(&id).unwrap().wear = 48;
            f.power.remove(&id);
            f.prepared.remove(&id);
            Ok("断开增强供电，旁路散热恢复。损耗降至 48%".into())
        }
        Board(_) if p.landed => Err("请下船，步行至开放友舰的右舷外梯五米以内".into()),
        _ => Err("条件已改变。检查席位、工种、当前舰位与 5 千米对接距离".into()),
    }
}
pub(super) fn cards(w: &World, me: Id, l: &Live) -> Vec<Card> {
    let f = &w.fleet;
    let cap = f.chief(me);
    let c = &w.pilots[&cap];
    let mode = f.power.get(&cap).copied().unwrap_or(0) as usize;
    let mut home = Card::new(
        "舰桥席位",
        ROLES[w.pilots[&me].role as usize],
        format!(
            "当值舰长  /  {}    ·    {}    ·    损耗 {}%\n\n入舱   /   先开放登舰。两人就座后按 O 会合至 5 千米内，乘员选舰长呼号，点「登上友舰」。若两船已着陆，步行到友舰右舷外梯 5 米内按 F6。\n\n换班   /   F8 返回。WASD 行走，长按 E 乘梯。对准座椅或终端按 E。舰长选乘员呼号授权副座操纵。\n\n靠岸   /   从右舷外梯下船。返程按住 E 升入气闸，全员进入内舱后才能起飞。离舰归船会回到个人停泊位。",
            c.name, SYSTEMS[mode], c.wear
        ),
    );
    if let Some(pilot) = f.delegates.get(&cap) {
        home.text.push_str(&format!("\n\n获准操纵  /  {}。坐稳任一副座后，WASD 平移，方向键转向，空格和左 Ctrl 升降，X 制动。长按 L 请求着陆。",w.pilots[pilot].name));
        if cap == me {
            home = home.button(
                "收回操纵权",
                "解除副座输入，保留乘员资格",
                Order::Bridge(Helm(None)),
            );
        }
    }
    if cap != me {
        home = home.button("离舰归船", "回到自己停泊的飞船", Order::Bridge(Leave));
    } else if f.open.contains(&me) {
        home = home.button(
            "关闭登舰",
            "所有接入者回到各自的飞船",
            Order::Bridge(Open(false)),
        );
    } else {
        home = home.button(
            "开放登舰",
            "同意来客操作舱内设备。副座驾驶须另行授权",
            Order::Bridge(Open(true)),
        );
    }
    for (i, name) in ROLES.iter().enumerate() {
        home = home.button(
            format!("{name}值班"),
            "只更换本人的岗位，保留调查进度",
            Order::Role(i as u8),
        );
    }
    let mut power = Card::new(
        format!("供电与检修 · {:02} {}", cap, c.name),
        format!("损耗 {}%", c.wear),
        "每次实际跨星航行增加 12% 损耗。达到 96% 暂停增强供电，普通驾驶和个人仪器始终可用。\n\n接收阵加快 R 扫描，冷却回路在下次跨星时减轻损耗。同舰科研员可给下一次扫描校相，货运员可给下一段航行预冷。独航可亲自动手。舰长或同舰工程员可以改接供电。\n\n应急检修在损耗达到 72% 后免费可用。",
    );
    if cap == me || w.pilots[&me].role == 2 {
        for (i, s) in SYSTEMS.iter().enumerate() {
            power = power.button(
                *s,
                [
                    "无加成",
                    "常规扫描提速 25%，校相后再加 15%",
                    "跨星损耗降至 6%，预冷后降至 3%",
                ][i],
                Order::Bridge(Power(cap, i as u8)),
            );
        }
        if c.wear > 0 {
            power = power.button(
                "更换热沉",
                format!("本人支付 12 CR，清除 {} 的舰船损耗", c.name),
                Order::Bridge(Service(cap)),
            );
        }
        if cap == me && c.wear >= 72 {
            power = power.button(
                "应急检修",
                "免费，回到均衡供电，损耗降至 48%",
                Order::Bridge(Manual),
            );
        }
    }
    if mode > 0 && c.wear < 96 {
        let (label, benefit, role) = if mode == 1 {
            ("为下次扫描校相", "下次 R 扫描提速 40%", "科研")
        } else {
            ("预冷下一航段", "下一段跨星损耗降至 3%", "货运")
        };
        if let Some(op) = f.prepared.get(&cap) {
            power.text.push_str(&format!(
                "\n\n{} 已准备好。{benefit}。切换供电、准备人离席或换岗会取消。",
                w.pilots[op].name
            ));
        } else if f.can_prepare(cap, me, w.pilots[&me].role, mode as u8) {
            power = power.button(label, benefit, Order::Bridge(Prepare(cap, mode as u8)));
        } else {
            power
                .text
                .push_str(&format!("\n\n请同舰{role}员操作「{label}」。"));
        }
    }
    let mut help = Card::new(
        "求援与拖带",
        format!("{} 个信标", f.sos.len()),
        "驾驶座上发出信标。友舰接近后可以运来一箱联营原料修复回路，或提出拖带。接缆后关闭终端，拖船在本星缓慢飞行即可。\n\n双方都能放缆。切换天体、失联或超过安全距离会中止牵引。单人可在供电页自行检修。",
    );
    if let Some(&t) = f.tow.get(&me) {
        help = help.button(
            "释放拖缆",
            format!("离开 {} 的拖带", w.pilots[&t].name),
            Order::Bridge(Release(me)),
        );
    } else if f.sos.contains(&me) {
        if let Some(&t) = f.tugs.get(&me) {
            help = help.button(
                "同意接缆",
                format!("由 {} 牵引本舰", w.pilots[&t].name),
                Order::Bridge(Accept(t)),
            );
        }
        help = help.button(
            "撤回求援",
            "同时撤销未确认的拖带",
            Order::Bridge(Call(false)),
        );
    } else if cap == me {
        help = help.button("发出求援", "邀请友舰补给或拖带", Order::Bridge(Call(true)));
    }
    let mut out = vec![home, power, help];
    for (&id, r) in &l.online {
        if id == me {
            continue;
        }
        let peer = &w.pilots[&id];
        let near = l.online.get(&me).is_some_and(|p| p.can_board(*r));
        let state = if f.sos.contains(&id) {
            "求援"
        } else if f.open.contains(&id) {
            "开放登舰"
        } else {
            "编队中"
        };
        let mut card = Card::new(
            &peer.name,
            format!("{} · {state}", BODIES[r.body].name),
            format!(
                "{}值班  /  回路损耗 {}%\n\n{}。地面登舰请步行至对方右舷升降台。",
                ROLES[peer.role as usize],
                peer.wear,
                if near {
                    "已在登舰范围内"
                } else {
                    "请靠近外梯，或在飞行时按 O 会合"
                }
            ),
        )
        .go(r.body, r.site.unwrap_or(0));
        if f.open.contains(&id) && cap == me {
            card = card.button(
                "登上友舰",
                "本舰停泊，保留个人货舱。进入友舰后按 F8 返回现场",
                Order::Bridge(Board(id)),
            );
        }
        if f.berths.get(&id) == Some(&me) {
            if f.delegates.get(&me) != Some(&id) {
                card = card.button(
                    "授权副座驾驶",
                    format!(
                        "由 {} 从副座协助操纵，替换上一位副驾。舰长可随时收回。",
                        peer.name
                    ),
                    Order::Bridge(Helm(Some(id))),
                );
            }
            card = card.button("收回席位", "此人返回自己的舰船", Order::Bridge(Recall(id)));
        }
        if f.sos.contains(&id) {
            if peer.wear > 0 {
                card = card.button(
                    "送出维修补给",
                    "消耗一箱联营原料，清除友舰损耗",
                    Order::Bridge(Aid(id)),
                );
            }
            card = card.button("申请拖带", "等待友舰确认后才牵引", Order::Bridge(Offer(id)));
        }
        if f.tow.get(&id) == Some(&me) {
            card = card.button("解除拖带", "立即放缆", Order::Bridge(Release(id)));
        }
        out.push(card);
    }
    out
}

pub(super) fn purge(w: &mut World, id: Id) {
    w.fleet.remove(id);
}
pub(super) fn wear(w: &World, id: Id) -> u8 {
    let f = &w.fleet;
    if w.pilots[&id].wear >= 96 || f.power.get(&id) != Some(&2) {
        return 12;
    }
    if f.prepared.contains_key(&id) { 3 } else { 6 }
}
pub(super) fn tick(s: &Squad, pass: &mut Passport, f: &mut Flight, now: Instant) {
    let (w, _, id) = s.office.view();
    let fleet = &w.fleet;
    let get = |target| {
        s.office
            .peers()
            .iter()
            .find(|&(_, a)| *a == target)
            .and_then(|(conn, _)| s.peers.get(conn))
            .filter(|p| now.saturating_duration_since(p.received) < Duration::from_secs(2))
    };
    f.bridge.gain = if fleet.power.get(&id) == Some(&1) && w.pilots[&id].wear < 96 {
        if fleet.prepared.contains_key(&id) {
            1.4
        } else {
            1.25
        }
    } else {
        1.
    };
    let link = fleet.tow.get(&id).and_then(|&k| get(k));
    let stable = f.course.is_none()
        && pass.log.mode == Mode::Flight
        && pass.log.walker.is_none()
        && !f.boarding.busy()
        && f.gate.is_none();
    f.bridge.suspended = fleet.tow.contains_key(&id) && stable;
    f.bridge.tow = false;
    if let Some(lead) = link.filter(|_| stable) {
        let p = lead.pose.ship;
        if pass.log.ship.body == p.body
            && !lead.pose.landed
            && p.world().distance(pass.log.ship.world()) < 6000.
        {
            if !f.bridge.link.eq(&lead.name) {
                f.reset();
            }
            f.bridge.link = lead.name.clone();
            let mut pos = p;
            pos.advance(
                bevy::math::DQuat::from_rotation_y(f64::from(p.yaw))
                    * bevy::math::DVec3::new(0., 0., 230.),
            );
            pos.altitude = pos.altitude.max(terrain::height(pos.body, pos.up) + 150.);
            if pos.valid() {
                pass.log.ship = pos;
                f.bridge.suspended = false;
                f.bridge.tow = true;
            }
        }
    }
    if !f.bridge.tow {
        f.bridge.link.clear();
    }
}
impl Bridge {
    pub fn linked(&self) -> bool {
        self.suspended || self.tow
    }
}
