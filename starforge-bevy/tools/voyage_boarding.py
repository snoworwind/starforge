"""EVA pressure lock and underside of the service bay, in local metres.

All hardware belongs to the existing fixed, sliding or lift assemblies.
The reel and handholds are installed at runtime by eva_kit.rs.
"""


def trim_uv(g, mat, tint, points, i, j):
    """Project trim onto one uninterrupted stock sample per moving part.

    Using the main hull projection on grips and seals used to stamp panels
    across safety stripes. Preserve the larger projection on the deck and
    the skins of the two sliding leaves.
    """
    if mat == g.LIFT:
        origin, extent = (9.19, -10.46, -13.57), 3.45
    else:
        origin, extent = (8.8, -2.76, -13.32), 2.73
    u, v, width = g.gear.stock(g, tint)
    return [(u + width*(p[i]-origin[i])/extent, v + width*(p[j]-origin[j])/extent)
            for p in points]


def lock_frame(g):
    """A stepped U-shaped sill return around the sliding pressure leaves."""
    def profile(x, w, y):
        return [(x, level, -12+z) for z, level in (
            (-w, -2.643), (-w, y-.117), (-w+.117, y),
            (w-.117, y), (w, y-.117), (w, -2.643))]

    # Keep the jamb behind the live grab rails and the reel's fixed base.
    # Seat the inner edge outside the 2.48 m wide pressure opening.
    previous = profile(9.132, 1.347, -.043)
    for x, width, crown, mat, tone in (
        (9.205, 1.337, -.058, g.METAL, g.GRAPHITE),
        (9.223, 1.319, -.073, g.METAL, g.NICKEL),
        (9.223, 1.294, -.101, g.METAL, g.STEEL),
        (9.182, 1.273, -.127, g.CARBON, g.BLACK),
        (9.083, 1.246, -.153, g.METAL, g.DARK),
    ):
        current = profile(x, width, crown)
        for k in range(5):
            quad = [previous[k], previous[k+1], current[k+1], current[k]]
            g.face(mat, tone, quad, g.X)
        previous = current

    # Four captive dogs per rail. The top and bottom pairs line up with
    # the actual runtime grab rail mounts, with room for the reel between.
    for sign in (-1, 1):
        for height in (-2.354, -1.786, -.994, -.426):
            z = -12 + sign*1.48
            g.box(g.METAL, g.GRAPHITE, (9.198, height, z),
                  (.148, .173, .23), (g.Z, g.X, g.Y), cut=.47, bevel=.024)
            g.tube(g.METAL, "b88b59", (9.276, height, z), (9.308, height, z),
                   .063, .052, count=6, seated=True)


def leaf(g, part, z, sign):
    """One opaque pressure inspection window and a recessed release lever."""
    def rim(x, width, height, cut):
        return [(x, -1.083+y, z+u) for u, y in (
            (-width+cut, -height), (width-cut, -height), (width, -height+cut),
            (width, height-cut), (width-cut, height), (-width+cut, height),
            (-width, height-cut), (-width, -height+cut))]

    previous = rim(9.098, .403, .29, .111)
    for x, w, h, cut, tint in (
        (9.1155, .384, .272, .102, g.STEEL),
        (9.1155, .36, .248, .091, g.NICKEL),
        (9.104, .342, .232, .082, g.BLACK),
    ):
        edge = rim(x, w, h, cut)
        for k in range(8):
            g.face(part, tint, [previous[k-1], previous[k], edge[k], edge[k-1]], g.X)
        previous = edge
    g.face(part, ["536877", "536877", "445b69", "203546",
                  "152637", "152637", "203546", "445b69"], previous, g.X)

    # Reflective chevrons point towards the gap, following each leaf.
    for i in range(3):
        u = z + sign*(.056-i*.082)
        for k in (-1, 1):
            g.face(part, "eead54", [(9.09, -2.29+k*y, u+sign*v)
                   for y, v in ((0., 0.), (.048, .042), (.048, .082), (0., .04))], g.X)
    u = z+sign*.392
    g.box(part, g.GRAPHITE, (9.076, -1.803, u), (.168, .031, .488),
          (g.Z, g.X, g.Y), .62, seated=True)
    g.box(part, "c6813f", (9.098, -1.803, u), (.077, .031, .31),
          (g.Z, g.X, g.Y), .43, .009)


