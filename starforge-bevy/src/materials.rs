//! Terrain materials and the shared GPU curvature extension for distant land.
//!
//! Near terrain extends Bevy PBR with voxel relief, micro AO, rain and
//! backlighting in block_surface.wesl. Face shading and
//! glow-block brightness are carried per-vertex through the mesh `COLOR`
//! attribute (which Bevy's `StandardMaterial` multiplies into the base color
//! automatically when the mesh layout contains it), and the remaining effects
//! (far-mesh fade ring, altitude haze) are handled by CPU vertex alpha and
//! Bevy's native `DistanceFog` respectively. Distant LOD and fallback meshes
//! select the same curvature function in the mesh shader.

use crate::art::{ChannelClass, pbr};
use bevy::mesh::MeshVertexBufferLayoutRef;
use bevy::pbr::{ExtendedMaterial, MaterialExtension, MaterialPlugin, StandardMaterial};
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, ShaderType, SpecializedMeshPipelineError};
use bevy::shader::ShaderRef;

#[derive(Asset, TypePath, AsBindGroup, Debug, Clone, Default)]
pub struct PlanetCurveExtension {}

// Use the offset only for transparent sorting, never for depth testing.
fn clear_sort_bias(descriptor: &mut bevy::render::render_resource::RenderPipelineDescriptor) {
    if let Some(depth) = descriptor.depth_stencil.as_mut() {
        depth.bias.constant = 0;
    }
}

impl MaterialExtension for PlanetCurveExtension {
    fn specialize(
        _pipeline: &bevy::pbr::MaterialExtensionPipeline,
        descriptor: &mut bevy::render::render_resource::RenderPipelineDescriptor,
        _layout: &MeshVertexBufferLayoutRef,
        _key: bevy::pbr::MaterialExtensionKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        descriptor.vertex.shader_defs.push("CURVED_LAND".into());
        clear_sort_bias(descriptor);
        Ok(())
    }
}

pub type CurvedTerrainMaterial = ExtendedMaterial<StandardMaterial, PlanetCurveExtension>;

mod shared;
use shared::{FrameLighting, SurfaceUniform};

#[derive(AsBindGroup, Debug, Clone)]
pub struct ReliefMaps {
    #[texture(101)]
    detail: Handle<Image>,
}

#[derive(Asset, TypePath, Debug, Clone)]
pub struct Relief(ReliefMaps);
impl MaterialExtension for Relief {
    fn fragment_shader() -> ShaderRef {
        "shaders/block_surface.wesl".into()
    }
}
pub type BlockMaterial = ExtendedMaterial<StandardMaterial, Relief>;

fn update_surfaces(
    survey: Option<Res<crate::ui::ScanState>>,
    mode: Res<crate::space::FlightMode>,
    mut lighting: ResMut<FrameLighting>,
    sky: Res<crate::visual::CelestialLighting>,
    storm: Option<Res<crate::storms::StormState>>,
    quality: Res<crate::visual::ResolvedQuality>,
    frame: Res<crate::visual::VisualFrame>,
    time: Res<Time>,
    mut wet: Local<f32>,
    mut epoch: Local<u64>,
) {
    if *epoch != frame.world_epoch {
        *epoch = frame.world_epoch;
        *wet = 0.;
    }
    let rain = storm.as_deref().filter(|s| {
        quality.weather.effective && matches!(s.kind, crate::storms::StormKind::Lightning)
    });
    let target = crate::weather::storm_cover(rain, frame.eye.y);
    let rate = if target > *wet { 1.6 } else { 0.08 };
    *wet += (target - *wet) * (1. - (-time.delta_secs() * rate).exp());
    let c = sky.sun_color;
    let sun = sky.to_sun_direction.extend(*wet);
    let tint = Vec3::new(c.red, c.green, c.blue).extend(sky.cloud_energy());
    let scan = survey
        .as_deref()
        .filter(|_| *mode == crate::space::FlightMode::Planet);
    lighting.surface = SurfaceUniform {
        wave: scan.map_or(Vec4::ZERO, crate::ui::ScanState::wave),
        echo: scan
            .and_then(|s| {
                s.focus()
                    .map(|hit| hit.center().extend(s.remaining.min(1.)))
            })
            .unwrap_or_default(),
        sun_wet: sun,
        tint_strength: tint,
        terrain_sky: sky.terrain_sky,
    };
}

