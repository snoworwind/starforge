//! Keep the old, depth-writing terrain resident while the replacement is
//! built and uploaded. Colour and depth share an ordered mask. Opaque
//! shadow maps use one generation at a time, including rocks and trees.
use super::*;
use bevy::{
    camera::visibility::VisibilityRange,
    light::NotShadowCaster,
    mesh::MeshTag,
    render::{
        Extract, ExtractSchedule, RenderApp, mesh::RenderMesh, render_asset::RenderAssets,
        texture::GpuImage,
    },
};
use std::sync::atomic::{AtomicBool, Ordering};

type Patch = (Plan, TerrainMeshes);

struct Resident {
    plan: Plan,
    shore: strata::Shore,
    root: Entity,
    parts: Vec<Entity>,
    detail: Vec<Detail>,
    low: bool,
    coverage: Option<(u8, bool, bool)>,
}

// Autoland builds the final landing site ahead of time. Keep its
// subpixel geometry off the draw list until it can resolve. A free
// ascent may also leave an old fine patch visible during a slow upload.
#[derive(Clone, Copy, PartialEq)]
enum Layout {
    Meadow = 1,
    Canopy = 2,
    Stone = 4,
    Understory = 8,
}

impl Layout {
    fn target(self, agl: f32) -> f32 {
        let range = match self {
            Layout::Stone => 4500.0..8000.,
            Layout::Meadow => 44.0..116.,
            Layout::Understory => 62.0..355.,
            // By this height the filtered tree tops in the ground
            // material carry the silhouette within a few pixels. Fade
            // the entire stand before the high band unloads its mesh.
            Layout::Canopy => 540.0..2_250.,
        };
        let t = ((range.end - agl) / (range.end - range.start)).clamp(0., 1.);
        16. * t * t * (3. - 2. * t)
    }
}

// One shared 4x4 mask budget per layer. A steep ridge can change local
// clearance much faster than the vertical speed suggests. Limit coverage
// changes in time, including while both generations are visible.
#[derive(Default, Clone, Copy)]
struct Coverage([f32; 4]);

impl Coverage {
    fn at(agl: f32) -> Self {
        Self(
            [
                Layout::Meadow,
                Layout::Canopy,
                Layout::Stone,
                Layout::Understory,
            ]
            .map(|l| l.target(agl)),
        )
    }

    fn step(&mut self, goal: Self, dt: f32) {
        // Keep fractional progress at high refresh rates. A single
        // delayed frame cannot expose or hide more than two extra cells.
        let limit = (dt * 64.).min(2.);
        for (weight, want) in self.0.iter_mut().zip(goal.0) {
            *weight += (want - *weight).clamp(-limit, limit);
        }
    }

    fn pixels(self, layout: Layout) -> u8 {
        self.0[(layout as u8).trailing_zeros() as usize].round() as u8
    }
}

struct Detail {
    entity: Entity,
    layout: Layout,
    last: Option<u8>,
    prime: u8,
}

impl Detail {
    fn new(entity: Entity, layout: Layout) -> Self {
        Self {
            entity,
            layout,
            last: None,
            prime: 0,
        }
    }

    fn show(
        &mut self,
        commands: &mut Commands,
        coverage: Coverage,
        fraction: f32,
        outgoing: bool,
        low: bool,
    ) {
        // Split the same integer budget on both sides. Rounding the two
        // weights independently would shade one pixel twice at half steps.
        let total = coverage.pixels(self.layout);
        let incoming = (f32::from(total) * fraction).round() as u8;
        let pixels = if outgoing { total - incoming } else { incoming };
        if self.last != Some(pixels) {
            let steps = if low { 16 - pixels } else { pixels };
            let visibility = if pixels == 0 {
                Visibility::Hidden
            } else {
                Visibility::Inherited
            };
            commands
                .entity(self.entity)
                .insert((coverage_bundle(steps, low), visibility));
            self.last = Some(pixels);
        }
    }
}

#[derive(Default)]
struct Upload {
    submitted: u64,
    fraction: f32,
    meshes: Vec<AssetId<Mesh>>,
    textures: Vec<AssetId<Image>>,
    confirmed: AtomicBool,
    warm: bool,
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
        // A terrain refresh can share all pipelines with its resident.
        // Do not block it for up to 90 frames while unrelated materials
        // compile. The GPU fence remains mandatory for every new mesh.
        let waiting = if self.warm {
            age < 2 || (quiet == 0 && age < 5)
        } else {
            age < 4 || (quiet < 2 && age < 90)
        };
        if self.fraction == 0. && waiting {
            return;
        }
        // Transfer two of sixteen cells per frame at 30 Hz. Below
        // 24 Hz let a third cell catch up so the visible generation
        // cannot trail by a whole extra patch during a frame spike.
        let limit = if dt > 1. / 24. { 3. / 16. } else { 2. / 16. };
        self.fraction = (self.fraction + (dt / 0.25).min(limit)).min(1.);
    }
}

