//! Sol expedition suit. The skin binds fifteen sibling joints in root space,
//! in metres with +Y up and -Z forward. See tools/voyage_suit.py for geometry.
use bevy::{gltf::GltfAssetLabel, mesh::skinning::SkinnedMesh, prelude::*};
use std::f32::consts::{PI, TAU};

const MODEL: &str = "voyage/suit/sol.glb";
const JOINTS: usize = 15;
const PELVIS: Vec3 = Vec3::new(0., 0.954, 0.);
pub(super) const CHEST: Vec3 = Vec3::new(0., 1.081, 0.);
const NECK: Vec3 = Vec3::new(0., 1.566, 0.);
const BOOT_Y: f32 = 0.095;

// These are the translations inverted by Skin0/InverseBindMatrices. Keeping
// them explicit lets the rig adopt its first pose while assets are loading.
fn bind() -> [Vec3; JOINTS] {
    let mut joints = [Vec3::ZERO; JOINTS];
    joints[0] = PELVIS;
    joints[1] = CHEST;
    joints[2] = NECK;
    for (base, s) in [(3, -1.), (9, 1.)] {
        joints[base] = Vec3::new(s * 0.206, 1.455, 0.);
        joints[base + 1] = Vec3::new(s * 0.265, 1.142, 0.009);
        joints[base + 2] = Vec3::new(s * 0.292, 0.882, -0.076);
        joints[base + 3] = Vec3::new(s * 0.094, PELVIS.y, 0.);
        joints[base + 4] = Vec3::new(s * 0.106, 0.527, -0.039);
        joints[base + 5] = Vec3::new(s * 0.116, BOOT_Y, 0.);
    }
    joints
}

#[derive(Component)]
pub(super) struct Suit {
    pub(super) airborne: bool,
    pub(super) floating: bool,
    /// Velocity in the animation frame. Crew use the moving deck's axes,
    /// surface walkers use the observer's tangent frame.
    pub(super) velocity: Vec3,
    /// Set to one on a ladder or steep boarding ramp. Zero is a normal walk.
    pub(super) boarding: f32,
    joints: [Entity; JOINTS],
    previous: Option<(Vec3, Quat)>,
    motion: Motion,
}

impl Suit {
    pub(super) fn chest(&self) -> Entity {
        self.joints[1]
    }
    pub(super) fn gait_phase(&self) -> f32 {
        self.motion.phase
    }

    // Keep the animation history in the same axes as this frame's pose.
    // A hidden suit still starts fresh when it becomes visible again.
    pub(super) fn rebase(&mut self, point: Vec3, rotation: Quat) {
        if let Some(previous) = &mut self.previous {
            *previous = (point, rotation);
        }
    }
}

pub(super) fn spawn(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    server: &AssetServer,
    tint: Color,
) -> Entity {
    let root = commands
        .spawn((
            Name::new("Sol EVA"),
            Transform::IDENTITY,
            Visibility::Inherited,
        ))
        .id();
    let joints = bind().map(|p| {
        commands
            .spawn((
                ChildOf(root),
                Transform::from_translation(p),
                Visibility::Inherited,
            ))
            .id()
    });
    super::eva_kit::pack(commands, joints[1], meshes, materials);
    let skin = SkinnedMesh {
        inverse_bindposes: server.load(GltfAssetLabel::InverseBindMatrices(0).from_asset(MODEL)),
        joints: joints.to_vec(),
    };
    // Keep the player's paint identity on the inlays. Bring saturated
    // swatches into the range of the ceramic powder coat in display space.
    let paint = tint.to_srgba();
    let coat = |c: f32| 0.22 + 0.43 * c.clamp(0., 1.);
    let accent = Color::srgb(coat(paint.red), coat(paint.green), coat(paint.blue));
    for primitive in 0..7 {
        let material = match primitive {
            1 => materials.add(StandardMaterial {
                base_color: accent,
                metallic: 0.21,
                perceptual_roughness: 0.53,
                ..default()
            }),
            4 => {
                // The laminate retains a faint horizon in a scene without an
                // environment probe. Keep the overcoat neutral for sun glints.
                let film: Handle<Image> = server.load(GltfAssetLabel::Texture(2).from_asset(MODEL));
                materials.add(StandardMaterial {
                    base_color_texture: Some(film.clone()),
                    metallic: 0.79,
                    perceptual_roughness: 0.104,
                    clearcoat: 0.55,
                    clearcoat_perceptual_roughness: 0.09,
                    emissive: LinearRgba::rgb(0.48, 0.53, 0.56),
                    emissive_texture: Some(film),
                    ..default()
                })
            }
            6 => materials.add(StandardMaterial {
                base_color: Color::linear_rgb(0.9, 1.75, 2.1),
                unlit: true,
                ..default()
            }),
            _ => server.load(format!("{MODEL}#Material{primitive}/std")),
        };
        let mesh = server.load(GltfAssetLabel::Primitive { mesh: 0, primitive }.from_asset(MODEL));
        commands.spawn((
            ChildOf(root),
            Mesh3d(mesh),
            MeshMaterial3d(material),
            skin.clone(),
            // The lamp and visor batches have tiny rest bounds. A head turn
            // must not cull them independently at the edge of the screen.
            bevy::camera::visibility::NoFrustumCulling,
        ));
    }
    commands.entity(root).insert(Suit {
        airborne: false,
        floating: false,
        velocity: Vec3::ZERO,
        boarding: 0.,
        joints,
        previous: None,
        motion: default(),
    });
    root
}

