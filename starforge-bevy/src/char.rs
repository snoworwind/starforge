//! Original voxel humanoids with a small articulated rig and role-specific gear.

use crate::save::Appearance;
use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NpcRole {
    Settler,
    Miner,
    Engineer,
    Botanist,
    Cartographer,
    Traveler,
}

impl NpcRole {
    pub const SHOWCASE: [Self; 5] = [
        Self::Settler,
        Self::Miner,
        Self::Engineer,
        Self::Botanist,
        Self::Cartographer,
    ];

    pub(crate) fn from_seed(seed: u32) -> Self {
        match seed % 5 {
            0 => Self::Settler,
            1 => Self::Miner,
            2 => Self::Engineer,
            3 => Self::Botanist,
            _ => Self::Cartographer,
        }
    }

    fn emblem(self) -> Color {
        match self {
            Self::Settler => Color::srgb_u8(0xd4, 0x91, 0x45),
            Self::Miner => Color::srgb_u8(0xe5, 0xa9, 0x39),
            Self::Engineer => Color::srgb_u8(0x42, 0xb7, 0xc7),
            Self::Botanist => Color::srgb_u8(0x67, 0xb8, 0x69),
            Self::Cartographer => Color::srgb_u8(0x9d, 0x83, 0xd8),
            Self::Traveler => Color::srgb_u8(0x55, 0xb5, 0xe8),
        }
    }
}

#[derive(Resource)]
pub struct NpcArt {
    fabric: Handle<StandardMaterial>,
}

pub(crate) fn setup_npc_art(
    mut commands: Commands,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    commands.insert_resource(NpcArt {
        fabric: materials.add(StandardMaterial {
            perceptual_roughness: 0.74,
            metallic: 0.055,
            reflectance: 0.21,
            ..default()
        }),
    });
}

/// A role in the old API: body-part entities now refer to rig joints.
pub struct HumanoidParts {
    pub root: Entity,
    pub head: Entity,
    pub torso: Entity,
    pub arm_l: Entity,
    pub arm_r: Entity,
    pub leg_l: Entity,
    pub leg_r: Entity,
    elbows: [Entity; 2],
    knees: [Entity; 2],
    boots: [Entity; 2],
    eyes: Entity,
}

#[derive(Component)]
pub struct NpcRig {
    head: Entity,
    torso: Entity,
    arm_l: Entity,
    arm_r: Entity,
    leg_l: Entity,
    leg_r: Entity,
    elbows: [Entity; 2],
    knees: [Entity; 2],
    boots: [Entity; 2],
    eyes: Entity,
    role: NpcRole,
    phase: f32,
    motion: Motion,
    gaze: Vec2,
    feet_at_rest: bool,
    wave_time: f32,
    near: bool,
    tool_origin: Option<Vec3>,
}

impl NpcRig {
    pub fn head_entity(&self) -> Entity {
        self.head
    }

    pub fn arm_l_entity(&self) -> Entity {
        self.arm_l
    }

    pub(crate) fn tool_origin(&self) -> Option<Vec3> {
        self.tool_origin
    }

    pub fn arm_r_entity(&self) -> Entity {
        self.arm_r
    }
}

#[derive(Clone)]
struct Palette {
    skin: Color,
    hair: Color,
    coat: Color,
    trim: Color,
    pants: Color,
    boots: Color,
    dark: Color,
    eye: Color,
    role: Color,
}

fn parse_color(hex: &str, fallback: [u8; 3]) -> Color {
    let value = hex.trim().trim_start_matches('#');
    let rgb = u32::from_str_radix(value, 16)
        .ok()
        .filter(|_| value.len() == 6);
    let (r, g, b) = rgb
        .map(|v| ((v >> 16) as u8, (v >> 8) as u8, v as u8))
        .unwrap_or((fallback[0], fallback[1], fallback[2]));
    Color::srgb_u8(r, g, b)
}

fn make_palette(appearance: &Appearance, role: NpcRole) -> Palette {
    Palette {
        skin: parse_color(&appearance.skin, [216, 174, 133]),
        hair: parse_color(&appearance.hair, [67, 48, 35]),
        coat: parse_color(&appearance.suit, [68, 90, 108]),
        trim: parse_color(&appearance.trim, [53, 176, 190]),
        pants: parse_color(&appearance.pants, [48, 58, 66]),
        boots: parse_color(&appearance.boots, [35, 36, 37]),
        dark: Color::srgb_u8(35, 41, 45),
        eye: Color::srgb_u8(27, 33, 38),
        role: role.emblem(),
    }
}

