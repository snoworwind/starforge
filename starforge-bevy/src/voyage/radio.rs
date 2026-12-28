//! Sol crew radio. Transport and shared state stay in squad; the radio
//! only requests a rendezvous, never moves the ship from a UI callback.
use super::*;
use bevy_egui::egui::{
    self, Align2, Color32 as Ink, FontId, Painter, Pos2, Rect, RichText, Stroke, Ui, vec2,
};
use squad::Squad;

const SIGNAL: Ink = Ink::from_rgb(111, 223, 236);
const TEXT: Ink = Ink::from_rgb(239, 248, 252);
const SOFT: Ink = Ink::from_rgb(162, 188, 206);
const AMBER: Ink = Ink::from_rgb(255, 192, 109);
const DARK: Ink = Ink::from_rgb(8, 18, 29);
const RULE: Ink = Ink::from_rgb(49, 77, 97);
const GLASS: Ink = Ink::from_rgb(15, 32, 47);

fn distance(m: f64) -> String {
    if m < 1000. {
        format!("{m:.0} m")
    } else if m < 100_000. {
        format!("{:.1} km", m / 1000.)
    } else {
        format!("{:.0} km", m / 1000.)
    }
}

fn online(s: &Squad) -> usize {
    s.peers.len() + usize::from(s.connected())
}

fn role(s: &Squad) -> &'static str {
    if s.is_host() {
        "房主"
    } else if s.connected() {
        "成员"
    } else if s.online() {
        "连接中"
    } else {
        "离线"
    }
}

fn can_meet(log: &Journal, f: &Flight) -> bool {
    !f.crew.aboard()
        && !f.bridge.linked()
        && !log.ground()
        && log.walker.is_none()
        && !f.boarding.busy()
        && f.course.is_none()
        && f.gate.is_none()
}

struct Console {
    p: Painter,
    origin: Pos2,
    k: f32,
}

impl Console {
    fn rect(&self, x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect::from_min_size(self.origin + vec2(x, y) * self.k, vec2(w, h) * self.k)
    }

    fn text(&self, x: f32, y: f32, size: f32, ink: Ink, label: impl ToString) {
        self.p.text(
            self.origin + vec2(x, y) * self.k,
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(size * self.k),
            ink,
        );
    }

    fn button(&self, ui: &Ui, rect: Rect, label: &str, active: bool, enabled: bool) -> bool {
        let sense = if enabled {
            egui::Sense::click()
        } else {
            egui::Sense::hover()
        };
        let r = ui.interact(rect, ui.make_persistent_id(label), sense);
        let (fill, fg) = if !enabled {
            (GLASS, SOFT)
        } else if active {
            (if r.hovered() { TEXT } else { SIGNAL }, DARK)
        } else if r.hovered() {
            (RULE, SIGNAL)
        } else {
            (DARK, TEXT)
        };
        self.p.rect(
            rect,
            3,
            fill,
            Stroke::new(1., if active && enabled { SIGNAL } else { RULE }),
            egui::StrokeKind::Inside,
        );
        self.p.text(
            rect.center(),
            Align2::CENTER_CENTER,
            label,
            FontId::proportional(15. * self.k),
            fg,
        );
        enabled && r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
    }

    fn edit(
        &self,
        ui: &mut Ui,
        rect: Rect,
        text: &mut String,
        hint: &str,
        limit: usize,
    ) -> egui::Response {
        let response = ui.place(
            rect,
            egui::TextEdit::singleline(text)
                .id_salt(hint)
                .hint_text(hint)
                .font(FontId::proportional(16. * self.k))
                .background_color(DARK)
                .text_color(TEXT)
                .char_limit(limit)
                .margin(egui::Margin::symmetric(
                    (10. * self.k) as i8,
                    (7. * self.k) as i8,
                )),
        );
        if response.changed() {
            text.retain(|ch| !ch.is_control());
        }
        response
    }

