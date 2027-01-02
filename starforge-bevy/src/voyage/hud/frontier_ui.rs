use super::*;

fn card(ctx: &egui::Context, v: Box2, height: f32) -> Deck {
    let s = (v.width() / 828.).min(v.height() / (height + 48.)).min(1.3);
    let p = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        "sol.newfrontier".into(),
    ));
    let d = Deck {
        p,
        s,
        origin: v.center() - vec2(390., height * 0.5) * s,
    };
    d.fill([0., 0., 780., height], pane(248));
    d.fill([0., 0., 100., 3.], SKY);
    d
}
pub(super) fn briefing(ctx: &egui::Context, v: Box2, page: usize, l: &Journal, f: &Flight) {
    let d = card(ctx, v, 446.);
    let (title, lines) = match page {
        0 => (
            "另一颗地球",
            [
                "人类曾经以为，宇宙只有一个。直到我们第一次穿过那道虫洞。",
                "另一边有熟悉的太阳、月亮，连大陆的轮廓也像从故乡的地图上拓下来的一样。",
                "飞船越过晨昏线时，整片海岸却没有亮起一盏城市的灯。",
                "这里的生命走了另一条路。这颗地球从未演化出人类。",
                "我们把这片平行宇宙叫作「新境」。虫洞另一端，故乡仍然灯火通明。",
            ],
        ),
        1 => (
            "新境开拓公约",
            [
                "先遣船把第一批站舱带过虫洞。科研人员、商人和工程师在轨道上常驻。",
                "大型公共设施优先设在轨道。地表留给自然，也留给小规模的私人营地。",
                "独立开拓者可以自由选址。尊重原生生态，离开时请回收不再使用的信标。",
                "驻站人员不会自行迁进你的营地。这里的风景和独处的时间都属于你。",
                "母宇宙的档案只供对照。地名相同，故事可以完全不同。",
            ],
        ),
        _ => (
            "独立开拓许可",
            [
                "许可长期有效。按 K 自选测绘或商港委托，随时可以暂停跟踪。",
                "F4   重读手册     /     K   自选委托     /     T   星球地图     /     I   返回虫洞",
                "Y   自动交会对接。锁定后按 B 登站，走到大厅右侧按 E 与驻站人员交谈。",
                "在地表离船至少 48 米，打开本页按 G 登记营地。在原址 6 米内按 G 回收。",
                "每颗可登陆天体可放一座私人信标。地图上的青色标记可供选点。",
            ],
        ),
    };
    d.mono(
        34.,
        35.,
        LEFT,
        14.,
        SKY,
        format!("NEW FRONTIER     /     0{}   —   03", page + 1),
    );
    d.text(745., 35., RIGHT, 15., AMBER, "新境开拓局    /    独立航行");
    d.text(34., 90., LEFT, 32., TEXT, title);
    for (i, line) in lines.iter().enumerate() {
        d.text(34., 146. + i as f32 * 39., LEFT, 16., SOFT, line);
    }
    if page == 2 {
        let here = l.ship.body;
        let location = l.ops.camps.iter().find(|p| p.body == here).map_or_else(
            || "未登记".into(),
            |p| {
                let (a, b) = lat_lon(p.up);
                coordinates(a, b)
            },
        );
        d.text(
            34.,
            343.,
            LEFT,
            15.,
            SKY,
            if f.notice.is_empty() {
                format!(
                    "{}    /    {}      ·      全部营地  {}",
                    BODIES[here].name,
                    location,
                    l.ops.camps.len()
                )
            } else {
                f.notice.clone()
            },
        );
    }
    d.rule(34., 382., 710.);
    d.text(
        34.,
        412.,
        LEFT,
        15.,
        SOFT,
        "←   →    翻页         Esc   关闭",
    );
    d.text(
        744.,
        412.,
        RIGHT,
        17.,
        SKY,
        if page == 2 {
            "Enter   自由开拓"
        } else {
            "Enter   继续"
        },
    );
}
pub(super) fn counter(ctx: &egui::Context, v: Box2, id: usize, log: &Journal, f: &Flight) {
    let d = card(ctx, v, 367.);
    let b = log.ship.body;
    d.text(30., 37., LEFT, 22., SKY, dock::staff::name(b, id));
    d.text(
        747.,
        37.,
        RIGHT,
        16.,
        AMBER,
        format!("{}站    /    {} CR", BODIES[b].name, log.ops.credits),
    );
    d.rule(30., 70., 715.);
    let lines = match id {
        0 => vec![
            dock::staff::greeting(b).to_owned(),
            "想在这里安家？离舰后打开 F4 手册，在许可页按 G 部署私人信标。".into(),
            missions::desk::task(log),
        ],
        1 if b < PORT_COUNT => (0..5).map(|i| missions::desk::offer(log, i).0).collect(),
        1 => vec![
            missions::desk::offer(log, 0).0,
            "返回飞船后按 K 进入商贸页，可查询各港的货价。".into(),
        ],
        _ => vec![
            "我在整理新境各站的第一份星图。带来轨道观测数据了吗？".into(),
            missions::desk::report(log).0.into(),
            format!("已登记 {} 处首测", log.ops.reports.count_ones()),
        ],
    };
    for (i, s) in lines.iter().enumerate() {
        d.text(32., 102. + i as f32 * 34., LEFT, 16., TEXT, s);
    }
    d.text(32., 281., LEFT, 15., AMBER, &f.notice);
    d.rule(30., 307., 715.);
    d.text(
        30.,
        338.,
        LEFT,
        14.,
        SOFT,
        "按对应数字办理一次     /     E 或 Esc 离开柜台",
    );
}
