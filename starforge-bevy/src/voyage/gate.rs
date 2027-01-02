//! A fixed aperture in the *source* coordinate system. Sweeping the complete
//! flight segment keeps the crossing independent of time step and pulse speed.
use super::*;
use bevy::{light::NotShadowCaster, render::render_resource::AsBindGroup, shader::ShaderRef};

const RADIUS: f64 = 64.;
#[derive(Asset, TypePath, AsBindGroup, Debug, Clone)]
pub(super) struct Lens {
    #[uniform(0)]
    pub params: Vec4,
    #[texture(1)]
    #[sampler(2)]
    stars: Option<Handle<Image>>,
    #[texture(3)]
    #[sampler(4)]
    opaque: Option<Handle<Image>>,
    #[uniform(5)]
    sphere: Vec4,
    #[uniform(6)]
    frame: Vec4,
}
impl Material for Lens {
    fn fragment_shader() -> ShaderRef {
        "voyage/lens.wesl".into()
    }
    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Blend
    }
    fn enable_shadows() -> bool {
        false
    }
    fn enable_prepass() -> bool {
        false
    }
}
pub(super) struct Portal {
    center: DVec3,
    normal: DVec3,
    previous: DVec3,
}
impl Portal {
    pub fn ahead(from: DVec3, forward: DVec3) -> Self {
        let normal = forward.normalize();
        Self {
            center: from + normal * 210.,
            normal,
            previous: from,
        }
    }
    pub fn distance(&self) -> f64 {
        self.previous.distance(self.center)
    }
    pub fn cross(&mut self, now: DVec3) -> bool {
        let start = self.previous - self.center;
        self.previous = now;
        let end = now - self.center;
        let a = start.dot(self.normal);
        let b = end.dot(self.normal);
        // Count the end of a segment, never its start. A frame
        // ending exactly in the aperture must only trigger once.
        if a == 0. || a * b > 0. || a == b {
            return false;
        }
        start.lerp(end, a / (a - b)).length_squared() < RADIUS * RADIUS
    }
    pub fn transform(&self, eye: DVec3, rotation: DMat3) -> Transform {
        let front = (rotation * (-self.normal)).as_vec3();
        // Always draw the aperture facing the arriving ship, from either side.
        let toward = if (self.previous - self.center).dot(self.normal) > 0. {
            -front
        } else {
            front
        };
        Transform::from_translation((rotation * (self.center - eye)).as_vec3())
            .with_rotation(Quat::from_rotation_arc(Vec3::Z, toward))
    }
}

#[derive(Resource, Default)]
pub(crate) struct Crossing {
    pub(crate) pending: bool,
    gate: Option<Portal>,
}
#[derive(Component)]
pub(crate) struct WindowLens;
pub(super) fn spawn(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    looks: &mut Assets<Lens>,
    returning: bool,
) -> Entity {
    commands
        .spawn((
            WindowLens,
            // Draw the far hull of the lensing region. Its back surface is
            // still visible from inside the throat and at grazing angles.
            Mesh3d(
                meshes.add(
                    Sphere::new(RADIUS as f32 * 2.13)
                        .mesh()
                        .ico(3)
                        .unwrap()
                        .with_inverted_winding()
                        .unwrap(),
                ),
            ),
            MeshMaterial3d(looks.add(Lens {
                params: Vec4::new(0., returning as u8 as f32, 0., 0.),
                sphere: Vec4::W * RADIUS as f32,
                frame: Vec4::W,
                stars: None,
                opaque: None,
            })),
            NotShadowCaster,
            Visibility::Hidden,
        ))
        .id()
}
fn tick(
    time: Res<Time>,
    mut looks: ResMut<Assets<Lens>>,
    server: Res<AssetServer>,
    camera: Query<&crate::rendering::reflections::SceneColor, With<Camera3d>>,
    portals: Query<(&Transform, &Visibility, &MeshMaterial3d<Lens>)>,
) {
    for (tf, vis, handle) in &portals {
        if *vis == Visibility::Hidden {
            continue;
        }
        let Some(mut look) = looks.get_mut(handle) else {
            continue;
        };
        let stars = look.stars.get_or_insert_with(|| {
            server
                .load_builder()
                .with_settings(|s: &mut bevy::image::ImageLoaderSettings| {
                    s.asset_usage = bevy::asset::RenderAssetUsages::RENDER_WORLD;
                    s.sampler = bevy::image::ImageSampler::linear();
                    s.sampler.get_or_init_descriptor().address_mode_u =
                        bevy::image::ImageAddressMode::Repeat;
                })
                .load("voyage/sky/catalog.jpg")
        });
        let ready = server.is_loaded(stars.id());
        look.opaque = camera.single().ok().and_then(|c| c.image.clone());
        look.params.x = time.elapsed_secs();
        look.params.z = look.opaque.is_some() as u8 as f32;
        look.params.w = ready as u8 as f32;
        look.sphere = tf.translation.extend(RADIUS as f32);
        look.frame = Vec4::from_array(tf.rotation.inverse().to_array());
    }
}
fn reset(mut state: ResMut<Crossing>) {
    *state = default();
}

