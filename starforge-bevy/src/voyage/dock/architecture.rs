//! Modular pressure vessel. Coordinates are in metres relative to the port.
//! Merge each material into one draw per section, including handrails and tiles.
use super::*;
use std::f32::consts::{FRAC_PI_2, TAU};

#[derive(Component)]
pub(in crate::voyage) struct Orrery;
const HULL: usize = 0;
const SEAL: usize = 1;
const ALLOY: usize = 2;
const GOLD: usize = 3;
const CELL: usize = 4;
const WHITE: usize = 5;
const BLUE: usize = 6;
const AMBER: usize = 7;
const MOSS: usize = 8;
const SCREEN: usize = 9;
const PANEL: usize = 10;
const DECK: usize = 11;
mod detail;
#[derive(Default)]
struct Kit([Option<Mesh>; 12]);
impl Kit {
    fn add(&mut self, m: usize, mesh: Mesh) {
        match &mut self.0[m] {
            Some(batch) => batch.merge(&mesh).expect("station mesh attribute layouts"),
            slot => *slot = Some(mesh),
        }
    }
    fn panel(&mut self, m: usize, pos: [f32; 3], size: [f32; 3]) {
        self.add(
            m,
            Mesh::from(Cuboid::from_size(size.into()))
                .transformed_by(Transform::from_translation(pos.into())),
        );
    }
    fn shaft(&mut self, m: usize, a: [f32; 3], b: [f32; 3], r: f32) {
        let (a, b) = (Vec3::from(a), Vec3::from(b));
        self.add(
            m,
            Cylinder::new(r, a.distance(b))
                .mesh()
                .resolution(12)
                .build()
                .transformed_by(
                    Transform::from_translation((a + b) * 0.5)
                        .with_rotation(Quat::from_rotation_arc(Vec3::Y, (b - a).normalize())),
                ),
        );
    }
    fn ring(&mut self, m: usize, pos: [f32; 3], r: f32, w: f32, tilt: f32) {
        self.add(
            m,
            Torus::new(r - w, r + w)
                .mesh()
                .major_resolution(64)
                .minor_resolution(8)
                .build()
                .transformed_by(
                    Transform::from_translation(pos.into())
                        .with_rotation(Quat::from_rotation_x(tilt)),
                ),
        );
    }
    fn install(
        self,
        c: &mut Commands,
        parent: Entity,
        mesh: &mut Assets<Mesh>,
        mats: &[Handle<StandardMaterial>],
    ) {
        for (i, part) in self.0.into_iter().enumerate() {
            if let Some(mut part) = part {
                if matches!(i, HULL | ALLOY | SEAL | DECK) {
                    part.generate_tangents().expect("port UVs and normals");
                }
                c.spawn((
                    Mesh3d(mesh.add(part)),
                    MeshMaterial3d(mats[i].clone()),
                    ChildOf(parent),
                ));
            }
        }
    }
}
fn exterior() -> Kit {
    let mut k = Kit::default();
    detail::truss(&mut k);
    // Counter-braced toroidal habitat; illuminated windows run around both decks.
    for (r, z, w, m) in [
        (32., 2., 4.1, HULL),
        (32., -1.3, 1.1, SEAL),
        (32., -2.25, 0.16, BLUE),
        (28., 2., 0.6, ALLOY),
        (36., 2., 0.7, ALLOY),
        (32., 5.9, 0.55, GOLD),
    ] {
        k.ring(m, [0., 0., z], r, w, FRAC_PI_2);
    }
    for i in 0..48 {
        let (s, c) = (i as f32 * TAU / 48.).sin_cos();
        let pt = |r: f32, z: f32| [r * c, r * s, z];
        if i % 6 == 0 {
            k.shaft(ALLOY, pt(10., -3.), pt(30., 2.), 1.25);
            k.shaft(SEAL, pt(10., 8.), pt(29., 1.), 0.85);
            k.shaft(BLUE, pt(11., -4.24), pt(28., -0.22), 0.12);
        }
        k.shaft(
            if i % 6 == 0 { GOLD } else { ALLOY },
            pt(28., -0.4),
            pt(36., -0.4),
            0.42,
        );
        k.shaft(
            if i % 6 == 0 { AMBER } else { WHITE },
            pt(32., -2.48),
            [32. * c - 2.4 * s, 32. * s + 2.4 * c, -2.48],
            0.23,
        );
    }
    for sign in [-1., 1.] {
        // Hinge lines, power conduits and independent photovoltaic blankets.
        k.shaft(SEAL, [sign * 7., 0., 6.], [sign * 100., 0., 6.], 1.3);
        for side in [-1., 1.] {
            k.shaft(
                HULL,
                [sign * 32., side * 8., 3.],
                [sign * 47., 0., 6.],
                0.61,
            );
            k.shaft(
                ALLOY,
                [sign * 34., side * 1.5, 6.],
                [sign * 100., side * 1.5, 6.],
                0.34,
            );
            for i in 0..7 {
                let x = sign * (43. + 8. * i as f32);
                k.panel(ALLOY, [x, side * 15., 6.], [7.86, 25.7, 0.42]);
                k.panel(CELL, [x, side * 15., 5.75], [7.5, 25.3, 0.15]);
                k.panel(CELL, [x, side * 15., 6.25], [7.5, 25.3, 0.15]);
                for j in 0..9 {
                    k.panel(
                        if j % 4 == 0 { GOLD } else { ALLOY },
                        [x, side * (2.5 + 3.13 * j as f32), 5.62],
                        [7.6, 0.09, 0.12],
                    );
                }
                k.panel(ALLOY, [x, side * 15., 5.62], [0.09, 25.3, 0.12]);
            }
        }
        k.panel(AMBER, [sign * 100., 0., 6.], [0.7, 1.8, 1.9]);
        k.shaft(ALLOY, [0., sign * 35., 2.], [0., sign * 53., 2.], 0.36);
        k.panel(WHITE, [0., sign * 53., 2.], [0.7, 0.7, 0.7]);
        k.panel(GOLD, [0., sign * 40., 2.], [3., 3., 4.]);
    }
    // The pressure tunnel is hollow all the way to the bow docking seal.
    for z in [-31.8, -30., -26., -21., -16., -12., -9.] {
        k.ring(SEAL, [0., 0., z], 4.05, 0.8, FRAC_PI_2);
        k.ring(
            if z < -30. { BLUE } else { HULL },
            [0., 0., z - 0.72],
            4.15,
            0.24,
            FRAC_PI_2,
        );
    }
    for i in 0..12 {
        let (s, c) = (i as f32 * TAU / 12.).sin_cos();
        k.shaft(
            ALLOY,
            [4. * c, 4. * s, -30.],
            [6.5 * c, 6.5 * s, -8.2],
            0.38,
        );
        k.shaft(
            if i % 3 == 0 { AMBER } else { GOLD },
            [4. * c, 4. * s, -32.],
            [4. * c, 4. * s, -30.],
            0.29,
        );
    }
    for s in [-1., 1.] {
        k.panel(HULL, [s * 2.42, 0., -19.7], [0.44, 5., 23.5]);
        k.panel(HULL, [0., s * 2.36, -19.7], [4.6, 0.42, 23.5]);
        k.panel(HULL, [s * 6., 0., -8.], [7.3, 7., 0.45]);
        k.panel(ALLOY, [0., s * 2.93, -8.], [5., 1.55, 0.4]);
        k.panel(HULL, [s * 9.3, 0.7, 2.], [0.55, 6.7, 20.]);
        k.panel(HULL, [0., 0.9 + s * 3.3, 2.], [18.5, 0.48, 20.]);
        k.panel(ALLOY, [0., 0.6 + s * 2.65, 11.9], [18.6, 1.05, 0.5]);
    }
    // Radiator strips and piping on the hub.
    for i in 0..12 {
        k.panel(ALLOY, [0., 4.52, -7. + 1.62 * i as f32], [18.8, 0.25, 0.35]);
    }
    k.panel(SEAL, [0., 0., -30.4], [4.7, 4.7, 0.28]);
    k
}
fn promenade() -> Kit {
    let mut k = Kit::default();
    // Baffled approach corridor.
    k.panel(SEAL, [0., -1.8, -19.], [4.5, 0.35, 22.]);
    for i in 0..11 {
        let z = -29. + 2. * i as f32;
        k.panel(ALLOY, [0., -1.62, z], [3.3, 0.07, 1.94]);
        k.panel(SEAL, [0., 1.84, z], [4.45, 0.35, 0.24]);
        k.panel(WHITE, [0., 1.63, z], [1.8, 0.06, 0.19]);
        for s in [-1., 1.] {
            k.panel(SEAL, [2. * s, 0., z], [0.29, 3.72, 0.27]);
            k.panel(BLUE, [s * 1.86, 0.17, z], [0.04, 1.8, 0.14]);
            k.panel(BLUE, [s * 1.49, -1.566, z], [0.08, 0.02, 1.74]);
        }
    }
    // Deck plates, directional tracks and ceiling coffers.
    k.panel(SEAL, [0., -1.88, 2.], [18.2, 0.45, 20.]);
    for x in -4..=4 {
        for z in -4..6 {
            k.panel(
                if x % 2 == 0 { DECK } else { ALLOY },
                [2. * x as f32, -1.62, 1. + 2. * z as f32],
                [1.976, 0.08, 1.966],
            );
        }
    }
    for i in 0..10 {
        let z = -7. + 2. * i as f32;
        k.panel(SEAL, [0., 3.65, z], [18.3, 0.47, 0.26]);
        k.panel(HULL, [0., 3.42, z], [12., 0.12, 0.19]);
        for s in [-1., 1.] {
            k.panel(WHITE, [s * 3.65, 3.31, z], [1.8, 0.08, 0.18]);
            k.panel(BLUE, [s * 3.65, -1.565, z], [0.07, 0.022, 1.9]);
            k.panel(SEAL, [s * 8.7, 0.82, z], [0.62, 5.48, 0.45]);
        }
    }
    for s in [-1., 1.] {
        for x in [1.5, 5., 7.8] {
            k.shaft(ALLOY, [s * x, 3.6, -8.], [s * x, 3.6, 11.8], 0.146);
        }
        k.panel(SEAL, [s * 7.6, 0.55, -0.5], [3.2, 4.45, 9.57]);
        if s > 0. {
            for i in 0..5 {
                let z = -4.4 + 1.94 * i as f32;
                k.panel(HULL, [s * 6., 0.49, z], [0.28, 4.1, 1.83]);
                k.panel(SEAL, [s * 5.84, 0.57, z], [0.18, 1.88, 1.66]);
                k.panel(AMBER, [s * 5.72, 1.87, z], [0.04, 0.13, 1.45]);
                k.panel(ALLOY, [s * 5.71, -0.49, z], [0.45, 0.17, 1.7]);
                for j in 0..7 {
                    k.panel(
                        if j % 3 == 0 { AMBER } else { BLUE },
                        [
                            s * 5.73,
                            0.12 + j as f32 * 0.15,
                            z - 0.52 + j as f32 * 0.035,
                        ],
                        [0.05, 0.054, 0.56 + j as f32 * 0.077],
                    );
                }
                for side in [-1., 1.] {
                    k.shaft(
                        GOLD,
                        [5.69, -1.55, z + 0.66 * side],
                        [5.69, 1.51, z + 0.66 * side],
                        0.064,
                    );
                }
            }
        }
        k.panel(HULL, [s * 7.4, -0.62, 10.], [3.2, 2.2, 3.48]);
        k.panel(BLUE, [s * 7.4, 0.51, 10.], [2.7, 0.1, 2.98]);
    }
    for x in [-8.7, -5.45, -2.9, 2.9, 5.45, 8.7] {
        k.panel(SEAL, [x, 0.8, 11.65], [0.22, 5.86, 0.38]);
        k.panel(HULL, [x, 0.8, 11.4], [0.1, 5.83, 0.12]);
    }
    k.shaft(ALLOY, [-9., -0.53, 11.36], [9., -0.53, 11.36], 0.07);
    k.panel(BLUE, [0., -1.2, 11.32], [17.9, 0.075, 0.12]);
    // The orbital table is also the collision island at the centre of the deck.
    k.shaft(SEAL, [0., -1.61, 2.], [0., -0.59, 2.], 1.54);
    k.shaft(ALLOY, [0., -0.63, 2.], [0., -0.39, 2.], 1.93);
    k.shaft(SEAL, [0., -0.39, 2.], [0., -0.34, 2.], 1.76);
    k.ring(BLUE, [0., -0.4, 2.], 1.93, 0.048, 0.);
    for (r, t) in [(1.02, 0.16), (1.26, 0.56), (1.53, -0.25)] {
        k.ring(BLUE, [0., 0.94, 2.], r, 0.014, t);
    }
    k.add(
        AMBER,
        Sphere::new(0.105)
            .mesh()
            .uv(16, 10)
            .transformed_by(Transform::from_xyz(1.26, 0.94, 2.)),
    );
    detail::gallery(&mut k);
    k
}

