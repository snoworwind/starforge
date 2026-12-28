//! Erosion at the ocean boundary. The source grid has samples ~20 km apart.
//! Reconstruct coves in the signed field, before clipping the sea. All offsets
//! are in metres in the planet's fixed frame, including at the date line.
use super::{DEM, ease, lat_lon, noise};
use bevy::{math::DVec3, prelude::Vec3};

/// Each grid node's influence depends on whether any of its neighbours
/// reach the sea. Interpolate that influence, so neighbouring cells agree
/// at the boundary. Avoid inventing inland seas in low-lying plains.
fn exposure(n: DVec3) -> f64 {
    let (lat, lon) = lat_lon(n);
    let x = lon * 4. + 719.5;
    let z = 359.5 - lat * 4.;
    let mut depth = [[0_i16; 2]; 2];
    let mut summit = [[0_i16; 2]; 2];
    for j in 0..4 {
        let y = (z.floor() as i32 + j - 1).clamp(0, 719);
        for i in 0..4 {
            let a = (x.floor() as i32 + i - 1).rem_euclid(1440);
            let k = (y * 1440 + a) as usize * 2;
            let v = i16::from_le_bytes([DEM[2][k], DEM[2][k + 1]]);
            for r in (j == 3) as usize..=usize::from(j > 0) {
                for c in (i == 3) as usize..=usize::from(i > 0) {
                    depth[r][c] = depth[r][c].min(v);
                    summit[r][c] = summit[r][c].max(v);
                }
            }
        }
    }
    let node = |j: usize, i: usize| {
        (-f64::from(depth[j][i]) / 45.).min(1.) * (f64::from(summit[j][i]) / 250.).clamp(0.12, 1.)
    };
    let row = |j| node(j, 0) + (node(j, 1) - node(j, 0)) * ease(x - x.floor());
    (row(0) + (row(1) - row(0)) * ease(z - z.floor())) * ((1. - n.y.abs()) * 1e5).min(1.)
}

pub(super) fn level(n: DVec3, p: DVec3, h: f64, delta: f64) -> f64 {
    let base = h + delta * (h.abs() / 80.).min(1.);
    if h.abs() >= 460. {
        return base;
    }
    let weight = exposure(n) * ease(((460. - h.abs()) / 360.).min(1.));
    if weight <= 0. {
        return base;
    }
    // Warp the ridgelines at two scales so the same folds continue from
    // offshore skerries to the headlands. The shelf crosses z=0 freely.
    let p = p + DVec3::new(1900., 7100., 3700.);
    let bend = noise(p / 172.) * 53. + noise(p / 53.) * 12.;
    let q = p + DVec3::new(1., -0.46, 0.72) * bend;
    let shelf = h
        + 62. * noise(q / 455.)
        + 25. * noise(q / 168.)
        + 8. * noise(q / 56.)
        + 2.6 * noise(q / 16.)
        + 0.66 * noise(q / 4.5)
        + 0.11 * noise(q / 1.2);
    let spur = (0.4 - noise(q / 358.).abs()).max(0.);
    let strength = noise(q / 890.);
    let wall = ease(((shelf + 9.) / 32.).clamp(0., 1.));
    let cliff = shelf + wall * (16. + 85. * spur + 14. * strength);
    // The deeper seam of resistant bedrock outcrops on the landward
    // side. Narrow gullies run down the same fold as the offshore rock.
    let inland = ease(((h - 18.) / 105.).clamp(0., 1.));
    let ridge = 1. - noise(q / 642.).abs();
    let fold = (ridge * ridge * 265. + 55. * noise(q / 267.) + 77.) * inland;
    let fractured = (0.31 - noise(q / 64.).abs()) * 14.
        + (0.39 - noise((q + p) / 44.).abs()) * 4.4
        + 0.73 * noise(q / 7.);
    let outcrop = cliff + wall * (fold + fractured * (1. + inland));
    base + (outcrop - base) * weight
}

