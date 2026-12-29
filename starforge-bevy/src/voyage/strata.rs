//! UV0 follows the stable terrain chart. Earth uses UV1 for elevation and
//! ecology, the other bodies use UV1 for regional geology.
use super::*;
use bevy::{
    image::ImageAddressMode,
    pbr::{ExtendedMaterial, MaterialExtension, MaterialPlugin},
    render::render_resource::{
        AsBindGroup, ShaderType, TextureViewDescriptor, TextureViewDimension,
    },
    shader::ShaderRef,
};

#[derive(Clone, Copy, Debug, ShaderType)]
struct Survey {
    // Body index, reference radius, atlas weight and relative exposure.
    surface: Vec4,
    spin: Vec4,
    waves: Vec4,
}

impl Survey {
    fn local(body: usize) -> Self {
        Self {
            surface: Vec4::new(body as f32, BODIES[body].radius as f32, 0., 1.),
            spin: Vec4::W,
            waves: Vec4::new(-0.5, -0.75, -15., -20.),
        }
    }
}

#[derive(Asset, TypePath, AsBindGroup, Debug, Clone)]
pub(super) struct Layers {
    #[texture(101, dimension = "2d_array")]
    #[sampler(102)]
    relief: Handle<Image>,
    #[texture(103, dimension = "2d_array")]
    diffuse: Option<Handle<Image>>,
    #[texture(104)]
    atlas: Option<Handle<Image>>,
    #[uniform(105)]
    survey: Survey,
}

impl MaterialExtension for Layers {
    fn fragment_shader() -> ShaderRef {
        "voyage/surface/strata.wesl".into()
    }
}

pub(super) type Crust = ExtendedMaterial<StandardMaterial, Layers>;

pub(super) fn install(app: &mut App) {
    app.add_plugins(MaterialPlugin::<Crust>::default())
        .add_systems(
            Update,
            approach
                .after(scene::sync)
                .in_set(GameSet::HudMain)
                .run_if(in_state(GameState::Voyage)),
        );
    terrain::install(app);
}

// A low pass of the very same atlas seen from orbit supplies the broad
// colour at the handover. Venus' atlas depicts cloud tops, never ground.
fn atlas_weight(eye: Position) -> f32 {
    let (low, high) = match eye.body {
        0 => (6000., 43_000.),
        2 => (10_000., 65_000.),
        3 => (12_000., 43_000.),
        4 => (23_000., 43_000.),
        _ => return 0.,
    };
    ease(((eye.altitude - low) / (high - low)).clamp(0., 1.)) as f32
}

fn approach(
    pass: Res<Passport>,
    server: Res<AssetServer>,
    ground: Res<terrain::Ground>,
    globes: Query<(
        &planets::Body,
        &planets::Atlas,
        &planets::Sunlight,
        &Transform,
    )>,
    mut surfaces: ResMut<Assets<Crust>>,
    mut previous: Local<Option<AssetId<Crust>>>,
) {
    let eye = pass.log.eye();
    let weight = atlas_weight(eye);
    if eye.body == 2
        && let Some(id) = ground.surface_id(2)
        && let Some(waves) = ground.sand_waves()
        && let Some(material) = surfaces.get(id)
        && material.extension.survey.waves != waves
        && let Some(mut material) = surfaces.get_mut(id)
    {
        material.extension.survey.waves = waves;
    }
    // Bind only a loaded atlas for the current world. Releasing it on a
    // change of body also lets the globe unload during a jump.
    let active = if weight > 0.
        && eye.altitude < 125_000.
        && let Some(id) = ground.surface_id(eye.body)
    {
        globes.iter().find_map(|(body, atlas, sunlight, tf)| {
            let image = &atlas.0[0];
            if body.0 != eye.body || !server.is_loaded_with_dependencies(image.id()) {
                return None;
            }
            let spin = Vec4::from_array(tf.rotation.inverse().to_array());
            Some((id, image, spin, sunlight.irradiance))
        })
    } else {
        None
    };
    if let Some(id) = *previous
        && active.is_none_or(|(next, ..)| next != id)
        && let Some(mut material) = surfaces.get_mut(id)
    {
        material.extension.atlas = None;
        material.extension.survey.surface.z = 0.;
    }
    *previous = active.map(|(id, ..)| id);
    let Some((id, image, spin, flux)) = active else {
        return;
    };
    let Some(mut material) = surfaces.get_mut(id) else {
        return;
    };
    let exposure = flux.max(0.).powf(0.075);
    let ext = &material.extension;
    if ext.survey.spin != spin
        || ext.survey.surface.z != weight
        || (ext.survey.surface.w - exposure).abs() > 0.0001
        || ext.atlas.as_ref() != Some(image)
    {
        let ext = &mut material.extension;
        ext.atlas = Some(image.clone());
        ext.survey.spin = spin;
        ext.survey.surface.z = weight;
        ext.survey.surface.w = exposure;
    }
}

