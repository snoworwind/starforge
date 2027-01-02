use super::super::{EXIT, Eva, Flight, Journal, Line, MOUTH, THRESHOLD, airlock_path, update};
use super::*;
use bevy::gltf::gltf::{Gltf, mesh::util::ReadIndices};

fn load(variant: usize) -> Hull {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("assets")
        .join(ships::MODELS[variant]);
    let glb = Gltf::open(path).unwrap();
    let mesh = glb.meshes().next().unwrap();
    let passage = Sweep::suit(THRESHOLD + Vec3::Y, MOUTH);
    assert!(fittings(&passage, false).next().is_none());
    let parts = ships::SHELL
        .into_iter()
        .map(|i| {
            let primitive = mesh.primitives().nth(i).unwrap();
            let reader = primitive.reader(|_| glb.blob.as_deref());
            let vertices: Vec<_> = reader.read_positions().unwrap().collect();
            let indices = match reader.read_indices().unwrap() {
                ReadIndices::U16(it) => Indices::U16(it.collect()),
                ReadIndices::U32(it) => Indices::U32(it.collect()),
                _ => panic!("unexpected shell indices"),
            };
            // During free flight the leaves are shut. Check the scripted
            // transit separately with both leaves slid open as in ships::animate.
            let shift = match i {
                13 => -1.285,
                14 => 1.285,
                _ => 0.,
            };
            let part = Part { vertices, indices };
            part.visit(|face| {
                if shift != 0. {
                    moving_leaf(face, shift);
                }
                let open = face.map(|v| v + Vec3::Z * shift);
                assert!(
                    passage.hit(open).is_none(),
                    "variant {variant} part {i} obstructs lock"
                );
            })
            .unwrap();
            part
        })
        .collect();
    Hull::build(parts).unwrap()
}

#[test]
fn incomplete_shell_never_produces_a_partial_collider() {
    let part = |i| Part {
        vertices: vec![[0., 0., 0.], [0., 1., 0.], [1., 0., 0.]],
        indices: Indices::U16(vec![0, 1, i]),
    };
    assert!(Hull::build(vec![part(2), part(3)]).is_none());
    assert!(extract(&World::new(), 0).is_none());
}

#[test]
fn both_jambs_lead_to_the_same_open_lock_crossing() {
    for door in [
        Vec3::new(7.26, EXIT.y, -11.36),
        Vec3::new(crate::voyage::boarding::SEALED, EXIT.y, -12.64),
    ] {
        assert_eq!(airlock_path(door, 0.), door);
        assert_eq!(airlock_path(door, 0.2), THRESHOLD);
        assert_eq!(airlock_path(door, 0.8), EXIT);
    }
}

#[test]
fn continuous_cast_catches_both_sides_edges_and_vertices() {
    let panel = [Vec3::ZERO, 4. * Vec3::X, 4. * Vec3::Y];
    for (x, y, separation) in [
        (1., 1., 0.),
        (-0.12, 1., 0.12),
        (-0.09, -0.09, 0.09 * 2_f32.sqrt()),
    ] {
        for sign in [-1., 1.] {
            let a = Vec3::new(x, y, sign * 90.);
            let hit = Sweep::camera(a, a.with_z(-a.z)).hit(panel).unwrap();
            let height = (0.18_f32.powi(2) - separation.powi(2)).sqrt();
            assert!((hit.fraction * 180. - (90. - height)).abs() < 1e-5);
            assert!(hit.normal.is_normalized() && hit.normal.z * sign > 0.);
        }
    }
    // A nearly tangent pass, a parallel edge strike and an initial overlap.
    let a = Vec3::new(-1., 1., 0.181);
    assert!(Sweep::camera(a, a.with_x(3.)).hit(panel).is_none());
    let a = a.with_z(0.);
    let hit = Sweep::camera(a, a.with_x(3.)).hit(panel).unwrap();
    assert!((hit.fraction - 0.205).abs() < 1e-6);
    let p = Vec3::new(1., 1., 0.01);
    assert_eq!(Sweep::camera(p, p).hit(panel).unwrap().fraction, 0.);
}

#[test]
fn suit_sweep_includes_helmet_and_boot_clearance() {
    let deck = [Vec3::ZERO, Vec3::X * 5., Vec3::Z * 5.];
    let high = Vec3::new(1., 3., 1.);
    let low = high.with_y(-3.);
    let boot = Sweep::suit(high, low).hit(deck).unwrap();
    let helmet = Sweep::suit(low, high).hit(deck).unwrap();
    assert!((boot.fraction * 6. - (3. - 1.08)).abs() < 1e-6);
    assert!((helmet.fraction * 6. - (3. - 0.89875)).abs() < 1e-6);
}

#[test]
fn every_full_size_shell_supports_close_inspection_and_safe_recovery() {
    for variant in 0..ships::MODELS.len() {
        let hull = load(variant);
        assert!(hull.faces.len() > 80_000);
        let roof = *hull
            .faces
            .iter()
            .flatten()
            .max_by(|a, b| a.y.total_cmp(&b.y))
            .unwrap();
        // The four variants have different spines. Approach the actual
        // highest point from space and check first contact at the boots.
        let drop = Sweep::suit(roof + Vec3::Y * 3., roof - Vec3::Y * 3.);
        let hit = hull.nearest(&drop).unwrap();
        assert!((hit.fraction * 6. - 1.92).abs() < 1e-5);
        assert!(hull.clear(MOUTH, MOUTH));
        let guide = super::super::TETHER_ANCHOR;
        let near = EXIT.with_x(10.5);
        let recovery = Line::new()
            .route(MOUTH, near + Vec3::Y, Some(&hull))
            .unwrap();
        assert_eq!(recovery.last(), MOUTH);
        for yaw in [
            0.,
            std::f32::consts::FRAC_PI_2,
            -std::f32::consts::FRAC_PI_2,
        ] {
            let socket = near + super::super::pack_offset(yaw);
            let cable = recovery.cable(socket, Some(&hull));
            assert_eq!(cable.count, 1);
            assert_eq!(cable.length(socket), guide.distance(socket));
            assert!(recovery.length(socket) > cable.length(socket) + 8.);
        }
        let far_side = MOUTH.with_x(-35.);
        assert!(!hull.wire_clear(guide, far_side));
        let return_path = Line::new().route(MOUTH, far_side, Some(&hull)).unwrap();
        assert!(return_path.cable(far_side, Some(&hull)).count > 1);
        // Inside the old common envelope, but still outside the real lock.
        let close = MOUTH.with_x(13.);
        assert!(super::super::blocked(close));
        assert!(hull.clear(MOUTH, close));
        let through = MOUTH.with_x(-35.);
        assert!(!hull.clear(MOUTH, through));
        let first = hull.nearest(&Sweep::suit(MOUTH, through)).unwrap();
        let contact = MOUTH.lerp(through, first.fraction);
        assert!((9.5..10.0).contains(&contact.x));
        assert!(hull.clear(MOUTH, contact + Vec3::X * 0.001));
        assert!(!hull.clear(MOUTH, contact - Vec3::X * 0.001));
        let mut v = Vec3::NEG_X * 12.;
        let start = contact + Vec3::X * 1.;
        let stopped = start + hull.travel(start, v * 0.16, &mut v);
        assert!(hull.clear(start, stopped));
        assert!(v.dot(first.normal) > -0.001);
        let arm = hull.camera(MOUTH, through - MOUTH);
        assert!(arm.length() < MOUTH.distance(through));
        assert!(arm.length() > MOUTH.distance(contact));
        for mut feet in [
            Vec3::new(-35., -2., 20.),
            Vec3::new(-18., -2., -15.),
            Vec3::new(0., 0., 60.),
            Vec3::new(2., -18., 0.),
            Vec3::new(0., 20., 0.),
            Vec3::new(27., 1., 0.),
            // Above the inboard aft panels, inside the old wing box.
            Vec3::new(-3.7, 6.2, 34.8),
            close - Vec3::Y,
        ] {
            let center = feet + Vec3::Y;
            let mut line = Line::new()
                .route(MOUTH, center, Some(&hull))
                .unwrap_or_else(|| panic!("unreachable EVA point {center:?} on ship {variant}"));
            let mut length = line.length(center);
            for _ in 0..100 {
                if feet == EXIT {
                    break;
                }
                let old = feet;
                line.reel(&mut feet, 1.6);
                assert!(hull.clear(old + Vec3::Y, feet + Vec3::Y));
                let next = line.length(feet + Vec3::Y);
                assert!(next <= length + 0.001);
                length = next;
            }
            assert_eq!(feet, EXIT);
        }
        // Deterministic work budget rather than a machine-dependent timer.
        for end in [
            through,
            Vec3::new(-43., 9., 44.),
            Vec3::new(0., -8., 35.),
            close,
        ] {
            let mut count = 0;
            hull.any(&Sweep::suit(MOUTH, end), |_| {
                count += 1;
                false
            });
            assert!(count < hull.faces.len() / 16, "{variant}: {count}");
        }
        // A straight change of length can collapse the two radial
        // edges into a single diagonal, nearly 120 m long. Its AABB
        // alone would include most of the ship despite a clear span.
        let guide = Vec3::new(-15., 56., -34.);
        let before = Vec3::new(53., -12., 34.);
        let after = Vec3::new(54., -13., 35.);
        let fan = fan::Fan::new([guide, before, after], 0.);
        let mut visited = 0;
        hull.query(
            |lo, hi| fan.overlaps(lo, hi),
            |_| {
                visited += 1;
                false
            },
        );
        assert!(visited < hull.faces.len() / 128, "{variant}: {visited}");
        assert!(hull.wire_sweep(guide, before, after, 0.));
        inspect_port_shields(&hull);
        fly_to_door_and_return(hull, variant);
    }
}

// The central crown sits proud of the swept-back return panes. A common
// slab would stop the fine cable early and leave the eye or boots behind.
fn inspect_port_shields(hull: &Hull) {
    let mut depths = Vec::new();
    for z in [0.26, 3.86, 7.46] {
        let from = Vec3::new(-16., -1.56, z);
        let arm = Vec3::X * 4.;
        let to = from + arm;
        let wire = hull.nearest(&Sweep::wire(from, to)).unwrap();
        let lens = hull.camera(from, arm);
        let (range, n) = hull.probe(from, arm, 0.).unwrap();
        assert!(wire.normal.x < -0.8 && n.x < -0.8);
        let impact = from + arm * wire.fraction;
        depths.push(impact.x);
        assert!(hull.wire_clear(from, impact - Vec3::X * 0.001));
        assert!(!hull.wire_clear(from, impact + Vec3::X * 0.001));
        assert!(hull.camera_path(from, from + lens));
        assert!(range < lens.x && lens.x < wire.fraction * arm.x);
        let mut speed = Vec3::X * 12.;
        let stopped = from + hull.travel(from, arm, &mut speed);
        assert!(hull.clear(from, stopped));
        assert!(!hull.clear(from, from + Vec3::X * (range + 0.001)));
        assert!(speed.dot(n) > -0.001);
    }
    assert!(depths[1] + 0.15 < depths[0].min(depths[2]));
    assert!((depths[0] - depths[2]).abs() < 0.002);
}

// Follow a real outer service route across the spine, slide toward the
// window and edge along the sill. A close overhang used to exhaust suit
// waypoints with less than half a drum out. The wider detour around the
// cargo shoulder could leave a folded cable at the lock on the way back.
fn visit_port(ready: &Arc<OnceLock<Hull>>, x: f32, z: f32, outside: f32) {
    use super::super::Recovery;
    let (mut log, mut f) = late_pilot(ready, EXIT);
    let hull = ready.get().unwrap();
    let p = f.boarding.eva.as_mut().unwrap();
    p.adopt_shell();
    let dt = 1. / 120.;
    for [u, h, v] in [
        [x, -2., -12.],
        [x, 18., z],
        [outside, 18., z],
        [outside, -2., 3.86],
        [-14.9, -2., 3.86],
        [-14.5, -2., 3.86],
        [-14.9, -2., 0.5],
        [-14.9, -2., 7.5],
    ] {
        let goal = Vec3::new(u, h, v);
        let mut stopped = 0;
        for _ in 0..680 {
            let before = p.feet;
            let delta = (goal - before).clamp_length_max(0.096);
            let mut velocity = delta / dt;
            p.maneuver(&mut velocity, delta, p.carriage(dt), dt);
            assert!(hull.clear(before + Vec3::Y, p.feet + Vec3::Y));
            stopped = if p.feet == before { stopped + 1 } else { 0 };
            if p.feet.distance(goal) < 0.001 || stopped > 5 {
                break;
            }
        }
        checked_wire(p);
        if u == -14.5 {
            assert!(!hull.clear(p.feet + Vec3::Y, goal + Vec3::Y));
            assert!((-14.9..-14.5).contains(&p.feet.x));
        } else {
            assert!(
                p.feet.distance(goal) < 0.001,
                "{goal} stopped at {}",
                p.feet
            );
        }
    }
    assert!(p.cable.count > 1);
    p.recovery = Recovery::Winding;
    let keys = ButtonInput::default();
    for _ in 0..(120 * 45) {
        update(&mut log, &mut f, &keys, Vec2::ZERO, dt);
        let Some(p) = f.boarding.eva.as_ref() else {
            return;
        };
        assert!(p.returning(), "lost recovery at {}", p.feet);
        if p.cycle == 1. {
            checked_wire(p);
        }
    }
    panic!("port inspection exceeded the recovery budget");
}

