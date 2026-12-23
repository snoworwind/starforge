//! A world and its workers share a location, never the currently selected
//! world name. A successful snapshot moves the location under a write lock.
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::{Arc, OnceLock, RwLock, RwLockReadGuard},
};

const MAGIC: &[u8] = b"STARFORGE-TEMP-CACHE-1";
struct Lease {
    file: File,
    lock: PathBuf,
    dir: PathBuf,
}

impl Lease {
    fn create(base: &Path) -> io::Result<Self> {
        fs::create_dir_all(base)?;
        if !fs::symlink_metadata(base)?.is_dir() {
            return Err(io::Error::other("unsafe cache directory"));
        }
        let id = format!("world-{}", bevy::asset::uuid::Uuid::new_v4().simple());
        let dir = base.join(id);
        let lock = dir.with_extension("lease");
        let mut file = File::create_new(&lock)?;
        file.try_lock()?;
        file.write_all(MAGIC)?;
        fs::create_dir(&dir)?;
        Ok(Self { file, lock, dir })
    }
    fn release(self, moved: bool) {
        if !moved {
            if let Err(e) = fs::remove_dir_all(&self.dir) {
                if e.kind() != io::ErrorKind::NotFound {
                    return;
                }
            }
        }
        // The lease is beside the cache, so Windows can rename the latter
        // without ever opening a window for another instance's cleanup.
        let _ = fs::remove_file(self.lock);
        drop(self.file);
    }
}

fn cleanup(base: &Path) {
    if !fs::symlink_metadata(base).is_ok_and(|m| m.is_dir()) {
        return;
    }
    let Ok(files) = fs::read_dir(base) else {
        return;
    };
    for item in files.flatten() {
        let lock = item.path();
        let Some(id) = lock
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.strip_prefix("world-"))
            .and_then(|n| n.strip_suffix(".lease"))
        else {
            continue;
        };
        if id.len() != 32
            || !id.bytes().all(|b| b.is_ascii_hexdigit())
            || !item.file_type().is_ok_and(|t| t.is_file())
        {
            continue;
        }
        let Ok(mut file) = File::options().read(true).write(true).open(&lock) else {
            continue;
        };
        let mut tag = [0; MAGIC.len()];
        if file.try_lock().is_err() || file.read_exact(&mut tag).is_err() || tag != MAGIC {
            continue;
        }
        let dir = lock.with_extension("");
        if fs::symlink_metadata(&dir).is_ok_and(|m| !m.is_dir()) {
            continue;
        }
        Lease { file, lock, dir }.release(false);
    }
}

pub(super) fn reap_sessions() {
    let base = super::saves_dir().join(".tmp");
    bevy::tasks::IoTaskPool::get()
        .spawn(async move {
            cleanup(&base);
        })
        .detach();
}

