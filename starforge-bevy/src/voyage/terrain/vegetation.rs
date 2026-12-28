//! Earth vegetation. A spherical scatter lattice keeps plants at their geographic
//! coordinates as the origin moves. Three batches let meadow, understory and
//! mature crowns hand over at different distances using two materials.
mod climate;
mod leaf;
mod meadow;
mod trees;
use super::*;
use bevy::{
    image::{CompressedImageFormats, ImageSampler, ImageType, TextureError},
    mesh::{MeshVertexBufferLayoutRef, VertexAttributeValues},
    pbr::{ExtendedMaterial, MaterialExtension, MaterialExtensionKey, MaterialExtensionPipeline},
    render::{
        render_resource::{
            AsBindGroup, AsBindGroupError, BindGroupBuilder, BindGroupLayout, BindGroupLayoutEntry,
            RenderPipelineDescriptor, ShaderStages, SpecializedMeshPipelineError,
        },
        renderer::RenderDevice,
    },
    shader::ShaderRef,
};
pub(super) use climate::Climate;
use trees::{Species, Tree};

#[derive(Asset, TypePath, Debug, Clone)]
pub(in crate::voyage) struct Wind {
    pub(super) params: Vec4,
    pub(super) sun: Vec4,
    phases: [Vec4; 6],
}

// The material derive omits mesh-stage visibility on uniforms.
// Reuse its layout and upload, exposing the two displacement inputs to
// the mesh stage as well. No second set of buffers or per-draw uploads.
#[derive(AsBindGroup)]
pub(in crate::voyage) struct WindBindings {
    #[uniform(101)]
    params: Vec4,
    #[uniform(102)]
    sun: Vec4,
    #[uniform(103)]
    phases: [Vec4; 6],
}

impl AsBindGroup for Wind {
    type Data = ();
    type Param = <WindBindings as AsBindGroup>::Param;

    fn label() -> &'static str {
        "SOL wind"
    }

    fn bind_group_data(&self) {}

    fn build_bind_group(
        &self,
        layout: &BindGroupLayout,
        device: &RenderDevice,
        param: &mut bevy::ecs::system::SystemParamItem<'_, '_, Self::Param>,
        force: bool,
        output: &mut BindGroupBuilder,
    ) -> Result<(), AsBindGroupError> {
        WindBindings {
            params: self.params,
            sun: self.sun,
            phases: self.phases,
        }
        .build_bind_group(layout, device, param, force, output)
    }

    fn bind_group_layout_entries(device: &RenderDevice, force: bool) -> Vec<BindGroupLayoutEntry> {
        let mut entries = WindBindings::bind_group_layout_entries(device, force);
        for entry in &mut entries {
            if matches!(entry.binding, 101 | 103) {
                entry.visibility |= ShaderStages::MESH;
            }
        }
        entries
    }
}

impl Wind {
    pub(super) fn advance(&mut self, p: Position, seconds: f64) {
        let canopy = self.params.z > 0.5;
        let (k, freq, scale) = if canopy {
            (DVec3::new(0.31, 0.19, 0.27), [1.55, 3.45, 4.8], [1.9, 3.1])
        } else {
            (DVec3::new(0.95, 0.04, 0.72), [2.45, 5.2, 1.85], [1.7, 0.8])
        };
        // Project fixed wavevectors into the moving east/up/south frame.
        // Reduce each harmonic *after* scaling in f64. A shared modulo
        // would jump on the hour and at non-integer overtones.
        let frame = p.frame().transpose();
        let phase = |r: f64| r.rem_euclid(TAU) as f32;
        let gust = DVec3::new(0.075, 0.012, 0.048);
        let g = p.world().dot(gust) - seconds * 1.15;
        let x = p.world().dot(k);
        let now = [
            (frame * gust).as_vec3().extend(phase(g)),
            (frame * k).as_vec3().extend(phase(x + seconds * freq[0])),
            Vec4::new(
                phase(g * 2.13 + 1.4),
                phase(x * scale[0] + seconds * freq[1]),
                phase(x * scale[1] + seconds * freq[2]),
                0.,
            ),
        ];
        if self.phases[0] == Vec4::ZERO {
            self.phases[3..].copy_from_slice(&now);
        } else {
            self.phases.copy_within(..3, 3);
        }
        self.phases[..3].copy_from_slice(&now);
    }
}

