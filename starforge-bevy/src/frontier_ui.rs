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
}

fn cargo(ui: &mut egui::Ui, p: &Player, costs: &[(&str, i32)]) {
    for (id, n) in costs {
        let have = p.inv.count_item(id);
        ui.colored_label(
            if have >= *n {
                egui::Color32::LIGHT_GREEN
            } else {
                egui::Color32::LIGHT_YELLOW
            },
            format!("{}  {have}/{n}", item_name(id)),
        );
    }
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
            ui.colored_label(egui::Color32::LIGHT_GREEN, service.bonus());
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
        ui.colored_label(egui::Color32::LIGHT_GREEN, "已锁定信号，可以领取阶段奖励。");
        return;
    }
    if let Some(seed) = seed {
        if let Some(hint) = f.post_scan_hint(seed, p.pos.x, p.pos.z) {
            ui.colored_label(egui::Color32::LIGHT_YELLOW, hint);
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
        let player = egui::vec2(p.pos.x, -p.pos.z) - origin;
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

pub fn panel_system(
    mut contexts: EguiContexts,
    mut ui_state: ResMut<UiState>,
    mut quests: ResMut<Quests>,
    mut player: Query<&mut Player>,
    research: Res<Research>,
    game: Res<crate::space::SpaceGame>,
    world: Res<crate::world::World>,
    mode: Res<FlightMode>,
) {
    if ui_state.panel != Panel::Frontier {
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
    egui::Window::new(egui::RichText::new("边疆公会 · 探索终端").color(egui::Color32::from_rgb(116, 230, 224)))
        .open(&mut open)
        .frame(egui::Frame::window(&ctx.style_of(egui::Theme::Dark))
            .fill(egui::Color32::from_rgb(14, 24, 36))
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
            ui.style_mut().text_styles.insert(egui::TextStyle::Small, egui::FontId::proportional(12.0));
            ui.horizontal_wrapped(|ui| {
                ui.heading(RANKS[rank].0);
                ui.label(format!("声望 {}  ·  信用点 Cr {}", f.reputation, p.credits));
                ui.label(format!("订单 {}  /  调查 {}/{}  /  远征 {}/{}", f.completed_orders, f.surveyed.len(), crate::data::BIOMES.len(), f.completed_routes(), EXPEDITIONS.len()));
            });
            if let Some((name, need)) = RANKS.get(rank + 1) {
                let start = RANKS[rank].1;
                ui.add(egui::ProgressBar::new((f.reputation - start) as f32 / (need - start) as f32)
                    .text(format!("下一级：{name} · {}/{need}", f.reputation)));
            } else { ui.label("已获得公会最高头衔 · 继续探索与承接补给订单"); }
            ui.horizontal_wrapped(|ui| {
                for (i, name) in ["补给委托", "远征故事", "生态图鉴", "里程碑"].iter().enumerate() {
                    ui.selectable_value(&mut tab, i, *name);
                }
            });
            ui.separator();
            if p.creative() { ui.colored_label(egui::Color32::LIGHT_YELLOW, "创造模式可浏览内容；生存模式中可接受任务与领取奖励。"); }
            ui.add_enabled_ui(!p.creative() && !p.dead, |ui| {
                egui::ScrollArea::vertical().id_salt(("frontier_scroll", tab)).max_height((screen.height() - 250.0).max(120.0)).show(ui, |ui| {
                    match tab {
                        0 => {
                            if post_was_open {
                                postal_services(ui, f, &mut action);
                            } else if ui.button("风中邮局 · 前往远征故事，开通委托加成").clicked() {
                                tab = 1;
                            }
                            ui.label("最多同时接受 3 单。交付会消耗角色背包中的全部所需物资；结算后该槽位刷新。无时间限制，可跨星系交付。取消不扣物品，也不发奖励。");
                            let (available, offers) = f.board(game.galaxy.seed, &research.techs);
                            ui.small(format!("当前已解锁 {available}/{} 种订单；提高公会等级并研究科技可解锁高级供应链。", CONTRACTS.len()));
                            for (slot, offer) in offers.into_iter().enumerate() {
                                let Some(c) = offer else { continue; };
                                ui.push_id(slot, |ui| {
                                    ui.group(|ui| {
                                        ui.set_min_width(ui.available_width());
                                        let accepted = f.active[slot].is_some();
                                        ui.heading(format!("{}{}", if accepted { "进行中 · " } else { "可接取 · " }, c.title));
                                        ui.small(format!("{} · {}级委托", c.client, c.rank + 1));
                                        ui.label(c.desc);
                                        cargo(ui, &p, c.cargo);
                                        let (credits, research) = f.order_reward(c);
                                        ui.label(format!("奖励：Cr {credits} · 研究数据 ×{research} · 声望 +{}", 8 + c.rank * 4));
                                        ui.horizontal(|ui| {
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
                                ui.push_id(route.id, |ui| { ui.group(|ui| {
                                    ui.set_min_width(ui.available_width());
                                    let stage = f.routes.get(route.id).map(|p| p.stage);
                                    let done = stage.is_some_and(|s| s >= route.steps.len());
                                    ui.heading(format!("{}{}", if done { "已完成 · " } else { "" }, route.name));
                                    ui.label(route.desc);
                                    if route.id == post::ROUTE.id && done {
                                        ui.colored_label(egui::Color32::LIGHT_GREEN, format!("结局 · {}：{}", f.post.ending.name(), f.post.ending.epilogue()));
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
                                        ui.add(egui::ProgressBar::new(have as f32 / need.max(1) as f32).text(format!("{have}/{need}")));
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
                                ui.push_id(biome.key, |ui| { ui.group(|ui| {
                                    ui.set_min_width(ui.available_width());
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
                        _ => {
                            ui.label("成就奖励需要手动领取，每项仅可领取一次。事件从本次版本的游戏记录开始累计。");
                            for m in MILESTONES {
                                let count = f.milestone_progress(m);
                                let claimed = f.milestones.contains(m.id);
                                ui.push_id(m.id, |ui| { ui.group(|ui| {
                                    ui.heading(m.name);
                                    ui.label(m.desc);
                                    ui.add(egui::ProgressBar::new(count as f32 / m.need as f32).text(format!("{count}/{}", m.need)));
                                    ui.small(format!("奖励：Cr {} · 研究数据 ×{}", m.credits, m.data));
                                    if ui.add_enabled(count >= m.need && !claimed, egui::Button::new(if claimed { "已领取" } else { "领取奖励" })).clicked() { action = Some(Action::Milestone(m.id.into())); }
                                }); });
                            }
                        }
                    }
                });
            });
            ui.separator();
            ui.small("L / Esc 关闭 · F5 保存 · 地面 C 调查 · M 查看星图与生态 · 奖励空间不足时保留物资和进度");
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
                    p.toast(format!(
                        "公会结算：+Cr {reward} · 研究数据 +{research_reward}"
                    ));
                } else {
                    p.toast("公会记录已更新");
                }
            }
            Err(message) => p.toast(message),
        }
    }
}
