"""Variable-area planar drives for the Sol expedition fleet.

Local U/V are in mount radii, Z in ship metres. All four frames share the
same exhaust plane. The chase camera looks straight down the nozzle, so
the dark throat and the articulated jaws need to read even with power off.
"""

from itertools import pairwise

import numpy as np

EXIT = 38.94
INJECTOR = 37.245
JET_LENGTH = 10.4
THROAT = (37.51, .983, .297, .157)
LIP = (38.75, 1.088, .352, .186)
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
    # The main shell and nozzle rim remain in the distant squad mesh.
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
        (33.45, 1.194, .979, .417, g.HULL, g.DARK),
        (35.73, 1.114, .724, .351, g.HULL, GUNMETAL),
        (36.36, 1.097, .609, .266, g.HULL, g.BLACK),
        (36.78, 1.126, .553, .257, g.HULL, OXIDE),
        (37.91, 1.181, .512, .248, g.HULL, GUNMETAL),
        (38.72, 1.210, .498, .236, g.HULL, g.DARK),
        (38.81, 1.194, .479, .231, g.METAL, TITANIUM),
        (38.84, 1.182, .463, .220, g.METAL, GUNMETAL),
        (38.84, 1.107, .374, .193, g.HULL, g.DARK),
        (38.79, 1.092, .358, .188, g.METAL, "b08963"),
        (*LIP, g.METAL, "37465b"),
        (*THROAT, g.CARBON, "222f3e"),
        (37.29,  .966, .284, .145, g.METAL, "3b546d"),
        (37.21,  .952, .264, .129, g.HULL, g.BLACK),
    )
    ring = _ring(p, *stations[0][:4])
    g.face(g.METAL, g.DARK, ring, g.NEG_Z)
    for z, w, h, cut, mat, tint in stations[1:]:
        end = _ring(p, z, w, h, cut)
        _skin(g, ring, end, mat, tint, z < ring[0][2])
        ring = end
    g.face(g.HULL, "05090e", ring, g.Z)


def _side_liners(g, p, s):
    """Fold the two end seals into the tapered combustion chamber."""
    # Take the seat directly from the two throat stations. Interpolating
    # their angled sides keeps the seal inside the liner at either rake.
    root = _ring(p, *THROAT)
    rim = _ring(p, *LIP)
    for d, lower, upper in ((-1, 7, 6), (1, 2, 3)):
        def wall(t, v, relief):
            a = g.mix(root[lower], rim[lower], t)
            b = g.mix(root[upper], rim[upper], t)
            return g.along(g.mix(a, b, v), g.X, -s*d*relief)

        # A graphite base, machined inner shoulder and blue-hot contact
        # edge. Return the wings behind the wall; no duplicate back face.
        rings = []
        for t, depth in ((.052, -.018), (.328, .117), (.663, .178),
                         (.761, .163), (.937, -.018)):
            rings.append([wall(t, v, h) for v, h in (
                (.023, -.022), (.169, depth), (.82, depth), (.98, -.022))])
        for i, (a, b) in enumerate(pairwise(rings)):
            for k in range(3):
                pts = [a[k], a[k+1], b[k+1], b[k]]
                colour = (GUNMETAL, "3c5668", "3a6b8e", "867766")[i]
                material = g.LAMP if i == 2 and k == 1 else g.METAL
                g.face(material, colour if k == 1 else "524942", pts, g.mul(g.X, -s*d))


