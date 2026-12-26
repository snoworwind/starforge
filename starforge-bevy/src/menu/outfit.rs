//! Suit swatches and an immediate pixel preview of the active loadout.
use super::{AMBER, CYAN, INK, PALE};
use crate::save;
use bevy_egui::egui;

const SUIT: [&str; 8] = [
    "#4a5a6e", "#3fa8c9", "#5a3e3e", "#6e6a2a", "#3e5a6e", "#4a4258", "#5a6a3a", "#7a3a2a",
];
const TRIM: [&str; 8] = [
    "#35e0e8", "#ffb347", "#ff6a5e", "#b58aff", "#7dff8a", "#ffd94d", "#f0f0f0", "#35b0ff",
];

pub(super) fn flight_colours(ui: &mut egui::Ui, app: &mut save::Appearance) {
    let swatch = ((ui.available_width() - 90.) / 8.).clamp(10., 27.).floor();
    egui::Grid::new("flight_colours")
        .spacing([6., 6.])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 4.;
            swatch_row(ui, swatch, "舰体涂装", &SUIT, &mut app.suit);
            ui.end_row();
            swatch_row(ui, swatch, "服装饰边", &TRIM, &mut app.trim);
            ui.end_row();
        });
}

pub(super) fn swatches(ui: &mut egui::Ui, app: &mut save::Appearance) {
    ui.spacing_mut().item_spacing.x = 4.0;
    let swatch = ((ui.available_width() - 80.0) / 8.0)
        .clamp(13.0, 24.0)
        .floor();
    let opts_skin = [
        "#e8c49a", "#d8b48a", "#c89878", "#8d5a3c", "#6b4630", "#f0d8b8", "#b98e6a", "#e8d0b0",
    ];
    let opts_hair = [
        "#4a3018", "#2e2620", "#5a4632", "#7a5a8a", "#a86a3a", "#d8c8a8", "#c23a3a", "#1e2e4a",
    ];
    let opts_pants = [
        "#33404c", "#4a3c2e", "#2e3a44", "#3a3248", "#3e3a2e", "#443430",
    ];
    let opts_boots = [
        "#1e262e", "#2e2620", "#26221a", "#241e2e", "#2a221e", "#33261a",
    ];
    let opts_visor = [
        "#ffb347", "#35e0e8", "#ff6a5e", "#b58aff", "#7dff8a", "#f0f0f0",
    ];
    let styles = ["none", "short", "long", "pony", "mohawk", "bun"];
    egui::Grid::new("char_edit")
        .num_columns(2)
        .spacing([8.0, 4.0])
        .show(ui, |ui| {
            swatch_row(ui, swatch, "肤色", &opts_skin, &mut app.skin);
            ui.end_row();
            ui.label("发型");
            egui::ComboBox::from_id_salt("hair_style")
                .selected_text(save::Appearance::style_label(&app.hair_style))
                .show_ui(ui, |ui| {
                    for s in styles {
                        ui.selectable_value(
                            &mut app.hair_style,
                            s.to_string(),
                            save::Appearance::style_label(s),
                        );
                    }
                });
            ui.end_row();
            swatch_row(ui, swatch, "发色", &opts_hair, &mut app.hair);
            ui.end_row();
            swatch_row(ui, swatch, "制服", &SUIT, &mut app.suit);
            ui.end_row();
            swatch_row(ui, swatch, "饰条", &TRIM, &mut app.trim);
            ui.end_row();
            swatch_row(ui, swatch, "裤装", &opts_pants, &mut app.pants);
            ui.end_row();
            swatch_row(ui, swatch, "靴子", &opts_boots, &mut app.boots);
            ui.end_row();
            swatch_row(ui, swatch, "目镜", &opts_visor, &mut app.visor);
            ui.end_row();
            ui.label("头盔");
            ui.checkbox(&mut app.helmet, "开启");
            ui.end_row();
        });
}

