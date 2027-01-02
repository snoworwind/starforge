//! Thrust-responsive engine lights and flight audio.
use super::*;
use crate::audio;
use bevy::audio::{PlaybackMode, PlaybackSettings, Volume};

pub(super) fn install(app: &mut App) {
    app.add_systems(OnEnter(GameState::Voyage), spawn)
        .add_systems(
            Update,
            (update, sound)
                .after(scene::sync)
                .in_set(GameSet::HudMain)
                .run_if(in_state(GameState::Voyage)),
        );
}

#[derive(Component)]
enum Bed {
    Hull,
    Jets,
    Air,
}

#[derive(Component)]
struct TailLamp(usize);

fn lamp_gain(thrust: f32) -> f32 {
    3.4 * thrust.clamp(0., 1.3)
}

// Bake the two light guides and their raked corner returns in one draw.
// Vertex colours set local radiance relative to the common drive dimmer.
fn lamp_mesh() -> Mesh {
    let mut mesh = Mesh::from(Cuboid::new(1.78, 0.64, 0.082));
    mesh.insert_attribute(
        Mesh::ATTRIBUTE_COLOR,
        vec![[0.002, 0.009, 0.041, 1.]; mesh.count_vertices()],
    );
    let mut strip = |x, y, w, h, angle, ink: [f32; 4]| {
        let mut part = Mesh::from(Cuboid::new(w, h, 0.065)).transformed_by(
            Transform::from_xyz(x, y, 0.057).with_rotation(Quat::from_rotation_z(angle)),
        );
        part.insert_attribute(Mesh::ATTRIBUTE_COLOR, vec![ink; part.count_vertices()]);
        mesh.merge(&part)
            .expect("light guides share the housing layout");
    };
    let blue = [0.008, 0.28, 1., 1.];
    strip(0., 0.148, 1.67, 0.118, 0., blue);
    strip(0., -0.148, 1.34, 0.081, 0., [0.002, 0.14, 0.86, 1.]);
    for sign in [-1., 1.] {
        strip(sign * 0.756, 0., 0.34, 0.088, sign * 1.06, blue);
    }
    mesh
}

fn spawn(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    sfx: Option<Res<audio::Sfx>>,
    mut lamps: ResMut<Assets<StandardMaterial>>,
) {
    let guide = meshes.add(lamp_mesh());
    let dimmer = lamps.add(StandardMaterial {
        unlit: true,
        ..default()
    });
    for index in 0..4 {
        commands.spawn((
            TailLamp(index),
            Mesh3d(guide.clone()),
            MeshMaterial3d(dimmer.clone()),
            NotShadowCaster,
            Visibility::Hidden,
            DespawnOnExit(GameState::Voyage),
        ));
    }
    if let Some(sfx) = sfx {
        for (bed, clip) in [
            (Bed::Hull, &sfx.engine_loop),
            (Bed::Jets, &sfx.jet),
            (Bed::Air, &sfx.rain),
        ] {
            commands.spawn((
                bed,
                AudioPlayer(clip.clone()),
                PlaybackSettings {
                    mode: PlaybackMode::Loop,
                    volume: Volume::Linear(0.),
                    ..default()
                },
                DespawnOnExit(GameState::Voyage),
            ));
        }
    }
}

