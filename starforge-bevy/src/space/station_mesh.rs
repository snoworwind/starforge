//! The habitat's collision hull and display geometry use the same dimensions.
//! The upper landing lights switch with clearance, while a flywheel rotates.
use super::geometry::*;
use bevy::prelude::*;
use std::f32::consts::{FRAC_PI_2, TAU};

#[derive(Clone, Copy)]
pub(crate) struct StationModel {
    radius: f32,
    spokes: usize,
    rings: &'static [f32],
    paint: u32,
    tower: f32,
}

pub(crate) fn station_model_for_seed(seed: u32) -> StationModel {
    if seed == crate::data::HOME_GALAXY_SEED {
        StationModel {
            radius: 86.,
            spokes: 4,
            rings: &[0.],
            paint: 0x36798d,
            tower: 68.,
        }
    } else {
        match seed % 3 {
            0 => StationModel {
                radius: 106.,
                spokes: 3,
                rings: &[-24., 18.],
                paint: 0xab5f3a,
                tower: 64.,
            },
            1 => StationModel {
                radius: 72.,
                spokes: 6,
                rings: &[-12.],
                paint: 0x73649e,
                tower: 98.,
            },
            _ => StationModel {
                radius: 116.,
                spokes: 5,
                rings: &[-32., 0., 32.],
                paint: 0x3d876d,
                tower: 76.,
            },
        }
    }
}

#[derive(Component)]
pub(crate) struct Flywheel;

/// Projection onto the nearest side of a rectangular cross-section. A rounded
/// edge is used for exterior contacts and the shortest escape for interior ones.
fn correction(p: Vec2, half: Vec2, r: f32) -> Vec2 {
    let d = p - p.clamp(-half, half);
    let len = d.length();
    if len >= r {
        return Vec2::ZERO;
    }
    if len > 1e-5 {
        return d * (r / len - 1.);
    }
    let depth = half - p.abs() + Vec2::splat(r);
    if depth.x < depth.y {
        Vec2::X * depth.x.copysign(p.x)
    } else {
        Vec2::Y * depth.y.copysign(p.y)
    }
}

const SPINE: f32 = 21.;
const RING_WIDTH: f32 = 17.;
const RING_HEIGHT: f32 = 16.;
const PAD: f32 = 28.;

impl StationModel {
    pub(crate) fn hover_point(&self, pos: Vec3) -> Vec3 {
        pos + Vec3::Y * (self.tower + crate::station::STATION_HOVER_MARGIN)
    }

