//! Suit swatches and an immediate pixel preview of the active loadout.
use crate::save;
use bevy_egui::egui;

pub(super) fn swatches(ui: &mut egui::Ui, app: &mut save::Appearance) {
    ui.spacing_mut().item_spacing.x = 4.0;
    let opts_skin = [
        "#e8c49a", "#d8b48a", "#c89878", "#8d5a3c", "#6b4630", "#f0d8b8", "#b98e6a", "#e8d0b0",
    ];
    let opts_hair = [
        "#4a3018", "#2e2620", "#5a4632", "#7a5a8a", "#a86a3a", "#d8c8a8", "#c23a3a", "#1e2e4a",
    ];
    let opts_suit = [
        "#4a5a6e", "#3fa8c9", "#5a3e3e", "#6e6a2a", "#3e5a6e", "#4a4258", "#5a6a3a", "#7a3a2a",
    ];
    let opts_trim = [
        "#35e0e8", "#ffb347", "#ff6a5e", "#b58aff", "#7dff8a", "#ffd94d", "#f0f0f0", "#35b0ff",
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
            swatch_row(ui, "肤色", &opts_skin, &mut app.skin);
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
            swatch_row(ui, "发色", &opts_hair, &mut app.hair);
            ui.end_row();
            swatch_row(ui, "制服", &opts_suit, &mut app.suit);
            ui.end_row();
            swatch_row(ui, "饰条", &opts_trim, &mut app.trim);
            ui.end_row();
            swatch_row(ui, "裤装", &opts_pants, &mut app.pants);
            ui.end_row();
            swatch_row(ui, "靴子", &opts_boots, &mut app.boots);
            ui.end_row();
            swatch_row(ui, "目镜", &opts_visor, &mut app.visor);
            ui.end_row();
            ui.label("头盔");
            ui.checkbox(&mut app.helmet, "开启");
            ui.end_row();
        });
}

fn swatch_row(ui: &mut egui::Ui, label: &str, opts: &[&str], current: &mut String) {
    ui.label(label);
    ui.horizontal(|ui| {
        for c in opts {
            let selected = current == c;
            let col = hex_to_egui(c);
            let (rect, resp) = ui.allocate_exact_size(egui::vec2(22.0, 22.0), egui::Sense::click());
            ui.painter()
                .rect_filled(rect, egui::CornerRadius::same(3), col);
            if selected {
                ui.painter().rect_stroke(
                    rect,
                    egui::CornerRadius::same(3),
                    egui::Stroke::new(2.0, egui::Color32::WHITE),
                    egui::StrokeKind::Inside,
                );
            }
            if resp.clicked() {
                *current = (*c).to_string();
            }
        }
    });
}

fn hex_to_egui(hex: &str) -> egui::Color32 {
    let h = hex.trim_start_matches('#');
    let v = u32::from_str_radix(h, 16).unwrap_or(0x888888);
    egui::Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

/// Use the same palette values as the character renderer, without spawning a
/// second 3D view (or mutating the in-game character before confirmation).
pub(super) fn preview(ui: &mut egui::Ui, app: &save::Appearance, scale: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(22.0, 32.0) * scale, egui::Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, 6.0, egui::Color32::from_rgb(17, 40, 60));
    let pixel = |x: i32, y: i32, w: i32, h: i32, col: egui::Color32| {
        let min = rect.min + egui::vec2(x as f32, y as f32) * scale;
        painter.rect_filled(
            egui::Rect::from_min_size(min, egui::vec2(w as f32, h as f32) * scale),
            0.0,
            col,
        );
    };
    let skin = hex_to_egui(&app.skin);
    let hair = hex_to_egui(&app.hair);
    let suit = hex_to_egui(&app.suit);
    let trim = hex_to_egui(&app.trim);
    let shade = |color: egui::Color32| color.gamma_multiply(0.67);
    let dark = egui::Color32::from_rgb(9, 18, 29);
    pixel(3, 29, 16, 1, dark);
    for x in [7, 12] {
        pixel(x, 20, 3, 8, hex_to_egui(&app.pants));
        pixel(x, 24, 3, 1, shade(suit));
        pixel(x, 27, 3, 2, hex_to_egui(&app.boots));
    }
    pixel(6, 12, 10, 9, suit);
    pixel(6, 19, 10, 2, shade(suit));
    pixel(7, 14, 8, 1, trim);
    pixel(8, 15, 2, 1, trim);
    pixel(10, 19, 2, 1, trim);
    for x in [3, 16] {
        pixel(x, 13, 3, 8, shade(suit));
        pixel(x, 13, 3, 3, suit);
        pixel(x, 17, 3, 1, trim);
        pixel(x, 20, 3, 2, if app.helmet { dark } else { skin });
    }
    pixel(7, 4, 8, 8, skin);
    if app.helmet {
        pixel(6, 3, 10, 10, shade(suit));
        pixel(6, 3, 10, 8, suit);
        pixel(7, 5, 8, 6, dark);
        let visor = hex_to_egui(&app.visor);
        pixel(7, 6, 8, 4, shade(visor));
        pixel(7, 6, 8, 3, visor);
        pixel(8, 6, 3, 1, egui::Color32::WHITE);
        pixel(5, 7, 1, 3, trim);
        pixel(16, 7, 1, 3, trim);
    } else {
        pixel(8, 8, 1, 1, dark);
        pixel(13, 8, 1, 1, dark);
        pixel(10, 10, 2, 1, shade(skin));
        match app.hair_style.as_str() {
            "none" => (),
            "mohawk" => pixel(10, 2, 2, 4, hair),
            style => {
                pixel(6, 3, 10, 3, hair);
                pixel(6, 6, 2, 2, hair);
                pixel(14, 6, 2, 2, hair);
                match style {
                    "long" => {
                        pixel(6, 7, 1, 7, hair);
                        pixel(15, 7, 1, 7, hair);
                    }
                    "pony" => {
                        pixel(16, 5, 2, 6, hair);
                        pixel(16, 6, 2, 1, trim);
                    }
                    "bun" => pixel(9, 1, 4, 3, hair),
                    _ => (),
                }
            }
        }
    }
}
