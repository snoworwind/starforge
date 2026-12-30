//! Close-up EVA hardware in metres. Batch rigid fittings by attachment
//! point, keeping the pressure door, lift and suit skin independent.
mod drum;
pub(super) mod harness;
mod line;
mod nozzle;
use super::{Flight, boarding::TETHER_ANCHOR as GUIDE, scene::Scene, suit::Suit};
use bevy::{light::NotShadowCaster, prelude::*};

// The articulated ball sits ahead of the retaining ring so even
// a horizontal departure clears the rim at full jacket diameter.
const RECESS: f32 = 0.032;
const ALLOY: [f32; 4] = [0.48, 0.52, 0.54, 1.];
const SEAL: [f32; 4] = [0.023, 0.034, 0.046, 1.];
const SAFETY: [f32; 4] = [0.96, 0.34, 0.026, 1.];
pub(super) const SOCKET: Vec3 = Vec3::new(0., 0.059, 0.335);

#[derive(Default)]
struct Fittings(Option<Mesh>);

impl Fittings {
    fn shaft(&mut self, a: Vec3, b: Vec3, radius: f32, colour: [f32; 4]) {
        let tf = along(a, b);
        let part = Cylinder::new(radius, 1.)
            .mesh()
            .resolution(12)
            .build()
            .transformed_by(tf);
        self.merge(part, colour);
    }

    // A rounded ferrule catches a grazing highlight around a recessed port.
    fn ferrule(&mut self, center: Vec3, axis: Vec3, bore: f32, outer: f32) {
        let ring = Torus::new(bore, outer)
            .mesh()
            .major_resolution(12)
            .minor_resolution(6)
            .build()
            .transformed_by(
                Transform::from_translation(center)
                    .with_rotation(Quat::from_rotation_arc(Vec3::Y, axis)),
            );
        self.merge(ring, ALLOY);
    }

    // The rotating ball seats the sewn tube even at an oblique exit.
    // The annular keeper and recessed fasteners share the parent mesh.
    fn swivel(&mut self, center: Vec3, axis: Vec3, scale: f32, recess: f32) {
        let side = axis.any_orthonormal_vector();
        let up = axis.cross(side);
        let ball = Sphere::new(0.021)
            .mesh()
            .uv(16, 10)
            .transformed_by(Transform::from_translation(center));
        self.merge(ball, SAFETY);
        let seat = center - axis * recess;
        if recess > 0. {
            self.shaft(seat, center - axis * 0.009, 0.018, ALLOY);
        }
        let ring = seat - axis * (0.003 * scale);
        self.ferrule(ring, axis, 0.022, 0.031 * scale);
        for i in 0..6 {
            let (s, c) = (i as f32 * std::f32::consts::TAU / 6.).sin_cos();
            let base = seat + (side * c + up * s) * (0.035 * scale);
            self.shaft(
                base - axis * 0.012,
                base + axis * 0.002,
                0.003 * scale,
                ALLOY,
            );
            self.shaft(
                base + axis * 0.002,
                base + axis * 0.0023,
                0.0015 * scale,
                SEAL,
            );
        }
    }

    fn merge(&mut self, mut part: Mesh, colour: [f32; 4]) {
        part.insert_attribute(Mesh::ATTRIBUTE_COLOR, vec![colour; part.count_vertices()]);
        self.append(part);
    }

    fn append(&mut self, part: Mesh) {
        match &mut self.0 {
            Some(mesh) => mesh.merge(&part).expect("compatible fitting layouts"),
            None => self.0 = Some(part),
        }
    }

    fn install(
        self,
        commands: &mut Commands,
        parent: Entity,
        meshes: &mut Assets<Mesh>,
        materials: &mut Assets<StandardMaterial>,
    ) -> Entity {
        commands
            .spawn((
                ChildOf(parent),
                Mesh3d(meshes.add(self.0.unwrap())),
                MeshMaterial3d(materials.add(StandardMaterial {
                    metallic: 0.46,
                    perceptual_roughness: 0.37,
                    ..default()
                })),
            ))
            .id()
    }
}

fn along(a: Vec3, b: Vec3) -> Transform {
    let delta = b - a;
    Transform::from_translation((a + b) * 0.5)
        .with_scale(Vec3::new(1., delta.length(), 1.))
        .with_rotation(Quat::from_rotation_arc(
            Vec3::Y,
            delta.normalize_or(Vec3::Y),
        ))
}

