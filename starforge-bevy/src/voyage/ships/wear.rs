//! The material bake registers handling marks in pigment, roughness and
//! relief while the substrate masks are still available. Preserve those
//! relationships as the matching GLB and cabin maps stream in separately.
use super::*;

pub(super) fn needs_filter(image: &Image) -> bool {
    let texels = image.width() as usize * image.height() as usize;
    texels > 1
        && image.texture_descriptor.mip_level_count == 1
        && image
            .data
            .as_deref()
            .is_some_and(|data| data.len() == texels * 4)
}

pub(super) fn filtered(pixels: Image, name: &str) -> Image {
    let srgb = pixels.texture_descriptor.format.is_srgb();
    if srgb
        && name == "laminate.png"
        && pixels.width() == pixels.height()
        && pixels.width().is_power_of_two()
    {
        return laminate_mips(pixels);
    }
    let mut mip = if !srgb && (name == "coating.png" || name.ends_with("_orm.png")) {
        let mut orm = super::super::planets::orm_mips(pixels);
        if matches!(
            name,
            "coating.png"
                | "alloy_orm.png"
                | "fibre_orm.png"
                | "upholstery_orm.png"
                | "enamel_orm.png"
                | "tread_orm.png"
                | "jack_orm.png"
        ) {
            filter_glints(&mut orm);
        }
        orm
    } else if !srgb
        && (name == "thermal.png" || name.ends_with("_normal.png"))
        && pixels.width() == pixels.height()
        && pixels.width().is_power_of_two()
    {
        normal_mips(pixels)
    } else {
        super::super::planets::mips(pixels, srgb, true)
    };
    let desc = mip.sampler.get_or_init_descriptor();
    desc.address_mode_v = ImageAddressMode::Repeat;
    desc.anisotropy_clamp = 4;
    mip
}

// The glass uses straight alpha. A dark opaque heater trace and clear
// sky in one footprint must integrate as a premultiplied colour, or the
// clear part adds light to the opaque mask as the camera pulls back.
// Carry the linear sums through the whole chain. Only the emitted mip
// is unpremultiplied and quantized, never the input to the next level.
fn laminate_mips(mut image: Image) -> Image {
    let sampler = image.sampler.get_or_init_descriptor();
    sampler.mipmap_filter = bevy::image::ImageFilterMode::Linear;
    sampler.address_mode_u = ImageAddressMode::ClampToEdge;
    sampler.address_mode_v = ImageAddressMode::ClampToEdge;
    sampler.anisotropy_clamp = 8;
    let mut side = image.width() as usize;
    let data = image.data.as_mut().expect("decoded pressure laminate");
    // Convert on either side of the average. Tabulate the sRGB code
    // boundaries once instead of running a power per output channel.
    let decode: [f32; 256] =
        std::array::from_fn(|v| Srgba::gamma_function(v as f32 / 255.) * 65535.);
    let mut encode = vec![255u8; 65536];
    let mut start = 0;
    for code in 0..255 {
        let end = (Srgba::gamma_function((code as f32 + 0.5) / 255.) * 65535.).ceil() as usize;
        encode[start..end].fill(code as u8);
        start = end;
    }
    // Left-to-right reduction consumes each 2x2 block before reusing
    // its memory. One quarter-size scratch level is enough for the chain.
    let mut sums = vec![[0f32; 4]; side * side / 4];
    let mut first = true;
    data.reserve(data.len() / 3);
    while side > 1 {
        let next = side / 2;
        for y in 0..next {
            for x in 0..next {
                let i = 2 * (y * side + x);
                let mut sum = [0f32; 4];
                for j in [i, i + 1, i + side, i + side + 1] {
                    if first {
                        let a = f32::from(data[4 * j + 3]);
                        for k in 0..3 {
                            sum[k] += decode[usize::from(data[4 * j + k])] * a;
                        }
                        sum[3] += a;
                    } else {
                        for k in 0..4 {
                            sum[k] += sums[j][k];
                        }
                    }
                }
                let average = sum.map(|v| v * 0.25);
                sums[y * next + x] = average;
                let inverse = 1. / average[3].max(1.0e-8);
                let rgb = |v: f32| encode[((v * inverse + 0.5) as usize).min(65535)];
                data.extend_from_slice(&[
                    rgb(average[0]),
                    rgb(average[1]),
                    rgb(average[2]),
                    (average[3] + 0.5) as u8,
                ]);
            }
        }
        image.texture_descriptor.mip_level_count += 1;
        first = false;
        side = next;
    }
    image
}

