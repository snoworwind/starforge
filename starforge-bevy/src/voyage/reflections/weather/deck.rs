//! Low-altitude reflection of Earth's weather. The cube is already
//! convolved over a finite solid angle. Integrate the main cloud mass,
//! omitting the visible shader's subpixel erosion and multiple scattering.
use super::*;
use crate::voyage::clouds::wind_phase;

const RADIUS: f32 = 6_371_000.;
const BASE: f32 = 2050.;
const TOP: f32 = 10400.;

#[derive(Clone, Copy)]
pub(in crate::voyage::reflections) struct Layer {
    height: f32,
    flow: Vec4,
    drift: Vec3,
}

#[derive(Clone, Copy)]
struct Chord {
    first: Vec2,
    second: Option<Vec2>,
}

impl Layer {
    pub(in crate::voyage::reflections) fn new(height: f32, utc: f64) -> Self {
        let t = |period| wind_phase(utc, period);
        Self {
            height,
            flow: Vec4::new(t(9230), t(25390), t(1650), t(3270)),
            drift: phase(utc),
        }
    }

    pub(in crate::voyage::reflections) fn matches(self, other: Self, axis2: f32) -> bool {
        let delta = self.flow - other.flow;
        let advected = (delta - delta.round()) * Vec4::new(215000., 215000., 14300., 14300.);
        // Refresh before fast advection moves through a large fraction
        // of a 210 m texel. Longer paths resolve less of that motion.
        let clearance = (self.height.min(other.height) - TOP).clamp(0., 50000.);
        let length = 94. + 0.016 * clearance;
        axis2 * RADIUS * RADIUS < length * length
            && (self.height - other.height).abs() < 0.64 * length
            // Cloud edges still change quickly from above. Increase
            // the time tolerance more slowly than the spatial one.
            && advected.abs().max_element() < 61.1 + 0.002 * clearance
    }

    // Intersect both visible segments without subtracting two radii
    // in single precision. Clip to the actual terrain horizon to avoid
    // projecting a far bank through solid ground.
    fn segment(self, mu: f32, limit: f32) -> Option<Chord> {
        let b = (RADIUS + self.height) * mu;
        let shell = |level: f32| {
            let h = (level - self.height) * (2. * RADIUS + level + self.height);
            let d = b * b + h;
            if d < 0. {
                return None;
            }
            let far = -b - b.signum() * d.sqrt();
            // Exactly horizontal on a shell gives a repeated zero root.
            let near = if far == 0. { 0. } else { -h / far };
            Some(Vec2::new(far.min(near), far.max(near)))
        };
        let top = shell(TOP)?;
        let mut enter = top.x.max(0.);
        let mut exit = top.y.min(limit).min(150000.);
        if exit <= enter {
            return None;
        }
        // Just below the tangent the ray can re-enter the cloud deck
        // before hitting the visibility limit. Keep the clear gap out
        // of the optical path, even when it is narrower than one step.
        let mut second = None;
        if let Some(base) = shell(BASE) {
            if base.x > enter {
                if base.y < exit {
                    second = Some(Vec2::new(base.y, exit));
                }
                exit = exit.min(base.x);
            } else if base.y > enter {
                enter = base.y;
            }
        } else if enter < -b && -b < exit {
            // Split at closest approach even when the ray just clears
            // the base. Both paths then keep the same sampling pattern
            // all the way through tangency, without reversing mid-step.
            second = Some(Vec2::new(-b, exit));
            exit = -b;
        }
        (exit > enter).then(|| Chord {
            first: Vec2::new(enter, exit),
            second,
        })
    }
}

impl Weather {
    fn field(&self, uv: Vec2) -> Vec2 {
        let pos = uv * 1024. - 0.5;
        let ij = pos.floor();
        let f = pos - ij;
        let xi = ij.x as i32 as usize & 1023;
        let yi = ij.y as i32 as usize & 1023;
        let row = |y: usize| {
            let texel = |x| {
                let [r, g] = self.map_detail[y * 1024 + x];
                Vec2::new(r as f32, g as f32)
            };
            texel(xi).lerp(texel((xi + 1) & 1023), f.x)
        };
        row(yi).lerp(row((yi + 1) & 1023), f.y) * (1. / 255.)
    }

