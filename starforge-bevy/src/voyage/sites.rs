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
pub(super) const TOTAL: usize = 16;
pub(super) fn count(body: usize) -> usize {
    match body {
        2 => 4,
        0..5 => 3,
        _ => 0,
    }
}

/// The original landmark bits remain fixed. The new coastal landing
/// occupies the previously unused high bit of the expedition log.
pub(super) fn flag(body: usize, index: usize) -> u16 {
    debug_assert!(index < count(body));
    let bit = if body == 2 && index == CORSICA {
        15
    } else {
        3 * body + index
    };
    1 << bit
}
pub(super) fn get(id: usize, index: usize) -> Site {
    if id == 2 && index == CORSICA {
        return Site {
            label: "科西嘉西岸",
            lat: 42.375,
            lon: 8.639,
            field: "地中海西部的花岗岩岬角。沿西岸向南飞行，观察浅湾、离岸礁和林线之间的海蚀台地。",
        };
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
    Position {
        up,
        east: nav::east(up),
        ..Position::anchor(id)
    }
}
pub(super) fn near(p: Position) -> Option<usize> {
    (0..count(p.body)).find(|&index| orbit(p.body, index).up.distance(p.up) * p.radius() < 35_000.)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_reference_points_allow_exit_and_reboarding() {
        let mut seen = 0_u16;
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
}
