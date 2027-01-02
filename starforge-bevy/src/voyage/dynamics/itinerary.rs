//! Terminal guidance for the powered gravity-assist and aerocapture legs.
//! Requests are accelerations. State, drag and exotic matter remain runtime-owned.
use super::*;

impl Sim {
    /// Target the outgoing asymptote while still deep in the departure
    /// potential. Using heliocentric Lambert speed here can drop the ship
    /// back onto a closed orbit before it escapes.
    pub(super) fn guide_escape(&mut self, t: f64, dt: f64, limit: f64) -> DVec3 {
        let s = self.state;
        let r = s.r.length();
        let u = s.r / r;
        let excess = self.injection.length();
        let dir = self.injection.try_normalize().unwrap_or(u);
        let side = dir.reject_from_normalized(u);
        let gm = mu(s.body);
        // h² - r v∞ sin(θ) h - μ r (1-cos θ) = 0, from the
        // eccentricity vector at the ship and at infinity.
        let cross = r * excess * side.length();
        let h = 0.5 * (cross + (cross * cross + 4. * gm * r * (1. - dir.dot(u)).max(0.)).sqrt());
        let vr = if h > 1. {
            excess * dir.dot(u) + gm * side.length() / h
        } else {
            (excess * excess + 2. * gm / r).sqrt()
        };
        let mut goal = u * vr + side.normalize_or_zero() * (h / r);
        if vr < 0. && r < BODIES[s.body].radius * 2. {
            // Coast around the limb to a departure point with outward clearance.
            goal = s.axes()[0] * (gm / r).sqrt() + u * 100.;
        }
        let dv = goal - s.v;
        self.remaining = Some(DVec3::ZERO);
        self.correction_at = t + 120.;
        if dv.length() < 0.05 {
            return DVec3::ZERO;
        }
        (dv / dt.max(1.)).clamp_length_max(limit)
    }

    pub fn encounter(&self) -> bool {
        self.target == self.state.body
            && matches!(self.stage, Stage::Transfer | Stage::Brake)
            && self
                .itinerary
                .is_some_and(|p| p.encounter(self.target).is_some())
    }

    pub fn atmospheric_pass(&self) -> bool {
        self.encounter()
            && self
                .itinerary
                .is_some_and(|p| p.to == self.target && p.air.is_some())
    }

