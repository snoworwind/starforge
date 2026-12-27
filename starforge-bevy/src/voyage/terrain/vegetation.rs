//! Earth vegetation. A spherical scatter lattice keeps plants at their geographic
//! coordinates as the terrain origin moves. Two shared meshes carry all
//! opaque meadow blades and textured tree geometry for the entire patch.
mod climate;
mod meadow;
mod trees;
use super::*;
use bevy::{
    image::{CompressedImageFormats, ImageSampler, ImageType, TextureError},
    pbr::{ExtendedMaterial, MaterialExtension},
    render::render_resource::AsBindGroup,
    shader::ShaderRef,
};
pub(super) use climate::Climate;
use trees::{Species, Tree};

#[derive(Asset, TypePath, AsBindGroup, Debug, Clone)]
pub(in crate::voyage) struct Wind {
    #[uniform(101)]
    pub(super) params: Vec4,
    #[uniform(102)]
    pub(super) sun: Vec4,
}

impl MaterialExtension for Wind {
    fn vertex_shader() -> ShaderRef {
        "voyage/surface/foliage.wesl".into()
    }
    fn fragment_shader() -> ShaderRef {
        "voyage/surface/foliage.wesl".into()
    }
    fn prepass_vertex_shader() -> ShaderRef {
        "voyage/surface/foliage_prepass.wesl".into()
    }
}

pub(in crate::voyage) type Foliage = ExtendedMaterial<StandardMaterial, Wind>;

pub(super) fn canopy_material(server: &AssetServer) -> Foliage {
    Foliage {
        base: StandardMaterial {
            base_color_texture: Some(
                server.add_async(async {
                    Ok::<_, TextureError>(planets::mips(atlas()?, true, false))
                }),
            ),
            alpha_mode: AlphaMode::Mask(0.31),
            cull_mode: None,
            double_sided: true,
            perceptual_roughness: 0.86,
            ..default()
        },
        extension: Wind {
            params: Vec4::new(0., 1., 1., 0.),
            sun: Vec4::new(0., 1., 0., 0.),
        },
    }
}

pub(super) fn meadow_material() -> Foliage {
    Foliage {
        base: StandardMaterial {
            double_sided: true,
            cull_mode: None,
            perceptual_roughness: 0.90,
            ..default()
        },
        extension: Wind {
            params: Vec4::new(0., 1., 0., 0.),
            sun: Vec4::new(0., 1., 0., 0.),
        },
    }
}

fn atlas() -> Result<Image, TextureError> {
    let load = |bytes: &'static [u8], srgb| {
        Image::from_buffer(
            bytes,
            ImageType::Extension("jpg"),
            CompressedImageFormats::empty(),
            srgb,
            ImageSampler::linear(),
            RenderAssetUsages::RENDER_WORLD,
        )
    };
    let mut atlas = load(
        include_bytes!("../../../assets/voyage/surface/fir_tree_01_diff.jpg"),
        true,
    )?;
    let mask = load(
        include_bytes!("../../../assets/voyage/surface/fir_tree_01_alpha.jpg"),
        false,
    )?;
    let width = atlas.width() as usize;
    let pixels = atlas.data.as_mut().unwrap().as_chunks_mut::<4>().0;
    for (texel, coverage) in pixels
        .iter_mut()
        .zip(mask.data.as_ref().unwrap().as_chunks::<4>().0)
    {
        texel[3] = coverage[0];
    }
    // Reuse two atlas windows for the surface of the 3D crown masses.
    // Perforations concentrate at the twig tips. Keep RGB under cutouts
    // so filtering a distant branch does not mix it with black gutters.
    for (broad, rect) in [(true, LEAVES), (false, NEEDLES)] {
        let [left, top, right, bottom] = rect.map(|x| (x * width as f32) as usize);
        for y in top..bottom {
            for x in left..right {
                let u = 2. * (x - left) as f64 / (right - left) as f64 - 1.;
                let v = 2. * (y - top) as f64 / (bottom - top) as f64 - 1.;
                let p = DVec3::new(
                    u,
                    if broad { v } else { 0.52 * v },
                    if broad { 5. } else { 13. },
                );
                let mass = noise(p * 5.);
                let tips = noise(p * 21.);
                let spray = noise(p * 66.);
                let grain =
                    hash(IVec3::new(x as i32, y as i32, 303)) as f64 / u32::MAX as f64 - 0.5;
                // A perforated branch silhouette must survive minification.
                // Preserve a denser midrib while breaking up even the centre
                // of a spray. The crown uses several overlapping layers.
                let edge = if broad {
                    0.19 - (u * u + v * v) * 0.36
                } else {
                    let rib = (v * 49. + 7. * u.abs() + 4. * tips + mass * 3.).sin();
                    0.105 - 0.21 * u.abs() + 0.115 * rib
                };
                let coverage =
                    (edge + 0.16 * mass + 0.37 * tips + 0.58 * spray + 0.69 * grain) * 5. + 0.27;
                let value =
                    (0.83 + 0.32 * mass + 0.34 * tips + 0.36 * spray + 0.53 * grain).max(0.23);
                pixels[y * width + x] = [
                    (86. * value) as u8,
                    (101. * value) as u8,
                    (60. * value) as u8,
                    (255. * coverage.clamp(0., 1.)) as u8,
                ];
            }
        }
    }
    Ok(atlas)
}
const LEAVES: [f32; 4] = [0.156, 0.012, 0.391, 0.367];
const NEEDLES: [f32; 4] = [0.394, 0.012, 0.625, 0.367];

