//! The only bridge between simulations is this ephemeral return address and
//! livery. A Sol checkpoint never serializes a pixel world or character.
use super::nav::{BODIES, Mode, Position};
use bevy::prelude::*;
use serde::{Deserialize, Serialize};
use std::{
    io,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Journal {
    version: u8,
    /// A borrowed deck is a live coordinate frame. Never serialize it as
    /// the owner's personal position, including saves issued by equipment.
    #[serde(skip)]
    pub berth: Option<Berth>,
    pub ship: Position,
    pub walker: Option<Position>,
    pub mode: Mode,
    // Inertial state and ephemeris epoch form one checkpoint.
    pub sim: super::dynamics::Sim,
    pub utc: f64,
    pub elapsed: f64,
    pub visits: u64,
    pub orbital: u64,
    pub samples: u64,
    pub sites: u32,
    #[serde(default)]
    pub cabin: super::rooms::Manifest,
    #[serde(default)]
    pub ops: super::missions::Operations,
    // Only an explicitly plotted destination survives a checkpoint. This is
    // a chart marker, never a running course or an instruction to warp.
    #[serde(default)]
    pub plotted: Option<(usize, usize)>,
    pub kilometres: f64,
    #[serde(default)]
    pub track: super::coop::Track,
}
#[derive(Clone, Debug)]
pub(super) struct Berth {
    pub sim: Box<super::dynamics::Sim>,
    pub utc: f64,
    pub ship: Position,
    pub walker: Option<Position>,
    pub mode: Mode,
    pub chart: Option<(usize, usize)>,
}
pub(super) fn utc_now() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(946728000., |d| d.as_secs_f64())
}
impl Journal {
    pub fn new(body: usize) -> Self {
        Self {
            version: 2,
            berth: None,
            ship: Position::anchor(body),
            walker: None,
            mode: Mode::Flight,
            utc: utc_now(),
            sim: Default::default(),
            elapsed: 0.,
            visits: 1 << body,
            orbital: 0,
            samples: 0,
            sites: 0,
            cabin: default(),
            ops: default(),
            plotted: None,
            kilometres: 0.,
            track: default(),
        }
    }
    pub(super) fn return_to_ship(&mut self) {
        if let Some(b) = self.berth.take() {
            self.ship = b.ship;
            self.sim = *b.sim;
            if self.sim.state.body == b.ship.body && self.sim.state.r.length_squared() > 1. {
                // A borrowed deck is a virtual berth. Restore the parked
                // vehicle in the same geographic frame at the new epoch.
                let q = self.sim.state.retime(b.utc, self.utc);
                self.sim.vehicle.attitude = q * self.sim.vehicle.attitude;
                self.sim.vehicle.omega = q * self.sim.vehicle.omega;
            }
            self.walker = b.walker;
            self.mode = b.mode;
            self.plotted = b.chart;
        }
    }
    pub fn valid(&self) -> bool {
        self.version == 2
            && self.utc.is_finite()
            && self.sim.valid()
            && self.track.valid()
            && self.ship.valid()
            && self
                .plotted
                .is_none_or(|(b, i)| b < BODIES.len() && i < super::sites::count(b).max(1))
            && (0.0..1e12).contains(&self.elapsed)
            && (0.0..1e20).contains(&self.kilometres)
            && self.visits < 1 << BODIES.len()
            && self.samples < 1 << BODIES.len()
            && self.samples & (0b1111 << 5) == 0
            && self.sites < (1 << super::sites::TOTAL)
            && self.cabin.valid(self)
            && self.ops.valid(self)
            && self.orbital < 1 << BODIES.len()
            && (self.mode == Mode::Flight || crate::voyage::nav::landable(self.ship.body))
            && (crate::voyage::nav::landable(self.ship.body)
                || self.ship.altitude >= self.ship.radius() * 0.08)
            && match (self.mode, self.walker) {
                (Mode::Walk | Mode::Flight, Some(p)) => {
                    p.valid() && p.body == self.ship.body && super::boarding::stable(self)
                }
                (Mode::Landed | Mode::Flight, None) => true,
                _ => false,
            }
    }
    /// Preserve geodetic coordinates and deck space. Re-anchor a parked
    /// vessel only if it rested on the old terrain. Validate the original
    /// walker before moving anyone, including flood recovery.
    fn align_ground(&mut self) {
        use super::{boarding, handling, ships, terrain};
        if self.version != 2 {
            return;
        }
        boarding::restore_clearance(self);
        let ship = self.ship;
        if !ship.valid()
            || !crate::voyage::nav::landable(ship.body)
            || (self.ground() && (self.mode == Mode::Walk) != self.walker.is_some())
            || self
                .walker
                .is_some_and(|p| !p.valid() || p.body != ship.body)
        {
            return;
        }
        let keel = f64::from(ships::GROUND_CLEARANCE);
        let target = if self.ground() {
            let level = terrain::height(ship.body, ship.up);
            // A short adjustment can fall inside the general 35 mm save
            // tolerance. Match the old stop before accepting that save.
            if (ship.altitude - keel - level).abs() < 1e-5
                && let Some(mut p) = self.walker
                && boarding::restore_apron(ship, &mut p)
                && !terrain::is_water(p)
            {
                self.walker = Some(p);
                return;
            }
            if (ship.altitude - keel - level).abs() < 1e-5
                && self.valid()
                && !self.walker.is_some_and(terrain::is_water)
            {
                return;
            }
            let outside = self
                .walker
                .filter(|&p| boarding::deck::local(ship, p).length_squared() >= 43. * 43.);
            if !terrain::legacy::anchored(ship, keel, outside) {
                return;
            }
            level + keel
        } else {
            // Include the wingtips and both ends even when the ship
            // centre is already clear. Use the same rule as steering.
            let floor = handling::floor(ship, 0., None);
            if ship.altitude >= floor || !self.valid() {
                return;
            }
            floor
        };
        let mut moved = ship;
        moved.altitude = target;
        let submerged = self.ground() && terrain::is_water(moved);
        if submerged {
            // A ship cannot park on water. Restore the same hover
            // height as a normal takeoff, over the original coordinates.
            moved.altitude = handling::floor(moved, 0., None) + 80.;
        }
        if let Some(mut p) = self.walker {
            let local = boarding::deck::local(ship, p);
            if local.length_squared() < 43. * 43. {
                if !(self.ground() && boarding::restore_level(ship, moved, &mut p)) {
                    if !boarding::stable(self) {
                        return;
                    }
                    boarding::deck::place(moved, &mut p, local.xz(), local.y);
                }
            } else {
                if !self.ground() {
                    return;
                }
                p.altitude = terrain::local_height(p.body, p.up, Some(terrain::Landing::at(moved)));
                if !submerged && terrain::is_water(p) {
                    // The old beach is gone. Return to a dry exit, or to
                    // the pilot's seat if all four exits are flooded.
                    self.ship = moved;
                    if !super::disembark(self) {
                        self.walker = None;
                        self.mode = Mode::Landed;
                    }
                    return;
                }
            }
            self.walker = Some(p);
        }
        self.ship = moved;
        if submerged {
            self.mode = Mode::Flight;
            // Preserve a passenger on a sealed deck. A suit outside or
            // on the exposed lift returns to the controls before takeoff.
            if !boarding::stable(self) {
                self.walker = None;
            }
        }
    }
    pub fn eye(&self) -> Position {
        // The in-flight camera is mounted in the moving hull frame. A
        // passenger's stored foot position is only a deck coordinate.
        if self.ground() {
            self.walker.unwrap_or(self.ship)
        } else {
            self.ship
        }
    }
    pub fn ground(&self) -> bool {
        self.mode != Mode::Flight
    }
    // Check the anchor at the persistence boundary, independently of the
    // deck checks used during boarding and takeoff.
    fn anchored(&self) -> bool {
        use super::{ships, terrain};
        !self.ground() || {
            let p = self.ship;
            let level = terrain::height(p.body, p.up) + f64::from(ships::GROUND_CLEARANCE);
            (level - p.altitude).abs() < 0.001 && !terrain::is_water(p)
        }
    }
    pub fn record(&mut self) -> bool {
        let mask = 1 << self.ship.body;
        let mut discovered = false;
        if self.mode == Mode::Walk
            && let Some(p) = self.walker
            && let Some(i) = super::sites::near(p)
        {
            let flag = super::sites::flag(p.body, i);
            discovered = flag != 0 && self.sites & flag == 0;
            self.sites |= flag;
        }
        let records = if self.mode == Mode::Walk {
            &mut self.samples
        } else {
            &mut self.orbital
        };
        let fresh = *records & mask == 0;
        *records |= mask;
        fresh || discovered
    }
}