def _injectors(g, p, s):
    """A single white-hot slit behind dark, separately cooled vanes."""
    # Recessed injector tile, blue light falling off into the black liner.
    # Colours on the strip are linear vertex values, not sRGB swatches.
    profile = (
        (-1., (1, 4, 9)), (-.55, (1, 13, 39)), (-.31, (6, 49, 103)),
        (-.13, (33, 114, 178)), (0., (164, 213, 234)),
        (.13, (33, 114, 178)), (.31, (6, 49, 103)), (.55, (1, 13, 39)),
        (1., (1, 4, 9)),
    )
    # A lower flow rate at the cooled centre web splits the hot core
    # into two lobes. Keep the inlet on the original animation pivot.
    ends = ((-.917, .18), (-.825, .69), (-.628, .9), (-.284, 1.), (0., .63),
            (.284, 1.), (.628, .9), (.825, .69), (.917, .18))

    def pixel(end, band):
        u, gain = end
        v, colour = band
        point = p(u, v * (.091 + .081 * gain), INJECTOR)
        return point, (*[round(c * gain) for c in colour], 255)

    for a, b in pairwise(ends):
        for c, d in pairwise(profile):
            pts, tint = zip(pixel(a, c), pixel(b, c), pixel(b, d), pixel(a, d))
            g.face(g.LAMP, list(tint), pts, g.Z)

    # Comb teeth folded out of the liner intercept the blue spill. Their
    # leading and trailing edges share the same four corners at each fold.
    for side in (-1, 1):
        for i in range(-6, 7):
            u = i*.132
            edge = .119+.016*(abs(i)/6)**2
            root = [p(u+k*.036, side*.306, 37.526) for k in (-1, 1)]
            bend = [p(u+k*.031, side*(edge+.032), 37.442) for k in (-1, 1)]
            tip = [p(u+k*.023, side*edge, 37.396) for k in (-1, 1)]
            g.face(g.METAL, "2b4964", [*root, *reversed(bend)], g.Z)
            g.face(g.LAMP, "487f9e", [*bend, *reversed(tip)], g.Z)
            for k in (0, 1):
                heel = p(u+(2*k-1)*.036, side*.301, 37.278)
                g.face(g.METAL, GUNMETAL, [root[k], bend[k], tip[k], heel],
                       g.mul(g.X, (2*k-1)*s))

        # Three overlapping liner steps. A folded inner edge catches
        # reflected light inside the recess, even from far off the jet axis.
        for j in range(3):
            z = 37.54+j*.397
            low = .207+j*.04
            w = .844+j*.044
            # Stagger the chevrons in successive banks. Fold the entire
            # channel together to retain a continuous, light-tight liner.
            offset = .063 if j == 1 else -.063
            bays = ((-1., 0.), (-.58, .057), (offset, -.029),
                    (.58, .057), (1., 0.))
            folds = [[p(u*w*scale, side*(low+dh), z+dz+shift)
                      for u, shift in bays] for dz, dh, scale in (
                          (0., .103, 1.), (.25, 0., .951),
                          (.292, .01, .96), (.346, .101, 1.))]
            for k, (a, b) in enumerate(pairwise(folds)):
                # The shadowed upstream wall is carbon. Each radiused
                # metal lip transitions from cobalt temper to pale nickel.
                mat = g.CARBON if k == 0 else g.METAL
                colour = (("101b2e", "34516f"), ("567897", "b0bdc0"),
                          ("546679", "272330"))[k]
                for i in range(len(bays)-1):
                    g.face(mat, [colour[0], colour[0], colour[1], colour[1]],
                           [a[i], a[i+1], b[i+1], b[i]], g.mul(g.Y, -side))


def _trunnion(g, centre, r):
    """A sealed pivot with two shallow domed caps."""
    # The original through-bolt was inside the bearing except for its
    # two tips. Share each rim exactly with the exposed centre of the cap.
    rays = [(0., g.cos(i*g.tau/10), g.sin(i*g.tau/10)) for i in range(10)]
    body = []
    for side in (-1, 1):
        hub = g.along(centre, g.X, side*.114*r)
        rim = [g.along(hub, n, .081*r) for n in rays]
        body.append(rim)
        cap = g.along(hub, g.X, side*.009*r)
        for i in range(10):
            g.face(g.METAL, [TITANIUM, TITANIUM, g.NICKEL],
                   [rim[i-1], rim[i], cap], g.mul(g.X, side))
    for i in range(10):
        a, b = body
        g.face(g.METAL, GUNMETAL, [a[i-1], a[i], b[i], b[i-1]], rays[i],
               smooth=[rays[i-1], rays[i], rays[i], rays[i-1]])


