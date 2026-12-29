"""Turned jet liners and undercarriage fittings, in ship-local metres.

All parts are baked into their existing finishes and mechanical assemblies.
The open ends of the profiles are either seated in a housing or capped at
the bottom of a bore. Nothing spans two separately animated primitives.
"""
from math import cos, hypot, sin, tau


def stock(g, tint):
    """Plain patches of the shared coating atlas, inset from the seams.

    Restrict the mapping to a single production lot. Otherwise the 11 m
    projection puts hatches, stencils and armour seams across thin rods.
    """
    if tint == g.NICKEL:
        area = (122, 90, 40)       # satin chrome
    elif tint in (g.BLACK, g.DARK, g.GRAPHITE, g.accent):
        area = (1342, 408, 176)    # dielectric paint
    else:
        area = (1723, 1531, 176)   # brushed titanium
    return tuple(v / g.TILE for v in area)


def leg_stock(g, tint, pad=False):
    """Four 256 px swatches, with a 16 px border for trilinear filtering."""
    if pad:
        col, row = 1, 1
    elif tint == g.NICKEL:
        col, row = 0, 1
    elif tint in (g.BLACK, g.DARK, g.GRAPHITE, g.shade, g.accent,
                  "efab43", "e3a342", "ecad48", "3d4547"):
        col, row = 1, 0
    else:
        col, row = 0, 0
    return (16+256*col)/512, (16+256*row)/512, 224/512


def panel_uv(g, tint, points, horizontal, vertical):
    """Keep the grain isotropic across the milled face of each part."""
    pad = tint == g.DARK and max(v[1] for v in points) < -10.20
    x, y, span = leg_stock(g, tint, pad)
    a, b = [[v[k] for v in points] for k in (horizontal, vertical)]
    u, v = (max(a)+min(a))*.5, (max(b)+min(b))*.5
    scale = span / max(.32, max(a)-min(a), max(b)-min(b))
    return [(x+span*.5+(i-u)*scale, y+span*.5+(j-v)*scale)
            for i, j in zip(a, b)]


def tow_eyes(g, sole):
    """Forged recovery eyes seated in the steel plate, clear of the jack.

    Sweep one continuous bar over each end of the shoe. Its two buried
    ends have no caps. The curved centre line and circular cross sections
    share normals and continuous texture coordinates through the bends.
    """
    x, _, z = sole
    u, v, width = leg_stock(g, g.STEEL)
    radius, rod = .158, .041
    for end in (-1, 1):
        depth = z + end*1.165
        for sign in (-1, 1):
            g.box(g.GEAR, g.accent, (x+sign*radius, -9.897, depth),
                  (.143, .065, .185), seated=True)
        # Each pair is the centre and the in-plane radial direction.
        arc = [(cos(tau*i/12), sin(tau*i/12), -9.814) for i in range(7)]
        path = [(1., 0., -9.935), *arc, (-1., 0., -9.935)]
        previous = None
        for step, (a, b, y) in enumerate(path):
            center = (x+radius*a, y+radius*b, depth)
            normals = [(a*cos(tau*k/6), b*cos(tau*k/6), sin(tau*k/6))
                       for k in range(6)]
            ring = [g.along(center, n, rod) for n in normals]
            if previous is not None:
                low, high = v+width*(step-1)/8, v+width*step/8
                for k in range(6):
                    j = (k+1)%6
                    left, right = u+width*k/6, u+width*(k+1)/6
                    g.face(g.GEAR, g.STEEL, [previous[k], previous[j], ring[j], ring[k]],
                           normals[k], [(left,low), (right,low), (right,high), (left,high)],
                           [prior[k], prior[j], normals[j], normals[k]])
            previous, prior = ring, normals


def turned(g, origin, axis, start, bands, sides=10, cap=None):
    """Revolve a connected profile, including annuli and re-entrant walls.

    A station is (axial distance, radius). Use the slope of each band for
    the shading normal, leaving a hard edge wherever the slope changes.
    The two copies of the UV seam have identical positions and normals.
    """
    u = g.unit(g.cross(axis, g.Y if abs(axis[1]) < .95 else g.Z))
    v = g.cross(axis, u)
    rays = [g.add(g.mul(u, cos(tau*i/sides)), g.mul(v, sin(tau*i/sides)))
            for i in range(sides)]

    def ring(d, r):
        center = g.along(origin, axis, d)
        return [g.along(center, ray, r) for ray in rays]

    d0, r0 = start
    a = ring(d0, r0)
    along = 0.
    for d, r, mat, color in bands:
        b = ring(d, r)
        rise = d - d0
        taper = r0 - r
        length = hypot(rise, taper)
        assert length > 0
        normals = [g.unit(g.add(g.mul(ray, rise), g.mul(axis, taper))) for ray in rays]
        # Metal and carbon have fully periodic brushed/weave tiles. Sample
        # solid area of each production lot on the small turned fittings.
        if mat in (g.GEAR, g.LIFT):
            x, y, width = stock(g, g.NICKEL) if mat == g.LIFT else leg_stock(g, color)
            scale = width * 2.
        else:
            x, y = 0., 0.
            width, scale = 1., 1. / g.FINISH_SPAN[mat]
        for i in range(sides):
            j = (i+1) % sides
            left, right = x+width*i/sides, x+width*(i+1)/sides
            low, high = y+along*scale, y+(along+length)*scale
            uv = [(left, low), (right, low), (right, high), (left, high)]
            g.face(mat, color, [a[i], a[j], b[j], b[i]], normals[i], uv,
                   [normals[i], normals[j], normals[j], normals[i]])
        a, d0, r0 = b, d, r
        along += length
    if cap:
        g.face(*cap, a, axis)


