"""Outer bridge, swept bow armour and the survey vessel's coring tools.

The pilot station and pressure-window perimeter keep their original dimensions.
All parts share the fleet's existing opaque, decal and lens batches.
"""
from math import cos, sin, tau

BRONZE = "bd8750"
TITANIUM = "88949b"


def window_rails(s):
    """Shared hard points for the exterior and cabin sides of the frame."""
    sill=[(0,4.515,-22.283),(s*3.341,4.515,-22.283),(s*4.53,4.561,-21.033),
          (s*5.63,4.682,-18.861),(s*5.704,4.689,-16.902),(s*5.812,4.692,-14.833)]
    roof=[(0,7.014,-20.133),(s*2.619,7.014,-20.133),(s*3.924,6.846,-19.23),
          (s*5.074,6.723,-17.017),(s*5.41,6.691,-16.129),(s*5.756,6.693,-14.755)]
    return sill, roof


def bezel_drives(g, points, inward, heights):
    """Mount each recessed drive on its actual triangle, even on twisted rails."""
    a, b, c, d = points
    low, high = g.mix(a, d, .5), g.mix(b, c, .5)
    if g.dot(g.cross(g.sub(b, a), g.sub(c, a)), inward) < 0.:
        # face() reverses the corner order before splitting this quad.
        a, b, c, d = d, c, b, a
    for t in heights:
        corner = d if t < .5 else b
        normal = g.unit(g.cross(g.sub(a, corner), g.sub(c, corner)))
        if t > .5:
            normal = g.flip(normal)
        # Locate both sides at equal heights before projecting onto the
        # respective triangles. The stanchions taper towards the roof.
        target = g.mix(low, high, t)
        seat = g.along(target, normal, g.dot(normal, g.sub(a, target)))
        g.voyage_cabin_detail.socket(g, seat, normal, .013)


