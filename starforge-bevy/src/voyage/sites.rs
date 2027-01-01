//! Alternate expedition coordinates, all in degrees east and north. The
//! landmarks carry no spatial partition: all of them use the same sphere.
use super::*;

#[derive(Clone, Copy)]
pub(super) struct Site {
    pub label: &'static str,
    pub lat: f64,
    pub lon: f64,
    pub field: &'static str,
}
const EXTRA: [[Site; 2]; 5] = [
    [
        Site {
            label: "拉赫玛尼诺夫盆地",
            lat: 27.6,
            lon: 57.6,
            field: "直径约 290 千米的双环撞击盆地。坑底较平滑的区域记录了晚期的火山活动。",
        },
        Site {
            label: "伦勃朗盆地",
            lat: -32.9,
            lon: 87.9,
            field: "南半球的古老撞击构造。受挤压的皱脊和伸展裂谷在盆地内部交错。",
        },
    ],
    [
        Site {
            label: "阿佛洛狄忒高地",
            lat: -10.,
            lon: 93.,
            field: "金星赤道南侧的广阔高地。熔岩平原和变形强烈的镶嵌地形交错分布。",
        },
        Site {
            label: "阿尔法区",
            lat: -25.5,
            lon: 0.3,
            field: "早期雷达勘测辨认出的高反射区。交叉断裂带构成了复杂的格网。",
        },
    ],
    [
        Site {
            label: "呼伦贝尔草原",
            lat: 48.30,
            lon: 118.30,
            field: "东亚温带草原。沿地面掠过缓丘，观察低角度日光下草场与坡向的色差。",
        },
        Site {
            label: "长白山北麓",
            lat: 42.36,
            lon: 128.19,
            field: "长白山火山群北侧。针阔混交林在海拔升高时逐渐让位于针叶林。",
        },
    ],
    [
        Site {
            label: "静海",
            lat: 0.674,
            lon: 23.473,
            field: "古老的撞击盆地被玄武岩熔岩覆盖。这里也是人类第一次踏上月面的地区。",
        },
        Site {
            label: "第谷环形山",
            lat: -43.31,
            lon: -11.36,
            field: "南部高地的年轻撞击坑。抛射物在月面留下绵延上千千米的辐射纹。",
        },
    ],
    [
        Site {
            label: "水手峡谷",
            lat: -13.6,
            lon: -69.7,
            field: "横跨火星赤道的巨大峡谷系统。谷底与周围高原之间的落差可达数千米。",
        },
        Site {
            label: "阿瑞斯谷",
            lat: 19.13,
            lon: -33.22,
            field: "古代洪水冲刷过的流出河道。洪积平原上散布着来自上游的碎石。",
        },
    ],
];
pub(super) const CORSICA: usize = 3;
// Keep the seaward gear off the granite in both the preview and capture.
pub(super) const COAST_YAW: f32 = 135_f32.to_radians();
const EARTH: [Site; 16] = [
    Site {
        label: "科西嘉西岸",
        lat: 42.297,
        lon: 8.64525, // Natural clearing west of the coastal treeline.
        field: "波尔托湾北岸。向西南俯瞰浅滩，沿岸向西飞过离岸礁，观察林线下的花岗岩岬角。",
    },
    Site {
        label: "亚马逊雨林",
        lat: -3.090503,
        lon: -62.055328,
        field: "亚马逊盆地中部。向北飞过林冠，寻找漫滩里弯曲的水道、浅滩和林缘灌丛。",
    },
    Site {
        label: "撒哈拉沙漠",
        lat: 24.,
        lon: 15.,
        field: "利比亚南部。侧光下，弯月形沙丘的背风坡投下阴影，沙脊之间露出深色砾地。",
    },
    Site {
        label: "格陵兰冰盖",
        lat: 69.4,
        lon: -49.6,
        field: "格陵兰西部。冰盖向海岸倾斜，冰雪间露出蓝冰，沿冰缘可见密集裂隙。",
    },
    Site {
        label: "欧洲阿尔卑斯山",
        lat: 46.53777,
        lon: 10.019921,
        field: "欧洲中南部的高山带。观察两侧山脊交错形成的尖峰，以及积雪与裸岩的分界。",
    },
    Site {
        label: "南阿尔卑斯山",
        lat: -43.641224,
        lon: 170.120855,
        field: "新西兰南岛的山脉。湿润的海洋气流在山前抬升，山脊间有深谷和大片积雪。",
    },
    Site {
        label: "巴塔哥尼亚冰原",
        lat: -49.32849,
        lon: -73.080432,
        field: "南安第斯山脉。冰舌从高处沿支谷伸向低地，边缘夹着岩屑和冰碛。",
    },
    Site {
        label: "勃朗峰",
        lat: 45.788775,
        lon: 6.860826,
        field: "从意大利一侧的山谷向北仰望勃朗峰。冰川切割山体，留下陡壁和狭长的山脊。",
    },
    Site {
        label: "富士山",
        lat: 35.342157,
        lon: 138.745527,
        field: "富士山东南坡的宝永火口。向西北爬升，观察火口边缘如何截断火山锥的缓坡。",
    },
    Site {
        label: "科罗拉多大峡谷",
        lat: 36.104532,
        lon: -112.313944,
        field: "从南缘向北越过崖顶。科罗拉多河及其支流切入高原，留下层层台地和深沟。",
    },
    Site {
        label: "优胜美地",
        lat: 37.746259,
        lon: -119.579272,
        field: "冰川拓宽了内华达山脉西坡的河谷。沿谷底向西飞行，可见两侧陡立的花岗岩壁。",
    },
    Site {
        label: "喀喇昆仑",
        lat: 35.844387,
        lon: 76.519645,
        field: "乔戈里峰南麓。沿冰川向北飞行，观察雪坡之间露出的暗色山脊与冰川支流。",
    },
    Site {
        label: "迪纳利山",
        lat: 63.045035,
        lon: -151.018893,
        field: "阿拉斯加山脉的冰雪高地。向北抬头可见迪纳利山南壁，冰舌从陡峭山脊间流出。",
    },
    Site {
        label: "马丘比丘",
        lat: -13.162986,
        lon: -72.545351,
        field: "秘鲁安第斯山脉。沿山脊向北飞行，俯瞰乌鲁班巴河绕过陡峭山峰形成的河曲。",
    },
    Site {
        label: "乞力马扎罗山",
        lat: -3.074177,
        lon: 37.35643,
        field: "东非高原上的基博峰。向西北越过火山口边缘，观察环形山脊与山顶冰雪。",
    },
    Site {
        label: "虎跳峡",
        lat: 27.206579,
        lon: 100.088209,
        field: "从哈巴雪山一侧向东飞越金沙江，观察虎跳峡两岸的陡壁，远眺对岸的玉龙雪山。",
    },
];
pub(super) const TOTAL: usize = 15 + EARTH.len();
// Journal::valid uses the next bit as its exclusive upper bound.
const _: () = assert!(TOTAL < u32::BITS as usize);
pub(super) fn count(body: usize) -> usize {
    match body {
        2 => CORSICA + EARTH.len(),
        0..5 => 3,
        9.. if body < BODIES.len() => 1,
        _ => 0,
    }
}

