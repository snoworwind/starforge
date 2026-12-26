//! 单个星空网格。色温、亮度、星带和镜芒在进入星系时烘进顶点，飞行中只平移。

use super::{CAM_FAR, SpaceStars};
use crate::rng::Rng;
use bevy::asset::RenderAssetUsages;
use bevy::light::NotShadowCaster;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;

const RADIUS: f32 = CAM_FAR * 0.5;
const FIELD: usize = 1_280;
const BELT: usize = 640;

/// The ascent and orbital shells have different transforms and opacity but
/// the same stars. Retain a single GPU mesh across re-entry and relaunch.
#[derive(Resource, Default)]
pub(crate) struct SkyMesh(Option<(u32, Handle<Mesh>)>);

impl SkyMesh {
    fn get(&mut self, seed: u32, meshes: &mut Assets<Mesh>) -> Handle<Mesh> {
        if let Some((key, mesh)) = &self.0
            && *key == seed
        {
            return mesh.clone();
        }
        let mesh = meshes.add(star_mesh(seed));
        self.0 = Some((seed, mesh.clone()));
        mesh
    }
}

pub(super) fn spawn(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    seed: u32,
    cache: &mut SkyMesh,
) -> Entity {
    let material = materials.add(StandardMaterial {
        base_color: Color::WHITE,
        unlit: true,
        fog_enabled: false,
        alpha_mode: AlphaMode::Add,
        // Render before the translucent planet surfaces (which fade in on arrival).
        depth_bias: -50_000.0,
        ..default()
    });
    commands
        .spawn((
            SpaceStars,
            Mesh3d(cache.get(seed, meshes)),
            MeshMaterial3d(material),
            NotShadowCaster,
            crate::InGame,
        ))
        .id()
}

