//! Interior coordinates are metres, relative to the seated pilot's eyes.
//! Scale the complete interior and eye displacement together to fit the hull.
use super::{geometry::*, *};

const START: Vec2 = Vec2::new(0., 4.38);
const TRANSIT: f32 = 0.75;
#[derive(Clone, Copy, Debug)]
pub(crate) struct Walker {
    pub(super) pos: Vec2,
    pub(super) yaw: f32,
    pub(super) pitch: f32,
    stride: f32,
    pub(super) bob: f32,
    transition: Option<bool>,
    progress: f32,
}
impl Default for Walker {
    fn default() -> Self {
        Self {
            pos: START,
            yaw: 0.,
            pitch: -0.13,
            stride: 0.,
            bob: 0.,
            transition: None,
            progress: 0.,
        }
    }
}
impl Walker {
    pub(super) fn rise() -> Self {
        Self {
            pos: Vec2::new(0.84, 0.96),
            yaw: 0.64,
            pitch: -0.27,
            transition: Some(false),
            progress: 1.,
            ..default()
        }
    }
    pub(super) fn near_chair(self) -> bool {
        self.pos.distance(Vec2::new(0., 0.19)) < 1.36
    }
    pub(super) fn at_exit(self) -> bool {
        self.pos.y >= 4.12 && self.pos.x.abs() < 1.05
    }
    pub(super) fn sit(&mut self) {
        self.transition = Some(true);
    }
    pub(super) fn busy(self) -> bool {
        self.transition.is_some()
    }
    pub(super) fn hint(self) -> &'static str {
        match self.transition {
            Some(true) => "正在入座 · 仪表自检",
            Some(false) => "正在离座",
            None if self.near_chair() => "E 坐上驾驶座",
            None if self.at_exit() => "WASD 舱内行走 · 鼠标环视 · E 开门下船",
            _ => "前方驾驶座 · 后方气闸",
        }
    }
    pub(super) fn pose(self) -> (Vec3, Quat) {
        let t = self.progress;
        let t = t * t * t * (10. + t * (6. * t - 15.));
        let p = Vec3::new(self.pos.x, 0.43 + self.bob, self.pos.y);
        // Step around the backrest and lower into the cushion from one side.
        let side = if self.pos.x < 0. { -1. } else { 1. };
        // Keep the eyes above the headrest until clear of the side bolsters.
        // Start the descent only after pivoting towards the instrument panel.
        let reach = Vec3::new(0.93 * side, 0.53, self.pos.y.clamp(0., 0.72));
        let pivot = Vec3::new(0.58 * side, 0.46, -0.29);
        let eye = p * (1. - t).powi(3)
            + reach * (3. * (1. - t).powi(2) * t)
            + pivot * (3. * (1. - t) * t * t);
        let lean = 4. * t * (1. - t);
        let rot = ship_quat(self.yaw, self.pitch, 0.).slerp(Quat::IDENTITY, t)
            * Quat::from_rotation_x(-0.098 * lean)
            * Quat::from_rotation_z(-0.038 * side * lean);
        (eye, rot)
    }
    fn allowed(p: Vec2) -> bool {
        // Body radius is included in these clearances. The side bays start
        // behind the windshield, with a wider aisle between the two ribs.
        let x = p.x.abs();
        let z = p.y;
        if !(-0.43..=5.02).contains(&z) || x > 1.69 {
            return false;
        }
        if z < 0.74 && (x < 0.66 || x > 1.21) {
            return false;
        }
        if (0.68..2.15).contains(&z) && x > 1.05 {
            return false;
        }
        if (2.15..3.86).contains(&z) && x > 1.17 {
            return false;
        }
        if z >= 3.86 && x > 1.02 {
            return false;
        }
        true
    }
    fn advance(&mut self, delta: Vec2) -> f32 {
        let start = self.pos;
        let steps = (delta.length() / 0.06).ceil().max(1.) as usize;
        for _ in 0..steps {
            for i in 0..2 {
                let mut next = self.pos;
                next[i] += delta[i] / steps as f32;
                if Self::allowed(next) {
                    self.pos = next;
                }
            }
        }
        self.pos.distance(start)
    }
    fn tick_transition(&mut self, dt: f32) -> bool {
        let Some(sit) = self.transition else {
            return false;
        };
        self.progress =
            (self.progress + if sit { dt / TRANSIT } else { -dt / TRANSIT }).clamp(0., 1.);
        if self.progress == 0. && !sit {
            self.transition = None;
        }
        sit && self.progress == 1.
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Facility {
    Navigation,
    Medicine,
    Garden,
    Locker,
}
impl Facility {
    pub fn title(self) -> &'static str {
        match self {
            Self::Navigation => "导航台",
            Self::Medicine => "医疗箱",
            Self::Garden => "水培种植区",
            Self::Locker => "储物柜",
        }
    }
}
impl Walker {
    // Select by facing as well as reach. The cargo crates and rear lockers
    // are two access points to the same hold, including when swapping ships.
    pub(crate) fn facility(self) -> Option<Facility> {
        if self.busy() {
            return None;
        }
        let dir = Vec2::new(-self.yaw.sin(), -self.yaw.cos());
        let mut best = None;
        let mut score = 0.68;
        for (x, z, f) in [
            (-1.38, 3., Facility::Navigation),
            (1.41, 1.46, Facility::Medicine),
            (1.41, 3., Facility::Garden),
            (-1.42, 4.64, Facility::Locker),
            (1.41, 4.65, Facility::Locker),
        ] {
            let delta = Vec2::new(x, z) - self.pos;
            if delta.length() > 1.72 || delta.y.abs() > 0.84 {
                continue;
            }
            let facing = delta.normalize_or_zero().dot(dir);
            if facing > score {
                best = Some(f);
                score = facing;
            }
        }
        best
    }
    pub(crate) fn prompt(self, airborne: bool) -> String {
        if let Some(f) = self.facility() {
            return format!("E 使用{}", f.title());
        }
        if airborne && self.at_exit() && !self.busy() {
            return "气闸已锁定 · 降落后才能下船".into();
        }
        if airborne && !self.busy() && !self.near_chair() {
            return "前方驾驶座 · 面向设备按 E 使用".into();
        }
        self.hint().into()
    }
}
pub(super) fn return_to_controls(ship: &mut ShipState, ui: &mut UiState) {
    if ship.deck.take().is_some() && matches!(ui.panel, Panel::Facility(_) | Panel::GalaxyMap) {
        ui.close_panel();
    }
}

