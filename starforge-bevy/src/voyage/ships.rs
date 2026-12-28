//! Full-scale orbital craft. Each GLB contains one indexed mesh, batched by
//! finish and moving assembly. See tools/voyage_ships.py for the primitive order.
use super::{Flight, Passport};
use bevy::{
    camera::{Exposure, visibility::VisibilityRange},
    gltf::GltfAssetLabel,
    image::{ImageAddressMode, ImageLoaderSettings, ImageSampler},
    light::NotShadowCaster,
    prelude::*,
};

/// Local metres. The pilot looks along -Z, with +Y up.
pub(super) const COCKPIT: Vec3 = Vec3::new(0., 5.65, -19.02);
pub(super) const GROUND_CLEARANCE: f32 = 10.4;
pub(super) const LENGTH: f32 = 78.;
/// Walkable ground just outboard of the starboard transfer lift.
pub(super) const AIRLOCK: Vec3 = Vec3::new(13.2, -GROUND_CLEARANCE, -12.);

const MODELS: [&str; 4] = [
    "voyage/ships/striker.glb",
    "voyage/ships/dispatcher.glb",
    "voyage/ships/insurgent.glb",
    "voyage/ships/prospector.glb",
];
const PAINT: usize = 1;
const GLASS: usize = 4;
const LAMPS: usize = 5;
const SCREENS: usize = 6;
const GEAR: usize = 7;
const PLUME: usize = 8;
const PLATFORM: usize = 10;
const PISTONS: usize = 11;
const CAB: usize = 12;
const DOOR_FORE: usize = 13;
const DOOR_AFT: usize = 14;
const CABIN_LIGHTS: usize = 15;
const PRIMITIVES: usize = 19;
pub(super) const LOWER_DECK: f32 = -2.67;
pub(super) const UPPER_DECK: f32 = 4.7;
pub(super) const PLATFORM_FLOOR: f32 = -10.23;
const NOZZLE_Z: f32 = 38.94;

#[derive(Component, Clone, Copy, Default)]
pub(super) struct Target {
    throttle: f32,
    gear: f32,
    irradiance: f32,
}

#[derive(Component, Default)]
pub(super) struct Drive {
    pub(super) thrust: f32,
    pub(super) extension: f32,
}

#[derive(Component)]
pub(super) enum Moving {
    LandingGear,
    Exhaust,
    Lift,
    Rails,
    Transfer(f32),
    Door(f32),
}

/// Commands are deferred so the host can set the controls on the spawn frame.
pub(super) fn set_thrust(
    commands: &mut Commands,
    ship: Entity,
    throttle: f32,
    gear: f32,
    irradiance: f32,
) {
    commands.entity(ship).insert(Target {
        throttle: throttle.clamp(0., 2.),
        gear: gear.clamp(0., 1.),
        irradiance,
    });
}

// These handles may be requested before the GLB importer sees its image
// URIs. Match its linear, repeating sampler from the first request.
fn image(server: &AssetServer, file: &'static str, srgb: bool) -> Handle<Image> {
    server
        .load_builder()
        .with_settings(move |s: &mut ImageLoaderSettings| {
            s.is_srgb = srgb;
            s.sampler = ImageSampler::linear();
            let desc = s.sampler.get_or_init_descriptor();
            desc.address_mode_u = ImageAddressMode::Repeat;
            desc.address_mode_v = ImageAddressMode::Repeat;
        })
        .load(file)
}

fn livery(
    materials: &mut Assets<StandardMaterial>,
    server: &AssetServer,
    tint: Color,
) -> Handle<StandardMaterial> {
    // Mix a small amount of the owner's colour into the oxide primer.
    let tone = tint.to_linear();
    let orm = image(server, "voyage/ships/coating.png", false);
    materials.add(StandardMaterial {
        base_color: Color::linear_rgb(
            0.235 + 0.41 * tone.red,
            0.042 + 0.33 * tone.green,
            0.031 + 0.34 * tone.blue,
        ),
        base_color_texture: Some(image(server, "voyage/ships/panels.png", true)),
        metallic_roughness_texture: Some(orm.clone()),
        occlusion_texture: Some(orm),
        normal_map_texture: Some(image(server, "voyage/ships/thermal.png", false)),
        metallic: 0.35,
        reflectance: 0.46,
        perceptual_roughness: 1.,
        ..default()
    })
}

