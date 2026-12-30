//! Meadow clumps are planted in fixed metre coordinates. Each blade has
//! physical width and taper. Detailed knees converge on the same endpoints
//! as the shorter distant blades, without alpha-tested grass planes.
mod bank;
mod floor;
mod shade;
use super::*;
pub(super) use shade::Shade;
use std::f32::consts::TAU;

// Up to three 24-byte vertices and three u32 indices per triangle.
// Bound the full grass upload even on open steppe with few trees.
const MAX_MEADOW_TRIANGLES: usize = 280_000;
const CURVED_RANGE: f32 = 11.;
const DETAIL_RANGE: f32 = 6.;
const INNER_RANGE: f32 = 4.;
// An inner tier curls the fine blades and folds the broad leaves. The
// second far blade retires only after all the other bends are straight.
const CURL_RANGE: f32 = 3.8;
const PROXY_RANGE: f32 = 47.;
// Mature fronds, unfolding shoots, then one curled fiddlehead.
// Distribute the same fifteen pinna pairs across the whole crown.
const FROND_PAIRS: [usize; 6] = [5, 4, 3, 2, 1, 0];
const LITTER_LEAVES: usize = 2;
const LITTER_SIDES: usize = 6;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Herb {
    Reed,
    Oat,
    Sedge,
    Fern,
    Rosette,
    Litter,
    Thatch,
    Windfall,
    Deadwood,
    Gravel,
    Needles,
    Moss,
    Tussock,
    Flower,
    Fescue,
    Trefoil,
}

impl Herb {
    fn at(level: f32, dry: f32, shade: f32, moisture: f32, gene: f32, tolerance: f32) -> Self {
        // Different plants tolerate different levels of shade, frost
        // and drought. Stagger the boundary across each population,
        // without changing the species roll or the LOD draw.
        let offset = tolerance - 0.5;
        let stress = dry - 0.115 * offset;
        if shade > 0.48 + 0.29 * offset {
            // Clonal ferns share moist hollows with a low broadleaf layer.
            // Sunlit forest gaps keep their taller, wiry sedges.
            let wet = smooth((moisture + 0.23) / 0.63) * (1. - smooth((dry - 0.37) / 0.26));
            if gene < 0.51 * wet {
                Self::Fern
            } else if gene > 0.67 - 0.13 * shade {
                Self::Rosette
            } else {
                Self::Sedge
            }
        } else if stress > 0.79 || level > 2150. + 310. * offset {
            Self::Tussock
        } else if gene < 0.016 + 0.461 * smooth((moisture - 0.20) / 0.53) {
            Self::Flower
        } else if gene > 0.95 - 0.20 * smooth((moisture + 0.04) / 0.57) && stress < 0.62 {
            Self::Rosette
        } else if stress > 0.65 {
            Self::Tussock
        } else if gene < 0.12 + 0.29 * smooth((0.21 - moisture) / 0.59) {
            // Fine, low cushions occupy the drier side of each colony.
            // Keep occasional tall culms among them.
            Self::Fescue
        } else {
            Self::Oat
        }
    }

    fn shape(self) -> (f32, f32, f32, Vec3) {
        // Stature, blade width, curvature and unbleached colour.
        match self {
            Self::Reed => (2.72, 1.32, 0.34, Vec3::new(0.116, 0.179, 0.031)),
            Self::Oat => (1.16, 0.72, 1.09, Vec3::new(0.065, 0.149, 0.022)),
            Self::Fescue => (0.78, 0.59, 1.65, Vec3::new(0.081, 0.143, 0.041)),
            Self::Sedge => (1.12, 1.01, 1.49, Vec3::new(0.077, 0.137, 0.029)),
            Self::Fern => (1.81, 1.27, 1.48, Vec3::new(0.077, 0.178, 0.037)),
            Self::Trefoil
            | Self::Litter
            | Self::Thatch
            | Self::Windfall
            | Self::Deadwood
            | Self::Gravel
            | Self::Moss
            | Self::Needles => {
                unreachable!("ground cover has its own geometry")
            }
            Self::Rosette => (0.71, 2.67, 1.63, Vec3::new(0.065, 0.155, 0.033)),
            Self::Tussock => (0.69, 0.88, 1.45, Vec3::new(0.137, 0.14, 0.049)),
            Self::Flower => (1.50, 0.72, 0.99, Vec3::new(0.052, 0.163, 0.024)),
        }
    }
}

#[derive(Clone, Copy)]
struct Tuft {
    rank: f32,
    root: Vec2,
    lod: f32,
    moisture: f32,
    growth: f32,
    dry: f32,
    herb: Herb,
    seed: u32,
}

// A single tuft can straddle several triangles. Match both ends of the
// root to the soil and cover hollows between them.
pub(super) fn blade_base(ground: &Batch, center: Vec2, span: Vec2) -> Option<(Vec3, Vec3)> {
    let (height, rise) = grid::contact_slope(ground, center, span)?;
    let (y, tilt) = if let Some(rise) = rise {
        (height, rise)
    } else {
        let l = contact(ground, center - span)?;
        let r = contact(ground, center + span)?;
        ((0.5 * (l + r)).min(height), (r - l) * 0.5)
    };
    Some((
        Vec3::new(center.x, y - 0.012, center.y),
        Vec3::new(span.x, tilt, span.y),
    ))
}

// A flag leaf must share the actual stem node. Interpolating its
// position and squared wind weight is not enough because the gust
// phase also varies in space, especially along a tall reed.
#[derive(Clone, Copy)]
struct Culm {
    root: usize,
    tip: usize,
    length: f32,
}

impl Culm {
    fn collar(self, mesh: &Batch, upper: bool, side: Vec2, taper: f32) -> (Vec3, Vec3, Vec2) {
        let index = (self.root + if upper { 4 } else { 2 }).min(self.tip - 2);
        let mut left = Vec3::from_array(mesh.positions[index]);
        let mut right = Vec3::from_array(mesh.positions[index + 1]);
        if (right - left).xz().dot(side) < 0. {
            std::mem::swap(&mut left, &mut right);
        }
        // Only the fully rigid base can narrow independently of wind.
        if index == self.root && taper < 1. {
            let center = (left + right) * 0.5;
            let half = (right - left) * (0.5 * taper);
            left = center - half;
            right = center + half;
        }
        (left, right, Vec2::from_array(mesh.uv[index]))
    }
}

impl Tuft {
    // One main leaf survives until the clump fades. Outer leaves
    // narrow in sequence, never dropping the entire cluster at once.
    const REACH: [f32; 8] = [PROXY_RANGE, 27., 20., 16., 15., 14., 13., 12.];

    fn blades(self) -> usize {
        let count = 1 + Self::REACH.partition_point(|&reach| self.lod < reach);
        if matches!(self.herb, Herb::Fern | Herb::Rosette) {
            count.min(6)
        } else {
            count
        }
    }

    fn flowering(self) -> bool {
        self.growth >= 0.56
            && match self.herb {
                Herb::Flower | Herb::Reed => true,
                Herb::Oat => self.moisture > 0.07 && self.seed % 5 < 2,
                _ => false,
            }
    }

    fn corolla(self) -> Corolla {
        // Share colour and shape across a damp patch but allow neighbouring
        // colonies to overlap. The same choice drives the geometry budget.
        let variation = (self.seed >> 16) as f32 / 65_535. - 0.5;
        let site = self.moisture + variation * 0.61;
        if site > 0.65 {
            Corolla {
                lobes: 9,
                pigment: Vec3::new(0.95, 0.87, 0.73),
                depth: 0.14,
                disc: 0.34,
            }
        } else if site > 0.47 {
            Corolla {
                lobes: 6,
                pigment: Vec3::new(0.39, 0.135, 0.749),
                depth: 0.56,
                disc: 0.24,
            }
        } else {
            Corolla {
                lobes: 5,
                pigment: Vec3::new(0.94, 0.46, 0.018),
                depth: 0.34,
                disc: 0.29,
            }
        }
    }

    fn head_size(self) -> (usize, usize) {
        if self.lod >= 22. || !self.flowering() {
            return (0, 0);
        }
        if self.herb == Herb::Flower {
            let n = self.corolla().lobes as usize;
            if self.lod < DETAIL_RANGE {
                (6 * n + 5, 5 * n + 8) // Petals, pollen disc and crossed stem.
            } else {
                (n, n + 1)
            }
        } else if self.lod < DETAIL_RANGE {
            // Six lateral spikelets, the central ear, one terminal
            // bristle and a crossed culm, all within the old budget.
            (3 * SPIKELETS + 2 + 1 + 5, 5 * SPIKELETS + 4 + 3 + 7)
        } else {
            (2, 4)
        }
    }

    fn pinnae(self) -> usize {
        if self.herb == Herb::Fern && self.lod < CURVED_RANGE {
            2 * FROND_PAIRS.iter().sum::<usize>()
        } else {
            0
        }
    }

    // Triangle and vertex counts before ground clipping. The two mesh
    // buffers can be reserved during the budget pass without a second scan.
    fn mesh_size(self) -> (usize, usize) {
        if let Some(cost) = self.floor_size() {
            return cost;
        }
        // Retain all the bends on arching broad leaves. On grasses, only
        // the three longest shoots need the same curvature beyond arm's reach.
        let blades = self.blades();
        let primary = if matches!(self.herb, Herb::Rosette | Herb::Fern) {
            blades
        } else {
            3
        };
        let joints =
            primary * (usize::from(self.lod < CURVED_RANGE) + usize::from(self.lod < DETAIL_RANGE));
        let short = if self.lod < INNER_RANGE {
            blades - primary
        } else {
            0
        };
        let pinnae = self.pinnae();
        // Rosette midribs divide the upper fan. The other non-fern
        // blades use one more pair of vertices to roll their tips.
        let (curl, points) = if self.lod < CURL_RANGE {
            match self.herb {
                Herb::Rosette => (4 * blades, 2 * blades),
                Herb::Fern => (0, 0),
                _ => {
                    let n = 2 * (primary - usize::from(self.flowering()));
                    (n, n)
                }
            }
        } else {
            (0, 0)
        };
        let sheaths = short.min(3);
        let leaves = blades + 2 * (joints + short + pinnae + sheaths);
        let (head, extra) = self.head_size();
        (
            leaves + head + curl,
            leaves + 2 * (blades + pinnae) + extra + points,
        )
    }

