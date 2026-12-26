//! Cockpit-style pointer capture and picking on the physical crew deck.
//! Compute the ray in the very same moving frame as the first-person eye.
use super::*;
use boarding::Place;
use rooms::Station;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Hit {
    Panel(Station, Option<usize>),
    Furniture(Place),
    Lift,
    Pilot,
}

#[derive(Default)]
pub(super) struct Pointer {
    pub active: bool,
    pub hover: Option<Hit>,
    pub cursor: Vec2,
    pub flash: Option<(Hit, f32)>,
    latched: bool,
    alt_blocked: bool,
    regrab: u8,
    hold: Option<Hit>,
}

impl Pointer {
    pub fn blocks_look(&self) -> bool {
        self.active || self.regrab > 0
    }

    pub fn cancel(&mut self, alt: bool) {
        *self = Self {
            alt_blocked: alt,
            regrab: if self.active {
                3
            } else {
                self.regrab.saturating_sub(1)
            },
            ..default()
        };
    }

    pub fn update(&mut self, alt: bool, latch: bool, dt: f32) {
        self.alt_blocked &= alt;
        self.latched ^= latch;
        let next = self.latched || (alt && !self.alt_blocked);
        self.regrab = if self.active && !next {
            3
        } else {
            self.regrab.saturating_sub(1)
        };
        if next != self.active {
            self.hold = None;
        }
        self.active = next;
        self.flash = self
            .flash
            .and_then(|(hit, t)| (t > dt).then_some((hit, t - dt)));
    }

    pub fn press(&mut self, buttons: Option<&ButtonInput<MouseButton>>) -> Option<Hit> {
        let left = MouseButton::Left;
        let Some(buttons) = buttons else {
            self.hold = None;
            return None;
        };
        if self.regrab > 0 || self.hover != self.hold || !buttons.pressed(left) {
            self.hold = None;
        }
        if self.regrab == 0 && buttons.just_pressed(left) {
            let hit = self.hover?;
            self.flash = Some((hit, 0.18));
            if matches!(hit, Hit::Lift | Hit::Pilot) {
                self.hold = Some(hit);
            }
            return Some(hit);
        }
        self.hold
    }
}

fn face(origin: Vec3, dir: Vec3, p: Vec3, normal: Vec3) -> Option<Vec2> {
    let toward = dir.dot(normal);
    if toward >= -0.12 {
        return None;
    }
    let t = (p - origin).dot(normal) / toward;
    if !(0.045..2.5).contains(&t) {
        return None;
    }
    let offset = origin + dir * t - p;
    Some(Vec2::new(offset.dot(Vec3::Y.cross(normal)), offset.y))
}

fn equipment(q: Vec3, origin: Vec3, dir: Vec3) -> Option<Hit> {
    if (q.y - ships::LOWER_DECK).abs() < 0.08 {
        for station in rooms::STATIONS {
            let (centre, front) = station.face();
            // The nearest bulkhead must separate approach volumes too.
            if (centre.y > 6.) != (q.z > 6.) || q.xz().distance_squared(centre) > 2.5 * 2.5 {
                continue;
            }
            let glass = Vec3::new(centre.x, -1.27, centre.y);
            let n = Vec3::new(front.x, 0., front.y);
            if let Some(uv) = face(origin, dir, glass + n * 0.017, n)
                && (uv.y + 0.187).abs() <= 0.041
                && uv.x.abs() < 0.26
            {
                let key = (uv.x / 0.104).round() as i32 + 2;
                if (0..5).contains(&key) {
                    return Some(Hit::Panel(station, Some(key as usize)));
                }
            }
            if let Some(uv) = face(origin, dir, glass + n * 0.004, n)
                && uv.abs().cmple(Vec2::new(0.256, 0.112)).all()
            {
                return Some(Hit::Panel(station, None));
            }
        }
    }
    // Both pendants ride their platform. Boarding still checks permission,
    // the active deck and the existing long-press interlock.
    if (q.xz() - Vec2::new(0., -12.)).abs().max_element() <= 1.13
        && face(origin, dir, Vec3::new(-1.17, q.y + 1.12, -12.), Vec3::X)
            .is_some_and(|p| p.abs().cmple(Vec2::new(0.265, 0.24)).all())
    {
        return Some(Hit::Lift);
    }
    if (q.xz() - Vec2::new(10.9, -12.))
        .abs()
        .cmple(Vec2::new(1.25, 0.96))
        .all()
        && face(origin, dir, Vec3::new(12.054, q.y + 1.20, -13.25), Vec3::Z)
            .is_some_and(|p| p.abs().cmple(Vec2::new(0.185, 0.24)).all())
    {
        return Some(Hit::Lift);
    }
    if q.y > 4.
        && q.x.abs() < 1.48
        && q.xz().distance(Vec2::new(0., -18.68)) < 1.88
        && face(origin, dir, Vec3::new(0., 5.38, -18.25), Vec3::Z)
            .is_some_and(|p| p.abs().cmple(Vec2::new(0.46, 0.63)).all())
    {
        return Some(Hit::Pilot);
    }
    None
}

pub(super) fn pick(log: &Journal, f: &Flight, uv: Vec2, size: Vec2) -> Option<Hit> {
    if f.boarding.busy()
        || !uv.is_finite()
        || !size.is_finite()
        || size.min_element() < 1.
        || uv.min_element() < 0.
        || uv.max_element() > 1.
    {
        return None;
    }
    if let Some(place) = f.boarding.place() {
        return f.boarding.settled().then_some(Hit::Furniture(place));
    }
    let walker = log.walker?;
    let q = boarding::deck::local(log.ship, walker);
    let (camera, fov) = boarding::camera(log, f, Transform::IDENTITY, 73.);
    let ndc = (uv - 0.5) * Vec2::new(2. * size.x / size.y, -2.) * (fov.to_radians() * 0.5).tan();
    let view = camera.rotation * ndc.extend(-1.).normalize();
    let (eye, dir) = if log.ground() {
        let local = Quat::from_rotation_y(-log.ship.yaw)
            * Quat::from_mat3(&(log.ship.frame().transpose() * walker.frame()).as_mat3());
        (q + local * camera.translation, local * view)
    } else {
        let basis = Quat::from_euler(EulerRot::YXZ, log.ship.yaw, log.ship.pitch, f.bank).inverse();
        (basis * camera.translation, basis * view)
    };
    equipment(q, eye, dir).or_else(|| boarding::aim_ray(log, eye, dir).map(Hit::Furniture))
}
