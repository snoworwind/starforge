//! Same grouped figures for the chase instruments and canopy projection.
use super::*;

fn quantity(value: f32) -> String {
    match value {
        v if v >= 9999.5 => format!("{:.1}k", v / 1000.),
        v if v >= 99.95 => format!("{v:.0}"),
        v if v >= 9.995 => format!("{v:.1}"),
        v if v < 0.005 => "<0.01".into(),
        v => format!("{v:.2}"),
    }
}

fn path_angle(value: f32) -> String {
    if value.abs() < 0.05 {
        "0.0°".into()
    } else {
        format!("{value:+.1}°")
    }
}

pub(super) fn display(log: &Journal, f: &Flight) -> Option<aero::Reading> {
    if log.mode != Mode::Flight || f.gate.is_some() || f.diversion.is_some() {
        return None;
    }
    aero::Reading::sample(log, f).filter(|a| a.load > 0.035)
}

pub(super) fn glass(d: &Deck, area: [f32; 4], a: aero::Reading) {
    let [x, y, w, _] = area;
    d.glass(area, AMBER);
    d.text(
        x + 12.,
        y + 14.,
        LEFT,
        13.,
        AMBER,
        format!("{}   热防护", a.phase()),
    );
    d.gauge(x + 108., y + 12., w - 120., a.load, AMBER);
    let (q, pressure) = if a.pressure >= 999.95 {
        (a.pressure / 1000., "动压 MPa")
    } else {
        (a.pressure, "动压 kPa")
    };
    let (flux, heat) = if a.flux < 1. {
        (a.flux * 1000., "热流 kW/m²")
    } else if a.flux >= 999.95 {
        (a.flux / 1000., "热流 GW/m²")
    } else {
        (a.flux, "热流 MW/m²")
    };
    for (dx, title, value, ink) in [
        (47., heat, quantity(flux), AMBER),
        (126., pressure, quantity(q), TEXT),
        (195., "航迹角", path_angle(a.gamma), SKY),
    ] {
        d.text(x + dx, y + 35., CENTER, 12., SOFT, title);
        d.mono(x + dx, y + 56., CENTER, 15., ink, value);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn angle_readout_does_not_reverse_or_flicker_around_level() {
        assert_eq!(path_angle(-0.04), "0.0°");
        assert_eq!(path_angle(0.049), "0.0°");
        assert_eq!(path_angle(-90.), "-90.0°");
        assert_eq!(path_angle(6.9), "+6.9°");
        for value in [0., 0.002, 0.1, 1., 9.995, 99.95, 1024., 24000.] {
            assert!(quantity(value).len() <= 6);
        }
    }

    #[test]
    fn thermal_strip_clears_both_instrument_banks_on_narrow_screens() {
        for width in [820., 900., 1030., 1400., 2200.] {
            let inset = (width * 0.019_f32).clamp(14., 32.);
            let [x, _, w, _] = landing_strip(width, 0.);
            assert!(x >= inset + 278. + 6. && x + w <= width - inset - 240. - 6.);
        }
    }
}
