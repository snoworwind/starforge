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
    // Wall clock is sampled once per frame, never resumed from a save.
    #[serde(skip, default = "utc_now")]
    pub utc: f64,
    pub elapsed: f64,
    pub visits: u16,
    pub orbital: u16,
    pub samples: u16,
    pub sites: u16,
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
#[derive(Clone, Copy, Debug)]
pub(super) struct Berth {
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
            version: 1,
            berth: None,
            ship: Position::anchor(body),
            walker: None,
            mode: Mode::Flight,
            utc: utc_now(),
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
            self.walker = b.walker;
            self.mode = b.mode;
            self.plotted = b.chart;
        }
    }
    pub fn valid(&self) -> bool {
        self.version == 1
            && self.track.valid()
            && self.ship.valid()
            && self
                .plotted
                .is_none_or(|(b, i)| b < BODIES.len() && i < super::sites::count(b).max(1))
            && (0.0..1e12).contains(&self.elapsed)
            && (0.0..1e15).contains(&self.kilometres)
            && self.visits < 512
            && self.samples < 32
            && self.cabin.valid(self)
            && self.ops.valid(self)
            && self.orbital < 512
            && (self.mode == Mode::Flight || self.ship.body < 5)
            && (self.ship.body < 5 || self.ship.altitude >= self.ship.radius() * 0.08)
            && match (self.mode, self.walker) {
                (Mode::Walk | Mode::Flight, Some(p)) => {
                    p.valid() && p.body == self.ship.body && super::boarding::stable(self)
                }
                (Mode::Landed | Mode::Flight, None) => true,
                _ => false,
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
    pub fn record(&mut self) -> bool {
        let mask = 1 << self.ship.body;
        let mut discovered = false;
        if self.mode == Mode::Walk
            && let Some(p) = self.walker
            && let Some(i) = super::sites::near(p)
        {
            let flag = super::sites::flag(p.body, i);
            discovered = self.sites & flag == 0;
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
    let bytes = match std::fs::read(file) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let log: Journal = serde_json::from_slice(&bytes)?;
    if !log.valid() {
        return Err(io::Error::other("invalid Sol coordinates or version"));
    }
    Ok(Some(log))
}
fn save(file: &Path, log: &Journal) -> io::Result<()> {
    if !log.valid() {
        return Err(io::Error::other("refusing invalid Sol checkpoint"));
    }
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent)?;
    }
    // Preserve a corrupt/future archive for recovery, even if changed mid-flight.
    let previous = read(file)?;
    if let Some(old) = previous {
        horizon_server_files::durable::write(
            &file.with_extension("bak"),
            &serde_json::to_vec(&old)?,
        )?;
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
            let arrival = Journal::new(2);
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
        let id = BODIES
            .iter()
            .position(|b| b.code.eq_ignore_ascii_case(name))
            .unwrap_or(if name.eq_ignore_ascii_case("moon") {
                3
            } else {
                2
            });
        let mut log = Journal::new(id);
        if name.eq_ignore_ascii_case("coast") {
            log.ship = super::sites::orbit(2, super::sites::CORSICA);
            log.ship.altitude = super::terrain::height(2, log.ship.up) + 94.;
            log.ship.yaw = 174_f32.to_radians();
            log.ship.pitch = -9_f32.to_radians();
        }
        if name.eq_ignore_ascii_case("window") {
            super::rooms::window_preview(&mut log);
        } else if name.eq_ignore_ascii_case("decks") {
            super::rooms::preview(&mut log);
        } else if walk && id < 5 {
            super::land(&mut log);
            super::disembark(&mut log);
        }
        Self {
            #[cfg(test)]
            test_path: None,
            home: None,
            variant: 0,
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
        for token in [
            "inventory",
            "fuel",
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
        assert_eq!(std::fs::read(&sentinel).unwrap(), b"unchanged");
        std::fs::remove_dir_all(root).unwrap();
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
