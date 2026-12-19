//! Pure-std 8-slot Quick-Action Radial Menu absorbed from `horizon-client-input::radial`.
//!
//! Adapted for PC mouse-cursor / offset selection and Starforge actions
//! (no gamepad haptics / adaptive triggers). Preserves Horizon's wedge-hysteresis
//! (`Tilt`, `slot_at`, `keeps_slot`, `NEUTRAL_RETENTION`, `DRAW_DELAY`) so
//! flicking the mouse into a wedge and releasing feels crisp without boundary flicker.

use std::time::{Duration, Instant};

/// Eight clockwise slots starting from the top (12 o'clock).
pub const SLOTS: usize = 8;

/// How long a selection survives after returning near center so quick flick-releases commit.
pub const NEUTRAL_RETENTION: Duration = Duration::from_millis(250);

/// How long the opener is held before the overlay fades in (quick taps are ignored).
pub const DRAW_DELAY: Duration = Duration::from_millis(90);

/// Normalized radius required to enter a slot.
pub const SELECT_TILT: f32 = 0.35;
const KEEP_TILT: f32 = 0.65;
const KEEP_MARGIN: f32 = 0.12;
const REST_TILT: f32 = 0.15;

/// Normalized hysteresis thresholds for radial selection.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tilt {
    pub select: f32,
    pub keep: f32,
    pub rest: f32,
}

impl Default for Tilt {
    fn default() -> Self {
        Self {
            select: SELECT_TILT,
            keep: SELECT_TILT * KEEP_TILT,
            rest: REST_TILT,
        }
    }
}

/// Starforge quick actions bound to the 8 radial slots.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum QuickAction {
    SmoothCamera,
    TogglePerspective,
    PhotoMode,
    Codex,
    BlueprintMode,
    NarratorToggle,
    HorizonConsole,
    ExportHzperf,
}

impl QuickAction {
    pub const ALL: [Self; SLOTS] = [
        Self::SmoothCamera,
        Self::TogglePerspective,
        Self::PhotoMode,
        Self::Codex,
        Self::BlueprintMode,
        Self::NarratorToggle,
        Self::HorizonConsole,
        Self::ExportHzperf,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::SmoothCamera => "平滑视角",
            Self::TogglePerspective => "切换视角",
            Self::PhotoMode => "拍照模式",
            Self::Codex => "星际图鉴",
            Self::BlueprintMode => "蓝图模式",
            Self::NarratorToggle => "AI 语音播报",
            Self::HorizonConsole => "引擎控制台",
            Self::ExportHzperf => "导出 .hzperf",
        }
    }
}

/// Map a 2D vector `(dx, dy)` (where `+x` is right, `+y` is down in screen space,
/// or `-y` is up so 12 o'clock is `(0, -1)`) to a clockwise slot index `0..8`.
pub fn slot_at(dx: f32, dy: f32, threshold: f32) -> Option<usize> {
    let mag = (dx * dx + dy * dy).sqrt();
    if !mag.is_finite() || mag < threshold {
        return None;
    }
    // Clockwise from 12 o'clock (0, -1): angle = atan2(dx, -dy) in [-PI, PI]
    let mut angle = dx.atan2(-dy);
    if angle < 0.0 {
        angle += std::f32::consts::TAU;
    }
    let wedge = std::f32::consts::TAU / (SLOTS as f32);
    let shifted = (angle + wedge * 0.5) % std::f32::consts::TAU;
    Some(((shifted / wedge).floor() as usize) % SLOTS)
}

/// Returns true if the pointer is still close enough to `current` slot (within
/// `tilt.keep` and `KEEP_MARGIN` radians of its wedge) to retain the selection
/// without flickering across boundaries.
pub fn keeps_slot(dx: f32, dy: f32, current: usize, tilt: Tilt) -> bool {
    let mag = (dx * dx + dy * dy).sqrt();
    if !mag.is_finite() || mag < tilt.keep {
        return false;
    }
    let mut angle = dx.atan2(-dy);
    if angle < 0.0 {
        angle += std::f32::consts::TAU;
    }
    let wedge = std::f32::consts::TAU / (SLOTS as f32);
    let center = (current as f32) * wedge;
    let mut diff = (angle - center).abs();
    if diff > std::f32::consts::PI {
        diff = std::f32::consts::TAU - diff;
    }
    diff <= wedge * 0.5 + KEEP_MARGIN
}

