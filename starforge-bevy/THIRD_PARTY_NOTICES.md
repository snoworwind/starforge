# Third-party notices

The original Starforge code uses MIT. The Bevy executable statically links components from [Horizon](https://github.com/horizon-rust/horizon) under LGPL-3.0-or-later. See the individual manifests under `crates/` for their terms. The [LGPL v3](https://www.gnu.org/licenses/lgpl-3.0.html) supplements [GPL v3](https://www.gnu.org/licenses/gpl-3.0.html). For tagged releases, source and build instructions are in this repository under the matching tag. Local builds are distributed with a corresponding source archive. See RELEASING.md for rebuilding and relinking.

The UI font uses SIL OFL 1.1. See [CREDITS.md](CREDITS.md) and [the bundled notice](assets/licenses/NotoSansSC_OFL.txt).

## Sol voyage

The planetary imagery is credited in [the solar atlas](assets/voyage/planets/SOURCES.md). The [star field](assets/voyage/sky/SOURCES.md) uses NASA SVS Deep Star Maps 2020. Poly Haven supplied the [surface and plant textures](assets/voyage/surface/SOURCES.md) under CC0 1.0. The expedition vessels and pressure suit are original game models.

Retain the following elevation credits when redistributing the executable or derived surveys. See [the elevation data notes](src/voyage/dem/SOURCES.md) for formats, processing and limitations.

The detailed global Earth surface and filtered orbital heights are derived from NOAA National Centers for Environmental Information (2022), [ETOPO 2022 15 Arc-Second Global Relief Model](https://doi.org/10.25921/fd45-gt74), NOAA NCEI, 30 arc-second surface product. NOAA does not endorse this product.

The regional Earth surveys are produced using Copernicus WorldDEM-30 © DLR e.V. 2010-2014 and © Airbus Defence and Space GmbH 2014-2018 provided under COPERNICUS by the European Union and ESA; all rights reserved. [Copernicus DEM licence and attribution](https://dataspace.copernicus.eu/explore-data/data-collections/copernicus-contributing-missions/collections-description/COP-DEM).

The executable also contains these 0.25° elevation grids in metres.

* Mercury — MESSENGER, USGS and NASA. Becker et al., 2016, [First Global Digital Elevation Model of Mercury](https://www.hou.usra.edu/meetings/lpsc2016/pdf/2959.pdf), [GMT Mercury grid](https://oceania.generic-mapping-tools.org/server/mercury/mercury_relief/mercury_relief_10m_p.grd).
* Venus — NASA Magellan radar altimetry, D. Sandwell 2012 compilation, [GMT Venus grid](https://oceania.generic-mapping-tools.org/server/venus/venus_relief/venus_relief_10m_p.grd). Applied the 4,000 m grid offset.
* Earth — Tozer et al. 2019, [Global Bathymetry and Topography at 15 Arc Sec, SRTM15+](https://doi.org/10.1029/2019EA000658), version 2.7. [GMT Earth grid](https://oceania.generic-mapping-tools.org/server/earth/earth_relief/earth_relief_10m_p.grd).
* Moon — NASA Goddard Space Flight Center Scientific Visualization Studio, [CGI Moon Kit](https://svs.gsfc.nasa.gov/4720/), LRO Laser Altimeter. Unsigned LDEM data in half metres with the zero level at 20000.
* Mars — Smith et al., NASA GSFC, Mars Global Surveyor MOLA science team. [MEGDR median elevation v2.0, NASA Planetary Data System](https://pds-geosciences.wustl.edu/mgs/mgs-m-mola-5-megdr-l3-v1/mgsl_300x/meg016/megt90n000eb.lbl). The script rotates the prime-meridian origin by half the width.

The [Generic Mapping Tools data server](https://www.generic-mapping-tools.org/remote-datasets/) supplies the first three grids at ten arc minutes. The map values were averaged to a common footprint. No institutional endorsement is implied.

## Horizon components

The import inventory below records line counts at migration. Some crates are included for reference. Consult `Cargo.toml` and `cargo tree --locked -p starforge-bevy` for the live dependency graph.

| Crate | Rust LOC | License |
|---|---:|---|
| `crates/horizon-world` | 273,621 | LGPL-3.0-or-later |
| `crates/horizon-protocol` | 83,314 | LGPL-3.0-or-later |
| `crates/horizon-core` | 54,250 | LGPL-3.0-or-later |
| `crates/horizon-mod-api-gen` | 41,174 | LGPL-3.0-or-later |
| `crates/horizon-perf` | 23,270 | LGPL-3.0-or-later |
| `crates/horizon-assets` | 16,111 | LGPL-3.0-or-later |
| `crates/horizon-client-core` | 15,575 | LGPL-3.0-or-later |
| `crates/horizon-antidupe` | 14,406 | LGPL-3.0-or-later |
| `crates/horizon-mod-surface` | 13,785 | LGPL-3.0-or-later |
| `crates/horizon-client-input` | 13,681 | LGPL-3.0-or-later |
| `crates/horizon-chunk-store` | 13,419 | LGPL-3.0-or-later |
| `crates/horizon-threads` | 12,851 | LGPL-3.0-or-later |
| `crates/horizon-optifine` | 12,588 | LGPL-3.0-or-later |
| `crates/horizon-prepare` | 10,434 | LGPL-3.0-or-later |
| `crates/horizon-mod-runtime` | 6,958 | LGPL-3.0-or-later |
| `crates/horizon-cosmetics` | 6,632 | LGPL-3.0-or-later |
| `crates/horizon-server-files` | 6,297 | LGPL-3.0-or-later |
| `crates/horizon-release-sign` | 5,613 | LGPL-3.0-or-later |
| `crates/horizon-friends` | 5,484 | LGPL-3.0-or-later |
| `crates/horizon-bots` | 4,911 | LGPL-3.0-or-later |
| `crates/horizon-polytone` | 4,629 | LGPL-3.0-or-later |
| `crates/horizon-perf-format` | 4,279 | LGPL-3.0-or-later |
| `crates/horizon-dualsense` | 4,064 | LGPL-3.0-or-later |
| `crates/horizon-simd` | 3,887 | LGPL-3.0-or-later |
| `crates/horizon-relay` | 3,445 | LGPL-3.0-or-later |
| `crates/horizon-server-launch` | 3,296 | LGPL-3.0-or-later |
| `crates/horizon-hooks` | 2,844 | LGPL-3.0-or-later |
| `crates/horizon-telemetry` | 2,596 | LGPL-3.0-or-later |
| `crates/horizon-anticheat` | 2,520 | LGPL-3.0-or-later |
| `crates/horizon-system` | 2,498 | LGPL-3.0-or-later |
| `crates/horizon-bench` | 1,798 | LGPL-3.0-or-later |
| `crates/horizon-theme` | 1,531 | LGPL-3.0-or-later |
| `crates/horizon-chat-filter` | 1,516 | LGPL-3.0-or-later |
| `crates/horizon-narrator` | 1,480 | LGPL-3.0-or-later |
| `crates/horizon-splitscreen` | 1,309 | LGPL-3.0-or-later |
| `crates/horizon-mod-api-macros` | 1,208 | LGPL-3.0-or-later |
| `crates/horizon-mod-source` | 1,142 | LGPL-3.0-or-later |
| `crates/horizon-guest-stack` | 1,085 | LGPL-3.0-or-later |
| `crates/starforge-input` | 1,010 | LGPL-3.0-or-later |
| `crates/horizon-perf-share` | 872 | LGPL-3.0-or-later |
| `crates/horizon-game-discovery` | 836 | LGPL-3.0-or-later |
| `crates/horizon-pvp-hud` | 799 | LGPL-3.0-or-later |
| `crates/horizon-discord` | 792 | LGPL-3.0-or-later |
| `crates/starforge-net-limits` | 756 | LGPL-3.0-or-later |
| `crates/horizon-mcp` | 583 | LGPL-3.0-or-later |
| `crates/horizon-java-properties` | 560 | LGPL-3.0-or-later |
| `crates/horizon-gamecontroller` | 342 | LGPL-3.0-or-later |
| `crates/starforge-dynres` | 295 | LGPL-3.0-or-later |
| `crates/starforge-chunk-codec` | 218 | LGPL-3.0-or-later |
| `crates/starforge-commands` | 201 | LGPL-3.0-or-later |
| `crates/horizon-platform` | 161 | LGPL-3.0-or-later |
| `crates/horizon-addresses` | 121 | LGPL-3.0-or-later |
| `crates/starforge-cull` | 100 | LGPL-3.0-or-later |
| `crates/horizon-internals` | 5 | LGPL-3.0-or-later |
| `crates/horizon-mod-points` | 4 | LGPL-3.0-or-later |
| `crates/horizon-mod-deps` | 2 | LGPL-3.0-or-later |