fn update(
    pass: Res<Passport>,
    f: Res<Flight>,
    scene: Res<scene::Scene>,
    ships: Query<(&Transform, &ships::Drive, &Visibility), Without<TailLamp>>,
    mut surface: ResMut<Assets<StandardMaterial>>,
    mut lamps: Query<(
        &TailLamp,
        &MeshMaterial3d<StandardMaterial>,
        &mut Transform,
        &mut Visibility,
    )>,
) {
    let Ok((ship, drive, visibility)) = ships.get(scene.ship) else {
        return;
    };
    let emitters = ships::drives(f.guard.variant);
    let power = drive.thrust.clamp(0., 1.6);
    let show = power > 0.008
        && !pass.log.ground()
        && *visibility != Visibility::Hidden
        && !f.cockpit
        && pass.log.walker.is_none()
        && f.station.is_none()
        && !f.crew.aboard();
    // All apertures use the same dimmer, regardless of ship variant.
    if show
        && let Some((_, handle, _, _)) = lamps.iter().next()
        && let Some(mut lamp) = surface.get_mut(&handle.0)
    {
        let gain = lamp_gain(power);
        lamp.base_color = Color::linear_rgb(gain, gain, gain);
    }
    for (index, _, mut tf, mut vis) in &mut lamps {
        let Some(&(x, y, r)) = emitters.get(index.0).filter(|_| show) else {
            *vis = Visibility::Hidden;
            continue;
        };
        *vis = Visibility::Visible;
        *tf = Transform {
            translation: ship.transform_point(Vec3::new(x, y, ships::NOZZLE_Z + 0.06)),
            rotation: ship.rotation,
            scale: Vec3::splat(r),
        };
    }
}

fn sound(
    mut commands: Commands,
    pass: Res<Passport>,
    f: Res<Flight>,
    sfx: Option<Res<audio::Sfx>>,
    mut previous: Local<Option<(usize, f64)>>,
    mut alarmed: Local<bool>,
    mut sinks: Query<(&Bed, &mut AudioSink)>,
) {
    let log = &pass.log;
    let v = &log.sim.vehicle;
    let body = log.ship.body;
    let on = f.panel == Panel::None
        && f.course.is_none()
        && !log.ground()
        && f.boarding.eva_position().is_none();
    // A latched cutoff merits a single alarm. Opening and closing a
    // panel must not repeatedly retrigger it.
    if !v.tripped {
        *alarmed = false;
    } else if on
        && !*alarmed
        && let Some(bank) = sfx.as_ref()
    {
        audio::play(&mut commands, bank.alarm.clone(), 0.34, Some(0.88));
        *alarmed = true;
    }
    let hull = v.burn.sqrt() as f32;
    let jets = v
        .torque
        .length()
        .max(v.jets.with_z(v.jets.z.max(0.)).length())
        .sqrt() as f32;
    let air = (v.pressure / 65000.).clamp(0., 1.).sqrt() as f32;
    if on
        && v.pressure > 1000.
        && (1.0..1.25).contains(&v.mach)
        && previous.is_some_and(|(b, m)| b == body && (0.75..1.0).contains(&m))
        && let Some(sfx) = sfx
    {
        audio::play(&mut commands, sfx.explosion.clone(), 0.16, Some(0.73));
    }
    if !on || v.mach < 0.96 || previous.is_none() {
        *previous = on.then_some((body, v.mach));
    } else if v.mach >= 1. {
        *previous = Some((body, v.mach));
    }
    for (bed, mut sink) in &mut sinks {
        let (gain, pitch) = match bed {
            Bed::Hull => (0.23 * hull, 0.7 + 0.6 * hull),
            Bed::Jets => (0.13 * jets, 0.84 + 0.6 * jets),
            Bed::Air => (0.14 * air, 0.56 + 0.57 * (v.mach as f32).min(1.7)),
        };
        sink.set_volume(Volume::Linear(if on {
            audio::master_volume() * gain
        } else {
            0.
        }));
        sink.set_speed(pitch);
    }
}

#[test]
fn engine_lights_follow_thrust_without_changing_geometry() {
    assert_eq!(lamp_gain(0.), 0.);
    assert!(lamp_gain(0.25) < lamp_gain(0.75));
    assert!(lamp_gain(0.75) < lamp_gain(1.));
    assert_eq!(lamp_gain(1.3), lamp_gain(1.6));
    let mesh = lamp_mesh();
    let Some(bevy::mesh::VertexAttributeValues::Float32x3(points)) =
        mesh.attribute(Mesh::ATTRIBUTE_POSITION)
    else {
        panic!("missing lamp positions")
    };
    assert!(!points.is_empty());
    assert!(points.iter().all(|p| p[2].abs() < 0.1));
}