    fn emit(self, mesh: &mut Batch, ground: &Batch, edge: f32) {
        let Tuft {
            rank,
            root,
            lod,
            moisture,
            growth,
            dry,
            herb,
            seed,
        } = self;
        let ramp = if herb == Herb::Trefoil { 0.66 } else { 0.43 };
        let vigor = growth * smooth((edge - rank) / (ramp * edge));
        if vigor < 0.035 {
            return;
        }
        if self.floor_size().is_some() {
            self.ground_cover(mesh, ground, vigor);
            return;
        }
        let mut rnd = fate(seed);
        let (stature, width, curve, fresh) = herb.shape();
        // Dry seed heads emerge in drifts, while leaves at the base of the
        // same plant stay greener. Leaf tips catch the grazing light.
        let straw = smooth((dry - 0.36 * moisture + 0.28 * rnd() - 0.47) / 0.56);
        // Waxy shaded leaves pick up cool skylight. Open grass tussocks
        // carry a stable yellow-green to blue-green variation per root.
        let gene = (scramble(seed ^ 0xc0b3_5391) >> 8) as f32 / 16_777_216.;
        let cool = (gene * 0.65 + moisture * 0.35).clamp(0., 1.);
        let pigment = Vec3::new(1.27, 1.03, 0.79).lerp(Vec3::new(0.73, 0.96, 1.26), cool);
        let tint = (fresh * pigment).lerp(Vec3::new(0.304, 0.186, 0.051), straw);
        let broad = matches!(herb, Herb::Fern | Herb::Rosette);
        let extent = (0.225 + 0.27 * rnd() + 0.075 * moisture) * vigor * stature;
        let drift = smooth((lod - 29.) / (PROXY_RANGE - 29.));
        let curl = smooth((CURL_RANGE - lod) / 2.7);
        let outer = smooth((CURVED_RANGE - lod) / 4.);
        let inner = smooth((INNER_RANGE - lod) / 2.);
        let detail = smooth((DETAIL_RANGE - lod) / 3.);
        // Suppress the wedge of wide roots at a retreating patch edge.
        let width = width
            * (0.36 + 0.64 * vigor.min(1.).sqrt())
            * (1. + (lod * 0.021).min(0.87))
            * (1. + 0.34 * smooth((lod - 6.) / 9.));
        // Use the same stem azimuth for a tuft at every detail level.
        // The golden angle separates successive blades even in a sparse clump.
        let azimuth = rnd() * TAU;
        let flowers = self.flowering();
        let fern = self.pinnae() > 0;
        // Understorey plants are sheltered from gusts, particularly
        // broad low leaves. Keep the same phase and bend profile.
        let shelter = match herb {
            Herb::Rosette => 0.64,
            Herb::Fern | Herb::Sedge => 0.82,
            _ => 1.,
        };
        let mut culm: Option<Culm> = None;
        for blade in 0..self.blades() {
            // Two ranks along the upper stem instead of a bare spike
            // emerging from a basal fan. Keep the same random stream
            // when an oat is too young to carry an ear.
            let support = culm.filter(|_| blade <= 2);
            let flag = support.is_some();
            let turn = if flag { TAU * 0.5 } else { 2.399_963 };
            let dir = radial(azimuth + blade as f32 * turn + (rnd() - 0.5) * 0.88);
            let vigor_band = match herb {
                Herb::Rosette => 0.011,
                Herb::Fern => 0.025,
                Herb::Reed => 0.042,
                Herb::Fescue => 0.051,
                _ => 0.095,
            };
            let center = root + dir.xz() * (rnd() * vigor_band);
            let taper = match blade {
                0 => 1.,
                1 => (1. - drift).max(0.003),
                _ => smooth((Self::REACH[blade - 1] - lod) / 3.).max(0.006),
            };
            // Flower stems stand clear of basal leaves. Older leaves bow
            // outward, with the youngest shoots still close to vertical.
            let stalk = blade == 0 && flowers;
            let grain = stalk && herb != Herb::Flower;
            // The outermost blades are older. Several bow into thatch
            // underneath the still-green inner leaves. Stagger the dry
            // layer by tuft so it does not form a shelf across the field.
            let mature = if broad {
                smooth(blade as f32 * 0.20)
            } else {
                smooth((blade as f32 - 3.5) * 0.23)
            };
            let old = if broad || herb == Herb::Reed {
                0.
            } else {
                mature * (0.33 + 0.67 * ((seed >> 8) & 255) as f32 / 255.)
            };
            let height = match herb {
                Herb::Flower if stalk => 1.32,
                Herb::Flower => 0.51,
                Herb::Rosette => 0.90 + 0.13 * mature,
                Herb::Fern => 1.17 - 0.54 * mature,
                _ if stalk => 1.21,
                _ if flag => {
                    if blade == 1 {
                        0.79
                    } else {
                        0.57
                    }
                }
                _ => 1. - 0.25 * old,
            };
            let mut len = extent * height * (0.63 + rnd() * 0.66) * (0.55 + 0.45 * taper);
            if let Some(stem) = support {
                len = len.min(stem.length * if blade == 1 { 0.74 } else { 0.48 });
            }
            let side = dir.xz().perp();
            // Preserve leaf area where curled blades turn edge-on. The
            // narrowest grasses fan out at their feet, leaving the taller
            // culms slender. No additional tufts or change to seed order.
            let fine = if broad {
                1.
            } else if stalk {
                1. - 0.21 * detail
            } else if matches!(herb, Herb::Oat | Herb::Fescue) {
                1. + (0.035 + 0.13 * mature) * detail
            } else {
                1. - 0.075 * detail
            };
            let proxy = if blade == 0 { 1. + 0.62 * drift } else { 1. };
            let radius = (0.008 + 0.011 * rnd()) * (width * taper * fine * proxy);
            let strength = if blade < 3 || broad { outer } else { inner };
            let fold = if stalk {
                if grain {
                    0.48 + 0.13 * (1. - strength)
                } else {
                    0.41
                }
            } else if broad {
                0.28 + 0.72 * (1. - strength)
            } else {
                1.
            };
            let span = side * (radius * fold);
            let arc = match herb {
                Herb::Fern => curve * (1. - 0.72 * mature),
                _ if stalk => 0.23,
                _ if flag => 1.04,
                _ => curve,
            };
            let coil = if herb == Herb::Fern {
                smooth((blade as f32 - 3.) * 0.5) * detail
            } else {
                0.
            };
            let lean = match herb {
                Herb::Rosette => 0.45 + 0.29 * mature,
                Herb::Fern => 0.55 - 0.49 * mature - 0.24 * coil,
                _ if flag => 0.67,
                _ => 0.14 + 0.023 * blade as f32 + 0.46 * old + detail * mature * 0.14,
            };
            let bend =
                (dir * (lean + rnd() * 0.54) * arc + Vec3::X * (0.09 + moisture * 0.19)) * len;
            let phase = rnd();
            let light = 1.22 + rnd() * 0.55;
            let (a, spread, left, right, anchor) = if let Some(stem) = support {
                let (l, r, uv) = stem.collar(mesh, blade == 2, side, taper);
                ((l + r) * 0.5, (r - l) * 0.5, l, r, uv)
            } else {
                let Some((a, spread)) = blade_base(ground, center, span) else {
                    continue;
                };
                (a, spread, a - spread, a + spread, Vec2::new(0., phase))
            };
            // A basal rosette lies close to the soil. Fronds unfold in
            // a more upright crown, with older leaves arching outward.
            let rise = match herb {
                Herb::Rosette => 0.77 - 0.47 * mature - 0.25 * phase,
                Herb::Fern => 0.94 - (0.43 - 0.29 * mature) * phase - 0.17 * coil,
                Herb::Reed if flag => 0.22 - 0.39 * phase,
                Herb::Oat if flag => 0.42 - 0.43 * phase,
                _ => (1. - 0.31 * arc.min(1.) * phase) * (1. - old * 0.86),
            };
            let mut top = a + Vec3::Y * (len * rise) + bend;
            let mut response = anchor.x.powi(2) + len * 1.85;
            // As each collar merges into the node below, stretch its
            // blade back toward the same silhouette. A distant shoot
            // thus retains its height with no free-floating foliage.
            if let Some(stem) = support {
                let root = (Vec3::from_array(mesh.positions[stem.root])
                    + Vec3::from_array(mesh.positions[stem.root + 1]))
                    * 0.5;
                let tip = Vec3::from_array(mesh.positions[stem.tip]);
                let dropped =
                    0.64 * (1. - outer) + if blade == 2 { 0.18 * (1. - detail) } else { 0. };
                top += (tip - root) * dropped;
                response += mesh.uv[stem.tip][0].powi(2) * dropped;
            }
            // Sample the actual triangle under an uphill, low blade.
            // Leave erect shoots alone. The clearance vanishes with
            // vigour, so fading grass cannot float above the soil.
            let gap = (len * 0.085).min(0.036);
            if !stalk
                && (top.y - a.y - 0.012 - gap).max(0.).powi(2) < 0.50 * bend.length_squared()
                && let Some(y) = contact(ground, top.xz())
            {
                top.y = top.y.max(y + gap);
            }
            // The wind shader squares flex. Limit tip deflection in proportion
            // to length, including short shoots fading at a stand's edge.
            let flex = response.min(1.).sqrt() * shelter;
            let uv = Vec2::new(flex, anchor.y);
            // Senescence starts at the leaf tip. Retain a few pale,
            // curled blades at the base even in a green stand.
            let senescence = smooth((phase + 0.20 * straw - 0.84) / 0.23).max(old);
            let tip = (tint * light).lerp(Vec3::new(0.42, 0.283, 0.076), senescence);
            let base = tint.lerp(Vec3::new(0.204, 0.106, 0.035), senescence * 0.84)
                * (0.33 + 0.17 * f32::from(broad));
            let j = mesh.positions.len() as u32;
            // This opaque material can carry the transverse coordinate in
            // vertex alpha. Codes 245–254 are reserved for a flower's
            // radial profile, and 255 for grain heads.
            let base = if flag { tint * 0.83 } else { base };
            mesh.vertex(left, base.extend(0.125).to_array(), anchor);
            mesh.vertex(right, (base * 1.3).extend(0.875).to_array(), anchor);
            let mut point = |v: Vec3, color: Vec3, weight: f32, across: f32| {
                // For a flag leaf the lower edge shares the culm's
                // motion, rather than falling still like a soil root.
                let bend = if flag {
                    anchor.x.powi(2).lerp(flex.powi(2), weight.powi(2)).sqrt()
                } else {
                    flex * weight
                };
                mesh.vertex(
                    v,
                    color.extend(across).to_array(),
                    Vec2::new(bend, anchor.y),
                );
            };
            if strength > 0. {
                // The joint starts on the straight silhouette and gradually
                // takes the weight of a drooping blade. Its wind response
                // is linear at the transition, then stiffens at the base.
                // Move the first bend down the blade as the upper bend
                // takes over. Both approach a quadratic arc up close.
                let near = if blade < 3 || broad { detail } else { 0. };
                let bow = match herb {
                    Herb::Rosette => 0.053 + 0.079 * phase,
                    Herb::Sedge => 0.089 + 0.15 * phase,
                    Herb::Fescue => 0.061 + 0.125 * phase,
                    _ if flag => 0.114 + 0.072 * phase,
                    _ => 0.084 + phase * 0.175,
                };
                let droop = len * arc * bow * (1. - old * 0.29);
                let twist = (phase - 0.5) * (0.43 + 0.17 * moisture);
                let skew = Vec3::new(side.x, 0., side.y) * (twist * len);
                // Sample a single bow rather than bending successive
                // sections in unrelated directions. Its offset profile
                // is t(1-t), scaled to one at the primary knee.
                let sweep = if flag { 0.072 } else { 0.13 };
                let arch = Vec3::Y * droop - bend * sweep + skew * 0.21;
                // A grain-bearing stem collapses its joint toward the
                // preceding one. The attached leaves then inherit the
                // surviving edge instead of sampling a virtual midpoint.
                let pivot = (0.64 - near * 0.23)
                    * if grain {
                        strength.max(MIN_NODE_BLEND)
                    } else {
                        1.
                    };
                let knee =
                    a.lerp(top, pivot) + (Vec3::Y * droop - bend * 0.216 + skew * 0.34) * strength;
                // The youngest shoot folds back over its own apex. Fade
                // the hook with the upper joint, not the whole clump.
                let knee = if coil > 0. {
                    knee + (dir * 0.24 + Vec3::Y * 0.21) * (coil * len)
                } else {
                    knee
                };
                // Broad leaves swell away from a narrow petiole, while
                // grasses twist about their midrib as the blade unrolls.
                let breadth = match herb {
                    Herb::Rosette => 1.10 + 0.16 * mature,
                    Herb::Fern => 0.73 - (0.36 - 0.18 * mature) * near,
                    _ if stalk => 0.32,
                    _ if flag => 1.20,
                    Herb::Sedge => 0.93,
                    Herb::Fescue => 0.68,
                    _ => 0.78,
                };
                let camber = if stalk { 0.18 } else { 0.86 };
                let boundary = if grain { spread } else { spread * 0.36 };
                let blade_width = boundary.lerp(
                    (Vec3::new(side.x, 0., side.y) * breadth + Vec3::Y * ((phase - 0.5) * camber))
                        * radius,
                    strength,
                );
                let knee_flex = if grain {
                    strength.sqrt() * (0.62 - 0.19 * near)
                } else {
                    0.8 - 0.18 * strength - 0.19 * near
                };
                let colored = tint.lerp(tip, 0.32 + old * 0.46);
                let shaded = base.lerp(tip, pivot).lerp(colored * 0.79, strength);
                let lit = (base * 1.3).lerp(tip, pivot).lerp(colored * 1.03, strength);
                let across = if grain {
                    0.375
                } else {
                    0.375 * (0.36 + strength * 0.64)
                };
                // A dry sheath wraps the three intermediate culms. When
                // retreating, flatten it onto the old segment and retain
                // its interpolated wind displacement and pigment.
                if !broad && (3..6).contains(&blade) {
                    // Insert at t=0.46*0.64. The straight interpolation
                    // already carries 0.46 of the normalized bow.
                    const NODE: f32 = 0.46;
                    let stem = a.lerp(knee, NODE) + arch * (0.442 * inner);
                    let rind = spread.lerp(blade_width, NODE) * (1. + 0.14 * inner);
                    let collar =
                        Vec3::new(0.176, 0.121, 0.044).lerp(tint * 0.82, 0.83 - 0.52 * senescence);
                    let weight = knee_flex * NODE.sqrt();
                    let band = 0.375 + (across - 0.375) * NODE;
                    point(
                        stem - rind,
                        base.lerp(shaded, NODE).lerp(collar * 0.70, inner),
                        weight,
                        0.5 - band,
                    );
                    point(
                        stem + rind,
                        (base * 1.3).lerp(lit, NODE).lerp(collar * 1.08, inner),
                        weight,
                        0.5 + band,
                    );
                }
                point(knee - blade_width, shaded, knee_flex, 0.5 - across);
                point(knee + blade_width, lit, knee_flex, 0.5 + across);
                if near > 0. {
                    let t = if grain {
                        0.5 * detail.max(MIN_NODE_BLEND)
                    } else {
                        0.5
                    };
                    let joint = knee.lerp(top, t) + arch * (0.36 * detail);
                    let joint = if coil > 0. {
                        joint + (dir * 0.032 + Vec3::Y * 0.286) * (coil * len)
                    } else {
                        joint
                    };
                    let roll = (Vec3::Y * twist + dir * (twist * 0.73))
                        * (radius * detail * if stalk { 0.18 } else { 1. });
                    let fill = match herb {
                        Herb::Rosette => 0.49,
                        Herb::Fescue => 0.15,
                        Herb::Tussock => 0.33,
                        _ => 0.27,
                    };
                    let rim = blade_width * (1. - t + fill * detail) - roll;
                    let weight = knee_flex.powi(2).lerp(1., t).sqrt() - 0.06 * detail;
                    let width = 0.375 * (1. - t + 0.5 * detail);
                    point(joint - rim, shaded.lerp(tip, t), weight, 0.5 - width);
                    point(joint + rim, lit.lerp(tip, t), weight, 0.5 + width);
                    if curl > 0. && !broad && !stalk {
                        // Split the terminal segment at its exact midpoint
                        // before curling. This keeps both its projected area
                        // and the squared displacement continuous at range.
                        let end = joint.lerp(top, 0.5) + arch * (0.09 * curl);
                        let span = rim * (0.5 + 0.06 * curl) - roll * (0.27 * curl);
                        let flex = ((weight * weight + 1.) * 0.5).sqrt();
                        let w = width * (0.5 + 0.5 * curl);
                        point(end - span, shaded.lerp(tip, 0.75), flex, 0.5 - w);
                        point(end + span, lit.lerp(tip, 0.75), flex, 0.5 + w);
                    }
                }
            }
            point(top, tip, 1., 0.5);
            let end = mesh.positions.len() as u32 - 1;
            if herb == Herb::Rosette && curl > 0. {
                // Add a recessed vein and two raised margins without
                // changing the outline. At the threshold both inserted
                // points fall on the original shared edges.
                let m = end + 1;
                let n = end + 2;
                for (i, k) in [(j + 2, 1.), (j + 4, 0.74)] {
                    let i = i as usize;
                    let center = (Vec3::from_array(mesh.positions[i])
                        + Vec3::from_array(mesh.positions[i + 1]))
                        * 0.5;
                    let color = (Vec4::from_array(mesh.colors[i])
                        + Vec4::from_array(mesh.colors[i + 1]))
                        * 0.5;
                    let vein = color.truncate() * (1. + 0.12 * curl)
                        + Vec3::new(0.032, 0.037, 0.005) * curl;
                    mesh.vertex(
                        center - Vec3::Y * (0.31 * curl * k * radius),
                        vein.extend(0.5).to_array(),
                        Vec2::from_array(mesh.uv[i]),
                    );
                }
                mesh.idx.extend([
                    j,
                    j + 1,
                    j + 2,
                    j + 2,
                    j + 1,
                    m,
                    m,
                    j + 1,
                    j + 3,
                    j + 2,
                    m,
                    j + 4,
                    m,
                    j + 3,
                    j + 4,
                    j + 4,
                    j + 3,
                    n,
                    n,
                    j + 3,
                    j + 5,
                    j + 4,
                    n,
                    end,
                    n,
                    j + 5,
                    end,
                ]);
            } else {
                let mut u = j;
                while u + 2 < end {
                    mesh.idx.extend([u, u + 1, u + 2, u + 2, u + 1, u + 3]);
                    u += 2;
                }
                mesh.idx.extend([u, u + 1, end]);
            }
            if fern
                && let Some(&pairs) = FROND_PAIRS.get(blade)
                && pairs > 0
            {
                // Reuse the generated joint positions and their exact flex.
                // The second bend, if present, subdivides only the distal half.
                Frond {
                    first: j,
                    end,
                    dir,
                    tint,
                    phase,
                    size: len * outer,
                }
                .leaflets(mesh, pairs);
            }
            if grain {
                culm = Some(Culm {
                    root: j as usize,
                    tip: end as usize,
                    length: len,
                });
            }
            if stalk && lod < 22. {
                let mut flower = Head {
                    mesh,
                    top,
                    uv,
                    dir,
                    detail,
                };
                // Below a millimetre, small triangles collapse at alpine elevations.
                let scale = vigor * smooth((22. - lod) / 8.);
                if herb == Herb::Flower {
                    flower.bloom(self.corolla(), scale.max(0.022));
                } else {
                    flower.grains(tint, len, scale.max(0.05), herb == Herb::Reed);
                }
                if detail > 0. {
                    flower.stem(j, tint, radius, herb == Herb::Flower);
                }
            }
        }
    }

