//! The pilot, hatch, boarding path and furnishings all use the same ship frame.
use super::{geometry::*, ship_mesh::Bay, *};
pub(super) const EYE: Vec3 = Vec3::new(0., 0.04, -1.13);
pub(super) const OPEN: f32 = 1.13;
fn ease(t: f32, lo: f32, hi: f32) -> f32 {
    let x = ((t - lo) / (hi - lo)).clamp(0., 1.);
    x * x * x * (x * (x * 6. - 15.) + 10.)
}
pub(crate) fn at_stern(p: &Player, pos: DVec3, yaw: f32) -> bool {
    let (center, turn) = crate::cube::relative(p.pos, pos);
    let d = Quat::from_rotation_y(-yaw - crate::cube::yaw(turn)) * (p.pos - center).as_vec3();
    ramp_reaches(d)
}
pub(super) fn ramp_reaches(d: Vec3) -> bool {
    (3.05..=5.25).contains(&d.z) && d.x.abs() <= 1.35 && (-2.8..=-0.72).contains(&d.y)
}
#[derive(Clone, Copy, Debug)]
pub(crate) struct Boarding {
    offset: Vec3,
    pub(super) site: DVec3,
    pub(super) leaving: bool,
    // Metres outside the sill, negative fraction of the inner passage inside.
    distance: f32,
    lateral: f32,
    inner: Vec2,
    pub(super) closing: bool,
}
impl Boarding {
    pub(super) fn start(p: &Player, ship: &ShipState, bay: Bay) -> (Self, deck::Walker) {
        let (center, turn) = crate::cube::relative(p.pos, ship.pos);
        let yaw = ship.board_yaw + crate::cube::yaw(turn);
        let foot = Quat::from_rotation_y(-yaw) * (p.pos - center).as_vec3();
        let site = ship.pos + (Quat::from_rotation_y(ship.board_yaw) * foot).as_dvec3();
        let mut walker = deck::Walker::default();
        walker.yaw = p.yaw - yaw;
        walker.pitch = p.pitch;
        let mut trip = Self::exit(site, ship, walker);
        trip.leaving = false;
        trip.distance = trip.length(bay);
        (trip, walker)
    }
    pub(super) fn exit(site: DVec3, ship: &ShipState, w: deck::Walker) -> Self {
        let inv = Quat::from_rotation_y(-ship.board_yaw);
        Self {
            offset: inv * (site - ship.pos).as_vec3() + Vec3::Y * crate::player::EYE,
            site,
            inner: w.pos,
            leaving: true,
            distance: -1.,
            lateral: 0.,
            closing: false,
        }
    }
    fn length(self, bay: Bay) -> f32 {
        self.foot().distance(bay.sill()).max(0.001)
    }
    fn foot(self) -> Vec3 {
        self.offset - Vec3::Y * crate::player::EYE
    }
    fn ramp(self, t: f32, bay: Bay) -> Transform {
        let d = self.foot() - bay.sill();
        let phase = t;
        let k = ease(phase, 0.12, 1.03);
        // Extend out of the cassette before lowering onto the landing site.
        // Independent yaw and pitch keep the treads level across the ramp.
        let yaw = d.x.atan2(d.z);
        let pitch = (-d.y).atan2(d.xz().length()) * ease(phase, 0.29, 1.03);
        Transform::from_translation(bay.sill())
            .with_rotation(Quat::from_rotation_y(yaw) * Quat::from_rotation_x(pitch))
            .with_scale(Vec3::new(
                bay.scale.x * 1.57,
                1.,
                (d.length() * k).max(0.001),
            ))
    }
    pub(super) fn tick(
        &mut self,
        timer: &mut f32,
        dt: f32,
        delta: Vec2,
        cancel: bool,
        bay: Bay,
    ) -> f32 {
        if cancel && !self.closing && self.at_start(bay) {
            self.closing = true;
            self.leaving = !self.leaving;
        }
        if self.closing {
            *timer = (*timer - 2.5 * dt).max(0.);
            return 0.;
        }
        *timer = (*timer + dt).min(OPEN);
        if *timer < OPEN {
            return 0.;
        }
        self.advance(delta, bay)
    }
    // The inner segment is measured in fractions of the distance to the
    // aisle. Outside, project motion onto the deployed ramp and its side rail.
    pub(super) fn advance(&mut self, delta: Vec2, bay: Bay) -> f32 {
        if self.closing || delta == Vec2::ZERO {
            return 0.;
        }
        let old = self.eye(bay);
        let length = self.length(bay);
        let inner_len = (bay.sill().xz()
            - bay.point(Vec3::new(self.inner.x, 0., self.inner.y)).xz())
        .length()
        .max(0.01);
        let axis = self.axis(bay);
        let along = delta.dot(axis);
        let side = delta.dot(Vec2::new(axis.y, -axis.x));
        let d = if self.distance < 0. {
            self.distance * inner_len
        } else {
            self.distance
        };
        let next = (d + along).clamp(-inner_len, length);
        self.distance = if next < 0. { next / inner_len } else { next };
        let width = bay.scale.x * 0.45;
        self.lateral = (self.lateral + side).clamp(-width, width);
        // Only walk off the end with deliberate longitudinal input.
        if (next == length && along > 0.0001) || (next == -inner_len && along < -0.0001) {
            self.closing = true;
            self.leaving = next > 0.;
        }
        self.eye(bay).distance(old) / bay.scale.z
    }
    fn axis(self, bay: Bay) -> Vec2 {
        let run = self.foot() - bay.sill();
        // Blend into the straight aisle at the hatch, including short ramps.
        let axis = Vec2::new(run.x, run.z.max(0.15)).normalize();
        Vec2::Y
            .lerp(axis, ease(self.distance, 0., self.length(bay) * 0.5))
            .normalize()
    }
    fn eye(self, bay: Bay) -> Vec3 {
        let sill = bay.sill().with_y(bay.point(Vec3::Y * 0.43).y);
        let inner = bay.point(Vec3::new(self.inner.x, 0.43, self.inner.y));
        let fraction = if self.distance < 0. {
            -self.distance
        } else {
            self.distance / self.length(bay)
        };
        let end = if self.distance < 0. {
            inner
        } else {
            self.offset
        };
        let axis = self.axis(bay);
        let side = Vec3::new(axis.y, 0., -axis.x);
        sill.lerp(end, fraction) + side * self.lateral * (1. - ease(fraction, 0.55, 1.))
    }
    pub(super) fn at_start(self, bay: Bay) -> bool {
        if self.leaving {
            self.distance <= -1.
        } else {
            self.distance >= self.length(bay)
        }
    }
    pub(super) fn camera(self, ship: &ShipState, bay: Bay) -> FlightCamera {
        let walker = ship.deck.expect("an open airlock has a walker");
        let base = Quat::from_rotation_y(ship.board_yaw);
        let eye = self.eye(bay) + Vec3::Y * walker.bob * bay.scale.y;
        FlightCamera::set(
            ship.pos.as_vec3() + base * eye,
            base * ship_quat(walker.yaw, walker.pitch, 0.),
            75.,
        )
    }
}
impl ShipState {
    pub(crate) fn boarding_hint(&self) -> Option<&'static str> {
        let e = self.boarding?;
        Some(if e.closing {
            "收起舷梯 · 气闸闭锁"
        } else if self.seated_t < OPEN {
            "开启气闸 · E 取消"
        } else if e.leaving {
            "WASD 沿舷梯下船 · 鼠标环视 · 可折返"
        } else {
            "WASD 沿舷梯进入船舱 · 鼠标环视 · 可折返"
        })
    }
}
fn ramp_mesh() -> Mesh {
    let mut b = Batch::default();
    let v = Vec3::new;
    let q = Quat::IDENTITY;
    b.block(v(0., -0.053, 0.5), v(1., 0.084, 1.), q, STEEL);
    for j in 0..10 {
        let z = 0.05 + j as f32 * 0.1;
        b.block(v(0., -0.011, z), v(0.86, 0.03, 0.084), q, CARBON);
        for s in [-1., 1.] {
            b.block(v(s * 0.365, 0.007, z), v(0.078, 0.008, 0.058), q, STEEL);
            if j % 3 == 1 {
                rail(
                    &mut b,
                    v(0., 0.011, z - 0.028),
                    v(s * 0.174, 0.011, z + 0.025),
                    0.012,
                    CYAN,
                );
            }
            b.block(
                v(s * 0.465, 0.018, z),
                v(0.069, 0.036, 0.085),
                q,
                if j % 3 == 0 { CYAN } else { AMBER },
            );
        }
    }
    b.finish_interior()
}
pub(super) fn look(cam: &ShipCam) -> Quat {
    Quat::from_euler(EulerRot::YXZ, cam.free_yaw, cam.free_pitch, 0.)
}
pub(super) fn attitude(mode: FlightMode, s: &ShipState) -> Quat {
    let q = ship_quat(s.yaw, s.pitch, s.roll);
    match mode {
        FlightMode::Planet => Quat::from_rotation_y(s.yaw),
        FlightMode::Seated => Quat::from_rotation_y(s.board_yaw),
        FlightMode::Atmo => q * Quat::from_rotation_z(s.cam_roll),
        FlightMode::Space | FlightMode::Warping => {
            q * Quat::from_rotation_z(s.cam_roll + s.vis_bank)
        }
        _ => q,
    }
}
pub(super) fn inside(mode: FlightMode, cam: &ShipCam) -> bool {
    !cam.third && mode.ship_cam() && mode != FlightMode::Station
}

