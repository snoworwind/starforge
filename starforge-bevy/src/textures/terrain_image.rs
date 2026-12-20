//! Texture upload for all near terrain buckets. Each face's UVs live in one
//! cell of the same 16 by 16 grid at every mip, down to one texel per tile.
//! Spatial filtering stays nearest (no cross-cell reads). Only the choice
//! between two adjacent levels is interpolated, so faces stay crisp up close.
use super::{Atlas, TS};
use crate::art::{ChannelClass, EdgeMode, SourceImage, build_chain, catalog};
use bevy::asset::RenderAssetUsages;
use bevy::image::{ImageFilterMode, ImageSampler};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};

const COLS: usize = 16;
const SIDE: usize = COLS * TS;
const LEVELS: u32 = TS.ilog2() + 1;

impl Atlas {
    pub(crate) fn terrain_image(&self, class: ChannelClass, pixels: Vec<u8>) -> Image {
        let format = if class == ChannelClass::Albedo {
            TextureFormat::Rgba8UnormSrgb
        } else {
            TextureFormat::Rgba8Unorm
        };
        let mut image = Image::new(
            Extent3d {
                width: SIDE as u32,
                height: SIDE as u32,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            pixels,
            format,
            RenderAssetUsages::RENDER_WORLD,
        );
        image.sampler = ImageSampler::nearest();
        if self.classic {
            return image;
        }
        // Bevy's Image::new validates only the level-0 size. Append the
        // remaining levels in upload order before giving it to Assets.
        let data = image.data.as_mut().expect("terrain pixel buffer");
        let mut size = 0;
        let offsets: [usize; LEVELS as usize] = std::array::from_fn(|level| {
            let offset = size;
            size += (SIDE >> level).pow(2) * 4;
            offset
        });
        data.resize(size, 0);
        for material in catalog::SURFACE_MATERIALS {
            let cell = self.index[material.key];
            let (col, row) = (cell % COLS, cell / COLS);
            let mut tile = Vec::with_capacity(TS * TS * 4);
            for y in 0..TS {
                let start = ((row * TS + y) * SIDE + col * TS) * 4;
                tile.extend_from_slice(&data[start..start + TS * 4]);
            }
            let source = SourceImage::new(TS as u32, TS as u32, tile);
            let chain = build_chain(material.id, class, source, EdgeMode::Clamp);
            for (level, offset) in chain.levels.iter().zip(offsets).skip(1) {
                let width = level.width as usize;
                for (y, scan) in level.pixels.chunks_exact(width * 4).enumerate() {
                    let start = offset + ((row * width + y) * COLS + col) * width * 4;
                    data[start..start + scan.len()].copy_from_slice(scan);
                }
            }
        }
        image.texture_descriptor.mip_level_count = LEVELS;
        image.sampler.get_or_init_descriptor().mipmap_filter = ImageFilterMode::Linear;
        image
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::art::pbr;

    #[test]
    fn packed_mips_match_independent_tiles_in_any_cell_for_all_channels() {
        let order = (0..catalog::MATERIAL_COUNT).rev().collect::<Vec<_>>();
        let atlas = Atlas::build_with_order(&order).unwrap();
        for (class, pixels) in [
            (ChannelClass::Albedo, atlas.to_image()),
            (ChannelClass::Normal, pbr::build_normal_atlas(&atlas)),
            (ChannelClass::LinearData, pbr::build_orm_atlas(&atlas)),
            (ChannelClass::LinearData, pbr::build_emission_atlas(&atlas)),
        ] {
            let image = atlas.terrain_image(class, pixels.clone());
            assert_eq!(image.texture_descriptor.mip_level_count, 5);
            let data = image.data.unwrap();
            assert_eq!(
                data.len(),
                (256 * 256 + 128 * 128 + 64 * 64 + 32 * 32 + 16 * 16) * 4
            );
            assert_eq!(&data[..pixels.len()], &pixels[..]);
            for material in catalog::SURFACE_MATERIALS {
                let cell = atlas.index[material.key];
                let mut tile = vec![];
                for y in 0..16 {
                    let pos = (cell / 16 * 16 + y) * 256 + cell % 16 * 16;
                    tile.extend_from_slice(&pixels[pos * 4..pos * 4 + 64]);
                }
                let source = SourceImage::new(16, 16, tile);
                let mut offset = 0;
                for level in build_chain(material.id, class, source, EdgeMode::Clamp).levels {
                    let w = level.width as usize;
                    let stride = 16 * w * 4;
                    let start = offset + cell / 16 * w * stride + cell % 16 * w * 4;
                    for (y, row) in level.pixels.chunks_exact(w * 4).enumerate() {
                        let pos = start + y * stride;
                        assert_eq!(row, &data[pos..pos + w * 4], "{} {w}", material.key);
                    }
                    offset += 16 * w * stride;
                }
            }
        }
    }

    #[test]
    fn classic_preset_keeps_exact_single_level_upload() {
        let atlas = Atlas::build_classic();
        let image = atlas.terrain_image(ChannelClass::Albedo, atlas.to_image());
        assert_eq!(image.texture_descriptor.mip_level_count, 1);
        assert_eq!(image.data.unwrap(), atlas.to_image());
    }
}
