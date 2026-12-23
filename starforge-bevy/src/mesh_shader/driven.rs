//! GPU visibility and stable compaction for the ground camera's opaque bins.
//! Keep Bevy's phase ordering, pipeline and material bind groups. Only the
//! first item of a compatible run dispatches, using a GPU-written group count.
use super::*;
// Entity keys are internal IDs. These tables are repopulated and queried
// for the color view, depth prepass and directional cascades every frame.
use crate::rendering::reflections::SceneColor;
use bevy::platform::collections::{HashMap as EntityTable, hash_map::Entry};
use bevy::{
    core_pipeline::schedule::{Core3d, Core3dSystems},
    ecs::system::StaticSystemParam,
    render::{
        GpuResourceAppExt,
        batching::{GetBatchData, GetFullBatchData},
        diagnostic::RecordDiagnostics,
        renderer::{RenderAdapter, RenderContext, RenderQueue, ViewQuery},
        sync_world::MainEntity,
        view::ExtractedView,
    },
};

pub(super) fn install(app: &mut SubApp) {
    app.init_gpu_resource::<Driven>()
        .add_systems(
            Render,
            prepare.in_set(RenderSystems::PrepareResourcesCollectPhaseBuffers),
        )
        .add_systems(
            Core3d,
            compact.after(hiz::build).before(Core3dSystems::MainPass),
        );
}

const SHADER: &str = include_str!("driven.wgsl");
fn shader_source() -> String {
    let shared = include_str!("../../assets/shaders/geometry.wesl")
        .split_once("// BEGIN SHARED VISIBILITY")
        .unwrap()
        .1
        .split_once("// END SHARED VISIBILITY")
        .unwrap()
        .0;
    format!("{SHADER}\n{shared}")
}

