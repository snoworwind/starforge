//! Live flight deck. Coordinates are ship-local metres, measured on the
//! glareshield and armrests in voyage_ships.py and voyage_cabin_detail.py.
//! Picking and rendering use the same optical centres and face orientations.
use super::{Flight, ships::COCKPIT};
use bevy::{
    asset::RenderAssetUsages,
    light::NotShadowCaster,
    mesh::{Indices, PrimitiveTopology},
    prelude::*,
};

const LCD: usize = 6;
const ROTARY_END: usize = 12;
const HARDWARE: usize = 24;
pub(super) const AP: usize = HARDWARE + 7;
pub(super) const COUNT: usize = AP + 1;
const TABLE: Vec3 = Vec3::new(0., 4.83, -19.58);
const SPAN: Vec2 = Vec2::new(0.76, 0.44);
const DOWN: Vec3 = Vec3::new(0., -0.94, 0.341);
const TOWARD: Vec3 = Vec3::new(0., 0.341, 0.94);
const DIAL_RADIUS: f32 = 0.0265;
const ROCKER: Vec2 = Vec2::new(0.051, 0.079);

pub(super) fn center(id: usize) -> Vec3 {
    match id {
        0..=3 => {
            let x = [-0.801, -0.291, 0.291, 0.801][id];
            // 1.5 mm above the printed instrument, below the rubber bezel.
            Vec3::new(x, 4.918, -19.954) + TOWARD * 0.0575
        }
        4 | 5 => Vec3::new(if id == 4 { -0.767 } else { 0.767 }, 4.7975, -19.647),
        6..=11 => {
            let x = 0.22 + ((id - LCD) % 3) as f32 * 0.251;
            Vec3::new(if id < 9 { -x } else { x }, 5.142, -19.847)
        }
        12..=23 => {
            let x = 0.595 + ((id - ROTARY_END) % 6) as f32 * 0.065;
            Vec3::new(if id < 18 { -x } else { x }, 4.896, -19.446)
        }
        24..=29 => {
            let x = if id < 27 { -0.375 } else { 0.375 };
            TABLE + Vec3::new(SPAN.x * x, 0., SPAN.y * ((id % 3) as f32 - 1.) / 3.)
        }
        30 => TABLE,
        AP => TABLE - Vec3::Z * (SPAN.y * 0.375),
        _ => unreachable!("unknown flight deck control"),
    }
}

// Aim inside the near edge of the larger LCD touch areas. The tiny
// hardware keys still require centre contact.
pub(super) fn touch_point(id: usize) -> Vec3 {
    let p = center(id);
    match id {
        0..=3 => p + DOWN * 0.082 - Vec3::X * p.x.signum() * 0.11,
        4 | 5 => p + Vec3::Z * 0.055 - Vec3::X * p.x.signum() * 0.085,
        _ => p,
    }
}
#[derive(Clone, Copy)]
struct Face {
    p: Vec3,
    down: Vec3,
    span: Vec2,
}

fn face(id: usize) -> Face {
    let (down, span) = match id {
        0..=3 => (
            DOWN,
            Vec2::new(if matches!(id, 0 | 3) { 0.366 } else { 0.511 }, 0.255),
        ),
        4 | 5 => (Vec3::Z, Vec2::new(0.329, 0.188)),
        6..=11 => (Vec3::NEG_Y, Vec2::splat(2. * DIAL_RADIUS)),
        24..=29 => (Vec3::Z, SPAN * Vec2::new(0.25, 1. / 3.)),
        30 => (Vec3::Z, SPAN * Vec2::new(0.5, 1.)),
        AP => (Vec3::Z, SPAN * Vec2::new(0.5, 0.25)),
        _ => (Vec3::Z, ROCKER),
    };
    Face {
        p: center(id),
        down,
        span,
    }
}

impl Face {
    fn normal(self) -> Vec3 {
        self.down.cross(Vec3::X).normalize()
    }

