//! Survey nearby solid ground without modifying the terrain or moving a
//! pilot who has not accepted the suggested approach.
use super::*;
use bevy::tasks::{AsyncComputeTaskPool, Task, TaskPool, futures::check_ready};
use std::task::Poll;

// Keep all original 30° bearings. Interleave two more headings in
// each gap so an otherwise usable clearing can avoid an exit ledge.
const SPOKES: usize = 36;
// Powered stationkeeping has bounded residual motion. Compare against the
// original sample, never the previous frame, so drift cannot accumulate.
const MAX_SURVEY_DRIFT: f64 = 0.05;
const MAX_SURVEY_TURN: f32 = 0.01;
const RINGS: [f64; 6] = [18., 36., 60., 96., 144., 216.];

// Alternate sides of north within a ring, never skipping to a more
// distant ring while a nearer candidate remains untested.
fn bearing_angle(ring: usize, index: usize) -> f64 {
    let slot = if index % 2 == 0 {
        index / 2
    } else {
        SPOKES - index.div_ceil(2)
    };
    std::f64::consts::TAU * (slot as f64 + 0.5 * (ring % 2) as f64) / SPOKES as f64
}

#[derive(Clone, Copy)]
pub(super) struct Leg {
    start: Position,
    offset: DVec3,
    elapsed: f32,
    duration: f32,
}

impl Leg {
    // Offset is measured on the surface, not at orbital altitude.
    fn at(self, progress: f64) -> Position {
        self.along(progress.powi(3) * (10. + progress * (6. * progress - 15.)))
    }

    fn along(self, fraction: f64) -> Position {
        let mut p = self.start;
        p.advance(self.offset * (fraction * (p.radius() + p.altitude) / p.radius()));
        p
    }

    // Sample by ground distance. Uniform time steps in a quintic transfer
    // leave nearly twice the intended gap around peak speed.
    fn checkpoints(self) -> impl Iterator<Item = Position> {
        let steps = (self.offset.length() / 6.).ceil().max(1.) as usize;
        (0..=steps).map(move |i| self.along(i as f64 / steps as f64))
    }

    fn bearing(self) -> u16 {
        let tangent = self.start.frame() * self.offset;
        let east = nav::east(self.start.up);
        let north = self.start.up.cross(east);
        let angle = tangent.dot(east).atan2(tangent.dot(north)).to_degrees();
        angle.round().rem_euclid(360.) as u16
    }

    pub(super) fn remaining(self) -> f32 {
        self.duration - self.elapsed
    }

    fn plan(start: Position, sample: usize, variant: usize) -> Option<Self> {
        let ring = sample / SPOKES;
        let distance = RINGS[ring];
        let angle = bearing_angle(ring, sample % SPOKES);
        let path = distance * (1. + start.altitude / start.radius());
        let leg = Self {
            start,
            offset: DVec3::new(angle.sin(), 0., -angle.cos()) * distance,
            elapsed: 0.,
            // Quintic peak acceleration is 5.78 * path / duration².
            duration: (path as f32 * 0.82).sqrt().max(4.),
        };
        let site = leg.at(1.);
        if !terrain::diversion_clear(site, variant) {
            return None;
        }
        // Protect the whole hull along the transverse leg. At low altitude
        // reject routes with less than 32 m clearance over a ridge.
        if leg
            .checkpoints()
            .any(|p| p.altitude - handling::floor(p, 0., None) < terrain::TRANSFER_CLEARANCE)
        {
            return None;
        }
        (!terrain::transfer_blocked(start, leg.offset, variant)).then_some(leg)
    }
}

pub(super) struct Survey {
    reason: String,
    origin: Position,
    bank: f32,
    owner: Option<(u64, u64)>,
    variant: usize,
    direct: Option<Task<Option<&'static str>>>,
    job: Option<Task<Option<Leg>>>,
    next: usize,
    proposal: Option<Leg>,
}

