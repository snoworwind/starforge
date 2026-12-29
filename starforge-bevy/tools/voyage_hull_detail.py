"""Fixed maintenance fittings for the four Sol expedition hulls.

Coordinates in metres, aft +Z. Only opaque, non-moving parts go into this
pass. The drive nozzles, variable plume and the boarding assemblies belong
to the other generators. All detail shares the existing mesh and finishes.
"""
from math import cos, sin, tau
import sys


_GILT = "bc8953"
_COLD = "c2ebff"


def _code(g, p, right, up, height, code):
    """Stencilled service codes, on a recessed strip in a metal frame."""
    normal = g.unit(g.cross(right, up))
    pitch = height * .75
    axes = (right, normal, up)
    width = len(code) * pitch
    g.box(g.METAL, g.STEEL, p, (width + .20, .068, height + .15), axes, .18, .015)
    g.box(g.CARBON, "26323c", g.along(p, normal, .036),
          (width + .14, .024, height + .097), axes, .13)
    for i, c in enumerate(code):
        x = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ-/".index(c) * 24
        centre = g.along(g.along(p, normal, .053), right, pitch * (i - (len(code)-1)*.5))
        corners = [g.along(g.along(centre, right, a*pitch), up, b*height)
                   for a, b in ((-.5, .5), (.5, .5), (.5, -.5), (-.5, -.5))]
        uv = [(u/2048, v/2048) for u, v in
              ((x+1, 2017), (x+23, 2017), (x+23, 2047), (x+1, 2047))]
        g.face(g.DECAL, g.WHITE, corners, normal, uv)


def _line(g, start, end, radius, metal, bands):
    """Pipe spool with crimp collars. Fractions run from start to end."""
    g.tube(g.METAL, metal, start, end, radius, count=8)
    for t in bands:
        g.tube(g.METAL, g.GRAPHITE, g.mix(start, end, t-.024),
               g.mix(start, end, t+.024), radius*1.28, count=8)


def _service_hatches(g, s):
    """Flush fuel-access trays on the level deck beside the docking collar.

    The inspection covers share one cast sill. The port corner is clipped
    to give the folding sensor head its full travel aft of the tray.
    """
    def sheet(mat, colour, outline, y, height, bevel):
        g.plate(mat, colour, [(s*x, y, z) for x, z in outline], g.Y, height, bevel)

    rim = [(5.904, .415), (7.252, .415), (9.41, 4.989), (10.64, 8.643),
           (10.64, 10.788), (9.623, 11.718), (7.175, 11.718),
           (5.614, 8.367), (5.614, 1.217)]
    sheet(g.HULL, g.shade, rim, 5.77, .786, .129)
    # A narrow, continuous reveal below the overlapping ceramic covers.
    inset = [(x*.939+.061*7.88, z*.939+.061*6.04) for x, z in rim]
    sheet(g.CARBON, g.DARK, inset, 6.523, .095, .047)
    front = [(5.941, 1.593), (6.33, .986), (7.035, .986),
             (8.841, 4.998), (8.323, 5.275), (5.941, 4.172)]
    sheet(g.HULL, g.light, front, 6.607, .174, .078)
    lid = [(5.944, 4.364), (9.245, 5.908), (10.279, 8.825),
           (10.279, 10.389), (9.396, 11.277), (7.494, 11.277), (5.944, 8.194)]
    sheet(g.HULL, g.skin, lid, 6.607, .191, .061)
    # A single owner-coloured bar follows the break in the outer panel.
    for z, width, mat, tone in ((5.024, .574, g.PAINT, g.WHITE), (5.73, .107, g.HULL, _GILT)):
        g.face(mat, tone, [(s*x, 6.81, z+.466*(x-6.066)+k)
               for x, k in ((6.066, 0.), (9.245, 0.), (9.245, width), (6.066, width))], g.Y)
    # The upper lip, dark seal and ceramic cap form a stepped bayonet.
    # The three radial lock arms reach from the cap out to the sill.
    p = (s*8.337, 6.766, 8.596)
    for lo, hi, radius, colour, mat in (
        (0., .151, 1.276, g.GRAPHITE, g.METAL),
        (.146, .208, 1.157, g.STEEL, g.METAL),
        (.204, .223, 1.019, g.BLACK, g.CARBON),
        (.218, .311, .832, g.light, g.HULL),
    ):
        g.tube(mat, colour, g.along(p, g.Y, lo), g.along(p, g.Y, hi), radius, count=16)
    for j in range(3):
        angle = j*tau/3 + .264
        ray = (s*cos(angle), 0., sin(angle))
        axes = ray, g.Y, g.cross(ray, g.Y)
        root = g.along(g.along(p, ray, .912), g.Y, .314)
        g.box(g.METAL, g.DARK, root, (.747, .192, .248), axes, .52, .038)
        g.box(g.METAL, _GILT, g.along(root, g.Y, .108), (.324, .041, .163), axes)
        pin = g.along(root, ray, .243)
        g.tube(g.METAL, g.NICKEL, pin, g.along(pin, g.Y, .174), .077, count=6)
    _code(g, g.along(p, g.Y, .339), g.X, g.NEG_Z, .206, "F-01" if s < 0 else "F-02")
    # Two recessed hinges and a captive lifting handle at the far edge.
    for x in (7.902, 9.144):
        a = (s*x, 6.823, 11.076)
        g.tube(g.METAL, g.GRAPHITE, g.along(a, g.X, -.262), g.along(a, g.X, .262), .114)
        g.tube(g.METAL, g.STEEL, g.along(a, g.X, -.09), g.along(a, g.X, .09), .131)
    for k in (-1, 1):
        g.box(g.METAL, g.GRAPHITE, (s*(6.878+k*.394), 6.862, 3.269),
              (.153, .224, .377), cut=.4, bevel=.039)
    g.girder(g.METAL, _GILT, (s*6.473, 6.931, 3.269), (s*7.287, 6.931, 3.269), .117)