/// The first 15 bits belong to the original five worlds. Keep Corsica at bit 15.
/// Additional Earth destinations follow it without shifting other worlds.
pub(super) fn flag(body: usize, index: usize) -> u32 {
    debug_assert!(index < count(body));
    // Journal flags remain the legacy 31-site achievement mask.
    if body >= 9 {
        return 0;
    }
    let bit = if body == 2 && index >= CORSICA {
        15 + index - CORSICA
    } else {
        3 * body + index
    };
    1 << bit
}
pub(super) fn get(id: usize, index: usize) -> Site {
    if id == 2 && index >= CORSICA {
        return EARTH[index - CORSICA];
    }
    if id < 5 && index > 0 {
        return EXTRA[id][(index - 1) % 2];
    }
    let b = &BODIES[id];
    Site {
        label: b.site,
        lat: b.lat,
        lon: b.lon,
        field: b.note,
    }
}
pub(super) fn orbit(id: usize, index: usize) -> Position {
    let s = get(id, index);
    let up = nav::normal(s.lat, s.lon);
    let arrival = Position::anchor(id);
    Position {
        up,
        east: nav::east(up),
        // A small initial yaw puts the Tranquillitatis boulder between
        // feet. Manual turns still use the normal rock contact tests.
        yaw: if (id, index) == (3, 1) {
            5_f32.to_radians()
        } else {
            arrival.yaw
        },
        ..arrival
    }
}
pub(super) fn near(p: Position) -> Option<usize> {
    (0..count(p.body)).find(|&index| {
        orbit(p.body, index).up.distance(p.up) * p.radius() < 35_000_f64.min(0.08 * p.radius())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn new_sites_fit_landing_gear_and_allow_boarding() {
        for body in 9..BODIES.len() {
            assert_eq!(count(body), 1);
            let mut log = Journal::new(body);
            log.ship = orbit(body, 0);
            assert_eq!(near(log.ship), Some(0));
            assert_eq!(terrain::landing_hazard(log.ship), None, "body {body}");
            land(&mut log);
            assert!(disembark(&mut log), "body {body}");
            log.record();
            assert!(log.valid(), "body {body}");
        }
    }
    #[test]
    fn all_reference_points_allow_exit_and_reboarding() {
        let mut seen = 0_u32;
        for body in 0..5 {
            for index in 0..count(body) {
                let mut log = Journal::new(body);
                log.ship = orbit(body, index);
                assert_eq!(near(log.ship), Some(index));
                assert!(!terrain::is_water(log.ship));
                land(&mut log);
                assert!(disembark(&mut log));
                assert!(airlock(log.ship).distance(log.eye().world()) < 15.);
                log.record();
                assert!(log.valid());
                assert_eq!(log.sites, flag(body, index));
                assert_eq!(log.sites & seen, 0);
                seen |= log.sites;
            }
        }
        assert_eq!(seen.count_ones() as usize, TOTAL);
    }

    #[test]
    fn chart_can_reverse_and_revisit_old_landmarks_without_claiming_new_ones() {
        let mut f = Flight {
            target: 2,
            ..default()
        };
        f.cycle(true);
        assert_eq!(f.site(), count(2) - 1);
        let mut record = serde_json::to_value(Journal::new(2)).unwrap();
        record["sites"] = serde_json::json!(u16::MAX);
        let mut log: Journal = serde_json::from_value(record).unwrap();
        assert!(log.valid());
        assert_eq!(flag(2, CORSICA), 1 << 15);
        for body in 0..5 {
            for i in 0..3 {
                assert_eq!(flag(body, i), 1 << (3 * body + i));
            }
        }
        for _ in 0..count(2) {
            f.cycle(false);
            let mark = flag(2, f.site());
            assert_eq!(log.sites & mark != 0, f.site() <= CORSICA);
            log.sites |= mark;
        }
        let mut saved: Journal =
            serde_json::from_slice(&serde_json::to_vec(&log).unwrap()).unwrap();
        assert_eq!(saved.sites.count_ones() as usize, TOTAL);
        assert!(saved.valid());
        saved.sites |= 1 << TOTAL;
        assert!(!saved.valid());
    }
}