def pressure_window(g, s, j, a, b, c, d, *, inside=False):
    """A scarfed titanium retainer and recessed, laminated pressure pane.

    The four corners of a cheek pane are not coplanar. Sample the bilinear
    surface and its derivatives together, including the inner seal. Do not
    run a post down the pilot's forward sight line.
    """
    def point(u, v, height):
        du = g.mix(g.sub(b, a), g.sub(c, d), v)
        dv = g.mix(g.sub(d, a), g.sub(c, b), u)
        n = g.unit(g.mul(g.cross(dv, du), s))
        p = g.mix(g.mix(a, b, u), g.mix(d, c, u), v)
        return g.along(p, n, height), n

    def length(p, q):
        delta = g.sub(p, q)
        return g.dot(delta, delta)**.5

    # A common seal width in metres even on the narrow side panes.
    w, h = .5*(length(a, b)+length(d, c)), .5*(length(a, d)+length(b, c))

    def ring(inset, height):
        u, v = inset/w, inset/h
        left = u if j else 0.
        return [point(x, y, height) for x, y in
                ((left, v), (1-u, v), (1-u, 1-v), (left, 1-v))]

    # Capture the glazing on both sides, sharing the exact aperture. The
    # padded inner flange, brushed seat, copper heater return and flexible
    # gasket live in cabin batches so they cost nothing in cruise.
    if inside:
        previous = ring(0., -.038)
        for width, height, batch, tint in (
            (.058, -.113, g.CARBON, "242e36"), (.101, -.113, g.METAL, TITANIUM),
            (.111, -.109, g.METAL, BRONZE), (.129, -.083, g.CARBON, "333d44"),
            (.158, .023, g.CARBON, g.BLACK),
        ):
            current = ring(width, height)
            for k in range(4 if j else 3):
                i = (k+1) % 4
                edge = [previous[k], previous[i], current[i], current[k]]
                points = [p for p, _ in edge]
                inward = g.flip(edge[0][1])
                g.face(batch, tint, points, inward)
                if tint == TITANIUM and k == 1 and j < 3:
                    # The lower side jambs turn into the stowage bins.
                    heights = (.13,.28,.43,.58,.73,.88) if not j else (.34,.45,.66,.82)
                    bezel_drives(g, points, inward, heights)
            previous = current
        return

    previous = ring(0., 0.)
    # Rolled rim, seating face, conductive heater bus and compliant seal.
    for width, height, batch, tint in (
        (.064, .094, g.METAL, g.GRAPHITE), (.091, .112, g.METAL, TITANIUM),
        (.112, .108, g.METAL, g.NICKEL), (.128, .084, g.METAL, BRONZE),
        (.158, .023, g.CARBON, g.BLACK),
    ):
        current = ring(width, height)
        for k in range(4 if j else 3):
            i = (k+1) % 4
            edge = [previous[k], previous[i], current[i], current[k]]
            g.face(batch, tint, [p for p, _ in edge], edge[0][1])
        previous = current

    # A stronger solar-control gradient at the roof, a clear eye line
    # and a dark lower edge. Use one optical surface: stacked alpha panes
    # sort poorly and darken the cabin when viewed through a side pane.
    u = .158/w
    left, right = u if j else 0., 1-u
    rows = []
    for v, tint in ((.158/h, (175, 200, 202, 252)), (.48, (225, 248, 255, 224)),
                    (1-.158/h, (122, 165, 192, 255))):
        # Interpolate the *offset* corners to keep pane midpoints on the
        # straight edges of the seal, even on a twisted cheek panel.
        rows.append([])
        t = (v-.158/h)/(1-2*.158/h)
        near = g.mix(previous[0][0], previous[3][0], t)
        far = g.mix(previous[1][0], previous[2][0], t)
        for x in (left, (left+right)*.5, right):
            p = g.mix(near, far, (x-left)/(right-left))
            # The forward pair is one uninterrupted aperture. Give the
            # centre edge the exact same optical coordinates on both sides.
            u = (x-left)/(right-left)
            u = .5 + s*u*.5 if j == 0 else u
            rows[-1].append((p, point(x, v, .023)[1], tint, (u, 1-t)))
    for lower, upper in zip(rows, rows[1:]):
        for k in range(2):
            quad = (lower[k], lower[k+1], upper[k+1], upper[k])
            positions, normals, colours, uv = zip(*quad)
            g.face(g.GLASS, list(colours), positions, normals[0], uv, smooth=normals)
            # A low-reflection inner coating catches the edges of the opening.
            # Follow the identical diagonal backwards, even on a warped cheek.
            # With back-face culling, only one side contributes to any ray.
            order = (0, 3, 2, 1)
            inward = [g.flip(normals[i]) for i in order]
            back = [(233, 241, 247, 12 if .25 < uv[i][1] < .75 else 43) for i in order]
            g.face(g.GLASS, back, [positions[i] for i in order], inward[0],
                   [uv[i] for i in order], smooth=inward)


def objective(g, p, r, tint, sides, length):
    """A turned objective with an annular hood and a recessed optical pupil."""
    rays = [(cos(tau*k/sides), sin(tau*k/sides), 0.) for k in range(sides)]

    def ring(radius, depth):
        centre = g.along(p, g.NEG_Z, length*depth)
        return [g.along(centre, n, r*radius) for n in rays]

    previous = ring(1., 0.)
    for radius, depth, batch, colour in (
        (1., .78, g.METAL, g.GRAPHITE), (.91, 1., g.METAL, TITANIUM),
        (.78, 1., g.METAL, g.NICKEL), (.66, .55, g.CARBON, g.BLACK),
        (.48, .55, g.METAL, BRONZE), (.29, .68, g.LAMP, tint),
    ):
        current = ring(radius, depth)
        for i in range(sides):
            k = (i+1) % sides
            quad = [previous[i], previous[k], current[k], current[i]]
            normal = g.unit(g.cross(g.sub(quad[1], quad[0]), g.sub(quad[3], quad[0])))
            # The profile runs from the outer cylinder toward the centre.
            # Its visible winding is clockwise when viewed along +Z.
            g.face(batch, colour, quad, g.flip(normal))
        previous = current
    g.face(g.METAL, "203446", previous, g.NEG_Z)


