//! Camera-only occlusion before extraction. A ray crosses a vertical slice at
//! (d, eye_y + d*v, eye_lateral + d*u). Cover a whole interval of u only
//! where EVERY touched column is solid at those elevations. No height-map
//! interpolation across tunnels, no history reprojection or GPU readback.
use super::{LodLogging, LodMesh};
use crate::{
    data::{CHUNK, WORLD_H},
    planet_scale::PlanetVisualFrame,
    visual::WorldEpoch,
    world::{self, World},
};
use bevy::{
    camera::{
        primitives::{Aabb, Frustum},
        visibility::VisibleEntities,
    },
    prelude::*,
};
use std::any::TypeId;

const N: usize = 192;
const WIDTH: f32 = 3.;
const STEP: f32 = WIDTH / N as f32;
const REACH: i32 = 40;
const RING: i32 = 4;
const EMPTY: Vec2 = Vec2::new(f32::INFINITY, f32::NEG_INFINITY);

#[derive(Clone)]
struct Screen {
    bands: [[Vec2; N]; 4],
    eye: Vec3,
}

impl Default for Screen {
    fn default() -> Self {
        Self {
            bands: [[EMPTY; N]; 4],
            eye: Vec3::ZERO,
        }
    }
}

fn solid_span(world: &World, x: i32, y: i32, z: i32) -> Vec2 {
    let Some(c) = world.get_chunk(x.div_euclid(CHUNK), z.div_euclid(CHUNK)) else {
        return EMPTY;
    };
    let index = world::lidx(x.rem_euclid(CHUNK), 0, z.rem_euclid(CHUNK));
    let solid =
        |h: i32| world::FULL_CUBE[c.cell(index + h as usize * (CHUNK * CHUNK) as usize) as usize];
    let mut top = y;
    let bottom = (y - 16).max(0);
    while top >= bottom && !solid(top) {
        top -= 1;
    }
    if top < bottom {
        return EMPTY;
    }
    let mut low = top;
    while low > bottom && solid(low - 1) {
        low -= 1;
    }
    while top < y + 24 && solid(top + 1) {
        top += 1;
    }
    Vec2::new(low as f32, (top + 1) as f32)
}

impl Screen {
    fn build(world: &World, eye: Vec3) -> Self {
        let mut field = Self { eye, ..default() };
        let y = eye.y.floor() as i32;
        let mut columns = [EMPTY; 128];
        for (side, bands) in field.bands.iter_mut().enumerate() {
            let (forward, lateral) = if side < 2 {
                (eye.x, eye.z)
            } else {
                (eye.z, eye.x)
            };
            let sign = if side % 2 == 0 { 1. } else { -1. };
            for offset in (2..=REACH).filter(|d| *d <= 8 || (*d <= 20 && d % 2 == 0) || d % 4 == 0)
            {
                let plane = forward.floor() + 0.5 + sign * offset as f32;
                let d = (plane - forward).abs();
                let left = lateral - 1.5 * d - 0.05;
                let base = left.floor() as i32;
                let end = (lateral + 1.5 * d + 0.05).floor() as i32;
                for j in base..=end {
                    let (x, z) = if side < 2 {
                        (plane.floor() as i32, j)
                    } else {
                        (j, plane.floor() as i32)
                    };
                    columns[(j - base) as usize] = solid_span(world, x, y, z);
                }
                for (i, band) in bands.iter_mut().enumerate() {
                    let a = lateral + d * (i as f32 * STEP - 1.5);
                    let lo = ((a - 0.04).floor() as i32 - base) as usize;
                    let hi = ((a + d * STEP + 0.04).floor() as i32 - base) as usize;
                    let mut common = columns[lo];
                    for s in &columns[lo + 1..hi + 1] {
                        common.x = common.x.max(s.x);
                        common.y = common.y.min(s.y);
                    }
                    if common.x >= common.y {
                        continue;
                    }
                    let v = (common + Vec2::new(0.05, -0.05) - Vec2::splat(eye.y)) / d;
                    // Combine intersecting intervals only. A gap is a potential window.
                    if v.x <= band.y && v.y >= band.x {
                        *band = Vec2::new(v.x.min(band.x), v.y.max(band.y));
                    } else if v.y > band.y {
                        *band = v;
                    }
                }
            }
        }
        field
    }