    fn intersect(self, eye: Vec3, ray: Vec3) -> Option<(f32, Vec2)> {
        let n = self.normal();
        let denom = ray.dot(n);
        if denom >= -1e-5 {
            return None;
        }
        let t = (self.p - eye).dot(n) / denom;
        let d = eye + ray * t - self.p;
        (t > 0.).then_some((t, Vec2::new(d.x, d.dot(self.down))))
    }
}

/// Ray from the seat in ship coordinates. Keep the six rotary centres
/// clickable ahead of the adjacent LCDs. Forgiving edges and the four
/// companion keys on each dial only take effect in otherwise empty space.
pub(super) fn hit(offset: Vec3, ray: Vec3) -> Option<usize> {
    let mut nearest = f32::INFINITY;
    let mut exact = None;
    let mut padding = None;
    for id in 0..COUNT {
        let pad = face(id);
        let Some((t, d)) = pad.intersect(COCKPIT + offset, ray) else {
            continue;
        };
        let half = pad.span * 0.5;
        let dial = (LCD..ROTARY_END).contains(&id);
        let over = if dial {
            d.length_squared() <= half.x * half.x
        } else {
            d.abs().cmple(half).all()
        };
        // The AP key occupies the first quarter of the plan view.
        if id == 30 && d.y < -SPAN.y * 0.25 {
            continue;
        }
        if over && t < nearest {
            nearest = t;
            exact = Some(id);
        } else if dial {
            let outward = d.x * pad.p.x.signum();
            if (-0.046..=0.166).contains(&outward) && d.y.abs() < 0.042 {
                padding = Some(id);
            }
        } else if (ROTARY_END..HARDWARE).contains(&id)
            && d.abs().cmple(half + Vec2::new(0.006, 0.01)).all()
        {
            padding = Some(id);
        }
    }
    exact.or(padding)
}

fn displays() -> Mesh {
    let mut points = Vec::with_capacity(52);
    let mut normals = Vec::with_capacity(52);
    let mut uv = Vec::with_capacity(52);
    let mut indices = Vec::with_capacity(78);
    let mut lcd = |tile: usize, pad: Face| {
        let base = points.len() as u16;
        let origin = Vec2::new((tile % 4) as f32, (tile / 4) as f32);
        let size = Vec2::new(384., 192.);
        let n = pad.normal();
        // Slight bleed across the old print. Sample only the *inside* half
        // texels of the live page so linear filtering cannot mix neighbours.
        let extent = pad.span + Vec2::splat(0.003);
        for corner in [Vec2::ZERO, Vec2::X, Vec2::ONE, Vec2::Y] {
            let offset = (corner - 0.5) * extent;
            points.push((pad.p + Vec3::X * offset.x + pad.down * offset.y).to_array());
            normals.push(n.to_array());
            let texel = origin * size + corner * (size - 1.) + 0.5;
            uv.push((texel / Vec2::new(1536., 384.)).to_array());
        }
        indices.extend([base, base + 2, base + 1, base, base + 3, base + 2]);
    };
    for id in 0..LCD {
        lcd(id, face(id));
    }
    // The plan view and its six soft keys occupy one extra atlas tile.
    lcd(
        6,
        Face {
            p: TABLE,
            down: Vec3::Z,
            span: SPAN,
        },
    );
    // Read-only copies above the two observer keyboards, in the same batch.
    for (s, pages) in [(-1., [0, 1, 2]), (1., [1, 2, 3])] {
        for (j, tile) in pages.into_iter().enumerate() {
            lcd(
                tile,
                Face {
                    p: Vec3::new(s * (2.112 + 0.572 * j as f32), 5.094, -18.8395),
                    down: Vec3::NEG_Y,
                    span: Vec2::new(0.513, 0.253),
                },
            );
        }
    }
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, points)
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
    .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uv)
    .with_inserted_indices(Indices::U16(indices))
}

