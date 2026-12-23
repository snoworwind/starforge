//! Diagnostic only. Instrument registered systems before Bevy initializes
//! them. Do not insert a pair of ordering barriers around each system.
use bevy::{
    ecs::{
        query::{AccessConflicts, ComponentAccessKind},
        schedule::{ScheduleLabel, Schedules, SystemWithAccess},
        system::{Adapt, AdapterSystem, IntoSystem, RunSystemError, System},
    },
    prelude::*,
    render::{ExtractSchedule, Render, RenderApp},
};
use serde_json::json;
use std::{
    sync::{
        Mutex,
        mpsc::{Receiver, Sender, channel},
    },
    time::Instant,
};

pub struct EcsAuditPlugin;

type Sample = (usize, u64, u64, usize);
thread_local! {
    static LANE: usize = {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static NEXT: AtomicUsize = AtomicUsize::new(1);
        let id = NEXT.fetch_add(1,Ordering::Relaxed);
        println!("ECS_THREAD {}",json!([id,std::thread::current().name()]));
        id
    };
}
fn timeline() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| std::env::args().any(|a| a == "--ecs-timeline"))
}

struct Measure {
    origin: Instant,
    id: usize,
    tx: Sender<Sample>,
}
impl Adapt<SystemWithAccess> for Measure {
    type In = ();
    type Out = ();
    fn adapt(
        &mut self,
        (): (),
        run: impl FnOnce(()) -> Result<(), RunSystemError>,
    ) -> Result<(), RunSystemError> {
        let t = self.origin.elapsed().as_nanos() as u64;
        let result = run(());
        let end = self.origin.elapsed().as_nanos() as u64;
        let lane = if timeline() { LANE.with(|id| *id) } else { 0 };
        let _ = self.tx.send((self.id, t, end, lane));
        result
    }
}
#[derive(Resource)]
struct Recorder {
    rx: Mutex<Receiver<Sample>>,
    scopes: Vec<bevy::ecs::schedule::InternedScheduleLabel>,

    frame: u64,
}
fn wrap(schedule: &mut Schedule, tx: &Sender<Sample>, origin: Instant, next: &mut usize) {
    let label = format!("{:?}", schedule.label());
    let graph = schedule.graph_mut();
    let keys: Vec<_> = graph
        .systems
        .iter()
        .filter_map(|(key, s, _)| {
            let n = s.name();
            ((n.contains("starforge_bevy::") || (timeline() && label == "Update"))
                && s.system_type() != std::any::TypeId::of::<bevy::ecs::schedule::ApplyDeferred>())
            .then_some(key)
        })
        .collect();
    for key in keys {
        let slot = graph.systems.get_mut(key).unwrap();
        let name = slot.name();
        let id = *next;
        *next += 1;
        println!(
            "ECS_NAME {}",
            json!([id, label, format!("{key:?}"), name.to_string()])
        );
        let inner = std::mem::replace(
            slot,
            SystemWithAccess::new(Box::new(IntoSystem::into_system(|| {}))),
        );
        *slot = SystemWithAccess::new(Box::new(AdapterSystem::new(
            Measure {
                origin,
                id,
                tx: tx.clone(),
            },
            inner,
            name,
        )));
    }
}
fn install(
    world: &mut World,
    scopes: Vec<bevy::ecs::schedule::InternedScheduleLabel>,
    origin: Instant,
    next: &mut usize,
) {
    let (tx, rx) = channel();
    let mut plans = world.resource_mut::<Schedules>();
    for &label in &scopes {
        if let Some(plan) = plans.get_mut(label) {
            wrap(plan, &tx, origin, next);
        }
    }
    world.insert_resource(Recorder {
        rx: Mutex::new(rx),
        scopes,

        frame: 0,
    });
}

#[derive(ScheduleLabel, Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct FlushAudit;

