# STARFORGE

[中文](README.md) · [English](README_EN.md)

STARFORGE's mainline migration from a browser-based Three.js game to a native Bevy application is complete. The current main project lives in [`starforge-bevy/`](starforge-bevy/). The legacy web game, Node.js multiplayer server, and browser regression suite are archived together in [`legacy-web/`](legacy-web/).

## Bevy main version

```powershell
cd starforge-bevy
cargo run --release
cargo run -- --smoke
```

See [`starforge-bevy/README.md`](starforge-bevy/README.md) for the feature list, controls, asset licenses, and test commands.

New in this revision: a **procedural real-time soundtrack** (separate soundscapes per planet, cave, space, station and warp, adaptive to combat and day/night), synthesized ambience beds, weather events (thunderstorms, auroras, sandstorms, meteor showers), 20+ particle presets, camera shake and first-person feel, voxel ambient occlusion, exoskeleton abilities, a discovery codex (**K**), 40+ achievements (**J**), a minimap (**N**), photo mode (**F2**) and contextual onboarding.

**From landing to production:** Preview biome hazards, resources and your outfit before landing. The loading screen tracks actual chunk progress. The update revises 52 block textures, gives 25 machines distinct silhouettes and status signals, and adds material-specific footstep and tool sounds.

The **Frontier Guild** offers 30 renewable supply contracts, seven expeditions with 28 stages, surveys for all 16 biomes, 13 milestones and repeatable village requests. Press **L** and select **远征故事 → 风中邮局** to start the new postal expedition. Take bearings on foot with **C**, recover the lost mail and choose between express delivery and a sound archive. See the [expansion and save notes](starforge-bevy/FRONTIER_EXPANSION.md) (Chinese).

## Automated GitHub releases

Push a `v*` tag matching the version in `starforge-bevy/Cargo.toml` (for example,
`v0.1.0`) to run checks and tests, build Windows x64, and publish a GitHub Release
with the executable, tracked assets, licenses, and SHA-256 checksums. Manual reruns
and prerelease tags are supported. See the [release guide](starforge-bevy/RELEASING.md) (Chinese).

The minimal package runs without the optional large models. Missing ship, station,
and Earth models use procedural visuals; installing the optional packs enables
their full models automatically.

## Legacy web archive

The old source and its documentation are kept under [`legacy-web/`](legacy-web/). That directory is no longer maintained or included in CI; it exists only as a historical archive and migration reference, and is neither a dependency nor a compatibility target for the Bevy version.

## Migration references

- [`starforge-bevy/MIGRATION_REPORT.md`](starforge-bevy/MIGRATION_REPORT.md): migration audit report
- [`STARFORGE_BEVY_PORT_SPEC.md`](STARFORGE_BEVY_PORT_SPEC.md): overall port specification
- [`SPEC_data.md`](SPEC_data.md), [`SPEC_player.md`](SPEC_player.md), and [`SPEC_world.md`](SPEC_world.md): core system specifications
- [`TEXTURES_SPEC.md`](TEXTURES_SPEC.md): procedural texture specification

## Repository layout

```text
starforge/
├── starforge-bevy/   # Current Bevy/Rust main project
├── legacy-web/       # Legacy Three.js/Node.js version and browser tests
├── .github/          # Continuous integration for the Bevy mainline
└── *_SPEC.md         # Port specifications and audit references
```

The code is released under the [MIT License](LICENSE). Third-party asset licenses are documented in [`starforge-bevy/CREDITS.md`](starforge-bevy/CREDITS.md).
