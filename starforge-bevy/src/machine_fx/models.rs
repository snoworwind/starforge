//! The foundry kit. All dimensions are in one collision cell: the root scales
//! Y to the block's lowbox, +X is the output and +Z is the right-hand branch.
//! Painted parts are baked together, not spawned as a hierarchy of primitives.

use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use std::f32::consts::{FRAC_PI_2, TAU};

use crate::factory::MachineKind::{self, *};

const RUBBER: u32 = 0x192634;
const IRON: u32 = 0x354959;
const SLATE: u32 = 0x587384;
const RIM: u32 = 0x93acb2;
const SHELL: u32 = 0xd6dfd7;
const COPPER: u32 = 0xc67242;
const GOLD: u32 = 0xffb747;
const RUST: u32 = 0x9c4633;
const MARINE: u32 = 0x23667a;
const COOL: u32 = 0x54d3d5;
const SAGE: u32 = 0x6bac76;
const GLASS: u32 = 0x17385d;
const WHITE: u32 = 0xffffff;
const SIDES: [f32; 2] = [-1., 1.];

/// A faceted, vertex-painted triangle list. One normal per face preserves the
/// cut edges on collars, drive shafts, armour and tapered castings.
#[derive(Default)]
struct Paint {
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    colors: Vec<[f32; 4]>,
    indices: Vec<u32>,
}

impl Paint {
    fn face(&mut self, points: &[Vec3], rgb: u32) {
        let normal = (points[1] - points[0])
            .cross(points[2] - points[0])
            .normalize();
        let linear = Color::srgb_u8((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8).to_linear();
        let shade = 0.83 + 0.12 * normal.y + 0.05 * normal.z.abs();
        let color = [
            linear.red * shade,
            linear.green * shade,
            linear.blue * shade,
            1.,
        ];
        let start = self.positions.len() as u32;
        for &point in points {
            self.positions.push(point.to_array());
            self.normals.push(normal.to_array());
            self.colors.push(color);
        }
        for i in 2..points.len() as u32 {
            self.indices.extend([start, start + i - 1, start + i]);
        }
    }

    fn block(&mut self, at: [f32; 3], size: [f32; 3], color: u32) {
        self.oriented(Vec3::from(at), Vec3::from(size), Quat::IDENTITY, color);
    }

    fn oriented(&mut self, at: Vec3, size: Vec3, rot: Quat, color: u32) {
        let x = rot * Vec3::X * (size.x * 0.5);
        let y = rot * Vec3::Y * (size.y * 0.5);
        let z = rot * Vec3::Z * (size.z * 0.5);
        for (axis, u, v) in [(x, y, z), (y, z, x), (z, x, y)] {
            for sign in SIDES {
                let c = at + sign * axis;
                let u = sign * u;
                self.face(&[c - u - v, c + u - v, c + u + v, c - u + v], color);
            }
        }
    }

    fn beam(&mut self, a: [f32; 3], b: [f32; 3], width: f32, color: u32) {
        let (a, b) = (Vec3::from(a), Vec3::from(b));
        let rotation = Quat::from_rotation_arc(Vec3::Y, (b - a).normalize());
        self.oriented(
            (a + b) * 0.5,
            Vec3::new(width, a.distance(b), width),
            rotation,
            color,
        );
    }

    /// Eight-sided turned part. Different end radii give funnels and chamfers.
    fn lathe(&mut self, at: [f32; 3], length: f32, radii: [f32; 2], rot: Quat, color: u32) {
        let center = Vec3::from(at);
        let axis = rot * Vec3::Y * (length * 0.5);
        let (lo, hi) = (center - axis, center + axis);
        let spoke = |i: usize| {
            let a = (i % 8) as f32 * TAU / 8.;
            rot * Vec3::new(a.cos(), 0., a.sin())
        };
        for i in 0..8 {
            let (a, b) = (spoke(i), spoke(i + 1));
            let (p, q) = (lo + a * radii[0], lo + b * radii[0]);
            let (r, s) = (hi + a * radii[1], hi + b * radii[1]);
            self.face(&[p, r, s, q], color);
            self.face(&[lo, p, q], color);
            self.face(&[hi, s, r], color);
        }
    }

    fn drum(&mut self, at: [f32; 3], height: f32, radius: f32, color: u32) {
        self.lathe(at, height, [radius; 2], Quat::IDENTITY, color);
    }

    fn axle(&mut self, at: [f32; 3], length: f32, radius: f32, color: u32) {
        self.lathe(
            at,
            length,
            [radius; 2],
            Quat::from_rotation_z(-FRAC_PI_2),
            color,
        );
    }

    fn arrow(&mut self, at: [f32; 3], yaw: f32, span: f32, color: u32) {
        let rot = Quat::from_rotation_y(yaw);
        for sign in SIDES {
            self.oriented(
                Vec3::from(at) + rot * Vec3::Z * sign * span * 0.24,
                Vec3::new(span * 0.62, 0.032, span * 0.19),
                rot * Quat::from_rotation_y(sign * 0.96),
                color,
            );
        }
    }

    fn finish(self) -> Mesh {
        let mut mesh = Mesh::new(
            PrimitiveTopology::TriangleList,
            bevy::asset::RenderAssetUsages::default(),
        );
        mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, self.positions);
        mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, self.normals);
        mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, self.colors);
        mesh.insert_indices(Indices::U32(self.indices));
        mesh
    }

    fn optional(self, meshes: &mut Assets<Mesh>) -> Option<Handle<Mesh>> {
        (!self.positions.is_empty()).then(|| meshes.add(self.finish()))
    }
}