    fn link(&self, ui: &mut Ui, s: &mut Squad) {
        self.text(40., 112., 18., SIGNAL, "通信设置");
        self.text(40., 158., 14., SOFT, "呼号");
        self.text(40., 235., 14., SOFT, "主机地址     IPv4 / 端口");
        self.text(40., 312., 14., SOFT, "房间码");
        if s.online() {
            self.text(40., 190., 16., TEXT, &s.name);
            let unknown = s.address.starts_with("0.0.0.0:");
            self.text(
                40.,
                267.,
                15.,
                if unknown { AMBER } else { TEXT },
                &s.address,
            );
            self.text(40., 345., 23., AMBER, &s.code);
            if self.button(
                ui,
                self.rect(244., 251., 76., 32.),
                "复制地址",
                false,
                !unknown,
            ) {
                ui.ctx().copy_text(s.address.clone());
            }
            if self.button(
                ui,
                self.rect(226., 329., 94., 32.),
                "复制房间码",
                false,
                true,
            ) {
                ui.ctx().copy_text(s.code.clone());
            }
            let leave = if s.is_host() {
                "关闭房间"
            } else if s.connected() {
                "退出房间"
            } else {
                "取消连接"
            };
            if self.button(ui, self.rect(40., 398., 280., 38.), leave, false, true) {
                s.leave();
            }
            if unknown {
                self.text(40., 467., 14., AMBER, "未识别本机 IP，请用 ipconfig 查询。");
                self.text(40., 491., 14., SOFT, "分享本机 IPv4、上方端口和房间码。");
            } else if s.is_host() {
                self.text(40., 467., 14., SOFT, "将地址和房间码发给同伴。");
                self.text(40., 491., 14., SOFT, "有多张网卡时请用 ipconfig 核对地址。");
            } else {
                self.text(40., 467., 14., SOFT, "返回飞行后仍会保持连接。");
                self.text(40., 491., 14., SOFT, "按 O 可再次打开编队通信。");
            }
        } else {
            self.edit(
                ui,
                self.rect(40., 174., 280., 36.),
                &mut s.name,
                "输入你的呼号",
                16,
            );
            self.edit(
                ui,
                self.rect(40., 251., 280., 36.),
                &mut s.address,
                "例  192.168.1.10:17890",
                21,
            );
            if self
                .edit(
                    ui,
                    self.rect(40., 328., 280., 36.),
                    &mut s.code,
                    "加入时输入 6 位数字",
                    32,
                )
                .changed()
            {
                s.code.retain(|c| c.is_ascii_digit());
                s.code.truncate(6);
            }
            if self.button(ui, self.rect(40., 398., 132., 38.), "创建房间", true, true) {
                s.host();
            } else if self.button(
                ui,
                self.rect(184., 398., 136., 38.),
                "加入房间",
                false,
                s.code.len() == 6,
            ) {
                s.join();
            }
            self.text(40., 467., 14., SOFT, "创建时只使用端口，自动生成房间码。");
            self.text(40., 491., 14., SOFT, "加入时请填入房主分享的地址和房间码。");
        }
    }

