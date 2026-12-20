//! Wave 7 (Round 2): Durable Server Properties (`horizon-java-properties` + `horizon-server-files`)
//! and In-Game `.hzperf` Capture Inspector (`horizon-perf`).

use std::path::{Path, PathBuf};

use bevy::prelude::*;
use horizon_java_properties::{Properties, date_string, now_millis};
use horizon_perf::read::read_capture;
use horizon_perf::summary::{SummaryOptions, summarize};
use horizon_server_files::durable;

const SERVER_PROPS_PATH: &str = "saves/starforge-server.properties";
const PERF_DIR: &str = "saves/perf";

/// Host & engine server configuration backed by `horizon-java-properties` and persisted
/// crash-safely via `horizon-server-files::durable::write`.
#[derive(Resource, Clone)]
pub struct StarforgeServerProps {
    pub props: Properties,
    pub path: PathBuf,
    pub loaded_from_disk: bool,
}

impl Default for StarforgeServerProps {
    fn default() -> Self {
        let path = PathBuf::from(SERVER_PROPS_PATH);
        let mut missing_on_disk = false;
        let (mut props, loaded_from_disk) = match std::fs::read(&path) {
            Ok(bytes) => match Properties::load_file(&bytes) {
                Ok(p) => (p, true),
                Err(_) => (Properties::default(), false),
            },
            Err(err) => {
                missing_on_disk = err.kind() == std::io::ErrorKind::NotFound;
                (Properties::default(), false)
            }
        };
        let defaults = [
            ("motd", "STARFORGE Horizon Co-op Server"),
            ("server-port", "17889"),
            ("max-players", "16"),
            ("view-distance", "10"),
            ("pvp", "true"),
            ("chat-rate-limit-ms", "650"),
        ];
        for (k, v) in defaults {
            if props.get(k).is_none() {
                props.put(k, v.to_string());
            }
        }
        let mut this = Self {
            props,
            path,
            loaded_from_disk,
        };
        if missing_on_disk && let Err(err) = this.save_durable() {
            warn!("could not create initial {}: {err}", this.path.display());
        }
        this
    }
}

impl StarforgeServerProps {
    pub fn get(&self, key: &str) -> Option<&str> {
        self.props.get(key)
    }

    pub fn motd(&self) -> String {
        self.props
            .get("motd")
            .unwrap_or("STARFORGE Horizon Co-op Server")
            .to_string()
    }

    pub fn max_players(&self) -> usize {
        self.props
            .get("max-players")
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(16)
            .clamp(1, 64)
    }

    pub fn server_port(&self) -> u16 {
        self.props
            .get("server-port")
            .and_then(|s| s.parse::<u16>().ok())
            .filter(|&p| p >= 1024)
            .unwrap_or(17889)
    }

    pub fn chat_rate_limit_ms(&self) -> u64 {
        self.props
            .get("chat-rate-limit-ms")
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(650)
            .clamp(0, 30_000)
    }

    pub fn save_durable(&mut self) -> Result<(), String> {
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let body = self.props.store(
            Some("STARFORGE Server Properties (horizon-java-properties)"),
            &date_string(now_millis()),
            false,
        );
        durable::write(&self.path, body.as_bytes()).map_err(|e| e.to_string())?;
        self.loaded_from_disk = true;
        Ok(())
    }

    pub fn set_and_save(&mut self, key: &str, value: &str) -> Result<String, String> {
        let k = key.trim();
        let v = value.trim();
        if k.is_empty() || k.contains(char::is_whitespace) || k.chars().any(|c| c.is_control()) {
            return Err("invalid property key".to_string());
        }
        if v.chars().any(|c| c.is_control()) {
            return Err("property value cannot contain control characters".to_string());
        }
        match k {
            "server-port" => {
                let port: u16 = v
                    .parse()
                    .map_err(|_| "server-port must be 1024..=65535".to_string())?;
                if port < 1024 {
                    return Err("server-port must be >= 1024".to_string());
                }
            }
            "max-players" => {
                let mp: usize = v
                    .parse()
                    .map_err(|_| "max-players must be 1..=64".to_string())?;
                if !(1..=64).contains(&mp) {
                    return Err("max-players must be within 1..=64".to_string());
                }
            }
            "chat-rate-limit-ms" => {
                let ms: u64 = v
                    .parse()
                    .map_err(|_| "chat-rate-limit-ms must be 0..=30000".to_string())?;
                if ms > 30_000 {
                    return Err("chat-rate-limit-ms must be <= 30000".to_string());
                }
            }
            "motd" if v.chars().count() > 128 => {
                return Err("motd must be <= 128 characters".to_string());
            }
            _ => {}
        }
        self.props.put(k, v.to_string());
        self.save_durable()?;
        Ok(format!(
            "{k}={v} (saved durably to {})",
            self.path.display()
        ))
    }

