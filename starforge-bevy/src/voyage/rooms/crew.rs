//! Shared readouts and the small set of commands a visiting operator can issue.
//! Keep the manifest, mission batches and probe simulation on the owning ship.
use super::*;

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub(super) enum Survey {
    #[default]
    Locked,
    Ready,
    Recorded,
    // Target, seconds to return, percent complete. A probe may lag behind a jump.
    Measuring(u8, u8, u8),
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::voyage) struct Snapshot {
    #[serde(rename = "d")]
    pub(super) drive: Drive,
    #[serde(rename = "a")]
    pub(super) auxiliary: bool,
    #[serde(rename = "l")]
    pub(super) lights: bool,
    #[serde(rename = "n")]
    pub(super) night: bool,
    #[serde(rename = "b")]
    pub(super) brightness: u8,
    #[serde(rename = "m")]
    pub(super) limit: u8,
    #[serde(rename = "o")]
    observed: u8,
    #[serde(rename = "f")]
    pub(super) observations: u8,
    #[serde(rename = "s")]
    pub(super) specimens: u8,
    #[serde(rename = "p")]
    pub(super) pending: u8,
    #[serde(rename = "q")]
    pub(super) probe: Survey,
    // Seconds to arrival, progress and rest multiplier.
    #[serde(rename = "c")]
    pub(in crate::voyage) course: Option<(u16, u8, u8)>,
}

impl Default for Snapshot {
    fn default() -> Self {
        Self {
            drive: Drive::Normal,
            auxiliary: false,
            lights: true,
            night: false,
            brightness: 100,
            limit: 100,
            observed: 0,
            observations: 0,
            specimens: 0,
            pending: 0,
            probe: Survey::Locked,
            course: None,
        }
    }
}

impl Snapshot {
    pub(in crate::voyage) fn valid(&self) -> bool {
        (25..=100).contains(&self.brightness)
            && (5..=100).contains(&self.limit)
            && self.observed <= BODIES.len() as u8
            && self.observations <= self.observed
            && self.specimens as usize <= SURFACE_COUNT
            && self.pending as usize <= BODIES.len() + sites::TOTAL + SURFACE_COUNT
            && self.course.is_none_or(|(_, progress, rate)| {
                progress <= 100 && matches!(rate, 0 | 1 | 2 | 3 | 6 | 12)
            })
            && match self.probe {
                Survey::Measuring(body, seconds, progress) => {
                    (body as usize) < BODIES.len() && seconds <= SURVEY as u8 && progress <= 100
                }
                _ => true,
            }
    }

    pub(super) fn read(log: &Journal, f: &Flight) -> Self {
        if visiting(f) {
            return f.rooms.remote.unwrap_or_default();
        }
        let c = &log.cabin;
        let a = &f.avionics;
        let probe = if let Some((body, remaining)) = c.probe() {
            Survey::Measuring(
                body as u8,
                (remaining / log.ops.probe_rate()).ceil() as u8,
                ((1. - remaining / SURVEY) * 100.) as u8,
            )
        } else if log.orbital & (1 << log.ship.body) != 0 {
            Survey::Recorded
        } else if can_launch(log.ship, log.mode, f) {
            Survey::Ready
        } else {
            Survey::Locked
        };
        Self {
            drive: c.drive,
            auxiliary: c.auxiliary,
            lights: a.lights,
            night: a.night,
            brightness: (a.brightness * 100.).round() as u8,
            limit: (a.limit * 100.).round() as u8,
            observed: log.orbital.count_ones() as u8,
            observations: c.observations.count_ones() as u8,
            specimens: c.specimens.count_ones() as u8,
            pending: missions::pending_files(log) as u8,
            probe,
            course: f.course.map(|course| {
                let eta = (1. - f.progress) * course.duration() / course_rate(log, f);
                (
                    eta.ceil() as u16,
                    (f.progress * 100.) as u8,
                    f.rooms.rest as u8,
                )
            }),
        }
    }
}

pub(in crate::voyage) fn snapshot(pass: &Passport, f: &Flight) -> Snapshot {
    Snapshot::read(&pass.log, f)
}

