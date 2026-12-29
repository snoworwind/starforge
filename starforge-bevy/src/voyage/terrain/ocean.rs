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
    pub(super) params: Vec4,
}

impl MaterialExtension for Waves {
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
        extension: Waves {
            ripples,
            params: Vec4::ZERO,
        },
    }
}

const SIDE: usize = 512;
const SPLIT_BUDGET: usize = 18_000;

#[derive(Clone, Copy)]
struct Sample {
    // Positions in the tangent frame at mean sea level, in metres.
    position: Vec3,
    depth: f32,
}

#[derive(Default)]
pub(super) struct Surf {
    samples: Vec<Sample>,
    indices: Vec<u32>,
    midpoints: std::collections::HashMap<(u32, u32), u32>,
}

impl Surf {
    pub(super) fn vertex(&mut self, position: Vec3, depth: f32) -> u32 {
        let id = self.samples.len() as u32;
        self.samples.push(Sample { position, depth });
        id
    }

    // Bisect only long, shallow edges, never the entire polar fan. The
    // predicate depends solely on the shared edge. Both neighbours reuse
    // its midpoint (including when the budget runs out), so the surf has
    // no T-junctions, duplicate normals or cracks at resolution changes.
    pub(super) fn triangle(&mut self, tri: [u32; 3]) {
        let points = tri.map(|i| self.samples[i as usize]);
        if points
            .iter()
            .any(|v| v.depth < 6. && v.position.xz().length_squared() < 325. * 325.)
        {
            let mut longest = 0.;
            let mut cut = None;
            for i in 0..3 {
                let j = (i + 1) % 3;
                let (a, b) = (points[i], points[j]);
                let near = a.depth.min(b.depth).max(0.);
                if near >= 6. || a.depth.max(b.depth) <= 0. {
                    continue;
                }
                let edge = a.position.distance_squared(b.position);
                if edge <= longest {
                    continue;
                }
                let mid = (a.position + b.position) * 0.5;
                let range = mid.xz().length_squared();
                if range > 300. * 300. {
                    continue;
                }
                let spacing = (0.37 + 0.0075 * range.sqrt()) * (1. + 0.49 * near);
                if edge <= spacing * spacing {
                    continue;
                }
                let key = (tri[i].min(tri[j]), tri[i].max(tri[j]));
                let known = self.midpoints.get(&key).copied();
                if known.is_none() && self.midpoints.len() >= SPLIT_BUDGET {
                    continue;
                }
                longest = edge;
                cut = Some((i, j, key, known, mid));
            }
            if let Some((i, j, key, known, mid)) = cut {
                let k = (j + 1) % 3;
                let m = known.unwrap_or_else(|| {
                    let id = self.vertex(mid, (points[i].depth + points[j].depth) * 0.5);
                    self.midpoints.insert(key, id);
                    id
                });
                self.triangle([tri[i], m, tri[k]]);
                self.triangle([m, tri[j], tri[k]]);
                return;
            }
        }
        self.indices.extend(tri);
    }

