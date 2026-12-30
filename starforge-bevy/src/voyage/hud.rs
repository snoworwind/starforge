//! Sol instrument glass, the seated pilot overlay and the chart and pause menus.
use super::*;
mod drift;
#[path = "hud_jump.rs"]
mod jump_glass;
#[path = "hud_missions.rs"]
mod mission_desk;
mod thermal;
#[path = "hud_transect.rs"]
mod transect;
use bevy_egui::{
    EguiContexts,
    egui::{self, Align2, Color32 as Ink, FontId, Painter, Pos2, Rect as Box2, Stroke, Ui, vec2},
};
pub(super) use mission_desk::Desk;
use std::f32::consts::TAU;

const SKY: Ink = Ink::from_rgb(118, 235, 238);
const TEXT: Ink = Ink::from_rgb(239, 248, 252);
const SOFT: Ink = Ink::from_rgb(182, 204, 218);
const AMBER: Ink = Ink::from_rgb(255, 192, 109);
const RULE: Ink = Ink::from_rgb(60, 89, 108);
const DARK: Ink = Ink::from_rgb(8, 18, 29);
const LEFT: Align2 = Align2::LEFT_CENTER;
const RIGHT: Align2 = Align2::RIGHT_CENTER;
const CENTER: Align2 = Align2::CENTER_CENTER;
const PLANETS: [Ink; 9] = [
    Ink::from_rgb(202, 190, 175),
    Ink::from_rgb(254, 201, 121),
    Ink::from_rgb(85, 177, 250),
    Ink::from_rgb(222, 229, 235),
    Ink::from_rgb(254, 146, 96),
    Ink::from_rgb(244, 193, 160),
    Ink::from_rgb(252, 219, 163),
    Ink::from_rgb(139, 231, 235),
    Ink::from_rgb(102, 155, 255),
];

fn pane(alpha: u8) -> Ink {
    Ink::from_rgba_unmultiplied(6, 16, 27, alpha)
}

pub(super) fn draw(
    mut contexts: EguiContexts,
    passport: Res<Passport>,
    mut flight: ResMut<Flight>,
    mut squad: ResMut<squad::Squad>,
    camera: Query<(&Camera, &GlobalTransform), With<Camera3d>>,
) {
    let Ok(ctx) = contexts.ctx_mut() else { return };
    if !crate::ui::egui_fonts_ready(ctx) {
        return;
    }
    let viewport = ctx.content_rect();
    if viewport.width() < 100. || viewport.height() < 100. {
        return;
    }
    if flight.panel == Panel::Radio && flight.bridge.desk {
        coop::panel(ctx, viewport, &mut squad, &mut flight);
        return;
    }
    if flight.panel == Panel::None && (flight.bridge.linked() || flight.crew.missing) {
        let text = if flight.crew.missing {
            "等待舰长同步   ·   F8 离舰归船   ·   O 通信".to_owned()
        } else if flight.bridge.suspended {
            "等待友舰位置   ·   F8 离席或放缆    ·    O 通信".to_string()
        } else {
            format!(
                "{}  /  正在拖带本舰    ·    F8 放缆    ·    O 通信",
                flight.bridge.link
            )
        };
        let p = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            "sol.joined".into(),
        ));
        let box2 = Box2::from_center_size(viewport.center_top() + vec2(0., 45.), vec2(520., 46.));
        p.rect_filled(box2, 4, pane(230));
        p.text(box2.center(), CENTER, text, FontId::proportional(16.), SKY);
        return;
    }
    if flight.panel == Panel::None && flight.arrival.is_none() && !flight.hidden {
        if flight.boarding.eva_distance().is_none() {
            let marker = jump_glass::draw(ctx, viewport, &passport.log, &flight);
            mission_desk::tracker(ctx, viewport, &passport.log, &flight, marker);
            if !flight.instruments.surveying() {
                transect::draw(ctx, viewport, &passport.log, &flight, camera.single().ok());
            }
            missions::instruments::draw(ctx, viewport, &passport.log, &flight);
        }
        radio::overlay(
            ctx,
            viewport,
            &squad,
            &passport,
            &flight,
            camera.single().ok(),
        );
    }
    match flight.panel {
        Panel::Radio => {
            radio::panel(ctx, viewport, &mut squad, &passport, &mut flight);
        }
        Panel::None => {
            if let Some(a) = &flight.arrival {
                arrival(ctx, viewport, passport.log.eye().body, a);
            } else if flight.cockpit && passport.log.walker.is_none() {
                if !flight.hidden || flight.helm.active() {
                    pilot(ctx, viewport, &passport.log, &flight);
                }
            } else if !flight.hidden || flight.hand.active {
                if flight.hand.active && flight.hand.hover.is_some() {
                    ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                instruments(ctx, viewport, &passport, &flight);
            }
        }
        _ => console(ctx, viewport, &passport, &mut flight),
    }
}

fn console(ctx: &egui::Context, viewport: Box2, passport: &Passport, flight: &mut Flight) {
    let (w, h) = match flight.panel {
        Panel::Chart => (1056., 572.),
        Panel::Missions => mission_desk::SIZE,
        Panel::Pause => (744., 472.),
        _ => return,
    };
    let scale = ((viewport.width() - 28.) / w)
        .min((viewport.height() - 28.) / h)
        .min(1.29);
    let size = vec2(w, h) * scale;
    let frame = Box2::from_center_size(viewport.center(), size);
    egui::Area::new(egui::Id::new(("sol_console", w as i32)))
        .order(egui::Order::Foreground)
        .fixed_pos(frame.min)
        .default_size(size)
        .constrain(false)
        .show(ctx, |ui| {
            ui.set_min_size(size);
            let p = ui.painter().clone().with_clip_rect(viewport);
            p.rect_filled(viewport, 0, pane(136));
            let deck = Deck {
                p,
                origin: frame.min,
                s: scale,
            };
            deck.p.rect(
                frame,
                6,
                pane(246),
                Stroke::new(1., RULE),
                egui::StrokeKind::Inside,
            );
            deck.fill([26., 0., 68., 3.], SKY);
            match flight.panel {
                Panel::Chart => chart(ui, &deck, &passport.log, flight),
                Panel::Missions => mission_desk::panel(ui, &deck, passport, flight),
                Panel::Pause => pause(ui, &deck, passport, flight),
                Panel::None | Panel::Radio => {}
            }
        });
}

struct Deck {
    p: Painter,
    origin: Pos2,
    s: f32,
}

impl Deck {
    fn pos(&self, x: f32, y: f32) -> Pos2 {
        self.origin + vec2(x, y) * self.s
    }
    fn area(&self, [x, y, w, h]: [f32; 4]) -> Box2 {
        Box2::from_min_size(self.pos(x, y), vec2(w, h) * self.s)
    }
    fn fill(&self, area: [f32; 4], color: Ink) {
        self.p.rect_filled(self.area(area), 1, color);
    }
    // Cut corners and a light rim keep the instrument edges visible over
    // both the night sky and sunlit cloud cover.
    fn glass(&self, [x, y, w, h]: [f32; 4], accent: Ink) {
        self.p.add(egui::Shape::convex_polygon(
            vec![
                self.pos(x, y),
                self.pos(x + w - 9., y),
                self.pos(x + w, y + 9.),
                self.pos(x + w, y + h),
                self.pos(x + 9., y + h),
                self.pos(x, y + h - 9.),
            ],
            pane(214),
            Stroke::new(1., RULE),
        ));
        self.fill([x, y, 29., 2.], accent);
    }

    fn gauge(&self, x: f32, y: f32, width: f32, fraction: f32, ink: Ink) {
        let step = width / 20.;
        let filled = fraction.clamp(0., 1.) * 20.;
        for i in 0..20 {
            let left = x + i as f32 * step;
            let part = (filled - i as f32).clamp(0., 1.);
            self.fill([left, y, step - 2., 4.], RULE);
            if part > 0. {
                self.fill([left, y, (step - 2.) * part, 4.], ink);
            }
        }
    }

    fn rule(&self, x: f32, y: f32, width: f32) {
        self.p.line_segment(
            [self.pos(x, y), self.pos(x + width, y)],
            Stroke::new(1., RULE),
        );
    }
    fn text(&self, x: f32, y: f32, anchor: Align2, size: f32, color: Ink, value: impl ToString) {
        self.p.text(
            self.pos(x, y),
            anchor,
            value,
            FontId::proportional(self.s * size),
            color,
        );
    }
    fn mono(&self, x: f32, y: f32, anchor: Align2, size: f32, color: Ink, value: impl ToString) {
        self.p.text(
            self.pos(x, y),
            anchor,
            value,
            FontId::monospace(self.s * size),
            color,
        );
    }
    fn paragraph(&self, x: f32, y: f32, width: f32, size: f32, value: &str) {
        let galley = self.p.layout(
            value.to_owned(),
            FontId::proportional(self.s * size),
            SOFT,
            self.s * width,
        );
        self.p.galley(self.pos(x, y), galley, SOFT);
    }
    fn button(
        &self,
        ui: &mut Ui,
        area: [f32; 4],
        label: &str,
        accent: bool,
        enabled: bool,
    ) -> bool {
        let rect = self.area(area);
        let reply = ui.interact(
            rect,
            ui.make_persistent_id(label),
            if enabled {
                egui::Sense::click()
            } else {
                egui::Sense::hover()
            },
        );
        let (fill, stroke, ink) = if !enabled {
            (DARK, RULE, SOFT)
        } else if accent {
            (if reply.hovered() { TEXT } else { SKY }, SKY, DARK)
        } else if reply.hovered() || reply.has_focus() {
            (RULE, SKY, TEXT)
        } else {
            (Ink::from_rgb(15, 32, 47), RULE, TEXT)
        };
        self.p.rect(
            rect,
            4,
            fill,
            Stroke::new(1., stroke),
            egui::StrokeKind::Inside,
        );
        if enabled && reply.has_focus() {
            self.p.rect_stroke(
                rect.expand(3. * self.s),
                5,
                Stroke::new(1.5, AMBER),
                egui::StrokeKind::Outside,
            );
        }
        self.p.text(
            rect.center(),
            CENTER,
            label,
            FontId::proportional(15.5 * self.s),
            ink,
        );
        enabled
            && reply
                .on_hover_cursor(if enabled {
                    egui::CursorIcon::PointingHand
                } else {
                    egui::CursorIcon::Default
                })
                .clicked()
    }
}

fn distance(m: f64) -> String {
    if m.abs() >= 100_000. {
        format!("{:.0} km", m / 1000.)
    } else if m.abs() >= 1000. {
        format!("{:.2} km", m / 1000.)
    } else {
        format!("{m:.1} m")
    }
}

fn coordinates(lat: f64, lon: f64) -> String {
    coordinate_pair(lat, lon, 3)
}

