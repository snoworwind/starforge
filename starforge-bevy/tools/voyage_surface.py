"""Shipboard materials and offline short-range visibility.

All inputs are local metre-scale meshes or procedural fields. Albedo is sRGB,
the ORM channels and tangent normals are linear. Nothing here needs a GPU.
"""
import numpy as np
from PIL import Image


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

    def finish(name, ink, height, rough, metal, ao):
        def save(channel, *fields):
            rgb = np.stack(np.broadcast_arrays(*fields), axis=-1)
            Image.fromarray(np.uint8(np.rint(rgb.clip(0, 255)))).save(out/f"{name}_{channel}.png")
        def slope(axis):
            return (np.roll(height, 1, axis) - np.roll(height, -1, axis)) * .5
        dx, dy = slope(1), slope(0)
        scale = 127.5 / np.sqrt(1 + dx*dx + dy*dy)
        save("normal", 127.5+scale*dx, 127.5+scale*dy, 127.5+scale)
        save("base", ink, ink, ink)
        save("orm", ao, rough, metal)

    tau = np.pi*2
    grain, soft, mottle = noise(228), noise(31), noise(6)
    # Alternating yarns roll over each other. Subtle irregular warp spacing
    # breaks up specular moire on cushions seen almost edge-on.
    u, v = x*88 + .10*soft, y*88 + .09*noise(28)
    over = .5 + .5*np.sin(np.pi*u)*np.sin(np.pi*v)
    weave = np.cos(tau*v)*over + np.cos(tau*u)*(1-over)
    yarn = weave*.7 + .14*grain + .055*soft
    finish("upholstery", 232 + 20*yarn + 6*mottle,
           .56*yarn, 201 - 22*yarn + 7*grain, 0., 241+13*yarn)

    # Satin enamel over a rolled aluminium backing. Variations in polish
    # change the highlight more than the diffuse pigment.
    stipple = noise(155)
    streak = noise(15)
    buff = .6*soft + .4*streak
    finish("enamel", 240 + 5*buff + 3*grain + 2*mottle,
           .061*stipple + .045*grain + .08*soft, 108 + 18*buff + 11*grain,
           10 + 5*stipple, 249 + 3*grain)

    # Counter-sloped tread blocks with polished crowns and recessed valleys.
    u, v = x*8, y*16
    side = np.where((v.astype(int) % 2) == 0, 1., -1.)
    l, w = abs((u % 1)-.5), abs(((v+side*.58*((u%1)-.5)) % 1)-.5)
    mask = np.clip(np.minimum(.44-l, .30-w)*11, 0., 1.)
    mask = mask*mask*(3-2*mask)
    groove = (1-mask)
    finish("tread", 235 - 31*groove + 6*soft + 8*grain,
           .72*mask + .10*grain + .04*stipple, 138 + 42*groove + 12*soft,
           15 + 6*grain, 254 - 36*groove)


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
            x, y, z = (pos/scale + origin).T
            exhaust = np.clip((z-29.)/9., 0., 1.)**2
            exhaust *= np.clip((np.abs(x)-3.)/4., 0., 1.)
            exhaust *= .75 + .18*np.cos(x*3.2 + y*.38) + .07*np.cos(x*7.27)
            tint[:,:3] *= 1-.49*occ[:,None]/8.
            tint[:,:3] *= 1-exhaust[:,None]*np.array([.49,.54,.56])
        else:
            tint[:,:3] *= 1-.64*occ[:,None]/8.
        for j, color in enumerate(tint.round().astype(np.uint8), start):
            b.verts[j] = (*b.verts[j][:3], tuple(color))