#[derive(Clone, Copy, Default, PartialEq)]
struct Travel {
    setting: f32,
    lit: f32,
    focus: f32,
    press: f32,
}

impl Travel {
    fn step(&mut self, id: usize, flight: &Flight, response: f32) {
        let approach = |a: f32, b: f32| {
            if (b - a).abs() < 0.002 {
                b
            } else {
                a.lerp(b, response)
            }
        };
        let lit = f32::from(flight.avionics.active(id));
        let goal = if id < ROTARY_END {
            flight.avionics.dials[id - LCD].clamp(0., 1.)
        } else {
            lit
        };
        self.setting = approach(self.setting, goal);
        self.lit = approach(self.lit, lit);
        self.focus = approach(self.focus, f32::from(flight.helm.hover == Some(id)));
        // A one-frame click must give a full detent, then spring back.
        self.press = if flight.hotas.contact(id) {
            1.
        } else {
            approach(self.press, 0.)
        };
    }

    fn signal(self) -> Vec3 {
        let state = Vec3::new(0.044, 0.117, 0.135).lerp(Vec3::new(0.123, 1.09, 1.29), self.lit);
        state.lerp(Vec3::new(1.93, 0.68, 0.13), self.focus.max(self.press))
    }
}

// Keep the moulded casings in PBR. Only index marks, status strips and
// illuminated rings use the separate self-lit batch.
#[derive(Default)]
struct Caps {
    positions: Vec<[f32; 3]>,
    colors: Vec<[f32; 4]>,
    indices: Vec<u16>,
}

impl Caps {
    fn quad(&mut self, corners: [Vec3; 4], color: Vec3) {
        let i = self.positions.len() as u16;
        self.positions.extend(corners.map(|v| v.to_array()));
        self.colors.extend([color.extend(1.).to_array(); 4]);
        self.indices.extend([i, i + 1, i + 2, i, i + 2, i + 3]);
    }

    fn band(&mut self, p: Vec3, u: Vec3, v: Vec3, c: Vec3) {
        self.quad([p - u - v, p + u - v, p + u + v, p - u + v], c);
    }

    fn dial(&mut self, leds: &mut Self, id: usize, m: Travel) {
        let p = center(id) - Vec3::Z * (0.002 * m.press);
        let step = std::f32::consts::TAU / 16.;
        let angle = (6. - 12. * m.setting) * step;
        let signal = m.signal();
        let indicator = Vec3::new(0.52, 0.68, 0.74).lerp(signal, m.lit.max(m.focus));
        let rad = |a: f32| Vec3::new(-a.sin(), a.cos(), 0.);
        let edge = DIAL_RADIUS;
        let lip = Vec3::Z * 0.003;
        // Alternately polished and blackened flutes rotate with the index.
        for i in 0..16 {
            let a = rad(angle + i as f32 * step);
            let b = rad(angle + (i + 1) as f32 * step);
            let metal = Vec3::new(0.228, 0.262, 0.31) * if i % 2 == 0 { 0.64 } else { 1.14 };
            self.quad(
                [
                    p + a * edge - lip * 4.,
                    p + b * edge - lip * 4.,
                    p + b * edge,
                    p + a * edge,
                ],
                metal,
            );
            self.quad(
                [
                    p + a * edge,
                    p + b * edge,
                    p + b * 0.022 + lip,
                    p + a * 0.022 + lip,
                ],
                metal.lerp(signal, m.focus * 0.54),
            );
            // The encoder turns inside a fixed scale. A dark backing
            // closes the gaps between the twelve backlit segments.
            self.quad(
                [
                    p + a * 0.022 + lip,
                    p + b * 0.022 + lip,
                    p + b * 0.017 + lip,
                    p + a * 0.017 + lip,
                ],
                Vec3::splat(0.012),
            );
        }
        let cap = p + lip;
        for i in 0..12 {
            let start = (6 - i) as f32 * step;
            let a = rad(start - step * 0.92);
            let b = rad(start - step * 0.08);
            let face = cap + Vec3::Z * 0.0004;
            let filled = (m.setting * 12. - i as f32).clamp(0., 1.);
            let level = Vec3::new(0.11, 0.83, 1.02).lerp(signal, m.focus.max(m.press));
            leds.quad(
                [
                    face + a * 0.0218,
                    face + b * 0.0218,
                    face + b * 0.0172,
                    face + a * 0.0172,
                ],
                Vec3::new(0.028, 0.071, 0.09).lerp(level, filled),
            );
        }
        let ring = |j: usize| cap + rad(angle + j as f32 * step) * 0.017;
        for i in 0..8 {
            self.quad(
                [cap, ring(i * 2), ring(i * 2 + 1), ring(i * 2 + 2)],
                Vec3::new(0.029, 0.042, 0.059),
            );
        }
        let axis = rad(angle);
        leds.band(
            cap + axis * 0.009 + Vec3::Z * 0.0005,
            axis * 0.008,
            Vec3::Z.cross(axis) * 0.0029,
            indicator,
        );
    }