/// Stateful 8-slot radial wheel controller (hold-to-open, release-to-commit).
#[derive(Debug, Clone)]
pub struct RadialMenu {
    pub open: bool,
    pub opened_at: Option<Instant>,
    pub selected: Option<usize>,
    pub last_selected_at: Option<Instant>,
    pub offset: [f32; 2],
    pub radius_px: f32,
    pub tilt: Tilt,
}

impl Default for RadialMenu {
    fn default() -> Self {
        Self {
            open: false,
            opened_at: None,
            selected: None,
            last_selected_at: None,
            offset: [0.0, 0.0],
            radius_px: 115.0,
            tilt: Tilt::default(),
        }
    }
}

impl RadialMenu {
    pub fn open_now(&mut self, now: Instant) {
        self.open = true;
        self.opened_at = Some(now);
        self.selected = None;
        self.last_selected_at = None;
        self.offset = [0.0, 0.0];
    }

    pub fn should_draw(&self, now: Instant) -> bool {
        self.open
            && self
                .opened_at
                .is_some_and(|t| now.saturating_duration_since(t) >= DRAW_DELAY)
    }

    /// Feed relative mouse motion (pixels) while the radial menu is held open.
    pub fn feed_motion(&mut self, dx_px: f32, dy_px: f32, now: Instant) {
        if !self.open {
            return;
        }
        self.offset[0] = (self.offset[0] + dx_px).clamp(-self.radius_px * 1.4, self.radius_px * 1.4);
        self.offset[1] = (self.offset[1] + dy_px).clamp(-self.radius_px * 1.4, self.radius_px * 1.4);
        let nx = self.offset[0] / self.radius_px;
        let ny = self.offset[1] / self.radius_px;

        if let Some(cur) = self.selected {
            if keeps_slot(nx, ny, cur, self.tilt) {
                self.last_selected_at = Some(now);
                return;
            }
        }
        if let Some(next) = slot_at(nx, ny, self.tilt.select) {
            self.selected = Some(next);
            self.last_selected_at = Some(now);
        } else if let Some(last_t) = self.last_selected_at {
            if now.saturating_duration_since(last_t) > NEUTRAL_RETENTION {
                self.selected = None;
            }
        }
    }

    /// Commit on release: returns the selected `QuickAction` (if any) and closes the menu.
    pub fn commit(&mut self, now: Instant) -> Option<QuickAction> {
        let result = if self.open {
            let valid = self.selected.filter(|_| {
                self.last_selected_at
                    .is_some_and(|t| now.saturating_duration_since(t) <= NEUTRAL_RETENTION)
            });
            valid.and_then(|idx| QuickAction::ALL.get(idx).copied())
        } else {
            None
        };
        self.open = false;
        self.opened_at = None;
        self.selected = None;
        self.last_selected_at = None;
        self.offset = [0.0, 0.0];
        result
    }

    pub fn cancel(&mut self) {
        self.open = false;
        self.opened_at = None;
        self.selected = None;
        self.last_selected_at = None;
        self.offset = [0.0, 0.0];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slot_at_maps_cardinals_clockwise_from_top() {
        assert_eq!(slot_at(0.0, -1.0, 0.35), Some(0)); // 12 o'clock
        assert_eq!(slot_at(1.0, 0.0, 0.35), Some(2));  // 3 o'clock
        assert_eq!(slot_at(0.0, 1.0, 0.35), Some(4));  // 6 o'clock
        assert_eq!(slot_at(-1.0, 0.0, 0.35), Some(6)); // 9 o'clock
        assert_eq!(slot_at(0.1, 0.1, 0.35), None);     // inside deadzone
    }

    #[test]
    fn radial_menu_flick_and_commit() {
        let mut menu = RadialMenu::default();
        let t0 = Instant::now();
        menu.open_now(t0);
        menu.feed_motion(0.0, -80.0, t0 + Duration::from_millis(50));
        assert_eq!(menu.selected, Some(0));
        let action = menu.commit(t0 + Duration::from_millis(120));
        assert_eq!(action, Some(QuickAction::SmoothCamera));
        assert!(!menu.open);
    }
}
