//! The cyan A marker is the first sample. Keep the amber ladder bearing intact.
use super::*;
use missions::BASELINE;

// Same horizontal chord as the field log, even if the two boots are at
// different elevations. The compass is relative to the walker's heading.
fn measure(eye: Position, first: Position) -> (f64, egui::Vec2) {
    let metres = eye.up.distance(first.up) * eye.radius();
    let v = Quat::from_rotation_y(-eye.yaw) * eye.offset(first.world()).as_vec3();
    (metres, vec2(v.x, v.z).normalized())
}

fn scale(view: Box2) -> f32 {
    (view.width() / 820.)
        .min(view.height() / 475.)
        .min((view.width() / 1440.).clamp(1., 1.34))
}

// Above the optional key strip and between the two banks of EVA instruments.
fn strip(view: Box2, s: f32) -> Box2 {
    let inset = (view.width() * 0.019).clamp(14. * s, 32. * s);
    Box2::from_center_size(
        Pos2::new(view.center().x, view.bottom() - inset - 59. * s),
        vec2(208., 46.) * s,
    )
}

pub(super) fn draw(
    ctx: &egui::Context,
    viewport: Box2,
    log: &Journal,
    f: &Flight,
    camera: Option<(&Camera, &GlobalTransform)>,
) {
    if f.boarding.busy() {
        return;
    }
    let Some((first, tracked)) = missions::field_marker(log) else {
        return;
    };
    let eye = log.eye();
    let (metres, bearing) = measure(eye, first);
    let s = scale(viewport);
    let p = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Middle,
        egui::Id::new("sol.transect"),
    ));

    // A short survey staff on nearby ground. For distant samples use just
    // the dial, so the staff cannot float over a far mountain or the horizon.
    if (0.75..=2. * BASELINE).contains(&metres)
        && let Some((camera, transform)) = camera
        && let Some(ndc) = camera.world_to_ndc(transform, eye.offset(first.world()).as_vec3())
        && ndc.is_finite()
        && (0.0..=1.).contains(&ndc.z)
    {
        let pin = viewport.center() + viewport.size() * vec2(ndc.x, -ndc.y) * 0.5;
        let safe = viewport.shrink2(vec2(26., 115.) * s);
        let tag = pin - vec2(0., if tracked { 28. } else { 18. }) * s;
        // Leave space above for the mission, radio and transient notices.
        let top = if tag.x < viewport.left() + 285. * s || tag.x > viewport.right() - 335. * s {
            275.
        } else {
            165.
        };
        if safe.contains(pin) && tag.y > viewport.top() + top * s {
            let r = if tracked { 10. } else { 8. };
            p.line_segment([pin, tag], Stroke::new(3., pane(198)));
            p.line_segment([pin, tag], Stroke::new(1., SKY));
            p.circle_filled(pin, 3.5 * s, DARK);
            p.circle_filled(pin, 2. * s, SKY);
            p.circle_filled(tag, r * s, pane(219));
            p.circle_stroke(tag, r * s, Stroke::new(1., SKY));
            p.text(tag, CENTER, "A", FontId::monospace((r + 3.) * s), SKY);
        }
    }
    if !tracked {
        return;
    }
    let panel = strip(viewport, s);
    let d = Deck {
        p,
        origin: panel.min,
        s,
    };
    d.fill([0., 0., 208., 46.], pane(218));
    let dial = d.pos(22., 23.);
    d.p.circle_stroke(dial, 12. * s, Stroke::new(1., RULE));
    d.mono(22., 23., CENTER, 13., SKY, "A");
    if metres > 0.5 {
        let tip = dial + bearing * (15. * s);
        let side = bearing.rot90() * (3.5 * s);
        let back = tip - bearing * (5. * s);
        d.p.add(egui::Shape::convex_polygon(
            vec![tip, back - side, back + side],
            SKY,
            Stroke::NONE,
        ));
    }

    // Do not round 59.96 m up to a nominally complete 60.0 m.
    let ready = metres >= BASELINE;
    let color = if ready { AMBER } else { SKY };
    let hint = if !ready {
        format!("再远离 {} m", (BASELINE - metres).ceil())
    } else if f.scan >= 1. {
        "松开 R 再按住".to_owned()
    } else {
        "按住 R 取样".to_owned()
    };
    d.mono(
        46.,
        16.,
        LEFT,
        14.,
        TEXT,
        distance((metres * 10.).floor() / 10.),
    );
    d.text(197., 16., RIGHT, 13., color, hint);
    d.fill([46., 32., 150., 2.], RULE);
    let progress = (metres / BASELINE).min(1.) as f32;
    d.fill([46., 32., 150. * progress, 2.], color);
    for tick in 0..=6 {
        let x = 46. + 25. * tick as f32;
        d.fill(
            [x, 29., 1., 8.],
            if tick as f32 <= progress * 6. {
                color
            } else {
                RULE
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ground_distance_and_compass_ignore_height_and_cross_the_date_line() {
        let mut eye = Position::anchor(4);
        eye.up = nav::normal(0., 179.9998);
        eye.east = nav::east(eye.up);
        eye.altitude = 0.;
        let mut first = eye;
        first.advance(DVec3::new(59.99, 800., 0.));
        let (span, right) = measure(eye, first);
        assert!((span - 59.99).abs() < 1e-5 && span < BASELINE);
        assert!((right - vec2(1., 0.)).length() < 1e-5);
        eye.yaw = -TAU / 4.;
        let (_, ahead) = measure(eye, first);
        assert!((ahead - vec2(0., -1.)).length() < 1e-5);
        assert_eq!(measure(eye, eye), (0., egui::Vec2::ZERO));
    }

    #[test]
    fn readout_clears_eva_controls_and_key_strip() {
        for (w, h) in [(640., 480.), (1280., 720.), (1080., 1920.), (3440., 1440.)] {
            let view = Box2::from_min_size(Pos2::new(30., 50.), vec2(w, h));
            let s = scale(view);
            let inset = (w * 0.019).clamp(14. * s, 32. * s);
            let r = strip(view, s);
            assert!(r.left() > view.left() + inset + 278. * s);
            assert!(r.right() < view.right() - inset - 210. * s);
            assert!(r.bottom() < view.bottom() - inset - 29. * s);
        }
    }
}
