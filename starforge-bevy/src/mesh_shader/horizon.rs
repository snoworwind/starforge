//! Streaming feedback uses current prepass depth. It never gates drawing.
use super::*;
use crate::lod::Requests;
use bevy::{
    core_pipeline::schedule::{Core3d, Core3dSystems},
    render::{
        GpuResourceAppExt,
        diagnostic::RecordDiagnostics,
        extract_resource::ExtractResourcePlugin,
        renderer::{RenderContext, RenderQueue, ViewQuery},
    },
};
use std::sync::Arc;

pub(super) fn install(app: &mut App) {
    app.init_resource::<Requests>()
        .add_plugins(ExtractResourcePlugin::<Requests>::default());
    app.sub_app_mut(RenderApp)
        .init_gpu_resource::<Kernel>()
        .add_systems(
            Core3d,
            dispatch.after(hiz::build).before(Core3dSystems::MainPass),
        );
}

#[derive(Resource)]
struct Kernel {
    layout: BindGroupLayout,
    pipeline: ComputePipeline,
    input: RawBufferVec<[u32; 8]>,
    last: Option<Arc<crate::lod::Tree>>,
}

impl FromWorld for Kernel {
    fn from_world(world: &mut World) -> Self {
        let device = world.resource::<RenderDevice>();
        let layout = device.create_bind_group_layout(
            "LOD traversal",
            &BindGroupLayoutEntries::sequential(
                ShaderStages::COMPUTE,
                (
                    uniform_buffer::<ViewUniform>(true),
                    texture_2d(TextureSampleType::Float { filterable: false }),
                    storage_buffer_read_only_sized(false, None),
                    storage_buffer_sized(false, None),
                ),
            ),
        );
        let module = device.create_and_validate_shader_module(ShaderModuleDescriptor {
            label: Some("LOD traversal"),
            source: ShaderSource::Wgsl(include_str!("horizon.wgsl").into()),
        });
        let pl = device.create_pipeline_layout(&PipelineLayoutDescriptor {
            label: Some("LOD traversal"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_compute_pipeline(&RawComputePipelineDescriptor {
            label: Some("LOD traversal"),
            layout: Some(&pl),
            module: &module,
            entry_point: Some("traverse"),
            compilation_options: default(),
            cache: None,
        });
        Self {
            layout,
            pipeline,
            input: RawBufferVec::new(BufferUsages::STORAGE),
            last: None,
        }
    }
}

fn dispatch(
    req: Option<Res<Requests>>,
    mut kernel: ResMut<Kernel>,
    hiz: Res<hiz::HiZ>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    uniforms: Res<ViewUniforms>,
    view: ViewQuery<&ViewUniformOffset>,
    mut ctx: RenderContext,
) {
    if hiz.ready != Some(view.entity()) {
        return;
    }
    let Some(tree) = req.as_deref().and_then(|r| r.0.as_ref()) else {
        kernel.last = None;
        return;
    };
    if kernel.last.as_ref().is_some_and(|t| Arc::ptr_eq(t, tree)) {
        return;
    }
    let Some(camera) = uniforms.uniforms.binding() else {
        return;
    };
    let size = tree.feedback_words() as u64 * 4;
    let allocate = |usage| {
        device.create_buffer(&BufferDescriptor {
            label: Some("LOD request priorities"),
            size,
            usage,
            mapped_at_creation: false,
        })
    };
    let output = allocate(BufferUsages::COPY_SRC | BufferUsages::STORAGE | BufferUsages::COPY_DST);
    let read = allocate(BufferUsages::MAP_READ | BufferUsages::COPY_DST);
    kernel.input.clear();
    kernel.input.values_mut().extend_from_slice(&tree.words);
    kernel.input.write_buffer(&device, &queue);
    let group = device.create_bind_group(
        "LOD traversal",
        &kernel.layout,
        &BindGroupEntries::sequential((
            camera,
            &hiz.view,
            kernel.input.binding().unwrap(),
            output.as_entire_binding(),
        )),
    );
    let diagnostics = ctx.diagnostic_recorder();
    let encoder = ctx.command_encoder();
    let recorder = diagnostics.as_deref();
    let span = recorder.time_span(encoder, "lod_traverse");
    encoder.clear_buffer(&output, 0, None);
    {
        let mut pass = encoder.begin_compute_pass(&ComputePassDescriptor {
            label: Some("LOD traversal"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&kernel.pipeline);
        pass.set_bind_group(0, &group, &[view.into_inner().offset]);
        pass.dispatch_workgroups(tree.words[0][7].div_ceil(32), 1, 1);
    }
    encoder.copy_buffer_to_buffer(&output, 0, &read, 0, size);
    span.end(encoder);
    kernel.last = Some(tree.clone());
    let weak = Arc::downgrade(tree);
    let mapped = read.clone();
    encoder.map_buffer_on_submit(&read, MapMode::Read, .., move |status| {
        if status.is_err() {
            return;
        }
        if let Some(tree) = weak.upgrade() {
            let bytes = mapped.slice(..).get_mapped_range().unwrap();
            let scores = bytes
                .as_chunks::<4>()
                .0
                .iter()
                .map(|&p| u32::from_le_bytes(p))
                .collect();
            let _ = tree.result.set(scores);
        }
        mapped.unmap();
    });
}

#[test]
#[ignore = "uses a real WGPU compute adapter"]
fn traversal_uses_depth_and_skips_discarded_children() {
    use wgpu::{util::DeviceExt, *};
    let instance = Instance::default();
    let adapter =
        bevy::tasks::block_on(instance.request_adapter(&RequestAdapterOptions::default())).unwrap();
    let (dev, q) =
        bevy::tasks::block_on(adapter.request_device(&DeviceDescriptor::default())).unwrap();
    let module = dev.create_shader_module(ShaderModuleDescriptor {
        label: None,
        source: ShaderSource::Wgsl(include_str!("horizon.wgsl").into()),
    });
    let pipeline = dev.create_compute_pipeline(&ComputePipelineDescriptor {
        label: None,
        layout: None,
        module: &module,
        entry_point: Some("traverse"),
        compilation_options: default(),
        cache: None,
    });
    let tex = dev.create_texture(&TextureDescriptor {
        label: None,
        size: Extent3d {
            width: 16,
            height: 16,
            depth_or_array_layers: 1,
        },
        mip_level_count: 5,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format: TextureFormat::R32Float,
        usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let floats = |v: &[f32]| v.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>();
    let init = |usage, bytes: &[u8]| {
        dev.create_buffer_init(&util::BufferInitDescriptor {
            label: None,
            contents: bytes,
            usage,
        })
    };
    let camera = init(
        BufferUsages::UNIFORM,
        &floats(&[
            1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 0., -1., 0., 0., 0.1, 0.,
        ]),
    );
    let node = |x: f32, z: f32, jump: u32, end: u32| {
        [
            x - 0.5,
            -0.5,
            z - 0.1,
            f32::from_bits(jump),
            x + 0.5,
            0.5,
            z + 0.1,
            f32::from_bits(end),
        ]
    };
    let data = [
        node(0., 0., 1, 1),
        node(0., -2., 6, 6),
        node(8., -2., 4, 0),
        node(0., -2., 4, 0),
        node(0., 2., 5, 0),
        {
            let mut probe = node(0., -5., 6, 0x80000008);
            probe[0] = -6.;
            probe[1] = -6.;
            probe[4] = 6.;
            probe[5] = 6.;
            probe
        },
    ];
    let tree = init(BufferUsages::STORAGE, &floats(data.as_flattened()));
    let out = init(
        BufferUsages::STORAGE | BufferUsages::COPY_SRC | BufferUsages::COPY_DST,
        &[0; 44],
    );
    let read = init(BufferUsages::COPY_DST | BufferUsages::MAP_READ, &[0; 44]);
    let view = tex.create_view(&default());
    let bindings = [
        camera.as_entire_binding(),
        BindingResource::TextureView(&view),
        tree.as_entire_binding(),
        out.as_entire_binding(),
    ];
    let group = dev.create_bind_group(&BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &bindings
            .into_iter()
            .enumerate()
            .map(|(i, resource)| BindGroupEntry {
                binding: i as u32,
                resource,
            })
            .collect::<Vec<_>>(),
    });
    for depth in [0., 0.03, 0.1, 0.] {
        for mip_level in 0..5 {
            let width = 16 >> mip_level;
            q.write_texture(
                TexelCopyTextureInfo {
                    mip_level,
                    ..tex.as_image_copy()
                },
                &floats(&[depth; 256]),
                TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(width * 4),
                    rows_per_image: None,
                },
                Extent3d {
                    width,
                    height: width,
                    depth_or_array_layers: 1,
                },
            );
        }
        let mut enc = dev.create_command_encoder(&default());
        enc.clear_buffer(&out, 0, None);
        {
            let mut pass = enc.begin_compute_pass(&default());
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(1, 1, 1);
        }
        enc.copy_buffer_to_buffer(&out, 0, &read, 0, 44);
        q.submit([enc.finish()]);
        read.slice(..).map_async(MapMode::Read, |r| r.unwrap());
        dev.poll(PollType::wait_indefinitely()).unwrap();
        let bytes = read.slice(..).get_mapped_range().unwrap();
        let visible: Vec<_> = bytes[32..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&v| v != [0; 2])
            .collect();
        assert_eq!(
            visible,
            [false, depth < 0.1, false, false, false, depth == 0.]
        );
        let probe = u32::from_le_bytes(bytes[..4].try_into().unwrap());
        assert_eq!(probe & 65535, if depth == 0. { 5 } else { 0 });
        drop(bytes);
        read.unmap();
    }
}
