//! Keep the old, depth-writing terrain resident while the replacement is
//! built and uploaded. Coverage changes use the same ordered mask in the
//! colour, prepass and shadow passes, including sea, rocks and cutout leaves.
use super::*;
use bevy::{
    camera::visibility::VisibilityRange,
    render::{
        Extract, ExtractSchedule, RenderApp, mesh::RenderMesh, render_asset::RenderAssets,
        texture::GpuImage,
    },
};
use std::sync::atomic::{AtomicBool, Ordering};

type Patch = (Plan, TerrainMeshes);

struct Resident {
    plan: Plan,
    root: Entity,
    parts: Vec<Entity>,
    coverage: Option<(u8, bool)>,
}

#[derive(Default)]
struct Upload {
    submitted: u64,
    fraction: f32,
    meshes: Vec<AssetId<Mesh>>,
    textures: Vec<AssetId<Image>>,
    confirmed: AtomicBool,
}

pub(in crate::voyage) fn install(app: &mut App) {
    app.add_plugins((
        bevy::pbr::MaterialPlugin::<ocean::Sea>::default(),
        bevy::pbr::MaterialPlugin::<vegetation::Foliage>::default(),
    ));
    if let Some(render) = app.get_sub_app_mut(RenderApp) {
        render.add_systems(ExtractSchedule, acknowledge);
    }
    app.add_systems(
        Update,
        frame
            .before(scene::sync)
            .in_set(GameSet::HudMain)
            .run_if(in_state(GameState::Voyage)),
    );
}

// Extraction can inspect the previous render's prepared assets. The
// acknowledgement belongs to this one request; it cannot leak to a new
// region after cancellation, nor does it keep a single GPU handle alive.
// No rendering resources are created or queued in the pixel universe.
fn acknowledge(
    ground: Extract<Option<Res<Ground>>>,
    meshes: Res<RenderAssets<RenderMesh>>,
    images: Res<RenderAssets<GpuImage>>,
) {
    let Some(ground) = ground.as_ref() else {
        return;
    };
    let request = &ground.upload;
    if ground.incoming.is_some()
        && !request.confirmed.load(Ordering::Acquire)
        && request.meshes.iter().all(|id| meshes.get(*id).is_some())
        && request.textures.iter().all(|id| images.get(*id).is_some())
    {
        request.confirmed.store(true, Ordering::Release);
    }
}

impl Upload {
    fn advance(&mut self, frame: u64, quiet: u8, dt: f32) {
        // Mesh extraction, GPU preparation and pipeline specialization are
        // separate frames. Quiet frames before submission cannot count.
        if !self.confirmed.load(Ordering::Acquire) {
            self.submitted = frame;
            return;
        }
        let age = frame.saturating_sub(self.submitted);
        if self.fraction == 0. && (age < 4 || (quiet < 2 && age < 90)) {
            return;
        }
        self.fraction = (self.fraction + dt.min(0.055) / 0.25).min(1.);
    }
}

#[derive(Resource, Default)]
pub(in crate::voyage) struct Ground {
    active: Option<Resident>,
    incoming: Option<Resident>,
    upload: Upload,
    frame: u64,
    velocity: Vec3,
    pending: Option<Plan>,
    task: Option<Task<Patch>>,
    surfaces: [Option<Handle<strata::Crust>>; 5],
    grain: Option<strata::Layers>,
    stone: Option<Handle<StandardMaterial>>,
    branches: Option<Handle<vegetation::Foliage>>,
    stalks: Option<Handle<vegetation::Foliage>>,
    sea: Option<Handle<ocean::Sea>>,
}

fn frame(
    mut ground: ResMut<Ground>,
    progress: Option<Res<crate::app::RenderProgress>>,
    time: Res<Time<Real>>,
    flight: Res<Flight>,
) {
    ground.velocity = if flight.course.is_none() {
        flight.velocity
    } else {
        Vec3::ZERO
    };
    if progress.is_none() {
        // A headless app has no render sub-app or upload budget.
        ground.upload.confirmed.store(true, Ordering::Release);
    }
    let (frame, quiet) = progress.map_or((ground.frame + 1, 3), |p| p.snapshot());
    ground.frame = frame;
    if ground.incoming.is_some() {
        ground.upload.advance(frame, quiet, time.delta_secs());
    }
}