fn coordinate_pair(lat: f64, lon: f64, digits: usize) -> String {
    format!(
        "{:.digits$}°{}   {:.digits$}°{}",
        lat.abs(),
        if lat < 0. { "S" } else { "N" },
        lon.abs(),
        if lon < 0. { "W" } else { "E" }
    )
}

fn arrival(ctx: &egui::Context, view: Box2, id: usize, a: &scene::Arrival) {
    let mut p = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        "sol_handover".into(),
    ));
    p.set_opacity(1. - a.reveal);
    p.rect_filled(view, 0, Ink::from_rgb(3, 10, 18));
    let s = (view.height() / 600.)
        .min(view.width() / 720.)
        .clamp(0.42, 1.45);
    let c = view.center() - vec2(0., 34.) * s;
    sphere(&p, c, 39. * s, id);
    for (i, r) in [67., 91., 126.].into_iter().enumerate() {
        let radius = r * s;
        p.circle_stroke(c, radius, Stroke::new(1., RULE));
        let t = a.elapsed * (1.4 - i as f32 * 0.46) + i as f32 * 2.36;
        p.circle_filled(
            c + egui::Vec2::angled(t) * radius,
            3. * s,
            if i == 2 { AMBER } else { SKY },
        );
    }
    p.text(
        c + vec2(0., 164.) * s,
        CENTER,
        format!("SOL    /    {}", BODIES[id].code),
        FontId::monospace(19. * s),
        TEXT,
    );
    let label = if !a.models {
        "正在装载舰体与舱外服"
    } else if a.submitted.is_none() {
        "正在定位行星地表"
    } else {
        "正在校准光学系统"
    };
    p.text(
        c + vec2(0., 197.) * s,
        CENTER,
        label,
        FontId::proportional(15. * s),
        SKY,
    );
}

fn cabin_route(d: &Deck, width: f32, y: f32, log: &Journal, f: &Flight) {
    let x = width - 239.;
    d.glass([x, y, 220., 40.], SKY);
    let crew = &f.crew;
    let phase = match crew.transit {
        1 => Some("跃迁"),
        2 => Some("下降"),
        3 => Some("起飞"),
        _ => None,
    };
    if let Some(phase) = phase.filter(|_| crew.aboard()) {
        let body = if crew.transit == 1 {
            jump::passenger_destination(crew)
        } else {
            Some(log.ship.body)
        };
        let label = body.map_or_else(
            || phase.to_owned(),
            |id| format!("{phase}   /   {}", BODIES[id].name),
        );
        d.p.with_clip_rect(d.area([x + 12., y, 105., 20.])).text(
            d.pos(x + 12., y + 10.),
            LEFT,
            &crew.captain,
            FontId::proportional(d.s * 12.),
            SOFT,
        );
        d.mono(
            x + 207.,
            y + 10.,
            RIGHT,
            12.,
            SKY,
            format!("ETA  {} s", crew.eta),
        );
        d.text(x + 12., y + 28., LEFT, 14., TEXT, label);
        d.mono(
            x + 207.,
            y + 28.,
            RIGHT,
            13.,
            TEXT,
            format!("{:.0}%", crew.progress * 100.),
        );
        d.fill([x, y + 38., 220. * crew.progress, 2.], SKY);
        return;
    }
    let route = if crew.aboard() {
        format!(
            "{}  /  {}",
            crew.captain.chars().take(9).collect::<String>(),
            if log.ground() { "已着陆" } else { "同舰" }
        )
    } else if let Some(course) = f.course {
        let destination = match course {
            Course::Passage { to, .. } => to.body,
            _ => log.ship.body,
        };
        let eta = (1. - f.progress) * course.duration() / rooms::course_rate(log, f);
        d.fill([x, y + 38., 220. * f.progress, 2.], SKY);
        format!(
            "{}   /   {}    {:03.0} s",
            course.label(),
            BODIES[destination].name,
            eta.ceil()
        )
    } else if log.ground() {
        format!("{}   /   已着陆", BODIES[log.ship.body].name)
    } else if f.cruise > 0. {
        format!(
            "巡航    {:.0}%   /   {}",
            f.cruise * 100.,
            distance(f.velocity.length() as f64) + "/s"
        )
    } else {
        format!("{}   /   自动悬停", BODIES[log.ship.body].name)
    };
    d.text(width - 32., y + 20., RIGHT, 14., TEXT, route);
}

// A small, bow-up plan replaces orbital flight instruments while on foot.
// Positions and azimuth come from the cabin frame even during planet handoff.
fn interior(d: &Deck, width: f32, height: f32, log: &Journal, f: &Flight) {
    let Some(walker) = log.walker else { return };
    let local = boarding::deck::local(log.ship, walker);
    let q = local.xz();
    let lower = rooms::position(log).is_some();
    let status = if f.boarding.busy() {
        "舱内移动"
    } else if !lower {
        "舰桥"
    } else if q.y > 6. {
        "动力舱"
    } else if q.y < -10. && q.x > 1.5 {
        "气闸"
    } else if q.x.abs() < 1.55 {
        "主甲板"
    } else if q.x < 0. {
        "生活舱"
    } else {
        "货舱"
    };
    let x = 19.;
    let y = 19.;
    d.glass([x, y, 168., if lower { 227. } else { 40. }], SKY);
    d.text(x + 14., y + 20., LEFT, 16., TEXT, status);
    d.mono(
        x + 154.,
        y + 20.,
        RIGHT,
        13.,
        SKY,
        if lower {
            "D2"
        } else if local.y > 4. {
            "D1"
        } else {
            "LIFT"
        },
    );
    if lower {
        let at = |p: Vec2| d.pos(x + 73. + 5.4 * p.x, y + 113. + 5.4 * p.y);
        let bay = |cx, cz, w, h, active| {
            let r = Box2::from_center_size(at(Vec2::new(cx, cz)), vec2(w, h) * 5.4 * d.s);
            d.p.rect_filled(
                r,
                1.,
                if active {
                    Ink::from_rgb(29, 75, 87)
                } else {
                    Ink::from_rgb(25, 43, 56)
                },
            );
            d.p.rect_stroke(
                r,
                1.,
                Stroke::new(1., if active { SKY } else { RULE }),
                egui::StrokeKind::Inside,
            );
        };
        bay(0., -3.5, 2.8, 19., q.x.abs() < 1.5 && q.y < 6.);
        bay(5.5, -12., 11., 2.4, q.x > 1.5 && q.y < -10.);
        for s in [-1., 1.] {
            bay(
                s * 4.47,
                -0.85,
                5.9,
                13.3,
                s * q.x >= 1.5 && q.y > -8. && q.y < 6.,
            );
        }
        bay(0., 12.5, 14.8, 13., q.y >= 6.);
        for (cx, cz, label) in [
            (-10., -12., "内梯"),
            (12.6, -12., "气闸"),
            (-11., -3., "生活"),
            (11., -3., "货舱"),
            (0., 16., "动力"),
        ] {
            d.p.text(
                at(Vec2::new(cx, cz)),
                CENTER,
                label,
                FontId::proportional(12. * d.s),
                SOFT,
            );
        }
        for station in rooms::STATIONS {
            d.p.circle_filled(at(station.face().0), 2.3 * d.s, AMBER);
        }
        if let Some(pin) = missions::deck_pin(log) {
            d.p.circle_stroke(at(pin), 6.0 * d.s, Stroke::new(1.6 * d.s, SKY));
        }
        let dir = Quat::from_rotation_y(f.boarding.view(walker).yaw - log.ship.yaw) * Vec3::NEG_Z;
        // Match the port and the two seats on the printed, bow-up plan.
        d.p.line_segment(
            [at(Vec2::new(-7.4, 2.2)), at(Vec2::new(-7.4, 5.52))],
            Stroke::new(2.6 * d.s, SKY),
        );
        for z in [3.63, 4.80] {
            d.p.circle_filled(at(Vec2::new(-2.95, z)), 2.1 * d.s, SKY);
        }
        let (feet, heading) = f.boarding.seated_view().unwrap_or((q, dir.xz()));
        let tip = vec2(heading.x, heading.y);
        let c = at(feet);
        d.p.add(egui::Shape::convex_polygon(
            vec![
                c + tip * 8. * d.s,
                c + (-tip + tip.rot90()) * 4. * d.s,
                c + (-tip - tip.rot90()) * 4. * d.s,
            ],
            TEXT,
            Stroke::NONE,
        ));
    }
    cabin_route(d, width, y, log, f);
    let mid = width * 0.5;
    let (mut hint, mut sub) = boarding::hints(log, f);
    let hand = &f.hand;
    let ready = hand.hover.is_some();
    let mut detail = None;
    if !f.boarding.busy() && f.boarding.place().is_none() {
        let cursor = d.pos(width * hand.cursor.x, height * hand.cursor.y);
        let pressed = hand.flash.is_some_and(|(hit, _)| hand.hover == Some(hit));
        if let Some(hit) = hand.hover {
            let color = if pressed { TEXT } else { AMBER };
            d.p.circle_stroke(
                cursor,
                if pressed { 5. } else { 8. } * d.s,
                Stroke::new(1.5, color),
            );
            match hit {
                touch::Hit::Panel(station, key) => {
                    hint = station.help_for(key, f);
                    sub = if hand.active {
                        "左键操作   ·   Esc 收回鼠标"
                    } else {
                        "左键操作   ·   C / 左 Alt 移动指针"
                    };
                }
                touch::Hit::Furniture(place) => {
                    detail = Some(format!(
                        "左键   {}{}",
                        if place.berth() { "躺入" } else { "坐到" },
                        place.label()
                    ));
                    sub = "E   操作   ·   鼠标环视";
                }
                touch::Hit::Lift => hint = "长按左键或 E   启动升降梯",
                touch::Hit::Pilot if f.crew.aboard() => {
                    hint = "主座由舰长保留   ·   请使用左右副座"
                }
                touch::Hit::Pilot => hint = "长按左键或 E   入座驾驶",
            }
        } else if hand.active {
            hint = "将指针移到屏幕、按键或座位上";
            sub = "左键操作   ·   Esc 收回鼠标";
        } else if lower && q.y > -10. {
            d.p.circle_filled(cursor, 1.65 * d.s, Ink::from_white_alpha(172));
            sub = "左键操作   ·   C / 左 Alt 移动指针";
        }
    } else if f.boarding.settled() && !(f.crew.aboard() && f.boarding.copilot()) {
        sub = "鼠标环视   ·   左键或 E 起身";
    }
    d.glass(
        [mid - 171., height - 91., 342., 68.],
        if ready { AMBER } else { SKY },
    );
    d.text(
        mid,
        height - 71.,
        CENTER,
        16.,
        if ready { AMBER } else { TEXT },
        detail.as_deref().unwrap_or(hint),
    );
    d.text(mid, height - 43., CENTER, 13.5, SKY, sub);
    d.fill(
        [mid - 171., height - 25., 342. * f.boarding.progress(), 2.],
        SKY,
    );
    if !f.notice.is_empty() {
        let text = d.p.layout(
            f.notice.clone(),
            FontId::proportional(14.5 * d.s),
            TEXT,
            (width - 510.).min(425.) * d.s,
        );
        let frame = Box2::from_center_size(d.pos(mid, y + 21.), text.size() + vec2(26., 15.) * d.s);
        d.p.rect_filled(frame, 2, pane(196));
        d.p.galley(frame.center() - text.size() * 0.5, text, TEXT);
    }
}