pub(crate) struct Paths {
    pub terrain: PathBuf,
    pub surface: PathBuf,
    pub page_limit: OnceLock<u64>,
    lease: Option<Lease>,
}
impl Paths {
    fn new(dir: &Path, lease: Option<Lease>) -> Self {
        Self {
            terrain: dir.join(".terrain-v1"),
            surface: dir.join(".surface-v1"),
            page_limit: OnceLock::new(),
            lease,
        }
    }
}
impl Drop for Paths {
    fn drop(&mut self) {
        if let Some(lease) = self.lease.take() {
            lease.release(false);
        }
    }
}
pub(crate) struct Session(RwLock<Paths>);
impl Session {
    pub fn open(name: &str, loaded: bool) -> Option<Arc<Self>> {
        if std::env::args().any(|a| a == "--no-lod-cache") {
            return None;
        }
        if loaded {
            return Some(Self::saved(
                &super::world_path(name).with_extension("cache"),
            ));
        }
        Self::temporary(&super::saves_dir().join(".tmp")).ok()
    }
    fn temporary(base: &Path) -> io::Result<Arc<Self>> {
        let lease = Lease::create(base)?;
        let dir = lease.dir.clone();
        Ok(Arc::new(Self(RwLock::new(Paths::new(&dir, Some(lease))))))
    }
    pub fn saved(dir: &Path) -> Arc<Self> {
        Arc::new(Self(RwLock::new(Paths::new(dir, None))))
    }
    pub fn paths(&self) -> RwLockReadGuard<'_, Paths> {
        self.0.read().unwrap_or_else(|e| e.into_inner())
    }
    pub(super) fn committed(&self, world: &Path) {
        let dest = world.with_extension("cache");
        if self.paths().terrain.parent() == Some(dest.as_path()) {
            return;
        }
        let mut paths = self.0.write().unwrap_or_else(|e| e.into_inner());
        if let Some(lease) = paths.lease.take() {
            // Never overwrite a pre-existing sidecar. In that case switch
            // to its validated entries and regenerate any missing tiles.
            let moved =
                matches!(dest.try_exists(), Ok(false)) && fs::rename(&lease.dir, &dest).is_ok();
            lease.release(moved);
        }
        *paths = Paths::new(&dest, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> PathBuf {
        std::env::temp_dir().join(format!("sf-test-{}", bevy::asset::uuid::Uuid::new_v4()))
    }

    #[test]
    fn live_workers_follow_first_commit_and_never_merge_worlds() {
        let root = fixture();
        let base = root.join(".tmp");
        let session = Session::temporary(&base).unwrap();
        let worker = session.clone();
        let old = session.paths().terrain.clone();
        let sibling = Session::temporary(&base).unwrap();
        assert_ne!(old, sibling.paths().terrain);
        fs::create_dir_all(&old).unwrap();
        fs::write(old.join("mesh"), b"cached").unwrap();
        fs::create_dir_all(&session.paths().surface).unwrap();
        fs::write(session.paths().surface.join("surface"), b"natural").unwrap();
        cleanup(&base);
        assert!(old.exists());
        let world = root.join("worlds/a.world.sfw");
        fs::create_dir_all(world.parent().unwrap()).unwrap();
        fs::write(&world, b"snapshot").unwrap();
        session.committed(&world);
        session.committed(&world);
        assert!(!old.exists());
        assert_eq!(
            worker.paths().terrain,
            world.with_extension("cache").join(".terrain-v1")
        );
        assert_eq!(
            fs::read(worker.paths().terrain.join("mesh")).unwrap(),
            b"cached"
        );
        assert_eq!(
            fs::read(worker.paths().surface.join("surface")).unwrap(),
            b"natural"
        );
        let other = root.join("worlds/b.world.sfw");
        session.committed(&other);
        assert!(!worker.paths().terrain.join("mesh").exists());
        drop(worker);
        drop(session);
        drop(sibling);
        assert_eq!(fs::read_dir(&base).unwrap().count(), 0);
        assert_eq!(
            fs::read(world.with_extension("cache").join(".terrain-v1/mesh")).unwrap(),
            b"cached"
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn restart_reaps_only_abandoned_temp_sessions() {
        const CHILD: &str = "STARFORGE_TEST_ORPHAN_ROOT";
        if let Some(dir) = std::env::var_os(CHILD) {
            let temp = Session::temporary(Path::new(&dir)).unwrap();
            fs::create_dir_all(&temp.paths().terrain).unwrap();
            // No destructors. The OS releases the lease as on a crash.
            std::process::exit(37);
        }
        let base = fixture();
        let active = Session::temporary(&base).unwrap();
        fs::create_dir_all(active.paths().surface.clone()).unwrap();
        let unrelated = base.join("unrelated");
        fs::write(&unrelated, b"keep").unwrap();
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "save::cache::tests::restart_reaps_only_abandoned_temp_sessions",
            ])
            .env(CHILD, &base)
            .status()
            .unwrap();
        assert_eq!(status.code(), Some(37));
        assert_eq!(fs::read_dir(&base).unwrap().count(), 5);
        cleanup(&base);
        assert!(active.paths().surface.exists());
        assert_eq!(fs::read_dir(&base).unwrap().count(), 3);
        let worker = active.clone();
        drop(active);
        assert!(worker.paths().surface.exists());
        drop(worker);
        assert_eq!(fs::read_dir(&base).unwrap().count(), 1);
        assert_eq!(fs::read(unrelated).unwrap(), b"keep");
        fs::remove_dir_all(base).unwrap();
    }
}
