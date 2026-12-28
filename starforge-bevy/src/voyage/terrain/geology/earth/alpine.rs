//! Jointed highland relief in metres. Reuse the drainage and fold fields
//! sampled by the parent terrain, including for collision and landing.

#[inline]
pub(super) fn relief(fold: f64, spine: f64, branch: f64, crag: f64, field: f64, bend: f64) -> f64 {
    // Two families of folded strata meet at an angle. The sharper of
    // their slopes cuts the horn near a summit, leaving long narrow
    // arêtes in between. The absolute values give a continuous height.
    let edge = (spine + 0.12 * fold).abs();
    let divide = 0.32 - edge;
    let joint = (fold - 0.27 * spine + 0.41 * branch).abs();
    let crest = 0.31 - joint;
    let horn = 0.34 - edge.max(0.55 * joint + 0.22 * edge);

    // A cross-cutting tributary breaches the ridge. Shorter rock ribs
    // and talus use the same bend as the channel below them. Keep the
    // existing metre-scale roughness to preserve walkable snow.
    let spur = (branch + 0.48 * spine + 0.20 * fold).abs();
    let gully = (0.24 - spur).max(0.);
    let rib = 0.24 - (field - 0.32 * fold + 0.24 * bend).abs();
    let talus = 0.30 - (bend + field * 0.62).abs();
    let peak = 350. * divide + 225. * crest + 545. * horn - 470. * gully
        + 1.23 * crag
        + 39. * rib
        + 8. * talus;
    // Compress extreme combinations without cutting flat summits.
    peak / (1. + 0.00072 * peak.abs())
}

#[cfg(test)]
mod tests {
    use super::super::super::{BODIES, nav, sample};

    #[test]
    fn alpine_ridges_break_the_snowfield_but_leave_its_ice_floor_clear() {
        for (lat, lon) in [(46.53, 10.04), (-43.63, 170.13), (28.02, 86.93)] {
            let n = nav::normal(lat, lon);
            let east = nav::east(n);
            let north = n.cross(east);
            let mut lo = f64::MAX;
            let mut hi = f64::MIN;
            for j in -19..=19 {
                for i in -19..=19 {
                    let offset = east * f64::from(i * 100) + north * f64::from(j * 100);
                    let probe = (n * BODIES[2].radius + offset).normalize();
                    let h = sample(2, probe).land;
                    lo = lo.min(h);
                    hi = hi.max(h);
                }
            }
            assert!(hi - lo > 400., "missing mountain relief at {lat}°, {lon}°");
        }
        let floor = nav::normal(28.032, 86.942);
        let ice = sample(2, floor);
        assert!(ice.ice > 0.44);
        assert!((6350. ..6390.).contains(&ice.land));
    }
}
