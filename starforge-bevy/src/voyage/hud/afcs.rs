//! Flight computer. All changes to the physical state are validated and
//! applied in the same place as the cockpit and keyboard inputs.
use super::*;
use dynamics::{Aim, Command, Mode as Level, Stage};
use std::sync::{Arc, OnceLock};

#[derive(Default)]
pub(in crate::voyage) struct AfcsUi {
    pub tab: usize,
    pub pro: bool,
    pub rescue_confirm: bool,
    pub reference: navball::Reference,
    pub(super) route: transfer_planner::Planner,
    pub(super) map: orbit_map::Map,
    settings: Settings,
}
struct Settings {
    height: f64,
    inclination: f64,
    ecc: f64,
    heading: f64,
    pitch: f64,
    bank: f64,
    speed: f64,
    vertical: f64,
    air_height: f64,
    agl: bool,
    wait: f64,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            height: 400.,
            inclination: 28.,
            ecc: 0.,
            heading: 90.,
            pitch: 0.,
            bank: 0.,
            speed: 200.,
            vertical: 0.,
            air_height: 2000.,
            agl: true,
            wait: 3600.,
        }
    }
}

// One outstanding task per plot, bounded by the Bevy worker pool. The HUD
// only polls on the render thread. It never waits for Lambert or propagation.
pub(super) fn compute<T: Send + Sync + 'static>(
    job: impl FnOnce() -> T + Send + 'static,
) -> Arc<OnceLock<T>> {
    use bevy::tasks::{AsyncComputeTaskPool, TaskPool};
    let result = Arc::new(OnceLock::new());
    let out = result.clone();
    AsyncComputeTaskPool::get_or_init(TaskPool::default)
        .spawn(async move {
            let _ = out.set(job());
        })
        .detach();
    result
}

pub(super) fn seconds(t: f64) -> String {
    if !t.is_finite() {
        return "—".into();
    }
    if t.abs() > 86_400. {
        format!("{:.2} d", t / 86400.)
    } else if t.abs() > 3600. {
        format!("{:.2} h", t / 3600.)
    } else {
        format!("{t:.0} s")
    }
}

pub(super) fn speed(v: f64) -> String {
    if v.abs() >= 1000. {
        format!("{:.3} km/s", v / 1000.)
    } else {
        format!("{v:.1} m/s")
    }
}

pub(super) fn radius(m: f64) -> String {
    if !m.is_finite() {
        "ESC".into()
    } else if m.abs() > 1e10 {
        format!("{:.4} AU", m / nav::AU)
    } else if m.abs() >= 1000. {
        format!("{:.1} km", m / 1000.)
    } else {
        format!("{m:.0} m")
    }
}

// Signed drag or wheel input keeps the full usable area at small scales.
// Use the same control for relative node edits and bounded flight setpoints.
pub(super) fn adjust(
    ui: &mut Ui,
    d: &Deck,
    [x, y, w]: [f32; 3],
    label: &str,
    v: &mut f64,
    step: f64,
    min: f64,
    max: f64,
) {
    let r = d.area([x, y, w, 32.]);
    let response = ui
        .interact(
            r,
            ui.make_persistent_id(("afcs-value", x as i32, y as i32)),
            egui::Sense::click_and_drag(),
        )
        .on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
    let m = ui.input(|i| {
        if i.modifiers.shift {
            10.
        } else if i.modifiers.ctrl {
            0.1
        } else {
            1.
        }
    });
    let mut delta = 0.;
    if response.dragged() {
        delta += f64::from(response.drag_delta().x / d.s / 5.);
    }
    if response.hovered() {
        delta += ui.input(|i| f64::from(i.smooth_scroll_delta.y) / 24.);
    }
    if response.clicked()
        && let Some(q) = response.interact_pointer_pos()
    {
        delta += if q.x < r.center().x { -1. } else { 1. };
    }
    *v = (*v + delta * m * step).clamp(min, max);
    d.fill(
        [x, y, w, 32.],
        if response.hovered() || response.dragged() {
            RULE
        } else {
            Ink::from_rgb(17, 36, 52)
        },
    );
    d.text(x + 9., y + 16., LEFT, 13., SOFT, label);
    d.mono(x + w - 9., y + 16., RIGHT, 14., SKY, format!("{:.2}", *v));
}

pub(in crate::voyage) fn mode(m: Level) -> &'static str {
    match m {
        Level::Manual => "MANUAL",
        Level::Assist => "ASSIST",
        Level::Guidance => "GUIDANCE",
        Level::Autopilot => "AUTOPILOT",
    }
}
fn stage(s: Stage) -> &'static str {
    match s {
        Stage::Idle => "待命",
        Stage::Launch => "起飞",
        Stage::Orbit => "入轨",
        Stage::Transfer => "转移",
        Stage::Brake => "减速",
        Stage::Approach => "进近",
        Stage::Descent => "下降",
        Stage::Nodes => "机动",
        Stage::Atmosphere => "巡航",
        Stage::Rendezvous => "交会",
        Stage::Docked => "对接",
        Stage::Emergency => "紧急避险",
    }
}
// The physical key advertises exactly the command it will dispatch.
// An unmarked orbit must never turn into an unrequested surface brake.
pub(in crate::voyage) fn pilot_key(
    log: &Journal,
    f: &Flight,
) -> (&'static str, &'static str, Option<Command>) {
    let sim = &log.sim;
    if sim.stage == Stage::Docked || f.course.is_some() || f.gate.is_some() {
        return ("不可用", "AP LOCK", None);
    }
    if sim.mode == Level::Autopilot && sim.stage != Stage::Idle {
        return if sim.paused {
            ("恢复任务", "AP RESUME", Some(Command::Resume))
        } else {
            ("暂停并滑行", "AP PAUSE", Some(Command::Pause))
        };
    }
    if sim.can_resume_route() {
        return ("恢复航程", "AP RESUME", Some(Command::Resume));
    }
    if !log.ground() && !sim.nodes.is_empty() {
        return ("执行下一节点", "AP NODE", Some(Command::Execute(false)));
    }
    if f.guidance
        && f.target != log.ship.body
        && nav::system(f.target) == nav::system(log.ship.body)
    {
        let site = sites::get(f.target, f.site());
        return (
            "飞往标记天体",
            "AP ROUTE",
            Some(Command::Go {
                body: f.target,
                lat: site.lat,
                lon: site.lon,
                land: false,
                hover: false,
            }),
        );
    }
    if log.ground() {
        let a = &f.afcs_ui.settings;
        return (
            "起飞并入轨",
            "AP ORBIT",
            Some(Command::Orbit {
                height: a.height * 1000.,
                inclination: a.inclination.to_radians(),
                ecc: a.ecc,
            }),
        );
    }
    if !f.guidance
        && nav::landable(log.ship.body)
        && (log.ship.altitude < 40000. || f.velocity.length() < 20.)
    {
        return ("定点悬停", "AP HOVER", Some(Command::Hover));
    }
    ("选择任务", "AP PLAN", None)
}

