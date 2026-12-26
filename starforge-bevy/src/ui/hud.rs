//! Passive HUD: one painter for instrument geometry, flowing areas for text.
//! Coordinates are egui points, not the resolution of the 3D render target.

use super::{
    ALERT, AMBER, DIM, EguiIcons, HOTBAR_BOTTOM_INSET, HOTBAR_SLOT_SIZE, HudRuntime, INK, MINT,
    Player, RULE, Research, SUIT_CHIP_GAP, Settings, UiState, WELL, World, data, egui_fonts_ready,
    item_name, slots::Tile,
};
use crate::inventory::HOTBAR;
use crate::quests::{QuestDialog, Quests};
use crate::space::{self, FlightMode, ShipState, SpaceGame};
use bevy::prelude::{Camera, Camera3d, GlobalTransform, Query, Res, Vec3, With};
use bevy_egui::{EguiContexts, egui};
use egui::{
    Align2, Color32, FontId, Painter, Pos2, Rect, RichText, Stroke, StrokeKind, Vec2, pos2, vec2,
};

const MARGIN: f32 = 12.0;
const TRACK: Color32 = Color32::from_rgb(29, 56, 76);
const SKY: Color32 = Color32::from_rgb(112, 200, 255);

fn glass() -> Color32 {
    Color32::from_rgba_unmultiplied(6, 20, 34, 222)
}

fn fraction(value: f32, max: f32) -> f32 {
    if max > 0.0 && max.is_finite() && value.is_finite() {
        (value / max).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn card(
    ctx: &egui::Context,
    id: &'static str,
    pos: Pos2,
    pivot: Align2,
    width: f32,
    content: impl FnOnce(&mut egui::Ui),
) {
    let width = width.max(30.0);
    egui::Area::new(egui::Id::new(id))
        .pivot(pivot)
        .fixed_pos(pos)
        .default_width(width)
        .interactable(false)
        .fade_in(false)
        .show(ctx, |ui| {
            let frame = egui::Frame::new()
                .fill(glass())
                .stroke(Stroke::new(1.0, RULE))
                .corner_radius(4)
                .inner_margin(egui::Margin::symmetric(10, 8))
                .show(ui, |ui| {
                    ui.set_width(width - 22.0);
                    ui.spacing_mut().item_spacing = vec2(6.0, 3.0);
                    ui.visuals_mut().override_text_color = Some(INK);
                    content(ui);
                })
                .response
                .rect;
            // Short, paired inlays share a baseline with the section title.
            let edge = if pivot == Align2::RIGHT_TOP {
                frame.right_top()
            } else {
                frame.left_top()
            };
            let sign = if pivot == Align2::RIGHT_TOP {
                -1.0
            } else {
                1.0
            };
            for (from, to, color) in [(10.0, 32.0, MINT), (35.0, 40.0, AMBER)] {
                ui.painter().line_segment(
                    [edge + vec2(sign * from, 1.0), edge + vec2(sign * to, 1.0)],
                    Stroke::new(2.0, color),
                );
            }
        });
}

fn meter(painter: &Painter, rect: Rect, ratio: f32, segments: usize, color: Color32) {
    let stride = (rect.width() + 2.0) / segments as f32;
    if stride <= 2.0 {
        return;
    }
    for i in 0..segments {
        let start = rect.min + vec2(i as f32 * stride, 0.0);
        let cell = Rect::from_min_size(start, vec2(stride - 2.0, rect.height()));
        let level = (ratio * segments as f32 - i as f32).clamp(0.0, 1.0);
        if level < 1.0 {
            painter.rect_filled(cell, 1, TRACK);
        }
        if level > 0.0 {
            let fill = Rect::from_min_size(cell.min, vec2(cell.width() * level, cell.height()));
            painter.rect_filled(fill, 1, color);
            if fill.height() >= 8.0 && fill.width() >= 4.0 {
                let inner = fill.shrink(0.65);
                painter.hline(
                    inner.x_range(),
                    inner.top(),
                    Stroke::new(1.1, Color32::from_white_alpha(112)),
                );
                painter.hline(
                    inner.x_range(),
                    inner.bottom(),
                    Stroke::new(1.5, Color32::from_black_alpha(70)),
                );
            }
        }
    }
}

fn vitals(ui: &mut egui::Ui, p: &Player, ground: bool, runtime: &HudRuntime) {
    let mut stat = |key: &str, title: &str, color: Color32, visible: bool| {
        let value = p.stats.get(key);
        let max = p.stat_max(key);
        let ratio = fraction(value, max);
        let segmented = matches!(key, "hp" | "shield");
        if !visible && (segmented || ratio >= 0.82) {
            return;
        }
        let critical = ratio <= 0.25;
        let (row, _) = ui.allocate_exact_size(
            vec2(ui.available_width(), if segmented { 17.0 } else { 14.0 }),
            egui::Sense::hover(),
        );
        let paint = ui.painter();
        let accent = if critical { ALERT } else { color };
        if critical {
            paint.rect_filled(
                row.expand2(vec2(4.0, 0.5)),
                2,
                Color32::from_rgb(66, 34, 40),
            );
            paint.rect_filled(
                Rect::from_min_size(row.min - vec2(6.0, 0.0), vec2(2.5, row.height())),
                1,
                ALERT,
            );
        }
        let indent = if row.width() >= 146.0 { 18.0 } else { 0.0 };
        if indent > 0.0 {
            let center = row.left_center() + vec2(6.0, 0.0);
            match key {
                "hp" => {
                    for size in [vec2(4.0, 12.0), vec2(12.0, 4.0)] {
                        paint.rect_filled(Rect::from_center_size(center, size), 1, accent);
                    }
                }
                "shield" | "haz" => {
                    let pts = [
                        (-5.0, -4.0),
                        (0.0, -6.0),
                        (5.0, -4.0),
                        (4.0, 2.5),
                        (0.0, 6.0),
                        (-4.0, 2.5),
                    ];
                    paint.add(egui::Shape::convex_polygon(
                        pts.map(|(x, y)| center + vec2(x, y)).to_vec(),
                        accent.lerp_to_gamma(WELL, 0.52),
                        Stroke::new(1.5, accent),
                    ));
                    paint.line_segment(
                        [center - vec2(0.0, 3.5), center + vec2(0.0, 3.0)],
                        Stroke::new(1.0, accent),
                    );
                }
                "satiety" => {
                    paint.circle_stroke(center, 4.6, Stroke::new(1.2, accent));
                    paint.circle_filled(center, 2.3, accent);
                }
                "o2" => {
                    paint.circle_stroke(center - vec2(1.0, -1.0), 4.0, Stroke::new(1.7, accent));
                    paint.circle_filled(center + vec2(4.0, -4.0), 1.5, accent);
                }
                _ => {
                    paint.add(egui::Shape::line(
                        vec![
                            center + vec2(2.0, -5.0),
                            center - vec2(3.0, 0.0),
                            center + vec2(3.0, 0.0),
                            center + vec2(-2.0, 5.0),
                        ],
                        Stroke::new(1.7, accent),
                    ));
                }
            }
        }
        paint.text(
            row.left_center() + vec2(indent, 0.0),
            Align2::LEFT_CENTER,
            title,
            FontId::proportional(12.0),
            if critical { ALERT } else { INK },
        );
        let height = if segmented { 9.0 } else { 5.0 };
        let track = Rect::from_min_size(
            row.left_center() + vec2(34.0 + indent, -height * 0.5),
            vec2((row.width() - 82.0 - indent).max(0.0), height),
        );
        meter(
            paint,
            track,
            ratio,
            if segmented {
                max.round().clamp(1.0, 16.0) as usize
            } else {
                1
            },
            accent,
        );
        let text = if segmented {
            format!("{:.0}/{max:.0}", value.ceil())
        } else {
            format!("{:.0}%", ratio * 100.0)
        };
        paint.text(
            row.right_center(),
            Align2::RIGHT_CENTER,
            text,
            FontId::monospace(12.0),
            accent,
        );
    };
    stat("shield", "护盾", MINT, true);
    stat("hp", "生命", ALERT, true);
    stat("o2", "氧气", SKY, p.in_liquid);
    stat(
        "satiety",
        "饱食",
        MINT,
        !p.creative() && p.stats.satiety < 99.,
    );
    stat("haz", "防护", AMBER, false);
    if ground && !p.on_ground {
        stat("jet", "喷气", SKY, false);
    }
    if ground && p.hot_idx == -1 {
        stat("laser", "激光", MINT, p.mining.is_some());
    }
    if ground && let Some(scan) = runtime.scan.as_deref() {
        if scan.busy() {
            ui.colored_label(MINT, "探测中…");
        } else if !scan.echoes.is_empty() {
            ui.separator();
            let title = scan
                .focus()
                .map_or("追踪关闭", |e| data::block_by_id(e.block_id).name);
            ui.colored_label(AMBER, format!("Y  {title} · 切换资源"));
            let (bar, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), 3.), egui::Sense::hover());
            meter(ui.painter(), bar, scan.remaining / 25., 1, AMBER);
        }
        if scan.cd > 0. {
            ui.colored_label(DIM, format!("C   扫描冷却  {:.1} s", scan.cd));
        }
    }
}

