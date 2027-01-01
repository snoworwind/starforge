//! Destination chooser for the title screen and new-game form.
use super::{AMBER, CYAN, INK, PALE, STEEL, outfit};
use crate::flow::WorldRequest;
use bevy_egui::egui::{self, Align2, Color32, FontId, Pos2, Stroke, StrokeKind, Ui, vec2};

#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Universe {
    #[default]
    Pixel,
    Sol,
}

impl Universe {
    pub(super) fn accent(self) -> Color32 {
        match self {
            Self::Pixel => CYAN,
            Self::Sol => AMBER,
        }
    }

    pub(super) fn new_game(self) -> &'static str {
        match self {
            Self::Pixel => "创建新世界",
            Self::Sol => "新建写实航程",
        }
    }

    pub(super) fn description(self) -> &'static str {
        match self {
            Self::Pixel => "建立自动化工厂，进入世界后按 O 联机。",
            Self::Sol => "从地球轨道出发，按 O 创建或加入编队。",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Pixel => "像素宇宙",
            Self::Sol => "写实宇宙",
        }
    }

    fn caption(self) -> &'static str {
        match self {
            Self::Pixel => "采集   /   建造   /   联机",
            Self::Sol => "航行   /   探索   /   联机",
        }
    }
}

/// The very same controls on both pages let a player change destinations
/// without losing an edited world name or outfit. Keep both on a single row.
pub(super) fn choose(ui: &mut Ui, selected: &mut Universe, width: f32, compact: bool) {
    let gap = ui.spacing().item_spacing.x;
    let w = ((width - gap) * 0.5).floor().max(1.);
    let large = !compact && w >= 137.;
    let height = if large { 87. } else { 43. };
    ui.horizontal(|ui| {
        for option in [Universe::Pixel, Universe::Sol] {
            let (r, response) = ui.allocate_exact_size(vec2(w, height), egui::Sense::click());
            let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
            if response.clicked() {
                *selected = option;
            }
            let active = *selected == option;
            response.widget_info(|| {
                egui::WidgetInfo::selected(
                    egui::WidgetType::RadioButton,
                    true,
                    active,
                    option.label(),
                )
            });
            let hot = response.hovered() || response.has_focus();
            let tint = option.accent();
            let edge = if hot {
                PALE
            } else if active {
                tint
            } else {
                Color32::from_rgb(64, 99, 127)
            };
            let fill = if active {
                INK.lerp_to_gamma(tint, 0.145)
            } else if hot {
                Color32::from_rgb(27, 48, 70)
            } else {
                Color32::from_rgba_unmultiplied(9, 26, 46, 235)
            };
            let p = ui.painter_at(r);
            p.rect(
                r,
                6,
                fill,
                Stroke::new(if active { 1.8 } else { 1. }, edge),
                StrokeKind::Inside,
            );
            let text = if active { tint } else { PALE };
            let mut centre = r.center();
            if w >= 135. {
                let icon = centre - vec2(48., 0.);
                let y = if large { -10. } else { 0. };
                emblem(
                    &p,
                    icon + vec2(0., y),
                    if large { 14. } else { 10. },
                    option,
                );
                centre.x += 12.;
            }
            if large {
                centre.y -= 10.;
                p.text(
                    r.center_bottom() - vec2(0., 11.),
                    Align2::CENTER_BOTTOM,
                    option.caption(),
                    FontId::proportional(12.),
                    if active { PALE } else { STEEL },
                );
            }
            if active && w >= 117. {
                let c = r.right_top() + vec2(-12., 11.);
                let mark = Stroke::new(1.7, tint);
                p.line_segment([c + vec2(-4., 0.), c + vec2(-1., 3.)], mark);
                p.line_segment([c + vec2(-1., 3.), c + vec2(4., -3.)], mark);
            }
            let size = if large { 19. } else { 16. };
            p.text(
                centre,
                Align2::CENTER_CENTER,
                option.label(),
                FontId::proportional(size),
                text,
            );
        }
    });
}

