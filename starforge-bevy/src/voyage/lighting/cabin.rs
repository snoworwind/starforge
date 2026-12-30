//! Interior light pools. The ceiling circuits remain the broad room fill.
//! Short beams put a highlight on nearby fabric, enamel and brushed metal
//! without adding any shadow maps to the three existing work lamps.
use super::*;

/// Position in the inner pressure aperture from voyage_port.pressure_frame.
/// Each sample is inboard of the handle, clear of the nickel retaining ring.
const APERTURE: Vec3 = Vec3::new(-7.18, -1.228, 3.86);
const WINDOW_RANGE: f32 = 5.35;
const WARP: Vec3 = Vec3::new(0.058, 0.16, 0.34);

fn window_axis(i: usize) -> (Vec3, Vec3) {
    // A ray looking out towards the bow sees the light that comes in
    // towards the aft seat. Both beams cross before reaching the table.
    let aft = if i == 0 { 1. } else { -1. };
    let source = APERTURE - Vec3::Z * (aft * 0.32);
    let target = Vec3::new(-4.28, -1.848, 4.06 + aft * 0.57);
    (source, target)
}

#[derive(Clone, Copy)]
enum Circuit {
    Task(Color),
    Inset(Color),
    Reserve,
}

struct Pool {
    source: Vec3,
    target: Vec3,
    range: f32,
    flux: f32,
    circuit: Circuit,
}

impl Pool {
    const fn new(source: Vec3, target: Vec3, range: f32, flux: f32, circuit: Circuit) -> Self {
        Self {
            source,
            target,
            range,
            flux,
            circuit,
        }
    }

    fn spot(&self) -> SpotLight {
        let (radius, inner_angle, outer_angle) = match self.circuit {
            Task(_) => (0.16, 0.39, 0.96),
            Inset(_) => (0.085, 0.27, 0.97),
            Reserve => (0.22, 0.22, 0.54),
        };
        SpotLight {
            shadow_maps_enabled: matches!(self.circuit, Task(_)),
            shadow_depth_bias: 0.005,
            shadow_normal_bias: 0.84,
            shadow_map_near_z: 0.075,
            range: self.range,
            radius,
            inner_angle,
            outer_angle,
            intensity: 0.,
            ..default()
        }
    }

    fn output(&self, viewer: Vec2, lights: bool, night: bool) -> Output {
        let powered = match self.circuit {
            Reserve => !lights,
            _ => lights,
        };
        if !powered {
            return Output::OFF;
        }
        let reach = match self.circuit {
            Task(_) => 7.,
            Inset(_) => 5.6,
            Reserve => 8.,
        };
        let fade = proximity(viewer, self.source.xz(), reach);
        let (color, level) = match self.circuit {
            // Keep both exit thresholds legible with the main bus off,
            // independent of the pilot's last red-light setting.
            Reserve => (Color::srgb(1., 0.64, 0.31), 1.),
            Task(_) if night => (RED, 126. / 364.),
            Inset(_) if night => (RED, 0.18),
            Task(day) | Inset(day) => (day, 1.),
        };
        Output {
            color,
            flux: self.flux * level * fade,
        }
    }
}

use Circuit::{Inset, Reserve, Task};

const WARM: Color = Color::srgb(1., 0.89, 0.76);
const COOL: Color = Color::srgb(0.84, 0.94, 1.);
const RED: Color = Color::srgb(1., 0.27, 0.11);