fn objectives(ui: &mut egui::Ui, p: &Player, qs: &Quests, research: &Research, compact: bool) {
    if p.creative() {
        ui.label(RichText::new("自由建造").size(14.0).color(MINT).strong());
        ui.colored_label(INK, "P 物品库  ·  R 旋转机器");
        return;
    }
    if let Some(q) = qs.current_quest() {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 7.0;
            ui.label(
                RichText::new(format!("主线 {:02}", qs.idx + 1))
                    .size(12.0)
                    .color(DIM),
            );
            ui.label(RichText::new(q.title).size(14.0).color(MINT).strong());
            if let Some(progress) = qs.progress(p) {
                ui.colored_label(AMBER, progress);
            }
        });
        if !compact || qs.frontier.tracked.is_none() {
            ui.label(RichText::new(q.desc).size(13.0).color(INK));
        }
    }
    if !compact {
        let rank = crate::frontier::RANKS[qs.frontier.rank()].0;
        let orders = qs.frontier.active.iter().flatten().count();
        ui.separator();
        ui.colored_label(DIM, format!("L   边疆公会 · {rank}   委托 {orders}/3"));
    }
    if let Some(id) = qs.frontier.tracked.as_deref()
        && let Some(route) = crate::frontier::EXPEDITIONS.iter().find(|r| r.id == id)
        && let Some(progress) = qs.frontier.routes.get(id)
        && let Some(step) = route.steps.get(progress.stage)
    {
        ui.colored_label(
            SKY,
            format!(
                "{}   {}/{}",
                route.name,
                progress.stage + 1,
                route.steps.len()
            ),
        );
        let (have, need) = qs
            .frontier
            .route_progress(route, p, &qs.placed, &research.techs);
        ui.horizontal_wrapped(|ui| {
            ui.label(step.title);
            ui.colored_label(AMBER, format!("{have}/{need}"));
        });
        if need > 0 && !compact {
            let (track, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), 3.0), egui::Sense::hover());
            meter(
                ui.painter(),
                track,
                fraction(have as f32, need as f32),
                1,
                SKY,
            );
        }
    }
    if let Some(sq) = &qs.side
        && !sq.done
    {
        ui.colored_label(
            AMBER,
            format!(
                "殖民地委托 · {} {}/{} · Cr {}",
                item_name(&sq.item),
                p.inv.count_item(&sq.item).min(sq.need),
                sq.need,
                sq.reward
            ),
        );
    }
}

