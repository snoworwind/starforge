"""Shipboard materials and offline short-range visibility.

All inputs are local metre-scale meshes or procedural fields. Albedo is sRGB,
the ORM channels and tangent normals are linear. Nothing here needs a GPU.
"""
import numpy as np
from PIL import Image

if __package__:
    from .voyage_finish import mip_gloss_loss, normals, scuffs
else:
    from voyage_finish import mip_gloss_loss, normals, scuffs


def textures(out, size=512):
    rng = np.random.default_rng(371)
    y, x = (np.indices((size, size)) + .5) / size

    def noise(cells):
        # Periodic cubic interpolation, including the edge derivatives.
        data = rng.standard_normal((cells, cells))
        i, j = x * cells, y * cells
        u, v = i.astype(int), j.astype(int)
        a, b = i-u, j-v
        a, b = a*a*(3-2*a), b*b*(3-2*b)
        left = data[v, u]*(1-b) + data[(v+1)%cells, u]*b
        right = data[v, (u+1)%cells]*(1-b) + data[(v+1)%cells, (u+1)%cells]*b
        return left*(1-a) + right*a

    def finish(name, ink, height, rough, ao):
        def channel(values):
            return np.uint8(np.rint(values.clip(0, 255)))

        # Image rows point down, whereas glTF tangent-space Y points up.
        # Pack each unresolved slope variance with the corresponding ORM
        # texel as on exterior fittings. No extra sample in the cabin shader.
        normal = normals(height, 2.)
        rough = channel(rough)
        alpha = mip_gloss_loss(normal, rough)
        # Polymer yarn, intact enamel and rubber are all dielectrics.
        orm = np.stack((channel(ao), rough, np.zeros_like(rough), alpha), axis=2)
        Image.fromarray(normal).save(out/f"{name}_normal.png")
        Image.fromarray(channel(ink)).convert("RGB").save(out/f"{name}_base.png")
        Image.fromarray(orm).save(out/f"{name}_orm.png")

    tau = np.pi*2
    grain, soft, mottle = noise(228), noise(31), noise(6)
    # A 3.3 mm basket weave. Align the over/under choice with the yarn
    # crowns; the gaps between both strands are darker and less reflective.
    # Blend over several texels near each crossover to avoid a hard crease.
    u, v = x*96 + .085*soft, y*96 + .085*noise(28)
    over = .5 + .5*np.cos(np.pi*u)*np.cos(np.pi*v)
    warp, weft = np.cos(tau*u), np.cos(tau*v)
    gap = .25*(1.-warp)*(1.-weft)
    weave = warp*over + weft*(1.-over)
    # Colour yarns individually, carrying the dye along the strand rather
    # than assigning independent noise to every pixel of the cloth.
    dye = rng.standard_normal((2, 96))
    shade = dye[0, np.rint(u).astype(int)%96]*over + dye[1, np.rint(v).astype(int)%96]*(1.-over)
    yarn = weave*.68 + .11*grain + .06*soft
    finish("upholstery", 233 + 17*yarn + 4*shade + 5*mottle - 18*gap,
           .56*yarn - .09*gap, 197 - 19*yarn + 5*grain + 22*gap, 248+7*yarn-42*gap)

    # Satin enamel over a rolled aluminium backing. Cleaning arcs polish
    # the intact film. Light contact marks dull it without exposing metal.
    stipple = noise(155)
    streak = noise(15)
    buff = .6*soft + .4*streak
    wipe = np.cos(tau*(y*13 + .68*np.sin(tau*x*3) + .14*streak))
    wipe *= np.clip(.5 + .48*mottle, 0., 1.)
    score, lip = scuffs(np.ones_like(grain, dtype="uint8"), 619)
    finish("enamel", 240 + 5*buff + 3*grain + 2*mottle - 23*score + 9*lip,
           .061*stipple + .045*grain + .08*soft - .21*score + .08*lip,
           108 + 18*buff + 11*grain - 14*wipe + 55*score - 23*lip,
           249 + 3*grain - 42*score)

    # Counter-sloped tread blocks with polished crowns and recessed valleys.
    u, v = x*8, y*16
    side = np.where((v.astype(int) % 2) == 0, 1., -1.)
    l, w = abs((u % 1)-.5), abs(((v+side*.58*((u%1)-.5)) % 1)-.5)
    mask = np.clip(np.minimum(.44-l, .30-w)*11, 0., 1.)
    mask = mask*mask*(3-2*mask)
    groove = 1-mask
    # Two moulded channels per 25 mm tread. Both terminate at the
    # bevel, leaving a burnished shoulder on the dry contact surface.
    sipe = mask*np.clip(1-abs(w-.115)/.059, 0., 1.)
    buff = mask*np.clip(1-abs(w-.187)/.047, 0., 1.)
    # A boot burnishes the ridges it touches. The protected walls of the
    # siping keep their mould finish, including at wraparound boundaries.
    contact = (mask > .92) & (sipe < .12)
    drag, lip = scuffs(contact.astype("uint8"), 706)
    polish = contact*np.clip(.55 + .36*mottle + .17*soft, 0., 1.)
    finish("tread", 235 - 31*groove + 6*soft + 8*grain - 17*sipe + 6*buff + 10*drag,
           .72*mask + (.10-.045*polish)*grain + .04*stipple - .31*sipe
           + .07*buff - .15*drag + .055*lip,
           144 + 36*groove + 12*soft + 32*sipe - 18*buff - 19*polish - 42*drag,
           254 - 36*groove - 23*sipe - 7*drag)


