//! Local motion cues, sampled from the completed movement step. Neither
//! view angles nor camera shake are written back to a navigation frame.
use super::*;

#[derive(Default)]
pub(super) struct Helmet {
    // One turn per pair of steps. Never rescale the completed part of
    // a cycle when accelerating, climbing or changing decks.
    phase: f32,
    tracking: bool,
    sway: f32,
    sprint: f32,
    compression: f32,
    rate: f32,
    load: Vec3,
    soil: Option<(Position, Vec2)>,
    gradient: Vec2,
}

impl Helmet {
    fn settle(&mut self, impact: f32, dt: f32) {
        // Exact critically damped response. Limit repeated small drops
        // to the same displacement as a hard landing.
        const W: f32 = 16.;
        let drive = (self.rate + W * self.compression + impact * 0.043 * W * std::f32::consts::E)
            .clamp(0., 0.043 * W * std::f32::consts::E);
        let d = (-dt * W).exp();
        self.compression = ((self.compression + dt * drive) * d).min(0.043);
        self.rate = drive * d - W * self.compression;
    }

    fn advance(&mut self, distance: f32, turn: f32, climb: f32, flying: bool, dt: f32) -> bool {
        self.tracking = true;
        let speed = if flying { 0. } else { distance / dt };
        self.sway += (smooth(speed / 2.1) - self.sway) * (1. - (-16. * dt).exp());
        self.sprint += (smooth((speed - 2.6) / 3.6) - self.sprint) * (1. - (-8. * dt).exp());
        if flying {
            return false;
        }
        let travel = distance.max(turn.abs() * 0.25);
        let old = self.phase;
        self.phase += (travel / suit::stride(speed, climb)).min(2.4 * dt);
        let contact = (self.phase * 2.).floor() != (old * 2.).floor();
        self.phase = self.phase.fract();
        contact && travel > 0.12 * dt
    }

    pub(super) fn rest(&mut self, dt: f32) {
        if dt > 0. {
            self.advance(0., 0., 0., false, dt);
            self.settle(0., dt);
        }
    }

    pub(super) fn lens(&self, chase: f32, fraction: f32) -> f32 {
        let sprint = 2.35 * self.sprint;
        (73. + sprint).lerp(chase + 0.5 * sprint, fraction)
    }

    pub(super) fn view(&self) -> (f32, f32, f32) {
        let a = self.phase * TAU;
        let (side, roll) = a.sin_cos();
        // Support alternates left/right; the head dips just after each
        // contact. Both halves meet with a continuous first derivative.
        let up = -(2. * a - 0.51).cos() * (0.010 + 0.003 * self.sprint);
        (
            up * self.sway - self.compression,
            -0.007 * side * self.sway,
            0.0045 * roll * self.sway,
        )
    }

    pub(super) fn accelerate(&mut self, impulse: Vec3, dt: f32) {
        // Integrate at the EVA solver rate, in ship space. A steady
        // coast carries no apparent weight regardless of its speed.
        let demand = (impulse / dt).clamp_length_max(9.);
        self.load += (demand - self.load) * (1. - (-10. * dt).exp());
    }

    pub(super) fn roll(&self, head: Quat) -> f32 {
        -self.load.dot(head * Vec3::X) * 0.00085
    }
}

// A foot-length baseline damps sub-grain height variation. Retain the
// estimate in the tangent frame, not the camera frame, while stationary.
fn ground_gradient(p: Position) -> Vec2 {
    const HALF: f64 = 0.16;
    let probe = |axis: DVec3| {
        let mut q = p;
        q.advance(axis * HALF);
        terrain::height(p.body, q.up)
    };
    let derivative = |axis| ((probe(axis) - probe(-axis)) / (2. * HALF)) as f32;
    Vec2::new(derivative(DVec3::X), derivative(DVec3::Z))
}

impl Boarding {
    pub(in crate::voyage) fn foot_slope(&self) -> Vec2 {
        self.helmet.gradient
    }

