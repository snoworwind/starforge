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
    app.add_systems(PreUpdate, reload);
    if let Some(render) = app.get_sub_app_mut(RenderApp) {
        render.add_systems(ExtractSchedule, uploaded);
    }
}

// A reload generally keeps the same IDs. Rebind once anyway so changed
// mesh bounds and private suspension copies are invalidated too.
fn reload(
    mut events: MessageReader<AssetEvent<bevy::gltf::Gltf>>,
    mut ships: Query<&mut Airframe>,
    mut remotes: Query<&mut Remote>,
) {
    for event in events.read() {
        let AssetEvent::Modified { id } = *event else {
            continue;
        };
        let invalidate = |model: &mut Model| {
            if model.file.id() == id {
                model.bound = false;
            }
        };
        for mut ship in &mut ships {
            invalidate(&mut ship.home.model);
            if let Some((_, skin)) = &mut ship.visiting {
                invalidate(&mut skin.model);
            }
            if let Some((_, skin)) = &mut ship.pending {
                invalidate(&mut skin.model);
            }
        }
        for mut remote in &mut remotes {
            let Some(parts) = &mut remote.parts else {
                continue;
            };
            invalidate(&mut parts.compact.model);
            if let Some(group) = &mut parts.full {
                invalidate(&mut group.model);
            }
        }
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
            if group.model.bound
                && !group.confirmed.load(Ordering::Acquire)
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

// Coverage (0..1), silhouette to middle (1..2), middle to full (2..3).
// The CPU keeps subpixel progress even while a 4x4 coverage mask is held.
#[derive(Default)]
struct Handover {
    level: Option<f32>,
    pixels: u8,
    full_only: bool,
}

impl Handover {
    fn advance(&mut self, view: View, compact: bool, full: bool) -> u8 {
        // Keep the same producer while a nearby full mesh is fading in.
        // A late proxy would otherwise replace fifteen shaded samples
        // with a silhouette, only to undo that transition a few frames later.
        let finish_fade =
            self.full_only && self.level.is_some_and(|l| l < 1.) && view.level() >= 2.;
        let compact = compact && !(full && finish_fade);
        let full_only = full && !compact;
        let target = match (compact, full) {
            (true, true) => view.level(),
            (true, false) => view.level().min(2.),
            (false, true) => view.level().min(1.),
            (false, false) => 0.,
        };
        let level = self.level.get_or_insert(target);
        if !compact {
            // A missing or reloading proxy must not turn the 13–15 km
            // visibility ramp into an abrupt cut. Keep coverage, but draw
            // it with the full model until the proxy is available again.
            *level = level.min(1.);
        } else if self.full_only && *level == 1. && target >= 1. {
            // A fully visible replacement is already drawn in full detail.
            // Do not jump back to silhouette first on a close approach.
            *level = 3.;
        }
        if !full {
            // Immediately cover any part vacated by a reloading full model.
            *level = level.min(if compact { 2. } else { 0. });
        }
        self.full_only = full_only;
        let step = view.dt.clamp(0., 0.06) * 7.;
        *level += (target - *level).clamp(-step, step);
        let desired = *level * 16.;
        // A quarter pixel of hysteresis on either side of the rounding
        // boundary keeps radio jitter from flipping the same dither bit.
        if (desired - f32::from(self.pixels)).abs() >= 0.75 {
            self.pixels = desired.round() as u8;
        }
        if full_only {
            32 + self.pixels
        } else {
            self.pixels
        }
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
    fn mask(self, level: u8, extension: f32, shift: f32) -> (u8, bool) {
        let full = level.saturating_sub(32);
        let far = level.min(16).min(32u8.saturating_sub(level));
        match self {
            Self::Full => (full, false),
            Self::Middle => (level.min(16) - full - far, true),
            Self::Far => (far, false),
            Self::Locked if extension < 1. || shift != 0. => (0, false),
            Self::Moving if extension <= 0. || (extension >= 1. && shift == 0.) => (0, false),
            Self::Both | Self::Locked | Self::Moving => (level.min(16) - full, level > 32),
        }
    }
}

struct Piece {
    entity: Entity,
    primitive: usize,
    mesh: AssetId<Mesh>,
    material: AssetId<StandardMaterial>,
    band: Band,
    kind: usize,
    last: Option<(u8, bool, bool)>,
}

#[derive(Default)]
struct Group {
    model: Model,
    pieces: Vec<Piece>,
    confirmed: AtomicBool,
    submitted: Option<u64>,
    ready: bool,
}

impl Group {
    fn bind(&mut self, server: &AssetServer, commands: &mut Commands, full: bool) -> bool {
        let Some(parts) = self
            .model
            .resolve(server, full, self.pieces.iter().map(|p| p.primitive))
        else {
            return false;
        };
        for (piece, (mesh, finish)) in self.pieces.iter_mut().zip(parts) {
            piece.mesh = mesh.id();
            let mut child = commands.entity(piece.entity);
            child
                .insert(mesh)
                .remove::<bevy::camera::primitives::Aabb>();
            if let Some(material) = finish {
                piece.material = material.id();
                child.insert(material);
            }
        }
        self.await_upload();
        true
    }

    fn await_upload(&mut self) {
        // Rebinding can reuse the exact same asset IDs after a hot
        // reload. The old confirmation cannot vouch for the new buffers.
        self.ready = false;
        self.confirmed.store(false, Ordering::Release);
        self.submitted = None;
    }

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
        shift: f32,
        changed: bool,
    ) {
        for p in &mut self.pieces {
            let (mut pixels, low) = p.band.mask(level, extension, shift);
            if pixels > 0 && matches!(p.kind, GEAR | PLATFORM | PISTONS) {
                let mut tf = Transform::IDENTITY;
                let visible = if p.kind == GEAR {
                    landing_gear(&mut tf, extension, 0.)
                } else {
                    shifted_lift(&mut tf, extension, 0., p.kind == PLATFORM, shift)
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

// Visible-area averages over the four full GLBs at the two handover
// distances. RGB is the linear texture multiplier on the baked vertex
// colours, roughness is RMS. Keep the polished lift rams separate from
// painted struts without adding UVs or fetching the close-up textures.
fn compact_finish(kind: usize) -> StandardMaterial {
    let (base_color, metallic, perceptual_roughness) = match kind {
        PISTONS => (Color::linear_rgb(0.903, 0.901, 0.898), 0.965, 0.23),
        // The legs dominate the parked batch. During deployment
        // the darker moving deck retains its own armour response.
        GEAR => (Color::linear_rgb(0.689, 0.684, 0.669), 0.60, 0.545),
        PLATFORM => (Color::linear_rgb(0.46, 0.498, 0.498), 0.467, 0.467),
        _ => (Color::linear_rgb(0.585, 0.576, 0.544), 0.375, 0.512),
    };
    StandardMaterial {
        base_color,
        metallic,
        perceptual_roughness,
        clearcoat: if kind == PISTONS { 0.24 } else { 0. },
        clearcoat_perceptual_roughness: 0.16,
        ..default()
    }
}

pub(in crate::voyage) struct RemoteParts {
    root: Entity,
    path: &'static str,
    tint: Color,
    compact: Group,
    full: Option<Group>,
    idle: f32,
    handover: Handover,
    thrust: f32,
    extension: f32,
    shift: f32,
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
            materials.add(fleet_paint(self.tint, true))
        };
        let (lamps, plasma) = emissions(materials);
        let glass = materials.add(glazing(server, AlphaMode::Opaque, close));
        let file = if close {
            self.path.to_owned()
        } else {
            distant(self.path)
        };
        let mut group = Group {
            model: Model::load(server, file),
            ..default()
        };
        let mut spawn = |i, kind, band, material: Handle<StandardMaterial>| {
            let mat = material.id();
            let entity = commands
                .spawn((
                    ChildOf(self.root),
                    Mesh3d::default(),
                    MeshMaterial3d(material),
                    coverage_bundle(0, false),
                    NotShadowCaster,
                ))
                .id();
            group.pieces.push(Piece {
                entity,
                primitive: i,
                mesh: default(),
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
                    _ => default(),
                };
                spawn(i, i, Band::Full, material);
            }
        } else {
            let finish = materials.add(compact_finish(0));
            let legs = materials.add(compact_finish(GEAR));
            let shafts = materials.add(compact_finish(PISTONS));
            let plate = materials.add(compact_finish(PLATFORM));
            spawn(0, 0, Band::Middle, finish.clone());
            // Both compact lamp primitives reference the very same buffers.
            spawn(1, LAMPS, Band::Both, lamps);
            spawn(2, 0, Band::Far, finish.clone());
            spawn(4, PAINT, Band::Both, paint);
            spawn(5, GLASS, Band::Both, glass);
            spawn(6, PLUME, Band::Both, plasma);
            for (index, kind, band) in COMPACT_GEAR {
                let material = match kind {
                    PISTONS => &shafts,
                    PLATFORM => &plate,
                    _ => &legs,
                };
                spawn(index, kind, band, material.clone());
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
        shift: f32,
    ) {
        let travel = 1.25 * view.dt.min(0.16);
        let extension = if self.handover.level.is_none() || gear == 1. {
            gear
        } else {
            self.extension + (gear - self.extension).clamp(-travel, travel)
        };
        let mut changed = shift != self.shift
            || extension != self.extension
            || (power - self.thrust).abs() > 0.008
            || (power > 0.012) != (self.thrust > 0.012);
        changed |= self.compact.bind(server, commands, false);
        let missing = !self.compact.ready
            && !self.compact.model.bound
            && (server.load_state(self.compact.model.file.id()).is_failed()
                || server.is_loaded_with_dependencies(self.compact.model.file.id()));
        if self.full.is_none() && (view.spare() < 640. || missing) {
            self.full = Some(self.load(commands, materials, server, true));
            changed = true;
        }
        if let Some(group) = &mut self.full {
            changed |= group.bind(server, commands, true);
        }
        if changed {
            self.thrust = power;
            self.extension = extension;
            self.shift = shift;
        }
        if self.compact.model.bound {
            self.compact.advance(view.rendered);
        }
        if let Some(group) = &mut self.full
            && group.model.bound
        {
            group.advance(view.rendered);
        }
        let full = self.full.as_ref().is_some_and(|g| g.ready);
        let steps = self.handover.advance(view, self.compact.ready, full);
        let proxy_steps = if self.handover.full_only { 0 } else { steps };
        self.compact.apply(
            commands,
            proxy_steps,
            extension,
            self.thrust,
            shift,
            changed,
        );
        if let Some(group) = &mut self.full {
            group.apply(commands, steps, extension, self.thrust, shift, changed);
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
        handover: default(),
        thrust: 0.,
        extension: 0.,
        shift: 0.,
    };
    parts.compact = parts.load(commands, materials, server, false);
    (root, parts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_finishes_keep_the_primer_and_oiled_rams_distinct() {
        for tint in [Color::WHITE, Color::BLACK, Color::srgb(0.25, 0.71, 0.87)] {
            let full = fleet_paint(tint, false);
            let far = fleet_paint(tint, true);
            let a = full.base_color.to_linear();
            let b = far.base_color.to_linear();
            for ratio in [b.red / a.red, b.green / a.green, b.blue / a.blue] {
                assert!((0.49..0.57).contains(&ratio));
            }
            assert_eq!(far.clearcoat, full.clearcoat);
            assert!(far.metallic < full.metallic);
            assert!(far.base_color_texture.is_none());
        }
        let hull = compact_finish(0);
        let legs = compact_finish(GEAR);
        let shaft = compact_finish(PISTONS);
        assert!(shaft.metallic > legs.metallic && legs.metallic > hull.metallic);
        assert!(shaft.perceptual_roughness < legs.perceptual_roughness);
        assert!(shaft.clearcoat > 0.);
        let deck = compact_finish(PLATFORM);
        assert!(deck.base_color.to_linear().red < legs.base_color.to_linear().red);
        assert!(deck.metallic < legs.metallic);
    }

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
    fn a_missing_proxy_preserves_long_range_visibility_through_reloads() {
        let mut fade = Handover::default();
        let mut draw = |distance, compact, full| {
            fade.advance(
                View {
                    distance,
                    gain: 1.,
                    dt: 1. / 60.,
                    rendered: None,
                },
                compact,
                full,
            )
        };
        // At 14 km eight pixels survive. Their producer can change, but
        // there must never be a frame with sixteen pixels or none.
        assert_eq!(draw(14_000., true, true), 8);
        assert_eq!(draw(14_000., false, true), 40);
        assert_eq!(draw(14_000., true, true), 8);
        for _ in 0..20 {
            draw(15_000., false, true);
        }
        assert_eq!(draw(15_000., false, true), 32);
        for _ in 0..20 {
            draw(100., false, true);
        }
        assert_eq!(draw(100., true, true), 48);
        assert_eq!(draw(100., true, false), 32);
        assert_eq!(draw(100., false, false), 0);
    }

    #[test]
    fn late_proxy_never_replaces_a_nearby_full_mesh_during_fade_in() {
        for hz in [30., 60., 120., 144.] {
            let view = View {
                distance: 100.,
                gain: 1.,
                dt: 1. / hz,
                rendered: None,
            };
            for first in 1..=22 {
                let mut fade = Handover::default();
                assert_eq!(fade.advance(view, false, false), 0);
                let mut previous = 32;
                for frame in 0..50 {
                    let steps = fade.advance(view, frame >= first, true);
                    if hz == 60. && first == 8 && frame == 7 {
                        assert_eq!(steps, 47);
                    }
                    assert!(steps >= previous);
                    assert!(steps == 48 || fade.full_only);
                    previous = steps;
                }
                assert_eq!(previous, 48);
                assert!(!fade.full_only);
                assert_eq!(fade.advance(view, true, false), 32);
            }
        }
    }

    #[test]
    fn a_single_dither_bit_does_not_flicker_at_a_noisy_threshold() {
        // Middle to full hits 8.5 bits at ~781.87 m. Approach it from
        // both directions, and ensure the continuous fade still finishes.
        for (start, expected, end, final_mask) in [(785., 40, 710., 48), (779., 41, 860., 32)] {
            let mut fade = Handover::default();
            let mut draw = |distance| {
                fade.advance(
                    View {
                        distance,
                        gain: 1.,
                        dt: 1. / 120.,
                        rendered: None,
                    },
                    true,
                    true,
                )
            };
            assert_eq!(draw(start), expected);
            for distance in [781., 782.7].into_iter().cycle().take(120) {
                assert_eq!(draw(distance), expected);
            }
            for _ in 0..20 {
                draw(end);
            }
            assert_eq!(draw(end), final_mask);
        }
    }

    #[test]
    fn the_three_levels_share_one_sixteen_pixel_budget() {
        for level in 0..=48 {
            let mask = |band: Band, pixel| {
                let (n, low) = band.mask(level, 0.5, 0.);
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
                primitive: 0,
                mesh: default(),
                material: default(),
                band,
                kind: 0,
                last: None,
            });
        }
        group.apply(&mut world.commands(), 27, 0., 0., 0., false);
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
            group.apply(&mut world.commands(), level, 0., 0., 0., false);
            world.flush();
            for piece in &group.pieces {
                let (pixels, low) = piece.band.mask(level, 0., 0.);
                let expected = if low { 32 - pixels } else { pixels };
                let tag = world.get::<MeshTag>(piece.entity).unwrap();
                assert_eq!(tag.value, 0x5300_0000 | u32::from(expected));
                assert!(world.get::<VisibilityRange>(piece.entity).is_some());
            }
        }
    }

    #[test]
    fn a_sloped_apron_releases_the_combined_proxy_at_all_ranges() {
        // The locked mesh includes static legs. Draw the three independent
        // streams whenever the platform needs a nonzero vertical adjustment.
        for level in 0..=48 {
            let regular = Band::Locked.mask(level, 1., 0.);
            for shift in [-1.2, 1.6] {
                assert_eq!(Band::Locked.mask(level, 1., shift).0, 0);
                assert_eq!(Band::Moving.mask(level, 1., shift), regular);
            }
            assert_eq!(Band::Moving.mask(level, 1., 0.).0, 0);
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
                primitive: 0,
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
        for (level, extension, shift, changed) in [
            (32, 0., 0., false),
            (16, 0.31, 0., true),
            (38, 0.57, 0., true),
            (32, 1., 0., true),
            (32, 1., -1.2, true),
            (32, 1., 1.6, true),
            (32, 1., 0., true),
            (48, 0.72, 0., true),
            (24, 0.72, 0., false),
            (16, 0., 0., true),
        ] {
            group.apply(&mut world.commands(), level, extension, 0., shift, changed);
            world.flush();
            for part in &group.pieces {
                let mut expected = Transform::IDENTITY;
                let active = match part.kind {
                    GEAR => landing_gear(&mut expected, extension, 0.),
                    PLATFORM | PISTONS if shift != 0. => {
                        shifted_lift(&mut expected, extension, 0., part.kind == PLATFORM, shift)
                    }
                    PLATFORM | PISTONS => lift(&mut expected, extension, 0., part.kind == PLATFORM),
                    _ => true,
                };
                let locked = part.band == Band::Locked;
                let shown = level < 48 && active && locked == (extension == 1. && shift == 0.);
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

        group.await_upload();
        assert!(!group.confirmed.load(Ordering::Acquire));
        assert_eq!(group.submitted, None);
        group.advance(Some((120, 22)));
        assert!(!group.ready);
        group.confirmed.store(true, Ordering::Release);
        group.advance(Some((121, 22)));
        assert!(!group.ready);
        group.advance(Some((124, 22)));
        assert!(group.ready);
    }
}