fn file_for(root: &Path, name: &str) -> PathBuf {
    root.join("voyage").join(format!(
        "{:016x}.json",
        xxhash_rust::xxh3::xxh3_64(name.as_bytes())
    ))
}
pub(super) fn path(name: &str) -> PathBuf {
    file_for(&crate::save::saves_dir(), name)
}

pub(super) fn read(file: &Path) -> io::Result<Option<Journal>> {
    Ok(archive(file)?.map(|(log, _)| log))
}

fn archive(file: &Path) -> io::Result<Option<(Journal, Vec<u8>)>> {
    let bytes = match std::fs::read(file) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let mut log: Journal = serde_json::from_slice(&bytes)?;
    if log.sim.state.r.length_squared() == 0. {
        log.align_ground();
    }
    if !log.valid() || !log.anchored() {
        return Err(io::Error::other("invalid Sol coordinates or version"));
    }
    Ok(Some((log, bytes)))
}
fn save(file: &Path, log: &Journal) -> io::Result<()> {
    if !log.valid() || !log.anchored() {
        return Err(io::Error::other("refusing invalid Sol checkpoint"));
    }
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent)?;
    }
    // Preserve a corrupt/future archive for recovery, even if changed mid-flight.
    if let Some((_, bytes)) = archive(file)? {
        // Keep the exact original archive when it predates the new terrain.
        horizon_server_files::durable::write(&file.with_extension("bak"), &bytes)?;
    }
    horizon_server_files::durable::write(file, &serde_json::to_vec(log)?)
}