fn star_mesh(seed: u32) -> Mesh {
    let mut rng = Rng::new(seed ^ 0x5A17_E11A);
    let tilt = Quat::from_rotation_y(rng.range_f(0.0, std::f32::consts::TAU))
        * Quat::from_rotation_x(rng.range_f(0.32, 0.82));
    const COLUMNS: usize = 224;
    const ROWS: usize = 38;
    let mut positions = Vec::with_capacity((FIELD + BELT) * 6 + COLUMNS * (ROWS + 1));
    let mut normals = Vec::with_capacity(positions.capacity());
    let mut colors = Vec::with_capacity(positions.capacity());
    let mut indices = Vec::with_capacity((FIELD + BELT) * 16 + COLUMNS * ROWS * 6);
    for i in 0..FIELD + BELT {
        let angle = rng.range_f(0.0, std::f32::consts::TAU);
        let (sin, cos) = angle.sin_cos();
        let belt = i >= FIELD;
        // Uniform solid angle over the full sky, plus a narrower, undulating
        // river of faint blue and violet stars along an inclined great circle.
        let y = if belt {
            let scatter = rng.next() + rng.next() + rng.next() - 1.5;
            0.048 * (3.0 * angle).sin() + scatter * (0.13 + 0.05 * (5.0 * angle).cos())
        } else {
            rng.range_f(-1.0, 1.0)
        };
        let horizontal = (1.0 - y * y).sqrt();
        let dir = tilt * Vec3::new(horizontal * cos, y, horizontal * sin);
        let right = tilt * Vec3::new(-sin, 0.0, cos);
        let up = right.cross(dir);
        let magnitude = rng.next().powi(5);
        let tint = if belt {
            Vec3::new(0.28, 0.64, 1.0).lerp(Vec3::new(0.65, 0.42, 1.0), rng.next())
        } else {
            Vec3::new(0.43, 0.75, 1.0).lerp(Vec3::new(1.0, 0.92, 0.78), rng.next())
        };
        let intensity = if belt { 0.36 } else { 0.62 } + 2.2 * magnitude;
        let size = RADIUS * (0.0012 + 0.0021 * magnitude);
        // Four inward-facing triangles per diamond. Interpolating to black at
        // the corners gives an additive falloff without a sprite texture.
        let mut diamond = |width: f32, height: f32, light: f32| {
            let base = positions.len() as u32;
            for v in [
                Vec3::ZERO,
                right * width,
                up * height,
                -right * width,
                -up * height,
            ] {
                positions.push((dir * RADIUS + v * size).to_array());
                normals.push((-dir).to_array());
                let color = if v == Vec3::ZERO {
                    tint * light
                } else {
                    Vec3::ZERO
                };
                colors.push(color.extend(1.0).to_array());
            }
            for edge in 0..4 {
                indices.extend([base, base + 1 + edge, base + 1 + (edge + 1) % 4]);
            }
        };
        diamond(1.0, 1.0, intensity);
        if magnitude > 0.82 {
            diamond(3.4, 3.4, 0.10);
            diamond(0.32, 4.2, 0.60);
            diamond(3.0, 0.32, 0.48);
        }
    }
    // A dim, broken belt of interstellar dust sits behind the point stars.
    // Sample the same inclined great circle, connecting the final longitude
    // back to zero with indices. No transparent sky texture or second pass.
    let noise = crate::rng::Noise2::new(seed ^ 0x965c_32a4);
    // Warm star-forming regions interrupt the cold diffuse veil. Measure
    // longitude using chords, so the clouds and dark lanes cross the seam.
    let nursery = rng.range_f(0., std::f32::consts::TAU);
    let first = positions.len() as u32;
    let index = |x: usize, y: usize| first + ((x % COLUMNS) * (ROWS + 1) + y) as u32;
    for x in 0..COLUMNS {
        let a = std::f32::consts::TAU * x as f32 / COLUMNS as f32;
        let (s, c) = a.sin_cos();
        let center = 0.048 * (3. * a).sin();
        let spread = 0.18 + 0.055 * (5. * a).cos();
        let hue = 0.5 + 0.5 * (2. * a + nursery).sin();
        let tint = Vec3::new(0.08, 0.52, 0.84).lerp(Vec3::new(0.41, 0.21, 0.76), hue);
        let clouds = 11. * ((a - nursery) * 3.).sin().powi(2);
        for row in 0..=ROWS {
            // Densest sampling on the stellar equator.
            let t = 2. * row as f32 / ROWS as f32 - 1.;
            let y = center + 0.90 * t * (0.26 + 0.74 * t.abs());
            let h = (1. - y * y).sqrt();
            let dir = tilt * Vec3::new(h * c, y, h * s);
            let v = noise.fbm2(4. * c + 5. * y, 4. * s - 6. * y, 3, 2.1, 0.53);
            let detail = noise.n2(15. * c + 18. * y, 15. * s - 11. * y);
            let ribbon = ((y - center) / spread) + v * 0.74;
            let density = (-ribbon * ribbon).exp() * (0.44 + 0.96 * v + detail * 0.21).max(0.);
            let lane = 1. - 0.82 * (-(ribbon * 5. + 0.41 + detail * 0.71).powi(2)).exp();
            let knots = (-clouds - (ribbon * 2.1 - 0.5 + v).powi(2)).exp();
            let glow = Vec3::new(0.89, 0.34, 0.27) * (0.09 * knots * (0.61 + detail).max(0.));
            let fade = 1. - crate::planet_scale::smoothstep(0.64, 1., t.abs());
            let base = Vec3::new(0.0015, 0.0032, 0.0080);
            let color = (base + (glow + tint * (0.078 * density)) * lane) * fade;
            positions.push((dir * RADIUS).to_array());
            normals.push((-dir).to_array());
            colors.push(color.extend(1.).to_array());
            if row < ROWS {
                let (p, q) = (index(x, row), index(x + 1, row));
                indices.extend([p, q, p + 1, p + 1, q, q + 1]);
            }
        }
    }
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    );
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
    mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, colors);
    mesh.insert_indices(Indices::U32(indices));
    mesh
}