// Exercise the actual update path, including delayed publication and a
// long frame fast enough to tunnel through both leaves of the closed door.
fn fly_to_door_and_return(hull: Hull, variant: usize) {
    let request = Request::default();
    let line = Line::new();
    assert!(request.candidate(&line, MOUTH).is_none());
    assert!(request.ready.set(hull).is_ok());
    assert!(request.candidate(&line, MOUTH.with_x(-35.)).is_none());
    if variant == 0 {
        visit_port(&request.ready, 18., -8., -19.);
    } else if variant == 1 {
        visit_port(&request.ready, 18., -12., -19.);
        visit_port(&request.ready, 22., 7., -31.);
    }
    late_recovery(&request.ready);
    ease_the_lock_sill(&request.ready);
    round_the_overhead_guide(&request.ready);
    tour_and_retrieve(&request.ready);
    trim_at_airlock(&request.ready);
    let mut log = Journal::new(2);
    log.walker = Some(log.ship);
    let mut f = Flight::default();
    f.boarding.eva = Some(Eva {
        feet: EXIT,
        door: EXIT.with_x(8.),
        cycle: 1.,
        control: Default::default(),
        recovery: super::super::Recovery::Free,
        line,
        cable: line,
        reel: super::super::Reel::at(line.length(MOUTH)),
        socket_offset: super::super::pack_offset(0.),
        request,
    });
    f.boarding.velocity = Vec3::NEG_X * 12.;
    let mut keys = ButtonInput::default();
    for _ in 0..4 {
        let old = f.boarding.eva_position().unwrap();
        update(&mut log, &mut f, &keys, Vec2::ZERO, 0.16);
        let s = f.boarding.eva.as_ref().unwrap();
        assert!(
            s.request
                .hull()
                .unwrap()
                .clear(old + Vec3::Y, s.feet + Vec3::Y)
        );
    }
    assert!((9.5..10.5).contains(&f.boarding.eva_position().unwrap().x));
    let plug = f.boarding.eva_socket().unwrap();
    let anchor = super::super::TETHER_ANCHOR;
    assert_eq!(f.boarding.eva_segment(0, plug), Some((anchor, plug)));
    assert_eq!(f.boarding.eva_segment(1, plug), None);
    assert_eq!(f.boarding.eva_distance(), Some(anchor.distance(plug)));
    // Swing the lens across the actual shut leaves, rails and drum.
    // At low frame rates a single render step can span over 1.3 metres.
    let pilot = f.boarding.eva.as_mut().unwrap();
    let eye = pilot.feet + Vec3::Y * super::super::EYE;
    for hz in [10, 60, 144] {
        pilot.control.boom = None;
        let mut last = eye;
        let mut close = false;
        let mut wide = false;
        for i in 0..=2 * hz {
            let head = Quat::from_rotation_y(i as f32 * std::f32::consts::PI / hz as f32);
            pilot.frame_camera(head, false, 1. / hz as f32);
            let tip = pilot.camera_tip(eye, head);
            let shell = pilot.request.hull().unwrap();
            assert!(shell.camera_path(last, tip), "{hz} Hz {i}: {last} to {tip}");
            assert!(shell.camera_path(eye, tip));
            close |= eye == tip;
            wide |= eye.distance(tip) > 3.;
            last = tip;
        }
        assert!(close && wide);
    }
    // Turn the pack through a full revolution while brushing the closed
    // hatch. Every drawn span, including the first one, must remain clear.
    for turn in 1..=24 {
        log.walker.as_mut().unwrap().yaw = log.ship.yaw + turn as f32 * std::f32::consts::TAU / 24.;
        update(&mut log, &mut f, &keys, Vec2::ZERO, 1. / 60.);
        let s = f.boarding.eva.as_ref().unwrap();
        let shell = s.request.hull().unwrap();
        let socket = f.boarding.eva_socket().unwrap();
        assert!(s.cable.clears_suit(s.feet, s.socket_offset));
        for i in 0..s.cable.count {
            let (a, b) = f.boarding.eva_segment(i, socket).unwrap();
            assert!(shell.wire_clear(a, b), "{turn}: {a} to {b}");
        }
    }
    keys.press(KeyCode::KeyE);
    for _ in 0..40 {
        if f.boarding.eva.is_none() {
            break;
        }
        update(&mut log, &mut f, &keys, Vec2::ZERO, 0.16);
    }
    assert!(f.boarding.eva.is_none());
    assert_eq!(f.boarding.velocity, Vec3::ZERO);
}

#[test]
fn turning_a_taut_pack_cannot_pay_out_more_than_the_reel() {
    use super::super::{ReelStep, TETHER_ANCHOR, TETHER_LENGTH, pack_offset};
    let request = Request::default();
    assert!(
        request
            .ready
            .set(Hull {
                nodes: Vec::new(),
                faces: Vec::new(),
            })
            .is_ok()
    );
    let mut f = Flight::default();
    let mut log = Journal::new(2);
    let mut walker = log.ship;
    walker.yaw += std::f32::consts::FRAC_PI_2;
    log.walker = Some(walker);
    let feet = TETHER_ANCHOR + Vec3::X * TETHER_LENGTH - pack_offset(0.);
    f.boarding.eva = Some(Eva {
        feet,
        door: THRESHOLD,
        cycle: 1.,
        control: Default::default(),
        recovery: super::super::Recovery::Free,
        line: Line::new(),
        cable: Line::direct(),
        reel: super::super::Reel::at(TETHER_LENGTH),
        socket_offset: pack_offset(0.),
        request,
    });
    let s = f.boarding.eva.as_mut().unwrap();
    s.adopt_shell();
    assert!(s.request.hull().is_some());
    let paid = s.reel.deployed();
    assert_eq!(
        s.try_reel(pack_offset(std::f32::consts::FRAC_PI_2), 0.01, 0., 0.01),
        ReelStep::TooLong
    );
    assert_eq!(s.feet, feet);
    assert_eq!(s.reel.deployed(), paid);
    assert_eq!(
        s.try_reel(pack_offset(0.), 0.01, 0., 0.01),
        ReelStep::Advanced
    );
    assert!(s.cable.length(s.feet + s.socket_offset) <= TETHER_LENGTH);
    update(&mut log, &mut f, &ButtonInput::default(), Vec2::ZERO, 0.1);
    let new_feet = f.boarding.eva_position().unwrap();
    // Body yaw no longer pulls the waist traveller through the suit.
    assert!(new_feet.x >= feet.x - 0.011);
    let socket = f.boarding.eva_socket().unwrap();
    assert!(socket.distance(new_feet + pack_offset(0.)) < 1e-5);
    assert!(f.boarding.eva_distance().unwrap() <= TETHER_LENGTH);
}

#[test]
fn tapered_sides_stop_knife_edges_and_points_between_the_balls() {
    let aspect = 0.75;
    for (y0, r0, y1, r1) in [
        (-0.78_f32, 0.4, -0.08, 0.49),
        (-0.08, 0.49, 0.4, 0.415),
        (0.4, 0.415, 0.715, 0.245),
    ] {
        let slope = aspect * (r1 - r0) / (y1 - y0);
        let radius = (r0 + r1) * 0.5;
        let y = (y0 + y1) * 0.5 - radius * slope * aspect;
        let reach = radius * (1. - slope * slope).sqrt();
        let normal = Vec3::new(reach / radius, slope / aspect, 0.).normalize();
        for tip in [false, true] {
            let z = if tip { 0. } else { 1. };
            let ridge = [
                Vec3::new(0., y, -z),
                Vec3::new(0., y, z),
                Vec3::new(-1., y, 0.),
            ];
            let hit = Sweep::suit(Vec3::X * 3., Vec3::NEG_X * 3.)
                .hit(ridge)
                .unwrap();
            assert!((3. - 6. * hit.fraction - reach).abs() < 1e-5);
            assert!(hit.normal.distance(normal) < 1e-5);
            let touch = Vec3::X * reach;
            assert!(!Sweep::covers(Vec3::Y * (1. + y) - touch, 0.0001));
            assert!(
                Sweep::suit(touch - Vec3::X * 0.001, touch)
                    .hit(ridge)
                    .is_some()
            );
            if y > 0. {
                // Approach axially from past the cone's mathematical apex.
                let up = Sweep::suit(touch - Vec3::Y * 3., touch + Vec3::Y * 3.);
                assert!((up.hit(ridge).unwrap().fraction - 0.5).abs() < 1e-5);
            }
        }
    }
}

fn panels(faces: &[Face]) -> Hull {
    Hull::build(vec![Part {
        vertices: faces.iter().flatten().map(|p| p.to_array()).collect(),
        indices: Indices::U32((0..(faces.len() * 3) as u32).collect()),
    }])
    .unwrap()
}

#[test]
fn two_contacts_preserve_motion_along_the_crease_and_lens_clearance() {
    let floor = [
        Vec3::new(-10., 0., -10.),
        Vec3::new(10., 0., -10.),
        Vec3::new(0., 0., 10.),
    ];
    let hull = panels(&[floor, floor.map(|p| Vec3::new(p.y, p.x, p.z))]);
    let start = Vec3::new(2., 2., 0.);
    let mut velocity = Vec3::new(-3., -3., 3.);
    let end = start + hull.travel(start, velocity, &mut velocity);
    assert!(hull.clear(start, end));
    assert!(
        (end.x - 0.492).abs() < 1e-4 && (end.y - 1.082).abs() < 1e-4,
        "{end}"
    );
    assert!((end.z - 3.).abs() < 1e-5 && velocity.distance(Vec3::Z * 3.) < 1e-5);
    let eye = end + Vec3::Y * 0.56;
    let arm = hull.camera(eye, Vec3::new(-3., 0., 1.));
    assert!(((eye + arm).x - 0.184).abs() < 1e-5);
    assert!(hull.nearest(&Sweep::camera(eye, eye + arm)).is_none());
}