def eyebrow(g, s, roof):
    """A closed, folded sun shield tied into the existing roof rails."""
    # The freighter needs docking visibility; the survey craft's visor
    # projects farther to protect the shoulder panes from thrown debris.
    reach = (.61, .45, .72, .91)[g.variant]
    rise = (.29, .4, .24, .5)[g.variant]
    ribs = []
    for base, (out, forward, width) in zip(roof[1:], (
            (.44, -.9, .45), (.77, -.64, .91), (.96, -.28, 1.),
            (.98, -.19, .77), (1., 0., .34))):
        length = width*reach
        section = ((-.14, .012), (length, -.078), (length+.042, .032),
                   (.89*length, .122), (.34*length, rise), (-.14, .247))
        ribs.append([g.add(base, (s*out*x, y, forward*x)) for x, y in section])
    # Share each rib exactly across adjacent sections. The dark return
    # below the rolled alloy edge prevents a bright strip above the eye.
    finishes = ((g.CARBON, g.BLACK), (g.METAL, g.GRAPHITE), (g.METAL, TITANIUM),
                (g.HULL, g.light), (g.HULL, g.skin), (g.METAL, g.DARK))
    for a, b in zip(ribs, ribs[1:]):
        centre = g.mean(a+b)
        for i, (batch, tint) in enumerate(finishes):
            j = (i+1) % len(a)
            quad = [a[i], a[j], b[j], b[i]]
            g.face(batch, tint, quad, g.sub(g.mean(quad), centre))
    g.face(g.METAL, TITANIUM, ribs[0], g.NEG_Z)
    g.face(g.METAL, g.GRAPHITE, ribs[-1], g.Z)


def canopy(g, s, sill, roof):
    """A two-piece crash frame transfers roof loads around the glazing."""
    # Above the eye line, the return boot rests on the existing gasket.
    # Keep the lower lip outboard of the +44/-44 degree pilot sight cone.
    a, b = sill[1], roof[1]
    bottom = g.add(a, (s*.194, .018, -.047))
    top = g.add(b, (s*.187, .079, -.082))
    g.girder(g.METAL, g.GRAPHITE, bottom, top, .272, .22)
    g.girder(g.METAL, g.light, g.along(bottom, g.Z, -.09), g.along(top, g.Z, -.109), .203, .124)
    for t in (.09, .904):
        g.girder(g.METAL, TITANIUM, g.mix(bottom, top, t-.043), g.mix(bottom, top, t+.043), .317, .343)
    a, b = g.add(sill[0], (0., -.01, -.095)), g.add(sill[1], (0., -.01, -.095))
    g.girder(g.METAL, g.GRAPHITE, a, b, .188, .165)
    g.girder(g.METAL, TITANIUM, g.mix(a, b, .189), g.mix(a, b, .789), .206, .083)
    # The cheek is a continuous, faceted frame along the two outer panes.
    eyebrow(g, s, roof)
    for i in (1, 2, 3):
        start, end = [g.add(p, (s*.092, -.066, -.051)) for p in sill[i:i+2]]
        g.girder(g.HULL, g.skin, start, end, .319, .293)
    for i in (2, 3):
        p = g.add(sill[i], (s*.161, -.082, -.065))
        q = g.add(roof[i], (s*.158, .126, -.065))
        g.girder(g.HULL, g.shade, p, q, .279, .191)
        g.girder(g.METAL, BRONZE, g.along(p, g.X, s*.081), g.along(q, g.X, s*.081), .075, .128)
    # A lower brow and a small, inset rescue placard below each observer.
    g.hull(g.HULL, [g.shade, g.skin, g.shade], [
        (-23.25, s*2.439, .657, 3.23, 3.653),
        (-22.58, s*2.829, 1.119, 3.56, 4.403),
        (-21.98, s*3.326, 1.281, 3.87, 4.532),
        (-20.58, s*4.671, .798, 4.05, 4.524)], .322)
    n = g.unit((0., .67, -.75))
    g.sticker((s*2.71, 4.051, -22.907), g.NEG_X, g.cross(g.NEG_X, n), .69, .255, 10, n)