    fn local_moisture(&self, n: Vec3, layer: Layer) -> f32 {
        let (q, weight, bias) = self.projection(n, layer.drift);
        let sample = |uv: Vec2| {
            let syn = self.field(uv * 0.193 + layer.drift.xy() + 0.52);
            let fine = self.field(uv + 0.061 * (syn.yx() - 0.5) + layer.flow.xy());
            let field = fine.lerp(syn, 0.36);
            field.x - 0.48 + 0.052 * (field.y - 0.5)
        };
        let mut wet = -0.065 + bias;
        if weight.x > 0. {
            wet += weight.x * sample(q.zy());
        }
        if weight.y > 0. {
            wet += weight.y * sample(q.xz());
        }
        if weight.z > 0. {
            wet += weight.z * sample(q.xy());
        }
        wet
    }

    fn density(&self, point: Vec3, layer: Layer) -> f32 {
        let radius = point.length();
        let level = (radius - (RADIUS + BASE)) / (TOP - BASE);
        if !(0.0..1.0).contains(&level) {
            return 0.;
        }
        let wet = self.local_moisture(point / radius, layer);
        let potential = wet - 0.31 * level * level + 0.009;
        let head = smooth(0.09, 0.43, level);
        if potential < -0.54001 - 0.048 * head {
            return 0.;
        }
        // Match swells() in low_clouds.wesl, before applying periodic drift.
        let q = point.zxy() / (14300. * 7.3);
        let uv =
            q + 0.22 * (2.19 * q.yzx() + 1.4 * q.zxy()).map(f32::sin) + layer.flow.xy().extend(0.);
        let swell = self.noise(uv);
        let convection = smooth(-0.075, 0.205, wet + 0.28 * swell);
        let cell = Self::volume_sample(&self.cells, uv);
        let lift = 0.32 * cell + 0.19 * smooth(0.015, 0.19, wet);
        let build = wet - (0.66 - lift) * level * level + 0.009;
        let column = build + 0.30 * swell + (-0.081 + 0.129 * convection) * head;
        if column < -0.41001 {
            return 0.;
        }
        let base = 0.095 - 0.092 * convection - 0.045 * cell;
        let floor = smooth(base.max(0.), base + 0.085, level);
        if floor <= 0. {
            return 0.;
        }
        let jet = Vec3::new(point.z, 0., -point.x) / RADIUS;
        let mass = point / 14300.
            + layer.flow.zw().extend(0.)
            + Vec3::new(0.16, -0.11, 0.13) * swell
            + Vec3::new(0.075, 0., -0.043) * level
            + jet * (0.15 * head * level)
            + Vec3::new(-0.59, 0.53, 0.47) * cell;
        // Mirror the large convective cells of low_clouds.wesl. The
        // small erosion octave is below a probe texel and stays filtered.
        let red = self.noise(mass);
        let green = Self::volume_sample(&self.cells, mass);
        let core =
            mass.zxy() * 0.47 + Vec3::new(red, green, green) * 0.16 + Vec3::Z * (0.21 * level);
        let wall = 0.64 * self.noise(core) + 0.36 * Self::volume_sample(&self.cells, core);
        let shape = column + 0.30 * red + 0.20 * green + 0.28 * wall - 0.045 * (1. - convection);
        smooth(-0.02, 0.22, shape) * floor * (1. - smooth(0.74, 1., level))
    }

    // Return premultiplied distance and elevation of the first
    // scattering events along each ray. Denser samples near the base
    // catch the shallow banks that a uniform three-point rule misses.
    fn moments(&self, layer: Layer, up: Vec3, dir: Vec3, chord: Chord) -> Vec3 {
        let near = self.integrate(layer, up, dir, chord.first);
        if let Some(far) = chord.second
            && near.x < 0.998
        {
            near + (1. - near.x) * self.integrate(layer, up, dir, far)
        } else {
            near
        }
    }

