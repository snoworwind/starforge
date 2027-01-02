//! Port personnel share the expedition skin but have no pilot controller or EVA pack.
use super::*;
use crate::voyage::dock::{Interior, staff::POSTS};

#[derive(Component)]
pub(crate) struct Attendant {
    index: usize,
    joints: [Entity; JOINTS],
}
const X: f32 = -5.10;
const SCALE: [f32; 3] = [0.983, 1.025, 0.964];

pub(in crate::voyage) fn attend(
    mut commands: Commands,
    server: Res<AssetServer>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    f: Res<crate::voyage::Flight>,
    pass: Res<crate::voyage::Passport>,
    time: Res<Time>,
    deck: Query<Entity, With<Interior>>,
    people: Query<&Attendant>,
    mut transforms: Query<&mut Transform>,
) {
    // Prepare the skins at lock, before the player crosses the airlock.
    if f.station.is_none() && pass.log.sim.stage != crate::voyage::dynamics::Stage::Docked {
        return;
    }
    let Ok(parent) = deck.single() else { return };
    if people.is_empty() {
        for (index, z) in POSTS.into_iter().enumerate() {
            let tint = [
                Color::srgb(1., 0.34, 0.02),
                Color::srgb(0.04, 0.52, 1.),
                Color::srgb(0.06, 0.98, 0.51),
            ][index];
            let (root, joints) = rig(&mut commands, &mut materials, &server, tint);
            commands.entity(root).insert((
                ChildOf(parent),
                Name::new("Meridian / duty suit"),
                Transform::from_xyz(X, -1.58, z)
                    .with_rotation(Quat::from_rotation_y(-std::f32::consts::FRAC_PI_2))
                    .with_scale(Vec3::splat(SCALE[index])),
                Attendant { index, joints },
            ));
            for (id, t) in joints.into_iter().zip(pose(index, 0., 0., false)) {
                commands.entity(id).insert(t);
            }
        }
    }
    let Some(visit) = &f.station else { return };
    for person in &people {
        let i = person.index;
        let delta = visit.pos - Vec2::new(X, POSTS[i]);
        let look = if delta.length() < 2.6 {
            -delta.y.atan2(delta.x).clamp(-0.55, 0.55)
        } else {
            0.
        };
        for (id, t) in person.joints.into_iter().zip(pose(
            i,
            time.elapsed_secs(),
            look,
            visit.talking == Some(i),
        )) {
            if let Ok(mut joint) = transforms.get_mut(id) {
                joint.set_if_neq(t);
            }
        }
    }
}

// Bind matrices are siblings. Propagate each rotated link to the next pivot.
fn pose(i: usize, now: f32, look: f32, talking: bool) -> [Transform; JOINTS] {
    let b = bind();
    let mut p = b.map(Transform::from_translation);
    let phase = now * 1.67 + i as f32 * 2.1;
    let tilt = Quat::from_rotation_x(0.043 + 0.012 * phase.sin());
    p[1].rotation = tilt;
    p[2].translation = CHEST + tilt * (NECK - CHEST);
    let nod = if talking {
        0.065 * (phase * 2.2).sin()
    } else {
        -0.08 + 0.039 * phase.sin()
    };
    p[2].rotation = Quat::from_euler(EulerRot::YXZ, look + 0.035 * (phase * 0.4).sin(), nod, 0.);
    for (j, s) in [(3, -1.), (9, 1.)] {
        let gesture = if (s > 0.) == (i == 1) {
            if talking {
                0.46
            } else {
                0.11 + 0.085 * phase.sin()
            }
        } else {
            0.
        };
        p[j].translation = CHEST + tilt * (b[j] - CHEST);
        p[j].rotation = Quat::from_rotation_x(0.37);
        p[j + 1].rotation = Quat::from_rotation_y(s * 0.32) * Quat::from_rotation_x(1.15 + gesture);
        p[j + 2].rotation = Quat::from_euler(EulerRot::YXZ, s * 0.37, 1.43 + gesture, -s * 0.88);
        for k in j..j + 2 {
            p[k + 1].translation = p[k].translation + p[k].rotation * (b[k + 1] - b[k]);
        }
    }
    fingers::pose(&mut p, &b, 0., [0.; 2], false);
    p
}

#[test]
fn counter_poses_preserve_both_arm_chains() {
    let b = bind();
    for i in 0..POSTS.len() {
        for talking in [true, false] {
            let p = pose(i, 1.1, 0.5, talking);
            for j in [3, 4, 9, 10] {
                assert!(
                    (p[j + 1].translation - p[j].translation - p[j].rotation * (b[j + 1] - b[j]))
                        .length()
                        < 1e-5
                );
            }
        }
    }
}
