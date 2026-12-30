//! Rooted understorey. Three dominant stems persist all the way to
//! the fade. Smaller side shoots and arched midribs retire separately.
use super::*;
mod bud;
mod rib;
pub(super) use rib::RibNormal;

// Project both edges above the local bank. A long, rolled frond
// can otherwise lose its entire free end inside an uphill triangle.
// Estimate the tangent once per plant, not once per leaf corner.
struct Bank<'a> {
    ground: &'a Batch,
    detail: f32,
    root: Vec3,
    grade: Vec2,
}

impl<'a> Bank<'a> {
    fn at(ground: &'a Batch, root: Vec3, size: f32, distance: f32) -> Self {
        let span = 0.53 * size;
        let rise = |axis| {
            meadow::blade_base(ground, root.xz(), axis * span).map_or(0., |(_, delta)| delta.y)
        };
        let grade = Vec2::new(rise(Vec2::X), rise(Vec2::Y)) / span;
        Self {
            ground,
            detail: smooth((rib::REACH - distance) / 7.),
            root,
            grade: grade.clamp_length_max(0.69),
        }
    }

    fn span(&self, centre: Vec3, radius: Vec3, margin: f32) -> Vec3 {
        // Keep a woody bud horizontal at the joint. Retract just
        // the wide uphill corners that would enter the bank.
        let h = centre.y - self.root.y - self.grade.dot((centre - self.root).xz());
        let slope = self.grade.dot(radius.xz()).abs().max(1e-6);
        radius * ((h - margin) / slope).clamp(0., 1.)
    }

    fn clear(&self, centre: Vec3, wing: Vec3, margin: f32) -> Vec3 {
        let ground = self.root.y + self.grade.dot((centre - self.root).xz());
        let tilt = (wing.y - self.grade.dot(wing.xz())).abs();
        let floor = centre.y.max(ground + tilt + margin);
        // A bank may curve back through that plane within a single
        // frond. At walking distance check the real triangles under
        // its rachis and rolled margins, fading the correction out
        // over the same interval as the last fine ribs.
        if self.detail > 0.
            && let Some((middle, rise)) = grid::contact_slope(self.ground, centre.xz(), wing.xz())
        {
            let height = if let Some(rise) = rise {
                middle + (wing.y - rise).abs()
            } else {
                let left =
                    contact(self.ground, (centre - wing).xz()).map_or(middle, |h| h + wing.y);
                let right =
                    contact(self.ground, (centre + wing).xz()).map_or(middle, |h| h - wing.y);
                middle.max(left).max(right)
            };
            return centre.with_y(floor.lerp(floor.max(height + margin), self.detail));
        }
        centre.with_y(floor)
    }
}

// Arch a lateral shoot around the midpoint of its rolled diagonal.
// Splitting both faces in half keeps their area weights equal at the
// two shared corners as it straightens. The same positions, pigment,
// wind displacement and normal then survive removal of the centre.
fn quad(
    batch: &mut Batch,
    points: [Vec3; 4],
    tint: Vec3,
    [u, v, r, b]: [f32; 4],
    bend: Option<(f32, f32)>,
    joint: f32,
    flex: impl Fn(Vec3) -> f32,
) {
    let start = batch.positions.len() as u32;
    let b = leaf::socket_v(v, b);
    let texels = [
        Vec2::new(u, b),
        Vec2::new(r, b),
        Vec2::new(r, v),
        Vec2::new(u, v),
    ];
    let weights = [joint, joint, flex(points[2]), flex(points[3])];
    for (i, (point, uv)) in points.into_iter().zip(texels).enumerate() {
        let light = if i < 2 { 0.58 } else { 1.12 };
        batch.vertex(point, (tint * light).extend(weights[i]).to_array(), uv);
    }
    let Some((bend, arch)) = bend else {
        batch.idx.extend([0, 1, 2, 0, 2, 3].map(|i| start + i));
        return;
    };
    // The centre of the visible rachis is not on the diagonal
    // when the free end narrows or the base follows a slope.
    let start_mid = (points[0] + points[1]) * 0.5;
    let tip_mid = (points[2] + points[3]) * 0.5;
    let axis = tip_mid - start_mid;
    let diagonal = (points[0] + points[2]) * 0.5;
    let lift = axis.xz().length() * arch;
    let crest = (start_mid + tip_mid) * 0.5 + Vec3::Y * lift;
    let p = diagonal.lerp(crest, bend);
    let uv = (texels[0] + texels[2]) * 0.5;
    let color = tint * 0.85f32.lerp(1.09, bend);
    // Wind displacement is proportional to squared flex.
    let mid = (0.5 * (weights[0].powi(2) + weights[2].powi(2))).sqrt();
    batch.vertex(p, color.extend(mid.lerp(flex(p), bend)).to_array(), uv);
    batch
        .idx
        .extend([0, 1, 4, 1, 2, 4, 2, 3, 4, 3, 0, 4].map(|i| start + i));
}

