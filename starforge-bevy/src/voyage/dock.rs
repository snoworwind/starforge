//! The station, capture collar and visitor share a single, orbit-fixed frame.
//! In port coordinates the approaching ship is on -Z, the planet is on +Z.
use super::*;
mod architecture;
pub(super) mod staff;
use dynamics::Stage;

#[derive(Component)]
pub(super) struct Habitat;
#[derive(Component)]
pub(super) struct Interior;
#[derive(Default)]
pub(super) struct Visit {
    pub pos: Vec2,
    pub talking: Option<usize>,
    yaw: f32,
    pitch: f32,
    service: bool,
    sample: f32,
    distance: f32,
    message: &'static str,
}

impl Visit {
    fn hatch() -> Self {
        Self {
            pos: Vec2::new(0., -27.5),
            ..default()
        }
    }
    fn walkable(q: Vec2) -> bool {
        let x = q.x.abs();
        let z = q.y;
        let tube = x <= 1.57 && (-29.6..=-7.3).contains(&z);
        let hall = x <= 8.3
            && !(q.x < -4.03 && z.abs() < 5.2)
            && (-7.5..=10.8).contains(&z)
            && !(x > 5.7 && (-5.6..=4.6).contains(&z))
            && !(x > 5.45 && z > 8.3)
            && !(x < 2.45 && (0.15..=3.85).contains(&z));
        tube || hall
    }
    fn region(&self) -> u8 {
        let p = self.pos;
        if p.y < -24. {
            1
        } else if p.x > 3.9 && (p.y + 2.).abs() < 2.3 {
            2
        } else if p.y > 8. && p.x.abs() < 4.9 {
            3
        } else if p.distance(Vec2::new(0., 2.)) < 4. {
            4
        } else {
            0
        }
    }
    pub fn hint(&self) -> &'static str {
        if let Some(i) = self.nearby() {
            return ["E 与开拓专员交谈", "E 与物资商人交易", "E 向研究员提交观测"][i];
        }
        match self.region() {
            1 => "B 返回飞船　 ·　 W 穿过加压通道",
            2 => {
                if self.service {
                    "E 停止维护"
                } else {
                    "E 接通岸电、补充奇异物质并检修"
                }
            }
            3 => "按住 E 采集轨道观测数据",
            4 => "E 切换轨道数据投影",
            _ => "左侧维护　 /　 右侧驻站人员 E 交谈　 /　 前方观测窗　 /　 接驳口 B",
        }
    }
    fn step(
        &mut self,
        log: &mut Journal,
        keys: &ButtonInput<KeyCode>,
        motion: Vec2,
        dt: f32,
    ) -> bool {
        use KeyCode::*;
        if self.region() == 1 && keys.just_pressed(KeyB) {
            return true;
        }
        self.yaw -= motion.x * 0.002;
        self.pitch = (self.pitch - motion.y * 0.002).clamp(-1.45, 1.45);
        let axis = |a, b| keys.pressed(a) as i32 as f32 - keys.pressed(b) as i32 as f32;
        let direction = Vec2::new(axis(KeyA, KeyD), axis(KeyW, KeyS)).normalize_or_zero();
        let (s, c) = self.yaw.sin_cos();
        let delta = Vec2::new(
            c * direction.x + s * direction.y,
            c * direction.y - s * direction.x,
        ) * dt
            * if keys.pressed(ShiftLeft) { 5.2 } else { 2.55 };
        let steps = (delta.length() / 0.12).ceil().max(1.) as usize;
        for _ in 0..steps {
            for d in [Vec2::X * delta.x, Vec2::Y * delta.y] {
                let next = self.pos + d / steps as f32;
                if Self::walkable(next) {
                    self.distance += self.pos.distance(next);
                    self.pos = next;
                }
            }
        }
        if delta.length_squared() > 0. {
            self.message = "";
        }
        if keys.just_pressed(KeyE) {
            match self.region() {
                2 => self.service = !self.service,
                4 => {
                    self.message = if self.message.is_empty() {
                        "轨道遥测"
                    } else {
                        ""
                    }
                }
                _ => (),
            }
        }
        if self.service {
            log.sim.vehicle.service(dt as f64);
        }
        if self.region() == 3 && keys.pressed(KeyE) {
            if self.sample < 1. {
                self.sample = (self.sample + dt / 2.).min(1.);
                if self.sample >= 1. {
                    self.message = if log.record() {
                        "轨道观测已归档"
                    } else {
                        "本天体已有观测记录"
                    };
                }
            }
        } else {
            self.sample = 0.;
        }
        false
    }
}
pub(super) fn enter(log: &Journal, f: &mut Flight) -> bool {
    if log.sim.stage != Stage::Docked
        || log.sim.dock.is_none()
        || f.crew.aboard()
        || f.station.is_some()
        || f.boarding.busy()
        || f.boarding.eva_position().is_some()
        || log.walker.is_some() && !boarding::inside(log)
    {
        return false;
    }
    f.helm.reset();
    f.hand.cancel(false);
    f.mouse = Vec2::ZERO;
    f.command = None;
    f.station = Some(Visit::hatch());
    true
}
pub(super) fn update(
    pass: &mut Passport,
    f: &mut Flight,
    keys: &ButtonInput<KeyCode>,
    mouse: Vec2,
    dt: f32,
) {
    let talking = staff::converse(pass, f, keys);
    let l = &mut pass.log;
    l.elapsed += dt as f64;
    rooms::tick(l, f, dt);
    dynamics::frame(l, f, &ButtonInput::default(), Vec2::ZERO, dt);
    if l.sim.stage != Stage::Docked
        || l.sim.dock.is_none()
        || f.station.as_mut().is_some_and(|s| {
            if talking {
                s.step(l, &ButtonInput::default(), Vec2::ZERO, dt)
            } else {
                s.step(l, keys, mouse, dt)
            }
        })
    {
        f.station = None;
        f.pointer_guard = 3;
        f.notify("已返回飞船　·　Y 解除对接");
    }
}
pub(super) fn status(v: &Visit, log: &Journal) -> String {
    let ship = &log.sim.vehicle;
    if v.message == "轨道遥测" {
        let e = log.sim.state.elements();
        return format!(
            "Pe {:.1} km   Ap {:.1} km   i {:.2}°   T {:.1} min",
            (e.peri - log.ship.radius()) / 1000.,
            (e.apo - log.ship.radius()) / 1000.,
            e.inclination.to_degrees(),
            e.period / 60.
        );
    }
    if !v.message.is_empty() {
        return v.message.into();
    }
    if v.sample > 0. {
        return format!("观测中　{:.0}%", v.sample * 100.);
    }
    format!(
        "{}　奇异物质 {:.1}%　防护 {:.1}%　热负荷 {:.1}%",
        if v.service { "维护中" } else { "待命" },
        100. * ship.exotic_matter / ship.capacity(),
        100. * ship.integrity,
        100. * ship.heat
    )
}