#[derive(ShaderType, Clone, Copy, Debug, Default, PartialEq)]
pub struct WaterReflectionUniform {
    pub sun_dir_time: Vec4,
    pub sky_zenith: Vec4,
    pub sky_horizon: Vec4,
    pub sun_color_cloud: Vec4,
    pub cloud_layer: Vec4,
    pub surface: Vec4,
    pub reflection_range: Vec4,
}

#[derive(AsBindGroup, Debug, Clone, Default, PartialEq)]
pub struct WaterMaps {
    #[texture(102, dimension = "3d")]
    #[sampler(103)]
    pub cloud_density: Option<Handle<Image>>,
    #[texture(104)]
    pub scene_color: Option<Handle<Image>>,
}

#[derive(Asset, TypePath, Debug, Clone, Default)]
pub struct WaterReflectionExtension(WaterMaps);

impl MaterialExtension for WaterReflectionExtension {
    fn fragment_shader() -> ShaderRef {
        "shaders/water_reflection.wesl".into()
    }

    fn specialize(
        _pipeline: &bevy::pbr::MaterialExtensionPipeline,
        descriptor: &mut bevy::render::render_resource::RenderPipelineDescriptor,
        _layout: &MeshVertexBufferLayoutRef,
        _key: bevy::pbr::MaterialExtensionKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        descriptor.vertex.shader_defs.push("LOCAL_WATER".into());
        Ok(())
    }
}

pub type WaterMaterial = ExtendedMaterial<StandardMaterial, WaterReflectionExtension>;

#[derive(Asset, TypePath, Debug, Clone, Default)]
pub struct CurvedWaterReflectionExtension(WaterMaps);

impl MaterialExtension for CurvedWaterReflectionExtension {
    fn fragment_shader() -> ShaderRef {
        "shaders/water_reflection.wesl".into()
    }

    fn specialize(
        _pipeline: &bevy::pbr::MaterialExtensionPipeline,
        descriptor: &mut bevy::render::render_resource::RenderPipelineDescriptor,
        _layout: &MeshVertexBufferLayoutRef,
        _key: bevy::pbr::MaterialExtensionKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        descriptor.vertex.shader_defs.push("CURVED_WATER".into());
        clear_sort_bias(descriptor);
        Ok(())
    }
}

pub type CurvedWaterMaterial = ExtendedMaterial<StandardMaterial, CurvedWaterReflectionExtension>;

