//! Flight seat linkage. Keep the original materials and cut only the private
//! cockpit's index buffers. Hull assets shared with other pilots stay intact.
use super::*;
use crate::voyage::console;
use bevy::mesh::Indices;

#[derive(Default, Clone, Copy)]
pub(in crate::voyage) struct Controls {
    pub(in crate::voyage) dual: bool,
    axes: Vec3,
    start_offset: Vec3,
    target: Vec3,
    opening: Option<(usize, Vec2, f32)>,
    reach: Option<(usize, f32)>,
    pending: Option<usize>,
    pub(in crate::voyage) sample: Option<(Vec3, Option<(usize, f32)>)>,
}
impl Controls {
    pub(in crate::voyage) fn command(&mut self, throttle: f32, lateral: f32, pitch: f32) {
        self.target = Vec3::new(
            throttle.clamp(0., 1.),
            lateral.clamp(-1., 1.),
            pitch.clamp(-1., 1.),
        );
    }
    pub(in crate::voyage) fn touch(&mut self, id: usize) {
        match self.reach {
            Some((key, t)) if key == id => self.reach = Some((id, t.min(0.36))),
            Some(_) => self.pending = Some(id),
            None => {
                self.start_offset = self.sight().translation;
                self.reach = Some((id, 0.));
            }
        }
    }
    pub(in crate::voyage) fn contact(&self, id: usize) -> bool {
        matches!(self.reach,Some((key,0.31..=0.41)) if key==id)
    }
    pub(in crate::voyage) fn opening_view(&self) -> Option<(Vec2, f32)> {
        self.opening.map(|(_, head, fov)| (head, fov))
    }
    pub(in crate::voyage) fn open_after_touch(&mut self, id: usize, (head, fov): (Vec2, f32)) {
        self.opening = Some((id, head, fov));
    }
    pub(in crate::voyage) fn step(&mut self, dt: f32, held: Option<usize>) {
        self.axes = self.axes.lerp(self.target, 1. - (-15. * dt).exp());
        self.target = Vec3::ZERO;
        if let Some((id, t)) = self.reach {
            let next = if held == Some(id) {
                (t + dt).min(0.36)
            } else {
                t + dt
            };
            self.reach = if next >= 0.72 {
                self.pending.take().map(|key| (key, 0.))
            } else {
                Some((id, next))
            };
        }
        if let Some((id, _, _)) = self.opening
            && !matches!(self.reach,Some((key,t)) if key==id && t<0.38)
            && self.pending != Some(id)
        {
            self.opening = None;
        }
        if let Some((axes, reach)) = self.sample {
            self.axes = axes;
            self.reach = reach;
        }
    }
    // GLB armrest pivots in vessel coordinates. Positive X rotation moves
    // the stick aft, negative Z rotation moves it to starboard.
    fn lever(&self, left: bool) -> Transform {
        let a = self.axes;
        let (base, rotation) = if left {
            (
                Vec3::new(-0.399, 4.997, -19.006),
                Quat::from_rotation_x(0.32 - 0.74 * a.x),
            )
        } else {
            (
                Vec3::new(0.399, 4.997, -19.037),
                Quat::from_rotation_z(-0.35 * a.y) * Quat::from_rotation_x(0.34 * a.z),
            )
        };
        let scale = if left && !self.dual {
            Vec3::ONE
        } else {
            Vec3::new(0.67, 1., 0.72)
        };
        Transform::from_translation(base - rotation * (scale * base))
            .with_rotation(rotation)
            .with_scale(scale)
    }
    pub(in crate::voyage) fn reach(&self) -> f32 {
        let Some((_, t)) = self.reach else { return 0. };
        let u = (t.min(0.72 - t) / 0.31).clamp(0., 1.);
        u * u * (3. - 2. * u)
    }
    // Keep the selected key on the same camera ray through the lean.
    // Projection, picking and the first-person camera share this transform.
    pub(in crate::voyage) fn sight(&self) -> Transform {
        let u = self.reach();
        let key = self
            .reach
            .map(|(id, _)| console::center(id))
            .unwrap_or(console::center(console::AP));
        let forward = self.axes.length().min(1.) * (1. - u);
        let offset = Vec3::new(
            key.x * 0.41 * u,
            -0.095 * u + 0.045 * forward,
            -0.52 * u - 0.115 * forward,
        );
        let ray = key - COCKPIT;
        let rotation = if u > 0. {
            let before = Vec3::new(0., 0.045, -0.115) * self.axes.length().min(1.);
            let anchor = before.lerp(self.start_offset, (u * 3.).min(1.));
            Quat::from_rotation_arc((ray - anchor).normalize(), (ray - offset).normalize())
        } else {
            Quat::IDENTITY
        };
        Transform::from_translation(offset).with_rotation(rotation)
    }
    pub(in crate::voyage) fn wrist(&self, left: bool, seat: Vec3) -> (Vec3, Quat, f32) {
        use std::f32::consts::FRAC_PI_2 as HALF;
        let lever = self.lever(left);
        // Position the hollow between palm and curled fingertips on the grip.
        let (center, rest) = if left && self.dual {
            (
                Vec3::new(-0.399, 5.161, -19.096),
                Quat::from_rotation_z(-0.52) * Quat::from_rotation_x(HALF),
            )
        } else if left {
            (
                Vec3::new(-0.399, 5.150, -19.056),
                Quat::from_rotation_y(-HALF) * Quat::from_rotation_z(-HALF),
            )
        } else {
            (
                Vec3::new(0.399, 5.161, -19.096),
                Quat::from_rotation_z(0.52) * Quat::from_rotation_x(HALF),
            )
        };
        let rot = lever.rotation * rest;
        let wrist = lever.transform_point(center)
            - seat
            - rot
                * if left && !self.dual {
                    Vec3::new(0.04684, -0.07353, -0.01360)
                } else {
                    Vec3::new(if left { 0.07868 } else { -0.07868 }, -0.08806, -0.00018)
                };
        let Some((id, _)) = self
            .reach
            .filter(|(id, _)| (console::center(*id).x < 0.) == left)
        else {
            return (wrist, rot, 0.);
        };
        let amount = self.reach();
        let side = if left { -1. } else { 1. };
        let target = console::touch_point(id) - seat;
        let pointing = Quat::from_rotation_y((side * 0.22 - target.x).atan2(-target.z))
            * Quat::from_rotation_x(if id < 4 {
                1.42
            } else if (6..12).contains(&id) {
                1.22
            } else {
                0.90
            })
            * Quat::from_rotation_y(1.47 * side);
        let tip = crate::voyage::suit::fingers::tip(side);
        let contact = target - pointing * tip;
        let arc = 4. * amount * (1. - amount);
        (
            wrist.lerp(contact, amount) + Vec3::Y * 0.21 * arc,
            rot.slerp(pointing, amount),
            amount,
        )
    }
}

