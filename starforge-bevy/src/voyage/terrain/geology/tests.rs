use super::*;

#[test]
fn centred_lattice_preserves_signed_metre_offsets_and_half_cell_ties() {
    for i in [-20_000_000, -12345, -2, -1, 0, 1, 2, 12345, 20_000_000] {
        for d in [-0.50001, -0.5, -0.49, 0., 0.123, 0.5, 1.99] {
            let p = DVec3::new(f64::from(i) + d, d - f64::from(i), 0.5 * d);
            let (cell, delta) = lattice(p);
            assert_eq!(cell.as_dvec3() + delta, p);
            assert!(delta.abs().max_element() <= 0.5);
            let offset = DVec3::splat(1e-7);
            for field in [texture, detail] {
                assert!((field(p - offset) - field(p + offset)).abs() < 0.00001);
            }
        }
    }
}

#[test]
fn measured_nodes_and_gradients_survive_row_column_and_longitude_seams() {
    for body in 0..5 {
        for lat in [-89.875, -23.125, 0.125, 38.875, 89.875] {
            for lon in [-179.875, -5.125, 173.625, 179.875] {
                let n = nav::normal(lat, lon);
                let raw = elevation(body, n);
                assert!((raw - map::region(body, n).h).abs() < 1e-6);
                // Straddle both kinds of pixel edges away from a node.
                // A varying east-west weight on a north-south gradient
                // would otherwise leave a square cut across a crater.
                let eps = 1e-9;
                for (a, b) in [
                    (
                        nav::normal(lat - eps, lon + 0.08),
                        nav::normal(lat + eps, lon + 0.08),
                    ),
                    (
                        nav::normal(lat + 0.08, lon - eps),
                        nav::normal(lat + 0.08, lon + eps),
                    ),
                    (nav::normal(lat, 180. - eps), nav::normal(lat, -180. + eps)),
                ] {
                    let left = map::region(body, a);
                    let right = map::region(body, b);
                    assert!((left.h - right.h).abs() < 0.0001);
                    assert!((left.grade - right.grade).abs() < 1e-6);
                    assert!((sample(body, a).land - sample(body, b).land).abs() < 0.005);
                }
            }
        }
    }
}

#[test]
fn cache_navigation_and_walkers_agree_from_centimetres_to_kilometres() {
    for body in 0..5 {
        for index in 0..sites::count(body) {
            let p = sites::orbit(body, index);
            let site = Landing::at(p);
            for distance in [0., 0.15, 3., 46., 93., 145., 1730., 15320.] {
                for k in 0..13 {
                    let n = arc(p.frame(), p.radius(), distance, f64::from(k) * 2.39996);
                    let (signed, tint, warp) = survey(body, n);
                    let (clip, measured) = surface(body, n);
                    assert_eq!(signed, measured);
                    let (mut expected, mut offset) = pigment(body, n, signed);
                    if body == 2 {
                        let s = sample(2, n);
                        assert!((0.0..=1.).contains(&s.ice));
                        assert!((0.0..=1.).contains(&s.sand));
                        expected[3] = s.sand - s.ice;
                        offset = s.alluvium();
                        assert!((0. ..=1.60).contains(&offset.x));
                    }
                    assert_eq!((tint, warp), (expected, offset));
                    assert!(warp.is_finite() && tint[..3].iter().all(|v| v.is_finite() && *v > 0.));
                    assert_eq!(height(body, n), clip);
                    let ground = site.adjust(n, bed(body, signed));
                    let expected = if body == 2 { ground.max(0.) } else { ground };
                    assert_eq!(local_height(body, n, Some(site)), expected);
                    if distance <= 46. {
                        assert_eq!(ground, site.level);
                    }
                    if body == 2
                        && let Some((post, w)) =
                            earth::relief::lookup(n * p.radius(), &world::region(n))
                    {
                        // Compare against the local DEM where present. The
                        // global average can be 4 km below a summit here.
                        let outer = earth::sample::<false>(n, n * p.radius(), world::region(n));
                        assert!((signed - outer.land.lerp(post.land, w)).abs() < 1e-8);
                    } else if body == 2 {
                        assert!((signed - world::region(n).h).abs() < 240.);
                    } else {
                        assert!((signed - elevation(body, n)).abs() < 2300.);
                    }
                }
            }
        }
    }
}

