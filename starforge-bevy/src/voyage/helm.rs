//! Pilot interaction is evaluated entirely in the ship's local frame.
//! The vessel, eye and controls rotate together even during a bank. Use the
//! current window's logical cursor and size, not last frame's world camera.
use super::{console, ships::COCKPIT};
use bevy::prelude::*;

const TRANSITION: f32 = 0.23;
const CONFIRM: f32 = 0.65;
const LOOK_DOWN: f32 = -42_f32.to_radians();

// A rotary encoder stays captured as the pointer crosses the LCD below
// it. Count detents from the last notch so small reversals don't chatter.
struct DialDrag {
    anchor: Vec2,
    size: Vec2,
    moved: bool,
}

impl DialDrag {
    fn turn(&mut self, point: Vec2) -> i32 {
        let pitch = (self.size.y / 64.).clamp(9., 24.);
        let delta = self.anchor - point;
        self.moved |= delta.abs().max_element() > pitch * 0.35;
        let steps = (delta.y / pitch).trunc() as i32;
        self.anchor.y -= steps as f32 * pitch;
        steps
    }
}

#[derive(Default)]
pub(super) struct Helm {
    pub lean: Transform,
    pub hover: Option<usize>,
    pub pressed: Option<usize>,
    pub hold: f32,
    /// Top left is (0, 0), independent of window DPI or egui scale.
    pub cursor: Vec2,
    latched: bool,
    active: bool,
    blend: f32,
    field: f32,
    capture: Option<MouseButton>,
    dial: Option<DialDrag>,
    wheel_remainder: f32,
    throttle_guard: f32,
    regrab: u8,
    alt_down: bool,
    wait_alt_up: bool,
    wait_button_up: bool,
}

fn guarded(id: usize) -> bool {
    matches!(id, 2 | 19..=21)
}

fn inspection_fov(size: Vec2) -> f32 {
    // The outboard switch guards reach |x / depth| = 1.24 at the seat.
    // Hold that horizontal span on narrow displays. On ultrawide screens
    // keep enough vertical space for both switch banks and the glareshield.
    let half_height = (1.37 * size.y / size.x).max(0.64);
    (2. * half_height.atan()).to_degrees()
}

fn local_ray(cursor: Vec2, size: Vec2, field: f32) -> Vec3 {
    let ndc = cursor * Vec2::new(2., -2.) + Vec2::new(-1., 1.);
    let y = (field.to_radians() * 0.5).tan();
    let ray = Vec3::new(ndc.x * y * size.x / size.y, ndc.y * y, -1.);
    Quat::from_rotation_x(LOOK_DOWN) * ray.normalize()
}

impl Helm {
    pub fn active(&self) -> bool {
        self.active
    }

    /// A grab change can warp the OS cursor. Ignore the release frame and
    /// the following two motion batches, including scroll and head look.
    pub fn blocks_steering(&self) -> bool {
        self.active || self.regrab != 0
    }

    /// Menu, focus loss, changing views or leaving the seat cancels capture.
    /// A held modifier must not re-open a dismissed panel on focus return.
    pub fn reset(&mut self) {
        *self = Self {
            regrab: if self.active {
                3
            } else {
                self.regrab.saturating_sub(1)
            },
            wait_alt_up: self.alt_down || self.wait_alt_up,
            ..default()
        };
    }

    /// Preserve the pilot's normal head pose and zoom outside interaction.
    /// Once settled, picking and rendering use the exact same projection.
    pub fn view(&self, head: Vec2, fov: f32) -> (Vec2, f32) {
        let t = self.blend;
        if t <= 0. {
            return (head, fov);
        }
        let down = Vec2::new(0., LOOK_DOWN);
        if t >= 1. {
            return (down, self.field);
        }
        let ease = t * t * (3. - 2. * t);
        (head.lerp(down, ease), fov.lerp(self.field, ease))
    }

