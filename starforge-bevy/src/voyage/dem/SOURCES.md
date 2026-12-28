# Elevation grids

## Global Earth surface

NOAA National Centers for Environmental Information (2022). [ETOPO 2022 15 Arc-Second Global Relief Model](https://doi.org/10.25921/fd45-gt74), NOAA NCEI. This project uses the [30 arc-second surface elevation GeoTIFF](https://www.ngdc.noaa.gov/mgg/global/relief/ETOPO2022/data/30s/30s_surface_elev_gtif/ETOPO_2022_v1_30s_N90W180_surface.tif), accessed 28 December 2026. The data have been modified for the game. NOAA does not endorse this product.

Use Python 3.11 or later with GDAL and NumPy to run `python3 tools/voyage_world.py /path/to/ETOPO_2022_v1_30s_N90W180_surface.tif` in starforge-bevy. The script checks the original file's SHA-256 digest. The 43,200 × 21,600 pixel-centred input is clipped at −96 m underwater. In latitude bands beyond 60° and 74°56′, two and four adjacent columns respectively are averaged to keep comparable ground spacing towards the poles. The game uses eight strips (`world0.bin` through `world7.bin`) ordered north to south. A little-endian offset table points to independent 16 × 16 tiles with a signed base height, unsigned range and up to eight bits per sample. The CPU reads only the neighbourhood required for a height query. These are visual surface data, unsuitable for bathymetry or navigation.

The orbital shader uses the same source at a reduced size. Regenerate `orbital.bin` with `python3 tools/voyage_orbital.py` and NumPy after building the eight strips. Each of the 2,044 × 1,022 output cells combines the overlapping surface samples by spherical area. Land and water are accumulated separately. The mean of the majority is scaled by the absolute difference between the land and water coverage fractions. Store the result in signed little-endian 16-bit metres, ordered eastward from 180° W and southward from the north. A texture guard band is added at load time.

## Other bodies and the earlier Earth grid

Each 0.25° file contains 1440 × 720 signed little-endian 16-bit heights in metres. The first sample is centred on 179.875° W, 89.875° N. Longitude increases eastward. Latitude decreases southward. The surface evaluator adds synthetic small-scale relief and rock scatter. These grids are for visual exploration.

Run `/usr/bin/python3 tools/voyage_elevation.py /path/to/cache` from starforge-bevy with NumPy and GDAL installed to regenerate the data. Attribution and source URLs follow.

* Mercury — MESSENGER, USGS and NASA. Becker et al., 2016, [First Global Digital Elevation Model of Mercury](https://www.hou.usra.edu/meetings/lpsc2016/pdf/2959.pdf), [GMT Mercury grid](https://oceania.generic-mapping-tools.org/server/mercury/mercury_relief/mercury_relief_10m_p.grd).
* Venus — NASA Magellan radar altimetry, D. Sandwell 2012 compilation, [GMT Venus grid](https://oceania.generic-mapping-tools.org/server/venus/venus_relief/venus_relief_10m_p.grd). Applied the 4,000 m grid offset.
* Earth — Tozer et al. 2019, [Global Bathymetry and Topography at 15 Arc Sec, SRTM15+](https://doi.org/10.1029/2019EA000658), version 2.7. [GMT Earth grid](https://oceania.generic-mapping-tools.org/server/earth/earth_relief/earth_relief_10m_p.grd).
* Moon — NASA Goddard Space Flight Center Scientific Visualization Studio, [CGI Moon Kit](https://svs.gsfc.nasa.gov/4720/), LRO Laser Altimeter. Unsigned LDEM data in half metres with the zero level at 20000.
* Mars — Smith et al., NASA GSFC, Mars Global Surveyor MOLA science team. [MEGDR median elevation v2.0, NASA Planetary Data System](https://pds-geosciences.wustl.edu/mgs/mgs-m-mola-5-megdr-l3-v1/mgsl_300x/meg016/megt90n000eb.lbl). The script rotates the prime-meridian origin by half the width.

The [Generic Mapping Tools data server](https://www.generic-mapping-tools.org/remote-datasets/) supplies the first three grids at ten arc minutes. The map values were averaged to a common footprint. No institutional endorsement is implied.


## Regional Earth relief

The derived regional grids in `relief.bin` and optional packs created by `tools/voyage_local.py` were **produced using Copernicus WorldDEM-30 © DLR e.V. 2010-2014 and © Airbus Defence and Space GmbH 2014-2018 provided under COPERNICUS by the European Union and ESA; all rights reserved**.

[Product, licence and attribution terms](https://dataspace.copernicus.eu/explore-data/data-collections/copernicus-contributing-missions/collections-description/COP-DEM) · [GLO-30 Public distribution on AWS](https://registry.opendata.aws/copernicus-dem/)

Run `python3 tools/voyage_relief.py /path/to/cache` in starforge-bevy with NumPy, Pillow and SciPy. It mosaics the source GeoTIFFs before filtering and resampling. The 14 local charts contain a little-endian float64 header (latitude, longitude and metres per degree of longitude), then two 513 × 513 little-endian signed 16-bit grids in metres, with 112 m and 32 m spacing. The first point is the northwest corner. The central post is at the header coordinates.

The source is a digital surface model. Forest canopy, radar returns, sampling and survey date affect the resulting heights. Regional filters, synthetic drainage, weathering and simulated snow and ice alter the game surface. The Amazon floodplain uses a local water table estimated from that surface. Do not use the grids for navigation.

To make additional surveys, see [the flight guide](../../../docs/voyage/README.md#扩展实测地形). Each pack starts with the seven ASCII bytes `SFSOL06` and one zero byte, followed by 1–64 records in the same grid format as `relief.bin`. Retain the Copernicus attribution above when distributing derived surveys.