impl Survey {
    // Keep a single batch in flight, preserving nearest-first search
    // order. Dropping the survey also discards its outstanding result.
    fn poll(&mut self, pool: Option<&TaskPool>) -> Poll<Option<Leg>> {
        if let Some(job) = &mut self.job {
            let Some(found) = check_ready(job) else {
                return Poll::Pending;
            };
            self.job = None;
            if found.is_some() {
                return Poll::Ready(found);
            }
        }
        let count = SPOKES * RINGS.len();
        if self.next >= count {
            return Poll::Ready(None);
        }
        let first = self.next;
        let last = (first + 3).min(count);
        self.next = last;
        let origin = self.origin;
        let variant = self.variant;
        let batch = move || (first..last).find_map(|i| Leg::plan(origin, i, variant));
        if let Some(pool) = pool {
            self.job = Some(pool.spawn(async move { batch() }));
            Poll::Pending
        } else {
            // Headless simulations need no rendering workers.
            match batch() {
                Some(leg) => Poll::Ready(Some(leg)),
                None if last == count => Poll::Ready(None),
                None => Poll::Pending,
            }
        }
    }

    fn current(&self, p: Position, bank: f32, variant: usize) -> bool {
        let old = self.origin;
        self.variant == variant
            && old.body == p.body
            && old.world().distance(p.world()) <= MAX_SURVEY_DRIFT
            && old.east.distance(p.east) <= 1e-5
            && (old.yaw - p.yaw).cos() >= MAX_SURVEY_TURN.cos()
            && (old.pitch - p.pitch).abs() <= MAX_SURVEY_TURN
            && (self.bank - bank).cos() >= MAX_SURVEY_TURN.cos()
    }
}

impl Flight {
    pub(super) fn landing_status(&self) -> Option<(&'static str, &'static str)> {
        if self.diversion.is_some() {
            return Some((
                "改降",
                if self.alignment.is_some() {
                    "横移前调平"
                } else {
                    "转移至备降点"
                },
            ));
        }
        self.survey.as_ref().map(|scan| {
            if scan.direct.is_some() {
                ("预检", "检查进近净空")
            } else if scan.proposal.is_some() {
                ("备降", "等待确认")
            } else {
                ("备降", "搜索天然落点")
            }
        })
    }

    pub(super) fn request_landing(
        &mut self,
        p: Position,
        variant: usize,
        owner: Option<(u64, u64)>,
        pool: Option<&TaskPool>,
    ) {
        if let Some(scan) = self
            .survey
            .as_ref()
            .filter(|scan| scan.owner == owner && scan.current(p, self.bank, variant))
        {
            if let Some(leg) = scan.proposal
                && self.notice_time > 0.
            {
                let bank = self.bank;
                let alignment = handling::Alignment::new(p, bank);
                if alignment.is_some() {
                    let mut at = p;
                    let mut roll = 0.;
                    self.guard.variant = variant;
                    if self.guard.limit(
                        p,
                        bank,
                        DVec3::ZERO,
                        &mut at,
                        &mut roll,
                        p.altitude - handling::floor(p, bank, None),
                    ) {
                        self.notify("横移前调平受阻   ·   请先爬升");
                        return;
                    }
                }
                self.set_course(Course::Descent { from: leg.at(1.) });
                self.alignment = alignment;
                self.diversion = Some(leg);
                self.operation = "转移至备降点";
                self.notify("正在移向天然落点   ·   X 中止");
            }
            return;
        }
        let bank = self.bank;
        // Never defer a decision against a moving target. A pilot coming
        // in at speed keeps the synchronous, exact-position behaviour.
        if let Some(pool) = pool
            && self.velocity.length_squared() <= 0.01
            && self.cruise == 0.
            && self.avionics.hold.is_none()
        {
            self.notify("测量支点与下降净空   ·   X 取消");
            self.survey = Some(Survey {
                reason: String::new(),
                origin: p,
                bank: self.bank,
                variant,
                owner,
                next: 0,
                proposal: None,
                job: None,
                direct: Some(pool.spawn(async move { terrain::landing_from(p, variant, bank) })),
            });
            return;
        }
        self.finish_preflight(p, variant, owner, terrain::landing_from(p, variant, bank));
    }