    fn roster(&self, ui: &mut Ui, s: &Squad, log: &Journal, f: &mut Flight) {
        self.text(378., 112., 18., SIGNAL, "编队成员");
        self.text(824., 112., 15., SOFT, format!("{:02}  /  08", online(s)));
        if !s.connected() {
            self.text(378., 167., 16., TEXT, "等待接入编队");
            self.text(
                378.,
                202.,
                14.,
                SOFT,
                "接入后可以查看友舰所在的星球、距离和飞行状态。",
            );
            self.text(
                378.,
                228.,
                14.,
                SOFT,
                "在驾驶座上选择「会合」，即可将自己的飞船移至友舰附近。",
            );
            return;
        }
        let allowed = can_meet(log, f);
        let rect = self.rect(378., 135., 504., 126.);
        let mut list = ui.new_child(egui::UiBuilder::new().max_rect(rect));
        list.set_clip_rect(rect);
        list.spacing_mut().item_spacing.y = 0.;
        egui::ScrollArea::vertical()
            .id_salt("crew_list")
            .auto_shrink([false, false])
            .show(&mut list, |ui| {
                let me = (
                    None,
                    &s.name,
                    log.ship,
                    log.ground(),
                    log.walker.is_some() && !boarding::inside(log),
                );
                let peers = s.peers.iter().map(|(&id, peer)| {
                    (
                        Some(id),
                        &peer.name,
                        peer.pose.ship,
                        peer.pose.landed,
                        peer.pose.walker.is_some(),
                    )
                });
                for (id, name, ship, landed, eva) in std::iter::once(me).chain(peers) {
                    let (row, _) = ui.allocate_exact_size(
                        vec2(ui.available_width(), 41. * self.k),
                        egui::Sense::hover(),
                    );
                    if !ui.is_rect_visible(row) {
                        continue;
                    }
                    let at = |x: f32| row.left_center() + vec2(self.k * x, 0.);
                    let status = if eva {
                        "舱外"
                    } else if landed {
                        "着陆"
                    } else {
                        "飞行"
                    };
                    let where_is = format!("{} · {status}", BODIES[ship.body].name);
                    let ink = if id.is_none() { SIGNAL } else { TEXT };
                    let font = FontId::proportional(14. * self.k);
                    let name_rect = Rect::from_min_size(row.min, vec2(196. * self.k, row.height()));
                    ui.painter().with_clip_rect(name_rect).text(
                        at(0.),
                        Align2::LEFT_CENTER,
                        name,
                        FontId::proportional(if name.chars().count() > 14 {
                            12. * self.k
                        } else {
                            14. * self.k
                        }),
                        ink,
                    );
                    ui.painter()
                        .text(at(202.), Align2::LEFT_CENTER, where_is, font.clone(), SOFT);
                    ui.painter().line_segment(
                        [row.left_bottom(), row.right_bottom()],
                        Stroke::new(1., RULE),
                    );
                    let Some(id) = id else {
                        ui.painter()
                            .text(at(446.), Align2::CENTER_CENTER, "本舰", font, SIGNAL);
                        continue;
                    };
                    let range = if ship.body == log.ship.body {
                        let metres = ship.world().distance(log.ship.world());
                        if metres <= f64::from(ships::LENGTH) {
                            "同位".to_owned()
                        } else {
                            distance(metres)
                        }
                    } else {
                        "异星".to_owned()
                    };
                    ui.painter()
                        .text(at(397.), Align2::RIGHT_CENTER, range, font.clone(), TEXT);
                    let label = if ship.body != log.ship.body && missions::loaded(log) {
                        "标记"
                    } else {
                        "会合"
                    };
                    let button = egui::Button::new(RichText::new(label).font(font).color(SIGNAL))
                        .fill(DARK)
                        .stroke(Stroke::new(1., RULE));
                    let target = Rect::from_center_size(at(446.), vec2(68., 30.) * self.k);
                    let mut cell =
                        ui.new_child(egui::UiBuilder::new().id_salt(id).max_rect(target));
                    if !allowed {
                        cell.disable();
                    }
                    if cell.place(target, button).clicked() && allowed {
                        f.rendezvous = Some(id);
                        f.panel = Panel::None;
                    }
                }
            });
        self.text(
            378.,
            280.,
            13.,
            if allowed { SOFT } else { AMBER },
            if allowed {
                "「会合」移至友舰侧后方。载货跨星时请先标记并跃迁。"
            } else {
                "请在驾驶座上自由飞行，结束自动航段并关闭虫洞后再会合。"
            },
        );
    }

