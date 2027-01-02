//! A permanent, independently phased orbital facility at each destination.
//! The station maintains a circular reference orbit with its own thrusters.
//! Only a *latched* vessel shares its rigid transform.
use super::*;

const EPOCH: f64 = 946_728_000.;
pub(in crate::voyage) const STANDOFF: f64 = 72.;
const GATE: f64 = 500.;

pub(in crate::voyage) fn station(body: usize, t: f64) -> State {
    let altitude = if body == 2 { 400_000. } else { parking(body) };
    let radius = BODIES[body].radius + altitude;
    let speed = (mu(body) / radius).sqrt();
    let phase = ((t - EPOCH) * speed / radius).rem_euclid(std::f64::consts::TAU);
    let rotation = nav::body_to_inertial(body, EPOCH) * DQuat::from_rotation_y(phase);
    State {
        body,
        r: rotation * DVec3::X * radius,
        v: rotation * DVec3::NEG_Z * speed,
    }
}

/// Station -Z is the outward docking axis, +Y follows the orbit.
pub(in crate::voyage) fn port_frame(d: State) -> DQuat {
    let z = -d.r.normalize();
    let x = d.r.cross(d.v).normalize();
    DQuat::from_mat3(&DMat3::from_cols(x, z.cross(x), z))
}

pub(super) fn ship_frame(d: State) -> DQuat {
    port_frame(d) * DQuat::from_rotation_y(std::f64::consts::PI)
}
pub(super) fn rotation_rate(d: State) -> DVec3 {
    d.r.cross(d.v) / d.r.length_squared()
}

impl Sim {
    // The station's restraint takes the load. No reaction thrusters
    // should fire to undo the attachment while the player is on board.
    pub(super) fn constrain_port(&mut self, d: State) {
        let w = rotation_rate(d);
        let r = d.r + d.r.normalize() * STANDOFF;
        self.state = State {
            body: d.body,
            r,
            v: w.cross(r),
        };
        self.vehicle.attitude = ship_frame(d);
        self.vehicle.omega = w;
        self.dock = Some(d);
    }

    pub(super) fn undock(&mut self) {
        if self.stage != Stage::Docked {
            self.status = "未锁定空间站".into();
            return;
        }
        if !self.vehicle.powered || self.vehicle.rcs_accel() < 0.5 {
            self.status = "请先恢复曲率驱动".into();
            return;
        }
        self.mode = Mode::Autopilot;
        self.stage = Stage::Rendezvous;
        self.separating = true;
        self.lock = false;
        self.dock_final = false;
        self.paused = false;
        self.auto_warp = false;
        self.warp = 0;
        self.stop_at = None;
        self.status = "解锁 · 沿接口轴线退离".into();
    }

    pub(super) fn dock_control(&mut self, d: State, t: f64, dt: f64) -> DVec3 {
        let s = self.state;
        let r = s.r.length();
        let u = s.r / r;
        let out = d.r.normalize();
        let w = rotation_rate(d);
        let delta = s.r - d.r;
        let range = delta.length();
        let g = s.gravity(t);
        let error = s.v - w.cross(s.r);
        let servo = dt.max(1.6);
        let rate = |distance: f64, acc: f64, cap: f64| {
            distance.signum()
                * (2. * acc * distance.abs())
                    .sqrt()
                    .min(distance.abs() * 0.28)
                    .min(cap)
        };
        if range > 3500. {
            // Match angular velocity on a spherical shell. A straight
            // intercept chord may pass deep inside the central body.
            self.dock_final = false;
            let arc = r * u.angle_between(out);
            let away = r - (d.r.length() + GATE);
            let tangent = out
                .reject_from_normalized(u)
                .try_normalize()
                .unwrap_or_else(|| d.v.normalize());
            let gain = match self.vehicle.mode {
                EngineMode::Economy => 1.,
                EngineMode::Standard => 1.7,
                EngineMode::Boost => 3.,
            };
            let closing = rate(arc, 1.35 * gain, 2100. * gain.sqrt());
            let vr = s.v.dot(u);
            let side = s.v - u * vr;
            let vertical = ((-rate(away, 1.4, 1400.) - vr) / servo).clamp(-3., 3.);
            let radial = vertical - g.dot(u) - side.length_squared() / r;
            let authority = self.vehicle.rcs_accel() * 0.96;
            let budget = (authority * authority - radial * radial)
                .max(1.)
                .sqrt()
                .min(6. * gain);
            let demand = (tangent * closing - error) / servo;
            let transverse = (demand + w.cross(s.v) - g)
                .reject_from_normalized(u)
                .clamp_length_max(budget);
            self.eta = arc / closing.max(1.) + error.length() / budget + away.abs() / 1400. + 150.;
            self.status = if error.length() > closing + 500. {
                "交会 · 匹配轨道面与速度"
            } else {
                "交会 · 调相接近空间站"
            }
            .into();
            return u * radial + transverse;
        }
        // Work in the rotating port frame, including the acceleration
        // of the centre, centrifugal and Coriolis terms.
        let axis = delta.dot(out);
        let lateral = delta - out * axis;
        let attitude = self.vehicle.attitude.angle_between(ship_frame(d)).abs();
        let stable = attitude < 0.012 && (self.vehicle.omega - w).length() < 0.004;
        if self.lock
            && (axis - GATE).abs() < 0.5
            && lateral.length() < 0.3
            && error.length() < 0.2
            && stable
        {
            self.dock_final = true;
            self.vehicle.program = Program::Docking;
        }
        if self.dock_final && (attitude > 0.08 || lateral.length() > 2.) {
            self.dock_final = false;
            self.vehicle.program = Program::Pilot;
            self.status = "偏离对接轴 · 退回等待点".into();
        }
        let goal = if self.dock_final { STANDOFF } else { GATE };
        let axial = axis - goal;
        let distance = (delta - out * goal).length();
        let forward = if self.dock_final {
            3.
        } else if self.separating {
            6.
        } else {
            60.
        };
        let mut desired = -out * rate(axial, 0.38, forward)
            - lateral.normalize_or_zero() * rate(lateral.length(), 0.8, 60.);
        // Approach the outside of the station first. A vessel arriving from
        // below must route around the service truss instead of crossing it.
        if !self.dock_final && !self.separating && axis < 180. && lateral.length() < 300. {
            let side = lateral
                .try_normalize()
                .unwrap_or_else(|| d.r.cross(d.v).normalize());
            desired =
                side * rate(320. - lateral.length(), 0.8, 25.) + out * rate(axis.max(0.), 0.4, 12.);
        }
        self.eta = distance / desired.length().max(0.05);
        if self.separating {
            if distance < 0.15 && error.length() < 0.05 {
                self.stop(Mode::Guidance, "已脱离空间站 · 500 m 净距");
                return DVec3::ZERO;
            }
        } else if self.dock_final {
            self.status = "精密进近 · 轴线保持".into();
            if distance < 0.03 && error.length() < 0.02 && stable {
                self.vehicle.program = Program::Pilot;
                self.stage = Stage::Docked;
                self.auto_warp = false;
                self.warp = 0;
                self.stop_at = None;
                self.eta = 0.;
                self.status = "空间站锁定 · 对接完成".into();
                return DVec3::ZERO;
            }
        } else {
            self.status = if self.lock {
                "对接 · 等待点对准接口"
            } else {
                "空间站伴飞 · 500 m"
            }
            .into();
        }
        w.cross(w.cross(s.r)) + 2. * w.cross(error) - g
            + ((desired - error) / servo).clamp_length_max(3.)
    }
}