pub(super) fn interact(
    mut keys: ResMut<ButtonInput<KeyCode>>,
    mode: Res<FlightMode>,
    mut ship: ResMut<ShipState>,
    mut view: ResMut<ShipCam>,
    mut ui: ResMut<UiState>,
    mut player: Query<&mut Player>,
    console: Option<Res<crate::horizon_bridge::HorizonConsoleUi>>,
    mut commands: Commands,
    sfx: Res<crate::audio::Sfx>,
) {
    if !mode.allows_cabin()
        || !keys.just_pressed(KeyCode::KeyE)
        || ui.locked()
        || ship.boarding.is_some()
        || console.is_some_and(|c| c.open)
    {
        return;
    }
    let Ok(mut p) = player.single_mut() else {
        return;
    };
    if p.dead {
        return;
    }
    if let Some(f) = ship.deck.and_then(Walker::facility) {
        ui.panel = Panel::Facility(f);
    } else if mode.flight_input() {
        if let Some(w) = ship.deck.as_mut() {
            if w.busy() {
                return;
            }
            if w.near_chair() {
                w.sit();
            } else {
                p.toast(w.prompt(true));
                return;
            }
        } else {
            ship.pulsing = false;
            ship.pulse_charge = 0.;
            // Hover in atmosphere. Course hold is safe only in orbital space.
            ship.speed = if *mode == FlightMode::Atmo {
                0.
            } else {
                ship.speed.clamp(0., MAX_SPEED)
            };
            ship.deck = Some(Walker::rise());
            view.third = false;
            view.free_pitch = 0.;
            view.free_yaw = 0.;
            p.toast(if *mode == FlightMode::Atmo {
                "已悬停 · 靠近驾驶椅按 E 重新接管"
            } else {
                "已保持航向 · 靠近驾驶椅按 E 重新接管"
            });
        }
    } else {
        return;
    }
    keys.clear_just_pressed(KeyCode::KeyE);
    crate::audio::play(&mut commands, sfx.click.clone(), 0.4, None);
}

pub(super) fn grow(time: Res<Time>, mut asset: ResMut<ShipAsset>, ui: Res<UiState>) {
    if ui.panel == Panel::Pause || !asset.data.beds.iter().flatten().any(|c| c.progress() < 1.) {
        return;
    }
    for crop in asset.data.beds.iter_mut().flatten() {
        crop.seconds = (crop.seconds + time.delta_secs()).min(crop.kind.cycle());
    }
}

pub(super) fn walk(
    asset: Option<Res<ShipAsset>>,
    time: Res<Time>,
    mut ship: ResMut<ShipState>,
    mode: Res<FlightMode>,
    keys: Res<ButtonInput<KeyCode>>,
    motion: Res<AccumulatedMouseMotion>,
    settings: Option<Res<save::Settings>>,
    ui: Res<UiState>,
    console: Option<Res<crate::horizon_bridge::HorizonConsoleUi>>,
    mut commands: Commands,
    sfx: Res<crate::audio::Sfx>,
) {
    if !mode.allows_cabin() || ui.locked() || console.is_some_and(|c| c.open) {
        return;
    }
    let ship = &mut *ship;
    let Some(w) = ship.deck.as_mut() else { return };
    let dt = time.delta_secs().min(0.1);
    if w.busy() {
        if w.tick_transition(dt) {
            ship.deck = None;
            crate::audio::play(&mut commands, sfx.click.clone(), 0.4, None);
        }
        return;
    }
    if motion.delta.is_finite() {
        let d = motion.delta * 0.0035 * crate::player::effective_mouse_sens(settings.as_deref());
        w.yaw = crate::tween::wrap_angle(w.yaw - d.x);
        w.pitch = (w.pitch - d.y).clamp(-1.37, 1.37);
    }
    let key = |k| keys.pressed(k) as i32 as f32;
    let dir = Vec2::new(
        key(KeyCode::KeyD) - key(KeyCode::KeyA),
        key(KeyCode::KeyS) - key(KeyCode::KeyW),
    )
    .normalize_or_zero();
    let delta = Vec2::from_angle(-w.yaw).rotate(dir) * (2.16 * dt);
    let distance = if let Some(trip) = &mut ship.boarding {
        let Some(asset) = asset else { return };
        let bay = ship_mesh::Bay::new(&asset.data);
        trip.tick(
            &mut ship.seated_t,
            dt,
            delta * bay.scale.z,
            keys.just_pressed(KeyCode::KeyE),
            bay,
        )
    } else {
        w.advance(delta)
    };
    let last = w.stride;
    w.stride += distance;
    w.bob = (w.stride * 9.6).sin() * 0.018 * (distance / 0.05).min(1.);
    if (last / 0.65).floor() != (w.stride / 0.65).floor() {
        crate::audio::play(&mut commands, sfx.step.clone(), 0.23, Some(0.86));
    }
}

