//! Contextual directions for one outstanding goal. Use the same predicates
//! as flight and boarding so a player can resume from any stable checkpoint.
use super::*;

fn tip(short: impl Into<String>, detail: impl Into<String>) -> Hint {
    Hint {
        short: short.into(),
        detail: detail.into(),
    }
}

pub(in crate::voyage) fn guide(log: &Journal, f: &Flight, focus: Focus, goal: Goal) -> Hint {
    if f.crew.aboard()
        && f.boarding.copilot()
        && (f.crew.missing || f.crew.automatic || f.crew.seal != 0)
    {
        let (short, detail) = boarding::hints(log, f);
        return tip(short, detail);
    }
    if f.boarding.busy() {
        return tip(
            "等登乘动作结束，松开 E",
            "K 收起终端，让动作继续。到位后再按 E，连续按住不会触发下一次操作。",
        );
    }
    if let Some(course) = f.course {
        let seconds = ((1. - f.progress) * course.duration() / rooms::course_rate(log, f)).ceil();
        let detail = if log.walker.is_some() {
            "离座时自动航段通常较慢。回舰桥长按 E 入座可恢复速度，也能在生活舱铺位按 R 休整。"
        } else {
            match course {
                Course::Ascent { .. } => {
                    "自动起飞只到约 80 米。要跃迁，等悬停后再按住空格爬升至离地至少 1 千米。"
                }
                Course::Descent { .. } => {
                    "保持就座，等待起落架锁定。X 可中止，再按 L 从当前位置恢复降落。"
                }
                Course::Passage { .. } => {
                    "充能阶段可按 X 取消。抵达时仍在轨道上，可先观测，再根据下一步决定是否降落。"
                }
            }
        };
        return tip(
            format!("{}中 · 约 {seconds:.0} 秒", course.label()),
            format!("K 收起终端后继续。{detail}"),
        );
    }
    if let Goal::Build(i) = goal {
        let price = COST[0];
        let name = PROJECTS[i].name;
        return if log.ops.credits < price {
            let missing = price - log.ops.credits;
            tip(
                format!("还差 {missing} · K 查看合约"),
                "挑一份顺路的合约，点「签约并跟踪」。按目标操作，再回合约页「交付合约」。经费够了，去经营页建设设施。",
            )
        } else {
            tip(
                format!("K 经营 · 建设{name}"),
                format!(
                    "选中{name}，点「投资建设」支出 {price} 经费。建成后自动接入主供电，其余设施保留等级。"
                ),
            )
        };
    }
    if f.boarding.place().is_some() {
        return tip(
            "短按 E 从座椅或铺位起身",
            "起身站稳，松开 E 再走。靠近中央驾驶座或升降台后需重新长按 E。",
        );
    }
    if f.hand.active || f.helm.active() {
        return tip(
            "松开左 Alt 或 Esc 收回指针",
            "操作设备时鼠标不控制朝向。收起指针，再用鼠标转身或操纵舰首。",
        );
    }
    if f.gate.is_some() {
        return tip(
            "按 I 关闭返航虫洞",
            "关掉虫洞才能离座或跃迁。若要暂时离开，可按 W 驶入，正式航程会保存已有记录。",
        );
    }
    let route = goal.route_goal(log, focus);
    let Some((body, site)) = route.waypoint(log) else {
        // A record awaiting filing travels with us, even across a jump.
        return aboard(log, f, Destination::Vault);
    };
    let manual = matches!(goal, Goal::Repeat(_));
    if matches!(goal, Goal::Orbit(_) | Goal::Filed(_))
        && let Some((source, remaining)) = log.cabin.probe()
        && source == body
    {
        let eta = (remaining / log.ops.probe_rate()).ceil();
        return tip(
            format!("{}探针回传 · 约 {eta:.0} 秒", BODIES[source].name),
            "K 收起终端后继续倒计时。可以离开发射台，探针会记录释放时的天体。回传后可在货舱 03 短按 E 封存。",
        );
    }
    let local = log.ship.body == body;
    let ground_task = matches!(
        goal,
        Goal::Site(..) | Goal::Transect(..) | Goal::Revisit(..) | Goal::Array(..) | Goal::Sealed(_)
    );
    let any_site = matches!(goal, Goal::Sealed(_));
    let in_field = log.walker.is_some() && !boarding::inside(log);
    let here = if in_field { log.eye() } else { log.ship };
    if local && ground_task && (any_site || sites::near(here) == Some(site)) {
        if in_field {
            if matches!(goal, Array(..)) {
                return instruments::hint(log, f, goal);
            }
            return collect(log, f, goal, here, site);
        }
        if log.ground() {
            return aboard(log, f, Destination::Surface(matches!(goal, Array(..))));
        }
        if !terrain::is_water(log.ship) && log.walker.is_none() {
            return tip(
                "按 L 自动降落 · X 中止",
                "从当前位置垂直降落。保持就座直到停稳，再长按 E 离座。若偏离地标，可在 1 千米以上重新标记并跃迁到同星参考点。",
            );
        }
    }
    let observation = local && !ground_task && !log.ground();
    if log.walker.is_some() {
        if probe_station(log, goal) {
            if rooms::position(log).and_then(rooms::nearby) != Some(rooms::Station::ProbeBay) {
                return tip(
                    "靠近货舱 04 / PROBE",
                    "从 03 封存柜沿右舷外墙向舰尾走约 4 米，看到 04 探针台的操作提示后再短按 E。",
                );
            }
            return tip(
                "货舱 04 / PROBE · 短按 E",
                "在 03 封存柜旁，沿外墙朝舰尾走到 04。短按 E 发射或查进度，回传后也可就近封存。想亲自观测，回驾驶座按住 R。",
            );
        }
        return aboard(log, f, Destination::Helm);
    }
    if log.ground() {
        return tip(
            "按住空格约 0.65 秒起飞",
            if local && ground_task {
                "还没到目标取样区。起飞后继续爬升到离地至少 1 千米，再标记目标地标。可在同一天体跃迁，不必步行几十千米。"
            } else if local && matches!(goal, Signal(_) | Spectrum(_)) {
                "起飞悬停后按 X 制动，按 V 开仪器。脉冲定向长按 B 积分，频谱用 Z 和 B 调谐。"
            } else if !local || matches!(goal, Supply(_) | Port(_)) {
                "悬停后继续按空格升至离地至少 1 千米，再跃迁或交接货物。"
            } else {
                "起飞约 8.5 秒后自动悬停。可就地按住 R 做飞行观测。若要跃迁，再按住空格升至离地至少 1 千米。"
            },
        );
    }
    if observation {
        if matches!(goal, Signal(_) | Spectrum(_)) {
            return instruments::hint(log, f, goal);
        }
        if matches!(goal, Port(_) | Supply(_)) {
            if !above_limit(log.ship) {
                return tip(
                    "按住空格爬升至离地 1 千米",
                    "上升到轨道交接区后打开 K 的商贸页，停稳即可装卸。",
                );
            }
            if let Supply(dest) = goal {
                let stop = market::stop(log, dest);
                return tip(format!("K {}", stop.short()), stop.detail(dest));
            }
            return tip(
                "K 商贸 · 查看本港货单",
                "前五项为现货。选定一项，查看买卖和逐箱报价。",
            );
        }
        if f.scan >= 1. {
            return tip(
                "松开 R 再按住 · 重新观测",
                "每次按住只记录一次。松开 R 后再按住，直到进度条填满。",
            );
        }
        let action = if manual {
            "手动复测"
        } else {
            "轨道观测"
        };
        let detail = if manual {
            "需在本期任务中亲自操作。旧档和探针回传都不计。若刚测过，先松开 R 再按住，等进度填满。"
        } else if log.cabin.probe().is_some() {
            "在途探针正在测绘别的天体。保持就座，按住 R 就能独立观测当前天体。"
        } else {
            "保持就座，按住 R 到进度填满。也可离地至少 1 千米时在货舱 04 短按 E 发射探针。K 可随时检查目标。"
        };
        return tip(
            format!("按住 R {:.1} 秒 · {action}", log.ops.scan_time()),
            detail,
        );
    }
    // A wet point or the wrong landmark on the right world can be
    // recovered by a same-world jump. Never ask the pilot to land at sea.
    if !above_limit(log.ship) {
        return tip(
            "按住空格爬升至离地 1 千米",
            "离地高度以脚下地形为准。继续按住空格，Shift 可加力。到达安全高度后，可在同一星球重新跃迁至陆地参考点。",
        );
    }
    let mut hint = navigate(
        log,
        f,
        body,
        site,
        ground_task || route != goal && !matches!(goal, Supply(_)),
    );
    if let Supply(dest) = goal {
        let stop = market::stop(log, dest);
        hint.detail = format!("抵达后{}。{}", stop.short(), hint.detail);
    }
    hint
}

