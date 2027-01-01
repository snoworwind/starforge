//! Networked travel in a ship-local frame. A ship has exactly one physics
//! simulation, owned by its captain. Visitors never write a position to it.
use super::*;
use squad::{Cabin, Squad};
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

pub(super) const SIGNAL: Duration = Duration::from_millis(1500);
pub(super) const INPUT: Duration = Duration::from_millis(350);
pub(super) const DENIED: u32 = 1 << 31;

#[derive(Default)]
pub(super) struct Party {
    pub open: bool,
    pub captain: Option<u32>,
    pub delegated: bool,
    pub permit: u64,
    pub pilot: Option<u32>,
    pub passengers: Vec<u32>,
    pub epochs: BTreeMap<u32, u64>,
}

struct Stowed {
    captain: u32,
    cockpit: bool,
    avionics: avionics::Avionics,
    rooms: rooms::Systems,
    nav: (usize, [usize; 5], bool),
    boarding: boarding::Boarding,
}

#[derive(Default)]
pub(super) struct Watch {
    own: Option<Box<Stowed>>,
    epoch: u64,
    pub livery: Option<(usize, [u8; 3])>,
    pub captain: String,
    pub missing: bool,
    pub board_key: bool,
    pub open: bool,
    pub lock: bool,
    pub seal: u32,
    pub ready: bool,
    nonce: u32,
    pub delegated: bool,
    pub permit: u64,
    pub pilot: String,
    pub manifest: Vec<String>,
    pub ground_crew: bool,
    pub lift_slot: Option<usize>,
    pub automatic: bool,
    pub transit: u8,
    pub capture: Option<Quat>,
    pub progress: f32,
    pub eta: u16,
    pub destination: Option<usize>,
    pub remote: Option<Cabin>,
    landing_held: Option<(u64, u64)>,
    pub braking: bool,
    pub require_release: bool,
    send: Command,
    last: u32,
    request: Option<(u32, u8, u8, Instant)>,
    receipts: BTreeMap<u32, u32>,
    pub occupied: Vec<boarding::Place>,
    pub yield_seat: bool,
}
#[derive(Default, Clone, Copy)]
struct Command {
    axes: [i8; 5],
    brake: bool,
    boost: bool,
    land: bool,
    lift: bool,
}
impl Watch {
    // A cabin packet carries button levels. Only a release from the
    // same current controller can rearm its landing key. A missing packet
    // is neither consent to fly nor evidence that the button went up.
    pub fn landing_press(&mut self) -> bool {
        let Some(input) = self.remote else {
            return false;
        };
        let token = (input.epoch, input.permit);
        let pressed = input.landing && self.landing_held != Some(token);
        self.landing_held = input.landing.then_some(token);
        pressed && !input.brake
    }

    pub fn captain_brake(&mut self, brake: bool) {
        if let Some(p) = self.remote {
            let neutral = p.controls == [0; 5] && !p.brake && !p.boost && !p.landing && !p.lift;
            self.braking = brake || (self.braking && !neutral);
            if self.braking {
                self.remote = None;
            }
        }
    }
    // Require a fresh acknowledgement from every berth for this launch.
    pub fn arm(&mut self) {
        if self.seal == 0 {
            self.nonce = self.nonce.wrapping_add(1).max(1);
            self.seal = self.nonce;
            self.ready = false;
        }
    }
    pub fn aboard(&self) -> bool {
        self.own.is_some()
    }
    pub fn order(&mut self, station: u8, key: u8) -> bool {
        if !self.aboard() || self.missing || self.request.is_some() {
            return false;
        }
        self.last = (self.last + 1).rem_euclid(DENIED).max(1);
        self.request = Some((self.last, station, key, Instant::now()));
        true
    }
    pub fn clear_input(&mut self) {
        self.send = default();
    }
    pub fn input(&mut self, keys: &ButtonInput<KeyCode>, eligible: bool) {
        use KeyCode::*;
        self.clear_input();
        let held = keys.any_pressed([
            KeyW,
            KeyA,
            KeyS,
            KeyD,
            KeyX,
            Space,
            ControlLeft,
            ShiftLeft,
            ShiftRight,
            ArrowRight,
            ArrowLeft,
            ArrowUp,
            ArrowDown,
            KeyL,
        ]);
        if self.automatic || self.require_release || !eligible || !self.delegated || self.missing {
            self.require_release = held;
            return;
        }
        let pair = |a, b| (axis(keys, a, b) * 100.) as i8;
        self.send = Command {
            axes: [
                pair(KeyW, KeyS),
                pair(KeyD, KeyA),
                pair(Space, ControlLeft),
                pair(ArrowRight, ArrowLeft),
                pair(ArrowDown, ArrowUp),
            ],
            boost: keys.any_pressed([ShiftLeft, ShiftRight]),
            brake: keys.pressed(KeyX),
            land: keys.pressed(KeyL),
            lift: keys.pressed(Space),
        };
    }
}

