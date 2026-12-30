//! Bake crowns, woody sprays and terminal leaves into the shared atlas.
//! The colour pass and shadow caster use the same filtered silhouettes.
use super::*;

// A single branch viewed along its length. Leave gutters between the
// scanned conifer shoot above and the twig at the left so nearby mips
// do not pick up opaque texels from either one.
pub(super) const BOUGH: [f32; 4] = [0.664, 0.398, 0.990, 0.782];
pub(super) const WHORL: [f32; 4] = [0.402, 0.813, 0.802, 0.986];
pub(super) const LAUREL: [f32; 4] = [0.824, 0.813, 0.988, 0.986];
// Unused strip between the wrapped bark gutter and the scanned fir twig.
pub(super) const FERN: [f32; 4] = [0.155, 0.398, 0.286, 0.782];
// Lower-left window sits below the opaque bark and its 16-pixel
// wrap gutter. Leave room on all sides for trilinear sampling.
pub(super) const OAK: [f32; 4] = [0.012, 0.818, 0.159, 0.987];
pub(super) const SPRIG: [f32; 4] = [0.178, 0.805, 0.382, 0.985];
pub(super) const MIRROR: [f32; 4] = [SPRIG[2], SPRIG[1], SPRIG[0], SPRIG[3]];

// Centre each folded shoot on opaque wood inside the atlas. The
// texture bounds themselves are transparent to protect neighbouring
// cutouts. Shrub leaders retain their knee UVs above this inset.
pub(super) fn socket_v(top: f32, bottom: f32) -> f32 {
    top.lerp(bottom, 0.966)
}

// The central fan joins the curved leader just behind the shoulders.
// Both windows use [across, tip-to-heel] even though WHORL is rotated.
pub(super) fn neck(needle: bool) -> [f32; 2] {
    [if needle { 0.518 } else { 0.478 }, 0.455]
}

// The terminal fans on either side must land on covered texels too.
pub(super) fn shoulders(needle: bool) -> [[f32; 2]; 2] {
    if needle {
        [[0.28, 0.375], [0.76, 0.30]]
    } else {
        [[0.25, 0.34], [0.705, 0.305]]
    }
}

const EDGE: [u8; 4] = [76, 96, 52, 0];
// For a stem exactly between two rows the coverage on either row
// equals its radius. Keep that just above the 80/255 alpha cutoff.
const HAIRLINE: f32 = 0.32;

// Calibrate the pigment of partly covered texels before the coverage
// threshold is adjusted. Otherwise empty atlas pixels can discolour a
// whole shoot at a distance. Keep straight alpha for Bevy's mask pass,
// using the same squared colour approximation as planets::mips.
pub(super) fn filter_edges(mut pixels: &mut [[u8; 4]], mut width: usize) {
    // The sampler stops at mip six.
    for _ in 0..6 {
        if width <= 1 {
            break;
        }
        let (src, rest) = pixels.split_at_mut(width * width);
        let half = width / 2;
        for (rows, row) in src.chunks_exact(2 * width).zip(rest.chunks_exact_mut(half)) {
            let (top, bottom) = rows.split_at(width);
            for (x, parent) in row.iter_mut().enumerate() {
                if matches!(parent[3], 0 | 255) {
                    continue;
                }
                let i = x * 2;
                let children = [top[i], top[i + 1], bottom[i], bottom[i + 1]];
                blend_pigment(parent, children);
            }
        }
        pixels = rest;
        width = half;
    }
}

fn blend_pigment(pixel: &mut [u8; 4], neighbours: [[u8; 4]; 4]) -> bool {
    let weights = neighbours.map(|p| u32::from(p[3]));
    let sum = weights.iter().sum::<u32>() as f32;
    if sum == 0. {
        return false;
    }
    for (c, out) in pixel[..3].iter_mut().enumerate() {
        let mut light = 0u32;
        for j in 0..4 {
            light += weights[j] * u32::from(neighbours[j][c]).pow(2);
        }
        *out = (light as f32 / sum).sqrt().round() as u8;
    }
    true
}

// The scanned sheet contains unrelated, opaque branches immediately
// outside most of the cutouts. Without a transparent rim a bilinear tap
// can draw the entire edge of the card in both colour and shadow.
pub(super) fn gutter(texels: &mut [[u8; 4]], stride: usize, rect: [f32; 4]) {
    let [l, t, r, b] = rect.map(|x| (stride as f32 * x) as usize);
    // The evergreen and broadleaf cores share a three-pixel gap.
    let lo = l.saturating_sub(if rect == NEEDLES { 3 } else { 6 });
    let hi = (r + if rect == LEAVES { 3 } else { 6 }).min(stride);
    for y in t.saturating_sub(6)..(b + 6).min(stride) {
        let row = &mut texels[y * stride..(y + 1) * stride];
        if (t..b).contains(&y) {
            row[lo..l].fill(EDGE);
            row[r..hi].fill(EDGE);
        } else {
            row[lo..hi].fill(EDGE);
        }
    }
}

// Broad leaves are only 10–26 texels across. Use the same phase for
// the relief, veins and outline, so a lateral rib ends in its own lobe.
// Keep the shape parameters fixed for the whole leaf, independently
// of the shoot RNG that places the next twig.
#[derive(Clone, Copy)]
enum Margin {
    Lobed,
    Entire,
    Toothed,
}

struct Lamina {
    margin: Margin,
    base: Vec3,
    bow: f32,
    twist: f32,
    pairs: f32,
    stagger: f32,
    spacing: f32,
    age: f32,
}