#[test]
fn opaque_frit_keeps_its_colour_across_transparent_texels() {
    use bevy::image::ImageFilterMode;
    use bevy::render::render_resource::TextureFormat;
    let mut tile = Image::default();
    tile.texture_descriptor.format = TextureFormat::Rgba8UnormSrgb;
    tile.texture_descriptor.size.width = 4;
    tile.texture_descriptor.size.height = 4;
    let mut base = [255, 255, 255, 0].repeat(16);
    base[..4].copy_from_slice(&[33, 66, 99, 255]);
    tile.data = Some(base.clone());
    let mut mips = filtered(tile, "laminate.png");
    let desc = mips.sampler.get_or_init_descriptor();
    assert_eq!(desc.mipmap_filter, ImageFilterMode::Linear);
    assert_eq!(desc.address_mode_u, ImageAddressMode::ClampToEdge);
    assert_eq!(desc.address_mode_v, ImageAddressMode::ClampToEdge);
    assert_eq!(desc.anisotropy_clamp, 8);
    assert_eq!(mips.texture_descriptor.mip_level_count, 3);
    let data = mips.data.unwrap();
    assert_eq!(data[..64], base);
    assert_eq!(data[64..68], [33, 66, 99, 64]);
    assert_eq!(data[68..80], [0; 12]);
    assert_eq!(data[80..], [33, 66, 99, 16]);

    // Opaque red and one-third-opaque blue contribute a 3:1 ratio
    // in linear light. The two completely clear whites add no colour.
    let mut tint = Image::default();
    tint.texture_descriptor.format = TextureFormat::Rgba8UnormSrgb;
    tint.texture_descriptor.size.width = 2;
    tint.texture_descriptor.size.height = 2;
    tint.data = Some(vec![
        255, 0, 0, 255, 0, 0, 255, 85, 255, 255, 255, 0, 255, 255, 255, 0,
    ]);
    let data = filtered(tint, "laminate.png").data.unwrap();
    assert_eq!(data[16..], [225, 0, 137, 85]);
}

// Repeatedly rounding 2×2 averages upward tilts an otherwise level
// normal field. The hull's 2×2 mip used to lean over a degree toward
// (+U,+V). Carry the unused quarter steps into the next texel so the
// integral of each component is rounded just once per mip. Traverse
// alternate rows backwards to keep the error local at row boundaries.
// Preserve vector lengths: the matching ORM bake uses that variance.
fn normal_mips(mut image: Image) -> Image {
    let sampler = image.sampler.get_or_init_descriptor();
    sampler.mipmap_filter = bevy::image::ImageFilterMode::Linear;
    sampler.address_mode_u = ImageAddressMode::Repeat;
    let mut width = image.width() as usize;
    let data = image.data.as_mut().expect("decoded normal map");
    data.reserve(data.len() / 3);
    let mut start = 0;
    while width > 1 {
        let next = data.len();
        data.resize(next + width * width, 0);
        let (source, dest) = data.split_at_mut(next);
        let source = source[start..].as_chunks::<4>().0;
        let half = width / 2;
        let mut carry = [2_u16, 1, 2, 2];
        for (row, pixels) in dest.chunks_exact_mut(half * 4).enumerate() {
            for x in 0..half {
                let col = if row & 1 == 0 { x } else { half - 1 - x };
                let top = row * 2 * width + col * 2;
                let bottom = top + width;
                for (channel, remainder) in carry.iter_mut().enumerate() {
                    let sum = *remainder
                        + u16::from(source[top][channel])
                        + u16::from(source[top + 1][channel])
                        + u16::from(source[bottom][channel])
                        + u16::from(source[bottom + 1][channel]);
                    pixels[col * 4 + channel] = (sum / 4) as u8;
                    *remainder = sum % 4;
                }
            }
        }
        start = next;
        width = half;
        image.texture_descriptor.mip_level_count += 1;
    }
    image
}