fn emblem(p: &egui::Painter, centre: Pos2, radius: f32, option: Universe) {
    let at = |x, y| centre + vec2(x, y) * radius;
    match option {
        Universe::Pixel => {
            let a = at(-0.9, -0.45);
            let b = at(0.9, -0.45);
            let low = at(0., 1.);
            let c = at(0., 0.);
            for (face, tint) in [
                (vec![a, at(0., -0.94), b, c], PALE),
                (vec![a, c, low, at(-0.9, 0.55)], CYAN),
                (
                    vec![b, c, low, at(0.9, 0.55)],
                    Color32::from_rgb(51, 142, 163),
                ),
            ] {
                p.add(egui::Shape::convex_polygon(
                    face,
                    tint,
                    Stroke::new(0.85, INK),
                ));
            }
        }
        Universe::Sol => {
            p.circle_stroke(centre, radius * 0.77, Stroke::new(1.5, AMBER));
            let point = at(1., -0.61);
            p.line_segment([at(-1.2, 0.73), point], Stroke::new(1.45, PALE));
            p.circle_filled(point, 2.25, AMBER);
        }
    }
}

pub(super) fn departure(ui: &mut Ui, draft: &mut WorldRequest, initial_ship: &mut usize) {
    super::heading(ui, "恒星际航行", "新建写实航程");
    if ui.available_height() >= 340. {
        orbit(ui);
    } else {
        ui.colored_label(AMBER, "太阳系   /   地球轨道");
    }

    ui.colored_label(
        STEEL,
        "飞船已在轨道待命。可随时从存档列表进入同一世界的像素宇宙。",
    );
    for (label, value) in [
        ("世界名称", &mut draft.world_name),
        ("角色名称", &mut draft.char_name),
    ] {
        ui.horizontal(|ui| {
            ui.label(label);
            ui.add(
                egui::TextEdit::singleline(value)
                    .char_limit(64)
                    .desired_width((ui.available_width() - 12.).clamp(52., 342.)),
            );
        });
    }
    ui.separator();
    fleet(ui, initial_ship);
    outfit::flight_colours(ui, &mut draft.appearance);
}

fn fleet(ui: &mut Ui, selected: &mut usize) {
    let width = ui.available_width();
    let columns = if width >= 432. { 4 } else { 2 };
    let gap = 6.;
    let label = if columns == 4 { 66. } else { 0. };
    let cell = ((width - label + gap) / columns as f32 - gap).clamp(76., 105.);
    if columns == 2 {
        ui.label("初始舰型");
    }
    for (row, ships) in crate::data::SHIP_MODEL_NAMES.chunks(columns).enumerate() {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            if columns == 4 {
                ui.add_sized([label - gap, 32.], egui::Label::new("初始舰型"));
            }
            for (col, &(_, name)) in ships.iter().enumerate() {
                let id = row * columns + col;
                let active = id == *selected;
                let text =
                    egui::RichText::new(name)
                        .size(14.)
                        .color(if active { INK } else { PALE });
                let button = egui::Button::new(text)
                    .selected(active)
                    .fill(if active {
                        AMBER
                    } else {
                        Color32::from_rgb(25, 51, 72)
                    })
                    .corner_radius(4);
                let response = ui.add_sized([cell, 32.], button);
                if response.clicked() {
                    *selected = id;
                }
            }
        });
    }
}

fn orbit(ui: &mut Ui) {
    let width = ui.available_width();
    let (r, _) = ui.allocate_exact_size(vec2(width, 82.), egui::Sense::hover());
    let p = ui.painter_at(r);
    p.rect_filled(r, 5, Color32::from_rgb(13, 37, 58));
    // Project the departure orbit as a small navigation chart.
    if width > 276. {
        let centre = r.right_center() - vec2(68., 0.);
        for i in 0..24 {
            p.circle_filled(
                r.max - vec2(5. + (i * 37 % 146) as f32, 5. + (i * 47 % 71) as f32),
                0.9,
                STEEL,
            );
        }
        p.circle_filled(centre, 29., Color32::from_rgb(28, 72, 104));
        p.circle_stroke(centre, 29., Stroke::new(1.5, CYAN));
        p.circle_filled(centre + vec2(-3., 1.), 25., Color32::from_rgb(10, 35, 59));
        p.add(egui::Shape::ellipse_stroke(
            centre,
            vec2(56., 14.),
            Stroke::new(1., STEEL),
        ));
        let craft = centre + vec2(42., -9.);
        p.circle(craft, 4., AMBER, Stroke::new(1., INK));
    }
    let pos = r.left_center() + vec2(15., 0.);
    p.text(
        pos - vec2(0., 12.),
        Align2::LEFT_CENTER,
        "太阳系   /   SOL",
        FontId::proportional(13.),
        AMBER,
    );
    p.text(
        pos + vec2(0., 12.),
        Align2::LEFT_CENTER,
        "地球轨道",
        FontId::proportional(20.),
        PALE,
    );
}
