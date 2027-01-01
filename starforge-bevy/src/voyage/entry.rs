//! Detached bow shock in the local hull frame. The pressure front wraps the
//! windward silhouette; the cooling sheet convects along the relative wind.
use super::*;
#[path = "vehicle/effects.rs"]
mod effects;
mod wake;
use bevy::{
    asset::RenderAssetUsages,
    camera::visibility::NoFrustumCulling,
    light::NotShadowCaster,
    math::Vec3A,
    mesh::{Indices, MeshVertexBufferLayoutRef, PrimitiveTopology, VertexAttributeValues},
    pbr::{MaterialPipeline, MaterialPipelineKey},
    render::render_resource::{
        AsBindGroup, RenderPipelineDescriptor, ShaderType, SpecializedMeshPipelineError,
    },
    shader::ShaderRef,
};

#[derive(Clone, Copy, Debug, Default, ShaderType)]
struct PlasmaUniform {
    state: Vec4, // cyclic seconds, thermal response, excitation, compression
    tint: Vec4,  // warm continuum and camera attenuation
    ions: Vec4,  // atmospheric emission and line strength
    axis: Vec4,  // downstream unit vector
    cross: Vec4, // parallel-transported radial reference
    field: Vec4, // plasma guard, condensation, jet power, plume clock
}