fn anchor(l: &Journal) -> Option<Transform> {
    if l.berth.is_some() || l.ground() || !l.sim.ready {
        return None;
    }
    let p = l.ship;
    let d = if l.sim.following.is_none() && matches!(l.sim.stage, Stage::Rendezvous | Stage::Docked)
    {
        l.sim.dock.filter(|d| d.body == p.body)?
    } else {
        dynamics::station(p.body, l.utc)
    };
    let delta = d.r - l.sim.state.r;
    if delta.length() > 150000. {
        return None;
    }
    let inv = nav::body_to_inertial(p.body, l.utc) * bevy::math::DQuat::from_mat3(&p.frame());
    Some(
        Transform::from_translation((inv.inverse() * delta).as_vec3())
            .with_rotation((inv.inverse() * dynamics::port_frame(d)).as_quat()),
    )
}
pub(super) fn player_body(l: &Journal, f: &Flight) -> Option<Transform> {
    let v = f.station.as_ref()?;
    let yaw = Quat::from_rotation_y(std::f32::consts::PI + v.yaw);
    let feet = Vec3::new(v.pos.x, -1.585, v.pos.y) + yaw * Vec3::Z * 0.18;
    Some(anchor(l)?.mul_transform(Transform::from_translation(feet).with_rotation(yaw)))
}