    /// Anchor HUD hints at the same centres used by the physical controls.
    pub fn project(&self, id: usize, size: Vec2) -> Option<Vec2> {
        if !self.active
            || self.blend < 1.
            || id >= console::COUNT
            || !size.is_finite()
            || size.min_element() < 1.
        {
            return None;
        }
        let dir = Quat::from_rotation_x(-LOOK_DOWN)
            * self.lean.rotation.inverse()
            * (console::center(id) - COCKPIT - self.lean.translation);
        if dir.z >= -0.045 {
            return None;
        }
        let height = -dir.z * (self.field.to_radians() * 0.5).tan();
        let p = Vec2::splat(0.5) + dir.xy() * Vec2::new(size.y / size.x, -1.) * (0.5 / height);
        (p.is_finite() && p.min_element() >= 0. && p.max_element() < 1.).then_some(p)
    }

    fn release(&mut self) {
        self.capture = None;
        self.dial = None;
        self.pressed = None;
        self.hold = 0.;
    }

    pub fn cancel_press(&mut self) {
        self.release();
        self.wait_button_up = true;
    }

    pub fn update(
        &mut self,
        keys: &ButtonInput<KeyCode>,
        buttons: Option<&ButtonInput<MouseButton>>,
        pointer: Option<Vec2>,
        wheel: f32,
        size: Vec2,
        dt: f32,
    ) -> Option<(usize, i32)> {
        if !size.is_finite() || size.min_element() < 1. {
            self.reset();
            return None;
        }
        let alt = keys.pressed(KeyCode::AltLeft);
        self.alt_down = alt;
        self.wait_alt_up &= alt;
        if keys.just_pressed(KeyCode::KeyC) {
            self.latched = !self.latched;
        }
        let requested = self.latched || (alt && !self.wait_alt_up);
        self.regrab = if self.active && !requested {
            3
        } else {
            self.regrab.saturating_sub(1)
        };
        self.active = requested;

        let dt = dt.clamp(0., 0.16);
        let settled = self.blend >= 1.;
        let goal = if requested { 1. } else { 0. };
        self.blend = self.blend.move_towards(goal, dt / TRANSITION);
        self.field = inspection_fov(size);
        let uv = pointer
            .map(|p| p / size)
            .filter(|p| p.is_finite() && p.min_element() >= 0. && p.max_element() < 1.);
        if let Some(uv) = uv {
            self.cursor = uv;
        }

        let previous = self.hover;
        self.hover = if requested && settled {
            uv.and_then(|p| {
                console::hit(
                    self.lean.translation,
                    self.lean.rotation * local_ray(p, size, self.field),
                )
            })
        } else {
            None
        };
        let empty = ButtonInput::default();
        let buttons = buttons.unwrap_or(&empty);
        let left = MouseButton::Left;
        let right = MouseButton::Right;
        let held = buttons.any_pressed([left, right]);
        // Brake/reverse owns the throttle even if the pilot is mid-drag.
        // Discard a deferred click and wait out inertial scrolling on that
        // encoder only. Other dials (including optics) stay live.
        let cancel = keys.any_pressed([KeyCode::KeyX, KeyCode::KeyS])
            || keys.any_just_pressed([KeyCode::KeyX, KeyCode::KeyS]);
        if cancel || (self.throttle_guard > 0. && wheel != 0.) {
            self.throttle_guard = 0.1;
        } else {
            self.throttle_guard = (self.throttle_guard - dt).max(0.);
        }
        let throttle = |id| super::avionics::control(id) == super::avionics::Control::Throttle;
        if cancel && (self.pressed.or(self.hover)).is_some_and(throttle) {
            self.wheel_remainder = 0.;
            self.cancel_press();
            return None;
        }
        if let Some(dial) = &mut self.dial {
            let id = self.pressed?;
            if !requested || uv.is_none() || dial.size != size {
                self.wait_button_up = held;
                self.release();
                return None;
            }
            let steps = dial.turn(self.cursor * size);
            if buttons.just_released(left) || !buttons.pressed(left) {
                // Defer a plain click until release so dragging down never
                // gives the engines a brief, unintended throttle increase.
                let click = !dial.moved && self.hover == Some(id);
                self.release();
                return (buttons.just_released(left) && (click || steps != 0))
                    .then_some((id, if click { 1 } else { steps }));
            }
            self.hover = Some(id);
            return (steps != 0).then_some((id, steps));
        }
        if previous != self.hover {
            self.wheel_remainder = 0.;
            self.wait_button_up |= self.capture.is_some();
            self.release();
        }
        // Never treat a drag into the cockpit (or onto another switch) as
        // a new click. In particular, unlocking can expose a stale pointer.
        if !held {
            self.wait_button_up = false;
        } else if self.hover.is_none() || !settled {
            self.wait_button_up = true;
        }
        let id = self.hover?;
        if self.wait_button_up {
            return None;
        }

        if let Some(button) = self.capture {
            if !buttons.pressed(button) || buttons.just_released(button) {
                self.release();
                return None;
            }
            if guarded(id) && self.hold < 1. {
                self.hold = (self.hold + dt / CONFIRM).min(1.);
                if self.hold >= 1. - 1e-6 {
                    self.hold = 1.;
                    return Some((id, if button == left { 1 } else { -1 }));
                }
            }
            return None;
        }

        if let Some(button) = [left, right].into_iter().find(|b| buttons.just_pressed(*b)) {
            self.wheel_remainder = 0.;
            if buttons.pressed(button) {
                self.pressed = Some(id);
                self.capture = Some(button);
                if button == left && (6..12).contains(&id) {
                    self.dial = Some(DialDrag {
                        anchor: self.cursor * size,
                        size,
                        moved: false,
                    });
                    return None;
                }
            }
            // The first delta precedes the down event. Do not count it
            // toward confirmation, even if the preceding frame was slow.
            if !guarded(id) {
                return Some((id, if button == left { 1 } else { -1 }));
            }
        } else if ((6..12).contains(&id) || id == 30) && wheel.is_finite() && wheel != 0. {
            if throttle(id) && self.throttle_guard > 0. {
                self.wheel_remainder = 0.;
                return None;
            }
            // Preserve trackpad fractions while hovering one dial only.
            self.wheel_remainder += wheel.clamp(-3., 3.);
            let steps = self.wheel_remainder.trunc() as i32;
            self.wheel_remainder -= steps as f32;
            if steps != 0 {
                return Some((id, steps));
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::camera::CameraProjection;

    const SIZE: Vec2 = Vec2::new(1920., 1080.);

    fn point(id: usize, size: Vec2, helm: &Helm) -> Vec2 {
        // Use the rendered camera projection, independent of the inverse
        // picking calculation. The pilot can start from any zoom and look.
        let (angles, fov) = helm.view(Vec2::new(0.74, -0.3), 68.);
        let rot = helm.lean.rotation * Quat::from_euler(EulerRot::YXZ, angles.x, angles.y, 0.);
        let proj = PerspectiveProjection {
            fov: fov.to_radians(),
            aspect_ratio: size.x / size.y,
            near: 0.045,
            ..default()
        }
        .get_clip_from_view();
        let ndc = proj.project_point3(
            rot.inverse() * (console::center(id) - COCKPIT - helm.lean.translation),
        );
        (ndc.xy() * Vec2::new(0.5, -0.5) + 0.5) * size
    }

    fn ready(size: Vec2) -> (Helm, ButtonInput<KeyCode>) {
        let mut keys = ButtonInput::default();
        keys.press(KeyCode::AltLeft);
        let mut helm = Helm::default();
        for _ in 0..3 {
            helm.update(&keys, None, None, 0., size, 0.1);
        }
        assert!(helm.active() && helm.blocks_steering());
        (helm, keys)
    }

    #[test]
    fn lean_keeps_the_key_under_the_cursor() {
        for id in 0..console::COUNT {
            let (mut helm, keys) = ready(SIZE);
            let mut controls = super::super::ships::hotas::Controls::default();
            let p = point(id, SIZE, &helm);
            controls.touch(id);
            for _ in 0..12 {
                controls.step(0.06, None);
                helm.lean = controls.sight();
                let q = point(id, SIZE, &helm);
                assert!(p.distance(q) < 0.005, "key {id}: {p} moved to {q}");
                helm.update(&keys, None, Some(p), 0., SIZE, 0.06);
                assert_eq!(helm.hover, Some(id));
            }
        }
    }
    #[test]
    fn all_controls_are_reachable_in_the_actual_seat_projection() {
        for size in [
            SIZE,
            SIZE / 1.5,
            Vec2::new(1024., 768.),
            Vec2::new(3440., 1440.),
        ] {
            let (mut helm, keys) = ready(size);
            for id in 0..console::COUNT {
                let p = point(id, size, &helm);
                let hint = helm.project(id, size).unwrap();
                assert!((hint * size).distance(p) < 0.001);
                // Round to a real logical pixel before casting back.
                helm.update(&keys, None, Some(p.round()), 0., size, 0.01);
                assert_eq!(helm.hover, Some(id), "size={size}, p={p}");
                assert!(helm.cursor.min_element() > 0.05 && helm.cursor.max_element() < 0.95);
            }
        }
    }

    #[test]
    fn lock_and_regrab_restore_the_pilot_without_steering() {
        let mut keys = ButtonInput::default();
        let mut helm = Helm::default();
        let head = Vec2::new(0.41, 0.24);
        assert_eq!(helm.view(head, 84.), (head, 84.));
        keys.press(KeyCode::KeyC);
        helm.update(&keys, None, None, 0., SIZE, 0.11);
        assert!(helm.active());
        let (middle, _) = helm.view(head, 84.);
        assert!(middle.y < head.y && middle.y > LOOK_DOWN);
        keys.reset_all();
        helm.update(&keys, None, None, 0., SIZE, 0.13);
        assert!(helm.active());
        keys.press(KeyCode::KeyC);
        for frame in 0..4 {
            helm.update(&keys, None, None, 0., SIZE, 0.1);
            keys.reset_all();
            assert!(!helm.active());
            assert_eq!(helm.blocks_steering(), frame < 3);
        }
        assert_eq!(helm.view(head, 84.), (head, 84.));
    }

    #[test]
    fn guarded_buttons_fire_once_after_a_continuous_hold() {
        for id in [2, 19, 20, 21] {
            let (mut helm, keys) = ready(SIZE);
            let p = Some(point(id, SIZE, &helm));
            let mut mouse = ButtonInput::default();
            mouse.press(MouseButton::Left);
            for frame in 0..26 {
                let action = helm.update(&keys, Some(&mouse), p, 0., SIZE, 0.05);
                assert_eq!(action, (frame == 13).then_some((id, 1)));
                assert_eq!(helm.pressed, Some(id));
                mouse.clear();
            }
            assert_eq!(helm.hold, 1.);
            mouse.release(MouseButton::Left);
            helm.update(&keys, Some(&mouse), p, 0., SIZE, 0.05);
            assert_eq!((helm.pressed, helm.hold), (None, 0.));
        }
    }

    #[test]
    fn drag_out_or_focus_loss_cannot_transfer_confirmation() {
        let (mut helm, keys) = ready(SIZE);
        let p = Some(point(19, SIZE, &helm));
        let next = Some(point(20, SIZE, &helm));
        let mut mouse = ButtonInput::default();
        mouse.press(MouseButton::Left);
        helm.update(&keys, Some(&mouse), p, 0., SIZE, 0.1);
        mouse.clear();
        helm.update(&keys, Some(&mouse), p, 0., SIZE, 0.1);
        assert!(helm.hold > 0.);
        for cursor in [next, p, None, p] {
            helm.update(&keys, Some(&mouse), cursor, 0., SIZE, 0.1);
            assert_eq!((helm.pressed, helm.hold), (None, 0.));
        }
        helm.reset();
        helm.update(&keys, Some(&mouse), p, 0., SIZE, 0.1);
        assert!(!helm.active() && helm.hover.is_none());
    }

    #[test]
    fn unlocking_never_reuses_a_button_held_during_the_camera_move() {
        let (ready, keys) = ready(SIZE);
        let p = Some(point(0, SIZE, &ready));
        let mut helm = Helm::default();
        let mut mouse = ButtonInput::default();
        mouse.press(MouseButton::Left);
        for _ in 0..5 {
            assert_eq!(helm.update(&keys, Some(&mouse), p, 0., SIZE, 0.1), None);
            assert!(helm.pressed.is_none());
            mouse.clear();
        }
        assert_eq!(helm.hover, Some(0));
        mouse.release(MouseButton::Left);
        helm.update(&keys, Some(&mouse), p, 0., SIZE, 0.1);
        mouse.clear();
        mouse.press(MouseButton::Left);
        assert_eq!(
            helm.update(&keys, Some(&mouse), p, 0., SIZE, 0.1),
            Some((0, 1))
        );
        helm.update(&keys, Some(&mouse), p, 0., Vec2::ZERO, 0.1);
        assert!(helm.project(0, SIZE).is_none());
        assert!(!helm.active() && helm.pressed.is_none());
    }

    #[test]
    fn only_dials_accept_scroll_and_scans_track_the_pressed_button() {
        let (mut helm, keys) = ready(SIZE);
        let dial = Some(point(7, SIZE, &helm));
        assert_eq!(helm.update(&keys, None, dial, 0.5, SIZE, 0.1), None);
        assert_eq!(helm.update(&keys, None, dial, 0.5, SIZE, 0.1), Some((7, 1)));
        assert_eq!(
            helm.update(&keys, None, dial, -1., SIZE, 0.1),
            Some((7, -1))
        );
        let mut mouse = ButtonInput::default();
        mouse.press(MouseButton::Right);
        assert_eq!(
            helm.update(&keys, Some(&mouse), dial, 0., SIZE, 0.1),
            Some((7, -1))
        );
        mouse.reset_all();
        for id in [4, 22] {
            let p = Some(point(id, SIZE, &helm));
            assert_eq!(helm.update(&keys, Some(&mouse), p, 1., SIZE, 0.1), None);
            mouse.press(MouseButton::Left);
            assert_eq!(
                helm.update(&keys, Some(&mouse), p, 0., SIZE, 0.1),
                Some((id, 1))
            );
            mouse.clear();
            assert_eq!(helm.update(&keys, Some(&mouse), p, 0., SIZE, 0.1), None);
            assert_eq!(helm.pressed, Some(id));
            mouse.reset_all();
        }
    }

    #[test]
    fn dragging_a_dial_crosses_the_glass_without_pressing_it() {
        let (mut helm, keys) = ready(SIZE);
        let mut mouse = ButtonInput::default();
        for id in 6..12 {
            let p = point(id, SIZE, &helm);
            mouse.press(MouseButton::Left);
            assert_eq!(
                helm.update(&keys, Some(&mouse), Some(p), 0., SIZE, 0.1),
                None
            );
            mouse.clear();
            for (offset, steps) in [(2.4, 2), (2.3, 0), (-5.2, -7)] {
                let pos = p - Vec2::Y * (offset * SIZE.y / 64.);
                let action = helm.update(&keys, Some(&mouse), Some(pos), 1., SIZE, 0.1);
                assert_eq!(action, (steps != 0).then_some((id, steps)));
                assert_eq!((helm.pressed, helm.hover), (Some(id), Some(id)));
            }
            mouse.release(MouseButton::Left);
            let pos = p + Vec2::Y * (5.2 * SIZE.y / 64.);
            assert_eq!(
                helm.update(&keys, Some(&mouse), Some(pos), 0., SIZE, 0.1),
                None
            );
            assert_eq!(helm.pressed, None);
            mouse.clear();
        }
    }

    #[test]
    fn a_dial_click_is_deferred_and_losing_capture_cancels_it() {
        let (mut helm, keys) = ready(SIZE);
        let dial = Some(point(6, SIZE, &helm));
        let mut mouse = ButtonInput::default();
        for cancel in [false, true] {
            mouse.press(MouseButton::Left);
            assert_eq!(helm.update(&keys, Some(&mouse), dial, 0., SIZE, 0.1), None);
            mouse.clear();
            if cancel {
                assert_eq!(helm.update(&keys, Some(&mouse), None, 0., SIZE, 0.1), None);
            }
            mouse.release(MouseButton::Left);
            assert_eq!(
                helm.update(&keys, Some(&mouse), dial, 0., SIZE, 0.1),
                (!cancel).then_some((6, 1))
            );
            mouse.clear();
        }
    }
}
