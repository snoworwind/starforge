"""Variable-area planar drives for the Sol expedition fleet.

Local U/V are in mount radii, Z in ship metres. All four frames share the
same exhaust plane. The chase camera looks straight down the nozzle, so
the dark throat and the articulated jaws need to read even with power off.
"""

from itertools import pairwise

EXIT = 38.94
GUNMETAL = "404955"
TITANIUM = "838e98"
OXIDE = "765747"
BRASS = "b98052"
RED = "813932"


def _ring(p, z, width, height, cut):
    # A clipped trapezoid with a shorter lower sill. Keep broad, straight
    # edges at the corners instead of rounding the throat with a fillet.
    b = width - .19 * height
    return [
        p(x, y, z)
        for x, y in (
            (-b + cut, -height), (b - cut, -height),
            (b, -height + cut), (width, height - .55 * cut),
            (width - .66 * cut, height), (-width + .66 * cut, height),
            (-width, height - .55 * cut), (-b, -height + cut),
        )
    ]


def _skin(g, a, b, mat, colour, inward=False):
    centre = g.mix(g.mean(a), g.mean(b), .5)
    for i in range(len(a)):
        j = (i + 1) % len(a)
        face = [a[i], a[j], b[j], b[i]]
        direction = g.sub(g.mean(face), centre)
        if a[0][2] == b[0][2]:
            direction = g.Z
        elif inward:
            direction = g.flip(direction)
        g.face(mat, colour, face, direction)


def _chamber(g, p):
    # The forward half mates to drive_block at the existing cross section.
    # The outer casing necks in; a separate refractory liner then flares out
    # to meet the lip. Dark rings make the recessed depth legible in sunlight.
    stations = (
        # z, half-width, half-height, corner, finish of preceding interval
        (30.42, 1.295, 1.285, .532, g.METAL, g.DARK),
        (31.77, 1.265, 1.191, .481, g.METAL, GUNMETAL),
        (32.04, 1.275, 1.178, .456, g.METAL, TITANIUM),
        (32.18, 1.267, 1.158, .452, g.METAL, OXIDE),
        (32.34, 1.237, 1.126, .445, g.METAL, g.BLACK),
        (33.45, 1.194, .979, .417, g.CARBON, g.DARK),
        (35.73, 1.114, .724, .351, g.METAL, GUNMETAL),
        (36.36, 1.097, .609, .266, g.METAL, g.BLACK),
        (36.78, 1.126, .553, .257, g.METAL, OXIDE),
        (37.91, 1.181, .512, .248, g.METAL, GUNMETAL),
        (38.72, 1.210, .498, .236, g.METAL, g.DARK),
        (38.81, 1.194, .479, .231, g.METAL, TITANIUM),
        (38.84, 1.182, .463, .220, g.METAL, GUNMETAL),
        (38.84, 1.107, .374, .193, g.METAL, g.DARK),
        (38.79, 1.092, .358, .188, g.METAL, "856e5a"),
        (38.75, 1.088, .352, .186, g.METAL, "242c39"),
        (37.51,  .983, .297, .157, g.CARBON, "0a101c"),
        (37.29,  .966, .284, .145, g.METAL, "2d4057"),
        (37.21,  .952, .264, .129, g.CARBON, g.BLACK),
    )
    ring = _ring(p, *stations[0][:4])
    g.face(g.METAL, g.DARK, ring, g.NEG_Z)
    for z, w, h, cut, mat, tint in stations[1:]:
        end = _ring(p, z, w, h, cut)
        _skin(g, ring, end, mat, tint, z < ring[0][2])
        ring = end
    g.face(g.CARBON, "05090e", ring, g.Z)