#[test]
fn turning_suit_skin_and_thruster_pack_fit_the_full_yaw_envelope() {
    use crate::voyage::{eva_kit, suit};
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/voyage/suit/sol.glb");
    let glb = Gltf::open(path).unwrap();
    // Include both extrema of shoulder drift and the intermediate
    // arm fold, when the fingertips protrude furthest from the hips.
    let mut skins = Vec::new();
    for floating in [0., 0.18, 0.36, 0.5, 0.7, 0.9, 1.] {
        for turn in [-1., 0., 1.] {
            for phase in [1.2, 3.6] {
                skins.push(suit::eva_skin(floating, turn, phase, Vec3::ZERO, false, 0.));
            }
        }
    }
    // Sample opposing thrust, automatic take-up and absorber loading
    // against the same skinned vertices, including the articulated gloves.
    for dir in [
        Vec3::X,
        Vec3::Y,
        Vec3::Z,
        Vec3::NEG_X,
        Vec3::NEG_Y,
        Vec3::NEG_Z,
    ] {
        for (turn, time, returning, tension) in [
            (-1., 0.45, false, 0.),
            (1., 2.15, true, 0.),
            (0., 4.6, false, 2100.),
        ] {
            skins.push(suit::eva_skin(1., turn, time, dir * 8., returning, tension));
        }
    }
    let mut count = 0;
    for primitive in glb.meshes().next().unwrap().primitives() {
        let reader = primitive.reader(|_| glb.blob.as_deref());
        let joints = reader.read_joints(0).unwrap().into_u16();
        let weights = reader.read_weights(0).unwrap().into_f32();
        for ((p, indices), weights) in reader.read_positions().unwrap().zip(joints).zip(weights) {
            let p = Vec3::from_array(p);
            count += 1;
            for skin in &skins {
                let mut skinned = Vec3::ZERO;
                for (joint, weight) in indices.into_iter().zip(weights) {
                    if weight > 0. {
                        skinned += skin[joint as usize].transform_point3(p) * weight;
                    }
                }
                let primary = indices[usize::from(weights[1] > weights[0])];
                if matches!(primary, 5 | 11 | 15..=44) {
                    // Gloves clear the moving waist ferrule in every
                    // direction of pull, and do not cross one another.
                    assert!(skinned.y > 1.034, "glove near tape {skinned}");
                    let chest = skin[1].inverse().transform_point3(skinned);
                    let side = if matches!(primary, 5 | 15..=29) {
                        -1.
                    } else {
                        1.
                    };
                    assert!(side * chest.x > 0.005, "crossed gloves {chest}");
                }
                // The capsule is a surface of revolution, so this also
                // tests every intermediate yaw of the whole character.
                assert!(Sweep::covers(skinned, 0.01), "unprotected vertex {skinned}");
                assert!(
                    skinned.xz().length() < super::super::harness::BODY,
                    "skin exceeds the carriage guard {skinned}"
                );
            }
        }
    }
    assert!(count > 70_000);
    for point in eva_kit::harness::vertices() {
        assert!(Sweep::covers(point, 0.002), "unprotected traveller {point}");
    }
    let kit = eva_kit::pack_mesh();
    let VertexAttributeValues::Float32x3(hardware) =
        kit.attribute(Mesh::ATTRIBUTE_POSITION).unwrap()
    else {
        panic!("missing propulsion pack geometry");
    };
    assert!(hardware.len() > 1000);
    for skin in &skins {
        for &point in hardware {
            let point = skin[1].transform_point3(suit::CHEST + Vec3::from_array(point));
            assert!(
                Sweep::covers(point, 0.01),
                "unprotected pack fitting {point}"
            );
            assert!(point.xz().length() < super::super::harness::BODY);
        }
    }
}

#[test]
fn continuous_wire_sweep_catches_an_antenna_even_when_both_rays_miss() {
    use super::super::{Recovery, Reel, TETHER_ANCHOR};
    let guide = TETHER_ANCHOR;
    let pin = guide + Vec3::X * 5.;
    let before = guide + Vec3::new(10., -0.06, 0.);
    let after = guide + Vec3::new(10., 0.06, 0.);
    let blade = [pin - Vec3::Z, pin + Vec3::Z, pin + 0.005 * Vec3::Y];
    let hull = panels(&[blade]);
    assert!(hull.wire_clear(guide, before) && hull.wire_clear(guide, after));
    assert!(!hull.wire_sweep(guide, before, after, 0.));
    let parallel = panels(&[[pin.with_z(pin.z + 0.021); 3]]);
    assert!(parallel.wire_sweep(guide, before, after, 0.));
    assert!(!parallel.wire_sweep(guide, before, after, 0.006));

    let request = Request {
        active: true,
        ..Default::default()
    };
    assert!(request.ready.set(hull).is_ok());
    let offset = super::super::pack_offset(0.);
    let mut pilot = Eva {
        feet: before - offset,
        door: THRESHOLD,
        cycle: 1.,
        control: Default::default(),
        recovery: Recovery::Free,
        line: Line::new(),
        cable: Line::direct(),
        reel: Reel::at(20.),
        socket_offset: offset,
        request,
    };
    let (line, length) = pilot.line.payout(&pilot, after - offset, offset).unwrap();
    assert_eq!(line.count, 2);
    assert!((10.0..10.01).contains(&length), "{length}");
    let shell = pilot.request.hull().unwrap();
    assert!(shell.wire_clear(guide, line.last()) && shell.wire_clear(line.last(), after));
    // A direct line of sight on the far side is not a valid release.
    pilot.cable = line;
    pilot.feet = after - offset;
    let guides = |pilot: &Eva, socket| {
        let (wire, _) = pilot.line.payout(pilot, socket - offset, offset).unwrap();
        wire.count
    };
    assert_eq!(guides(&pilot, after), 2);
    // Retrace to the side where the line was laid, then shed the guide.
    assert_eq!(guides(&pilot, before), 1);
    // During automatic recovery a short-lived gap must not let the
    // wire swap sides and catch the pin again before the next turn.
    pilot.recovery = Recovery::Winding;
    pilot.line.points[2] = after - offset + Vec3::Y;
    pilot.line.count = 3;
    assert_eq!(guides(&pilot, before), 2);
    pilot.line.points[2] = before - offset + Vec3::Y;
    assert_eq!(guides(&pilot, before), 1);
}

#[test]
fn acute_channel_cannot_redirect_a_slide_through_the_previous_wall() {
    let panel = |sign: f32| {
        let span = Vec3::new(0.6, 0., sign * 0.8) * 20.;
        [Vec3::Y * 20., -span - Vec3::Y * 20., span - Vec3::Y * 20.]
    };
    let hull = panels(&[panel(1.), panel(-1.)]);
    for side in [-1., 1.] {
        let start = Vec3::Z * 3.;
        let mut v = Vec3::new(side * 0.7, 2., -4.);
        let end = start + hull.travel(start, v, &mut v);
        assert!(hull.clear(start, end));
        assert!(
            (end - Vec3::new(0., 2., 0.492 / 0.6)).length() < 1e-4,
            "{end}"
        );
        assert!(v.distance(Vec3::Y * 2.) < 1e-4, "{v}");
    }
}

#[test]
fn recessed_pressure_hull_does_not_hide_external_rail_or_reel_contacts() {
    let hull = panels(&[[Vec3::ZERO; 3]]);
    let guide = super::super::TETHER_ANCHOR;
    assert!(hull.wire_clear(guide, MOUTH));
    assert!(!hull.wire_clear(guide, guide - Vec3::X));
    assert!(!hull.wire_sweep(guide, MOUTH, guide - Vec3::X, 0.));
    for part in lock_fittings() {
        let mid = part.a.midpoint(part.b);
        let eye = mid + Vec3::X * 2.;
        let arm = hull.camera(eye, mid - eye);
        assert!(arm.length() <= 2. - 0.18 - part.radius);
        assert!(!hull.clear(eye, mid));
        assert!(!hull.wire_clear(eye, mid));
        if !part.reel {
            assert!(!hull.wire_clear(guide, mid));
        }
    }
}

#[test]
fn rounded_resting_contact_allows_sliding_but_still_finds_the_next_panel() {
    let wall = [
        Vec3::new(0., -10., -10.),
        Vec3::new(0., 10., -10.),
        Vec3::new(0., 0., 10.),
    ];
    let hull = panels(&[wall]);
    let from = Vec3::X * f32::from_bits(0.49_f32.to_bits() - 1);
    assert_eq!(
        hull.nearest(&Sweep::suit(from, from + Vec3::Y))
            .unwrap()
            .fraction,
        0.
    );
    for delta in [Vec3::Y, Vec3::Y - Vec3::X * f32::EPSILON, Vec3::X] {
        let mut velocity = delta;
        assert_eq!(hull.travel(from, delta, &mut velocity), delta);
        assert_eq!(velocity, delta);
    }
    let mut inward = Vec3::Y - Vec3::X;
    assert_eq!(hull.travel(from, inward, &mut inward), Vec3::Y);
    assert_eq!(inward, Vec3::Y);

    let ceiling = wall.map(|p| Vec3::new(p.y, 1.5, p.z));
    let hull = panels(&[wall, ceiling]);
    let mut velocity = Vec3::Y;
    let travel = hull.travel(from, velocity, &mut velocity);
    assert!((travel.y - (1.5 - 0.89875 - 0.002)).abs() < 1e-5);
    assert_eq!(velocity, Vec3::ZERO);
}

#[test]
fn service_loop_uses_only_spare_wire_and_stays_out_of_the_hull() {
    use super::super::{Recovery, Reel, TETHER_ANCHOR, pack_offset};
    let end = TETHER_ANCHOR + Vec3::X * 10.;
    let taut = TETHER_ANCHOR.distance(end);
    let offset = pack_offset(0.);
    let mut flight = Flight::default();
    let request = Request {
        active: true,
        ..Default::default()
    };
    assert!(request.ready.set(panels(&[[Vec3::ZERO; 3]])).is_ok());
    flight.boarding.eva = Some(Eva {
        feet: end - offset,
        door: THRESHOLD,
        cycle: 1.,
        control: Default::default(),
        recovery: Recovery::Free,
        line: Line::new(),
        cable: Line::direct(),
        reel: Reel::at(taut),
        socket_offset: offset,
        request,
    });
    assert!(flight.boarding.eva_service_loop::<8>().is_none());
    for slack in [0.001, 0.01, 0.24] {
        flight.boarding.eva.as_mut().unwrap().reel = Reel::at(taut + slack);
        let arc = flight.boarding.eva_service_loop::<8>().unwrap();
        let mut length = TETHER_ANCHOR.distance(arc[0]) + arc[7].distance(end);
        for leg in arc.windows(2) {
            length += leg[0].distance(leg[1]);
        }
        assert!(length > taut && length <= taut + slack);
        assert!(
            taut + slack - length < 0.0001,
            "{slack} paid, {} used",
            length - taut
        );
        assert_eq!(flight.boarding.eva_distance(), Some(taut));
    }
    // A subpixel reinforcement may not enlarge the wire into a rib.
    assert!(flight.boarding.eva_jacket_clear(TETHER_ANCHOR, end, 0.09));
    let pilot = flight.boarding.eva.as_mut().unwrap();
    pilot.request.ready = Arc::new(OnceLock::new());
    let pin = TETHER_ANCHOR + Vec3::X * 2. + Vec3::Y * 0.04;
    let shell = panels(&[[pin; 3]]);
    assert!(shell.wire_clear(TETHER_ANCHOR, end));
    assert!(pilot.request.ready.set(shell).is_ok());
    assert!(!flight.boarding.eva_jacket_clear(TETHER_ANCHOR, end, 0.09));
    assert!(flight.boarding.eva_jacket_clear(TETHER_ANCHOR, end, 0.03));
    // A rib crosses only the bowed jacket, not the taut centreline.
    let arc = flight.boarding.eva_service_loop::<8>().unwrap();
    let pilot = flight.boarding.eva.as_mut().unwrap();
    pilot.request.ready = Arc::new(OnceLock::new());
    let rib = panels(&[[arc[4]; 3]]);
    assert!(rib.wire_clear(TETHER_ANCHOR, end));
    assert!(pilot.request.ready.set(rib).is_ok());
    let reduced = flight.boarding.eva_service_loop::<8>().unwrap();
    let centre = arc[0].midpoint(end);
    assert!(
        reduced[4].distance(centre) > 0.
            && reduced[4].distance(centre) < arc[4].distance(centre) - 0.016
    );
    let shell = flight
        .boarding
        .eva
        .as_ref()
        .unwrap()
        .request
        .hull()
        .unwrap();
    let mut last = TETHER_ANCHOR;
    for p in reduced.into_iter().chain([end]) {
        assert!(shell.wire_clear(last, p));
        last = p;
    }
    // A nearby rib outside the plane of every chord must not affect
    // deployment, even if inside a bounding capsule of the whole bow.
    let pilot = flight.boarding.eva.as_mut().unwrap();
    pilot.request.ready = Arc::new(OnceLock::new());
    let rib = panels(&[[arc[4] + Vec3::Y * 0.05; 3]]);
    assert!(pilot.request.ready.set(rib).is_ok());
    assert_eq!(flight.boarding.eva_service_loop::<8>().unwrap(), arc);
}

