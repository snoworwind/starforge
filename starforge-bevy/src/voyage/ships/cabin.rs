//! Interior PBR shares the ship's indexed meshes and mip chains. The
//! camera's world environment stays untouched, including through the glass.
use super::*;
use bevy::{
    pbr::{ExtendedMaterial, MaterialExtension, MaterialPlugin},
    render::render_resource::AsBindGroup,
    shader::ShaderRef,
};

#[derive(Asset, TypePath, AsBindGroup, Debug, Clone)]
pub(in crate::voyage) struct CabinLighting {
    // RGB is the exposure-compensated strip light, w identifies the finish.
    #[uniform(101)]
    strip: Vec4,
}

impl MaterialExtension for CabinLighting {
    fn fragment_shader() -> ShaderRef {
        "voyage/ships/cabin.wesl".into()
    }
}

pub(in crate::voyage) type Cabin = ExtendedMaterial<StandardMaterial, CabinLighting>;

pub(in crate::voyage) fn install(app: &mut App) {
    app.add_plugins(MaterialPlugin::<Cabin>::default())
        .add_systems(
            Update,
            switches
                .after(super::super::lighting::animate)
                .run_if(in_state(crate::GameState::Voyage)),
        );
}

fn strip_light(on: bool, night: bool) -> Vec3 {
    if !on {
        Vec3::ZERO
    } else if night {
        Vec3::new(0.59, 0.042, 0.012)
    } else {
        Vec3::new(0.94, 0.97, 1.)
    }
}

fn switches(
    flight: Res<Flight>,
    surfaces: Query<&MeshMaterial3d<Cabin>>,
    mut materials: ResMut<Assets<Cabin>>,
) {
    let panel = &flight.avionics;
    let rgb = strip_light(panel.lights, panel.night);
    for handle in &surfaces {
        if let Some(m) = materials.get(&handle.0)
            && m.extension.strip.truncate() != rgb
        {
            let next = rgb.extend(m.extension.strip.w);
            if let Some(mut m) = materials.get_mut(&handle.0) {
                m.extension.strip = next;
            }
        }
    }
}

// Keep the GLB's maps and metre-scale projections. The exposed nickel
// and carbon use the same images as the hull, but different finishes.
pub(super) fn finish(part: usize, server: &AssetServer) -> Option<Cabin> {
    let (name, metallic, roughness, reflectance, kind) = match part {
        UPHOLSTERY => ("upholstery", 0., 1., 0.32, 0.),
        LINER => ("enamel", 1., 1.10, 0.43, 1.),
        FLOOR => ("tread", 1., 0.94, 0.40, 2.),
        CABIN_METAL => ("alloy", 0.84, 0.87, 0.52, 3.),
        CABIN_CARBON => ("fibre", 0., 1.08, 0.39, 4.),
        _ => return None,
    };
    let map = |suffix: &str| {
        image(
            server,
            format!("voyage/ships/{name}_{suffix}.png"),
            suffix == "base",
        )
    };
    let orm = map("orm");
    Some(ExtendedMaterial {
        base: StandardMaterial {
            base_color_texture: Some(map("base")),
            metallic_roughness_texture: Some(orm.clone()),
            occlusion_texture: Some(orm),
            normal_map_texture: Some(map("normal")),
            metallic,
            perceptual_roughness: roughness,
            reflectance,
            ..default()
        },
        extension: CabinLighting {
            strip: strip_light(true, false).extend(kind),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn strips_follow_power_and_red_watch() {
        assert_eq!(strip_light(false, false), Vec3::ZERO);
        assert_eq!(strip_light(false, true), Vec3::ZERO);
        let white = strip_light(true, false);
        let red = strip_light(true, true);
        assert!(white.min_element() > 0.9 && white.max_element() <= 1.);
        assert!(red.x > red.y * 10. && red.max_element() < white.min_element());
    }
}