    fn hidden(&self, bounds: Aabb) -> bool {
        let c = Vec3::from(bounds.center) - self.eye;
        let r = Vec3::from(bounds.half_extents);
        let (side, f, rf, t, rt) = if c.x.abs() >= c.z.abs() {
            (usize::from(c.x < 0.), c.x.abs(), r.x, c.z, r.z)
        } else {
            (2 + usize::from(c.z < 0.), c.z.abs(), r.z, c.x, r.x)
        };
        let near = f - rf;
        if near <= REACH as f32 + 1. {
            return false;
        }
        let far = f + rf;
        let range = |p: f32, h: f32| {
            Vec2::new(
                ((p - h) / near).min((p - h) / far),
                ((p + h) / near).max((p + h) / far),
            )
        };
        let u = range(t, rt);
        if u.x <= -1.5 || u.y >= 1.5 {
            return false;
        }
        let first = ((u.x + 1.5) / STEP) as usize;
        let last = ((u.y + 1.5) / STEP) as usize;
        if last >= N {
            return false;
        }
        let v = range(c.y, r.y);
        self.bands[side][first..=last]
            .iter()
            .all(|b| b.x < v.x && v.y < b.y)
    }
}

// The persistent CPU AABB includes *every* viewing altitude. Bound the same
// shader for this frame only. sin(a) >= a-a³/6 and cos(a) >= 1-a²/2.
fn current_bounds(flat: Aabb, frame: &PlanetVisualFrame) -> Option<Aabb> {
    let c = Vec3::from(flat.center);
    let r = Vec3::from(flat.half_extents);
    let d = ((c.xz() - frame.center.xz()).abs() + r.xz()).length();
    let angle = d / frame.radius;
    if angle >= 1.45 || !(0.0..=1.).contains(&frame.curvature) {
        return None;
    }
    let h = (c.y - frame.datum_y).abs() + r.y;
    let k = if d <= frame.flat_radius {
        0.
    } else {
        frame.curvature
    };
    let pad = (d * angle * angle / 6. + h * angle) * k + 0.5;
    let half_drop = (frame.radius + h) * angle * angle * 0.25 * k;
    Some(Aabb {
        center: (c - Vec3::Y * half_drop).into(),
        half_extents: (r + Vec3::new(pad, half_drop + 0.5, pad)).into(),
    })
}

#[derive(Default)]
pub(super) struct Cache {
    stamp: Vec<(Entity, u64)>,
    epoch: Option<u64>,
    screen: Option<Screen>,
    tick: u32,
    disabled: Option<bool>,
}

