//! A ship stays at its reported position even when the pilot watches a remote bridge.
use super::{BODIES, Id, Live, ROLES, Report, World};
use bevy_egui::egui::{Align2, Color32 as C, FontId, Painter, Pos2, Rect, Sense, Stroke, Ui, vec2};

const CYAN: C = C::from_rgb(112, 220, 232);
const GOLD: C = C::from_rgb(246, 192, 113);
const TEXT: C = C::from_rgb(223, 236, 244);
const MUTED: C = C::from_rgb(159, 185, 203);
const PANEL: C = C::from_rgb(12, 30, 42);
const RULE: C = C::from_rgb(39, 75, 93);

fn planet(p: &Painter, at: Pos2, i: usize) {
    let (r, [red, green, blue]) = [
        (5., [180, 167, 151]),
        (8., [239, 185, 105]),
        (8., [81, 157, 222]),
        (4.5, [200, 207, 212]),
        (6., [224, 125, 90]),
        (12., [222, 172, 131]),
        (10., [223, 198, 144]),
        (8., [119, 212, 216]),
        (8., [99, 137, 232]),
    ]
    .get(i)
    .copied()
    .unwrap_or((7., [155, 191, 211]));
    let color = C::from_rgb(red, green, blue);
    p.circle_filled(at, r, color);
    match i {
        2 => {
            p.circle_filled(at + vec2(-3., -2.), 3., C::from_rgb(126, 198, 154));
            p.circle_filled(at + vec2(2., 3.), 2.5, C::from_rgb(137, 182, 133));
        }
        5 => {
            for y in [-4., 2.] {
                p.line_segment(
                    [at + vec2(-10., y), at + vec2(10., y)],
                    Stroke::new(2.5, C::from_rgb(247, 219, 176)),
                );
            }
            p.circle_filled(at + vec2(4., 3.), 2.4, C::from_rgb(187, 91, 60));
        }
        6 => {
            let axis = vec2(16., -5.);
            p.line_segment(
                [at - axis, at + axis],
                Stroke::new(3., C::from_rgb(244, 221, 176)),
            );
        }
        _ => {}
    }
    p.circle_filled(
        at + vec2(r * 0.22, r * 0.18),
        r * 0.72,
        C::from_black_alpha(44),
    );
    p.circle_stroke(at, r, Stroke::new(1., C::from_white_alpha(65)));
}

fn activity(r: &Report) -> &'static str {
    if r.busy {
        "忙碌"
    } else if r.eva {
        "舱外"
    } else if r.landed {
        "着陆"
    } else if r.flight {
        "飞行"
    } else {
        "舱内"
    }
}

fn metres(a: &Report, b: &Report) -> Option<f64> {
    (a.body == b.body).then(|| {
        a.xyz
            .into_iter()
            .zip(b.xyz)
            .map(|(x, y)| (x as f64 - y as f64).powi(2))
            .sum::<f64>()
            .sqrt()
    })
}

fn range(me: Option<&Report>, r: &Report) -> String {
    let Some((own, d)) = me.and_then(|p| metres(p, r).map(|d| (p, d))) else {
        return String::new();
    };
    let distance = if d < 10_000. {
        format!("{d:.0} m")
    } else {
        format!("{:.1} km", d / 1000.)
    };
    if own.near(*r) {
        format!("{distance}  ·  对接范围内")
    } else {
        distance
    }
}