#[test]
fn millimetre_slack_at_full_reach_is_preserved_through_a_roll() {
    use super::super::{Recovery, Reel, TETHER_ANCHOR, pack_offset};
    let mut f = Flight::default();
    let request = Request {
        active: true,
        ..Default::default()
    };
    assert!(request.ready.set(panels(&[[Vec3::ZERO; 3]])).is_ok());
    f.boarding.eva = Some(Eva {
        feet: EXIT,
        door: THRESHOLD,
        cycle: 1.,
        control: Default::default(),
        recovery: Recovery::Free,
        line: Line::new(),
        cable: Line::direct(),
        reel: Reel::at(120.),
        socket_offset: pack_offset(0.),
        request,
    });
    for i in 0..720 {
        let t = i as f32 * std::f32::consts::TAU / 720.;
        let ray = Vec3::new(1.05 + t.cos(), (t * 3.).sin(), t.sin()).normalize();
        let pilot = f.boarding.eva.as_mut().unwrap();
        let pack = super::super::harness::eye(ray, Vec3::ZERO);
        pilot.socket_offset = pack;
        pilot.feet = TETHER_ANCHOR + ray * 119.999 - pack;
        let end = pilot.feet + pack;
        pilot
            .control
            .swing_loop(end - TETHER_ANCHOR, pack, Vec3::ZERO, 1. / 120.);
        let arc = f.boarding.eva_service_loop::<16>().unwrap();
        let mut point = TETHER_ANCHOR.as_dvec3();
        let mut length = 0.;
        for p in arc.into_iter().chain([end]) {
            length += point.distance(p.as_dvec3());
            point = p.as_dvec3();
        }
        assert!((119.9999..=120.).contains(&length), "{i} length {length}");
    }
}

// Reuse the loaded shell. Coarse 40 cm chords deliberately stress the
// continuous sweeps more than a 120 Hz flight substep (at most 10 cm).
fn tour_and_retrieve(ready: &Arc<OnceLock<Hull>>) {
    use super::super::{Recovery, Reel, ReelStep, pack_offset};
    let shell = ready.get().unwrap();
    for route in [
        [[18., -2., -46.], [-25., -2., -46.], [-25., -2., -14.]],
        [[30., -2., -12.], [30., -2., 44.], [-8., -2., 44.]],
        // The upper nacelle can catch the line on the way back even
        // though the suit itself has a direct route to the lock.
        [[31., -1., 26.], [31., 17., 26.], [-7., 17., 26.]],
    ] {
        let mut pilot = Eva {
            feet: EXIT,
            door: THRESHOLD,
            cycle: 1.,
            control: Default::default(),
            recovery: Recovery::Free,
            line: Line::new(),
            cable: Line::direct(),
            reel: Reel::at(7.),
            socket_offset: pack_offset(0.),
            request: Request {
                ready: ready.clone(),
                active: true,
                ..Default::default()
            },
        };
        let check = |pilot: &Eva, before: Vec3, (old, offset): (Line, Vec3)| {
            let socket = pilot.feet + pilot.socket_offset;
            let wire = &pilot.cable;
            assert!(wire.clears_suit(pilot.feet, pilot.socket_offset));
            assert!(wire.length(socket) <= pilot.reel.reach());
            assert!(shell.clear(before + Vec3::Y, pilot.feet + Vec3::Y));
            assert!(shell.wire_clear(wire.last(), socket));
            // A new guide splits the old span before the eye moves.
            // On release the old guide stays until the end of motion.
            // Check the intermediate surface, not only both endpoints.
            let pivot = if wire.count > old.count {
                wire.last()
            } else {
                old.last()
            };
            assert!(shell.wire_sweep(pivot, before + offset, socket, 0.));
            if offset != pilot.socket_offset {
                let mid = offset.midpoint(pilot.socket_offset);
                let arc =
                    mid.with_y(0.).normalize() * super::super::harness::RADIUS + Vec3::Y * mid.y;
                assert!(shell.wire_clear(pivot, before.midpoint(pilot.feet) + arc));
            }
            for i in wire.count..old.count {
                assert!(shell.wire_sweep(old.points[i - 1], old.points[i], socket, 0.));
            }
            assert!(
                wire.points[..wire.count]
                    .windows(2)
                    .all(|seg| shell.wire_clear(seg[0], seg[1]))
            );
        };
        let mut contacts = 1;
        for goal in route.map(Vec3::from_array) {
            for _ in 0..240 {
                let before = pilot.feet;
                let previous = (pilot.cable, pilot.socket_offset);
                let travel = (goal - before).clamp_length_max(0.4);
                let mut velocity = travel / 0.05;
                let offset = pilot.carriage(0.05);
                assert!(
                    pilot.fly(&mut velocity, travel, offset, 0.05),
                    "out {:?} goal {goal:?} guide {:?} offset {offset:?}",
                    pilot.feet,
                    pilot.cable.last()
                );
                contacts = contacts.max(pilot.cable.count);
                check(&pilot, before, previous);
                if pilot.feet.distance(goal) < 0.0001 {
                    break;
                }
            }
            assert!(pilot.feet.distance(goal) < 0.0001);
        }
        assert!(contacts > 1);
        pilot.recovery = Recovery::Winding;
        for _ in 0..600 {
            let before = pilot.feet;
            let previous = (pilot.cable, pilot.socket_offset);
            assert_ne!(
                pilot.try_reel(pilot.carriage(0.05), 0.4, 0., 0.05),
                ReelStep::TooLong
            );
            check(&pilot, before, previous);
            if pilot.feet == EXIT && pilot.line.count == 2 {
                break;
            }
        }
        assert_eq!(pilot.feet, EXIT);
        assert_eq!(pilot.cable.count, 1);
    }
}

#[test]
fn a_broad_unwrap_fan_rejects_an_interior_pin_but_culls_distant_panels() {
    let guide = Vec3::new(40., 10., 40.);
    let before = guide + 40. * Vec3::X;
    let after = guide + 40. * Vec3::Z;
    let pin = guide + Vec3::new(12., 0., 12.);
    let shell = panels(&[[pin - Vec3::Y, pin + Vec3::Y, pin + Vec3::X]]);
    for (a, b) in [(guide, before), (guide, after), (before, after)] {
        assert!(shell.wire_clear(a, b));
    }
    assert!(!shell.wire_sweep(guide, before, after, 0.));
    assert!(!shell.wire_sweep(guide, after, before, 0.));
    let fan = fan::Fan::new([guide, before, after], 0.);
    assert!(fan.overlaps(pin, pin));
    let off = pin + 0.017 * Vec3::Y;
    assert!(!fan.overlaps(off, off));
    let outside = guide + Vec3::new(30., 0., 30.);
    assert!(!fan.overlaps(outside, outside));
    assert!(fan::Fan::new([guide, before, after], 0.002).overlaps(off, off));
}

#[test]
fn close_work_stops_short_of_a_panel_and_keeps_the_tangent() {
    use super::super::{Recovery, Reel, pack_offset};
    let wall = Vec3::new(20., 0., EXIT.z);
    let shell = panels(&[[
        wall + 20. * Vec3::Y,
        wall - 20. * (Vec3::Y + Vec3::Z),
        wall + 20. * (Vec3::Z - Vec3::Y),
    ]]);
    let ready = Arc::new(OnceLock::new());
    assert!(ready.set(shell).is_ok());
    for hz in [15, 60, 144] {
        let dt = 1. / hz as f32;
        let mut f = Flight::default();
        let mut log = Journal::new(2);
        // The ship starts pitched toward the planet. Level the suit
        // as at EVA entry so W commands the panel's -Z tangent.
        let mut walker = log.ship;
        walker.pitch = 0.;
        log.walker = Some(walker);
        f.boarding.eva = Some(Eva {
            feet: EXIT.with_x(18.),
            door: THRESHOLD,
            cycle: 1.,
            control: Default::default(),
            recovery: Recovery::Free,
            line: Line::new(),
            cable: Line::direct(),
            reel: Reel::at(12.),
            socket_offset: pack_offset(0.),
            request: Request {
                ready: ready.clone(),
                active: true,
                ..Default::default()
            },
        });
        let mut keys = ButtonInput::default();
        keys.press(KeyCode::KeyQ);
        keys.press(KeyCode::KeyD);
        for _ in 0..4 * hz {
            update(&mut log, &mut f, &keys, Vec2::ZERO, dt);
        }
        let gap = f.boarding.eva_drift(Vec3::X).unwrap().distance.unwrap();
        assert!((gap - 0.06).abs() < 0.006, "{hz} Hz gap {gap}");
        keys.press(KeyCode::KeyW);
        for _ in 0..hz {
            update(&mut log, &mut f, &keys, Vec2::ZERO, dt);
        }
        assert!(f.boarding.velocity.z < -0.3);
        assert!(f.boarding.velocity.x.abs() < 0.002);
        assert_eq!(f.boarding.eva_drift(Vec3::X).unwrap().impact, 0.);
        // An intentional fast approach warns before contact, then
        // projects out only the closing speed, preserving the slide.
        let free = ButtonInput::default();
        update(&mut log, &mut f, &free, Vec2::ZERO, 0.5);
        assert_eq!(f.boarding.velocity, Vec3::ZERO);
        f.boarding.velocity = Vec3::new(7., 0., -2.);
        assert!(f.boarding.eva_drift(Vec3::X).unwrap().collision);
        update(&mut log, &mut f, &free, Vec2::ZERO, 0.1);
        let impact = f.boarding.eva_drift(Vec3::X).unwrap().impact;
        assert!((impact - 7.).abs() < 0.001);
        assert!((f.boarding.velocity.z + 2.).abs() < 0.001);
        update(&mut log, &mut f, &free, Vec2::ZERO, 0.8);
        assert_eq!(f.boarding.eva_drift(Vec3::X).unwrap().impact, 0.);
    }
}

#[test]
fn changing_trim_direction_preserves_the_normal_braking_distance() {
    use super::super::{Recovery, Reel, pack_offset};
    let wall = Vec3::new(20., 0., EXIT.z);
    let ready = Arc::new(OnceLock::new());
    assert!(
        ready
            .set(panels(&[[
                wall + 20. * Vec3::Y,
                wall - 20. * (Vec3::Y + Vec3::Z),
                wall + 20. * (Vec3::Z - Vec3::Y),
            ]]))
            .is_ok()
    );
    for hz in [15, 60, 120, 144, 240] {
        let dt = 1. / hz as f32;
        let mut f = Flight::default();
        let mut log = Journal::new(2);
        // The ship starts pitched toward the planet. Level the suit
        // as at EVA entry so W commands the panel's -Z tangent.
        let mut walker = log.ship;
        walker.pitch = 0.;
        log.walker = Some(walker);
        let start = wall.x - 0.49 - 0.12;
        f.boarding.eva = Some(Eva {
            feet: EXIT.with_x(start - 0.45 * dt),
            door: THRESHOLD,
            cycle: 1.,
            control: Default::default(),
            recovery: Recovery::Free,
            line: Line::new(),
            cable: Line::direct(),
            reel: Reel::at(12.),
            socket_offset: pack_offset(0.),
            request: Request {
                ready: ready.clone(),
                active: true,
                ..Default::default()
            },
        });
        let mut drive = ButtonInput::default();
        drive.press(KeyCode::KeyQ);
        drive.press(KeyCode::KeyD);
        f.boarding.velocity = Vec3::X * 0.45;
        update(&mut log, &mut f, &drive, Vec2::ZERO, dt);
        assert!((f.boarding.eva_position().unwrap().x - start).abs() < 0.0001);
        let mut slide = ButtonInput::default();
        slide.press(KeyCode::KeyQ);
        slide.press(KeyCode::KeyW);
        for _ in 0..hz {
            let before = f.boarding.velocity;
            update(&mut log, &mut f, &slide, Vec2::ZERO, dt);
            assert!(before.distance(f.boarding.velocity) <= 1.8 * dt + 1e-5);
            let gap = wall.x - f.boarding.eva_position().unwrap().x - 0.49;
            assert!(gap >= 0.06, "{hz} Hz gap {gap}");
        }
        let gap = wall.x - f.boarding.eva_position().unwrap().x - 0.49;
        // 0.12 - 0.45² / (2 × 1.8) = 0.06375 m.
        assert!((gap - 0.06375).abs() < 0.0001, "{hz} Hz gap {gap}");
        assert!(f.boarding.velocity.distance(-Vec3::Z * 0.45) < 0.0001);
    }
}