fn emissions(
    materials: &mut Assets<StandardMaterial>,
) -> (Handle<StandardMaterial>, Handle<StandardMaterial>) {
    let plasma = materials.add(StandardMaterial {
        base_color: Color::linear_rgb(1.21, 1.43, 1.65),
        unlit: true,
        alpha_mode: AlphaMode::Add,
        cull_mode: None,
        ..default()
    });
    let lamps = materials.add(StandardMaterial {
        base_color: Color::linear_rgb(2.58, 2.71, 2.93),
        unlit: true,
        ..default()
    });
    (lamps, plasma)
}

type Livery = (usize, [u8; 3]);
struct Skin {
    variant: usize,
    parts: [(Mesh3d, MeshMaterial3d<StandardMaterial>); PRIMITIVES],
}

fn skin(
    materials: &mut Assets<StandardMaterial>,
    server: &AssetServer,
    variant: usize,
    tint: Color,
) -> Skin {
    let path = MODELS.get(variant).copied().unwrap_or(MODELS[3]);
    let paint = livery(materials, server, tint);
    let (lamps, plasma) = emissions(materials);
    // A neutral multiplier leaves the cyan and amber annunciators distinct.
    // Keep the LCD whites just above diffuse white, well below the HDR lamps.
    let displays = materials.add(StandardMaterial {
        base_color: Color::linear_rgb(1.22, 1.22, 1.22),
        base_color_texture: Some(image(server, "voyage/ships/instruments.png", true)),
        unlit: true,
        ..default()
    });
    let overhead = materials.add(StandardMaterial {
        unlit: true,
        ..default()
    });
    let parts = std::array::from_fn(|primitive| {
        let label = GltfAssetLabel::Primitive { mesh: 0, primitive };
        let mesh = server.load(label.from_asset(path));
        // Bevy's PBR importer exposes the standard material alongside
        // each GltfMaterial. Override only the livery and light sources.
        let material = match primitive {
            PAINT => paint.clone(),
            SCREENS => displays.clone(),
            PLUME => plasma.clone(),
            LAMPS => lamps.clone(),
            CABIN_LIGHTS => overhead.clone(),
            _ => server.load(format!("{path}#Material{primitive}/std")),
        };
        (Mesh3d(mesh), MeshMaterial3d(material))
    });
    Skin { variant, parts }
}

// Align the pools of reflected light on the vanes with each engine bank.
fn engine_lights(commands: &mut Commands, ship: Entity, variant: usize) -> Vec<Entity> {
    drives(variant)
        .iter()
        .map(|&(x, y)| {
            commands
                .spawn((
                    ChildOf(ship),
                    Spill::Drive,
                    PointLight {
                        color: Color::srgb(0.39, 0.71, 1.0),
                        range: 11.,
                        radius: 1.4,
                        intensity: 0.,
                        ..default()
                    },
                    Transform::from_xyz(x, y, NOZZLE_Z + 0.74),
                ))
                .id()
        })
        .collect()
}

#[derive(Component)]
pub(super) struct Airframe {
    home: Skin,
    paint: [u8; 3],
    parts: [Entity; PRIMITIVES],
    engines: Vec<Entity>,
    visiting: Option<Livery>,
    pending: Option<(Livery, Skin)>,
}

/// All four ships share primitive ordering, deck geometry and instruments.
/// Retain the private hull's handles for an immediate return. Apply a new
/// set only after its meshes are ready, keeping the cockpit and rig alive.
pub(super) fn refresh_hull(
    mut commands: Commands,
    flight: Res<Flight>,
    server: Res<AssetServer>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut ships: Query<(Entity, &mut Airframe)>,
    mut fixtures: Query<(&super::lighting::Lamp, &mut Transform)>,
) {
    for (ship, mut frame) in &mut ships {
        // Landing on an identical hull needs no new materials, GPU bind
        // groups or bounds. Preserve the already visible cabin.
        let target = flight
            .crew
            .livery
            .filter(|&key| key != (frame.home.variant, frame.paint));
        if frame.visiting == target {
            if frame.pending.is_some() {
                frame.pending = None;
            }
            continue;
        }
        if let Some(key @ (variant, [r, g, b])) = target {
            if frame.pending.as_ref().is_none_or(|(id, _)| *id != key) {
                frame.pending = Some((
                    key,
                    skin(&mut materials, &server, variant, Color::srgb_u8(r, g, b)),
                ));
            }
            if frame.pending.as_ref().is_some_and(|(_, skin)| {
                skin.parts
                    .iter()
                    .any(|(mesh, _)| !server.is_loaded_with_dependencies(mesh.0.id()))
            }) {
                continue;
            }
        }
        let previous = frame
            .visiting
            .map_or(frame.home.variant, |(variant, _)| variant);
        let loaded = frame.pending.take().filter(|(id, _)| Some(*id) == target);
        let new = loaded.as_ref().map_or(&frame.home, |(_, skin)| skin);
        let variant = new.variant;
        if previous == variant {
            commands
                .entity(frame.parts[PAINT])
                .insert(new.parts[PAINT].1.clone());
        } else {
            for (&entity, part) in frame.parts.iter().zip(&new.parts) {
                commands
                    .entity(entity)
                    .insert(part.clone())
                    .remove::<bevy::camera::primitives::Aabb>();
            }
        }
        if previous != variant {
            for light in frame.engines.drain(..) {
                commands.entity(light).despawn();
            }
            frame.engines = engine_lights(&mut commands, ship, variant);
            for (lamp, mut tf) in &mut fixtures {
                if matches!(
                    lamp,
                    super::lighting::Lamp::Port | super::lighting::Lamp::Starboard
                ) {
                    tf.translation.z = super::lighting::wing_z(variant);
                }
            }
        }
        frame.visiting = target;
    }
}

