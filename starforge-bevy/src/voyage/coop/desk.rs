//! Expedition desk. Interface reads a snapshot. Buttons submit an intent.
use super::*;
use bevy_egui::egui::{self, Align2, Color32 as C, Rect, RichText, Ui, vec2};
const INK: C = C::from_rgb(223, 236, 244);
const CYAN: C = C::from_rgb(112, 220, 232);
const BLUE: C = C::from_rgb(20, 53, 68);
const GOLD: C = C::from_rgb(246, 192, 113);
const NIGHT: C = C::from_rgb(7, 17, 28);
const TABS: [&str; 6] = [
    "值班台",
    "联合调查",
    "九港联营",
    "同舰与救援",
    "公图",
    "日志",
];
type Confirm = (String, String, Order, u64, String, f64);
impl Desk {
    pub(in crate::voyage) fn cancel(&mut self) {
        self.confirm = None;
    }
}
#[derive(Default)]
pub(super) struct Desk {
    tab: usize,
    row: usize,
    input: String,
    confirm: Option<Confirm>,
}
fn cards(tab: usize, w: &World, l: &Live, id: Id) -> Vec<Card> {
    match tab {
        1 => science::cards(w, id, l),
        2 => economy::cards(w, id, l),
        3 => bridge::cards(w, id, l),
        4 => atlas::cards(w, id, l),
        5 => vec![Card::new(
            "共同航海簿",
            format!("最近 {} 项", w.notes.len()),
            if w.notes.is_empty() {
                "这里会保留最近四十八笔已经写入远征档的记录。".into()
            } else {
                w.notes.join("\n\n")
            },
        )],
        _ => {
            let mut list = vec![Card::new(
                "第一班",
                format!("{} 人在岗", l.online.len()),
                format!(
                    "{}\n{}\n\n一人出航    /    在「联合调查」领一站，按提示去现场。轨道站留在驾驶座，地标站下到舱外。长按 R，按卡片要求补齐仪器记录，留在原处按 F8 交回底片。全案可逐站独立完成。\n\n两人同航    /    按 O 打开通信。一人创建房间，另一人输入地址、端口和房间码。各领一站，或一人值守、一人载货。失联后其余队员可以接替。各处的「共享航标」会出现在值班台，供其他驾驶员标记。\n\n远征资产和航海簿由房主保存。K 终端里的故事、经费、货舱和发现始终属于你。投票、调电和交易须等房主回执。",
                    science::summary(w, id),
                    economy::summary(w, id)
                ),
            )];
            list.extend(bridge::marks(w, id));
            for (k, p) in &w.pilots {
                let where_at = l.online.get(k).map_or("离线", |r| BODIES[r.body].name);
                let mut c = Card::new(
                    &p.name,
                    format!("{} · {where_at}", ROLES[p.role as usize]),
                    format!(
                        "远征席位  {:02}     /     {}\n\n联营结余    {} CR\n回路损耗    {}%\n\n{}",
                        k,
                        where_at,
                        p.credits,
                        p.wear,
                        if *k == id {
                            "在「同舰与救援」换岗。"
                        } else {
                            "在 O 通信页可向对方呼叫或会合。"
                        }
                    ),
                );
                if let Some(r) = l.online.get(k) {
                    c = c.go(r.body, r.site.unwrap_or(0));
                }
                list.push(c);
            }
            list
        }
    }
}
fn label(ui: &mut Ui, text: impl Into<String>, col: C, size: f32) {
    ui.label(RichText::new(text).color(col).size(size));
}
fn pick(ui: &mut Ui, label: impl Into<String>, active: bool) -> bool {
    let t = RichText::new(label)
        .size(15.)
        .color(if active { NIGHT } else { INK });
    ui.add(
        egui::Button::new(t)
            .fill(if active { CYAN } else { BLUE })
            .min_size(vec2(64., 32.)),
    )
    .clicked()
}
pub(in crate::voyage) fn panel(ctx: &egui::Context, v: Rect, s: &mut Squad, f: &mut Flight) {
    let host = s.is_host();
    let online = s.connected();
    let o = &mut s.office;
    let mut d = std::mem::take(&mut o.desk);
    let mut next = None;
    let time = ctx.input(|i| i.time);
    let size = (v.size() - vec2(20., 20.)).min(vec2(1060., 710.));
    let frame = Rect::from_center_size(v.center(), size);
    egui::Area::new("sol.expedition".into())
        .order(egui::Order::Foreground)
        .fixed_pos(frame.min)
        .default_size(size)
        .movable(false)
        .show(ctx, |ui| {
            ui.set_min_size(size);
            ui.painter().rect_filled(v, 0, C::from_black_alpha(180));
            ui.painter().rect_filled(frame, 8, NIGHT);
            let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(frame.shrink(15.)));
            ui.set_clip_rect(frame.shrink(8.));
            ui.spacing_mut().item_spacing = vec2(7., 7.);
            ui.spacing_mut().button_padding = vec2(11., 6.);
            let ui = &mut ui;
            let (w, l, id) = o.view();
            let name = if host {
                "房主"
            } else if online {
                "联机"
            } else {
                "独航"
            };
            ui.horizontal_wrapped(|ui| {
                label(ui, "远征", CYAN, 23.);
                label(
                    ui,
                    format!(
                        "SOL   /   {name}   ·   {:02}  {}     {} CR",
                        id, w.pilots[&id].name, w.pilots[&id].credits
                    ),
                    GOLD,
                    15.,
                );
                if pick(ui, "通信  O", false) {
                    f.bridge.desk = false;
                    d.confirm = None;
                }
                if pick(ui, "返回  F8", false) {
                    f.bridge.desk = false;
                    f.panel = super::super::Panel::None;
                    d.confirm = None;
                }
            });
            if o.waiting() {
                label(ui, "等待房主签发名册与第一份远征记录…", GOLD, 17.);
                return;
            }
            ui.horizontal_wrapped(|ui| {
                for (i, t) in TABS.iter().enumerate() {
                    if pick(ui, *t, d.tab == i) && i != d.tab {
                        d = Desk {
                            tab: i,
                            ..default()
                        };
                    }
                }
            });
            ui.separator();
            let mut list = cards(d.tab, w, l, id);
            if d.tab==3 && let Some(c)=list.first_mut(){
                if !f.crew.manifest.is_empty(){
                    c.text=format!("{}\n\n{}", f.crew.manifest.join("    /    "), c.text);
                }
                if f.crew.lock && !f.crew.aboard(){c.text.insert_str(0,"起飞联锁生效   ·   请确认乘员都已进入内舱。\n");}
            }
            let h = (ui.available_height() - 57.).max(60.);
            let mut row = None;
            ui.horizontal_top(|ui| {
                let side = (size.x * 0.28).clamp(120., 280.);
                ui.allocate_ui_with_layout(vec2(side,h),egui::Layout::top_down(egui::Align::Min),|ui|{
                    ui.set_width(side);
                    egui::ScrollArea::vertical()
                        .id_salt(("crew-list", d.tab))
                        .max_height(h)
                        .show(ui, |ui| {
                            for (i, c) in list.iter().enumerate() {
                                let (rect, resp) = ui.allocate_exact_size(
                                    vec2(ui.available_width(), 56.),
                                    egui::Sense::click(),
                                );
                                ui.painter().rect_filled(
                                    rect,
                                    3,
                                    if i == d.row || resp.hovered() {
                                        BLUE
                                    } else {
                                        C::from_rgb(12, 30, 42)
                                    },
                                );
                                let pen =
                                    ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
                                for (y, t, col, sz) in [
                                    (16., &c.title, if i == d.row { CYAN } else { INK }, 16.),
                                    (39., &c.tag, if i == d.row { GOLD } else { CYAN }, 13.),
                                ] {
                                    pen.text(
                                        rect.left_top() + vec2(10., y),
                                        Align2::LEFT_CENTER,
                                        t,
                                        egui::FontId::proportional(sz),
                                        col,
                                    );
                                }
                                if resp.clicked() {
                                    row = Some(i);
                                }
                            }
                        });
                });
                if let Some(i) = row {
                    d.row = i;
                    d.input.clear();
                    d.confirm = None;
                }
                d.row = d.row.min(list.len().saturating_sub(1));
                let Some(c) = list.get(d.row) else {
                    return;
                };
                ui.allocate_ui_with_layout(vec2(ui.available_width(),h),egui::Layout::top_down(egui::Align::Min),|ui|{
                    ui.set_width(ui.available_width());
                    egui::ScrollArea::vertical()
                        .id_salt(("crew-card", d.tab, d.row, d.confirm.is_some()))
                        .max_height(h)
                        .show(ui, |ui| {
                            label(ui, &c.title, CYAN, 21.);
                            label(ui, &c.tag, GOLD, 14.);
                            ui.separator();
                            if let Some((title, effect, order, rev, card, when)) = d.confirm.clone() {
                                if c.title!=card {
                                    d.confirm=None;
                                    label(ui,"条目顺序有变，请重新选择。", GOLD,16.);
                                    return;
                                }
                                label(ui, format!("确认  /  {title}"), INK, 19.);
                                label(ui, effect, GOLD, 16.);
                                if let Some((a, _, _)) = &c.input
                                    && title == *a
                                {
                                    label(ui, &d.input, CYAN, 16.);
                                }
                                if rev != w.rev {
                                    label(ui, "队伍记录已更新。请取消后重新检查。", GOLD, 16.);
                                }
                                if pick(ui, "取消", false) {
                                    d.confirm = None;
                                }
                                ui.add_space(12.);
                                if rev == w.rev && ui.add_enabled_ui(time-when>=0.35,|ui| pick(ui,"签发指令",true)).inner {
                                    next = Some((order, rev));
                                    d.confirm = None;
                                }
                                return;
                            }
                            let berths=d.tab==3 && d.row==0;
                            if d.row==0 && matches!(d.tab,0|1|3){
                                super::plot::draw(ui,w,l,id,d.tab);
                            }
                            if berths{
                                ui.add_enabled_ui(!o.pending(),|ui|{
                                    for (a,e,cmd) in &c.controls{
                                        if !matches!(cmd,Order::Bridge(_)){continue}
                                        ui.horizontal_wrapped(|ui|{
                                            if pick(ui,a,true){
                                                d.confirm=Some((a.clone(),e.clone(),cmd.clone(),w.rev,c.title.clone(),time));
                                            }
                                            label(ui,e,INK,14.);
                                        });
                                    }
                                });
                                ui.separator();
                            }
                            label(ui, &c.text, INK, 16.);
                            ui.add_space(5.);
                            ui.horizontal_wrapped(|ui| {
                                for &(b, i) in &c.destinations {
                                    if !w.fleet.parked(id) && !f.bridge.linked() && pick(
                                        ui,
                                        format!(
                                            "标记 {}  /  {}",
                                            BODIES[b].name,
                                            sites::get(b, i).label
                                        ),
                                        false,
                                    ) {
                                        f.plot((b, i));
                                        f.notify("航点已标记，返回驾驶座对准后按 J");
                                        f.panel = super::super::Panel::None;
                                        f.bridge.desk = false;
                                    }
                                    if l.online.len()>1 && d.tab!=0 && !o.pending() && pick(ui,"共享航标",true){
                                        d.confirm=Some(("共享航标".into(),format!("建议编队前往{} · {}。替换我先前发布的航标，不移动任何船只。",BODIES[b].name,sites::get(b,i).label),Order::Bridge(bridge::Action::Share(b,i)),w.rev,c.title.clone(),time));
                                    }
                                }
                            });
                            ui.add_enabled_ui(!o.pending(), |ui| {
                                for (a, e, cmd) in &c.controls {
                                    if berths && matches!(cmd,Order::Bridge(_)){continue}
                                    ui.horizontal_wrapped(|ui| {
                                        if pick(ui, a, true) {
                                            d.confirm =
                                                Some((a.clone(), e.clone(), cmd.clone(), w.rev,c.title.clone(),time));
                                        }
                                        label(ui, e, INK, 14.);
                                    });
                                }
                                if let Some((a, e, make)) = &c.input {
                                    label(ui, e, INK, 15.);
                                    ui.add(
                                        egui::TextEdit::singleline(&mut d.input)
                                            .char_limit(24)
                                            .desired_width(225.)
                                            .text_color(INK),
                                    );
                                    if pick(ui, a, true) {
                                        d.confirm = Some((
                                            a.clone(),
                                            e.clone(),
                                            make(d.input.trim().to_owned()),
                                            w.rev,c.title.clone(),time,
                                        ));
                                    }
                                }
                            });
                        });
                });
            });
            let response = if o.notice.is_empty() {
                "左栏选条目，右栏可滚动。先核对内容，再签发。"
            } else {
                &o.notice
            };
            let foot = Rect::from_min_max(
                frame.left_bottom() + vec2(16., -53.),
                frame.right_bottom() - vec2(16., 5.),
            );
            let text = ui.painter().layout(
                response.into(),
                egui::FontId::proportional(15.),
                GOLD,
                foot.width(),
            );
            ui.painter()
                .with_clip_rect(foot)
                .galley(foot.min, text, GOLD);
        });
    if let Some((a, r)) = next {
        o.submit(a, r);
    }
    o.desk = d;
}
#[cfg(test)]
impl Desk {
    pub(super) fn select(&mut self, tab: usize) {
        self.tab = tab;
        self.row = 0;
    }
}
