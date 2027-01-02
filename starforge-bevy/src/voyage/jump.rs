//! A bearing is measured in the pilot's local ENU frame. The target is
//! the actual orbital insertion point, including the moon's parallax.
use super::*;
pub(super) const CONE: f32 = 4.5_f32.to_radians();
pub(super) const IGNITION: f32 = 0.18;
pub(super) const LIGHT_YEAR_KM: f64 = 9_460_730_472_580.8;

pub(super) fn range(km: f64) -> String {
    if km >= 0.01 * LIGHT_YEAR_KM {
        format!("{:.3} ly", km / LIGHT_YEAR_KM)
    } else {
        format!("{km:.0} km")
    }
}

// Subtract stellar origins first. Computing distant absolute coordinates
// before subtracting would lose metres of precision inside TRAPPIST-1.
pub(super) fn separation(from: usize, to: usize, utc: f64) -> DVec3 {
    let local = solar_position(to, utc) - solar_position(from, utc);
    if nav::system(from) == nav::system(to) {
        return local;
    }
    (nav::stellar_origin(to) - nav::stellar_origin(from)) + local
}

pub(super) struct Solution {
    pub direction: Vec3,
    pub error: f32,
    pub km: f64,
    pub bypass: bool,
}

// A dot product rounds to one for sub-milliradian trim corrections.
// Retain the cross product and the double precision bearing until the HUD.
fn bearing_error(direction: DVec3, forward: Vec3) -> f32 {
    let nose = forward.as_dvec3();
    direction.cross(nose).length().atan2(direction.dot(nose)) as f32
}

pub(super) fn solve(log: &Journal, f: &Flight) -> Solution {
    solve_to(log, f.target, f.site())
}
pub(super) fn solve_to(log: &Journal, body: usize, site: usize) -> Solution {
    let p = log.ship;
    let to = sites::orbit(body, site);
    let t = log.utc;
    let relative = if to.body == p.body {
        to.world()
    } else {
        nav::body_to_inertial(p.body, t).inverse()
            * (separation(p.body, to.body, t) + nav::body_to_inertial(to.body, t) * to.world())
    };
    let offset = p.offset(relative);
    let mut direction = offset.try_normalize().unwrap_or(DVec3::Y);
    // A body on the opposite side of the local planet needs a departure
    // tangent. Mark the detour explicitly instead of pointing into the ground.
    let radius = p.radius();
    let shell = radius
        + if nav::landable(p.body) {
            12000_f64.min(radius * 0.08)
        } else {
            radius * 0.08
        };
    let floor = -(shell / (radius + p.altitude)).clamp(0., 1.).acos() + 0.10;
    let closest = -(radius + p.altitude) * direction.y;
    let bypass = direction.y < floor.sin() && closest < offset.length();
    if bypass {
        let horizontal = direction.with_y(0.).try_normalize().unwrap_or(DVec3::NEG_Z);
        direction = horizontal * floor.cos() + DVec3::Y * floor.sin();
    }
    let error = bearing_error(direction, crate::space::ship_forward(p.yaw, p.pitch));
    let direction = direction.as_vec3();
    Solution {
        direction,
        error,
        km: offset.length() / 1000.,
        bypass,
    }
}

pub(super) fn initiate(f: &mut Flight, log: &Journal) -> bool {
    if log.walker.is_some() || f.boarding.busy() || log.ground() {
        f.notify("请就座并起飞后再跃迁");
        return false;
    }
    if let Some(id) = f.chart_preview.take() {
        f.target = id;
    }
    let mark_only = f.panel == Panel::Chart || !f.guidance;
    f.panel = Panel::None;
    f.guidance = true;
    f.hidden = false;
    f.inspecting = false;
    let solution = solve(log, f);
    if solution.km < 1. {
        f.guidance = false;
        f.notify("已在目标轨道附近   ·   M 选择新目标");
        return false;
    }
    if mark_only {
        f.notify("已标记航点   ·   将舰首十字对准菱形后按 J");
        return false;
    }
    let v = &log.sim.vehicle;
    if v.exotic_matter < v.jump_cost() {
        f.notify(format!(
            "跃迁需 5% 奇异物质 · 还差 {:.2} 个百分点",
            v.jump_cost() - v.exotic_matter
        ));
        return false;
    }
    if f.gate.is_some() {
        f.notify("请按 I 关闭虫洞再跃迁");
        return false;
    }
    if log.ship.altitude - terrain::height(log.ship.body, log.ship.up) < 1000. {
        f.notify("请先爬升至离地 1 km 以上");
        return false;
    }
    if solution.error > CONE {
        f.notify(format!(
            "舰首偏差 {:.1}°   ·   对准菱形后按 J",
            solution.error.to_degrees()
        ));
        return false;
    }
    f.set_course(Course::Passage {
        from: log.ship,
        to: sites::orbit(f.target, f.site()),
        km: solution.km,
    });
    f.guidance = false;
    f.notice.clear();
    true
}

// The two short, forward-only legs are joined inside the opaque jump
// corridor. Never inflate a planetary radius to fake heliocentric travel.
pub(super) fn passage(from: Position, to: Position, t: f64) -> Position {
    if t <= IGNITION as f64 {
        return from;
    }
    if t >= 1. {
        return to;
    }
    let (mut p, d) = if t < 0.5 {
        let u = (t - IGNITION as f64) / (0.5 - IGNITION as f64);
        (from, u * u * u * (from.altitude * 0.11).clamp(80., 240000.))
    } else {
        (to, -(2. - 2. * t).powi(3) * to.radius() * 0.16)
    };
    let d = if from.body == to.body {
        let limit = 0.2 * from.world().distance(to.world());
        // Keep cubic easing even when inserting just a few km away.
        let length = if t < 0.5 {
            (from.altitude * 0.11).clamp(80., 240000.)
        } else {
            to.radius() * 0.16
        };
        d * (limit / length).min(1.)
    } else {
        d
    };
    let v = crate::space::ship_forward(p.yaw, p.pitch).as_dvec3();
    p.advance(v * d);
    p
}