pub(super) struct Model {
    pub shell: Handle<Mesh>,
    pub distant: Handle<Mesh>,
    pub drive: Option<Handle<Mesh>>,
    pub lens: Option<Handle<Mesh>>,
    pub height: f32,
}

pub(super) fn bake(kind: MachineKind, height: f32, meshes: &mut Assets<Mesh>) -> Model {
    let (shell, drive, lens) = design(kind, height);
    Model {
        shell: meshes.add(shell.finish()),
        distant: meshes.add(silhouette(kind, height).finish()),
        drive: drive.optional(meshes),
        lens: lens.optional(meshes),
        height,
    }
}

/// Distant modules keep the major colour breaks and profile, but require no
/// articulated elements, state updates, or extra draw calls for trim.
fn silhouette(kind: MachineKind, height: f32) -> Paint {
    let mut p = Paint::default();
    let (tint, width, cap) = match kind {
        Furnace | Burner => (RUST, 0.85, IRON),
        Miner | Assembler | Lumberbot => (GOLD, 0.74, SLATE),
        Solar => (MARINE, 0.94, GLASS),
        Launchpad | Belt | Filter | Splitter => (SLATE, 0.94, RUBBER),
        Chest | Collector => (COPPER, 0.85, RIM),
        Battery | Reactor => (SAGE, 0.75, IRON),
        Tank | Refinery | Pump | Pipe => (MARINE, 0.78, RIM),
        Beacon | ColonyCore | Medbay => (SHELL, 0.8, COOL),
        Wind => (SLATE, 0.36, SHELL),
        Geothermal | Cable => (COPPER, 0.72, IRON),
        Turret | Other => (IRON, 0.67, RIM),
    };
    let bottom = 0.016 / height;
    p.block(
        [0., (0.28 + bottom) * 0.5, 0.],
        [0.94, 0.28 - bottom, 0.94],
        IRON,
    );
    p.block([0., 0.525, 0.], [width, 0.56, width], tint);
    p.block([0., 0.885, 0.], [0.89, 0.2, 0.89], cap);
    match kind {
        Turret => p.block([0.26, 0.64, 0.], [0.46, 0.2, 0.48], RUBBER),
        Wind => {
            for s in SIDES {
                p.block([s * 0.32, 0.57, 0.], [0.12, 0.66, 0.32], SHELL);
            }
        }
        Belt | Filter | Splitter => p.arrow([0.12, 0.981, 0.], 0., 0.5, GOLD),
        _ => {}
    }
    p
}

