//! All 3D material passes use mesh workgroups. Keep Bevy's material specialization,
//! sorting and fragment stages, and read the allocator's slabs without a second upload.
use bevy::{
    core_pipeline::{
        core_3d::{AlphaMask3d, Opaque3d, Transparent3d},
        deferred::{AlphaMask3dDeferred, Opaque3dDeferred},
        prepass::{AlphaMask3dPrepass, Opaque3dPrepass},
    },
    ecs::{
        query::ROQueryItem,
        system::{ReadOnlySystemParam, SystemParamItem, lifetimeless::SRes},
    },
    material::descriptor::{MeshPipelineDescriptor, MeshState},
    pbr::*,
    prelude::*,
    render::{
        Extract, ExtractSchedule, Render, RenderApp, RenderStartup, RenderSystems,
        batching::gpu_preprocessing::{GpuPreprocessingMode, GpuPreprocessingSupport},
        batching::no_gpu_preprocessing::BatchedInstanceBuffer,
        mesh::{
            MeshMetadataFallbackBuffer, RenderMesh, RenderMeshBufferInfo,
            allocator::{MeshAllocator, MeshAllocatorSettings},
        },
        render_asset::{ExtractedAssets, RenderAssets},
        render_phase::*,
        render_resource::{binding_types::*, *},
        renderer::RenderDevice,
        view::{ViewUniform, ViewUniformOffset, ViewUniforms},
    },
    shader::ShaderDefVal,
};
use std::collections::HashMap;
mod budget;
pub(crate) use budget::DetailBudget;
mod cluster;
mod driven;
mod hiz;
mod horizon;
pub(crate) mod meshlet;
mod profile;

// Only meshes with four consecutive vertices and six indices per face may opt in.
// The first index of each face is the base, including both AO diagonals.
pub(crate) const QUAD_TAG: bevy::mesh::MeshTag = bevy::mesh::MeshTag::new(0x51554144);

pub struct MeshShaderPlugin;
type Forward = (
    driven::SkipMerged<true>,
    SetMeshViewBindGroup<0>,
    SetMeshViewBindingArrayBindGroup<1>,
    SetMaterialBindGroup<3>,
    Dispatch<true>,
);
type Prepass = (
    driven::SkipMerged<false>,
    SetPrepassViewBindGroup<0>,
    SetPrepassViewEmptyBindGroup<1>,
    SetMaterialBindGroup<3>,
    Dispatch<false>,
);
type Depth = (
    driven::SkipMerged<false>,
    SetPrepassViewBindGroup<0>,
    SetPrepassViewEmptyBindGroup<1>,
    SetPrepassEmptyMaterialBindGroup<3>,
    Dispatch<false>,
);