impl Lamina {
    fn new(rect: [f32; 4], a: Vec2, length: f32, light: f32) -> Self {
        let seed = hash(IVec3::new(a.x as i32, a.y as i32, length as i32));
        let unit = |i: u32| ((seed >> i) & 255) as f32 / 255.;
        let age = unit(0);
        let fresh = smooth((light - 0.79) * 1.8 + 0.34 - 0.78 * age);
        let (margin, count, old, young) = if rect == OAK {
            (
                Margin::Lobed,
                3.9,
                Vec3::new(84., 99., 50.),
                Vec3::new(100., 123., 60.),
            )
        } else if rect == LAUREL {
            (
                Margin::Entire,
                5.9,
                Vec3::new(54., 94., 60.),
                Vec3::new(77., 118., 62.),
            )
        } else {
            (
                Margin::Toothed,
                4.3,
                Vec3::new(72., 97., 60.),
                Vec3::new(99., 121., 55.),
            )
        };
        let pairs = count + unit(8) - 0.5;
        let mut base = old.lerp(young, fresh);
        if matches!(margin, Margin::Entire) {
            // The newest flush on the evergreen has a bronze cuticle.
            base = base.lerp(Vec3::new(123., 125., 63.), smooth((light - 1.03) * 4.6));
        }
        Self {
            margin,
            base,
            bow: 0.36 * (unit(16) - 0.5),
            twist: unit(24) * 2. - 1.,
            pairs,
            stagger: 0.10 + 0.11 * unit(16),
            spacing: length / pairs,
            age,
        }
    }

    fn sample(&self, t: f32, d: f32, width: f32, light: f32, cell: IVec3) -> (f32, Vec3) {
        let belly = 4. * t * (1. - t);
        let across = d - width * belly * (self.bow + self.twist * (t - 0.5) * 0.21);
        let sign = across.signum();
        let skew = 1. + 0.09 * sign * self.twist;
        let phase = self.pairs * (t + belly * self.twist * 0.029) + sign * self.stagger;
        let lobe = 1. - 4. * (phase - phase.round()).powi(2);
        // Rounded oak lobes, a swept acuminate tip on the evergreen,
        // and two unequal teeth per secondary vein on the small sprig.
        let (profile, outline, sweep) = match self.margin {
            Margin::Lobed => (belly.sqrt() * (0.78 + 0.43 * t), 0.46 + 0.54 * lobe, 0.39),
            Margin::Entire => (
                belly.sqrt() * (1.06 - 0.12 * t - 0.43 * t.powi(4)),
                1.,
                0.86,
            ),
            Margin::Toothed => {
                let tooth = (phase * 2.).rem_euclid(1.);
                (belly, 0.84 + 0.19 * tooth + 0.05 * lobe, 0.59)
            }
        };
        let radius = width * profile * skew;
        let distance = radius * outline - across.abs();
        if distance <= -0.5 {
            return (distance, Vec3::ZERO);
        }

        // Sweep the ribs forward from the midrib. Measure the width
        // in texels so foreshortened blades do not turn into stripes.
        let side = (across.abs() / radius.max(0.5)).min(1.);
        let rib = phase + sweep * (1. - side).powi(2);
        let offset = (rib - rib.round()).abs() * self.spacing;
        let lateral = (1. - smooth(offset / 1.28)) * (1. - 0.68 * side);
        // A broad blade carries a thicker central vein towards the
        // petiole. A one-texel floor keeps thin tips from breaking up.
        let thickness = (0.81 + 0.076 * width - 0.54 * t).max(1.);
        let midrib = 1. - smooth(across.abs() / thickness);
        let relief = (midrib * (1. - 0.49 * t)).max(lateral * 0.67);
        let edge = 1. - smooth(distance / 1.36);
        let grain = (hash(cell) >> 24) as f32 / 255. - 0.5;
        let fold = across.clamp(-1., 1.) * (0.20 + 0.095 * self.twist);
        let shade = 0.94 + 0.16 * t + fold * (1. - 0.48 * side) - 0.12 * side * side + 0.10 * grain;
        let pigment = self.base * shade + Vec3::new(66., 61., 28.) * relief;
        let dry = smooth((self.age + 0.47 * t + 0.25 * grain - 1.14) * 4.);
        let margin = Vec3::new(133., 152., 77.).lerp(Vec3::new(170., 95., 39.), dry);
        (
            distance,
            pigment.lerp(margin, edge * (0.20 + 0.42 * dry)) * light,
        )
    }
}

enum Stroke {
    Blade,
    Twig,
    Leader,
}
use Stroke::{Blade, Leader, Twig};