impl Layers {
    // Ground caches one material per world. Only Earth loads the scans.
    // Other worlds share one small array, loaded on the first visit.
    pub(super) fn load(
        server: &AssetServer,
        body: usize,
        grain: &mut Option<Handle<Image>>,
    ) -> Self {
        Self {
            relief: if body == 2 {
                server.add_async(async { scans(false) })
            } else {
                grain
                    .get_or_insert_with(|| server.add_async(async { weathering() }))
                    .clone()
            },
            diffuse: (body == 2).then(|| server.add_async(async { scans(true) })),
            survey: Survey::local(body),
            atlas: None,
        }
    }

    pub(super) fn texture_ids(&self, ids: &mut Vec<AssetId<Image>>) {
        ids.push(self.relief.id());
        ids.extend(self.diffuse.iter().chain(&self.atlas).map(|h| h.id()));
    }
}

fn append(array: &mut Image, tile: Image) {
    assert_eq!(array.width(), tile.width());
    assert_eq!(array.height(), tile.height());
    assert_eq!(
        array.texture_descriptor.format,
        tile.texture_descriptor.format
    );
    assert_eq!(
        array.texture_descriptor.mip_level_count,
        tile.texture_descriptor.mip_level_count
    );
    array.data.as_mut().unwrap().extend(tile.data.unwrap());
    array.texture_descriptor.size.depth_or_array_layers += 1;
}

// Every solid body shares layers 0 (regional weathering) and 1
// (millimetre-scale relief). Earth appends the biome-specific scans.
fn weathering() -> Result<Image, bevy::image::TextureError> {
    let bytes = include_bytes!("../../assets/voyage/surface/strata.png");
    let mut image = planets::decode(bytes, "png", false, true)?;
    image.texture_view_descriptor = Some(TextureViewDescriptor {
        dimension: Some(TextureViewDimension::D2Array),
        ..default()
    });
    let sampler = image.sampler.get_or_init_descriptor();
    sampler.address_mode_v = ImageAddressMode::Repeat;
    sampler.anisotropy_clamp = 16;
    let grit = include_bytes!("../../assets/voyage/surface/grit.png");
    append(&mut image, planets::decode(grit, "png", false, true)?);
    Ok(image)
}

// One complete mip pyramid per slice, in wgpu LayerMajor order. Keep the
// linear normals separate from sRGB colour and share the anisotropic sampler.
fn scans(srgb: bool) -> Result<Image, bevy::image::TextureError> {
    macro_rules! scan {
        ($base:literal) => {{
            let bytes: &[u8] = if srgb {
                include_bytes!(concat!("../../assets/voyage/surface/", $base, "_diff.jpg"))
            } else {
                include_bytes!(concat!(
                    "../../assets/voyage/surface/",
                    $base,
                    "_nor_gl.jpg"
                ))
            };
            planets::decode(bytes, "jpg", srgb, true)?
        }};
    }
    let mut stack = if srgb {
        scan!("grass_ground")
    } else {
        weathering()?
    };
    let count = stack.texture_descriptor.size.depth_or_array_layers as usize;
    let data = stack.data.as_mut().unwrap();
    data.reserve_exact(data.len() / count * if srgb { 4 } else { 7 });
    if !srgb {
        append(&mut stack, scan!("grass_ground"));
    }
    append(&mut stack, scan!("forest_ground_04"));
    append(&mut stack, scan!("rock_face_03"));
    append(&mut stack, scan!("snow_02"));
    append(&mut stack, scan!("aerial_grass_rock"));
    if !srgb {
        // One filtered lookup carries the unresolved forest, or the
        // fracture field on ice. Neither needs another material binding.
        let field = include_bytes!("../../assets/voyage/surface/biomes.png");
        append(&mut stack, planets::decode(field, "png", false, true)?);
        let catchment = include_bytes!("../../assets/voyage/surface/catchment.png");
        append(&mut stack, planets::decode(catchment, "png", false, true)?);
    }
    Ok(stack)
}

