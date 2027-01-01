//! Flight-local mission terminal. Only the queued command may edit the journal.
use super::*;
use missions::{Command, Page, Sheet};

pub(super) const SIZE: (f32, f32) = (1068., 642.);
const PAGES: [(Page, &str); 7] = [
    (Page::Story, "主线"),
    (Page::Books, "外传"),
    (Page::Contracts, "合约"),
    (Page::Field, "考察"),
    (Page::Projects, "经营"),
    (Page::Market, "商贸"),
    (Page::Archive, "档案"),
];
const BATCH: usize = 5;
const WELL: Ink = Ink::from_rgb(12, 27, 40);
const SELECTED: Ink = Ink::from_rgb(19, 54, 68);
const X: f32 = 302.;
const W: f32 = 738.;

#[derive(Default)]
pub(in super::super) struct Desk {
    page: Page,
    selected: usize,
    confirm: Option<Command>,
    reading: bool,
    worksheet: missions::timing::Worksheet,
    pub(in crate::voyage) lot: Option<u8>,
    pub(in super::super) pending: Option<Command>,
}

impl Desk {
    pub(in super::super) fn open(&mut self, log: &Journal) {
        *self = Self::default();
        let page = missions::pinned_page(log);
        self.select(page, Self::tracked(log, page).unwrap_or(0));
    }
    pub(in crate::voyage) fn back(&mut self) -> bool {
        self.confirm.take().is_some() || std::mem::take(&mut self.reading)
    }
    fn tracked(log: &Journal, page: Page) -> Option<usize> {
        missions::rows(log, page).iter().position(|r| r.tracked)
    }
    pub(in crate::voyage) fn switch(&mut self, log: &Journal, page: Page) {
        if self.page != page {
            let index = if page == Page::Field {
                missions::local_observation(log)
            } else {
                Self::tracked(log, page).unwrap_or_default()
            };
            self.select(page, index);
        }
    }
    pub(in crate::voyage) fn select(&mut self, page: Page, index: usize) {
        self.page = page;
        self.selected = index;
        self.confirm = None;
        self.reading = false;
        self.lot = None;
    }
}

// Fit the actual galley, accounting for the user's pixel scale and CJK fallback.
fn copy(d: &Deck, area: [f32; 4], mut size: f32, ink: Ink, value: &str) {
    let rect = d.area(area);
    let p = d.p.with_clip_rect(rect);
    loop {
        let galley = p.layout(
            value.into(),
            FontId::proportional(size * d.s),
            ink,
            rect.width(),
        );
        if galley.size().y <= rect.height() || size <= 11. {
            p.galley(rect.min, galley, ink);
            break;
        }
        size -= 0.5;
    }
}