impl MaterialExtension for Wind {
    fn vertex_shader() -> ShaderRef {
        "voyage/surface/foliage.wesl".into()
    }
    fn fragment_shader() -> ShaderRef {
        "voyage/surface/foliage.wesl".into()
    }
    fn prepass_vertex_shader() -> ShaderRef {
        "voyage/surface/foliage_prepass.wesl".into()
    }
    fn specialize(
        _pipeline: &MaterialExtensionPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        _layout: &MeshVertexBufferLayoutRef,
        _key: MaterialExtensionKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        descriptor.vertex.shader_defs.push("SOL_WIND".into());
        Ok(())
    }
}

pub(in crate::voyage) type Foliage = ExtendedMaterial<StandardMaterial, Wind>;

pub(super) fn canopy_material(server: &AssetServer) -> Foliage {
    Foliage {
        base: StandardMaterial {
            base_color_texture: Some(
                server.add_async(async { Ok::<_, TextureError>(canopy_mips(atlas()?)) }),
            ),
            alpha_mode: AlphaMode::Mask(0.31),
            cull_mode: None,
            double_sided: true,
            perceptual_roughness: 0.86,
            ..default()
        },
        extension: Wind {
            params: Vec4::new(0., 1., 1., 0.),
            sun: Vec4::new(0., 1., 0., 0.),
            phases: default(),
        },
    }
}

pub(super) fn meadow_material() -> Foliage {
    Foliage {
        base: StandardMaterial {
            double_sided: true,
            cull_mode: None,
            perceptual_roughness: 0.90,
            ..default()
        },
        extension: Wind {
            params: Vec4::new(0., 1., 0., 0.),
            sun: Vec4::new(0., 1., 0., 0.),
            phases: default(),
        },
    }
}

// Alpha averaging otherwise makes the cutout leaf clusters progressively
// more solid at distance. Choose a bounded threshold per atlas window,
// then remap only the translucent edge. Both shadow and colour passes use
// the same mip data. Stop before a window shrinks into its neighbour.
fn canopy_mips(source: Image) -> Image {
    let mut image = planets::mips(source, true, false);
    let width = image.width() as usize;
    let pixels = image.data.as_mut().unwrap().as_chunks_mut::<4>().0;
    for region in [LEAVES, NEEDLES, TWIG, SHOOT, leaf::BOUGH, leaf::WHORL] {
        let mut offset = 0;
        let mut target = 0.;
        for level in 0..=6 {
            let side = width >> level;
            let [l, t, r, b] = region.map(|v| (v * side as f32).round() as usize);
            let span = |y: usize| (offset + y * side + l)..(offset + y * side + r);
            let count = ((r - l) * (b - t)) as f32;
            let mut bins = [0u32; 256];
            for y in t..b {
                for texel in &pixels[span(y)] {
                    bins[usize::from(texel[3])] += 1;
                }
            }
            if level == 0 {
                target = bins[80..].iter().sum::<u32>() as f32 / count;
            } else {
                let mut solid = 0;
                let threshold = (80..=255)
                    .rev()
                    .find(|&a| {
                        solid += bins[a];
                        solid as f32 >= target * count
                    })
                    .unwrap_or(80)
                    .min(113) as i32;
                let shift = threshold - 80;
                if shift > 0 {
                    for y in t..b {
                        for texel in &mut pixels[span(y)] {
                            let alpha = i32::from(texel[3]);
                            let edge = alpha.min(255 - alpha).min(80);
                            texel[3] = (alpha - shift * edge / 80) as u8;
                        }
                    }
                }
            }
            offset += side * side;
        }
    }
    image
}

#[test]
fn coverage_filter_keeps_wood_opaque_and_stops_leaf_silhouettes_expanding() {
    let base = atlas().unwrap();
    let prior = planets::mips(base.clone(), true, false);
    let result = canopy_mips(base);
    let old = prior.data.unwrap();
    let new = result.data.unwrap();
    assert_eq!(old.len(), new.len());
    let mut changed = 0;
    for (a, b) in old.as_chunks::<4>().0.iter().zip(new.as_chunks::<4>().0) {
        assert_eq!(a[..3], b[..3]);
        assert!(b[3] <= a[3]);
        if a[3] == 255 {
            assert_eq!(b[3], 255);
        }
        changed += usize::from(a[3] >= 80 && b[3] < 80);
    }
    assert!(changed > 300);
}

