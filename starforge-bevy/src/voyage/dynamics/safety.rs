//! Time pacing only. No trajectory, acceleration or exotic matter changes.
use super::*;

fn altitude_limit(h: f64, radius: f64, deep: bool) -> usize {
    if h < 100. {
        0
    } else if h < 1000. {
        2
    } else if h < 10000. {
        3
    } else if h < 50000. {
        4
    } else if h < 120000. {
        5
    } else if h < radius.max(1000000.) {
        6
    } else if deep {
        9
    } else {
        7
    }
}

pub(in crate::voyage) fn warp_limit(log: &Journal, f: &Flight) -> usize {
    let s = &log.sim;
    if f.boarding.eva_position().is_some() {
        return 0;
    }
    if log.ground() || s.stage == Stage::Docked {
        return 9;
    }
    let p = log.ship;
    let h = if p.altitude < 200000. && nav::landable(p.body) {
        p.altitude - terrain::height(p.body, p.up)
    } else {
        p.altitude
    };
    let mut cap = altitude_limit(
        h,
        p.radius(),
        h >= p.radius().max(1000000.) && s.state.r.length() > orbital::soi(p.body, log.utc),
    );
    // A high, vacuum parking orbit can coast through a long launch window.
    // Each substep still obeys max_step and stops at departure or ignition.
    let waiting = matches!(s.stage, Stage::Transfer | Stage::Brake) && s.time > log.utc
        || s.stage == Stage::Nodes && s.remaining.is_none()
        || s.stop_at.is_some() && s.stage == Stage::Idle && s.mode != Mode::Assist;
    if waiting && h >= 120000. {
        let orbit = s.state.elements();
        let peri = orbit.peri - p.radius();
        if peri >= 120000. && orbit.ecc < 1. && vehicle::gas(p.body, peri).density < 1e-8 {
            cap = 9;
        }
    }
    if cap == 0 || s.dock_final {
        return 0;
    }
    if s.stage == Stage::Rendezvous
        && let Some(d) = s.dock
    {
        let range = d.r.distance(s.state.r);
        cap = cap.min(if range < 110. {
            0
        } else if range < 1000. {
            3
        } else if range < 20000. {
            5
        } else {
            6
        });
    }
    if s.stage == Stage::Nodes
        && !s.paused
        && let Some(n) = s.nodes.first()
    {
        let ignition = s.ignition_in(n, log.utc);
        if s.remaining.is_some() || ignition <= 3. {
            return 0;
        }
        if ignition <= 40. {
            cap = cap.min(3);
        }
    }
    let v = &s.vehicle;
    if v.tripped || v.heat >= 0.98 || v.pressure >= 80000. {
        return 0;
    }
    if v.heat >= 0.84 || v.pressure >= 50000. {
        cap = cap.min(2);
    }
    let sink = -s.state.v.dot(s.state.r.normalize_or_zero());
    if sink > 1. {
        let seconds = h / sink;
        let braking = v.lift_accel() - mu(p.body) / s.state.r.length_squared().max(1.);
        // Restrict urgency to a local approach, not distant cruise.
        // Keep a minimum intervention window even with a high-rated drive.
        let critical = seconds < 180. && sink * sink >= 1.5 * braking.clamp(0., 60.) * h;
        cap = cap.min(if seconds < 8. {
            0
        } else if critical || seconds < 30. {
            2
        } else if seconds < 60. {
            3
        } else if seconds < 180. {
            4
        } else if seconds < 600. {
            5
        } else {
            9
        });
    }
    cap
}

#[test]
fn altitude_bands_match_the_clock_buttons() {
    for (h, limit) in [
        (99., 1.),
        (100., 5.),
        (1000., 10.),
        (10000., 50.),
        (50000., 100.),
        (120000., 1000.),
        (7000000., 10000.),
    ] {
        assert_eq!(RATES[altitude_limit(h, 6371000., false)], limit);
    }
    assert_eq!(RATES[altitude_limit(1e10, 6371000., true)], 1e6);
}
