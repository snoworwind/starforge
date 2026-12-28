//! Only squadmates allocate these levels. A distant radio contact starts
//! with one small file and can approach before its full hull is available.
use super::*;
use crate::voyage::{formation::Remote, terrain::coverage_bundle};
use bevy::{
    pbr::PreparedMaterial,
    render::{
        Extract, ExtractSchedule, RenderApp, erased_render_asset::ErasedRenderAssets,
        mesh::RenderMesh, render_asset::RenderAssets,
    },
};
use std::sync::atomic::{AtomicBool, Ordering};

pub(in crate::voyage) fn install(app: &mut App) {
    if let Some(render) = app.get_sub_app_mut(RenderApp) {
        render.add_systems(ExtractSchedule, uploaded);
    }
}

fn uploaded(
    ships: Extract<Query<&Remote>>,
    meshes: Res<RenderAssets<RenderMesh>>,
    materials: Res<ErasedRenderAssets<PreparedMaterial>>,
) {
    for remote in &ships {
        let Some(parts) = &remote.parts else { continue };
        for group in std::iter::once(&parts.compact).chain(&parts.full) {
            if !group.confirmed.load(Ordering::Acquire)
                && group
                    .pieces
                    .iter()
                    .all(|p| meshes.get(p.mesh).is_some() && materials.get(p.material).is_some())
            {
                group.confirmed.store(true, Ordering::Release);
            }
        }
    }
}

// The zoomed subject can use the full optical gain. Other ships get a
// bounded allowance for high-DPI displays, avoiding seven simultaneous
// high-detail requests just because the pilot has pulled in the lens.
#[derive(Clone, Copy)]
pub(in crate::voyage) struct View {
    pub distance: f32,
    pub gain: f32,
    pub dt: f32,
    pub rendered: Option<(u64, u8)>,
}

impl View {
    pub fn magnification(pixels: f32, vertical_fov: f32, subject: bool) -> f32 {
        let focal = 0.5 * pixels / (0.5 * vertical_fov).tan();
        (focal / 1184.).clamp(1., if subject { 10. } else { 1.4 })
    }

    fn near(self) -> f32 {
        self.distance / self.gain
    }

    // The lens changes the angular threshold, not the ship's velocity.
    // Keep the prefetch and release distances in actual metres.
    fn spare(self) -> f32 {
        self.distance - 860. * self.gain
    }