// Atlas windows exclude the transparent gutters and neighbouring branches.
// The timber strip at the far left is opaque in the same alpha atlas.
const TWIG: [f32; 4] = [0.304, 0.398, 0.648, 0.782];
const SHOOT: [f32; 4] = [0.647, 0.030, 0.949, 0.371];
const BARK: [f32; 4] = [0.050, 0.009, 0.104, 0.785];

fn quad(batch: &mut Batch, points: [Vec3; 4], tint: Vec3, [u, v, r, b]: [f32; 4]) {
    let start = batch.positions.len() as u32;
    for (i, (point, uv)) in points
        .into_iter()
        .zip([
            Vec2::new(u, b),
            Vec2::new(r, b),
            Vec2::new(r, v),
            Vec2::new(u, v),
        ])
        .enumerate()
    {
        let light = if i < 2 { 0.58 } else { 1.12 };
        batch.vertex(point, (tint * light).extend(1.).to_array(), uv);
    }
    batch
        .idx
        .extend([start, start + 1, start + 2, start, start + 2, start + 3]);
}

fn radial(angle: f32) -> Vec3 {
    let (s, c) = angle.sin_cos();
    Vec3::new(c, 0., -s)
}

#[derive(Default)]
struct Grove {
    solid: Batch,
    sprays: Batch,
}

impl Grove {
    fn triangles(&self) -> usize {
        (self.solid.idx.len() + self.sprays.idx.len()) / 3
    }

    fn shrub(
        &mut self,
        root: Vec3,
        size: f32,
        distance: f32,
        dry: f32,
        rnd: &mut impl FnMut() -> f32,
    ) {
        let hue = Vec3::new(0.68, 0.89, 0.52)
            .lerp(Vec3::new(1.47, 1.08, 0.72), (dry + 0.28 * rnd()).min(1.));
        let c = root + Vec3::Y * size * 0.37;
        trees::lobe(
            &mut self.sprays,
            c,
            Vec3::new(0.96, 0.70, 0.82) * size,
            hue,
            0.24,
            (rnd() * u32::MAX as f32) as u32,
            false,
        );
        let phase = rnd() * std::f32::consts::TAU;
        let count = if distance > 73. { 2 } else { 7 };
        for k in 0..count {
            let dir = radial(phase + k as f32 * 2.39996);
            let side = (dir.cross(Vec3::Y) * 0.53 + Vec3::Y * (rnd() - 0.5) * 0.49) * size;
            let a = c + dir * size * 0.16;
            let b = a + (dir * (0.45 + rnd() * 0.57) + Vec3::Y * (0.08 + rnd() * 0.64)) * size;
            quad(
                &mut self.sprays,
                [a - side, a + side, b + side, b - side],
                Vec3::new(0.83, 1., 0.63).lerp(Vec3::new(1.43, 0.99, 0.62), dry),
                if k % 2 == 0 { TWIG } else { SHOOT },
            );
        }
    }
}