#[test]
fn flat_normal_fields_do_not_accumulate_a_highlight_bias() {
    use bevy::render::render_resource::TextureFormat;
    let mut tile = Image::default();
    tile.texture_descriptor.format = TextureFormat::Rgba8Unorm;
    tile.texture_descriptor.size.width = 64;
    tile.texture_descriptor.size.height = 64;
    let base = [127, 128, 255, 255, 128, 127, 255, 255].repeat(64 * 32);
    tile.data = Some(base.clone());
    for name in ["thermal.png", "alloy_normal.png"] {
        let image = filtered(tile.clone(), name);
        assert_eq!(image.texture_descriptor.mip_level_count, 7);
        let pixels = image.data.unwrap();
        assert_eq!(pixels[..base.len()], base);
        let mut offset = base.len();
        for side in [32, 16, 8, 4, 2, 1] {
            let count = side * side;
            let end = offset + count * 4;
            let mut sum = [0; 2];
            for p in pixels[offset..end].as_chunks::<4>().0 {
                for c in 0..2 {
                    assert!((127..=128).contains(&p[c]));
                    sum[c] += i32::from(p[c]) * 2 - 255;
                }
                assert_eq!(p[2..], [255, 255]);
            }
            assert!(sum.into_iter().all(|s| s.abs() <= 1));
            offset = end;
        }
        assert_eq!(offset, pixels.len());
    }
}

/// Unresolved relief scatters a wider highlight. voyage_finish.mip_gloss_loss
/// stores one inverted roughness increment per reduced texel in the unused
/// ORM alpha channel, in mip order. An opaque legacy texture is neutral.
/// Apply after RMS filtering: the variance for each level already includes
/// the finer levels, so feeding it back into downsampling would count it twice.
fn filter_glints(orm: &mut Image) {
    let size = orm.width() as usize;
    if size != orm.height() as usize || !size.is_power_of_two() {
        return;
    }
    if let Some(data) = orm.data.as_deref_mut() {
        broaden(data, size * size);
    }
}

fn broaden(data: &mut [u8], texels: usize) {
    let (base, mips) = data.split_at_mut(texels * 4);
    for (pixel, mask) in mips
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(base.as_chunks::<4>().0.iter())
    {
        pixel[1] = pixel[1].saturating_add(255 - mask[3]);
    }
}

#[test]
fn only_the_packed_finishes_broaden_their_highlights() {
    use bevy::render::render_resource::TextureFormat;
    let mut tile = Image::default();
    tile.texture_descriptor.format = TextureFormat::Rgba8Unorm;
    tile.texture_descriptor.size.width = 2;
    tile.texture_descriptor.size.height = 2;
    tile.data = Some([245, 90, 77, 238].repeat(4));
    assert!(needs_filter(&tile));
    assert!(!needs_filter(&Image::default()));
    for (name, expected) in [
        ("coating.png", 107),
        ("alloy_orm.png", 107),
        ("fibre_orm.png", 107),
        ("upholstery_orm.png", 107),
        ("enamel_orm.png", 107),
        ("tread_orm.png", 107),
        ("jack_orm.png", 107),
        ("unpacked_orm.png", 90),
        ("thermal.png", 90),
    ] {
        let mip = filtered(tile.clone(), name);
        assert!(!needs_filter(&mip));
        let data = mip.data.unwrap();
        assert_eq!(&data[..16], tile.data.as_ref().unwrap().as_slice());
        assert_eq!(data[16..], [245, expected, 77, 238]);
    }
}

#[test]
fn unresolved_relief_broadens_only_the_matching_mip_highlight() {
    // A 4×4 tile, then 2×2 and 1×1. Keep resident scuffs and all other
    // channels intact, even when the corresponding albedo is nearly black.
    let mut data = [39, 225, 107, 255].repeat(16 + 4 + 1);
    let legacy = data.clone();
    broaden(&mut data, 16);
    assert_eq!(data, legacy);
    for (i, delta) in [0, 1, 27, 44, 13].into_iter().enumerate() {
        data[4 * i + 3] -= delta;
    }
    let before = data.clone();
    broaden(&mut data, 16);
    assert_eq!(data[..64], before[..64]);
    for (pixel, target) in data[64..]
        .as_chunks::<4>()
        .0
        .iter()
        .zip([225, 226, 252, 255, 238])
    {
        assert_eq!(*pixel, [39, target, 107, 255]);
    }
}