    fn channel(&self, ui: &mut Ui, s: &mut Squad) {
        self.text(378., 327., 18., SIGNAL, "编队频道");
        let rect = self.rect(378., 350., 504., 100.);
        let mut feed = ui.new_child(egui::UiBuilder::new().max_rect(rect));
        feed.set_clip_rect(rect);
        egui::ScrollArea::vertical()
            .id_salt("crew_chat")
            .stick_to_bottom(true)
            .auto_shrink([false, false])
            .show(&mut feed, |ui| {
                if s.chat.is_empty() {
                    ui.label(RichText::new("暂无消息").color(SOFT).size(14. * self.k));
                }
                for line in &s.chat {
                    ui.add(
                        egui::Label::new(RichText::new(line).color(TEXT).size(15. * self.k)).wrap(),
                    );
                }
            });
        if !s.connected() {
            self.text(378., 483., 14., SOFT, "连接后可以向所有编队成员发送消息。");
            return;
        }
        let entry = self.edit(
            ui,
            self.rect(378., 464., 406., 36.),
            &mut s.draft,
            "输入消息，按回车发送",
            100,
        );
        let enter = entry.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let ready = !s.draft.trim().is_empty();
        let send = self.button(ui, self.rect(796., 464., 86., 36.), "发送", true, ready);
        if (enter || send) && ready {
            s.send_chat();
            entry.request_focus();
        }
    }
}

pub(super) fn panel(
    ctx: &egui::Context,
    viewport: Rect,
    s: &mut Squad,
    pass: &Passport,
    f: &mut Flight,
) {
    let k = ((viewport.width() - 28.) / 922.)
        .min((viewport.height() - 28.) / 548.)
        .clamp(0.05, 1.25);
    let size = vec2(922., 548.) * k;
    let frame = Rect::from_center_size(viewport.center(), size);
    egui::Area::new(egui::Id::new("sol_radio"))
        .order(egui::Order::Foreground)
        .fixed_pos(frame.min)
        .constrain(false)
        .default_size(size)
        .show(ctx, |ui| {
            ui.set_min_size(size);
            ui.spacing_mut().interact_size.y = 20. * k;
            let c = Console {
                p: ui.painter().clone().with_clip_rect(viewport),
                origin: frame.min,
                k,
            };
            c.p.rect_filled(viewport, 0, Ink::from_black_alpha(146));
            c.p.rect(
                frame,
                6,
                DARK,
                Stroke::new(1., RULE),
                egui::StrokeKind::Inside,
            );
            c.p.rect_filled(c.rect(24., 0., 70., 3.), 0, SIGNAL);
            c.text(26., 38., 23., TEXT, "编队通信");
            c.text(
                148.,
                38.,
                14.,
                if s.connected() { SIGNAL } else { AMBER },
                role(s),
            );
            if c.button(ui, c.rect(626., 21., 125., 34.), "远征   F8", true, true) {
                f.bridge.desk = true;
            }
            let status = c.rect(230., 11., 385., 54.);
            let line = c.p.layout(
                format!("本舰暂停   ·   {}", s.status),
                FontId::proportional(14. * k),
                SOFT,
                status.width(),
            );
            c.p.with_clip_rect(status).galley(
                status.left_center() - vec2(0., line.size().y * 0.5),
                line,
                SOFT,
            );
            if c.button(
                ui,
                c.rect(760., 21., 138., 34.),
                "返回飞行   Esc",
                false,
                true,
            ) {
                f.panel = Panel::None;
            }
            for r in [c.rect(22., 78., 318., 444.), c.rect(356., 78., 544., 444.)] {
                c.p.rect_filled(r, 4, GLASS);
            }
            c.p.rect_filled(c.rect(378., 298., 504., 1.), 0, RULE);
            c.link(ui, s);
            c.roster(ui, s, &pass.log, f);
            c.channel(ui, s);
        });
}

/// Use the same transported frame as the ship meshes. Reject a line of
/// sight through the planet before converting metres to camera floats.
fn marker(eye: Position, target: Position, lift: f64) -> Option<Vec3> {
    if eye.body != target.body {
        return None;
    }
    let end = target.world() + target.up * lift;
    let a = eye.world();
    let delta = end - a;
    let closest = a + delta * (-a.dot(delta) / delta.length_squared().max(1.)).clamp(0., 1.);
    let surface = eye.radius() + eye.altitude.min(target.altitude).min(0.) - 10.;
    (closest.length_squared() >= surface * surface).then(|| eye.offset(end).as_vec3())
}

