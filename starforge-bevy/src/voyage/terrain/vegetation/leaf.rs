//! The lower atlas gutter holds a deciduous spray. Build a twig and
//! opposing pairs of leaflets once, before the shared mip chain is made.
use super::*;

// A single branch viewed along its length. Leave gutters between the
// scanned conifer shoot above and the twig at the left so nearby mips
// do not pick up opaque texels from either one.
pub(super) const BOUGH: [f32; 4] = [0.664, 0.398, 0.990, 0.782];
pub(super) const WHORL: [f32; 4] = [0.402, 0.813, 0.988, 0.986];
pub(super) const SPRIG: [f32; 4] = [0.178, 0.805, 0.382, 0.985];
pub(super) const MIRROR: [f32; 4] = [SPRIG[2], SPRIG[1], SPRIG[0], SPRIG[3]];

fn brush(
    texels: &mut [[u8; 4]],
    stride: usize,
    rect: [f32; 4],
) -> impl FnMut(Vec2, Vec2, f32, bool, f32) + '_ {
    let [left, top, right, bottom] = rect.map(|x| (stride as f32 * x) as usize);
    for y in top..bottom {
        // Retain the pigments under transparent pixels so filtering does
        // not darken the edges or bleed in unrelated needles and bark.
        texels[y * stride + left..y * stride + right].fill([76, 96, 52, 0]);
    }
    let size = Vec2::new((right - left) as f32, (bottom - top) as f32);
    move |a: Vec2, b: Vec2, width: f32, leaf: bool, light: f32| {
        let (a, b) = (a * size, b * size);
        let width = width * size.x;
        let [x0, y0] = (a.min(b) - width - 1.)
            .max(Vec2::ZERO)
            .to_array()
            .map(|c| c as usize);
        let [x1, y1] = (a.max(b) + width + 1.)
            .min(size)
            .to_array()
            .map(|c| c as usize);
        let edge = b - a;
        let length = edge.length();
        let dir = edge / length;
        for y in y0..y1 {
            for x in x0..x1 {
                let delta = Vec2::new(x as f32 + 0.5, y as f32 + 0.5) - a;
                let t = delta.dot(dir) / length;
                if !(0.0..=1.).contains(&t) {
                    continue;
                }
                let d = dir.perp_dot(delta);
                let (span, pigment) = if leaf {
                    let spine = (1. - d.abs() * 1.8).max(0.);
                    let fold = if d < 0. { 0.78 } else { 1.08 };
                    // Only the largest foreground leaves resolve side veins.
                    // A slight asymmetry in the halves gives the veins
                    // a different angle along each half of the leaf.
                    let (edge, veins) = if width > 3.5 {
                        let rib = (t * 6.1 - 0.21 * d.abs() + 0.13 * d.signum()).rem_euclid(1.);
                        let vein = (1. - (rib - 0.5).abs() * 4.4).max(0.);
                        (1. - 0.10 * vein, 0.14 * vein)
                    } else {
                        (1., 0.)
                    };
                    let light = light * (fold + 0.32 * spine + t * 0.16 + veins);
                    let pigment =
                        Vec3::new(83., 104., 60.) + Vec3::new(15., 5., -5.) * (light - 0.87);
                    (width * 4. * t * (1. - t) * edge, pigment * light)
                } else {
                    (width * (1. - 0.67 * t), Vec3::new(68., 58., 38.))
                };
                let coverage = ((span + 0.5 - d.abs()).clamp(0., 1.) * 255.) as u8;
                let pixel = &mut texels[(y + top) * stride + left + x];
                if coverage > 0 && coverage >= pixel[3] {
                    *pixel = [pigment.x as u8, pigment.y as u8, pigment.z as u8, coverage];
                }
            }
        }
    }
}

// Render a tangle of sprays into the shared atlas once. Older, shaded
// limbs sit underneath newer growth. The surviving holes between stems
// give the silhouette a branching edge even at lower mip levels.
pub(super) fn crown(texels: &mut [[u8; 4]], stride: usize) {
    let mut draw = brush(texels, stride, LEAVES);
    let mut rnd = fate(93253);
    let mid = Vec2::splat(0.5);
    for i in 0..70 {
        let axis = Vec2::from_angle(i as f32 * 2.39996 + 0.28 * rnd());
        let length = if i % 5 == 0 {
            0.14 + rnd() * 0.09
        } else {
            0.34 + rnd() * 0.13
        };
        let light = 0.63 + 0.43 * rnd() + i as f32 * 0.0022;
        let start = mid + axis * ((rnd() - 0.23) * 0.09) + axis.perp() * (rnd() - 0.5) * 0.17;
        let tip = mid + axis * length;
        draw(start, tip, 0.004, false, light);
        for j in 0..8 {
            let t = 0.15 + j as f32 * 0.107;
            let side = if j % 2 == 0 {
                axis.perp()
            } else {
                -axis.perp()
            };
            let a = start.lerp(tip, t);
            let branch =
                axis * (0.022 + 0.045 * rnd()) + side * (0.052 + 0.053 * rnd()) * (1. - t * t);
            draw(a, a + branch, 0.0026, false, light);
            let dir = branch.normalize();
            for k in 0..6 {
                let p = a + branch * (0.24 + 0.145 * k as f32);
                let d = if k % 2 == 0 { dir.perp() } else { -dir.perp() };
                let b = p + dir * (0.014 + 0.014 * rnd()) + d * (0.012 + 0.017 * rnd());
                draw(
                    p,
                    b,
                    0.005 + 0.005 * rnd(),
                    true,
                    light * (0.71 + 0.49 * rnd()),
                );
            }
        }
    }
}

