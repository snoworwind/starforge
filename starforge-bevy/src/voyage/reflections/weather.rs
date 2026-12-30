//! Earth fields used for environment light and the observation window.
//! Read existing texture mips on their asset workers. No extra decoding,
//! GPU readback, camera, or weather simulation on the render thread.
use super::*;

mod deck;
pub(super) use deck::{CloudGrid, Layer};
const SIDE: usize = 64;

#[derive(Clone, Default)]
pub(in crate::voyage) struct WeatherSource(Arc<OnceLock<Arc<Weather>>>);

impl WeatherSource {
    pub(in crate::voyage) fn publish(
        &self,
        banks: &Image,
        volume: Arc<OnceLock<Vec<u8>>>,
        cells: &[f32],
    ) {
        if cells.len() != SIDE.pow(3) || volume.get().is_none_or(|v| v.len() != SIDE.pow(3)) {
            return;
        }
        let Some(pixels) = mip(banks, SIDE, SIDE) else {
            return;
        };
        let map = pixels
            .iter()
            .map(|&[r, g, _, _]| (f32::from(r) + 0.052 * (f32::from(g) - 127.5)) / 255. - 0.48)
            .collect();
        // Local skies resolve the faster transported banks. Keep only
        // moisture and warp, never the packed blue/alpha channels.
        let Some(base) = mip(banks, 1024, 1024) else {
            return;
        };
        let map_detail = base.iter().map(|&[r, g, _, _]| [r, g]).collect();
        let _ = self.0.set(Arc::new(Weather {
            volume,
            map,
            map_detail,
            cells: cells.iter().map(|x| (255. * x).round() as u8).collect(),
        }));
    }

    pub(in crate::voyage) fn get(&self) -> Option<&Arc<Weather>> {
        self.0.get()
    }
}

pub(in crate::voyage) struct Weather {
    // The volume is initialized once by clouds::bank_map. No copy of its
    // 64³ samples is retained by the individual planetary probes.
    volume: Arc<OnceLock<Vec<u8>>>,
    map: Box<[f32]>,
    cells: Box<[u8]>,
    map_detail: Box<[[u8; 2]]>,
}

pub(super) fn mip(image: &Image, w: usize, h: usize) -> Option<&[[u8; 4]]> {
    let (mut width, mut height) = (image.width() as usize, image.height() as usize);
    if !width.is_power_of_two()
        || !height.is_power_of_two()
        || !matches!(
            image.texture_descriptor.format,
            TextureFormat::Rgba8Unorm | TextureFormat::Rgba8UnormSrgb
        )
    {
        return None;
    }
    let pixels = image.data.as_deref()?.as_chunks::<4>().0;
    let mut start = 0;
    for _ in 0..image.texture_descriptor.mip_level_count {
        let end = start + width * height;
        if width == w && height == h {
            return pixels.get(start..end);
        }
        if width < w || height < h {
            break;
        }
        start = end;
        width = (width / 2).max(1);
        height = (height / 2).max(1);
    }
    None
}

pub(super) fn phase(utc: f64) -> Vec3 {
    use crate::voyage::clouds::wind_phase;
    Vec3::new(
        wind_phase(utc, 57900),
        wind_phase(utc, 112000),
        wind_phase(utc, 420000),
    )
}

pub(super) fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

#[derive(Clone, Copy)]
struct Axis(usize, usize, f32);
impl Axis {
    fn new(uv: f32) -> Self {
        let x = uv * SIDE as f32 - 0.5;
        let i = x.floor();
        let first = (i as i32 as usize) & (SIDE - 1);
        Self(first, (first + 1) & (SIDE - 1), x - i)
    }
}

fn bilinear(x: Axis, y: Axis, read: impl Fn(usize) -> f32) -> f32 {
    let row = |j: usize| read(j * SIDE + x.0).lerp(read(j * SIDE + x.1), x.2);
    row(y.0).lerp(row(y.1), y.2)
}

impl Weather {
    fn noise(&self, p: Vec3) -> f32 {
        Self::volume_sample(self.volume.get().unwrap(), p)
    }
    fn volume_sample(data: &[u8], p: Vec3) -> f32 {
        let [x, y, z] = p.to_array().map(Axis::new);
        let slice = |k: usize| bilinear(x, y, |i| f32::from(data[k * SIDE * SIDE + i]));
        slice(z.0).lerp(slice(z.1), z.2) / 255. - 0.5
    }

