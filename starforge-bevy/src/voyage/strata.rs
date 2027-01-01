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

// Occupied eight-metre cells around the waterline of the rendered
// patch. Reuse the signed bed already sampled by the worker, including
// the refined beach vertices. No extra height queries or texture loads.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Shore {
    // Chart centre in metres, hour phase, coast present.
    origin: Vec4,
    rows: [UVec4; 8],
}

impl Shore {
    pub(super) fn from_ground(mesh: &Mesh, phase: Vec2) -> Self {
        use bevy::mesh::VertexAttributeValues::Float32x2;
        let (Some(Float32x2(uv)), Some(Float32x2(bed))) = (
            mesh.attribute(Mesh::ATTRIBUTE_UV_0),
            mesh.attribute(Mesh::ATTRIBUTE_UV_1),
        ) else {
            return Self::default();
        };
        Self::from_samples(uv, bed, phase)
    }

    fn from_samples(uv: &[[f32; 2]], bed: &[[f32; 2]], phase: Vec2) -> Self {
        // Snap to the same lattice on either side of a chart exchange.
        // 2304 metres is an exact multiple of the cell width.
        let centre = (phase / 8.).round() * 8.;
        let mut water = [0_u32; 32];
        let mut wet = false;
        let mut dry = false;
        for (&[x, z], &[h, _]) in uv.iter().zip(bed) {
            if h.abs() > 8. {
                continue;
            }
            // Undo the height-dependent displacement in terrain::build_patch.
            let p = Vec2::new(x, z) * 6. - Vec2::new(0.09, 0.12) * h - centre;
            if p.abs().max_element() >= 128. {
                continue;
            }
            if h < 0. {
                // At a grid line, undoing the UV displacement can lose
                // one or two float ulps after a chart wrap. Use the same
                // upper cell on either side within half a millimetre.
                let cell = ((p + (128. + 1. / 2048.)) / 8.)
                    .as_uvec2()
                    .min(UVec2::splat(31));
                water[cell.y as usize] |= 1 << cell.x;
                wet = true;
            } else {
                dry = true;
            }
        }
        if !wet || !dry {
            return Self::default();
        }
        let mut rows = [UVec4::ZERO; 8];
        // Expand by one cell on each side of a real water sample.
        // The fragment shader interpolates between cell centres.
        for i in 1..31 {
            let line = water[i - 1] | water[i] | water[i + 1];
            rows[i / 4][i % 4] = line | (line << 1) | (line >> 1);
        }
        Self {
            origin: centre.extend(0.).extend(1.),
            rows,
        }
    }

    fn at(mut self, utc: f64) -> Self {
        if self.origin.w > 0. {
            self.origin.z = utc.rem_euclid(3600.) as f32 / 3600.;
        }
        self
    }
}

#[derive(Clone, Copy, Debug, ShaderType)]
struct Survey {
    // Body index, reference radius, atlas weight and relative exposure.
    surface: Vec4,
    spin: Vec4,
    waves: Vec4,
    shore: Vec4,
    water: [UVec4; 8],
    // Incoming mask centre, blend fraction and presence flag.
    incoming: Vec4,
    next_water: [UVec4; 8],
}