def _jaws(g, p, r, slope, s):
    """Segmented vectoring flaps with an integral cooling channel per shoe."""
    for sign in (-1, 1):
        # A single bent plate runs from the drive casing, over the wrist,
        # and back into the throat. The centreline of each cooling slot is
        # parallel to the exhaust despite the cant of the engine.
        n = g.unit((-s*slope*sign, sign, .08*r))
        for i in range(-3, 4):
            u = i*.258
            crown = .013 * (3-abs(i))
            height = .558 + crown
            tone = ("858a8a", "515a63", "686b6c", "94897d")[abs(i)]
            folds = (
                (35.59, .716, .119), (36.49, .673, .124),
                (38.48, height+.031, .124), (38.858, height, .111),
                (38.969, .488, .097), (38.969, .401, .096),
                (38.869, .362, .085), (38.692, .349, .092),
            )
            rows = [[p(u+k*w, sign*h, z) for k in (-1, 1)] for z, h, w in folds]
            # Press a shallow stiffener into each long shoe. Leave the
            # copper shoulder bare and carry a dark heat scale to the lip.
            for j, (a, b) in enumerate(pairwise(rows)):
                if j == 1:
                    front = g.along(g.mix(g.mean(a), g.mean(b), .085), n, .029*r)
                    rear = g.along(g.mix(g.mean(a), g.mean(b), .874), n, .017*r)
                    g.face(g.METAL, TITANIUM, [*a, front], n)
                    g.face(g.METAL, OXIDE, [*b, rear], n)
                    for k in range(2):
                        t = TITANIUM if k else GUNMETAL
                        g.face(g.METAL, [t, "816149", "886958", tone],
                               [a[k], b[k], rear, front], n)
                elif j != 4:
                    tint = (GUNMETAL, tone, "473947", "9c795c", None, TITANIUM, "273043")[j]
                    g.face(g.METAL, tint, [*a, *reversed(b)], g.Z)
            # A rib transfers load into the common liner under each flap.
            for k in (0, 1):
                out = g.mul(g.X, (2*k-1)*s)
                foot = [p(u+(2*k-1)*.098, sign*h, z) for h, z in (
                    (.621, 35.59), (.568, 36.49), (.475, 38.48), (.42, 38.765))]
                for j in range(3):
                    g.face(g.METAL, "2b3038", [rows[j][k], rows[j+1][k],
                                               foot[j+1], foot[j]], out)
                for a, b in pairwise(rows[3:]):
                    g.face(g.METAL, "574d47", [foot[-1], a[k], b[k]], out)
            window = [p(u+x, sign*y, 38.923) for x,y in (
                (-.077,.463), (.077,.463), (.064,.425), (-.064,.425))]
            line = [p(u+x, sign*y, 38.907) for x,y in (
                (-.057,.449), (.057,.449), (.053,.437), (-.053,.437))]
            # Inset the luminous strip in a real socket. Join the lip,
            # carbon liner and light at shared edges, leaving no overlay.
            rim = [*rows[4], *reversed(rows[5])]
            for j in range(4):
                k = (j+1)%4
                g.face(g.METAL, "765f51", [rim[j],rim[k],window[k],window[j]],g.Z)
                g.face(g.CARBON, g.BLACK, [window[j],window[k],line[k],line[j]],g.Z)
            g.face(g.LAMP, "467494", line, g.Z)
        # Twin jacks are pivoted on trunnions. The bores and ends of the
        # polished piston rods are captive, with no buried closing discs.
        for k in (-1, 1):
            u = k*.516
            a = p(u, sign*1.112, 34.42)
            b = p(u, sign*.679, 38.072)
            g.girder(g.CARBON, g.BLACK, g.along(a, n, -.19),
                     g.along(b, n, -.152), .219*r, .188)
            for point in (a, b):
                _trunnion(g, point, r)
            g.tube(g.METAL, GUNMETAL, a, g.mix(a, b, .641), .067*r, count=10, seated=True)
            g.tube(g.METAL, TITANIUM, g.mix(a, b, .612), b, .038*r, count=9, cap=False)
            for t in (.169, .578):
                g.tube(g.METAL, BRASS, g.mix(a, b, t), g.mix(a, b, t+.067),
                       .072*r, count=9)
            for d in (-1, 1):
                offset = g.mul(g.X, d*.091*r)
                g.tube(g.METAL, OXIDE if d == 1 else g.STEEL,
                       g.add(a, offset), g.add(b, offset), .018*r, count=7, cap=False)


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
            # A raked louvre seated against the sloping carbon bed. Its
            # hidden underside can be omitted; both end returns are exposed.
            folds = [[g.along(deck(u, z+dz), n, .139*r+h) for u in (-.212, .212)]
                     for dz, h in ((-.096, .059), (-.043, .172), (.029, .182), (.112, .057))]
            lip = BRASS if j == 9 else TITANIUM
            for (a, b), colour in zip(pairwise(folds), (GUNMETAL, lip, "3b393e")):
                g.face(g.METAL, colour, [*a, *reversed(b)], n)
            for k in range(2):
                g.face(g.METAL, g.DARK, [edge[k] for edge in folds], g.mul(g.X, 2*k-1))
        # A stamped keep-clear strip sits on the short flat behind the
        # slats; orient the lettering from the aft maintenance platform.
        right = g.mul(g.X, sign)
        down = g.cross(right, n)
        g.sticker(g.along(deck(0., 36.571), n, .144*r), right, down,
                  .414*r, .339, 14, n)