    // Shared local and orbital footprint in the planetary frame. The
    // unscaled position also feeds the finer bank layer in low_clouds.
    fn projection(&self, n: Vec3, wind: Vec3) -> (Vec3, Vec3, f32) {
        let globe = n * (6371000. / 215000.);
        let drift = Vec3::new(wind.z, 0., -wind.z);
        let basin = self.noise(globe.zxy() / 24.6 + drift);
        // Mirror sky/fronts.wesl. The tangent basis is deliberately
        // unnormalised, so shear vanishes continuously at both poles.
        let east = Vec3::new(n.z, 0., -n.x);
        let north = Vec3::Y - n * n.y;
        let lat = (n.y + 0.12 * basin + 0.035 * n.x * n.z).abs();
        let tropical = 1. - smooth(0.03, 0.205, lat);
        let dry = 1. - smooth(0.015, 0.19, (lat - 0.43).abs());
        let storm = 1. - smooth(0.03, 0.27, (lat - 0.76).abs());
        let belts = Vec3::new(tropical, dry, storm);
        let shear = belts.dot(Vec3::new(-0.66, -0.525, 1.18));
        let wave = n + east * (0.235 * basin + 0.081 * shear);
        let field = wave * Vec3::new(0.79, 1.92, 0.79) + north * (0.245 * basin);
        let tilt = Mat3::from_cols(
            Vec3::new(2., 1., -2.),
            Vec3::new(-2., 2., -1.),
            Vec3::new(1., 2., 2.),
        );
        let front = self.noise(tilt * field / 3. + drift);
        let crest = front - 0.055 - 0.12 * basin;
        let ridge = 1. - smooth(0.012, 0.19 - 0.067 * storm, crest.abs());
        let bias = 0.297 * basin + 0.30 * front + (0.138 + 0.083 * storm) * ridge - 0.0605
            + belts.dot(Vec3::new(0.049, -0.052, 0.022));
        let q = globe
            + east * (1.51 * basin + 0.64 * front + 0.44 * shear)
            + north * (0.53 * front - 0.65 * basin);
        let axis = n.abs();
        let weight = Vec3::from_array(axis.to_array().map(|v| smooth(0.21, 0.92, v)));
        (q, weight / weight.element_sum().max(0.001), bias)
    }

    // Synoptic component of earth_moisture in globe.wesl. Reflection
    // texels do not resolve the small cumulus field. Mip 4 integrates
    // that field over the footprint instead of sampling individual puffs.
    fn moisture(&self, n: Vec3, wind: Vec3) -> f32 {
        let (position, weight, bias) = self.projection(n, wind);
        let q = position * 0.193;
        let sample = |uv: Vec2| {
            let [x, y] = (uv + wind.xy() + Vec2::splat(0.52))
                .to_array()
                .map(Axis::new);
            bilinear(x, y, |i| self.map[i])
        };
        let syn = weight.dot(Vec3::new(sample(q.zy()), sample(q.xz()), sample(q.xy())));
        // The shader offsets the moisture LOD by -2.37 before sampling
        // the bank map. We read mip 4, corresponding to a 6.37 footprint.
        let high = 1. - 0.63 * smooth(2.8, 7.8, 6.37);
        -0.065 + high * syn + bias
    }

    fn deck_cover(&self, n: Vec3, wind: Vec3, blur: f32) -> f32 {
        if blur >= 1. {
            return 0.344;
        }
        smooth(-0.115, 0.179, self.moisture(n, wind)).lerp(0.344, blur)
    }

    // Keep cloud parallax and shadow displacement independent. In
    // particular a thin bank can be illuminated above the terminator
    // while its projection on the ground is already in the dark.
    pub(super) fn orbital(
        &self,
        point: Vec3,
        view: Vec3,
        sun: Vec3,
        wind: Vec3,
        footprint: f32,
    ) -> Veil {
        let observer = distance(point.dot(view), 7227.);
        let n = (point + view * observer).normalize();
        let blur = smooth(0.007, 0.126, footprint);
        let cover = self.deck_cover(n, wind, blur);
        let opacity = cover * (1. - (-2.921 / n.dot(view).max(0.236)).exp());
        let mu = point.dot(sun).clamp(0., 1.);
        let shadow = if mu <= 0.01 {
            0.
        } else {
            // Same two altitudes, finite Sun and projected overlap as
            // solar_footprint in sky/fronts.wesl. A subpixel pair uses
            // the common centre of mass, not two correlated samples.
            let lo = distance(mu, 3553.);
            let hi = distance(mu, 6308.5);
            let centre = lo.lerp(hi, 0.30);
            let size = footprint.hypot(0.00805 * centre);
            let split = 0.3
                * smooth(
                    0.24,
                    1.25,
                    (hi - lo) * (1. - mu * mu).sqrt() / size.max(1e-8),
                );
            let apart = (sun * centre - view * observer).length();
            let blur = smooth(0.007, 0.126, size);
            let overlap = 1. - 0.5 * blur * (-13.5 * apart).exp();
            let beam = 1. - (-2.921 / mu.max(0.236)).exp();
            let weight = 0.48 * beam * overlap * smooth(0.01, 0.225, mu);
            let sample = |t: f32| self.deck_cover((point + sun * t).normalize(), wind, blur);
            let low = sample((centre - split * hi) / (1. - split));
            weight
                * if split > 0. {
                    low.lerp(sample(hi), split)
                } else {
                    low
                }
        };
        Veil {
            normal: n,
            opacity,
            shadow,
            lit: cover.lerp(0.672, blur),
        }
    }
}