// Material preparation resolves its draw IDs by these type keys.
fn register<P: PhaseItem, Key: 'static, C: RenderCommand<P> + Send + Sync + 'static>(
    world: &mut World,
) where
    C::Param: ReadOnlySystemParam,
{
    let draw = RenderCommandState::<P, C>::new(world);
    world
        .resource::<DrawFunctions<P>>()
        .write()
        .add_with::<Key, _>(draw);
}
impl Plugin for MeshShaderPlugin {
    fn build(&self, app: &mut App) {
        let profile = std::env::args().any(|a| a == "--frame-profile");
        if profile || std::env::args().any(|a| a == "--gpu-timings") {
            if !app.is_plugin_added::<bevy::render::diagnostic::RenderDiagnosticsPlugin>() {
                app.add_plugins(bevy::render::diagnostic::RenderDiagnosticsPlugin);
            }
            if profile {
                profile::install(app);
            } else {
                app.add_systems(Update, log_gpu);
            }
        }
        let shader = app
            .world()
            .resource::<AssetServer>()
            .load("shaders/geometry.wesl");
        let surface = app
            .world()
            .resource::<AssetServer>()
            .load("shaders/virtual_surface.wesl");
        horizon::install(app);
        budget::install(app);
        let render = app.sub_app_mut(RenderApp);
        hiz::install(render);
        driven::install(render);
        let world = render.world_mut();
        let mut allocator = world.resource_mut::<MeshAllocatorSettings>();
        allocator.extra_buffer_usages |= BufferUsages::STORAGE;
        // Amortize growth across the initial LOD batches. Keep pooled pages
        // small enough for the storage binding limit and reuse freed ranges.
        allocator.min_slab_size = 2 * 1024 * 1024;
        allocator.growth_factor = 2.;
        allocator.max_slab_size = 64 * 1024 * 1024;
        allocator.large_threshold = allocator.max_slab_size;
        register::<Opaque3d, DrawMaterial, Forward>(world);
        register::<AlphaMask3d, DrawMaterial, Forward>(world);
        register::<Transparent3d, DrawMaterial, Forward>(world);
        register::<Transmissive3d, DrawMaterial, Forward>(world);
        register::<Shadow, DrawPrepass, Prepass>(world);
        register::<Shadow, DrawDepthOnlyPrepass, Depth>(world);
        register::<Opaque3dPrepass, DrawPrepass, Prepass>(world);
        register::<Opaque3dPrepass, DrawDepthOnlyPrepass, Depth>(world);
        register::<AlphaMask3dPrepass, DrawPrepass, Prepass>(world);
        register::<Opaque3dDeferred, DrawPrepass, Prepass>(world);
        register::<AlphaMask3dDeferred, DrawPrepass, Prepass>(world);
        render
            .insert_resource(Geometry::new(shader, surface))
            .init_resource::<Curve>()
            .add_systems(
                RenderStartup,
                check_device.after(bevy::render::init_gpu_resource::<GpuPreprocessingSupport>),
            )
            .add_systems(ExtractSchedule, extract_curve)
            .add_systems(
                Render,
                (specialize, bind_slabs)
                    .chain()
                    .in_set(RenderSystems::PrepareBindGroups),
            );
    }
}
fn check_device(
    mut geo: ResMut<Geometry>,
    device: Res<RenderDevice>,
    mut preprocessing: ResMut<GpuPreprocessingSupport>,
) {
    // Mesh dispatch consumes direct instance ranges. Bevy refreshes this
    // capability resource on every device initialization, including recovery.
    preprocessing.max_supported_mode = GpuPreprocessingMode::None;
    geo.scanned = 0;
    geo.pipelines.clear();
    geo.water.clear();
    geo.bindings = default();
    let limits = device.limits();
    geo.max_dimension = limits.max_mesh_workgroups_per_dimension;
    geo.max_total = limits.max_mesh_workgroup_total_count;
    assert!(
        device
            .features()
            .contains(WgpuFeatures::EXPERIMENTAL_MESH_SHADER | WgpuFeatures::IMMEDIATES)
            && limits.max_immediate_size >= 48
            && limits.max_mesh_output_vertices >= 96
            && limits.max_mesh_output_primitives >= 32
            && limits.max_mesh_invocations_per_workgroup >= 32
            && limits.max_mesh_invocations_per_dimension >= 32
            && geo.max_dimension > 0
            && geo.max_total > 0,
        "STARFORGE requires mesh shaders and 48-byte immediates. Device features: {:?}, limits: {:?}",
        device.features(),
        limits
    );
    println!("STARFORGE Mesh Shader enabled");
}
#[derive(Resource, Default)]
struct Curve([u32; 8], u32);
fn extract_curve(
    mut curve: ResMut<Curve>,
    budget: Extract<Res<DetailBudget>>,
    frame: Extract<Option<Res<crate::planet_scale::PlanetVisualFrame>>>,
) {
    // All passes get one snapshot. Direct grids have free bits above
    // their index format. Indirect lists supply their own instance IDs.
    curve.1 = 8u32.saturating_sub(budget.limit as u32);
    if let Some(f) = frame.as_ref() {
        curve.0 = [
            f.center.x,
            f.center.y,
            f.center.z,
            f.radius,
            f.datum_y,
            f.flat_radius,
            f.full_radius,
            f.curvature,
        ]
        .map(f32::to_bits);
    }
}
// Bevy swaps current and previous skin buffers each frame. Keep both
// permutations. Moving a mesh to another slab only changes its binding key.
// Track additions on both slots so the inactive permutation catches up.
#[derive(Default)]
struct SlabBindings {
    shared: Option<([BufferId; 5], TextureViewId, BufferId)>,
    groups: HashMap<[BufferId; 3], BindGroup>,
    pending: std::collections::HashSet<AssetId<Mesh>>,
    dirty_frames: u8,
}