#[derive(Resource)]
pub(super) struct Passport {
    #[cfg(test)]
    pub test_path: Option<PathBuf>,
    pub home: Option<String>,
    pub variant: usize,
    pub paint: Color,
    pub trim: Color,
    pub log: Journal,
}
// Disposable low orbits keep the Sun to port at the current UTC.
// Look along the terminator. The dip of the visible limb is different
// on each world, so a fixed pitch would clip part of the foreground.
fn rim_view(p: &mut Position, utc: f64) {
    let sun = super::nav::sun(p.body, utc);
    let east = super::nav::east(sun);
    let north = sun.cross(east);
    let (latitude, elevation, height): (f64, f64, f64) = match p.body {
        0 => (29., 8.5, 94000.),
        3 => (-24., 6., 72000.),
        _ => (-12., 4., 112000.),
    };
    let (sy, cy) = latitude.to_radians().sin_cos();
    let (sl, cl) = elevation.to_radians().sin_cos();
    p.up = (sun * sl + (east * cy + north * sy) * cl).normalize();
    p.east = super::nav::east(p.up);
    p.altitude = height;
    let local = p.frame().transpose() * sun;
    p.yaw = ((-local.x).atan2(-local.z) - std::f64::consts::FRAC_PI_2) as f32;
    p.pitch = (-(p.radius() / (p.radius() + height)).acos() - 10_f64.to_radians()) as f32;
}