def _spine(g, i):
    """One uninterrupted thermal fairing from the sensor deck to the stern.

    Crest and chine use the adjacent armour's stations. Their vertices
    meet exactly, with no dark base mesh showing through between panels.
    """
    stations = [
        # z, half-width of crest and chine, heights at crest and chine
        (10.10, 1.93, 2.72, 5.75, 4.83),
        (15.55, 2.89, 4.29, 7.08, 5.24),
        (19.20, 3.37, 4.73, 7.51, 5.61),
        (26.85, 3.37, 4.73, 7.51, 5.61),
        (30.16, 2.92, 4.14, 6.98, 5.09),
        (34.74, 2.08, 3.14, 5.98, 4.19),
    ]
    rings = []
    for z, crest, width, hi, low in stations:
        # The three-drive variant carries the heat shield above the
        # centre booster. Leave its entire upper fairing unobstructed.
        root = 4.07 if i == 2 and z >= 30. else 2.94
        rings.append([
            (-width, root, z+.78), (-width, low, z+.78), (-crest, hi, z),
            (crest, hi, z), (width, low, z+.78), (width, root, z+.78),
            (crest, root, z), (-crest, root, z),
        ])

    # Keep the two long shoulder breaks sharp, with continuous highlights
    # along the run of the back. Both sides of an edge share exactly the
    # same longitudinal normal; there is no seam on the centreline.
    finishes = (g.shade, g.skin, g.light, g.skin, g.shade, g.DARK, g.DARK, g.DARK)
    for k, color in enumerate(finishes):
        nxt = (k+1) % len(finishes)
        normals = []
        for j, ring in enumerate(rings):
            prior, following = rings[max(0, j-1)], rings[min(len(rings)-1, j+1)]
            a = g.mix(prior[k], prior[nxt], .5)
            b = g.mix(following[k], following[nxt], .5)
            across = g.sub(ring[nxt], ring[k])
            normals.append(g.unit(g.cross(g.sub(b, a), across)))
        for j, (a, b) in enumerate(zip(rings, rings[1:])):
            g.face(g.HULL, color, [a[k], a[nxt], b[nxt], b[k]], normals[j],
                   smooth=[normals[j], normals[j], normals[j+1], normals[j+1]])

    # Close each end with a continuous central face and two swept cheeks.
    for ring, n in ((rings[0], g.NEG_Z), (rings[-1], g.Z)):
        l, a, b, c, d, r, v, u = ring
        g.face(g.HULL, g.shade, [l, a, b, u], n)
        g.face(g.HULL, g.shade, [u, b, c, v], n)
        g.face(g.HULL, g.shade, [v, c, d, r], n)

    _ridge(g, i)
    _tail_vanes(g)