#[test]
fn standing_waves_are_continuous_and_have_a_steeper_lee_face() {
    for i in -20..20 {
        let start = f64::from(i);
        assert!((drift(start - 1e-6) - drift(start + 1e-6)).abs() < 1e-8);
        let stoss = drift(start + 0.4) - drift(start + 0.3);
        let slip = drift(start + 0.8) - drift(start + 0.9);
        assert!(slip > 2. * stoss);
    }
}

#[test]
fn earth_deposits_follow_glacial_troughs_and_windward_crests() {
    // Follow a cross-section from the Himalayan ridge into its trough.
    let ridge = sample(2, nav::normal(27.988, 86.925));
    let ice = sample(2, nav::normal(28.032, 86.942));
    assert!(ridge.land - ice.land > 2200. && ridge.ice < 0.1 && ice.ice > 0.44);
    let sheet = sample(2, nav::normal(-84., 20.));
    assert!(sheet.land > 2000. && (0.2..0.5).contains(&sheet.ice));
    let margin = sample(2, nav::normal(69.4, -49.6));
    assert!(
        margin.ice > 0.43,
        "Greenland ice below the climatic snowline {}",
        margin.ice
    );
    for (lat, lon) in [
        (24.001349, 14.998031),
        (22.950899, 53.8),
        (-24.995953, 138.003473),
    ] {
        let sand = sample(2, nav::normal(lat, lon));
        assert!(sand.sand > 0.55 && sand.ice == 0.);
    }
    for (lat, lon) in [(48.3, 118.3), (42.36, 128.19), (42.375, 8.639), (-4., -62.)] {
        let n = nav::normal(lat, lon);
        let land = sample(2, n);
        assert!(land.land.is_finite() && land.land > 0.);
        assert_eq!((land.sand, land.ice), (0., 0.));
    }
}

#[test]
fn lowland_channels_keep_their_own_soil_and_avoid_glacier_outlets() {
    let bed = sample(2, nav::normal(-3.151, -62.159));
    let terrace = sample(2, nav::normal(-3.1, -62.1));
    assert!(bed.alluvium().x > 1.50 && terrace.alluvium().x < 0.20);
    assert!(bed.land > 0. && terrace.land - bed.land > 3.);
    assert_eq!(bed.land, 32.5);
    let patagonia = sample(2, nav::normal(-49.297, -73.092));
    assert!(patagonia.ice > 0.50);
    assert_eq!(patagonia.alluvium().x, 0.);
    assert!(patagonia.alluvium().y.is_finite());
}

#[test]
fn ice_and_sand_are_continuous_at_walking_scale() {
    for (lat, lon) in [(28.02, 86.93), (24., 15.), (-84., 20.)] {
        let n = nav::normal(lat, lon);
        let east = nav::east(n);
        let mut last: Option<Sample> = None;
        for i in -640..=640 {
            let direction = (n * BODIES[2].radius + east * f64::from(i)).normalize();
            let a = sample(2, direction);
            if let Some(prev) = last.as_ref() {
                assert!((prev.land - a.land).abs() < 2.);
                assert!((prev.ice - a.ice).abs() < 0.15);
                assert!((prev.sand - a.sand).abs() < 0.15);
            }
            last = Some(a);
        }
    }
}

#[test]
fn below_sea_level_salt_flats_are_not_open_ocean() {
    for (lat, lon) in [(36.236, -116.775), (42.667, 89.222), (29.5, 27.5)] {
        let n = nav::normal(lat, lon);
        assert!(world::region(n).h < 0., "{lat} {lon}");
        assert!(sample(2, n).land > 0., "{lat} {lon}");
    }
    for (lat, lon) in [(31.8, 27.5), (42.7, 50.8), (34., -121.)] {
        assert!(sample(2, nav::normal(lat, lon)).land < 0.);
    }
}