// Interpolate the actual tessellated surface, including its local curvature.
// Avoid cliff faces and wet sand even when a distant radial cell is coarse.
fn soil(ground: &Batch, q: Vec2, probe: f32) -> Option<f32> {
    let y = contact(ground, q)?;
    if !(2.4..3200.).contains(&y) {
        return None;
    }
    let dx = contact(ground, q + Vec2::X * probe)? - y;
    let dz = contact(ground, q + Vec2::Y * probe)? - y;
    (dx * dx + dz * dz < (0.69 * probe).powi(2)).then_some(y)
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

// Combined vegetation budget. A dry grassland can hand unused tree
// capacity to the meadow; grass never displaces the distant forest.
const MAX_TRIANGLES: usize = 362_000;

/// Integral site count per parallel. Rows advance along latitude, not the
/// local east axis, which can rotate during flight. Visit concentric rings
/// from the observer outwards, so a full budget never clips one entire side.
pub(super) fn plots(
    p: Position,
    cell: f64,
    reach: f32,
    layer: i32,
    mut emit: impl FnMut(DVec3, Vec2, f32, u32) -> bool,
) {
    let radius = p.radius();
    let (lat, lon) = lat_lon(p.up);
    let local = p.frame().transpose();
    let row = (lat.to_radians() * radius / cell).floor() as i32;
    let r = (f64::from(reach) / cell).ceil() as i32 + 1;
    for ring in 0..=r {
        for z in row - ring..=row + ring {
            let latitude = z as f64 * cell / radius;
            let count = (TAU * radius * latitude.cos() / cell).round().max(1.) as i32;
            let col = (lon / 360. * f64::from(count)).floor() as i32;
            let stride = if (z - row).abs() == ring { 1 } else { 2 * ring };
            for x in (col - ring..=col + ring).step_by(stride as usize) {
                let x = x.rem_euclid(count);
                let seed = hash(IVec3::new(x, z, layer));
                let jitter =
                    |salt| 0.065 + 0.87 * f64::from(scramble(seed ^ salt)) / f64::from(u32::MAX);
                let (s, c) = (latitude + jitter(341) * cell / radius).sin_cos();
                let (v, u) = ((x as f64 + jitter(719)) * TAU / f64::from(count)).sin_cos();
                let n = DVec3::new(c * u, s, -c * v);
                let q = (local * ((n - p.up) * radius)).as_vec3().xz();
                if q.length_squared() < reach * reach && !emit(n, q, q.length(), seed) {
                    return;
                }
            }
        }
    }
}

fn fate(mut seed: u32) -> impl FnMut() -> f32 {
    move || {
        seed = scramble(seed.wrapping_add(47));
        (seed >> 8) as f32 / 16_777_216.
    }
}

fn trees(p: Position, site: Option<Landing>, ground: &Batch) -> Vec<Tree> {
    let radius = p.radius();
    let mut trees = Vec::with_capacity(12_000);
    // Both cohorts persist down to the trunk. In particular there is no
    // inverse distance test replacing old-growth trees with another seed set.
    for (dominant, pitch, reach, layer) in [(true, 23.8, 2330., 3), (false, 7.25, 570., 2)] {
        plots(p, pitch, reach, layer, |n, q, d, seed| {
            if site.is_some_and(|s| s.distance(n) < 52.) {
                return true;
            }
            let mut rnd = fate(seed);
            let (lat, lon) = lat_lon(n);
            let climate = Climate::at(lat, lon);
            let world = n * radius;
            // A coarse mesh can report a very different gradient from a
            // close one. Evaluate eligibility against the fixed terrain,
            // reserving the current triangles solely for root contact.
            let density = climate.density(world);
            let rank = rnd();
            if rank >= density {
                return true;
            }
            let level = surface(2, n).1;
            let dry = climate.aridity(world, level as f32);
            let growth = density * climate.suitability(dry, level as f32);
            if rank >= growth {
                return true;
            }
            let east = nav::east(n);
            let rise = |axis: DVec3| surface(2, (world + axis * 3.).normalize()).1 - level;
            if rise(east).powi(2) + rise(east.cross(n)).powi(2) > (3.0_f64 * 0.73).powi(2) {
                return true;
            }
            let q = q * (1. + (level / radius) as f32);
            let Some(surface) = contact(ground, q) else {
                return true;
            };
            if surface <= 0. {
                return true;
            }
            let kind = climate.species(level as f32, dry, rnd());
            let root = Vec3::new(q.x, surface, q.y);
            let tree = Tree::new(root, seed, kind, growth, d, dominant);
            if tree.priority < 1. {
                trees.push(tree);
            }
            true
        });
    }
    trees
}

pub(super) fn grow(
    p: Position,
    site: Option<Landing>,
    ground: &Batch,
) -> (Option<Mesh>, Option<Mesh>) {
    if p.body != 2 || p.up.y.abs() > 0.95 || p.altitude > 18_000. {
        return (None, None);
    }
    let level = surface(2, p.up).1;
    if !(-1400.0..4400.).contains(&level) {
        return (None, None);
    }
    let (lat, lon) = lat_lon(p.up);
    let climate = Climate::at(lat, lon);
    let radius = p.radius();
    let mut grove = Grove::default();
    trees::forest(trees(p, site, ground), &mut grove.sprays, 225_000);

    // Understorey tapers continuously toward its edge. Give the lowest
    // branches room and keep the ramp, landing feet and airlock clear.
    let shrub_limit = grove.triangles() + 23_000;
    plots(p, 3.55, 135., 1, |n, q, d, seed| {
        if grove.triangles() + 22 > shrub_limit {
            return false;
        }
        let mut rnd = fate(seed);
        if site.is_some_and(|s| s.distance(n) < 49.) {
            return true;
        }
        let world = n * radius;
        let Some(y) = soil(ground, q, 0.6) else {
            return true;
        };
        let dry = climate.aridity(world, y);
        let chance = (0.10 + 0.14 * climate.canopy(world, y) + 0.18 * dry) * climate.scrub(y, dry);
        if rnd() < chance {
            let reach = 85. + 50. * rnd();
            let size = (0.31 + 1.17 * rnd().powi(2)) * smooth((reach - d) / 48.);
            if size > 0.07 {
                grove.shrub(Vec3::new(q.x, y, q.y), size, d, dry, &mut rnd);
            }
        }
        true
    });

    if p.altitude - level < 185. {
        meadow::grow(p, site, ground, climate, &mut grove);
    }
    debug_assert!(grove.triangles() <= MAX_TRIANGLES);
    let build = |batch: Batch| (!batch.positions.is_empty()).then(|| batch.finish());
    (build(grove.solid), build(grove.sprays))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plots_repeat_across_the_date_line() {
        let sample = |lon| {
            let mut p = Position::anchor(2);
            p.up = nav::normal(35., lon);
            p.east = nav::east(p.up);
            let mut sites = Vec::new();
            plots(p, 3., 32., 1, |n, _, _, seed| {
                sites.push((seed, n));
                true
            });
            sites.sort_by_key(|&(seed, _)| seed);
            sites
        };
        let west = sample(-180.);
        assert!(west.len() > 200);
        assert_eq!(west, sample(180.));
    }

    #[test]
    fn shore_and_cliff_do_not_grow_trees() {
        let mut ground = super::super::grid::plane();
        for (h, slope, allowed) in [(1.2, 0., false), (23., 0.9, false), (12., 0.3, true)] {
            for v in &mut ground.positions {
                v[1] = h + slope * v[0];
            }
            assert_eq!(soil(&ground, Vec2::new(2., 8.), 2.).is_some(), allowed);
        }
    }
}