// Stable outward intersection in units of Earth's radius.
fn distance(cosine: f32, metres: f32) -> f32 {
    let h = metres / 6371000.;
    let gap = h * (2. + h);
    let mu = cosine.max(0.);
    gap / (mu + (mu * mu + gap).sqrt())
}

pub(super) struct Veil {
    pub normal: Vec3,
    pub opacity: f32,
    pub shadow: f32,
    pub lit: f32,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voyage::nav;

    fn mock() -> Weather {
        let volume = Arc::new(OnceLock::new());
        volume
            .set(
                (0..SIDE.pow(3))
                    .map(|i| (i ^ (i >> 6) ^ (i >> 12)) as u8)
                    .collect(),
            )
            .unwrap();
        Weather {
            volume,
            map: vec![0.; SIDE * SIDE].into(),
            cells: vec![128; SIDE.pow(3)].into(),
            map_detail: vec![[128, 128]; 1024 * 1024].into(),
        }
    }

    #[test]
    fn trilinear_front_sampling_wraps_negative_coordinates_and_all_seams() {
        let w = mock();
        for k in 0..SIDE {
            let p = Vec3::new(k as f32 + 0.5, 0.5, 0.5) / 64.;
            let expected = k as f32 / 255. - 0.5;
            assert_eq!(w.noise(p), expected);
            assert_eq!(w.noise(p - Vec3::ONE), expected);
        }
        let a = w.noise(Vec3::new(0., 0.5, 0.5) / 64.);
        assert!((a - (31.5 / 255. - 0.5)).abs() < 1e-6);
        for n in [
            Vec3::X,
            Vec3::NEG_Y,
            Vec3::NEG_Z,
            Vec3::new(-0.7, 0.4, 0.19).normalize(),
        ] {
            let p = n * 1.6;
            assert!((w.noise(p) - w.noise(p + Vec3::new(-1., -2., 1.))).abs() < 1e-5);
            assert!((w.moisture(n, phase(-0.001)) - w.moisture(n, phase(0.001))).abs() < 0.0005);
            for radius in [0.01, 0.2, 0.6, 0.98] {
                let footprint = (2. / SIZE as f32) * (1. - radius) / radius;
                let veil = w.orbital(n, n, n, phase(1_793_284_637.), footprint);
                assert!((0.0..=0.48).contains(&veil.shadow));
                let x = veil.opacity;
                assert!((0.0..=1.).contains(&x));
            }
        }
    }

    #[test]
    fn the_advected_bank_map_keeps_its_orientation_and_polar_limit() {
        let mut weather = mock();
        weather.volume = Arc::new(OnceLock::from(crate::voyage::clouds::billows()));
        const RADIUS: f32 = 6_371_000. / 215_000.;
        for t in [-0.01, 76_512., 209_300., 1_562_700_000.] {
            let wind = phase(t);
            for pole in [Vec3::Y, Vec3::NEG_Y] {
                let (q, weight, _) = weather.projection(pole, wind);
                assert_eq!(q, pole * RADIUS);
                assert_eq!(weight, Vec3::Y);
            }
            // Sight lines uniformly spaced in sin(latitude). Differentiate
            // the wet column on a 1.27 km baseline at each location.
            for i in 0..1024 {
                let y = (i as f32 + 0.5) / 512. - 1.;
                let (s, c) = (i as f32 * 2.3999631).sin_cos();
                let r = (1. - y * y).sqrt();
                let n = Vec3::new(r * c, y, -r * s);
                let east = Vec3::Y.cross(n).normalize();
                let north = n.cross(east);
                let (q, weight, bias) = weather.projection(n, wind);
                assert!((weight.element_sum() - 1.).abs() < 1e-5 && bias.is_finite());
                assert!((n.dot(q) - RADIUS).abs() < 1e-4);
                let gradient = |tangent: Vec3| {
                    let sample = |h: f32| weather.projection((n + tangent * h).normalize(), wind).0;
                    (sample(1e-4) - sample(-1e-4)) / (RADIUS * 2e-4)
                };
                let area = n.dot(gradient(east).cross(gradient(north)));
                assert!((0.08..2.6).contains(&area), "{n:?} at {t}: {area}");
            }
        }
    }

    #[test]
    fn projection_reaches_the_correct_altitude_at_the_horizon_and_overhead() {
        for h in [3553., 6308.5, 7227.] {
            for k in 0..=2048 {
                let mu = k as f32 / 2048.;
                let t = distance(mu, h) as f64;
                let z = 6371000. * ((1. + t * (t + 2. * mu as f64)).sqrt() - 1.);
                assert!((z - h as f64).abs() < 0.005, "{mu} {z}");
            }
        }
    }