def _ridge(g, i):
    """Three stepped courses on the shared fairing. The underlying skin
    stays continuous under every seam, right out to the shoulder joints.
    """
    # A slim graphite web carries the overlapping ceramic panels. Both ends
    # taper into the old shell, clear of the receiver and the aft booster.
    g.hull(g.HULL, [g.skin, g.shade, g.GRAPHITE, g.shade, g.GRAPHITE], [
        (11.84, 0., 1.17, 5.73, 6.29),
        (15.55, 0., 2.58, 6.74, 7.35),
        (19.20, 0., 3.27, 7.18, 8.075),
        (26.85, 0., 3.27, 7.18, 8.075),
        (30.16, 0., 2.81, 6.64, 7.57),
        (34.60, 0., 1.95, 5.75, 6.29),
    ], .189)

    # Fore armour ends on a diagonal rather than a transverse bulkhead.
    # The exposed bevel catches the low sun over the telemetry aerial.
    lead = [(-1.07, 11.97), (1.18, 11.97), (2.63, 15.61),
            (3.09, 19.36), (-2.88, 17.63), (-2.45, 14.97)]
    g.plate(g.HULL, g.light,
            [(x, 6.045+.282*(z-11.97), z) for x, z in lead], g.Y, .371, .102)

    # The port service lid has its own recessed serial and a pair of
    # captive quarter-turn latches in each of the clipped ends.
    lid = [(-3.07, 17.82), (-.96, 18.43), (-.96, 26.65),
           (-1.71, 27.59), (-2.98, 27.13), (-3.18, 25.90), (-3.18, 19.58)]
    g.plate(g.HULL, g.skin, [(x, 7.727, z) for x, z in lid], g.Y, .57, .095)
    g.box(g.HULL, g.GRAPHITE, (-2.078, 8.301, 22.72), (1.92, .067, 7.35),
          cut=.318, bevel=.028)
    g.sticker((-2.078, 8.349, 22.72), g.Z, g.NEG_X, 6.73, 1.586, 4+i, g.Y)
    for z in (18.842, 26.634):
        for x in (-2.658, -1.611):
            p = (x, 8.258, z)
            g.tube(g.METAL, g.GRAPHITE, p, g.along(p, g.Y, .079), .11, count=10)
            g.tube(g.METAL, g.STEEL, p, g.along(p, g.Y, .095), .071, count=6)

    # Fold the outer third of the starboard panel down to the cooling
    # manifold. The stripe follows both folds at a constant paint offset.
    fold = [(-.844, 8.489), (2.307, 8.489), (2.932, 8.267), (3.292, 7.756)]
    edges = [[(x, y, 18.765+.29*x), (x, y, 27.136-.42*x)] for x, y in fold]
    for (a, b), (c, d) in zip(edges, edges[1:]):
        g.face(g.HULL, g.light, [a, c, d, b], g.Y)
        for p, q, n in [(a, c, g.NEG_Z), (b, d, g.Z)]:
            g.face(g.HULL, g.shade, [p, q, (q[0], 7.48, q[2]), (p[0], 7.48, p[2])], n)
    for (a, b), n in [(edges[0], g.NEG_X), (edges[-1], g.X)]:
        g.face(g.HULL, g.shade, [a, b, (b[0], 7.48, b[2]), (a[0], 7.48, a[2])], n)
    for start, span, paint in ((20.011, .952, g.accent), (21.189, .172, _GILT)):
        line = [(x, y+.015, start+.643*x) for x, y in fold]
        for a, b in zip(line, line[1:]):
            g.face(g.HULL, paint, [a, b, g.along(b, g.Z, span),
                                   g.along(a, g.Z, span)], g.Y)

    # A short louvred inspection panel between two flush hinge pins.
    # Only this cassette opens into the dark mechanical layer.
    case = [(-.484, 23.419), (.574, 23.419), (1.918, 24.252),
            (1.918, 25.69), (-.484, 26.694)]
    g.plate(g.METAL, g.GRAPHITE, [(x, 8.445, z) for x, z in case], g.Y, .09, .028)
    for k in range(6):
        x = -.298 + .396*k
        a, b = (x, 8.521, 23.68+max(x-.50, 0)*.642), (x, 8.521, 26.322-.419*x)
        g.girder(g.METAL, g.STEEL if k in (0, 5) else g.DARK, a, b, .149, .071)
    for k in (-1, 1):
        p = (1.917, 8.459, 23.644+.166*k)
        g.tube(g.METAL, g.GRAPHITE, p, g.along(p, g.Y, .081), .119, count=8)
        g.tube(g.LAMP, _COLD, p, g.along(p, g.Y, .093), .056, count=8, seated=True)