fn shrub_sprays(distance: f32) -> usize {
    2 + (2..7)
        .take_while(|&k| distance < 104. - 5. * k as f32)
        .count()
}

// Stagger the creases so a whole whorl never drops in one patch.
fn bend_limit(k: usize) -> f32 {
    33. - 2.5 * k as f32
}

pub(super) fn base_cost(distance: f32) -> usize {
    let bends = (0..7).take_while(|&k| distance < bend_limit(k)).count();
    12 + 2 * shrub_sprays(distance) + 2 * bends
}

#[cfg(test)]
pub(super) fn shrub_cost(distance: f32) -> usize {
    base_cost(distance) + rib::cost(distance) + bud::cost(distance)
}

// Never trade a distant shrub for a nearby midrib. Spend only the
// triangles left after preserving the existing scatter and outer fade.
// An inward shift at all four detail limits keeps the blend continuous
// in space, including in an unusually dense stand with no spare budget.
pub(super) fn detail_shift(distances: impl Iterator<Item = f32> + Clone, spare: usize) -> f32 {
    let close = distances.filter(|&d| d < rib::REACH);
    let fits = |shift: f32| {
        close
            .clone()
            .map(|d| rib::cost(d + shift) + bud::cost(d + shift))
            .sum::<usize>()
            <= spare
    };
    if fits(0.) {
        return 0.;
    }
    let (mut low, mut high) = (0., rib::REACH);
    // Locate the first admissible shift to within 4 mm.
    for _ in 0..12 {
        let mid = (low + high) * 0.5;
        if fits(mid) {
            high = mid;
        } else {
            low = mid;
        }
    }
    high
}

// Terrain clearance and sway are physical properties, not detail.
// Only optional ribs and buds may recede when the batch is crowded.
pub(super) struct Lod {
    distance: f32,
    detail: f32,
}

impl Lod {
    pub(super) fn at(distance: f32, shift: f32) -> Self {
        Self {
            distance,
            detail: distance + shift,
        }
    }
}

// The endpoints sit under the actual soil while the shared socket
// stays buried even on a convex ridge or across a ring boundary.
fn shrub_base(ground: &Batch, foot: Vec3, side: Vec3) -> [Vec3; 2] {
    let span = side.with_y(0.);
    // Grass and shrubs share the single-face fast path. Crossing a
    // crease falls back to probing both ends and the socket itself.
    let (base, rise) = meadow::blade_base(ground, foot.xz(), span.xz()).unwrap_or((foot, span));
    let mid = foot.with_y(foot.y.min(base.y));
    [mid - rise, mid + rise]
}