    fn rocker(&mut self, leds: &mut Self, id: usize, m: Travel) {
        // Keep the cap over the old lamp at both travel limits.
        let angle = Quat::from_rotation_x((0.5 - m.setting) * 0.40);
        let p = center(id) - Vec3::Y * (0.004 * m.press);
        let x = Vec3::X * ROCKER.x * 0.5;
        let z = angle * Vec3::Z * ROCKER.y * 0.5;
        let up = angle * Vec3::Y;
        let rim = [p - x - z, p - x + z, p + x + z, p + x - z];
        let signal = m.signal();
        for i in 0..4 {
            let a = rim[i];
            let b = rim[(i + 1) % 4];
            let u = (a - p) * 0.79;
            let v = (b - p) * 0.79;
            self.quad(
                [a - Vec3::Y * 0.054, b - Vec3::Y * 0.054, b, a],
                Vec3::splat(0.024),
            );
            let metal = Vec3::new(0.11, 0.134, 0.161);
            self.quad(
                [a, b, p + v + up * 0.005, p + u + up * 0.005],
                metal.lerp(signal, m.focus * 0.68),
            );
        }
        let top = p + up * 0.005;
        self.band(top, z * 0.79, x * 0.79, Vec3::new(0.017, 0.029, 0.043));
        let mark = top + up * 0.0008;
        leds.band(mark - z * 0.43, z * 0.145, x * 0.62, signal);
        leds.band(
            mark + z * 0.26,
            z * 0.209,
            x * 0.128,
            Vec3::splat(0.39).lerp(signal, m.lit),
        );
    }

    fn meshes(states: &[Travel; HARDWARE - LCD]) -> [Mesh; 2] {
        let mut caps = Self::default();
        let mut leds = Self::default();
        for (i, state) in states.iter().copied().enumerate() {
            let id = LCD + i;
            if id < ROTARY_END {
                caps.dial(&mut leds, id, state);
            } else {
                caps.rocker(&mut leds, id, state);
            }
        }
        [caps, leds].map(|caps| {
            Mesh::new(
                PrimitiveTopology::TriangleList,
                RenderAssetUsages::default(),
            )
            .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, caps.positions)
            .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, caps.colors)
            .with_inserted_indices(Indices::U16(caps.indices))
            .with_computed_area_weighted_normals()
        })
    }
}

#[derive(Component)]
pub(super) struct Console {
    screens: Handle<StandardMaterial>,
    stations: Handle<StandardMaterial>,
    controls: Handle<StandardMaterial>,
    parts: [Handle<Mesh>; 2],
    states: [Travel; HARDWARE - LCD],
    brightness: f32,
}