pub(super) fn probe_station(log: &Journal, goal: Goal) -> bool {
    matches!(goal,Orbit(b) | Filed(b) if b == log.ship.body)
        && !log.ground()
        && log.cabin.probe().is_none()
        && above_limit(log.ship)
        && rooms::position(log).is_some_and(|q| q.x > 1.5 && (-8.0..6.0).contains(&q.y))
}

fn above_limit(p: Position) -> bool {
    p.altitude - terrain::height(p.body, p.up) >= 1000.
}

fn navigate(log: &Journal, f: &Flight, body: usize, site: usize, precise: bool) -> Hint {
    if !f.guidance || f.target != body || (precise && f.site() != site) {
        let label = if precise {
            sites::get(body, site).label
        } else {
            BODIES[body].name
        };
        return tip(
            format!("K 标记航点 · {label}"),
            format!(
                "在任务页点「标记航点」，或 K 返回后按 M 开星图，按 {} 选{}，{}按 J 标记。回到飞行画面后还要对准并再次按 J。",
                body + 1,
                BODIES[body].name,
                if precise {
                    format!("用 Tab 切换至「{label}」，")
                } else {
                    String::new()
                }
            ),
        );
    }
    if f.inspecting {
        return tip(
            "按 P 退出环绕镜头",
            "回到跟随视角，松开鼠标右键。移动鼠标转动舰首，让十字对准航点菱形。",
        );
    }
    let lock = jump::solve(log, f);
    if lock.error <= jump::CONE {
        return tip(
            "绿色锁定 · 按 J 跃迁",
            "保持舰首对准，充能时可按 X 取消。抵达后会停在参考点上空，不会自动着陆。",
        );
    }
    let action = if lock.bypass {
        "沿箭头绕行"
    } else {
        "十字对准菱形"
    };
    tip(
        format!("{action} · 偏差 {:.1}°", lock.error.to_degrees()),
        "松开右键，移动鼠标转动舰首。箭头指示视野外的目标。偏差不超过 4.5° 时变绿，再按 J。若已中止充能，可重新对准。",
    )
}