// Bevy's LOD fade assigns sixteen complementary pixels in each 4x4 tile.
// Shift a very broad margin across the eye in *integer* sixteenths. Even
// across a chart rebase both origins remain within 0.12 radii of the eye,
// far short of half a coverage step. The same classification therefore
// holds for every component of both meshes and the shadow LOD origin.
const SPAN: f32 = 134_217_728.;
fn coverage_range(steps: u8, outgoing: bool) -> VisibilityRange {
    let start = -f32::from(steps) * (SPAN / 16.);
    let margin = start..(start + SPAN);
    if outgoing {
        VisibilityRange {
            start_margin: -3. * SPAN..-2. * SPAN,
            end_margin: margin,
            use_aabb: false,
        }
    } else {
        VisibilityRange {
            start_margin: margin,
            end_margin: 2. * SPAN..3. * SPAN,
            use_aabb: false,
        }
    }
}

fn nearby(plan: Plan, p: Position) -> bool {
    plan.p.body == p.body && plan.p.up.distance(p.up) < 0.12
}

// Lead the eye by about one blend in free flight. Limit the offset to
// the surrounding fine rings so a hard braking turn stays on the patch.
// Autoland and pedestrian travel remain centred on the physical site.
fn prefetch(mut p: Position, velocity: Vec3, site: Option<Landing>) -> Position {
    if site.is_some() || velocity.xz().length_squared() < 16. {
        return p;
    }
    let agl = (p.altitude - height(p.body, p.up)).max(0.);
    let lead = (velocity.with_y(0.).as_dvec3() * 0.34).clamp_length_max(9. + 0.27 * agl);
    p.advance(lead);
    p
}

impl Resident {
    fn show(&mut self, commands: &mut Commands, p: Position, fraction: f32, outgoing: bool) {
        let o = self.plan.p;
        let rotation = Quat::from_mat3(&(p.frame().transpose() * o.frame()).as_mat3());
        commands.entity(self.root).insert(
            Transform::from_translation(p.offset(o.up * o.radius()).as_vec3())
                .with_rotation(rotation),
        );
        let steps = (fraction * 16.).round() as u8;
        if self.coverage != Some((steps, outgoing)) {
            let range = coverage_range(steps, outgoing);
            for &part in &self.parts {
                commands.entity(part).insert(range.clone());
            }
            self.coverage = Some((steps, outgoing));
        }
    }
}