fn exposed(log: &Journal) -> bool {
    !boarding::inside(log)
        || log
            .walker
            .is_some_and(|p| boarding::deck::local(log.ship, p).x > 8.4)
}

pub(super) fn advertise(f: &Flight, pass: &Passport) -> Cabin {
    let c = &f.crew;
    if !c.open && !c.aboard() {
        return default();
    }
    let log = &pass.log;
    let outside = log.ground() && log.walker.is_some() && exposed(log);
    let local = f.boarding.posture_anchor().or_else(|| {
        log.walker
            .filter(|_| {
                boarding::inside(log) || boarding::deck::on_platform(log) || f.boarding.busy()
            })
            .map(|p| {
                let pos = boarding::deck::local(log.ship, p);
                [
                    pos.x,
                    pos.y,
                    pos.z,
                    (p.yaw - log.ship.yaw).rem_euclid(std::f32::consts::TAU),
                ]
            })
    });
    let mut ack = [(0, 0); 7];
    for (row, (&id, &n)) in ack.iter_mut().zip(&c.receipts) {
        *row = (id, n)
    }
    let send = if f.panel == Panel::None && f.boarding.copilot() {
        c.send
    } else {
        default()
    };
    Cabin {
        transit: match f.course {
            Some(Course::Passage { .. }) => 1,
            // A receiver without capture_nav already sees the full
            // YXZ pose. It must not blend in the terrain slope a second time.
            // A lateral diversion has no fixed ground footprint either.
            Some(Course::Descent { .. }) if f.alignment.is_some() || f.diversion.is_some() => 0,
            Some(Course::Descent { .. }) => 2,
            Some(Course::Ascent { .. }) => 3,
            None if f.auto_vertical && !log.ground() => {
                if log.sim.stage == dynamics::Stage::Descent {
                    2
                } else {
                    3
                }
            }
            None => 0,
        },
        destination: match f.course {
            Some(Course::Passage { to, .. }) => Some(to.body),
            _ => None,
        },
        epoch: c.epoch,
        permit: c.permit,
        enabled: true,
        aboard: c.own.as_ref().map_or(0, |h| h.captain),
        local,
        park: log.berth.as_ref().map(|b| b.ship),
        seated: log.walker.is_none(),
        rest: f.boarding.place().filter(|_| f.boarding.settled()),
        motion: f.boarding.posture_motion(),
        ride: f.boarding.ride(),
        outside,
        seal: if outside { 0 } else { c.seal },
        busy: f.course.is_some()
            || f.gate.is_some()
            || f.boarding.eva_position().is_some()
            || matches!(
                log.sim.stage,
                dynamics::Stage::Launch | dynamics::Stage::Approach | dynamics::Stage::Descent
            ),
        controls: send.axes,
        brake: send.brake,
        landing: send.land,
        lift: send.lift,
        boost: send.boost,
        station: c.request.map(|(n, d, k, _)| (n, d, k)),
        systems: rooms::snapshot(pass, f),
        ack,
    }
}