// The opaque non-Earth meshes have a spare vertex colour channel. Encode
// height above the reference sphere there after blending the ring edges.
// Keep this paired with the decode in strata.wesl.
pub(super) fn encode_height(h: f64) -> f32 {
    (0.5 + h / 65536.).clamp(0., 1.) as f32
}

// Use two oblique projections of body-fixed Cartesian coordinates. No wrapping
// angles at the date line or poles. The shader rotates and mixes the octaves.
const REGION_SPAN: f64 = 49_152.;
fn region(point: DVec3) -> [f32; 2] {
    let k = 1. / REGION_SPAN;
    [
        ((point.x + point.z * 0.609375) * k) as f32,
        ((point.y - point.z * 0.828125) * k) as f32,
    ]
}

// Match the wind in terrain::geology::mars on the reference sphere. Removing
// whole tiles before conversion to f32 preserves millimetres of precision in
// the inner rings. Subtract the same integer from every vertex in the patch.
const WIND: DVec3 = DVec3::new(0.49, -0.23, 0.841);
fn mars_region(point: DVec3, radius: f64, tile: f64) -> [f32; 2] {
    let p = point.normalize() * radius;
    [
        (p.dot(WIND) / REGION_SPAN - tile) as f32,
        ((p.y + p.z * 0.2734375) / REGION_SPAN) as f32,
    ]
}