// A flat panel cannot reproduce the alternating contact normals at the
// pressure-door seam. Holding a straight approach must not walk the suit
// sideways down one bevel and onto the other one.
fn trim_at_airlock(ready: &Arc<OnceLock<Hull>>) {
    use super::super::{Recovery, Reel, pack_offset};
    let mut log = Journal::new(2);
    log.walker = Some(log.ship);
    let mut f = Flight::default();
    let from = EXIT.with_x(11.);
    f.boarding.eva = Some(Eva {
        feet: from,
        door: THRESHOLD,
        cycle: 1.,
        control: Default::default(),
        recovery: Recovery::Free,
        line: Line::new(),
        cable: Line::direct(),
        reel: Reel::at(4.),
        socket_offset: pack_offset(0.),
        request: Request {
            ready: ready.clone(),
            active: true,
            ..Default::default()
        },
    });
    let mut keys = ButtonInput::default();
    keys.press(KeyCode::KeyQ);
    keys.press(KeyCode::KeyA);
    let mut loops = 0;
    for _ in 0..36 {
        update(&mut log, &mut f, &keys, Vec2::ZERO, 0.1);
        if let Some(arc) = f.boarding.eva_service_loop::<16>() {
            loops += 1;
            let s = f.boarding.eva.as_ref().unwrap();
            let end = s.feet + s.socket_offset;
            let mut prior = s.cable.last();
            let mut length = 0.;
            for point in arc.into_iter().chain([end]) {
                assert!(ready.get().unwrap().wire_clear(prior, point));
                length += prior.as_dvec3().distance(point.as_dvec3());
                prior = point;
            }
            let extra = length - s.cable.last().as_dvec3().distance(end.as_dvec3());
            let status = f.boarding.eva_reel().unwrap();
            assert!(extra <= f64::from(status.slack));
            assert_eq!(status.tension, 0.);
        }
    }
    assert!(loops > 0);
    let end = f.boarding.eva_position().unwrap();
    let reading = f.boarding.eva_drift(Vec3::NEG_X).unwrap();
    assert!((reading.distance.unwrap() - 0.06).abs() < 0.006, "{end}");
    assert!(end.yz().distance(from.yz()) < 0.002, "{end}");
    assert_eq!(reading.impact, 0.);
    assert!(f.boarding.velocity.length() < 0.002);
}

#[test]
fn blocked_backpack_turn_does_not_cancel_a_safe_coast() {
    use super::super::{CABLE_SEGMENTS, Recovery, Reel, TETHER_ANCHOR, pack_offset};
    // The swivel sweeps across a pin while all guide slots are occupied.
    // Keeping the original heading leaves a free path parallel to it.
    let pin = TETHER_ANCHOR + 6. * Vec3::X;
    let request = Request {
        active: true,
        ..Default::default()
    };
    assert!(
        request
            .ready
            .set(panels(&[[
                pin - Vec3::Y,
                pin + Vec3::Y,
                pin + 0.01 * Vec3::X
            ]]))
            .is_ok()
    );
    let mut cable = Line::direct();
    cable.count = CABLE_SEGMENTS;
    for (i, p) in cable.points.iter_mut().enumerate() {
        *p = TETHER_ANCHOR + Vec3::X * (0.1 * i as f32);
    }
    let offset = pack_offset(0.45);
    let feet = TETHER_ANCHOR + Vec3::X * 10. - offset.with_z(0.);
    let mut pilot = Eva {
        feet,
        door: THRESHOLD,
        cycle: 1.,
        control: Default::default(),
        recovery: Recovery::Free,
        line: Line::new(),
        cable,
        reel: Reel::at(12.),
        socket_offset: offset,
        request,
    };
    let mut v = 2. * Vec3::Y;
    let dt = 1. / 120.;
    let travel = v * dt;
    let yaw = pack_offset(-0.45);
    assert!(!pilot.maneuver(&mut v, travel, yaw, dt));
    assert_eq!(pilot.socket_offset, offset);
    assert_eq!(v, 2. * Vec3::Y);
    assert!(pilot.feet.distance(feet + travel) < 1e-5);
    assert!((12. - pilot.reel.deployed()) <= super::super::ReelStatus::MAX_TAKE_UP * dt + 1e-5);
}

#[test]
fn turning_socket_cannot_release_its_own_contact_along_the_shorter_chord() {
    use super::super::{Recovery, Reel, TETHER_ANCHOR, pack_offset};
    // Both endpoint rays lie in the same plane. Half way through the
    // rotation the 16 mm cable jacket grazes a pin 18 mm off that plane.
    let anchor = TETHER_ANCHOR;
    let pin = anchor + 5. * Vec3::X + 0.018 * Vec3::Z;
    let hull = panels(&[[pin; 3]]);
    let quarter = std::f32::consts::FRAC_PI_2;
    let before = pack_offset(quarter - 0.2);
    let after = pack_offset(quarter + 0.2);
    let feet = anchor + 10. * Vec3::X - before.with_x(0.);
    assert!(hull.wire_sweep(anchor, feet + before, feet + after, 0.));
    assert!(!hull.wire_clear(anchor, feet + pack_offset(quarter)));
    let request = Request {
        active: true,
        ..Default::default()
    };
    assert!(request.ready.set(hull).is_ok());
    let pilot = Eva {
        feet,
        door: THRESHOLD,
        cycle: 1.,
        control: Default::default(),
        recovery: Recovery::Free,
        line: Line::new(),
        cable: Line::direct(),
        reel: Reel::at(12.),
        socket_offset: before,
        request,
    };
    let (wire, _) = pilot.line.payout(&pilot, feet, after).unwrap();
    assert_eq!(wire.count, 2);
    let hull = pilot.request.hull().unwrap();
    assert!(hull.wire_clear(anchor, wire.last()));
    for index in 0..=20 {
        let turn = quarter - 0.2 + index as f32 * 0.02;
        assert!(hull.wire_clear(wire.last(), feet + pack_offset(turn)));
    }
}

#[test]
fn spinning_drift_and_winch_return_share_the_same_narrow_slot() {
    use super::super::{Recovery, Reel, pack_offset};
    // A 1.02 m inspection passage, leaving 20 mm on each side. Both
    // diagonals and the lower lip are real finite triangle edges.
    let passage = |half_width: f32| {
        let mut faces = Vec::new();
        let mut panel = |a, b, c, d| {
            faces.push([a, b, c]);
            faces.push([c, b, d]);
        };
        let near = MOUTH.with_x(18.);
        let far = MOUTH.with_x(24.);
        let left = Vec3::Z * half_width;
        let up = Vec3::Y * 0.94;
        let down = -Vec3::Y * 1.12;
        for side in [left, -left] {
            panel(
                near + side + up,
                far + side + up,
                near + side + down,
                far + side + down,
            );
        }
        for height in [up, down] {
            panel(
                near + height + left,
                far + height + left,
                near + height - left,
                far + height - left,
            );
        }
        panels(&faces)
    };
    let end = MOUTH.with_x(26.);
    assert!(!passage(0.489).clear(MOUTH, end));
    let shell = passage(0.51);
    assert!(shell.clear(MOUTH, end));
    assert!(!shell.clear(MOUTH, end + 0.04 * Vec3::Z));
    let ready = Arc::new(OnceLock::new());
    assert!(ready.set(shell).is_ok());
    let shell = ready.get().unwrap();
    for hz in [15, 120] {
        let mut log = Journal::new(2);
        log.walker = Some(log.ship);
        let mut f = Flight::default();
        let offset = pack_offset(0.);
        let cable = Line::direct();
        f.boarding.eva = Some(Eva {
            feet: EXIT,
            door: THRESHOLD,
            cycle: 1.,
            control: Default::default(),
            recovery: Recovery::Free,
            line: Line::new(),
            cable,
            reel: Reel::at(cable.length(EXIT + offset)),
            socket_offset: offset,
            request: Request {
                ready: ready.clone(),
                active: true,
                ..Default::default()
            },
        });
        f.boarding.velocity = Vec3::X * 3.;
        let dt = 1. / hz as f32;
        let mut keys = ButtonInput::default();
        let mut entered = false;
        for frame in 0..15 * hz {
            if frame == 4 * hz {
                assert!(f.boarding.eva_position().unwrap().x > 26.);
                keys.press(KeyCode::KeyE);
            }
            let old = f.boarding.eva_position().unwrap();
            update(&mut log, &mut f, &keys, Vec2::X * (1200. * dt), dt);
            let Some(s) = f.boarding.eva.as_ref() else {
                entered = true;
                break;
            };
            if s.cycle == 1. {
                assert!(shell.clear(old + Vec3::Y, s.feet + Vec3::Y));
                assert!(s.feet.yz().distance(EXIT.yz()) < 0.0001);
                let socket = s.feet + s.socket_offset;
                for i in 0..s.cable.count {
                    let (from, to) = f.boarding.eva_segment(i, socket).unwrap();
                    assert!(shell.wire_clear(from, to));
                }
            }
        }
        assert!(entered, "{hz} Hz: {:?}", f.boarding.eva_position());
    }
}

#[test]
fn flattened_caps_preserve_world_normals_and_working_clearance() {
    // Compare with the analytic support of each spheroid along a plane
    // normal, independent of the solver's stretched coordinate frame.
    for step in -45..=45 {
        let (y, x) = (step as f32 * std::f32::consts::PI / 90.).sin_cos();
        let n = Vec3::new(x, y, 0.);
        let across = Vec3::new(-y, x, 0.) * 10.;
        let z = Vec3::Z * 10.;
        let panel = [across - z, -across - z, z];
        let support = [
            (-0.78_f32, 0.4),
            (-0.08, 0.49),
            (0.40, 0.415),
            (0.715, 0.245),
        ]
        .into_iter()
        .map(|(h, r)| r * x.hypot(0.75 * y) - h * y)
        .fold(0_f32, f32::max);
        let cast = Sweep::suit(n * 2., Vec3::ZERO);
        let hit = cast.hit(panel).unwrap();
        assert!((2. * (1. - hit.fraction) - support).abs() < 1e-5);
        assert!(hit.normal.distance(n) < 1e-5);
        let padded = cast.expanded(0.06).hit(panel).unwrap();
        let gap = 2. * (hit.fraction - padded.fraction);
        assert!((0.05999..0.077).contains(&gap), "step {step}: {gap}");
    }
}

#[test]
fn shoulder_camera_cannot_skip_a_mast_between_clear_frames() {
    use super::super::boom::Boom;
    // Both radial casts miss this mast by at least 20 cm. A 100 ms
    // frame at the maximum yaw rate sweeps the lens straight through it.
    let eye = Vec3::new(24., 0., -20.);
    let arm = Vec3::Z * 4.;
    let pin = eye + arm * 0.98;
    let hull = panels(&[[pin - Vec3::Y, pin + Vec3::Y, pin + Vec3::X * 0.001]]);
    for hz in [10, 15, 20, 30, 60, 120, 144, 240, 500] {
        let dt = 1. / hz as f32;
        let mut previous = None;
        let mut minimum = 4f32;
        for i in -hz..=hz {
            let yaw = (i as f32 - 0.5) * dt * 4.;
            let request = Quat::from_rotation_y(yaw) * arm;
            let next = Boom::follow(previous, eye, request, Some(&hull), dt);
            assert!(hull.nearest(&Sweep::camera(eye, next.tip)).is_none());
            if let Some(prior) = previous {
                assert!(
                    hull.nearest(&Sweep::camera(prior.tip, next.tip)).is_none(),
                    "{hz} Hz {i}: {:?} -> {:?}",
                    prior.tip,
                    next.tip
                );
                assert!(next.tip.distance(eye) - prior.tip.distance(eye) <= 5.5 * dt + 0.00001);
            }
            minimum = minimum.min(next.tip.distance(eye));
            previous = Some(next);
        }
        assert!(minimum < 3.9 && minimum > 1.25, "{hz} Hz: {minimum}");
        assert!((previous.unwrap().tip.distance(eye) - 4.).abs() < 1e-5);
    }
}

#[test]
fn camera_hysteresis_clears_a_bevel_without_flickering() {
    use super::super::boom::Boom;
    let eye = Vec3::new(22., 1., -15.);
    let mut prior = None;
    for frame in 0..90 {
        let range = if frame < 32 {
            1.25 + 0.01 * if frame % 2 == 0 { -1. } else { 1. }
        } else {
            4.
        };
        let obstacle = eye + Vec3::Z * (range + 0.184);
        let hull = panels(&[[obstacle; 3]]);
        let next = Boom::follow(prior, eye, Vec3::Z * 4., Some(&hull), 1. / 60.);
        if frame < 32 {
            assert_eq!(next.tip, eye);
        }
        if frame >= 36 {
            assert_ne!(next.tip, eye);
        }
        prior = Some(next);
    }
    assert!((prior.unwrap().tip.distance(eye) - 4.).abs() < 1e-5);
}

