//! Bounded feedback for effects whose cost is mostly per-pixel. Keep geometry,
//! shadow cascades and resolution stable so a change cannot reset TAA or LOD.
use bevy::prelude::*;

const WINDOW: usize = 60;

#[derive(Resource, Default)]
pub(crate) struct FixedCapture;

#[derive(Resource)]
pub(crate) struct FramePacing {
    samples: [f32; WINDOW],
    cursor: usize,
    full: bool,
    pub fps: f32,
    pub p95_ms: f32,
    pub level: u8,
    streak: i8,
    blend: f32,
    epoch: u64,
    target_fps: u32,
}

impl Default for FramePacing {
    fn default() -> Self {
        Self {
            samples: [0.; WINDOW],
            cursor: 0,
            full: false,
            fps: 0.,
            p95_ms: 0.,
            level: 0,
            streak: 0,
            blend: 0.,
            epoch: 0,
            target_fps: 60,
        }
    }
}

impl FramePacing {
    fn update(&mut self, dt: f32, adaptive: bool, gpu_ratio: Option<f32>) {
        if !adaptive {
            self.level = 0;
            self.streak = 0;
            self.blend = 0.;
        }
        if !dt.is_finite() || dt <= 0. || dt > 0.25 {
            return;
        }
        self.blend += (f32::from(self.level) - self.blend) * (1. - (-dt * 2.5).exp());
        self.samples[self.cursor] = dt * 1000.;
        self.cursor = (self.cursor + 1) % WINDOW;
        self.full |= self.cursor == 0;
        // Recompute the graph and policy only every fifteen presented frames.
        if !self.cursor.is_multiple_of(15) {
            return;
        }
        let n = if self.full { WINDOW } else { self.cursor };
        let mut sorted = self.samples;
        sorted[..n].sort_unstable_by(f32::total_cmp);
        self.fps = 1000. * n as f32 / sorted[..n].iter().sum::<f32>();
        self.p95_ms = sorted[(n * 95).div_ceil(100) - 1];
        if !adaptive || !self.full {
            return;
        }
        // A single streaming stall cannot pull down quality. When timestamp
        // queries work, do not mistake a CPU-bound frame for a slow GPU.
        let median = sorted[n / 2];
        let target_ms = 1000. / self.target_fps as f32;
        let slow = median > target_ms * 1.12 && gpu_ratio.is_none_or(|r| r > 0.86);
        let fast = median < target_ms * 1.045 && gpu_ratio.is_none_or(|r| r < 0.77);
        self.streak = if slow {
            self.streak.min(0) - 1
        } else if fast {
            self.streak.max(0) + 1
        } else {
            0
        };
        if self.streak <= -3 {
            self.level = (self.level + 1).min(2);
            self.streak = 0;
        } else if self.streak >= 16 {
            self.level = self.level.saturating_sub(1);
            self.streak = 0;
        }
    }

    pub fn samples(&self) -> impl Iterator<Item = f32> + '_ {
        let n = if self.full { WINDOW } else { self.cursor };
        let start = if self.full { self.cursor } else { 0 };
        (0..n).map(move |i| self.samples[(start + i) % WINDOW])
    }

    pub fn cloud_steps(&self, requested: u32) -> u32 {
        // Preserve at least 12 samples unless the user chose fewer.
        (requested * (4 - u32::from(self.level)) / 4)
            .max(12)
            .min(requested)
    }

    /// Local feedback for the continuous Sol cloud march. Keep the
    /// pixel-world pacing history and terrain GPU timings independent.
    pub(crate) fn voyage_cloud_pressure(&mut self, dt: f32, adaptive: bool) -> f32 {
        self.update(dt, adaptive, None);
        self.blend * 0.5
    }

    pub fn fog_steps(&self, requested: u32) -> u32 {
        requested
            .saturating_sub(4 * u32::from(self.level))
            .max(8)
            .min(requested)
    }

    pub fn reflection_range(&self) -> f32 {
        96. - self.blend * 30.
    }
}

pub(super) fn observe(
    time: Res<Time<Real>>,
    epoch: Res<super::WorldEpoch>,
    state: Res<State<crate::GameState>>,
    settings: Res<crate::save::Settings>,
    capture: Option<Res<FixedCapture>>,
    budget: Option<Res<crate::mesh_shader::DetailBudget>>,
    perf: Option<Res<crate::horizon_bridge::HorizonPerfState>>,
    mut pacing: ResMut<FramePacing>,
) {
    let target_fps = perf.map_or(60, |p| p.target_fps).max(1);
    if pacing.epoch != epoch.0 || pacing.target_fps != target_fps {
        *pacing = FramePacing {
            epoch: epoch.0,
            target_fps,
            ..default()
        };
    }
    if *state.get() != crate::GameState::Playing {
        return;
    }
    pacing.update(
        time.delta_secs(),
        settings.adaptive_effects && capture.is_none(),
        budget.as_deref().and_then(|b| b.gpu_ratio()),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sustained_load_interpolates_reflections_and_recovers_slowly() {
        let mut p = FramePacing::default();
        for _ in 0..180 {
            p.update(0.025, true, Some(1.1));
        }
        assert_eq!(p.level, 2);
        assert_eq!(p.cloud_steps(40), 20);
        assert_eq!(p.cloud_steps(4), 4);
        assert_eq!(p.fog_steps(12), 8);
        assert!((36.0..40.).contains(&p.reflection_range()));
        assert!((p.fps - 40.).abs() < 0.01);
        assert_eq!(p.p95_ms, 25.);
        for _ in 0..135 {
            p.update(1. / 60., true, Some(0.6));
        }
        assert_eq!(p.level, 2);
        for _ in 0..480 {
            p.update(1. / 60., true, Some(0.6));
        }
        assert_eq!(p.level, 0);
        assert_eq!(p.samples().count(), WINDOW);
    }

    #[test]
    fn frame_target_is_shared_with_mesh_budget() {
        let mut pacing = FramePacing {
            target_fps: 30,
            ..default()
        };
        for _ in 0..180 {
            pacing.update(1. / 30., true, None);
        }
        assert_eq!(pacing.level, 0);
    }

    #[test]
    fn skips_single_stalls_cpu_pressure_and_fixed_captures() {
        let mut p = FramePacing::default();
        for i in 0..270 {
            p.update(if i % 20 == 0 { 0.15 } else { 0.016 }, true, None);
        }
        assert_eq!(p.level, 0);
        for _ in 0..200 {
            p.update(0.04, true, Some(0.3));
        }
        assert_eq!(p.level, 0);
        for _ in 0..180 {
            p.update(0.04, true, None);
        }
        assert_eq!(p.level, 2);
        p.update(0.04, false, None);
        assert_eq!(p.reflection_range(), 96.);
        assert_eq!(p.cloud_steps(24), 24);
    }
}