def _tail_vanes(g):
    """Aft thermal jacket with a staggered return and short exhaust slots."""
    # The nested metal layer is only exposed in the short trapezoidal
    # gap behind the pressure lock, not the entire length of the spine.
    for s in (-1, 1):
        panel = [(s*.041, 27.78), (s*1.611, 27.739), (s*3.032, 28.47),
                 (s*2.732, 30.891), (s*1.611, 32.579), (s*.041, 33.941)]
        g.plate(g.HULL, g.skin if s < 0 else g.light,
                [(x, 7.821-.217*(z-27.78), z) for x, z in panel], g.Y, .448, .113)
        # A short heat sink under the trailing edge of the diagonal fold.
        for j in range(4):
            x = 1.788+j*.344
            start = 27.671 if s < 0 else 27.253-.418*x
            stop = 27.687+(x-1.611)*.50
            if s < 0:
                start -= (x-1.788)*.29
            g.girder(g.METAL, g.STEEL, (s*x, 8.112, start),
                     (s*x, 7.938, stop+.26), .132, .261)

    # Expose the hinge only between the two swept blade roots.
    pivot = (.173, 8.04, 27.421)
    tip = (1.65, 8.04, 27.421)
    g.tube(g.METAL, _GILT, pivot, tip, .094, count=10)
    for t in (.12, .83):
        p = g.mix(pivot, tip, t)
        g.tube(g.METAL, g.STEEL, g.along(p, g.X, -.096),
               g.along(p, g.X, .096), .133, count=10)

    # Sloped shield overhangs the exhaust. A continuous light slit makes
    # the aft edge readable from the chase camera at orbital distances.
    g.hull(g.HULL, [g.shade, g.skin, g.GRAPHITE], [
        (31.54, 0., 2.36, 6.43, 7.19),
        (33.17, 0., 2.265, 6.23, 7.071),
        (34.65, 0., 1.928, 5.82, 6.547),
        (34.88, 0., 1.77, 5.856, 6.493),
    ], .241)
    frame = g.X, g.Z, g.Y
    for side in (-1, 1):
        g.girder(g.LAMP, g.ICE, (side*1.279, 6.251, 34.912),
                 (side*1.672, 6.002, 34.912), .074, .104)
    g.box(g.LAMP, _COLD, (0, 6.251, 34.913), (2.628, .078, .127), frame, .48)


def _capture_rail(g, i, s):
    """Folded berthing gripper and a dual optical head above the hangar."""
    n = g.mul(g.X, s)
    right = g.mul(g.Z, -s)
    axes = (right, n, g.Y)
    centre = 11.42 if i == 2 else 4.47

    def pad(x, y, z):
        return s*x, y, centre+z

    for k in (-1, 1):
        # Bolted into both lintel and sill. Leave the warning stripes and
        # clearance between the slide doors completely unobstructed.
        y = 3.561*k - .09
        g.box(g.CARBON, g.DARK, pad(17.137, y, 0), (7.589, .515, .562), axes, .42, .071)
        for offset in (-.157, .157):
            a = pad(17.432, y+offset, -3.611)
            b = pad(17.432, y+offset, 3.611)
            _line(g, a, b, .091, g.STEEL, (.176, .795))
        for j in (-1, 1):
            z = j*3.096
            q = pad(17.508, y, z)
            g.box(g.HULL, g.skin, q, (1.222, .441, .878), axes, .42, .092)
            g.tube(g.METAL, g.DARK, q, g.along(q, n, .297), .283, count=10)
            g.tube(g.METAL, g.STEEL, g.along(q, n, .277), g.along(q, n, .338),
                   .204, .139, 8, seated=True)
            a = pad(17.696, y, z-j*.412)
            b = pad(17.591, y+k*.064, j*.846)
            g.girder(g.METAL, g.GRAPHITE, a, b, .259, .342)
            g.girder(g.METAL, g.NICKEL, g.along(a, n, .134), g.along(b, n, .134),
                     .062, .078)
            g.box(g.HULL, g.accent, b, (.441, .432, .531), axes, .33, .056)
        q = pad(17.437, y, 0)
        g.box(g.HULL, g.shade, q, (1.428, .689, 1.046), axes, .411, .097)
        if k == 1:
            g.box(g.CARBON, g.BLACK, pad(17.791, y, 0), (1.106, .129, .591), axes, .51)
            for d in (-.258, .258):
                p = pad(17.843, y, d)
                g.tube(g.METAL, g.STEEL, p, g.along(p, n, .119), .228, .191, 12)
                g.tube(g.CARBON, g.BLACK, p, g.along(p, n, .128), .156, count=12, seated=True)
                g.tube(g.METAL, "508491", p, g.along(p, n, .144), .113, count=12)
        else:
            _code(g, pad(17.778, y, 0), right, g.Y, .297, 'B-0'+str(i+1))