#[test]
fn taut_winch_can_recentre_before_crossing_an_outward_dogleg() {
    use super::super::{Recovery, Reel, ReelStep, TETHER_ANCHOR, TETHER_LENGTH, pack_offset};
    let ready = Arc::new(OnceLock::new());
    assert!(ready.set(panels(&[[Vec3::ZERO; 3]])).is_ok());
    for hz in [120, 144, 240, 500] {
        let dt = 1. / hz as f32;
        let offset = pack_offset(0.25);
        let feet = TETHER_ANCHOR + Vec3::X * TETHER_LENGTH - offset;
        let mut route = Line::new();
        route.points[2] = feet + Vec3::Y + Vec3::X * 0.009;
        route.count = 3;
        let mut s = Eva {
            feet,
            door: THRESHOLD,
            cycle: 1.,
            control: Default::default(),
            recovery: Recovery::Winding,
            line: route,
            cable: Line::direct(),
            reel: Reel::at(TETHER_LENGTH),
            socket_offset: offset,
            request: Request {
                active: true,
                ready: ready.clone(),
                ..Default::default()
            },
        };
        assert_eq!(s.carriage(dt), offset);
        assert_eq!(s.try_reel(offset, 0.01, 0., dt), ReelStep::TooLong);
        assert_eq!(s.retrieve(offset, 0.01, 0., dt), ReelStep::Centering);
        assert_eq!(s.feet, feet);
        assert_eq!(s.line.count, 3);
        for _ in 0..10 {
            let socket = s.feet + s.socket_offset;
            let old = s.cable.length(socket);
            let result = s.retrieve(s.carriage(dt), 0.01, 0., dt);
            let length = s.cable.length(s.feet + s.socket_offset);
            assert!(length <= TETHER_LENGTH);
            assert!(s.cable.clears_suit(s.feet, s.socket_offset));
            if result == ReelStep::Advanced {
                break;
            }
            assert!(result == ReelStep::Feeding || (result == ReelStep::Centering && length < old));
        }
        assert_eq!(s.line.count, 2, "{hz} Hz");
        assert!(s.feet.distance(route.target()) < 1e-5);
    }
}

#[test]
fn do_not_release_the_last_guide_through_the_astronaut() {
    use super::super::{Recovery, Reel, TETHER_ANCHOR, pack_offset};
    let mut cable = Line::direct();
    cable.points[1] = TETHER_ANCHOR + Vec3::new(8., 0., 3.);
    cable.count = 2;
    let feet = TETHER_ANCHOR + Vec3::new(5., -0.92, 0.);
    let offset = pack_offset(std::f32::consts::PI);
    let request = Request {
        active: true,
        ..Default::default()
    };
    assert!(request.ready.set(panels(&[[Vec3::ZERO; 3]])).is_ok());
    let mut pilot = Eva {
        feet,
        door: THRESHOLD,
        cycle: 1.,
        control: Default::default(),
        recovery: Recovery::Winding,
        line: Line::new(),
        cable,
        reel: Reel::at(14.),
        socket_offset: offset,
        request,
    };
    assert!(pilot.cable.clears_suit(feet, offset));
    assert!(!Line::direct().clears_suit(feet, offset));
    assert!(
        pilot
            .request
            .hull()
            .unwrap()
            .wire_clear(TETHER_ANCHOR, feet + offset)
    );
    assert_eq!(
        pilot.retrieve(offset, 0.04, 0., 0.01),
        super::super::ReelStep::Advanced
    );
    assert_eq!(pilot.cable.count, 2);
    assert!(pilot.cable.clears_suit(pilot.feet, pilot.socket_offset));
}

#[test]
fn blocked_helmet_cut_retracts_along_the_old_arm_first() {
    use super::super::boom::Boom;
    let origin = Vec3::new(22., 1., -18.);
    let eye = origin + Vec3::X;
    let arm = Vec3::Z * 4.;
    let mast = eye.midpoint(origin + arm);
    let panel = eye + Vec3::Z;
    let shell = panels(&[[mast; 3], [panel; 3]]);
    let old = Boom::follow(None, origin, arm, Some(&shell), 0.1);
    assert_eq!(old.tip, origin + arm);
    assert!(!shell.camera_path(old.tip, eye));
    let retreat = Boom::follow(Some(old), eye, arm, Some(&shell), 0.1);
    assert_ne!(retreat.tip, eye);
    assert!(shell.camera_path(old.tip, retreat.tip));
    assert!(shell.camera_path(eye, retreat.tip));
    let helmet = Boom::follow(Some(retreat), eye, arm, Some(&shell), 0.1);
    assert_eq!(helmet.tip, eye);
}

#[test]
fn short_arm_can_retreat_below_the_third_person_cutoff() {
    use super::super::boom::Boom;
    let origin = Vec3::new(22., 1., -18.);
    let eye = origin + Vec3::X * 0.1;
    let arm = Vec3::Z * 1.26;
    let mast = origin + Vec3::new(0.19, 0., 0.2);
    let shell = panels(&[[mast; 3]]);
    let old = Boom::follow(None, origin, arm, Some(&shell), 0.01);
    assert_eq!(old.tip, origin + arm);
    assert!(!shell.camera_path(old.tip, eye));
    let retreat = Boom::follow(Some(old), eye, arm, Some(&shell), 0.01);
    assert_ne!(retreat.tip, eye);
    assert!(retreat.tip.distance(eye) < 1.25);
    assert!(shell.camera_path(old.tip, retreat.tip));
    assert!(shell.camera_path(eye, retreat.tip));
    assert_eq!(
        Boom::follow(Some(retreat), eye, arm, Some(&shell), 0.01).tip,
        eye
    );
}

#[test]
fn a_new_guide_cannot_slide_a_clear_wire_through_the_rail() {
    use super::super::harness::{self, HEIGHT, RADIUS};
    let feet = Vec3::new(24., 0., -18.);
    let socket = feet + Vec3::new(RADIUS, HEIGHT, 0.);
    let start = feet + Vec3::new(-0.5, HEIGHT, 15.);
    let prior = feet + Vec3::new(-0.5, HEIGHT, -15.);
    let shell = panels(&[[Vec3::ZERO; 3]]);
    assert!(shell.wire_sweep(socket, start, prior, 0.025));
    assert!(!harness::release(socket, start, prior, feet));
    let mut wire = Line::new();
    wire.points[0] = prior;
    wire.points[1] = start;
    wire.slide(&shell, socket, feet);
    assert!(wire.last().z < start.z && wire.last().z > feet.z);
    assert!(harness::release(socket, start, wire.last(), feet));
}

#[test]
fn missing_shell_is_retried_only_for_the_live_sortie() {
    let mut world = World::new();
    let request = Request::default();
    let ticket = PendingShell {
        slot: Arc::downgrade(&request.ready),
        variant: 3,
    };
    ticket.try_start(&mut world);
    let ticket = world.remove_resource::<PendingShell>().unwrap();
    assert_eq!(ticket.variant, 3);
    assert!(ticket.slot.ptr_eq(&Arc::downgrade(&request.ready)));
    drop(request);
    ticket.try_start(&mut world);
    assert!(!world.contains_resource::<PendingShell>());
}

fn late_pilot(ready: &Arc<OnceLock<Hull>>, feet: Vec3) -> (Journal, Flight) {
    use super::super::{Recovery, Reel, TETHER_ANCHOR, harness};
    let mut log = Journal::new(2);
    log.walker = Some(log.ship);
    let mut f = Flight::default();
    let offset = harness::eye(feet, TETHER_ANCHOR);
    f.boarding.eva = Some(Eva {
        feet,
        door: THRESHOLD,
        cycle: 1.,
        control: Default::default(),
        recovery: Recovery::Free,
        line: Line::new(),
        cable: Line::direct(),
        reel: Reel::at(TETHER_ANCHOR.distance(feet + offset)),
        socket_offset: offset,
        request: Request {
            ready: ready.clone(),
            active: false,
            ..Default::default()
        },
    });
    (log, f)
}

fn checked_wire(pilot: &Eva) {
    let hull = pilot.request.hull().unwrap();
    let socket = pilot.feet + pilot.socket_offset;
    assert!(pilot.cable.clears_suit(pilot.feet, pilot.socket_offset));
    assert!(pilot.cable.length(socket) <= pilot.reel.reach());
    assert!(
        pilot.cable.points[..pilot.cable.count]
            .windows(2)
            .all(|p| hull.wire_clear(p[0], p[1]))
    );
    assert!(hull.wire_clear(pilot.cable.last(), socket));
}

#[test]
fn a_late_fin_uses_real_motor_time_without_stopping_the_pilot() {
    use super::super::{ReelStatus, TETHER_ANCHOR, pack_offset};
    let origin = TETHER_ANCHOR;
    let fin = origin + Vec3::X * 3.6;
    let shell = panels(&[[
        fin + Vec3::new(0., -2., -0.3),
        fin + Vec3::new(0., 2., -0.3),
        fin + Vec3::Z * 0.68,
    ]]);
    let feet = origin + Vec3::X * 10. - pack_offset(0.);
    assert!(shell.clear(MOUTH, feet + Vec3::Y));
    assert!(!shell.wire_clear(origin, feet + pack_offset(0.)));
    assert!(shell.wire_clear(origin, MOUTH));
    let ready = Arc::new(OnceLock::new());
    assert!(ready.set(shell).is_ok());
    for hz in [10, 60, 120, 144, 500] {
        let (mut log, mut f) = late_pilot(&ready, feet);
        f.boarding.velocity = Vec3::X * 0.25;
        let dt = 1. / hz as f32;
        let keys = ButtonInput::default();
        let mut first = None;
        let mut deployed = 10.;
        for i in 1..=hz {
            update(&mut log, &mut f, &keys, Vec2::ZERO, dt);
            let pilot = f.boarding.eva.as_ref().unwrap();
            let next = pilot.reel.deployed();
            assert!(next - deployed <= ReelStatus::MAX_FEED * dt + 0.00001);
            deployed = next;
            assert!(f.boarding.velocity.distance(Vec3::X * 0.25) < 1e-5);
            assert_eq!(f.boarding.eva_reel().unwrap().impulse, 0.);
            if pilot.request.active {
                checked_wire(pilot);
                assert_eq!(pilot.cable.count, 2);
                first.get_or_insert(i);
            } else {
                assert!(first.is_none());
            }
        }
        assert!(
            first.is_some_and(|i| i as f32 * dt <= 0.2),
            "{hz} Hz {first:?}"
        );
        if hz >= 120 {
            assert!(first.unwrap() > 1);
        }
        let final_x = f.boarding.eva_position().unwrap().x;
        assert!((final_x - feet.x - 0.25).abs() < 0.001);
    }
}

fn late_recovery(ready: &Arc<OnceLock<Hull>>) {
    use super::super::{Recovery, TETHER_ANCHOR};
    let shell = ready.get().unwrap();
    // Along the prow and immediately above the lock. In the second
    // pose the unadjusted return checkpoint would pierce the suit.
    for z in [-20., -12.] {
        let feet = Vec3::new(15.05, 8., z);
        let (mut log, mut f) = late_pilot(ready, feet);
        let pilot = f.boarding.eva.as_mut().unwrap();
        assert!(shell.clear(MOUTH, feet + Vec3::Y));
        assert!(!shell.wire_clear(TETHER_ANCHOR, feet + pilot.socket_offset));
        pilot.recovery = Recovery::Winding;
        let mut published = false;
        for _ in 0..80 {
            update(&mut log, &mut f, &ButtonInput::default(), Vec2::ZERO, 0.1);
            let Some(pilot) = f.boarding.eva.as_ref() else {
                break;
            };
            assert!(pilot.returning(), "{:?} {:?}", pilot.feet, f.notice);
            if pilot.request.hull().is_some() && pilot.cycle == 1. {
                checked_wire(pilot);
                if !published {
                    assert!(pilot.feet.distance(EXIT) > 3.);
                }
                published = true;
            }
        }
        assert!(
            published && f.boarding.eva.is_none(),
            "{:?} {:?}",
            f.boarding.eva_position(),
            f.notice
        );
    }
}