fn atlas() -> Result<Image, TextureError> {
    let load = |bytes: &'static [u8], srgb| {
        Image::from_buffer(
            bytes,
            ImageType::Extension("jpg"),
            CompressedImageFormats::empty(),
            srgb,
            ImageSampler::linear(),
            RenderAssetUsages::RENDER_WORLD,
        )
    };
    let mut atlas = load(
        include_bytes!("../../../assets/voyage/surface/fir_tree_01_diff.jpg"),
        true,
    )?;
    let mask = load(
        include_bytes!("../../../assets/voyage/surface/fir_tree_01_alpha.jpg"),
        false,
    )?;
    let width = atlas.width() as usize;
    let pixels = atlas.data.as_mut().unwrap().as_chunks_mut::<4>().0;
    for (texel, coverage) in pixels
        .iter_mut()
        .zip(mask.data.as_ref().unwrap().as_chunks::<4>().0)
    {
        texel[3] = coverage[0];
    }
    leaf::crown(pixels, width);
    // Swept, staggered ribs break up the flanks of the evergreen
    // proxy. Keep pigment under cutouts for the lower mip levels.
    let [left, top, right, bottom] = NEEDLES.map(|x| (x * width as f32) as usize);
    for y in top..bottom {
        for x in left..right {
            let u = 2. * (x - left) as f64 / (right - left) as f64 - 1.;
            let v = 2. * (y - top) as f64 / (bottom - top) as f64 - 1.;
            let p = DVec3::new(u, 0.52 * v, 13.);
            let mass = noise(p * 5.);
            let tips = noise(p * 21.);
            let spray = noise(p * 66.);
            let grain = hash(IVec3::new(x as i32, y as i32, 303)) as f64 / u32::MAX as f64 - 0.5;
            let whorl = v * 46. + 1.73 * (v * 9.37 + u * 1.49).sin();
            let rib = (whorl + (10. + mass * 3.) * u.abs() + 2.1 * tips + mass * 2.).sin();
            let edge = 0.55 - 1.12 * u.abs() / (0.56 * (1. - v)).max(0.12) + 0.46 * rib
                - 0.88 * ((-v - 0.71) * 3.5).max(0.);
            let coverage =
                (edge + 0.27 * mass + 0.32 * tips + 0.43 * spray + 0.37 * grain) * 5. + 0.27;
            let value =
                (0.84 + 0.15 * rib + 0.32 * mass + 0.34 * tips + 0.36 * spray + 0.53 * grain)
                    .max(0.23);
            pixels[y * width + x] = [
                (86. * value) as u8,
                (101. * value) as u8,
                (60. * value) as u8,
                (255. * coverage.clamp(0., 1.)) as u8,
            ];
        }
    }
    // Narrow longitudinal furrows follow the trunk. Preserve the
    // scanned colour and leave the wood opaque in every mip level.
    let [left, top, right, bottom] = BARK.map(|x| (x * width as f32) as usize);
    for y in top..=bottom {
        for x in left..=right {
            let point = DVec3::new(x as f64, y as f64, 24.);
            let knot = noise(point * DVec3::new(0.082, 0.059, 1.));
            let run = DVec3::new(x as f64 * 0.29 + 0.89 * knot, y as f64 * 0.031, 55.);
            let furrow = noise(run).abs();
            let factor = 0.61 + 0.47 * smooth((furrow * 4.6) as f32) + 0.27 * knot as f32;
            let texel = &mut pixels[y * width + x];
            // Broken plates and pale patches of lichen across
            // the furrows, dark moss at the root flare.
            let h = (bottom - y) as f32 / (bottom - top) as f32;
            let grain = noise(point * DVec3::new(0.49, 0.16, 1.)) as f32;
            let patch = noise(point * DVec3::new(0.17, 0.047, 1.)) as f32 + 0.28 * grain;
            let moss = smooth((0.17 + 0.14 * patch - h) * 12.);
            let lichen = smooth((patch - 0.29) * 4.) * 0.57;
            let [r, g, b, _] = *texel;
            let pigment = Vec3::new(r as f32, g as f32, b as f32)
                .lerp(Vec3::new(138., 141., 114.), lichen)
                .lerp(Vec3::new(59., 66., 33.), moss * 0.85)
                * (factor + 0.27 * grain - 0.12 * moss);
            texel[..3].copy_from_slice(&pigment.to_array().map(|c| c as u8));
            texel[3] = 255;
        }
    }
    leaf::paint(pixels, width);
    Ok(atlas)
}
const LEAVES: [f32; 4] = [0.156, 0.012, 0.391, 0.367];
const NEEDLES: [f32; 4] = [0.394, 0.012, 0.625, 0.367];

// Atlas windows exclude the transparent gutters and neighbouring branches.
// The timber strip at the far left is opaque in the same alpha atlas.
const TWIG: [f32; 4] = [0.304, 0.398, 0.648, 0.782];
const SHOOT: [f32; 4] = [0.647, 0.030, 0.949, 0.371];
const BARK: [f32; 4] = [0.050, 0.009, 0.104, 0.785];