const INK: u32 = 0x101928;
const BLUE: u32 = 0x253951;
const RIM: u32 = 0x849daf;
const IVORY: u32 = 0xd9e1df;
const WHITE: u32 = 0xdcfeff;
const ORANGE: u32 = 0xef6826;
const GOLD: u32 = 0xffbd60;
const MINT: u32 = 0x52ffd2;
const RED: u32 = 0xf34147;
const ID: Quat = Quat::IDENTITY;
const V: fn(f32, f32, f32) -> Vec3 = Vec3::new;
fn plate(b: &mut Batch, p: Vec3, size: Vec3, c: u32) {
    b.block(p, size, ID, c);
}
fn bar(b: &mut Batch, a: Vec3, end: Vec3, w: f32, c: u32) {
    let d = end - a;
    b.block(
        a + d * 0.5,
        V(w, w, d.length() + 0.002),
        Quat::from_rotation_arc(Vec3::Z, d.normalize()),
        c,
    );
}
pub(super) fn interior(bay: ship_mesh::Bay) -> Mesh {
    let mut b = Batch::default();
    let m = &mut b;
    // Pressure shell, removable tread plates and recessed strip lighting.
    plate(m, V(0., -1.21, 2.18), V(4.24, 0.14, 6.92), INK);
    plate(m, V(0., 1.33, 2.18), V(3.48, 0.105, 6.92), BLUE);

    plate(m, V(0., -0.84, -1.2), V(4.2, 0.74, 0.18), CARBON);
    plate(m, V(0., 1.02, -1.19), V(3.61, 0.56, 0.18), BLUE);
    for i in 0..10 {
        let z = -0.9 + i as f32 * 0.67;
        plate(
            m,
            V(0., -1.14, z),
            V(1.22, 0.056, 0.647),
            if i % 2 == 0 { 0x43566a } else { 0x39495b },
        );
        for j in -2..=2 {
            plate(
                m,
                V(0., -1.11, z + j as f32 * 0.093),
                V(0.78, 0.006, 0.015),
                CARBON,
            );
        }
        plate(m, V(0., 1.201, z), V(1.25, 0.066, 0.645), STEEL);
        for side in [-1., 1.] {
            let x = |a: f32| side * a;
            plate(m, V(x(1.34), -1.14, z), V(1.36, 0.05, 0.645), BLUE);
            plate(
                m,
                V(x(0.644), -1.11, z),
                V(0.028, 0.024, 0.56),
                if i >= 8 { GOLD } else { CYAN },
            );
            for k in [-1., 1.] {
                m.drum::<6>(
                    V(x(0.53), -1.108, z + k * 0.24),
                    Quat::from_rotation_x(std::f32::consts::FRAC_PI_2),
                    0.027,
                    0.014,
                    INK,
                );
            }
            plate(m, V(x(0.76), 1.195, z), V(0.226, 0.116, 0.645), INK);
            plate(m, V(x(0.76), 1.13, z), V(0.126, 0.02, 0.49), WHITE);
            plate(m, V(x(1.29), 1.2, z), V(0.792, 0.106, 0.644), RIM);
        }
    }
    for s in [-1., 1.] {
        let p = |x: f32, y, z| V(x * s, y, z);
        plate(m, p(2.07, 0., 2.2), V(0.15, 2.27, 6.9), BLUE);
        // Sloped lining behind the conduit runs under the rounded shoulders.
        m.block(
            p(1.86, 1.14, 2.18),
            V(0.57, 0.09, 6.9),
            Quat::from_rotation_z(-s * 0.58),
            BLUE,
        );
        plate(m, p(1.7, 0.15, -1.2), V(0.8, 1.45, 0.2), CARBON);
        bar(m, p(1.43, -0.51, -1.03), p(1.08, 0.81, -1.03), 0.15, RIM);
        // Chamfered structural ribs, inlaid fasteners and overhead conduits.
        for z in [-1., 0.84, 2.14, 3.86, 5.36] {
            let path = [
                p(1.65, -1.12, z),
                p(1.93, -0.75, z),
                p(1.93, 0.69, z),
                p(1.42, 1.18, z),
                p(0., 1.18, z),
            ];
            for ends in path.windows(2) {
                bar(m, ends[0], ends[1], 0.141, INK);
                bar(
                    m,
                    ends[0] + Vec3::Z * 0.064,
                    ends[1] + Vec3::Z * 0.064,
                    0.091,
                    RIM,
                );
            }
            for t in [0.2, 0.8] {
                m.drum::<8>(
                    path[2].lerp(path[3], t) + Vec3::Z * 0.119,
                    ID,
                    0.027,
                    0.02,
                    INK,
                );
            }
        }
        for (x, y, r, c) in [
            (1.56, 0.994, 0.052, ORANGE),
            (1.67, 0.899, 0.039, CYAN),
            (1.75, 0.81, 0.051, STEEL),
        ] {
            m.drum::<12>(p(x, y, 2.24), ID, r, 6.35, c);
            for z in [0., 1.44, 2.99, 4.68] {
                m.drum::<12>(p(x, y, z), ID, r + 0.014, 0.069, INK);
            }
        }
        // Front consoles with slanted switch banks.
        plate(m, p(1.71, -0.81, -0.1), V(0.57, 0.67, 1.74), STEEL);
        plate(m, p(1.68, -0.48, -0.1), V(0.63, 0.08, 1.74), INK);
        for i in 0..12 {
            let z = -0.81 + i as f32 * 0.127;
            plate(
                m,
                p(1.58, -0.42, z),
                V(0.16, 0.063, 0.088),
                if i % 4 == 0 { ORANGE } else { RIM },
            );
            plate(m, p(1.78, -0.42, z), V(0.09, 0.046, 0.076), CYAN);
        }
        // Two bays on each side of the aisle.
        for (z, len) in [(1.45, 1.22), (3., 1.61), (4.7, 1.48)] {
            plate(m, p(1.72, -0.78, z), V(0.51, 0.72, len), STEEL);
            plate(m, p(1.45, -0.8, z), V(0.045, 0.46, len - 0.09), RIM);
            plate(m, p(1.42, -0.72, z), V(0.023, 0.065, 0.35), INK);
            plate(m, p(1.424, -1.065, z), V(0.042, 0.028, len - 0.18), CYAN);
            plate(
                m,
                p(1.72, 0.89, z),
                V(0.47, 0.265, len),
                if matches!(
                    bay.frame,
                    ship_mesh::Frame::Striker | ship_mesh::Frame::Insurgent
                ) {
                    bay.paint
                } else {
                    IVORY
                },
            );
            plate(
                m,
                p(1.48, 0.84, z),
                V(0.041, 0.048, len - 0.05),
                if s < 0. { bay.trim } else { bay.paint },
            );
            plate(m, p(1.68, 0.74, z), V(0.25, 0.026, len - 0.18), WHITE);
        }
        for z in [0.84, 2.14, 3.86, 5.36] {
            plate(m, p(1.66, -0.1, z), V(0.59, 1.97, 0.098), CARBON);
            plate(m, p(1.365, -0.1, z), V(0.086, 1.92, 0.085), RIM);
            plate(m, p(1.311, 0.35, z), V(0.023, 0.47, 0.044), WHITE);
        }
    }
    service_panels(m, bay.trim);
    chair(m, bay.trim);
    equipment(m);
    fittings(m, bay);
    b.finish_interior()
}
// Recessed service panels and folding braces stay against the shell,
// outside the walking corridor and the boarding path.
fn service_panels(m: &mut Batch, trim: u32) {
    let axis = Quat::from_rotation_y(std::f32::consts::FRAC_PI_2);
    for s in [-1., 1.] {
        let p = |x: f32, y, z| V(s * x, y, z);
        for z in [-0.54, 0.32] {
            plate(m, p(1.978, 0.18, z), V(0.045, 1.17, 0.796), INK);
            plate(m, p(1.942, 0.185, z), V(0.039, 1.096, 0.748), STEEL);
            plate(m, p(1.914, 0.185, z), V(0.025, 1.011, 0.682), BLUE);
            for j in 0..6 {
                plate(
                    m,
                    p(1.892, 0.33 + 0.049 * j as f32, z),
                    V(0.024, 0.032, 0.465),
                    INK,
                );
                plate(
                    m,
                    p(1.875, 0.342 + 0.049 * j as f32, z),
                    V(0.019, 0.009, 0.464),
                    RIM,
                );
            }
            plate(m, p(1.887, 0.192, z), V(0.04, 0.033, 0.53), trim);
            for end in [-1., 1.] {
                let a = p(1.87, -0.231, z + end * 0.265);
                let b = p(1.83, 0.092, z + end * 0.115);
                bar(m, a, b, 0.057, INK);
                bar(m, a.lerp(b, 0.42), b, 0.039, RIM);
                for pivot in [a, b] {
                    m.drum::<10>(pivot, axis, 0.053, 0.088, STEEL);
                    m.drum::<6>(pivot - Vec3::X * s * 0.047, axis, 0.026, 0.021, IVORY);
                }
            }
        }
        for z in [0.84, 2.14, 3.86, 5.36] {
            let joint = p(1.308, 0.758, z);
            bar(m, joint, p(0.928, 1.113, z), 0.092, INK);
            bar(
                m,
                joint + V(0., 0., 0.05),
                p(0.928, 1.113, z + 0.05),
                0.037,
                RIM,
            );
            m.drum::<12>(joint, ID, 0.089, 0.127, STEEL);
            m.drum::<8>(joint, ID, 0.054, 0.141, trim);
            m.drum::<6>(joint, ID, 0.027, 0.148, INK);
        }
        for z in [1.45, 3., 4.7] {
            plate(m, p(1.348, 0.891, z), V(0.046, 0.165, 1.02), INK);
            plate(m, p(1.318, 0.896, z), V(0.023, 0.113, 0.974), STEEL);
            plate(m, p(1.301, 0.895, z), V(0.018, 0.034, 0.71), WHITE);
            for dz in [-0.441, 0.441] {
                plate(m, p(1.3, 0.895, z + dz), V(0.019, 0.074, 0.041), trim);
            }
        }
    }
    for z in [0.44, 1.78, 3.12, 4.46] {
        plate(m, V(0., 1.153, z), V(0.82, 0.038, 0.5), INK);
        for k in -3..=3 {
            plate(
                m,
                V(0., 1.125, z + k as f32 * 0.063),
                V(0.718, 0.024, 0.029),
                BLUE,
            );
        }
    }
}

