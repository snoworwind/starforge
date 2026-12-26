# Elevation grids

Each file contains 1440 × 720 signed little-endian 16-bit heights in metres. The first sample is centred on 179.875° W, 89.875° N. Longitude increases eastward. Latitude decreases southward. The surface evaluator adds synthetic small-scale relief and rock scatter. These grids are for visual exploration.

Run `/usr/bin/python3 tools/voyage_elevation.py /path/to/cache` from starforge-bevy with NumPy and GDAL installed to regenerate the data. Attribution and source URLs follow.

* Mercury — MESSENGER, USGS and NASA. Becker et al., 2016, [First Global Digital Elevation Model of Mercury](https://www.hou.usra.edu/meetings/lpsc2016/pdf/2959.pdf), [GMT Mercury grid](https://oceania.generic-mapping-tools.org/server/mercury/mercury_relief/mercury_relief_10m_p.grd).
* Venus — NASA Magellan radar altimetry, D. Sandwell 2012 compilation, [GMT Venus grid](https://oceania.generic-mapping-tools.org/server/venus/venus_relief/venus_relief_10m_p.grd). Applied the 4,000 m grid offset.
* Earth — Tozer et al. 2019, [Global Bathymetry and Topography at 15 Arc Sec, SRTM15+](https://doi.org/10.1029/2019EA000658), version 2.7. [GMT Earth grid](https://oceania.generic-mapping-tools.org/server/earth/earth_relief/earth_relief_10m_p.grd).
* Moon — NASA Goddard Space Flight Center Scientific Visualization Studio, [CGI Moon Kit](https://svs.gsfc.nasa.gov/4720/), LRO Laser Altimeter. Unsigned LDEM data in half metres with the zero level at 20000.
* Mars — Smith et al., NASA GSFC, Mars Global Surveyor MOLA science team. [MEGDR median elevation v2.0, NASA Planetary Data System](https://pds-geosciences.wustl.edu/mgs/mgs-m-mola-5-megdr-l3-v1/mgsl_300x/meg016/megt90n000eb.lbl). The script rotates the prime-meridian origin by half the width.

The [Generic Mapping Tools data server](https://www.generic-mapping-tools.org/remote-datasets/) supplies the first three grids at ten arc minutes. The map values were averaged to a common footprint. No institutional endorsement is implied.