    pub fn summary_line(&self) -> String {
        format!(
            "motd='{}' max_players={} chat_limit={}ms port={}",
            self.motd(),
            self.max_players(),
            self.chat_rate_limit_ms(),
            self.server_port(),
        )
    }
}

/// Inspect a `.hzperf` capture using `horizon-perf::read` and `horizon-perf::summary`.
/// When `path_arg` is empty, automatically selects the newest `.hzperf` in `saves/perf/`.
const MAX_HZPERF_BYTES: u64 = 64 * 1024 * 1024;

fn open_regular_nofollow(path: &Path) -> Result<std::fs::File, String> {
    let sm = std::fs::symlink_metadata(path)
        .map_err(|e| format!("failed to stat {}: {e}", path.display()))?;
    if sm.file_type().is_symlink() || !sm.is_file() {
        return Err("refused symlink or non-regular file".to_string());
    }
    let mut opts = std::fs::OpenOptions::new();
    opts.read(true);
    #[cfg(all(target_os = "linux", any(target_arch = "aarch64", target_arch = "arm")))]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(0x8000); // O_NOFOLLOW (arm/aarch64 Linux)
    }
    #[cfg(all(
        target_os = "linux",
        not(any(target_arch = "aarch64", target_arch = "arm"))
    ))]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(0x20000); // O_NOFOLLOW (x86/x86_64 Linux)
    }
    #[cfg(any(
        target_os = "macos",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd"
    ))]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(0x0100); // O_NOFOLLOW
    }
    opts.open(path)
        .map_err(|e| format!("failed to open {}: {e}", path.display()))
}

pub fn inspect_hzperf_capture(path_arg: &str) -> Result<String, String> {
    let base_dir = Path::new(PERF_DIR);
    let canon_base = std::fs::canonicalize(base_dir)
        .map_err(|_| format!("{PERF_DIR}/ does not exist yet (press F9 first)"))?;
    let candidate = if path_arg.trim().is_empty() {
        find_latest_hzperf(base_dir)
            .ok_or_else(|| format!("no .hzperf captures found in {PERF_DIR}/ (press F9 first)"))?
    } else {
        let raw = Path::new(path_arg.trim());
        // Reject traversal or paths escaping saves/perf/
        if raw
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
        {
            return Err("path traversal ('..') is not permitted".to_string());
        }
        if raw.is_absolute() || raw.starts_with(base_dir) {
            raw.to_path_buf()
        } else {
            base_dir.join(raw)
        }
    };
    let sm = std::fs::symlink_metadata(&candidate)
        .map_err(|e| format!("failed to stat {}: {e}", candidate.display()))?;
    if sm.file_type().is_symlink() || !sm.is_file() {
        return Err("refused symlink or non-regular capture file".to_string());
    }
    let target = std::fs::canonicalize(&candidate)
        .map_err(|e| format!("failed to resolve {}: {e}", candidate.display()))?;
    if !target.starts_with(&canon_base) {
        return Err(format!("capture path must stay inside {PERF_DIR}/"));
    }
    if target.extension().and_then(|s| s.to_str()) != Some("hzperf") {
        return Err("only .hzperf files may be inspected".to_string());
    }
    use std::io::Read;
    let file = open_regular_nofollow(&target)?;
    let meta = file
        .metadata()
        .map_err(|e| format!("failed to stat {}: {e}", target.display()))?;
    if !meta.is_file() {
        return Err("target path is not a regular file".to_string());
    }
    if meta.len() > MAX_HZPERF_BYTES {
        return Err(format!(
            "capture exceeds {} MiB limit",
            MAX_HZPERF_BYTES / (1024 * 1024)
        ));
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    file.take(MAX_HZPERF_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("failed to read {}: {e}", target.display()))?;
    if bytes.len() as u64 > MAX_HZPERF_BYTES {
        return Err("capture exceeded size cap during read".to_string());
    }
    let capture = read_capture(&bytes).map_err(|e| format!("invalid .hzperf: {e}"))?;
    let name = target
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("capture.hzperf");
    let opts = SummaryOptions {
        budget_tokens: 320,
        ..SummaryOptions::default()
    };
    let report = summarize(&capture, name, &opts).map_err(|e| format!("summary error: {e}"))?;
    // Keep console output compact (first 10 non-empty lines)
    let compact: Vec<&str> = report
        .lines()
        .filter(|l| !l.trim().is_empty())
        .take(10)
        .collect();
    Ok(compact.join(" | "))
}

fn find_latest_hzperf(dir: &Path) -> Option<PathBuf> {
    let entries = std::fs::read_dir(dir).ok()?;
    entries
        .filter_map(|e| e.ok())
        .filter(|e| {
            e.file_type()
                .is_ok_and(|ft| ft.is_file() && !ft.is_symlink())
        })
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("hzperf"))
        .max_by_key(|p| std::fs::symlink_metadata(p).and_then(|m| m.modified()).ok())
}

