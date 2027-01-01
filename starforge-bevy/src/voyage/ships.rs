//! Full-scale orbital craft. Each GLB contains one indexed mesh, batched by
//! finish and moving assembly. See tools/voyage_ships.py for the primitive order.
mod actuator;
pub(super) mod cabin;
mod gear;
mod model;
use model::Model;
mod wear;
use super::{Flight, Passport};
use bevy::{
    camera::Exposure,
    gltf::GltfAssetLabel,
    image::{ImageAddressMode, ImageLoaderSettings, ImageSampler},
    light::NotShadowCaster,
    mesh::morph::MeshMorphWeights,
    prelude::*,
};

/// Local metres. The pilot looks along -Z, with +Y up.
pub(super) const COCKPIT: Vec3 = Vec3::new(0., 5.65, -19.02);
pub(super) const GROUND_CLEARANCE: f32 = 10.4;
pub(super) const LENGTH: f32 = 78.;
/// Walkable ground just outboard of the starboard transfer lift.
pub(super) const AIRLOCK: Vec3 = Vec3::new(13.2, -GROUND_CLEARANCE, -12.);

pub(super) const MODELS: [&str; 4] = [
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
const UPHOLSTERY: usize = 16;
const LINER: usize = 17;
const FLOOR: usize = 18;
const CABIN_METAL: usize = 19;
const CABIN_CARBON: usize = 20;
const CABIN_INDICATORS: usize = 21;
const PRIMITIVES: usize = CABIN_INDICATORS + 1;
// Shared by the squad renderer and the full-size flight budget check.
pub(super) const SHELL: [usize; 9] = [0, PAINT, 2, 3, GLASS, LAMPS, 9, DOOR_FORE, DOOR_AFT];

fn distant(model: &str) -> String {
    model.replace("ships/", "ships/distant/")
}

fn material_slot(part: usize) -> usize {
    match part {
        CABIN_METAL => 2,
        CABIN_CARBON => 3,
        CABIN_INDICATORS => LAMPS,
        _ => part,
    }
}

pub(super) const LOWER_DECK: f32 = -2.67;
pub(super) const UPPER_DECK: f32 = 4.7;
pub(super) const PLATFORM_FLOOR: f32 = -10.23;
const NOZZLE_Z: f32 = 38.94;
const INJECTOR_Z: f32 = 37.245;
const JET_LENGTH: f32 = 10.4;

#[derive(Component, Clone, Copy, Default)]
pub(super) struct Target {
    throttle: f32,
    gear: f32,
    irradiance: f32,
    pub(super) cabin_hidden: bool,
}

#[derive(Component, Default)]
pub(super) struct Drive {
    pub(super) thrust: f32,
    pub(super) extension: f32,
}

#[derive(Component)]
pub(super) enum Moving {
    Interior,
    LandingGear,
    Exhaust,
    Lift,
    Rails,
    Transfer(f32),
    Door(f32),
}

// Use the actual camera after bank and terrain clearance, not the requested
// boom angle. Keep the cabin until the eye is inside a narrow 16° aft cone,
// far from lines of sight through the observation tunnel and bridge glazing.
pub(super) fn cabin_occluded(f: &Flight, log: &super::Journal, eye: Vec3) -> bool {
    !f.cockpit
        && !f.inspecting
        && !log.ground()
        && log.walker.is_none()
        && !f.boarding.busy()
        && eye.z > LENGTH * 0.65
        && eye.xy().length_squared() < (0.28 * eye.z).powi(2)
}

/// Commands are deferred so the host can set the controls on the spawn frame.
pub(super) fn set_thrust(
    commands: &mut Commands,
    ship: Entity,
    throttle: f32,
    gear: f32,
    irradiance: f32,
    cabin_hidden: bool,
) {
    commands.entity(ship).insert(Target {
        throttle: throttle.clamp(0., 2.),
        gear: gear.clamp(0., 1.),
        irradiance,
        cabin_hidden,
    });
}

// These handles may be requested before the GLB importer sees its image
// URIs. Match its linear, repeating sampler from the first request.
fn image(
    server: &AssetServer,
    file: impl Into<bevy::asset::AssetPath<'static>>,
    srgb: bool,
) -> Handle<Image> {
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

// The compact mesh has vertex paint but no UVs. Use the mean linear
// panel response under the four ships' marking triangles at mips 6–8.
// Keep the same oxide primer and protective varnish through the handover.
fn fleet_paint(tint: Color, compact: bool) -> StandardMaterial {
    let tone = tint.to_linear();
    let filter = if compact {
        Vec3::new(0.55, 0.55, 0.515)
    } else {
        Vec3::ONE
    };
    StandardMaterial {
        base_color: Color::linear_rgb(
            (0.235 + 0.41 * tone.red) * filter.x,
            (0.042 + 0.33 * tone.green) * filter.y,
            (0.031 + 0.34 * tone.blue) * filter.z,
        ),
        metallic: if compact { 0.35 * 0.34 } else { 0.35 },
        reflectance: 0.46,
        perceptual_roughness: if compact { 0.51 } else { 1. },
        clearcoat: 0.38,
        clearcoat_perceptual_roughness: 0.23,
        ..default()
    }
}

fn livery(
    materials: &mut Assets<StandardMaterial>,
    server: &AssetServer,
    tint: Color,
) -> Handle<StandardMaterial> {
    let orm = image(server, "voyage/ships/coating.png", false);
    materials.add(StandardMaterial {
        base_color_texture: Some(image(server, "voyage/ships/panels.png", true)),
        metallic_roughness_texture: Some(orm.clone()),
        occlusion_texture: Some(orm),
        normal_map_texture: Some(image(server, "voyage/ships/thermal.png", false)),
        ..fleet_paint(tint, false)
    })
}

/// The forward-facing shell already has the heater tint and solar gradient
/// in its vertices. Use two reflection lobes on the same face to avoid
/// sorting multiple transparent sheets or shading the pilot's view.
fn pressure_glass(alpha_mode: AlphaMode) -> StandardMaterial {
    StandardMaterial {
        // A remote ship has no cabin behind its window. Keep its backing
        // dark through the transition between the two squad meshes.
        base_color: if alpha_mode == AlphaMode::Opaque {
            Color::linear_rgb(0.026, 0.047, 0.064)
        } else {
            Color::linear_rgba(0.082, 0.128, 0.161, 0.94)
        },
        alpha_mode,
        metallic: 0.,
        // The laminate reflects about 3% head-on (0.16 * 0.43²), the
        // smoother outer film contributes another 1.3% before attenuation.
        reflectance: 0.43,
        perceptual_roughness: 0.16,
        clearcoat: 0.32,
        clearcoat_perceptual_roughness: 0.092,
        ..default()
    }
}

// Only the full mesh has aperture UVs. A distant vessel must never
// sample the coating at (0, 0), which is deliberately black ceramic.
fn glazing(server: &AssetServer, mode: AlphaMode, full: bool) -> StandardMaterial {
    let mut glass = pressure_glass(mode);
    if full {
        glass.base_color_texture = Some(image(server, "voyage/ships/laminate.png", true));
    } else {
        // Area-weighted linear response of the exterior glazing at the
        // handover (~0.8 m/pixel with foreshortening). Include the tint
        // vertices and clipped corners, rather than averaging a UV square.
        let base = glass.base_color.to_linear();
        glass.base_color = Color::linear_rgba(
            base.red * 0.369,
            base.green * 0.497,
            base.blue * 0.529,
            base.alpha,
        );
    }
    glass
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
    model: Model,
    parts: [(Mesh3d, MeshMaterial3d<StandardMaterial>); PRIMITIVES],
}

impl Skin {
    fn bind(&mut self, server: &AssetServer) {
        if let Some(parts) = self.model.resolve(server, true, 0..PRIMITIVES) {
            for ((mesh, material), (source, finish)) in self.parts.iter_mut().zip(parts) {
                *mesh = source;
                if let Some(finish) = finish {
                    *material = finish;
                }
            }
        }
    }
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
        // Reserve the entities immediately. A default mesh is not a loaded
        // asset, so the arrival gate stays closed until bind() can publish
        // all 22 parts together, including the landing gear.
        let material = match primitive {
            PAINT => paint.clone(),
            SCREENS => displays.clone(),
            PLUME => plasma.clone(),
            LAMPS | CABIN_INDICATORS => lamps.clone(),
            CABIN_LIGHTS => overhead.clone(),
            _ => default(),
        };
        (Mesh3d::default(), MeshMaterial3d(material))
    });
    let mut skin = Skin {
        variant,
        model: Model::load(server, path),
        parts,
    };
    skin.bind(server);
    skin
}

