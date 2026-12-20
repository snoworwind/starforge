//! Terrain materials and the shared GPU curvature extension for distant land.
//!
//! The near terrain uses Bevy's built-in PBR pipeline: face shading and
//! glow-block brightness are carried per-vertex through the mesh `COLOR`
//! attribute (which Bevy's `StandardMaterial` multiplies into the base color
//! automatically when the mesh layout contains it), and the remaining effects
//! (far-mesh fade ring, altitude haze) are handled by CPU vertex alpha and
//! Bevy's native `DistanceFog` respectively. Distant LOD and fallback meshes
//! share a vertex extension so their planet curvature can follow continuously.

use crate::art::{ChannelClass, pbr};
use bevy::mesh::MeshVertexBufferLayoutRef;
use bevy::pbr::{ExtendedMaterial, MaterialExtension, MaterialPlugin, StandardMaterial};
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, ShaderType, SpecializedMeshPipelineError};
use bevy::shader::ShaderRef;

#[derive(ShaderType, Clone, Copy, Debug, Default, PartialEq)]
pub struct PlanetCurveUniform {
    pub center_radius: Vec4,
    pub profile: Vec4,
}

#[derive(Asset, TypePath, AsBindGroup, Debug, Clone, Default)]
pub struct PlanetCurveExtension {
    #[uniform(100)]
    pub curve: PlanetCurveUniform,
}

impl MaterialExtension for PlanetCurveExtension {
    fn vertex_shader() -> ShaderRef {
        "shaders/planet_curvature.wgsl".into()
    }

    fn prepass_vertex_shader() -> ShaderRef {
        "shaders/planet_curvature_prepass.wgsl".into()
    }

    fn specialize(
        _pipeline: &bevy::pbr::MaterialExtensionPipeline,
        _descriptor: &mut bevy::render::render_resource::RenderPipelineDescriptor,
        _layout: &MeshVertexBufferLayoutRef,
        _key: bevy::pbr::MaterialExtensionKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        Ok(())
    }
}

pub type CurvedTerrainMaterial = ExtendedMaterial<StandardMaterial, PlanetCurveExtension>;

/// Shared terrain material handles (one instance per world so the atlas
/// upload is shared by every chunk mesh).
#[derive(Resource, Clone)]
pub struct TerrainMaterials {
    pub solid: Handle<StandardMaterial>,
    pub cutout: Handle<StandardMaterial>,
    pub transparent: Handle<StandardMaterial>,
    pub emissive: Handle<StandardMaterial>,
    pub special: Handle<StandardMaterial>,
    pub water: Handle<StandardMaterial>,
    /// 远景模拟地形（顶点色直接作为地表色，无图集纹理——JS farMesh 同口径）。
    /// Vertex alpha is rewritten on the CPU every frame for the far-hole ring.
    pub far: Handle<CurvedTerrainMaterial>,
    /// Opaque, fully rough material for hierarchical LOD sections. Keeping it
    /// separate from `far` avoids transparent-section sorting seams.
    pub lod: Handle<CurvedTerrainMaterial>,
    pub atlas_image: Handle<Image>,
    /// B04 ORM atlas (R=occlusion 255, G=roughness, B=metallic), aligned with
    /// the albedo UV rects. Linear data, Nearest sampling so cells cannot
    /// bleed into each other.
    pub orm_atlas: Handle<Image>,
    /// Tangent-space normals aligned with the albedo and ORM atlases.
    pub normal_atlas: Handle<Image>,
}