/// A bounded badge provides a dark silhouette even on bright snow or bloom.
pub(super) fn badge(
    paint: &Painter,
    center: Pos2,
    width: f32,
    text: String,
    size: f32,
    color: Color32,
) -> Rect {
    let label = paint.layout(
        text,
        FontId::proportional(size),
        color,
        (width - 20.0).max(16.0),
    );
    let rect = Rect::from_center_size(center, label.size() + vec2(18.0, 6.0));
    paint.rect_filled(rect, 3, glass());
    paint.galley(rect.min + vec2(9.0, 3.0), label, color);
    rect
}

fn reticle(
    paint: &Painter,
    center: Pos2,
    player: &Player,
    world: Option<&World>,
    ground: bool,
    scan: Option<&super::ScanState>,
    prompt: Option<&str>,
) {
    if player.dead {
        return;
    }
    let mining = player.mining.as_ref().filter(|_| ground);
    let mut target = None;
    if ground
        && player.hot_idx == -1
        && let Some(world) = world
    {
        // Read an active target directly; only probe a short ray while aiming.
        let cell = mining.map(|m| m.target).or_else(|| {
            world
                .raycast(player.eye64(), player.look_dir(), 6.0)
                .map(|hit| hit.0)
        });
        if let Some([x, y, z]) = cell {
            target = Some(data::block_by_id(world.get(x, y, z)));
        }
    }
    let mineable = target.is_some_and(|b| b.hard.is_finite() && b.hard > 0.0);
    let tint = if mining.is_some() {
        AMBER
    } else if prompt.is_some() || mineable {
        MINT
    } else if target.is_some() {
        ALERT
    } else {
        INK
    };
    // Dark under-stroke keeps all four arms distinct against both sky and caves.
    for axis in [
        vec2(1.0, 0.0),
        vec2(-1.0, 0.0),
        vec2(0.0, 1.0),
        vec2(0.0, -1.0),
    ] {
        let arm = [center + axis * 3.5, center + axis * 9.0];
        paint.line_segment(arm, Stroke::new(4.0, WELL));
        paint.line_segment(arm, Stroke::new(2.0, tint));
    }
    if let Some(m) = mining {
        let progress = fraction(m.prog, 1.0);
        let track = Rect::from_center_size(center + vec2(0.0, 18.0), vec2(86.0, 5.0));
        paint.rect_filled(track.expand(2.0), 1, WELL);
        meter(paint, track, progress, 8, AMBER);
        let name = target.map_or("采矿", |b| b.name);
        let slow = if !player.creative()
            && target.is_some_and(|b| scan.is_some_and(|s| s.calibrated(m.target, b.id)))
        {
            " · 校准 +50%"
        } else if player.stats.laser <= 0.0 && !player.creative() {
            " · 低功率"
        } else {
            ""
        };
        badge(
            paint,
            center + vec2(0.0, 38.0),
            260.0,
            format!("{name}   {:.0}%{slow}", progress * 100.0),
            13.0,
            AMBER,
        );
    } else if let Some(prompt) = prompt {
        badge(
            paint,
            center + vec2(0.0, 36.0),
            320.0,
            prompt.to_owned(),
            14.0,
            MINT,
        );
    } else if let Some(b) = target
        && (b.ore || !mineable)
    {
        let text = if mineable {
            b.name.to_owned()
        } else {
            format!("{} · 不可开采", b.name)
        };
        badge(paint, center + vec2(0.0, 32.0), 230.0, text, 12.0, tint);
    }
}

/// Keep the bar centered until it would collide with the map, then slide it
/// before reducing icon size.
fn hotbar_rect(screen: Rect, map: bool) -> (Rect, f32) {
    let left = screen.left()
        + if map {
            crate::minimap::map_size(screen) + 28.0
        } else {
            MARGIN
        };
    let right = screen.right() - MARGIN;
    let available = (right - left).max(0.0);
    let gap = if available < 420.0 { 2.0 } else { 4.0 };
    let count = (HOTBAR + 1) as f32;
    let slot = ((available - gap * (count - 1.0)) / count)
        .floor()
        .clamp(0.0, HOTBAR_SLOT_SIZE);
    let width = slot * count + gap * (count - 1.0);
    let x = (screen.center().x - width * 0.5).max(left);
    (
        Rect::from_min_size(
            pos2(x, screen.bottom() - HOTBAR_BOTTOM_INSET - slot),
            vec2(width, slot),
        ),
        gap,
    )
}