    fn finish_preflight(
        &mut self,
        p: Position,
        variant: usize,
        owner: Option<(u64, u64)>,
        hazard: Option<&'static str>,
    ) {
        if let Some(reason) = hazard {
            self.find_clearing(p, variant, owner, reason);
        } else {
            self.notice.clear();
            self.notice_time = 0.;
            let bank = self.bank;
            let alignment = handling::Alignment::new(p, bank);
            self.set_course(Course::Descent { from: p });
            self.approach_bank = bank;
            self.alignment = alignment;
            if self.alignment.is_some() {
                self.operation = "进近调平";
            }
        }
    }

    pub(super) fn find_clearing(
        &mut self,
        p: Position,
        variant: usize,
        owner: Option<(u64, u64)>,
        reason: &str,
    ) {
        if p.altitude - handling::floor(p, 0., None) < terrain::TRANSFER_CLEARANCE {
            self.notify(format!("{reason}   ·   爬升后可搜索备降点"));
        } else if self.velocity.length_squared() > 0.01
            || self.cruise > 0.
            || self.avionics.hold.is_some()
        {
            self.notify(format!("{reason}   ·   X 停稳后按 L 搜索"));
        } else {
            self.notify(format!("{reason}   ·   搜索附近空地中"));
            self.survey = Some(Survey {
                // Keep the failure visible after this frame. Omit the
                // generic suggestion once there is a specific alternative.
                reason: reason.split('，').next().unwrap_or(reason).to_owned(),
                origin: p,
                bank: self.bank,
                owner,
                variant,
                direct: None,
                job: None,
                next: 0,
                proposal: None,
            });
        }
    }

