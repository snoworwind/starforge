//! Linear, orthographic orbital plotting. The camera works on differences
//! in metres in the selected translating frame, before scaling to f32 pixels.
//! Prediction snapshots are isolated from the live simulation.
use super::*;
use afcs::{adjust, compute, radius, seconds, speed};
use bevy::math::DQuat;
use dynamics::Command;
use orbital::{Maneuver, Node, State};
use std::f64::consts::FRAC_PI_2;
use std::sync::{Arc, OnceLock};

#[derive(Clone, Copy, PartialEq, Default)]
enum Layer {
    #[default]
    Local,
    Planet,
    Star,
}
#[derive(Clone, Copy, PartialEq)]
struct Key {
    body: usize,
    target: usize,
    layer: Layer,
    span: f64,
}

impl Key {
    fn centre(self) -> Option<usize> {
        match self.layer {
            Layer::Local => Some(self.body),
            Layer::Planet => Some(nav::parent(self.body).unwrap_or(self.body)),
            Layer::Star => None,
        }
    }
    fn planet(self, id: usize, t: f64) -> DVec3 {
        if self.centre() == Some(id) {
            return DVec3::ZERO;
        }
        solar_position(id, t) - self.centre().map_or(DVec3::ZERO, |b| solar_position(b, t))
    }
    fn point(self, s: State, t: f64) -> DVec3 {
        self.planet(s.body, t) + s.r
    }
}
struct Trace {
    arc: Vec<(f64, DVec3)>,
    impact: Option<(f64, DVec3)>,
    closest: Option<(f64, f64, DVec3)>,
}
struct Plot {
    key: Key,
    epoch: f64,
    nodes: Vec<Node>,
    coast: Trace,
    burned: Option<Trace>,
    tracks: Vec<(usize, Vec<DVec3>)>,
    span: f64,
    // Position vectors of the osculating two-body apsides.
    apsides: Option<(DVec3, Option<DVec3>)>,
}
fn forecast(key: Key, s: State, t: f64, nodes: Vec<Node>) -> Plot {
    let host = key.centre();
    let body = key.body;
    let e: orbital::Elements = s.elements();
    let hz = key.span;
    let trace = |queue: &[Node]| {
        let prediction: orbital::Prediction = orbital::predict(s, t, hz, key.target, queue);
        let closest = prediction
            .closest
            .filter(|_| body != key.target)
            .map(|(time, dist)| {
                let closest = prediction
                    .samples
                    .iter()
                    .min_by(|a, b| (a.0 - time).abs().total_cmp(&(b.0 - time).abs()));
                let point = closest.map_or(DVec3::ZERO, |(t, st)| key.point(*st, *t));
                (time, dist, point)
            });
        Trace {
            arc: prediction
                .samples
                .iter()
                .map(|(t, s)| (*t, key.point(*s, *t)))
                .collect(),
            impact: prediction.impact.map(|(t, s)| (t, key.point(s, t))),
            closest,
        }
    };
    let coast = trace(&[]);
    let burned = (!nodes.is_empty()).then(|| trace(&nodes));
    let mut tracks = Vec::new();
    for id in 0..BODIES.len() {
        if nav::system(id) != nav::system(body) || host == Some(id) {
            continue;
        }
        if nav::parent(id) != host && id != key.target && id != key.body {
            continue;
        }
        let parent = nav::parent(id);
        // A moon's orbital path is translated to its primary's present
        // position in overview mode. The vessel's trajectory is time tagged.
        let centre = parent.map_or_else(
            || -host.map_or(DVec3::ZERO, |b| solar_position(b, t)),
            |p| key.planet(p, t),
        );
        let path = (0..=100)
            .map(|i| {
                let at = t + 86400. * nav::period_days(id) * i as f64 / 100.;
                centre + solar_position(id, at)
                    - parent.map_or(DVec3::ZERO, |p| solar_position(p, at))
            })
            .collect::<Vec<_>>();
        tracks.push((id, path));
    }
    let mut span = s.r.length().max(BODIES[body].radius * 1.15);
    if key.layer != Layer::Local {
        for (_, path) in &tracks {
            for p in path {
                span = span.max(p.length());
            }
        }
    } else if e.apo.is_finite() {
        span = span.max(e.apo.min(span * 6.));
    }
    let normal = s.r.cross(s.v);
    let evec = s.v.cross(normal) / orbital::mu(body) - s.r.normalize_or_zero();
    let apsides = if e.ecc > 0.00001 {
        let ray = evec.normalize_or_zero();
        let c = key.planet(body, t);
        Some((c + ray * e.peri, e.apo.is_finite().then(|| c - ray * e.apo)))
    } else {
        None
    };
    Plot {
        key,
        epoch: t,
        nodes,
        coast,
        burned,
        tracks,
        span,
        apsides,
    }
}