def visor(g):
    """Segmented solar visor and shielded, forward-facing optical bench."""
    # The two corners follow the rake of the glass. The front overhang
    # ends above the +36 degree ray from the pilot's eye.
    g.hull(g.HULL, [g.GRAPHITE, g.skin, g.shade, g.GRAPHITE], [
        (-20.599, 0., 2.694, 7.005, 7.314),
        (-20.269, 0., 3.379, 6.958, 7.512),
        (-19.131, 0., 4.354, 6.923, 7.674),
        (-17.417, 0., 4.992, 6.907, 7.728),
        (-16.672, 0., 4.951, 6.841, 7.398)], .362)
    for s in (-1, 1):
        # The hard edge of each armoured eyebrow folds into a dark return
        # above the side panes. A thin copper de-icing line runs just below.
        a, b = (s*.946, 7.237, -20.54), (s*2.789, 7.227, -20.54)
        g.girder(g.HULL, g.light, a, b, .243, .298)
        g.girder(g.METAL, BRONZE, g.along(a, g.Y, -.146), g.along(b, g.Y, -.146), .185, .058)
        p, q = (s*2.794, 7.222, -20.535), (s*4.322, 7.156, -19.113)
        g.girder(g.HULL, g.light, p, q, .309, .315)
        g.girder(g.METAL, g.DARK, g.along(p, g.Y, -.164), g.along(q, g.Y, -.164), .226, .097)
        # Remove the roof service panels independently of the sensor pack.
        panel = [(s*x, 7.516, z) for x, z in (
            (.164, -19.591), (2.51, -19.591), (3.191, -18.92),
            (3.191, -17.73), (2.539, -17.137), (.164, -17.137))]
        g.plate(g.HULL, g.light, panel, g.Y, .357, .137)
        g.box(g.CARBON, g.BLACK, (s*1.64, 7.874, -18.46), (2.05, .098, 1.496), cut=.341)
        for i in range(4):
            z = -18.973+.338*i
            g.girder(g.METAL, TITANIUM, (s*.804, 7.99, z), (s*2.457, 7.99, z+.089), .222, .138)
        g.lamp((s*3.83, 7.664, -18.716), g.Y, .124)
    # Stagger the visible lenses within a single recessed instrument rail.
    frame = g.X, g.NEG_Z, g.Y
    g.box(g.METAL, g.GRAPHITE, (0., 7.419, -20.312), (2.402, .821, .715), frame, .54, .098)
    g.box(g.CARBON, g.BLACK, (0., 7.411, -20.743), (2.139, .081, .538), frame, .5)
    for x, r, tint in ((-.739, .176, "72999f"), (-.454, .076, g.WARM),
                       (.27, .168, "546d7d"), (.708, .195, "507887")):
        p = (x, 7.412, -20.765)
        objective(g, p, r, tint, 8 if r < .1 else 12, .184)


def ranging_head(g, s, aperture):
    """Recessed stereo ranging eyes on the nose, below the crash lip."""
    for u, radius, tint in ((.19, .143, "477383"), (.31, .098, "785c42")):
        p = (s*aperture*u, -1.366, -38.924)
        objective(g, p, radius, tint, 8, .071)


def foredeck(g, deck, n, f):
    """A central service well framed by two overlapping ceramic shields."""
    # Opening proportions match the power unit or tool-carriage aperture.
    span = (.63, .997, .46, .82)[g.variant]
    frame = g.X, n, f
    for s in (-1, 1):
        panel = [(1.63, -37.327), (2.591, -36.461), (3.719, -30.106),
                 (2.769, -28.546), (span+.31, -28.139),
                 (span, -31.469), (.199, -35.158), (.199, -37.327)]
        # The inner return is concave. Mirror the winding around the same
        # visible corner, or the fan from the other end crosses the recess.
        if s > 0:
            panel[1:] = reversed(panel[1:])
        g.plate(g.HULL, g.light, [deck(s*x, z, .295) for x, z in panel], n, .346, .139)
        # The inset release line points towards the shear bolts at the nose.
        for start, width, tint in ((-33.13, .779, g.accent), (-32.092, .165, BRONZE)):
            stripe = [deck(s*x, start+.513*x+z, .653)
                      for x, z in ((1.05, 0.), (3.039, 0.), (3.039, width), (1.05, width))]
            g.face(g.HULL, tint, stripe, n)
        p = deck(s*1.245, -35.991, .642)
        g.box(g.METAL, g.GRAPHITE, p, (.856, .124, 1.187), frame, .494, .044)
        g.box(g.METAL, TITANIUM, g.along(p, n, .083), (.36, .114, .872), frame, .58)
    # A common recessed lock rail under the split. The exposed actuator
    # terminates inside the front fork, just below the adjoining panels.
    g.box(g.CARBON, g.BLACK, deck(0., -30.169, .325), (2*span, .136, 3.937), frame, .37)
    for i in range(6):
        z = -31.591+.547*i
        a, b = deck(-span*.769, z, .469), deck(span*.769, z, .469)
        g.girder(g.METAL, BRONZE if i == 1 else TITANIUM, a, b, .29, .168)