    // A separate population collects in the bare gaps between shade plants.
    // Each curled leaf has its midrib pressed into the soil and raised
    // margins. Fallen leaves use no wind displacement.
    fn litter_sides(self) -> usize {
        if self.lod < DETAIL_RANGE {
            2 * LITTER_SIDES
        } else {
            LITTER_SIDES
        }
    }

    fn litter(self, mesh: &mut Batch, ground: &Batch, vigor: f32) {
        let mut rnd = fate(self.seed);
        let mut lobes = fate(self.seed ^ 0xba22_b897);
        let detail = smooth((DETAIL_RANGE - self.lod) / 3.);
        let mut damage = fate(self.seed ^ 0x2867_b9df);
        let soaked = smooth((self.moisture - self.dry + 0.46) / 0.97);
        for _ in 0..LITTER_LEAVES {
            let axis = radial(rnd() * TAU).xz();
            let side = axis.perp();
            let q = self.root + Vec2::new(rnd() - 0.5, rnd() - 0.5) * 0.34;
            let len = (0.038 + 0.069 * rnd()) * vigor;
            // Narrow blades roll along the midrib. Waterlogged leaves
            // relax toward the ground and darken as they decompose.
            let broad = rnd();
            let width = (0.19 + 0.38 * broad) * len;
            let curl = (0.14 + 0.17 * rnd() - 0.06 * broad) * (1. - 0.45 * soaked);
            let age = rnd();
            // A dry broadleaf browns in place. Only the open-pasture
            // population forms straw. Aged leaves in damp hollows keep
            // a dark leathery centre beneath their curled margins.
            let bleached = (1. - soaked) * smooth((self.dry - 0.23) / 0.52);
            let tint = Vec3::new(0.31, 0.173, 0.049)
                .lerp(Vec3::new(0.41, 0.234, 0.096), bleached)
                .lerp(
                    Vec3::new(0.083, 0.037, 0.013),
                    age.sqrt() * (1. - 0.27 * bleached),
                )
                .lerp(Vec3::new(0.040, 0.031, 0.012), soaked * age * 0.81);
            let roll = (damage() - 0.5) * (1.13 - 0.52 * broad);
            let tear = damage().powi(4);
            let shoulder = 0.36 - broad * 0.26;
            let Some(y) = contact(ground, q) else {
                continue;
            };
            let first = mesh.positions.len() as u32;
            mesh.vertex(
                Vec3::new(q.x, y, q.y),
                (tint * 0.69).extend(0.5).to_array(),
                Vec2::new(0., 0.22),
            );
            let points: [(f32, f32, f32, f32); LITTER_SIDES] = [
                (1. - 0.37 * tear, 0., 0.51, 1.21),
                (shoulder, 0.81 - 0.49 * tear, 0.92, 0.79),
                (-0.40, 1., 0.51, 0.93),
                (-0.77, 0., 0.26, 0.62),
                (-0.35, -0.83, 1., 1.14),
                (shoulder - 0.06, -0.91, 0.66, 0.91),
            ];
            // The second UV component is available on rigid litter.
            // Keep the same six landmarks and pigment at every LOD.
            let corners = points.map(|(along, across, k, light)| {
                let p = q + axis * (along * len) + side * (width * across);
                let z = contact(ground, p).unwrap_or(y) + len * curl * k * (1. + roll * across);
                (
                    Vec3::new(p.x, z, p.y),
                    (tint * light).extend(0.5 + across * 0.4),
                    0.22 + 0.18 * along,
                )
            });
            let n = self.litter_sides();
            for (i, (a, ca, va)) in corners.iter().copied().enumerate() {
                mesh.vertex(a, ca.to_array(), Vec2::new(0., va));
                if n > LITTER_SIDES {
                    let (b, cb, vb) = corners[(i + 1) % LITTER_SIDES];
                    let mid = (a + b) * 0.5;
                    let p = q + (mid.xz() - q) * (1. + detail * (0.13 - 0.48 * lobes().powi(3)));
                    let h = contact(ground, p).unwrap_or(y) + len * curl * (0.26 + 0.82 * lobes());
                    let z = mid.y + (h - mid.y) * detail;
                    mesh.vertex(
                        Vec3::new(p.x, z, p.y),
                        ((ca + cb) * 0.5).to_array(),
                        Vec2::new(0., (va + vb) * 0.5),
                    );
                }
            }
            for i in 0..n as u32 {
                mesh.idx
                    .extend([first, first + (i + 1) % n as u32 + 1, first + i + 1]);
            }
        }
    }
}

