//! B01 asset manifest: the catalog is built from code references, then checked
//! against the filesystem (presence, exact path case and
//! unreferenced runtime files). README/CREDITS text is provenance input, never
//! treated as the inventory of what the code actually loads.
//!
//! Run with `--art-audit`; the JSON report is written to
//! `target/art-audit/art-manifest.json`.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde::Serialize;

use super::catalog::{MaterialCatalogReport, catalog_report, catalog_snapshot};
use super::style::ART_STYLE_VERSION;

/// V3 includes every runtime sound. A single self-contained asset set replaces
/// the former live/reserve/download packs.
pub const MANIFEST_SCHEMA_VERSION: u32 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtCategory {
    Creature,
    Shader,
    Audio,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ArtAsset {
    pub key: String,
    pub category: ArtCategory,
    pub path: String,
    pub source: &'static str,
    pub license: &'static str,
    pub style_version: u32,
    pub notes: String,
}

fn asset(category: ArtCategory, path: &str, notes: &str) -> ArtAsset {
    let file = path.rsplit('/').next().unwrap_or(path);
    let stem = file.split('.').next().unwrap_or(file);
    ArtAsset {
        key: format!("{:?}.{stem}", category).to_lowercase(),
        category,
        path: path.to_owned(),
        source: "project",
        license: "MIT",
        style_version: ART_STYLE_VERSION,
        notes: notes.to_owned(),
    }
}

/// Only assets read from disk belong here. The character and orbital meshes
/// are built in memory. The font and menu painting are embedded by Rust.
pub fn builtin_manifest() -> Vec<ArtAsset> {
    let mut out = Vec::new();
    for kind in [
        "aurora", "embercat", "ram", "ibis", "skiff", "halite", "strider", "hopper", "crab",
        "beetle", "manta", "blob", "sentinel",
    ] {
        let (path, _, _) = crate::creatures::creature_model(kind);
        out.push(asset(
            ArtCategory::Creature,
            path,
            "tools/forge_fauna.py · Idle / Walk / React / Strike",
        ));
    }
    for path in crate::audio::SFX_PATHS {
        out.push(asset(
            ArtCategory::Audio,
            path,
            "tools/synthesize_audio.py · PCM",
        ));
    }
    for (key, path, note) in [
        (
            "shader.block_surface",
            "shaders/block_surface.wesl",
            "voxel relief and weather",
        ),
        (
            "shader.virtual_surface",
            "shaders/virtual_surface.wesl",
            "resident horizon texture pages",
        ),
        ("shader.mesh", "shaders/geometry.wesl", "3D mesh stage"),
        (
            "shader.water_reflection",
            "shaders/water_reflection.wesl",
            "shared voxel and curved ocean shading",
        ),
        (
            "shader.orbital_planet",
            "shaders/orbital_planet.wesl",
            "orbital surface and atmosphere",
        ),
        (
            "shader.cloud_shell",
            "shaders/cloud_shell.wesl",
            "volumetric cloud shell",
        ),
        (
            "shader.local_exposure",
            "shaders/visual/local_exposure.wesl",
            "edge-aware local exposure before tone mapping",
        ),
        (
            "shader.exposure_probe",
            "shaders/visual/exposure_probe.wesl",
            "D01 exposure/clipping fullscreen probe",
        ),
    ] {
        let mut candidate = asset(ArtCategory::Shader, path, note);
        candidate.key = key.to_string();
        out.push(candidate);
    }

    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ArtAuditReport {
    pub schema_version: u32,
    pub style_version: u32,
    pub root: String,
    pub source_tree: bool,
    pub assets: Vec<ArtAsset>,
    pub missing_required: Vec<String>,
    /// Files that exist but do not match the manifest's exact path case.
    pub case_mismatches: Vec<String>,
    /// Media files that are not loaded by any system.
    pub unreferenced: Vec<String>,
    /// B02 surface-material coverage and the frozen block→face fingerprints.
    pub catalog: MaterialCatalogReport,
}

impl ArtAuditReport {
    pub fn failure_count(&self) -> usize {
        self.missing_required.len()
            + self.case_mismatches.len()
            + self.unreferenced.len()
            + self.catalog.failure_count()
    }
}

/// Exact-case lookup: `Path::is_file` is case-insensitive on Windows, so walk
/// each segment and compare the real directory entry names as strings.
fn exact_case_file(root: &Path, relative: &str) -> bool {
    let mut current = root.to_path_buf();
    for segment in relative.split('/') {
        let Ok(entries) = std::fs::read_dir(&current) else {
            return false;
        };
        let mut next = None;
        for entry in entries.flatten() {
            if entry.file_name().to_string_lossy() == segment {
                next = Some(entry.path());
                break;
            }
        }
        match next {
            Some(path) => current = path,
            None => return false,
        }
    }
    current.is_file()
}

fn runtime_source_file(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    [
        ".glb", ".gltf", ".wgsl", ".wesl", ".wav", ".ogg", ".mp3", ".flac",
    ]
    .iter()
    .any(|ext| lower.ends_with(ext))
}

fn collect_unreferenced(
    root: &Path,
    directory: &Path,
    referenced: &HashSet<String>,
    out: &mut Vec<String>,
) {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false) {
            collect_unreferenced(root, &path, referenced, out);
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if !runtime_source_file(&name) {
            continue;
        }
        let relative = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");
        if !referenced.contains(&relative) {
            out.push(relative);
        }
    }
}

pub fn audit(root: &Path, source_tree: bool) -> ArtAuditReport {
    let assets = builtin_manifest();
    let referenced: HashSet<String> = assets.iter().map(|item| item.path.clone()).collect();
    let mut report = ArtAuditReport {
        schema_version: MANIFEST_SCHEMA_VERSION,
        style_version: ART_STYLE_VERSION,
        root: root.display().to_string(),
        source_tree,
        missing_required: Vec::new(),
        case_mismatches: Vec::new(),
        unreferenced: Vec::new(),
        catalog: catalog_report(),
        assets,
    };

    for item in &report.assets {
        let full = root.join(&item.path);
        let present = full.is_file();
        if present && !exact_case_file(root, &item.path) {
            report.case_mismatches.push(item.path.clone());
        }
        if !present {
            report.missing_required.push(item.path.clone());
        }
    }

    for directory in ["models", "shaders", "audio"] {
        collect_unreferenced(
            root,
            &root.join(directory),
            &referenced,
            &mut report.unreferenced,
        );
    }
    report.unreferenced.sort();

    report
}

/// CLI entry used by `--art-audit`. Writes the JSON report and returns the
/// process exit code (2 when shipped assets are missing or mis-cased).
pub fn run_audit(root: &Path, source_tree: bool) -> i32 {
    let report = audit(root, source_tree);
    let out_dir = PathBuf::from("target").join("art-audit");
    if let Err(err) = std::fs::create_dir_all(&out_dir) {
        eprintln!("art-audit: 无法创建 {}: {err}", out_dir.display());
    }
    let out_file = out_dir.join("art-manifest.json");
    match serde_json::to_string_pretty(&report) {
        Ok(json) => {
            if let Err(err) = std::fs::write(&out_file, json) {
                eprintln!("art-audit: 写入 {} 失败: {err}", out_file.display());
            }
        }
        Err(err) => eprintln!("art-audit: 序列化报告失败: {err}"),
    }
    let catalog_file = out_dir.join("material-catalog.json");
    match serde_json::to_string_pretty(&catalog_snapshot()) {
        Ok(json) => {
            if let Err(err) = std::fs::write(&catalog_file, json) {
                eprintln!("art-audit: 写入 {} 失败: {err}", catalog_file.display());
            }
        }
        Err(err) => eprintln!("art-audit: 序列化材质目录失败: {err}"),
    }
    println!(
        "ART_AUDIT root={} source_tree={} assets={} missing_required={} case_mismatch={} unreferenced={}",
        report.root,
        report.source_tree,
        report.assets.len(),
        report.missing_required.len(),
        report.case_mismatches.len(),
        report.unreferenced.len(),
    );
    let catalog = &report.catalog;
    println!(
        "ART_AUDIT_CATALOG version={} materials={} blocks={} bindings={} unknown_tiles={} unknown_ground={} unregistered_painters={} unregistered_materials={} unused={} id_fp={:016x} face_fp={:016x}",
        catalog.catalog_version,
        catalog.materials,
        catalog.blocks,
        catalog.face_bindings,
        catalog.unknown_block_tiles.len(),
        catalog.unknown_ground_keys.len(),
        catalog.unregistered_painters.len(),
        catalog.unregistered_materials.len(),
        catalog.unused_materials.len(),
        catalog.id_fingerprint,
        catalog.face_fingerprint,
    );
    for file in &catalog.unknown_block_tiles {
        println!("ART_AUDIT_UNKNOWN_TILE {file}");
    }
    for key in &catalog.unknown_ground_keys {
        println!("ART_AUDIT_UNKNOWN_GROUND {key}");
    }
    for key in &catalog.unregistered_painters {
        println!("ART_AUDIT_UNREGISTERED_PAINTER {key}");
    }
    for key in &catalog.unregistered_materials {
        println!("ART_AUDIT_UNREGISTERED_MATERIAL {key}");
    }
    for key in &catalog.unused_materials {
        println!("ART_AUDIT_UNUSED_MATERIAL {key}");
    }
    for file in &report.unreferenced {
        println!("ART_AUDIT_UNREFERENCED {file}");
    }
    for file in &report.missing_required {
        println!("ART_AUDIT_MISSING {file}");
    }
    for file in &report.case_mismatches {
        println!("ART_AUDIT_CASE {file}");
    }
    println!("ART_AUDIT report={}", out_file.display());
    println!("ART_AUDIT_CATALOG report={}", catalog_file.display());
    if report.failure_count() == 0 {
        println!("ART_AUDIT_OK");
        0
    } else {
        println!("ART_AUDIT_FAIL failures={}", report.failure_count());
        2
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest_by_path(path: &str) -> Option<ArtAsset> {
        builtin_manifest()
            .into_iter()
            .find(|item| item.path == path)
    }

    #[test]
    fn manifest_keys_are_unique_and_paths_nonempty() {
        let mut keys = HashSet::new();
        for item in builtin_manifest() {
            assert!(keys.insert(item.key.clone()), "duplicate key {}", item.key);
            assert!(!item.path.is_empty());
            assert!(
                ["models/", "shaders/", "audio/"]
                    .iter()
                    .any(|prefix| item.path.starts_with(prefix))
            );
        }
    }

    #[test]
    fn code_referenced_models_are_catalogued() {
        for kind in [
            "aurora", "embercat", "ram", "ibis", "skiff", "halite", "strider", "hopper", "crab",
            "beetle", "manta", "blob",
        ] {
            let (path, _, _) = crate::creatures::creature_model(kind);
            assert!(
                manifest_by_path(path).is_some(),
                "creature model not in manifest: {path}"
            );
        }
        assert!(manifest_by_path("models/creatures/sentinel.glb").is_some());
        for path in crate::audio::SFX_PATHS {
            assert_eq!(manifest_by_path(path).unwrap().category, ArtCategory::Audio);
        }
    }

    #[test]
    fn all_runtime_assets_are_original_and_documented() {
        let assets = builtin_manifest();
        assert_eq!(
            assets
                .iter()
                .filter(|a| a.category == ArtCategory::Creature)
                .count(),
            13
        );
        assert_eq!(
            assets
                .iter()
                .filter(|a| a.category == ArtCategory::Audio)
                .count(),
            33
        );
        for item in assets {
            assert_eq!(item.source, "project");
            assert_eq!(item.license, "MIT");
            assert!(!item.notes.is_empty(), "{}", item.key);
        }
    }

    #[test]
    fn source_tree_catalog_is_present_on_disk() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets");
        let report = audit(&root, true);
        assert!(
            report.missing_required.is_empty(),
            "shipped assets missing from source tree: {:?}",
            report.missing_required
        );
        assert!(
            report.case_mismatches.is_empty(),
            "path case mismatches: {:?}",
            report.case_mismatches
        );
        assert!(report.unreferenced.is_empty(), "{:?}", report.unreferenced);
    }

    #[test]
    fn audit_embeds_b02_material_catalog() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets");
        let report = audit(&root, true);
        assert_eq!(report.schema_version, MANIFEST_SCHEMA_VERSION);
        assert_eq!(
            report.catalog.materials,
            crate::art::catalog::MATERIAL_COUNT
        );
        assert_eq!(report.catalog.failure_count(), 0, "{:?}", report.catalog);
        // Catalog failures must surface through the audit's single failure
        // counter, or ART_AUDIT_FAIL would hide a broken block→tile mapping.
        let mut broken = report.clone();
        broken
            .catalog
            .unknown_block_tiles
            .push("dead_tile".to_string());
        assert!(broken.failure_count() > report.failure_count());
    }

    fn write_fixture_file(root: &Path, relative: &str) {
        let path = root.join(relative);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("mkdir");
        }
        std::fs::write(path, b"x").expect("write");
    }

    #[test]
    fn audit_rejects_unregistered_media_and_missing_sounds() {
        let root = std::env::temp_dir().join(format!("starforge-b01-audit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for item in builtin_manifest() {
            write_fixture_file(&root, &item.path);
        }
        assert_eq!(audit(&root, false).failure_count(), 0);
        write_fixture_file(&root, "models/dead_stray.glb");
        write_fixture_file(&root, "audio/orphan.ogg");
        std::fs::remove_file(root.join(crate::audio::SFX_PATHS[0])).unwrap();
        let report = audit(&root, false);
        assert_eq!(report.failure_count(), 3, "{report:?}");
        assert_eq!(
            report.unreferenced,
            ["audio/orphan.ogg", "models/dead_stray.glb"]
        );
        assert_eq!(report.missing_required, [crate::audio::SFX_PATHS[0]]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(windows)]
    #[test]
    fn audit_flags_wrong_case_on_case_insensitive_filesystems() {
        let root = std::env::temp_dir().join(format!("starforge-b01-case-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("mkdir");
        let wrong = root.join("models").join("Creatures");
        std::fs::create_dir_all(&wrong).expect("mkdir");
        std::fs::write(wrong.join("sentinel.glb"), b"x").expect("write");
        let report = audit(&root, false);
        assert!(
            report
                .case_mismatches
                .iter()
                .any(|path| path == "models/creatures/sentinel.glb"),
            "{:?}",
            report.case_mismatches
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
