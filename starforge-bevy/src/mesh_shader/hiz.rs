//! Current-frame depth hierarchy for direct mesh dispatch. Bevy's indirect
//! preprocessing is disabled, so build it between the prepass and main pass.
use crate::rendering::reflections::SceneColor;
use bevy::{
    core_pipeline::{
        prepass::ViewPrepassTextures,
        schedule::{Core3d, Core3dSystems},
    },
    prelude::*,
    render::{
        GpuResourceAppExt, Render, RenderSystems,
        render_resource::{binding_types::*, *},
        renderer::{RenderContext, RenderDevice, ViewQuery},
        view::ExtractedView,
    },
};

pub(super) fn install(app: &mut SubApp) {
    app.init_gpu_resource::<HiZ>()
        .add_systems(
            Render,
            prepare
                .in_set(RenderSystems::PrepareBindGroups)
                .before(super::bind_slabs),
        )
        .add_systems(
            Core3d,
            build
                .after(Core3dSystems::Prepass)
                .before(Core3dSystems::MainPass),
        );
}

struct Kernel {
    layout: BindGroupLayout,
    pipeline: ComputePipeline,
}
struct Level {
    group: BindGroup,
    groups: UVec2,
}
#[derive(Resource)]
pub(super) struct HiZ {
    kernels: [Kernel; 2],
    source: Option<TextureViewId>,
    first_mip: Option<(UVec2, TextureView)>,
    levels: Vec<Level>,
    pub(super) view: TextureView,
    pub(super) ready: Option<Entity>,
    pub(super) owner: Option<Entity>,
    enabled: bool,
}

fn pyramid(device: &RenderDevice, size: UVec2) -> Texture {
    let size = Extent3d {
        width: size.x,
        height: size.y,
        depth_or_array_layers: 1,
    };
    device.create_texture(&TextureDescriptor {
        label: Some("Terrain Hi-Z"),
        size,
        mip_level_count: size.max_mips(TextureDimension::D2),
        sample_count: 1,
        dimension: TextureDimension::D2,
        format: TextureFormat::R32Float,
        usage: TextureUsages::TEXTURE_BINDING | TextureUsages::STORAGE_BINDING,
        view_formats: &[],
    })
}

impl FromWorld for HiZ {
    fn from_world(world: &mut World) -> Self {
        let device = world.resource::<RenderDevice>();
        let module = device.create_and_validate_shader_module(ShaderModuleDescriptor {
            label: Some("Terrain Hi-Z"),
            source: ShaderSource::Wgsl(include_str!("hiz.wgsl").into()),
        });
        let kernels = [
            ("first", 0, texture_depth_2d()),
            (
                "reduce",
                1,
                texture_2d(TextureSampleType::Float { filterable: false }),
            ),
        ]
        .map(|(name, binding, input)| {
            let layout = device.create_bind_group_layout(
                "Terrain Hi-Z",
                &BindGroupLayoutEntries::with_indices(
                    ShaderStages::COMPUTE,
                    (
                        (binding, input),
                        (
                            2,
                            texture_storage_2d(
                                TextureFormat::R32Float,
                                StorageTextureAccess::WriteOnly,
                            ),
                        ),
                    ),
                ),
            );
            let pl = device.create_pipeline_layout(&PipelineLayoutDescriptor {
                label: Some(name),
                bind_group_layouts: &[Some(&layout)],
                immediate_size: 0,
            });
            let pipeline = device.create_compute_pipeline(&RawComputePipelineDescriptor {
                label: Some(name),
                layout: Some(&pl),
                module: &module,
                entry_point: Some(name),
                compilation_options: default(),
                cache: None,
            });
            Kernel { layout, pipeline }
        });
        Self {
            kernels,
            source: None,
            first_mip: None,
            levels: Vec::new(),
            view: pyramid(device, UVec2::ONE).create_view(&default()),
            ready: None,
            owner: None,
            enabled: !std::env::args().any(|a| a == "--no-terrain-hiz"),
        }
    }
}