    #[test]
    fn shadows_require_sunlight_and_keep_their_own_direction() {
        let mut weather = mock();
        weather.map.fill(1.);
        let n = Vec3::Y;
        let view = Vec3::new(0.6, 0.8, 0.);
        let beam = |sun| weather.orbital(n, view, sun, Vec3::ZERO, 0.00001);
        let night = beam(-n);
        let daylight = beam(n);
        assert_eq!(night.shadow, 0.);
        assert_eq!(night.normal, daylight.normal);
        assert_eq!(night.opacity, daylight.opacity);
        assert!(daylight.normal.x > 0.);
        assert!(daylight.shadow > 0.3 && daylight.shadow < 0.48);
        assert_eq!(beam(Vec3::X).shadow, 0.);
        for h in [0.001, 0.01, 0.03, 0.1, 1.] {
            let v = weather.orbital(n, view, n, Vec3::ZERO, h);
            assert!((0.0..=0.48).contains(&v.shadow));
            assert!(v.opacity > 0. && v.opacity <= 1.);
        }
    }

    #[test]
    fn longitude_and_poles_use_the_real_earth_mask_in_linear_space() {
        let bytes = include_bytes!("../../../assets/voyage/planets/earth_fields.png");
        let mut image = crate::voyage::planets::decode(bytes, "png", false, true).unwrap();
        let coast = Coast::from_fields(&image).unwrap();
        for (lat, lon) in [(28.02, 86.93), (-25., 134.), (-86., 0.)] {
            assert!(coast.land(nav::normal(lat, lon).as_vec3()) > 0.95);
        }
        for (lat, lon) in [(28.02, -160.), (-25., -134.), (86., 0.)] {
            assert!(coast.land(nav::normal(lat, lon).as_vec3()) < 0.05);
        }
        for lat in -89..90 {
            let at = |lon| coast.land(nav::normal(f64::from(lat), lon).as_vec3());
            assert!((at(-180.) - at(180.)).abs() < 1e-4);
        }
        image.data.as_mut().unwrap().truncate(42);
        assert!(Coast::from_fields(&image).is_none());
    }

    #[test]
    fn handover_composites_each_cloud_once_and_keeps_grazing_banks() {
        let mut p = Probe::new(Position::anchor(2), 0.);
        let weather = Arc::new(mock());
        p.weather = Some(weather.clone());
        p.weather_opacity = 1.;
        p.radius = 0.992;
        p.altitude = 6371000. * (1. / p.radius - 1.);
        p.layer = Layer::new(p.altitude, 0.);
        p.air = 0.;
        let ray = Vec3::NEG_Y;
        let hit = p.trace(ray).surface.unwrap();
        let w = p.bank_weight(hit.distance);
        assert!((w - 0.5).abs() < 0.001);
        assert_eq!(p.bank_weight(150000. / (6371000. + p.altitude)), 1.);
        let (base, far) = p.earth_surface(
            ray,
            p.frame * hit.globe,
            hit.normal,
            (2. / SIZE as f32) * hit.distance / p.radius,
            w,
        );
        let near = weather.reflected(&p, ray, hit.distance, base);
        assert!(p.radiance(ray).distance(near.lerp(far, w)) < 1e-5);
    }

    #[test]
    fn orbital_fade_invalidates_stale_earth_light_within_one_angular_step() {
        let mut a = Probe::new(Position::anchor(2), 0.);
        a.weather = Some(Arc::new(mock()));
        a.radius = 0.992;
        let mut b = a.clone();
        b.radius = 0.9904;
        assert!((a.radius.asin() - b.radius.asin()).abs() < 1.75 / SIZE as f32);
        assert!(!a.matches(&b));
        b.radius = 0.99199;
        assert!(a.matches(&b));
        let mut baked = a.clone();
        for step in 1..=120 {
            b.radius = a.radius - step as f32 * 0.00005;
            if !baked.matches(&b) {
                baked = b.clone();
            }
            assert!((baked.orbital_weight() - b.orbital_weight()).abs() < 0.035);
        }
    }

    #[test]
    fn weather_cache_refreshes_on_asset_publish_and_wraps_the_utc_cycle() {
        let mut a = Probe::new(Position::anchor(2), 0.);
        let initial = a.clone();
        a.weather = Some(Arc::new(mock()));
        assert!(!a.matches(&initial));
        let mut b = a.clone();
        b.wind = phase(-0.1);
        assert!(a.matches(&b));
        b.wind = phase(1200.);
        assert!(!a.matches(&b));
        b.radius = 1.;
        a.radius = 1.;
        assert!(a.matches(&b));
    }
}