#[derive(Resource, Default)]
pub(in crate::voyage) struct Ground {
    pub pads: Pads,
    primed: u8,
    active: Option<Resident>,
    incoming: Option<Resident>,
    upload: Upload,
    frame: u64,
    velocity: Vec3,
    dt: f32,
    coverage: Option<(DVec3, Coverage)>,
    pending: Option<Plan>,
    task: Option<Task<(Patch, samples::Cache)>>,
    cache: samples::Cache,
    surfaces: Vec<Option<Handle<strata::Crust>>>,
    grain: strata::GrainCache,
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
    ground.dt = time.delta_secs();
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

// The mesh shader bypasses Bevy's vertex function. Keep its signed dither
// level in lockstep with the normal vertex and depth pipelines, including
// the zero-coverage frame used for pipeline specialization.
pub(in crate::voyage) fn coverage_bundle(steps: u8, outgoing: bool) -> (VisibilityRange, MeshTag) {
    debug_assert!(steps <= 16);
    let level = u32::from(steps) + if outgoing { 16 } else { 0 };
    (
        coverage_range(steps, outgoing),
        MeshTag::new(0x5300_0000 | level),
    )
}

fn nearby(plan: Plan, p: Position) -> bool {
    plan.p.body == p.body && plan.p.up.distance(p.up) < 0.12
}

// Aim for the midpoint of a patch's visible life. Add the build and
// upload latency, half the coverage exchange and half the usual interval
// to the next refresh. Earth altitude controls the braking envelope.
// Autoland and pedestrian travel remain centred on the physical site.
fn prefetch(mut p: Position, velocity: Vec3, site: Option<Landing>) -> (Position, Option<f64>) {
    if site.is_some() || velocity.xz().length_squared() < 16. {
        return (p, None);
    }
    let agl = (p.altitude - height(p.body, p.up)).max(0.);
    let (time, cap) = if p.body == 2 {
        (0.55, 9. + 0.42 * agl)
    } else {
        (0.34, 9. + 0.27 * agl)
    };
    let lead = (velocity.with_y(0.).as_dvec3() * time).clamp_length_max(cap);
    p.advance(lead);
    (p, (p.body == 2).then_some(agl))
}

// Bound each descent prediction within its own hysteresis interval.
fn flight_plan(p: Position, velocity: Vec3, pads: Pads, current: Option<Plan>) -> Plan {
    if pads.home.is_some() || velocity == Vec3::ZERO {
        return Plan::new(p, pads, current);
    }
    // Do not sweep a full-length prediction arm through every bank.
    // Compare course directions in the planet frame, shortening the
    // horizon during turns while retaining the straight-line lead.
    let mut track = DVec3::ZERO;
    let mut motion = velocity;
    if p.body == 2 && velocity.xz().length_squared() >= 64. {
        track = p.frame() * velocity.with_y(0.).as_dvec3().normalize();
        if let Some(old) = current
            && old.track != DVec3::ZERO
        {
            let same = track.dot(old.track).max(0.);
            motion *= (0.5 + 0.5 * same * same) as f32;
        }
    }
    let (eye, clearance) = prefetch(p, motion, pads.home);
    let descent = if eye.body == 2 {
        (-0.63 * f64::from(velocity.y)).max(0.)
    } else {
        0.
    };
    let mut plan = Plan::over_track(eye, pads, current, descent, clearance);
    plan.track = track;
    plan
}

impl Resident {
    // Bevy's opaque shadow pipelines have no fragment stage to perform
    // the 4x4 dither. Transfer the caster at the midpoint instead of
    // projecting two full meshes (including the hidden upload) into CSM.
    fn shadow(steps: u8, outgoing: bool) -> bool {
        (steps >= 8) != outgoing
    }

