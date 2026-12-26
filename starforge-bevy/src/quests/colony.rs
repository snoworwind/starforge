//! Walking liaison teams. One resident keeps the beacon staffed, two others
//! move between work sites. The cursor and dialogue both use their real roots.
use super::*;
use crate::char::{NpcArt, NpcRole};
use crate::world::{Structure, World};

const TALK_RANGE: f32 = 3.5;
const STAFF: usize = 3;

#[derive(Default)]
pub(super) struct Plaza {
    search_origin: Option<(u32, IVec2)>,
    beacon: Option<IVec3>,
}

impl Plaza {
    fn nearest(&mut self, world: &World, pos: Vec3) -> Option<IVec3> {
        let cell = pos.xz().floor().as_ivec2();
        if self
            .search_origin
            .is_none_or(|(seed, from)| seed != world.seed || (cell - from).abs().max_element() >= 5)
        {
            let IVec2 { x, y: z } = cell;
            self.search_origin = Some((world.seed, cell));
            self.beacon = world
                .g
                .structures_in_rect(x - 42, z - 42, x + 42, z + 42)
                .into_iter()
                .filter_map(|s| match s {
                    Structure::Village { x, z, h, .. } => Some(IVec3::new(x, h, z)),
                    _ => None,
                })
                .min_by_key(|p| (cell - p.xz()).length_squared());
        }
        self.beacon.filter(|p| {
            pos.xz()
                .distance_squared(p.xz().as_vec2() + Vec2::splat(0.5))
                < 34. * 34.
        })
    }
}

#[derive(Component)]
pub(super) struct Liaison {
    site: IVec3,
    seed: u32,
    slot: usize,
    role: NpcRole,
    wait: f32,
    outbound: bool,
}

fn route(site: IVec3, slot: usize) -> [Vec3; 2] {
    let origin = site.as_vec3() + Vec3::new(0.5, 1., 0.5);
    // The plaza is flat in a radius of four cells. Keep off the pylons at
    // (+/-3,+/-3) and the terraced north/south approaches.
    match slot {
        0 => [origin + Vec3::X * 2.; 2],
        1 => [origin - Vec3::X * 2., origin - Vec3::X * 9.],
        _ => [origin + Vec3::X * 5., origin + Vec3::X * 10.],
    }
}

fn clear_path(world: &World, pos: Vec3) -> bool {
    let p = pos.floor().as_ivec3();
    let ground = data::block_by_id(world.get(p.x, p.y - 1, p.z));
    ground.solid
        && !ground.liquid
        && (0..2).all(|y| {
            let block = data::block_by_id(world.get(p.x, p.y + y, p.z));
            !block.solid && !block.liquid
        })
}

impl Liaison {
    fn walk(&mut self, tf: &mut Transform, p: &Player, world: &World, dt: f32) {
        if self.slot == 0 || p.pos.as_vec3().distance_squared(tf.translation) < 4.5 * 4.5 {
            return;
        }
        self.wait -= dt;
        if self.wait > 0. {
            return;
        }
        let goal = route(self.site, self.slot)[usize::from(self.outbound)];
        let delta = goal - tf.translation;
        let next = tf.translation + delta.clamp_length_max(dt * 1.24);
        let front = next + delta.normalize_or_zero() * 0.31;
        if delta.length_squared() < 0.0025 || !clear_path(world, front) || !clear_path(world, next)
        {
            self.wait = 4. + self.slot as f32;
            self.outbound = !self.outbound;
            return;
        }
        let facing = Quat::from_rotation_y(delta.x.atan2(delta.z));
        tf.rotation = tf.rotation.slerp(facing, 1. - (-dt * 7.).exp()).normalize();
        if (tf.rotation * Vec3::Z).dot(delta) > 0. {
            tf.translation = next;
        }
    }
}

