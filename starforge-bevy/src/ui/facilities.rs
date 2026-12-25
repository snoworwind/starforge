//! The same panels serve parked ships and ships cruising in space.
use super::*;
use crate::{
    inventory::Inventory,
    save::{Crop, Cultivar, ShipSave},
    space::{FlightMode, ShipAsset, ShipState, SpaceGame, deck::Facility},
};

fn transfer(from: &mut Inventory, to: &mut Inventory, index: usize, single: bool) -> i32 {
    let Some(stack) = from.slots.get(index).and_then(Option::as_ref) else {
        return 0;
    };
    let n = if single { 1 } else { stack.n };
    let moved = to.add_item(&stack.item, n);
    if moved > 0 {
        from.take_from_slot(index, moved);
    }
    moved
}

fn plant(ship: &mut ShipSave, bag: &mut Inventory, index: usize, kind: Cultivar) -> bool {
    let Some(bed) = ship.beds.get_mut(index) else {
        return false;
    };
    if bed.is_some() || !bag.pay_items(kind.cost()) {
        return false;
    }
    *bed = Some(Crop { kind, seconds: 0. });
    true
}
fn harvest(ship: &mut ShipSave, bag: &mut Inventory, index: usize) -> bool {
    let Some(Some(crop)) = ship.beds.get(index) else {
        return false;
    };
    let (key, count) = crop.kind.harvest();
    if crop.progress() < 1. || bag.room_for(key) < count {
        return false;
    }
    bag.add_item(key, count);
    ship.beds[index] = None;
    true
}

fn heal(p: &mut Player) -> bool {
    let max = p.stat_max("hp");
    if p.dead || p.stats.hp >= max || !p.inv.remove_item("medkit", 1) {
        return false;
    }
    p.stats.hp = (p.stats.hp + crate::suit::MEDKIT_HEAL).min(max);
    true
}

fn medical(ui: &mut egui::Ui, p: &mut Player) -> bool {
    let mut changed = false;
    let max = p.stat_max("hp");
    ui.add(
        egui::ProgressBar::new(p.stats.hp / max)
            .text(format!("生命值 {:.1} / {max:.1}", p.stats.hp))
            .fill(MINT),
    );
    let kits = p.inv.count_item("medkit");
    ui.label(format!("背包医疗包 × {kits}"));
    if ui
        .add_enabled(
            kits > 0 && p.stats.hp < max,
            egui::Button::new(format!(
                "使用医疗包 · 恢复 {:.0} 点生命",
                crate::suit::MEDKIT_HEAL
            )),
        )
        .clicked()
    {
        changed = heal(p);
    }
    ui.separator();
    let max = p.stat_max("o2");
    let oxygen = p.inv.count_item("oxygen");
    ui.add(
        egui::ProgressBar::new(p.stats.o2 / max)
            .text(format!("氧气 {:.0} / {max:.0}", p.stats.o2))
            .fill(MINT),
    );
    ui.label(format!("背包氧气 × {oxygen}"));
    if ui
        .add_enabled(
            oxygen > 0 && p.stats.o2 < max,
            egui::Button::new("消耗 1 氧气 · 补充 25 点氧气"),
        )
        .clicked()
        && p.inv.remove_item("oxygen", 1)
    {
        p.stats.o2 = (p.stats.o2 + 25.).min(max);
        changed = true;
    }
    ui.small("治疗和补氧使用背包物资。货仓里的补给可从后舱储物柜取出。");
    changed
}