pub(super) fn join(pass: &mut Passport, f: &mut Flight, cap: u32, pose: &squad::Pose, slot: usize) {
    let log = &mut pass.log;
    if f.panel == Panel::Missions {
        f.panel = Panel::None;
    }
    f.desk.pending = None;
    f.action = None;
    f.rendezvous = None;
    log.berth = Some(journal::Berth {
        // Keep all owner-only state off the visitor. In particular, a
        // docking target in Sol must not follow a host to Proxima.
        sim: Box::new(std::mem::take(&mut log.sim)),
        utc: log.utc,
        ship: log.ship,
        walker: log.walker,
        mode: log.mode,
        chart: f.plotted(),
    });
    f.crew.own = Some(Box::new(Stowed {
        captain: cap,
        cockpit: f.cockpit,
        avionics: std::mem::take(&mut f.avionics),
        rooms: std::mem::take(&mut f.rooms),
        nav: (f.target, f.waypoint, f.guidance),
        boarding: std::mem::take(&mut f.boarding),
    }));
    f.reset();
    f.helm.reset();
    f.hand = default();
    f.cockpit = false;
    f.release_scan = true;
    f.release_lift = true;
    f.guidance = false;
    f.chart_preview = None;
    f.apron = None;
    f.auto_vertical = false;
    f.target = pose.ship.body;
    f.instruments = default();
    (log.ship, f.crew.capture) = pose.deck_frame();
    log.sim.target = pose.ship.body;
    log.sim.state = pose.motion();
    log.sim.state.retime(pose.utc, log.utc);
    let mut p = log.ship;
    p.pitch = 0.;
    if pose.landed {
        log.mode = Mode::Walk;
        boarding::deck::place(
            log.ship,
            &mut p,
            boarding::deck::OUTER + boarding::deck::lift_offset(true, Some(slot + 1)),
            ships::PLATFORM_FLOOR,
        );
        p.yaw += std::f32::consts::FRAC_PI_2;
        f.notify("已站上友舰外梯   ·   长按 E 上升至气闸");
    } else {
        log.mode = Mode::Flight;
        let x = [7.8, 6.8, 5.8, 4.8, 3.8, 2.8, 1.8][slot % 7];
        boarding::deck::place(log.ship, &mut p, Vec2::new(x, -12.), ships::LOWER_DECK);
        p.yaw += std::f32::consts::FRAC_PI_2;
        f.notify("已通过气闸   ·   向前走到内梯，长按 E 上舰桥");
    }
    log.walker = Some(p);
    f.boarding.interrupt_hold(true);
}

pub(super) fn leave(pass: &mut Passport, f: &mut Flight) {
    let Some(old) = f.crew.own.take() else { return };
    pass.log.return_to_ship();
    f.reset();
    f.cockpit = old.cockpit;
    f.rooms = old.rooms;
    f.avionics = old.avionics;
    f.boarding = old.boarding;
    f.boarding.interrupt_hold(true);
    (f.target, f.waypoint, f.guidance) = old.nav;
    f.chart_preview = None;
    f.apron = None;
    f.auto_vertical = false;
    f.hand = default();
    f.helm.reset();
    f.instruments = default();
    f.release_lift = true;
    f.release_scan = true;
    let last = f.crew.last;
    f.crew = Watch { last, ..default() };
    f.notify("已回到原停泊位   ·   采样与个人记录保留");
    f.save(pass, false);
}

