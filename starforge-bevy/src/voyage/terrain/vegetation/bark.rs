//! Repeatable relief for ridged, plate-like and pale bark. The diffuse
//! atlas still supplies colour and cutout coverage for the entire tree.
use super::*;
use bevy::render::render_resource::{TextureViewDescriptor, TextureViewDimension};

const TILES: [&[u8]; 3] = [
    include_bytes!("../../../../assets/voyage/surface/bark_ridges.png"),
    include_bytes!("../../../../assets/voyage/surface/bark_plates.png"),
    include_bytes!("../../../../assets/voyage/surface/bark_lenticels.png"),
];

fn tile(bytes: &[u8]) -> Result<Image, TextureError> {
    let source = Image::from_buffer(
        bytes,
        ImageType::Extension("png"),
        CompressedImageFormats::empty(),
        false,
        ImageSampler::linear(),
        RenderAssetUsages::RENDER_WORLD,
    )?;
    let mut image = planets::bark_mips(source);
    // The integral of a periodic height derivative vanishes. Preserve
    // that limit exactly in spite of repeated 8-bit rounding.
    if let Some(data) = &mut image.data {
        let end = data.len();
        data[end - 4..end - 1].fill(128);
    }
    Ok(image)
}

pub(super) fn texture() -> Result<Image, TextureError> {
    let [ridges, plates, pores] = TILES;
    let mut image = tile(ridges)?;
    image.texture_view_descriptor = Some(TextureViewDescriptor {
        dimension: Some(TextureViewDimension::D2Array),
        ..default()
    });
    let sampler = image.sampler.get_or_init_descriptor();
    sampler.address_mode_v = ImageAddressMode::Repeat;
    sampler.anisotropy_clamp = 8;
    for bytes in [plates, pores] {
        strata::append(&mut image, tile(bytes)?);
    }
    Ok(image)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::render::render_resource::TextureFormat;

    #[test]
    fn relief_layers_wrap_without_bias_and_reduce_roughness_in_squared_space() {
        let mut image = texture().unwrap();
        let descriptor = &image.texture_descriptor;
        assert_eq!(descriptor.size.depth_or_array_layers, 3);
        assert_eq!(descriptor.format, TextureFormat::Rgba8Unorm);
        assert_eq!(descriptor.mip_level_count, 11);
        assert_eq!((image.width(), image.height()), (256, 1024));
        let sampler = image.sampler.get_or_init_descriptor();
        assert_eq!(sampler.address_mode_u, ImageAddressMode::Repeat);
        assert_eq!(sampler.address_mode_v, ImageAddressMode::Repeat);
        let mut data = image.data.as_deref().unwrap();
        for (i, tile) in TILES.into_iter().enumerate() {
            let reference = super::tile(tile).unwrap();
            assert!(data.starts_with(reference.data.as_deref().unwrap()));
            let mut base = 0.;
            for level in 0..11 {
                let n = (256usize >> level).max(1) * (1024 >> level);
                let (pixels, rest) = data.split_at(n * 4);
                data = rest;
                let mut sums = [0_u64; 4];
                for &[r, g, b, a] in pixels.as_chunks::<4>().0 {
                    sums[0] += u64::from(r);
                    sums[1] += u64::from(g);
                    sums[2] += u64::from(b);
                    sums[3] += u64::from(a).pow(2);
                }
                for &sum in &sums[..3] {
                    assert!(
                        (sum as f64 / n as f64 - 128.).abs() <= 1.5,
                        "layer {i} mip {level}"
                    );
                }
                let rms = (sums[3] as f64 / n as f64).sqrt();
                if level == 0 {
                    base = rms;
                }
                assert!((base - rms).abs() < 2., "layer {i} mip {level} rms {rms}");
                if level == 10 {
                    assert_eq!(pixels[..3], [128; 3]);
                }
            }
        }
        assert!(data.is_empty());
    }
}