/// Shared terrain material handles (one instance per world so the atlas
/// upload is shared by every chunk mesh).
#[derive(Resource, Clone)]
pub struct TerrainMaterials {
    pub solid: Handle<BlockMaterial>,
    pub cutout: Handle<BlockMaterial>,
    pub transparent: Handle<BlockMaterial>,
    pub emissive: Handle<BlockMaterial>,
    pub special: Handle<BlockMaterial>,
    pub water: Handle<WaterMaterial>,
    /// 远景模拟地形（顶点色直接作为地表色，无图集纹理——JS farMesh 同口径）。
    /// Vertex alpha is rewritten on the CPU every frame for the far-hole ring.
    pub far: Handle<CurvedTerrainMaterial>,
    /// Opaque, fully rough material for hierarchical LOD sections. Keeping it
    /// separate from `far` avoids transparent-section sorting seams.
    pub lod: Handle<CurvedTerrainMaterial>,
    pub lod_detail: Handle<CurvedTerrainMaterial>,
    pub lod_cutout: Handle<CurvedTerrainMaterial>,
    pub lod_water: Handle<CurvedWaterMaterial>,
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
        materials: &mut Assets<BlockMaterial>,
        curved_materials: &mut Assets<CurvedTerrainMaterial>,
        water_materials: &mut Assets<WaterMaterial>,
        lod_water_materials: &mut Assets<CurvedWaterMaterial>,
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
        let detail = images
            .add(atlas.terrain_image(ChannelClass::LinearData, pbr::build_detail_atlas(atlas)));
        let mut add = |base| {
            materials.add(ExtendedMaterial {
                base,
                extension: Relief(ReliefMaps {
                    detail: detail.clone(),
                }),
            })
        };
        let solid = add(opaque_material.clone());
        let cutout = add(StandardMaterial {
            // Keep grazing highlights from turning whole sprays silver.
            reflectance: 0.21,
            emissive_texture: Some(emission.clone()),
            emissive: glow_scale,
            alpha_mode: AlphaMode::Mask(0.4),
            double_sided: true,
            cull_mode: None,
            ..opaque_material.clone()
        });
        let transparent = add(StandardMaterial {
            emissive_texture: Some(emission.clone()),
            emissive: glow_scale,
            alpha_mode: AlphaMode::Blend,
            double_sided: true,
            cull_mode: None,
            ..opaque_material.clone()
        });
        // The common opaque bucket incurs no extra texture fetch.
        let emissive = add(StandardMaterial {
            emissive_texture: Some(emission),
            emissive: glow_scale,
            ..opaque_material.clone()
        });
        let special = add(opaque_material);
        let water = water_materials.add(ExtendedMaterial {
            base: StandardMaterial {
                base_color: Color::WHITE,
                base_color_texture: Some(atlas_image.clone()),
                double_sided: true,
                cull_mode: None,
                alpha_mode: AlphaMode::Blend,
                normal_map_texture: Some(normal_atlas.clone()),
                perceptual_roughness: 0.14,
                reflectance: 0.5,
                metallic: 0.0,
                ..default()
            },
            extension: WaterReflectionExtension::default(),
        });
        let far = curved_materials.add(ExtendedMaterial {
            base: StandardMaterial {
                base_color: Color::WHITE,
                double_sided: true,
                cull_mode: None,
                // The blended fallback grid spans the camera. Sorting by its
                // center paints it over transparent water wherever the opaque
                // LOD is absent. Draw it after clouds and before local water.
                depth_bias: -4096.0,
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
                perceptual_roughness: 0.87,
                reflectance: 0.5,
                ..default()
            },
            extension: PlanetCurveExtension::default(),
        });
        // Keep both sides of cliff skirts and overhangs. Only perforated
        // atlas tiles need alpha testing in the forward and depth passes.
        let detail_base = StandardMaterial {
            base_color_texture: Some(atlas_image.clone()),
            perceptual_roughness: 0.87,
            double_sided: true,
            cull_mode: None,
            ..default()
        };
        let lod_detail = curved_materials.add(ExtendedMaterial {
            base: detail_base.clone(),
            extension: PlanetCurveExtension::default(),
        });
        let lod_cutout = curved_materials.add(ExtendedMaterial {
            base: StandardMaterial {
                alpha_mode: AlphaMode::Mask(0.35),
                ..detail_base
            },
            extension: PlanetCurveExtension::default(),
        });
        let lod_water = lod_water_materials.add(ExtendedMaterial {
            base: StandardMaterial {
                base_color: Color::WHITE,
                double_sided: true,
                cull_mode: None,
                // Use the same pass as exact water so opaque-only atmosphere
                // and screen-space shading cannot reveal the LOD boundary.
                // Fade into the fogged bed at the horizon. Sort before local water.
                alpha_mode: AlphaMode::Blend,
                depth_bias: -2048.0,
                perceptual_roughness: 0.14,
                reflectance: 0.5,
                metallic: 0.0,
                ..default()
            },
            extension: CurvedWaterReflectionExtension::default(),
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
            lod_detail,
            lod_cutout,
            lod_water,
            atlas_image,
            orm_atlas,
            normal_atlas,
        }
    }
}