pub(super) fn overlay(
    ctx: &egui::Context,
    viewport: Rect,
    s: &Squad,
    pass: &Passport,
    f: &Flight,
    camera: Option<(&Camera, &GlobalTransform)>,
) {
    if f.hidden || f.arrival.is_some() || f.panel != Panel::None || !s.online() {
        return;
    }
    let p = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Middle,
        egui::Id::new("sol_wing"),
    ));
    let k = (viewport.width() / 820.)
        .min(viewport.height() / 475.)
        .min((viewport.width() / 1440.).clamp(1., 1.34));
    let inset = (viewport.width() * 0.019).clamp(14. * k, 32. * k);
    let right = viewport.right_top() + vec2(-inset, inset + 81. * k);
    let mut occupied = Vec::new();
    let glass = Ink::from_rgba_unmultiplied(6, 16, 27, 212);
    let channel = if s.connected() {
        format!("O    编队   ·   {} 人在线", online(s))
    } else {
        "O    编队   ·   连接中".into()
    };
    let c = &f.crew;
    let station = if c.aboard() {
        if c.seal != 0 {
            Some("已封舱   ·   等待起飞".into())
        } else if c.delegated && !f.boarding.copilot() {
            Some("已获授权   ·   到舰桥副座按 E".into())
        } else if c.delegated && c.automatic {
            Some("自动航段   ·   松开飞控键".into())
        } else if c.delegated && c.require_release {
            Some("副座接管   ·   请先松开飞控键".into())
        } else {
            None
        }
    } else if c.lock && pass.log.ground() {
        Some("起飞联锁   ·   F8 核对人数".into())
    } else if !c.pilot.is_empty() {
        let state = if c.braking {
            "主座制动"
        } else if c.remote.is_some() {
            "已接入"
        } else {
            "等待副座"
        };
        Some(format!("副驾   {}   ·   {state}", c.pilot))
    } else if !c.manifest.is_empty() {
        Some(format!("同舰 {} 人   ·   F8 席位", c.manifest.len() + 1))
    } else {
        None
    };
    let mut next = right;
    for line in std::iter::once(&channel)
        .chain(station.as_ref())
        .chain(s.chat.back().filter(|_| s.recent > 0.))
    {
        let text = p.layout(
            line.clone(),
            FontId::proportional(14. * k),
            SIGNAL,
            262. * k,
        );
        let frame = Rect::from_min_size(
            next - vec2(text.size().x + 22. * k, 0.),
            text.size() + vec2(22., 12.) * k,
        );
        p.rect_filled(frame, 3, glass);
        p.galley(frame.min + vec2(11., 6.) * k, text, SIGNAL);
        occupied.push(frame);
        next.y = frame.bottom() + 4. * k;
    }
    let Some((camera, transform)) = camera else {
        return;
    };
    if !s.connected() || boarding::inside(&pass.log) || f.helm.active() {
        return;
    }
    let eye = pass.log.eye();
    let safe = viewport.shrink2(vec2(14., 107.) * k);
    // The scan/collection notice is on a different HUD layer. Its centre
    // is also a common projection for a companion a few metres ahead.
    if pass.log.mode == Mode::Walk && (!f.notice.is_empty() || f.scan > 0.) {
        let center = viewport.center_top() + vec2(0., inset + 103. * k);
        occupied.push(Rect::from_center_size(center, vec2(450., 64.) * k));
    }
    for (&id, peer) in &s.peers {
        // The renderer suppresses duplicate hulls at the shared orbital spawn.
        let distinct =
            peer.pose.ship.world().distance(pass.log.ship.world()) > f64::from(ships::LENGTH);
        let ramp =
            (pass.log.mode == Mode::Walk && peer.pose.landed && s.office.open_ramp(id).is_some())
                .then(|| {
                    let mut foot = peer.pose.ship;
                    boarding::deck::place(
                        foot,
                        &mut foot,
                        boarding::deck::OUTER,
                        ships::PLATFORM_FLOOR,
                    );
                    foot.altitude = terrain::local_height(
                        foot.body,
                        foot.up,
                        Some(terrain::Landing::at(pass.log.ship)),
                    );
                    foot
                });
        let invite = if ramp.is_some() && boarding::to_ramp(eye, peer.pose.ship) <= 5. {
            "F6 登舰"
        } else {
            "右舷外梯"
        };
        for (target, lift, label, ink, is_ramp) in [
            (ramp, 1.2, invite, AMBER, true),
            (distinct.then_some(peer.pose.ship), 14., "舰", SIGNAL, false),
            (peer.pose.walker, 2.25, "舱外", AMBER, false),
        ] {
            let Some(target) = target else { continue };
            let Some(point) = marker(eye, target, lift) else {
                continue;
            };
            let Some(ndc) = camera.world_to_ndc(transform, point) else {
                continue;
            };
            if !ndc.is_finite() || !(0.0..=1.).contains(&ndc.z) {
                continue;
            }
            let pin = viewport.center() + viewport.size() * vec2(ndc.x, -ndc.y) * 0.5;
            if !safe.contains(pin) || occupied.iter().any(|r| r.contains(pin)) {
                continue;
            }
            let range = distance(if is_ramp {
                boarding::to_ramp(eye, peer.pose.ship)
            } else {
                eye.world().distance(target.world())
            });
            let text = p.layout_no_wrap(
                format!("{}  ·  {label}   {range}", peer.name),
                FontId::proportional(13.5 * k),
                ink,
            );
            let size = text.size() + vec2(16., 8.) * k;
            let center = pin - vec2(0., size.y * 0.5 + 9. * k);
            let Some(rect) = [0., -1., 2., -2., 3.]
                .iter()
                .map(|offset| {
                    Rect::from_center_size(center + vec2(0., offset * (size.y + 3. * k)), size)
                })
                .find(|rect| {
                    safe.contains_rect(*rect) && occupied.iter().all(|r| !r.intersects(*rect))
                })
            else {
                continue;
            };
            p.circle_stroke(pin, 3. * k, Stroke::new(1., ink));
            p.line_segment([pin, rect.clamp(pin)], Stroke::new(1., ink));
            p.rect_filled(rect, 3, glass);
            p.galley(rect.min + vec2(8., 4.) * k, text, ink);
            occupied.push(rect);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn room_input_accepts_leading_zeroes_and_never_hosts_on_text_entry() {
        use egui::{Event, PointerButton, RawInput, pos2};
        let ctx = egui::Context::default();
        let pass = Passport::preview("earth", false);
        let mut f = Flight::default();
        let mut s = Squad::default();
        let view = Rect::from_min_size(Pos2::ZERO, vec2(950., 576.));
        let mut frame = |events| {
            let mut output = ctx.run_ui(
                RawInput {
                    screen_rect: Some(view),
                    events,
                    ..default()
                },
                |_| panel(&ctx, view, &mut s, &pass, &mut f),
            );
            output.textures_delta.clear();
        };
        frame(vec![]);
        frame(vec![]);
        let pos = pos2(150., 360.);
        let mouse = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: default(),
        };
        frame(vec![Event::PointerMoved(pos), mouse(true)]);
        frame(vec![mouse(false)]);
        frame(vec![Event::Text("01 23x456".into())]);
        assert_eq!(s.code, "012345");
        assert!(!s.online());
    }

    #[test]
    fn labels_distinguish_planets_and_respect_the_geometric_horizon() {
        let eye = Position::anchor(2);
        assert!(marker(eye, Position::anchor(3), 14.).is_none());
        let mut far = eye;
        far.up *= -1.;
        assert!(marker(eye, far, 14.).is_none());
        let mut ahead = eye;
        ahead.advance(DVec3::NEG_Z * 900.);
        let point = marker(eye, ahead, 14.).unwrap();
        assert!(point.distance(Vec3::new(0., 14., -900.)) < 0.1);
    }
}
