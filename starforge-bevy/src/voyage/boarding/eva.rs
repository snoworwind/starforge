//! Tethered EVA in hull coordinates. The journal keeps the safe, pressurized
//! side of the lock as a checkpoint. Never serialize a transient free flyer.
use super::*;

mod boom;
mod control;
mod guides;
mod harness;
use control::{Control, brake};
mod hull;
mod reel;
use reel::Reel;
pub(in crate::voyage) use reel::ReelStatus;

pub(in crate::voyage) const TETHER_LENGTH: f32 = 120.;
pub(in crate::voyage) const TETHER_ANCHOR: Vec3 = Vec3::new(9.56, -1.39, -13.49);
const RETURN_BLOCKED: &str = "回舱已暂停   ·   靠近引导点后重新长按 E";
const DEPRESSURIZING: &str = "气闸减压   ·   安全索已连接";
const SUIT_SPEED: f32 = 12.;
// Float at the fairlead height once clear of the threshold. Returning
// to walking height outside the lock would scrape the raised sill with
// the boots during a straight inspection of the pressure door.
const EXIT: Vec3 = Vec3::new(
    15.5,
    TETHER_ANCHOR.y - suit::CHEST.y - eva_kit::SOCKET.y,
    -12.,
);
// Float clear of the raised sill and align with the centre of the lock
// before crossing. Even an activation by the jamb uses the full aperture.
const THRESHOLD: Vec3 = Vec3::new(8., TRANSFER + 0.10, EXIT.z);