pub(super) fn map(mut mesh: Mesh, origin: Position) -> Mesh {
    let frame = origin.frame();
    let center = origin.up * origin.radius();
    let tile = (center.dot(WIND) / REGION_SPAN).round();
    let coords: Vec<_> = mesh
        .attribute(Mesh::ATTRIBUTE_POSITION)
        .unwrap()
        .as_float3()
        .unwrap()
        .iter()
        .map(|&p| {
            let point = center + frame * Vec3::from_array(p).as_dvec3();
            if origin.body == 4 {
                mars_region(point, origin.radius(), tile)
            } else {
                region(point)
            }
        })
        .collect();
    mesh.insert_attribute(Mesh::ATTRIBUTE_UV_1, coords);
    mesh
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn atlas_fades_out_above_local_relief_without_projecting_clouds() {
        for body in 0..5 {
            let mut p = Position::anchor(body);
            p.altitude = [5900., 0., 9900., 11_900., 22_900.][body];
            assert_eq!(atlas_weight(p), 0.);
            let mut previous = 0.;
            while p.altitude < 80_000. {
                let w = atlas_weight(p);
                assert!((previous..=1.).contains(&w));
                assert!(w - previous < 0.008);
                assert!(body != 1 || w == 0.);
                previous = w;
                p.altitude += 100.;
            }
            assert_eq!(previous, if body == 1 { 0. } else { 1. });
        }
    }

    #[test]
    fn wet_bank_grain_stays_neutral_across_the_sand_mips() {
        // The river bars reuse the green channel of the base sand scan.
        // Check the response after sRGB sampling and clamping, including
        // the actual mip levels visible as an oblique bank recedes.
        let image = planets::decode(
            include_bytes!("../../assets/voyage/surface/coast_sand_01_diff.jpg"),
            "jpg",
            true,
            true,
        )
        .unwrap();
        let levels = image.texture_descriptor.mip_level_count;
        let width = image.width() as usize;
        let pixels = image.data.unwrap();
        let response: [f64; 256] = std::array::from_fn(|v| {
            let c = v as f64 / 255.;
            let linear = if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            };
            ((linear - 0.174) * 4.6).clamp(-0.66, 1.04)
        });
        let mut start = 0;
        let mut previous = f64::INFINITY;
        for mip in 0..levels {
            let count = (width >> mip).pow(2);
            let end = start + 4 * count;
            let mut sum = 0.;
            let mut squares = 0.;
            for pixel in pixels[start..end].chunks_exact(4) {
                let grain = response[usize::from(pixel[1])];
                sum += grain;
                squares += grain * grain;
            }
            let bias = sum / count as f64;
            let contrast = (squares / count as f64 - bias * bias).max(0.).sqrt();
            assert!(bias.abs() < 0.012, "bank mip {mip} bias {bias}");
            assert!(
                contrast <= previous + 0.002,
                "bank mip {mip} contrast {contrast}"
            );
            if mip == 0 {
                assert!((0.16..0.29).contains(&contrast));
            }
            previous = contrast;
            start = end;
        }
        assert_eq!(start, pixels.len());
    }

    #[test]
    fn earth_scans_share_the_same_mip_layout() {
        let mut mineral = weathering().unwrap();
        let sampler = mineral.sampler.get_or_init_descriptor();
        assert_eq!(sampler.address_mode_u, ImageAddressMode::Repeat);
        assert_eq!(sampler.address_mode_v, ImageAddressMode::Repeat);
        assert_eq!(sampler.mipmap_filter, bevy::image::ImageFilterMode::Linear);
        assert_eq!(sampler.anisotropy_clamp, 16);
        assert_eq!(mineral.texture_descriptor.size.depth_or_array_layers, 2);
        // The final grain mip must remain close to neutral in all four
        // channels to avoid tilting or brightening unresolved dust.
        let data = mineral.data.as_ref().unwrap();
        assert!(data[data.len() - 4..].iter().all(|v| v.abs_diff(128) <= 5));
        assert_eq!(
            mineral.texture_view_descriptor.unwrap().dimension,
            Some(TextureViewDimension::D2Array)
        );
        for srgb in [true, false] {
            let image = scans(srgb).unwrap();
            let layers = if srgb { 5 } else { 9 };
            assert_eq!(image.texture_descriptor.size.depth_or_array_layers, layers);
            assert_eq!(image.texture_descriptor.mip_level_count, 11);
            assert_eq!(image.texture_descriptor.format.is_srgb(), srgb);
            let pixels = image.data.unwrap();
            assert_eq!(pixels.len(), layers as usize * 4 * ((1 << 22) - 1) / 3);
            // The shader retires each pair to the final filtered texel.
            // Flag replacement scans and colour-space changes that would
            // leave a visible brightness or normal step at that handoff.
            let stride = pixels.len() / layers as usize;
            let swatches = [
                ([111, 98, 64], [129, 129]),
                ([109, 93, 72], [128, 128]),
                ([133, 107, 82], [132, 128]),
                ([167, 167, 168], [148, 148]),
                ([115, 99, 47], [128, 129]),
            ];
            for (i, (rgb, slope)) in swatches.iter().enumerate() {
                let end = (i + if srgb { 1 } else { 3 }) * stride;
                let mean = &pixels[end - 4..end];
                let expected: &[u8] = if srgb { rgb } else { slope };
                for (&value, &target) in mean.iter().zip(expected) {
                    assert!(
                        value.abs_diff(target) <= 1,
                        "scan {i}, sRGB {srgb}: {mean:?}"
                    );
                }
            }
            if !srgb {
                assert!(pixels.starts_with(mineral.data.as_ref().unwrap()));
                // The coarsest canopy texel has no preferred slope and
                // averages to a dense crown with only sparse ice cracks.
                let end = pixels.len() / layers as usize * 8;
                let last = &pixels[end - 4..end];
                let flow = &pixels[pixels.len() - 4..];
                assert!(flow[..3].iter().all(|v| v.abs_diff(128) < 6));
                assert!((92..=134).contains(&flow[3]));
                assert!(last[..2].iter().all(|v| v.abs_diff(128) < 5));
                assert!((90..=192).contains(&last[2]));
                assert!((1..=45).contains(&last[3]));
            }
        }
    }
    #[test]
    fn regional_texture_follows_the_crust_through_a_rebase() {
        let a = Position::anchor(2);
        let x = a.world();
        let mut b = a;
        b.advance(DVec3::X * 1270.);
        let sample = |p: Position| {
            let local = p.frame().transpose() * (x - p.up * p.radius());
            region(p.up * p.radius() + p.frame() * local)
        };
        assert_eq!(sample(a), sample(b));
        assert_ne!(region(x), region(x + DVec3::Y * 205.));
    }

    #[test]
    fn ripple_phase_survives_martian_elevation_and_tile_changes() {
        let radius = Position::anchor(4).radius();
        for lat in [-89.9, -13.6, 18.65, 87.2] {
            let n = nav::normal(lat, -133.8);
            let expected = (n * radius).dot(WIND);
            for height in [-7400., 0., 21_000.] {
                for tile in [
                    (expected / REGION_SPAN).floor(),
                    (expected / REGION_SPAN).ceil(),
                ] {
                    let uv = mars_region(n * (radius + height), radius, tile);
                    let metres = (tile + f64::from(uv[0])) * REGION_SPAN;
                    assert!((metres - expected).abs() < 0.002);
                }
            }
        }
    }
}