// Ignore stale destination fields once the captain ends the jump.
pub(super) fn passenger_destination(crew: &crew::Watch) -> Option<usize> {
    crew.destination
        .filter(|&id| crew.transit == 1 && id < BODIES.len())
}

// A passenger sees the captain's jump without acquiring a local course.
pub(super) fn visual_progress(f: &Flight) -> Option<f32> {
    if f.crew.aboard() {
        (f.crew.transit == 1).then_some(f.crew.progress)
    } else {
        matches!(f.course, Some(Course::Passage { .. })).then_some(f.progress)
    }
}

pub(super) fn envelope(t: f32) -> f32 {
    let rise = ((t - IGNITION) / 0.20).clamp(0., 1.);
    let fall = ((1. - t) / 0.38).clamp(0., 1.);
    ease(rise.min(fall) as f64) as f32
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bearing_preserves_fine_trim_and_antipodal_angles() {
        for angle in [0.00001_f64, f64::from(CONE), std::f64::consts::PI - 0.00001] {
            let ray = DVec3::new(angle.sin(), 0., -angle.cos());
            let error = bearing_error(ray, Vec3::NEG_Z);
            assert_eq!(error, angle as f32);
        }
    }

    #[test]
    fn interstellar_round_trip_and_local_bearings_use_distinct_origins() {
        let log = Journal::new(2);
        for (id, ly) in [(32, 4.246), (36, 40.54)] {
            let outward = solve_to(&log, id, 0);
            assert!((outward.km / LIGHT_YEAR_KM - ly).abs() < 0.03);
            let back = solve_to(&Journal::new(id), 2, 0);
            assert!(outward.direction.is_normalized() && back.direction.is_normalized());
            let delta = separation(2, id, log.utc);
            assert_eq!(delta, -separation(id, 2, log.utc));
        }
        assert_eq!(
            separation(33, 34, log.utc),
            solar_position(34, log.utc) - solar_position(33, log.utc)
        );
        assert!(separation(32, 39, log.utc).length() > LIGHT_YEAR_KM * 30_000.);
    }

    #[test]
    fn passenger_preloads_only_a_valid_active_destination() {
        let mut watch = crew::Watch::default();
        watch.destination = Some(4);
        for phase in [0, 1, 2, 3] {
            watch.transit = phase;
            assert_eq!(passenger_destination(&watch), (phase == 1).then_some(4));
        }
        watch.transit = 1;
        watch.destination = Some(BODIES.len());
        assert_eq!(passenger_destination(&watch), None);
        watch.destination = None;
        assert_eq!(passenger_destination(&watch), None);
    }

    #[test]
    fn near_site_has_no_false_occultation_or_long_insertion_leg() {
        let mut log = Journal::new(2);
        let f = Flight {
            target: 2,
            ..default()
        };
        let to = log.ship;
        log.ship.altitude += 2000.;
        let solution = solve(&log, &f);
        assert!(!solution.bypass && solution.direction.y < -0.99);
        assert!(passage(log.ship, to, 0.5).world().distance(to.world()) < 401.);
        log.ship.up = -log.ship.up;
        assert!(solve(&log, &f).bypass);
    }
    #[test]
    fn marking_then_aligning_visits_the_catalogue_and_returns_to_earth() {
        let mut log = Journal::new(2);
        for target in (0..BODIES.len()).chain([2]) {
            let mut flight = Flight {
                target,
                panel: Panel::Chart,
                ..default()
            };
            assert!(!initiate(&mut flight, &log));
            assert_eq!(flight.plotted(), Some((target, 0)));
            let ray = solve(&log, &flight).direction;
            log.ship.pitch = ray.y.clamp(-1., 1.).asin().clamp(-1.54, 1.52);
            log.ship.yaw = (-ray.x).atan2(-ray.z);
            assert!(
                initiate(&mut flight, &log),
                "target {target}: {}",
                flight.notice
            );
            trajectory(flight.course.unwrap(), &mut log, 1.);
            assert_eq!(log.ship.body, target);
            assert!(log.valid(), "target {target}");
        }
        assert_eq!(log.visits.count_ones() as usize, BODIES.len());
        let saved = serde_json::to_vec(&log).unwrap();
        let reopened: Journal = serde_json::from_slice(&saved).unwrap();
        assert!(reopened.valid() && reopened.visits == log.visits);
    }

    #[test]
    fn coast_never_reverses_or_forces_the_nose_down() {
        for body in 0..BODIES.len() {
            let mut from = Position::anchor(body);
            from.pitch = 0.26;
            let to = Position::anchor((body + 1) % BODIES.len());
            for (a, b) in [(0., 0.49999), (0.5, 1.)] {
                let mut p = passage(from, to, a);
                for step in 1..=100 {
                    let q = passage(from, to, a + (b - a) * step as f64 / 100.);
                    let d = p.offset(q.world());
                    assert!(d.dot(crate::space::ship_forward(p.yaw, p.pitch).as_dvec3()) >= -1e-6);
                    assert_eq!(p.pitch, q.pitch);
                    assert!(q.valid());
                    p = q;
                }
            }
            assert_eq!(passage(from, to, 1.).world(), to.world());
            assert_eq!(envelope(0.), 0.);
            assert_eq!(envelope(1.), 0.);
            assert_eq!(envelope(0.5), 1.);
        }
    }
}