#[test]
fn the_lens_remembers_its_previous_side_of_a_late_mast() {
    use super::super::boom::Boom;
    let eye = Vec3::new(24., 0., -20.);
    let left = Vec3::new(-0.5, 0., 4.);
    let right = Vec3::new(0.5, 0., 4.);
    let pin = eye + left.midpoint(right);
    let hull = panels(&[[pin; 3]]);
    let before = Boom::follow(None, eye, left, None, 0.1);
    assert!(!hull.camera_path(before.tip, eye + right));
    let after = Boom::follow(Some(before), eye, right, Some(&hull), 0.1);
    assert!(hull.camera_path(before.tip, after.tip));
    assert!(hull.camera_path(eye, after.tip));
    assert!(after.tip.distance(eye) < 4.);
}

#[test]
fn a_full_drum_never_adopts_an_overlength_path() {
    use super::super::{TETHER_ANCHOR, TETHER_LENGTH, pack_offset};
    let anchor = TETHER_ANCHOR;
    let pin = anchor + Vec3::X * 3.;
    let ready = Arc::new(OnceLock::new());
    assert!(ready.set(panels(&[[pin; 3]])).is_ok());
    let feet = anchor + Vec3::X * TETHER_LENGTH - pack_offset(0.);
    let (mut log, mut f) = late_pilot(&ready, feet);
    let keys = ButtonInput::default();
    update(&mut log, &mut f, &keys, Vec2::ZERO, 0.1);
    let pilot = f.boarding.eva.as_ref().unwrap();
    assert_eq!(pilot.feet, feet);
    assert_eq!(pilot.cable.count, 1);
    assert!(!pilot.request.active);
    assert!(
        pilot
            .request
            .deferred
            .as_ref()
            .is_some_and(|d| d.length > TETHER_LENGTH)
    );
    assert!(pilot.reel.deployed() <= TETHER_LENGTH);
    // Releasing a little length should allow a later atomic handover.
    f.boarding.velocity = Vec3::NEG_X * 2.;
    for _ in 0..10 {
        update(&mut log, &mut f, &keys, Vec2::ZERO, 0.1);
        let pilot = f.boarding.eva.as_ref().unwrap();
        assert!(pilot.cable.length(pilot.feet + pilot.socket_offset) <= TETHER_LENGTH);
        if pilot.request.active {
            assert!(pilot.request.deferred.is_none());
            checked_wire(pilot);
            return;
        }
    }
    panic!("handover did not resume");
}

#[test]
fn the_lock_releases_a_free_bend_but_never_stows_a_snag() {
    use super::super::{RETURN_BLOCKED, Recovery, Reel, TETHER_ANCHOR, harness};
    let dock = harness::eye(EXIT, TETHER_ANCHOR);
    let guide = TETHER_ANCHOR + Vec3::new(3., 0., -1.5);
    for obstructed in [false, true] {
        let pin = if obstructed {
            TETHER_ANCHOR.midpoint(EXIT + dock)
        } else {
            Vec3::ZERO
        };
        let ready = Arc::new(OnceLock::new());
        assert!(ready.set(panels(&[[pin; 3]])).is_ok());
        for hz in [120, 500] {
            let (mut log, mut f) = late_pilot(&ready, EXIT);
            let pilot = f.boarding.eva.as_mut().unwrap();
            pilot.request.active = true;
            pilot.recovery = Recovery::Winding;
            pilot.cable = Line::new();
            pilot.cable.points[1] = guide;
            if !obstructed {
                pilot.socket_offset = harness::eye(EXIT, guide);
            }
            pilot.reel = Reel::at(pilot.cable.length(EXIT + pilot.socket_offset));
            checked_wire(pilot);
            let dt = 1. / hz as f32;
            let mut prev = pilot.socket_offset;
            let keys = ButtonInput::default();
            for _ in 0..hz * 4 {
                update(&mut log, &mut f, &keys, Vec2::ZERO, dt);
                let Some(pilot) = f.boarding.eva.as_ref() else {
                    break;
                };
                if pilot.cycle == 1. {
                    assert_eq!(pilot.feet, EXIT);
                    assert!(
                        prev.distance(pilot.socket_offset) <= dt * 12. * harness::RADIUS + 1e-5
                    );
                    prev = pilot.socket_offset;
                    checked_wire(pilot);
                }
                if !pilot.returning() {
                    break;
                }
            }
            if obstructed {
                let pilot = f.boarding.eva.as_ref().unwrap();
                assert_eq!(pilot.cycle, 1.);
                assert_eq!(pilot.cable.count, 2);
                assert!(!pilot.returning());
                assert_eq!(f.notice, RETURN_BLOCKED);
            } else {
                assert!(f.boarding.eva.is_none(), "{hz} Hz {:?}", f.notice);
            }
        }
    }
}

#[test]
fn long_span_stops_within_two_millimetres_of_a_sharp_edge() {
    use super::super::harness;
    let prior = Vec3::new(21., 0., -50.);
    let start = prior + Vec3::X * 110.;
    let socket = prior + Vec3::Z * 10.;
    let feet = socket - Vec3::X * harness::RADIUS - Vec3::Y * harness::HEIGHT;
    let pin = prior + Vec3::X * 30.123 + Vec3::Z * 5.;
    let shell = panels(&[[pin - Vec3::Y, pin + Vec3::Y, pin]]);
    let mut wire = Line::new();
    wire.points[0] = prior;
    wire.points[1] = start;
    wire.slide(&shell, socket, feet);
    let guide = wire.last();
    assert!(shell.wire_sweep(socket, start, guide, 0.025));
    assert!(!shell.wire_sweep(socket, start, guide - Vec3::X * 0.0021, 0.025));
}

#[test]
fn absorber_projection_checks_the_swept_surface_after_guide_changes() {
    use super::super::{TETHER_ANCHOR as anchor, pack_offset};
    let offset = pack_offset(0.);
    let test = |pin, old_socket| {
        let ready = Arc::new(OnceLock::new());
        assert!(ready.set(panels(&[[pin; 3]])).is_ok());
        late_pilot(&ready, old_socket - offset)
            .1
            .boarding
            .eva
            .unwrap()
    };
    let direct = Line::direct();
    let mut bent = Line::new();
    bent.points[1] = anchor + Vec3::X * 4.;
    let corrected = anchor + Vec3::X * 9.;
    let mut pilot = test(anchor + Vec3::X * 7., corrected + Vec3::Z * 0.06);
    pilot.socket_offset = offset;
    let end = corrected - Vec3::Z * 0.06;
    let shell = pilot.request.loaded().unwrap();
    assert!(shell.wire_clear(bent.last(), end));
    assert!(!bent.clear_projection(&pilot, shell, end - offset, offset));

    // A dropped guide still protects the old span during motion. Its
    // release fan at the new endpoint must also be free of hardware.
    bent.points[1] += Vec3::Z * 2.;
    let raised = corrected + Vec3::Y * 0.1;
    let mut pilot = test(anchor + Vec3::new(4., 0., 0.5), raised);
    pilot.socket_offset = offset;
    pilot.cable = bent;
    let shell = pilot.request.loaded().unwrap();
    assert!(shell.wire_clear(anchor, corrected));
    assert!(pilot.clear_wire(shell, bent.last(), corrected - offset, offset));
    assert!(direct.clear_projection(&pilot, shell, raised - offset, offset));
    assert!(!direct.clear_projection(&pilot, shell, corrected - offset, offset));
}

// Contacts recorded on two-leg inspections below both sides of the
// pressure door. A direct cable fits, but the flat release fan clips
// the underside of a jamb. Check both moving legs until actual release.
fn ease_the_lock_sill(ready: &Arc<OnceLock<Hull>>) {
    use super::super::{Recovery, Reel, ReelStatus, TETHER_ANCHOR as anchor, harness};
    let shell = ready.get().unwrap();
    let keys = ButtonInput::default();
    for (hz, guide) in [
        (120, Vec3::new(9.599634, -2.694143, -10.742741)),
        (144, Vec3::new(9.594709, -2.3944333, -13.636739)),
        (240, Vec3::new(9.621694, -2.3034687, -13.13777)),
    ] {
        let (mut log, mut f) = late_pilot(ready, EXIT);
        let pilot = f.boarding.eva.as_mut().unwrap();
        pilot.request.active = true;
        pilot.recovery = Recovery::Winding;
        pilot.cable = Line::new();
        pilot.cable.points[1] = guide;
        pilot.socket_offset = harness::eye(EXIT, anchor);
        let socket = EXIT + pilot.socket_offset;
        pilot.reel = Reel::at(pilot.cable.length(socket));
        checked_wire(pilot);
        assert!(shell.wire_clear(anchor, socket));
        assert!(!shell.wire_sweep(anchor, guide, socket, 0.));
        let mut prev = guide;
        let dt = 1. / hz as f32;
        for _ in 0..hz {
            update(&mut log, &mut f, &keys, Vec2::ZERO, dt);
            let pilot = f.boarding.eva.as_ref().unwrap();
            assert!(pilot.returning());
            assert_eq!(pilot.feet, EXIT);
            checked_wire(pilot);
            if pilot.cable.count == 1 {
                assert!(shell.wire_sweep(anchor, prev, socket, 0.));
                break;
            }
            let next = pilot.cable.last();
            assert!(next.distance(prev) <= 0.5 * ReelStatus::MAX_TAKE_UP * dt + 0.00001);
            assert!(
                next.distance(anchor) + next.distance(socket)
                    <= prev.distance(anchor) + prev.distance(socket)
            );
            for pivot in [anchor, socket] {
                assert!(shell.wire_sweep(pivot, prev, next, 0.));
                assert!(harness::release(pivot, prev, next, EXIT));
            }
            prev = next;
        }
        assert_eq!(f.boarding.eva.as_ref().unwrap().cable.count, 1);
    }
}

// The hull is clear under this overhang. Going straight to the last
// checkpoint instead of retracing the bend brings the wire into the
// shoulder. Use a real departure recorded below the forward door jamb.
fn round_the_overhead_guide(ready: &Arc<OnceLock<Hull>>) {
    use super::super::{Recovery, Reel};
    let start = Vec3::new(9.161443, -5.9620934, -14.147846);
    let end = Vec3::new(9.353012, -6.5233846, -13.847052);
    let checkpoint = Vec3::new(10.145006, -4.2563214, -14.040668);
    let guide = Vec3::new(9.659859, -2.284812, -13.612364);
    let (mut log, mut f) = late_pilot(ready, start);
    let p = f.boarding.eva.as_mut().unwrap();
    p.socket_offset = Vec3::new(0.21304986, 0.92, 0.41332164);
    p.line.count = 3;
    p.line.points[2] = checkpoint + Vec3::Y;
    p.line.contacts[2] = 2;
    p.cable = Line::new();
    p.cable.points[1] = guide;
    p.reel = Reel::at(p.cable.length(start + p.socket_offset));
    p.request.active = true;
    checked_wire(p);
    let shell = ready.get().unwrap();
    assert!(shell.clear(checkpoint + Vec3::Y, end + Vec3::Y));
    let dt = 1. / 120.;
    for i in 1..=7 {
        let d = start.lerp(end, i as f32 / 7.) - p.feet;
        let mut velocity = d / dt;
        p.maneuver(&mut velocity, d, p.carriage(dt), dt);
        checked_wire(p);
    }
    assert!(end.distance(p.feet) < 0.0001);
    assert!(p.line.count > 3);
    p.recovery = Recovery::Winding;
    let mut before = p.feet;
    let keys = ButtonInput::default();
    for _ in 0..240 {
        update(&mut log, &mut f, &keys, Vec2::ZERO, dt);
        let p = f.boarding.eva.as_ref().unwrap();
        assert!(p.returning());
        assert!(shell.clear(before + Vec3::Y, p.feet + Vec3::Y));
        checked_wire(p);
        if p.line.count == 2 {
            assert_eq!(p.feet, checkpoint);
            return;
        }
        before = p.feet;
    }
    panic!("the carriage did not clear the overhead guide");
}

#[test]
fn bevel_contacts_preserve_the_crease_without_an_order_dependent_kick() {
    let v = Vec3::new(-2., -2., 1.3);
    let normals = [Vec3::X, Vec3::Y, Vec3::new(0.8, 0.6, 0.)];
    for i in 0..3 {
        let mut order = normals;
        order.rotate_left(i);
        for _ in 0..2 {
            let resolved = contact_velocity(v, &order);
            assert!(resolved.distance(Vec3::Z * 1.3) < 1e-5);
            assert_eq!(contact_velocity(-v, &order), -v);
            assert!(contact_velocity(resolved, &order).distance(resolved) < 1e-6);
            order.reverse();
        }
    }
    assert_eq!(
        contact_velocity(v, &[Vec3::X, Vec3::Y, Vec3::NEG_Z]),
        Vec3::ZERO
    );
}

