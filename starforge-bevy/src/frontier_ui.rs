//! Guild terminal presentation. Mutations are dispatched after drawing so every
//! button sees the same inventory and progression snapshot for the frame.

use crate::{
    frontier::*,
    player::Player,
    quests::Quests,
    space::FlightMode,
    ui::{Panel, Research, UiState},
};
use bevy::prelude::*;
use bevy_egui::{EguiContexts, egui};

enum Action {
    Accept(usize),
    Deliver(usize),
    Cancel(usize),
    Route(String),
    Advance(String),
    Survey(String),
    Milestone(String),
    ResetBearings,
    Service(post::Service),
    Relay(usize, relay::Play),
}

const MINT: egui::Color32 = egui::Color32::from_rgb(112, 237, 219);
const MUTED: egui::Color32 = egui::Color32::from_rgb(167, 199, 216);
const AMBER: egui::Color32 = egui::Color32::from_rgb(255, 202, 112);
const RULE: egui::Color32 = egui::Color32::from_rgb(48, 83, 103);

fn card(ui: &mut egui::Ui, contents: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(egui::Color32::from_rgb(17, 36, 52))
        .stroke(egui::Stroke::new(1.0, RULE))
        .corner_radius(6)
        .inner_margin(11)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 5.0;
            contents(ui);
        });
}

/// Keep the text off the fill, including for tiny progress values. An empty
/// meter has no foreground at all, unlike egui's rounded progress capsule.
fn meter(ui: &mut egui::Ui, have: u32, need: u32, label: &str) {
    ui.horizontal(|ui| {
        ui.colored_label(MUTED, label);
        let width = ui.available_width().floor();
        if width < 48.0 {
            return;
        }
        let (track, _) = ui.allocate_exact_size(egui::vec2(width, 6.0), egui::Sense::hover());
        let ratio = (have as f32 / need.max(1) as f32).min(1.0);
        let painter = ui.painter();
        painter.rect_filled(track, 2, RULE);
        if ratio > 0.0 {
            let mut lit = track;
            lit.max.x = track.min.x + width * ratio;
            painter.rect_filled(lit, 2, MINT);
        }
    });
}

fn header(ui: &mut egui::Ui, f: &Frontier, p: &Player, tab: &mut usize, open: &mut bool) {
    use egui::{Color32, RichText, Stroke, Vec2, vec2};
    let rank = f.rank();
    let wide = ui.available_width() >= 460.0;
    ui.horizontal(|ui| {
        let (emblem, _) = ui.allocate_exact_size(Vec2::splat(30.0), egui::Sense::hover());
        let c = emblem.center();
        let paint = ui.painter();
        paint.circle_stroke(c, 11.0, Stroke::new(1.5, RULE));
        for direction in [Vec2::X, Vec2::Y] {
            paint.line_segment(
                [c - direction * 14.0, c + direction * 14.0],
                Stroke::new(1.5, MINT),
            );
        }
        paint.circle_filled(c, 5.0, MINT);
        paint.circle_filled(c + vec2(8.0, -8.0), 3.0, AMBER);
        ui.label(RichText::new("边疆公会").size(21.0).strong().color(MINT));
        if wide {
            ui.colored_label(MUTED, " /  探索终端");
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button("关闭").clicked() {
                *open = false;
            }
            if wide {
                ui.colored_label(AMBER, format!("Cr {}  ", p.credits));
            }
        });
    });
    ui.horizontal_wrapped(|ui| {
        ui.strong(RANKS[rank].0);
        if !wide {
            ui.colored_label(AMBER, format!("Cr {}", p.credits));
        }
        ui.colored_label(
            MUTED,
            format!(
                "  委托 {}    调查 {}/{}    远征 {}/{}    星灯 {}/{}",
                f.completed_orders,
                f.surveyed.len(),
                crate::data::BIOMES.len(),
                f.completed_routes(),
                EXPEDITIONS.len(),
                f.relay_count(),
                relay::STATIONS.len()
            ),
        );
    });
    if let Some((name, need)) = RANKS.get(rank + 1) {
        let start = RANKS[rank].1;
        meter(
            ui,
            f.reputation - start,
            need - start,
            &format!("声望 {} / {need}    下一级 {name}", f.reputation),
        );
    } else {
        ui.colored_label(
            MINT,
            format!("声望 {}   ·   已获得公会最高头衔", f.reputation),
        );
    }
    let columns = if ui.available_width() >= 455.0 { 5 } else { 3 };
    let width = ((ui.available_width() - 6.0 * (columns - 1) as f32) / columns as f32).floor();
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
        for (i, name) in ["补给委托", "远征故事", "生态图鉴", "里程碑", "星灯复联"]
            .iter()
            .enumerate()
        {
            let selected = *tab == i;
            let label = RichText::new(*name)
                .size(if width >= 82.0 { 15.0 } else { 13.0 })
                .color(if selected {
                    Color32::from_rgb(6, 35, 43)
                } else {
                    Color32::from_rgb(205, 226, 238)
                });
            let button = egui::Button::new(label)
                .fill(if selected {
                    MINT
                } else {
                    Color32::from_rgb(22, 44, 61)
                })
                .stroke(Stroke::NONE)
                .corner_radius(4);
            if ui.add_sized(vec2(width, 32.0), button).clicked() {
                *tab = i;
            }
        }
    });
}

