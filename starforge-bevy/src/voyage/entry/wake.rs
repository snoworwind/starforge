//! Advected shear filaments behind the detached flow. Distribute seeds
//! by perimeter on the actual support polygon: equal normal angles would
//! pile the filaments on the hard corners of the hull.
use super::*;
const STREAMS: usize = 88;
const SEGMENTS: usize = 18;
const STRIDE: usize = (SEGMENTS + 1) * 2;
pub(super) const SIZE: usize = STREAMS * STRIDE;

pub(super) fn indices(indices: &mut Vec<u16>) {
    const { assert!(TOTAL + SIZE <= u16::MAX as usize) };
    for i in 0..STREAMS {
        for j in 0..SEGMENTS {
            let a = (TOTAL + i * STRIDE + j * 2) as u16;
            indices.extend([a, a + 1, a + 2, a + 2, a + 1, a + 3]);
        }
    }
}

pub(super) fn fill(
    state: &Shock,
    t: f32,
    positions: &mut [[f32; 3]],
    normals: &mut [[f32; 3]],
    colors: &mut [[f32; 4]],
) {
    const RIM_ROW: usize = 16;
    let down = -state.forward;
    let rim = |i: usize| i * PROFILE.len() + RIM_ROW;
    let offsets = {
        let mut lengths = [0.; COLUMNS + 1];
        for i in 0..COLUMNS {
            let edge =
                Vec3::from_array(positions[rim(i + 1)]) - Vec3::from_array(positions[rim(i)]);
            lengths[i + 1] = lengths[i] + edge.reject_from_normalized(down).length();
        }
        lengths
    };
    let mut k = 0;
    for i in 0..STREAMS {
        let random = |salt: u32| {
            let mut h = (i as u32 + salt).wrapping_mul(0x9e3779b9);
            h = (h ^ (h >> 16)).wrapping_mul(0x85ebca6b);
            ((h ^ (h >> 13)) & 65535) as f32 / 65535.
        };
        let seed = random(31);
        let dist = offsets[COLUMNS] * (i as f32 + 0.12 + 0.76 * seed) / STREAMS as f32;
        while k < COLUMNS - 1 && offsets[k + 1] < dist {
            k += 1;
        }
        let f = (dist - offsets[k]) / (offsets[k + 1] - offsets[k]).max(1e-6);
        let lerp = |data: &[[f32; 3]]| {
            Vec3::from_array(data[rim(k)]).lerp(Vec3::from_array(data[rim(k + 1)]), f)
        };
        let edge = lerp(positions);
        let n = lerp(normals).normalize();
        let tangent = down.cross(n).normalize();
        let phase = std::f32::consts::TAU * seed;
        let reach = (19. + 43. * state.heat + 14. * state.excitation) * (0.65 + 0.69 * random(77));
        let spread = 0.053 + 0.118 * random(36);
        let width = 0.52 + 1.16 * random(101);
        let strength = 0.33 + 0.67 * random(116);
        for j in 0..=SEGMENTS {
            let u = j as f32 / SEGMENTS as f32;
            let length = u * reach;
            // Slightly different shedding frequencies and opening angles
            // keep neighbouring streamlines from locking into a fan.
            let curl = (phase + 11. * u - 4.2 * t).sin() + 0.37 * (phase + 26. * u - 8.4 * t).cos();
            let swirl = (phase + 7. * u - 3.1 * t).cos();
            let offset = length * (0.47 + 0.53 * u) * spread;
            let centre = edge
                + length * down
                + n * offset
                + length * u * state.bend
                + u * (tangent * (1.47 * swirl + 0.46 * curl) + n * (0.64 * curl));
            let cross = tangent + 0.36 * swirl * n;
            for side in 0..2 {
                let id = TOTAL + i * STRIDE + j * 2 + side;
                let signed = side as f32 * 2. - 1.;
                positions[id] = (centre + cross * (signed * width * (0.5 + u))).to_array();
                normals[id] = n.to_array();
                colors[id] = [signed, u, seed, 2. + strength];
            }
        }
    }
}

#[test]
fn filaments_follow_wind_without_overlap_at_the_mesh_seam() {
    let mut ids = shock_indices();
    let start = ids.len();
    indices(&mut ids);
    assert_eq!(ids.len() - start, STREAMS * SEGMENTS * 6);
    assert!(
        ids[start..]
            .iter()
            .all(|&n| (TOTAL..TOTAL + SIZE).contains(&(n as usize)))
    );
    for (variant, forward) in [Vec3::NEG_Z, Vec3::Y, Vec3::ONE.normalize(), Vec3::X]
        .into_iter()
        .enumerate()
    {
        let state = Shock {
            heat: 0.79,
            forward,
            cross: forward.any_orthonormal_vector(),
            excitation: 0.85,
            ..default()
        };
        let mut p = vec![[0.; 3]; TOTAL + SIZE];
        let mut n = p.clone();
        let mut c = vec![[0.; 4]; TOTAL + SIZE];
        super::fill(
            &Envelope::new(variant),
            &state,
            forward.cross(state.cross),
            0.,
            &mut p,
            &mut n,
            &mut c,
        );
        fill(&state, 0., &mut p, &mut n, &mut c);
        for ribbon in p[TOTAL..].as_chunks::<STRIDE>().0 {
            let axis = |row: usize| Vec3::from_array(ribbon[row]).dot(-forward);
            for row in 2..STRIDE {
                assert!(axis(row) > axis(row - 2));
            }
        }
        let initial = p.clone();
        fill(&state, std::f32::consts::TAU * 10., &mut p, &mut n, &mut c);
        assert!(
            initial
                .iter()
                .zip(p)
                .all(|(a, b)| Vec3::from_array(*a).distance(Vec3::from_array(b)) < 0.001)
        );
    }
}