/// Water and lava share a mesh bucket. Use the current planet's profile
/// even after switching worlds with the same material handles.
#[allow(clippy::too_many_arguments)]
fn sync_liquid_material(
    pacing: Option<Res<crate::visual::FramePacing>>,
    mut lighting: ResMut<FrameLighting>,
    buffers: Query<&crate::rendering::reflections::SceneColor>,
    world: Option<Res<crate::world::World>>,
    handles: Option<Res<TerrainMaterials>>,
    time: Option<Res<Time>>,
    celestial: Option<Res<crate::visual::CelestialLighting>>,
    climate: Option<Res<crate::weather::ClimateRuntime>>,
    clouds: Option<Res<Assets<crate::weather::CloudShellMaterial>>>,
    mut water_materials: ResMut<Assets<WaterMaterial>>,
    mut lod_water_materials: Option<ResMut<Assets<CurvedWaterMaterial>>>,
) {
    let (Some(world), Some(handles)) = (world, handles) else {
        return;
    };
    let molten = world.biome().lava;
    let scene_color = buffers.single().ok().and_then(|b| b.image.clone());
    let t = time.as_deref().map(Time::elapsed_secs).unwrap_or(0.0);
    let fallback = crate::visual::CelestialLighting::default();
    let light = celestial.as_deref().unwrap_or(&fallback);
    let sun_dir = light
        .to_sun_direction
        .try_normalize()
        .unwrap_or(fallback.to_sun_direction);
    let daylight = (sun_dir.y * 2.4 + 0.18).clamp(0.0, 1.0);
    let rgb = |c: LinearRgba| Vec3::new(c.red, c.green, c.blue);
    let cloud = climate
        .as_deref()
        .and_then(|runtime| clouds.as_deref()?.get(runtime.active_clouds()?));
    let params = cloud.map(|m| m.params).unwrap_or_default();
    let cloud_density = cloud.map(|m| m.density.clone());

    let range = pacing.as_deref().map_or(96., |p| p.reflection_range());
    let uniform = WaterReflectionUniform {
        reflection_range: Vec4::new(range * (56. / 96.), range, 0., 0.),
        sun_dir_time: sun_dir.extend(t),
        sky_zenith: rgb(light.zenith).extend(daylight),
        sky_horizon: rgb(light.horizon).extend(if molten { 1.0 } else { 0.0 }),
        sun_color_cloud: rgb(light.sun_color).extend(params.quality.x),
        cloud_layer: Vec4::new(
            params.wind.x,
            params.wind.y,
            params.shell.z,
            params.quality.y,
        ),
        surface: Vec4::new(
            (world.covered_radius.max(0) * crate::data::CHUNK) as f32,
            params.center_radius.y + params.shell.x,
            params.shell.y - params.shell.x,
            light.cloud_energy(),
        ),
    };

    lighting.water = uniform;
    let maps = WaterMaps {
        scene_color,
        cloud_density,
    };
    if water_materials
        .get(&handles.water)
        .is_some_and(|m| m.base.emissive_texture.is_some() != molten || m.extension.0 != maps)
        && let Some(mut liquid) = water_materials.get_mut(&handles.water)
    {
        if liquid.base.emissive_texture.is_some() != molten {
            if molten {
                liquid.base.emissive_texture = Some(handles.atlas_image.clone());
                liquid.base.emissive = LinearRgba::rgb(3.8, 0.76, 0.08);
                liquid.base.perceptual_roughness = 0.42;
            } else {
                liquid.base.emissive_texture = None;
                liquid.base.emissive = LinearRgba::BLACK;
                liquid.base.perceptual_roughness = 0.14;
            }
        }
        liquid.extension.0 = maps.clone();
    }
    let emission = if molten {
        LinearRgba::rgb(3.2, 0.65, 0.06)
    } else {
        LinearRgba::BLACK
    };
    if let Some(lw_mats) = lod_water_materials.as_deref_mut()
        && lw_mats
            .get(&handles.lod_water)
            .is_some_and(|m| m.base.emissive != emission || m.extension.0 != maps)
        && let Some(mut lw) = lw_mats.get_mut(&handles.lod_water)
    {
        lw.base.emissive = emission;
        lw.extension.0 = maps;
    }
}

/// Six shared lights. Nearby constructed fixtures take priority over natural ones.
#[derive(Resource)]
pub struct LampPool {
    pub entities: Vec<Entity>,
    pub timer: f32,
}