// Positions are in metres in the shared GLB. The first three are the
// shadow-casting task pools. Smaller sources sit just clear of the actual
// recessed lenses in voyage_rooms.py. No light per screw, leaf or vial.
const POOLS: [Pool; 12] = [
    Pool::new(
        Vec3::new(-4.49, -0.36, 2.54),
        Vec3::new(-3.93, -1.89, 4.12),
        4.35,
        364_000.,
        Task(WARM),
    ),
    Pool::new(
        Vec3::new(4.63, -0.36, -1.85),
        Vec3::new(5.97, -1.87, -2.63),
        4.35,
        364_000.,
        Task(COOL),
    ),
    Pool::new(
        Vec3::new(-2.55, -0.36, 10.63),
        Vec3::new(-1.25, -1.92, 12.04),
        4.35,
        364_000.,
        Task(COOL),
    ),
    // Two reading strips under separate bunk trays, then hob and basin.
    Pool::new(
        Vec3::new(-6.972, -1.423, -4.413),
        Vec3::new(-6.64, -2.09, -4.46),
        0.94,
        27_000.,
        Inset(WARM),
    ),
    Pool::new(
        Vec3::new(-6.972, -0.296, -4.413),
        Vec3::new(-6.64, -0.963, -4.46),
        0.94,
        27_000.,
        Inset(WARM),
    ),
    Pool::new(
        Vec3::new(-6.159, -0.947, -1.985),
        Vec3::new(-6.13, -1.605, -1.861),
        1.02,
        31_000.,
        Inset(WARM),
    ),
    Pool::new(
        Vec3::new(-6.159, -0.947, 1.439),
        Vec3::new(-6.312, -1.598, 1.504),
        1.02,
        31_000.,
        Inset(WARM),
    ),
    // Hydroponic tray, specimen cap and folded probe camera.
    Pool::new(
        Vec3::new(-4.22, -0.47, 5.391),
        Vec3::new(-4.22, -0.95, 5.419),
        0.78,
        4_700.,
        Inset(WARM),
    ),
    Pool::new(
        Vec3::new(6.123, -0.706, -4.934),
        Vec3::new(6.17, -1.238, -4.945),
        0.89,
        15_000.,
        Inset(COOL),
    ),
    Pool::new(
        Vec3::new(6.186, -0.29, -0.281),
        Vec3::new(6.297, -0.87, -0.281),
        0.89,
        16_000.,
        Inset(COOL),
    ),
    // Door lintels in voyage_deck.gallery above the painted arrows.
    Pool::new(
        Vec3::new(0., -0.443, -10.224),
        Vec3::new(0., -2.645, -9.71),
        3.22,
        87_000.,
        Reserve,
    ),
    Pool::new(
        Vec3::new(0., -0.443, 5.9),
        Vec3::new(0., -2.645, 4.37),
        3.68,
        112_000.,
        Reserve,
    ),
];

pub(super) fn install(commands: &mut Commands, root: Entity) {
    for (i, pool) in POOLS.iter().enumerate() {
        commands.spawn((
            ChildOf(root),
            Lamp::Work(i),
            Transform::from_translation(pool.source).looking_at(pool.target, Vec3::Y),
            pool.spot(),
        ));
    }
    for i in 0..2 {
        let (source, target) = window_axis(i);
        commands.spawn((
            ChildOf(root),
            Lamp::Window(i),
            Transform::from_translation(source).looking_at(target, Vec3::Y),
            SpotLight {
                radius: 0.52,
                range: WINDOW_RANGE,
                inner_angle: 0.115,
                outer_angle: 0.75,
                intensity: 0.,
                ..default()
            },
        ));
    }
}

#[derive(Clone, Copy)]
pub(super) struct Output {
    pub color: Color,
    pub flux: f32,
}

impl Output {
    const OFF: Self = Self {
        color: Color::BLACK,
        flux: 0.,
    };
}

// Fade before removing the fixture from Bevy's clustered light lists.
// Zero slope at both ends avoids a visible step while walking back and forth.
fn proximity(viewer: Vec2, source: Vec2, reach: f32) -> f32 {
    let x = ((reach - viewer.distance(source)) * 0.5).clamp(0., 1.);
    x * x * (3. - 2. * x)
}

pub(super) fn work(i: usize, deck: Option<Vec2>, lights: bool, night: bool) -> Output {
    deck.map_or(Output::OFF, |viewer| POOLS[i].output(viewer, lights, night))
}

