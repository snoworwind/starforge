//! Shoaling waves and broken surf on the same depth-tested sphere as the seabed.
use super::{Batch, DVec3, Position, noise, planets, scramble};
use bevy::{
    asset::RenderAssetUsages,
    image::{ImageAddressMode, ImageSampler, TextureError},
    pbr::{ExtendedMaterial, MaterialExtension},
    prelude::*,
    render::render_resource::{AsBindGroup, Extent3d, TextureDimension, TextureFormat},
    shader::ShaderRef,
};

#[derive(Asset, TypePath, AsBindGroup, Debug, Clone)]
pub(in crate::voyage) struct Waves {
    #[texture(101)]
    #[sampler(102)]
    pub(super) ripples: Handle<Image>,
    #[uniform(103)]
    pub(super) params: Vec4, // seconds within the hour, solar direction
    #[uniform(104)]
    pub(super) horizon: Vec4, // distance fog RGB, unobscured solar fraction
    #[uniform(106)]
    motion: Vec4,
    #[uniform(105)]
    pub(super) zenith: Vec4, // molecular sky RGB, inverse sea radius
}

impl Waves {
    fn new(ripples: Handle<Image>) -> Self {
        Self {
            ripples,
            params: Vec4::new(0., 0., -1., 0.),
            horizon: Vec4::ZERO,
            motion: Vec4::splat(-1.),
            zenith: Vec4::ZERO,
        }
    }

    pub(super) fn advance(&mut self, phase: f32, altitude: f32) {
        let gain = 1. - fade((altitude - 250.) / 610.);
        let now = Vec2::new(phase / 3600., gain);
        // Seed a cold start with zero velocity. Previous UV phase is
        // periodic even if the chart or the hour wraps between frames.
        let prev = if self.motion.x < 0. {
            now
        } else {
            self.motion.xy()
        };
        self.motion = Vec4::new(now.x, now.y, prev.x, prev.y);
    }
}

impl MaterialExtension for Waves {
    fn vertex_shader() -> ShaderRef {
        "voyage/surface/ocean_vertex.wesl".into()
    }
    fn prepass_vertex_shader() -> ShaderRef {
        "voyage/surface/ocean_prepass.wesl".into()
    }
    fn fragment_shader() -> ShaderRef {
        "voyage/surface/ocean.wesl".into()
    }
}

pub(in crate::voyage) type Sea = ExtendedMaterial<StandardMaterial, Waves>;

pub(super) fn material(server: &AssetServer) -> Sea {
    // Fresnel at normal incidence is ((n-1)/(n+1))². Bevy stores the
    // parameter whose square multiplied by 0.16 gives that reflectance.
    const IOR: f32 = 1.333;
    let ripples = server.add_async(async { Ok::<_, TextureError>(ripples()) });
    Sea {
        base: StandardMaterial {
            ior: IOR,
            reflectance: (IOR - 1.) / (0.4 * (IOR + 1.)),
            metallic: 0.,
            perceptual_roughness: 1.,
            ..default()
        },
        extension: Waves::new(ripples),
    }
}

const SIDE: usize = 512;
const SPLIT_BUDGET: usize = 18_000;
// Leave room for exact shoreline intersections after ordinary refinement.
// Otherwise moving crests pull long mixed edges across low-gradient banks.
const REFINEMENT_LIMIT: usize = SPLIT_BUDGET - 4_000;
const SURF_RADIUS: f32 = 300.;

#[derive(Default, Clone, Copy)]
struct Footprint {
    width: f32,
    depth_span: f32,
}

#[derive(Clone, Copy)]
struct Sample {
    // Tangent-space position on the reference sphere, in metres. The
    // chart is fixed to the ground and need not follow the camera axes.
    position: Vec3,
    chart: Vec2,
    depth: f32,
    footprint: Footprint,
}

#[derive(Default)]
pub(super) struct Surf {
    samples: Vec<Sample>,
    indices: Vec<u32>,
    midpoints: std::collections::HashMap<(u32, u32), u32>,
}

impl Surf {
    pub(super) fn chart_vertex(&mut self, position: Vec3, depth: f32, chart: Vec2) -> u32 {
        let id = self.samples.len() as u32;
        self.samples.push(Sample {
            position,
            depth,
            chart,
            footprint: Footprint::default(),
        });
        id
    }

    #[cfg(test)]
    fn vertex(&mut self, position: Vec3, depth: f32) -> u32 {
        self.chart_vertex(position, depth, position.xz())
    }