// Keep a direction cue visible even when the ship or jump target is directly
// behind the camera. The edge limit leaves the telemetry and action areas clear.
fn project_marker(view: Box2, fov: f32, ray: Vec3) -> (Pos2, bool) {
    let lens = view.height() * 0.5 / (0.5 * fov.to_radians()).tan();
    let bounds = view.size() * vec2(0.33, 0.30);
    let delta = vec2(ray.x, -ray.y);
    let offset = if delta.length_sq() < 1e-10 && ray.z >= 0. {
        vec2(lens * 10., 0.)
    } else {
        delta * (lens / (-ray.z).max(0.001))
    };
    let scale = (offset.x.abs() / bounds.x).max(offset.y.abs() / bounds.y);
    (
        view.center() + offset / scale.max(1.),
        scale > 1. || ray.z >= 0.,
    )
}

// Keep the bends fixed over the short coast prediction. A transverse
// drift can pay out significant line when the final segment is short.
fn coast_payout(cable: Vec3, velocity: Vec3, swing: Vec3) -> f32 {
    (cable + velocity * boarding::Boarding::EVA_LOOKAHEAD + swing).length() - cable.length()
}

fn tether_alert(length: f32, payout: f32, returning: bool) -> Option<&'static str> {
    let remaining = boarding::TETHER_LENGTH - length;
    if returning {
        None
    } else if remaining < 0.05 {
        Some("安全索已绷紧")
    } else if remaining < 5. && payout <= 0.005 {
        Some("安全索接近极限")
    } else if remaining < 5. || remaining < payout {
        Some("接近极限   ·   X 制动")
    } else {
        None
    }
}

// Clip only the EVA cue against the two instrument banks. Preserve the
// existing camera projection for all targets that fit inside this viewport.
fn eva_marker(view: Box2, fov: f32, ray: Vec3, scale: f32, inset: f32) -> (Pos2, bool) {
    let (mut marker, mut offscreen) = project_marker(view, fov, ray);
    let offset = marker - view.center();
    if offset.x.abs() + (inset + 229. + 57.) * scale > view.width() * 0.5 {
        let high = view.height() * 0.5 - (inset + 119. + 20.) * scale;
        if offset.y < -high {
            marker = view.center() + offset * (high / -offset.y);
            offscreen = true;
        }
    }
    // Reserve the full arrowhead above the lower recovery controls.
    let bottom = view.height() * 0.5 - (inset + 68. + 20.) * scale;
    if offset.y > bottom {
        marker = view.center() + offset * (bottom / offset.y);
        offscreen = true;
    }
    (marker, offscreen)
}

// Both length and rate use the actual reel state. Relative velocity is
// not payout when a pilot is moving tangentially to the last bend.
fn reel_label(rate: f32) -> (&'static str, f32) {
    if rate >= 0.005 {
        ("放缆", rate)
    } else if rate <= -0.005 {
        ("收缆", -rate)
    } else {
        ("锁止", 0.)
    }
}

fn eva_glass(d: &Deck, w: f32, h: f32, log: &Journal, f: &Flight, length: f32) {
    let mid = w * 0.5;
    let inset = (w * 0.019).clamp(14., 32.);
    let Some(reel) = f.boarding.eva_reel() else {
        return;
    };
    let ratio = reel.paid_out / boarding::TETHER_LENGTH;
    let returning = f.boarding.eva_returning();
    // Aim at the next bend rather than drawing a return path through the hull.
    let socket = f.boarding.eva_socket().unwrap_or_default();
    let (leg, target) = (0..boarding::CABLE_SEGMENTS)
        .rev()
        .find_map(|i| f.boarding.eva_segment(i, socket).map(|(a, _)| (i, a)))
        .unwrap_or((0, boarding::TETHER_ANCHOR));
    let cable = socket - target;
    let forward = drift::sight(log, f);
    let drift = f.boarding.eva_drift(forward);
    let swing = drift.as_ref().map_or(Vec3::ZERO, |state| state.swing);
    let payout = coast_payout(cable, f.boarding.velocity, swing);
    // An exposed wire can bypass a guide that the larger suit must use.
    let bend = f.boarding.eva_recovery_bend();
    let target = bend.unwrap_or(target);
    let overload = !returning && reel.peak >= boarding::ReelStatus::WARNING;
    let warning = if drift.as_ref().is_some_and(|state| state.collision) {
        Some("正靠近船体   ·   X 制动")
    } else if overload {
        if reel.impulse > 0. && payout > 0.005 {
            Some("安全索高张力   ·   X 制动")
        } else {
            Some("安全索瞬时过载")
        }
    } else {
        tether_alert(length, payout, returning)
    };
    let color = if warning.is_some() { AMBER } else { SKY };
    let speed = f.boarding.velocity.length();
    let impact = drift.as_ref().is_some_and(|state| state.impact > 0.);
    let critical = drift.as_ref().is_some_and(|state| state.collision);
    let left = if impact || critical { AMBER } else { SKY };
    d.glass([inset, inset, 229., 119.], left);
    d.text(inset + 14., inset + 20., LEFT, 16., TEXT, "太空行走");
    d.mono(
        inset + 215.,
        inset + 20.,
        RIGHT,
        14.,
        SKY,
        format!("{}  /  EVA", BODIES[log.ship.body].code),
    );
    d.rule(inset + 14., inset + 37., 201.);
    d.text(inset + 14., inset + 55., LEFT, 14., SOFT, "相对速度");
    d.mono(
        inset + 215.,
        inset + 55.,
        RIGHT,
        17.,
        TEXT,
        format!("{speed:.2} m/s"),
    );
    if let Some(state) = drift {
        let label = if state.moving {
            "漂移净空"
        } else {
            "视向净空"
        };
        let range = match state.distance {
            Some(d) if d >= state.range => format!("≥ {:.0} m", state.range),
            Some(d) => format!("{d:.2} m"),
            None => "—".to_owned(),
        };
        d.text(inset + 14., inset + 78., LEFT, 14., SOFT, label);
        d.mono(
            inset + 215.,
            inset + 78.,
            RIGHT,
            14.,
            if state.collision { AMBER } else { TEXT },
            range,
        );
        if impact {
            d.text(inset + 14., inset + 101., LEFT, 14., left, "接触冲击");
            d.mono(
                inset + 215.,
                inset + 101.,
                RIGHT,
                14.,
                left,
                format!("Δv {:.2} m/s", state.impact),
            );
        } else if !returning
            && let Some(margin) = drift::reserve(state.distance, state.range, state.stop, speed)
        {
            let urgent = critical || margin < 0.;
            d.text(
                inset + 14.,
                inset + 101.,
                LEFT,
                14.,
                SOFT,
                if margin < 0. {
                    "制动距离不足"
                } else {
                    "制动余量"
                },
            );
            d.mono(
                inset + 215.,
                inset + 101.,
                RIGHT,
                14.,
                if urgent { AMBER } else { TEXT },
                format!("{:.2} m", margin.abs()),
            );
        } else {
            d.text(inset + 14., inset + 101., LEFT, 14., SOFT, "控制模式");
            d.text(inset + 215., inset + 101., RIGHT, 14., left, state.mode);
        }
    } else {
        d.text(inset + 14., inset + 89., LEFT, 14., SOFT, "气闸通行中");
    }
    let x = w - inset - 229.;
    d.glass([x, inset, 229., 119.], color);
    d.text(
        x + 14.,
        inset + 19.,
        LEFT,
        14.,
        color,
        if reel.waiting {
            "等待放缆"
        } else if returning {
            "回收安全索"
        } else if overload {
            "载荷峰值"
        } else {
            "安全索"
        },
    );
    d.mono(
        x + 215.,
        inset + 19.,
        RIGHT,
        14.,
        color,
        format!("{:.0} N", if overload { reel.peak } else { reel.tension }),
    );
    d.mono(
        x + 14.,
        inset + 42.,
        LEFT,
        17.,
        TEXT,
        format!("{:.2} / {:.0} m", reel.paid_out, boarding::TETHER_LENGTH),
    );
    d.gauge(x + 14., inset + 58., 201., ratio, color);
    let (status, rate) = reel_label(reel.rate);
    d.text(x + 14., inset + 79., LEFT, 14., SOFT, status);
    d.mono(
        x + 215.,
        inset + 79.,
        RIGHT,
        14.,
        TEXT,
        format!("{rate:.2} m/s"),
    );
    if length > reel.paid_out + 0.005 {
        d.text(x + 14., inset + 101., LEFT, 14., SOFT, "缓冲伸长");
        d.mono(
            x + 215.,
            inset + 101.,
            RIGHT,
            14.,
            color,
            format!("{:.2} m", length - reel.paid_out),
        );
    } else if reel.slack > boarding::ReelStatus::SLACK + 0.01 {
        d.text(x + 14., inset + 101., LEFT, 14., SOFT, "松弛量");
        d.mono(
            x + 215.,
            inset + 101.,
            RIGHT,
            14.,
            SKY,
            format!("{:.2} m", reel.slack),
        );
    } else {
        d.text(x + 14., inset + 101., LEFT, 14., SOFT, "可用行程");
        d.mono(
            x + 215.,
            inset + 101.,
            RIGHT,
            14.,
            color,
            format!("{:.2} m", (boarding::TETHER_LENGTH - length).max(0.)),
        );
    }

    let (camera, fov) = boarding::camera(log, f, Transform::IDENTITY, 50.);
    let hull = Quat::from_euler(EulerRot::YXZ, log.ship.yaw, log.ship.pitch, f.bank);
    let to_ship = camera.rotation.inverse() * (hull * target - camera.translation);
    let view = d.area([0., 0., w, h]);
    let (at, edge) = eva_marker(view, fov, to_ship, d.s, inset);
    if !returning {
        drift::vector(
            d,
            view,
            fov,
            camera.rotation.inverse() * (hull * f.boarding.velocity),
            at,
            inset,
            critical,
        );
    }
    let s = d.s;
    if edge {
        let v = (at - view.center()).normalized();
        d.p.add(egui::Shape::convex_polygon(
            vec![
                at + v * 18. * s,
                at + v.rot90() * 6. * s,
                at - v.rot90() * 6. * s,
            ],
            color,
            Stroke::new(s, DARK),
        ));
    } else {
        d.p.circle_stroke(at, 9. * s, Stroke::new(3. * s, pane(194)));
        d.p.circle_stroke(at, 9. * s, Stroke::new(1.5 * s, color));
    }
    let label = at + vec2(0., if at.y > view.center().y { -26. } else { 26. }) * s;
    d.p.rect_filled(
        Box2::from_center_size(label, vec2(108., 24.) * s),
        3,
        pane(220),
    );
    d.p.text(
        label,
        CENTER,
        format!(
            "{}  {:.1} m",
            if bend.is_some() || leg > 0 {
                "绕行"
            } else {
                "气闸"
            },
            if bend.is_some() {
                f.boarding
                    .eva_position()
                    .map_or(socket, |feet| feet + Vec3::Y)
                    .distance(target)
            } else {
                socket.distance(target)
            }
        ),
        FontId::proportional(14. * s),
        color,
    );

    let bottom = h - inset;
    d.glass([mid - 216., bottom - 68., 432., 68.], color);
    let (hint, action) = boarding::hints(log, f);
    d.text(
        mid,
        bottom - 47.,
        CENTER,
        15.,
        TEXT,
        warning.unwrap_or(hint),
    );
    d.text(
        mid,
        bottom - 21.,
        CENTER,
        15.,
        color,
        if warning.is_some() {
            "沿标记返回   ·   长按 E 自动回舱"
        } else {
            action
        },
    );
    let progress = f.boarding.progress();
    if progress > 0. {
        d.gauge(mid - 188., bottom - 7., 376., progress, color);
    }
    if !f.notice.is_empty() {
        let text = d.p.layout(
            f.notice.clone(),
            FontId::proportional(14. * s),
            TEXT,
            (w - inset * 2. - 510.).min(420.) * s,
        );
        let frame =
            Box2::from_center_size(d.pos(mid, inset + 36.), text.size() + vec2(24., 12.) * s);
        d.p.rect_filled(frame, 3, pane(220));
        d.p.galley(frame.center() - text.size() * 0.5, text, TEXT);
    }
}

