# STARFORGE

[中文](README.md) · [English](README_EN.md) · [Setup](starforge-bevy/README.md#运行) · [Controls](starforge-bevy/README.md#操作)

**SOL expedition** · Start in Earth orbit from the main menu or open a wormhole with `I` during solo spaceflight in the voxel universe. Press `M` to browse 42 destinations across the Solar System, Proxima Centauri and TRAPPIST-1. Press `J` to mark a target, align and press `J` again to jump. Press `T` for the local globe. Exoplanet landscapes, atmospheres and spin are speculative. Over solid ground, press `L` to land or `X` to abort the descent. The descent from the starting Earth orbit takes about 71 seconds. Watch the clouds give way to ridges, layered rock and scree as you approach the surface.

**[Joint expedition (Chinese guide)](starforge-bevy/docs/voyage/expedition.md)** · Earth and the Moon recorded the same flash. Press `F8` to claim the Earth station, hold `R` in orbit and submit the exposure before leaving. Fly all eight chapters solo or press `O` to split the observations with friends, invest in nine ports and add stations to the shared chart.

**Late Light** · Press `K` in SOL to open the original single-player mission desk. Hold `R` in Earth orbit to recover the first signal from a seed vault near Neptune. Trace its journey through twelve chapters, take contracts from three clients, and decide how to reopen the seed routes. Four independent eight-chapter stories are available from the start. Press `V` to operate survey instruments. Use the mission desk to trade and manufacture cargo across nine ports. [Mission walkthrough in Chinese](starforge-bevy/docs/voyage/missions.md)

Hold `E` to leave the pilot seat, then hold it again at each lift to reach the surface. Hold `R` to survey or collect samples. Back at the controls, hold Space to lift off into an 80 m hover. Climb above 1 km and press `I` to open a return wormhole. [Flight guide and data sources (Chinese)](starforge-bevy/docs/voyage/README.md)

**Spacewalks** · At 100 km or higher, finish automated flight, close the wormhole and visitor access, and brake with `X`. Hold `E` to leave the seat, take the inner lift down, then hold `E` at the starboard airlock. Use WASD to thrust, Space and left Ctrl to rise and descend, Shift to boost, and X to brake. Hold Q for precision thrust near the hull. Hold E to reel back in. On foot, press Space to jump. Landing preserves terrain and vegetation. If trees or a steep slope block touchdown, brake to a stop and press `L` to survey nearby ground. Press `L` again to accept the proposed site or `X` to cancel.

![In-game view of the return wormhole from Earth orbit](starforge-bevy/docs/voyage/transit.webp)

STARFORGE combines a voxel sandbox for solo and multiplayer expeditions with a separate three-system universe for solo or LAN flights. SOL focuses on exploration, research and trade. Both universes run in Rust and Bevy. The fleet below belongs to the voxel universe.

![Fleet and station preview rendered offline from game meshes](starforge-bevy/docs/expedition/fleet.webp)

[Terrain, crew, wildlife and flight controls](starforge-bevy/docs/expedition/README.md) · The fleet preview uses offline lighting. Start a new character and world for this build. Press `C` to survey and `Y` to cycle resource types. A matching vein within 3 m of an active marker mines 50% faster.

Once you’ve repaired your ship, you can take off from your base, trade at the space station and follow the river back home. The gameplay screenshots below show world seed `11` before the terrain and ship changes.

## Getting started

Version **0.1.0-alpha.6** uses Bevy 0.20.1. To build from source, install stable Rust 1.97.1 or later and run the following from the repository root.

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
| Navigate | Scan with `C`, open the system map with `M` and hold `J` for the tritium-powered pulse engine. Use Space or Ctrl to dodge incoming fire when out of pulse. Enter the docking zone from above when the shield is down. |
| Return | Fly towards the planet to enter the atmosphere automatically. Slow down over land and press `E` to land. Press `E` again once parked to disembark. |

## Planets and rendering

The game uses the same terrain generator for the orbital map and the ground below. Closer in, the game also samples the tops of blocks you’ve changed. A narrow bridge can fall between samples and only come into view on final approach.

Each planet has six connected regions and a local radius of 16,384 blocks. Players and ships use double-precision coordinates. The game loads 16 × 16 × 512 chunks nearby and simplifies distant terrain and trees. In orbit it uses a global map and two layers of local detail. You may see the terrain change detail during a steep dive.

The native renderer supports voxel indirect lighting, volumetric sunlight and cloud shadows. Close surfaces use pixel-scale parallax. Water combines screen-space reflections, refraction and underwater caustics. Available effects depend on hardware and settings.

[Planet coordinates and terrain streaming](starforge-bevy/docs/cubed-sphere.md) · [Graphics settings](starforge-bevy/README.md#画面与角色)

## Multiplayer and saves

Press `O` in either universe to host or join a room. Each universe has its own rooms and saves.

- **[SOL rooms (Chinese guide)](starforge-bevy/docs/voyage/joint-lan.md)** support up to eight pilots including the host. Share the host’s LAN IPv4 address, UDP port and six-digit code privately. Use `127.0.0.1:17890` only on the host computer. Connections are unencrypted and have no public relay. Play only on a trusted LAN. If the host leaves, the room closes.
- **[Flying together in SOL (Chinese guide)](starforge-bevy/docs/voyage/aboard.md)** · The captain opens boarding with `F8`. Join via `F8` in manual flight within 5 km above the same body, or walk within 5 m of the landed ship’s starboard lift and press `F6`. Walk the decks, run the ship’s systems or fly from a side seat with the captain’s permission. After landing, collect your own samples and return inside before liftoff. Your own ship and cargo stay where you boarded.
- **Voxel** rooms support up to 32 players over UDP. Use matching terrain generators and network protocol 8. The host handles world edits. Guild progress is local to each player.

Create a character and world on first launch. The voxel universe uses version 10 saves and cannot import older formats. Press `F5` to save your character, buildings and machine inventories together with the world.

When backing up a world, copy both `<world>.world.sfw` and the hidden `.<world>.world.sfw.bak` from `saves/worlds/`. If the main voxel save is damaged, the game offers to restore a valid backup.

A saved SOL voyage creates a separate `.expedition` file when you first open the expedition desk, host a room or try to join one. The host saves the team’s investigation and trading assets. Leaving a room restores your local expedition. Your `K` story choices, credits and cargo stay local. You cannot transfer funds or cargo between `K` and `F8`. Back up the entire `saves/voyage/` directory.

## Development and releases

Run these commands in `starforge-bevy/`. The smoke test writes a test save. The screenshot tour uses a separate seed 4242 world.

```sh
cargo test --locked --bin starforge-bevy
cargo run --locked -- --smoke
cargo run --locked -- --capture-tour target/tour
```

- [Native project guide](starforge-bevy/README.md) · [Playtests](starforge-bevy/PLAYTEST_GUIDE.md) · [Art style](starforge-bevy/art/style-guide.md) · [Art plans](starforge-bevy/docs/art-overhaul/README.md)
- [Release guide](starforge-bevy/RELEASING.md) — A `v*` tag matching the Cargo version triggers GitHub Actions to run checks and tests and publish a Windows x64 ZIP with SHA-256 checksums.

## License

The original code is licensed under [MIT](LICENSE). See [third-party notices](starforge-bevy/THIRD_PARTY_NOTICES.md) and [asset and font credits](starforge-bevy/CREDITS.md).