#[derive(Default)]
struct Motion {
    phase: f32,
    direction: Vec3,
    gait: f32,
    run: f32,
    turn: f32,
    bearing: f32,
    reverse: bool,
    airborne: f32,
    floating: f32,
    harness: bool,
    climb: f32,
    recoil: f32,
    compression: f32,
    falling: bool,
    hip_drop: f32,
}

fn smooth(x: f32) -> f32 {
    let x = x.clamp(0., 1.);
    x * x * (3. - 2. * x)
}

impl Motion {
    // Keep the floating transition on the same measured path even when
    // the explorer reappears after first-person view. An old running
    // stride, a ramp lean or a landing recoil must not spread the limbs
    // beyond the EVA sweep during a camera switch.
    fn eva(floating: f32, turn: f32) -> Self {
        Self {
            floating,
            harness: true,
            airborne: 1. - (1. - floating).powf(13. / 8.),
            turn,
            ..Default::default()
        }
    }

    fn advance(&mut self, delta: Vec3, yaw: f32, flying: bool, ramp: f32, dt: f32) {
        let flat = delta.with_y(0.);
        let distance = flat.length();
        let speed = distance / dt;
        let ramp = ramp.clamp(0., 1.);
        let weight = 1. - (-dt * 13.).exp();
        if !flying && self.falling {
            // Critical damping. Knees flex over ~60 ms after contact.
            self.compression = 0.103 * 16. * std::f32::consts::E * self.airborne;
        }
        self.falling = flying;
        let settle = (-dt * 16.).exp();
        self.recoil = (self.recoil + self.compression * dt) * settle;
        self.compression *= settle;
        self.climb += (ramp - self.climb) * weight;
        self.turn += ((yaw / dt * 0.33).clamp(-1., 1.) - self.turn) * weight;
        self.airborne += (f32::from(flying) - self.airborne) * weight;
        let run = smooth((speed - 1.9) / 2.7);
        self.run += (run - self.run) * (1. - (-dt * 8.).exp());
        let target = if flying {
            0.
        } else {
            smooth((speed + delta.y.abs() / dt * ramp + self.turn.abs() * 0.46) / 0.75)
        };
        self.gait += (target - self.gait) * weight;
        if !flying {
            let goal = flat.try_normalize().unwrap_or(Vec3::ZERO);
            self.direction = if self.gait < 0.15 {
                goal
            } else {
                self.direction.lerp(goal, 1. - (-dt * 23.).exp())
            };
            // Turn the hips into lateral travel so the boots don't cross
            // through one another. Hysteresis avoids flipping at 90 degrees.
            if self.direction.z.abs() > 0.26 {
                self.reverse = self.direction.z > 0.;
            }
            let facing = if self.reverse {
                -self.direction
            } else {
                self.direction
            };
            let target = if facing.length_squared() < 0.01 {
                0.
            } else {
                (-facing.x).atan2(-facing.z).clamp(-1.31, 1.31) * self.gait
            };
            self.bearing += (target - self.bearing) * weight;
            let travel = distance.hypot(delta.y * ramp).max(yaw.abs() * 0.25);
            self.phase = (self.phase + (travel / self.stride()).min(2.4 * dt)).fract();
        }
    }