def nozzle(g, base, axis):
    # A heat-tinted collar, rolled lip and a graphite liner return into
    # the casting. The wash plane still starts at the 141 mm inner rim.
    turned(g, base, axis, (.077, .153), (
        (.197, .206, g.METAL, g.STEEL),
        (.209, .206, g.METAL, "ac7458"),
        (.232, .183, g.METAL, "645465"),
        (.239, .155, g.METAL, "bab7a6"),
        (.239, .141, g.CARBON, "635951"),
        (.136, .080, g.CARBON, "34313b"),
        (.121, .057, g.METAL, "624335"),
    ), cap=(g.CARBON, g.BLACK))


def kingpin(g, center, side, radius):
    # Drilled locknut. Sink the base into the end of the axle. Seat the
    # dark socket above the old cap so it stays open from every approach.
    axis = g.mul(g.X, side)
    turned(g, center, axis, (-.005, radius), (
        (.022, radius, g.GEAR, "7f8994"),
        (.036, .85*radius, g.GEAR, g.NICKEL),
        (.036, .46*radius, g.GEAR, "cb9761"),
        (.006, .40*radius, g.GEAR, g.GRAPHITE),
    ), 6, (g.GEAR, g.BLACK))


def torque_link(g, elbow, side):
    # Bronze bush and the polished head of the transverse hinge that
    # joins the two rectangular arms of the anti-rotation scissors.
    axis = g.mul(g.X, side)
    g.tube(g.GEAR, g.GRAPHITE, g.along(elbow, axis, -.081),
           g.along(elbow, axis, .076), .102, count=8)
    turned(g, elbow, axis, (.071, .089), (
        (.093, .089, g.GEAR, g.COPPER),
        (.093, .065, g.GEAR, "b88454"),
        (.107, .062, g.GEAR, g.STEEL),
        (.118, .046, g.GEAR, g.NICKEL),
    ), 8, (g.GEAR, "8c949d"))


def gland(g, knee, ankle):
    # Wiper lips on the exposed end of the lower cylinder. The slender
    # chrome rod is 147 mm in radius, the casing 196 mm. The first band
    # runs down over the casing, hiding its original flat end cap.
    axis = g.unit(g.sub(knee, ankle))
    origin = g.mix(knee, ankle, GLAND)
    turned(g, origin, axis, (-.106, .193), (
        (-.091, .225, g.GEAR, g.STEEL),
        (-.063, .225, g.GEAR, "ecad48"),
        (.012, .225, g.GEAR, "606c77"),
        (.031, .205, g.GEAR, g.NICKEL),
        (.031, .179, g.GEAR, "3d4547"),
        (.076, .177, g.GEAR, g.BLACK),
        (.083, .147, g.GEAR, "877157"),
        (.068, .141, g.GEAR, g.DARK),
    ))


