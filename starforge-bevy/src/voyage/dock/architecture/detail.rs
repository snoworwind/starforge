//! Meridian modules. The service line faces +X, with +Z to the visitor's left.
use super::*;

impl Kit {
    fn plate(&mut self, m: usize, at: [f32; 3], size: [f32; 3], rot: Quat) {
        self.add(
            m,
            Mesh::from(Cuboid::from_size(size.into()))
                .transformed_by(Transform::from_translation(at.into()).with_rotation(rot)),
        );
    }
    // Individual flight-deck instruments and printed inspection labels share an atlas.
    fn readout(&mut self, at: [f32; 3], width: f32, cell: usize, slope: f32) {
        let mut screen = Mesh::from(Rectangle::new(width, width * 0.5));
        if let Some(bevy::mesh::VertexAttributeValues::Float32x2(uv)) =
            screen.attribute_mut(Mesh::ATTRIBUTE_UV_0)
        {
            for [u, v] in uv {
                *u = (*u * 0.98 + 0.01 + (cell % 2) as f32) * 0.5;
                *v = (*v * 0.96 + 0.02 + (cell / 2) as f32) * 0.25;
            }
        }
        self.add(
            SCREEN,
            screen
                .transformed_by(Transform::from_translation(at.into()).with_rotation(
                    Quat::from_rotation_z(slope) * Quat::from_rotation_y(FRAC_PI_2),
                )),
        );
    }
}