    // Increasing detail, from culled (0), through silhouette (1)
    // and midrange (2), to the fully shaded exterior (3).
    fn level(self) -> f32 {
        let ramp = |d: f32, a: f32, b: f32| {
            let t = ((b - d) / (b - a)).clamp(0., 1.);
            t * t * (3. - 2. * t)
        };
        ramp(self.distance, 13_000., 15_000.)
            + ramp(self.distance / self.gain.min(3.6), 2600., 3400.)
            + ramp(self.near(), 710., 860.)
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Band {
    Full,
    Middle,
    Far,
    // Paint, glass and jet are shared by both compact levels.
    Both,
    // Both compact levels use the same mechanisms. Draw one assembly
    // when locked, or its three moving pieces during deployment.
    Locked,
    Moving,
}

// Mesh index in the compact GLB, corresponding animation slot, visibility.
const COMPACT_GEAR: [(usize, usize, Band); 4] = [
    (7, 0, Band::Locked),
    (8, GEAR, Band::Moving),
    (9, PLATFORM, Band::Moving),
    (10, PISTONS, Band::Moving),
];

impl Band {
    fn mask(self, level: u8, extension: f32) -> (u8, bool) {
        let full = level.saturating_sub(32);
        let far = level.min(16).min(32u8.saturating_sub(level));
        match self {
            Self::Full => (full, false),
            Self::Middle => (level.min(16) - full - far, true),
            Self::Far => (far, false),
            Self::Locked if extension < 1. => (0, false),
            Self::Moving if extension <= 0. || extension >= 1. => (0, false),
            Self::Both | Self::Locked | Self::Moving => (level.min(16) - full, level > 32),
        }
    }
}

struct Piece {
    entity: Entity,
    mesh: AssetId<Mesh>,
    material: AssetId<StandardMaterial>,
    band: Band,
    kind: usize,
    last: Option<(u8, bool, bool)>,
}

#[derive(Default)]
struct Group {
    pieces: Vec<Piece>,
    confirmed: AtomicBool,
    submitted: Option<u64>,
    ready: bool,
}

impl Group {
    // Keep the substitute resident until the render world sees all the
    // buffers and material bindings. Zero coverage primes specialization.
    fn advance(&mut self, rendered: Option<(u64, u8)>) {
        if self.ready {
            return;
        }
        let Some((frame, quiet)) = rendered else {
            self.ready = true;
            return;
        };
        if self.confirmed.load(Ordering::Acquire) {
            let age = frame.saturating_sub(*self.submitted.get_or_insert(frame));
            self.ready = age >= 3 && (quiet >= 2 || age >= 90);
        }
    }

    fn apply(
        &mut self,
        commands: &mut Commands,
        level: u8,
        extension: f32,
        power: f32,
        changed: bool,
    ) {
        for p in &mut self.pieces {
            let (mut pixels, low) = p.band.mask(level, extension);
            if pixels > 0 && matches!(p.kind, GEAR | PLATFORM | PISTONS) {
                let mut tf = Transform::IDENTITY;
                let visible = if p.kind == GEAR {
                    landing_gear(&mut tf, extension, 0.)
                } else {
                    lift(&mut tf, extension, 0., p.kind == PLATFORM)
                };
                if !visible {
                    pixels = 0;
                } else if changed || p.last.is_none_or(|last| last.0 == 0) {
                    commands.entity(p.entity).insert(tf);
                }
            }
            if p.kind == PLUME {
                if changed {
                    let mut tf = Transform::IDENTITY;
                    plume(&mut tf, power);
                    commands.entity(p.entity).insert(tf);
                }
                if power <= 0.012 {
                    pixels = 0;
                }
            }
            let warm = !self.ready;
            if warm {
                pixels = 0;
            }
            // Always warm via the start margin. An end margin finishing
            // at zero is culled before specialization can take place.
            let low = low && !warm;
            let key = (pixels, low, warm);
            if p.last == Some(key) {
                continue;
            }
            let mut entity = commands.entity(p.entity);
            let visibility = if pixels == 0 && !warm {
                Visibility::Hidden
            } else {
                Visibility::Inherited
            };
            let steps = if low { 16 - pixels } else { pixels };
            entity.insert((visibility, coverage_bundle(steps, low)));
            // Compact models are beyond the last 640 m sun cascade.
            if p.band == Band::Full && !matches!(p.kind, GLASS | LAMPS | PLUME) {
                if pixels >= 8 {
                    entity.remove::<NotShadowCaster>();
                } else {
                    entity.insert(NotShadowCaster);
                }
            }
            p.last = Some(key);
        }
    }
}

pub(in crate::voyage) struct RemoteParts {
    root: Entity,
    path: &'static str,
    tint: Color,
    compact: Group,
    full: Option<Group>,
    idle: f32,
    level: Option<f32>,
    thrust: f32,
    extension: f32,
}

impl RemoteParts {
    fn load(
        &self,
        commands: &mut Commands,
        materials: &mut Assets<StandardMaterial>,
        server: &AssetServer,
        close: bool,
    ) -> Group {
        let paint = if close {
            livery(materials, server, self.tint)
        } else {
            let tone = self.tint.to_linear();
            materials.add(StandardMaterial {
                base_color: Color::linear_rgb(
                    0.235 + 0.41 * tone.red,
                    0.042 + 0.33 * tone.green,
                    0.031 + 0.34 * tone.blue,
                ),
                metallic: 0.35,
                perceptual_roughness: 0.55,
                ..default()
            })
        };
        let (lamps, plasma) = emissions(materials);
        let glass = materials.add(StandardMaterial {
            base_color: Color::srgb(0.095, 0.15, 0.18),
            metallic: 0.67,
            perceptual_roughness: 0.19,
            ..default()
        });
        let file = if close {
            self.path.to_owned()
        } else {
            distant(self.path)
        };
        let mut group = Group::default();
        let mut spawn = |i, kind, band, material: Handle<StandardMaterial>| {
            let mesh: Handle<Mesh> = server.load(format!("{file}#Mesh0/Primitive{i}"));
            let (mid, mat) = (mesh.id(), material.id());
            let entity = commands
                .spawn((
                    ChildOf(self.root),
                    Mesh3d(mesh),
                    MeshMaterial3d(material),
                    coverage_bundle(0, false),
                    NotShadowCaster,
                ))
                .id();
            group.pieces.push(Piece {
                entity,
                mesh: mid,
                material: mat,
                band,
                kind,
                last: None,
            });
        };
        if close {
            for i in SHELL.into_iter().chain([GEAR, PLATFORM, PISTONS, PLUME]) {
                let material = match i {
                    PAINT => paint.clone(),
                    GLASS => glass.clone(),
                    PLUME => plasma.clone(),
                    LAMPS => lamps.clone(),
                    _ => server.load(format!("{file}#Material{i}/std")),
                };
                spawn(i, i, Band::Full, material);
            }
        } else {
            let finish = materials.add(StandardMaterial {
                base_color: Color::linear_rgb(0.89, 0.88, 0.87),
                metallic: 0.49,
                perceptual_roughness: 0.46,
                ..default()
            });
            spawn(0, 0, Band::Middle, finish.clone());
            // Both compact lamp primitives reference the very same buffers.
            spawn(1, LAMPS, Band::Both, lamps);
            spawn(2, 0, Band::Far, finish.clone());
            spawn(4, PAINT, Band::Both, paint);
            spawn(5, GLASS, Band::Both, glass);
            spawn(6, PLUME, Band::Both, plasma);
            for (index, kind, band) in COMPACT_GEAR {
                spawn(index, kind, band, finish.clone());
            }
        }
        group
    }

    pub(in crate::voyage) fn update(
        &mut self,
        commands: &mut Commands,
        server: &AssetServer,
        materials: &mut Assets<StandardMaterial>,
        view: View,
        power: f32,
        gear: f32,
    ) {
        let travel = 1.25 * view.dt.min(0.16);
        let extension = if self.level.is_none() || gear == 1. {
            gear
        } else {
            self.extension + (gear - self.extension).clamp(-travel, travel)
        };
        let mut changed = extension != self.extension
            || (power - self.thrust).abs() > 0.008
            || (power > 0.012) != (self.thrust > 0.012);
        let missing = !self.compact.ready
            && self
                .compact
                .pieces
                .iter()
                .any(|p| server.load_state(p.mesh).is_failed());
        if self.full.is_none() && (view.spare() < 640. || missing) {
            self.full = Some(self.load(commands, materials, server, true));
            changed = true;
        }
        if changed {
            self.thrust = power;
            self.extension = extension;
        }
        self.compact.advance(view.rendered);
        if let Some(group) = &mut self.full {
            group.advance(view.rendered);
        }
        let full = self.full.as_ref().is_some_and(|g| g.ready);
        let target = if !self.compact.ready {
            if full { 3. } else { 0. }
        } else if full {
            view.level()
        } else {
            view.level().min(2.)
        };
        let level = self.level.get_or_insert(target);
        if full && !self.compact.ready {
            *level = 3.;
        }
        let step = view.dt.clamp(0., 0.06) * 7.;
        *level += (target - *level).clamp(-step, step);
        let steps = (*level * 16.).round() as u8;
        self.compact
            .apply(commands, steps, extension, self.thrust, changed);
        if let Some(group) = &mut self.full {
            group.apply(commands, steps, extension, self.thrust, changed);
        }
        // Avoid reloads when a turn, a short boost or zoom crosses a boundary.
        if self.compact.ready && steps <= 32 && view.spare() > 1290. {
            self.idle += view.dt;
            if self.idle > 5.
                && let Some(group) = self.full.take()
            {
                for p in group.pieces {
                    commands.entity(p.entity).try_despawn();
                }
            }
        } else {
            self.idle = 0.;
        }
    }
}

pub(in crate::voyage) fn remote(
    commands: &mut Commands,
    materials: &mut Assets<StandardMaterial>,
    server: &AssetServer,
    variant: usize,
    tint: Color,
) -> (Entity, RemoteParts) {
    let root = commands
        .spawn((
            Name::new("Squad vessel"),
            Transform::IDENTITY,
            Visibility::Inherited,
        ))
        .id();
    let mut parts = RemoteParts {
        root,
        path: MODELS.get(variant).copied().unwrap_or(MODELS[3]),
        tint,
        compact: default(),
        full: None,
        idle: 0.,
        level: None,
        thrust: 0.,
        extension: 0.,
    };
    parts.compact = parts.load(commands, materials, server, false);
    (root, parts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_lens_promotes_only_the_selected_ship() {
        let level = |distance, degrees: f32, selected| {
            View {
                distance,
                gain: View::magnification(1080., degrees.to_radians(), selected),
                dt: 1. / 60.,
                rendered: None,
            }
            .level()
        };
        assert_eq!(level(970., 49., true), 2.);
        assert_eq!(level(970., 5.78, true), 3.);
        assert_eq!(level(3500., 5.78, false), 2.);
        assert_eq!(level(3500., 5.78, true), 3.);
        assert_eq!(level(13000., 5.78, true), 1.);
        assert_eq!(level(15000., 5.78, true), 0.);
        for zoom in [5.78, 12., 25., 49., 75.] {
            let mut last = 3.;
            for d in (100..=15000).step_by(5) {
                let now = level(d as f32, zoom, true);
                assert!((0.0..=3.).contains(&now) && now <= last + 1e-6);
                last = now;
            }
        }
    }

    #[test]
    fn magnification_does_not_prefetch_full_models_beyond_its_reach() {
        for height in [720., 1080., 2160.] {
            let view = View {
                distance: 13_000.,
                gain: View::magnification(height, 5.78_f32.to_radians(), true),
                dt: 1. / 60.,
                rendered: None,
            };
            assert!(view.spare() > 1290. && view.level() == 1.);
            let approach = View {
                distance: 860. * view.gain + 630.,
                ..view
            };
            assert!(approach.spare() < 640. && approach.level() == 2.);
        }
    }

    #[test]
    fn the_three_levels_share_one_sixteen_pixel_budget() {
        for level in 0..=48 {
            let mask = |band: Band, pixel| {
                let (n, low) = band.mask(level, 0.5);
                if low { pixel < n } else { pixel >= 16 - n }
            };
            for pixel in 0..16 {
                let near = mask(Band::Full, pixel);
                let mid = mask(Band::Middle, pixel);
                let far = mask(Band::Far, pixel);
                assert_eq!(mask(Band::Both, pixel), mid || far);
                assert_eq!(
                    near as u8 + mid as u8 + far as u8,
                    u8::from(pixel >= 16 - level.min(16))
                );
            }
        }
    }

    #[test]
    fn hull_tags_track_warmup_and_each_handover() {
        use bevy::{camera::visibility::VisibilityRange, mesh::MeshTag};
        let mut world = World::new();
        let mut group = Group::default();
        for band in [Band::Full, Band::Middle, Band::Far, Band::Both] {
            group.pieces.push(Piece {
                entity: world.spawn_empty().id(),
                mesh: default(),
                material: default(),
                band,
                kind: 0,
                last: None,
            });
        }
        group.apply(&mut world.commands(), 27, 0., 0., false);
        world.flush();
        for piece in &group.pieces {
            assert_eq!(
                world.get::<MeshTag>(piece.entity).unwrap().value,
                0x5300_0000
            );
            assert_eq!(
                *world.get::<Visibility>(piece.entity).unwrap(),
                Visibility::Inherited
            );
        }
        group.ready = true;
        for level in 0..=48 {
            group.apply(&mut world.commands(), level, 0., 0., false);
            world.flush();
            for piece in &group.pieces {
                let (pixels, low) = piece.band.mask(level, 0.);
                let expected = if low { 32 - pixels } else { pixels };
                let tag = world.get::<MeshTag>(piece.entity).unwrap();
                assert_eq!(tag.value, 0x5300_0000 | u32::from(expected));
                assert!(world.get::<VisibilityRange>(piece.entity).is_some());
            }
        }
    }

    #[test]
    fn compact_gear_follows_the_full_lift_and_locks_to_one_draw() {
        let mut world = World::new();
        let mut group = Group {
            ready: true,
            ..default()
        };
        for (_, kind, band) in COMPACT_GEAR {
            group.pieces.push(Piece {
                entity: world.spawn(Transform::IDENTITY).id(),
                mesh: default(),
                material: default(),
                band,
                kind,
                last: None,
            });
        }
        // Go in both directions and briefly switch to the full model.
        // At 31% the rigid platform is at deck height while the feet
        // are still unfolding and the telescoping rods are hidden.
        for (level, extension, changed) in [
            (32, 0., false),
            (16, 0.31, true),
            (38, 0.57, true),
            (32, 1., true),
            (48, 0.72, true),
            (24, 0.72, false),
            (16, 0., true),
        ] {
            group.apply(&mut world.commands(), level, extension, 0., changed);
            world.flush();
            for part in &group.pieces {
                let mut expected = Transform::IDENTITY;
                let active = match part.kind {
                    GEAR => landing_gear(&mut expected, extension, 0.),
                    PLATFORM | PISTONS => lift(&mut expected, extension, 0., part.kind == PLATFORM),
                    _ => true,
                };
                let locked = part.band == Band::Locked;
                let shown = level < 48 && active && locked == (extension == 1.);
                let visibility = world.get::<Visibility>(part.entity).unwrap();
                assert_eq!(*visibility == Visibility::Inherited, shown);
                if shown {
                    assert_eq!(*world.get::<Transform>(part.entity).unwrap(), expected);
                }
            }
        }
    }

    #[test]
    fn cpu_load_alone_cannot_release_a_live_substitute() {
        let mut group = Group::default();
        group.advance(Some((10, 45)));
        assert!(!group.ready);
        group.confirmed.store(true, Ordering::Release);
        for i in 10..13 {
            group.advance(Some((i, 45)));
            assert!(!group.ready);
        }
        group.advance(Some((13, 1)));
        assert!(!group.ready);
        group.advance(Some((14, 2)));
        assert!(group.ready);
    }
}