fn approach(log: &Journal, pose: &squad::Pose) -> bool {
    if log.ship.body != pose.ship.body || log.ground() != pose.landed {
        return false;
    }
    if pose.landed {
        log.mode == Mode::Walk
            && !boarding::inside(log)
            && log
                .walker
                .is_some_and(|p| boarding::to_ramp(p, pose.ship) <= 5.)
    } else {
        log.walker.is_none() && log.ship.world().distance(pose.ship.world()) <= 5000.
    }
}
fn follow(s: &mut Squad, pass: &mut Passport, f: &mut Flight, cap: u32, me: u32, now: Instant) {
    let Some(lead) = s
        .peers
        .get(&cap)
        .filter(|p| now.saturating_duration_since(p.received) < SIGNAL)
    else {
        f.crew.missing = true;
        return;
    };
    let pose = &lead.pose;
    if !f.crew.aboard() {
        // A late permission must not interrupt a warp, an EVA lift or
        // a newly started transition on the parked craft.
        if !approach(&pass.log, pose)
            || s.cabins
                .get(&cap)
                .is_some_and(|(p, _)| p.seal != 0 || p.busy)
            || f.course.is_some()
            || f.gate.is_some()
            || f.boarding.busy()
            || f.arrival.is_some()
        {
            s.office.cancel_boarding();
            return;
        }
        let slot = s
            .office
            .peers()
            .keys()
            .filter(|&&id| id < me && s.office.rides(id) == Some(cap))
            .count();
        join(pass, f, cap, pose, slot);
    }
    f.crew.captain.clone_from(&lead.name);
    f.crew.livery = Some((pose.variant, pose.paint));
    let before = pass.log.ship;
    let was_ground = pass.log.ground();
    let outside = was_ground && exposed(&pass.log);
    if outside && (!pose.landed || before.body != pose.ship.body) {
        // Never carry a surface walker through space on a late takeoff frame.
        s.office.cancel_boarding();
        f.crew.missing = true;
        return;
    }
    if before.body != pose.ship.body {
        f.apron = None;
        f.crew.transit = 0;
    }
    (pass.log.ship, f.crew.capture) = pose.deck_frame();
    pass.log.sim.target = pose.ship.body;
    pass.log.sim.state = pose.motion();
    pass.log.sim.state.retime(pose.utc, pass.log.utc);
    let displayed = pass.log.ship;
    let rel = pass.log.sim.state.surface_velocity(pass.log.utc);
    f.velocity = (displayed.frame().transpose()
        * (nav::body_to_inertial(displayed.body, pass.log.utc).inverse() * rel))
        .as_vec3();
    pass.log.mode = if pose.landed {
        Mode::Walk
    } else {
        Mode::Flight
    };
    if !outside {
        boarding::carry(&mut pass.log, f, before);
    }
    if !was_ground && pose.landed {
        f.feel.touchdown(pass.log.ship.body);
        f.notify("已着陆   ·   走到右舷外梯，长按 E 下船");
    }
    f.bank = if f.crew.capture.is_some() {
        0.
    } else {
        pose.bank
    };
    f.thrust = pose.thrust;
    let Some((frame, _)) = s
        .cabins
        .get(&cap)
        .filter(|(p, t)| p.enabled && p.aboard == 0 && now.saturating_duration_since(*t) < SIGNAL)
    else {
        f.crew.missing = true;
        return;
    };
    f.crew.missing = false;
    f.crew.ground_crew |= frame.outside && frame.local.is_none();
    f.crew.automatic = frame.busy || f.crew.capture.is_some();
    if f.crew.automatic {
        f.crew.require_release = true;
    }
    // Control locks and approach terrain follow the automatic course.
    // The matching attitude is carried by Pose even if Cabin arrives late.
    let transit = if f.crew.capture.is_some() {
        2
    } else {
        frame.transit
    };
    if pose.landed || transit != 0 {
        f.apron = None;
    } else {
        // The first manual pose may already have drifted sideways. Keep
        // the pad centered under the last vertical pose, as on the captain.
        if matches!(f.crew.transit, 2 | 3) {
            f.apron = Some(terrain::Landing::at(before));
        }
        f.clear_distant_apron(pose.ship);
    }
    f.crew.transit = transit;
    if transit != 1 {
        pass.log.visits |= 1 << pose.ship.body;
    }
    f.crew.destination = frame.destination;
    let (eta, progress, _) = frame.systems.course.unwrap_or_default();
    f.crew.eta = eta;
    f.crew.progress = f32::from(progress) / 100.;
    // Ride phase belongs to the physical platform, like the transmitted
    // feet. The 350 ms lease covers controls, not a car already moving.
    // The cabin freshness check above and the short pickup window still apply.
    if let Some(ride) = frame.ride
        && frame.seal == 0
    {
        boarding::share_lift(&pass.log, f, cap, ride);
    }
    f.crew.seal = if pose.landed && !outside {
        frame.seal
    } else {
        0
    };
    rooms::mirror(pass, f, frame.systems);
    if let Some(place) = frame.rest {
        f.crew.occupied.push(place);
    }
    if let Some((n, _, _, since)) = f.crew.request {
        if let Some((_, value)) = frame
            .ack
            .iter()
            .find(|&&(id, v)| id == me && v & !DENIED == n)
        {
            f.crew.request = None;
            f.notify(if value & DENIED == 0 {
                "舰上设备已执行"
            } else {
                "设备未执行   ·   检查站位和运行条件"
            });
        } else if since.elapsed() > Duration::from_secs(4) {
            f.crew.request = None;
            f.notify("设备回执逾时   ·   核对屏幕后再操作");
        }
    }
}

