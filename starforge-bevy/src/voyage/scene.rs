//! Camera-relative scene graph. The player and vessel are always metre-scale.
//! Compress complete distant bodies uniformly, preserving angular radius.
use super::*;
use bevy::{
    camera::{Exposure, RenderTarget},
    light::{CascadeShadowConfig, CascadeShadowConfigBuilder, GlobalAmbientLight},
    pbr::{ContactShadows, DistanceFog, FogFalloff},
    post_process::bloom::Bloom,
    render::view::ColorGrading,
};

#[derive(Resource)]
struct SharedShaders {
    _eclipse: Handle<Shader>,
    _wind: Handle<Shader>,
    _swell: Handle<Shader>,
    _fronts: Handle<Shader>,
    _scattering: Handle<Shader>,
}

// The mesh stage and multiple material passes share these modules. Start
// reading them before the first scene (including a direct capture), ahead
// of the much larger planetary data and textures in the same asset queue.
pub(super) fn preload(app: &mut App) {
    let server = app.world().resource::<AssetServer>();
    app.insert_resource(SharedShaders {
        _eclipse: server.load("voyage/eclipse.wesl"),
        _wind: server.load("voyage/surface/wind.wesl"),
        _swell: server.load("voyage/surface/swell.wesl"),
        _fronts: server.load("voyage/sky/fronts.wesl"),
        _scattering: server.load("voyage/sky/scattering.wesl"),
    });
}

#[derive(Resource)]
pub(super) struct Scene {
    pub(super) weather: Handle<Image>,
    pub(super) weather_source: reflections::WeatherSource,
    pub(super) cloud_shade: f32,
    pub(super) local_sky: bool,
    pub(super) billows: Handle<Image>,
    pub(super) ship: Entity,
    wash: wash::Wash,
    pub(super) explorer: Entity,
    lens: Entity,
    key: Entity,
    earth_shadows: bool,
    globes: [Option<Entity>; BODIES.len()],
    camera: Entity,
    previous: (
        Projection,
        Transform,
        RenderTarget,
        DistanceFog,
        Exposure,
        ColorGrading,
    ),
    contacts: Option<ContactShadows>,
    bloom: Option<Bloom>,
    ambient: GlobalAmbientLight,
    background: Color,
}

fn shadow_splits(earth: bool) -> CascadeShadowConfig {
    // Retain the near cascade for the cockpit. On Earth allocate the
    // outer two to the valley and its far wall. Keep four maps, with
    // fixed splits to avoid swimming as the aircraft changes height.
    let mut cascades = CascadeShadowConfigBuilder {
        num_cascades: 4,
        first_cascade_far_bound: 18.,
        overlap_proportion: 0.22,
        maximum_distance: 640.,
        ..default()
    }
    .build();
    if earth {
        cascades.bounds[1..].copy_from_slice(&[87., 580., 5100.]);
    }
    cascades
}

pub(super) fn enter(
    mut commands: Commands,
    camera: Single<
        (
            Entity,
            &Projection,
            &Transform,
            &RenderTarget,
            &DistanceFog,
            &Exposure,
            &ColorGrading,
            Option<&Bloom>,
            Option<&ContactShadows>,
        ),
        With<Camera3d>,
    >,
    mut upscale: Query<&mut Visibility, With<crate::app::PixelUpscale>>,
    mut pixel: Query<&mut Camera, With<crate::app::PixelCamera>>,
    ambient: Res<GlobalAmbientLight>,
    mut clear: ResMut<ClearColor>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut cabins: ResMut<Assets<ships::cabin::Cabin>>,
    mut images: ResMut<Assets<Image>>,
    mut lenses: ResMut<Assets<gate::Lens>>,
    mut skies: ResMut<Assets<sky::Sky>>,
    server: Res<AssetServer>,
    pass: Res<Passport>,
) {
    let (camera, projection, tf, target, fog, exposure, grade, bloom, contacts) = *camera;
    let previous = (
        projection.clone(),
        *tf,
        target.clone(),
        fog.clone(),
        *exposure,
        grade.clone(),
    );
    let background = clear.0;
    clear.0 = Color::BLACK;
    if let Some(mut glow) = bloom.cloned() {
        // Soft knee for sunlit water and cloud rims. Limit the broadest
        // mip so a bright limb leaves the surrounding star field dark.
        glow.intensity = 0.087;
        glow.prefilter.threshold = 1.12;
        glow.prefilter.threshold_softness = 0.55;
        glow.low_frequency_boost = 0.24;
        glow.low_frequency_boost_curvature = 0.76;
        commands.entity(camera).insert(glow);
    }
    // Keep the hardware fallback intact if the prepass is unsupported.
    let contacts = contacts.filter(|_| !std::env::args().any(|a| a == "--no-sun-contact"));
    if contacts.is_some() {
        commands.entity(camera).insert(ContactShadows {
            linear_steps: 16,
            thickness: 0.032,
            length: 0.55,
        });
    }
    let mut grade_sol = ColorGrading::default();
    grade_sol.shadows.saturation = 0.93;
    grade_sol.midtones.contrast = 1.065;
    grade_sol.midtones.saturation = 1.075;
    grade_sol.highlights.saturation = 0.91;
    grade_sol.global.post_saturation = 1.035;
    commands
        .entity(camera)
        .insert((RenderTarget::default(), grade_sol));
    for mut overlay in &mut pixel {
        overlay.is_active = false;
    }
    for mut vis in &mut upscale {
        *vis = Visibility::Hidden;
    }
    let ship = ships::spawn(
        &mut commands,
        &mut meshes,
        &mut materials,
        &mut cabins,
        &server,
        pass.variant,
        pass.paint,
    );
    eva_kit::airlock(
        &mut commands,
        ship,
        &mut meshes,
        &mut materials,
        &mut images,
    );
    avionics::install(
        &mut commands,
        ship,
        &mut meshes,
        &mut materials,
        &mut images,
    );
    let explorer = suit::spawn(
        &mut commands,
        &mut meshes,
        &mut materials,
        &server,
        pass.trim,
    );
    let (weather, billows, weather_source) = clouds::banks(&server);
    let sky = sky::spawn(
        &mut commands,
        &mut meshes,
        &mut skies,
        &server,
        weather.clone(),
    );
    let lens = gate::spawn(&mut commands, &mut meshes, &mut lenses, true);
    let key = commands
        .spawn((
            DirectionalLight {
                illuminance: 117000.,
                shadow_maps_enabled: true,
                shadow_depth_bias: 0.012,
                shadow_normal_bias: 0.55,
                ..default()
            },
            shadow_splits(false),
        ))
        .id();
    for e in [ship, explorer, sky, lens, key] {
        commands.entity(e).insert(DespawnOnExit(GameState::Voyage));
    }
    let mut flight = Flight {
        arrival: Some(Arrival::default()),
        briefing: (pass.home.is_some() && !pass.log.ops.briefed).then_some(0),
        boom: Vec2::new(0., 0.235),
        checkpoint: pass.log.elapsed,
        ..default()
    };
    flight.restore_chart(&pass.log);
    dynamics::restore_readings(&pass.log, &mut flight);
    flight.notify(if rooms::position(&pass.log).is_some() {
        "主甲板   ·   WASD 行走   ·   靠近亮屏按 E 操作"
    } else if pass.home.is_some() {
        "欢迎回到新境   /   F4 开拓手册   ·   K 委托   ·   M 星图"
    } else {
        "新境试航   /   F4 开拓手册   ·   K 委托   ·   M 星图"
    });
    commands.insert_resource(flight);
    commands.insert_resource(terrain::Ground::default());
    let wash = wash::Wash::spawn(&mut commands, &mut meshes, &mut materials, &mut images);
    commands.insert_resource(Scene {
        weather,
        weather_source,
        cloud_shade: 0.,
        local_sky: false,
        billows,
        ship,
        wash,
        explorer,
        lens,
        key,
        earth_shadows: false,
        globes: [None; BODIES.len()],
        camera,
        previous,
        contacts: contacts.copied(),
        bloom: bloom.cloned(),
        ambient: ambient.clone(),
        background,
    });
}
/// Keep controls stationary while GPU pipelines compile. The world keeps
/// rendering behind the cover so visibility-dependent shaders can warm up.
#[derive(Default)]
pub(super) struct Arrival {
    pub elapsed: f32,
    pub models: bool,
    pub reveal: f32,
    pub submitted: Option<u64>,
}

