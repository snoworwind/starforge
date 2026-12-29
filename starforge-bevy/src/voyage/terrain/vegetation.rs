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
    // At level six the bark strip is already a single texel across.
    // Lower levels blend its opaque pigment with adjacent leaf masks.
    // Stop at the last level with independently calibrated coverage.
    image.sampler.get_or_init_descriptor().lod_max_clamp = 6.;
    let width = image.width() as usize;
    let pixels = image.data.as_mut().unwrap().as_chunks_mut::<4>().0;
    leaf::filter_edges(pixels, width);
    for region in [
        LEAVES,
        NEEDLES,
        TWIG,
        SHOOT,
        leaf::BOUGH,
        leaf::WHORL,
        leaf::LAUREL,
        leaf::SPRIG,
        leaf::OAK,
        leaf::FERN,
    ] {
        // When a glossy sprig covers only a dozen pixels, its broad
        // translucent margins otherwise merge into a nearly solid slab.
        // Leave both opaque veins and completely clear gutters unchanged.
        let cap = if region == leaf::LAUREL || region == leaf::WHORL {
            136
        } else {
            113
        };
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
                // Match area while enough independent samples remain.
                // On tiny windows keep the conservative cap so a single
                // unusual texel cannot strip the crown of side branches.
                let cap = if count >= 30. && region != LEAVES && region != NEEDLES {
                    148
                } else {
                    cap
                };
                let mut solid = 0;
                let threshold = (80..=255)
                    .rev()
                    .find(|&a| {
                        solid += bins[a];
                        solid as f32 >= target * count
                    })
                    .unwrap_or(80)
                    .min(cap) as i32;
                let shift = threshold - 80;
                if shift > 0 {
                    // At the intermediate distances a stem is one
                    // texel across. Preserve its filtered coverage at
                    // the soil line and at a shoot's folded joint.
                    // Never grow alpha beyond the original mip.
                    let joint = if region == leaf::SPRIG {
                        0.52
                    } else if region == leaf::FERN {
                        0.46
                    } else {
                        0.424
                    };
                    let stem = (2..=4).contains(&level)
                        && [
                            leaf::SPRIG,
                            leaf::FERN,
                            leaf::LAUREL,
                            leaf::OAK,
                            TWIG,
                            SHOOT,
                        ]
                        .contains(&region);
                    let x0 = ((region[0] + region[2]) * 0.5 * side as f32 - 0.5) as usize;
                    let y0 = (region[1].lerp(region[3], joint) * side as f32 - 0.5) as usize;
                    let socket = b - (b - t).div_ceil(8);
                    for y in t..b {
                        let keep = stem && (y >= socket || y == y0 || y == y0 + 1);
                        for (x, texel) in (l..r).zip(&mut pixels[span(y)]) {
                            if keep && (x0..=x0 + 1).contains(&x) {
                                continue;
                            }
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
    let mut result = canopy_mips(base);
    assert_eq!(result.sampler.get_or_init_descriptor().lod_max_clamp, 6.);
    let old = prior.data.unwrap();
    let new = result.data.unwrap();
    assert_eq!(old.len(), new.len());
    let mut changed = 0;
    let mut corrected = 0;
    for (i, (a, b)) in old
        .as_chunks::<4>()
        .0
        .iter()
        .zip(new.as_chunks::<4>().0)
        .enumerate()
    {
        if i < 1024 * 1024 || matches!(a[3], 0 | 255) {
            assert_eq!(a[..3], b[..3]);
        }
        corrected += usize::from(a[..3] != b[..3]);
        assert!(b[3] <= a[3]);
        if a[3] == 255 {
            assert_eq!(b[3], 255);
        }
        changed += usize::from(a[3] >= 80 && b[3] < 80);
    }
    assert!(changed > 300 && corrected > 300);
    // Test the same packed UVs, centre-bin restoration and bilinear
    // taps as the colour and shadow passes. The middle shoot is on the
    // edge between the two shoulders, after UV quantization.
    let decode =
        |uv| Vec2::from_array(canopy_uv(uv, 0.77).map(|w| (f32::from(w & !7) + 3.5) / 65535.));
    let check = |point: Vec2| {
        let mut first = 0;
        for level in 0..=3 {
            let side = 1024usize >> level;
            let Vec2 { x: u, y: v } = point * side as f32 - Vec2::splat(0.5);
            let alpha = |x: usize, y: usize| f32::from(new[(first + y * side + x) * 4 + 3]);
            let row = |y| alpha(u as usize, y).lerp(alpha(u as usize + 1, y), u.fract());
            let coverage = row(v as usize).lerp(row(v as usize + 1), v.fract());
            assert!(
                coverage >= 80.,
                "level {level}: socket at {u}, {v} has alpha {coverage}"
            );
            first += side * side;
        }
    };
    for [l, t, r, b] in [
        leaf::SPRIG,
        leaf::LAUREL,
        leaf::FERN,
        leaf::OAK,
        TWIG,
        SHOOT,
    ] {
        let bottom = leaf::socket_v(t, b);
        check(decode([l.lerp(r, 0.5), bottom]));
        check(decode([l, bottom]).lerp(decode([r, bottom]), 0.5));
    }
    for needle in [true, false] {
        let [l, t, r, b] = if needle { leaf::WHORL } else { leaf::BOUGH };
        let [a, c] = leaf::shoulders(needle).map(|[s, y]| {
            if needle {
                decode([r.lerp(l, y), t.lerp(b, s)])
            } else {
                decode([l.lerp(r, s), t.lerp(b, y)])
            }
        });
        check(a);
        check(c);
        check(a.lerp(c, 0.5));
    }
    // Terminal sprays still span dozens of pixels through mip 3.
    // Hold their projected area to one percentage point in that range.
    for rect in [
        leaf::WHORL,
        leaf::LAUREL,
        leaf::BOUGH,
        leaf::SPRIG,
        leaf::FERN,
        leaf::OAK,
        TWIG,
        SHOOT,
    ] {
        let mut start = 0;
        let mut reference = 0.;
        for level in 0..=3 {
            let side = 1024usize >> level;
            let [l, t, r, b] = rect.map(|q| (q * side as f32).round() as usize);
            let mut kept = 0;
            for y in t..b {
                let row = &new[(start + y * side + l) * 4..(start + y * side + r) * 4];
                kept += row.chunks_exact(4).filter(|p| p[3] >= 80).count();
            }
            let area = kept as f32 / ((r - l) * (b - t)) as f32;
            if level == 0 {
                reference = area;
            } else {
                assert!(
                    (area - reference).abs() < 0.01,
                    "level {level}: {area} vs {reference}"
                );
            }
            start += side * side;
        }
    }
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
    leaf::fir(pixels, width);
    leaf::gutter(pixels, width, NEEDLES);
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
            // Scars interrupt the long grain. Bake a sunken heart, raised
            // callus and outer growth rings into the existing atlas once.
            let u = (x - left) as f32 / (right - left) as f32;
            let mut wound = 0.;
            let mut rim = 0.;
            for (cx, cy, width, height) in [
                (0.26, 0.21, 0.079, 0.018),
                (0.77, 0.34, 0.102, 0.024),
                (0.49, 0.61, 0.087, 0.020),
                (0.18, 0.77, 0.066, 0.016),
            ] {
                let dy = (h - cy) / height;
                if dy.abs() < 1.6 {
                    let dx = (u - cx) / width + 0.21 * dy;
                    let dist = dx.hypot(dy) + 0.11 * grain;
                    wound += 1. - smooth((dist - 0.26) / 0.58);
                    rim += (1. - smooth((dist - 0.88).abs() / 0.59))
                        * (0.18 + 0.14 * (dist * 14.).cos() - 0.07 * dy);
                }
            }
            let [r, g, b, _] = *texel;
            let pigment = Vec3::new(r as f32, g as f32, b as f32)
                .lerp(Vec3::new(138., 141., 114.), lichen)
                .lerp(Vec3::new(59., 66., 33.), moss * 0.85)
                .lerp(Vec3::new(51., 31., 22.), wound)
                * (factor + 0.27 * grain - 0.12 * moss + rim);
            texel[..3].copy_from_slice(&pigment.to_array().map(|c| c as u8));
            texel[3] = 255;
        }
    }
    wrap_bark(pixels, width);
    leaf::paint(pixels, width);
    Ok(atlas)
}
const LEAVES: [f32; 4] = [0.156, 0.012, 0.391, 0.367];
const NEEDLES: [f32; 4] = [0.394, 0.012, 0.625, 0.367];

// Atlas windows exclude the transparent gutters and neighbouring branches.
// The timber strip at the far left is opaque in the same alpha atlas.
const TWIG: [f32; 4] = [0.304, 0.398, 0.648, 0.782];
const SHOOT: [f32; 4] = [0.647, 0.030, 0.949, 0.371];
// Both boundaries are between texels and align through mip 4. Keep
// the period and the fragment shader's cylindrical relief in phase.
const BARK: [f32; 4] = [48. / 1024., 0.009, 112. / 1024., 0.785];

fn wrap_bark(texels: &mut [[u8; 4]], width: usize) {
    let [left, top, right, bottom] = BARK.map(|x| (x * width as f32) as usize);
    let border = (right - left) / 4;
    for y in top..=bottom {
        let row = &mut texels[y * width..(y + 1) * width];
        // Ease both sides toward their common pigment in linear light.
        // Copy the opposite rim to the gutter for bilinear and trilinear taps.
        for i in 0..border {
            let l = left + i;
            let r = right - 1 - i;
            let weight = 0.5 * (1. - smooth(i as f32 / 7.));
            for c in 0..3 {
                let a = f32::from(row[l][c]).powi(2);
                let b = f32::from(row[r][c]).powi(2);
                row[l][c] = a.lerp(b, weight).sqrt().round() as u8;
                row[r][c] = b.lerp(a, weight).sqrt().round() as u8;
            }
            row[left - i - 1] = row[r];
            row[right + i] = row[l];
        }
    }
    // Prevent transparency or unrelated foliage from entering the exposed
    // cut ends of a trunk when the sampler chooses a coarser mip.
    for y in top.saturating_sub(border)..=bottom + border {
        if !(top..=bottom).contains(&y) {
            let row = y.clamp(top, bottom) * width;
            texels.copy_within(
                row + left - border..row + right + border,
                y * width + left - border,
            );
        }
    }
}

#[test]
fn bark_seams_have_matching_bilinear_neighbours_through_five_levels() {
    let image = canopy_mips(atlas().unwrap());
    let pixels = image.data.as_ref().unwrap().as_chunks::<4>().0;
    let mut start = 0;
    for level in 0..=4 {
        let side = 1024 >> level;
        let left = 48 >> level;
        let right = 112 >> level;
        for y in (32 >> level)..(800 >> level) {
            let row = &pixels[start + y * side..][..side];
            assert_eq!(row[left - 1], row[right - 1]);
            assert_eq!(row[left], row[right]);
            assert_eq!(row[left][3], 255);
        }
        start += side * side;
    }
}

// Arch a lateral shoot around the midpoint of its rolled diagonal.
// Splitting both faces in half keeps their area weights equal at the
// two shared corners as it straightens. The same positions, pigment,
// wind displacement and normal then survive removal of the centre.
fn quad(
    batch: &mut Batch,
    points: [Vec3; 4],
    tint: Vec3,
    [u, v, r, b]: [f32; 4],
    bend: Option<f32>,
    joint: f32,
    flex: impl Fn(Vec3) -> f32,
) {
    let start = batch.positions.len() as u32;
    let b = leaf::socket_v(v, b);
    let texels = [
        Vec2::new(u, b),
        Vec2::new(r, b),
        Vec2::new(r, v),
        Vec2::new(u, v),
    ];
    let weights = [joint, joint, flex(points[2]), flex(points[3])];
    for (i, (point, uv)) in points.into_iter().zip(texels).enumerate() {
        let light = if i < 2 { 0.58 } else { 1.12 };
        batch.vertex(point, (tint * light).extend(weights[i]).to_array(), uv);
    }
    let Some(bend) = bend else {
        batch.idx.extend([0, 1, 2, 0, 2, 3].map(|i| start + i));
        return;
    };
    let reach = points[0].distance(points[2]);
    let p = (points[0] + points[2]) * 0.5 + Vec3::Y * (reach * 0.15 * bend);
    let uv = (texels[0] + texels[2]) * 0.5;
    let color = tint * 0.85f32.lerp(1.09, bend);
    // Wind displacement is proportional to squared flex.
    let mid = (0.5 * (weights[0].powi(2) + weights[2].powi(2))).sqrt();
    batch.vertex(p, color.extend(mid.lerp(flex(p), bend)).to_array(), uv);
    batch
        .idx
        .extend([0, 1, 4, 1, 2, 4, 2, 3, 4, 3, 0, 4].map(|i| start + i));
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
    let bottom = leaf::socket_v(v, b);
    for (at, x, y, light, flex) in points {
        let v = if y == 1. { bottom } else { v.lerp(b, y) };
        batch.vertex(
            at,
            (tint * light).extend(flex).to_array(),
            Vec2::new(u.lerp(r, x), v),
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

fn shrub_sprays(distance: f32) -> usize {
    2 + (2..7)
        .take_while(|&k| distance < 104. - 5. * k as f32)
        .count()
}

// Stagger the creases so a whole whorl never drops in one patch.
fn bend_limit(k: usize) -> f32 {
    33. - 2.5 * k as f32
}

fn shrub_cost(distance: f32) -> usize {
    let bends = (0..7).take_while(|&k| distance < bend_limit(k)).count();
    12 + 2 * shrub_sprays(distance) + 2 * bends
}

// The endpoints sit under the actual soil while the shared socket
// stays buried even on a convex ridge or across a ring boundary.
fn shrub_base(ground: &Batch, foot: Vec3, side: Vec3) -> [Vec3; 2] {
    let span = side.with_y(0.);
    // Grass and shrubs share the single-face fast path. Crossing a
    // crease falls back to probing both ends and the socket itself.
    let (base, rise) = meadow::blade_base(ground, foot.xz(), span.xz()).unwrap_or((foot, span));
    let mid = foot.with_y(foot.y.min(base.y));
    [mid - rise, mid + rise]
}

impl Grove {
    fn triangles(&self) -> usize {
        (self.solid.idx.len() + self.sprays.idx.len() + self.overstory.idx.len()) / 3
    }

    fn shrub(
        &mut self,
        ground: &Batch,
        root: Vec3,
        size: f32,
        distance: f32,
        dry: f32,
        rnd: &mut impl FnMut() -> f32,
    ) {
        // Keep short shoots sheltered. Both ends of a buried stem
        // are fixed even when the uphill corner sits above the root.
        let limit = size.min(1.).sqrt();
        let flex = |p: Vec3| limit * smooth((p.y - root.y) / size - 0.12);
        let habit = rnd();
        let fern = habit < 0.41 * (1. - dry);
        // Moist openings support glossy evergreen thickets. In a dry
        // stand low, silvery sprays spread close to the ground.
        let laurel = habit > 0.77 + 0.44 * smooth((dry - 0.33) / 0.37);
        let upright = habit > 0.69;
        let silver = if upright {
            smooth((dry - 0.50) / 0.28)
        } else {
            0.
        };
        let hue = Vec3::new(0.68, 0.89, 0.52)
            .lerp(Vec3::new(1.47, 1.08, 0.72), (dry + 0.28 * rnd()).min(1.))
            * (0.72 + 0.54 * rnd());
        let hue = if laurel {
            hue * Vec3::new(0.72, 0.91, 1.24)
        } else {
            hue * Vec3::ONE.lerp(Vec3::new(0.79, 1.06, 1.50), silver)
        };
        let phase = rnd() * std::f32::consts::TAU;
        let scrub = silver * (0.51 + 0.49 * smooth((habit - 0.69) / 0.31));
        let width = if upright { 0.57 + 0.36 * scrub } else { 1. };
        let height = if upright { 1.68 - 0.82 * scrub } else { 1. };

        let foot = root - Vec3::Y * size * 0.056;
        let mut nodes = [foot; 3];
        if laurel {
            // Three outward-curving leaders replace the 12-triangle
            // crown. Side sprays start at the fold in a real leader,
            // even as they retract into it at the detail boundary.
            for (k, node) in nodes.iter_mut().enumerate() {
                let dir = radial(phase + k as f32 * 2.0944);
                let across = dir.cross(Vec3::Y);
                let grow = size * (0.79 + 0.38 * rnd());
                let arch = 0.19 + 0.23 * rnd();
                let turn = rnd() - 0.5;
                let joint = foot + (dir * arch + Vec3::Y * 0.71) * grow;
                *node = joint;
                let tip = joint
                    + (dir * (arch + 0.19)
                        + across * (0.31 * turn)
                        + Vec3::Y * (0.85 - 0.71 * arch))
                        * grow;
                let [left, right] = shrub_base(ground, foot, across * (grow * 0.26));
                let shoulder = (across * 0.47 + dir * (turn * 0.39)) * grow;
                let end = (across * 0.37 + Vec3::Y * (0.43 * turn)) * grow;
                fold(
                    &mut self.sprays,
                    [
                        (left, 0., 1., 0.38, 0.),
                        (right, 1., 1., 0.38, 0.),
                        (
                            joint + shoulder,
                            1.,
                            0.424,
                            0.91 + turn * 0.25,
                            flex(joint + shoulder),
                        ),
                        (
                            joint - shoulder,
                            0.,
                            0.424,
                            0.91 - turn * 0.25,
                            flex(joint - shoulder),
                        ),
                        (tip + end, 1., 0., 1.19 + turn * 0.31, flex(tip + end)),
                        (tip - end, 0., 0., 1.24 - turn * 0.31, flex(tip - end)),
                    ],
                    hue,
                    leaf::LAUREL,
                );
            }
        } else if fern {
            // Exchange the twelve triangles of the woody core for three
            // arched fronds with a shared, buried socket. Each midrib
            // climbs steeply from the foot then tips over under gravity.
            for k in 0..3 {
                let dir = radial(phase + k as f32 * 2.0944);
                let scale = size * (0.86 + 0.25 * rnd());
                let roll = rnd() - 0.5;
                let across = dir.cross(Vec3::Y);
                let side = across * scale * 0.28;
                let [left, right] = shrub_base(ground, foot, side);
                let crest = side + Vec3::Y * (scale * 0.16 * roll);
                // Even a nearly level rachis twists and sags at its
                // free end. Alternate the twist so the three fronds
                // never all present their thin edge at eye height.
                let twist = if k == 1 { -0.12 } else { 0.12 };
                let rim = side * 0.72 - Vec3::Y * (scale * (twist + 0.17 * roll));
                let knee = foot + (dir * 0.37 + Vec3::Y * 0.85) * scale;
                let sag = 0.17 + 0.34 * roll.abs() - 0.12 * roll;
                let tip = knee + (dir * 0.69 - Vec3::Y * sag + across * roll * 0.31) * scale;
                fold(
                    &mut self.sprays,
                    [
                        (left, 0., 1., 0.46, 0.),
                        (right, 1., 1., 0.46, 0.),
                        (
                            knee + crest,
                            1.,
                            0.46,
                            1.11 + roll * 0.29,
                            flex(knee + crest),
                        ),
                        (
                            knee - crest,
                            0.,
                            0.46,
                            1.11 - roll * 0.29,
                            flex(knee - crest),
                        ),
                        (tip + rim, 1., 0., 1.34 - roll * 0.37, flex(tip + rim)),
                        (tip - rim, 0., 0., 1.34 + roll * 0.37, flex(tip - rim)),
                    ],
                    hue,
                    leaf::FERN,
                );
            }
        } else {
            // Three distinct, rooted shoots instead of an enclosed
            // treetop shell. Use a separate stream for their posture
            // so the existing lateral buds keep their genes.
            let mut posture = fate((rnd() * u32::MAX as f32) as u32);
            for (k, node) in nodes.iter_mut().enumerate() {
                let dir = radial(phase + k as f32 * 2.0944 + (posture() - 0.5) * 0.46);
                let across = dir.cross(Vec3::Y);
                let spread = size * width;
                let tall = size * height * (0.79 + 0.40 * posture());
                let turn = posture() - 0.5;
                let [left, right] = shrub_base(ground, foot, across * (0.21 * spread));
                let knee =
                    foot + dir * (spread * (0.21 + 0.23 * posture())) + Vec3::Y * (0.49 * tall);
                *node = knee;
                let shoulder = (across * 0.64 + dir * (0.33 * turn)) * spread;
                let tip = knee
                    + dir * (spread * (0.37 + 0.29 * posture()))
                    + across * (turn * 0.43 * spread)
                    + Vec3::Y * ((0.49 - 0.20 * scrub) * tall);
                let end = (across * 0.48 + Vec3::Y * (turn * 0.54)) * spread;
                fold(
                    &mut self.sprays,
                    [
                        (left, 0., 1., 0.34, 0.),
                        (right, 1., 1., 0.34, 0.),
                        (
                            knee + shoulder,
                            1.,
                            0.52,
                            0.96 + turn * 0.27,
                            flex(knee + shoulder),
                        ),
                        (
                            knee - shoulder,
                            0.,
                            0.52,
                            0.96 - turn * 0.27,
                            flex(knee - shoulder),
                        ),
                        (tip + end, 1., 0., 1.31 + turn * 0.32, flex(tip + end)),
                        (tip - end, 0., 0., 1.31 - turn * 0.32, flex(tip - end)),
                    ],
                    hue,
                    if k == 1 { leaf::MIRROR } else { leaf::SPRIG },
                );
            }
        }
        for k in 0..shrub_sprays(distance) {
            // First two sprays follow the whole shrub's outer fade.
            // Fold smaller shoots back into the same bush one at a time.
            let detail = if k < 2 {
                1.
            } else {
                smooth((104. - 5. * k as f32 - distance) / 27.)
            };
            let size = size * detail;
            let dir = if laurel {
                radial(
                    phase
                        + (k % 3) as f32 * 2.0944
                        + if k == 6 {
                            2.87
                        } else if k < 3 {
                            0.86
                        } else {
                            -0.72
                        },
                )
            } else {
                radial(phase + 0.71 + k as f32 * 2.39996)
            };
            let tilt = (rnd() - 0.5) * 0.49;
            let side = (dir.cross(Vec3::Y) * 0.53 + Vec3::Y * tilt) * size * width;
            let side = side * if fern { 0.53 } else { 1. - 0.29 * scrub };
            let a = nodes[k % 3];
            let rise = if laurel {
                0.51 * rnd() - if k < 3 { 0.24 } else { 0.53 }
            } else if fern {
                0.23 + 0.41 * rnd()
            } else {
                (0.08 + 0.71 * rnd()) * height
            };
            let reach = if laurel {
                0.39 + 0.48 * rnd()
            } else if fern {
                0.79 + 0.56 * rnd()
            } else {
                width * (0.45 + rnd() * 0.57)
            };
            // Twist the free end around the shoot axis. Keep the
            // root on the ground or on its supporting leader.
            let tip_side = (side * 0.77 + Vec3::Y * (tilt * size * 0.52)) * (1. - dry * 0.19);
            // Both ends of a woody spray's joint share its leader's
            // height and wind weight. Only the free end can roll.
            let [left, right] = if fern {
                shrub_base(ground, foot, side)
            } else {
                let span = side.with_y(0.);
                [a - span, a + span]
            };
            let b = a + (dir * reach + Vec3::Y * rise) * size;
            quad(
                &mut self.sprays,
                [left, right, b + tip_side, b - tip_side],
                hue * (1.02 + 0.37 * rnd()),
                if fern || laurel {
                    let [u, v, r, b] = if fern { leaf::FERN } else { leaf::LAUREL };
                    if k % 2 == 0 {
                        [u, v, r, b]
                    } else {
                        [r, v, u, b]
                    }
                } else if k % 2 == 0 {
                    leaf::SPRIG
                } else {
                    leaf::MIRROR
                },
                (distance < bend_limit(k)).then(|| smooth((bend_limit(k) - distance) / 11.)),
                if fern { 0. } else { flex(a) },
                flex,
            );
        }
    }
}

// Interpolate the actual tessellated surface, including its local curvature.
// Avoid cliff faces and wet sand even when a distant radial cell is coarse.
fn soil(ground: &Batch, q: Vec2, probe: f32) -> Option<(f32, f32)> {
    let y = plant_height(ground, q)?;
    footing(ground, q, y, probe).map(|weight| (y, weight))
}

fn plant_height(ground: &Batch, q: Vec2) -> Option<f32> {
    grid::plant_contact(ground, q).filter(|y| (2.4..3200.).contains(y))
}

fn footing(ground: &Batch, q: Vec2, y: f32, probe: f32) -> Option<f32> {
    let dx = contact(ground, q + Vec2::X * probe)? - y;
    let dz = contact(ground, q + Vec2::Y * probe)? - y;
    let margin = (0.69 * probe).powi(2) - (dx * dx + dz * dz);
    // Shrink shoots on steep slopes before the cliff cutoff. The
    // triangle gradient changes slightly as the fine grid retreats.
    (margin > 0.).then(|| smooth(margin / (0.13 * probe * probe)))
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
    scatter::<true>(
        p,
        cell,
        reach,
        layer,
        |_| reach,
        |_, n, q, d, seed| emit(n, q, d, seed),
    );
}

// Trees and meadow are ranked after the survey. Walk full rows once
// for those batches, retaining the exact same site, hash and jitter as
// the concentric short-circuiting collision and shrub queries.
fn scatter<const RINGS: bool>(
    p: Position,
    cell: f64,
    reach: f32,
    layer: i32,
    site_reach: impl Fn(u32) -> f32,
    mut emit: impl FnMut(IVec2, DVec3, Vec2, f32, u32) -> bool,
) {
    let radius = p.radius();
    let (lat, lon) = lat_lon(p.up);
    let local = p.frame().transpose();
    let row = (lat.to_radians() * radius / cell).floor() as i32;
    let r = (f64::from(reach) / cell).ceil() as i32 + 1;
    for ring in (if RINGS { 0 } else { r })..=r {
        for z in row - ring..=row + ring {
            let latitude = z as f64 * cell / radius;
            let count = (TAU * radius * latitude.cos() / cell).round().max(1.) as i32;
            let col = (lon / 360. * f64::from(count)).floor() as i32;
            let stride = if !RINGS || (z - row).abs() == ring {
                1
            } else {
                2 * ring
            };
            for x in (col - ring..=col + ring).step_by(stride as usize) {
                let dx = x - col;
                let x = x.rem_euclid(count);
                let seed = hash(IVec3::new(x, z, layer));
                if !RINGS {
                    // Two cells cover jitter plus the fractional observer
                    // location. At |sin(lat)| <= .95 even the longest
                    // row (2330 m) contracts under .2% toward the pole.
                    // This is only a broad phase. Use exact chords below.
                    let limit = site_reach(seed) * 1.005 / cell as f32 + 2.;
                    if (dx * dx + (z - row) * (z - row)) as f32 > limit * limit {
                        continue;
                    }
                }
                let jitter =
                    |salt| 0.065 + 0.87 * f64::from(scramble(seed ^ salt)) / f64::from(u32::MAX);
                let (s, c) = (latitude + jitter(341) * cell / radius).sin_cos();
                let (v, u) = ((x as f64 + jitter(719)) * TAU / f64::from(count)).sin_cos();
                let n = DVec3::new(c * u, s, -c * v);
                let q = (local * ((n - p.up) * radius)).as_vec3().xz();
                if q.length_squared() < reach * reach
                    && !emit(IVec2::new(x, z), n, q, q.length(), seed)
                {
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

// Landing probes and visible trees must agree even before the fine patch
// finishes streaming. This stage depends only on planet-fixed geography.
fn seedling(n: DVec3, radius: f64, seed: u32) -> Option<(f64, Species, f32)> {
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
        return None;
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
        return None;
    }
    let east = nav::east(n);
    let rise = |axis: DVec3| surface(2, (world + axis * 3.).normalize()).1 - level;
    if rise(east).powi(2) + rise(east.cross(n)).powi(2) > (3.0_f64 * 0.73).powi(2) {
        return None;
    }
    Some((level, climate.species(level as f32, dry, rnd()), growth))
}

/// Physical dimensions in metres, before render LOD thinning. The level is
/// absolute. Top and crown floor are relative to the root. The final
/// radius encloses the bent stem and wood below the lowest live leaves.
pub(super) fn mature_tree(
    p: Position,
    n: DVec3,
    seed: u32,
    dominant: bool,
) -> Option<(f64, f32, f32, f32, f32)> {
    if p.body != 2 || n.y.abs() > 0.95 {
        return None;
    }
    let (level, kind, growth) = seedling(n, p.radius(), seed)?;
    let tree = Tree::new(Vec3::ZERO, seed, kind, growth, 0., dominant);
    let (top, radius, base, stem_radius) = tree.crown_bounds();
    Some((level, top, radius, base, stem_radius))
}

/// Geological elevation, offsets from the surface at this site in
/// p.frame(), and the radius at the foot of each span. Cover the
/// entire bent bole from its buried base to the leader, excluding roots.
pub(super) fn walking_trunk(
    p: Position,
    n: DVec3,
    seed: u32,
    dominant: bool,
) -> Option<(f64, [(Vec3, Vec3, f32); 3])> {
    if p.body != 2 || n.y.abs() > 0.95 {
        return None;
    }
    let (level, kind, growth) = seedling(n, p.radius(), seed)?;
    let tree = Tree::new(Vec3::ZERO, seed, kind, growth, 0., dominant);
    Some((level, tree.walking_trunk()))
}

pub(super) fn obstructed(p: Position) -> bool {
    if p.up.y.abs() > 0.95 {
        return false;
    }
    let yaw = Quat::from_rotation_y(-p.yaw);
    let mut blocked = false;
    for (pitch, layer) in [(23.8, 3), (7.25, 2)] {
        plots(p, pitch, 46., layer, |n, q, _, seed| {
            let local = yaw * Vec3::new(q.x, 0., q.y);
            // Nose, fuselage, starboard airlock, swept wing and tail.
            let half_width = if local.z < -21. {
                9.
            } else if local.z < 2. {
                17.
            } else {
                27.
            };
            if local.x.abs() <= half_width
                && local.z.abs() <= 40.
                && seedling(n, p.radius(), seed).is_some()
            {
                blocked = true;
            }
            !blocked
        });
        if blocked {
            break;
        }
    }
    blocked
}

#[derive(Clone, Copy)]
struct Survey {
    at: IVec2,
    sample: Option<(f64, Species, f32)>,
}

// Two bounded, wrapping windows follow the scatter lattice across
// terrain rebuilds. Reuse only the geographic verdict, including empty
// cells. Roots, projected positions, branch budget and shade are still
// evaluated on the new mesh. No lookup relies on the 32-bit seed alone.
#[derive(Default)]
pub(super) struct ForestCache {
    cohorts: [Vec<Survey>; 2],
}

impl ForestCache {
    fn survey(
        &mut self,
        dominant: bool,
        at: IVec2,
        sample: impl FnOnce() -> Option<(f64, Species, f32)>,
    ) -> Option<(f64, Species, f32)> {
        let cohort = &mut self.cohorts[usize::from(dominant)];
        // 2 * (ceil(max_reach / pitch) + 1) + 1.
        let side: i32 = if dominant { 199 } else { 161 };
        if cohort.is_empty() {
            cohort.resize(
                (side * side) as usize,
                Survey {
                    at: IVec2::MIN,
                    sample: None,
                },
            );
        }
        let index = at.x.rem_euclid(side) + side * at.y.rem_euclid(side);
        let slot = &mut cohort[index as usize];
        if slot.at != at {
            *slot = Survey {
                at,
                sample: sample(),
            };
        }
        slot.sample
    }
}

fn trees(p: Position, ground: &Batch, cache: &mut ForestCache) -> Vec<Tree> {
    let radius = p.radius();
    let mut trees = Vec::with_capacity(12_000);
    // Both cohorts persist down to the trunk. In particular there is no
    // inverse distance test replacing old-growth trees with another seed set.
    for (dominant, pitch, reach, layer) in [(true, 23.8, 2330., 3), (false, 7.25, 570., 2)] {
        scatter::<false>(
            p,
            pitch,
            reach,
            layer,
            |seed| Tree::reach(seed, dominant),
            |at, n, q, d, seed| {
                // Cull outside the tree's own range before sampling the
                // height field at its roots and two slope probes.
                if Tree::priority(seed, d, dominant) >= 1. {
                    return true;
                }
                let Some((level, kind, growth)) =
                    cache.survey(dominant, at, || seedling(n, radius, seed))
                else {
                    return true;
                };
                let q = q * (1. + (level / radius) as f32);
                let Some(surface) = contact(ground, q) else {
                    return true;
                };
                if surface <= 0. {
                    return true;
                }
                let root = Vec3::new(q.x, surface, q.y);
                trees.push(Tree::new(root, seed, kind, growth, d, dominant));
                true
            },
        );
    }
    trees
}

// Keep this boundary in sync with foliage.wesl. The foliage window
// below the timber strip is flexible, including its leftmost corners.
fn bark_uv([u, v]: [f32; 2]) -> bool {
    u < 0.13 && v < 0.8
}

// The 1024-square atlas leaves six sub-texel bits on each axis.
// Share three each with flex so a withdrawing branch has 64 stiffness
// levels. Every vertex stage restores the centre of the same UV bin
// before interpolation, even when only the flex coefficient changes.
fn canopy_uv([u, v]: [f32; 2], flex: f32) -> [u16; 2] {
    let [x, y] = [u, v].map(|c| (c * 65535. + 0.5) as u16);
    let weight = if bark_uv([u, v]) {
        0
    } else {
        (flex.clamp(0., 1.) * 63. + 0.5) as u16
    };
    [(x & !7) | (weight >> 3), (y & !7) | (weight & 7)]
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
            .enumerate()
            .map(|(i, (uv, color))| {
                // Only the atlas masks the silhouette, including in shadows.
                let flex = std::mem::replace(&mut color[3], 1.);
                if flex < 0. {
                    // Opposite ends of a bark ring use separate UVs.
                    // Join their area sums before normalizing either one.
                    debug_assert!(bark_uv(uv));
                    let other = i - (-flex) as usize;
                    debug_assert_eq!(batch.positions[other], batch.positions[i]);
                    let sum = normals[i] + normals[other];
                    normals[i] = sum;
                    normals[other] = sum;
                }
                canopy_uv(uv, flex)
            })
            .collect()
    });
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
    ground: &mut Batch,
    blends: &[grid::Blend],
    plan: Plan,
    cache: &mut ForestCache,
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
    let layer = if plan.band == 1 {
        trees::Layer::Aerial
    } else if plan.understory {
        trees::Layer::Full
    } else {
        trees::Layer::Canopy
    };
    let trees = trees(p, ground, cache);
    let shade = meadow::Shade::new(&trees);
    trees::forest(trees, &mut grove, 225_000, layer, ground);
    if !plan.understory {
        shade.stain(ground, blends);
        return (None, foliage(grove.overstory, false), None);
    }

    // A ring-order hard stop left a moving square edge of full-sized
    // bushes in wet forest. Rank by each shrub's own span, just as for
    // mature trees, then retire before exhausting the batch.
    struct Shrub<R> {
        rank: f32,
        seed: u32,
        reach: f32,
        root: Vec3,
        size: f32,
        distance: f32,
        dry: f32,
        rnd: R,
    }
    let mut shrubs = Vec::with_capacity(768);
    scatter::<false>(
        p,
        3.55,
        135.,
        1,
        |_| 135.,
        |_, n, q, d, seed| {
            let mut rnd = fate(seed);
            let world = n * radius;
            let Some((y, _)) = soil(ground, q, 0.6) else {
                return true;
            };
            let dry = climate.aridity(world, y);
            let chance =
                (0.10 + 0.14 * climate.canopy(world, y, dry) + 0.18 * dry) * climate.scrub(y, dry);
            if rnd() < chance {
                let reach = 85. + 50. * rnd();
                let size = 0.31 + 1.17 * rnd().powi(2);
                if d < reach {
                    shrubs.push(Shrub {
                        rank: d / reach,
                        seed,
                        reach,
                        root: Vec3::new(q.x, y, q.y),
                        size,
                        distance: d,
                        dry,
                        rnd,
                    });
                }
            }
            true
        },
    );
    shrubs.sort_unstable_by(|a, b| a.rank.total_cmp(&b.rank).then_with(|| a.seed.cmp(&b.seed)));
    let mut available = 23_000usize;
    let count = shrubs
        .iter()
        .take_while(|s| {
            let cost = shrub_cost(s.distance);
            if cost > available {
                return false;
            }
            available -= cost;
            true
        })
        .count();
    let edge = shrubs.get(count).map_or(1., |s| s.rank.max(1e-6));
    for mut s in shrubs.into_iter().take(count) {
        let size = s.size * smooth((s.reach - s.distance / edge) / 48.);
        if size > 0.045 {
            grove.shrub(ground, s.root, size, s.distance, s.dry, &mut s.rnd);
        }
    }

    if plan.close {
        meadow::grow(p, ground, climate, &shade, &mut grove);
    }
    shade.stain(ground, blends);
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
        // Exercise every fetched component, including the top bin.
        for x in 0..=u16::MAX {
            let uv = [x, !x].map(|c| f32::from(c) / 65535.);
            let code = x & 63;
            let packed = canopy_uv(uv, f32::from(code) / 63.);
            let [u, v] = packed.map(|w| ((f32::from(w) / 65535.) * 65535. + 0.5) as u16);
            let decoded = ((u & 7) << 3) | (v & 7);
            assert_eq!(decoded, code);
            let restored = [u, v].map(|w| (f32::from(w & !7) + 3.5) / 65535.);
            let still = canopy_uv(uv, 0.).map(|w| (f32::from(w) + 3.5) / 65535.);
            assert_eq!(restored, still);
            for (tex, exact) in restored.into_iter().zip(uv) {
                assert!((tex - exact).abs() * 1024. <= 0.063);
            }
        }
        for code in 0..64 {
            let [u, v] = canopy_uv([0.1, 0.412], code as f32 / 63.);
            assert_eq!((u | v) & 7, 0);
        }
    }

    #[test]
    fn bark_seams_share_normals_and_the_oak_sprays_below_them_still_flex() {
        let mut grove = Grove::default();
        let tree = Tree::new(Vec3::ZERO, 47, Species::Oak, 1., 1., true);
        trees::forest(
            vec![tree],
            &mut grove,
            225_000,
            trees::Layer::Full,
            &Batch::default(),
        );
        let batch = grove.overstory;
        let seams = batch
            .colors
            .iter()
            .enumerate()
            .filter(|(_, c)| c[3] < 0.)
            .map(|(i, c)| (i, i - (-c[3]) as usize))
            .collect::<Vec<_>>();
        assert!(seams.len() > 4);
        let mesh = foliage(batch, false).unwrap();
        let Some(VertexAttributeValues::Unorm16x2(uv)) = mesh.attribute(Mesh::ATTRIBUTE_UV_0)
        else {
            panic!("missing canopy UVs");
        };
        let Some(VertexAttributeValues::Snorm8x4(n)) = mesh.attribute(Mesh::ATTRIBUTE_NORMAL)
        else {
            panic!("missing canopy normals");
        };
        for (a, b) in seams {
            assert_eq!(n[a], n[b]);
            assert_ne!(uv[a][0], uv[b][0]);
            assert_eq!((uv[a][0] | uv[b][0] | uv[a][1] | uv[b][1]) & 7, 0);
        }
        assert!(uv.iter().any(|&[u, v]| u < 8000 && v > 53000 && u & 7 == 7));
    }

    #[test]
    fn shrubs_anchor_their_roots_without_changing_the_alpha_mask() {
        let mut grove = Grove::default();
        let root = Vec3::Y * 328.;
        let mut ground = grid::plane();
        for p in &mut ground.positions {
            p[1] = root.y;
        }
        grove.shrub(&ground, root, 0.25, 1., 0.5, &mut fate(7));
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
        let flex = |&[u, v]: &[u16; 2]| ((u & 7) << 3) | (v & 7);
        assert!(uv.iter().any(|p| flex(p) >= 24));
        for (p, st) in positions.iter().zip(uv) {
            let weight = flex(st);
            assert!(weight <= 32);
            if p[1] <= root.y {
                assert_eq!(weight, 0);
            }
        }
    }

    #[test]
    fn understory_habits_retain_their_base_and_budget_while_thinning() {
        let ground = grid::plane();
        for seed in 0..128 {
            let mut prev = shrub_cost(0.);
            for distance in [0., 44., 68., 83., 96., 112., 135.] {
                let mut grove = Grove::default();
                grove.shrub(&ground, Vec3::ZERO, 1., distance, 0.21, &mut fate(seed));
                let n = grove.triangles();
                assert_eq!(n, shrub_cost(distance));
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
    fn shrub_sockets_follow_both_sides_of_a_steep_grid_seam() {
        let mut ground = grid::plane();
        for [x, y, z] in &mut ground.positions {
            *y = 72. + 0.56 * (*x - 15.).abs() + 0.24 * *z;
        }
        for seed in 0..96 {
            let fern = fate(seed)() < 0.41 * 0.84;
            let q = Vec2::new(14.94, -0.27);
            let root = Vec3::new(q.x, contact(&ground, q).unwrap(), q.y);
            for distance in [1., 41., 105.] {
                let mut grove = Grove::default();
                grove.shrub(&ground, root, 1.32, distance, 0.16, &mut fate(seed));
                let mesh = grove.sprays;
                let socket = |i: usize| {
                    let a = Vec3::from_array(mesh.positions[i]);
                    let b = Vec3::from_array(mesh.positions[i + 1]);
                    for p in [a, b, (a + b) * 0.5] {
                        assert!(p.y < contact(&ground, p.xz()).unwrap());
                    }
                    assert!(q.distance((a + b).xz() * 0.5) < 1e-5);
                    for j in [i, i + 1] {
                        assert_eq!(mesh.colors[j][3], 0.);
                    }
                };
                for i in [0, 6, 12] {
                    socket(i);
                }
                if fern {
                    let mut i = 18;
                    for k in 0..shrub_sprays(distance) {
                        socket(i);
                        i += if distance < bend_limit(k) { 5 } else { 4 };
                    }
                }
            }
        }
    }

    #[test]
    fn arch_flattens_to_the_same_rolled_diagonal_at_every_handoff() {
        let ground = grid::plane();
        for seed in 0..32 {
            let emit = |distance| {
                let mut grove = Grove::default();
                grove.shrub(&ground, Vec3::ZERO, 1.17, distance, 0.23, &mut fate(seed));
                assert_eq!(grove.triangles(), shrub_cost(distance));
                grove.sprays
            };
            let near = emit(0.);
            for k in 0..7 {
                let i = 18 + k * 5;
                let fine = emit(bend_limit(k) - 0.001);
                let coarse = emit(bend_limit(k));
                assert_eq!(fine.positions[i..i + 4], coarse.positions[i..i + 4]);
                assert_eq!(fine.colors[i..i + 4], coarse.colors[i..i + 4]);
                let vertex = |j: usize| Vec3::from_array(coarse.positions[i + j]);
                let uv = |j: usize| Vec2::from_array(coarse.uv[i + j]);
                let mid = (vertex(0) + vertex(2)) * 0.5;
                assert!(mid.distance(Vec3::from_array(fine.positions[i + 4])) < 1e-6);
                assert_eq!((uv(0) + uv(2)) * 0.5, Vec2::from_array(fine.uv[i + 4]));
                assert!(near.positions[i + 4][1] > mid.y);
                let power = |j: usize| coarse.colors[i + j][3].powi(2);
                let target = 0.5 * (power(0) + power(2));
                assert!((fine.colors[i + 4][3].powi(2) - target).abs() < 1e-5);
                let normals = |mesh: &Batch| {
                    let mut sums = [Vec3::ZERO; 5];
                    for tri in mesh.idx.as_chunks::<3>().0 {
                        if !tri.contains(&(i as u32)) && !tri.contains(&((i + 2) as u32)) {
                            continue;
                        }
                        let [a, b, c] = tri.map(|j| Vec3::from_array(mesh.positions[j as usize]));
                        for &j in tri {
                            sums[j as usize - i] += (b - a).cross(c - a);
                        }
                    }
                    sums.map(Vec3::normalize_or_zero)
                };
                let high = normals(&fine);
                let low = normals(&coarse);
                for j in 0..4 {
                    assert!(high[j].distance(low[j]) < 1e-4);
                }
                assert!(high[4].distance(low[0]) < 1e-4);
            }
        }
    }

    #[test]
    fn humid_thicket_joints_keep_their_positions_and_packed_wind_during_thinning() {
        let shrub = |dry, distance| {
            let mut grove = Grove::default();
            grove.shrub(&grid::plane(), Vec3::ZERO, 1., distance, dry, &mut || 0.91);
            grove.sprays
        };
        let [l, t, r, b] = leaf::LAUREL;
        let laurel = |&[u, v]: &[f32; 2]| (l..=r).contains(&u) && (t..=b).contains(&v);
        assert!(!shrub(0.93, 1.).uv.iter().any(laurel));
        let near = shrub(0.14, 1.);
        assert!(near.uv.iter().all(laurel));
        for distance in [1., 76., 91., 113.] {
            let mesh = shrub(0.14, distance);
            // Only the outer sprays recede. The three leaders retain
            // the same nodes even after the last side shoot has gone.
            assert_eq!(near.positions[..18], mesh.positions[..18]);
            let pos = |i: usize| Vec3::from_array(mesh.positions[i]);
            let weight = |i: usize| {
                let [u, v] = canopy_uv(mesh.uv[i], mesh.colors[i][3]);
                ((u & 7) << 3) | (v & 7)
            };
            let mut i = 18;
            for k in 0..shrub_sprays(distance) {
                let j = (k % 3) * 6 + 2;
                let leader = (pos(j) + pos(j + 1)) * 0.5;
                let bud = (pos(i) + pos(i + 1)) * 0.5;
                assert!(leader.distance(bud) < 1e-5);
                for v in [j + 1, i, i + 1] {
                    assert_eq!(weight(v), weight(j));
                }
                assert!(weight(j) > 0);
                i += if distance < bend_limit(k) { 5 } else { 4 };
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
    fn physical_crowns_do_not_change_with_approach_altitude_or_heading() {
        let p = sites::orbit(2, sites::CORSICA);
        let mut other = p;
        other.altitude += 1200.;
        other.yaw += 1.7;
        let mut sampled = 0;
        plots(p, 7.25, 160., 2, |n, _, _, seed| {
            let tree = mature_tree(p, n, seed, false);
            assert_eq!(tree, mature_tree(other, n, seed, false));
            if let Some((level, top, radius, base, stem_radius)) = tree {
                let contact = walking_trunk(p, n, seed, false).unwrap();
                assert_eq!(Some(contact), walking_trunk(other, n, seed, false));
                assert_eq!(contact.0, level);
                let [(foot, kink, r), (a, b, s), (c, tip, t)] = contact.1;
                assert!(foot.y < 0. && kink.y > 0. && tip.y <= top);
                assert_eq!((kink, b), (a, c));
                assert!(stem_radius >= r && r > s && s > t && t > 0.);
                assert!((level - surface(2, n).1).abs() < 1e-5);
                assert!(base < top && radius >= stem_radius && stem_radius > 0.);
                sampled += 1;
            }
            sampled < 8
        });
        assert!(sampled > 0);
    }

    #[test]
    fn cached_verdict_checks_the_full_site_and_the_cohort() {
        let mut cache = ForestCache::default();
        let at = IVec2::new(261, -20);
        let tree = Some((9., Species::Oak, 0.75));
        assert_eq!(cache.survey(false, at, || tree), tree);
        assert_eq!(cache.survey(true, at, || None), None);
        assert_eq!(
            cache.survey(false, at, || panic!("missed resident tree")),
            tree
        );
        // Empty cells must also survive a warm query. Wrapping to a
        // different row must invalidate the hit in only that cohort.
        assert_eq!(cache.survey(true, at, || panic!("missed empty site")), None);
        assert_eq!(cache.survey(true, at + IVec2::Y * 199, || tree), tree);
        assert_eq!(cache.survey(true, at, || None), None);
        assert_eq!(cache.survey(false, at, || panic!("crossed cohorts")), tree);
    }

    #[test]
    fn row_culling_matches_collision_sites_across_a_polar_date_line() {
        let mut p = Position::anchor(2);
        p.up = nav::normal(71.8, 179.99);
        p.east = nav::east(p.up);
        for (pitch, reach, layer) in [(23.8, 2330., 3), (7.25, 570., 2), (0.264, 14., 0)] {
            let cutoff = |seed| {
                if layer == 0 {
                    6. + 8. * fate(seed)()
                } else {
                    Tree::reach(seed, layer == 3)
                }
            };
            let mut rings = Vec::new();
            let mut rows = Vec::new();
            plots(p, pitch, reach, layer, |n, _, d, seed| {
                if d < cutoff(seed) {
                    rings.push((seed, n));
                }
                true
            });
            scatter::<false>(p, pitch, reach, layer, cutoff, |_, n, _, d, seed| {
                if d < cutoff(seed) {
                    rows.push((seed, n));
                }
                true
            });
            let sort = |a: &(u32, DVec3), b: &(u32, DVec3)| {
                a.0.cmp(&b.0).then_with(|| a.1.x.total_cmp(&b.1.x))
            };
            rows.sort_unstable_by(sort);
            rings.sort_unstable_by(sort);
            assert!(rows.len() > 1000 && rings == rows);
        }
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