/// Intertidal stone, drying sand, low scrub and bare granite. Reflectance
/// values are relative to the mean of the neutral ground material.
pub(super) fn pigment(p: DVec3, land: f64) -> Vec3 {
    let dapple = noise(p / 12.) as f32;
    let field = noise(p / 88.) as f32 + 0.37 * dapple;
    let h = land as f32;
    let dune = Vec3::new(1.26, 0.97, 0.60).lerp(Vec3::new(0.82, 0.57, 0.34), 0.52 + 0.41 * dapple);
    let wrack = Vec3::new(0.27, 0.173, 0.095);
    let beach = wrack.lerp(dune, ((h + 0.13 * dapple) / 1.32).clamp(0., 1.));
    let grass = Vec3::new(0.046, 0.091, 0.027).lerp(
        Vec3::new(0.245, 0.237, 0.079),
        (field * 0.99 + 0.38).clamp(0., 1.),
    );
    let scrub = grass.lerp(
        Vec3::new(0.47, 0.34, 0.23),
        (field * 2. - 0.91).clamp(0., 1.),
    );
    beach.lerp(scrub, ((h - 2.8 - field * 2.6) / 4.4).clamp(0., 1.))
}

#[cfg(test)]
mod tests {
    use super::super::*;
    use bevy::mesh::VertexAttributeValues;

    #[test]
    fn the_zero_contour_of_the_dem_is_not_the_shoreline() {
        // Across the west of Corsica a full DEM cell covers an entire bay.
        // At the bilinear zero contour we should find both skerries and sea.
        let mut low = f64::INFINITY;
        let mut high = f64::NEG_INFINITY;
        for i in 0..96 {
            let lat = 42.275 + i as f64 / 640.;
            let mut a = 8.625;
            let mut b = 8.875;
            for _ in 0..32 {
                let x = (a + b) * 0.5;
                if elevation(2, nav::normal(lat, x)) < 0. {
                    a = x;
                } else {
                    b = x;
                }
            }
            let up = nav::normal(lat, a);
            assert!(elevation(2, up).abs() < 0.001);
            let (floor, signed) = surface(2, up);
            assert_eq!(floor, signed.max(0.));
            assert_eq!(
                is_water(Position {
                    up,
                    ..Position::anchor(2)
                }),
                signed <= 0.
            );
            low = low.min(signed);
            high = high.max(signed);
        }
        assert!(low < -2. && high > 2., "{low} to {high}");
    }

    #[test]
    fn coastal_trial_is_landable_and_generates_a_bounded_patch() {
        let pass = Passport::preview("coast", false);
        let pos = pass.log.ship;
        assert_eq!(sites::near(pos), Some(sites::CORSICA));
        assert!(pass.home.is_none() && pass.log.valid());
        assert!(pos.altitude - height(2, pos.up) >= 90.);
        let eva = Passport::preview("coast", true);
        assert_eq!(eva.log.mode, Mode::Walk);
        assert!(eva.log.valid() && !is_water(eva.log.eye()));
        let patch = generate(pos, Vec2::ZERO, None);
        let sea = patch.sea.unwrap();
        assert!(sea.count_vertices() < 60_000);
        assert!(sea.contains_attribute(Mesh::ATTRIBUTE_UV_1));
        let mut triangles = 0;
        for (index, (mesh, meadow)) in [
            (patch.ground, false),
            (sea, false),
            (patch.rocks.unwrap(), false),
            (patch.plants.unwrap(), true),
            (patch.foliage.unwrap(), false),
            (patch.understory.unwrap(), false),
        ]
        .into_iter()
        .enumerate()
        {
            triangles += mesh.indices().unwrap().len() / 3;
            match mesh.attribute(Mesh::ATTRIBUTE_COLOR) {
                Some(VertexAttributeValues::Float32x4(colors)) if !meadow => {
                    assert_eq!(colors.len(), mesh.count_vertices());
                    // The opaque ground's fourth component is the soil
                    // ramp, from saturated alluvium through dry sand.
                    // Pigment and the other meshes retain their original
                    // nonnegative colour and opacity requirements.
                    for rgba in colors {
                        assert!(rgba[..3].iter().all(|v| v.is_finite() && *v >= 0.));
                        if index == 0 {
                            assert!((-1. ..=2.).contains(&rgba[3]));
                        } else {
                            assert!(rgba[3].is_finite() && rgba[3] >= 0.);
                        }
                    }
                }
                Some(VertexAttributeValues::Unorm8x4(colors)) if meadow => {
                    assert_eq!(colors.len(), mesh.count_vertices());
                    assert!(colors.iter().any(|[r, g, b, _]| (*r | *g | *b) > 0));
                }
                _ => panic!("missing or incorrectly encoded colour"),
            }
            assert!(
                mesh.attribute(Mesh::ATTRIBUTE_POSITION)
                    .unwrap()
                    .as_float3()
                    .unwrap()
                    .iter()
                    .flatten()
                    .all(|v| v.is_finite())
            );
        }
        assert!(triangles < 600_000, "{triangles}");
    }
}