fn swatch_row(ui: &mut egui::Ui, size: f32, label: &str, opts: &[&str], current: &mut String) {
    ui.label(label);
    ui.horizontal(|ui| {
        for c in opts {
            let selected = current == c;
            let col = hex_to_egui(c);
            let (rect, resp) =
                ui.allocate_exact_size(egui::Vec2::splat(size), egui::Sense::click());
            let focus = resp.hovered() || resp.has_focus();
            let edge = if focus {
                AMBER
            } else if selected {
                PALE
            } else {
                col.lerp_to_gamma(PALE, 0.25)
            };
            let outline = egui::Stroke::new(if focus || selected { 2.0 } else { 1.0 }, edge);
            ui.painter()
                .rect(rect, 3, col, outline, egui::StrokeKind::Inside);
            if selected {
                // A central jewel remains legible even on the pale swatches.
                ui.painter().circle(
                    rect.center(),
                    size * 0.125,
                    PALE,
                    egui::Stroke::new(1.3, INK),
                );
            }
            if resp.clicked() {
                *current = (*c).to_string();
            }
            resp.on_hover_text(*c);
        }
    });
}

fn hex_to_egui(hex: &str) -> egui::Color32 {
    let h = hex.trim_start_matches('#');
    let v = u32::from_str_radix(h, 16).unwrap_or(0x888888);
    egui::Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

#[derive(Clone)]
struct Turntable {
    appearance: save::Appearance,
    model: std::sync::Arc<crate::char::Portrait>,
    angle: f32,
    texture: egui::TextureHandle,
}

pub(super) fn preview(ui: &mut egui::Ui, app: &save::Appearance, scale: f32) {
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(22.0, 32.0) * scale,
        egui::Sense::click_and_drag(),
    );
    let id = ui.make_persistent_id("eva_turntable");
    let previous = ui.ctx().data(|d| d.get_temp::<Turntable>(id));
    let angle = previous.as_ref().map_or(-0.39, |p| p.angle);
    let next = if response.clicked() {
        angle + std::f32::consts::PI
    } else {
        angle + response.drag_delta().x * (std::f32::consts::PI / rect.width())
    };
    let cache = match previous {
        Some(view) if view.appearance == *app && angle == next => view,
        old => {
            let model = old
                .as_ref()
                .filter(|p| p.appearance == *app)
                .map(|p| p.model.clone())
                .unwrap_or_else(|| std::sync::Arc::new(crate::char::Portrait::new(app)));
            let next = next.rem_euclid(std::f32::consts::TAU);
            let image = model.render(next);
            let texture = if let Some(mut view) = old {
                view.texture.set(image, egui::TextureOptions::LINEAR);
                view.texture
            } else {
                ui.ctx()
                    .load_texture("eva_portrait", image, egui::TextureOptions::LINEAR)
            };
            let view = Turntable {
                appearance: app.clone(),
                model,
                angle: next,
                texture,
            };
            ui.ctx().data_mut(|d| d.insert_temp(id, view.clone()));
            view
        }
    };
    let painter = ui.painter();
    painter.rect_filled(rect, 6.0, egui::Color32::from_rgb(12, 32, 51));
    let grid = egui::Stroke::new(0.8, egui::Color32::from_white_alpha(16));
    for n in 1..8 {
        painter.hline(rect.x_range(), rect.top() + n as f32 * scale * 4., grid);
    }
    for n in -2..=2 {
        painter.vline(
            rect.center().x + n as f32 * scale * 4.,
            rect.y_range(),
            grid,
        );
    }
    let pad = rect.center_bottom() - egui::vec2(0., scale * 2.9);
    painter.add(egui::Shape::ellipse_filled(
        pad,
        egui::vec2(7., 1.2) * scale,
        INK,
    ));
    painter.add(egui::Shape::ellipse_stroke(
        pad,
        egui::vec2(7., 1.2) * scale,
        egui::Stroke::new(1., CYAN),
    ));
    painter.image(
        cache.texture.id(),
        rect,
        egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
        egui::Color32::WHITE,
    );
    painter.text(
        rect.center_bottom(),
        egui::Align2::CENTER_BOTTOM,
        "‹   拖动旋转   ›",
        egui::FontId::proportional(11.),
        CYAN,
    );
    response
        .on_hover_cursor(egui::CursorIcon::Grab)
        .on_hover_text("左右拖动旋转，单击翻面");
}