def _corner(g, p, s, d, sign):
    """Continuous ceramic corner from the shoulder to the exhaust lip.

    Local section has a dark undercut against the jack, two bright rolling
    bevels and an abraded lower lip following the outside of the chamber.
    The top and side covers used to end at independent, crossing planes.
    """
    # z, inside u, outside u, crown height, lower edge
    rows = (
        (31.35, .624, 1.217, 1.301, .612),
        (32.07, .615, 1.268, 1.373, .611),
        (33.41, .621, 1.281, 1.266, .584),
        (34.26, .630, 1.314, 1.161, .544),
        (36.27, .649, 1.328, .957, .479),
        (37.77, .763, 1.314, .763, .384),
        (38.51, .906, 1.307, .629, .326),
        (38.89, .983, 1.239, .557, .304),
    )
    sections = []
    for z, a, b, h, lo in rows:
        sections.append([p(d*(a+t*(b-a)), sign*(lo+v*(h-lo)), z) for t,v in (
            (0., .473), (0., .839), (.106, .98), (.235, 1.),
            (.529, .918), (.919, .317), (1., .125), (1., 0.), (.46, -.085))])
    for i,(a,b) in enumerate(pairwise(sections)):
        centre = g.mean(a+b)
        for k, colour in enumerate((g.GRAPHITE, g.skin, g.light, g.light,
                                    g.skin, g.shade, g.DARK, GUNMETAL)):
            if i in (0, 6):
                colour = TITANIUM if k in (1, 2, 5) else g.shade
            if i == 5 and k in (3, 4):
                colour = "b7ad96"
            quad = [a[k], a[k+1], b[k+1], b[k]]
            norm = g.unit(g.sub(g.mean(quad), centre))
            if i == 2 and k in (1, 2, 3, 4):
                # Keep the two-colour band in the actual curved sheet.
                for t,v,tint in ((0.,.612,g.accent),(.612,.811,BRASS),(.811,1.,g.accent)):
                    band = [g.mix(a[k+j],b[k+j],f) for j,f in ((0,t),(1,t),(1,v),(0,v))]
                    g.face(g.HULL,tint,band,norm)
            elif k == 2 and i in (3, 4):
                # Follow the narrow rolled edge from the brass band to the
                # heat-stained lip, on both sides of each actuator race.
                g.face(g.PAINT, g.WHITE, quad, norm)
            else:
                g.face(g.HULL, colour, quad, norm)
    for sec, axis in ((sections[0], g.NEG_Z), (sections[-1], g.Z)):
        g.face(g.HULL, g.shade, sec, axis)
    # Dark nickel service cover set into the adjacent chine.
    a,b = sections[3:5]
    n = g.unit(g.mul(g.cross(g.sub(b[4], a[4]), g.sub(a[5], a[4])), s*d*sign))
    def panel(u,v):
        return g.mix(g.mix(a[4],a[5],u), g.mix(b[4],b[5],u), v)
    cover = [g.along(panel(u,v), n, -.061) for u,v in (
        (.148,.109),(.684,.109),(.843,.248),(.843,.873),(.287,.873),(.148,.729))]
    g.plate(g.METAL, GUNMETAL, cover, n, .135, .038)
    for j in range(3):
        t = .273+j*.176
        p0 = g.along(panel(.302,t), n, .078)
        p1 = g.along(panel(.704,t+.073), n, .078)
        g.girder(g.METAL, TITANIUM if j!=1 else BRASS, p0, p1, .124, .108)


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
            # Form the exposed edge and both returns from one bent sheet.
            folds = [[pad(u, v, z+t+offset) for v,offset in ((-.527,0.),(.527,.364))]
                     for t,u in ((0.,1.239),(.072,1.312),(.156,1.312),(.204,1.239))]
            for (a,b),tint in zip(pairwise(folds), (g.DARK, TITANIUM if j%3==0 else GUNMETAL, g.GRAPHITE)):
                g.face(g.METAL,tint,[*a,*reversed(b)],normal)
            for index in (0,1):
                g.face(g.METAL,g.GRAPHITE,[edge[index] for edge in folds],g.mul(g.Y,2*index-1))
        leaf = [pad(1.196, v, z) for v,z in (
            (-.352,35.847), (.436,36.123), (.514,37.756),
            (.302,38.779), (-.172,38.779), (-.394,37.93))]
        g.plate(g.HULL, g.shade, leaf, normal, .103*r, .081)
        pivot = pad(1.25, .022, 36.864)
        # Turn the whole bearing as one open-backed profile. The flat
        # annuli now meet the cylinder walls without overlapping end discs.
        def circle(offset, radius):
            centre = g.along(pivot,normal,offset*r)
            return [g.add(centre,(0.,r*radius*g.cos(i*g.tau/12),r*radius*g.sin(i*g.tau/12)))
                    for i in range(12)]
        front = circle(.039,.231)
        for offset, radius, tint in (
                (.076,.231,g.DARK),(.09,.196,TITANIUM),(.09,.157,TITANIUM),
                (.097,.132,GUNMETAL),(.097,.092,g.DARK),(.114,.074,BRASS)):
            back = circle(offset,radius)
            for j in range(12):
                quad = [front[j-1],front[j],back[j],back[j-1]]
                g.face(g.METAL,tint,quad,g.sub(g.mean(quad),pivot))
            front = back
        g.face(g.METAL, g.DARK, front, normal)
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
            g.tube(g.METAL, BRASS, a, g.along(a,g.Z,.012), .041*r, count=6, seated=True)