pub(in crate::voyage) fn mirror(_pass: &mut Passport, f: &mut Flight, snap: Snapshot) {
    if !snap.valid() {
        return;
    }
    // Only transient cockpit controls feed the local renderer. A guest's
    // journal, including drive settings and any unfinished survey, stays intact.
    f.rooms.remote = Some(snap);
    f.avionics.lights = snap.lights;
    f.avionics.night = snap.night;
    f.avionics.brightness = f32::from(snap.brightness) / 100.;
    f.avionics.limit = f32::from(snap.limit) / 100.;
}

pub(super) fn visiting(f: &Flight) -> bool {
    f.crew.aboard() || f.rooms.remote.is_some()
}

impl Station {
    fn shared(self, key: Option<usize>) -> bool {
        match self {
            Bunk => false,
            Archive => matches!(key, None | Some(0..=2)),
            ProbeBay => matches!(key, None | Some(4)),
            Lights | Reactor | Booster => true,
        }
    }

    pub(in crate::voyage) fn help_for(self, key: Option<usize>, f: &Flight) -> &'static str {
        if visiting(f) {
            match (self, key) {
                (Bunk, _) if f.rooms.remote.is_some_and(|s| s.course.is_some()) => {
                    return "查询抵达时间";
                }
                (Bunk, _) => return "查询下次日出",
                (Archive, Some(4)) | (ProbeBay, Some(2)) => return "查看当前天体与观测状态",
                (ProbeBay, Some(3)) => return "仅舰长可以中止测绘",
                _ => {}
            }
        }
        self.help(key, f.course.is_some())
    }
}

/// Called only after the captain has checked the sender and boarding session.
/// Check the deck, bulkhead, front of the glass and pointer range again here.
pub(in crate::voyage) fn execute(
    pass: &mut Passport,
    f: &mut Flight,
    local: [f32; 4],
    station: u8,
    key: u8,
) -> bool {
    let Some(&station) = STATIONS.get(usize::from(station)) else {
        return false;
    };
    let key = match key {
        0..=4 => Some(usize::from(key)),
        u8::MAX => None,
        _ => return false,
    };
    let [x, y, z, _] = local;
    let (centre, normal) = station.face();
    let feet = Vec2::new(x, z);
    let delta = feet - centre;
    if visiting(f)
        || !station.shared(key)
        || !local.into_iter().all(f32::is_finite)
        || (y - ships::LOWER_DECK).abs() >= 0.08
        || !deck::lower_deck(feet)
        || (centre.y > 6.) != (z > 6.)
        || delta.dot(normal) <= 0.
        || delta.length_squared() > 2.5 * 2.5
        || (station == ProbeBay && !matches!(snapshot(pass, f).probe, Survey::Ready))
    {
        return false;
    }
    activate(pass, f, station, key);
    true
}