#[derive(Resource)]
pub(crate) struct Geometry {
    water: std::collections::HashSet<CachedRenderPipelineId>,
    prepass_meshlets: bool,
    shadow_meshlets: bool,
    shader: Handle<Shader>,
    surface: Handle<Shader>,
    layout: BindGroupLayoutDescriptor,
    pipelines: HashMap<CachedRenderPipelineId, CachedRenderPipelineId>,
    scanned: usize,
    max_dimension: u32,
    max_total: u32,
    bindings: [SlabBindings; 2],
}
impl Geometry {
    pub(crate) fn samples_scene_color(&self, pipeline: CachedRenderPipelineId) -> bool {
        // Unknown pipelines must not cause a stale snapshot on their first frame.
        !self.pipelines.contains_key(&pipeline) || self.water.contains(&pipeline)
    }

    fn new(shader: Handle<Shader>, surface: Handle<Shader>) -> Self {
        let storage = || storage_buffer_read_only_sized(false, None);
        // Keep Bevy's mesh, skin and metadata slots (0, 1, 6, 9). The standard
        // view group lacks MESH visibility, so bind the same view at slot 10.
        let layout = BindGroupLayoutDescriptor::new(
            "starforge geometry",
            &BindGroupLayoutEntries::with_indices(
                ShaderStages::MESH,
                (
                    (
                        0,
                        storage().visibility(ShaderStages::MESH | ShaderStages::FRAGMENT),
                    ),
                    (1, storage()),
                    (6, storage()),
                    (
                        9,
                        storage().visibility(ShaderStages::MESH | ShaderStages::FRAGMENT),
                    ),
                    (10, uniform_buffer::<ViewUniform>(true)),
                    (
                        11,
                        storage().visibility(ShaderStages::MESH | ShaderStages::FRAGMENT),
                    ),
                    (12, storage()),
                    (14, storage()),
                    (
                        13,
                        texture_2d(TextureSampleType::Float { filterable: false }),
                    ),
                ),
            ),
        );
        Self {
            water: default(),
            prepass_meshlets: !std::env::args().any(|a| a == "--no-prepass-meshlets"),
            shadow_meshlets: !std::env::args().any(|a| a == "--no-shadow-meshlets"),
            shader,
            surface,
            layout,
            pipelines: default(),
            scanned: 0,
            max_dimension: 0,
            max_total: 0,
            bindings: default(),
        }
    }
}
// Vertex pulling bypasses fixed-function vertex fetch. Bevy's compression
// flags describe its own remapping (e.g. octahedral normals); SOL also uses
// normalized storage for attributes already in their final coordinate space.
fn vertex_decode(name: &str, format: VertexFormat) -> Option<&'static str> {
    match (name, format) {
        ("NORMAL", VertexFormat::Snorm8x4) => Some("SNORM8_NORMAL"),
        ("NORMAL", VertexFormat::Snorm16x4) => Some("SNORM16_NORMAL"),
        ("TANGENT", VertexFormat::Snorm16x4) => Some("SNORM16_TANGENT"),
        ("UV", VertexFormat::Unorm16x2) => Some("UNORM16_UV"),
        ("COLOR", VertexFormat::Unorm8x4) => Some("UNORM8_COLOR"),
        ("COLOR", VertexFormat::Float16x4) => Some("HALF_COLOR"),
        (_, VertexFormat::Uint16x4) => Some("JOINTS16"),
        (
            _,
            VertexFormat::Float32x2
            | VertexFormat::Float32x3
            | VertexFormat::Float32x4
            | VertexFormat::Uint32x4
            | VertexFormat::Snorm16x4
            | VertexFormat::Unorm16x2
            | VertexFormat::Snorm16x2,
        ) => None,
        _ => panic!("unsupported mesh attribute {name}: {format:?}"),
    }
}

