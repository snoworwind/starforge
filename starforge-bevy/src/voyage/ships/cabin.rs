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
    // White and red lamp circuits, independent LCD gain, finish selector.
    #[uniform(101)]
    levels: Vec4,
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

fn cabin_levels(on: bool, night: bool, gain: f32) -> Vec3 {
    Vec3::new(
        if on && !night { 1. } else { 0. },
        if on && night { 1. } else { 0. },
        gain,
    )
}

fn switches(
    flight: Res<Flight>,
    surfaces: Query<&MeshMaterial3d<Cabin>>,
    mut materials: ResMut<Assets<Cabin>>,
) {
    let panel = &flight.avionics;
    let levels = cabin_levels(panel.lights, panel.night, panel.screen_gain());
    for handle in &surfaces {
        if let Some(m) = materials.get(&handle.0)
            && m.extension.levels.truncate() != levels
        {
            let next = levels.extend(m.extension.levels.w);
            if let Some(mut m) = materials.get_mut(&handle.0) {
                m.extension.levels = next;
            }
        }
    }
}

pub(super) fn extended(part: usize) -> bool {
    matches!(part, GLASS | UPHOLSTERY..=CABIN_CARBON)
}

// Keep the GLB's maps and metre-scale projections. The exposed nickel
// and carbon use the same images as the hull, but different finishes.
pub(super) fn finish(part: usize, server: &AssetServer) -> Option<Cabin> {
    // A negative selector separates the one transparent draw from
    // the opaque fittings, but keeps the lamp circuit uniforms in sync.
    if part == GLASS {
        return Some(ExtendedMaterial {
            base: glazing(server, AlphaMode::Blend, true),
            extension: CabinLighting {
                levels: cabin_levels(true, false, 1.).extend(-1.),
            },
        });
    }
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
            levels: cabin_levels(true, false, 1.).extend(kind),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn instrument_gain_is_independent_of_both_lamp_circuits() {
        for gain in [0., 0.13, 0.25, 0.52, 1.] {
            for night in [true, false] {
                assert_eq!(cabin_levels(false, night, gain), Vec3::Z * gain);
                let lit = cabin_levels(true, night, gain);
                assert_eq!(lit.z, gain);
                assert_eq!(lit.truncate(), if night { Vec2::Y } else { Vec2::X });
            }
        }
    }
}