def return_line(g, points):
    """Sweep a continuous braided hose with crimped ferrules at both ends.

    A cubic through the clips avoids the triangular daylight gaps of
    independent straight pipe sections. Parallel transport keeps the
    cross section from twisting around tight bends.
    """
    def path():
        knots = [points[0], *points, points[-1]]
        for i in range(len(points)-1):
            p, a, b, q = knots[i:i+4]
            m, n = g.mul(g.sub(b, p), .5), g.mul(g.sub(q, a), .5)
            for t in (0., .33, .67):
                s = 1-t
                yield g.add(g.mix(a, b, t*t*(3-2*t)),
                            g.mul(g.sub(g.mul(m, s), g.mul(n, t)), s*t))
        yield points[-1]

    centers = list(path())
    lengths = [0.]
    for p, q in zip(centers, centers[1:]):
        lengths.append(lengths[-1]+hypot(*g.sub(q, p)))
    u, v, width = leg_stock(g, g.BLACK)
    scale = width / lengths[-1]
    up = g.Y
    sides = 7
    for i, p in enumerate(centers):
        axis = g.unit(g.sub(centers[min(i+1, len(centers)-1)], centers[max(0, i-1)]))
        right = g.unit(g.cross(axis, up))
        up = g.cross(right, axis)
        rays = [g.add(g.mul(right, cos(j*tau/sides)), g.mul(up, sin(j*tau/sides)))
                for j in range(sides)]
        ring = [g.along(p, v, .051) for v in rays]
        if i:
            for j in range(sides):
                k = (j+1) % sides
                left, right = u+width*j/sides, u+width*(j+1)/sides
                low, high = v+lengths[i-1]*scale, v+lengths[i]*scale
                g.face(g.GEAR, g.BLACK, [last[j], last[k], ring[k], ring[j]], rays[j],
                       [(left,low), (right,low), (right,high), (left,high)],
                       smooth=[normals[j], normals[k], rays[k], rays[j]])
        normals, last = rays, ring

    for a, b in ((centers[0], centers[2]), (centers[-1], centers[-3])):
        g.tube(g.GEAR, g.COPPER, a, b, .078, .064, count=8)
        g.tube(g.GEAR, g.STEEL, g.mix(a, b, .68), g.mix(a, b, .89), .075, count=8)


def outrigger(x, z, s, side):
    """The external jack's upper mount, knee and lower pivot."""
    return ((x+side*.86, -5.994, z+1.14),
            (x+side*.69+s*.579, -8.06, z+.43),
            (x+side*.56+s*1.097, -9.839, z+.714))


# Ratio of the available stroke above the knee. The inner and outer
# rams share one axle and therefore move together at their joints.
KNEE = .56
GLAND = .456
SOCKET = .61


def bind(batch, travel, start=None, end=None, end_travel=None):
    """Bind the fittings just emitted, preserving the original UVs.

    TEXCOORD_1 stores a travel coefficient and its derivative along Y.
    A rigid fitting has zero derivative. The derivative of a hydraulic
    member is constant between its two pivot centres. This lets the client
    transform the original tangent frame without reconstructing material
    seams, re-welding vertices or allocating a skeletal rig.
    """
    slope = 0. if start is None else (end_travel - travel) / (end[1] - start[1])
    origin = 0. if start is None else start[1]
    assert abs(slope) * 2.85 < 1., "inverted strut at full compression"
    for pos, *_ in batch.verts[len(batch.travel):]:
        batch.travel.append((travel + (pos[1]-origin)*slope, slope))


def brace(g, a, b, side):
    """A removable line guard with inspection paint at the service end."""
    axis = g.unit(g.sub(b, a))
    face = g.mul(g.unit(g.cross(axis, g.Y)), -side)
    across = g.cross(face, axis)
    axes = (across, face, axis)
    length = .84
    # The load path is 524 mm wide. Seat this bracket on its outer face.
    center = g.along(g.mix(a, b, .40), face, .267)
    g.box(g.GEAR, g.GRAPHITE, center, (.173, .025, length), axes, .44)
    g.box(g.GEAR, g.STEEL, g.along(center, face, .014), (.119, .012, .692), axes)
    for k in range(4):
        mark = g.add(g.along(center, axis, .155+.05*k), g.mul(face, .023))
        g.box(g.GEAR, "e3a342" if k % 2 else g.DARK, mark, (.12, .009, .048), axes)
    for sign in (-1, 1):
        head = g.along(center, axis, sign*.38)
        g.tube(g.GEAR, g.NICKEL, head, g.along(head, face, .031), .026, count=6, seated=True)

def lift_grips(g, z, side):
    # Insulated handholds leave the crossover rails and call pendant free.
    for x in (10.636, 11.326):
        turned(g, (x-.188, -9.233, z), g.X, (0., .031), (
            (.008, .049, g.LIFT, g.STEEL),
            (.025, .049, g.LIFT, "eaac4b"),
            (.033, .044, g.LIFT, g.DARK),
            (.343, .044, g.LIFT, g.GRAPHITE),
            (.351, .049, g.LIFT, g.DARK),
            (.368, .049, g.LIFT, "eaac4b"),
            (.376, .031, g.LIFT, g.STEEL),
        ), 8)
    # Recessed release lever on the outboard face of the rail end.
    plate = (12.114, -9.731, z+side*.053)
    g.box(g.LIFT, g.STEEL, g.along(plate, g.Z, side*.017), (.253, .141, .018))
    grip = g.along(plate, g.Z, side*.061)
    for k in (-1, 1):
        p = g.along(plate, g.X, k*.093)
        g.tube(g.LIFT, g.DARK, p, g.along(p, g.Z, side*.066), .026, count=6, seated=True)
    g.tube(g.LIFT, "e39439", g.along(grip, g.X, -.108),
           g.along(grip, g.X, .108), .019, count=8)
