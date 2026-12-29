//! The centre lower gap between tracker, wing chat and the EVA baseline
//! strip. This layer never handles a pointer or takes focus from the helm.
use super::*;
use bevy_egui::egui::{self, Align2, Color32, FontId, Pos2, Rect, Stroke, vec2};

const CYAN: Color32 = Color32::from_rgb(111, 223, 236);
const GOLD: Color32 = Color32::from_rgb(255, 192, 109);
const WHITE: Color32 = Color32::from_rgb(238, 248, 253);
const RULE: Color32 = Color32::from_rgb(50, 84, 100);
const SOFT: Color32 = Color32::from_rgb(165, 190, 204);
const W: f32 = 320.;
const H: f32 = 184.;
const LEFT: Align2 = Align2::LEFT_CENTER;
const RIGHT: Align2 = Align2::RIGHT_CENTER;

fn frame(view: Rect) -> Rect {
    let k = (view.width() / 820.)
        .min(view.height() / 475.)
        .min((view.width() / 1440.).clamp(1., 1.34));
    let width = view.width() / k;
    let inset = (width * 0.019).clamp(14., 32.);
    let s = k * ((width - 2. * inset - 534.) / W).min(1.);
    let size = vec2(W, H) * s;
    let centre = (view.center().x - 22. * k).max(view.left() + (inset + 241.) * k + size.x * 0.5);
    Rect::from_center_size(
        Pos2::new(centre, view.bottom() - (100. + inset) * k - size.y * 0.5),
        size,
    )
}