    fn update_support(&mut self, log: &Journal, p: Position) {
        let h = &mut self.helmet;
        h.gradient = Vec2::ZERO;
        if self.jump_height > 0. || log.mode != Mode::Walk {
            return;
        }
        let deck = local(log.ship, p);
        if Deck::at(deck) != Deck::Ground {
            return;
        }
        let field = smooth(platform_edge(deck.xz()) / 0.31);
        let plate = if field < 1. {
            let normal = (p.frame().transpose() * axes(log.ship).y_axis).as_vec3();
            -normal.xz() / normal.y.max(0.2)
        } else {
            Vec2::ZERO
        };
        let slope = if field == 0. {
            plate
        } else if let Some(rock) = self.path.slope(p) {
            rock
        } else {
            if h.soil.is_none_or(|(q, _)| {
                q.body != p.body || q.world().distance_squared(p.world()) > 0.08 * 0.08
            }) {
                h.soil = Some((p, ground_gradient(p)));
            }
            h.soil.unwrap().1
        };
        let local = plate.lerp(slope, field).clamp_length_max(1.24);
        h.gradient = (Quat::from_rotation_y(-p.yaw) * Vec3::new(local.x, 0., local.y)).xz();
    }

    pub(in crate::voyage) fn gait_phase(&self) -> Option<f32> {
        self.helmet.tracking.then_some(self.helmet.phase)
    }
}