def _shutters(g, i, s):
    """Recessed, sloping dump shutters in the haunches of the two cutters."""
    # The outer faces are swept much harder on the short, three-drive model.
    if i == 0:
        p = (s*17.027, 5.981, 25.327)
        n = g.unit((s*.291, .919, .256))
        length = 5.682
    else:
        p = (s*16.446, 6.062, 24.492)
        n = g.unit((s*.319, .912, .264))
        length = 5.399
    side = g.unit(g.cross(n, g.Z))
    fwd = g.unit(g.cross(side, n))
    axes = (side, n, fwd)
    width = 2.356 if i == 0 else 2.174

    def at(x, y, z):
        return g.add(g.along(p, n, y), g.add(g.mul(side, x), g.mul(fwd, z)))

    g.box(g.HULL, g.shade, at(0, -.337, 0), (width+.433, 1.203, length+.314),
          axes, .395, .126)
    g.box(g.CARBON, g.BLACK, at(0, .268, 0), (width, .141, length), axes, .371, .039)
    # The stepped shutters leave an actual dark gap and a lit return bevel.
    count = 8 if i == 0 else 6
    pitch = (length-.843) / count
    tilted = (side, g.unit(g.add(n, g.mul(fwd, -.502))),
              g.unit(g.add(fwd, g.mul(n, .502))))
    for j in range(count):
        z = (.5+j-count/2)*pitch
        g.box(g.METAL, g.STEEL if j % 3 else "828f99", at(0, .432, z),
              (width-.478, .119, .881*pitch), tilted, .289, .026)
    for k in (-1, 1):
        x = k*(width/2-.192)
        a, b = at(x, .516, .279-length*.5), at(x, .516, length*.5-.279)
        g.box(g.HULL, g.skin, at(x, .389, 0), (.263, .438, length-.387), axes, .4, .067)
        _line(g, a, b, .124, g.NICKEL, (.086, .332, .837))
    for j in (-1, 1):
        g.box(g.HULL, g.light, at(0, .464, j*(length*.5-.198)),
              (width+.126, .434, .406), axes, .494, .057)
    # Feed pipes enter below the aft shutter and terminate at the armour.
    for k in (-1, 1):
        a = at(k*.497, .46, length*.5-.13)
        b = at(k*.497, .43, length*.5+.516)
        c = at(k*.429, -.949, length*.5+1.039)
        g.tube(g.METAL, g.STEEL, a, b, .119, count=9)
        _line(g, b, c, .117, "956744", (.192, .412))


def _freight(g, s):
    """Stack clamps tie the carrier's two cargo rows into its rear bulkhead."""
    for lane, x in enumerate((15.126, 20.406)):
        z = 23.388
        p = (s*x, 4.474, z)
        # The spring pack sits on the container end face. Two struts transfer
        # the load into hard points on the deck below each container.
        g.box(g.CARBON, g.BLACK, p, (4.448, .37, 1.439), (g.X, g.Z, g.Y), .312, .067)
        g.box(g.HULL, g.skin, (s*x, 4.417, z+.212), (3.791, .173, 1.218),
              (g.X, g.Z, g.Y), .197, .054)
        _code(g, (s*x, 4.372, z+.291), g.X, g.Y, .468,
              'LC-'+str(10 + lane + (2 if s > 0 else 0)))
        for k in (-1, 1):
            a = (s*x+k*2.252, 5.201, z-.421)
            b = (s*x+k*1.432, 3.648, z+.853)
            c = (s*x+k*1.11, 3.505, z+1.647)
            g.girder(g.METAL, g.GRAPHITE, a, b, .287, .501)
            g.tube(g.METAL, g.STEEL, g.add(a, (0, .195, .149)),
                   g.add(b, (0, .234, .168)), .106, count=8)
            g.girder(g.HULL, g.shade, b, c, .538, .489)
            g.box(g.HULL, g.accent, c, (.756, .792, .749), cut=.414, bevel=.087)
            g.tube(g.METAL, g.STEEL, c, g.along(c, g.Y, .539), .141, count=6)
    for z in (11.14, 16.372, 17.603, 22.987):
        # Bridge lifting eyes are bolted to existing ISO corner sockets.
        a, b = (s*12.691, 5.428, z), (s*22.749, 5.428, z)
        g.girder(g.METAL, g.DARK, a, b, .274, .231)
        g.girder(g.METAL, g.STEEL, g.along(g.mix(a,b,.01), g.Y, .111), g.along(g.mix(a,b,.99), g.Y, .111),
                 .153, .084)
        for x in (12.776, 17.775, 22.73):
            g.box(g.HULL, g.skin, (s*x, 5.463, z), (.584, .489, .465), cut=.285, bevel=.062)
            g.box(g.METAL, g.GRAPHITE, (s*x, 5.712, z), (.389, .077, .266))
    # Folding transfer rail stowed against the outboard row.
    for y, first in ((3.089, 11.394), (-2.127, 12.881)):
        a = (s*23.454, y, first)
        b = (s*23.454, y, first+11.263)
        g.girder(g.CARBON, g.DARK, g.mix(a,b,.007), g.mix(a,b,.993), .309, .677)
        for k in (-.169, .169):
            offset = (s*.174, k, 0)
            _line(g, g.add(a, offset), g.add(b, offset), .119, g.STEEL, (.128, .835))
        for f in (.02, .468, .598, .983):
            p = g.mix(a, b, f)
            g.box(g.METAL, g.GRAPHITE, p, (.842, 1.049, .331), cut=.12, bevel=.059)
            g.box(g.HULL, g.accent, g.along(p, g.X, s*.404), (.176, .844, .26))