fn quad(batch: &mut Batch, points: [Vec3; 4], tint: Vec3, [u, v, r, b]: [f32; 4]) {
    let start = batch.positions.len() as u32;
    for (i, (point, uv)) in points
        .into_iter()
        .zip([
            Vec2::new(u, b),
            Vec2::new(r, b),
            Vec2::new(r, v),
            Vec2::new(u, v),
        ])
        .enumerate()
    {
        let light = if i < 2 { 0.58 } else { 1.12 };
        batch.vertex(point, (tint * light).extend(1.).to_array(), uv);
    }
    batch
        .idx
        .extend([start, start + 1, start + 2, start, start + 2, start + 3]);
}

// Folded shoots share the two vertices along the crease. Their normals,
// atlas coordinates and wind weights stay continuous across both halves.
fn fold(
    batch: &mut Batch,
    points: [(Vec3, f32, f32, f32, f32); 6],
    tint: Vec3,
    [u, v, r, b]: [f32; 4],
) {
    let first = batch.positions.len() as u32;
    for (at, x, y, light, flex) in points {
        batch.vertex(
            at,
            (tint * light).extend(flex).to_array(),
            Vec2::new(u.lerp(r, x), v.lerp(b, y)),
        );
    }
    batch
        .idx
        .extend([0, 1, 2, 0, 2, 3, 3, 2, 4, 3, 4, 5].map(|i| first + i));
}

fn radial(angle: f32) -> Vec3 {
    let (s, c) = angle.sin_cos();
    Vec3::new(c, 0., -s)
}

#[derive(Default)]
struct Grove {
    solid: Batch,
    overstory: Batch,
    sprays: Batch,
}

impl Grove {
    fn triangles(&self) -> usize {
        (self.solid.idx.len() + self.sprays.idx.len() + self.overstory.idx.len()) / 3
    }

    fn shrub(
        &mut self,
        root: Vec3,
        size: f32,
        distance: f32,
        dry: f32,
        rnd: &mut impl FnMut() -> f32,
    ) {
        let first = self.sprays.positions.len();
        let habit = rnd();
        let fern = habit < 0.41 * (1. - dry);
        let upright = habit > 0.69;
        let hue = Vec3::new(0.68, 0.89, 0.52)
            .lerp(Vec3::new(1.47, 1.08, 0.72), (dry + 0.28 * rnd()).min(1.))
            * (0.72 + 0.54 * rnd());
        let phase = rnd() * std::f32::consts::TAU;
        let width = if upright { 0.57 } else { 1. };
        let height = if upright { 1.68 } else { 1. };
        let center = root + Vec3::Y * size * 0.37 * height;
        let foot = root - Vec3::Y * size * 0.056;
        if fern {
            // Exchange the twelve triangles of the woody core for three
            // arched fronds with a shared, buried socket. Each midrib
            // climbs steeply from the foot then tips over under gravity.
            for k in 0..3 {
                let dir = radial(phase + k as f32 * 2.0944);
                let scale = size * (0.86 + 0.25 * rnd());
                let side = dir.cross(Vec3::Y) * scale * 0.41;
                let knee = foot + (dir * 0.37 + Vec3::Y * 0.85) * scale;
                let tip = knee + (dir * 0.58 + Vec3::Y * (rnd() - 0.54) * 0.52) * scale;
                fold(
                    &mut self.sprays,
                    [
                        (foot - side, 0., 1., 0.46, 0.),
                        (foot + side, 1., 1., 0.46, 0.),
                        (knee + side, 1., 0.46, 1.11, 0.),
                        (knee - side, 0., 0.46, 1.11, 0.),
                        (tip + side, 1., 0., 1.34, 0.),
                        (tip - side, 0., 0., 1.34, 0.),
                    ],
                    hue,
                    leaf::SPRIG,
                );
            }
        } else {
            trees::lobe(
                &mut self.sprays,
                center,
                Vec3::new(0.96 * width, 0.70 * height, 0.82 * width) * size,
                hue,
                0.24,
                (rnd() * u32::MAX as f32) as u32,
                false,
                false,
            );
        }
        for k in 0..7 {
            // First two sprays follow the whole shrub's outer fade.
            // Fold smaller shoots back into the same bush one at a time.
            let detail = if k < 2 {
                1.
            } else {
                smooth((104. - 5. * k as f32 - distance) / 27.)
            };
            if detail <= 0. {
                break;
            }
            let size = size * detail;
            let dir = radial(phase + 0.71 + k as f32 * 2.39996);
            let tilt = (rnd() - 0.5) * 0.49;
            let side = (dir.cross(Vec3::Y) * 0.53 + Vec3::Y * tilt) * size * width;
            let a = if fern {
                foot
            } else {
                center + dir * size * 0.16 * width
            };
            let rise = if fern {
                0.23 + 0.41 * rnd()
            } else {
                (0.08 + 0.71 * rnd()) * height
            };
            let reach = if fern {
                0.79 + 0.56 * rnd()
            } else {
                width * (0.45 + rnd() * 0.57)
            };
            let b = a + (dir * reach + Vec3::Y * rise) * size;
            quad(
                &mut self.sprays,
                [a - side, a + side, b + side, b - side],
                hue * (1.02 + 0.37 * rnd()),
                if k % 2 == 0 {
                    leaf::SPRIG
                } else {
                    leaf::MIRROR
                },
            );
        }
        // Temporary wind weights. Keep the foot planted and limit the
        // travel of short shrubs, including ones fading into the ground.
        // The vertex shader squares flex to get the lateral deflection.
        let tip = size.min(1.).sqrt();
        let inv_size = size.recip();
        for (p, color) in self.sprays.positions[first..]
            .iter()
            .zip(&mut self.sprays.colors[first..])
        {
            color[3] = tip * smooth((p[1] - root.y) * inv_size - 0.12);
        }
    }
}

