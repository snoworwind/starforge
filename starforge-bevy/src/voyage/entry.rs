//! Detached bow shock in the local hull frame. The pressure front wraps the
//! windward silhouette; the cooling sheet convects along the relative wind.
use super::*;
use bevy::{
    asset::RenderAssetUsages,
    camera::visibility::NoFrustumCulling,
    light::NotShadowCaster,
    mesh::{Indices, MeshVertexBufferLayoutRef, PrimitiveTopology, VertexAttributeValues},
    pbr::{MaterialPipeline, MaterialPipelineKey},
    render::render_resource::{
        AsBindGroup, RenderPipelineDescriptor, SpecializedMeshPipelineError,
    },
    shader::ShaderRef,
};

#[derive(Asset, TypePath, AsBindGroup, Debug, Clone, Default)]
struct Plasma {
    #[uniform(0)]
    state: Vec4,
}

impl Material for Plasma {
    fn fragment_shader() -> ShaderRef {
        "voyage/entry.wesl".into()
    }
    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Premultiplied
    }
    fn enable_prepass() -> bool {
        false
    }
    fn enable_shadows() -> bool {
        false
    }
    fn specialize(
        _pipeline: &MaterialPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        _layout: &MeshVertexBufferLayoutRef,
        _key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        descriptor.primitive.cull_mode = None;
        Ok(())
    }
}

pub(super) fn install(app: &mut App) {
    app.add_plugins(MaterialPlugin::<Plasma>::default())
        .add_systems(OnEnter(GameState::Voyage), spawn)
        .add_systems(
            Update,
            update
                .after(scene::sync)
                .in_set(GameSet::HudMain)
                .run_if(in_state(GameState::Voyage)),
        );
}

fn wind(log: &Journal, f: &Flight) -> Vec3 {
    if log.ground() || log.walker.is_some() || f.boarding.busy() {
        return Vec3::ZERO;
    }
    match f.course {
        // Automatic landing follows the radial axis, regardless of pitch.
        Some(Course::Descent { .. }) if f.progress > 0. && f.progress < 1. => {
            Vec3::Y * f.auto_rates.y
        }
        Some(_) => Vec3::ZERO,
        None => f.velocity,
    }
}

pub(super) fn heat(p: Position, speed: f32) -> f32 {
    // Relative surface density, scale height and top of the luminous layer.
    let (rho, scale, top): (f32, f32, f32) = match p.body {
        1 => (53., 14_500., 160_000.),
        2 => (1., 8_400., 121_000.),
        4 => (0.016, 11_100., 111_000.),
        _ => return 0.,
    };
    let h = p.altitude.max(0.) as f32;
    if speed <= 2050. || h >= top {
        return 0.;
    }
    let smooth = |x: f32| ease(f64::from(x.clamp(0., 1.))) as f32;
    // Sutton-Graves scaling at a fixed nose radius. Compress the upper
    // range so a boosted pass leaves the markings visible in daylight.
    let flux = (rho * (-h / scale).exp()).sqrt() * (speed.min(24_000.) / 10_000.).powi(3);
    -(-16. * flux).exp_m1() * smooth((speed - 2050.) / 3200.) * smooth((top - h) / 36_000.)
}

/// Atmospheric heating load regardless of camera view, used for cockpit
/// thermal spill light, HUD alert, and aerodynamic buffet.
pub(super) fn thermal_load(log: &Journal, f: &Flight) -> f32 {
    heat(log.ship, wind(log, f).length())
}

// Hull-frame ellipsoids for the bow, bridge, belly, engine shoulders and
// outboard hardware. Store mirrored pairs once. The supports share the
// same ellipsoid gradient, even for oblique winds and reverse flight.
struct Envelope {
    centre: [(Vec3, Vec3); 4],
    pairs: [(Vec3, Vec3); 5],
    count: usize,
}

impl Envelope {
    fn new(variant: usize) -> Self {
        let beam = if matches!(variant, 1 | 3) { 24. } else { 22. };
        let drive = if variant == 1 { 17. } else { 10.3 };
        let lobe = |x, y, z, a, b, c| (Vec3::new(x, y, z), Vec3::new(a, b, c));
        let wing = match variant {
            0 => lobe(21.8, 6.8, 28., 3.3, 2.7, 7.6),
            1 => lobe(21., 6.3, 16., 3.4, 3.4, 9.),
            2 => lobe(20.7, 9.7, 25., 3.8, 3.3, 6.8),
            _ => lobe(20.5, 4.7, 22.5, 3.4, 2.9, 8.),
        };
        Self {
            centre: [
                lobe(0., -1.2, -34., 10., 4.2, 6.8),
                lobe(0., 0.5, -10., 14.5, 10., 21.),
                lobe(0., 0., 16., beam, 8.4, 18.),
                lobe(0., -0.4, 31., beam * 0.82, 6.7, 9.),
            ],
            pairs: [
                lobe(20., 0., 13., 5.8, 6.7, 13.),
                wing,
                lobe(drive, -0.4, 34., 5., 5., 6.),
                lobe(5.5, 8., 27., 3.9, 4., 6.),
                // The Prospector has two mining tools outside the nose.
                lobe(7., -1.5, -35., 3., 1.9, 5.),
            ],
            count: if variant == 3 { 5 } else { 4 },
        }
    }