fn cargo(ui: &mut egui::Ui, p: &Player, costs: &[(&str, i32)]) {
    if costs.is_empty() {
        return;
    }
    ui.horizontal_wrapped(|ui| {
        for (id, n) in costs {
            let have = p.inv.count_item(id);
            ui.colored_label(
                if have >= *n { MINT } else { AMBER },
                format!("{}  {have}/{n}  ", item_name(id)),
            );
        }
    });
}

fn postal_services(ui: &mut egui::Ui, f: &Frontier, action: &mut Option<Action>) {
    let open = f.post_open();
    if open {
        ui.small("风中邮局 · 可随时切换业务，仅结算时选中的一项生效。下方已含加成。");
    } else {
        ui.small("首发决定结局与本次奖金。之后可在「补给委托」免费切换长期加成。");
    }
    for service in post::Service::ALL {
        ui.horizontal_wrapped(|ui| {
            let selected = f.post.service == service;
            if ui.selectable_label(selected, service.name()).clicked() && !selected {
                *action = Some(Action::Service(service));
            }
            ui.colored_label(MINT, service.bonus());
            if !open {
                let (credits, research) = service.reward();
                ui.label(format!(
                    "首发 Cr {credits} / 数据 ×{research} · {}",
                    cargo_label(service.cargo())
                ));
            }
        });
    }
}

/// Use the same +X right, +Z up projection as the planetary map. Only draw
/// during the two active scan stages, using at most three pins and one player.
fn bearings(
    ui: &mut egui::Ui,
    f: &Frontier,
    p: &Player,
    seed: Option<u32>,
    limit: usize,
    action: &mut Option<Action>,
) {
    let points = &f.post.points;
    if points.len() >= limit {
        ui.colored_label(MINT, "已锁定信号，可以领取阶段奖励。");
        return;
    }
    if let Some(seed) = seed {
        if let Some(hint) = f.post_scan_hint(seed, p.pos.as_vec3().x, p.pos.as_vec3().z) {
            ui.colored_label(AMBER, hint);
        }
    } else {
        ui.label("请先降落并离开驾驶舱，再按 C 扫描。");
    }
    let Some(a) = points.first() else {
        return;
    };
    if seed == Some(a.seed) {
        let (response, painter) = ui.allocate_painter(
            egui::vec2(ui.available_width(), 126.0),
            egui::Sense::hover(),
        );
        let rect = response.rect;
        let origin = egui::vec2(a.x, -a.z);
        let player = egui::vec2(p.pos.as_vec3().x, -p.pos.as_vec3().z) - origin;
        let ab = points.get(1).map(|b| egui::vec2(b.x, -b.z) - origin);
        let center = ab.unwrap_or_default() * 0.5;
        let extent = center
            .length()
            .max((player - center).length())
            .max(post::GAP);
        let scale = (rect.width().min(rect.height()) * 0.5 - 14.0).max(1.0) / extent;
        let at = |v: egui::Vec2| rect.center() + (v - center) * scale;
        let pin = egui::Color32::from_rgb(101, 224, 212);
        let guide = egui::Stroke::new(1.5, egui::Color32::from_rgb(183, 157, 79));
        let color = egui::Color32::WHITE;
        let label = |pos, text| {
            painter.text(
                pos,
                egui::Align2::LEFT_CENTER,
                text,
                egui::FontId::proportional(12.0),
                pin,
            );
        };
        painter.rect_filled(rect, 5.0, egui::Color32::from_rgb(7, 17, 26));
        let start = at(egui::Vec2::ZERO);
        if let Some(ab) = ab {
            let dir = ab.normalized();
            let axis = dir * rect.width().max(rect.height());
            let side = egui::vec2(-dir.y, dir.x) * (post::GAP * scale);
            for offset in [side, -side] {
                painter.line_segment(
                    [rect.center() - axis + offset, rect.center() + axis + offset],
                    guide,
                );
            }
            let end = at(ab);
            painter.line_segment([start, end], egui::Stroke::new(2.0, pin));
            painter.circle_filled(end, 4.0, pin);
            label(end + egui::vec2(6.0, -5.0), "B");
        } else {
            painter.circle_stroke(start, post::GAP * scale, guide);
        }
        painter.circle_filled(start, 4.0, pin);
        label(start + egui::vec2(6.0, -5.0), "A");
        let forward = p.forward();
        let here = at(player);
        painter.circle_stroke(here, 6.0, egui::Stroke::new(2.0, color));
        painter.line_segment(
            [here, here + egui::vec2(forward.x, -forward.z) * 13.0],
            egui::Stroke::new(2.0, color),
        );
        ui.small("白圈与短线：你和朝向 · 越过任一金色边界后按 C · 上方为 +Z，与 M 地图一致");
    }
    ui.horizontal_wrapped(|ui| {
        if ui.small_button("清空测点，重新选址").clicked() {
            *action = Some(Action::ResetBearings);
        }
        ui.small("仅重测 A、B；不重置已结算阶段和生态图鉴。");
    });
}

