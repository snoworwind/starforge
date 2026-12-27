//! Detached bow shock in the local hull frame. The pressure front wraps the
//! windward silhouette; the cooling sheet convects along the relative wind.
use super::*;
use bevy::{
    asset::RenderAssetUsages,
    camera::visibility::NoFrustumCulling,
    light::NotShadowCaster,
    mesh::{Indices, PrimitiveTopology, VertexAttributeValues},
};

pub(super) fn install(app: &mut App) {
    app.add_systems(OnEnter(GameState::Voyage), spawn)
        .add_systems(
            Update,
            update
                .after(scene::sync)
                .in_set(GameSet::HudMain)
                .run_if(in_state(GameState::Voyage)),
        );
}

fn velocity(log: &Journal, f: &Flight) -> Vec3 {
    if log.ground() || log.walker.is_some() || f.cockpit || f.boarding.busy() {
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
    let smooth = |x: f32| ease(f64::from(x.clamp(0., 1.))) as f32;
    // Sutton-Graves scaling at a fixed nose radius. Compress the upper
    // range so a boosted pass leaves the markings visible in daylight.
    let flux = (rho * (-h / scale).exp()).sqrt() * (speed.min(24_000.) / 10_000.).powi(3);
    (1. - (-16. * flux).exp()) * smooth((speed - 2050.) / 3200.) * smooth((top - h) / 36_000.)
}

/// Atmospheric heating load regardless of camera view, used for cockpit
/// thermal spill light, HUD alert, and aerodynamic buffet.
pub(super) fn thermal_load(log: &Journal, f: &Flight) -> f32 {
    if log.ground() || log.walker.is_some() || f.boarding.busy() {
        return 0.;
    }
    let speed = match f.course {
        Some(Course::Descent { .. }) if f.progress > 0. && f.progress < 1. => f.auto_rates.y.abs(),
        Some(_) => 0.,
        None => f.velocity.length(),
    };
    heat(log.ship, speed)
}

// Smooth support of the bow, pressure hull, engine shoulders and transom.
// n varies from stagnation to grazing incidence. Blending the support points
// avoids popping between sections when the pilot rolls through a crosswind.
fn envelope(n: Vec3, beam: f32) -> Vec3 {
    let hull = [
        (-34., -1.2, Vec3::new(7., 3.9, 6.4)),
        (-10., 0.5, Vec3::new(12., 8.5, 21.)),
        (16., 0., Vec3::new(beam, 8.2, 18.)),
        (31., -0.4, Vec3::new(beam * 0.82, 6.7, 9.)),
    ];
    let mut point = Vec3::ZERO;
    let mut total = 0.;
    for (z, y, radii) in hull {
        let p = Vec3::new(0., y, z) + radii * (radii * n).normalize();
        let weight = (p.dot(n) * 0.52).exp();
        point += p * weight;
        total += weight;
    }
    let support = point / total;
    // Gradient of the smooth support function on the unit sphere.
    support + n * (0.78 + total.ln() / 0.52 - support.dot(n))
}

const COLUMNS: usize = 128;
const RIM: f32 = std::f32::consts::FRAC_PI_2;
// Windward angle from the leading point, tail fraction, radiance.
const PROFILE: [(f32, f32, f32); 16] = [
    (0., 0., 0.12),
    (0.09, 0., 0.124),
    (0.19, 0., 0.13),
    (0.36, 0., 0.14),
    (0.67, 0., 0.18),
    (0.95, 0., 0.26),
    (1.20, 0., 0.38),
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
const VERTICES: usize = COLUMNS * PROFILE.len();

#[derive(Component)]
struct Shock {
    heat: f32,
    // Transport this axis instead of choosing a new seed every frame.
    cross: Vec3,
}

fn spawn(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
) {
    let mut indices = Vec::with_capacity((VERTICES - COLUMNS) * 6);
    for i in 0..COLUMNS {
        for j in 0..PROFILE.len() - 1 {
            let a = (i * PROFILE.len() + j) as u16;
            let b = (((i + 1) % COLUMNS) * PROFILE.len() + j) as u16;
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
            cross: Vec3::X,
        },
        Mesh3d(meshes.add(mesh)),
        MeshMaterial3d(mats.add(StandardMaterial {
            alpha_mode: AlphaMode::Add,
            unlit: true,
            cull_mode: None,
            ..default()
        })),
        NoFrustumCulling,
        NotShadowCaster,
        Visibility::Hidden,
        DespawnOnExit(GameState::Voyage),
    ));
}

fn update(
    pass: Res<Passport>,
    f: Res<Flight>,
    time: Res<Time>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut front: Single<(&Mesh3d, &mut Shock, &mut Transform, &mut Visibility)>,
) {
    if f.panel != Panel::None {
        return;
    }
    let (handle, state, transform, visible) = &mut *front;
    let p = pass.log.ship;
    let v = velocity(&pass.log, &f);
    let target = heat(p, v.length());
    // Allow faint heat to accumulate across frames, even at high FPS.
    state.heat = if target > 0. {
        state
            .heat
            .lerp(target, 1. - (-time.delta_secs() * 7.).exp())
    } else {
        0.
    };
    if state.heat < 0.002 {
        visible.set_if_neq(Visibility::Hidden);
        return;
    }
    let Some(mut mesh) = meshes.get_mut(&handle.0) else {
        return;
    };
    visible.set_if_neq(Visibility::Inherited);
    transform.rotation = Quat::from_euler(EulerRot::YXZ, p.yaw, p.pitch, f.bank);
    let forward = transform.rotation.inverse() * v.normalize();
    state.cross = (state.cross - forward * forward.dot(state.cross))
        .try_normalize()
        .unwrap_or_else(|| forward.any_orthonormal_vector());
    let up = forward.cross(state.cross);
    let beam = [22., 24., 22., 24.][pass.variant.min(3)];
    let t = (pass.log.elapsed.rem_euclid(std::f64::consts::TAU * 10.)) as f32;
    // Update the two existing buffers in place. Topology and asset
    // handles are fixed for the entire flight.
    let (mut positions, mut colors) = (None, None);
    for (a, values) in mesh.attributes_mut() {
        match values {
            VertexAttributeValues::Float32x3(v) if a.id == Mesh::ATTRIBUTE_POSITION.id => {
                positions = Some(v)
            }
            VertexAttributeValues::Float32x4(v) if a.id == Mesh::ATTRIBUTE_COLOR.id => {
                colors = Some(v)
            }
            _ => {}
        }
    }
    let (Some(positions), Some(colors)) = (positions, colors) else {
        return;
    };
    for i in 0..COLUMNS {
        let a = std::f32::consts::TAU * i as f32 / COLUMNS as f32;
        let radial = state.cross * a.cos() + up * a.sin();
        let streak = (a * 19. + 2. * (a * 5. + t * 0.6).sin()).cos();
        let length = (16. + 30. * state.heat) * (1. + 0.19 * streak + 0.12 * (a * 7.).sin());
        let rim = envelope(radial, beam);
        for (j, (angle, tail, glow)) in PROFILE.into_iter().enumerate() {
            let wave = (a * 11. + tail * 12. - t * 6.8).sin();
            let ripple = (a * 23. - tail * 19. - t * 11.4).cos();
            let point = if angle < RIM {
                envelope(forward * angle.cos() + radial * angle.sin(), beam)
            } else {
                rim - forward * (tail * length)
                    + radial * (tail * (5. + 1.8 * wave + 0.65 * ripple + streak))
            };
            let thermal = (state.heat * (1. - tail * 2.15)).clamp(0., 1.);
            let core = Vec3::new(1.18, 0.16, 0.055)
                .lerp(Vec3::new(1.62, 0.78, 0.34), (thermal * 1.4).min(1.))
                .lerp(
                    Vec3::new(1.95, 1.48, 1.24),
                    ((thermal - 0.55) / 0.45).max(0.),
                );
            let alpha = glow
                * state.heat
                * (1. + (0.42 * streak + 0.18 * wave + 0.12 * ripple) * (tail * 8.).min(1.));
            let k = i * PROFILE.len() + j;
            positions[k] = point.to_array();
            colors[k] = core.extend(alpha).to_array();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shock_stands_clear_of_the_prow_belly_and_engine_shoulders() {
        for beam in [22., 24.] {
            assert!(envelope(Vec3::NEG_Z, beam).z < -39.);
            assert!(envelope(Vec3::NEG_Y, beam).y < -7.);
            assert!(envelope(Vec3::X, beam).x > beam);
            for i in 0..COLUMNS {
                let a = std::f32::consts::TAU * i as f32 / COLUMNS as f32;
                let n = Vec3::new(a.cos(), a.sin(), 0.);
                let p = envelope(n, beam);
                assert!(p.is_finite() && p.dot(n) > 6.);
                assert!(p.distance(envelope(n.reflect(Vec3::X), beam).reflect(Vec3::X)) < 0.001);
            }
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
            let wind = velocity(&log, &f);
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
        assert_eq!(velocity(&log, &f), f.velocity);
        f.cockpit = true;
        assert_eq!(velocity(&log, &f), Vec3::ZERO);
        f.cockpit = false;
        log.walker = Some(log.ship);
        assert_eq!(velocity(&log, &f), Vec3::ZERO);
    }
}
