//! The planets span a wide range of apparent scales, from local basins
//! filling the window to a small disc on departure. Reuse the atlas mips
//! from the image workers, including ice and coastline area fractions.
use super::*;
use bevy::math::VectorSpace;
use std::f32::consts::TAU;

const DEFAULT: usize = 256;
pub(super) const FINE: usize = 2048;
pub(super) const ROCK: usize = 1024;
pub(super) const RELIEF: usize = 1440;
const LAST: usize = 16;

pub(super) struct Albedo(Atlas<[u8; 4]>);
pub(super) struct Coast(Atlas<[u8; 2]>);
pub(super) struct Polar(Atlas<[u8; 2]>);
pub(super) struct Slopes(Atlas<[u8; 4]>);
struct Atlas<T> {
    width: usize,
    levels: Vec<Box<[T]>>,
}

#[derive(Clone, Copy)]
pub(super) struct Location {
    uv: Vec2,
    span: f32,
}

impl Location {
    pub(super) fn at(n: Vec3, footprint: f32) -> Self {
        // The area of an equirectangular texel scales with cos(latitude).
        // Shrink the longitude resolution toward either pole. The angular
        // footprint already incorporates oblique incidence.
        let parallel = n.xz().length();
        let uv = Vec2::new(
            0.5 - n.z.atan2(n.x) / TAU,
            0.5 - n.y.atan2(parallel) * (2. / TAU),
        );
        let span = footprint / (TAU * parallel.max(footprint).max(0.0001).sqrt());
        Self { uv, span }
    }
}

impl<T> Atlas<T> {
    fn read(image: &Image, first: usize, decode: impl Fn(&[u8; 4]) -> T) -> Option<Self> {
        let mut width = first;
        while width > DEFAULT && weather::mip(image, width, width / 2).is_none() {
            width /= 2;
        }
        let mut levels = Vec::new();
        let mut w = width;
        while w >= if first > DEFAULT { LAST } else { DEFAULT } {
            let Some(mip) = weather::mip(image, w, w / 2) else {
                break;
            };
            levels.push(mip.iter().map(&decode).collect());
            w /= 2;
        }
        // Do not commit the once-only cache if the uploaded base is
        // incomplete. A 256-wide atlas remains a valid fallback.
        (w < DEFAULT).then_some(Self { width, levels })
    }

    fn sample<V: VectorSpace<Scalar = f32>>(&self, loc: Location, read: impl Fn(&T) -> V) -> V {
        let index = (loc.span * self.width as f32)
            .max(1.)
            .log2()
            .min((self.levels.len() - 1) as f32);
        let i = index as usize;
        let layer = |k: usize| {
            let data = &self.levels[k];
            let width = self.width >> k;
            let h = width / 2;
            let u = loc.uv.x * width as f32 - 0.5;
            let v = (loc.uv.y * h as f32 - 0.5).clamp(0., (h - 1) as f32);
            // The crater DEMs are 1440 pixels wide. UV is already
            // wrapped into [0,1], so only the seam needs adjusting.
            let x = if u < 0. { width - 1 } else { u as usize };
            let xx = if x + 1 == width { 0 } else { x + 1 };
            let y = v as usize * width;
            let yy = (y + width).min((h - 1) * width);
            let row = |start| read(&data[start + x]).lerp(read(&data[start + xx]), u - u.floor());
            let ordinary = row(y).lerp(row(yy), v.fract());
            // The final half-row lies between the last sample centre
            // and a single point. Converge to a common azimuth mean
            // instead of retaining the incoming meridian at the pole.
            let edge = loc.uv.y.min(1. - loc.uv.y) * width as f32;
            if edge >= 1. {
                return ordinary;
            }
            let count = width.min(16);
            let mut pole = V::ZERO;
            let start = if loc.uv.y < 0.5 { 0 } else { (h - 1) * width };
            for j in 0..count {
                pole = pole + read(&data[start + (2 * j + 1) * width / (2 * count)]);
            }
            (pole / count as f32).lerp(ordinary, edge.clamp(0., 1.))
        };
        let a = layer(i);
        if index == i as f32 {
            a
        } else {
            a.lerp(layer(i + 1), index.fract())
        }
    }
}

// Match Rgba8UnormSrgb before interpolation. Alpha is linear coverage.
fn linear(code: u8) -> f32 {
    static LUT: std::sync::OnceLock<[f32; 256]> = std::sync::OnceLock::new();
    LUT.get_or_init(|| {
        std::array::from_fn(|i| {
            let x = i as f32 / 255.;
            if i <= 10 {
                x / 12.92
            } else {
                ((x + 0.055) / 1.055).powf(2.4)
            }
        })
    })[code as usize]
}