pub(super) fn spawn(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    server: &AssetServer,
    variant: usize,
    tint: Color,
) -> Entity {
    let home = skin(materials, server, variant, tint);
    let mut parts = [Entity::PLACEHOLDER; PRIMITIVES];
    let ship = commands
        .spawn((
            Name::new("Voyage airframe"),
            Transform::IDENTITY,
            Visibility::Inherited,
            Target::default(),
            Drive::default(),
        ))
        .with_children(|children| {
            // Service lamps are warm to separate the boarding lift from
            // the blue drive lights, especially at the night terminator.
            for s in [-1., 1.] {
                children.spawn((
                    Spill::Lift,
                    PointLight {
                        color: Color::srgb(1., 0.784, 0.53),
                        range: 14.,
                        radius: 0.39,
                        intensity: 0.,
                        ..default()
                    },
                    Transform::from_xyz(12.9, -3.29, -12. + 1.88 * s),
                ));
            }
            // Broad lights approximate the strips above each station without
            // one light per lens. The warm lock leads back to the apron. The
            // overhead at the helm puts a soft highlight on the console rim.
            let deck = Color::srgb(0.86, 0.93, 1.);
            let lock = Color::srgb(1., 0.85, 0.68);
            for (x, y, z, range, radius, flux, color, moving) in [
                (3.27, -0.65, -12., 3.69, 0.49, 265_000., deck, false),
                (7.06, -0.65, -12., 3.69, 0.49, 280_000., lock, false),
                (0., -1.02, -12., 2.84, 0.46, 155_000., deck, true),
                (-2.58, 6.22, -16.83, 4.25, 0.62, 227_000., deck, false),
                (2.58, 6.22, -16.83, 4.25, 0.62, 227_000., deck, false),
                (
                    0.,
                    6.29,
                    -18.68,
                    3.21,
                    0.53,
                    145_000.,
                    Color::srgb(1., 0.92, 0.83),
                    false,
                ),
            ] {
                let mut fixture = children.spawn((
                    Spill::Cabin(flux, color),
                    PointLight {
                        color,
                        range,
                        radius,
                        intensity: 0.,
                        ..default()
                    },
                    Transform::from_xyz(x, y, z),
                ));
                if moving {
                    fixture.insert(Moving::Transfer(y));
                }
            }
            // Broad, short-range pools follow the actual ceiling strips.
            // Cut power to the hidden deck when the crew is outside.
            for (x, z, color) in [
                (0., -8., deck),
                (0., -3., deck),
                (0., 2.5, deck),
                (-4.45, -4.3, lock),
                (-4.45, 1.8, lock),
                (4.45, -4.3, deck),
                (4.45, 1.8, deck),
                (-3.75, 9.25, lock),
                (3.75, 9.25, lock),
                (-3.75, 15.75, lock),
                (3.75, 15.75, lock),
            ] {
                let aisle = x == 0.;
                let flux = if aisle { 285_000. } else { 420_000. };
                children.spawn((
                    Spill::Below(flux, color),
                    PointLight {
                        color,
                        range: if aisle { 5.3 } else { 6.35 },
                        radius: 0.71,
                        intensity: 0.,
                        ..default()
                    },
                    Transform::from_xyz(x, -0.44, z),
                ));
            }
            // A cyan reflection from the magnetic bottle and an amber
            // wash from each powered inverter stack in the engine room.
            for (x, z) in [(0., 13.), (-5.95, 12.8), (5.95, 12.8)] {
                let core = x == 0.;
                children.spawn((
                    Spill::EngineRoom(core),
                    PointLight {
                        color: if core {
                            Color::srgb(0.34, 0.81, 1.)
                        } else {
                            Color::srgb(1., 0.49, 0.14)
                        },
                        range: if core { 4.3 } else { 3.6 },
                        radius: if core { 0.85 } else { 0.58 },
                        intensity: 0.,
                        ..default()
                    },
                    Transform::from_xyz(x, -1.25, z),
                ));
            }
            // The LCDs cast a tight spill across the matching sill and switches.
            for x in [-0.56, 0.56] {
                children.spawn((
                    Spill::Console,
                    PointLight {
                        color: Color::srgb(0.36, 0.78, 1.),
                        range: 0.79,
                        radius: 0.19,
                        intensity: 0.,
                        ..default()
                    },
                    Transform::from_xyz(x, 5.035, -19.71),
                ));
            }
            for (primitive, part) in home.parts.iter().enumerate() {
                let mut child = children.spawn(part.clone());
                parts[primitive] = child.id();
                if matches!(primitive, GLASS | PLUME | LAMPS | SCREENS | CABIN_LIGHTS) {
                    child.insert(NotShadowCaster);
                }
                match primitive {
                    CABIN_LIGHTS => {
                        child.insert(super::lighting::Overhead);
                    }
                    GEAR => {
                        child.insert((Moving::LandingGear, Visibility::Hidden));
                    }
                    PLATFORM => {
                        child.insert(Moving::Lift);
                    }
                    PISTONS => {
                        child.insert((Moving::Rails, Visibility::Hidden));
                    }
                    CAB => {
                        child.insert(Moving::Transfer(0.));
                    }
                    DOOR_FORE | DOOR_AFT => {
                        child.insert(Moving::Door(if primitive == DOOR_FORE { -1. } else { 1. }));
                    }
                    PLUME => {
                        child.insert((Moving::Exhaust, Visibility::Hidden));
                    }
                    _ => {}
                }
            }
        })
        .id();
    let engines = engine_lights(commands, ship, variant);
    let color = tint.to_srgba();
    commands.entity(ship).insert(Airframe {
        home,
        paint: [color.red, color.green, color.blue].map(|v| (v * 255.).round() as u8),
        parts,
        engines,
        visiting: None,
        pending: None,
    });
    super::lighting::install(commands, ship, meshes, materials, variant);
    ship
}