pub(super) fn arrive(
    time: Res<Time>,
    mut f: ResMut<Flight>,
    progress: Res<crate::app::RenderProgress>,
    server: Res<AssetServer>,
    pass: Res<Passport>,
    scene: Res<Scene>,
    ground: Res<terrain::Ground>,
    children: Query<&Children>,
    parts: Query<&Mesh3d>,
    atlases: Query<&planets::Atlas>,
) {
    let dt = time.delta_secs().min(0.16);
    // Reserve the target textures at ignition. When a slow disk needs
    // longer than the outward leg, stay inside the opaque corridor.
    let loaded = |body: usize| {
        scene.globes[body]
            .and_then(|root| atlases.get(root).ok())
            .is_some_and(|atlas| atlas.0.iter().all(|h| server.is_loaded(h.id())))
    };
    if let Some(Course::Passage { to, .. }) = f.course {
        if !loaded(to.body) {
            f.jump_wait += dt;
        } else {
            f.jump_wait = 0.;
        }
    }
    let Some(a) = f.arrival.as_mut() else { return };
    a.elapsed += dt;
    let (frame, quiet) = progress.snapshot();
    let eye = pass.log.eye();
    if a.submitted.is_none() {
        a.models = [scene.ship, scene.explorer].into_iter().all(|root| {
            children.get(root).is_ok_and(|list| {
                list.iter()
                    .filter_map(|child| parts.get(child).ok())
                    .all(|part| server.is_loaded(part.id()))
            })
        });
        let atlas_ready = loaded(eye.body);
        let near = crate::voyage::nav::landable(eye.body)
            && eye.altitude < 0.58 * terrain::transition_start(eye);
        if a.models && atlas_ready && (!near || ground.weight(eye) >= 1.) {
            a.submitted = Some(frame);
        }
    }
    // Never leave the user behind a permanent cover for a missing asset.
    // Escape is available throughout. A quiet frame before asset readiness
    // cannot count towards the post-upload grace period.
    if a.reveal > 0.
        || a.elapsed > 30.
        || a.submitted
            .is_some_and(|start| frame >= start + 5 && quiet >= 3)
    {
        a.reveal += dt * 2.4;
        if a.reveal >= 1. {
            f.arrival = None;
        }
    }
}

pub(super) fn exit(
    mut commands: Commands,
    scene: Res<Scene>,
    mut ambient: ResMut<GlobalAmbientLight>,
    mut clear: ResMut<ClearColor>,
    mut upscale: Query<&mut Visibility, With<crate::app::PixelUpscale>>,
    mut pixel: Query<&mut Camera, With<crate::app::PixelCamera>>,
    mut cursor: Query<&mut CursorOptions>,
) {
    commands.entity(scene.camera).insert(scene.previous.clone());
    if let Some(trace) = scene.contacts {
        commands.entity(scene.camera).insert(trace);
    }
    if let Some(glow) = &scene.bloom {
        commands.entity(scene.camera).insert(glow.clone());
    }
    *ambient = scene.ambient.clone();
    clear.0 = scene.background;
    for mut overlay in &mut pixel {
        overlay.is_active = true;
    }
    for mut vis in &mut upscale {
        *vis = Visibility::Inherited;
    }
    for mut option in &mut cursor {
        option.visible = true;
        option.grab_mode = CursorGrabMode::None;
    }
    commands.remove_resource::<Scene>();
    commands.remove_resource::<Flight>();
    commands.remove_resource::<Passport>();
    commands.remove_resource::<terrain::Ground>();
}

fn body_transform(offset: DVec3, radius: f64, spin: Quat) -> Transform {
    let scale = (20_000_000. / offset.length()).min(1.);
    Transform::from_translation((offset * scale).as_vec3())
        .with_rotation(spin)
        .with_scale(Vec3::splat((radius * scale) as f32))
}