impl Albedo {
    pub(super) fn read(image: &Image, body: usize) -> Option<Self> {
        let width = match body {
            2 => FINE,
            0 | 3 | 4 => ROCK,
            _ => DEFAULT,
        };
        Atlas::read(image, width, |p| *p).map(Self)
    }
    pub(super) fn colour(&self, loc: Location) -> Vec4 {
        self.0.sample(loc, |&[r, g, b, a]| {
            Vec4::new(linear(r), linear(g), linear(b), a as f32 / 255.)
        })
    }
    #[cfg(test)]
    pub(super) fn sample(&self, n: Vec3) -> Vec3 {
        self.colour(Location::at(n, 0.)).truncate()
    }
}

impl<T> Atlas<T> {
    // Linear slope channels and east/west horizons come from the same
    // DEM worker as the visible globe. Its odd mip widths (45, 11)
    // follow the GPU layout, including the 22 by 11 intermediate level.
    fn relief(image: &Image, decode: impl Fn(&[u8; 4]) -> T) -> Option<Self> {
        if image.texture_descriptor.format != TextureFormat::Rgba8Unorm
            || (image.width(), image.height()) != (RELIEF as u32, (RELIEF / 2) as u32)
        {
            return None;
        }
        let mut src = image.data.as_deref()?.as_chunks::<4>().0;
        let mut levels = Vec::new();
        for k in 0..image.texture_descriptor.mip_level_count.min(8) {
            let size = (RELIEF >> k) * ((RELIEF / 2) >> k);
            let (slice, rest) = src.split_at_checked(size)?;
            levels.push(slice.iter().map(&decode).collect());
            src = rest;
        }
        (!levels.is_empty()).then_some(Self {
            width: RELIEF,
            levels,
        })
    }
}

impl Polar {
    pub(super) fn read(image: &Image) -> Option<Self> {
        // Only keep the BA horizon pair. The signed elevation grid is
        // already resident in terrain and cannot be filtered bytewise.
        Atlas::relief(image, |&[_, _, n, s]| [n, s]).map(Self)
    }
    pub(super) fn readout(&self, loc: Location) -> Vec2 {
        self.0.sample(loc, |p| Vec2::from_array(p.map(f32::from))) / 510.
    }
}
impl Slopes {
    pub(super) fn read(image: &Image) -> Option<Self> {
        Atlas::relief(image, |p| *p).map(Self)
    }

    pub(super) fn readout(&self, loc: Location) -> Vec4 {
        let texel = self.0.sample(loc, |p| Vec4::from_array(p.map(f32::from)));
        (texel - Vec4::new(128., 128., 0., 0.)) / Vec4::new(240., 240., 510., 510.)
    }
}

