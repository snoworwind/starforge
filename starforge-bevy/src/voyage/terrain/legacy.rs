//! Earlier signed terrain, used only to validate and re-anchor saved
//! expeditions. In particular an old EVA walker may be outside the apron.
use super::*;

/// Version 1 predates terrain revision tags. The ship and any walker
/// outside must agree with a *single* old surface, including its apron.
pub(in crate::voyage) fn anchored(ship: Position, keel: f64, outside: Option<Position>) -> bool {
    let matches = |surface: fn(usize, DVec3) -> (f64, f64)| {
        let level = surface(ship.body, ship.up).0;
        if (ship.altitude - keel - level).abs() > 0.001 {
            return false;
        }
        outside.is_none_or(|p| {
            let land = surface(p.body, p.up).1;
            (apron(ship, level, p, land) - p.altitude).abs() < 0.1
        })
    };
    matches(super::surface)
        || matches(surface)
        || (ship.body == 2
            && matches(|_, n| {
                let h = geology::earth_03(n);
                (h.max(0.), h)
            }))
}

fn apron(ship: Position, level: f64, p: Position, land: f64) -> f64 {
    let site = Landing {
        center: ship.up,
        level,
        radius: ship.radius(),
    };
    // Only version 1 saves made before natural landings used this grading.
    let t = ((site.distance(p.up) - 47.) / 97.).clamp(0., 1.);
    let h = site.level.lerp(bed(p.body, land), ease(t));
    if p.body == 2 { h.max(0.) } else { h }
}

#[cfg(test)]
pub(in crate::voyage) fn height(p: Position, parked: Option<Position>) -> f64 {
    let (raw, land) = surface(p.body, p.up);
    let Some(ship) = parked else { return raw };
    apron(ship, surface(ship.body, ship.up).0, p, land)
}

// Warp fluvial divides in planet-fixed metres. Suppress fine rock ribs
// on floodplains and soften the change of relief on the coastal plain.
fn drainage(p: DVec3, elevation: f64) -> f64 {
    if elevation <= 0. {
        return 0.;
    }
    let hills = ease((elevation / 520.).min(1.));
    let warp = noise(p / 1460.) * 590. + noise(p / 365.) * 118. + noise(p / 89.) * 22.;
    let q = p + DVec3::new(0.78, -0.49, 0.93) * warp;
    let valley = noise(q / 2730.).abs();
    let branch = noise(q / 521.).abs();
    let floodplain = ease((valley / 0.23).min(1.));
    let divide = ease((branch / 0.34).min(1.));
    let rib = (0.43 - noise(q / 104.).abs()) * 15. + noise(q / 19.) * 1.6;
    let scale = (0.42 + elevation / 2100.).min(1.6);
    let cut = (floodplain - 0.71) * 117. + floodplain * ((divide - 0.68) * 42. + divide * rib);
    // Resistant beds cut across the drainage network. Foot slopes collect
    // talus, while wind and runoff flute steep walls down to ledge scale.
    // The sign and slope of this field are independent of the camera LOD.
    let rib_axis = q + DVec3::new(-0.48, 0.62, 0.51) * (noise(q / 73.) * 13.);
    let spine = noise(rib_axis / 311.).abs();
    let crag = ease(((0.39 - spine) / 0.34).clamp(0., 1.));
    let highlands = ease(((elevation - 260.) / 1860.).clamp(0., 1.));
    let flutes = (0.36 - noise(rib_axis / 44.).abs()) * 7.5
        + 1.1 * noise(rib_axis / 11.)
        + 0.19 * noise(rib_axis / 1.95);
    let banks = (crag - 0.26) * (22. + 46. * highlands) + (0.4 + crag + highlands) * flutes;
    let relief = cut + 238. * noise(q / 5870.) + floodplain * divide * banks;
    hills * scale * relief
}

fn surface(body: usize, n: DVec3) -> (f64, f64) {
    let h = elevation(body, n);
    let p = n * BODIES[body].radius;
    let mountain = if body == 2 {
        (h.abs() / 2100.).clamp(0.1, 1.5)
    } else if body == 4 {
        0.8
    } else {
        0.63
    };
    let ridge = |d: f64| (0.46 - noise(p / d).abs()) * d;
    let fine = noise(p / 48.) * 3.8
        + noise(p / 8.7) * 0.42
        + noise(p / 1.55) * 0.072
        + noise(p * 3.) * 0.011;
    let delta = (ridge(4200.) * 0.29 + ridge(870.) * 0.24 + ridge(216.) * 0.16 + fine) * mountain;
    if body == 2 {
        let land = coast::level(n, p, h, delta + drainage(p, h));
        (land.max(0.), land)
    } else {
        (h + delta, h + delta)
    }
}
