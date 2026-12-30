//! One metre in U, one circumference in V. Compute all finishes at the
//! same crossing so the retroreflector never sits below its covering yarn.
use super::*;

const WIDTH: usize = 1024;
const HEIGHT: usize = 128;

#[derive(Clone, Copy)]
struct Sample {
    dye: Vec3,
    normal: Vec3,
    tracer: Vec3,
    roughness: f32,
}

fn yarn(u: f32, v: f32) -> Sample {
    let a = 8. * v + 72. * u;
    let b = 8. * v - 72. * u;
    let over = (a.floor() as i32 + b.floor() as i32).rem_euclid(2) == 0;
    let (strand, sign) = if over { (a, 1.) } else { (b, -1.) };
    let f = strand.rem_euclid(1.);
    let (crest, slope) = (std::f32::consts::PI * f).sin_cos();
    let tracer = (strand.floor() as i32).rem_euclid(8) == 0;
    let (fibre, ridge) = (std::f32::consts::TAU * 3. * f).sin_cos();
    // Broad, dark-edged full metre; half-metre double dash; narrow
    // quarter marks. The interval remains readable from either side.
    let metre = u < 0.064;
    let half = ((u - 0.5).abs() - 0.009).abs() < 0.004;
    let quarter = (u.rem_euclid(0.5) - 0.25).abs() < 0.0035;
    let band = metre || half || quarter;
    let dark = (metre && !(0.017..0.049).contains(&u)) || quarter;
    let tint = if dark {
        Vec3::new(43., 35., 29.)
    } else if band {
        Vec3::new(249., 247., 227.)
    } else if tracer {
        Vec3::new(204., 78., 29.)
    } else {
        Vec3::new(252., 172., 46.)
    };
    let amplitude = if band { 0.16 } else { 1. };
    let detail = crest * crest * amplitude;
    let grade = amplitude * slope + 0.14 * ridge * detail;
    // At 32 mm diameter the physical frequencies of the two axes are
    // 72 and 79.6 cycles/m. Encode the gradient in that tangent basis.
    let normal = Vec3::new(-0.28 * sign * grade, -0.31 * grade, 1.).normalize();
    let roughness = if dark {
        0.72
    } else if band {
        0.39
    } else {
        (if tracer { 0.64 } else { 0.84 }) - 0.15 * crest + 0.034 * fibre
    };
    Sample {
        dye: tint * (0.73 + 0.32 * crest + 0.043 * fibre * detail),
        normal,
        tracer: tint * if tracer || band { 1. } else { 0.43 },
        roughness,
    }
}

fn image(pixels: Vec<u8>, format: TextureFormat) -> Image {
    let mut image = Image::new(
        Extent3d {
            width: WIDTH as u32,
            height: HEIGHT as u32,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        pixels,
        format,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.sampler = ImageSampler::linear();
    image.sampler.get_or_init_descriptor().address_mode_v = ImageAddressMode::Repeat;
    image
}

pub(in crate::voyage::eva_kit) fn jacket() -> [Image; 4] {
    let bytes = || Vec::with_capacity(WIDTH * HEIGHT * 4);
    let (mut colour, mut bump, mut tracer, mut finish) = (bytes(), bytes(), bytes(), bytes());
    let pack = |v: Vec3| v.to_array().map(|c| c.round() as u8);
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let u = (x as f32 + 0.5) / WIDTH as f32;
            let v = (y as f32 + 0.5) / HEIGHT as f32;
            let s = yarn(u, v);
            colour.extend(pack(s.dye));
            colour.push(255);
            bump.extend(pack((s.normal + Vec3::ONE) * 127.5));
            bump.push(255);
            tracer.extend(pack(s.tracer));
            tracer.push(255);
            finish.extend([255, (255. * s.roughness).round() as u8, 0, 255]);
        }
    }
    use crate::voyage::planets::{mips, orm_mips};
    let srgb = TextureFormat::Rgba8UnormSrgb;
    let linear = TextureFormat::Rgba8Unorm;
    [
        mips(image(colour, srgb), true, true),
        mips(image(bump, linear), false, true),
        mips(image(tracer, srgb), true, true),
        orm_mips(image(finish, linear)),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagonal_yarns_have_a_repeatable_root_and_consistent_countdown_marks() {
        for y in 0..64 {
            let v = (y as f32 + 0.5) / 64.;
            for u in [0.125, 0.25, 0.3125, 0.49, 0.75] {
                let a = yarn(u, v);
                let b = yarn(u, v + 1.);
                assert!(a.normal.distance(b.normal) < 1e-4);
                assert!(a.dye.distance(b.dye) < 0.01);
                assert!((a.roughness - b.roughness).abs() < 1e-4);
            }
            assert!(yarn(0.491, v).dye.z > 150.);
            assert!(yarn(0.509, v).dye.z > 150.);
            assert!(yarn(0.25, v).dye.x < 50.);
            assert!(yarn(0.75, v).dye.x < 50.);
            assert!(yarn(0.032, v).roughness < yarn(0.38, v).roughness);
        }
    }
}