fn airlock_path(door: Vec3, cycle: f32) -> Vec3 {
    if cycle < 0.2 {
        door.lerp(THRESHOLD, smooth(cycle * 5.))
    } else {
        THRESHOLD.lerp(EXIT, smooth((cycle - 0.2) / 0.6))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Recovery {
    Free,
    Braking,
    Winding,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ReelStep {
    Advanced,
    Feeding,
    Centering,
    TooLong,
}

pub(super) struct Eva {
    feet: Vec3,
    door: Vec3,
    cycle: f32,
    control: Control,
    recovery: Recovery,
    // Recovery must accommodate the whole suit. Only the thinner cable
    // can take a direct run from the fairlead to the backpack.
    line: Line,
    cable: Line,
    reel: Reel,
    socket_offset: Vec3,
    request: hull::Request,
}

#[cfg(test)]
fn pack_offset(yaw: f32) -> Vec3 {
    Quat::from_rotation_y(yaw) * (Vec3::Y * harness::HEIGHT - Vec3::X * harness::RADIUS)
}

impl Eva {
    fn returning(&self) -> bool {
        self.recovery != Recovery::Free
    }

    // The waist traveller moves its socket on a circular arc. Expand the
    // swept chord by the sagitta, including after a spring projection.
    fn clear_wire(&self, shell: &hull::Hull, guide: Vec3, feet: Vec3, offset: Vec3) -> bool {
        // A single expanded fan overestimates the sweep close to the
        // fixed guide. Subdivide only inconclusive arcs, interpolating
        // feet linearly but following the traveller's actual circle.
        fn leg(
            shell: &hull::Hull,
            guide: Vec3,
            a: Vec3,
            u: Vec3,
            b: Vec3,
            v: Vec3,
            depth: u8,
        ) -> bool {
            if u == v {
                return shell.wire_sweep(guide, a + u, b + v, 0.);
            }
            let radius = u.xz().length().max(v.xz().length());
            let half_chord2 = u.distance_squared(v) * 0.25;
            let sag =
                half_chord2 / (radius + (radius * radius - half_chord2).max(0.).sqrt()).max(1e-8);
            if shell.wire_sweep(guide, a + u, b + v, sag + 0.000015) {
                return true;
            }
            if depth == 0 || sag < 0.00002 {
                return false;
            }
            let Some(dir) = (u + v).with_y(0.).try_normalize() else {
                return false;
            };
            let m = a.midpoint(b);
            let w = dir * radius + Vec3::Y * ((u.y + v.y) * 0.5);
            leg(shell, guide, a, u, m, w, depth - 1) && leg(shell, guide, m, w, b, v, depth - 1)
        }
        leg(shell, guide, self.feet, self.socket_offset, feet, offset, 4)
    }

    // Commit a reel step only after the new socket and all guide changes
    // fit the physical cable. Failed attempts must not pop a waypoint.
    fn try_reel(&mut self, offset: Vec3, distance: f32, accel: f32, dt: f32) -> ReelStep {
        let mut next = self.feet;
        let mut route = self.line;
        route.reel(&mut next, distance);
        let Some((cable, length)) = route.payout(self, next, offset) else {
            return ReelStep::TooLong;
        };
        if length > TETHER_LENGTH || !cable.clear_move(self, next, offset) {
            return ReelStep::TooLong;
        }
        let old = self.cable.length(self.feet + self.socket_offset);
        // Only the component of the requested acceleration toward the
        // final fairlead can come from the winch. A changing pack angle
        // or a sudden cable shortcut is not translational acceleration.
        let direction = (next - self.feet).normalize_or_zero();
        let inward = (cable.last() - (next + offset)).normalize_or_zero();
        let assist = accel.max(0.) * direction.dot(inward).max(0.);
        if !self.reel.recover(old, length, assist, dt) {
            // A longer route needs a finite amount of payout. Stay on
            // the safe leg while the motor feeds the requested length.
            return ReelStep::Feeding;
        }
        self.feet = next;
        self.line = route;
        self.socket_offset = offset;
        self.cable = cable;
        ReelStep::Advanced
    }

    // A guide change can leave less room than a full carriage turn.
    // Retry in the old attitude without spending the motor budget twice.
    fn retrieve(&mut self, offset: Vec3, distance: f32, accel: f32, dt: f32) -> ReelStep {
        let initial = self.reel;
        let turn = self.try_reel(offset, distance, accel, dt);
        if turn == ReelStep::Advanced {
            return turn;
        }
        if offset != self.socket_offset {
            let pending = self.reel;
            self.reel = initial;
            let steady = self.try_reel(self.socket_offset, distance, accel, dt);
            if steady != ReelStep::TooLong {
                return steady;
            }
            self.reel = pending;
        }
        if turn != ReelStep::TooLong || distance == 0. {
            return turn;
        }

        // A short outward dogleg at the hard stop can often be freed
        // by centring the traveller inside its friction sector. Preserve
        // all waypoints and require measurable, monotonic progress.
        let centre = self.centre_eye(dt);
        let guide = self.cable.last() - self.feet;
        if guide.distance(centre) >= guide.distance(self.socket_offset) {
            return turn;
        }
        match self.try_reel(centre, 0., 0., dt) {
            ReelStep::Advanced => ReelStep::Centering,
            other => other,
        }
    }

    pub(super) fn hints(&self) -> (&'static str, &'static str) {
        if self.reel.waiting {
            ("正在放缆绕障", "暂时悬停   ·   绳长足够后自动继续回舱")
        } else if self.recovery == Recovery::Braking {
            ("正在制动", "停止漂移后自动回舱")
        } else if self.returning() && self.cycle < 1. {
            ("正在通过气闸", "等待舱内加压")
        } else if self.returning() {
            ("正在自动回舱", "沿引导路径返回气闸")
        } else if self.cycle < 1. {
            ("气闸减压   ·   正在出舱", "松开 E   ·   安全索已连接")
        } else if self.control.precision && !self.control.braking {
            (
                "近身微推    WASD 平移    空格 / Ctrl 升降",
                "松开方向键自动停稳    ·    长按 E 回舱",
            )
        } else {
            (
                "WASD 推进    空格 / Ctrl 升降    Shift 加速    X 制动",
                "按住右键环视   ·   Q 微推   ·   长按 E 收缆回舱",
            )
        }
    }
}

impl Boarding {
    pub(in crate::voyage) fn eva_socket(&self) -> Option<Vec3> {
        self.eva.as_ref().map(|s| s.feet + s.socket_offset)
    }

    pub(in crate::voyage) fn eva_reel(&self) -> Option<ReelStatus> {
        let s = self.eva.as_ref()?;
        Some(s.reel.status(self.eva_distance()?))
    }

    pub(in crate::voyage) fn eva_distance(&self) -> Option<f32> {
        let s = self.eva.as_ref()?;
        let socket = self.eva_socket()?;
        if s.cycle < 1. && socket.x <= TETHER_ANCHOR.x {
            return Some(0.);
        }
        Some(s.cable.length(socket))
    }

    pub(in crate::voyage) fn eva_recovery_bend(&self) -> Option<Vec3> {
        let s = self.eva.as_ref()?;
        (s.cycle == 1. && s.line.count > 2).then(|| s.line.last())
    }

    pub(in crate::voyage) fn eva_braking(&self) -> bool {
        self.eva.as_ref().is_some_and(|s| match s.recovery {
            Recovery::Free => s.control.braking,
            Recovery::Braking => true,
            Recovery::Winding => false,
        })
    }

    pub(in crate::voyage) fn eva_winding(&self) -> bool {
        self.eva
            .as_ref()
            .is_some_and(|s| s.recovery == Recovery::Winding)
    }

    pub(in crate::voyage) fn eva_returning(&self) -> bool {
        self.eva.as_ref().is_some_and(Eva::returning)
    }

    pub(in crate::voyage) fn eva_segment(
        &self,
        index: usize,
        socket: Vec3,
    ) -> Option<(Vec3, Vec3)> {
        let s = self.eva.as_ref()?;
        if s.cycle < 1. {
            return (index == 0 && socket.x > TETHER_ANCHOR.x).then_some((TETHER_ANCHOR, socket));
        }
        if index >= s.cable.count {
            return None;
        }
        let end = if index + 1 == s.cable.count {
            socket
        } else {
            s.cable.points[index + 1]
        };
        Some((s.cable.points[index], end))
    }
    pub(in crate::voyage) fn eva_position(&self) -> Option<Vec3> {
        self.eva.as_ref().map(|s| s.feet)
    }
    pub(in crate::voyage) fn eva_opening(&self) -> f32 {
        self.eva
            .as_ref()
            .map_or(0., |s| smooth(s.cycle * 5.) * smooth((1. - s.cycle) * 5.))
    }
}

pub(super) fn denied(log: &Journal, f: &Flight) -> Option<&'static str> {
    if f.crew.aboard() || f.crew.open || !f.crew.manifest.is_empty() || f.crew.remote.is_some() {
        Some("请先结束同舰航行并关闭登舰")
    } else if f.course.is_some() || f.cruise > 0. || f.gate.is_some() || log.sim.warp != 0 {
        Some("请先结束跃迁、巡航与时间加速")
    } else if log.sim.acceleration.length() > 2.
        || log.sim.vehicle.omega.length() > 0.08
        || log.sim.vehicle.pressure > 50.
    {
        Some("请减小过载与角速度，在稀薄大气之外出舱")
    } else if log.ship.altitude < (0.2 * log.ship.radius()).min(100_000.) {
        Some("请先升至安全轨道，保持自由滑行")
    } else {
        None
    }
}

pub(super) fn start(log: &mut Journal, f: &mut Flight, variant: usize, commands: &mut Commands) {
    let p = log.walker.as_mut().unwrap();
    let door = local(log.ship, *p);
    f.mouse = Vec2::ZERO;
    p.yaw = log.ship.yaw - PI * 0.5;
    p.pitch = 0.;
    f.boarding.eva_spin = log.sim.vehicle.omega;
    f.boarding.eva_alpha = DVec3::ZERO;
    f.boarding.eva = Some(Eva {
        feet: door,
        door,
        cycle: 0.,
        control: Default::default(),
        recovery: Recovery::Free,
        line: Line::new(),
        cable: Line::direct(),
        reel: Reel::default(),
        socket_offset: harness::eye(door, TETHER_ANCHOR),
        request: hull::Request::prepare(commands, variant),
    });
    f.boarding.velocity = Vec3::ZERO;
    f.cockpit = false;
    f.notify(DEPRESSURIZING);
}

// Headless and missing-asset fallback for the common prow and widest wing.
// Test a suit centre with allowances for helmet and boots.
fn blocked(p: Vec3) -> bool {
    (-8.2..=13.).contains(&p.y)
        && (-40.5..=40.5).contains(&p.z)
        && p.x.abs() < if p.z < -10.6 { 15. } else { 25.5 }
}

// Test the whole sweep, including diagonal segments that may cross a
// corner even when both endpoints have ample clearance. Coordinates are
// suit centres, with the same helmet/boot margins as free flight.
fn clear(a: Vec3, b: Vec3) -> bool {
    free_fraction(a, b) == 1.
}

fn free_fraction(a: Vec3, b: Vec3) -> f32 {
    let mut first = 1_f32;
    for (width, fore, aft) in [(15., -40.5, -10.6), (25.5, -10.6, 40.5)] {
        let lo = Vec3::new(-width, -8.2, fore);
        let hi = Vec3::new(width, 13., aft);
        let mut enter = 0_f32;
        let mut exit = 1_f32;
        for i in 0..3 {
            let d = b[i] - a[i];
            if d.abs() < 1e-6 {
                if a[i] <= lo[i] || a[i] >= hi[i] {
                    exit = -1.;
                    break;
                }
            } else {
                let u = (lo[i] - a[i]) / d;
                let v = (hi[i] - a[i]) / d;
                enter = enter.max(u.min(v));
                exit = exit.min(u.max(v));
            }
        }
        if enter < exit {
            first = first.min(enter);
        }
    }
    first
}

// Reserve space for serial contacts around the cabin, wing and nacelles.
// The renderer and instruments read the same bounded list as the winch.
const MOUTH: Vec3 = Vec3::new(EXIT.x, EXIT.y + 1., EXIT.z);
pub(in crate::voyage) const CABLE_SEGMENTS: usize = 24;

#[derive(Clone, Copy, PartialEq)]
struct Line {
    points: [Vec3; CABLE_SEGMENTS],
    contacts: [u8; CABLE_SEGMENTS],
    count: usize,
}

impl Line {
    fn new() -> Self {
        let mut points = [MOUTH; CABLE_SEGMENTS];
        points[0] = TETHER_ANCHOR;
        Self {
            points,
            contacts: [0; CABLE_SEGMENTS],
            count: 2,
        }
    }

    fn direct() -> Self {
        Self {
            count: 1,
            ..Self::new()
        }
    }

    fn cable(self, socket: Vec3, hull: Option<&hull::Hull>) -> Self {
        let Some(shell) = hull else {
            return self;
        };
        if shell.wire_clear(TETHER_ANCHOR, socket) {
            return Self::direct();
        }
        // Skip the staging point whenever the thinner cable can see a
        // later guide. The recovery route remains unchanged.
        for first in (2..self.count).rev() {
            if shell.wire_clear(TETHER_ANCHOR, self.points[first]) {
                let mut wire = Self::direct();
                for &guide in &self.points[first..self.count] {
                    wire.points[wire.count] = guide;
                    wire.count += 1;
                    if shell.wire_clear(guide, socket) {
                        break;
                    }
                }
                return wire;
            }
        }
        self
    }

    fn last(&self) -> Vec3 {
        self.points[self.count - 1]
    }

    fn length(&self, end: Vec3) -> f32 {
        if self.count == 1 {
            return self.last().distance(end);
        }
        // A sequence of short guide legs after a long payout can
        // otherwise lose more than the absorber's position tolerance.
        let tail = self.last().as_dvec3().distance(end.as_dvec3());
        (self.points[..self.count]
            .windows(2)
            .map(|p| p[0].as_dvec3().distance(p[1].as_dvec3()))
            .sum::<f64>()
            + tail) as f32
    }

    fn route(&self, previous: Vec3, end: Vec3, hull: Option<&hull::Hull>) -> Option<Self> {
        let traversable = |a, b| hull.map_or_else(|| clear(a, b), |h| h.clear(a, b));
        if traversable(MOUTH, end) {
            return Some(Self::new());
        }
        let mut best = *self;
        let mut cost = if self.count > 2 && traversable(self.last(), end) {
            self.length(end)
        } else {
            f32::INFINITY
        };
        let mut via = |nodes: &[Vec3]| {
            let mut route = Self::new();
            for &node in nodes {
                route.points[route.count] = node;
                route.count += 1;
            }
            let distance = route.length(end);
            // Reject longer candidates before doing triangle sweeps.
            // The small bias avoids flicker between equivalent paths.
            if distance + 0.05 < cost
                && traversable(route.last(), end)
                && route.points[1..route.count]
                    .windows(2)
                    .all(|p| traversable(p[0], p[1]))
            {
                best = route;
                cost = distance;
            }
        };
        let wing = MOUTH.with_x(26.);
        let nose = MOUTH.with_z(-41.);
        via(&[wing]);
        via(&[nose]);
        via(&[nose, nose.with_x(-15.5)]);
        via(&[wing, wing.with_z(41.)]);
        for h in [-8.8, 13.6] {
            let edge = MOUTH.with_y(h);
            via(&[edge]);
            via(&[edge, edge.with_x(-15.5)]);
            via(&[edge, edge.with_x(-26.)]);
            via(&[edge, wing.with_y(h)]);
            // Aft recesses can be hidden by both engine nacelles. Approach
            // vertically from a clear point directly above or below the suit.
            if hull.is_some() && end.z > 0. {
                via(&[edge, end.with_y(h)]);
            }
        }
        if cost.is_finite() {
            return Some(best);
        }
        // A recessed service panel can hide all fixed guides. Keep the
        // last reachable point as a bend so the reel can retrace the turn.
        // If there is no spare bend, veto the move instead of stranding the pilot.
        if self.count < CABLE_SEGMENTS && traversable(previous, end) {
            let mut route = *self;
            route.points[route.count] = previous;
            route.count += 1;
            return Some(route);
        }
        None
    }

    fn target(&self) -> Vec3 {
        if self.count == 2 {
            EXIT
        } else {
            self.last() - Vec3::Y
        }
    }

    // One waypoint per tick, even if the remaining travel budget is
    // larger. Never interpolate diagonally across an unwrapped corner.
    fn reel(&mut self, feet: &mut Vec3, distance: f32) {
        let target = self.target();
        let delta = target - *feet;
        if delta.length() <= distance {
            *feet = target;
            if self.count > 2 {
                self.count -= 1;
            }
        } else {
            *feet += delta.normalize_or_zero() * distance;
        }
    }
}

// Split only when a long press or the last reverse pulse finishes
// inside the tick. Return true to latch the recall after the manual
// portion, even if the key is released on the very next frame.
fn recovery_slice(b: &mut Boarding, down: bool, dt: f32) -> (f32, bool) {
    let pilot = b.eva.as_ref().unwrap();
    match pilot.recovery {
        Recovery::Free if pilot.cycle == 1. && down && !b.release => {
            // Accumulating the 520 ms hold at 1 kHz can lose a few
            // microseconds. Coalesce events at the tick boundary.
            const EPSILON: f32 = 0.000004;
            let until = (HOLD - b.held).max(0.);
            let slice = if until + EPSILON < dt { until } else { dt };
            b.held += slice;
            (slice, b.held >= HOLD - EPSILON)
        }
        Recovery::Braking => {
            let stop = b.velocity.length() / reel::DECEL;
            (if stop > 0. { dt.min(stop) } else { dt }, false)
        }
        _ => (dt, false),
    }
}

pub(super) fn update(
    log: &mut Journal,
    f: &mut Flight,
    keys: &ButtonInput<KeyCode>,
    mouse: Vec2,
    dt: f32,
) {
    if !dt.is_finite() || dt <= 0. {
        return;
    }
    // Spread the measured rotation over the frame. Applying it all on
    // the first tick creates low-frequency torque pulses at low FPS.
    f.boarding.eva_alpha = (log.sim.vehicle.omega - f.boarding.eva_spin) / f64::from(dt);
    f.boarding.eva_spin = log.sim.vehicle.omega;
    let prior = f.boarding.eva.as_ref().unwrap().reel;
    let steps = (dt * 120.).ceil() as usize;
    let step = dt / steps as f32;
    let motion = mouse.clamp_length_max(500.) / steps as f32;
    let mut load = reel::FrameLoad::default();
    for _ in 0..steps {
        let mut left = step;
        while left > 0. {
            let (slice, latch) = recovery_slice(&mut f.boarding, keys.pressed(KeyCode::KeyE), left);
            let velocity = f.boarding.velocity;
            if slice > 0. {
                advance(log, f, keys, motion * (slice / step), slice);
                f.boarding
                    .helmet
                    .accelerate(f.boarding.velocity - velocity, slice);
                let Some(pilot) = f.boarding.eva.as_mut() else {
                    return;
                };
                if pilot.cycle == 1. {
                    let tail = pilot.feet + pilot.socket_offset - pilot.cable.last();
                    pilot
                        .control
                        .swing_loop(tail, pilot.socket_offset, f.boarding.velocity, slice);
                }
                load.sample(pilot.reel);
                left -= slice;
            }
            if latch {
                if f.notice == RETURN_BLOCKED {
                    f.notice.clear();
                    f.notice_time = 0.;
                }
                let b = &mut f.boarding;
                b.held = 0.;
                let pilot = b.eva.as_mut().unwrap();
                pilot.recovery = Recovery::Braking;
                pilot.control.precision = false;
                pilot.control.thrust = false;
                pilot.control.braking = true;
            }
        }
    }
    let view = log.walker.map(|p| f.boarding.view(p));
    let pilot = f.boarding.eva.as_mut().unwrap();
    pilot.reel.finish_frame(prior, dt, load);
    if let Some(p) = view {
        // Sweep once between the positions actually shown, even when
        // one rendered frame integrates several suit simulation ticks.
        let head = Quat::from_euler(EulerRot::YXZ, p.yaw - log.ship.yaw, p.pitch, 0.);
        pilot.frame_camera(head, f.cockpit, dt);
    }
}

fn advance(log: &mut Journal, f: &mut Flight, keys: &ButtonInput<KeyCode>, mouse: Vec2, dt: f32) {
    use KeyCode::*;
    let Some(p) = &mut log.walker else {
        f.boarding.eva = None;
        return;
    };
    let old_yaw = p.yaw;
    let suit = f.boarding.eva.as_mut().unwrap();
    let fine = keys.pressed(KeyQ) && suit.cycle == 1. && !suit.returning();
    let turn = suit.control.turn(mouse, p.pitch, dt, fine);
    suit.control.orient(&mut p.yaw, &mut p.pitch, turn);

    let b = &mut f.boarding;
    let s = b.eva.as_mut().unwrap();
    // Cover stationary pilots, braking and automatic return as well
    // as powered flight. Run before selecting the carriage target.
    s.adopt_shell();
    if s.cycle < 1.
        || (s.recovery == Recovery::Winding
            && s.feet == EXIT
            && (s.line.count == 2 || s.cable.count == 1))
    {
        // Finish taking up any slack released by the last guide before
        // stowing the tether and shutting the pressure door.
        if s.cycle == 1. {
            b.velocity = Vec3::ZERO;
            // A guide retained for the preceding leg can now be
            // releasable. Sweep the traveller towards the lock with
            // the same cable checks and motor limits as free flight.
            let dock = harness::eye(EXIT, TETHER_ANCHOR);
            let gap = s.socket_offset.distance_squared(dock);
            let guides = s.cable.count;
            if (guides > 1 && s.request.hull().is_some()) || (guides == 1 && gap > 1e-8) {
                let step = s.try_reel(s.dock_eye(dt), 0., 0., dt);
                // Never stow a loop still caught on hardware. A motor
                // feed is finite; a motionless, unreleased guide is not.
                let jam = step == ReelStep::Advanced
                    && s.cable.count >= guides
                    && s.socket_offset.distance_squared(dock) >= gap;
                if jam && gap <= 1e-8 && s.ease_guide(dt) {
                    return;
                }
                s.control.unhook = None;
                if jam || step == ReelStep::TooLong {
                    if step == ReelStep::TooLong {
                        s.reel.follow(s.cable.length(s.feet + s.socket_offset), dt);
                    }
                    p.yaw = old_yaw;
                    s.control.cancel_yaw();
                    s.recovery = Recovery::Free;
                    b.interrupt_hold(keys.pressed(KeyE));
                    f.notify(RETURN_BLOCKED);
                }
                return;
            }
            let length = s.cable.length(s.feet + s.socket_offset);
            if s.reel.status(length).slack > ReelStatus::SLACK + 0.001 {
                s.reel.follow(length, dt);
                p.yaw = old_yaw;
                s.control.cancel_yaw();
                return;
            }
        }
        let direction = if s.returning() { -1. } else { 1. };
        s.cycle = (s.cycle + direction * dt / 2.4).clamp(0., 1.);
        s.feet = airlock_path(s.door, s.cycle);
        let offset = harness::eye(s.feet, TETHER_ANCHOR);
        s.socket_offset = offset;
        s.cable = Line::direct();
        if s.cycle == 1. {
            if f.notice == DEPRESSURIZING {
                f.notice.clear();
                f.notice_time = 0.;
            }
            s.feet = EXIT;
            // Use the same shell for the first exterior camera frame.
            s.adopt_shell();
        }
        let socket = s.feet + offset;
        if s.returning() && socket.x <= TETHER_ANCHOR.x {
            s.reel.wind(0., dt);
        } else {
            // Pre-feed the leader while the lock is depressurizing.
            let length = if !s.returning() && s.cycle >= 0.8 && s.request.hull().is_none() {
                s.line.length(socket)
            } else {
                s.cable.length(socket)
            };
            s.reel.follow(length, dt);
        }
        if s.cycle == 0. && s.returning() {
            b.eva = None;
            b.velocity = Vec3::ZERO;
            b.interrupt_hold(keys.pressed(KeyE));
            p.yaw = log.ship.yaw + PI * 0.5;
            p.pitch = 0.;
            f.notify("气闸已加压   ·   已返回主甲板");
        }
        return;
    }
    let offset = s.carriage(dt);
    if s.recovery == Recovery::Braking && b.velocity == Vec3::ZERO {
        s.recovery = Recovery::Winding;
        // Winding bypasses the manual thrust branch below. Release
        // the braking cue even if recovery started during a boost.
        s.control.braking = false;
        s.control.thrust = false;
    }
    if s.recovery == Recovery::Winding {
        let before = s.feet;
        let target = s.line.target();
        // Waypoints are rest-to-rest. Keep the suit and its traveller
        // stationary for any guide release, never interrupt a moving leg.
        if b.velocity == Vec3::ZERO
            && !s.reel.waiting
            && s.line.count > 2
            && s.cable.count > 1
            && before != EXIT
            && s.ease_checkpoint(dt)
        {
            return;
        }
        let initial = b.velocity.length();
        let (distance, speed) = Reel::travel(initial, before.distance(target), dt);
        // Normalizing the route can round a constant cruise speed down
        // by a couple of ULPs. That is not a new acceleration command.
        let gain = speed - initial;
        let accel = if gain > 4. * f32::EPSILON * initial {
            gain / dt
        } else {
            0.
        };
        let step = s.retrieve(offset, distance, accel, dt);
        if step == ReelStep::TooLong {
            p.yaw = old_yaw;
            s.control.cancel_yaw();
            s.recovery = Recovery::Free;
            s.reel.follow(s.cable.length(s.feet + s.socket_offset), dt);
            b.velocity = Vec3::ZERO;
            b.interrupt_hold(keys.pressed(KeyE));
            f.notify(RETURN_BLOCKED);
            return;
        }
        // A tiny first acceleration step can round back to the same f32
        // position. Preserve that speed unless the drum explicitly waited.
        b.velocity = if (s.feet == target && target != EXIT) || step != ReelStep::Advanced {
            Vec3::ZERO
        } else {
            (target - before).normalize_or_zero() * speed
        };
        return;
    }
    // Integrate the thrust vector at mid-turn. The helmet's independent
    // viewing offset is used only after the entire simulation frame.
    let attitude = Quat::from_euler(
        EulerRot::YXZ,
        old_yaw - log.ship.yaw + turn.x * 0.5,
        p.pitch - turn.y * 0.5,
        0.,
    );
    let drive = attitude * Vec3::new(axis(keys, KeyD, KeyA), 0., axis(keys, KeyS, KeyW))
        + Vec3::Y * axis(keys, Space, ControlLeft);
    let drive = drive.clamp_length_max(1.);
    let v = &mut b.velocity;
    s.control.braking = s.returning() || keys.pressed(KeyX);
    s.control.thrust = !s.control.braking && drive != Vec3::ZERO;
    // Releasing the modifier together with the translation keys must
    // still complete a trim stop. A new free-flight input overrides it.
    s.control.precision = !s.control.braking
        && (keys.pressed(KeyQ) || (s.control.precision && drive == Vec3::ZERO && *v != Vec3::ZERO));
    let travel = if s.control.braking {
        brake(v, dt)
    } else if s.control.precision {
        s.trim(v, drive, dt)
    } else {
        let boost = keys.any_pressed([ShiftLeft, ShiftRight]);
        let drift = free::relative(&log.sim, s.feet, *v, b.eva_alpha);
        control::thrust(v, drift + drive * if boost { reel::DECEL } else { 3. }, dt)
    };
    // Compensated displacement keeps even a millimetre-per-second
    // coast moving at long payout. Carry only representation error on
    // an unconstrained chord, never travel rejected by the wall or reel.
    let before = s.feet;
    let proposed = travel + s.control.drift_carry;
    let velocity = *v;
    s.maneuver(v, proposed, offset, dt);
    s.control.drift_carry = if *v != Vec3::ZERO && *v == velocity && s.feet == before + proposed {
        proposed - (s.feet - before)
    } else {
        Vec3::ZERO
    };
}

impl Eva {
    // A jammed traveller must not kill an unrelated coast. Retry in the
    // original attitude, preserving the same drum budget. At a taut
    // corner, allow an admissible tangent before stopping completely.
    fn maneuver(&mut self, v: &mut Vec3, travel: Vec3, offset: Vec3, dt: f32) -> bool {
        let prior = self.reel;
        let intended = *v;
        if self.fly(v, travel, offset, dt) {
            return true;
        }
        if offset != self.socket_offset {
            self.reel = prior;
            *v = intended;
            if self.fly(v, travel, self.socket_offset, dt) {
                return false;
            }
        }
        let n = (self.feet + self.socket_offset - self.cable.last()).normalize_or_zero();
        let outward = travel.dot(n);
        if outward > 0. {
            let feeding = self.reel;
            self.reel = prior;
            *v = intended - n * intended.dot(n).max(0.);
            let tangent = travel - n * outward;
            if tangent.length_squared() > 1e-12 && self.fly(v, tangent, self.socket_offset, dt) {
                return false;
            }
            self.reel = feeding;
        }
        *v = Vec3::ZERO;
        false
    }

    // Commit the pose, recovery path and wire as a single transaction.
    // A rejected move may still request payout in preparation for a bend.
    fn fly(&mut self, v: &mut Vec3, travel: Vec3, offset: Vec3, dt: f32) -> bool {
        let before = self.feet;
        let mut feet = before;
        let origin = before + Vec3::Y;
        let hull = self.request.hull();
        let old_length = self.cable.length(before + self.socket_offset);
        if travel == Vec3::ZERO && offset == self.socket_offset {
            self.reel.follow(old_length, dt);
            return true;
        }
        let inbound = *v;
        if let Some(shell) = hull {
            feet += shell.travel(origin, travel, v);
        } else {
            for i in 0..3 {
                let mut next = feet;
                next[i] += travel[i];
                if blocked(next + Vec3::Y) || !clear(origin, next + Vec3::Y) {
                    v[i] = 0.;
                } else {
                    feet = next;
                }
            }
        }
        let center = feet + Vec3::Y;
        let Some((route, cable, length)) = self.line.track(self, feet, offset) else {
            self.reel.follow(old_length, dt);
            return false;
        };
        let socket = feet + offset;
        let moved = before.distance(feet) + offset.distance(self.socket_offset);
        let mut reel = self.reel;
        reel.follow(length, dt);
        if length > old_length + moved + 0.001 && length > reel.deployed() {
            // A discontinuous guide change may consume additional slack, but
            // cannot stretch the absorber or pull the pilot across a corner.
            if length <= TETHER_LENGTH {
                self.reel = reel;
            } else {
                self.reel.follow(old_length, dt);
            }
            return false;
        }
        let n = (socket - cable.last()).normalize_or_zero();
        let swing = if self.socket_offset == offset {
            0.
        } else {
            cable.last().distance(socket) - cable.last().distance(feet + self.socket_offset)
        };
        let mut resolved = *v;
        // Preserve angular momentum only for a fixed, taut span. A new
        // guide, a moving socket or inward motion must still release it.
        let correction = if old_length >= TETHER_LENGTH - 0.00005
            // A slow radial approach may still have several braking
            // ticks within 50 µm. Only a true tangent gets early capture.
            && (old_length >= TETHER_LENGTH || (before+offset-cable.last()).normalize_or_zero().dot(*v) <= 0.00001)
            && length >= TETHER_LENGTH - 0.00005
            && old_length >= self.reel.deployed()
            && self.socket_offset == offset
            && self.cable.last() == cable.last()
            && reel.redirect(
                before + offset - cable.last(),
                socket - cable.last(),
                &mut resolved,
                dt,
            ) {
            (length - TETHER_LENGTH).max(0.)
        } else {
            let (correction, impulse) = reel.constrain(old_length, length, v.dot(n), swing, dt);
            resolved -= n * impulse;
            correction
        };
        if correction > 0. {
            let mut limited = center - n * correction;
            // The socket can cross x=128 m while the line is 120 m.
            // Position spacing then doubles to 15 µm. Correct the actual
            // residual before rounding inward, and verify the final pose.
            let residual = cable.length(limited - Vec3::Y + offset) - reel.reach();
            if residual > 0. {
                limited -= n * (residual + 0.00002);
            }
            // The spring projection must clear the original movement chord
            // and the whole recovery leg, including the backpack socket.
            if (residual > 0. && cable.length(limited - Vec3::Y + offset) > reel.reach())
                || correction > moved + 0.001
                || correction > cable.last().distance(socket)
                || !hull.map_or_else(
                    || clear(origin, limited) && clear(route.last(), limited),
                    |h| {
                        h.clear(origin, limited)
                            && h.clear(route.last(), limited)
                            && cable.clear_projection(self, h, limited - Vec3::Y, offset)
                    },
                )
            {
                self.reel.follow(old_length, dt);
                return false;
            }
            feet = limited - Vec3::Y;
            reel.settle(self.reel, cable.length(feet + offset), dt);
        }
        if !cable.clear_move(self, feet, offset) {
            self.reel.follow(old_length, dt);
            return false;
        }
        self.control.impact(inbound.distance(*v));
        *v = resolved;
        self.feet = feet;
        self.reel = reel;
        self.line = route;
        self.cable = cable;
        self.socket_offset = offset;
        true
    }
}

pub(super) fn camera(log: &Journal, f: &Flight) -> Option<(Transform, f32, bool)> {
    let s = f.boarding.eva.as_ref()?;
    let p = f.boarding.view(log.walker?);
    let ship = log.ship;
    let hull = scene::hull_rotation(ship, log.mode, f);
    let head = Quat::from_euler(EulerRot::YXZ, p.yaw - ship.yaw, p.pitch, 0.);
    let eye = s.feet + Vec3::Y * EYE;
    let pos = if !f.cockpit && s.cycle == 1. {
        s.camera_tip(eye, head)
    } else {
        eye
    };
    let optics = boom::optics(pos - eye, head);
    let third = optics.is_some();
    let (tilt, fov) = optics.unwrap_or((0., 73.));
    let roll = if third || s.cycle < 1. {
        0.
    } else {
        f.boarding.helmet.roll(head)
    };
    Some((
        Transform::from_translation(hull * pos)
            .with_rotation(hull * head * Quat::from_rotation_x(tilt) * Quat::from_rotation_z(roll)),
        fov,
        third,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn outside(x: f32) -> (Journal, Flight) {
        let mut log = Journal::new(2);
        let mut walker = log.ship;
        walker.pitch = 0.;
        log.walker = Some(walker);
        let feet = EXIT.with_x(x);
        let offset = harness::eye(feet, TETHER_ANCHOR);
        let mut f = Flight {
            cockpit: false,
            ..Default::default()
        };
        f.boarding.eva = Some(Eva {
            feet,
            door: THRESHOLD,
            cycle: 1.,
            control: Default::default(),
            recovery: Recovery::Free,
            line: Line::new(),
            cable: Line::direct(),
            reel: Reel::at(TETHER_ANCHOR.distance(feet + offset)),
            socket_offset: offset,
            request: Default::default(),
        });
        (log, f)
    }

    #[test]
    fn free_look_during_thrust_braking_and_winding_changes_only_the_view() {
        use KeyCode::*;
        for hz in [10, 60, 144, 500] {
            let dt = 1. / hz as f32;
            let (mut log, mut f) = outside(50.);
            let (mut other, mut orbit) = outside(50.);
            // Begin an ordinary turn. The body must finish that turn
            // identically whether or not the visor starts orbiting.
            let aim = Vec2::new(-100., 30.);
            for (journal, pilot) in [(&mut log, &mut f), (&mut other, &mut orbit)] {
                update(journal, pilot, &ButtonInput::default(), aim, dt);
                assert_eq!(pilot.boarding.eva_drift(Vec3::Z).unwrap().swing, Vec3::ZERO);
            }
            for i in 0..5 * hz {
                let mut keys = ButtonInput::default();
                if i < hz {
                    keys.press(KeyD);
                    keys.press(ShiftLeft);
                } else {
                    keys.press(KeyE);
                }
                let held = i < 4 * hz;
                let delta = Vec2::new(1100., -140.) * dt;
                orbit.boarding.pan(other.walker, held, delta, dt);
                update(&mut log, &mut f, &keys, Vec2::ZERO, dt);
                update(&mut other, &mut orbit, &keys, Vec2::ZERO, dt);
                let a = log.walker.unwrap();
                let b = other.walker.unwrap();
                assert_eq!((a.yaw, a.pitch), (b.yaw, b.pitch));
                assert_eq!(f.boarding.velocity, orbit.boarding.velocity);
                assert_eq!(f.boarding.eva_position(), orbit.boarding.eva_position());
                assert_eq!(f.boarding.eva_socket(), orbit.boarding.eva_socket());
                let reel = |f: &Flight| {
                    let r = f.boarding.eva_reel().unwrap();
                    (r.paid_out, r.tension, r.impulse, r.peak)
                };
                assert_eq!(reel(&f), reel(&orbit));
                if i == hz - 1 || i == 5 * hz - 1 {
                    let base = camera(&log, &f).unwrap().0;
                    let actual = camera(&other, &orbit).unwrap().0;
                    if held {
                        assert!(base.translation.distance(actual.translation) > 5.);
                    } else {
                        assert_eq!(base.translation, actual.translation);
                    }
                }
            }
            assert!(f.boarding.eva_winding());
        }
    }

    #[test]
    fn releasing_exactly_at_the_hold_threshold_keeps_the_recall() {
        let mut keys = ButtonInput::default();
        keys.press(KeyCode::KeyE);
        for hz in [25, 50, 100, 250, 500, 1000] {
            let (mut log, mut f) = outside(30.);
            let dt = 1. / hz as f32;
            for _ in 0..hz * 52 / 100 {
                assert!(!f.boarding.eva_returning());
                update(&mut log, &mut f, &keys, Vec2::ZERO, dt);
            }
            assert!(f.boarding.eva_returning(), "{hz} Hz");
            update(&mut log, &mut f, &ButtonInput::default(), Vec2::ZERO, dt);
            assert!(f.boarding.eva_winding());
        }
    }

    #[test]
    fn a_held_recall_spends_exactly_the_remaining_time_on_each_burn() {
        let mut keys = ButtonInput::default();
        keys.press(KeyCode::KeyE);
        for hz in [10, 37, 60, 100, 144, 240, 500] {
            let (mut log, mut f) = outside(72.);
            f.boarding.velocity = Vec3::X * 6.;
            for _ in 0..2 * hz {
                update(&mut log, &mut f, &keys, Vec2::ZERO, 1. / hz as f32);
            }
            // Coast during the hold, brake to zero, then accelerate
            // towards the lock with the remaining fraction of two seconds.
            let pull = 2. - HOLD - 6. / reel::DECEL;
            let expected = 72. + 6. * HOLD + 18. / reel::DECEL - 0.5 * reel::DECEL * pull * pull;
            let pos = f.boarding.eva_position().unwrap();
            assert!((pos.x - expected).abs() < 0.0005, "{hz} Hz: {pos}");
            assert!((f.boarding.velocity.x + reel::DECEL * pull).abs() < 0.0003);
        }
    }

    #[test]
    fn millimetre_coast_and_powered_turns_agree_across_frame_rates() {
        let mut reference = None;
        for hz in [10, 37, 60, 144, 240, 500] {
            let (mut log, mut f) = outside(75.);
            let dt = 1. / hz as f32;
            let mut keys = ButtonInput::default();
            f.boarding.velocity = Vec3::X * 0.001;
            for _ in 0..hz {
                update(&mut log, &mut f, &keys, Vec2::ZERO, dt);
            }
            assert!((f.boarding.eva_position().unwrap().x - 75.001).abs() < 0.00001);
            keys.press(KeyCode::KeyW);
            for i in 0..3 * hz {
                let aim = if i < hz {
                    Vec2::new(780., -215.) * dt
                } else {
                    Vec2::ZERO
                };
                update(&mut log, &mut f, &keys, aim, dt);
            }
            let pos = f.boarding.eva_position().unwrap();
            let (target, v) = *reference.get_or_insert((pos, f.boarding.velocity));
            assert!(pos.distance(target) < 0.001, "{hz} Hz: {pos}");
            assert!(f.boarding.velocity.distance(v) < 0.0005);
        }
    }

    #[test]
    fn headless_airlock_preserves_vertical_coast_and_full_winch_return() {
        use KeyCode::*;
        for hz in [10, 60, 144] {
            let dt = 1. / hz as f32;
            let mut log = Journal::new(2);
            let mut walker = log.ship;
            walker.yaw -= PI * 0.5;
            walker.pitch = 0.;
            log.walker = Some(walker);
            let mut f = Flight::default();
            f.boarding.eva = Some(Eva {
                feet: THRESHOLD,
                door: THRESHOLD,
                cycle: 0.,
                control: Default::default(),
                recovery: Recovery::Free,
                line: Line::new(),
                cable: Line::direct(),
                reel: Reel::default(),
                socket_offset: harness::eye(THRESHOLD, TETHER_ANCHOR),
                request: Default::default(),
            });
            let mut run = |f: &mut Flight, key, frames| {
                let mut keys = ButtonInput::default();
                if let Some(key) = key {
                    keys.press(key);
                }
                for _ in 0..frames {
                    if f.boarding.eva.is_none() {
                        break;
                    }
                    update(&mut log, f, &keys, Vec2::ZERO, dt);
                }
            };
            run(&mut f, None, 3 * hz);
            assert_eq!(f.boarding.eva_position(), Some(EXIT));
            run(&mut f, Some(Space), hz);
            let rise = f.boarding.eva_position().unwrap().y - EXIT.y;
            run(&mut f, None, hz);
            let height = f.boarding.eva_position().unwrap().y - EXIT.y;
            // Uniform 3 m/s² thrust for one second, then free drift.
            assert!(
                (rise - 1.5).abs() < 0.001 && (height - 4.5).abs() < 0.001,
                "{hz} Hz rise {rise} height {height}"
            );
            run(&mut f, Some(KeyX), hz * 12 / 10);
            assert!(f.boarding.velocity.length() < 0.01);
            run(&mut f, Some(KeyW), 16 * hz);
            let length = f.boarding.eva_distance().unwrap();
            assert!(
                (length - TETHER_LENGTH).abs() < 0.001,
                "{hz} Hz length {length}"
            );
            run(&mut f, Some(KeyE), 18 * hz);
            assert!(f.boarding.eva.is_none(), "{hz} Hz {:?}", f.notice);
        }
    }

    #[test]
    fn fallback_camera_cannot_skip_a_thin_corner_between_samples() {
        let eye = Vec3::new(14.96, 0., -40.54);
        let arm = Vec3::new(1.9, 0., 2.);
        assert!((1..=24).all(|i| !blocked(eye + arm * (i as f32 / 24.))));
        assert!((free_fraction(eye, eye + arm) - 0.02).abs() < 1e-5);
    }

    #[test]
    fn braking_distance_is_invariant_under_frame_subdivision() {
        let mut v = Vec3::X * 12.;
        let mut fine = v;
        let coarse = brake(&mut v, 0.25);
        let mut travel = Vec3::ZERO;
        for _ in 0..30 {
            travel += brake(&mut fine, 1. / 120.);
        }
        assert!(travel.distance(coarse) < 1e-5);
        assert!(fine.distance(v) < 1e-5);
        let stop = brake(&mut v, 1.5);
        let mut rest = Vec3::ZERO;
        for _ in 0..180 {
            rest += brake(&mut fine, 1. / 120.);
        }
        assert_eq!((fine, v), (Vec3::ZERO, Vec3::ZERO));
        assert!((coarse + stop).distance(travel + rest) < 0.0001);
        assert!((travel.x - 2.75).abs() < 1e-5);
        assert!((coarse.x + stop.x - 9.).abs() < 1e-5);
    }

    #[test]
    fn recovery_clears_the_keel_wings_and_roof_from_every_side() {
        for mut p in [
            Vec3::new(-35., -2., 20.),
            Vec3::new(-18., -2., -15.),
            Vec3::new(0., 0., 60.),
            Vec3::new(2., -18., 0.),
            Vec3::new(0., 20., 0.),
            Vec3::new(27., 1., 0.),
        ] {
            let mut route = Line::new().route(MOUTH, p + Vec3::Y, None).unwrap();
            let mut length = route.length(p + Vec3::Y);
            assert!(length >= (p + Vec3::Y).distance(TETHER_ANCHOR) - 0.001);
            for _ in 0..800 {
                if p == EXIT {
                    break;
                }
                let old = p;
                route.reel(&mut p, 0.25);
                assert!(clear(old + Vec3::Y, p + Vec3::Y), "{old} -> {p}");
                let next = route.length(p + Vec3::Y);
                assert!(next <= length + 0.001);
                length = next;
            }
            assert_eq!(p, EXIT);
        }
    }

    #[test]
    fn routed_length_and_rendered_segments_agree_even_behind_a_wing() {
        let mut boarding = Boarding::default();
        for x in [-40., -25.6, -15.1, 0., 15.1, 25.6, 40.] {
            for y in [-15., -8.3, 0., 13.1, 20.] {
                for z in [-41., -35., -11., -10., 15., 39., 41.] {
                    let end = Vec3::new(x, y, z);
                    if blocked(end) {
                        continue;
                    }
                    let line = Line::new().route(MOUTH, end, None).unwrap();
                    boarding.eva = Some(Eva {
                        feet: end - Vec3::Y,
                        door: EXIT,
                        cycle: 1.,
                        control: Default::default(),
                        recovery: Recovery::Free,
                        line,
                        cable: line,
                        reel: Reel::at(line.length(end)),
                        socket_offset: Vec3::Y,
                        request: default(),
                    });
                    let mut rendered = 0.;
                    let mut previous = TETHER_ANCHOR;
                    for i in 0..CABLE_SEGMENTS {
                        if let Some((from, to)) = boarding.eva_segment(i, end) {
                            assert_eq!(from, previous);
                            if i > 0 {
                                assert!(clear(from, to));
                            }
                            previous = to;
                            rendered += from.distance(to);
                        }
                    }
                    assert_eq!(previous, end);
                    assert!((rendered - boarding.eva_distance().unwrap()).abs() < 0.001);
                }
            }
        }
    }

    #[test]
    fn lock_requires_an_idle_private_ship_above_the_atmosphere() {
        let mut log = Journal::new(2);
        let mut f = Flight::default();
        log.ship.altitude = 99_999.;
        assert!(denied(&log, &f).is_some());
        log.ship.altitude = 100_000.;
        assert!(denied(&log, &f).is_none());
        f.cruise = 0.1;
        assert!(denied(&log, &f).is_some());
        f.cruise = 0.;
        f.crew.open = true;
        assert!(denied(&log, &f).is_some());
    }
}