// Interpolate the actual tessellated surface, including its local curvature.
// Avoid cliff faces and wet sand even when a distant radial cell is coarse.
fn soil(ground: &Batch, q: Vec2, probe: f32) -> Option<(f32, f32)> {
    let y = grid::plant_contact(ground, q)?;
    if !(2.4..3200.).contains(&y) {
        return None;
    }
    let dx = contact(ground, q + Vec2::X * probe)? - y;
    let dz = contact(ground, q + Vec2::Y * probe)? - y;
    let margin = (0.69 * probe).powi(2) - (dx * dx + dz * dz);
    // Shrink shoots on steep slopes before the cliff cutoff. The
    // triangle gradient changes slightly as the fine grid retreats.
    (margin > 0.).then(|| (y, smooth(margin / (0.13 * probe * probe))))
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

// Combined vegetation budget. A dry grassland can hand unused tree
// capacity to the meadow; grass never displaces the distant forest.
const MAX_TRIANGLES: usize = 362_000;

/// Integral site count per parallel. Rows advance along latitude, not the
/// local east axis, which can rotate during flight. Visit concentric rings
/// from the observer outwards, so a full budget never clips one entire side.
pub(super) fn plots(
    p: Position,
    cell: f64,
    reach: f32,
    layer: i32,
    mut emit: impl FnMut(DVec3, Vec2, f32, u32) -> bool,
) {
    let radius = p.radius();
    let (lat, lon) = lat_lon(p.up);
    let local = p.frame().transpose();
    let row = (lat.to_radians() * radius / cell).floor() as i32;
    let r = (f64::from(reach) / cell).ceil() as i32 + 1;
    for ring in 0..=r {
        for z in row - ring..=row + ring {
            let latitude = z as f64 * cell / radius;
            let count = (TAU * radius * latitude.cos() / cell).round().max(1.) as i32;
            let col = (lon / 360. * f64::from(count)).floor() as i32;
            let stride = if (z - row).abs() == ring { 1 } else { 2 * ring };
            for x in (col - ring..=col + ring).step_by(stride as usize) {
                let x = x.rem_euclid(count);
                let seed = hash(IVec3::new(x, z, layer));
                let jitter =
                    |salt| 0.065 + 0.87 * f64::from(scramble(seed ^ salt)) / f64::from(u32::MAX);
                let (s, c) = (latitude + jitter(341) * cell / radius).sin_cos();
                let (v, u) = ((x as f64 + jitter(719)) * TAU / f64::from(count)).sin_cos();
                let n = DVec3::new(c * u, s, -c * v);
                let q = (local * ((n - p.up) * radius)).as_vec3().xz();
                if q.length_squared() < reach * reach && !emit(n, q, q.length(), seed) {
                    return;
                }
            }
        }
    }
}

fn fate(mut seed: u32) -> impl FnMut() -> f32 {
    move || {
        seed = scramble(seed.wrapping_add(47));
        (seed >> 8) as f32 / 16_777_216.
    }
}

fn trees(p: Position, site: &Pads, ground: &Batch) -> Vec<Tree> {
    let radius = p.radius();
    let mut trees = Vec::with_capacity(12_000);
    // Both cohorts persist down to the trunk. In particular there is no
    // inverse distance test replacing old-growth trees with another seed set.
    for (dominant, pitch, reach, layer) in [(true, 23.8, 2330., 3), (false, 7.25, 570., 2)] {
        plots(p, pitch, reach, layer, |n, q, d, seed| {
            // Cull outside the tree's own range before sampling the
            // height field at its roots and two slope probes.
            if Tree::priority(seed, d, dominant) >= 1. || site.distance(n) < 52. {
                return true;
            }
            let mut rnd = fate(seed);
            let (lat, lon) = lat_lon(n);
            let climate = Climate::at(lat, lon);
            let world = n * radius;
            // A coarse mesh can report a very different gradient from a
            // close one. Evaluate eligibility against the fixed terrain,
            // reserving the current triangles solely for root contact.
            let density = climate.density(world);
            let rank = rnd();
            if rank >= density {
                return true;
            }
            let sample = geology::sample(2, n);
            let level = sample.land;
            let dry = climate.aridity(world, level as f32);
            let line = geology::snowline(n.y.abs(), lat, lon);
            let snow = geology::snow_cover(level, line);
            // Follow both parts of the surface ramp: settled snow and
            // the added weight of exposed ice on a glacier tongue.
            let frozen = snow.max(2.1 * sample.ice) + sample.ice;
            let soil = 1. - smooth((frozen - 0.08) / 0.36);
            // Flood deposits and dry river beds are also gaps in the overstory.
            let bank = 1. - smooth((sample.alluvium().x - 0.56) / 0.34);
            let growth = density * climate.suitability(dry, level as f32) * soil * bank;
            if rank >= growth {
                return true;
            }
            let east = nav::east(n);
            let rise = |axis: DVec3| surface(2, (world + axis * 3.).normalize()).1 - level;
            if rise(east).powi(2) + rise(east.cross(n)).powi(2) > (3.0_f64 * 0.73).powi(2) {
                return true;
            }
            let q = q * (1. + (level / radius) as f32);
            let Some(surface) = contact(ground, q) else {
                return true;
            };
            if surface <= 0. {
                return true;
            }
            let kind = climate.species(level as f32, dry, rnd());
            let root = Vec3::new(q.x, surface, q.y);
            trees.push(Tree::new(root, seed, kind, growth, d, dominant));
            true
        });
    }
    trees
}

// The canopy atlas is 1024 texels wide. Its U coordinate has six bits
// of sub-texel precision. Reserve three for flex, decoded per vertex
// before interpolation by every pass. Bark lives in the rigid strip.
fn canopy_uv([u, v]: [f32; 2], flex: f32) -> [u16; 2] {
    let [x, y] = [u, v].map(|c| (c * 65535. + 0.5) as u16);
    let weight = if u < 0.13 {
        0
    } else {
        (flex.clamp(0., 1.) * 7. + 0.5) as u16
    };
    [(x & !7) | weight, y]
}

// The wind and depth passes share one vertex layout. Positions retain
// full precision. Both materials use geometric normals without a tangent
// map. Normalized integer attributes unpack directly in vertex fetch.
fn foliage(batch: Batch, meadow: bool) -> Option<Mesh> {
    if batch.positions.is_empty() {
        return None;
    }
    let mut normals = vec![Vec3::ZERO; batch.positions.len()];
    for tri in batch.idx.as_chunks::<3>().0 {
        let [a, b, c] = tri.map(|i| Vec3::from_array(batch.positions[i as usize]));
        let area = (b - a).cross(c - a);
        for &i in tri {
            normals[i as usize] += area;
        }
    }
    // Snorm8x4 supplies xyz to the vec3 input. Its fourth byte is padding.
    let normals = VertexAttributeValues::Snorm8x4(
        normals
            .into_iter()
            .map(|v| {
                (v.normalize_or(Vec3::Y) * 127.)
                    .extend(0.)
                    .to_array()
                    .map(|c| c.round() as i8)
            })
            .collect(),
    );
    let mut pigments = batch.colors;
    let uv = VertexAttributeValues::Unorm16x2(if meadow {
        batch
            .uv
            .into_iter()
            .map(|v| v.map(|c| (c * 65535. + 0.5) as u16))
            .collect()
    } else {
        batch
            .uv
            .into_iter()
            .zip(&mut pigments)
            .map(|(uv, color)| {
                // Only the atlas masks the silhouette, including in shadows.
                let flex = std::mem::replace(&mut color[3], 1.);
                canopy_uv(uv, flex)
            })
            .collect()
    });
    // Crown lighting can exceed one. Meadow pigments stay within [0, 1].
    let colors = if meadow {
        VertexAttributeValues::Unorm8x4(
            pigments
                .into_iter()
                .map(|v| v.map(|c| (c * 255. + 0.5) as u8))
                .collect(),
        )
    } else {
        VertexAttributeValues::Float32x4(pigments)
    };
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, batch.positions)
    .with_inserted_indices(Indices::U32(batch.idx));
    for (mut attr, data) in [
        (Mesh::ATTRIBUTE_NORMAL, normals),
        (Mesh::ATTRIBUTE_UV_0, uv),
        (Mesh::ATTRIBUTE_COLOR, colors),
    ] {
        attr.format = (&data).into();
        mesh.insert_attribute(attr, data);
    }
    mesh.compress_indices();
    Some(mesh)
}

