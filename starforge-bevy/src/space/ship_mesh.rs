//! Four airframes × four ratings. The same bounded library supplies the garage,
//! traders, roaming visitors and player. +Z points aft, including nozzle sockets.
use super::geometry::*;
use bevy::prelude::*;
use std::collections::HashMap;
use std::f32::consts::FRAC_PI_2;

#[derive(Component, Clone)]
pub struct Nozzles(pub(super) Vec<Vec3>);

#[derive(Clone, Copy, Debug, Hash, Eq, PartialEq)]
enum Frame {
    Prospector,
    Courier,
    Striker,
    Insurgent,
}

impl Frame {
    fn from_key(key: &str) -> Self {
        match key {
            "ship_striker" => Self::Striker,
            "ship_dispatcher" => Self::Courier,
            "ship_insurgent" => Self::Insurgent,
            _ => Self::Prospector,
        }
    }
}

struct Pattern {
    meshes: [Handle<Mesh>; 3],
    nozzles: Nozzles,
}

#[derive(Resource, Default)]
pub struct ShipLibrary {
    patterns: HashMap<(&'static str, Frame), Pattern>,
    materials: Option<[Handle<StandardMaterial>; 3]>,
    landing_gear: Option<Handle<Mesh>>,
}

impl ShipLibrary {
    pub(crate) fn spawn(
        &mut self,
        commands: &mut Commands,
        meshes: &mut Assets<Mesh>,
        materials: &mut Assets<StandardMaterial>,
        pos: Vec3,
        yaw: f32,
        class: &crate::data::ShipClass,
        model: &str,
    ) -> Entity {
        let frame = Frame::from_key(model);
        let pattern = self.patterns.entry((class.key, frame)).or_insert_with(|| {
            let (parts, nozzles) = build(class.key, frame);
            Pattern {
                meshes: parts.map(|part| meshes.add(part)),
                nozzles,
            }
        });
        let [hull, glass, light] = self.materials.get_or_insert_with(|| {
            [
                materials.add(StandardMaterial {
                    perceptual_roughness: 0.44,
                    metallic: 0.24,
                    ..default()
                }),
                materials.add(StandardMaterial {
                    base_color: Color::srgba(1., 1., 1., 0.72),
                    alpha_mode: AlphaMode::Blend,
                    emissive: LinearRgba::new(0.005, 0.023, 0.054, 1.0),
                    perceptual_roughness: 0.13,
                    metallic: 0.38,
                    ..default()
                }),
                materials.add(StandardMaterial {
                    base_color: Color::linear_rgb(1.6, 1.6, 1.6),
                    unlit: true,
                    ..default()
                }),
            ]
        });
        let [body, canopy, lamps] = &pattern.meshes;
        let skids = self
            .landing_gear
            .get_or_insert_with(|| meshes.add(landing_gear()));
        commands
            .spawn((
                Mesh3d(body.clone()),
                MeshMaterial3d(hull.clone()),
                pattern.nozzles.clone(),
                Transform::from_translation(pos).with_rotation(Quat::from_rotation_y(yaw)),
                crate::InGame,
            ))
            .with_children(|children| {
                children.spawn((Mesh3d(canopy.clone()), MeshMaterial3d(glass.clone())));
                children.spawn((
                    Skids,
                    Mesh3d(skids.clone()),
                    MeshMaterial3d(hull.clone()),
                    Visibility::Hidden,
                ));
                children.spawn((
                    Mesh3d(lamps.clone()),
                    MeshMaterial3d(light.clone()),
                    bevy::light::NotShadowCaster,
                ));
            })
            .id()
    }
}

#[derive(Component)]
pub(super) struct Skids;

/// The legs are shared among all airframes. Keep the gear retracted on
/// orbital traffic and moving ships, deploy just before touchdown.
pub(super) fn undercarriage(
    ship: Res<super::ShipAsset>,
    mode: Res<super::FlightMode>,
    recall: Res<super::ShipRecall>,
    time: Res<Time>,
    mut q: Query<(&ChildOf, &mut Transform, &mut Visibility), With<Skids>>,
) {
    use super::FlightMode;
    for (parent, mut tf, mut visible) in &mut q {
        if Some(parent.parent()) != ship.entity {
            continue;
        }
        let down = matches!(
            *mode,
            FlightMode::Planet | FlightMode::Seated | FlightMode::AtmoLand
        ) && !recall.active;
        let target = if down { 0. } else { 0.32 };
        let delta = target - tf.translation.y;
        if delta.abs() > 0.0001 {
            let speed = time.delta_secs() * 0.61;
            // Slide the foot into its bay as the piston compresses.
            tf.translation.y += delta.clamp(-speed, speed);
            tf.scale.y = 1. - tf.translation.y * 1.92;
        }
        let next = if tf.translation.y > 0.319 {
            Visibility::Hidden
        } else {
            Visibility::Inherited
        };
        if *visible != next {
            *visible = next;
        }
    }
}

fn landing_gear() -> Mesh {
    let mut legs = Batch::default();
    let v = Vec3::new;
    for side in [-1., 1.] {
        for z in [-1.12, 1.06] {
            let foot = v(side * 0.73, -1.15, z);

            legs.loft(
                Quat::IDENTITY,
                &[
                    (foot - Vec3::Z * 0.47 + Vec3::Y * 0.08, 0.23, 0.1, STEEL),
                    (foot - Vec3::Z * 0.27, 0.35, 0.20, CARBON),
                    (foot + Vec3::Z * 0.36, 0.35, 0.20, STEEL),
                ],
            );

            let hinge = foot + v(-side * 0.24, 0.88, -z * 0.22);
            let axle = foot + Vec3::Y * 0.115;
            let piston = Quat::from_rotation_arc(Vec3::Z, (hinge - axle).normalize());
            let cross = Quat::from_rotation_y(FRAC_PI_2);
            legs.drum::<10>(axle, cross, 0.12, 0.32, STEEL);
            legs.drum::<8>(axle, cross, 0.063, 0.344, AMBER);
            for (t, r, l, c) in [
                (0.27, 0.064, 0.38, CERAMIC),
                (0.46, 0.118, 0.092, AMBER),
                (0.72, 0.112, 0.39, STEEL),
                (0.94, 0.158, 0.17, CARBON),
            ] {
                legs.drum::<8>(axle.lerp(hinge, t), piston, r, l, c);
            }
            let brace = foot + v(0., 0.07, z * 0.23);
            let joint = axle.lerp(hinge, 0.60);
            beam(&mut legs, brace, joint, 0.071, STEEL);
            legs.drum::<8>(joint, cross, 0.074, 0.26, 0xaabac6);
        }
    }
    legs.finish()
}

fn beam(batch: &mut Batch, a: Vec3, b: Vec3, size: f32, color: u32) {
    let delta = b - a;
    let rotation = Quat::from_rotation_arc(Vec3::Z, delta.normalize());
    batch.block(
        (a + b) * 0.5,
        Vec3::new(size, size, delta.length() + size * 0.3),
        rotation,
        color,
    );
}

/// Shoulder, chine and heat shield share a continuous profile. The chine
/// runs all the way around the prow, like the rubber seal on a bathyscaphe.
fn fuselage(hull: &mut Batch, frame: Frame, width: f32, bow: f32, paint: u32, stripe: u32) {
    let nose = match frame {
        Frame::Striker => 0.14,
        Frame::Insurgent => 0.33,
        Frame::Prospector => 0.50,
        Frame::Courier => 0.86,
    };
    let profile = [
        (bow, -0.073, nose, 0.18, STEEL),
        (bow + 0.12, -0.069, nose + 0.16, 0.28, stripe),
        (bow + 0.23, -0.062, nose + 0.26, 0.34, CERAMIC),
        (-1.89, -0.045, width * 0.54, 0.58, CERAMIC),
        (-1.14, -0.033, width * 0.765, 0.79, CERAMIC),
        (-0.85, -0.026, width * 0.84, 0.86, STEEL),
        (-0.80, -0.025, width * 0.85, 0.87, paint),
        (0.49, -0.014, width, 1.10, paint),
        (1.21, -0.010, width, 1.16, paint),
        (1.68, -0.025, width * 0.935, 1.09, STEEL),
        (2.16, -0.068, width * 0.79, 0.84, CARBON),
    ];
    let sections = profile.map(|(z, y, w, h, c)| {
        let ring = [
            (0.48, -1.),
            (0.82, -0.76),
            (0.96, -0.28),
            (0.96, -0.09),
            (1., 0.03),
            (0.95, 0.42),
            (0.72, 0.81),
            (0.39, 1.),
            (-0.39, 1.),
            (-0.72, 0.81),
            (-0.95, 0.42),
            (-1., 0.03),
            (-0.96, -0.09),
            (-0.96, -0.28),
            (-0.82, -0.76),
            (-0.48, -1.),
        ]
        .map(|(u, t)| Vec3::new(u * w * 0.5, y + t * h * 0.5, z));
        (ring, c)
    });
    let mut cap = sections[0].0;
    cap.reverse();
    hull.face(&cap, STEEL);
    for pair in sections.windows(2) {
        let [(a, color), (b, _)] = [pair[0], pair[1]];
        for i in 0..a.len() {
            let j = (i + 1) % a.len();
            let c = match i {
                0 | 14 => STEEL,
                1 | 13 | 15 => CARBON,
                2 | 12 => 0x0c1824,
                3 | 11 => 0x8395a6,
                _ => color,
            };
            hull.face(&[a[i], a[j], b[j], b[i]], c);
        }
    }
    hull.face(&sections.last().unwrap().0, CARBON);
}

/// Open-bottom windscreen. The frame follows the same stations as the
/// glass so its roll hoops stay flush on both the narrow and wide bodies.
fn cockpit(hull: &mut Batch, glass: &mut Batch, lamps: &mut Batch, frame: Frame, stripe: u32) {
    let v = Vec3::new;
    let (span, rise, reach) = match frame {
        Frame::Prospector => (1., 1., 1.),
        Frame::Courier => (1.18, 1.08, 1.),
        Frame::Striker => (0.84, 0.78, 1.16),
        Frame::Insurgent => (0.92, 0.88, 1.05),
    };
    let panels = [
        (-2.14, 0.15, 0.22, 0.056),
        (-1.91, 0.20, 0.337, 0.19),
        (-1.49, 0.24, 0.45, 0.41),
        (-1.05, 0.29, 0.548, 0.58),
        (-0.74, 0.329, 0.59, 0.66),
        (-0.43, 0.36, 0.607, 0.66),
        (-0.088, 0.408, 0.58, 0.557),
        (0.23, 0.445, 0.48, 0.38),
    ]
    .map(|(z, base, w, h)| {
        [
            (1., 0.),
            (0.96, 0.43),
            (0.79, 0.78),
            (0.45, 0.96),
            (0., 1.),
            (-0.45, 0.96),
            (-0.79, 0.78),
            (-0.96, 0.43),
            (-1., 0.),
        ]
        .map(|(x, y)| v(x * w * span, base + y * h * rise, z * reach))
    });
    let tint = [
        0x0c2948, 0x135275, 0x328aa5, 0x225475, 0x225475, 0x328aa5, 0x135275, 0x0c2948,
    ];
    for (idx, seg) in panels.windows(2).enumerate() {
        let [a, b] = [seg[0], seg[1]];
        for (i, color) in tint.iter().enumerate() {
            let j = i + 1;
            let face = [a[i], a[j], b[j], b[i]];
            if idx == 0 || idx == 6 {
                hull.face(&face, if idx == 0 { STEEL } else { CARBON });
            } else {
                glass.face(&face, if idx == 5 { 0x0e3653 } else { *color });
            }
        }
        for i in [0, 8] {
            beam(hull, a[i], b[i], 0.092, CARBON);
            let lift = Vec3::Y * 0.052;
            beam(hull, a[i] + lift, b[i] + lift, 0.026, 0x9eb7bf);
        }
        for i in [2, 6] {
            beam(hull, a[i], b[i], 0.030, STEEL);
        }
    }
    for (i, size, c) in [
        (1, 0.042, CARBON),
        (3, 0.032, STEEL),
        (5, 0.076, CERAMIC),
        (6, 0.039, STEEL),
    ] {
        for edge in panels[i].windows(2) {
            beam(hull, edge[0], edge[1], size, c);
        }
    }
    hull.face(&panels[7], STEEL);
    // Recessed coaming, pilot's seat, instrument bank and twin displays.
    hull.loft(
        Quat::IDENTITY,
        &[
            (v(0., 0.169, -1.99 * reach), 0.442 * span, 0.17, CARBON),
            (v(0., 0.29, -1.37 * reach), 0.92 * span, 0.22, CARBON),
            (v(0., 0.396, -0.58 * reach), 1.16 * span, 0.21, CARBON),
            (v(0., 0.436, 0.20), 0.995 * span, 0.22, STEEL),
        ],
    );
    let seat = Quat::from_rotation_x(0.26);
    hull.block(
        v(0., 0.426 + 0.183 * rise, -0.51 * reach),
        v(0.45 * span, 0.45 * rise, 0.16),
        seat,
        STEEL,
    );
    hull.block(
        v(0., 0.418 + 0.39 * rise, -0.454 * reach),
        v(0.30 * span, 0.14 * rise, 0.14),
        seat,
        CARBON,
    );
    for sign in [-1., 1.] {
        hull.block(
            v(sign * 0.215 * span, 0.418 + 0.206 * rise, -0.58 * reach),
            v(0.052, 0.365 * rise, 0.081),
            seat,
            stripe,
        );
        let p = v(sign * 0.165 * span, 0.322 + 0.133 * rise, -1.36 * reach);
        hull.block(p, v(0.30 * span, 0.121, 0.186), seat, STEEL);
        lamps.block(
            p + v(0., 0.064, 0.02),
            v(0.24 * span, 0.012, 0.113),
            seat,
            CYAN,
        );
    }
}

/// The jaw has a recessed amber optic and a split shield on top. The
/// ceramic cheek doubles as a housing for the rearmost cooling vanes.
fn mining_head(hull: &mut Batch, lamps: &mut Batch, x: f32, paint: u32, stripe: u32) {
    let v = Vec3::new;
    let flat = Quat::IDENTITY;
    let socket = v(x, -0.116, -2.46);
    hull.loft(
        flat,
        &[
            (socket, 0.48, 0.45, CARBON),
            (v(x, -0.11, -2.29), 0.55, 0.52, stripe),
            (v(x, -0.10, -2.16), 0.595, 0.553, paint),
            (v(x, -0.055, -1.45), 0.75, 0.64, paint),
            (v(x, -0.036, -0.94), 0.81, 0.694, STEEL),
            (v(x, -0.033, -0.88), 0.82, 0.699, STEEL),
            (v(x, -0.016, 0.16), 0.78, 0.60, paint),
            (v(x, -0.09, 1.01), 0.59, 0.49, CARBON),
            (v(x, -0.09, 1.24), 0.41, 0.38, STEEL),
        ],
    );
    for (offset, radius, depth, c) in [
        (0.056, 0.202, 0.146, STEEL),
        (0.128, 0.195, 0.063, 0x93a3b1),
        (0.155, 0.169, 0.062, CARBON),
        (0.187, 0.138, 0.029, 0x935722),
    ] {
        hull.drum::<12>(socket - Vec3::Z * offset, flat, radius, depth, c);
    }
    lamps.drum::<12>(socket - Vec3::Z * 0.205, flat, 0.113, 0.016, AMBER);
    lamps.drum::<10>(socket - Vec3::Z * 0.217, flat, 0.051, 0.014, 0xffedb8);
    hull.loft(
        flat,
        &[
            (v(x, 0.128, -2.11), 0.24, 0.103, CERAMIC),
            (v(x, 0.187, -1.72), 0.416, 0.15, CERAMIC),
            (v(x, 0.266, -1.04), 0.536, 0.135, CARBON),
            (v(x, 0.261, -0.97), 0.532, 0.129, CARBON),
        ],
    );
    hull.loft(
        flat,
        &[
            (v(x, 0.244, -0.966), 0.422, 0.192, CARBON),
            (v(x, 0.225, 0.069), 0.416, 0.155, STEEL),
            (v(x, 0.175, 0.51), 0.30, 0.094, paint),
        ],
    );
    for j in 0..5 {
        let t = j as f32;
        hull.block(
            v(x, 0.341 - t * 0.005, -0.83 + t * 0.157),
            v(0.361, 0.038, 0.089),
            Quat::from_rotation_x(0.24),
            0x7892a2,
        );
    }
    for sign in [-1., 1.] {
        let p = v(x + sign * 0.375, -0.055, -1.45);
        let q = v(x + sign * 0.405, -0.036, -0.94);
        beam(hull, p, q, 0.046, CARBON);
        beam(
            hull,
            p + Vec3::Y * 0.081,
            q + Vec3::Y * 0.081,
            0.033,
            stripe,
        );
        let grip = socket + v(sign * 0.223, 0., -0.011);
        hull.loft(
            flat,
            &[
                (grip - Vec3::Z * 0.203, 0.048, 0.13, paint),
                (grip, 0.102, 0.235, STEEL),
                (grip + Vec3::Z * 0.181, 0.13, 0.246, STEEL),
            ],
        );
    }
    lamps.block(v(x, -0.082, 1.248), v(0.222, 0.05, 0.031), flat, AMBER);
}

/// A flared, hollow nozzle. Each petal runs from the outer shroud over
/// the bright lip and back down to the ceramic lining around the throat.
fn thruster(hull: &mut Batch, lamps: &mut Batch, p: Vec3, stripe: u32) {
    let v = Vec3::new;
    let flat = Quat::IDENTITY;
    for (z, r, l, c) in [
        (-0.368, 0.421, 0.836, CARBON),
        (-0.247, 0.488, 0.411, STEEL),
        (-0.152, 0.502, 0.104, stripe),
        (-0.027, 0.455, 0.094, CARBON),
    ] {
        hull.drum::<16>(p + Vec3::Z * z, flat, r, l, c);
    }
    for i in 0..16 {
        let angle = std::f32::consts::TAU / 16.;
        let ray = |k: f32| Quat::from_rotation_z(k * angle) * Vec3::X;
        let a = ray(i as f32);
        let b = ray(i as f32 + 1.);
        let light = i % 2 == 0;
        let profile = [
            (-0.062, 0.433, STEEL),
            (0.046, 0.419, if light { 0x6d8592 } else { STEEL }),
            (0.271, 0.458, if light { 0x485965 } else { CARBON }),
            (0.395, 0.444, 0x98a7b4),
            (0.395, 0.388, if light { STEEL } else { CARBON }),
            (0.263, 0.375, 0x122c49),
            (0.042, 0.32, CARBON),
        ];
        for k in profile.windows(2) {
            let [(z0, r0, c), (z1, r1, _)] = [k[0], k[1]];
            let u = p + Vec3::Z * z0;
            let w = p + Vec3::Z * z1;
            hull.face(&[u + a * r0, u + b * r0, w + b * r1, w + a * r1], c);
        }
        if light {
            let rot = Quat::from_rotation_z((i as f32 + 0.5) * angle);
            hull.block(
                p + rot * v(0.451, 0., 0.139),
                v(0.075, 0.066, 0.397),
                rot,
                CARBON,
            );
            lamps.block(
                p + rot * v(0.491, 0., 0.152),
                v(0.008, 0.035, 0.122),
                rot,
                0x479ba8,
            );
        }
    }
    lamps.drum::<16>(p + Vec3::Z * 0.063, flat, 0.327, 0.031, 0x2076c5);
    hull.drum::<12>(p + Vec3::Z * 0.118, flat, 0.266, 0.103, 0x193956);
    lamps.drum::<12>(p + Vec3::Z * 0.174, flat, 0.216, 0.032, CYAN);
    lamps.drum::<12>(p + Vec3::Z * 0.203, flat, 0.127, 0.038, 0xdcffff);
}

fn build(key: &str, frame: Frame) -> ([Mesh; 3], Nozzles) {
    let (paint, stripe, width, engines) = match key {
        "S" => (0x454355, 0xffcf52, 2.85, 3),
        "A" => (0x665893, 0xc6a1ff, 2.44, 2),
        "B" => (0x216074, CYAN, 2.17, 2),
        _ => (0x677c92, AMBER, 1.98, 1),
    };
    // Distance from keel to wingtip, sweep (negative = forward), chord, prow.
    let (span, sweep, chord, bow) = match frame {
        Frame::Striker => (3.33, 1.45, 0.52, -3.51),
        Frame::Insurgent => (3.18, -1.22, 1.12, -314. / 100.),
        Frame::Courier => (3.08, 0.16, 2.14, -2.76),
        Frame::Prospector => (2.86, 0.44, 1.29, -2.83),
    };
    let mut hull = Batch::default();
    let mut glass = Batch::default();
    let mut lamps = Batch::default();
    let v = Vec3::new;
    let flat = Quat::IDENTITY;
    fuselage(&mut hull, frame, width, bow, paint, stripe);
    cockpit(&mut hull, &mut glass, &mut lamps, frame, stripe);
    hull.loft(
        flat,
        &[
            (v(0., 0.49, 0.14), 1.18, 0.61, CERAMIC),
            (v(0., 0.54, 1.36), 1.17, 0.35, stripe),
            (v(0., 0.5, 1.64), 0.95, 0.31, STEEL),
        ],
    );
    for i in 0..5 {
        hull.block(
            v(0., 0.79 - 0.011 * i as f32, 0.38 + i as f32 * 0.165),
            v(0.62, 0.045, 0.093),
            flat,
            CARBON,
        );
    }
    lamps.block(v(0., 0.54, 1.68), v(0.59, 0.056, 0.05), flat, stripe);
    for side in [-1.0f32, 1.0] {
        // Spanwise profiles. Turning the section frame (not negative scaling)
        // preserves triangle winding and back-face culling on both wings.
        let wing = Quat::from_rotation_y(side * FRAC_PI_2);
        let tip = v(side * span, 0.02, sweep);
        hull.loft(
            wing,
            &[
                (v(side * 0.55, -0.08, 0.19), 3.24, 0.54, STEEL),
                (v(side * 1.22, -0.06, 0.23), 2.75, 0.41, CERAMIC),
                (
                    tip.lerp(v(0., -0.08, 0.19), 0.16),
                    chord + 0.38,
                    0.21,
                    stripe,
                ),
                (tip - Vec3::X * side * 0.12, chord + 0.12, 0.17, paint),
                (tip, chord, 0.16, STEEL),
            ],
        );
        let nav = if side < 0. { 0xff594c } else { 0x53f4a4 };
        // Tip fences are also armoured housings for the navigation lamps.
        let (overhang, height, rake) = match frame {
            Frame::Prospector => (0.178, 0.32, 0.38),
            Frame::Courier => (0.083, 0.187, 0.23),
            Frame::Striker => (0.25, 0.128, 0.43),
            Frame::Insurgent => (0.12, 0.098, -0.23),
        };
        let fence = tip + v(side * overhang, height, rake);
        hull.loft(
            wing,
            &[
                (tip - v(side * 0.086, 0., 0.), chord * 0.92, 0.181, STEEL),
                (
                    tip + v(side * 0.026, 0.034, 0.),
                    chord * 0.858,
                    0.183,
                    paint,
                ),
                (tip.lerp(fence, 0.8), chord * 0.59, 0.083, stripe),
                (fence, chord * 0.47, 0.052, STEEL),
            ],
        );
        lamps.block(fence, v(0.079, 0.064, 0.202), flat, nav);
        // Each empennage has a different rake and cant, from a low,
        // outboard canard-like stabiliser to the courier's vertical rudder.
        let (base, lift, splay, sweep_back, depth) = match frame {
            Frame::Striker => (0.43, 0.89, 0.81, 1.22, 0.358),
            Frame::Insurgent => (0.41, 0.64, 0.83, 0.16, 0.706),
            Frame::Courier => (0.40, 0.57, 0.10, 0.31, 0.983),
            Frame::Prospector => (0.43, 0.98, 0.437, 0.82, 0.50),
        };
        let root = v(side * width * base, 0.14, 1.2);
        let top = root + v(side * splay, lift, sweep_back);
        hull.loft(
            Quat::from_rotation_x(-FRAC_PI_2),
            &[
                (root, 0.232, 1.61, STEEL),
                (root.lerp(top, 0.246), 0.171, 1.264, paint),
                (root.lerp(top, 0.775), 0.096, depth + 0.215, CARBON),
                (root.lerp(top, 0.818), 0.091, depth + 0.171, stripe),
                (top, 0.074, depth, CERAMIC),
            ],
        );
        let trailing = |t: f32, d: f32| root.lerp(top, t) + Vec3::Z * d;
        beam(
            &mut hull,
            trailing(0.246, 0.628),
            trailing(0.775, depth * 0.5 + 0.1),
            0.079,
            STEEL,
        );
        let x = side * 1.62;
        match frame {
            Frame::Prospector => mining_head(&mut hull, &mut lamps, x, paint, stripe),
            Frame::Courier => {
                // Two detachable freight pods with load straps.
                let p = v(side * 1.92, -0.2, 0.54);
                hull.loft(
                    flat,
                    &[
                        (p - Vec3::Z * 1.84, 0.54, 0.48, STEEL),
                        (p - Vec3::Z * 1.39, 0.92, 0.99, paint),
                        (p + Vec3::Z * 1.37, 0.92, 0.99, CARBON),
                        (p + Vec3::Z * 1.6, 0.82, 0.83, STEEL),
                    ],
                );
                hull.loft(
                    flat,
                    &[
                        (p - v(0., 0., 2.01), 0.69, 0.46, CERAMIC),
                        (p - v(0., 0., 1.48), 0.954, 0.88, STEEL),
                        (p - v(0., 0., 1.29), 0.947, 1.003, CARBON),
                    ],
                );
                for k in [-1., 1.] {
                    let q = p + v(0.252 * k, 0.502, 0.031);
                    hull.block(q, v(0.089, 0.067, 2.56), flat, STEEL);
                }
                for z in [-1.08, 0., 1.08] {
                    hull.loft(
                        flat,
                        &[
                            (p + Vec3::Z * z, 0.99, 1.05, stripe),
                            (p + Vec3::Z * (z + 0.12), 0.99, 1.05, CARBON),
                        ],
                    );
                }
                lamps.block(p + Vec3::Z * 1.62, v(0.46, 0.07, 0.08), flat, AMBER);
            }
            Frame::Striker => {
                hull.loft(
                    flat,
                    &[
                        (v(x, 0.04, -1.71), 0.35, 0.36, CARBON),
                        (v(x, 0.04, -1.528), 0.398, 0.416, stripe),
                        (v(x, 0.04, -1.408), 0.451, 0.445, paint),
                        (v(x, 0.04, -0.177), 0.633, 0.539, STEEL),
                        (v(x, 0.04, 1.448), 0.374, 0.379, CARBON),
                    ],
                );
                hull.drum::<8>(v(x, 0.04, -2.158), flat, 0.15, 0.117, STEEL);
                hull.drum::<8>(v(x, 0.04, -1.85), flat, 0.12, 0.91, CARBON);
                lamps.drum::<8>(v(x, 0.04, -2.31), flat, 0.085, 0.04, CYAN);
            }
            Frame::Insurgent => {
                // Forward swept, forked blade tips.
                let p = tip - Vec3::X * side * 0.18;
                hull.loft(
                    flat,
                    &[
                        (v(x, 0.117, -2.361), 0.119, 0.109, CARBON),
                        (v(x, 0.161, -1.454), 0.394, 0.317, stripe),
                        (v(x, 0.166, -1.369), 0.422, 0.33, paint),
                        (v(x, 0.142, 0.105), 0.467, 0.279, STEEL),
                        (v(x, 0.103, 0.721), 0.233, 0.178, CARBON),
                    ],
                );
                lamps.block(v(x, 0.117, -2.373), v(0.075, 0.051, 0.064), flat, 0xff7d42);
                hull.loft(
                    flat,
                    &[
                        (p - v(0., 0.19, 1.56), 0.07, 0.07, stripe),
                        (p - v(0., 0.13, 1.10), 0.17, 0.26, paint),
                        (p, 0.34, 0.44, CARBON),
                        (p + Vec3::Z * 0.78, 0.18, 0.25, STEEL),
                    ],
                );
            }
        }
        // Recessed dorsal thrust vanes, forward running lights and cowl.
        let flank = side * (width * 0.33);
        hull.loft(
            flat,
            &[
                (v(flank, 0.21, -1.41), 0.22, 0.17, CARBON),
                (v(flank, 0.27, -1.25), 0.26, 0.22, stripe),
                (v(flank, 0.30, -1.09), 0.28, 0.21, STEEL),
                (v(flank, 0.42, 0.46), 0.31, 0.22, paint),
            ],
        );
        lamps.block(
            v(flank, 0.227, -1.42),
            v(0.135, 0.056, 0.05),
            flat,
            0xd4fcff,
        );
        for index in 0..4 {
            hull.block(
                v(
                    flank,
                    0.47 + index as f32 * 0.011,
                    -0.42 + index as f32 * 0.16,
                ),
                v(0.24, 0.033, 0.069),
                Quat::from_rotation_x(-0.14),
                CARBON,
            );
        }
        // Recessed bands follow the cranked wing profile from root to tip.
        if matches!(frame, Frame::Striker | Frame::Insurgent) {
            let section = |t: f32| {
                let p = v(side * 1.22, 0.15, 0.23)
                    .lerp(tip.lerp(v(0., -0.08, 0.19), 0.16) + Vec3::Y * 0.111, t);
                let depth = 2.75 + (chord + 0.38 - 2.75) * t;
                (p, depth)
            };
            for (start, end, color) in [
                (0.12, 0.34, paint),
                (0.36, 0.41, stripe),
                (0.76, 0.80, STEEL),
            ] {
                let (a, d) = section(start);
                let (b, e) = section(end);
                hull.loft(
                    wing,
                    &[(a, d * 0.64, 0.025, color), (b, e * 0.64, 0.025, color)],
                );
            }
        }
    }
    let mut exhaust = Vec::with_capacity(engines);
    for i in 0..engines {
        let x = (i as f32 - (engines - 1) as f32 * 0.5) * 1.04;
        let p = v(x, -0.068, 2.36);
        thruster(&mut hull, &mut lamps, p, stripe);
        exhaust.push(p + Vec3::Z * 0.43);
    }
    (
        [hull.finish(), glass.finish(), lamps.finish()],
        Nozzles(exhaust),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_visitors_reuse_all_meshes_and_materials() {
        let mut world = World::new();
        let mut library = ShipLibrary::default();
        let mut meshes = Assets::<Mesh>::default();
        let mut materials = Assets::<StandardMaterial>::default();
        for _ in 0..6 {
            library.spawn(
                &mut world.commands(),
                &mut meshes,
                &mut materials,
                Vec3::ZERO,
                0.,
                &crate::data::SHIP_CLASSES[0],
                "ship",
            );
        }
        world.flush();
        assert_eq!(meshes.len(), 4);
        assert_eq!(materials.len(), 3);
        assert_eq!(world.query::<&Nozzles>().iter(&world).count(), 6);
    }

    #[test]
    fn every_airframe_fits_and_exhaust_is_symmetric() {
        assert_geometry(&landing_gear(), Vec3::from(super::super::SHIP_BOX));
        for &(model, _) in crate::data::SHIP_MODEL_NAMES {
            for class in crate::data::SHIP_CLASSES {
                let (batches, nozzles) = build(class.key, Frame::from_key(model));
                assert!(nozzles.0.windows(2).all(|pair| pair[0].x < pair[1].x));
                assert!(nozzles.0.iter().map(|v| v.x).sum::<f32>().abs() < 1e-6);
                for mesh in batches {
                    assert_geometry(&mesh, Vec3::from(super::super::SHIP_BOX));
                }
            }
        }
    }
}