    fn split(&mut self, a: u32, b: u32, t: f32, depth: f32) -> Option<u32> {
        let key = (a.min(b), a.max(b));
        // A neighbour still gets the same vertex after exhausting the
        // budget. A given edge can have only one kind of subdivision.
        if let Some(&id) = self.midpoints.get(&key) {
            return Some(id);
        }
        if self.midpoints.len() >= SPLIT_BUDGET {
            return None;
        }
        let (left, right) = (self.samples[a as usize], self.samples[b as usize]);
        let id = self.chart_vertex(
            left.position.lerp(right.position, t),
            depth,
            left.chart.lerp(right.chart, t),
        );
        self.midpoints.insert(key, id);
        Some(id)
    }

    // Bisect long shoal edges first. The spacing test depends only on
    // the shared edge, including its radius and the depths at both ends.
    pub(super) fn triangle(&mut self, tri: [u32; 3]) {
        let points = tri.map(|i| self.samples[i as usize]);
        if !points
            .iter()
            .any(|p| p.position.xz().length_squared() < 460. * 460.)
        {
            self.indices.extend(tri);
            return;
        }
        let mut longest = 0.;
        let mut cut = None;
        let mut width2 = 0_f32;
        let mut span = 0_f32;
        for i in 0..3 {
            let j = (i + 1) % 3;
            let (a, b) = (points[i], points[j]);
            let edge = a.position.distance_squared(b.position);
            width2 = width2.max(edge);
            span = span.max((a.depth - b.depth).abs());
            let near = a.depth.min(b.depth).max(0.);
            if near >= 6. || a.depth.max(b.depth) <= -0.65 || edge <= longest {
                continue;
            }
            let mid = (a.position + b.position) * 0.5;
            let range = mid.xz().length_squared();
            if range > SURF_RADIUS * SURF_RADIUS {
                continue;
            }
            let spacing = (0.37 + 0.0096 * range.sqrt()) * (1. + 0.49 * near);
            if edge <= spacing * spacing {
                continue;
            }
            let key = (tri[i].min(tri[j]), tri[i].max(tri[j]));
            if self.midpoints.len() < REFINEMENT_LIMIT || self.midpoints.contains_key(&key) {
                longest = edge;
                cut = Some((i, j));
            }
        }
        if let Some((i, j)) = cut {
            let k = (j + 1) % 3;
            let depth = (points[i].depth + points[j].depth) * 0.5;
            let m = self.split(tri[i], tri[j], 0.5, depth).unwrap();
            self.triangle([tri[i], m, tri[k]]);
            self.triangle([m, tri[j], tri[k]]);
            return;
        }

        // Estimate each incident triangle's footprint before adding the
        // shoreline vertices. A thin clipped triangle is not a finer grid.
        let width = width2.sqrt();
        for i in 0..3 {
            let sample = &mut self.samples[tri[i] as usize];
            let f = &mut sample.footprint;
            f.width = f.width.max(width);
            f.depth_span = f.depth_span.max(span);
        }
        let [x, y, z] = points.map(|p| p.depth > 0.);
        if x == y && y == z {
            self.indices.extend(tri);
            return;
        }
        // Anchor the wave boundary to the exact linear contour of the
        // seabed. Otherwise a displaced wet vertex can pull the water
        // through the bank, especially along a coarse diagonal.
        let [a, b, c] = if y == z {
            tri
        } else if x == z {
            [tri[1], tri[2], tri[0]]
        } else {
            [tri[2], tri[0], tri[1]]
        };
        match (self.waterline(a, b), self.waterline(a, c)) {
            (Some(m), Some(n)) => {
                self.indices.extend([a, m, n]);
                let length = |i: u32, j: u32| {
                    self.samples[i as usize]
                        .position
                        .distance_squared(self.samples[j as usize].position)
                };
                if length(m, c) < length(b, n) {
                    self.indices.extend([m, b, c, m, c, n]);
                } else {
                    self.indices.extend([m, b, n, n, b, c]);
                }
            }
            (Some(m), None) => self.indices.extend([a, m, c, m, b, c]),
            (None, Some(n)) => self.indices.extend([a, b, n, n, b, c]),
            (None, None) => self.indices.extend(tri),
        }
    }

    fn waterline(&mut self, i: u32, j: u32) -> Option<u32> {
        // Skip slivers close to either endpoint. On long edges a
        // fixed 10% margin would leave metres of unsupported bank.
        // Use canonical order for the cutoff on both adjacent faces.
        let (i, j) = (i.min(j), i.max(j));
        let (a, b) = (self.samples[i as usize], self.samples[j as usize]);
        let t = a.depth / (a.depth - b.depth);
        let length = a.position.distance(b.position);
        let cutoff = (0.045 / length).clamp(0.025, 0.105);
        if !(cutoff..=1. - cutoff).contains(&t)
            || a.position.lerp(b.position, t).xz().length_squared() > SURF_RADIUS * SURF_RADIUS
        {
            return None;
        }
        let m = self.split(i, j, t, 0.)?;
        let f = &mut self.samples[m as usize].footprint;
        f.width = length;
        f.depth_span = (a.depth - b.depth).abs();
        Some(m)
    }

