//! Four airframes × four ratings. The same bounded library supplies the garage,
//! traders, roaming visitors and player. +Z points aft, including nozzle sockets.
use super::geometry::*;
use bevy::prelude::*;
use std::collections::HashMap;
use std::f32::consts::FRAC_PI_2;

#[derive(Component, Clone, Copy)]
pub struct Nozzles {
    pub(super) main: [Vec3; 2],
    pub(super) lift: [Vec3; 2],
}

#[derive(Clone, Copy, Debug, Hash, Eq, PartialEq)]
pub(super) enum Frame {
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
    meshes: [Handle<Mesh>; 4],
    nozzles: Nozzles,
}

#[derive(Resource, Default)]
pub struct ShipLibrary {
    patterns: HashMap<(&'static str, Frame), Pattern>,
    materials: Option<[Handle<StandardMaterial>; 3]>,
    distant: HashMap<(&'static str, Frame), Handle<Mesh>>,
    landing_gear: Option<Handle<Mesh>>,
}

fn paint_set<'a>(
    pool: &'a mut Option<[Handle<StandardMaterial>; 3]>,
    materials: &mut Assets<StandardMaterial>,
) -> &'a [Handle<StandardMaterial>; 3] {
    pool.get_or_insert_with(|| {
        [
            materials.add(StandardMaterial {
                perceptual_roughness: 0.44,
                metallic: 0.24,
                ..default()
            }),
            materials.add(StandardMaterial {
                base_color: Color::srgba(1., 1., 1., 0.88),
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
    })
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
        let [hull, glass, light] = paint_set(&mut self.materials, materials);
        let [body, canopy, lamps, door] = &pattern.meshes;
        let skids = self
            .landing_gear
            .get_or_insert_with(|| meshes.add(landing_gear()));
        commands
            .spawn((
                Mesh3d(body.clone()),
                MeshMaterial3d(hull.clone()),
                pattern.nozzles,
                Transform::from_translation(pos).with_rotation(Quat::from_rotation_y(yaw)),
                crate::InGame,
            ))
            .with_children(|children| {
                children.spawn((Mesh3d(canopy.clone()), MeshMaterial3d(glass.clone())));
                for side in [-1., 1.] {
                    children.spawn((
                        Door(side),
                        Mesh3d(door.clone()),
                        MeshMaterial3d(hull.clone()),
                        Transform::from_xyz(
                            side * 0.43 * Bay::fit(frame, class.key).scale.x,
                            0.,
                            0.,
                        ),
                    ));
                }
                children.spawn((
                    Skids(0.),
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

/// Keep targeting, path reservations and collision on the persistent root.
/// Only the display child changes, and only when crossing both thresholds.
#[derive(Component)]
pub(super) struct TrafficVisual {
    model: &'static str,
    class: &'static str,
    display: Option<(bool, Entity)>,
}

impl TrafficVisual {
    pub(super) fn new(model: &'static str, class: &'static str) -> Self {
        Self {
            model,
            class,
            display: None,
        }
    }
}

pub(super) fn traffic_lod(
    mut commands: Commands,
    ship: Res<super::ShipState>,
    mut library: ResMut<ShipLibrary>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut traffic: Query<(Entity, &Transform, &mut TrafficVisual)>,
) {
    for (root, pose, mut visual) in &mut traffic {
        let distance = pose.translation.distance_squared(ship.pos.as_vec3());
        let was_near = visual.display.is_some_and(|(near, _)| near);
        let near = distance < if was_near { 195. * 195. } else { 155. * 155. };
        if let Some((previous, entity)) = visual.display {
            if near == previous {
                continue;
            }
            commands.entity(entity).despawn();
        }
        let entity = if near {
            let child = library.spawn(
                &mut commands,
                &mut meshes,
                &mut materials,
                Vec3::ZERO,
                0.,
                crate::data::ship_class_by_key(visual.class),
                visual.model,
            );
            // The traffic root owns cleanup on scene exit.
            commands
                .entity(child)
                .remove::<crate::InGame>()
                .insert(ChildOf(root));
            child
        } else {
            let frame = Frame::from_key(visual.model);
            let key = (visual.class, frame);
            let mesh = library
                .distant
                .entry(key)
                .or_insert_with(|| meshes.add(silhouette(Bay::fit(frame, visual.class))))
                .clone();
            let paint = paint_set(&mut library.materials, &mut materials)[0].clone();
            commands
                .spawn((
                    ChildOf(root),
                    Mesh3d(mesh),
                    MeshMaterial3d(paint),
                    bevy::light::NotShadowCaster,
                ))
                .id()
        };
        visual.display = Some((near, entity));
    }
}

#[derive(Component)]
pub(super) struct Skids(f32);

// Drive both directions with the same deployment fraction. Compress the
// suspension about its mounting point before the carriage slides inboard.
fn gear_pose(extension: f32) -> Transform {
    let ease = |x: f32| {
        let t = x.clamp(0., 1.);
        t * t * (3. - 2. * t)
    };
    let slide = ease((0.65 - extension) / 0.65);
    let compression = ease((1. - extension) / 0.64);
    let height = 1. - 0.57 * compression;
    Transform::from_xyz(0., -0.81 * (1. - height) + 0.119 * slide, 0.).with_scale(Vec3::new(
        1. - 0.077 * slide,
        height,
        1. - 0.062 * slide,
    ))
}

/// The legs are shared among all airframes. Keep the gear retracted on
/// orbital traffic. The pilot controls extension in atmosphere.
pub(super) fn undercarriage(
    ship: Res<super::ShipAsset>,
    state: Res<super::ShipState>,
    mode: Res<super::FlightMode>,
    recall: Res<super::ShipRecall>,
    time: Res<Time>,
    mut q: Query<(&ChildOf, &mut Transform, &mut Visibility, &mut Skids)>,
) {
    use super::FlightMode;
    for (parent, mut tf, mut visible, mut skids) in &mut q {
        if Some(parent.parent()) != ship.entity {
            continue;
        }
        let down = matches!(*mode, FlightMode::Planet | FlightMode::Seated) && !recall.active;
        let delta = time.delta_secs() / 0.68;
        let extension = if *mode == FlightMode::Atmo {
            state.gear_extension
        } else {
            (skids.0 + if down { delta } else { -delta }).clamp(0., 1.)
        };
        if extension != skids.0 {
            skids.0 = extension;
            *tf = gear_pose(extension);
        }
        let next = if extension == 0. {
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
            let foot = v(side * 1.11, -1.15, z);

            legs.loft(
                Quat::IDENTITY,
                &[
                    (foot - Vec3::Z * 0.47 + Vec3::Y * 0.08, 0.23, 0.1, STEEL),
                    (foot - Vec3::Z * 0.27, 0.35, 0.20, CARBON),
                    (foot + Vec3::Z * 0.36, 0.35, 0.20, STEEL),
                ],
            );

            // Recessed tread, hinge housing and replaceable toe plate.
            legs.block(
                foot + v(0., 0.041, -0.305),
                v(0.283, 0.034, 0.071),
                Quat::from_rotation_x(0.36),
                AMBER,
            );
            for i in 0..5 {
                legs.block(
                    foot + v(side * 0.177, -0.044, -0.197 + i as f32 * 0.116),
                    v(0.012, 0.065, 0.064),
                    Quat::from_rotation_x(-0.32),
                    STEEL,
                );
            }
            let hinge = foot + v(-side * 0.045, 0.25, -z * 0.22);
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

/// Single local frame for glazing, cabin furniture, door tracks and camera.
#[derive(Clone, Copy, Debug)]
pub(super) struct Bay {
    pub scale: Vec3,
    pub paint: u32,
    pub trim: u32,
    pub frame: Frame,
}
impl Bay {
    pub(super) fn new(data: &super::ShipData) -> Self {
        Self::fit(Frame::from_key(&data.model), &data.cls)
    }
    fn fit(frame: Frame, key: &str) -> Self {
        let (paint, trim, w) = match key {
            "S" => (0x282633, 0xffbf43, 1.08),
            "A" => (0x665893, 0xc6a1ff, 1.05),
            "B" => (0x216074, CYAN, 1.025),
            _ => match frame {
                Frame::Striker => (0x101928, 0x40f5ff, 1.0),
                Frame::Insurgent => (0x251c29, 0xff5329, 1.0),
                Frame::Prospector => (0x1a2938, 0xff8b18, 1.0),
                Frame::Courier => (0x143b51, 0x52e6cd, 1.0),
            },
        };
        let (x, y, z) = match frame {
            Frame::Striker => (0.484, 0.595, 0.557),
            Frame::Insurgent => (0.524, 0.616, 0.593),
            Frame::Courier => (0.614, 0.683, 0.658),
            Frame::Prospector => (0.552, 0.63, 0.62),
        };
        Self {
            scale: Vec3::new(x * w, y, z),
            paint,
            trim,
            frame,
        }
    }
    pub fn point(self, p: Vec3) -> Vec3 {
        super::cabin::EYE + self.scale * p
    }
    pub fn sill(self) -> Vec3 {
        self.point(Vec3::new(0., -1.11, 5.7))
    }
    /// Wing spar and forward chine stations are also used by the parked collider.
    pub fn chine(self) -> (f32, f32) {
        match self.frame {
            Frame::Striker => (0.53, 3.07),
            Frame::Insurgent => (0.89, 3.29),
            Frame::Prospector => (0.73, 2.75),
            Frame::Courier => (0.88, 1.93),
        }
    }
    pub fn wing_center(self) -> f32 {
        // Keep the trailing edge forward of the exhaust throat.
        self.sill().z - 0.48 - self.root_chord() * 0.5
    }
    pub fn root_chord(self) -> f32 {
        match self.frame {
            Frame::Striker => 4.58,
            Frame::Prospector => 3.74,
            Frame::Insurgent => 3.32,
            Frame::Courier => 3.92,
        }
    }
    pub fn armour(self) -> u32 {
        match self.frame {
            Frame::Prospector => 0xe3e6df,
            Frame::Courier => 0x9ebdc3,
            Frame::Striker => 0x34425a,
            Frame::Insurgent => 0xb62430,
        }
    }
    pub fn roof(self) -> f32 {
        self.point(Vec3::Y * 1.605).y
    }
    pub fn root(self) -> Transform {
        Transform::from_translation(super::cabin::EYE).with_scale(self.scale)
    }
}

#[derive(Component)]
pub(super) struct Door(pub f32);

/// Wrap the deck in pressure panels. No closed geometry crosses the aisle.
fn pressure_hull(h: &mut Batch, glass: &mut Batch, lights: &mut Batch, bay: Bay, bow: f32) {
    let v = Vec3::new;
    let id = Quat::IDENTITY;
    let w = bay.scale.x * 2.16;
    let tail = bay.sill().z;
    let roof = bay.roof();
    let base = bay.point(v(0., -1.32, 0.)).y;
    let (nose, rake, flare) = match bay.frame {
        Frame::Prospector => (0.32, 0.25, 0.39),
        Frame::Courier => (0.66, 0.15, 0.34),
        Frame::Striker => (0.105, 0.34, 0.47),
        Frame::Insurgent => (0.24, 0.29, 0.44),
    };
    let shell = bay.armour();
    let wind = 0x061c33;
    let dark = 0x0d1924;
    // Keel, armoured prow and the lower edge of the wraparound visor.
    let lip = bow + 0.87;
    h.loft(
        id,
        &[
            (v(0., -0.395, bow), nose, 0.088, dark),
            (v(0., -0.402, bow + 0.065), nose + 0.125, 0.144, STEEL),
            (v(0., -0.417, bow + 0.126), nose + 0.211, 0.206, shell),
            (v(0., -0.465, lip), 1.58 * w, 0.36, bay.paint),
            (v(0., -0.56, -1.83), 2.12 * w, 0.66, CARBON),
            (v(0., -0.56, -1.31), 2.19 * w, 0.70, STEEL),
        ],
    );
    for s in [-1., 1.] {
        // A half section runs from the centre of the crown over the chine
        // to the keel. The first section is skewed to rake the windscreen.
        let section = |z: f32, breadth: f32, lift: f32, lean: f32| {
            let outer = w + breadth;
            let y = roof + lift;
            let point = |x: f32, y: f32, offset: f32| v(x * s, y, z + offset * lean);
            [
                point(0., y, -0.16),
                point(w * 0.44, y - 0.009, -0.13),
                point(w * 0.67, y - 0.043, -0.06),
                point(w * 0.86, y - 0.097, 0.),
                point(w + 0.036, y - 0.199, 0.11),
                point(w + breadth * 0.69, 0.53, 0.21),
                point(outer, 0.275, 0.32),
                point(outer + 0.047, 0.135, 0.35),
                point(outer, -0.185, 0.31),
                point(w + 0.15, base + 0.12, 0.14),
                point(w, base, 0.),
                point(0., base, 0.),
            ]
        };
        let belt = [
            bay.paint, shell, shell, shell, bay.paint, shell, bay.trim, CARBON, bay.paint, STEEL,
            dark,
        ];
        let mut first = section(-1.95, 0.19, -0.015, 0.);
        // The black ceramic surround continues past the glass edges.
        let c = v(0., 0.68, -2.21 + rake);
        let a = v(0., -0.286, lip);
        let b = v(s * w * 0.735, -0.235, lip + 0.183);
        let d = v(s * w * 0.625, 0.625, -2.17 + rake);
        let f = v(s * (w + 0.035), 0.455, -1.835);
        let g = v(s * (w + 0.055), -0.244, -2.);
        first[0] = c;
        first[1] = c.lerp(d, 0.57) + v(0., 0.019, 0.);
        first[2] = d;
        first[3] = d + v(0.094 * s, -0.018, 0.04);
        first[4] = f;
        first[5] = f.lerp(g, 0.34);
        first[6] = f.lerp(g, 0.76);
        first[7] = g;
        first[8] = g + v(s * 0.016, -0.098, 0.);
        first[9] = v(s * w, -0.702, -1.87);
        first[10] = v(s * w * 0.81, base, -1.81);
        first[11] = v(0., base, -1.81);
        let face = |mesh: &mut Batch, mut tri: [Vec3; 3], col| {
            if s < 0. {
                tri.reverse();
            }
            mesh.face(&tri, col);
        };
        for (j, p) in [a, a.lerp(b, 0.57), b].windows(2).enumerate() {
            face(glass, [p[0], first[j], first[j + 1]], wind);
            face(glass, [p[0], first[j + 1], p[1]], 0x0d304b);
        }
        for i in 2..7 {
            face(
                glass,
                [b, first[i], first[i + 1]],
                if i == 2 { dark } else { 0x102b3a },
            );
        }
        for (u, t, size, col) in [
            (b, d, 0.046, dark),
            (a, b, 0.065, CARBON),
            (b, g, 0.083, STEEL),
            (f, g, 0.075, bay.paint),
            (b, first[8], 0.065, shell),
        ] {
            beam(h, u, t, size, col);
        }
        // Seal the cheek and the underside back to the keel on each side.
        face(h, [b, g, first[8]], bay.paint);
        for j in 8..11 {
            face(
                h,
                [b, first[j], first[j + 1]],
                if j == 8 { bay.paint } else { STEEL },
            );
        }
        face(h, [a, b, first[11]], CARBON);
        for j in 0..4 {
            beam(h, first[j], first[j + 1], 0.054, dark);
        }
        let rings = [
            first,
            section(-1.73, 0.215, -0.038, 0.16),
            section(-1.26, 0.31, -0.012, 0.65),
            section(-0.79, flare, 0., 1.),
            section(0.21, flare + 0.115, 0., 1.),
            section(0.87, flare + 0.095, -0.01, 0.67),
            section(tail - 0.52, flare + 0.025, -0.016, 0.13),
            section(tail - 0.023, 0.26, -0.04, 0.),
        ];
        for (k, pair) in rings.windows(2).enumerate() {
            for (j, &col) in belt.iter().enumerate() {
                let [a, b, c, d] = [pair[0][j], pair[1][j], pair[1][j + 1], pair[0][j + 1]];
                let col = match (k, j) {
                    (0, 0..=4) => dark,
                    (1, 0..=2) => bay.paint,
                    (2..=5, 1) => CARBON,
                    (2..=4, 2) => bay.paint,
                    (5, 4..=5) => CARBON,
                    (6, 0..=6) => bay.paint,
                    _ => col,
                };
                // Split non-planar panels explicitly to keep flat normals correct.
                face(h, [a, b, c], col);
                face(h, [a, c, d], col);
                if (1..=6).contains(&k) && j < 7 {
                    beam(h, a, d, 0.014, CARBON);
                }
                if j == 2 && (2..=5).contains(&k) {
                    beam(h, a, b, 0.026, bay.trim);
                }
            }
        }
        // Tapered spine follows the centre seam of the visor.
        let crest = |x, y, z| v(s * x, roof + y, z);
        h.loft(
            id,
            &[
                (crest(0.037, -0.015, -1.32), 0.052, 0.043, CARBON),
                (crest(0.092, 0.011, -0.88), 0.172, 0.052, bay.paint),
                (crest(0.115, 0.012, 0.48), 0.192, 0.071, STEEL),
                (crest(0.056, 0.003, tail - 0.14), 0.079, 0.103, CARBON),
            ],
        );
        beam(
            h,
            crest(0.181, 0.043, 0.49),
            crest(0.069, 0.051, tail - 0.194),
            0.024,
            bay.trim,
        );
        // Optical rangefinder sunk into the brow and twin aft service panels.
        let mount = c.lerp(first[1], 0.74) + v(0., 0.089, 0.013);
        h.block(
            mount,
            v(0.305, 0.088, 0.103),
            Quat::from_rotation_x(-0.42),
            CARBON,
        );
        for k in 0..3 {
            let q = mount + v(s * (k as f32 - 1.) * 0.076, 0., -0.059);
            lights.block(
                q,
                v(0.043, 0.026, 0.019),
                id,
                if k == 0 { bay.trim } else { 0x77ddff },
            );
        }
        let cover = v(s * w * 0.335, roof - 0.018, tail - 0.564);
        h.loft(
            id,
            &[
                (cover - Vec3::Z * 0.386, 0.332, 0.045, CARBON),
                (cover - Vec3::Z * 0.309, 0.421, 0.071, bay.paint),
                (cover + Vec3::Z * 0.277, 0.423, 0.073, STEEL),
                (cover + Vec3::Z * 0.336, 0.358, 0.046, STEEL),
            ],
        );
        for k in 0..4 {
            h.block(
                cover + v(0., 0.037, k as f32 * 0.068 - 0.24),
                v(0.25, 0.019, 0.029),
                id,
                CARBON,
            );
        }
        h.block(
            cover + v(0., 0.037, 0.176),
            v(0.139, 0.022, 0.049),
            id,
            bay.trim,
        );
        // Split dorsal radiator, recessed louvres and access catches.
        let x = s * w * 0.34;
        h.loft(
            id,
            &[
                (v(x, roof - 0.02, -0.93), 0.17, 0.05, STEEL),
                (v(x, roof, -0.57), 0.34, 0.074, CARBON),
                (v(x, roof, 0.55), 0.34, 0.073, STEEL),
                (v(x, roof - 0.01, 0.82), 0.21, 0.041, CARBON),
            ],
        );
        for j in 0..9 {
            h.block(
                v(x, roof + 0.042, -0.49 + j as f32 * 0.118),
                v(0.272, 0.034, 0.067),
                Quat::from_rotation_x(-0.38),
                0x697d88,
            );
        }
        for z in [-1.08, 0.96, tail - 0.33] {
            h.block(
                v(0.18 * s, roof - 0.006, z),
                v(0.14, 0.019, 0.042),
                id,
                STEEL,
            );
        }
        // Aft bulkhead fans into the shoulders around the rectangular door sweep.
        let rear = rings.last().unwrap();
        let jamb = bay.scale.x * 0.87;
        let center = v(s * (jamb + 0.18), 0., tail + 0.026);
        let upper = v(s * jamb, 0.78, tail - 0.018);
        let lower = v(s * jamb, base, tail - 0.018);
        // Follow the outside contour in reverse to keep the normals facing aft.
        let mut rim = vec![upper];
        rim.extend_from_slice(&rear[1..11]);
        rim.push(lower);
        for (i, e) in rim.windows(2).enumerate() {
            face(
                h,
                [center, e[1], e[0]],
                if i < 4 { bay.paint } else { CARBON },
            );
        }
        face(h, [center, upper, lower], STEEL);
        face(h, [upper, rear[1], rear[0]], STEEL);
        face(h, [upper, rear[0], v(0., upper.y, upper.z)], STEEL);
        let z = tail + 0.04;
        let x = jamb + 0.053;
        let rail = [
            v(x * s, base + 0.035, z),
            v(x * s, 0.535, z),
            v((x + 0.165) * s, 0.768, z),
            v((x + 0.39) * s, 0.765, z),
        ];
        for ends in rail.windows(2) {
            beam(h, ends[0], ends[1], 0.097, STEEL);
        }
        beam(
            lights,
            v(x * s, 0.081, z + 0.047),
            v(x * s, 0.485, z + 0.047),
            0.024,
            CYAN,
        );
        let x = s * (jamb + 0.32);
        h.loft(
            id,
            &[
                (v(x, -0.055, tail - 0.16), 0.61, 1.69, CARBON),
                (v(x, -0.059, z + 0.03), 0.51, 1.43, shell),
                (v(x, -0.081, z + 0.173), 0.37, 1.12, bay.paint),
            ],
        );
        h.block(v(x, 0.102, z + 0.177), v(0.29, 0.49, 0.023), id, dark);
        for j in 0..6 {
            h.block(
                v(x, -0.084 + j as f32 * 0.074, z + 0.201),
                v(0.264, 0.031, 0.056),
                Quat::from_rotation_x(0.39),
                STEEL,
            );
        }
        lights.block(v(x, 0.411, z + 0.181), v(0.256, 0.041, 0.024), id, 0xff4528);
        for i in 0..3 {
            h.block(
                v(x, -0.365 + i as f32 * 0.061, z + 0.184),
                v(0.202, 0.032, 0.021),
                Quat::from_rotation_z(0.26 * s),
                bay.trim,
            );
        }
    }
    let y = bay.point(v(0., 1.07, 0.)).y;
    h.loft(
        id,
        &[
            (
                v(0., (roof + y) * 0.5, tail - 0.22),
                w * 1.55,
                roof - y - 0.025,
                bay.paint,
            ),
            (
                v(0., (roof + y) * 0.5, tail + 0.036),
                w * 1.24,
                roof - y - 0.045,
                CARBON,
            ),
            (
                v(0., (roof + y) * 0.5, tail + 0.137),
                w * 0.92,
                roof - y - 0.103,
                STEEL,
            ),
        ],
    );
    lights.block(
        v(0., (roof + y) * 0.5, tail + 0.14),
        v(0.43, 0.028, 0.021),
        id,
        0xd2fbff,
    );
    h.block(
        v(0., base + 0.062, tail - 0.038),
        v(w, 0.129, 0.14),
        id,
        STEEL,
    );
}
fn leaf(bay: Bay) -> Mesh {
    let mut b = Batch::default();
    let v = Vec3::new;
    b.block(
        bay.point(v(0., -0.019, 5.578)),
        v(0.86, 2.20, 0.103) * bay.scale,
        Quat::IDENTITY,
        CARBON,
    );
    let mut layer = |x, y, z, w, h, d, c| {
        let p = bay.point(v(x, y, z));
        let a = Vec3::Z * bay.scale.z * d * 0.5;
        let (w, h) = (w * bay.scale.x, h * bay.scale.y);
        b.loft(
            Quat::IDENTITY,
            &[
                (p - a, w, h, c),
                (p + a * 0.44, w, h, c),
                (p + a, w * 0.91, h * 0.967, c),
            ],
        );
    };
    for side in [-1., 1.] {
        let z = |u: f32| 5.578 + side * u;
        layer(0., 0.452, z(0.067), 0.803, 1.167, 0.061, bay.paint);
        layer(0., 0.483, z(0.105), 0.642, 0.842, 0.039, 0x091523);
        layer(0., 0.49, z(0.13), 0.527, 0.717, 0.021, 0x144158);
        layer(0., 0.525, z(0.144), 0.448, 0.544, 0.014, 0x195674);
        layer(0., 0.807, z(0.147), 0.261, 0.032, 0.013, 0x77ccd5);
        layer(0., -0.675, z(0.069), 0.798, 0.793, 0.074, STEEL);
        layer(0., -0.672, z(0.116), 0.613, 0.576, 0.047, bay.paint);
        layer(0., -0.657, z(0.142), 0.371, 0.393, 0.022, CARBON);
        layer(0., -0.655, z(0.156), 0.271, 0.291, 0.022, STEEL);
        layer(0., -0.196, z(0.093), 0.851, 0.281, 0.104, 0x101b24);
        layer(0., -0.196, z(0.158), 0.776, 0.191, 0.058, bay.trim);
        layer(0., -0.196, z(0.196), 0.468, 0.136, 0.03, CARBON);
        layer(0., -0.196, z(0.218), 0.243, 0.043, 0.023, CYAN);
    }
    b.finish()
}
// Longitudinal fairings carry the eye from the visor to the wing shoulders.
// Each cowl uses its own mounting angle and panel break positions.
fn fairings(h: &mut Batch, l: &mut Batch, bay: Bay, s: f32, bow: f32) {
    let v = Vec3::new;
    let w = bay.scale.x * 2.16;
    let z = bay.sill().z;
    let skin = bay.armour();
    let accent = bay.trim;
    let (fin, rise, reach) = match bay.frame {
        Frame::Prospector => (0.93, 1.21, 1.37),
        Frame::Striker => (1.39, 1.19, 1.86),
        Frame::Courier => (0.375, 1.21, 0.84),
        Frame::Insurgent => (1.23, 1.11, -0.46),
    };
    let id = Quat::IDENTITY;
    let p = |x, y, z| v(s * x, y, z);
    let cheek = |x, y, z| p(w * x, y, z);
    h.loft(
        id,
        &[
            (cheek(0.18, -0.333, bow + 0.17), 0.15, 0.096, CARBON),
            (cheek(0.38, -0.291, bow + 0.363), 0.31, 0.166, skin),
            (cheek(0.79, -0.139, bow + 0.87), 0.41, 0.253, skin),
            (cheek(0.989, 0.054, -2.36), 0.379, 0.316, accent),
            (cheek(1.012, 0.096, -2.26), 0.391, 0.35, bay.paint),
            (cheek(1.13, 0.36, -1.56), 0.45, 0.41, skin),
            (cheek(1.18, 0.464, -1.06), 0.414, 0.396, skin),
            (cheek(1.204, 0.52, -0.76), 0.401, 0.329, STEEL),
            (cheek(1.26, 0.452, 0.15), 0.377, 0.298, CARBON),
        ],
    );
    let a = cheek(0.34, -0.283, bow + 0.244);
    let b = cheek(0.897, -0.082, bow + 0.756);
    beam(h, a, b, 0.095, CARBON);
    beam(l, a - Vec3::Z * 0.043, b - Vec3::Z * 0.043, 0.043, 0x8dfaff);
    // Fixed gear wells bridge the hydraulic heads to the pressure shell.
    // Keep the top of each fairing underneath the cabin floor.
    let ceiling = bay.point(Vec3::Y * -1.15).y;
    let y = (ceiling - 0.935) * 0.5;
    for z in [-1.12, 1.06] {
        let at = |dz| p(1.11, y, z + dz);
        let height = ceiling + 0.935;
        h.loft(
            id,
            &[
                (at(-0.58), 0.281, height * 0.47, STEEL),
                (at(-0.324), 0.54, height, skin),
                (at(0.227), 0.54, height, accent),
                (at(0.284), 0.52, height * 0.94, bay.paint),
                (at(0.465), 0.379, height * 0.62, CARBON),
            ],
        );
        h.block(p(1.11, -0.937, z), v(0.368, 0.034, 0.593), id, CARBON);
    }
    // Raised panels taper along the root of each canted rudder.
    let x = w + 0.47;
    h.loft(
        id,
        &[
            (p(x - 0.177, 0.412, -1.08), 0.16, 0.12, CARBON),
            (p(x - 0.071, 0.426, -0.56), 0.426, 0.237, skin),
            (p(x, 0.451, 0.09), 0.684, 0.38, bay.paint),
            (p(x, 0.424, z - 0.84), 0.851, 0.359, accent),
            (p(x, 0.384, z - 0.674), 0.86, 0.391, skin),
            (p(x, 0.297, z - 0.35), 0.877, 0.411, skin),
            (p(x, 0.282, z + 0.127), 0.789, 0.372, CARBON),
        ],
    );
    for i in 0..6 {
        let q = p(x, 0.56 + i as f32 * 0.013, -0.48 + i as f32 * 0.103);
        h.block(
            q,
            v(0.356, 0.045, 0.066),
            Quat::from_rotation_x(-0.29),
            STEEL,
        );
    }
    let root = p(x + 0.109, 0.368, z - 1.14);
    let tip = p(x + 0.109 + fin, rise, z - 1.14 + reach);
    let depth = match bay.frame {
        Frame::Courier => 0.887,
        Frame::Insurgent => 0.539,
        _ => 0.321,
    };
    let q = Quat::from_rotation_x(-FRAC_PI_2);
    let at = |t: f32| root.lerp(tip, t);
    h.loft(
        q,
        &[
            (root, 0.345, 1.8, CARBON),
            (at(0.29), 0.199, 1.562, skin),
            (at(0.67), 0.124, depth + 0.538, bay.paint),
            (at(0.78), 0.112, depth + 0.356, accent),
            (at(0.89), 0.084, depth + 0.185, CARBON),
            (tip, 0.059, depth, STEEL),
        ],
    );
    beam(
        h,
        at(0.35) + Vec3::Z * 0.747,
        at(0.85) + Vec3::Z * (depth * 0.5 + 0.113),
        0.041,
        STEEL,
    );
    l.block(
        tip + Vec3::Z * depth * 0.43,
        v(0.046, 0.024, 0.115),
        id,
        0xff4731,
    );
    // Armoured nacelle petals with recessed seams and lit thrust vector indices.
    let center = p(x, -0.068, z + 0.16);
    for j in 0..12 {
        let r = Quat::from_rotation_z(std::f32::consts::TAU * j as f32 / 12.);
        let point = |y, z| center + r * v(0., y, z);
        let long = if j == 0 || j == 1 || j == 11 {
            0.21
        } else {
            0.
        };
        h.loft(
            r,
            &[
                (point(0.481, -0.574), 0.284, 0.132, STEEL),
                (point(0.537, -0.359), 0.269, 0.16, skin),
                (point(0.524, -0.11 + long), 0.242, 0.104, skin),
                (point(0.49, 0.085 + long), 0.194, 0.066, CARBON),
            ],
        );
        if j % 3 == 0 {
            h.block(point(0.581, -0.215), v(0.108, 0.029, 0.109), r, bay.paint);
            l.block(point(0.599, -0.215), v(0.057, 0.009, 0.05), r, accent);
        }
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
    // Segmented ignition ring remains visible around the recessed core.
    for j in 0..16 {
        let point = |a: f32| {
            let (sin, cos) = (a * std::f32::consts::TAU / 16.).sin_cos();
            p + v(cos * 0.357, sin * 0.357, 0.328)
        };
        beam(
            lamps,
            point(j as f32 + 0.11),
            point(j as f32 + 0.89),
            0.022,
            0x46d6fa,
        );
    }
    lamps.drum::<16>(p + Vec3::Z * 0.063, flat, 0.327, 0.031, 0x2076c5);
    hull.drum::<12>(p + Vec3::Z * 0.118, flat, 0.266, 0.103, 0x193956);
    lamps.drum::<12>(p + Vec3::Z * 0.174, flat, 0.216, 0.032, CYAN);
    lamps.drum::<12>(p + Vec3::Z * 0.203, flat, 0.127, 0.038, 0xdcffff);
}

/// Reversible attitude jets sit directly in the wing. Match the hardpoints
/// to each spar so forward-swept wings retain their distinctive silhouette.
fn lift_pod(hull: &mut Batch, lamps: &mut Batch, bay: Bay, center: Vec3) {
    let v = Vec3::new;
    let flat = Quat::IDENTITY;
    let (fore, aft) = match bay.frame {
        Frame::Courier => (0.84, 0.92),
        Frame::Prospector => (0.75, 0.69),
        Frame::Striker => (0.96, 0.48),
        Frame::Insurgent => (0.47, 1.03),
    };
    hull.loft(
        flat,
        &[
            (center - Vec3::Z * fore, 0.18, 0.09, STEEL),
            (center - Vec3::Z * 0.39, 0.54, 0.31, bay.trim),
            (center - Vec3::Z * 0.32, 0.63, 0.38, bay.armour()),
            (center + Vec3::Z * 0.30, 0.64, 0.39, bay.paint),
            (center + Vec3::Z * aft, 0.31, 0.12, STEEL),
        ],
    );
    let vertical = Quat::from_rotation_x(FRAC_PI_2);
    hull.drum::<12>(center, vertical, 0.3, 0.43, CARBON);
    hull.drum::<12>(center, vertical, 0.259, 0.46, STEEL);
    hull.drum::<12>(center, vertical, 0.198, 0.48, CARBON);
    lamps.drum::<12>(center, vertical, 0.133, 0.501, 0x64cdf5);
    for i in 0..8 {
        let turn = Quat::from_rotation_y(std::f32::consts::TAU * i as f32 / 8.);
        hull.block(
            center + turn * v(0.238, 0., 0.),
            v(0.082, 0.51, 0.089),
            turn,
            if i % 2 == 0 { bay.trim } else { bay.paint },
        );
    }
    lamps.block(
        center + Vec3::Z * aft,
        v(0.19, 0.041, 0.028),
        flat,
        0x5cddfb,
    );
}

pub(super) fn planform(model: &str) -> (f32, f32, f32, f32) {
    dimensions(Frame::from_key(model))
}
fn dimensions(frame: Frame) -> (f32, f32, f32, f32) {
    // Distance from keel to wingtip, sweep (negative = forward), chord, prow.
    match frame {
        Frame::Striker => (3.54, 2.27, 0.57, -3.775),
        Frame::Insurgent => (3.51, -1.39, 0.72, -3.68),
        Frame::Courier => (3.53, 0.64, 1.78, -3.44),
        Frame::Prospector => (3.49, 1.47, 1.09, -3.63),
    }
}
/// At typical orbital distances the doors and segmented engine nozzles
/// are subpixel. Keep the wing sweep, painted shell, visor and twin fins
/// in a single opaque mesh shared by all visitors of this class.
fn silhouette(bay: Bay) -> Mesh {
    let (span, sweep, chord, bow) = dimensions(bay.frame);
    let mut body = Batch::default();
    let v = Vec3::new;
    let width = 4.32 * bay.scale.x;
    let tail = bay.sill().z;
    body.loft(
        Quat::IDENTITY,
        &[
            (v(0., -0.4, bow), 0.4, 0.16, bay.armour()),
            (v(0., -0.4, bow + 0.86), width * 0.7, 0.44, 0x0d2537),
            (v(0., 0., -1.84), width, 1.54, bay.paint),
            (v(0., 0., -1.36), width + 0.44, 1.87, bay.armour()),
            (v(0., 0., tail - 0.35), width + 0.6, 1.87, bay.paint),
            (v(0., 0., tail), width, 1.61, STEEL),
        ],
    );
    for side in [-1., 1.] {
        let p = |x, y, z| v(side * x, y, z);
        let engine = width * 0.5 + 0.47;
        body.loft(
            Quat::from_rotation_y(side * FRAC_PI_2),
            &[
                (
                    p(width * 0.51, -0.06, bay.wing_center()),
                    bay.root_chord(),
                    0.47,
                    bay.armour(),
                ),
                (
                    p(span - 0.4, 0., sweep * 0.84),
                    chord + 0.42,
                    0.24,
                    bay.trim,
                ),
                (p(span + 0.12, 0.17, sweep), chord, 0.12, bay.paint),
            ],
        );
        body.loft(
            Quat::IDENTITY,
            &[
                (p(engine, 0., -1.88), 0.42, 0.44, bay.paint),
                (p(engine, 0., tail - 0.62), 1.25, 1.14, STEEL),
                (p(engine, 0., tail + 0.54), 0.84, 0.84, CYAN),
            ],
        );
        body.loft(
            Quat::from_rotation_x(-FRAC_PI_2),
            &[
                (p(engine, 0.22, tail - 1.1), 0.35, 1.39, bay.paint),
                (p(engine + 0.87, 1.2, tail - 0.4), 0.09, 0.51, bay.trim),
            ],
        );
    }
    body.finish()
}

fn build(key: &str, frame: Frame) -> ([Mesh; 4], Nozzles) {
    let bay = Bay::fit(frame, key);
    let (paint, stripe) = (bay.paint, bay.trim);
    let width = bay.scale.x * 4.32;
    let (span, sweep, chord, bow) = dimensions(frame);
    let mut hull = Batch::default();
    let mut glass = Batch::default();

    let mut lamps = Batch::default();
    let v = Vec3::new;
    let flat = Quat::IDENTITY;
    pressure_hull(&mut hull, &mut glass, &mut lamps, bay, bow);
    let skin_color = bay.armour();
    for side in [-1.0f32, 1.0] {
        // Spanwise profiles. Turning the section frame (not negative scaling)
        // preserves triangle winding and back-face culling on both wings.
        let wing = Quat::from_rotation_y(side * FRAC_PI_2);
        let tip = v(side * span, 0.02, sweep);
        let root_chord = bay.root_chord();
        let elbow = tip.lerp(v(0., -0.08, bay.wing_center()), 0.16);
        hull.loft(
            wing,
            &[
                (
                    v(side * width * 0.482, -0.08, bay.wing_center()),
                    root_chord + 0.43,
                    0.54,
                    STEEL,
                ),
                (
                    v(side * width * 0.574, -0.06, bay.wing_center()),
                    root_chord,
                    0.41,
                    skin_color,
                ),
                (elbow, chord + 0.38, 0.21, paint),
                (tip - Vec3::X * side * 0.12, chord + 0.12, 0.17, stripe),
                (tip, chord, 0.16, STEEL),
            ],
        );
        let nav = if side < 0. { 0xff594c } else { 0x53f4a4 };
        // Tip fences are also armoured housings for the navigation lamps.
        let (overhang, height, rake) = match frame {
            Frame::Prospector => (0.221, 0.49, 0.695),
            Frame::Courier => (0.147, 0.33, 0.142),
            Frame::Striker => (0.19, 0.189, 0.689),
            Frame::Insurgent => (0.17, 0.089, -0.52),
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
        fairings(&mut hull, &mut lamps, bay, side, bow);
        let x = side * (width * 0.5 + 0.39);
        match frame {
            Frame::Prospector => mining_head(&mut hull, &mut lamps, x, paint, stripe),
            Frame::Courier => {
                // Two detachable freight pods with load straps.
                let p = v(side * (width * 0.5 + 0.49), -0.2, 0.54);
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
        // Twin swept chines carry a recessed light strip into the shoulder.
        let station = |x, y, z| v(side * x, y, z);
        let w = width * 0.5;
        let (extension, length) = bay.chine();
        let x = w + extension;
        let edge = station(x, -0.164, -length);
        let kink = station(w + 0.947, 0.045, -1.26);
        let ridge = station(w + 1.065, 0.214, 0.12);
        hull.loft(
            flat,
            &[
                (edge, 0.054, 0.065, STEEL),
                (edge.lerp(kink, 0.22), 0.129, 0.159, skin_color),
                (edge.lerp(kink, 0.73), 0.23, 0.308, paint),
                (kink, 0.30, 0.398, paint),
                (ridge, 0.355, 0.29, skin_color),
                (station(w + 1.075, 0.194, 1.31), 0.079, 0.098, STEEL),
            ],
        );
        hull.loft(
            wing,
            &[
                (station(w + 0.38, 0.036, -0.89), 1.81, 0.36, paint),
                (station(w + 0.96, 0.064, -0.73), 1.18, 0.218, STEEL),
            ],
        );
        let lit_start = edge.lerp(kink, 0.14) + Vec3::Y * 0.064;
        let lit_end = edge.lerp(kink, 0.68) + Vec3::Y * 0.153;
        beam(&mut hull, lit_start, lit_end, 0.068, CARBON);
        beam(
            &mut lamps,
            lit_start + Vec3::Y * 0.032,
            lit_end + Vec3::Y * 0.032,
            0.026,
            stripe,
        );
        // Inset control surfaces follow the actual taper, sweep and dihedral.
        // Keep the hinges on the flat 68% of the octagonal aerofoil.
        let skin = |t: f32, u: f32| {
            let a = v(
                side * width * 0.574,
                0.145,
                bay.wing_center() + root_chord * u,
            );
            let b = elbow + v(0., 0.105, (chord + 0.38) * u);
            a.lerp(b, t) + Vec3::Y * 0.004
        };
        let mut patch = |a, b, u, v, col| {
            let mut pts = [skin(a, u), skin(a, v), skin(b, v), skin(b, u)];
            if side < 0. {
                pts.reverse();
            }
            hull.face(&pts, col);
        };
        for (a, b) in [(0.49, 0.719), (0.73, 0.97)] {
            patch(a, b, 0.149, 0.326, bay.paint);
            patch(a, b, -0.319, -0.291, STEEL);
        }
        patch(0.479, 0.497, -0.273, 0.13, CARBON);
        patch(0.731, 0.775, -0.273, 0.13, bay.trim);
        patch(0.787, 0.799, -0.273, 0.13, bay.paint);
        for k in 0..3 {
            let t = 0.55 + 0.052 * k as f32;
            patch(t, t + 0.022, -0.15, 0.052 - 0.039 * k as f32, STEEL);
        }
        for t in [0.53, 0.67, 0.81, 0.93] {
            beam(&mut hull, skin(t, 0.127), skin(t, 0.231), 0.032, STEEL);
        }
    }
    let lift = [-1., 1.].map(|side| {
        let root = v(side * width * 0.574, -0.06, bay.wing_center());
        let tip = v(side * span, 0.02, sweep);
        let mount = root.lerp(tip, 0.68);
        lift_pod(&mut hull, &mut lamps, bay, mount);
        mount
    });
    let main = [-1., 1.].map(|side| {
        let p = v(side * (width * 0.5 + 0.47), -0.068, bay.sill().z + 0.16);
        hull.loft(
            flat,
            &[
                (p - Vec3::Z * 3.61, 0.49, 0.36, STEEL),
                (p - Vec3::Z * 2.61, 0.91, 0.82, paint),
                (p - Vec3::Z * 1.41, 1.23, 1.18, skin_color),
                (p - Vec3::Z * 0.86, 1.26, 1.22, paint),
                (p - Vec3::Z * 0.76, 1.19, 1.16, stripe),
                (p - Vec3::Z * 0.64, 1.04, 0.99, STEEL),
                (p - Vec3::Z * 0.39, 0.88, 0.86, paint),
            ],
        );
        thruster(&mut hull, &mut lamps, p, stripe);
        p + Vec3::Z * 0.43
    });
    (
        [hull.finish(), glass.finish(), lamps.finish(), leaf(bay)],
        Nozzles { main, lift },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gear_lowers_monotonically_to_the_ground() {
        let pad = Vec3::new(1.11, -1.25, 1.06);
        let mut last = gear_pose(0.).transform_point(pad).y;
        assert!(last > -0.95);
        for i in 1..=120 {
            let y = gear_pose(i as f32 / 120.).transform_point(pad).y;
            assert!(y <= last + 1e-6 && y >= -1.25);
            last = y;
        }
        assert_eq!(gear_pose(1.), Transform::IDENTITY);
    }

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
        assert_eq!(meshes.len(), 5);
        assert_eq!(materials.len(), 3);
        assert_eq!(world.query::<&Nozzles>().iter(&world).count(), 6);
    }

    #[test]
    fn traffic_switches_only_the_display_child_with_hysteresis() {
        let mut app = App::new();
        app.init_resource::<super::super::ShipState>()
            .init_resource::<ShipLibrary>()
            .init_resource::<Assets<Mesh>>()
            .init_resource::<Assets<StandardMaterial>>()
            .add_systems(Update, traffic_lod);
        let root = app
            .world_mut()
            .spawn((
                Transform::from_xyz(0., 0., 360.),
                Visibility::Inherited,
                TrafficVisual::new("ship", "C"),
            ))
            .id();
        let mut fly = |z| {
            app.world_mut()
                .get_mut::<Transform>(root)
                .unwrap()
                .translation
                .z = z;
            app.update();
            let world = app.world();
            let (near, child) = world.get::<TrafficVisual>(root).unwrap().display.unwrap();
            assert_eq!(world.get::<Children>(root).unwrap().len(), 1);
            assert_eq!(world.get::<Nozzles>(child).is_some(), near);
            child
        };
        let far = fly(360.);
        assert_eq!(far, fly(170.));
        let near = fly(142.);
        assert_ne!(far, near);
        assert_eq!(near, fly(170.));
        let next = fly(210.);
        assert_ne!(near, next);
        assert!(app.world().get_entity(near).is_err());
        assert_eq!(app.world().resource::<Assets<Mesh>>().len(), 6);
    }

    // Trace along +Z from the face of the luminous core. A broad wing can
    // obstruct the nozzle even when every vertex is inside SHIP_BOX.
    fn exhaust_is_clear(mesh: &Mesh, socket: Vec3) -> bool {
        let Some(bevy::mesh::VertexAttributeValues::Float32x3(vertices)) =
            mesh.attribute(Mesh::ATTRIBUTE_POSITION)
        else {
            panic!("missing positions")
        };
        let origin = socket - Vec3::Z * 0.20;
        let indices: Vec<_> = mesh.indices().unwrap().iter().collect();
        indices.as_chunks::<3>().0.iter().all(|f| {
            let [a, b, c] = [f[0], f[1], f[2]].map(|i| Vec3::from(vertices[i]) - origin);
            if a.z.max(b.z).max(c.z) < 0. {
                return true;
            }
            let (ab, ac) = (b - a, c - a);
            let area = ab.xy().perp_dot(ac.xy());
            if area.abs() < 1e-8 {
                return true;
            }
            let u = ac.xy().perp_dot(a.xy()) / area;
            let v = a.xy().perp_dot(ab.xy()) / area;
            u < 0. || v < 0. || u + v > 1. || a.z + ab.z * u + ac.z * v < 0.
        })
    }

    #[test]
    fn every_airframe_fits_and_exhaust_is_symmetric() {
        assert_geometry(&landing_gear(), Vec3::from(super::super::SHIP_BOX));
        for &(model, _) in crate::data::SHIP_MODEL_NAMES {
            for class in crate::data::SHIP_CLASSES {
                let frame = Frame::from_key(model);
                let (batches, nozzles) = build(class.key, frame);
                let far = silhouette(Bay::fit(frame, class.key));
                assert_geometry(&far, Vec3::from(super::super::SHIP_BOX));
                assert!(far.count_vertices() * 10 < batches[0].count_vertices());
                assert!(far.indices().unwrap().len() <= 400 * 3);
                assert!(nozzles.main.windows(2).all(|pair| pair[0].x < pair[1].x));
                assert!(nozzles.main.iter().map(|v| v.x).sum::<f32>().abs() < 1e-6);
                assert!(nozzles.lift[0].x < -2.5 && nozzles.lift[1].x > 2.5);
                assert_eq!(nozzles.lift[0].abs(), nozzles.lift[1].abs());
                for &socket in &nozzles.main {
                    assert!(
                        exhaust_is_clear(&batches[0], socket),
                        "{model} {}: obstructed exhaust",
                        class.key
                    );
                }
                for mesh in batches {
                    assert_geometry(&mesh, Vec3::from(super::super::SHIP_BOX));
                }
            }
        }
    }
}