// The fitted ground normal is expressed in the ship frame. Positive readings
// mean the starboard (+X) or bow (-Z) side of the footprint is higher.
fn landing_angles(tilt: Quat) -> Vec2 {
    let normal = tilt * Vec3::Y;
    Vec2::new(
        (-normal.x).atan2(normal.y).to_degrees(),
        normal.z.atan2(normal.y).to_degrees(),
    )
}

fn landing_strip(width: f32, top: f32) -> [f32; 4] {
    // Half the difference in width between the lower instrument banks.
    [width * 0.5 + (278. - 240.) * 0.5 - 117., top, 234., 75.]
}

const SHOE_NAMES: [&str; 6] = ["左前", "右前", "左中", "右中", "左后", "右后"];

fn remaining_stroke(limit: Option<(usize, f32)>) -> (&'static str, String, Ink) {
    let Some((leg, margin)) = limit else {
        return ("支脚", "未就位".to_owned(), AMBER);
    };
    let name = if margin >= terrain::MAX_STROKE - 0.005 {
        "全架"
    } else {
        SHOE_NAMES[leg]
    };
    let (state, ink) = if margin < 0. {
        ("越界".to_owned(), AMBER)
    } else if margin < 0.01 {
        ("<1 cm".to_owned(), AMBER)
    } else {
        // Round down. Never promise a centimetre that a shoe doesn't have.
        (
            format!("余 {} cm", (margin * 100.).floor() as i32),
            if margin <= terrain::MAX_STROKE * 0.15 {
                AMBER
            } else {
                TEXT
            },
        )
    };
    (name, state, ink)
}

fn landing_glass(d: &Deck, area: [f32; 4], ship: Position) {
    let [x, y, ..] = area;
    let slopes = landing_angles(terrain::stance(ship));
    d.glass(area, SKY);
    // Bow up, port left. The shoe mesh moves *up* on a positive surface
    // residual, so negate it for a positive extension on the display.
    let center = x + 57.;
    d.fill([center - 0.5, y + 16., 1., 50.], RULE);
    d.p.add(egui::Shape::convex_polygon(
        vec![
            d.pos(center, y + 7.),
            d.pos(center + 4., y + 15.),
            d.pos(center - 4., y + 15.),
        ],
        SKY,
        Stroke::NONE,
    ));
    let loads = terrain::support_loads(ship);
    let limiting = terrain::support_limit(ship);
    for (i, offset) in terrain::footing(ship).into_iter().enumerate() {
        let limit = terrain::MAX_STROKE;
        let extension = -offset.clamp(-limit, limit);
        let column = center + if i % 2 == 0 { -25. } else { 25. };
        let row = y + 14. + (i / 2) as f32 * 21.;
        let ink = if offset.abs() >= limit * 0.85 {
            AMBER
        } else {
            TEXT
        };
        // Outboard columns indicate predicted static weight share.
        let load = loads[i];
        let bar = column + if i % 2 == 0 { -23. } else { 20. };
        let h = (load * 48.).clamp(0., 16.);
        d.fill([bar, row - 8., 3., 16.], RULE);
        d.fill(
            [bar, row + 8. - h, 3., h],
            if !(0.08..=0.25).contains(&load) {
                AMBER
            } else {
                SKY
            },
        );
        // Bracket the shoe named on the status glass when stroke is low.
        if limiting.is_some_and(|(leg, margin)| leg == i && margin <= 0.15 * limit) {
            for side in [-1., 1.] {
                let edge = column + side * 18.;
                d.fill([edge - 0.75, row - 7., 1.5, 13.], AMBER);
            }
        }
        let cm = (extension * 100.).round() as i32;
        d.mono(column, row, CENTER, 13., ink, format!("{cm:+}"));
        d.fill([column - 18., row + 8., 36., 2.], RULE);
        d.fill(
            [column + extension / limit * 17. - 1.5, row + 7., 3., 4.],
            ink,
        );
    }
    d.fill([x + 112., y + 10., 1., 55.], RULE);
    d.text(x + 122., y + 15., LEFT, 12., SKY, "支脚 cm   +伸 / −缩");
    for (row, axis, angle, high) in [
        (
            37.,
            "横坡",
            slopes.x,
            if slopes.x > 0. { "右高" } else { "左高" },
        ),
        (
            58.,
            "纵坡",
            slopes.y,
            if slopes.y > 0. { "前高" } else { "后高" },
        ),
    ] {
        let side = if angle.abs() < 0.05 { "" } else { high };
        d.text(x + 122., y + row, LEFT, 13., SOFT, axis);
        d.text(
            x + 224.,
            y + row,
            RIGHT,
            13.,
            if angle.abs() >= 15. { AMBER } else { TEXT },
            format!("{side}  {:.1}°", angle.abs()),
        );
    }
}