    pub(super) fn finish(self, p: Position, phase: Vec2) -> Mesh {
        let radius = p.radius();
        let frame = p.frame();
        let n = self.samples.len();
        let mut sea = Batch {
            idx: self.indices,
            positions: Vec::with_capacity(n),
            colors: Vec::with_capacity(n),
            uv: Vec::with_capacity(n),
            ..Default::default()
        };
        let mut breakers = Vec::with_capacity(n);
        for sample in self.samples {
            let local = sample.position.as_dvec3() + DVec3::Y * radius;
            let dir = local.normalize();
            // Work in f64 Earth coordinates until after evaluating the
            // phase. A new patch origin must not reseed the breakers.
            let q = frame * (dir * radius);
            let range = sample.position.xz().length();
            let wave = filtered_waves(q, sample.depth, range, sample.footprint);
            let pos = (dir * (radius + wave.height as f64) - DVec3::Y * radius).as_vec3();
            let uv = (sample.chart + phase + wave.drift) / 18.;
            sea.vertex(pos, wave.color.extend(1.).to_array(), uv);
            breakers.push([sample.depth.clamp(-2., 8.), wave.foam]);
        }
        sea.finish()
            .with_inserted_attribute(Mesh::ATTRIBUTE_UV_1, breakers)
    }
}

struct Wave {
    color: Vec3,
    height: f32,
    drift: Vec2,
    foam: f32,
}

fn fade(x: f32) -> f32 {
    let x = x.clamp(0., 1.);
    x * x * (3. - 2. * x)
}

#[cfg(test)]
fn waves(q: DVec3, depth: f32, range: f32) -> Wave {
    filtered_waves(q, depth, range, Footprint::default())
}

// Per-channel extinction of reflected bottom light. The fragment pass
// applies the same coefficients to the additional oblique path length.
fn water_colour(d: f32, patch: f32, bed: f32) -> Vec3 {
    let deep = Vec3::new(0.003, 0.028, 0.068);
    if d >= 140. {
        return deep;
    }
    let turbidity = 1. + 0.29 * patch + 0.18 * bed;
    let optical = d * turbidity;
    let transmission = (Vec3::new(-0.41, -0.107, -0.056) * optical).exp();
    // Pale suspended fines occupy shallow troughs. Clear water over
    // dark ledges exposes less sand and favours the blue-green return.
    let floor = Vec3::new(0.15, 0.365, 0.285)
        + Vec3::new(0.060, 0.084, 0.037) * bed
        + Vec3::new(0.044, 0.043, -0.023) * patch;
    deep + (floor - deep) * transmission * fade((140. - d) / 50.)
}