const RELAY_TAB: usize = 4;

fn relay_board(
    ui: &mut egui::Ui,
    level: usize,
    circuit: &relay::Circuit,
    size: f32,
    action: &mut Option<Action>,
) {
    use egui::{Color32, Sense, Stroke, StrokeKind, Vec2, vec2};
    let station = &relay::STATIONS[level];
    let n = station.side;
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let painter = ui.painter();
    let stride = size / n as f32;
    let solved = circuit.solved(station);
    let gold = Color32::from_rgb(255, 202, 107);
    let mint = Color32::from_rgb(109, 237, 217);
    let steel = Color32::from_rgb(139, 171, 198);
    let well = Color32::from_rgb(6, 17, 29);
    let fault = Color32::from_rgb(255, 122, 100);
    let tick = ui.input(|i| (i.time * 0.75).fract() as f32);
    painter.rect_filled(rect, 6, well);
    for i in 0..n * n {
        let tile = egui::Rect::from_min_size(
            rect.min + vec2((i % n) as f32, (i / n) as f32) * stride,
            Vec2::splat(stride),
        );
        let center = tile.center();
        let movable = station.movable(i) && !solved;
        let on = circuit.online & (1 << i) != 0;
        let response = ui.interact(
            tile,
            ui.id().with(("relay", level, i)),
            if movable {
                Sense::click()
            } else {
                Sense::hover()
            },
        );
        if movable {
            response.widget_info(|| {
                egui::WidgetInfo::labeled(
                    egui::WidgetType::Button,
                    ui.is_enabled(),
                    format!(
                        "旋转第 {} 行第 {} 列，{}",
                        i / n + 1,
                        i % n + 1,
                        if on { "通电" } else { "断电" }
                    ),
                )
            });
            if response.clicked() || response.secondary_clicked() {
                *action = Some(Action::Relay(
                    level,
                    relay::Play::Turn {
                        cell: i,
                        clockwise: !(response.secondary_clicked()
                            || ui.input(|i| i.modifiers.shift)),
                    },
                ));
            }
        }
        let highlight = movable && (response.hovered() || response.has_focus());
        if movable {
            response.on_hover_cursor(egui::CursorIcon::PointingHand);
        }
        let fill = if on {
            Color32::from_rgb(17, 60, 67)
        } else {
            Color32::from_rgb(22, 41, 58)
        };
        let node = if on { mint } else { steel };
        let inset = tile.shrink(2.0);
        painter.rect_filled(inset, 5, fill);
        if highlight {
            painter.rect_stroke(inset, 5, Stroke::new(2.0, gold), StrokeKind::Inside);
        }
        for (d, v) in [-Vec2::Y, Vec2::X, Vec2::Y, -Vec2::X]
            .into_iter()
            .enumerate()
        {
            if circuit.ports[i] & (1 << d) == 0 {
                continue;
            }
            let broken = circuit.faults[i] & (1 << d) != 0;
            let end = center + v * (stride * 0.5 - if broken { 6.0 } else { 0.0 });
            painter.line_segment([center, end], Stroke::new(if on { 4.0 } else { 2.0 }, node));
            if broken {
                let bar = vec2(-v.y, v.x) * 5.0;
                painter.line_segment([end - bar, end + bar], Stroke::new(3.0, fault));
            } else if on && !solved && tick < 0.75 {
                painter.circle_filled(center.lerp(end, tick / 0.75), 2.0, Color32::WHITE);
            }
        }
        if station.source == i {
            painter.circle_filled(center, 12.0, well);
            painter.circle_stroke(center, 11.0, Stroke::new(1.5, gold));
            for v in [Vec2::Y, Vec2::X] {
                painter.line_segment([center - v * 7.0, center + v * 7.0], Stroke::new(2.0, gold));
            }
            painter.circle_filled(center, 4.0, gold);
        } else if circuit.ports[i].count_ones() == 1 {
            let lamp = egui::Rect::from_center_size(center, Vec2::splat(15.0));
            painter.rect_filled(lamp, 2, if on { mint } else { well });
            painter.rect_stroke(lamp, 2, Stroke::new(2.0, node), StrokeKind::Inside);
        } else if station.movable(i) {
            painter.circle_filled(center, 5.0, well);
            painter.circle_stroke(center, 5.0, Stroke::new(2.0, node));
        }
    }
}