    fn stride(&self) -> f32 {
        (1.08 + self.run * 1.52) * (1. - 0.28 * self.climb)
    }

    fn stance(&self) -> f32 {
        // A longer running stride also has a shorter stance. The horizontal
        // reach of a planted foot remains at most 0.297 m each side.
        0.594 / (1.08 + self.run * 1.52)
    }

    fn foot(&self, direction: Vec3, bind: Vec3, offset: f32) -> (Vec3, f32) {
        let phase = (self.phase + offset).fract();
        // Match the speed of the sole to the ground through stance. The cubic
        // return matches position and velocity at toe-off and heel-strike.
        let contact = self.stance();
        let swing = ((phase - contact) / (1. - contact)).clamp(0., 1.);
        let step = self.stride() * (contact * 0.5 - phase + smooth(swing));
        let lift = (PI * swing).sin().powi(2) * self.gait;
        let height = 0.136 + 0.083 * self.run + 0.185 * self.climb;
        let target = bind + direction * (step * self.gait) + Vec3::Y * (lift * height);
        let tuck = if offset == 0. {
            Vec3::new(0., 0.24, -0.155)
        } else {
            Vec3::new(0., 0.108, 0.17)
        };
        let pitch = (swing - 0.64) * lift * 0.65 - self.airborne * 0.23;
        let relaxed = Vec3::new(bind.x * 0.65, 0.135, 0.05 + offset * 0.18);
        let tuck = tuck.lerp(relaxed, self.floating);
        (target.lerp(bind + tuck, self.airborne), pitch)
    }