def crash_rail(g, s, deck):
    """The bow spars carry the forward instruments outside the pressure hull."""
    # The freighter has broad dock fenders, the two cutters have thinner
    # swept rails. The survey rig's tungsten tools sit below its taller sill.
    height = (.87, .64, .51, 1.27)[g.variant]
    reach = (0., .41, -.271, .47)[g.variant]
    rows = [
        (-36.78, 4.44, .692, .27), (-35.627, 4.769, .961, .61),
        (-32.38, 5.447, 1.097, .81), (-26.505, 6.829, 1.39+reach, 1.),
        (-23.706, 7.412, 1.542+reach, .94), (-20.657, 7.923, 1.463, .476),
    ]
    ribs = []
    for station, (z, x, w, lift) in enumerate(rows):
        crown = deck(0., z, 0.)[1]+lift*height
        # Roll the inner lip away from the pilot's down-look cone while
        # retaining the raised intake and its vanes on the outboard flank.
        drop = 0.
        if g.variant == 3:
            crown -= (0., .11, .45, .54, .44, 0.)[station]
            drop = (0., 0., .12, .19, .18, 0.)[station]
        ribs.append([(s*(x+u*w), crown-h-drop*max(0., min(1., (.79-u)/.85)), z) for u, h in (
            (-1., 1.676), (-.938, .372), (-.486, .037), (.142, 0.),
            (.79, .19), (1., .884), (1., 2.177))])
    for j, (a, b) in enumerate(zip(ribs, ribs[1:])):
        for k, tint in enumerate((g.shade, g.skin, g.light, g.skin, g.shade, g.GRAPHITE)):
            panel = [a[k], a[k+1], b[k+1], b[k]]
            n = g.unit(g.mul(g.cross(g.sub(b[k], a[k]), g.sub(a[k+1], a[k])), s))
            if k in (2, 3):
                g.face(g.HULL, g.DARK, panel, n)
                inset = [g.mix(p, g.mean(panel), .039) for p in panel]
                colour = g.accent if j == 3 else g.shade if j == 1 else tint
                g.plate(g.HULL, colour, inset, n, .156, .079)
            else:
                g.face(g.HULL, tint, panel, n)
        if j in (1, 2):
            g.girder(g.METAL, BRONZE, a[4], b[4], .103, .095)
    for rib, n in ((ribs[0], g.NEG_Z), (ribs[-1], g.Z)):
        g.face(g.HULL, g.shade, rib, n)
    # Cover the long outboard spar with a recessed black intake and
    # turned-up vanes. They track the actual slope of each hull.
    a, b = ribs[2:4]
    out = g.unit(g.mul(g.cross(g.sub(b[4], a[4]), g.sub(a[5], a[4])), s))

    def at(u, t, d):
        return g.along(g.mix(g.mix(a[4], a[5], u), g.mix(b[4], b[5], u), t), out, d)

    cover = [at(u, t, -.098) for u, t in ((.104,.071), (.949,.071), (.949,.9), (.104,.9))]
    g.plate(g.CARBON, g.BLACK, cover, out, .201, .069)
    for i in range(7):
        t = .146+i*.109
        g.girder(g.METAL, TITANIUM, at(.184, t, .119), at(.874, t+.037, .119), .132, .123)


