//! Shared game chrome. Individual panels retain their own spacing and typography.
use super::{
    ALERT, AMBER, DIM, EguiIcons, INK, InvAction, MINT, Player, RULE, Research, Slot, WELL, data,
    item_name, slots::Tile,
};
use crate::inventory::{HOTBAR, INV_SLOTS};
use bevy_egui::egui::{
    self, Align2, Color32, FontId, Rect, RichText, Stroke, StrokeKind, Ui, vec2,
};
use std::collections::HashMap;

pub(super) fn window<'a>(
    ctx: &egui::Context,
    title: impl Into<String>,
    desired: [f32; 2],
) -> egui::Window<'a> {
    let screen = ctx.content_rect();
    let max = vec2(
        (screen.width() - 52.0).max(120.0),
        (screen.height() - 84.0).max(80.0),
    );
    let size = vec2(desired[0].min(max.x), desired[1].min(max.y));
    egui::Window::new(RichText::new(title).size(17.0).color(MINT).strong())
        // Show recipes and objectives at full contrast on the first visible
        // frame, even when the renderer is taking a long time between frames.
        .fade_in(false)
        .frame(
            egui::Frame::window(&ctx.style_of(egui::Theme::Dark))
                .fill(Color32::from_rgba_unmultiplied(8, 24, 39, 248))
                .stroke(Stroke::new(1.0, RULE))
                .corner_radius(5)
                .inner_margin(12),
        )
        .default_size(size)
        .max_size(size)
        .resizable(false)
        .collapsible(false)
        .vscroll(true)
        .hscroll(max.x < 330.0)
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
}

pub(crate) fn style(ui: &mut Ui) {
    let style = ui.style_mut();
    style.spacing.item_spacing = vec2(7.0, 5.0);
    style.spacing.button_padding = vec2(8.0, 4.0);
    for key in [egui::TextStyle::Body, egui::TextStyle::Button] {
        style.text_styles.insert(key, FontId::proportional(14.0));
    }
    style
        .text_styles
        .insert(egui::TextStyle::Small, FontId::proportional(12.0));
    style.visuals.override_text_color = Some(INK);
}

/// Set the palette once, including popups and auxiliary windows drawn by
/// other plugins. Leave each panel's dimensions, font choices and explicit
/// semantic colours alone.
pub(super) fn install_theme(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Dark);
    let mut v = egui::Visuals::dark();
    v.window_fill = Color32::from_rgb(9, 25, 40);
    v.panel_fill = v.window_fill;
    v.window_stroke = Stroke::new(1.0, RULE);
    v.window_corner_radius = egui::CornerRadius::same(6);
    v.menu_corner_radius = egui::CornerRadius::same(4);
    v.weak_text_color = Some(DIM);
    v.warn_fg_color = AMBER;
    v.error_fg_color = ALERT;
    v.hyperlink_color = MINT;
    v.faint_bg_color = Color32::from_white_alpha(9);
    v.extreme_bg_color = Color32::from_rgb(4, 14, 25);
    v.text_edit_bg_color = Some(WELL);
    v.code_bg_color = WELL;
    v.interact_cursor = Some(egui::CursorIcon::PointingHand);
    v.slider_trailing_fill = true;
    v.widgets.noninteractive.bg_fill = Color32::from_rgb(24, 50, 66);
    v.widgets.noninteractive.fg_stroke.color = INK;
    v.widgets.inactive.bg_fill = Color32::from_rgb(32, 67, 83);
    v.widgets.inactive.fg_stroke.color = INK;
    v.widgets.hovered.bg_fill = Color32::from_rgb(36, 91, 102);
    v.widgets.hovered.fg_stroke.color = MINT;
    v.widgets.active.bg_fill = Color32::from_rgb(89, 76, 49);
    v.widgets.active.fg_stroke.color = Color32::WHITE;
    v.widgets.open.weak_bg_fill = Color32::from_rgb(15, 45, 62);
    v.widgets.open.bg_fill = Color32::from_rgb(18, 66, 81);
    v.widgets.open.bg_stroke = Stroke::new(1.0, RULE);
    v.widgets.open.fg_stroke.color = MINT;
    v.selection.bg_fill = Color32::from_rgb(24, 87, 95);
    v.selection.stroke = Stroke::new(1.0, MINT);
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, RULE);
    v.widgets.inactive.weak_bg_fill = Color32::from_rgb(22, 51, 70);
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, RULE);
    v.widgets.hovered.weak_bg_fill = Color32::from_rgb(27, 76, 88);
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, MINT);
    v.widgets.active.weak_bg_fill = Color32::from_rgb(73, 67, 48);
    v.widgets.active.bg_stroke = Stroke::new(1.0, AMBER);
    ctx.set_visuals_of(egui::Theme::Dark, v);
}

