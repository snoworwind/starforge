//! The walker's boots stay parked in a clear aisle. Animate the eye in
//! ship space instead, even when the planetary tangent frame changes.
//! A checkpoint made while resting consequently resumes on solid flooring.
use super::*;
use std::f32::consts::FRAC_PI_2;

#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub(in crate::voyage) enum Place {
    Lower,
    Upper,
    Forward,
    Aft,
    Port,
    Starboard,
}
use Place::*;

impl Place {
    pub(in crate::voyage) fn label(self) -> &'static str {
        match self {
            Lower => "下铺",
            Upper => "上铺",
            Forward => "餐区前座",
            Aft => "餐区后座",
            Port => "导航副座",
            Starboard => "工程副座",
        }
    }

    pub(in crate::voyage) fn berth(self) -> bool {
        matches!(self, Lower | Upper)
    }

    fn duration(self) -> f32 {
        match self {
            Lower => 2.08,
            Upper => 2.82,
            Aft => 2.12,
            Port | Starboard => 1.12,
            _ => 1.65,
        }
    }

    pub(in crate::voyage) fn eye(self) -> Vec3 {
        match self {
            Lower => Vec3::new(-6.62, -1.77, -4.88),
            Upper => Vec3::new(-6.62, -0.643, -4.88),
            Forward => Vec3::new(-2.95, -1.31, 3.63),
            Aft => Vec3::new(-2.95, -1.31, 4.80),
            Port => Vec3::new(-2.418, 5.72, -18.10),
            Starboard => Vec3::new(2.418, 5.72, -18.10),
        }
    }

    // Reconstruct the camera path from the original aisle position. Only
    // the eye's position drives the rig. Looking around does not swivel
    // the wearer's hips or move the helmet off the pillow.
    pub(in crate::voyage) fn crew_pose(
        self,
        [x, y, z, yaw]: [f32; 4],
        phase: u8,
    ) -> (Vec3, Quat, f32) {
        let t = f32::from(phase) / 255.;
        let posture = Posture {
            place: self,
            phase: t,
            leaving: false,
            gaze: Vec2::ZERO,
            start: Vec3::new(x, y + EYE, z),
            yaw,
            pitch: 0.,
        };
        let eye = posture.view().0.translation;
        let span = |a, b| smooth((t - a) / (b - a));
        let turn = |target: f32, weight: f32| {
            let arc = (target - yaw + PI).rem_euclid(TAU) - PI;
            Quat::from_rotation_y(yaw + arc * weight)
        };
        if self.berth() {
            // Crouch at the lower opening. Roll onto the mattress with
            // the boots still in the aisle, then swing them in past the
            // footboard as the helmet slides back onto the pillow.
            let recline = span(if self == Upper { 0.47 } else { 0.34 }, 0.82);
            let pivot = span(0.68, 0.99);
            let rotation = turn(PI + 1.02, span(0., 0.52))
                * Quat::from_rotation_y(-1.02 * pivot)
                * Quat::from_rotation_x(FRAC_PI_2 * recline);
            let helmet = eye - Vec3::Y * (0.075 * recline);
            let axis = rotation * Vec3::Y;
            let height = EYE.lerp(1.66, recline);
            // Keep the boots planted until the torso has tilted far
            // enough to straighten the knees without crossing the floor.
            let drop = (height - (helmet.y - TRANSFER) / axis.y.max(0.1)).max(0.);
            let point = helmet - axis * (height - drop);
            (point, rotation, drop)
        } else {
            let mess = matches!(self, Forward | Aft);
            let (heading, floor, depth) = if mess {
                (FRAC_PI_2, TRANSFER, 0.25)
            } else {
                (0., BRIDGE, 0.47)
            };
            let sit = span(if mess { 0.60 } else { 0.66 }, 1.);
            let mut point = eye.with_y(y.lerp(floor, sit));
            if mess {
                point.x -= 0.06 * sit;
            }
            (point, turn(heading, span(0., 0.90)), depth * sit)
        }
    }

    // A ray into another room, through the mess table, or past the
    // separating bulkhead cannot pull the player out of their aisle.
    pub(in crate::voyage) fn approach(self, feet: Vec3) -> bool {
        match self {
            Port | Starboard => {
                Deck::at(feet) == Deck::Bridge
                    && feet.z < -15.60
                    && (feet.x - self.eye().x).abs() < 1.80
            }
            Lower | Upper => {
                Deck::at(feet) == Deck::Passage
                    && (-5.6..-3.65).contains(&feet.x)
                    && (-6.15..-2.95).contains(&feet.z)
            }
            Forward | Aft => {
                Deck::at(feet) == Deck::Passage
                    && (-5.28..-2.).contains(&feet.x)
                    && (1.02..2.7).contains(&feet.z)
            }
        }
    }

    fn hit(self, origin: Vec3, dir: Vec3) -> Option<f32> {
        let eye = self.eye();
        // Fit the two mess seats separately at cushion and back height,
        // so the rear seat can be selected above the front cushion.
        let slab = |centre: Vec3, extent: Vec3| {
            let mut near = 0_f32;
            let mut far = 3.15_f32;
            let delta = centre - origin;
            for k in 0..3 {
                if dir[k].abs() < 1e-6 {
                    if delta[k].abs() > extent[k] {
                        return None;
                    }
                    continue;
                }
                let a = (delta[k] - extent[k]) / dir[k];
                let b = (delta[k] + extent[k]) / dir[k];
                near = near.max(a.min(b));
                far = far.min(a.max(b));
            }
            (far >= near).then_some(near)
        };
        match self {
            Lower | Upper => {
                // Aim through either opening, or use the ladder mounted
                // at the foot of the beds to climb to the top bunk.
                let y = if self == Upper { -0.66 } else { -1.80 };
                let opening = slab(Vec3::new(-6.06, y, -4.48), Vec3::new(0.04, 0.55, 0.67));
                if self == Lower {
                    return opening;
                }
                let ladder = slab(Vec3::new(-6.01, -1.45, -3.60), Vec3::new(0.05, 0.95, 0.19));
                opening.into_iter().chain(ladder).min_by(f32::total_cmp)
            }
            Forward | Aft => {
                let cushion = slab(Vec3::new(-2.94, -2.10, eye.z), Vec3::new(0.44, 0.19, 0.50));
                let back = slab(Vec3::new(-2.57, -1.62, eye.z), Vec3::new(0.15, 0.46, 0.50));
                cushion.into_iter().chain(back).min_by(f32::total_cmp)
            }
            Port | Starboard => slab(Vec3::new(eye.x, 5.28, -17.84), Vec3::new(0.455, 0.45, 0.53)),
        }
    }
}