    pub(super) fn guide_encounter(&mut self, t: f64, dt: f64, limit: f64) -> DVec3 {
        let plan = self.itinerary.unwrap();
        let s = self.state;
        let b = s.body;
        let (rp, miss) = plan.encounter(b).unwrap();
        let r = s.r.length();
        let vr = s.v.dot(s.r) / r;
        let height = r - BODIES[b].radius;
        self.remaining = None;
        self.eta = ((r - rp) / vr.abs().max(100.)).abs();
        if self.atmospheric_pass() {
            self.stage = Stage::Brake;
            let air = plan.air.unwrap();
            let risk = self.vehicle.heat > 0.91
                || self.vehicle.tripped
                || self.vehicle.pressure > 55000.
                || self.vehicle.field_strength() < 0.35
                || self.vehicle.heating > 8.;
            let exit = vr >= 0. && (height > air.altitude + 25000. || self.vehicle.pressure < 1.);
            if exit || risk || height < air.altitude * 0.8 {
                self.status = if risk {
                    "热载荷超限 · 动力拉起"
                } else {
                    "气动段结束 · 动力修圆"
                }
                .into();
                self.stage = Stage::Orbit;
                self.altitude = parking(b).max(1.15 * vehicle::gas(b, 0.).top);
                self.plane = s.axes()[1];
                self.duration = 0.;
                self.itinerary = None;
                self.vehicle.program = Program::Pilot;
                return DVec3::ZERO;
            }
            if height < air.altitude + 35000. {
                // Let the drag impulse accumulate. Never compensate it with
                // the ordinary station-keeping controller during this pass.
                self.status = "气动减速 · 监控热流与动压".into();
                return DVec3::ZERO;
            }
        } else if vr >= 0. {
            if r < rp * 1.04 {
                return DVec3::ZERO;
            }
            let a = plan.assist.unwrap();
            let left = plan.arrival() - t;
            if left < 120. {
                self.stop(Mode::Guidance, "飞掠延迟 · 请重新规划");
                return DVec3::ZERO;
            }
            self.target = plan.to;
            self.departure = b;
            self.stage = Stage::Transfer;
            self.time = t;
            self.duration = left;
            // Match the desired outgoing excess speed along the current
            // tangent. The next Lambert correction removes angular mismatch.
            let speed = (a.outgoing.length_squared() + 2. * mu(b) / r).sqrt();
            self.remaining = Some(s.v.normalize_or_zero() * speed - s.v);
            self.correction_at = t + ((rp * 3.) / speed).clamp(300., 14400.);
            self.eta = left;
            self.status = "借力完成 · 第二段".into();
            return DVec3::ZERO;
        } else if r < rp * 1.08 {
            return DVec3::ZERO;
        }
        // Close to periapsis the incoming impact vector can project
        // backwards. Preserve the established orbital plane there.
        let goal = orbital::approach_velocity(s, rp, miss.filter(|_| r > 2. * rp));
        ((goal - s.v) / dt.max(1.)).clamp_length_max(limit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn departure() -> (Sim, Position) {
        let mut p = Position::anchor(2);
        p.altitude = 400_000.;
        let mut sim = Sim {
            state: State {
                body: 2,
                r: DVec3::X * (p.radius() + p.altitude),
                v: DVec3::NEG_Z * 7672.6,
            },
            ..Default::default()
        };
        sim.vehicle.shield = true;
        (sim, p)
    }

    #[test]
    fn powered_assist_coasts_through_periapsis_then_retargets_without_teleport() {
        let (mut s, p) = departure();
        let t = 1_770_000_000.;
        let plan = orbital::search(s.state, 5, t, true, false, &s.vehicle)
            .into_iter()
            .filter(|p| p.valid())
            .min_by(|a, b| a.window.dv.total_cmp(&b.window.dv))
            .unwrap();
        s.start(p, t, Command::Itinerary(Box::new(plan)), false);
        let a = plan.assist.unwrap();
        assert_eq!(s.target, a.body);
        assert_eq!(s.stage, Stage::Transfer);
        let mut sim: Sim = serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap();
        assert!(sim.valid());
        sim.state = State {
            body: a.body,
            r: DVec3::X * a.radius,
            v: DVec3::NEG_Z * (a.incoming.length_squared() + 2. * mu(a.body) / a.radius).sqrt(),
        };
        let mut now = a.at;
        let dt = 0.01 * a.radius / sim.state.v.length();
        for _ in 0..200 {
            let v = sim.state.v;
            let request = sim.guide_encounter(now, dt, 10.);
            assert_eq!(request, DVec3::ZERO);
            assert_eq!(sim.state.v, v);
            if sim.target == 5 {
                break;
            }
            sim.state.step(now, dt, request);
            now += dt;
        }
        assert_eq!(sim.target, 5);
        assert!(!sim.encounter());
        assert!((sim.time + sim.duration - plan.arrival()).abs() < 1e-4);
    }

    #[test]
    fn atmospheric_leg_coasts_under_drag_and_pulls_up_when_shield_fails() {
        let (mut s, p) = departure();
        let t = 1_770_000_000.;
        let plan = orbital::search(s.state, 4, t, false, true, &s.vehicle)
            .into_iter()
            .filter(|p| p.valid())
            .min_by(|a, b| a.window.dv.total_cmp(&b.window.dv))
            .unwrap();
        s.start(p, t, Command::Itinerary(Box::new(plan)), false);
        let air = plan.air.unwrap();
        s.state = State {
            body: 4,
            r: DVec3::X * (BODIES[4].radius + air.altitude + 1000.),
            v: DVec3::new(-100., 0., -5500.),
        };
        assert!(s.atmospheric_pass());
        assert_eq!(s.guide_encounter(plan.arrival(), 0.2, 10.), DVec3::ZERO);
        assert_eq!(s.stage, Stage::Brake);
        s.vehicle.shield = false;
        s.guide_encounter(plan.arrival() + 0.2, 0.2, 10.);
        assert_eq!(s.stage, Stage::Orbit);
        assert!(!s.atmospheric_pass());
        assert!(s.altitude > air.altitude);
    }

    /// Start at the selected epoch in a 400 km parking orbit with the
    /// first burn aligned prograde. All later states come from the same
    /// frame loop used for manual flight, including atmosphere and heat.
    #[test]
    fn earth_venus_mars_full_flight_with_atmospheric_capture() {
        let mut log = Journal::new(2);
        let mut f = Flight::default();
        log.utc = 1_770_000_000.;
        log.ship.altitude = 400000.;
        log.ship.pitch = 0.;
        f.avionics.limit = 1.;
        initialize(&mut log, &mut f);
        log.sim.vehicle.shield = true;
        let plan = orbital::search(log.sim.state, 4, log.utc, true, true, &log.sim.vehicle)
            .into_iter()
            .filter(|p| p.valid() && p.first() == 1)
            .min_by(|a, b| a.window.dv.total_cmp(&b.window.dv))
            .unwrap();
        log.utc = plan.window.departure;
        let tangent = plan.window.injection.normalize();
        let radial = DVec3::Y.cross(tangent).normalize();
        log.ship.up = nav::body_to_inertial(2, log.utc).inverse() * radial;
        log.ship.east = nav::east(log.ship.up);
        log.sim.reset_after_jump();
        initialize(&mut log, &mut f);
        log.sim.state.v = tangent.reject_from_normalized(radial).normalize()
            * (mu(2) / (log.ship.radius() + 400000.)).sqrt();
        let exotic_matter = log.sim.vehicle.exotic_matter;
        command(&mut log, &mut f, Command::Itinerary(Box::new(plan)));
        log.sim.warp = 9;
        log.sim.auto_warp = false;
        let mut passed = false;
        let mut min_mars = f64::INFINITY;
        let mut max_q = 0_f64;
        let mut peak_heat = 0_f64;
        for _ in 0..1500 {
            frame(&mut log, &mut f, &ButtonInput::default(), Vec2::ZERO, 0.1);
            let s = &log.sim;
            passed |= s.state.body == 1 && s.target == 4;
            if s.state.body == 4 {
                min_mars = min_mars.min(log.ship.altitude);
                max_q = max_q.max(s.vehicle.pressure);
            }
            peak_heat = peak_heat.max(s.vehicle.heat);
            if s.stage == Stage::Idle || log.ground() {
                break;
            }
        }
        let s = &log.sim;
        println!(
            "Venus assist {passed}, Mars min {:.1}m q {:.1}Pa, heat {:.3}, exotic_matter spent {:.1}kg, final {:.1}m {:.2}m/s {:?}",
            min_mars,
            max_q,
            peak_heat,
            exotic_matter - s.vehicle.exotic_matter,
            log.ship.altitude,
            s.state.v.length(),
            s.status
        );
        assert!(passed && min_mars > 12000. && max_q > 1000. && peak_heat < 1.10);
        assert_eq!(log.ship.body, 4);
        assert_eq!(s.stage, Stage::Idle);
        assert!(s.state.elements().ecc < 0.01 && s.vehicle.exotic_matter == exotic_matter);
    }
}