pub(super) fn grid_size(width: f32, columns: usize, cap: f32) -> f32 {
    ((width + 4.0) / columns as f32 - 4.0)
        .floor()
        .clamp(24.0, cap)
}

pub(super) fn bag(
    ui: &mut Ui,
    cache: &EguiIcons,
    p: &Player,
    cursor: Option<&Slot>,
    actions: &mut Vec<InvAction>,
) {
    ui.horizontal(|ui| {
        ui.colored_label(MINT, RichText::new("CARGO   /   货舱").strong());

        ui.add(
            egui::ProgressBar::new(p.stats.satiety / 100.)
                .desired_width(130.)
                .fill(MINT.gamma_multiply(0.42))
                .text(format!("饱食  {:.0}%", p.stats.satiety)),
        );
    });
    let size = grid_size(ui.available_width(), HOTBAR, 42.0);
    for (id, range, title) in [
        ("inv_hotbar", 0..HOTBAR, "快捷栏   1–9  /  0 采矿激光"),
        ("inv_grid", HOTBAR..INV_SLOTS, "储物"),
    ] {
        ui.colored_label(MINT, title);
        egui::Grid::new(id)
            .min_col_width(size)
            .num_columns(HOTBAR)
            .spacing([4.0, 4.0])
            .show(ui, |ui| {
                for i in range {
                    let Some(stack) = p.inv.slots.get(i) else {
                        break;
                    };
                    let mut tile = Tile::stack(stack.as_ref());
                    if i < HOTBAR {
                        tile = tile.digit(i + 1).selected(p.hot_slot() == Some(i));
                    }
                    let response = tile.button(ui, cache, size);
                    if response.middle_clicked()
                        && cursor.is_none()
                        && stack
                            .as_ref()
                            .is_some_and(|slot| data::nutrition(&slot.item).is_some())
                    {
                        actions.push(InvAction::ConsumeHot(i));
                    } else if response.secondary_clicked() {
                        actions.push(InvAction::Right(i));
                    } else if response.clicked() {
                        actions.push(if ui.input(|input| input.modifiers.shift) {
                            InvAction::Shift(i)
                        } else {
                            InvAction::Left(i)
                        });
                    }
                    if (i + 1) % HOTBAR == 0 {
                        ui.end_row();
                    }
                }
            });
    }
    ui.horizontal_wrapped(|ui| {
        if ui
            .add_enabled(
                cursor.is_some(),
                egui::Button::new(RichText::new("销毁手持").color(ALERT)),
            )
            .clicked()
        {
            actions.push(InvAction::Trash);
        }
        ui.label(
            RichText::new("左键取放 · 右键拆分 · 中键进食 · Shift 快移")
                .size(12.0)
                .color(DIM),
        );
    });
    ui.separator();
    ui.colored_label(MINT, "ENERGY   /   外骨骼充能");
    for &(sys, item, cost, gain) in data::CHARGE_DEFS {
        let label = match sys {
            "laser" => "激光",
            "shield" => "护盾",
            "hp" => "生命",
            "o2" => "氧气",
            _ => "防护",
        };
        let cur = p.stats.get(sys);
        let max = p.stat_max(sys);
        let have = p.inv.count_item(item);
        let can = cur < max - 0.01 && have >= cost;
        ui.horizontal_wrapped(|ui| {
            ui.label(format!("{label}  {cur:.0}/{max:.0}"));
            if ui
                .add_enabled(
                    can,
                    egui::Button::new(format!("{} ×{cost}  →  +{gain:.0}", item_name(item)))
                        .small(),
                )
                .clicked()
            {
                actions.push(InvAction::Charge(sys));
            }
            if have < cost && cur < max - 0.01 {
                ui.colored_label(ALERT, format!("缺 {}", cost - have));
            }
        });
    }
    ui.separator();
    ui.colored_label(MINT, "已装配模块");
    for (slot, label, equipped) in [
        ("suit", "防护", p.equipment.suit.as_deref()),
        (
            "life_support",
            "生命维持",
            p.equipment.life_support.as_deref(),
        ),
        ("tool", "工具", p.equipment.tool.as_deref()),
        ("defense", "防御", p.equipment.defense.as_deref()),
    ] {
        ui.horizontal(|ui| {
            ui.colored_label(DIM, label);
            if let Some(key) = equipped {
                Tile::item(key).preview(ui, cache, 26.0);
                ui.label(item_name(key));
                if ui.small_button("卸下").clicked() {
                    actions.push(InvAction::Unequip(slot));
                }
            } else {
                ui.colored_label(DIM, "未装备");
            }
        });
    }
    if let Some(index) = p.hot_slot()
        && let Some(stack) = p.selected_item()
        && let Some(item) = data::item_by_key(&stack.item)
    {
        if item.equipment.is_some() && ui.button(format!("装备：{}", item.name)).clicked() {
            actions.push(InvAction::EquipHot(index));
        }
        if (data::nutrition(item.key).is_some()
            || matches!(item.key, "medkit" | "oxygen_cell" | "hazard_cell"))
            && ui.button(format!("使用：{}", item.name)).clicked()
        {
            actions.push(InvAction::ConsumeHot(index));
        }
    }
}