pub(in crate::voyage) fn aim_ray(log: &Journal, origin: Vec3, dir: Vec3) -> Option<Place> {
    let feet = local(log.ship, log.walker?);
    let dir = dir.try_normalize()?;
    [Lower, Upper, Forward, Aft, Port, Starboard]
        .into_iter()
        .filter(|place| place.approach(feet))
        .filter_map(|place| Some((place, place.hit(origin, dir)?)))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(place, _)| place)
}

#[cfg(test)]
pub(in crate::voyage) fn aim(log: &Journal) -> Option<Place> {
    aim_offset(log, Vec2::ZERO)
}

pub(super) fn aim_offset(log: &Journal, gaze: Vec2) -> Option<Place> {
    let mut p = log.walker?;
    p.yaw += gaze.x;
    p.pitch = (p.pitch + gaze.y).clamp(-1.535, 1.535);
    let origin = local(log.ship, p) + Vec3::Y * EYE;
    let head = Quat::from_euler(EulerRot::YXZ, p.yaw - log.ship.yaw, p.pitch, 0.);
    aim_ray(log, origin, head * Vec3::NEG_Z)
}

#[derive(Clone, Copy)]
pub(super) struct Posture {
    place: Place,
    phase: f32,
    leaving: bool,
    gaze: Vec2,
    // Cache the initial pose once. Re-evaluating which side to pass a
    // chair on can flip the path at astronomical coordinate precision.
    start: Vec3,
    yaw: f32,
    pitch: f32,
}

impl Boarding {
    pub(in crate::voyage) fn place(&self) -> Option<Place> {
        self.posture.map(|p| p.place)
    }

