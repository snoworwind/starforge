//! Orthographic globe using the flight frame and the planet's GPU texture.
//! The view keeps north up, even after dragging across the date line.
use super::*;
use bevy::math::DVec3;
use std::sync::{Arc, OnceLock};

struct Scan {
    centre: DVec3,
    scale: f32,
    marks: Arc<OnceLock<Vec<(DVec3, Ink)>>>,
}
const CLEAR: Ink = Ink::from_rgb(90, 243, 167);
const BLOCKED: Ink = Ink::from_rgb(253, 92, 98);

fn assess(body: usize, n: DVec3, variant: usize) -> (Ink, &'static str) {
    if !nav::landable(body) {
        return (BLOCKED, "无固体表面");
    }
    let point = Position {
        up: n,
        east: nav::east(n),
        altitude: terrain::height(body, n),
        yaw: 0.,
        pitch: 0.,
        ..Position::anchor(body)
    };
    if terrain::is_water(point) {
        return (BLOCKED, "水域，禁止着陆");
    }
    if let Some(warning) = terrain::approach_hazard(point, variant) {
        return (AMBER, warning);
    }
    (CLEAR, "支脚、坡度与净空初检通过")
}

#[derive(Default)]
pub(in crate::voyage) struct Globe {
    pub(in crate::voyage) remote: Option<usize>,
    selected: Option<(f64, f64)>,
    verdict: Option<(Ink, &'static str)>,
    risks: bool,
    scan: Option<Scan>,
    focus: Option<(f64, f64)>,
    scale: f32,
}

impl Globe {
    pub(super) fn at(id: usize, site: sites::Site) -> Self {
        let point = Some((site.lat, site.lon));
        Self {
            remote: Some(id),
            focus: point,
            selected: point,
            ..default()
        }
    }

    fn preview(
        &mut self,
        p: &Painter,
        frame: &Frame,
        c: Pos2,
        radius: f32,
        s: f32,
        body: usize,
        variant: usize,
    ) {
        let scale = self.scale.max(1.);
        if self.scan.as_ref().is_none_or(|q| {
            q.marks.get().is_some()
                && (q.centre.distance(frame.front) * scale as f64 > 0.12
                    || (q.scale - scale).abs() > 0.1 * scale)
        }) {
            let centre = frame.front;
            let plane = Frame::new(lat_lon(centre));
            self.scan = Some(Scan {
                centre,
                scale,
                marks: afcs::compute(move || {
                    let mut markers = Vec::new();
                    for j in -5..=5 {
                        for i in -10..=10 {
                            let q = vec2(i as f32, j as f32) * 0.18 / scale;
                            if let Some(n) = plane.pick(q) {
                                let normal = n.normalize();
                                markers.push((normal, assess(body, normal, variant).0));
                            }
                        }
                    }
                    markers
                }),
            });
        }
        if let Some(data) = self.scan.as_ref().and_then(|q| q.marks.get()) {
            for &(n, ink) in data {
                if n.dot(frame.front) > 0. {
                    let a = c + frame.project(n) * radius;
                    p.circle_filled(a, 3.5 * s, DARK);
                    p.circle_filled(a, 2.5 * s, ink);
                }
            }
        }
    }

    fn drag(&mut self, center: (f64, f64), delta: egui::Vec2) {
        let lat = (center.0 + f64::from(delta.y).to_degrees()).clamp(-90., 90.);
        let lon =
            center.1 - f64::from(delta.x).to_degrees() / center.0.to_radians().cos().max(0.28);
        self.focus = Some((lat, (lon + 180.).rem_euclid(360.) - 180.));
    }