pub(super) fn pack(
    commands: &mut Commands,
    chest: Entity,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
) {
    propulsion_pack().install(commands, chest, meshes, materials);
}

#[cfg(test)]
pub(super) fn pack_mesh() -> Mesh {
    propulsion_pack().0.unwrap()
}

fn propulsion_pack() -> Fittings {
    let mut kit = Fittings::default();
    // Paired nitrogen manifolds with opposed vertical ports and aft jets.
    for side in [-1., 1.] {
        let center = Vec3::new(side * 0.149, 0.22, 0.261);
        let y = 0.143 * Vec3::Y;
        kit.shaft(center - y, center + y, 0.031, SEAL);
        for sign in [-1., 1.] {
            let end = center + sign * y;
            let out = sign * Vec3::Y;
            kit.shaft(end - out * 0.054, end - out * 0.043, 0.035, SAFETY);
            // Mirrored canted ports provide the reverse pair and lateral
            // trim. Start on the outer side of the manifold so neither
            // the oxygen vessel nor the vertical collar masks the lip.
            let base = end - out * 0.023;
            kit.append(nozzle::bell(base, out));
            kit.append(nozzle::bell(base, Vec3::Z));
            let trim = Vec3::new(side * 0.8, 0., -0.6);
            kit.append(nozzle::bell(base + Vec3::X * (side * 0.006), trim));
            let clamp = end - out * 0.064;
            kit.shaft(clamp, clamp + out * 0.008, 0.033, ALLOY);
            let catch = clamp + Vec3::Z * 0.033 + out * 0.004;
            kit.shaft(catch - Vec3::X * 0.01, catch + Vec3::X * 0.01, 0.004, ALLOY);
        }
    }
    kit.shaft(SOCKET - 0.09 * Vec3::Z, SOCKET, 0.038, ALLOY);
    kit.shaft(
        SOCKET - 0.026 * Vec3::Z,
        SOCKET - 0.008 * Vec3::Z,
        0.041,
        SAFETY,
    );
    kit.shaft(SOCKET, SOCKET + 0.002 * Vec3::Z, 0.026, SEAL);
    kit.swivel(SOCKET, Vec3::Z, 1., 0.);
    kit
}

#[derive(Component)]
pub(super) struct Umbilical {
    radial: line::Frame,
    rendered: Option<(line::Route, f32)>,
    mounts: [Entity; 3],
    indicator: drum::Indicator,
    worn: bool,
}

fn plug_tip(end: Vec3, ship_from_suit: Quat, chest: &Transform) -> Vec3 {
    // A short flexible plug follows the animated chest. Calculate its
    // relative deflection in suit space to avoid subtracting world positions.
    let flex = chest.transform_point(SOCKET) - (super::suit::CHEST + SOCKET);
    end + ship_from_suit * flex
}

// The handrails and reel sit proud of the GLB shell. Share their
// dimensions with the EVA collision solver, including the end caps.
pub(super) struct Fitting {
    pub a: Vec3,
    pub b: Vec3,
    pub radius: f32,
    pub reel: bool,
    colour: [f32; 4],
}

pub(super) fn lock_fittings() -> &'static [Fitting] {
    static PARTS: std::sync::OnceLock<Vec<Fitting>> = std::sync::OnceLock::new();
    PARTS.get_or_init(|| {
        let mut parts = Vec::new();
        let mut shaft = |a, b, radius, colour| {
            parts.push(Fitting {
                a,
                b,
                radius,
                colour,
                reel: false,
            })
        };
        for side in [-1., 1.] {
            let z = -12. + side * 1.48;
            for h in [-2.07, -0.71] {
                let grip = Vec3::new(9.46, h, z);
                let span = Vec3::Y * 0.284;
                shaft(grip - span, grip + span, 0.028, SAFETY);
                for tip in [grip - span, grip + span] {
                    shaft(tip - 0.42 * Vec3::X, tip, 0.036, ALLOY);
                    shaft(tip - 0.033 * Vec3::X, tip + 0.019 * Vec3::X, 0.048, SEAL);
                }
            }
        }
        for (a, b, r, c) in [
            (0.54, 0.22, 0.21, SEAL),
            (0.22, 0.15, 0.218, ALLOY),
            (0.15, 0.054, 0.157, SAFETY),
            (0.054, 0.044, 0.096, ALLOY),
            (0.044, 0., 0.061, SEAL),
        ] {
            parts.push(Fitting {
                a: GUIDE - a * Vec3::X,
                b: GUIDE - b * Vec3::X,
                radius: r,
                colour: c,
                reel: true,
            });
        }
        parts
    })
}