def _mill(g, s):
    """Magnetic separators, clamped vent hoses and two removable ore caps."""
    for x in (14.925, 19.959):
        # Use the actual canister axis and a tapered coupling under the
        # stamped cap. A bayonet spider spans the recessed quick-connect.
        p = (s*x, 3.142, 26.716)
        g.tube(g.METAL, g.STEEL, p, g.along(p, g.Z, .163), .883, .816, 16, seated=True)
        g.tube(g.CARBON, g.BLACK, g.along(p, g.Z, .159),
               g.along(p, g.Z, .192), .708, count=16, seated=True)
        g.tube(g.HULL, g.shade, g.along(p, g.Z, .186),
               g.along(p, g.Z, .278), .514, .417, 12, seated=True)
        g.tube(g.METAL, g.COPPER, g.along(p, g.Z, .271),
               g.along(p, g.Z, .341), .317, count=6, seated=True)
        for k in range(6):
            axis = (cos(tau*k/6), sin(tau*k/6), 0)
            a = g.along(g.along(p, g.Z, .295), axis, .251)
            b = g.along(g.along(p, g.Z, .041), axis, .938)
            g.girder(g.METAL, g.GRAPHITE, a, b, .181, .151)
            g.tube(g.METAL, g.NICKEL, b, g.along(b, g.Z, .133), .092, count=6, seated=True)
        for k in (-1, 1):
            a = (s*x+k*.211, 5.702, 13.712)
            b = (s*x+k*.211, 5.702, 24.613)
            _line(g, a, b, .154, g.STEEL if k == 1 else "b08569", (.108, .723))
            for p, d in ((a, -1), (b, 1)):
                g.tube(g.METAL, g.GRAPHITE, p, g.add(p, (0, -.994, .941*d)),
                       .177, .197, 9)
        for z in (13.816, 19.212, 24.552):
            g.box(g.HULL, g.shade, (s*x, 5.647, z), (1.178, .568, .399), cut=.31, bevel=.076)
            g.box(g.HULL, g.accent, (s*x, 5.942, z), (.857, .088, .216))
    # Sensor cassette connected to the visible ends of all three crossbars.
    outer = g.mul(g.X, s)
    axes = (g.Z, outer, g.Y)
    for z in (13.816, 19.212, 24.552):
        p = (s*22.481, 4.914, z)
        g.box(g.METAL, g.DARK, p, (.923, 1.077, 1.641), axes, .39, .096)
        g.tube(g.METAL, g.STEEL, p, g.along(p, outer, .674), .409, .388, 12)
        g.tube(g.METAL, g.GRAPHITE, g.along(p, outer, .641), g.along(p, outer, .771),
               .269, count=10, seated=True)
        g.girder(g.HULL, g.shade, p, (s*21.618, 2.226, z-.844), .634, .49)
    for h in (4.691, 5.088):
        _line(g, (s*22.454, h, 13.842), (s*22.454, h, 24.557), .117,
              g.NICKEL if h > 5 else g.COPPER, (.119, .414, .616, .854))



def _bezel(g, lens, n, r):
    """Fastened lens ring. Leave the last 30 mm for the switchable glass."""
    q = lambda d: g.along(lens, n, d)
    g.tube(g.METAL, g.DARK, q(-.259), q(-.102), r*1.51, r*1.46, 16)
    g.tube(g.METAL, g.STEEL, q(-.112), q(-.054), r*1.42, r*1.35, 16)
    g.tube(g.CARBON, g.BLACK, q(-.061), q(-.03), r*1.11, r*1.07, 16)
    u = g.unit(g.cross(n, g.Z if n == g.NEG_Y else g.Y))
    v = g.cross(n, u)
    for j in range(4):
        a = tau*(j+.5)/4
        ray = g.add(g.mul(u, cos(a)), g.mul(v, sin(a)))
        b = g.along(q(-.056), ray, r*1.204)
        g.tube(g.METAL, g.GRAPHITE, b, g.along(b, n, .022), .078*r, count=6, seated=True)