fn filtered_waves(q: DVec3, depth: f32, range: f32, footprint: Footprint) -> Wave {
    let d = depth.max(0.);
    let near = fade((430. - range) / 210.);
    let shoal = fade((7. - d) / 5.);
    // Disappear before the spherical grid can alias either wavelength.
    let swell_gain = near * fade((8.2 - footprint.width) / 5.);
    let cross_gain = near * fade((4.7 - footprint.width) / 3.3);
    let drift_gain = fade((1040. - range) / 650.) * fade(d / 6.);
    let (patch, bed) = if d < 140. || drift_gain > 0. {
        (noise(q / 36.) as f32, noise(q / 9.7) as f32)
    } else {
        (0., 0.)
    };
    let mut wave = Wave {
        color: water_colour(d, patch, bed),
        height: 0.,
        // Vanishing shear at the waterline keeps wave phase continuous
        // with the wet sand. Limit distortion offshore on tilted beds.
        drift: Vec2::new(patch + 0.25 * bed, bed - 0.45 * patch) * (0.65 * drift_gain),
        foam: 0.,
    };
    if near == 0. || (shoal == 0. && swell_gain == 0.) {
        return wave;
    }
    let chop = noise(q / 3.24) as f32;
    let swell = (q.dot(DVec3::new(-0.239, 0.342, 0.051)) + 1.68 * patch as f64 + 0.43 * bed as f64)
        .sin() as f32;
    let cross = (q.dot(DVec3::new(0.365, -0.155, 0.652)) + 0.82 * bed as f64).sin() as f32;
    // Steepen exposed crests and broaden the troughs with a second
    // harmonic. Attenuate short waves independently of the long swell.
    let steep = 0.017 * (2. * swell * swell - 1.);
    let sea = 0.112 * swell * swell_gain + (0.047 * cross + 0.048 * chop + steep) * cross_gain;
    wave.height = sea * fade(d / 1.64);
    if shoal == 0. {
        return wave;
    }
    let lace = noise(q / 1.14) as f32;
    let froth = noise(q / 0.52) as f32;
    // Breakers refract toward the bathymetric contours. Their spacing
    // decreases toward shore. Retire the coherent fronts when an edge
    // crosses more than half a period, leaving aerated wash on cliffs.
    let tide = d + 0.105 * chop + 0.062 * lace;
    let phase = tide * (5.23 - 0.19 * d) + 1.32 * bed + 1.66 * swell + 0.62 * cross;
    let resolved = fade((3.1 - footprint.depth_span * (5.23 - 0.38 * d)) / 2.1)
        * fade((3.8 - footprint.width) / 2.6);
    let crest = phase.cos();
    let broken = fade(0.59 + 0.66 * chop + 0.43 * bed + 0.44 * lace + 0.34 * froth);
    let curl = fade((crest - 0.48 + 0.18 * lace) / 0.46) * broken;
    let veil = fade((crest + 0.65) * 0.67) * fade(0.26 + 0.56 * lace + 0.39 * froth);
    let lip = fade((0.44 - tide) / 0.34) * (0.77 + 0.28 * lace + 0.21 * froth + 0.08 * chop);
    let surf = near * shoal * (-d / 4.2).exp();
    let wet = fade((depth + 1.45) / 1.45);
    let wash = (0.14 + 0.24 * broken).lerp(0.99 * curl + 0.42 * veil, resolved);
    wave.foam = wet * surf * (lip + wash).clamp(0., 1.);
    wave.height += surf * resolved * (0.105 * curl + 0.068 * crest + 0.028 * lace) * fade(d / 0.31);
    // Leave 0.15d for the animated swell in the vertex pass. Together
    // these bound crest-to-trough excursion to 0.78d without displacing
    // the zero depth contour.
    let limit = 0.24 * d;
    wave.height *= limit
        / (limit * limit + shoal * wave.height * wave.height)
            .max(1e-12)
            .sqrt();
    wave
}

#[cfg(test)]
mod surf_geometry {
    use super::*;

    #[test]
    fn short_and_long_banks_distinguish_a_sliver_from_a_real_inlet() {
        let mut surf = Surf::default();
        let dry = surf.vertex(Vec3::ZERO, -0.05);
        let near = surf.vertex(Vec3::X * 0.3, 0.95);
        let far = surf.vertex(Vec3::X * 8., 0.95);
        assert!(surf.waterline(dry, near).is_none());
        let cut = surf.waterline(dry, far).unwrap();
        assert_eq!(surf.waterline(far, dry), Some(cut));
        assert!((surf.samples[cut as usize].position.x - 0.4).abs() < 1e-6);
    }

    #[test]
    fn a_saturated_shoal_still_pins_long_mixed_edges_at_sea_level() {
        let mut sea = Surf::default();
        for (x, z, d) in [(0., 0., -0.9), (8., 0., 0.3), (8., -8., 0.3)] {
            sea.vertex(Vec3::new(x, 0., z), d);
        }
        for id in 10..10 + REFINEMENT_LIMIT as u32 {
            sea.midpoints.insert((id, id + 1), 0);
        }
        sea.triangle([0, 1, 2]);
        assert_eq!(sea.samples.len(), 5);
        for end in [1, 2] {
            let cut = sea.samples[sea.midpoints[&(0, end)] as usize];
            assert_eq!(cut.depth, 0.);
            assert!((cut.position.x - 6.).abs() < 1e-5);
        }
    }

    #[test]
    fn shore_cuts_conserve_area_and_share_the_last_budgeted_vertex() {
        for exhaust in [false, true] {
            let mut surf = Surf::default();
            let offset = Vec2::new(5., -10.);
            for (x, z, d) in [
                (0., 0., -0.24),
                (0.24, 0., 0.56),
                (0.24, -0.24, 0.96),
                (0., -0.24, -0.44),
            ] {
                surf.chart_vertex(Vec3::new(x, 0., z), d, Vec2::new(x, z) + offset);
            }
            if exhaust {
                for id in 10..(10 + SPLIT_BUDGET as u32 - 2) {
                    surf.midpoints.insert((id, id + 1), 0);
                }
            }
            surf.triangle([0, 1, 2]);
            surf.triangle([2, 3, 0]);
            assert_eq!(surf.midpoints.len(), if exhaust { SPLIT_BUDGET } else { 3 });
            let mid = surf.midpoints[&(0, 2)];
            let p = surf.samples[mid as usize];
            assert_eq!(p.depth, 0.);
            assert!(p.position.distance(Vec3::new(0.048, 0., -0.048)) < 1e-6);
            assert!(p.chart.distance(p.position.xz() + offset) < 1e-6);

            let mut twice_area = 0.;
            let mut uses = [0; 2];
            for tri in surf.indices.as_chunks::<3>().0 {
                let [a, b, c] = tri.map(|i| surf.samples[i as usize].position);
                let area = (b - a).cross(c - a).y;
                assert!(area > 0.);
                twice_area += area;
                for (n, end) in [0, 2].into_iter().enumerate() {
                    if tri.contains(&mid) && tri.contains(&end) {
                        uses[n] += 1;
                    }
                }
                let d = tri.map(|i| surf.samples[i as usize].depth);
                assert!(exhaust || d.iter().all(|&z| z >= 0.) || d.iter().all(|&z| z <= 0.));
            }
            assert!((twice_area - 2. * 0.24 * 0.24).abs() < 1e-6);
            assert_eq!(uses, [2, 2]);
        }
    }