def _injectors(g, p, r):
    """A single white-hot slit behind dark, separately cooled vanes."""
    # Recessed injector tile, blue light falling off into the black liner.
    # Colours on the strip are linear vertex values, not sRGB swatches.
    profile = (
        (-1., (1, 4, 9)), (-.55, (1, 13, 39)), (-.31, (6, 49, 103)),
        (-.13, (33, 114, 178)), (0., (164, 213, 234)),
        (.13, (33, 114, 178)), (.31, (6, 49, 103)), (.55, (1, 13, 39)),
        (1., (1, 4, 9)),
    )
    ends = ((-.917, .27), (-.825, .74), (-.628, .95), (0., 1.),
            (.628, .95), (.825, .74), (.917, .27))

    def pixel(end, band):
        u, gain = end
        v, colour = band
        point = p(u, v * (.091 + .081 * gain), 37.245)
        return point, (*[round(c * gain) for c in colour], 255)

    for a, b in pairwise(ends):
        for c, d in pairwise(profile):
            pts, tint = zip(pixel(a, c), pixel(b, c), pixel(b, d), pixel(a, d))
            g.face(g.LAMP, list(tint), pts, g.Z)

    for side in (-1, 1):
        # Paired combs stand proud of the liner. The narrow end faces
        # pick up blue spill without a second frame of luminous trim.
        for i in range(-7, 8):
            u = i * .116
            h = .096 + .003 * abs(i)
            foot = p(u * 1.012, side * .223, 37.457)
            tip = p(u, side * h, 37.314)
            g.girder(g.METAL, "2a3542", foot, tip, .062 * r, .087)
            g.girder(g.LAMP, "275687", p(u - .022, side*h, 37.371),
                     p(u + .022, side*h, 37.371), .022)
        # Louvres open toward the jet. The stepped, hot inner edges are
        # visible from behind, the black gaps from an oblique direction.
        normal = g.unit((0, -side, .46))
        for j in range(4):
            z = 37.52 + j * .302
            low = .197 + j * .029
            w = .818 + j * .033
            panel = [p(x*w, side*v, z+dz) for x, v, dz in (
                (-1., low+.115, 0.), (1., low+.115, 0.),
                (.958, low, .208), (-.958, low, .208))]
            g.plate(g.METAL, ("233249", "203042", "1e2531", "191e26")[j],
                    panel, normal, .059, .021)
            for k in (-1, 1):
                g.girder(g.METAL, "425367", p(.034*k, side*low, z+.215),
                         p(.872*k*w, side*low, z+.215), .028, .036)


def _jaws(g, p, r):
    """Pitch-vectoring flaps and their telescoping actuators."""
    for sign in (-1, 1):
        # Each jaw is a row of independently replaceable shingled plates.
        # The tilted return is visible from the aft camera as a bevel.
        n = g.unit((0., sign, .106*r))
        for i in range(-5, 6):
            u = i*.173
            end = 38.828 - .037*abs(i) + (.041 if i % 2 else 0.)
            plate = [
                p(u + x, sign*y, z) for x, y, z in (
                    (-.077, .686, 35.31), (.077, .686, 35.31),
                    (.084, .545, end-.172), (.068, .502, end),
                    (-.084, .502, end))
            ]
            tone = (GUNMETAL, "555f68", "343a43")[abs(i) % 3]
            g.plate(g.METAL, tone, plate, n, .076*r, .048)
            g.girder(g.METAL, "222c37", p(u, .676*sign, 36.348),
                     p(u, .607*sign, end-.128), .044*r, .032*r)
            # Burnished lips separated by black refractory gaps.
            rim = [p(u+x, sign*y, z) for x, y, z in (
                (-.081, .468, 38.831), (.081, .468, 38.831),
                (.069, .387, 38.831), (-.069, .387, 38.831))]
            g.plate(g.METAL, "493f3b" if i % 3 else "6f6257", rim, g.Z, .104, .022)
        for k in (-1, 1):
            u = k*.512
            # Open channels between ceramic fairings expose the push rods.
            a = p(u, sign*1.112, 34.42)
            b = p(u, sign*.679, 38.072)
            g.girder(g.CARBON, g.BLACK, g.along(a, n, -.19),
                     g.along(b, n, -.152), .219*r, .188)
            for point in (a, b):
                g.tube(g.METAL, GUNMETAL, g.along(point, g.X, -.122*r),
                       g.along(point, g.X, .122*r), .073*r, count=10)
                g.tube(g.METAL, TITANIUM, g.along(point, g.X, -.126*r),
                       g.along(point, g.X, .126*r), .043*r, count=8)
            g.tube(g.METAL, GUNMETAL, a, g.mix(a, b, .641), .067*r, count=10)
            g.tube(g.METAL, TITANIUM, g.mix(a, b, .612), b, .038*r, count=9)
            for t in (.169, .578):
                g.tube(g.METAL, BRASS, g.mix(a, b, t), g.mix(a, b, t+.067),
                       .072*r, count=9)
            for d in (-1, 1):
                offset = g.mul(g.X, d*.091*r)
                g.tube(g.METAL, OXIDE if d == 1 else g.STEEL,
                       g.add(a, offset), g.add(b, offset), .018*r, count=7)