fn relay_panel(
    ui: &mut egui::Ui,
    f: &Frontier,
    p: &Player,
    selected: &mut usize,
    action: &mut Option<Action>,
) {
    use relay::{PAR_BONUS, Play, STATIONS};
    let done = f.relay_count();
    let last = done.min(STATIONS.len() - 1);
    *selected = (*selected).min(last);
    ui.horizontal_wrapped(|ui| {
        ui.strong(format!("复联 {done}/{}", STATIONS.len()));
        for (i, s) in STATIONS.iter().enumerate() {
            let suffix = if i < done {
                "  已点亮"
            } else if i > done {
                "  未解锁"
            } else {
                ""
            };
            if ui
                .add_enabled(
                    i <= last,
                    egui::Button::selectable(
                        *selected == i,
                        format!("0{}  {}{suffix}", i + 1, s.name),
                    ),
                )
                .clicked()
            {
                *selected = i;
            }
        }
    });
    let level = *selected;
    let station = &STATIONS[level];
    let run = f.relays.get(level).copied().unwrap_or_default();
    let circuit = station.circuit(run);
    let solved = circuit.solved(station);
    let n = station.side * station.side;
    let faults: u32 = circuit.faults.iter().map(|m| m.count_ones()).sum();
    let mut details = |ui: &mut egui::Ui, action: &mut Option<Action>| {
        ui.spacing_mut().item_spacing.y = 5.0;
        let mint = egui::Color32::from_rgb(112, 238, 218);
        ui.colored_label(
            mint,
            if run.best > 0 {
                station.reply
            } else {
                station.distress
            },
        );
        if !solved {
            ui.label("转动空心圆，让金色电源接通全部格子，消除红色断口。");
            ui.small("左键顺时针  ·  右键或 Shift + 左键逆时针");
        } else if run.best == 0 {
            ui.label("线路已接通。点亮星灯即可收到回信。缺少物资时，可以先离开终端去制作。");
        } else if run.moves < run.best {
            ui.label("接线完成。更新纪录后将保存新成绩。");
        } else if level < last {
            ui.label("本次救援已完成。可前往下一站或重新接线挑战步数。");
        } else {
            ui.label("四座星灯已全部点亮。选择任一站点可查看回信或重新挑战。");
        }
        ui.separator();
        ui.label(format!(
            "通电 {}/{n}  ·  断口 {faults}  ·  已转 {} 步",
            circuit.online.count_ones(),
            run.moves
        ));
        if run.best == 0 {
            cargo(ui, p, station.parts);
            ui.small(format!(
                "首次修复  Cr {}  ·  研究数据 ×{}  ·  声望 +{}",
                station.credits, station.data, station.rep
            ));
        } else {
            ui.small(format!("最佳 {} 步  ·  重试不消耗物资", run.best));
        }
        if run.best != station.par {
            ui.small(format!(
                "挑战 {} 步  ·  额外 Cr {PAR_BONUS}，可重试补领",
                station.par
            ));
        } else {
            ui.colored_label(mint, format!("{} 步挑战完成  ·  奖金已领取", station.par));
        }
        let first = run.best == 0;
        let ready = solved
            && if first {
                p.inv.has_items(station.parts)
            } else {
                run.moves < run.best
            };
        let submit = if !first {
            "更新纪录"
        } else if station.parts.is_empty() {
            "点亮星灯"
        } else if solved && !ready {
            "等待物资"
        } else {
            "交付并点亮"
        };
        ui.horizontal_wrapped(|ui| {
            if ui.add_enabled(ready, egui::Button::new(submit)).clicked() {
                *action = Some(Action::Relay(level, Play::Submit));
            }
            if ui
                .add_enabled(run.moves > 0, egui::Button::new("重新接线"))
                .clicked()
            {
                *action = Some(Action::Relay(level, Play::Reset));
            }
            if level < last && ui.button("下一站").clicked() {
                *selected += 1;
            }
        });
    };
    let width = ui.available_width();
    if width >= 530.0 {
        ui.horizontal_top(|ui| {
            relay_board(ui, level, &circuit, (width * 0.45).min(320.0), action);
            ui.add_space(8.0);
            ui.vertical(|ui| details(ui, action));
        });
    } else {
        relay_board(ui, level, &circuit, width.clamp(120.0, 300.0), action);
        details(ui, action);
    }
}