fn prepare(
    mut hiz: ResMut<HiZ>,
    device: Res<RenderDevice>,
    views: Query<(
        Entity,
        &SceneColor,
        &ExtractedView,
        &ViewPrepassTextures,
        &Msaa,
    )>,
) {
    hiz.ready = None;
    hiz.owner = None;
    let Ok((owner, scene, view, pre, msaa)) = views.single() else {
        return;
    };
    let size = UVec2::new(pre.size.width, pre.size.height);
    if !hiz.enabled
        || scene.image.is_none()
        || *msaa != Msaa::Off
        || size.min_element() < 2
        || view.viewport != UVec4::new(0, 0, size.x, size.y)
    {
        return;
    }
    let Some(depth) = pre.depth_only_view() else {
        return;
    };
    hiz.owner = Some(owner);
    if hiz.source == Some(depth.id()) {
        return;
    }
    let hiz = &mut *hiz;
    let base = (size + UVec2::ONE) / 2;
    // Double-buffered prepasses can rotate their source each frame. Rebind
    // only the first dispatch so geometry slab bindings stay reusable.
    if let Some((old, first)) = &hiz.first_mip
        && *old == base
    {
        hiz.levels[0].group = device.create_bind_group(
            "Terrain Hi-Z",
            &hiz.kernels[0].layout,
            &BindGroupEntries::with_indices(((0, depth), (2, first))),
        );
        hiz.source = Some(depth.id());
        return;
    }
    let tex = pyramid(&device, base);
    hiz.view = tex.create_view(&default());
    hiz.levels.clear();
    let mut previous = None;
    for mip in 0..tex.mip_level_count() {
        let out = tex.create_view(&TextureViewDescriptor {
            base_mip_level: mip,
            mip_level_count: Some(1),
            ..default()
        });
        if mip == 0 {
            hiz.first_mip = Some((base, out.clone()));
        }
        let i = usize::from(mip != 0);
        let input = previous.as_ref().unwrap_or(depth);
        let group = device.create_bind_group(
            "Terrain Hi-Z",
            &hiz.kernels[i].layout,
            &BindGroupEntries::with_indices(((i as u32, input), (2, &out))),
        );
        let dims = (base >> mip).max(UVec2::ONE);
        hiz.levels.push(Level {
            group,
            groups: (dims + UVec2::splat(7)) / 8,
        });
        previous = Some(out);
    }
    hiz.source = Some(depth.id());
}

pub(super) fn build(
    mut hiz: ResMut<HiZ>,
    view: ViewQuery<Option<&ViewPrepassTextures>>,
    mut ctx: RenderContext,
    mut announced: Local<bool>,
) {
    let entity = view.entity();
    let Some(depth) = view
        .into_inner()
        .and_then(ViewPrepassTextures::depth_only_view)
    else {
        return;
    };
    if hiz.owner != Some(entity) || hiz.source != Some(depth.id()) {
        return;
    }
    use bevy::render::diagnostic::RecordDiagnostics;
    let diagnostics = ctx.diagnostic_recorder();
    let diagnostics = diagnostics.as_deref();
    let span = diagnostics.time_span(ctx.command_encoder(), "terrain_hiz");
    let mut pass = ctx
        .command_encoder()
        .begin_compute_pass(&ComputePassDescriptor {
            label: Some("Terrain Hi-Z"),
            timestamp_writes: None,
        });
    for (mip, level) in hiz.levels.iter().enumerate() {
        pass.set_pipeline(&hiz.kernels[usize::from(mip != 0)].pipeline);
        pass.set_bind_group(0, &level.group, &[]);
        pass.dispatch_workgroups(level.groups.x, level.groups.y, 1);
    }
    drop(pass);
    span.end(ctx.command_encoder());
    hiz.ready = Some(entity);
    if !*announced {
        *announced = true;
        println!(
            "STARFORGE Terrain Hi-Z active ({} levels)",
            hiz.levels.len()
        );
    }
}

#[cfg(test)]
mod tests {
    // A 1D slice covers both axes of the separable min reduction. Check
    // every possible clear pixel, including the odd trailing row/column.
    #[test]
    fn pyramid_preserves_holes_at_odd_edges() {
        for width in [2, 3, 5, 6, 7, 13, 31, 64, 127, 271, 481] {
            for hole in 0..width {
                let mut depth = vec![1u8; width];
                depth[hole] = 0;
                let mut row: Vec<_> = depth
                    .chunks(2)
                    .map(|pair| *pair.iter().min().unwrap())
                    .collect();
                let mut mip = 0;
                loop {
                    let last = row.len() - 1;
                    assert_eq!(row[((hole / 2) >> mip).min(last)], 0);
                    if last == 0 {
                        break;
                    }
                    let n = row.len() / 2;
                    row = (0..n)
                        .map(|i| {
                            let end = if i + 1 == n { row.len() } else { 2 * i + 2 };
                            *row[2 * i..end].iter().min().unwrap()
                        })
                        .collect();
                    mip += 1;
                }
            }
        }
    }

    #[test]
    fn lookup_covers_the_entire_projected_interval() {
        for width in [2u32, 3, 7, 128, 271, 481, 1921] {
            let base = width.div_ceil(2);
            for l in 0..base {
                for r in l..base {
                    let mip = ((r - l).max(1) * 2 - 1).ilog2().min(base.ilog2());
                    let end = (base >> mip) - 1;
                    let x = (l >> mip).min(end);
                    let y = (r >> mip).min(end);
                    assert!(y - x <= 1);
                }
            }
        }
    }
}