fn garden(ui: &mut egui::Ui, ship: &mut ShipSave, bag: &mut Inventory) -> bool {
    let mut changed = false;
    ui.label(format!(
        "背包   碳 × {}    氧气 × {}    嫩叶簇 × {}",
        bag.count_item("carbon"),
        bag.count_item("oxygen"),
        bag.count_item("greens")
    ));
    ui.small("嫩叶簇需碳 ×2、氧气 ×1，90 秒成熟。生物纤维需嫩叶簇 ×2、碳 ×4，180 秒成熟。");
    for i in 0..ship.beds.len() {
        ui.separator();
        ui.push_id(i, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(MINT, format!("培养槽 0{}", i + 1));
                if let Some(c) = ship.beds[i] {
                    let (key, n) = c.kind.harvest();
                    ui.label(format!("{} × {n}", data::item_by_key(key).unwrap().name));
                    if c.progress() >= 1. {
                        let fits = bag.room_for(key) >= n;
                        if ui
                            .add_enabled(
                                fits,
                                egui::Button::new(if fits {
                                    "收获"
                                } else {
                                    "背包空间不足"
                                }),
                            )
                            .clicked()
                        {
                            changed |= harvest(ship, bag, i);
                        }
                    } else {
                        ui.add(
                            egui::ProgressBar::new(c.progress())
                                .desired_width(154.)
                                .text(format!(
                                    "剩余 {:.0} 秒",
                                    (c.kind.cycle() - c.seconds).ceil()
                                )),
                        );
                    }
                } else {
                    for (kind, text) in [
                        (Cultivar::Greens, "种植嫩叶簇"),
                        (Cultivar::Fiber, "培养生物纤维"),
                    ] {
                        if ui
                            .add_enabled(bag.has_items(kind.cost()), egui::Button::new(text))
                            .clicked()
                        {
                            changed |= plant(ship, bag, i, kind);
                        }
                    }
                }
            });
        });
    }
    ui.small("当前飞船在使用时持续生长，入库后暂停。");
    changed
}

fn grid(
    ui: &mut egui::Ui,
    cache: &EguiIcons,
    title: &str,
    items: &[Option<Slot>],
) -> Option<usize> {
    let mut selected = None;
    ui.label(format!(
        "{title}   {} / {}",
        items.iter().flatten().count(),
        items.len()
    ));
    let cols = ((ui.available_width() / 50.) as usize).clamp(4, 10);
    egui::Grid::new(title)
        .spacing([4., 4.])
        .num_columns(cols)
        .show(ui, |ui| {
            for (i, slot) in items.iter().enumerate() {
                let r = slots::Tile::stack(slot.as_ref()).button(ui, cache, 42.);
                if r.clicked() && slot.is_some() {
                    selected = Some(i);
                }
                if (i + 1) % cols == 0 {
                    ui.end_row();
                }
            }
        });
    selected
}

fn locker(ui: &mut egui::Ui, cache: &EguiIcons, p: &mut Player, ship: &mut ShipSave) -> bool {
    ui.small("点击背包或货仓中的物品转移整组，按住 Shift 点击只转移 1 个。");
    let single = ui.input(|i| i.modifiers.shift);
    let take = grid(ui, cache, "飞船货仓", &ship.inv);
    ui.separator();
    let put = grid(ui, cache, "个人背包", &p.inv.slots);
    if take.is_none() && put.is_none() {
        return false;
    }
    let mut cargo = Inventory {
        slots: std::mem::take(&mut ship.inv),
    };
    let n = if let Some(index) = take {
        transfer(&mut cargo, &mut p.inv, index, single)
    } else {
        transfer(&mut p.inv, &mut cargo, put.unwrap(), single)
    };
    ship.inv = cargo.slots;
    if n == 0 {
        p.toast("目标容器没有剩余空间");
    }
    n > 0
}