pub(super) fn camera(l: &Journal, f: &Flight) -> Option<(Transform, f32)> {
    if l.sim.stage == Stage::Docked
        && f.station.is_none()
        && !f.cockpit
        && !f.inspecting
        && l.walker.is_none()
        && !f.hidden
    {
        let arm = Quat::from_euler(EulerRot::YXZ, f.boom.x, -f.boom.y, 0.)
            * Vec3::new(-96., 6., -134.)
            * f.zoom.exp();
        let aim = Vec3::new(0., 0., -24.);
        return Some((
            anchor(l)?
                .mul_transform(Transform::from_translation(aim + arm).looking_at(aim, Vec3::Y)),
            58.,
        ));
    }
    let v = f.station.as_ref()?;
    let local = Transform::from_xyz(v.pos.x, 0.07 + 0.026 * (v.distance * 4.).sin(), v.pos.y)
        .with_rotation(
            Quat::from_rotation_y(std::f32::consts::PI + v.yaw) * Quat::from_rotation_x(v.pitch),
        );
    Some((anchor(l)?.mul_transform(local), 78.))
}

pub(super) fn sync(
    server: Res<AssetServer>,
    pass: Res<Passport>,
    f: Res<Flight>,
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut port: Query<(Entity, &mut Transform), With<Habitat>>,
    mut cabin: Query<&mut Visibility, With<Interior>>,
    mut spin: Query<&mut Transform, (With<architecture::Orrery>, Without<Habitat>)>,
) {
    let Some(tf) = anchor(&pass.log) else {
        for (id, _) in &mut port {
            commands.entity(id).try_despawn();
        }
        return;
    };
    let visibility = if f.station.is_some() {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    };
    if let Ok((_, mut pose)) = port.single_mut() {
        *pose = tf;
        for mut vis in &mut cabin {
            vis.set_if_neq(visibility);
        }
        for mut sphere in &mut spin {
            sphere.rotation = Quat::from_rotation_y((pass.log.utc % 120.) as f32 * 0.05236);
        }
        return;
    }
    architecture::spawn(
        &server,
        &mut commands,
        &mut meshes,
        &mut materials,
        tf,
        visibility,
    );
}

/// A preview starts from the same airlock as a player, with the same deck collision.
pub(super) fn tour(l: &mut Journal, f: &mut Flight) {
    if !enter(l, f) {
        return;
    }
    let mut k = ButtonInput::default();
    k.press(KeyCode::KeyW);
    let v = f.station.as_mut().unwrap();
    for _ in 0..86 {
        v.step(l, &k, Vec2::ZERO, 0.1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voyage::tests::{input, log, simulation};
    use KeyCode::*;
    #[test]
    fn pressurised_transfer_service_observation_and_return() {
        let mut app = simulation();
        input(&mut app, Some(KeyB), 1);
        assert!(app.world().resource::<Flight>().station.is_none());
        let initial = {
            let l = &mut app.world_mut().resource_mut::<Passport>().log;
            let d = dynamics::station(2, l.utc);
            l.sim.stage = Stage::Docked;
            l.sim.mode = dynamics::Mode::Autopilot;
            l.sim.dock = Some(d);
            l.sim.vehicle.exotic_matter *= 0.5;
            l.sim.vehicle.exotic_matter
        };
        input(&mut app, None, 2);
        input(&mut app, Some(KeyB), 1);
        assert!(app.world().resource::<Flight>().station.is_some());
        input(&mut app, Some(KeyW), 100);
        input(&mut app, Some(KeyA), 19);
        let zone = |app: &App| {
            app.world()
                .resource::<Flight>()
                .station
                .as_ref()
                .unwrap()
                .region()
        };
        assert_eq!(zone(&app), 2);
        input(&mut app, Some(KeyE), 2);
        assert!(log(&app).sim.vehicle.exotic_matter > initial);
        input(&mut app, Some(KeyW), 45);
        assert_eq!(zone(&app), 3);
        input(&mut app, Some(KeyE), 22);
        assert!(log(&app).orbital & 4 != 0);
        input(&mut app, Some(KeyB), 1);
        assert!(app.world().resource::<Flight>().station.is_some());
        input(&mut app, Some(KeyS), 45);
        input(&mut app, Some(KeyD), 19);
        input(&mut app, Some(KeyS), 100);
        assert_eq!(zone(&app), 1);
        input(&mut app, Some(KeyB), 1);
        assert!(app.world().resource::<Flight>().station.is_none());
        assert_eq!(log(&app).sim.stage, Stage::Docked);
        assert!(log(&app).valid());
    }
    #[test]
    fn doors_and_lab_are_solid() {
        for p in [
            Vec2::new(2., -22.),
            Vec2::new(0., 2.),
            Vec2::new(6., -1.),
            Vec2::new(0., 11.),
        ] {
            assert!(!Visit::walkable(p));
        }
    }
}