def chin(g):
    """A two-stage crush structure and rangefinder under the prow."""
    breadth = (2.47, 3.79, 1.91, 3.12)[g.variant]
    g.hull(g.HULL, [g.GRAPHITE, g.shade, g.skin], [
        (-38.935, 0., breadth*.652, -2.92, -1.759),
        (-38.632, 0., breadth, -3.391, -1.607),
        (-36.824, 0., breadth*1.119, -3.624, -1.834),
        (-33.468, 0., 3.478, -3.881, -2.218)], .416)
    axes = g.X, g.NEG_Z, g.Y
    g.box(g.CARBON, g.BLACK, (0., -2.557, -38.932), (breadth*1.133, .103, .528), axes, .411)
    for s in (-1, 1):
        a, b = (s*.115, -2.563, -38.974), (s*breadth*.481, -2.563, -38.974)
        g.girder(g.LAMP, "769db3", a, b, .041, .108)
        end = s*(breadth*.757)
        g.girder(g.HULL, g.accent, (end, -2.884, -38.761), (end*1.251, -3.16, -37.392), .273, .261)


def corer(g, s):
    """Diamond-tooth coring head on a ram with a hollow sample chamber."""
    x, y = s*8.014, -1.416

    def axle(z):
        return x, y, z

    # The liner carries the silhouette after the machined metal and
    # carbon batches fade. Keep it behind the bore and clear of the teeth.
    g.tube(g.HULL, g.GRAPHITE, axle(-34.79), axle(-37.086), .94, count=8)
    g.tube(g.HULL, g.shade, axle(-36.894), axle(-38.392), 1.196, 1.23,
           count=8, cap=False)
    for a, b, r, r2, colour in (
        (-32.44, -34.713, 1.429, 1.321, g.GRAPHITE),
        (-34.675, -35.058, 1.397, 1.322, g.skin),
        (-34.917, -36.671, .984, .984, TITANIUM),
        (-36.532, -36.872, 1.19, 1.239, BRONZE),
        (-36.854, -37.123, 1.259, 1.416, g.GRAPHITE),
    ):
        g.tube(g.METAL, colour, axle(a), axle(b), r, r2, count=16)
    # A real hollow bore. The rear disc is recessed by 1.35 m.
    g.tube(g.METAL, TITANIUM, axle(-37.115), axle(-38.416), 1.372, 1.274, count=16, cap=False)
    g.tube(g.CARBON, g.DARK, axle(-37.116), axle(-38.416), .72, .793,
           count=16, cap=False, inside=True)
    for i in range(16):
        angle = i*tau/16
        ray = (cos(angle), sin(angle), 0.)
        tangent = g.cross(ray, g.Z)
        adjacent = (cos(angle+tau/16), sin(angle+tau/16), 0.)
        lip = [g.along(axle(-38.416), axis, r) for axis, r in (
            (ray, .793), (ray, 1.274), (adjacent, 1.274), (adjacent, .793))]
        g.face(g.METAL, g.STEEL, lip, g.NEG_Z)
        if i % 2 == 0:
            axes = tangent, g.NEG_Z, ray
            u = g.along(axle(-38.378), ray, 1.049)
            g.box(g.METAL, g.GRAPHITE, u, (.503, .733, .689), axes, .419, .096)
            g.box(g.METAL, "c39e65", g.along(u, g.NEG_Z, .424),
                  (.394, .283, .414), axes, .29, .076)
        else:
            a = g.along(axle(-37.202), ray, 1.374)
            b = g.along(axle(-38.302), ray, 1.272)
            g.girder(g.METAL, BRONZE, a, g.along(b, tangent, .193), .142, .147)
    # Armoured covers on the outer half leave the polished ram visible
    # in the channel between the deck and the tool.
    g.hull(g.HULL, [g.shade, g.accent, g.skin, g.shade], [
        (-35.471, x, .974, -.671, .128), (-34.869, x, 1.341, -.957, .649),
        (-33.437, x, 1.584, -.944, 1.238), (-30.262, x, 1.701, -.538, 1.541),
        (-28.631, x, 1.416, -.149, 1.472)], .389)
    for k in (-1, 1):
        a, b = (x+k*.661, 1.42, -31.998), (x+k*.661, .079, -36.727)
        g.tube(g.METAL, g.DARK, a, b, .147, count=8)
        g.tube(g.METAL, g.NICKEL, g.mix(a, b, .624), b, .16, count=8)
        g.tube(g.METAL, g.accent, g.mix(a, b, .811), g.mix(a, b, .886), .221, count=8)
        g.girder(g.METAL, g.GRAPHITE, b, g.along(b, g.NEG_Y, .83), .233)
    g.sticker((x, 1.061, -33.918), g.NEG_X, g.unit((0., -.412, -1.)),
              1.123, .493, 13, g.unit((0., 1., -.412)))