/// Cue the boots only after collision resolution. Pressing against a wall
/// may request a full sprint but cannot produce a treadmill of steps.
pub(in crate::voyage) fn on_foot(
    log: &mut Journal,
    f: &mut Flight,
    keys: &ButtonInput<KeyCode>,
    mouse: Vec2,
    dt: f32,
    commands: &mut Commands,
    sfx: &Sfx,
) {
    let Some(start) = log.walker else { return };
    if dt <= 0. || !dt.is_finite() {
        return;
    }
    let airborne = f.boarding.jump_height > 0.;
    let vy = f.boarding.velocity.y;
    walk(log, f, keys, mouse, dt);
    let Some(end) = log.walker else { return };
    let b = &mut f.boarding;
    let flying = b.jump_height > 0.;
    let delta = start.offset(end.world());
    b.update_support(log, end);
    // Animation projects both feet onto the support plane separately.
    // Its stride and this shared clock measure horizontal travel.
    let distance = delta.xz().length() as f32;
    let turn = (end.yaw - start.yaw + PI).rem_euclid(TAU) - PI;
    let step = b
        .helmet
        .advance(distance, turn, b.climb, airborne || flying, dt);
    let impact = if airborne && !flying {
        smooth((-vy + BODIES[end.body].gravity as f32 * 0.5 * dt) / 4.4)
    } else {
        0.
    };
    b.helmet.settle(impact, dt);
    let (volume, pitch) = if airborne != flying {
        if airborne {
            (0.18 + 0.19 * impact, 0.91 - 0.2 * impact)
        } else {
            (0.18, 1.04)
        }
    } else if step {
        let surface = if inside(log) { 1.19 } else { 0.97 };
        let weight = b.helmet.sway + 0.4 * b.helmet.sprint;
        (
            0.085 + 0.14 * weight,
            surface + if b.helmet.phase < 0.5 { 0.035 } else { -0.035 },
        )
    } else {
        return;
    };
    play(commands, sfx.step.clone(), volume, Some(pitch));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boots_use_signed_support_in_the_suit_frame_even_during_free_look() {
        let mut log = Journal::new(3);
        land(&mut log);
        let mut p = log.ship;
        p.advance(-DVec3::Z * 90.);
        p.altitude = terrain::height(p.body, p.up);
        log.mode = Mode::Walk;
        for grade in [-1., -0.5, 0.5, 1.] {
            let mut b = Boarding {
                path: terrain::Footpath::ramp_for_test(p, 3., grade),
                gaze: Vec2::new(-1.26, 0.45),
                ..Default::default()
            };
            for i in 0..32 {
                p.yaw = TAU * i as f32 / 32.;
                log.walker = Some(p);
                b.update_support(&log, p);
                let slope = b.foot_slope();
                let world = Quat::from_rotation_y(p.yaw) * Vec3::new(slope.x, 0., slope.y);
                assert!(world.distance(Vec3::X * grade) < 1e-4, "{grade} {world}");
            }
            b.jump_height = 0.01;
            b.update_support(&log, p);
            assert_eq!(b.foot_slope(), Vec2::ZERO);
        }
    }

    #[test]
    fn sprint_lens_is_continuous_when_the_camera_clears_an_obstruction() {
        let h = Helmet {
            sprint: 1.,
            ..default()
        };
        for chase in [52., 60., 76.] {
            assert!((h.lens(chase, 0.999) - h.lens(chase, 1.)).abs() < 0.03);
            assert!((h.lens(chase, 1.) - chase - 1.175).abs() < 1e-5);
        }
    }

    #[test]
    fn alternating_steps_have_no_snap_at_contact_or_wrap() {
        for phase in [0.5, 1.] {
            let mut h = Helmet {
                phase: phase - 1e-5,
                sway: 1.,
                sprint: 1.,
                ..default()
            };
            let before = h.view();
            h.phase = (phase + 1e-5).fract();
            let after = h.view();
            assert!((before.0 - after.0).abs() < 1e-5);
            assert!((before.1 - after.1).abs() < 1e-5);
            assert!((before.2 - after.2).abs() < 1e-5);
        }
    }

    #[test]
    fn contact_count_tracks_actual_displacement_across_frame_rates() {
        for speed in [0.8, 2.1, 3.45, 6.2] {
            for hz in [10, 30, 60, 120, 144] {
                let mut h = Helmet::default();
                let dt = 1. / hz as f32;
                let n = (0..7 * hz)
                    .filter(|_| h.advance(speed * dt, 0., 0., false, dt))
                    .count();
                let cycles = 7. * (speed / suit::stride(speed, 0.)).min(2.4);
                assert!((2. * cycles - n as f32).abs() < 1.001);
                let stopped = h.phase;
                for _ in 0..hz {
                    assert!(!h.advance(0., 0., 0., false, dt));
                    assert!(!h.advance(speed * dt, 0., 0., true, dt));
                }
                assert_eq!(h.phase, stopped);
                assert!(h.sway < 1e-5 && h.sprint < 1e-5);
            }
        }
    }

    #[test]
    fn landing_response_has_the_same_envelope_and_cannot_pump() {
        for hz in [10, 30, 60, 120, 144] {
            let mut h = Helmet::default();
            let dt = 1. / hz as f32;
            for i in 0..hz {
                h.settle(f32::from(i == 0), dt);
                let t = (i + 1) as f32 * dt;
                let expected = 0.043 * 16. * t * (1. - 16. * t).exp();
                assert!((h.compression - expected).abs() < 1e-6);
            }
            for _ in 0..hz {
                h.settle(1., dt);
                assert!((0. ..=0.043).contains(&h.compression));
            }
            for _ in 0..hz * 2 {
                h.settle(0., dt);
            }
            assert!(h.compression < 1e-6);
        }
    }

    #[test]
    fn acceleration_roll_leaves_the_reticle_and_coasting_attitude_alone() {
        let dt = 1. / 120.;
        let mut h = Helmet::default();
        for _ in 0..240 {
            h.accelerate(Vec3::X * 11. * dt, dt);
        }
        let bank = h.roll(Quat::IDENTITY);
        assert!((-0.008..-0.007).contains(&bank));
        assert!((bank + h.roll(Quat::from_rotation_y(PI))).abs() < 1e-6);
        assert!(h.roll(Quat::from_rotation_y(PI * 0.5)).abs() < 1e-6);
        for i in 0..180 {
            let head = Quat::from_euler(EulerRot::YXZ, i as f32 * 0.021, -0.42, 0.);
            let eye = head * Quat::from_rotation_z(h.roll(head));
            assert!((eye * Vec3::NEG_Z).distance(head * Vec3::NEG_Z) < 1e-6);
        }
        for _ in 0..240 {
            h.accelerate(Vec3::ZERO, dt);
        }
        assert!(h.roll(Quat::IDENTITY).abs() < 1e-6);
    }
}
