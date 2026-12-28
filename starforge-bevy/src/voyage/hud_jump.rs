//! Both the collimated reticle and target use the current camera projection.
// Free look never changes the ship's actual lock cone.
use super::*;

pub(super) fn draw(ctx: &egui::Context, view: Box2, log: &Journal, f: &Flight) -> Box2 {
    if log.walker.is_some() || log.ground() || f.helm.active() {
        return Box2::NOTHING;
    }
    let p = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::new("sol.jump"),
    ));
    let s = (view.height() / 790.).clamp(0.72, 1.45);
    let centre = view.center();
    let label = |pos: Pos2, text: String, ink: Ink| {
        let font = FontId::proportional(15. * s);
        let galley = p.layout_no_wrap(text, font, ink);
        let rect = Box2::from_center_size(pos, galley.size());
        let frame = rect.expand2(vec2(7., 4.) * s);
        p.rect_filled(frame, 3, pane(200));
        p.galley(rect.min, galley, ink);
        frame
    };
    if let Some(Course::Passage { to, .. }) = f.course {
        let t = f.progress;
        let phase = if t < jump::IGNITION {
            "充能  ·  X 取消"
        } else if t < 0.65 {
            "跃迁中"
        } else {
            "退出跃迁"
        };
        let at = centre - vec2(0., view.height() * 0.22);
        label(
            at,
            format!(
                "{}    {}    {:02.0}%",
                BODIES[to.body].name,
                phase,
                t * 100.
            ),
            SKY,
        );
        let a = at + vec2(-100., 20.) * s;
        p.line_segment([a, a + vec2(200., 0.) * s], Stroke::new(2., RULE));
        p.line_segment([a, a + vec2(200. * t, 0.) * s], Stroke::new(2., SKY));
        return Box2::NOTHING;
    }
    if !f.guidance || f.course.is_some() || f.inspecting {
        return Box2::NOTHING;
    }
    let ship = log.ship;
    let target = jump::solve(log, f);
    let (cam, fov) = scene::camera_pose(ship, log.mode, f, f.apron);
    let lens = view.height() * 0.5 / (0.5 * fov.to_radians()).tan();
    let bounds = view.size() * vec2(0.33, 0.30);
    let project = |ray: Vec3| {
        let v = cam.rotation.inverse() * ray;
        let delta = vec2(v.x, -v.y);
        let offset = if delta.length_sq() < 1e-10 && v.z >= 0. {
            vec2(lens * 10., 0.)
        } else {
            delta * (lens / (-v.z).max(0.001))
        };
        let scale = (offset.x.abs() / bounds.x).max(offset.y.abs() / bounds.y);
        (centre + offset / scale.max(1.), scale > 1. || v.z >= 0.)
    };
    let (aim, behind) = project(crate::space::ship_forward(ship.yaw, ship.pitch));
    let (at, edge) = project(target.direction);
    let locked = target.error <= jump::CONE;
    let ink = if locked {
        Ink::from_rgb(123, 255, 180)
    } else if edge {
        AMBER
    } else {
        SKY
    };
    let stroke = Stroke::new(1.65 * s, ink);
    if !behind {
        for v in [vec2(1., 0.), vec2(0., 1.)] {
            p.line_segment(
                [aim - v * 7. * s, aim + v * 7. * s],
                Stroke::new(1.6 * s, TEXT),
            );
        }
    }
    if edge {
        let v = (at - centre).normalized();
        p.add(egui::Shape::convex_polygon(
            vec![
                at + v * 25. * s,
                at + (v * 14. + v.rot90() * 6.) * s,
                at + (v * 14. - v.rot90() * 6.) * s,
            ],
            ink,
            Stroke::NONE,
        ));
    }
    p.add(egui::Shape::closed_line(
        (0..4)
            .map(|i| at + egui::Vec2::angled(i as f32 * TAU / 4.) * 13. * s)
            .collect(),
        stroke,
    ));
    if locked {
        p.circle_stroke(aim, 18. * s, stroke);
    }
    let status = if target.km < 1. {
        "已抵达"
    } else if ship.altitude - terrain::height(ship.body, ship.up) < 1000. {
        "爬升至 1 km"
    } else if locked {
        "锁定   J 跃迁"
    } else if target.bypass {
        "绕行引导"
    } else {
        "对准舰首"
    };
    let dy = if at.y > centre.y + view.height() * 0.18 {
        -36.
    } else {
        36.
    };
    let text = label(
        at + vec2(0., dy * s),
        format!(
            "{}   {}   {:.1}°",
            BODIES[f.target].name,
            status,
            target.error.to_degrees()
        ),
        ink,
    );
    text.union(Box2::from_center_size(at, vec2(52., 52.) * s))
}
