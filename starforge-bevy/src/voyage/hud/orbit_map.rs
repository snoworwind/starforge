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
    drag_axis: Option<(usize, Pos2, f64)>,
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
            drag_axis: None,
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
        a.editor = Editor::default();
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
    a.editor.sync(log);
    let queue = a.editor.queue(log);
    let horizon = if a.span > 0. {
        a.span
    } else {
        // Keep the entire plan visible without re-keying a forecast every tick.
        let end = queue.last().map_or(-60., |n| n.time - now);
        default_horizon.max(((end + 60.) / 3600.).ceil().min(4320.) * 3600.)
    };
    let key = Key {
        layer: a.layer,
        body: b,
        target: f.target,
        span: horizon,
    };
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
    if !ui.input(|i| i.pointer.primary_down()) || Editor::locked(log) {
        a.drag_axis = None;
        a.drag_node = false;
    }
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
        // Interpolate along visible line segments instead of snapping to a
        // forecast sample. Both ballistic and planned traces can be picked.
        let nearest = |mouse: Pos2| {
            plot.burned
                .iter()
                .chain(std::iter::once(&plot.coast))
                .flat_map(|trace| trace.arc.windows(2))
                .filter(|pair| pair[1].0 > now)
                .filter_map(|pair| {
                    let (t0, a) = pair[0];
                    let (t1, b) = pair[1];
                    let p = project(a);
                    let line = project(b) - p;
                    if line.length_sq() < 1e-10 {
                        return None;
                    }
                    let k = ((mouse - p).dot(line) / line.length_sq()).clamp(0., 1.);
                    Some((
                        t0 + (t1 - t0) * f64::from(k),
                        (p + line * k).distance(mouse),
                    ))
                })
                .min_by(|a, b| a.1.total_cmp(&b.1))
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
            if !a.editor.preset && a.editor.selected == Some(i) && a.editor.valid_draft(log) {
                continue;
            }
            let time = if !a.editor.preset
                && a.editor.shift_tail
                && a.editor.valid_draft(log)
                && let Some(index) = a.editor.selected
                && i > index
            {
                burn.time + (a.editor.draft.time - log.sim.nodes[index].time)
            } else {
                burn.time
            };
            if let Some(at) = projected_node(time) {
                mark(at, &format!("N{}", i + 1), AMBER, 4.);
                let q = project(at);
                p.circle_stroke(q, 8. * d.s, Stroke::new(1.4, AMBER));
                markers.push((i, q));
            }
        }
        let node_pos = projected_node(a.editor.draft.time).filter(|_| {
            !a.editor.preset
                && (log.sim.nodes.is_empty() || a.editor.draft.time > now || a.drag_node)
        });
        if let Some(at) = node_pos {
            let label = a
                .editor
                .selected
                .map_or_else(|| "草稿".to_owned(), |i| format!("N{} · 编辑", i + 1));
            mark(at, &label, SKY, 4.);
            p.circle_stroke(project(at), 10. * d.s, Stroke::new(1.7, AMBER));
        }
        // Screen-space controls stay distinct even when the orbit is edge-on.
        let mut handle_hit = false;
        if let Some(at) = node_pos
            && !Editor::locked(log)
        {
            let center = project(at);
            let origin = ui.input(|i| i.pointer.press_origin());
            for (i, (name, tint)) in [("顺", SKY), ("法", TEXT), ("径", AMBER)]
                .into_iter()
                .enumerate()
            {
                let dir = axis_dir(i);
                let tip = center + dir * 54. * d.s;
                let hit = |pos: Pos2| tip.distance(pos) <= 15. * d.s;
                let hot = input.hover_pos().is_some_and(hit);
                handle_hit |= hot;
                if hot {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
                }
                if input.drag_started_by(egui::PointerButton::Primary)
                    && let Some(start) = origin.filter(|q| hit(*q))
                {
                    a.drag_axis = Some((i, start, a.editor.draft.dv[i]));
                    a.drag_node = false;
                }
                let active = a.drag_axis.is_some_and(|q| q.0 == i);
                p.line_segment(
                    [center + dir * 12. * d.s, tip],
                    Stroke::new(1.5 * d.s, tint),
                );
                p.circle_filled(tip, if active || hot { 14. } else { 11. } * d.s, tint);
                p.text(tip, CENTER, name, FontId::proportional(13. * d.s), DARK);
            }
        }
        if let Some((i, start, base)) = a.drag_axis
            && let Some(mouse) = input.interact_pointer_pos()
        {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            let factor = ui.input(|v| {
                if v.modifiers.shift {
                    10.
                } else if v.modifiers.ctrl {
                    0.1
                } else {
                    1.
                }
            });
            a.editor.draft.dv[i] = drag_component(
                base,
                (mouse - start) / d.s,
                i,
                STEPS[a.editor.step] * factor,
            );
        } else if !handle_hit && let Some(mouse) = input.interact_pointer_pos() {
            if input.drag_started() {
                let origin = ui.input(|i| i.pointer.press_origin().unwrap_or(mouse));

                let primary =
                    !Editor::locked(log) && input.drag_started_by(egui::PointerButton::Primary);
                a.drag_node =
                    primary && node_pos.is_some_and(|at| project(at).distance(origin) < 14. * d.s);
                if primary
                    && !a.drag_node
                    && !a.editor.dirty(log)
                    && !matches!(log.sim.stage, dynamics::Stage::Nodes)
                    && let Some((i, _)) =
                        markers.iter().find(|(_, q)| q.distance(origin) < 14. * d.s)
                {
                    a.editor.select(log, *i);
                    a.drag_node = true;
                }
            }
            if input.double_clicked() {
                a.focus = objects
                    .iter()
                    .find(|(_, v)| project(*v).distance(mouse) < 16. * d.s)
                    .map(|q| q.0);
                a.pan = egui::Vec2::ZERO;
            } else if input.clicked()
                && !Editor::locked(log)
                && let Some((i, _)) = markers.iter().find(|(_, q)| q.distance(mouse) < 14. * d.s)
            {
                if !a.editor.dirty(log) {
                    a.editor.select(log, *i);
                } else {
                    a.editor.error = Some("请先保存或取消当前编辑");
                }
            } else if !Editor::locked(log)
                && (input.clicked() || (input.dragged() && a.drag_node))
                && (a.drag_node
                    || node_pos.is_none_or(|at| project(at).distance(mouse) > 10. * d.s))
                && let Some((t, distance)) = nearest(mouse)
                && (a.drag_node || distance < 12. * d.s)
            {
                a.editor.preset = false;
                a.editor.draft.time = t.max(now + 1.);
            }
        }
        if input.dragged_by(egui::PointerButton::Primary) && !a.drag_node && a.drag_axis.is_none() {
            a.yaw += input.drag_delta().x as f64 * 0.007;
            a.pitch = (a.pitch + input.drag_delta().y as f64 * 0.007).clamp(-FRAC_PI_2, FRAC_PI_2);
        }
        if input.drag_stopped() {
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
        "点轨迹放置 · 拖中心改时间 · 拖顺 / 法 / 径调 Δv，向外增、向内减 · 右拖平移 · 滚轮缩放",
    );
    a.editor
        .draw(ui, d, log, f.target, &mut f.command, &mut a.span);
}

