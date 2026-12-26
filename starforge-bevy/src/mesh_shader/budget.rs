//! Sample one main-view GPU interval every 16 frames without enabling
//! per-pass profiling. Never block rendering on map completion.
use super::*;
use bevy::core_pipeline::schedule::{Core3d, Core3dSystems};
use bevy::render::renderer::{RenderContext, RenderQueue, ViewQuery};
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU32, Ordering},
};

#[derive(Resource, Clone, Default)]
struct Sample {
    busy: Arc<AtomicBool>,
    micros: Arc<AtomicU32>,
}

#[derive(Resource, Default)]
struct Timer {
    buffers: Option<(wgpu::QuerySet, Buffer, Buffer)>,
    frame: u64,
    started: Option<Entity>,
}

#[derive(Resource)]
pub(crate) struct DetailBudget {
    pub limit: usize,
    average: f32,
    streak: i8,
    age: u32,
}
impl Default for DetailBudget {
    fn default() -> Self {
        Self {
            limit: 8,
            average: 0.,
            streak: 0,
            age: 0,
        }
    }
}
impl DetailBudget {
    pub(crate) fn gpu_ratio(&self) -> Option<f32> {
        (self.age < 60 && self.average > 0.).then_some(self.average)
    }

    fn observe(&mut self, ms: f32, target: f32) {
        if !ms.is_finite() || ms <= 0. || !target.is_finite() || target <= 0. {
            return;
        }
        self.age = 0;
        let ratio = (ms / target).min(2.);
        self.average = if self.average == 0. {
            ratio
        } else {
            self.average * 0.75 + ratio * 0.25
        };
        // Reserve headroom for UI and other work outside the measured view.
        if self.average > 0.94 {
            self.streak = self.streak.min(0) - 1;
            if self.streak <= -3 {
                self.limit = self.limit.saturating_sub(4);
                self.streak = 0
            }
        } else if self.average < 0.76 {
            self.streak = self.streak.max(0) + 1;
            if self.streak >= 6 {
                self.limit = (self.limit + 4).min(8);
                self.streak = 0
            }
        } else {
            self.streak = 0
        }
    }
}

pub(super) fn install(app: &mut App) {
    let sample = Sample::default();
    app.insert_resource(sample.clone())
        .init_resource::<DetailBudget>()
        .add_systems(First, update);
    app.sub_app_mut(RenderApp)
        .insert_resource(sample)
        .init_resource::<Timer>()
        .add_systems(
            Core3d,
            (
                begin.before(Core3dSystems::Prepass),
                end.after(Core3dSystems::PostProcess),
            ),
        );
}

fn update(
    sample: Res<Sample>,
    perf: Option<Res<crate::horizon_bridge::HorizonPerfState>>,
    mut budget: ResMut<DetailBudget>,
) {
    let us = sample.micros.swap(0, Ordering::Relaxed);
    if us > 0 {
        let fps = perf.map_or(60, |p| p.target_fps).max(1);
        budget.observe(us as f32 * 0.001, 1000. / fps as f32);
        if std::env::args().any(|a| a == "--lod-log") {
            println!(
                "HORIZON-TIME gpu_us={us} target_fps={fps} budget={}",
                budget.limit
            );
        }
    } else {
        budget.age = budget.age.saturating_add(1);
        if budget.age == 180 {
            *budget = DetailBudget::default()
        }
    }
}

fn begin(
    mut t: ResMut<Timer>,
    sample: Res<Sample>,
    hiz: Res<hiz::HiZ>,
    req: Res<crate::lod::Requests>,
    device: Res<RenderDevice>,
    view: ViewQuery<&ViewUniformOffset>,
    mut ctx: RenderContext,
) {
    if hiz.owner != Some(view.entity()) || req.0.is_none() {
        return;
    }
    t.frame = t.frame.wrapping_add(1);
    if !t.frame.is_multiple_of(16)
        || !device
            .features()
            .contains(WgpuFeatures::TIMESTAMP_QUERY_INSIDE_ENCODERS)
        || sample.busy.swap(true, Ordering::AcqRel)
    {
        return;
    }
    let (q, _, _) = t.buffers.get_or_insert_with(|| {
        let q = device
            .wgpu_device()
            .create_query_set(&wgpu::QuerySetDescriptor {
                label: Some("Far detail timing"),
                ty: wgpu::QueryType::Timestamp,
                count: 2,
            });
        let buffer = |usage| {
            device.create_buffer(&BufferDescriptor {
                label: Some("Far detail timestamps"),
                size: 16,
                usage,
                mapped_at_creation: false,
            })
        };
        (
            q,
            buffer(BufferUsages::QUERY_RESOLVE | BufferUsages::COPY_SRC),
            buffer(BufferUsages::MAP_READ | BufferUsages::COPY_DST),
        )
    });
    ctx.command_encoder().write_timestamp(q, 0);
    t.started = Some(view.entity());
}
fn end(
    mut t: ResMut<Timer>,
    sample: Res<Sample>,
    queue: Res<RenderQueue>,
    view: ViewQuery<&ViewUniformOffset>,
    mut ctx: RenderContext,
) {
    if t.started != Some(view.entity()) {
        return;
    }
    t.started = None;
    let (q, out, read) = t.buffers.as_ref().unwrap();
    let e = ctx.command_encoder();
    e.write_timestamp(q, 1);
    e.resolve_query_set(q, 0..2, out, 0);
    e.copy_buffer_to_buffer(out, 0, read, 0, 16);
    let period = queue.get_timestamp_period();
    let state = sample.clone();
    let mapped = read.clone();
    e.map_buffer_on_submit(read, wgpu::MapMode::Read, .., move |status| {
        if status.is_ok() {
            let data = mapped.slice(..).get_mapped_range().unwrap();
            let [a, b]: [u64; 2] = bytemuck::pod_read_unaligned(&data);
            let us = b.saturating_sub(a) as f64 * period as f64 / 1000.;
            if (1.0..10_000_000.).contains(&us) {
                state.micros.store(us as u32, Ordering::Relaxed)
            }
            drop(data);
            mapped.unmap();
        }
        state.busy.store(false, Ordering::Release);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gpu_budget_avoids_spikes_and_recovers_gradually() {
        let mut b = DetailBudget::default();
        b.observe(25., 16.);
        assert_eq!(b.limit, 8);
        for _ in 0..5 {
            b.observe(25., 16.)
        }
        assert_eq!(b.limit, 0);
        for _ in 0..8 {
            b.observe(7., 16.)
        }
        assert!(b.limit <= 4);
        for _ in 0..16 {
            b.observe(7., 16.)
        }
        assert_eq!(b.limit, 8);
        for _ in 0..32 {
            b.observe(14., 16.)
        }
        assert_eq!(b.limit, 8);
    }
}