fn specialize(mut cache: ResMut<PipelineCache>, mut geo: ResMut<Geometry>) {
    // Material specialization queues descriptors before PrepareBindGroups.
    // Flush them here so the matching mesh pipeline can be queued this frame.
    cache.process_queue();
    for (id, pipeline) in cache.pipelines().enumerate().skip(geo.scanned) {
        geo.scanned = id + 1;
        let PipelineDescriptor::RenderPipelineDescriptor(base) = &pipeline.descriptor else {
            continue;
        };
        if base.layout.len() != 4
            || base.vertex.buffers.len() != 1
            || !base.vertex.shader_defs.contains(&"VERTEX_POSITIONS".into())
        {
            continue;
        }
        assert_eq!(base.primitive.topology, PrimitiveTopology::TriangleList);
        let vertex = &base.vertex.buffers[0];
        let mut defs = base.vertex.shader_defs.clone();
        if base
            .depth_stencil
            .as_ref()
            .is_some_and(|s| s.depth_write_enabled == Some(false))
        {
            defs.push("TRANSPARENT_SURFACE".into());
        }
        if defs.contains(&"LOCAL_WATER".into()) || defs.contains(&"CURVED_WATER".into()) {
            geo.water.insert(CachedRenderPipelineId::new(id));
        }
        let prepass = defs.contains(&"PREPASS_PIPELINE".into());
        // Shader locations differ between Bevy's prepass/io and render/forward_io.
        // Use the actual slab offsets, including attributes omitted by a pass.
        let names = if prepass {
            [
                "POS", "UV", "UV2", "NORMAL", "TANGENT", "JOINTS", "WEIGHTS", "COLOR",
            ]
        } else {
            [
                "POS", "NORMAL", "UV", "UV2", "TANGENT", "COLOR", "JOINTS", "WEIGHTS",
            ]
        };
        defs.push(ShaderDefVal::UInt(
            "STRIDE".into(),
            (vertex.array_stride / 4) as u32,
        ));
        for a in &vertex.attributes {
            let name = names[a.shader_location as usize];
            defs.push(ShaderDefVal::UInt(
                format!("OFFSET_{name}").into(),
                (a.offset / 4) as u32,
            ));
            if let Some(flag) = vertex_decode(name, a.format) {
                defs.push(flag.into());
            }
        }
        // Only packed, untextured opaque curved meshes use virtual terrain.
        // Inject the varying without allocating a UV stream on the CPU.
        let mut fragment = base.fragment.clone();
        if !prepass
            && defs.contains(&"CURVED_LAND".into())
            && !defs.contains(&"TRANSPARENT_SURFACE".into())
            && defs.contains(&"HALF_COLOR".into())
            && !defs.contains(&"VERTEX_UVS_A".into())
            && vertex.array_stride == 24
            && let Some(f) = &mut fragment
        {
            defs.extend([
                ShaderDefVal::from("VIRTUAL_LAND"),
                ShaderDefVal::from("VERTEX_UVS_A"),
            ]);
            if std::env::args().any(|a| a == "--lod-log") {
                println!("HORIZON-VT packed grid pipeline={id}");
            }
            f.shader = geo.surface.clone();
            f.entry_point = Some("fragment".into());
            f.shader_defs.push("VERTEX_UVS_A".into());
        }
        let mut layout = base.layout.clone();
        layout[2] = geo.layout.clone();
        let mesh = cache.queue_mesh_pipeline(MeshPipelineDescriptor {
            label: Some("Starforge geometry".into()),
            layout,
            immediate_size: 48,
            task: None,
            mesh: MeshState {
                shader: geo.shader.clone(),
                shader_defs: defs,
                entry_point: Some("emit_geometry".into()),
                ..default()
            },
            primitive: base.primitive,
            depth_stencil: base.depth_stencil.clone(),
            multisample: base.multisample,
            fragment,
            zero_initialize_workgroup_memory: true,
        });
        geo.pipelines.insert(CachedRenderPipelineId::new(id), mesh);
    }
}