fn chair(b: &mut Batch, trim: u32) {
    let up = Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
    for (y, r, h, c) in [
        (-1.05, 0.46, 0.12, INK),
        (-0.982, 0.4, 0.03, CYAN),
        (-0.82, 0.22, 0.3, STEEL),
    ] {
        b.drum::<16>(V(0., y, 0.05), up, r, h, c);
    }
    plate(b, V(0., -0.66, 0.06), V(0.82, 0.19, 0.78), INK);
    for i in 0..5 {
        plate(
            b,
            V(0., -0.54, -0.21 + i as f32 * 0.106),
            V(0.64, 0.081, 0.099),
            0x925239,
        );
    }
    let lean = Quat::from_rotation_x(0.11);
    // Forged side spars, stitched bolsters and the four-point harness.
    for s in [-1., 1.] {
        let p = |x: f32, y, z| V(s * x, y, z);
        b.loft(
            ID,
            &[
                (p(0.322, -0.51, -0.291), 0.076, 0.051, INK),
                (p(0.311, -0.489, -0.19), 0.109, 0.116, BLUE),
                (p(0.289, -0.48, 0.271), 0.121, 0.149, INK),
            ],
        );
        bar(b, p(0.26, 0.114, 0.241), p(0.162, -0.26, 0.196), 0.059, INK);
        bar(
            b,
            p(0.162, -0.26, 0.196),
            p(0.113, -0.431, 0.123),
            0.058,
            INK,
        );
        b.block(p(0.16, -0.283, 0.18), V(0.077, 0.051, 0.068), lean, RIM);
        b.block(p(0.102, -0.442, 0.115), V(0.083, 0.058, 0.041), lean, trim);
        bar(
            b,
            p(0.222, -0.641, 0.461),
            p(0.316, -0.372, 0.461),
            0.052,
            RIM,
        );
        bar(
            b,
            p(0.316, -0.372, 0.461),
            p(0.31, 0.064, 0.495),
            0.047,
            STEEL,
        );
        bar(b, p(0.31, 0.064, 0.495), p(0.19, 0.177, 0.448), 0.048, RIM);
        b.drum::<12>(p(0.311, -0.365, 0.482), ID, 0.048, 0.025, INK);
        b.drum::<8>(p(0.311, -0.365, 0.498), ID, 0.025, 0.011, trim);
    }
    b.block(V(0., -0.21, 0.31), V(0.716, 0.943, 0.164), lean, BLUE);
    b.block(V(0., -0.19, 0.394), V(0.61, 0.762, 0.064), lean, IVORY);
    b.block(V(0., 0.27, 0.33), V(0.55, 0.29, 0.215), lean, INK);
    plate(b, V(0., 0.275, 0.451), V(0.399, 0.122, 0.036), trim);
    plate(b, V(0., 0.266, 0.477), V(0.23, 0.015, 0.008), GOLD);
    for i in 0..5 {
        b.block(
            V(0., -0.37 + i as f32 * 0.051, 0.428 + i as f32 * 0.0057),
            V(0.34, 0.021, 0.021),
            lean,
            INK,
        );
    }
    for side in [-1., 1.] {
        b.block(
            V(side * 0.315, -0.19, 0.352),
            V(0.081, 0.797, 0.184),
            lean,
            trim,
        );
        plate(
            b,
            V(side * 0.398, -0.416, 0.056),
            V(0.098, 0.32, 0.48),
            BLUE,
        );
        plate(b, V(side * 0.398, -0.24, 0.033), V(0.134, 0.066, 0.56), INK);
        plate(
            b,
            V(side * 0.398, -0.202, -0.137),
            V(0.07, 0.018, 0.12),
            CYAN,
        );
    }
}