struct Frond {
    first: u32,
    end: u32,
    dir: Vec3,
    tint: Vec3,
    phase: f32,
    size: f32,
}

impl Frond {
    fn leaflets(&self, mesh: &mut Batch, pairs: usize) {
        // Interpolate squared wind weights, since displacement is quadratic
        // in flex. The upper pairs follow the drooping part of the frond.
        let node = |i: u32| {
            let a = i as usize;
            let b = (i + 1).min(self.end) as usize;
            let l = Vec3::from_array(mesh.positions[a]);
            let r = Vec3::from_array(mesh.positions[b]);
            (((l + r) * 0.5).extend(mesh.uv[a][0].powi(2)), (r - l) * 0.5)
        };
        let [base, knee, tip] = [self.first, self.first + 2, self.end].map(node);
        let bend = if self.end == self.first + 6 {
            node(self.first + 4)
        } else {
            (knee.0.lerp(tip.0, 0.5), knee.1 * 0.5)
        };
        let side = self.dir.cross(Vec3::Y);
        // Twisted ribbons are pairs of triangles, not bilinear patches.
        // A line between their section centres can leave the surface.
        // Intersect the two triangles at the centre's lateral coordinate.
        // The smaller ratio chooses the side of the shared diagonal.
        let socket = |(a, u): (Vec4, Vec3), (b, v): (Vec4, Vec3), t: f32| {
            let left = u.dot(side).max(1e-7);
            let right = v.dot(side).max(1e-7);
            let correction = (u * right - v * left) * (t / left).min((1. - t) / right);
            a.lerp(b, t) + correction.extend(0.)
        };
        for i in 0..pairs {
            let rank = (i as f32 + 0.5) / pairs as f32;
            let t = 0.46 + 2.23 * rank;
            for sign in [-1., 1.] {
                // Stagger paired pinnae about the frond rather than
                // repeating the same comb on every fern. The shared
                // phase is stable through stand rebuilds and LOD swaps.
                let (twist, reach) = (self.phase * TAU + 2.40 * i as f32 + sign).sin_cos();
                let t = t + sign * (0.027 + 0.016 * twist);
                let p = if t < 1. {
                    socket(base, knee, t)
                } else if t < 2. {
                    socket(knee, bend, t - 1.)
                } else {
                    // A single terminal triangle tapers from the
                    // midpoint of its basal edge to the last vertex.
                    bend.0.lerp(tip.0, t - 2.)
                };
                let uv = Vec2::new(p.w.sqrt(), self.phase);
                let size = (self.size * (1.08 - 0.74 * rank * rank)).max(0.0028);
                let up = 0.14 - 0.21 * rank + sign * 0.031 + 0.044 * twist;
                let axis = (side * (sign * (0.32 + 0.041 * reach))
                    + self.dir * (0.14 + 0.14 * rank + 0.032 * twist)
                    + Vec3::Y * up)
                    * size;
                let width = (self.dir + Vec3::Y * (up * 2.9 + 0.15 * reach)) * (size * 0.096);
                let root = p.truncate();
                let mid = root + axis * (0.44 + 0.069 * twist) + Vec3::Y * (size * 0.049);
                let j = mesh.positions.len() as u32;
                for (point, light, across) in [
                    (root, 0.58, 0.5),
                    (mid - width, 0.75 + rank * 0.14, 0.125),
                    (mid + width, 1.03 + 0.12 * reach, 0.875),
                    (root + axis, 1.38 + up, 0.5),
                ] {
                    mesh.vertex(point, (self.tint * light).extend(across).to_array(), uv);
                }
                mesh.idx.extend([j, j + 1, j + 2, j + 2, j + 1, j + 3]);
            }
        }
    }
}

// Keep a sliver of collar separation until its vertices retire. At
// elevations over 2 km, neighbouring f32 heights are 0.24 mm apart.
const MIN_NODE_BLEND: f32 = 0.004;
const SPIKELETS: usize = 6;

struct Corolla {
    lobes: u32,
    pigment: Vec3,
    depth: f32,
    disc: f32,
}

// Florets move with their stem. Both levels start at precisely the same
// painted point on the tip, and have the same footprint where they meet.
struct Head<'a> {
    mesh: &'a mut Batch,
    top: Vec3,
    uv: Vec2,
    dir: Vec3,
    detail: f32,
}