    fn show(
        &mut self,
        commands: &mut Commands,
        p: Position,
        fraction: f32,
        outgoing: bool,
        warming: bool,
        coverage: Coverage,
    ) {
        let o = self.plan.p;
        let rotation = Quat::from_mat3(&(p.frame().transpose() * o.frame()).as_mat3());
        commands.entity(self.root).insert(
            Transform::from_translation(p.offset(o.up * o.radius()).as_vec3())
                .with_rotation(rotation),
        );
        let steps = (fraction * 16.).round() as u8;
        // A zero-coverage submission is useful only until the terrain
        // pipelines are ready. Keep the warmed buffers resident above the
        // shell without processing the entire grid and ocean every frame.
        let hidden = !warming && steps == if outgoing { 16 } else { 0 };
        if self.coverage != Some((steps, outgoing, hidden)) {
            if self.coverage.map(|(_, _, h)| h) != Some(hidden) {
                commands.entity(self.root).insert(if hidden {
                    Visibility::Hidden
                } else {
                    Visibility::Inherited
                });
            }
            let casts = Self::shadow(steps, outgoing);
            if self.coverage.map(|(n, old, _)| Self::shadow(n, old)) != Some(casts) {
                let casters = std::iter::once(self.root).chain(
                    self.detail
                        .iter()
                        .filter(|d| d.layout != Layout::Meadow)
                        .map(|d| d.entity),
                );
                for part in casters {
                    if casts {
                        commands.entity(part).remove::<NotShadowCaster>();
                    } else {
                        commands.entity(part).insert(NotShadowCaster);
                    }
                }
            }
            // Where both patches overlap, every tree and rock must
            // depth-test against its own generation's ground, even on
            // alternate swaps. At orbital heights the globe's mask is
            // always the low half and there is no visible decoration.
            let low = self.low && !warming && transition(p) == 1.;
            let range = coverage_bundle(if low == outgoing { steps } else { 16 - steps }, low);
            for &part in &self.parts {
                commands.entity(part).insert(range.clone());
            }
            self.coverage = Some((steps, outgoing, hidden));
        }
        for part in &mut self.detail {
            if warming && part.prime != 0 {
                continue;
            }
            part.show(commands, coverage, fraction, outgoing, self.low);
        }
    }
}

impl Ground {
    // A received landing may be several frames ahead of its support.
    // Use the resident geometry, not the CPU request or a half-faded
    // replacement, when first revealing an already parked neighbour.
    pub fn visitor_ready(&self, n: DVec3) -> bool {
        let supported = |r: &Resident| r.plan.pads.supports(n);
        self.active.as_ref().is_some_and(supported)
            && (self.upload.fraction == 0. || self.incoming.as_ref().is_none_or(supported))
    }

    pub(in crate::voyage) fn surface_id(&self, body: usize) -> Option<AssetId<strata::Crust>> {
        self.surfaces.get(body)?.as_ref().map(Handle::id)
    }

    pub(in crate::voyage) fn sand_waves(&self) -> Option<Vec4> {
        let patch = self.active.as_ref().or(self.incoming.as_ref())?;
        (patch.plan.p.body == 2).then(|| patch.plan.chart.sand_waves())
    }

    pub(in crate::voyage) fn shore_masks(&self) -> (strata::Shore, strata::Shore, f32) {
        // Both patch generations share one material. Their two masks may
        // be offset, even when they describe the very same shoreline.
        let current = self
            .active
            .as_ref()
            .filter(|p| p.plan.p.body == 2)
            .map(|p| p.shore);
        let next = self
            .incoming
            .as_ref()
            .filter(|p| p.plan.p.body == 2)
            .map(|p| p.shore);
        let first = current.or(next).unwrap_or_default();
        if let Some(second) = next
            && first != second
            && self.upload.fraction > 0.
        {
            return (first, second, self.upload.fraction);
        }
        (first, strata::Shore::default(), 0.)
    }