def _plume(g, p):
    """Compact blue core, expansion fan and two dim shock cells.

    A recessed feed connects each aperture to its injector even from
    oblique angles. The mesh stretches about INJECTOR in ships.rs.
    """
    feed = (INJECTOR-EXIT) / JET_LENGTH
    for stations in (
        ((feed, .817, .073, (10, 74, 203, 21)),
         (0., .919, .103, (13, 87, 219, 41)),
         (.082, 1.015, .153, (10, 71, 205, 23)),
         (.255, 1.089, .184, (5, 46, 162, 9)),
         (.451, 1.137, .206, (4, 36, 158, 0))),
        ((feed, .793, .024, (171, 223, 249, 85)),
         (0., .841, .051, (143, 212, 248, 103)),
         (.063, .794, .057, (86, 176, 244, 79)),
         (.269, .522, .024, (38, 118, 235, 42)),
         (.402, .605, .042, (10, 83, 215, 22)),
         (.661, .297, .014, (12, 75, 193, 17)),
         (.761, .332, .021, (6, 53, 184, 9)),
         (1., .087, .007, (4, 34, 133, 0))),
    ):
        for (z0, w0, h0, c0), (z1, w1, h1, c1) in pairwise(stations):
            a = _ring(p, EXIT+z0*JET_LENGTH, w0, h0, h0*.84)
            b = _ring(p, EXIT+z1*JET_LENGTH, w1, h1, h1*.84)
            _skin(g, a, b, g.PLUME, [c0, c0, c1, c1])

    # Five filaments taper toward the first shock cell. Fade the sides
    # per vertex so the filaments merge into the fan at a distance.
    for i in range(-2, 3):
        end = 3.53 - .51*abs(i)
        for offset in (-1, 1):
            tail = (29, 118, 212, 0)
            core = (131, 214, 251, 101)
            strip = [p(u*i + dx*offset, .017, z) for u, dx, z in (
                (.327, 0., INJECTOR), (.327, .061, INJECTOR),
                (.168, .012, EXIT+end), (.168, 0., EXIT+end))]
            g.face(g.PLUME, [core, tail, tail, tail], strip, g.Y)


def engine(g, s, x, y, r):
    """One planar nozzle per existing engine mount, including the booster."""
    # The transverse rake is mirrored at the spine. A lighter slope on
    # the carrier preserves the continuous row of four exhaust apertures.
    slope = (0.084, 0.037, 0.103, 0.062)[g.variant] if x else 0.

    def p(u, v, z):
        return s * (x + u*r), y + v*r, z

    def swept(u, v, z):
        return p(u, v + u*slope, z)

    first = {m: len(g.batches[m].faces) for m in (g.HULL, g.METAL, g.CARBON, g.LAMP)}
    _chamber(g, swept)
    _side_liners(g, swept, s)
    _injectors(g, swept, s)
    _jaws(g, swept, r, slope, s)
    _fairings(g, p, r)
    for d in (-1, 1):
        for sign in (-1, 1):
            _corner(g, swept, s, d, sign)
    _radiators(g, s, swept, r)
    _plume(g, swept)

    # The new seals must not mask the recessed injector at idle. Test
    # a conservative clear rectangle in the unswept mount frame against
    # every opaque or luminous triangle aft of the injector. Ignore the
    # exhaust itself: it intentionally passes through this aperture.
    for mat, start in first.items():
        batch = g.batches[mat]
        faces = np.asarray(batch.faces[start:]).reshape(-1, 3)
        unique, remap = np.unique(faces.ravel(), return_inverse=True)
        vertices = np.array([batch.verts[i][0] for i in unique])
        u = (s*vertices[:, 0]-x)/r
        v = (vertices[:, 1]-y)/r-u*slope
        tri = np.stack([u, v, vertices[:, 2]], 1)[remap].reshape(-1, 3, 3)
        lo, hi = tri.min(1), tri.max(1)
        blocked = (hi[:, 2] > INJECTOR) & (lo[:, 0] < .775) & (hi[:, 0] > -.775)
        blocked &= (lo[:, 1] < .105) & (hi[:, 1] > -.105)
        assert not blocked.any(), ("Nozzle obstruction", mat, tri[blocked][:2])