    fn integrate(&self, layer: Layer, up: Vec3, dir: Vec3, segment: Vec2) -> Vec3 {
        let origin = up * (RADIUS + layer.height);
        // At the base tangent a centimetre of vertical motion can
        // move the intersection by hundreds of metres. Keep the sampling
        // lattice anchored near closest approach and clip only the end
        // cells against the actual chord, never integrating the gap.
        let tangent = -origin.dot(dir);
        let descending = tangent > 0.5 * (segment.x + segment.y);
        let edge = if descending { segment.y } else { segment.x };
        let gap = tangent - edge;
        let extension = gap * (1. - smooth(0., 8500., gap.abs()));
        let anchor = segment.x + extension.min(0.);
        let span = segment.y + extension.max(0.) - anchor;
        let mut moments = Vec3::ZERO;
        let mut start = segment.x;
        for i in 1..=9 {
            let t = i as f32 / 9.;
            let end = if descending {
                t * (1.64 - 0.64 * t)
            } else {
                t * (0.36 + 0.64 * t)
            };
            let end = (anchor + span * end).clamp(segment.x, segment.y);
            if end <= start {
                continue;
            }
            let distance = (start + end) * 0.5;
            let p = origin + dir * distance;
            let amount = self.density(p, layer);
            if amount > 0. {
                let alpha = 1. - (-0.00106 * 1.38 * amount * (end - start)).exp();
                let level = ((p.length() - (RADIUS + BASE)) / (TOP - BASE)).clamp(0., 1.);
                moments += Vec3::new(1., distance, level) * ((1. - moments.x) * alpha);
                if moments.x > 0.998 {
                    break;
                }
            }
            start = end;
        }
        moments
    }

    fn opacity(&self, layer: Layer, up: Vec3, dir: Vec3, segment: Chord) -> f32 {
        self.moments(layer, up, dir, segment).x
    }
}

impl Weather {
    pub(in crate::voyage::reflections) fn reflected(
        &self,
        probe: &Probe,
        ray: Vec3,
        distance: f32,
        background: Vec3,
    ) -> Vec3 {
        let layer = probe.layer;
        let limit = distance * (RADIUS + layer.height);
        let Some(span) = layer.segment(ray.y, limit) else {
            return background;
        };
        let sample = if let Some(grid) = probe.cloud_grid.as_ref() {
            grid.sample(ray)
        } else {
            self.moments(layer, probe.frame.y_axis, probe.frame * ray, span)
        };
        let opacity = sample.x;
        if opacity < 0.0001 {
            return background;
        }
        let depth = (sample.y / opacity).clamp(span.first.x, span.second.unwrap_or(span.first).y);
        let level = sample.z / opacity;
        let cosine = ray.dot(probe.sun);
        let phase = 0.55 + 0.27 * cosine * cosine + 1.75 * cosine.max(0.).powi(14);
        // A bright sunward rim, cooler undersides. Air between the eye
        // and the bank masks distant low-angle detail.
        let lit = 0.32 + 0.43 * smooth(BASE, TOP, layer.height) + 0.25 * level;
        let point = probe.frame * (Vec3::Y * (1. + layer.height / RADIUS) + ray * (depth / RADIUS));
        let eclipse = probe.shadow.light(point);
        // A bank can remain sunlit after sunset at the observer.
        // Evaluate the tangent horizon at its scattering height.
        let z = BASE + level * (TOP - BASE);
        let dip = (z * (2. * RADIUS + z)).sqrt() / (RADIUS + z);
        let mu = (probe.sun.y * (RADIUS + layer.height) + depth * cosine) / (RADIUS + z);
        let daylight = smooth(-0.049, 0.063, mu + 0.76 * dip) * eclipse;
        let solar = smooth(-0.008, 0.047, mu + dip) * eclipse;
        let direct =
            Vec3::new(1.3, 0.49, 0.185).lerp(Vec3::new(1.15, 1.09, 0.99), smooth(-0.013, 0.29, mu));
        let beam = direct * (0.34 + 0.66 * smooth(-0.02, 0.27, mu));
        let diffuse = Vec3::new(0.215, 0.295, 0.425) * (0.013 + 0.987 * daylight);
        let cloud = diffuse * (0.26 + 0.61 * lit) + beam * (solar * phase * lit);
        let air = (-0.000014 * depth * probe.air).exp();
        background.lerp(cloud, opacity * air)
    }
}

impl WeatherSource {
    // Distant receivers already get screen-space shadows from the low
    // cloud pass. Share a weaker, slowly varying near-field illumination
    // with that pass so it can account for the reduction already applied.
    pub(in crate::voyage) fn shade(&self, p: Position, utc: f64, sun: Vec3) -> f32 {
        if p.body != 2 || p.altitude >= TOP as f64 || sun.y <= 0.02 {
            return 0.;
        }
        let Some(weather) = self.get() else {
            return 0.;
        };
        let layer = Layer::new(p.altitude as f32, utc);
        let Some(span) = layer.segment(sun.y, 150000.) else {
            return 0.;
        };
        let up = p.up.as_vec3();
        let dir = p.frame().as_mat3() * sun;
        let tau = weather.opacity(layer, up, dir, span);
        0.30 * smooth(0.02, 0.31, sun.y) * tau
    }
}