    #[test]
    fn water_retains_the_ground_chart_after_a_camera_turn() {
        let mut surf = Surf::default();
        let phase = Vec2::new(-814.25, 431.125);
        let chart = [
            Vec2::new(0., -1500.),
            Vec2::new(0., -1502.),
            Vec2::new(-2., -1500.),
        ];
        for v in chart {
            surf.chart_vertex(Vec3::new(-v.y, 0., v.x), 8., v);
        }
        surf.triangle([0, 1, 2]);
        let mesh = surf.finish(Position::anchor(2), phase);
        let Some(bevy::mesh::VertexAttributeValues::Float32x2(uv)) =
            mesh.attribute(Mesh::ATTRIBUTE_UV_0)
        else {
            panic!("missing ocean chart")
        };
        assert_eq!(uv.len(), 3);
        for (&v, q) in uv.iter().zip(chart) {
            assert!(Vec2::from_array(v).distance((q + phase) / 18.) < 1e-5);
        }
    }

    #[test]
    fn shoals_limit_excursions_and_retire_unresolved_waves() {
        let coarse = Footprint {
            width: 9.,
            ..Footprint::default()
        };
        for i in -16..=80 {
            let d = i as f32 * 0.1;
            let q = DVec3::new(6_371_000., 3.75 * i as f64, 12.);
            let wave = waves(q, d, 20.);
            assert!(wave.height.abs() <= 0.24001 * d.max(0.));
            assert!((0. ..=1.).contains(&wave.foam));
            if d <= 0. {
                assert_eq!(wave.drift, Vec2::ZERO);
            }
            if d >= 7. {
                assert_eq!(wave.foam, 0.);
            }
            assert_eq!(filtered_waves(q, d, 20., coarse).height, 0.);
        }
        let deep = water_colour(140., 0., 0.);
        let relative = (water_colour(10., 0., 0.) - deep) / (water_colour(0., 0., 0.) - deep);
        assert!(relative.x < relative.y && relative.y < relative.z && relative.z < 1.);
        assert_eq!(water_colour(5000., 0.3, -0.5), deep);
    }
}

// Periodic fourth-order derivative. The two-point stencil suppresses
// short ripples differently along the texture axes and diagonals.
fn ripple_gradient(height: &[f32], x: usize, y: usize) -> Vec2 {
    let at = |i: usize, j: usize| height[(j & (SIDE - 1)) * SIDE + (i & (SIDE - 1))];
    let diff = |k: usize| {
        Vec2::new(
            at(x + k, y) - at(x + SIDE - k, y),
            at(x, y + k) - at(x, y + SIDE - k),
        )
    };
    (8.0_f32 * diff(1) - diff(2)) * (SIDE as f32 / (12. * std::f32::consts::TAU))
}