def _dorsal_radiator(g, s, skin):
    """A pair of canted heat rejection blades, rooted in the saddle.

    Coordinate u is measured across the keel. The flat sides lean away
    from the registration plate, leaving it visible from the chase rig.
    All heights refer to ship space so the root can follow each deck.
    """
    # z, crest elevation. The courier folds aft, the freight hauler has
    # a low load-bearing extraction beam, the booster has a narrow high
    # peak, and the mining ship's larger heat exchanger sits further fore.
    cant, stations = (
        (.37, ((15.82, 7.53), (19.97, 8.21), (24.26, 10.26),
               (27.16, 11.35), (29.62, 11.18), (30.24, 8.26), (30.96, 7.48))),
        (.10, ((15.82, 7.53), (17.39, 8.66), (19.22, 9.34),
               (23.16, 9.34), (26.91, 9.34), (28.88, 8.53), (29.82, 7.48))),
        (.49, ((17.26, 7.53), (20.74, 8.17), (24.82, 9.14),
               (29.21, 11.64), (30.67, 11.64), (31.12, 8.44), (31.62, 7.48))),
        (.16, ((14.41, 7.53), (16.29, 8.79), (17.94, 10.16),
               (21.91, 10.16), (25.65, 9.51), (28.06, 8.92), (29.88, 7.48))),
    )[g.variant]
    normal = g.unit((s, -cant, 0.))

    def point(u, y, z):
        return (s*(4.73 + u + cant*(y-7.12)), y, z)

    def side(d, y, z, offset=0.):
        return g.along(point(d*.422, y, z), normal, d*offset)

    # One continuous structural skin. At range all the primary facets
    # remain in HULL. The attachment skirt terminates inside the deck.
    rows = []
    for z, y in stations:
        row = []
        for d in (-1, 1):
            x = 4.73+d*.722
            row.append([(s*x, skin(x, z)-.123, z), point(d*.683, 7.011, z),
                        point(d*.422, 7.214, z), side(d, y-.18, z),
                        point(d*.307, y, z)])
        rows.append(row)
    for j, (a, b) in enumerate(pairwise(rows)):
        (z0, h0), (z1, h1) = stations[j:j+2]
        n = g.unit((0., z1-z0, h0-h1))
        for k, d in enumerate((-1, 1)):
            out = g.mul(normal, d)
            for m, tint in enumerate((g.shade, g.skin, g.DARK, g.light)):
                g.face(g.HULL, tint, [a[k][m], a[k][m+1], b[k][m+1], b[k][m]], out)
            # Individually removable armour caps. Leave a recessed bank
            # between them for the dark, open cooling fins.
            if j not in (2, 3):
                outline = [(z0, 7.214), (z1, 7.214), (z1, h1-.18), (z0, h0-.18)]
                face = [side(d, y, z) for z, y in outline]
                centre = g.mean(face)
                tone = g.shade if j == 4 else g.light if j == 1 else g.skin
                g.plate(g.HULL, tone, [g.mix(p, centre, .045) for p in face], out, .092, .054)
        top = [a[0][-1], a[1][-1], b[1][-1], b[0][-1]]
        g.face(g.HULL, g.GRAPHITE, top, n)
        inset = [g.mix(q, g.mean(top), .039) for q in top]
        g.plate(g.HULL, g.accent if j == 3 else g.light, inset, n, .088, .041)
        if j in (2, 3):
            # Each blade locks into a graphite header and a copper return
            # rail. Turned-over trailing edges catch backlight. Skip the
            # hidden bottom of every folded section.
            count = round((z1-z0) * (2.7 if g.variant == 3 else 2.))
            for d in (-1, 1):
                for i in range(count):
                    # The hot supply and cooler return touch the two
                    # headers. A recessed back fold avoids see-through fins
                    # from aft. Leave space for the transverse divider.
                    pitch = (z1-z0-.204)/count
                    z = z0+.102+i*pitch
                    height = .19 if g.variant == 3 else .167
                    fold = []
                    for phase, offset in ((0., 0.), (.37, height), (.56, height), (.86, 0.)):
                        u = z + phase*pitch
                        h = h0 + (h1-h0)*(u-z0)/(z1-z0) - .271
                        fold.append([side(d, y, u, offset) for y in (7.311, h)])
                    core = "b27c50" if g.variant == 3 else "566674"
                    for (a, b), colours in zip(pairwise(fold), (
                            ("4e3631", core), (BRASS if i%4 == 0 else TITANIUM, g.NICKEL),
                            ("242432", "475364"))):
                        low, high = colours
                        g.face(g.METAL, [low, high, high, low], [*a, *reversed(b)],
                               g.mul(normal, d))
                for y0, y1, tint in ((7.282, 7.282, BRASS), (h0-.236, h1-.236, g.skin)):
                    g.girder(g.METAL, tint, side(d, y0, z0, .037),
                             side(d, y1, z1, .037), .137, .128)
            # Exposed longitudinal thermal break along the crown.
            for u in (-.148, .148):
                a, b = [g.along(point(u, y, z), n, .087) for y, z in ((h0, z0), (h1, z1))]
                g.girder(g.METAL, g.GRAPHITE, g.mix(a, b, .069), g.mix(a, b, .931), .108, .059)
    for row, n in ((rows[0], g.NEG_Z), (rows[-1], g.Z)):
        for a, b in pairwise(zip(*row)):
            g.face(g.HULL, g.shade, [*a, *reversed(b)], n)

    # Keep-clear placard on the removable leading cheek. Local up follows
    # the lean of the blade, with text facing outward on both sides.
    z, h = stations[1]
    dz = stations[2][0]-z
    g.sticker(side(1, (h+7.034)*.5, z+.52*dz, .101), g.mul(g.Z, -s),
              g.unit((-s*cant, -1., 0.)), min(1.65, .71*dz), .534, 14, normal)

    # A transverse reinforcing rib splits the two louvre banks. The
    # interrupted luminous marker remains visible in eclipse from aft.
    for d in (-1, 1):
        for i in (2, 3, 4):
            z, h = stations[i]
            a, b = side(d, 7.24, z, .051), side(d, h-.19, z, .051)
            g.girder(g.HULL, g.accent if i == 3 else g.skin, a, b, .185, .222)
            for t in (.161, .815):
                p = g.mix(a, b, t)
                g.tube(g.METAL, g.STEEL, g.along(p, normal, .097*d),
                       g.along(p, normal, .135*d), .067, count=6, seated=True)
    # The three spreaders wrap both flanks. Carry a raised, burnished
    # wear land over the crown, leaving the valleys open to the sky.
    for i in (2, 3, 4):
        z, h = stations[i]
        bands = [(-.482, -.238), (-.482, -.051), (-.316, .168),
                 (.316, .168), (.482, -.051), (.482, -.238)]
        front, rear = [[point(u, h+y, z+dz) for u, y in bands] for dz in (-.127, .127)]
        for k, colour in enumerate((GUNMETAL, TITANIUM, BRASS if i == 3 else g.light,
                                    TITANIUM, GUNMETAL)):
            out = g.sub(g.mix(front[k], front[k+1], .5), point(0., h-.16, z))
            g.face(g.METAL, colour, [front[k], front[k+1], rear[k+1], rear[k]], out)
        g.face(g.METAL, g.DARK, [front[0], front[-1], rear[-1], rear[0]], g.flip(g.Y))
        g.face(g.METAL, g.GRAPHITE, front, g.NEG_Z)
        g.face(g.METAL, GUNMETAL, rear, g.Z)
    z0, h0 = stations[4]
    z1, h1 = stations[5]
    back = g.unit((0., z1-z0, h0-h1))
    for lo, hi, tint in ((.11, .16, g.accent), (.22, .68, g.ICE), (.73, .81, g.ICE)):
        a = g.along(point(0., h0, z0), back, .092)
        b = g.along(point(0., h1, z1), back, .092)
        g.girder(g.LAMP if tint == g.ICE else g.HULL, tint,
                 g.mix(a, b, lo), g.mix(a, b, hi), .235, .098)

    # Bridge the tall aft end into the engine deck. A broad return duct
    # hides the square end of the keel and slopes down towards the nozzle.
    start = stations[-1][0]
    end = 33.26
    shoulder = start+.29
    axis = 4.73*s
    skirt = [
        (start-.36, axis, .866, skin(5.53, start-.36)-.206, 7.194),
        (shoulder, axis, 1.064, skin(5.73, shoulder)-.216, 7.184),
        (end, axis, .907, skin(5.57, end)-.216, 5.808),
        (end+.24, axis, .703, skin(5.38, end+.24)-.216, 5.621),
    ]
    g.hull(g.HULL, [g.shade, g.skin, g.GRAPHITE], skirt, .319)
    along = g.unit((0., 5.808-7.184, end-shoulder))
    tilt = g.cross(along, g.X)
    length = (end-shoulder)/along[2]
    axes = g.X, tilt, along
    centre = g.along((axis, 7.184, shoulder), along, length*.5)
    g.box(g.CARBON, g.BLACK, centre, (1.17, .198, length-.143), axes, .3, .052)
    for i in range(5):
        p = g.along(centre, along, (.167*length)*(i-2))
        lip = g.along(p, tilt, .132)
        g.girder(g.METAL, BRASS if i == 4 else TITANIUM,
                 g.along(lip, g.X, -.487), g.along(lip, g.X, .487), .097, .105)
    # Ports in the aft-facing end plate remain readable from astern.
    for x in (-.267, .267):
        p = (axis+x, 5.353, end+.231)
        g.tube(g.METAL, GUNMETAL, p, g.along(p, g.Z, .064), .164, .137, count=8)
        g.tube(g.LAMP, g.ICE, g.along(p, g.Z, .061), g.along(p, g.Z, .072), .083, seated=True)
    # Wing feet sit on a nickel flange with exposed clamp blocks. These
    # transfer the bending load into the two longitudinal deck frames.
    for k in (1, 2, 4):
        z = stations[k][0]
        for d in (-1, 1):
            p = (s*(4.73+d*.714), 6.853, z)
            g.box(g.HULL, g.GRAPHITE, p, (.462, .488, .637), cut=.42, bevel=.048)
            g.box(g.METAL, TITANIUM, g.along(p, g.Y, .229), (.299, .096, .436), cut=.54)
            g.tube(g.METAL, g.DARK, g.along(p, g.Y, .262),
                   g.along(p, g.Y, .334), .081, count=6, seated=True)