pub(super) struct Map {
    layer: Layer,
    last_body: Option<usize>,
    yaw: f64,
    pitch: f64,
    zoom: f64,
    focus: Option<usize>,
    pan: egui::Vec2,
    snapshot: Option<Arc<OnceLock<Plot>>>,
    active: Option<Arc<OnceLock<Plot>>>,
    editor: Editor,
    span: f64,
    drag_node: bool,
    moved_queue_node: bool,
    show_soi: bool,
}
impl Default for Map {
    fn default() -> Self {
        Self {
            layer: Layer::Local,
            last_body: None,
            yaw: -0.34,
            pitch: 1.12,
            zoom: 1.,
            focus: None,
            pan: egui::Vec2::ZERO,
            snapshot: None,
            active: None,
            editor: Editor::default(),
            span: 0.,
            drag_node: false,
            moved_queue_node: false,
            show_soi: true,
        }
    }
}
fn equal_nodes(a: &[Node], b: &[Node]) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(a, b)| a.time == b.time && a.dv == b.dv)
}
impl Map {
    pub(super) fn focus_station(&mut self, log: &Journal) {
        self.layer = Layer::Local;
        self.focus = Some(BODIES.len() + 1);
        self.pan = egui::Vec2::ZERO;
        self.last_body = Some(log.sim.state.body);
        self.zoom = 1.;
        let d = dynamics::station(log.sim.state.body, log.utc);
        let normal = d.r.cross(d.v).normalize();
        self.yaw = (-normal.x).atan2(normal.z);
        self.pitch = normal.y.asin();
    }

    fn refresh(&mut self, key: Key, s: State, t: f64, nodes: &[Node]) {
        if let Some(job) = self.active.as_ref() {
            if job.get().is_none() {
                return;
            }
            self.snapshot = self.active.take();
        }
        if let Some(p) = self.snapshot.as_ref().and_then(|j| j.get())
            && p.key.body == key.body
            && p.key.target == key.target
            && p.key.layer == key.layer
            && (p.key.span - key.span).abs() <= 0.01 * key.span
            && equal_nodes(&p.nodes, nodes)
            && (t - p.epoch).abs() < (key.span / 500.).clamp(2., 60.)
        {
            return;
        }
        let pending = nodes.to_vec();
        self.active = Some(compute(move || forecast(key, s, t, pending)));
    }
}