def _fairings(g, p, r):
    """Long ceramic cheeks over a continuous armoured heat exchanger."""
    for sign in (-1, 1):
        n = g.unit((0, sign, .128*r))

        def deck(u, z):
            return p(u, sign*(1.235 - .128*(z-32.)), z)

        # One long central keystone; leave the steel actuator races visible.
        base = [deck(x,z) for x,z in (
            (-.319, 31.68), (.319, 31.68), (.371, 32.94),
            (.336, 36.76), (.217, 37.32), (-.217, 37.32),
            (-.336, 36.76), (-.371, 32.94))]
        g.plate(g.CARBON, g.BLACK, base, n, .062*r, .043)
        cap = [g.along(g.mix(q, g.mean(base), .027), n, .057*r) for q in base]
        g.plate(g.HULL, g.shade, cap, n, .084*r, .074)
        # Slotted bars bridge the central radiator, with a replaceable
        # bronze header at the rear. Slots pitch with the armour.
        dark = [g.along(deck(x,z), n, .139*r)
                for x,z in ((-.239,32.83), (.239,32.83), (.238,36.19), (-.238,36.19))]
        g.plate(g.CARBON, g.BLACK, dark, n, .071, .017)
        for j in range(10):
            z = 33.02 + j*.316
            a, b = [g.along(deck(u,z), n, .142*r+.064) for u in (-.212, .212)]
            g.girder(g.METAL, BRASS if j == 9 else "525e67", a, b, .153, .099)
        # A stamped keep-clear strip sits on the short flat behind the
        # slats; orient the lettering from the aft maintenance platform.
        right = g.mul(g.X, sign)
        down = g.cross(right, n)
        g.sticker(g.along(deck(0., 36.571), n, .144*r), right, down,
                  .414*r, .339, 14, n)
        for d in (-1, 1):
            pts = [deck(d*x,z) for x,z in (
                (.604,31.74), (.785,31.74), (1.006,33.21),
                (1.096,35.83), (.992,37.24), (.719,37.93),
                (.651,37.72), (.593,34.56))]
            g.plate(g.METAL, GUNMETAL, pts, n, .065*r, .047)
            top = [g.along(g.mix(q,g.mean(pts),.037),n,.061*r) for q in pts]
            g.plate(g.HULL, g.light, top, n, .094*r, .091)
            for z, thick, c in ((33.67,.334,RED), (34.081,.094,BRASS)):
                stripe = [g.along(deck(d*u, z+dz), n, .157*r)
                          for u,dz in ((.661,0.),(.965,.43),(.965,.43+thick),(.661,thick))]
                g.face(g.HULL, c, stripe, n)
            # Recessed access strip, scuffed on the bolted side. Keep
            # the large tile forward uninterrupted except for faded paint.
            patch = [g.along(deck(d*u, z), n, .156*r) for u,z in (
                (.688,34.88), (.918,35.04), (.936,36.37), (.808,36.966),
                (.687,36.48))]
            g.plate(g.METAL, "716b60", patch, n, .031, .011)
            gasket = g.mean(patch)
            lid = [g.along(g.mix(q,gasket,.086),n,.027) for q in patch]
            g.plate(g.HULL, "bfb49d" if d == 1 else g.skin, lid, n, .036, .014)
            for j in range(3):
                z = 35.346 + j*.165
                a, b = [g.along(deck(d*u, z), n, .156*r+.069) for u in (.743,.854)]
                g.girder(g.CARBON, g.DARK, a, b, .075, .032)
            for z in (32.31, 36.62):
                a = g.along(deck(d*.748, z), n, .152*r)
                g.tube(g.METAL, g.DARK, a, g.along(a,n,.03), .082, count=8)
                g.tube(g.METAL, TITANIUM, a, g.along(a,n,.047), .043, count=6)