    fn pose(&self, now: f32) -> [Transform; JOINTS] {
        let mut pose = [Transform::IDENTITY; JOINTS];
        let rest = bind();
        let frame = Quat::from_rotation_y(self.bearing);
        let direction = frame.inverse() * self.direction;
        let (shift, beat) = (self.phase * TAU).sin_cos();
        let sitting = (self.hip_drop / 0.25).min(1.);
        let weight = self.gait * (1. - sitting);
        let sway = shift * weight;
        let reach = beat * weight;
        let rest_weight = (1. - weight) * (1. - self.airborne);
        let squat = weight * (0.026 + 0.041 * beat * beat + self.climb * 0.045) + self.recoil;
        let mut hips = PELVIS + Vec3::new(-sway * 0.017, -squat - self.hip_drop, 0.);
        let twist = 0.067 * reach * (-direction.z);
        let pelvis = Quat::from_rotation_y(-twist);
        // Extend the stride by lowering the hip before toe-off, including
        // fast strafes. Otherwise the support foot lifts on long steps.
        let mut feet = [
            self.foot(direction, rest[8], 0.),
            self.foot(direction, rest[14], 0.5),
        ];
        // Bend at the hips, knees and ankles while the soles stay on the
        // floor. The higher mess seats leave less room to extend the shins.
        if sitting > 0. {
            for ((foot, pitch), ankle) in feet.iter_mut().zip([8, 14]) {
                let planted = rest[ankle] - Vec3::Z * (0.34 + 0.4 * self.hip_drop);
                *foot = foot.lerp(planted, sitting);
                *pitch *= 1. - sitting;
            }
        }
        for (leg, (sole, _)) in [6, 12].into_iter().zip(feet) {
            let hip = hips + pelvis * (rest[leg] - PELVIS);
            let reach =
                rest[leg].distance(rest[leg + 1]) + rest[leg + 1].distance(rest[leg + 2]) - 0.001;
            let drop = (reach * reach - (hip - sole).with_y(0.).length_squared())
                .max(0.)
                .sqrt();
            hips.y -= (hip.y - sole.y - drop).max(0.);
        }
        let breath = (now * 1.91).sin() * rest_weight;
        let upper = Quat::from_euler(
            EulerRot::YXZ,
            twist + self.turn * 0.134,
            -(0.087 + self.run * 0.193) * weight * (-direction.z)
                - self.recoil
                - 0.167 * self.climb
                + breath * 0.012,
            0.03 * sway - weight * direction.x * 0.108 + self.turn * 0.042,
        );
        let chest = hips + (CHEST - PELVIS) + Vec3::Y * (0.003 * breath);
        pose[0] = Transform::from_translation(hips).with_rotation(pelvis);
        pose[1] = Transform::from_translation(chest).with_rotation(upper);
        let neck = chest + upper * (NECK - CHEST);
        let head = Quat::from_euler(
            EulerRot::YXZ,
            self.turn * 0.31 + rest_weight * 0.094 * (now * 0.78).sin(),
            0.075 * self.climb + 0.029 * (now * 1.22).cos() - self.recoil,
            sway * 0.016,
        );
        pose[2] = Transform::from_translation(neck).with_rotation(head);
        for ((base, side), (foot, pitch)) in [(3, -1.), (9, 1.)].into_iter().zip(feet) {
            let shoulder = chest + upper * (rest[base] - CHEST);
            let swing = side * reach * (-direction.z);
            let grab = self.climb * (0.81 + side * sway * 0.23);
            let elbow = 0.052
                + weight * 0.21
                + weight * self.run * 0.76
                + self.airborne * 0.39
                + self.floating * 0.8
                + sitting * 1.23
                + grab * 0.73;
            let arm = upper
                * Quat::from_rotation_x(
                    swing * (0.39 + self.run * 0.16) + grab - elbow * 0.29
                        + 0.45 * sitting
                        + self.floating * 0.23,
                )
                * Quat::from_rotation_z(
                    side * (0.039
                        + self.airborne * 0.39
                        + self.floating * (-0.235 + 0.035 * (now * 1.3).sin())
                        + self.climb * 0.11
                        + 0.12 * sitting),
                );
            // Fold both gloves over the controls before the waist
            // carriage starts moving, including during suit reveal.
            let (arm, lower) = if self.harness {
                let pulse = (now * 1.3).sin();
                let arm = upper
                    * Quat::from_rotation_x(-0.105 + self.floating * 0.018)
                    * Quat::from_rotation_z(side * (0.105 + 0.014 * pulse));
                let lower = arm
                    * Quat::from_rotation_y(side * 0.53)
                    * Quat::from_rotation_x(1.19 + self.floating * 0.085);
                (arm, lower)
            } else {
                (
                    arm,
                    arm * Quat::from_rotation_y(side * self.floating * 0.4)
                        * Quat::from_rotation_x(elbow),
                )
            };
            let elbow_at = shoulder + arm * (rest[base + 1] - rest[base]);
            let wrist = elbow_at + lower * (rest[base + 2] - rest[base + 1]);
            pose[base] = Transform::from_translation(shoulder).with_rotation(arm);
            pose[base + 1] = Transform::from_translation(elbow_at).with_rotation(lower);
            pose[base + 2] = Transform::from_translation(wrist)
                .with_rotation(lower * Quat::from_rotation_x(-grab * 0.33));

            let leg = base + 3;
            let hip = hips + pelvis * (rest[leg] - PELVIS);
            let femur = rest[leg + 1] - rest[leg];
            let tibia = rest[leg + 2] - rest[leg + 1];
            let [thigh, shin, ankle] = solve_leg(hip, foot, femur, tibia, pitch);
            pose[leg..leg + 3].copy_from_slice(&[thigh, shin, ankle]);
        }
        for bone in &mut pose {
            bone.translation = frame * bone.translation;
            bone.rotation = frame * bone.rotation;
        }
        pose[2].rotation = Quat::from_rotation_y(-self.bearing * 0.74) * pose[2].rotation;
        pose
    }
}

