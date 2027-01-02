//! Asynchronous Lambert opportunities. Each square represents a computed
//! departure date and flight duration, not an interpolated background.
use super::*;
use afcs::{compute, seconds, speed};
use orbital::{Itinerary, Window};
struct Solutions {
    stamp: f64,
    plans: Vec<Itinerary>,
    grid: Vec<Window>,
}
use std::sync::{Arc, OnceLock};

#[derive(Default)]
pub(super) struct Planner {
    route: Option<(usize, usize)>,
    grid: Option<Arc<OnceLock<Solutions>>>,
    pub(super) assist: bool,
    aero: bool,
    pub(super) preview: Option<Itinerary>,
    strategy: usize,
    choice: Option<usize>,
    days: f64,
}

fn select(grid: &[Window], policy: usize, utc: f64, days: f64) -> Option<usize> {
    let score = |w: &Window| {
        let wait = (w.departure - utc).max(0.);
        let total = w.duration + wait;
        match policy {
            1 => w.dv,
            2 => total,
            3 => wait + w.dv * 1e-6,
            4 => (total - days * 86400.).abs(),
            _ => w.dv * total.sqrt(),
        }
    };
    grid.iter()
        .enumerate()
        .filter(|(_, w)| w.dv.is_finite())
        .min_by(|(_, a), (_, b)| score(a).total_cmp(&score(b)))
        .map(|(i, _)| i)
}