impl Head<'_> {
    // Keep the ear or flower supported when the blade is edge-on. A second
    // ribbon follows the same bends and wind weights. It starts at a single
    // embedded root and ends with a narrow, untapered neck under the cup.
    fn stem(&mut self, root: u32, tint: Vec3, radius: f32, flower: bool) {
        let first = self.mesh.positions.len() as u32;
        let mid = |mesh: &Batch, i: u32| {
            let p = |j: u32| Vec3::from_array(mesh.positions[j as usize]);
            (p(i) + p(i + 1)) * 0.5
        };
        let spread = self.dir * (radius * 0.40 * self.detail.max(0.012));
        self.mesh.vertex(
            mid(self.mesh, root),
            (tint * 0.32).extend(0.5).to_array(),
            Vec2::new(0., self.uv.y),
        );
        for i in 1..=3 {
            let j = root + i * 2;
            // End the crossing ribbon below a tilted pollen dome.
            // Only the tapered central blade touches its exact apex.
            let center = if i < 3 {
                mid(self.mesh, j)
            } else if flower {
                self.top - Vec3::Y * (radius * self.detail * 0.79)
            } else {
                self.top
            };
            let uv = Vec2::from_array(self.mesh.uv[j as usize]);
            let color = tint * (0.56 + i as f32 * 0.21);
            for sign in [-1., 1.] {
                self.mesh.vertex(
                    center + spread * sign,
                    color.extend(0.5 + sign * 0.375).to_array(),
                    uv,
                );
            }
        }
        self.mesh.idx.extend([first, first + 1, first + 2]);
        for j in [first + 1, first + 3] {
            self.mesh.idx.extend([j, j + 2, j + 1, j + 1, j + 2, j + 3]);
        }
    }

    fn bloom(&mut self, style: Corolla, scale: f32) {
        let Corolla {
            lobes,
            pigment: petal,
            depth,
            disc,
        } = style;
        // Round buttercup, six-sided cup and the narrow rays of a
        // composite flower. Profile = notch depth, reach, shoulder,
        // shoulder extension, upward flare and height of pollen dome.
        let (cut, length, shoulder, spread, flare, dome) = match lobes {
            5 => (0.25, 0.32, 0.24, 0.61, 0.095, 0.044),
            6 => (0.32, 0.29, 0.31, 0.38, 0.16, 0.028),
            _ => (0.49, 0.19, 0.19, 0.78, -0.057, 0.084),
        };
        let center = Vec3::new(160., 72., 4.) / 255.;
        let first = self.mesh.positions.len() as u32;
        // Keep one phase and flex across the flower. The last ten
        // non-white alpha codes of the opaque meadow are enough for
        // the radial coordinate after interpolation in foliage.wesl.
        let profile = |r: f32| (245. + 9. * r) / 255.;
        self.mesh
            .vertex(self.top, center.extend(profile(0.)).to_array(), self.uv);
        let radius = scale * (0.017 + 0.019 * self.uv.y);
        let side = self.dir.cross(Vec3::Y);
        let rim = |i| {
            let (s, c) = (i as f32 * TAU / lobes as f32).sin_cos();
            self.top
                + (self.dir * c + side * s + Vec3::Y * (depth + (0.17 + 0.52 * self.uv.y) * s))
                    * radius
        };
        let d = self.detail;
        let mut a = rim(0);
        for i in 0..lobes {
            let b = rim((i + 1) % lobes);
            if d > 0. {
                // Recess the pollen rim relative to the stem tip to
                // form a raised centre. All added vertices land on the
                // coarse coloured fan as the lobes recede.
                let inner = self.top.lerp(a, disc) - Vec3::Y * (d * radius * (depth * disc + dome));
                let (tilt, reach) = (self.uv.y * TAU + i as f32 * 2.40).sin_cos();
                // A small amber-to-ochre tint gradient gives the shader
                // coordinates on the pollen disc without another UV or
                // perturbing the wind phase. The centre is code 160,72.
                let axis = (a - self.top).xz() / radius;
                let pollen = center + Vec3::new(44. * axis.x, 28. * axis.y, 2.) / 255.;
                let disc_color = center.lerp(petal, disc).lerp(pollen, d);
                let valley = 1. - (cut + 0.072 * tilt) * d;
                let notch = self.top.lerp(a, valley);
                let out = (a + b) * 0.5 - self.top;
                let lift = radius * (flare + 0.103 * tilt);
                let curl = out * (length + 0.085 * reach) + Vec3::Y * lift;
                let roll = Vec3::Y * (radius * 0.112 * reach);
                let vein = petal.lerp(Vec3::new(1., 0.86, 0.51), 0.21 * d);
                for (p, color, r) in [
                    (inner, disc_color, disc.lerp(1. / 3., d)),
                    (notch, petal * (1. - 0.48 * d), valley),
                    (
                        a.lerp(b, shoulder) + (curl * spread - roll) * d,
                        petal * (1. - (0.15 + 0.08 * tilt) * d),
                        1.,
                    ),
                    (a.lerp(b, 0.50) + curl * d, vein * (1. + 0.038 * d), 1.),
                    (
                        a.lerp(b, 1. - shoulder) + (curl * spread + roll) * d,
                        petal * (1. - d * (0.082 - 0.055 * tilt)),
                        1.,
                    ),
                ] {
                    self.mesh
                        .vertex(p, color.extend(profile(r)).to_array(), self.uv);
                }
                let j = first + 1 + 5 * i;
                let k = first + 1 + 5 * ((i + 1) % lobes);
                self.mesh.idx.extend([first, j, k]);
                self.mesh.idx.extend([j, j + 1, j + 2, j, j + 2, j + 3]);
                self.mesh
                    .idx
                    .extend([j, j + 3, k, k, j + 3, j + 4, k, j + 4, k + 1]);
            } else {
                self.mesh
                    .vertex(a, petal.extend(profile(1.)).to_array(), self.uv);
                self.mesh
                    .idx
                    .extend([first, first + i + 1, first + (i + 1) % lobes + 1]);
            }
            a = b;
        }
    }

    fn grains(&mut self, tint: Vec3, len: f32, scale: f32, reed: bool) {
        let side = self.dir.cross(Vec3::Y);
        let phase = self.uv.y;
        let bend = if reed { 0.14 } else { 0.42 };
        let axis = Vec3::Y + self.dir * (bend + phase * 0.23);
        let radius = scale * if reed { 0.021 } else { 0.010 };
        let ripe = if reed {
            Vec3::new(0.65, 0.46, 0.26)
        } else {
            Vec3::new(0.59, 0.41, 0.136)
        };
        let ink = tint.lerp(ripe, 0.59 + 0.23 * phase);
        let height = (len * (if reed { 0.20 } else { 0.33 }) * scale).max(0.001);
        let crown = self.top + axis * height;
        // The central ear takes over the projected area of the
        // individual grains as they withdraw. Reeds keep a dense core.
        let fill = if reed { 0.31 } else { 0.77 };
        let spread = side * (radius * (1. - fill * self.detail.powi(2)));
        let mid = self.top + axis * (height * 0.39);
        let first = self.mesh.positions.len() as u32;
        for (p, light) in [
            (self.top, 0.62),
            (mid - spread, 0.81),
            (mid + spread, 1.),
            (crown, 1.24),
        ] {
            self.mesh
                .vertex(p, (ink * light).extend(1.).to_array(), self.uv);
        }
        self.mesh
            .idx
            .extend([first, first + 1, first + 2, first + 2, first + 1, first + 3]);
        if self.detail == 0. {
            return;
        }
        // Stagger spikelets around the rachis so a plume never turns
        // edge-on as a single card. Lower oat spikelets bow at the
        // pedicel and hang under their own weight. Reed hairs stay erect.
        let size = self.detail.max(0.042);
        // Compute the terminal tangent before translation. Subtracting
        // two world-space vertices rounds away short awns on high ground.
        let length = (height * size).max(0.00165);
        for i in 0..SPIKELETS {
            let t = i as f32 / SPIKELETS as f32;
            let (s, c) = (phase * TAU + 2.399_963 * i as f32).sin_cos();
            let out = self.dir * c + side * s;
            let across = side * c - self.dir * s;
            let foot = self.top.lerp(crown, 0.069 + 0.84 * t);
            let openness = if reed { 0.226 } else { 0.421 };
            let outward = out * (openness * (1. - 0.53 * t + 0.11 * c));
            let axial = if reed {
                0.48 - 0.25 * t
            } else {
                0.146 + 0.02 * s
            };
            let limb = (outward + axis * axial) * length;
            let sag = if reed { 0.036 } else { 0.22 - 0.112 * t };
            let hull = limb * 0.61 + Vec3::Y * (sag * length);
            let wide = across * (radius * size * (0.53 - t * 0.21));
            let end = foot + limb;
            // Continue the *terminal* tangent, including the droop.
            // This also keeps each bristle beyond its glume, rather
            // than folding back over the blade as the panicle opens.
            let awn = (limb - hull) * (0.78 + 0.30 * c);
            let j = self.mesh.positions.len() as u32;
            for (p, light) in [
                (foot, 0.59),
                (foot + (hull - wide), 0.81 + 0.11 * s),
                (foot + (hull + wide), 1.20 + 0.12 * c),
                (end, 1.32),
                (foot + (limb + awn), 1.53),
            ] {
                self.mesh
                    .vertex(p, (ink * light).extend(1.).to_array(), self.uv);
            }
            self.mesh
                .idx
                .extend([j, j + 1, j + 2, j + 2, j + 1, j + 3, j + 2, j + 3, j + 4]);
        }
        let j = self.mesh.positions.len() as u32;
        let spine = (axis + side * (0.47 * phase - 0.23)) * length;
        for (p, light) in [
            (crown, 1.24),
            (
                crown + spine * 0.044 + self.dir * (radius * size * 0.30),
                1.11,
            ),
            (crown + spine * 0.146, 1.54),
        ] {
            self.mesh
                .vertex(p, (ink * light).extend(1.).to_array(), self.uv);
        }
        self.mesh.idx.extend([j, j + 1, j + 2]);
    }
}

// A walking refresh can move the patch five metres. Keep the inner
// joints on both sides of that handoff and recover the ordinary
// schedule over the next few metres, including in a crowded forest.
fn blade_lod(d: f32, pressure: f32, gene: f32) -> f32 {
    let shelter = (0.59 * d).min(3.4) * (1. - smooth((d - 4.) / 8.));
    let effective = d - shelter;
    (effective + (effective - 2.6).max(0.) * pressure * 1.20) * (0.72 + 0.54 * gene)
}