pub(super) fn draw(
    ui: &mut Ui,
    d: &Deck,
    log: &Journal,
    f: &mut Flight,
    map: Option<egui::TextureId>,
) {
    let s = log.sim.state;
    let b = s.body;
    let e: orbital::Elements = s.elements();
    let now = log.utc;
    let a = &mut f.afcs_ui.map;
    // Open close to the orbit normal. A fixed ecliptic camera can collapse
    // an inclined circular orbit to a line through the planet.
    let reset_view = |a: &mut Map| {
        if a.layer == Layer::Local && s.r.cross(s.v).length() > 1. {
            let n = s.axes()[1];
            a.yaw = (-n.x).atan2(n.z);
            a.pitch = n.y.clamp(-1., 1.).asin() * 0.94;
        } else {
            a.yaw = -0.34;
            a.pitch = 1.12;
        }
    };
    if a.last_body.replace(b) != Some(b) {
        reset_view(a);
        a.editor.draft = default();
        a.focus = None;
        a.zoom = 1.;
        a.pan = egui::Vec2::ZERO;
    }
    for (i, (label, layer)) in [
        ("局部轨道", Layer::Local),
        ("行星系", Layer::Planet),
        ("恒星系", Layer::Star),
    ]
    .into_iter()
    .enumerate()
    {
        if d.button(
            ui,
            [24. + 110. * i as f32, 129., 104., 30.],
            label,
            a.layer == layer,
            true,
        ) {
            a.layer = layer;
            reset_view(a);
            a.zoom = 1.;
            a.focus = None;
            a.pan = egui::Vec2::ZERO;
        }
    }
    if d.button(ui, [354., 129., 83., 30.], "本舰", false, true) {
        a.focus = Some(BODIES.len());
        a.pan = egui::Vec2::ZERO;
    }
    if d.button(
        ui,
        [443., 129., 83., 30.],
        "目标",
        false,
        nav::system(f.target) == nav::system(b),
    ) {
        a.focus = Some(f.target);
        a.pan = egui::Vec2::ZERO;
    }
    if d.button(ui, [532., 129., 83., 30.], "引力域", a.show_soi, true) {
        a.show_soi = !a.show_soi;
    }
    if d.button(ui, [621., 129., 95., 30.], "复位", false, true) {
        a.pan = egui::Vec2::ZERO;
        a.focus = None;
        a.zoom = 1.;
        reset_view(a);
    }
    let rect = d.area([24., 167., 692., 348.]);
    let p = d.p.with_clip_rect(rect);
    let c = rect.center();
    p.rect_filled(rect, 3, Ink::from_rgb(4, 11, 19));
    let default_horizon = if e.period.is_finite() {
        (e.period * 1.15).clamp(60., 86400. * 180.)
    } else {
        86400.
    };
    let horizon = if a.span > 0. { a.span } else { default_horizon };
    let key = Key {
        layer: a.layer,
        body: b,
        target: f.target,
        span: horizon,
    };
    let queue = a.editor.queue(log);
    a.refresh(key, s, now, &queue);
    let plot = a
        .snapshot
        .as_ref()
        .and_then(|j| j.get())
        .filter(|p| p.key.body == b && p.key.target == f.target && p.key.layer == key.layer);
    let input = ui.interact(
        rect,
        ui.make_persistent_id("trajectory"),
        egui::Sense::click_and_drag(),
    );
    if input.hovered() {
        let wheel = ui.input(|i| i.smooth_scroll_delta.y);
        a.zoom = (a.zoom * (wheel as f64 * 0.006).exp()).clamp(0.001, 1e7);
    }
    if input.dragged_by(egui::PointerButton::Secondary) {
        a.pan += input.drag_delta() / d.s;
    }
    if let Some(plot) = plot {
        let basis = DQuat::from_rotation_x(a.pitch) * DQuat::from_rotation_y(a.yaw);
        let zoom = 148. * a.zoom / plot.span;
        let ship = key.point(s, now);
        let focus = match a.focus {
            Some(id) if id == BODIES.len() => ship,
            Some(id) if id == BODIES.len() + 1 => key.point(dynamics::station(b, now), now),
            Some(id) if nav::system(id) == nav::system(b) => key.planet(id, now),
            _ => DVec3::ZERO,
        };
        let project = |r: DVec3| {
            let q = basis * (r - focus) * zoom;
            c + (vec2(q.x as f32, -q.y as f32) + a.pan) * d.s
        };
        let path = |v: &[DVec3], color: Ink, width: f32| {
            for pair in v.windows(2) {
                let x = project(pair[0]);
                let y = project(pair[1]);
                if rect.intersects(Box2::from_two_pos(x, y)) {
                    p.line_segment([x, y], Stroke::new(width * d.s, color));
                }
            }
        };
        let labels = std::cell::RefCell::new(Vec::<Box2>::new());
        let mark = |at: DVec3, label: &str, color: Ink, rad: f32| {
            let q = project(at);
            if rect.contains(q) {
                p.circle_filled(q, rad * d.s, color);
                let text =
                    p.layout_no_wrap(label.to_owned(), FontId::proportional(12. * d.s), color);
                let mut occupied = labels.borrow_mut();
                for offset in [-9., 9., -27., 27., -45., 45.] {
                    let pos = q + vec2(8., offset) * d.s - vec2(0., text.size().y * 0.5);
                    let bounds = Box2::from_min_size(pos, text.size()).expand(d.s);
                    if rect.contains_rect(bounds) && !occupied.iter().any(|r| r.intersects(bounds))
                    {
                        occupied.push(bounds);
                        p.galley(pos, text, color);
                        break;
                    }
                }
            }
        };
        let mut objects = Vec::new();
        if key.centre().is_none() {
            mark(DVec3::ZERO, nav::system_name(b), AMBER, 6.);
        }
        for (id, track) in &plot.tracks {
            path(
                track,
                if *id == f.target {
                    Ink::from_rgb(171, 131, 62)
                } else {
                    RULE
                },
                0.85,
            );
            objects.push((*id, key.planet(*id, now)));
        }
        if let Some(id) = key.centre() {
            objects.push((id, DVec3::ZERO));
        }
        for &(id, at) in &objects {
            let q = project(at);
            let rad = (BODIES[id].radius * zoom) as f32;
            if a.show_soi {
                let size = orbital::soi(id, now) * zoom;
                if (5.0..1500.).contains(&size) {
                    p.circle_stroke(
                        q,
                        size as f32 * d.s,
                        Stroke::new(0.9, SKY.gamma_multiply(0.24)),
                    );
                }
            }
            if rad > 8. && rad < 1100. {
                if id == b
                    && let Some(texture) = map
                {
                    atlas::orbital_globe(
                        &p,
                        q,
                        rad * d.s,
                        texture,
                        PLANETS[id],
                        (basis * nav::body_to_inertial(id, now)).inverse(),
                    );
                } else {
                    sphere(&p, q, rad * d.s, id);
                }
            }
            if rad < 350. {
                mark(
                    at,
                    BODIES[id].name,
                    if id == f.target { AMBER } else { PLANETS[id] },
                    if rad > 8. { 0. } else { 3. },
                );
            }
        }
        let trajectory = |tr: &Trace, color: Ink| {
            let coords: Vec<_> = tr.arc.iter().map(|x| x.1).collect();
            path(&coords, color, 1.8);
            if let Some((_, at)) = tr.impact {
                mark(at, "撞击", Ink::from_rgb(255, 96, 89), 5.);
            }
            if let Some((_, _, at)) = tr.closest {
                mark(at, "最近", TEXT, 3.);
            }
        };
        if key.layer == Layer::Star
            && let Some(plan) = log.sim.itinerary.or(f
                .afcs_ui
                .route
                .preview
                .filter(|r| r.from == b && r.to == f.target))
            && nav::system(plan.from) == nav::system(b)
        {
            for (id, points) in orbital::route_arc(plan) {
                let color = if id == plan.to {
                    AMBER
                } else {
                    Ink::from_rgb(183, 157, 252)
                };
                path(&points, color, 2.1);
                if let Some(&arrival) = points.last() {
                    mark(
                        arrival,
                        if id == plan.to {
                            "计划抵达"
                        } else {
                            "引力借力"
                        },
                        color,
                        4.,
                    );
                }
            }
        }
        trajectory(&plot.coast, SKY);
        if let Some(tr) = &plot.burned {
            trajectory(tr, AMBER);
        }
        if let Some((pe, ap)) = plot.apsides {
            mark(pe, "Pe", SKY, 3.);
            if let Some(ap) = ap {
                mark(ap, "Ap", SKY, 3.);
            }
        }
        mark(ship, "本舰", TEXT, 4.);
        if key.layer == Layer::Local {
            let port = dynamics::station(b, now);
            let at = key.point(port, now);
            let centre = key.planet(b, now);
            let tangent = port.v.normalize() * port.r.length();
            let colour = Ink::from_rgb(176, 242, 161);
            for i in 0..96 {
                let point = |j: f64| {
                    let (s, c) = (std::f64::consts::TAU * j / 96.).sin_cos();
                    centre + port.r * c + tangent * s
                };
                path(
                    &[point(i as f64), point(i as f64 + 0.6)],
                    colour.gamma_multiply(0.6),
                    1.,
                );
            }
            mark(at, "空间站", colour, 4.);
        }
        if log.sim.following.is_some()
            && let Some(target) = log
                .sim
                .dock
                .filter(|q| nav::system(q.body) == nav::system(b))
        {
            mark(key.point(target, now), "领航舰", AMBER, 4.);
        }
        let nearest = |mouse: Pos2| {
            plot.coast.arc.iter().min_by(|a, b| {
                project(a.1)
                    .distance(mouse)
                    .total_cmp(&project(b.1).distance(mouse))
            })
        };
        let projected_node = |time: f64| {
            let arc = &plot.burned.as_ref().unwrap_or(&plot.coast).arc;
            if time < now || time > arc.last()?.0 {
                return None;
            }
            let i = arc.partition_point(|(t, _)| *t < time);
            let (before, a) = *arc.get(i.saturating_sub(1))?;
            let (after, b) = *arc.get(i)?;
            Some(a.lerp(
                b,
                ((time - before) / (after - before).max(1e-9)).clamp(0., 1.),
            ))
        };
        let mut markers = Vec::new();
        for (i, burn) in log.sim.nodes.iter().enumerate() {
            if let Some(at) = projected_node(burn.time) {
                mark(at, &format!("N{}", i + 1), AMBER, 4.);
                let q = project(at);
                p.circle_stroke(q, 8. * d.s, Stroke::new(1.4, AMBER));
                markers.push((i, q));
            }
        }
        let node_pos = projected_node(a.editor.draft.time).filter(|_| {
            !a.editor.preset
                && (log.sim.nodes.is_empty() || a.editor.draft.dv.length() > 1e-6 || a.drag_node)
        });
        if let Some(at) = node_pos {
            mark(at, "草稿", AMBER, 4.);
            p.circle_stroke(project(at), 10. * d.s, Stroke::new(1.7, AMBER));
        }
        if let Some(mouse) = input.interact_pointer_pos() {
            let closest = nearest(mouse);
            if input.drag_started() {
                let origin = ui.input(|i| i.pointer.press_origin().unwrap_or(mouse));
                a.moved_queue_node = false;
                let primary = input.drag_started_by(egui::PointerButton::Primary);
                a.drag_node =
                    primary && node_pos.is_some_and(|at| project(at).distance(origin) < 14. * d.s);
                if primary
                    && !a.drag_node
                    && a.editor.draft.dv.length() <= 1e-6
                    && !matches!(log.sim.stage, dynamics::Stage::Nodes)
                    && let Some((i, _)) =
                        markers.iter().find(|(_, q)| q.distance(origin) < 14. * d.s)
                {
                    let mut queue = log.sim.nodes.clone();
                    a.editor.draft = queue.remove(*i);
                    a.editor.preset = false;
                    a.drag_node = true;
                    a.moved_queue_node = true;
                    f.command = Some(Command::Nodes(queue, false));
                }
            }
            if input.double_clicked() {
                a.focus = objects
                    .iter()
                    .find(|(_, v)| project(*v).distance(mouse) < 16. * d.s)
                    .map(|q| q.0);
                a.pan = egui::Vec2::ZERO;
            } else if (input.clicked() || (input.dragged() && a.drag_node))
                && let Some(&(t, r)) = closest
                && (a.drag_node || project(r).distance(mouse) < 12. * d.s)
            {
                a.editor.preset = false;
                a.editor.draft.time = t.max(now + 1.);
            }
        }
        if input.dragged_by(egui::PointerButton::Primary) && !a.drag_node {
            a.yaw += input.drag_delta().x as f64 * 0.007;
            a.pitch = (a.pitch + input.drag_delta().y as f64 * 0.007).clamp(-FRAC_PI_2, FRAC_PI_2);
        }
        if input.drag_stopped() {
            if a.drag_node
                && a.moved_queue_node
                && a.editor.draft.dv.length() > 1e-6
                && a.editor.draft.time >= now
                && log.sim.nodes.len() < 32
                && !matches!(log.sim.stage, dynamics::Stage::Nodes)
            {
                f.command = Some(Command::Nodes(a.editor.queue(log), false));
                a.editor.draft = default();
            }
            a.drag_node = false;
        }
        let tr = plot.burned.as_ref().unwrap_or(&plot.coast);
        if let Some((t, _)) = tr.impact {
            d.text(
                39.,
                187.,
                LEFT,
                14.,
                AMBER,
                format!("预计撞击  T−{}", seconds(t - now)),
            );
        } else if let Some((t, range, _)) = tr.closest {
            d.text(
                39.,
                187.,
                LEFT,
                14.,
                TEXT,
                format!("最近接近   {}   /   {}", seconds(t - now), radius(range)),
            );
            if d.button(
                ui,
                [578., 176., 126., 30.],
                "加速到接近",
                false,
                !f.online && t > now,
            ) {
                f.command = Some(Command::Until(t));
            }
        }
        d.text(
            39.,
            494.,
            LEFT,
            12.,
            SOFT,
            format!(
                "蓝  滑行   /   橙  机动后     预测跨度 {}     {:.2}×",
                seconds(tr.arc.last().map_or(0., |q| q.0 - plot.epoch)),
                a.zoom
            ),
        );
        d.mono(
            701.,
            494.,
            RIGHT,
            12.,
            SKY,
            format!("SOI {}", radius(orbital::soi(b, now))),
        );
    } else {
        d.text(370., 342., CENTER, 15., SOFT, "数值预测中…");
    }
    d.mono(
        25.,
        538.,
        LEFT,
        14.,
        TEXT,
        format!(
            "Ap {}    Pe {}    i {:.2}°    e {:.4}    P {}",
            radius(e.apo - BODIES[b].radius),
            radius(e.peri - BODIES[b].radius),
            e.inclination.to_degrees(),
            e.ecc,
            seconds(e.period)
        ),
    );
    d.text(
        25.,
        566.,
        LEFT,
        13.,
        SOFT,
        "拖动旋转  ·  右拖平移  ·  滚轮缩放  ·  双击天体聚焦  ·  单击蓝线放置节点，拖动调时",
    );
    a.editor
        .draw(ui, d, log, f.target, &mut f.command, &mut a.span);
}

