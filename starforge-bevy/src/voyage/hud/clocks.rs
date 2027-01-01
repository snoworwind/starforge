//! All readings use one journal snapshot, including during flight replay.
use super::*;

fn hms(seconds: u64) -> String {
    format!(
        "{:02}:{:02}:{:02}",
        seconds / 3600 % 24,
        seconds / 60 % 60,
        seconds % 60
    )
}

// March-based Gregorian calendar. Each cycle contains 146097 days and
// ends on the leap day of a year divisible by 400.
fn epoch(utc: f64) -> String {
    let t = utc.floor() as i64;
    let days = t.div_euclid(86400) + 719468;
    let n = days.rem_euclid(146097);
    let y = (n - n / 1460 + n / 36524 - n / 146096) / 365;
    let ordinal = n - (365 * y + y / 4 - y / 100);
    let m = (5 * ordinal + 2) / 153;
    let day = ordinal - (153 * m + 2) / 5 + 1;
    let year = days.div_euclid(146097) * 400 + y + i64::from(m >= 10);
    let month = (m + 2) % 12 + 1;
    format!(
        "{year:04}-{month:02}-{day:02} {}",
        hms(t.rem_euclid(86400) as u64)
    )
}

// Hour angle of the star about the local pole. Reverse the sense on
// retrograde rotators so morning precedes noon. Ignore latitude, not tilt.
fn solar(up: DVec3, sun: DVec3, retrograde: bool) -> Option<u64> {
    let a = DVec3::new(up.x, 0., up.z);
    let b = DVec3::new(sun.x, 0., sun.z);
    if a.length_squared() < 1e-16 || b.length_squared() < 1e-16 {
        return None;
    }
    let angle = b.cross(a).y.atan2(b.dot(a));
    let fraction = angle / std::f64::consts::TAU;
    let day = 0.5 + if retrograde { -fraction } else { fraction };
    Some((86400. * day).round() as u64 % 86400)
}
fn elapsed(seconds: f64) -> String {
    let n = seconds as u64;
    if n < 86400 {
        hms(n)
    } else {
        format!("{}d {}", n / 86400, hms(n))
    }
}
pub(super) fn rate(value: f64) -> String {
    if value >= 100. || (value - value.round()).abs() < 0.005 {
        format!("{value:.0}×")
    } else {
        format!("{value:.2}×")
    }
}

struct Readings {
    time: String,
    local: String,
    met: String,
    speed: String,
}
impl Readings {
    fn new(log: &Journal) -> Self {
        let p = log.eye();
        let local = solar(p.up, nav::sun(p.body, log.utc), BODIES[p.body].day < 0.)
            .map(hms)
            .unwrap_or_else(|| "--:--:--".into());
        Self {
            time: epoch(log.utc),
            local,
            met: elapsed(log.elapsed),
            speed: rate(log.sim.actual),
        }
    }
}
pub(super) fn panel(d: &Deck, log: &Journal) {
    let r = Readings::new(log);
    for (x, label, value, c) in [
        (839., "宇宙时间", r.time, SKY),
        (947., "当地太阳时", r.local, TEXT),
        (1067., "任务累计", r.met, TEXT),
        (1160., "倍率", r.speed, AMBER),
    ] {
        d.text(x, 85., RIGHT, 12., SOFT, label);
        d.mono(
            x,
            105.,
            RIGHT,
            if value.len() > 16 { 12. } else { 13. },
            c,
            value,
        );
    }
}
pub(super) fn glass(d: &Deck, x: f32, y: f32, log: &Journal) {
    let r = Readings::new(log);
    d.fill([x, y, 216., 99.], pane(210));
    d.fill([x, y, 34., 1.5], SKY);
    d.text(x + 12., y + 14., LEFT, 12., SKY, "宇宙时间");
    d.text(
        x + 203.,
        y + 14.,
        RIGHT,
        12.,
        AMBER,
        format!("倍率  {}", r.speed),
    );
    d.mono(x + 12., y + 36., LEFT, 15., TEXT, r.time);
    d.rule(x + 12., y + 50., 191.);
    for (dy, label, v) in [(64., "当地太阳时", r.local), (85., "任务累计", r.met)] {
        d.text(x + 12., y + dy, LEFT, 12., SOFT, label);
        d.mono(x + 203., y + dy, RIGHT, 13., TEXT, v);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn calendar_and_long_missions() {
        assert_eq!(epoch(-0.1), "1969-12-31 23:59:59");
        assert_eq!(epoch(951782400.), "2000-02-29 00:00:00");
        assert_eq!(epoch(4107542400.), "2100-03-01 00:00:00");
        assert_eq!(elapsed(86400. * 485. + 3661.), "485d 01:01:01");
        assert_eq!(rate(0.75), "0.75×");
    }
    #[test]
    fn hour_angle_and_poles() {
        for (up, t) in [
            (DVec3::X, 12),
            (DVec3::NEG_X, 0),
            (DVec3::NEG_Z, 18),
            (DVec3::Z, 6),
        ] {
            assert_eq!(solar(up, DVec3::X, false), Some(t * 3600));
            assert_eq!(solar(up, DVec3::X, true), Some((24 - t) % 24 * 3600));
        }
        assert_eq!(solar(DVec3::Y, DVec3::X, false), None);
        for (i, body) in BODIES.iter().enumerate() {
            let star = nav::sun(i, 1798790400.);
            assert_eq!(solar(star, star, body.day < 0.), Some(43200));
        }
    }
}