fn brush(
    texels: &mut [[u8; 4]],
    stride: usize,
    rect: [f32; 4],
) -> impl FnMut(Vec2, Vec2, f32, Stroke, f32) + '_ {
    gutter(texels, stride, rect);
    let [left, top, right, bottom] = rect.map(|x| (stride as f32 * x) as usize);
    for y in top..bottom {
        // Retain the pigments under transparent pixels so filtering does
        // not darken the edges or bleed in unrelated needles and bark.
        texels[y * stride + left..y * stride + right].fill(EDGE);
    }
    let base = if rect == WHORL {
        Vec3::new(74., 99., 63.)
    } else if rect == FERN {
        Vec3::new(75., 107., 54.)
    } else {
        Vec3::new(83., 104., 60.)
    };
    let size = Vec2::new((right - left) as f32, (bottom - top) as f32);
    move |a: Vec2, b: Vec2, width: f32, stroke: Stroke, light: f32| {
        let leaf = matches!(stroke, Blade);
        let (a, b) = (a * size, b * size);
        let width = width * size.x * if rect == WHORL { 1.19 } else { 1. };
        // Round the joints of segmented leaders and the ends of
        // fine twigs thinner than a texel at their midpoint.
        let round_caps = matches!(stroke, Leader) || (matches!(stroke, Twig) && width < 0.75);
        let edge = b - a;
        let length = edge.length();
        let dir = edge / length;
        let blade = (leaf && (rect == OAK || rect == LAUREL || rect == SPRIG))
            .then(|| Lamina::new(rect, a, length, light));
        // Include the sweep and asymmetric shoulder of broad leaves.
        let pad = if blade.is_some() { 1.38 * width } else { width } + 1.;
        let [x0, y0] = (a.min(b) - pad)
            .max(Vec2::ZERO)
            .to_array()
            .map(|c| c as usize);
        let [x1, y1] = (a.max(b) + pad).min(size).to_array().map(|c| c as usize);
        for y in y0..y1 {
            for x in x0..x1 {
                let delta = Vec2::new(x as f32 + 0.5, y as f32 + 0.5) - a;
                // Most texels in a diagonal twig's bounding box are
                // outside its width, including beyond the end caps.
                let lateral = dir.perp_dot(delta);
                if lateral.abs() >= pad - 0.5 {
                    continue;
                }
                let t = delta.dot(dir) / length;
                let d = if (0.0..=1.).contains(&t) {
                    lateral
                } else if round_caps {
                    (delta - edge * t.clamp(0., 1.)).length()
                } else {
                    continue;
                };
                let (distance, pigment) = if let Some(blade) = &blade {
                    blade.sample(t, d, width, light, IVec3::new(x as i32, y as i32, 734))
                } else if leaf {
                    // A fine blade can resolve a fold and a pale spine,
                    // but has no room for individual secondary veins.
                    let spine = (1. - d.abs() * 1.8).max(0.);
                    let fold = if d < 0. { 0.78 } else { 1.08 };
                    let margin = smooth(d.abs() / width.max(0.1) * 2.1 - 0.86);
                    let fleck = if width > 2. {
                        let cell = IVec3::new(x as i32, y as i32, 734);
                        (hash(cell) >> 24) as f32 / 255. - 0.5
                    } else {
                        0.
                    };
                    let light =
                        light * (fold + 0.32 * spine + t * 0.16 + 0.09 * margin + 0.12 * fleck);
                    let pigment = base + Vec3::new(15., 5., -5.) * (light - 0.87);
                    // Keep the hairline axis attached until its final
                    // texel, even if it passes between two samples.
                    let axis = HAIRLINE * ((1. - t) * length).min(1.);
                    let span = (width * 4. * t * (1. - t)).max(axis);
                    (span - d.abs(), pigment * light)
                } else {
                    // A leader continues into the next segment. Only its
                    // terminal twigs taper rapidly into the next bud.
                    let taper = if matches!(stroke, Leader) { 0.08 } else { 0.67 };
                    let radius = (width * (1. - taper * t.clamp(0., 1.))).max(HAIRLINE);
                    let side = (d / radius).clamp(-1., 1.);
                    let light = 1.17 - 0.39 * side * side + 0.17 * side;
                    // On short leaders retain the bark collar where
                    // the next segment emerges. Young tips lose the
                    // reddish outer bark and expose the green cambium.
                    let young = 1. - smooth((radius - 0.45) / 1.45);
                    let collar = if matches!(stroke, Leader) {
                        1. - smooth((t.abs() * length - 0.27) / 1.08)
                    } else {
                        0.
                    };
                    let bark = Vec3::new(72., 59., 39.).lerp(Vec3::new(79., 78., 47.), young);
                    (radius - d.abs(), bark * light * (1. + 0.19 * collar))
                };
                let coverage = ((distance + 0.5).clamp(0., 1.) * 255.) as u8;
                if coverage == 0 {
                    continue;
                }
                let pixel = &mut texels[(y + top) * stride + left + x];
                if blade.is_some() && coverage < 255 && pixel[3] > 0 {
                    overlay(pixel, pigment, coverage);
                } else if coverage >= pixel[3] {
                    *pixel = [pigment.x as u8, pigment.y as u8, pigment.z as u8, coverage];
                }
            }
        }
    }
}

// A partially covered foreground leaf shades the older blade or twig
// beneath it. Composite in the same light space used by filter_edges.
fn overlay(pixel: &mut [u8; 4], pigment: Vec3, coverage: u8) {
    let front = f32::from(coverage);
    let back = f32::from(pixel[3]) * (1. - front / 255.);
    let weight = front / (front + back);
    for (out, src) in pixel[..3].iter_mut().zip(pigment.to_array()) {
        let old = f32::from(*out).powi(2);
        *out = old.lerp(src * src, weight).sqrt().round() as u8;
    }
    pixel[3] = (front + back).round() as u8;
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
        draw(start, tip, 0.004, Twig, light);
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
            draw(a, a + branch, 0.0026, Twig, light);
            let dir = branch.normalize();
            for k in 0..6 {
                let p = a + branch * (0.24 + 0.145 * k as f32);
                let d = if k % 2 == 0 { dir.perp() } else { -dir.perp() };
                let b = p + dir * (0.014 + 0.014 * rnd()) + d * (0.012 + 0.017 * rnd());
                draw(
                    p,
                    b,
                    0.005 + 0.005 * rnd(),
                    Blade,
                    light * (0.71 + 0.49 * rnd()),
                );
            }
        }
    }
}

// Filter the source in approximately linear light, weighting each
// tap by its own opacity. A bright studio background or the dark gaps
// between needles must not contaminate the silhouette after rotation.
// Store straight colour and exactly the same filtered alpha as before.
fn needle_sample(scan: &[[u8; 4]], u: f32, v: f32) -> Vec4 {
    let k = v as usize * 56 + u as usize;
    let sample = |i: usize| {
        let rgba = Vec4::from_array(scan[i].map(f32::from));
        let rgb = rgba.truncate();
        (rgb * rgb * rgba.w).extend(rgba.w)
    };
    let row = |i| sample(i).lerp(sample(i + 1), u.fract());
    let p = row(k).lerp(row(k + 56), v.fract());
    let linear = p.truncate() / p.w.max(0.0001);
    Vec3::new(linear.x.sqrt(), linear.y.sqrt(), linear.z.sqrt()).extend(p.w)
}