#[derive(Component)]
pub(in crate::voyage) struct Lever(bool);
#[derive(Component)]
pub(in crate::voyage) struct Fitted {
    source: AssetId<Mesh>,
    pieces: Vec<Entity>,
}

// Each complete triangle is assigned once. The paired throttle's stationary
// slide rails stay fixed. The whole stick boot moves to avoid splitting a ring.
fn split(mesh: &Mesh, dual: bool) -> Option<[Vec<u32>; 3]> {
    let points = mesh.attribute(Mesh::ATTRIBUTE_POSITION)?.as_float3()?;
    let mut indices = mesh.indices()?.iter();
    let mut batches: [Vec<u32>; 3] = default();
    while let (Some(a), Some(b), Some(c)) = (indices.next(), indices.next(), indices.next()) {
        let verts = [a, b, c].map(|i| Vec3::from(points[i]));
        let p = (verts[0] + verts[1] + verts[2]) / 3.;
        let stick = p.x > 0. || dual;
        let moving = verts.iter().all(|v| {
            (v.x.abs() - 0.399).abs() < 0.073
                && (4.965..5.24).contains(&v.y)
                && (-19.21..-18.95).contains(&v.z)
        }) && (stick || verts.iter().any(|v| v.y > 5.08));
        batches[if !moving {
            0
        } else if p.x < 0. {
            1
        } else {
            2
        }]
        .extend([a as u32, b as u32, c as u32]);
    }
    Some(batches)
}

