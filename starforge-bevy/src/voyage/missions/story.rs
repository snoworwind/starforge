//! 《迟到的灯》. The recovered transmissions belong to one historical UTC
//! timeline. Travel and rest must never advance or retime that evidence.
use super::*;

pub(in crate::voyage) const COUNT: usize = 12;
pub(in crate::voyage) const DIAGNOSIS: usize = 10;

const MATERIAL: usize = 2;
const WITNESS: usize = 5;

/// Archive pages are reconstructed from decisions strictly *before* each
/// chapter. Reading an old page must not rewrite its question or its evidence.
pub(in crate::voyage) fn chapter(step: usize, choices: u16) -> Chapter {
    use Goal::*;

    let ash = choices & (1 << MATERIAL) != 0;
    let polar = choices & (1 << WITNESS) != 0;
    match step {
        0 => Chapter {
            title: "两盏灯",
            sender: "理赔员 · 叶禾",
            brief: "海王星轨道，十七号种子库。地球先收到准许靠泊的绿灯。不到半小时，停泵的红灯也到了。\n三条航线都停了。今早有人来问，一小袋草籽能不能单独放行。",
            goals: &[Orbit(2)],
            result: "地球收报簿，2093 年 2 月 28 日 UTC。绿灯 12:08:31，红灯 12:35:28。旧式报文只有灯色和本机序号。",
            pay: 70,
            options: &[Decision {
                label: "保留原始底稿",
                effect: "查阅值班录音和检修卷",
                reply: "叶禾　停航单是我签的。船东说梁朔瞒报了第二次停泵。随卷有一段机房录音。请从头听。前两声很轻，我换了耳机才听见。",
                guild: 0,
            }],
        },
        1 => Chapter {
            title: "静海的底色",
            sender: "冷库值班 · 梁朔",
            brief: "他们把那两声记成了扳手敲泵。检修时在滤芯里找到了铁。\n我的扳手含铬。那批滤芯用静海的玄武岩烧成，劳你带一管回来，看看石头里有什么。",
            goals: &[Site(3, 1)],
            result: "静海岩样也有铁峰。检修卷里的沉积物谱上，铬信号没有高出背景。仅凭这一点铁，分不清它的来处。",
            pay: 110,
            options: &[Decision {
                label: "登记对照样",
                effect: "保留样品和原始谱图",
                reply: "梁朔　我戴着手套摸不准，就把手套脱了。泵壳上还有一点振动。隔一层甲板，脚底下已经什么都觉不出来了。",
                guild: 0,
            }],
        },
        MATERIAL => Chapter {
            title: "两道密封",
            sender: "理赔员 · 叶禾",
            brief: "地球的收报底稿和静海的样品，请一同封存。泵的轴封有两层，砂填料和烧结环都出自火星。\n工坊只剩一个冷试台位。你打算拆哪一层的同批备件？",
            goals: &[Filed(2), SealSites(3, &[1])],
            result: "滤芯截面上有一圈暗红的碎屑。砂厂留着当班的分级筛，烧结厂留着窑温纸带。两份记录都能查到原料产地。",
            pay: 80,
            options: &[
                Decision {
                    label: "查河谷砂",
                    effect: "赴阿瑞斯谷，复验砂粒分级",
                    reply: "砂厂交接簿　夜班换筛。旧筛补过一次，补片朝下。随筛寄去的白纸请勿折叠，纸上粘的是卸筛时落下来的砂。",
                    guild: 2,
                },
                Decision {
                    label: "查火山灰",
                    effect: "赴奥林帕斯山，复验烧结工序",
                    reply: "烧结厂交接簿　三号窑提前进了降温段。纸速没变。交班时把两条纸带钉在了一起，起点对齐。",
                    guild: 1,
                },
            ],
        },
        3 => Chapter {
            title: "冷浸",
            sender: "冷库值班 · 梁朔",
            brief: if ash {
                "我们在常温下量过那批环，尺寸都合格。工厂用同一批灰烧了两只试环，一只照章保温，一只按旧纸带提早收火。请在船上装低温工坊。等环冷透，再量一次。"
            } else {
                "常温下，轴用手就能拨动。请在船上装一间低温工坊，把那只补过的筛和留样都用上。冷机要开够一夜。"
            },
            goals: &[Build(1)],
            result: if ash {
                "足时保温的那只仍然完好。提前收火的那只，内缘裂了一小段。两只用的都是实验室配的灰。"
            } else {
                "冷浸后，轴与衬套间的空隙窄了。补片边上漏下的几粒砂，比这道空隙宽。留样太少，还做不了第二次。"
            },
            pay: 70,
            options: &[Decision {
                label: "预留冷试台",
                effect: "用产地样品复核试验",
                reply: "梁朔　试验台占地方。十七号库当年腾出一面墙装冷机，拆下过一张很大的地图。门背后还留着一小截河。",
                guild: 1,
            }],
        },
        4 if ash => Chapter {
            title: "玻璃相",
            sender: "材料组 · 岑夏",
            brief: "降落时，细灰容易被吹走。奥林帕斯山的两个取样点，至少隔开六十米。\n两袋分开编号。我要看两份灰熔过以后，玻璃相沿着哪里断开。",
            goals: &[Transect(4, 0)],
            result: "两份灰分别烧成试环。缩短保温时间，冷浸后都见到沿孔隙延伸的裂纹。碎片的断口与检修照片相似。原环还在库里。",
            pay: 180,
            options: &[Decision {
                label: "重烧密封环",
                effect: "恢复原定的保温时长",
                reply: "岑夏　我在报告里写了「可复现」。旧环运回来以前，后面的格子留空。",
                guild: 1,
            }],
        },
        4 => Chapter {
            title: "筛下物",
            sender: "材料组 · 岑夏",
            brief: "阿瑞斯谷的砂随洪水走过很远。落在同一道浅沟里，粗细也能差出几倍。\n在地标内选两处，间隔六十米以上。样袋分开封口，保留落点。",
            goals: &[Transect(4, 2)],
            result: "两处都有带棱角的粗粒从补片边缘漏过。冷试时，一粒嵌在衬套里，轴上多出半圈擦痕。加一道筛后，试轴转完了全程。",
            pay: 180,
            options: &[Decision {
                label: "加装复检筛",
                effect: "新件采用双筛分级",
                reply: "岑夏　两份料我都留了一半。等原泵运回来，拆检的人还可以从头做一遍。",
                guild: 2,
            }],
        },
        WITNESS => Chapter {
            title: "第二次停泵",
            sender: "理赔员 · 叶禾",
            brief: "请把火星的两份样品封进货舱。\n我在重抄报损单。第一栏是梁朔的字。「库钟 08:00，主泵停。08:04，备泵接管。」第二栏是我的字。我填了地球收到红灯的时刻。",
            goals: if ash {
                &[SealProfile(4, 0)]
            } else {
                &[SealProfile(4, 2)]
            },
            result: "两封电报都由地球同一台钟记时。要把红灯和梁朔签字的那一分钟对上，还得核两地的钟。木星台有地球授时记录，天王星台收过库钟脉冲。",
            pay: 90,
            options: &[
                Decision {
                    label: "核地球钟",
                    effect: "向木星台调取钟差表",
                    reply: "木星台　那天的记录和木星射电谱用的是同一卷纸。校时线在最外缘。取谱的时候，白边请一并留下。",
                    guild: 0,
                },
                Decision {
                    label: "核冷库钟",
                    effect: "向天王星台调取整点脉冲",
                    reply: "天王星台　库钟的信号很弱。我们把前后十天的记录叠起来，才在底噪里认出那一列竖线。事故当天的原带另存。",
                    guild: 2,
                },
            ],
        },
        6 => Chapter {
            title: if polar {
                "整点脉冲"
            } else {
                "谱图的白边"
            },
            sender: "授时组 · 卢岱",
            brief: if polar {
                "天王星台有自己的铯钟。请把台里收到的整点脉冲连同本地时标一起封存。我会按当天的星历扣掉单程光时。"
            } else {
                "木星射电谱边上有两排短线。一排来自台里的铯钟，另一排是地球的授时信号。请把整幅谱图封存，我来扣掉单程光时。"
            },
            goals: if polar {
                &[Orbit(7), Filed(7)]
            } else {
                &[Orbit(5), Filed(5)]
            },
            result: if polar {
                "当天相邻两次整点的脉冲都在。扣去光时，与台里的独立时标相比，库钟偏差小于一秒。随卷红灯报文上辨出了土星转发戳。"
            } else {
                "两排线从页首一直排到页尾。校正光时后，地球接收钟偏差小于一秒。随卷红灯报文上辨出了土星转发戳。"
            },
            pay: 120,
            options: &[Decision {
                label: "抄录转发戳",
                effect: "核对土星台的收发队列",
                reply: "卢岱　把两份报文叠在透光板上，能看见红灯那一份多走了一站。那枚戳很淡，在纸的背面。",
                guild: 0,
            }],
        },
        7 => Chapter {
            title: "天线回转",
            sender: "中继值守 · 鲁青",
            brief: "那天检修，土星台只剩一副主天线。它转向地球的工夫，电报先存在机内。\n你船上装了中继站，就能读出那一页队列日志。请把进站和出站两栏分开。",
            goals: &[Build(2)],
            result: "红灯在土星台停留了 480 秒。队列里只有这一封。没有绿灯的入站记录。",
            pay: 80,
            options: &[Decision {
                label: "保留队列时标",
                effect: "计入中继等待时间",
                reply: "鲁青　我值班的地方有一扇窄窗。天线快转到位时，它的影子会从桌上过去。那天我在影子底下写了八分钟。",
                guild: 2,
            }],
        },
        8 => Chapter {
            title: "两段光程",
            sender: "中继值守 · 鲁青",
            brief: "请调土星台二月二十八日的测距表。表里的第二段，起算时天线已经转回地球。\n用那一天的数。你现在从舷窗里看见的土星，早已离开了当时的位置。",
            goals: &[Orbit(6)],
            result: "海王星至土星，11 848 秒。等候 480 秒。土星至地球，4 200 秒。红灯全程 4 小时 35 分 28 秒。",
            pay: 90,
            options: &[Decision {
                label: "记下红灯用时",
                effect: "到海王星核对另一条线路",
                reply: "鲁青　每次转发完，台里都会等一会儿，听听有没有人叫我们。后来值班室搬到楼下去了。楼上还开着那只扬声器。",
                guild: 2,
            }],
        },
        9 => Chapter {
            title: "近旁",
            sender: "冷库值班 · 梁朔",
            brief: "从库外看，太阳小得很。我伸直手臂，手里那根细电线就把它遮住了。\n库里有两台发信机。短天线只够得着土星，主天线可以直通地球。两台的记录都在轨道站。",
            goals: &[Orbit(8)],
            result: if polar {
                "地球的独立校时回执表明，接收钟偏差小于一秒。绿灯从主天线直发，单程 14 551 秒。地球收于 12:08:31。"
            } else {
                "库内备存的独立授时脉冲表明，库钟偏差小于一秒。绿灯从主天线直发，单程 14 551 秒。地球收于 12:08:31。"
            },
            pay: 100,
            options: &[Decision {
                label: "核对直达光时",
                effect: "将两份测距记录送交听证",
                reply: "梁朔　十七号库替三处育种站保管复份。入库时我照袋子上的地名念一遍，同班的人对着表打钩。海拉尔河，三号洲。这个我还认得。",
                guild: 0,
            }],
        },
        DIAGNOSIS => Chapter {
            title: "收报簿",
            sender: "理赔员 · 叶禾",
            brief: "两份观测请封存。以下用二月二十八日的 UTC。\n梁朔记的是 08:00 停泵，08:04 备泵接管。请从收件时刻往回扣，途中等候的时间也扣去。哪封先发？",
            goals: &[Filed(6), Filed(8)],
            result: "红灯　收于 12:35:28　光时 11 848 秒 ＋ 排队 480 秒 ＋ 光时 4 200 秒\n绿灯　收于 12:08:31　直达光时 14 551 秒",
            pay: 150,
            options: &[
                Decision {
                    label: "红灯先发",
                    effect: "停泵告警早于放行令",
                    reply: "红灯约 08:00 发，正合检修簿。绿灯约 08:06 发。旧告警晚到 26 分 57 秒，覆盖了放行令。叶禾撤下瞒报指控，在第二栏改写「无记录可证」。",
                    guild: 2,
                },
                Decision {
                    label: "绿灯先发",
                    effect: "放行后又发出停泵告警",
                    reply: "鲁青　天线转向的八分钟，报文一直在台里。请翻一下队列日志。",
                    guild: 0,
                },
            ],
        },
        11 => Chapter {
            title: "迟到的灯",
            sender: "理赔员 · 叶禾",
            brief: if polar {
                "天王星的脉冲记录已经归档。请回地球上空，给我一段新测的底噪。我把两封旧报按当年的间隔放给新机听。
以后复航，先放载备件的小船，还是等两路回执收齐？"
            } else {
                "木星的谱图已经归档，白边也在。请回地球上空，给我一段新测的底噪。我把两封旧报按当年的间隔放给新机听。
以后复航，先放载备件的小船，还是等两路回执收齐？"
            },
            goals: &[Repeat(2)],
            result: if ash {
                "重烧的密封环通过冷试。两封旧报补入推算的发报时刻，在新机上回放。红灯写入日志，靠泊灯仍是绿色。今后发信机须共用库钟，随报附上时标。"
            } else {
                "双筛复检的轴封通过冷试。两封旧报补入推算的发报时刻，在新机上回放。红灯写入日志，靠泊灯仍是绿色。今后发信机须共用库钟，随报附上时标。"
            },
            pay: 180,
            options: &[
                Decision {
                    label: "小船先航",
                    effect: "先运备件，首航风险由船主分担",
                    reply: "三艘小船分装了备件。头一艘离港时还空着半个舱位。叶禾把那份草籽的调拨单夹进返程货单，写上了重量。七十三克。",
                    guild: 2,
                },
                Decision {
                    label: "双路核验",
                    effect: "船队等候，冷库支付待泊费",
                    reply: "船队多等了一个班次。两条线路送来的放行令，发报时刻相同。叶禾划掉了草籽调拨单上的「加急」。它可以随大船回去了。",
                    guild: 1,
                },
            ],
        },
        _ => unreachable!("only known chapters can be opened"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_archive_entry_retains_its_own_question_and_fits_the_reader() {
        for choices in [0, 1 << MATERIAL, 1 << WITNESS, u16::MAX] {
            for step in 0..COUNT {
                let archived = chapter(step, choices);
                let original = chapter(step, choices & ((1 << step) - 1));
                assert_eq!(original.goals, archived.goals);
                assert_eq!(original.title, archived.title);
                assert_eq!(original.brief, archived.brief);
                assert_eq!(original.result, archived.result);
                assert!(original.title.chars().count() <= 10);
                assert!(original.brief.chars().count() <= 110);
                assert!(original.result.chars().count() <= 85);
                assert!((1..=2).contains(&original.options.len()));
                for d in original.options {
                    assert!(d.label.chars().count() <= 10);
                    assert!(d.effect.chars().count() <= 20);
                    assert!(d.reply.chars().count() <= 85);
                    assert!(d.guild < GUILDS.len());
                }
            }
        }
    }
}