pub(super) fn airlock(
    commands: &mut Commands,
    ship: Entity,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    images: &mut Assets<Image>,
) {
    // Keep generated meshes below a pivot. Arrival watches direct GLB
    // children of the ship for AssetServer dependency readiness.
    let pivot = commands
        .spawn((ChildOf(ship), Transform::IDENTITY, Visibility::Inherited))
        .id();
    let mut kit = Fittings::default();
    for part in lock_fittings() {
        let end = if part.reel && part.b == GUIDE {
            GUIDE - Vec3::X * RECESS
        } else {
            part.b
        };
        kit.shaft(part.a, end, part.radius, part.colour);
    }
    kit.swivel(GUIDE, Vec3::X, 1.4, RECESS);
    drum::dial(&mut kit);
    kit.install(commands, pivot, meshes, materials);
    let [dye, relief, tracer, finish] = line::jacket().map(|img| images.add(img));
    let line = materials.add(StandardMaterial {
        base_color_texture: Some(dye),
        normal_map_texture: Some(relief),
        metallic_roughness_texture: Some(finish),
        perceptual_roughness: 1.,
        emissive_texture: Some(tracer),
        emissive: LinearRgba::rgb(1.6, 1.6, 1.6),
        cull_mode: None,
        ..default()
    });
    let mounts = harness::parts().map(|part| {
        let id = part.install(commands, pivot, meshes, materials);
        commands.entity(id).insert(Visibility::Hidden);
        id
    });
    let indicator = drum::Indicator::install(commands, pivot, meshes, materials);
    commands.spawn((
        ChildOf(pivot),
        Umbilical {
            indicator,
            mounts,
            worn: false,
            radial: default(),
            rendered: None,
        },
        Visibility::Hidden,
        // The initial empty tube has a zero-sized AABB.
        bevy::camera::visibility::NoFrustumCulling,
        NotShadowCaster,
        Mesh3d(meshes.add(line::tube())),
        MeshMaterial3d(line),
    ));
}

// Read this frame's local poses after suit animation, before transform
// propagation. The reel reserves a short floating loop near the pack.
pub(super) fn connect(
    mut commands: Commands,
    scene: Res<Scene>,
    flight: Res<Flight>,
    suits: Query<(&Suit, &Visibility), Without<Umbilical>>,
    poses: Query<&Transform, Without<Umbilical>>,
    camera: Query<(&Camera, &Projection, &Transform), With<Camera3d>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut cables: Query<(&mut Umbilical, &Mesh3d, &mut Visibility)>,
) {
    flight.boarding.poll_shell(&mut commands);
    let connection = (|| {
        let end = flight.boarding.eva_socket()?;
        let (suit, visible) = suits.get(scene.explorer).ok()?;
        let [vessel, root, chest] = poses
            .get_many([scene.ship, scene.explorer, suit.chest()])
            .ok()?;
        let inverse = vessel.rotation.inverse();
        let feet = flight.boarding.eva_position()?;
        let mounts = (*visible != Visibility::Hidden)
            .then(|| harness::pose(feet, end, inverse * root.rotation, chest));
        let view = camera.single().ok().and_then(|(camera, projection, eye)| {
            let Projection::Perspective(p) = projection else {
                return None;
            };
            let height = camera.physical_viewport_size()?.y.max(1) as f32;
            Some(line::View {
                eye: inverse * (eye.translation - vessel.translation),
                forward: inverse * (eye.rotation * Vec3::NEG_Z),
                pixel: (p.fov * 0.5).tan() / height,
            })
        });
        Some((end, mounts, view))
    })();
    let reel = flight.boarding.eva_reel();
    for (mut cable, handle, mut visibility) in &mut cables {
        cable
            .indicator
            .update(&mut commands, reel.as_ref().map_or(0., |s| s.paid_out));
        let mut path = [Vec3::ZERO; line::PATH];
        let mut count = 0;
        if let Some((_, Some(poses), _)) = connection {
            for (entity, pose) in cable.mounts.into_iter().zip(poses) {
                commands
                    .entity(entity)
                    .insert((pose, Visibility::Inherited));
            }
            cable.worn = true;
        } else if cable.worn {
            for entity in cable.mounts {
                commands.entity(entity).insert(Visibility::Hidden);
            }
            cable.worn = false;
        }
        if let Some((end, _, _)) = connection {
            for i in 0..super::boarding::CABLE_SEGMENTS {
                let Some((a, b)) = flight.boarding.eva_segment(i, end) else {
                    break;
                };
                if count == 0 {
                    path[0] = a;
                    count = 1;
                }
                if path[count - 1] != b {
                    path[count] = b;
                    count += 1;
                }
            }
            if count >= 2
                && let Some(arc) = flight.boarding.eva_service_loop::<{ line::LOOP }>()
            {
                path[count - 1..count - 1 + line::LOOP].copy_from_slice(&arc);
                count += line::LOOP;
                path[count - 1] = end;
            }
        }
        if count >= 2
            && let Some((end, mounts, view)) = connection
            && let Some(drum) = &reel
        {
            let mut route = line::Route::new(&path[..count], view, |a, b, r| {
                flight.boarding.eva_jacket_clear(a, b, r)
            });
            route.support();
            if let Some([_, shoe, _]) = mounts {
                route.plug(end - shoe.rotation * (Vec3::Z * harness::FERRULE));
            }
            // A mutable Assets borrow would send the whole dynamic tube
            // back to the GPU, including when both ends are motionless.
            let next = (route, drum.paid_out);
            if cable.rendered.as_ref() != Some(&next) {
                let Some(mut mesh) = meshes.get_mut(&handle.0) else {
                    visibility.set_if_neq(Visibility::Hidden);
                    continue;
                };
                next.0.write(&mut mesh, &mut cable.radial, next.1);
                cable.rendered = Some(next);
            }
            visibility.set_if_neq(Visibility::Inherited);
        } else {
            visibility.set_if_neq(Visibility::Hidden);
        }
    }
}

