//! Two folded curtains in one sky draw. The geomagnetic axis is in body
//! coordinates, like the oval in orbital_planet.wesl, not the camera frame.
use super::*;
use crate::visual::{CelestialLighting, ResolvedQuality, VisualFrame};

#[derive(Component)]
pub(super) struct Aurora;

const STEPS: usize = 192;
const BANDS: [(f32, [f32; 4]); 6] = [
    (0.00, [0.08, 0.84, 0.57, 0.00]),
    (0.06, [0.18, 0.95, 0.63, 0.29]),
    (0.12, [0.24, 0.95, 0.88, 0.24]),
    (0.41, [0.11, 0.62, 0.95, 0.12]),
    (0.76, [0.48, 0.21, 0.90, 0.07]),
    (1.00, [0.52, 0.18, 0.81, 0.00]),
];

fn curtain() -> Mesh {
    let count = 2 * (STEPS + 1) * BANDS.len();
    let mut positions = Vec::with_capacity(count);
    let mut colors = Vec::with_capacity(count);
    let mut normals = Vec::with_capacity(count);
    let mut triangles = Vec::with_capacity(2 * STEPS * (BANDS.len() - 1) * 6);
    let row = BANDS.len() as u16;
    for layer in [0., 1.] {
        for i in 0..=STEPS {
            let u = i as f32 / STEPS as f32;
            let x = (u - 0.5) * 3.6;
            let t = x + layer * 1.55;
            let fold = (t * 6. + (t * 10.).cos()).sin();
            let ripples = (53. * t + 2.8 * (t * 12.).sin()).sin().powi(2);
            let foot = 0.22 + 0.15 * layer + 0.087 * (t * 4.).sin() + 0.044 * fold;
            let height = 0.37 + 0.10 * fold + 0.09 * ripples;
            let gain = smoothstep(0., 0.22, u.min(1. - u))
                * (0.42 + 0.44 * ripples + 0.14 * fold)
                * (1. - layer * 0.42);
            for (j, (v, mut color)) in BANDS.into_iter().enumerate() {
                let (az, cz) = (x + 0.12 * fold + v * (0.1 + 0.05 * t.cos())).sin_cos();
                let (el, ce) = (foot + v * height).sin_cos();
                let dir = Vec3::new(az * ce, el, -cz * ce);
                let k = positions.len() as u16;
                positions.push((dir * 10_000.).to_array());
                normals.push((-dir).to_array());
                color[3] *= gain;
                colors.push(color);
                if i > 0 && j > 0 {
                    triangles.extend([k - row - 1, k - 1, k, k - row - 1, k, k - row]);
                }
            }
        }
    }
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
    .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, colors)
    .with_inserted_indices(Indices::U16(triangles))
}

pub(super) fn spawn(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
) {
    commands.spawn((
        Aurora,
        crate::InGame,
        NotShadowCaster,
        Visibility::Hidden,
        Mesh3d(meshes.add(curtain())),
        MeshMaterial3d(materials.add(StandardMaterial {
            alpha_mode: AlphaMode::Add,
            depth_bias: -45_000.,
            cull_mode: None,
            unlit: true,
            fog_enabled: false,
            ..default()
        })),
    ));
}

fn strength(pole_y: f32, daylight: f32, orbit: f32, clouds: f32) -> f32 {
    smoothstep(0.35, 0.81, pole_y.abs())
        * (1. - smoothstep(0.08, 0.34, daylight))
        * (1. - smoothstep(0.2, 0.94, orbit))
        * (1. - clouds.clamp(0., 1.))
}

pub(super) fn sync(
    time: Res<Time>,
    mode: Res<FlightMode>,
    space: Res<SpaceFactor>,
    light: Res<CelestialLighting>,
    frame: Res<VisualFrame>,
    world: Option<Res<World>>,
    quality: Res<ResolvedQuality>,
    storm: Option<Res<crate::storms::StormState>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut sky: Query<
        (
            &mut Visibility,
            &mut Transform,
            &MeshMaterial3d<StandardMaterial>,
        ),
        With<Aurora>,
    >,
) {
    let Ok((mut vis, mut transform, handle)) = sky.single_mut() else {
        return;
    };
    let (gain, pole) =
        if let Some(w) = world.filter(|_| mode.ground_scene() && light.daylight < 0.34) {
            let axis = Vec3::new(0.15, 0.96, -0.22).normalize();
            let pole = crate::cube::frame(frame.eye.xz().as_dvec2()).inverse() * axis;
            let cloud = crate::weather::storm_cover(
                storm.as_deref().filter(|_| quality.weather.effective),
                frame.eye.y,
            );
            let fade = strength(pole.y, light.daylight, space.0, cloud);
            (
                crate::space::aurora_strength(w.biome().key) * fade,
                pole * pole.y.signum(),
            )
        } else {
            (0., Vec3::ZERO)
        };
    if gain < 0.002 {
        vis.set_if_neq(Visibility::Hidden);
        return;
    }
    vis.set_if_neq(Visibility::Visible);
    let t = time.elapsed_secs();
    // Suppress azimuth singularity when the pole passes directly overhead.
    let yaw = (-pole.x).atan2(-pole.z) * smoothstep(0., 0.08, pole.xz().length());
    transform.translation = frame.eye;
    transform.rotation = Quat::from_rotation_y(yaw + (t * 0.064).sin() * 0.074)
        * Quat::from_rotation_z((t * 0.095).sin() * 0.021);
    let alpha = gain * (0.89 + 0.11 * (0.31 * t).sin());
    if let Some(mut mat) = materials.get_mut(&handle.0) {
        mat.base_color.set_alpha(alpha);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn night_oval_respects_both_hemispheres_storms_and_handoffs() {
        let clear = strength(0.85, 0., 0., 0.);
        assert_eq!(clear, 1.);
        assert_eq!(clear, strength(-0.85, 0., 0., 0.));
        for values in [
            [0., 0., 0., 0.],
            [1., 1., 0., 0.],
            [1., 0., 1., 0.],
            [1., 0., 0., 1.],
        ] {
            let [y, d, o, c] = values;
            assert_eq!(strength(y, d, o, c), 0.);
        }
        let mesh = curtain();
        assert_eq!(mesh.count_vertices(), 2 * (STEPS + 1) * BANDS.len());
        assert_eq!(
            mesh.indices().unwrap().len(),
            2 * STEPS * (BANDS.len() - 1) * 6
        );
        assert!(
            mesh.indices()
                .unwrap()
                .iter()
                .all(|index| index < mesh.count_vertices())
        );
    }
}