    // Smoothly blend the support points as the pilot banks. The gradient of
    // log-sum-exp on the unit sphere includes a radial correction. This also
    // rounds the gaps between a radiator blade and the engine below it.
    fn point(&self, n: Vec3) -> Vec3 {
        const K: f32 = 0.43;
        let mut point = Vec3::ZERO;
        let mut total = 0.;
        let mut add = |p: Vec3| {
            let weight = (p.dot(n) * K).exp();
            point += p * weight;
            total += weight;
        };
        for (centre, radii) in self.centre {
            add(centre + radii * (radii * n).normalize());
        }
        for &(centre, radii) in &self.pairs[..self.count] {
            let edge = radii * (radii * n).normalize();
            add(centre + edge);
            add(centre.with_x(-centre.x) + edge);
        }
        let support = point / total;
        support + n * (1.1 + total.ln() / K - support.dot(n))
    }
}

// Budget more rings on the pressure front where supports vary rapidly.
// The 23rd azimuthal harmonic still receives over four samples per cycle.
const COLUMNS: usize = 96;
const RIM: f32 = std::f32::consts::FRAC_PI_2;
// Windward angle from the leading point, tail fraction, radiance.
const PROFILE: [(f32, f32, f32); 18] = [
    (0., 0., 0.12),
    (0.12, 0., 0.126),
    (0.25, 0., 0.136),
    (0.405, 0., 0.146),
    (0.58, 0., 0.165),
    (0.75, 0., 0.20),
    (0.92, 0., 0.25),
    (1.075, 0., 0.32),
    (1.24, 0., 0.408),
    (1.41, 0., 0.51),
    (RIM, 0., 0.42),
    (RIM, 0.04, 0.34),
    (RIM, 0.10, 0.24),
    (RIM, 0.20, 0.15),
    (RIM, 0.32, 0.09),
    (RIM, 0.48, 0.049),
    (RIM, 0.71, 0.018),
    (RIM, 1., 0.),
];
// Duplicate the seam column so fragments interpolate a continuous azimuth.
const VERTICES: usize = (COLUMNS + 1) * PROFILE.len();

#[derive(Component)]
struct Shock {
    heat: f32,
    forward: Vec3,
    cross: Vec3,
}

impl Shock {
    // Keep the thermal state across camera changes. Recombination takes
    // a fraction of a second even after the heating flux falls to zero.
    fn advance(&mut self, target: f32, dt: f32) {
        let rate = if target > self.heat { 7. } else { 4.8 };
        self.heat = self.heat.lerp(target, -(-dt * rate).exp_m1());
        if target == 0. && self.heat < 0.002 {
            self.heat = 0.;
        }
    }

    // Parallel transport avoids rolling the wake around its own axis
    // when a sharp turn takes the nose through the old radial axis.
    fn steer(&mut self, direction: Vec3) {
        // A reversal has no unique shortest rotation axis. Preserve
        // the last radial reference instead of choosing a world axis.
        let separation = (self.forward + direction).length();
        let radial = if separation < 0.05 {
            let base = (self.cross - direction * direction.dot(self.cross)).normalize();
            if separation <= 0.002 {
                base
            } else {
                let transported = Quat::from_rotation_arc(self.forward, direction) * self.cross;
                let turn = direction
                    .dot(base.cross(transported))
                    .atan2(base.dot(transported));
                let u = (separation - 0.002) / 0.048;
                Quat::from_axis_angle(direction, turn * u * u * (3. - 2. * u)) * base
            }
        } else {
            Quat::from_rotation_arc(self.forward, direction) * self.cross
        };
        self.forward = direction;
        self.cross = (radial - direction * direction.dot(radial))
            .try_normalize()
            .unwrap_or_else(|| direction.any_orthonormal_vector());
    }
}