pub(super) fn launch(f: &mut Flight, cmd: Command) {
    f.command = Some(cmd);
    f.panel = Panel::None;
}
pub(super) fn draw(
    ui: &mut Ui,
    d: &Deck,
    log: &Journal,
    f: &mut Flight,
    map: Option<egui::TextureId>,
) {
    let sim = &log.sim;
    d.text(23., 35., LEFT, 22., TEXT, "AFCS");
    for (i, title) in [
        "自动驾驶",
        "轨道与节点",
        "转移窗口",
        "巡航与对接",
        "动力与时钟",
    ]
    .iter()
    .enumerate()
    {
        if d.button(
            ui,
            [107. + i as f32 * 121., 16., 114., 37.],
            title,
            f.afcs_ui.tab == i,
            true,
        ) {
            f.afcs_ui.tab = i;
        }
    }
    let auto = f.auto_pace || sim.auto_warp;
    if d.button(
        ui,
        [727., 16., 164., 37.],
        if f.online {
            "联机同步时钟"
        } else if auto {
            "自动加速  ·  开"
        } else {
            "自动加速  ·  关"
        },
        auto,
        !f.online && sim.stage != Stage::Docked,
    ) {
        f.command = Some(Command::AutoWarp);
    }
    if d.button(ui, [898., 16., 77., 37.], "星图 M", false, true) {
        f.action = Some(Action::Chart);
    }
    if d.button(ui, [982., 16., 77., 37.], "地图 T", false, true) {
        f.globe = default();
        f.panel = Panel::Planet;
    }
    if d.button(ui, [1066., 16., 94., 37.], "返回 Y", false, true) {
        f.action = Some(Action::Resume);
    }
    d.rule(24., 65., 1136.);
    for (i, m) in [
        Level::Manual,
        Level::Assist,
        Level::Guidance,
        Level::Autopilot,
    ]
    .into_iter()
    .enumerate()
    {
        if d.button(
            ui,
            [24. + 106. * i as f32, 79., 101., 34.],
            ["手动驾驶", "辅助驾驶", "引导模式", "自动任务"][i],
            sim.mode == m,
            true,
        ) {
            if m == Level::Autopilot {
                f.afcs_ui.tab = 0;
                f.notify("选择入轨、航点或交会任务后自动接管 · F7 返回手动");
            } else {
                f.command = Some(Command::Mode(m));
            }
        }
    }
    for (i, m) in vehicle::EngineMode::ALL.into_iter().enumerate() {
        if d.button(
            ui,
            [452. + 83. * i as f32, 79., 78., 34.],
            m.label(),
            sim.vehicle.mode == m,
            true,
        ) {
            f.command = Some(Command::Engine(m));
        }
    }
    clocks::panel(d, log);
    match f.afcs_ui.tab {
        1 => orbit_map::draw(ui, d, log, f, map),
        2 => transfer_planner::draw(ui, d, log, f),
        3 => controls(ui, d, log, f),
        4 => systems(ui, d, log, f),
        _ => overview(ui, d, log, f),
    }
    d.rule(24., 589., 1136.);
    let v = &sim.vehicle;
    d.text(
        24.,
        612.,
        LEFT,
        16.,
        if sim.paused || sim.stage == Stage::Emergency {
            AMBER
        } else {
            SKY
        },
        format!(
            "{}   /   {}     {}",
            if sim.paused {
                "任务挂起"
            } else {
                stage(sim.stage)
            },
            sim.status.chars().take(25).collect::<String>(),
            if sim.eta > 0. {
                format!("ETA {}", seconds(sim.eta))
            } else {
                String::new()
            }
        ),
    );
    let danger = if sim.stage == Stage::Docked && v.jumps_left() == 0 {
        "按 B 登站，在左侧维护台按 E 补充奇异物质"
    } else {
        v.warning()
            .unwrap_or(if v.powered { "" } else { "曲率驱动离线" })
    };
    let hovered = |rect| {
        ui.input(|i| {
            i.pointer
                .hover_pos()
                .is_some_and(|q| d.area(rect).contains(q))
        })
    };
    let tip = if !danger.is_empty() {
        danger
    } else if hovered([727., 16., 164., 37.]) {
        if f.online {
            "联机使用房间时钟。全员停泊后可在动力与时钟申请加速。"
        } else {
            "任务前或途中都可开关 · 巡航自动提速，接近目标时减速 · 手选倍率退出"
        }
    } else if hovered([24., 79., 313., 34.]) {
        "切换驾驶模式会停止当前任务。手动直接操纵，辅助稳定飞行，引导用于规划。"
    } else if hovered([750., 606., 124., 48.]) {
        if sim.can_resume_route() {
            "从当前位置重新规划原航程 · 取消任务会清除记录"
        } else {
            "挂起只停止自动操纵，飞船会继续滑行。单机暂停请返回驾驶后按 Esc。"
        }
    } else if f.afcs_ui.tab == 0 && hovered([795., 282., 350., 38.]) {
        "左键立即启动并返回驾驶。左侧飞往轨道，右侧自动进近并着陆。"
    } else if f.afcs_ui.tab == 1 && hovered([746., 443., 216., 34.]) {
        "向左拖可降低整队列加速度，延长燃烧时间。节点目标 Δv 保持不变。"
    } else if f.afcs_ui.tab == 4 && hovered([611., 185., 529., 79.]) {
        "可预选高倍率。飞控按安全上限执行，条件允许后会自动提高到所选倍率。"
    } else if !f.notice.is_empty() {
        &f.notice
    } else {
        match f.afcs_ui.tab {
            1 => "点轨迹 → 拖方向手柄 → 加入队列 → 执行。编辑时宇宙时间继续。",
            2 => "先选同星系目标，再选转移窗口。等待出发时可开自动加速。",
            3 => "左侧选择姿态，右侧设置巡航。前往空间站请点右下方自动交会对接。",
            4 => "选择手动倍率会关闭自动加速。按 Shift + ] 可在驾驶时恢复 1×。",
            _ if sim.paused => "任务已挂起，飞船仍会滑行。点恢复任务继续飞行。",
            _ if sim.mode == Level::Autopilot => {
                "任务执行中 · 右上角切换自动加速 · Y 返回驾驶 · Esc 菜单暂停单机"
            }
            _ => "选择一项任务即开始自动驾驶 · 数值可横拖 · Shift 粗调 / Ctrl 微调",
        }
    };
    d.text(
        24.,
        647.,
        LEFT,
        13.,
        if danger.is_empty() { SOFT } else { AMBER },
        tip.chars()
            .take(if v.jumps_left() == 0 { 35 } else { 44 })
            .collect::<String>(),
    );
    if sim.stage == Stage::Docked {
        if d.button(
            ui,
            [750., 606., 200., 48.],
            "返回驾驶  /  B 登站",
            false,
            true,
        ) {
            f.action = Some(Action::Resume);
        }
        if d.button(ui, [960., 606., 200., 48.], "解除对接并退离", true, true) {
            launch(f, Command::Undock);
        }
        return;
    }
    if v.jumps_left() == 0 {
        if f.afcs_ui.rescue_confirm {
            if d.button(ui, [750., 606., 124., 48.], "取消救援", false, true) {
                f.afcs_ui.rescue_confirm = false;
            }
            if d.button(
                ui,
                [882., 606., 278., 48.],
                "确认拖回地球站 · 清除机动计划",
                true,
                true,
            ) {
                f.afcs_ui.rescue_confirm = false;
                launch(f, Command::Rescue);
            }
            return;
        }
        if d.button(
            ui,
            [544., 625., 190., 36.],
            "紧急返航  /  地球站",
            true,
            true,
        ) {
            f.afcs_ui.rescue_confirm = true;
        }
    }
    if d.button(
        ui,
        [750., 606., 124., 48.],
        if sim.can_resume_route() {
            "恢复航程"
        } else if sim.paused {
            "恢复任务"
        } else {
            "暂停任务"
        },
        false,
        sim.stage != Stage::Idle || sim.paused || sim.can_resume_route(),
    ) {
        f.command = Some(if sim.paused || sim.can_resume_route() {
            Command::Resume
        } else {
            Command::Pause
        });
    }
    if d.button(ui, [882., 606., 124., 48.], "取消任务", false, true) {
        f.command = Some(Command::Cancel);
    }
    if d.button(ui, [1014., 606., 146., 48.], "手动接管", false, true) {
        launch(f, Command::Mode(Level::Manual));
    }
}