    pub(super) fn finish(self, p: Position, phase: Vec2) -> Mesh {
        let radius = p.radius();
        let frame = p.frame();
        let mut sea = Batch {
            idx: self.indices,
            ..Default::default()
        };
        let mut breakers = Vec::with_capacity(self.samples.len());
        for sample in self.samples {
            let local = sample.position.as_dvec3() + DVec3::Y * radius;
            let dir = local.normalize();
            // Work in f64 Earth coordinates until after evaluating the
            // phase. A new patch origin must not reseed the breakers.
            let q = frame * (dir * radius);
            let range = sample.position.xz().length();
            let wave = waves(q, sample.depth, range);
            let pos = (dir * (radius + wave.height as f64) - DVec3::Y * radius).as_vec3();
            let uv = (pos.xz() + phase + wave.drift) / 18.;
            sea.vertex(pos, wave.color.extend(1.).to_array(), uv);
            // The fragment pass animates surf along the isobaths and
            // derives roughness from that same foam coverage.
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

fn waves(q: DVec3, depth: f32, range: f32) -> Wave {
    let d = depth.max(0.);
    let near = fade((430. - range) / 210.);
    let shoal = fade((7. - d) / 5.);
    // Shorter wavelengths disappear first as the polar grid coarsens.
    // The underlying wave field and all noise samples are body-fixed.
    let patch = noise(q / 36.) as f32;
    let bed = noise(q / 9.7) as f32;
    let optical = d * (1. + 0.36 * patch + 0.22 * bed);
    let mut color = Vec3::new(0.003, 0.028, 0.068)
        .lerp(Vec3::new(0.004, 0.116, 0.215), (-optical / 30.).exp())
        .lerp(Vec3::new(0.013, 0.304, 0.312), (-optical / 7.8).exp())
        .lerp(Vec3::new(0.105, 0.438, 0.354), (-optical / 1.38).exp());
    color *= 1. + (0.19 * bed + 0.12 * patch) * (-d / 16.).exp();
    let mut wave = Wave {
        color,
        height: 0.,
        drift: Vec2::new(patch, bed) * 1.9,
        foam: 0.,
    };
    if near == 0. {
        return wave;
    }
    let chop = noise(q / 3.24) as f32;
    wave.drift += Vec2::new(bed + chop * 0.28, -chop * 0.35) * near;
    let swell = (q.dot(DVec3::new(-0.239, 0.342, 0.051)) + 1.68 * patch as f64 + 0.43 * bed as f64)
        .sin() as f32;
    let cross = (q.dot(DVec3::new(0.365, -0.155, 0.652)) + 0.82 * bed as f64).sin() as f32;
    let sea = 0.112 * swell + 0.047 * cross + 0.055 * chop;
    wave.height = near * sea * fade(d / 1.64);
    if shoal == 0. {
        return wave;
    }
    let lace = noise(q / 1.14) as f32;
    let froth = noise(q / 0.52) as f32;
    // Water advances obliquely across the local isobaths. One broken
    // swash edge, crests offshore, and ragged, aerated troughs behind.
    let tide = d + 0.14 * chop + 0.08 * lace;
    let lip = fade((0.44 - tide) / 0.34) * (0.67 + 0.34 * lace + 0.34 * froth + 0.13 * chop);
    let phase = 4.85 * tide + 1.32 * bed + 1.66 * swell + 0.62 * cross;
    let crest = phase.cos();
    let broken = fade(0.59 + 0.66 * chop + 0.43 * bed + 0.44 * lace + 0.34 * froth);
    let curl = fade((crest - 0.48 + 0.18 * lace) / 0.46) * broken;
    let veil = fade((crest + 0.65) * 0.67) * fade(0.26 + 0.56 * lace + 0.39 * froth);
    let surf = near * shoal * (-d / 4.2).exp();
    // A dry vertex of a distant mixed triangle can be tens of metres
    // inland. Do not interpolate a white wedge across the whole bay.
    let wet = fade((depth + 1.45) / 1.45);
    let foam = wet * surf * (lip + 0.99 * curl + 0.42 * veil).clamp(0., 1.);
    wave.height += surf * (0.105 * curl + 0.068 * crest + 0.028 * lace) * fade(d / 0.31);
    wave.foam = foam;
    wave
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

fn ripples() -> Image {
    // A directional wave spectrum in eight bands. Integer frequencies
    // close at the texture seam. Random phase and direction prevent a
    // visible axis-aligned lattice; mesh UV warping breaks tile repeats.
    let mut height = vec![0_f32; SIDE * SIDE];
    let random = |k: u32| scramble(k.wrapping_mul(0xb5297a4d)) as f32 / u32::MAX as f32;
    for i in 0..96 {
        let band = (i / 12) as f32;
        let frequency = 3.5 * 1.68f32.powf(band + random(3 * i + 1));
        let angle = 0.33 + (random(3 * i + 2) - 0.5) * (1.46 + 0.22 * band);
        let k = (Vec2::from_angle(angle) * frequency).round().as_ivec2();
        let amp = 0.026 / (1. + band * 0.15) / frequency;
        let phase = random(3 * i + 3);
        let profile: [_; SIDE] = std::array::from_fn(|j| {
            let t = (j as f32 / SIDE as f32 + phase) * std::f32::consts::TAU;
            amp * (t.cos() + 0.09 * (2. * t).cos())
        });
        for (y, row) in height.as_chunks_mut::<SIDE>().0.iter_mut().enumerate() {
            let mut x = (k.y * y as i32) as usize;
            for h in row {
                *h += profile[x & (SIDE - 1)];
                x = x.wrapping_add(k.x as usize);
            }
        }
    }
    let mut bytes = Vec::with_capacity(SIDE * SIDE * 4);
    for y in 0..SIDE {
        for x in 0..SIDE {
            let n = (-ripple_gradient(&height, x, y)).extend(1.).normalize();
            bytes.extend_from_slice(&n.to_array().map(|v| (128. + 127.5 * v) as u8));
            bytes.push(255);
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
    let mut image = planets::mips(image, false, true);
    // A whole period has zero mean slope. Keep the far-field reflection
    // level independently of rounding in successive 8-bit mip levels.
    if let Some(bytes) = &mut image.data
        && let Some(last) = bytes.last_chunk_mut::<4>()
    {
        *last = [128, 128, 255, 255];
    }
    let sampler = image.sampler.get_or_init_descriptor();
    sampler.address_mode_v = ImageAddressMode::Repeat;
    sampler.anisotropy_clamp = 4;
    image
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let image = ripples();
        assert_eq!(image.texture_descriptor.mip_level_count, 10);
        assert_eq!(image.texture_descriptor.format, TextureFormat::Rgba8Unorm);
        let data = image.data.unwrap();
        let pixels = data.as_chunks::<4>().0;
        for &[x, y, z, alpha] in &pixels[..SIDE * SIDE] {
            let n = Vec3::new(x as f32, y as f32, z as f32) / 127.5 - 1.;
            assert!(n.z > 0.75 && (n.length() - 1.).abs() < 0.008);
            assert_eq!(alpha, 255);
        }
        let &[x, y, z, _] = pixels.last().unwrap();
        assert!(x.abs_diff(128) <= 2 && y.abs_diff(128) <= 2 && z > 247);
    }
}