pub(super) fn panel(
    mut contexts: EguiContexts,
    mut state: ResMut<UiState>,
    mut player: Query<&mut Player>,
    mut asset: ResMut<ShipAsset>,
    ship: Res<ShipState>,
    mode: Res<FlightMode>,
    mut game: ResMut<SpaceGame>,
    cache: Res<EguiIcons>,
    mut map: ResMut<MapState>,
    mut commands: Commands,
    sfx: Res<crate::audio::Sfx>,
) {
    let Panel::Facility(f) = state.panel else {
        return;
    };
    let Ok(mut p) = player.single_mut() else {
        return;
    };
    if p.dead || !mode.allows_cabin() || ship.deck.and_then(|w| w.facility()) != Some(f) {
        state.close_panel();
        return;
    }
    let Ok(ctx) = contexts.ctx_mut() else {
        return;
    };
    if !egui_fonts_ready(ctx) {
        return;
    }
    let mut next = None;
    let mut changed = false;
    panels::window(ctx, f.title(), [536., 550.]).show(ctx, |ui| {
        panels::style(ui);
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(MINT, &asset.data.name);
            if *mode == FlightMode::Space {
                ui.label(format!("航向保持 · {:.0} u/s", ship.speed));
            } else if *mode == FlightMode::Atmo {
                ui.label("大气层悬停");
            }
            if ui.button("关闭 (Esc)").clicked() {
                next = Some(Panel::None);
            }
        });
        ui.separator();
        match f {
            Facility::Medicine => changed = medical(ui, &mut p),
            Facility::Garden => changed = garden(ui, &mut asset.data, &mut p.inv),
            Facility::Locker => changed = locker(ui, &cache, &mut p, &mut asset.data),
            Facility::Navigation => {
                ui.label(format!(
                    "当前星系   {}   ·   曲率电池 × {}",
                    game.galaxy.name,
                    p.inv.count_item("warpcell")
                ));
                if let Some(lock) = &game.warp_lock {
                    ui.colored_label(AMBER, format!("已锁定   {}", lock.name));
                    if ui.button("解除跃迁锁定").clicked() {
                        map.galaxy_sel = None;
                        game.warp_lock = None;
                        changed = true;
                    }
                }
                if ui.button("打开星系图 · 选择跃迁目标").clicked() {
                    next = Some(Panel::GalaxyMap);
                }
                ui.small("锁定后回到驾驶座，在太空对准目标并按住 J 加速。");
                ui.separator();
                for planet in &game.galaxy.planets {
                    let value = if *mode == FlightMode::Space {
                        format!(
                            "{:.0} u",
                            ship.pos.distance(Vec3::from(planet.pos).as_dvec3())
                                - f64::from(planet.radius)
                        )
                    } else if planet.id == game.current_planet {
                        "当前停泊点".into()
                    } else {
                        "".into()
                    };
                    ui.label(format!(
                        "{}    ·    半径 {:.0} u    {value}",
                        planet.name, planet.radius
                    ));
                }
            }
        }
    });
    if let Some(next) = next {
        state.panel = next;
    }
    if changed || next.is_some() {
        audio::play(&mut commands, sfx.click.clone(), 0.42, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cargo_partial_stacks_and_single_item_transfers_are_conservative() {
        let mut a = Inventory::default();
        let mut b = Inventory::from_slots_with_capacity(vec![], 1);
        let cap = data::item_by_key("carbon").unwrap().stack;
        a.add_item("carbon", 15);
        b.add_item("carbon", cap - 2);
        assert_eq!(transfer(&mut a, &mut b, 0, false), 2);
        assert_eq!(transfer(&mut a, &mut b, 0, false), 0);
        assert_eq!(a.count_item("carbon"), 13);
        assert_eq!(transfer(&mut b, &mut a, 0, true), 1);
        assert_eq!(a.count_item("carbon"), 14);
        assert_eq!(b.count_item("carbon"), cap - 1);
        assert_eq!(transfer(&mut b, &mut a, 12, true), 0);
    }

    #[test]
    fn crops_survive_saves_and_full_bag_never_loses_harvest() {
        let mut ship: ShipSave = serde_json::from_str("{}").unwrap();
        let mut bag = Inventory::from_slots_with_capacity(vec![], 2);
        bag.add_item("carbon", 6);
        assert!(!plant(&mut ship, &mut bag, 2, Cultivar::Greens));
        assert_eq!(bag.count_item("carbon"), 6);
        bag.add_item("oxygen", 3);
        assert!(plant(&mut ship, &mut bag, 2, Cultivar::Greens));
        assert!(!plant(&mut ship, &mut bag, 2, Cultivar::Greens));
        assert!(!harvest(&mut ship, &mut bag, 2));
        ship.beds[2].as_mut().unwrap().seconds = 90.;
        let mut saved: ShipSave =
            serde_json::from_slice(&serde_json::to_vec(&ship).unwrap()).unwrap();
        assert!(!harvest(&mut saved, &mut bag, 2));
        bag.remove_item("oxygen", 2);
        assert!(harvest(&mut saved, &mut bag, 2));
        assert!(!harvest(&mut saved, &mut bag, 2));
        assert_eq!(bag.count_item("greens"), 3);
        assert!(plant(&mut saved, &mut bag, 1, Cultivar::Fiber));
        assert_eq!(bag.count_item("greens"), 1);
        assert_eq!(bag.count_item("carbon"), 0);
        assert!(ship.beds[1].is_none());
    }

    #[test]
    fn medical_cabinet_never_wastes_a_kit_or_exceeds_health_limit() {
        let mut p = Player::new(data::Difficulty::Normal);
        p.stats.hp = p.stat_max("hp");
        p.inv.add_item("medkit", 1);
        assert!(!heal(&mut p));
        p.stats.hp -= 1.;
        assert!(heal(&mut p));
        assert_eq!(p.stats.hp, p.stat_max("hp"));
        assert_eq!(p.inv.count_item("medkit"), 0);
        p.stats.hp -= 1.;
        assert!(!heal(&mut p));
    }
}
