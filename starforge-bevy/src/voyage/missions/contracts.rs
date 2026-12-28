//! Three independent clients. Their field books end, but each client then
//! rotates a different survey, requiring fresh data and no clock gates.
use super::*;

pub(super) struct Job {
    pub title: &'static str,
    pub brief: &'static str,
    pub result: &'static str,
    pub goals: Vec<Goal>,
    pub pay: u32,
}
pub(super) const BOOK: u32 = 5;

// The tracker and the VAULT query the same finite roster every frame.
// Store a single cycle per client, regardless of the lifetime order count.
pub(super) fn job(g: usize, n: u32) -> &'static Job {
    use std::sync::LazyLock;
    static ROSTER: LazyLock<[Vec<Job>; 3]> = LazyLock::new(|| {
        std::array::from_fn(|client| {
            let cycle = if client == 1 {
                sites::TOTAL
            } else {
                BODIES.len()
            };
            (0..BOOK + cycle as u32).map(|i| build(client, i)).collect()
        })
    });
    let book = &ROSTER[g];
    let slot = if n < BOOK {
        n as usize
    } else {
        BOOK as usize + (n - BOOK) as usize % (book.len() - BOOK as usize)
    };
    &book[slot]
}

fn build(g: usize, n: u32) -> Job {
    let (title, brief, result, goals, pay) = match (g, n) {
        (0, 0) => (
            "屋脊的刻度",
            "我是测绘院的何秒，头一回校图。正面印的是喜马拉雅山，背面是月球。对着光看，海平面一直伸到月球上。请给我地球和月球的轨道观测各一份，我想核对两边的零点。",
            "零点都对。地球这页用海拔，月球那页从参考球面起算。我给印厂寄回了校样，请他们换一种厚些的纸。",
            vec![Orbit(2), Orbit(3)],
            90,
        ),
        (0, 1) => (
            "重名的盆地",
            "水星图上有两个拉赫玛尼诺夫，圆心几乎重合。借一份水星轨道观测，再请你在拉赫玛尼诺夫盆地取一管样。我想从地面认一认这两个圆。",
            "按样点找到原图了。同一座盆地的内环和外环，编目时各领了一个号。索引空出一行，我试着把采样船的名字排了进去。",
            vec![Orbit(0), Site(0, 1)],
            170,
        ),
        (0, 2) => (
            "云下的亮斑",
            "金星的雷达图和测高图叠印，阿尔法区的强回波和山顶一样白。请在这里取两管岩屑，采样点相隔至少 60 米。另需一份金星轨道观测，封进货舱。",
            "两管岩屑，一粗一细。地表粗糙也会使回波增强，凭这两点还解释不了整片亮斑。两幅图分开印了。",
            vec![Orbit(1), Transect(1, 2), Filed(1)],
            265,
        ),
        (0, 3) => (
            "每一条线",
            "金星的两幅测高图，缩印时都裁了边。相邻两条等高线差几米，图上没写。麦克斯韦山脉和阿佛洛狄忒高地各取一管样，连同坐标封进货舱，便于查回原图。",
            "按坐标查到了。山脉那幅每隔五百米画一条，高地那幅隔一千米。这回等高距紧挨着图名印。",
            vec![Site(1, 0), Site(1, 1), SealSites(1, &[0, 1])],
            320,
        ),
        (0, 4) => (
            "水星卷末",
            "印厂肯在每个地名下面多排一行了。水星卷还缺两处实测点。请在卡洛里盆地和伦勃朗盆地各取一管样，两份都封进货舱。",
            "样书到了。新纸厚，在月球那一页已经看不见地球的海平面。水星卷末，三处盆地下面，印了三遍你的船名。",
            vec![Site(0, 0), Site(0, 2), SealSites(0, &[0, 2])],
            330,
        ),
        (1, 0) => (
            "箱盖上的水",
            "我姓周，在冷链社修箱子。库里退回来一只，说是开盖有水。请在科西嘉西岸取一管岸样，封进货舱。我照海边的温湿度记录再试一回。",
            "箱里干干净净。戴厚手套一掀盖，外头的水就顺着手套流进去了。我在提手底下开了道排水槽。",
            vec![Site(2, 3), SealSites(2, &[3])],
            155,
        ),
        (1, 1) => (
            "戴着手套",
            "库里装卸都戴那种手套。两罐土挨着放，得举到灯下来回看标签。我想改改罐盖。呼伦贝尔草原和长白山北麓各要一管土，手边有现成的就行。",
            "草原那罐的盖上车一道沟，长白山那罐车两道。闭着眼也分得清。搁冷室里过了一夜，霜把沟填平了。",
            vec![Site(2, 1), Site(2, 2)],
            255,
        ),
        (1, 2) => (
            "罐口的灰",
            "沟改成了凸棱。手套上沾了月尘，拧盖时会带进去多少？请在月球哥白尼环形山取两管，间隔至少 60 米，回舱封存双点剖面。",
            "照两管样本的粒径配了灰。开合三回，密封圈上就有了指印。我把凸棱挪到罐腰，取罐的手就能离罐口远些。",
            vec![Transect(3, 0), SealProfile(3, 0)],
            230,
        ),
        (1, 3) => (
            "开盖以前",
            "火星来的箱子，单子上都印着同一个气压。水手峡谷那么深，谷底也照这个数开箱？签约后请在火星上空手动复测一次。峡谷里要一管样，旧的也行。",
            "按你那个落点一查，单子上印的是全火星的平均值。我给箱盖装了个销子。等里外气压平了，销子才落下去，手上摸得出来。",
            vec![Repeat(4), Site(4, 1)],
            175,
        ),
        (1, 4) => (
            "夜班试箱",
            "火星的阿瑞斯谷取砂，奥林帕斯山取火山灰，各一管，都封进货舱。两处高低差得远，正好照各自的气压试试这只箱子。今晚轮到夜班来验。",
            "值夜班的没开灯。销子一落，他摸到罐腰上那道棱，取走了砂。两道棱的灰罐还在原处。合盖时他用手托着。隔壁舱有人睡觉。",
            vec![Site(4, 2), Site(4, 0), SealSites(4, &[2, 0])],
            325,
        ),
        (2, 0) => (
            "听见请记下",
            "这里是互助台，阿郁值班。借一段本班的底噪，调一调接收机。签约后在地球上空手动飞行时，坐在驾驶座按住 R 复测一次。有旧记录也请再测。",
            "调低静噪门限，重放台里存的原始信号。有个很轻的女声报了三遍船名。白露。「台里有人吗？」",
            vec![Repeat(2)],
            65,
        ),
        (2, 1) => (
            "第谷的长线",
            "白露号给台里寄过一张月面航标图，两幅照片拼的。有一条长长的亮线，到了接缝处就断了。请在月球第谷环形山和静海各取一管样，我用两个落点校图。",
            "两个点都对得上。那是第谷的辐射纹，满月时分外清楚。另一幅拍得早，日光斜着照过来，亮纹淡得看不见了。",
            vec![Site(3, 2), Site(3, 1)],
            270,
        ),
        (2, 2) => (
            "沿班表往外",
            "她试呼那年我还没来值班。按旧班表，白露号离开月球，接着在两处停过。请给我木星和土星的轨道观测，借两站的中继记录查一查她的呼号。",
            "木星站存着她报离港的声音。土星站那段长些，一条小船在问路。她把进港的航向慢慢念了两遍。",
            vec![Orbit(5), Orbit(6)],
            110,
        ),
        (2, 3) => (
            "最远的两站",
            "土星站的老值班员认出了她，说她后来跑过最远的两站。请把天王星和海王星的轨道观测都封进货舱。我得把两份录音放在一起听。",
            "天王星站那段的末尾是「白露离港」。三个月后，同一个声音又响了起来。「这里是海王星互助台。」",
            vec![Filed(7), Filed(8)],
            175,
        ),
        (2, 4) => (
            "应答",
            "想借山上的天线直呼一次海王星。请在地球的喜马拉雅山脉取一管样，我用样点坐标核对地面站的方位。签约后还要手动复测海王星，把这次读数封进货舱。",
            "我照她当年那句话问了一遍。「台里有人吗？」信号走了个来回，约八个钟头。耳机里还是那个声音。「有。你叫什么名字？」",
            vec![Site(2, 0), Repeat(8), FileRepeat(8)],
            220,
        ),
        (1, _) => {
            // Interleave the stops so the next shipment leaves this world.
            const STOPS: [(usize, usize); sites::TOTAL] = [
                (2, 3),
                (3, 2),
                (4, 1),
                (0, 1),
                (1, 2),
                (2, 2),
                (3, 1),
                (4, 0),
                (0, 0),
                (1, 0),
                (2, 1),
                (3, 0),
                (4, 2),
                (0, 2),
                (1, 1),
                (2, 0),
            ];
            let (title, result) = super::shift_letters::dispatch(1, (n - BOOK) as usize);
            let (b, i) = STOPS[(n - BOOK) as usize];
            (
                title,
                "每批箱子出厂，我都得做一回温差试验。签约后在指定天体上空手动复测一次，在指定地标复采一管。先后不限，免封存。",
                result,
                vec![Repeat(b), Revisit(b, i)],
                195,
            )
        }
        (g, _) => {
            let route = if g == 0 {
                [0, 4, 1, 3, 2, 5, 7, 6, 8]
            } else {
                [8, 2, 7, 3, 6, 4, 5, 1, 0]
            };
            let i = (n - BOOK) as usize;
            let (title, result) = super::shift_letters::dispatch(g, i);
            let (a, b) = (route[i], route[(i + 1) % route.len()]);
            if g == 0 {
                (
                    title,
                    "这期星历要付印了。我想知道两站的位置和上次推算的差多少。签约后请在两站上空各手动复测一次，先后不限。",
                    result,
                    vec![Repeat(a), Repeat(b)],
                    95,
                )
            } else {
                (
                    title,
                    "互助台交班。签约后请在两站各手动复测一次。接收站这次的读数要封进 03 号柜，给接班人核对。",
                    result,
                    vec![Repeat(a), Repeat(b), FileRepeat(b)],
                    135,
                )
            }
        }
    };
    Job {
        title,
        brief,
        result,
        goals,
        pay,
    }
}