// Remote hulls have no local Drive, lamps casting light, instrument surfaces
// or boarding controls. The few moving meshes only change on network updates.
pub(super) struct RemoteParts {
    legs: [Entity; 3],
    exhaust: Entity,
    landed: bool,
    thrust: f32,
}

impl RemoteParts {
    pub(super) fn update(&mut self, commands: &mut Commands, landed: bool, thrust: f32) {
        if landed != self.landed {
            self.landed = landed;
            for leg in self.legs {
                commands.entity(leg).insert(if landed {
                    Visibility::Inherited
                } else {
                    Visibility::Hidden
                });
            }
        }
        let power = if landed { 0. } else { thrust.clamp(0., 2.) };
        if (power - self.thrust).abs() > 0.008 || (power > 0.012) != (self.thrust > 0.012) {
            self.thrust = power;
            let mut tf = Transform::IDENTITY;
            let visible = plume(&mut tf, power);
            commands.entity(self.exhaust).insert((
                tf,
                if visible {
                    Visibility::Inherited
                } else {
                    Visibility::Hidden
                },
            ));
        }
    }
}

pub(super) fn remote(
    commands: &mut Commands,
    materials: &mut Assets<StandardMaterial>,
    server: &AssetServer,
    variant: usize,
    tint: Color,
) -> (Entity, RemoteParts) {
    let path = MODELS.get(variant).copied().unwrap_or(MODELS[3]);
    let paint = livery(materials, server, tint);
    let (lamps, plasma) = emissions(materials);
    // Opaque smoked glass seals the unmodelled interior.
    let glass = materials.add(StandardMaterial {
        base_color: Color::srgb(0.095, 0.15, 0.18),
        metallic: 0.67,
        perceptual_roughness: 0.19,
        ..default()
    });
    let ship = commands
        .spawn((
            Name::new("Squad vessel"),
            Transform::IDENTITY,
            Visibility::Inherited,
        ))
        .id();
    let mut part = |primitive| {
        let label = GltfAssetLabel::Primitive { mesh: 0, primitive };
        let material = match primitive {
            PAINT => paint.clone(),
            GLASS => glass.clone(),
            PLUME => plasma.clone(),
            LAMPS => lamps.clone(),
            _ => server.load(format!("{path}#Material{primitive}/std")),
        };
        let mut child = commands.spawn((
            ChildOf(ship),
            Mesh3d(server.load(label.from_asset(path))),
            MeshMaterial3d(material),
            VisibilityRange {
                // Most triangles are machined detail in primitives 2/3.
                // At range only primary hull, glass and emissions remain.
                end_margin: match primitive {
                    0 | PAINT | GLASS | PLUME | LAMPS => 13_000.0..15_000.,
                    GEAR | PLATFORM | PISTONS => 1700.0..2200.,
                    _ => 710.0..960.,
                },
                ..default()
            },
        ));
        if matches!(primitive, GLASS | PLUME | LAMPS) {
            child.insert(NotShadowCaster);
        }
        if matches!(primitive, GEAR | PLATFORM | PISTONS | PLUME) {
            child.insert(Visibility::Hidden);
        }
        child.id()
    };
    for primitive in [0, PAINT, 2, 3, GLASS, LAMPS, 9, DOOR_FORE, DOOR_AFT] {
        part(primitive);
    }
    (
        ship,
        RemoteParts {
            legs: [part(GEAR), part(PLATFORM), part(PISTONS)],
            exhaust: part(PLUME),
            landed: false,
            thrust: 0.,
        },
    )
}