    fn arms(&self) -> impl Iterator<Item = Quat> + '_ {
        (0..self.spokes).map(|i| Quat::from_rotation_y(TAU * i as f32 / self.spokes as f32))
    }

    /// Habitation stacks interlock the rings. Slim relay towers and long
    /// logistics pods distinguish the single-deck ports at a distance.
    fn bay(&self) -> (Vec3, Vec3) {
        let height = self.rings[self.rings.len() - 1] - self.rings[0];
        let center = Vec3::new(0., self.rings[0] + height * 0.5, self.radius);
        let half = match self.spokes {
            4 => Vec3::new(9., 15., 19.),
            6 => Vec3::new(7., 24., 9.),
            _ => Vec3::new(8., height * 0.5 + 14., 11.),
        };
        (center, half)
    }

    pub(crate) fn resolve(&self, p: &mut Vec3, r: f32) -> bool {
        let before = *p;
        let dist = p.xz().length();
        if dist > self.radius + self.bay().1.z + 1. + r || p.y.abs() > self.tower + r {
            return false;
        }
        let outward = p.with_y(0.).try_normalize().unwrap_or(Vec3::X);
        let mut push = |inner: f32, outer: f32, y: f32, half_h: f32| {
            let point = Vec2::new(p.xz().length() - (inner + outer) * 0.5, p.y - y);
            let shift = correction(point, Vec2::new((outer - inner) * 0.5, half_h), r);
            *p += outward * shift.x + Vec3::Y * shift.y;
        };
        // Extend solid cylinders through the axis, so a centre-line impact
        // cannot get pushed into a non-existent central hole.
        push(-SPINE, SPINE, 0., self.tower - 6.);
        push(-PAD, PAD, self.tower - 5., 5.);
        for &y in self.rings {
            push(
                self.radius - RING_WIDTH / 2.,
                self.radius + RING_WIDTH / 2.,
                y,
                RING_HEIGHT / 2.,
            );
        }
        if dist > SPINE - r {
            for rotation in self.arms() {
                let mut local = rotation.inverse() * *p;
                let (center, half) = self.bay();
                let delta = local - center;
                if delta.z.abs() <= half.z + r
                    && delta.y.abs() <= half.y + r
                    && delta.x.abs() <= half.x + r
                {
                    let face = half - delta.abs();
                    let change = if face.z < face.x.min(face.y) {
                        Vec3::Z * (face.z + r).copysign(delta.z)
                    } else {
                        correction(delta.xy(), half.xy(), r).extend(0.)
                    };
                    local += change;
                    *p = rotation * local;
                }
                if local.z < 0. || local.z > self.radius || local.x.abs() > 6. + r {
                    continue;
                }
                for &y in self.rings {
                    let shift = correction(Vec2::new(local.x, local.y - y), Vec2::new(6., 5.), r);
                    if shift != Vec2::ZERO {
                        local += shift.extend(0.);
                        *p = rotation * local;
                    }
                }
            }
        }
        before != *p
    }

    fn build(&self) -> [Mesh; 4] {
        let mut hull = Batch::default();
        let mut lights = Batch::default();
        let mut gate = Batch::default();
        let mut flywheel = Batch::default();
        let vertical = Quat::from_rotation_x(-FRAC_PI_2);
        let v = Vec3::new;
        let top = self.tower;
        // Lift shaft, observation decks, radiator collars and docking platform.
        hull.drum::<24>(Vec3::ZERO, vertical, 16., (top - 6.) * 2., STEEL);
        for (height, radius, length, color) in [
            (-top + 8., 13., 16., CARBON),
            (-top + 17., 18., 8., self.paint),
            (-top + 25., 20., 6., CERAMIC),
            (0., 20.5, 18., self.paint),
            (top - 25., 19., 9., CERAMIC),
            (top - 18., 20.5, 5., self.paint),
            (top - 9., 23., 6., CARBON),
            (top - 4., PAD, 7., CERAMIC),
            (top - 0.4, 24., 0.8, STEEL),
        ] {
            hull.drum::<24>(Vec3::Y * height, vertical, radius, length, color);
        }
        for i in 0..24 {
            let rot = Quat::from_rotation_y(TAU * i as f32 / 24.);
            let panel = |batch: &mut Batch, pos: Vec3, size: Vec3, color| {
                batch.block(rot * pos, size, rot, color)
            };
            panel(&mut hull, v(0., -top + 14., 16.), v(1.9, 22., 4.), STEEL);
            panel(
                &mut lights,
                v(0., top - 26., 19.),
                v(3.3, 1.35, 0.4),
                if i % 4 == 0 { AMBER } else { CYAN },
            );
            panel(
                &mut flywheel,
                v(0., top - 13.4, 17.),
                v(3.7, 2.8, 2.7),
                if i % 3 == 0 { AMBER } else { 0x285563 },
            );
            panel(&mut gate, v(0., top, 22.), v(4., 0.36, 1.18), 0xffffff);
            if i % 3 == 0 {
                panel(&mut gate, v(0., top, 13.5), v(1.2, 0.39, 5.), 0xffffff);
                panel(
                    &mut hull,
                    v(0., top - 2., 27.7),
                    v(4.4, 3., 1.1),
                    self.paint,
                );
            }
        }
        // Staggered hangars, inset airlocks, roof fins and approach lamps.
        let (center, half) = self.bay();
        for rot in self.arms() {
            let p = rot * center;
            let width = half.x * 2.;
            let depth = half.z * 2.;
            let height = half.y;
            hull.loft(
                rot * vertical,
                &[
                    (p - Vec3::Y * height, width * 0.63, depth * 0.69, self.paint),
                    (p - Vec3::Y * (height - 5.), width, depth, STEEL),
                    (p + Vec3::Y * (height - 7.), width, depth, CERAMIC),
                    (
                        p + Vec3::Y * (height - 3.),
                        width * 0.78,
                        depth * 0.74,
                        self.paint,
                    ),
                    (p + Vec3::Y * height, width * 0.63, depth * 0.68, STEEL),
                ],
            );
            let forward = p + rot * Vec3::Z * half.z;
            hull.block(forward, v(width * 0.61, 10., 1.6), rot, CARBON);
            lights.block(
                forward + rot * v(0., 4.25, 0.9),
                v(width * 0.5, 0.77, 0.72),
                rot,
                AMBER,
            );
            for side in [-1., 1.] {
                lights.block(
                    forward + rot * v(width * 0.25, -0.45, 0.9),
                    v(0.48, 8.6, 0.72),
                    rot,
                    CYAN,
                );
                hull.block(
                    p + rot * v(side * width * 0.23, height - 0.14, 0.),
                    v(1.6, 1.1, depth * 0.51),
                    rot,
                    CERAMIC,
                );
            }
            for i in 0..4 {
                hull.block(
                    p + rot * v(0., height + 0.15, (i as f32 - 1.5) * depth * 0.115),
                    v(width * 0.26, 0.56, depth * 0.070),
                    rot,
                    CARBON,
                );
            }
        }
        // Concentric pressure rails, repeating deck windows and vertical ribs.
        const PANELS: usize = 48;
        let angle = TAU / PANELS as f32;
        for &y in self.rings {
            for i in 0..PANELS {
                let rot = Quat::from_rotation_y(i as f32 * angle);
                let segment = |batch: &mut Batch,
                               dy: f32,
                               dr: f32,
                               height: f32,
                               depth: f32,
                               width: f32,
                               color: u32| {
                    let radius = self.radius + dr;
                    let span = 2. * (angle * 0.5).tan() * (radius + depth * 0.5);
                    batch.block(
                        rot * v(0., y + dy, radius),
                        v(span * width, height, depth),
                        rot,
                        color,
                    );
                };
                segment(&mut hull, 0., 0., 12., 15., 1.004, CARBON);
                for side in [-1., 1.] {
                    segment(
                        &mut hull,
                        side * 5.4,
                        0.,
                        4.9,
                        16.8,
                        0.96,
                        if i % 6 == 0 { self.paint } else { CERAMIC },
                    );
                    segment(
                        &mut lights,
                        0.35,
                        side * 7.53,
                        1.26,
                        0.45,
                        0.68,
                        if i % 5 == 0 { AMBER } else { 0x72d6ef },
                    );
                }
                if i % 3 == 0 {
                    segment(&mut hull, 0., 0., RING_HEIGHT, RING_WIDTH, 0.21, STEEL);
                    segment(&mut lights, -1.1, 8.51, 0.75, 0.17, 0.16, AMBER);
                }
            }
            for rot in self.arms() {
                let span = self.radius - SPINE;
                let mid = rot * v(0., y, SPINE + span * 0.5 - 1.);
                hull.block(mid, v(10., 8., span + 8.), rot, STEEL);
                for side in [-1., 1.] {
                    let edge = mid + rot * v(side * 4.4, 0., 0.);
                    hull.block(edge, v(2.6, 9.8, span), rot, self.paint);
                    lights.block(edge + Vec3::Y * 4.93, v(0.72, 0.22, span - 11.), rot, CYAN);
                }
                for i in 1..=5 {
                    let rib = rot * v(0., y, SPINE + (i as f32 / 6.) * span);
                    hull.block(rib, v(11.9, 9.5, 1.6), rot, CERAMIC);
                }
            }
        }
        [
            hull.finish(),
            lights.finish(),
            gate.finish(),
            flywheel.finish(),
        ]
    }

    pub(crate) fn spawn(
        &self,
        commands: &mut Commands,
        meshes: &mut Assets<Mesh>,
        mats: &mut Assets<StandardMaterial>,
        root: Entity,
    ) {
        use crate::station::{StationGateLight, StationModule};
        let [body, windows, gate, wheel] = self.build();
        let metal = mats.add(StandardMaterial {
            metallic: 0.28,
            perceptual_roughness: 0.45,
            ..default()
        });
        let light = mats.add(StandardMaterial {
            base_color: Color::linear_rgb(1.6, 1.6, 1.6),
            unlit: true,
            ..default()
        });
        let clearance = mats.add(StandardMaterial {
            base_color: Color::srgb(0.21, 0.88, 0.91),
            unlit: true,
            ..default()
        });
        commands.entity(root).with_children(|c| {
            c.spawn((
                StationModule,
                Mesh3d(meshes.add(body)),
                MeshMaterial3d(metal),
            ));
            c.spawn((
                StationModule,
                Mesh3d(meshes.add(windows)),
                MeshMaterial3d(light.clone()),
                bevy::light::NotShadowCaster,
            ));
            c.spawn((
                StationGateLight,
                Mesh3d(meshes.add(gate)),
                MeshMaterial3d(clearance),
                bevy::light::NotShadowCaster,
            ));
            c.spawn((
                Flywheel,
                Mesh3d(meshes.add(wheel)),
                MeshMaterial3d(light),
                bevy::light::NotShadowCaster,
            ));
            c.spawn((
                PointLight {
                    color: Color::srgb(0.56, 0.87, 1.),
                    intensity: 80_000.,
                    range: 55.,
                    shadow_maps_enabled: false,
                    ..default()
                },
                Transform::from_translation(self.hover_point(Vec3::ZERO) + Vec3::Y * 4.),
            ));
        });
    }
}