fn hit(ui: &mut Ui, d: &Deck, area: [f32; 4], enabled: bool) -> egui::Response {
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let id = ui.make_persistent_id(("mission", area[0] as i32, area[1] as i32));
    let response = ui.interact(d.area(area), id, sense);
    if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

fn header(ui: &mut Ui, d: &Deck, log: &Journal, f: &mut Flight) {
    let c = d.pos(44., 40.);
    d.p.circle_stroke(c, 15. * d.s, Stroke::new(1.5, SKY));
    d.p.circle_filled(c, 4. * d.s, SKY);
    let a = vec2(16., -10.) * d.s;
    d.p.line_segment([c - a, c + a], Stroke::new(1.4, SKY));
    d.p.circle_filled(c + a * 0.8, 3.2 * d.s, AMBER);
    d.text(78., 33., LEFT, 22., TEXT, "任务终端");
    d.mono(79., 56., LEFT, 12., SKY, "SOL / MISSIONS");
    d.rule(24., 76., 1020.);
    let desk = &mut f.desk;
    let offset = ui.input(|i| {
        i.key_pressed(egui::Key::ArrowRight) as i32 - i.key_pressed(egui::Key::ArrowLeft) as i32
    });
    if offset != 0 {
        let index = PAGES
            .iter()
            .position(|x| x.0 == desk.page)
            .unwrap_or_default();
        desk.switch(
            log,
            PAGES[(index as i32 + offset).rem_euclid(PAGES.len() as i32) as usize].0,
        );
    }
    for (i, (page, label)) in PAGES.into_iter().enumerate() {
        let x = 207. + 79. * i as f32;
        let area = [x, 14., 73., 61.];
        let response = hit(ui, d, area, true);
        if response.clicked() {
            desk.switch(log, page);
        }
        let active = desk.page == page;
        if active || response.hovered() {
            d.fill(area, if active { SELECTED } else { WELL });
        }
        if active {
            d.fill([x, 74., 73., 3.], SKY);
        }
        d.text(
            x + 36.5,
            43.,
            CENTER,
            17.,
            if active { SKY } else { TEXT },
            label,
        );
    }
    d.text(892., 27., RIGHT, 12., SOFT, "可用经费");
    d.mono(
        892.,
        51.,
        RIGHT,
        18.,
        AMBER,
        format!("{} CR", log.ops.credits),
    );
    if d.button(ui, [931., 21., 110., 38.], "关闭   K", false, true) {
        f.action = Some(Action::Resume);
    }
}

// Orthographic relief inset. Read the same global survey grids as the
// descent computer, without computing local rocks or decoding an atlas.
fn globe(p: &Painter, c: Pos2, r: f32, id: usize) {
    if !nav::landable(id) {
        sphere(p, c, r * 0.83, id);
        return;
    }
    let ctx = p.ctx();
    let key = egui::Id::new(("sol.relief", id));
    let texture = ctx
        .data_mut(|d| d.get_temp::<egui::TextureHandle>(key))
        .unwrap_or_else(|| {
            const N: usize = 160;
            let mut image = egui::ColorImage::filled([N, N], Ink::TRANSPARENT);
            let front = nav::normal(BODIES[id].lat, BODIES[id].lon);
            let east = nav::east(front);
            let north = front.cross(east);
            let coord = |v| (2. * v as f64 + 1.) / N as f64 - 1.;
            for j in 0..N {
                for i in 0..N {
                    let (x, y) = (coord(i), -coord(j));
                    let depth = 1. - x * x - y * y;
                    if depth <= 0. {
                        continue;
                    }
                    let z = depth.sqrt();
                    let normal = front * z + north * y + east * x;
                    let height = terrain::elevation(id, normal);
                    let light = (z * 0.81 + y * 0.32 - x * 0.49).max(0.);
                    let relief = (height / 5900.).clamp(-0.65, 0.65);
                    let tint = if id == 2 && height > 0. {
                        Ink::from_rgb(126, 206, 169)
                    } else {
                        PLANETS[id]
                    };
                    let glow = (1. - z).powi(3);
                    let level = 0.18 + (0.77 + 0.53 * relief) * light + 0.42 * glow;
                    let channel = |v| (level * f64::from(v) + glow * 30.) as u8;
                    image[(i, j)] =
                        Ink::from_rgb(channel(tint.r()), channel(tint.g()), channel(tint.b()));
                }
            }
            let handle = ctx.load_texture("sol.relief", image, egui::TextureOptions::LINEAR);
            ctx.data_mut(|d| d.insert_temp(key, handle.clone()));
            handle
        });
    let rect = Box2::from_center_size(c, egui::Vec2::splat(r * 2.));
    p.image(
        texture.id(),
        rect,
        Box2::from_min_max(Pos2::ZERO, egui::pos2(1., 1.)),
        Ink::WHITE,
    );
}

fn story(d: &Deck, log: &Journal, target: Option<usize>) {
    let n = missions::COUNT;
    let step = log.ops.step;
    d.text(26., 110., LEFT, 19., TEXT, "迟到的灯");
    d.mono(246., 110., RIGHT, 14., SKY, format!("{step:02} / {n:02}"));
    let stride = 224. / n as f32;
    for i in 0..n {
        let color = if i < step {
            SKY
        } else if i == step {
            AMBER
        } else {
            RULE
        };
        d.fill([26. + stride * i as f32, 135., stride - 4., 3.], color);
    }
    let id = target.unwrap_or(log.ship.body);
    let b = &BODIES[id];
    let c = d.pos(136., 247.);
    let p = &d.p;
    let tint = PLANETS[id];
    let radius = 63. * d.s;
    let orbit = 78. * d.s;
    p.circle_stroke(c, orbit, Stroke::new(1., RULE));
    for i in 0..60 {
        let v = egui::Vec2::angled(TAU * i as f32 / 60.);
        let length = if i % 5 == 0 { 9. } else { 3. };
        p.line_segment(
            [
                c + v * (orbit + 3. * d.s),
                c + v * (orbit + (3. + length) * d.s),
            ],
            Stroke::new(1., RULE),
        );
    }
    globe(p, c, radius, id);
    let v = egui::Vec2::angled(-0.71);
    let pin = c + v * orbit;
    p.circle_filled(pin, 6. * d.s, DARK);
    p.circle_stroke(pin, 5. * d.s, Stroke::new(1., AMBER));
    p.circle_filled(pin, 2. * d.s, AMBER);
    d.text(
        26.,
        359.,
        LEFT,
        16.,
        TEXT,
        format!(
            "{}   {}",
            if target.is_some() { "目标" } else { "本舰" },
            b.name
        ),
    );
    let lt = jump::separation(2, id, log.utc).length() / 299_792_458.;
    let travel = if nav::system(id) == 0 {
        d.mono(246., 359., RIGHT, 13., tint, b.code);
        format!("{lt:.2} s")
    } else {
        format!("{:.2} yr", lt / 31_557_600.)
    };
    d.text(26., 387., LEFT, 13., SOFT, "当前对地单程光时估算");
    d.mono(246., 387., RIGHT, 13., TEXT, travel);
}

fn list(ui: &mut Ui, d: &Deck, desk: &mut Desk, rows: &[missions::Row]) {
    let title = match desk.page {
        Page::Contracts => "委托清单",
        Page::Projects => "航程项目",
        Page::Archive => "历次回执",
        Page::Books => "独立卷宗",
        Page::Field => "观测目录",
        Page::Market => "港口业务",
        Page::Story => return,
    };
    d.text(26., 107., LEFT, 16., TEXT, title);
    let count = rows.len();
    if count == 0 {
        return;
    }
    let delta = ui.input(|i| {
        i.key_pressed(egui::Key::ArrowDown) as i32 - i.key_pressed(egui::Key::ArrowUp) as i32
    });
    if delta != 0 {
        let chosen = (desk.selected as i32 + delta).rem_euclid(count as i32);
        desk.select(desk.page, chosen as usize);
    }
    let mut batch = desk.selected / BATCH;
    let pages = count.div_ceil(BATCH);
    if pages > 1 {
        for (x, label, to) in [
            (122., "‹", batch.saturating_sub(1)),
            (213., "›", (batch + 1).min(pages - 1)),
        ] {
            if d.button(ui, [x, 93., 33., 28.], label, false, to != batch) {
                batch = to;
                desk.select(desk.page, batch * BATCH);
            }
        }
        d.mono(
            184.,
            107.,
            CENTER,
            13.,
            SOFT,
            format!("{}/{}", batch + 1, pages),
        );
    } else {
        d.mono(246., 107., RIGHT, 13., SOFT, format!("{count:02}"));
    }
    for (i, row) in rows.iter().enumerate().skip(batch * BATCH).take(BATCH) {
        let y = 132. + (i % BATCH) as f32 * 55.;
        let area = [24., y, 224., 51.];
        let response = hit(ui, d, area, true);
        if response.clicked() {
            desk.select(desk.page, i);
        }
        let active = desk.selected == i;
        d.fill(
            area,
            if active {
                SELECTED
            } else if response.hovered() {
                RULE
            } else {
                WELL
            },
        );
        if active {
            d.fill([24., y, 3., 51.], SKY);
        }
        d.text(39., y + 15., LEFT, 15.5, TEXT, &row.title);
        d.text(
            39.,
            y + 36.,
            LEFT,
            13.,
            if row.tracked { AMBER } else { SOFT },
            &row.tag,
        );
        if row.tracked {
            d.p.circle_filled(d.pos(232., y + 16.), 3. * d.s, AMBER);
        }
    }
}

fn reputation(d: &Deck, log: &Journal) {
    d.rule(26., 417., 220.);
    d.text(26., 445., LEFT, 14., SOFT, "机构声望");
    d.mono(246., 445., RIGHT, 12., SOFT, "REPUTATION");
    for (i, label) in missions::GUILDS.iter().enumerate() {
        let y = 480. + i as f32 * 38.;
        let rep = log.ops.rep[i];
        d.text(26., y, LEFT, 14., TEXT, label);
        for k in 0..10 {
            d.fill(
                [94. + k as f32 * 10., y - 4., 7., 8.],
                if rep > k { SKY } else { RULE },
            );
        }
        d.mono(246., y, RIGHT, 15., SKY, rep);
    }
}

fn position_line(d: &Deck, log: &Journal, target: Option<usize>) {
    let id = log.ship.body;
    let mode = match log.mode {
        Mode::Walk if boarding::inside(log) => "舰内",
        Mode::Walk => "舱外",
        Mode::Landed => "停泊",
        Mode::Flight if log.walker.is_some() => "舰内",
        Mode::Flight => "飞行",
    };
    d.rule(X + 18., 424., W - 36.);
    d.p.circle_filled(d.pos(X + 23., 443.), 4. * d.s, PLANETS[id]);
    d.text(
        X + 38.,
        443.,
        LEFT,
        14.,
        SOFT,
        format!("{}   /   {mode}", BODIES[id].name),
    );
    if let Some(to) = target.filter(|&to| to != id) {
        let range = jump::range(jump::separation(id, to, log.utc).length() / 1000.);
        d.text(
            X + W - 18.,
            443.,
            RIGHT,
            14.,
            SOFT,
            format!("距{}   /   天体中心间距约 {range}", BODIES[to].name),
        );
    } else {
        let (lat, lon) = lat_lon(log.eye().up);
        d.mono(X + W - 18., 443., RIGHT, 14., SOFT, coordinates(lat, lon));
    }
}

fn manuscript(d: &Deck, original: &missions::Original) {
    d.text(X, 108., LEFT, 15., SKY, original.kind);
    d.text(X, 147., LEFT, 25., TEXT, original.title);
    d.rule(X, 181., W);
    for (i, line) in original.lines.iter().enumerate() {
        let y = 218. + i as f32 * 110.;
        d.mono(X, y + 11., LEFT, 13., AMBER, format!("{:02}", i + 1));
        copy(d, [X + 56., y, W - 91., 90.], 18., TEXT, line);
    }
    d.rule(X, 550., W);
    d.mono(
        X,
        571.,
        LEFT,
        12.,
        SOFT,
        "SOL    /    ARCHIVE                             TRANSCRIPT",
    );
}

fn worksheet(ui: &mut Ui, d: &Deck, w: &mut missions::timing::Worksheet) {
    use egui::Key::{Num1, Num2, Num3, Num4};
    use missions::timing::{SEGMENTS, utc};
    d.text(
        X,
        108.,
        LEFT,
        15.,
        SKY,
        "收报簿   /   2093 年 2 月 28 日   ·   UTC",
    );
    d.text(X, 144., LEFT, 26., TEXT, "从地球收报时刻往回扣");
    d.text(
        X,
        187.,
        LEFT,
        16.,
        SOFT,
        "选中一段便扣除它的用时。再按一次撤销。此处的推算不会签进记录。",
    );
    for (i, ((label, seconds), key)) in SEGMENTS.iter().zip([Num1, Num2, Num3, Num4]).enumerate() {
        let y = 288. + 53. * i as f32;
        d.text(X + 14., y + 19., LEFT, 17., TEXT, *label);
        d.mono(X + 460., y + 19., RIGHT, 16., SOFT, format!("{seconds} s"));
        let status = if w.0[i] { "已扣除" } else { "扣除" };
        if d.button(
            ui,
            [X + 502., y, 218., 38.],
            &format!("{}    {status}", i + 1),
            w.0[i],
            true,
        ) || fresh(ui, key)
        {
            w.0[i] = !w.0[i];
        }
    }
    d.fill([X, 218., W, 52.], WELL);
    for (i, seconds) in w.readings().into_iter().enumerate() {
        let x = X + 16. + 370. * i as f32;
        d.text(
            x,
            244.,
            LEFT,
            17.,
            SKY,
            ["红灯  12:35:28", "绿灯  12:08:31"][i],
        );
        d.mono(x + 320., 244., RIGHT, 24., AMBER, utc(seconds));
    }
    d.rule(X, 512., W);
    d.text(
        X,
        540.,
        LEFT,
        17.,
        TEXT,
        "机房检修簿    /    08:00 主泵停    ·    08:04 备泵接管",
    );
    d.text(X, 570., LEFT, 15., SOFT, "按 T 回到听证，选择先发的报文。");
}

fn record(d: &Deck, log: &Journal, s: &Sheet, confirming: bool) {
    d.text(X, 108., LEFT, 15., SKY, &s.sender);
    d.text(X, 144., LEFT, 26., TEXT, &s.title);
    if let Some(id) = s.target {
        d.text(
            X + W,
            108.,
            RIGHT,
            14.,
            SOFT,
            format!("{}    /    {}", BODIES[id].name, BODIES[id].code),
        );
    }
    copy(d, [X, 174., W, 80.], 17., TEXT, &s.brief);
    let mut y = 265.;
    for (done, label) in &s.goals {
        let ink = if *done { SKY } else { AMBER };
        let c = d.pos(X + 8., y + 12.);
        d.p.circle_stroke(c, d.s * 6., Stroke::new(1.5, ink));
        if *done {
            d.p.circle_filled(c, d.s * 3., ink);
        }
        copy(
            d,
            [X + 28., y + 2., W - 28., 25.],
            16.,
            if *done { SOFT } else { TEXT },
            label,
        );
        y += 30.;
    }
    if confirming {
        return;
    }
    let h = 462. - y;
    if let Some(hint) = &s.hint {
        d.fill([X, y, W, h], WELL);
        d.fill([X, y, 2., h], SKY);
        d.text(
            X + 18.,
            y + 22.,
            LEFT,
            16.,
            SKY,
            hint.short.trim_start_matches("K "),
        );
        let room = if h >= 135. {
            position_line(d, log, s.target);
            h - 40.
        } else {
            h
        };
        copy(
            d,
            [X + 18., y + 39., W - 36., room - 43.],
            15.5,
            TEXT,
            &hint.detail,
        );
    } else if !s.result.is_empty() {
        d.fill([X, y, W, h], WELL);
        d.fill([X, y, 2., h], AMBER);
        copy(
            d,
            [X + 18., y + 12., W - 36., h - 20.],
            16.,
            TEXT,
            &s.result,
        );
    }
}

// A key held across a sheet change must never sign the next receipt.
fn fresh(ui: &Ui, key: egui::Key) -> bool {
    ui.input(|i| {
        !i.key_pressed(egui::Key::Escape)
            && i.events.iter().any(|e| {
                matches!(e, egui::Event::Key {key:k,pressed:true,repeat:false,modifiers,..}
        if *k==key && modifiers.is_none())
            })
    })
}

fn actions(ui: &mut Ui, d: &Deck, s: &Sheet, desk: &mut Desk) {
    let buttons = &s.actions;
    if let Some(b) = buttons
        .iter()
        .find(|b| b.enabled && b.confirm && Some(b.command) == desk.confirm)
    {
        // The signing buttons sit entirely above the previous action cards.
        // A second click at the original coordinates cannot sign anything.
        d.fill([X, 380., W, 198.], WELL);
        d.text(
            X + 16.,
            427.,
            LEFT,
            17.,
            AMBER,
            format!("确认操作    /    {}", b.label),
        );
        copy(d, [X + 16., 484., W - 32., 76.], 17., TEXT, &b.effect);
        if d.button(ui, [X + 429., 405., 118., 44.], "取消  Esc", false, true) {
            desk.confirm = None;
        }
        if d.button(
            ui,
            [X + 558., 405., 161., 44.],
            "确认执行  Enter",
            true,
            true,
        ) || fresh(ui, egui::Key::Enter)
        {
            desk.pending = desk.confirm.take();
        }
        return;
    }
    desk.confirm = None;
    let stride = (W + 12.) / buttons.len().max(1) as f32;
    // Evidence, not the interface, should decide a hearing or a policy.
    let choices = buttons
        .iter()
        .filter(|b| matches!(b.command, Command::Decide(..) | Command::Bind(..)))
        .count()
        > 1;
    let primary = if choices {
        None
    } else {
        buttons.iter().position(|b| b.enabled)
    };
    let keys = [egui::Key::Num1, egui::Key::Num2, egui::Key::Num3];
    let hot = keys.into_iter().position(|key| fresh(ui, key));
    for (i, b) in buttons.iter().enumerate() {
        let x = X + i as f32 * stride;
        let width = stride - 12.;
        let area = [x, 478., width, 100.];
        let response = hit(ui, d, area, b.enabled);
        let hover = response.hovered() && b.enabled;
        let decision = choices && matches!(b.command, Command::Decide(..) | Command::Bind(..));
        let accent = if hover {
            TEXT
        } else if decision || primary == Some(i) {
            SKY
        } else {
            RULE
        };
        d.p.rect(
            d.area(area),
            4,
            if hover { SELECTED } else { WELL },
            Stroke::new(1., accent),
            egui::StrokeKind::Inside,
        );
        let label = if !b.enabled {
            SOFT
        } else if decision || primary == Some(i) {
            SKY
        } else {
            TEXT
        };
        d.text(x + 14., 503., LEFT, 16., label, &b.label);
        if b.enabled {
            d.text(
                x + width - 14.,
                503.,
                RIGHT,
                14.,
                label,
                format!("[{}]", i + 1),
            );
        }
        copy(d, [x + 14., 523., width - 28., 51.], 14., SOFT, &b.effect);
        if (response.clicked_by(egui::PointerButton::Primary) || hot == Some(i))
            && b.enabled
            && desk.pending.is_none()
            && desk.confirm.is_none()
        {
            if b.confirm {
                desk.confirm = Some(b.command);
            } else {
                desk.pending = Some(b.command);
            }
        }
    }
}

pub(super) fn panel(ui: &mut Ui, d: &Deck, pass: &Passport, f: &mut Flight) {
    let log = &pass.log;
    // The terminal owns Enter. Egui must not also synthesize a click
    // on whichever page tab or quantity button last held keyboard focus.
    if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
        ui.memory_mut(|m| {
            if let Some(id) = m.focused() {
                m.surrender_focus(id)
            }
        });
    }
    header(ui, d, log, f);
    let page = f.desk.page;
    let forecast = missions::projected(log, f, page);
    let log = forecast.as_ref().unwrap_or(log);
    let rows = missions::rows(log, page);
    f.desk.selected = f.desk.selected.min(rows.len().saturating_sub(1));
    list(ui, d, &mut f.desk, &rows);
    let sheet = missions::sheet(log, f, page, f.desk.selected);
    if page == Page::Story {
        story(d, log, sheet.as_ref().and_then(|s| s.target));
    }
    reputation(d, log);
    d.fill([273., 96., 1., 482.], RULE);
    let transit = f.course.is_some() || f.boarding.busy();
    if let Some(mut sheet) = sheet {
        if forecast.is_some() {
            sheet.sender = format!("抵达预报   /   {}", sheet.sender);
        }
        if transit {
            for action in &mut sheet.actions {
                action.enabled = false;
            }
        }
        if sheet.lot_limit > 1 && f.desk.confirm.is_none() {
            let limit = sheet.lot_limit;
            let n = f.desk.lot.unwrap_or(limit).clamp(1, limit);
            let minus = d.button(ui, [796., 124., 40., 36.], "−", false, n > 1);
            d.text(877., 142., CENTER, 16., TEXT, format!("{n} 箱"));
            let plus = d.button(ui, [918., 124., 40., 36.], "+", false, n < limit);
            let all = d.button(ui, [966., 124., 73., 36.], "最大", false, n < limit);
            let (less, more, maximum) = ui.input(|i| {
                (
                    i.key_pressed(egui::Key::Minus),
                    i.key_pressed(egui::Key::Plus) || i.key_pressed(egui::Key::Equals),
                    i.key_pressed(egui::Key::Num0),
                )
            });
            if all || maximum {
                f.desk.lot = None;
            } else if minus || less {
                f.desk.lot = Some((n - 1).max(1));
            } else if plus || more {
                f.desk.lot = Some((n + 1).min(limit));
            }
        }
        if sheet.timing {
            if d.button(
                ui,
                [874., 124., 165., 36.],
                if f.desk.reading {
                    "返回听证   T"
                } else {
                    "校时草稿   T"
                },
                f.desk.reading,
                true,
            ) || fresh(ui, egui::Key::T)
            {
                f.desk.reading = !f.desk.reading;
            }
            if f.desk.reading {
                worksheet(ui, d, &mut f.desk.worksheet);
            } else {
                record(d, log, &sheet, false);
                if !fresh(ui, egui::Key::T) {
                    actions(ui, d, &sheet, &mut f.desk);
                }
            }
        } else if let Some(original) = &sheet.original {
            if d.button(
                ui,
                [874., 124., 165., 36.],
                if f.desk.reading {
                    "返回回执   R"
                } else {
                    "查阅原件   R"
                },
                f.desk.reading,
                true,
            ) || (f.desk.confirm.is_none() && fresh(ui, egui::Key::R))
            {
                f.desk.reading = !f.desk.reading;
                f.desk.confirm = None;
            }
            if f.desk.reading {
                manuscript(d, original);
            } else {
                record(d, log, &sheet, f.desk.confirm.is_some());
                actions(ui, d, &sheet, &mut f.desk);
            }
        } else {
            f.desk.reading = false;
            record(d, log, &sheet, f.desk.confirm.is_some());
            actions(ui, d, &sheet, &mut f.desk);
        }
    } else {
        d.text(
            X,
            130.,
            LEFT,
            24.,
            TEXT,
            if page == Page::Archive {
                "尚未收到回执"
            } else {
                "暂无记录"
            },
        );
        d.text(
            X,
            180.,
            LEFT,
            16.,
            SOFT,
            "前往主线查看行动指引。交付任务后，可在档案中重读通讯和决策记录。",
        );
    }
    d.rule(24., 596., 1020.);
    if !f.notice.is_empty() {
        d.text(26., 619., LEFT, 14., AMBER, &f.notice);
    } else if f.pending_checkpoint.is_some() {
        d.text(
            26.,
            619.,
            LEFT,
            14.,
            AMBER,
            "上次航行记录尚未写入   ·   检查磁盘，结束航段后按 F5 重试",
        );
    } else if page == Page::Market && !transit {
        d.text(
            26.,
            619.,
            LEFT,
            14.,
            SOFT,
            format!(
                "{}    ·    ± 调量   ·   0 最大   ·   1–3 操作   ·   K 返回",
                missions::trade_summary(log)
            ),
        );
    } else if transit {
        d.text(
            26.,
            619.,
            LEFT,
            14.,
            AMBER,
            "仅供查阅   ·   K 返回，待自动航段或登乘动作结束再操作",
        );
    } else {
        d.text(
            26.,
            619.,
            LEFT,
            14.,
            SOFT,
            "左右切页    ·    上下选条目    ·    1–3 操作    ·    R 原件    ·    K / Esc 返回",
        );
    }
    d.text(
        1040.,
        619.,
        RIGHT,
        14.,
        SOFT,
        if pass.home.is_none() {
            "试航模式   /   不保存进度"
        } else {
            "本舰航行已暂停"
        },
    );
}