#[test]
fn traveller_arc_distinguishes_clearance_at_the_fairlead_from_contact_at_the_eye() {
    let ready = Arc::new(OnceLock::new());
    assert!(ready.set(panels(&[[Vec3::ZERO; 3]])).is_ok());
    let (_, mut f) = late_pilot(&ready, EXIT);
    let pilot = f.boarding.eva.as_mut().unwrap();
    let a = super::super::pack_offset(-0.05);
    let b = super::super::pack_offset(0.05);
    pilot.socket_offset = a;
    let center = EXIT + super::super::pack_offset(0.);
    let guide = center - Vec3::X * 5.;
    // The old full sag allowance at the fixed end was too large.
    let pin = guide + Vec3::X * 0.10 + Vec3::Y * 0.01632;
    let hull = panels(&[[pin; 3]]);
    assert!(!hull.wire_sweep(guide, EXIT + a, EXIT + b, 0.00058));
    assert!(pilot.clear_wire(&hull, guide, EXIT, b));
    let pin = center + Vec3::X * 0.0158;
    let hull = panels(&[[pin; 3]]);
    assert!(hull.wire_clear(guide, EXIT + a) && hull.wire_clear(guide, EXIT + b));
    assert!(!pilot.clear_wire(&hull, guide, EXIT, b));
}

#[test]
fn rounded_contact_normal_cannot_kill_an_eleven_metre_per_second_slide() {
    let n = Vec3::new(-0.26991323, -0.69516355, -0.6662541);
    let v = Vec3::new(-0.7134163, 8.606339, -8.3175745);
    let slide = contact_velocity(v, &[n]);
    assert!(slide.dot(n).abs() < 2e-6);
    assert!(slide.distance(Vec3::new(-0.7805261, 8.433498, -8.483228)) < 2e-6);
}

/// Two successive powered legs may leave several bends on opposite
/// sides of a handrail. Rewind the actual accepted path, even when a
/// requested destination was blocked, and watch the entire lock cycle.
#[test]
#[ignore = "mixed-rate EVA recovery on all four full-resolution hulls"]
fn audit_eva_recovery() {
    use super::super::Recovery;
    let cases = std::env::var("SOL_EVA_ROUTES")
        .ok()
        .and_then(|n| n.parse::<usize>().ok())
        .unwrap_or(240)
        .clamp(1, 4096);
    // Replay individual routes with SOL_EVA_CASES=491,587,840. The
    // ordinary audit always includes these multi-guide lock returns,
    // even when they lie outside the requested prefix.
    let routes = match std::env::var("SOL_EVA_CASES") {
        Ok(list) => list
            .split(',')
            .map(|v| v.trim().parse::<usize>().expect("invalid EVA route number"))
            .collect::<Vec<_>>(),
        Err(_) => (0..cases)
            .chain([491, 587, 840].into_iter().filter(|&case| case >= cases))
            .collect(),
    };
    for variant in 0..4 {
        let ready = Arc::new(OnceLock::new());
        assert!(ready.set(load(variant)).is_ok());
        let shell = ready.get().unwrap();
        let mut wrapped = 0;
        for &case in &routes {
            let (mut log, mut f) = late_pilot(&ready, EXIT);
            let pilot = f.boarding.eva.as_mut().unwrap();
            pilot.adopt_shell();
            let mut seed = (case as u32).wrapping_add(5).wrapping_mul(7823);
            let mut next = || {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                (f64::from(seed) / 2147483648. - 1.) as f32
            };
            let goals = [
                Vec3::new(12. + next() * 6., -2. + next() * 8., -12. + next() * 10.),
                Vec3::new(12. + next() * 8., -2. + next() * 12., -12. + next() * 19.),
            ];
            let dt = 1. / 120.;
            for goal in goals {
                for _ in 0..150 {
                    let old = pilot.feet;
                    let offset = pilot.carriage(dt);
                    let delta = (goal - old).clamp_length_max(0.095);
                    let mut v = delta / dt;
                    pilot.maneuver(&mut v, delta, offset, dt);
                    if old == pilot.feet || pilot.feet.distance(goal) < 0.001 {
                        break;
                    }
                }
            }
            wrapped += usize::from(pilot.cable.count > 1);
            pilot.recovery = Recovery::Winding;
            let hz = [10, 60, 120, 144][case % 4];
            let keys = ButtonInput::default();
            let mut before = pilot.feet;
            for tick in 0..hz * 20 {
                update(&mut log, &mut f, &keys, Vec2::ZERO, 1. / hz as f32);
                let Some(p) = &f.boarding.eva else {
                    break;
                };
                assert!(
                    p.returning(),
                    "stuck at ship={variant} route={case} hz={hz}"
                );
                if p.cycle == 1. {
                    if tick % 4 == 0 {
                        checked_wire(p);
                    }
                    // At lower rates each displayed frame combines several
                    // simulation ticks and can turn around a waypoint.
                    let start = if hz >= 120 { before } else { p.feet };
                    assert!(
                        shell.clear(start + Vec3::Y, p.feet + Vec3::Y),
                        "contact ship={variant} route={case} tick={tick}"
                    );
                    before = p.feet;
                }
            }
            assert!(
                f.boarding.eva.is_none(),
                "timeout ship={variant} route={case}"
            );
        }
        eprintln!("ship={variant} returned={} wrapped={wrapped}", routes.len());
    }
}

#[test]
fn shaft_caps_keep_submillimetre_clearance_at_every_suit_height() {
    // Construct known contacts from the support of the four spheroids,
    // independently of the meridian projection and time-of-impact solver.
    let caps = [
        (-0.78_f32, 0.4),
        (-0.08, 0.49),
        (0.4, 0.415),
        (0.715, 0.245),
    ];
    for step in -90..=90 {
        let (y, x) = (step as f32 * std::f32::consts::PI / 180.).sin_cos();
        let n = Vec3::new(x * 0.8, y, x * 0.6);
        let scale = x.hypot(0.75 * y);
        let support = |(h, r): (f32, f32)| h * y + r * scale;
        let (h, r) = caps
            .into_iter()
            .max_by(|&a, &b| support(a).total_cmp(&support(b)))
            .unwrap();
        let point = Vec3::Y * h + n.with_y(y * 0.75 * 0.75) * (r / scale);
        for part in lock_fittings() {
            let tip = if (part.b - part.a).dot(n) < 0. {
                part.b
            } else {
                part.a
            };
            let center = tip - n * part.radius - point;
            let cast = |a, b| Sweep::suit(a, b).shaft(part.a, part.b, part.radius);
            let start = center - n * 12.;
            assert!(cast(start, center - n * 0.00002).is_none());
            let hit = cast(start, center + n * 0.00002).unwrap();
            assert!(hit.normal.distance(-n) < 0.00005, "{step}: {hit:?}");
            assert!(((1. - hit.fraction) * 12. - 0.00002).abs() < 0.000005);
        }
    }
}

#[test]
fn reel_clearance_includes_the_boot_plane_without_filling_the_gap() {
    let part = lock_fittings()
        .iter()
        .find(|part| part.reel && part.radius == 0.218)
        .unwrap();
    let contact = part.a.midpoint(part.b) + Vec3::Y * (1.08 + part.radius);
    let pass = |offset| {
        let p = contact + Vec3::Y * offset;
        let arm = Vec3::Z * 60.;
        Sweep::suit(p - arm, p + arm).shaft(part.a, part.b, part.radius)
    };
    assert!(pass(0.00002).is_none());
    let hit = pass(-0.00002).unwrap();
    assert!(hit.fraction < 0.5 && hit.normal.y > 0.999);
}

#[test]
fn converging_panels_preserve_the_free_axis_even_at_a_submillimetre_gap() {
    // Give each wall an exactly vertical edge, independent of f32 yaw
    // rounding. A very small tilt of the crease would otherwise alter
    // its true direction when the two normals nearly cancel.
    for slope in [0.00005, 0.0005, 0.001, 0.008, 0.02] {
        for yaw in [0., 0.37, 1.21, 2.44] {
            let turn = Quat::from_rotation_y(yaw);
            for hz in [10., 60., 120., 144., 240., 500.] {
                let gap = 4. * slope / hz;
                let wall = |side: f32| {
                    let n = Vec3::new(-side, 0., slope).normalize();
                    let c = -n * (0.49 + gap);
                    let t = Vec3::new(slope * side, 0., 1.) * 3.;
                    [c + t - 3. * Vec3::Y, c + t + 3. * Vec3::Y, c - t].map(|p| turn * p)
                };
                let shell = panels(&[wall(-1.), wall(1.)]);
                let mut v = turn * Vec3::new(1.2, 4.8, -10.8);
                let delta = v / hz;
                let p = shell.travel(Vec3::ZERO, delta, &mut v);
                assert!(shell.clear(Vec3::ZERO, p));
                assert!((p.y - delta.y).abs() < 1e-6, "{hz} Hz, {slope}, {yaw}: {p}");
                assert!((v.y - 4.8).abs() < 1e-5);
                assert!(p.length() <= delta.length() + 1e-6);
            }
        }
    }
}

// The walker and leaf use the same eased time while approaching the
// threshold. In the translating leaf frame both paths are therefore
// exact line segments. Test their interiors, even at the ends of a
// long rendered frame. On closure the pilot is already at the mouth.
fn moving_leaf(face: Face, shift: f32) {
    let offset = Vec3::Z * shift;
    for x in [7.25, crate::voyage::boarding::SEALED + 0.001] {
        for dz in [-0.85, 0.85] {
            let start = Vec3::new(x, THRESHOLD.y - 0.10, EXIT.z + dz);
            let approach = Sweep::suit(start + Vec3::Y, THRESHOLD + Vec3::Y - offset);
            assert!(approach.hit(face).is_none(), "opening {face:?}");
        }
    }
    assert!(Sweep::suit(MOUTH - offset, MOUTH).hit(face).is_none());
    // A drawn leader exists only outboard of the fairlead. Pure Z
    // translation must keep the whole leaf clear of that half-space.
    let limit = super::super::TETHER_ANCHOR.x - sweep::WIRE_RADIUS as f32;
    assert!(face.iter().all(|v| v.x < limit));
}

#[test]
fn collinear_retrieval_preserves_tangencies_at_the_far_tip() {
    let guide = Vec3::new(-15., 56., -34.);
    let before = Vec3::new(53., -12., 34.);
    let after = Vec3::new(54., -13., 35.);
    let side = Vec3::new(1., 1., 0.).normalize();
    for (distance, clear) in [(0.01598, false), (0.01602, true)] {
        let pin = before.midpoint(after) + side * distance;
        let shell = panels(&[[pin; 3]]);
        assert!(shell.wire_clear(guide, before));
        assert_eq!(shell.wire_sweep(guide, before, after, 0.), clear);
        assert_eq!(shell.wire_sweep(guide, after, before, 0.), clear);
    }
}

#[test]
fn clipped_traversal_matches_exhaustive_caps_edges_and_panels() {
    // Same-centroid batches force a median fallback. Mix those leaves
    // with slanted panels and points, including a thin lip at the far end.
    let mut faces = vec![[Vec3::ZERO; 3]; 31];
    for i in 0..64 {
        let t = i as f32;
        let p = Vec3::new(t.sin(), t.cos(), (t - 32.) * 0.25);
        let edge = Vec3::new(t.cos(), -t.sin(), (t * 0.6).sin());
        faces.push([p, p + edge, p + Vec3::Y]);
        faces.push([p, p - edge, p]);
    }
    let shell = panels(&faces);
    for i in 0..36 {
        let t = i as f32;
        let start = Vec3::new(t.sin(), t.cos(), if i % 2 == 0 { 60. } else { -60. });
        let end = start.with_z(-start.z);
        for sweep in [
            Sweep::suit(start, end),
            Sweep::suit(start, end).expanded(0.06),
            Sweep::wire(start, end),
            Sweep::camera(start, end),
        ] {
            let expected = faces
                .iter()
                .filter_map(|&f| sweep.hit(f))
                .map(|hit| hit.fraction)
                .min_by(f32::total_cmp);
            assert_eq!(shell.nearest(&sweep).map(|h| h.fraction), expected);
        }
    }
}
