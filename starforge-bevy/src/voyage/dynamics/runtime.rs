use super::super::{avionics, boarding, rooms};
use super::*;
const TICK: f64 = 1. / 60.;
pub(in crate::voyage) fn initialize(log: &mut Journal, f: &mut Flight) {
    let p = log.ship;
    let t = log.utc;
    let s = &mut log.sim;
    if s.ready {
        return;
    }
    if s.vehicle.variant != f.guard.variant {
        s.vehicle = Vehicle::new(f.guard.variant)
    }
    s.ready = true;
    s.state = orbital::surface(p, t);
    s.local = orientation(p, f.bank);
    s.vehicle.attitude = frame_at(p, t) * s.local;
    s.vehicle.omega = spin(p.body, t);
    s.state.v += frame_at(p, t) * f.velocity.as_dvec3();
    s.gear = log.mode != nav::Mode::Flight;
    s.target = p.body;
}
pub(in crate::voyage) fn command(log: &mut Journal, f: &mut Flight, c: Command) {
    if f.station.is_some()
        || f.crew.aboard()
        || f.boarding.eva_position().is_some()
        || matches!(f.course, Some(super::super::Course::Passage { .. }))
    {
        return;
    }
    initialize(log, f);
    if log.sim.stage == Stage::Docked
        && !matches!(
            c,
            Command::Undock
                | Command::Warp(_)
                | Command::Until(_)
                | Command::Boots(_)
                | Command::Artificial(_)
                | Command::Engine(_)
                | Command::Power(true)
        )
    {
        f.notify("请先解除对接");
        return;
    }
    let ground = log.ground();
    if ground
        && (f.crew.lock || !f.crew.manifest.is_empty() && !f.crew.ready || log.walker.is_some())
        && matches!(
            c,
            Command::Orbit { .. }
                | Command::Air { .. }
                | Command::Go { .. }
                | Command::Hover
                | Command::Return
                | Command::Transfer { .. }
                | Command::Itinerary(_)
                | Command::Loiter
                | Command::Dock
                | Command::Formation
        )
    {
        f.notify("起飞联锁 · 请先全员登船并入座");
        return;
    }
    if matches!(c, Command::Aim(Aim::Target | Aim::Away))
        && nav::system(f.target) == nav::system(log.ship.body)
    {
        log.sim.target = f.target
    }
    let leader = if matches!(c, Command::Formation) && !ground {
        f.leader
    } else {
        None
    };
    if log.sim.start(log.ship, log.utc, c, ground) {
        f.apron = Some(terrain::Landing::at(log.ship));
        f.auto_vertical = true;
        log.mode = nav::Mode::Flight
    }
    if let Some((id, leader)) = leader
        && log.sim.mode == Mode::Autopilot
    {
        log.sim.following = Some(id);
        log.sim.dock = Some(leader);
        log.sim.stage = Stage::Rendezvous;
        log.sim.status = "编队跟随 · 保持 500 m".into();
    }
    if log.sim.mode == Mode::Autopilot {
        f.avionics.hold = None;
        f.avionics.level = false;
        f.cruise = 0.;
        f.avionics.braking = false
    }
    if f.online {
        log.sim.warp = 0;
        log.sim.stop_at = None
    }
    if !log.sim.status.is_empty() {
        f.notify(log.sim.status.clone())
    }
}
#[derive(Default, Copy, Clone)]
struct Input {
    axes: DVec3,
    turn: DVec3,
    boost: bool,
}
fn controls(
    log: &mut Journal,
    f: &mut Flight,
    keys: &ButtonInput<KeyCode>,
    mouse: Vec2,
    dt: f32,
) -> Input {
    use KeyCode::*;
    let s = &mut log.sim;
    if s.stage == Stage::Docked {
        f.interlock.brake(keys);
        return Input::default();
    }
    if keys.pressed(KeyX)
        || keys.just_pressed(KeyX)
        || f.avionics.braking && s.mode == Mode::Autopilot
    {
        f.interlock.brake(keys);
        f.cruise = 0.;
        f.avionics.braking = true;
        f.avionics.hold = None;
        s.stop(Mode::Assist, "制动");
        s.local = orientation(log.ship, f.bank)
    }
    let [w, back, d, a, lift, down] = f.interlock.read(keys);
    if back {
        f.cruise = 0.
    }
    if lift || down {
        f.avionics.hold = None
    }
    let axis = |a: bool, b: bool| a as u8 as f64 - b as u8 as f64;
    let axes = DVec3::new(
        axis(d, a),
        axis(lift, down),
        if w || back {
            axis(back, w)
        } else {
            -(f.cruise as f64)
        },
    );
    let turn = DVec3::new(-mouse.y as f64, -mouse.x as f64, 0.)
        * 0.00185
        * (f.avionics.limit as f64).sqrt().max(0.4)
        + DVec3::Z * axis(keys.pressed(Comma), keys.pressed(Period)) * dt as f64;
    if axes != DVec3::ZERO || turn != DVec3::ZERO {
        if s.mode == Mode::Autopilot {
            s.stop(Mode::Manual, "手动接管")
        }
        if axes != DVec3::ZERO {
            f.avionics.braking = false
        }
        s.warp = 0;
        s.stop_at = None;
    }
    if s.mode == Mode::Assist {
        if mouse.y != 0. {
            f.avionics.level = false
        }
        if s.leveling && !f.avionics.level {
            s.local = orientation(log.ship, f.bank);
        }
        s.leveling = f.avionics.level;
        if turn != DVec3::ZERO || f.avionics.level {
            let (yaw, pitch, roll) = s.local.to_euler(EulerRot::YXZ);
            s.local = DQuat::from_euler(
                EulerRot::YXZ,
                yaw + turn.y,
                if f.avionics.level {
                    0.
                } else {
                    (pitch + turn.x).clamp(-1.57, 1.57)
                },
                roll + turn.z,
            );
            s.aim = Aim::Surface;
        }
    }
    Input {
        axes,
        turn: turn / f64::from(dt.max(0.001)),
        boost: keys.any_pressed([ShiftLeft, ShiftRight]),
    }
}
fn project(state: State, t: f64, q: DQuat, old: Position) -> (Position, f32, Vec3) {
    let mut p = old;
    p.body = state.body;
    let pos = nav::body_to_inertial(p.body, t).inverse() * state.r;
    p.altitude = pos.length() - p.radius();
    p.up = pos.normalize();
    p.east = if old.body != p.body {
        nav::east(p.up)
    } else {
        (DQuat::from_rotation_arc(old.up, p.up) * old.east)
            .reject_from_normalized(p.up)
            .normalize()
    };
    let inv = frame_at(p, t).inverse();
    let (yaw, pitch, roll) = (inv * q).to_euler(EulerRot::YXZ);
    p.pitch = pitch as f32;
    p.yaw = yaw as f32;
    (p, roll as f32, (inv * state.surface_velocity(t)).as_vec3())
}
// An unfocused window or the loading screen can pause the integrator
// before the first tick. Seed local instruments from the inertial journal.
pub(in crate::voyage) fn restore_readings(log: &Journal, f: &mut Flight) {
    let sim = &log.sim;
    if sim.ready && !log.ground() && sim.state.body == log.ship.body {
        let (_, bank, velocity) = project(sim.state, log.utc, sim.vehicle.attitude, log.ship);
        f.bank = bank;
        f.velocity = velocity;
        f.thrust = sim.vehicle.main as f32;
    }
}