/// Safely inspect a resource pack `.zip` inside `resourcepacks/` using `horizon-assets::zip::Zip`
/// (zip-bomb budgeted reader, rejects symlinks and path traversal).
pub fn inspect_resource_pack_zip(name_arg: &str) -> Result<String, String> {
    let dir = Path::new("resourcepacks");
    if !dir.is_dir() {
        return Ok(
            "resourcepacks/: directory not present (place .zip packs there to inspect)".to_string(),
        );
    }
    let trimmed = name_arg.trim();
    if trimmed.is_empty() {
        let mut packs = Vec::new();
        if let Ok(rd) = std::fs::read_dir(dir) {
            for e in rd.flatten().take(64) {
                if e.file_type()
                    .is_ok_and(|ft| ft.is_file() && !ft.is_symlink())
                {
                    let fname = e.file_name().to_string_lossy().into_owned();
                    if fname.len() >= 4 && fname[fname.len() - 4..].eq_ignore_ascii_case(".zip") {
                        packs.push(fname);
                    }
                }
            }
        }
        packs.sort();
        return Ok(if packs.is_empty() {
            "resourcepacks/: 0 .zip packs found".to_string()
        } else {
            format!("resourcepacks/ ({}): {}", packs.len(), packs.join(", "))
        });
    }
    let rel = Path::new(trimmed);
    if rel.is_absolute()
        || rel.components().count() != 1
        || !(trimmed.len() >= 4 && trimmed[trimmed.len() - 4..].eq_ignore_ascii_case(".zip"))
    {
        return Err("pack name must be a plain .zip filename inside resourcepacks/".to_string());
    }
    let target = dir.join(rel);
    let sm = std::fs::symlink_metadata(&target).map_err(|e| format!("cannot stat pack: {e}"))?;
    if sm.file_type().is_symlink() || !sm.is_file() {
        return Err("refused symlink or non-regular file".to_string());
    }
    let base_canon = std::fs::canonicalize(dir).map_err(|e| e.to_string())?;
    let target_canon = std::fs::canonicalize(&target).map_err(|e| e.to_string())?;
    if !target_canon.starts_with(&base_canon) {
        return Err("path escapes resourcepacks/".to_string());
    }
    let zip = horizon_assets::zip::Zip::open(&target_canon)
        .map_err(|e| format!("invalid zip pack: {e}"))?;
    const MAX_PACK_ENTRIES: usize = 65_536;
    let mut total = 0usize;
    let mut pngs = 0usize;
    let mut jsons = 0usize;
    let mut capped = false;
    for entry in zip.names() {
        if total >= MAX_PACK_ENTRIES {
            capped = true;
            break;
        }
        total += 1;
        if entry.ends_with(".png") {
            pngs += 1;
        } else if entry.ends_with(".json") {
            jsons += 1;
        }
    }
    let has_mcmeta = zip.contains("pack.mcmeta");
    let mcmeta_bytes = if has_mcmeta {
        zip.read_limited("pack.mcmeta", 64 * 1024)
            .map(|b| b.len())
            .unwrap_or(0)
    } else {
        0
    };
    Ok(format!(
        "pack '{}' (horizon-assets::zip): entries={}{} png={} json={} pack.mcmeta={}({}B)",
        trimmed,
        total,
        if capped { "+" } else { "" },
        pngs,
        jsons,
        has_mcmeta,
        mcmeta_bytes
    ))
}