pub(super) fn spawn(
    server: &AssetServer,
    c: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    tf: Transform,
    visibility: Visibility,
) {
    let root = c
        .spawn((
            Name::new("Meridian / orbital port"),
            Habitat,
            tf,
            Visibility::Inherited,
            DespawnOnExit(GameState::Voyage),
        ))
        .id();
    let deck = c
        .spawn((
            Name::new("Meridian / gallery"),
            ChildOf(root),
            Interior,
            Transform::IDENTITY,
            visibility,
        ))
        .id();
    let palette = [
        ([0.78, 0.81, 0.82], 0.37, 0.),
        ([0.075, 0.11, 0.145], 0.52, 0.),
        ([0.36, 0.42, 0.48], 0.68, 0.),
        ([0.99, 0.46, 0.09], 0.49, 0.),
        ([0.07, 0.19, 0.39], 0.66, 0.),
        ([0.96, 0.98, 1.], 0.12, 4.),
        ([0.08, 0.85, 1.], 0.14, 3.5),
        ([1., 0.44, 0.07], 0.18, 4.),
        ([0.14, 0.78, 0.5], 0.15, 0.55),
        ([1., 1., 1.], 0., 0.),
        ([0.67, 0.72, 0.78], 0.36, 0.),
        ([0.28, 0.34, 0.41], 0.4, 0.),
    ];
    let mats: [_; 12] = std::array::from_fn(|i| {
        let ([r, g, b], metallic, glow) = palette[i];
        let mut mat = StandardMaterial {
            base_color: Color::srgb(r, g, b),
            emissive: LinearRgba::rgb(r * glow, g * glow, b * glow),
            perceptual_roughness: if metallic > 0.6 { 0.34 } else { 0.51 },
            metallic,
            ..default()
        };
        use crate::voyage::ships::image;
        match i {
            SCREEN => {
                let atlas = image(server, "voyage/ships/instruments.png", true);
                mat.base_color_texture = Some(atlas.clone());
                mat.emissive_texture = Some(atlas);
                mat.emissive = LinearRgba::rgb(2., 2.6, 3.);
            }
            PANEL => mat.base_color_texture = Some(image(server, "voyage/ships/panels.png", true)),
            HULL | SEAL | ALLOY | DECK => {
                let finish = match i {
                    HULL => "enamel",
                    DECK => "tread",
                    _ => "alloy",
                };
                let map = |suffix: &str, srgb| {
                    image(server, format!("voyage/ships/{finish}_{suffix}.png"), srgb)
                };
                mat.base_color_texture = Some(map("base", true));
                mat.normal_map_texture = Some(map("normal", false));
                let orm = map("orm", false);
                mat.occlusion_texture = Some(orm.clone());
                mat.metallic_roughness_texture = Some(orm);
                mat.perceptual_roughness = 0.96;
                mat.clearcoat = if i == HULL { 0.3 } else { 0.08 };
            }
            _ => (),
        }
        materials.add(mat)
    });
    exterior().install(c, root, meshes, &mats);
    promenade().install(c, deck, meshes, &mats);
    c.spawn((
        Orrery,
        ChildOf(deck),
        Transform::from_xyz(0., 0.94, 2.),
        Mesh3d(meshes.add(Sphere::new(0.82).mesh().uv(36, 24))),
        MeshMaterial3d(materials.add(StandardMaterial {
            base_color: Color::srgb(0.04, 0.32, 0.49),
            emissive: LinearRgba::rgb(0.01, 0.19, 0.39),
            metallic: 0.59,
            perceptual_roughness: 0.21,
            ..default()
        })),
    ));
    for (x, y, z, flux, color) in [
        (-4.1, 1.6, 4., 117000., Color::srgb(0.69, 0.94, 1.)),
        (-4.1, 1.6, 0., 99000., Color::srgb(0.96, 0.88, 0.74)),
        (-3., 2.8, -4., 460000., Color::srgb(0.67, 0.89, 1.)),
        (3., 2.8, -3., 405000., Color::srgb(1., 0.82, 0.62)),
        (0., 1.7, 2., 255000., Color::srgb(0.24, 0.73, 1.)),
        (0., 2.8, 8., 530000., Color::srgb(0.89, 0.96, 1.)),
        (0., 1., -11., 150000., Color::srgb(0.79, 0.95, 1.)),
        (0., 1., -18., 170000., Color::srgb(0.79, 0.95, 1.)),
        (0., 1., -26., 170000., Color::srgb(0.79, 0.95, 1.)),
    ] {
        c.spawn((
            PointLight {
                color,
                intensity: flux,
                range: 10.,
                radius: 0.85,
                ..default()
            },
            Transform::from_xyz(x, y, z),
            ChildOf(deck),
        ));
    }
}

#[test]
fn batched_habitat_has_indexed_geometry() {
    for mut kit in [exterior(), promenade()] {
        let n: usize = kit.0.iter().flatten().map(|m| m.count_vertices()).sum();
        assert!(n > 3000 && n < 100000, "{n} station vertices");
        for i in [HULL, SEAL, ALLOY, DECK] {
            if let Some(mesh) = kit.0[i].as_mut() {
                assert!(mesh.indices().is_some());
                mesh.generate_tangents().unwrap();
            }
        }
    }
}