impl TerrainMaterials {
    pub fn build(
        materials: &mut Assets<StandardMaterial>,
        curved_materials: &mut Assets<CurvedTerrainMaterial>,
        images: &mut Assets<Image>,
        atlas: &crate::textures::Atlas,
    ) -> Self {
        let atlas_image = images.add(atlas.terrain_image(ChannelClass::Albedo, atlas.to_image()));
        let orm_atlas =
            images.add(atlas.terrain_image(ChannelClass::LinearData, pbr::build_orm_atlas(atlas)));
        let normal_atlas =
            images.add(atlas.terrain_image(ChannelClass::Normal, pbr::build_normal_atlas(atlas)));
        let emission = images
            .add(atlas.terrain_image(ChannelClass::LinearData, pbr::build_emission_atlas(atlas)));
        let range = pbr::EMISSION_RANGE;
        let glow_scale = LinearRgba::rgb(range, range, range);

        let opaque_material = StandardMaterial {
            base_color_texture: Some(atlas_image.clone()),
            // `metallic`/`perceptual_roughness` multiply the ORM channels, so
            // the factors stay at 1.0 and the atlas carries the values.
            metallic_roughness_texture: Some(orm_atlas.clone()),
            normal_map_texture: Some(normal_atlas.clone()),
            metallic: 1.0,
            perceptual_roughness: 1.0,
            double_sided: false,
            cull_mode: Some(bevy::render::render_resource::Face::Back),
            ..default()
        };
        let solid = materials.add(opaque_material.clone());
        let cutout = materials.add(StandardMaterial {
            emissive_texture: Some(emission.clone()),
            emissive: glow_scale,
            alpha_mode: AlphaMode::Mask(0.4),
            double_sided: true,
            cull_mode: None,
            ..opaque_material.clone()
        });
        let transparent = materials.add(StandardMaterial {
            emissive_texture: Some(emission.clone()),
            emissive: glow_scale,
            alpha_mode: AlphaMode::Blend,
            double_sided: true,
            cull_mode: None,
            ..opaque_material.clone()
        });
        // The common opaque bucket incurs no extra texture fetch.
        let emissive = materials.add(StandardMaterial {
            emissive_texture: Some(emission),
            emissive: glow_scale,
            ..opaque_material.clone()
        });
        let special = materials.add(opaque_material);
        let water = materials.add(StandardMaterial {
            // The biome tint and alpha already live in the water mesh's vertex
            // colors. StandardMaterial multiplies them by base_color, so a
            // second tint here made pools almost black and halved their alpha.
            base_color: Color::WHITE,
            base_color_texture: Some(atlas_image.clone()),
            double_sided: true,
            cull_mode: None,
            alpha_mode: AlphaMode::Blend,
            // Dielectric ripples share the normal atlas and tangent stream.
            // The old blue metallic surface also turned volcanic pools dark.
            normal_map_texture: Some(normal_atlas.clone()),
            perceptual_roughness: 0.18,
            reflectance: 0.35,
            metallic: 0.0,
            ..default()
        });
        let far = curved_materials.add(ExtendedMaterial {
            base: StandardMaterial {
                base_color: Color::WHITE,
                double_sided: true,
                cull_mode: None,
                // RGB 来自顶点色，alpha 由 CPU 写入近景挖空环。
                alpha_mode: AlphaMode::Blend,
                ..default()
            },
            extension: PlanetCurveExtension::default(),
        });
        let lod = curved_materials.add(ExtendedMaterial {
            base: StandardMaterial {
                base_color: Color::WHITE,
                double_sided: true,
                cull_mode: None,
                perceptual_roughness: 1.0,
                reflectance: 0.1,
                ..default()
            },
            extension: PlanetCurveExtension::default(),
        });
        Self {
            solid,
            cutout,
            transparent,
            emissive,
            special,
            water,
            far,
            lod,
            atlas_image,
            orm_atlas,
            normal_atlas,
        }
    }
}

fn sync_planet_curve_materials(
    frame: Res<crate::planet_scale::PlanetVisualFrame>,
    handles: Option<Res<TerrainMaterials>>,
    mut materials: ResMut<Assets<CurvedTerrainMaterial>>,
) {
    let Some(handles) = handles else { return };
    let uniform = PlanetCurveUniform {
        center_radius: frame.center.extend(frame.radius),
        profile: Vec4::new(frame.datum_y, frame.flat_radius, frame.full_radius, 0.0),
    };
    for handle in [&handles.far, &handles.lod] {
        // Assets::get_mut queues a GPU material re-upload. A still camera
        // should not invalidate both curved materials every frame.
        if materials
            .get(handle)
            .is_some_and(|m| m.extension.curve != uniform)
            && let Some(mut material) = materials.get_mut(handle)
        {
            material.extension.curve = uniform;
        }
    }
}

/// Water and lava share a mesh bucket. Use the current planet's profile
/// even after switching worlds with the same material handles.
fn sync_liquid_material(
    world: Option<Res<crate::world::World>>,
    handles: Option<Res<TerrainMaterials>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let (Some(world), Some(handles)) = (world, handles) else {
        return;
    };
    let molten = world.biome().lava;
    let Some(liquid) = materials.get(&handles.water) else {
        return;
    };
    if liquid.emissive_texture.is_some() == molten {
        return;
    }
    let Some(mut liquid) = materials.get_mut(&handles.water) else {
        return;
    };
    if molten {
        // Emission follows the same ripples and stays visible underground.
        liquid.emissive_texture = Some(handles.atlas_image.clone());
        liquid.emissive = LinearRgba::rgb(3.8, 0.76, 0.08);
        liquid.perceptual_roughness = 0.42;
    } else {
        liquid.emissive_texture = None;
        liquid.emissive = LinearRgba::BLACK;
        liquid.perceptual_roughness = 0.18;
    }
}

/// Six shared lights. Nearby constructed fixtures take priority over natural ones.
#[derive(Resource)]
pub struct LampPool {
    pub entities: Vec<Entity>,
    pub timer: f32,
}