// Cloud radiance is smooth at the angular scale of the prefiltered
// reflection. Trace small cube faces once on the bake worker, retaining
// full resolution for the limb, solar aureole and planetary texture.
pub(in crate::voyage::reflections) struct CloudGrid(Vec<Vec3>);
impl CloudGrid {
    const N: usize = 40;
    pub(in crate::voyage::reflections) fn new(probe: &Probe, weather: &Weather) -> Self {
        let layer = probe.layer;
        let mut data = Vec::with_capacity(6 * Self::N * Self::N);
        for face in 0..6 {
            for ray in directions(Self::N, face) {
                let limit = probe
                    .trace(ray)
                    .surface
                    .map_or(f32::INFINITY, |hit| hit.distance * (RADIUS + layer.height));
                let sample = layer.segment(ray.y, limit).map_or(Vec3::ZERO, |span| {
                    weather.moments(layer, probe.frame.y_axis, probe.frame * ray, span)
                });
                data.push(sample);
            }
        }
        // A direction at the horizon may cover several kilometres of
        // the deck. Filter first-scatter moments, *not* distance alone,
        // so a neighbouring clear ray cannot pull a bank toward the eye.
        let edge = filter::bordered(&data, Self::N);
        let pitch = Self::N + 2;
        for (i, t) in data.iter_mut().enumerate() {
            let start =
                (i / (Self::N * Self::N) * pitch + i / Self::N % Self::N) * pitch + i % Self::N;
            let row = |j: usize| edge[j] + edge[j + 1] * 2. + edge[j + 2];
            let avg = (row(start) + 2. * row(start + pitch) + row(start + 2 * pitch)) * (1. / 16.);
            let width = avg.y / avg.x.max(0.01);
            *t = t.lerp(avg, 0.18 + 0.30 * smooth(6700., 38000., width));
        }
        Self(filter::bordered(&data, Self::N))
    }
    fn sample(&self, ray: Vec3) -> Vec3 {
        filter::sample(&self.0, ray, Self::N)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(value: u8) -> Weather {
        let volume = Arc::new(OnceLock::new());
        volume.set(vec![128; 64 * 64 * 64]).unwrap();
        Weather {
            volume,
            map: vec![0.; 4096].into(),
            cells: vec![128; SIDE.pow(3)].into(),
            map_detail: vec![[value, 128]; 1024 * 1024].into(),
        }
    }

    #[test]
    fn rays_stop_at_the_near_side_of_the_lower_cloud_surface() {
        for (height, y, a, b) in [
            (0., 1., BASE, TOP),
            (BASE, 1., 0., TOP - BASE),
            (TOP, -1., 0., TOP - BASE),
            (5000., -1., 0., 5000. - BASE),
            (5000., 1., 0., TOP - 5000.),
            (18000., -1., 18000. - TOP, 18000. - BASE),
        ] {
            let layer = Layer::new(height, 0.);
            let interval = layer.segment(y, f32::INFINITY).unwrap().first;
            assert!(
                interval.distance(Vec2::new(a, b)) < 0.01,
                "{height} {interval:?}"
            );
        }
        assert!(Layer::new(0., 0.).segment(1., 1000.).is_none());
        assert!(Layer::new(TOP, 0.).segment(0., 150000.).is_none());
        assert!(Layer::new(BASE, 0.).segment(-1., BASE).is_none());
        let clipped = Layer::new(0., 0.).segment(1., 3400.).unwrap().first;
        assert!((clipped.y - 3400.).abs() < 0.001);
    }

    #[test]
    fn all_near_horizon_chords_intersect_the_layer_before_the_ground() {
        for h in [
            0.,
            BASE - 0.5,
            BASE,
            BASE + 1.,
            5000.,
            TOP - 1.,
            TOP,
            TOP + 1.,
            42000.,
        ] {
            for k in -1024..=1024 {
                let y = k as f32 / 1024.;
                let radius = RADIUS as f64 + h as f64;
                let b = radius * y as f64;
                let delta = h as f64 * (radius + RADIUS as f64);
                let limit = if b < 0. && b * b > delta {
                    (-b - (b * b - delta).sqrt()) as f32
                } else {
                    150000.
                };
                let Some(chord) = Layer::new(h, 0.).segment(y, limit) else {
                    continue;
                };
                for span in [Some(chord.first), chord.second].into_iter().flatten() {
                    assert!(span.is_finite() && span.x >= 0. && span.y <= limit && span.y > span.x);
                    for t in [span.x, (span.x + span.y) * 0.5, span.y] {
                        let d = t as f64;
                        let alt = (radius * radius + d * (d + 2. * b)).sqrt() - RADIUS as f64;
                        assert!(
                            (BASE as f64 - 0.16..=TOP as f64 + 0.16).contains(&alt),
                            "{h} {y} {d} {alt}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn grazing_ray_reenters_the_cloud_base_and_accumulates_far_scatter() {
        let layer = Layer::new(BASE + 1., 0.);
        let mu = -0.003_f32;
        let dir = Vec3::new((1. - mu * mu).sqrt(), mu, 0.);
        let chord = layer.segment(mu, 150000.).unwrap();
        let far = chord.second.unwrap();
        assert!(chord.first.y < 350. && far.x > 37000. && far.y == 150000.);
        let clipped = layer.segment(mu, 36000.).unwrap();
        assert!(clipped.second.is_none());
        let weather = flat(255);
        let near = weather.moments(layer, Vec3::Y, dir, clipped);
        let both = weather.moments(layer, Vec3::Y, dir, chord);
        assert!(near.x < 0.01 && both.x > 0.97 && both.x <= 1.);
        assert!(both.y / both.x > far.x);
    }

    #[test]
    fn rays_share_the_closest_approach_on_both_sides_of_tangency() {
        for h in [2080., 2300., 2800., 3400., 7600.] {
            let layer = Layer::new(h, 0.);
            let r = RADIUS + h;
            let slope = -((h - BASE) * (r + RADIUS + BASE)).sqrt() / r;
            for mu in [
                slope - 1e-7,
                slope + 1e-7,
                -75000. / r - 1e-7,
                -75000. / r + 1e-7,
            ] {
                let closest = -mu * r;
                if closest > 140000. {
                    continue;
                }
                let chord = layer.segment(mu, 150000.).unwrap();
                if let Some(second) = chord.second {
                    assert!(chord.first.y <= closest + 0.02 && second.x >= closest - 0.02);
                    assert!(second.x >= chord.first.y);
                } else {
                    assert!(chord.first.y <= closest + 0.02);
                }
            }
        }
    }

    #[test]
    fn bank_coordinates_interpolate_both_channels_at_the_dateline() {
        let mut w = flat(0);
        w.map_detail[1023] = [100, 120];
        w.map_detail[0] = [200, 80];
        let expected = Vec2::new(150., 100.) / 255.;
        for x in [-1., 0., 1.] {
            for y in [-1., 0., 1.] {
                assert!(w.field(Vec2::new(x, y + 0.5 / 1024.)).distance(expected) < 1e-6);
            }
        }
    }

    #[test]
    fn near_weather_invalidates_only_for_resolvable_advection_or_motion() {
        let layer = Layer::new(42., 0.);
        assert!(layer.matches(Layer::new(45., -0.5), 0.));
        assert!(layer.matches(Layer::new(50., 1.), (32. / RADIUS).powi(2)));
        assert!(layer.matches(Layer::new(42., 2.), 0.));
        assert!(!layer.matches(Layer::new(42., 3.), 0.));
        assert!(!layer.matches(Layer::new(42., 12.), 0.));
        assert!(!layer.matches(Layer::new(200., 0.), 0.));
        assert!(!layer.matches(layer, (240. / RADIUS).powi(2)));
        let upper = Layer::new(40000., 0.);
        assert!(upper.matches(Layer::new(40000., 4.), 0.));
        assert!(!upper.matches(Layer::new(40000., 8.), 0.));
    }

    #[test]
    fn baking_respects_sky_changes_while_tracking_a_moving_observer() {
        let mut p = Position::anchor(2);
        p.altitude = 30.;
        let probe = Probe::new(p, 0.);
        let source = WeatherSource::default();
        source.0.set(Arc::new(flat(255))).ok().unwrap();
        let mut enabled = probe.clone();
        enabled.apply_weather(true, &source, 0.);
        assert!(!probe.same_sky(&enabled));
        assert!(!enabled.matches(&probe));
        let mut b = enabled.clone();
        b.layer = Layer::new(33., 1.);
        assert!(enabled.same_sky(&b) && enabled.matches(&b));
        b.layer = Layer::new(33., 3.);
        assert!(enabled.same_sky(&b) && !enabled.matches(&b));
        b.layer = enabled.layer;
        b.shade = 0.08;
        assert!(!enabled.matches(&b));
        b.body = 3;
        assert!(!enabled.same_sky(&b));
    }

    #[test]
    fn orbital_reflection_follows_local_quality_and_interplanetary_fade() {
        let source = WeatherSource::default();
        source.0.set(Arc::new(flat(255))).ok().unwrap();
        let at = |altitude, enabled| {
            let mut p = Position::anchor(2);
            p.altitude = altitude;
            let mut probe = Probe::new(p, 0.);
            probe.apply_weather(enabled, &source, 0.);
            probe
        };
        let enabled = at(100000., true);
        let clear = at(100000., false);
        assert_eq!(enabled.orbital_weight(), 1.);
        assert_eq!(enabled.weather_opacity, 1.);
        assert!(clear.weather.is_none() && !enabled.same_sky(&clear));
        let mut later = clear.clone();
        later.wind += Vec3::splat(0.25);
        assert!(clear.matches(&later));
        assert!((0.1..0.9).contains(&at(100000000., true).weather_opacity));
        assert!(at(132000000., true).weather.is_none());
    }

    #[test]
    fn opaque_deck_has_no_light_leak_at_reflection_cube_edges() {
        let weather = flat(255);
        let mut p = Position::anchor(2);
        p.altitude = 50.;
        let probe = Probe::new(p, 0.);
        let grid = CloudGrid::new(&probe, &weather);
        for x in [-1., 1.] {
            for z in [-1., 1.] {
                let mut edge = Vec3::ZERO;
                for delta in [-0.0001, 0., 0.0001] {
                    let dir = Vec3::new(x, 1. + delta, z).normalize();
                    let sample = grid.sample(dir);
                    assert!(sample.is_finite() && sample.x > 0.97 && sample.x <= 1.);
                    assert!(sample.y > 3000. && sample.y < 16000.);
                    if edge != Vec3::ZERO {
                        assert!((sample.y - edge.y).abs() < 5.);
                    }
                    edge = sample;
                }
            }
        }
        assert_eq!(grid.sample(Vec3::NEG_Y), Vec3::ZERO);
    }

    #[test]
    fn cloud_filter_cannot_shade_night_other_planets_or_above_the_deck() {
        let source = WeatherSource::default();
        let mut p = Position::anchor(2);
        p.altitude = 0.;
        assert_eq!(source.shade(p, 0., Vec3::Y), 0.);
        source.0.set(Arc::new(flat(255))).ok().unwrap();
        for y in [-1., 0., 0.02] {
            assert_eq!(
                source.shade(p, 0., Vec3::new(0., y, (1. - y * y).sqrt())),
                0.
            );
        }
        let shade = source.shade(p, 0., Vec3::Y);
        assert!(shade > 0.25 && shade <= 0.30);
        p.altitude = TOP as f64;
        assert_eq!(source.shade(p, 0., Vec3::Y), 0.);
        p.altitude = 0.;
        p.body = 4;
        assert_eq!(source.shade(p, 0., Vec3::Y), 0.);
    }

    #[test]
    fn first_scattering_distance_and_light_are_bounded_from_both_sides() {
        let full = flat(255);
        let clear = flat(0);
        for (height, y) in [(0., 1.), (16000., -1.)] {
            let layer = Layer::new(height, 0.);
            let span = layer.segment(y, f32::INFINITY).unwrap();
            let trace = |w: &Weather| w.moments(layer, Vec3::Y, Vec3::Y * y, span);
            assert_eq!(trace(&clear), Vec3::ZERO);
            let hit = trace(&full);
            assert!(hit.x > 0.9 && hit.x <= 1.);
            assert!((span.first.x..=span.first.y).contains(&(hit.y / hit.x)));
            assert!((0.0..=hit.x).contains(&hit.z));
        }
    }
}

#[test]
fn cumulus_preview_starts_in_the_cloud_and_faces_a_break() {
    let src = crate::voyage::clouds::probe_sample();
    let weather = src.get().unwrap();
    let ship = crate::voyage::Passport::preview("cumulus", false).log.ship;
    let layer = Layer::new(ship.altitude as f32, 1_798_793_100.);
    let p = ship.up.as_vec3() * (RADIUS + ship.altitude as f32);
    let dir = (ship.frame()
        * bevy::math::DVec3::new(-f64::from(ship.yaw.sin()), 0., -f64::from(ship.yaw.cos())))
    .as_vec3();
    assert!(weather.density(p, layer) > 0.4);
    assert!(weather.density(p + dir * 1300., layer) < 0.2);
    assert!(weather.density(p + dir * 4800., layer) > 0.7);
}