pub(super) fn gallery(k: &mut Kit) {
    // Recessed transfer lobby. Keep the full walking lane clear below the braces.
    for i in 0..11 {
        let z = -29. + i as f32 * 2.;
        for s in [-1., 1.] {
            k.panel(PANEL, [s * 2.18, 0., z + 0.97], [0.08, 2.14, 1.52]);
            k.shaft(
                ALLOY,
                [s * 1.83, -0.67, z - 1.],
                [s * 1.83, -0.67, z + 1.],
                0.039,
            );
            k.plate(
                ALLOY,
                [s * 1.67, 1.41, z],
                [0.19, 1.03, 0.29],
                Quat::from_rotation_z(s * 0.77),
            );
            k.panel(GOLD, [s * 1.825, -0.87, z], [0.11, 0.28, 0.22]);
            k.panel(SEAL, [s * 1.23, -1.575, z], [0.14, 0.02, 1.91]);
        }
    }
    for z in [-6., -2., 2., 6., 10.] {
        for s in [-1., 1.] {
            k.plate(
                ALLOY,
                [s * 7.72, 2.65, z],
                [0.41, 2.7, 0.44],
                Quat::from_rotation_z(s * 0.78),
            );
            k.panel(GOLD, [s * 6.85, 3.36, z], [0.42, 0.23, 0.5]);
        }
    }
    // Articulated projector pedestal and radial registration marks.
    for i in 0..32 {
        let a = TAU * i as f32 / 32.;
        let (s, c) = a.sin_cos();
        k.plate(
            if i % 4 == 0 { AMBER } else { HULL },
            [1.68 * s, -0.334, 2. + 1.68 * c],
            [0.023, 0.014, 0.107],
            Quat::from_rotation_y(a),
        );
        k.plate(
            if i % 4 == 0 { GOLD } else { ALLOY },
            [1.55 * s, -1.08, 2. + 1.55 * c],
            [0.24, 0.77, 0.12],
            Quat::from_rotation_y(a),
        );
    }
    k.panel(SEAL, [-5.97, 0.55, 0.], [0.17, 4.38, 10.65]);
    k.panel(ALLOY, [-5.21, 1.87, 0.], [1.76, 0.22, 10.65]);
    for (i, z) in staff::POSTS.into_iter().enumerate() {
        let trim = [GOLD, BLUE, MOSS][i];
        let lamp = [AMBER, BLUE, MOSS][i];
        k.panel(ALLOY, [-5.83, 0.18, z], [0.17, 2.94, 2.35]);
        k.panel(SEAL, [-5.73, 0.19, z], [0.09, 2.66, 2.21]);
        k.panel(PANEL, [-5.676, 0.16, z], [0.041, 1.97, 1.21]);
        for side in [-1., 1.] {
            let edge = z + side * 1.13;
            k.panel(HULL, [-5.63, 0., edge], [0.36, 3.35, 0.17]);
            k.panel(trim, [-5.44, 0.21, edge], [0.03, 1.49, 0.1]);
            k.plate(
                ALLOY,
                [-5.14, 1.39, edge],
                [1.13, 0.15, 0.21],
                Quat::from_rotation_z(0.69),
            );
            k.panel(SEAL, [-5.54, -0.58, edge], [0.46, 0.29, 0.23]);
            k.shaft(GOLD, [-5.37, -0.51, edge], [-5.37, 0.57, edge], 0.033);
            k.panel(SEAL, [-5.66, 0.04, z + side * 0.823], [0.12, 1.89, 0.41]);
            for j in 0..10 {
                k.panel(
                    ALLOY,
                    [-5.584, -0.75 + 0.061 * j as f32, z + side * 0.823],
                    [0.041, 0.026, 0.335],
                );
            }
            for j in 0..3 {
                k.readout(
                    [-5.594, 0.09 + j as f32 * 0.243, z + side * 0.823],
                    0.37,
                    (i + j) % 4,
                    0.,
                );
            }
        }
        k.panel(SEAL, [-4.51, 1.48, z], [0.44, 0.61, 2.25]);
        k.panel(WHITE, [-4.64, 1.16, z], [0.15, 0.027, 1.91]);
        k.panel(trim, [-4.275, 1.21, z], [0.04, 0.037, 2.16]);
        k.readout([-4.281, 1.49, z - 0.48], 0.85, 4 + i % 2, 0.);
        for (mid, mask) in [(z + 0.72, 0x77), (z + 0.415, [0x24, 0x5d, 0x6d][i])] {
            for j in 0..7 {
                if (mask >> j) & 1 == 0 {
                    continue;
                }
                let (dy, dz, h, w) = if j % 3 == 0 {
                    (0.188 - j as f32 * 0.0627, 0., 0.029, 0.18)
                } else {
                    (
                        if j < 3 { 0.094 } else { -0.094 },
                        if j % 3 == 1 { 0.09 } else { -0.09 },
                        0.157,
                        0.028,
                    )
                };
                k.panel(lamp, [-4.28, 1.495 + dy, mid + dz], [0.032, h, w]);
            }
        }
        // Cantilevered console with angled side cheeks, rails and a flush touchscreen.
        k.panel(SEAL, [-4.62, -1.09, z], [0.53, 0.97, 1.94]);
        k.panel(ALLOY, [-4.59, -1.495, z], [0.73, 0.16, 2.12]);
        k.panel(HULL, [-4.337, -1.075, z], [0.076, 0.66, 1.17]);
        k.panel(PANEL, [-4.29, -1.072, z], [0.024, 0.589, 1.085]);
        k.panel(SEAL, [-4.59, -0.66, z], [0.84, 0.137, 2.3]);
        k.panel(ALLOY, [-4.59, -0.584, z], [0.812, 0.025, 2.224]);
        k.panel(lamp, [-4.163, -0.65, z], [0.018, 0.03, 1.92]);
        k.panel(SEAL, [-4.443, -0.564, z], [0.413, 0.027, 0.72]);
        k.readout([-4.443, -0.548, z], 0.664, i, FRAC_PI_2);
        for side in [-1., 1.] {
            let u = z + 0.823 * side;
            k.plate(
                ALLOY,
                [-4.34, -1.09, u],
                [0.18, 0.78, 0.23],
                Quat::from_rotation_x(0.29 * side),
            );
            k.panel(trim, [-4.234, -1.12, u], [0.042, 0.36, 0.104]);
            k.plate(
                SEAL,
                [-4.626, -0.47, u],
                [0.129, 0.39, 0.532],
                Quat::from_rotation_z(0.61),
            );
            k.readout(
                [-4.569, -0.43, u],
                0.474,
                if side > 0. { i + 1 } else { 6 + i % 2 },
                0.61,
            );
            for j in 0..6 {
                k.panel(
                    if j == i { lamp } else { HULL },
                    [-4.308, -0.552, u + 0.073 * j as f32 - 0.182],
                    [0.081, 0.036, 0.052],
                );
            }
        }
    }
    for z in [-2., 2.] {
        k.panel(PANEL, [-5.81, -0.04, z], [0.23, 3., 1.33]);
        for s in [-1., 1.] {
            k.shaft(
                ALLOY,
                [-5.52, -1.5, z + s * 0.48],
                [-5.52, 1.72, z + s * 0.48],
                0.081,
            );
        }
        k.panel(SEAL, [-5.58, 0., z], [0.27, 1.8, 0.78]);
        k.readout([-5.43, 0.44, z], 0.71, 1, 0.);
        k.readout([-5.43, -0.09, z], 0.71, 2, 0.);
        k.readout([-5.43, -0.61, z], 0.71, 6, 0.);
    }
}