fn hotbar(paint: &Painter, screen: Rect, p: &Player, cache: &EguiIcons, map: bool) {
    let (bar, gap) = hotbar_rect(screen, map);
    let size = bar.height();
    if size < 12.0 {
        return;
    }
    paint.rect_filled(bar.expand(5.0), 5, glass());
    for digit in 0..=HOTBAR {
        let tile = if digit == 0 {
            Tile::laser(p.stats.laser)
        } else {
            Tile::stack(p.inv.slots.get(digit - 1).and_then(Option::as_ref)).digit(digit)
        };
        let rect = Rect::from_min_size(
            bar.min + vec2((size + gap) * digit as f32, 0.0),
            Vec2::splat(size),
        );
        tile.selected(p.hot_idx == digit as i32 - 1)
            .paint(paint, cache, rect);
    }
    let label = if p.hot_idx == -1 {
        format!("采矿激光   {:.0}%", fraction(p.stats.laser, 100.0) * 100.0)
    } else if let Some(slot) = p.selected_item() {
        let item = data::item_by_key(&slot.item);
        let name = item.map_or(slot.item.as_str(), |i| i.name);
        if item.is_some_and(|i| i.cat == "mach") && bar.width() >= 300.0 {
            let dir = ["东", "南", "西", "北"][p.effective_dir() as usize % 4];
            format!("{name} ×{}   ·   朝{dir}   R 旋转", slot.n)
        } else {
            format!("{name}   ×{}", slot.n)
        }
    } else {
        "空槽".to_owned()
    };
    badge(
        paint,
        bar.center_bottom() + vec2(0.0, 12.0),
        bar.width(),
        label,
        12.0,
        INK,
    );
}

fn dialog_box(ctx: &egui::Context, screen: Rect, dialog: &QuestDialog, bottom: f32) {
    let Some(line) = dialog.lines.get(dialog.idx) else {
        return;
    };
    let end = line
        .char_indices()
        .nth(dialog.chars as usize)
        .map_or(line.len(), |(byte, _)| byte);
    card(
        ctx,
        "dialogbox",
        pos2(screen.center().x, bottom),
        Align2::CENTER_BOTTOM,
        (screen.width() - 36.0).min(608.0),
        |ui| {
            ui.horizontal(|ui| {
                ui.colored_label(MINT, &dialog.name);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if end == line.len() {
                        ui.colored_label(AMBER, "E   继续");
                    }
                });
            });
            ui.label(RichText::new(&line[..end]).size(15.0).color(INK));
        },
    );
}

fn messages(
    paint: &Painter,
    screen: Rect,
    player: &Player,
    state: &UiState,
    top: f32,
    width: f32,
    space_scene: bool,
) {
    let center = screen.center();
    let reserve = if state.big.is_some() { 128.0 } else { 64.0 };
    let mut y = top.min(center.y - reserve).max(screen.top() + 8.0);
    if let Some((title, sub, remaining)) = &state.big {
        let mut layer = paint.clone();
        layer.set_opacity(fraction(*remaining, 0.35));
        let text_size = (width / 19.0).clamp(16.0, 26.0);
        let title = layer.layout(
            title.clone(),
            FontId::proportional(text_size),
            MINT,
            width - 24.0,
        );
        let sub = layer.layout(sub.clone(), FontId::proportional(14.0), INK, width - 24.0);
        let rect = Align2::CENTER_TOP.anchor_size(
            pos2(center.x, y),
            vec2(
                (title.size().x.max(sub.size().x) + 24.0).min(width),
                title.size().y + sub.size().y + 20.0,
            ),
        );
        layer.rect(rect, 4, glass(), Stroke::new(1.0, RULE), StrokeKind::Inside);
        layer.rect_filled(
            Rect::from_center_size(rect.center_top(), vec2(46.0, 2.0)),
            0,
            AMBER,
        );
        layer.galley(
            rect.center_top() + vec2(-title.size().x * 0.5, 7.0),
            title,
            MINT,
        );
        layer.galley(
            rect.center_bottom() - vec2(sub.size().x * 0.5, sub.size().y + 8.0),
            sub,
            INK,
        );
        y = rect.bottom() + 6.0;
    }
    // Keep the newest messages visible; never build layouts for a backlog.
    for (text, remaining) in player.toasts.iter().rev().take(3) {
        if space_scene
            && (text.contains("WASD")
                || text.contains("W A S D")
                || text.contains("Tab")
                || text.contains("图鉴收录")
                || text.contains("夜幕降临"))
        {
            continue;
        }
        if y + 28.0 >= center.y - 18.0 {
            break;
        }
        let mut layer = paint.clone();
        layer.set_opacity(fraction(*remaining, 0.6));
        let r = badge(
            &layer,
            pos2(center.x, y + 13.0),
            width,
            text.clone(),
            14.0,
            INK,
        );
        y = r.bottom() + 5.0;
    }
}

/// Normalize through camera projection instead of applying the window scale to
/// the low-resolution 3D render target (which may have a different scale).
pub(super) fn projected(
    camera: &Camera,
    transform: &GlobalTransform,
    screen: Rect,
    point: Vec3,
) -> Option<Pos2> {
    let ndc = camera.world_to_ndc(transform, point)?;
    if !ndc.is_finite() || !(0.0..=1.0).contains(&ndc.z) {
        return None;
    }
    Some(screen.center() + vec2(ndc.x * screen.width(), -ndc.y * screen.height()) * 0.5)
}

