//! Propulsion effects are static GPU meshes. During flight the CPU only
//! moves four nozzle children and, in warp, three layers of trailing stars.
use super::{
    FlightMode, ShipAsset, ShipState, SpaceInput, WARP_LAUNCH, WarpAnim, geometry::Batch,
    ship_mesh::Nozzles, ship_quat,
};
use bevy::light::{NotShadowCaster, NotShadowReceiver};
use bevy::prelude::*;
use std::f32::consts::TAU;

#[derive(Resource, Default)]
pub struct WarpVisuals {
    material: Option<Handle<StandardMaterial>>,
    jet: Option<Handle<Mesh>>,
}

impl WarpVisuals {
    fn light(&mut self, assets: &mut Assets<StandardMaterial>) -> MeshMaterial3d<StandardMaterial> {
        let mat = self.material.get_or_insert_with(|| {
            assets.add(StandardMaterial {
                unlit: true,
                fog_enabled: false,
                alpha_mode: AlphaMode::Add,
                cull_mode: None,
                ..default()
            })
        });
        MeshMaterial3d(mat.clone())
    }
}

#[derive(Component, Clone, Copy)]
pub(super) enum Jet {
    Main(Vec3),
    Lift(Vec3),
}

impl Jet {
    fn pose(self, scale: Vec3, lift: f32) -> Option<Transform> {
        match self {
            Self::Main(point) => Some(Transform::from_translation(point).with_scale(scale)),
            Self::Lift(point) if lift != 0. => Some(
                Transform::from_translation(point - Vec3::Y * (0.26 * lift))
                    .with_rotation(Quat::from_rotation_x(std::f32::consts::FRAC_PI_2 * lift))
                    .with_scale(Vec3::new(0.44, 0.44, 1.32)),
            ),
            Self::Lift(_) => None,
        }
    }
}

/// A core, an expanding shear layer and two compression cells. Coordinates
/// are in nozzle space (+Z aft). Fade to black under additive blending.
fn exhaust() -> Mesh {
    let mut batch = Batch::default();
    let blue = Vec3::new(0.037, 0.31, 0.95);
    let white = Vec3::new(0.65, 1.07, 1.2);
    let mut layer = |rings: &[(f32, f32, Vec3)]| {
        for i in 0..12 {
            let at = |j: usize, z, r: f32| {
                let (s, c) = (TAU * j as f32 / 12.).sin_cos();
                Vec3::new(c * r, s * r, z)
            };
            for pair in rings.windows(2) {
                let [(z, r, a), (w, q, b)] = [pair[0], pair[1]];
                batch.ribbon(
                    [at(i, z, r), at(i + 1, z, r), at(i + 1, w, q), at(i, w, q)],
                    a,
                    b,
                );
            }
        }
    };
    layer(&[
        (0., 0.29, blue * 0.14),
        (0.13, 0.38, blue * 0.09),
        (0.67, 0.24, blue * 0.024),
        (1., 0.03, Vec3::ZERO),
    ]);
    layer(&[
        (0., 0.21, white * 0.72),
        (0.18, 0.12, blue * 0.49),
        (0.31, 0.03, Vec3::ZERO),
    ]);
    for z in [0.26, 0.5] {
        layer(&[
            (z, 0.025, Vec3::ZERO),
            (z + 0.065, 0.106, white * (0.48 - z * 0.62)),
            (z + 0.24, 0.019, Vec3::ZERO),
        ]);
    }
    batch.finish()
}

#[allow(clippy::too_many_arguments)]
pub(super) fn jets(
    mode: Res<FlightMode>,
    ship: Res<ShipState>,
    asset: Res<ShipAsset>,
    input: Res<SpaceInput>,
    time: Res<Time>,
    sockets: Query<&Nozzles>,
    mut jets: Query<(&ChildOf, &Jet, &mut Transform, &mut Visibility)>,
    mut visuals: ResMut<WarpVisuals>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut commands: Commands,
) {
    let Some(owner) = asset.entity else { return };
    let active = (*mode == FlightMode::Atmo && ship.engine_on)
        || matches!(*mode, FlightMode::Space | FlightMode::Warping);
    let thrust = if ship.pulsing || *mode == FlightMode::Warping {
        1.0
    } else if input.brake {
        0.04
    } else if input.thrust {
        if input.boost { 0.84 } else { 0.51 }
    } else {
        0.08 + (ship.speed / 380.).clamp(0., 0.21)
    };
    let flicker = 1. + 0.045 * (time.elapsed_secs() * 31.).sin();
    let radius = 0.51 + 0.5 * thrust;
    let scale = Vec3::new(radius, radius, (0.25 + 4.8 * thrust) * flicker);
    let lift = if ship.pulsing || *mode == FlightMode::Warping {
        0.
    } else {
        input.lift
    };
    let mut attached = false;
    for (parent, jet, mut tf, mut vis) in &mut jets {
        if parent.parent() != owner {
            continue;
        }
        attached = true;
        if active && let Some(pose) = jet.pose(scale, lift) {
            vis.set_if_neq(Visibility::Inherited);
            tf.set_if_neq(pose);
        } else {
            vis.set_if_neq(Visibility::Hidden);
        }
    }
    if active
        && !attached
        && let Ok(sockets) = sockets.get(owner)
    {
        let mesh = visuals
            .jet
            .get_or_insert_with(|| meshes.add(exhaust()))
            .clone();
        let light = visuals.light(&mut materials);
        let main = sockets.main.map(Jet::Main);
        for jet in main.into_iter().chain(sockets.lift.map(Jet::Lift)) {
            let pose = jet.pose(scale, lift);
            commands.spawn((
                jet,
                ChildOf(owner),
                Mesh3d(mesh.clone()),
                light.clone(),
                pose.unwrap_or_default(),
                if pose.is_some() {
                    Visibility::Inherited
                } else {
                    Visibility::Hidden
                },
                NotShadowCaster,
                NotShadowReceiver,
            ));
        }
    }
}