/// Two-bone solution with distinct upper/lower lengths. The knee follows
/// the projected forward axis, including on sidesteps and reverse motion.
fn solve_leg(hip: Vec3, foot: Vec3, femur: Vec3, tibia: Vec3, pitch: f32) -> [Transform; 3] {
    let dir = (foot - hip).normalize_or(Vec3::NEG_Y);
    let a = femur.length();
    let b = tibia.length();
    let d = foot
        .distance(hip)
        .clamp((a - b).abs() + 0.0001, a + b - 0.0001);
    let along = (a * a - b * b + d * d) / (2. * d);
    let pole = (Vec3::NEG_Z + dir * dir.z).normalize_or(Vec3::X);
    let knee = hip + along * dir + (a * a - along * along).max(0.).sqrt() * pole;
    let ankle = hip + d * dir;
    [
        Transform::from_translation(hip).with_rotation(Quat::from_rotation_arc(
            femur.normalize(),
            (knee - hip).normalize(),
        )),
        Transform::from_translation(knee).with_rotation(Quat::from_rotation_arc(
            tibia.normalize(),
            (ankle - knee).normalize(),
        )),
        Transform::from_translation(ankle).with_rotation(Quat::from_rotation_x(pitch)),
    ]
}

/// Run after writing the root transform. First person and teleport transitions
/// reset history, keeping animation phase independent from the scene origin.
pub(super) fn animate(
    time: Res<Time>,
    mut pilots: Query<(
        &Transform,
        &Visibility,
        &mut Suit,
        Has<super::formation::Remote>,
        Option<&super::formation::Aboard>,
    )>,
    mut joints: Query<&mut Transform, Without<Suit>>,
) {
    let dt = time.delta_secs().clamp(0.0001, 0.1);
    for (root, visibility, mut pilot, remote, member) in &mut pilots {
        if *visibility == Visibility::Hidden {
            pilot.previous = None;
            continue;
        }
        // A turn of the hull must not turn a stationary crew member's hips
        // or make them start walking. Compare only deck-relative poses.
        let (point, rotation, hip_drop) = member.map_or(
            (root.translation, root.rotation, 0.),
            super::formation::Aboard::pose,
        );
        let current = (point, rotation);
        if let Some((last, old)) = pilot.previous.replace(current)
            && last.distance_squared(current.0) < 4.
            // Getting into a bunk or chair moves the whole rig between
            // supports. It is not a sprint across the intervening aisle.
            && (member.is_none() || (hip_drop == 0. && pilot.motion.hip_drop == 0.
                && (rotation * Vec3::Y).y > 0.99 && (old * Vec3::Y).y > 0.99))
        {
            // Camera motion also moves remote roots. A stationary teammate
            // must keep a true zero velocity when the observer walks past.
            let delta = rotation.inverse()
                * if remote || pilot.velocity.length_squared() > 1e-6 {
                    pilot.velocity * dt
                } else {
                    current.0 - last
                };
            let direction = old.inverse() * (current.1 * Vec3::NEG_Z);
            let yaw = (-direction.x).atan2(-direction.z);
            let (air, board) = (pilot.airborne, pilot.boarding);
            pilot.motion.advance(delta, yaw, air, board, dt);
        } else {
            pilot.motion = Motion::default();
        }
        pilot.motion.floating = pilot
            .motion
            .floating
            .lerp(f32::from(pilot.floating), 1. - (-8. * dt).exp());
        pilot.motion.hip_drop = hip_drop;
        let pose = if pilot.floating {
            Motion::eva(pilot.motion.floating, pilot.motion.turn).pose(time.elapsed_secs())
        } else {
            pilot.motion.pose(time.elapsed_secs())
        };
        for (&joint, tf) in pilot.joints.iter().zip(pose) {
            if let Ok(mut bone) = joints.get_mut(joint) {
                *bone = tf;
            }
        }
    }
}

