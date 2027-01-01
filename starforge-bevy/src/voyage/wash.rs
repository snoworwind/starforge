//! Vertical landing burn and regolith ejecta. All distances are metres in
//! the observer's tangent frame. One shared mask and a single transparent
//! batch for the local ship, with no shadow map or depth prepass.
use super::{BODIES, Course, Flight, GameState, Journal, Passport, ships};
use bevy::{
    asset::RenderAssetUsages,
    camera::visibility::NoFrustumCulling,
    image::ImageSampler,
    light::NotShadowCaster,
    mesh::{Indices, PrimitiveTopology, VertexAttributeValues},
    prelude::*,
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
};

const GRAINS: usize = 24;
const QUADS: usize = 4 * (GRAINS + 1 + 3 * 3);
const SIZE: u32 = 64;

// The twelve ventral ports in voyage_ships::attitude_cluster, at the
// outer face of the carbon insert. The Insurgent has a longer right spar.
pub(super) fn clusters(variant: usize) -> [Vec3; 4] {
    let (forward, aft) = if variant == 2 {
        ((-4.95, 7.767), (-5.32, 12.933))
    } else {
        ((-4.683, 0.813), (-4.683, 5.979))
    };
    [
        Vec3::new(-12.197, -4.683, -2.64),
        Vec3::new(-12.197, -5.09, 9.81),
        Vec3::new(12.197, forward.0, forward.1),
        Vec3::new(12.197, aft.0, aft.1),
    ]
    .map(|p| p - Vec3::Y * 0.239)
}

/// Estimated vertical load for the cockpit gauge and the visible jet.
/// Ascent uses the second derivative of the 80 m quintic trajectory.
/// Descent follows the countdown curve, including its initial downstroke.
pub(super) fn lift(f: &Flight, log: &Journal, agl: f64) -> Option<f32> {
    let accel = match f.course {
        Some(Course::Passage { .. }) => return None,
        Some(course @ Course::Ascent { .. }) => {
            let t = f.progress;
            80. * 60. * t * (1. - t) * (1. - 2. * t) / course.duration().powi(2)
        }
        Some(Course::Descent { from }) => super::handling::descent_acceleration(
            from.altitude - log.ship.altitude,
            agl - f64::from(ships::GROUND_CLEARANCE),
            f64::from(f.progress),
        ),
        None if !log.ground() && crate::voyage::nav::landable(log.ship.body) && agl < 190. => {
            f.feel.accel.y
        }
        None => return None,
    };
    let body = &BODIES[log.ship.body];
    let gravity = body.gravity * (body.radius / (body.radius + log.ship.altitude)).powi(2);
    Some(((gravity as f32 + accel) / 18.).clamp(0., 1.))
}

pub(super) struct Frame {
    pub agl: f32,
    pub rotation: Quat,
    pub camera: Transform,
    pub daylight: f32,
    pub apron: f32,
    pub grade: Vec2,
}

pub(super) struct Wash {
    entity: Entity,
    handle: Handle<Mesh>,
    visible: bool,
    last_burn: Option<f64>,
}

fn mask() -> Image {
    let mut pixels = Vec::with_capacity((SIZE * SIZE * 4) as usize);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let r = (Vec2::new(x as f32, y as f32) + 0.5) * (2. / SIZE as f32) - 1.;
            let a = (1. - r.length_squared()).max(0.);
            pixels.extend([255, 255, 255, (255. * a * a * a).round() as u8]);
        }
    }
    let mut image = Image::new(
        Extent3d {
            width: SIZE,
            height: SIZE,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        pixels,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.sampler = ImageSampler::linear();
    image
}

fn batch() -> Mesh {
    let mut uv = Vec::with_capacity(QUADS * 4);
    let mut indices = Vec::with_capacity(QUADS * 6);
    for i in 0..QUADS {
        // Start each jet at the mask equator so it lights the nozzle lip.
        let top = if i >= 4 * (GRAINS + 1) && (i - 4 * (GRAINS + 1)) % 3 != 2 {
            0.5
        } else {
            0.
        };
        uv.extend([[0., top], [1., top], [1., 1.], [0., 1.]]);
        let j = (i * 4) as u16;
        indices.extend([j, j + 1, j + 2, j, j + 2, j + 3]);
    }
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, vec![[0.; 3]; QUADS * 4])
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0., 1., 0.]; QUADS * 4])
    .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, vec![[0.; 4]; QUADS * 4])
    .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uv)
    .with_inserted_indices(Indices::U16(indices))
}

