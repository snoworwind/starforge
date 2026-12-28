//! A long lens on the exterior boom. Beyond the dolly stop, narrow the
//! field instead of moving the eye through an engine, a wing or the ground.
use super::*;

pub(super) const DOLLY_STOP: f32 = -0.44;
const LENS_STOP: f32 = DOLLY_STOP - 2.08;

#[derive(Default)]
pub(super) struct Lens {
    log_gain: f32,
    travel: f32,
    // Centred on the normal aim point, in tangent space. Only the optical
    // axis changes when panning, so terrain clearance remains valid.
    offset: Vec2,
}

impl Flight {
    pub(super) fn orbit(&mut self, motion: Vec2, wheel: f32, pan: bool, reset: bool) {
        let limit = if self.inspecting {
            LENS_STOP
        } else {
            DOLLY_STOP
        };
        if self.inspecting && reset {
            self.zoom = 0.;
            self.lens.offset = Vec2::ZERO;
            return;
        }
        self.zoom = (self.zoom - wheel * 0.11).clamp(limit, 0.55);
        let sensitivity = (-self.lens.log_gain).exp();
        if self.inspecting && pan {
            let offset = &mut self.lens.offset;
            *offset += motion * Vec2::new(-1., 1.) * (0.00125 * sensitivity);
            *offset = offset.clamp_length_max(1.);
        } else {
            self.boom.x -= motion.x * 0.004 * sensitivity;
            self.boom.y = (self.boom.y + motion.y * 0.003 * sensitivity).clamp(-1.12, 1.35);
        }
    }

    pub(super) fn settle_lens(&mut self, dt: f32) {
        if self.inspecting {
            self.lens.travel = (self.lens.travel + 4.5 * dt).min(1.);
        } else {
            self.zoom = self.zoom.max(DOLLY_STOP);
            self.lens.travel = (self.lens.travel - 3. * dt).max(0.);
            if self.lens.travel == 0. {
                self.lens.offset = Vec2::ZERO;
            }
        }
        let target = (DOLLY_STOP - self.zoom).max(0.);
        let gain = &mut self.lens.log_gain;
        *gain = gain.lerp(target, 1. - (-16. * dt).exp());
        if (*gain - target).abs() < 1e-5 {
            *gain = target;
        }
    }
}

impl Lens {
    pub(super) fn weight(&self) -> f32 {
        self.travel * self.travel * (3. - 2. * self.travel)
    }

