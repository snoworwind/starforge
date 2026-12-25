use wgpu::util::DeviceExt;
use wgpu::*;
// Exercises the actual dispatch layout, shader and three compute pipelines.
// Readback here is only a test oracle. The game never reads these buffers.
#[test]
#[ignore = "requires a GPU adapter with immediates"]
fn stable_gpu_compaction() {
    let inst = Instance::default();
    let a = bevy::tasks::block_on(inst.request_adapter(&RequestAdapterOptions::default())).unwrap();
    let (dev, q) = bevy::tasks::block_on(a.request_device(&DeviceDescriptor {
        required_features: Features::IMMEDIATES,
        required_limits: a.limits(),
        ..Default::default()
    }))
    .unwrap();
    // Verify dirty spans, shrinking and buffer replacement on a real device.
    {
        use super::{Buffer, changed_entries};
        let device = bevy::render::renderer::RenderDevice::from(dev.clone());
        let queue = bevy::render::renderer::RenderQueue::new(q.clone());
        let mut buf =
            bevy::render::render_resource::RawBufferVec::<[u32; 4]>::new(BufferUsages::STORAGE);
        let mut last: Vec<[u32; 4]> = Vec::new();
        for (data, writes) in [
            (vec![1, 2, 3], 3),
            (vec![1, 2, 3], 0),
            (vec![1, 4, 3], 1),
            (vec![1, 4], 0),
            (vec![1, 4, 3], 1),
            (vec![1, 4, 3, 4, 5], 5),
        ] {
            buf.clear();
            for x in data {
                buf.push([x; 4]);
            }
            let n = upload_table!(buf, last, &device, &queue);
            assert_eq!(n, writes);
            assert_eq!(&last, buf.values());
        }
    }
    let kernels = super::Kernels::new(&bevy::render::renderer::RenderDevice::from(dev.clone()));
    let layout = &kernels.layout;
    let pipes = &kernels.pipelines;
    let tex = dev.create_texture(&TextureDescriptor {
        label: None,
        size: Extent3d {
            width: 960,
            height: 540,
            depth_or_array_layers: 1,
        },
        mip_level_count: 10,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format: TextureFormat::R32Float,
        usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let view = tex.create_view(&Default::default());
    let float = |v: &[f32]| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
    let bytes = |v: &[u32]| v.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<_>>();
    let mut bounds = Vec::new();
    for i in 0..69 {
        let z = if i % 3 == 0 { -5. } else { -10. };
        bounds.extend(float(&[-0.1, -0.1, z, 0.1, 0.1, z]));
    }
    bounds.extend(crate::lod::pages::probe());
    // A 65-meshlet mesh crosses a workgroup boundary. The next mesh
    // shares the draw with it but uses 32-bit indices. The third has
    // its own command and becomes fully occluded at intermediate depth.
    let mut camera = float(&[
        1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 0., -1., 0., 0., 0.1, 0.,
    ]);
    camera.resize(1024, 0);
    let data = [
        camera,
        vec![0],
        bounds,
        vec![
            7,
            900,
            0,
            3,
            0,
            1025,
            16,
            0,
            7,
            900,
            0,
            3,
            64,
            1025,
            16,
            0,
            9,
            12000,
            390,
            3,
            0,
            31,
            32 | 512,
            0,
            12,
            44,
            402,
            3,
            0,
            17,
            16,
            1,
        ],
        vec![0, 3, 0, 0, 3, 4, 67, 0],
        vec![0; 16],
        vec![0; 8],
        {
            let mut data = vec![0; 85 * 4];
            for (instance, end, faces) in [(3, 2, 17), (4, 5, 48), (5, 8, 33)] {
                data.extend([instance, instance * 30, faces | (16 << 24), end]);
            }
            data.resize(113 * 4, 0);
            data
        },
    ];
    let buffers: Vec<_> = data
        .iter()
        .enumerate()
        .map(|(i, v)| {
            dev.create_buffer_init(&util::BufferInitDescriptor {
                label: None,
                contents: &bytes(v),
                usage: if i == 0 {
                    BufferUsages::UNIFORM
                } else {
                    BufferUsages::STORAGE | BufferUsages::COPY_SRC
                },
            })
        })
        .collect();
    let entries: Vec<_> = buffers
        .iter()
        .enumerate()
        .map(|(i, b)| BindGroupEntry {
            binding: i as u32,
            resource: if i == 1 {
                BindingResource::TextureView(&view)
            } else {
                b.as_entire_binding()
            },
        })
        .collect();
    let group = dev.create_bind_group(&BindGroupDescriptor {
        label: None,
        layout,
        entries: &entries,
    });
    // Exercise the exact prepass function against every test depth. It must
    // never consult the Hi-Z image being produced by this view.
    let lookup = include_str!("../../../assets/shaders/geometry.wesl")
        .split_once("// BEGIN DEPTH LOOKUP")
        .unwrap()
        .1
        .split_once("// END DEPTH LOOKUP")
        .unwrap()
        .0
        .replace("visible[", "output_list[");
    // Adjacent lanes of the real classifier may choose different mips.
    // Exercise the exact extent expression on odd and single-texel axes.
    let shader = super::shader_source();
    let extent = shader
        .lines()
        .map(str::trim)
        .find(|line| line.starts_with("let end = max(textureDimensions(terrain_hiz"))
        .unwrap();
    let source = shader.clone()
        + &lookup
        + include_str!("../../../assets/shaders/geometry.wesl")
            .split_once("// BEGIN RESIDENT TREE")
            .unwrap()
            .1
            .split_once("// END RESIDENT TREE")
            .unwrap()
            .0
        + include_str!("../../../assets/shaders/virtual_surface.wesl")
            .split_once("// BEGIN VIRTUAL LOOKUP")
            .unwrap()
            .1
            .split_once("// END VIRTUAL LOOKUP")
            .unwrap()
            .0
        + include_str!("../../../assets/shaders/geometry.wesl")
            .split_once("// BEGIN SHAPE")
            .unwrap()
            .1
            .split_once("// END SHAPE")
            .unwrap()
            .0
        + r#"
        @compute @workgroup_size(8)
        fn probe(@builtin(local_invocation_index) i: u32) {
            let cell=vec3i(-15,1,-15)+vec3i(vec3u(i&1u,(i>>1u)&1u,i>>2u))*8;
            let close=choose_voxel(86u,i,cell,2.);
            let distant=choose_voxel(86u,i,cell,0.1);
            let uv=vec2f(f32(i),0.);
            let fine=resolve(179u,uv,0.1,vec3f(0.));
            let parent=resolve(179u,uv,2.,vec3f(0.));
            output_list[105u+i]=vec4u(u32(close),u32(distant),u32(round(fine.r*100.)),u32(round(parent.g*100.)));
            let centers = array<vec3f,8>(
                vec3f(0.,0.,-5.), vec3f(8.,0.,-5.),
                vec3f(0.,-8.,-5.), vec3f(0.,0.,2.),
                vec3f(0.,0.,0.), vec3f(5.5,0.,-5.),
                vec3f(-5.5,0.,-5.), vec3f(0.,5.51,-5.)
            );
            let rejected = outside(centers[i], vec3f(0.), false, true, vec2f(1920.,1080.));
            let lo=vec3f(2.,3.,4.);
            let hi=vec3f(6.,9.,12.);
            output_list[96u+i]=vec4u(vec3u(shape_point(lo,hi,i)),0u);
            if i==0u {output_list[104u]=vec4u(vec3u(shape_point(lo,hi,8u)),0u);}
            output_list[88u+i]=vec4u(shape_corner(i,0u),shape_corner(i,1u),shape_corner(i,2u),shape_corner(i,3u));
            output_list[77u+i] = depth_entry(85u, 3u, i);
            let mip = array<u32,8>(9u,0u,1u,8u,2u,7u,3u,6u)[i];
            // EXTENT
            let old_dims = textureDimensions(terrain_hiz,mip);
            output_list[69u+i] = vec4u(select(0u,1u,rejected),end+1u,select(0u,1u,any(old_dims != end+1u)));
        }
    "#;
    let source = source.replace("// EXTENT", extent);
    let module = dev.create_shader_module(ShaderModuleDescriptor {
        label: Some("prepass visibility probe"),
        source: ShaderSource::Wgsl(source.into()),
    });
    let probe_layout = dev.create_pipeline_layout(&PipelineLayoutDescriptor {
        label: None,
        bind_group_layouts: &[Some(layout)],
        immediate_size: 48,
    });
    let probe = dev.create_compute_pipeline(&ComputePipelineDescriptor {
        label: None,
        layout: Some(&probe_layout),
        module: &module,
        entry_point: Some("probe"),
        compilation_options: Default::default(),
        cache: None,
    });
    let read = dev.create_buffer(&BufferDescriptor {
        label: None,
        size: 32 + 113 * 16,
        usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    // Reset the counters after all-hidden and reveal every meshlet again.
    for z in [0f32, 0.015, 0.5, 0.] {
        q.write_texture(
            tex.as_image_copy(),
            &bytes(&[z.to_bits()]),
            TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: None,
                rows_per_image: None,
            },
            Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
        );
        let mut enc = dev.create_command_encoder(&Default::default());
        for (i, pipeline) in pipes.iter().enumerate() {
            let mut pass = enc.begin_compute_pass(&Default::default());
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &group, &[0]);
            pass.set_immediates(
                0,
                &bytes(&[0, 2, 2f32.to_bits(), 2f32.to_bits(), 0, 0, 0, 0, 0, 0, 0, 0]),
            );
            pass.dispatch_workgroups(if i == 1 { 1 } else { 4 }, 1, 1);
        }
        {
            let mut pass = enc.begin_compute_pass(&Default::default());
            pass.set_pipeline(&probe);
            pass.set_bind_group(0, &group, &[0]);
            pass.set_immediates(0, &[0; 48]);
            pass.dispatch_workgroups(1, 1, 1);
        }
        enc.copy_buffer_to_buffer(&buffers[6], 0, &read, 0, 32);
        enc.copy_buffer_to_buffer(&buffers[7], 0, &read, 32, 113 * 16);
        q.submit([enc.finish()]);
        read.slice(..).map_async(MapMode::Read, |r| r.unwrap());
        dev.poll(PollType::wait_indefinitely()).unwrap();
        let raw = read.slice(..).get_mapped_range().unwrap();
        let vals: Vec<u32> = raw
            .as_chunks::<4>()
            .0
            .iter()
            .map(|&b| u32::from_le_bytes(b))
            .collect();
        assert_eq!(
            &vals[8 + 88 * 4..8 + 96 * 4],
            &[
                1, 5, 4, 0, 2, 6, 5, 1, 3, 7, 6, 2, 0, 4, 7, 3, 5, 6, 7, 4, 3, 2, 1, 0, 0, 1, 2, 8,
                2, 3, 0, 8
            ]
        );
        assert_eq!(
            &vals[8 + 96 * 4..8 + 105 * 4],
            &[
                2, 3, 4, 0, 2, 3, 12, 0, 6, 3, 12, 0, 6, 3, 4, 0, 2, 9, 4, 0, 2, 9, 12, 0, 6, 9,
                12, 0, 6, 9, 4, 0, 4, 9, 8, 0
            ]
        );
        for (i, expected) in [0, 1, 1, 1, 0, 0, 0, 0].into_iter().enumerate() {
            let slot = 8 + (105 + i) * 4;
            assert_eq!(
                &vals[slot..slot + 4],
                &[1, u32::from(i == 7), if i % 4 == 0 { 53 } else { 0 }, 22]
            );
            let at = 8 + (69 + i) * 4;
            assert_eq!(vals[at], expected, "prepass box {i}, z={z}");
            let mip = [9, 0, 1, 8, 2, 7, 3, 6][i];
            assert_eq!(
                &vals[at + 1..at + 3],
                &[(960u32 >> mip).max(1), (540u32 >> mip).max(1)]
            );
            if vals[at + 3] != 0 {
                println!("HIZ_PROBE previous extent differed in lane {i}, mip {mip}");
            }
        }
        for (i, (instance, face)) in [
            (3, 0),
            (3, 16),
            (4, 0),
            (4, 16),
            (4, 32),
            (5, 0),
            (5, 16),
            (5, 32),
        ]
        .into_iter()
        .enumerate()
        {
            let slot = 8 + (77 + i) * 4;
            assert_eq!((vals[slot], vals[slot + 3]), (instance, face));
        }
        for (batch, range) in [(0usize, 0..67), (1, 67..69)] {
            let mut count = 0usize;
            for idx in range.clone() {
                if z > 0.02 || (z > 0.01 && idx % 3 != 0) {
                    continue;
                }
                let (entity, start, bits, base, faces) = if idx < 65 {
                    (7, 900, 16, 0, 1025)
                } else if idx < 67 {
                    (9, 12000, 32, 65, 31)
                } else {
                    (12, 44, 16, 67, 17)
                };
                let offset = 8 + (range.start + count) * 4;
                assert_eq!(
                    &vals[offset..offset + 4],
                    &[
                        entity,
                        start + (if base == 65 { 64 } else { 96 }) * (idx - base) as u32,
                        32.min(2 * (faces - 16 * (idx - base) as u32)),
                        bits | (64 * (idx - base) as u32)
                    ]
                );
                count += 1;
            }
            assert_eq!(&vals[batch * 4..batch * 4 + 3], &[count as u32, 1, 1]);
        }
        println!("z={z} counts {} {} OK", vals[0], vals[4]);
        drop(raw);
        read.unmap();
    }
}

#[test]
fn batch_limit_never_splits_or_overflows_a_mesh() {
    assert!(super::fits(65534, 1, 65535));
    assert!(!super::fits(65534, 2, 65535));
    assert!(!super::fits(0, 65536, 65535));
    assert!(!super::fits(u32::MAX, 1, u32::MAX));
    assert!(!super::fits(0, 0, 1));
}

#[test]
fn meshlets_cover_each_quad_once() {
    for faces in [1u32, 15, 16, 17, 31, 32, 33, 1024, 1025, 0x007fffff] {
        let groups = super::meshlet_count(faces * 6);
        assert_eq!(groups, faces.div_ceil(16));
        assert!((1..=16).contains(&(faces - (groups - 1) * 16)));
    }
}

#[test]
fn depth_table_update_covers_streaming_and_cascade_changes() {
    let a = [[1; 4]; 4];
    let b = [[2; 4]; 4];
    let c = [[3; 4]; 4];
    let old = [a, b, c];
    assert!(super::changed_entries(&old, &old).is_empty());
    assert_eq!(super::changed_entries(&old, &[a, c, c]), 1..2);
    assert_eq!(super::changed_entries(&old, &[a, b, c, a]), 3..4);
    assert!(super::changed_entries(&old, &[a, b]).is_empty());
    assert_eq!(super::changed_entries(&old, &[b, c]), 0..2);
    assert_eq!(super::changed_entries(&[], &old), 0..3);
}
