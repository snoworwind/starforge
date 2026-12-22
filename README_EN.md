# STARFORGE

[中文](README.md) · [English](README_EN.md) · [Setup](starforge-bevy/README.md#运行) · [Controls](starforge-bevy/README.md#操作)

STARFORGE is a single-player and multiplayer voxel sandbox built with Rust and Bevy.

![A blue and white ship banks over islands, red cliffs and snowy peaks](starforge-bevy/docs/screenshots/coastal-bank.webp)

Once you’ve repaired your ship, you can take off from your base, trade at the space station and follow the river back home. All three screenshots show the same planet on world seed `11`.

## Getting started

Version **0.1.0-alpha.2** uses Bevy 0.20.1. To build from source, install stable Rust 1.97.1 or later and run the following from the repository root.

```sh
cd starforge-bevy
cargo run --locked --release
```

The game has been tested on Vulkan. Your GPU and driver must support wgpu’s `EXPERIMENTAL_MESH_SHADER`, `IMMEDIATES` and at least 48 bytes of immediate data. See the [build guide](starforge-bevy/README.md#运行) for platform dependencies.

If you downloaded a packaged build, keep `assets/` beside the executable. It contains the models, sounds and shaders.

## On the starting planet

![A ship dives towards a settlement between a winding river, wooded islands and a snowy ridge](starforge-bevy/docs/screenshots/river-valley.webp)

The settlement by the river bend is a colony. You can build a factory nearby, move ore on belts and pipe fluids between machines. Supply the colony with power, oxygen, medical kits and biofiber to earn research data and credits.

To find out what you can make with an ingredient, press `Tab` and search for it in the recipe list. Press `T` for research. If you lose track of your ship, `M` shows it on the map and `N` toggles the minimap.

For a trip away from the base, press `L` and pick **远征故事 → 风中邮局**. Step out of the ship and press `C` to take a bearing. Walk at least 64 metres, scan again and look for the intersection on the chart.

<details>
<summary>Building, research and quests</summary>

- Build from Y=0 through Y=511. Hold `Ctrl` to walk slowly along ledges.
- The starting planet has 36 habitats, including tidal flats, redwood forests and alpine meadows.
- There are 172 block types excluding air, 200 items, 107 recipes and 28 research nodes.
- The campaign spans 34 steps in two chapters. The Frontier Guild offers 30 supply contracts, seven expeditions with 28 stages, surveys for 16 biomes and 13 milestones. In **星灯复联**, you can repair four navigation beacons.

</details>

[Frontier guide](starforge-bevy/FRONTIER_EXPANSION.md)

## From the surface to orbit

![A ship approaches the daylight boundary of the starting planet with a station and a distant world in view](starforge-bevy/docs/screenshots/orbital-twilight.webp)

The starting system has five planets and one space station. If you spot a bay from orbit, you can fly down to it. On a shallow approach, slow down early so you don’t overshoot the coast.

| Stage | Controls |
| --- | --- |
| Launch | Press `E` beside the ship to inspect, repair or board it. Press `W` to launch with fuel or from a launch pad. |
| Fly | Steer with the mouse. Use `W` for thrust, `S` to brake, `Shift` to boost and `A` / `D` to roll. |
| Look around | Switch cameras with `F`. In third person, hold the right mouse button to orbit the ship and scroll to adjust the distance. |
| Navigate | Scan with `C`, open the system map with `M` and hold `J` for the tritium-powered pulse engine. Approach the docking zone above a station to dock automatically. |
| Return | Fly towards the planet to enter the atmosphere automatically. Slow down over land and press `E` to land. Press `E` again once parked to disembark. |

## Planets and rendering

The game uses the same terrain generator for the orbital map and the ground below. Closer in, the game also samples the tops of blocks you’ve changed. A narrow bridge can fall between samples and only come into view on final approach.

Each planet has six connected regions and a local radius of 16,384 blocks. Players and ships use double-precision coordinates. The game loads 16 × 16 × 512 chunks nearby and simplifies distant terrain and trees. In orbit it uses a global map and two layers of local detail. You may see the terrain change detail during a steep dive.

The native renderer supports voxel indirect lighting, volumetric sunlight and cloud shadows. Close surfaces use pixel-scale parallax. Water combines screen-space reflections, refraction and underwater caustics. Available effects depend on hardware and settings.

[Planet coordinates and terrain streaming](starforge-bevy/docs/cubed-sphere.md) · [Graphics settings](starforge-bevy/README.md#画面与角色)

## Multiplayer and saves

Press `O` to host or join a native UDP session with up to 32 players. Use matching terrain generators and network protocol 7. The host handles world edits. Guild progress is local to each player.

Create a character and world on first launch. This build uses version 9 saves and cannot import older formats. Press `F5` to save your character, buildings and machine inventories together with the world.

When backing up a world, copy both `<world>.world.sfw` and the hidden `.<world>.world.sfw.bak` from `saves/worlds/`. If the main file is damaged, the game offers to restore a valid backup.

## Development and releases

Run these commands in `starforge-bevy/`. The smoke test writes a test save. The screenshot tour uses a separate seed 4242 world.

```sh
cargo test --locked --bin starforge-bevy
cargo run --locked -- --smoke
cargo run --locked -- --capture-tour target/tour
```

- [Native project guide](starforge-bevy/README.md) · [Playtests](starforge-bevy/PLAYTEST_GUIDE.md) · [Art style](starforge-bevy/art/style-guide.md)
- [Release guide](starforge-bevy/RELEASING.md) — A `v*` tag matching the Cargo version triggers GitHub Actions to run checks and tests and publish a Windows x64 ZIP with SHA-256 checksums.
- [Web archive](legacy-web/) — The former Three.js game, Node.js server and browser tests are retained for reference. The native build runs independently.

<details>
<summary>Migration and design references</summary>

[Migration report](starforge-bevy/MIGRATION_REPORT.md) · [Port specification](STARFORGE_BEVY_PORT_SPEC.md) · [Data](SPEC_data.md) · [Player](SPEC_player.md) · [World](SPEC_world.md) · [Textures](TEXTURES_SPEC.md) · [Art plans](starforge-bevy/docs/art-overhaul/README.md)

</details>

## License

The original code is licensed under [MIT](LICENSE). See [third-party notices](starforge-bevy/THIRD_PARTY_NOTICES.md) and [asset and font credits](starforge-bevy/CREDITS.md).