pub(super) fn draw(ui: &mut Ui, w: &World, l: &Live, id: Id, tab: usize) {
    let crew: Vec<_> = l
        .online
        .iter()
        .filter_map(|(&k, r)| {
            let pilot = w.pilots.get(&k)?;
            Some((
                k,
                r,
                *ROLES.get(pilot.role as usize)?,
                &pilot.name,
                BODIES.get(r.body)?.name,
            ))
        })
        .collect();
    let me = l.online.get(&id);
    let width = ui.available_width();
    if width < 270. || crew.is_empty() {
        return;
    }
    let height = if crew.len() > 1 { 162. } else { 138. };
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }

    let p = ui.painter_at(rect);
    let point = |x, y| rect.min + vec2(x, y);
    let label = |x, y, align, text: &str, size, color| {
        p.text(point(x, y), align, text, FontId::proportional(size), color);
    };
    let left = Align2::LEFT_CENTER;
    let right = Align2::RIGHT_CENTER;
    let center = Align2::CENTER_CENTER;
    // Only occupied destinations need markers on a remote expedition.
    let fleet = crew
        .iter()
        .any(|(_, r, ..)| r.body >= super::super::PORT_COUNT);
    let visible: Vec<_> = (0..BODIES.len())
        .filter(|&i| {
            if fleet {
                crew.iter().any(|(_, r, ..)| r.body == i)
            } else {
                i < super::super::PORT_COUNT
            }
        })
        .collect();
    let step = (width - 8.) / visible.len() as f32;
    let hover = response
        .hover_pos()
        .map(|pos| pos - rect.min)
        .filter(|v| (26. ..=102.).contains(&v.y) && v.x >= 4. && v.x < width - 4.)
        .and_then(|v| visible.get(((v.x - 4.) / step) as usize).copied());
    p.rect_filled(rect, 5, PANEL);
    label(
        12.,
        15.,
        left,
        &format!("编队舰位    /    {} 艘在线", crew.len()),
        14.,
        CYAN,
    );
    label(width - 12., 15., right, "示意图 · 非等比例", 13., MUTED);
    p.line_segment(
        [
            point(4. + step * 0.5, 64.),
            point(width - 4. - step * 0.5, 64.),
        ],
        Stroke::new(1., RULE),
    );

    for (slot, &i) in visible.iter().enumerate() {
        let body = &BODIES[i];
        let x = 4. + (slot as f32 + 0.5) * step;
        let mut ships = crew.iter().filter(|(_, r, ..)| r.body == i);
        let mine = me.is_some_and(|r| r.body == i);
        let color = if mine { GOLD } else { CYAN };
        let first = ships.next();
        if hover == Some(i) || first.is_some() {
            let tint = if hover == Some(i) { 0.14 } else { 0.07 };
            p.rect_filled(
                Rect::from_center_size(point(x, 65.), vec2(step - 2., 74.)),
                4,
                color.linear_multiply(tint),
            );
        }
        if let Some((k, ..)) = first {
            let n = ships.count();
            let marker = match (mine, n) {
                (true, 0) => "我".to_owned(),
                (true, _) => format!("我+{n}"),
                (false, 0) => format!("{k:02}"),
                _ => format!("{} 艘", n + 1),
            };
            label(x, 38., center, &marker, 13., color);
            p.circle_stroke(point(x, 64.), 15., Stroke::new(1., color));
        }
        planet(&p, point(x, 64.), i);
        let name = if width < 350. {
            body.name.get(..3).unwrap_or(body.name)
        } else {
            body.name
        };
        label(
            x,
            90.,
            center,
            name,
            if step < 46. { 12. } else { 14. },
            if first.is_some() { color } else { TEXT },
        );
    }
    p.line_segment(
        [point(12., 106.), point(width - 12., 106.)],
        Stroke::new(1., RULE),
    );

    // Keep the nearest ship in view unless the pilot points to another group.
    let peer = crew
        .iter()
        .filter(|(k, ..)| *k != id)
        .min_by_key(|(_, r, ..)| {
            (
                hover != Some(r.body),
                me.and_then(|m| metres(m, r)).map_or(u64::MAX, f64::to_bits),
            )
        });
    let own = crew.iter().find(|(k, ..)| *k == id);
    for (i, &(k, r, role, _, body)) in own.into_iter().chain(peer).enumerate() {
        let y = 121. + i as f32 * 24.;
        let color = if k == id { GOLD } else { CYAN };
        let seat = if k == id { "本舰" } else { "友舰" };
        label(
            12.,
            y,
            left,
            &format!("{seat}  {k:02}    {role}    {body}  ·  {}", activity(r)),
            14.,
            color,
        );
        let detail = if k != id {
            range(me, r)
        } else {
            match tab {
                1 => format!("累计扫描 {} 次", r.scans),
                3 => format!(
                    "对接范围内  {} 艘",
                    crew.iter()
                        .filter(|(other, b, ..)| *other != id && r.near(**b))
                        .count()
                ),
                _ if crew.len() > 1 => "悬停查看各舰".to_owned(),
                _ => "O  打开通信".to_owned(),
            }
        };
        if width >= 365. {
            label(width - 12., y, right, &detail, 13., TEXT);
        }
    }
    if let Some(i) = hover.filter(|&i| crew.iter().any(|(_, r, ..)| r.body == i)) {
        response.on_hover_ui(|ui| {
            ui.colored_label(CYAN, BODIES[i].name);
            for &(k, r, role, name, _) in crew.iter().filter(|(_, r, ..)| r.body == i) {
                let info = if k == id {
                    "本舰".to_owned()
                } else {
                    range(me, r)
                };
                ui.label(format!(
                    "{k:02}   {name}    {role} · {}    {info}",
                    activity(r)
                ));
            }
        });
    }
}