pub(super) fn grow(
    p: Position,
    ground: &Batch,
    climate: Climate,
    shade: &Shade,
    grove: &mut Grove,
) {
    let radius = p.radius();
    let mut tufts = Vec::with_capacity(21_000);
    // Where trees consume most of the triangle allowance, trade distant
    // stalk segments for a wider, less mobile footprint. Retain full
    // curvature at eye level and leave open grassland unchanged.
    let pressure = smooth((grove.triangles() as f32 - 90_000.) / 132_000.);
    let range = |v: f32| {
        let reach = 24. + 37. * v.powi(2);
        reach + (61. - reach) * (0.34 * pressure)
    };
    let site_reach = |seed| range(fate(seed ^ 0x494f_2f85)());
    scatter::<false>(p, 0.264, 61., 0, site_reach, |_, n, q, d, seed| {
        let mut rnd = fate(seed ^ 0x494f_2f85);
        let reach = range(rnd());
        if d > reach {
            return true;
        }
        let Some((y, soil)) =
            grid::plant_contact(ground, q).filter(|(h, _)| (2.4..3200.).contains(h))
        else {
            return true;
        };
        let world = n * radius;
        let dry = climate.aridity(world, y);
        // Shade can only suppress the grass. Avoid all canopy noise on
        // sites which cannot sustain this tuft even in an open clearing.
        let chance = rnd();
        let bank = bank::Bank::at(y, soil, dry);
        let light = climate.grass(y, dry, 0.);
        let debris = d < 18. && chance < 0.48 * bank.roots;
        // Even a fully grown bank cannot exceed this exposure.
        if light <= 0. || (!debris && chance >= light * 1.23 * bank.roots) {
            return true;
        }
        // A broad moisture gradient breaks into banks of tall grasses
        // and then into metre-scale patches of short turf or exposed soil.
        // Keep the two signals distinct: a flower colony can cross several
        // small openings without changing its colour or species.
        let moisture = (0.84 * noise(world / 3.5) + 0.55 * noise(world / 12.4)) as f32;
        let moisture = moisture.clamp(-1., 1.);
        let tuft = noise(world / 1.16) as f32;
        let stand = smooth((0.49 * moisture + tuft + 0.45) / 0.86);
        let exposure = (0.36 + 0.87 * stand) * bank.roots;
        if chance >= light * exposure && !debris {
            return true;
        }
        // Only surviving sites need two more triangle lookups for
        // their slope. Dry or shaded gaps need no footing probes.
        let Some((footing, grade2)) = footing_grade(ground, q, y, 0.31) else {
            return true;
        };
        let root = q * (1. + (f64::from(y) / radius) as f32);
        let habitat = shade.sample(root);
        let bank = bank.drain(grade2, moisture);
        let moisture = habitat.moisture(bank.moisture(moisture), dry);
        let cover = habitat.cover(climate.canopy(world, y, dry));
        // Bark and woody roots leave less space for live shoots. The
        // fallen population below can still settle between buttresses.
        let space = 1. - 0.88 * habitat.stem;
        let vigour = climate.grass(y, dry, cover) * space;
        // Colonies of low trefoils spread through shaded clearings.
        // Elsewhere a layer of last year's straw fills some bare seams.
        // The cover has a separate random stream so its outer edge
        // never changes the genes of a surviving grass plant.
        if d < 17. {
            let small_seed = seed ^ 0x8e0d_4767;
            let mut tiny = fate(small_seed);
            let range = tiny();
            let colony = smooth((moisture + 0.26) / 0.54) * (1. - smooth((dry - 0.40) / 0.23));
            let clover = (0.13 + 0.24 * cover) * colony * space;
            let dry_mat = 0.56 * smooth((dry - 0.39) / 0.33) * (1. - 0.72 * stand);
            // Exposed soil between the driest tussocks traps chips.
            let gravel = (0.04 + 0.16 * smooth((dry - 0.21) / 0.49)) * (1. - stand) * (1. - cover);
            let roll = tiny();
            // Walking can replace five metres of ground at a time.
            // Keep simplified clover beyond that handoff distance.
            let (herb, reach) = if roll < clover {
                (Herb::Trefoil, 14. + 3. * range)
            } else if roll < clover + dry_mat {
                (Herb::Thatch, 9.2 + 2.3 * range)
            } else {
                (Herb::Gravel, 9.5 + 3.5 * range)
            };
            if d < reach
                && roll < clover + dry_mat + gravel
                && fate(small_seed ^ 0x093d_326e)() < bank.floor(y)
            {
                let rank = d / reach;
                tufts.push(Tuft {
                    rank,
                    root,
                    lod: d,
                    moisture,
                    growth: if herb == Herb::Gravel {
                        0.74 + 0.26 * light
                    } else {
                        light
                    } * footing,
                    dry,
                    herb,
                    seed: small_seed,
                });
            }
        }
        if chance >= vigour * exposure * (1. - 0.16 * cover) {
            if debris && cover > 0.34 {
                let needles = habitat.needle_fall(seed);
                let herb = floor::debris(cover, stand, seed, needles, moisture, dry);
                let reach = if herb == Herb::Deadwood {
                    14. + 4. * rnd()
                } else {
                    9. + 9. * rnd()
                };
                let rank = d / reach;
                if rank < 1. {
                    tufts.push(Tuft {
                        rank,
                        root,
                        lod: d,
                        moisture,
                        growth: smooth((cover - 0.34) / 0.44),
                        dry,
                        herb,
                        seed,
                    });
                }
            }
            return true;
        }
        let growth = vigour.sqrt() * footing * smooth((y - 2.4) / 4.) * (0.49 + 0.64 * stand);
        if growth > 0.04 {
            let lod = blade_lod(d, pressure, rnd());
            let tolerance = fate(seed ^ 0xbbc1_97ae)();
            let upland = Herb::at(y, dry, cover, moisture, rnd(), tolerance);
            let herb = bank.herb(cover, seed, upland);
            // Wooded ground needs to retain the shape of broad leaves
            // beyond arm's reach. The far proxy pays for this tier.
            let lod = match herb {
                Herb::Rosette | Herb::Fern => lod * (1. - 0.30 * pressure),
                _ => lod,
            };
            // Compact plantain in exposed grass, larger leaves in shelter.
            // Bracken and sedges retain their silhouette under the trees.
            let shelter = smooth((cover - 0.23) / 0.52);
            let growth = growth
                * match herb {
                    Herb::Rosette => 0.61 + 0.86 * shelter,
                    Herb::Fern | Herb::Sedge => 1. + 0.36 * shelter,
                    _ => 1.,
                };
            tufts.push(Tuft {
                rank: d / reach,
                root,
                lod,
                moisture,
                growth,
                dry,
                herb,
                seed,
            });
        }
        true
    });
    tufts.sort_unstable_by(|a, b| a.rank.total_cmp(&b.rank).then_with(|| a.seed.cmp(&b.seed)));
    let mut left = MAX_MEADOW_TRIANGLES.min(MAX_TRIANGLES - grove.triangles());
    let mut vertices = 0;
    let mut indices = 0;
    let count = tufts
        .iter()
        .take_while(|t| {
            let (cost, count) = t.mesh_size();
            if cost > left {
                return false;
            }
            left -= cost;
            vertices += count;
            indices += 3 * cost;
            true
        })
        .count();
    let edge = tufts.get(count).map_or(1., |t| t.rank.max(1e-6));
    let mesh = &mut grove.solid;
    mesh.positions.reserve_exact(vertices);
    mesh.uv.reserve_exact(vertices);
    mesh.colors.reserve_exact(vertices);
    mesh.idx.reserve_exact(indices);
    for t in &tufts[..count] {
        t.emit(mesh, ground, edge);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_blade_corners_follow_the_slope_across_a_ring_seam() {
        let mut ground = grid::plane();
        for [x, y, z] in &mut ground.positions {
            *y = 12. + 0.59 * *x - 0.19 * *z - 0.42 * (*x - 15.).max(0.);
        }
        for lod in [0., 16., 24., 36.] {
            let t = Tuft {
                root: Vec2::new(15., 0.),
                rank: 0.27,
                lod,
                moisture: 0.31,
                growth: 1.,
                dry: 0.2,
                herb: Herb::Sedge,
                seed: 458,
            };
            let mut mesh = Batch::default();
            t.emit(&mut mesh, &ground, 1.);
            let mut roots = 0;
            for (p, uv) in mesh.positions.iter().zip(&mesh.uv) {
                if uv[0] == 0. {
                    let p = Vec3::from_array(*p);
                    let depth = contact(&ground, p.xz()).unwrap() - p.y;
                    assert!((0.0..0.02).contains(&depth), "{p:?} at depth {depth}");
                    roots += 1;
                }
            }
            assert_eq!(roots, 2 * t.blades());
        }
    }

    #[test]
    fn a_wide_blade_reaches_the_bottom_of_a_crease() {
        let mut ground = grid::plane();
        for [x, y, _] in &mut ground.positions {
            *y = 12. + 0.6 * x.abs();
        }
        let (base, span) = blade_base(&ground, Vec2::ZERO, Vec2::X * 0.05).unwrap();
        for p in [base - span, base, base + span] {
            assert!(p.y <= contact(&ground, p.xz()).unwrap());
        }
    }

    #[test]
    fn wildflowers_gather_in_swales_and_yield_to_reeds_and_shade() {
        assert_eq!(Herb::at(670., 0.53, 0., 0.67, 0.43, 0.5), Herb::Flower);
        assert_eq!(Herb::at(670., 0.53, 0., -0.43, 0.43, 0.5), Herb::Oat);
        assert_eq!(Herb::at(670., 0.53, 0., -0.43, 0.10, 0.5), Herb::Fescue);
        // Reed recruitment is now mixed across the bank, not forced
        // on every site below a contour. See bank's population tests.
        assert_eq!(Herb::at(7., 0.53, 0., 0.67, 0.43, 0.5), Herb::Flower);
        assert_eq!(Herb::at(670., 0.53, 0.8, 0.67, 0.43, 0.5), Herb::Sedge);
    }

    #[test]
    fn shade_and_drought_change_a_fraction_of_the_colony_at_a_time() {
        let spread = |h, dry, shade| {
            let mut n = [0_usize; 3];
            for seed in 0..4096 {
                let tolerance = fate(seed ^ 0xbbc1_97ae)();
                let herb = Herb::at(h, dry, shade, 0.28, 0.54, tolerance);
                let slot = match herb {
                    Herb::Sedge => 0,
                    Herb::Oat => 1,
                    Herb::Tussock => 2,
                    _ => panic!("unexpected plant {herb:?}"),
                };
                n[slot] += 1;
            }
            n
        };
        let edge = spread(170., 0.36, 0.48);
        assert!(edge[0] > 1760 && edge[1] > 1760);
        let dry = spread(170., 0.65, 0.15);
        assert!(dry[1] > 1760 && dry[2] > 1760);
        let high = spread(2150., 0.36, 0.15);
        assert!(high[1] > 1760 && high[2] > 1760);
        assert!(spread(2151., 0.36, 0.15)[2].abs_diff(high[2]) < 35);
        assert!(spread(170., 0.36, 0.481)[0].abs_diff(edge[0]) < 35);
    }

    #[test]
    fn fern_colonies_recede_on_dry_sites_and_leave_room_for_rosettes() {
        assert_eq!(Herb::at(610., 0.21, 0.79, 0.39, 0.18, 0.5), Herb::Fern);
        assert_eq!(Herb::at(610., 0.21, 0.79, 0.39, 0.73, 0.5), Herb::Rosette);
        assert_eq!(Herb::at(610., 0.21, 0.79, -0.5, 0.18, 0.5), Herb::Sedge);
        assert_eq!(Herb::at(610., 0.71, 0.79, 0.39, 0.18, 0.5), Herb::Sedge);
    }

    #[test]
    fn litter_rests_on_the_slope_and_fades_in_place() {
        let mut ground = grid::plane();
        for [x, y, z] in &mut ground.positions {
            *y = 23. + 0.47 * *x + 0.21 * *z;
        }
        let bed = |rank| {
            let t = Tuft {
                root: Vec2::new(0.03, -0.02),
                rank,
                lod: 4.,
                moisture: 0.3,
                growth: 1.,
                dry: 0.2,
                herb: Herb::Litter,
                seed: 443,
            };
            let mut mesh = Batch::default();
            t.emit(&mut mesh, &ground, 1.);
            assert_eq!(t.mesh_size(), (mesh.idx.len() / 3, mesh.positions.len()));
            assert!(
                mesh.uv
                    .iter()
                    .all(|uv| uv[0] == 0. && (0.03..=0.41).contains(&uv[1]))
            );
            mesh.positions
        };
        let full = bed(0.35);
        let fading = bed(0.91);
        for leaf in (0..full.len()).step_by(1 + 2 * LITTER_SIDES) {
            assert_eq!(full[leaf], fading[leaf]);
            let root = Vec3::from_array(full[leaf]);
            assert!(root.y <= contact(&ground, root.xz()).unwrap());
            for i in leaf + 1..=leaf + 2 * LITTER_SIDES {
                let p = Vec3::from_array(full[i]);
                assert!(p.y > contact(&ground, p.xz()).unwrap());
                assert!(Vec3::from_array(fading[i]).distance(root) < p.distance(root) * 0.2);
            }
        }
    }

    #[test]
    fn dry_straw_clearance_fades_with_its_length_on_slopes() {
        let mut ground = grid::plane();
        for [x, y, z] in &mut ground.positions {
            *y = 0.31 * *x - 0.42 * *z;
        }
        let sample = |growth| {
            let mut mesh = Batch::default();
            let tuft = Tuft {
                root: Vec2::ZERO,
                rank: 0.1,
                lod: 2.,
                moisture: 0.1,
                growth,
                dry: 0.8,
                herb: Herb::Thatch,
                seed: 443,
            };
            tuft.emit(&mut mesh, &ground, 1.);
            assert_eq!(mesh.positions.len(), tuft.mesh_size().1);
            mesh.positions
                .into_iter()
                .map(|p| {
                    let p = Vec3::from_array(p);
                    p.y - contact(&ground, p.xz()).unwrap()
                })
                .collect::<Vec<_>>()
        };
        for (full, fading) in sample(1.).into_iter().zip(sample(0.1)) {
            assert!((fading - full * 0.1).abs() < 1e-6);
        }
    }

    #[test]
    fn clover_keeps_the_main_stem_and_leaf_tips_across_the_handoff() {
        let ground = grid::plane();
        let sample = |lod| {
            let tuft = Tuft {
                root: Vec2::new(0.12, 0.07),
                rank: 0.42,
                lod,
                moisture: 0.48,
                growth: 1.,
                dry: 0.27,
                herb: Herb::Trefoil,
                seed: 2467,
            };
            let mut mesh = Batch::default();
            tuft.emit(&mut mesh, &ground, 1.);
            assert_eq!(tuft.mesh_size(), (mesh.idx.len() / 3, mesh.positions.len()));
            assert!(
                mesh.idx
                    .iter()
                    .all(|&i| (i as usize) < mesh.positions.len())
            );
            mesh
        };
        let near = sample(floor::TREFOIL_DETAIL - 0.001);
        let far = sample(floor::TREFOIL_DETAIL + 0.001);
        assert_eq!(near.positions[..3], far.positions[..3]);
        assert_eq!(near.uv[..3], far.uv[..3]);
        for k in 0..3 {
            for i in 0..2 {
                let p = Vec3::from_array(near.positions[4 + 5 * k + 2 * i]);
                let q = Vec3::from_array(far.positions[3 + 2 * k + i]);
                assert!(p.distance(q) < 0.0001);
            }
        }
        assert_eq!(far.idx.len() / 3, 4);
    }

    #[test]
    fn folded_ground_cover_is_rooted_and_shares_wind_across_leaflets() {
        let mut ground = grid::plane();
        for [x, y, z] in &mut ground.positions {
            *y = 228. + 0.32 * *x - 0.19 * *z;
        }
        for (herb, dry) in [
            (Herb::Trefoil, 0.27),
            (Herb::Thatch, 0.63),
            (Herb::Needles, 0.19),
        ] {
            for rank in [0.03, 0.75, 0.92] {
                let tuft = Tuft {
                    root: Vec2::new(0.12, 0.07),
                    rank,
                    lod: 4.,
                    moisture: 0.48,
                    growth: 1.,
                    dry,
                    herb,
                    seed: 2467,
                };
                let mut mesh = Batch::default();
                tuft.emit(&mut mesh, &ground, 1.);
                assert_eq!(tuft.mesh_size(), (mesh.idx.len() / 3, mesh.positions.len()));
                let step = if herb == Herb::Trefoil { 19 } else { 5 };
                for i in (0..mesh.positions.len()).step_by(step) {
                    for j in [i, i + 1] {
                        let p = Vec3::from_array(mesh.positions[j]);
                        assert!(p.y < contact(&ground, p.xz()).unwrap());
                        assert_eq!(mesh.uv[j][0], 0.);
                    }
                    if herb == Herb::Trefoil {
                        let center = mesh.uv[i + 2];
                        assert!(center[0] > 0.);
                        assert!(mesh.uv[i + 2..i + step - 1].iter().all(|uv| *uv == center));
                        assert_eq!(mesh.uv[i + step - 1], mesh.uv[i]);
                    } else {
                        assert!(mesh.uv[i..i + step].iter().all(|uv| *uv == [0., 0.]));
                    }
                }
            }
        }
    }

    #[test]
    fn fern_pairs_meet_the_rendered_ribbon_even_when_its_edges_twist() {
        let ground = grid::plane();
        for seed in 0..24 {
            for lod in [0., 3.1, 3.7] {
                let plant = Tuft {
                    root: Vec2::ZERO,
                    rank: 0.13,
                    lod,
                    moisture: 0.83,
                    growth: 1.,
                    dry: 0.14,
                    herb: Herb::Fern,
                    seed,
                };
                let mut mesh = Batch::default();
                plant.emit(&mut mesh, &ground, 1.);
                // Test every pair on the five fertile fronds against
                // the actual triangles, including the terminal one.
                for bend in [Vec3::ZERO, Vec3::new(0.074, -0.008, -0.043)] {
                    let pos = |i: usize| {
                        Vec3::from_array(mesh.positions[i]) + bend * mesh.uv[i][0].powi(2)
                    };
                    let mut first = 0;
                    let mut index = 0;
                    for pairs in FROND_PAIRS {
                        let stem = &mesh.idx[index..index + 15];
                        for i in (first + 7..first + 7 + 8 * pairs).step_by(4) {
                            let p = pos(i);
                            let touches = stem.as_chunks::<3>().0.iter().any(|tri| {
                                let [a, b, c] = tri.map(|k| pos(k as usize));
                                let n = (b - a).cross(c - a).normalize();
                                (p - a).dot(n).abs() < 0.00001
                                    && [(a, b), (b, c), (c, a)]
                                        .into_iter()
                                        .all(|(l, r)| (r - l).cross(p - l).dot(n) >= -0.000001)
                            });
                            assert!(touches, "seed {seed}, lod {lod}, leaf {i}");
                        }
                        first += 7 + 8 * pairs;
                        index += 15 + 12 * pairs;
                    }
                    assert_eq!(first, mesh.positions.len());
                    assert_eq!(index, mesh.idx.len());
                }
            }
        }
    }

    #[test]
    fn petals_do_not_turn_over_or_open_a_seam_when_the_corolla_folds() {
        for moisture in [0.23, 0.56, 0.91] {
            let style = || {
                Tuft {
                    root: Vec2::ZERO,
                    rank: 0.12,
                    lod: 1.,
                    moisture,
                    growth: 1.,
                    dry: 0.37,
                    herb: Herb::Flower,
                    seed: 32_768 << 16,
                }
                .corolla()
            };
            for k in 0..=24 {
                let phase = k as f32 / 24.;
                let uv = Vec2::new(0.72, phase);
                for detail in [0., 0.001, 0.25, 0.5, 0.75, 1.] {
                    let mut mesh = Batch::default();
                    let top = Vec3::new(2., 15., -3.);
                    let mut head = Head {
                        mesh: &mut mesh,
                        top,
                        uv,
                        dir: radial(phase * TAU),
                        detail,
                    };
                    head.bloom(style(), 1.);
                    let lobes = style().lobes as usize;
                    assert_eq!(mesh.positions[0], top.to_array());
                    assert!(mesh.uv.iter().all(|p| *p == uv.to_array()));
                    // Reproduce the Unorm8x4 fetch. Even an interpolated
                    // colour must select the flower path, not grain or blade.
                    let packed = |i: usize| mesh.colors[i].map(|v| (v * 255.).round());
                    for i in 0..mesh.colors.len() {
                        let side = packed(i)[3] / 255. - 0.5;
                        assert!((0.455..0.498).contains(&side));
                    }
                    assert_eq!(packed(0), [160., 72., 4., 245.]);
                    if detail == 1. {
                        for i in (1..mesh.colors.len()).step_by(5) {
                            let [r, g, _, alpha] = packed(i);
                            let axis = Vec2::new((r - 160.) / 44., (g - 72.) / 28.);
                            let radius = (0.017 + 0.019 * phase) * style().disc;
                            let actual = (Vec3::from_array(mesh.positions[i]) - top).xz() / radius;
                            assert_eq!(alpha, 248.);
                            assert!(axis.distance(actual) < 0.022);
                        }
                    }
                    assert_eq!(mesh.idx.len(), lobes * if detail > 0. { 18 } else { 3 });
                    for tri in mesh.idx.as_chunks::<3>().0 {
                        let [a, b, c] =
                            tri.map(|i| Vec3::from_array(mesh.positions[i as usize]).xz());
                        assert!(
                            (b - a).perp_dot(c - a) > 0.,
                            "{lobes} petals, phase {phase}, detail {detail}, {tri:?}"
                        );
                    }
                    if detail > 0. {
                        for i in 0..lobes {
                            // The final triangle shares the next notch,
                            // including the wrap back to the first lobe.
                            let notch = 2 + 5 * ((i + 1) % lobes);
                            assert_eq!(mesh.idx[i * 18 + 17] as usize, notch);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn near_panicles_keep_each_awn_attached_through_the_wind_cycle() {
        for herb in [Herb::Reed, Herb::Oat] {
            let tuft = Tuft {
                root: Vec2::ZERO,
                rank: 0.12,
                lod: 0.65,
                moisture: 0.59,
                growth: 1.,
                dry: 0.37,
                herb,
                seed: 5,
            };
            let mut mesh = Batch::default();
            tuft.emit(&mut mesh, &grid::plane(), 1.);
            let (_, vertices) = tuft.head_size();
            let stem = mesh.uv[6];
            assert_eq!(mesh.positions[6], mesh.positions[7]);
            let spine = 11 + SPIKELETS * 5;
            assert_eq!(spine + 3 + 7, 7 + vertices);
            assert!(mesh.uv[7..spine + 3].iter().all(|uv| *uv == stem));
            assert_eq!(mesh.positions[spine], mesh.positions[10]);
            let root = Vec3::from_array(mesh.positions[7]);
            let tip = Vec3::from_array(mesh.positions[10]);
            for i in (11..spine).step_by(5) {
                let p = Vec3::from_array(mesh.positions[i]);
                assert!((p - root).cross(tip - root).length() < 1e-6);
                assert!(p.y >= root.y && p.y <= tip.y);
                let [left, right, end, awn] =
                    [1, 2, 3, 4].map(|k| Vec3::from_array(mesh.positions[i + k]));
                let along = end - (left + right) * 0.5;
                assert!((awn - end).dot(along) > 0.);
                if i == 11 {
                    assert_eq!(awn.y > end.y, herb == Herb::Reed);
                }
            }
        }
    }

    #[test]
    fn flag_leaf_collars_use_the_culms_exact_positions_and_wind_samples() {
        let mut ground = grid::plane();
        for [x, h, z] in &mut ground.positions {
            *h = 1826. + 0.32 * *x - 0.16 * *z;
        }
        for herb in [Herb::Reed, Herb::Oat] {
            for lod in [0., 3.79, 4., 5.999, 6., 8., 10.999, 11., 16., 23.] {
                for seed in [5, 11, 315, 10206] {
                    let t = Tuft {
                        root: Vec2::new(0.11, 0.084),
                        rank: 0.2,
                        lod,
                        moisture: 0.42,
                        growth: 1.,
                        dry: 0.27,
                        herb,
                        seed,
                    };
                    let mut mesh = Batch::default();
                    t.emit(&mut mesh, &ground, 1.);
                    let tip = 2
                        + 2 * usize::from(lod < DETAIL_RANGE)
                        + 2 * usize::from(lod < CURVED_RANGE);
                    let first = tip + 1 + t.head_size().1;
                    let count = tip + 1 + 2 * usize::from(lod < CURL_RANGE);
                    for (flag, node) in [(first, 2), (first + count, 4)] {
                        let i = node.min(tip - 2);
                        for j in [flag, flag + 1] {
                            assert!(
                                [i, i + 1]
                                    .into_iter()
                                    .any(|k| mesh.positions[j] == mesh.positions[k]
                                        && mesh.uv[j] == mesh.uv[k])
                            );
                        }
                        assert_ne!(mesh.positions[flag], mesh.positions[flag + 1]);
                    }
                }
            }
        }
    }

    #[test]
    fn low_leaves_clear_a_steep_bank_without_moving_the_ground() {
        let mut ground = grid::plane();
        for [x, h, z] in &mut ground.positions {
            *h = 0.59 * (0.6 * *x - 0.8 * *z);
        }
        for herb in [
            Herb::Fern,
            Herb::Rosette,
            Herb::Sedge,
            Herb::Tussock,
            Herb::Fescue,
        ] {
            for i in 0..24 {
                let seed = scramble(i * 17);
                let t = Tuft {
                    root: Vec2::ZERO,
                    rank: 0.2,
                    lod: 0.,
                    moisture: 0.41,
                    growth: 1.,
                    dry: 0.27,
                    herb,
                    seed: seed - seed % 5,
                };
                let mut mesh = Batch::default();
                t.emit(&mut mesh, &ground, 1.);
                for (p, uv) in mesh.positions.iter().zip(mesh.uv) {
                    if uv[0] > 0.25 {
                        let p = Vec3::from_array(*p);
                        assert!(
                            p.y >= contact(&ground, p.xz()).unwrap() - 0.005,
                            "{herb:?} {seed} at {p:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn small_collars_and_awns_keep_area_at_alpine_elevations() {
        let mut ground = grid::plane();
        for [x, y, z] in &mut ground.positions {
            *y = 3200. + 0.47 * *x - 0.21 * *z;
        }
        for herb in [Herb::Reed, Herb::Oat] {
            for lod in [5.999, 10.999] {
                for seed in [5, 90, 145, 1_107_441_205, 2_266_830_875] {
                    let t = Tuft {
                        root: Vec2::new(26.5, 18.3),
                        rank: 0.925,
                        lod,
                        moisture: 0.41,
                        growth: 0.65,
                        dry: 0.33,
                        herb,
                        seed,
                    };
                    let mut mesh = Batch::default();
                    t.emit(&mut mesh, &ground, 1.);
                    assert_eq!(mesh.idx.len(), t.mesh_size().0 * 3);
                    for tri in mesh.idx.as_chunks::<3>().0 {
                        let [a, b, c] = tri.map(|i| Vec3::from_array(mesh.positions[i as usize]));
                        assert!(
                            (b - a).cross(c - a).length_squared() > 0.,
                            "{herb:?} lod={lod} seed={seed} at {tri:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn grass_keeps_inner_joints_during_a_whole_walking_refresh() {
        for pressure in [0., 0.5, 1.] {
            for gene in [0., 0.5, 1.] {
                assert!(blade_lod(5.1, pressure, gene) < CURL_RANGE);
                let mut previous = 0.;
                for i in 0..600 {
                    let lod = blade_lod(0.1 * i as f32, pressure, gene);
                    assert!(lod >= previous && lod - previous < 0.57);
                    previous = lod;
                }
            }
        }
    }

    #[test]
    fn blades_panicles_and_flowers_follow_the_same_budget_at_all_distances() {
        let ground = grid::plane();
        for herb in [
            Herb::Flower,
            Herb::Fescue,
            Herb::Reed,
            Herb::Oat,
            Herb::Tussock,
            Herb::Sedge,
            Herb::Rosette,
            Herb::Fern,
        ] {
            for lod in [
                0., 3.79, 3.8, 5., 8., 11.9, 12., 14., 20., 22., 23., 28., 35., 46.9, 47., 52.,
            ] {
                let t = Tuft {
                    rank: 0.21,
                    root: Vec2::ZERO,
                    lod,
                    moisture: 0.4,
                    growth: 1.,
                    dry: 0.2,
                    herb,
                    seed: 458,
                };
                let mut mesh = Batch::default();
                t.emit(&mut mesh, &ground, 1.);
                assert_eq!(t.mesh_size(), (mesh.idx.len() / 3, mesh.positions.len()));
                assert!(
                    mesh.colors
                        .iter()
                        .flatten()
                        .all(|v| (0.0..=1.0).contains(v))
                );
                assert!(
                    mesh.idx
                        .iter()
                        .all(|&j| (j as usize) < mesh.positions.len())
                );
            }
        }
    }

    // Measure the whole tuft on either side of every joint, leaf and
    // flower cut. The retained stem must not change lean as its head fades.
    #[test]
    fn leaf_area_and_main_stem_remain_continuous_at_lod_boundaries() {
        let ground = grid::plane();
        for herb in [
            Herb::Flower,
            Herb::Fescue,
            Herb::Reed,
            Herb::Oat,
            Herb::Tussock,
            Herb::Sedge,
            Herb::Rosette,
            Herb::Fern,
        ] {
            for (rank, seed) in (41..51)
                .map(|seed| (0.15, seed))
                .chain((51..61).map(|seed| (0.94, scramble(seed))))
            {
                let sample = |lod: f32| {
                    let tuft = Tuft {
                        rank,
                        root: Vec2::ZERO,
                        lod,
                        moisture: 0.4,
                        growth: 1.,
                        dry: 0.2,
                        herb,
                        seed,
                    };
                    let mut mesh = Batch::default();
                    tuft.emit(&mut mesh, &ground, 1.);
                    let area: f32 = mesh
                        .idx
                        .as_chunks::<3>()
                        .0
                        .iter()
                        .map(|tri| {
                            let [a, b, c] =
                                tri.map(|i| Vec3::from_array(mesh.positions[i as usize]));
                            (a - b).cross(a - c).length() * 0.5
                        })
                        .sum();
                    let extra = !tuft.flowering()
                        && !matches!(herb, Herb::Rosette | Herb::Fern)
                        && lod < CURL_RANGE;
                    let tip = 2
                        + 2 * usize::from(extra)
                        + 2 * usize::from(lod < CURVED_RANGE)
                        + 2 * usize::from(lod < DETAIL_RANGE);
                    (area, Vec3::from_array(mesh.positions[tip]), mesh.uv[tip])
                };
                for end in Tuft::REACH.into_iter().chain([
                    DETAIL_RANGE,
                    CURVED_RANGE,
                    INNER_RANGE,
                    CURL_RANGE,
                    22.,
                ]) {
                    let (a, p, uv) = sample(end - 0.001);
                    let (b, q, next_uv) = sample(end);
                    assert!((a - b).abs() < a * 0.015, "{herb:?} at {end}: {a} -> {b}");
                    assert!(p.distance(q) < 0.0001);
                    assert_eq!(uv, next_uv);
                }
            }
        }
    }

    #[test]
    fn short_shoots_get_less_wind_and_blossoms_stay_on_their_stems() {
        let ground = grid::plane();
        for herb in [Herb::Flower, Herb::Reed, Herb::Oat] {
            let tip_flex = |rank| {
                let tuft = Tuft {
                    rank,
                    root: Vec2::ZERO,
                    lod: 1.,
                    moisture: 0.42,
                    growth: 1.,
                    dry: 0.3,
                    herb,
                    seed: 5,
                };
                let mut mesh = Batch::default();
                tuft.emit(&mut mesh, &ground, 1.);
                let tip = mesh.uv[6];
                assert_eq!(mesh.positions[6], mesh.positions[7]);
                assert_eq!(tip, mesh.uv[7]);
                assert!(mesh.uv.iter().flatten().all(|x| (0.0..=1.0).contains(x)));
                assert!(mesh.uv[..=6].windows(2).all(|v| v[1][0] >= v[0][0]));
                tip[0]
            };
            assert!(tip_flex(0.91) < 0.66 * tip_flex(0.25));
        }
    }
}
