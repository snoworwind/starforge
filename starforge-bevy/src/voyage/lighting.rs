//! Ship-local luminaires. Lens origins match the machined housings in
//! voyage_hull_detail.py. Local light stays in hull coordinates during a bank.
use super::{Flight, Passport, reflections::Reflections, terrain};
use bevy::{camera::Exposure, light::NotShadowCaster, prelude::*};

mod cabin;

#[derive(Component, Copy, Clone, PartialEq, Debug)]
pub(super) enum Lamp {
    Forward,
    Approach,
    Port,
    Starboard,
    Strobe,
    Window(usize),
    Reentry,
    Sheath(usize),
    Work(usize),
}

#[derive(Component)]
pub(super) struct Overhead;

#[derive(Component)]
pub(super) struct Lens(LinearRgba);

pub(super) fn wing_z(variant: usize) -> f32 {
    [25.22, 20., 22.95, 19.39][variant.min(3)]
}

pub(super) fn install(
    commands: &mut Commands,
    ship: Entity,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    variant: usize,
) {
    let root = commands
        .spawn((
            Name::new("Lighting rig"),
            ChildOf(ship),
            Transform::IDENTITY,
            Visibility::Inherited,
        ))
        .id();
    cabin::install(commands, root);
    // Forward canopy plasma bounce light during atmospheric reentry.
    commands.spawn((
        ChildOf(root),
        Lamp::Reentry,
        Transform::from_xyz(0., 6.15, -21.4),
        PointLight {
            color: Color::srgb(1., 0.38, 0.12),
            radius: 1.4,
            range: 14.,
            intensity: 0.,
            ..default()
        },
    ));
    // Keep these hull-local. The pressure front is brightest over the
    // bridge shoulders. Cooling filaments illuminate the aft hardpoints.
    for (index, point) in [
        Vec3::new(-11.8, 11.8, -11.),
        Vec3::new(11.8, 11.8, -11.),
        Vec3::new(-26.7, 9.4, 23.),
        Vec3::new(26.7, 9.4, 23.),
    ]
    .into_iter()
    .enumerate()
    {
        commands.spawn((
            ChildOf(root),
            Lamp::Sheath(index),
            Visibility::Hidden,
            Transform::from_translation(point),
            PointLight {
                radius: 3.1,
                range: 21.,
                intensity: 0.,
                ..default()
            },
        ));
    }
    let lens = meshes.add(Sphere::new(1.).mesh().uv(16, 10));
    let mut mount = |lamp: Lamp, at: Vec3, normal: Vec3, size: Vec3, lit: LinearRgba| {
        let dye = lit.to_vec3();
        let glass = dye * (0.075 / dye.max_element()) + Vec3::splat(0.006);
        let material = materials.add(StandardMaterial {
            base_color: Color::linear_rgb(glass.x, glass.y, glass.z),
            emissive: lit,
            perceptual_roughness: 0.13,
            reflectance: 0.51,
            ..default()
        });
        commands.spawn((
            ChildOf(root),
            lamp,
            Lens(lit),
            Visibility::Inherited,
            Mesh3d(lens.clone()),
            MeshMaterial3d(material),
            Transform::from_translation(at).with_scale(size),
            NotShadowCaster,
        ));
        let forward = lamp == Lamp::Forward;
        if forward || lamp == Lamp::Approach {
            let aim = if forward {
                Vec3::new(-0.0018 * at.x, -0.20, -1.)
            } else {
                Vec3::new(at.x * 0.025, -1., -0.36)
            };
            let up = if forward { Vec3::Y } else { Vec3::NEG_Z };
            commands.spawn((
                ChildOf(root),
                lamp,
                Transform::from_translation(at + normal * 0.065).looking_to(aim, up),
                SpotLight {
                    color: if forward {
                        Color::srgb(0.89, 0.95, 1.)
                    } else {
                        Color::srgb(1., 0.88, 0.7)
                    },
                    range: if forward { 245. } else { 115. },
                    radius: if forward { 0.30 } else { 0.34 },
                    inner_angle: if forward { 0.115 } else { 0.32 },
                    outer_angle: if forward { 0.29 } else { 0.78 },
                    intensity: 0.,
                    ..default()
                },
            ));
        }
    };
    for s in [-1., 1.] {
        mount(
            Lamp::Forward,
            Vec3::new(s * 4.33, -1.33, -38.96),
            Vec3::NEG_Z,
            Vec3::new(0.305, 0.305, 0.041),
            LinearRgba::rgb(7.4, 9.1, 10.),
        );
        mount(
            Lamp::Approach,
            Vec3::new(s * 5.24, -6.94, -16.9),
            Vec3::NEG_Y,
            Vec3::new(0.34, 0.045, 0.34),
            LinearRgba::rgb(8., 6.4, 4.1),
        );
        let (lamp, rgb) = if s < 0. {
            (Lamp::Port, LinearRgba::rgb(8., 0.058, 0.013))
        } else {
            (Lamp::Starboard, LinearRgba::rgb(0.026, 5., 1.32))
        };
        mount(
            lamp,
            Vec3::new(s * 24.04, 0.39, wing_z(variant)),
            Vec3::X * s,
            Vec3::splat(0.178),
            rgb,
        );
    }
    mount(
        Lamp::Strobe,
        Vec3::new(0., 7.75, 7.81),
        Vec3::Y,
        Vec3::splat(0.175),
        LinearRgba::rgb(19., 3.2, 0.38),
    );
    commands.spawn((
        ChildOf(root),
        Lamp::Strobe,
        Transform::from_xyz(0., 8.08, 7.81),
        PointLight {
            color: Color::srgb(1., 0.27, 0.069),
            range: 5.1,
            radius: 0.21,
            intensity: 0.,
            ..default()
        },
    ));
}