#[allow(clippy::too_many_arguments)]
fn flight(
    paint: &Painter,
    screen: Rect,
    supplies: &crate::player::SupplyView,
    mode: FlightMode,
    cockpit: bool,
    ship: &ShipState,
    game: Option<&SpaceGame>,
    world: Option<&World>,
    camera: Option<(&Camera, &GlobalTransform)>,
    runtime: &HudRuntime,
) {
    let center = screen.center();
    if mode == FlightMode::Space
        && let (Some(game), Some(camera)) = (game, camera)
    {
        super::navigation::orbital(paint, screen, ship, game, runtime, camera);
    }
    if mode == FlightMode::Atmo && ship.gear_down {
        super::navigation::attitude(paint, screen, ship);
    }
    let width = (screen.width() - 24.0).min(if cockpit {
        (screen.height() * 0.52).clamp(244., 420.)
    } else {
        760.
    });
    let origin = pos2(center.x, screen.bottom() - 12.0);
    let compact = width < 580.0;
    let mut top = origin.y;
    let hint = match mode {
        FlightMode::Atmo => {
            "G 主引擎 · U 起落架 · Ctrl 下降 · 空格爬升 · W/S 油门 · E 离座 · F 视角"
        }
        FlightMode::Space => {
            "I 虫洞 · W/S 油门 · 空格/Ctrl 升降 · Shift 加力 · J 脉冲 · 左键开火 · C 扫描 · M 星图 · F 视角 · E 离座"
        }
        FlightMode::Warping => "曲速跃迁中",
        _ => "",
    };
    if cockpit && !hint.is_empty() {
        let available = (screen.width() - 530.).max(160.);
        if available >= 330. {
            badge(
                paint,
                screen.center_top() + vec2(0., 18.),
                available,
                hint.to_string(),
                12.,
                DIM,
            );
        }
    } else if !hint.is_empty() {
        let label = paint.layout(hint.into(), FontId::proportional(13.0), DIM, width - 16.0);
        let r = Align2::CENTER_BOTTOM.anchor_size(origin, label.size() + vec2(16.0, 8.0));
        paint.rect_filled(r, 3, glass());
        paint.galley(r.min + vec2(8.0, 4.0), label, DIM);
        top = r.top() - 5.0;
    }
    let mut approach_color = AMBER;
    let altitude = if matches!(mode, FlightMode::Atmo) {
        let floor = world.map_or(0, |w| {
            w.top_at(ship.pos.x.floor() as i32, ship.pos.z.floor() as i32)
        });
        let clearance = ship.pos.as_vec3().y - (floor + 1) as f32 - space::SHIP_BOX[1];
        format!(
            "{} · {} · 离地 {:.1} m",
            if ship.engine_on {
                "主引擎开"
            } else {
                "主引擎关 · G 启动"
            },
            if !ship.gear_down {
                "起落架收起"
            } else if ship.gear_extension < 1. {
                "放架中"
            } else if ship.speed.abs() > 3. {
                "请减速至 3 以下"
            } else if ship.pitch.abs() > 0.24 || ship.cam_roll.abs() > 0.24 {
                "请调平机身"
            } else if clearance <= 35. && ship.engine_on {
                if clearance >= -0.01
                    && world.is_some_and(|w| space::landing_site_clear(ship, w, floor))
                {
                    approach_color = MINT;
                    "Ctrl 垂降"
                } else {
                    approach_color = ALERT;
                    "请更换落点"
                }
            } else {
                "起落架已放下"
            },
            clearance.max(0.)
        )
    } else if let Some(game) = game {
        let planet = game.planet();
        let d = ship.pos.as_vec3().distance(Vec3::from(planet.pos)) - planet.radius;
        format!("{} · {:.0} u", planet.name, d.max(0.0))
    } else {
        String::new()
    };
    let cells = supplies.cells;
    let fuel = format!("氚 {}   曲率电池 {}", supplies.tritium, cells);
    let rect = Align2::CENTER_BOTTOM.anchor_size(
        pos2(center.x, top),
        vec2(
            width,
            if cockpit && ship.speed.abs() < 999.5 {
                44.
            } else if compact {
                72.0
            } else {
                50.0
            },
        ),
    );
    paint.rect(rect, 4, glass(), Stroke::new(1.0, RULE), StrokeKind::Inside);
    if !cockpit || ship.speed.abs() >= 999.5 {
        let speed_y = if compact {
            rect.top() + 16.0
        } else {
            rect.center().y
        };
        paint.text(
            pos2(center.x, speed_y),
            Align2::CENTER_CENTER,
            format!("{:.0} u/s", ship.speed),
            FontId::monospace(21.0),
            MINT,
        );
    }
    if compact {
        paint.text(
            rect.center_bottom() - vec2(0.0, 31.0),
            Align2::CENTER_CENTER,
            fuel,
            FontId::proportional(13.0),
            INK,
        );
        paint.text(
            rect.center_bottom() - vec2(0.0, 13.0),
            Align2::CENTER_CENTER,
            altitude,
            FontId::proportional(13.0),
            approach_color,
        );
    } else {
        paint.text(
            rect.left_center() + vec2(14.0, 0.0),
            Align2::LEFT_CENTER,
            fuel,
            FontId::proportional(14.0),
            INK,
        );
        paint.text(
            rect.right_center() - vec2(14.0, 0.0),
            Align2::RIGHT_CENTER,
            altitude,
            FontId::proportional(14.0),
            approach_color,
        );
    }
    if ship.pulse_charge > 0.0 && ship.pulse_charge < 1.0 {
        meter(
            paint,
            Rect::from_center_size(rect.center_top(), vec2(width - 22.0, 4.0)),
            fraction(ship.pulse_charge, 1.0),
            20,
            MINT,
        );
        badge(
            paint,
            rect.center_top() - vec2(0.0, 18.0),
            width,
            format!("脉冲充能 {:.0}%", ship.pulse_charge * 100.0),
            13.0,
            MINT,
        );
    }
    if mode == FlightMode::Space
        && let Some(lock) = game.and_then(|g| g.warp_lock.as_ref())
    {
        let target = space::galaxy_dir(lock.seed);
        let forward = space::ship_forward(ship.yaw, ship.pitch);
        let align = forward.dot(target);
        let aligned = align >= 0.94;
        let hint = if !aligned {
            if forward.cross(target).y > 0.0 {
                "向左转"
            } else {
                "向右转"
            }
        } else if cells == 0 {
            "缺少曲率电池"
        } else if !ship.pulsing || ship.speed < space::WARP_ENGAGE_SPEED {
            "按住 J 加速"
        } else {
            "已对准"
        };
        let color = if aligned && cells > 0 { MINT } else { AMBER };
        badge(
            paint,
            screen.center_top() + vec2(0.0, 44.0),
            (screen.width() - 540.0).clamp(190.0, 490.0),
            format!(
                "锁定 {} · {hint} · {:.0}%",
                lock.name,
                align.max(0.0) * 100.0
            ),
            14.0,
            color,
        );
    }
}