// A whole radial crown is a poor texture for an individual bough. Its
// opaque centre closes every gap between neighbouring limbs. Instead,
// grow staggered shoots on both sides of one curved leader, reserving
// open space near the socket so some light reaches the forest floor.
fn bough(texels: &mut [[u8; 4]], stride: usize) {
    let mut draw = brush(texels, stride, BOUGH);
    let mut rnd = fate(83249);
    let spine = |t: f32| Vec2::new(0.5 + (t * 8.5).sin() * 0.023, 1. - 0.924 * t);
    for i in 0..12 {
        let t = i as f32 / 12.;
        draw(spine(t), spine(t + 1. / 12.), 0.009 - 0.006 * t, false, 1.);
    }
    for i in 0..22 {
        let flank = if i % 2 == 0 { 1. } else { -1. };
        let t = 0.035 + 0.036 * (i as f32 + 0.9 * rnd());
        let socket = spine(t);
        let side = flank * (0.29 + 0.12 * rnd()) * (1. - 1.25 * t * t);
        let end = socket + Vec2::new(side, -(0.16 + 0.22 * rnd()) * (1. - t));
        let axis = (end - socket).normalize();
        let elbow = socket.lerp(end, 0.43) + axis.perp() * (0.082 * rnd() - 0.041);
        draw(socket, elbow, 0.0045, false, 1.);
        draw(elbow, end, 0.003, false, 1.);
        // Recessed shoots remain darker and cooler than fresh tips.
        let light = 0.65 + 0.39 * rnd() + 0.16 * t;
        for j in 0..7 {
            let k = (0.51 + j as f32 + 0.46 * rnd()) / 7.;
            let fork = if k < 0.43 {
                socket.lerp(elbow, k / 0.43)
            } else {
                elbow.lerp(end, (k - 0.43) / 0.57)
            };
            let sign = if j % 2 == 0 { 1. } else { -1. };
            let dir = (axis + axis.perp() * sign * (0.68 + 1.1 * rnd())).normalize();
            let shoot = fork + dir * (0.054 + 0.074 * rnd()) * (1. - 0.36 * k);
            draw(fork, shoot, 0.002, false, 1.);
            for n in 0..5 {
                let bud = fork.lerp(shoot, 0.2 + n as f32 * 0.19);
                let turn = if n % 2 == 0 { dir.perp() } else { -dir.perp() };
                let vein = (dir + turn * (0.6 + 0.86 * rnd())).normalize();
                let tip = bud + vein * (0.032 + 0.045 * rnd());
                draw(bud, tip, 0.0018, false, 1.);
                for m in 0..6 {
                    let a = bud.lerp(tip, 0.15 + m as f32 * 0.17);
                    let s = if m % 2 == 0 { 1. } else { -1. };
                    let b = a
                        + vein * (0.010 + 0.012 * rnd())
                        + vein.perp() * s * (0.009 + 0.012 * rnd());
                    if b.min_element() > 0.012 && b.max_element() < 0.988 {
                        draw(
                            a,
                            b,
                            0.003 + 0.003 * rnd(),
                            true,
                            light * (0.81 + 0.44 * rnd() + 0.14 * k),
                        );
                    }
                }
            }
        }
    }
}