def fittings(g, s):
    """Distinct leading-edge hardware on the four forward hardpoints."""
    if g.variant == 3:
        corer(g, s)
    elif g.variant == 1:
        # Long crushable buffer and paired tow lugs on the heavy hauler.
        # The working bow lights at x=4.33 remain clear between the shoes.
        g.hull(g.HULL, [g.shade, g.skin, g.accent, g.light], [
            (-38.813, s*5.674, .606, -2.333, .227),
            (-38.251, s*5.818, .858, -2.769, .54),
            (-36.512, s*6.129, .945, -2.791, .679),
            (-35.924, s*6.297, .883, -2.865, .857),
            (-32.391, s*6.823, .841, -2.618, .988)], .312)
        axes = g.X, g.NEG_Z, g.Y
        g.box(g.CARBON, g.DARK, (s*5.706, -1.154, -38.829), (.991, .163, 2.135),
              axes, .437, .057)
        for i in range(4):
            p = (s*5.711, -.466-.466*i, -38.917)
            g.box(g.METAL, TITANIUM if i in (0, 3) else g.GRAPHITE, p, (.812, .112, .311), axes, .451)
        for x in (5.792, 6.407):
            a, b = (s*x, .581, -37.637), (s*(x+.11), .732, -36.547)
            g.girder(g.METAL, g.DARK, a, b, .211, .396)
            g.girder(g.METAL, BRONZE, g.along(a, g.Y, .186), g.along(b, g.Y, .186), .153, .079)
    elif g.variant == 2:
        # Offset telemetry drums with a baffle between the two apertures.
        g.hull(g.HULL, [g.GRAPHITE, g.shade, g.light], [
            (-38.347, s*5.612, .417, -.904, .401),
            (-37.932, s*5.631, .668, -1.363, .584),
            (-35.612, s*6.201, .736, -1.668, .928),
            (-31.122, s*6.61, .544, -1.367, 1.163)], .44)
        for y, radius in ((.04, .348), (-.572, .209)):
            p = (s*5.631, y, -38.298)
            for lo, hi, r, colour, material in (
                (0., .273, 1.11, g.GRAPHITE, g.METAL), (.241, .351, 1., TITANIUM, g.METAL),
                (.341, .376, .816, g.BLACK, g.CARBON), (.363, .392, .622, "56788b", g.LAMP)):
                g.tube(material, colour, g.along(p, g.NEG_Z, lo), g.along(p, g.NEG_Z, hi),
                       radius*r, count=12)
    else:
        # A slim raised pitot rail and two induction slots follow the
        # swept leading edge on the fast courier.
        g.hull(g.HULL, [g.GRAPHITE, g.accent, g.skin, g.shade], [
            (-38.705, s*5.471, .39, -1.531, -.031),
            (-38.264, s*5.607, .589, -1.909, .461),
            (-37.378, s*5.763, .603, -2.039, .641),
            (-35.061, s*6.011, .763, -1.933, .921),
            (-32.759, s*6.417, .707, -1.364, 1.052)], .419)
        for y in (-.61, -.287):
            p = (s*5.482, y, -38.698)
            g.box(g.CARBON, g.BLACK, p, (.479, .182, .224), (g.X, g.NEG_Z, g.Y), cut=.398)
            g.box(g.METAL, TITANIUM, g.along(p, g.NEG_Z, .093), (.409, .029, .055))
        a, b = (s*5.818, .63, -37.36), (s*6.133, .913, -35.037)
        g.girder(g.METAL, g.DARK, a, b, .306, .173)
        g.tube(g.METAL, TITANIUM, g.along(b, g.Y, .091), g.along(a, g.Y, .091), .082, .06)