// Leave room for the lowest valleys during the two-mesh handoff. Moving
// the backdrop away from the actual eye and enlarging it in proportion
// preserves every view ray, including the limb. Simply shrinking the ball
// would expose the Sun through kilometres of rock at the lunar horizon.
fn backdrop(p: Position, delta: DVec3, camera: Vec3, spin: Quat) -> Transform {
    let upper = terrain::transition_start(p);
    let ratio = (upper / 64_000.).min(1.);
    let pad = 12_000_f64.min(0.1 * p.radius())
        * ease(((upper + 42_000. * ratio - p.altitude) / (42_000. * ratio)).clamp(0., 1.));
    // A cold load in a deep basin may briefly need a shell even below
    // mean radius. Only sink it once terrain should be fully opaque.
    let sink = pad * ease(((36_000. - p.altitude / ratio) / 32_000.).clamp(0., 1.));
    let eye = camera.as_dvec3();
    let scale = 1. + (pad - sink) / (p.altitude + sink).max(1.);
    body_transform(
        eye + (delta - eye) * scale,
        (p.radius() - sink) * scale,
        spin,
    )
}

// A passenger has no local course. The hull, terrain and suspension
// must agree on both sides of touchdown and liftoff. A lateral transfer
// also holds a descent course, but has no stationary footprint yet.
pub(super) fn vertical_approach(f: &Flight) -> bool {
    if f.auto_vertical {
        return true;
    }
    if f.diversion.is_some() {
        return false;
    }
    if f.crew.aboard() {
        matches!(f.crew.transit, 2 | 3)
    } else {
        matches!(
            f.course,
            Some(Course::Ascent { .. } | Course::Descent { .. })
        )
    }
}

// Keep heading and navigation pitch in the journal. Derive the physical
// hull frame from the six shoes so that deck, eye and hull settle together.
pub(super) fn hull_rotation(p: Position, mode: Mode, f: &Flight) -> Quat {
    if mode == Mode::Flight
        && f.crew.aboard()
        && let Some(capture) = f.crew.capture
    {
        return capture;
    }
    if let Some(a) = &f.alignment
        && mode == Mode::Flight
        && !f.crew.aboard()
    {
        return Quat::from_rotation_y(p.yaw) * a.attitude();
    }
    let flying = Quat::from_euler(EulerRot::YXZ, p.yaw, p.pitch, f.bank);
    if !crate::voyage::nav::landable(p.body) || p.altitude > 40_000. {
        return flying;
    }
    let parked = || Quat::from_rotation_y(p.yaw) * terrain::stance(p);
    if mode != Mode::Flight {
        return parked();
    }
    if !vertical_approach(f) {
        return flying;
    }
    let weight = terrain::tilt_weight((p.altitude - terrain::height(p.body, p.up)) as f32);
    if weight > 0. {
        flying.slerp(parked(), weight)
    } else {
        flying
    }
}

pub(super) fn camera_pose(
    p: Position,
    mode: Mode,
    f: &Flight,
    site: Option<terrain::Landing>,
) -> (Transform, f32) {
    camera_on_ground(p, mode, f, &site.into())
}

