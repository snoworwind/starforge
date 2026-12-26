# Solar atlas imagery and usage

NASA is the source of the planetary imagery in this directory. The globe
geometry, illumination, weather motion, camera exposure and atmospheric
scattering are simulations by Starforge. NASA has not endorsed this project.

[NASA's image and media guidelines](https://www.nasa.gov/nasa-brand-center/images-and-media/)
cover textures and computer graphical simulations. NASA's own material is
generally free of US copyright. These derivatives contain no NASA insignia,
identifiable people or promotional marks. Retain the source credits with
redistributions. The [NASA 3D Resources project](https://github.com/nasa/NASA-3D-Resources)
also identifies its assets as free and without copyright. Natural Earth
publishes its [map data in the public domain](https://www.naturalearthdata.com/about/terms-of-use/).

## Inputs and processing

All surface maps use pixel-centred 2:1 longitude/latitude sampling. The
prime meridian is in the middle, east points right and north points up.
The renderer repeats longitude and clamps latitude. Texture resolution
describes the delivered game files and can exceed the source resolution.

| Game files | Source | Changes |
| --- | --- | --- |
| earth.jpg | NASA Earth Observatory, Reto Stöckli, [Blue Marble Next Generation, August 2004](https://assets.science.nasa.gov/content/dam/science/esd/eo/images/bmng/bmng-topography-bathymetry/august/world.topo.bathy.200408.3x5400x2700.jpg) | Topography and bathymetry, resampled to 4096 × 2048 |
| earth_fields.png, R | Natural Earth [land, 1:10m](https://naturalearth.s3.amazonaws.com/10m_physical/ne_10m_land.zip) and [lakes, 1:50m](https://naturalearth.s3.amazonaws.com/50m_physical/ne_50m_lakes.zip) | Rasterized coastline and inland waters, 2048 × 1024 |
| moon.jpg | NASA/GSFC Scientific Visualization Studio, Ernie Wright, [CGI Moon Kit](https://svs.gsfc.nasa.gov/4720/), LROC WAC mosaic from NASA/GSFC/Arizona State University | 2019 polar-complete color mosaic, 4096 × 2048 JPEG |
| mars.jpg | NASA 3D Resources, [Mars](https://github.com/nasa/NASA-3D-Resources/tree/master/Images%20and%20Textures/Mars) | Resampled to 2048 × 1024 |
| mercury.jpg | NASA Visualization Technology Applications and Development (VTAD), [Mercury](https://science.nasa.gov/resource/mercury-3d-model/) | Reprojected source UV atlas to 2048 × 1024 |
| venus.jpg | NASA VTAD, [Venus](https://science.nasa.gov/resource/venus-3d-model/) | Cloud tops resampled to 2048 × 1024 |
| jupiter.jpg | NASA VTAD, [Jupiter](https://science.nasa.gov/resource/jupiter-3d-model/) | Reprojected to 4096 × 2048. Belt latitude and longitude adjusted to center the Great Red Spot at the navigation landmark. The shader enhances its warm pigment |
| saturn.jpg, rings.png | NASA VTAD, [Saturn](https://science.nasa.gov/resource/saturn-3d-model/) | Reprojected globe to 2048 × 1024. Extracted the separate RGBA ring profile at 4096 × 16 |
| uranus.jpg, neptune.jpg | NASA VTAD, [Uranus](https://science.nasa.gov/resource/uranus-3d-model/) and [Neptune](https://science.nasa.gov/resource/neptune-3d-model/) | Converted the 1024 × 512 color textures to JPEG |

The green and blue channels of `earth_fields.png` are zero on disk.
Clouds are integrated in a separate spherical volume.
Earth's natural airglow is simulated entirely by the shader.

The bundled maps are historical composites. Their cloud motion, light
levels and storm positions are artistic approximations. Terrain gradients
on Mercury, the Moon and Mars come from the same elevation files as the
landing simulation. The source URLs for these grids are included in
`tools/voyage_elevation.py`.

## Rebuilding

Run `python tools/voyage_planets.py /path/to/cache` from the starforge-bevy
directory with Python 3.11 or later, Pillow, NumPy and SciPy. The script
lists the precise image, GLB and WMS requests. It downloads missing source
files only when rebuilding. The shipped renderer works offline.