// The long lower strip can resolve much narrower sprays than the
// silhouette of the full conifer. The oldest shoots leave the stem at
// a wide angle. Shorter, brighter shoots follow the terminal leader.
fn whorl(texels: &mut [[u8; 4]], stride: usize) {
    let mut draw = brush(texels, stride, WHORL);
    let mut rnd = fate(49782);
    let spine = |t: f32| Vec2::new(0.975 * t, 0.50 + (t * 12.).sin() * 0.043);
    for i in 0..12 {
        let t = i as f32 / 12.;
        draw(spine(t), spine(t + 1. / 12.), 0.0054 - t * 0.004, false, 1.);
    }
    for i in 0..34 {
        let side = if i % 2 == 0 { 1. } else { -1. };
        let t = 0.025 + 0.026 * (i as f32 + rnd());
        let joint = spine(t);
        let f = (1. - t * t) * (0.74 + 0.36 * rnd());
        let tip = joint + Vec2::new(0.201 * f, side * 0.38 * f);
        draw(joint, tip, 0.0027, false, 1.);
        let light = 0.61 + 0.40 * rnd() + 0.18 * t;
        for j in 0..9 {
            let u = (j as f32 + 0.91) / 9.;
            let bud = joint.lerp(tip, u);
            let sign = if j % 2 == 0 { side } else { -side };
            let twig = bud
                + Vec2::new(0.083 + sign * 0.028, side * 0.072 - sign * 0.10)
                    * (0.65 + 0.52 * rnd())
                    * (1. - 0.64 * u);
            draw(bud, twig, 0.0013, false, 1.);
            for k in 0..11 {
                let a = bud.lerp(twig, k as f32 / 10.);
                let sign = if k % 2 == 0 { 1. } else { -1. };
                let b = a + Vec2::new(0.008 + 0.014 * rnd(), sign * (0.024 + 0.055 * rnd()));
                draw(
                    a,
                    b,
                    0.0009 + 0.0012 * rnd(),
                    true,
                    light * (0.74 + 0.45 * rnd() + 0.15 * u),
                );
            }
        }
    }
}

pub(super) fn paint(texels: &mut [[u8; 4]], stride: usize) {
    bough(texels, stride);
    whorl(texels, stride);
    let mut draw = brush(texels, stride, SPRIG);
    let mut rnd = fate(71853);
    let stem = Vec2::new(0.5, 1.);
    let tip = Vec2::new(0.49, 0.08);
    draw(stem, tip, 0.014, false, 1.);
    for row in 0..5 {
        for side in [-1., 1.] {
            let t = 0.095 + 0.148 * row as f32 + 0.042 * rnd();
            let node = stem.lerp(tip, t);
            let span = (0.38 + 0.034 * rnd()) * (1. - t * t);
            let end = node + Vec2::new(span * side, -0.15 - 0.09 * rnd());
            let axis = (end - node).normalize();
            draw(node, end, 0.0075, false, 1.);
            for i in 0..8 {
                let flank = if i % 2 == 0 { 1. } else { -1. };
                let a = node.lerp(end, 0.18 + i as f32 * 0.108);
                let b = a + axis * 0.082 + axis.perp() * flank * (0.061 + 0.054 * rnd());
                draw(a, b, 0.027 + 0.012 * rnd(), true, 0.66 + 0.49 * rnd());
            }
            draw(end, end + axis * 0.102, 0.031, true, 1.);
        }
    }
    draw(tip, Vec2::new(0.53, 0.006), 0.025, true, 1.1);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canopy_keeps_an_opaque_heart_and_a_broken_outline() {
        let stride = 1024;
        let mut pixels = vec![[0; 4]; stride * stride];
        crown(&mut pixels, stride);
        let [x0, y0, x1, y1] = LEAVES.map(|x| (x * stride as f32) as usize);
        let mut totals = [0u32; 3];
        let mut alpha = [0u32; 3];
        for y in y0..y1 {
            for x in x0..x1 {
                let u = 2. * (x - x0) as f32 / (x1 - x0) as f32 - 1.;
                let v = 2. * (y - y0) as f32 / (y1 - y0) as f32 - 1.;
                let r = u * u + v * v;
                let zone = if r < 0.25 {
                    0
                } else if r < 0.64 {
                    1
                } else {
                    2
                };
                totals[zone] += 255;
                alpha[zone] += pixels[y * stride + x][3] as u32;
            }
        }
        let [heart, shoulder, edge] = [0, 1, 2].map(|i| alpha[i] as f32 / totals[i] as f32);
        assert!(heart > 0.80);
        assert!((0.42..0.84).contains(&shoulder));
        assert!((0.03..0.21).contains(&edge));
    }

    #[test]
    fn sprays_have_open_silhouettes_and_stay_inside_their_atlas_windows() {
        let stride = 1024;
        let mut texels = vec![[0; 4]; stride * stride];
        paint(&mut texels, stride);
        let windows = [BOUGH, WHORL, SPRIG];
        let mut total = 0;
        for rect in windows {
            let [x0, y0, x1, y1] = rect.map(|x| (x * stride as f32) as usize);
            let mut solid = 0;
            for y in y0..y1 {
                solid += texels[y * stride + x0..y * stride + x1]
                    .iter()
                    .filter(|p| p[3] >= 80)
                    .count();
            }
            let coverage = solid as f32 / ((x1 - x0) * (y1 - y0)) as f32;
            assert!((0.24..0.56).contains(&coverage), "{coverage}");
            total += solid;
        }
        assert_eq!(total, texels.iter().filter(|p| p[3] >= 80).count());
        let [l, _, r, b] = SPRIG.map(|x| (x * stride as f32) as usize);
        assert!(texels[(b - 1) * stride + (l + r) / 2][3] >= 80);
    }
}