// Reserve a half-block margin when two fixtures compete for the last
// shadow map. The same margin applies at the 24-block shadow boundary.
fn lamp_rank(distance2: f32, retained: bool) -> f32 {
    if retained {
        (distance2.sqrt() - 0.5).max(0.).powi(2)
    } else {
        distance2
    }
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
    mut casters: Local<Vec<[i32; 3]>>,
) {
    use crate::data::ids;
    pool.timer -= time.delta_secs();
    if pool.timer > 0.0 && !mode.is_changed() && !epoch.is_changed() {
        return;
    }
    pool.timer = 0.20;
    let Ok(p) = player.single() else { return };
    nearest.clear();
    if epoch.is_changed() {
        casters.clear();
    }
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
                    let d2 = center.distance_squared(p.pos.as_vec3());
                    if d2 >= 3600.0 {
                        continue;
                    }
                    let built = matches!(id, ids::LAMP | ids::CRYSTAL_LAMP) && d2 < 1600.0;
                    let candidate = (
                        !built,
                        lamp_rank(d2, built && casters.contains(&cell)),
                        cell,
                        id,
                    );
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
    casters.clear();
    for (i, e) in pool.entities.iter().enumerate() {
        let Ok((mut l, mut tf)) = lights.get_mut(*e) else {
            continue;
        };
        if let Some(&(_, rank, cell, id)) = nearest.get(i) {
            // JS: l.position.set(x+0.5, y+0.9, z+0.5) —— 光必须跟随灯块
            // A ceiling fixture needs to shine from below its block, into the
            // room. Ground and exposed fixtures keep the source near center.
            // Offset PointLight toward an adjacent open air face so solid lamp blocks
            // do not self-occlude their own light inside underground caves.
            let is_air = |dx: i32, dy: i32, dz: i32| {
                !crate::data::block_by_id(world.get(cell[0] + dx, cell[1] + dy, cell[2] + dz)).solid
            };
            let offset = if !is_air(0, 1, 0) && is_air(0, -1, 0) {
                Vec3::new(0.0, -0.72, 0.0)
            } else if is_air(0, 1, 0) {
                Vec3::new(0.0, 0.72, 0.0)
            } else if is_air(0, 0, -1) {
                Vec3::new(0.0, 0.0, -0.72)
            } else if is_air(0, 0, 1) {
                Vec3::new(0.0, 0.0, 0.72)
            } else if is_air(1, 0, 0) {
                Vec3::new(0.72, 0.0, 0.0)
            } else if is_air(-1, 0, 0) {
                Vec3::new(-0.72, 0.0, 0.0)
            } else {
                Vec3::ZERO
            };
            tf.translation = Vec3::new(
                cell[0] as f32 + 0.5,
                cell[1] as f32 + 0.5,
                cell[2] as f32 + 0.5,
            ) + offset;
            let (color, intensity, range) = match id {
                ids::LAMP => (Color::srgb_u8(255, 217, 160), 28_000.0, 14.0),
                ids::CRYSTAL_LAMP => (Color::srgb_u8(155, 231, 255), 26_000.0, 14.0),
                ids::CRYSTAL => (Color::srgb_u8(127, 232, 224), 11_000.0, 10.0),
                _ => (Color::srgb_u8(78, 232, 184), 6_000.0, 8.5),
            };
            l.color = color;
            l.intensity = intensity;
            l.range = range;
            // Keep local fixtures from lighting the far side of walls. Only
            // the two nearest lamps need cubemap shadows around the player.
            l.shadow_maps_enabled = matches!(id, ids::LAMP | ids::CRYSTAL_LAMP)
                && rank < 24. * 24.
                && i < quality.fixture_shadow_budget();
            if l.shadow_maps_enabled {
                casters.push(cell);
            }
        } else {
            l.intensity = 0.0;
            l.shadow_maps_enabled = false;
        }
    }
}

#[test]
fn lamp_shadow_slot_does_not_chatter_across_a_distance_tie() {
    assert!(lamp_rank(5.1 * 5.1, true) < lamp_rank(4.9 * 4.9, false));
    assert!(lamp_rank(5.4 * 5.4, true) > lamp_rank(4.6 * 4.6, false));
}

/// Terrain materials & lamp pool plugin: runtime light-follow system only;
/// `TerrainMaterials` is shared across planets until leaving the game.
pub struct MaterialsPlugin;