#[test]
fn reel_reaches_backpack_in_all_attitudes() {
    for dir in [Vec3::X, Vec3::NEG_Y, Vec3::Z, Vec3::ONE.normalize()] {
        let end = GUIDE + 120. * dir;
        let line = along(GUIDE, end);
        assert!(line.transform_point(-0.5 * Vec3::Y).distance(GUIDE) < 0.0001);
        assert!(line.transform_point(0.5 * Vec3::Y).distance(end) < 0.0001);
    }
}

#[test]
fn rolled_ports_share_the_manifold_mesh() {
    let mut kit = Fittings::default();
    kit.shaft(Vec3::ZERO, Vec3::Y, 0.022, SEAL);
    let before = kit.0.as_ref().unwrap().count_vertices();
    kit.ferrule(Vec3::Y, Vec3::NEG_Y, 0.014, 0.022);
    let mesh = kit.0.unwrap();
    assert!(mesh.count_vertices() > before);
    assert_eq!(
        mesh.attribute(Mesh::ATTRIBUTE_COLOR).unwrap().len(),
        mesh.count_vertices()
    );
}

#[test]
fn pack_swivel_and_fixed_fairlead_match_their_collision_centres() {
    let mut kit = Fittings::default();
    kit.swivel(GUIDE, Vec3::X, 1.4, RECESS);
    let mesh = kit.0.unwrap();
    let Some(bevy::mesh::VertexAttributeValues::Float32x3(vertices)) =
        mesh.attribute(Mesh::ATTRIBUTE_POSITION)
    else {
        panic!()
    };
    let guard = lock_fittings()
        .iter()
        .find(|f| f.reel && f.b == GUIDE)
        .unwrap();
    for v in vertices {
        let v = Vec3::from_array(*v);
        let nearest = GUIDE.with_x(v.x.clamp(guard.a.x, guard.b.x));
        assert!(v.distance(nearest) < guard.radius);
        if v.yz().distance(GUIDE.yz()) > 0.0211 {
            // Hardware beyond the ball clears a tangential departure.
            assert!(v.x < GUIDE.x - super::boarding::Boarding::CABLE_RADIUS);
        }
    }
    for step in 0..72 {
        let angle = step as f32 * std::f32::consts::TAU / 72.;
        let ship = Quat::from_rotation_x(angle) * Quat::from_rotation_z(0.7);
        let suit = Quat::from_rotation_y(1.5 * angle);
        let chest = Transform::from_translation(super::suit::CHEST + Vec3::Y * 0.003 * angle.sin())
            .with_rotation(Quat::from_rotation_x(0.1 * angle.cos()));
        let feet = GUIDE + Vec3::X * 119.;
        let end = feet + suit * (super::suit::CHEST + SOCKET);
        let tip = plug_tip(end, ship.inverse() * (ship * suit), &chest);
        assert!(tip.distance(feet + suit * chest.transform_point(SOCKET)) < 0.00002);
    }
}