/// Queries stay at the console. A press never opens a chart on the pilot's
/// screen, skips time, cancels their survey or changes the visitor's save.
pub(super) fn operate(log: &Journal, f: &mut Flight, station: Station, key: Option<usize>) {
    let Some(s) = f.rooms.remote else {
        f.notify("正在同步舰上设备");
        return;
    };
    let body = BODIES[log.ship.body].name;
    match (station, key) {
        (Bunk, _) => {
            if let Some((eta, progress, _)) = s.course {
                f.notify(format!("自动航段   {progress}%   ·   预计 {eta} 秒后抵达"));
            } else {
                sunrise(log, f);
            }
        }
        (Archive, Some(3)) => f.notify(format!(
            "舰上档案   ·   轨道观测 {} / {WORLD_COUNT}   ·   地表样本 {} / {SURFACE_COUNT}   ·   待封存 {}",
            s.observations, s.specimens, s.pending
        )),
        (Archive, Some(4)) | (ProbeBay, Some(2)) => f.notify(format!(
            "{body}   ·   舰上已有 {} 个天体的观测记录",
            s.observed
        )),
        (ProbeBay, Some(3)) => f.notify("仅舰长可以中止测绘"),
        (ProbeBay, _) if !matches!(s.probe, Survey::Ready) || matches!(key, Some(0 | 1)) => {
            match s.probe {
                Survey::Measuring(b, seconds, progress) => f.notify(format!(
                    "{}探针回传 {progress}%   ·   剩余 {seconds} 秒",
                    BODIES[b as usize].name
                )),
                Survey::Recorded => f.notify("该天体已有观测记录   ·   前往归档台封存"),
                Survey::Locked => f.notify("发射锁定   ·   需离地 1 km 以上并结束自动航段"),
                Survey::Ready => f.notify("发射许可   ·   按 GO 部署探针"),
            }
        }
        _ if f.crew.missing => f.notify("舰上信号中断，等待重新连接"),
        _ if station.shared(key) => {
            let id = STATIONS.iter().position(|&s| s == station).unwrap() as u8;
            if f.crew.order(id, key.map_or(u8::MAX, |i| i as u8)) {
                f.notify(format!("已发送   ·   {}", station.help(key, false)));
            } else {
                f.notify("上一条指令尚待舰长端回执");
            }
        }
        _ => {}
    }
}

#[cfg(test)]
#[test]
fn maximum_readout_fits_the_wire_budget_and_invalid_values_stay_off_the_lcd() {
    let snap = Snapshot {
        drive: Drive::Precision,
        lights: false,
        observed: WORLD_COUNT as u8,
        observations: WORLD_COUNT as u8,
        specimens: SURFACE_COUNT as u8,
        pending: 30,
        probe: Survey::Measuring(8, 12, 100),
        course: Some((u16::MAX, 100, 12)),
        ..default()
    };
    assert!(snap.valid());
    assert!(serde_json::to_vec(&snap).unwrap().len() < 150);
    let mut p = Passport::preview("decks", false);
    let mut f = Flight::default();
    for bad in [
        Snapshot {
            brightness: 0,
            ..snap
        },
        Snapshot { limit: 101, ..snap },
        Snapshot {
            observed: 0,
            ..snap
        },
        Snapshot {
            probe: Survey::Measuring(WORLD_COUNT as u8, 2, 75),
            ..snap
        },
        Snapshot {
            course: Some((0, 200, 1)),
            ..snap
        },
    ] {
        assert!(!bad.valid());
        mirror(&mut p, &mut f, bad);
        assert!(f.rooms.remote.is_none() && f.avionics.lights);
    }
}

#[cfg(test)]
mod runtime {
    use super::*;
    use crate::voyage::crew as boarding_crew;

    fn visitor(ship: Position, station: Station) -> (Passport, Flight) {
        let mut pass = Passport::preview("earth", false);
        let mut f = Flight::default();
        let pose = squad::Pose {
            ship,
            walker: None,
            landed: false,
            variant: 0,
            paint: [1; 3],
            trim: [2; 3],
            bank: 0.,
            utc: 1_767_225_600.,
            velocity: bevy::math::DVec3::ZERO,
            capture_nav: None,
            thrust: 0.,
            clock: 0,
        };
        boarding_crew::join(&mut pass, &mut f, 2, &pose, 0);
        let (glass, normal) = station.face();
        deck::place(
            ship,
            pass.log.walker.as_mut().unwrap(),
            glass + normal,
            ships::LOWER_DECK,
        );
        (pass, f)
    }

    // Each visitor has one outstanding command until the captain acknowledges it.
    fn press(owner: &mut Passport, helm: &mut Flight, station: Station, key: usize) {
        let (mut guest, mut view) = visitor(owner.log.ship, station);
        mirror(&mut guest, &mut view, snapshot(owner, helm));
        let original = serde_json::to_vec(&guest.log).unwrap();
        activate(&mut guest, &mut view, station, Some(key));
        assert!(view.notice.contains("已发送"));
        let frame = boarding_crew::advertise(&view, &guest);
        let (_, device, button) = frame.station.unwrap();
        assert_eq!(STATIONS[device as usize], station);
        assert_eq!(button as usize, key);
        activate(&mut guest, &mut view, Lights, Some(1));
        assert!(view.notice.contains("回执"));
        assert_eq!(
            boarding_crew::advertise(&view, &guest).station,
            frame.station
        );
        assert!(execute(owner, helm, frame.local.unwrap(), device, button));
        mirror(&mut guest, &mut view, snapshot(owner, helm));
        let index = device as usize;
        assert!(readings(&guest.log, &view)[index] == readings(&owner.log, helm)[index]);
        assert_eq!(serde_json::to_vec(&guest.log).unwrap(), original);
    }