const STEPS: [f64; 5] = [0.01, 0.1, 1., 10., 100.];
fn axis_dir(i: usize) -> egui::Vec2 {
    [vec2(1., 0.), vec2(-0.5, -0.8660254), vec2(-0.5, 0.8660254)][i]
}
fn drag_component(base: f64, motion: egui::Vec2, axis: usize, step: f64) -> f64 {
    (base + f64::from(motion.dot(axis_dir(axis))) * step).clamp(-1e7, 1e7)
}

struct Editor {
    draft: Node,
    selected: Option<usize>,
    expected: Vec<Node>,
    undo: Vec<Vec<Node>>,
    redo: Vec<Vec<Node>>,
    step: usize,
    shift_tail: bool,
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
            selected: None,
            expected: vec![],
            undo: vec![],
            redo: vec![],
            step: 2,
            shift_tail: false,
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
    fn locked(log: &Journal) -> bool {
        matches!(
            log.sim.stage,
            dynamics::Stage::Nodes | dynamics::Stage::Docked
        )
    }
    fn reset(&mut self) {
        self.draft = default();
        self.shift_tail = false;
        self.selected = None;
        self.error = None;
    }
    fn sync(&mut self, log: &Journal) {
        // External changes (including a completed burn) invalidate old indices
        // and undo snapshots. Never reinsert a maneuver already flown.
        if Self::locked(log) || !equal_nodes(&self.expected, &log.sim.nodes) {
            self.reset();
            self.expected.clone_from(&log.sim.nodes);
            self.undo.clear();
            self.redo.clear();
        }
    }
    fn select(&mut self, log: &Journal, i: usize) {
        self.shift_tail = false;
        self.selected = Some(i);
        self.draft = log.sim.nodes[i];
        self.preset = false;
        self.error = None;
    }
    fn dirty(&self, log: &Journal) -> bool {
        if let Some(i) = self.selected {
            return log
                .sim
                .nodes
                .get(i)
                .is_none_or(|n| n.time != self.draft.time || n.dv != self.draft.dv);
        }
        self.draft.dv != DVec3::ZERO
    }
    fn valid_draft(&self, log: &Journal) -> bool {
        self.draft.time >= log.utc
            && self.draft.time.is_finite()
            && self.draft.dv.is_finite()
            && self.draft.dv.length() >= 0.005
            && (self.selected.is_some() || log.sim.nodes.len() < 32)
    }
    fn queue(&self, log: &Journal) -> Vec<Node> {
        let mut nodes = log.sim.nodes.clone();
        if !self.preset && self.valid_draft(log) {
            if let Some(i) = self.selected {
                if self.shift_tail {
                    let delta = self.draft.time - nodes[i].time;
                    for n in &mut nodes[i + 1..] {
                        n.time += delta;
                    }
                }
                nodes[i] = self.draft;
            } else {
                nodes.push(self.draft);
            }
        }
        nodes.sort_by(|a, b| a.time.total_cmp(&b.time));
        nodes
    }
    fn publish(&mut self, next: Vec<Node>, command: &mut Option<Command>) {
        self.reset();
        self.expected.clone_from(&next);
        *command = Some(Command::Nodes(next, false));
    }
    fn commit(&mut self, log: &Journal, next: Vec<Node>, command: &mut Option<Command>) {
        if Self::locked(log) || equal_nodes(&next, &log.sim.nodes) {
            return;
        }
        if self.undo.len() >= 32 {
            self.undo.remove(0);
        }
        self.undo.push(log.sim.nodes.clone());
        self.redo.clear();
        self.publish(next, command);
    }
    fn history(&mut self, log: &Journal, redo: bool, command: &mut Option<Command>) {
        if Self::locked(log) || self.dirty(log) {
            return;
        }
        let (src, dst) = if redo {
            (&mut self.redo, &mut self.undo)
        } else {
            (&mut self.undo, &mut self.redo)
        };
        if let Some(next) = src.pop() {
            dst.push(log.sim.nodes.clone());
            self.publish(next, command);
        }
    }
    fn overlap(nodes: &[Node], a: f64) -> Option<usize> {
        nodes.windows(2).position(|p| {
            p[1].time - p[0].time < (p[0].dv.length() + p[1].dv.length()) / (2. * a.max(0.01))
        })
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
        let locked = Self::locked(log);
        d.glass([732., 129., 428., 447.], SKY);
        for (i, label) in ["机动节点", "机动预设"].into_iter().enumerate() {
            if d.button(
                ui,
                [745. + 120. * i as f32, 142., 114., 31.],
                label,
                self.preset == (i == 1),
                !self.dirty(log),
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
        if locked {
            d.text(
                746.,
                202.,
                LEFT,
                15.,
                AMBER,
                "队列只读 · 执行结束或解除对接后可编辑",
            );
            for (i, n) in nodes.iter().take(8).enumerate() {
                d.text(
                    746.,
                    240. + 37. * i as f32,
                    LEFT,
                    14.,
                    TEXT,
                    format!(
                        "N{}    T−{}    Δv {}",
                        i + 1,
                        seconds((n.time - log.utc).max(0.)),
                        speed(n.dv.length())
                    ),
                );
            }
            return;
        }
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
                    !locked && !log.ground() && (i < 9 || reference.is_some()),
                ) {
                    let set = orbital::maneuver(s, log.utc, m);
                    if set.is_empty() {
                        self.error = Some("当前轨道不满足所选机动条件");
                    } else {
                        self.reset();
                        self.preset = false;
                        self.commit(log, set, command);
                    }
                }
            }
        } else {
            let idle = !self.dirty(log);
            let count = nodes.len();
            let selected = self.selected;
            let index = selected.map_or_else(
                || format!("新 / {count}"),
                |i| format!("N{} / {count}", i + 1),
            );
            d.text(790., 196., LEFT, 14., SKY, index);
            for (x, label, forward) in [(746., "〈", false), (855., "〉", true)] {
                if d.button(ui, [x, 181., 36., 30.], label, false, idle && count > 0) {
                    let i = if forward {
                        selected.map_or(0, |i| (i + 1) % count)
                    } else {
                        selected.unwrap_or(0).checked_sub(1).unwrap_or(count - 1)
                    };
                    self.select(log, i);
                }
            }
            if d.button(ui, [896., 181., 56., 30.], "新建", false, idle) {
                self.reset();
            }
            if d.button(
                ui,
                [958., 181., 56., 30.],
                "复制",
                false,
                idle && selected.is_some() && count < 32,
            ) {
                self.shift_tail = false;
                self.selected = None;
                self.draft.time = self.draft.time.max(log.utc) + 60.;
            }
            if d.button(
                ui,
                [1020., 181., 59., 30.],
                "撤销",
                false,
                idle && !self.undo.is_empty(),
            ) {
                self.history(log, false, command);
            }
            if d.button(
                ui,
                [1085., 181., 60., 30.],
                "重做",
                false,
                idle && !self.redo.is_empty(),
            ) {
                self.history(log, true, command);
            }
            let steps = STEPS;
            let step = steps[self.step];
            if self.draft.time <= 0.
                || (self.selected.is_none()
                    && self.draft.dv == DVec3::ZERO
                    && self.draft.time < log.utc)
            {
                self.draft.time = log.utc + 60.;
            }
            let mut delay = (self.draft.time - log.utc).max(0.);
            let before = delay;
            adjust(
                ui,
                d,
                [746., 217., 294.],
                "距节点  s",
                &mut delay,
                step * 10.,
                0.,
                315576000.,
            );
            if delay != before {
                self.draft.time = log.utc + delay;
            }
            let period = s.elements().period;
            if d.button(
                ui,
                [1046., 217., 99., 32.],
                "+1 轨道周期",
                false,
                !locked && period.is_finite() && period > 0.,
            ) {
                self.draft.time += period;
            }
            for (i, name) in ["顺行  m/s", "法向  m/s", "径向  m/s"]
                .into_iter()
                .enumerate()
            {
                let y = 254. + 37. * i as f32;
                adjust(
                    ui,
                    d,
                    [746., y, 294.],
                    name,
                    &mut self.draft.dv[i],
                    step,
                    -1e7,
                    1e7,
                );
                if d.button(
                    ui,
                    [1046., y, 99., 32.],
                    ["顺行归零", "法向归零", "径向归零"][i],
                    false,
                    !locked && self.draft.dv[i] != 0.,
                ) {
                    self.draft.dv[i] = 0.;
                }
            }
            if d.button(
                ui,
                [746., 366., 90., 32.],
                &format!("步长 {step}"),
                false,
                !locked,
            ) {
                self.step = (self.step + 1) % steps.len();
            }
            if d.button(
                ui,
                [842., 366., 94., 32.],
                if self.selected.is_some() {
                    "保存修改"
                } else {
                    "加入队列"
                },
                true,
                !locked && self.dirty(log) && self.valid_draft(log),
            ) {
                self.commit(log, self.queue(log), command);
            }
            if d.button(ui, [942., 366., 58., 32.], "取消", false, !locked) {
                self.reset();
            }
            if d.button(
                ui,
                [1006., 366., 65., 32.],
                "删除",
                false,
                idle && self.selected.is_some(),
            ) {
                let mut next = nodes.clone();
                next.remove(self.selected.unwrap());
                self.commit(log, next, command);
            }
            if d.button(
                ui,
                [1077., 366., 68., 32.],
                "清空",
                false,
                idle && count > 0,
            ) {
                self.commit(log, vec![], command);
            }
            let linked = self.selected.is_some_and(|i| i + 1 < count);
            if linked
                && d.button(
                    ui,
                    [1046., 404., 99., 29.],
                    "联动后续",
                    self.shift_tail,
                    true,
                )
            {
                self.shift_tail = !self.shift_tail;
            }
            let burn = if self.selected.is_some() || self.dirty(log) {
                Some(&self.draft)
            } else {
                nodes.first()
            };
            let a = log.sim.node_accel();
            if let Some(n) = burn {
                let duration = n.dv.length() / a.max(0.01);
                let lead = n.time - log.utc - duration * 0.5;
                let text = if a <= 0. {
                    "推进不可用".to_owned()
                } else {
                    format!(
                        "Δv {:.2}   ·   约 {:.1} s   ·   点火 {}",
                        n.dv.length(),
                        duration,
                        if lead < 0. {
                            "立即".to_owned()
                        } else {
                            format!("T−{}", seconds(lead))
                        }
                    )
                };
                d.text(746., 418., LEFT, if linked { 12. } else { 13. }, TEXT, text);
            } else {
                d.text(
                    746.,
                    418.,
                    LEFT,
                    13.,
                    SOFT,
                    "单击轨迹放置草稿，选 N 标记编辑已有节点",
                );
            }
        }
        let preview = self.queue(log);
        let dv = preview.iter().fold(0., |total, n| total + n.dv.length());
        let can = !locked
            && !self.dirty(log)
            && command.is_none()
            && !nodes.is_empty()
            && !log.ground()
            && log.sim.vehicle.rcs_accel() > 0.;
        let acceleration = log.sim.node_accel();
        let overlap = Self::overlap(&preview, acceleration);
        let bar = d.area([746., 443., 216., 34.]);
        let drag = ui
            .interact(
                bar,
                ui.make_persistent_id("burn-power"),
                egui::Sense::click_and_drag(),
            )
            .on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
        if drag.is_pointer_button_down_on()
            && let Some(pos) = drag.interact_pointer_pos()
        {
            let percent = ((pos.x - bar.left()) / bar.width() * 100.)
                .round()
                .clamp(5., 100.) as u8;
            if log.sim.node_power != percent {
                *command = Some(Command::NodePower(percent));
            }
        }
        d.fill([746., 443., 216., 34.], RULE);
        d.fill([746., 474., 2.16 * f32::from(log.sim.node_power), 3.], SKY);
        d.text(
            754.,
            459.,
            LEFT,
            13.,
            TEXT,
            format!(
                "队列推力 {}%  {:.2} m/s²  ↔",
                log.sim.node_power, acceleration
            ),
        );
        d.text(
            1145.,
            460.,
            RIGHT,
            13.,
            SKY,
            format!(
                "{} 次 · {} · {}",
                preview.len(),
                speed(dv),
                if acceleration > 0. {
                    seconds(dv / acceleration)
                } else {
                    "--".into()
                }
            ),
        );
        if d.button(ui, [746., 484., 194., 39.], "执行首个", false, can) {
            *command = Some(Command::Execute(false));
        }
        if d.button(
            ui,
            [950., 484., 194., 39.],
            "执行全部",
            true,
            can && overlap.is_none(),
        ) {
            *command = Some(Command::Execute(true));
        }
        let warning = if !self.dirty(log) && nodes.first().is_some_and(|n| n.time < log.utc) {
            Some("存在过期节点，请选中后调整时间或删除".to_owned())
        } else if self.dirty(log) && self.draft.time < log.utc {
            Some("节点已过期，请调整时间".to_owned())
        } else if self.dirty(log) && self.draft.dv.length() < 0.005 {
            Some("有效机动至少需要 0.005 m/s".to_owned())
        } else if self.dirty(log) && self.selected.is_none() && nodes.len() >= 32 {
            Some("队列已满，最多 32 个节点".to_owned())
        } else if let Some(i) = overlap {
            Some(format!("N{} 与 N{} 预计驱动重叠，请拉开间隔", i + 1, i + 2))
        } else if acceleration <= 0. {
            Some("曲率驱动离线或热保护中".to_owned())
        } else if self.dirty(log) {
            Some("橙线与机动时间包含草稿，保存或取消后可执行".to_owned())
        } else {
            None
        };
        d.text(
            746.,
            548.,
            LEFT,
            13.,
            if warning.is_some() { AMBER } else { SOFT },
            warning.as_deref().or(self.error).unwrap_or(if self.preset {
                "预设替换队列，可撤销。"
            } else {
                "横拖数值或推力条 · Shift 粗调 / Ctrl 微调 · 加入队列后执行"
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
    #[test]
    fn edit_reorders_without_removing_live_nodes_and_undo_tracks_external_changes() {
        let mut log = Journal::new(2);
        let mut e = Editor::default();
        let mut cmd = None;
        let original: Vec<_> = (1..=32)
            .map(|i| Node {
                time: log.utc + 60. * i as f64,
                dv: DVec3::X * i as f64,
            })
            .collect();
        log.sim.nodes = original.clone();
        e.sync(&log);
        e.select(&log, 31);
        e.draft.time = log.utc + 30.;
        e.draft.dv = DVec3::Z * 7.;
        let preview = e.queue(&log);
        assert_eq!(preview.len(), 32);
        assert_eq!(preview[0].dv, e.draft.dv);
        assert!(equal_nodes(&log.sim.nodes, &original));
        e.reset();
        assert!(equal_nodes(&e.queue(&log), &original));
        e.commit(&log, preview.clone(), &mut cmd);
        let apply = |log: &mut Journal, e: &mut Editor, cmd: Option<Command>| {
            let Some(Command::Nodes(next, false)) = cmd else {
                panic!()
            };
            log.sim.nodes = next;
            e.sync(log);
        };
        apply(&mut log, &mut e, cmd.take());
        e.history(&log, false, &mut cmd);
        apply(&mut log, &mut e, cmd.take());
        assert!(equal_nodes(&log.sim.nodes, &original));
        e.history(&log, true, &mut cmd);
        apply(&mut log, &mut e, cmd.take());
        assert!(equal_nodes(&log.sim.nodes, &preview));
        log.sim.nodes.remove(0);
        e.sync(&log);
        assert!(e.undo.is_empty() && e.redo.is_empty());
    }
    #[test]
    fn burn_overlap_uses_both_durations_and_actual_acceleration() {
        let plan = [
            Node {
                time: 100.,
                dv: DVec3::X * 20.,
            },
            Node {
                time: 105.,
                dv: DVec3::Y * 40.,
            },
        ];
        assert_eq!(Editor::overlap(&plan, 5.), Some(0));
        assert_eq!(Editor::overlap(&plan, 6.), None);
    }

    #[test]
    fn linked_retime_keeps_spacing_and_does_not_touch_earlier_burns() {
        let mut log = Journal::new(2);
        log.sim.nodes = (1..=4)
            .map(|i| Node {
                time: log.utc + i as f64 * 80.,
                dv: DVec3::X,
            })
            .collect();
        let mut edit = Editor::default();
        edit.select(&log, 1);
        edit.shift_tail = true;
        edit.draft.time += 300.;
        let q = edit.queue(&log);
        assert_eq!(q[0].time, log.utc + 80.);
        assert_eq!(q[1].time, log.utc + 460.);
        assert_eq!(q[3].time, log.utc + 620.);
        assert_eq!(log.sim.nodes[3].time, log.utc + 320.);
    }
}

#[test]
fn axis_drag_is_signed_and_uses_the_original_value() {
    for i in 0..3 {
        let v = axis_dir(i) * 20.;
        assert!((drag_component(7., v, i, 0.1) - 9.).abs() < 1e-5);
        assert!((drag_component(7., -v, i, 1.) + 13.).abs() < 1e-5);
    }
}