enum Destination {
    Helm,
    Vault,
    Surface(bool),
}

fn aboard(log: &Journal, f: &Flight, dest: Destination) -> Hint {
    use Destination::*;
    if log.walker.is_none() {
        if f.cruise > 0. {
            return tip(
                "按 X 制动，取消巡航",
                "离座后巡航油门仍会推动飞船。先制动，再长按 E 离开驾驶座。",
            );
        }
        return tip(
            "长按 E 离座 · 松开再乘梯",
            match dest {
                Vault => {
                    "已有资料，任何天体都能归档。离座后面向舰尾，直走约 5 米，在内梯长按 E 下到主甲板。沿中线继续走到货舱岔口。"
                }
                _ => {
                    "离座后面朝舰尾。W 向前走约 5 米，在内梯长按 E 到主甲板。面朝舰尾时左侧是右舷气闸。每次都先松开 E。"
                }
            },
        );
    }
    if !boarding::inside(log) {
        return tip(
            "登右舷外梯 · 长按 E 返舰",
            "跟随返舰指引，从外侧两根黄色立柱之间走上平台。长按 E 回到气闸，沿横廊走到内梯。",
        );
    }
    let Some(q) = rooms::position(log) else {
        return match dest {
            Helm => tip(
                "朝舰首走 · 长按 E 入座",
                "走到中央驾驶座后方，看到「入座驾驶」再长按 E。两侧是副座，无法控制飞船。",
            ),
            _ => tip(
                "朝舰尾走 · 内梯长按 E 下行",
                "离座后面朝舰尾，沿中线前行约 5 米。站上平台，松开 E 再长按，下到主甲板。",
            ),
        };
    };
    match dest {
        Helm => tip(
            "回内梯 · 长按 E 上舰桥",
            "甲板图上方是舰首。走回中间的纵廊，沿中线向舰首走到内梯，长按 E。到舰桥后继续向前，中央驾驶座后长按 E。",
        ),
        Surface(true) => tip(
            "外梯长按 E · 走下平台开 V",
            "面朝舰尾，从内梯左转沿横廊走约 11 米。外梯长按 E 下降，走出两根黄柱。按 V 开三点阵，停稳后按住 B 布设。",
        ),
        Surface(false) => tip(
            "走到右舷外梯 · 长按 E 下行",
            "甲板图右上是气闸。从内梯面朝舰尾时左转，沿横廊走约 11 米。走到外梯松开 E，再长按下降。到地面后按住 R 取样。",
        ),
        Vault if rooms::nearby(q) == Some(rooms::Station::Archive) => tip(
            "短按 E 封存全部记录",
            "当前是 03 / VAULT。也可点击屏幕下方第三个实体键全部归档。采样点单独记录，柜内样本按天体合并。",
        ),
        Vault if q.x > 1.5 && (-8.0..6.0).contains(&q.y) => tip(
            "靠近货舱 03 · 短按 E 封存",
            "03 / VAULT 在货舱外墙靠舰首的一端。若看见 04 / PROBE，沿墙向舰首走约 4 米。短按 E 封存全部记录。",
        ),
        Vault => tip(
            "主甲板 · 去右舷 03 封存柜",
            "看甲板图右侧「货舱」。从内梯沿中廊朝舰尾走约 9 米，左转入货舱。正面金点是 03 / VAULT，走近短按 E。",
        ),
    }
}

