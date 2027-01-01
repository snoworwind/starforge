# Host-centred ephemerides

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
`4fff7837f23d59c72db5de92f376f29e22eabeddc2a2bf75c8a960a5ce657989`.
Run the Rust tests matching `nav::ephemeris` to check against independently
evaluated vectors from the double-precision kernel.

The eleven entries are Mercury, Venus, Earth–Moon barycentre, Moon relative
to Earth, Mars, Jupiter, Saturn, Uranus, Neptune, Sun and the Pluto system barycentre. Except for the
lunar entry, the data are barycentric in J2000 equatorial coordinates.
Starforge subtracts the solar position, resolves Earth and Moon separately
using the DE440 mass ratio, and rotates to J2000 ecliptic axes. Mars and
the outer planets are rendered at their planetary system barycentres.

## Extended catalogue

`nav.rs` stores mean radii in metres, nominal surface gravity in m/s²
and signed sidereal days in Earth days. Geographic coordinates are approximate
waypoints for the generated representations of the named features. Longitudes
are positive east. A location represents an area of interest, not a surveyed
landing site. The catalogue preserves slots 0–8 of the original save format.

- **Ceres** (9) uses [JPL SBDB, solution 48](https://ssd-api.jpl.nasa.gov/sbdb.api?sstr=1&full-prec=true)
  at JD 2461200.5 TDB. The fixed osculating ellipse drifts away from the
  epoch as planetary perturbations accumulate. Pole and spin use PCK 00011.
- **Pluto and Charon** (10–11) share the DE440s target 9 barycentre.
  Their orbit is treated as a circular 19,596 km separation resolved
  about that moving point using approximate gravitational parameters
  869.6 and 106.1 km³/s². The PCK pole, W and rate of Pluto determine
  both synchronously rotating surfaces. The pole south of the celestial
  equator already encodes their retrograde motion.
- **Mars through Neptune satellites** (12–31, 40–41) use [JPL satellite mean
  elements](https://ssd.jpl.nasa.gov/sats/elem/) and [physical
  parameters](https://ssd.jpl.nasa.gov/sats/phys_par/). The solution
  identifiers are MAR099, JUP365, SAT441, URA182, NEP098 and NEP105.
  The orbital plane is defined relative to the tabulated Laplace pole,
  the primary's J2000 equatorial plane or the ecliptic. The epochs are
  JD 2451545.0 TDB except Nereid (JD 2458849.5). For synchronous moons
  use the PCK prime-meridian drift to set the mean sidereal rate,
  avoiding accumulation of rounded period errors. The sub-parent meridian
  is fixed at zero in the **mean** orbit. Eccentricity causes optical
  libration. JPL GM and volumetric mean radius determine surface gravity
  via GM/R², omitting centrifugal and shape effects. Nereid has no good
  GM in the table. Its approximate gravity assumes a density of 1.5 g/cm³
  and radius of 170 km. Its 11.6 h rotation follows the K2 photometry
  of [Kiss et al. (2016)](https://doi.org/10.1093/mnras/stw081);
  spin axis and phase are assumptions. [Hyperion](https://science.nasa.gov/saturn/moons/hyperion/)
  tumbles chaotically. The simulation illustrates this with a nominal 13-day
  rotation and a time-varying tilt and angular rate. Its orientation is
  illustrative. The GM estimate for Proteus has a large uncertainty.
- **Proxima Centauri b and TRAPPIST-1 b–h** (32–39) use numerical
  data from the [NASA Exoplanet Archive](https://exoplanetarchive.ipac.caltech.edu/),
  operated by the California Institute of Technology under contract with NASA
  under the Exoplanet Exploration Program. To reproduce the input selection,
  use [TAP](https://exoplanetarchive.ipac.caltech.edu/docs/TAP/usingTAP.html)
  with the following query. Composite parameters can change and can combine
  measurements from different publications. The values in the source are
  a fixed snapshot.

```sql
SELECT pl_name,pl_rade,pl_masse,pl_msinie,pl_orbper,pl_tranmid,pl_orbsmax,
       pl_orbincl,pl_orblper,pl_orbeccen,sy_dist,ra,dec,st_rad,st_lum,pl_insol
FROM pscomppars
WHERE hostname = 'TRAPPIST-1' OR pl_name = 'Proxima Cen b'
```

The two red dwarfs have independent local coordinates. Fixed ICRS directions
and parsec distances give a translation for interstellar jumps only. Proper
motion, light-time across systems and the distant Alpha Centauri AB pair
are omitted. Power uses the bolometric luminosity divided by squared
orbital distance, normalized to Earth. Stellar angular size uses host
radius. TRAPPIST-1 gravity uses measured mass and radius ratios with
Earth set to 9.81 m/s² and 6371 km. For Proxima b only a minimum mass
is available. The estimate uses 1.055 Earth masses and a model radius
of 1.02 Earth radii. Its assumed 88° inclination is illustrative.

The orbital phase is set from inferior conjunction near true anomaly
90° minus the argument of periastron. Conjunction times are used directly
as TDB epochs for the game. The node is arbitrary and common to all
TRAPPIST-1 planets. Proxima b has no confirmed transit. Synchronous rotation,
zero obliquity, atmosphere, landmarks, terrain and surface habitability
of these extrasolar planets are model choices. No resolved surface
imagery exists for these worlds.

The added Kepler orbits omit precession, close encounters, mutual
perturbations and transit timing variations. They reproduce characteristic
scales, speeds and illumination, not precision positions or predicted events.

## Limits

The result models geometric positions at the same instant, omitting
light travel time and aberration. UTC approximates UT1. No polar motion,
Earth nutation or future leap seconds are predicted. DE440 positions beyond
the table endpoints are clamped to the nearest interval boundary.
Eclipse factors use the apparent angular radii of a uniform solar disc and
a spherical companion at the observer. This omits limb darkening, atmospheric
refraction and eclipse shadows on remote terrain.
The ephemeris is intended for visual simulation only.