impl Wash {
    pub(super) fn spawn(
        commands: &mut Commands,
        meshes: &mut Assets<Mesh>,
        materials: &mut Assets<StandardMaterial>,
        images: &mut Assets<Image>,
    ) -> Self {
        let handle = meshes.add(batch());
        let entity = commands
            .spawn((
                Name::new("Vertical exhaust and ejecta"),
                Mesh3d(handle.clone()),
                MeshMaterial3d(materials.add(StandardMaterial {
                    base_color_texture: Some(images.add(mask())),
                    alpha_mode: AlphaMode::Blend,
                    unlit: true,
                    cull_mode: None,
                    fog_enabled: false,
                    ..default()
                })),
                Visibility::Hidden,
                NotShadowCaster,
                NoFrustumCulling,
                DespawnOnExit(GameState::Voyage),
            ))
            .id();
        Self {
            entity,
            handle,
            visible: false,
            last_burn: None,
        }
    }

    pub(super) fn update(
        &mut self,
        commands: &mut Commands,
        meshes: &mut Assets<Mesh>,
        mut frame: Frame,
        pass: &Passport,
        f: &Flight,
    ) {
        let log = &pass.log;
        let load = lift(f, log, f64::from(frame.agl));
        let external = !f.cockpit && log.walker.is_none() && !f.boarding.busy();
        let near = external && frame.agl < 190. && crate::voyage::nav::landable(log.ship.body);
        if near && load.is_some() {
            self.last_burn = Some(log.elapsed);
        } else if !near
            || !log.ground()
            || self.last_burn.is_some_and(|time| log.elapsed - time >= 1.6)
        {
            self.last_burn = None;
        }
        let show = self.last_burn.is_some();
        if show != self.visible {
            self.visible = show;
            commands.entity(self.entity).insert(if show {
                Visibility::Inherited
            } else {
                Visibility::Hidden
            });
        }
        if let Some(last) = self.last_burn
            && let Some(mut mesh) = meshes.get_mut(&self.handle)
        {
            if frame.apron > 0. && frame.agl < 46. + ships::GROUND_CLEARANCE {
                // Use a local gradient for all four engine banks and grains.
                // This avoids a separate geological sample per particle.
                let probe = |axis| {
                    let mut p = log.ship;
                    p.advance(axis * 15.);
                    super::terrain::height(p.body, p.up) as f32
                };
                let slope = |axis: bevy::math::DVec3| (probe(axis) - probe(-axis)) / 30.;
                frame.grade = Vec2::new(slope(bevy::math::DVec3::X), slope(bevy::math::DVec3::Z));
            }
            frame.write(
                &mut mesh,
                pass.variant,
                log.ship.body,
                log.elapsed,
                load,
                (log.elapsed - last) as f32,
            );
        }
    }
}

fn smooth(x: f32) -> f32 {
    let a = x.clamp(0., 1.);
    a * a * (3. - 2. * a)
}

impl Frame {
    // Intersect the actual nozzle axis with the local inclined plane.
    fn strike(&self, port: Vec3, margin: f32) -> Option<f32> {
        let down = self.rotation * Vec3::NEG_Y;
        let closing = self.grade.dot(down.xz()) - down.y;
        (closing > 0.05)
            .then(|| ((self.agl + port.y - self.grade.dot(port.xz()) - margin) / closing).max(0.))
    }