def _radiators(g, s, p, r):
    for side in (-1, 1):
        normal = g.mul(g.X, s*side)

        def pad(u, v, z):
            return p(u*side, v, z)

        # A wedge of finned heat exchanger set between the two bright
        # corners. The distal pivot carries the thrust vectoring plate.
        web = [pad(1.161, v, z) for v,z in (
            (-.654,31.76), (.674,31.76), (.679,34.81),
            (.366,37.93), (-.229,37.93), (-.607,35.75))]
        g.plate(g.CARBON, g.BLACK, web, normal, .095*r, .054)
        for j in range(10):
            z = 32.02+j*.367
            blade = [pad(1.243, v, z+dz) for v,dz in (
                (-.527,0.), (-.484,.163), (.498,.569), (.571,.479), (.496,.331))]
            g.plate(g.METAL, GUNMETAL if j % 3 else "626870",
                    blade, normal, .069*r, .037)
        for sign in (-1, 1):
            n = g.unit((s*side, sign*.806, .17*r))
            pts = [pad(u, sign*v, z) for u,v,z in (
                (.694,1.190,32.27), (1.188,.659,32.27),
                (1.245,.514,35.315), (1.185,.418,37.88),
                (1.048,.695,37.19), (.811,1.024,34.28))]
            g.plate(g.HULL, g.skin, pts, n, .099*r, .089)
            # Dark backing closes the pocket beneath the removable cheek.
            inset = [g.along(q, n, -.22*r) for q in pts]
            g.plate(g.METAL, GUNMETAL, inset, n, .227*r, .062)
            g.girder(g.METAL, OXIDE, pad(1.253, sign*.607, 32.749),
                     pad(1.281, sign*.496, 35.71), .083, .099)
        leaf = [pad(1.196, v, z) for v,z in (
            (-.352,35.847), (.436,36.123), (.514,37.756),
            (.302,38.779), (-.172,38.779), (-.394,37.93))]
        g.plate(g.HULL, g.shade, leaf, normal, .103*r, .081)
        pivot = pad(1.25, .022, 36.864)
        for projection, radius, colour, sides in (
            (.081, .232, g.DARK, 16), (.093, .173, TITANIUM, 12),
            (.102, .143, GUNMETAL, 12), (.117, .083, BRASS, 8)):
            g.tube(g.METAL, colour, pivot, g.along(pivot, normal, r*projection),
                   r*radius, count=sides)
        for j in range(6):
            z = 37.633+j*.171
            g.girder(g.METAL, g.DARK, pad(1.303,-.144,z),
                     pad(1.303,.242,z+.118), .081, .087)
        # Aft-facing guard locks the side paddle to the upper and lower
        # flaps. Two discrete hot copper catches identify the service pins.
        cheek = [pad(u,v,38.775) for u,v in (
            (1.085,-.243), (1.209,-.283), (1.284,-.151),
            (1.284,.274), (1.229,.388), (1.162,.325))]
        g.plate(g.METAL, GUNMETAL, cheek, g.Z, .156, .044)
        for j in range(3):
            v = .052*j
            g.girder(g.HULL, "ab9170" if j == 2 else RED,
                     pad(1.186,v-.058,38.932), pad(1.251,v+.016,38.932), .011, .029*r)
        for v in (-.142, .22):
            a = pad(1.218,v,38.926)
            g.tube(g.METAL, BRASS, a, g.along(a,g.Z,.012), .041*r, count=6)