pub(super) fn windows(
    deck: Option<Vec2>,
    warp: f32,
    sample: impl FnOnce() -> [Vec3; 2],
) -> [Output; 2] {
    let fade = deck.map_or(0., |q| proximity(q, APERTURE.xz(), 11.));
    if fade == 0. {
        return [Output::OFF; 2];
    }
    let colors = if warp >= 1. {
        [WARP; 2]
    } else {
        sample().map(|rgb| rgb.lerp(WARP, warp))
    };
    // Use one response curve for the whole aperture. Compressing the two
    // halves independently would desaturate a bright limb and make total
    // flux pulse as the horizon sweeps across the pressure ribs.
    let peak = ((colors[0] + colors[1]) * 0.5).max_element();
    let scale = 171_000. * fade / (0.38 + peak);
    colors.map(|rgb| {
        let strength = rgb.max_element();
        if strength <= 0. {
            return Output::OFF;
        }
        let tint = rgb / strength;
        Output {
            color: Color::linear_rgb(tint.x, tint.y, tint.z),
            flux: strength * scale,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn energy(output: Output) -> Vec3 {
        output.color.to_linear().to_vec3() * output.flux
    }

    #[test]
    fn a_moving_limb_keeps_total_colour_when_crossing_the_two_beams() {
        let q = Some(Vec2::new(-5.42, 2.55));
        // One half of the port sees water, the other a bright cloud. As
        // the vessel banks the dividing line traverses the two returns.
        let sea = Vec3::new(0.009, 0.047, 0.125);
        let ice = Vec3::new(1.71, 1.8, 2.2);
        for warp in [0., 0.17, 0.67, 1.] {
            let mean = ((sea + ice) * 0.5).lerp(WARP, warp);
            let expected = mean * (342_000. / (0.38 + mean.max_element()));
            for i in 0..=100 {
                let t = i as f32 / 100.;
                let [a, b] = windows(q, warp, || [sea.lerp(ice, t), ice.lerp(sea, t)]);
                assert!((energy(a) + energy(b)).distance(expected) < 0.18);
            }
        }
        let [dark, bright] = windows(q, 0., || [Vec3::ZERO, ice]);
        assert_eq!(energy(dark), Vec3::ZERO);
        assert!(bright.flux > 0.);
        assert!(
            windows(q, 1., || panic!("fully in transit"))
                .iter()
                .all(|x| x.flux > 0.)
        );
        for outside in [None, Some(Vec2::new(6., 3.)), Some(Vec2::new(0., -12.))] {
            let off = windows(outside, 0., || panic!("invisible port"));
            assert!(off.iter().all(|x| x.flux == 0.));
        }
    }

    #[test]
    fn port_beams_cross_onto_the_table_without_lighting_the_outer_jacket() {
        let mut world = World::new();
        let root = world.spawn_empty().id();
        install(&mut world.commands(), root);
        world.flush();
        let mut fixtures = world.query::<(&Lamp, &SpotLight, &Transform)>();
        let mut tint_at_seat = [[0.; 2]; 2];
        let mut beams = 0;
        let mut shadows = 0;
        for (lamp, spot, transform) in fixtures.iter(&world) {
            let axis = transform.forward();
            assert!(
                spot.inner_angle < spot.outer_angle
                    && spot.outer_angle < std::f32::consts::FRAC_PI_2
            );
            shadows += usize::from(spot.shadow_maps_enabled);
            if let Lamp::Window(i) = *lamp {
                assert!(!spot.shadow_maps_enabled);
                assert!(axis.x.acos() + spot.outer_angle < std::f32::consts::FRAC_PI_2);
                let distance = (-1.848 - transform.translation.y) / axis.y;
                let hit = transform.translation + axis * distance;
                assert!((0.0..spot.range).contains(&distance));
                assert!((hit.x + 4.28).abs() < 0.001);
                assert!((3.25..4.85).contains(&hit.z));
                assert_eq!(i == 0, hit.z > 4.06);
                // Account for incidence and Bevy's squared cone/range
                // attenuation. Aiming alone does not guarantee that the
                // intended half of the sky dominates the nearer tabletop.
                for (seat, z) in [3.49, 4.63].into_iter().enumerate() {
                    let d = Vec3::new(-4.28, -1.848, z) - transform.translation;
                    let ray = d.normalize();
                    let edge = spot.outer_angle.cos();
                    let cone =
                        ((ray.dot(*axis) - edge) / (spot.inner_angle.cos() - edge)).clamp(0., 1.);
                    let falloff = (1. - (d.length() / spot.range).powi(4)).max(0.);
                    tint_at_seat[seat][i] = -ray.y * (cone * falloff).powi(2) / d.length_squared();
                }
                beams += 1;
            }
        }
        assert_eq!((beams, shadows), (2, 3));
        let [fore, aft] = tint_at_seat;
        assert!(fore[1] > 1.3 * fore[0] && aft[0] > 1.3 * aft[1]);
    }

    #[test]
    fn task_and_reserve_circuits_are_separate_and_fade_before_culling() {
        for (i, pool) in POOLS.iter().enumerate() {
            let q = pool.source.xz();
            assert!(pool.source.distance(pool.target) < pool.range);
            let day = work(i, Some(q), true, false);
            let night = work(i, Some(q), true, true);
            let reserve = work(i, Some(q), false, false);
            assert_eq!(energy(reserve), energy(work(i, Some(q), false, true)));
            if matches!(pool.circuit, Reserve) {
                assert_eq!(day.flux + night.flux, 0.);
                assert!(reserve.flux > 0.);
            } else {
                assert!(night.flux > 0. && day.flux > night.flux);
                assert_eq!(night.color, RED);
                assert_eq!(reserve.flux, 0.);
            }
            let on = day.flux > 0.;
            assert_eq!(work(i, None, on, false).flux, 0.);
            let mut last = day.flux + reserve.flux;
            for j in 0..=900 {
                let value = work(i, Some(q + Vec2::X * (j as f32 * 0.01)), on, false).flux;
                assert!(value <= last && last - value <= pool.flux * 0.008);
                last = value;
            }
            assert_eq!(last, 0.);
        }
    }
}