pub(in crate::voyage) fn link(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut f: ResMut<Flight>,
    time: Res<Time>,
    frames: Query<&Airframe>,
    mut panels: Query<
        (
            &mut Mesh3d,
            Option<&Fitted>,
            Option<&MeshMaterial3d<cabin::Cabin>>,
            Option<&MeshMaterial3d<StandardMaterial>>,
        ),
        Without<Lever>,
    >,
    mut levers: Query<(&Lever, &mut Transform)>,
) {
    if !f.cockpit || f.panel == crate::voyage::Panel::None {
        f.hotas.opening = None;
    }
    let held = f.helm.pressed;
    f.hotas.step(time.delta_secs().min(0.08), held);
    f.helm.lean = f.hotas.sight();
    for (lever, mut transform) in &mut levers {
        *transform = f.hotas.lever(lever.0);
    }
    let loading = f.arrival.as_ref().is_some_and(|a| a.submitted.is_none());
    for frame in &frames {
        let skin = frame.visiting.as_ref().map_or(&frame.home, |(_, s)| s);
        f.hotas.dual = skin.variant == 2;
        if !skin.model.bound {
            continue;
        }
        for i in [CABIN_METAL, CABIN_CARBON, CABIN_INDICATORS] {
            let panel = frame.parts[i];
            let Ok((mut part, old, cabin, standard)) = panels.get_mut(panel) else {
                continue;
            };
            let source = &skin.parts[i].0;
            if let Some(old) = old {
                if !loading && old.source == source.id() {
                    continue;
                }
                for &child in &old.pieces {
                    commands.entity(child).despawn();
                }
                commands.entity(panel).remove::<Fitted>();
                *part = source.clone();
            }
            if loading {
                continue;
            }
            let Some(mesh) = meshes.get(source.id()) else {
                continue;
            };
            let Some([fixed, left, right]) = split(mesh, skin.variant == 2) else {
                continue;
            };
            let mut pieces = Vec::new();
            for (port, indices) in [(true, left), (false, right)] {
                if indices.is_empty() {
                    continue;
                }
                let mut shape = meshes
                    .get(source.id())
                    .unwrap()
                    .clone()
                    .with_inserted_indices(Indices::U32(indices));
                shape.duplicate_vertices();
                let mut child = commands.spawn((
                    ChildOf(panel),
                    Lever(port),
                    Mesh3d(meshes.add(shape)),
                    f.hotas.lever(port),
                ));
                if let Some(mat) = cabin {
                    child.insert(mat.clone());
                }
                if let Some(mat) = standard {
                    child.insert(mat.clone());
                }
                pieces.push(child.id());
            }
            if !pieces.is_empty() {
                let shell = meshes
                    .get(source.id())
                    .unwrap()
                    .clone()
                    .with_inserted_indices(Indices::U32(fixed));
                *part = Mesh3d(meshes.add(shell));
            }
            commands.entity(panel).insert(Fitted {
                source: source.id(),
                pieces,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn grip_follows_full_travel_and_releases_only_one_hand() {
        let mut c = Controls::default();
        for throttle in [0., 0.5, 1.] {
            for x in [-1., 0., 1.] {
                for y in [-1., 0., 1.] {
                    c.command(throttle, x, y);
                    c.step(1., None);
                    for left in [true, false] {
                        let (p, r, _) = c.wrist(left, Vec3::ZERO);
                        let center = p + r * if left {
                            Vec3::new(0.04684, -0.07353, -0.01360)
                        } else {
                            Vec3::new(-0.07868, -0.08806, -0.00018)
                        };
                        let expected = if left {
                            Vec3::new(-0.399, 5.15, -19.056)
                        } else {
                            Vec3::new(0.399, 5.161, -19.096)
                        };
                        assert!(center.distance(c.lever(left).transform_point(expected)) < 1e-5);
                    }
                }
            }
        }
    }
    #[test]
    fn short_and_held_clicks_reach_every_key_then_regrip() {
        for id in 0..console::COUNT {
            let mut c = Controls::default();
            let left = console::center(id).x < 0.;
            let home = c.wrist(left, Vec3::ZERO);
            let other = c.wrist(!left, Vec3::ZERO);
            c.touch(id);
            for _ in 0..8 {
                c.step(0.05, Some(id));
            }
            assert!(c.contact(id));
            let (pos, rot, w) = c.wrist(left, Vec3::ZERO);
            assert_eq!(w, 1.);
            assert_eq!(other, c.wrist(!left, Vec3::ZERO));
            let tip = pos + rot * crate::voyage::suit::fingers::tip(if left { -1. } else { 1. });
            assert!(tip.distance(console::touch_point(id)) < 0.01);
            for _ in 0..8 {
                c.step(0.05, None);
            }
            assert_eq!(home, c.wrist(left, Vec3::ZERO));
            c.touch(id);
            for _ in 0..4 {
                c.step(0.08, None);
            }
            assert!(c.contact(id));
        }
    }
}