def _plume(g, p):
    """Compact blue core, expansion fan and two dim shock cells.

    Animated stretches are entirely behind EXIT. Low opacity at the edges
    preserves the dark jaws in the rear view even under additive blending.
    """
    for stations in (
        ((0., .919, .103, (13, 87, 219, 41)),
         (.082, .995, .138, (10, 71, 205, 23)),
         (.255, 1.023, .148, (5, 46, 162, 9)),
         (.451, 1.044, .163, (4, 36, 158, 0))),
        ((0., .841, .051, (143, 212, 248, 103)),
         (.063, .794, .057, (86, 176, 244, 79)),
         (.269, .522, .024, (38, 118, 235, 42)),
         (.402, .605, .042, (10, 83, 215, 22)),
         (.661, .297, .014, (12, 75, 193, 17)),
         (.761, .332, .021, (6, 53, 184, 9)),
         (1., .087, .007, (4, 34, 133, 0))),
    ):
        for (z0, w0, h0, c0), (z1, w1, h1, c1) in pairwise(stations):
            a = _ring(p, EXIT+z0*10.4, w0, h0, h0*.84)
            b = _ring(p, EXIT+z1*10.4, w1, h1, h1*.84)
            _skin(g, a, b, g.PLUME, [c0, c0, c1, c1])


def engine(g, s, x, y, r):
    """One planar nozzle per existing engine mount, including the booster."""
    # The transverse rake is mirrored at the spine. A lighter slope on
    # the carrier preserves the continuous row of four exhaust apertures.
    slope = (0.084, 0.037, 0.103, 0.062)[g.variant] if x else 0.

    def p(u, v, z):
        return s * (x + u*r), y + v*r, z

    def swept(u, v, z):
        return p(u, v + u*slope, z)

    _chamber(g, swept)
    _injectors(g, swept, r)
    _jaws(g, swept, r)
    _fairings(g, p, r)
    _radiators(g, s, p, r)
    _plume(g, swept)