fn camera_on_ground(p: Position, mode: Mode, f: &Flight, pads: &terrain::Pads) -> (Transform, f32) {
    let walk = mode == Mode::Walk;
    let p = if walk { f.boarding.view(p) } else { p };
    if f.cockpit {
        let rot = if walk {
            Quat::from_euler(EulerRot::YXZ, p.yaw, p.pitch, f.bank)
        } else {
            hull_rotation(p, mode, f)
        };
        let (eye, view, fov) = if walk {
            (Vec3::Y * 1.68, rot, 73.)
        } else {
            let lean = f.helm.lean;
            let opening = f.hotas.opening_view();
            let (angles, base_fov) =
                opening.unwrap_or_else(|| f.helm.view(f.head, 82. + f.pilot_zoom));
            if f.helm.active() || opening.is_some() {
                let head = Quat::from_euler(EulerRot::YXZ, angles.x, angles.y, 0.);
                (
                    rot * (ships::COCKPIT + lean.translation),
                    rot * lean.rotation * head,
                    base_fov,
                )
            } else {
                let feel = f.feel;
                // At a hover the drive counters gravity. Its changing hull-space
                // components during pitch are not a surge through the seat.
                let motion = ((f.velocity.length() - 1.) / 9.).clamp(0., 1.);
                let surge = feel.accel * (motion * motion * (3. - 2. * motion));
                let shift = (-surge * Vec3::new(0.0011, 0.0009, 0.0013))
                    .clamp(Vec3::splat(-0.055), Vec3::splat(0.055));
                let s = feel.shake;
                let shake_pos = Vec3::new(
                    feel.sway(23.7) + 0.5 * feel.heave(41.3),
                    feel.heave(29.1) + 0.5 * feel.sway(47.9),
                    feel.sway(19.3),
                ) * (0.018 * s);
                let settle = -0.085 * feel.compression();
                let look = if f.head.length_squared() < 0.0001 {
                    feel.look_yaw
                } else {
                    0.
                };
                let pitch_lag = (surge.z * 0.0007).clamp(-0.025, 0.025);
                let shake_pitch = (feel.sway(31.3) * 0.0042) * s;
                let shake_roll = (feel.heave(27.1) * 0.0055) * s;
                let head = Quat::from_euler(
                    EulerRot::YXZ,
                    angles.x + look,
                    angles.y + pitch_lag + shake_pitch,
                    shake_roll,
                );
                let eye = rot
                    * (ships::COCKPIT + lean.translation + shift + shake_pos + Vec3::Y * settle);
                (
                    eye,
                    rot * lean.rotation * head,
                    (base_fov + feel.fov_delta).clamp(62., 102.),
                )
            }
        };
        return (Transform::from_translation(eye).with_rotation(view), fov);
    }
    // Chase above the ship in its own frame. Yaw alone is discontinuous
    // when the nose passes through a pole; the full rotation stays continuous.
    let view = f.lens.weight();
    let reach =
        ships::LENGTH * 1.19_f32.lerp(1.30, view) * f.zoom.max(inspection::DOLLY_STOP).exp();
    // Close to the ground, avoid passing the boom through the nadir
    // during a steep climb. In that configuration the horizontal
    // bearing of a terrain-constrained orbit can flip by half a turn.
    let mut pitch = p.pitch;
    if !walk
        && crate::voyage::nav::landable(p.body)
        && p.altitude < 40_000.
        && !(-0.15..=0.32).contains(&pitch)
    {
        let agl = p.altitude - pads.height(p.body, p.up);
        let t = ease(((agl - 12.) / f64::from(reach) - 1.).clamp(0., 1.));
        pitch = pitch.clamp(-0.15, 0.32).lerp(pitch, t as f32);
    }
    let horizon = Quat::from_euler(EulerRot::YXZ, p.yaw, pitch, 0.);
    let rot = if walk || mode != Mode::Flight {
        horizon
    } else {
        let weight = if nav::landable(p.body) && p.altitude < 40_000. {
            let agl = p.altitude - pads.height(p.body, p.up);
            ease(((agl - 12.) / f64::from(reach) - 2.).clamp(0., 1.)) as f32
        } else {
            1.
        };
        horizon.slerp(hull_rotation(p, mode, f), weight)
    };
    let mut arm = if walk {
        rot * Vec3::new(0.59, 0.41, 3.92)
    } else {
        let orbit = Quat::from_euler(EulerRot::YXZ, f.boom.x, -f.boom.y, 0.);
        rot * orbit * Vec3::Z * reach
    };
    // Near nadir a centimetre of terrain displacement can move a camera
    // anchored on a fixed sphere by metres. Keep horizontal leverage over
    // rough ground, then release the angle limit smoothly above the ridges.
    if !walk
        && arm.y < -0.88 * reach
        && crate::voyage::nav::landable(p.body)
        && p.altitude < 40_000.
    {
        let agl = (p.altitude - pads.height(p.body, p.up)) as f32;
        let blend = ease(f64::from(((agl / reach - 0.98) / 0.25).clamp(0., 1.))) as f32;
        if let Some(side) = arm.with_y(0.).try_normalize() {
            let limited = (side * (1.0_f32 - 0.88 * 0.88).sqrt() - Vec3::Y * 0.88) * reach;
            arm = limited.lerp(arm, blend).normalize_or_zero() * reach;
        }
    }
    let mut pos = arm + if walk { Vec3::Y * 1.35 } else { Vec3::ZERO };
    if crate::voyage::nav::landable(p.body) && p.altitude < 40_000. {
        let floor = |q: Vec3| {
            let here = (p.world() + p.frame() * q.as_dvec3()).normalize();
            (pads.height(p.body, here) - p.altitude) as f32 + if walk { 0.42 } else { 3. }
        };
        pos.y = pos.y.max(floor(pos));
        // When the ground pushes the eye up, swing the arm out along
        // the same sphere. Clamping just Y can put it inside the stern.
        // Recheck the new ground as a slope can raise it further.
        if !walk && pos.y > arm.y && arm.y < 0. {
            let side = pos
                .with_y(0.)
                .try_normalize()
                .unwrap_or_else(|| Quat::from_rotation_y(p.yaw + f.boom.x) * Vec3::Z);
            for _ in 0..3 {
                let radius = (reach * reach - pos.y.min(0.).powi(2)).max(0.).sqrt();
                pos = side * radius + Vec3::Y * pos.y;
                let minimum = floor(pos);
                if minimum <= pos.y {
                    break;
                }
                pos.y = minimum;
            }
            // A cliff can defeat the bounded slope iterations. Keep
            // the final eye out of the hull even in that case.
            if pos.length_squared() < 50. * 50. {
                pos = side * reach + Vec3::Y * pos.y;
                pos.y = pos.y.max(floor(pos));
            }
        }
    }
    if walk {
        (
            Transform::from_translation(pos).with_rotation(rot * Quat::from_rotation_x(-0.086)),
            57.,
        )
    } else {
        let feel = f.feel;
        let jitter =
            Vec3::new(feel.sway(25.3), feel.heave(31.7), 0.) * (0.28 * feel.shake * (1. - view));
        let aim = rot * (Vec3::new(0., 7. * (1. - view), -3.) + jitter);
        // An orbit boom can span the crest of a ridge. Both ends may be
        // clear even when the centre of the ship is completely occluded.
        // Raise the eye, keeping its horizontal bearing and the aim fixed.
        if crate::voyage::nav::landable(p.body)
            && p.altitude < 40_000.
            && p.altitude - pads.height(p.body, p.up) < 520.
        {
            let origin = p.world();
            let frame = p.frame();
            for t in [0.25, 0.375, 0.50, 0.6, 0.69, 0.77, 0.85, 0.93] {
                let at = aim.lerp(pos, t);
                let n = (origin + frame * at.as_dvec3()).normalize();
                let gap = (pads.height(p.body, n) - p.altitude) as f32 + 2.5 - at.y;
                pos.y += gap.max(0.) / t;
            }
        }
        let transform = Transform::from_translation(pos).looking_at(aim, rot * Vec3::Y);
        let fov = (49. + feel.fov_delta * 0.85)
            .clamp(44., 64.)
            .lerp(44., view);
        f.lens.frame(transform, fov)
    }
}

// The altitude is measured at the ship centre. Reach the down stop five
// metres before touchdown so neither the shoes nor the lift snap on landing.
pub(super) fn gear_extension(agl: f64) -> f32 {
    let locked = ships::GROUND_CLEARANCE + 5.;
    ((72. - agl as f32) / (72. - locked)).clamp(0., 1.)
}

// The apparent horizon falls below the local tangent with altitude. Fade
// across the solar disk at the limb, including partial transits when the
// planet appears smaller than the Sun. All angles here are in radians.
fn solar_visibility(body: &nav::Body, au: f64, clearance: f64, sun_y: f32) -> f32 {
    let disk = (body.radius / (body.radius + clearance)).asin();
    let solar = 0.00465047 / au;
    let separation = (-f64::from(sun_y)).clamp(-1., 1.).acos();
    let half_width = solar.min(disk);
    let x = ((separation - (disk - solar).abs()) / (2. * half_width)).clamp(0., 1.);
    let max_cover = (disk / solar).min(1.).powi(2);
    (1. - max_cover * (1. - ease(x))) as f32
}

pub(super) fn horizon_visibility(p: Position, floor: f64, au: f64, sun: Vec3) -> f32 {
    let polar = f64::from(planets::POLAR[p.body]);
    if polar < 1. {
        // Transform the viewing ray and the observer into the same
        // unit-sphere space used by the reflected oblate globe.
        let stretch = |v: DVec3| v.with_y(v.y / polar);
        let origin = stretch(p.up);
        let dir = stretch(p.frame() * sun.as_dvec3()).normalize();
        let h = origin.length() * (p.radius() + p.altitude) - p.radius();
        return solar_visibility(
            &BODIES[p.body],
            au,
            h.max(0.),
            origin.normalize().dot(dir) as f32,
        );
    }
    let horizon = terrain::horizon_radius(p, floor);
    let effective = p.radius() * ((p.radius() + p.altitude) / horizon - 1.).max(0.);
    solar_visibility(&BODIES[p.body], au, effective, sun.y)
}

