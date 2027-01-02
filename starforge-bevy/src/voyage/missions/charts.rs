//! The post-inquiry manifests reuse survey evidence. No local time window
//! or unrepeatable flight event can strand an old expedition.
use super::*;

pub(super) struct Port {
    pub title: &'static str,
    pub brief: &'static str,
    pub bulk: Shipment,
    pub reserve: Shipment,
}

pub(super) struct Shipment {
    pub goals: &'static [Goal],
    pub reply: &'static str,
}

pub(super) const PORTS: [Port; 3] = [
    Port {
        title: "月球的高程图",
        brief: "静海站要一份月面导航底图。要把副本送到第谷，请先测量当地两点高差。",
        bulk: Shipment {
            goals: &[Sealed(3)],
            reply: "静海站把图投上穹顶。第一批乘客找到自己的降落点时，大家都站了起来。",
        },
        reserve: Shipment {
            goals: &[Sealed(3), Transect(3, 2)],
            reply: "第谷的测线也有了坐标。就算中继中断，勘探员也能靠副本找回飞船。",
        },
    },
    Port {
        title: "火星的风口",
        brief: "火星轨道站需要尘样校准光学导航。第二份图要覆盖水手峡谷，需补采峡谷样本。",
        bulk: Shipment {
            goals: &[Sealed(4)],
            reply: "火星站签收。新图加入了沙尘对比标记，逆光也能看清山脊。",
        },
        reserve: Shipment {
            goals: &[Sealed(4), Site(4, 1)],
            reply: "峡谷探测车把副本装进了车载终端。出发前，它把第一张岩壁照片传回了站里。",
        },
    },
    Port {
        title: "地球的留白",
        brief: "地球站收集首版生态图。若同时发行保护区副本，请先为呼伦贝尔和长白山北麓各取一个样。",
        bulk: Shipment {
            goals: &[Filed(2)],
            reply: "总图把海岸和森林标成绿色。图上没有人类城市，只有一道从天际经过的航迹。",
        },
        reserve: Shipment {
            goals: &[Site(2, 1), Site(2, 2)],
            reply: "两份样本的编号都写入了生态图。下次来到这里的人能找到采样点，也知道哪里需要绕开。",
        },
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_depots_can_reuse_existing_surveys_and_keep_their_options_distinct() {
        for (port, body) in PORTS.iter().zip([3, 4, 2]) {
            assert!(port.title.chars().count() <= 8 && port.brief.chars().count() <= 70);
            assert_ne!(port.bulk.goals, port.reserve.goals);
            for shipment in [&port.bulk, &port.reserve] {
                assert!((1..=2).contains(&shipment.goals.len()));
                assert!(shipment.reply.chars().count() <= 80);
                for &goal in shipment.goals {
                    match goal {
                        Site(b, i) | Transect(b, i) => assert!(b == body && i < sites::count(b)),
                        Filed(b) | Sealed(b) => assert_eq!(b, body),
                        _ => panic!("a depot needs archived evidence, found {goal:?}"),
                    }
                }
            }
        }
    }
}