pub(super) fn tracker(ctx: &egui::Context, view: Box2, log: &Journal, f: &Flight, marker: Box2) {
    if f.hand.active || f.helm.active() {
        return;
    }
    let Some((title, hint)) = missions::tracker(log, f) else {
        return;
    };
    let s = (view.width() / 820.)
        .min(view.height() / 475.)
        .min((view.width() / 1440.).clamp(1., 1.34));
    let width = view.width() / s;
    let d = Deck {
        p: ctx.layer_painter(egui::LayerId::new(
            egui::Order::Middle,
            "sol.tracker".into(),
        )),
        origin: view.min,
        s,
    };
    let x = (width * 0.019).clamp(14., 32.);
    let mut y = if boarding::inside(log) {
        if rooms::position(log).is_some() {
            254.
        } else {
            68.
        }
    } else if f.cockpit && log.walker.is_none() {
        if width < 1000. { 66. } else { x }
    } else if width < 980. && (!f.notice.is_empty() || f.scan > 0.) {
        x + 148.
    } else {
        x + 81.
    };
    let text =
        d.p.layout(hint, FontId::proportional(14. * s), TEXT, 210. * s);
    let height = 46. + text.size().y / s;
    if marker.intersects(d.area([x, y, 235., height])) {
        // Keep the lock diamond and off-screen direction arrow readable.
        y = (marker.bottom() - view.top()) / s + 8.;
    }
    d.fill([x, y, 235., height], pane(201));
    d.fill([x, y, 2., height], SKY);
    d.fill([x + 13., y + 10., 22., 20.], SKY);
    d.mono(x + 24., y + 20., CENTER, 14., DARK, "K");
    d.text(
        x + 44.,
        y + 20.,
        LEFT,
        14.,
        SKY,
        format!("任务   /   {title}"),
    );
    d.p.galley(d.pos(x + 13., y + 36.), text, TEXT);
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, PointerButton, RawInput};

    #[test]
    fn opening_follows_the_pin_and_switching_pages_preserves_manual_selection() {
        let mut pass = Passport::preview("earth", false);
        let mut f = Flight::default();
        missions::scan(&mut pass.log);
        assert!(missions::execute(&mut pass, &mut f, Command::Decide(0, 0)));
        assert!(missions::execute(&mut pass, &mut f, Command::Sign(2, 0)));
        f.desk.open(&pass.log);
        assert_eq!((f.desk.page, f.desk.selected), (Page::Contracts, 2));
        f.desk.select(Page::Contracts, 1);
        f.desk.switch(&pass.log, Page::Contracts);
        assert_eq!(f.desk.selected, 1);
        f.desk.switch(&pass.log, Page::Story);
        f.desk.switch(&pass.log, Page::Contracts);
        assert_eq!(f.desk.selected, 2);
    }

    #[test]
    fn project_clicks_require_funds_and_a_separate_confirmation() {
        let ctx = egui::Context::default();
        let mut pass = Passport::preview("earth", false);
        let mut f = Flight {
            panel: Panel::Missions,
            ..default()
        };
        let viewport = Box2::from_min_size(Pos2::ZERO, vec2(SIZE.0 + 28., SIZE.1 + 28.));
        let frame = |pass: &Passport, f: &mut Flight, events| {
            let mut out = ctx.run_ui(
                RawInput {
                    screen_rect: Some(viewport),
                    events,
                    ..default()
                },
                |_| console(&ctx, viewport, pass, f, None),
            );
            out.textures_delta.clear();
        };
        let click = |pass: &Passport, f: &mut Flight, x: f32, y: f32| {
            let pos = viewport.min + vec2(14. + x, 14. + y);
            let button = |pressed| Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: default(),
            };
            frame(pass, f, vec![Event::PointerMoved(pos), button(true)]);
            frame(pass, f, vec![button(false)]);
            // Register the replacement buttons for the next pointer-down.
            frame(pass, f, vec![]);
        };
        frame(&pass, &mut f, vec![]);
        frame(&pass, &mut f, vec![]);
        click(&pass, &mut f, 546., 44.);
        assert_eq!(f.desk.page, Page::Projects);
        click(&pass, &mut f, 88., 210.);
        assert_eq!(f.desk.selected, 1);
        click(&pass, &mut f, 512., 510.);
        assert!(f.desk.confirm.is_none() && f.desk.pending.is_none());
        pass.log.ops.credits = 100;
        frame(&pass, &mut f, vec![]);
        click(&pass, &mut f, 512., 510.);
        assert_eq!(f.desk.confirm, Some(Command::Invest(1, 0)));
        assert!(f.desk.pending.is_none());
        click(&pass, &mut f, 805., 427.);
        assert!(f.desk.confirm.is_none() && f.desk.pending.is_none());
        click(&pass, &mut f, 512., 510.);
        click(&pass, &mut f, 930., 525.);
        assert!(f.desk.pending.is_none());
        assert_eq!(f.desk.confirm, Some(Command::Invest(1, 0)));
        click(&pass, &mut f, 930., 427.);
        assert_eq!(f.desk.pending, Some(Command::Invest(1, 0)));
        assert_eq!(pass.log.ops.credits, 100);
        f.desk.pending = None;
        let key = |key, pressed, repeat| egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat,
            modifiers: default(),
        };
        use egui::Key::{Enter, Num1, R};
        frame(
            &pass,
            &mut f,
            vec![key(Num1, true, false), key(Num1, false, false)],
        );
        assert_eq!(f.desk.confirm, Some(Command::Invest(1, 0)));
        assert!(f.desk.back() && f.desk.pending.is_none());
        frame(&pass, &mut f, vec![key(Enter, true, false)]);
        assert!(f.desk.pending.is_none());
        frame(
            &pass,
            &mut f,
            vec![key(Num1, true, false), key(Enter, true, true)],
        );
        frame(
            &pass,
            &mut f,
            vec![key(Enter, true, true), key(Enter, false, false)],
        );
        assert!(f.desk.pending.is_none());
        frame(
            &pass,
            &mut f,
            vec![key(Enter, true, false), key(Enter, false, false)],
        );
        assert_eq!(f.desk.pending.take(), Some(Command::Invest(1, 0)));
        missions::scan(&mut pass.log);
        assert!(missions::execute(&mut pass, &mut f, Command::Bind(0, 0, 0)));
        f.desk.select(Page::Books, 0);
        frame(&pass, &mut f, vec![]);
        frame(
            &pass,
            &mut f,
            vec![key(R, true, false), key(R, false, false)],
        );
        assert!(f.desk.reading);
        assert!(f.desk.back());
        assert!(!f.desk.reading && !f.desk.back());
        click(&pass, &mut f, 950., 140.);
        assert!(f.desk.reading);
        click(&pass, &mut f, 460., 512.);
        assert!(f.desk.pending.is_none());
        click(&pass, &mut f, 950., 140.);
        assert!(!f.desk.reading);
        click(&pass, &mut f, 460., 512.);
        assert_eq!(f.desk.pending, Some(Command::Next(0, 1)));
    }
}