fn spawn(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<Plasma>>,
) {
    let mut indices = Vec::with_capacity((VERTICES - COLUMNS) * 6);
    for i in 0..COLUMNS {
        for j in 0..PROFILE.len() - 1 {
            let a = (i * PROFILE.len() + j) as u16;
            let b = ((i + 1) * PROFILE.len() + j) as u16;
            if j != 0 {
                indices.extend([a, b, a + 1]);
            }
            indices.extend([a + 1, b, b + 1]);
        }
    }
    let mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, vec![[0_f32; 3]; VERTICES])
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0_f32, 1., 0.]; VERTICES])
    .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, vec![[0_f32; 4]; VERTICES])
    .with_inserted_indices(Indices::U16(indices));
    commands.spawn((
        Shock {
            heat: 0.,
            forward: Vec3::NEG_Z,
            cross: Vec3::X,
        },
        Mesh3d(meshes.add(mesh)),
        MeshMaterial3d(mats.add(Plasma::default())),
        NoFrustumCulling,
        NotShadowCaster,
        Visibility::Hidden,
        DespawnOnExit(GameState::Voyage),
    ));
}

type Front<'a> = (
    &'a Mesh3d,
    &'a MeshMaterial3d<Plasma>,
    &'a mut Shock,
    &'a mut Transform,
    &'a mut Visibility,
);

fn update(
    pass: Res<Passport>,
    f: Res<Flight>,
    time: Res<Time>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<Plasma>>,
    mut front: Single<Front>,
) {
    if f.panel != Panel::None {
        return;
    }
    let (handle, material, state, transform, visible) = &mut *front;
    let p = pass.log.ship;
    let v = wind(&pass.log, &f);
    if pass.log.ground() || f.boarding.busy() || matches!(f.course, Some(Course::Passage { .. })) {
        state.heat = 0.;
    }
    state.advance(heat(p, v.length()), time.delta_secs().min(0.16));
    if state.heat < 0.002 {
        // Specialize once behind the arrival screen, with a zero-area
        // mesh. First atmospheric contact must not compile a new pipeline.
        visible.set_if_neq(if f.arrival.is_some() {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        });
        return;
    }
    transform.rotation = Quat::from_euler(EulerRot::YXZ, p.yaw, p.pitch, f.bank);
    if let Some(axis) = v.try_normalize() {
        state.steer((transform.rotation.inverse() * axis).normalize());
    }
    // In the cockpit only the thermal spill light is visible.
    if f.cockpit || pass.log.walker.is_some() {
        visible.set_if_neq(Visibility::Hidden);
        return;
    }
    let Some(mut mesh) = meshes.get_mut(&handle.0) else {
        return;
    };
    visible.set_if_neq(Visibility::Inherited);
    let forward = state.forward;
    let up = forward.cross(state.cross);
    let hull = Envelope::new(pass.variant.min(3));
    let t = (pass.log.elapsed.rem_euclid(std::f64::consts::TAU * 10.)) as f32;
    if let Some(mut mat) = materials.get_mut(&material.0) {
        mat.state = Vec4::new(t, state.heat, 0., 0.);
    }
    let (mut positions, mut normals, mut colors) = (None, None, None);
    for (a, values) in mesh.attributes_mut() {
        match values {
            VertexAttributeValues::Float32x3(v) => {
                if a.id == Mesh::ATTRIBUTE_POSITION.id {
                    positions = Some(v);
                } else if a.id == Mesh::ATTRIBUTE_NORMAL.id {
                    normals = Some(v);
                }
            }
            VertexAttributeValues::Float32x4(v) if a.id == Mesh::ATTRIBUTE_COLOR.id => {
                colors = Some(v)
            }
            _ => {}
        }
    }
    if let (Some(positions), Some(normals), Some(colors)) = (positions, normals, colors) {
        fill(&hull, state, up, t, positions, normals, colors);
    }
}