#[derive(Asset, TypePath, AsBindGroup, Debug, Clone, Default)]
struct Plasma {
    #[uniform(0)]
    params: PlasmaUniform,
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
    effects::install(app);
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

pub(super) fn wind(log: &Journal, f: &Flight) -> Vec3 {
    // Leaving the seat hides the exterior mesh, but cruise and a
    // remote pilot still move the cabin (see fly and boarding::carry).
    // Ignore residual velocity on foot when nobody is flying.
    if log.ground() || f.boarding.eva_position().is_some() {
        return Vec3::ZERO;
    }
    if log.sim.state.r != DVec3::ZERO && f.course.is_none() && !f.crew.aboard() {
        let p = log.ship;
        let gust = vehicle::wind(p.body, p.altitude, p.up, nav::east(p.up));
        return f.velocity - (p.frame().transpose() * gust).as_vec3();
    }
    match f.course {
        // Automatic landing follows the radial axis, regardless of pitch.
        Some(Course::Descent { .. }) if f.progress > 0. && f.progress < 1. => {
            Vec3::Y * f.auto_rates.y
        }
        Some(_) => Vec3::ZERO,
        None if (log.walker.is_some() || f.boarding.busy())
            && f.cruise <= 0.
            && f.crew.remote.is_none() =>
        {
            Vec3::ZERO
        }
        None => f.velocity,
    }
}

fn density(p: Position) -> f32 {
    vehicle::gas(p.body, p.altitude).density as f32
}

/// Dynamic pressure in kPa. Unlike the visual response this reading
/// includes the thin upper atmosphere and is independent of camera mode.
pub(super) fn dynamic_kpa(p: Position, speed: f32) -> f32 {
    0.0005 * density(p) * speed.max(0.).powi(2)
}

/// Indicative convective heating in MW/m² for a four metre reference
/// nose radius. Match the chemistry group used by the thermal solver.
pub(super) fn flux_mw(p: Position, speed: f32) -> f32 {
    vehicle::gas(p.body, p.altitude).flux_mw(f64::from(speed)) as f32
}

fn ramp(lo: f32, hi: f32, x: f32) -> f32 {
    let s = ((x - lo) / (hi - lo)).clamp(0., 1.);
    s * s * (3. - 2. * s)
}

// Approximate the high-energy emission bands in display primaries. Air
// favours blue-violet nitrogen; the CO2-rich atmospheres skew toward cyan.
fn ion_band(body: usize) -> Vec3 {
    match body {
        1 => Vec3::new(0.25, 0.93, 0.81),
        4 | 35 => Vec3::new(0.21, 0.71, 1.),
        10 | 23 | 30 => Vec3::new(0.82, 0.35, 0.96),
        32 | 37 => Vec3::new(0.48, 0.63, 0.92),
        _ => Vec3::new(0.34, 0.39, 1.),
    }
}

/// Linear RGB for reflected light inside the pressure hull. Keep the
/// deck predominantly warm: most of the emitting area is cooling gas.
pub(super) fn heat_tint(body: usize, load: f32) -> Vec3 {
    let t = load.clamp(0., 1.);
    let amber = Vec3::new(1., 0.043, 0.008).lerp(Vec3::new(1., 0.325, 0.036), ramp(0., 0.72, t));
    let continuum = amber.lerp(Vec3::new(1., 0.668, 0.351), ramp(0.49, 1., t));
    let light = continuum + ion_band(body) * (0.38 * ramp(0.63, 1., t));
    light / light.max_element()
}

pub(super) fn heat(p: Position, speed: f32) -> f32 {
    let air = vehicle::gas(p.body, p.altitude);
    if !nav::landable(p.body) || air.density <= 0. {
        return 0.;
    }
    let h = p.altitude.max(0.) as f32;
    if speed <= 2050. || h >= air.top as f32 {
        return 0.;
    }
    let smooth = |x: f32| ease(f64::from(x.clamp(0., 1.))) as f32;
    // A compressed relative flux drives the animation, buffet and HUD.
    // Keep the unsaturated physical estimates separate from this signal.
    // At one MW/m² the cooling plasma is already bright. Keep the
    // physical flux (including atmospheric composition) as the driver.
    let flux = air.flux_mw(f64::from(speed.min(24_000.))) as f32;
    -(-0.58 * flux).exp_m1()
        * smooth((speed - 2050.) / 3200.)
        * smooth((air.top as f32 - h) / 36_000.)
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
    centre: [(Vec3A, Vec3A); 4],
    pairs: [(Vec3A, Vec3A); 5],
    count: usize,
}

impl Envelope {
    // Fit all four convex silhouettes independently against the flight
    // geometry in the GLBs (stowed hardware, without the engine flames).
    // Each sextet is the centre followed by the three semi-axes in metres.
    fn new(variant: usize) -> Self {
        let lobes = match variant {
            0 => [
                [0.0, -1.0, -36.4, 7.8, 3.3, 4.1],
                [0.0, 0.6, -8.8, 12.1, 7.9, 20.3],
                [0.0, 1.0, 16.4, 21.9, 6.3, 17.3],
                [0.0, 0.4, 28.9, 19.2, 4.3, 7.6],
                [18.5, 1.4, 15.2, 5.0, 4.1, 12.2],
                [23.1, 8.0, 28.7, 1.8, 1.5, 5.4],
                [11.8, -1.0, 33.0, 4.4, 2.8, 6.3],
                [5.4, 6.2, 26.0, 3.8, 2.6, 5.1],
                [0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            ],
            1 => [
                [0.0, -1.1, -36.9, 8.3, 3.5, 3.8],
                [0.0, 1.0, -8.8, 12.4, 7.3, 20.3],
                [0.0, 0.5, 15.7, 22.2, 6.2, 17.3],
                [0.0, 0.2, 29.0, 19.2, 4.3, 7.5],
                [21.0, -0.4, 15.4, 3.3, 6.0, 10.5],
                [20.5, 5.6, 16.6, 2.2, 3.5, 7.2],
                [19.1, -0.3, 33.3, 2.8, 2.8, 6.5],
                [5.4, 5.1, 25.8, 3.9, 2.2, 5.1],
                [0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            ],
            2 => [
                [0.0, -0.8, -35.2, 8.3, 3.5, 5.5],
                [0.0, 0.3, -8.6, 11.9, 7.7, 20.3],
                [0.0, 1.0, 16.5, 23.5, 6.3, 17.3],
                [0.0, 0.7, 28.5, 17.8, 4.0, 7.4],
                [18.1, 2.0, 14.5, 5.4, 4.5, 11.9],
                [21.7, 10.7, 26.7, 2.2, 1.9, 3.8],
                [11.7, -0.9, 33.1, 4.0, 2.8, 6.4],
                [5.4, 6.0, 25.7, 3.9, 2.5, 4.9],
                [0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            ],
            _ => [
                [0.0, -1.2, -32.4, 8.6, 2.6, 5.1],
                [0.0, 1.2, -8.9, 13.0, 7.5, 20.3],
                [0.0, -0.2, 16.6, 23.3, 5.9, 17.2],
                [0.0, -0.3, 28.6, 19.1, 4.1, 7.9],
                [18.4, 1.3, 13.7, 4.4, 4.8, 12.0],
                [20.0, 5.2, 20.1, 3.6, 1.6, 6.3],
                [12.6, -0.4, 33.5, 3.3, 2.8, 6.3],
                [5.1, 5.4, 25.7, 3.7, 2.2, 5.1],
                [8.9, -1.5, -34.4, 1.7, 1.1, 5.0],
            ],
        };
        let lobe = |index: usize| {
            let [x, y, z, a, b, c] = lobes[index];
            (Vec3A::new(x, y, z), Vec3A::new(a, b, c))
        };
        Self {
            centre: std::array::from_fn(lobe),
            pairs: std::array::from_fn(|i| lobe(i + 4)),
            count: if variant == 3 { 5 } else { 4 },
        }
    }

    // Smoothly blend the support points as the pilot banks. The gradient of
    // log-sum-exp on the unit sphere includes a radial correction. This also
    // rounds the gaps between a radiator blade and the engine below it.
    fn point(&self, n: Vec3) -> Vec3 {
        let n = Vec3A::from(n);
        const K: f32 = 0.56;
        let mut point = Vec3A::ZERO;
        let mut total = 0.;
        let mut add = |p: Vec3A| {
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
        Vec3::from(support + n * (0.85 + total.ln() / K - support.dot(n)))
    }
}

// Budget more rings on the pressure front where supports vary rapidly.
// The 17th geometric harmonic receives over five samples per cycle.
const COLUMNS: usize = 96;
const RIM: f32 = std::f32::consts::FRAC_PI_2;
// Windward angle from the leading point, tail fraction, radiance.
const PROFILE: [(f32, f32, f32); 27] = [
    (0., 0., 0.119),
    (0.078, 0., 0.122),
    (0.166, 0., 0.127),
    (0.260, 0., 0.133),
    (0.359, 0., 0.139),
    (0.464, 0., 0.145),
    (0.575, 0., 0.151),
    (0.687, 0., 0.161),
    (0.799, 0., 0.179),
    (0.910, 0., 0.207),
    (1.017, 0., 0.236),
    (1.121, 0., 0.265),
    (1.223, 0., 0.294),
    (1.32, 0., 0.324),
    (1.411, 0., 0.361),
    (1.495, 0., 0.350),
    (RIM, 0., 0.315),
    (RIM, 0.027, 0.29),
    (RIM, 0.064, 0.255),
    (RIM, 0.117, 0.205),
    (RIM, 0.186, 0.158),
    (RIM, 0.278, 0.112),
    (RIM, 0.39, 0.074),
    (RIM, 0.517, 0.048),
    (RIM, 0.661, 0.026),
    (RIM, 0.821, 0.008),
    (RIM, 1., 0.),
];
// Duplicate the seam column so fragments interpolate a continuous azimuth.
const VERTICES: usize = (COLUMNS + 1) * PROFILE.len();

// A second optically thin sheet stands off the hot boundary layer.
// Its radiance has fallen to zero by the sixth downstream ring.
const FRONT_RINGS: usize = 22;
const TOTAL: usize = VERTICES + (COLUMNS + 1) * FRONT_RINGS;

// Limit lateral lag to 3% of each local streamline. Larger bends
// let the last rings on neighbouring, unequal columns fold over.
const BEND_LIMIT: f32 = 0.03;

#[derive(Component, Default)]
struct Shock {
    heat: f32,
    forward: Vec3,
    cross: Vec3,
    compression: f32,
    excitation: f32,
    // Track the recent incident direction in the local navigation
    // frame. Rolling the camera or banking alone must not bend the wake.
    recent: Vec3,
    bend: Vec3,
    body: Option<usize>,
}

impl Shock {
    // Keep the thermal state across camera changes. Recombination takes
    // a fraction of a second even after the heating flux falls to zero.
    fn advance(&mut self, target: f32, dt: f32) {
        let rate = if target > self.heat { 7. } else { 4.8 };
        self.heat = self.heat.lerp(target, -(-dt * rate).exp_m1());
        if self.heat < 0.002 {
            if target == 0. {
                self.heat = 0.;
            }
            // No wake survives a cold coast. Keep the transported frame,
            // but do not replay a dense, fast pass on the next entry.
            self.recent = Vec3::ZERO;
            self.bend = Vec3::ZERO;
            self.compression = 0.;
            self.excitation = 0.;
        }
    }

    fn follow(&mut self, p: Position, v: Vec3, rotation: Quat, dt: f32) {
        let speed = v.length();
        let pressure = dynamic_kpa(p, speed);
        // Compression approaches its dense-gas limit smoothly. The
        // brightest spectral lines require much higher collision speeds
        // than the first red glow on the windward face.
        let compression = pressure / (pressure + 14.);
        let excitation = ramp(2800., 11200., speed);
        let weight = -(-dt * 13.).exp_m1();
        self.compression = self.compression.lerp(compression, weight);
        self.excitation = self.excitation.lerp(excitation, weight);
        if let Some(axis) = v.try_normalize() {
            let inv = rotation.inverse();
            self.steer((inv * axis).normalize());
            if self.recent.dot(axis) < 0.3 {
                self.recent = axis;
            }
            self.recent = self.recent.lerp(axis, -(-dt * 22.).exp_m1());
            let lag = self.recent - axis * axis.dot(self.recent);
            self.bend = inv * (-lag * 0.74).clamp_length_max(BEND_LIMIT);
        } else {
            self.bend *= (-dt * 22.).exp();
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

fn shock_indices() -> Vec<u16> {
    let mut indices = Vec::with_capacity((TOTAL - 2 * COLUMNS) * 6);
    for (offset, rows) in [(0, PROFILE.len()), (VERTICES, FRONT_RINGS)] {
        for i in 0..COLUMNS {
            for j in 0..rows - 1 {
                let a = (offset + i * rows + j) as u16;
                let b = (offset + (i + 1) * rows + j) as u16;
                if j != 0 {
                    indices.extend([a, b, a + 1]);
                }
                indices.extend([a + 1, b, b + 1]);
            }
        }
    }
    indices
}

fn spawn(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<Plasma>>,
) {
    let mut indices = shock_indices();
    wake::indices(&mut indices);
    let mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    )
    .with_inserted_attribute(
        Mesh::ATTRIBUTE_POSITION,
        vec![[0_f32; 3]; TOTAL + wake::SIZE],
    )
    .with_inserted_attribute(
        Mesh::ATTRIBUTE_NORMAL,
        vec![[0_f32, 1., 0.]; TOTAL + wake::SIZE],
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, vec![[0_f32; 4]; TOTAL + wake::SIZE])
    .with_inserted_indices(Indices::U16(indices));
    commands.spawn((
        Shock {
            heat: 0.,
            forward: Vec3::NEG_Z,
            cross: Vec3::X,
            ..default()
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

// Use the ship's simulation clock. It stops when unfocused or in a
// panel and already accounts for fly's long-frame cap.
fn shock_delta(previous: &mut Option<f64>, elapsed: f64) -> f32 {
    previous
        .replace(elapsed)
        .map_or(0., |t| (elapsed - t).clamp(0., 0.16) as f32)
}

#[test]
fn shock_time_pauses_with_the_ship_and_ignores_rewinds() {
    let mut t = None;
    assert_eq!(shock_delta(&mut t, 230.), 0.);
    assert_eq!(shock_delta(&mut t, 231.), 0.16);
    assert_eq!(shock_delta(&mut t, 231.), 0.);
    assert_eq!(shock_delta(&mut t, 1.), 0.);
    assert_eq!(shock_delta(&mut t, 1.0625), 0.0625);
}

fn update(
    pass: Res<Passport>,
    f: Res<Flight>,
    mut previous: Local<Option<f64>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<Plasma>>,
    mut front: Single<Front>,
) {
    let dt = shock_delta(&mut previous, pass.log.elapsed);
    if f.panel != Panel::None {
        return;
    }
    let (handle, material, state, transform, visible) = &mut *front;
    let p = pass.log.ship;
    let v = wind(&pass.log, &f);
    if state.body != Some(p.body)
        || pass.log.ground()
        || f.boarding.busy()
        || matches!(f.course, Some(Course::Passage { .. }))
    {
        **state = Shock {
            forward: Vec3::NEG_Z,
            cross: Vec3::X,
            body: Some(p.body),
            ..default()
        };
    }
    let vehicle = pass.log.sim.vehicle;
    let transonic = if matches!(p.body, 2 | 23 | 36) {
        let cloud = 1. - ramp(0.01, 0.18, (vehicle.mach as f32 - 1.).abs());
        cloud * ramp(1200., 23000., vehicle.pressure as f32)
    } else {
        0.
    };
    state.advance(heat(p, v.length()).max(transonic * 0.27), dt);
    if state.heat < 0.002 {
        // Specialize once behind the arrival screen. A second arrival
        // can reuse a previously hot mesh, so clear its radiance too.
        if f.arrival.is_some()
            && let Some(mut mat) = materials.get_mut(&material.0)
            && mat.params.state.y > 0.
        {
            mat.params = PlasmaUniform::default();
        }
        visible.set_if_neq(if f.arrival.is_some() {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        });
        return;
    }
    transform.rotation = scene::hull_rotation(p, pass.log.mode, &f);
    state.follow(p, v, transform.rotation, dt);
    if pass.log.walker.is_some() {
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
        // The glass transmits a subdued view of the shock. The same
        // depth-tested surfaces remain behind the cockpit instruments.
        let gain = if f.cockpit { 0.22 } else { 1. };
        mat.params = PlasmaUniform {
            state: Vec4::new(t, state.heat, state.excitation, state.compression),
            tint: heat_tint(p.body, state.heat).extend(gain),
            ions: ion_band(p.body).extend(if p.body == 2 { 1. } else { 0.89 }),
            axis: (transform.rotation * -forward).extend(0.),
            cross: (transform.rotation * state.cross).extend(0.),
            field: Vec4::new(vehicle.field_strength() as f32, transonic, 0., 0.),
        };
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
        front_layer(state, positions, normals, colors);
        wake::fill(state, t, positions, normals, colors);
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
    let distance = 0.11 + 0.29 * (1. - state.compression);
    let lateral = 1. - forward.z * forward.z;
    let run = (12. + 25. * state.heat) * (0.85 + 0.32 * state.excitation) * (1. - 0.18 * lateral);
    let rings = PROFILE.map(|(angle, tail, glow)| {
        let (side, along) = angle.sin_cos();
        (forward * along, side, tail, angle / RIM - 1. + tail, glow)
    });
    for i in 0..COLUMNS {
        let a = std::f32::consts::TAU * i as f32 / COLUMNS as f32;
        let (sine, cosine) = a.sin_cos();
        let radial = state.cross * cosine + up * sine;
        let streak = (a * 13. + 1.4 * (a * 5. + t * 0.6).sin()).cos();
        let length = run * (1. + 0.11 * streak + 0.14 * (a * 7.).sin());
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
                positions[k] = (point + normal * distance).to_array();
                normals[k] = normal.to_array();
            } else {
                // Convected vortices grow as the sheet detaches. At the
                // shoulder both displacement and slope start at zero.
                let wave = (a * 9. + tail * 10. - t * 6.8).sin();
                let ripple = (a * 17. + tail * 14. - t * 10.4).cos();
                let gradient = tail * (2. - tail);
                let flare = 3.4 + gradient * (wave + 0.53 * ripple + 0.64 * streak);
                let spread = length * 0.026 * tail * gradient * flare;
                let point = rim - forward * (tail * length)
                    + radial * (distance + spread)
                    + state.bend * (length * tail * tail);
                positions[k] = point.to_array();
                let slope =
                    0.026 * flare * tail * (4. - 3. * tail) + 2. * tail * state.bend.dot(radial);
                normals[k] = (radial + forward * slope).normalize().to_array();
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

// Duplicate only the pressure front. The close offset is measured
// along support normals, including the nose, so the line-emitting
// shock follows a different silhouette without another draw call.
fn front_layer(
    state: &Shock,
    positions: &mut [[f32; 3]],
    normals: &mut [[f32; 3]],
    colors: &mut [[f32; 4]],
) {
    let gap = 0.56 + 0.64 * (1. - state.compression);
    for i in 0..=COLUMNS {
        for j in 0..FRONT_RINGS {
            let from = i * PROFILE.len() + j;
            let to = VERTICES + i * FRONT_RINGS + j;
            let n = Vec3::from_array(normals[from]);
            let [azimuth, along, glow, weight] = colors[from];
            let width = gap * (1. - 0.27 * ramp(-0.6, 0.2, along));
            let fade = 1. - ramp(-0.075, PROFILE[FRONT_RINGS - 1].1, along);
            positions[to] = (Vec3::from_array(positions[from]) + n * width).to_array();
            normals[to] = normals[from];
            colors[to] = [azimuth, along, glow * fade, -weight];
        }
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
                ..default()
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
            ..default()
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
                ..default()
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
                ..default()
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
            assert_eq!(
                heat(p, 9900.) > 0.,
                nav::landable(body) && vehicle::gas(body, 52000.).density > 0.
            );
            p.altitude = 220_000.;
            assert_eq!(heat(p, 90_000.), 0.);
        }
    }

    #[test]
    fn pressure_and_heat_readings_use_the_same_density_without_visual_gates() {
        let mut p = Position::anchor(2);
        p.altitude = 0.;
        assert!((dynamic_kpa(p, 1000.) - 612.5).abs() < 0.001);
        assert_eq!(heat(p, 1000.), 0.);
        let flux = flux_mw(p, 1000.);
        assert!((flux - 0.10127).abs() < 0.00001);
        for (body, relative, scale) in [(1, 53., 14500.), (2, 1., 8400.), (4, 0.016, 11100.)] {
            p.body = body;
            p.altitude = scale;
            let q = dynamic_kpa(p, 1000.);
            assert!((q / (612.5 * relative) - (-1_f32).exp()).abs() < 1e-5);
            assert!((flux_mw(p, 2000.) / (8. * flux) - (q / 612.5).sqrt()).abs() < 1e-5);
            assert_eq!(dynamic_kpa(p, -1.), 0.);
            assert_eq!(flux_mw(p, -1.), 0.);
        }
        p.body = 3;
        assert_eq!(dynamic_kpa(p, 30000.), 0.);
        assert_eq!(flux_mw(p, 30000.), 0.);
    }

    #[test]
    fn cabin_continuum_stays_warm_and_separates_the_ion_bands() {
        for body in [1, 2, 4] {
            let mut previous = Vec3::ZERO;
            for i in 0..=64 {
                let c = heat_tint(body, i as f32 / 64.);
                assert!(c.is_finite() && c.min_element() > 0.);
                assert_eq!(c.x, 1.);
                assert!(c.y >= previous.y && c.z >= previous.z);
                previous = c;
            }
        }
        assert!(heat_tint(1, 1.).y > heat_tint(4, 1.).y);
        assert!(heat_tint(4, 1.).y > heat_tint(2, 1.).y);
        assert_eq!(heat_tint(2, 1.5), heat_tint(2, 1.));
    }

    #[test]
    fn a_cold_coast_erases_the_old_wake_but_keeps_the_coordinate_frame() {
        let mut shock = Shock {
            heat: 1.,
            forward: Vec3::Y,
            cross: Vec3::Z,
            bend: BEND_LIMIT * Vec3::X,
            recent: Vec3::Y,
            compression: 1.,
            excitation: 1.,
            ..default()
        };
        for _ in 0..120 {
            shock.advance(0., 1. / 60.);
        }
        assert_eq!(shock.heat, 0.);
        assert_eq!((shock.forward, shock.cross), (Vec3::Y, Vec3::Z));
        assert_eq!((shock.recent, shock.bend), (Vec3::ZERO, Vec3::ZERO));
        assert_eq!((shock.compression, shock.excitation), (0., 0.));
        // A faint but sustained heat flux must still cross the threshold.
        for _ in 0..60 {
            shock.advance(0.003, 1. / 60.);
        }
        assert!(shock.heat > 0.002);
    }

    #[test]
    fn recent_wind_lags_a_turn_but_not_camera_roll() {
        let mut p = Position::anchor(2);
        p.altitude = 51000.;
        for fps in [20, 60, 144] {
            let dt = 1. / fps as f32;
            let mut shock = Shock {
                forward: Vec3::NEG_Z,
                cross: Vec3::X,
                ..default()
            };
            let v = Vec3::NEG_Z * 10800.;
            for i in 0..fps {
                let roll = Quat::from_rotation_z(i as f32 * dt * 4.);
                shock.follow(p, v, roll, dt);
                assert_eq!(shock.bend, Vec3::ZERO);
            }
            let q = dynamic_kpa(p, v.length());
            assert!((shock.compression - q / (q + 14.)).abs() < 1e-5);
            let turn = Quat::from_rotation_y(0.29) * v;
            shock.follow(p, turn, Quat::IDENTITY, dt);
            assert!(shock.bend.x < 0. && shock.bend.length() <= BEND_LIMIT + 1e-6);
            assert!(shock.forward.dot(shock.bend).abs() < 1e-5);
            shock.follow(p, -turn, Quat::IDENTITY, dt);
            assert!(shock.bend.length() < 1e-5);
        }
    }

    #[test]
    fn the_two_sheets_are_closed_at_the_seam_and_clear_each_other() {
        let indices = shock_indices();
        let mut positions = vec![[0.; 3]; TOTAL];
        let mut normals = vec![[0.; 3]; TOTAL];
        let mut colors = vec![[0.; 4]; TOTAL];
        for (i, axis) in [Vec3::NEG_Z, Vec3::NEG_Y, Vec3::X, Vec3::ONE.normalize()]
            .into_iter()
            .enumerate()
        {
            let hull = Envelope::new(i);
            let shock = Shock {
                heat: 0.82,
                compression: 0.55,
                excitation: 0.71,
                bend: BEND_LIMIT * axis.any_orthonormal_vector(),
                forward: axis,
                cross: axis.any_orthonormal_vector(),
                ..default()
            };
            let up = axis.cross(shock.cross);
            fill(
                &hull,
                &shock,
                up,
                12.,
                &mut positions,
                &mut normals,
                &mut colors,
            );
            front_layer(&shock, &mut positions, &mut normals, &mut colors);
            assert_eq!(
                positions[VERTICES..VERTICES + FRONT_RINGS],
                positions[TOTAL - FRONT_RINGS..]
            );
            for i in 0..=COLUMNS {
                for j in 0..FRONT_RINGS {
                    let a = i * PROFILE.len() + j;
                    let b = VERTICES + i * FRONT_RINGS + j;
                    let gap = Vec3::from_array(positions[b]) - Vec3::from_array(positions[a]);
                    let n = Vec3::from_array(normals[a]);
                    assert!((0.50..1.2).contains(&gap.dot(n)));
                    assert!(gap.cross(n).length() < 1e-5);
                    assert_eq!(colors[b][3], -colors[a][3]);
                }
                assert_eq!(colors[VERTICES + (i + 1) * FRONT_RINGS - 1][2], 0.);
            }
            for &[a, b, c] in indices.as_chunks::<3>().0 {
                let [u, v, w] = [a, b, c].map(|k| Vec3::from_array(positions[k as usize]));
                let normal = Vec3::from_array(normals[a as usize])
                    + Vec3::from_array(normals[b as usize])
                    + Vec3::from_array(normals[c as usize]);
                assert!((v - u).cross(w - u).dot(normal) < 0., "{i} {a} {b} {c}");
            }
        }
    }

    #[test]
    fn convected_geometry_wraps_after_ten_turns() {
        let hull = Envelope::new(2);
        let state = Shock {
            heat: 0.96,
            forward: Vec3::NEG_Z,
            cross: Vec3::X,
            ..default()
        };
        let sample = |time| {
            let mut pos = vec![[0.; 3]; TOTAL];
            let mut norm = vec![[0.; 3]; TOTAL];
            let mut col = vec![[0.; 4]; TOTAL];
            fill(
                &hull,
                &state,
                Vec3::NEG_Y,
                time,
                &mut pos,
                &mut norm,
                &mut col,
            );
            front_layer(&state, &mut pos, &mut norm, &mut col);
            pos
        };
        for (a, b) in sample(0.)
            .into_iter()
            .zip(sample(std::f32::consts::TAU * 10.))
        {
            assert!(Vec3::from_array(a).distance(Vec3::from_array(b)) < 0.001);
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