    pub fn weight(&self, pos: Position) -> f32 {
        if self.active.as_ref().is_some_and(|o| nearby(o.plan, pos)) {
            transition(pos)
        } else if self.incoming.as_ref().is_some_and(|o| nearby(o.plan, pos)) {
            transition(pos) * self.upload.fraction
        } else {
            0.
        }
    }
    fn prune(&mut self, commands: &mut Commands, p: Position) {
        let retain = |plan| {
            crate::voyage::nav::landable(p.body) && p.altitude <= 185_000. && nearby(plan, p)
        };
        for resident in [&mut self.active, &mut self.incoming] {
            if resident.as_ref().is_some_and(|o| !retain(o.plan)) {
                commands.entity(resident.take().unwrap().root).try_despawn();
            }
        }
        if self.active.is_some()
            && self.upload.fraction == 0.
            && self
                .incoming
                .as_ref()
                .is_some_and(|o| o.plan.pads != self.pads)
        {
            commands
                .entity(self.incoming.take().unwrap().root)
                .try_despawn();
        }
        if self
            .pending
            .is_some_and(|plan| !retain(plan) || plan.pads != self.pads)
        {
            self.pending = None;
        }
        // build_patch() is a synchronous CPU job with no cancellation points.
        // Invalidate its output immediately, but keep the slot occupied
        // until it finishes so successive aborts cannot queue extra builds.
        if self.pending.is_none() && self.task.as_ref().is_some_and(Task::is_finished) {
            self.task = None;
        }
    }
    fn detail_coverage(&mut self, p: Position) -> Coverage {
        if !self
            .active
            .iter()
            .chain(&self.incoming)
            .any(|patch| !patch.detail.is_empty())
        {
            self.coverage = None;
            return Coverage::default();
        }
        let agl = (p.altitude - height(p.body, p.up)).max(0.);
        let goal = Coverage::at(agl as f32);
        let world = p.world();
        let mut coverage = goal;
        // Never carry a previous destination's mask across a jump.
        if let Some((last, mut prior)) = self.coverage
            && world.distance_squared(last) < (40. + 0.10 * agl).powi(2)
            && p.body == 2
        {
            prior.step(goal, self.dt);
            coverage = prior;
        }
        self.coverage = Some((world, coverage));
        coverage
    }
    fn place(&mut self, commands: &mut Commands, p: Position) {
        let coverage = self.detail_coverage(p);
        let opacity = transition(p);
        let fade = self.upload.fraction;
        if let Some(ref mut next) = self.incoming {
            // At orbital heights both patches already have their own fade
            // against the globe. Exchange them at matched coverage there.
            let orbital = self.active.is_some() && opacity < 1.;
            let mut amount = opacity * fade;
            if let Some(ref mut old) = self.active {
                if orbital {
                    old.show(commands, p, opacity, false, false, coverage);
                    amount = if fade >= 1. { opacity } else { 0. };
                } else {
                    old.show(commands, p, fade, true, false, coverage);
                }
            }
            next.show(commands, p, amount, false, fade == 0., coverage);
            if fade >= 1. {
                for part in &next.detail {
                    self.primed |= part.prime;
                }
                if let Some(old) = self.active.take() {
                    commands.entity(old.root).try_despawn();
                }
                self.active = self.incoming.take();
            }
        } else if let Some(ref mut current) = self.active {
            current.show(commands, p, opacity, false, false, coverage);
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
        sun: Vec4,
        horizon: Vec4,
        seconds: f64,
    ) {
        self.stone
            .get_or_insert_with(|| mats.add(material(server, 5)));
        self.surfaces.resize_with(BODIES.len(), Default::default);
        self.surfaces[p.body].get_or_insert_with(|| {
            crust.add(strata::Crust {
                base: material(server, p.body),
                extension: strata::Layers::load(server, p.body, &mut self.grain),
            })
        });
        if p.body == 2 {
            let phase = (seconds.rem_euclid(3600.)) as f32;
            let water = self
                .sea
                .get_or_insert_with(|| seas.add(ocean::material(server)));
            if let Some(mut mat) = seas.get_mut(water) {
                // Keep the diffuse sky during twilight even when the
                // direct key and the foliage transmission have gone dark.
                mat.extension.params = Vec4::new(phase, sun.x, sun.y, sun.z);
                mat.extension.horizon = horizon;
                mat.extension.advance(phase, p.altitude as f32);
                let air = crate::voyage::sky::atmosphere(2).expect("Earth atmosphere");
                mat.extension.zenith = air.zenith.extend(p.radius().recip() as f32);
            }
            let sun_dir = sun.truncate();
            let meadow = self
                .stalks
                .get_or_insert_with(|| foliage.add(vegetation::meadow_material()));
            if let Some(mut mat) = foliage.get_mut(meadow) {
                mat.extension.advance(p, seconds);
                mat.extension.sun = sun_dir.extend(0.32 * sun.w);
            }
            let canopy = self
                .branches
                .get_or_insert_with(|| foliage.add(vegetation::canopy_material(server)));
            if let Some(mut mat) = foliage.get_mut(canopy) {
                mat.extension.advance(p, seconds);
                mat.extension.sun = sun_dir.extend(0.24 * sun.w);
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
        let mut ids = Vec::with_capacity(12);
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
            let canopy = foliage.get(self.branches.as_ref()?)?;
            add(&canopy.base);
            ids.push(canopy.extension.timber.as_ref()?.id());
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
        let shore = if plan.band == 2 && tiles.sea.is_some() {
            strata::Shore::from_ground(&tiles.ground, plan.chart.phase)
        } else {
            strata::Shore::default()
        };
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
        let mut detail = Vec::with_capacity(3);
        // Retain each patch's mask orientation for its entire life. In
        // an altitude fade, exchanging the two halves at upload time
        // would invert every visible grass pixel before progress begins.
        let low = self.active.as_ref().is_some_and(|d| !d.low);
        if let Some(m) = tiles.sea {
            let mesh = meshes.add(m);
            ids.push(mesh.id());
            let part = commands
                .spawn((
                    Mesh3d(mesh),
                    MeshMaterial3d(self.sea.as_ref().unwrap().clone()),
                    ChildOf(root),
                    NotShadowCaster,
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
            detail.push(Detail::new(part, Layout::Stone));
        }
        for (mesh, material, layout) in [
            (tiles.plants, &self.stalks, Layout::Meadow),
            (tiles.foliage, &self.branches, Layout::Canopy),
            (tiles.understory, &self.branches, Layout::Understory),
        ] {
            if let Some(m) = mesh {
                let mesh = meshes.add(m);
                ids.push(mesh.id());
                let mut part = commands.spawn((
                    Mesh3d(mesh),
                    MeshMaterial3d(material.as_ref().unwrap().clone()),
                    ChildOf(root),
                ));
                if layout == Layout::Meadow {
                    part.insert(NotShadowCaster);
                }
                detail.push(Detail::new(part.id(), layout));
            }
        }
        // The mesh upload fence does not imply that every material
        // pipeline has been specialized. Prime each new layout behind
        // the transition once per visit, without any depth or shadow.
        for part in &mut detail {
            let layout = part.layout as u8;
            if self.primed & layout == 0 {
                part.prime = layout;
                commands.entity(part.entity).insert((
                    coverage_bundle(0, false),
                    Visibility::Inherited,
                    NotShadowCaster,
                ));
            }
        }
        let warm = plan.p.body == 2
            && self.active.as_ref().is_some_and(|old| {
                old.plan.p.body == plan.p.body && old.parts.len() >= parts.len()
            })
            && detail.iter().all(|part| part.prime == 0);
        self.incoming = Some(Resident {
            plan,
            shore,
            root,
            parts,
            detail,
            low,
            coverage: None,
        });
        self.upload = Upload {
            submitted: self.frame,
            warm,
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
        sun: Vec4,
        horizon: Vec4,
        seconds: f64,
    ) {
        self.prune(commands, p);
        if !crate::voyage::nav::landable(p.body) || p.altitude > 185_000. {
            return;
        }
        self.prepare(server, mats, crust, seas, foliage, p, sun, horizon, seconds);
        if self.incoming.is_none()
            && self.pending.is_some()
            && self.task.as_ref().is_some_and(Task::is_finished)
            && let Some(textures) = self.textures(server, mats, crust, seas, foliage, p.body)
            && let Some((patch, cache)) = self.task.as_mut().and_then(check_ready)
        {
            self.task = None;
            self.pending = None;
            self.cache = cache;
            let stale = self.active.as_ref().is_some_and(|active| {
                let goal = flight_plan(p, self.velocity, self.pads, Some(active.plan));
                patch.0.stale(active.plan, goal)
            });
            if !stale {
                self.submit(commands, meshes, patch, textures);
            }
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
            let next = flight_plan(p, self.velocity, self.pads, current);
            if current.is_none_or(|o| o.needs(next)) {
                self.pending = Some(next);
                // The single worker owns the rolling sample grid. No lock
                // or clone on the simulation thread, even during a rebase.
                let mut cache = std::mem::take(&mut self.cache);
                self.task = Some(
                    AsyncComputeTaskPool::get()
                        .spawn(async move { ((next, build_patch(next, &mut cache)), cache) }),
                );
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

    fn accepts_both(world: &World, entity: Entity, eye: f32, pixel: i32) -> bool {
        let standard = accepts(world.get::<VisibilityRange>(entity).unwrap(), eye, pixel);
        let tag = world.get::<MeshTag>(entity).unwrap().value;
        assert_eq!(tag & !63, 0x5300_0000);
        let level = (tag & 63) as i32 - 16;
        assert_eq!((0..16).contains(&(pixel + level)), standard);
        standard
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
    fn site_detail_culls_overhead_and_preserves_coverage_during_handover() {
        let mut world = World::new();
        let mut old = Detail::new(world.spawn_empty().id(), Layout::Meadow);
        let mut new = Detail::new(world.spawn_empty().id(), Layout::Meadow);
        for (agl, budget) in [(12_000., 0), (44., 16), (80., 8), (116., 0), (0., 16)] {
            for step in 0..=32 {
                let f = step as f32 / 32.;
                old.show(&mut world.commands(), Coverage::at(agl), f, true, false);
                new.show(&mut world.commands(), Coverage::at(agl), f, false, true);
                world.flush();
                let draws = |part: &Detail, pixel| {
                    let visible = world.get::<Visibility>(part.entity).unwrap();
                    assert_eq!(*visible == Visibility::Hidden, part.last.unwrap() == 0);
                    let accepted = accepts_both(&world, part.entity, agl, pixel);
                    *visible != Visibility::Hidden && accepted
                };
                let mut shaded = 0;
                for pixel in 0..16 {
                    let a = draws(&old, pixel);
                    let b = draws(&new, pixel);
                    assert!(!(a && b));
                    shaded += i32::from(a || b);
                }
                assert_eq!(shaded, budget);
            }
        }
    }

    #[test]
    fn partial_altitude_mask_survives_promotion_without_a_pixel_flip() {
        let mut world = World::new();
        for low in [true, false] {
            let mut patch = Detail::new(world.spawn_empty().id(), Layout::Meadow);
            let mut mask = |f, old| {
                patch.show(&mut world.commands(), Coverage::at(80.), f, old, low);
                world.flush();
                let range = world.get::<VisibilityRange>(patch.entity).unwrap();
                (0..16).map(|i| accepts(range, 80., i)).collect::<Vec<_>>()
            };
            let steady = mask(1., false);
            assert_eq!(steady.iter().filter(|&&p| p).count(), 8);
            assert_eq!(steady, mask(0., true));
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
    fn tide_mask_tracks_the_visible_patch_through_reload_and_handoff() {
        let mut world = World::new();
        let p = sites::orbit(2, sites::CORSICA);
        let make = |world: &mut World, phase: Vec2| {
            let mut bed = Batch::default();
            for h in [-0.5, 0.2] {
                bed.vertex(
                    Vec3::Y * h,
                    [1.; 4],
                    (phase + Vec2::new(0.09, 0.12) * h) / 6.,
                );
            }
            let mesh = bed
                .with_normals(Some(vec![[0., 1., 0.]; 2]))
                .with_inserted_attribute(Mesh::ATTRIBUTE_UV_1, vec![[-0.5f32, 0.], [0.2, 0.]]);
            let root = world.spawn_empty().id();
            Resident {
                shore: strata::Shore::from_ground(&mesh, phase),
                plan: Plan::new(p, None, None),
                root,
                parts: vec![root],
                detail: vec![],
                low: false,
                coverage: None,
            }
        };
        let mut ground = Ground::default();
        let empty = ground.shore_masks();
        ground.incoming = Some(make(&mut world, Vec2::ZERO));
        let first = ground.shore_masks();
        assert_ne!(first, empty);
        ground.active = ground.incoming.take();
        ground.incoming = Some(make(&mut world, Vec2::splat(8.)));
        assert_eq!(ground.shore_masks(), first);
        let next = ground.incoming.as_ref().unwrap().shore;
        assert_ne!(next, first.0);
        for step in 1..=16 {
            ground.upload.fraction = step as f32 / 16.;
            assert_eq!(
                ground.shore_masks(),
                (first.0, next, ground.upload.fraction)
            );
        }
        ground.active = ground.incoming.take();
        assert_eq!(ground.shore_masks(), (next, empty.1, 0.));
        ground.active = None;
        assert_eq!(ground.shore_masks(), empty);
        ground.incoming = Some(make(&mut world, Vec2::ZERO));
        assert_eq!(ground.shore_masks(), first);
    }

    #[test]
    fn parked_arrival_waits_for_its_stand_but_not_an_unrelated_rebuild() {
        let mut world = World::new();
        let mut ship = sites::orbit(1, 1);
        ship.altitude = height(1, ship.up) + f64::from(ships::GROUND_CLEARANCE);
        let mut eye = ship;
        eye.advance(-DVec3::X * 100.);
        let home = Some(Landing::at(eye));
        let pads = Pads::from(home).near(eye, home, Mode::Walk, std::iter::once((ship, true)));
        let mut patch = |stands| {
            let root = world.spawn_empty().id();
            Resident {
                shore: strata::Shore::default(),
                plan: Plan::new(eye, stands, None),
                root,
                parts: vec![root],
                detail: vec![],
                low: false,
                coverage: None,
            }
        };
        let mut ground = Ground {
            active: Some(patch(Pads::from(home))),
            incoming: Some(patch(pads)),
            pads,
            ..default()
        };
        assert!(!ground.visitor_ready(ship.up));
        ground.upload.fraction = 0.8;
        assert!(!ground.visitor_ready(ship.up));
        let another = patch(pads);
        ground.upload.fraction = 1.;
        ground.place(&mut world.commands(), eye);
        assert!(ground.visitor_ready(ship.up));
        ground.incoming = Some(another);
        ground.upload.fraction = 0.5;
        assert!(ground.visitor_ready(ship.up));
    }

    #[test]
    fn orbital_patch_primes_once_then_sleeps_until_visible() {
        let mut world = World::new();
        let mut p = sites::orbit(2, sites::CORSICA);
        p.altitude = 130_000.;
        let root = world.spawn_empty().id();
        let mut ground = Ground {
            incoming: Some(Resident {
                shore: strata::Shore::default(),
                plan: Plan::new(p, None, None),
                root,
                parts: vec![root],
                detail: vec![],
                low: false,
                coverage: None,
            }),
            ..default()
        };
        for (alt, progress, expected) in [
            (130_000., 0., Visibility::Inherited),
            (130_000., 0.2, Visibility::Hidden),
            (120_000., 1., Visibility::Hidden),
            (76_000., 1., Visibility::Inherited),
            (101_000., 1., Visibility::Hidden),
        ] {
            p.altitude = alt;
            ground.upload.fraction = progress;
            ground.place(&mut world.commands(), p);
            world.flush();
            assert_eq!(*world.get::<Visibility>(root).unwrap(), expected);
        }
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
                shore: strata::Shore::default(),
                plan: Plan::new(p, None, None),
                root,
                parts: vec![root],
                detail: vec![],
                low: false,
                coverage: None,
            }
        };
        ground.incoming = Some(make(&mut world));
        assert_eq!(ground.weight(p), 0.);
        ground.upload.fraction = 0.5;
        assert_eq!(ground.weight(p), 0.5);
        ground.active = Some(make(&mut world));
        ground.incoming.as_mut().unwrap().low = true;
        let old = ground.active.as_ref().unwrap().root;
        let new = ground.incoming.as_ref().unwrap().root;
        for step in 0..=16 {
            ground.upload.fraction = step as f32 / 16.;
            ground.place(&mut world.commands(), p);
            world.flush();
            assert_eq!(ground.weight(p), 1.);
            assert_eq!(world.get_entity(old).is_ok(), step < 16);
            assert!(world.get_entity(new).is_ok());
            if step < 16 {
                for pixel in 0..16 {
                    let before = accepts_both(&world, old, 240., pixel);
                    let after = accepts_both(&world, new, 240., pixel);
                    assert_ne!(before, after);
                }
                assert_eq!(world.get::<NotShadowCaster>(old).is_none(), step < 8);
            }
            assert_eq!(world.get::<NotShadowCaster>(new).is_none(), step >= 8);
        }
        assert!(ground.incoming.is_none());
        let mut elsewhere = p;
        elsewhere.up = -p.up;
        assert_eq!(ground.weight(elsewhere), 0.);
        ground.prune(&mut world.commands(), elsewhere);
        world.flush();
        assert!(world.get_entity(new).is_err());
    }

    #[test]
    fn changing_body_removes_both_generations_and_invalidates_the_earth_job() {
        let mut world = World::new();
        let p = sites::orbit(2, sites::CORSICA);
        let earth = Plan::new(p, None, None);
        let mut resident = || {
            let root = world.spawn(Mesh3d::default()).id();
            let sea = world
                .spawn((ChildOf(root), MeshMaterial3d::<Sea>::default()))
                .id();
            let trees = world
                .spawn((ChildOf(root), MeshMaterial3d::<Foliage>::default()))
                .id();
            Resident {
                shore: strata::Shore::default(),
                plan: earth,
                root,
                parts: vec![root, sea, trees],
                detail: vec![],
                low: false,
                coverage: None,
            }
        };
        let mut ground = Ground {
            active: Some(resident()),
            incoming: Some(resident()),
            pending: Some(earth),
            ..default()
        };
        ground.upload.fraction = 0.5;
        let parts: Vec<_> = ground
            .active
            .iter()
            .chain(&ground.incoming)
            .flat_map(|resident| resident.parts.iter().copied())
            .collect();
        assert_eq!(parts.len(), 6);
        let mut moon = Position::anchor(3);
        moon.altitude = 1000.;
        ground.prune(&mut world.commands(), moon);
        world.flush();
        for part in parts {
            assert!(
                world.get_entity(part).is_err(),
                "retained Earth part {part:?}"
            );
        }
        assert!(ground.active.is_none() && ground.incoming.is_none() && ground.pending.is_none());
        assert_eq!(ground.weight(moon), 0.);
    }

    #[test]
    fn descent_leads_the_fade_and_stays_resident_when_braking() {
        let mut p = sites::orbit(2, sites::CORSICA);
        let level = height(2, p.up);
        let pads = Pads::default();
        let mut current = Plan::new(p, pads, None);
        for (agl, band, close) in [(19_500., 1, false), (1780., 2, false), (232., 2, true)] {
            p.altitude = level + agl;
            let forecast = flight_plan(p, Vec3::NEG_Y * 3600., pads, Some(current));
            assert_eq!((forecast.band, forecast.close), (band, close));
            assert_eq!(forecast.p.altitude, p.altitude);
            let still = flight_plan(p, Vec3::ZERO, pads, Some(forecast));
            assert!(!forecast.needs(still));
            current = forecast;
        }
        // An old orbital patch can still be resident after a teleport or
        // a delayed upload. That must not advance the *blade* threshold
        // by an orbital prediction distance.
        for (agl, band) in [(560., 2), (2310., 1)] {
            p.altitude = level + agl;
            let skipped = flight_plan(p, Vec3::NEG_Y * 4200., pads, None);
            assert_eq!((skipped.band, skipped.close), (band, false));
            assert!(!skipped.needs(flight_plan(p, Vec3::ZERO, pads, Some(skipped))));
        }
    }

    #[test]
    fn fast_flight_predicts_the_patch_but_never_moves_a_landing_site() {
        let mut p = sites::orbit(2, sites::CORSICA);
        p.altitude = height(2, p.up) + 120.;
        let (next, _) = prefetch(p, Vec3::new(800., -200., 0.), None);
        let lead = p.offset(next.world());
        assert!((59.0..60.0).contains(&lead.x));
        assert_eq!(next.altitude, p.altitude);
        assert_eq!(prefetch(p, Vec3::X * 800., Some(Landing::at(p))).0.up, p.up);
        assert_eq!(prefetch(p, Vec3::Y * 900., None).0.up, p.up);
    }

    #[test]
    fn steep_terrain_cannot_erase_a_whole_layer_in_one_frame() {
        for (layout, mid) in [
            (Layout::Meadow, 80.),
            (Layout::Canopy, 1395.),
            (Layout::Stone, 6250.),
            (Layout::Understory, 208.5),
        ] {
            assert_eq!(Coverage::at(mid).pixels(layout), 8);
            for (dt, steps) in [(0.1, 8), (1. / 60., 15), (1. / 240., 60)] {
                let mut budget = Coverage::at(10_000.);
                for (target, expected) in [(0., 16), (10_000., 0)] {
                    for _ in 0..steps {
                        let last = budget.pixels(layout);
                        budget.step(Coverage::at(target), dt);
                        assert!(budget.pixels(layout).abs_diff(last) <= 2);
                    }
                    assert_eq!(budget.pixels(layout), expected);
                }
            }
        }
    }

    #[test]
    fn warm_layouts_wait_for_their_mesh_even_when_other_pipelines_are_busy() {
        let mut upload = Upload {
            warm: true,
            ..default()
        };
        for frame in 1..=20 {
            upload.advance(frame, 0, 1. / 60.);
        }
        assert_eq!(upload.fraction, 0.);
        upload.confirmed.store(true, Ordering::Release);
        for frame in 21..25 {
            upload.advance(frame, 0, 1. / 60.);
            assert_eq!(upload.fraction, 0.);
        }
        upload.advance(25, 0, 1. / 60.);
        assert!(upload.fraction > 0. && upload.fraction < 0.08);
    }

    #[test]
    fn warm_handoffs_change_two_cells_at_thirty_hz_and_catch_up_below_twenty_four() {
        for (hz, cells, frames) in [(30., 2, 8), (15., 3, 6)] {
            let mut upload = Upload {
                warm: true,
                confirmed: AtomicBool::new(true),
                ..default()
            };
            for frame in 1..=frames {
                upload.advance(40 + frame, 3, 1. / hz);
                assert_eq!(
                    (upload.fraction * 16.).round() as u64,
                    (frame * cells).min(16)
                );
            }
        }
    }

    #[test]
    fn moving_over_a_drop_keeps_the_near_side_of_the_track_resolved() {
        let mut p = sites::orbit(2, 1);
        p.altitude = height(2, p.up) + 2_400.;
        let far = Plan::new(p, None, None);
        assert_eq!(far.band, 1);
        for (clearance, grass, brush) in [
            (100., true, true),
            (405., false, true),
            (1_300., false, false),
        ] {
            let plan = Plan::over_track(p, Pads::default(), Some(far), 0., Some(clearance));
            assert_eq!((plan.band, plan.close, plan.understory), (2, grass, brush));
            assert_eq!(plan.p.up, p.up);
            assert_eq!(plan.p.altitude, p.altitude);
        }
        // A rising ridge ahead must also win over a higher eye.
        p.altitude = height(2, p.up) + 100.;
        assert!(Plan::over_track(p, Pads::default(), Some(far), 0., Some(2400.)).close);
    }

    #[test]
    fn a_reversal_shortens_the_lead_and_rejects_a_redundant_upload() {
        let mut p = sites::orbit(2, 1);
        p.altitude = height(2, p.up) + 610.;
        let here = Plan::new(p, None, None);
        let pads = Pads::default();
        let v = Vec3::X * 265.;
        let outbound = flight_plan(p, v, pads, Some(here));
        let inbound = flight_plan(p, -v, pads, Some(outbound));
        let span = |plan: Plan| p.up.distance(plan.p.up) * p.radius();
        assert!((145. ..146.).contains(&span(outbound)));
        assert!((72. ..73.).contains(&span(inbound)));
        assert!(outbound.stale(here, here));
        // A correction to the active patch must still be accepted
        // when it is the only replacement on its way.
        let mut next = p;
        next.advance(DVec3::X * 340.);
        let goal = Plan::new(next, None, Some(here));
        assert!(here.needs(goal));
        assert!(!outbound.stale(here, goal));
    }

    #[test]
    fn a_hard_reversal_skips_only_a_wrong_way_refresh_of_the_same_layout() {
        let mut p = sites::orbit(2, 1);
        p.up = nav::normal(0., -150.);
        p.east = nav::east(p.up);
        p.altitude = 1000.;
        let active = Plan::new(p, None, None);
        let v = Vec3::X * 680.;
        let goal = |v| flight_plan(p, v, Pads::default(), Some(active));
        let outbound = goal(v);
        let mut inbound = goal(-v);
        assert!(active.needs(outbound) && active.needs(inbound));
        assert!(outbound.stale(active, inbound));
        assert!(!outbound.stale(active, goal(v * 1.1)));
        inbound.understory = true;
        assert!(!outbound.stale(active, inbound));
    }
}
