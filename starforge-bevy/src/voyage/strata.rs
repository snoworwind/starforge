//! UV0 follows the stable terrain chart. Earth uses UV1 for elevation and
//! ecology, the other bodies use UV1 for regional geology.
use super::*;
use bevy::{
    image::ImageAddressMode,
    pbr::{ExtendedMaterial, MaterialExtension, MaterialPlugin},
    render::render_resource::AsBindGroup,
    shader::ShaderRef,
};

#[derive(Asset, TypePath, AsBindGroup, Debug, Clone)]
pub(super) struct Layers {
    #[texture(101)]
    #[sampler(102)]
    weathering: Handle<Image>,
    #[texture(103, dimension = "2d_array")]
    diffuse: Option<Handle<Image>>,
    #[texture(104, dimension = "2d_array")]
    normals: Option<Handle<Image>>,
    #[uniform(105)]
    earth: u32,
}

impl MaterialExtension for Layers {
    fn fragment_shader() -> ShaderRef {
        "voyage/surface/strata.wesl".into()
    }
}

pub(super) type Crust = ExtendedMaterial<StandardMaterial, Layers>;

pub(super) fn install(app: &mut App) {
    app.add_plugins(MaterialPlugin::<Crust>::default());
    terrain::install(app);
}

impl Layers {
    pub(super) fn load(server: &AssetServer) -> Self {
        let weathering = server.add_async(async {
            let bytes = include_bytes!("../../assets/voyage/surface/strata.png");
            let mut image = planets::decode(bytes, "png", false, true)?;
            let sampler = image.sampler.get_or_init_descriptor();
            sampler.address_mode_v = ImageAddressMode::Repeat;
            sampler.anisotropy_clamp = 8;
            Ok::<_, bevy::image::TextureError>(image)
        });
        Self {
            weathering,
            diffuse: None,
            normals: None,
            earth: 0,
        }
    }

    pub(super) fn for_body(&mut self, server: &AssetServer, body: usize) -> Self {
        if body != 2 {
            return Self {
                weathering: self.weathering.clone(),
                diffuse: None,
                normals: None,
                earth: 0,
            };
        }
        if self.diffuse.is_none() {
            self.diffuse = Some(server.add_async(async { scans(true) }));
            self.normals = Some(server.add_async(async { scans(false) }));
            self.earth = 1;
        }
        self.clone()
    }

    pub(super) fn texture_ids(&self, ids: &mut Vec<AssetId<Image>>) {
        ids.push(self.weathering.id());
        ids.extend(self.diffuse.iter().chain(&self.normals).map(|h| h.id()));
    }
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
    let mut stack = scan!("grass_ground");
    for tile in [
        scan!("forest_ground_04"),
        scan!("rock_face_03"),
        scan!("snow_02"),
        scan!("aerial_grass_rock"),
    ] {
        assert_eq!(stack.texture_descriptor.size.width, tile.width());
        assert_eq!(stack.texture_descriptor.size.height, tile.height());
        stack.data.as_mut().unwrap().extend(tile.data.unwrap());
        stack.texture_descriptor.size.depth_or_array_layers += 1;
    }
    Ok(stack)
}

// Use two oblique projections of body-fixed Cartesian coordinates. No wrapping
// angles at the date line or poles. The shader rotates and mixes the octaves.
fn region(point: DVec3) -> [f32; 2] {
    let k = 1. / 49152.;
    [
        ((point.x + point.z * 0.609375) * k) as f32,
        ((point.y - point.z * 0.828125) * k) as f32,
    ]
}

pub(super) fn map(mut mesh: Mesh, origin: Position) -> Mesh {
    let frame = origin.frame();
    let center = origin.up * origin.radius();
    let coords: Vec<_> = mesh
        .attribute(Mesh::ATTRIBUTE_POSITION)
        .unwrap()
        .as_float3()
        .unwrap()
        .iter()
        .map(|&p| region(center + frame * Vec3::from_array(p).as_dvec3()))
        .collect();
    mesh.insert_attribute(Mesh::ATTRIBUTE_UV_1, coords);
    mesh
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn earth_scans_share_the_same_mip_layout() {
        for srgb in [true, false] {
            let image = scans(srgb).unwrap();
            assert_eq!(image.texture_descriptor.size.depth_or_array_layers, 5);
            assert_eq!(image.texture_descriptor.mip_level_count, 11);
            assert_eq!(image.data.unwrap().len(), 5 * 4 * ((1 << 22) - 1) / 3);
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
}