pub(crate) fn rotate(time: Res<Time>, mut wheels: Query<&mut Transform, With<Flywheel>>) {
    for mut tf in &mut wheels {
        tf.rotate_y(time.delta_secs() * 0.23);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_stations_keep_clear_docks_and_open_channels() {
        for seed in [crate::data::HOME_GALAXY_SEED, 0, 1, 2] {
            let station = station_model_for_seed(seed);
            for mesh in station.build() {
                assert_geometry(&mesh, Vec3::splat(150.));
            }
            let mut dock = station.hover_point(Vec3::ZERO);
            assert!(!station.resolve(&mut dock, super::super::SHIP_R));
            let exit = crate::station::station_exit_pos(Vec3::ZERO, seed);
            assert!(!crate::station::station_dock_zone(&exit, Vec3::ZERO, seed));
            let between = Quat::from_rotation_y(TAU / (2. * station.spokes as f32));
            for &y in station.rings {
                let mut open = between * Vec3::new(0., y, station.radius * 0.6);
                assert!(!station.resolve(&mut open, 3.));
                let mut rim = between * Vec3::new(0., y, station.radius);
                assert!(station.resolve(&mut rim, 3.));
                let mut spoke = Vec3::new(0., y, station.radius * 0.6);
                assert!(station.resolve(&mut spoke, 3.));
            }
        }
    }
}