#[derive(Component)]
pub(super) enum Part {
    Shell,
    Ramp,
    Deck,
    Plant(usize),
    Scan,
    Digit(u32),
    Hull,
    Power,
    Horizon,
    Stick,
}

fn rail(batch: &mut Batch, a: Vec3, b: Vec3, width: f32, rgb: u32) {
    let d = b - a;
    batch.block(
        (a + b) * 0.5,
        Vec3::new(width, width, d.length() + 0.002),
        Quat::from_rotation_arc(Vec3::Z, d.normalize()),
        rgb,
    );
}
const DARK: u32 = 0x101927;
const GLASS: u32 = 0x061725;
const SLATE: u32 = 0x233648;
const EDGE: u32 = 0x718599;
fn canopy() -> Batch {
    let mut b = Batch::default();
    let v = Vec3::new;
    let id = Quat::IDENTITY;
    b.block(v(0., 0.784, -1.), v(2.16, 0.18, 0.13), id, DARK);
    b.block(v(0., 0.695, -1.), v(2.1, 0.024, 0.122), id, EDGE);
    b.block(v(0., 0.67, -0.96), v(0.50, 0.083, 0.085), id, SLATE);
    for i in -5..=5 {
        b.block(
            v(i as f32 * 0.036, 0.654, -0.914),
            v(0.022, 0.008, 0.004),
            id,
            if i == 0 { AMBER } else { CYAN },
        );
    }
    for side in [-1., 1.] {
        let p = |x: f32, y: f32, z: f32| v(x * side, y, z);
        let frame = [
            p(0.92, -0.58, -1.01),
            p(1.02, 0.24, -1.06),
            p(0.69, 0.738, -1.01),
        ];
        // Corner gussets, layered inner gasket and illuminated latch handles.
        for joint in [frame[1], frame[2]] {
            let a = joint + Vec3::Z * 0.075;
            b.drum::<8>(a, id, 0.058, 0.018, SLATE);
            b.drum::<8>(a + Vec3::Z * 0.012, id, 0.033, 0.015, DARK);
            b.drum::<6>(a + Vec3::Z * 0.024, id, 0.015, 0.008, EDGE);
        }
        let latch = frame[0].lerp(frame[1], 0.73) + Vec3::Z * 0.076;
        let tilt = Quat::from_rotation_z(-side * 0.12);
        b.block(latch, v(0.064, 0.185, 0.022), tilt, DARK);
        for k in -2..=2 {
            b.block(
                latch + tilt * v(0., k as f32 * 0.029, 0.014),
                v(0.041, 0.012, 0.006),
                tilt,
                if k < 0 { AMBER } else { STEEL },
            );
        }
        for pair in frame.windows(2) {
            rail(&mut b, pair[0], pair[1], 0.089, DARK);
            rail(
                &mut b,
                pair[0] + Vec3::Z * 0.044,
                pair[1] + Vec3::Z * 0.044,
                0.043,
                STEEL,
            );
            let trim = v(-0.046 * side, 0., 0.);
            rail(&mut b, pair[0] + trim, pair[1] + trim, 0.012, EDGE);
        }
        rail(&mut b, frame[1], p(1.33, 0.44, -0.74), 0.072, SLATE);
        rail(
            &mut b,
            p(1.17, -0.49, -1.),
            p(0.63, -0.37, 0.18),
            0.17,
            DARK,
        );
        rail(
            &mut b,
            p(1.19, -0.41, -1.),
            p(0.64, -0.29, 0.18),
            0.026,
            EDGE,
        );
        for j in 0..4 {
            let pt = frame[0].lerp(frame[1], 0.23 + 0.17 * j as f32);
            b.drum::<8>(pt + Vec3::Z * 0.07, id, 0.009, 0.009, EDGE);
        }
    }
    b
}