pub fn lamp_pool_system(
    time: Res<Time>,
    mut pool: ResMut<LampPool>,
    mut lights: Query<(&mut PointLight, &mut Transform)>,
    world: Res<crate::world::World>,
    player: Query<&crate::player::Player>,
    quality: Res<crate::visual::ResolvedQuality>,
    mode: Res<crate::space::FlightMode>,
    epoch: Res<crate::visual::WorldEpoch>,
    mut nearest: Local<Vec<(bool, f32, [i32; 3], u8)>>,
) {
    use crate::data::ids;
    pool.timer -= time.delta_secs();
    if pool.timer > 0.0 && !mode.is_changed() && !epoch.is_changed() {
        return;
    }
    pool.timer = 0.20;
    let Ok(p) = player.single() else { return };
    nearest.clear();
    if mode.ground_scene() {
        // Probe only chunks in range, independent of the render distance.
        let cx = (p.pos.x.floor() as i32).div_euclid(crate::data::CHUNK);
        let cz = (p.pos.z.floor() as i32).div_euclid(crate::data::CHUNK);
        for z in cz - 4..=cz + 4 {
            for x in cx - 4..=cx + 4 {
                let Some(chunk) = world.get_chunk(x, z) else {
                    continue;
                };
                for (cell, id) in chunk.lamps() {
                    let center = IVec3::from_array(cell).as_vec3() + Vec3::splat(0.5);
                    let d2 = center.distance_squared(p.pos);
                    if d2 >= 3600.0 {
                        continue;
                    }
                    let built = matches!(id, ids::LAMP | ids::CRYSTAL_LAMP) && d2 < 1600.0;
                    let candidate = (!built, d2, cell, id);
                    let slot = nearest.partition_point(|v| *v < candidate);
                    if slot >= pool.entities.len() {
                        continue;
                    }
                    if nearest.len() == pool.entities.len() {
                        nearest.pop();
                    }
                    nearest.insert(slot, candidate);
                }
            }
        }
    }
    for (i, e) in pool.entities.iter().enumerate() {
        let Ok((mut l, mut tf)) = lights.get_mut(*e) else {
            continue;
        };
        if let Some(&(_, d2, cell, id)) = nearest.get(i) {
            // JS: l.position.set(x+0.5, y+0.9, z+0.5) —— 光必须跟随灯块
            // A ceiling fixture needs to shine from below its block, into the
            // room. Ground and exposed fixtures keep the source near center.
            let hanging = world.get(cell[0], cell[1] + 1, cell[2]) != crate::data::ids::AIR
                && world.get(cell[0], cell[1] - 1, cell[2]) == crate::data::ids::AIR;
            tf.translation = Vec3::new(
                cell[0] as f32 + 0.5,
                cell[1] as f32 + if hanging { -0.15 } else { 0.5 },
                cell[2] as f32 + 0.5,
            );
            let (color, intensity) = match id {
                ids::LAMP => (Color::srgb_u8(255, 217, 160), 12_000.0),
                ids::CRYSTAL_LAMP => (Color::srgb_u8(155, 231, 255), 11_000.0),
                ids::CRYSTAL => (Color::srgb_u8(127, 232, 224), 6_000.0),
                _ => (Color::srgb_u8(78, 232, 184), 2_500.0),
            };
            l.color = color;
            l.intensity = intensity;
            l.range = 9.0;
            // Keep local fixtures from lighting the far side of walls. Only
            // the two nearest lamps need cubemap shadows around the player.
            l.shadow_maps_enabled = matches!(id, ids::LAMP | ids::CRYSTAL_LAMP)
                && d2 < 24.0 * 24.0
                && i < quality.fixture_shadow_budget();
        } else {
            l.intensity = 0.0;
            l.shadow_maps_enabled = false;
        }
    }
}

/// Terrain materials & lamp pool plugin: runtime light-follow system only;
/// `TerrainMaterials` is shared across planets until leaving the game.
pub struct MaterialsPlugin;

impl Plugin for MaterialsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(MaterialPlugin::<CurvedTerrainMaterial>::default())
            .add_systems(
                Update,
                lamp_pool_system
                    .in_set(crate::schedule::GameSet::CommonLamp)
                    .run_if(in_state(crate::schedule::GameState::Playing)),
            )
            .add_systems(
                PostUpdate,
                (sync_planet_curve_materials, sync_liquid_material)
                    .after(crate::planet_scale::update_visual_frame)
                    .before(bevy::transform::TransformSystems::Propagate),
            );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn liquid_emission_changes_planets_without_allocating_new_maps() {
        let mut app = App::new();
        let mut materials = Assets::<StandardMaterial>::default();
        let mut images = Assets::<Image>::default();
        let handles = TerrainMaterials::build(
            &mut materials,
            &mut Assets::default(),
            &mut images,
            &crate::textures::Atlas::build(),
        );
        let water = handles.water.clone();
        let atlas = handles.atlas_image.clone();
        app.insert_resource(handles)
            .insert_resource(materials)
            .add_systems(Update, sync_liquid_material);
        for (key, molten) in [("ocean", false), ("volcanic", true), ("lush", false)] {
            app.insert_resource(crate::world::World::new(7, key, 1));
            app.update();
            let assets = app.world().resource::<Assets<StandardMaterial>>();
            let liquid = assets.get(&water).unwrap();
            assert_eq!(liquid.emissive_texture.as_ref(), molten.then_some(&atlas));
            assert_eq!(liquid.emissive.red > 0.0, molten);
            assert_eq!(liquid.metallic, 0.0);
            assert!(liquid.normal_map_texture.is_some());
        }
    }
}
