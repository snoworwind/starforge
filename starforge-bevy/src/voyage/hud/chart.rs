//! Navigation by stellar system, then by planet and its satellites. The
//! clicked body is the navigation ID, never an index into the current page.
use super::*;

struct Page {
    tab: &'static str,
    ids: &'static [usize],
    centre: Option<usize>,
}

const PAGES: &[Page] = &[
    Page {
        tab: "内圈 · 谷神",
        ids: &[0, 1, 2, 3, 4, 12, 13, 9],
        centre: None,
    },
    Page {
        tab: "木星",
        ids: &[5, 14, 15, 16, 17],
        centre: Some(5),
    },
    Page {
        tab: "土星",
        ids: &[6, 18, 19, 20, 21, 22, 23, 40, 24],
        centre: Some(6),
    },
    Page {
        tab: "天王星",
        ids: &[7, 25, 26, 27, 28, 29],
        centre: Some(7),
    },
    Page {
        tab: "海王星",
        ids: &[8, 41, 30, 31],
        centre: Some(8),
    },
    Page {
        tab: "冥王星",
        ids: &[10, 11],
        centre: Some(10),
    },
    Page {
        tab: "比邻星",
        ids: &[32],
        centre: None,
    },
    Page {
        tab: "TRAPPIST-1",
        ids: &[33, 34, 35, 36, 37, 38, 39],
        centre: None,
    },
];

fn page_for(id: usize) -> &'static Page {
    PAGES
        .iter()
        .find(|page| page.ids.contains(&id))
        .expect("charted body")
}

fn choose_page(ui: &mut Ui, d: &Deck, log: &Journal, selected: &mut usize) {
    for (x, w, id) in [(24., 151., 2), (183., 150., 32), (341., 168., 36)] {
        let current = nav::system(id) == nav::system(*selected);
        if d.button(ui, [x, 82., w, 34.], nav::system_name(id), current, true) && !current {
            *selected = if nav::system(log.ship.body) == nav::system(id) {
                log.ship.body
            } else {
                id
            };
        }
    }
    if d.button(ui, [517., 82., 123., 34.], "定位本舰", false, true) {
        *selected = log.ship.body;
    }
    if nav::system(*selected) == 0 {
        for (i, page) in PAGES
            .iter()
            .filter(|p| nav::system(p.ids[0]) == 0)
            .enumerate()
        {
            let active = page.ids.contains(selected);
            let x = 24. + i as f32 * 104.;
            if d.button(ui, [x, 124., 96., 30.], page.tab, false, true) && !active {
                *selected = page.centre.unwrap_or(2);
            }
            if active {
                d.fill([x, 152., 96., 2.], SKY);
            }
        }
    } else {
        let distance = nav::stellar_origin(*selected).length() / (1000. * jump::LIGHT_YEAR_KM);
        d.text(
            34.,
            139.,
            LEFT,
            14.,
            AMBER,
            format!("红矮星    /    距太阳系 {distance:.2} 光年"),
        );
        d.text(630., 139., RIGHT, 14., SOFT, "地貌、大气和自转为推测模型");
    }
}

// True azimuths on compressed rings. For moons use the primary's equator
// with a fixed node as reference, avoiding the daily rotation of its surface.
fn plot(page: &Page, utc: f64) -> Vec<(egui::Vec2, egui::Vec2)> {
    let origin = page
        .centre
        .map_or(DVec3::ZERO, |id| solar_position(id, utc));
    // For distant systems look down the innermost orbit's normal. These
    // models adopt zero obliquity so the body's spin axis is that normal.
    let pole = match page.centre {
        Some(id) => nav::body_to_inertial(id, utc) * DVec3::Y,
        None if nav::system(page.ids[0]) != 0 => nav::body_to_inertial(page.ids[0], utc) * DVec3::Y,
        None => DVec3::Y,
    };
    let x = DVec3::Y.cross(pole).try_normalize().unwrap_or(DVec3::X);
    let z = x.cross(pole);
    let vectors: Vec<_> = page
        .ids
        .iter()
        .map(|&id| solar_position(id, utc) - origin)
        .collect();
    let mut points = Vec::with_capacity(vectors.len());
    let mut low = f64::INFINITY;
    let mut high = f64::NEG_INFINITY;
    for (&id, r) in page.ids.iter().zip(&vectors) {
        if Some(id) != page.centre && nav::parent(id) == page.centre {
            low = low.min(r.length());
            high = high.max(r.length());
        }
    }
    for (&id, &r) in page.ids.iter().zip(&vectors) {
        if Some(id) == page.centre {
            points.push((egui::Vec2::ZERO, egui::Vec2::ZERO));
            continue;
        }
        let (centre, delta, radius) =
            if let Some(parent) = nav::parent(id).filter(|&p| Some(p) != page.centre) {
                // The inner system also shows the three satellites of Earth and
                // Mars. Enlarge their orbits so the player can pick them.
                let index = page
                    .ids
                    .iter()
                    .position(|&i| i == parent)
                    .expect("chart primary");
                (
                    points[index].1,
                    r - vectors[index],
                    if id == 13 { 24. } else { 13. },
                )
            } else {
                let radius = if high > low {
                    35. + 94. * (r.length() / low).ln() / (high / low).ln()
                } else {
                    99.
                };
                (egui::Vec2::ZERO, r, radius as f32)
            };
        let azimuth = delta.dot(z).atan2(delta.dot(x));
        points.push((centre, centre + egui::Vec2::angled(azimuth as f32) * radius));
    }
    points
}