#[allow(clippy::too_many_arguments)]
pub fn hud_system(
    mut contexts: EguiContexts,
    cache: Res<EguiIcons>,
    player: Query<(&Player, &crate::player::SupplyView)>,
    world: Option<Res<World>>,
    ui: Res<UiState>,
    research: Res<Research>,
    settings: Res<Settings>,
    space: Res<crate::daynight::SpaceFactor>,
    mode: Res<FlightMode>,
    ship: Option<Res<ShipState>>,
    game: Option<Res<SpaceGame>>,
    quests: Option<Res<Quests>>,
    runtime: HudRuntime,
    cam_q: Query<(&Camera, &GlobalTransform), With<Camera3d>>,
) {
    if ui.locked() || runtime.console.as_deref().is_some_and(|c| c.open) {
        return;
    }
    let Ok((p, supplies)) = player.single() else {
        return;
    };
    let Ok(ctx) = contexts.ctx_mut() else { return };
    if !egui_fonts_ready(ctx) {
        return;
    }
    // Populate glyphs and first-pass area sizes in the same egui context.
    // Restore all existing paint lists even on early return from HUD layout.
    let loading = *runtime.state.get() == crate::GameState::Loading;
    let original = loading.then(|| ctx.graphics_mut(std::mem::take));
    let draw = || {
        let screen = ctx.content_rect();
        if screen.width() < 200.0 || screen.height() < 150.0 {
            return;
        }
        let paint = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Middle,
            egui::Id::new("instruments"),
        ));
        let ground = *mode == FlightMode::Planet;
        let radial = runtime
            .input
            .as_deref()
            .is_some_and(|input| input.radial.open);
        let map = crate::minimap::map_size(screen) > 0.0
            && matches!(*mode, FlightMode::Planet | FlightMode::Seated)
            && world.is_some()
            && runtime.minimap.as_deref().is_some_and(|m| m.visible);
        let compact = screen.width() < 820.0 || screen.height() < 520.0;
        let edge = ((screen.width() - MARGIN * 3.0) * 0.5).min(if compact { 190.0 } else { 250.0 });
        card(
            ctx,
            "vitals",
            screen.left_top() + Vec2::splat(MARGIN),
            Align2::LEFT_TOP,
            edge,
            |ui| {
                if !compact {
                    ui.horizontal(|ui| {
                        if let Some(w) = world.as_deref().filter(|_| ground) {
                            if w.biome().key == "lush" {
                                let region =
                                    w.g.origin(p.pos.x.floor() as f32, p.pos.z.floor() as f32).1;
                                ui.colored_label(MINT, format!("起源星 · {}", region.name()));
                            } else {
                                ui.colored_label(MINT, w.biome().name);
                            }
                        } else if let Some(g) = game.as_deref() {
                            ui.colored_label(MINT, &g.galaxy.name);
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.colored_label(AMBER, format!("Cr {}", p.credits));
                        });
                    });
                    ui.separator();
                }
                if mode.flight_input()
                    && let Some(ship) = ship.as_deref()
                {
                    let hull = fraction(ship.hp, ship.hp_max);
                    let ink = if hull < 0.3 { ALERT } else { SKY };
                    ui.colored_label(ink, format!("船体   {:.0} / {:.0}", ship.hp, ship.hp_max));
                    let (bar, _) = ui
                        .allocate_exact_size(vec2(ui.available_width(), 8.), egui::Sense::hover());
                    meter(ui.painter(), bar, hull, 10, ink);
                    if *mode == FlightMode::Atmo && ship.gear_down {
                        ui.colored_label(
                            AMBER,
                            format!(
                                "仰角 {:+.0}°  横滚 {:+.0}°",
                                ship.pitch.to_degrees(),
                                ship.cam_roll.to_degrees()
                            ),
                        );
                    }
                }
                vitals(ui, p, ground, &runtime);
                if ground && let Some(w) = world.as_deref() {
                    let b = w.biome();
                    if p.stats.haz < 82.0 && !b.haz_name.is_empty() {
                        ui.colored_label(AMBER, b.haz_name);
                    }
                    if !compact && let Some(g) = game.as_deref() {
                        ui.horizontal_wrapped(|ui| {
                            ui.colored_label(
                                DIM,
                                format!("{} · 海拔 {:.0} m", g.galaxy.name, p.eye().y),
                            );
                            if let Some(day) = runtime.day.as_deref() {
                                let up = crate::cube::direction(bevy::math::DVec2::new(
                                    p.pos.x, p.pos.z,
                                ))
                                .as_vec3();
                                let minute =
                                    (crate::daynight::local_clock(day.0, up) * 1440.) as u32 % 1440;
                                let daylight = crate::daynight::daylight_from_cosine(
                                    up.dot(crate::daynight::body_sun(day.0)),
                                );
                                let tint = if daylight > 0.35 { AMBER } else { SKY };
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.label(
                                            RichText::new(format!(
                                                "{:02}:{:02}",
                                                minute / 60,
                                                minute % 60
                                            ))
                                            .monospace()
                                            .color(tint),
                                        );
                                    },
                                );
                            }
                        });
                    }
                }
                if space.0 > 0.01 && ground {
                    ui.colored_label(SKY, format!("轨道高度 {:.0}%", space.0 * 100.0));
                }
                let power = &runtime.power;
                if power.used > 0.0 || power.generation > 0.0 {
                    ui.colored_label(
                        if power.sat < 0.99 { ALERT } else { AMBER },
                        format!("电网  {:.0} / {:.0} kW", power.generation, power.used),
                    );
                }
                if settings.show_fps {
                    let s = &runtime.lod.stats;
                    ui.separator();
                    if let Some(perf) = runtime.pacing.as_deref() {
                        ui.small(format!("{:.0} FPS  ·  P95 {:.1} ms", perf.fps, perf.p95_ms));
                        let (plot, _) = ui.allocate_exact_size(
                            vec2(ui.available_width(), 24.),
                            egui::Sense::hover(),
                        );
                        let painter = ui.painter();
                        painter.rect_filled(plot, 1, WELL);
                        let w = plot.width() / 60.;
                        for (i, ms) in perf.samples().enumerate() {
                            let x = plot.left() + w * (i as f32 + 0.5);
                            let tint = if ms > 33.34 {
                                ALERT
                            } else if ms > 18. {
                                AMBER
                            } else {
                                MINT
                            };
                            painter.vline(
                                x,
                                (plot.bottom() - ms.min(50.) * 0.48)..=plot.bottom(),
                                Stroke::new((w - 0.7).max(1.), tint),
                            );
                        }
                        painter.hline(
                            plot.x_range(),
                            plot.bottom() - 8.,
                            Stroke::new(1., Color32::from_white_alpha(135)),
                        );
                        if perf.level > 0 {
                            ui.small(format!(
                                "动态减负 {}  ·  反射 {:.0} m",
                                perf.level,
                                perf.reflection_range()
                            ));
                        }
                    }
                    ui.small(format!(
                        "LOD 目标/驻留/可见 {}/{}/{}",
                        s.target_sections, s.resident_sections, s.visible_sections
                    ));
                    ui.small(format!(
                        "队列 {} · 本帧 {} · {:.2} ms · 回退 {}",
                        s.queued_sections, s.generated_this_frame, s.build_ms, s.parent_fallbacks
                    ));
                }
            },
        );
        if quests.is_some() || research.active.is_some() {
            card(
                ctx,
                "quests",
                screen.right_top() + vec2(-MARGIN, MARGIN),
                Align2::RIGHT_TOP,
                edge,
                |ui| {
                    if let Some(qs) = quests.as_deref() {
                        objectives(ui, p, qs, &research, compact);
                    }
                    if let Some((id, time)) = &research.active
                        && let Some(tech) = data::TECHS.iter().find(|t| t.id == id.as_str())
                    {
                        let ratio = fraction(*time, tech.time);
                        ui.separator();
                        ui.colored_label(
                            MINT,
                            format!("研究 · {}   {:.0}%", tech.name, ratio * 100.0),
                        );
                        let (r, _) = ui.allocate_exact_size(
                            vec2(ui.available_width(), 4.0),
                            egui::Sense::hover(),
                        );
                        meter(ui.painter(), r, ratio, 1, MINT);
                    }
                },
            );
        }
        if ground {
            hotbar(&paint, screen, p, &cache, map);
        } else if let Some(s) = ship.as_deref()
            && let Some(w) = s.deck
            && s.boarding.is_none()
            && mode.allows_cabin()
        {
            let airborne = mode.flight_input();
            badge(
                &paint,
                screen.center() + vec2(0., screen.height() * 0.15),
                screen.width() - 32.,
                w.prompt(airborne),
                14.,
                MINT,
            );
            if airborne {
                badge(
                    &paint,
                    screen.center_bottom() - vec2(0., 30.),
                    screen.width() - 32.,
                    format!(
                        "{} · {:.0} u/s · 船体 {:.0}/{:.0}",
                        if *mode == FlightMode::Atmo {
                            "悬停"
                        } else {
                            "航向保持"
                        },
                        s.speed,
                        s.hp,
                        s.hp_max
                    ),
                    14.,
                    AMBER,
                );
            }
        } else if *mode == FlightMode::Seated {
            let ignition = if !ship.as_deref().is_some_and(|s| s.engine_on) {
                "G 启动主引擎".to_owned()
            } else if p.creative() {
                "G 关机 · W 起飞".to_owned()
            } else if game.as_deref().is_some_and(|g| g.fuel_loaded > 0) {
                "已加注 · G 关机 · W 起飞".to_owned()
            } else {
                format!("G 关机 · W 加注 / 起飞   ·   背包燃料 ×{}", supplies.fuel)
            };
            badge(
                &paint,
                screen.center() + vec2(0.0, screen.height() * 0.15),
                screen.width() - 32.0,
                ship.as_deref()
                    .and_then(ShipState::boarding_hint)
                    .map_or_else(
                        || format!("{ignition} · F 切换视角 · 右键环视 · E 离座"),
                        str::to_owned,
                    ),
                14.0,
                MINT,
            );
        } else if *mode != FlightMode::Station
            && let Some(ship) = ship.as_deref()
        {
            flight(
                &paint,
                screen,
                supplies,
                *mode,
                runtime.ship_cam.as_deref().is_some_and(|cam| !cam.third),
                ship,
                game.as_deref(),
                world.as_deref(),
                cam_q.single().ok(),
                &runtime,
            );
        }
        if radial {
            return;
        }
        let dialog = quests
            .as_deref()
            .and_then(|q| q.dialog.as_ref().or(q.side_dialog.as_ref()));
        if let Some(dialog) = dialog {
            let tutorial = runtime
                .tutorial
                .as_deref()
                .is_some_and(|t| t.hint.is_some() && t.hint_fade > 0.01);
            let inset = if tutorial {
                170.0
            } else {
                HOTBAR_BOTTOM_INSET + HOTBAR_SLOT_SIZE + SUIT_CHIP_GAP + 42.0
            };
            let available = if map && screen.width() < 1024.0 && screen.width() >= 480.0 {
                Rect::from_min_max(
                    screen.min + vec2(crate::minimap::map_size(screen) + 24.0, 0.0),
                    screen.max,
                )
            } else {
                screen
            };
            dialog_box(ctx, available, dialog, screen.bottom() - inset);
        } else if *mode != FlightMode::Station && *mode != FlightMode::Seated {
            let prompt = ground
                .then(|| {
                    super::interaction_prompt(
                        p,
                        game.as_deref(),
                        ship.as_deref(),
                        quests.as_deref(),
                    )
                    .or(ui.prompt.as_deref())
                })
                .flatten();
            if ground
                && !p.dead
                && p.mining.is_none()
                && prompt.is_none()
                && ui.big.is_none()
                && let Ok(camera) = cam_q.single()
            {
                super::navigation::survey(&paint, screen, p.eye(), &runtime, camera);
            }
            reticle(
                &paint,
                screen.center(),
                p,
                world.as_deref(),
                ground,
                runtime.scan.as_deref(),
                prompt,
            );
        } else if *mode == FlightMode::Station
            && let Some(prompt) = &ui.prompt
        {
            badge(
                &paint,
                screen.center() + vec2(0.0, 36.0),
                screen.width() - 32.0,
                prompt.clone(),
                15.0,
                MINT,
            );
        }
        if ui.big.is_some() || !p.toasts.is_empty() {
            let width = (screen.width() - 2.0 * (edge + MARGIN + 8.0)).min(526.0);
            let (top, width) = if width < 220.0 {
                (140.0, (screen.width() - 36.0).min(440.0))
            } else {
                (92.0, width)
            };
            messages(
                &paint,
                screen,
                p,
                &ui,
                screen.top() + top,
                width,
                mode.space_scene(),
            );
        }
    };
    draw();
    if let Some(original) = original {
        ctx.graphics_mut(|g| *g = original);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hotbar_accounts_for_map_inset_and_all_ten_slots() {
        for width in [480.0, 640.0, 720.0, 800.0, 1024.0, 1920.0] {
            let screen = Rect::from_min_size(pos2(31.0, 15.0), vec2(width, 480.0));
            for map in [false, true] {
                let (bar, gap) = hotbar_rect(screen, map);
                assert_eq!(bar.height() * 10.0 + gap * 9.0, bar.width());
                assert!(screen.contains_rect(bar.expand(5.0)));
                assert!(bar.height() <= HOTBAR_SLOT_SIZE && bar.height() >= 24.0);
                assert_eq!(bar.bottom(), screen.bottom() - HOTBAR_BOTTOM_INSET);
                if map {
                    assert!(
                        bar.left() - 5.0 > screen.left() + crate::minimap::map_size(screen) + 20.0
                    );
                }
                if width >= 1024.0 || !map {
                    assert_eq!(bar.center().x, screen.center().x);
                }
            }
        }
    }

    #[test]
    fn meters_use_upgraded_capacity_and_bound_invalid_values() {
        assert_eq!(fraction(6.0, 10.0), 0.6);
        assert_eq!(fraction(90.0, 180.0), 0.5);
        assert_eq!(fraction(1.2, 1.0), 1.0);
        for (value, max) in [
            (-1.0, 8.0),
            (0.0, 0.0),
            (f32::NAN, 1.0),
            (1.0, f32::INFINITY),
        ] {
            assert_eq!(fraction(value, max), 0.0);
        }
    }

    #[test]
    fn extended_ramp_keeps_priority_over_consumables() {
        let mut p = Player::new(crate::data::Difficulty::Creative);
        p.pos = bevy::math::DVec3::new(0., 18., 5.1);
        let mut game = SpaceGame::new(data::home_galaxy());
        game.ship_pos = bevy::math::DVec3::new(0., 20., 0.);
        let ship = ShipState {
            yaw: 0.,
            ..Default::default()
        };
        assert_eq!(
            super::super::interaction_prompt(&p, Some(&game), Some(&ship), None),
            Some("[E] 开门，沿舷梯走入")
        );
        p.pos.z = 5.5;
        assert_eq!(
            super::super::interaction_prompt(&p, Some(&game), Some(&ship), None),
            None
        );
    }

    #[test]
    fn nearby_interactions_match_gameplay_radii_before_charging() {
        let ship = Some(Vec3::X * 4.5);
        let villager = Some(Vec3::Z * 3.5);
        assert_eq!(
            super::super::nearby_prompt(Vec3::ZERO, ship, villager),
            Some("[E] 检查飞船 / 登船")
        );
        assert_eq!(
            super::super::nearby_prompt(Vec3::ZERO, None, villager),
            Some("[E] 与殖民地联络官交谈")
        );
        assert_eq!(
            super::super::nearby_prompt(Vec3::NEG_Y, ship, villager),
            None
        );
    }
}