pub(super) fn pixel(
    mut commands: Commands,
    keys: Res<ButtonInput<KeyCode>>,
    mode: Res<crate::space::FlightMode>,
    mut ship: ResMut<crate::space::ShipState>,
    net: Option<Res<crate::network::NetworkState>>,
    mut pilot: Query<&mut crate::player::Player>,
    focus: crate::ui::InputFocus,
    ui: Res<crate::ui::UiState>,
    mut state: ResMut<Crossing>,
    mut saves: MessageWriter<crate::ui::SaveEvent>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut looks: ResMut<Assets<Lens>>,
    mut lenses: Query<(Entity, &mut Transform, &mut Visibility), With<WindowLens>>,
) {
    state.pending = false;
    let ready =
        *mode == crate::space::FlightMode::Space && ship.deck.is_none() && ship.boarding.is_none();
    let online = net.is_some_and(|n| n.connected);
    let blocked = focus.blocked(&ui);
    let mut notify = |msg: &str| {
        if let Ok(mut p) = pilot.single_mut() {
            p.toast(msg);
        }
    };
    if !ready || online {
        state.gate = None;
    }
    if ready && !blocked && keys.just_pressed(KeyCode::KeyI) {
        if online {
            notify("请先断开联机，再独自穿越虫洞");
        } else if state.gate.take().is_none() {
            let dir = crate::space::ship_forward(ship.yaw, ship.pitch);
            state.gate = Some(Portal::ahead(ship.pos, dir.as_dvec3()));
            notify("新境 · 平行宇宙通道已开启 · W 驶入光环 · I 关闭");
        } else {
            notify("虫洞已关闭");
        }
    }
    if let Some(gate) = &mut state.gate {
        let hit = gate.cross(ship.pos);
        if hit && !blocked {
            ship.speed = 0.;
            ship.pulsing = false;
            ship.pulse_charge = 0.;
            state.pending = true;
            state.gate = None;
            saves.write(crate::ui::SaveEvent { quit_after: false });
        } else if gate.distance() > 5000. {
            state.gate = None;
        }
    }
    if let Some(gate) = &state.gate {
        let transform = gate.transform(DVec3::ZERO, DMat3::IDENTITY);
        if let Ok((_, mut t, mut vis)) = lenses.single_mut() {
            *vis = Visibility::Inherited;
            *t = transform;
        } else {
            let e = spawn(&mut commands, &mut meshes, &mut looks, false);
            commands
                .entity(e)
                .insert((crate::schedule::InGame, transform, Visibility::Inherited));
        }
    } else {
        for (e, _, _) in &mut lenses {
            commands.entity(e).try_despawn();
        }
    }
}
pub(super) fn install(app: &mut App) {
    app.add_plugins(MaterialPlugin::<Lens>::default())
        .init_resource::<Crossing>()
        .add_systems(PostUpdate, tick.run_if(any_with_component::<WindowLens>))
        .add_systems(OnExit(GameState::Playing), reset)
        .add_systems(
            Update,
            pixel
                .in_set(GameSet::FrontierProgress)
                .run_if(in_state(GameState::Playing)),
        );
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn contact_on_a_frame_boundary_counts_once() {
        let mut gate = Portal::ahead(DVec3::ZERO, DVec3::Z);
        let center = gate.center;
        for sign in [1., -1.] {
            assert!(gate.cross(center));
            assert!(!gate.cross(center));
            assert!(!gate.cross(center + sign * DVec3::Z));
        }
    }

    #[test]
    fn fast_pass_reversals_and_near_misses() {
        let origin = DVec3::new(-1.2e10, 8e8, 221.);
        let mut gate = Portal::ahead(origin, DVec3::Z);
        assert!(!gate.cross(origin + DVec3::Z * 203.));
        assert!(gate.cross(origin + DVec3::Z * 17_000.));
        assert!(gate.cross(origin));
        assert!(!gate.cross(origin + DVec3::X * 120. + DVec3::Z * 380.));
        assert!(!gate.cross(origin + DVec3::X * 120.));
    }
}

#[cfg(test)]
mod pixel_tests {
    use super::*;
    #[test]
    fn only_the_active_pixel_pilot_can_request_the_checkpoint() {
        use crate::space::{FlightMode, ShipState};
        let mut app = App::new();
        app.init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<ShipState>()
            .init_resource::<Crossing>()
            .init_resource::<crate::ui::UiState>()
            .init_resource::<Assets<Mesh>>()
            .init_resource::<Assets<Lens>>()
            .add_message::<crate::ui::SaveEvent>()
            .insert_resource(FlightMode::Planet)
            .add_systems(Update, pixel);
        app.world_mut()
            .spawn(crate::player::Player::new(crate::data::Difficulty::Normal));
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::KeyI);
        app.update();
        assert!(app.world().resource::<Crossing>().gate.is_none());
        app.insert_resource(FlightMode::Space);
        app.update();
        assert!(app.world().resource::<Crossing>().gate.is_some());
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .reset_all();
        {
            let mut ship = app.world_mut().resource_mut::<ShipState>();
            let forward = crate::space::ship_forward(ship.yaw, ship.pitch);
            ship.pos += forward.as_dvec3() * 520.;
            ship.pulsing = true;
            ship.speed = 636.;
        }
        app.update();
        assert!(app.world().resource::<Crossing>().pending);
        let ship = app.world().resource::<ShipState>();
        assert!(!ship.pulsing && ship.speed == 0.);
        assert_eq!(
            app.world()
                .resource::<Messages<crate::ui::SaveEvent>>()
                .len(),
            1
        );
        // No acknowledgement from the save writer means no transition.
        app.update();
        assert!(!app.world().resource::<Crossing>().pending);
        assert!(!app.world().contains_resource::<Passport>());
    }
}