impl Passport {
    pub fn open(home: &str, appearance: &crate::save::Appearance, model: &str) -> io::Result<Self> {
        let color = |s: &str| {
            Srgba::hex(s)
                .map(Color::Srgba)
                .unwrap_or(Color::srgb(0.27, 0.63, 0.82))
        };
        let variant = crate::data::SHIP_MODEL_NAMES
            .iter()
            .position(|&(key, _)| key == model)
            .unwrap_or(3);
        // The first arrival must already be resumable if the player quits
        // during an automatic descent or an interplanetary transfer.
        let file = path(home);
        let log = if let Some(record) = read(&file)? {
            record
        } else {
            if file.with_extension("bak").exists() {
                return Err(io::Error::other(
                    "restore the existing Sol backup before resuming",
                ));
            }
            let mut arrival = Journal::new(2);
            arrival.ops.pause_tracking();
            save(&file, &arrival)?;
            arrival
        };
        Ok(Self {
            #[cfg(test)]
            test_path: None,
            home: Some(home.into()),
            variant,
            paint: color(&appearance.suit),
            trim: color(&appearance.trim),
            log,
        })
    }
    pub fn preview(name: &str, walk: bool) -> Self {
        let rim = [("moon-rim", 3), ("mercury-rim", 0), ("mars-rim", 4)]
            .into_iter()
            .find_map(|(code, id)| code.eq_ignore_ascii_case(name).then_some(id));
        let id = rim
            .or_else(|| {
                BODIES
                    .iter()
                    .position(|b| b.code.eq_ignore_ascii_case(name))
            })
            .unwrap_or(if name.eq_ignore_ascii_case("moon") {
                3
            } else {
                2
            });
        let mut log = Journal::new(id);
        let marsh = name.eq_ignore_ascii_case("marsh");
        let grove = name.eq_ignore_ascii_case("grove");
        let surf = name.eq_ignore_ascii_case("surf");
        let coast = surf || grove || name.eq_ignore_ascii_case("coast");
        // Disposable, reproducible viewpoints. Use the same terrain,
        // weather and ship systems as a normal expedition.
        if name.eq_ignore_ascii_case("massif") {
            log.ship.up = super::nav::normal(27.906, 86.910);
            log.ship.east = super::nav::east(log.ship.up);
            log.ship.altitude = (super::terrain::height(2, log.ship.up) + 530.).max(8720.);
            log.ship.yaw = -8_f32.to_radians();
            log.ship.pitch = -7_f32.to_radians();
        } else if name.eq_ignore_ascii_case("cumulus") {
            // At 2027-01-01 08:45 UTC the first cloud wall opens into a
            // gap, with a second bank several kilometres beyond it.
            log.ship.up = super::nav::normal(1.36, 93.70);
            log.ship.east = super::nav::east(log.ship.up);
            log.ship.altitude = 3680.;
            log.ship.yaw = 22.5_f32.to_radians();
            log.ship.pitch = 0.;
        } else if name.eq_ignore_ascii_case("cloudbank") || name.eq_ignore_ascii_case("cloudbase") {
            let low = name.eq_ignore_ascii_case("cloudbase");
            log.ship.up = super::nav::normal(2.34, if low { 96.116 } else { 96.26 });
            log.ship.east = super::nav::east(log.ship.up);
            log.ship.altitude = if low { 2890. } else { 4820. };
            log.ship.yaw = if low { 1.07 } else { -0.24 };
            log.ship.pitch = if low { 0.07 } else { -0.11 };
        } else if marsh {
            // Natural clearing on an Amazonian alluvial terrace. The
            // ship, ramp and footpath use the normal unaltered terrain.
            log.ship.up = super::nav::normal(-3.1489284467462393, -62.13250297765241);
            log.ship.east = super::nav::east(log.ship.up);
            log.ship.yaw = -165_f32.to_radians();
        } else if coast {
            log.ship = super::sites::orbit(2, super::sites::CORSICA);
            log.ship.altitude = super::terrain::height(2, log.ship.up) + 94.;
            log.ship.yaw = super::sites::COAST_YAW;
            log.ship.pitch = -13_f32.to_radians();
        }
        if rim.is_some() && !walk {
            rim_view(&mut log.ship, log.utc);
        } else if name.eq_ignore_ascii_case("entry") && !walk {
            super::aero::preview_position(&mut log);
        } else if name.eq_ignore_ascii_case("window") {
            super::rooms::window_preview(&mut log);
        } else if name.eq_ignore_ascii_case("decks") {
            super::rooms::preview(&mut log);
        } else if (walk || grove || marsh || surf) && crate::voyage::nav::landable(id) {
            super::land(&mut log);
            super::disembark(&mut log);
            // A normal EVA faces the airlock. Keep the bay in view for this preview.
            if marsh && let Some(walker) = &mut log.walker {
                walker.advance(bevy::math::DVec3::new(-37.95, 0., 2.));
                walker.altitude = super::terrain::height(2, walker.up);
                walker.yaw = 93_f32.to_radians();
                walker.pitch = 8_f32.to_radians();
            } else if coast && let Some(walker) = &mut log.walker {
                if surf {
                    // Place the pilot at the dry edge of the western cove.
                    // Use the normal Corsica landing for the return trip.
                    walker.up = super::nav::normal(42.295827, 8.644276);
                    walker.east = super::nav::east(walker.up);
                    walker.altitude = super::terrain::height(2, walker.up);
                    walker.yaw = 131_f32.to_radians();
                    walker.pitch = -12_f32.to_radians();
                } else if grove {
                    // A clear 39 m traverse from the starboard lift. Keep
                    // the original ship and apron so the pilot can return.
                    let bearing = 115_f64.to_radians();
                    walker.advance(bevy::math::DVec3::new(bearing.cos(), 0., bearing.sin()) * 39.);
                    walker.altitude = super::terrain::height(2, walker.up);
                    walker.yaw = 175_f32.to_radians();
                    walker.pitch = 9_f32.to_radians();
                } else {
                    walker.yaw = 111_f32.to_radians();
                    walker.pitch = -1.25_f32.to_radians();
                }
            }
        }
        Self {
            #[cfg(test)]
            test_path: None,
            home: None,
            variant: super::ships::MODELS
                .iter()
                .position(|path| {
                    path.rsplit('/')
                        .next()
                        .and_then(|file| file.strip_suffix(".glb"))
                        .is_some_and(|model| model.eq_ignore_ascii_case(name))
                })
                .unwrap_or_default(),
            paint: Color::srgb(0.87, 0.31, 0.10),
            trim: Color::srgb(0.92, 0.34, 0.1),
            log,
        }
    }
    pub fn checkpoint(&self) -> bool {
        self.write_journal(&self.log)
    }
    pub(super) fn write_journal(&self, log: &Journal) -> bool {
        let mut home;
        let log = if log.berth.is_some() {
            home = log.clone();
            home.return_to_ship();
            &home
        } else {
            log
        };
        #[cfg(test)]
        if let Some(file) = &self.test_path {
            return save(file, log).is_ok();
        }
        if let Some(home) = &self.home
            && let Err(e) = save(&path(home), log)
        {
            error!("Could not save Sol expedition: {e}");
            return false;
        }
        true
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rim_previews_follow_the_sun_without_moving_the_landing_sites() {
        for (name, body) in [("MOON-rim", 3), ("mercury-rim", 0), ("mars-rim", 4)] {
            let preview = Passport::preview(name, false);
            assert!(preview.home.is_none() && preview.log.walker.is_none());
            assert_eq!(preview.log.mode, Mode::Flight);
            let mut p = preview.log.ship;
            assert_eq!(p.body, body);
            for day in (0..750).step_by(9) {
                let utc = 1767225600. + 86400. * f64::from(day);
                rim_view(&mut p, utc);
                assert!(p.valid());
                let sun = p.frame().transpose() * super::super::nav::sun(body, utc);
                let local = Quat::from_rotation_y(-p.yaw) * sun.as_vec3();
                assert!(local.x < -0.98 && local.z.abs() < 1e-5);
                assert!((0.06..0.16).contains(&local.y));
                let dip = (p.radius() / (p.radius() + p.altitude)).acos();
                assert!(((p.pitch as f64 + dip).to_degrees() + 10.).abs() < 1e-4);
            }
        }
    }

    #[test]
    fn marsh_preview_reaches_the_reed_belt_on_foot_and_keeps_the_lift_clear() {
        use crate::voyage::terrain;
        let pass = Passport::preview("marsh", false);
        let ship = pass.log.ship;
        let end = pass.log.walker.unwrap();
        assert!(pass.home.is_none() && pass.log.valid());
        assert_eq!(terrain::landing_hazard(ship), None);
        assert!(!terrain::is_water(end));
        let mut log = Journal::new(2);
        log.ship = ship;
        super::super::land(&mut log);
        assert!(super::super::disembark(&mut log));
        let start = log.walker.unwrap();
        assert!((start.world().distance(end.world()) - 38.).abs() < 0.3);
        assert!(terrain::Footpath::stations(start).clear_leg(ship, end));
        assert!(terrain::Footpath::stations(end).clear_leg(ship, start));
    }

    #[test]
    fn surf_preview_faces_the_sea_from_a_clear_dry_bank() {
        use crate::voyage::terrain;
        let pass = Passport::preview("surf", false);
        let ship = pass.log.ship;
        let mut p = pass.log.walker.unwrap();
        assert!(pass.home.is_none() && pass.log.valid());
        assert_eq!(terrain::landing_hazard(ship), None);
        assert!(
            !terrain::is_water(p) && (0.1..0.75).contains(&p.altitude),
            "{p:?}"
        );
        let (s, c) = (p.yaw as f64).sin_cos();
        let bearing = bevy::math::DVec3::new(-s, 0., -c);
        let mut inland = p;
        inland.advance(-bearing * 4.);
        inland.altitude = terrain::height(2, inland.up);
        assert!(terrain::Footpath::stations(inland).clear_leg(ship, p));
        p.advance(bearing * 5.);
        assert!(terrain::is_water(p));
    }

    #[test]
    fn grove_preview_keeps_a_clear_round_trip_to_the_parked_ship() {
        use crate::voyage::terrain;
        let pass = Passport::preview("grove", false);
        let coast = Passport::preview("coast", true);
        assert!(pass.home.is_none() && pass.log.valid());
        let ship = pass.log.ship;
        assert_eq!(coast.log.ship.world(), ship.world());
        assert_eq!(terrain::landing_hazard(ship), None);
        let start = coast.log.walker.unwrap();
        let end = pass.log.walker.unwrap();
        assert!((start.world().distance(end.world()) - 39.).abs() < 1.5);
        assert!(terrain::Footpath::stations(start).clear_leg(ship, end));
        assert!(terrain::Footpath::stations(end).clear_leg(ship, start));
    }

    #[test]
    fn isolated_checkpoints_guard_unknown_versions_and_malformed_saves() {
        let root = std::env::temp_dir().join(format!("starforge-sol-test-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let file = file_for(&root, "../../pixel");
        assert!(file.starts_with(root.join("voyage")));
        assert_ne!(file, file_for(&root, "pixel"));
        let sentinel = root.join("world.json");
        std::fs::write(&sentinel, b"unchanged").unwrap();
        let mut log = Journal::new(4);
        log.record();
        save(&file, &log).unwrap();
        super::super::land(&mut log);
        super::super::disembark(&mut log);
        log.record();
        save(&file, &log).unwrap();
        let copy = read(&file).unwrap().unwrap();
        assert_eq!(copy.mode, Mode::Walk);
        assert_eq!((copy.orbital, copy.samples), (16, 16));
        assert_eq!(
            read(&file.with_extension("bak")).unwrap().unwrap().mode,
            Mode::Flight
        );
        let raw = std::fs::read_to_string(&file).unwrap();
        assert!(raw.contains("\"exotic_matter\""));
        for token in [
            "inventory",
            "pixel",
            "equipment",
            "quests",
            "char",
            "garage",
        ] {
            assert!(!raw.contains(token));
        }
        std::fs::write(&file, "broken").unwrap();
        assert!(save(&file, &log).is_err());
        assert_eq!(std::fs::read(&file).unwrap(), b"broken");
        let mut detached = Journal::new(4);
        detached.mode = Mode::Landed;
        detached.ship.pitch = 0.;
        let bytes = serde_json::to_vec(&detached).unwrap();
        std::fs::write(&file, &bytes).unwrap();
        assert!(read(&file).is_err());
        assert!(save(&file, &log).is_err());
        assert_eq!(std::fs::read(&file).unwrap(), bytes);
        assert!(save(&root.join("empty.json"), &detached).is_err());
        assert_eq!(std::fs::read(&sentinel).unwrap(), b"unchanged");
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn old_fixed_inclined_lift_checkpoint_can_be_migrated_once() {
        use super::super::{boarding::deck, land, ships, terrain};
        for body in 0..5 {
            let mut log = Journal::new(body);
            land(&mut log);
            log.mode = Mode::Walk;
            let ship = log.ship;
            let mut p = ship;
            let axis = ship.frame()
                * bevy::math::DMat3::from_rotation_y(ship.yaw as f64)
                * bevy::math::DMat3::from_quat(terrain::stance(ship).as_dquat().normalize());
            let q = bevy::math::DVec3::new(
                f64::from(deck::OUTER.x),
                f64::from(ships::PLATFORM_FLOOR),
                -12.,
            );
            let old = ship.world() + axis * q;
            p.up = old.normalize();
            p.east = (p.east - p.up * p.up.dot(p.east)).normalize();
            p.altitude = old.length() - ship.radius();
            log.walker = Some(p);
            let mut floating = log.clone();
            floating.walker.as_mut().unwrap().altitude += 2.3;
            floating.align_ground();
            assert!(!floating.valid());
            if log.sim.state.r.length_squared() == 0. {
                log.align_ground();
            }
            assert!(log.valid());
            let expected = old + axis.y_axis * f64::from(terrain::lift_shift(ship));
            assert!(log.eye().world().distance(expected) < 0.00001);
            if log.sim.state.r.length_squared() == 0. {
                log.align_ground();
            }
            assert!(log.eye().world().distance(expected) < 0.00001);
        }
    }

    #[test]
    fn boots_on_an_old_level_apron_move_to_the_natural_slope() {
        use super::super::{land, ships, terrain};
        let mut log = Journal::new(4);
        land(&mut log);
        log.mode = Mode::Walk;
        let mut p = log.ship;
        let old = log.ship.world()
            + log.ship.frame()
                * bevy::math::DVec3::new(24., -f64::from(ships::GROUND_CLEARANCE), -12.);
        p.up = old.normalize();
        p.east = (p.east - p.up * p.up.dot(p.east)).normalize();
        p.altitude = old.length() - log.ship.radius();
        log.walker = Some(p);
        let mut invalid = log.clone();
        invalid.walker.as_mut().unwrap().altitude += 200.;
        invalid.align_ground();
        assert!(!invalid.valid());
        if log.sim.state.r.length_squared() == 0. {
            log.align_ground();
        }
        assert!(log.valid());
        assert_eq!(log.eye().up, p.up);
        assert!((log.eye().altitude - terrain::height(4, p.up)).abs() < 0.035);
    }

    #[test]
    fn legacy_walkers_keep_deck_positions_or_meet_the_new_ground() {
        use super::super::{boarding::deck, ships, terrain};
        let root = std::env::temp_dir().join(format!("starforge-terrain-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("crossing.json");
        // Before this terrain revision, in metres above each body's datum.
        // Independent anchor values keep the migration from accidentally
        // using the live surface to generate its own test fixtures.
        let previous = [
            (30.5, 162.7, 628.63),
            (65.2, 3.2, 9934.17),
            (28.02, 86.93, 6255.03),
            (9.62, -20.08, -3126.00),
            (18.65, -133.8, 19753.95),
        ];
        for (body, (lat, lon, recorded)) in previous.into_iter().enumerate() {
            let mut old = Journal::new(body);
            old.ship.up = super::super::nav::normal(lat, lon);
            old.ship.east = super::super::nav::east(old.ship.up);
            let keel = f64::from(ships::GROUND_CLEARANCE);
            let ground = terrain::legacy::height(old.ship, None);
            assert!((ground - recorded).abs() < 0.01);
            old.ship.altitude = ground + keel;
            old.ship.pitch = 0.;
            old.mode = Mode::Landed;
            old.kilometres = 510.;
            old.align_ground();
            assert_eq!(old.ship.altitude, terrain::height(body, old.ship.up) + keel);
            old.ship.altitude = ground + keel;
            old.mode = Mode::Walk;
            let mut person = old.ship;
            let q = Vec2::new(0., -17.35);
            deck::place(old.ship, &mut person, q, ships::UPPER_DECK);
            old.walker = Some(person);
            let mut inside = old.clone();
            inside.align_ground();
            assert!(inside.valid());
            let kept = deck::local(inside.ship, inside.eye());
            assert!(kept.xz().distance(q) < 1e-4);
            assert!((kept.y - ships::UPPER_DECK).abs() < 1e-4);
            assert_eq!(inside.kilometres, 510.);
            for distance in [92., 1328.] {
                let mut p = old.ship;
                p.advance(bevy::math::DVec3::X * distance);
                p.altitude = terrain::legacy::height(p, Some(old.ship));
                old.walker = Some(p);
                let bytes = serde_json::to_vec_pretty(&old).unwrap();
                std::fs::write(&path, &bytes).unwrap();
                let loaded = read(&path).unwrap().unwrap();
                let site = terrain::Landing::at(loaded.ship);
                let floor = terrain::local_height(body, loaded.eye().up, Some(site));
                assert!((floor - loaded.eye().altitude).abs() < 1e-5);
                assert!(loaded.eye().up.distance(p.up) < 1e-12);
                save(&path, &loaded).unwrap();
                assert_eq!(std::fs::read(path.with_extension("bak")).unwrap(), bytes);
                let again = read(&path).unwrap().unwrap();
                assert!(again.eye().world().distance(loaded.eye().world()) < 1e-6);
                old.walker.as_mut().unwrap().altitude += 1234.;
                std::fs::write(&path, serde_json::to_vec(&old).unwrap()).unwrap();
                assert!(read(&path).is_err());
                assert!(save(&path, &loaded).is_err());
                assert_eq!(std::fs::read(path.with_extension("bak")).unwrap(), bytes);
            }
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn walkers_on_the_previous_earth_move_with_their_own_ground() {
        use super::super::{nav, ships, terrain};
        // Signed heights recorded before glaciers and ergs were added.
        // The walker is about 890 m north, well away from the apron.
        for (lat, lon, landed, walked) in [
            (28.02, 86.93, 5757.60587139, 5720.77242438),
            (24., 15., 543.49893833, 545.45112258),
        ] {
            let mut log = Journal::new(2);
            log.mode = Mode::Walk;
            let keel = f64::from(ships::GROUND_CLEARANCE);
            log.ship.pitch = 0.;
            log.ship.up = nav::normal(lat, lon);
            log.ship.east = nav::east(log.ship.up);
            log.ship.altitude = landed + keel;
            let mut p = log.ship;
            p.up = nav::normal(lat + 0.008, lon);
            p.east = nav::east(p.up);
            p.altitude = walked;
            log.walker = Some(p);
            let mut mixed = log.clone();
            mixed.walker.as_mut().unwrap().altitude = terrain::legacy::height(p, Some(log.ship));
            mixed.align_ground();
            assert!(!mixed.anchored());
            if log.sim.state.r.length_squared() == 0. {
                log.align_ground();
            }
            assert!(log.valid() && log.anchored());
            assert_eq!(log.eye().up, p.up);
            assert!((log.eye().altitude - terrain::height(2, p.up)).abs() < 1e-6);
            let loaded = log.eye();
            if log.sim.state.r.length_squared() == 0. {
                log.align_ground();
            }
            assert_eq!(loaded.world(), log.eye().world());
        }
    }

    #[test]
    fn low_flights_resume_clear_of_a_ridge_with_the_cabin_intact() {
        use super::super::{boarding::deck, ships, terrain};
        let mut log = Journal::new(4);
        let orbit = log.ship;
        if log.sim.state.r.length_squared() == 0. {
            log.align_ground();
        }
        assert_eq!(log.ship.world(), orbit.world());
        log.ship.pitch = 0.;
        log.ship.altitude = terrain::height(4, log.ship.up) - 61.;
        let mut p = log.ship;
        let q = Vec2::new(0., -17.35);
        deck::place(log.ship, &mut p, q, ships::UPPER_DECK);
        log.walker = Some(p);
        assert!(log.valid());
        if log.sim.state.r.length_squared() == 0. {
            log.align_ground();
        }
        assert!(log.valid());
        assert!(
            log.ship.altitude
                >= terrain::height(4, log.ship.up) + f64::from(ships::GROUND_CLEARANCE)
        );
        assert!(deck::local(log.ship, log.walker.unwrap()).xz().distance(q) < 1e-4);
    }

    #[test]
    fn the_outboard_floor_applies_even_if_the_centre_clears_a_ridge() {
        use super::super::{handling, nav, ships, terrain};
        let mut log = Journal::new(4);
        log.ship.up = nav::normal(-13.5999944, -69.6469949);
        log.ship.east = nav::east(log.ship.up);
        log.ship.pitch = 0.;
        log.ship.altitude = 2894.1;
        let floor = handling::floor(log.ship, 0., None);
        assert!(
            log.ship.altitude
                > terrain::height(4, log.ship.up) + f64::from(ships::GROUND_CLEARANCE)
        );
        assert!(floor - log.ship.altitude > 23.);
        if log.sim.state.r.length_squared() == 0. {
            log.align_ground();
        }
        assert_eq!(log.ship.altitude, floor);
        assert!(log.valid());
    }

    #[test]
    fn shoreline_migration_preserves_the_journey_and_a_path_back_to_the_ship() {
        use super::super::{nav, ships, terrain};
        let mut log = Journal::new(2);
        // Two former dry points on the Gulf of Porto, about 215 m apart.
        // The finer DEM puts the south-western point in the bay.
        log.ship.up = nav::normal(42.2969, 8.64565);
        log.ship.east = nav::east(log.ship.up);
        log.ship.pitch = 0.;
        let keel = f64::from(ships::GROUND_CLEARANCE);
        log.ship.altitude = 9.2006017759 + keel;
        log.mode = Mode::Walk;
        log.kilometres = 225.;
        log.samples = 4;
        let mut person = log.ship;
        person.up = nav::normal(42.295325, 8.64414);
        person.east = nav::east(person.up);
        person.altitude = 5.9293372682;
        assert!(terrain::is_water(person));
        log.walker = Some(person);
        let mut flooded = log.clone();
        let mut corrupt = log.clone();
        corrupt.walker.as_mut().unwrap().altitude += 53.;
        corrupt.align_ground();
        assert!(!corrupt.valid());
        if log.sim.state.r.length_squared() == 0. {
            log.align_ground();
        }
        assert!(log.valid());
        assert_eq!(log.samples, 4);
        assert_eq!(log.kilometres, 225.);
        assert!(log.eye().world().distance(log.ship.world()) < 35.);
        assert!(!terrain::is_water(log.eye()));
        // Exchange the landing and EVA sites. The old pad is now
        // underwater, so there is no apron on which to leave the suit.
        let mut outside = flooded.ship;
        outside.altitude -= keel;
        flooded.ship = person;
        flooded.ship.altitude += keel;
        flooded.walker = Some(outside);
        flooded.align_ground();
        assert!(flooded.valid());
        assert_eq!(flooded.mode, Mode::Flight);
        assert!(flooded.walker.is_none());
        assert!(flooded.ship.altitude > 80.);
        assert_eq!(flooded.ship.up, person.up);
        assert_eq!(flooded.samples, 4);
    }

    #[test]
    fn invalid_frames_and_gas_giant_landings_are_rejected() {
        let mut log = Journal::new(6);
        log.mode = Mode::Landed;
        assert!(!log.valid());
        log.mode = Mode::Flight;
        log.ship.east = log.ship.up;
        assert!(!log.valid());
        log.ship = Position::anchor(2);
        log.version += 1;
        assert!(!log.valid());
    }
}