// A periodic foam raft. Neighbouring bubbles share a thin film. The
// pressure term varies cell area, with smaller bubbles between larger ones.
fn foam_films(count: usize, seed: u32, width: f32) -> Vec<f32> {
    // Scatter each site over a bounded neighbourhood instead of
    // searching the entire patch for two nearest bubbles per texel.
    let step = SIDE as f32 / count as f32;
    // At distance d <= 0.5 from the nearest grid edge (in cells),
    // the site in this cell and the one across that edge both cost
    // at most (1+d)^2 + (1-d)^2 + 0.43 <= 2.93 squared cells.
    // Include the periodic warp (at most 1.11 pixels) on either axis.
    let reach = (1.74 * step + 1.2).ceil() as i32;
    // Advance four columns together, including when they wrap.
    const ROW: usize = SIDE / 4;
    let mut nearest = vec![[Vec4::splat(f32::MAX); 2]; ROW * SIDE];
    let warp: [_; SIDE] = std::array::from_fn(|i| {
        let t = i as f32 * std::f32::consts::TAU / SIDE as f32;
        0.72 * (21. * t + 1.7).sin() + 0.39 * (39. * t - 0.9).cos()
    });
    let jitter_y: [_; ROW] = std::array::from_fn(|j| {
        Vec4::from_array(std::array::from_fn(|k| warp[(j * 4 + k + 94) & (SIDE - 1)]))
    });
    for y in 0..count {
        for x in 0..count {
            let bits = scramble(seed ^ (y * count + x) as u32);
            let jitter = Vec2::new((bits & 65535) as f32, (bits >> 16) as f32);
            let site = (Vec2::new(x as f32, y as f32) + jitter / 65535.) * step;
            let c = site.as_ivec2();
            let bias = ((bits >> 8) & 65535) as f32 / 65535.;
            let pressure = 0.43 * step * step * bias * bias;
            for row in c.y - reach..=c.y + reach {
                let j = row as usize & (SIDE - 1);
                let dy = row as f32 + 0.5 - site.y;
                for col in ((c.x - reach) >> 2)..=((c.x + reach) >> 2) {
                    let i = col as usize & (ROW - 1);
                    let dx = Vec4::new(0.5, 1.5, 2.5, 3.5) + (col * 4) as f32 - site.x + warp[j];
                    let dz = Vec4::splat(dy) - jitter_y[i];
                    let d2 = dx * dx + dz * dz + pressure;
                    let pair = &mut nearest[j * ROW + i];
                    pair[1] = pair[1].min(pair[0].max(d2));
                    pair[0] = pair[0].min(d2);
                }
            }
        }
    }
    nearest
        .into_iter()
        .flat_map(|[a, b]| {
            let x = (Vec4::ONE - (b.sqrt() - a.sqrt()) / width).max(Vec4::ZERO);
            (x * x * (Vec4::splat(3.) - 2. * x)).to_array()
        })
        .collect()
}

// Allocate RMS slope per logarithmic frequency band. The first train
// covers wavelengths from ~6 m to 18 cm. Rotate and rescale the whole
// spectrum twice in the shader to carry shorter wind waves.
fn ripple_height() -> Vec<f32> {
    let mut height = vec![0_f32; SIDE * SIDE];
    let random = |k: u32| scramble(k.wrapping_mul(0xb5297a4d)) as f32 / u32::MAX as f32;
    let mut seed = 0;
    for (lower, upper, count, rms, spread) in [
        (3., 5., 8, 0.039, 0.71),
        (5., 8., 12, 0.052, 0.78),
        (8., 13., 14, 0.060, 0.89),
        (13., 22., 16, 0.063, 0.99),
        (22., 36., 16, 0.056, 1.12),
        (36., 60., 16, 0.043, 1.27),
        (60., 99., 14, 0.030, 1.37),
    ] {
        let strength = rms * (2. / count as f32).sqrt();
        for i in 0..count {
            // Jitter within strata. The permutation spreads nearby
            // radii over the wind rose even on the coarsest band.
            let radial = (i as f32 + random(seed + 1)) / count as f32;
            let bearing = ((5 * i % count) as f32 + random(seed + 2)) / count as f32;
            let frequency = lower + (upper - lower) * radial;
            let angle = 0.34 + (2. * bearing - 1.) * spread;
            let k = (Vec2::from_angle(angle) * frequency).round().as_ivec2();
            let amp = strength / k.as_vec2().length();
            let phase = random(seed + 3);
            seed += 3;
            // Sharpen crests but stop the overtone before the fastest
            // train can carry it through half a cycle in a 30 Hz frame.
            let harmonic = 0.11 * ((49. - frequency) * 0.08).clamp(0., 1.);
            let profile: [_; SIDE] = std::array::from_fn(|j| {
                let t = (j as f32 / SIDE as f32 + phase) * std::f32::consts::TAU;
                amp * (t.cos() + harmonic * (2. * t).cos())
            });
            // Rows all use the same phase increment. Cache a run of
            // four consecutive wave heights at each possible phase.
            let stride = k.x as usize;
            let strips: [_; SIDE] = std::array::from_fn(|i| {
                Vec4::from_array(std::array::from_fn(|lane| {
                    profile[i.wrapping_add(lane.wrapping_mul(stride)) & (SIDE - 1)]
                }))
            });
            for (y, row) in height.as_chunks_mut::<SIDE>().0.iter_mut().enumerate() {
                let mut x = (k.y * y as i32) as usize;
                for h in row.as_chunks_mut::<4>().0 {
                    *h = (Vec4::from_array(*h) + strips[x & (SIDE - 1)]).to_array();
                    x = x.wrapping_add(stride.wrapping_mul(4));
                }
            }
        }
    }
    height
}