fn dispatch(role: NpcRole, site: IVec3, cycle: u32) -> QuestDialog {
    use NpcRole::*;
    let (name, brief, pool) = match role {
        Miner => (
            "采掘员",
            "下一班要下到深井，地面仓库的矿样还没齐。",
            ["iron_ore", "copper_ore", "coal"],
        ),
        Engineer => (
            "维修师",
            "我在修路灯和气密门，缺一批原料。",
            ["copper_ore", "iron_ore", "carbon"],
        ),
        Botanist => (
            "园艺师",
            "新苗快冒头了，温室里的循环系统要补给。",
            ["oxygen", "carbon", "sodium"],
        ),
        Cartographer => (
            "测绘员",
            "北边的信标没回音，我得带些材料去校准。",
            ["stone", "sand", "sodium"],
        ),
        Settler => (
            "邮递员",
            "今天的货船延误了，能替我补几件货吗？",
            ["carbon", "oxygen", "stone"],
        ),
        Traveler => unreachable!("visiting players don't issue contracts"),
    };
    let mut rng = crate::rng::Rng::new(crate::rng::batch_seed(
        cycle.wrapping_mul(0x9e37_79b9),
        site.x,
        site.z,
    ));
    let item = pool[rng.range(pool.len())];
    let need = 3 + rng.range(6) as i32;
    let reward = 100 + need * 25;
    let label = crate::frontier::item_name(item);
    QuestDialog {
        name: format!("{name} · 殖民地联络官"),
        lines: vec![
            brief.into(),
            format!("征集 {label} ×{need}。报酬 ₪{reward}，另加 4 点公会声望。"),
            "按 E 接单，Esc 离开。备齐后交给任意一位联络官。".into(),
        ],
        idx: 0,
        chars: 0.,
        on_close: Some(DialogAction::Accept(SideQuest {
            item: item.into(),
            need,
            reward,
            x: site.x,
            z: site.z,
            done: false,
        })),
    }
}

