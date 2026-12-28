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
        title: "月球的覆土",
        brief: "静海的地下库可以接收全部原种。第谷还留着一座空窖。若要分一批过去，当地须先取得两处月壤样本，核定窖顶的覆土。",
        bulk: Shipment {
            goals: &[Sealed(3)],
            reply: "静海收讫。夜班检查门封，发现一粒麦子嵌在箱底的毡布里。清点两遍，一粒不少。那粒麦子是上一趟船留下的。",
        },
        reserve: Shipment {
            goals: &[Sealed(3), Transect(3, 2)],
            reply: "第谷交接完毕。铺完最后一层月壤，窖顶就和四周一样平。工程队在两头各插了一根细杆。",
        },
    },
    Port {
        title: "火星的风口",
        brief: "火星总库的冷机已经试过新轴封。水手峡谷下方还有一座小库，重新启用前，须取当地的尘样，选配进气滤网。",
        bulk: Shipment {
            goals: &[Sealed(4)],
            reply: "全部入库。架上原来有一排空位，夜里巡查，从那里能望到走廊尽头的钟。现在得绕到另一头去看。",
        },
        reserve: Shipment {
            goals: &[Sealed(4), Site(4, 1)],
            reply: "峡谷的车沿旧路下去。到半山腰，天黑了一次。转过石壁又亮起来。温度计一路都在记，回来的纸带上有一个很浅的凹口。",
        },
    },
    Port {
        title: "地球的试验田",
        brief: "地球总库按归档的轨道记录安排接船。另一份申请来自两座育种站。呼伦贝尔和长白山北麓的试验田都要附上土样。",
        bulk: Shipment {
            goals: &[Filed(2)],
            reply: "地球总库签收。七十三克羊草排在春播试验的第三批，样袋已转交呼伦贝尔试验站。随袋有一幅旧河道图。",
        },
        reserve: Shipment {
            goals: &[Site(2, 1), Site(2, 2)],
            reply: "两站各收了一份。长白山只取了少量做萌发试验，其余封存。海拉尔河边的试验站把自己的那一份带到了地里。",
        },
    },
];

// Low bits identify the actual reserve locations: Tycho, Valles
// Marineris, and the two terrestrial stations. The two policies have
// different witnesses. A letter is reconstructed only from signed records.
pub(super) fn letter(mask: u8, policy: usize) -> &'static str {
    match (policy,mask) {
        (2,0)=>"小船离港时我在码头。回来时也在。三处总库的收货人都签了字。那袋羊草送到我手上，薄得很，隔着纸能摸出一截细梗。
我把它交给了去海拉尔的那班车。
叶禾",
        (2,1)=>"我跟小船去了第谷。卸完货，地面只剩两根杆子。
起飞以后我一直望着它们。先是两根，后来只剩一根。再高一些，认得出整座环形山了。
梁朔",
        (2,2)=>"峡谷的小库分到了一批种子。回程搭我们的车上来的，是个量风的人。
他一上船就睡着了。怀里的纸筒滚到舷窗底下，露出一小截红线，跟着船的振动轻轻地颤。
梁朔",
        (2,3)=>"给第谷和峡谷送货的两条小船都回来了。第三条还停在地球，船主请了几天假。
我在试验站见到她。她正把一块很大的网从草地上拉起来，好让底下的人进去数苗。
叶禾",
        (2,4)=>"长白山的封存单到了。河边那份已经播下。
船主捎来几张照片，第一张拍的是一支铅笔，横放在两条浅沟之间。我起先不懂。后来才看清笔尖旁边有一棵苗。
梁朔",
        (2,5)=>"第谷那份埋得深，河边这份覆土还不到一指。
我们那条船两处都去过。驾驶员问能不能给他留一点收下来的草籽。他说船上的离心机空着一格。
叶禾",
        (2,6)=>"有个船员把峡谷的风声带回来了。试验站也寄来一段，是河边录的。
前面很像。听到后来，河边那段有些细碎的响动。录音的人在信封背面写，草已经结籽。
梁朔",
        (2,7)=>"三条船各跑了两处。我搭最后一条回地球。
下船以后去了一趟河边。原来那根测量桩早就冲走了。隔着水，新长的草有一小片颜色深些。站里的人说，那是我们送回来的。
梁朔",
        (1,0)=>"整队进港，三处总库都交了回执。总重对上了。
我从草场那一栏里把七十三克单列出来。明年有人来查，按三号洲就能找到。
叶禾",
        (1,1)=>"第谷的第二份收据到时，我已经交班了。
接班人在第一份下面另起了一行。我昨晚去查过，头一行还在。
鲁青",
        (1,2)=>"峡谷小库的收据上有两个海拔。一个是轨道图上的，一个是库门外测的。
两边用的基准不同。我在栏头各添了几个字，两个数都留了下来。
叶禾",
        (1,3)=>"最后一批收据从第谷和峡谷来。回执到齐以后，地球总库才开了封。
那天的待泊费我算得很熟。过了些日子，又收到一张纸。上面记着那袋羊草出了多少苗。
叶禾",
        (1,4)=>"两路回执到齐时，地球那边已经错过了一场雨。试验站等了十二天。
第十三天寄来的观测表有点皱。最下一格写着深度，雨水洇到土里三厘米。
梁朔",
        (1,5)=>"第谷的种子入了窖。长白山那份也收好了。
河边那一份，站里寄来了两张照片。日期相隔七天。为了看清后来添的几根细叶，我把照片轮流压在窗上。
叶禾",
        (1,6)=>"峡谷的报告走了两条路，地球两站的报告也一样。
河边那张表上，观察员在风速栏里多写了几个字。风是从旧河道那边来的。
鲁青",
        (1,7)=>"所有回执都齐了。昨夜我把库里的旧地图摊开，拿新图盖在上面。
对着灯看，两条河之间有一块狭长的陆地。三号洲还在旧图上。
梁朔",
        _=>unreachable!("three signed routes and one of two policies"),
    }
}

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

    #[test]
    fn both_policies_remember_each_possible_depot_layout() {
        let mut seen = std::collections::HashSet::new();
        for policy in [1, 2] {
            for reserves in 0..=7 {
                let text = letter(reserves, policy);
                assert!(text.chars().count() <= 160);
                assert!(seen.insert(text));
            }
        }
    }
}
