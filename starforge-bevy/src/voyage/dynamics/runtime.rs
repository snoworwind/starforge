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
    if matches!(c, Command::Rescue) {
        if log.sim.vehicle.jumps_left() > 0
            || log.walker.is_some()
            || f.boarding.busy()
            || f.course.is_some()
            || (f.online && !f.crew.manifest.is_empty() && !f.crew.ready)
        {
            f.notify("救援需奇异物质不足 5%、回到驾驶位且全员就绪");
            return;
        }
        // External tow, separate from the jump drive and from AFCS commands.
        // Retain the vessel, cargo, exotic matter and thermal state.
        f.reset();
        f.apron = None;
        f.guidance = false;
        f.target = 2;
        f.chart_preview = None;
        f.afcs_ui = Default::default();
        log.mode = nav::Mode::Flight;
        log.visits |= 1 << 2;
        let s = &mut log.sim;
        s.stop(Mode::Autopilot, "救援完成 · B 登站，左侧维护台按 E 补给");
        s.nodes.clear();
        s.home = None;
        s.gear = false;
        s.target = 2;
        s.departure = 2;
        s.stage = Stage::Docked;
        s.acceleration = DVec3::ZERO;
        s.actual = 1.;
        s.constrain_port(station(2, log.utc));
        (log.ship, f.bank, f.velocity) = project(s.state, log.utc, s.vehicle.attitude, log.ship);
        s.local = frame_at(log.ship, log.utc).inverse() * s.vehicle.attitude;
        f.notify(s.status.clone());
        return;
    }
    // Resolve before the launch, power and crew interlocks.
    let c = if matches!(c, Command::Resume) && log.sim.can_resume_route() {
        let (origin, route) = log.sim.route.as_ref().unwrap();
        if *origin != log.ship.body && !matches!(route, Command::Go { .. }) {
            f.notify("已切换引力中心 · 请重新选择本地任务");
            return;
        }
        route.clone()
    } else {
        c
    };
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
    if matches!(c, Command::AutoWarp) {
        if f.online {
            return;
        }
        f.auto_pace = !(f.auto_pace || log.sim.auto_warp);
        log.sim.auto_warp = f.auto_pace && log.sim.mode == Mode::Autopilot;
        log.sim.warp = 0;
        log.sim.stop_at = None;
        f.notify(if f.auto_pace {
            "自动加速已开 · 任务中按安全上限调速"
        } else {
            "自动加速已关 · 已恢复 1×"
        });
        return;
    }
    if matches!(c, Command::Warp(_) | Command::Until(_)) {
        f.auto_pace = false;
    }
    // Keep a manual request while the per-step safety envelope tightens.
    let mut capped = false;
    if let Command::Warp(i) = c {
        let cap = warp_limit(log, f);
        if i > cap {
            capped = true;
            f.notify(format!(
                "已请求 {}× · 当前限制 {}× · 安全后自动提速",
                RATES[i.min(9)],
                RATES[cap]
            ));
        }
    }
    if let Command::Engine(mode) = c {
        log.sim
            .start(log.ship, log.utc, Command::Engine(mode), ground);
        if log.sim.vehicle.mode == mode {
            f.notify(format!(
                "{}档  ·  曲率前向 {:.1} g  ·  {}",
                mode.label(),
                log.sim.vehicle.max_accel() / 9.80665,
                if mode == EngineMode::Boost {
                    "高场强，注意温度"
                } else {
                    "Shift + 1 / 2 / 3 换档"
                }
            ));
        } else {
            f.notify("垂直推力余量不足 · 保持当前档位");
        }
        return;
    }
    if matches!(
        c,
        Command::Mode(_) | Command::Cancel | Command::Power(false)
    ) {
        f.avionics.hold = None;
        f.avionics.level = false;
        f.avionics.braking = false;
        f.cruise = 0.;
        log.sim.leveling = false;
    }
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
        if f.auto_pace && !f.online && log.sim.stop_at.is_none() {
            log.sim.auto_warp = true;
        }
        f.avionics.hold = None;
        f.avionics.level = false;
        f.cruise = 0.;
        f.avionics.braking = false
    }
    if f.online {
        log.sim.auto_warp = false;
        log.sim.warp = 0;
        log.sim.stop_at = None
    }
    if !capped && !log.sim.status.is_empty() {
        f.notify(log.sim.status.clone())
    }
}
#[derive(Default, Copy, Clone)]
struct Input {
    axes: DVec3,
    turn: DVec3,
    boost: bool,
    cruise: bool,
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
        s.handoff(Mode::Assist, "制动");
        s.local = orientation(log.ship, f.bank)
    }
    if s.mode == Mode::Autopilot {
        f.hotas.command(s.vehicle.burn as f32, 0., 0.);
        // Stick, throttle, roll and copilot axes cannot silently cancel a route.
        f.interlock.brake(keys);
        f.cruise = 0.;
        return Input::default();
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
    let turn = turn.clamp_length_max(1.45 * f64::from(dt.max(0.001)));
    let rate = turn.as_vec3() / dt.max(0.001);
    f.hotas.command(
        -axes.z as f32,
        axes.x as f32 - rate.y - rate.z,
        rate.x + axes.y as f32,
    );
    if axes != DVec3::ZERO || turn != DVec3::ZERO {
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
        let bank = s.local.to_euler(EulerRot::YXZ).2;
        if turn != DVec3::ZERO || f.avionics.level || (s.aim == Aim::Surface && bank.abs() > 1e-5) {
            let (yaw, pitch, roll) = s.local.to_euler(EulerRot::YXZ);
            // The stick can outrun the wheels. Limit unserved input relative
            // to the measured heading, with continuous wrap across +/- pi.
            let lead = |target: f64, actual: f32, input: f64| {
                if input == 0. {
                    return target;
                }
                let actual = f64::from(actual);
                let diff = target - actual;
                let pending = diff.sin().atan2(diff.cos());
                actual + (pending + input).clamp(-0.55, 0.55)
            };
            s.local = DQuat::from_euler(
                EulerRot::YXZ,
                lead(yaw, log.ship.yaw, turn.y),
                if f.avionics.level {
                    0.
                } else {
                    lead(pitch, log.ship.pitch, turn.x).clamp(-1.57, 1.57)
                },
                if turn.z == 0. {
                    roll * (-3.5 * f64::from(dt)).exp()
                } else {
                    (roll + turn.z).clamp(-1.22, 1.22)
                },
            );
            s.aim = Aim::Surface;
        }
    }
    Input {
        axes,
        turn: turn / f64::from(dt.max(0.001)),
        boost: keys.any_pressed([ShiftLeft, ShiftRight]),
        cruise: !w && !back && f.cruise > 0.,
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
    // A long orbital step would integrate residual spin for half a step
    // before the wheels stop it. Resolve the slew within the existing tick budget.
    let spin_rate = s.vehicle.omega.length();
    if spin_rate > 0.01 && s.stage != Stage::Docked {
        dt = dt.min(0.12 / spin_rate);
    }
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
    let sink = -s.state.v.dot(s.state.r.normalize_or_zero());
    if sink > 1. && p.altitude >= 100000. {
        dt = dt.min(0.1 * p.altitude / sink);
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
                let lead = s.ignition_in(n, t);
                if lead > 40. { lead - 40. } else { 0.1 }
            }),
            Stage::Idle if s.mode != Mode::Assist => dt,
            Stage::Idle | Stage::Atmosphere => 0.25,
            Stage::Launch | Stage::Orbit if (s.altitude - p.altitude).abs() < 100. => 0.25,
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
// Split the acceleration budget so a large horizontal velocity error
// cannot drown out altitude capture or a low-altitude sink arrest.
fn assisted_correction(error: DVec3, up: DVec3, cap: f64, priority: bool) -> DVec3 {
    if !priority {
        return error.clamp_length_max(cap);
    }
    let vertical = error.dot(up).clamp(-cap, cap);
    let lateral = (cap * cap - vertical * vertical).max(0.).sqrt();
    up * vertical + error.reject_from_normalized(up).clamp_length_max(lateral)
}
// The pilot gets fine control near the apron. A manual stick still commands
// force, so releasing the stick never removes the ship's momentum.
fn pilot_fraction(height: f64) -> f64 {
    let x = (height / 2200.).clamp(0., 1.);
    x * x * (3. - 2. * x)
}

fn advance(log: &mut Journal, f: &mut Flight, mut input: Input, dt: f64) {
    // A terrain abort can cancel cruise midway through a multi-tick frame.
    if input.cruise {
        input.axes.z = -(f.cruise as f64);
    }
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
    sim.terrain_alert = None;
    let height = if p.altitude < 60000. && nav::landable(b) {
        (p.altitude - super::super::handling::floor(p, f.bank, f.apron)).max(0.)
    } else {
        p.altitude.max(0.)
    };
    let ramp = pilot_fraction(height);
    let mut request = if ground || eva || sim.paused {
        DVec3::ZERO
    } else if sim.mode == Mode::Autopilot {
        sim.guide(p, t, dt)
    } else if sim.mode == Mode::Assist {
        let w = spin(b, t);
        let available = sim.vehicle.rcs_accel();
        let quick = input.boost && input.axes != DVec3::ZERO;
        let speed = if quick {
            (90. + height * 0.65).min(30000.)
        } else {
            320.
        };
        let mut desired = sim.vehicle.attitude
            * DVec3::new(input.axes.x, 0., input.axes.z).clamp_length_max(1.)
            * speed.max(320.);
        if input.axes.y != 0. {
            let climb = if quick {
                if input.axes.y < 0. {
                    (height * available * 0.85).sqrt().min(speed)
                } else {
                    speed
                }
            } else {
                150.
            };
            desired += u * (input.axes.y * climb - desired.dot(u));
        }
        desired *= drive;
        // Reserve braking for high arrival rates even after Shift is released.
        let mut cap = if f.avionics.braking {
            (24. + (rel.length() - 25.).max(0.) * 0.9).min(available * 0.94)
        } else if quick {
            (40. + available * ramp * 0.94).min(available)
        } else {
            (12. * drive.max(0.4))
                .max((rel.length() - 340.).max(0.) * 0.8)
                .min(if input.axes == DVec3::ZERO {
                    available
                } else {
                    80.
                })
        };
        let mut priority = f.avionics.hold.is_some();
        if let Some(h) = f.avionics.hold {
            let error = h - p.altitude;
            let margin = (sim.vehicle.lift_accel() + old.gravity(t).dot(u))
                .max(0.)
                .min(cap);
            let rate = (error.abs() * 0.6)
                .min((1.2 * margin * error.abs()).sqrt())
                .min(70.);
            desired += u * (rate.copysign(error) - desired.dot(u))
        }
        let mut error = (desired - rel) * if f.avionics.braking { 5. } else { 1. };
        // The gate can be inclined. Cancel drift across the approach
        // axis before spending the remaining thrust on closing speed.
        if f.gate.is_some() && input.axes == DVec3::NEG_Z && !priority {
            let axis = sim.vehicle.attitude * DVec3::NEG_Z;
            cap = cap.max(32_f64.min(available));
            let cross = error.reject_from_normalized(axis).clamp_length_max(cap);
            let axial = (cap * cap - cross.length_squared()).max(0.).sqrt();
            error = cross + axis * error.dot(axis).clamp(-axial, axial);
        }
        if height < 5000. && nav::landable(b) {
            let room = (height - 7.).max(0.);
            let sink = -rel.dot(u);
            let max_sink = (room * 0.22).min((room * available * 0.78).sqrt());
            if f.cruise > 0. && desired.dot(u) < -max_sink {
                f.cruise = 0.;
                f.terrain_alert = true;
                sim.terrain_alert = Some("地形警报 · 巡航已取消".into());
                error = -rel;
            }
            if desired.dot(u) < -max_sink || sink > max_sink && sink > 1. {
                // Slow down before reaching the last few hundred metres.
                // Retain brake authority when the pilot releases Shift.
                let correction = (sink - max_sink) * 3.;
                error += u * (correction - error.dot(u)).max(0.);
                cap = cap.max(correction.min(available * 0.9));
                priority = true;
            }
        }
        w.cross(w.cross(old.r) + 2. * rel) - old.gravity(t)
            + assisted_correction(error, u, cap, priority)
    } else {
        let v = &sim.vehicle;
        let axes = DVec3::new(v.rcs_accel(), v.lift_accel(), v.max_accel());
        let precision = axes.min(DVec3::splat(if input.boost { 80. } else { 32. }));
        let power = if input.boost { 1. } else { 0.55 };
        v.attitude * (input.axes * precision.lerp(axes, ramp)) * drive * power
    };
    if assisted && !ground && !sim.atmospheric_pass() && sim.stage != Stage::Nodes {
        request -= sim.drag.clamp_length_max(5.);
        // Arrest an unsafe descent early, including above the atmosphere.
        // Only redirect thrust. Impact handling remains in the integrator.
        let sink = -rel.dot(u);
        if sink > 3. && sim.stage != Stage::Docked {
            let gravity = -old.gravity(t).dot(u);
            let mut pilot = sim.vehicle;
            pilot.program = Program::Pilot;
            let thrust = pilot.rcs_accel().min(pilot.max_accel() * 0.68);
            let brake = (thrust - gravity).max(0.1);
            let final_descent = sim.stage == Stage::Descent && height < 35. && sink < 8.;
            let distance = sink * (dt + 0.3) + sink * sink / (1.5 * brake);
            let buffer = if sim.stage == Stage::Orbit && sink > 500. {
                (sim.altitude * 0.85).min(150000.)
            } else {
                8.
            };
            if !final_descent && height < distance + buffer {
                sim.vehicle.program = Program::Pilot;
                // Do not turn a late approach into an upward bounce.
                request = u * sim.vehicle.lift_accel().min(gravity + sink / dt);
                sim.terrain_alert = Some(if sink * sink > 2. * brake * height {
                    "制动距离不足 · 全力拉升"
                } else {
                    "地形警报 · 紧急拉升"
                });
            }
        }
    }
    let turn = if ground || sim.stage == Stage::Docked {
        DVec3::ZERO
    } else if eva || sim.paused {
        -sim.vehicle.omega * (1. / dt).min(5.)
    } else if matches!(sim.mode, Mode::Manual | Mode::Guidance) && input.turn != DVec3::ZERO {
        // Rate command rather than unbounded angular acceleration.
        sim.aim = Aim::Free;
        (sim.vehicle.attitude * input.turn.clamp_length_max(0.8) - sim.vehicle.omega)
            * (1. / dt).min(5.)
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
    sim.vehicle.aerobraking = sim.atmospheric_pass() && !sim.paused;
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
fn auto_rate(s: &Sim, before: Position, utc: f64) -> usize {
    let altitude = if before.altitude < 50_000. {
        before.altitude - terrain::height(before.body, before.up)
    } else {
        before.altitude
    };
    match s.stage {
        Stage::Docked | Stage::Idle | Stage::Emergency => 0,
        Stage::Rendezvous if s.following.is_some() => 0,
        Stage::Rendezvous => match s.dock.map(|d| d.r.distance(s.state.r)) {
            Some(m) if m < 110. => 0,
            Some(m) if m < 1000. => 3,
            Some(m) if m < 20000. => 5,
            _ => 6,
        },
        Stage::Nodes => 9, // ignition boundaries are enforced per substep
        Stage::Transfer | Stage::Brake if s.time > utc => 9,
        Stage::Transfer | Stage::Brake if s.encounter() => 5,
        Stage::Transfer | Stage::Brake => {
            let rel = s.state.relative(s.target, utc);
            let distance = (rel.r.length() - BODIES[s.target].radius).max(0.);
            let seconds = distance / rel.v.length().max(1.);
            if seconds > 1800. {
                9
            } else if seconds > 180. {
                7
            } else if seconds > 30. {
                5
            } else {
                3
            }
        }
        Stage::Descent if altitude < 35. => 0,
        Stage::Descent => 2,
        _ if altitude < 150. => 2,
        _ if altitude < 5000. => 3,
        _ if altitude < 120000. => 4,
        _ => 6,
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
    if s.auto_warp && s.mode == Mode::Autopilot && !s.paused && s.stop_at.is_none() {
        s.warp = auto_rate(s, before, log.utc);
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
    let requested = s.warp;
    let effective = if requested == 0 {
        0
    } else {
        requested.min(warp_limit(log, f))
    };
    let mut budget = ticks * TICK * RATES[effective];
    for substep in 0..96 {
        if budget < 1e-8 {
            break;
        }
        // Discard the unused fast-forward budget at a tighter boundary.
        if effective > 0
            && substep > 0
            && (warp_limit(log, f) < effective
                || log.sim.auto_warp && auto_rate(&log.sim, log.ship, log.utc) < effective)
        {
            break;
        }
        let mut step = step_size(log).min(budget);
        if effective == 0 {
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

#[test]
fn altitude_capture_keeps_vertical_authority_without_exceeding_budget() {
    let error = DVec3::new(240., -8., 360.);
    let v = assisted_correction(error, DVec3::Y, 12., true);
    assert!((v.y + 8.).abs() < 1e-9 && (v.length() - 12.).abs() < 1e-9);
    assert_eq!(
        assisted_correction(error, DVec3::Y, 4., true),
        DVec3::NEG_Y * 4.
    );
    assert_eq!(
        assisted_correction(error, DVec3::Y, 12., false),
        error.clamp_length_max(12.)
    );
}