struct Glass {
    p: egui::Painter,
    origin: Pos2,
    s: f32,
}
impl Glass {
    fn pos(&self, x: f32, y: f32) -> Pos2 {
        self.origin + vec2(x, y) * self.s
    }
    fn text(&self, x: f32, y: f32, align: Align2, ink: Color32, line: impl ToString) {
        self.p.text(
            self.pos(x, y),
            align,
            line,
            FontId::proportional(14. * self.s),
            ink,
        );
    }
    fn line(&self, a: [f32; 2], b: [f32; 2], c: Color32) {
        self.p.line_segment(
            [self.pos(a[0], a[1]), self.pos(b[0], b[1])],
            Stroke::new(self.s.max(1.), c),
        );
    }
    fn progress(&self, value: f32, ink: Color32) {
        self.p.rect_filled(
            Rect::from_min_size(self.pos(0., H - 4.), vec2(W * value, 4.) * self.s),
            0,
            ink,
        );
    }
    fn ring(&self, c: Pos2, r: f32, col: Color32) {
        self.p
            .circle_stroke(c, r * self.s, Stroke::new(self.s.max(1.), col));
    }
    fn pulse(&self, log: &Journal, f: &Flight) {
        let s = &f.instruments;
        let saved = log.ops.instruments.pulse[log.ship.body].filter(|_| !s.retake);
        let obs = saved.map_or_else(|| Observation::at(log, s.star), |pulse| pulse.obs);
        let d = obs.reticle();
        let (name, _, _, ms) = sky::SOURCES[obs.star];
        let centre = self.pos(65., 89.);
        self.ring(centre, 44., RULE);
        self.ring(centre, 20., RULE);
        self.ring(centre, 7., CYAN);
        self.line([17., 89.], [113., 89.], RULE);
        self.line([65., 41.], [65., 137.], RULE);
        let aimed = obs.error() <= CONE;
        let aim =
            centre + vec2(d.x, d.y).normalized() * (obs.error() as f32 * 3.5).min(44.) * self.s;
        let ink = if aimed { CYAN } else { GOLD };
        self.p.circle_filled(aim, 4. * self.s, ink);
        self.text(128., 49., LEFT, CYAN, format!("{name}   /   {ms:.2} ms"));
        self.text(
            128.,
            75.,
            LEFT,
            WHITE,
            format!("偏差 {:.2}°   /   允许 2°", obs.error()),
        );
        if let Some(pulse) = saved {
            self.text(
                128.,
                100.,
                LEFT,
                WHITE,
                format!("3 秒内约 {:.0} 个周期", 3000. / ms),
            );
            self.text(
                128.,
                126.,
                LEFT,
                SOFT,
                format!("等效积分 {:.2} s", pulse.effective),
            );
            self.text(14., 160., LEFT, CYAN, "N   复测   ·   保留最佳积分");
            return;
        }
        let lateral = if d.x >= 0. { "右" } else { "左" };
        let pitch = if d.y >= 0. { "下" } else { "上" };
        self.text(
            128.,
            100.,
            LEFT,
            ink,
            format!("{lateral} {:.1}°     {pitch} {:.1}°", d.x.abs(), d.y.abs()),
        );
        self.text(
            128.,
            126.,
            LEFT,
            SOFT,
            format!(
                "转速 {:.1}°/s   ·   {:.1} m/s",
                s.drift,
                f.velocity.length()
            ),
        );
        let cue = if f.velocity.length() > SPEED {
            "按 X 制动至 5 m/s 以下"
        } else if f.avionics.level {
            "上下移动鼠标解除自动调平"
        } else if !aimed {
            "松开右键   ·   鼠标朝光点转舰首"
        } else if s.drift > STABLE {
            "保持姿态，等舰首转速降至 1.2°/s"
        } else if s.release {
            "松开 B / Z 再按"
        } else {
            "瞄准稳定   ·   按住 B 连续积分 3 秒"
        };
        self.text(14., 160., LEFT, ink, cue);
    }
    fn spectrum(&self, log: &Journal, f: &Flight) {
        use sky::{HALF, KHZ_PER_KMS, SPACING, TOLERANCE};
        let s = &f.instruments;
        let saved = log.ops.instruments.lines[log.ship.body].filter(|_| !s.retake);
        let fit = saved.unwrap_or_else(|| SpectrumFit {
            obs: Observation::at(log, s.star),
            dial: s.dial,
            velocity: f.velocity,
        });
        let line = fit.obs.shift(fit.velocity);
        let centre = if saved.is_some() {
            (line / 200.).round() * 200.
        } else {
            s.centre
        };
        let interference = centre + if line >= centre { -153. } else { 167. };
        let lock = (fit.dial - line).abs() <= TOLERANCE;
        let ink = if lock { CYAN } else { GOLD };
        self.text(
            14.,
            47.,
            LEFT,
            WHITE,
            format!("H I    1420.406 MHz   {:+.1} kHz", fit.dial),
        );
        self.text(
            306.,
            47.,
            RIGHT,
            ink,
            if lock { "双峰锁定" } else { "寻找双峰" },
        );
        for i in 0..=8 {
            let x = 16. + 36. * i as f32;
            self.line([x, 64.], [x, 113.], RULE);
        }
        let mut trace = Vec::with_capacity(289);
        for i in 0..=288 {
            let t = i as f64;
            let k = centre - HALF + t * (2. * HALF / 288.);
            let peak = |c: f64, w: f64| (-0.5 * ((k - c) / w).powi(2)).exp();
            let noise = (t * 2.33).sin() + (t * 4.67 + 3.).sin() + (t * 0.37).sin();
            let power = 38. * peak(line, 8.)
                + 27. * peak(line + SPACING, 7.)
                + 43. * peak(interference, 4.)
                + noise;
            trace.push(self.pos(16. + i as f32, 110. - power as f32));
        }
        self.p
            .add(egui::Shape::line(trace, Stroke::new(1.3 * self.s, WHITE)));
        for k in [fit.dial, fit.dial + SPACING] {
            let x = 160. + 144. * ((k - centre) / HALF) as f32;
            self.line([x, 61.], [x, 114.], ink);
            self.line([x - 3., 61.], [x + 3., 61.], ink);
        }
        if saved.is_some() {
            self.text(
                14.,
                131.,
                LEFT,
                WHITE,
                format!("视向接近速度 {:+.2} km/s", fit.dial / KHZ_PER_KMS),
            );
            self.text(
                14.,
                160.,
                LEFT,
                CYAN,
                format!("N   复测   ·   最小残差 {:.2} kHz", fit.residual()),
            );
        } else {
            self.text(
                14.,
                131.,
                LEFT,
                SOFT,
                "Z 左   B 右   ·   长按扫频，轻点 2 kHz",
            );
            self.text(
                14.,
                160.,
                LEFT,
                ink,
                if s.release {
                    "先松开 B / Z，再按键调谐"
                } else if f.velocity.length() > SPEED {
                    "按 X 制动至 5 m/s 以下"
                } else if lock {
                    "松开 Z / B 保持锁定 1.6 秒"
                } else {
                    "两根标线对双峰   ·   孤峰是干扰"
                },
            );
        }
    }