def begin(g):
    # The lift and airlock doors use animated primitives. Do not bake
    # imprints of those moving parts into the stationary walls.
    g.cabin_start = {i: (len(b.verts), len(b.faces))
                     for i, b in enumerate(g.batches)}
    # Interior and exterior use independent index buffers at export.
    for material in (g.METAL, g.CARBON, g.LAMP):
        g.batches[material].lookup.clear()


def apply(g):
    """Sample short occlusion rays at both the deck and the hull scale.

    The outer pass darkens recessed machinery, especially below the armoured
    shoulders. It excludes dynamic parts, decals, lights and glass. Neither
    pass adds geometry or a runtime texture fetch.
    """
    _shade(g, outside=False)
    _shade(g, outside=True)


def service_wear(variant, xyz, normals, tint):
    """Bake local deposits into the fixed hull, independent of panel UVs.

    Use linear reflectance for coverage. A large area of clean paint must
    retain the fleet colour, especially under indirect planetary light.
    """
    x, y, z = xyz.T
    ax = np.abs(x)
    nx, ny, nz = normals.T

    def ramp(t):
        a = np.clip(t, 0., 1.)
        return a*a*(3.-2.*a)

    def band(distance, half_width):
        return ramp(1.-np.abs(distance)/half_width)

    def deposit(coverage, colour):
        tint[:, :3] += coverage[:, None]*(np.asarray(colour)-tint[:, :3])

    # Chordwise streaks tied to body coordinates stay registered across
    # material splits and follow a different track on each airframe.
    grain = .76 + .15*np.sin(8.3*x + 3.61*y + .28*z + variant)
    grain += .09*np.cos(19.7*x - 1.21*y + .13*z)
    if variant == 0:
        # Repeated entries scorch the leading chine and windward keel.
        heat = ramp((-z-7.)/28.)*ramp(-.76*nz-.52*ny+.18)
        deposit(.49*heat*grain, (24, 17, 16))
    elif variant == 1:
        # Longitudinal rub marks where the freight cradle's hard stops
        # meet container corner rails. Spare the adjacent painted roofs.
        rail = band(ax-17.72, .85)+band(ax-23., .96)
        stops = band(z-10.85, 1.06)+band(z-16.91, 1.47)+band(z-23.13, 1.28)
        rub = rail*stops*ramp(abs(nx)+.24)*ramp((5.42-abs(y))/.82)
        deposit(.53*rub*grain, (113, 105, 89))
    elif variant == 2:
        # The third motor on the centreline heats the two inner cheeks.
        bloom = ramp((z-28.6)/8.4)*band(y+.16, 5.)*band(ax-2.87, 3.15)
        deposit(.43*bloom*grain, (13, 17, 28))
    else:
        # Drill fines travel aft along the undersides of the two booms
        # and settle on upward-facing ledges nearest the coring heads.
        dust = band(ax-8., 4.35)*ramp((-z-15.)/19.)*band(y+1.3, 5.2)
        deposit(.46*dust*grain*(.57+.43*ramp(ny)), (106, 75, 47))