fn plume(transform: &mut Transform, power: f32) -> bool {
    let length = power.max(0.001);
    transform.scale.z = length;
    transform.translation.z = NOZZLE_Z * (1. - length);
    power > 0.012
}

impl Drive {
    fn approach(&mut self, target: &Target, dt: f32) {
        let rate = if self.thrust < target.throttle {
            8.
        } else {
            13.
        };
        self.thrust += (target.throttle - self.thrust) * (1. - (-dt * rate).exp());
        self.extension += (target.gear - self.extension).clamp(-dt * 1.25, dt * 1.25);
    }
}

#[derive(Component)]
pub(super) enum Spill {
    Drive,
    Lift,
    Cabin(f32, Color),
    Below(f32, Color),
    EngineRoom(bool),
    Console,
}

fn drives(variant: usize) -> &'static [(f32, f32)] {
    match variant {
        0 => &[(-10.18, -0.281), (10.18, -0.281)],
        1 => &[
            (-10.024, -0.619),
            (10.024, -0.619),
            (-17.01, -0.346),
            (17.01, -0.346),
        ],
        2 => &[(-10.261, -0.358), (10.261, -0.358), (0., -0.161)],
        _ => &[(-10.183, -0.437), (10.183, -0.437)],
    }
}

fn return_lift(old: f32, target: f32, supported: bool, dt: f32) -> f32 {
    if supported {
        target
    } else {
        old + (target - old).clamp(-0.52 * dt, 0.52 * dt)
    }
}

fn passage_opening(approach: f32, outer: f32) -> f32 {
    if outer < 1. {
        return 0.;
    }
    approach * approach * (3. - 2. * approach)
}