// A single borrowed index per open panel; never clone stacks or scan every slot
// for every ingredient. Inventory::pay_items remains authoritative on click.
fn totals(slots: &[Option<Slot>]) -> HashMap<&str, i32> {
    let mut counts = HashMap::<&str, i32>::with_capacity(slots.len());
    for s in slots.iter().flatten() {
        let count = counts.entry(s.item.as_str()).or_default();
        *count = count.saturating_add(s.n);
    }
    counts
}

#[derive(Default)]
pub(crate) struct RecipesUi {
    tab: usize,
    search: String,
}

/// The preview and payment both treat repeated inputs as a single cost.
fn batches(inputs: &[(&str, i32)], counts: &HashMap<&str, i32>) -> i32 {
    let mut batches = 5;
    for (i, &(key, _)) in inputs.iter().enumerate() {
        if inputs[..i].iter().any(|&(k, _)| k == key) {
            continue;
        }
        let cost = inputs[i..]
            .iter()
            .filter(|&&(k, _)| k == key)
            .fold(0_i32, |sum, &(_, n)| sum.saturating_add(n));
        if cost <= 0 {
            return 0;
        }
        batches = batches.min(counts.get(key).copied().unwrap_or_default() / cost);
    }
    batches.max(0)
}

pub(super) fn crafting(
    ui: &mut Ui,
    cache: &EguiIcons,
    p: &Player,
    research: &Research,
    state: &mut RecipesUi,
) -> Option<(usize, i32)> {
    let counts = totals(&p.inv.slots);
    let mut request = None;
    let RecipesUi { tab, search } = state;
    ui.horizontal_wrapped(|ui| {
        ui.colored_label(MINT, "FAB   /   合成");
        let width = (ui.available_width() - 58.0).clamp(90.0, 240.0);
        ui.add(
            egui::TextEdit::singleline(search)
                .hint_text("查找产物或原料")
                .desired_width(width)
                .char_limit(40),
        );
        if !search.is_empty() && ui.small_button("清除").clicked() {
            search.clear();
        }
    });
    let query = search.trim();
    let shift = ui.input(|input| input.modifiers.shift);
    ui.label(
        RichText::new("材料：持有 / 所需  ·  Shift + 点击最多合成 5 次")
            .size(12.0)
            .color(DIM),
    );
    let tabs = [
        ("全部", ""),
        ("烹饪", "galley"),
        ("材料", "mat"),
        ("机器", "mach"),
        ("方块", "blk"),
        ("可合成", "ready"),
    ];
    ui.horizontal_wrapped(|ui| {
        for (i, &(name, _)) in tabs.iter().enumerate() {
            ui.selectable_value(tab, i, name);
        }
    });
    let category = tabs.get(*tab).map_or("", |&(_, cat)| cat);
    if category == "galley" {
        ui.colored_label(MINT, "THERMAL  /  便携热厨");
        ui.small("每份消耗 1 碳 · 熔炉可用燃料自动加工基础食材");
    }
    let height = (ui.ctx().content_rect().height() - 262.0).clamp(180.0, 486.0);
    egui::ScrollArea::vertical()
        .id_salt(("hand_recipes", *tab))
        .max_height(height)
        .show(ui, |ui| {
            let mut empty = true;
            for (index, r) in data::RECIPES.iter().enumerate() {
                if !matches!(r.station, "hand" | "galley")
                    || !data::recipe_unlocked(&research.techs, r)
                {
                    continue;
                }
                let Some(out) = data::item_by_key(r.output.0) else {
                    continue;
                };
                if !matches!(category, "" | "ready")
                    && (if r.station == "galley" {
                        "galley"
                    } else {
                        out.cat
                    }) != category
                {
                    continue;
                }
                if !query.is_empty()
                    && !out.name.contains(query)
                    && !out.key.contains(query)
                    && !r
                        .inputs
                        .iter()
                        .any(|&(key, _)| key.contains(query) || item_name(key).contains(query))
                {
                    continue;
                }
                let available = batches(r.inputs, &counts);
                let affordable = available > 0;
                let amount = if shift && affordable { available } else { 1 };
                if category == "ready" && !affordable {
                    continue;
                }
                empty = false;
                ui.separator();
                let out_n = if r.station == "galley" {
                    r.output.1
                } else {
                    (r.output.1 as f32 * p.difficulty.drop_mult()).round() as i32
                };
                ui.horizontal_wrapped(|ui| {
                    Tile::item(r.output.0).preview(ui, cache, 32.0);
                    ui.label(format!("{} ×{}", out.name, out_n * amount));
                    let label = if r.station == "galley" {
                        format!("烹饪 ×{amount}")
                    } else if amount > 1 {
                        format!("合成 {amount} 次")
                    } else {
                        "合成".to_owned()
                    };
                    if ui
                        .add_enabled(affordable, egui::Button::new(label))
                        .clicked()
                    {
                        request = Some((index, amount));
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    for &(key, n) in r.inputs {
                        let n = n * amount;
                        let have = counts.get(key).copied().unwrap_or_default();
                        ui.label(
                            RichText::new(format!("{} {have}/{n}", item_name(key)))
                                .size(12.0)
                                .color(if have >= n { MINT } else { ALERT }),
                        );
                    }
                });
            }
            if empty {
                ui.colored_label(
                    DIM,
                    if !query.is_empty() {
                        "当前分类没有匹配的配方"
                    } else if category == "ready" {
                        "当前材料不足，请查看全部配方"
                    } else {
                        "尚未解锁此类便携配方"
                    },
                );
            }
        });
    request
}

// Keep the authored graph positions. Scaling the whole tree down into a fixed
// 990×440 box made neighbouring buttons overlap and cut off the last rows.
fn tech_rect(t: &data::Tech) -> Rect {
    Rect::from_center_size(
        egui::pos2(22.0 + t.pos.0, 8.0 + t.pos.1 * 0.9),
        vec2(142.0, 62.0),
    )
}

pub(super) fn tech_tree(
    ui: &mut Ui,
    cache: &EguiIcons,
    p: &Player,
    research: &Research,
) -> Option<&'static str> {
    let counts = totals(&p.inv.slots);
    let mut start = None;
    let size = data::TECHS
        .iter()
        .map(tech_rect)
        .fold(Rect::NOTHING, Rect::union)
        .max
        .to_vec2()
        + vec2(12.0, 12.0);
    let height = (ui.ctx().content_rect().height() - 156.0).clamp(150.0, 618.0);
    egui::ScrollArea::both()
        .id_salt("tech_canvas")
        .max_height(height)
        .show(ui, |ui| {
            let (resp, painter) = ui.allocate_painter(size, egui::Sense::hover());
            let project = |t: &data::Tech| tech_rect(t).translate(resp.rect.min.to_vec2());
            for t in data::TECHS {
                for &req in t.req {
                    if let Some(from) = data::TECHS.iter().find(|tech| tech.id == req) {
                        let color = if data::tech_unlocked(&research.techs, t.id) {
                            MINT
                        } else if data::tech_unlocked(&research.techs, req) {
                            AMBER
                        } else {
                            RULE
                        };
                        painter.line_segment(
                            [project(from).center(), project(t).center()],
                            Stroke::new(1.4, color),
                        );
                    }
                }
            }
            for t in data::TECHS {
                let rect = project(t);
                if !ui.is_rect_visible(rect) {
                    continue;
                }
                let done = data::tech_unlocked(&research.techs, t.id);
                let ready = data::tech_requirements_met(&research.techs, t);
                let affordable = t
                    .cost
                    .iter()
                    .all(|&(key, n)| counts.get(key).copied().unwrap_or_default() >= n);
                let active = research
                    .active
                    .as_ref()
                    .filter(|(id, _)| id.as_str() == t.id);
                let enabled = !done && ready && affordable && research.active.is_none();
                let response = ui.interact(
                    rect,
                    egui::Id::new(("tech", t.id)),
                    if enabled {
                        egui::Sense::click()
                    } else {
                        egui::Sense::hover()
                    },
                );
                let (status, color) = if done {
                    ("已解锁".to_owned(), MINT)
                } else if let Some((_, progress)) = active {
                    (
                        format!("研究中 {:.0}%", progress / t.time.max(0.01) * 100.0),
                        AMBER,
                    )
                } else if !ready {
                    ("前置未解锁".to_owned(), DIM)
                } else if !affordable {
                    ("材料不足".to_owned(), ALERT)
                } else if !enabled {
                    ("研究队列忙".to_owned(), DIM)
                } else {
                    (format!("研究  {:.0} s", t.time), AMBER)
                };
                let fill = if response.hovered() {
                    Color32::from_rgb(23, 58, 75)
                } else {
                    WELL
                };
                painter.rect(
                    rect,
                    4,
                    fill,
                    Stroke::new(
                        if response.hovered() { 2.0 } else { 1.0 },
                        if enabled || done || response.hovered() {
                            color
                        } else {
                            RULE
                        },
                    ),
                    StrokeKind::Inside,
                );
                Tile::item(t.icon).paint(
                    &painter,
                    cache,
                    Rect::from_min_size(rect.min + vec2(6.0, 12.0), vec2(36.0, 36.0)),
                );
                painter.text(
                    rect.min + vec2(48.0, 10.0),
                    Align2::LEFT_TOP,
                    t.name,
                    FontId::proportional(13.0),
                    INK,
                );
                painter.text(
                    rect.min + vec2(48.0, 34.0),
                    Align2::LEFT_TOP,
                    status,
                    FontId::proportional(12.0),
                    color,
                );
                if enabled && response.clicked() {
                    start = Some(t.id);
                }
                response.on_hover_ui(|ui| {
                    ui.colored_label(MINT, t.name);
                    ui.label(t.desc);
                    for &req in t.req {
                        if !data::tech_unlocked(&research.techs, req)
                            && let Some(parent) = data::TECHS.iter().find(|tech| tech.id == req)
                        {
                            ui.colored_label(AMBER, format!("前置：{}", parent.name));
                        }
                    }
                    if !done && active.is_none() {
                        for &(key, n) in t.cost {
                            let have = counts.get(key).copied().unwrap_or_default();
                            ui.colored_label(
                                if have >= n { MINT } else { ALERT },
                                format!("{}  {have}/{n}", item_name(key)),
                            );
                        }
                    }
                });
            }
        });
    start
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_labels_remain_readable_on_their_actual_chrome() {
        let ctx = egui::Context::default();
        install_theme(&ctx);
        let style = ctx.global_style();
        let v = &style.visuals;
        let luminance = |c: Color32| {
            let linear = |n: u8| {
                let f = n as f32 / 255.0;
                if f <= 0.04045 {
                    f / 12.92
                } else {
                    ((f + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * linear(c.r()) + 0.7152 * linear(c.g()) + 0.0722 * linear(c.b())
        };
        for (text, bg) in [
            (DIM, v.window_fill),
            (ALERT, v.window_fill),
            (INK, v.selection.bg_fill),
            (MINT, v.widgets.open.weak_bg_fill),
            (INK, v.widgets.inactive.weak_bg_fill),
            (MINT, v.widgets.hovered.weak_bg_fill),
            (INK, v.widgets.active.weak_bg_fill),
        ] {
            assert!(
                (luminance(text) + 0.05) / (luminance(bg) + 0.05) >= 4.5,
                "{text:?} on {bg:?}"
            );
        }
    }

    #[test]
    fn every_tech_has_a_distinct_hitbox_inside_the_canvas() {
        for (idx, node) in data::TECHS.iter().enumerate() {
            let rect = tech_rect(node);
            assert!(rect.left() >= 0.0 && rect.top() >= 0.0, "{}", node.id);
            for other in &data::TECHS[..idx] {
                assert!(
                    !rect.intersects(tech_rect(other)),
                    "{} overlaps {}",
                    node.id,
                    other.id
                );
            }
        }
    }

    #[test]
    fn inventory_grid_fits_one_or_two_columns() {
        for width in [250.0, 324.0, 378.0, 400.0, 864.0] {
            let size = grid_size(width, HOTBAR, 42.0);
            assert!((24.0..=42.0).contains(&size));
            assert!(size * 9.0 + 4.0 * 8.0 <= width);
        }
    }

    #[test]
    fn batch_preview_limits_by_scarcest_ingredient_and_modifier_cap() {
        let counts = HashMap::from([("iron", 19), ("gear", 3)]);
        assert_eq!(batches(&[("iron", 1)], &counts), 5);
        assert_eq!(batches(&[("iron", 5), ("gear", 1)], &counts), 3);
        assert_eq!(batches(&[("iron", 5), ("iron", 3)], &counts), 2);
        assert_eq!(batches(&[("copper", 1)], &counts), 0);
    }

    #[test]
    fn ingredient_totals_include_the_hotbar_and_split_stacks() {
        let mut slots = vec![None; INV_SLOTS];
        for (i, n) in [(0, 3), (HOTBAR, 7), (INV_SLOTS - 1, 2)] {
            slots[i] = Some(Slot {
                item: "stone".into(),
                n,
                stack_id: None,
            });
        }
        let counts = totals(&slots);
        assert_eq!(counts.len(), 1);
        assert_eq!(counts["stone"], 12);
    }
}