fn step_size(log: &Journal) -> f64 {
    let p = log.ship;
    let t = log.utc;
    let s = &log.sim;
    if log.ground() {
        return 86400.;
    }
    let mut dt = s.state.max_step(t);
    if nav::landable(p.body) && p.altitude < 60000. {
        let clearance = p.altitude - terrain::height(p.body, p.up);
        if clearance < 800. {
            let speed = s.state.surface_velocity(t).length().max(1.);
            dt = dt.min((clearance.max(40.) * 0.25) / speed);
        }
    }
    if p.altitude < 2000. || vehicle::gas(p.body, p.altitude).density > 1e-6 {
        dt = dt.min(0.25)
    }
    if p.altitude < 100000. && s.state.v.dot(s.state.r.normalize()) < 0. {
        dt = dt.min((p.altitude.abs().max(100.) * 0.12 / s.state.v.length().max(1.)).max(0.002))
    }
    if !s.paused {
        dt = dt.min(match s.stage {
            Stage::Transfer | Stage::Brake if s.encounter() => {
                (p.altitude.max(10000.) / s.state.v.length().max(1.) * 0.10).clamp(0.1, 120.)
            }
            Stage::Transfer | Stage::Brake if t < s.time => s.time - t,
            Stage::Transfer | Stage::Brake if s.duration > 0. && s.target != p.body => {
                if s.remaining.is_none_or(|dv| dv.length() > 0.001) || s.correction_at <= t {
                    2.
                } else {
                    s.correction_at - t
                }
            }
            Stage::Transfer | Stage::Brake if t >= s.time => {
                (s.state.relative(s.target, t).r.length() / 2e7).clamp(1., 300.)
            }
            Stage::Nodes => s.nodes.first().map_or(1., |n| {
                (n.time - t - n.dv.length() / s.vehicle.rcs_accel().max(0.1)).max(0.1)
            }),
            Stage::Idle if s.mode != Mode::Assist => dt,
            Stage::Idle | Stage::Atmosphere => 0.25,
            Stage::Docked => 60.,
            Stage::Rendezvous => match s.dock.map(|d| d.r.distance(s.state.r)) {
                Some(range) if range < 850. => 0.1,
                Some(range) if range > 20000. && s.following.is_none() => 1.,
                _ => 0.5,
            },
            _ => 2.,
        })
    }
    dt
}
fn advance(log: &mut Journal, f: &mut Flight, input: Input, dt: f64) {
    let p = log.ship;
    let t = log.utc;
    let b = p.body;
    let ground = log.ground();
    let drive = f64::from(rooms::thrust(log, f) * f.avionics.limit);
    let sim = &mut log.sim;
    let old = sim.state;
    let u = old.r.normalize();
    let rel = old.surface_velocity(t);
    let east = nav::body_to_inertial(b, t) * nav::east(p.up);
    let eva = f.boarding.eva_position().is_some();
    let assisted = !sim.paused && !eva && matches!(sim.mode, Mode::Autopilot | Mode::Assist);
    if sim.stage != Stage::Docked
        && sim.mode == Mode::Autopilot
        && !sim.paused
        && sim.vehicle.fuel <= 0.
    {
        sim.stop(Mode::Manual, "工质耗尽 · 转入惯性飞行");
        f.notify(sim.status.clone());
    }
    let mut request = if ground || eva || sim.paused {
        DVec3::ZERO
    } else if sim.mode == Mode::Autopilot {
        sim.guide(p, t, dt)
    } else if sim.mode == Mode::Assist {
        let w = spin(b, t);
        let mut desired = sim.vehicle.attitude
            * DVec3::new(input.axes.x, 0., input.axes.z)
            * if input.boost { 3600. } else { 320. }
            + u * input.axes.y * 150.;
        if input.axes.y != 0. {
            desired += u * (input.axes.y * 150. - desired.dot(u));
        }
        desired *= drive;
        if let Some(h) = f.avionics.hold {
            desired += u * (((h - p.altitude) * 0.6).clamp(-70., 70.) - desired.dot(u))
        }
        if p.altitude < 5000. && nav::landable(b) {
            let room = (p.altitude - super::super::handling::floor(p, f.bank, f.apron)).max(0.);
            desired += u * (-(room * 4.).sqrt() - desired.dot(u)).max(0.)
        }
        w.cross(w.cross(old.r) + 2. * rel) - old.gravity(t)
            + ((desired - rel) * if f.avionics.braking { 5. } else { 1. }).clamp_length_max(
                if input.boost || f.avionics.braking {
                    40.
                } else {
                    12. * drive.max(0.4)
                },
            )
    } else {
        let v = &sim.vehicle;
        v.attitude
            * (input.axes * DVec3::new(v.rcs_accel(), v.lift_accel(), v.max_accel()))
            * drive
            * if input.boost { 1. } else { 0.55 }
    };
    if assisted
        && !sim.atmospheric_pass()
        && nav::landable(b)
        && p.altitude < 40000.
        && !matches!(sim.stage, Stage::Descent | Stage::Nodes)
    {
        let height = p.altitude - terrain::height(b, p.up) - ships::GROUND_CLEARANCE as f64;
        let sink = -rel.dot(u);
        let braking = (sim.vehicle.lift_accel() + old.gravity(t).dot(u)).max(0.1);
        if sink > 3. && height < sink * sink / (1.5 * braking) + 8. {
            request = u * sim.vehicle.lift_accel();
            sim.status = "地形警报 · 紧急拉升".into();
        }
    }
    if assisted && !sim.atmospheric_pass() && sim.stage != Stage::Nodes {
        request -= sim.drag.clamp_length_max(5.)
    }
    let turn = if ground || eva || sim.paused || sim.stage == Stage::Docked {
        DVec3::ZERO
    } else if matches!(sim.mode, Mode::Manual | Mode::Guidance) && input.turn != DVec3::ZERO {
        sim.vehicle.attitude * input.turn * 2.
    } else {
        sim.attitude(p, t, dt, request)
    };
    let distance = (nav::solar_position(b, t) + old.r)
        .length()
        .max(nav::star_radius(b));
    let flux = nav::irradiance(b, t) * (nav::solar_position(b, t).length() / distance).powi(2);
    let mass = sim.vehicle.mass();
    if sim.stage == Stage::Docked {
        request = DVec3::ZERO;
    }
    let accel = sim
        .vehicle
        .advance(dt, b, p.altitude, u, east, rel, flux, request, turn);
    let thrust =
        request.normalize_or_zero() * sim.vehicle.thrust / (0.5 * (mass + sim.vehicle.mass()));
    sim.drag = accel - thrust;
    sim.acceleration = accel;
    if (sim.stage == Stage::Nodes || sim.duration > 0.)
        && !sim.paused
        && let Some(left) = &mut sim.remaining
    {
        *left -= thrust * dt
    }
    // The UTC epoch is ~1.8e9 seconds. Carry the rounding error instead
    // of losing a fraction of a microsecond on every 60 Hz update.
    let increment = dt - sim.rounding;
    let end = t + increment;
    sim.rounding = (end - t) - increment;
    log.utc = end;
    if let Some(d) = &mut sim.dock {
        if sim.following.is_some() {
            d.step(t, dt, DVec3::ZERO)
        } else {
            *d = station(d.body, end);
        }
    }
    if ground {
        sim.state = orbital::surface(p, end);
        sim.vehicle.attitude = frame_at(p, end) * orientation(p, 0.);
        sim.vehicle.omega = spin(b, end);
        f.velocity = Vec3::ZERO;
        return;
    }
    // At relativistic speed the ship's proper acceleration no longer
    // equals coordinate acceleration. This is a flat-space correction,
    // while the gravitating field remains Newtonian.
    let velocity = old.v + center(b, t).1;
    const C: f64 = 299_792_458.;
    let gamma_inv = (1. - velocity.length_squared() / (C * C)).max(0.).sqrt();
    let coordinate_accel = if velocity.length() > 0.01 * C {
        let along = accel.project_onto(velocity);
        (accel - along) * gamma_inv.powi(2) + along * gamma_inv.powi(3)
    } else {
        accel
    };
    if sim.stage == Stage::Docked {
        sim.constrain_port(station(b, end));
    } else {
        sim.state.step(t, dt, coordinate_accel);
    }
    let star_v = center(sim.state.body, end).1;
    let abs = star_v + sim.state.v;
    if abs.length() > 299792457. {
        sim.state.v = abs.normalize() * 299792457. - star_v;
        sim.stop(Mode::Manual, "相对论边界");
        sim.vehicle.powered = false
    }
    let (mut new, mut bank, mut velocity) = project(sim.state, end, sim.vehicle.attitude, p);
    // Suppress sub-microradian projection jitter in cockpit picking.
    // The six-DoF state above is left untouched.
    if p.body == new.body {
        if (new.yaw - p.yaw).abs() < 5e-7 {
            new.yaw = p.yaw
        }
        if (new.pitch - p.pitch).abs() < 5e-7 {
            new.pitch = p.pitch
        }
    }
    let mut contact = false;
    if new.body == b && new.altitude < 60000. && nav::landable(b) {
        let height = terrain::height(b, new.up) + ships::GROUND_CLEARANCE as f64;
        let gap = new.altitude - height;
        sim.gear = gap < 180.;
        let delta = p.offset(new.world());
        let terminal = sim.stage == Stage::Descent && gap < 0.08 && velocity.length() < 2.;
        if terminal || gap < 0. && velocity.y < 0. && delta.length() > 500. {
            contact = true
        } else if gap < 120. + delta.length() && delta.length() < 500. {
            contact = f.guard.limit(p, f.bank, delta, &mut new, &mut bank, gap);
            if contact && delta.y > 0. && new.altitude > p.altitude {
                contact = false
            }
        }
    } else if !nav::landable(new.body) && new.altitude < new.radius() * 0.08 {
        new.altitude = new.radius() * 0.08;
        contact = true
    } else if p.altitude > 60000.
        && new.altitude < 0.
        && let Some((body, k)) = orbital::impact(old, sim.state, t, dt)
    {
        let before = old.relative(body, t);
        let after = sim.state.relative(body, end);
        new.body = body;
        new.up = nav::body_to_inertial(body, end).inverse() * before.r.lerp(after.r, k).normalize();
        new.east = nav::east(new.up);
        contact = true
    } else {
        sim.gear = false
    }
    if contact {
        let soft = velocity.length() < 4.
            && nav::landable(new.body)
            && !terrain::is_water(new)
            && terrain::landing_hazard(new).is_none();
        if soft {
            new.pitch = 0.;
            bank = 0.;
            new.altitude = terrain::height(new.body, new.up) + ships::GROUND_CLEARANCE as f64;
            log.mode = if log.walker.is_some() {
                nav::Mode::Walk
            } else {
                nav::Mode::Landed
            };
            sim.stop(Mode::Assist, "已着陆 · 起落架锁定");
            f.feel.touchdown(new.body);
        } else {
            let min = if nav::landable(new.body) {
                terrain::height(new.body, new.up) + ships::GROUND_CLEARANCE as f64
            } else {
                new.radius() * 0.08
            };
            new.altitude = new.altitude.max(min);
            sim.stop(Mode::Assist, "触地保护 · 请垂直爬升");
            f.terrain_alert = true;
        }
        f.notify(sim.status.clone());
        sim.state = orbital::surface(new, end);
        velocity = Vec3::ZERO;
        sim.local = orientation(new, bank);
        sim.vehicle.attitude = frame_at(new, end) * sim.local;
        sim.vehicle.omega = spin(new.body, end);
        f.cruise = 0.;
    }
    f.velocity = velocity;
    f.bank = bank;
    f.thrust = sim.vehicle.main as f32;
    f.feel.accel = f.feel.accel.lerp(
        (sim.vehicle.attitude.inverse() * accel)
            .as_vec3()
            .clamp_length_max(45.),
        (dt * 6.).min(1.) as f32,
    );
    log.kilometres += rel.length() * dt / 1000.;
    log.ship = new;
    if b != new.body {
        log.visits |= 1 << new.body;
        log.track.arrival(b, new.body);
        missions::arrive(log);
        f.apron = None;
        f.gate = None;
        f.survey = None;
        f.guard = Default::default();
        f.guard.variant = log.sim.vehicle.variant;
    }
}
pub(in crate::voyage) fn frame(
    log: &mut Journal,
    f: &mut Flight,
    keys: &ButtonInput<KeyCode>,
    mouse: Vec2,
    dt: f32,
) {
    if f.crew.aboard() {
        return;
    }
    initialize(log, f);
    let before = log.ship;
    log.sim.vehicle.set_cargo(missions::cargo_kg(log));
    if let Some(id) = log.sim.following {
        if let Some((_, leader)) = f.leader.filter(|(peer, _)| *peer == id) {
            log.sim.dock = Some(leader)
        } else {
            let mode = if log.ship.altitude < 100000. {
                Mode::Assist
            } else {
                Mode::Guidance
            };
            log.sim.stop(mode, "领航信号中断");
            f.notify(log.sim.status.clone());
        }
    }
    let input = controls(log, f, keys, mouse, dt);
    let s = &mut log.sim;
    // Explicit rate selections always take priority over automatic pacing.
    if s.auto_warp && !s.paused && s.stop_at.is_none() {
        let altitude = if before.altitude < 50_000. {
            before.altitude - terrain::height(before.body, before.up)
        } else {
            before.altitude
        };
        s.warp = match s.stage {
            Stage::Rendezvous if s.following.is_some() => 0,
            Stage::Rendezvous => match s.dock.map(|d| d.r.distance(s.state.r)) {
                Some(m) if m < 110. => 0,
                Some(m) if m < 1000. => 3,
                Some(m) if m < 20000. => 5,
                _ => 6,
            },
            Stage::Nodes if s.eta < 40. => 0,
            Stage::Nodes => 6,
            Stage::Transfer | Stage::Brake if s.time > log.utc + 600. => 9,
            Stage::Transfer | Stage::Brake if s.eta > 100000. => 8,
            Stage::Transfer | Stage::Brake if s.eta > 3000. => 7,
            Stage::Descent if altitude < 35. => 0,
            Stage::Descent => 2,
            _ if altitude < 150. => 2,
            _ if altitude < 5000. => 3,
            _ if altitude < 120000. => 4,
            _ => 6,
        }
    }
    if f.online || f.boarding.eva_position().is_some() {
        let safe = f.online
            && f.room_fast
            && f.fast_vote
            && (log.mode == nav::Mode::Landed || s.stage == Stage::Docked)
            && log.walker.is_none()
            && f.station.is_none();
        s.warp = if safe { 2 } else { 0 };
        s.stop_at = None
    }
    if let Some(target) = f.clock_sync.take() {
        let diff = target - log.utc;
        if diff.abs() > 2. {
            let q = s.state.retime(log.utc, target);
            s.vehicle.attitude = q * s.vehicle.attitude;
            s.vehicle.omega = q * s.vehicle.omega;
            s.hold = q * s.hold;
            if s.stage == Stage::Docked {
                s.constrain_port(station(s.state.body, target));
            } else if let Some(d) = s.dock.as_mut() {
                if s.following.is_some() {
                    d.retime(log.utc, target);
                } else {
                    *d = station(d.body, target);
                }
            }
            // Absolute burning windows from a different timeline are invalid.
            if s.mode == Mode::Autopilot
                && matches!(s.stage, Stage::Nodes | Stage::Transfer | Stage::Brake)
            {
                s.stop(Mode::Manual, "房主时钟已同步 · 请重新规划航程");
            }
            s.nodes.clear();
            log.utc = target
        } else {
            s.tick += (diff * 0.1).clamp(-0.01, 0.01)
        }
    }
    let start = log.utc;
    s.tick += dt as f64;
    let ticks = ((s.tick + 1e-8) / TICK).floor().max(0.);
    s.tick -= ticks * TICK;
    let mut budget = ticks * TICK * RATES[s.warp];
    for _ in 0..96 {
        if budget < 1e-8 {
            break;
        }
        let mut step = step_size(log).min(budget);
        if log.sim.warp == 0 {
            step = step.min(TICK)
        }
        if let Some(stop) = log.sim.stop_at {
            step = step.min((stop - log.utc).max(0.))
        }
        let rate = log.sim.warp;
        if step > 1e-8 {
            advance(log, f, input, step)
        }
        budget -= step;
        if log.sim.stop_at.is_some_and(|stop| log.utc >= stop - 1e-6) {
            log.sim.stop_at = None;
            log.sim.warp = 0;
            break;
        }
        if rate != log.sim.warp || step <= 1e-8 {
            break;
        }
    }
    // The caller already credited wall time. Add only whole-tick acceleration,
    // including 2× at high frame rates where that extra is under 20 ms.
    let extra = log.utc - start - ticks * TICK;
    if extra > 1e-6 && (!f.online || f.room_fast) {
        log.elapsed += extra;
        rooms::tick(log, f, extra as f32)
    }
    // Compare against the consumed fixed ticks, not a partial render frame.
    // At 120 Hz every other update has zero ticks even in normal time.
    if ticks > 0. {
        log.sim.actual = ((log.utc - start) / (ticks * TICK)).max(0.)
    }
    f.auto_vertical = matches!(
        log.sim.stage,
        Stage::Descent | Stage::Atmosphere | Stage::Launch
    ) && log.ship.altitude < 40000.;
    f.clear_distant_apron(log.ship);
    f.auto_rates = avionics::rates(before, log.ship, dt);
    if log.ground() && before.altitude != log.ship.altitude {
        // A guarded approach press must never become a takeoff press.
        f.helm.cancel_press();
        f.interlock.brake(keys);
        f.liftoff = 0.;
    }
    if log.ground() {
        f.thrust = 0.;
        f.cruise = 0.;
        f.avionics.braking = false;
    }
    if f.avionics.braking && f.velocity.length() < 0.01 {
        f.avionics.braking = false
    }
    if !log.ground() || before.altitude != log.ship.altitude {
        boarding::carry(log, f, before)
    }
}