impl Grove {
    pub(super) fn shrub(
        &mut self,
        ground: &Batch,
        root: Vec3,
        size: f32,
        Lod { distance, detail }: Lod,
        dry: f32,
        rnd: &mut impl FnMut() -> f32,
    ) {
        // Keep short shoots sheltered. Both ends of a buried stem
        // are fixed even when the uphill corner sits above the root.
        let first = self.sprays.positions.len() as u32;
        let idx = self.sprays.idx.len();
        let bank = Bank::at(ground, root, size, distance);
        // As the fine ribs flatten, the wind shader will interpolate
        // endpoint displacement in place of evaluating each midpoint.
        // Gradually filter the resulting sub-pixel flutter before the
        // first hand-off at 11 m. Preserve full motion at boot distance.
        let sway = 1. - 0.33 * smooth((distance - 4.) / 6.);
        let limit = size.min(1.).sqrt() * sway;
        let flex = |p: Vec3| limit * smooth((p.y - root.y) / size - 0.12);
        let habit = rnd();
        let fern = habit < 0.41 * (1. - dry);
        // Moist openings support glossy evergreen thickets. In a dry
        // stand low, silvery sprays spread close to the ground.
        let laurel = habit > 0.77 + 0.44 * smooth((dry - 0.33) / 0.37);
        let upright = habit > 0.69;
        let silver = if upright {
            smooth((dry - 0.50) / 0.28)
        } else {
            0.
        };
        let hue = Vec3::new(0.68, 0.89, 0.52)
            .lerp(Vec3::new(1.47, 1.08, 0.72), (dry + 0.28 * rnd()).min(1.))
            * (0.72 + 0.54 * rnd());
        let hue = if laurel {
            hue * Vec3::new(0.72, 0.91, 1.24)
        } else {
            hue * Vec3::ONE.lerp(Vec3::new(0.79, 1.06, 1.50), silver)
        };
        let phase = rnd() * std::f32::consts::TAU;
        let scrub = silver * (0.51 + 0.49 * smooth((habit - 0.69) / 0.31));
        // Wind-pruned silver fans sprawl close to the bank. The
        // finer dry heath carries short, narrow erect side shoots.
        let heath = if !fern && !upright {
            smooth((dry - 0.51) / 0.31)
        } else {
            0.
        };
        let width = if upright {
            0.57 + 0.51 * scrub
        } else {
            1. - 0.25 * heath
        };
        let height = if upright {
            1.68 - 0.98 * scrub
        } else {
            1. + 0.18 * heath
        };
        // A separate gene stream keeps the plant and all of its
        // surviving buds identical across every hand-off.
        let mut form = fate(phase.to_bits() ^ habit.to_bits().rotate_left(12));
        let hand = if form() < 0.5 { -1. } else { 1. };
        let heading: [f32; 3] = std::array::from_fn(|i| {
            phase + i as f32 * std::f32::consts::TAU / 3. + (form() - 0.5) * 0.61
        });
        let bud = |k: usize| {
            let i = k % 3;
            let end = if i == 2 {
                heading[0] + std::f32::consts::TAU
            } else {
                heading[i + 1]
            };
            (heading[i], end)
        };

        let foot = root - Vec3::Y * size * 0.056;
        let mut nodes = [foot; 3];
        if laurel {
            // Three outward-curving leaders replace the 12-triangle
            // crown. Side sprays start at the fold in a real leader,
            // even as they retract into it at the detail boundary.
            for (k, node) in nodes.iter_mut().enumerate() {
                let dir = radial(heading[k]);
                let across = dir.cross(Vec3::Y);
                let grow = size * (0.79 + 0.38 * rnd());
                let arch = 0.19 + 0.23 * rnd();
                let turn = rnd() - 0.5;
                let shoulder = (across * 0.47 + dir * (turn * 0.39)) * grow;
                let joint = bank.clear(
                    foot + (dir * arch + Vec3::Y * 0.71) * grow,
                    shoulder,
                    0.07 * grow,
                );
                // Reuse the exact floating-point midpoint of the
                // shoulder so that the young shoot welds to its rib.
                *node = ((joint + shoulder) + (joint - shoulder)) * 0.5;
                let tip = joint
                    + (dir * (arch + 0.19)
                        + across * (0.31 * turn)
                        + Vec3::Y * (0.85 - 0.71 * arch))
                        * grow;
                let [left, right] = shrub_base(ground, foot, across * (grow * 0.26));
                let end = (across * 0.37 + Vec3::Y * (0.43 * turn)) * grow;
                let tip = bank.clear(tip, end, 0.07 * grow);
                fold(
                    &mut self.sprays,
                    [
                        (left, 0., 1., 0.38, 0.),
                        (right, 1., 1., 0.38, 0.),
                        (
                            joint + shoulder,
                            1.,
                            0.424,
                            0.91 + turn * 0.25,
                            flex(joint + shoulder),
                        ),
                        (
                            joint - shoulder,
                            0.,
                            0.424,
                            0.91 - turn * 0.25,
                            flex(joint - shoulder),
                        ),
                        (tip + end, 1., 0., 1.19 + turn * 0.31, flex(tip + end)),
                        (tip - end, 0., 0., 1.24 - turn * 0.31, flex(tip - end)),
                    ],
                    hue,
                    leaf::LAUREL,
                );
            }
        } else if fern {
            // Exchange the twelve triangles of the woody core for three
            // arched fronds with a shared, buried socket. Each midrib
            // climbs steeply from the foot then tips over under gravity.
            for (k, &angle) in heading.iter().take(3).enumerate() {
                let dir = radial(angle);
                let scale = size * (0.86 + 0.25 * rnd());
                let roll = rnd() - 0.5;
                let across = dir.cross(Vec3::Y);
                let side = across * scale * 0.28;
                let [left, right] = shrub_base(ground, foot, side);
                let crest = side + Vec3::Y * (scale * 0.16 * roll);
                // Even a nearly level rachis twists and sags at its
                // free end. Alternate the twist so the three fronds
                // never all present their thin edge at eye height.
                let twist = if k == 1 { -0.12 } else { 0.12 };
                let rim = side * 0.72 - Vec3::Y * (scale * (twist + 0.17 * roll));
                let stem = 0.70 + form() * 0.28;
                let knee = bank.clear(
                    foot + (dir * (0.43 - 0.21 * roll) + Vec3::Y * stem) * scale,
                    crest,
                    0.08 * scale,
                );
                let sag = 0.17 + 0.34 * roll.abs() - 0.12 * roll;
                let tip = knee
                    + (dir * (0.64 + 0.10 * roll) - Vec3::Y * sag + across * roll * 0.31) * scale;
                let tip = bank.clear(tip, rim, 0.09 * scale);
                fold(
                    &mut self.sprays,
                    [
                        (left, 0., 1., 0.46, 0.),
                        (right, 1., 1., 0.46, 0.),
                        (
                            knee + crest,
                            1.,
                            0.46,
                            1.11 + roll * 0.29,
                            flex(knee + crest),
                        ),
                        (
                            knee - crest,
                            0.,
                            0.46,
                            1.11 - roll * 0.29,
                            flex(knee - crest),
                        ),
                        (tip + rim, 1., 0., 1.34 - roll * 0.37, flex(tip + rim)),
                        (tip - rim, 0., 0., 1.34 + roll * 0.37, flex(tip - rim)),
                    ],
                    hue,
                    leaf::FERN,
                );
            }
        } else {
            // Three distinct, rooted shoots instead of an enclosed
            // treetop shell. Use a separate stream for their posture
            // so the existing lateral buds keep their genes.
            let mut posture = fate((rnd() * u32::MAX as f32) as u32);
            for (k, node) in nodes.iter_mut().enumerate() {
                let dir = radial(heading[k] + (posture() - 0.5) * 0.25);
                let across = dir.cross(Vec3::Y);
                let spread = size * width;
                let tall = size * height * (0.79 + 0.40 * posture());
                let turn = posture() - 0.5;
                let [left, right] = shrub_base(ground, foot, across * (0.21 * spread));
                let knee =
                    foot + dir * (spread * (0.21 + 0.23 * posture())) + Vec3::Y * (0.49 * tall);
                let shoulder =
                    (across * (0.63 - 0.22 * heath - 0.12 * scrub) + dir * (0.33 * turn)) * spread;
                let knee = bank.clear(knee, shoulder, 0.065 * size);
                *node = ((knee + shoulder) + (knee - shoulder)) * 0.5;
                let tip = knee
                    + dir * (spread * (0.37 + 0.29 * posture()))
                    + across * (turn * 0.43 * spread)
                    + Vec3::Y * ((0.39 - 0.13 * scrub + 0.035 * heath) * tall);
                let end = (across * (0.47 - 0.18 * heath) + Vec3::Y * (turn * 0.45)) * spread;
                let tip = bank.clear(tip, end, 0.07 * size);
                fold(
                    &mut self.sprays,
                    [
                        (left, 0., 1., 0.34, 0.),
                        (right, 1., 1., 0.34, 0.),
                        (
                            knee + shoulder,
                            1.,
                            0.52,
                            0.96 + turn * 0.27,
                            flex(knee + shoulder),
                        ),
                        (
                            knee - shoulder,
                            0.,
                            0.52,
                            0.96 - turn * 0.27,
                            flex(knee - shoulder),
                        ),
                        (tip + end, 1., 0., 1.31 + turn * 0.32, flex(tip + end)),
                        (tip - end, 0., 0., 1.31 - turn * 0.32, flex(tip - end)),
                    ],
                    hue,
                    if k == 1 { leaf::MIRROR } else { leaf::SPRIG },
                );
            }
        }
        for k in 0..shrub_sprays(distance) {
            // First two sprays follow the whole shrub's outer fade.
            // Fold smaller shoots back into the same bush one at a time.
            let detail = if k < 2 {
                1.
            } else {
                smooth((104. - 5. * k as f32 - distance) / 27.)
            };
            let size = size * detail;
            // Woody buds alternate on either side of *their own*
            // leader. A global spiral can send an entire shoot back
            // through the crown. Ferns instead occupy the gaps in
            // their rooted whorl, with a rising inner spear.
            let (start, end) = bud(k);
            // Keep the young upright spear in the persistent pair.
            // Retiring the tallest shoot first would lower the whole
            // silhouette while the supporting stems are still visible.
            let tier = |spear, upper, lower| match k {
                0 => spear,
                1 | 2 | 6 => upper,
                _ => lower,
            };
            let age = form();
            let dir = if fern {
                let gap = tier(0.15, 0.36, 0.72);
                radial(start.lerp(end, gap + 0.14 * (age - 0.5)))
            } else {
                let angle = tier(0.27 * age - 0.17, 0.66 + 0.59 * age, -0.79 - 0.51 * age);
                radial(start + hand * angle)
            };
            let tilt = (rnd() - 0.5) * 0.49;
            let side = (dir.cross(Vec3::Y) * 0.53 + Vec3::Y * tilt) * size * width;
            let side = side
                * if fern {
                    tier(0.31, 0.46, 0.46)
                } else {
                    0.88 - 0.32 * scrub - 0.31 * heath
                };
            let a = nodes[k % 3];
            let rise = if laurel {
                0.5 * rnd() + tier(0.60, 0.04, -0.28)
            } else if fern {
                tier(0.82, 0.40, 0.21) + 0.31 * rnd()
            } else {
                (tier(0.49, 0.08, -0.14) + 0.35 * rnd() + 0.09 * heath) * height
            };
            let reach = if laurel {
                if k == 0 {
                    0.06 + 0.15 * rnd()
                } else {
                    0.31 + 0.43 * rnd()
                }
            } else if fern {
                tier(0.18, 0.63, 0.81) + 0.34 * rnd()
            } else {
                width
                    * if k == 0 {
                        0.09 + 0.08 * rnd()
                    } else {
                        0.36 + 0.45 * rnd() - 0.08 * heath
                    }
            };
            // Twist the free end around the shoot axis. Keep the
            // root on the ground or on its supporting leader.
            let tip_side = (side * 0.77 + Vec3::Y * (tilt * size * 0.52)) * (1. - dry * 0.19);
            // Both ends of a woody spray's joint share its leader's
            // height and wind weight. Only the free end can roll.
            let [left, right] = if fern {
                shrub_base(ground, foot, side)
            } else {
                let span = bank.span(a, side.with_y(0.), 0.03 * size);
                [a - span, a + span]
            };
            let b = bank.clear(
                a + (dir * reach + Vec3::Y * rise) * size,
                tip_side,
                0.05 * size,
            );
            let flush = Vec3::new(1.13, 1.06, 0.83).lerp(Vec3::new(0.86, 0.92, 1.09), age);
            quad(
                &mut self.sprays,
                [left, right, b + tip_side, b - tip_side],
                hue * flush * (1.02 + 0.37 * rnd()),
                if fern || laurel {
                    let [u, v, r, b] = if fern { leaf::FERN } else { leaf::LAUREL };
                    if k % 2 == 0 {
                        [u, v, r, b]
                    } else {
                        [r, v, u, b]
                    }
                } else if k % 2 == 0 {
                    leaf::SPRIG
                } else {
                    leaf::MIRROR
                },
                (distance < bend_limit(k)).then(|| {
                    (
                        smooth((bend_limit(k) - distance) / 11.),
                        if fern { 0.273 } else { 0.136 },
                    )
                }),
                if fern { 0. } else { flex(a) },
                flex,
            );
        }
        rib::resolve(self, first, idx, detail, fern, &bank);
        bud::Growth {
            size,
            tint: hue,
            heading,
            rect: if fern {
                leaf::FERN
            } else if laurel {
                leaf::LAUREL
            } else {
                leaf::SPRIG
            },
        }
        .add(&mut self.sprays, nodes, detail, form, flex);
    }
}

#[cfg(test)]
mod tests;