    fn zoom(&mut self, frame: &Frame, cursor: egui::Vec2, factor: f32) {
        let old = self.scale.max(1.);
        self.scale = (old * factor).clamp(1., 16.);
        // Bring the selected patch toward the centre by exactly the
        // change of angular distance caused by orthographic magnification.
        let r = f64::from(cursor.length());
        if r > 1e-6 && r <= 1. && self.scale > old {
            let before = r.asin();
            let after = (r * f64::from(old / self.scale)).asin();
            let axis = frame.east * f64::from(cursor.x) - frame.north * f64::from(cursor.y);
            self.focus = Some(lat_lon(
                frame.front * (before - after).cos() + axis.normalize() * (before - after).sin(),
            ));
        }
    }
}

/// Use the identical seam and visible-hemisphere test in the inertial plot.
/// The inverse camera rotation expresses the screen axes in body coordinates.
pub(super) fn orbital_globe(
    p: &Painter,
    c: Pos2,
    radius: f32,
    texture: egui::TextureId,
    tint: Ink,
    view_to_body: bevy::math::DQuat,
) {
    Frame {
        front: view_to_body * DVec3::Z,
        east: view_to_body * DVec3::X,
        north: view_to_body * DVec3::Y,
    }
    .paint(
        p,
        Box2::from_center_size(c, vec2(2. * radius, 2. * radius)),
        radius,
        texture,
        tint,
    );
}

struct Frame {
    front: DVec3,
    east: DVec3,
    north: DVec3,
}

impl Frame {
    fn new((lat, lon): (f64, f64)) -> Self {
        let front = nav::normal(lat, lon);
        let east = nav::east(nav::normal(0., lon));
        Self {
            front,
            east,
            north: front.cross(east),
        }
    }
    fn project(&self, n: DVec3) -> egui::Vec2 {
        vec2(n.dot(self.east) as f32, -n.dot(self.north) as f32)
    }
    fn pick(&self, q: egui::Vec2) -> Option<DVec3> {
        let z = 1. - q.length_sq();
        (z >= 0.).then(|| {
            self.east * f64::from(q.x) - self.north * f64::from(q.y)
                + self.front * f64::from(z.sqrt())
        })
    }