struct Kernels {
    layout: BindGroupLayout,
    pipelines: [ComputePipeline; 3],
}
impl Kernels {
    fn new(device: &RenderDevice) -> Self {
        let module = device.create_and_validate_shader_module(ShaderModuleDescriptor {
            label: Some("Terrain visibility"),
            source: ShaderSource::Wgsl(shader_source().into()),
        });
        let ro = || storage_buffer_read_only_sized(false, None);
        let rw = || storage_buffer_sized(false, None);
        let layout = device.create_bind_group_layout(
            "Terrain compact",
            &BindGroupLayoutEntries::sequential(
                ShaderStages::COMPUTE,
                (
                    uniform_buffer::<ViewUniform>(true),
                    texture_2d(TextureSampleType::Float { filterable: false }),
                    ro(),
                    ro(),
                    ro(),
                    rw(),
                    rw(),
                    rw(),
                ),
            ),
        );
        let pl = device.create_pipeline_layout(&PipelineLayoutDescriptor {
            label: Some("Terrain compact"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 48,
        });
        let pipelines = ["classify", "scan", "scatter"].map(|name| {
            device.create_compute_pipeline(&RawComputePipelineDescriptor {
                label: Some(name),
                layout: Some(&pl),
                module: &module,
                entry_point: Some(name),
                compilation_options: default(),
                cache: None,
            })
        });
        Self { layout, pipelines }
    }
}

struct Run {
    vertex: Buffer,
    first: u32,
    end: u32,
}
#[derive(Clone, Copy)]
pub(super) enum Action {
    Leader {
        offset: u64,
        base: u32,
    },
    Depth {
        first: u32,
        meshes: u32,
        groups: u32,
    },
    Follower,
}
type DepthEntry = [[u8; 4]; 4];

// A shadow layer can be cleared by Bevy every frame. Cache only its
// immutable dispatch data, never the depth image or a visibility decision.
fn changed_entries<T: PartialEq>(old: &[T], new: &[T]) -> std::ops::Range<usize> {
    let first = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let end = if old.len() == new.len() {
        new.len()
            - old[first..]
                .iter()
                .zip(&new[first..])
                .rev()
                .take_while(|(a, b)| a == b)
                .count()
    } else {
        new.len()
    };
    first..end
}

// Only the compute inputs are reusable. Outputs and visibility always run
// again. A new allocation has no valid prefix even if all CPU words match.
macro_rules! upload_table {
    ($table:expr, $previous:expr, $device:expr, $queue:expr) => {{
        let table = &mut $table;
        let previous = &mut $previous;
        let old_id = table.buffer().map(Buffer::id);
        table.reserve(table.len().next_power_of_two(), $device);
        let range = if table.buffer().map(Buffer::id) == old_id {
            changed_entries(previous, table.values())
        } else {
            0..table.len()
        };
        let count = range.len();
        if count > 0 {
            table
                .write_buffer_range($queue, range.clone())
                .expect("reserved terrain input");
            if previous.len() < table.len() {
                previous.resize(table.len(), Default::default());
            }
            previous[range.clone()].copy_from_slice(&table.values()[range]);
        }
        previous.truncate(table.len());
        count
    }};
}

#[derive(Resource)]
pub(super) struct Driven {
    kernels: Option<Kernels>,
    grids: usize,
    jobs: RawBufferVec<[u32; 8]>,
    headers: RawBufferVec<[u32; 4]>,
    masks: UninitBufferVec<UVec4>,
    commands: UninitBufferVec<UVec4>,
    visible: UninitBufferVec<UVec4>,
    runs: Vec<Run>,
    actions: EntityTable<MainEntity, Action>,
    depth_actions: EntityTable<(Entity, MainEntity), Action>,
    instances: EntityTable<MainEntity, u32>,
    depth: Vec<DepthEntry>,
    last_jobs: Vec<[u32; 8]>,
    last_headers: Vec<[u32; 4]>,
    input_bytes: usize,
    last_depth: Vec<DepthEntry>,
    last_region: Option<(BufferId, u32)>,
    prepass_count: usize,
    shadow_candidates: usize,
    uploaded_entries: usize,
    depth_enabled: bool,
    owner: Option<Entity>,
    ready: Option<Entity>,
    max_items: usize,
    log: bool,
}
impl FromWorld for Driven {
    fn from_world(world: &mut World) -> Self {
        let d = world.resource::<RenderDevice>();
        let limits = d.limits();
        let flags = world
            .resource::<RenderAdapter>()
            .get_downlevel_capabilities()
            .flags;
        let enabled = !std::env::args().any(|a| {
            matches!(
                a.as_str(),
                "--no-gpu-driven" | "--no-terrain-hiz" | "--no-terrain-meshlets"
            )
        }) && flags
            .contains(DownlevelFlags::INDIRECT_EXECUTION | DownlevelFlags::COMPUTE_SHADERS)
            && limits.max_storage_buffers_per_shader_stage >= 6
            && limits.max_compute_invocations_per_workgroup >= 64
            && limits.max_compute_workgroup_size_x >= 64;
        if std::env::args().any(|a| a == "--gpu-timings") {
            let f = d.features();
            println!(
                "STARFORGE GPU driven enabled={enabled}, timestamp encoder={} pass={}",
                f.contains(WgpuFeatures::TIMESTAMP_QUERY_INSIDE_ENCODERS),
                f.contains(WgpuFeatures::TIMESTAMP_QUERY_INSIDE_PASSES)
            );
        }
        let mut visible = UninitBufferVec::new(BufferUsages::STORAGE);
        visible.add();
        visible.write_buffer(d);
        Self {
            kernels: enabled.then(|| Kernels::new(d)),
            grids: 0,
            jobs: RawBufferVec::new(BufferUsages::STORAGE),
            headers: RawBufferVec::new(BufferUsages::STORAGE),
            masks: UninitBufferVec::new(BufferUsages::STORAGE),
            commands: UninitBufferVec::new(BufferUsages::STORAGE | BufferUsages::INDIRECT),
            visible,
            runs: default(),
            actions: default(),
            depth_actions: default(),
            instances: default(),
            depth: default(),
            last_jobs: default(),
            last_headers: default(),
            input_bytes: 0,
            last_depth: default(),
            last_region: None,
            prepass_count: 0,
            shadow_candidates: 0,
            uploaded_entries: 0,
            depth_enabled: !std::env::args().any(|a| a == "--no-depth-batching"),
            owner: None,
            ready: None,
            max_items: (limits.max_storage_buffer_binding_size as usize / 64)
                .min(limits.max_compute_workgroups_per_dimension as usize * 64),
            log: std::env::args().any(|a| a == "--gpu-timings"),
        }
    }
}
impl Driven {
    pub(super) fn buffer(&self) -> &Buffer {
        self.visible.buffer().unwrap()
    }
    pub(super) fn indirect(&self) -> &Buffer {
        self.commands.buffer().unwrap()
    }
    pub(super) fn depth_action(&self, view: Entity, entity: MainEntity) -> Option<Action> {
        self.depth_actions.get(&(view, entity)).copied()
    }
    pub(super) fn action(&self, view: Entity, entity: MainEntity) -> Option<Action> {
        if self.ready != Some(view) {
            return None;
        }
        self.actions.get(&entity).copied()
    }
}

// RenderMeshBufferInfo::Indexed counts indices. One quad is two
// triangles and each mesh workgroup emits up to 32 triangles.
fn meshlet_count(indices: u32) -> u32 {
    indices.div_ceil(32 * 3)
}

fn fits(current: u32, count: u32, limit: u32) -> bool {
    count > 0 && count <= limit && current <= limit - count
}

#[allow(clippy::too_many_arguments)]
fn prepare(
    mut state: ResMut<Driven>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    views: Query<(Entity, &ExtractedView, &SceneColor)>,
    opaque: Res<ViewBinnedRenderPhases<Opaque3d>>,
    depth_phases: (
        Res<ViewBinnedRenderPhases<Opaque3dPrepass>>,
        Res<ViewBinnedRenderPhases<Shadow>>,
        Query<(Entity, &ExtractedView, &LightEntity)>,
    ),
    mut uniforms: ResMut<BatchedInstanceBuffer<MeshUniform>>,
    meshes: Res<RenderAssets<RenderMesh>>,
    param: StaticSystemParam<<MeshPipeline as GetBatchData>::Param>,
    geo: Res<Geometry>,
    cache: Res<PipelineCache>,
) {
    let s = &mut *state;
    s.ready = None;
    s.owner = None;
    s.depth_actions.clear();
    s.instances.clear();
    s.depth.clear();
    s.runs.clear();
    s.actions.clear();
    s.grids = 0;
    s.jobs.clear();
    s.headers.clear();
    s.visible.clear();
    s.masks.clear();
    s.commands.clear();
    if s.kernels.is_none() || !matches!(uniforms.0, GpuArrayBuffer::Storage(_)) {
        return;
    }
    let Ok((entity, view, scene)) = views.single() else {
        return;
    };
    if scene.image.is_none() {
        return;
    }
    let param = param.into_inner();
    let instances = &param.0;
    let allocator = &param.2;
    let limit = geo.max_dimension.min(geo.max_total);
    let mut total = 0u32;
    // In CPU batching mode Bevy keeps the final per-phase instance ranges
    // private. Append matching uniforms using the same builder before flush.
    // Restrict merging to one-entity bins in consecutive equal batch sets.
    macro_rules! collect {
        ($phases:expr, $id:expr, $view:expr, $depth:expr) => {
            if let Some(phase) = $phases.get(&$view.retained_view_entity) {
                let mut leader = None;
                let mut prev = None;
                let mut size = 0;
                for ((key, _), bin) in &phase.batchable_meshes {
                    let previous = prev.take();
                    if bin.entities().len() != 1 {
                        continue;
                    }
                    let main = *bin.entities().keys().next().unwrap();
                    let Some(info) = instances.render_mesh_queue_data(main) else {
                        continue;
                    };
                    let asset = info.mesh_asset_id();
                    let tag = info.tag();
                    let grid = tag >> 24 == crate::lod::GRID_TAG >> 24;
                    let Some(mesh) = meshes.get(asset) else {
                        continue;
                    };
                    let RenderMeshBufferInfo::Indexed {
                        count,
                        index_format,
                    } = mesh.buffer_info
                    else {
                        continue;
                    };
                    let faces = if grid { count / 4 } else { count / 6 };
                    let groups = if grid {
                        faces.div_ceil(16)
                    } else {
                        meshlet_count(count)
                    };
                    let first_bounds = if grid { (tag >> 9) & 32767 } else { faces * 4 };
                    if grid
                        && (count % 4 != 0
                            || groups == 0
                            || groups != tag & 511
                            || first_bounds + groups * 2 != mesh.vertex_count)
                        || !grid && meshlet::field(count, mesh.vertex_count) == 0
                        || !geo.pipelines.contains_key(&key.pipeline)
                    {
                        continue;
                    }
                    let (Some(v), Some(i)) = (
                        allocator.mesh_vertex_slice(&asset),
                        allocator.mesh_index_slice(&asset),
                    ) else {
                        continue;
                    };
                    let layout = mesh.layout.0.layout();
                    let Some(pos) = mesh
                        .layout
                        .0
                        .attribute_ids()
                        .iter()
                        .position(|a| *a == Mesh::ATTRIBUTE_POSITION.id)
                    else {
                        continue;
                    };
                    if layout.attributes[pos].format != VertexFormat::Float32x3 {
                        continue;
                    }
                    let stride = (layout.array_stride / 4) as u32;
                    let bounds = (v.range.start + first_bounds) * stride
                        + layout.attributes[pos].offset as u32 / 4;

                    if groups > limit
                        || total as usize + s.depth.len() + if $depth { 1 } else { groups as usize }
                            > s.max_items
                    {
                        continue;
                    }
                    let bits = if index_format == IndexFormat::Uint16 {
                        16
                    } else {
                        32
                    };
                    let new_batch = previous != Some(key) || !fits(size, groups, limit);
                    let instance = match s.instances.entry(main) {
                        Entry::Occupied(slot) => *slot.get(),
                        Entry::Vacant(slot) => {
                            let Some(data) = MeshPipeline::get_binned_batch_data(&param, main)
                            else {
                                continue;
                            };
                            if !grid && data.tag != QUAD_TAG.value {
                                continue;
                            }
                            *slot.insert(uniforms.0.push(data).index)
                        }
                    };
                    if $depth {
                        // A sorted end-exclusive prefix per mesh lets depth producers
                        // dispatch a whole run without sampling Hi-Z or expanding it
                        // into one CPU descriptor per meshlet. Share the uniform
                        // across the colour pass, prepass and every shadow cascade.
                        if new_batch {
                            size = 0;
                            leader = Some((main, s.depth.len() as u32));
                        } else {
                            s.depth_actions.insert(($id, main), Action::Follower);
                        }
                        size += groups;
                        let (head, start) = leader.unwrap();
                        s.depth.push(
                            [instance, i.range.start, faces | (bits << 24), size]
                                .map(u32::to_ne_bytes),
                        );
                        s.depth_actions.insert(
                            ($id, head),
                            Action::Depth {
                                first: total + start,
                                meshes: s.depth.len() as u32 - start,
                                groups: size,
                            },
                        );
                        prev = Some(key);
                        continue;
                    }
                    s.grids += usize::from(grid);
                    let curved = grid
                        || cache
                            .get_render_pipeline_descriptor(key.pipeline)
                            .vertex
                            .shader_defs
                            .contains(&"CURVED_LAND".into());
                    let first = s.jobs.len() as u32;
                    if new_batch {
                        size = 0;
                        s.actions.insert(
                            main,
                            Action::Leader {
                                offset: s.headers.len() as u64 * 16,
                                base: total,
                            },
                        );
                        s.headers.push([first, first, total, 0]);
                    } else {
                        s.actions.insert(main, Action::Follower);
                    }
                    let batch = s.headers.len() - 1;

                    for start in (0..groups).step_by(64) {
                        s.jobs.push([
                            instance,
                            i.range.start,
                            bounds,
                            stride,
                            start,
                            faces,
                            bits | ((curved as u32) << 8) | ((grid as u32) << 9),
                            batch as u32,
                        ]);
                    }
                    let end = s.jobs.len() as u32;
                    s.headers.values_mut()[batch][1] = end;
                    if let Some(last) = s.runs.last_mut()
                        && last.vertex.id() == v.buffer.id()
                    {
                        last.end = end;
                    } else {
                        s.runs.push(Run {
                            vertex: v.buffer.clone(),
                            first,
                            end,
                        });
                    }
                    prev = Some(key);
                    size += groups;
                    total += groups;
                }
            }
        };
    }
    collect!(opaque, entity, view, false);
    // Keep masked foliage on Bevy's own per-bin instances in BOTH camera
    // passes. Merging cutouts left depth-only crowns in the coastal view
    // during streaming. Direct mesh dispatch still tests meshlet bounds.
    if total == 0 {
        return;
    }
    // The tail is disjoint from every compute output, including fully
    // visible batches. Shadow and camera passes never depend on each other.
    if s.depth_enabled {
        let (solid, shadows, lights) = depth_phases;
        if geo.prepass_meshlets {
            collect!(solid, entity, view, true);
        }
        s.prepass_count = s.depth.len();
        s.shadow_candidates = 0;
        if geo.shadow_meshlets {
            for (id, light_view, light) in &lights {
                if matches!(light, LightEntity::Directional { .. }) {
                    if s.log
                        && let Some(phase) = shadows.get(&light_view.retained_view_entity)
                    {
                        s.shadow_candidates += phase.batchable_meshes.len();
                    }
                    collect!(shadows, id, light_view, true);
                }
            }
        }
    }
    s.owner = Some(entity);
    // Grow geometrically while streaming the LOD rings. Resizing visible
    // invalidates the shared slab bindings, so avoid exact-size churn.
    s.visible.reserve(
        (total as usize + s.depth.len()).next_power_of_two(),
        &device,
    );
    s.masks.reserve(s.jobs.len().next_power_of_two(), &device);
    s.commands
        .reserve(s.headers.len().next_power_of_two(), &device);
    s.input_bytes = 32 * upload_table!(s.jobs, s.last_jobs, &device, &queue)
        + 16 * upload_table!(s.headers, s.last_headers, &device, &queue);
    s.masks.add_multiple(s.jobs.len());
    s.commands.add_multiple(s.headers.len());
    s.visible.add_multiple(total as usize + s.depth.len());
    s.masks.write_buffer(&device);
    s.commands.write_buffer(&device);
    s.visible.write_buffer(&device);
    // The head is overwritten by GPU scatter. An offset change may
    // overlap last frame's head, so invalidate even on a buffer-id match.
    let region = (s.buffer().id(), total);
    let changed = if s.last_region == Some(region) {
        changed_entries(&s.last_depth, &s.depth)
    } else {
        0..s.depth.len()
    };
    s.uploaded_entries = changed.len();
    if !changed.is_empty() {
        queue.write_buffer(
            s.buffer(),
            (total as u64 + changed.start as u64) * 16,
            s.depth[changed].as_flattened().as_flattened(),
        );
    }
    s.last_region = Some(region);
    std::mem::swap(&mut s.depth, &mut s.last_depth);
}

#[derive(Default)]
struct ComputeBindings {
    shared: Option<([BufferId; 6], TextureViewId)>,
    groups: HashMap<BufferId, BindGroup>,
}

#[allow(clippy::too_many_arguments)]
fn compact(
    mut state: ResMut<Driven>,
    hiz: Res<hiz::HiZ>,
    curve: Res<Curve>,
    device: Res<RenderDevice>,
    uniforms: Res<ViewUniforms>,
    view: ViewQuery<(&ExtractedView, &ViewUniformOffset)>,
    mut ctx: RenderContext,
    mut frame: Local<u64>,
    mut cache: Local<ComputeBindings>,
) {
    let entity = view.entity();
    if state.owner != Some(entity) || hiz.ready != Some(entity) {
        return;
    }
    let (view, offset) = view.into_inner();
    let Some(binding) = uniforms.uniforms.binding() else {
        return;
    };
    let s = &*state;
    let k = s.kernels.as_ref().unwrap();
    let limit = device.limits().max_compute_workgroups_per_dimension;
    let diagnostics = ctx.diagnostic_recorder();
    let mut words = [0u32; 12];
    words[1] = s.headers.len() as u32;
    words[2] = (view.viewport.z as f32).to_bits();
    words[3] = (view.viewport.w as f32).to_bits();
    words[4..].copy_from_slice(&curve.0);
    let shared = Some((
        [
            uniforms.uniforms.buffer().unwrap().id(),
            s.jobs.buffer().unwrap().id(),
            s.headers.buffer().unwrap().id(),
            s.masks.buffer().unwrap().id(),
            s.commands.buffer().unwrap().id(),
            s.buffer().id(),
        ],
        hiz.view.id(),
    ));
    if cache.shared != shared {
        cache.groups.clear();
        cache.shared = shared;
    }
    cache
        .groups
        .retain(|id, _| s.runs.iter().any(|r| r.vertex.id() == *id));
    for run in &s.runs {
        cache.groups.entry(run.vertex.id()).or_insert_with(|| {
            device.create_bind_group(
                "Terrain compact",
                &k.layout,
                &BindGroupEntries::sequential((
                    binding.clone(),
                    &hiz.view,
                    run.vertex.as_entire_binding(),
                    s.jobs.binding().unwrap(),
                    s.headers.binding().unwrap(),
                    s.masks.binding().unwrap(),
                    s.commands.binding().unwrap(),
                    s.visible.binding().unwrap(),
                )),
            )
        });
    }
    for (stage, name) in ["terrain_classify", "terrain_scan", "terrain_scatter"]
        .into_iter()
        .enumerate()
    {
        let diagnostics = diagnostics.as_deref();
        let span = diagnostics.time_span(ctx.command_encoder(), name);
        let mut pass = ctx
            .command_encoder()
            .begin_compute_pass(&ComputePassDescriptor {
                label: Some(name),
                timestamp_writes: None,
            });
        pass.set_pipeline(&k.pipelines[stage]);
        for run in &s.runs {
            let group = &cache.groups[&run.vertex.id()];
            pass.set_bind_group(0, group, &[offset.offset]);
            let (mut start, end) = match stage {
                0 => (run.first, run.end),
                1 => (0, words[1].div_ceil(64)),
                _ => (0, s.jobs.len() as u32),
            };
            while start < end {
                words[0] = start;
                pass.set_immediates(0, words.map(u32::to_ne_bytes).as_flattened());
                let n = (end - start).min(limit);
                pass.dispatch_workgroups(n, 1, 1);
                start += n;
            }
            if stage != 0 {
                break;
            }
        }
        drop(pass);
        span.end(ctx.command_encoder());
    }
    if *frame == 0 || (s.log && (*frame < 48 || (*frame).is_multiple_of(60))) {
        println!(
            "STARFORGE GPU driven: {} terrain bins -> {} indirect draws, {} candidate meshlets, {} outer grids",
            s.actions.len(),
            s.headers.len(),
            s.visible.len() - s.last_depth.len(),
            s.grids
        );
        if s.log {
            println!(
                "STARFORGE GPU tables bytes={} full={}",
                s.input_bytes,
                32 * s.jobs.len() + 16 * s.headers.len()
            );
        }
        println!(
            "STARFORGE GPU depth: {} prepass + {} directional bins -> {} draws, {} descriptors uploaded, {} batchable shadow bins",
            s.prepass_count,
            s.last_depth.len() - s.prepass_count,
            s.depth_actions
                .values()
                .filter(|a| matches!(a, Action::Depth { .. }))
                .count(),
            s.uploaded_entries,
            s.shadow_candidates
        );
    }
    *frame += 1;
    state.ready = Some(entity);
}

// A merged bin has no draw of its own. Stop before Bevy resolves the
// material and view bind groups for every follower.
pub(super) struct SkipMerged<const MAIN: bool>;
impl<P: PhaseItem, const MAIN: bool> RenderCommand<P> for SkipMerged<MAIN> {
    type Param = SRes<Driven>;
    type ViewQuery = Entity;
    type ItemQuery = ();
    fn render<'w>(
        item: &P,
        view: ROQueryItem<'w, '_, Self::ViewQuery>,
        _: Option<()>,
        state: SystemParamItem<'w, '_, Self::Param>,
        _: &mut TrackedRenderPass<'w>,
    ) -> RenderCommandResult {
        if matches!(
            if MAIN {
                state.action(view, item.main_entity())
            } else {
                state.depth_action(view, item.main_entity())
            },
            Some(Action::Follower)
        ) {
            RenderCommandResult::Skip
        } else {
            RenderCommandResult::Success
        }
    }
}

#[cfg(test)]
mod tests;