/// Drive geometry is local to the returned transform. No actuator is allowed
/// to extend past the collision envelope, even at the limits of its stroke.
pub(super) fn drive_pose(kind: MachineKind, phase: f32, recoil: f32) -> Transform {
    let spin =
        |y, rate| Transform::from_xyz(0., y, 0.).with_rotation(Quat::from_rotation_y(phase * rate));
    match kind {
        Wind => spin(0.555, 2.35),
        Miner => spin(0.40 + phase.sin() * 0.045, 4.3),
        Assembler => Transform::from_xyz(0., 0.52 + (phase * 3.4).sin() * 0.14, 0.),
        Pump => spin(0.875, -3.0),
        Reactor => spin(0.54, 0.88),
        Turret => Transform::from_xyz(-recoil * 0.063, 0.685, 0.),
        _ => Transform::IDENTITY,
    }
}

fn design(kind: MachineKind, height: f32) -> (Paint, Paint, Paint) {
    let (mut p, mut drive, mut lens) = (Paint::default(), Paint::default(), Paint::default());
    // The terrain owns a 35 mm high mounting plate. Overlap it, but never
    // put a face at that height or on the adjacent machine's cell boundary.
    let bottom = 0.016 / height;
    let floor = (0.052 / height).max(0.125);
    p.block(
        [0., (bottom + floor) * 0.5, 0.],
        [0.95, floor - bottom, 0.95],
        RUBBER,
    );
    match kind {
        Belt | Splitter | Filter => {
            p.block([0., 0.425, 0.], [0.985, 0.62, 0.78], IRON);
            for i in -3..=3 {
                p.block(
                    [i as f32 * 0.14, 0.745, 0.],
                    [0.13, 0.17, 0.73],
                    if i % 2 == 0 { SLATE } else { IRON },
                );
            }
            for s in SIDES {
                let branch = kind == Splitter || (kind == Filter && s > 0.);
                for end in SIDES {
                    p.block(
                        [end * if branch { 0.38 } else { 0.248 }, 0.612, s * 0.414],
                        [if branch { 0.218 } else { 0.491 }, 0.74, 0.112],
                        RIM,
                    );
                    p.block(
                        [end * 0.38, 0.674, s * 0.47],
                        [0.138, 0.365, 0.038],
                        if kind == Filter { COOL } else { GOLD },
                    );
                }
                if branch {
                    p.block([0., 0.554, s * 0.42], [0.51, 0.53, 0.15], SLATE);
                    p.arrow(
                        [0., 0.844, s * 0.343],
                        -s * FRAC_PI_2,
                        0.29,
                        if kind == Filter { COPPER } else { GOLD },
                    );
                }
            }
            let paint = if kind == Filter { COOL } else { GOLD };
            p.arrow([-0.26, 0.84, 0.], 0., 0.39, paint);
            p.arrow([0.238, 0.84, 0.], 0., 0.39, paint);
            lens.arrow([0., 0.85, 0.], 0., 0.36, WHITE);
        }
        Solar => {
            p.block([0., 0.415, 0.], [0.89, 0.35, 0.86], IRON);
            // Two separate cell wings with a silver bus bar and raised clamps.
            for s in SIDES {
                p.block([0., 0.666, s * 0.24], [0.96, 0.29, 0.46], RIM);
                for col in -2..=2 {
                    for row in 0..2 {
                        let tint = if (col + row) % 2 == 0 {
                            GLASS
                        } else {
                            0x225588
                        };
                        p.block(
                            [col as f32 * 0.182, 0.846, s * (0.133 + row as f32 * 0.211)],
                            [0.173, 0.109, 0.199],
                            tint,
                        );
                    }
                }
                p.block([s * 0.405, 0.727, 0.], [0.085, 0.5, 0.08], GOLD);
            }
            lens.block([0., 0.82, 0.], [0.69, 0.074, 0.026], WHITE);
        }
        Launchpad => {
            p.block([0., 0.493, 0.], [0.984, 0.5, 0.984], SLATE);
            p.drum([0., 0.758, 0.], 0.202, 0.452, RUBBER);
            p.drum([0., 0.863, 0.], 0.089, 0.355, RIM);
            for s in SIDES {
                p.block([0., 0.913, s * 0.12], [0.382, 0.027, 0.058], RUBBER);
                for t in SIDES {
                    p.block([s * 0.401, 0.798, t * 0.401], [0.145, 0.37, 0.145], GOLD);
                }
            }
            p.block([0., 0.913, 0.], [0.058, 0.027, 0.188], RUBBER);
        }
        Cable => {
            for s in SIDES {
                p.block([0., 0.463, s * 0.147], [0.986, 0.379, 0.155], IRON);
                p.block([s * 0.147, 0.468, 0.], [0.155, 0.4, 0.986], IRON);
                p.block([0., 0.689, s * 0.147], [0.977, 0.115, 0.088], COPPER);
                p.block([s * 0.147, 0.703, 0.], [0.088, 0.132, 0.977], COPPER);
            }
            p.drum([0., 0.625, 0.], 0.696, 0.298, SLATE);
            p.arrow([0., 0.981, 0.], 0., 0.283, GOLD);
        }
        Pipe | Pump => {
            p.axle([0., 0.519, 0.], 0.987, 0.292, MARINE);
            for s in SIDES {
                p.axle([s * 0.407, 0.521, 0.], 0.097, 0.385, RIM);
                p.block([s * 0.407, 0.298, 0.], [0.147, 0.36, 0.634], IRON);
            }
            if kind == Pump {
                p.drum([0., 0.505, 0.], 0.599, 0.335, SLATE);
                p.drum([0., 0.783, 0.], 0.098, 0.301, RUBBER);
                for i in 0..3 {
                    let rot = Quat::from_rotation_y(i as f32 * TAU / 3.);
                    drive.oriented(
                        rot * Vec3::new(0.126, 0., 0.04),
                        Vec3::new(0.222, 0.079, 0.093),
                        rot,
                        GOLD,
                    );
                }
                drive.drum([0., 0.008, 0.], 0.18, 0.095, RIM);
            } else {
                p.block([0., 0.808, 0.], [0.58, 0.14, 0.152], IRON);
                p.arrow([0.148, 0.884, 0.], 0., 0.257, SHELL);
            }
            p.block([0.405, 0.899, 0.], [0.128, 0.139, 0.249], IRON);
            lens.arrow([0.406, 0.98, 0.], 0., 0.193, WHITE);
            // Inspection slit sits in a frame attached to the pipe wall.
            p.block([0., 0.51, 0.292], [0.582, 0.214, 0.094], IRON);
            lens.block([0., 0.51, 0.334], [0.528, 0.136, 0.047], WHITE);
        }
        Wind => {
            p.lathe([0., 0.173, 0.], 0.189, [0.404, 0.17], Quat::IDENTITY, SLATE);
            p.drum([0., 0.584, 0.], 0.737, 0.073, IRON);
            p.drum([0., 0.929, 0.], 0.123, 0.171, GOLD);
            // Three swept sails, not an oversized propeller through neighbours.
            for i in 0..3 {
                let rot = Quat::from_rotation_y(i as f32 * TAU / 3.);
                drive.oriented(
                    rot * Vec3::new(0.305, 0., 0.),
                    Vec3::new(0.102, 0.578, 0.261),
                    rot * Quat::from_rotation_x(0.26),
                    SHELL,
                );
                for s in SIDES {
                    drive.oriented(
                        rot * Vec3::new(0.167, s * 0.245, s * 0.066),
                        Vec3::new(0.314, 0.053, 0.081),
                        rot,
                        if s > 0. { GOLD } else { MARINE },
                    );
                }
            }
            lens.drum([0., 0.884, 0.], 0.036, 0.177, WHITE);
        }
        Miner | Assembler => {
            let miner = kind == Miner;
            p.drum([0., 0.146, 0.], 0.054, 0.324, SLATE);
            p.drum([0., 0.18, 0.], 0.044, 0.238, RUBBER);
            for s in SIDES {
                for t in SIDES {
                    p.block(
                        [s * 0.345, 0.485, t * 0.345],
                        [0.124, 0.8, 0.124],
                        if miner { GOLD } else { MARINE },
                    );
                    p.block([s * 0.345, 0.205, t * 0.345], [0.165, 0.181, 0.165], RIM);
                }
            }
            p.block([0., 0.84, 0.], [0.905, 0.172, 0.905], IRON);
            p.block(
                [0., 0.943, 0.],
                [0.801, 0.087, 0.765],
                if miner { GOLD } else { SHELL },
            );
            for i in -2..=2 {
                p.block(
                    [-0.114, 0.987, i as f32 * 0.102],
                    [0.339, 0.022, 0.059],
                    RUBBER,
                );
            }
            p.arrow([0.24, 0.982, 0.], 0., 0.324, IRON);
            drive.drum([0., 0.126, 0.], 0.405, 0.084, RIM);
            p.drum([0., 0.692, 0.], 0.197, 0.105, SLATE);
            if miner {
                drive.lathe(
                    [0., -0.031, 0.],
                    0.416,
                    [0.035, 0.218],
                    Quat::IDENTITY,
                    SLATE,
                );
                for i in 0..7 {
                    let rot = Quat::from_rotation_y(i as f32 * 1.109);
                    let r = 0.072 + i as f32 * 0.021;
                    drive.oriented(
                        rot * Vec3::new(r, -0.156 + i as f32 * 0.053, 0.),
                        Vec3::new(0.063, 0.073, 0.144),
                        rot,
                        COPPER,
                    );
                }
            } else {
                drive.block([0., -0.09, 0.], [0.533, 0.111, 0.537], GOLD);
                drive.block([0., -0.158, 0.], [0.413, 0.064, 0.41], RIM);
            }
            lens.block([0.453, 0.844, 0.], [0.024, 0.065, 0.395], WHITE);
        }
        Furnace | Burner => {
            let furnace = kind == Furnace;
            p.block(
                [0., 0.475, 0.],
                [0.847, 0.728, 0.847],
                if furnace { RUST } else { SLATE },
            );
            p.block([0., 0.801, 0.], [0.909, 0.149, 0.904], IRON);
            p.block([0.424, 0.456, 0.], [0.094, 0.452, 0.643], RUBBER);
            for i in 0..3 {
                lens.block(
                    [0.469, 0.344 + i as f32 * 0.108, 0.],
                    [0.027, 0.069, 0.492],
                    WHITE,
                );
            }
            for s in SIDES {
                p.block([0., 0.206, s * 0.424], [0.833, 0.131, 0.081], RIM);
                p.block([0., 0.692, s * 0.424], [0.833, 0.085, 0.085], COPPER);
                if !furnace {
                    for i in -2..=2 {
                        p.block(
                            [i as f32 * 0.138, 0.47, s * 0.434],
                            [0.074, 0.421, 0.097],
                            IRON,
                        );
                    }
                }
            }
            for z in if furnace {
                &[0.][..]
            } else {
                &[-0.202, 0.202][..]
            } {
                p.drum([-0.207, 0.912, *z], 0.144, 0.141, RIM);
                p.drum([-0.207, 0.98, *z], 0.031, 0.101, RUBBER);
            }
            p.arrow([0.217, 0.887, 0.], 0., 0.37, GOLD);
        }
        Refinery | Geothermal => {
            let geo = kind == Geothermal;
            p.block([0., 0.236, 0.], [0.883, 0.346, 0.896], SLATE);
            for s in SIDES {
                let y = if s > 0. { 0.982 } else { 0.812 };
                p.drum(
                    [-0.134, y * 0.57, s * 0.221],
                    y * 0.738,
                    0.201,
                    if geo { IRON } else { RIM },
                );
                for offset in [0.052, 0.277] {
                    p.drum(
                        [-0.134, y - offset, s * 0.221],
                        0.079,
                        0.214,
                        if geo { COPPER } else { MARINE },
                    );
                }
                p.drum([-0.134, y - 0.016, s * 0.221], 0.034, 0.128, RUBBER);
                p.block([0.25, 0.54, s * 0.24], [0.097, 0.446, 0.092], COPPER);
                p.block([0.133, 0.717, s * 0.24], [0.307, 0.09, 0.106], COPPER);
                lens.drum([-0.134, y - 0.155, s * 0.221], 0.062, 0.21, WHITE);
            }
            p.block(
                [0.268, 0.601, 0.],
                [0.245, 0.444, 0.29],
                if geo { RUST } else { MARINE },
            );
            p.arrow([0.266, 0.835, 0.], 0., 0.214, SHELL);
        }
        Reactor | ColonyCore | Beacon => {
            let (shell, core, r) = match kind {
                Reactor => (IRON, SAGE, 0.227),
                ColonyCore => (SHELL, MARINE, 0.282),
                _ => (GOLD, GLASS, 0.119),
            };
            p.lathe([0., 0.214, 0.], 0.199, [0.455, 0.32], Quat::IDENTITY, shell);
            p.drum([0., 0.538, 0.], 0.616, r, core);
            p.lathe([0., 0.86, 0.], 0.172, [0.357, 0.261], Quat::IDENTITY, shell);
            p.drum(
                [0., 0.952, 0.],
                0.079,
                if kind == Beacon { 0.153 } else { 0.202 },
                core,
            );
            if kind == Reactor {
                for s in SIDES {
                    drive.drum([0., s * 0.146, 0.], 0.058, 0.351, COPPER);
                    drive.block([s * 0.325, 0., 0.], [0.071, 0.385, 0.104], SHELL);
                }
            } else if kind == ColonyCore {
                for x in SIDES {
                    for z in SIDES {
                        p.beam(
                            [x * 0.32, 0.142, z * 0.32],
                            [x * 0.21, 0.877, z * 0.21],
                            0.113,
                            SHELL,
                        );
                    }
                }
            } else {
                for i in 0..3 {
                    p.drum(
                        [0., 0.344 + 0.176 * i as f32, 0.],
                        0.045,
                        0.173 + i as f32 * 0.04,
                        RIM,
                    );
                }
            }
            lens.drum(
                [0., 0.524, 0.],
                if kind == Beacon { 0.388 } else { 0.11 },
                r + 0.012,
                WHITE,
            );
        }
        Battery | Tank => {
            let tank = kind == Tank;
            if tank {
                p.drum([0., 0.506, 0.], 0.766, 0.386, MARINE);
                for y in [0.19, 0.836] {
                    p.drum([0., y, 0.], 0.102, 0.432, RIM);
                }
                p.lathe(
                    [0., 0.907, 0.],
                    0.086,
                    [0.343, 0.121],
                    Quat::IDENTITY,
                    SLATE,
                );
                p.drum([0., 0.959, 0.], 0.071, 0.145, GOLD);
            } else {
                for x in SIDES {
                    for z in SIDES {
                        p.drum([x * 0.203, 0.5, z * 0.203], 0.794, 0.19, SAGE);
                    }
                }
                p.block([0., 0.866, 0.], [0.84, 0.124, 0.862], IRON);
                for s in SIDES {
                    p.block(
                        [0., 0.943, s * 0.236],
                        [0.597, 0.088, 0.127],
                        if s < 0. { COPPER } else { RIM },
                    );
                }
            }
            p.block([0.401, 0.523, 0.], [0.091, 0.673, 0.208], RUBBER);
            // Origin at the foot of the gauge: scale Y to show actual fill.
            lens.block([0.446, 0.29, 0.], [0.033, 0.58, 0.115], WHITE);
            for i in 1..=3 {
                p.block(
                    [0.468, 0.23 + i as f32 * 0.145, 0.],
                    [0.016, 0.018, 0.174],
                    RIM,
                );
            }
        }
        Chest | Collector | Lumberbot | Medbay => {
            let tint = match kind {
                Chest => COPPER,
                Collector => SLATE,
                Lumberbot => GOLD,
                _ => SHELL,
            };
            p.block([0., 0.438, 0.], [0.843, 0.665, 0.862], tint);
            p.block([0., 0.754, 0.], [0.889, 0.09, 0.906], RUBBER);
            p.block([0., 0.859, 0.], [0.922, 0.161, 0.932], tint);
            for s in SIDES {
                p.block([0., 0.433, s * 0.409], [0.892, 0.651, 0.077], IRON);
            }
            if kind == Medbay {
                for (a, b) in [(0.386, 0.126), (0.124, 0.384)] {
                    p.block([0., 0.951, 0.], [a, 0.049, b], MARINE);
                    p.block([0.423, 0.46, 0.], [0.06, a, b], SAGE);
                    lens.block([0.451, 0.46, 0.], [0.023, a * 0.89, b * 0.89], WHITE);
                }
            } else {
                p.block([0.434, 0.638, 0.], [0.089, 0.312, 0.249], IRON);
                lens.block([0.479, 0.627, 0.], [0.028, 0.072, 0.133], WHITE);
                if kind == Chest {
                    for s in SIDES {
                        p.block([0., 0.953, s * 0.284], [0.81, 0.067, 0.082], RIM);
                    }
                } else if kind == Collector {
                    p.block([0., 0.945, 0.], [0.665, 0.027, 0.644], RUBBER);
                    for s in SIDES {
                        p.arrow(
                            [s * 0.205, 0.965, 0.],
                            if s < 0. { 0. } else { TAU * 0.5 },
                            0.312,
                            GOLD,
                        );
                    }
                } else {
                    p.drum([0., 0.946, 0.], 0.061, 0.316, IRON);
                    for s in SIDES {
                        p.block([0., 0.947, s * 0.339], [0.546, 0.09, 0.065], SHELL);
                    }
                }
            }
        }
        Turret => {
            p.lathe(
                [0., 0.281, 0.],
                318.0 / 1000.0,
                [0.436, 0.285],
                Quat::IDENTITY,
                SLATE,
            );
            p.drum([0., 0.453, 0.], 0.136, 0.286, RUBBER);
            drive.block([-0.138, 0., 0.], [0.5, 0.403, 0.644], IRON);
            drive.block([-0.131, 0.217, 0.], [0.383, 0.139, 0.454], RIM);
            for s in SIDES {
                drive.axle([0.222, 0., s * 0.198], 0.506, 0.104, SLATE);
                drive.axle([0.427, 0., s * 0.198], 0.088, 0.121, RUBBER);
                drive.axle([0.474, 0., s * 0.198], 0.024, 0.065, COPPER);
            }
            p.block([0.187, 0.534, 0.], [0.177, 0.207, 0.118], RUBBER);
            lens.block([0.273, 0.575, 0.], [0.034, 0.063, 0.093], WHITE);
        }
        Other => {}
    }
    (p, drive, lens)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_chassis_and_strokes_fit_the_registered_collision_cell() {
        for id in crate::factory::MACHINE_BLOCK_IDS {
            let block = crate::data::block_by_id(id);
            let kind = MachineKind::from_block_key(block.key);
            let height = block.lowbox.unwrap_or(1.);
            let (shell, drive, lens) = design(kind, height);
            let far = silhouette(kind, height);
            assert_ne!(kind, Other);
            assert!(
                shell.indices.len() > far.indices.len(),
                "{kind:?} has no detail"
            );
            assert!(far.indices.len() <= 6 * 36, "{kind:?} distant budget");
            let check = |mesh: &Paint, pose: Transform| {
                for &p in &mesh.positions {
                    let v = pose.transform_point(Vec3::from(p));
                    assert!(
                        v.is_finite()
                            && v.x.abs() < 0.5
                            && v.z.abs() < 0.5
                            && (0.0..=1.0).contains(&v.y),
                        "{kind:?} out of bounds: {v:?}"
                    );
                }
            };
            for mesh in [&shell, &far, &lens, &drive] {
                assert_eq!(mesh.positions.len(), mesh.normals.len());
                assert_eq!(mesh.positions.len(), mesh.colors.len());
                assert!(mesh.normals.iter().all(|&v| Vec3::from(v).is_normalized()));
                assert!(
                    mesh.indices
                        .iter()
                        .all(|&i| (i as usize) < mesh.positions.len())
                );
            }
            for mesh in [&shell, &far] {
                check(mesh, Transform::IDENTITY);
                assert!(
                    mesh.positions.iter().any(|p| p[1] * height < 0.035),
                    "{kind:?} floating base"
                );
            }
            let drive_y = drive_pose(kind, 0., 0.).translation.y;
            assert!(far.positions.iter().any(|p| p[1] > 0.95));
            assert!(
                shell.positions.iter().any(|p| p[1] > 0.95)
                    || drive.positions.iter().any(|p| p[1] + drive_y > 0.95),
                "{kind:?} height"
            );
            let mut gauge = Transform::IDENTITY;
            if matches!(kind, Tank | Battery) {
                gauge.translation.y = 0.23;
            }
            check(&lens, gauge);
            for i in 0..64 {
                check(
                    &drive,
                    drive_pose(kind, i as f32 * TAU / 64., (i % 2) as f32),
                );
            }
        }
    }
}