fn instruments(ctx: &egui::Context, view: Box2, passport: &Passport, flight: &Flight) {
    let log = &passport.log;
    let eye = log.eye();
    let body = &BODIES[eye.body];
    let (lat, lon) = lat_lon(eye.up);
    let walk = log.mode == Mode::Walk;
    let flight_mode = log.mode == Mode::Flight;
    let scale = (view.width() / 820.)
        .min(view.height() / 475.)
        .min((view.width() / 1440.).clamp(1., 1.34));
    let width = view.width() / scale;
    let height = view.height() / scale;
    let d = Deck {
        p: ctx.layer_painter(egui::LayerId::new(
            egui::Order::Middle,
            egui::Id::new("sol_hud"),
        )),
        origin: view.min,
        s: scale,
    };
    if let Some(length) = flight.boarding.eva_distance() {
        eva_glass(&d, width, height, log, flight, length);
        return;
    }
    if boarding::inside(log) {
        interior(&d, width, height, log, flight);
        return;
    }
    let inset = (width * 0.019).clamp(14., 32.);
    let x = inset;
    let y = inset;
    let status = match log.mode {
        Mode::Walk => "地表   SURFACE",
        Mode::Landed => "着陆   PARK",
        Mode::Flight => "飞行   FLIGHT",
    };
    d.glass([x, y, 235., 73.], PLANETS[eye.body]);
    sphere(&d.p, d.pos(x + 30., y + 21.), 11. * d.s, eye.body);
    d.text(x + 55., y + 21., LEFT, 19., TEXT, body.name);
    d.mono(
        x + 221.,
        y + 21.,
        RIGHT,
        14.,
        PLANETS[eye.body],
        format!("SOL  /  {}", body.code),
    );
    d.rule(x + 14., y + 38., 207.);
    // A millidegree spans 111 m on Earth, larger than the entire ship.
    let precise = log.ground()
        || matches!(flight.course, Some(Course::Descent { .. }))
        || flight.survey.is_some();
    d.mono(
        x + 14.,
        y + 55.,
        LEFT,
        if precise { 12. } else { 13.5 },
        SOFT,
        coordinate_pair(lat, lon, if precise { 5 } else { 3 }),
    );
    let rx = width - inset;
    d.glass([rx - 219., y, 219., 73.], SKY);
    d.text(rx - 205., y + 20., LEFT, 15., SKY, status);
    d.text(rx - 14., y + 20., RIGHT, 14., TEXT, "M   星图");
    d.rule(rx - 205., y + 38., 191.);
    if let Some(gate) = &flight.gate {
        d.text(rx - 205., y + 55., LEFT, 14., AMBER, "虫洞  /  GATE");
        d.mono(
            rx - 14.,
            y + 55.,
            RIGHT,
            15.,
            TEXT,
            distance(gate.distance()),
        );
    } else if let Some((phase, detail)) = flight.landing_status() {
        d.text(rx - 205., y + 55., LEFT, 14., SOFT, phase);
        d.text(rx - 14., y + 55., RIGHT, 14., AMBER, detail);
    } else if log.mode == Mode::Landed || matches!(flight.course, Some(Course::Descent { .. })) {
        let site = match flight.course {
            Some(Course::Descent { from }) => from,
            _ => log.ship,
        };
        let slope = (terrain::stance(site) * Vec3::Y)
            .angle_between(Vec3::Y)
            .to_degrees();
        let (name, margin, color) = remaining_stroke(terrain::support_limit(site));
        d.text(rx - 205., y + 55., LEFT, 14., SOFT, "坡度");
        d.mono(
            rx - 132.,
            y + 55.,
            RIGHT,
            14.,
            if slope >= 15. { AMBER } else { TEXT },
            format!("{slope:.1}°"),
        );
        d.text(rx - 116., y + 55., LEFT, 14., SOFT, name);
        d.text(rx - 14., y + 55., RIGHT, 13., color, margin);
    } else {
        d.text(rx - 205., y + 55., LEFT, 14., SOFT, "目标");
        let target = &BODIES[flight.target];
        d.text(
            rx - 14.,
            y + 55.,
            RIGHT,
            14.,
            TEXT,
            format!("{}   {}", target.name, target.code),
        );
    }

    let eye = if walk { flight.boarding.view(eye) } else { eye };
    let ship_delta = eye.offset(boarding::target(log));
    let bearing = walk.then(|| {
        let angle =
            ship_delta.x.atan2(-ship_delta.z).to_degrees() + f64::from(eye.yaw).to_degrees();
        ((angle + 180.).rem_euclid(360.) - 180.) as f32
    });
    compass(&d, width / 2., y, eye.heading() as f32, bearing);
    let bottom = height - inset;
    let underway = !flight.operation.is_empty();
    let lateral = if walk {
        flight.boarding.velocity.length()
    } else {
        flight.velocity.length()
    };
    let touchdown = avionics::touchdown_seconds(flight, log);
    let descent = touchdown.is_some();
    let agl = eye.altitude - terrain::height(eye.body, eye.up);
    let gap = (agl - f64::from(ships::GROUND_CLEARANCE)).max(0.);
    let speed = if flight.diversion.is_some() {
        format!("{:.1} m/s", flight.auto_rates.x)
    } else if descent {
        let sink = (-flight.auto_rates.y).max(0.);
        if sink >= 1000. {
            format!("{:.2} km/s", sink / 1000.)
        } else {
            format!("{sink:.1} m/s")
        }
    } else if underway {
        format!("{:.0} %", flight.progress * 100.)
    } else if lateral >= 1000. {
        format!("{:.2} km/s", lateral / 1000.)
    } else {
        format!("{lateral:.1} m/s")
    };
    let airborne = walk && flight.boarding.jump_height > 0.;
    let (title, value) = if airborne {
        (
            "跳跃   AGL",
            distance(f64::from(flight.boarding.jump_height)),
        )
    } else if walk {
        ("舷梯   LIFT", distance(ship_delta.length()))
    } else if touchdown.is_some() {
        ("距接地   PAD", distance(gap))
    } else if eye.body < 5 {
        ("离地   AGL", distance(agl.max(0.)))
    } else {
        ("高度   ALT", distance(eye.altitude))
    };
    let metric = bottom - 75.;
    d.glass([x, metric, 278., 75.], SKY);
    d.fill([x + 135., metric + 13., 1., 39.], RULE);
    d.text(
        x + 14.,
        metric + 19.,
        LEFT,
        12.5,
        SOFT,
        if flight.diversion.is_some() {
            "横移   SPD"
        } else if descent {
            "下降率   V/S"
        } else if underway {
            "航段   AUTO"
        } else {
            "速度   SPD"
        },
    );
    d.text(
        x + 146.,
        metric + 19.,
        LEFT,
        12.5,
        if walk { AMBER } else { SOFT },
        title,
    );
    d.mono(x + 14., metric + 45., LEFT, 17., TEXT, speed);
    d.mono(x + 146., metric + 45., LEFT, 17., TEXT, value);
    let rate = if underway {
        flight.progress
    } else if flight.liftoff > 0. {
        (flight.liftoff / 0.65).min(1.)
    } else if flight.boarding.progress() > 0. {
        flight.boarding.progress()
    } else {
        (lateral / (if walk { 3. } else { 40. })).atan() * 4. / TAU
    };
    d.gauge(x + 14., metric + 62., 250., rate, SKY);

    let (first, second) = if underway {
        (
            if flight.diversion.is_some() {
                flight.operation
            } else if descent {
                let atmosphere = matches!(eye.body, 1 | 2 | 4);
                if gap <= 5. {
                    "缓降接地"
                } else if scene::gear_extension(agl) > 0. {
                    "起落架展开中"
                } else if gap <= 180. {
                    "垂直进近"
                } else if gap < 1800. {
                    "末段减速"
                } else if atmosphere && eye.altitude < 11500. {
                    "低空进近"
                } else if atmosphere && eye.altitude < 45000. {
                    "大气制动"
                } else if atmosphere && eye.altitude < 120000. {
                    "进入大气层"
                } else {
                    "轨道下降"
                }
            } else {
                flight.operation
            },
            if descent {
                "X   中止降落"
            } else {
                "长按 E   离座活动"
            },
        )
    } else if airborne {
        ("空中", "落地后可再次跳跃")
    } else if flight.gate.is_some() {
        (
            if passport.home.is_some() {
                "W   穿越至像素世界"
            } else {
                "W   穿越至主菜单"
            },
            "I   关闭虫洞",
        )
    } else {
        match log.mode {
            Mode::Landed | Mode::Walk => boarding::hints(log, flight),
            Mode::Flight => (
                "按住 R   轨道观测",
                if eye.body >= 5 {
                    "无固体表面   仅限飞行"
                } else if terrain::is_water(eye) {
                    "水面   移向陆地后降落"
                } else {
                    "L   垂直降落"
                },
            ),
        }
    };
    d.glass(
        [rx - 240., metric, 240., 75.],
        if descent { AMBER } else { SKY },
    );
    if let Some(seconds) = touchdown {
        d.mono(
            rx - 226.,
            metric + 22.,
            LEFT,
            14.,
            AMBER,
            format!("T-{seconds} s"),
        );
    }
    for (dy, size, color, text) in [(22., 15., TEXT, first), (51., 14.5, SKY, second)] {
        let font = FontId::proportional(size * d.s);
        let w = d.p.layout_no_wrap(text.to_owned(), font, color).size().x;
        let fit = (212. * d.s / w.max(1.)).min(1.);
        d.text(rx - 14., metric + dy, RIGHT, size * fit, color, text);
    }
    if log.mode == Mode::Landed
        || (descent && flight.diversion.is_none() && scene::gear_extension(agl) > 0.)
    {
        landing_glass(&d, landing_strip(width, metric), log.ship);
    } else if let Some(a) = thermal::display(log, flight) {
        thermal::glass(&d, landing_strip(width, metric), a);
    } else if width >= 1030. {
        let hints = if walk {
            "WASD 移动   Shift 快跑   F 视角   H 仪表"
        } else if flight_mode && !underway {
            "O 联机   E 离座   J 跃迁   I 虫洞   F 视角"
        } else {
            "O 联机   F 视角   H 隐藏仪表   Esc 菜单"
        };
        d.fill([width * 0.5 - 156., bottom - 29., 312., 29.], pane(176));
        d.text(width * 0.5, bottom - 15., CENTER, 13.5, SOFT, hints);
    }
    let (notice, progress) = if underway {
        ("", None)
    } else if flight.scan > 0. && flight.scan < 1. {
        (
            if walk {
                "正在采集样本"
            } else {
                "正在进行轨道观测"
            },
            Some(flight.scan),
        )
    } else {
        (flight.notice.as_str(), None)
    };
    if !notice.is_empty() {
        let msg = d.p.layout(
            notice.to_owned(),
            FontId::proportional(15. * scale),
            TEXT,
            410. * scale,
        );
        let center = d.pos(width * 0.5, y + 103.);
        let frame = Box2::from_center_size(center, msg.size() + vec2(36., 18.) * scale);
        d.p.rect_filled(frame, 3, pane(211));
        d.p.galley(center - msg.size() * 0.5, msg, TEXT);
        if let Some(t) = progress {
            d.p.rect_filled(
                Box2::from_min_size(
                    frame.left_bottom(),
                    vec2(frame.width() * t.clamp(0., 1.), 2. * scale),
                ),
                1,
                SKY,
            );
        }
    }
}

// The eye can lead the ship in a turn and the boost lens widens. Project
// both markers through that lens so the boresight stays on the jump reticle.
fn pilot_markers(view: Box2, log: &Journal, f: &Flight) -> (Pos2, Option<(Pos2, bool)>) {
    let (camera, fov) = scene::camera_pose(log.ship, log.mode, f, f.apron);
    let focal = view.height() * 0.5 / (fov.to_radians() * 0.5).tan();
    let local = camera.rotation.inverse();
    let project = |v: Vec3| view.center() + vec2(v.x, -v.y) * (focal / -v.z);
    let bow = project(local * scene::hull_rotation(log.ship, log.mode, f) * Vec3::NEG_Z);
    let velocity = if f.velocity.length_squared() > 4. && f.course.is_none() {
        let v = local * f.velocity.normalize();
        (v.z.abs() > 0.05).then(|| (project(v), v.z > 0.))
    } else {
        None
    };
    (bow, velocity)
}