// The keel reaches y=-0.21 in ship space. Keep the bottom of the
// instruments above it even on the longest bay, without moving the canopy.
fn panel_pose(bay: Bay) -> Transform {
    let mut pose = bay.root();
    pose.scale.y = bay.scale.z * 0.68;
    pose.translation.y += bay.scale.z * 0.108;
    pose
}

fn dashboard(bay: Bay) -> Batch {
    let mut b = Batch::default();
    let v = Vec3::new;
    let id = Quat::IDENTITY;
    // Recessed dash, padded coaming, header, two struts and side consoles.
    b.block(v(0., -0.823, -1.05), v(3.08, 0.55, 0.19), id, DARK);
    b.block(v(0., -0.546, -1.03), v(2.93, 0.041, 0.17), id, bay.trim);
    b.block(v(0., -0.53, -1.02), v(2.9, 0.029, 0.18), id, bay.paint);
    for side in [-1., 1.] {
        let p = |x: f32, y: f32, z: f32| v(x * side, y, z);
        // Recessed shoulders and machined reveal around each display.
        b.loft(
            id,
            &[
                (p(0.566, -0.54, -1.055), 0.73, 0.41, DARK),
                (p(0.566, -0.54, -0.983), 0.63, 0.36, EDGE),
                (p(0.566, -0.54, -0.964), 0.58, 0.324, SLATE),
            ],
        );
        for k in 0..5 {
            b.block(
                p(0.278, -0.52 - 0.028 * k as f32, -0.943),
                v(0.055, 0.012, 0.04),
                id,
                DARK,
            );
        }
        for (z, w, h, c) in [
            (-0.942, 0.53, 0.303, STEEL),
            (-0.917, 0.504, 0.282, DARK),
            (-0.89, 0.424, 0.197, GLASS),
        ] {
            b.block(p(0.571, -0.538, z), v(w, h, 0.041), id, c);
        }
        // Sun hood, indicator cluster and recessed vents above the displays.
        b.block(p(0.57, -0.385, -0.927), v(0.536, 0.022, 0.088), id, SLATE);
        b.block(p(0.57, -0.377, -0.883), v(0.534, 0.005, 0.006), id, EDGE);
        for i in 0..12 {
            b.block(
                p(0.49 + i as f32 * 0.026, -0.412, -0.892),
                v(0.016, 0.019, 0.005),
                id,
                DARK,
            );
        }
        for i in 0..3 {
            b.block(
                p(0.38 + i as f32 * 0.026, -0.412, -0.892),
                v(0.016, 0.009, 0.005),
                id,
                if i == 0 { AMBER } else { CYAN },
            );
        }
        for j in 0..7 {
            let x = 0.40 + j as f32 * 0.056;
            b.block(p(x, -0.655, -0.882), v(0.04, 0.022, 0.04), id, STEEL);
            b.block(
                p(x, -0.649, -0.86),
                v(0.024, 0.004, 0.004),
                id,
                if j == 5 { AMBER } else { CYAN },
            );
        }
        for j in 0..3 {
            let pt = p(0.80, -0.47 - 0.065 * j as f32, -0.887);
            b.drum::<12>(pt, id, 0.022, 0.045, EDGE);
            b.drum::<12>(pt + Vec3::Z * 0.022, id, 0.017, 0.02, DARK);
            b.block(pt + v(0., 0.008, 0.034), v(0.004, 0.014, 0.003), id, AMBER);
        }
        for i in 0..11 {
            b.block(
                p(0.395 + 0.035 * i as f32, -0.47, -0.862),
                v(0.018, if i % 5 == 0 { 0.014 } else { 0.006 }, 0.005),
                id,
                CYAN,
            );
        }
        for j in 0..6 {
            let pt = p(0.91 + j as f32 * 0.053, -0.561, -0.935);
            b.block(pt, v(0.043, 0.09, 0.061), id, STEEL);
            b.block(
                pt + v(0., 0.02, 0.034),
                v(0.025, 0.026, 0.014),
                id,
                if j == 1 { AMBER } else { SLATE },
            );
        }
        // Raised centre instrument binnacle with an artificial horizon.
        rail(
            &mut b,
            p(0.19, -0.354, -0.93),
            p(0.32, -0.56, -0.93),
            0.047,
            STEEL,
        );
        rail(
            &mut b,
            p(0.023, -0.44, -0.833),
            p(0.087, -0.44, -0.833),
            0.008,
            AMBER,
        );
    }
    b.block(v(0., -0.477, -0.973), v(0.41, 0.256, 0.112), id, SLATE);
    b.block(v(0., -0.441, -0.901), v(0.36, 0.157, 0.046), id, GLASS);
    b.block(v(0., -0.35, -0.932), v(0.407, 0.018, 0.096), id, EDGE);
    for i in -3..=3 {
        b.block(
            v(0., -0.44 + i as f32 * 0.019, -0.868),
            v(0.015, 0.003, 0.005),
            id,
            STEEL,
        );
    }
    for i in -4..=4 {
        let x = i as f32 * 0.032;
        b.block(
            v(x, -0.547, -0.865),
            v(0.004, if i % 2 == 0 { 0.012 } else { 0.006 }, 0.004),
            id,
            if i == 0 { AMBER } else { EDGE },
        );
    }
    // Centre flight director, with a bank arc and two reference chevrons.
    for k in -5..=5 {
        let q = Quat::from_rotation_z(k as f32 * 0.245);
        let mark = q * v(0., 0.067, 0.);
        b.block(
            v(mark.x * 1.65, -0.444 + mark.y, -0.858),
            v(0.005, 0.009, 0.004),
            q,
            CYAN,
        );
    }
    for side in [-1., 1.] {
        rail(
            &mut b,
            v(0., -0.453, -0.833),
            v(side * 0.024, -0.44, -0.833),
            0.007,
            AMBER,
        );
        for i in 0..3 {
            let y = -0.511 - i as f32 * 0.047;
            b.block(v(side * 0.732, y, -0.86), v(0.012, 0.019, 0.006), id, EDGE);
        }
    }
    for y in [-0.524, -0.589] {
        b.block(v(0.57, y, -0.867), v(0.337, 0.041, 0.006), id, SLATE);
    }
    for i in 1..10 {
        b.block(
            v(0.41 + i as f32 * 0.032, -0.556, -0.848),
            v(0.004, 0.106, 0.005),
            id,
            GLASS,
        );
    }
    b
}