#[derive(Component)]
pub(super) struct Layer(u32);

const PERIOD: f32 = 240.;

/// Adjacent copies join at the near wrap. The leading edge of each streak
/// fades to white, with a coloured trail and a broader, much dimmer halo.
fn corridor(seed: u32, layer: u32) -> Mesh {
    let mut batch = Batch::default();
    let mut rng = crate::rng::Rng::new(seed ^ 0x57a2_11ce ^ layer.wrapping_mul(0x9217));
    for _ in 0..72 {
        let (s, c) = rng.range_f(0., TAU).sin_cos();
        let radial = Vec3::new(c, s, 0.);
        let radius = rng.range_f(6., 22.) + layer as f32 * 4.;
        let axis = Vec3::new(-s, c, 0.) * rng.range_f(0.019, 0.066);
        let z = rng.range_f(-PERIOD, 0.);
        let length = rng.range_f(6., 27.);
        let tint = match rng.range(12) {
            0 => Vec3::new(1., 0.59, 0.23),
            1..=3 => Vec3::new(0.43, 0.29, 0.96),
            _ => Vec3::new(0.14, 0.74, 1.),
        };
        for tile in [0., -PERIOD] {
            let head = radial * radius + Vec3::Z * (z + tile);
            let tail = head - Vec3::Z * length;
            for (width, light) in [(1., 1.68), (4.2, 0.075)] {
                let edge = axis * width;
                batch.ribbon(
                    [
                        tail - edge * 0.1,
                        tail + edge * 0.1,
                        head + edge,
                        head - edge,
                    ],
                    Vec3::ZERO,
                    tint * light,
                );
            }
        }
    }
    batch.finish()
}

fn layer_pose(ship: &ShipState, elapsed: f32, layer: u32) -> Transform {
    let q = ship_quat(ship.yaw, ship.pitch, 0.);
    let charge = (elapsed / WARP_LAUNCH).min(1.);
    let distance = elapsed * (45. + layer as f32 * 29.) * (1. + 1.21 * charge);
    let stretch = 0.52 + 0.55 * charge;
    let z = distance.rem_euclid(PERIOD) * stretch + 22.;
    Transform::from_translation(ship.pos.as_vec3() + q * Vec3::Z * z)
        .with_rotation(q)
        .with_scale(Vec3::new(1., 1., stretch))
}

pub(super) fn warp(
    mode: Res<FlightMode>,
    ship: Res<ShipState>,
    anim: Res<WarpAnim>,
    mut visuals: ResMut<WarpVisuals>,
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut layers: Query<(Entity, &Layer, &mut Transform)>,
) {
    if *mode != FlightMode::Warping {
        for (entity, _, _) in &mut layers {
            commands.entity(entity).despawn();
        }
    } else if layers.is_empty() {
        let light = visuals.light(&mut materials);
        for layer in 0..3 {
            commands.spawn((
                Layer(layer),
                Mesh3d(meshes.add(corridor(anim.seed, layer))),
                light.clone(),
                layer_pose(&ship, anim.t, layer),
                NotShadowCaster,
                NotShadowReceiver,
                crate::InGame,
            ));
        }
    } else {
        for (_, layer, mut tf) in &mut layers {
            *tf = layer_pose(&ship, anim.t, layer.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::geometry::assert_geometry;
    use super::*;

    #[test]
    fn emission_geometry_is_bounded_and_non_degenerate() {
        assert_geometry(&exhaust(), Vec3::new(0.39, 0.39, 1.));
        for layer in 0..3 {
            let mesh = corridor(11, layer);
            assert_geometry(&mesh, Vec3::new(31., 31., 510.));
            assert_eq!(mesh.count_vertices(), 72 * 2 * 2 * 4);
        }
    }

    #[test]
    fn warp_recycles_three_layers_without_old_entities() {
        let mut app = App::new();
        app.init_resource::<Assets<Mesh>>()
            .init_resource::<Assets<StandardMaterial>>()
            .init_resource::<WarpVisuals>()
            .init_resource::<WarpAnim>()
            .init_resource::<ShipState>()
            .insert_resource(FlightMode::Warping)
            .add_systems(Update, warp);
        for _ in 0..3 {
            app.update();
            let world = app.world_mut();
            assert_eq!(world.query::<&Layer>().iter(world).count(), 3);
        }
        app.insert_resource(FlightMode::Space);
        app.update();
        let world = app.world_mut();
        assert_eq!(world.query::<&Layer>().iter(world).count(), 0);
    }
}
