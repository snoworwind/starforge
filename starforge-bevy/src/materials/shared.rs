//! Per-frame values are shared by all terrain materials. Only texture and
//! pipeline changes require re-preparing a material or its bind group.
use super::*;
use bevy::{
    ecs::system::{SystemParamItem, lifetimeless::SRes},
    render::{
        GpuResourceAppExt, Render, RenderApp, RenderSystems,
        extract_resource::{ExtractResource, ExtractResourcePlugin},
        render_resource::*,
        renderer::{RenderDevice, RenderQueue},
    },
};

#[derive(ShaderType, Default, Copy, Clone, PartialEq)]
pub(super) struct SurfaceUniform {
    pub sun_wet: Vec4,
    pub tint_strength: Vec4,
    pub terrain_sky: Vec4,
    pub wave: Vec4,
    pub echo: Vec4,
}

#[derive(Resource, Default, Clone, ExtractResource)]
#[extract_app(RenderApp)]
pub(super) struct FrameLighting {
    pub surface: SurfaceUniform,
    pub water: WaterReflectionUniform,
}

#[derive(Resource)]
pub struct TerrainBuffers {
    surface: UniformBuffer<SurfaceUniform>,
    water: UniformBuffer<WaterReflectionUniform>,
}

impl FromWorld for TerrainBuffers {
    fn from_world(world: &mut World) -> Self {
        let device = world.resource::<RenderDevice>();
        let queue = world.resource::<RenderQueue>();
        let mut surface = UniformBuffer::default();
        let mut water = UniformBuffer::default();
        surface.write_buffer(device, queue);
        water.write_buffer(device, queue);
        Self { surface, water }
    }
}

fn upload(
    lighting: Res<FrameLighting>,
    mut gpu: ResMut<TerrainBuffers>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
) {
    // UniformBuffer::set preserves the allocation and every existing binding.
    if *gpu.surface.get() != lighting.surface {
        gpu.surface.set(lighting.surface);
        gpu.surface.write_buffer(&device, &queue);
    }
    if *gpu.water.get() != lighting.water {
        gpu.water.set(lighting.water);
        gpu.water.write_buffer(&device, &queue);
    }
}

// Delegate texture readiness, fallbacks and sampler layout to Bevy. Bind
// the same fixed-size uniform allocation for every instance of each type.
macro_rules! shared_uniform {
    ($extension:ty, $maps:ty, $field:ident, $uniform:ty, $slot:literal) => {
        impl AsBindGroup for $extension {
            type Data = <$maps as AsBindGroup>::Data;
            type Param = (<$maps as AsBindGroup>::Param, SRes<TerrainBuffers>);
            fn label() -> &'static str {
                stringify!($extension)
            }
            fn bind_group_data(&self) -> Self::Data {
                self.0.bind_group_data()
            }
            fn build_bind_group(
                &self,
                layout: &BindGroupLayout,
                device: &RenderDevice,
                param: &mut SystemParamItem<'_, '_, Self::Param>,
                force: bool,
                output: &mut BindGroupBuilder,
            ) -> Result<(), AsBindGroupError> {
                self.0
                    .build_bind_group(layout, device, &mut param.0, force, output)?;
                let buffer = param
                    .1
                    .$field
                    .buffer()
                    .ok_or(AsBindGroupError::RetryNextUpdate)?;
                output
                    .binding_resources
                    .push(($slot, UnpreparedBindingResource::Buffer(buffer.clone())));
                Ok(())
            }
            fn bind_group_layout_entries(
                device: &RenderDevice,
                force: bool,
            ) -> Vec<BindGroupLayoutEntry> {
                let mut entries = <$maps>::bind_group_layout_entries(device, force);
                entries.push(BindGroupLayoutEntry {
                    binding: $slot,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Buffer {
                        ty: BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: Some(<$uniform>::min_size()),
                    },
                    count: None,
                });
                entries
            }
        }
    };
}
shared_uniform!(Relief, ReliefMaps, surface, SurfaceUniform, 102);
shared_uniform!(
    WaterReflectionExtension,
    WaterMaps,
    water,
    WaterReflectionUniform,
    101
);
shared_uniform!(
    CurvedWaterReflectionExtension,
    WaterMaps,
    water,
    WaterReflectionUniform,
    101
);

pub(super) struct TerrainLightingPlugin;
impl Plugin for TerrainLightingPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<FrameLighting>()
            .add_plugins(ExtractResourcePlugin::<FrameLighting>::default());
        if let Some(render) = app.get_sub_app_mut(RenderApp) {
            render
                .init_gpu_resource::<TerrainBuffers>()
                .add_systems(Render, upload.in_set(RenderSystems::PrepareResources));
        }
    }
}