    fn paint(&self, p: &Painter, rect: Box2, radius: f32, texture: egui::TextureId, tint: Ink) {
        let c = rect.center();
        for i in 1..=9 {
            p.circle_stroke(
                c,
                radius + i as f32 * 0.006 * radius,
                Stroke::new(0.008 * radius, tint.gamma_multiply(0.24 / (i as f32))),
            );
        }
        // Split vertices on both sides of the UV seam. The orthographic
        // projection has no perspective distortion within a triangle.
        let mut mesh = egui::Mesh::with_texture(texture);
        const N: usize = 160;
        let mut depth = vec![0f32; (N + 1) * (N / 2 + 1)];
        let meridians: Vec<_> = (0..=N)
            .map(|x| nav::normal(0., 360. * x as f64 / N as f64 - 180.))
            .collect();
        for y in 0..=N / 2 {
            let v = 2. * y as f64 / N as f64;
            let (h, w) = (std::f64::consts::PI * (0.5 - v)).sin_cos();
            for (x, &meridian) in meridians.iter().enumerate() {
                let n = meridian * w + DVec3::Y * h;
                let i = y * (N + 1) + x;
                let z = n.dot(self.front) as f32;
                depth[i] = z;
                let q = self.project(n);
                let light = (0.87 * z - 0.36 * q.x - 0.32 * q.y).clamp(0., 1.);
                let rim = (1. - z.max(0.)).powi(3);
                let key = 0.41 + 0.59 * light.sqrt();
                let ink = Ink::from_rgb(
                    (246. * key) as u8,
                    (252. * key + 46. * rim) as u8,
                    (255. * key + 103. * rim) as u8,
                );
                mesh.vertices.push(egui::epaint::Vertex {
                    pos: c + q * radius,
                    uv: egui::pos2(x as f32 / N as f32, v as f32),
                    color: ink,
                });
                if x == 0 || y == 0 {
                    continue;
                }
                let a = i - N - 2;
                // A partially visible strip reaches the outline without
                // drawing triangles from the far side over the near side.
                for tri in [[a, a + 1, i], [a, i, i - 1]] {
                    if depth[tri[0]] + depth[tri[1]] + depth[tri[2]] > 0. {
                        mesh.indices.extend(tri.map(|j| j as u32));
                    }
                }
            }
        }
        p.add(egui::Shape::mesh(mesh));
        p.circle_stroke(c, radius, Stroke::new(1.4, tint));
    }
}

pub(super) fn draw(
    ui: &mut Ui,
    d: &Deck,
    log: &Journal,
    f: &mut Flight,
    texture: Option<egui::TextureId>,
    variant: usize,
) {
    let world = f.globe.remote.unwrap_or_else(|| log.eye().body);
    let remote = world != log.eye().body;
    let eye = if remote {
        Position::anchor(world)
    } else {
        log.eye()
    };
    let (lat, lon) = lat_lon(eye.up);
    let body = &BODIES[eye.body];
    let heading = eye.heading();
    d.text(
        26.,
        40.,
        LEFT,
        24.,
        TEXT,
        format!("{}   /   星球地图", body.name),
    );
    d.mono(
        342.,
        41.,
        LEFT,
        14.,
        SKY,
        format!(
            "{}   /   {}   /   {:02}",
            nav::system_name(eye.body),
            body.code,
            eye.body + 1
        ),
    );
    if d.button(ui, [742., 21., 155., 37.], "恒星系星图   M", false, true) {
        f.action = Some(Action::Chart);
    }
    if d.button(ui, [915., 21., 115., 37.], "关闭   Esc", false, true) {
        f.action = Some(Action::Resume);
    }
    d.rule(26., 70., 1004.);
    let rect = d.area([26., 82., 764., 403.]);
    let p = d.p.with_clip_rect(rect);
    p.rect_filled(rect, 3, Ink::from_rgb(3, 10, 20));
    let c = rect.center();
    let response = ui.interact(
        rect,
        ui.make_persistent_id("planet_globe"),
        egui::Sense::click_and_drag(),
    );
    let globe = &mut f.globe;
    let home = (lat, lon);
    let start = globe.focus.unwrap_or(home);
    let base = rect.height() * 0.462;
    let old_radius = base * globe.scale.max(1.);
    let pointer = ui.ctx().pointer_hover_pos().filter(|q| rect.contains(*q));
    if response.dragged() {
        globe.drag(start, response.drag_delta() / old_radius);
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    } else if let Some(q) = pointer {
        let cursor = (q - c) / old_radius;
        if cursor.length_sq() <= 1. {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
        }
        let delta = ui.input(|i| i.smooth_scroll_delta.y);
        if delta != 0. {
            globe.zoom(&Frame::new(start), cursor, (delta * 0.004).exp());
        }
    }
    let frame = Frame::new(globe.focus.unwrap_or(home));
    let radius = base * globe.scale.max(1.);
    if let Some(id) = texture {
        frame.paint(&p, rect, radius, id, PLANETS[eye.body]);
    } else {
        d.text(408., 180., CENTER, 16., SOFT, "正在载入星球底图");
    }
    let hover_point = pointer.and_then(|q| frame.pick((q - c) / radius));
    let here = c + frame.project(eye.up) * radius;
    if globe.risks && nav::landable(world) {
        globe.preview(&p, &frame, c, radius, d.s, world, variant);
    }
    let visible = !remote && eye.up.dot(frame.front) > 0. && rect.contains(here);
    let mut nearest = None;
    let mut hover = None;

    for i in 0..sites::count(eye.body) {
        let site = sites::get(eye.body, i);
        let dist = eye.up.angle_between(nav::normal(site.lat, site.lon)) * eye.radius();
        if nearest.is_none_or(|(_, old)| dist < old) {
            nearest = Some((site.label, dist));
        }
        let n = nav::normal(site.lat, site.lon);
        if n.dot(frame.front) <= 0. {
            continue;
        }
        let at = c + frame.project(n) * radius;
        if !rect.contains(at) {
            continue;
        }
        if pointer.is_some_and(|q| q.distance(at) < 10. * d.s) {
            hover = Some(site);
        }
        if !visible || at.distance(here) > 13. * d.s {
            p.circle_filled(at, 4.2 * d.s, DARK);
            p.circle_stroke(at, 3.3 * d.s, Stroke::new(1.6 * d.s, AMBER));
        }
    }
    let camp = log
        .ops
        .camps
        .iter()
        .find(|s| s.body == world && s.up.dot(frame.front) > 0.)
        .filter(|s| {
            let at = c + frame.project(s.up) * radius;
            if !rect.contains(at) {
                return false;
            }
            p.circle_stroke(at, 10. * d.s, Stroke::new(2. * d.s, SKY));
            p.text(
                at + vec2(0., 24. * d.s),
                CENTER,
                "私人营地",
                FontId::proportional(14. * d.s),
                SKY,
            );
            pointer.is_some_and(|q| q.distance(at) < 12. * d.s)
        });
    if response.double_clicked() {
        *globe = Globe::default();
    } else if response.clicked() {
        if let Some(mark) = camp {
            globe.focus = Some(lat_lon(mark.up));
            globe.scale = globe.scale.max(2.);
        } else if let Some(site) = hover {
            globe.focus = Some((site.lat, site.lon));
            globe.scale = globe.scale.max(2.);
        } else if let Some(n) = hover_point {
            globe.focus = Some(lat_lon(n));
        }
        if camp.is_some() || hover_point.is_some() || hover.is_some() {
            globe.selected = globe.focus;
            globe.verdict = None;
        }
    }
    if visible {
        // Keep the complete marker visible even at either pole.
        let mark = egui::pos2(
            here.x,
            here.y
                .clamp(rect.top() + 18. * d.s, rect.bottom() - 18. * d.s),
        );
        p.line_segment([here, mark], Stroke::new(2. * d.s, SKY));
        p.circle_filled(mark, 16. * d.s, pane(227));
        p.circle_stroke(mark, 15. * d.s, Stroke::new(1.6 * d.s, SKY));
        let a = heading.to_radians() as f32;
        let east = nav::east(eye.up);
        let forward = east * f64::from(a.sin()) + eye.up.cross(east) * f64::from(a.cos());
        let dir = frame.project(forward).normalized() * d.s;
        let right = vec2(-dir.y, dir.x);
        p.add(egui::Shape::convex_polygon(
            vec![
                mark + dir * 11.,
                mark - dir * 7. + right * 7.,
                mark - dir * 7. - right * 7.,
            ],
            SKY,
            Stroke::NONE,
        ));
        let side = if mark.x + 112. * d.s > rect.right() {
            -1.
        } else {
            1.
        };
        let tag = Box2::from_center_size(mark + vec2(side * 66. * d.s, 0.), vec2(86., 26.) * d.s);
        p.rect_filled(tag, 3, pane(239));
        p.text(
            tag.center(),
            CENTER,
            "你在这里",
            FontId::proportional(14. * d.s),
            SKY,
        );
    } else if !remote {
        d.text(41., 105., LEFT, 14., SKY, "玩家位于视野外");
    }
    if d.button(ui, [813., 501., 217., 44.], "回到我的位置", true, true) {
        *globe = Globe::default();
    }
    d.glass([810., 92., 220., 382.], SKY);
    let spot = globe.selected.unwrap_or((lat, lon));
    let point = nav::normal(spot.0, spot.1);
    let same = nav::system(log.ship.body) == nav::system(world);
    let available = same && log.walker.is_none() && f.course.is_none();
    d.text(
        824.,
        116.,
        LEFT,
        15.,
        SKY,
        if globe.selected.is_some() {
            "选定航点"
        } else if remote {
            "目标天体"
        } else if log.mode == Mode::Walk {
            "步行位置"
        } else {
            "飞船地表投影"
        },
    );
    d.mono(
        824.,
        142.,
        LEFT,
        12.5,
        TEXT,
        coordinate_pair(spot.0, spot.1, 4),
    );
    d.rule(824., 159., 192.);
    if globe.selected.is_some() || remote {
        let (ink, msg) = *globe
            .verdict
            .get_or_insert_with(|| assess(world, point, variant));
        if point.dot(frame.front) > 0. {
            let at = c + frame.project(point) * radius;
            p.circle_stroke(at, 20. * d.s, Stroke::new(1.6 * d.s, ink));
            for k in 0..4 {
                let v = egui::Vec2::angled(k as f32 * TAU / 4.) * d.s;
                p.line_segment([at + v * 15., at + v * 26.], Stroke::new(2. * d.s, ink));
            }
        }
        d.text(
            824.,
            182.,
            LEFT,
            14.,
            ink,
            format!("落点初检    /   {:.1}×", globe.scale.max(1.)),
        );
        d.paragraph(824., 202., 193., 13., msg);
        d.text(824., 268., LEFT, 12.5, SOFT, "落点会在进近阶段重新检查");
    } else {
        d.text(
            824.,
            181.,
            LEFT,
            14.,
            SOFT,
            format!(
                "航向 {:03}°    /    {:.1}×",
                heading.round() as u32 % 360,
                globe.scale.max(1.)
            ),
        );
        d.text(
            824.,
            211.,
            LEFT,
            14.,
            SOFT,
            format!("基准高度    {}", afcs::radius(eye.altitude)),
        );
        if let Some((name, dist)) = nearest {
            d.text(824., 241., LEFT, 14., AMBER, format!("最近  {name}"));
            d.mono(824., 266., LEFT, 13., TEXT, afcs::radius(dist));
        }
    }
    if d.button(
        ui,
        [824., 291., 192., 30.],
        "着陆风险图层",
        globe.risks,
        nav::landable(world),
    ) {
        globe.risks = !globe.risks;
    }
    if globe.risks {
        for (i, (label, ink)) in [("可用", CLEAR), ("风险", AMBER), ("禁降", BLOCKED)]
            .into_iter()
            .enumerate()
        {
            d.text(
                825. + i as f32 * 65.,
                339.,
                LEFT,
                12.,
                ink,
                format!("● {label}"),
            );
        }
    } else {
        d.text(
            824.,
            339.,
            LEFT,
            12.,
            SOFT,
            if !same {
                "跨星系请先跃迁"
            } else if available {
                "单击球面选点"
            } else {
                "请返回驾驶座并结束跃迁"
            },
        );
    }
    let mut request = None;
    for (i, label) in ["自动驾驶至此", "在此着陆"].into_iter().enumerate() {
        let land = i == 1;
        let allowed = available
            && (!land
                || (nav::landable(world) && globe.verdict.is_none_or(|(ink, _)| ink != BLOCKED)));
        if d.button(
            ui,
            [824., 365. + i as f32 * 48., 192., 39.],
            label,
            land,
            allowed,
        ) {
            request = Some(dynamics::Command::Go {
                body: world,
                lat: spot.0,
                lon: spot.1,
                land,
                hover: true,
            });
        }
    }
    d.text(26., 503., LEFT, 14., SKY, "▲  当前位置与朝向");
    d.text(195., 503., LEFT, 14., AMBER, "○  地标");
    d.text(
        301.,
        503.,
        LEFT,
        14.,
        SOFT,
        "拖动旋转   /   滚轮缩放   /   单击聚焦",
    );
    if let Some(n) = hover_point {
        let (y, x) = lat_lon(n);
        d.text(
            26.,
            541.,
            LEFT,
            14.,
            TEXT,
            format!(
                "{}    {}",
                hover.map_or("光标", |s| s.label),
                coordinate_pair(y, x, 3)
            ),
        );
    } else {
        d.text(26., 541., LEFT, 14., SOFT, "双击复位    /    T  返回");
    }
    for (i, z) in [1., 2., 4., 8., 16.].into_iter().enumerate() {
        if d.button(
            ui,
            [477. + 64. * i as f32, 522., 57., 34.],
            &format!("{z}×"),
            (globe.scale.max(1.) - z).abs() < 0.01,
            true,
        ) {
            globe.scale = z;
        }
    }
    if let Some(cmd) = request {
        f.target = world;
        f.chart_preview = None;
        afcs::launch(f, cmd);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn near_side_roundtrips_across_poles_and_date_line() {
        for lat in [-90., -75., 0., 42.297, 90.] {
            let view = Frame::new((lat, 179.9));
            let n = nav::normal(lat, -179.9);
            let q = view.project(n);
            assert!(q.length() < 0.004);
            assert!(view.pick(q).unwrap().distance(n) < 1e-6);
            assert!(view.pick(vec2(1., 1.)).is_none());
            assert!(view.front.dot(-n) < 0.);
        }
    }
    #[test]
    fn drag_wraps_and_zoom_moves_toward_cursor() {
        let mut globe = Globe::default();
        globe.drag((0., 179.), vec2(-0.25, 2.));
        let (lat, lon) = globe.focus.unwrap();
        assert_eq!(lat, 90.);
        assert!((-180. ..-150.).contains(&lon));
        let frame = Frame::new((0., 0.));
        let q = vec2(0.54, 0.);
        globe.zoom(&frame, q, 2.);
        let zoomed = Frame::new(globe.focus.unwrap());
        assert!((zoomed.project(frame.pick(q).unwrap()) * 2. - q).length() < 1e-5);
        globe.zoom(&zoomed, vec2(0., 0.), 100.);
        assert_eq!(globe.scale, 16.);
        globe.zoom(&zoomed, q, 0.001);
        assert_eq!(globe.scale, 1.);
    }
}