// Segmented storm shields, radial service trunks and paired antenna outriggers.
// Keep all new hardware outside the axial capture tube.
pub(super) fn truss(k: &mut Kit) {
    for i in 0..48 {
        let a = TAU * (i as f32 + 0.5) / 48.;
        let (s, c) = a.sin_cos();
        let rot = Quat::from_rotation_z(a);
        let at = |r: f32, z: f32| [c * r, s * r, z];
        k.plate(SEAL, at(32., -1.35), [6.65, 3.96, 1.31], rot);
        k.plate(PANEL, at(32., -2.19), [5.73, 3.71, 0.53], rot);
        k.plate(HULL, at(35.42, 1.59), [2.19, 4.4, 4.73], rot);
        k.plate(ALLOY, at(35.41, -0.85), [1.85, 3.96, 0.32], rot);
        k.plate(
            if i % 6 < 2 { GOLD } else { SEAL },
            at(36.55, 1.57),
            [0.18, 3.86, 1.42],
            rot,
        );
        for j in -2..=2 {
            let d = j as f32 * 0.68;
            k.plate(
                if i % 6 == 0 { AMBER } else { WHITE },
                [35.43 * c - d * s, 35.43 * s + d * c, -1.04],
                [0.36, 0.48, 0.115],
                rot,
            );
        }
    }
    for i in 0..8 {
        let a = TAU * i as f32 / 8.;
        let (s, c) = a.sin_cos();
        let rot = Quat::from_rotation_z(a);
        let at = |r: f32, t: f32, z: f32| [r * c - t * s, r * s + t * c, z];
        k.plate(SEAL, at(24., 0., 0.), [8.5, 4., 5.9], rot);
        k.plate(PANEL, at(24., 0., -3.), [7.94, 3.89, 0.47], rot);
        for side in [-1., 1.] {
            k.plate(HULL, at(24., side * 2.04, 0.), [8.42, 0.59, 6.66], rot);
            for j in 0..4 {
                let r = 11. + j as f32 * 2.5;
                k.shaft(
                    ALLOY,
                    at(r, side * 1.61, -2.),
                    at(r + 2.5, side * 1.61, 3.7),
                    0.19,
                );
                k.shaft(
                    GOLD,
                    at(r, side * 1.61, 3.7),
                    at(r + 2.5, side * 1.61, -2.),
                    0.145,
                );
            }
            for z in [-2., 3.7] {
                k.plate(ALLOY, at(15.8, side * 1.61, z), [10.1, 0.46, 0.47], rot);
            }
        }
        k.plate(ALLOY, at(4.44, 0., -31.35), [1.46, 1.63, 2.71], rot);
        k.plate(GOLD, at(4.56, 0., -32.75), [1.07, 1.37, 0.25], rot);
        k.plate(BLUE, at(4.56, 0., -32.911), [0.34, 1.12, 0.16], rot);
        k.plate(
            PANEL,
            at(5.53, 0., -18.2),
            [0.64, 3.71, 19.8],
            rot * Quat::from_rotation_y(0.093),
        );
        for z in [-25., -18., -11.] {
            k.plate(
                HULL,
                at(5.96 + (z + 18.) * 0.093, 0., z),
                [0.44, 3.79, 0.66],
                rot,
            );
        }
    }
    for s in [-1., 1.] {
        for i in 0..7 {
            let x = s * (43. + 8. * i as f32);
            k.panel(HULL, [x, 0., 6.], [2.3, 4.56, 3.21]);
            k.panel(ALLOY, [x, 0., 4.19], [1.8, 3.7, 0.52]);
            for j in [-1., 1.] {
                k.shaft(
                    ALLOY,
                    [x + s * 1.1, 0., 4.88],
                    [x + s * 6.9, 1.49 * j, 6.],
                    0.17,
                );
                k.panel(GOLD, [x, 2.4 * j, 6.], [1.51, 0.76, 1.61]);
            }
        }
        for j in [-1., 1.] {
            k.shaft(HULL, [0., s * 39., 2.], [j * 5.8, s * 45., 2.], 0.36);
            k.panel(SEAL, [j * 5.8, s * 45., 2.], [2.44, 3., 2.4]);
            k.panel(PANEL, [j * 5.8, s * 45., 0.67], [2.3, 2.84, 0.34]);
            k.shaft(ALLOY, [j * 5.8, s * 45., 2.], [j * 5.8, s * 52., 2.], 0.12);
            k.panel(AMBER, [j * 5.8, s * 52., 2.], [0.37, 0.41, 0.37]);
        }
    }
}