// A photographed shoot occupies only a handspan. On a mature spruce
// the folded fan is several metres long. Use the clean terminal leader
// from the source photograph repeatedly along a branched, curved axis,
// preserving individual needle colour and spacing at walking distance.
pub(super) fn fir(texels: &mut [[u8; 4]], stride: usize) {
    // The upper 178 rows of this leader are free of crossing limbs.
    // Straighten its slight lean before turning it towards each bud.
    let mut scan = Vec::with_capacity(56 * 178);
    for y in 0..178 {
        let x = (39 + y) * stride + 828 - (y * 18 + 89) / 178;
        scan.extend_from_slice(&texels[x..x + 56]);
    }
    for rect in [TWIG, SHOOT] {
        let long = rect == TWIG;
        let mut rng = fate(if long { 12783 } else { 10978 });
        let spine = |t: f32| Vec2::new(0.5 + 0.032 * (t * 7.).sin() * t, 1. - 0.745 * t);
        let mut draw = brush(texels, stride, rect);
        let mut buds = Vec::with_capacity(64);
        for i in 0..10 {
            let t = i as f32 * 0.1;
            draw(spine(t), spine(t + 0.1), 0.011 - 0.007 * t, Leader, 1.);
        }
        for i in 0..if long { 14 } else { 10 } {
            let sign = if i % 2 == 0 { 1. } else { -1. };
            let t = (i as f32 + 0.85 + 0.57 * rng()) / if long { 15. } else { 11. };
            let base = spine(t);
            let width = (0.31 + 0.11 * rng()) * (1. - 0.70 * t * t);
            let tip = base + Vec2::new(sign * width, -(0.13 + 0.22 * rng()) * (1. - 0.56 * t));
            let axis = tip - base;
            let fork = base + axis * 0.58;
            draw(base, fork, 0.006, Twig, 1.);
            let sun = 0.75 + 0.19 * t + 0.22 * rng();
            for j in 0..4 {
                let point = base.lerp(fork, 0.12 + 0.23 * j as f32);
                let side = if j % 2 == 0 { -sign } else { sign };
                let dir = (axis + axis.perp() * side * (0.54 + 0.69 * rng())).normalize();
                let len = (0.17 + 0.084 * rng()) * (1. - 0.28 * t);
                let end = point + dir * len;
                if end.y > 0.046 && end.y < 0.934 {
                    buds.push((point, end, sun * (0.86 + 0.26 * rng())));
                }
            }
            buds.push((base.lerp(fork, 0.84), tip, sun * 1.11));
        }
        buds.push((spine(0.93), Vec2::new(0.51, 0.021), 1.18));
        drop(draw);

        let [l, t, r, b] = rect.map(|q| (q * stride as f32) as usize);
        let size = Vec2::new((r - l) as f32, (b - t) as f32);
        for (base, tip, light) in buds {
            let a = base * size;
            let z = tip * size;
            let axis = z - a;
            let scale = 177. / axis.length_squared();
            let lateral = axis.perp() * scale * if rng() < 0.5 { 1. } else { -1. };
            let pad = axis.perp().abs() * (28. / 177.) + 1.;
            let lo = (a.min(z) - pad).max(Vec2::ZERO).as_uvec2();
            let hi = (a.max(z) + pad).min(size).as_uvec2();
            for y in lo.y..hi.y {
                for x in lo.x..hi.x {
                    let delta = Vec2::new(x as f32 + 0.5, y as f32 + 0.5) - a;
                    let u = 27.5 + lateral.dot(delta);
                    let v = 177. - axis.dot(delta) * scale;
                    if !(0.0..55.).contains(&u) || !(0.0..177.).contains(&v) {
                        continue;
                    }
                    let p = needle_sample(&scan, u, v);
                    let out = &mut texels[(t + y as usize) * stride + l + x as usize];
                    if p.w > 0. && p.w >= f32::from(out[3]) {
                        // Warm new growth is strongest on the distal
                        // third. Keep the sheltered heel cooler.
                        let flush = smooth((73. - v) / 65.) * smooth((light - 0.83) * 3.6);
                        let tint =
                            Vec3::new(0.96, 0.99, 1.03).lerp(Vec3::new(1.16, 1.07, 0.90), flush);
                        *out = (p.truncate() * light * tint)
                            .extend(p.w)
                            .to_array()
                            .map(|v| v as u8);
                    }
                }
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
    draw(spine(0.), spine(0.014), 0.015, Leader, 1.);
    for i in 0..12 {
        let t = i as f32 / 12.;
        draw(spine(t), spine(t + 1. / 12.), 0.009 - 0.006 * t, Leader, 1.);
    }
    for i in 0..22 {
        let flank = if i % 2 == 0 { 1. } else { -1. };
        let t = 0.035 + 0.036 * (i as f32 + 0.9 * rnd());
        let socket = spine(t);
        let side = flank * (0.29 + 0.12 * rnd()) * (1. - 1.25 * t * t);
        let end = socket + Vec2::new(side, -(0.16 + 0.22 * rnd()) * (1. - t));
        let axis = (end - socket).normalize();
        let elbow = socket.lerp(end, 0.43) + axis.perp() * (0.082 * rnd() - 0.041);
        draw(socket, elbow, 0.0045, Twig, 1.);
        draw(elbow, end, 0.003, Twig, 1.);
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
            draw(fork, shoot, 0.002, Twig, 1.);
            for n in 0..5 {
                let bud = fork.lerp(shoot, 0.2 + n as f32 * 0.19);
                let turn = if n % 2 == 0 { dir.perp() } else { -dir.perp() };
                let vein = (dir + turn * (0.6 + 0.86 * rnd())).normalize();
                let tip = bud + vein * (0.032 + 0.045 * rnd());
                draw(bud, tip, 0.0018, Twig, 1.);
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
                            Blade,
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
    draw(spine(0.), spine(0.014), 0.010, Leader, 1.);
    for i in 0..12 {
        let t = i as f32 / 12.;
        draw(
            spine(t),
            spine(t + 1. / 12.),
            0.0054 - t * 0.004,
            Leader,
            1.,
        );
    }
    for i in 0..34 {
        let side = if i % 2 == 0 { 1. } else { -1. };
        let t = 0.025 + 0.026 * (i as f32 + rnd());
        let joint = spine(t);
        let f = (1. - t * t) * (0.74 + 0.36 * rnd());
        let tip = joint + Vec2::new(0.201 * f, side * 0.38 * f);
        draw(joint, tip, 0.0027, Twig, 1.);
        let light = 0.61 + 0.40 * rnd() + 0.18 * t;
        for j in 0..9 {
            let u = (j as f32 + 0.91) / 9.;
            let bud = joint.lerp(tip, u);
            let sign = if j % 2 == 0 { side } else { -side };
            let twig = bud
                + Vec2::new(0.083 + sign * 0.028, side * 0.072 - sign * 0.10)
                    * (0.65 + 0.52 * rnd())
                    * (1. - 0.64 * u);
            draw(bud, twig, 0.0013, Twig, 1.);
            for k in 0..11 {
                let a = bud.lerp(twig, k as f32 / 10.);
                let sign = if k % 2 == 0 { 1. } else { -1. };
                let b = a + Vec2::new(0.008 + 0.014 * rnd(), sign * (0.024 + 0.055 * rnd()));
                draw(
                    a,
                    b,
                    0.0009 + 0.0012 * rnd(),
                    Blade,
                    light * (0.74 + 0.45 * rnd() + 0.15 * u),
                );
            }
        }
    }
}

// A twice-divided woodland frond. The pinnae alternate along a bowed
// rachis, longest at the shoulder. Each carries tapered, forward-pointing
// pairs of pinnules and a spear-shaped terminal leaflet.
fn fern(texels: &mut [[u8; 4]], stride: usize) {
    let mut draw = brush(texels, stride, FERN);
    let mut rnd = fate(12857);
    let spine = |t: f32| Vec2::new(0.5 + 0.027 * (t * 5.7).sin(), 1. - 0.973 * t);
    for i in 0..12 {
        let t = i as f32 / 12.;
        // Widen the foot by a quarter texel. Its fine tip retains
        // the same width, but the socket survives the third mip.
        draw(spine(t), spine(t + 1. / 12.), 0.020 - 0.013 * t, Leader, 1.);
    }
    for i in 0..30 {
        let side = if i % 2 == 0 { 1. } else { -1. };
        let t = (i as f32 + 0.34 * rnd()) / 30.;
        let a = spine(0.115 + t * 0.82);
        let span = (1. - t * t) * (0.62 + 0.41 * smooth(t * 4.8));
        let b = a + Vec2::new(side * (0.37 + 0.038 * rnd()) * span, -0.043 - 0.052 * t);
        let light = 0.73 + 0.27 * t + 0.19 * rnd();
        draw(a, b, 0.020, Blade, light);
        for j in 0..10 {
            let sign = if j % 2 == 0 { -1. } else { 1. };
            let u = 0.079 + 0.083 * j as f32;
            let node = a.lerp(b, u);
            let scale = (0.61 + 0.41 * span) * (1. - 0.34 * u);
            let tip =
                node + Vec2::new(side * 0.064, sign * (0.022 + 0.009 * rnd()) - 0.006) * scale;
            draw(node, tip, 0.028 * scale, Blade, light + 0.17 * rnd());
        }
        draw(
            a.lerp(b, 0.81),
            b + (b - a) * 0.11,
            0.021,
            Blade,
            light * 1.21,
        );
    }
    draw(spine(0.87), spine(1.01), 0.025, Blade, 1.16);
}

// A short woody leader with alternate buds, petioles and a flush of
// larger terminal leaves. The midrib follows the fold in the geometry.
fn oak(texels: &mut [[u8; 4]], stride: usize) {
    let mut draw = brush(texels, stride, OAK);
    let mut rnd = fate(7245);
    let spine = |t: f32| Vec2::new(0.5 + 0.031 * (t * 8.).sin() - 0.053 * t, 1. - 0.809 * t);
    for i in 0..9 {
        let t = i as f32 / 9.;
        draw(spine(t), spine(t + 1. / 9.), 0.021 - 0.015 * t, Leader, 1.);
    }
    for i in 0..10 {
        let t = 0.058 + 0.091 * i as f32 + 0.039 * rnd();
        let side = if i % 2 == 0 { 1. } else { -1. };
        let start = spine(t);
        let reach = (0.212 + 0.12 * rnd()) * (0.79 + 0.21 * (4. * t).sin());
        let end = start + Vec2::new(side * reach, -(0.084 + 0.19 * rnd()) * (1. - 0.58 * t));
        draw(start, end, 0.010, Twig, 1.);
        let axis = (end - start).normalize();
        let light = 0.65 + 0.23 * t + 0.18 * rnd();
        for j in 0..5 {
            let bud = start.lerp(end, 0.22 + 0.17 * j as f32);
            let flank = if j % 2 == 0 { -1. } else { 1. };
            let dir = (axis * (0.38 + 0.57 * rnd()) + axis.perp() * flank).normalize();
            let base = bud + dir * 0.021;
            let tip = base + dir * (0.115 + 0.054 * rnd());
            if tip.min_element() > 0.033 && tip.max_element() < 0.967 {
                draw(bud, base, 0.006, Twig, 1.);
                draw(
                    base,
                    tip,
                    0.042 + 0.019 * rnd(),
                    Blade,
                    light + 0.36 * rnd(),
                );
            }
        }
        draw(end, end + axis * 0.103, 0.038, Blade, light + 0.19);
    }
    let top = spine(1.);
    draw(top, Vec2::new(0.33, 0.089), 0.041, Blade, 0.90);
    draw(top, Vec2::new(0.61, 0.12), 0.049, Blade, 1.03);
    draw(top, Vec2::new(0.52, 0.019), 0.056, Blade, 1.19);
}

// A terminal flush of broad evergreen leaves. Older, lateral fans sit
// below the lighter paired leaves on the leader. The petiole touches
// the centre of the bottom edge used by a folded shoot's joint.
fn laurel(texels: &mut [[u8; 4]], stride: usize) {
    let mut draw = brush(texels, stride, LAUREL);
    let mut rnd = fate(681235);
    let spine = |t: f32| {
        Vec2::new(
            0.50 + 0.043 * (std::f32::consts::TAU * t / 0.75).sin(),
            1. - 0.768 * t,
        )
    };
    for i in 0..8 {
        let t = i as f32 * 0.125;
        draw(spine(t), spine(t + 0.125), 0.019 - 0.012 * t, Leader, 1.);
    }
    for i in 0..6 {
        let sign = if i % 2 == 0 { 1. } else { -1. };
        let t = 0.085 + 0.128 * i as f32 + 0.044 * rnd();
        let bud = spine(t);
        let joint = bud + Vec2::new(sign * (0.18 + 0.046 * rnd()), -0.047 - 0.06 * rnd());
        draw(bud, joint, 0.011, Twig, 1.);
        for (k, turn) in [0.81, -1.35, -0.26].into_iter().enumerate() {
            let socket = bud.lerp(joint, 0.54 + 0.23 * k as f32);
            let dir = Vec2::new(sign, turn + 0.33 * (rnd() - 0.5)).normalize();
            let start = socket + dir * 0.023;
            let tip = (start + dir * (0.195 + 0.061 * rnd()))
                .clamp(Vec2::splat(0.038), Vec2::splat(0.962));
            draw(socket, start, 0.0058, Twig, 1.);
            draw(
                start,
                tip,
                0.056 + 0.021 * rnd(),
                Blade,
                0.69 + 0.22 * t + 0.25 * rnd(),
            );
        }
    }
    for i in 0..7 {
        let sign = if i % 2 == 0 { 1. } else { -1. };
        let t = 0.18 + i as f32 * 0.121;
        let bud = spine(t);
        let dir = Vec2::new(sign * (0.56 + 0.39 * rnd()), -1.).normalize();
        let start = bud + dir * 0.028;
        draw(bud, start, 0.008, Twig, 1.);
        draw(
            start,
            start + dir * (0.18 + 0.074 * rnd()),
            0.056 + 0.024 * rnd(),
            Blade,
            0.88 + 0.21 * t + 0.15 * rnd(),
        );
    }
    draw(spine(1.), Vec2::new(0.46, 0.013), 0.069, Blade, 1.25);
}

pub(super) fn paint(texels: &mut [[u8; 4]], stride: usize) {
    bough(texels, stride);
    // The scan extends outside the bark. Clear unused strips before
    // drawing the lower sprays: a six-texel gutter alone lets opaque
    // wood into the coarser mips of the fern and oak. Preserve the
    // full wrap_bark border on both axes, including the end cap.
    let [l, _, r, b] = BARK.map(|v| (v * stride as f32) as usize);
    let border = (r - l) / 4;
    let first_leaf = (FERN[0].min(LEAVES[0]) * stride as f32) as usize;
    let (upper, lower) = texels.split_at_mut((b + border + 1).min(stride) * stride);
    let last_shoot = (BOUGH[3].max(TWIG[3]).max(FERN[3]) * stride as f32) as usize;
    for (y, row) in upper.chunks_exact_mut(stride).enumerate() {
        let end = if y < last_shoot { first_leaf } else { stride };
        row[r + border..end].fill(EDGE);
    }
    lower.fill(EDGE);
    whorl(texels, stride);
    laurel(texels, stride);
    fern(texels, stride);
    oak(texels, stride);
    sprig(texels, stride);
    // The branch base lies on the UV boundary. Repeat just its short
    // woody collar through six texels of gutter so bilinear mip taps
    // do not clip the connection to the trunk. WHORL grows rightward.
    let [l, _, r, b] = BOUGH.map(|q| (q * stride as f32) as usize);
    let x = (l + r) / 2;
    for i in 0..6 {
        texels.copy_within(
            (b - 1) * stride + x - 6..(b - 1) * stride + x + 6,
            (b + i) * stride + x - 6,
        );
    }
    let [l, t, _, b] = WHORL.map(|q| (q * stride as f32) as usize);
    let y = (t + b) / 2;
    for j in y - 6..y + 6 {
        let edge = j * stride + l;
        let pigment = texels[edge];
        texels[edge - 6..edge].fill(pigment);
    }
    for rect in [LEAVES, SHOOT, TWIG, BOUGH, WHORL, LAUREL, OAK, SPRIG, FERN] {
        extend_pigment(texels, stride, rect);
    }
}

fn sprig(texels: &mut [[u8; 4]], stride: usize) {
    let mut draw = brush(texels, stride, SPRIG);
    let mut rnd = fate(71853);
    // Cross the centre of the rolled shoot at the shrub knee (v = 0.52).
    let spine = |t: f32| {
        let rise = 0.92 * t;
        let bend = (std::f32::consts::PI * rise / (1. - 0.52)).sin();
        Vec2::new(0.50 + 0.021 * bend, 1. - rise)
    };
    for i in 0..8 {
        let t = i as f32 * 0.125;
        // A slightly swollen node supports the crossing sprays even
        // when their joint lies between two texels at the third mip.
        let collar = (1. - 4. * (t - 0.5).abs()).max(0.);
        let radius = 0.014 - 0.010 * t + 0.0025 * collar;
        draw(spine(t), spine(t + 0.125), radius, Leader, 1.);
    }
    for row in 0..5 {
        for side in [-1., 1.] {
            let t = 0.095 + 0.148 * row as f32 + 0.042 * rnd();
            let node = spine(t);
            let span = (0.38 + 0.034 * rnd()) * (1. - t * t);
            let end = node + Vec2::new(span * side, -0.15 - 0.09 * rnd());
            let axis = (end - node).normalize();
            draw(node, end, 0.0075, Twig, 1.);
            for i in 0..8 {
                let flank = if i % 2 == 0 { 1. } else { -1. };
                let a = node.lerp(end, 0.18 + i as f32 * 0.108);
                let b = a + axis * 0.082 + axis.perp() * flank * (0.061 + 0.054 * rnd());
                draw(a, b, 0.027 + 0.012 * rnd(), Blade, 0.66 + 0.49 * rnd());
            }
            draw(end, end + axis * 0.102, 0.031, Blade, 1.);
        }
    }
    draw(spine(1.), Vec2::new(0.53, 0.006), 0.025, Blade, 1.1);
}

// The sampler interpolates straight RGBA. Give the transparent side
// of a rim the nearest pigment available at the first three mip scales.
// Restrict taps to this window and weight only by alpha. Empty texels
// never contribute, so the in-place pass is order independent.
fn extend_pigment(texels: &mut [[u8; 4]], stride: usize, rect: [f32; 4]) {
    let [l, t, r, b] = rect.map(|v| (v * stride as f32) as usize);
    for y in t..b {
        for x in l..r {
            let i = y * stride + x;
            if texels[i][3] != 0 {
                continue;
            }
            for step in [1, 2, 4] {
                let neighbours = [
                    texels[i - step.min(x - l)],
                    texels[i + step.min(r - 1 - x)],
                    texels[i - stride * step.min(y - t)],
                    texels[i + stride * step.min(b - 1 - y)],
                ];
                if blend_pigment(&mut texels[i], neighbours) {
                    break;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oak_ribs_run_from_the_midrib_into_opposing_lobes() {
        // Straighten one full-sized blade and hold the grain constant
        // so the raised vein, not a bright fleck, must supply contrast.
        let blade = Lamina {
            bow: 0.,
            twist: 0.,
            pairs: 4.,
            stagger: 0.125,
            spacing: 7.,
            ..Lamina::new(OAK, Vec2::ZERO, 28., 1.)
        };
        let sample = |t, d| blade.sample(t, d, 8., 1., IVec3::ZERO);
        for side in [-1., 1.] {
            let tip = (2. - side * blade.stagger) / blade.pairs;
            let d = 4.6 * side;
            let (inside, rib) = sample(tip, d);
            assert!(inside > 2.);
            for sign in [-1., 1.] {
                assert!(sample(tip + sign * 0.125, d).0 < 0.);
                assert!(rib.y > sample(tip + sign * 0.05, d).1.y + 5.);
            }
            let flat = (sample(tip, -2.).1 + sample(tip, 2.).1) * 0.5;
            assert!(sample(tip, 0.).1.y > flat.y + 15.);
        }
    }

    #[test]
    fn a_partial_leaf_shades_the_twig_beneath_it() {
        let mut twig = [30, 90, 0, 255];
        let leaf = Vec3::new(60., 0., 90.);
        overlay(&mut twig, leaf, 85);
        // One third leaf, two thirds wood, averaged in squared light.
        assert_eq!(twig, [42, 73, 52, 255]);
        let mut rim = [60, 0, 90, 90];
        overlay(&mut rim, leaf, 85);
        assert_eq!(rim, [60, 0, 90, 145]);
    }

    #[test]
    fn transparent_rims_ignore_other_windows_and_preserve_alpha() {
        let mut pixels = [EDGE; 16 * 16];
        let row = 8 * 16;
        pixels[row + 1] = [255, 0, 255, 255]; // unrelated scan
        pixels[row + 4] = [30, 90, 0, 255];
        pixels[row + 6] = [60, 0, 90, 85];
        let prior = pixels;
        extend_pigment(&mut pixels, 16, [0.125, 0.125, 0.875, 0.875]);
        assert_eq!(pixels[row + 2], [30, 90, 0, 0]);
        assert_eq!(pixels[row + 5], [40, 78, 45, 0]);
        assert_eq!(pixels[row + 10], [60, 0, 90, 0]);
        assert_eq!(pixels[row + 11], EDGE);
        for (a, b) in prior.into_iter().zip(pixels) {
            assert_eq!(a[3], b[3]);
            if a[3] > 0 {
                assert_eq!(a, b);
            }
        }
    }

    #[test]
    fn rotating_a_scanned_shoot_preserves_needle_colour_and_coverage() {
        let mut scan = [[249, 17, 216, 0]; 56 * 3];
        scan[0] = [47, 132, 68, 255];
        for x in [0., 0.37, 0.89, 1.] {
            for y in [0., 0.46, 0.97, 1.] {
                let p = needle_sample(&scan, x, y);
                assert!((p.w - 255. * (1. - x) * (1. - y)).abs() < 0.0001);
                if p.w > 0. {
                    assert!(p.truncate().distance(Vec3::new(47., 132., 68.)) < 0.001);
                } else {
                    assert_eq!(p, Vec4::ZERO);
                }
            }
        }
        scan[1] = [119, 56, 43, 85];
        let half = needle_sample(&scan, 0.5, 0.);
        assert_eq!(half.w, 170.);
        let red = (3. * 47. * 47. + 119. * 119.) * 0.25;
        assert!((half.x * half.x - red).abs() < 0.002);
    }

    #[test]
    fn a_single_leaf_keeps_its_colour_while_coverage_falls() {
        // One green leaf among transparent red source texels.
        let mut pixels = [[255, 0, 0, 0]; 21];
        pixels[0] = [71, 153, 38, 255];
        pixels[16] = [132, 76, 19, 64];
        pixels[20] = [219, 38, 9, 16];
        let prior = pixels;
        filter_edges(&mut pixels, 4);
        assert_eq!(pixels[..16], prior[..16]);
        assert_eq!(pixels[16], [71, 153, 38, 64]);
        assert_eq!(pixels[20], [71, 153, 38, 16]);
        assert_eq!(pixels.map(|p| p[3]), prior.map(|p| p[3]));
    }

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
    fn scanned_pixels_cannot_bleed_into_cutout_edges() {
        let side = 1024;
        let mut atlas = vec![[255; 4]; side * side];
        for rect in [NEEDLES, SHOOT, TWIG] {
            gutter(&mut atlas, side, rect);
        }
        crown(&mut atlas, side);
        paint(&mut atlas, side);
        for rect in [
            NEEDLES, SHOOT, TWIG, LEAVES, BOUGH, WHORL, LAUREL, OAK, SPRIG, FERN,
        ] {
            let [l, t, r, b] = rect.map(|q| (q * side as f32) as usize);

            for x in l - 1..=r {
                let collar = rect == BOUGH && ((l + r) / 2 - 6..(l + r) / 2 + 6).contains(&x);
                for y in [t - 1, if collar { b + 6 } else { b }] {
                    assert_eq!(atlas[x + y * side][3], 0);
                }
            }
            for y in t..b {
                let collar = rect == WHORL && ((t + b) / 2 - 6..(t + b) / 2 + 6).contains(&y);
                for x in [if collar { l - 7 } else { l - 1 }, r] {
                    assert_eq!(atlas[x + y * side][3], 0);
                }
            }
        }
        let right = (WHORL[2] * side as f32) as usize;
        let left = (LAUREL[0] * side as f32) as usize;
        for y in (WHORL[1] * side as f32) as usize..side {
            assert!(
                atlas[y * side + right..y * side + left]
                    .iter()
                    .all(|p| p[3] == 0)
            );
        }
        // A six-texel perimeter is insufficient at the last two mips.
        // Check the whole gap beside the wrapped wood and the margins
        // of the lower-left corner, including the outside atlas edge.
        let [l, _, r, b] = BARK.map(|v| (v * side as f32) as usize);
        let border = (r - l) / 4;
        let fern = (FERN[0] * side as f32) as usize;
        let [oak, _, end, _] = OAK.map(|v| (v * side as f32) as usize);
        let sprig = (SPRIG[0] * side as f32) as usize;
        for (y, row) in atlas.chunks_exact(side).enumerate() {
            if y <= b + border {
                assert!(row[l - border..r + border].iter().all(|p| p[3] == 255));
                assert!(row[r + border..fern].iter().all(|p| p[3] == 0));
            } else {
                assert!(row[..oak].iter().all(|p| p[3] == 0));
                assert!(row[end..sprig].iter().all(|p| p[3] == 0));
            }
        }
        for rect in [BARK, NEEDLES, SHOOT, TWIG] {
            let [l, t, r, b] = rect.map(|q| (q * side as f32) as usize);
            for y in t..b {
                assert!(
                    atlas[l + y * side..r + y * side]
                        .iter()
                        .all(|p| p[3] == 255)
                );
            }
        }
    }

    #[test]
    fn sprays_have_open_silhouettes_and_stay_inside_their_atlas_windows() {
        let stride = 1024;
        let mut texels = vec![[0; 4]; stride * stride];
        paint(&mut texels, stride);
        let windows = [BOUGH, WHORL, LAUREL, SPRIG, FERN, OAK];
        let mut total = 0;
        let mut unseen: Vec<_> = texels.iter().map(|p| p[3] >= 80).collect();
        for rect in windows {
            let [x0, y0, x1, y1] = rect.map(|x| (x * stride as f32) as usize);
            let y1 = if rect == BOUGH { y1 + 6 } else { y1 };
            let x0 = if rect == WHORL { x0 - 6 } else { x0 };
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
            // All generated leaflets must reach the same stem at
            // the shader cutoff. Allow diagonally touching samples.
            let start = (y0..y1)
                .flat_map(|y| y * stride + x0..y * stride + x1)
                .find(|&i| unseen[i])
                .unwrap();
            let mut stack = vec![start];
            unseen[start] = false;
            let mut connected = 0;
            while let Some(i) = stack.pop() {
                connected += 1;
                for row in [i - stride, i, i + stride] {
                    for (offset, cell) in unseen[row - 1..=row + 1].iter_mut().enumerate() {
                        if std::mem::take(cell) {
                            stack.push(row - 1 + offset);
                        }
                    }
                }
            }
            assert_eq!(connected, solid, "detached leaflets in {rect:?}");
        }
        assert_eq!(total, texels.iter().filter(|p| p[3] >= 80).count());
        // Two opposed leaf fans share this petiole at the fold.
        // Their UVs must land on a stem instead of on a cutout.
        let [left, top, right, bottom] = LAUREL.map(|q| (q * stride as f32) as usize);
        let mid = (left + right) / 2;
        let joint = top + ((bottom - top) as f32 * 0.424) as usize;
        for y in [bottom - 1, joint] {
            for x in [mid - 1, mid] {
                assert!(texels[y * stride + x][3] >= 80);
            }
        }
        let [l, t, r, b] = SPRIG.map(|x| (x * stride as f32) as usize);
        for y in [b - 1, t + ((b - t) as f32 * 0.52) as usize] {
            assert!(texels[y * stride + (l + r) / 2][3] >= 80);
        }
    }
}