    pub(super) fn frame(&self, mut camera: Transform, fov: f32) -> (Transform, f32) {
        if self.offset != Vec2::ZERO {
            let look = (self.offset * self.weight()).extend(-1.).normalize();
            camera.rotation *= Quat::from_rotation_arc(Vec3::NEG_Z, look);
        }
        if self.log_gain == 0. {
            return (camera, fov);
        }
        let half = (fov.to_radians() * 0.5).tan() * (-self.log_gain).exp();
        (camera, 2. * half.atan().to_degrees())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_optical_zoom_does_not_move_the_eye_or_rotate_the_ship() {
        let mut f = Flight {
            inspecting: true,
            zoom: DOLLY_STOP,
            ..default()
        };
        let p = Position::anchor(2);
        let pose = |f: &Flight| scene::camera_pose(p, Mode::Flight, f, None);
        f.settle_lens(1.);
        let (normal, _) = pose(&f);
        for _ in 0..90 {
            f.orbit(Vec2::ZERO, 1., false, false);
            f.settle_lens(1. / 60.);
        }
        let (close, fov) = pose(&f);
        assert_eq!(close.translation, normal.translation);
        assert!((5.6..5.9).contains(&fov));
        f.orbit(Vec2::splat(250.), 0., true, false);
        let (panned, _) = pose(&f);
        assert_eq!(panned.translation, normal.translation);
        assert_ne!(panned.rotation, close.rotation);
        assert_eq!(f.boom, Vec2::ZERO);
        f.orbit(Vec2::ZERO, 0., false, true);
        for _ in 0..60 {
            f.settle_lens(1. / 60.);
        }
        assert_eq!(f.zoom, 0.);
        assert_eq!(f.lens.offset, Vec2::ZERO);
        assert_eq!(pose(&f).1, 44.);
    }

    #[test]
    fn releasing_the_long_lens_opens_the_field_before_recentering() {
        for fps in [30., 60., 120.] {
            let mut f = Flight {
                inspecting: true,
                zoom: LENS_STOP,
                boom: Vec2::new(0., 0.235),
                ..default()
            };
            let p = Position::anchor(2);
            f.settle_lens(1.);
            let pose = |f: &Flight| scene::camera_pose(p, Mode::Flight, f, None);
            let (before, _) = pose(&f);
            f.inspecting = false;
            f.settle_lens(1. / fps);
            let (after, degrees) = pose(&f);
            let axis = Quat::from_euler(EulerRot::YXZ, p.yaw, p.pitch, 0.) * Vec3::new(0., 0., -3.);
            let old_axis = (after.rotation.inverse() * (axis - after.translation)).normalize();
            assert!(old_axis.y.abs() < 0.1 * degrees.to_radians());
            assert!(after.translation.distance(before.translation) < 0.4);
            f.settle_lens(1.);
            assert_eq!(f.lens.weight(), 0.);
            assert_eq!(pose(&f).1, 49.);
        }
    }

    #[test]
    fn the_ground_limited_boom_sweeps_continuously_during_liftoff() {
        let mut f = Flight {
            inspecting: true,
            zoom: LENS_STOP,
            boom: Vec2::new(0., -1.12),
            ..default()
        };
        f.settle_lens(1.);
        let mut p = Position::anchor(3);
        let site = terrain::Landing::at(p);
        let h = terrain::height(p.body, p.up);
        for pitch in [0., 0.45, 1.52] {
            p.pitch = pitch;
            let pose = |a: f64| {
                let mut p = p;
                p.altitude = h + a;
                scene::camera_pose(p, Mode::Flight, &f, Some(site)).0
            };
            let mut previous = pose(10.4);
            for i in 105..=1400 {
                let next = pose(f64::from(i) / 10.);
                let step = next.translation.distance(previous.translation);
                assert!(step < 1.1, "pitch {pitch}, step {i}, displacement {step}");
                assert!(next.forward().dot(*previous.forward()) > 0.9998);
                previous = next;
            }
        }
    }

    #[test]
    fn vertical_autopilot_keeps_the_current_focus_and_pan() {
        let from = sites::orbit(2, sites::CORSICA);
        let mut f = Flight {
            inspecting: true,
            zoom: LENS_STOP,
            ..default()
        };
        f.settle_lens(1.);
        f.orbit(Vec2::new(90., -120.), 0., true, false);
        let before = scene::camera_pose(from, Mode::Flight, &f, None);
        for course in [Course::Descent { from }, Course::Ascent { from }] {
            f.set_course(course);
            assert!(f.inspecting);
            assert_eq!(before, scene::camera_pose(from, Mode::Flight, &f, None));
        }
    }

    #[test]
    fn a_wide_orbit_sees_the_ship_over_intervening_ridges() {
        let mut f = Flight {
            inspecting: true,
            zoom: 0.55,
            ..default()
        };
        f.settle_lens(1.);
        for (body, index) in [(1, 0), (1, 1), (4, 2)] {
            let mut p = sites::orbit(body, index);
            p.yaw = 0.;
            p.pitch = 0.;
            let site = terrain::Landing::at(p);
            p.altitude = terrain::height(body, p.up) + f64::from(ships::GROUND_CLEARANCE);
            for az in (0..360).step_by(2) {
                f.boom = Vec2::new((az as f32).to_radians(), 0.235);
                let (cam, _) = scene::camera_pose(p, Mode::Landed, &f, Some(site));
                let target = -3. * Vec3::Z;
                for i in 1..50 {
                    let at = target.lerp(cam.translation, i as f32 / 50.);
                    let q = p.world() + p.frame() * at.as_dvec3();
                    let gap = q.length()
                        - p.radius()
                        - terrain::local_height(body, q.normalize(), Some(site));
                    assert!(gap > 0., "body {body}, azimuth {az}, along {i}, gap {gap}");
                }
            }
        }
    }

    #[test]
    fn terrain_clipping_cannot_force_the_eye_inside_a_parked_hull() {
        let mut f = Flight {
            inspecting: true,
            zoom: LENS_STOP,
            ..default()
        };
        f.settle_lens(1.);
        for body in 0..5 {
            let mut p = Position::anchor(body);
            let site = terrain::Landing::at(p);
            p.altitude = terrain::height(body, p.up) + f64::from(ships::GROUND_CLEARANCE);
            p.pitch = 0.;
            for az in 0..24 {
                for elevation in [-1.12, -0.88, -0.32, 0.13, 1.32] {
                    f.boom = Vec2::new(az as f32 * std::f32::consts::TAU / 24., elevation);
                    let (cam, _) = scene::camera_pose(p, Mode::Landed, &f, Some(site));
                    assert!(cam.translation.length() > 49.99 && cam.rotation.is_finite());
                    let up = (p.world() + p.frame() * cam.translation.as_dvec3()).normalize();
                    let floor = terrain::local_height(body, up, Some(site));
                    assert!(p.altitude + f64::from(cam.translation.y) - floor > 2.99);
                }
            }
        }
    }
}