// Keep the solar direction available for diffuse sky fill, including
// during totality. Only transmitted light depends on the visible disc.
// Broadleaf and grass transmission both peak in the green band.
fn foliage_sun(sun: Vec3, visible: f32, beam: Vec3) -> Vec4 {
    let direction = sun.normalize_or_zero();
    let daylight = ((direction.y + 0.08) * 5.).clamp(0., 1.);
    let transmitted = beam.dot(Vec3::new(0.25, 0.65, 0.10)).clamp(0., 1.);
    direction.extend(daylight * visible.clamp(0., 1.) * transmitted)
}

// Seen from above the weather, the line of sight still crosses a column
// of air. Blend into a thin haze across the globe/terrain overlap. Both
// directions sample the same curve, including during manual flight.
fn haze(body: usize, clearance: f64, air: f32, mist: f32, range: f32) -> f32 {
    if body != 2 {
        return air * mist / range * (-(clearance as f32) / 12_000.).exp();
    }
    // Approximate a column of air with an 8.4 km scale height. A downward
    // ray crosses a finite column even when its origin is above the air.
    let h = clearance.max(0.) as f32;
    let layers = h / 8400.;
    let column = if layers < 0.0001 {
        1.
    } else {
        -(-layers).exp_m1() / layers
    };
    let edge = ease(((122_000. - clearance) / 30_000.).clamp(0., 1.)) as f32;
    column * edge * mist / range
}

// Keep the fine terrain rings fixed while a ship descends or is parked.
pub(super) fn landing_site(log: &Journal, flight: Option<&Flight>) -> Option<terrain::Landing> {
    (log.ground() || flight.is_some_and(vertical_approach))
        .then(|| terrain::Landing::at(log.ship))
        .or_else(|| flight.and_then(|f| f.apron))
}