    fn array(&self, log: &Journal, f: &Flight, field: Field) {
        let s = &f.instruments;
        let p = log.eye();
        let n = field.count();
        let mut points = field.points;
        if n < 3 {
            points[n] = field.target(log.ship, s.reverse);
        }
        let center = self.pos(64., 89.);
        self.ring(center, 44., RULE);
        self.ring(center, 22., RULE);
        let vectors = points.map(|q| q.map(|q| field::compass(p, q)));
        let range = vectors.iter().flatten().fold(50_f64, |a, b| a.max(b.1));
        let point =
            |(v, m): (Vec2, f64)| center + vec2(v.x, v.y) * (m / range) as f32 * (44. * self.s);
        for (i, j) in [(0, 1), (1, 2), (2, 0)] {
            if let (Some(a), Some(b)) = (vectors[i], vectors[j]) {
                self.p
                    .line_segment([point(a), point(b)], Stroke::new(1., RULE));
            }
        }
        for (j, q) in vectors.iter().enumerate() {
            if let Some(v) = q {
                let x = point(*v);
                let ink = if n == j { GOLD } else { CYAN };
                self.ring(x, 4., ink);
                self.p.text(
                    x - vec2(0., 10. * self.s),
                    Align2::CENTER_CENTER,
                    ["A", "B", "C"][j],
                    FontId::monospace(13. * self.s),
                    ink,
                );
            }
        }
        self.p.add(egui::Shape::convex_polygon(
            vec![
                center - vec2(0., 6.) * self.s,
                center + vec2(-4., 4.) * self.s,
                center + vec2(4., 4.) * self.s,
            ],
            WHITE,
            Stroke::NONE,
        ));
        self.text(
            128.,
            49.,
            LEFT,
            CYAN,
            [
                "A   首台检波器",
                "B   第二台检波器",
                "C   接触激发",
                "三点测量已完成",
            ][n],
        );
        self.text(128., 75., LEFT, WHITE, field.spans(p));
        if n == 3 {
            self.text(128., 100., LEFT, SOFT, "C 至 A / B   ·   模拟");
            self.text(
                128.,
                126.,
                LEFT,
                SOFT,
                format!("N 复测 · 短边 {:.1} m", field.aperture()),
            );
            self.text(14., 160., LEFT, CYAN, field.result());
            return;
        }
        if let Some((_, m)) = vectors[n] {
            self.text(128., 100., LEFT, GOLD, format!("建议点距你 {m:.1} m"));
        } else {
            self.text(128., 100., LEFT, SOFT, "顶部朝前   ·   白标是你");
        }
        self.text(
            128.,
            126.,
            LEFT,
            SOFT,
            if n == 0 {
                "三边各 28 至 44 m"
            } else {
                "Z 换侧   ·   长按撤收"
            },
        );
        let (ink, cue) = if s.reset > 0. {
            (GOLD, "按满 1.5 秒撤收   ·   松开只换侧")
        } else if s.release {
            (GOLD, "先松开 B / Z，再移动到下一点")
        } else if boarding::deck::on_platform(log) {
            (GOLD, "从两根黄柱间走下外梯，再布设")
        } else if !field.ready(p) && vectors[n].is_none() {
            (GOLD, "直线受阻   ·   Z 换侧或绕行布设")
        } else if !field.ready(p) {
            (GOLD, "朝金标走   ·   离各测点 28 至 44 m")
        } else if f.boarding.velocity.length() >= 0.15 {
            (GOLD, "松开方向键，停稳后按住 B")
        } else if n == 2 {
            (CYAN, "间距合格   ·   按住 B 一秒激发")
        } else {
            (CYAN, "按住 B 一秒布设检波器")
        };
        self.text(14., 160., LEFT, ink, cue);
    }
}

pub(in crate::voyage) fn draw(ctx: &egui::Context, view: Rect, log: &Journal, f: &Flight) {
    let s = &f.instruments;
    let Some(mode) = s.mode else {
        return;
    };
    if !permitted(f) || !same_place(log, mode) {
        return;
    }
    let rect = frame(view);
    let p = ctx
        .layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            "sol.survey".into(),
        ))
        .with_clip_rect(rect);
    p.rect_filled(rect, 5, Color32::from_rgba_unmultiplied(6, 16, 27, 234));
    let d = Glass {
        p,
        origin: rect.min,
        s: rect.width() / W,
    };
    let (title, next) = match mode {
        Signal(_) => ("射电   /   脉冲星定向", "V   频谱"),
        Spectrum(_) => ("频谱   /   氢线校准", "V   定向"),
        Array(..) => ("舱外   /   主动地震阵", "V   关闭"),
        _ => return,
    };
    d.text(
        14.,
        17.,
        LEFT,
        CYAN,
        if s.retake {
            format!(
                "复测   /   {}",
                title.split('/').next_back().unwrap().trim()
            )
        } else {
            title.into()
        },
    );
    d.text(
        306.,
        17.,
        RIGHT,
        WHITE,
        if s.second { "V   关闭" } else { next },
    );
    d.line([14., 32.], [306., 32.], RULE);
    d.line([14., 143.], [306., 143.], RULE);
    match mode {
        Signal(_) => d.pulse(log, f),
        Spectrum(_) => d.spectrum(log, f),
        Array(b, i) => d.array(
            log,
            f,
            if s.retake {
                s.trial
            } else {
                log.ops.instruments.stations[slot(b, i)]
            },
        ),
        _ => return,
    }
    if s.reset > 0. {
        d.progress(s.reset / RESET, GOLD);
    } else if !s.retake && log.ops.instruments.done(mode) {
        d.progress(1., CYAN);
    } else {
        d.progress(s.progress, CYAN);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn console_stays_clear_of_lower_glass_and_side_columns() {
        for (w, h) in [
            (640., 480.),
            (1280., 720.),
            (1080., 1920.),
            (3440., 1440.),
            (820., 475.),
        ] {
            let view = Rect::from_min_size(Pos2::new(28., 15.), vec2(w, h));
            let k = (w / 820.).min(h / 475.).min((w / 1440.).clamp(1., 1.34));
            let inset = (0.019 * w).clamp(14. * k, 32. * k);
            let r = frame(view);
            assert!(r.left() > view.left() + inset + 235. * k);
            assert!(r.right() < view.right() - inset - 284. * k);
            assert!(r.bottom() < view.bottom() - inset - 88. * k);
            assert!(r.top() > view.top() + 155. * k);
        }
    }
}
