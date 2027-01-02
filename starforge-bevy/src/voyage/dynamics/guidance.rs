//! Feedback laws in a translating nonrotating frame. Output is acceleration,
//! never a prescribed trajectory. Leave reserve for gravity and disturbances.
use super::*;
const Z: DVec3 = DVec3::ZERO;
fn braking(error: f64, a: f64) -> f64 {
    error.signum() * (2. * a * error.abs()).sqrt().min(error.abs() * 0.65)
}
fn face(dir: DVec3, up: DVec3) -> DQuat {
    let z = -dir.try_normalize().unwrap_or(DVec3::Z);
    let x = up
        .cross(z)
        .try_normalize()
        .unwrap_or_else(|| z.any_orthonormal_vector());
    DQuat::from_mat3(&DMat3::from_cols(x, z.cross(x), z))
}
// Guidance limits only. Propulsion, power, heat and aerodynamic drag
// are integrated by Vehicle::advance exactly as they are for the pilot.
struct Envelope {
    fraction: f64,
    vertical: f64,
    horizontal: f64,
    ceiling: f64,
    q: f64,
}
// Reserve terrain clearance along the current ground track as well as
// the commanded turn. Allow less climb credit at the nearer samples.
fn terrain_profile(
    height: f64,
    climb: f64,
    accel: f64,
    speed: f64,
    samples: [(f64, f64); 4],
) -> (f64, f64) {
    let mut target = f64::NEG_INFINITY;
    let mut allowed = speed;
    for (seconds, required) in samples {
        let lead = (seconds - 1.25).max(0.);
        let rise = required - height;
        let credit = climb.min(0.) * seconds + 0.5 * accel * lead * lead;
        target = target.max(required - credit);
        if rise > credit.max(0.) && rise > 0. {
            let time = (climb.hypot((2. * accel * rise).sqrt()) - climb) / accel + 1.25;
            allowed = allowed.min(speed * (seconds / time).min(1.));
        }
    }
    (target, allowed)
}

impl Sim {
    pub(in crate::voyage) fn node_accel(&self) -> f64 {
        self.vehicle.rcs_accel() * 0.87 * f64::from(self.node_power) / 100.
    }
    pub(in crate::voyage) fn ignition_in(&self, node: &Node, t: f64) -> f64 {
        node.time - t - node.dv.length() / (2. * self.node_accel().max(0.01))
    }
    pub(in crate::voyage) fn aligning_node(&self, t: f64) -> bool {
        self.stage == Stage::Nodes
            && self.remaining.is_none()
            && self
                .nodes
                .first()
                .is_some_and(|n| self.ignition_in(n, t) <= 20. && n.dv.length() > 0.005)
    }