fn digit(n: u8) -> Batch {
    let mut b = Batch::default();
    let bits = [0x3f, 6, 0x5b, 0x4f, 0x66, 0x6d, 0x7d, 7, 0x7f, 0x6f][n as usize];
    for (i, (x, y)) in [
        (0., 1.),
        (1., 0.5),
        (1., -0.5),
        (0., -1.),
        (-1., -0.5),
        (-1., 0.5),
        (0., 0.),
    ]
    .into_iter()
    .enumerate()
    {
        let size = if x == 0. {
            Vec3::new(0.044, 0.009, 0.004)
        } else {
            Vec3::new(0.009, 0.041, 0.004)
        };
        b.block(
            Vec3::new(x * 0.026, y * 0.052, 0.),
            size,
            Quat::IDENTITY,
            if bits & (1 << i) != 0 { CYAN } else { 0x102b39 },
        );
    }
    b
}

#[derive(Default)]
pub(super) struct Instruments {
    digits: Option<[Handle<Mesh>; 10]>,
}
#[allow(clippy::too_many_arguments)]
pub(super) fn present(
    mut commands: Commands,
    mode: Res<FlightMode>,

    ship: Res<ShipState>,
    asset: Res<ShipAsset>,
    game: Res<SpaceGame>,

    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
    mut instruments: Local<Instruments>,
    time: Res<Time>,
    mut doors: Query<(&ChildOf, &ship_mesh::Door, &mut Transform), Without<Part>>,
    mut parts: Query<(&Part, &mut Transform, &mut Visibility, &mut Mesh3d)>,
) {
    let boarding = ship.boarding.is_some() && *mode == FlightMode::Seated;
    let Some(owner) = asset.entity else { return };
    let bay = Bay::new(&asset.data);
    let phase = if boarding { ship.seated_t } else { 0. };
    let open = ease(phase, 0.32, OPEN);
    // Release the pressure seals before sliding, then reseat after closing.
    let unsealed = ease(phase, 0.12, 0.32);
    for (parent, door, mut tf) in &mut doors {
        if parent.parent() == owner {
            tf.set_if_neq(Transform::from_xyz(
                door.0 * (0.43 + open * 0.89) * bay.scale.x,
                0.,
                -0.042 * bay.scale.z * unsealed,
            ));
        }
    }
    let digits = instruments
        .digits
        .get_or_insert_with(|| std::array::from_fn(|i| meshes.add(digit(i as u8).finish())));
    let pose = panel_pose(bay);
    let deck_view = Visibility::Inherited;
    if parts.is_empty() {
        let mat = mats.add(StandardMaterial {
            unlit: true,
            fog_enabled: false,
            ..default()
        });
        let render = |m: Handle<Mesh>| {
            (
                Mesh3d(m),
                MeshMaterial3d(mat.clone()),
                bevy::light::NotShadowCaster,
                bevy::light::NotShadowReceiver,
            )
        };
        let mut frame = bay.root();
        frame.scale.y = bay.scale.z;
        commands.spawn((
            ChildOf(owner),
            frame,
            render(meshes.add(canopy().finish_interior())),
        ));
        let root = commands
            .spawn((
                Part::Shell,
                ChildOf(owner),
                pose,
                render(meshes.add(dashboard(bay).finish_interior())),
            ))
            .id();
        commands.spawn((
            Part::Ramp,
            ChildOf(owner),
            Transform::default(),
            Visibility::Hidden,
            render(meshes.add(ramp_mesh())),
        ));
        let room = commands
            .spawn((
                Part::Deck,
                ChildOf(owner),
                bay.root(),
                deck_view,
                render(meshes.add(deck::interior(bay))),
            ))
            .id();
        commands.spawn((
            Part::Scan,
            ChildOf(room),
            deck::sweep_pose(time.elapsed_secs()),
            render(meshes.add(deck::sweep_mesh())),
        ));
        for (i, bed) in asset.data.beds.iter().enumerate() {
            commands.spawn((
                Part::Plant(i),
                ChildOf(room),
                deck::plant_pose(i, *bed),
                render(meshes.add(deck::plant(i))),
            ));
        }
        for j in 0..3 {
            commands.spawn((
                Part::Digit(10u32.pow(j)),
                ChildOf(root),
                Transform::from_xyz(-0.48 - 0.09 * j as f32, -0.55, -0.858),
                render(digits[0].clone()),
            ));
        }
        for (kind, y, c) in [(Part::Hull, -0.524, CYAN), (Part::Power, -0.589, AMBER)] {
            let mut bar = Batch::default();
            bar.block(
                Vec3::X * 0.16,
                Vec3::new(0.32, 0.026, 0.005),
                Quat::IDENTITY,
                c,
            );
            commands.spawn((
                kind,
                ChildOf(root),
                Transform::from_xyz(0.41, y, -0.858).with_scale(Vec3::new(0.001, 1., 1.)),
                render(meshes.add(bar.finish())),
            ));
        }
        let mut line = Batch::default();
        line.block(
            Vec3::ZERO,
            Vec3::new(0.144, 0.004, 0.003),
            Quat::IDENTITY,
            CYAN,
        );
        commands.spawn((
            Part::Horizon,
            ChildOf(root),
            Transform::from_xyz(0., -0.44, -0.849),
            render(meshes.add(line.finish())),
        ));
        let mut stick = Batch::default();
        for j in 0..4 {
            stick.drum::<12>(
                Vec3::Y * (0.016 * j as f32),
                Quat::from_rotation_x(std::f32::consts::FRAC_PI_2),
                0.075 - 0.009 * j as f32,
                0.013,
                DARK,
            );
        }
        stick.block(
            Vec3::Y * 0.085,
            Vec3::new(0.062, 0.182, 0.062),
            Quat::from_rotation_x(-0.08),
            SLATE,
        );
        stick.block(
            Vec3::Y * 0.171,
            Vec3::new(0.087, 0.062, 0.076),
            Quat::IDENTITY,
            STEEL,
        );
        stick.drum::<10>(
            Vec3::new(0.018, 0.176, 0.041),
            Quat::IDENTITY,
            0.015,
            0.01,
            AMBER,
        );
        for i in 0..3 {
            stick.block(
                Vec3::new(0., 0.136 + i as f32 * 0.014, 0.041),
                Vec3::new(0.041, 0.005, 0.005),
                Quat::IDENTITY,
                DARK,
            );
        }
        commands.spawn((
            Part::Stick,
            ChildOf(root),
            Transform::from_xyz(0.207, -0.58, -0.608),
            render(meshes.add(stick.finish())),
        ));
        return;
    }
    let power = if boarding {
        ease(phase, 0.32, OPEN)
    } else {
        1.
    };
    for (part, mut tf, mut vis, mut mesh) in &mut parts {
        match *part {
            Part::Ramp => {
                if let Some(e) = ship.boarding {
                    tf.set_if_neq(e.ramp(ship.seated_t, bay));
                    vis.set_if_neq(Visibility::Inherited);
                } else {
                    vis.set_if_neq(Visibility::Hidden);
                }
            }
            Part::Scan => {
                if ship.deck.is_some() {
                    tf.set_if_neq(deck::sweep_pose(time.elapsed_secs()));
                }
            }
            Part::Plant(i) => {
                tf.set_if_neq(deck::plant_pose(i, asset.data.beds[i]));
            }
            Part::Deck => {
                vis.set_if_neq(deck_view);
            }
            Part::Shell => {
                vis.set_if_neq(Visibility::Inherited);
                tf.set_if_neq(pose);
            }
            Part::Digit(div) => {
                let speed = ship.speed.abs().round().min(999.) as u32;
                let n = if power < 1. { 8 } else { speed / div % 10 };
                if mesh.0 != digits[n as usize] {
                    mesh.0 = digits[n as usize].clone();
                }
            }
            Part::Hull => tf.scale.x = (power * ship.hp / ship.hp_max.max(0.1)).clamp(0.001, 1.),
            Part::Power => {
                let charge = if *mode == FlightMode::Seated {
                    game.fuel_loaded as f32
                } else {
                    ship.pulse_charge
                };
                tf.scale.x = (power * charge).clamp(0.001, 1.);
            }
            Part::Horizon => {
                tf.rotation = Quat::from_rotation_z(-ship.roll - ship.cam_roll - ship.vis_bank);
                tf.translation.y = -0.44 - ship.pitch.sin() * 0.023;
            }
            Part::Stick => {
                tf.rotation = Quat::from_rotation_z((ship.roll + ship.vis_bank).sin() * 0.28)
                    * Quat::from_rotation_x(ship.pitch.sin() * 0.18)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn boarding_matches_ground_and_entry_eyes() {
        let mut p = Player::new(data::Difficulty::Normal);
        let mut ship = ShipState {
            pos: DVec3::new(96., 48., 96.),
            yaw: 1.2,
            board_yaw: 1.2,
            ..default()
        };
        p.pos =
            ship.pos + (Quat::from_rotation_y(ship.yaw) * Vec3::new(0.45, -1.25, 4.)).as_dvec3();
        assert!(at_stern(&p, ship.pos, ship.yaw));
        p.yaw = -1.8;
        let bay = Bay::new(&default());
        let (mut entry, walker) = Boarding::start(&p, &ship, bay);
        ship.deck = Some(walker);
        let initial = entry.camera(&ship, bay);
        assert!(initial.pos.distance(p.eye64().as_vec3()) < 1e-4);
        assert!(initial.rot.dot(ship_quat(p.yaw, p.pitch, 0.)).abs() > 0.99999);
        for _ in 0..600 {
            entry.tick(&mut ship.seated_t, 0.1, Vec2::ZERO, false, bay);
        }
        assert_eq!(entry.camera(&ship, bay).pos, initial.pos);
        assert!(!entry.closing);
        for _ in 0..200 {
            entry.advance(-Vec2::Y * 0.1, bay);
        }
        assert!(entry.closing && !entry.leaving);
        let pilot = entry.camera(&ship, bay);
        let cam = ShipCam {
            third: false,
            ..default()
        };
        let (offset, rot) = walker.pose();
        let q = attitude(FlightMode::Seated, &ship);
        assert!(
            pilot
                .pos
                .distance(ship.pos.as_vec3() + q * bay.point(offset))
                < 1e-4
        );
        assert!(pilot.rot.dot(q * rot).abs() > 0.99999);
        assert!(!inside(FlightMode::Station, &cam));
        assert!(inside(FlightMode::Atmo, &cam));
    }
    #[test]
    fn opening_and_waiting_never_walk_and_a_partial_crossing_can_reverse() {
        let mut p = Player::new(data::Difficulty::Normal);
        let ship = ShipState {
            pos: DVec3::splat(96.),
            ..default()
        };
        p.pos = ship.pos + DVec3::new(0., -1.25, 4.5);
        let bay = Bay::new(&default());
        let (mut trip, walker) = Boarding::start(&p, &ship, bay);
        let mut timer = 0.;
        let start = trip.eye(bay);
        for _ in 0..10 {
            assert_eq!(trip.tick(&mut timer, 0.1, -Vec2::Y * 0.1, false, bay), 0.);
        }
        assert_eq!(trip.eye(bay), start);
        trip.tick(&mut timer, 0.1, Vec2::ZERO, true, bay);
        assert!(trip.closing && trip.leaving);
        let (mut trip, _) = Boarding::start(&p, &ship, bay);
        timer = OPEN;
        for _ in 0..4 {
            trip.tick(&mut timer, 0.1, -Vec2::Y * 0.1, false, bay);
        }
        let stop = trip.eye(bay);
        assert!(stop.distance(start) > 0.1);
        for _ in 0..100 {
            trip.tick(&mut timer, 0.1, Vec2::ZERO, false, bay);
        }
        assert_eq!(trip.eye(bay), stop);
        for _ in 0..8 {
            trip.tick(&mut timer, 0.1, Vec2::Y * 0.1, false, bay);
        }
        assert!(trip.closing && trip.leaving);
        assert!(trip.eye(bay).distance(start) < 1e-5);
        let mut out = Boarding::exit(trip.site, &ship, walker);
        timer = OPEN;
        for _ in 0..4 {
            out.tick(&mut timer, 0.1, Vec2::Y * 0.1, false, bay);
        }
        for _ in 0..8 {
            out.tick(&mut timer, 0.1, -Vec2::Y * 0.1, false, bay);
        }
        assert!(out.closing && !out.leaving);
        assert!(out.eye(bay).distance(bay.point(walker.pose().0)) < 1e-5);
    }
    #[test]
    fn ramp_meets_ground_and_passes_through_every_airlock() {
        let mut player = Player::new(data::Difficulty::Normal);
        let ship = ShipState {
            pos: DVec3::splat(96.),
            ..default()
        };
        for &(model, _) in data::SHIP_MODEL_NAMES {
            for class in data::SHIP_CLASSES {
                let bay = Bay::new(&ShipData {
                    model: model.into(),
                    cls: class.key.into(),
                    ..default()
                });
                for x in [-1.3, 0., 1.3] {
                    player.pos = ship.pos + DVec3::new(x, -1.25, 3.7);
                    let (mut path, walker) = Boarding::start(&player, &ship, bay);
                    let ramp = path.ramp(1.5, bay);
                    assert!(ramp.translation.distance(bay.sill()) < 1e-5);
                    assert!((ramp.rotation * Vec3::X).y.abs() < 1e-6);
                    assert!(path.ramp(0.54, bay).scale.z < ramp.scale.z);
                    assert!(ramp.transform_point(Vec3::Z).distance(path.foot()) < 1e-5);
                    let mut crossed = false;
                    for _ in 0..400 {
                        path.advance(-Vec2::Y * 0.02, bay);
                        let eye = path.eye(bay);
                        if (eye.z - bay.sill().z).abs() < 0.06 && path.distance.abs() < 0.05 {
                            crossed = true;
                            assert!(eye.x.abs() < bay.scale.x * 0.75);
                            assert!(eye.y < bay.point(Vec3::Y).y);
                        }
                    }
                    assert!(path.closing && !path.leaving);
                    let mut reverse = Boarding::exit(path.site, &ship, walker);
                    for _ in 0..400 {
                        reverse.advance(Vec2::Y * 0.02, bay);
                    }
                    assert!(reverse.closing && reverse.leaving);
                    assert!(reverse.eye(bay).distance(path.offset) < 1e-5);
                    assert!(crossed);
                }
            }
        }
    }
    #[test]
    fn cockpit_mesh_and_all_speed_digits_have_valid_faces() {
        assert_geometry(&canopy().finish_interior(), Vec3::splat(3.));
        for &(model, _) in data::SHIP_MODEL_NAMES {
            let bay = Bay::new(&ShipData {
                model: model.into(),
                ..default()
            });
            assert!(
                panel_pose(bay)
                    .transform_point(Vec3::new(0., -0.67, -0.86))
                    .y
                    > -0.21
            );
        }
        assert_geometry(&dashboard(Bay::new(&default())).finish(), Vec3::splat(3.));
        for i in 0..10 {
            assert_geometry(&digit(i).finish(), Vec3::splat(0.1));
        }
    }
}
