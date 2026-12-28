//! Names belong to the expedition's chart, not the underlying geography.
use super::*;
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(super) struct Atlas {
    names: BTreeMap<u32, Entry>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Entry {
    name: String,
    author: Id,
    checked: Option<Id>,
    utc: u64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(in crate::voyage) enum Action {
    Name(String),
    Verify,
}
pub(super) fn valid(w: &World) -> bool {
    w.atlas.names.len() <= sites::TOTAL
        && w.atlas.names.iter().all(|(&bit, e)| {
            bit.is_power_of_two()
                && bit.trailing_zeros() < sites::TOTAL as u32
                && clean(&e.name, 12)
                && w.pilots.contains_key(&e.author)
                && e.checked.is_none_or(|i| w.pilots.contains_key(&i))
        })
}
pub(super) fn apply(w: &mut World, id: Id, live: &Live, a: Action) -> Result<String, String> {
    let p = &live.online[&id];
    let i = p.site.ok_or("须在地标 35 千米内")?;
    let bit = sites::flag(p.body, i);
    if !p.eva || p.sites & bit == 0 {
        return Err("在地标舱外长按 R 采样后登记".into());
    }
    let label = sites::get(p.body, i).label;
    match a {
        Action::Name(name)
            if !w.atlas.names.contains_key(&bit)
                && clean(&name, 12)
                && w.atlas.names.values().all(|x| x.name != name) =>
        {
            w.atlas.names.insert(
                bit,
                Entry {
                    name: name.clone(),
                    author: id,
                    checked: None,
                    utc: live.now,
                },
            );
            Ok(format!("{label} · 测站「{name}」加入公图"))
        }
        Action::Verify if p.arrays & bit != 0 => {
            let entry = w.atlas.names.get_mut(&bit).ok_or("先为测站命名")?;
            if entry.checked.is_some() {
                return Err("该站已有复核记录".into());
            }
            entry.checked = Some(id);
            w.pilots.get_mut(&id).unwrap().credits += 35;
            Ok(format!("{label} · 三点阵列已复核，+35 CR"))
        }
        _ => Err("测站已登记、名称重复或尚未完成三点测线".into()),
    }
}
pub(super) fn cards(w: &World, me: Id, live: &Live) -> Vec<Card> {
    let p = live.online.get(&me).copied().unwrap_or_default();
    let mut out = vec![Card::new(
        "勘测索引",
        format!("{} / {} 站", w.atlas.names.len(), sites::TOTAL),
        "在下方选天体与地标，标记后回到驾驶座。对准航点，按 J 跃迁，L 降落，离舰后长按 R 采样。\n\n在这里给队伍的测站起一个名字。任何人都能在原地按 V 布设三点测线，回到同一张卡复核。独航时勘测和复核可以由同一人完成。地名和私人记录不变。",
    )];
    for (b, body) in BODIES.iter().enumerate().take(5) {
        for i in 0..sites::count(b) {
            let bit = sites::flag(b, i);
            let site = sites::get(b, i);
            let here = p.eva && p.body == b && p.site == Some(i);
            let label = format!("{} · {}", body.name, site.label);
            let card = if let Some(e) = w.atlas.names.get(&bit) {
                let check = e.checked.map_or("未复核", |id| w.pilots[&id].name.as_str());
                let mut c = Card::new(
                    &e.name,
                    &label,
                    format!(
                        "{}  /  记录者 {:02} {}   ·   复核 {}\n{}   /   纬度 {:+.3}°   经度 {:+.3}°\n\n{}\n\n三点阵复核须在地标舱外，现场取样和 V 测线都要完成。",
                        label,
                        e.author,
                        w.pilots[&e.author].name,
                        check,
                        utc_stamp(e.utc),
                        site.lat,
                        site.lon,
                        site.field
                    ),
                );
                if here && e.checked.is_none() {
                    c = c.button(
                        "复核测站",
                        "三点测线 · 首次复核 +35 CR",
                        Order::Atlas(Action::Verify),
                    );
                }
                c
            } else {
                let mut c = Card::new(
                    site.label,
                    format!("{} · 待登记", body.name),
                    format!(
                        "{label}\n\n{}\n\n在舱外长按 R 采样。测站名限 12 字，全队沿用。",
                        site.field
                    ),
                );
                if here && p.sites & bit != 0 {
                    c = c.prompt(
                        "登记测站",
                        "首次登记后全队可见，名称固定",
                        |s| Order::Atlas(Action::Name(s)),
                    );
                }
                c
            };
            if here {
                out.insert(0, card.go(b, i));
            } else {
                out.push(card.go(b, i));
            }
        }
    }
    out
}
