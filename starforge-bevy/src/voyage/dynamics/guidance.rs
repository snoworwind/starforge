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
impl Sim {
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
        let desired = if auto && self.atmospheric_pass() {
            face(s.surface_velocity(t), u)
        } else if auto
            && self.itinerary.is_some()
            && matches!(self.stage, Stage::Transfer | Stage::Brake)
            && request.length() < 1.
        {
            // Small corrections fit the side jets. Dampen residual spin
            // instead of slewing the entire hull twice per correction.
            q
        } else if auto
            && matches!(self.stage, Stage::Transfer | Stage::Brake)
            && request.length() > 0.01
        {
            face(request, u)
        } else if auto && matches!(self.stage, Stage::Docked | Stage::Rendezvous) {
            if let Some(d) = self.dock.filter(|_| self.following.is_none()) {
                station::ship_frame(d)
            } else {
                face(target(), u)
            }
        } else if auto && matches!(self.stage, Stage::Orbit | Stage::Launch) && p.altitude > 1000. {
            face(s.v, u)
        } else {
            match self.aim {
                Free => return Z,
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
        let error = (desired * q.inverse()).to_scaled_axis();
        let k = (0.78 / dt).min(2.);
        let feed = if auto && self.stage == Stage::Rendezvous && self.following.is_none() {
            self.dock.map_or(Z, station::rotation_rate)
        } else if self.aim == Surface && dt < 1. {
            spin(p.body, t) + u.cross(s.surface_velocity(t)) / s.r.length()
        } else {
            Z
        };
        error * k * k + (feed - self.vehicle.omega) * (1.55 * k)
    }
    pub(super) fn guide(&mut self, p: Position, t: f64, dt: f64) -> DVec3 {
        let s = self.state;
        let b = s.body;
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
        let level = |speed: f64, ac: f64, goal: DVec3| {
            let vertical = ((speed - vr) / servo).clamp(-ac, ac);
            surface + u * vertical + ((goal - lateral) / servo).clamp_length_max(7.)
        };
        match self.stage {
            Stage::Launch | Stage::Orbit => {
                let h = self.altitude;
                let speed = (mu(b) * (1. + self.ecc) / (p.radius() + h)).sqrt();
                let dir = self.plane.cross(u).try_normalize().unwrap_or(s.axes()[0]);
                // Dampen cross-track error accumulated during vertical climb.
                let normal = self.plane.reject_from_normalized(u).normalize_or_zero();
                let desired =
                    dir * speed - normal * (self.plane.dot(s.r) * 0.008).clamp(-500., 500.);
                self.eta = (desired - side).length() / limit.max(0.1)
                    + 2. * ((h - p.altitude).abs() / 3.).sqrt();
                if (h - p.altitude).abs() < 6. && vr.abs() < 0.3 && side.distance(desired) < 0.4 {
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
                let climb = radial(h, 1.45).clamp(-1200., 1200.);
                let k = ((p.altitude - 500.) / (0.18 * h)).clamp(0., 1.);
                let goal = desired.clamp_length_max(safe * k) + w.cross(s.r) * (1. - k);
                let a = ((climb - vr) / servo).clamp(-3., 3.);
                -g + u * (a - side.length_squared() / r)
                    + ((goal - side) / servo).clamp_length_max(6.5)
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
                    self.vehicle.mode = EngineMode::Standard;
                    return Z;
                }
                let far = remaining > 1e9 && p.altitude > p.radius() * 2.;
                if far {
                    self.vehicle.mode = EngineMode::Cruise
                } else if self.vehicle.mode == EngineMode::Cruise {
                    self.vehicle.mode = EngineMode::Standard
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
                let speed = braking(dist, 2.4).min(5500.).min(safe * 0.55);
                let climb = if agl() < 35. && h < ground {
                    -(agl() * 0.32).clamp(0.38, 5.)
                } else {
                    radial(h, 1.2).clamp(-1000., 800.)
                };
                self.eta = dist / speed.max(1.) + 2. * (agl().abs() / 1.2).sqrt();
                if !self.land && dist < 1. && rel.length() < 0.4 && (h - p.altitude).abs() < 1. {
                    self.stop(Mode::Assist, "航点悬停")
                }
                level(climb, 3., tangent * speed)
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
                    let next = (p.up
                        + nav::body_to_inertial(b, t).inverse() * path * speed * 8. / r)
                        .normalize();
                    let floor = terrain::height(b, p.up).max(terrain::height(b, next));
                    let alt = if agl_mode > 0. { floor + h } else { h };
                    let climb = if vertical.abs() > 0.01 && agl() > 80. {
                        vertical
                    } else {
                        radial(alt.max(floor + 65.), 2.)
                    };
                    self.local = frame_at(p, t).inverse() * face(path, u);
                    level(climb, 4., path * speed.min(safe))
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
                if self.eta > node.dv.length() / limit.max(0.01) * 0.5 {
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