impl Plugin for EcsAuditPlugin {
    fn build(&self, _: &mut App) {}
    fn finish(&self, app: &mut App) {
        let origin = Instant::now();
        let mut next = 0;
        install(
            app.world_mut(),
            vec![
                Startup.intern(),
                PostStartup.intern(),
                OnEnter(crate::GameState::Loading).intern(),
                OnExit(crate::GameState::Loading).intern(),
                OnEnter(crate::GameState::Playing).intern(),
                OnExit(crate::GameState::Playing).intern(),
                First.intern(),
                PreUpdate.intern(),
                Update.intern(),
                PostUpdate.intern(),
                FixedUpdate.intern(),
                Last.intern(),
            ],
            origin,
            &mut next,
        );
        app.add_systems(FlushAudit, collect);
        app.world_mut()
            .resource_mut::<bevy::app::MainScheduleOrder>()
            .insert_after(Last, FlushAudit);
        println!(
            "ECS_THREADS {}",
            json!({
                "compute":bevy::tasks::ComputeTaskPool::get().thread_num(),
                "async":bevy::tasks::AsyncComputeTaskPool::get().thread_num()
            })
        );
        if let Some(render) = app.get_sub_app_mut(RenderApp) {
            install(
                render.world_mut(),
                vec![
                    bevy::render::RenderStartup.intern(),
                    Render.intern(),
                    bevy::core_pipeline::schedule::Core3d.intern(),
                ],
                origin,
                &mut next,
            );
            render.add_systems(ExtractSchedule, collect);
        }
    }
}
fn dump(world: &World, plan: &Schedule) {
    let Ok(systems) = plan.systems_with_access() else {
        return;
    };
    let label = format!("{:?}", plan.label());
    let systems: Vec<_> = systems
        .filter(|(_, s)| s.name().contains("starforge_bevy::") || (timeline() && label == "Update"))
        .collect();
    let name = |id| {
        world
            .components()
            .get_name(id)
            .map(|x| x.to_string())
            .unwrap_or_default()
    };
    for (i, (k, s)) in systems.iter().enumerate() {
        let set = s.access().to_filtered_access_set();
        let items = set.combined_access().try_iter_access().ok().map(|items| {
            items
                .filter_map(|access| {
                    let tag = match access {
                        ComponentAccessKind::Shared(_) => "R",
                        ComponentAccessKind::Exclusive(_) => "W",
                        _ => return None,
                    };
                    Some((tag, name(*access.index())))
                })
                .collect::<Vec<_>>()
        });
        println!("ECS_ACCESS {}", json!([label, format!("{k:?}"), items]));
        for (other, t) in &systems[..i] {
            if s.access().is_compatible(t.access()) {
                continue;
            }
            let conflicts = match s.access().get_conflicts(t.access()) {
                AccessConflicts::Individual(c) => c.iter().map(name).collect::<Vec<_>>(),
                AccessConflicts::All => vec!["*".to_string()],
            };
            println!(
                "ECS_CONFLICT {}",
                json!([label, format!("{k:?}"), format!("{other:?}"), conflicts])
            );
        }
    }
    let g = plan.graph();
    for (key, s, _) in g.system_sets.iter() {
        println!(
            "ECS_SET {}",
            json!([label, format!("{key:?}"), format!("{s:?}")])
        );
    }
    for (tag, dag) in [("member", g.hierarchy()), ("order", g.dependency())] {
        for (a, b) in dag.graph().all_edges() {
            println!(
                "ECS_EDGE {}",
                json!([label, tag, format!("{a:?}"), format!("{b:?}")])
            );
        }
    }
}
fn collect(world: &mut World) {
    world.resource_scope(|world, mut rec: Mut<Recorder>| {
        let state = world
            .get_resource::<State<crate::GameState>>()
            .map(|s| format!("{:?}", s.get()))
            .unwrap_or_else(|| "Render".to_string());
        let samples = rec.rx.get_mut().unwrap().try_iter().collect::<Vec<_>>();
        if !rec.scopes.is_empty() {
            let plans = world.resource::<Schedules>();
            // OnEnter and OnExit are built lazily. Record each access graph
            // only once, after its first successful initialization.
            rec.scopes.retain(|&label| {
                let Some(plan) = plans.get(label) else {
                    return false;
                };
                if plan.systems_with_access().is_err() {
                    return true;
                }
                dump(world, plan);
                false
            });
        }
        if timeline() {
            let lanes: Vec<_> = samples.iter().map(|s| s.3).collect();
            println!("ECS_LANES {}", json!([state, rec.frame, lanes]));
        }
        let spans: Vec<_> = samples
            .into_iter()
            .map(|(id, a, b, _)| (id, a, b))
            .collect();
        println!("ECS_FRAME {}", json!([state, rec.frame, spans]));
        rec.frame += 1;
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[derive(Resource, Default)]
    struct Counter(u32);
    #[derive(Component)]
    struct Marker;
    fn enqueue(mut commands: Commands, mut n: ResMut<Counter>) {
        commands.spawn(Marker);
        n.0 += 1;
    }
    fn verify(q: Query<&Marker>, n: Res<Counter>) {
        assert_eq!(q.iter().count() as u32, n.0);
    }
    #[test]
    fn adapter_keeps_access_and_deferred_barrier() {
        let mut world = World::new();
        world.init_resource::<Counter>();
        let mut plan = Schedule::new(Update);
        plan.add_systems((enqueue, verify).chain());
        let (tx, rx) = channel();
        let mut n = 0;
        wrap(&mut plan, &tx, Instant::now(), &mut n);
        assert_eq!(n, 2);
        plan.run(&mut world);
        plan.run(&mut world);
        assert_eq!(rx.try_iter().count(), 4);
        let systems: Vec<_> = plan
            .systems_with_access()
            .unwrap()
            .filter(|(_, s)| s.name().contains("ecs_audit::tests"))
            .collect();
        assert!(!systems[0].1.access().is_compatible(systems[1].1.access()));
    }
}