fn winner(claims: &[(boarding::Place, u32)], place: boarding::Place) -> Option<u32> {
    claims
        .iter()
        .filter_map(|&(p, id)| (p == place).then_some(id))
        .min()
}
pub(super) fn tick(s: &mut Squad, pass: &mut Passport, f: &mut Flight, now: Instant) {
    if std::mem::take(&mut f.crew.board_key)
        && s.connected()
        && !s.office.pending()
        && !f.crew.aboard()
    {
        let ramp = s
            .peers
            .iter()
            .filter_map(|(&id, peer)| {
                let actor = s.office.open_ramp(id)?;
                (peer.pose.landed
                    && now.saturating_duration_since(peer.received) < SIGNAL
                    && approach(&pass.log, &peer.pose))
                .then_some((actor, boarding::to_ramp(pass.log.eye(), peer.pose.ship)))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((actor, _)) = ramp {
            s.office.board_ramp(actor);
            f.notify("正在申请登舰   ·   请留在外梯旁，F8 查看回执");
        } else {
            f.notify("请靠近开放登舰的右舷外梯   ·   五米以内");
        }
    }
    let me = s.peer_id().unwrap_or(1);
    let party = s.office.party();
    let epoch = party.epochs.get(&me).copied().unwrap_or_default();
    if let Some(cap) = party.captain
        && f.crew
            .own
            .as_ref()
            .is_some_and(|h| h.captain != cap || f.crew.epoch != epoch)
    {
        leave(pass, f);
    }
    let c = &mut f.crew;
    c.epoch = epoch;
    c.open = party.open;
    if c.permit != party.permit || c.delegated != party.delegated {
        c.clear_input();
        c.require_release = true;
        c.braking = false;
    }
    c.permit = party.permit;
    c.delegated = party.delegated;
    c.lock = false;
    if party.captain.is_none() && (f.liftoff == 0. || party.passengers.is_empty()) {
        c.seal = 0;
    }
    c.ready = c.seal != 0;
    c.remote = None;
    c.pilot.clear();
    c.missing = false;
    c.occupied.clear();
    c.yield_seat = false;
    c.manifest.clear();
    c.ground_crew = false;
    // Both clients derive the same place in the car from the crew list.
    // Freeze it into the transit so departures cannot move a rider sideways.
    c.lift_slot = if party.captain.is_some() {
        Some(1 + party.passengers.iter().filter(|&&id| id < me).count())
    } else {
        (!party.passengers.is_empty()).then_some(0)
    };
    c.receipts.retain(|id, _| party.passengers.contains(id));
    if let Some(cap) = party.captain {
        follow(s, pass, f, cap, me, now);
        if f.crew.missing {
            f.crew.require_release = true;
        }
    }
    let own = f.boarding.place().filter(|_| f.boarding.settled());
    let mut claims = Vec::new();
    if let Some(place) = own {
        claims.push((place, me));
    }
    if let Some(cap) = party.captain
        && let Some(&place) = f.crew.occupied.first()
    {
        claims.push((place, cap));
    }
    for id in party.passengers {
        if id == me {
            continue;
        }
        let name = s.peers.get(&id).map_or("队员", |p| p.name.as_str());
        let Some((p, t)) = s.cabins.get(&id).filter(|(p, t)| {
            p.enabled
                && party.epochs.get(&id) == Some(&p.epoch)
                && p.aboard == party.captain.unwrap_or(me)
                && now.saturating_duration_since(*t) < SIGNAL
        }) else {
            f.crew.lock = true;
            f.crew.manifest.push(format!("{name} · 等待报到"));
            continue;
        };
        f.crew.ground_crew |= p.outside && p.local.is_none();
        if let Some(ride) = p.ride {
            boarding::share_lift(&pass.log, f, id, ride);
        }
        if let Some(place) = p.rest {
            f.crew.occupied.push(place);
            claims.push((place, id));
        }
        let location = if p.outside {
            "舱外 / 外梯"
        } else if let Some(seat) = p.rest {
            seat.label()
        } else if let Some([_, y, _, _]) = p.local {
            if y > 2. { "舰桥" } else { "主甲板" }
        } else {
            "等待位置"
        };
        f.crew.manifest.push(format!("{name} · {location}"));
        if party.captain.is_some() {
            continue;
        }
        f.crew.ready &= p.seal == f.crew.seal;
        f.crew.lock |= p.outside
            || !p.local.is_some_and(boarding::pressurized)
            || now.saturating_duration_since(*t) > INPUT;
        if let Some((seq, device, key)) = p.station
            && now.saturating_duration_since(*t) <= INPUT
            && f.crew
                .receipts
                .get(&id)
                .is_none_or(|old| seq > (old & !DENIED))
        {
            let ok = !p.outside
                && p.rest.is_none()
                && p.motion.is_none()
                && p.local
                    .is_some_and(|local| rooms::execute(pass, f, local, device, key));
            f.crew
                .receipts
                .insert(id, if ok { seq } else { seq | DENIED });
            if ok && f.course.is_none() && !f.boarding.busy() {
                f.save(pass, false);
            }
        }
        if party.pilot == Some(id) {
            f.crew.pilot = name.to_owned();
            if p.permit == party.permit
                && party.permit > 0
                && !p.outside
                && now.saturating_duration_since(*t) <= INPUT
                && matches!(
                    p.rest,
                    Some(boarding::Place::Port | boarding::Place::Starboard)
                )
            {
                f.crew.remote = Some(*p);
            }
        }
    }
    f.crew.yield_seat = own.is_some_and(|seat| winner(&claims, seat) != Some(me));
    if let Some(seat) = f.crew.remote.and_then(|c| c.rest)
        && winner(&claims, seat) != party.pilot
    {
        f.crew.remote = None;
    }
}

pub(super) fn combine(
    f: &Flight,
    keys: &ButtonInput<KeyCode>,
    mouse: Vec2,
    dt: f32,
) -> (ButtonInput<KeyCode>, Vec2) {
    use KeyCode::*;
    let mut out = keys.clone();
    let Some(c) = f.crew.remote else {
        return (out, mouse);
    };
    for ((pos, neg), v) in [(KeyW, KeyS), (KeyD, KeyA), (Space, ControlLeft)]
        .into_iter()
        .zip(c.controls)
    {
        if !keys.any_pressed([pos, neg]) && v != 0 {
            out.press(if v > 0 { pos } else { neg });
        }
    }
    if c.brake {
        out.press(KeyX)
    }
    if c.boost {
        out.press(ShiftLeft)
    }
    let turn = Vec2::new(c.controls[3] as f32, c.controls[4] as f32) * dt * 2.7;
    let mouse = if mouse.length_squared() > 0.01 || keys.pressed(KeyX) {
        mouse
    } else {
        turn
    };
    (out, mouse)
}

#[cfg(test)]
mod tests;
