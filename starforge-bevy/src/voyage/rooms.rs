//! Lower deck. A terminal's screen, walk-up interaction and chart marker
//! share one ship-local position. No pixel inventory crosses the wormhole.
use super::{boarding::deck, *};
use serde::{Deserialize, Serialize};

mod crew;
pub(super) use crew::{Snapshot, execute, mirror, snapshot};
use crew::{Survey, visiting};

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Manifest {
    pub observations: u64,
    pub specimens: u64,
    probe: Option<Probe>,
    drive: Drive,
    pub auxiliary: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Probe {
    body: usize,
    remaining: f32,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
enum Drive {
    #[default]
    Normal,
    Transit,
    Precision,
}

impl Manifest {
    pub(super) fn probe(&self) -> Option<(usize, f32)> {
        self.probe.as_ref().map(|p| (p.body, p.remaining))
    }
    pub fn valid(&self, log: &Journal) -> bool {
        self.observations & !log.orbital == 0
            && self.specimens & !log.samples == 0
            && self
                .probe
                .as_ref()
                .is_none_or(|p| p.body < BODIES.len() && (0.0..=SURVEY).contains(&p.remaining))
    }
    fn files(&self) -> u32 {
        self.observations.count_ones() + self.specimens.count_ones()
    }
}

#[derive(Default)]
pub(super) struct Systems {
    // Travel multiplier. Zero restores the normal on-foot pace.
    rest: f32,
    in_berth: bool,
    remote: Option<Snapshot>,
}

const WORLD_COUNT: usize = BODIES.len();
const SURFACE_COUNT: usize = WORLD_COUNT - 4; // Four giant planets have no landing sites.
const FILE_COUNT: u32 = (WORLD_COUNT + SURFACE_COUNT) as u32;

const SURVEY: f32 = 12.;
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Station {
    Bunk,
    Lights,
    Archive,
    ProbeBay,
    Reactor,
    Booster,
}
use Station::*;

pub(super) const STATIONS: [Station; 6] = [Bunk, Lights, Archive, ProbeBay, Reactor, Booster];

impl Station {
    // Centre of the glass in tools/voyage_rooms.py and its outward normal.
    pub(super) fn face(self) -> (Vec2, Vec2) {
        match self {
            Bunk => (Vec2::new(-5.95, -3.), Vec2::X),
            Lights => (Vec2::new(-5.95, 0.65), Vec2::X),
            Archive => (Vec2::new(5.95, -3.), Vec2::NEG_X),
            ProbeBay => (Vec2::new(5.95, 0.65), Vec2::NEG_X),
            Reactor => (Vec2::new(0., 10.8), Vec2::NEG_Y),
            Booster => (Vec2::new(5.7, 8.5), Vec2::NEG_Y),
        }
    }
    fn reachable(self, q: Vec2) -> bool {
        let (centre, normal) = self.face();
        let delta = q - centre;
        delta.dot(normal) > 0. && delta.length_squared() < 1.82 * 1.82
    }
}

pub(super) fn nearby(q: Vec2) -> Option<Station> {
    STATIONS.into_iter().find(|s| s.reachable(q))
}

pub(super) fn position(log: &Journal) -> Option<Vec2> {
    let p = deck::local(log.ship, log.walker?);
    deck::on_lower_deck(p).then_some(p.xz())
}

pub(super) fn preview(log: &mut Journal) {
    let mut p = log.ship;
    deck::place(log.ship, &mut p, Vec2::new(0., -8.55), ships::LOWER_DECK);
    p.yaw -= std::f32::consts::PI;
    p.pitch = -0.09;
    log.walker = Some(p);
}

pub(super) fn window_preview(log: &mut Journal) {
    // A low, level pass puts the horizon inside the aperture. Use exactly
    // the same globe, ship, walker and camera as a saved expedition.
    // The preview used to open on the unlit hemisphere for half of
    // each day. Place this disposable flight east of local noon; the
    // port window faces the bright limb without looking into the Sun.
    let (lat, lon) = nav::lat_lon(nav::sun(log.ship.body, log.utc));
    log.ship.up = nav::normal(lat, lon + 51.);
    log.ship.east = nav::east(log.ship.up);
    log.ship.altitude = 118_000.;
    log.ship.pitch = 0.;
    let mut p = log.ship;
    deck::place(log.ship, &mut p, Vec2::new(-5.42, 2.55), ships::LOWER_DECK);
    p.yaw += std::f32::consts::FRAC_PI_2 + 0.15;
    p.pitch = -0.157;
    log.walker = Some(p);
}

fn drive(log: &Journal, f: &Flight) -> Drive {
    f.rooms.remote.map_or(log.cabin.drive, |s| s.drive)
}

pub(super) fn auxiliary(log: &Journal, f: &Flight) -> bool {
    f.rooms.remote.map_or(log.cabin.auxiliary, |s| s.auxiliary)
}

pub(super) fn course_rate(log: &Journal, f: &Flight) -> f32 {
    // Give an unseated crew time to walk a full circuit. The berth and
    // returning to the controls both advance the existing path in order.
    let pace = if f.rooms.rest > 0. {
        f.rooms.rest
    } else if log.walker.is_some() && f.crew.manifest.is_empty() {
        0.10
    } else {
        1.
    };
    if matches!(f.course, Some(Course::Passage { .. })) {
        pace * match drive(log, f) {
            Drive::Transit => 1.5,
            Drive::Precision => 0.75,
            Drive::Normal => 1.,
        }
    } else {
        pace
    }
}

pub(super) fn thrust(log: &Journal, f: &Flight) -> f32 {
    let base = match drive(log, f) {
        Drive::Normal => 1.,
        Drive::Transit => 1.3,
        Drive::Precision => 0.45,
    };
    base * if auxiliary(log, f) { 1.25 } else { 1. }
}

pub(super) fn tick(log: &mut Journal, f: &mut Flight, dt: f32) {
    if visiting(f) {
        return;
    }
    if f.rooms.rest > 0. {
        let staying = if f.rooms.in_berth {
            f.boarding.settled() && f.boarding.place().is_some_and(boarding::Place::berth)
        } else {
            position(log).is_some_and(|q| Bunk.reachable(q))
        };
        if f.course.is_none() || !staying {
            f.rooms.rest = 0.;
        }
    }
    if let Some(probe) = log.cabin.probe.as_mut() {
        probe.remaining -= dt * log.ops.probe_rate();
        if probe.remaining <= 0. {
            let body = probe.body;
            log.orbital |= 1 << body;
            log.cabin.probe = None;
            f.notify(format!(
                "{}探针回传完成   ·   在货舱归档观测数据",
                BODIES[body].name
            ));
        }
    }
}

pub(super) fn hints(log: &Journal, f: &Flight, q: Vec2) -> (&'static str, &'static str) {
    match nearby(q) {
        Some(Bunk) if visiting(f) && f.rooms.remote.is_some_and(|s| s.course.is_some()) => {
            ("E   查询抵达时间", "仅舰长可加快航程")
        }
        Some(Bunk) if visiting(f) => ("E   查询下次日出", "值勤计时由舰长控制"),
        Some(Archive) if visiting(f) => ("E   封存舰上观测与样本", "只处理舰长已有的记录"),
        Some(ProbeBay) if visiting(f) => ("E   部署探针 / 查询进度", "回传至舰长的观测档案"),
        Some(Bunk) if f.rooms.rest > 0. => ("E   结束休整", "离开铺位也会恢复正常航速"),
        Some(Bunk) if f.course.is_some() => ("E   休整至抵达", "加快当前航程"),
        Some(Bunk) => ("E   休息至下一时段", "推进值勤计时，天象跟随 UTC"),
        Some(Lights) => ("E   切换照明", "日间 / 红光夜航 / 应急照明"),
        Some(Archive) => ("E   封存观测与样本", "M   在星图核对已归档天体"),
        Some(ProbeBay) => ("E   部署探针", "抵达轨道后采集当前天体数据"),
        Some(Reactor) => ("E   主机配电", "标准 / 远航 / 精密操纵"),
        Some(Booster) => ("E   切换辅助推进", "辅助推进提高飞行速度上限"),
        None if q.y > 6. => (
            "动力舱   ·   主机配电 / 辅推",
            "点击屏幕或按键   ·   E 快捷操作",
        ),
        None if q.y > -8. && q.x < -1.5 => (
            "生活舱   ·   铺位 / 照明",
            "点击屏幕或按键   ·   E 快捷操作",
        ),
        None if q.y > -8. && q.x > 1.5 => {
            ("货舱   ·   归档 / 探针", "点击屏幕或按键   ·   E 快捷操作")
        }
        None if q.y < -10. && q.x > 1.5 && !log.ground() => (
            "右舷气闸   ·   走到舱门长按 E 出舱",
            "静止轨道   ·   高度至少 100 km",
        ),
        None if q.y < -10. && q.x > 1.5 => ("气闸   ·   右舷外梯通地面", "内梯可返回舰桥"),
        None => ("左舷生活舱   /   右舷货舱", "船尾动力舱   ·   船首内梯"),
    }
}

pub(super) fn interact(pass: &mut Passport, f: &mut Flight, q: Vec2) -> bool {
    let Some(station) = nearby(q) else {
        return false;
    };
    activate(pass, f, station, None);
    true
}

impl Station {
    pub(super) fn help(self, key: Option<usize>, auto: bool) -> &'static str {
        let labels = match self {
            Bunk if auto => [
                "休整  ·  1 倍航速",
                "休整  ·  3 倍航速",
                "休整  ·  6 倍航速",
                "休整  ·  12 倍航速",
                "切换自动休整",
                "休整至抵达 / 结束休整",
            ],
            Bunk => [
                "休息 1 个值勤小时",
                "休息 3 个值勤小时",
                "休息 6 个值勤小时",
                "休息 12 个值勤小时",
                "查询下次日出",
                "休息 3 个值勤小时",
            ],
            Lights => [
                "日间照明",
                "红光夜航",
                "应急照明",
                "调暗仪表",
                "调亮仪表",
                "切换全舰照明",
            ],
            Archive => [
                "封存轨道观测",
                "封存地表样本",
                "归档全部记录",
                "核对入库清单",
                "在星图中检查记录",
                "归档全部记录",
            ],
            ProbeBay => [
                "检查发射条件",
                "检查探针信号",
                "查看当前天体",
                "中止测绘",
                "释放探针",
                "部署探针 / 查询进度",
            ],
            Reactor => [
                "标准配电",
                "远航配电",
                "精密配电",
                "降低飞行限速",
                "提高飞行限速",
                "切换主机配电",
            ],
            Booster => [
                "断开辅助推进",
                "接通辅助推进",
                "限速 25%",
                "限速 50%",
                "解除限速",
                "切换辅助推进",
            ],
        };
        labels[key.filter(|&i| i < 5).unwrap_or(5)]
    }
}

fn sunrise(log: &Journal, f: &mut Flight) {
    let day = BODIES[log.ship.body].day.abs() * 86400.;
    // Look for the next upward horizon crossing in the same
    // body-fixed solar model used by the rendered sky.
    let period = match log.ship.body {
        0 => 175.94,
        1 => 116.75,
        3 => 29.53,
        _ => day / 86400.,
    } * 86400.;
    let light = |dt| nav::sun(log.ship.body, log.utc + dt).dot(log.ship.up);
    let step = period / 288.;
    let Some(i) =
        (1..=290).find(|&i| light((i - 1) as f64 * step) <= 0. && light(i as f64 * step) > 0.)
    else {
        f.notify("当前位置下个昼夜没有日出");
        return;
    };
    let mut hi = i as f64 * step;
    let mut lo = hi - step;
    for _ in 0..20 {
        let mid = (hi + lo) * 0.5;
        if light(mid) > 0. {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    f.notify(format!(
        "距当地日出约 {:.2} 小时   ·   天象跟随 UTC",
        hi / 3600.
    ));
}

fn can_launch(ship: Position, mode: Mode, f: &Flight) -> bool {
    mode == Mode::Flight
        && f.course.is_none()
        && ship.altitude - terrain::height(ship.body, ship.up) >= 1000.
}

fn rest(log: &mut Journal, f: &mut Flight, key: Option<usize>) {
    if f.course.is_some() {
        f.rooms.in_berth = f.boarding.settled();
        f.rooms.rest = match key {
            Some(i @ 0..=3) => [1., 3., 6., 12.][i],
            _ if f.rooms.rest > 0. => 0.,
            _ => 2.,
        };
        f.notify(if f.rooms.rest > 0. {
            format!(
                "休整中   ·   自动航段 ×{:.0}   ·   起身或离开可取消",
                f.rooms.rest
            )
        } else {
            "已结束休整".into()
        });
        return;
    }
    let hours = match key {
        Some(4) => return sunrise(log, f),
        Some(i @ 0..=3) => [1., 3., 6., 12.][i],
        _ => 3.,
    };
    let elapsed = hours * 3600.;
    if !f.online {
        log.sim.stop_at = Some(log.utc + elapsed);
        log.sim.warp = 9;
        f.notify("休整中 · 飞控自动推进至指定时间");
        return;
    }
    log.elapsed += elapsed;
    tick(log, f, elapsed as f32);
    f.notify(format!("休整结束   ·   任务计时推进 {hours:.1} 小时"));
}

/// Shortcut, LCD and individual hardware keys share the same command path.
pub(super) fn activate(pass: &mut Passport, f: &mut Flight, station: Station, key: Option<usize>) {
    if key.is_some_and(|i| i >= 5) {
        return;
    }
    if visiting(f) {
        return crew::operate(&pass.log, f, station, key);
    }
    let log = &mut pass.log;
    let c = &mut log.cabin;
    if let Some(i) = key {
        match (station, i) {
            (Lights, 3 | 4) => {
                let dimmer = &mut f.avionics.brightness;
                *dimmer = (*dimmer + if i == 3 { -0.1 } else { 0.1 }).clamp(0.25, 1.);
                let level = *dimmer * 100.;
                f.notify(format!("仪表亮度   {level:.0}%"));
                return;
            }
            (Reactor, 3 | 4) | (Booster, 2..=4) => {
                let limit = if station == Booster {
                    [0.25, 0.5, 1.][i - 2]
                } else {
                    (f.avionics.limit + if i == 3 { -0.05 } else { 0.05 }).clamp(0.05, 1.)
                };
                f.avionics.limit = limit;
                f.notify(format!("飞行限速   {:.0}%", limit * 100.));
                return;
            }
            (Archive, 4) | (ProbeBay, 2) => {
                f.chart_preview = Some(log.ship.body);
                f.panel = Panel::Chart;
                return;
            }
            (Archive, 3) => {
                f.notify(format!(
                    "已归档轨道观测 {} / {WORLD_COUNT}   ·   地表样本 {} / {SURFACE_COUNT}",
                    c.observations.count_ones(),
                    c.specimens.count_ones()
                ));
                return;
            }
            (ProbeBay, 0) => {
                f.notify(if can_launch(log.ship, log.mode, f) {
                    "发射许可   ·   检查数据后按 GO 部署"
                } else {
                    "发射锁定   ·   需离地 1 km 以上并结束自动航段"
                });
                return;
            }
            (ProbeBay, 1) => {
                f.notify(if let Some(p) = &c.probe {
                    format!(
                        "{}   ·   测绘回传 {:.0}%",
                        BODIES[p.body].name,
                        (1. - p.remaining / SURVEY) * 100.
                    )
                } else {
                    format!(
                        "无在途探针   ·   已观测 {} 个天体",
                        log.orbital.count_ones()
                    )
                });
                return;
            }
            (ProbeBay, 3) => {
                f.notify(if c.probe.take().is_some() {
                    "本次测绘已中止"
                } else {
                    "无在途探针"
                });
                return;
            }
            _ => {}
        }
    }
    match station {
        Bunk => rest(log, f, key),
        Lights => {
            let a = &mut f.avionics;
            (a.lights, a.night) = match key {
                Some(i) => [(true, false), (true, true), (false, false)][i],
                None => match (a.lights, a.night) {
                    (true, false) => (true, true),
                    (true, true) => (false, false),
                    _ => (true, false),
                },
            };
            let message = if a.night {
                "全舰红光夜航"
            } else if a.lights {
                "日间照明已恢复"
            } else {
                "全舰仅保留应急照明"
            };
            f.notify(message);
        }
        Archive => {
            let before = c.files();
            let mut observations = 0;
            let mut sites = 0;
            if key != Some(1) {
                c.observations = log.orbital;
                observations = log.ops.file_observations();
            }
            if key != Some(0) {
                c.specimens = log.samples;
                sites = log.ops.seal_samples(log.sites);
            }
            f.notify(format!(
                "新增 {} 份档案   ·   更新 {observations} 站读数 / {sites} 处地标   ·   已封存 {} 份观测 / {} 份样本",
                c.files() - before,
                c.observations.count_ones(),
                c.specimens.count_ones()
            ));
        }
        ProbeBay => {
            let body = log.ship.body;
            if let Some(probe) = &c.probe {
                f.notify(format!(
                    "{}探针正在测绘   ·   剩余 {:.0} 秒",
                    BODIES[probe.body].name,
                    (probe.remaining / log.ops.probe_rate()).ceil()
                ));
            } else if log.orbital & (1 << body) != 0 {
                f.notify("该天体已有观测记录   ·   前往归档台封存");
            } else if !can_launch(log.ship, log.mode, f) {
                f.notify("请在航段结束并且离地超过 1 km 时部署");
            } else {
                c.probe = Some(Probe {
                    body,
                    remaining: SURVEY,
                });
                f.notify(format!(
                    "{}探针已释放   ·   {:.1} 秒后自动回传",
                    BODIES[body].name,
                    SURVEY / log.ops.probe_rate()
                ));
            }
        }
        Reactor => {
            c.drive = match key {
                Some(i) => [Drive::Normal, Drive::Transit, Drive::Precision][i],
                None => match c.drive {
                    Drive::Normal => Drive::Transit,
                    Drive::Transit => Drive::Precision,
                    Drive::Precision => Drive::Normal,
                },
            };
            f.notify(match c.drive {
                Drive::Normal => "标准配电   ·   航程与推力恢复正常",
                Drive::Transit => "远航配电   ·   转移速度 ×1.50   飞行速度 ×1.30",
                Drive::Precision => "精密配电   ·   转移速度 ×0.75   飞行速度 ×0.45",
            });
        }
        Booster => {
            c.auxiliary = key.map_or(!c.auxiliary, |i| i == 1);
            f.notify(if c.auxiliary {
                "辅助推进已接入   ·   飞行速度上限 ×1.25"
            } else {
                "辅助推进已断开"
            });
        }
    }
}

/// The lower deck shares one six-panel image. Rounded values let us skip
/// uploads entirely while the displayed readings are unchanged.
#[derive(PartialEq, Eq)]
pub(super) struct Reading {
    pub title: &'static str,
    pub value: String,
    pub detail: String,
    pub level: u32,
    pub keys: [Indicator; 5],
}

#[derive(PartialEq, Eq, Clone, Copy)]
pub(super) enum Indicator {
    Off,
    Active,
    Hover,
    Pressed,
}

impl Station {
    fn indicators(self, c: &Snapshot, f: &Flight) -> [Indicator; 5] {
        std::array::from_fn(|i| {
            let hit = super::touch::Hit::Panel(self, Some(i));
            if f.hand.flash.is_some_and(|(button, _)| button == hit) {
                return Indicator::Pressed;
            }
            if f.hand.hover == Some(hit) {
                return Indicator::Hover;
            }
            let active = match self {
                Bunk => c
                    .course
                    .is_some_and(|(_, _, rest)| [1, 3, 6, 12, 2][i] == rest),
                Lights => i == if !c.lights { 2 } else { usize::from(c.night) },
                Archive => false,
                ProbeBay => i == 4 && matches!(c.probe, Survey::Measuring(..)),
                Reactor => {
                    i == match c.drive {
                        Drive::Normal => 0,
                        Drive::Transit => 1,
                        Drive::Precision => 2,
                    }
                }
                Booster if i < 2 => i == usize::from(c.auxiliary),
                Booster => c.limit == [25, 50, 100][i - 2],
            };
            if active {
                Indicator::Active
            } else {
                Indicator::Off
            }
        })
    }
}

pub(super) fn readings(log: &Journal, f: &Flight) -> [Reading; 6] {
    let c = &Snapshot::read(log, f);
    let body = BODIES[log.ship.body].code;
    let files = u32::from(c.observations + c.specimens);
    let gain = (thrust(log, f) * f32::from(c.limit)).round() as u32;
    let (value, detail, level) = if let Some((eta, progress, rest)) = c.course {
        (
            format!("{eta} S"),
            if rest > 0 { "RESTING" } else { "ETA / AUTO" },
            u32::from(progress),
        )
    } else if visiting(f) {
        (body.to_owned(), "SUNRISE / UTC", 100)
    } else {
        (body.to_owned(), "REST / 3 LOCAL H", 100)
    };
    let (mode, light) = if !c.lights {
        ("RESERVE", 2)
    } else if c.night {
        ("NIGHT", 56)
    } else {
        ("DAY", 100)
    };
    let probe = match c.probe {
        Survey::Measuring(b, seconds, progress) => (
            format!("{seconds} S"),
            BODIES[b as usize].code,
            u32::from(progress),
        ),
        Survey::Recorded => ("ON FILE".into(), body, 100),
        Survey::Locked => ("LOCKED".into(), body, 0),
        Survey::Ready => ("READY".into(), body, 100),
    };
    [
        Reading {
            keys: Bunk.indicators(c, f),
            title: "01 / BERTH",
            value,
            detail: detail.into(),
            level,
        },
        Reading {
            keys: Lights.indicators(c, f),
            title: "02 / LIGHTS",
            value: mode.into(),
            detail: format!("PANEL   {}%", c.brightness),
            level: light,
        },
        Reading {
            keys: Archive.indicators(c, f),
            title: "03 / VAULT",
            value: format!("{files:02} / {FILE_COUNT}"),
            detail: format!("{} PENDING", c.pending),
            level: files * 100 / FILE_COUNT,
        },
        Reading {
            keys: ProbeBay.indicators(c, f),
            title: "04 / PROBE",
            value: probe.0,
            detail: probe.1.into(),
            level: probe.2,
        },
        Reading {
            keys: Reactor.indicators(c, f),
            title: "05 / DRIVE",
            value: match c.drive {
                Drive::Normal => "NORMAL",
                Drive::Transit => "TRANSIT",
                Drive::Precision => "PRECISION",
            }
            .into(),
            detail: format!("SPEED    {gain}%"),
            level: gain * 100 / 163,
        },
        Reading {
            keys: Booster.indicators(c, f),
            title: "06 / AUX",
            value: if c.auxiliary { "ONLINE" } else { "OFFLINE" }.into(),
            detail: format!("LIMIT   {}%", c.limit),
            level: if c.auxiliary { 100 } else { 0 },
        },
    ]
}

#[cfg(test)]
mod tests;