// Seated pilots read the actual LCDs. Keep just the optical reference and
// contextual cues on the glass. The chart, chase and EVA layouts are separate.
fn pilot(ctx: &egui::Context, view: Box2, log: &Journal, f: &Flight) {
    let p = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Middle,
        egui::Id::new("pilot_glass"),
    ));
    let scale = (view.height() / 800.)
        .clamp(0.76, 1.48)
        .min(view.width() / 520.);
    let c = view.center();
    let line = |y: f32, text: &str, color: Ink, progress: f32| {
        let title = p.layout(
            text.into(),
            FontId::proportional(15. * scale),
            color,
            view.width() - 44. * scale,
        );
        let frame = Box2::from_center_size(
            Pos2::new(c.x, view.top() + y * scale),
            title.size() + vec2(28., 14.) * scale,
        );
        p.rect_filled(frame, 3, pane(218));
        p.galley(frame.center() - title.size() * 0.5, title, color);
        if progress > 0. {
            p.rect_filled(
                Box2::from_min_size(
                    frame.left_bottom() - vec2(0., 2. * scale),
                    vec2(progress.min(1.) * frame.width(), 2. * scale),
                ),
                1,
                color,
            );
        }
    };

    if f.helm.active() {
        let size = Vec2::new(view.width(), view.height());
        let blocked = f
            .helm
            .hover
            .and_then(|id| avionics::control(id).unavailable(f, log));
        let primary = match f.helm.hover {
            Some(_) if let Some(reason) = blocked => reason.to_owned(),
            Some(id) => {
                let cue = match id {
                    30 => "点击切换倍率   ·   滚轮缩放",
                    6..=11 => "上下拖动或滚轮调节   ·   左键加 / 右键减",
                    4 | 22 => "保持按下直到完成",
                    2 | 19..=21 => "松开取消",
                    _ => "单击操作",
                };
                let label = avionics::control(id).label(f, log);
                format!("{label}     /     {cue}")
            }
            _ => "左键操作屏幕与开关     ·     上下拖动旋钮     ·     Esc 返回驾驶".into(),
        };
        let scanning = matches!(f.helm.pressed, Some(4 | 22));
        let progress = if blocked.is_some() {
            0.
        } else if scanning {
            f.scan
        } else {
            f.helm.hold
        };
        line(
            36.,
            &primary,
            if f.helm.hover.is_some() { AMBER } else { SKY },
            progress,
        );
        // An interactive overlay only while looking down. The labels track
        // their own switch centres under projection, including tall screens.
        let labels = [
            "油门", "亮度", "视野", "目标", "地标", "限速", "减速", "加速", "制动", "精调", "指引",
            "舱灯", "星图", "跃迁", "起降", "虫洞", "观测", "保存",
        ];
        let unit = scale.min(view.width() / 1160.).min(view.height() / 530.);
        for (i, title) in labels.into_iter().enumerate() {
            let id = 6 + i;
            let Some(uv) = f.helm.project(id, size) else {
                continue;
            };
            let pos = view.min
                + vec2(uv.x * size.x, uv.y * size.y)
                + vec2(0., if id < 12 { -0.053 } else { 0.065 }) * size.y;
            let hover = f.helm.hover == Some(id);
            let color = if hover {
                AMBER
            } else if f.avionics.active(id) {
                SKY
            } else {
                TEXT
            };
            let label = Box2::from_center_size(pos, vec2(34., 21.) * unit);
            p.rect_filled(label, 2, pane(205));
            p.text(pos, CENTER, title, FontId::proportional(13.5 * unit), color);
        }
        if let Some(id) = f.helm.hover {
            ctx.set_cursor_icon(if blocked.is_some() {
                egui::CursorIcon::NotAllowed
            } else if (6..12).contains(&id) {
                egui::CursorIcon::ResizeVertical
            } else {
                egui::CursorIcon::PointingHand
            });
            let pointer = view.min + vec2(f.helm.cursor.x * size.x, f.helm.cursor.y * size.y);
            if progress > 0. {
                let r = 15. * scale;
                p.circle_stroke(pointer, r, Stroke::new(4. * scale, pane(205)));
                let arc = (0..=36)
                    .map(|i| {
                        let t = i as f32 / 36. * progress.min(1.);
                        pointer + egui::Vec2::angled((t - 0.25) * TAU) * r
                    })
                    .collect();
                p.add(egui::Shape::line(arc, Stroke::new(2.5 * scale, AMBER)));
            } else {
                p.circle_stroke(pointer, 9. * scale, Stroke::new(1.4, AMBER));
            }
        }
    } else if f.avionics.guide && log.mode == Mode::Flight && f.head.length_squared() < 0.0001 {
        let (bow, velocity) = pilot_markers(view, log, f);
        // Retain a dark keyline against bright terrain and cloud decks.
        let outline = Stroke::new(3.6 * scale, pane(190));
        for stroke in [outline, Stroke::new(1.4 * scale, TEXT)] {
            p.circle_stroke(bow, 3.5 * scale, stroke);
            for s in [-1., 1.] {
                p.line_segment(
                    [
                        bow + vec2(s * 9., 0.) * scale,
                        bow + vec2(s * 20., 0.) * scale,
                    ],
                    stroke,
                );
            }
        }
        if let Some((pos, reverse)) = velocity
            && view.shrink(24. * scale).contains(pos)
            && pos.distance(bow) > 9. * scale
        {
            let pen = Stroke::new(1.4 * scale, if reverse { AMBER } else { SKY });
            p.circle_stroke(pos, 5. * scale, outline);
            p.circle_stroke(pos, 5. * scale, pen);
            if reverse {
                let r = 3.6 * scale;
                p.line_segment([pos + vec2(-r, -r), pos + vec2(r, r)], pen);
                p.line_segment([pos + vec2(r, -r), pos + vec2(-r, r)], pen);
            } else {
                for side in [vec2(-1., 0.), vec2(1., 0.), vec2(0., -1.)] {
                    p.line_segment([pos + side * scale * 5., pos + side * scale * 12.], pen);
                }
            }
        }
    }
    if !f.helm.active()
        && f.diversion.is_none()
        && (log.mode == Mode::Landed
            || (matches!(f.course, Some(Course::Descent { .. }))
                && scene::gear_extension(
                    log.ship.altitude - terrain::height(log.ship.body, log.ship.up),
                ) > 0.))
    {
        // Above the cockpit screens, clear of the touch labels and radio.
        let s = scale.min(view.width() / 820.).min(view.height() / 475.);
        let d = Deck {
            p: p.clone(),
            origin: view.min,
            s,
        };
        landing_glass(
            &d,
            [view.width() * 0.5 / s - 117., 64., 234., 75.],
            log.ship,
        );
    } else if !f.helm.active()
        && let Some(reading) = thermal::display(log, f)
    {
        let s = scale.min(view.width() / 820.).min(view.height() / 475.);
        let deck = Deck {
            p: p.clone(),
            origin: view.min,
            s,
        };
        let top = (62. * scale / s).max(64.);
        if (top + 75.) * s < view.height() * 0.4 {
            thermal::glass(
                &deck,
                [view.width() * 0.5 / s - 117., top, 234., 75.],
                reading,
            );
        }
    }
    let y = if f.helm.active() { 78. } else { 32. };
    if f.boarding.progress() > 0. {
        line(y, "长按 E 离座", SKY, f.boarding.progress());
    } else if !f.notice.is_empty() {
        line(y, &f.notice, TEXT, 0.);
    } else if let Some(gate) = &f.gate {
        line(
            y,
            &format!("返航虫洞    {}    ·    W 驶入", distance(gate.distance())),
            AMBER,
            0.,
        );
    } else if !f.helm.active()
        && let Some(seconds) = avionics::touchdown_seconds(f, log)
    {
        line(
            y,
            &format!("自动降落   ·   距接地 {seconds} 秒   ·   X 中止"),
            SKY,
            f.progress,
        );
    } else if f.course.is_some() && !f.helm.active() {
        let message = if matches!(f.course, Some(Course::Descent { .. })) {
            "自动降落   ·   X 中止降落   ·   长按 E 离座"
        } else {
            "自动驾驶   ·   长按 E 离座"
        };
        line(y, message, SKY, f.progress);
    } else if f.liftoff > 0. {
        line(
            y,
            if f.crew.seal != 0 && !f.crew.ready {
                "保持空格   ·   等待舱门确认"
            } else {
                "保持按住空格起飞"
            },
            AMBER,
            (f.liftoff / 0.65).min(1.),
        );
    } else if !f.helm.active() && f.scan > 0. && f.scan < 1. {
        line(y, "轨道观测", SKY, f.scan);
    } else if f.course.is_none()
        && log.mode == Mode::Flight
        && log.ship.body < 5
        && f.velocity.y < -3.
    {
        let p = log.ship;
        let margin = p.altitude - terrain::height(p.body, p.up) - ships::GROUND_CLEARANCE as f64;
        if margin < (-f.velocity.y as f64 * 4.).max(35.) {
            line(y, "接近地面    ·    X 制动", AMBER, 0.);
        }
    }
}

fn compass(d: &Deck, x: f32, y: f32, heading: f32, ship: Option<f32>) {
    d.glass([x - 125., y, 250., 47.], SKY);
    let zone = d.area([x - 121., y, 242., 47.]);
    let p = d.p.with_clip_rect(zone);
    let center = (heading / 5.).floor() as i32;
    for i in center - 9..=center + 9 {
        let angle = i * 5;
        let px = x + (angle as f32 - heading) * 3.;
        let major = angle.rem_euclid(15) == 0;
        p.line_segment(
            [
                d.pos(px, y + 5.),
                d.pos(px, y + if major { 14. } else { 9. }),
            ],
            Stroke::new(1., SOFT),
        );
        let dir = match angle.rem_euclid(360) {
            0 => "N",
            90 => "E",
            180 => "S",
            270 => "W",
            _ => "",
        };
        if !dir.is_empty() && (px - x).abs() > 29. {
            p.text(
                d.pos(px, y + 26.),
                CENTER,
                dir,
                FontId::monospace(13. * d.s),
                SOFT,
            );
        }
    }
    d.fill([x - 1., y, 2., 15.], SKY);
    d.mono(
        x,
        y + 29.,
        CENTER,
        16.,
        TEXT,
        format!("{:03}°", heading.round() as u32 % 360),
    );
    if let Some(angle) = ship {
        let offset = angle.clamp(-37., 37.) * 3.;
        let px = x + offset;
        let py = y + 43.;
        let arrow = if angle.abs() > 37. {
            let sign = angle.signum();
            vec![
                d.pos(px + sign * 6., py - 3.),
                d.pos(px - sign * 3., py - 7.),
                d.pos(px - sign * 3., py + 1.),
            ]
        } else {
            vec![d.pos(px, py - 6.), d.pos(px - 5., py), d.pos(px + 5., py)]
        };
        d.p.add(egui::Shape::convex_polygon(arrow, AMBER, Stroke::NONE));
    }
}

fn sphere(p: &Painter, c: Pos2, r: f32, id: usize) {
    let tint = PLANETS[id];
    if id == 6 {
        let axis = vec2(1.73, -0.46) * r;
        p.line_segment(
            [c - axis, c + axis],
            Stroke::new(0.27 * r, tint.gamma_multiply(0.54)),
        );
    }
    let mut mesh = egui::epaint::Mesh::default();
    mesh.colored_vertex(c + vec2(-0.34, -0.28) * r, tint);
    for i in 0..36 {
        let v = egui::Vec2::angled(i as f32 * TAU / 36.);
        let light = (0.91 - v.dot(vec2(0.62, 0.5))).clamp(0.15, 1.);
        mesh.colored_vertex(
            c + v * r,
            Ink::from_rgb(
                (tint.r() as f32 * light) as u8,
                (tint.g() as f32 * light) as u8,
                (tint.b() as f32 * light) as u8,
            ),
        );
        mesh.add_triangle(0, i + 1, (i + 1) % 36 + 1);
    }
    p.add(mesh);
    if id == 5 || id == 6 {
        for y in [-0.5f32, -0.23, 0.18, 0.39] {
            let w = (1. - y * y).sqrt() * 0.95;
            p.line_segment(
                [c + vec2(-w, y) * r, c + vec2(w, y) * r],
                Stroke::new(0.102 * r, Ink::from_black_alpha(53)),
            );
        }
    }
    match id {
        2 => {
            p.add(egui::Shape::convex_polygon(
                [(-0.71, -0.38), (-0.07, -0.76), (0.16, -0.29), (-0.31, 0.28)]
                    .map(|(x, y)| c + vec2(x, y) * r)
                    .to_vec(),
                Ink::from_rgb(123, 200, 161),
                Stroke::NONE,
            ));
            p.circle_filled(
                c + vec2(0.21, 0.36) * r,
                0.23 * r,
                Ink::from_rgb(94, 160, 128),
            );
        }
        5 => {
            p.circle_filled(
                c + vec2(-0.21, 0.27) * r,
                r * 0.13,
                Ink::from_rgb(191, 97, 70),
            );
        }
        6 => {
            let ring = (0..=24)
                .map(|i| {
                    let a = i as f32 * TAU / 48.;
                    c + vec2(1.73 * a.cos(), 0.42 * a.sin() - 0.46 * a.cos()) * r
                })
                .collect();
            p.add(egui::Shape::line(ring, Stroke::new(0.18 * r, tint)));
        }
        _ => {}
    }
}