impl Survey {
    fn local(body: usize) -> Self {
        Self {
            surface: Vec4::new(body as f32, BODIES[body].radius as f32, 0., 1.),
            spin: Vec4::W,
            shore: Vec4::ZERO,
            water: [UVec4::ZERO; 8],
            incoming: Vec4::ZERO,
            next_water: [UVec4::ZERO; 8],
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
        9.. => {
            let start = terrain::transition_start(eye);
            (start * 0.12, start * 0.62)
        }
        _ => return 0.,
    };
    ease(((eye.altitude - low) / (high - low)).clamp(0., 1.)) as f32
}

// Use the same inverse tangent frame as the local globe in scene::sync.
// A cold start below the atlas fade still needs the latitude of each
// fragment. Neither an unloaded globe nor a missing sand chart may
// leave the zenith pointing at the north pole.
fn local_spin(eye: Position) -> Vec4 {
    let tangent = Quat::from_mat3(&eye.frame().transpose().as_mat3());
    Vec4::from_array(tangent.inverse().to_array())
}

// A spin update every ~340 m on Mars bounds the error in the
// analytic ripple direction to 0.006 degrees without re-uploading a
// material for each step. q and -q denote the same rotation.
fn stale_wind_chart(a: Vec4, b: Vec4) -> bool {
    (a - b).length_squared().min((a + b).length_squared()) > 2.5e-9
}

fn approach(
    pass: Res<Passport>,
    server: Res<AssetServer>,
    ground: Res<terrain::Ground>,
    globes: Query<(&planets::Body, &planets::Atlas, &planets::Sunlight)>,
    mut surfaces: ResMut<Assets<Crust>>,
    mut previous: Local<Option<AssetId<Crust>>>,
) {
    let eye = ground.pads.eye(&pass.log);
    let weight = atlas_weight(eye);
    let spin = local_spin(eye);
    // The atlas also updates the spin on approach. Wind transport
    // needs a frame even before the atlas arrives or after release.
    if eye.body == 4
        && let Some(id) = ground.surface_id(4)
        && let Some(material) = surfaces.get(id)
        && stale_wind_chart(material.extension.survey.spin, spin)
        && let Some(mut material) = surfaces.get_mut(id)
    {
        material.extension.survey.spin = spin;
    }
    if eye.body == 2
        && let Some(id) = ground.surface_id(2)
        && let Some(material) = surfaces.get(id)
    {
        let survey = material.extension.survey;
        let waves = ground.sand_waves().unwrap_or(survey.waves);
        let (current, next, weight) = ground.shore_masks();
        let mut shore = current.at(pass.log.utc);
        // Keep one clock, including when a coast first appears.
        if next.origin.w > 0. && shore.origin.w == 0. {
            shore.origin.z = next.at(pass.log.utc).origin.z;
        }
        let incoming = next.origin.with_z(weight);
        if (survey.spin != spin
            || survey.waves != waves
            || survey.shore != shore.origin
            || survey.water != shore.rows
            || survey.incoming != incoming
            || survey.next_water != next.rows)
            && let Some(mut material) = surfaces.get_mut(id)
        {
            let survey = &mut material.extension.survey;
            survey.spin = spin;
            survey.waves = waves;
            survey.shore = shore.origin;
            survey.water = shore.rows;
            survey.incoming = incoming;
            survey.next_water = next.rows;
        }
    }
    // Bind only a loaded atlas for the current world. Releasing it on a
    // change of body also lets the globe unload during a jump.
    let active = if weight > 0.
        && eye.altitude < 125_000.
        && let Some(id) = ground.surface_id(eye.body)
    {
        globes.iter().find_map(|(body, atlas, sunlight)| {
            let image = &atlas.0[0];
            if body.0 != eye.body || !server.is_loaded_with_dependencies(image.id()) {
                return None;
            }
            Some((id, image, sunlight.irradiance))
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
    let Some((id, image, flux)) = active else {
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

// Only the airless worlds need the second, blocky ejecta scan.
// Keep those two arrays shared across lunar and Mercurian visits.
#[derive(Default)]
pub(super) struct GrainCache {
    dust: Option<Handle<Image>>,
    airless: Option<(Handle<Image>, Handle<Image>)>,
}

impl Layers {
    pub(super) fn load(server: &AssetServer, body: usize, grain: &mut GrainCache) -> Self {
        let (relief, diffuse) = match body {
            2 => (
                server.add_async(async { scans(false) }),
                Some(server.add_async(async { scans(true) })),
            ),
            0 | 3 | 9.. => {
                let (normal, colour) = grain.airless.get_or_insert_with(|| {
                    (
                        server.add_async(async { airless(false) }),
                        server.add_async(async { airless(true) }),
                    )
                });
                (normal.clone(), Some(colour.clone()))
            }
            _ => (
                grain
                    .dust
                    .get_or_insert_with(|| server.add_async(async { weathering(2) }))
                    .clone(),
                None,
            ),
        };
        Self {
            relief,
            diffuse,
            survey: Survey::local(body),
            atlas: None,
        }
    }

    pub(super) fn texture_ids(&self, ids: &mut Vec<AssetId<Image>>) {
        ids.push(self.relief.id());
        ids.extend(self.diffuse.iter().chain(&self.atlas).map(|h| h.id()));
    }
}

pub(super) fn append(array: &mut Image, tile: Image) {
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
fn weathering(total_layers: usize) -> Result<Image, bevy::image::TextureError> {
    let bytes = include_bytes!("../../assets/voyage/surface/strata.png");
    let mut image = planets::decode(bytes, "png", false, true)?;
    image.texture_view_descriptor = Some(TextureViewDescriptor {
        dimension: Some(TextureViewDimension::D2Array),
        ..default()
    });
    let sampler = image.sampler.get_or_init_descriptor();
    sampler.address_mode_v = ImageAddressMode::Repeat;
    sampler.anisotropy_clamp = 16;
    // Reserve the final array before appending grit. Earth now has
    // eleven layers and otherwise grows the buffer twice on first use.
    let data = image.data.as_mut().unwrap();
    data.reserve_exact(data.len() * (total_layers - 1));
    let grit = include_bytes!("../../assets/voyage/surface/grit.png");
    append(&mut image, planets::decode(grit, "png", false, true)?);
    Ok(image)
}

// Rows 0/1 of the colour array pair with rows 2/3 of the linear
// array. Keep the OpenGL scan orientation until the shader projects
// both slopes through the physical Jacobian of the warped chart.
fn airless(srgb: bool) -> Result<Image, bevy::image::TextureError> {
    if !srgb {
        let mut layers = weathering(4)?;
        for bytes in [
            include_bytes!("../../assets/voyage/surface/moon_01_nor_gl.jpg").as_slice(),
            include_bytes!("../../assets/voyage/surface/rock_boulder_dry_nor_gl.jpg").as_slice(),
        ] {
            append(
                &mut layers,
                planets::signed_mips(planets::unfiltered(bytes, "jpg", false)?),
            );
        }
        return Ok(layers);
    }
    let lunar = include_bytes!("../../assets/voyage/surface/moon_01_diff.jpg");
    let blocks = include_bytes!("../../assets/voyage/surface/rock_boulder_dry_diff.jpg");
    let mut colour = planets::decode(lunar, "jpg", true, true)?;
    colour.texture_view_descriptor = Some(TextureViewDescriptor {
        dimension: Some(TextureViewDimension::D2Array),
        ..default()
    });
    append(&mut colour, planets::decode(blocks, "jpg", true, true)?);
    Ok(colour)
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
        let mut grass = scan!("grass_ground");
        let data = grass.data.as_mut().unwrap();
        data.reserve_exact(data.len() * 4);
        grass
    } else {
        weathering(11)?
    };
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
        for bytes in [
            include_bytes!("../../assets/voyage/surface/loam.png").as_slice(),
            include_bytes!("../../assets/voyage/surface/gneiss.png").as_slice(),
        ] {
            let surface = planets::unfiltered(bytes, "png", false)?;
            append(&mut stack, planets::signed_mips(surface));
        }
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
// units of 3072 m keeps the 9.375 cm wave phase accurate to a tenth
// of a millimetre at a chart cut. One offset for the entire patch.
// The shader restores the 49 km regional chart using the coarse spin.
const WIND: DVec3 = DVec3::new(0.49, -0.23, 0.841);
// The secondary projection is nearly orthogonal to the primary
// one. Keep both axes precise as either can carry fine ripples.
fn wind_origin(value: f64) -> f64 {
    (value * 16.).round() / 16.
}

fn mars_chart(p: DVec3) -> [f64; 2] {
    [
        p.dot(WIND) / REGION_SPAN,
        (p.y + p.z * 0.2734375) / REGION_SPAN,
    ]
}

fn mars_region(point: DVec3, radius: f64, tile: [f64; 2]) -> [f32; 2] {
    let uv = mars_chart(point.normalize() * radius);
    [(uv[0] - tile[0]) as f32, (uv[1] - tile[1]) as f32]
}

pub(super) fn map(mut mesh: Mesh, origin: Position) -> Mesh {
    let frame = origin.frame();
    let center = origin.up * origin.radius();
    let tile = mars_chart(center).map(wind_origin);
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
    fn tide_requires_actual_nearby_water_and_survives_both_wraps() {
        let at = |phase: Vec2, water: f32| {
            let heights = [[water, 0.], [0.27, 0.]];
            let uv = heights.map(|[h, _]| {
                ((phase + Vec2::new(1., -1.) + Vec2::new(0.09, 0.12) * h) / 6.).to_array()
            });
            Shore::from_samples(&uv, &heights, phase)
        };
        let dry = at(Vec2::ZERO, 0.0001);
        assert_eq!(dry.at(42.), Shore::default());
        let coast = at(Vec2::ZERO, -0.02);
        assert_eq!(coast.at(-0.5), coast.at(3599.5));
        assert_eq!(coast.at(3600.), coast);
        assert_eq!(coast.rows, at(Vec2::new(2304., -2304.), -0.02).rows);
        // The depth used by bed() in the last submerged half-cell.
        // In particular exercise samples exactly on a cell boundary.
        let edge = |phase: Vec2| {
            let bed = [[-0.2, 0.], [0.25, 0.]];
            let uv = bed.map(|[h, _]| ((phase + Vec2::new(0.09, 0.12) * h) / 6.).to_array());
            Shore::from_samples(&uv, &bed, phase)
        };
        let expected = edge(Vec2::ZERO);
        for x in -144..144 {
            let phase = Vec2::new(x as f32, -x as f32) * 8.;
            assert_eq!(edge(phase).rows, expected.rows);
        }
        let row = 0b111 << 15;
        for y in 0..32 {
            assert_eq!(
                coast.rows[y / 4][y % 4],
                if (14..=16).contains(&y) { row } else { 0 }
            );
        }
    }

    #[test]
    fn local_latitude_survives_a_cold_surface_start_without_the_atlas() {
        for (lat, lon) in [
            (-3.1491, -62.133),
            (68., 179.99),
            (-57., -179.99),
            (90., 5.),
            (-90., 6.),
        ] {
            let mut eye = Position::anchor(2);
            eye.altitude = 34.;
            eye.up = nav::normal(lat, lon);
            let east = nav::east(eye.up);
            assert_eq!(atlas_weight(eye), 0.);
            for a in [0., 0.48_f64, 2.31, -1.74] {
                eye.east = east * a.cos() + eye.up.cross(east) * a.sin();
                let q = local_spin(eye);
                for up in [Vec3::Y, Vec3::new(0.03, 1., -0.06).normalize()] {
                    // Same quaternion expansion as planet_axis in strata.wesl.
                    let n = up + 2. * q.xyz().cross(q.xyz().cross(up) + q.w * up);
                    let expected = (eye.frame() * up.as_dvec3()).as_vec3();
                    assert!(n.distance(expected) < 1e-6);
                }
            }
        }
    }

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
            for pixel in pixels[start..end].as_chunks::<4>().0 {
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
    fn airless_scans_keep_their_pigment_and_slope_pairs() {
        let stride = 4 * ((1 << 22) - 1) / 3;
        for colour in [true, false] {
            let image = airless(colour).unwrap();
            assert_eq!(image.texture_descriptor.format.is_srgb(), colour);
            assert_eq!(image.texture_descriptor.mip_level_count, 11);
            let layers = if colour { 2 } else { 4 };
            assert_eq!(image.texture_descriptor.size.depth_or_array_layers, layers);
            assert_eq!(
                image.texture_view_descriptor.unwrap().dimension,
                Some(TextureViewDimension::D2Array)
            );
            let data = image.data.unwrap();
            assert_eq!(data.len(), stride * layers as usize);
            let last = |i: usize| &data[stride * i - 4..stride * i];
            if colour {
                assert!(last(1)[0].abs_diff(126) < 5 && last(2)[0].abs_diff(170) < 5);
            } else {
                for i in [3, 4] {
                    assert!(last(i)[..2].iter().all(|v| v.abs_diff(128) <= 4));
                    assert!(last(i)[2] > 238);
                }
            }
        }
    }

    #[test]
    fn earth_scans_share_the_same_mip_layout() {
        let mut mineral = weathering(2).unwrap();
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
            let layers = if srgb { 5 } else { 11 };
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
                let flow = &pixels[9 * stride - 4..9 * stride];
                assert!(flow[..3].iter().all(|v| v.abs_diff(128) < 6));
                assert!((92..=134).contains(&flow[3]));
                assert!(last[..2].iter().all(|v| v.abs_diff(128) < 5));
                assert!((90..=192).contains(&last[2]));
                assert!((1..=45).contains(&last[3]));
                // Signed relief, pigment and porosity must converge
                // without a colour cast or a tilt on distant faces.
                for layer in 9..=10 {
                    let end = (layer + 1) * stride;
                    // Loam is isotropic. The folded rock has stronger
                    // variation across its beds. Catch a transposed
                    // bake, a swapped pair or a flat placeholder.
                    let start = layer * stride;
                    let mut energy = [0i64; 2];
                    for px in pixels[start..start + 1024 * 1024 * 4]
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .step_by(31)
                    {
                        for axis in 0..2 {
                            energy[axis] += (i64::from(px[axis]) - 128).pow(2);
                        }
                    }
                    assert!(energy[0] > 10_000_000);
                    let ratio = energy[1] as f64 / energy[0] as f64;
                    let expected = if layer == 9 { 0.9..1.1 } else { 1.5..2.0 };
                    assert!(
                        expected.contains(&ratio),
                        "layer {layer}, energy {energy:?}"
                    );
                    let average = &pixels[end - 4..end];
                    assert!(
                        average.iter().all(|v| v.abs_diff(128) <= 1),
                        "{layer} {average:?}"
                    );
                }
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
    fn mars_wind_refresh_ignores_sign_changes_and_small_drifts() {
        let a = Vec4::W;
        let tilt = |angle| Vec4::from_array(Quat::from_rotation_y(angle).to_array());
        assert!(!stale_wind_chart(a, -a));
        assert!(!stale_wind_chart(a, tilt(0.00009)));
        assert!(stale_wind_chart(a, tilt(0.00011)));
        assert!(stale_wind_chart(a, -tilt(0.00011)));
    }

    #[test]
    fn martian_ripple_gradients_follow_the_spherical_chart_through_a_turn() {
        let mut eye = Position::anchor(4);
        let radius = eye.radius();
        let axes = [WIND, DVec3::new(0., 1., 0.2734375)];
        for (lat, lon) in [(-13.6, -69.7), (85., 179.99), (-90., -10.), (18.65, -133.8)] {
            eye.up = nav::normal(lat, lon);
            let east = nav::east(eye.up);
            for yaw in [-1.27_f64, 0., 2.11] {
                eye.east = east * yaw.cos() + eye.up.cross(east) * yaw.sin();
                let q = local_spin(eye);
                for h in [-7200., 0., 21700.] {
                    let p = eye.up * (radius + h);
                    for (k, axis) in axes.into_iter().enumerate() {
                        // Same conjugate as mars_wind in strata.wesl.
                        let a = axis.as_vec3();
                        let v = a + 2. * q.xyz().cross(q.xyz().cross(a) - q.w * a);
                        let gradient = (v - Vec3::Y * v.y) * (radius / (radius + h)) as f32;
                        for dir in [Vec3::X, Vec3::Y, Vec3::Z] {
                            let step = eye.frame() * dir.as_dvec3() * 0.5;
                            let at = |x: DVec3| mars_chart(x.normalize() * radius)[k];
                            let measured = (at(p + step) - at(p - step)) * REGION_SPAN;
                            assert!((gradient.dot(dir) - measured as f32).abs() < 2e-6);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn ripple_phase_survives_martian_elevation_and_tile_changes() {
        let radius = Position::anchor(4).radius();
        for lat in [-89.9, -13.6, 18.65, 87.2] {
            for lon in [-180., -133.8, -69.7, 0., 125., 180.] {
                let n = nav::normal(lat, lon);
                let expected = mars_chart(n * radius);
                for height in [-7400., 0., 21_000.] {
                    for x in [expected[0].floor(), expected[0].ceil()] {
                        for y in [expected[1].floor(), expected[1].ceil()] {
                            let uv = mars_region(n * (radius + height), radius, [x, y]);
                            for (axis, tile) in [x, y].into_iter().enumerate() {
                                let delta = tile + f64::from(uv[axis]) - expected[axis];
                                assert!((delta * REGION_SPAN).abs() < 0.002);
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn wind_subtiles_recover_the_regional_map_on_both_sides_of_a_cut() {
        let radius = Position::anchor(4).radius();
        for i in -1024..=1024 {
            for shift in [-30., -0.001, 0.001, 30.] {
                let x = (i as f64 + 0.5) / 16. + shift / REGION_SPAN;
                let tile = wind_origin(x);
                let residual = (x - tile) as f32;
                assert!(((tile + f64::from(residual) - x) * REGION_SPAN).abs() < 0.0001);
                for error in [-0.00011, 0., 0.00011] {
                    let estimate = (x + error * radius / REGION_SPAN) as f32;
                    let recovered = ((estimate - residual) * 16.).round() / 16.;
                    assert_eq!(f64::from(recovered), tile);
                }
            }
        }
    }

    #[test]
    fn crosswind_chart_stays_resolved_on_the_wind_axis() {
        let radius = Position::anchor(4).radius();
        for n in [
            WIND.normalize(),
            -WIND.normalize(),
            nav::normal(-13.6, -69.7),
        ] {
            let p = n * radius;
            let tile = mars_chart(p).map(f64::round);
            let cross = DVec3::new(0., 1., 0.2734375);
            let sample = |x| mars_region(p + cross * x, radius, tile);
            let a = sample(-0.05);
            let b = sample(0.05);
            let delta = |i: usize| f64::from(b[i] - a[i]) * REGION_SPAN;
            assert!(delta(0).abs() < 0.004);
            assert!((0.103..0.111).contains(&delta(1)));
        }
    }
}
