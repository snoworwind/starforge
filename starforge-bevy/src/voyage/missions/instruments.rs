//! Optional, manually operated instruments. No implicit R scan, steering,
//! throttle change, or retroactive credit towards a fresh survey batch.
use super::*;
mod field;
mod glass;
mod sky;
use field::Field;
pub(in crate::voyage) use glass::draw;
use sky::{Observation, SpectrumFit};

const SPEED: f32 = 5.;
const CONE: f64 = 2.;
const STABLE: f64 = 1.2;
const RESET: f32 = 1.5;
const EXPOSURE: f32 = 3.;

// Gaussian antenna power with the half-power point at the edge of the
// acquisition cone. Integrate beam-weighted seconds over the actual slews.
fn gain(error: f64) -> f64 {
    (-(error / CONE).powi(2)).exp2()
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Pulse {
    obs: Observation,
    effective: f64,
}
impl Pulse {
    fn valid(self, b: usize) -> bool {
        self.obs.valid(b)
            && self.obs.error() <= CONE + 1e-5
            && (f64::from(EXPOSURE) * 0.5 - 1e-5..=f64::from(EXPOSURE) + 1e-5)
                .contains(&self.effective)
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Records {
    pulse: [Option<Pulse>; crate::voyage::PORT_COUNT],
    lines: [Option<SpectrumFit>; crate::voyage::PORT_COUNT],
    stations: Box<[Field; sites::TOTAL]>,
}

fn slot(b: usize, i: usize) -> usize {
    sites::flag(b, i).trailing_zeros() as usize
}

impl Records {
    pub(super) fn valid(&self, log: &Journal) -> bool {
        (0..crate::voyage::PORT_COUNT).all(|b| {
            let visited = log.visits & (1 << b) != 0;
            self.pulse[b].is_none_or(|o| visited && o.valid(b))
                && self.lines[b].is_none_or(|o| visited && o.valid(b))
                && (0..sites::count(b)).all(|i| {
                    let station = self.stations[slot(b, i)];
                    (visited || station.count() == 0) && station.valid(b, i)
                })
        })
    }
    pub(super) fn signal(&self, b: usize) -> bool {
        self.pulse[b].is_some()
    }
    pub(super) fn spectrum(&self, b: usize) -> bool {
        self.lines[b].is_some()
    }
    pub(super) fn array(&self, b: usize, i: usize) -> bool {
        self.stations[slot(b, i)].count() == 3
    }
    fn done(&self, mode: Goal) -> bool {
        match mode {
            Signal(b) => self.signal(b),
            Spectrum(b) => self.spectrum(b),
            Array(b, i) => self.array(b, i),
            _ => false,
        }
    }
}

pub(in crate::voyage) fn chart(log: &Journal, b: usize, i: usize) -> String {
    let r = &log.ops.instruments;
    let status = |done| if done { "已测" } else { "待测" };
    let mut line = format!(
        "V    定向 {}    ·    谱线 {}",
        status(r.signal(b)),
        status(r.spectrum(b))
    );
    if b < 5 && i < sites::count(b) {
        line.push_str(&format!(
            "    ·    本地测线 {}/3",
            r.stations[slot(b, i)].count()
        ));
    }
    line
}

pub(super) fn overview(log: &Journal) -> String {
    let r = &log.ops.instruments;
    format!(
        "脉冲 {}/9   ·   频谱 {}/9   ·   三点阵 {}/{}",
        r.pulse.iter().flatten().count(),
        r.lines.iter().flatten().count(),
        r.stations.iter().filter(|a| a.count() == 3).count(),
        sites::TOTAL
    )
}

pub(super) fn reading(log: &Journal, goal: Goal) -> String {
    let r = &log.ops.instruments;
    match goal {
        Signal(b) if r.signal(b) => {
            let pulse = r.pulse[b].unwrap();
            let o = pulse.obs;
            let (name, _, _, ms) = sky::SOURCES[o.star];
            format!(
                "{name}   ·   周期 {ms:.2} ms   ·   等效积分 {:.2} s   ·   末偏差 {:.2}°",
                pulse.effective,
                o.error()
            )
        }
        Spectrum(b) if r.spectrum(b) => {
            let fit = r.lines[b].unwrap();
            format!(
                "{} 方向   ·   氢线 {:+.1} kHz   ·   视向接近速度 {:+.2} km/s",
                sky::SOURCES[fit.obs.star].0,
                fit.dial,
                fit.dial / sky::KHZ_PER_KMS
            )
        }
        Array(b, i) if r.array(b, i) => r.stations[slot(b, i)].result(),
        _ => String::new(),
    }
}

#[derive(Default)]
pub(in crate::voyage) struct Session {
    mode: Option<Goal>,
    retake: bool,
    trial: Field,
    second: bool,
    star: usize,
    previous: Option<DVec3>,
    drift: f64,
    effective: f64,
    dial: f64,
    centre: f64,
    tuning: f32,
    touched: bool,
    reverse: bool,
    reset: f32,
    progress: f32,
    release: bool,
}

fn same_place(log: &Journal, mode: Goal) -> bool {
    let b = log.ship.body;
    match mode {
        Signal(x) | Spectrum(x) => b == x && log.mode == Mode::Flight && log.walker.is_none(),
        Array(x, i) => {
            b == x
                && log.mode == Mode::Walk
                && !boarding::inside(log)
                && log.walker.is_some_and(|p| sites::near(p) == Some(i))
        }
        _ => false,
    }
}

fn preferred(log: &Journal) -> Option<Goal> {
    let b = log.ship.body;
    if b >= PORT_COUNT {
        return None;
    }
    if log.mode == Mode::Walk {
        return Some(Array(b, sites::near(log.walker?)?));
    }
    if let Some(g @ (Signal(_) | Spectrum(_))) = current(log, log.ops.focus)
        && same_place(log, g)
    {
        return Some(g);
    }
    let r = &log.ops.instruments;
    Some(if r.signal(b) && !r.spectrum(b) {
        Spectrum(b)
    } else {
        Signal(b)
    })
}

impl Session {
    pub(in crate::voyage) fn surveying(&self) -> bool {
        matches!(self.mode, Some(Array(..)))
    }

    // Closing a menu must not turn its last keystroke into a second half
    // of a destructive hold. Keep the station, target and selected dial.
    pub(in crate::voyage) fn suspend(&mut self) {
        self.previous = None;
        self.effective = 0.;
        self.progress = 0.;
        self.reset = 0.;
        self.tuning = 0.;
        self.release = true;
    }

    fn open(log: &Journal, mode: Goal, second: bool) -> Self {
        let mut s = Self {
            mode: Some(mode),
            second,
            ..default()
        };
        if matches!(mode, Signal(_) | Spectrum(_)) {
            let obs = Observation::acquire(log);
            s.star = obs.star;
            // Coarse receiver tunes in 200 kHz steps, leaving the actual
            // detection and fine adjustment to the operator.
            s.centre = (obs.shift(Vec3::ZERO) / 200.).round() * 200.;
            s.dial = s.centre - 196.;
        }
        s
    }

    fn cycle(&mut self, log: &Journal) {
        *self = match self.mode {
            None => preferred(log)
                .map(|g| Self::open(log, g, false))
                .unwrap_or_default(),
            Some(Signal(b)) if !self.second => Self::open(log, Spectrum(b), true),
            Some(Spectrum(b)) if !self.second => Self::open(log, Signal(b), true),
            _ => default(),
        };
    }

    fn tune(&mut self, keys: &ButtonInput<KeyCode>, dt: f32, line: f64) -> bool {
        use KeyCode::*;
        if keys.any_pressed([KeyZ, KeyB]) {
            let sign = f64::from(axis(keys, KeyB, KeyZ));
            if keys.any_just_pressed([KeyZ, KeyB]) {
                self.tuning = 0.;
            }
            let step = if self.tuning == 0. {
                2.
            } else if self.tuning < 0.22 {
                0.
            } else if (self.dial - line).abs() < 18. {
                40. * f64::from(dt)
            } else {
                126. * f64::from(dt)
            };
            self.dial = (self.dial + sign * step).clamp(
                self.centre - sky::HALF,
                self.centre + sky::HALF - sky::SPACING,
            );
            self.tuning += dt;
            self.touched |= sign != 0.;
            false
        } else {
            self.tuning = 0.;
            self.touched && (self.dial - line).abs() <= sky::TOLERANCE
        }
    }
}

fn permitted(f: &Flight) -> bool {
    f.course.is_none()
        && f.arrival.is_none()
        && f.gate.is_none()
        && !f.boarding.busy()
        && f.panel == Panel::None
        && !f.helm.active()
        && !f.hand.active
        && !f.hidden
        && !f.inspecting
}

/// Return true exactly when a station, reset, or completed reading needs a
/// checkpoint. Menus, a released trigger or an unstable pointing cannot
/// advance an exposure. Holding B across a placement cannot plant a second.
pub(in crate::voyage) fn update(
    log: &mut Journal,
    f: &mut Flight,
    keys: &ButtonInput<KeyCode>,
    dt: f32,
) -> bool {
    use KeyCode::*;
    if !permitted(f) {
        // Keep a live dial and trial receivers during a temporary change
        // of view, but never carry them across a voyage or a site change.
        if f.course.is_none()
            && f.arrival.is_none()
            && f.gate.is_none()
            && !f.boarding.busy()
            && f.instruments.mode.is_some_and(|mode| same_place(log, mode))
        {
            f.instruments.suspend();
        } else {
            f.instruments = default();
        }
        if keys.just_pressed(KeyV) && f.inspecting {
            f.notify("按 P 返回驾驶视角，再按 V 开仪器");
        } else if keys.just_pressed(KeyV) && f.gate.is_some() {
            f.notify("按 I 关闭虫洞，再按 V 开仪器");
        }
        return false;
    }
    let s = &mut f.instruments;
    if s.mode.is_some_and(|mode| !same_place(log, mode)) {
        *s = default();
    }
    if keys.just_pressed(KeyV) {
        if log.ship.body >= PORT_COUNT {
            f.notify("远征区 · 长按 R 进行轨道观测或舱外采样");
            return false;
        }
        if boarding::inside(log) || log.mode == Mode::Landed {
            f.notify("飞行时在驾驶座开 V   ·   着陆后到地标舱外开 V");
            return false;
        }
        s.cycle(log);
        s.release = keys.any_pressed([KeyB, KeyZ]);
        if s.mode.is_none() && log.mode == Mode::Walk && sites::near(log.eye()).is_none() {
            f.notify("请到地标 35 km 内布阵   ·   M 星图选点");
        }
        return false;
    }
    let Some(mode) = s.mode else { return false };
    let measured = log.ops.instruments.done(mode);
    if measured && !s.retake {
        if keys.just_pressed(KeyN) {
            *s = Session::open(log, mode, s.second);
            s.retake = true;
            s.release = keys.any_pressed([KeyB, KeyZ]);
            f.notify("复测   ·   只保留较好的记录，不重复结算");
        }
        return false;
    }
    if dt <= 0. {
        return false;
    }
    let dt = dt.min(0.16);
    let trigger = keys.pressed(KeyB);
    if s.release {
        s.release = keys.any_pressed([KeyB, KeyZ]);
        return false;
    }
    let (ready, duration) = match mode {
        Signal(_) | Spectrum(_) => {
            let o = Observation::at(log, s.star);
            // A sufficiently long wait, or real flight, may move the star
            // behind the horizon. Reacquire instead of leaving a dead dial.
            let line = if matches!(mode, Spectrum(_)) {
                o.shift(f.velocity)
            } else {
                0.
            };
            if !o.valid(log.ship.body)
                || (matches!(mode, Spectrum(_))
                    && (line - s.centre).abs() > 150.
                    && f.velocity.length() <= SPEED)
            {
                *s = Session::open(log, mode, s.second);
                s.retake = measured;
                f.notify("视场变化   ·   已重新捕获射电源");
                return false;
            }
            let slow = f.velocity.length() <= SPEED;
            if matches!(mode, Signal(_)) {
                let dir = o.forward();
                s.drift = s.previous.replace(dir).map_or(0., |last| {
                    dir.angle_between(last).to_degrees() / f64::from(dt)
                });
                (
                    slow && trigger && o.error() <= CONE && s.drift <= STABLE,
                    EXPOSURE,
                )
            } else {
                (s.tune(keys, dt, line) && slow, 1.6)
            }
        }
        Array(b, i) => {
            let eye = log.eye();
            let field = if measured {
                &mut s.trial
            } else {
                &mut log.ops.instruments.stations[slot(b, i)]
            };
            if keys.pressed(KeyZ) && field.count() > 0 {
                s.progress = 0.;
                s.reset += dt;
                if s.reset >= RESET {
                    *field = default();
                    *s = Session {
                        mode: Some(mode),
                        retake: measured,
                        release: true,
                        ..default()
                    };
                    f.notify("已撤收本站检波器   ·   按住 B 重布 A");
                    return !measured;
                }
                return false;
            } else if s.reset > 0. {
                s.reverse = !s.reverse;
                s.reset = 0.;
            }
            (
                trigger
                    && field.ready(eye)
                    && !boarding::deck::on_platform(log)
                    && f.boarding.velocity.length() < 0.15,
                1.,
            )
        }
        _ => return false,
    };
    let old = s.progress;
    s.progress = if ready {
        (s.progress + dt / duration).min(1.)
    } else {
        0.
    };
    if matches!(mode, Signal(_)) {
        if ready {
            let dt = (f64::from(s.progress) - f64::from(old)) * f64::from(EXPOSURE);
            s.effective += dt * gain(Observation::at(log, s.star).error());
        } else {
            s.effective = 0.;
        }
    }
    if s.progress < 1. {
        return false;
    }
    s.release = true;
    s.reverse = false;
    s.progress = 0.;
    let mut improved = true;
    let (name, pay) = match mode {
        Signal(b) => {
            let next = Pulse {
                obs: Observation::at(log, s.star),
                effective: s.effective,
            };
            let best = &mut log.ops.instruments.pulse[b];
            improved = best.is_none_or(|p| next.effective > p.effective + 1e-6);
            if improved {
                *best = Some(next);
            }
            ("脉冲定向", 15)
        }
        Spectrum(b) => {
            let next = SpectrumFit {
                obs: Observation::at(log, s.star),
                velocity: f.velocity,
                dial: s.dial,
            };
            let best = &mut log.ops.instruments.lines[b];
            improved = best.is_none_or(|fit| next.residual() + 1e-4 < fit.residual());
            if improved {
                *best = Some(next);
            }
            ("氢线频移", 15)
        }
        Array(b, i) => {
            let eye = log.eye();
            let field = if measured {
                &mut s.trial
            } else {
                &mut log.ops.instruments.stations[slot(b, i)]
            };
            field.place(eye, i);
            if field.count() < 3 {
                let first = field.count() == 1;
                f.notify(if first {
                    "检波器 A 已定位   ·   松开 B 前往第二点"
                } else {
                    "检波器 B 已定位   ·   松开 B 前往震源点 C"
                });
                return !measured;
            }
            if measured {
                let best = &mut log.ops.instruments.stations[slot(b, i)];
                improved = s.trial.aperture() > best.aperture() + 0.001;
                if improved {
                    *best = s.trial;
                }
            }
            ("主动地震测线", 30)
        }
        _ => return false,
    };
    if measured {
        let score = match mode {
            Signal(_) => format!("积分 {:.3} s", s.effective),
            Spectrum(_) => format!(
                "残差 {:.2} kHz",
                (Observation::at(log, s.star).shift(f.velocity) - s.dial).abs()
            ),
            _ => format!("短边 {:.2} m", s.trial.aperture()),
        };
        s.retake = false;
        let result = if improved {
            "已更新最佳记录"
        } else {
            "保留原记录"
        };
        f.notify(format!("{name}复测   /   {score}   ·   {result}"));
        return improved;
    }
    log.ops.credits = log.ops.credits.saturating_add(pay);
    if let Array(b, i) = mode
        && let Some(n) = notebooks::note(b, i)
    {
        f.notify(format!(
            "+{pay} CR   ·   解锁《{}》   ·   K → 考察查阅原件",
            n.title
        ));
    } else {
        f.notify(format!("{name}已记录   /   +{pay} CR"));
    }
    true
}

pub(super) fn hint(log: &Journal, f: &Flight, goal: Goal) -> Hint {
    let (mut short, detail) = match goal {
        Signal(_) => (
            "V 脉冲定向 · 鼠标转舰首",
            "按 X 制动。松开右键，向圆盘光点方向移动鼠标。误差不超过 2°，等舰首稳定，按住 B 连续积分 3 秒。",
        ),
        Spectrum(_) => (
            "V 氢线 · Z / B 调谐",
            "按 X 制动。Z 向左、B 向右，长按扫频，短按细调。把两根标线同时套住双峰，避开孤峰。松手保持 1.6 秒。",
        ),
        Array(b, i) => {
            let n = log.ops.instruments.stations[slot(b, i)].count();
            (
                [
                    "V 三点阵 · 长按 B 放 A",
                    "V 看方向 · 在 B 点布设",
                    "V 看方向 · 在 C 点激发",
                    "三点阵测量完成",
                ][n],
                "A、B 布检波器，C 点激发。三边各 28 至 44 米。按图走，停稳后按住 B 一秒。短按 Z 换侧，长按 1.5 秒撤收未完成布点。",
            )
        }
        _ => ("V 科研仪器", "在飞行驾驶座或地标舱外按 V 打开。"),
    };
    if matches!(goal, Array(..)) && !boarding::inside(log) && boarding::deck::on_platform(log) {
        short = "先从黄柱间走下外梯平台";
    } else if f.inspecting {
        short = "P 返回驾驶 · V 开仪器";
    } else if f.hidden {
        short = "H 显示仪表 · V 开仪器";
    } else if let Some(active) = f.instruments.mode {
        short = match goal {
            _ if active != goal => "按 V 切到目标仪器",
            Signal(_) if f.velocity.length() > SPEED => "按 X 制动至 5 m/s 以下",
            Signal(_) => "鼠标对准光点 · 按住 B 积分",
            Spectrum(_) => "Z / B 对齐双峰 · 松开锁定",
            Array(b, i) => [
                "停稳 · 长按 B 放 A",
                "距 A 28 至 44 m · 长按 B",
                "两边 28 至 44 m · 长按 B 激发",
                "测线完成",
            ][log.ops.instruments.stations[slot(b, i)].count()],
            _ => short,
        };
    }
    Hint {
        short: short.into(),
        detail: detail.into(),
    }
}

#[cfg(test)]
pub(super) fn testify(log: &mut Journal, goal: Goal) {
    log.visits |= 1 << goal.target().unwrap().0;
    match goal {
        Signal(b) | Spectrum(b) => {
            let mut o = Observation::acquire(&Journal::new(b));
            let d = o.reticle();
            o.p.yaw -= d.x.to_radians();
            o.p.pitch -= d.y.to_radians();
            if matches!(goal, Signal(_)) {
                log.ops.instruments.pulse[b] = Some(Pulse {
                    obs: o,
                    effective: f64::from(EXPOSURE) * gain(o.error()),
                });
            } else {
                log.ops.instruments.lines[b] = Some(SpectrumFit {
                    obs: o,
                    velocity: Vec3::ZERO,
                    dial: o.shift(Vec3::ZERO),
                });
            }
        }
        Array(b, i) => {
            let mut p = sites::orbit(b, i);
            p.altitude = terrain::height(b, p.up);
            let mut a = Field::default();
            a.place(p, i);
            p.advance(DVec3::X * 36.);
            a.place(p, i);
            a.place(a.target(p, false).unwrap(), i);
            log.ops.instruments.stations[slot(b, i)] = a;
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests;
