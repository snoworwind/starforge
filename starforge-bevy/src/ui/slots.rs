//! One borrowed slot view for the HUD, containers, inventory and recipes.

use super::{ALERT, AMBER, DIM, EguiIcons, INK, MINT, RULE, Slot, WELL, data};
use bevy_egui::egui::{
    self, Align2, Color32, FontId, Painter, Rect, Stroke, StrokeKind, Vec2, pos2, vec2,
};

#[derive(Clone, Copy, Default)]
pub(super) struct Tile<'a> {
    key: &'a str,
    count: Option<i32>,
    digit: Option<usize>,
    selected: bool,
    hovered: bool,
    charge: Option<f32>,
}

impl<'a> Tile<'a> {
    pub(super) fn stack(slot: Option<&'a Slot>) -> Self {
        slot.map_or_else(Self::default, |s| Self {
            key: &s.item,
            count: Some(s.n),
            ..Self::default()
        })
    }

    pub(super) fn item(key: &'a str) -> Self {
        Self {
            key,
            ..Self::default()
        }
    }

    pub(super) fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    pub(super) fn digit(mut self, digit: usize) -> Self {
        self.digit = Some(digit);
        self
    }

    pub(super) fn laser(energy: f32) -> Self {
        Self {
            key: "laser",
            digit: Some(0),
            charge: Some((energy / 100.0).clamp(0.0, 1.0)),
            ..Self::default()
        }
    }

    pub(super) fn paint(self, painter: &Painter, cache: &EguiIcons, rect: Rect) {
        let size = rect.width();
        let (fill, edge, width) = if self.selected {
            (Color32::from_rgb(38, 62, 72), AMBER, 2.0)
        } else if self.hovered {
            (Color32::from_rgb(21, 62, 77), MINT, 1.5)
        } else {
            (Color32::from_rgba_unmultiplied(11, 30, 46, 232), RULE, 1.0)
        };
        painter.rect(rect, 4, fill, Stroke::new(width, edge), StrokeKind::Inside);
        if size >= 28.0 {
            let inset = rect.shrink(3.0);
            painter.hline(
                inset.x_range(),
                inset.top(),
                Stroke::new(1.0, Color32::from_white_alpha(26)),
            );
            painter.hline(
                inset.x_range(),
                inset.bottom(),
                Stroke::new(1.0, Color32::from_black_alpha(94)),
            );
            if self.key.is_empty() {
                let c = rect.center();
                let stroke = Stroke::new(1.0, Color32::from_white_alpha(36));
                painter.line_segment([c - vec2(2.5, 0.0), c + vec2(2.5, 0.0)], stroke);
                painter.line_segment([c - vec2(0.0, 2.5), c + vec2(0.0, 2.5)], stroke);
            }
        }
        if let Some(tex) = cache.0.get(self.key) {
            let icon = Rect::from_center_size(rect.center(), Vec2::splat((size * 0.81).round()));
            let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            if size >= 37.0 {
                painter.image(
                    *tex,
                    icon.translate(vec2(0.0, 2.0)),
                    uv,
                    Color32::from_black_alpha(140),
                );
            }
            painter.image(*tex, icon, uv, Color32::WHITE);
        } else if !self.key.is_empty() && size >= 24.0 {
            // Don't render egui's font atlas as an icon before setup_egui runs.
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                "?",
                FontId::monospace(15.0),
                DIM,
            );
        }
        if self.selected {
            let mark = Rect::from_center_size(
                pos2(rect.center().x, rect.top() + 1.5),
                vec2(size * 0.38, 3.0),
            );
            painter.rect_filled(mark, 0, AMBER);
        }
        if size >= 26.0
            && let Some(digit) = self.digit
        {
            let badge = Rect::from_min_size(rect.min + Vec2::splat(2.0), vec2(11.0, 13.0));
            painter.rect_filled(badge, 1, WELL);
            painter.text(
                badge.center(),
                Align2::CENTER_CENTER,
                digit,
                FontId::monospace(11.0),
                if self.selected { AMBER } else { DIM },
            );
        }
        if size >= 23.0
            && let Some(count) = self.count
        {
            let text = painter.layout_no_wrap(
                count.to_string(),
                FontId::monospace(if size < 35.0 { 10.0 } else { 12.0 }),
                INK,
            );
            let badge = Align2::RIGHT_BOTTOM
                .anchor_size(rect.max - Vec2::splat(2.0), text.size() + vec2(4.0, 0.0));
            painter.rect_filled(badge, 1, WELL);
            painter.galley(badge.min + vec2(2.0, 0.0), text, INK);
        }
        if let Some(charge) = self.charge
            && size > 14.0
        {
            let track =
                Rect::from_min_size(rect.left_bottom() + vec2(5.0, -7.0), vec2(size - 10.0, 3.0));
            painter.rect_filled(track, 0, WELL);
            if charge > 0.0 {
                let fill =
                    Rect::from_min_size(track.min, vec2(track.width() * charge, track.height()));
                painter.rect_filled(fill, 0, if charge <= 0.2 { ALERT } else { MINT });
            }
        }
    }

    pub(super) fn button(self, ui: &mut egui::Ui, cache: &EguiIcons, size: f32) -> egui::Response {
        self.widget(ui, cache, size, egui::Sense::click())
    }

    pub(super) fn preview(self, ui: &mut egui::Ui, cache: &EguiIcons, size: f32) {
        self.widget(ui, cache, size, egui::Sense::hover());
    }

    fn widget(
        mut self,
        ui: &mut egui::Ui,
        cache: &EguiIcons,
        size: f32,
        sense: egui::Sense,
    ) -> egui::Response {
        let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), sense);
        if !ui.is_rect_visible(rect) {
            return response;
        }
        self.hovered = response.hovered() || response.has_focus();
        self.paint(ui.painter(), cache, rect);
        if self.hovered
            && let Some(item) = data::item_by_key(self.key)
        {
            response.on_hover_ui(|ui| {
                let category = match item.cat {
                    "res" => "资源",
                    "mat" => "材料",
                    "blk" => "方块",
                    "mach" => "机器",
                    "equip" => "装备",
                    _ => "物品",
                };
                ui.colored_label(MINT, item.name);
                ui.label(format!(
                    "{category} · 堆叠 {} · 基准价 Cr {}",
                    item.stack, item.price
                ));
                ui.label(item.desc);
            })
        } else {
            response
        }
    }
}