// Exercise the collision envelope against the actual animation and
// inverse bind translations, without a renderer or an AssetServer.
#[cfg(test)]
pub(super) fn eva_skin(floating: f32, turn: f32, now: f32) -> [Mat4; JOINTS] {
    let motion = Motion::eva(floating, turn);
    let pose = motion.pose(now);
    let rest = bind();
    std::array::from_fn(|i| pose[i].to_matrix() * Mat4::from_translation(-rest[i]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skin_and_runtime_have_identical_bind_poses() {
        let bytes = include_bytes!("../../assets/voyage/suit/sol.glb");
        assert_eq!(&bytes[0..4], b"glTF");
        let n = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
        let gltf: serde_json::Value = serde_json::from_slice(&bytes[20..20 + n]).unwrap();
        let skin = &gltf["skins"][0];
        let accessor = &gltf["accessors"][skin["inverseBindMatrices"].as_u64().unwrap() as usize];
        let view = &gltf["bufferViews"][accessor["bufferView"].as_u64().unwrap() as usize];
        let matrices = 28 + n + view["byteOffset"].as_u64().unwrap() as usize;
        assert_eq!(gltf["meshes"][0]["primitives"].as_array().unwrap().len(), 7);
        assert_eq!(skin["joints"].as_array().unwrap().len(), JOINTS);
        for (i, rest) in bind().iter().enumerate() {
            let node = &gltf["nodes"][skin["joints"][i].as_u64().unwrap() as usize];
            for j in 0..3 {
                let at = matrices + 64 * i + 48 + 4 * j;
                assert_eq!(node["translation"][j].as_f64().unwrap() as f32, rest[j]);
                assert_eq!(
                    f32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()),
                    -rest[j]
                );
            }
        }
    }

    #[test]
    fn walking_running_and_boarding_keep_limbs_connected() {
        let rest = bind();
        for direction in [Vec3::NEG_Z, Vec3::Z, Vec3::X, Vec3::NEG_X] {
            for (run, climb) in [(0., 0.), (0.5, 0.), (1., 0.), (0., 1.)] {
                for frame in 0..100 {
                    let motion = Motion {
                        direction,
                        gait: 1.,
                        run,
                        climb,
                        phase: frame as f32 * 0.01,
                        ..default()
                    };
                    let pose = motion.pose(0.);
                    for i in [3, 4, 6, 7, 9, 10, 12, 13] {
                        let tip = pose[i].transform_point(rest[i + 1] - rest[i]);
                        assert!(tip.distance(pose[i + 1].translation) < 0.001);
                    }
                    if motion.phase < motion.stance() {
                        assert!((pose[8].translation.y - BOOT_Y).abs() < 0.0001);
                        assert_eq!(pose[8].rotation, Quat::IDENTITY);
                    }
                }
            }
        }
    }

    #[test]
    fn pilot_and_mess_chairs_keep_knees_bent_and_boots_planted() {
        for hip_drop in [0.25, 0.47] {
            let pose = Motion {
                hip_drop,
                ..default()
            }
            .pose(0.);
            assert!((pose[0].translation.y - (PELVIS.y - hip_drop)).abs() < 1e-4);
            for i in [6, 12] {
                let knee = pose[i + 1].translation;
                let boot = pose[i + 2].translation;
                assert!((boot.y - BOOT_Y).abs() < 1e-4);
                assert!(knee.z < -0.34 && boot.z < -0.4);
                assert!(pose[i - 1].translation.z < -0.25);
            }
        }
    }

    #[test]
    fn full_speed_strafing_keeps_the_boot_paths_apart() {
        for axis in [Vec3::X, Vec3::NEG_X] {
            let mut motion = Motion::default();
            for i in 0..180 {
                motion.advance(axis * (6.2 / 60.), 0., false, 0., 1. / 60.);
                if i > 60 {
                    let pose = motion.pose(1.);
                    assert!(pose[8].translation.distance(pose[14].translation) > 0.20);
                }
            }
        }
    }

    #[test]
    fn steady_stride_is_independent_of_frame_rate() {
        for fps in [30, 60, 144] {
            let mut motion = Motion::default();
            let dt = 1. / fps as f32;
            for _ in 0..fps {
                motion.advance(Vec3::NEG_Z * (1.35 * dt), 0., false, 0., dt);
            }
            assert!((motion.phase - 0.25).abs() < 0.0001);
            for _ in 0..fps {
                motion.advance(Vec3::ZERO, 0., true, 0., dt);
            }
            let airborne = motion.pose(0.);
            assert!(airborne[8].translation.y > BOOT_Y + 0.2);
            for _ in 0..(fps + 8) / 16 {
                motion.advance(Vec3::ZERO, 0., false, 0., dt);
            }
            assert!((motion.recoil - 0.103).abs() < 0.002);
            assert!(motion.pose(0.)[0].translation.y < PELVIS.y - 0.06);
        }
    }
}