def _lamp_pods(g, i):
    """Working lights are spawned by the game. Only model the fixed housings.

    The bow lights sit in the blunt end of the optical rail. Extend the
    landing-light trunnions from the belly spines clear of the undercarriage.
    Keep the navigation lanterns on the outermost chines of all four hulls.
    """
    g.box(g.METAL, g.GRAPHITE, (0, 7.546, 7.81), (1.332, .215, .696),
          cut=.62, bevel=.066)
    g.tube(g.METAL, g.STEEL, (0, 7.635, 7.81), (0, 7.72, 7.81), .305, .232, 14)
    for s in (-1, 1):
        g.hull(g.HULL, [g.shade, g.skin, g.shade], [
            (-38.777, s*4.33, .551, -1.829, -.831),
            (-38.408, s*4.33, .656, -1.963, -.697),
            (-37.651, s*4.443, .613, -2.036, -.593),
            (-36.712, s*4.673, .399, -1.859, -.767),
        ], .54)
        _bezel(g, (s*4.33, -1.33, -38.96), g.NEG_Z, .305)
        g.box(g.HULL, g.shade, (s*5.24, -6.420, -16.9), (1.277, .583, 1.776),
              (g.X, g.NEG_Y, g.Z), .391, .068)
        _bezel(g, (s*5.24, -6.94, -16.9), g.NEG_Y, .34)
        for side in (-1, 1):
            a = (s*5.24+side*.552, -6.516, -16.9)
            g.box(g.METAL, g.STEEL, a, (.126, .569, 1.516),
                  (g.X, g.NEG_Y, g.Z), .67, .039)
            g.tube(g.METAL, g.GRAPHITE, a, g.along(a, g.X, side*.125), .224, count=10)
        n = g.mul(g.X, s)
        z = (25.22, 20., 22.95, 19.39)[i]  # lighting.rs::wing_z
        # The roots overlap a spar or the container frame, not the void
        # behind the long side recesses of the two swept fighters.
        base = (21.34, 22.63, 20.89, 21.88)[i]
        g.hull(g.HULL, [g.shade, g.skin, g.light, g.shade], [
            (z-1.587, s*base, .284, .184, .619),
            (z-.58, s*(base+23.47)/2, (23.47-base)/2+.22, -.021, .789),
            (z+.276, s*(base+23.51)/2, (23.51-base)/2+.22, -.089, .866),
            (z+.667, s*(base+23.18)/2, (23.18-base)/2+.14, .063, .701),
            (z+1.082, s*(base-.21), .289, .173, .562),
        ], .42)
        g.box(g.METAL, g.GRAPHITE, (s*23.647, .39, z), (1.115, .426, .67),
              (g.Z, n, g.Y), .514, .061)
        _bezel(g, (s*24.04, .39, z), n, .178)
        for k in (-1, 1):
            g.girder(g.METAL, g.STEEL, (s*23.564, .39, z+.518*k),
                     (s*23.914, .39, z+.337*k), .102, .291)


def _transom(g, i):
    """Heat shield around the inset service lock and fleet registration."""
    # Fore-and-aft stacked trapezoids keep the exit shutters visually
    # distinct from the thrust-vectoring machinery to either side.
    def sheet(mat, color, z, outline, depth, bevel=.03):
        g.plate(mat, color, [(x, y, z) for x, y in outline], g.Z, depth, bevel)

    def mask(mat, color, z, top, bottom, a, b, depth, bevel):
        sheet(mat, color, z,
              [(-a+.51, top), (a-.51, top), (a, top-.43),
               (b, bottom+.68), (b-.79, bottom), (.79-b, bottom),
               (-b, bottom+.68), (-a, top-.43)], depth, bevel)

    mask(g.HULL, g.GRAPHITE, 36.379, 2.436, -3.508, 3.689, 4.418, .637, .147)
    mask(g.METAL, g.STEEL, 36.982, 2.173, -3.232, 3.522, 4.12, .178, .078)
    mask(g.HULL, g.DARK, 37.118, 2.059, -3.117, 3.451, 3.997, .157, .076)
    mask(g.CARBON, g.BLACK, 37.211, 1.715, -2.83, 3.164, 3.713, .099, .043)
    # The sign sits clear of the angled jambs. The atlas carries the same
    # registration and service insignia as the port access cover.
    frame = (g.X, g.Z, g.Y)
    g.box(g.HULL, g.GRAPHITE, (0, -.317, 37.351), (5.696, .184, 1.788),
          frame, .214, .075)
    g.sticker((0, -.317, 37.458), g.X, g.NEG_Y, 5.434, 1.434, 4+i, g.Z)

    for side in (-1, 1):
        def lip(mat, color, z, section, d, bevel=.025):
            sheet(mat, color, z, [(x*side, y) for x, y in section], d, bevel)

        # Two recessed locking dogs at the sides of the identification plate.
        q = (side*3.032, -.318, 37.292)
        g.box(g.METAL, "525b67", q, (.429,.137,1.484), frame, .39, .042)
        for offset in (-.438,.438):
            pivot = g.along(q,g.Y,offset)
            g.tube(g.METAL, _GILT, pivot,g.along(pivot,g.Z,.126), .129,count=8, seated=True)
            g.tube(g.METAL, g.DARK, pivot,g.along(pivot,g.Z,.139), .079,count=6, seated=True)
        # Narrow light blade with a dropped return into each corner.
        lip(g.HULL, g.light, 37.247, [
            (.041, 2.249), (2.907, 2.249), (2.781, 1.866), (.041, 1.866)], .232, .072)
        lip(g.HULL, g.light, 37.247, [
            (2.938, 2.249), (3.552, 1.762), (3.473, 1.378), (2.812, 1.866)], .232, .058)
        lip(g.LAMP, _COLD, 37.293, [
            (.034, 1.659), (2.821, 1.659), (2.753, 1.472), (.034, 1.472)], .134)
        lip(g.LAMP, _COLD, 37.261, [
            (2.821, 1.659), (3.382, 1.219), (3.382, .981), (2.753, 1.472)], .166)
        lip(g.METAL, _GILT, 37.296,
            [(.04, 1.04), (2.68, 1.04), (2.57, .93), (.04, .93)], .079)
        # Diagonal side frames and a stepped lower knife edge.
        lip(g.HULL, g.light, 37.125, [
            (3.275, .836), (3.602, 1.152), (4.207, -2.411), (3.628, -2.206)], .286, .079)
        lip(g.HULL, g.light, 37.061, [
            (4.203, -2.451), (3.34, -3.286), (2.831, -3.218), (3.623, -2.246)], .319, .064)
        lip(g.HULL, g.shade, 37.203, [
            (.031, -2.631), (3.195, -2.631), (2.693, -3.194), (.031, -3.194)],
            .263, .077)
        # Vent blades sit back in shadow under the inspection shutter.
        for j in range(3):
            y = -1.653-j*.318
            a = (side*.147, y, 37.354)
            b = (side*(3.198+j*.057), y, 37.354)
            g.girder(g.METAL, g.GRAPHITE, a, b, .159, .121)
        for x in (1.316, 2.664):
            g.girder(g.METAL, g.STEEL, (side*x, -1.489, 37.417),
                     (side*(x+.161), -2.51, 37.417), .079, .147)
    # A single vermilion lock tab, on the same side as the dorsal sash.
    sheet(g.HULL, g.accent, 37.451,
          [(.73, -2.645), (1.804, -2.645), (1.608, -3.174), (.534, -3.174)], .043, .012)


