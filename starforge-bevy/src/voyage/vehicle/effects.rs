//! Supplement the model's aft exhaust with individual lift, retro and
//! attitude plumes. A commanded couple lights opposing thrusters.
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
struct Nozzle {
    mount: Vec3,
    out: Vec3,
    radius: f32,
}
impl Nozzle {
    fn power(&self, force: Vec3, torque: Vec3) -> f32 {
        let couple = self.mount.cross(-self.out).normalize_or_zero();
        ((-self.out).dot(force) + couple.dot(torque)).clamp(0., 1.)
    }
}

#[derive(Component)]
enum Bed {
    Hull,
    Jets,
    Air,
}

fn plume() -> Mesh {
    let mut points = Vec::new();
    let mut normals = Vec::new();
    let mut colours = Vec::new();
    let mut indices = Vec::new();
    for j in 0..=8u16 {
        let h = j as f32 / 8.;
        let radius = (1. - h * 0.92) * (1. + 0.18 * (h * 17.).sin());
        for k in 0..=12 {
            let theta = std::f32::consts::TAU * k as f32 / 12.;
            let (s, c) = theta.sin_cos();
            points.push([c * radius, h, s * radius]);
            normals.push([c, 0., s]);
            colours.push([theta, h, 1., 1.]);
            if k < 12 && j < 8 {
                let n = j * 13 + k;
                indices.extend([n, n + 13, n + 1, n + 1, n + 13, n + 14]);
            }
        }
    }
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, points)
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
    .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, colours)
    .with_inserted_indices(Indices::U16(indices))
}

fn spawn(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<Plasma>>,
    sfx: Option<Res<audio::Sfx>>,
) {
    let mesh = meshes.add(plume());
    let mut add = |mount, out, radius| {
        commands.spawn((
            Nozzle { mount, out, radius },
            Mesh3d(mesh.clone()),
            MeshMaterial3d(materials.add(Plasma::default())),
            Visibility::Hidden,
            NotShadowCaster,
            DespawnOnExit(GameState::Voyage),
        ));
    };
    for sign in [-1., 1.] {
        for z in [-22., 19.] {
            add(Vec3::new(sign * 6., -5.85, z), Vec3::NEG_Y, 1.38);
            add(Vec3::new(sign * 6., 4.9, z), Vec3::Y, 0.88);
            add(
                Vec3::new(sign * if z < 0. { 9.7 } else { 22. }, 0., z),
                Vec3::X * sign,
                0.81,
            );
        }
        add(Vec3::new(sign * 4., -1., -37.9), Vec3::NEG_Z, 1.05);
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
    mut materials: ResMut<Assets<Plasma>>,
    mut query: Query<(
        &Nozzle,
        &MeshMaterial3d<Plasma>,
        &mut Transform,
        &mut Visibility,
    )>,
) {
    let log = &pass.log;
    let v = &log.sim.vehicle;
    let show = !log.ground() && log.walker.is_none() && f.course.is_none();
    let q = scene::hull_rotation(log.ship, log.mode, &f);
    for (jet, material, mut transform, mut vis) in &mut query {
        let power = jet.power(v.jets.as_vec3(), v.torque.as_vec3());
        if !show || power < 0.008 {
            *vis = Visibility::Hidden;
            continue;
        }
        *vis = Visibility::Visible;
        transform.translation = q * jet.mount;
        transform.rotation = q * Quat::from_rotation_arc(Vec3::Y, jet.out);
        let r = jet.radius * (0.52 + 0.48 * power.sqrt());
        transform.scale = Vec3::new(r, jet.radius * (4. + 11. * power.sqrt()), r);
        if let Some(mut mat) = materials.get_mut(&material.0) {
            mat.params.field = Vec4::new(
                0.,
                0.,
                power.sqrt(),
                log.elapsed.rem_euclid(std::f64::consts::TAU) as f32,
            );
        }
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
    let hull = v.main.sqrt() as f32;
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
fn attitude_jets_follow_moment_arm() {
    let port = Nozzle {
        mount: Vec3::NEG_Z,
        out: Vec3::X,
        radius: 1.,
    };
    assert_eq!(port.power(Vec3::ZERO, Vec3::Y), 1.);
    assert_eq!(port.power(Vec3::ZERO, Vec3::NEG_Y), 0.);
    assert_eq!(port.power(Vec3::NEG_X, Vec3::ZERO), 1.);
}