impl Coast {
    pub(super) fn from_fields(fields: &Image) -> Option<Self> {
        Atlas::read(fields, FINE, |&[r, g, _, _]| [r, g]).map(Self)
    }
    pub(super) fn fractions(&self, loc: Location) -> Vec2 {
        self.0
            .sample(loc, |&[r, g]| Vec2::new(r as f32, g as f32) / 255.)
    }
    #[cfg(test)]
    pub(super) fn land(&self, n: Vec3) -> f32 {
        self.fractions(Location::at(n, TAU / DEFAULT as f32)).x
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn odd_relief_mips_wrap_all_four_horizons_without_reading_past_the_poles() {
        let mut image = Image::new(
            Extent3d {
                width: 1440,
                height: 720,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            vec![0; 1440 * 720 * 4],
            TextureFormat::Rgba8Unorm,
            RenderAssetUsages::MAIN_WORLD,
        );
        let data = image.data.as_mut().unwrap();
        data.clear();
        for level in 0..8 {
            let w = 1440 >> level;
            for i in 0..w * (w / 2) {
                data.extend_from_slice(&[128 + level, 128, if i % w == 0 { 204 } else { 0 }, 51]);
            }
        }
        image.texture_descriptor.mip_level_count = 8;
        let slopes = Slopes::read(&image).unwrap();
        let polar = Polar::read(&image).unwrap();
        for level in 0..8 {
            let span = (1 << level) as f32 / 1440.;
            let read = |u, v| Location {
                uv: Vec2::new(u, v),
                span,
            };
            let l = slopes.readout(read(0., 0.45));
            let r = slopes.readout(read(1., 0.45));
            assert_eq!(l, r);
            let expected = Vec4::new(level as f32 / 240., 0., 0.2, 0.1);
            assert!(l.distance(expected) < 1e-5);
            assert!(l.zw().distance(polar.readout(read(1., 0.45))) < 1e-5);
            for y in [0., 1.] {
                assert_eq!(slopes.readout(read(0.3, y)), slopes.readout(read(0.7, y)));
            }
        }
        image.data.as_mut().unwrap().pop();
        assert!(Slopes::read(&image).is_none() && Polar::read(&image).is_none());
    }

    #[test]
    fn rocky_bakes_track_survey_arrival_motion_and_shadow_direction() {
        for body in [0, 3, 4] {
            let mut p = Position::anchor(body);
            p.altitude = 80000.;
            let prior = Probe::new(p, 0.);
            let mut mapped = prior.clone();
            mapped.rock = Some(Arc::new(Slopes(Atlas {
                width: 2,
                levels: vec![vec![[128, 128, 0, 0]; 2].into()],
            })));
            assert!(!prior.same_sky(&mapped));
            let mut latest = mapped.clone();
            latest.polar = Some(Arc::new(Polar(Atlas {
                width: 2,
                levels: vec![vec![[0, 0]; 2].into()],
            })));
            assert!(!mapped.same_sky(&latest));
            let mut moved = latest.clone();
            moved.frame = latest.frame * Mat3::from_rotation_x(0.0008);
            assert!(latest.matches(&moved));
            moved.frame = latest.frame * Mat3::from_rotation_x(0.0013);
            assert!(!latest.same_region(&moved));
            let mut later = latest.clone();
            later.sun =
                Quat::from_axis_angle(latest.sun.any_orthonormal_vector(), 0.022) * latest.sun;
            assert!(!latest.matches(&later));
        }
    }

    #[test]
    fn colour_and_ice_are_filtered_in_their_respective_spaces() {
        assert!((linear(10) - 0.00303527).abs() < 1e-7);
        assert!((linear(11) - 0.00334654).abs() < 1e-7);
        let a = Albedo(Atlas {
            width: 4,
            levels: vec![
                vec![[128, 192, 0, 32]; 8].into(),
                vec![[255, 0, 128, 134]; 2].into(),
            ],
        });
        let sample = |span| {
            a.colour(Location {
                uv: Vec2::new(0.27, 0.31),
                span,
            })
        };
        let middle = sample(std::f32::consts::SQRT_2 / 4.);
        assert!((middle.w - 83. / 255.).abs() < 1e-6);
        assert!((middle.x - 0.5 * (1. + 0.2158605)).abs() < 1e-6);
        assert!(middle.distance(sample(0.).lerp(sample(1.), 0.5)) < 1e-6);
        assert!(sample(0.5 - 1e-6).distance(sample(0.5 + 1e-6)) < 1e-5);
    }

    #[test]
    fn longitudes_meet_at_the_same_polar_sample_even_when_y_rounds_to_one() {
        let mut map = vec![[0, 0]; 256 * 128];
        map[..128].fill([255, 0]);
        map[127 * 256..].fill([0, 255]);
        let coast = Coast(Atlas {
            width: 256,
            levels: vec![map.into()],
        });
        for i in 0..72 {
            let (z, x) = (TAU * i as f32 / 72.).sin_cos();
            let p = Vec3::new(x * 1e-6, 1., z * 1e-6);
            let loc = Location::at(p, 0.);
            assert!(loc.uv.y > 0.);
            assert!(coast.fractions(loc).distance(Vec2::new(0.5, 0.)) < 0.001);
            assert_eq!(coast.fractions(Location::at(-p, 0.)), Vec2::Y);
        }
    }

    #[test]
    fn orbital_mips_reduce_small_island_aliasing_without_moving_coasts() {
        let mut pixels = vec![0; 1024 * 512 * 4];
        for (i, texel) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let k = (i % 2) * 255;
            *texel = [k as u8, 255 - k as u8, 0, 0];
        }
        let image = Image::new(
            Extent3d {
                width: 1024,
                height: 512,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            pixels,
            TextureFormat::Rgba8Unorm,
            RenderAssetUsages::MAIN_WORLD,
        );
        let map = super::super::super::planets::mips(image, false, true);
        let coast = Coast::from_fields(&map).unwrap();
        assert_eq!(coast.0.levels.len(), 7);
        for k in [0., 1., 200., 201., 1022., 1023.] {
            let uv = Vec2::new((k + 0.5) / 1024., 0.32);
            let fine = coast.fractions(Location { uv, span: 0. });
            assert_eq!(fine.x, k % 2.);
            let far = coast.fractions(Location {
                uv,
                span: 1. / 360.,
            });
            assert!(far.distance(Vec2::splat(0.5)) < 0.005);
        }
        for n in [Vec3::Y, Vec3::NEG_Y, Vec3::NEG_X] {
            let p = coast.fractions(Location::at(n, 0.001));
            assert!(p.is_finite() && (p.x + p.y - 1.).abs() < 0.005);
        }
    }
}