def _coupler(g, s):
    """Recessed service trench between the main drives and pressure lock."""
    frame = g.X, g.Z, g.Y
    def at(x, y, d):
        return s*(5.281+x), y, 35.743+d

    # Dark moat, cast shield on the hot side, a thinner removable lip
    # towards the lock. Both still bolt to the original stern bulkhead.
    g.box(g.HULL, g.shade, at(0, -.52, .079), (1.512, .46, 4.263), frame, .53, .121)
    g.box(g.CARBON, g.BLACK, at(0, -.52, .287), (1.371, .142, 3.981), frame, .51)
    for x, w, col in [(.571, .284, g.skin), (-.613, .165, g.GRAPHITE)]:
        g.box(g.HULL, col, at(x, -.491, .437), (w, .44, 3.484), frame, .89, .079)
    for y in (1.342, -2.362):
        g.box(g.HULL, g.light, at(0, y, .416), (1.39, .357, .434), frame, .456, .063)
    # A pair of coolant risers on the return side, the other bay
    # contains the control harness behind sloping protection vanes.
    if s < 0:
        for x, r, col in [(-.271, .139, g.STEEL), (.156, .107, _GILT)]:
            _line(g, at(x, 1.22, .469), at(x, -2.25, .469), r, col, (.174, .526, .927))
    else:
        for j in range(7):
            y = 1.-.465*j
            g.girder(g.METAL, g.GRAPHITE, at(-.565, y, .441),
                     at(.48, y-.186, .441), .302, .183)
    # Two widely separated index marks help read yaw at a distance.
    g.box(g.LAMP, g.ICE, at(0, 1.342, .604), (.904, .054, .121), frame, .4)


def decorate(i: int, g=None):
    """Append fixed machinery after vehicle(), before clearance carving."""
    if g is None:
        g = sys.modules.get("voyage_ships", sys.modules["__main__"])
    before = sum(len(batch.faces) for batch in g.batches)
    _spine(g, i)
    _lamp_pods(g, i)
    if i != 2:
        _transom(g, i)
    for s in (-1, 1):
        _coupler(g, s)
        _service_hatches(g, s)
        if s > 0:  # Port has an observation bay in place of the hangar.
            _capture_rail(g, i, s)
        if i == 1:
            _freight(g, s)
        elif i == 3:
            _mill(g, s)
        else:
            _shutters(g, i, s)
    added = (sum(len(batch.faces) for batch in g.batches) - before) // 3
    assert 0 < added <= 40_000, added