    pub(in crate::voyage) fn ascent_phase(&self) -> &'static str {
        let r = self.state.r;
        let dh = self.altitude - (r.length() - BODIES[self.state.body].radius);
        let vr = self.state.v.dot(r.normalize());
        let budget = self.envelope();
        if self.vehicle.heat > 0.76 {
            "控温"
        } else if self.vehicle.pressure >= budget.q * 0.90 {
            "控动压"
        } else if dh.abs() < 1000. {
            "修轨"
        } else if dh < 0. {
            "降轨"
        } else if vr > 0.
            && vr * vr >= 1.2 * dh * (self.vehicle.rcs_accel() * 0.51).min(budget.vertical)
        {
            "收速"
        } else {
            "爬升"
        }
    }

    fn envelope(&self) -> Envelope {
        let (fraction, vertical, horizontal, ceiling, q) = match self.vehicle.mode {
            EngineMode::Economy => (0.63, 20., 32., 2400., 28000.),
            EngineMode::Standard => (0.79, 180., 240., 7500., 145000.),
            EngineMode::Boost => (0.88, 750., 950., 15000., 500000.),
        };
        // Ease off before the independent reactor trip. Never suppress
        // the physical thermal or structural response.
        let margin = (1. - (self.vehicle.heat - 0.76).max(0.) * 3.).clamp(0.28, 1.);
        Envelope {
            fraction: fraction * margin,
            vertical,
            horizontal,
            ceiling,
            q: q * margin,
        }
    }

    pub(super) fn attitude(&self, p: Position, t: f64, dt: f64, request: DVec3) -> DVec3 {
        use Aim::*;
        let s = self.state;
        let u = s.r.normalize();
        let q = self.vehicle.attitude;
        let target = || {
            self.dock.map_or_else(
                || {
                    if nav::system(self.target) == nav::system(p.body) {
                        -s.relative(self.target, t).r
                    } else {
                        Z
                    }
                },
                |d| d.relative(s.body, t).r - s.r,
            )
        };
        let normal = u.cross(s.v);
        let auto = self.mode == Mode::Autopilot && !self.paused;
        let local = frame_at(p, t);
        // Use the velocity of the relevant frame. Near vertical flight,
        // preserve the existing heading instead of flipping the roll reference.
        let along = |velocity: DVec3| {
            let v = velocity.normalize_or_zero();
            if velocity.length() < 0.5 {
                q
            } else if u.cross(v).length() < 0.05 {
                face(v, q * DVec3::Y)
            } else {
                face(v, u)
            }
        };
        let desired = if auto && self.aligning_node(t) {
            along(self.nodes[0].inertial(s))
        } else if auto && matches!(self.stage, Stage::Docked | Stage::Rendezvous) {
            if let Some(d) = self.dock.filter(|_| self.following.is_none()) {
                station::ship_frame(d)
            } else {
                along(s.v)
            }
        } else if auto
            && (self.atmospheric_pass()
                || matches!(
                    self.stage,
                    Stage::Atmosphere | Stage::Approach | Stage::Descent
                ))
        {
            let motion = s.surface_velocity(t);
            if motion.length() < 2.
                || motion.reject_from_normalized(u).length() < motion.length() * 0.1
            {
                local * self.local
            } else {
                along(motion)
            }
        } else if auto
            && request.length()
                > match self.stage {
                    Stage::Nodes => 0.01,
                    Stage::Transfer => self.vehicle.rcs_accel(),
                    Stage::Brake => 1.,
                    _ => f64::INFINITY,
                }
        {
            face(request, u)
        } else if auto
            && matches!(
                self.stage,
                Stage::Transfer | Stage::Brake | Stage::Orbit | Stage::Nodes | Stage::Launch
            )
        {
            along(s.v)
        } else {
            match self.aim {
                Free => return -self.vehicle.omega * (1. / dt).min(5.),
                Hold => self.hold,
                Kill => q,
                Surface => local * self.local,
                Custom(h, e, r) => {
                    face(nav::body_to_inertial(p.body, t) * nav::east(p.up), u)
                        * DQuat::from_euler(EulerRot::YXZ, std::f64::consts::FRAC_PI_2 - h, e, r)
                }
                a => face(
                    match a {
                        Prograde => s.v,
                        Retrograde => -s.v,
                        Normal => normal,
                        AntiNormal => -normal,
                        Radial => u,
                        AntiRadial => -u,
                        Target => target(),
                        Away => -target(),
                        Node => self
                            .remaining
                            .or_else(|| self.nodes.first().map(|n| n.inertial(s)))
                            .unwrap_or(s.v),
                        _ => Z,
                    },
                    u,
                ),
            }
        };
        // q and -q encode the same orientation. Choose the short arc even
        // when the local Euler heading wraps or the reference frame flips sign.
        let delta = desired * q.inverse();
        let error = (if delta.w < 0. { -delta } else { delta }).to_scaled_axis();
        let k = (0.78 / dt).min(2.);
        let feed = if auto && self.stage == Stage::Rendezvous && self.following.is_none() {
            self.dock.map_or(Z, station::rotation_rate)
        } else if self.aim == Surface && dt < 1. {
            spin(p.body, t) + u.cross(s.surface_velocity(t)) / s.r.length()
        } else {
            Z
        };
        let rate = (error * (k / 1.55)).clamp_length_max(0.68);
        (rate + feed - self.vehicle.omega) * (1.55 * k).min(1. / dt)
    }
    pub(super) fn guide(&mut self, p: Position, t: f64, dt: f64) -> DVec3 {
        let s = self.state;
        let b = s.body;
        // A missed capture or departure from the local sphere during a
        // pause must not circularize around the wrong primary.
        if matches!(self.stage, Stage::Orbit | Stage::Approach | Stage::Descent)
            && self.target != b
            && matches!(self.route, Some((_, Command::Go { .. })))
        {
            self.stage = Stage::Transfer;
            self.status = "已飞越目标 · 重新拦截".into();
        }
        let r = s.r.length();
        let u = s.r / r;
        let vr = s.v.dot(u);
        let side = s.v - u * vr;
        let g = s.gravity(t);
        let w = spin(b, t);
        let rel = s.surface_velocity(t);
        let lateral = rel - u * vr;
        let surface = w.cross(w.cross(s.r) + 2. * rel) - u * lateral.length_squared() / r - g;
        let limit = self.vehicle.rcs_accel() * 0.87;
        let servo = dt.max(1.25);
        let agl = || p.altitude - terrain::height(b, p.up) - ships::GROUND_CLEARANCE as f64;
        let density = vehicle::gas(b, p.altitude).density;
        let safe = (68000. / density.max(1e-10)).sqrt();
        let radial = |h: f64, a: f64| braking(h - p.altitude, a).clamp(-safe, safe);
        let budget = self.envelope();
        let approach = (limit * budget.fraction)
            .min((budget.horizontal * 0.68).min(65.))
            .max(1.);
        let level = |speed: f64, ac: f64, goal: DVec3| {
            let vertical = ((speed - vr) / servo).clamp(-ac, ac);
            surface + u * vertical + ((goal - lateral) / servo).clamp_length_max(approach)
        };
        match self.stage {
            Stage::Launch | Stage::Orbit => {
                let h = self.altitude;
                let speed = (mu(b) * (1. + self.ecc) / (p.radius() + h)).sqrt();
                let dir = self.plane.cross(u).try_normalize().unwrap_or(s.axes()[0]);
                // Dampen cross-track error accumulated during vertical climb.
                let normal = self.plane.reject_from_normalized(u).normalize_or_zero();
                // Steer back toward the plane without adding orbital energy.
                // The correction direction still rotates as we converge, so
                // resolve cutoff speed separately from steering error.
                let correction = (self.plane.dot(s.r) * 0.008).clamp(-500., 500.);
                let desired = (dir * speed - normal * correction).normalize_or_zero() * speed;
                let settle = self.target == b && self.site.is_none() && self.dock.is_none();
                let settled =
                    !settle || (vr.abs() < 0.045 && (side.length() - speed).abs() < 0.045);
                if (h - p.altitude).abs() < 6.
                    && vr.abs() < 0.3
                    && side.distance(desired) < 0.4
                    && settled
                {
                    if self.stage == Stage::Launch && self.target != b {
                        self.stage = Stage::Transfer
                    } else if self.dock.is_some() {
                        self.stage = Stage::Rendezvous
                    } else if self.site.is_some() && nav::landable(b) {
                        self.stage = Stage::Approach
                    } else {
                        self.stop(Mode::Guidance, "轨道建立 · 无动力滑行")
                    }
                    return Z;
                }
                // Climb and accelerate in parallel. Reserve vertical authority for
                // gravity, steering and drag. Braking distance uses the weaker jets.
                let budget = self.envelope();
                let gravity = -g.dot(u);
                let dh = h - p.altitude;
                let outward = (self.vehicle.lift_accel() - gravity).max(0.1);
                let rise = (outward * budget.fraction).min(budget.vertical);
                let stop = (self.vehicle.rcs_accel() * 0.51)
                    .min(budget.vertical)
                    .max(0.1);
                let fall = (outward * 0.55).min(stop).max(0.1);
                let radial_limit = if dh >= 0. { stop } else { fall };
                let speed_limit = (2. * budget.q / density.max(1e-10)).sqrt();
                let climb = braking(dh, radial_limit * 0.68)
                    .clamp(-budget.ceiling, budget.ceiling)
                    .clamp(-speed_limit * 0.78, speed_limit * 0.78);
                let vertical = ((climb - vr) / servo).clamp(-stop, rise);
                let air = rel
                    - vehicle::wind(
                        b,
                        p.altitude,
                        u,
                        nav::body_to_inertial(b, t) * nav::east(p.up),
                    );
                let drift = side - air.reject_from_normalized(u);
                let available = (speed_limit.powi(2) - vr.powi(2)).max(0.).sqrt();
                let target = drift + (desired - drift).clamp_length_max(available);
                // Start the pitch-over only once clear of the launch site.
                let ramp = if p.altitude < 10000. && nav::landable(b) {
                    (agl() / 450.).clamp(0., 1.)
                } else {
                    1.
                };
                let radial_thrust = vertical + gravity - side.length_squared() / r;
                let lift_fraction = radial_thrust / self.vehicle.lift_accel().max(0.1);
                let horizontal = (self.vehicle.max_accel() * budget.fraction)
                    .min(budget.horizontal)
                    * (1. - lift_fraction.powi(2)).max(0.04).sqrt();
                let delta = desired - side;
                self.eta = (delta.length() / horizontal.max(0.1))
                    .max((dh.abs() / budget.ceiling).max((2. * dh.abs() / radial_limit).sqrt()));
                let steering =
                    (target - side) / servo + side * vr / r - g.reject_from_normalized(u);
                u * radial_thrust + steering.clamp_length_max(horizontal * ramp)
            }
            Stage::Transfer | Stage::Brake => {
                if t < self.time {
                    self.eta = self.time - t + self.duration;
                    return Z;
                }
                if self.encounter() {
                    return self.guide_encounter(t, dt, limit);
                }
                let dest = self.target;
                let q = s.relative(dest, t);
                let dist = q.r.length();
                let dir = -q.r / dist;
                let h = parking(dest);
                let remaining = dist - BODIES[dest].radius - h;
                let closing = q.v.dot(dir);
                let edge = parking(b);
                // A Lambert itinerary coasts between finite burns. Correct
                // periodically rather than holding an instantaneous velocity.
                if self.duration > 0. && b != dest {
                    let end = self.time + self.duration;
                    self.eta = (end - t).max(0.);
                    let local = nav::parent(dest) == Some(self.departure);
                    if self.itinerary.is_some_and(|p| p.from == b)
                        && !local
                        && t - self.time < self.duration * 0.2
                        && r < (orbital::soi(b, t) * 0.6).min(250_000_000.)
                    {
                        return self.guide_escape(t, dt, limit);
                    }
                    if self.correction_at == 0. {
                        self.remaining = Some(if local {
                            self.injection
                        } else {
                            self.injection.normalize_or_zero()
                                * (self.injection.length_squared() + 2. * mu(b) / r).sqrt()
                                - s.v
                        });
                        self.correction_at = t + if local { 150. } else { 2400. };
                    }
                    let encounter = self.itinerary.and_then(|p| p.encounter(dest));
                    if encounter.is_some() && t > end + 86400. {
                        self.stop(Mode::Guidance, "错过飞掠窗口 · 请重新规划");
                        return Z;
                    }
                    if encounter.is_some()
                        || self.eta > 120. && remaining > q.v.length_squared() / 8. + 20000.
                    {
                        if t >= self.correction_at {
                            let velocity = match encounter {
                                Some((radius, miss)) => {
                                    orbital::targeted_correction(s, dest, t, end, radius, miss)
                                }
                                None => orbital::transfer_correction(s, dest, t, end),
                            };
                            if let Some(v) = velocity {
                                self.remaining = Some(v - s.v);
                            }
                            self.correction_at = t
                                + (self.eta * 0.03).clamp(60., if local { 1800. } else { 21600. });
                        }
                        if let Some(dv) = self.remaining
                            && dv.length() > 0.001
                        {
                            return (dv / dt).clamp_length_max(limit);
                        }
                        return Z;
                    }
                    self.duration = 0.;
                    self.remaining = None;
                }
                // Intercept from a free-flight state can point through an
                // intervening primary. Deflect the predicted impact parameter
                // before the close-range horizon controller takes over.
                if b != dest && vr < -100. && r > p.radius() * 1.5 {
                    let until = -s.r.dot(s.v) / s.v.length_squared();
                    let miss = s.r + s.v * until;
                    let clearance = p.radius() + edge * 1.5;
                    if until > 0. && until < 1800. && miss.length() < clearance {
                        self.vehicle.program = Program::Pilot;
                        let along = s.v.normalize();
                        let axis = miss
                            .try_normalize()
                            .filter(|_| miss.length() > 100.)
                            .or_else(|| dir.reject_from_normalized(along).try_normalize())
                            .unwrap_or_else(|| along.any_orthonormal_vector());
                        let need = 2. * (clearance - miss.length()) / until.powi(2);
                        let cap = self.vehicle.rcs_accel() * 0.8;
                        self.terrain_alert = Some("航路受阻 · 绕开天体");
                        return -g + axis * need.min(cap) - along * (need - cap).clamp(0., cap);
                    }
                }
                let tangent = dir.reject_from_normalized(u);
                // Keep thrust clear of the departure horizon. Coast around the limb
                // with positive radial margin before starting the outbound leg.
                if b != dest && p.altitude < edge.max(p.radius()) * 2. && u.dot(dir) < 0.28 {
                    let path = tangent.try_normalize().unwrap_or(s.axes()[0]);
                    let orbital = (mu(b) / r).sqrt();
                    let goal = if side.length() > orbital * 0.6
                        && side.dot(path) > -0.75 * side.length()
                    {
                        (side.normalize() + path * 0.25).normalize()
                    } else {
                        path
                    };
                    let climb = radial(edge.max(p.altitude), 2.);
                    return -g
                        + u * (((climb - vr) / servo).clamp(-5., 5.) - side.length_squared() / r)
                        + ((goal * orbital - side) / servo).clamp_length_max(6.);
                }
                if b == dest && remaining < 10000. && closing.abs() < 400. {
                    self.stage = Stage::Orbit;
                    self.altitude = h;
                    self.plane = u.cross(frame_at(p, t) * DVec3::X);
                    self.vehicle.program = Program::Pilot;
                    return Z;
                }
                let far = remaining > 1e9 && p.altitude > p.radius() * 2.;
                if far {
                    self.vehicle.program = Program::Cruise
                } else if self.vehicle.program == Program::Cruise {
                    self.vehicle.program = Program::Pilot
                }
                let a = if far { 1.35 } else { 5. };
                let goal = dir * braking(remaining, a);
                self.eta = 2. * (remaining.max(0.) / a).sqrt();
                if closing > goal.length() * 0.94 {
                    self.stage = Stage::Brake
                }
                let acc = |id| (center(id, t + 30.).1 - center(id, t - 30.).1) / 60.;
                let demand =
                    ((goal - q.v) / servo).clamp_length_max(a * 1.6) + acc(dest) - acc(b) - g;
                if b != dest && p.altitude < edge * 2. {
                    demand + u * ((-g.dot(u) - side.length_squared() / r - demand.dot(u)).max(0.))
                } else {
                    demand
                }
            }
            Stage::Approach | Stage::Descent => {
                let Some(site) = self.site else {
                    self.stop(Mode::Assist, "目标丢失");
                    return surface;
                };
                let offset = (nav::body_to_inertial(b, t) * site - u) * r;
                let dist = offset.length();
                let tangent = offset
                    .reject_from_normalized(u)
                    .try_normalize()
                    .unwrap_or(s.axes()[0]);
                let high = parking(b).min(p.radius() * 0.4);
                let ground = terrain::height(b, site) + ships::GROUND_CLEARANCE as f64;
                let far = dist > 500. || lateral.length() > 40.;
                let hold = if far {
                    high.min((dist * 0.5).max(lateral.length_squared() / 6.) + ground + 400.)
                        .max(ground + 400.)
                } else {
                    ground + 100.
                };
                let mut h = hold;
                if !far && self.land && self.stage == Stage::Approach && agl() < 350. {
                    let mut test = p;
                    test.up = site;
                    test.east = (DQuat::from_rotation_arc(p.up, site) * p.east).normalize();
                    test.pitch = 0.;
                    test.altitude = ground + 100.;
                    if terrain::diversion_clear(test, self.vehicle.variant) {
                        self.stage = Stage::Descent;
                        self.status = "地形扫描通过 · 动力下降".into();
                    } else if self.scan < 180 {
                        let i = self.scan as f64;
                        let a = i * 2.39996;
                        let mut test = p;
                        test.up = self.injection.try_normalize().unwrap_or(site);
                        self.injection = test.up;
                        test.east = nav::east(test.up);
                        test.altitude = 0.;
                        test.advance(DVec3::new(a.sin(), 0., a.cos()) * (20. + i * 3.));
                        self.site = Some(test.up);
                        self.scan += 1;
                        self.status = "寻找附近安全着陆区".into();
                    } else {
                        self.stop(Mode::Assist, "无安全着陆区 · 已中止下降");
                        return surface;
                    }
                }
                if self.stage == Stage::Descent && dist < 1. && lateral.length() < 0.75 {
                    h = ground - 0.25
                }
                // Keep the last kilometre precise, even in the highest mode.
                let blend = ((dist - 1000.) / 30000.).clamp(0., 1.);
                let decel = 2.4 + (approach * 0.51 - 2.4) * blend;
                let speed = braking(dist, decel).min(5500.).min(safe * 0.55);
                let clearance = agl();
                let margin = (self.vehicle.lift_accel() + g.dot(u)).max(0.2);
                let descent = (margin * 0.5).min(budget.vertical * 0.65);
                let taper = ((clearance - 600.) / 9000.).clamp(0., 1.);
                let brake = 1.2 + (descent * 0.6 - 1.2) * taper;
                let climb = if clearance < 35. && h < ground {
                    -(agl() * 0.32).clamp(0.38, 5.)
                } else {
                    radial(h, brake).clamp(-budget.ceiling.min(2000.), 800.)
                };
                self.eta = dist / speed.max(1.) + (2. * clearance.abs() / brake).sqrt();
                if !self.land && dist < 1. && rel.length() < 0.4 && (h - p.altitude).abs() < 1. {
                    self.stop(Mode::Assist, "航点悬停")
                }
                level(climb, descent.max(3.), tangent * speed)
            }
            Stage::Atmosphere => {
                if let Some([hd, h, agl_mode, speed, vertical]) = self.air {
                    let e = nav::body_to_inertial(b, t) * nav::east(p.up);
                    let mut path = e * hd.sin() + u.cross(e) * hd.cos();
                    if let Some(site) = self.site {
                        let toward = (nav::body_to_inertial(b, t) * site - u) * r;
                        let dir = toward
                            .reject_from_normalized(u)
                            .try_normalize()
                            .unwrap_or(e);
                        path = (u.cross(dir) + dir * ((toward.length() - 1800.) / 600.)).normalize()
                    }
                    let cruise = speed.min(safe);
                    let floor = terrain::height(b, p.up);
                    let alt = if agl_mode > 0. { floor + h } else { h };
                    let inv = nav::body_to_inertial(b, t).inverse();
                    let track = inv * lateral;
                    let course = inv * path * cruise;
                    let samples = [2., 4., 8., 14.].map(|seconds| {
                        let sample =
                            |v: DVec3| terrain::height(b, (p.up + v * (seconds / r)).normalize());
                        let mut ridge = sample(track);
                        if (track - course).length() * seconds > 80. {
                            ridge = ridge.max(sample(course));
                        }
                        (seconds, ridge + 65.)
                    });
                    let available = (self.vehicle.lift_accel() + g.dot(u)).clamp(0.25, 4.);
                    let (guard, allowed) =
                        terrain_profile(p.altitude, vr, available, cruise, samples);
                    let minimum = (floor + 65.).max(guard);
                    let target = alt.max(floor + 65.);
                    let normal = if vertical.abs() > 0.01 && agl() > 80. {
                        vertical
                    } else {
                        radial(target, 2.)
                    };
                    let climb = if minimum > p.altitude {
                        normal.max(radial(minimum, available))
                    } else {
                        normal.max(radial(minimum, available * 0.65))
                    };
                    if allowed < cruise - 0.1 || climb > normal + 0.1 {
                        self.terrain_alert = Some("地形预警 · 调整航迹");
                    }
                    self.local = frame_at(p, t).inverse() * face(path, u);
                    level(climb, 4., path * allowed)
                } else {
                    // On liftoff and go-around retain the pad's rotating
                    // ground track, including in dense crosswinds.
                    let correction = self.site.map_or(Z, |site| {
                        let offset = (nav::body_to_inertial(b, t) * site - u) * r;
                        (offset.reject_from_normalized(u) * 0.8).clamp_length_max(4.)
                    });
                    let climb = radial(self.altitude, 1.5);
                    let max_rate = (1600. / density.max(1e-10)).sqrt();
                    level(climb.clamp(-max_rate, max_rate), 3., correction)
                }
            }
            Stage::Nodes => {
                let limit = self.node_accel();
                let Some(node) = self.nodes.first().copied() else {
                    self.stop(Mode::Guidance, "无节点");
                    return Z;
                };
                if self.remaining.is_none() && t - node.time > 2. {
                    // A paused flight may have coasted past ignition. Return
                    // to the same orbital phase only for a single local burn.
                    let e = s.elements();
                    if self.nodes.len() == 1
                        && e.period.is_finite()
                        && e.peri > p.radius()
                        && e.apo < orbital::soi(b, t)
                        && vehicle::gas(b, e.peri - p.radius()).density < 1e-8
                    {
                        let lead = node.dv.length() / limit.max(0.01) * 0.5 + 2.;
                        self.nodes[0].time += ((t + lead - node.time) / e.period).ceil() * e.period;
                        self.eta = self.nodes[0].time - t;
                        self.status = "已错过节点 · 延至下次相同轨道相位".into();
                    } else {
                        self.stop(Mode::Guidance, "已错过节点 · 请重新规划航程");
                    }
                    return Z;
                }
                self.eta = (node.time - t).max(0.);
                if self.remaining.is_none() && self.ignition_in(&node, t) > 0. {
                    return Z;
                }
                let left = *self.remaining.get_or_insert(node.inertial(s));
                if left.length() < 0.005 {
                    self.nodes.remove(0);
                    self.remaining = None;
                    if !self.all || self.nodes.is_empty() {
                        self.stop(Mode::Guidance, "机动完成")
                    }
                    return Z;
                }
                (left / dt).clamp_length_max(limit)
            }
            Stage::Rendezvous | Stage::Docked => {
                let Some(d) = self.dock else {
                    self.stop(Mode::Guidance, "对接目标丢失");
                    return Z;
                };
                if self.following.is_none() {
                    return if self.stage == Stage::Docked {
                        Z
                    } else {
                        self.dock_control(d, t, dt)
                    };
                }
                let d = d.relative(b, t);
                let dp = d.r - s.r;
                let dv = d.v - s.v;
                let gap = dp.length() - 500.;
                let closing = braking(gap, 1.).clamp(-30., 1000.);
                if p.altitude < parking(b) * 0.5 {
                    let desired = (dv + dp.normalize_or_zero() * closing) / servo;
                    let floor = terrain::height(b, p.up) + 80.;
                    return surface
                        + desired.reject_from_normalized(u).clamp_length_max(5.)
                        + u * desired
                            .dot(u)
                            .max((braking(floor - p.altitude, 2.) - vr) / servo)
                            .clamp(-4., 4.);
                }
                self.eta = gap.abs() / closing.abs().max(0.01);
                d.gravity(t) - g
                    + ((dv + dp.normalize_or_zero() * closing) / servo).clamp_length_max(3.)
            }
            _ => Z,
        }
    }
}

#[test]
fn ridge_between_endpoints_needs_lead_and_less_speed() {
    let flat = [(2., 65.), (4., 65.), (8., 65.), (14., 65.)];
    let (floor, speed) = terrain_profile(300., 0., 4., 160., flat);
    assert!(floor < 300. && speed == 160.);
    let mut ridge = flat;
    ridge[1].1 = 475.;
    let (target, limit) = terrain_profile(300., 0., 4., 160., ridge);
    assert!(target > 440. && limit < 80.);
    let (sink, slow) = terrain_profile(300., -12., 4., 160., ridge);
    assert!(sink > target && slow < limit);
}