fn delivery(sq: &SideQuest, p: &Player) -> QuestDialog {
    let remaining = (sq.need - p.inv.count_item(&sq.item)).max(0);
    let name = crate::frontier::item_name(&sq.item);
    let line = if remaining == 0 {
        format!(
            "物资齐了。按 E 交付 {name} ×{}，领取 ₪{} 和 4 点声望。Esc 暂缓。",
            sq.need, sq.reward
        )
    } else {
        format!("这批还差 {name} ×{remaining}。全员都能签收，路上小心。")
    };
    QuestDialog {
        name: "殖民地联络官 · 签收处".into(),
        lines: vec![line],
        idx: 0,
        chars: 0.,
        on_close: (remaining == 0).then_some(DialogAction::SideReward),
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn village_side_quest_system(
    time: Res<Time>,
    mode: Res<crate::space::FlightMode>,
    mut keys: ResMut<ButtonInput<KeyCode>>,
    mut quests: ResMut<Quests>,
    player: Query<&Player>,
    world: Option<Res<World>>,
    ui: Res<crate::ui::UiState>,
    npc_art: Res<NpcArt>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut commands: Commands,
    mut plaza: Local<Plaza>,
    mut crew: Query<(Entity, &mut Liaison, &mut Transform)>,
    game: Option<Res<crate::space::SpaceGame>>,
    ship: Option<Res<crate::space::ShipState>>,
    console: Option<Res<crate::horizon_bridge::HorizonConsoleUi>>,
    input: Option<Res<crate::horizon_bridge::HorizonInputState>>,
) {
    let (Some(world), Ok(p)) = (world, player.single()) else {
        return;
    };
    let pos = p.pos.as_vec3();
    let dt = time.delta_secs().min(0.1);
    let site = (*mode == crate::space::FlightMode::Planet)
        .then(|| plaza.nearest(&world, pos))
        .flatten();
    let mut present = [false; STAFF];
    let mut nearest = None;
    for (e, mut officer, mut tf) in &mut crew {
        if Some(officer.site) != site
            || officer.seed != world.seed
            || !clear_path(&world, tf.translation)
        {
            commands.entity(e).try_despawn();
            continue;
        }
        present[officer.slot] = true;
        officer.walk(&mut tf, p, &world, dt);
        let d2 = pos.distance_squared(tf.translation);
        if d2 > TALK_RANGE * TALK_RANGE {
            continue;
        }
        if quests.side_dialog.is_some() && quests.villager != Some(e) {
            continue;
        }
        let delta = tf.translation + Vec3::Y * 1.28 - p.eye();
        if world
            .raycast(p.eye(), delta.normalize_or_zero(), delta.length())
            .is_some()
        {
            continue;
        }
        // Prefer the person under the reticle when more than one can answer.
        let score = d2 - 4. * p.look_dir().dot(delta.normalize_or_zero());
        if nearest.is_none_or(|(best, _, _, _)| score < best) {
            nearest = Some((score, e, tf.translation, officer.role));
        }
    }
    // Stagger mesh generation across frames, even on a cold arrival.
    if let Some(site) = site {
        for (slot, exists) in present.into_iter().enumerate() {
            if exists {
                continue;
            }
            let start = route(site, slot)[0];
            if !clear_path(&world, start) {
                continue;
            }
            let seed = crate::rng::batch_seed(world.seed, site.x, site.z);
            let job = seed % 5 + slot as u32;
            let appearance =
                crate::save::Appearance::random(seed ^ (slot as u32 + 1).wrapping_mul(0x9e37_79b9));
            let parts = crate::char::spawn_villager(
                &mut commands,
                &npc_art,
                &mut meshes,
                &appearance,
                start,
                std::f32::consts::PI,
                job,
            );
            commands.entity(parts.root).insert(Liaison {
                site,
                seed: world.seed,
                slot,
                role: NpcRole::from_seed(job),
                wait: slot as f32 * 0.82,
                outbound: true,
            });
            break;
        }
    }
    let (Some(site), Some((_, e, anchor, role))) = (site, nearest) else {
        if quests.villager.take().is_some() {
            quests.side_dialog = None;
            quests.villager_pos = None;
        }
        return;
    };
    quests.villager = Some(e);
    quests.villager_pos = Some(anchor);
    if p.dead
        || ui.locked()
        || quests.dialog.is_some()
        || quests.side_dialog.is_some()
        || console.is_some_and(|c| c.open)
        || input.is_some_and(|i| i.radial.open)
        || game.is_some_and(|g| {
            crate::cube::relative(p.pos, g.ship_pos)
                .0
                .distance_squared(p.pos)
                <= 20.25
                || ((p.creative() || quests.flags.get("shipRepaired") == Some(&true))
                    && ship
                        .as_deref()
                        .is_some_and(|s| crate::space::at_stern(p, g.ship_pos, s.yaw)))
        })
        || !keys.clear_just_pressed(KeyCode::KeyE)
    {
        return;
    }
    quests.side_dialog = Some(match quests.side.as_ref().filter(|sq| !sq.done) {
        Some(sq) => delivery(sq, p),
        None => dispatch(role, site, quests.frontier.village_deliveries),
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn each_specialist_issues_valid_orders_and_collection_is_explicit() {
        let p = Player::new(data::Difficulty::Normal);
        let mut roles = std::collections::HashSet::new();
        for role in NpcRole::SHOWCASE {
            let d = dispatch(role, IVec3::ZERO, 0);
            roles.insert(d.name);
            let Some(DialogAction::Accept(sq)) = d.on_close else {
                panic!()
            };
            assert!(data::item_by_key(&sq.item).is_some());
            assert!((3..=8).contains(&sq.need));
            assert!(delivery(&sq, &p).on_close.is_none());
            let mut prepared = Player::new(data::Difficulty::Normal);
            prepared.inv.add_item(&sq.item, sq.need);
            assert!(matches!(
                delivery(&sq, &prepared).on_close,
                Some(DialogAction::SideReward)
            ));
        }
        assert_eq!(roles.len(), 5);
    }

    #[test]
    fn accepted_and_delivered_orders_survive_a_world_roundtrip() {
        let d = dispatch(NpcRole::Engineer, IVec3::new(-57, 80, 123), 7);
        let Some(DialogAction::Accept(mut order)) = d.on_close else {
            panic!()
        };
        for done in [false, true] {
            order.done = done;
            let mut save: crate::save::WorldData = serde_json::from_value(serde_json::json!({
                "v": 5, "kind": "world", "name": "plaza", "seed": 42,
                "biome": "lush", "day_t": 0.3, "mods": {}
            }))
            .unwrap();
            save.side_quest = Some(order.clone());
            save.frontier.village_deliveries = 7 + u32::from(done);
            save.frontier.reputation = 28 + 4 * u32::from(done);
            let loaded: crate::save::WorldData =
                serde_json::from_slice(&serde_json::to_vec(&save).unwrap()).unwrap();
            let sq = loaded.side_quest.unwrap();
            assert_eq!(sq.item, order.item);
            assert_eq!((sq.need, sq.reward), (order.need, order.reward));
            assert_eq!((sq.x, sq.z, sq.done), (-57, 123, done));
            assert_eq!(
                loaded.frontier.village_deliveries,
                save.frontier.village_deliveries
            );
            assert_eq!(loaded.frontier.reputation, save.frontier.reputation);
        }
    }

    #[test]
    fn crew_accepts_once_then_requires_a_separate_delivery() {
        let mut world = World::new(11, "lush", 4);
        for x in 8..=9 {
            world.ensure_chunk(x, 7);
        }
        let site = Plaza::default()
            .nearest(&world, Vec3::new(144., 0., 120.))
            .unwrap();
        let mut player = Player::new(data::Difficulty::Normal);
        player.pos = (route(site, 0)[0] + Vec3::Z * 1.5).as_dvec3();
        let mut time = Time::<()>::default();
        time.advance_by(std::time::Duration::from_secs(4));
        let mut app = App::new();
        app.insert_resource(world)
            .insert_resource(time)
            .insert_resource(crate::space::FlightMode::Planet)
            .insert_resource(crate::audio::Sfx::build(&mut Assets::default(), 0.0))
            .init_resource::<crate::ui::Research>()
            .init_resource::<crate::ui::UiState>()
            .init_resource::<Assets<Mesh>>()
            .init_resource::<Assets<StandardMaterial>>()
            .init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<Quests>()
            .add_message::<FlagEvent>()
            .add_message::<BigMessageEvent>()
            .add_systems(Startup, crate::char::setup_npc_art)
            .add_systems(
                Update,
                (
                    quest_tick_system,
                    village_side_quest_system,
                    side_quest_system,
                )
                    .chain(),
            );
        let who = app.world_mut().spawn(player).id();
        for _ in 0..4 {
            app.update();
        }
        let w = app.world_mut();
        assert_eq!(w.query::<&Liaison>().iter(w).count(), 3);
        let press = |app: &mut App, key| {
            app.world_mut()
                .resource_mut::<ButtonInput<KeyCode>>()
                .press(key);
            app.update();
            app.world_mut()
                .resource_mut::<ButtonInput<KeyCode>>()
                .reset_all();
        };
        press(&mut app, KeyCode::KeyE);
        assert!(app.world().resource::<Quests>().side_dialog.is_some());
        press(&mut app, KeyCode::Escape);
        let q = app.world().resource::<Quests>();
        assert!(q.side_dialog.is_none() && q.side.is_none());
        for _ in 0..4 {
            press(&mut app, KeyCode::KeyE);
        }
        let q = app.world().resource::<Quests>();
        assert!(q.side_dialog.is_none());
        let sq = q.side.clone().unwrap();
        assert!(!sq.done);
        let mut p = app.world_mut().get_mut::<Player>(who).unwrap();
        p.inv.add_item(&sq.item, sq.need);
        let before = p.inv.count_item(&sq.item);
        let credits = p.credits;
        // Hand in to the officer on the other side of the beacon.
        p.pos = (route(site, 1)[0] + Vec3::Z).as_dvec3();
        press(&mut app, KeyCode::KeyE);
        press(&mut app, KeyCode::KeyE);
        let q = app.world().resource::<Quests>();
        assert!(q.side_dialog.is_none() && q.side.as_ref().unwrap().done);
        assert_eq!(q.frontier.village_deliveries, 1);
        let p = app.world().get::<Player>(who).unwrap();
        assert_eq!(p.credits, credits + sq.reward);
        assert_eq!(p.inv.count_item(&sq.item), before - sq.need);
        app.insert_resource(crate::space::FlightMode::Atmo);
        app.update();
        let w = app.world_mut();
        assert_eq!(w.query::<&Liaison>().iter(w).count(), 0);
        assert!(w.resource::<Quests>().villager_pos.is_none());
    }

    #[test]
    fn plaza_routes_are_walkable_and_edits_can_interrupt_them() {
        let mut world = World::new(11, "lush", 4);
        for x in 8..=9 {
            world.ensure_chunk(x, 7);
        }
        let mut plaza = Plaza::default();
        let site = plaza.nearest(&world, Vec3::new(144., 0., 120.)).unwrap();
        for slot in 0..STAFF {
            let [a, b] = route(site, slot);
            for i in 0..=16 {
                assert!(clear_path(&world, a.lerp(b, i as f32 / 16.)));
            }
        }
        let a = route(site, 1)[1];
        let v = a.floor().as_ivec3();
        world.set(v.x, v.y + 1, v.z, data::ids::STONE);
        assert!(!clear_path(&world, a));
    }
}
