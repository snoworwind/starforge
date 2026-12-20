//! Three live bearings locate the lost mail relay. This is deliberately separate
//! from the lifetime biome sample cap; even a complete atlas can start here.

use super::{Contract, Expedition, Frontier, Goal, RouteProgress, Sample, Step};
use serde::{Deserialize, Serialize};

pub const ROUTE: Expedition = Expedition {
    id: "wind_post",
    name: "风中邮局",
    desc: "一座停播的邮局每晚都在清点信件。徒步找回最后一袋邮件，为补给委托开通长期加成。",
    rank: 0,
    steps: &[
        step!(
            "C 扫描 · 双点测向",
            "在任意星球下船按 C 记录 A，沿直线走至少 64m 再扫 B。只计接取后的扫描，不受图鉴上限影响。",
            Goal::Bearings(2)
        ),
        step!(
            "给唱针配重",
            "两段杂音叠出了同一把嗓音。用岩石压稳老唱机，再给电刷填碳。",
            Goal::Deliver(&[("stone", 12), ("carbon", 8)])
        ),
        step!(
            "C 扫描 · 侧向定位",
            "录音后面还有另一道声音。从 B 左转或右转 90°，横走至少 64m 再按 C。远离整条 AB 直线，不要沿原路前进。",
            Goal::Bearings(3)
        ),
        step!(
            "最后一袋信",
            "是孩子们在念寄往未来的信。邮袋里有纸信，也有声音。选择首发业务并交付，结局只记一次。",
            Goal::Dispatch
        ),
    ],
};

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Service {
    Archive,
    #[default]
    #[serde(other)]
    Express,
}

impl Service {
    pub const ALL: [Self; 2] = [Self::Express, Self::Archive];

