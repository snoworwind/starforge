//! Flight computer. All changes to the physical state are validated and
//! applied in the same place as the cockpit and keyboard inputs.
use super::*;
use dynamics::{Aim, Command, Mode as Level, Stage};
use std::sync::{Arc, OnceLock};

#[derive(Default)]
pub(in crate::voyage) struct AfcsUi {
    pub tab: usize,
    pub pro: bool,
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
        "飞行计算机",
        "轨道与节点",
        "转移窗口",
        "姿态与巡航",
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
    if d.button(ui, [744., 16., 108., 37.], "星图   M", false, true) {
        f.action = Some(Action::Chart);
    }
    if d.button(ui, [860., 16., 112., 37.], "地图   T", false, true) {
        f.globe = default();
        f.panel = Panel::Planet;
    }
    if d.button(
        ui,
        [980., 16., 180., 37.],
        "返回驾驶   Y / Esc",
        false,
        true,
    ) {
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
            [24. + 138. * i as f32, 79., 130., 34.],
            mode(m),
            sim.mode == m,
            true,
        ) {
            f.command = Some(Command::Mode(m));
        }
    }
    clocks::panel(d, log);
    d.text(
        582.,
        85.,
        LEFT,
        12.,
        SOFT,
        BODIES[log.ship.body]
            .name
            .chars()
            .take(7)
            .collect::<String>(),
    );
    d.text(
        582.,
        105.,
        LEFT,
        12.,
        SKY,
        format!(
            "→ {}",
            BODIES[f.target].name.chars().take(7).collect::<String>()
        ),
    );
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
                "已暂停"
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
    let danger = v
        .warning()
        .unwrap_or(if v.powered { "" } else { "推进器离线" });
    let tip = if !danger.is_empty() {
        danger
    } else if !f.notice.is_empty() {
        &f.notice
    } else {
        "数值框可横拖、滚轮或单击左右半区   ·   Shift 粗调    Ctrl 微调"
    };
    d.text(
        24.,
        647.,
        LEFT,
        13.,
        if danger.is_empty() { SOFT } else { AMBER },
        tip.chars().take(44).collect::<String>(),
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
    if d.button(
        ui,
        [750., 606., 124., 48.],
        if sim.paused {
            "恢复任务"
        } else {
            "暂停任务"
        },
        false,
        sim.stage != Stage::Idle || sim.paused,
    ) {
        f.command = Some(if sim.paused {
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
    navball::draw(d, 200., 309., 115., &ball);
    d.mono(200., 446., CENTER, 19., TEXT, speed(ball.speed));
    for (i, r) in [Surface, Orbit, Target].into_iter().enumerate() {
        if d.button(
            ui,
            [38. + 111. * i as f32, 467., 103., 31.],
            r.label(),
            r == f.afcs_ui.reference,
            true,
        ) {
            f.afcs_ui.reference = r;
        }
    }
    d.mono(
        200.,
        518.,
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
        546.,
        CENTER,
        12.,
        SOFT,
        "圆 顺行   △ 法向   □ 径向   ◇ 目标   × 反向",
    );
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
        ("垂直速度", speed(closing)),
        ("远地点  Ap", radius(e.apo - radius0)),
        ("近地点  Pe", radius(e.peri - radius0)),
        (
            "倾角 / 偏心率",
            format!("{:.2}°  /  {:.4}", e.inclination.to_degrees(), e.ecc),
        ),
        ("周期", seconds(e.period)),
        ("可用 Δv", speed(b.dv())),
        ("推进剂", format!("{:.2} t", b.fuel / 1000.)),
        ("推力", format!("{:.1} kN", b.thrust / 1000.)),
        (
            "动压 / 过载",
            format!("{:.2} kPa  /  {:.2} g", b.pressure / 1000., b.load),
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
    d.glass([780., 132., 380., 438.], SKY);
    d.text(798., 157., LEFT, 15., SKY, "航程   /   常规推进");
    let s = &mut f.afcs_ui.settings;
    adjust(
        ui,
        d,
        [795., 185., 350.],
        "目标轨道高度  km",
        &mut s.height,
        10.,
        0.5,
        1e8,
    );
    adjust(
        ui,
        d,
        [795., 224., 171.],
        "倾角 °",
        &mut s.inclination,
        1.,
        0.,
        180.,
    );
    adjust(
        ui,
        d,
        [974., 224., 171.],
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
        [795., 265., 350., 37.],
        "起飞并入轨  /  调整本地轨道",
        false,
        true,
    ) {
        launch(f, orbit);
    }
    d.rule(797., 320., 346.);
    let t = f.target;
    let site = sites::get(t, f.site());
    let same = nav::system(t) == nav::system(state.body);
    d.text(
        798.,
        343.,
        LEFT,
        16.,
        TEXT,
        format!("{}  /  {}", BODIES[t].name, site.label),
    );
    if d.button(ui, [795., 365., 171., 35.], "选择天体", false, true) {
        f.action = Some(Action::Chart);
    }
    if d.button(
        ui,
        [974., 365., 171., 35.],
        "选择地表坐标",
        false,
        nav::landable(t),
    ) {
        f.globe = atlas::Globe::at(t, site);
        f.panel = Panel::Planet;
    }
    for (i, label) in ["飞往目标", "自动着陆"].into_iter().enumerate() {
        if d.button(
            ui,
            [795. + 179. * i as f32, 409., 171., 38.],
            label,
            true,
            same && (i == 0 || nav::landable(t)),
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
        [795., 457., 350., 34.],
        "快速跃迁   /   标记引导",
        false,
        !log.ground() && log.walker.is_none(),
    ) {
        f.panel = Panel::Chart;
        f.action = Some(Action::Travel);
    }
    d.paragraph(
        796.,
        505.,
        342.,
        13.,
        if !same {
            "跨恒星系须使用跃迁。起飞后标记航点，对准菱形并按 J。"
        } else {
            "常规航行使用实际推力。可在「转移窗口」比较成本，或在「轨道与节点」编排机动。"
        },
    );
}

pub(super) fn overlay(d: &Deck, w: f32, h: f32, log: &Journal, f: &Flight) {
    let sim = &log.sim;
    let x = w - 240.;
    let top = if f.cockpit { 22. } else { 109. };
    let p = &sim.vehicle;
    let pro = f.afcs_ui.pro && h >= 584.;
    let warning = p.warning().or(if !p.powered {
        Some("推进离线")
    } else if sim.stage == Stage::Emergency {
        Some("紧急避险")
    } else {
        None
    });
    let status = if sim.stage == Stage::Docked {
        "已锁定 · B 登站  Y 退离".to_owned()
    } else if sim.paused {
        "任务暂停 · 仍在滑行".to_owned()
    } else if !sim.status.is_empty() && sim.status != "飞控工作中" {
        sim.status.chars().take(15).collect()
    } else if let Some(n) = sim.nodes.first() {
        format!("点火  {}", seconds(n.time - log.utc))
    } else if sim.eta > 0. {
        format!("{}   ETA {}", stage(sim.stage), seconds(sim.eta))
    } else {
        format!("{}   /   Y 飞控", stage(sim.stage))
    };
    clocks::glass(d, x, top + if pro { 265. } else { 86. }, log);
    d.fill([x, top, 216., if pro { 258. } else { 79. }], pane(192));
    d.mono(x + 12., top + 15., LEFT, 14., SKY, mode(sim.mode));
    d.mono(
        x + 203.,
        top + 15.,
        RIGHT,
        13.,
        AMBER,
        BODIES[log.ship.body].name,
    );
    d.text(
        x + 12.,
        top + 39.,
        LEFT,
        12.5,
        if warning.is_some() || sim.paused {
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
            if f.online {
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
                "Y 飞控"
            } else if sim.paused {
                r"\ 恢复任务"
            } else {
                r"\ 暂停任务"
            },
        );
    }
    if pro {
        let b = navball::vectors(log, f);
        navball::draw(d, x + 108., top + 155., 70., &b);
        d.mono(
            x + 108.,
            top + 241.,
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
        ("自由", Aim::Free),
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
    d.text(42., 157., LEFT, 16., SKY, "动力总线   /   ENG");
    if d.button(ui, [299., 143., 112., 30.], b.mode.label(), false, true) {
        f.command = Some(Command::Engine(b.mode.next()));
    }
    if d.button(
        ui,
        [420., 143., 136., 30.],
        if b.tripped && b.powered {
            "冷却锁定"
        } else if b.powered {
            "推进已接通"
        } else {
            "推进已断开"
        },
        b.powered,
        true,
    ) {
        f.command = Some(Command::Power(!b.powered));
    }
    for (i, (label, val)) in [
        ("总质量", format!("{:.2} t", b.mass() / 1e3)),
        ("货载", format!("{:.2} t", b.cargo / 1e3)),
        ("比冲", format!("{:.0} s", b.isp())),
        ("功率", format!("{:.2} TW", b.power)),
        ("推力", format!("{:.1} kN", b.thrust / 1e3)),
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
        "推进系统",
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
    for (i, (label, level)) in [("热负荷", b.heat), ("推进剂", b.fuel / b.capacity())]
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
            if i == 0 && level > 0.85 { AMBER } else { SKY },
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
    d.mono(1140., 157., RIGHT, 14., SOFT, format!("{:.1} s", log.utc));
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
                sim.warp == i
            },
            !f.online || i == 0 || (i == 2 && squad::can_accelerate(log, f)),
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
        ("下一次点火", sim.nodes.first().map(|n| n.time)),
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
    d.text(
        611.,
        427.,
        LEFT,
        13.,
        SOFT,
        format!(
            "{}    ·    接近危险或关键机动时自动降速",
            sim.stop_at.map_or("自由加速".into(), |t| format!(
                "剩余 {}",
                seconds(t - log.utc)
            ))
        ),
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
    if keys.just_pressed(Backslash) && (s.stage != Stage::Idle || s.paused) {
        f.command = Some(if s.paused {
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

    fn click_panel(pass: &Passport, f: &mut Flight, x: f32, y: f32) {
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
        let button = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: default(),
        };
        frame(vec![Event::PointerMoved(pos), button(true)]);
        frame(vec![button(false)]);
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