#[allow(clippy::too_many_arguments)]
fn bind_slabs(
    mut geo: ResMut<Geometry>,
    device: Res<RenderDevice>,
    cache: Res<PipelineCache>,
    allocator: Res<MeshAllocator>,
    meshes: Res<RenderAssets<RenderMesh>>,
    extracted: Res<ExtractedAssets<RenderMesh>>,
    instances: Res<BatchedInstanceBuffer<MeshUniform>>,
    views: Res<ViewUniforms>,
    skins: Res<SkinUniforms>,
    fallback: Res<MeshMetadataFallbackBuffer>,
    hiz: Res<hiz::HiZ>,
    driven: Res<driven::Driven>,
) {
    let growth = !allocator.keys_displaced_by_slab_growth().is_empty();
    if growth
        || meshes.is_changed()
        || !extracted.added.is_empty()
        || !extracted.modified.is_empty()
    {
        for slot in &mut geo.bindings {
            // Include metadata slab moves, which the vertex/index iterator omits.
            // A growth retires a potentially large buffer, so release it now.
            if growth {
                *slot = default();
                continue;
            }
            slot.dirty_frames = slot.dirty_frames.saturating_add(1);
            slot.pending.extend(extracted.added.iter().copied());
            slot.pending.extend(extracted.modified.iter().copied());
            if slot.dirty_frames >= 64 {
                // Sweep stale bindings after removals even if a slot is dormant.
                *slot = default();
            }
        }
    }
    let (Some(instance), Some(view)) =
        (instances.instance_data_binding(), views.uniforms.binding())
    else {
        geo.bindings = default();
        return;
    };
    // The storage binding covers the entire instance buffer. ViewUniform
    // has fixed size, offset zero and a per-draw dynamic offset. Rewriting
    // their contents doesn't invalidate a bind group. Never cache a dynamic
    // uniform instance range whose size could depend on the batch.
    let shared = match (&instances.0, views.uniforms.buffer()) {
        (GpuArrayBuffer::Storage(data), Some(uniforms)) => data.buffer().map(|b| {
            [
                b.id(),
                uniforms.id(),
                skins.current_buffer.id(),
                skins.prev_buffer.id(),
                fallback.buffer.id(),
            ]
        }),
        _ => None,
    };
    let shared = shared.map(|buffers| (buffers, hiz.view.id(), driven.buffer().id()));
    if shared.is_some() && geo.bindings[0].shared != shared {
        geo.bindings.swap(0, 1);
    }
    let rebuild = shared.is_none() || geo.bindings[0].shared != shared;
    if !rebuild && geo.bindings[0].pending.is_empty() {
        return;
    }
    let layout = cache.get_bind_group_layout(&geo.layout);
    let slot = &mut geo.bindings[0];
    if rebuild {
        slot.shared = shared;
        slot.groups.clear();
        slot.pending.clear();
        slot.dirty_frames = 0;
    }
    let mut bind = |id| {
        let Some(v) = allocator.mesh_vertex_slice(&id) else {
            return;
        };
        let i = allocator
            .mesh_index_slice(&id)
            .map_or(v.buffer, |s| s.buffer);
        let m = allocator
            .mesh_metadata_slice(&id)
            .map_or(&fallback.buffer, |s| s.buffer);
        slot.groups
            .entry([v.buffer.id(), i.id(), m.id()])
            .or_insert_with(|| {
                device.create_bind_group(
                    "geometry slabs",
                    &layout,
                    &BindGroupEntries::with_indices((
                        (0, instance.clone()),
                        (1, skins.current_buffer.as_entire_binding()),
                        (6, skins.prev_buffer.as_entire_binding()),
                        (9, m.as_entire_binding()),
                        (10, view.clone()),
                        (11, v.buffer.as_entire_binding()),
                        (12, i.as_entire_binding()),
                        (13, &hiz.view),
                        (14, driven.buffer().as_entire_binding()),
                    )),
                )
            });
    };
    if rebuild {
        for (id, _) in meshes.iter() {
            bind(id);
        }
    } else {
        for id in slot.pending.drain() {
            bind(id);
        }
    }
}
struct Dispatch<const MAIN: bool>;
impl<P: CachedRenderPipelinePhaseItem, const MAIN: bool> RenderCommand<P> for Dispatch<MAIN> {
    type Param = (
        SRes<Geometry>,
        SRes<PipelineCache>,
        SRes<RenderMeshInstances>,
        SRes<RenderAssets<RenderMesh>>,
        SRes<MeshAllocator>,
        SRes<MeshMetadataFallbackBuffer>,
        SRes<Curve>,
        SRes<hiz::HiZ>,
        SRes<driven::Driven>,
    );
    type ViewQuery = (
        Entity,
        &'static ViewUniformOffset,
        Option<&'static LightEntity>,
    );
    type ItemQuery = ();
    fn render<'w>(
        item: &P,
        view: ROQueryItem<'w, '_, Self::ViewQuery>,
        _: Option<()>,
        (geo, cache, instances, meshes, allocator, fallback, curve, hiz, driven): SystemParamItem<
            'w,
            '_,
            Self::Param,
        >,
        pass: &mut TrackedRenderPass<'w>,
    ) -> RenderCommandResult {
        let driven = driven.into_inner();
        let action = if MAIN {
            driven.action(view.0, item.main_entity())
        } else {
            driven.depth_action(view.0, item.main_entity())
        };
        let geo = geo.into_inner();
        let Some(&id) = geo.pipelines.get(&item.cached_pipeline()) else {
            return RenderCommandResult::Skip;
        };
        let Some(pipeline) = cache.into_inner().get_render_pipeline(id) else {
            return RenderCommandResult::Skip;
        };
        let Some(instance_data) = instances.render_mesh_queue_data(item.main_entity()) else {
            return RenderCommandResult::Skip;
        };
        let asset = instance_data.mesh_asset_id();
        let grid = instance_data.tag() >> 24 == crate::lod::GRID_TAG >> 24;
        let index_stride = if grid { 2 } else { 3 };
        let (Some(mesh), Some(v)) = (meshes.get(asset), allocator.mesh_vertex_slice(&asset)) else {
            return RenderCommandResult::Skip;
        };
        let (index, start, count, format) = match mesh.buffer_info {
            RenderMeshBufferInfo::Indexed {
                count,
                index_format,
            } => {
                let Some(i) = allocator.mesh_index_slice(&asset) else {
                    return RenderCommandResult::Skip;
                };
                (
                    i.buffer.id(),
                    i.range.start,
                    count,
                    if index_format == IndexFormat::Uint16 {
                        16
                    } else {
                        32
                    },
                )
            }
            RenderMeshBufferInfo::NonIndexed => (v.buffer.id(), 0, mesh.vertex_count, 0),
        };
        let metadata = allocator.mesh_metadata_slice(&asset);
        // Bit 31 enables bounds testing. Bit 7 selects a clip-only test:
        // never sample camera Hi-Z during a depth producer or a shadow pass.
        let cascade =
            !MAIN && geo.shadow_meshlets && matches!(view.2, Some(LightEntity::Directional { .. }));
        let clip_only = cascade || (!MAIN && view.2.is_none() && geo.prepass_meshlets);
        let format = if clip_only || (MAIN && hiz.ready == Some(view.0) && metadata.is_some()) {
            let field = if grid {
                0
            } else {
                meshlet::field(count, mesh.vertex_count)
            };
            if clip_only && field == 0 && !grid {
                format
            } else {
                format | (1u32 << 31) | field | (u32::from(clip_only) << 7)
            }
        } else {
            format
        };
        let metadata = metadata.map_or(fallback.buffer.id(), |s| s.buffer.id());
        let Some(group) = geo.bindings[0]
            .groups
            .get(&[v.buffer.id(), index, metadata])
        else {
            return RenderCommandResult::Skip;
        };
        let batch = item.batch_range();
        let triangles = count / index_stride;
        if batch.is_empty() || triangles == 0 {
            return RenderCommandResult::Skip;
        }
        pass.set_render_pipeline(pipeline);
        pass.set_bind_group(2, group, &[view.1.offset]);
        let mut words = [0u32; 12];
        words[4..].copy_from_slice(&curve.0);
        if let Some(driven::Action::Leader { offset, base }) = action {
            words[..4].copy_from_slice(&[base, 0, 64, curve.1]);
            pass.set_immediates(0, words.map(u32::to_ne_bytes).as_flattened());
            pass.draw_mesh_tasks_indirect(driven.indirect(), offset);
            return RenderCommandResult::Success;
        }
        if let Some(driven::Action::Depth {
            first,
            meshes,
            groups,
        }) = action
        {
            words[..4].copy_from_slice(&[first, meshes, 65, curve.1]);
            pass.set_immediates(0, words.map(u32::to_ne_bytes).as_flattened());
            pass.draw_mesh_tasks(groups, 1, 1);
            return RenderCommandResult::Success;
        }
        dispatch_batches(
            triangles,
            batch.clone(),
            geo.max_dimension,
            geo.max_total,
            |offset, count, instance, instances| {
                words[..4].copy_from_slice(&[
                    start + offset * index_stride,
                    count,
                    format | if grid { curve.1 << 8 } else { 0 },
                    instance,
                ]);
                let bytes = words.map(u32::to_ne_bytes);
                pass.set_immediates(0, bytes.as_flattened());
                pass.draw_mesh_tasks(count.div_ceil(32), instances, 1);
            },
        );
        RenderCommandResult::Success
    }
}