// Align the pools of reflected light on the vanes with each engine bank.
fn engine_lights(commands: &mut Commands, ship: Entity, variant: usize) -> Vec<Entity> {
    drives(variant)
        .iter()
        .map(|&(x, y, mount)| {
            let scale = mount / 3.;
            let (color, radius, _) = drive_spill(mount, 0.);
            commands
                .spawn((
                    ChildOf(ship),
                    Spill::Drive(mount),
                    PointLight {
                        color,
                        range: 11. * scale,
                        radius,
                        intensity: 0.,
                        ..default()
                    },
                    Transform::from_xyz(x, y, NOZZLE_Z + 0.74 * scale),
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
    visiting: Option<(Livery, Skin)>,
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
        let current = frame.visiting.as_ref().map(|(key, _)| *key);
        let previous = current.map_or(frame.home.variant, |(variant, _)| variant);
        let was_bound = frame
            .visiting
            .as_ref()
            .map_or(frame.home.model.bound, |(_, skin)| skin.model.bound);
        if current == target && frame.pending.is_none() && was_bound && frame.home.model.bound {
            continue;
        }
        // An unfinished visit must not block initial loading or hot reload
        // of the hull still on screen.
        frame.home.bind(&server);
        if let Some((_, skin)) = &mut frame.visiting {
            skin.bind(&server);
        }
        let swap = if target == current {
            frame.pending = None;
            false
        } else if let Some(key @ (variant, [r, g, b])) = target {
            if frame.pending.as_ref().is_none_or(|(id, _)| *id != key) {
                frame.pending = Some((
                    key,
                    skin(&mut materials, &server, variant, Color::srgb_u8(r, g, b)),
                ));
            }
            frame.pending.as_mut().is_some_and(|(_, skin)| {
                skin.bind(&server);
                skin.model.bound
            })
        } else {
            frame.pending = None;
            frame.home.model.bound
        };
        if swap {
            frame.visiting = frame.pending.take();
        } else if was_bound {
            continue;
        }
        let new = frame
            .visiting
            .as_ref()
            .map_or(&frame.home, |(_, skin)| skin);
        if !new.model.bound {
            continue;
        }
        let variant = new.variant;
        if was_bound && previous == variant {
            commands
                .entity(frame.parts[PAINT])
                .insert(new.parts[PAINT].1.clone());
        } else {
            for (index, (&entity, part)) in frame.parts.iter().zip(&new.parts).enumerate() {
                let mut panel = commands.entity(entity);
                panel
                    .insert(part.0.clone())
                    .remove::<bevy::camera::primitives::Aabb>();
                // All variants use the same pressure-cabin finishes. Keep
                // their live switch state and never bind two material types.
                if !cabin::extended(index) {
                    panel.insert(part.1.clone());
                }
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
    }
}

pub(super) fn spawn(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    cabins: &mut Assets<cabin::Cabin>,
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
                if let Some(finish) = cabin::finish(primitive, server) {
                    let mut panel =
                        children.spawn((part.0.clone(), MeshMaterial3d(cabins.add(finish))));
                    // The cockpit and the outboard faces share one glass
                    // batch. Leave that batch visible even at rear cruise.
                    if primitive == GLASS {
                        panel.insert(NotShadowCaster);
                    } else {
                        panel.insert(Moving::Interior);
                    }
                    parts[primitive] = panel.id();
                    continue;
                }
                let mut child = children.spawn(part.clone());
                parts[primitive] = child.id();
                if matches!(
                    primitive,
                    PLUME | LAMPS | SCREENS | CABIN_LIGHTS | CABIN_INDICATORS
                ) {
                    child.insert(NotShadowCaster);
                }
                match primitive {
                    CABIN_LIGHTS => {
                        child.insert((super::lighting::Overhead, Moving::Interior));
                    }
                    SCREENS | CABIN_INDICATORS => {
                        child.insert(Moving::Interior);
                    }
                    GEAR => {
                        child.insert((
                            Moving::LandingGear,
                            Suspension::default(),
                            Visibility::Hidden,
                        ));
                    }
                    PLATFORM => {
                        child.insert(Moving::Lift);
                    }
                    PISTONS => {
                        child.insert((Moving::Rails, Suspension::default(), Visibility::Hidden));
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

mod remote;
pub(super) use remote::{RemoteParts, View as RemoteView, install as install_remote, remote};

fn plume(transform: &mut Transform, power: f32) -> bool {
    // Every nozzle shares this mesh. Widening it about the ship centre
    // would move the freighter's outer jets metres off their apertures.
    // Account for the recessed feed so that only the visible length aft
    // of the nozzle scales with thrust, even while the drive spins down.
    let feed = NOZZLE_Z - INJECTOR_Z;
    let length = (feed + JET_LENGTH * power) / (feed + JET_LENGTH);
    transform.scale = Vec3::new(1., 1., length);
    transform.translation.z = INJECTOR_Z * (1. - length);
    power > 0.012
}

// The landing struts and the elevator rams each use one private mesh,
// preserving the shared GLB for other ships and future deployments.
#[derive(Component, Default)]
pub(super) struct Suspension {
    fitted: Option<(Handle<Mesh>, AssetId<Mesh>, super::Position)>,
}

fn terrain_support(flight: &Flight, pass: &Passport) -> bool {
    pass.log.ground() || super::scene::vertical_approach(flight)
}

pub(super) fn fit_gear(
    mut commands: Commands,
    flight: Res<Flight>,
    pass: Res<Passport>,
    mut assets: ResMut<Assets<Mesh>>,
    mut gear: Query<(Entity, &Moving, &mut Mesh3d, &mut Suspension)>,
) {
    // A squad rendezvous can restart arrival on an already fitted ship.
    // Restore server-owned handles while the cover checks readiness.
    let loading = flight
        .arrival
        .as_ref()
        .is_some_and(|a| a.submitted.is_none());
    // A vertical course keeps a fixed geographic footprint, so the gear
    // deploys already adjusted, without a visible swap at touchdown.
    let deployed = terrain_support(&flight, &pass);
    for (entity, moving, mut mesh, mut suspension) in &mut gear {
        let rails = matches!(moving, Moving::Rails);
        let target = pass.log.ship;
        if let Some((original, fitted, pose)) = &suspension.fitted {
            if *fitted == mesh.0.id() {
                if !loading
                    && (rails
                        || (deployed
                            && pose.body == target.body
                            && pose.up == target.up
                            && pose.east == target.east
                            && pose.yaw == target.yaw))
                {
                    continue;
                }
                mesh.0 = original.clone();
                commands
                    .entity(entity)
                    .remove::<bevy::camera::primitives::Aabb>();
            }
            commands.entity(entity).remove::<MeshMorphWeights>();
            suspension.fitted = None;
        }
        if loading || !(rails || deployed) {
            continue;
        }
        let feet = if rails {
            [0.; 6]
        } else {
            super::terrain::footing(target)
        };
        // Even level gravel needs suspension travel. A fitted mesh
        // keeps its own response and leaves the shared GLB untouched.
        let Some(mut local) = assets.get(&mesh.0).cloned() else {
            continue;
        };
        let fitted = if rails {
            actuator::fit(&mut local)
        } else {
            gear::fit(&mut local, feet, super::terrain::support_loads(target))
        };
        if !fitted {
            continue;
        }
        let fitted = assets.add(local);
        suspension.fitted = Some((mesh.0.clone(), fitted.id(), target));
        mesh.0 = fitted;
        commands
            .entity(entity)
            .insert(MeshMorphWeights::Value { weights: vec![0.] })
            .remove::<bevy::camera::primitives::Aabb>();
    }
}

fn landing_gear(transform: &mut Transform, extension: f32, compression: f32) -> bool {
    gear::deploy(transform, extension, compression, None)
}

#[cfg(test)]
fn lift(transform: &mut Transform, extension: f32, outer: f32, platform: bool) -> bool {
    shifted_lift(transform, extension, outer, platform, 0.)
}

fn shifted_lift(
    transform: &mut Transform,
    extension: f32,
    outer: f32,
    platform: bool,
    shift: f32,
) -> bool {
    // Fold horizontally into the coaming only after reaching the
    // lock deck. The actuator anchor remains fixed at Y = -2.68.
    let fraction = ((extension - 0.31) / 0.69).clamp(0., 1.);
    let travel = fraction * fraction * (3. - 2. * fraction) * (1. - outer);
    // At the upper stop both destinations share the lock deck. Apply
    // terrain relief only in proportion to the remaining vertical stroke.
    let offset = (1. - travel) * (LOWER_DECK - PLATFORM_FLOOR) + travel * shift;
    if platform {
        transform.translation.y = offset;
        // Brake before the vertical ram engages. The two axes never
        // move together and both stop at the transfer point.
        let slide = (extension / 0.31).clamp(0., 1.);
        transform.translation.x = -3.66 * (1. - slide * slide * (3. - 2. * slide));
        extension > 0.001
    } else {
        actuator::position(transform, offset)
    }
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
    Drive(f32),
    Lift,
    Cabin(f32, Color),
    Below(f32, Color),
    EngineRoom(bool),
    Console,
}

// (X, Y, mount radius) in metres. The outer pair on the Dispatcher
// has a smaller aperture than the two inboard units.
fn drives(variant: usize) -> &'static [(f32, f32, f32)] {
    match variant {
        0 => &[(-10.18, -0.281, 3.026), (10.18, -0.281, 3.026)],
        1 => &[
            (-10.024, -0.619, 2.62),
            (10.024, -0.619, 2.62),
            (-17.01, -0.346, 2.359),
            (17.01, -0.346, 2.359),
        ],
        2 => &[
            (-10.261, -0.358, 2.688),
            (10.261, -0.358, 2.688),
            (0., -0.161, 3.166),
        ],
        _ => &[(-10.183, -0.437, 3.01), (10.183, -0.437, 3.01)],
    }
}

fn drive_spill(mount: f32, power: f32) -> (Color, f32, f32) {
    // Integrating voyage_drive._injectors across the slit with the lamp
    // multiplier gives (0.194, 0.546, 1) in linear RGB. At high flow the
    // white-hot centre contributes an increasing share of the spill.
    let core = 0.25 * power * power;
    let tint = Color::linear_rgb(0.194 + 0.423 * core, 0.546 + 0.296 * core, 1.);
    // Equal-area disk for the oval luminous fan at the lip, widening
    // towards the first shock cell. Equal surface radiance requires flux
    // proportional to aperture area. Keep the 3 m reference engine's flux.
    let radius = mount * (0.919 * (0.103 + 0.05 * power)).sqrt();
    let flux = (150_000. + 980_000. * power) * (mount / 3.).powi(2);
    (tint, radius, flux)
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
    mut parts: Query<(
        &ChildOf,
        &Moving,
        &mut Transform,
        &mut Visibility,
        Option<&mut MeshMorphWeights>,
    )>,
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
        flight.boarding.eva_opening()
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
    // During EVA the stored walker still stands by the airlock. Keep
    // the lock lit without submitting the fourteen hidden lower-deck lights.
    let inside = flight.boarding.eva_position().is_none()
        && (super::rooms::position(&pass.log).is_some() || flight.boarding.busy());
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
            Spill::Drive(mount) => {
                let (color, radius, flux) = drive_spill(*mount, drive.thrust);
                if light.color != color || light.radius != radius {
                    light.color = color;
                    light.radius = radius;
                }
                flux * exterior
            }
            // Keep the two warm work lamps on during EVA, even in shadow.
            Spill::Lift if flight.boarding.eva_position().is_some() => 325_000. * cabin_gain,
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
                // A stored night preference must not tint emergency power.
                let night = flight.avionics.lights && flight.avionics.night;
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
    let shift = if terrain_support(&flight, &pass) {
        super::terrain::lift_shift(pass.log.ship)
    } else {
        0.
    };
    let compression = flight.feel.compression();
    for (parent, part, mut transform, mut visibility, mut morph) in &mut parts {
        let Ok((target, drive)) = ships.get(parent.parent()) else {
            continue;
        };
        let visible = match part {
            Moving::Interior => !target.cabin_hidden,
            Moving::LandingGear => gear::deploy(
                &mut transform,
                drive.extension,
                compression,
                morph.as_deref_mut(),
            ),
            Moving::Lift => shifted_lift(&mut transform, drive.extension, outer, true, shift),
            Moving::Rails => {
                let visible = shifted_lift(&mut transform, drive.extension, outer, false, shift);
                if let Some(MeshMorphWeights::Value { weights }) = morph.as_deref_mut() {
                    let value = actuator::weight(transform.scale.y);
                    if weights[0] != value {
                        weights[0] = value;
                    }
                }
                visible
            }
            Moving::Transfer(origin) => {
                transform.translation.y = origin + (UPPER_DECK - LOWER_DECK) * inner;
                !target.cabin_hidden
            }
            Moving::Door(side) => {
                transform.translation.z = side * 1.285 * opening;
                true
            }
            Moving::Exhaust => {
                let flicker = 1.
                    + 0.035 * (time.elapsed_secs() * 39.).sin()
                    + 0.018 * (time.elapsed_secs() * 67.).cos();
                plume(&mut transform, drive.thrust * flicker)
            }
        };
        visibility.set_if_neq(if visible {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        });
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
        let (AssetEvent::Added { id } | AssetEvent::Modified { id }) = *event else {
            continue;
        };
        let Some(path) = server.get_path(id) else {
            continue;
        };
        if !path.path().starts_with("voyage/ships") {
            continue;
        }
        // A hot reload replaces the raw pixels. Check without mutating the
        // asset first so our own Modified event cannot schedule another pass.
        if !images.get(id).is_some_and(wear::needs_filter) {
            continue;
        }
        let Some(mut image) = images.get_mut(id) else {
            continue;
        };
        let name = path
            .path()
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        let pixels = std::mem::take(&mut *image);
        *image = wear::filtered(pixels, name);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn passengers_keep_the_same_support_as_the_captain_during_both_vertical_legs() {
        use crate::voyage::{Mode, Position, crew, scene, squad, terrain};
        let mut pass = Passport::preview("earth", false);
        let mut flight = Flight::default();
        let mut ship = Position::anchor(4);
        ship.pitch = 0.;
        ship.altitude = terrain::height(ship.body, ship.up) + f64::from(GROUND_CLEARANCE);
        let pose = squad::Pose {
            ship,
            walker: None,
            landed: false,
            variant: 0,
            paint: [120, 170, 220],
            trim: [32, 64, 96],
            bank: 0.,
            utc: 1_767_225_600.,
            velocity: bevy::math::DVec3::ZERO,
            capture_nav: None,
            clock: 0,
            thrust: 0.,
        };
        crew::join(&mut pass, &mut flight, 7, &pose, 0);
        assert!(flight.crew.aboard() && flight.course.is_none() && !pass.log.ground());
        let parked = scene::hull_rotation(ship, Mode::Landed, &flight);
        assert!((parked * Vec3::Y).y < 0.999);
        for transit in [0, 1, 2, 3, 0] {
            flight.crew.transit = transit;
            let vertical = matches!(transit, 2 | 3);
            assert_eq!(terrain_support(&flight, &pass), vertical);
            assert_eq!(
                scene::landing_site(&pass.log, Some(&flight)).is_some(),
                vertical
            );
            let hull = scene::hull_rotation(ship, Mode::Flight, &flight);
            assert_eq!(hull.angle_between(parked) < 0.001, vertical);
        }
        pass.log.mode = Mode::Walk;
        assert!(terrain_support(&flight, &pass));
    }

    #[test]
    fn nozzle_flux_tracks_aperture_area_and_boost() {
        for variant in 0..MODELS.len() {
            for &(_, _, mount) in drives(variant) {
                let mut previous = (0., 0., 0.);
                for step in 0..=20 {
                    let power = step as f32 * 0.1;
                    let (color, radius, flux) = drive_spill(mount, power);
                    let red = color.to_linear().red;
                    assert!(red > previous.0 && radius > previous.1 && flux > previous.2);
                    let reference = drive_spill(3., power).2;
                    assert!((flux / reference - mount.powi(2) / 9.).abs() < 1e-5);
                    previous = (red, radius, flux);
                }
            }
        }
    }

    #[test]
    fn pressure_windows_keep_a_clear_interior_and_a_dielectric_outer_film() {
        for mode in [AlphaMode::Blend, AlphaMode::Opaque] {
            let glass = pressure_glass(mode);
            assert_eq!(glass.alpha_mode, mode);
            assert!(glass.cull_mode.is_some() && !glass.double_sided);
            assert_eq!(glass.metallic, 0.);
            assert!(glass.clearcoat_perceptual_roughness < glass.perceptual_roughness);
            let normal_incidence = 0.16 * glass.reflectance.powi(2) + 0.04 * glass.clearcoat;
            assert!((0.04..0.055).contains(&normal_incidence));
        }
    }

    pub(super) fn glb(path: &str) -> (serde_json::Value, Vec<u8>, usize) {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("assets")
            .join(path);
        let data = std::fs::read(path).unwrap();
        assert_eq!(&data[16..20], b"JSON");
        let len = u32::from_le_bytes(data[12..16].try_into().unwrap()) as usize;
        (
            serde_json::from_slice(&data[20..20 + len]).unwrap(),
            data,
            28 + len,
        )
    }

    #[test]
    fn distant_squadmates_retain_the_wings_and_cost_less_than_half_a_shell() {
        for path in MODELS {
            let full = glb(path).0;
            let proxy = glb(&distant(path)).0;
            let primitives = proxy["meshes"][0]["primitives"].as_array().unwrap();
            assert_eq!(primitives.len(), 11);
            assert!(proxy["textures"].is_null());
            let count = |doc: &serde_json::Value, i: usize| {
                let index = doc["meshes"][0]["primitives"][i]["indices"]
                    .as_u64()
                    .unwrap() as usize;
                doc["accessors"][index]["count"].as_u64().unwrap() / 3
            };
            let old = count(&full, 0) + count(&full, LAMPS);
            let reduced = count(&proxy, 0) + count(&proxy, 1);
            assert!(count(&proxy, 1) > 0);
            let silhouette = count(&proxy, 2) + count(&proxy, 3);
            assert!(silhouette > 0 && silhouette * 2 < reduced);
            assert!(count(&proxy, 7) < count(&full, GEAR) / 5);
            // Either a single locked assembly or three independently
            // moving pieces. They must describe the same geometry.
            assert_eq!(
                count(&proxy, 7),
                count(&proxy, 8) + count(&proxy, 9) + count(&proxy, 10)
            );
            for channel in ["POSITION", "NORMAL", "COLOR_0"] {
                let view = |part: usize| {
                    let index = primitives[part]["attributes"][channel].as_u64().unwrap();
                    let slot = proxy["accessors"][index as usize]["bufferView"]
                        .as_u64()
                        .unwrap();
                    let data = &proxy["bufferViews"][slot as usize];
                    let start = data["byteOffset"].as_u64().unwrap();
                    let end = start + data["byteLength"].as_u64().unwrap();
                    start..end
                };
                let parked = view(7);
                let mut offset = parked.start;
                for piece in 8..=10 {
                    let range = view(piece);
                    assert_eq!(range.start, offset);
                    offset = range.end;
                }
                assert_eq!(offset, parked.end);
            }
            for (i, part) in [PAINT, GLASS, PLUME].into_iter().enumerate() {
                assert_eq!(count(&proxy, i + 4), count(&full, part));
            }
            assert!(reduced * 2 < old, "{path} {reduced}/{old}");
            for part in primitives {
                for attr in ["POSITION", "NORMAL", "COLOR_0"] {
                    assert!(part["attributes"][attr].is_number());
                }
                let index = part["indices"].as_u64().unwrap() as usize;
                assert_eq!(proxy["accessors"][index]["componentType"], 5123);
            }
            let extent = |doc: &serde_json::Value, end: &str, axis: usize| {
                let i = doc["meshes"][0]["primitives"][0]["attributes"]["POSITION"]
                    .as_u64()
                    .unwrap() as usize;
                doc["accessors"][i][end][axis].as_f64().unwrap()
            };
            for end in ["min", "max"] {
                for axis in [0, 2] {
                    assert!(
                        (extent(&proxy, end, axis) - extent(&full, end, axis)).abs() < 0.5,
                        "{path} {end}/{axis}"
                    );
                }
            }
        }
    }
    #[test]
    fn only_cull_in_the_closed_rear_flight_view() {
        let mut f = Flight::default();
        let mut log = super::super::Journal::new(0);
        let aft = Vec3::new(0., 22., 90.);
        assert!(cabin_occluded(&f, &log, aft));
        assert!(!cabin_occluded(&f, &log, Vec3::new(-33., 22., 90.)));
        assert!(!cabin_occluded(&f, &log, Vec3::new(0., 37., 90.)));
        f.cockpit = true;
        assert!(!cabin_occluded(&f, &log, aft));
        f.cockpit = false;
        f.inspecting = true;
        assert!(!cabin_occluded(&f, &log, aft));
        f.inspecting = false;
        // Leaving the helm in orbit does not change Mode::Flight.
        log.walker = Some(log.ship);
        assert!(!cabin_occluded(&f, &log, aft));
        log.walker = None;
        log.mode = super::super::Mode::Walk;
        assert!(!cabin_occluded(&f, &log, aft));
    }

    #[test]
    fn boarding_swaps_ready_parts_and_restores_the_same_airframe_and_drive() {
        use bevy::asset::AssetPlugin;
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<Mesh>()
            .init_asset::<bevy::gltf::Gltf>()
            .init_asset::<StandardMaterial>()
            .init_asset::<cabin::Cabin>()
            .init_asset::<Image>()
            .init_resource::<Flight>()
            .add_systems(
                Startup,
                |mut commands: Commands,
                 server: Res<AssetServer>,
                 mut meshes: ResMut<Assets<Mesh>>,
                 mut cabins: ResMut<Assets<cabin::Cabin>>,
                 mut mats: ResMut<Assets<StandardMaterial>>| {
                    spawn(
                        &mut commands,
                        &mut meshes,
                        &mut mats,
                        &mut cabins,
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
        let check_finishes = |app: &App| {
            std::iter::once(GLASS)
                .chain(UPHOLSTERY..=CABIN_CARBON)
                .map(|i| {
                    let e = panels[i];
                    assert!(
                        app.world()
                            .get::<MeshMaterial3d<StandardMaterial>>(e)
                            .is_none()
                    );
                    app.world()
                        .get::<MeshMaterial3d<cabin::Cabin>>(e)
                        .unwrap()
                        .0
                        .id()
                })
                .collect::<Vec<_>>()
        };
        let finishes = check_finishes(&app);
        let glass = app
            .world()
            .resource::<Assets<cabin::Cabin>>()
            .get(finishes[0])
            .unwrap();
        assert_eq!(glass.base.alpha_mode, AlphaMode::Blend);
        assert!(glass.base.base_color_texture.is_some());
        assert!(app.world().get::<Moving>(panels[GLASS]).is_none());
        assert!(app.world().get::<NotShadowCaster>(panels[GLASS]).is_some());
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
        assert!(
            app.world()
                .get::<Airframe>(ship)
                .unwrap()
                .visiting
                .is_none()
        );
        let template = app
            .world()
            .resource::<AssetServer>()
            .add(Mesh::from(Cuboid::default()));
        {
            let mut airframe = app.world_mut().get_mut::<Airframe>(ship).unwrap();
            // Simulate completion of the two root imports without a glTF
            // plugin. Both sets of handles remain resident across the visit.
            airframe.home.model.bound = true;
            let (_, pending) = airframe.pending.as_mut().unwrap();
            pending.model.bound = true;
            for (mesh, _) in &mut pending.parts {
                mesh.0 = template.clone();
            }
        }
        for _ in 0..3 {
            app.update();
        }
        let away = app.world().get::<Airframe>(ship).unwrap();
        assert_eq!(
            away.visiting.as_ref().map(|(key, _)| *key),
            Some(destination)
        );
        assert_eq!(away.parts, panels);
        assert_eq!(check_finishes(&app), finishes);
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
        assert_eq!(check_finishes(&app), finishes);
        for (i, (part, (mesh, material))) in panels.into_iter().zip(&home.home.parts).enumerate() {
            assert_eq!(app.world().get::<Mesh3d>(part).unwrap().0, mesh.0);
            if cabin::extended(i) {
                continue;
            }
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
        for (variant, model) in MODELS.into_iter().enumerate() {
            let (doc, data, offset) = glb(model);
            let uri = |slot: &serde_json::Value| {
                let texture = slot["index"].as_u64().unwrap() as usize;
                let image = doc["textures"][texture]["source"].as_u64().unwrap() as usize;
                &doc["images"][image]["uri"]
            };
            let parts = doc["meshes"][0]["primitives"].as_array().unwrap();
            assert_eq!(parts.len(), PRIMITIVES, "{model}");
            for (i, part) in parts.iter().enumerate() {
                assert_eq!(part["material"], material_slot(i), "{model} primitive {i}");
            }
            let triangles = |i: usize| {
                let index = parts[i]["indices"].as_u64().unwrap() as usize;
                doc["accessors"][index]["count"].as_u64().unwrap() / 3
            };
            let cruise = SHELL.into_iter().map(triangles).sum::<u64>() + triangles(PLUME);
            assert!(cruise <= 108_000, "{model}: {cruise} cruise triangles");
            let far = [0, PAINT, GLASS, LAMPS, PLUME]
                .into_iter()
                .map(triangles)
                .sum::<u64>();
            assert!(far <= 40_000, "{model}: {far} shell triangles");
            assert!(triangles(CABIN_INDICATORS) > 0 && !SHELL.contains(&CABIN_INDICATORS));
            let full = (0..PRIMITIVES).map(triangles).sum::<u64>();
            assert!(full <= 270_000, "{model}: {full} total triangles");
            // Satin resin diffuses its reflection more than varnished
            // paint or the oil film on the lift shafts.
            let coat = |i: usize| {
                let finish = &doc["materials"][i]["extensions"]["KHR_materials_clearcoat"];
                let strength = finish["clearcoatFactor"].as_f64().unwrap();
                assert!(strength > 0. && strength <= 1., "{model}");
                finish["clearcoatRoughnessFactor"].as_f64().unwrap()
            };
            assert!(
                coat(PISTONS) < coat(PAINT) && coat(PAINT) < coat(3),
                "{model}"
            );
            // Keep both animation pivots and the visible jet length in sync
            // with the procedural fleet generator.
            for (i, axis, bound, expected) in [
                (GEAR, 1, "min", -GROUND_CLEARANCE),
                (PLUME, 2, "min", INJECTOR_Z),
                (PLUME, 2, "max", NOZZLE_Z + JET_LENGTH),
            ] {
                let index = parts[i]["attributes"]["POSITION"].as_u64().unwrap() as usize;
                let value = doc["accessors"][index][bound][axis].as_f64().unwrap() as f32;
                assert!((value - expected).abs() < 1e-5, "{model} primitive {i}");
            }
            let vertices = |i: usize| {
                let index = parts[i]["attributes"]["POSITION"].as_u64().unwrap() as usize;
                let positions = &doc["accessors"][index];
                let view = positions["bufferView"].as_u64().unwrap() as usize;
                let stream = &doc["bufferViews"][view];
                let start = offset + stream["byteOffset"].as_u64().unwrap() as usize;
                let bytes = stream["byteLength"].as_u64().unwrap() as usize;
                let (vertices, trailing) = data[start..start + bytes].as_chunks::<12>();
                assert!(trailing.is_empty());
                vertices.iter().map(|v| {
                    let [x, y, z] = v.as_chunks::<4>().0 else {
                        unreachable!()
                    };
                    Vec3::from_array([*x, *y, *z].map(f32::from_le_bytes))
                })
            };
            for part in [PLATFORM, PISTONS] {
                for vertex in vertices(part) {
                    crate::voyage::terrain::check_lift_vertex(part == PLATFORM, vertex);
                }
            }
            // Check the emitter rectangles and inlaid route against
            // the actual planes reflected by cabin.wesl, in metres.
            let rectangle = |part: usize, centre: Vec3, half: Vec2| {
                let mut extent = Vec2::ZERO;
                for vertex in vertices(part) {
                    let delta = (vertex - centre).abs();
                    if delta.y < 0.0001 && delta.x <= half.x + 0.0001 && delta.z <= half.y + 0.0001
                    {
                        extent = extent.max(delta.xz());
                    }
                }
                assert!(
                    extent.abs_diff_eq(half, 0.0001),
                    "{model}: {part} at {centre}"
                );
            };
            rectangle(
                CABIN_LIGHTS,
                Vec3::new(0., 6.6265, -14.199),
                Vec2::new(0.7565, 0.1015),
            );
            for side in [-0.765, 0.765] {
                rectangle(
                    CABIN_LIGHTS,
                    Vec3::new(side, 6.661, -12.),
                    Vec2::new(0.083, 1.144),
                );
            }
            // The dining light and the two hab ceiling lenses are what
            // the innermost face of the observation port reflects.
            rectangle(
                CABIN_LIGHTS,
                Vec3::new(-4.22, -0.4465, 5.391),
                Vec2::new(0.796, 0.0815),
            );
            for side in [-0.205, 0.205] {
                rectangle(
                    CABIN_LIGHTS,
                    Vec3::new(-4.475, 0.090, 1.8 + side),
                    Vec2::new(0.605, 0.1215),
                );
            }
            for side in [-2.873, 2.873] {
                for row in 0..4 {
                    rectangle(
                        CABIN_LIGHTS,
                        Vec3::new(side, 6.592, -15.681 - 0.842 * row as f32),
                        Vec2::new(1.4335, 0.044),
                    );
                }
            }
            for row in 0..6 {
                let x = 2.13 + row as f32 * 1.229;
                rectangle(
                    CABIN_LIGHTS,
                    Vec3::new(x, -0.321, -12.),
                    Vec2::new(0.3665, 0.0905),
                );
                rectangle(
                    CABIN_CARBON,
                    Vec3::new(x, -2.6525, -12.),
                    Vec2::new(0.5915, 0.721),
                );
            }
            // Register both ends of each injector against the actual
            // luminous slit, including the mirrored rake on the wings.
            for &(x, y, radius) in drives(variant) {
                for side in [-1., 1.] {
                    let edge = x + side * radius * 0.917;
                    assert!(
                        vertices(LAMPS).any(|p| (p.z - INJECTOR_Z).abs() < 1e-4
                            && (p.x - edge).abs() < 1e-4
                            && (p.y - y).abs() < radius * 0.24),
                        "{model}: missing injector at x={edge}"
                    );
                }
            }
            // Raised tread and soft seats sit above the deck selector's
            // tolerance. They must not inherit the shell's carbon finish.
            for side in [-1., 1.] {
                for i in 0..4 {
                    for j in 0..3 {
                        let x = side * (0.597 + 1.212 * i as f32);
                        let z = -15.787 - 1.284 * j as f32;
                        assert!(
                            vertices(FLOOR).any(|p| {
                                (p.y - 4.7115).abs() < 0.0001
                                    && (p.x - x).abs() < 0.55
                                    && (p.z - z).abs() < 0.59
                            }),
                            "{model}: missing tread at {x}, {z}"
                        );
                    }
                }
            }
            for (x, z) in [(-2.418, -17.71), (0., -18.55), (2.418, -17.71)] {
                assert!(
                    vertices(UPHOLSTERY)
                        .any(|p| { p.y > 4.9 && (p.x - x).abs() < 0.32 && (p.z - z).abs() < 0.5 }),
                    "{model}: missing upholstery at {x}, {z}"
                );
            }
            // Each projected jet has to start at the ten-sided carbon insert,
            // including the two different port heights on the Insurgent.
            let inserts: Vec<_> = vertices(3)
                .filter(|p| p.y < -4.8 && (p.x.abs() - 12.197).abs() < 0.7)
                .collect();
            for bank in super::super::wash::clusters(variant) {
                for j in -1..=1 {
                    let origin = bank + Vec3::X * (0.508 * j as f32);
                    // The carbon liner turns back into the nacelle at the
                    // lip. Check the recessed throat as well as the exit.
                    for (depth, radius) in [(0., 0.141), (0.103, 0.080)] {
                        let center = origin + Vec3::Y * depth;
                        let ring = inserts
                            .iter()
                            .filter(|p| {
                                (p.y - center.y).abs() < 1e-4
                                    && (p.distance(center) - radius).abs() < 1e-4
                            })
                            .count();
                        assert!(ring >= 10, "{model} missing VTOL ring at {center}");
                    }
                }
            }
            // Both glTF landing surfaces must agree with the walker's foot height.
            for (i, deck) in [(CAB, LOWER_DECK), (PLATFORM, PLATFORM_FLOOR)] {
                let floor = vertices(i).filter(|p| (p.y - deck).abs() <= 0.016).count();
                assert!(floor >= 8, "{model} primitive {i} has no landing surface");
            }
            // The glass selector is interpolated. Mixed inner/outer
            // triangles would flip their reflection source mid-pane.
            let stream = |key: &serde_json::Value, component: u32| {
                let acc = &doc["accessors"][key.as_u64().unwrap() as usize];
                assert_eq!(acc["componentType"], component);
                let view = &doc["bufferViews"][acc["bufferView"].as_u64().unwrap() as usize];
                let start = offset + view["byteOffset"].as_u64().unwrap() as usize;
                &data[start..start + view["byteLength"].as_u64().unwrap() as usize]
            };
            let pane = &parts[GLASS];
            let tint = stream(&pane["attributes"]["COLOR_0"], 5121);
            let index = stream(&pane["indices"], 5123);
            let mut sides = [0; 2];
            for tri in index.as_chunks::<6>().0 {
                let inner = [0, 2, 4].map(|i| {
                    let v = u16::from_le_bytes([tri[i], tri[i + 1]]) as usize;
                    tint[4 * v + 3] < 128
                });
                assert_eq!(inner, [inner[0]; 3], "{model}");
                sides[usize::from(inner[0])] += 1;
            }
            assert!(sides.into_iter().all(|n| n > 0));
            let window = &doc["materials"][GLASS];
            let surface = &window["pbrMetallicRoughness"];
            assert_eq!(uri(&surface["baseColorTexture"]), "laminate.png");
            assert_eq!(window["alphaMode"], "BLEND");
            assert_ne!(window["doubleSided"], true);
            assert!(coat(GLASS) < surface["roughnessFactor"].as_f64().unwrap());
            for i in [0, PAINT, GEAR, PLATFORM, CAB, DOOR_FORE, DOOR_AFT] {
                let part = &doc["meshes"][0]["primitives"][i];
                assert_eq!(part["material"], i, "{model}");
                assert!(part["attributes"]["TANGENT"].is_number(), "{model}");
                let material = &doc["materials"][i];
                let pbr = &material["pbrMetallicRoughness"];
                let (base, orm, normal) = if i == GEAR {
                    ("jack_base.png", "jack_orm.png", "jack_normal.png")
                } else {
                    ("panels.png", "coating.png", "thermal.png")
                };
                assert_eq!(uri(&pbr["baseColorTexture"]), base);
                assert_eq!(uri(&pbr["metallicRoughnessTexture"]), orm);
                assert_eq!(uri(&material["occlusionTexture"]), orm);
                assert_eq!(uri(&material["normalTexture"]), normal);
                assert_eq!(pbr["roughnessFactor"], 1.0, "{model}");
                if i != PAINT {
                    assert_eq!(pbr["metallicFactor"], 1.0, "{model}");
                }
            }
        }
    }

    #[test]
    fn engine_outlets_and_landing_pads_stay_registered() {
        let mut transform = Transform::IDENTITY;
        for power in [0., 0.5, 1., 2.] {
            assert_eq!(plume(&mut transform, power), power > 0.);
            for variant in 0..MODELS.len() {
                for &(x, y, _) in drives(variant) {
                    let injector = Vec3::new(x, y, INJECTOR_Z);
                    assert!(transform.transform_point(injector).distance(injector) < 1e-5);
                    let tip = Vec3::new(x, y, NOZZLE_Z + JET_LENGTH);
                    let expected = Vec3::new(x, y, NOZZLE_Z + power * JET_LENGTH);
                    assert!(transform.transform_point(tip).distance(expected) < 1e-5);
                }
            }
        }
        let mut gear = Transform::IDENTITY;
        assert!(!landing_gear(&mut gear, 0., 0.));
        let sole = Vec3::NEG_Y * GROUND_CLEARANCE;
        for compression in [0., 0.024, 0.048] {
            assert!(landing_gear(&mut gear, 1., compression));
            assert!(gear.transform_point(sole).distance(sole) < 1e-5);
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
                cabin_hidden: false,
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