/// Six walk-up LCDs in the same atlas format as the flight displays.
/// Half-texel insets prevent neighbouring tiles from bleeding at a distance.
fn terminals() -> Mesh {
    let mut points = Vec::new();
    let mut normals = Vec::new();
    let mut uv = Vec::new();
    let mut indices = Vec::new();
    for (id, station) in super::rooms::STATIONS.into_iter().enumerate() {
        let (q, front) = station.face();
        let n = Vec3::new(front.x, 0., front.y);
        let right = Vec3::Y.cross(n);
        let centre = Vec3::new(q.x, -1.27, q.y) + n * 0.004;
        let start = Vec2::new((id % 4) as f32, (id / 4) as f32);
        let base = points.len() as u16;
        for corner in [Vec2::ZERO, Vec2::X, Vec2::ONE, Vec2::Y] {
            let offset = (corner - 0.5) * Vec2::new(0.5, 0.21);
            points.push((centre + right * offset.x - Vec3::Y * offset.y).to_array());
            normals.push(n.to_array());
            let tile = Vec2::new(384., 192.);
            uv.push(
                ((start * tile + corner * (tile - 1.) + 0.5) / Vec2::new(1536., 384.)).to_array(),
            );
        }
        indices.extend([base, base + 2, base + 1, base, base + 3, base + 2]);
        for k in 0..5 {
            let base = points.len() as u16;
            let led = centre + right * (0.104 * (k - 2) as f32) - Vec3::Y * 0.138;
            let sample = start * Vec2::new(384., 192.) + Vec2::new(32. + k as f32 * 80., 185.);
            for corner in [Vec2::ZERO, Vec2::X, Vec2::ONE, Vec2::Y] {
                let offset = (corner - 0.5) * Vec2::new(0.041, 0.006);
                points.push((led + right * offset.x - Vec3::Y * offset.y).to_array());
                normals.push(n.to_array());
                uv.push((sample / Vec2::new(1536., 384.)).to_array());
            }
            indices.extend([base, base + 2, base + 1, base, base + 3, base + 2]);
        }
    }
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, points)
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
    .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uv)
    .with_inserted_indices(Indices::U16(indices))
}

pub(super) fn spawn(
    commands: &mut Commands,
    ship: Entity,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    atlas: Handle<Image>,
    station_atlas: Handle<Image>,
) {
    // Low-reflectance cover glass over a self-lit LCD. Do not expose the
    // backlight a second time when the scene crosses a terminator.
    let stations = materials.add(StandardMaterial {
        base_color_texture: Some(station_atlas),
        unlit: true,
        fog_enabled: false,
        ..default()
    });
    let screens = materials.add(StandardMaterial {
        base_color: Color::linear_rgb(0.003, 0.005, 0.008),
        emissive_texture: Some(atlas),
        emissive: LinearRgba::WHITE,
        perceptual_roughness: 0.16,
        reflectance: 0.38,
        fog_enabled: false,
        ..default()
    });
    let controls = materials.add(StandardMaterial {
        unlit: true,
        fog_enabled: false,
        ..default()
    });
    let states = [Travel::default(); HARDWARE - LCD];
    let housings = materials.add(StandardMaterial {
        metallic: 0.62,
        perceptual_roughness: 0.28,
        reflectance: 0.52,
        ..default()
    });
    let parts = Caps::meshes(&states).map(|mesh| meshes.add(mesh));
    // Arrival checks AssetServer readiness on direct children of the ship.
    // Put these procedural batches under their own assembly instead.
    let root = commands
        .spawn((
            Name::new("Flight console"),
            ChildOf(ship),
            super::ships::Moving::Interior,
            Transform::IDENTITY,
            Visibility::Inherited,
            Console {
                screens: screens.clone(),
                stations: stations.clone(),
                controls: controls.clone(),
                parts: parts.clone(),
                states,
                brightness: 0.,
            },
        ))
        .id();
    let [bodies, marks] = parts;
    for (part, mat) in [
        (meshes.add(displays()), screens),
        (meshes.add(terminals()), stations),
        (bodies, housings),
        (marks, controls),
    ] {
        commands.spawn((
            ChildOf(root),
            Mesh3d(part),
            MeshMaterial3d(mat),
            NotShadowCaster,
        ));
    }
}