// X covers triangles and Y covers instances. Finish a split mesh before
// advancing to the next instance to preserve transparent draw order.
fn dispatch_batches(
    triangles: u32,
    instances: std::ops::Range<u32>,
    dimension: u32,
    total: u32,
    mut emit: impl FnMut(u32, u32, u32, u32),
) {
    if triangles == 0 {
        return;
    }
    let width = triangles.min(dimension.min(total).saturating_mul(32));
    let height = if width < triangles {
        1
    } else {
        dimension.min(total / width.div_ceil(32))
    };
    let mut instance = instances.start;
    while instance < instances.end {
        let rows = height.min(instances.end - instance);
        let mut offset = 0;
        while offset < triangles {
            let count = width.min(triangles - offset);
            emit(offset, count, instance, rows);
            offset += count;
        }
        instance += rows;
    }
}

fn log_gpu(store: Res<bevy::diagnostic::DiagnosticsStore>, mut frames: Local<u32>) {
    *frames += 1;
    if *frames > 30 && !frames.is_multiple_of(60) {
        return;
    }
    let mut timings: Vec<_> = store
        .iter()
        .filter_map(|d| {
            let stage = d
                .path()
                .as_str()
                .strip_prefix("render/")?
                .strip_suffix("/elapsed_gpu")?;
            Some(format!("{stage}={:.3}", d.average()?))
        })
        .collect();
    timings.sort();
    if !timings.is_empty() {
        println!("STARFORGE GPU ms (rolling mean) {}", timings.join(" "));
    }
}