fn fill(
    hull: &Envelope,
    state: &Shock,
    up: Vec3,
    t: f32,
    positions: &mut [[f32; 3]],
    normals: &mut [[f32; 3]],
    colors: &mut [[f32; 4]],
) {
    let forward = state.forward;
    let nose = hull.point(forward);
    let rings = PROFILE.map(|(angle, tail, glow)| {
        let (side, along) = angle.sin_cos();
        (forward * along, side, tail, angle / RIM - 1. + tail, glow)
    });
    for i in 0..COLUMNS {
        let a = std::f32::consts::TAU * i as f32 / COLUMNS as f32;
        let (sine, cosine) = a.sin_cos();
        let radial = state.cross * cosine + up * sine;
        let streak = (a * 19. + 2. * (a * 5. + t * 0.6).sin()).cos();
        let length = (12. + 23. * state.heat) * (1. + 0.25 * streak + 0.15 * (a * 7.).sin());
        let rim = hull.point(radial);
        // A wind normal aligned with a swept corner catches more flux
        // than the lee of a broad, nearly planar span.
        let lobe = (0.4 + 0.64 * radial.dot(rim.normalize()).max(0.).powi(3)).min(1.);
        for (j, &(axis, side, tail, along, glow)) in rings.iter().enumerate() {
            let k = i * PROFILE.len() + j;
            let normal = axis + radial * side;
            if tail == 0. {
                let point = match j {
                    0 => nose,
                    _ if side == 1. => rim,
                    _ => hull.point(normal),
                };
                positions[k] = point.to_array();
                normals[k] = normal.to_array();
            } else {
                let wave = (a * 11. + tail * 12. - t * 6.8).sin();
                let ripple = (a * 23. + tail * 19. - t * 11.4).cos();
                let flare = 4. + 1.6 * wave + 0.72 * ripple + streak;
                let point = rim - forward * (tail * length) + radial * (tail * flare);
                positions[k] = point.to_array();
                normals[k] = (radial + forward * (flare / length)).normalize().to_array();
            }
            colors[k] = [a, along, glow, 1. + (lobe - 1.) * side];
        }
    }
    let seam = COLUMNS * PROFILE.len();
    for j in 0..PROFILE.len() {
        positions[seam + j] = positions[j];
        normals[seam + j] = normals[j];
        colors[seam + j] = colors[j];
        colors[seam + j][0] = std::f32::consts::TAU;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_flow_field_is_periodic_and_the_open_wake_dies_to_zero() {
        let mut points = vec![[0.; 3]; VERTICES];
        let mut normals = vec![[0.; 3]; VERTICES];
        let mut colors = vec![[0.; 4]; VERTICES];
        for (i, axis) in [Vec3::NEG_Y, Vec3::Z, Vec3::X, Vec3::ONE.normalize()]
            .into_iter()
            .enumerate()
        {
            let hull = Envelope::new(i);
            let state = Shock {
                heat: 1.,
                forward: axis,
                cross: axis.any_orthonormal_vector(),
            };
            fill(
                &hull,
                &state,
                axis.cross(state.cross),
                11.3,
                &mut points,
                &mut normals,
                &mut colors,
            );
            let end = COLUMNS * PROFILE.len();
            assert_eq!(points[..PROFILE.len()], points[end..]);
            assert_eq!(normals[..PROFILE.len()], normals[end..]);
            assert!(normals.iter().all(|v| Vec3::from_array(*v).is_normalized()));
            for column in colors.chunks(PROFILE.len()) {
                assert!(column.windows(2).all(|p| p[1][1] > p[0][1]));
                assert_eq!(column.last().unwrap()[2], 0.);
                assert!(column.iter().all(|v| (0.4..=1.).contains(&v[3])));
            }
        }
    }

    #[test]
    fn shock_stands_clear_of_the_prow_belly_and_engine_shoulders() {
        for variant in 0..4 {
            let hull = Envelope::new(variant);
            assert!(hull.point(Vec3::NEG_Z).z < -39.);
            assert!(hull.point(Vec3::NEG_Y).y < -7.);
            assert!(hull.point(Vec3::X).x > 24.);
            for i in 0..COLUMNS {
                let a = std::f32::consts::TAU * i as f32 / COLUMNS as f32;
                let n = Vec3::new(a.cos(), a.sin(), 0.);
                let p = hull.point(n);
                assert!(p.is_finite() && p.dot(n) > 6.);
                assert!(p.distance(hull.point(n.reflect(Vec3::X)).reflect(Vec3::X)) < 0.001);
            }
        }
    }

    #[test]
    fn detached_shock_encloses_the_four_stern_silhouettes_in_crosswinds() {
        // Extremal points on the visible GLBs, in metres relative to the
        // ship origin. Diagonal supports are tighter than the axial bounds.
        for (variant, tip) in [
            Vec3::new(23.84, 8.47, 33.09),
            Vec3::new(21.24, 8.90, 21.33),
            Vec3::new(22.96, 11.53, 28.93),
            Vec3::new(22.92, 5.73, 24.83),
        ]
        .into_iter()
        .enumerate()
        {
            let hull = Envelope::new(variant);
            for i in 0..320 {
                let y = (i as f32 + 0.5) / 160. - 1.;
                let (s, c) = (2.3999631 * i as f32).sin_cos();
                let r = (1. - y * y).sqrt();
                let n = Vec3::new(r * c, y, r * s);
                let point = hull.point(n);
                for corner in [
                    tip,
                    tip.with_x(-tip.x),
                    Vec3::new(23.81, 4.74, 9.18),
                    Vec3::new(2.46, 8.06, -18.99),
                ] {
                    assert!(n.dot(point - corner) > 0.4, "{variant} {n:?} {corner:?}");
                }
            }
        }
    }

    #[test]
    fn a_turn_through_the_radial_axis_transports_the_plasma_without_a_roll() {
        let mut shock = Shock {
            heat: 0.,
            forward: Vec3::NEG_Z,
            cross: Vec3::X,
        };
        shock.steer(Vec3::X);
        assert!(shock.cross.distance(Vec3::Z) < 1e-5);
        shock.steer(Vec3::NEG_Z);
        assert!(shock.cross.distance(Vec3::X) < 1e-5);
        shock.cross = (Vec3::X + Vec3::Y).normalize();
        let radial = shock.cross;
        shock.steer(Vec3::Z);
        assert!(shock.cross.distance(radial) < 1e-5);
        shock.steer((Vec3::NEG_Z + Vec3::X * 0.0001).normalize());
        assert!(shock.cross.dot(radial) > 0.99999);
        assert!(shock.cross.is_normalized());
        assert!(shock.cross.dot(shock.forward).abs() < 1e-5);
    }

    #[test]
    fn wake_is_continuous_across_near_reversals() {
        let mut previous = Vec3::X;
        for step in 0..=60 {
            let mut shock = Shock {
                heat: 1.,
                forward: Vec3::NEG_Z,
                cross: Vec3::X,
            };
            shock.steer(Quat::from_rotation_y(step as f32 * 0.001) * Vec3::Z);
            assert!(previous.dot(shock.cross) > 0.99);
            previous = shock.cross;
        }
    }

    #[test]
    fn reentry_cools_without_a_cutoff_and_at_the_same_rate_across_frame_rates() {
        for fps in [20, 60, 144] {
            let mut shock = Shock {
                heat: 0.,
                forward: Vec3::NEG_Z,
                cross: Vec3::X,
            };
            let dt = 1. / fps as f32;
            for _ in 0..fps {
                shock.advance(1., dt);
            }
            let peak = shock.heat;
            assert!(peak > 0.99 && peak < 1.);
            shock.advance(0., dt);
            assert!(shock.heat > 0.72 && shock.heat < peak);
            for _ in 1..fps {
                shock.advance(0., dt);
            }
            assert!((shock.heat - peak * (-4.8_f32).exp()).abs() < 1e-5);
            for _ in 0..fps {
                shock.advance(0., dt);
            }
            assert_eq!(shock.heat, 0.);
        }
    }

    #[test]
    fn no_heat_in_a_vacuum_or_slow_flight() {
        for body in 0..BODIES.len() {
            let mut p = Position::anchor(body);
            p.altitude = 52_000.;
            assert_eq!(heat(p, 1800.), 0.);
            assert_eq!(heat(p, 9900.) > 0., matches!(body, 1 | 2 | 4));
            p.altitude = 220_000.;
            assert_eq!(heat(p, 90_000.), 0.);
        }
    }

    #[test]
    fn orbital_descent_heats_the_windward_side_then_fades_before_landing() {
        let mut log = Journal::new(2);
        let mut from = sites::orbit(2, sites::CORSICA);
        from.altitude = 168_000.;
        let mut f = Flight {
            course: Some(Course::Descent { from }),
            ..default()
        };
        let mut prev = from;
        let mut peak = 0_f32;
        let mut last = 0_f32;
        let dt = handling::descent_duration(from) / 2400.;
        for i in 1..=2400 {
            f.progress = i as f32 / 2400.;
            log.ship = handling::descend(from, f64::from(f.progress));
            f.auto_rates = avionics::rates(prev, log.ship, dt);
            let wind = wind(&log, &f);
            assert!(wind.y <= 0.);
            let load = heat(log.ship, wind.length());
            assert!((load - last).abs() < 0.05);
            peak = peak.max(load);
            last = load;
            prev = log.ship;
        }
        assert!(peak > 0.5);
        assert_eq!(last, 0.);
        f.course = None;
        f.velocity = Vec3::new(314., -2015., -8562.);
        assert_eq!(wind(&log, &f), f.velocity);
        let thermal = thermal_load(&log, &f);
        f.cockpit = true;
        assert_eq!(thermal_load(&log, &f), thermal);
        assert_eq!(wind(&log, &f), f.velocity);
        f.cockpit = false;
        log.walker = Some(log.ship);
        assert_eq!(wind(&log, &f), Vec3::ZERO);
    }
}