fn flashing(elapsed: f64) -> bool {
    let t = elapsed.rem_euclid(1.65);
    t < 0.084 || (0.19..0.267).contains(&t)
}

pub(super) fn animate(
    flight: Res<Flight>,
    pass: Res<Passport>,
    reflections: Option<Res<Reflections>>,
    exposure: Single<&Exposure, With<Camera3d>>,
    strips: Query<&MeshMaterial3d<StandardMaterial>, With<Overhead>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut fixtures: Query<(
        &Lamp,
        &mut Visibility,
        Option<&mut SpotLight>,
        Option<&mut PointLight>,
        Option<(&Lens, &MeshMaterial3d<StandardMaterial>)>,
    )>,
) {
    let a = &flight.avionics;
    // Lamp lenses are separate from the running lights and drive cores.
    // Switching the cabin off must not dim guidance or exterior lighting.
    {
        let strip_color = if !a.lights {
            Color::linear_rgb(0.036, 0.042, 0.05)
        } else if a.night {
            Color::linear_rgb(2.82, 0.084, 0.026)
        } else {
            Color::linear_rgb(2.58, 2.71, 2.93)
        };
        for mat in &strips {
            if materials
                .get(&mat.0)
                .is_some_and(|m| m.base_color != strip_color)
                && let Some(mut material) = materials.get_mut(&mat.0)
            {
                material.base_color = strip_color;
            }
        }
    }
    let p = pass.log.ship;
    let h = (p.altitude - terrain::height(p.body, p.up)).max(0.);
    let flood = a.flood.enabled(h);
    // Compensate astronomical exposure, while retaining a brighter pool at
    // dusk. Dim the floods at touchdown to avoid blowing out the regolith.
    let warp = flight.warp();
    let incident = super::solar_flux(p.body, pass.log.utc)
        .clamp(0.004, 6.8)
        .lerp(0.5, warp);
    let gain = (incident * (exposure.ev100 - 13.18).exp2()).sqrt();
    // In EVA the saved walker stays at the pressure door while the
    // spacesuit moves on a separate path in hull coordinates.
    let deck = if flight.boarding.eva_position().is_some() {
        None
    } else {
        super::rooms::position(&pass.log)
    };
    let hull = super::scene::hull_rotation(p, pass.log.mode, &flight);
    let spill = super::aero::Spill::sample(&pass.log, &flight, hull);
    let windows = cabin::windows(deck, warp, || {
        let sky = reflections
            .as_ref()
            .map_or([Vec3::ZERO; 2], |r| r.port_halves(p.body, hull));
        [sky[0] + spill.port[0], sky[1] + spill.port[1]]
    });
    let cabin_gain = (exposure.ev100 - 13.18).exp2();
    let reentry = spill.canopy.max_element();
    for (lamp, mut vis, spot, flash, lens) in &mut fixtures {
        let interior = match *lamp {
            Lamp::Window(i) => Some(windows[i]),
            Lamp::Work(i) => Some(cabin::work(i, deck, a.lights, a.night)),
            _ => None,
        };
        let active = match lamp {
            Lamp::Window(_) | Lamp::Work(_) => interior.is_some_and(|output| output.flux > 0.),
            Lamp::Reentry => reentry > 0.0001,
            Lamp::Sheath(i) => spill.skin[*i].max_element() > 0.0001,
            Lamp::Forward => a.search,
            Lamp::Approach => flood,
            Lamp::Port | Lamp::Starboard => a.beacon,
            Lamp::Strobe => a.beacon && flashing(pass.log.elapsed),
        };
        // The optical cover still reflects the sky between flashes. Only
        // hide the light source, and update the material on switch edges.
        if let Some((lens, handle)) = lens {
            let emission = if active { lens.0 } else { LinearRgba::BLACK };
            if materials
                .get(&handle.0)
                .is_some_and(|m| m.emissive != emission)
                && let Some(mut material) = materials.get_mut(&handle.0)
            {
                material.emissive = emission;
            }
            continue;
        }
        vis.set_if_neq(if active {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        });
        if let Some(mut beam) = spot {
            let intensity = if !active {
                0.
            } else if let Some(output) = interior {
                if beam.color != output.color {
                    beam.color = output.color;
                }
                output.flux * cabin_gain
            } else if *lamp == Lamp::Forward {
                180_000_000. * gain
            } else {
                let distance = (h as f32 - 6.94).clamp(3., 22.);
                132_000. * distance * distance * gain
            };
            if beam.intensity != intensity {
                beam.intensity = intensity;
            }
        }
        if let Some(mut light) = flash {
            let intensity = if !active {
                0.
            } else if *lamp == Lamp::Reentry {
                let colour = spill.canopy / reentry;
                light.color = Color::linear_rgb(colour.x, colour.y, colour.z);
                1_020_000. * reentry * cabin_gain
            } else if let Lamp::Sheath(i) = *lamp {
                let peak = spill.skin[i].max_element();
                let tint = spill.skin[i] / peak;
                light.color = Color::linear_rgb(tint.x, tint.y, tint.z);
                let flux = if i < 2 { 13_000_000. } else { 21_000_000. };
                peak * flux * cabin_gain
            } else {
                185_000. * gain
            };
            if light.intensity != intensity {
                light.intensity = intensity;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cruise_keeps_both_pressure_window_lights_hot_after_leaving_the_seat() {
        use super::super::{Journal, Mode, aero::Spill, rooms};
        let mut log = Journal::new(2);
        rooms::window_preview(&mut log);
        log.mode = Mode::Flight;
        let delta = 58_000. - log.ship.altitude;
        log.ship.altitude += delta;
        log.walker.as_mut().unwrap().altitude += delta;
        let deck = rooms::position(&log);
        assert!(deck.is_some());
        let mut f = Flight {
            velocity: Vec3::NEG_Z * 8400.,
            ..Default::default()
        };
        let lights = |f: &Flight| {
            let spill = Spill::sample(&log, f, Quat::IDENTITY);
            cabin::windows(deck, f.warp(), || spill.port).map(|w| w.flux)
        };
        assert_eq!(lights(&f), [0.; 2]);
        f.cruise = 0.6;
        let [front, aft] = lights(&f);
        assert!(front > aft && aft > 0.);
    }

    #[test]
    fn beacon_uses_the_flight_clock_and_floods_have_a_manual_override() {
        use super::super::avionics::FloodMode::*;
        for t in [0.02, 0.22, 1.67] {
            assert!(flashing(t));
        }
        for t in [0.12, 0.31, 1.5] {
            assert!(!flashing(t));
        }
        assert!(!Auto.enabled(165.) && Auto.enabled(120.));
        assert!(On.enabled(1600.) && !Off.enabled(14.));
    }
}
