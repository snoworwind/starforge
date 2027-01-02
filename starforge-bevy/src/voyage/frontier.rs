//! Private, surface-fixed markers. Only the current body's nearby mast is
//! drawn, regardless of the time multiplier or number of visited systems.
use super::*;

pub(super) fn valid(camps: &[Position]) -> bool {
    let mut bits = 0u64;
    camps.len() <= BODIES.len()
        && camps.iter().all(|p| {
            if !p.valid() || !nav::landable(p.body) || bits & (1 << p.body) != 0 {
                return false;
            }
            bits |= 1 << p.body;
            true
        })
}

fn toggle(log: &mut Journal) -> Result<&'static str, &'static str> {
    let Some(mut p) = log
        .walker
        .filter(|_| log.mode == Mode::Walk && !boarding::inside(log))
    else {
        return Err("请先走出飞船，站在地表再部署。");
    };
    let camps = &mut log.ops.camps;
    if let Some(i) = camps.iter().position(|b| b.body == p.body) {
        if p.world().distance(camps[i].world()) > 6. {
            return Err("本星已有信标。请到原址 6 米内回收。");
        }
        camps.remove(i);
        return Ok("营地信标已回收");
    }
    if p.world().distance(log.ship.world()) < 48. {
        return Err("请离开舰体中心至少 48 米，留出起降净空。");
    }
    p.altitude = terrain::height(p.body, p.up);
    if terrain::is_water(p) || !nav::landable(p.body) {
        return Err("请在干燥的陆地部署。");
    }
    camps.push(p);
    Ok("已登记私人营地   ·   T 球形地图查看")
}

pub(super) fn handle(pass: &mut Passport, f: &mut Flight, keys: &ButtonInput<KeyCode>) -> bool {
    use KeyCode::*;
    if f.arrival.is_some() {
        return false;
    }
    if f.online
        || f.crew.aboard()
        || f.course.is_some()
        || f.panel != Panel::None
        || f.station.is_some()
        || f.boarding.busy()
        || f.boarding.eva_position().is_some()
    {
        f.briefing = None;
        return false;
    }
    if f.briefing.is_none() {
        if !keys.just_pressed(F4) {
            return false;
        }
        f.briefing = Some(if pass.log.ops.briefed { 2 } else { 0 });
        f.notice.clear();
        return true;
    }
    let page = f.briefing.unwrap();
    if page == 2 && keys.just_pressed(KeyG) {
        let old = pass.log.ops.camps.clone();
        match toggle(&mut pass.log) {
            Ok(msg) => {
                if f.save_chart(pass, false, f.plotted()) {
                    f.notify(msg);
                } else {
                    pass.log.ops.camps = old;
                }
            }
            Err(msg) => f.notify(msg),
        }
    } else if keys.any_just_pressed([Escape, F4]) || (page == 2 && keys.just_pressed(Enter)) {
        f.briefing = None;
        f.pointer_guard = 3;
        if !pass.log.ops.briefed {
            pass.log.ops.briefed = true;
            if f.save_chart(pass, false, f.plotted()) {
                f.notify("欢迎来到新境   /   F4 开拓手册   ·   K 可选委托");
            } else {
                pass.log.ops.briefed = false;
            }
        }
    } else if keys.any_just_pressed([ArrowRight, Enter]) {
        f.briefing = Some((page + 1).min(2));
        f.notice.clear();
    } else if keys.just_pressed(ArrowLeft) {
        f.briefing = Some(page.saturating_sub(1));
        f.notice.clear();
    }
    true
}

#[derive(Component)]
pub(super) struct Mast;

pub(super) fn sync(
    pass: Res<Passport>,
    mut commands: Commands,
    mut poles: Query<(Entity, &mut Transform), With<Mast>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
) {
    let l = &pass.log;
    let p = l.eye();
    let Some(site) = l
        .ops
        .camps
        .iter()
        .find(|s| s.body == p.body && p.world().distance(s.world()) < 1800.)
    else {
        for (id, _) in &poles {
            commands.entity(id).try_despawn();
        }
        return;
    };
    let tf = Transform::from_translation(p.offset(site.world()).as_vec3()).with_rotation(
        (bevy::math::DQuat::from_mat3(&(p.frame().transpose() * site.frame()))).as_quat(),
    );
    if let Ok((_, mut t)) = poles.single_mut() {
        *t = tf;
        return;
    }
    let root = commands
        .spawn((
            Mast,
            tf,
            Visibility::Inherited,
            DespawnOnExit(GameState::Voyage),
        ))
        .id();
    for (r, h, y, light) in [
        (0.48, 0.85, -0.1, false),
        (0.096, 2.8, 1.55, false),
        (0.19, 0.52, 2.86, true),
        (0.18, 0.11, 3.19, false),
    ] {
        commands.spawn((
            ChildOf(root),
            Mesh3d(meshes.add(Cylinder::new(r, h))),
            MeshMaterial3d(mats.add(StandardMaterial {
                base_color: Color::srgb(0.18, 0.29, 0.32),
                metallic: 0.72,
                emissive: if light {
                    LinearRgba::rgb(0.05, 4., 4.3)
                } else {
                    default()
                },
                ..default()
            })),
            Transform::from_xyz(0., y, 0.),
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voyage::tests::{input, log, simulation};
    use KeyCode::*;

    #[test]
    fn skip_is_persistent_and_keeps_free_flight_available() {
        let mut app = simulation();
        input(&mut app, Some(F4), 1);
        let t = log(&app).utc;
        assert_eq!(app.world().resource::<Flight>().briefing, Some(0));
        input(&mut app, Some(Enter), 1);
        assert_eq!(app.world().resource::<Flight>().briefing, Some(1));
        input(&mut app, Some(Escape), 1);
        assert!(log(&app).ops.briefed);
        assert_eq!(log(&app).utc, t);
        assert!(app.world().resource::<Flight>().briefing.is_none());
        input(&mut app, Some(F4), 1);
        assert_eq!(app.world().resource::<Flight>().briefing, Some(2));
        input(&mut app, Some(KeyG), 1);
        assert!(log(&app).ops.camps.is_empty());
        assert_eq!(log(&app).ops.step, 0);
        input(&mut app, Some(Enter), 1);
        input(&mut app, None, 1);
        assert!(log(&app).utc > t);
    }

    #[test]
    fn first_camp_needs_no_story_progress_and_roundtrips() {
        let mut pass = Passport::preview("moon", false);
        let l = &mut pass.log;
        land(l);
        assert!(disembark(l));
        let mut p = l.ship;
        p.advance(DVec3::X * 80.);
        p.altitude = terrain::height(p.body, p.up);
        l.walker = Some(p);
        assert_eq!(l.ops.step, 0);
        assert!(toggle(l).is_ok());
        let mut saved: Journal = serde_json::from_slice(&serde_json::to_vec(l).unwrap()).unwrap();
        assert!(saved.valid());
        assert_eq!(saved.ops.camps.len(), 1);
        assert!(!valid(&[p, p]));
        let mut distant = p;
        distant.advance(DVec3::X * 80.);
        saved.walker = Some(distant);
        assert!(toggle(&mut saved).is_err());
        saved.walker = Some(p);
        assert!(toggle(&mut saved).is_ok());
        assert!(saved.ops.camps.is_empty());
    }
}