def treads(g):
    """Roll the upper edges of the tread strips into the elevator plate."""
    for i in range(17):
        x = 9.426+.18*i
        rows = [[(x+u, h, z) for z in (-13.261, -10.739)]
                for u, h in ((-.018, -10.242), (-.012, -10.2225),
                             (.012, -10.2225), (.018, -10.242))]
        for k, colour in enumerate((g.DARK, "737b7b", g.GRAPHITE)):
            g.face(g.LIFT, colour, [*rows[k], *reversed(rows[k+1])], g.Y)
        for k in (0, 1):
            g.face(g.LIFT, g.DARK, [row[k] for row in rows], g.mul(g.Z, k*2-1))
    # Amber inboard arrows follow the three ivory elevator entry marks.
    # All inlays share one plane 3 mm above the deck, below the tread.
    for i in (2, 3, 6, 7):
        x = 9.426+.18*i
        for d in (-1, 1):
            g.face(g.LIFT, "f5bb57", [(x+u, -10.238, -12+d*v) for u, v in
                   ((.026, 0.), (.082, 0.), (.151, .32), (.095, .32))], g.Y)
    # Embedded anti-slip paint on the deck, clear of the side rails.
    for d in (-1, 1):
        for i in range(8):
            x = 9.592+i*.37
            g.face(g.LIFT, "e7a644", [(x+u, -10.238, -12+d*v) for u, v in
                   ((0., 1.268), (.182, 1.268), (.106, 1.335), (-.076, 1.335))], g.Y)


def apron(g, z):
    """Folded cooling shutters under the freight sill, visible from below."""
    for d in (-1, 1):
        centre = z+d*2.197
        g.box(g.CARBON, g.BLACK, (15.956, -3.718, centre),
              (1.478, .137, 3.976), (g.X, g.NEG_Y, g.Z), .356, .052)
        for i in range(8):
            anchor = centre+.453*(i-3.5)
            rows = [[(x, y, anchor+dz+d*offset) for x, offset in ((15.38, 0.), (16.53, .10))]
                    for y, dz in ((-3.77, -.157), (-3.881, -.039),
                                  (-3.903, .077), (-3.77, .166))]
            for j, tint in enumerate((g.GRAPHITE, "a67a53" if i == 4 else g.STEEL, g.DARK)):
                g.face(g.METAL, tint, [*rows[j], *reversed(rows[j+1])], g.NEG_Y)
            for k in (0, 1):
                g.face(g.METAL, g.DARK, [edge[k] for edge in rows], g.mul(g.X, 2*k-1))
        # The copper feed is clamped to the outboard coaming.
        for x in (15.31, 16.616):
            a, b = [(x, -3.794, centre+u) for u in (-1.709, 1.709)]
            g.tube(g.METAL, "af7849", a, b, .061, count=8, cap=False)
            for u in (-1.702, 0., 1.702):
                g.box(g.METAL, g.GRAPHITE, (x, -3.788, centre+u), (.179, .183, .135))

    # A transverse crossover feeds the two shutter banks. Both blind
    # ends vanish into recessed hex plugs, inside the existing apron.
    for x in (15.06, 16.85):
        seat = (x, -3.672, z)
        end = (x, -3.83, z)
        g.tube(g.METAL, g.GRAPHITE, seat, end, .181, .156, count=10, seated=True)
        g.tube(g.METAL, g.STEEL, (x, -3.827, z), (x, -3.882, z), .102,
               count=6, seated=True)
    g.tube(g.METAL, "bc815b", (15.06, -3.778, z), (16.85, -3.778, z), .044,
           count=8, cap=False)
    g.box(g.METAL, g.DARK, (15.956, -3.756, z), (.143, .188, .176))
