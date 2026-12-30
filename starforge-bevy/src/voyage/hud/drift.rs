//! Relative-motion instruments for the pressure suit.
use super::*;

pub(super) fn sight(log: &Journal, f: &Flight) -> Vec3 {
    let Some(p) = log.walker else {
        return Vec3::NEG_Z;
    };
    let p = f.boarding.view(p);
    Quat::from_euler(EulerRot::YXZ, p.yaw - log.ship.yaw, p.pitch, 0.) * Vec3::NEG_Z
}

// A censored range is only a lower bound. Never report a finite stop
// margin from it. Updates remain meaningful while X is already held.
pub(super) fn reserve(range: Option<f32>, limit: f32, stop: f32, speed: f32) -> Option<f32> {
    let distance = range?;
    if distance >= limit || speed < 0.20 || distance > stop + 1.5 * speed + 0.4 {
        return None;
    }
    Some(distance - stop)
}

fn reticle(
    view: Box2,
    fov: f32,
    velocity: Vec3,
    marker: Pos2,
    scale: f32,
    inset: f32,
) -> Option<Pos2> {
    let ray = velocity.try_normalize()?;
    if velocity.length_squared() < 0.20 * 0.20 || ray.z >= 0. {
        return None;
    }
    // A clipped velocity vector is misleading. Only draw it at the
    // true vanishing point, clear of the recovery label and panels.
    let (p, clipped) = eva_marker(view, fov, ray, scale, inset);
    let separation = (p - marker).abs();
    if clipped || (separation.x < 75. * scale && separation.y < 56. * scale) {
        return None;
    }
    Some(p)
}

pub(super) fn vector(
    d: &Deck,
    view: Box2,
    fov: f32,
    velocity: Vec3,
    marker: Pos2,
    inset: f32,
    alert: bool,
) {
    let s = d.s;
    let Some(p) = reticle(view, fov, velocity, marker, s, inset) else {
        return;
    };
    let color = if alert { AMBER } else { SKY };
    for pen in [Stroke::new(3.5 * s, pane(204)), Stroke::new(1.4 * s, color)] {
        d.p.circle_stroke(p, 5. * s, pen);
        for side in [-1., 1.] {
            d.p.line_segment(
                [p + vec2(side * 5., 0.) * s, p + vec2(side * 14., 0.) * s],
                pen,
            );
        }
        d.p.line_segment([p - vec2(0., 5.) * s, p - vec2(0., 11.) * s], pen);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stopped_probe_follows_free_look_without_changing_attitude() {
        let mut log = Journal::new(2);
        log.ship.yaw = 1.3;
        let mut p = log.ship;
        p.pitch = 0.;
        log.walker = Some(p);
        let mut f = Flight::default();
        assert!(sight(&log, &f).distance(Vec3::NEG_Z) < 1e-6);
        f.boarding
            .pan(log.walker, true, Vec2::new(-400., -100.), 0.02);
        let dir = Quat::from_euler(EulerRot::YXZ, 1.2, 0.3, 0.) * Vec3::NEG_Z;
        assert!(sight(&log, &f).distance(dir) < 1e-5);
        assert_eq!(log.walker.unwrap().yaw, log.ship.yaw);
    }

    #[test]
    fn only_an_actual_return_inside_the_approach_zone_has_a_margin() {
        assert_eq!(reserve(None, 15., 4., 8.), None);
        assert_eq!(reserve(Some(15.), 15., 4., 8.), None);
        assert_eq!(reserve(Some(6.), 15., 4., 8.), Some(2.));
        assert_eq!(reserve(Some(3.), 15., 4., 8.), Some(-1.));
        assert_eq!(reserve(Some(0.1), 15., 0., 0.), None);
        assert_eq!(reserve(Some(10.), 15., 1., 2.), None);
    }

    #[test]
    fn drift_vector_is_not_clamped_into_a_false_steering_target() {
        for (w, h, s) in [(640., 360., 0.62), (1280., 720., 1.), (2400., 960., 1.4)] {
            let view = Box2::from_min_max(Pos2::ZERO, egui::pos2(w, h));
            let target = view.center() - vec2(w * 0.25, 0.);
            let at = |v| reticle(view, 60., v, target, s, 16.);
            assert_eq!(at(Vec3::NEG_Z), Some(view.center()));
            assert!(at(Vec3::new(0.1, 0., -1.)).unwrap().x > view.center().x);
            for v in [Vec3::Z, Vec3::Y, Vec3::X, Vec3::ZERO, Vec3::NEG_Z * 0.05] {
                assert_eq!(at(v), None);
            }
            assert_eq!(reticle(view, 60., Vec3::NEG_Z, view.center(), s, 16.), None);
        }
    }
}
