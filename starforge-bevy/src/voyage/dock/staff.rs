//! Permanent station roster. Identity is a function of the port and post.
//! No offscreen NPC ticks, position reseeding or simulated shop restocks.
use super::*;
pub(in crate::voyage) const POSTS: [f32; 3] = [-4., 0., 4.];
const FAMILIES: [&str; 14] = [
    "陆", "周", "顾", "苏", "唐", "许", "陈", "罗", "洛", "白", "宋", "韩", "夏", "程",
];
const NAMES: [&str; 9] = ["青", "逸", "川", "时雨", "岚", "知远", "望舒", "淮", "星野"];
pub(in crate::voyage) fn name(body: usize, id: usize) -> String {
    let n = body * 3 + id;
    format!(
        "{}{}   /   {}",
        FAMILIES[n % 14],
        NAMES[n / 14],
        ["新境开拓局", "深空航运集团", "星际科学院"][id]
    )
}
pub(in crate::voyage) fn greeting(body: usize) -> &'static str {
    match body {
        2 => "你看，海岸线和家里一样。夜里那些移动的光点，全是我们带来的船。",
        3 => "站里的望远镜对着静海。这里的月亮还没有故乡那串脚印。",
        4 => "去奥林帕斯山前记得带上冷箱。这里的一管岩样，能让故乡的孩子摸到另一颗火星。",
        5..=8 => "外侧航路信号迟，千万看清发射时间。这里的星图欢迎你添上新的一笔。",
        32..=39 => "这片天空的太阳和家里不一样。远处的红光是这里的白昼。",
        _ => "我随先遣船穿过虫洞，在这里等下一位访客。今天终于能在值班簿上写下你的船号了。",
    }
}
impl Visit {
    pub(in crate::voyage) fn nearby(&self) -> Option<usize> {
        (self.pos.x < -3.0)
            .then(|| POSTS.iter().position(|z| (self.pos.y - z).abs() < 1.3))
            .flatten()
    }
}

pub(super) fn converse(pass: &mut Passport, f: &mut Flight, keys: &ButtonInput<KeyCode>) -> bool {
    use KeyCode::*;
    let Some(v) = f.station.as_mut() else {
        return false;
    };
    let Some(id) = v.talking else {
        if keys.just_pressed(KeyE)
            && let Some(id) = v.nearby()
        {
            v.talking = Some(id);
            f.notice.clear();
            return true;
        }
        return false;
    };
    if keys.any_just_pressed([Escape, KeyE, KeyB]) {
        v.talking = None;
        f.notice.clear();
        return true;
    }
    let Some(key) = [Digit1, Digit2, Digit3, Digit4, Digit5]
        .iter()
        .position(|k| keys.just_pressed(*k))
    else {
        return true;
    };
    let cmd = match id {
        1 => missions::desk::offer(&pass.log, key).1,
        2 if key == 0 => missions::desk::report(&pass.log).1,
        _ => None,
    };
    if let Some(cmd) = cmd {
        missions::execute(pass, f, cmd);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voyage::tests::{input, log, simulation};
    use KeyCode::*;

    #[test]
    fn fixed_roster_is_unique_and_counters_are_reachable() {
        let mut seen = std::collections::HashSet::new();
        for b in 0..BODIES.len() {
            for (i, z) in POSTS.into_iter().enumerate() {
                assert!(seen.insert(name(b, i)));
                let pos = Vec2::new(-3.6, z);
                assert!(Visit::walkable(pos));
                assert!(!Visit::walkable(Vec2::new(-4.7, z)));
                assert_eq!(Visit { pos, ..default() }.nearby(), Some(i));
            }
        }
    }

    #[test]
    fn one_observation_funds_a_trade_without_advancing_the_story() {
        let mut app = simulation();
        {
            let l = &mut app.world_mut().resource_mut::<Passport>().log;
            l.sim.stage = Stage::Docked;
            l.sim.mode = dynamics::Mode::Autopilot;
            l.sim.dock = Some(dynamics::station(2, l.utc));
            l.orbital = 0;
        }
        input(&mut app, None, 2);
        input(&mut app, Some(KeyB), 1);
        let stand = |app: &mut App, id: usize| {
            app.world_mut()
                .resource_mut::<Flight>()
                .station
                .as_mut()
                .unwrap()
                .pos = Vec2::new(-3.6, POSTS[id]);
            input(app, Some(KeyE), 1);
        };
        stand(&mut app, 2);
        input(&mut app, Some(Digit1), 1);
        assert_eq!(log(&app).ops.credits, 0);
        input(&mut app, Some(Escape), 1);
        app.world_mut()
            .resource_mut::<Flight>()
            .station
            .as_mut()
            .unwrap()
            .pos = Vec2::new(0., 9.);
        input(&mut app, Some(KeyE), 22);
        stand(&mut app, 2);
        input(&mut app, Some(Digit1), 1);
        input(&mut app, Some(Digit1), 1);
        assert_eq!(log(&app).ops.credits, 40);
        input(&mut app, Some(KeyE), 1);
        stand(&mut app, 1);
        input(&mut app, Some(Digit1), 1);
        assert!(log(&app).ops.credits < 40);
        assert!(missions::loaded(log(&app)));
        assert_eq!(log(&app).ops.step, 0);
        let stored: Journal =
            serde_json::from_slice(&serde_json::to_vec(log(&app)).unwrap()).unwrap();
        assert!(stored.valid() && missions::desk::report(&stored).1.is_none());
    }
}