fn overview(ui: &mut Ui, d: &Deck, log: &Journal, f: &mut Flight) {
    use navball::Reference::*;
    let sim = &log.sim;
    let state = sim.state;
    let b = &sim.vehicle;
    d.glass([24., 132., 352., 438.], SKY);
    d.text(41., 157., LEFT, 15., SKY, "姿态指示   /   PFD");
    if d.button(
        ui,
        [242., 143., 119., 30.],
        if f.afcs_ui.pro {
            "专业 HUD"
        } else {
            "简易 HUD"
        },
        false,
        true,
    ) {
        f.afcs_ui.pro = !f.afcs_ui.pro;
    }
    let ball = navball::vectors(log, f);
    navball::draw(d, 200., 269., 80., &ball);
    d.mono(200., 370., CENTER, 19., TEXT, speed(ball.speed));
    for (i, r) in [Surface, Orbit, Target].into_iter().enumerate() {
        if d.button(
            ui,
            [38. + 111. * i as f32, 388., 103., 31.],
            r.label(),
            r == f.afcs_ui.reference,
            true,
        ) {
            f.afcs_ui.reference = r;
        }
    }
    d.mono(
        200.,
        438.,
        CENTER,
        13.,
        SOFT,
        format!(
            "H {:03.0}    P {:+05.1}    R {:+05.1}",
            log.ship.heading(),
            log.ship.pitch.to_degrees(),
            f.bank.to_degrees()
        ),
    );
    d.text(
        200.,
        461.,
        CENTER,
        12.,
        SOFT,
        "圆 顺行   △ 法向   □ 径向   ◇ 目标   × 反向",
    );
    d.rule(40., 480., 318.);
    d.text(
        40.,
        503.,
        LEFT,
        14.,
        SKY,
        if f.online {
            "联机房间时钟"
        } else if sim.auto_warp && !sim.paused {
            "自动调速中"
        } else if f.auto_pace {
            "自动加速待命"
        } else {
            "手动倍率"
        },
    );
    d.mono(358., 503., RIGHT, 15., TEXT, clocks::rate(sim.actual));
    if d.button(ui, [39., 522., 156., 34.], "调整时间倍率", false, true) {
        f.afcs_ui.tab = 4;
    }
    if d.button(ui, [202., 522., 159., 34.], "恢复 1×", false, !f.online) {
        f.command = Some(Command::Warp(0));
    }
    d.glass([393., 132., 370., 438.], SKY);
    d.text(411., 157., LEFT, 15., SKY, "飞行数据   /   LIVE");
    let e = state.elements();
    let radius0 = BODIES[state.body].radius;
    let clearance = log.ship.altitude - terrain::height(log.ship.body, log.ship.up);
    let closing = state
        .surface_velocity(log.utc)
        .dot(state.r.normalize_or_zero());
    let unsafe_descent = nav::landable(state.body)
        && closing < -1.
        && clearance < 0.5 * closing * closing / b.lift_accel().max(0.1) + 3. * closing.abs();
    for (i, (label, value)) in [
        ("离地高度", radius(clearance)),
        (
            "垂直速度",
            speed(if closing.abs() < 0.05 { 0. } else { closing }),
        ),
        ("远地点  Ap", radius(e.apo - radius0)),
        ("近地点  Pe", radius(e.peri - radius0)),
        (
            "倾角 / 偏心率",
            format!("{:.2}°  /  {:.4}", e.inclination.to_degrees(), e.ecc),
        ),
        ("周期", seconds(e.period)),
        ("曲率场强", format!("{:.1}%", 100. * b.burn)),
        (
            "奇异物质",
            format!("{:.1}%   /   {} 次跃迁", b.exotic_matter, b.jumps_left()),
        ),
        ("等效推力", format!("{:.1} kN", b.thrust / 1000.)),
        (
            "动压 / 舱内惯性",
            format!(
                "{:.2} kPa  /  {:.2} g",
                b.pressure / 1000.,
                b.load * b.cabin_fraction()
            ),
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let y = 193. + i as f32 * 33.;
        d.text(411., y, LEFT, 14., SOFT, label);
        d.mono(
            744.,
            y,
            RIGHT,
            15.,
            if i <= 1 && unsafe_descent {
                AMBER
            } else {
                TEXT
            },
            value,
        );
    }
    d.rule(412., 514., 327.);
    let cue = if unsafe_descent {
        "下降过快，注意撞击风险".into()
    } else if let Some(n) = sim.nodes.first() {
        format!("节点倒计时    {}", seconds(n.time - log.utc))
    } else {
        format!(
            "{}   /   {}",
            nav::system_name(state.body),
            BODIES[state.body].code
        )
    };
    d.text(
        411.,
        541.,
        LEFT,
        15.,
        if unsafe_descent { AMBER } else { SKY },
        cue,
    );
    let t = f.target;
    let site = sites::get(t, f.site());
    let same = nav::system(t) == nav::system(state.body);
    let available = sim.stage != Stage::Docked && !sim.separating && b.powered && !b.tripped;
    d.glass([780., 132., 380., 438.], SKY);
    d.text(796., 156., LEFT, 16., SKY, "01   选择目的地");
    d.text(
        1144.,
        156.,
        RIGHT,
        14.,
        TEXT,
        format!("{} → {}", BODIES[state.body].name, BODIES[t].name),
    );
    if d.button(ui, [795., 177., 171., 34.], "更换天体  M", false, true) {
        f.action = Some(Action::Chart);
    }
    if d.button(
        ui,
        [974., 177., 171., 34.],
        "在球面选落点",
        false,
        nav::landable(t),
    ) {
        f.globe = atlas::Globe::at(t, site);
        f.panel = Panel::Planet;
    }
    let hint = if sim.stage == Stage::Docked {
        "已对接 · 请先在下方解除对接".into()
    } else if !available {
        "检查动力与温度，等待退离完成".into()
    } else if !same {
        "跨星系请起飞后选择跃迁".into()
    } else if !nav::landable(t) {
        "无可登陆表面 · 可飞往轨道".into()
    } else {
        format!(
            "目标落点   {}   纬度 {:.1}°   经度 {:.1}°",
            site.label, site.lat, site.lon
        )
    };
    d.text(
        796.,
        230.,
        LEFT,
        13.,
        if !available || !same { AMBER } else { SOFT },
        hint,
    );
    d.text(796., 264., LEFT, 16., SKY, "02   启动自动驾驶");
    d.text(1144., 264., RIGHT, 12., SOFT, "常规航行无需消耗");
    for (i, label) in ["飞往目标轨道", "飞往落点并着陆"].into_iter().enumerate() {
        if d.button(
            ui,
            [795. + 179. * i as f32, 282., 171., 38.],
            label,
            true,
            available && same && (i == 0 || nav::landable(t)),
        ) {
            launch(
                f,
                Command::Go {
                    body: t,
                    lat: site.lat,
                    lon: site.lon,
                    land: i == 1,
                    hover: false,
                },
            );
        }
    }
    if d.button(
        ui,
        [795., 328., 171., 34.],
        "引导跃迁  ·  5%",
        false,
        available && !log.ground() && log.walker.is_none() && b.jumps_left() > 0,
    ) {
        f.panel = Panel::Chart;
        f.action = Some(Action::Travel);
    }
    if d.button(ui, [974., 328., 171., 34.], "规划转移窗口", false, true) {
        f.afcs_ui.tab = 2;
    }
    d.rule(795., 377., 350.);
    d.text(
        796.,
        399.,
        LEFT,
        16.,
        SKY,
        format!("本地任务   /   {}", BODIES[state.body].name),
    );
    let s = &mut f.afcs_ui.settings;
    adjust(
        ui,
        d,
        [795., 416., 350.],
        "轨道高度  km   ↔",
        &mut s.height,
        10.,
        0.5,
        1e8,
    );
    adjust(
        ui,
        d,
        [795., 454., 171.],
        "倾角 °",
        &mut s.inclination,
        1.,
        0.,
        180.,
    );
    adjust(
        ui,
        d,
        [974., 454., 171.],
        "偏心率",
        &mut s.ecc,
        0.01,
        0.,
        0.95,
    );
    let orbit = Command::Orbit {
        height: s.height * 1000.,
        inclination: s.inclination.to_radians(),
        ecc: s.ecc,
    };
    if d.button(
        ui,
        [795., 494., 171., 30.],
        if log.ground() {
            "起飞并入轨"
        } else {
            "调整本地轨道"
        },
        false,
        available,
    ) {
        launch(f, orbit);
    }
    if d.button(
        ui,
        [974., 494., 171., 30.],
        "自动对接空间站",
        false,
        available,
    ) {
        launch(f, Command::Dock);
    }
    if d.button(
        ui,
        [795., 530., 171., 30.],
        "定点悬停",
        false,
        available && nav::landable(state.body),
    ) {
        launch(f, Command::Hover);
    }
    if d.button(ui, [974., 530., 171., 30.], "姿态与巡航设置", false, true) {
        f.afcs_ui.tab = 3;
    }
}

fn flight_cue(log: &Journal, f: &Flight) -> String {
    let s = &log.sim;
    if s.stage == Stage::Docked {
        return "已锁定 · B 登站  Y 退离".into();
    }
    if s.paused {
        return "已暂停 · 惯性滑行".into();
    }
    if let Some(alert) = s.terrain_alert {
        return alert.into();
    }
    if s.stage == Stage::Emergency {
        return s.status.chars().take(14).collect();
    }
    if s.mode == Level::Assist && !log.ground() {
        if f.avionics.braking {
            return "制动 · 目标地速 0".into();
        }
        if let Some(h) = f.avionics.hold {
            return format!("定高  {} · U 解除", radius(h));
        }
        if f.cruise > 0. {
            return format!("辅助巡航  {:.0}% · S 退出", f.cruise * 100.);
        }
        return if f.velocity.length() < 0.5 {
            "辅助悬停 · U 定高"
        } else {
            "辅助驾驶 · 松键减速"
        }
        .into();
    }
    match s.stage {
        Stage::Nodes => {
            if let Some(node) = s.nodes.first() {
                if let Some(dv) = s.remaining {
                    return format!("执行机动  Δv {}", speed(dv.length()));
                }
                let phase = if s.aligning_node(log.utc) {
                    "对准"
                } else {
                    "滑行"
                };
                return format!(
                    "{phase} · 点火前 {}",
                    seconds(s.ignition_in(node, log.utc).max(0.))
                );
            }
        }
        Stage::Launch | Stage::Orbit => {
            return format!(
                "{}  →  {}  ·  {}",
                s.ascent_phase(),
                radius(s.altitude),
                seconds(s.eta)
            );
        }
        Stage::Atmosphere => {
            return if let Some([_, h, agl, v, vs]) = s.air {
                if vs.abs() > 0.01 {
                    format!("巡航 {} · V/S {vs:+.0}", speed(v))
                } else {
                    format!(
                        "{} {} · {}",
                        if agl > 0. { "离地" } else { "定高" },
                        radius(h),
                        speed(v)
                    )
                }
            } else {
                format!("定点悬停  ·  {}", radius(s.altitude))
            };
        }
        Stage::Rendezvous => {
            if let Some(port) = s.dock {
                let phase = if s.following.is_some() {
                    "编队"
                } else if s.separating {
                    "退离"
                } else if s.dock_final {
                    "末端对接"
                } else {
                    "交会"
                };
                return format!("{phase} · 中心距 {}", radius(port.r.distance(s.state.r)));
            }
        }
        _ => (),
    }
    if !s.status.is_empty() && s.status != "飞控工作中" {
        return s.status.chars().take(15).collect();
    }
    if s.eta > 0. {
        format!("{} · ETA {}", stage(s.stage), seconds(s.eta))
    } else if let Some(n) = s.nodes.first() {
        format!("节点  {}", seconds(n.time - log.utc))
    } else {
        format!("{}  /  Y 飞控", stage(s.stage))
    }
}

pub(super) fn overlay(d: &Deck, w: f32, h: f32, log: &Journal, f: &Flight) {
    let sim = &log.sim;
    let x = w - 240.;
    let top = if f.cockpit { 22. } else { 109. };
    let p = &sim.vehicle;
    let pro = f.afcs_ui.pro && h >= 584.;
    let warning = p.warning().or(if !p.powered {
        Some("驱动离线")
    } else if sim.stage == Stage::Emergency {
        Some("紧急避险")
    } else {
        None
    });
    let status = flight_cue(log, f);
    let extra = if h >= 650. || !pro { 52. } else { 0. };
    let panel_height = if pro { 258. } else { 79. } + extra;
    let row = top + panel_height;
    d.fill([x, row, 216., 30.], pane(210));
    d.text(x + 8., row + 15., LEFT, 11., SOFT, "Shift");
    for (i, m) in vehicle::EngineMode::ALL.into_iter().enumerate() {
        let left = x + 40. + i as f32 * 58.;
        let selected = m == p.mode;
        let color = if m == vehicle::EngineMode::Boost {
            AMBER
        } else {
            SKY
        };
        if selected {
            d.fill([left, row + 27., 54., 2.], color);
        }
        d.text(
            left + 27.,
            row + 15.,
            CENTER,
            12.,
            if selected { color } else { SOFT },
            format!("{} {}", i + 1, m.label()),
        );
    }
    clocks::glass(d, x, row + 37., log);
    d.fill([x, top, 216., panel_height], pane(204));
    d.fill(
        [x, top, 3., 27.],
        if sim.paused || warning.is_some() {
            AMBER
        } else {
            SKY
        },
    );
    if extra > 0. {
        d.rule(x + 12., top + 77., 191.);
        let vs = f.velocity.y;
        d.text(x + 12., top + 92., LEFT, 12., SOFT, "垂直速度");
        d.mono(
            x + 203.,
            top + 92.,
            RIGHT,
            13.,
            if vs < -0.1 { AMBER } else { SKY },
            format!("{vs:+.1} m/s"),
        );
        for (dx, label, value, ink) in [
            (12., "驱动", p.burn, SKY),
            (
                114.,
                "热负荷",
                p.heat,
                if p.heat > 0.84 { AMBER } else { TEXT },
            ),
        ] {
            d.text(x + dx, top + 111., LEFT, 11., SOFT, label);
            d.mono(
                x + dx + 89.,
                top + 111.,
                RIGHT,
                12.,
                ink,
                format!("{:.0}%", value * 100.),
            );
            d.gauge(x + dx, top + 121., 89., value as f32, ink);
        }
    }
    d.mono(x + 12., top + 15., LEFT, 14., SKY, mode(sim.mode));
    d.mono(
        x + 118.,
        top + 15.,
        CENTER,
        12.,
        if p.jumps_left() == 0 { AMBER } else { SKY },
        format!("EM {:.0}%", p.exotic_matter.floor()),
    );
    d.mono(
        x + 203.,
        top + 15.,
        RIGHT,
        13.,
        AMBER,
        format!("{:.1} g", p.max_accel() / 9.80665),
    );
    d.text(
        x + 12.,
        top + 39.,
        LEFT,
        12.5,
        if warning.is_some() || sim.paused || sim.terrain_alert.is_some() {
            AMBER
        } else {
            TEXT
        },
        status,
    );
    if let Some(alert) = warning {
        d.text(x + 12., top + 63., LEFT, 13., AMBER, alert);
        d.mono(
            x + 203.,
            top + 63.,
            RIGHT,
            13.,
            AMBER,
            format!("HEAT {:.0}%", p.heat * 100.),
        );
    } else {
        d.text(
            x + 12.,
            top + 63.,
            LEFT,
            12.,
            SOFT,
            if p.jumps_left() == 0 && sim.stage != Stage::Docked {
                "Y 紧急返航"
            } else if f.online {
                "联机同步"
            } else {
                "[ ] 调速"
            },
        );
        d.text(
            x + 203.,
            top + 63.,
            RIGHT,
            12.,
            SKY,
            if sim.stage == Stage::Idle && !sim.paused {
                if sim.mode == Level::Assist && !log.ground() {
                    "X 制动"
                } else {
                    "Y 飞控"
                }
            } else if sim.paused {
                r"\ 恢复任务"
            } else {
                r"\ 暂停任务"
            },
        );
    }
    if pro {
        let b = navball::vectors(log, f);
        navball::draw(d, x + 108., top + 155. + extra, 70., &b);
        d.mono(
            x + 108.,
            top + 241. + extra,
            CENTER,
            13.,
            TEXT,
            format!("{}   {}", f.afcs_ui.reference.label(), speed(b.speed)),
        );
    }
}

fn controls(ui: &mut Ui, d: &Deck, log: &Journal, f: &mut Flight) {
    let sim = &log.sim;
    let a = &mut f.afcs_ui.settings;
    d.glass([24., 132., 514., 438.], SKY);
    d.text(43., 156., LEFT, 15., SKY, "姿态保持   /   SAS");
    for (i, (name, aim)) in [
        ("自动稳姿", Aim::Free),
        ("消旋", Aim::Kill),
        ("惯性锁定", Aim::Hold),
        ("地表姿态", Aim::Surface),
        ("顺行", Aim::Prograde),
        ("逆行", Aim::Retrograde),
        ("法向", Aim::Normal),
        ("反法向", Aim::AntiNormal),
        ("径向向外", Aim::Radial),
        ("径向向内", Aim::AntiRadial),
        ("朝向目标", Aim::Target),
        ("背离目标", Aim::Away),
    ]
    .into_iter()
    .enumerate()
    {
        if d.button(
            ui,
            [
                42. + 121. * (i % 4) as f32,
                183. + 48. * (i / 4) as f32,
                113.,
                39.,
            ],
            name,
            sim.aim == aim,
            true,
        ) {
            f.command = Some(Command::Aim(aim));
        }
    }
    if d.button(
        ui,
        [42., 331., 476., 36.],
        "对准下一机动节点",
        sim.aim == Aim::Node,
        !sim.nodes.is_empty(),
    ) {
        f.command = Some(Command::Aim(Aim::Node));
    }
    adjust(
        ui,
        d,
        [42., 391., 153.],
        "航向 °",
        &mut a.heading,
        1.,
        0.,
        360.,
    );
    adjust(
        ui,
        d,
        [204., 391., 153.],
        "俯仰 °",
        &mut a.pitch,
        1.,
        -90.,
        90.,
    );
    adjust(
        ui,
        d,
        [366., 391., 152.],
        "滚转 °",
        &mut a.bank,
        1.,
        -180.,
        180.,
    );
    if d.button(
        ui,
        [42., 436., 476., 37.],
        "保持自定义姿态",
        matches!(sim.aim, Aim::Custom(..)),
        true,
    ) {
        f.command = Some(Command::Aim(Aim::Custom(
            a.heading.to_radians(),
            a.pitch.to_radians(),
            a.bank.to_radians(),
        )));
    }
    d.paragraph(
        43.,
        496.,
        472.,
        14.,
        "姿态以舰首为准。自定义航向也用于大气巡航。切换到手动模式可接管姿态和推力。",
    );
    d.glass([557., 132., 603., 246.], SKY);
    d.text(575., 156., LEFT, 15., SKY, "巡航   /   地表参考");
    if d.button(
        ui,
        [576., 182., 161., 32.],
        if a.agl {
            "随地形  AGL"
        } else {
            "海拔  ASL"
        },
        a.agl,
        true,
    ) {
        a.agl = !a.agl;
    }
    adjust(
        ui,
        d,
        [744., 182., 395.],
        "目标高度  m",
        &mut a.air_height,
        50.,
        5.,
        1e6,
    );
    adjust(
        ui,
        d,
        [576., 223., 277.],
        "巡航速度  m/s",
        &mut a.speed,
        10.,
        0.,
        2e4,
    );
    adjust(
        ui,
        d,
        [862., 223., 277.],
        "垂直速度  m/s",
        &mut a.vertical,
        1.,
        -500.,
        500.,
    );
    if d.button(
        ui,
        [576., 266., 563., 37.],
        &format!("按航向 {:.1}° 巡航", a.heading),
        true,
        true,
    ) {
        f.command = Some(Command::Air {
            heading: a.heading.to_radians(),
            height: a.air_height,
            agl: a.agl,
            speed: a.speed,
            vertical: a.vertical,
        });
        f.panel = Panel::None;
    }
    for (i, (label, command)) in [
        ("悬停", Command::Hover),
        ("盘旋", Command::Loiter),
        ("返航", Command::Return),
    ]
    .into_iter()
    .enumerate()
    {
        if d.button(
            ui,
            [576. + 190. * i as f32, 317., 183., 39.],
            label,
            false,
            true,
        ) {
            launch(f, command);
        }
    }
    d.glass([557., 397., 603., 173.], SKY);
    let locked = sim.stage == Stage::Docked;
    let b = sim.state.body;
    let station = dynamics::station(b, log.utc);
    let peer = sim.following.is_some();
    let target = sim
        .dock
        .filter(|d| nav::system(d.body) == nav::system(b))
        .map_or(station, |d| d.relative(b, log.utc));
    let delta = sim.state.r - target.r;
    let dv = sim.state.v - target.v;
    let title = if peer {
        "联机飞船 · 编队伴飞".to_owned()
    } else {
        format!(
            "{}轨道站   /   {:.1} km",
            BODIES[b].name,
            (station.r.length() - BODIES[b].radius) / 1000.
        )
    };
    d.text(575., 423., LEFT, 15., SKY, title);
    if d.button(ui, [991., 410., 148., 29.], "查看空间站轨道", false, true) {
        f.afcs_ui.tab = 1;
        f.afcs_ui.map.focus_station(log);
    }
    d.mono(
        576.,
        458.,
        LEFT,
        14.,
        TEXT,
        format!(
            "RNG {}    ΔV {}    CLS {}",
            radius(delta.length()),
            speed(dv.length()),
            speed(-dv.dot(delta.normalize_or_zero()))
        ),
    );
    let cue = if locked {
        "机械锁定   ·   返回驾驶后按 B 进入空间站".to_owned()
    } else if sim.separating {
        "退出接口，退至 500 m 后恢复自由滑行".to_owned()
    } else if !peer && delta.length() < 3500. {
        let axis = station.r.normalize();
        format!(
            "接口轴向 {:+.2} m    横向 {:.2} m    偏角 {:.2}°",
            delta.dot(axis) - dynamics::STANDOFF,
            delta.reject_from_normalized(axis).length(),
            (sim.vehicle.attitude * DVec3::Z)
                .angle_between(axis)
                .to_degrees()
        )
    } else if f.leader.is_some() {
        "对接目标为空间站，伴飞将跟随附近队友。".to_owned()
    } else {
        "自动匹配轨道面与相位，进近前在站外 500 m 对准。".to_owned()
    };
    d.text(576., 484., LEFT, 13., if locked { SKY } else { SOFT }, cue);
    for (i, (label, command)) in [
        ("自动交会对接", Command::Dock),
        (
            if f.leader.is_some() {
                "队友伴飞"
            } else {
                "空间站伴飞"
            },
            Command::Formation,
        ),
        ("解除对接", Command::Undock),
    ]
    .into_iter()
    .enumerate()
    {
        if d.button(
            ui,
            [576. + 190. * i as f32, 506., 183., 42.],
            label,
            if locked { i == 2 } else { i == 0 },
            !sim.separating && (i == 2) == locked,
        ) {
            launch(f, command);
        }
    }
}

fn light_event(log: &Journal, rise: bool) -> Option<f64> {
    let p = log.ship;
    let span = match p.body {
        0 => 175.94,
        1 => 116.75,
        3 => 29.53,
        _ => BODIES[p.body].day.abs(),
    } * 86400.;
    let light = |t| (nav::sun(p.body, t).dot(p.up) > 0.) == rise;
    let mut prev = light(log.utc);
    for i in 1..=256 {
        let mut hi = log.utc + i as f64 * span / 256.;
        let next = light(hi);
        if !prev && next {
            let mut lo = hi - span / 256.;
            for _ in 0..20 {
                let mid = (hi + lo) * 0.5;
                if light(mid) {
                    hi = mid;
                } else {
                    lo = mid;
                }
            }
            return Some(hi);
        }
        prev = next;
    }
    None
}
fn systems(ui: &mut Ui, d: &Deck, log: &Journal, f: &mut Flight) {
    let sim = &log.sim;
    let b = &sim.vehicle;
    d.glass([24., 132., 550., 438.], SKY);
    d.text(42., 157., LEFT, 16., SKY, "曲率驱动   /   WARP");
    d.text(
        403.,
        157.,
        RIGHT,
        14.,
        SKY,
        format!(
            "{} · 前向 {:.1} g",
            b.active_label(),
            b.max_accel() / 9.80665
        ),
    );
    if d.button(
        ui,
        [420., 143., 136., 30.],
        if b.tripped && b.powered {
            "冷却锁定"
        } else if b.powered {
            "曲率驱动已接通"
        } else {
            "曲率驱动已断开"
        },
        b.powered,
        true,
    ) {
        f.command = Some(Command::Power(!b.powered));
    }
    for (i, (label, val)) in [
        ("总质量", format!("{:.2} t", b.mass() / 1e3)),
        ("货载", format!("{:.2} t", b.cargo / 1e3)),
        ("可跃迁", format!("{} 次", b.jumps_left())),
        ("场功率", format!("{:.2} TW", b.power)),
        ("等效推力", format!("{:.1} kN", b.thrust / 1e3)),
        (
            "垂直推重比",
            format!("{:.2}", b.lift_accel() / BODIES[log.ship.body].gravity),
        ),
        ("马赫", format!("{:.2}", b.mach)),
        (
            "迎角 / 侧滑",
            format!("{:.1}° / {:.1}°", b.aoa.to_degrees(), b.slip.to_degrees()),
        ),
        ("热流密度", format!("{:.2} MW/m²", b.heating)),
        ("结构健康", format!("{:.1}%", b.integrity * 100.)),
    ]
    .into_iter()
    .enumerate()
    {
        let x = 42. + 265. * (i % 2) as f32;
        let y = 202. + 30. * (i / 2) as f32;
        d.text(x, y, LEFT, 13., SOFT, label);
        d.mono(x + 247., y, RIGHT, 14., TEXT, val);
    }
    d.rule(42., 347., 513.);
    d.text(42., 372., LEFT, 15., SKY, "主动热防护   /   THERMAL");
    d.text(
        554.,
        372.,
        RIGHT,
        14.,
        if b.warning().is_some() { AMBER } else { SKY },
        format!(
            "场强 {:.0}%    储热 {:.0}%    {}",
            b.field_strength() * 100.,
            b.storage_fraction() * 100.,
            b.warning()
                .unwrap_or(if b.shield { "在线" } else { "离线" })
        ),
    );
    let fractions = b.temperatures_normalized();
    for (i, label) in [
        "反应堆",
        "曲率线圈",
        "船体装甲",
        "驾驶舱",
        "热防护层",
        "冷却回路",
    ]
    .into_iter()
    .enumerate()
    {
        let x = 42. + 265. * (i % 2) as f32;
        let y = 405. + 30. * (i / 2) as f32;
        d.text(x, y, LEFT, 13., SOFT, label);
        d.mono(
            x + 246.,
            y,
            RIGHT,
            15.,
            if fractions[i] > 0.84 { AMBER } else { TEXT },
            format!("{:.1} K", b.temperature[i]),
        );
    }
    for (i, (label, level)) in [
        ("热负荷", b.heat),
        ("奇异物质", b.exotic_matter / b.capacity()),
    ]
    .into_iter()
    .enumerate()
    {
        let y = 505. + 32. * i as f32;
        d.text(42., y, LEFT, 14., TEXT, label);
        d.gauge(
            135.,
            y - 3.,
            340.,
            level as f32,
            if (i == 0 && level > 0.85) || (i == 1 && b.jumps_left() == 0) {
                AMBER
            } else {
                SKY
            },
        );
        d.mono(553., y, RIGHT, 14., TEXT, format!("{:.1}%", level * 100.));
    }

    d.glass([592., 132., 568., 438.], SKY);
    d.text(
        611.,
        157.,
        LEFT,
        16.,
        SKY,
        if f.online {
            if f.room_fast {
                "联机时钟   /   全体 5×"
            } else if f.fast_vote {
                "联机时钟   /   等待全员同意"
            } else {
                "联机时钟   /   停泊后可申请 5×"
            }
        } else {
            "宇宙时钟   /   UT"
        },
    );
    let cap = dynamics::warp_limit(log, f);
    let display = if f.online {
        format!("{:.1} s", log.utc)
    } else {
        format!(
            "安全上限 {}   ·   实际 {}",
            clocks::rate(dynamics::RATES[cap]),
            clocks::rate(sim.actual)
        )
    };
    d.mono(1140., 157., RIGHT, 14., SOFT, display);
    for (i, &rate) in dynamics::RATES.iter().enumerate() {
        let label = if rate >= 1e6 {
            "1M×".into()
        } else if rate >= 1000. {
            format!("{}k×", rate / 1000.)
        } else {
            format!("{rate}×")
        };
        if d.button(
            ui,
            [
                611. + 107. * (i % 5) as f32,
                185. + 43. * (i / 5) as f32,
                101.,
                36.,
            ],
            &label,
            if f.online && f.fast_vote {
                i == 2
            } else {
                if sim.auto_warp {
                    sim.warp.min(cap) == i
                } else {
                    sim.warp == i
                }
            },
            !f.online || i == 0 || (f.online && i == 2 && squad::can_accelerate(log, f)),
        ) {
            if f.online {
                f.fast_vote = i == 2;
            } else {
                f.command = Some(Command::Warp(i));
            }
        }
    }
    let wait = &mut f.afcs_ui.settings.wait;
    adjust(
        ui,
        d,
        [611., 281., 344.],
        "等待  s",
        wait,
        60.,
        1.,
        315576000.,
    );
    if d.button(
        ui,
        [965., 281., 174., 32.],
        "加速指定时长",
        false,
        !f.online,
    ) {
        f.command = Some(Command::Until(log.utc + *wait));
    }
    for (i, (label, when)) in [
        (
            "下一次点火",
            sim.nodes
                .first()
                .map(|n| log.utc + sim.ignition_in(n, log.utc)),
        ),
        ("预计抵达", (sim.eta > 0.).then_some(log.utc + sim.eta)),
    ]
    .into_iter()
    .enumerate()
    {
        if d.button(
            ui,
            [611. + 268. * i as f32, 324., 260., 34.],
            label,
            false,
            !f.online && when.is_some_and(|t| t > log.utc),
        ) && let Some(t) = when
        {
            f.command = Some(Command::Until(t));
        }
    }
    for (i, label) in ["当地日出", "当地日落"].into_iter().enumerate() {
        if d.button(
            ui,
            [611. + 268. * i as f32, 367., 260., 34.],
            label,
            false,
            !f.online && log.ground(),
        ) {
            if let Some(t) = light_event(log, i == 0) {
                f.command = Some(Command::Until(t));
            } else {
                f.notify("本地下一昼夜无对应天象");
            }
        }
    }
    if d.button(
        ui,
        [611., 410., 205., 35.],
        if sim.auto_warp || f.auto_pace {
            "自动调速已启用"
        } else {
            "启用自动调速"
        },
        sim.auto_warp || f.auto_pace,
        !f.online && sim.stage != Stage::Docked,
    ) {
        f.command = Some(Command::AutoWarp);
    }
    d.text(
        831.,
        427.,
        LEFT,
        13.,
        SOFT,
        if f.online {
            "联机由房间统一调速".into()
        } else if let Some(t) = sim.stop_at {
            format!("剩余 {}", seconds(t - log.utc))
        } else if sim.dock_final || sim.stage == Stage::Rendezvous {
            "交会距离限制倍率".into()
        } else if sim.vehicle.tripped || sim.vehicle.heat >= 0.84 || sim.vehicle.pressure >= 50000.
        {
            "温度或动压限制倍率".into()
        } else if sim.stage == Stage::Nodes && cap <= 3 {
            "点火前自动降速，燃烧时保持 1×".into()
        } else if cap < 9 {
            format!(
                "高度或接近速度限速 · 请求 {}×",
                dynamics::RATES[sim.warp.min(9)]
            )
        } else {
            "实际倍率取决于物理计算量".into()
        },
    );
    d.rule(611., 456., 528.);
    d.text(611., 478., LEFT, 15., SKY, "船舱   /   DECK");
    if d.button(
        ui,
        [611., 502., 260., 41.],
        if sim.artificial {
            "人工重力  ON"
        } else {
            "人工重力  OFF"
        },
        sim.artificial,
        true,
    ) {
        f.command = Some(Command::Artificial(!sim.artificial));
    }
    if d.button(
        ui,
        [879., 502., 260., 41.],
        if sim.boots {
            "磁力靴  ON"
        } else {
            "磁力靴  OFF"
        },
        sim.boots,
        true,
    ) {
        f.command = Some(Command::Boots(!sim.boots));
    }
}

pub(in crate::voyage) fn shortcuts(keys: &ButtonInput<KeyCode>, f: &mut Flight, log: &Journal) {
    use KeyCode::*;
    let s = &log.sim;
    if keys.any_pressed([ShiftLeft, ShiftRight])
        && let Some(index) = [Digit1, Digit2, Digit3]
            .iter()
            .position(|&k| keys.just_pressed(k))
    {
        f.command = Some(Command::Engine(vehicle::EngineMode::ALL[index]));
        return;
    }
    if keys.just_pressed(KeyU) {
        avionics::toggle_hold(f, log);
        return;
    }
    if keys.just_pressed(Backslash) && (s.stage != Stage::Idle || s.paused || s.can_resume_route())
    {
        f.command = Some(if s.paused || s.can_resume_route() {
            Command::Resume
        } else {
            Command::Pause
        });
    } else if keys.just_pressed(BracketLeft) || keys.just_pressed(BracketRight) {
        if f.online {
            f.notify("停泊后在动力与时钟申请全员 5×");
        } else {
            f.command = Some(Command::Warp(
                if keys.pressed(ShiftLeft) || keys.pressed(ShiftRight) {
                    0
                } else if keys.just_pressed(BracketLeft) {
                    s.warp.saturating_sub(1)
                } else {
                    (s.warp + 1).min(dynamics::RATES.len() - 1)
                },
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, PointerButton, RawInput};

    #[test]
    fn hold_shortcut_and_flight_cues_follow_authority() {
        let mut log = Journal::new(2);
        let mut f = Flight::default();
        let mut keys = ButtonInput::default();
        keys.press(KeyCode::KeyU);
        shortcuts(&keys, &mut f, &log);
        assert_eq!(f.avionics.hold, Some(log.ship.altitude));
        assert!(flight_cue(&log, &f).contains("定高"));
        shortcuts(&keys, &mut f, &log);
        assert_eq!(f.avionics.hold, None);
        log.sim.mode = Level::Autopilot;
        log.sim.stage = Stage::Launch;
        shortcuts(&keys, &mut f, &log);
        assert_eq!(f.avionics.hold, None);
        log.sim.paused = true;
        assert!(flight_cue(&log, &f).contains("滑行"));
    }

    fn click_panel(pass: &Passport, f: &mut Flight, x: f32, y: f32) {
        drag_panel(pass, f, x, y, 0.);
    }
    fn drag_panel(pass: &Passport, f: &mut Flight, x: f32, y: f32, dx: f32) {
        let ctx = egui::Context::default();
        let size = if f.panel == Panel::Afcs {
            vec2(1184., 680.)
        } else {
            vec2(1056., 572.)
        };
        let viewport = Box2::from_min_size(Pos2::ZERO, size + vec2(28., 28.));
        let mut frame = |events| {
            let mut output = ctx.run_ui(
                RawInput {
                    screen_rect: Some(viewport),
                    events,
                    ..default()
                },
                |_| console(&ctx, viewport, pass, f, None),
            );
            output.textures_delta.clear();
        };
        frame(vec![]);
        frame(vec![]);
        let pos = viewport.min + vec2(14. + x, 14. + y);
        let button = |pressed, pos| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: default(),
        };
        frame(vec![Event::PointerMoved(pos), button(true, pos)]);
        let end = pos + vec2(dx, 0.);
        if dx != 0. {
            frame(vec![Event::PointerMoved(end)]);
        }
        frame(vec![button(false, end)]);
    }

    #[test]
    fn cockpit_drag_edits_delta_v_and_power_and_pacing_is_always_visible() {
        let mut p = Passport::preview("earth", false);
        let mut f = Flight {
            panel: Panel::Afcs,
            ..default()
        };
        dynamics::initialize(&mut p.log, &mut f);
        for tab in [0, 1, 2, 3, 4] {
            f.afcs_ui.tab = tab;
            click_panel(&p, &mut f, 810., 35.);
            assert!(matches!(f.command.take(), Some(Command::AutoWarp)));
        }
        f.afcs_ui.tab = 1;
        drag_panel(&p, &mut f, 780., 460., 74.);
        assert!(matches!(f.command.take(), Some(Command::NodePower(50))));
        drag_panel(&p, &mut f, 820., 270., 60.);
        click_panel(&p, &mut f, 887., 382.);
        let Some(Command::Nodes(q, false)) = f.command.take() else {
            panic!("drag not saved")
        };
        assert_eq!(q[0].dv.x, 12.);
    }

    #[test]
    fn rescue_panel_requires_separate_confirmation() {
        let mut p = Passport::preview("earth", false);
        let mut f = Flight {
            panel: Panel::Afcs,
            ..default()
        };
        dynamics::initialize(&mut p.log, &mut f);
        p.log.sim.vehicle.exotic_matter = 0.;
        click_panel(&p, &mut f, 620., 643.);
        assert!(f.afcs_ui.rescue_confirm && f.command.is_none());
        click_panel(&p, &mut f, 800., 630.);
        assert!(!f.afcs_ui.rescue_confirm && f.command.is_none());
        click_panel(&p, &mut f, 620., 643.);
        click_panel(&p, &mut f, 1000., 630.);
        assert!(matches!(f.command, Some(Command::Rescue)));
    }

    #[test]
    fn node_panel_edits_second_burn_only_on_save() {
        let mut p = Passport::preview("earth", false);
        let mut f = Flight {
            panel: Panel::Afcs,
            ..default()
        };
        dynamics::initialize(&mut p.log, &mut f);
        p.log.sim.nodes = (1..=2)
            .map(|i| orbital::Node {
                time: p.log.utc + i as f64 * 120.,
                dv: DVec3::X * 10.,
            })
            .collect();
        f.afcs_ui.tab = 1;
        click_panel(&p, &mut f, 760., 194.);
        click_panel(&p, &mut f, 1000., 270.);
        assert!(f.command.is_none());
        click_panel(&p, &mut f, 887., 382.);
        let Some(Command::Nodes(q, false)) = f.command.take() else {
            panic!("save did not publish the draft")
        };
        assert_eq!(q.len(), 2);
        assert_eq!(q[0].dv.x, 10.);
        assert_eq!(q[1].dv.x, 11.);
    }

    #[test]
    fn engine_presets_are_directly_selectable_on_every_tab() {
        let p = Passport::preview("earth", false);
        let mut f = Flight {
            panel: Panel::Afcs,
            ..default()
        };
        for tab in [0, 3, 4] {
            f.afcs_ui.tab = tab;
            for (i, m) in vehicle::EngineMode::ALL.into_iter().enumerate() {
                click_panel(&p, &mut f, 490. + 83. * i as f32, 95.);
                assert!(matches!(f.command.take(),Some(Command::Engine(actual)) if actual==m));
            }
        }
    }
    #[test]
    fn pilot_can_take_over_and_select_warp() {
        let mut p = Passport::preview("earth", false);
        let mut f = Flight {
            panel: Panel::Afcs,
            target: 3,
            ..default()
        };
        dynamics::initialize(&mut p.log, &mut f);
        click_panel(&p, &mut f, 59., 98.);
        assert!(matches!(
            f.command.take(),
            Some(Command::Mode(Level::Manual))
        ));
        click_panel(&p, &mut f, 630., 35.);
        assert_eq!(f.afcs_ui.tab, 4);
        click_panel(&p, &mut f, 750., 200.);
        assert!(matches!(f.command.take(), Some(Command::Warp(1))));
        p.log.sim.stage = Stage::Approach;
        click_panel(&p, &mut f, 806., 628.);
        assert!(matches!(f.command.take(), Some(Command::Pause)));
        p.log.sim.paused = true;
        click_panel(&p, &mut f, 806., 628.);
        assert!(matches!(f.command.take(), Some(Command::Resume)));
        click_panel(&p, &mut f, 1060., 628.);
        assert!(matches!(
            f.command.take(),
            Some(Command::Mode(Level::Manual))
        ));
        assert!(f.panel == Panel::None);
    }

    #[test]
    fn landing_uses_the_remote_globe_click_instead_of_the_landmark() {
        let mut p = Passport::preview("earth", false);
        let site = sites::get(3, 0);
        let mut f = Flight {
            panel: Panel::Planet,
            target: 2,
            globe: atlas::Globe::at(3, site),
            ..default()
        };
        dynamics::initialize(&mut p.log, &mut f);
        click_panel(&p, &mut f, 470., 280.);
        click_panel(&p, &mut f, 920., 432.);
        let Some(Command::Go {
            body: 3,
            land: true,
            hover: true,
            lat,
            lon,
        }) = f.command
        else {
            panic!("missing landing command")
        };
        let offset = nav::normal(lat, lon).angle_between(nav::normal(site.lat, site.lon));
        assert!((0.30..0.38).contains(&offset), "{offset}");
        assert_eq!(f.target, 3);
        assert!(f.panel == Panel::None);
    }

    #[test]
    fn bracket_shortcuts_respect_network_clock_and_limit() {
        let mut p = Passport::preview("earth", false);
        let mut f = Flight::default();
        let mut keys = ButtonInput::default();
        keys.press(KeyCode::BracketRight);
        p.log.sim.warp = 9;
        shortcuts(&keys, &mut f, &p.log);
        assert!(matches!(f.command.take(), Some(Command::Warp(9))));
        keys.press(KeyCode::ShiftLeft);
        shortcuts(&keys, &mut f, &p.log);
        assert!(matches!(f.command.take(), Some(Command::Warp(0))));
        f.online = true;
        shortcuts(&keys, &mut f, &p.log);
        assert!(f.command.is_none());
    }
}