fn equipment(b: &mut Batch) {
    let side = Quat::from_rotation_y(std::f32::consts::FRAC_PI_2);
    let up = Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
    // Port navigation station. The display uses a projected orbital chart.
    for (x, h, w, c) in [
        (-1.72, 1.05, 1.52, INK),
        (-1.65, 0.94, 1.4, RIM),
        (-1.62, 0.88, 1.35, 0x062939),
    ] {
        plate(b, V(x, 0.24, 3.), V(0.073, h, w), c);
    }
    let center = V(-1.572, 0.24, 3.15);
    for r in [0.13, 0.24, 0.37] {
        let at = |i: i32| {
            let a = i as f32 * std::f32::consts::TAU / 36.;
            center + V(0., r * a.cos() * 0.76, r * a.sin())
        };
        for i in 0..36 {
            bar(b, at(i), at(i + 1), 0.008, 0x3099ab);
        }
    }
    for (y, z, r, c) in [
        (0., 0., 0.067, GOLD),
        (0.093, 0.155, 0.025, CYAN),
        (-0.19, -0.27, 0.045, MINT),
        (0.076, -0.07, 0.018, WHITE),
    ] {
        b.drum::<16>(center + V(0.015, y, z), side, r, 0.021, c);
    }
    for i in 0..11 {
        let f = i as f32;
        let width = 0.13 + 0.08 * (f * 2.31).sin();
        plate(
            b,
            V(-1.57, -0.08 + f * 0.061, 2.42 + width / 2.),
            V(0.012, 0.016, width),
            if i % 3 == 0 { GOLD } else { CYAN },
        );
    }
    plate(b, V(-1.62, -0.32, 3.), V(0.66, 0.121, 1.6), INK);
    for i in 0..14 {
        for j in 0..3 {
            plate(
                b,
                V(-1.38 - j as f32 * 0.072, -0.247, 2.48 + i as f32 * 0.077),
                V(0.059, 0.03, 0.061),
                if i == 0 || i == 13 { ORANGE } else { RIM },
            );
        }
    }
    // Recessed compass index and three lit switches under the plotter.
    for j in 0..24 {
        let angle = std::f32::consts::TAU * j as f32 / 24.;
        let major = j % 6 == 0;
        let unit = V(0., angle.cos() * 0.76, angle.sin());
        bar(
            b,
            center + unit * 0.387,
            center + unit * (if major { 0.433 } else { 0.409 }),
            0.009,
            if major { GOLD } else { RIM },
        );
    }
    for z in [2.59, 2.96, 3.33] {
        b.drum::<12>(V(-1.258, -0.32, z), side, 0.044, 0.078, RIM);
        b.drum::<12>(V(-1.214, -0.32, z), side, 0.031, 0.013, MINT);
    }
    // Oxygen bottles with retaining bands and pressure gauges.
    for z in [1.16, 1.49, 1.82] {
        for (y, r, h, c) in [
            (0.04, 0.15, 0.93, IVORY),
            (0.42, 0.154, 0.13, ORANGE),
            (-0.17, 0.154, 0.064, BLUE),
            (0.55, 0.076, 0.13, RIM),
        ] {
            b.drum::<16>(V(-1.63, y, z), up, r, h, c);
        }
        b.drum::<16>(V(-1.48, 0.18, z), side, 0.085, 0.045, INK);
        b.drum::<16>(V(-1.45, 0.18, z), side, 0.062, 0.019, CYAN);
        bar(
            b,
            V(-1.437, 0.18, z),
            V(-1.437, 0.214, z + 0.03),
            0.012,
            INK,
        );
    }
    // First aid cabinet with recessed handles and a bank of sample vials.
    plate(b, V(1.71, 0.21, 1.46), V(0.53, 0.95, 1.18), IVORY);
    plate(b, V(1.43, 0.24, 1.46), V(0.031, 0.52, 0.52), RED);
    for (w, h) in [(0.36, 0.105), (0.105, 0.36)] {
        plate(b, V(1.405, 0.24, 1.46), V(0.02, h, w), WHITE);
    }
    for z in [1.02, 1.9] {
        plate(b, V(1.42, 0.22, z), V(0.08, 0.47, 0.053), STEEL);
    }
    // Sealed ampoules and a cardiogram strip along the cabinet sill.
    plate(b, V(1.393, -0.139, 1.46), V(0.062, 0.172, 0.74), INK);
    for j in 0..4 {
        let z = 1.19 + 0.063 * j as f32;
        b.drum::<8>(
            V(1.361, -0.13, z),
            up,
            0.023,
            0.094,
            if j < 2 { MINT } else { GOLD },
        );
        b.drum::<8>(V(1.361, -0.075, z), up, 0.025, 0.029, RIM);
    }
    let trace = [
        (1.46, 0.),
        (1.54, 0.),
        (1.568, 0.024),
        (1.604, -0.054),
        (1.635, 0.061),
        (1.662, -0.024),
        (1.68, 0.),
        (1.796, 0.),
    ]
    .map(|(z, y)| V(1.352, y - 0.138, z));
    for pair in trace.windows(2) {
        bar(b, pair[0], pair[1], 0.01, MINT);
    }
    // Hydroponic nursery with individual planters and a canopy grow lamp.
    plate(b, V(1.93, 0.13, 3.), V(0.15, 1.13, 1.54), 0x0b3032);
    plate(b, V(1.68, -0.34, 3.), V(0.552, 0.145, 1.55), IVORY);
    plate(b, V(1.65, 0.68, 3.), V(0.41, 0.07, 1.41), MINT);
    // Reflector ribs, nutrient rails and ceramic collars around peat plugs.
    for y in [0.08, 0.41] {
        bar(b, V(1.82, y, 2.28), V(1.82, y, 3.72), 0.033, 0x287373);
    }
    for i in 0..5 {
        let z = 2.27 + i as f32 * 0.36;
        plate(b, V(1.788, 0.247, z), V(0.052, 0.748, 0.062), STEEL);
        plate(b, V(1.754, 0.248, z), V(0.019, 0.568, 0.02), MINT);
    }
    for i in 0..4 {
        let pos = V(1.665, -0.166, 2.45 + i as f32 * 0.36);
        plate(b, V(1.661, 0.628, pos.z), V(0.385, 0.032, 0.28), WHITE);
        b.drum::<10>(pos, up, 0.155, 0.22, IVORY);
        b.drum::<10>(pos - Vec3::Y * 0.067, up, 0.16, 0.064, STEEL);
        b.drum::<10>(pos + Vec3::Y * 0.061, up, 0.159, 0.032, ORANGE);
        b.drum::<12>(pos + Vec3::Y * 0.137, up, 0.122, 0.012, 0x563b29);
        for j in 0..7 {
            let a = j as f32 * 2.4;
            b.drum::<6>(
                pos + V(a.cos() * 0.081, 0.144, a.sin() * 0.081),
                up,
                0.019,
                0.018,
                0x916141,
            );
        }
        b.drum::<10>(pos + Vec3::Y * 0.117, up, 0.163, 0.04, INK);
    }
    // Coolant feed, individual drippers and fill indicators for each pot.
    bar(b, V(1.817, 0.539, 2.32), V(1.817, 0.539, 3.68), 0.047, RIM);
    for i in 0..4 {
        let z = 2.45 + i as f32 * 0.36;
        bar(b, V(1.817, 0.54, z), V(1.669, 0.54, z), 0.032, BLUE);
        b.drum::<8>(V(1.669, 0.512, z), up, 0.027, 0.065, RIM);
        plate(b, V(1.397, -0.342, z), V(0.025, 0.062, 0.206), INK);
        for j in 0..4 {
            plate(
                b,
                V(1.381, -0.342, z - 0.066 + j as f32 * 0.044),
                V(0.011, 0.033, 0.031),
                MINT,
            );
        }
    }
    // Aft lockers and latched orange freight boxes.
    for i in 0..3 {
        let z = 4.16 + i as f32 * 0.48;
        plate(b, V(-1.71, 0.15, z), V(0.54, 1.14, 0.456), IVORY);
        plate(b, V(-1.426, 0.15, z), V(0.044, 0.321, 0.096), CARBON);
        plate(b, V(-1.396, 0.25, z), V(0.03, 0.041, 0.045), MINT);
        for j in 0..4 {
            plate(
                b,
                V(-1.434, 0.46 + j as f32 * 0.044, z),
                V(0.034, 0.017, 0.239),
                INK,
            );
        }
    }
    for i in 0..2 {
        for j in 0..2 {
            let z = 4.3 + i as f32 * 0.712;
            let y = -0.15 + j as f32 * 0.54;
            plate(b, V(1.68, y, z), V(0.54, 0.511, 0.66), ORANGE);
            for dz in [-0.21, 0.21] {
                plate(b, V(1.68, y, z + dz), V(0.59, 0.531, 0.066), INK);
            }
            plate(b, V(1.4, y, z), V(0.063, 0.093, 0.2), IVORY);
        }
    }
}
// One moving batch for the navigation display, independent of its static bezel.
pub(super) fn sweep_mesh() -> Mesh {
    let mut b = Batch::default();
    for (i, c) in [MINT, 0x198689, 0x136477, 0x10405b].into_iter().enumerate() {
        let q = Quat::from_rotation_x(-0.046 * i as f32);
        b.block(q * V(0., 0.168, 0.), V(0.005, 0.165, 0.009), q, c);
    }
    b.finish()
}
pub(super) fn sweep_pose(time: f32) -> Transform {
    Transform::from_xyz(-1.536, 0.24, 3.15).with_rotation(Quat::from_rotation_x(time * 0.85))
}
pub(super) fn plant(i: usize) -> Mesh {
    let mut batch = Batch::default();
    let b = &mut batch;
    for j in 0..9 {
        let a = j as f32 * 2.4 + i as f32;
        let d = V(a.cos(), 0., a.sin());
        let base = Vec3::ZERO;
        let tip = base + d * (0.12 + 0.08 * a.cos()) + Vec3::Y * (0.36 + 0.19 * (2.2 * a).sin());
        let middle = base.lerp(tip, 0.54) + Vec3::Y * 0.061;
        let side = d.cross(Vec3::Y) * 0.052;
        for sign in [1., -1.] {
            b.face(
                &[base, middle + side * sign, tip, middle - side * sign],
                [0x33bb76, 0x87df72, 0x008c6c][j % 3],
            );
        }
        bar(b, base, tip, 0.012, 0x4db854);
    }

    batch.finish_interior()
}
pub(super) fn plant_pose(i: usize, bed: Option<save::Crop>) -> Transform {
    let size = bed.map_or(0.001, |c| 0.22 + 0.78 * c.progress());
    Transform::from_xyz(1.665, -0.026, 2.45 + i as f32 * 0.36).with_scale(Vec3::splat(size))
}
fn fittings(m: &mut Batch, bay: ship_mesh::Bay) {
    use ship_mesh::Frame;
    // Continue the hull stripe through both door jambs and along the aisle.
    for s in [-1., 1.] {
        let p = |x: f32, y, z| V(x * s, y, z);
        plate(m, p(0.92, -0.02, 5.46), V(0.08, 2.14, 0.08), bay.trim);
        plate(m, p(1.51, -0.024, 5.465), V(1.23, 2.32, 0.061), bay.paint);
        plate(m, p(0.988, 0.28, 5.421), V(0.024, 0.62, 0.04), MINT);
        plate(m, p(0.702, -1.105, 2.27), V(0.028, 0.018, 6.56), bay.trim);
        match bay.frame {
            Frame::Prospector => {
                // Industrial grab rails, twin hydraulic lines and hazard collars.
                for z in [0.87, 2.14, 3.86] {
                    bar(m, p(1.24, -0.26, z), p(1.24, 0.57, z), 0.052, ORANGE);
                    for y in [-0.27, 0.58] {
                        plate(m, p(1.31, y, z), V(0.21, 0.066, 0.083), INK);
                    }
                    for y in 0..4 {
                        plate(
                            m,
                            p(1.24, -0.18 + y as f32 * 0.072, z),
                            V(0.061, 0.032, 0.061),
                            GOLD,
                        );
                    }
                }
            }
            Frame::Courier => {
                // Freight lashing rails and overhead baggage compartments.
                for i in 0..5 {
                    let z = 0.14 + i as f32 * 1.08;
                    plate(m, p(1.04, 1.026, z), V(0.49, 0.31, 1.01), IVORY);
                    plate(m, p(0.784, 1.026, z), V(0.042, 0.123, 0.954), bay.paint);
                    plate(m, p(0.749, 1.026, z), V(0.043, 0.056, 0.216), bay.trim);
                    plate(m, p(1., -1.093, z), V(0.17, 0.021, 0.16), RIM);
                    plate(m, p(1., -1.08, z), V(0.11, 0.012, 0.09), INK);
                }
            }
            Frame::Striker => {
                // Swept narrow ribs echo the delta wing.
                for z in [0.84, 2.14, 3.86, 5.33] {
                    bar(m, p(1.32, 0.54, z), p(0.63, 1.14, z - 0.45), 0.124, INK);
                    bar(
                        m,
                        p(1.29, 0.546, z + 0.064),
                        p(0.63, 1.12, z - 0.391),
                        0.031,
                        bay.trim,
                    );
                }
            }
            Frame::Insurgent => {
                for z in [0.84, 2.14, 3.86, 4.94] {
                    for d in [-1., 1.] {
                        bar(
                            m,
                            p(1.33, 0.444, z),
                            p(0.96, 1.16, z + d * 0.44),
                            0.091,
                            STEEL,
                        );
                        bar(
                            m,
                            p(1.28, 0.444, z),
                            p(0.91, 1.16, z + d * 0.44),
                            0.021,
                            RED,
                        );
                    }
                }
            }
        }
    }
    plate(m, V(0., 1.128, 5.46), V(1.9, 0.134, 0.08), INK);
    plate(m, V(0., 1.086, 5.4), V(0.57, 0.026, 0.031), MINT);
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aisle_connects_hatch_seat_and_both_sides() {
        let mut w = Walker::default();
        assert!(w.at_exit() && !w.near_chair());
        w.advance(Vec2::NEG_Y * 9.);
        assert!(w.near_chair() && !w.at_exit());
        assert!(w.pos.y >= 0.74);
        for side in [-1., 1.] {
            let mut along = w;
            along.advance(Vec2::X * 0.84 * side);
            along.advance(Vec2::NEG_Y * 2.);
            assert!(along.pos.y < 0.);
            along.advance(Vec2::NEG_X * side * 2.);
            assert!(along.pos.x * side >= 0.66);
            along.advance(Vec2::Y * 9.);
            assert!(along.at_exit());
        }
    }

    #[test]
    fn furniture_blocks_even_large_steps_and_allows_sliding() {
        for sign in [-1., 1.] {
            let mut w = Walker::default();
            w.advance(Vec2::new(sign * 9., -1.4));
            assert!((w.pos.y - 2.98).abs() < 0.001);
            assert!(w.pos.x.abs() <= 1.17);
            assert!(!w.at_exit() && !w.near_chair());
        }
    }

    #[test]
    fn chair_and_walking_cameras_share_endpoints() {
        let mut w = Walker::rise();
        assert_eq!(w.pose(), (Vec3::ZERO, Quat::IDENTITY));
        for _ in 0..10 {
            assert!(!w.tick_transition(0.1));
        }
        assert!(!w.busy() && w.near_chair() && Walker::allowed(w.pos));
        assert!((w.pose().0.y - 0.43).abs() < 1e-6);
        w.sit();
        assert!(w.busy());
        for _ in 0..7 {
            assert!(!w.tick_transition(0.1));
        }
        assert!(w.tick_transition(0.1));
        assert_eq!(w.pose(), (Vec3::ZERO, Quat::IDENTITY));
    }

    #[test]
    fn all_deck_geometry_is_finite_and_wound_outward() {
        assert_geometry(&sweep_mesh(), Vec3::splat(0.26));
        for &(model, _) in data::SHIP_MODEL_NAMES {
            let bay = ship_mesh::Bay::new(&ShipData {
                model: model.into(),
                ..default()
            });
            assert_geometry(&interior(bay), V(2.2, 1.6, 5.82));
        }
    }
    #[test]
    fn facing_selects_the_right_bay_even_next_to_seat_and_exit() {
        for (x, z, facility) in [
            (-1., 3., Facility::Navigation),
            (1., 3., Facility::Garden),
            (1., 1.45, Facility::Medicine),
            (-1., 4.64, Facility::Locker),
            (1., 4.65, Facility::Locker),
        ] {
            let mut w = Walker {
                pos: Vec2::new(0., z),
                yaw: -x * std::f32::consts::FRAC_PI_2,
                ..default()
            };
            assert_eq!(w.facility(), Some(facility));
            w.yaw = 0.;
            assert_eq!(w.facility(), None);
            w.pos.x = -x;
            w.yaw = -x * std::f32::consts::FRAC_PI_2;
            assert_eq!(w.facility(), None);
        }
    }

    #[test]
    fn orbital_walk_holds_course_and_suppresses_ship_inputs_until_seated() {
        let mut app = App::new();
        let mut time = Time::<()>::default();
        time.advance_by(std::time::Duration::from_millis(100));
        let mut keys = ButtonInput::<KeyCode>::default();
        for key in [KeyCode::KeyE, KeyCode::KeyJ, KeyCode::KeyA, KeyCode::KeyW] {
            keys.press(key);
        }
        let start = DVec3::new(30000., 22000., 24000.);
        let mut game = SpaceGame::new(data::home_galaxy());
        game.dock_cd = 30.;
        app.insert_resource(time)
            .insert_resource(keys)
            .insert_resource(crate::audio::Sfx::build(&mut Assets::default(), 1.))
            .insert_resource(ShipState {
                pos: start,
                speed: PULSE_SPEED,
                pulsing: true,
                pulse_charge: 1.,
                ..default()
            })
            .insert_resource(FlightMode::Space)
            .insert_resource(game)
            .insert_resource(SpaceScene {
                planets: vec![],
                station_pos: Vec3::ZERO,
                station: Entity::PLACEHOLDER,
                dir_light: Entity::PLACEHOLDER,
                galaxy_seed: 1,
                asteroid_model: default(),
                asteroid_rng: crate::rng::Rng::new(1),
            })
            .init_resource::<ShipCam>()
            .init_resource::<UiState>()
            .init_resource::<SpaceInput>()
            .init_resource::<FlightCamera>()
            .init_resource::<WarpAnim>()
            .init_resource::<crate::station::StationDefense>()
            .init_resource::<save::Settings>()
            .init_resource::<ButtonInput<MouseButton>>()
            .init_resource::<AccumulatedMouseMotion>()
            .add_message::<BigMessageEvent>()
            .add_message::<FlagEvent>()
            .add_message::<LandPlanetEvent>()
            .add_systems(
                Update,
                (interact, space_input_system, walk, space_system).chain(),
            );
        app.world_mut().spawn(Player::new(data::Difficulty::Normal));
        app.update();
        let ship = app.world().resource::<ShipState>();
        assert!(ship.deck.is_some() && !ship.pulsing);
        assert_eq!(ship.speed, MAX_SPEED);
        assert!(ship.pos.z < start.z && ship.pos.x == start.x);
        let input = app.world().resource::<SpaceInput>();
        assert!(!input.thrust && !input.roll_left && !input.pulse);
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .reset_all();
        for _ in 0..8 {
            app.update();
        }
        let w = app.world().resource::<ShipState>().deck.unwrap();
        assert!(!w.busy() && w.near_chair());
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::KeyE);
        for _ in 0..9 {
            app.update();
        }
        assert!(app.world().resource::<ShipState>().deck.is_none());
    }
    #[test]
    fn handoff_ends_walk_and_closes_terminal() {
        let mut ship = ShipState {
            deck: Some(default()),
            ..default()
        };
        let mut ui = UiState {
            panel: Panel::Facility(Facility::Garden),
            ..default()
        };
        return_to_controls(&mut ship, &mut ui);
        assert!(ship.deck.is_none() && !ui.locked());
    }
}