    #[test]
    fn guest_buttons_change_captain_controls_and_file_only_selected_records() {
        let mut owner = Passport::preview("earth", false);
        let mut helm = Flight::default();
        press(&mut owner, &mut helm, Lights, 3);
        assert_eq!(snapshot(&owner, &helm).brightness, 90);
        press(&mut owner, &mut helm, Booster, 3);
        assert_eq!(helm.avionics.limit, 0.5);
        press(&mut owner, &mut helm, Reactor, 3);
        assert_eq!(snapshot(&owner, &helm).limit, 45);

        press(&mut owner, &mut helm, ProbeBay, 4);
        let body = owner.log.ship.body;
        assert_eq!(owner.log.cabin.probe(), Some((body, SURVEY)));
        tick(&mut owner.log, &mut helm, SURVEY);
        owner.log.samples = 1 << body;
        press(&mut owner, &mut helm, Archive, 0);
        assert_eq!(owner.log.cabin.observations, 1 << body);
        assert_eq!(owner.log.cabin.specimens, 0);
        press(&mut owner, &mut helm, Archive, 1);
        assert_eq!(owner.log.cabin.specimens, owner.log.samples);
    }

    #[test]
    fn queries_and_failed_presses_give_local_feedback_without_issuing_orders() {
        let owner = Passport::preview("earth", false);
        let (mut guest, mut view) = visitor(owner.log.ship, ProbeBay);
        activate(&mut guest, &mut view, ProbeBay, Some(4));
        assert!(view.notice.contains("同步"));
        let state = Snapshot {
            course: Some((39, 65, 1)),
            probe: Survey::Measuring(2, 3, 75),
            ..default()
        };
        mirror(&mut guest, &mut view, state);
        for (station, key, feedback) in [
            (Bunk, 3, "39 秒"),
            (Archive, 3, "待封存"),
            (Archive, 4, "观测记录"),
            (ProbeBay, 3, "仅舰长"),
            (ProbeBay, 4, "75%"),
        ] {
            activate(&mut guest, &mut view, station, Some(key));
            assert!(view.notice.contains(feedback));
            assert!(boarding_crew::advertise(&view, &guest).station.is_none());
        }
        assert!(view.panel == Panel::None && view.chart_preview.is_none());
        view.crew.missing = true;
        activate(&mut guest, &mut view, Lights, Some(3));
        assert!(view.notice.contains("信号中断"));
        assert!(boarding_crew::advertise(&view, &guest).station.is_none());
    }

    #[test]
    fn booster_rejects_the_bulkhead_wrong_deck_and_out_of_range_commands() {
        let mut owner = Passport::preview("earth", false);
        let mut helm = Flight::default();
        let id = STATIONS.iter().position(|&s| s == Booster).unwrap() as u8;
        let y = ships::LOWER_DECK;
        for local in [
            [5.7, y, 6., 0.], // Exactly 2.5 m from the screen, inside the bulkhead.
            [5.7, y, 5.2, 0.],
            [5.7, ships::UPPER_DECK, 7.5, 0.],
            [3., y, 7.5, 0.],
            [4., y, 9., 0.], // Walkable, behind the screen.
        ] {
            assert!(!execute(&mut owner, &mut helm, local, id, 1));
            assert!(!owner.log.cabin.auxiliary);
        }
        assert!(execute(&mut owner, &mut helm, [5.7, y, 7.5, 0.], id, 1));
        assert!(owner.log.cabin.auxiliary);
    }
}