/// Assemble all clothing and equipment on the same joint into one indexed
/// surface. The palette lives in vertex colours, so every avatar can share
/// one material while retaining the colours selected in the character editor.
#[derive(Default)]
struct JointMesh {
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    colours: Vec<[f32; 4]>,
    indices: Vec<u32>,
}

impl JointMesh {
    fn finish(self) -> Mesh {
        Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::RENDER_WORLD,
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, self.positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, self.normals)
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, self.colours)
        .with_inserted_indices(Indices::U32(self.indices))
    }
}

fn joint(commands: &mut Commands, parent: Entity, position: Vec3) -> Entity {
    commands
        .spawn((
            Transform::from_translation(position),
            Visibility::default(),
            ChildOf(parent),
            crate::InGame,
        ))
        .id()
}

fn enamel(rgb: u32) -> Color {
    Color::srgb_u8((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

mod head;
mod limbs;
mod portrait;
pub(crate) use portrait::Portrait;
mod torso;
mod voxel;
use voxel::Vox;

fn build_body(
    commands: &mut Commands,
    art: &NpcArt,
    root: Entity,
    meshes: &mut Assets<Mesh>,
    appearance: &Appearance,
    role: NpcRole,
) -> HumanoidParts {
    let palette = make_palette(appearance, role);
    let torso = joint(commands, root, Vec3::new(0.0, 1.02, 0.0));
    let head = joint(commands, root, Vec3::new(0.0, 1.554, 0.0));
    let arm_l = joint(commands, torso, Vec3::new(-0.35, 0.27, 0.0));
    let arm_r = joint(commands, torso, Vec3::new(0.35, 0.27, 0.0));
    let leg_l = joint(commands, root, Vec3::new(-0.15, 0.82, 0.0));
    let leg_r = joint(commands, root, Vec3::new(0.15, 0.82, 0.0));

    let elbows = [arm_l, arm_r].map(|a| joint(commands, a, Vec3::NEG_Y * 0.30));
    let knees = [leg_l, leg_r].map(|l| joint(commands, l, Vec3::NEG_Y * BONE));
    let boots = knees.map(|k| joint(commands, k, Vec3::NEG_Y * BONE));
    let eyes = joint(commands, head, Vec3::new(0., 0.025, 0.225));
    let mut eye_mesh = JointMesh::default();
    let mut torso_mesh = JointMesh::default();
    let mut head_mesh = JointMesh::default();
    torso::model(&mut torso_mesh, &palette, role);
    let limbs::Limbs {
        sleeve,
        thigh,
        shin,
        boot,
        arms,
    } = limbs::outfit(&palette, role);
    head::model(&mut head_mesh, &mut eye_mesh, &palette, appearance, role);
    let [left_arm, right_arm] = arms;
    for (joints, surface) in [
        ([arm_l, arm_r], sleeve),
        ([leg_l, leg_r], thigh),
        (knees, shin),
        (boots, boot),
    ] {
        let mesh = meshes.add(surface.finish());
        for bone in joints {
            commands
                .entity(bone)
                .insert((Mesh3d(mesh.clone()), MeshMaterial3d(art.fabric.clone())));
        }
    }
    for (bone, mesh) in [
        (head, head_mesh),
        (torso, torso_mesh),
        (eyes, eye_mesh),
        (elbows[0], left_arm),
        (elbows[1], right_arm),
    ] {
        commands.entity(bone).insert((
            Mesh3d(meshes.add(mesh.finish())),
            MeshMaterial3d(art.fabric.clone()),
        ));
    }

    HumanoidParts {
        root,
        head,
        torso,
        arm_l,
        arm_r,
        leg_l,
        leg_r,
        eyes,
        elbows,
        knees,
        boots,
    }
}

pub fn spawn_humanoid(
    commands: &mut Commands,
    art: &NpcArt,
    meshes: &mut Assets<Mesh>,
    appearance: &Appearance,
    pos: Vec3,
    yaw: f32,
    role: NpcRole,
) -> HumanoidParts {
    let seed = (pos.x.floor() as i32 as u32).wrapping_mul(31)
        ^ (pos.z.floor() as i32 as u32).wrapping_mul(57);
    let phase = (seed % 1000) as f32 * 0.006283;
    let root = commands
        .spawn((
            Transform::from_translation(pos).with_rotation(Quat::from_rotation_y(yaw)),
            Visibility::default(),
            crate::InGame,
        ))
        .id();
    let parts = build_body(commands, art, root, meshes, appearance, role);
    commands.entity(root).insert(NpcRig {
        head: parts.head,
        torso: parts.torso,
        arm_l: parts.arm_l,
        arm_r: parts.arm_r,
        leg_l: parts.leg_l,
        leg_r: parts.leg_r,
        role,
        phase,
        elbows: parts.elbows,
        knees: parts.knees,
        boots: parts.boots,
        eyes: parts.eyes,
        motion: Motion::new(pos),
        gaze: Vec2::ZERO,
        feet_at_rest: false,
        wave_time: 2.0,
        near: false,
        tool_origin: None,
    });
    parts
}

pub fn spawn_villager(
    commands: &mut Commands,
    art: &NpcArt,
    meshes: &mut Assets<Mesh>,
    appearance: &Appearance,
    pos: Vec3,
    yaw: f32,
    village_seed: u32,
) -> HumanoidParts {
    let parts = spawn_humanoid(
        commands,
        art,
        meshes,
        appearance,
        pos,
        yaw,
        NpcRole::from_seed(village_seed),
    );
    commands.entity(parts.root).insert(VillageResident);
    parts
}

#[derive(Component)]
pub(crate) struct VillageResident;

// The boot mesh drops two voxels below its ankle. Solve down to the
// actual tread, leaving enough extension for the final running toe-off.
const BONE: f32 = 0.3975;
const SOLE: f32 = 0.05;

struct Motion {
    last: Vec3,
    travel: Vec3,
    cycle: f32,
    gait: f32,
    run: f32,
    airborne: f32,
    landing: f32,
    was_airborne: bool,
    actions: Actions,
}

#[derive(Default)]
struct Actions {
    crouch: f32,
    thrust: f32,
    swim: f32,
    aim: f32,
    talk: f32,
}

impl Actions {
    fn advance(&mut self, local: Option<&crate::player::Player>, talking: bool, dt: f32) {
        let weight = 1. - (-dt * 14.).exp();
        let ease = |value: &mut f32, goal: bool| *value += (f32::from(goal) - *value) * weight;
        ease(&mut self.crouch, local.is_some_and(|p| p.precision_walk));
        ease(
            &mut self.thrust,
            local.is_some_and(|p| p.jet_entity.is_some()),
        );
        ease(&mut self.swim, local.is_some_and(|p| p.in_liquid));
        ease(&mut self.aim, local.is_some_and(|p| p.firing_laser()));
        ease(&mut self.talk, talking);
    }
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

impl Motion {
    fn new(pos: Vec3) -> Self {
        Self {
            last: pos,
            travel: Vec3::Z,
            cycle: 0.,
            gait: 0.,
            run: 0.,
            airborne: 0.,
            landing: 0.,
            was_airborne: false,
            actions: Actions::default(),
        }
    }

    fn advance(&mut self, pos: Vec3, orientation: Quat, dt: f32, airborne: Option<bool>) {
        let d = pos - self.last;
        if !d.is_finite() || d.length_squared() > 9.0 {
            *self = Self::new(pos);
            return;
        }
        self.last = pos;
        let flight = airborne.unwrap_or(d.y.abs() > dt * 2.3);
        if !flight && self.was_airborne {
            self.landing = self.airborne * 0.086;
        }
        self.was_airborne = flight;
        self.airborne += (f32::from(flight) - self.airborne) * (1. - (-dt * 16.).exp());
        self.landing *= (-dt * 11.).exp();
        let flat = Vec3::new(d.x, 0., d.z);
        let distance = flat.length();
        let speed = distance / dt.max(0.0001);
        let walk = smooth(speed / 1.05) * (1. - self.airborne);
        self.gait += (walk - self.gait) * (1. - (-dt * 13.).exp());
        self.run += (smooth((speed - 2.4) / 3.2) - self.run) * (1. - (-dt * 7.).exp());
        if distance > 0.0001 && !flight {
            let dir = orientation.inverse() * (flat / distance);
            self.travel = self.travel.lerp(
                dir,
                if self.gait < 0.12 {
                    1.
                } else {
                    1. - (-dt * 18.).exp()
                },
            );
            self.cycle = (self.cycle + distance / self.stride()).fract();
        }
    }

    fn stride(&self) -> f32 {
        1.1 + 0.56 * self.run
    }

    fn hip(&self) -> f32 {
        let compression = (self.cycle * std::f32::consts::TAU).cos().powi(2);
        0.82 - self.gait * (0.018 + compression * 0.05) - self.landing - 0.125 * self.actions.crouch
    }

    /// The planted foot moves back by the exact distance covered by the root.
    /// Swing starts and ends at that same velocity (cubic Hermite return).
    fn target(&self, side: usize) -> (Vec3, f32) {
        let phase = (self.cycle + side as f32 * 0.5).fract();
        let support = 0.52 - 0.16 * self.run;
        let swing = ((phase - support) / (1.0 - support)).clamp(0., 1.);
        let along = (support * 0.5 - phase + smooth(swing)) * self.stride();
        let lift = (swing * std::f32::consts::PI).sin().powi(2);
        let foot = self.travel * (along * self.gait)
            + Vec3::Y * (SOLE + lift * self.gait * (0.13 + 0.085 * self.run));
        let air = if side == 0 {
            Vec3::new(0., 0.286, 0.12)
        } else {
            Vec3::new(0., 0.183, -0.147)
        };
        let air = air.lerp(Vec3::new(0., 0.18, -0.29), self.actions.thrust);
        let pitch = (0.47 - swing * 0.65) * lift * self.gait + self.airborne * 0.26;
        (foot.lerp(air, self.airborne), pitch)
    }
}

/// Analytic two-bone solve in root space. The knee points forward even on
/// strafes. Counter-rotate the ankle to keep both soles level in support.
fn leg_pose(hip: f32, target: Vec3, pitch: f32) -> [Quat; 3] {
    let line = (target - Vec3::Y * hip).clamp_length_max(BONE * 2.);
    let axis = line.normalize_or(Vec3::NEG_Y);
    let forward = (Vec3::Z - axis * axis.z).normalize_or(Vec3::X);
    let knee = line * 0.5 + forward * (BONE * BONE - line.length_squared() * 0.25).max(0.).sqrt();
    let thigh = Quat::from_rotation_arc(Vec3::NEG_Y, knee.normalize_or(Vec3::NEG_Y));
    let shin = Quat::from_rotation_arc(Vec3::NEG_Y, (line - knee).normalize_or(Vec3::NEG_Y));
    [
        thigh,
        thigh.inverse() * shin,
        shin.inverse() * Quat::from_rotation_x(pitch),
    ]
}

/// Torso lean, head pitch and relative shoulder/elbow bends in radians.
#[derive(Default, Debug, PartialEq)]
struct Gesture {
    lean: f32,
    nod: f32,
    shoulder: [f32; 2],
    bend: [f32; 2],
    roll: [f32; 2],
}

fn job_pose(role: NpcRole, t: f32, weight: f32) -> Gesture {
    let beat = t.rem_euclid(6.5);
    let w = weight * smooth(beat / 0.85) * smooth((3.6 - beat) / 0.9);
    let pulse = (beat * 6.4).sin() * w;
    let mut pose = Gesture::default();
    match role {
        NpcRole::Settler => {
            // Cradle a parcel and shift it higher.
            pose.shoulder = [-0.12 * w, -0.22 * w];
            pose.bend = [0.8 * w, 1.18 * w + 0.08 * pulse];
            pose.nod = 0.19 * w;
            pose.roll = [0.16 * w, -0.14 * w];
        }
        NpcRole::Miner => {
            // Test the hammer's balance in two low arcs.
            pose.bend[1] = 0.68 * w + 0.36 * pulse;
            pose.shoulder[1] = -0.22 * w + 0.14 * pulse;
            pose.lean = 0.12 * w;
            pose.nod = 0.18 * w;
        }
        NpcRole::Engineer => {
            // Reach for the comms set with the free hand.
            pose.shoulder[0] = -0.47 * w;
            pose.bend = [2.18 * w + 0.07 * pulse, 0.39 * w];
            pose.roll[0] = 0.18 * w;
            pose.nod = 0.13 * w + 0.05 * pulse;
        }
        NpcRole::Botanist => {
            // Tilt and check the specimen.
            pose.lean = 0.16 * w;
            pose.nod = 0.31 * w;
            pose.shoulder[1] = -0.54 * w;
            pose.bend[1] = 0.76 * w + 0.09 * pulse;
            pose.roll[1] = -0.13 * w + 0.06 * pulse;
        }
        NpcRole::Cartographer => {
            // Raise the chart, then sight the horizon.
            pose.bend = [0.69 * w, 1.36 * w];
            pose.shoulder[1] = -0.69 * w;
            pose.roll = [0.18 * w, -0.19 * w];
            pose.nod = (0.42 - 0.54 * smooth((beat - 1.8) * 2.)) * w;
        }
        NpcRole::Traveler => {}
    }
    pose
}

fn greeting(t: f32) -> f32 {
    smooth(t / 0.37) * smooth((1.86 - t) / 0.43)
}

pub fn npc_animation_system(
    time: Res<Time>,
    quests: Option<Res<crate::quests::Quests>>,
    player: Query<&crate::player::Player>,
    mut rigs: Query<(
        Entity,
        &mut NpcRig,
        &mut Transform,
        &Visibility,
        Has<VillageResident>,
        Has<crate::horizon_hud::LocalEmoteTarget>,
    )>,
    mut bones: Query<&mut Transform, Without<NpcRig>>,
) {
    let dt = time.delta_secs().clamp(0., 0.1);
    if dt <= 0. {
        return;
    }
    let player = player.single().ok().filter(|p| !p.dead);
    let speaker = quests
        .as_deref()
        .filter(|q| q.side_dialog.is_some())
        .and_then(|q| q.villager);
    for (entity, mut rig, mut root, visibility, resident, local) in &mut rigs {
        let pilot = if local { player } else { None };
        if let Some(p) = pilot {
            root.translation = p.pos.as_vec3();
            root.rotation = Quat::from_rotation_y(p.yaw + std::f32::consts::PI);
        }
        if *visibility == Visibility::Hidden {
            rig.tool_origin = None;
            rig.motion.last = root.translation;
            continue;
        }
        let now = time.elapsed_secs() + rig.phase;
        let t = now * 1.76;
        let mut gaze = Vec2::new((now * 0.63).sin() * 0.13, (t * 0.44).sin() * 0.043);
        let mut attention = 0.;
        if resident && let Some(p) = player {
            let offset = p.eye() - root.translation - Vec3::Y * 1.577;
            let distance = offset.length();
            if distance < 10.0 && distance > 0.12 {
                let relative = root.rotation.inverse() * offset;
                let yaw = relative.x.atan2(relative.z);
                // Turn only the resident's facing, never the interaction point.
                if distance < 4.5 && yaw.abs() > 0.35 {
                    root.rotate_y((yaw - yaw.signum() * 0.35).clamp(-dt * 2.8, dt * 2.8));
                }
                attention = smooth((10.0 - distance) / 3.5);
                let pitch = -relative.y.atan2(relative.xz().length());
                gaze = gaze.lerp(
                    Vec2::new(yaw.clamp(-0.87, 0.87), pitch.clamp(-0.47, 0.45)),
                    attention,
                );
                if !rig.near && distance < 5.7 && yaw.abs() < 0.84 {
                    rig.wave_time = 0.;
                    rig.near = true;
                }
            }
            if distance > 8.0 {
                rig.near = false;
            }
        } else if local && let Some(p) = player {
            gaze = Vec2::new(0., (-p.pitch).clamp(-0.56, 0.52));
        }
        rig.wave_time = (rig.wave_time + dt).min(2.0);

        let air = if local {
            player.map(|p| !p.on_ground && !p.in_liquid)
        } else {
            None
        };
        rig.motion.advance(root.translation, root.rotation, dt, air);
        rig.motion
            .actions
            .advance(pilot, speaker == Some(entity), dt);
        let a = &rig.motion.actions;
        let wave = greeting(rig.wave_time) * (1. - a.talk);
        // Most village residents stand still. After settling the last stride,
        // preserve both planted legs and skip six transform writes per frame.
        let at_rest =
            rig.motion.gait + rig.motion.airborne + rig.motion.landing + a.crouch + a.swim < 0.0001;
        let solve_legs = !at_rest || !rig.feet_at_rest;
        rig.feet_at_rest = at_rest;
        let motion = &rig.motion;
        let a = &motion.actions;
        let hip = motion.hip();
        let stroke = (now * 4.7).sin();
        let mut tool_origin = None;
        let gait = motion.gait;
        let stride = (motion.cycle * std::f32::consts::TAU).cos() * gait;
        let airborne = motion.airborne;
        let work = job_pose(
            rig.role,
            now,
            (1.0 - gait) * (1.0 - attention) * (1.0 - wave),
        );
        let sway = stride * 0.079;
        let leaning = work.lean
            + gait * (0.08 + motion.run * 0.09)
            + motion.landing
            + 0.18 * a.crouch
            + 0.13 * a.thrust
            + 0.42 * a.swim
            - 0.07 * a.aim;
        let breath = t.sin() * (1.0 - gait) * 0.009;
        let chest = Quat::from_euler(
            EulerRot::YXZ,
            sway,
            leaning,
            (t * 0.5).sin() * 0.012 + stride * 0.029,
        );
        let torso_pos = Vec3::new(stride * 0.018, hip + 0.20 + breath, 0.);
        if let Ok(mut torso) = bones.get_mut(rig.torso) {
            torso.translation = torso_pos;
            torso.rotation = chest;
        }
        for i in 0..2 {
            let sign = if i == 0 { -1.0 } else { 1.0 };
            if solve_legs {
                let (foot, pitch) = motion.target(i);
                let kick = Vec3::new(
                    0.,
                    0.25 + stroke * sign * 0.11,
                    -0.27 + sign * stroke * 0.11,
                );
                let angles = leg_pose(hip, foot.lerp(kick, a.swim), pitch + 0.56 * a.swim);
                let thigh = [rig.leg_l, rig.leg_r][i];
                for (j, bone) in [thigh, rig.knees[i], rig.boots[i]].into_iter().enumerate() {
                    if let Ok(mut tf) = bones.get_mut(bone) {
                        if j == 0 {
                            tf.translation.y = hip;
                        }
                        tf.rotation = angles[j];
                    }
                }
            }
            let lift = if i == 0 { wave } else { 0. };
            let explain = if i == 0 {
                a.talk * (0.67 + 0.16 * (t * 3.1).sin())
            } else {
                0.
            };
            let mut shoulder = -sign * stride * 0.57 + work.shoulder[i] - lift * 0.35
                + a.thrust * 0.24
                - explain * 0.34
                - a.swim * (0.42 + sign * stroke * 0.63);
            let mut roll = sign
                * (0.09 + airborne * 0.39 + lift * 1.08 + 0.64 * a.swim + 0.22 * explain)
                + work.roll[i];
            let mut flex = 0.17
                + work.bend[i]
                + lift * 0.21
                + gait * 0.43
                + airborne * 0.37
                + explain
                + a.swim * 0.49;
            if i == 1
                && let Some(p) = pilot
            {
                // Aim the gauntlet down the tool ray while keeping a soft elbow.
                shoulder += (-1.08 - p.pitch.clamp(-0.96, 0.76) - leaning - shoulder) * a.aim;
                flex += (0.49 - flex) * a.aim;
                roll *= 1. - a.aim;
            }
            let arm_rot = Quat::from_euler(EulerRot::ZXY, roll, shoulder, 0.);
            let elbow_rot =
                Quat::from_rotation_z(lift * (-1.78 + (rig.wave_time * 12.).sin() * 0.51))
                    * Quat::from_rotation_x(-flex);
            if let Ok(mut arm) = bones.get_mut([rig.arm_l, rig.arm_r][i]) {
                arm.rotation = arm_rot;
                if i == 1 && pilot.is_some_and(|p| p.firing_laser()) {
                    let lens = Vec3::new(0., -0.4, -0.1);
                    let wrist = arm.translation + arm_rot * (Vec3::NEG_Y * 0.30 + elbow_rot * lens);
                    tool_origin =
                        Some(root.translation + root.rotation * (torso_pos + chest * wrist));
                }
            }
            if let Ok(mut elbow) = bones.get_mut(rig.elbows[i]) {
                elbow.rotation = elbow_rot;
            }
        }
        let study = match rig.role {
            NpcRole::Engineer => -0.4,
            NpcRole::Cartographer => 0.65,
            NpcRole::Botanist => 0.79,
            _ => 0.31,
        };
        let goal = gaze
            + Vec2::new(
                -sway * 0.47 + work.nod * study,
                work.nod + wave * (now * 7.).sin() * 0.065 + a.talk * (t * 3.1).cos() * 0.082,
            );
        let look = rig.gaze.lerp(goal, 1. - (-dt * 9.).exp());
        rig.gaze = look;
        rig.tool_origin = tool_origin;
        if let Ok(mut head) = bones.get_mut(rig.head) {
            head.translation = torso_pos + chest * (Vec3::Y * 0.534);
            head.rotation = Quat::from_euler(EulerRot::YXZ, look.x, look.y, -wave * 0.09);
        }
        if let Ok(mut eyes) = bones.get_mut(rig.eyes) {
            let blink = (now.rem_euclid(3.5 + rig.phase * 0.16) - 0.125).abs();
            eyes.scale.y = 0.065 + 0.935 * smooth(blink / 0.092);
            eyes.translation.x = (gaze.x - look.x).clamp(-0.6, 0.6) * 0.026;
            eyes.translation.y = 0.025 - (goal.y - look.y).clamp(-0.4, 0.4) * 0.015;
        }
    }
}

pub struct CharPlugin;

impl Plugin for CharPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, setup_npc_art).add_systems(
            Update,
            npc_animation_system
                // Resolve the current frame's feet and wrist before drawing the
                // beam. Emotes still have the final say over the upper body.
                .after(crate::schedule::GameSet::LateSwitchCursor)
                .before(crate::schedule::GameSet::HudGhostPlayer)
                .before(crate::horizon_hud::exosuit_emote_pose_system)
                .run_if(in_state(crate::schedule::GameState::Playing)),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn faces_keep_both_eyes_clear_of_hair_and_equipment() {
        for role in NpcRole::SHOWCASE.into_iter().chain([NpcRole::Traveler]) {
            for style in ["none", "short", "long", "pony", "mohawk", "bun"] {
                for helmet in [false, true] {
                    let mut a = Appearance::random(if helmet { 683 } else { 684 });
                    a.helmet = helmet;
                    a.hair_style = style.into();
                    let mut head = JointMesh::default();
                    let mut eyes = JointMesh::default();
                    head::model(&mut head, &mut eyes, &make_palette(&a, role), &a, role);
                    for mesh in [&head, &eyes] {
                        assert!(!mesh.indices.is_empty());
                        assert!(mesh.normals.iter().all(|p| Vec3::from(*p).is_normalized()));
                        assert!(mesh.indices.len() < 3 * 5500);
                    }
                    // A conservative test against the projected bounds of every
                    // face in front of the eyes, including the gaze travel range.
                    for tri in head.indices.as_chunks::<3>().0 {
                        let [a, b, c] =
                            [0, 1, 2].map(|i| Vec3::from(head.positions[tri[i] as usize]));
                        let lo = a.min(b).min(c);
                        let hi = a.max(b).max(c);
                        if hi.z < 0.247 || lo.y > 0.049 || hi.y < -0.024 {
                            continue;
                        }
                        for x in [-0.10, 0.10] {
                            assert!(
                                hi.x < x - 0.042 || lo.x > x + 0.042,
                                "obstructed eye on {role:?}, {style}, helmet={helmet}: {lo:?}..{hi:?}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn voxel_outfits_fit_the_rig_and_have_consistent_winding() {
        for role in NpcRole::SHOWCASE.into_iter().chain([NpcRole::Traveler]) {
            let p = make_palette(&Appearance::random(683), role);
            let mut chest = JointMesh::default();
            torso::model(&mut chest, &p, role);
            let parts = limbs::outfit(&p, role);
            let low = parts
                .boot
                .positions
                .iter()
                .map(|p| p[1])
                .fold(f32::INFINITY, f32::min);
            assert!((low + 0.05).abs() < 0.001);
            for mesh in [
                &parts.sleeve,
                &parts.thigh,
                &parts.shin,
                &parts.boot,
                &parts.arms[0],
                &parts.arms[1],
                &chest,
            ] {
                assert!(!mesh.indices.is_empty() && mesh.indices.len() < 3 * 4200);
                for t in mesh.indices.as_chunks::<3>().0 {
                    let [a, b, c] = t.map(|index| Vec3::from(mesh.positions[index as usize]));
                    assert!(
                        (b - a)
                            .cross(c - a)
                            .dot(Vec3::from(mesh.normals[t[0] as usize]))
                            > 0.
                    );
                }
            }
        }
    }

    #[test]
    fn all_roles_share_a_material_and_reuse_paired_limb_meshes() {
        let mut app = App::new();
        app.init_resource::<Assets<Mesh>>()
            .init_resource::<Assets<StandardMaterial>>()
            .init_resource::<Time>()
            .add_systems(Update, npc_animation_system)
            .add_systems(Startup, (setup_npc_art, spawn_crew).chain());
        fn spawn_crew(mut commands: Commands, art: Res<NpcArt>, mut meshes: ResMut<Assets<Mesh>>) {
            for (index, role) in NpcRole::SHOWCASE
                .into_iter()
                .chain([NpcRole::Traveler])
                .enumerate()
            {
                let mut appearance = Appearance::random(index as u32);
                appearance.helmet = index % 2 == 0;
                spawn_humanoid(
                    &mut commands,
                    &art,
                    &mut meshes,
                    &appearance,
                    Vec3::X * index as f32,
                    0.,
                    role,
                );
            }
        }
        app.world_mut()
            .resource_mut::<Time>()
            .advance_by(std::time::Duration::from_secs_f32(1. / 60.));
        app.update();
        let world = app.world_mut();
        for rig in world.query::<&NpcRig>().iter(world) {
            assert!(rig.feet_at_rest);
            for joint in rig.knees.into_iter().chain(rig.elbows).chain(rig.boots) {
                assert!(
                    world
                        .get::<Transform>(joint)
                        .unwrap()
                        .rotation
                        .is_normalized()
                );
            }
        }
        assert_eq!(world.query::<&NpcRig>().iter(world).count(), 6);
        assert_eq!(world.query::<&Mesh3d>().iter(world).count(), 6 * 13);
        assert_eq!(world.resource::<Assets<Mesh>>().len(), 6 * 9);
        assert_eq!(world.resource::<Assets<StandardMaterial>>().len(), 1);
        for (_, mesh) in world.resource::<Assets<Mesh>>().iter() {
            assert!(mesh.count_vertices() > 0);
            assert!(mesh.contains_attribute(Mesh::ATTRIBUTE_COLOR));
        }
    }
    #[test]
    fn stance_is_grounded_and_ankles_cancel_knee_rotation() {
        for dir in [Vec3::Z, Vec3::NEG_Z, Vec3::X, Vec3::NEG_X] {
            for run in [0., 0.5, 1.] {
                let mut m = Motion::new(Vec3::ZERO);
                m.gait = 1.;
                m.run = run;
                m.travel = dir;
                for i in 0..=100 {
                    let support = 0.52 - 0.16 * run;
                    m.cycle = i as f32 * 0.01 * support;
                    let (target, pitch) = m.target(0);
                    let [thigh, knee, ankle] = leg_pose(m.hip(), target, pitch);
                    let sole = Vec3::Y * m.hip()
                        + thigh * (Vec3::NEG_Y * BONE)
                        + (thigh * knee) * (Vec3::NEG_Y * BONE)
                        + (thigh * knee * ankle) * (Vec3::NEG_Y * SOLE);
                    assert!(sole.y.abs() < 0.0001);
                    let traveled = m.cycle * m.stride();
                    let expected = dir * (0.5 * support * m.stride());
                    assert!(expected.distance(sole + dir * traveled) < 0.0001);
                }
            }
        }
    }

    #[test]
    fn travel_controls_phase_and_stop_eases_out_without_phantom_steps() {
        let mut m = Motion::new(Vec3::ZERO);
        let dt = 1. / 60.;
        for i in 1..=60 {
            m.advance(
                Vec3::Z * (i as f32 * dt * 2.),
                Quat::IDENTITY,
                dt,
                Some(false),
            );
        }
        let cycle = m.cycle;
        assert!((cycle - (2.0 / 1.1_f32).fract()).abs() < 0.0001);
        let pos = m.last;
        m.advance(pos, Quat::IDENTITY, dt, Some(false));
        assert!(m.gait > 0.6 && m.gait < 1.0);
        for _ in 0..60 {
            m.advance(pos, Quat::IDENTITY, dt, Some(false));
        }
        assert!(m.gait < 0.0001);
        assert_eq!(m.cycle, cycle);
        m.advance(Vec3::splat(40.), Quat::IDENTITY, dt, None);
        assert_eq!(m.gait, 0.);
        assert_eq!(m.airborne, 0.);
    }

    #[test]
    fn precision_walking_lowers_the_hips_and_preserves_foot_contact() {
        let mut p = crate::player::Player::new(crate::data::Difficulty::Normal);
        p.precision_walk = true;
        let simulate = |fps: u32| {
            let mut m = Motion::new(Vec3::ZERO);
            for _ in 0..fps {
                m.actions.advance(Some(&p), false, 1. / fps as f32);
            }
            m
        };
        let m = simulate(30);
        assert!((m.hip() - simulate(144).hip()).abs() < 0.0001);
        assert!(m.hip() < 0.7);
        let (foot, pitch) = m.target(0);
        let [thigh, knee, boot] = leg_pose(m.hip(), foot, pitch);
        let sole = m.hip() * Vec3::Y
            + thigh * (Vec3::NEG_Y * BONE)
            + (thigh * knee) * (Vec3::NEG_Y * BONE)
            + (thigh * knee * boot) * (Vec3::NEG_Y * SOLE);
        assert!(sole.length() < 0.0001);
    }

    #[test]
    fn jump_tucks_the_legs_then_absorbs_landing() {
        let mut m = Motion::new(Vec3::ZERO);
        for i in 1..=12 {
            m.advance(
                Vec3::Y * (i as f32 * 0.08),
                Quat::IDENTITY,
                1. / 60.,
                Some(true),
            );
        }
        assert!(m.target(0).0.y > m.target(1).0.y);
        assert_eq!(m.cycle, 0.);
        m.advance(Vec3::ZERO, Quat::IDENTITY, 1. / 60., Some(false));
        let first = m.hip();
        for _ in 0..60 {
            m.advance(Vec3::ZERO, Quat::IDENTITY, 1. / 60., Some(false));
        }
        assert!(first < m.hip() && (m.hip() - 0.82).abs() < 0.0001);
    }

    #[test]
    fn roles_are_distinct_and_greeting_returns_to_rest() {
        for (i, role) in NpcRole::SHOWCASE.iter().enumerate() {
            for other in &NpcRole::SHOWCASE[..i] {
                assert_ne!(job_pose(*role, 1.5, 1.), job_pose(*other, 1.5, 1.));
            }
        }
        assert_eq!(job_pose(NpcRole::Traveler, 1.5, 1.), Gesture::default());
        assert_eq!(greeting(0.), 0.);
        assert_eq!(greeting(0.9), 1.);
        assert_eq!(greeting(2.), 0.);
    }
}