    // Reuse the exact start for every sample. Rounding a carried walker's
    // position across a chair centreline could flip the approach midway.
    pub(in crate::voyage) fn posture_anchor(&self) -> Option<[f32; 4]> {
        let p = self.posture?;
        Some([p.start.x, p.start.y - EYE, p.start.z, p.yaw.rem_euclid(TAU)])
    }

    pub(in crate::voyage) fn posture_motion(&self) -> Option<(Place, u8)> {
        let p = self.posture?;
        (!self.settled()).then_some((p.place, (p.phase * 255.).round() as u8))
    }

    pub(in crate::voyage) fn seated_view(&self) -> Option<(Vec2, Vec2)> {
        let (eye, _) = self.posture?.panned(self.gaze);
        Some((eye.translation.xz(), eye.forward().xz().normalize_or_zero()))
    }

    pub(in crate::voyage) fn settled(&self) -> bool {
        self.posture.is_some_and(|p| !p.leaving && p.phase >= 1.)
    }

    pub(in crate::voyage) fn copilot(&self) -> bool {
        self.settled() && matches!(self.place(), Some(Port | Starboard))
    }
}

impl Posture {
    pub(super) fn hints(self) -> (&'static str, &'static str) {
        if self.leaving {
            ("正在起身", self.place.label())
        } else if self.phase < 1. {
            (
                match self.place {
                    Lower => "正在躺下",
                    Upper => "正在攀梯",
                    _ => "正在入座",
                },
                "E   返回过道",
            )
        } else if self.place.berth() {
            ("E   起身   /   R   休整", "移动鼠标环视")
        } else {
            ("E   起身", "移动鼠标环视")
        }
    }

    // Keep every intermediate eye clear of the frame of the berth, table
    // edges and seat shells. Reverse this exact path on standing up.
    pub(super) fn view(self) -> (Transform, f32) {
        let start = self.start;
        let t = self.phase;
        let span = |a, b| smooth((t - a) / (b - a));
        let end = self.place.eye();
        let mut at;
        let mut lean = 0.;
        let (heading, elevation, roll, fov) = match self.place {
            Lower | Upper => {
                let upper = self.place == Upper;
                at = start.lerp(Vec3::new(-5.35, -1.16, -4.20), span(0., 0.28));
                if upper {
                    // Reach for the rail, then pull up in two steps before
                    // leaning through the aperture under the reading light.
                    let first = span(0.20, 0.43);
                    let second = span(0.39, 0.60);
                    at.y += 0.35 * first + 0.32 * second;
                    at.x -= 0.13 * first - 0.075 * second;
                    at.z += 0.1 * first - 0.10 * second;
                } else {
                    at.y -= 0.48 * span(0.21, 0.50);
                }
                let enter = if upper { 0.53 } else { 0.43 };
                at.x = at.x.lerp(end.x, span(enter, 0.84));
                at.z = at.z.lerp(end.z, span(0.64, 1.));
                at.y = at.y.lerp(end.y, span(0.72, 1.));
                lean = if upper {
                    0.19 * (span(0.05, 0.26) - span(0.27, 0.55))
                } else {
                    -0.18 * (span(0.06, 0.26) - span(0.36, 0.65))
                };
                (-2.22, 0.27, -0.19, 77.)
            }
            Forward | Aft => {
                // Approach via the aisle under the near edge of the table;
                // neither head nor view passes through the first chair.
                at = start.lerp(Vec3::new(-3.48, -1.14, 2.6), span(0., 0.37));
                at.z = at.z.lerp(end.z, span(0.26, 0.82));
                at.x = at.x.lerp(end.x, span(0.69, 0.96));
                at.y = at.y.lerp(end.y, span(0.60, 1.));
                (FRAC_PI_2, -0.20, 0., 75.)
            }
            Port | Starboard => {
                let side = if start.x < end.x { -1. } else { 1. };
                at = start;
                at.x = at.x.lerp(
                    end.x + side * (start.x - end.x).abs().max(0.86),
                    span(0., 0.30),
                );
                at.z = at.z.lerp(end.z, span(0.20, 0.66));
                at.x = at.x.lerp(end.x, span(0.54, 0.96));
                at.y = at.y.lerp(end.y, span(0.66, 1.));
                (0., -0.09, 0., 82.)
            }
        };
        let turn = (heading - self.yaw + PI).rem_euclid(TAU) - PI;
        let ease = span(0., 0.96);
        let gaze = self.gaze * span(0.12, 0.90);
        let rotation = Quat::from_euler(
            EulerRot::YXZ,
            self.yaw + turn * ease + gaze.x,
            (self.pitch.lerp(elevation, ease) + lean + gaze.y).clamp(-1.51, 1.48),
            roll * span(0.55, 1.),
        );
        (
            Transform::from_translation(at).with_rotation(rotation),
            73_f32.lerp(fov, ease),
        )
    }