fn orbits(ui: &mut Ui, d: &Deck, log: &Journal, selected: &mut usize) {
    choose_page(ui, d, log, selected);
    let page = page_for(*selected);
    let chart = d.area([24., 163., 616., 310.]);
    let p = d.p.with_clip_rect(chart);
    p.rect_filled(chart, 3, Ink::from_rgb(5, 13, 23));
    let hub = d.pos(202., 317.);
    for tick in 0..72 {
        let v = egui::Vec2::angled(TAU * tick as f32 / 72.) * d.s;
        let major = tick % 6 == 0;
        p.line_segment(
            [hub + v * 141., hub + v * if major { 148. } else { 144. }],
            Stroke::new(1., if major { SOFT } else { RULE }),
        );
    }
    let mut dots = [hub; BODIES.len()];
    for (&id, (origin, at)) in page.ids.iter().zip(plot(page, log.utc)) {
        dots[id] = hub + at * d.s;
        if Some(id) != page.centre {
            p.circle_stroke(
                hub + origin * d.s,
                (at - origin).length() * d.s,
                Stroke::new(
                    1.,
                    if id == *selected {
                        SKY.gamma_multiply(0.56)
                    } else {
                        RULE.gamma_multiply(0.69)
                    },
                ),
            );
        }
    }
    if log.ship.body != *selected && page.ids.contains(&log.ship.body) {
        p.extend(egui::Shape::dashed_line(
            &[dots[log.ship.body], dots[*selected]],
            Stroke::new(1.3 * d.s, SKY.gamma_multiply(0.8)),
            5. * d.s,
            4. * d.s,
        ));
    }
    if page.centre.is_none() {
        let glow = if nav::system(*selected) == 0 {
            AMBER
        } else {
            Ink::from_rgb(255, 108, 71)
        };
        for (radius, strength) in [(29., 0.05), (20., 0.10), (13., 0.18), (9., 0.34), (7., 1.)] {
            p.circle_filled(hub, radius * d.s, glow.gamma_multiply(strength));
        }
        p.circle_filled(hub, 4. * d.s, Ink::from_rgb(255, 235, 191));
    }
    let nearest = ui.input(|i| i.pointer.hover_pos()).and_then(|mouse| {
        page.ids
            .iter()
            .copied()
            .filter(|&i| dots[i].distance(mouse) < 12. * d.s)
            .min_by(|&i, &j| dots[i].distance(mouse).total_cmp(&dots[j].distance(mouse)))
    });
    if let Some(id) = nearest {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        if ui.input(|i| i.pointer.primary_clicked()) {
            *selected = id;
        }
    }
    let mut focus = nearest;
    let stride = (306. / page.ids.len() as f32).min(38.);
    for (row, &id) in page.ids.iter().enumerate() {
        let y = 166. + (row as f32 + 0.5) * stride;
        let rect = d.area([388., y - stride / 2. + 2., 245., stride - 4.]);
        let response = ui
            .interact(
                rect,
                ui.make_persistent_id(("chart_body", id)),
                egui::Sense::click(),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if response.clicked() {
            *selected = id;
        }
        if response.hovered() {
            focus = Some(id);
        }
        let hot = focus == Some(id) || *selected == id;
        let here = id == log.ship.body;
        let color = if here {
            AMBER
        } else if hot {
            SKY
        } else {
            SOFT
        };
        if hot {
            p.rect_filled(rect, 2, SKY.gamma_multiply(0.11));
        }
        let primary = Some(id) == page.centre;
        if here || hot {
            p.circle_stroke(
                dots[id],
                if primary { 22. } else { 10. } * d.s,
                Stroke::new(1.4, color),
            );
        }
        if *selected == id {
            d.fill([388., y - stride / 2. + 2., 2., stride - 4.], SKY);
        }
        let moon = nav::parent(id).is_some();
        let size = if primary {
            16.
        } else if moon {
            4.
        } else {
            6.
        };
        sphere(&p, dots[id], size * d.s, id);
        let indent = if moon { 12. } else { 0. };
        sphere(
            &p,
            d.pos(409. + indent, y),
            (if moon { 6. } else { 8. }) * d.s,
            id,
        );
        d.text(428. + indent, y, LEFT, 15., color, BODIES[id].name);
        let badge = if here {
            "本舰"
        } else if nav::system(id) == 0 {
            BODIES[id].code
        } else if log.visits & (1 << id) != 0 {
            "已到访"
        } else {
            "未到访"
        };
        d.text(623., y, RIGHT, 12., color, badge);
    }
    d.mono(
        34.,
        179.,
        LEFT,
        12.,
        SOFT,
        format!(
            "{:02} / {:02}",
            page.ids.iter().position(|&id| id == *selected).unwrap() + 1,
            page.ids.len()
        ),
    );
    d.text(34., 457., LEFT, 12., SOFT, "轨道示意");
    if let Some(id) = focus {
        d.text(374., 457., RIGHT, 14., SKY, BODIES[id].name);
    }
}
pub(super) fn draw(ui: &mut Ui, d: &Deck, log: &Journal, f: &mut Flight) {
    d.text(26., 40., LEFT, 24., TEXT, "恒星系星图");
    if d.button(ui, [180., 21., 147., 37.], "当前位置地图   T", false, true) {
        f.globe = default();
        f.panel = Panel::Planet;
    }
    let surfaces = (0..BODIES.len()).filter(|&id| nav::landable(id)).count();
    for (x, label, n, total) in [
        (375., "到访   VISITS", log.visits, BODIES.len()),
        (550., "观测   ORBIT", log.orbital, BODIES.len()),
        (725., "采样   EVA", log.samples, surfaces),
    ] {
        d.text(x, 40., LEFT, 13., SOFT, label);
        d.mono(
            x + 156.,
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
    d.text(670., 110., LEFT, 24., TEXT, b.name);
    d.mono(
        1029.,
        110.,
        RIGHT,
        14.,
        PLANETS[id],
        format!("{:02}  /  {}", id + 1, b.code),
    );
    if sites::count(id) > 1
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
    } else if sites::count(id) <= 1 || f.course.is_some() {
        d.text(670., 150., LEFT, 16., SKY, sites::get(id, site).label);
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
    let gravity = if b.gravity < 0.1 {
        format!("{:.4} m/s²", b.gravity)
    } else {
        format!("{:.2} m/s²", b.gravity)
    };
    let r = solar_position(id, log.utc);
    let (kind, distance) = match nav::parent(id) {
        Some(primary) => (
            format!("距{}", BODIES[primary].name),
            format!(
                "{:.0} km",
                r.distance(solar_position(primary, log.utc)) / 1000.
            ),
        ),
        None => (
            "恒星距离".to_owned(),
            format!("{:.4} AU", r.length() / nav::AU),
        ),
    };
    for (i, (key, value)) in [
        ("航程", jump::range(km)),
        (kind.as_str(), distance),
        ("半径", format!("{:.1} km", b.radius / 1000.)),
        ("重力", gravity),
        ("公转", format!("{:.3} d", nav::period_days(id))),
        (
            "自转",
            if id == 40 {
                "~13 d".to_string()
            } else {
                format!("{:.3} d", b.day)
            },
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let x = 670. + (i % 2) as f32 * 190.;
        let y = 262. + (i / 2) as f32 * 37.;
        d.text(x, y, LEFT, 13., SOFT, key);
        d.mono(x + 169., y, RIGHT, 14., TEXT, value);
    }
    d.rule(670., 365., 360.);
    d.text(670., 388., LEFT, 14., SOFT, "探索记录");
    if nav::landable(id) {
        d.text(
            766.,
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
            "货舱归档   {} / {}",
            c.observations.count_ones() + c.specimens.count_ones(),
            BODIES.len() + surfaces
        ),
    );
    for (i, (label, record)) in [
        ("到访", log.visits),
        ("轨道观测", log.orbital),
        (
            "地表采样",
            if id >= 9 {
                log.samples
            } else if id < 5 && log.sites & sites::flag(id, site) != 0 {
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
        let enabled = nav::landable(id) || i != 2;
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
        if id < 9 {
            format!(
                "{}    ·    地标 {}/{}",
                missions::instruments::chart(log, id, site),
                log.sites.count_ones(),
                sites::TOTAL
            )
        } else {
            "L  自动降落   /   T  查看当前位置球形地图".to_string()
        },
    );
    d.rule(25., 489., 1006.);
    let same = nav::system(id) == nav::system(log.ship.body);
    if d.button(ui, [26., 499., 171., 32.], "飞控计算机   Y", false, true) {
        f.chart_preview = None;
        f.target = id;
        f.afcs_ui.tab = 0;
        f.panel = Panel::Afcs;
    }
    if d.button(ui, [205., 499., 160., 32.], "目标球形地图", false, true) {
        f.globe = atlas::Globe::at(id, waypoint);
        f.panel = Panel::Planet;
    }
    if d.button(
        ui,
        [373., 499., 267., 32.],
        "常规推进  /  自动前往目标",
        true,
        same && f.course.is_none() && log.walker.is_none(),
    ) {
        f.target = id;
        f.chart_preview = None;
        afcs::launch(
            f,
            dynamics::Command::Go {
                body: id,
                lat: waypoint.lat,
                lon: waypoint.lon,
                land: false,
                hover: false,
            },
        );
    }
    if f.notice.is_empty() {
        d.text(
            26.,
            549.,
            LEFT,
            13.,
            SOFT,
            if same {
                "1 – 9  快选   Tab  切换地标   G  收起引导   地图上单击选择着陆点"
            } else {
                "跨恒星系须使用跃迁，标记后对准菱形并按 J"
            },
        );
    } else {
        d.text(
            26.,
            549.,
            LEFT,
            13.,
            AMBER,
            f.notice.chars().take(43).collect::<String>(),
        );
    }
    let available = log.walker.is_none() && !log.ground() && f.operation.is_empty();
    let label = if !f.operation.is_empty() {
        "自动航行中"
    } else if log.walker.is_some() {
        "返回驾驶座后可设定航线"
    } else if log.ground() {
        "快速跃迁需先起飞"
    } else if nav::system(id) != nav::system(log.ship.body) {
        "标记星际跃迁目标     J"
    } else {
        "标记跃迁目标     J"
    };
    if d.button(ui, [670., 507., 360., 46.], label, true, available) {
        f.action = Some(Action::Travel);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_destination_has_one_chart_page_and_a_finite_marker() {
        for id in 0..BODIES.len() {
            let page = page_for(id);
            assert_eq!(PAGES.iter().filter(|p| p.ids.contains(&id)).count(), 1);
            assert_eq!(nav::system(id), nav::system(page.ids[0]));
            assert!(page.ids.len() <= 9);
            if let Some(parent) = nav::parent(id) {
                assert!(page.ids.contains(&parent));
            }
        }
        for page in PAGES {
            for utc in [946_728_000., 1_788_812_030., 2_202_119_000.] {
                for (&id, (origin, at)) in page.ids.iter().zip(plot(page, utc)) {
                    assert!(at.is_finite() && at.length() < 152., "{id} at {at:?}");
                    assert_eq!(origin == at, page.centre == Some(id));
                }
            }
        }
    }

    #[test]
    fn pointer_routes_between_satellites_and_two_red_dwarfs_then_returns_home() {
        use egui::{Event, PointerButton, RawInput};
        let ctx = egui::Context::default();
        let pass = Passport::preview("earth", false);
        let mut f = Flight {
            panel: Panel::Chart,
            target: 2,
            ..default()
        };
        let viewport = Box2::from_min_size(Pos2::ZERO, vec2(1056. + 28., 572. + 28.));
        let frame = |f: &mut Flight, events| {
            let mut out = ctx.run_ui(
                RawInput {
                    screen_rect: Some(viewport),
                    events,
                    ..default()
                },
                |_| console(&ctx, viewport, &pass, f, None),
            );
            out.textures_delta.clear();
        };
        frame(&mut f, vec![]);
        frame(&mut f, vec![]);
        for (x, y, id) in [
            (512., 451., 9),  // Ceres
            (276., 139., 6),  // Saturn
            (512., 387., 23), // Titan
            (512., 421., 40), // Hyperion
            (512., 455., 24), // Iapetus, ninth row
            (480., 139., 8),  // Neptune
            (512., 223., 41), // Proteus
            (590., 139., 10), // Pluto
            (512., 223., 11), // Charon
            (244., 99., 32),  // Proxima b
            (420., 99., 36),  // TRAPPIST-1 e
            (512., 413., 39), // TRAPPIST-1 h
            (96., 99., 2),    // return to Sol
        ] {
            let pos = viewport.min + vec2(14. + x, 14. + y);
            let button = |pressed| Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: default(),
            };
            frame(&mut f, vec![Event::PointerMoved(pos), button(true)]);
            frame(&mut f, vec![button(false)]);
            frame(&mut f, vec![]);
            assert_eq!(f.target, id);
            assert!(f.guidance && f.course.is_none());
        }
    }
}