pub(super) fn filter(
    world: Option<Res<World>>,
    epoch: Res<WorldEpoch>,
    frame: Res<PlanetVisualFrame>,
    mut cameras: Query<
        (
            &GlobalTransform,
            &Projection,
            &Frustum,
            &mut VisibleEntities,
        ),
        With<Camera3d>,
    >,
    visible: Query<&InheritedVisibility, With<world::ChunkMesh>>,
    meshes: Query<&LodMesh>,
    logging: Res<LodLogging>,
    mut cache: Local<Cache>,
) {
    if *cache
        .disabled
        .get_or_insert_with(|| std::env::args().any(|a| a == "--no-ridge-cull"))
    {
        return;
    }
    let Some(world) = world else { return };
    let Ok((tf, projection, frustum, mut list)) = cameras.single_mut() else {
        return;
    };
    let eye = tf.translation();
    let Projection::Perspective(lens) = projection else {
        return;
    };
    if lens.near > 0.25 || !eye.is_finite() || eye.abs().max_element() > 100_000. {
        return;
    }
    let start = std::time::Instant::now();
    let mut stamp = Vec::with_capacity(81);
    let cx = world::cf(eye.x);
    let cz = world::cf(eye.z);
    let clean = world.covered_radius >= RING
        && eye.y > 1.
        && eye.y < WORLD_H as f32
        && (cz - RING..=cz + RING).all(|z| {
            (cx - RING..=cx + RING).all(|x| {
                let Some(c) = world.get_chunk(x, z) else {
                    return false;
                };
                let Some(e) = c.mesh else { return false };
                if c.dirty || !visible.get(e).is_ok_and(|v| v.get()) {
                    return false;
                }
                stamp.push((e, c.mesh_revision));
                true
            })
        });
    // Require the near plane to be in open space. Suppress the test for a
    // frame after changes so freshly submitted walls cannot cover stale data.
    let height = lens.near * (lens.fov * 0.5).tan();
    let margin = Vec3::new(height * lens.aspect_ratio, height, lens.near).length() + 0.03;
    let lo = (eye - Vec3::splat(margin)).floor().as_ivec3();
    let hi = (eye + Vec3::splat(margin)).floor().as_ivec3();
    let open = clean
        && margin < 1.
        && frame.flat_radius >= 75.
        && (eye.xz() - frame.focus).length() < 1.
        && (lo.x..=hi.x).all(|x| {
            (lo.z..=hi.z)
                .all(|z| (lo.y..=hi.y).all(|y| !world::FULL_CUBE[world.get(x, y, z) as usize]))
        });
    if !open || cache.epoch != Some(epoch.0) || cache.stamp != stamp {
        cache.screen = None;
        cache.epoch = Some(epoch.0);
        cache.stamp = stamp;
    } else if cache.screen.as_ref().is_none_or(|s| s.eye != eye) {
        cache.screen = Some(Screen::build(&world, eye));
    }
    let mut total = [0usize; 3];
    let mut tris = [0usize; 3];
    list.get_mut(TypeId::of::<Mesh3d>()).retain(|&e| {
        let Ok(lod) = meshes.get(e) else { return true };
        let Some(b) = current_bounds(lod.flat, &frame) else {
            return true;
        };
        let stage = if !frustum.intersects_obb(&b, &bevy::math::Affine3A::IDENTITY, false, false) {
            1
        } else if cache.screen.as_ref().is_some_and(|s| s.hidden(b)) {
            2
        } else {
            0
        };
        total[stage] += 1;
        tris[stage] += lod.triangles;
        stage == 0
    });
    cache.tick = cache.tick.wrapping_add(1);
    if logging.0 && (cache.tick <= 12 || cache.tick.is_multiple_of(60)) {
        println!(
            "STARFORGE ground [kept,frustum,ridge] meshes={total:?} triangles={tris:?} active={} cpu_us={}",
            cache.screen.is_some(),
            start.elapsed().as_micros()
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::ids;
    // Mirror GRID_TAG decoding, including the winding of the second triangle.
    fn check_grid(mesh: &Mesh) {
        let indices: Vec<_> = mesh.indices().unwrap().iter().collect();
        assert_eq!(indices.len() % 6, 0);
        for q in indices.chunks_exact(6) {
            let [a, b, c, x, y, z]: [usize; 6] = q.try_into().unwrap();
            let second = if z == c {
                [b, y, c]
            } else if x == c {
                [c, b, z]
            } else {
                [a, c, z]
            };
            assert_eq!(second, [x, y, z]);
        }
    }

    #[test]
    fn grid_pairs_preserve_indices() {
        use crate::lod::{
            LodSectionKey, SURFACE_MAX_LEVEL, VOXEL_LEVEL, build_horizon_tile_meshes,
        };
        let atlas = crate::textures::Atlas::build();
        for biome in ["lush", "ocean"] {
            let world = World::new(11, biome, 10);
            for level in VOXEL_LEVEL + 1..=SURFACE_MAX_LEVEL {
                for x in -1..=1 {
                    let (land, water) = build_horizon_tile_meshes(
                        &world,
                        &atlas,
                        LodSectionKey {
                            x,
                            z: 0,
                            y: 0,
                            level,
                        },
                    );
                    for m in [land, water].into_iter().flatten() {
                        check_grid(&m)
                    }
                }
            }
        }
    }

    #[test]
    fn cut_a_window_and_reveal_the_tile() {
        let mut w = World::new(11, "lush", 10);
        let y = WORLD_H - 12;
        let eye = Vec3::new(-0.5, y as f32 + 0.5, 0.5);
        let target = |d: f32, h: f32| {
            let p = eye + Vec3::new(d, h, 0.);
            Aabb::from_min_max(p - Vec3::ONE, p + Vec3::ONE)
        };
        for z in -4..=4 {
            for dy in -5..=5 {
                w.set(-9, y + dy, z, ids::STONE);
            }
        }
        let field = Screen::build(&w, eye);
        assert!(field.hidden(target(-120., 0.)));
        assert!(!field.hidden(target(120., 0.)));
        assert!(!field.hidden(target(-5., 0.)));
        assert!(!field.hidden(target(-120., 100.)));
        for id in [ids::AIR, ids::WATER, ids::GLASS] {
            w.set(-9, y, 0, id);
            assert!(!Screen::build(&w, eye).hidden(target(-120., 0.)));
        }
    }

    #[test]
    fn current_envelope_contains_terrain_and_water() {
        for curvature in [0.055, 0.1, 1.] {
            let mut f = PlanetVisualFrame {
                curvature,
                ..default()
            };
            f.focus = Vec2::new(-122., 321.);
            f.center.x = f.focus.x;
            f.center.z = f.focus.y;
            for d in [0., 245., 500., 1500., 3000., 9000.] {
                let p = Vec3::new(d, 0., -d * 0.4);
                let r = Vec3::new(510., 200., 384.);
                let b = current_bounds(Aabb::from_min_max(p - r, p + r), &f).unwrap();
                for x in -4..=4 {
                    for z in -4..=4 {
                        for y in [-1., 1.] {
                            let v = p + r * Vec3::new(x as f32 / 4., y, z as f32 / 4.);
                            let actual = crate::planet_scale::curved_surface_position(v, f);
                            assert!(
                                actual.cmpge(b.min().into()).all()
                                    && actual.cmple(b.max().into()).all()
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    #[ignore = "generates all resident LOD meshes for identical camera turns"]
    fn ridge_workload() {
        use crate::lod::{TileAtlas, build_selection, mesh_tile};
        use bevy::camera::primitives::MeshAabb;
        let mut w = World::new(11, "lush", 10);
        for z in 2..=10 {
            for x in 2..=10 {
                w.ensure_chunk(x, z);
            }
        }
        let eye = w.find_spawn(96, 96) + Vec3::Y * crate::player::EYE;
        let frame = PlanetVisualFrame {
            focus: eye.xz(),
            center: Vec3::new(eye.x, -16384. + 28., eye.z),
            curvature: 0.1,
            ..default()
        };
        let screen = Screen::build(&w, eye);
        let atlas = crate::textures::Atlas::build();
        let tiles = TileAtlas::new(&atlas);
        let selection = build_selection(eye.xz(), 10, 152.);
        let proj =
            bevy::math::proj::perspective_infinite_reverse(75f32.to_radians(), 16. / 9., 0.1);
        let views = [0., 90., 180., 270.].map(|degrees: f32| {
            let q = Quat::from_euler(EulerRot::YXZ, degrees.to_radians(), -0.10, 0.);
            let view = Mat4::from_rotation_translation(q, eye).inverse();
            starforge_cull::ViewFrustum::from_view_proj_cols((proj * view).to_cols_array_2d())
        });
        let mut stats = [[[0usize; 3]; 3]; 4];
        let surface = w.surfaces.snapshot();
        for key in selection.targets {
            let (land, trees, water) =
                mesh_tile(&w.g, &surface, &tiles.atlas, key, Some(&tiles.cutouts));
            for mesh in [land, trees, water].into_iter().flatten() {
                if key.level > super::super::VOXEL_LEVEL {
                    check_grid(&mesh);
                }
                let flat = mesh.get_aabb().unwrap();
                let old = key.curved_mesh_bounds(flat);
                let tight = current_bounds(flat, &frame).unwrap();
                let n = mesh.indices().unwrap().len() / 3;
                for (i, view) in views.iter().enumerate() {
                    if !view.intersects_aabb(old.min().into(), old.max().into()) {
                        continue;
                    }
                    let stage = if !view.intersects_aabb(tight.min().into(), tight.max().into()) {
                        1
                    } else if screen.hidden(tight) {
                        2
                    } else {
                        0
                    };
                    let s = &mut stats[i][stage];
                    s[0] += 1;
                    s[1] += n;
                    if key.level > super::super::VOXEL_LEVEL {
                        s[2] += n;
                    }
                }
            }
        }
        for (i, s) in stats.iter().enumerate() {
            println!(
                "RIDGE eye={eye:?} yaw={} [kept,tightened,occluded] x [meshes,tris,outer_tris] {s:?}",
                i * 90
            );
        }
        assert!(stats.iter().any(|s| s[2][1] > 0));
    }
}