def motor_armour(g, s):
    """Raised removable cowl over the inboard motor, faired into the deck.

    Follow the actual roof stations on each hull. All depths below refer to
    the local skin, so the lower starboard and port freighter shoulders keep
    the same silhouette and the plating runs flush into the nozzle collars.
    """
    ribs = g.dorsal_ribs(s)

    def skin(x, z):
        for fore, aft in pairwise(ribs):
            if fore[0][2] <= z <= aft[0][2]:
                t = (z - fore[0][2]) / (aft[0][2] - fore[0][2])
                section = [g.mix(a, b, t) for a, b in zip(fore, aft)]
                for a, b in pairwise(section):
                    if a[0]*s <= x <= b[0]*s:
                        return g.mix(a, b, (s*x-a[0])/(b[0]-a[0]))[1]
        raise ValueError(("Cowl outside shoulder", x, z))

    # A swept leading edge opens to a broad crown, then tapers into the
    # thrust block. The crease on the inboard side is deliberately steeper.
    # z, inner and outer silhouette, height of the removable crown
    stations = (
        (13.24, 6.59,  8.17, .085),
        (14.14, 6.28,  9.86, .356),
        (15.87, 5.79, 11.39, .786),
        (19.64, 5.62, 12.37, .989),
        (22.72, 5.72, 12.66, .998),
        (24.12, 5.97, 12.69, .996),
        (27.28, 6.51, 12.51, .958),
        (29.35, 6.94, 12.12, .823),
        (30.59, 7.54, 11.81, .536),
        (31.77, 8.57, 11.40, .134),
    )
    # Central radiator bed sits below both longitudinal coamings. The
    # bevels continue around it and meet the same high point fore and aft.
    sections = []
    for z, inner, outer, lift in stations:
        bed_depth = .255 if 22.72 <= z <= 27.28 else 0.
        profile = (
            (0., -.12), (.009, .12), (.082, .40), (.194, .875),
            (.249, .971), (.316, 1.), (.349, .979-bed_depth),
            (.654, .979-bed_depth), (.687, 1.), (.764, .956),
            (.947, .411), (.992, .178), (1., -.12),
        )
        row = []
        for t, h in profile:
            x = inner + t*(outer-inner)
            y = skin(x, z) + (h*lift if h > 0 else h)
            row.append((s*x, y, z))
        sections.append(row)

    for row, normal in ((sections[0], g.NEG_Z), (sections[-1], g.Z)):
        for a, b in pairwise(row):
            g.face(g.METAL, g.shade, [a, b, (b[0], b[1]-.39, b[2]),
                                       (a[0], a[1]-.39, a[2])], normal)

    # Split only at removable armour boundaries. Thin returns make each
    # plate discoverable by its own cast shadow, not deep painted grooves.
    for j, (a, b) in enumerate(pairwise(sections)):
        for i in range(len(a)-1):
            pts = [a[i], a[i+1], b[i+1], b[i]]
            n = g.unit(g.mul(g.cross(g.sub(pts[3], pts[0]), g.sub(pts[1], pts[0])), s))
            recessed = j in (4, 5) and i == 6
            tint = (g.shade, g.skin, g.skin, g.light, g.light, g.skin,
                    g.light, g.skin, g.light, g.skin, g.skin, g.shade)[i]
            if j in (0, 8):
                tint = g.skin
            elif j == 7 and i in (2, 3, 4, 8, 9):
                tint = g.shade
            elif j in (4, 5) and i in (5, 7):
                tint = TITANIUM
            elif i == 2 and j in (2, 3):
                tint = "96968e"
            elif j == 3 and i == 6:
                tint = "c8c2b1"
            # The casing itself is continuous even between raised panels.
            if recessed:
                g.face(g.CARBON, g.BLACK, pts, n)
            elif i in (2, 6, 9) and j not in (0, 8):
                g.face(g.HULL, g.shade, pts, n)
                inset = [g.mix(q, g.mean(pts), .024) for q in pts]
                g.plate(g.HULL, tint, inset, n, .079, .041)
            else:
                g.face(g.HULL, tint, pts, n)

    def field(column, u, z, height=0.):
        # Local coordinates on a ruled sheet between two deck stations.
        for a, b in pairwise(sections):
            if a[0][2] <= z <= b[0][2]:
                t = (z-a[0][2])/(b[0][2]-a[0][2])
                q = g.mix(g.mix(a[column], a[column+1], u),
                          g.mix(b[column], b[column+1], u), t)
                return g.along(q, g.Y, height)
        raise ValueError(("Cowl detail outside frame", z))

    # A narrow trim crosses the outer bevel to meet the wing identification
    # band. Wrap each segment over the real slope rather than a flat decal.
    for column in (8, 9, 10):
        height = .113 if column == 9 else .017
        z = 23.02 + .212*(column-8)
        for offset, width, tint in ((0., .387, g.accent), (.478, .082, BRASS)):
            pts = [field(column, u, z+offset+.212*u+v, height)
                   for u, v in ((.04, 0.), (.96, 0.), (.96, width), (.04, width))]
            g.face(g.HULL, tint, pts, g.Y)

    # Feed manifold on the short removable tile ahead of the radiator.
    # Bundle the visible pipework into one small, canted maintenance recess.
    def manifold(u, z, h):
        return field(6, u+.075*(z-21.), z, h)

    port = [manifold(u, z, .065) for u, z in (
        (.19,20.03), (.44,20.03), (.552,20.32), (.552,22.037),
        (.446,22.295), (.129,22.295), (.098,20.202))]
    g.plate(g.METAL, TITANIUM, port, g.Y, .045, .017)
    seat = [g.along(g.mix(q, g.mean(port), .099), g.Y, .042) for q in port]
    g.plate(g.CARBON, g.BLACK, seat, g.Y, .014)
    for u, c in ((.212, "897665"), (.325, "aaabad"), (.438, BRASS)):
        a, b = [manifold(u, z, .17) for z in (20.332, 22.022)]
        g.tube(g.METAL, c, a, b, .051, count=8)
        for t in (.082,.815):
            g.tube(g.METAL, GUNMETAL, g.mix(a,b,t), g.mix(a,b,t+.101), .073, count=8)
    for z in (20.338, 21.241, 22.028):
        g.girder(g.METAL, "787b7c", manifold(.144,z,.194),
                 manifold(.51,z,.194), .123, .088)

    def bed(u, z, height):
        return field(6, u, z, height)

    # Deep folded shutters: ceramic upstream edge, titanium blade and a
    # dark aft return. The slant is mirrored across the ship's centreline.
    for j in range(10):
        z = 22.881 + j*.409
        start = .042 + max(0, 2-j)*.046
        end = .958 - max(0, j-7)*.054
        folds = ((0., .016), (.132, .251), (.227, .279), (.286, .089))
        edges = [[bed(u, z+dz+.192*u, h) for u in (start, end)] for dz, h in folds]
        for k, (front, back) in enumerate(pairwise(edges)):
            tone = (GUNMETAL, "a09f95" if j != 2 else BRASS, "343940")[k]
            g.face(g.METAL, tone, [*front, *reversed(back)], g.Y)
        for k in (0, 1):
            g.face(g.METAL, g.shade, [edge[k] for edge in edges],
                   g.mul(g.X, s*(2*k-1)))
    # Slat actuators share longitudinal pivot shafts. End brackets return
    # to the surrounding metal coaming rather than floating over the fins.
    for u in (.033, .967):
        for a, b in ((22.734, 24.12), (24.12, 27.253)):
            start, end = bed(u, a, .191), bed(u, b, .191)
            g.tube(g.METAL, "8e7860", start, end, .046, count=8)
            for f in (.105, .866):
                g.tube(g.METAL, TITANIUM, g.mix(start,end,f),
                       g.mix(start,end,f+.041), .069, count=8)
        for z in (23.03, 24.11, 26.83):
            g.box(g.METAL, GUNMETAL, bed(u,z,.137), (.165,.263,.152), cut=.35, bevel=.022)
    for z, h in ((22.779, .21), (27.192, .23)):
        g.girder(g.METAL, TITANIUM, bed(.016,z,h), bed(.984,z,h), .138, .121)

    # Recessed service coupling on the forward tile. A three-lug ring,
    # thermal seal and captive crossbar hold the cover over the manifold.
    center = field(6, .47, 18.254, .063)
    axis = g.unit(g.sub(field(6,.91,18.254), field(6,.06,18.254)))
    aft = g.unit(g.sub(field(6,.47,19.46),field(6,.47,16.66)))
    normal = g.unit(g.mul(g.cross(aft, axis), s))
    aft = g.mul(g.cross(axis, normal), s)
    for lo, hi, radius, finish, tint, count in (
        (-.132, .046, .627, g.METAL, g.shade, 16),
        (.043, .081, .568, g.METAL, TITANIUM, 16),
        (.078, .085, .511, g.CARBON, g.BLACK, 20),
        (.082, .117, .433, g.METAL, "86725b", 20),
        (.114, .148, .389, g.HULL, g.skin, 12),
    ):
        g.tube(finish, tint, g.along(center,normal,lo), g.along(center,normal,hi),
               radius, count=count)
    for i in range(6):
        angle = i*g.tau/6.
        axis1 = g.add(g.mul(axis, g.cos(angle)), g.mul(aft, g.sin(angle)))
        point = g.along(center, axis1, .504)
        if i % 2 == 0:
            k = g.cross(axis1,normal)
            g.box(g.METAL, GUNMETAL, g.along(point,normal,.123),
                  (.246,.097,.179), (axis1,normal,k), cut=.57, bevel=.019)
        g.tube(g.METAL, g.STEEL, g.along(point, normal, .058),
               g.along(point, normal, .182 if i%2 == 0 else .103), .046, count=6)
    g.box(g.METAL, g.shade, g.along(center,normal,.158),
          (.486,.067,.137), (axis,normal,aft), cut=.59, bevel=.018)
    # Aft inspection hatch and its two exposed release hinges are the
    # only fittings above the hot transition to the actuator deck.
    corners = [field(6,u,z,.064) for u,z in (
        (.12,27.73), (.84,27.73), (.92,28.04), (.79,28.89), (.21,28.89), (.08,28.04))]
    normal = g.unit(g.mul(g.cross(g.sub(corners[-1],corners[0]),
                                  g.sub(corners[1],corners[0])), s))
    g.plate(g.METAL, g.shade, corners, normal, .071, .028)
    lid = [g.along(g.mix(p, g.mean(corners), .107),normal,.068) for p in corners]
    g.plate(g.HULL, "bbb4a6", lid, normal, .042, .018)
    for u in (.175, .643):
        a, b = [field(6,v,27.781,.193) for v in (u, u+.177)]
        g.tube(g.METAL, GUNMETAL, a, b, .076, count=8)
        g.tube(g.METAL, BRASS, g.mix(a,b,.36),g.mix(a,b,.66), .082, count=8)