    pub(super) fn survey_step(
        &mut self,
        log: &Journal,
        variant: usize,
        cancel: bool,
        rendered: bool,
    ) {
        let Some(scan) = self.survey.as_mut() else {
            return;
        };
        let unavailable = match scan.owner {
            None => log.walker.is_some(),
            Some(token) => {
                self.crew
                    .remote
                    .is_none_or(|c| (c.epoch, c.permit) != token || c.brake || c.outside)
                    || (log.walker.is_some() && !boarding::inside(log))
            }
        };
        if cancel
            || self.course.is_some()
            || unavailable
            || log.ground()
            || !scan.current(log.ship, self.bank, variant)
            || self.notice_time <= 0.
        {
            if self.notice_time > 0. {
                self.notice_time = 0.;
                self.notice.clear();
            }
            self.survey = None;
            return;
        }
        if let Some(task) = &mut scan.direct {
            let Some(hazard) = check_ready(task) else {
                self.notice_time = 4.5;
                return;
            };
            let owner = scan.owner;
            self.survey = None;
            self.finish_preflight(log.ship, variant, owner, hazard);
            return;
        }
        if scan.proposal.is_some() {
            return;
        }
        let pool = rendered
            .then(AsyncComputeTaskPool::try_get)
            .flatten()
            .map(|pool| &**pool);
        let completed = scan.next;
        match scan.poll(pool) {
            Poll::Pending => {
                // The deadline is for acting on a finished offer. A
                // slow terrain scan must not expire while its worker runs.
                self.notice_time = 4.5;
                if scan.next != completed {
                    let radius = RINGS[(scan.next - 1) / SPOKES];
                    self.notice = format!(
                        "{}\n搜索天然落点   ·   半径 {radius:.0} m   ·   X 取消",
                        scan.reason
                    );
                }
            }
            Poll::Ready(None) => {
                let message = format!("{}\n附近未找到安全落点   ·   请移向开阔地带", scan.reason);
                self.notify(message);
            }
            Poll::Ready(Some(leg)) => {
                scan.proposal = Some(leg);
                let tilt = terrain::stance(leg.at(1.));
                let slope = (tilt * Vec3::Y).angle_between(Vec3::Y).to_degrees();
                let heading = leg.bearing();
                self.notice = format!(
                    "{}\n备降点 {heading:03}° / {:.0} m   ·   坡度 {slope:.1}°   ·   L 确认   X 取消",
                    scan.reason,
                    leg.offset.length()
                );
                self.notice_time = 10.;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{input, log, simulation};
    use super::*;
    use KeyCode::*;

    #[test]
    fn denser_search_preserves_every_prior_candidate_and_visits_each_once() {
        for ring in 0..RINGS.len() {
            let mut headings = (0..SPOKES)
                .map(|i| bearing_angle(ring, i))
                .collect::<Vec<_>>();
            headings.sort_by(f64::total_cmp);
            assert!(
                headings
                    .windows(2)
                    .all(|h| (h[1] - h[0] - 10_f64.to_radians()).abs() < 1e-12)
            );
            for i in 0..12 {
                let old = (30 * i + 15 * (ring % 2)) as f64;
                assert!(
                    headings
                        .iter()
                        .any(|a| (a.to_degrees() - old).abs() < 1e-10)
                );
            }
        }
    }

    #[test]
    fn checkpoints_cover_the_fast_midpoint_and_both_ends() {
        let mut start = Position::anchor(2);
        start.altitude = 300.;
        for distance in RINGS {
            let leg = Leg {
                start,
                offset: DVec3::X * distance,
                elapsed: 0.,
                duration: 10.,
            };
            let samples = leg.checkpoints().collect::<Vec<_>>();
            assert_eq!(samples[0].up, start.up);
            assert_eq!(samples.last().unwrap().up, leg.at(1.).up);
            for pair in samples.windows(2) {
                let gap = pair[0].up.distance(pair[1].up) * start.radius();
                assert!(gap > 0. && gap <= 6.000001, "gap {gap}");
            }
        }
    }

    fn blocked_coast() -> App {
        let mut app = simulation();
        let mut p = Position::anchor(2);
        p.up = nav::normal(42.2969, 8.64565);
        p.east = nav::east(p.up);
        p.pitch = 0.;
        p.altitude = terrain::height(2, p.up) + 300.;
        assert!(terrain::landing_hazard(p).is_some());
        app.world_mut().resource_mut::<Passport>().log.ship = p;
        app
    }

    #[test]
    fn survey_tolerates_hover_residuals_but_never_rebases() {
        let app = blocked_coast();
        let origin = log(&app).ship;
        let mut flight = Flight::default();
        flight.find_clearing(origin, 0, None, "test");
        let survey = flight.survey.as_ref().unwrap();
        let mut current = origin;
        current.yaw += 0.002;
        current.advance(DVec3::X * 0.018);
        assert!(survey.current(current, 0.002, 0));
        assert!(!survey.current(current, 0.1, 0));
        current.advance(DVec3::X * 0.04);
        assert!(!survey.current(current, 0., 0));
    }

    #[test]
    fn background_survey_picks_the_same_first_leg_and_never_reuses_a_stale_offer() {
        let app = blocked_coast();
        let p = log(&app).ship;
        let pool = bevy::tasks::TaskPoolBuilder::new().num_threads(1).build();
        let search = |backend: Option<&TaskPool>| {
            let mut scan = Survey {
                reason: String::new(),
                origin: p,
                bank: 0.,
                owner: None,
                variant: 0,
                direct: None,
                job: None,
                next: 0,
                proposal: None,
            };
            let limit = std::time::Instant::now() + std::time::Duration::from_secs(60);
            loop {
                match scan.poll(backend) {
                    Poll::Pending => {
                        assert!(std::time::Instant::now() < limit);
                        if scan.job.is_some() {
                            std::thread::sleep(std::time::Duration::from_millis(1));
                        }
                    }
                    Poll::Ready(result) => return result.unwrap(),
                }
            }
        };
        assert_eq!(search(None).offset, search(Some(&pool)).offset);
        for canceled in [false, true] {
            let mut flight = Flight::default();
            flight.find_clearing(p, 0, None, "test");
            let scan = flight.survey.as_mut().unwrap();
            assert!(scan.poll(Some(&pool)).is_pending() && scan.job.is_some());
            let variant = usize::from(!canceled);
            flight.survey_step(log(&app), variant, canceled, false);
            assert!(flight.survey.is_none() && flight.course.is_none());
        }
    }

    fn delegated_coast() -> App {
        let mut app = blocked_coast();
        let ship = log(&app).ship;
        let mut crew = ship;
        boarding::deck::place(ship, &mut crew, Vec2::new(0., -16.36), ships::UPPER_DECK);
        app.world_mut().resource_mut::<Passport>().log.walker = Some(crew);
        assert!(boarding::inside(log(&app)));
        let mut f = app.world_mut().resource_mut::<Flight>();
        f.crew.remote = Some(squad::Cabin {
            epoch: 9,
            permit: 17,
            enabled: true,
            rest: Some(boarding::Place::Port),
            landing: true,
            ..default()
        });

        app
    }

    #[test]
    fn held_remote_l_scans_but_requires_a_second_press_to_fly() {
        let mut app = delegated_coast();
        let start = log(&app).ship;
        input(&mut app, None, 29);
        let f = app.world().resource::<Flight>();
        assert!(f.course.is_none() && f.survey.as_ref().unwrap().proposal.is_some());
        assert!(log(&app).ship.world().distance(start.world()) <= MAX_SURVEY_DRIFT);
        app.world_mut()
            .resource_mut::<Flight>()
            .crew
            .remote
            .as_mut()
            .unwrap()
            .landing = false;
        input(&mut app, None, 1);
        assert!(app.world().resource::<Flight>().course.is_none());
        app.world_mut()
            .resource_mut::<Flight>()
            .crew
            .remote
            .as_mut()
            .unwrap()
            .landing = true;
        input(&mut app, None, 2);
        assert_eq!(log(&app).sim.mode, dynamics::Mode::Autopilot);
        assert_eq!(log(&app).sim.stage, dynamics::Stage::Approach);
    }

    #[test]
    fn pilot_signal_loss_cancels_and_cannot_double_as_a_key_release() {
        let mut app = delegated_coast();
        input(&mut app, None, 2);
        let packet = app.world_mut().resource_mut::<Flight>().crew.remote.take();
        input(&mut app, None, 1);
        assert!(app.world().resource::<Flight>().survey.is_none());
        app.world_mut().resource_mut::<Flight>().crew.remote = packet;
        input(&mut app, None, 2);
        let f = app.world().resource::<Flight>();
        assert!(f.course.is_none() && f.survey.is_none());
    }

    #[test]
    fn the_rejected_leg_remains_visible_when_an_alternate_is_found() {
        let app = blocked_coast();
        let journal = log(&app);
        let mut flight = Flight::default();
        let hazard = "右后支脚会碰到岩石";
        flight.find_clearing(journal.ship, 0, None, &format!("{hazard}，请移动落点"));
        for _ in 0..=SPOKES * RINGS.len() / 3 {
            flight.survey_step(journal, 0, false, false);
            assert!(flight.notice.starts_with(hazard));
            if flight.survey.as_ref().unwrap().proposal.is_some() {
                flight.survey_step(journal, 0, false, false);
                assert!(flight.notice.starts_with(hazard));
                assert!(flight.notice.contains("L 确认"));
                assert!(!flight.notice.contains("请移动落点"));
                return;
            }
        }
        panic!("expected an alternative on the surveyed coast");
    }

    fn await_decision(f: &mut Flight, log: &Journal) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(90);
        loop {
            f.survey_step(log, 0, false, false);
            if f.survey.as_ref().is_none_or(|s| s.direct.is_none()) {
                break;
            }
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }

    #[test]
    fn worker_clearance_engages_exactly_once_and_stale_work_cannot_move_a_ship() {
        let pool = bevy::tasks::TaskPoolBuilder::new().num_threads(2).build();
        let mut log = Journal::new(2);
        let p = log.ship;
        let mut f = Flight::default();
        for cancel in [true, false] {
            f.request_landing(p, 0, None, Some(&pool));
            assert!(f.survey.as_ref().unwrap().direct.is_some());
            log.ship.yaw = p.yaw + if cancel { 0. } else { 0.2 };
            f.survey_step(&log, 0, cancel, false);
            assert!(f.course.is_none() && f.survey.is_none());
        }
        log.ship = p;
        f.request_landing(p, 0, None, Some(&pool));
        // Repeated taps while busy do not authorize a diversion.
        f.request_landing(p, 0, None, Some(&pool));
        assert!(f.course.is_none());
        await_decision(&mut f, &log);
        assert!(
            matches!(f.course,Some(Course::Descent{from}) if from.world()==p.world() && from.yaw==p.yaw)
        );
        assert!(f.survey.is_none() && f.diversion.is_none());
    }

    #[test]
    fn blocked_async_preflight_cannot_accept_its_own_proposal() {
        let pool = bevy::tasks::TaskPoolBuilder::new().num_threads(1).build();
        let app = blocked_coast();
        let log = log(&app);
        let mut f = Flight::default();
        f.request_landing(log.ship, 0, None, Some(&pool));
        await_decision(&mut f, log);
        assert!(f.course.is_none());
        for _ in 0..26 {
            f.survey_step(log, 0, false, false);
        }
        let at = f.survey.as_ref().unwrap().proposal.unwrap().at(1.);
        assert!(f.course.is_none());
        f.request_landing(log.ship, 0, None, Some(&pool));
        assert!(
            matches!(f.course,Some(Course::Descent{from}) if from.world()==at.world() && from.yaw==at.yaw)
        );
    }

    #[test]
    fn proposed_bearings_use_true_north_after_parallel_transport() {
        let mut start = Position::anchor(2);
        start.up = nav::normal(48., 179.999);
        start.east = nav::east(start.up);
        for (offset, expected) in [
            (DVec3::X, 90),
            (DVec3::NEG_Z, 0),
            (DVec3::Z, 180),
            (DVec3::NEG_X, 270),
        ] {
            let mut leg = Leg {
                start,
                offset: offset * 36.,
                elapsed: 0.,
                duration: 4.,
            };
            assert_eq!(leg.bearing(), expected);
            leg.start.east = start.up.cross(start.east).normalize();
            assert_eq!(leg.bearing(), (expected + 270) % 360);
        }
    }

    #[test]
    fn inspection_and_cockpit_look_do_not_discard_a_proposal_but_steering_does() {
        let mut app = blocked_coast();
        input(&mut app, Some(KeyL), 1);
        input(&mut app, None, 26);
        let ship = log(&app).ship;
        let pending = |a: &App| {
            a.world()
                .resource::<Flight>()
                .survey
                .as_ref()
                .unwrap()
                .proposal
                .is_some()
        };
        assert!(pending(&app));
        app.world_mut()
            .resource_mut::<AccumulatedMouseMotion>()
            .delta = Vec2::new(20., 8.);
        let mut buttons = ButtonInput::default();
        buttons.press(MouseButton::Right);
        app.insert_resource(buttons);
        for key in [None, Some(KeyF), None, Some(KeyP), None, Some(KeyP)] {
            input(&mut app, key, 1);
            assert!(pending(&app));
            assert!(log(&app).ship.world().distance(ship.world()) <= MAX_SURVEY_DRIFT);
        }
        app.insert_resource(ButtonInput::<MouseButton>::default());
        input(&mut app, None, 1);
        assert!(app.world().resource::<Flight>().survey.is_none());
    }

    #[test]
    fn remote_brake_wins_over_ready_preflight_and_offer_confirmation() {
        let mut app = simulation();
        let p = log(&app).ship;
        let pool = bevy::tasks::TaskPoolBuilder::new().num_threads(1).build();
        let brake = squad::Cabin {
            brake: true,
            enabled: true,
            ..default()
        };
        {
            let mut f = app.world_mut().resource_mut::<Flight>();
            f.request_landing(p, 0, None, Some(&pool));
            let job = pool.spawn(async { None });
            let limit = std::time::Instant::now() + std::time::Duration::from_secs(30);
            while !job.is_finished() {
                assert!(std::time::Instant::now() < limit);
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            f.survey.as_mut().unwrap().direct = Some(job);
            f.crew.remote = Some(brake);
        }
        input(&mut app, None, 1);
        let f = app.world().resource::<Flight>();
        assert!(f.survey.is_none() && f.course.is_none());
        let mut app = blocked_coast();
        input(&mut app, Some(KeyL), 1);
        input(&mut app, None, 26);
        app.world_mut().resource_mut::<Flight>().crew.remote = Some(brake);
        input(&mut app, Some(KeyL), 1);
        let f = app.world().resource::<Flight>();
        assert!(f.survey.is_none() && f.course.is_none());
    }

    #[test]
    fn braking_residue_does_not_block_a_scan_and_x_discards_the_offer() {
        let mut app = blocked_coast();
        app.world_mut().resource_mut::<Flight>().velocity = Vec3::X * 0.001;
        input(&mut app, Some(KeyL), 1);
        input(&mut app, None, 26);
        assert!(
            app.world()
                .resource::<Flight>()
                .survey
                .as_ref()
                .unwrap()
                .proposal
                .is_some()
        );
        input(&mut app, Some(KeyX), 1);
        let f = app.world().resource::<Flight>();
        assert!(f.survey.is_none() && f.course.is_none());
        input(&mut app, Some(KeyL), 1);
        assert!(app.world().resource::<Flight>().course.is_none());
    }

    #[test]
    fn approach_requires_consent_and_can_be_aborted() {
        let mut app = blocked_coast();
        let start = log(&app).ship;
        input(&mut app, Some(KeyL), 1);
        input(&mut app, None, 26);
        let f = app.world().resource::<Flight>();
        assert!(f.course.is_none());
        assert!(log(&app).ship.world().distance(start.world()) <= MAX_SURVEY_DRIFT);
        let leg = f.survey.as_ref().unwrap().proposal.unwrap();
        assert!(terrain::landing_hazard(leg.at(1.)).is_none());
        input(&mut app, Some(KeyL), 1);
        input(&mut app, None, 1);
        // Test the interruption during the first second, independent of automatic time acceleration.
        app.world_mut().resource_mut::<Flight>().command = Some(dynamics::Command::Warp(0));
        input(&mut app, None, 12);
        let here = log(&app).ship;
        let to = leg.at(1.);
        let progress = start.up.distance(to.up) - here.up.distance(to.up);
        assert!(progress * here.radius() > 0.05, "no lateral progress");
        assert!(here.altitude > terrain::height(here.body, here.up));
        assert!(matches!(
            log(&app).sim.stage,
            dynamics::Stage::Approach | dynamics::Stage::Descent
        ));
        let flight = app.world().resource::<Flight>();
        let pass = app.world().resource::<Passport>();
        assert!(flight.diversion.is_none() && flight.course.is_none());
        assert_eq!(crew::advertise(flight, pass).transit, 0);
        input(&mut app, Some(KeyX), 1);
        let f = app.world().resource::<Flight>();
        assert!(f.course.is_none() && f.diversion.is_none());
        assert_eq!(log(&app).sim.stage, dynamics::Stage::Idle);
        assert_eq!(log(&app).sim.mode, dynamics::Mode::Assist);
        // Braking takes thrust and time. Neither freeze nor teleport to the site.
        input(&mut app, None, 1);
        let delta = log(&app).ship.world().distance(here.world());
        assert!(delta > 0. && delta < 2., "{delta} m after abort");
    }

    #[test]
    fn ends_on_the_surveyed_slope_without_clearing_the_original_site() {
        let mut app = blocked_coast();
        let start = log(&app).ship;
        input(&mut app, Some(KeyL), 1);
        assert_eq!(
            app.world().resource::<Flight>().landing_status(),
            Some(("备降", "搜索天然落点"))
        );
        input(&mut app, None, 26);
        let f = app.world().resource::<Flight>();
        assert_eq!(f.landing_status(), Some(("备降", "等待确认")));
        let leg = f.survey.as_ref().unwrap().proposal.unwrap();
        input(&mut app, Some(KeyL), 1);
        assert_eq!(
            app.world().resource::<Flight>().landing_status(),
            Some(("改降", "转移至备降点"))
        );
        input(&mut app, None, 1);
        assert_eq!(log(&app).sim.stage, dynamics::Stage::Approach);
        let endpoint = leg.at(1.);
        assert!(app.world().resource::<Flight>().course.is_none());
        let mut descended = false;
        for _ in 0..1200 {
            input(&mut app, None, 1);
            descended |= log(&app).sim.stage == dynamics::Stage::Descent;
            if log(&app).ground() {
                break;
            }
        }
        let journal = log(&app);
        let miss = journal.ship.up.distance(endpoint.up) * endpoint.radius();
        assert!(
            descended && journal.ground() && journal.valid(),
            "{} (miss {miss} m)",
            journal.sim.status
        );
        assert!(miss < 1., "missed surveyed landing by {miss} m");
        assert!(terrain::landing_hazard(start).is_some());
    }
}
