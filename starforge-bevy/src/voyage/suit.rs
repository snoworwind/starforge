//! Sol expedition suit. The skin binds 45 sibling joints in root space,
//! in metres with +Y up and -Z forward. See tools/voyage_suit.py for geometry.
use bevy::{gltf::GltfAssetLabel, mesh::skinning::SkinnedMesh, prelude::*};
use std::f32::consts::TAU;

const MODEL: &str = "voyage/suit/sol.glb";
const JOINTS: usize = 45;
pub(super) mod fingers;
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
    fingers::bind(&mut joints);
    joints
}

#[derive(Component)]
pub(super) struct Suit {
    pub(super) first_person: bool,
    pub(super) seat_drop: f32,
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
    let (root, joints) = rig(commands, materials, server, tint);
    super::eva_kit::pack(commands, joints[1], meshes, materials);
    commands.entity(root).insert(Suit {
        first_person: false,
        seat_drop: 0.,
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

fn rig(
    commands: &mut Commands,
    materials: &mut Assets<StandardMaterial>,
    server: &AssetServer,
    tint: Color,
) -> (Entity, [Entity; JOINTS]) {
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
    (root, joints)
}

mod counter;
pub(super) use counter::attend;

// Metres per left-to-left cycle, calibrated to deck walking and the
// outdoor sprint. This clock also drives footsteps and the helmet view.
pub(super) fn stride(speed: f32, climb: f32) -> f32 {
    let level = (1.08 + 0.64 * (speed - 1.35).max(0.) - 0.25 * (speed - 2.5).max(0.)).min(3.25);
    // Keep the support foot travelling at ground speed even when a
    // shortened uphill stride reaches the cadence limit.
    (level * (1. - 0.28 * climb.clamp(0., 1.))).max(speed.min(6.2) / 2.4)
}

mod eva;
mod gait;
#[cfg(test)]
mod transitions;
use eva::{FloatPose, FloatResponse};

#[derive(Default)]
struct Motion {
    response: FloatResponse,
    ascent: f32,
    phase: f32,
    direction: Vec3,
    gait: f32,
    run: f32,
    pace: f32,
    coast: f32,
    turn: f32,
    bearing: f32,
    reverse: bool,
    airborne: f32,
    floating: f32,
    harness: bool,
    gloves: f32,
    climb: f32,
    // Signed terrain rise per horizontal metre along the root's X and Z.
    slope: Vec2,
    recoil: f32,
    compression: f32,
    falling: bool,
    clearance: f32,
    right_leads: bool,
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
    fn eva(floating: f32, turn: f32, response: FloatResponse) -> Self {
        Self {
            floating,
            harness: true,
            response,
            airborne: 1. - (1. - floating).powf(13. / 8.),
            turn,
            ..Default::default()
        }
    }

    fn pose(&self, now: f32) -> [Transform; JOINTS] {
        let mut pose = [Transform::IDENTITY; JOINTS];
        let rest = bind();
        let frame = Quat::from_rotation_y(self.bearing);
        let direction = frame.inverse() * self.direction;
        let slope = (frame.inverse() * Vec3::new(self.slope.x, 0., self.slope.y)).xz();
        let incline = smooth(slope.length() / 0.2);
        let (shift, beat) = self.beat();
        let free = if self.harness { self.floating } else { 0. };
        let eva = FloatPose::new(free, self.response, now);
        let torso = eva.torso();
        let gaze = eva.gaze(self.turn);
        let sitting = (self.hip_drop / 0.25).min(1.);
        let weight = self.gait * (1. - sitting);
        // A jumping suit has no planted foot to counter the leading knee.
        // Counter-rotate the trunk during ascent, then sight the landing.
        let flight = if self.harness { 0. } else { self.airborne };
        let lead_side = if self.right_leads { -1. } else { 1. };
        let rise = self.ascent * flight;
        let sway = shift * weight;
        let reach = beat * weight;
        let rest_weight = (1. - weight) * (1. - self.airborne);
        // The walking leg vaults over a straightening knee; a runner
        // compresses over the support foot and rises during flight.
        let drive =
            ((self.pace - self.coast) / 2.4).clamp(-1., 1.) * (1. - sitting) * (-direction.z);
        let compression = ((self.phase - 0.5 * self.stance() * self.run) * TAU).cos();
        let extension = ((self.stride() * self.stance() - 0.57) / 0.228).clamp(0., 1.);
        let depth = 0.043 + 0.024 * extension + 0.006 * self.run;
        let squat = weight
            * (0.028
                + 0.032 * self.run
                + 0.011 * extension
                + depth * compression.powi(2)
                + self.climb * 0.045)
            + self.recoil;
        // Flex ahead of the support change. On a steep ascent the hips
        // sit behind the boots so the front of the greaves clears the face.
        let grade = smooth(slope.length() / 0.62);
        let steep = smooth((slope.length() - 0.82) / 0.42);
        let squat = squat.lerp(
            weight * (0.135 + 0.035 * compression.powi(2)) + self.recoil * (1. - 0.65 * steep),
            grade,
        );
        let sit_back = 0.12 * steep * smooth(-slope.y / 0.82);
        let mut hips = PELVIS
            + Vec3::new(
                -sway * (0.026 - 0.011 * self.run) - 0.054 * steep * slope.x,
                -squat - self.hip_drop,
                0.19 * self.recoil + 0.017 * drive + sit_back,
            );
        // Separate pelvic rotation, shoulder counter-rotation and wrist
        // follow-through. The supporting leg still targets a planted sole.
        let twist = (0.084 + self.run * 0.044) * reach * (-direction.z)
            + lead_side * (0.089 * flight + 0.052 * rise)
            + eva.twist();
        hips.x += rest_weight * 0.009 * (now * 0.67).sin();
        let pelvis = Quat::from_rotation_y(-twist)
            * Quat::from_rotation_z(
                0.32 * slope.x.atan() - sway * 0.045 - lead_side * 0.047 * flight,
            )
            * Quat::from_rotation_x(self.recoil * 0.58 + 0.068 * rise);
        // Extend the stride by lowering the hip before toe-off, including
        // fast strafes. Otherwise the support foot lifts on long steps.
        let mut feet = if self.harness {
            [eva.boot(rest[8]), eva.boot(rest[14])]
        } else {
            [
                self.foot(direction, rest[8], 0.),
                self.foot(direction, rest[14], 0.5),
            ]
        };
        // Bend at the hips, knees and ankles while the soles stay on the
        // floor. The higher mess seats leave less room to extend the shins.
        if sitting > 0. {
            for ((foot, pitch), ankle) in feet.iter_mut().zip([8, 14]) {
                let planted = rest[ankle] - Vec3::Z * (0.34 + 0.4 * self.hip_drop);
                *foot = foot.lerp(planted, sitting);
                *pitch *= 1. - sitting;
            }
        }
        // Apply the signed contact heights before choosing a pelvis height.
        // The downhill boot sets the reach limit; the uphill knee can flex.
        let alignment = gait::plant(&mut feet, slope);
        for (leg, (sole, _)) in [6, 12].into_iter().zip(feet) {
            let hip = hips + pelvis * (rest[leg] - PELVIS);
            let reach = rest[leg].distance(rest[leg + 1]) + rest[leg + 1].distance(rest[leg + 2])
                - 0.001
                - 0.012 * grade;
            let drop = (reach * reach - (hip - sole).with_y(0.).length_squared())
                .max(0.)
                .sqrt();
            // Round the reach limit before IK. A hard clamp straightens
            // the knee almost instantly as a running foot passes toe-off.
            let excess = hip.y - sole.y - drop;
            let blend = (0.035 + 0.045 * grade) * weight;
            hips.y -= if excess.abs() < blend {
                (excess + blend).powi(2) / (4. * blend)
            } else {
                excess.max(0.)
            };
        }
        let breath = (now * 1.91).sin() * rest_weight;
        // The EVA collar limits combined pitch and roll, leaving yaw
        // free. At the maximum helmet tilt the visor still has 26 mm of
        // radial clearance. Reserve 22 mm for neck travel, including sway
        // as the suit lifts from the deck.
        let orient = |limit, yaw, pitch, roll| {
            let tilt = Vec2::new(pitch, roll);
            let tilt = if self.harness {
                tilt.clamp_length_max(limit)
            } else {
                tilt
            };
            Quat::from_euler(EulerRot::YXZ, yaw, tilt.x, tilt.y)
        };
        let upper = orient(
            0.044 - 0.018 * rest_weight,
            torso.y
                + twist
                + self.turn * 0.134
                + 0.028 * sway
                + 0.032 * rest_weight * (now * 0.83).cos(),
            -(0.087 + self.run * 0.193) * weight * (-direction.z)
                - 1.22 * self.recoil
                - (0.116 + 0.083 * self.run) * flight
                - 0.062 * rise
                - 0.115 * drive
                - 0.167 * self.climb * (1. - incline)
                + 0.175 * slope.y.atan()
                + breath * 0.012
                + weight * (0.019 * (self.phase * 2. * TAU).sin())
                + torso.x,
            0.046 * sway - weight * direction.x * 0.108 - 0.11 * slope.x.atan()
                + self.turn * (0.042 - 0.037 * free)
                + lead_side * (0.024 * flight + 0.048 * rise)
                + torso.z,
        );
        let chest = hips + (CHEST - PELVIS) + Vec3::Y * (0.003 * breath);
        pose[0] = Transform::from_translation(hips).with_rotation(pelvis);
        pose[1] = Transform::from_translation(chest).with_rotation(upper);
        let neck = chest + upper * (NECK - CHEST);
        let head = orient(
            0.21,
            self.turn * 0.31 + rest_weight * 0.122 * (now * 0.78).sin() + gaze.y,
            0.075 * self.climb + 0.029 * (now * 1.22).cos() - self.recoil + 0.127 * rise
                - 0.048 * flight
                + gaze.x,
            sway * 0.016 - lead_side * 0.023 * rise + gaze.z,
        );
        pose[2] = Transform::from_translation(neck).with_rotation(head);
        for ((base, side), (foot, pitch)) in [(3, -1.), (9, 1.)].into_iter().zip(feet) {
            let shoulder = chest + upper * (rest[base] - CHEST);
            let grab = self.climb * (1. - incline) * (0.81 + side * sway * 0.23);
            let (arm, lower, hand) = if self.harness {
                eva.arm(upper, side)
            } else {
                // Shoulder, elbow and wrist peak in sequence. The outside
                // glove also opens away from the hip during a turn.
                let swing = side * (0.978 * reach + 0.208 * sway) * (-direction.z);
                let follow = side * (0.87 * reach + 0.49 * sway) * (-direction.z);
                let jump = side * lead_side * (0.47 * flight + 0.18 * rise) + 0.19 * rise;
                let elbow = 0.081
                    + weight * (0.31 + self.run * 0.74)
                    + 0.21 * follow
                    + self.airborne * 0.45
                    + sitting * 1.23
                    + grab * 0.73
                    + self.recoil * 1.4;
                let arm = upper
                    * Quat::from_rotation_x(
                        swing * (0.39 + self.run * 0.24) + grab
                            - elbow * 0.29
                            - self.recoil * 1.76
                            - drive * 0.07
                            + 0.45 * sitting
                            + jump
                            + rest_weight * 0.045 * (1.44 * now + side).sin(),
                    )
                    * Quat::from_rotation_z(
                        side * (0.039
                            + (self.airborne * (0.39 - 0.18 * self.ascent) + 1.24 * self.recoil)
                                * (1. - 0.75 * steep)
                            + 0.065 * (side * self.turn).max(0.)
                            + (0.14 - 0.094 * swing * swing) * self.run * weight
                            + self.climb * 0.11
                            + 0.12 * sitting
                            + 0.041 * swing.abs()),
                    );
                let lower = arm
                    * Quat::from_rotation_y(side * 0.12 * self.run * weight)
                    * Quat::from_rotation_x(elbow);
                let hand = lower
                    * Quat::from_rotation_x(-grab * 0.33 - side * sway * 0.14 + follow * 0.095)
                    * Quat::from_rotation_z(0.071 * reach + side * (self.recoil + jump * 0.18));
                if self.gloves > 0. {
                    // Raise the gloves before clipping on. Blend rotations
                    // before forward kinematics to preserve arm lengths.
                    let (a, b, c) = eva.arm(upper, side);
                    let t = smooth(self.gloves);
                    (arm.slerp(a, t), lower.slerp(b, t), hand.slerp(c, t))
                } else {
                    (arm, lower, hand)
                }
            };
            // Deep flight seats have low side controls. Lower the elbows
            // and wrists together without stretching either arm segment.
            let pilot = smooth((self.hip_drop - 0.25) / 0.22);
            let (arm, lower, hand) = if pilot > 0. {
                let reach = Quat::from_rotation_z(0.11 * side);
                let pitch = if side < 0. { 0.38 } else { 0.56 };
                (
                    arm.slerp(reach * Quat::from_rotation_x(0.51), pilot),
                    lower.slerp(reach * Quat::from_rotation_x(pitch), pilot),
                    hand.slerp(Quat::from_rotation_x(pitch + 0.36), pilot),
                )
            } else {
                (arm, lower, hand)
            };
            let elbow_at = shoulder + arm * (rest[base + 1] - rest[base]);
            let wrist = elbow_at + lower * (rest[base + 2] - rest[base + 1]);
            pose[base] = Transform::from_translation(shoulder).with_rotation(arm);
            pose[base + 1] = Transform::from_translation(elbow_at).with_rotation(lower);
            pose[base + 2] = Transform::from_translation(wrist).with_rotation(hand);

            let leg = base + 3;
            let hip = hips + pelvis * (rest[leg] - PELVIS);
            let femur = rest[leg + 1] - rest[leg];
            let tibia = rest[leg + 2] - rest[leg + 1];
            let rotation = alignment * Quat::from_rotation_x(pitch);
            let [thigh, shin, ankle] = solve_leg(hip, foot, femur, tibia, rotation);
            pose[leg..leg + 3].copy_from_slice(&[thigh, shin, ankle]);
        }
        for bone in &mut pose {
            bone.translation = frame * bone.translation;
            bone.rotation = frame * bone.rotation;
        }
        pose[2].rotation = Quat::from_rotation_y(-self.bearing * 0.74) * pose[2].rotation;
        fingers::pose(&mut pose, &rest, 0., [0.; 2], false);
        pose
    }
}

/// Two-bone solution with distinct upper/lower lengths. The knee follows
/// the projected forward axis, including on sidesteps and reverse motion.
fn solve_leg(hip: Vec3, foot: Vec3, femur: Vec3, tibia: Vec3, rotation: Quat) -> [Transform; 3] {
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
        Transform::from_translation(ankle).with_rotation(rotation),
    ]
}

// Solve in seat coordinates. The elbow pole is outboard and below the
// forearm, keeping the sleeves away from the knees and the instrument panel.
fn fly_controls(
    pose: &mut [Transform; JOINTS],
    controls: &super::ships::hotas::Controls,
    blend: f32,
) {
    let rest = bind();
    let hands = [true, false].map(|left| controls.wrist(left, super::boarding::PILOT_ROOT));
    let wrists = [0, 1].map(|i| pose[5 + i * 6].translation.lerp(hands[i].0, blend));
    let hip = pose[0].translation;
    let offsets = [3, 9].map(|i| rest[i] - PELVIS);
    // Lean the rigid torso as a single unit. Project a small forward
    // weight shift along the seat, then rotate around the pelvis. Each
    // correction moves both shoulders together. Keep some elbow flex.
    let reach = controls.reach() * blend;
    let mut shift = Vec3::NEG_Z * 0.105 * reach;
    let mut torso = pose[1].rotation * Quat::from_rotation_x(-blend * 0.23 - reach * 0.72);
    let arm = rest[3].distance(rest[4]) + rest[4].distance(rest[5]);
    let limit = arm - 0.018 * blend;
    for _ in 0..14 {
        let mut solved = true;
        for i in 0..2 {
            let offset = torso * offsets[i];
            let delta = wrists[i] - hip - shift - offset;
            let excess = delta.length() - limit;
            if excess < 0.0001 {
                continue;
            }
            solved = false;
            let axis = offset.cross(delta.normalize());
            let gain = excess / (axis.length_squared() + 0.054);
            let tilt = (axis * gain).clamp_length_max(0.25);
            torso = Quat::from_scaled_axis(tilt) * torso;
            let step = delta.normalize() * gain;
            shift = (shift + step * Vec3::new(0.018, 0., 0.054))
                .clamp(Vec3::new(-0.085, 0., -0.235), Vec3::new(0.085, 0., 0.));
        }
        if solved {
            break;
        }
    }
    pose[0].translation += shift;
    pose[1].translation = hip + shift + torso * (CHEST - PELVIS);
    pose[1].rotation = torso;
    // The pelvis can move forward on the cushion, never the boot soles.
    for leg in [6, 12] {
        let foot = pose[leg + 2];
        let bones = solve_leg(
            pose[leg].translation + shift,
            foot.translation,
            rest[leg + 1] - rest[leg],
            rest[leg + 2] - rest[leg + 1],
            foot.rotation,
        );
        pose[leg..leg + 3].copy_from_slice(&bones);
    }
    for (i, (base, side)) in [(3, -1.), (9, 1.)].into_iter().enumerate() {
        let rotation = hands[i].1;
        let humerus = rest[base + 1] - rest[base];
        let radius = rest[base + 2] - rest[base + 1];
        let (a, b) = (humerus.length(), radius.length());
        let shoulder = hip + shift + torso * offsets[i];
        let dir = (wrists[i] - shoulder).normalize_or(Vec3::NEG_Z);
        // If a future cockpit puts a switch out of range, stop short.
        // Never manufacture reach by moving a shoulder off the ribcage.
        let d = wrists[i]
            .distance(shoulder)
            .clamp((a - b).abs() + 0.001, a + b - 0.001);
        let wrist = shoulder + dir * d;
        let along = (a * a - b * b + d * d) / (2. * d);
        let pole = Vec3::new(0.45 * side, -1., 0.6);
        let elbow = shoulder
            + dir * along
            + (pole - dir * pole.dot(dir)).normalize_or(Vec3::X * side)
                * (a * a - along * along).max(0.).sqrt();
        for (i, from, to, bone) in [
            (base, shoulder, elbow, humerus),
            (base + 1, elbow, wrist, radius),
        ] {
            let initial = pose[i].rotation;
            pose[i].translation = from;
            pose[i].rotation =
                Quat::from_rotation_arc(initial * bone.normalize(), (to - from).normalize())
                    * initial;
        }
        pose[base + 2].translation = wrist;
        pose[base + 2].rotation = pose[base + 2].rotation.slerp(rotation, blend);
    }
    fingers::pose(pose, &rest, blend, hands.map(|h| h.2), controls.dual);
}

/// Run after writing the root transform. An occluded EVA suit still
/// integrates its motion when the camera retreats into the helmet.
pub(super) fn animate(
    time: Res<Time>,
    flight: Option<Res<super::Flight>>,
    mut pilots: Query<(
        &Transform,
        &Visibility,
        &mut Suit,
        Option<&super::formation::Remote>,
        Option<&super::formation::Aboard>,
    )>,
    mut joints: Query<&mut Transform, Without<Suit>>,
) {
    let dt = time.delta_secs().clamp(0.0001, 0.1);
    for (root, visibility, mut pilot, remote, member) in &mut pilots {
        let now = time.elapsed_secs() + remote.map_or(0., super::formation::Remote::idle_offset);
        let remote = remote.is_some();
        let hidden = *visibility == Visibility::Hidden;
        let local = flight.as_deref().filter(|_| !remote).map(|f| &f.boarding);
        let phase = local.and_then(|b| b.gait_phase());
        if hidden && !pilot.floating && phase.is_none() {
            pilot.previous = None;
            continue;
        }
        // A turn of the hull must not turn a stationary crew member's hips
        // or make them start walking. Compare only deck-relative poses.
        let (point, rotation, hip_drop) = member.map_or(
            (root.translation, root.rotation, pilot.seat_drop),
            super::formation::Aboard::pose,
        );
        let current = (point, rotation);
        let previous = pilot.previous.replace(current).filter(|&(last, old)| {
            last.distance_squared(point) < 4.
                // Sitting and standing are changes of support, not a sprint
                // across the intervening aisle.
                && (member.is_none() || (hip_drop == 0. && pilot.motion.hip_drop == 0.
                    && (rotation * Vec3::Y).y > 0.99 && (old * Vec3::Y).y > 0.99))
        });
        let yaw = previous.map_or(0., |(_, old)| {
            let direction = old.inverse() * (rotation * Vec3::NEG_Z);
            (-direction.x).atan2(-direction.z)
        });
        if pilot.floating {
            let mut response = pilot.motion.response;
            let velocity = rotation.inverse() * pilot.velocity;
            let winding = local.is_some_and(|b| b.eva_winding());
            let braking = local.is_some_and(|b| b.eva_braking());
            let tension = local.and_then(|b| b.eva_reel()).map_or(0., |r| r.tension);
            response.follow(velocity, yaw, braking, winding, tension, dt);
            let turn = pilot
                .motion
                .turn
                .lerp((yaw / dt * 0.33).clamp(-1., 1.), 1. - (-13. * dt).exp());
            let mut free = pilot.motion.floating.lerp(1., 1. - (-8. * dt).exp());
            // At the inboard end of the pressure lock the boots follow
            // the door cycle down to the deck before the rail is removed.
            if let Some(b) = local
                && b.eva_opening() < 1.
                && b.eva_socket()
                    .is_some_and(|end| b.eva_segment(0, end).is_none())
            {
                free = free.min(b.eva_opening());
            }
            pilot.motion = Motion::eva(free, turn, response);
        } else {
            if hip_drop > 0. || pilot.motion.hip_drop > 0. {
                pilot.motion = Motion::default()
            } else if pilot.motion.harness {
                pilot.motion = Motion {
                    gloves: 1.,
                    ..default()
                };
            } else if let Some((last, _)) = previous {
                // Camera motion also moves remote roots. A stationary teammate
                // must keep a true zero velocity when the observer walks past.
                let delta = rotation.inverse()
                    * if remote || pilot.velocity.length_squared() > 1e-6 {
                        pilot.velocity * dt
                    } else {
                        point - last
                    };
                let (air, board) = (pilot.airborne, pilot.boarding);
                pilot.motion.advance(delta, yaw, air, board, dt);
            } else {
                pilot.motion = Motion::default();
            }
            pilot.motion.hip_drop = hip_drop;
            pilot.motion.slope = if pilot.airborne || hip_drop > 0. {
                Vec2::ZERO
            } else {
                local.map_or(Vec2::ZERO, |b| b.foot_slope())
            };
            let prepare = local.map_or(0., |b| b.eva_prepare());
            pilot.motion.prepare(prepare, dt);
            if let Some(phase) = phase {
                pilot.motion.phase = phase;
            }
            if pilot.airborne
                && let Some(b) = local
            {
                pilot.motion.extend(b.jump_height, b.velocity.y);
            }
        }
        if hidden {
            continue;
        }
        let mut pose = pilot.motion.pose(now);
        if pilot.first_person
            && !remote
            && !pilot.floating
            && hip_drop > 0.25
            && let Some(f) = flight.as_deref()
            && f.cockpit
            && f.boarding.place().is_none()
        {
            fly_controls(&mut pose, &f.hotas, smooth((hip_drop - 0.25) / 0.22));
        }
        if pilot.first_person {
            // Neck is a sibling of the limb joints. Retract the entire
            // helmet into the chest without affecting arms or other suits.
            pose[2] =
                Transform::from_translation(pose[1].translation).with_scale(Vec3::splat(0.0001));
        }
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
pub(super) fn eva_skin(
    floating: f32,
    turn: f32,
    now: f32,
    thrust: Vec3,
    returning: bool,
    tension: f32,
) -> [Mat4; JOINTS] {
    let mut response = FloatResponse::default();
    for _ in 0..4 {
        response.follow(thrust, 0., false, returning, tension, 0.075);
    }
    let motion = Motion::eva(floating, turn, response);
    let pose = motion.pose(now);
    let rest = bind();
    std::array::from_fn(|i| pose[i].to_matrix() * Mat4::from_translation(-rest[i]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helmet_view_keeps_drift_and_knee_fold_on_return_to_third_person() {
        let mut app = App::new();
        let mut time = Time::<()>::default();
        time.advance_by(std::time::Duration::from_millis(20));
        app.insert_resource(time).add_systems(Update, animate);
        let mut actor = |visibility| {
            let joints = std::array::from_fn(|_| app.world_mut().spawn(Transform::IDENTITY).id());
            app.world_mut()
                .spawn((
                    Transform::IDENTITY,
                    visibility,
                    Suit {
                        first_person: false,
                        seat_drop: 0.,
                        airborne: true,
                        floating: true,
                        velocity: Vec3::new(2., -2., -3.),
                        boarding: 0.,
                        joints,
                        previous: None,
                        motion: default(),
                    },
                ))
                .id()
        };
        let helmet = actor(Visibility::Hidden);
        let chase = actor(Visibility::Inherited);
        for _ in 0..50 {
            app.update();
        }
        app.world_mut()
            .entity_mut(helmet)
            .insert(Visibility::Inherited);
        app.world_mut()
            .get_mut::<Suit>(helmet)
            .unwrap()
            .first_person = true;
        app.update();
        let bones = |id| app.world().get::<Suit>(id).unwrap().joints;
        for (i, (a, b)) in bones(helmet).into_iter().zip(bones(chase)).enumerate() {
            let tf = app.world().get::<Transform>(a).unwrap();
            if i == 2 {
                assert!(tf.scale.max_element() < 0.001);
            } else {
                assert_eq!(Some(tf), app.world().get::<Transform>(b));
            }
        }
        app.world_mut()
            .get_mut::<Suit>(helmet)
            .unwrap()
            .first_person = false;
        app.update();
        let suit = |id| app.world().get::<Suit>(id).unwrap();
        assert!(suit(helmet).motion.floating > 0.99);
        for (&a, &b) in suit(helmet).joints.iter().zip(&suit(chase).joints) {
            assert_eq!(
                app.world().get::<Transform>(a),
                app.world().get::<Transform>(b)
            );
        }
    }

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
    fn grip_and_button_reach_keep_both_arm_lengths() {
        let rest = bind();
        let mut controls = super::super::ships::hotas::Controls::default();
        for dual in [true, false] {
            controls.dual = dual;
            for axes in [
                Vec3::ZERO,
                Vec3::ONE,
                Vec3::new(0., -1., -1.),
                Vec3::new(1., -1., 1.),
                Vec3::new(0., 1., -1.),
            ] {
                for id in 0..super::super::console::COUNT {
                    for step in 0..=18 {
                        let t = step as f32 * 0.04;
                        controls.sample = Some((axes, Some((id, t))));
                        controls.step(0., None);
                        let mut pose = Motion {
                            hip_drop: 0.47,
                            ..default()
                        }
                        .pose(0.);
                        fly_controls(&mut pose, &controls, 1.);
                        for base in [3, 9] {
                            let socket =
                                pose[1].translation + pose[1].rotation * (rest[base] - CHEST);
                            assert!(socket.distance(pose[base].translation) < 1e-5);
                            assert!(pose[0].translation.distance(pose[1].translation) < 0.128);
                            for j in base..base + 2 {
                                let tip = pose[j].translation
                                    + pose[j].rotation * (rest[j + 1] - rest[j]);
                                assert!(tip.distance(pose[j + 1].translation) < 1e-5);
                            }
                            assert!(
                                pose[base + 2].translation.distance(
                                    controls
                                        .wrist(base == 3, super::super::boarding::PILOT_ROOT)
                                        .0
                                ) < 1e-5,
                                "miss at {id} t={t} arm={base} axes={axes:?} dual={dual}"
                            );
                        }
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
                let wrist = pose[i - 1].translation;
                assert!(wrist.z < -0.25);
                if hip_drop > 0.4 {
                    assert!((0.44..0.58).contains(&wrist.y));
                    assert!((0.27..0.39).contains(&wrist.x.abs()));
                }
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

    #[test]
    fn unpowered_drift_keeps_moving_without_translating_the_root() {
        let suit = Motion::eva(1., 0., FloatResponse::default());
        let start = suit.pose(0.);
        let mut travel = [0_f32; JOINTS];
        for i in 1..240 {
            let current = suit.pose(i as f32 / 30.);
            for (joint, max) in travel.iter_mut().enumerate() {
                *max = max.max(
                    current[joint]
                        .translation
                        .distance(start[joint].translation),
                );
            }
        }
        assert_eq!(travel[0], 0.);
        for joint in [5, 8, 11, 14] {
            assert!(travel[joint] > 0.06, "stationary limb {joint}: {travel:?}");
        }
        assert!(travel[2] > 0.008);
    }

    #[test]
    fn drift_bracing_tracks_real_load_and_settles_across_frame_rates() {
        let rest = bind();
        let mut poses = Vec::new();
        for fps in [10, 30, 60, 144] {
            let mut response = FloatResponse::default();
            let dt = 1. / fps as f32;
            for _ in 0..fps {
                response.follow(Vec3::X * 5., 0., false, false, 1700., dt);
            }
            assert!(response.brace() > 0.99);
            let loaded = Motion::eva(1., 0., response).pose(0.3);
            for _ in 0..fps {
                response.follow(Vec3::ZERO, 0., false, true, 0., dt);
            }
            assert!(response.haul > 0.99 && response.load < 0.001);
            for _ in 0..2 * fps {
                response.follow(Vec3::ZERO, 0., false, false, 0., dt);
            }
            assert!(response.brace() < 0.001 && response.trail.length() < 0.001);
            let relaxed = Motion::eva(1., 0., response).pose(0.3);
            assert!(loaded[8].translation.distance(relaxed[8].translation) > 0.03);
            assert!(loaded[11].translation.distance(relaxed[11].translation) > 0.04);
            for i in [3, 4, 6, 7, 9, 10, 12, 13] {
                let end = loaded[i].transform_point(rest[i + 1] - rest[i]);
                assert!(end.distance(loaded[i + 1].translation) < 0.0001);
            }
            poses.push(loaded);
        }
        for pair in poses.windows(2) {
            for (a, b) in pair[0].iter().zip(pair[1]) {
                assert!(a.translation.distance(b.translation) < 0.00001);
            }
        }
    }
}
