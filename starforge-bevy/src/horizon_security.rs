//! Wave 8 (Round 3): Opt-In Local Telemetry Consent (`horizon-telemetry`),
//! Release Checksum / Ed25519 Verification (`horizon-release-sign`), and
//! Local Mod Source Scanner (`horizon-mod-source` / `mod_source`).

use std::fs::{File, OpenOptions};
use std::io::Read;
use std::path::{Component, Path, PathBuf};

#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;

use bevy::prelude::*;
use horizon_release_sign::{Sha256, check, parse_sums, trusted_keys, verify};
use horizon_telemetry::consent::{Choices, Consent};
use horizon_telemetry::payload::Kind as TelemetryKind;
use mod_source::mod_uses::read_sources;

const TELEMETRY_HOME: &str = "saves";
const MODS_DIR: &str = "mods";
const MAX_MOD_ENTRIES: usize = 256;
const MAX_SUMS_BYTES: u64 = 4 * 1024 * 1024;
const MAX_SIG_BYTES: u64 = 64 * 1024;
const MAX_HASH_FILE_BYTES: u64 = 256 * 1024 * 1024;

/// Strictly opt-in local telemetry consent state backed by `horizon-telemetry::consent::Consent`.
/// Never enables collection or transmission unless the user explicitly runs `/telemetry on`.
#[derive(Resource)]
pub struct StarforgeTelemetryState {
    pub consent: Consent,
    pub home: PathBuf,
}

impl Default for StarforgeTelemetryState {
    fn default() -> Self {
        let home = PathBuf::from(TELEMETRY_HOME);
        let consent = Consent::load(&home);
        Self { consent, home }
    }
}

impl StarforgeTelemetryState {
    pub fn perf_enabled(&self) -> bool {
        self.consent.allows(TelemetryKind::Perf)
    }

    pub fn bench_enabled(&self) -> bool {
        self.consent.allows(TelemetryKind::Benchmark)
    }

    pub fn set_opt_in(&mut self, enable: bool) -> Result<String, String> {
        if let Err(e) = std::fs::create_dir_all(&self.home) {
            return Err(format!("failed to create telemetry dir: {e}"));
        }
        let mut choices = Choices::default();
        choices.set(TelemetryKind::Perf, enable);
        choices.set(TelemetryKind::Benchmark, enable);
        self.consent.answer(choices);
        self.consent
            .save(&self.home)
            .map_err(|e| format!("failed to save telemetry consent: {e}"))?;
        Ok(format!(
            "telemetry opt-in={} (day={})",
            if enable { "ON" } else { "OFF" },
            horizon_telemetry::today()
        ))
    }

    pub fn summary_line(&self) -> String {
        let perf = self.perf_enabled();
        let bench = self.bench_enabled();
        format!(
            "opt_in={} perf={} bench={} day={}",
            if perf || bench { "ON" } else { "OFF" },
            perf,
            bench,
            horizon_telemetry::today()
        )
    }
}

/// Scan local `mods/` subdirectories using `horizon-mod-source::mod_uses::read_sources`.
/// Refuses top-level symlinks, caps directory entries, and surfaces concise error reasons.
pub fn scan_local_mods() -> String {
    let root = Path::new(MODS_DIR);
    let Ok(meta) = std::fs::symlink_metadata(root) else {
        return "mods/: directory not present (0 local mods scanned)".to_string();
    };
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return "mods/: refused (not a real directory)".to_string();
    }
    let Ok(entries) = std::fs::read_dir(root) else {
        return "mods/: unreadable directory".to_string();
    };
    let mut mod_count = 0usize;
    let mut file_count = 0usize;
    let mut skipped_symlinks = 0usize;
    let mut truncated = false;
    let mut error_samples: Vec<String> = Vec::new();
    let mut error_count = 0usize;

    for (idx, entry) in entries.flatten().enumerate() {
        if idx >= MAX_MOD_ENTRIES {
            truncated = true;
            break;
        }
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_symlink() {
            skipped_symlinks += 1;
            continue;
        }
        if !ft.is_dir() {
            continue;
        }
        mod_count += 1;
        let path = entry.path();
        match read_sources(&path) {
            Ok(files) => file_count += files.len(),
            Err(e) => {
                error_count += 1;
                if error_samples.len() < 3 {
                    let name = entry.file_name().to_string_lossy().into_owned();
                    error_samples.push(format!("{name}:{e}"));
                }
            }
        }
    }
    let mut out = format!(
        "mods/ scan (horizon-mod-source): mods={mod_count} rust_files={file_count} errors={error_count} skipped_symlinks={skipped_symlinks}"
    );
    if truncated {
        out.push_str(&format!(" (capped at {MAX_MOD_ENTRIES} entries)"));
    }
    if !error_samples.is_empty() {
        out.push_str(" [");
        out.push_str(&error_samples.join("; "));
        out.push(']');
    }
    out
}