def _shade(g, outside):
    if outside:
        solids = (g.HULL, g.PAINT, g.METAL, g.CARBON)
        origin = np.array([-26., -12., -41.])
        scale = 4.
        size = np.array([208, 104, 328])
    else:
        solids = (g.LINER, g.FLOORING, g.FABRIC, g.CARBON, g.METAL)
        origin = np.array([-9., -3.5, -22.])
        scale = 12.
        size = np.array([264, 144, 528])
    grid = np.zeros(size, dtype=bool)

    def index(points):
        return tuple(np.clip(points.astype(np.int32), 0, size-1).T)

    batches = []
    for part in solids:
        b = g.batches[part]
        split, face = g.cabin_start[part]
        start, end, first, last = (0, split, 0, face) if outside else (split, len(b.verts), face, len(b.faces))
        if start == end or first == last:
            continue
        pos = (np.asarray([v[0] for v in b.verts])-origin)*scale
        tri = pos[np.asarray(b.faces[first:last]).reshape(-1, 3)]
        batches.append((b, start, end, pos[start:end]))
        # Midpoint subdivision restricted to still-underresolved edges.
        while len(tri):
            grid[index(tri.reshape(-1, 3))] = True
            edges = tri - np.roll(tri, -1, axis=1)
            lengths = np.einsum("ijk,ijk->ij", edges, edges)
            rows = np.flatnonzero(lengths.max(axis=1)>1.25)
            i = lengths.argmax(axis=1)[rows]
            a, b0, c = (tri[rows, (i+j)%3] for j in range(3))
            mid = .5*(a+b0)
            tri = np.concatenate([np.stack([a, mid, c], 1), np.stack([mid, b0, c], 1)])
    for b,start,end,pos in batches:
        normals = np.array([v[1] for v in b.verts[start:end]])
        # Stable basis even for normals exactly along a principal axis.
        tangent = np.cross(normals, np.eye(3)[np.abs(normals).argmin(axis=1)])
        tangent /= np.linalg.norm(tangent, axis=1, keepdims=True)
        up = np.cross(normals, tangent)
        occ = np.zeros(len(pos))
        for i in range(8):
            angle = i*np.pi/4
            ray = normals*(.65 if i%2 else .42) + .81*(tangent*np.cos(angle)+up*np.sin(angle))
            blocked = np.zeros(len(pos))
            for dist, weight in [(2.1,1.), (3.5,.78), (5.,.46), (7.,.25)]:
                covered = grid[index(pos + normals*.77 + ray*dist)]
                blocked = np.maximum(blocked, covered*weight)
            occ += blocked
        tint = np.asarray([v[3] for v in b.verts[start:end]], dtype=np.float32)
        if outside:
            # Dark heat scales at the exhaust lip and a dusty trail across
            # the final metres of each nacelle. These are tied to local ship
            # coordinates, independent of the repeating panel projections.
            xyz = pos/scale + origin
            if b is not g.batches[g.PAINT]:
                service_wear(g.variant, xyz, normals, tint)
            x, y, z = xyz.T
            exhaust = np.clip((z-29.)/9., 0., 1.)**2
            exhaust *= np.clip((np.abs(x)-3.)/4., 0., 1.)
            exhaust *= .75 + .18*np.cos(x*3.2 + y*.38) + .07*np.cos(x*7.27)
            tint[:,:3] *= 1-.49*occ[:,None]/8.
            tint[:,:3] *= 1-exhaust[:,None]*np.array([.49,.54,.56])
        else:
            tint[:,:3] *= 1-.64*occ[:,None]/8.
        for j, color in enumerate(tint.round().astype(np.uint8), start):
            b.verts[j] = (*b.verts[j][:3], tuple(color))