fn collect(log: &Journal, f: &Flight, goal: Goal, here: Position, site: usize) -> Hint {
    if matches!(goal, Goal::Transect(..)) {
        match log.ops.baseline(here.body, site, here) {
            None => {
                return tip(
                    "原地按住 R · 记录首样",
                    "从外梯落地即可取样。等记录完成后松开 R，走到距首样至少 60 米处再取第二份，全程留在该地标 35 千米内。",
                );
            }
            Some(d) if d < BASELINE => {
                return tip(
                    format!("距首样 {:.0}/{BASELINE} 米 · 松开 R 前行", d.floor()),
                    "从外梯外侧走下，避开起落架、陡坡和水面。Shift 快走。看距首样的直线距离，绕圈不计。达到 60 米后重新按住 R。",
                );
            }
            _ => {
                return tip(
                    "间距足够 · 重新按住 R 取样",
                    "在当前点停下，松开再按住 R，等剖面完成。回舰时从右舷外侧登上升降台，长按 E。",
                );
            }
        }
    }
    if f.scan >= 1. {
        return tip(
            "松开 R 再按住 · 重新取样",
            "每次按住 R 只记录一次。到指定位置后，松开再按住直到进度填满。",
        );
    }
    tip(
        format!("按住 R {:.1} 秒 · 采集样本", log.ops.scan_time()),
        "已经在取样区，站稳按住 R 即可。完成后按 K 查收记录。如果任务还要求封存，需回主甲板的 03 号柜。",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stand_at(log: &mut Journal, q: Vec2, height: f32) {
        let mut p = log.ship;
        boarding::deck::place(log.ship, &mut p, q, height);
        if log.ground() {
            log.mode = Mode::Walk;
        }
        log.walker = Some(p);
    }

    #[test]
    fn moon_trip_recovers_from_wrong_site_low_hover_and_a_cancelled_descent() {
        let mut log = Journal::new(3);
        let mut f = Flight::default();
        let task = Site(3, 1);
        land(&mut log);
        assert!(guide(&log, &f, Focus::Story, task).short.contains("起飞"));
        log.mode = Mode::Flight;
        log.ship.altitude += 80.;
        assert!(guide(&log, &f, Focus::Story, task).short.contains("爬升"));
        log.ship.altitude += 1000.;
        assert!(guide(&log, &f, Focus::Story, task).short.contains("静海"));
        f.target = 3;
        f.guidance = true;
        // Correct moon, wrong landmark.
        assert!(guide(&log, &f, Focus::Story, task).detail.contains("Tab"));
        f.waypoint[3] = 1;
        f.inspecting = true;
        assert!(guide(&log, &f, Focus::Story, task).short.contains("按 P"));
        f.inspecting = false;
        let dir = jump::solve(&log, &f).direction;
        log.ship.pitch = dir.y.asin();
        log.ship.yaw = (-dir.x).atan2(-dir.z);
        assert!(guide(&log, &f, Focus::Story, task).short.contains("按 J"));
        log.ship = sites::orbit(3, 1);
        f.set_course(Course::Descent { from: log.ship });
        assert!(guide(&log, &f, Focus::Story, task).detail.contains("X"));
        f.course = None;
        assert!(guide(&log, &f, Focus::Story, task).short.contains("按 L"));
        land(&mut log);
        assert!(guide(&log, &f, Focus::Story, task).short.contains("离座"));
        stand_at(&mut log, Vec2::new(0., -17.35), ships::UPPER_DECK);
        assert!(guide(&log, &f, Focus::Story, task).short.contains("内梯"));
        stand_at(&mut log, Vec2::new(0., -12.), ships::LOWER_DECK);
        assert!(guide(&log, &f, Focus::Story, task).short.contains("外梯"));
        assert!(disembark(&mut log));
        assert!(guide(&log, &f, Focus::Story, task).short.contains("按住 R"));
        scan(&mut log);
        assert!(task.met(&log, default()));
        assert!(
            guide(&log, &f, Focus::Story, Sealed(3))
                .short
                .contains("返舰")
        );
        stand_at(&mut log, Vec2::new(4.9, -3.), ships::LOWER_DECK);
        assert!(
            guide(&log, &f, Focus::Story, Sealed(3))
                .short
                .contains("封存全部")
        );
    }

    #[test]
    fn no_rounding_up_a_short_transect_or_sending_an_old_survey_back_to_mars() {
        let mut log = Journal::new(4);
        let f = Flight::default();
        let task = Transect(4, 2);
        log.ship = sites::orbit(4, 2);
        land(&mut log);
        assert!(disembark(&mut log));
        assert!(guide(&log, &f, Focus::Story, task).short.contains("首样"));
        scan(&mut log);
        let mut p = log.walker.unwrap();
        // Position::advance takes metres at local altitude, not at mean radius.
        let stride = 59.97 * (p.radius() + p.altitude) / p.radius();
        p.advance(DVec3::X * stride);
        log.walker = Some(p);
        assert!(guide(&log, &f, Focus::Story, task).short.contains("59/60"));
        p.advance(DVec3::X);
        log.walker = Some(p);
        assert!(
            guide(&log, &f, Focus::Story, task)
                .short
                .contains("间距足够")
        );
        scan(&mut log);
        assert!(task.met(&log, default()));
        log.ship = Position::anchor(8);
        log.mode = Mode::Flight;
        log.walker = None;
        assert!(
            guide(&log, &f, Focus::Story, Sealed(4))
                .short
                .contains("离座")
        );
    }

    #[test]
    fn probe_eta_tracks_power_and_probes_never_satisfy_fresh_manual_work() {
        let mut pass = Passport::preview("saturn", false);
        let mut f = Flight::default();
        stand_at(&mut pass.log, Vec2::new(4.9, -3.), ships::LOWER_DECK);
        assert!(
            guide(&pass.log, &f, Focus::Story, Orbit(6))
                .short
                .contains("靠近货舱 04")
        );
        stand_at(&mut pass.log, Vec2::new(4.9, 0.65), ships::LOWER_DECK);
        assert!(
            guide(&pass.log, &f, Focus::Story, Orbit(6))
                .short
                .contains("短按 E")
        );
        rooms::activate(&mut pass, &mut f, rooms::Station::ProbeBay, None);
        assert!(
            guide(&pass.log, &f, Focus::Story, Orbit(6))
                .short
                .contains("12 秒")
        );
        pass.log.ops.level[2] = 2;
        pass.log.ops.online = Some(2);
        assert!(
            guide(&pass.log, &f, Focus::Story, Filed(6))
                .short
                .contains("6 秒")
        );
        assert!(
            guide(&pass.log, &f, Focus::Story, Repeat(6))
                .short
                .contains("内梯")
        );
        rooms::tick(&mut pass.log, &mut f, 6.);
        assert!(
            guide(&pass.log, &f, Focus::Story, Filed(6))
                .short
                .contains("03")
        );
        pass.log.walker = None;
        assert!(
            guide(&pass.log, &f, Focus::Story, Repeat(6))
                .short
                .contains("手动复测")
        );
    }
}
