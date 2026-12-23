//! Opt-in, machine readable timing windows. CPU schedules overlap, and
//! GPU readback arrives later. Keep the three streams separate.
use crate::{
    GameSet as G, GameState,
    lod::LodRuntime,
    space::FlightMode,
    visual::VisualFrame,
    world::{ChunkTaskQueue, World},
};
use bevy::{
    diagnostic::DiagnosticsStore,
    platform::time::Instant,
    prelude::*,
    render::{Render, RenderApp, RenderSystems as R},
};
use serde_json::json;

#[derive(Resource)]
struct Clock {
    origin: Instant,
    start: Instant,
    last: Instant,
    interval: f64,
    parts: [f64; 8],
}
impl Clock {
    fn new(origin: Instant) -> Self {
        Self {
            origin,
            start: origin,
            last: origin,
            interval: 0.,
            parts: [0.; 8],
        }
    }
    fn delta(&mut self) -> f64 {
        let now = Instant::now();
        let ms = (now - self.last).as_secs_f64() * 1000.;
        self.last = now;
        ms
    }
}
fn begin(mut c: ResMut<Clock>) {
    let now = Instant::now();
    c.interval = (now - c.start).as_secs_f64() * 1000.;
    c.start = now;
    c.last = now;
}
fn mark<const I: usize>(mut c: ResMut<Clock>) {
    c.parts[I] = c.delta();
}

pub(super) fn install(app: &mut App) {
    let origin = Instant::now();
    app.insert_resource(Clock::new(origin))
        .add_systems(First, begin)
        .add_systems(
            Update,
            (
                mark::<0>.before_ignore_deferred(G::UiBeginPass),
                mark::<1>
                    .after_ignore_deferred(G::GroundPlayer)
                    .before_ignore_deferred(G::GroundStream),
                mark::<2>
                    .after_ignore_deferred(G::GroundStream)
                    .before_ignore_deferred(G::GroundCreatures),
                mark::<3>
                    .after_ignore_deferred(G::LateFactory)
                    .before_ignore_deferred(G::LateScan),
                mark::<4>
                    .after_ignore_deferred(G::SaveQuit)
                    .before_ignore_deferred(G::FarLod),
                mark::<5>
                    .after_ignore_deferred(G::FarLod)
                    .before_ignore_deferred(G::FarMesh),
                mark::<6>
                    .after_ignore_deferred(G::UiEndPass)
                    .after_ignore_deferred(G::FarMesh),
            ),
        )
        .add_systems(Last, (main_sample, gpu_sample).chain());
    app.sub_app_mut(RenderApp)
        .insert_resource(Clock::new(origin))
        .add_systems(
            Render,
            (
                begin.before_ignore_deferred(R::ExtractCommands),
                mark::<0>
                    .after_ignore_deferred(R::PrepareMeshes)
                    .before_ignore_deferred(R::CreateViews),
                mark::<1>
                    .after_ignore_deferred(R::PrepareViews)
                    .before_ignore_deferred(R::Queue),
                mark::<2>
                    .after_ignore_deferred(R::Queue)
                    .before_ignore_deferred(R::PhaseSort),
                mark::<3>
                    .after_ignore_deferred(R::Prepare)
                    .before_ignore_deferred(R::Render),
                render_sample
                    .after_ignore_deferred(R::Render)
                    .before_ignore_deferred(R::Cleanup),
            ),
        );
}