/// Verify `SHA256SUMS` (and optional `SHA256SUMS.sig`) in the current directory using `horizon-release-sign`.
/// Rejects symlinks and path traversal, and opens files directly with `O_NOFOLLOW` to avoid TOCTOU races.
pub fn verify_release_checksums(tag_hint: &str) -> String {
    let Ok(base) = std::fs::canonicalize(".") else {
        return "failed to resolve working directory".to_string();
    };
    let sums_path = base.join("SHA256SUMS");
    let sums_bytes = match read_file_bounded_nofollow(&base, &sums_path, MAX_SUMS_BYTES) {
        Ok(b) => b,
        Err(FileOpenErr::NotFound) => {
            let cargo_hash = hash_file_bounded_nofollow(&base, &base.join("Cargo.toml"))
                .unwrap_or_else(|e| format!("err:{e}"));
            let prefix: String = cargo_hash.chars().take(16).collect();
            return format!(
                "no SHA256SUMS manifest in working dir (trusted_keys={}; Cargo.toml sha256={}…)",
                trusted_keys().len(),
                prefix
            );
        }
        Err(FileOpenErr::Other(e)) => return format!("failed to read SHA256SUMS: {e}"),
    };
    let Ok(sums_text) = std::str::from_utf8(&sums_bytes) else {
        return "SHA256SUMS is not valid UTF-8".to_string();
    };
    let entries = match parse_sums(sums_text) {
        Ok(e) => e,
        Err(e) => return format!("invalid SHA256SUMS: {e}"),
    };

    let mut verified = 0usize;
    let mut failed = 0usize;
    // NOTE: horizon_release_sign::parse_sums returns Vec<(name, hex)>
    for (rel_name, expected) in &entries {
        let rel = Path::new(rel_name);
        if rel.is_absolute()
            || rel.components().any(|c| {
                matches!(
                    c,
                    Component::ParentDir | Component::RootDir | Component::Prefix(_)
                )
            })
        {
            failed += 1;
            continue;
        }
        match hash_file_bounded_nofollow(&base, &base.join(rel)) {
            Ok(got) if check(rel_name, expected, &got).is_ok() => verified += 1,
            _ => failed += 1,
        }
    }

    let sig_path = base.join("SHA256SUMS.sig");
    let tag = if tag_hint.trim().is_empty() {
        env!("CARGO_PKG_VERSION")
    } else {
        tag_hint.trim()
    };
    let sig_status = match read_file_bounded_nofollow(&base, &sig_path, MAX_SIG_BYTES) {
        Ok(bytes) => match String::from_utf8(bytes) {
            Ok(sig) => {
                let keys = trusted_keys();
                match verify(tag, &sums_bytes, &sig, &keys) {
                    Ok(_) => format!("sig=VALID(tag={tag})"),
                    Err(_) => format!(
                        "sig=UNVERIFIED(tag={tag}; only upstream horizon-rust/horizon keys are bundled)"
                    ),
                }
            }
            Err(_) => "sig=INVALID_UTF8".to_string(),
        },
        Err(FileOpenErr::NotFound) => "sig=MISSING (unverified)".to_string(),
        Err(FileOpenErr::Other(e)) => format!("sig=REFUSED({e})"),
    };

    format!(
        "SHA256SUMS (horizon-release-sign): entries={} verified={} failed={} {}",
        entries.len(),
        verified,
        failed,
        sig_status
    )
}

enum FileOpenErr {
    NotFound,
    Other(String),
}

fn open_regular_nofollow(base: &Path, path: &Path) -> Result<(File, u64), FileOpenErr> {
    // Reject symlinks on every path component below `base`
    let rel = path
        .strip_prefix(base)
        .map_err(|_| FileOpenErr::Other("path escapes base dir".to_string()))?;
    let mut cur = base.to_path_buf();
    for comp in rel.components() {
        cur.push(comp);
        match std::fs::symlink_metadata(&cur) {
            Ok(m) => {
                if m.file_type().is_symlink() {
                    return Err(FileOpenErr::Other("symlink refused".to_string()));
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err(FileOpenErr::NotFound);
            }
            Err(e) => return Err(FileOpenErr::Other(e.to_string())),
        }
    }

    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(all(target_os = "linux", any(target_arch = "aarch64", target_arch = "arm")))]
    opts.custom_flags(0x8000); // O_NOFOLLOW (arm/aarch64 Linux)
    #[cfg(all(
        target_os = "linux",
        not(any(target_arch = "aarch64", target_arch = "arm"))
    ))]
    opts.custom_flags(0x20000); // O_NOFOLLOW (x86/x86_64 Linux)
    #[cfg(any(
        target_os = "macos",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd"
    ))]
    opts.custom_flags(0x0100); // O_NOFOLLOW

    let file = opts.open(path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            FileOpenErr::NotFound
        } else {
            FileOpenErr::Other(e.to_string())
        }
    })?;
    let meta = file
        .metadata()
        .map_err(|e| FileOpenErr::Other(e.to_string()))?;
    if !meta.is_file() {
        return Err(FileOpenErr::Other("not a regular file".to_string()));
    }
    Ok((file, meta.len()))
}

fn read_file_bounded_nofollow(
    base: &Path,
    path: &Path,
    max_bytes: u64,
) -> Result<Vec<u8>, FileOpenErr> {
    let (file, len) = open_regular_nofollow(base, path)?;
    if len > max_bytes {
        return Err(FileOpenErr::Other(format!("exceeds {max_bytes} byte cap")));
    }
    let mut buf = Vec::new();
    file.take(max_bytes + 1)
        .read_to_end(&mut buf)
        .map_err(|e| FileOpenErr::Other(e.to_string()))?;
    if buf.len() as u64 > max_bytes {
        return Err(FileOpenErr::Other(format!("exceeds {max_bytes} byte cap")));
    }
    Ok(buf)
}

fn hash_file_bounded_nofollow(base: &Path, path: &Path) -> Result<String, String> {
    let (mut file, len) = open_regular_nofollow(base, path).map_err(|e| match e {
        FileOpenErr::NotFound => "not found".to_string(),
        FileOpenErr::Other(s) => s,
    })?;
    if len > MAX_HASH_FILE_BYTES {
        return Err("file exceeds 256 MiB hash cap".to_string());
    }
    let mut hasher = Sha256::default();
    let mut buf = [0u8; 8192];
    let mut remaining = MAX_HASH_FILE_BYTES;
    loop {
        let n = file.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        if n as u64 > remaining {
            return Err("file grew past hash cap".to_string());
        }
        remaining -= n as u64;
        hasher.update(&buf[..n]);
    }
    Ok(hasher.hex())
}