def _heat_shields(g, s, skin):
    """Shingled, replaceable ablative liner between the motors and keel."""
    # Tie the sloping surfaces to the actual shoulder mesh of each frame.
    # The inner lip remains clear of the return duct. The outer lip ends
    # where the inboard motor's ceramic fairing takes over.
    rows = []
    for z, a, b, h in ((29.12, 5.991, 6.841, .21), (30.67, 6.066, 7.421, .44),
                       (31.95, 6.131, 8.346, .52), (33.23, 6.025, 8.097, .35),
                       (33.96, 5.812, 7.363, .12)):
        rows.append([(s*x, skin(x, z)+offset, z)
                     for x, offset in ((a, -.18), (a+.137, h), (b-.14, h-.05), (b, -.201))])
    for i, (a, b) in enumerate(pairwise(rows)):
        for j in (0, 2):
            g.face(g.HULL, g.shade, [a[j], a[j+1], b[j+1], b[j]], g.Y)
        panel = [a[1], a[2], b[2], b[1]]
        g.face(g.HULL, g.DARK, panel, g.Y)
        centre = g.mean(panel)
        inset = [g.mix(p, centre, .062) for p in panel]
        tint = (g.skin, g.light, g.shade, g.GRAPHITE)[i]
        g.plate(g.HULL, tint, inset, g.Y, .154, .073)
        # Thin hot-side copper strip and stepped retaining clips.
        if i == 2:
            for t in (.27, .421, .572):
                p, q = [g.along(g.mix(x, y, t), g.Y, .171) for x, y in ((a[1], b[1]), (a[2], b[2]))]
                g.girder(g.METAL, BRASS, g.mix(p, q, .139), g.mix(p, q, .861), .089, .075)
    for row, normal in ((rows[0], g.NEG_Z), (rows[-1], g.Z)):
        g.face(g.HULL, g.DARK, row, normal)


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

    _dorsal_radiator(g, s, skin)
    _heat_shields(g, s, skin)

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
               radius, count=count, seated=lo > 0.)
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