/// Mirror the mesh workgroup's rebasing on real generated index buffers.
#[cfg(test)]
pub(crate) fn check_quad_stream(vertices: usize, indices: &[u32]) {
    assert_eq!(indices.len() % 6, 0);
    assert_eq!(vertices, indices.len() / 6 * 4);
    for (group, batch) in indices.chunks(32 * 3).enumerate() {
        let base = batch[0];
        assert_eq!(base as usize, group * 64);
        let outputs = batch.len() / 3 * 2;
        for (face, quad) in batch.as_chunks::<6>().0.iter().enumerate() {
            let first = base + face as u32 * 4;
            assert_eq!(quad[0], first);
            for &index in quad {
                assert!((first..first + 4).contains(&index));
                assert!(((index - base) as usize) < outputs);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::dispatch_batches;

    #[test]
    fn sol_vertex_fetch_decodes_foliage_and_rock_frames() {
        use super::{VertexFormat::*, vertex_decode};
        for (name, format, flag) in [
            ("NORMAL", Snorm8x4, "SNORM8_NORMAL"),
            ("UV", Unorm16x2, "UNORM16_UV"),
            ("COLOR", Unorm8x4, "UNORM8_COLOR"),
            ("NORMAL", Snorm16x4, "SNORM16_NORMAL"),
            ("TANGENT", Snorm16x4, "SNORM16_TANGENT"),
        ] {
            assert_eq!(vertex_decode(name, format), Some(flag));
            assert!(include_str!("../assets/shaders/geometry.wesl").contains(flag));
        }
        assert_eq!(vertex_decode("NORMAL", Float32x3), None);
        assert_eq!(vertex_decode("NORMAL", Snorm16x2), None);
        assert_eq!(vertex_decode("POS", Snorm16x4), None);
        assert_eq!(vertex_decode("COLOR", Float16x4), Some("HALF_COLOR"));
    }

    #[test]
    fn snapshot_skip_requires_known_non_water_pipelines() {
        use super::*;
        let mut geo = Geometry::new(default(), default());
        let water = CachedRenderPipelineId::new(0);
        let cloud = CachedRenderPipelineId::new(1);
        assert!(geo.samples_scene_color(water));
        geo.pipelines.insert(water, water);
        geo.pipelines.insert(cloud, cloud);
        geo.water.insert(water);
        assert!(geo.samples_scene_color(water));
        assert!(!geo.samples_scene_color(cloud));
    }

    #[test]
    fn splits_instances_at_total_group_limit() {
        let mut calls = Vec::new();
        dispatch_batches(65, 2..7, 4, 7, |a, b, c, d| calls.push((a, b, c, d)));
        assert_eq!(calls, [(0, 65, 2, 2), (0, 65, 4, 2), (0, 65, 6, 1)]);
    }

    #[test]
    fn split_mesh_preserves_order_and_partial_group() {
        let mut calls = Vec::new();
        dispatch_batches(67, 3..5, 2, 16, |a, b, c, d| calls.push((a, b, c, d)));
        assert_eq!(
            calls,
            [(0, 64, 3, 1), (64, 3, 3, 1), (0, 64, 4, 1), (64, 3, 4, 1)]
        );
    }
}