    pub fn name(self) -> &'static str {
        match self {
            Self::Express => "家书快递",
            Self::Archive => "声音档案",
        }
    }

    pub fn cargo(self) -> &'static [(&'static str, i32)] {
        match self {
            Self::Express => &[("planks_b", 12), ("wire", 4)],
            Self::Archive => &[("glass_b", 4), ("circuit", 1)],
        }
    }

    pub fn reward(self) -> (i32, i32) {
        match self {
            Self::Express => (1650, 5),
            Self::Archive => (750, 11),
        }
    }

    pub fn bonus(self) -> &'static str {
        match self {
            Self::Express => "委托信用点 +12%",
            Self::Archive => "每单研究数据 +1",
        }
    }

    pub fn epilogue(self) -> &'static str {
        match self {
            Self::Express => "第一封信追上了迁徙的船队。收信人握着儿时的笔迹，回寄了一张全家福。",
            Self::Archive => "第一段录音在港口响起。一位老人跟着童声唱完了最后一句。",
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Post {
    pub points: Vec<Sample>,
    /// Final dispatch fixes the story, not the service available to future orders.
    pub ending: Service,
    pub service: Service,
}

pub const GAP: f32 = 64.0;

impl Post {
    pub(super) fn is_empty(&self) -> bool {
        self.points.is_empty()
            && self.ending == Service::Express
            && self.service == Service::Express
    }

    /// Distance that counts for the next bearing: radius for B, perpendicular
    /// distance to the infinite AB line for C (not just distance from B).
    pub fn separation(&self, x: f32, z: f32) -> f32 {
        match self.points.as_slice() {
            [a] => (x - a.x).hypot(z - a.z),
            [a, b, ..] => {
                let (dx, dz) = (b.x - a.x, b.z - a.z);
                ((x - a.x) * dz - (z - a.z) * dx).abs() / dx.hypot(dz).max(1.0)
            }
            [] => 0.0,
        }
    }

    pub(super) fn record(&mut self, sample: &Sample, limit: usize) {
        if self.points.len() >= limit
            || !(sample.x.abs() <= 1_000_000.0 && sample.z.abs() <= 1_000_000.0)
            || self
                .points
                .first()
                .is_some_and(|a| a.seed != sample.seed || self.separation(sample.x, sample.z) < GAP)
        {
            return;
        }
        self.points.push(sample.clone());
    }

    pub(super) fn sanitize(&mut self, route: Option<&RouteProgress>) {
        let Some(progress) = route else {
            *self = Self::default();
            return;
        };
        let cap = if progress.stage < 2 { 2 } else { 3 };
        for point in std::mem::take(&mut self.points).into_iter().take(3) {
            self.record(&point, cap);
        }
        if progress.stage < ROUTE.steps.len() {
            self.ending = Service::default();
            if progress.stage + 1 < ROUTE.steps.len() {
                self.service = Service::default();
            }
        }
    }
}

impl Frontier {
    pub(super) fn post_scan_limit(&self) -> Option<usize> {
        let stage = self.routes.get(ROUTE.id)?.stage;
        match ROUTE.steps.get(stage)?.goal {
            Goal::Bearings(n) => Some(n),
            _ => None,
        }
    }

    pub fn reset_bearings(&mut self) -> Result<(), &'static str> {
        let limit = self.post_scan_limit().ok_or("仅测向阶段可以重新选址")?;
        if self.post.points.len() >= limit {
            return Err("测向完成，请领取阶段奖励");
        }
        // Never rewind the paid stage, even if replacing A and B in stage 3.
        self.post.points.clear();
        Ok(())
    }

    /// Also used from the scan hotkey: one lookup and no string allocation
    /// outside a live investigation. Off-world scans never displace the origin.
    pub fn post_scan_hint(&self, seed: u32, x: f32, z: f32) -> Option<String> {
        let limit = self.post_scan_limit()?;
        let points = &self.post.points;
        if points.len() >= limit {
            return Some("风中邮局 · 测向完成！L → 远征故事领取奖励".into());
        }
        let Some(a) = points.first() else {
            return Some("风中邮局 · 下船后按 C 记录起点 A".into());
        };
        if a.seed != seed {
            return Some("风中邮局 · 不在原星球，可在 L → 远征故事重新选址".into());
        }
        let (target, direction) = if points.len() == 1 {
            ("B", "离 A")
        } else {
            ("C", "垂直离开 AB")
        };
        let distance = self.post.separation(x, z);
        let hint = if distance >= GAP {
            format!("已到范围，按 C 记录 {target}")
        } else {
            format!(
                "{direction} {:.0}/{GAP}m · 满 {GAP}m 按 C",
                distance.floor()
            )
        };
        Some(format!("风中邮局 · {}/{limit} · {hint}", points.len()))
    }

    pub fn post_open(&self) -> bool {
        self.routes
            .get(ROUTE.id)
            .is_some_and(|r| r.stage >= ROUTE.steps.len())
    }

    pub fn set_service(&mut self, service: Service) -> Result<(), &'static str> {
        if self
            .routes
            .get(ROUTE.id)
            .is_none_or(|r| r.stage < ROUTE.steps.len() - 1)
        {
            return Err("请先完成邮局测向");
        }
        self.post.service = service;
        Ok(())
    }

    pub fn order_reward(&self, contract: &Contract) -> (i32, i32) {
        let credits = contract.credits();
        let research = contract.rank as i32 + 1;
        if !self.post_open() {
            return (credits, research);
        }
        match self.post.service {
            Service::Express => (credits + credits * 12 / 100, research),
            Service::Archive => (credits, research + 1),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{data::Difficulty, frontier::CONTRACTS, inventory::Inventory, player::Player};
    use std::collections::HashMap;

    fn point(seed: u32, x: f32, z: f32) -> Sample {
        Sample { seed, x, z }
    }

    fn reload(f: &mut Frontier) {
        *f = serde_json::from_slice(&serde_json::to_vec(f).unwrap()).unwrap();
        f.sanitize();
    }

    fn advance(f: &mut Frontier, p: &mut Player) -> Result<(), &'static str> {
        f.advance_route(ROUTE.id, p, &HashMap::new(), &[])
    }

    fn calibrated() -> (Frontier, Player) {
        let mut f = Frontier::default();
        let mut p = Player::new(Difficulty::Normal);
        f.start_route(ROUTE.id, &HashMap::new()).unwrap();
        f.scan("lush", point(1, 0.0, 0.0));
        f.scan("lush", point(1, 64.0, 0.0));
        advance(&mut f, &mut p).unwrap();
        f.scan("lush", point(1, 64.0, 64.0)); // Early third pulse: atlas only.
        assert_eq!(f.post.points.len(), 2);
        assert!(f.post_scan_hint(1, 64.0, 64.0).is_none());
        assert!(advance(&mut f, &mut p).is_err());
        p.inv.add_item("stone", 12);
        p.inv.add_item("carbon", 8);
        advance(&mut f, &mut p).unwrap();
        reload(&mut f);
        assert_eq!(p.inv.count_item("stone"), 0);
        assert_eq!(p.inv.count_item("carbon"), 0);
        assert_eq!(f.post.points.len(), 2);
        (f, p)
    }

    #[test]
    fn previous_atlas_pulses_do_not_leak_and_full_atlas_still_works() {
        let mut f = Frontier::default();
        for x in [0.0, 64.0, 128.0] {
            assert!(f.scan("lush", point(1, x, 0.0)));
        }
        assert!(f.post_scan_hint(1, 0.0, 0.0).is_none());
        f.start_route(ROUTE.id, &HashMap::new()).unwrap();
        reload(&mut f);
        assert!(f.post.points.is_empty());
        assert!(!f.scan("unknown", point(1, 64.0, 0.0)));
        assert!(!f.scan("lush", point(1, 64.0, f32::NAN)));
        assert!(f.post.points.is_empty());
        assert!(!f.scan("lush", point(1, 0.0, 0.0)));
        f.start_route("shelter", &HashMap::new()).unwrap();
        f.scan("lush", point(1, 63.99, 0.0));
        f.scan("lush", point(2, 64.0, 0.0));
        assert!(f.post_scan_hint(2, 64.0, 0.0).unwrap().contains("重新选址"));
        assert_eq!(f.post.points.len(), 1);
        assert!(!f.scan("lush", point(1, 64.0, 0.0)));
        reload(&mut f);
        f.start_route(ROUTE.id, &HashMap::new()).unwrap();
        assert_eq!(f.post.points.len(), 2);
        assert_eq!(f.samples["lush"].len(), 3);
        assert!(f.reset_bearings().is_err());
    }

    #[test]
    fn third_bearing_needs_cross_track_separation_and_can_be_relocated() {
        let (mut f, mut p) = calibrated();
        f.scan("lush", point(1, -400.0, 0.0));
        f.scan("lush", point(1, 64.0, 63.99));
        f.scan("lush", point(2, 0.0, 800.0));
        assert!(advance(&mut f, &mut p).is_err());
        assert!(f.set_service(Service::Archive).is_err());
        f.reset_bearings().unwrap();
        reload(&mut f);
        assert_eq!(f.route_progress(&ROUTE, &p, &HashMap::new(), &[]), (0, 3));
        assert_eq!(f.reputation, 10);
        assert_eq!(p.credits, 400);
        f.scan("frozen", point(2, 0.0, 0.0));
        f.scan("frozen", point(2, 60.0, 80.0));
        f.scan("frozen", point(2, 600.0, 800.0));
        assert_eq!(f.post.points.len(), 2);
        f.scan("frozen", point(2, -80.0, 60.0));
        reload(&mut f);
        assert_eq!(f.post.points.len(), 3);
        advance(&mut f, &mut p).unwrap();
        assert_eq!(p.credits, 600);
        assert!(f.reset_bearings().is_err());
    }

    #[test]
    fn dispatch_is_atomic_and_both_endings_survive_service_changes() {
        let camp = CONTRACTS.iter().find(|c| c.id == "camp").unwrap();
        for ending in Service::ALL {
            let (mut f, mut p) = calibrated();
            f.scan("lush", point(1, 64.0, -64.0));
            advance(&mut f, &mut p).unwrap();
            f.set_service(ending).unwrap();
            reload(&mut f);
            assert_eq!(f.post.service, ending);
            assert_eq!(f.order_reward(camp), (camp.credits(), 1));
            assert!(advance(&mut f, &mut p).is_err());
            p.inv = Inventory {
                slots: vec![None; 2],
            };
            for &(item, count) in ending.cargo() {
                p.inv.add_item(item, count + 1);
            }
            let before = p.inv.slots.clone();
            assert!(advance(&mut f, &mut p).is_err());
            assert_eq!(p.inv.slots, before);
            assert_eq!(p.credits, 600);
            assert_eq!(f.reputation, 15);
            assert!(!f.post_open());
            p.inv.slots.push(None);
            p.dead = true;
            assert!(advance(&mut f, &mut p).is_err());
            p.dead = false;
            advance(&mut f, &mut p).unwrap();
            let (credits, data) = ending.reward();
            assert_eq!(p.inv.count_item("data"), data);
            assert_eq!(p.credits, 600 + credits);
            assert_eq!(f.reputation, 45);
            for &(item, _) in ending.cargo() {
                assert_eq!(p.inv.count_item(item), 1);
            }
            for service in Service::ALL {
                f.active[0] = Some(camp.id.into());
                f.set_service(service).unwrap();
                reload(&mut f);
                assert_eq!(f.post.ending, ending);
                assert!(advance(&mut f, &mut p).is_err());
                p.inv = Inventory::default();
                for &(item, n) in camp.cargo {
                    p.inv.add_item(item, n);
                }
                let expected = match service {
                    Service::Express => (camp.credits() * 112 / 100, 1),
                    Service::Archive => (camp.credits(), 2),
                };
                assert_eq!(f.order_reward(camp), expected);
                let old = p.credits;
                f.finish_order(0, &mut p).unwrap();
                assert_eq!((p.credits - old, p.inv.count_item("data")), expected);
            }
        }
    }

    #[test]
    fn legacy_claims_survive_and_untrusted_bearings_are_bounded() {
        let mut f: Frontier = serde_json::from_str(r#"{"milestones":["pioneer"]}"#).unwrap();
        f.sanitize();
        assert!(f.milestones.contains("pioneer"));
        assert!(!f.post_open() && f.post.points.is_empty());
        assert!(serde_json::to_value(&f).unwrap().get("post").is_none());
        f.start_route(ROUTE.id, &HashMap::new()).unwrap();
        f.post.points = vec![
            point(1, 0.0, 0.0),
            point(1, 0.0, 1.0),
            point(2, 500.0, 0.0),
            point(1, 90.0, 0.0),
        ];
        f.post.service = Service::Archive;
        reload(&mut f);
        assert_eq!(f.post.points.len(), 1);
        assert_eq!(f.post.service, Service::Express);
    }
}