fn airlock_opening(request: f32, outer: f32) -> f32 {
    // Only an empty car returning to the deck can lag the selected height.
    // Keep the hatch shut until it docks. Riders retain the approach curve.
    if request > outer {
        return 0.;
    }
    let t = ((request - 0.8) / 0.2).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

#[test]
fn leaving_a_platform_never_snaps_the_empty_car_to_the_bridge() {
    let car = return_lift(0., 1., false, 1. / 60.);
    assert!((0.001..0.01).contains(&car));
    assert_eq!(return_lift(car, 0.5, true, 1. / 60.), 0.5);
}

#[test]
fn airlock_waits_for_empty_car_but_tracks_a_rider_on_final_approach() {
    let returning = return_lift(0.9, 1., false, 1. / 60.);
    assert_eq!(passage_opening(1., returning), 0.);
    assert_eq!(passage_opening(0.5, 1.), 0.5);
    assert_eq!(passage_opening(1., 1.), 1.);
    assert_eq!(airlock_opening(1., returning), 0.);
    assert_eq!(airlock_opening(1., 1.), 1.);
    assert_eq!(airlock_opening(0., 1.), 0.);
    assert_eq!(airlock_opening(0.35, 0.35), 0.);
    assert!((airlock_opening(0.9, 0.9) - 0.5).abs() < 1e-5);
}

pub(super) fn animate(
    mut previous: Local<Option<[f32; 2]>>,
    time: Res<Time>,
    flight: Res<Flight>,
    pass: Res<Passport>,
    exposure: Single<&Exposure, With<Camera3d>>,
    crew: Query<&super::formation::Aboard>,
    mut ships: Query<(&Target, &mut Drive)>,
    mut lights: Query<(&ChildOf, &Spill, &mut PointLight)>,
    mut fixed: Query<(&Spill, &mut Visibility), Without<Moving>>,
    mut parts: Query<(&ChildOf, &Moving, &mut Transform, &mut Visibility)>,
) {
    let (mut outer, mut inner, door, supported) =
        super::formation::shared_lifts(&pass, &flight, crew.iter());
    if (flight.crew.aboard() || !flight.crew.manifest.is_empty())
        && let Some([a, b]) = *previous
    {
        let dt = time.delta_secs().min(0.1);
        outer = return_lift(a, outer, supported[0] || flight.boarding.busy(), dt);
        inner = return_lift(b, inner, supported[1] || flight.boarding.busy(), dt);
    }
    *previous = Some([outer, inner]);
    let opening = if !pass.log.ground() {
        0.
    } else if flight.crew.lift_slot.is_some() && !supported[0] {
        passage_opening(door, outer)
    } else {
        airlock_opening(door, outer)
    };
    // EV100 follows distance to the Sun and sunset. Keep panel lighting at
    // a constant apparent level as the exterior camera adapts.
    let cabin_gain = (exposure.ev100 - 13.18).exp2();
    for (target, mut drive) in &mut ships {
        drive.approach(target, time.delta_secs());
        // A restored walker can already be on the pad on the first frame.
        if pass.log.ground() {
            drive.extension = 1.;
        }
    }
    // Zero intensity alone still leaves a light in the clustered-light lists.
    let inside = super::rooms::position(&pass.log).is_some() || flight.boarding.busy();
    for (source, mut visibility) in &mut fixed {
        if matches!(source, Spill::Below(..) | Spill::EngineRoom(_)) {
            visibility.set_if_neq(if inside {
                Visibility::Inherited
            } else {
                Visibility::Hidden
            });
        }
    }
    for (parent, source, mut light) in &mut lights {
        let Ok((target, drive)) = ships.get(parent.parent()) else {
            continue;
        };
        // Let exterior lamps stand out after dusk, while limiting the
        // eightfold increase in exposure to two stops of apparent gain.
        let exterior = (target.irradiance * cabin_gain).sqrt();
        let intensity = match source {
            Spill::Drive => {
                let boost = (drive.thrust - 1.).clamp(0., 1.);
                light.color = Color::srgb(0.39 + 0.34 * boost, 0.71 + 0.21 * boost, 1.0);
                (150_000. + 980_000. * drive.thrust) * exterior
            }
            Spill::Lift => 1_620_000. * drive.extension.powi(2) * exterior,
            Spill::Console => 940. * cabin_gain * flight.avionics.screen_gain(),
            Spill::Below(..) | Spill::EngineRoom(_) if !inside => 0.,
            Spill::EngineRoom(core) => {
                let flux = if *core {
                    let load = super::rooms::thrust(&pass.log, &flight);
                    210_000. * load * (1. + 0.038 * (pass.log.elapsed * 2.4).sin() as f32)
                } else if super::rooms::auxiliary(&pass.log, &flight) {
                    124_000.
                } else {
                    16_500.
                };
                flux * cabin_gain
            }
            Spill::Cabin(flux, day) | Spill::Below(flux, day) => {
                let night = flight.avionics.night;
                let tint = if night {
                    Color::srgb(1., 0.256, 0.092)
                } else {
                    *day
                };
                if light.color != tint {
                    light.color = tint;
                }
                let level = if !flight.avionics.lights {
                    0.022
                } else if night {
                    0.56
                } else {
                    1.
                };
                flux * cabin_gain * level
            }
        };
        if light.intensity != intensity {
            light.intensity = intensity;
        }
    }
    let compression = 0.048 * flight.feel.impact * (flight.feel.phase * 14.0).sin().abs();
    for (parent, part, mut transform, mut visibility) in &mut parts {
        let Ok((_, drive)) = ships.get(parent.parent()) else {
            continue;
        };
        let visible = match part {
            Moving::LandingGear => {
                // Compress into the ventral wells. The lower shoes meet the
                // surface at exactly -GROUND_CLEARANCE at full extension.
                let t = drive.extension;
                let t = t * t * (3. - 2. * t);
                transform.scale.y = (0.08 + 0.92 * t - compression).max(0.08);
                transform.translation.y = (1. - transform.scale.y) * -5.96;
                t > 0.001
            }
            Moving::Lift | Moving::Rails => {
                // Fold horizontally into the coaming only after reaching the
                // lock deck. The actuator anchor remains fixed at Y = -2.68.
                let fraction = ((drive.extension - 0.31) / 0.69).clamp(0., 1.);
                let travel = fraction * fraction * (3. - 2. * fraction) * (1. - outer);
                if matches!(part, Moving::Lift) {
                    transform.translation.y = (1. - travel) * (LOWER_DECK - PLATFORM_FLOOR);
                    transform.translation.x = -3.66 * (1. - drive.extension / 0.31).max(0.);
                    drive.extension > 0.001
                } else {
                    transform.scale.y = travel.max(0.001);
                    transform.translation.y = -2.68 * (1. - travel);
                    travel > 0.001
                }
            }
            Moving::Transfer(origin) => {
                transform.translation.y = origin + (UPPER_DECK - LOWER_DECK) * inner;
                true
            }
            Moving::Door(side) => {
                transform.translation.z = side * 1.285 * opening;
                true
            }
            Moving::Exhaust => {
                let flicker = 1.
                    + 0.035 * (time.elapsed_secs() * 39.).sin()
                    + 0.018 * (time.elapsed_secs() * 67.).cos();
                let flare = 1. + (drive.thrust - 0.85).max(0.) * 0.14;
                transform.scale.x = flare;
                transform.scale.y = flare;
                plume(&mut transform, drive.thrust * flicker)
            }
        };
        *visibility = if visible {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
    }
}

/// Prepare full mip pyramids for the shared panel textures once. glTF
/// references the same files across the fleet, including the PBR data maps.
pub(super) fn filter_livery(
    mut events: MessageReader<AssetEvent<Image>>,
    mut images: ResMut<Assets<Image>>,
    server: Res<AssetServer>,
) {
    for event in events.read() {
        let AssetEvent::Added { id } = *event else {
            continue;
        };
        let Some(path) = server.get_path(id) else {
            continue;
        };
        if !path.path().starts_with("voyage/ships") {
            continue;
        }
        let Some(mut image) = images.get_mut(id) else {
            continue;
        };
        let desc = &image.texture_descriptor;
        if desc.mip_level_count != 1
            || !image.data.as_deref().is_some_and(|data| {
                data.len() == image.width() as usize * image.height() as usize * 4
            })
        {
            continue;
        }
        let srgb = desc.format.is_srgb();
        let mut mip = super::planets::mips(std::mem::take(&mut *image), srgb, true);
        let desc = mip.sampler.get_or_init_descriptor();
        desc.address_mode_v = ImageAddressMode::Repeat;
        desc.anisotropy_clamp = 4;
        *image = mip;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn boarding_swaps_ready_parts_and_restores_the_same_airframe_and_drive() {
        use bevy::asset::AssetPlugin;
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<Mesh>()
            .init_asset::<StandardMaterial>()
            .init_asset::<Image>()
            .init_resource::<Flight>()
            .add_systems(
                Startup,
                |mut commands: Commands,
                 server: Res<AssetServer>,
                 mut meshes: ResMut<Assets<Mesh>>,
                 mut mats: ResMut<Assets<StandardMaterial>>| {
                    spawn(
                        &mut commands,
                        &mut meshes,
                        &mut mats,
                        &server,
                        0,
                        Color::WHITE,
                    );
                },
            )
            .add_systems(Update, refresh_hull);
        app.update();
        let ship = app
            .world_mut()
            .query_filtered::<Entity, With<Airframe>>()
            .single(app.world())
            .unwrap();
        let original = app.world().get::<Airframe>(ship).unwrap();
        let panels = original.parts;
        let coat = original.home.parts[PAINT].1.0.clone();
        app.world_mut().resource_mut::<Flight>().crew.livery = Some((0, [255; 3]));
        app.update();
        let unchanged = app.world().get::<Airframe>(ship).unwrap();
        assert!(unchanged.pending.is_none() && unchanged.visiting.is_none());
        assert_eq!(
            app.world()
                .get::<MeshMaterial3d<StandardMaterial>>(panels[PAINT])
                .unwrap()
                .0,
            coat
        );
        let destination = (1, [0, 180, 90]);
        app.world_mut().get_mut::<Drive>(ship).unwrap().thrust = 0.72;
        app.world_mut().resource_mut::<Flight>().crew.livery = Some(destination);
        app.update();
        // This headless scene has no glTF loader. The original meshes
        // must stay on screen while the new ones are still unavailable.
        assert_eq!(app.world().get::<Airframe>(ship).unwrap().visiting, None);
        let template = app
            .world()
            .resource::<AssetServer>()
            .add(Mesh::from(Cuboid::default()));
        {
            let mut airframe = app.world_mut().get_mut::<Airframe>(ship).unwrap();
            let (_, pending) = airframe.pending.as_mut().unwrap();
            for (mesh, _) in &mut pending.parts {
                mesh.0 = template.clone();
            }
        }
        for _ in 0..3 {
            app.update();
        }
        let away = app.world().get::<Airframe>(ship).unwrap();
        assert_eq!(away.visiting, Some(destination));
        assert_eq!(away.parts, panels);
        assert_eq!(away.engines.len(), drives(1).len());
        assert_ne!(
            app.world()
                .get::<MeshMaterial3d<StandardMaterial>>(panels[PAINT])
                .unwrap()
                .0,
            coat
        );
        app.world_mut().resource_mut::<Flight>().crew.livery = None;
        app.update();
        let home = app.world().get::<Airframe>(ship).unwrap();
        assert_eq!(home.engines.len(), drives(0).len());
        assert_eq!(app.world().get::<Drive>(ship).unwrap().thrust, 0.72);
        for (part, (mesh, material)) in panels.into_iter().zip(&home.home.parts) {
            assert_eq!(app.world().get::<Mesh3d>(part).unwrap().0, mesh.0);
            assert_eq!(
                app.world()
                    .get::<MeshMaterial3d<StandardMaterial>>(part)
                    .unwrap()
                    .0,
                material.0
            );
        }
    }

    #[test]
    fn exported_armour_uses_the_full_finish_map_and_tangent_frame() {
        // The importer multiplies both texture channels by the GLB factors.
        // A second set of artist defaults here flattens the entire fleet.
        for model in MODELS {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("assets")
                .join(model);
            let data = std::fs::read(path).unwrap();
            assert_eq!(&data[16..20], b"JSON");
            let len = u32::from_le_bytes(data[12..16].try_into().unwrap()) as usize;
            let doc: serde_json::Value = serde_json::from_slice(&data[20..20 + len]).unwrap();
            let uri = |slot: &serde_json::Value| {
                let texture = slot["index"].as_u64().unwrap() as usize;
                let image = doc["textures"][texture]["source"].as_u64().unwrap() as usize;
                &doc["images"][image]["uri"]
            };
            let parts = doc["meshes"][0]["primitives"].as_array().unwrap();
            assert_eq!(parts.len(), PRIMITIVES, "{model}");
            // The floor mesh is exported in its lowest pose. Both glTF
            // landing surfaces must agree with the walker's foot height.
            for (i, deck) in [(CAB, LOWER_DECK), (PLATFORM, PLATFORM_FLOOR)] {
                let index = parts[i]["attributes"]["POSITION"].as_u64().unwrap() as usize;
                let positions = &doc["accessors"][index];
                let view = positions["bufferView"].as_u64().unwrap() as usize;
                let stream = &doc["bufferViews"][view];
                let start = 28 + len + stream["byteOffset"].as_u64().unwrap() as usize;
                let bytes = stream["byteLength"].as_u64().unwrap() as usize;
                let (vertices, trailing) = data[start..start + bytes].as_chunks::<12>();
                assert!(trailing.is_empty());
                let floor = vertices
                    .iter()
                    .map(|v| f32::from_le_bytes(v[4..8].try_into().unwrap()))
                    .filter(|y| (y - deck).abs() <= 0.016)
                    .count();
                assert!(floor >= 8, "{model} primitive {i} has no landing surface");
            }
            for i in [0, PAINT, GEAR, PLATFORM, CAB, DOOR_FORE, DOOR_AFT] {
                let part = &doc["meshes"][0]["primitives"][i];
                assert_eq!(part["material"], i, "{model}");
                assert!(part["attributes"]["TANGENT"].is_number(), "{model}");
                let material = &doc["materials"][i];
                let pbr = &material["pbrMetallicRoughness"];
                assert_eq!(uri(&pbr["metallicRoughnessTexture"]), "coating.png");
                assert_eq!(uri(&material["occlusionTexture"]), "coating.png");
                assert_eq!(uri(&material["normalTexture"]), "thermal.png");
                assert_eq!(pbr["roughnessFactor"], 1.0, "{model}");
                if i != PAINT {
                    assert_eq!(pbr["metallicFactor"], 1.0, "{model}");
                }
            }
        }
    }

    #[test]
    fn spool_and_gear_are_independent_of_frame_rate() {
        let step = |frames: i32| {
            let mut drive = Drive::default();
            let target = Target {
                throttle: 2.,
                gear: 1.,
                irradiance: 1.,
            };
            for _ in 0..frames {
                drive.approach(&target, 1. / frames as f32);
            }
            drive
        };
        let low = step(30);
        let high = step(144);
        assert!((low.thrust - high.thrust).abs() < 0.0001);
        assert_eq!(low.extension, 1.);
        assert_eq!(high.extension, 1.);
    }
}