fn main_sample(
    mut c: ResMut<Clock>,
    state: Res<State<GameState>>,
    mode: Option<Res<FlightMode>>,
    sky: Option<Res<crate::visual::CelestialLighting>>,
    frame: Option<Res<VisualFrame>>,
    lod: Option<Res<LodRuntime>>,
    world: Option<Res<World>>,
    tasks: Option<Res<ChunkTaskQueue>>,
) {
    let post = c.delta();
    let [pre, game, stream, actors, hud, lod_ms, tail, _] = c.parts;
    let view = frame.map(|v| {
        (
            v.eye.to_array(),
            v.forward.to_array(),
            v.viewport.to_array(),
        )
    });
    let terrain = lod.map(|l| {
        (
            l.stats.resident_sections,
            l.stats.queued_sections,
            l.stats.generated_this_frame,
        )
    });
    let chunks = world.map(|w| (w.covered_radius, w.view_dist, w.chunks.len()));
    println!(
        "SF_PROFILE {}",
        json!({"kind":"main","t":(c.start-c.origin).as_secs_f64(),"state":format!("{:?}",state.get()),
        "daylight":sky.as_deref().map(|s|s.daylight), "lux":sky.as_deref().map(|s|s.sun_illuminance_lux),
        "mode":mode.map(|m|format!("{:?}",*m)), "view":view,"lod":terrain,"chunks":chunks,"jobs":tasks.map(|t| t.in_flight_total()),
        "ms":{"interval":c.interval,"pre":pre,"game":game,"stream":stream,"actors_factory":actors,
        "camera_ui_save":hud,"lod":lod_ms,"tail":tail,"post":post,"main_window":(c.last-c.start).as_secs_f64()*1000.}})
    );
}
fn render_sample(mut c: ResMut<Clock>) {
    let submit = c.delta();
    let [assets, views, queue, prepare, ..] = c.parts;
    println!(
        "SF_PROFILE {}",
        json!({"kind":"render","t":(c.start-c.origin).as_secs_f64(),
        "ms":{"assets":assets,"views":views,"queue":queue,"sort_prepare":prepare,"render_submit_wait":submit}})
    );
}

// Bevy stamps all measurements from one resolved batch with the same
// instant. Sum repeated spans of the same path within that batch only.
// Never add nested paths to their parents or replay stale measurements.
fn gpu_batch(
    store: &DiagnosticsStore,
    seen: &mut Option<Instant>,
) -> Option<std::collections::BTreeMap<String, f64>> {
    let paths = || {
        store.iter().filter_map(|d| {
            let path = d
                .path()
                .as_str()
                .strip_prefix("render/")?
                .strip_suffix("/elapsed_gpu")?;
            Some((path, d))
        })
    };
    let time = paths()
        .filter_map(|(_, d)| d.measurement().map(|m| m.time))
        .max()?;
    if seen.is_some_and(|t| t >= time) {
        return None;
    }
    *seen = Some(time);
    let mut spans = std::collections::BTreeMap::new();
    for (name, d) in paths() {
        if d.measurement().is_some_and(|m| m.time == time) {
            let sum: f64 = d
                .measurements()
                .filter(|m| m.time == time)
                .map(|m| m.value)
                .sum();
            if sum.is_finite() && sum >= 0. {
                spans.insert(name.to_owned(), sum);
            }
        }
    }
    Some(spans)
}
fn gpu_sample(c: Res<Clock>, store: Res<DiagnosticsStore>, mut seen: Local<Option<Instant>>) {
    if let Some(ms) = gpu_batch(&store, &mut seen) {
        println!(
            "SF_PROFILE {}",
            json!({"kind":"gpu","t":c.origin.elapsed().as_secs_f64(),"ms":ms})
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::diagnostic::{Diagnostic, DiagnosticMeasurement, DiagnosticPath};
    #[test]
    fn only_new_spans_from_one_readback() {
        let mut store = DiagnosticsStore::default();
        let now = Instant::now();
        let old = now - std::time::Duration::from_millis(1);
        for (name, samples) in [
            (
                "render/shadow/elapsed_gpu",
                vec![(old, 99.), (now, 2.), (now, 3.)],
            ),
            ("render/shadow/depth/elapsed_gpu", vec![(now, 1.)]),
            ("render/water/elapsed_gpu", vec![(old, 8.)]),
            ("render/draw/elapsed_cpu", vec![(now, 9.)]),
        ] {
            let mut d = Diagnostic::new(DiagnosticPath::new(name));
            for (time, value) in samples {
                d.add_measurement(DiagnosticMeasurement { time, value });
            }
            store.add(d);
        }
        let mut seen = None;
        let ms = gpu_batch(&store, &mut seen).unwrap();
        assert_eq!(ms.len(), 2);
        assert_eq!(ms["shadow"], 5.);
        assert_eq!(ms["shadow/depth"], 1.);
        assert!(gpu_batch(&store, &mut seen).is_none());
    }
}