    fn write(
        &self,
        mesh: &mut Mesh,
        variant: usize,
        body: usize,
        time: f64,
        load: Option<f32>,
        coast: f32,
    ) {
        let (mut vertices, mut colors) = (None, None);
        for (a, values) in mesh.attributes_mut() {
            match values {
                VertexAttributeValues::Float32x3(v) if a.id == Mesh::ATTRIBUTE_POSITION.id => {
                    vertices = Some(v)
                }
                VertexAttributeValues::Float32x4(v) if a.id == Mesh::ATTRIBUTE_COLOR.id => {
                    colors = Some(v)
                }
                _ => {}
            }
        }
        let (Some(vertices), Some(colors)) = (vertices, colors) else {
            return;
        };
        let proximity = self.apron * smooth((36. + ships::GROUND_CLEARANCE - self.agl) / 36.);
        // In a hover or away from the apron only the ports are visible.
        // Collapse stale quads before rasterization, skipping 96 trajectories
        // and their transparent overdraw without resizing the shared mesh.
        let mut i = if proximity > 0. {
            0
        } else {
            let end = 4 * 4 * (GRAINS + 1);
            vertices[..end].fill([0.; 3]);
            colors[..end].fill([0.; 4]);
            end
        };
        let mut quad = |a: Vec3, b: Vec3, u: Vec3, v: Vec3, color: Vec4| {
            vertices[i..i + 4].copy_from_slice(&[a - u, a + u, b + v, b - v].map(|v| v.to_array()));
            colors[i..i + 4].fill(color.to_array());
            i += 4;
        };
        let right = self.camera.rotation * Vec3::X;
        let up = self.camera.rotation * Vec3::Y;
        let centres = clusters(variant).map(|v| self.rotation * v);
        let power = load.unwrap_or(0.).sqrt() * smooth((190. - self.agl) / 85.);
        if proximity > 0. {
            let gravity = BODIES[body].gravity as f32;
            let air = matches!(body, 1 | 2);
            let tint = match body {
                1 => Vec3::new(0.64, 0.39, 0.15),
                2 => Vec3::new(0.48, 0.36, 0.21),
                4 => Vec3::new(0.66, 0.26, 0.12),
                _ => Vec3::new(0.48, 0.46, 0.43),
            } * (0.085 + self.daylight.sqrt() * 1.15);
            let dust = proximity * load.unwrap_or(gravity / 18.).sqrt();
            for (bank, centre) in centres.into_iter().enumerate() {
                let Some(range) = self.strike(centre, 0.06) else {
                    for _ in 0..=GRAINS {
                        quad(Vec3::ZERO, Vec3::ZERO, Vec3::ZERO, Vec3::ZERO, Vec4::ZERO);
                    }
                    continue;
                };
                let strike = centre + self.rotation * Vec3::NEG_Y * range;
                let floor = strike.with_y(-self.agl + 0.06 + self.grade.dot(strike.xz()));
                let x = Vec3::new(1., self.grade.x, 0.) * 4.8;
                let z = Vec3::new(0., self.grade.y, 1.) * 3.7;
                quad(
                    floor - z,
                    floor + z,
                    x,
                    x,
                    Vec4::new(0.37, 0.77, 1.18, power * proximity * 0.42),
                );
                for k in 0..GRAINS {
                    // Stratify launch times. A grain finishes its own trajectory
                    // after shutdown but never starts a new one.
                    let seed = (k + bank * GRAINS) as u32;
                    // Each bank has six matched speed bands in every quadrant.
                    // Independent phase offsets avoid a rotating sheet of dust.
                    let speed = ((k / 4) as f32 + 0.5) / (GRAINS / 4) as f32;
                    let phase = f64::from(super::terrain::scramble(seed + 1)) / 4294967296.;
                    let life = (0.58 + 0.42 * speed) * if air { 1.4 } else { 1.05 };
                    let t = (time / f64::from(life) + phase).fract() as f32;
                    let age = t * life;
                    let (s, c) = (std::f32::consts::FRAC_PI_2 * (k % 4) as f32
                        + (k / 4) as f32 * 2.3999631
                        + bank as f32 * 0.73)
                        .sin_cos();
                    let radius =
                        0.6 + (11. + 18. * speed) * age * if air { 1. - 0.43 * t } else { 1. };
                    let h = if air {
                        (1.2 + speed) * age
                    } else {
                        0.5 * gravity * age * (life - age)
                    };
                    let p = floor + x * (c * radius / 4.8) + z * (s * radius / 3.7) + Vec3::Y * h;
                    let extent = (0.8 + 4. * t) * if air { 1.35 } else { 0.81 };
                    let w = right * extent;
                    let v = up * (extent * if air { 0.67 } else { 0.17 });
                    let opacity = if age < coast {
                        0.
                    } else {
                        dust * 0.38 * smooth(t * 6.) * (1. - t).powi(2)
                    };
                    quad(p - v, p + v, w, w, tint.extend(opacity));
                }
            }
        }
        let down = self.rotation * Vec3::NEG_Y;
        for (bank, centre) in centres.into_iter().enumerate() {
            let side = down
                .cross(self.camera.translation - centre)
                .try_normalize()
                .unwrap_or(right);
            for j in -1..=1 {
                let p = centre + self.rotation * Vec3::X * (0.508 * j as f32);
                let pulse =
                    1. + 0.065 * (time * 24. + (bank as f64 + f64::from(j)) * 2.4).sin() as f32;
                let length = (1.35 + 4.5 * power) * pulse;
                let axis = down * length.min(self.strike(p, 0.1).unwrap_or(length));
                quad(
                    p,
                    p + axis,
                    side * 0.24,
                    side * 0.88,
                    Vec4::new(0.19, 0.59, 1.6, 0.55 * power),
                );
                quad(
                    p,
                    p + axis * 0.68,
                    side * 0.15,
                    side * 0.25,
                    Vec4::new(1.55, 2.4, 3.3, 0.98 * power),
                );
                let halo = right * 0.57;
                quad(
                    p - up * 0.57,
                    p + up * 0.57,
                    halo,
                    halo,
                    Vec4::new(0.54, 1.13, 2.2, 0.47 * power),
                );
            }
        }
        debug_assert_eq!(i, QUADS * 4);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vertical_burn_uses_the_belly_instead_of_the_main_drive() {
        let mut log = Journal::new(2);
        log.ship.altitude = 100.;
        let mut f = Flight::default();
        assert_eq!(lift(&f, &log, 1000.), None);
        f.set_course(Course::Ascent { from: log.ship });
        let hover = lift(&f, &log, 100.).unwrap();
        assert!((0.54..0.55).contains(&hover));
        f.progress = 0.22;
        assert!(lift(&f, &log, 100.).unwrap() > hover);
        f.progress = 0.78;
        assert!(lift(&f, &log, 100.).unwrap() < hover);
        assert_eq!(f.engine_power(&log), 0.);
        let pad = super::super::terrain::height(2, log.ship.up);
        log.ship.altitude = pad + 80. + f64::from(ships::GROUND_CLEARANCE);
        let from = log.ship;
        let course = Course::Descent { from };
        f.set_course(course);
        f.progress = 2. / course.duration();
        log.ship = super::super::handling::descend(from, f64::from(f.progress));
        assert!((0.30..0.34).contains(&lift(&f, &log, log.ship.altitude - pad).unwrap()));
        f.progress = 0.85;
        log.ship = super::super::handling::descend(from, f64::from(f.progress));
        assert!(lift(&f, &log, log.ship.altitude - pad).unwrap() > hover);
        assert_eq!(f.engine_power(&log), 0.);
        f.set_course(Course::Passage {
            from: log.ship,
            to: super::super::Position::anchor(3),
            km: 1.,
        });
        assert!(lift(&f, &log, 100.).is_none());
        assert!(f.engine_power(&log) > 1.);
    }

    #[test]
    fn all_ascent_profiles_brake_without_negative_lift_and_finish_at_hover() {
        for body in 0..5 {
            let mut log = Journal::new(body);
            log.ship.altitude = ships::GROUND_CLEARANCE.into();
            let course = Course::Ascent { from: log.ship };
            let mut f = Flight::default();
            f.set_course(course);
            for i in 0..=100 {
                f.progress = i as f32 * 0.01;
                super::super::trajectory(course, &mut log, f64::from(f.progress));
                let load = lift(&f, &log, log.ship.altitude).unwrap();
                assert!(load > 0. && load < 1., "body {body} at {i}%");
            }
            let end = lift(&f, &log, log.ship.altitude);
            f.course = None;
            assert_eq!(lift(&f, &log, log.ship.altitude), end);
        }
    }

    #[test]
    fn nozzles_and_footprints_stay_registered_at_touchdown() {
        let mut mesh = batch();
        assert_eq!(mesh.count_vertices(), 544);
        let frame = Frame {
            agl: ships::GROUND_CLEARANCE,
            rotation: Quat::from_rotation_y(1.17),
            camera: Transform::from_xyz(0., 8., 86.),
            daylight: 0.5,
            apron: 1.,
            grade: Vec2::ZERO,
        };
        for angle in [std::f32::consts::FRAC_PI_2, std::f32::consts::PI] {
            let away = Frame {
                rotation: Quat::from_rotation_z(angle),
                ..frame
            };
            away.write(&mut mesh, 0, 3, 86400., Some(1.), 0.);
            let Some(VertexAttributeValues::Float32x4(colors)) =
                mesh.attribute(Mesh::ATTRIBUTE_COLOR)
            else {
                panic!()
            };
            let split = 16 * (1 + GRAINS);
            assert!(colors[..split].iter().all(|c| c[3] == 0.));
            assert!(colors[split..].iter().any(|c| c[3] > 0.));
        }
        let slope = Frame {
            grade: Vec2::new(0.21, -0.11),
            rotation: Quat::from_rotation_z(0.2),
            ..frame
        };
        for port in clusters(0) {
            let p = slope.rotation * port;
            let hit = p + slope.rotation * Vec3::NEG_Y * slope.strike(p, 0.).unwrap();
            assert!((hit.y + slope.agl - slope.grade.dot(hit.xz())).abs() < 1e-5);
        }
        for variant in 0..4 {
            frame.write(&mut mesh, variant, 3, 86400.54, Some(1.), 0.);
            let Some(VertexAttributeValues::Float32x3(points)) =
                mesh.attribute(Mesh::ATTRIBUTE_POSITION)
            else {
                panic!()
            };
            for (bank, centre) in clusters(variant).into_iter().enumerate() {
                let start = 4 * (4 * (GRAINS + 1) + 9 * bank);
                for j in 0..3 {
                    let i = start + j * 12;
                    let root = (Vec3::from(points[i]) + Vec3::from(points[i + 1])) * 0.5;
                    let nozzle = frame.rotation * (centre + Vec3::X * ((j as f32 - 1.) * 0.508));
                    assert!(root.distance(nozzle) < 1e-4);
                    assert!(points[i + 2][1] >= -frame.agl);
                }
            }
        }
        let hover = Frame { agl: 90., ..frame };
        hover.write(&mut mesh, 2, 2, 86400.54, Some(0.56), 0.);
        let Some(VertexAttributeValues::Float32x3(points)) =
            mesh.attribute(Mesh::ATTRIBUTE_POSITION)
        else {
            panic!()
        };
        let ground_end = 4 * 4 * (GRAINS + 1);
        assert!(points[..ground_end].iter().all(|&p| p == [0.; 3]));
        assert!(points[ground_end..].iter().any(|&p| p != [0.; 3]));
        frame.write(&mut mesh, 2, 2, 86400.54, None, 1.6);
        let Some(VertexAttributeValues::Float32x4(colors)) = mesh.attribute(Mesh::ATTRIBUTE_COLOR)
        else {
            panic!()
        };
        assert!(colors.iter().all(|c| c[3] == 0.));
    }
}