// Project current heliocentric bearings onto a compressed radial scale.
// A separate index keeps every destination clickable during conjunctions.
fn orbits(ui: &mut Ui, d: &Deck, log: &Journal, selected: &mut usize) {
    let chart = d.area([24., 86., 616., 386.]);
    let p = d.p.with_clip_rect(chart);
    p.rect_filled(chart, 3, Ink::from_rgb(5, 13, 23));
    let sun = d.pos(222., 281.);
    // Ecliptic bearing ticks sit outside Neptune's compressed path.
    for tick in 0..72 {
        let v = egui::Vec2::angled(TAU * tick as f32 / 72.) * d.s;
        let major = tick % 6 == 0;
        p.line_segment(
            [sun + v * 178., sun + v * if major { 186. } else { 181. }],
            Stroke::new(1., if major { SOFT } else { RULE }),
        );
    }
    let bodies = std::array::from_fn::<_, 9, _>(|id| solar_position(id, log.utc));
    let mut dots = [sun; 9];
    for (id, r) in bodies.iter().enumerate() {
        let parent = if id == 3 { 2 } else { id };
        let centre = if id == 3 { dots[parent] } else { sun };
        let v = if id == 3 { *r - bodies[2] } else { *r };
        let radius = if id == 3 {
            16.
        } else {
            (35. + 31. * (v.length() / nav::AU / 0.30).ln()) as f32
        };
        let offset = vec2(v.x as f32, v.z as f32).normalized() * radius * d.s;
        dots[id] = centre + offset;
        p.circle_stroke(
            centre,
            radius * d.s,
            Stroke::new(
                1.,
                if id == *selected {
                    SKY.gamma_multiply(0.53)
                } else {
                    RULE.gamma_multiply(0.62)
                },
            ),
        );
    }
    if log.ship.body != *selected {
        p.extend(egui::Shape::dashed_line(
            &[dots[log.ship.body], dots[*selected]],
            Stroke::new(1.3 * d.s, SKY.gamma_multiply(0.8)),
            5. * d.s,
            4. * d.s,
        ));
    }
    for (radius, strength) in [(29., 0.05), (20., 0.10), (13., 0.18), (9., 0.34), (7., 1.)] {
        p.circle_filled(sun, radius * d.s, AMBER.gamma_multiply(strength));
    }
    p.circle_filled(sun, 5. * d.s, Ink::from_rgb(255, 244, 206));
    let cursor = ui.input(|i| i.pointer.hover_pos());
    let nearest = cursor.and_then(|mouse| {
        (0..9)
            .filter(|&i| dots[i].distance(mouse) < 13. * d.s)
            .min_by(|&i, &j| dots[i].distance(mouse).total_cmp(&dots[j].distance(mouse)))
    });
    if let Some(id) = nearest
        && ui.input(|i| i.pointer.primary_clicked())
    {
        *selected = id;
    }
    if nearest.is_some() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    for id in 0..9 {
        let y = 109. + id as f32 * 42.;
        let rect = d.area([421., y - 18., 210., 36.]);
        let response = ui
            .interact(
                rect,
                ui.make_persistent_id(("sol_body", id)),
                egui::Sense::click(),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if response.clicked() {
            *selected = id;
        }
        let hot = response.hovered() || nearest == Some(id) || *selected == id;
        let color = if hot { SKY } else { SOFT };
        if hot {
            p.rect_filled(rect, 2, SKY.gamma_multiply(0.10));
        }
        let here = id == log.ship.body;
        if here || hot {
            p.circle_stroke(
                dots[id],
                11. * d.s,
                Stroke::new(1.4, if here { AMBER } else { SKY }),
            );
        }
        if *selected == id {
            d.fill([421., y - 18., 2., 36.], SKY);
        }
        if here {
            d.text(539., y, LEFT, 12., AMBER, "当前");
        }
        sphere(&p, dots[id], if id == 3 { 3. * d.s } else { 6. * d.s }, id);
        sphere(&p, d.pos(442., y), 8. * d.s, id);
        d.text(
            463.,
            y,
            LEFT,
            15.,
            if here { AMBER } else { color },
            format!("{}  {}", id + 1, BODIES[id].name),
        );
        d.mono(622., y, RIGHT, 12., color, BODIES[id].code);
    }
    let utc = log.utc as u64;
    d.mono(
        36.,
        103.,
        LEFT,
        13.,
        SKY,
        format!(
            "UTC   {:02}:{:02}:{:02}",
            utc / 3600 % 24,
            utc / 60 % 60,
            utc % 60
        ),
    );
    d.text(
        36.,
        455.,
        LEFT,
        12.,
        SOFT,
        "黄道俯视   /   距离压缩   ·   地月间距放大",
    );
}
fn chart(ui: &mut Ui, d: &Deck, log: &Journal, f: &mut Flight) {
    d.text(26., 40., LEFT, 24., TEXT, "太阳系星图");
    d.mono(169., 41., LEFT, 15., SKY, "SOL   /   ATLAS");
    for (x, label, n, total) in [
        (375., "到访   VISITS", u32::from(log.visits), 9),
        (550., "观测   ORBIT", u32::from(log.orbital), 9),
        (725., "地标   EVA", log.sites, sites::TOTAL),
    ] {
        d.text(x, 40., LEFT, 13., SOFT, label);
        d.mono(
            x + 134.,
            40.,
            RIGHT,
            16.,
            TEXT,
            format!("{} / {total}", n.count_ones()),
        );
    }
    if d.button(ui, [923., 21., 108., 37.], "关闭   Esc", false, true) {
        f.action = Some(Action::Resume);
    }
    d.rule(25., 70., 1006.);
    let initial = f.chart_preview.unwrap_or(f.target);
    let mut selected = initial;
    orbits(ui, d, log, &mut selected);
    if f.course.is_none() && selected != initial {
        f.chart_preview = None;
        f.target = selected;
        f.guidance = true;
    }
    let id = f.chart_preview.unwrap_or(f.target);
    let mut site = f.waypoint.get(id).copied().unwrap_or(0);
    let b = &BODIES[id];
    let bit = 1 << id;
    d.text(670., 110., LEFT, 28., TEXT, b.name);
    d.mono(
        1029.,
        110.,
        RIGHT,
        17.,
        PLANETS[id],
        format!("0{}  /  {}", id + 1, b.code),
    );
    if id < 5
        && f.course.is_none()
        && d.button(
            ui,
            [670., 134., 169., 30.],
            &format!("{}   ›", sites::get(id, site).label),
            false,
            true,
        )
    {
        f.guidance = true;
        f.cycle(ui.input(|i| i.modifiers.shift));
        site = f.site();
    } else if id >= 5 {
        d.text(670., 150., LEFT, 17., SKY, b.site);
    }
    let waypoint = sites::get(id, site);
    d.mono(
        1029.,
        150.,
        RIGHT,
        13.5,
        SOFT,
        coordinates(waypoint.lat, waypoint.lon),
    );
    d.paragraph(670., 173., 356., 15., waypoint.field);
    d.rule(670., 238., 360.);
    let km = jump::solve_to(log, id, site).km;
    for (i, (key, value)) in [
        ("航程   RANGE", format!("{km:.0} km")),
        ("半径   RADIUS", format!("{:.0} km", b.radius / 1000.)),
        ("重力   GRAVITY", format!("{:.2} m/s²", b.gravity)),
        (
            "日距   SOL",
            format!("{:.3} AU", solar_position(id, log.utc).length() / nav::AU),
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let y = 260. + i as f32 * 27.;
        d.text(670., y, LEFT, 14., SOFT, key);
        d.mono(1029., y, RIGHT, 15., TEXT, value);
    }
    d.rule(670., 365., 360.);
    d.text(670., 388., LEFT, 14., SOFT, "探索记录");
    if id < 5 {
        d.text(
            787.,
            388.,
            LEFT,
            13.,
            SKY,
            missions::field_log(log, id, site),
        );
    }
    let c = &log.cabin;
    d.text(
        1029.,
        388.,
        RIGHT,
        13.,
        SKY,
        format!(
            "货舱归档   {} / 14",
            c.observations.count_ones() + c.specimens.count_ones()
        ),
    );
    for (i, (label, record)) in [
        ("到访", log.visits),
        ("轨道观测", log.orbital),
        (
            "地表采样",
            if id < 5 && log.sites & sites::flag(id, site) != 0 {
                bit
            } else {
                0
            },
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let x = 670. + 125. * i as f32;
        let enabled = id < 5 || i != 2;
        let done = record & bit != 0;
        let accent = if done { SKY } else { RULE };
        d.fill([x, 411., 104., 2.], accent);
        d.text(x, 431., LEFT, 14., TEXT, label);
        d.text(
            x,
            454.,
            LEFT,
            12.5,
            if done { SKY } else { SOFT },
            if !enabled {
                "无固体表面"
            } else if done && i == 1 {
                missions::chart_observation(log, id)
            } else if done && i == 2 {
                missions::chart_sample(log, id, site)
            } else if done {
                "已收录"
            } else {
                "未收录"
            },
        );
    }
    d.text(
        670.,
        475.,
        LEFT,
        12.5,
        SKY,
        missions::instruments::chart(log, id, site),
    );
    d.rule(25., 489., 1006.);
    d.text(
        26.,
        516.,
        LEFT,
        14.,
        TEXT,
        "1 – 9   选星     Tab   下一处     Shift + Tab   上一处     J   标记航点     G   收起引导",
    );
    if f.notice.is_empty() {
        d.mono(
            26.,
            543.,
            LEFT,
            13.,
            SOFT,
            format!(
                "MISSION   {:02}:{:02}   /   {:.0} km",
                log.elapsed as u64 / 3600,
                log.elapsed as u64 / 60 % 60,
                log.kilometres
            ),
        );
    } else {
        d.text(26., 543., LEFT, 14., AMBER, &f.notice);
    }
    let available = log.walker.is_none() && !log.ground() && f.operation.is_empty();
    let label = if !f.operation.is_empty() {
        "自动航行中"
    } else if log.walker.is_some() {
        "返回驾驶座后可设定航线"
    } else if log.ground() {
        "就座并按住空格起飞后可航行"
    } else {
        "标记跃迁目标     J"
    };
    if d.button(ui, [670., 507., 360., 46.], label, true, available) {
        f.action = Some(Action::Travel);
    }
}

fn pause(ui: &mut Ui, d: &Deck, pass: &Passport, f: &mut Flight) {
    let trial = pass.home.is_none();
    let transit = f.course.is_some() || f.boarding.busy();
    d.text(26., 40., LEFT, 24., TEXT, "暂停探索");
    d.mono(147., 41., LEFT, 15., SKY, "SOL   /   PAUSE");
    d.text(
        715.,
        41.,
        RIGHT,
        14.,
        SOFT,
        if trial {
            "试航模式   /   不保存记录"
        } else {
            "独立航行记录"
        },
    );
    d.rule(26., 71., 692.);
    for (i, (action, label)) in [
        (Action::Resume, "继续探索     Esc"),
        (Action::Missions, "任务终端     K"),
        (Action::Chart, "星图与探索记录"),
        (Action::Save, "保存航行记录"),
        (Action::Exit, "返回主菜单"),
    ]
    .into_iter()
    .enumerate()
    {
        let enabled = !matches!(action, Action::Save) || (!trial && !transit);
        if d.button(
            ui,
            [26., 94. + i as f32 * 54., 247., 44.],
            label,
            i == 0,
            enabled,
        ) {
            f.action = Some(action);
        }
    }
    let status = if f.pending_checkpoint.is_some() {
        "上次保存失败，退出时将重试"
    } else if trial {
        "试航结束后进度将清除"
    } else if transit {
        "当前退出将保留上次存档"
    } else {
        "返回主菜单时自动保存"
    };
    d.text(27., 381., LEFT, 13.5, SOFT, status);
    for (i, (key, action)) in [
        ("WASD   /   Shift", "移动   /   加速"),
        ("Space   /   Ctrl", "地表跳跃、起飞或上升   /   下降"),
        ("P   /   X", "环绕镜头   /   巡航制动"),
        ("F / 右键 / H", "切换视角 / 按住环视 / 隐藏界面"),
        ("Alt   /   C", "按住操作座舱   /   切换操作模式"),
        ("M  /  1–9  /  G", "星图   /   选星   /   收起航点"),
        ("J   /   L", "对准后跃迁   /   自动降落"),
        ("长按 E", "离座、乘梯、就座或气闸出舱"),
        ("R  /  V  /  K", "按住采样  /  科研仪器  /  任务终端"),
        ("I   /   W", "开闭虫洞  (1 km 以上)   /   穿越"),
        ("F5   /   Esc", "存档   /   暂停或关闭"),
    ]
    .into_iter()
    .enumerate()
    {
        let y = 103. + 28. * i as f32;
        d.mono(314., y, LEFT, 14., SKY, key);
        d.text(715., y, RIGHT, 14.5, TEXT, action);
    }
    d.rule(26., 405., 692.);
    if !f.notice.is_empty() {
        d.text(27., 436., LEFT, 14., AMBER, &f.notice);
    } else {
        let dest = if trial { "主菜单" } else { "像素世界" };
        d.text(
            27.,
            436.,
            LEFT,
            14.,
            SOFT,
            if f.boarding.eva_distance().is_some() {
                "太空行走时按 X 制动，长按 E 收索回舱。".to_owned()
            } else if !pass.log.ground() && pass.log.walker.is_some() {
                "高度 100 km 以上停稳后，在主甲板右舷气闸长按 E 出舱。".to_owned()
            } else {
                format!("飞行时开启虫洞，驶入光环返回{dest}。")
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gear_strip_clears_the_lower_banks_at_minimum_virtual_width() {
        for width in [820., 1024., 1920.] {
            let inset = (width * 0.019_f32).clamp(14., 32.);
            let [left, _, span, _] = landing_strip(width, 0.);
            assert!(left >= inset + 278. + 8.);
            assert!(left + span <= width - inset - 240. - 8.);
        }
    }

    #[test]
    fn gear_readout_distinguishes_unseated_overstroke_and_low_reserve() {
        assert_eq!(remaining_stroke(None), ("支脚", "未就位".into(), AMBER));
        assert_eq!(
            remaining_stroke(Some((2, -0.001))),
            ("左中", "越界".into(), AMBER)
        );
        assert_eq!(
            remaining_stroke(Some((5, 0.008))),
            ("右后", "<1 cm".into(), AMBER)
        );
        assert_eq!(
            remaining_stroke(Some((0, 0.329))),
            ("左前", "余 32 cm".into(), AMBER)
        );
        assert_eq!(
            remaining_stroke(Some((1, 0.458))),
            ("右前", "余 45 cm".into(), TEXT)
        );
        assert_eq!(
            remaining_stroke(Some((4, terrain::MAX_STROKE))),
            ("全架", "余 285 cm".into(), TEXT)
        );
    }

    #[test]
    fn gear_angles_are_positive_toward_starboard_and_bow() {
        assert_eq!(landing_angles(Quat::IDENTITY), Vec2::ZERO);
        let tilt = Quat::from_rotation_arc(Vec3::Y, Vec3::new(-0.2, 1., 0.1).normalize());
        let slopes = landing_angles(tilt);
        assert!((slopes.x - 0.2_f32.atan().to_degrees()).abs() < 0.001);
        assert!((slopes.y - 0.1_f32.atan().to_degrees()).abs() < 0.001);
    }

    #[test]
    fn reel_readout_has_a_dead_band_and_never_shows_negative_zero() {
        assert_eq!(reel_label(-0.0049), ("锁止", 0.));
        assert_eq!(reel_label(0.0049), ("锁止", 0.));
        assert_eq!(reel_label(-0.01), ("收缆", 0.01));
        assert_eq!(reel_label(0.01), ("放缆", 0.01));
        assert_eq!(reel_label(-1.4), ("收缆", 1.4));
        assert_eq!(reel_label(2.5), ("放缆", 2.5));
    }

    #[test]
    fn recovery_cue_keeps_clear_of_reel_on_small_displays() {
        for (w, h, s) in [
            (820., 475., 0.5),
            (820., 475., 1.),
            (1280., 720., 1.),
            (2400., 1100., 1.34),
        ] {
            let view = Box2::from_min_size(Pos2::new(31., 17.), vec2(w, h) * s);
            let inset = (w * 0.019_f32).clamp(14., 32.);
            let right = Box2::from_min_size(
                view.min + vec2(w - inset - 229., inset) * s,
                vec2(229., 119.) * s,
            );
            for i in -80..=80 {
                let ray = Vec3::new(i as f32, 35., -1.);
                let (at, edge) = eva_marker(view, 60., ray, s, inset);
                assert!(edge && !right.expand(18. * s).contains(at));
                let (below, edge) =
                    eva_marker(view, 60., Vec3::new(ray.x, -ray.y, ray.z), s, inset);
                assert!(edge && below.y + 18. * s < view.max.y - (inset + 68.) * s);
                let dir = at - view.center();
                assert!(
                    (dir.normalized().dot(vec2(ray.x, -ray.y).normalized()) - 1.).abs() < 0.001
                );
            }
            assert_eq!(
                eva_marker(view, 60., Vec3::NEG_Z, s, inset),
                (view.center(), false)
            );
        }
    }

    #[test]
    fn tether_warning_accounts_for_outward_speed_and_automatic_return() {
        let limit = boarding::TETHER_LENGTH;
        let drift = Vec3::Y * 12.;
        assert!(
            tether_alert(
                limit - 8.,
                coast_payout(Vec3::X * 10., drift, Vec3::ZERO),
                false
            )
            .is_some()
        );
        assert!(
            tether_alert(
                limit - 8.,
                coast_payout(Vec3::X * 100., drift, Vec3::ZERO),
                false
            )
            .is_none()
        );
        assert!(
            tether_alert(
                limit - 12.,
                coast_payout(Vec3::X * 50., Vec3::X * 10., Vec3::ZERO),
                false
            )
            .is_some()
        );
        assert!((coast_payout(Vec3::X * 100., Vec3::ZERO, Vec3::X * 0.25) - 0.25).abs() < 1e-5);
        assert!(tether_alert(limit - 12., -10., false).is_none());
        assert_eq!(tether_alert(limit - 2., 0., false), Some("安全索接近极限"));
        assert!(tether_alert(limit, 0., false).is_some());
        assert!(tether_alert(limit, 0., true).is_none());
    }

    #[test]
    fn eva_and_jump_markers_handle_reverse_and_vertical_sight_lines() {
        let view = Box2::from_min_size(Pos2::new(45., 20.), vec2(1200., 700.));
        assert_eq!(
            project_marker(view, 70., Vec3::NEG_Z),
            (view.center(), false)
        );
        let (behind, edge) = project_marker(view, 70., Vec3::Z);
        assert!(edge && view.contains(behind) && behind.x > view.center().x);
        let (above, edge) = project_marker(view, 70., Vec3::Y);
        assert!(edge && view.contains(above) && above.y < view.center().y);
    }

    #[test]
    fn cockpit_markers_track_turn_lead_and_boost_zoom() {
        let log = Journal::new(2);
        let view = Box2::from_min_size(Pos2::ZERO, vec2(1600., 900.));
        let forward = crate::space::ship_forward(log.ship.yaw, log.ship.pitch);
        let mut f = Flight {
            cockpit: true,
            velocity: forward * 100.,
            bank: 0.23,
            ..default()
        };
        let (rest, _) = pilot_markers(view, &log, &f);
        assert!(rest.distance(view.center()) < 0.001);
        f.feel.look_yaw = 0.04;
        let (bow, path) = pilot_markers(view, &log, &f);
        assert!(bow.distance(rest) > 10.);
        assert!(path.unwrap().0.distance(bow) < 0.001);
        f.feel.fov_delta = 5.;
        f.velocity = -f.velocity;
        let (wide, reverse) = pilot_markers(view, &log, &f);
        assert!(wide.distance(rest) < bow.distance(rest));
        let (marker, back) = reverse.unwrap();
        assert!(back && marker.distance(wide) < 0.001);
    }

    #[test]
    fn navigation_readouts_use_the_local_units_and_hemisphere() {
        assert_eq!(
            coordinate_pair(-0.00001, 179.99999, 5),
            "0.00001°S   179.99999°E"
        );
        assert_eq!(distance(15.), "15.0 m");
        assert_eq!(distance(1250.), "1.25 km");
        assert_eq!(distance(384400000.), "384400 km");
        assert_eq!(coordinates(-23.5, 165.), "23.500°S   165.000°E");
        assert_eq!(coordinates(44., -37.), "44.000°N   37.000°W");
    }
}