pub(super) fn grow(
    p: Position,
    ground: &Batch,
    plan: Plan,
) -> (Option<Mesh>, Option<Mesh>, Option<Mesh>) {
    if p.body != 2 || p.up.y.abs() > 0.95 || plan.band == 0 {
        return (None, None, None);
    }
    let level = surface(2, p.up).1;
    if !(-1400.0..4400.).contains(&level) {
        return (None, None, None);
    }
    let (lat, lon) = lat_lon(p.up);
    let climate = Climate::at(lat, lon);
    let radius = p.radius();
    let mut grove = Grove::default();
    let site = &plan.pads;
    let layer = if plan.band == 1 {
        trees::Layer::Aerial
    } else if plan.understory {
        trees::Layer::Full
    } else {
        trees::Layer::Canopy
    };
    trees::forest(trees(p, site, ground), &mut grove, 225_000, layer, ground);
    if !plan.understory {
        return (None, foliage(grove.overstory, false), None);
    }

    // Understorey tapers continuously toward its edge. Give the lowest
    // branches room and keep the ramp, landing feet and airlock clear.
    let shrub_limit = grove.triangles() + 23_000;
    plots(p, 3.55, 135., 1, |n, q, d, seed| {
        if grove.triangles() + 26 > shrub_limit {
            return false;
        }
        let mut rnd = fate(seed);
        if site.distance(n) < 49. {
            return true;
        }
        let world = n * radius;
        let Some((y, _)) = soil(ground, q, 0.6) else {
            return true;
        };
        let dry = climate.aridity(world, y);
        let chance =
            (0.10 + 0.14 * climate.canopy(world, y, dry) + 0.18 * dry) * climate.scrub(y, dry);
        if rnd() < chance {
            let reach = 85. + 50. * rnd();
            let size = (0.31 + 1.17 * rnd().powi(2)) * smooth((reach - d) / 48.);
            if size > 0.07 {
                grove.shrub(Vec3::new(q.x, y, q.y), size, d, dry, &mut rnd);
            }
        }
        true
    });

    if p.altitude - level < 185. {
        meadow::grow(p, site, ground, climate, &mut grove);
    }
    debug_assert!(grove.triangles() <= MAX_TRIANGLES);
    (
        foliage(grove.solid, true),
        foliage(grove.overstory, false),
        foliage(grove.sprays, false),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wind_is_stationary_on_the_planet_during_motion_and_across_the_hour() {
        let mut p = sites::orbit(2, sites::CORSICA);
        p.altitude = height(2, p.up);
        let fixed = p.world();
        let at = 1_800_000_000.;
        let mut wind = meadow_material().extension;
        for canopy in [0., 1.] {
            wind.params.z = canopy;
            let sample = |p: Position, v: Vec4| {
                let q = p.offset(fixed).as_vec3();
                (v.truncate().dot(q) + v.w).sin()
            };
            wind.advance(p, at - 0.0001);
            let old = wind.phases;
            let mut moved = p;
            moved.advance(DVec3::new(51., 7., -32.));
            wind.advance(moved, at + 0.0001);
            assert_eq!(wind.phases[3..], old[..3]);
            for (i, &phase) in old.iter().take(2).enumerate() {
                assert!((sample(moved, wind.phases[i]) - sample(p, phase)).abs() < 0.0006);
            }
        }
    }

    #[test]
    fn canopy_flex_round_trips_before_interpolation() {
        // Both vertex fetch and unpack2x16unorm pass normalized floats
        // to the shared wind stage. Check all eight codes in every bin.
        for x in 0..=u16::MAX {
            let u = f32::from(x) / 65535.;
            let code = 7 - (x & 7);
            let [packed, v] = canopy_uv([u, 0.5], f32::from(code) / 7.);
            assert!(x.abs_diff(packed) <= 7);
            assert_eq!(v, 32768);
            let fetched = f32::from(packed) / 65535.;
            let decoded = (fetched * 65535. + 0.5) as u16 & 7;
            assert_eq!(decoded, if u < 0.13 { 0 } else { code });
        }
    }

    #[test]
    fn shrubs_anchor_their_roots_without_changing_the_alpha_mask() {
        let mut grove = Grove::default();
        let root = Vec3::Y * 328.;
        grove.shrub(root, 0.25, 1., 0.5, &mut fate(7));
        let mesh = foliage(grove.sprays, false).unwrap();
        let Some(VertexAttributeValues::Unorm16x2(uv)) = mesh.attribute(Mesh::ATTRIBUTE_UV_0)
        else {
            panic!("missing packed canopy UVs");
        };
        let Some(VertexAttributeValues::Float32x3(positions)) =
            mesh.attribute(Mesh::ATTRIBUTE_POSITION)
        else {
            panic!("missing shrub positions");
        };
        let Some(VertexAttributeValues::Float32x4(colors)) = mesh.attribute(Mesh::ATTRIBUTE_COLOR)
        else {
            panic!("missing shrub pigments");
        };
        assert!(colors.iter().all(|c| c[3] == 1.));
        assert!(positions.iter().any(|p| p[1] <= root.y));
        assert!(uv.iter().any(|p| p[0] & 7 >= 3));
        for (p, st) in positions.iter().zip(uv) {
            let weight = st[0] & 7;
            assert!(weight <= 4);
            if p[1] <= root.y {
                assert_eq!(weight, 0);
            }
        }
    }

    #[test]
    fn understory_habits_retain_their_base_and_budget_while_thinning() {
        for seed in 0..128 {
            let mut prev = 26;
            for distance in [0., 44., 68., 83., 96., 112., 135.] {
                let mut grove = Grove::default();
                grove.shrub(Vec3::ZERO, 1., distance, 0.21, &mut fate(seed));
                let n = grove.triangles();
                assert!((16..=prev).contains(&n));
                prev = n;
                let mesh = grove.sprays;
                assert!(mesh.positions.iter().any(|p| p[1] <= 0.));
                assert!(
                    mesh.idx
                        .iter()
                        .all(|&i| (i as usize) < mesh.positions.len())
                );
                for (p, c) in mesh.positions.iter().zip(&mesh.colors) {
                    if p[1] <= 0. {
                        assert_eq!(c[3], 0.);
                    }
                }
            }
        }
    }

    #[test]
    fn packed_meadow_keeps_the_wind_and_normal_channels() {
        let mut batch = Batch::default();
        for (p, flex) in [(Vec3::ZERO, 0.), (Vec3::X, 0.), (Vec3::Y, 1.)] {
            batch.vertex(p, [0.5, 0.25, 0., 1.], Vec2::new(flex, 0.5));
        }
        batch.idx.extend([0, 1, 2]);
        let mesh = foliage(batch, true).unwrap();
        let layout = mesh.get_mesh_vertex_buffer_layout(&mut Default::default());
        assert_eq!(layout.0.layout().array_stride, 24);
        assert!(!layout.0.contains(Mesh::ATTRIBUTE_TANGENT));
        let Some(VertexAttributeValues::Unorm16x2(uv)) = mesh.attribute(Mesh::ATTRIBUTE_UV_0)
        else {
            panic!("missing wind data");
        };
        assert_eq!(uv, &[[0, 32768], [0, 32768], [65535, 32768]]);
        let Some(VertexAttributeValues::Snorm8x4(normals)) = mesh.attribute(Mesh::ATTRIBUTE_NORMAL)
        else {
            panic!("missing foliage normals");
        };
        assert_eq!(normals, &[[0, 0, 127, 0]; 3]);
    }

    #[test]
    fn plots_repeat_across_the_date_line() {
        let sample = |lon| {
            let mut p = Position::anchor(2);
            p.up = nav::normal(35., lon);
            p.east = nav::east(p.up);
            let mut sites = Vec::new();
            plots(p, 3., 32., 1, |n, _, _, seed| {
                sites.push((seed, n));
                true
            });
            sites.sort_by_key(|&(seed, _)| seed);
            sites
        };
        let west = sample(-180.);
        assert!(west.len() > 200);
        assert_eq!(west, sample(180.));
    }

    #[test]
    fn shore_and_cliff_do_not_grow_trees() {
        let mut ground = super::super::grid::plane();
        for (h, slope, allowed) in [(1.2, 0., false), (23., 0.9, false), (12., 0.3, true)] {
            for v in &mut ground.positions {
                v[1] = h + slope * v[0];
            }
            assert_eq!(soil(&ground, Vec2::new(2., 8.), 2.).is_some(), allowed);
        }
    }
}