impl Plugin for MaterialsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            shared::TerrainLightingPlugin,
            MaterialPlugin::<BlockMaterial>::default(),
            MaterialPlugin::<CurvedTerrainMaterial>::default(),
            MaterialPlugin::<WaterMaterial>::default(),
            MaterialPlugin::<CurvedWaterMaterial>::default(),
        ))
        .add_systems(
            Update,
            update_surfaces
                .after(crate::schedule::GameSet::LateSwitchFlow)
                .run_if(crate::app::scene_active),
        )
        .add_systems(
            Update,
            lamp_pool_system
                .in_set(crate::schedule::GameSet::CommonLamp)
                .run_if(in_state(crate::schedule::GameState::Playing)),
        )
        .add_systems(
            PostUpdate,
            sync_liquid_material
                .after(crate::planet_scale::update_visual_frame)
                .before(bevy::transform::TransformSystems::Propagate),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encoded_uniforms_follow_the_shader_field_order() {
        use bevy::render::render_resource::encase::UniformBuffer;

        // Encode a unique sentinel per field. Check the actual GPU bytes
        // against WESL declarations, including any future reordering.
        macro_rules! check_layout {
            ($ty:ident, $shader:literal, $($name:ident = $id:literal),+ $(,)?) => {{
                let params = $ty { $($name: Vec4::splat($id)),+ };
                let mut buffer = UniformBuffer::new(Vec::new());
                buffer.write(&params).unwrap();
                let bytes = buffer.into_inner();
                let source = include_str!($shader);
                let body = source.split_once(concat!("struct ", stringify!($ty), " {")).unwrap()
                    .1.split_once('}').unwrap().0;
                let fields = body.lines().filter_map(|line| line.split_once(": vec4<f32>").map(|(field, _)| field.trim()))
                    .collect::<Vec<_>>();
                assert_eq!(bytes.len(), fields.len() * 16);
                for (field, value) in [ $((stringify!($name), $id)),+ ] {
                    let i = fields.iter().position(|&name| name == field).unwrap() * 16;
                    assert_eq!(f32::from_le_bytes(bytes[i..i+4].try_into().unwrap()), value, "{field}");
                }
            }};
        }
        check_layout!(
            SurfaceUniform,
            "../assets/shaders/block_surface.wesl",
            sun_wet = 1.,
            tint_strength = 2.,
            terrain_sky = 3.,
            wave = 4.,
            echo = 5.
        );
        check_layout!(
            WaterReflectionUniform,
            "../assets/shaders/water_reflection.wesl",
            sun_dir_time = 1.,
            sky_zenith = 2.,
            sky_horizon = 3.,
            sun_color_cloud = 4.,
            cloud_layer = 5.,
            surface = 6.,
            reflection_range = 7.
        );
    }

    #[test]
    fn liquid_emission_changes_planets_without_allocating_new_maps() {
        let mut app = App::new();
        let mut materials = Assets::<BlockMaterial>::default();
        let mut water_materials = Assets::<WaterMaterial>::default();
        let mut lod_water_materials = Assets::<CurvedWaterMaterial>::default();
        let mut images = Assets::<Image>::default();
        let handles = TerrainMaterials::build(
            &mut materials,
            &mut Assets::default(),
            &mut water_materials,
            &mut lod_water_materials,
            &mut images,
            &crate::textures::Atlas::build(),
        );
        let water = handles.water.clone();
        let ocean = handles.lod_water.clone();
        app.insert_resource(crate::visual::CelestialLighting {
            zenith: LinearRgba::rgb(0.1, 0.2, 0.4),
            horizon: LinearRgba::rgb(0.7, 0.3, 0.1),
            sun_illuminance_lux: 0.0,
            ..default()
        });
        let atlas = handles.atlas_image.clone();
        app.insert_resource(handles)
            .init_resource::<FrameLighting>()
            .insert_resource(water_materials)
            .insert_resource(lod_water_materials)
            .add_systems(Update, sync_liquid_material);
        for (key, molten) in [("ocean", false), ("volcanic", true), ("lush", false)] {
            app.insert_resource(crate::world::World::new(7, key, 1));
            app.update();
            let assets = app.world().resource::<Assets<WaterMaterial>>();
            let liquid = assets.get(&water).unwrap();
            assert_eq!(
                liquid.base.emissive_texture.as_ref(),
                molten.then_some(&atlas)
            );
            let params = app.world().resource::<FrameLighting>().water;
            let distant = app.world().resource::<Assets<CurvedWaterMaterial>>();
            assert_eq!(liquid.extension.0, distant.get(&ocean).unwrap().extension.0);
            assert_eq!(params.sky_zenith.truncate(), Vec3::new(0.1, 0.2, 0.4));
            assert_eq!(params.sky_horizon.truncate(), Vec3::new(0.7, 0.3, 0.1));
            assert_eq!(params.sky_horizon.w > 0.5, molten);
            assert_eq!(params.surface.w, 0.0);
            assert_eq!(liquid.base.emissive.red > 0.0, molten);
            assert_eq!(liquid.base.metallic, 0.0);
            assert!(liquid.base.normal_map_texture.is_some());
        }
    }
}