pub(super) fn sync(
    mut commands: Commands,
    pass: Res<Passport>,
    f: Res<Flight>,
    mut scene: ResMut<Scene>,
    mut ground: ResMut<terrain::Ground>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
    mut crust: ResMut<Assets<strata::Crust>>,
    mut seas: ResMut<Assets<terrain::Sea>>,
    mut foliage: ResMut<Assets<terrain::Foliage>>,
    server: Res<AssetServer>,
    mut skies: ResMut<Assets<sky::Sky>>,
    lighting: (
        ResMut<GlobalAmbientLight>,
        Res<Time<Real>>,
        Res<crate::visual::ResolvedQuality>,
        Option<Res<crate::visual::FixedCapture>>,
    ),
    mut actors: Query<&mut suit::Suit>,
    globes: Query<&reflections::Globe>,
    squad: Res<squad::Squad>,
) {
    let log = &pass.log;
    let walk = log.mode == Mode::Walk;
    let seconds = log.utc;
    let site = landing_site(log, Some(&f));
    ground.pads = ground
        .pads
        .near(log.eye(), site, log.mode, formation::stands(&squad));
    let p = ground.pads.eye(log);
    let local = p.frame().transpose();
    let tangent = Quat::from_mat3(&local.as_mat3());
    let spin = nav::body_to_inertial(p.body, seconds);
    let primary = solar_position(p.body, seconds);
    let eye = primary + spin * p.world();
    let sun = (local * (spin.inverse() * -eye.normalize())).as_vec3();
    let distance = eye.length().max(nav::star_radius(p.body));
    let irradiance = solar_flux(p.body, seconds) * (primary.length() / distance).powi(2) as f32;
    let (cam, fov) = camera_on_ground(p, log.mode, &f, &ground.pads);
    let (cam, fov) = dock::camera(log, &f).unwrap_or_else(|| boarding::camera(log, &f, cam, fov));
    let ground_level = ground.pads.height(p.body, p.up);
    let clearance = (p.altitude - ground_level).max(0.);
    let (mist, range) = match p.body {
        1 => (0.8, 5500.),
        2 => (0.34, 30_000.),
        4 => (0.34, 17_000.),
        23 => (0.94, 3200.),
        10 | 30 => (0.03, 80_000.),
        32 | 35 | 37 => (0.16, 27_000.),
        36 => (0.36, 24_000.),
        _ => (0., 1.),
    };
    let air = if mist > 0. {
        1. - ease(((clearance - 32_000.) / 28_000.).clamp(0., 1.)) as f32
    } else {
        0.
    };
    let warp = f.warp();
    let depth = haze(p.body, clearance, air, mist, range) * (1. - warp);
    let eclipse = nav::eclipse(p.body, p.world(), seconds);
    let horizon = sky::horizon_light(p.body, sun.y, eclipse);
    let fog = DistanceFog {
        color: Color::linear_rgb(horizon.x, horizon.y, horizon.z),
        directional_light_color: Color::NONE,
        directional_light_exponent: 12.,
        falloff: if p.body == 2 {
            FogFalloff::Atmospheric {
                extinction: Vec3::new(0.72, 0.95, 1.36) * depth,
                inscattering: Vec3::new(0.62, 0.94, 1.32) * depth,
            }
        } else {
            FogFalloff::Exponential { density: depth }
        },
    };
    // Exposure tracks incident irradiance, preserving material response from
    // Mercury to Neptune while limiting the required HDR range.
    let illumination = irradiance.clamp(0.004, 6.8);
    let mut open = horizon_visibility(
        p,
        ground_level,
        distance / nav::star_radius(p.body) * 0.00465047,
        sun,
    );
    if p.body == 6
        && let Some(root) = scene.globes[6]
        && let Ok(globe) = globes.get(root)
    {
        open *= globe.ring_light(p, sun);
    }
    let (mut ambient, time, quality, capture) = lighting;
    scene.local_sky =
        p.body == 2 && quality.clouds.effective && scene.weather_source.get().is_some();
    let shade = if scene.local_sky {
        scene.weather_source.shade(p, seconds, sun)
    } else {
        0.
    };
    let response = if capture.is_some() || !scene.local_sky {
        1.
    } else {
        -(-time.delta_secs() * 5.).exp_m1()
    };
    scene.cloud_shade = scene.cloud_shade.lerp(shade, response);
    let visible = eclipse * open;
    let direct = visible * (1. - scene.cloud_shade);
    let (_, _, beam) = reflections::sunlight(p.body, p.altitude, sun);
    let key_color = star_tint(p.body) * beam;
    let key_strength = if matches!(p.body, 1 | 23) {
        1. - 0.59 * air
    } else {
        1.
    };
    // Adapt in linear light to avoid a brief highlight flare at sunset.
    let adaptation = 0.125 + 0.875 * visible * (1. - 0.42 * scene.cloud_shade);
    let ev = 13.18 + illumination.log2() + adaptation.log2();
    let ev = if f.station.is_some() {
        10.65
    } else {
        ev.lerp(12.2, warp)
    };
    commands.entity(scene.camera).insert((
        cam,
        Exposure { ev100: ev },
        fog,
        Projection::Perspective(PerspectiveProjection {
            near: 0.045,
            far: 100_000_000.,
            fov: fov.to_radians(),
            ..default()
        }),
    ));
    let space = Color::srgb(0.83, 0.90, 1.);
    let mut diffuse = 0.038 + 0.962 * visible;
    ambient.color = match p.body {
        2 => {
            // Compensate the camera's disc-dependent adaptation so the
            // last sliver of sunlight cannot switch off the blue sky fill.
            let (tint, sky) = sky::earth_fill(sun.y, eclipse, scene.cloud_shade);
            diffuse = diffuse.lerp(sky * adaptation, air);
            space.mix(&Color::linear_rgb(tint.x, tint.y, tint.z), air)
        }
        1 | 23 => space.mix(&Color::srgb(1., 0.79, 0.55), air),
        4 | 35 => space.mix(&Color::srgb(1., 0.81, 0.7), air),
        _ => space,
    };
    ambient.brightness =
        (570. + 1630. * air) * illumination * diffuse * (1. + 0.61 * scene.cloud_shade);
    // One stable light field inside the jump. The origin can switch
    // without the hull flipping between two different solar exposures.
    ambient.color = ambient.color.mix(&Color::srgb(0.50, 0.79, 1.), warp);
    ambient.brightness = ambient.brightness.lerp(8700., warp);
    let up = if sun.y.abs() > 0.998 {
        Vec3::Z
    } else {
        Vec3::Y
    };
    let illuminance = 117000. * illumination * key_strength * direct * (1. - warp);
    if scene.earth_shadows != (p.body == 2) {
        scene.earth_shadows = p.body == 2;
        commands
            .entity(scene.key)
            .insert(shadow_splits(scene.earth_shadows));
    }
    commands.entity(scene.key).insert((
        Transform::IDENTITY.looking_to(-sun, up),
        DirectionalLight {
            color: Color::linear_rgb(key_color.x, key_color.y, key_color.z),
            contact_shadows_enabled: illuminance > 0. && scene.contacts.is_some(),
            illuminance,
            shadow_maps_enabled: illuminance > 0.,
            shadow_depth_bias: 0.012,
            shadow_normal_bias: 0.55,
            ..default()
        },
    ));
    sky::update(&mut skies, p, sun, seconds, tangent, open);
    ground.update(
        &mut commands,
        &server,
        &mut meshes,
        &mut mats,
        &mut crust,
        &mut seas,
        &mut foliage,
        p,
        foliage_sun(sun, direct, beam),
        horizon.extend(eclipse),
        seconds,
    );
    let spin = Quat::from_mat3(&(local * log.ship.frame()).as_mat3());
    let vessel = Transform::from_translation(p.offset(log.ship.world()).as_vec3())
        .with_rotation(spin * hull_rotation(log.ship, log.mode, &f));
    commands.entity(scene.ship).insert(vessel);
    scene.wash.update(
        &mut commands,
        &mut meshes,
        wash::Frame {
            agl: clearance as f32,
            rotation: vessel.rotation,
            camera: cam,
            daylight: direct * sun.y.max(0.),
            grade: Vec2::ZERO,
            // Ground spray only near the surveyed touchdown point.
            apron: site.map_or(0., |a| (1. - a.distance(p.up) as f32 / 10.).clamp(0., 1.)),
        },
        &pass,
        &f,
    );
    let gear = if log.ground() {
        1.
    } else {
        gear_extension(if walk {
            log.ship.altitude - ground.pads.height(log.ship.body, log.ship.up)
        } else {
            clearance
        })
    };
    let thrust = f.engine_power(log);
    ships::set_thrust(
        &mut commands,
        scene.ship,
        thrust,
        gear,
        illumination.lerp(0.5, warp),
        ships::cabin_occluded(
            &f,
            log,
            vessel.rotation.inverse() * (cam.translation - vessel.translation),
        ),
    );
    let eva = f.boarding.eva_position();
    let first = f.station.is_some() || f.cockpit || boarding::first_person(log, &f);
    let (suit_pose, seat_drop) = if let Some(body) = dock::player_body(log, &f) {
        (body, 0.)
    } else if let (Some(feet), Some(pilot)) = (eva, log.walker) {
        let facing = Quat::from_rotation_y(pilot.yaw - log.ship.yaw);
        let offset = if first {
            facing * Vec3::Z * 0.18
        } else {
            Vec3::ZERO
        };
        (
            vessel.mul_transform(Transform::from_translation(feet + offset).with_rotation(facing)),
            0.,
        )
    } else if let Some((body, drop)) = boarding::cabin_body(log, &f) {
        (vessel.mul_transform(body), drop)
    } else {
        let facing = Quat::from_rotation_y(p.yaw);
        let offset = if first {
            facing * Vec3::Z * 0.18
        } else {
            Vec3::ZERO
        };
        (
            Transform::from_translation(Vec3::Y * f.boarding.elevation() + offset)
                .with_rotation(facing),
            0.,
        )
    };
    commands.entity(scene.explorer).insert((
        suit_pose,
        if walk || log.walker.is_some() || first {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        },
    ));
    if let Ok(mut actor) = actors.get_mut(scene.explorer) {
        actor.first_person = first;
        actor.seat_drop = seat_drop;
        actor.floating = eva.is_some();
        actor.airborne = eva.is_some() || f.boarding.jump_height > 0.;
        actor.velocity = if eva.is_some() {
            vessel.rotation * f.boarding.velocity
        } else if walk {
            f.boarding.velocity
        } else {
            Vec3::ZERO
        };
        actor.boarding = f.boarding.climbing();
    }
    if let Some(portal) = &f.gate {
        commands
            .entity(scene.lens)
            .insert((Visibility::Inherited, portal.transform(p.world(), local)));
    } else {
        commands.entity(scene.lens).insert(Visibility::Hidden);
    }
    // Only the local body and its resolvable companion need full texture sets.
    let destination = if f.crew.aboard() {
        jump::passenger_destination(&f.crew)
    } else {
        None
    };
    for (id, slot) in scene.globes.iter_mut().enumerate() {
        let companion = resolved_pair(p.body, id) || resolvable(p.body, id, eye, seconds);
        let warming = destination == Some(id)
            || (f.panel == Panel::Planet && f.globe.remote == Some(id))
            || matches!(f.course, Some(Course::Passage { from, to, .. }) if id == to.body || id == from.body);
        if id != p.body && !companion && !warming {
            if let Some(e) = slot.take() {
                commands.entity(e).try_despawn();
            }
            continue;
        }
        let root = *slot.get_or_insert_with(|| {
            let e = planets::spawn(&mut commands, id);
            commands.entity(e).insert(DespawnOnExit(GameState::Voyage));
            e
        });
        let (delta, rotation) = if companion {
            // Transform the relative position and both independent body
            // attitudes through the same ecliptic frame as navigation.
            let inv = nav::body_to_inertial(p.body, seconds).inverse();
            let d = inv * (solar_position(id, seconds) - solar_position(p.body, seconds));
            (
                p.offset(d),
                tangent * (inv * nav::body_to_inertial(id, seconds)).as_quat(),
            )
        } else {
            (p.offset(DVec3::ZERO), tangent)
        };
        let hidden = if id == p.body {
            ground.weight(p) >= 1.
        } else {
            !companion
        };
        let transform = if p.body == id && crate::voyage::nav::landable(id) {
            backdrop(p, delta, cam.translation, rotation)
        } else {
            body_transform(delta, BODIES[id].radius, rotation)
        };
        commands.entity(root).insert((
            transform,
            if hidden {
                Visibility::Hidden
            } else {
                Visibility::Inherited
            },
            planets::Sunlight {
                direction: -(rotation * nav::sun(id, seconds).as_vec3()),
                irradiance: solar_flux(id, seconds),
            },
        ));
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn landing_gear_locks_before_contact_and_retracts_by_hover() {
        let floor = f64::from(ships::GROUND_CLEARANCE);
        assert_eq!(gear_extension(floor), 1.);
        assert_eq!(gear_extension(floor + 5.), 1.);
        assert!(gear_extension(floor + 10.) > gear_extension(floor + 45.));
        assert!(gear_extension(floor + 45.) > 0.);
        assert_eq!(gear_extension(floor + 80.), 0.);
    }

    #[test]
    fn foliage_transmission_follows_the_disc_and_atmospheric_column() {
        let (_, _, noon) = reflections::sunlight(2, 0., Vec3::Y);
        let (_, _, sunset) = reflections::sunlight(2, 0., Vec3::X);
        let full = foliage_sun(Vec3::Y, 1., noon);
        let half = foliage_sun(Vec3::Y, 0.5, noon);
        assert!(full.w > 0. && full.w <= 1.);
        assert_eq!(half.w, full.w * 0.5);
        assert_eq!(foliage_sun(Vec3::Y, 0., noon), Vec3::Y.extend(0.));
        assert_eq!(foliage_sun(Vec3::NEG_Y, 1., Vec3::ONE).w, 0.);
        assert!(foliage_sun(Vec3::X, 1., sunset).w < full.w * 0.4);
        assert_eq!(foliage_sun(Vec3::Y, 1., Vec3::ZERO).w, 0.);
    }

    #[test]
    fn cockpit_follows_the_inclined_hull_until_clear_of_the_slope() {
        let mut p = Position::anchor(4);
        let floor = terrain::height(p.body, p.up);
        p.pitch = 0.;
        p.altitude = floor + f64::from(ships::GROUND_CLEARANCE);
        let f = Flight {
            cockpit: true,
            course: Some(Course::Ascent { from: p }),
            ..default()
        };
        let parked = hull_rotation(p, Mode::Landed, &f);
        assert!((parked * Vec3::Y).y < 0.999);
        let mut last = parked;
        for step in 0..=200 {
            p.altitude = floor + f64::from(ships::GROUND_CLEARANCE) + 0.1 * step as f64;
            let hull = hull_rotation(p, Mode::Flight, &f);
            assert!(hull.angle_between(last) < 0.005);
            let (eye, _) = camera_pose(p, Mode::Flight, &f, None);
            assert!(eye.translation.distance(hull * ships::COCKPIT) < 0.0001);
            last = hull;
        }
        assert!(last.angle_between(Quat::IDENTITY) < 0.001);
    }

    #[test]
    fn steering_keeps_the_cockpit_eye_fixed_in_hull_space() {
        let mut p = Position::anchor(2);
        let mut f = Flight {
            cockpit: true,
            ..default()
        };
        for i in 0..180 {
            p.yaw = i as f32 * 0.05;
            p.pitch = p.yaw.sin() * 0.6;
            let hull = hull_rotation(p, Mode::Flight, &f);
            f.feel.accel = hull.inverse() * Vec3::Y * 9.81;
            f.velocity = Vec3::Y * 0.05;
            f.hotas.command(0., p.yaw.cos(), p.yaw.sin());
            f.hotas.step(1. / 60., None);
            f.helm.lean = f.hotas.sight();
            let (cam, fov) = camera_pose(p, Mode::Flight, &f, None);
            let eye = hull.inverse() * cam.translation;
            assert!(
                cam.rotation.abs_diff_eq(hull, 1e-6),
                "{:?} vs {hull:?}",
                cam.rotation
            );
            assert!(eye.distance(ships::COCKPIT) < 0.0001);
            assert_eq!(fov, 82.);
        }
    }

    #[test]
    fn pilot_turns_in_place_without_changing_eva_perspective() {
        let p = Position::anchor(2);
        let mut f = Flight {
            cockpit: true,
            ..default()
        };
        let (forward, fov) = camera_pose(p, Mode::Flight, &f, None);
        assert_eq!(fov, 82.);
        f.head = Vec2::new(1.57, -0.56);
        f.pilot_zoom = 8.;
        let (side, wide) = camera_pose(p, Mode::Landed, &f, None);
        assert_eq!(wide, 90.);
        assert_eq!(forward.translation, side.translation);
        assert!(side.forward().dot(*forward.forward()).abs() < 0.001);
        let (eva, walking) = camera_pose(p, Mode::Walk, &f, None);
        assert_eq!(walking, 73.);
        assert_eq!(eva.rotation, forward.rotation);
    }

    #[test]
    fn chase_is_above_and_behind_the_hull_through_roll_and_vertical_flight() {
        use std::f32::consts::FRAC_PI_2;
        for (yaw, pitch, bank) in [(0., 0., 0.28), (1.34, FRAC_PI_2, -1.1), (3.8, -1.57, 2.98)] {
            let f = Flight {
                boom: Vec2::new(0., 0.235),
                bank,
                ..default()
            };
            let mut p = Position::anchor(2);
            p.altitude = 400000.;
            p.yaw = yaw;
            p.pitch = pitch;
            let (cam, _) = camera_pose(p, Mode::Flight, &f, None);
            let q = Quat::from_euler(EulerRot::YXZ, yaw, pitch, bank);
            let local = q.inverse() * cam.translation;
            assert!(local.x.abs() < 0.001 && local.z > 0. && local.y > 0.);
            assert!(cam.right().dot(q * Vec3::X) > 0.9999);
        }
    }

    #[test]
    fn solar_extinction_is_spectral_and_continuous_above_the_weather() {
        let beam = |body, altitude, y: f32| {
            reflections::sunlight(body, altitude, Vec3::new((1. - y * y).sqrt(), y, 0.)).2
        };
        let noon = beam(2, 0., 1.);
        let evening = beam(2, 0., 0.075);
        assert!(noon.x > noon.z && evening.z < noon.z && evening.x > 4. * evening.z);
        assert_eq!(beam(3, 0., 0.2), Vec3::ONE);
        assert!(beam(2, 180000., 0.01).distance(Vec3::ONE) < 0.0001);
    }

    #[test]
    fn orbital_haze_is_continuous_and_weak_at_the_terrain_handoff() {
        let density = |h| haze(2, h, 1., 0.34, 30000.);
        for h in [10000., 34000., 60000., 70000., 86000., 112000.] {
            assert!((density(h - 1.) - density(h + 1.)).abs() < 2e-9);
        }
        let attenuation = 1. - (-density(76000.) * 76000.).exp();
        assert!((0.07..0.13).contains(&attenuation));
        assert_eq!(density(125000.), 0.);
        assert_eq!(haze(3, 4000., 0., 0., 1.), 0.);
    }

    #[test]
    fn oblate_giants_do_not_cast_spherical_midnight_shadows() {
        let utc = 1_767_225_600.;
        for (body, lat, lon) in [(6, -15.710488, 167.845961), (5, 32.766326, 179.980757)] {
            let mut p = Position::anchor(body);
            p.up = nav::normal(lat, lon);
            p.east = nav::east(p.up);
            let sun = (p.frame().transpose() * nav::sun(body, utc)).as_vec3();
            let au = 1. / f64::from(solar_flux(body, utc)).sqrt();
            assert_eq!(solar_visibility(&BODIES[body], au, p.altitude, sun.y), 0.);
            assert_eq!(horizon_visibility(p, 0., au, sun), 1.);
            assert_eq!(horizon_visibility(p, 0., au, Vec3::NEG_Y), 0.);
        }
    }

    #[test]
    fn the_backdrop_preserves_the_limb_even_when_drawn_behind_the_terrain() {
        for body in 0..5 {
            let mut p = Position::anchor(body);
            for h in [38_000., 45_000., 64_000., 83_000., 100_000., 121_000.] {
                p.altitude = h;
                let cam = Vec3::new(58., -37., 53.);
                let offset = -DVec3::Y * (h + p.radius());
                let tf = backdrop(p, offset, cam, Quat::IDENTITY);
                let from_eye = tf.translation - cam;
                let ratio = tf.scale.x / from_eye.length();
                let expected = p.radius() / (offset - cam.as_dvec3()).length();
                assert!((f64::from(ratio) - expected).abs() < 0.0000003);
                let gap = from_eye.length() - tf.scale.x - (h as f32 + cam.y);
                if h <= 64_000. {
                    assert!(gap > 11_970.);
                }
            }
        }
    }

    #[test]
    fn olympus_mons_does_not_eclipse_the_low_sun_from_orbit() {
        let mut p = Position::anchor(4);
        p.up = nav::normal(18.65, -133.8);
        let h = terrain::height(4, p.up);
        assert!(h > 19_000.);
        let y = (-13.28f32).to_radians().sin();
        p.altitude = 110_000.;
        let mars = &BODIES[4];
        assert_eq!(solar_visibility(mars, 1.63, p.altitude - h, y), 0.);
        assert_eq!(terrain::horizon_radius(p, h), p.radius());
        assert_eq!(horizon_visibility(p, h, 1.63, Vec3::Y * y), 1.);
        let mut last = 0.;
        for agl in 0..=36_000 {
            p.altitude = h + f64::from(agl);
            let dip = (terrain::horizon_radius(p, h) / (p.radius() + p.altitude)).acos();
            assert!(dip >= last);
            if agl > 1_000 {
                assert!(dip - last < 0.00002);
            }
            last = dip;
        }
    }

    #[test]
    fn the_planet_shadows_the_ship_smoothly_at_ground_level_and_in_orbit() {
        let earth = &BODIES[2];
        assert_eq!(solar_visibility(earth, 1., 400_000., -1.), 0.);
        assert_eq!(solar_visibility(earth, 1., 400_000., -0.2), 1.);
        assert_eq!(solar_visibility(earth, 1., 0., -0.2), 0.);
        assert!((solar_visibility(earth, 1., 0., 0.) - 0.5).abs() < 1e-5);
        let rim = -((1. - (earth.radius / (earth.radius + 50_000.)).powi(2)).sqrt() as f32);
        let a = solar_visibility(earth, 1., 49_999., rim);
        let b = solar_visibility(earth, 1., 50_001., rim);
        assert!(a < 0.5 && b > 0.5 && b - a < 0.001);
        assert!(solar_visibility(earth, 1., 1e10, -1.) > 0.95);
    }

    #[test]
    fn orbital_compression_preserves_apparent_size() {
        for body in 0..9 {
            let p = Position::anchor(body);
            let delta = p.offset(DVec3::ZERO);
            let tf = body_transform(delta, p.radius(), Quat::IDENTITY);
            assert!(
                (tf.scale.x / tf.translation.length() - (p.radius() / p.world().length()) as f32)
                    .abs()
                    < 1e-6
            );
            assert!((tf.translation.normalize() - Vec3::NEG_Y).length() < 1e-5);
        }
    }
}