fn ripples() -> Image {
    let height = ripple_height();
    let rafts = foam_films(28, 8192, 3.68);
    let bubbles = foam_films(61, 137, 2.1);
    let mut bytes = Vec::with_capacity(SIDE * SIDE * 4);
    for y in 0..SIDE {
        for x in 0..SIDE {
            let s = -ripple_gradient(&height, x, y);
            let k = y * SIDE + x;
            let film = rafts[k] * 0.89 + bubbles[k] * (0.31 - 0.13 * rafts[k]);
            let [r, g] = s.to_array().map(|v| (128. + v * 212.5).round() as u8);
            // Quantize the first moment before squaring. The variance at
            // mip zero is within half a step except at saturated peaks.
            let signed = Vec2::new(r as f32 - 128., g as f32 - 128.) / 212.5;
            let moment = signed.length_squared() * (255. / 0.16);
            bytes.extend_from_slice(&[r, g, moment.round() as u8, (film * 255.).round() as u8]);
        }
    }
    let mut image = Image::new(
        Extent3d {
            width: SIDE as u32,
            height: SIDE as u32,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        bytes,
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.sampler = ImageSampler::linear();
    // All four channels are data. Rounding half-steps to even keeps
    // the slopes centred and preserves unresolved foam and roughness.
    let mut image = planets::signed_mips(image);
    let sampler = image.sampler.get_or_init_descriptor();
    sampler.address_mode_v = ImageAddressMode::Repeat;
    sampler.anisotropy_clamp = 4;
    image
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn surface_motion_uses_matching_clocks_during_reentry_and_hour_wrap() {
        let mut sea = Waves::new(Handle::default());
        sea.advance(3599.984, 0.);
        assert_eq!(sea.motion.xy(), sea.motion.zw());
        let start = sea.motion.xy();
        assert_eq!(start.y, 1.);
        sea.advance(0., 250.);
        assert_eq!(sea.motion.zw(), start);
        assert_eq!(sea.motion.xy(), Vec2::Y);
        sea.advance(1., 555.);
        assert_eq!(sea.motion.y, 0.5);
        sea.advance(2., 860.);
        assert_eq!((sea.motion.y, sea.motion.w), (0., 0.5));
        sea.advance(3., 2_000_000.);
        assert_eq!((sea.motion.y, sea.motion.w), (0., 0.));
    }

    #[test]
    fn waves_stay_fixed_when_tangent_origin_moves() {
        let mut p = Position::anchor(2);
        p.altitude = 0.;
        let q = p.world();
        let at = |p: Position| {
            let offset = p.offset(q).as_vec3();
            let radial = (offset.as_dvec3() + DVec3::Y * p.radius()).normalize();
            waves(
                p.frame() * (radial * p.radius()),
                0.57,
                offset.xz().length(),
            )
        };
        let before = at(p);
        p.advance(DVec3::new(14., 0., -11.));
        let after = at(p);
        assert!(before.color.distance(after.color) < 1e-4);
        assert!((before.foam - after.foam).abs() < 1e-4);
        assert!((before.height - after.height).abs() < 1e-4);
        assert!(before.drift.distance(after.drift) < 1e-4);
        assert_eq!(waves(q, 70., 41.).foam, 0.);
        assert_eq!(waves(q, 1., 600.).height, 0.);
    }

    #[test]
    fn refined_surf_shares_the_diagonal_and_has_valid_normals() {
        let mut surf = Surf::default();
        for (x, z, d) in [
            (0., 0., -0.7),
            (8., 0., 0.2),
            (8., -8., 3.1),
            (0., -8., 0.9),
        ] {
            surf.vertex(Vec3::new(x, 0., z), d);
        }
        surf.triangle([0, 1, 2]);
        surf.triangle([2, 3, 0]);
        assert!(surf.midpoints.contains_key(&(0, 2)));
        let mut diagonal = std::collections::HashMap::new();
        for tri in surf.indices.as_chunks::<3>().0 {
            for i in 0..3 {
                let (a, b) = (tri[i], tri[(i + 1) % 3]);
                let on_seam = |j: u32| {
                    let v = surf.samples[j as usize].position;
                    v.x == -v.z
                };
                if on_seam(a) && on_seam(b) {
                    *diagonal.entry((a.min(b), a.max(b))).or_insert(0) += 1;
                }
            }
        }
        assert!(diagonal.len() > 1 && diagonal.values().all(|&n| n == 2));
        let mesh = surf.finish(Position::anchor(2), Vec2::ZERO);
        let normals = mesh
            .attribute(Mesh::ATTRIBUTE_NORMAL)
            .unwrap()
            .as_float3()
            .unwrap();
        assert!(
            normals
                .iter()
                .all(|v| v[1] > 0. && Vec3::from_array(*v).is_normalized())
        );
        let Some(bevy::mesh::VertexAttributeValues::Float32x2(breakers)) =
            mesh.attribute(Mesh::ATTRIBUTE_UV_1)
        else {
            panic!("missing shoal depth and foam coverage")
        };
        assert_eq!(breakers[0][0], -0.7);
        assert_eq!(breakers[2][0], 3.1);
        assert!(breakers.iter().all(|uv| (0.0..=1.).contains(&uv[1])));
        assert!(breakers.iter().any(|uv| uv[1] > 0.50));
    }

    #[test]
    fn periodic_gradient_tracks_short_crests_across_both_seams() {
        let mut h = vec![0.; SIDE * SIDE];
        for (i, v) in h.iter_mut().enumerate() {
            let phase = (i % SIDE * 32 + i / SIDE * 48) % SIDE;
            *v = (phase as f32 * std::f32::consts::TAU / SIDE as f32).sin();
        }
        let g = ripple_gradient(&h, 0, 0);
        assert!(g.distance(Vec2::new(32., 48.)) < 0.20);
        assert_eq!(g, ripple_gradient(&h, SIDE, SIDE));
    }

    #[test]
    fn short_waves_average_to_a_level_surface() {
        let mut image = ripples();
        assert_eq!(image.texture_descriptor.mip_level_count, 10);
        assert_eq!(image.texture_descriptor.format, TextureFormat::Rgba8Unorm);
        let sampler = image.sampler.get_or_init_descriptor();
        assert_eq!(sampler.address_mode_u, ImageAddressMode::Repeat);
        assert_eq!(sampler.address_mode_v, ImageAddressMode::Repeat);
        assert_eq!(sampler.anisotropy_clamp, 4);
        let data = image.data.unwrap();
        let mut pixels = data.as_chunks::<4>().0;
        let mut previous = f64::INFINITY;
        let mut unresolved = 0.;
        for mip in 0..10 {
            let side = SIDE >> mip;
            let level;
            (level, pixels) = pixels.split_at(side * side);
            let count = level.len() as f64;
            let (mut x, mut y, mut xx, mut yy, mut xy) = (0., 0., 0., 0., 0.);
            let (mut energy, mut film) = (0., 0.);
            for &[r, g, b, a] in level {
                let u = (r as f64 - 128.) / 212.5;
                let v = (g as f64 - 128.) / 212.5;
                x += u;
                y += v;
                xx += u * u;
                yy += v * v;
                xy += u * v;
                energy += b as f64 * (0.16 / 255.);
                film += a as f64 / 255.;
            }
            assert!(
                x.abs().max(y.abs()) / count < 0.001,
                "slope bias at mip {mip}"
            );
            assert!((0.32..0.35).contains(&(film / count)));
            // Check the constants used by ripple_packet in ocean.wesl.
            let resolved = (xx + yy) / count;
            let lost = energy / count - resolved;
            assert!((energy / count - 0.0176).abs() < 0.0005);
            assert!(resolved <= previous && lost + 0.0004 >= unresolved);
            if mip == 0 {
                assert!((1.6..2.8).contains(&(xx / yy)) && xy / count > 0.001);
                assert!(lost.abs() < 0.0001);
                check_foam(level);
            }
            previous = resolved;
            unresolved = lost;
        }
        assert!(pixels.is_empty());
        assert!(previous < 0.000001 && unresolved > 0.017);
    }

    fn check_foam(level: &[[u8; 4]]) {
        // A clipped scatter near an edge produces a row of broken
        // membranes. Compare each wrap with interior edge contrast.
        let at = |x: usize, y: usize| level[(y % SIDE) * SIDE + x % SIDE][3];
        let mut seam = [0u32; 2];
        let mut all = [0u32; 2];
        for y in 0..SIDE {
            for x in 0..SIDE {
                let a = at(x, y);
                for (axis, (i, v)) in [(x, at(x + 1, y)), (y, at(x, y + 1))]
                    .into_iter()
                    .enumerate()
                {
                    let delta = u32::from(a.abs_diff(v));
                    all[axis] += delta;
                    if i + 1 == SIDE {
                        seam[axis] += delta;
                    }
                }
            }
        }
        for (wrap, total) in seam.into_iter().zip(all) {
            let ratio = wrap as f32 * SIDE as f32 / total as f32;
            assert!((0.7..1.4).contains(&ratio));
            assert!((24..45).contains(&(total as usize / (SIDE * SIDE))));
        }
    }
}