pub(super) fn animate(
    flight: Res<Flight>,
    time: Res<Time>,
    mut desks: Query<(&mut Console, &Visibility)>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let response = 1. - (-24. * time.delta_secs()).exp();
    for (mut desk, visibility) in &mut desks {
        if *visibility == Visibility::Hidden {
            continue;
        }
        let level = flight.avionics.screen_gain();
        if desk.brightness != level {
            desk.brightness = level;
            if let Some(mut mat) = materials.get_mut(&desk.stations) {
                let gain = 0.28 + level * 0.90;
                mat.base_color = Color::linear_rgb(gain, gain, gain);
            }
            if let Some(mut mat) = materials.get_mut(&desk.screens) {
                let gain = 1.12 * level;
                mat.emissive = LinearRgba::rgb(gain, gain, gain);
            }
            if let Some(mut mat) = materials.get_mut(&desk.controls) {
                let gain = 0.34 + 0.66 * level;
                mat.base_color = Color::linear_rgb(gain, gain, gain);
            }
        }
        let previous = desk.states;
        for (i, state) in desk.states.iter_mut().enumerate() {
            state.step(i + LCD, &flight, response);
        }
        if desk.states != previous {
            for (handle, new) in desk.parts.iter().zip(Caps::meshes(&desk.states)) {
                if let Some(mut mesh) = meshes.get_mut(handle) {
                    *mesh = new;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seat_can_target_every_screen_dial_and_rocker() {
        for id in 0..COUNT {
            let ray = (center(id) - COCKPIT).normalize();
            assert_eq!(hit(Vec3::ZERO, ray), Some(id));
            assert_eq!(hit(Vec3::ZERO, -ray), None);
        }
        assert_eq!(hit(Vec3::ZERO, Vec3::NEG_Z), None);
        assert_eq!(hit(Vec3::ZERO, Vec3::ZERO), None);
    }

    #[test]
    fn dial_scale_stays_fixed_while_the_index_rotates() {
        let marks = |setting| {
            let mut leds = Caps::default();
            Caps::default().dial(
                &mut leds,
                LCD,
                Travel {
                    setting,
                    ..default()
                },
            );
            leds
        };
        let low = marks(0.);
        let mid = marks(0.5);
        let high = marks(1.);
        let scale = 12 * 4;
        assert_eq!(low.positions[..scale], mid.positions[..scale]);
        assert_eq!(low.positions[..scale], high.positions[..scale]);
        assert_ne!(low.positions[scale..], high.positions[scale..]);
        for i in 0..scale {
            assert!(high.colors[i][1] > low.colors[i][1]);
            let active = i < scale / 2;
            assert_eq!(
                mid.colors[i],
                if active {
                    high.colors[i]
                } else {
                    low.colors[i]
                }
            );
        }
    }

    #[test]
    fn dashboard_pages_and_animation_keep_their_batches() {
        let screens = displays();
        assert_eq!(screens.count_vertices(), 13 * 4);
        assert_eq!(screens.indices().unwrap().len(), 13 * 6);
        let a = Caps::meshes(&[Travel::default(); HARDWARE - LCD]);
        let b = Caps::meshes(
            &[Travel {
                setting: 1.,
                lit: 1.,
                focus: 1.,
                press: 1.,
            }; HARDWARE - LCD],
        );
        let mut triangles = 0;
        for (part, other) in a.iter().zip(&b) {
            assert_eq!(part.count_vertices(), other.count_vertices());
            triangles += part.indices().unwrap().len() / 3;
        }
        assert!(triangles < 1200);
    }
}
