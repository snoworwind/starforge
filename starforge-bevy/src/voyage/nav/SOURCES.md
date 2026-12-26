# Sol ephemeris

The **Starforge project contributors** produced `de440.bin` for Starforge.
It is a reduced table of numeric coefficients in a game-specific format. The game contains no SPICE Toolkit software and needs
no online service or external astronomy library.

## Sources and use

- Numerical data from NASA/JPL [DE440s](https://naif.jpl.nasa.gov/pub/naif/generic_kernels/spk/planets/de440s.bsp),
  provided through NASA's Navigation and Ancillary Information Facility.
  See Park et al. (2021), [The JPL Planetary and Lunar Ephemerides DE440
  and DE441](https://doi.org/10.3847/1538-3881/abd414).
- Body rotation constants in `ephemeris.rs` use the IAU Working Group on
  Cartographic Coordinates and Rotational Elements model tabulated in
  [PCK 00011](https://naif.jpl.nasa.gov/pub/naif/generic_kernels/pck/pck00011.tpc)
  (27 December 2022). Earth instead uses Greenwich mean sidereal time
  and mean precession to J2000. Leap seconds follow the
  [IERS Bulletin C history](https://hpiers.obspm.fr/iers/bul/bulc/Leap_Second.dat).
- [NAIF rules](https://naif.jpl.nasa.gov/naif/rules.html) permit use of the
  source kernels, including commercial use without fees or licensing.
  The original kernel files are not redistributed here. The Starforge
  conversion, directory format and Rust implementation are the work of
  this project under its repository license.

## Reproduction and checks

With Python 3.10 or newer, download the linked DE440s file and run
`python3 src/voyage/nav/reduce.py /path/to/de440s.bsp` from `starforge-bevy`.
The script uses only the standard library. It checks the source SHA-256,
retains full intervals covering 1970 through 2119, and rounds Chebyshev
coefficients to integer metres. It checks an upper bound on the error
for every coordinate in every interval. The output SHA-256 is
`f9bb23434c14d9095a0666765bbf5d923f7848d2d6c7e69e2dd96f8199ac378e`.
Run the Rust tests matching `nav::ephemeris` to check against independently
evaluated vectors from the double-precision kernel.

The ten entries are Mercury, Venus, Earth–Moon barycentre, Moon relative
to Earth, Mars, Jupiter, Saturn, Uranus, Neptune and Sun. Except for the
lunar entry, the data are barycentric in J2000 equatorial coordinates.
Starforge subtracts the solar position, resolves Earth and Moon separately
using the DE440 mass ratio, and rotates to J2000 ecliptic axes. Mars and
the outer planets are rendered at their planetary system barycentres.

## Limits

The result models geometric positions at the same instant, omitting
light travel time and aberration. UTC approximates UT1. No polar motion,
Earth nutation or future leap seconds are predicted. Positions beyond
the table endpoints are clamped to the nearest interval boundary.
Eclipse factors use the apparent angular radii of a uniform solar disc and
a spherical companion at the observer. This omits limb darkening, atmospheric
refraction and eclipse shadows on remote terrain.
The ephemeris is intended for visual simulation only.