impl Ground {
    pub fn weight(&self, pos: Position) -> f32 {
        if self.active.as_ref().is_some_and(|o| nearby(o.plan, pos)) {
            transition(pos)
        } else if self.incoming.as_ref().is_some_and(|o| nearby(o.plan, pos)) {
            transition(pos) * self.upload.fraction
        } else {
            0.
        }
    }
    fn prune(&mut self, commands: &mut Commands, p: Position, site: Option<Landing>) {
        let retain = |plan| p.body < 5 && p.altitude <= 185_000. && nearby(plan, p);
        for resident in [&mut self.active, &mut self.incoming] {
            if resident.as_ref().is_some_and(|o| !retain(o.plan)) {
                commands.entity(resident.take().unwrap().root).try_despawn();
            }
        }
        if self.active.is_some()
            && self.upload.fraction == 0.
            && self.incoming.as_ref().is_some_and(|o| o.plan.site != site)
        {
            commands
                .entity(self.incoming.take().unwrap().root)
                .try_despawn();
        }
        if self
            .pending
            .is_some_and(|plan| !retain(plan) || plan.site != site)
        {
            self.pending = None;
            self.task = None;
        }
    }
    fn place(&mut self, commands: &mut Commands, p: Position) {
        let opacity = transition(p);
        let fade = self.upload.fraction;
        if let Some(ref mut next) = self.incoming {
            // At orbital heights both patches already have their own fade
            // against the globe. Exchange them at matched coverage there.
            let orbital = self.active.is_some() && opacity < 1.;
            let mut amount = opacity * fade;
            if let Some(ref mut old) = self.active {
                if orbital {
                    old.show(commands, p, opacity, false);
                    amount = if fade >= 1. { opacity } else { 0. };
                } else {
                    old.show(commands, p, fade, true);
                }
            }
            next.show(commands, p, amount, false);
            if fade >= 1. {
                if let Some(old) = self.active.take() {
                    commands.entity(old.root).try_despawn();
                }
                self.active = self.incoming.take();
            }
        } else if let Some(ref mut current) = self.active {
            current.show(commands, p, opacity, false);
        }
    }
    #[allow(clippy::too_many_arguments)]
    fn prepare(
        &mut self,
        server: &AssetServer,
        mats: &mut Assets<StandardMaterial>,
        crust: &mut Assets<strata::Crust>,
        seas: &mut Assets<ocean::Sea>,
        foliage: &mut Assets<vegetation::Foliage>,
        p: Position,
        sun: Vec3,
        seconds: f64,
    ) {
        let grain = self
            .grain
            .get_or_insert_with(|| strata::Layers::load(server));
        self.stone
            .get_or_insert_with(|| mats.add(material(server, 5)));
        self.surfaces[p.body].get_or_insert_with(|| {
            crust.add(strata::Crust {
                base: material(server, p.body),
                extension: grain.for_body(server, p.body),
            })
        });
        if p.body == 2 {
            let phase = (seconds.rem_euclid(3600.)) as f32;
            let water = self
                .sea
                .get_or_insert_with(|| seas.add(ocean::material(server)));
            if let Some(mut mat) = seas.get_mut(water) {
                mat.extension.params.x = phase;
            }
            let sun_dir = sun.normalize_or_zero();
            let day = ((sun_dir.y + 0.08) * 5.0).clamp(0., 1.);
            let meadow = self
                .stalks
                .get_or_insert_with(|| foliage.add(vegetation::meadow_material()));
            if let Some(mut mat) = foliage.get_mut(meadow) {
                mat.extension.params.x = phase;
                mat.extension.sun = sun_dir.extend(0.32 * day);
            }
            let canopy = self
                .branches
                .get_or_insert_with(|| foliage.add(vegetation::canopy_material(server)));
            if let Some(mut mat) = foliage.get_mut(canopy) {
                mat.extension.params.x = phase;
                mat.extension.sun = sun_dir.extend(0.24 * day);
            }
        }
    }
    fn textures(
        &self,
        server: &AssetServer,
        mats: &Assets<StandardMaterial>,
        crust: &Assets<strata::Crust>,
        seas: &Assets<ocean::Sea>,
        foliage: &Assets<vegetation::Foliage>,
        body: usize,
    ) -> Option<Vec<AssetId<Image>>> {
        let surface = crust.get(self.surfaces[body].as_ref()?)?;
        let mut ids = Vec::with_capacity(9);
        surface.extension.texture_ids(&mut ids);
        let mut add = |m: &StandardMaterial| {
            for texture in [
                &m.base_color_texture,
                &m.normal_map_texture,
                &m.metallic_roughness_texture,
            ]
            .into_iter()
            .flatten()
            {
                ids.push(texture.id());
            }
        };
        add(&surface.base);
        add(mats.get(self.stone.as_ref()?)?);
        if body == 2 {
            let sea = seas.get(self.sea.as_ref()?)?;
            add(&sea.base);
            add(&foliage.get(self.branches.as_ref()?)?.base);
            ids.push(sea.extension.ripples.id());
        }
        ids.iter()
            .all(|id| server.is_loaded_with_dependencies(*id))
            .then_some(ids)
    }
    fn submit(
        &mut self,
        commands: &mut Commands,
        meshes: &mut Assets<Mesh>,
        (plan, tiles): Patch,
        textures: Vec<AssetId<Image>>,
    ) {
        let terrain = meshes.add(tiles.ground);
        let mut ids = vec![terrain.id()];
        let root = commands
            .spawn((
                Mesh3d(terrain),
                MeshMaterial3d(self.surfaces[plan.p.body].as_ref().unwrap().clone()),
                DespawnOnExit(GameState::Voyage),
            ))
            .id();
        let mut parts = vec![root];
        if let Some(m) = tiles.sea {
            let mesh = meshes.add(m);
            ids.push(mesh.id());
            let part = commands
                .spawn((
                    Mesh3d(mesh),
                    MeshMaterial3d(self.sea.as_ref().unwrap().clone()),
                    ChildOf(root),
                    bevy::light::NotShadowCaster,
                ))
                .id();
            parts.push(part);
        }
        if let Some(m) = tiles.rocks {
            let mesh = meshes.add(m);
            ids.push(mesh.id());
            let part = commands
                .spawn((
                    Mesh3d(mesh),
                    MeshMaterial3d(self.stone.as_ref().unwrap().clone()),
                    ChildOf(root),
                ))
                .id();
            parts.push(part);
        }
        for (mesh, material, no_shadow) in [
            (tiles.plants, &self.stalks, true),
            (tiles.foliage, &self.branches, false),
        ] {
            if let Some(m) = mesh {
                let mesh = meshes.add(m);
                ids.push(mesh.id());
                let mut part = commands.spawn((
                    Mesh3d(mesh),
                    MeshMaterial3d(material.as_ref().unwrap().clone()),
                    ChildOf(root),
                ));
                if no_shadow {
                    part.insert(bevy::light::NotShadowCaster);
                }
                parts.push(part.id());
            }
        }
        self.incoming = Some(Resident {
            plan,
            root,
            parts,
            coverage: None,
        });
        self.upload = Upload {
            submitted: self.frame,
            meshes: ids,
            textures,
            ..default()
        };
    }
    #[allow(clippy::too_many_arguments)]
    pub fn update(
        &mut self,
        commands: &mut Commands,
        server: &AssetServer,
        meshes: &mut Assets<Mesh>,
        mats: &mut Assets<StandardMaterial>,
        crust: &mut Assets<strata::Crust>,
        seas: &mut Assets<ocean::Sea>,
        foliage: &mut Assets<vegetation::Foliage>,
        p: Position,
        site: Option<Landing>,
        sun: Vec3,
        seconds: f64,
    ) {
        self.prune(commands, p, site);
        if p.body >= 5 || p.altitude > 185_000. {
            return;
        }
        self.prepare(server, mats, crust, seas, foliage, p, sun, seconds);
        if self.incoming.is_none()
            && self.task.is_some()
            && self.task.as_ref().is_some_and(Task::is_finished)
            && let Some(textures) = self.textures(server, mats, crust, seas, foliage, p.body)
            && let Some(patch) = self.task.as_mut().and_then(check_ready)
        {
            self.task = None;
            self.pending = None;
            self.submit(commands, meshes, patch, textures);
        }
        self.place(commands, p);
        // Generate one patch ahead during blending. Keep memory bounded by
        // a single outstanding CPU request and two rendered generations.
        if self.task.is_none() {
            let current = self
                .incoming
                .as_ref()
                .or(self.active.as_ref())
                .map(|r| r.plan);
            let next = Plan::new(prefetch(p, self.velocity, site), site, current);
            if current.is_none_or(|o| o.needs(next)) {
                self.pending = Some(next);
                self.task =
                    Some(AsyncComputeTaskPool::get().spawn(async move { (next, build(next)) }));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Mirrors Bevy's signed 4x4 dither convention. The two meshes may
    // have distinct geographic origins and distinct camera distances.
    fn accepts(range: &VisibilityRange, eye: f32, threshold: i32) -> bool {
        if !range.is_visible_at_all(eye) {
            return false;
        }
        let (offset, bounds) = if eye >= range.end_margin.start {
            (0, &range.end_margin)
        } else {
            (-16, &range.start_margin)
        };
        let level = offset
            + (((eye - bounds.start) / (bounds.end - bounds.start) * 16.).round() as i32)
                .clamp(0, 16);
        if level < 0 {
            threshold + level >= 0
        } else {
            threshold + level < 16
        }
    }

    #[test]
    fn colour_and_depth_exchange_all_pixels_exactly_once() {
        for steps in 0..=16 {
            let old = coverage_range(steps, true);
            let new = coverage_range(steps, false);
            assert!(old.start_margin.end <= old.end_margin.start);
            assert!(new.start_margin.end <= new.end_margin.start);
            for a in [0., 70., 21_000., 960_000.] {
                let mut count = 0;
                for pixel in 0..16 {
                    let before = accepts(&old, a, pixel);
                    let after = accepts(&new, 960_000. - a, pixel);
                    assert_ne!(before, after);
                    count += u8::from(after);
                }
                assert_eq!(count, steps);
            }
        }
    }

    #[test]
    fn a_busy_or_newly_submitted_pipeline_cannot_drop_the_live_mesh() {
        let mut stage = Upload {
            submitted: 143,
            ..default()
        };
        for frame in 0..=143 {
            stage.advance(frame, 25, 0.10);
        }
        assert_eq!(stage.fraction, 0.);
        stage.confirmed.store(true, Ordering::Release);
        for frame in 143..147 {
            stage.advance(frame, 25, 0.10);
        }
        assert_eq!(stage.fraction, 0.);
        for frame in 147..167 {
            stage.advance(frame, 1, 0.10);
        }
        assert_eq!(stage.fraction, 0.);
        for frame in 167..183 {
            let last = stage.fraction;
            stage.advance(frame, 3, 1. / 60.);
            assert!((0.0..0.08).contains(&(stage.fraction - last)));
        }
        assert_eq!(stage.fraction, 1.);
    }

    #[test]
    fn replacement_keeps_the_surface_until_the_upload_and_fade_are_finished() {
        let mut world = World::new();
        let mut p = sites::orbit(2, sites::CORSICA);
        p.altitude = 240.;
        let mut ground = Ground::default();
        let make = |world: &mut World| {
            let root = world.spawn_empty().id();
            Resident {
                plan: Plan::new(p, None, None),
                root,
                parts: vec![root],
                coverage: None,
            }
        };
        ground.incoming = Some(make(&mut world));
        assert_eq!(ground.weight(p), 0.);
        ground.upload.fraction = 0.5;
        assert_eq!(ground.weight(p), 0.5);
        ground.active = Some(make(&mut world));
        let old = ground.active.as_ref().unwrap().root;
        let new = ground.incoming.as_ref().unwrap().root;
        for step in 0..=16 {
            ground.upload.fraction = step as f32 / 16.;
            ground.place(&mut world.commands(), p);
            world.flush();
            assert_eq!(ground.weight(p), 1.);
            assert_eq!(world.get_entity(old).is_ok(), step < 16);
            assert!(world.get_entity(new).is_ok());
        }
        assert!(ground.incoming.is_none());
        let mut elsewhere = p;
        elsewhere.up = -p.up;
        assert_eq!(ground.weight(elsewhere), 0.);
        ground.prune(&mut world.commands(), elsewhere, None);
        world.flush();
        assert!(world.get_entity(new).is_err());
    }

    #[test]
    fn fast_flight_predicts_the_patch_but_never_moves_a_landing_site() {
        let mut p = sites::orbit(2, sites::CORSICA);
        p.altitude = height(2, p.up) + 120.;
        let next = prefetch(p, Vec3::new(800., -200., 0.), None);
        let lead = p.offset(next.world());
        assert!((40.0..42.0).contains(&lead.x));
        assert_eq!(next.altitude, p.altitude);
        assert_eq!(prefetch(p, Vec3::X * 800., Some(Landing::at(p))).up, p.up);
        assert_eq!(prefetch(p, Vec3::Y * 900., None).up, p.up);
    }
}