// Use the same seeded sky in the tangent frame before entering orbit.
#[derive(Component)]
pub(super) struct UpperSky;

pub(super) fn upper_sky(
    clock: Option<Res<crate::daynight::DayTime>>,
    mut commands: Commands,
    mode: Res<super::FlightMode>,
    game: Res<super::SpaceGame>,
    ship: Res<super::ShipState>,
    camera: Res<super::FlightCameraFeel>,
    mut cache: ResMut<SkyMesh>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut sky: Query<
        (
            Entity,
            &mut Transform,
            &mut Visibility,
            &MeshMaterial3d<StandardMaterial>,
        ),
        With<UpperSky>,
    >,
) {
    let show = *mode == super::FlightMode::Atmo
        && ship.pos.as_vec3().y > crate::planet_scale::PLANET_SCALE.upper_sky_start();
    if let Ok((e, mut tf, mut visibility, handle)) = sky.single_mut() {
        if !show {
            commands.entity(e).despawn();
            return;
        }
        *visibility = Visibility::Inherited;
        tf.translation = camera.pos.value;
        tf.rotation = crate::cube::frame(ship.pos.xz()).inverse()
            * crate::daynight::body_from_orbit(clock.as_deref().map_or(0.5, |t| t.0));
        let alpha = crate::planet_scale::PLANET_SCALE.upper_sky_weight(ship.pos.as_vec3().y);
        if materials
            .get(&handle.0)
            .is_some_and(|m| m.base_color.alpha() != alpha)
            && let Some(mut mat) = materials.get_mut(&handle.0)
        {
            mat.base_color.set_alpha(alpha);
        }
    } else if show {
        let e = spawn(
            &mut commands,
            &mut meshes,
            &mut materials,
            game.galaxy.seed,
            &mut cache,
        );
        commands
            .entity(e)
            .remove::<SpaceStars>()
            .insert((UpperSky, Visibility::Hidden));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::mesh::VertexAttributeValues;

    #[test]
    fn reuse_mesh_across_ascent_and_orbit() {
        let mut cache = SkyMesh::default();
        let mut assets = Assets::default();
        let a = cache.get(114, &mut assets);
        assert_eq!(a, cache.get(114, &mut assets));
        assert_eq!(assets.len(), 1);
        assert_ne!(a, cache.get(115, &mut assets));
    }

    #[test]
    fn star_directions_are_seeded_and_faces_point_inward() {
        let mesh = star_mesh(777);
        let Some(VertexAttributeValues::Float32x3(vertices)) =
            mesh.attribute(Mesh::ATTRIBUTE_POSITION)
        else {
            panic!("star positions missing")
        };
        let Some(VertexAttributeValues::Float32x4(colors)) = mesh.attribute(Mesh::ATTRIBUTE_COLOR)
        else {
            panic!("star colors missing")
        };
        assert_eq!(vertices.len(), colors.len());
        assert!(vertices.len() >= (FIELD + BELT) * 5);
        assert!(colors.iter().any(|c| c[2] > 1.0));
        assert!(colors.iter().any(|c| c[0] > c[2]));
        for vertex in vertices {
            let distance = Vec3::from(*vertex).length();
            assert!((RADIUS - 1.0..CAM_FAR).contains(&distance));
        }
        let Some(Indices::U32(indices)) = mesh.indices() else {
            panic!("star indices missing")
        };
        for triangle in indices.as_chunks::<3>().0.iter() {
            let at = |i: usize| Vec3::from(vertices[triangle[i] as usize]);
            let normal = (at(1) - at(0)).cross(at(2) - at(0));
            assert!(normal.dot(at(0)) < 0.0);
        }
        let first = |seed| {
            let mesh = star_mesh(seed);
            let Some(VertexAttributeValues::Float32x3(v)) =
                mesh.attribute(Mesh::ATTRIBUTE_POSITION)
            else {
                unreachable!()
            };
            v[0]
        };
        assert_eq!(vertices[0], first(777));
        assert_ne!(vertices[0], first(778));
    }
}
