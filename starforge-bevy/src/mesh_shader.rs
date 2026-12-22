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
        render_asset::RenderAssets,
        render_phase::*,
        render_resource::{binding_types::*, *},
        renderer::RenderDevice,
        view::{ViewUniform, ViewUniformOffset, ViewUniforms},
    },
    shader::ShaderDefVal,
};
use std::collections::HashMap;

pub struct MeshShaderPlugin;
type Forward = (
    SetMeshViewBindGroup<0>,
    SetMeshViewBindingArrayBindGroup<1>,
    SetMaterialBindGroup<3>,
    Dispatch,
);
type Prepass = (
    SetPrepassViewBindGroup<0>,
    SetPrepassViewEmptyBindGroup<1>,
    SetMaterialBindGroup<3>,
    Dispatch,
);
type Depth = (
    SetPrepassViewBindGroup<0>,
    SetPrepassViewEmptyBindGroup<1>,
    SetPrepassEmptyMaterialBindGroup<3>,
    Dispatch,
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
        let shader = app
            .world()
            .resource::<AssetServer>()
            .load("shaders/geometry.wesl");
        let render = app.sub_app_mut(RenderApp);
        let world = render.world_mut();
        let mut allocator = world.resource_mut::<MeshAllocatorSettings>();
        allocator.extra_buffer_usages |= BufferUsages::STORAGE;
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
            .insert_resource(Geometry::new(shader))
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
    geo.groups.clear();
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
struct Curve([u32; 8]);
fn extract_curve(
    mut curve: ResMut<Curve>,
    frame: Extract<Option<Res<crate::planet_scale::PlanetVisualFrame>>>,
) {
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
#[derive(Resource)]
struct Geometry {
    shader: Handle<Shader>,
    layout: BindGroupLayoutDescriptor,
    pipelines: HashMap<CachedRenderPipelineId, CachedRenderPipelineId>,
    scanned: usize,
    max_dimension: u32,
    max_total: u32,
    groups: HashMap<[BufferId; 3], BindGroup>,
}
impl Geometry {
    fn new(shader: Handle<Shader>) -> Self {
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
                    (11, storage()),
                    (12, storage()),
                ),
            ),
        );
        Self {
            shader,
            layout,
            pipelines: default(),
            scanned: 0,
            max_dimension: 0,
            max_total: 0,
            groups: default(),
        }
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
            match a.format {
                VertexFormat::Float32x2
                | VertexFormat::Float32x3
                | VertexFormat::Float32x4
                | VertexFormat::Uint32x4 => {}
                VertexFormat::Uint16x4 => defs.push("JOINTS16".into()),
                VertexFormat::Snorm16x4 | VertexFormat::Unorm16x2 | VertexFormat::Snorm16x2 => {}
                other => panic!("unsupported mesh attribute {name}: {other:?}"),
            }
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
            fragment: base.fragment.clone(),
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
    instances: Res<BatchedInstanceBuffer<MeshUniform>>,
    views: Res<ViewUniforms>,
    skins: Res<SkinUniforms>,
    fallback: Res<MeshMetadataFallbackBuffer>,
) {
    geo.groups.clear();
    let (Some(instance), Some(view)) =
        (instances.instance_data_binding(), views.uniforms.binding())
    else {
        return;
    };
    let layout = cache.get_bind_group_layout(&geo.layout);
    for (id, _) in meshes.iter() {
        let Some(v) = allocator.mesh_vertex_slice(&id) else {
            continue;
        };
        let i = allocator
            .mesh_index_slice(&id)
            .map_or(v.buffer, |s| s.buffer);
        let m = allocator
            .mesh_metadata_slice(&id)
            .map_or(&fallback.buffer, |s| s.buffer);
        geo.groups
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
                    )),
                )
            });
    }
}
struct Dispatch;
impl<P: CachedRenderPipelinePhaseItem> RenderCommand<P> for Dispatch {
    type Param = (
        SRes<Geometry>,
        SRes<PipelineCache>,
        SRes<RenderMeshInstances>,
        SRes<RenderAssets<RenderMesh>>,
        SRes<MeshAllocator>,
        SRes<MeshMetadataFallbackBuffer>,
        SRes<Curve>,
    );
    type ViewQuery = &'static ViewUniformOffset;
    type ItemQuery = ();
    fn render<'w>(
        item: &P,
        view: ROQueryItem<'w, '_, Self::ViewQuery>,
        _: Option<()>,
        (geo, cache, instances, meshes, allocator, fallback, curve): SystemParamItem<
            'w,
            '_,
            Self::Param,
        >,
        pass: &mut TrackedRenderPass<'w>,
    ) -> RenderCommandResult {
        let geo = geo.into_inner();
        let Some(&id) = geo.pipelines.get(&item.cached_pipeline()) else {
            return RenderCommandResult::Skip;
        };
        let Some(pipeline) = cache.into_inner().get_render_pipeline(id) else {
            return RenderCommandResult::Skip;
        };
        let Some(asset) = instances.mesh_asset_id(item.main_entity()) else {
            return RenderCommandResult::Skip;
        };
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
        let metadata = allocator
            .mesh_metadata_slice(&asset)
            .map_or(fallback.buffer.id(), |s| s.buffer.id());
        let Some(group) = geo.groups.get(&[v.buffer.id(), index, metadata]) else {
            return RenderCommandResult::Skip;
        };
        let batch = item.batch_range();
        let triangles = count / 3;
        if batch.is_empty() || triangles == 0 {
            return RenderCommandResult::Skip;
        }
        pass.set_render_pipeline(pipeline);
        pass.set_bind_group(2, group, &[view.offset]);
        let mut words = [0u32; 12];
        words[4..].copy_from_slice(&curve.0);
        dispatch_batches(
            triangles,
            batch.clone(),
            geo.max_dimension,
            geo.max_total,
            |offset, count, instance, instances| {
                words[..4].copy_from_slice(&[start + offset * 3, count, format, instance]);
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

#[cfg(test)]
mod tests {
    use super::dispatch_batches;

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
