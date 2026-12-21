//! Snapshot the opaque HDR target for both water mesh types. Keeping water
//! in the transparent pass preserves its sorting against clouds and far land.
use bevy::{
    asset::RenderAssetUsages,
    camera::Hdr,
    core_pipeline::{
        core_3d::{main_opaque_pass_3d, main_transparent_pass_3d},
        prepass::DepthPrepass,
        schedule::{Core3d, Core3dSystems},
    },
    prelude::*,
    render::{
        RenderApp,
        extract_component::{ExtractComponent, ExtractComponentPlugin},
        render_asset::RenderAssets,
        render_resource::{Extent3d, TextureDimension, TextureFormat, TextureUsages},
        renderer::{RenderContext, ViewQuery},
        texture::GpuImage,
        view::ViewTarget,
    },
};

#[derive(Component, Clone, Default, ExtractComponent)]
#[extract_app(RenderApp)]
pub(crate) struct SceneColor {
    pub image: Option<Handle<Image>>,
    size: UVec2,
}

pub(super) fn install(app: &mut App) {
    app.add_plugins(ExtractComponentPlugin::<SceneColor>::default())
        .add_systems(Update, resize);
    if let Some(render) = app.get_sub_app_mut(RenderApp) {
        render.add_systems(
            Core3d,
            copy_opaque
                .after(main_opaque_pass_3d)
                .before(main_transparent_pass_3d)
                .in_set(Core3dSystems::MainPass),
        );
    }
}

fn resize(
    mut cameras: Query<(&Camera, &mut SceneColor, &Msaa, Has<Hdr>, Has<DepthPrepass>)>,
    mut images: ResMut<Assets<Image>>,
    mode: Option<Res<crate::space::FlightMode>>,
) {
    for (cam, mut buffer, msaa, hdr, depth) in &mut cameras {
        let size = cam.physical_target_size().unwrap_or_default();
        if !hdr
            || *msaa != Msaa::Off
            || !depth
            || size.min_element() == 0
            || !mode.as_deref().is_some_and(|m| m.ground_scene())
        {
            if buffer.image.is_some() {
                *buffer = default();
            }
            continue;
        }
        if size == buffer.size {
            continue;
        }
        let mut image = Image::new_uninit(
            Extent3d {
                width: size.x,
                height: size.y,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            TextureFormat::Rgba16Float,
            RenderAssetUsages::RENDER_WORLD,
        );
        image.texture_descriptor.usage = TextureUsages::COPY_DST | TextureUsages::TEXTURE_BINDING;
        buffer.image = Some(images.add(image));
        buffer.size = size;
    }
}

fn copy_opaque(
    view: ViewQuery<(&ViewTarget, &SceneColor)>,
    images: Res<RenderAssets<GpuImage>>,
    mut ctx: RenderContext,
) {
    let (target, buffer) = view.into_inner();
    let Some(dest) = buffer.image.as_ref().and_then(|h| images.get(h)) else {
        return;
    };
    let src = target.main_texture();
    if src.size() == dest.texture.size()
        && src.format() == dest.texture.format()
        && src.usage().contains(TextureUsages::COPY_SRC)
    {
        ctx.command_encoder().copy_texture_to_texture(
            src.as_image_copy(),
            dest.texture.as_image_copy(),
            src.size(),
        );
    }
}