    fn panned(self, gaze: Vec2) -> (Transform, f32) {
        let (mut head, fov) = self.view();
        if gaze != Vec2::ZERO {
            let (yaw, pitch, roll) = head.rotation.to_euler(EulerRot::YXZ);
            head.rotation = Quat::from_euler(
                EulerRot::YXZ,
                yaw + gaze.x,
                (pitch + gaze.y).clamp(-1.535, 1.535),
                roll,
            );
        }
        (head, fov)
    }

    pub(super) fn camera(self, log: &Journal, f: &Flight) -> (Transform, f32) {
        let ship = log.ship;
        let (head, fov) = self.panned(f.boarding.gaze);
        let origin = log.eye();
        let spin = Quat::from_mat3(&(origin.frame().transpose() * ship.frame()).as_mat3());
        let rotation = spin * scene::hull_rotation(ship, log.mode, f);
        let hull = Transform::from_translation(origin.offset(ship.world()).as_vec3())
            .with_rotation(rotation);
        (hull.mul_transform(head), fov)
    }
}

pub(super) fn update(
    log: &Journal,
    f: &mut Flight,
    trigger: bool,
    clicked: Option<Place>,
    mouse: Vec2,
    dt: f32,
) -> bool {
    if let Some(mut posture) = f.boarding.posture {
        // A teammate may finish taking this place while we are still
        // approaching it. Retrace our path instead of clipping into them.
        if !posture.leaving
            && (f.crew.yield_seat
                || (posture.phase < 1. && f.crew.occupied.contains(&posture.place)))
        {
            posture.leaving = true;
            f.notify("队友已先到位   ·   正在返回过道");
        }
        if trigger || clicked.is_some() {
            posture.leaving = true;
        }
        if !posture.leaving {
            f.mouse += mouse.clamp_length_max(500.) * 0.0023;
            let step = f.mouse * (1. - (-31. * dt).exp());
            f.mouse -= step;
            posture.gaze =
                (posture.gaze - step).clamp(Vec2::new(-1.83, -1.16), Vec2::new(1.83, 1.24));
        }
        let delta = dt / posture.place.duration();
        if posture.leaving {
            posture.phase = (posture.phase - delta).max(0.);
        } else {
            posture.phase = (posture.phase + delta).min(1.);
        }
        f.boarding.posture = Some(posture);
        if posture.leaving && posture.phase <= 0. {
            f.boarding.posture = None;
            f.mouse = Vec2::ZERO;
        }
        return true;
    }
    let Some(place) = clicked.or_else(|| {
        if trigger {
            aim_offset(log, f.boarding.gaze)
        } else {
            None
        }
    }) else {
        return false;
    };
    let Some(p) = log.walker else { return false };
    let feet = local(log.ship, p);
    if !place.approach(feet) {
        return false;
    }
    if f.crew.occupied.contains(&place) {
        f.notify(if place.berth() {
            "队友正在使用这个铺位"
        } else {
            "这个座位已有队友就座"
        });
        return true;
    }
    f.boarding.posture = Some(Posture {
        place,
        phase: 0.,
        leaving: false,
        gaze: Vec2::ZERO,
        start: feet + Vec3::Y * EYE,
        yaw: p.yaw - log.ship.yaw,
        pitch: p.pitch,
    });
    f.boarding.velocity = Vec3::ZERO;
    f.boarding.helmet = default();
    f.boarding.held = 0.;
    f.boarding.pending = None;
    f.mouse = Vec2::ZERO;
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn face(which: Place) -> Journal {
        let mut log = Journal::new(2);
        log.ship.yaw = 1.12;
        let eye = which.eye();
        let (feet, target) = match which {
            Lower | Upper => (
                Vec3::new(-4.81, TRANSFER, -4.31),
                Vec3::new(-6.06, eye.y, -4.34),
            ),
            Forward | Aft => (
                Vec3::new(-3.22, TRANSFER, 2.41),
                Vec3::new(-2.99, -2.10, eye.z),
            ),
            Port | Starboard => (
                Vec3::new(eye.x, BRIDGE, -16.36),
                Vec3::new(eye.x, 5.50, -17.84),
            ),
        };
        let origin = feet + Vec3::Y * EYE;
        let aim_at = target - origin;
        let mut p = log.ship;
        p.yaw += (-aim_at.x).atan2(-aim_at.z);
        p.pitch = aim_at.y.atan2(aim_at.xz().length());
        place(log.ship, &mut p, feet.xz(), feet.y);
        log.walker = Some(p);
        assert!(log.valid());
        assert_eq!(aim_ray(&log, origin, aim_at), Some(which));
        assert_eq!(aim(&log), Some(which));
        log
    }

    #[test]
    fn seated_free_look_reverses_at_the_real_head_stop() {
        let log = face(Starboard);
        let mut f = Flight::default();
        let dt = 1. / 60.;
        assert!(update(&log, &mut f, true, None, Vec2::ZERO, dt));
        for _ in 0..180 {
            update(&log, &mut f, false, None, Vec2::ZERO, dt);
        }
        let posture = f.boarding.posture.as_mut().unwrap();
        posture.gaze.y = 1.15;
        let seat = *posture;
        f.boarding.pan(log.walker, true, Vec2::new(210., -700.), dt);
        let pitch = |b: &Boarding| seat.panned(b.gaze).0.rotation.to_euler(EulerRot::YXZ).1;
        assert!((pitch(&f.boarding) - 1.535).abs() < 0.0001);
        f.boarding.pan(log.walker, true, Vec2::new(0., 100.), dt);
        assert!((pitch(&f.boarding) - 1.235).abs() < 0.0001);
        let heading = f.boarding.seated_view().unwrap().1;
        assert!(heading.dot(seat.panned(f.boarding.gaze).0.forward().xz().normalize()) > 0.9999);
    }

    #[test]
    fn six_reversible_routes_keep_the_driver_and_deck_independent() {
        for which in [Lower, Upper, Forward, Aft, Port, Starboard] {
            let mut log = face(which);
            let mut f = Flight::default();
            let dt = 1. / 60.;
            let by_key = which.berth();
            let click = (!by_key).then_some(which);
            let initial = local(log.ship, log.walker.unwrap());
            assert!(update(&log, &mut f, by_key, click, Vec2::ZERO, dt));
            assert_eq!(f.boarding.place(), Some(which));
            let mut last = initial + Vec3::Y * EYE;
            for _ in 0..180 {
                assert!(update(&log, &mut f, false, None, Vec2::ZERO, dt));
                let (view, _) = f.boarding.posture.unwrap().view();
                let eye = view.translation;
                assert!(view.rotation.is_finite());
                assert!(eye.distance(last) < 0.10);
                if which.berth() && eye.x < -5.94 {
                    let base = which.eye().y;
                    assert!((base - 0.01..base + 0.21).contains(&eye.y));
                    assert!((-5.0..-3.89).contains(&eye.z));
                }
                last = eye;
            }
            assert!(f.boarding.settled());
            assert_eq!(f.boarding.copilot(), matches!(which, Port | Starboard));
            assert!(last.distance(which.eye()) < 0.001);
            assert!(log.valid());

            let before = log.ship;
            log.ship = Position::anchor(6);
            f.bank = 0.21;
            carry(&mut log, &mut f, before);
            let hull = Quat::from_euler(EulerRot::YXZ, log.ship.yaw, log.ship.pitch, f.bank);
            let (cam, _) = camera(&log, &f, Transform::IDENTITY, 49.);
            assert!((hull.inverse() * cam.translation).distance(which.eye()) < 0.001);
            update(&log, &mut f, false, None, Vec2::new(43., 14.), dt);
            let (pan, _) = camera(&log, &f, Transform::IDENTITY, 49.);
            assert!(cam.rotation.angle_between(pan.rotation) > 0.01);
            assert_eq!(pan.translation, cam.translation);
            assert!(log.valid());

            let before = log.ship;
            log.ship = Position::anchor(4);
            f.bank = 0.;
            land(&mut log);
            carry(&mut log, &mut f, before);
            let (cam, _) = camera(&log, &f, Transform::IDENTITY, 49.);
            let head = global(log.ship, which.eye().xz(), which.eye().y);
            assert!(cam.translation.distance(log.eye().offset(head).as_vec3()) < 0.001);
            assert!(log.valid());
            assert!(update(&log, &mut f, true, None, Vec2::ZERO, dt));
            for _ in 0..180 {
                update(&log, &mut f, false, None, Vec2::ZERO, dt);
            }
            assert!(f.boarding.place().is_none());
            assert!(!f.boarding.copilot());
            assert!(initial.distance(local(log.ship, log.walker.unwrap())) < 0.001);
        }
    }

    #[test]
    fn only_settled_poses_claim_a_place_on_the_wire() {
        let mut pass = Passport::preview("earth", false);
        for place in [Lower, Upper, Forward, Aft, Port, Starboard] {
            pass.log = face(place);
            let mut f = Flight::default();
            f.crew.open = true;
            let sample = |f: &Flight| crate::voyage::crew::advertise(f, &pass);
            let dt = place.duration() * 0.25;
            update(&pass.log, &mut f, true, None, Vec2::ZERO, dt);
            let start = sample(&f);
            assert_eq!(start.motion, Some((place, 0)));
            for (exit, phase) in [(false, 64), (false, 128), (true, 64), (false, 0)] {
                update(&pass.log, &mut f, exit, None, Vec2::ZERO, dt);
                let c = sample(&f);
                assert!(c.valid());
                assert_eq!(c.motion, (phase > 0).then_some((place, phase)));
                assert_eq!(c.rest, None);
                assert_eq!(c.controls, [0; 5]);
            }
            update(&pass.log, &mut f, true, None, Vec2::ZERO, dt);
            update(&pass.log, &mut f, false, None, Vec2::ZERO, place.duration());
            assert_eq!(sample(&f).rest, Some(place));
            assert_eq!(sample(&f).motion, None);
            update(&pass.log, &mut f, true, None, Vec2::ZERO, dt);
            let leaving = sample(&f);
            assert_eq!(leaving.rest, None);
            assert_eq!(leaving.motion, Some((place, 191)));
            assert_eq!(leaving.local, start.local);
        }
    }

    #[test]
    fn occupied_places_block_both_mouse_and_keyboard() {
        for place in [Port, Starboard, Aft, Forward, Lower, Upper] {
            let log = face(place);
            let mut f = Flight::default();
            f.crew.occupied.push(place);
            for click in [None, Some(place)] {
                assert!(update(
                    &log,
                    &mut f,
                    click.is_none(),
                    click,
                    Vec2::ZERO,
                    0.01
                ));
                assert_eq!(f.boarding.place(), None);
            }
            f.crew.occupied.clear();
            assert!(update(&log, &mut f, true, None, Vec2::ZERO, 0.01));
            assert!(!f.boarding.copilot());
            assert_eq!(f.boarding.place(), Some(place));
            f.crew.occupied.push(place);
            assert!(update(&log, &mut f, false, None, Vec2::ZERO, 0.03));
            assert_eq!(f.boarding.place(), None);
        }
    }

    #[test]
    fn the_rest_console_and_ladder_are_distinct_targets() {
        let mut log = face(Upper);
        let p = log.walker.as_mut().unwrap();
        place(log.ship, p, Vec2::new(-5.4, -3.), TRANSFER);
        p.yaw = log.ship.yaw + FRAC_PI_2;
        p.pitch = -0.22;
        assert_eq!(aim(&log), None);
        let origin = local(log.ship, log.walker.unwrap()) + Vec3::Y * EYE;
        let ladder = Vec3::new(-6., -1.64, -3.60);
        assert_eq!(aim_ray(&log, origin, ladder - origin), Some(Upper));
        let mut f = Flight::default();
        assert!(!update(&log, &mut f, false, Some(Port), Vec2::ZERO, 0.1));
    }
}