struct Editor {
    draft: Node,
    preset: bool,
    altitude: f64,
    inclination: f64,
    ratio: f64,
    ecc: f64,
    error: Option<&'static str>,
}
impl Default for Editor {
    fn default() -> Self {
        Self {
            draft: default(),
            preset: false,
            altitude: 500.,
            inclination: 28.,
            ratio: 1.5,
            ecc: 0.1,
            error: None,
        }
    }
}
impl Editor {
    fn queue(&self, log: &Journal) -> Vec<Node> {
        let mut nodes = log.sim.nodes.clone();
        if !self.preset && self.draft.dv.length() > 1e-6 && self.draft.time >= log.utc {
            nodes.push(self.draft);
        }
        nodes.sort_by(|a, b| a.time.total_cmp(&b.time));
        nodes
    }

    fn draw(
        &mut self,
        ui: &mut Ui,
        d: &Deck,
        log: &Journal,
        target: usize,
        command: &mut Option<Command>,
        span: &mut f64,
    ) {
        d.glass([732., 129., 428., 447.], SKY);
        for (i, label) in ["机动节点", "机动预设"].into_iter().enumerate() {
            if d.button(
                ui,
                [745. + 120. * i as f32, 142., 114., 31.],
                label,
                self.preset == (i == 1),
                true,
            ) {
                self.preset = i == 1;
                self.error = None;
            }
        }
        if d.button(
            ui,
            [986., 142., 160., 31.],
            match *span as i32 {
                0 => "跨度  自动",
                21600 => "跨度  6 h",
                86400 => "跨度  1 d",
                604800 => "跨度  7 d",
                _ => "跨度  90 d",
            },
            false,
            true,
        ) {
            *span = match *span as i32 {
                0 => 21600.,
                21600 => 86400.,
                86400 => 604800.,
                604800 => 7776000.,
                _ => 0.,
            };
        }
        let nodes = &log.sim.nodes;
        let s = log.sim.state;
        if self.preset {
            adjust(
                ui,
                d,
                [746., 188., 195.],
                "高度 km",
                &mut self.altitude,
                10.,
                0.1,
                1e8,
            );
            adjust(
                ui,
                d,
                [950., 188., 195.],
                "倾角 °",
                &mut self.inclination,
                1.,
                0.,
                180.,
            );
            adjust(
                ui,
                d,
                [746., 228., 195.],
                "周期比",
                &mut self.ratio,
                0.01,
                0.05,
                32.,
            );
            adjust(
                ui,
                d,
                [950., 228., 195.],
                "偏心率",
                &mut self.ecc,
                0.01,
                0.,
                0.99,
            );
            let r = BODIES[s.body].radius;
            let q = r + self.altitude * 1000.;
            let reference = if nav::system(target) == nav::system(s.body) && target != s.body {
                let (p, v) = orbital::center(s.body, log.utc);
                let (t, w) = orbital::center(target, log.utc);
                Some((t - p, w - v))
            } else {
                log.sim
                    .dock
                    .filter(|q| q.body == s.body)
                    .map(|q| (q.r, q.v))
            };
            let (dr, dv) = reference.unwrap_or_default();
            for (i, (name, m)) in [
                ("圆化", Maneuver::Circularize),
                ("改拱点", Maneuver::Apsis(q)),
                (
                    "改倾角",
                    Maneuver::Inclination(self.inclination.to_radians()),
                ),
                ("改偏心率", Maneuver::Eccentricity(self.ecc)),
                ("霍曼转移", Maneuver::Hohmann(q)),
                ("双椭圆", Maneuver::Bielliptic(q, q.max(s.r.length()) * 2.)),
                ("共振轨道", Maneuver::Resonance(self.ratio)),
                ("离轨", Maneuver::Apsis(0.995 * r)),
                ("逃逸", Maneuver::Escape),
                ("匹配平面", Maneuver::Plane(dr.cross(dv))),
                ("匹配速度", Maneuver::Match(dv)),
            ]
            .into_iter()
            .enumerate()
            {
                if d.button(
                    ui,
                    [
                        746. + 135. * (i % 3) as f32,
                        275. + 40. * (i / 3) as f32,
                        128.,
                        33.,
                    ],
                    name,
                    false,
                    !log.ground() && (i < 9 || reference.is_some()),
                ) {
                    let set = orbital::maneuver(s, log.utc, m);
                    if set.is_empty() {
                        self.error = Some("当前轨道不满足所选机动条件");
                    } else {
                        self.error = None;
                        self.draft = default();
                        self.preset = false;
                        *command = Some(Command::Nodes(set, false));
                    }
                }
            }
        } else {
            let mut delay = if self.draft.time <= 0. {
                60.
            } else {
                (self.draft.time - log.utc).max(0.)
            };
            let before = delay;
            adjust(
                ui,
                d,
                [746., 190., 399.],
                "距点火时间   s",
                &mut delay,
                10.,
                0.,
                315576000.,
            );
            if delay != before
                || self.draft.time <= 0.
                || (self.draft.time < log.utc && self.draft.dv.length() < 1e-6)
            {
                self.draft.time = log.utc
                    + if delay == 0. && self.draft.dv.length() < 1e-6 {
                        60.
                    } else {
                        delay
                    };
            }
            for (i, name) in ["顺行  Δv   m/s", "法向  Δv   m/s", "径向  Δv   m/s"]
                .into_iter()
                .enumerate()
            {
                adjust(
                    ui,
                    d,
                    [746., 230. + 40. * i as f32, 399.],
                    name,
                    &mut self.draft.dv[i],
                    1.,
                    -1e7,
                    1e7,
                );
            }
            if d.button(
                ui,
                [746., 353., 126., 32.],
                "加入队列",
                true,
                self.draft.dv.length() > 1e-6 && nodes.len() < 32 && self.draft.time >= log.utc,
            ) {
                self.draft.time = self.draft.time.max(log.utc);
                *command = Some(Command::Nodes(self.queue(log), false));
                self.draft = default();
            }
            if d.button(
                ui,
                [880., 353., 130., 32.],
                "编辑首个",
                false,
                !nodes.is_empty(),
            ) {
                let mut next = nodes.clone();
                self.draft = next.remove(0);
                *command = Some(Command::Nodes(next, false));
            }
            if d.button(ui, [1018., 353., 127., 32.], "清空队列", false, true) {
                self.draft = default();
                *command = Some(Command::Nodes(vec![], false));
            }
            if let Some(n) = nodes.first() {
                d.text(
                    748.,
                    413.,
                    LEFT,
                    14.,
                    TEXT,
                    format!(
                        "下一次点火  T−{}    /   {}",
                        seconds((n.time - log.utc).max(0.)),
                        speed(n.dv.length())
                    ),
                );
            } else {
                d.text(
                    748.,
                    413.,
                    LEFT,
                    14.,
                    SOFT,
                    "数值框可拖动调节，负值代表反向。",
                );
            }
        }
        let dv = nodes.iter().map(|n| n.dv.length()).sum::<f64>();
        let can = !nodes.is_empty() && !log.ground() && dv < log.sim.vehicle.dv();
        d.rule(746., 439., 399.);
        d.text(
            746.,
            462.,
            LEFT,
            14.,
            if dv > log.sim.vehicle.dv() {
                AMBER
            } else {
                SKY
            },
            format!(
                "队列  {}   /   Δv {}   /   余量 {}",
                nodes.len(),
                speed(dv),
                speed(log.sim.vehicle.dv() - dv)
            ),
        );
        if d.button(ui, [746., 484., 194., 39.], "执行首个", false, can) {
            *command = Some(Command::Execute(false));
        }
        if d.button(ui, [950., 484., 194., 39.], "执行全部", true, can) {
            *command = Some(Command::Execute(true));
        }
        d.text(
            746.,
            548.,
            LEFT,
            13.,
            SOFT,
            self.error.unwrap_or(if self.preset {
                "单击预设替换队列；实际点火需再确认。"
            } else if self.draft.time < log.utc && self.draft.dv.length() > 1e-6 {
                "草稿已过期，请调整点火时间。"
            } else {
                "橙线包含草稿；执行仅使用已加入的节点。"
            }),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn node_preview_keeps_original_queue_and_sorts_draft() {
        let mut log = Journal::new(2);
        let mut edit = Editor::default();
        log.sim.nodes.push(Node {
            time: log.utc + 120.,
            dv: DVec3::Y * 5.,
        });
        edit.draft = Node {
            time: log.utc + 50.,
            dv: DVec3::X * 11.,
        };
        let queue = edit.queue(&log);
        assert_eq!(queue.len(), 2);
        assert_eq!(queue[0].time, edit.draft.time);
        assert_eq!(log.sim.nodes.len(), 1);
        edit.preset = true;
        assert_eq!(edit.queue(&log).len(), 1);
    }
}