pub(super) fn draw(ui: &mut Ui, d: &Deck, log: &Journal, f: &mut Flight) {
    let state = log.sim.state;
    let from = state.body;
    let to = f.target;
    let v = &log.sim.vehicle;
    d.glass([24., 132., 712., 438.], SKY);
    d.glass([754., 132., 406., 438.], SKY);
    d.text(42., 158., LEFT, 16., SKY, "Lambert   /   转移窗口");
    if d.button(ui, [558., 145., 154., 32.], "更改目的地", false, true) {
        f.action = Some(Action::Chart);
    }
    d.text(
        774.,
        157.,
        LEFT,
        16.,
        SKY,
        format!("{}   →   {}", BODIES[from].name, BODIES[to].name),
    );
    if from == to || nav::system(from) != nav::system(to) {
        d.paragraph(
            45.,
            210.,
            620.,
            16.,
            if from == to {
                "请在星图中选择另一个天体。调整本地轨道请使用「轨道与节点」。"
            } else {
                "常规转移限同一恒星系。跨恒星系请从星图标记跃迁航点。"
            },
        );
        return;
    }
    let a = &mut f.afcs_ui.route;
    let changed = d.button(ui, [214., 145., 98., 32.], "引力借力", a.assist, true);
    if changed {
        a.assist = !a.assist;
    }
    let allowed = nav::landable(to)
        && super::super::vehicle::gas(to, 0.).top > 0.
        && v.field_strength() >= 0.35
        && !v.tripped
        && v.heat <= 0.91;
    let toggle = d.button(ui, [319., 145., 108., 32.], "气动捕获", a.aero, allowed);
    let invalid = a.aero && !allowed;
    if toggle || invalid {
        a.aero = !a.aero;
    }
    let refresh = d.button(ui, [434., 145., 114., 32.], "重新搜索", false, true);
    if a.route != Some((from, to)) || refresh || changed || toggle || invalid {
        let t = log.utc;
        a.route = Some((from, to));
        let (assist, air, vehicle) = (a.assist, a.aero, *v);
        a.preview = None;
        a.grid = Some(compute(move || {
            let plans = orbital::search(state, to, t, assist, air, &vehicle);
            let grid = plans.iter().map(|p| p.window).collect();
            Solutions {
                plans,
                grid,
                stamp: t,
            }
        }));
        a.choice = None;
        if a.days == 0. {
            a.days = 10.;
        }
    }
    for (i, label) in ["均衡", "低 Δv", "短时间", "立即", "指定抵达"]
        .into_iter()
        .enumerate()
    {
        if d.button(
            ui,
            [45. + 134. * i as f32, 190., 126., 32.],
            label,
            a.strategy == i,
            true,
        ) {
            a.choice = None;
            a.strategy = i;
        }
    }
    if a.strategy == 4 {
        afcs::adjust(
            ui,
            d,
            [774., 184., 365.],
            "抵达时间  +天",
            &mut a.days,
            0.1,
            0.001,
            100000.,
        );
    }
    let Some(results) = a.grid.as_ref().and_then(|g| g.get()) else {
        d.text(375., 363., CENTER, 16., SOFT, "正在求解轨道转移…");
        return;
    };
    let stamp = results.stamp;
    let grid = &results.grid;
    let Some(best) = select(grid, a.strategy, stamp, a.days) else {
        d.text(
            375.,
            363.,
            CENTER,
            16.,
            AMBER,
            if a.aero {
                "未找到安全气动走廊，请关闭气动捕获"
            } else if a.assist {
                "无可用借力路径，请尝试直接转移"
            } else {
                "未找到有效转移窗口"
            },
        );
        return;
    };
    let (lo, hi) = grid
        .iter()
        .filter(|w| w.dv.is_finite())
        .fold((f64::INFINITY, 0_f64), |(lo, hi), w| {
            (lo.min(w.dv), hi.max(w.dv))
        });
    let mut hover = None;
    for (i, w) in grid.iter().enumerate() {
        let x = 125. + (i % 12) as f32 * 49.;
        let y = 240. + (i / 12) as f32 * 30.;
        let rect = d.area([x, y, 46., 27.]);
        let t = ((w.dv - lo) / (hi - lo).max(0.001)).sqrt().clamp(0., 1.);
        let color = if w.dv.is_finite() {
            Ink::from_rgb(
                (36. + 187. * t) as u8,
                (213. - 139. * t) as u8,
                (189. - 122. * t) as u8,
            )
        } else {
            RULE
        };
        d.p.rect_filled(rect, 2, color);
        if w.dv.is_finite() {
            let response = ui
                .interact(
                    rect,
                    ui.make_persistent_id(("transfer", i)),
                    egui::Sense::click(),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if response.clicked() {
                a.choice = Some(i);
            }
            if response.hovered() {
                hover = Some(i);
            }
        }
        if a.choice.unwrap_or(best) == i || hover == Some(i) {
            d.p.rect_stroke(
                rect,
                2,
                Stroke::new(2.5 * d.s, TEXT),
                egui::StrokeKind::Inside,
            );
        }
        if i % 12 == 0 {
            d.mono(
                116.,
                y + 13.,
                RIGHT,
                12.,
                SOFT,
                if a.assist {
                    format!("×{:.2}", 0.10 + 0.15 * (i / 12) as f64)
                } else {
                    seconds(w.duration)
                },
            );
        }
        if i < 12 && i % 3 == 0 {
            d.mono(
                x + 22.,
                495.,
                CENTER,
                12.,
                SOFT,
                if a.assist {
                    format!("{}/12", i)
                } else {
                    seconds(w.departure - stamp)
                },
            );
        }
    }
    let selected = a.choice.unwrap_or(best);
    let plan = results.plans[selected];
    a.preview = Some(plan);
    let pick = grid[selected];
    let look = grid[hover.unwrap_or(selected)];
    d.text(
        42.,
        523.,
        LEFT,
        13.,
        SKY,
        format!("Δv   {}   →   {}", speed(lo), speed(hi)),
    );
    d.text(
        710.,
        523.,
        RIGHT,
        13.,
        SOFT,
        if a.assist {
            "横轴  相对窗口      纵轴  首段半周期倍率"
        } else {
            "横轴  等待时间      纵轴  航程"
        },
    );
    d.text(
        42.,
        547.,
        LEFT,
        13.,
        TEXT,
        format!(
            "指针    等待 {}     航行 {}     Δv {}",
            seconds(look.departure - stamp),
            seconds(look.duration),
            speed(look.dv)
        ),
    );
    if a.strategy != 4 {
        d.text(
            774.,
            199.,
            LEFT,
            14.,
            SOFT,
            if let Some(fly) = plan.assist {
                BODIES[fly.body].name
            } else if a.choice.is_some() {
                "手选窗口"
            } else {
                "策略推荐窗口"
            },
        );
    }
    let acceleration = v.rcs_accel() * 0.87;
    let old = pick.departure + 120. < log.utc;
    for (i, (label, value)) in [
        ("等待", seconds((pick.departure - log.utc).max(0.))),
        ("航行时间", seconds(pick.duration)),
        ("所需 Δv", speed(pick.dv)),
        ("驱动时长估算", seconds(pick.dv / acceleration)),
        ("抵达相对速度", speed(pick.arrival_speed)),
        ("曲率驱动", v.active_label().to_owned()),
    ]
    .into_iter()
    .enumerate()
    {
        let y = 238. + 25. * i as f32;
        d.text(774., y, LEFT, 14., SOFT, label);
        d.mono(
            1139.,
            y,
            RIGHT,
            15.,
            if i == 5 && acceleration <= 0. {
                AMBER
            } else {
                TEXT
            },
            value,
        );
    }
    if old {
        d.text(774., 411., LEFT, 14., AMBER, "窗口已过，请重新搜索。");
    } else if a.assist || a.aero {
        if let Some(fly) = plan.assist {
            d.text(
                774.,
                394.,
                LEFT,
                13.,
                SKY,
                format!(
                    "经 {}   +{}   转角 {:.1}°",
                    BODIES[fly.body].name,
                    seconds(fly.at - pick.departure),
                    fly.turn.to_degrees()
                ),
            );
            d.text(
                774.,
                415.,
                LEFT,
                13.,
                TEXT,
                format!(
                    "近点 {}   修正 {}",
                    afcs::radius(fly.radius - BODIES[fly.body].radius),
                    speed(fly.correction)
                ),
            );
        }
        if let Some(e) = plan.air {
            d.text(
                774.,
                437.,
                LEFT,
                13.,
                SKY,
                format!(
                    "掠入高度 {:.1} km    减速 {}",
                    e.altitude / 1000.,
                    speed(e.loss)
                ),
            );
            d.text(
                774.,
                458.,
                LEFT,
                13.,
                TEXT,
                format!(
                    "动压 {:.1} kPa    热流 {:.2} MW/m²",
                    e.peak_q / 1000.,
                    e.flux
                ),
            );
        }
        d.text(
            774.,
            483.,
            LEFT,
            12.,
            SOFT,
            "轨道图切至恒星系预览。估算不含起飞与额外修正。",
        );
    } else {
        d.paragraph(
            774.,
            392.,
            356.,
            13.,
            if !allowed {
                "气动捕获需要有效热盾、热余量和有大气的固体目标。可用引力借力搜索两段航程。"
            } else {
                "打开引力借力可搜索两段航程。气动捕获利用大气减速，离开后动力修圆。"
            },
        );
        d.text(
            774.,
            483.,
            LEFT,
            12.,
            SOFT,
            "两体估算。实际起飞与修正可能增加消耗。",
        );
    }
    if d.button(
        ui,
        [773., 509., 363., 42.],
        "按选定窗口执行转移",
        true,
        !old && acceleration > 0.,
    ) {
        afcs::launch(
            f,
            if plan.assist.is_some() || plan.air.is_some() {
                dynamics::Command::Itinerary(Box::new(plan))
            } else {
                dynamics::Command::Transfer {
                    body: to,
                    departure: pick.departure,
                    duration: pick.duration,
                    injection: pick.injection,
                }
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn policies_exclude_unreachable_cells_and_respect_wait_times() {
        let grid = [
            Window {
                dv: f64::INFINITY,
                ..default()
            },
            Window {
                dv: 100.,
                departure: 1.,
                duration: 800.,
                ..default()
            },
            Window {
                dv: 20.,
                departure: 150.,
                duration: 10.,
                ..default()
            },
            Window {
                dv: 40.,
                departure: 40.,
                duration: 25.,
                ..default()
            },
        ];
        assert_eq!(select(&grid, 1, 0., 0.), Some(2));
        assert_eq!(select(&grid, 2, 0., 0.), Some(3));
        assert_eq!(select(&grid, 3, 0., 0.), Some(1));
        assert_eq!(select(&grid, 4, 0., 800. / 86400.), Some(1));
    }
}