pub fn panel_system(
    mut contexts: EguiContexts,
    mut ui_state: ResMut<UiState>,
    mut quests: ResMut<Quests>,
    mut player: Query<&mut Player>,
    research: Res<Research>,
    game: Res<crate::space::SpaceGame>,
    world: Res<crate::world::World>,
    mode: Res<FlightMode>,
    mut selected_relay: Local<Option<usize>>,
    sfx: Res<crate::audio::Sfx>,
    mut commands: Commands,
) {
    if ui_state.panel != Panel::Frontier {
        *selected_relay = None;
        return;
    }
    let Ok(ctx) = contexts.ctx_mut() else { return };
    if !crate::ui::egui_fonts_ready(ctx) {
        return;
    }
    let Ok(mut p) = player.single_mut() else {
        return;
    };
    let mut action = None;
    let mut tab = ui_state.frontier_tab;
    let mut open = true;
    let f = &quests.frontier;
    let rank = f.rank();
    let post_was_open = f.post_open();
    let screen = ctx.content_rect();
    egui::Window::new("边疆公会 · 探索终端")
        .fade_in(false)
        .title_bar(false)
        .collapsible(false)
        .frame(egui::Frame::window(&ctx.style_of(egui::Theme::Dark))
            .fill(egui::Color32::from_rgb(9, 22, 35))
            .stroke(egui::Stroke::new(1.0, egui::Color32::from_rgb(54, 113, 129)))
            .inner_margin(14))
        .default_width(740.0)
        .max_width((screen.width() - 32.0).max(260.0))
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.visuals_mut().override_text_color = Some(egui::Color32::from_rgb(225, 235, 244));
            ui.spacing_mut().item_spacing = egui::vec2(8.0, 7.0);
            ui.style_mut().text_styles.insert(egui::TextStyle::Body, egui::FontId::proportional(15.0));
            ui.style_mut().text_styles.insert(egui::TextStyle::Button, egui::FontId::proportional(15.0));
            ui.spacing_mut().button_padding = egui::vec2(10.0, 5.0);
            ui.style_mut().text_styles.insert(egui::TextStyle::Small, egui::FontId::proportional(13.0));
            header(ui, f, &p, &mut tab, &mut open);
            if p.creative() { ui.colored_label(AMBER, "创造模式可浏览内容；生存模式中可接受任务与领取奖励。"); }
            let body_height = (screen.height() - ui.min_rect().height() - 104.0).max(100.0);
            ui.add_enabled_ui(!p.creative() && !p.dead, |ui| {
                egui::ScrollArea::vertical().id_salt(("frontier_scroll", tab)).max_height(body_height).show(ui, |ui| {
                    ui.set_max_width((ui.available_width() - 12.0).max(100.0));
                    match tab {
                        0 => {
                            if f.relays.is_empty() || !post_was_open {
                                ui.horizontal_wrapped(|ui| {
                                    if f.relays.is_empty() && ui.button("星灯复联  /  首站免费").clicked() {
                                        tab = RELAY_TAB;
                                    }
                                    if !post_was_open && ui.button("风中邮局  /  解锁委托加成").clicked() {
                                        tab = 1;
                                    }
                                });
                            }
                            if post_was_open { postal_services(ui, f, &mut action); }
                            let (available, offers) = f.board(game.galaxy.seed, &research.techs);
                            ui.colored_label(MUTED, format!("已解锁 {available}/{} 种订单    ·    最多同时接 3 单    ·    跨星系交付，无时限，取消不扣物资",CONTRACTS.len()))
                                .on_hover_text("提高公会等级并研究科技可解锁更多订单。");
                            for (slot, offer) in offers.into_iter().enumerate() {
                                let Some(c) = offer else { continue; };
                                ui.push_id(slot, |ui| {
                                    card(ui, |ui| {
                                        let accepted = f.active[slot].is_some();
                                        ui.horizontal_wrapped(|ui| {
                                            ui.heading(c.title);
                                            ui.colored_label(if accepted {AMBER} else {MINT}, if accepted {"进行中"} else {"可接取"});
                                            ui.colored_label(MUTED, format!("  {}  /  {} 级", c.client, c.rank + 1));
                                        });
                                        ui.label(c.desc);
                                        cargo(ui, &p, c.cargo);
                                        let (credits, research) = f.order_reward(c);
                                        ui.horizontal_wrapped(|ui| {
                                            ui.colored_label(MUTED, format!("奖励  Cr {credits}    研究数据 ×{research}    声望 +{}    ", 8 + c.rank * 4));
                                            if accepted {
                                                if ui.add_enabled(p.inv.has_items(c.cargo), egui::Button::new("交付物资并结算")).clicked() { action = Some(Action::Deliver(slot)); }
                                                if ui.small_button("取消委托").clicked() { action = Some(Action::Cancel(slot)); }
                                            } else if ui.button("接受委托").clicked() { action = Some(Action::Accept(slot)); }
                                        });
                                    });
                                });
                                ui.add_space(8.0);
                            }
                        }
                        1 => {
                            ui.label("交付消耗背包物资。测向、建设和事件只计本阶段的新行动；图鉴报告与科技可用已有成果。切换追踪保留所有进度。");
                            for route in EXPEDITIONS {
                                ui.push_id(route.id, |ui| { card(ui, |ui| {
                                    let stage = f.routes.get(route.id).map(|p| p.stage);
                                    let done = stage.is_some_and(|s| s >= route.steps.len());
                                    ui.heading(format!("{}{}", if done { "已完成 · " } else { "" }, route.name));
                                    ui.label(route.desc);
                                    if route.id == post::ROUTE.id && done {
                                        ui.colored_label(MINT, format!("结局 · {}：{}", f.post.ending.name(), f.post.ending.epilogue()));
                                        if ui.button("切换邮局业务 → 补给委托").clicked() { tab = 0; }
                                    } else if route.id == post::ROUTE.id {
                                        ui.small("入门推荐 · 初始星球即可完成 · 首发二选一：更多信用点或研究数据");
                                    } else {
                                        let (credits, data, rep) = f.route_reward(route, route.steps.len() - 1);
                                        ui.small(format!("要求：{} · 终章奖励 Cr {credits} / 研究数据 ×{data} / 声望 +{rep}", RANKS[route.rank].0));
                                    }
                                    if let Some(stage) = stage && let Some(step) = route.steps.get(stage) {
                                        ui.label(egui::RichText::new(format!("阶段 {}/{} · {}", stage + 1, route.steps.len(), step.title)).strong());
                                        if matches!(step.goal, Goal::Bearings(3)) && f.post.points.len() < 2 {
                                            ui.label("重新选址：按 C 记录起点 A，直走至少 64m 再扫描 B。唱机已修好，不用再次交付。");
                                        } else {
                                            ui.label(step.story);
                                        }
                                        match step.goal {
                                            Goal::Bearings(limit) => bearings(ui, f, &p, (*mode == FlightMode::Planet).then_some(world.seed), limit, &mut action),
                                            Goal::Dispatch => {
                                                postal_services(ui, f, &mut action);
                                                ui.small("熔炉可把铜矿石、铁矿石和沙分别烧成铜锭、铁锭和玻璃。用碳制碳板块，铜锭制铜线圈，线圈加铁锭制电路板。");
                                            }
                                            _ => {}
                                        }
                                        cargo(ui, &p, f.delivery(step.goal));
                                        let (have, need) = f.route_progress(route, &p, &quests.placed, &research.techs);
                                        meter(ui, have, need, &format!("阶段进度  {have} / {need}"));
                                        let (credits, data, rep) = f.route_reward(route, stage);
                                        ui.small(format!("本阶段奖励：Cr {credits} · 研究数据 ×{data} · 声望 +{rep}"));
                                        let button = match step.goal {
                                            Goal::Dispatch => format!("交付并锁定结局：{}", f.post.service.name()),
                                            Goal::Deliver(_) => "交付物资并领取奖励".into(),
                                            _ => "完成阶段并领取奖励".into(),
                                        };
                                        if ui.add_enabled(have >= need, egui::Button::new(button)).clicked() { action = Some(Action::Advance(route.id.into())); }
                                    }
                                    if !done && ui.add_enabled(rank >= route.rank, egui::Button::new(if stage.is_none() { "开始远征" } else if f.tracked.as_deref() == Some(route.id) { "正在追踪" } else { "追踪这条远征" })).clicked() {
                                        action = Some(Action::Route(route.id.into()));
                                    }
                                    ui.collapsing("查看完整路线", |ui| { for (i, step) in route.steps.iter().enumerate() {
                                        ui.label(format!("{}. {} — {}", i + 1, step.title, step.story));
                                        if let Goal::Deliver(costs) = step.goal { ui.small(cargo_label(costs)); }
                                        if let Goal::Dispatch = step.goal {
                                            for service in post::Service::ALL {
                                                ui.small(format!("{} · {} · {}", service.name(), cargo_label(service.cargo()), service.bonus()));
                                            }
                                        }
                                    }});
                                }); });
                                ui.add_space(8.0);
                            }
                        }
                        2 => {
                            ui.label("在地面按 C 扫描。同一生态需要 3 个调查点：同一星球上两两相距至少 64m，也可在不同星球采样。集齐后在此交付样本，每种生态奖励一次。");
                            for biome in crate::data::BIOMES {
                                let Some((item, n, lore)) = survey_spec(biome.key) else { continue; };
                                let count = f.samples.get(biome.key).map_or(0, Vec::len);
                                let done = f.surveyed.contains(biome.key);
                                ui.push_id(biome.key, |ui| { card(ui, |ui| {
                                    ui.heading(format!("{}{} · 扫描 {count}/3", if done { "已归档 · " } else { "" }, biome.name));
                                    ui.label(lore);
                                    if !done {
                                        cargo(ui, &p, &[(item, n)]);
                                        let hazardous = biome.haz.is_some();
                                        ui.small(format!("奖励：Cr {} · 研究数据 ×{} · 声望 +15", if hazardous {450} else {250}, if hazardous {6} else {4}));
                                        if ui.add_enabled(count >= 3 && p.inv.count_item(item) >= n, egui::Button::new("提交样本与调查报告")).clicked() { action = Some(Action::Survey(biome.key.into())); }
                                    }
                                }); });
                            }
                        }
                        RELAY_TAB => relay_panel(ui, f, &p, selected_relay.get_or_insert_with(|| f.relay_count()), &mut action),
                        _ => {
                            ui.label("成就奖励需要手动领取，每项仅可领取一次。事件从本次版本的游戏记录开始累计。");
                            for m in MILESTONES {
                                let count = f.milestone_progress(m);
                                let claimed = f.milestones.contains(m.id);
                                ui.push_id(m.id, |ui| { card(ui, |ui| {
                                    ui.heading(m.name);
                                    ui.label(m.desc);
                                    meter(ui, count, m.need, &format!("进度  {count} / {}", m.need));
                                    ui.small(format!("奖励：Cr {} · 研究数据 ×{}", m.credits, m.data));
                                    if ui.add_enabled(count >= m.need && !claimed, egui::Button::new(if claimed { "已领取" } else { "领取奖励" })).clicked() { action = Some(Action::Milestone(m.id.into())); }
                                }); });
                            }
                        }
                    }
                });
            });
            ui.separator();
            ui.small("L / Esc 关闭    F5 保存    C 地面调查    M 地图    ·    交付仅扣背包物资，空间不足时保留进度");
        });
    ui_state.frontier_tab = tab;
    if !open {
        ui_state.close_panel();
    }
    if let Some(action) = action {
        let credits = p.credits;
        let data = p.inv.count_item("data");
        // Disjoint fields: expedition counters read placement totals while the
        // persisted frontier record is updated.
        let Quests {
            frontier, placed, ..
        } = &mut *quests;
        let result = match action {
            Action::Accept(slot) => frontier.accept(slot, game.galaxy.seed, &research.techs),
            Action::Deliver(slot) => frontier.finish_order(slot, &mut p),
            Action::Cancel(slot) => {
                frontier.cancel(slot);
                Ok(())
            }
            Action::Route(id) => frontier.start_route(&id, placed),
            Action::Advance(id) => frontier.advance_route(&id, &mut p, placed, &research.techs),
            Action::Survey(id) => frontier.submit_survey(&id, &mut p),
            Action::Milestone(id) => frontier.claim_milestone(&id, &mut p),
            Action::ResetBearings => frontier.reset_bearings(),
            Action::Service(service) => frontier.set_service(service),
            Action::Relay(level, play) => {
                let submit = matches!(play, relay::Play::Submit);
                let result = frontier.play_relay(level, play, &mut p);
                if result.is_ok() {
                    let station = &relay::STATIONS[level];
                    let connected = station.circuit(frontier.relays[level]).solved(station);
                    let cue = if submit {
                        &sfx.coin
                    } else if connected {
                        &sfx.research
                    } else {
                        &sfx.click
                    };
                    crate::audio::play(&mut commands, cue.clone(), 0.4, None);
                    if !submit {
                        return;
                    }
                }
                result
            }
        };
        match result {
            Ok(()) => {
                if frontier.rank() > rank {
                    p.toast(format!(
                        "公会晋升：{}！新委托与远征已解锁",
                        RANKS[frontier.rank()].0
                    ));
                }
                if !post_was_open && frontier.post_open() {
                    p.toast(format!(
                        "风中邮局开张 · {} · {}",
                        frontier.post.service.name(),
                        frontier.post.service.bonus()
                    ));
                }
                if p.credits > credits {
                    let reward = p.credits - credits;
                    let research_reward = p.inv.count_item("data") - data;
                    if research_reward > 0 {
                        p.toast(format!(
                            "公会结算  +Cr {reward} · 研究数据 +{research_reward}"
                        ));
                    } else {
                        p.toast(format!("星灯步数挑战完成  +Cr {reward}"));
                    }
                } else {
                    p.toast("公会记录已更新");
                }
            }
            Err(message) => p.toast(message),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, PointerButton, RawInput, pos2};

    #[test]
    fn harbor_is_playable_with_both_mouse_buttons() {
        let ctx = egui::Context::default();
        let mut f = Frontier::default();
        let mut p = Player::new(crate::data::Difficulty::Normal);
        let station = &relay::STATIONS[0];
        let frame = |f: &Frontier, events| {
            let mut action = None;
            let circuit = station.circuit(f.relays.first().copied().unwrap_or_default());
            let mut output = ctx.run_ui(
                RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    relay_board(ui, 0, &circuit, 300.0, &mut action);
                },
            );
            // This input-only test has no renderer to consume texture updates.
            output.textures_delta.clear();
            action
        };
        // First pass registers hit rectangles. Three 100-point tiles per row.
        assert!(frame(&f, vec![]).is_none());
        for (pos, button) in [
            (pos2(250.0, 50.0), PointerButton::Primary),
            (pos2(250.0, 150.0), PointerButton::Primary),
            (pos2(50.0, 250.0), PointerButton::Secondary),
        ] {
            let mouse = |pressed| Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers: egui::Modifiers::default(),
            };
            assert!(frame(&f, vec![Event::PointerMoved(pos), mouse(true)]).is_none());
            let Some(Action::Relay(level, play)) = frame(&f, vec![mouse(false)]) else {
                panic!("missing click at {pos:?}");
            };
            f.play_relay(level, play, &mut p).unwrap();
        }
        f.play_relay(0, relay::Play::Submit, &mut p).unwrap();
        assert_eq!(f.relays[0].best, station.par);
    }
}
