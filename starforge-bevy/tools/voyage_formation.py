"""Bake both distant teammate shells directly from the full airframe.

At 1080p and 60 degrees vertical FOV the 78 m vessel spans about 90 px
at 800 m and 25 px at 3 km. Sample 46 directions at higher resolution
and preserve the surface, lighting and individual markings from the GLB.
The player model and interior are unaffected.
"""
import numpy as np


def directions():
    # Include the axial views for the recessed grilles and thruster cores.
    for axis in np.eye(3):
        yield axis
        yield -axis
    for i in range(20):
        x = (i + 0.5) / 20.
        radius = (1 - x*x)**0.5
        y, z = radius * np.sin(i * 2.399963), radius * np.cos(i * 2.399963)
        yield x, y, z
        yield -x, y, z


def raster(tris, view, size):
    """Return all front-facing samples, including occluded surfaces."""
    depth = np.zeros(size * size)
    up = (0., 1., 0.) if abs(view[1]) < .95 else (1., 0., 0.)
    axis = np.cross(view, up)
    axis /= np.linalg.norm(axis)
    matrix = np.stack((axis, np.cross(view, axis), view)) * (size / 100)
    projected = tris.reshape(-1, 3) @ matrix.T + size * .5
    a, b, c = projected.reshape(-1, 3, 3).transpose(1, 0, 2)
    ab, ac = b - a, c - a
    det = ab[:, 0] * ac[:, 1] - ab[:, 1] * ac[:, 0]

    # Enumerate only pixel centres in front-facing bounding boxes.
    x0, y0 = np.ceil(np.minimum(np.minimum(a, b), c)[:, :2]).astype(int).T
    x1, y1 = np.maximum(np.maximum(a, b), c)[:, :2].astype(int).T
    w, h = x1 - x0 + 1, y1 - y0 + 1
    counts = np.where(det > 1.e-8, w*h, 0)
    tri = np.repeat(np.arange(len(a)), counts)
    k = np.arange(len(tri)) - np.repeat(np.cumsum(counts) - counts, counts)
    x = x0[tri] + k % w[tri]
    y = y0[tri] + k // w[tri]
    dx, dy = x - a[tri, 0], y - a[tri, 1]
    u = (dx * ac[tri, 1] - dy * ac[tri, 0]) / det[tri]
    v = (dy * ab[tri, 0] - dx * ab[tri, 1]) / det[tri]
    valid = (u >= 0) & (v >= 0) & (u + v <= 1.)
    t = tri[valid]
    z = a[t, 2] + u[valid] * ab[t, 2] + v[valid] * ac[t, 2]
    pixel = x[valid] + y[valid] * size
    np.maximum.at(depth, pixel, z)
    return t, pixel, z, depth


def far_shell(samples, solid, lights, group):
    """Choose a surface for each line of sight, then refine its depth.

    A threshold on visible area alone would leave holes between panels,
    particularly at the nozzles. A recessed face can plug many small
    gaps, even if the full-resolution hull completely obscures it.
    """
    face, ray, gap, interior = (np.concatenate(a) for a in zip(*samples))
    # Paint, glazing and the retained lights always draw. Only consider
    # shell faces in front of them, including the lips that mask the lamps.
    fixed = (lights | np.isin(group, (1, 4)))[face]
    limit = np.full(ray.max() + 1, np.inf)
    np.minimum.at(limit, ray[fixed], gap[fixed])
    eligible = solid[face] & (gap < limit[ray])
    face, ray, gap, interior = (a[eligible] for a in (face, ray, gap, interior))

    # Reward closing a hole more than a small change in depth. Keep scoring
    # integral for stable ties. Distances behind the original skin are metres.
    value = 64 + 96 * interior + 192 * np.isfinite(limit[ray])
    value += 18 * (gap < .05) + 12 * (gap < .4) + 8 * (gap < 1.) + 5 * (gap < 3.)
    candidates = np.flatnonzero(solid)
    face = np.searchsorted(candidates, face)
    order = np.argsort(face, kind="stable")
    ray, value = ray[order], value[order]
    starts = np.r_[0, np.bincount(face, minlength=len(candidates)).cumsum()]
    gains = np.bincount(face[order], value, minlength=len(candidates)).astype(np.int32)
    best = np.zeros(len(limit), dtype=np.int32)
    keep = np.zeros_like(solid)
    # Each candidate's gain can only decrease. Re-evaluate just the
    # largest remaining upper bound until it is still the best choice.
    budget = 3900 - int(lights.sum())
    count = 0
    while count < budget:
        i = gains.argmax()
        if gains[i] == 0:
            break
        sl = slice(starts[i], starts[i + 1])
        r = ray[sl]
        old = best[r]
        new = np.maximum(old, value[sl])
        gain = (new - old).sum()
        if gain == gains[i]:
            keep[candidates[i]] = True
            best[r] = new
            gains[i] = 0
            count += 1
        else:
            gains[i] = gain
    return keep


def landing(p, n, c, faces, group):
    """Refit the braces, platform and telescoping rails in their own frames."""
    # Recover connected parts across duplicated normal, colour and UV seams.
    welded, key = np.unique(p, axis=0, return_inverse=True)
    corners = key.ravel()[faces]
    links = np.arange(len(welded))
    while True:
        labels = links[corners]
        low = labels.min(axis=1)
        if (labels == low[:, None]).all():
            break
        np.minimum.at(links, corners, low[:, None])
        links = links[links]
    order = np.argsort(low, kind="stable")
    parts = np.split(order, np.flatnonzero(np.diff(low[order])) + 1)

    # Keep the output of each builder in contiguous runs. A parked ship
    # draws all three together. During deployment each uses its own pivot.
    assemblies = {kind: ([], [], [], []) for kind in (7, 10, 11)}
    pos, normal, colour, indices = assemblies[7]

    def polygon(points, tint):
        a, b, d = points[:3]
        axis = np.cross(b - a, d - a)
        axis /= np.linalg.norm(axis)
        first = len(pos)
        pos.extend(points)
        normal.extend([axis] * len(points))
        colour.extend([tint] * len(points))
        indices.extend((first, first + j, first + j + 1) for j in range(1, len(points) - 1))

    def bridge(start, end, tint, caps=False):
        for i in range(len(start)):
            polygon([start[i - 1], start[i], end[i], end[i - 1]], tint)
        if caps:
            polygon(start[::-1], tint)
            polygon(end, tint)

    def box(lo, hi, tint, cut=0.):
        x, y, z = lo
        u, v, w = hi
        ring = [(x, z), (u, z), (u, w), (x, w)]
        if cut:
            ring = [(x + cut, z), (u - cut, z), (u, z + cut), (u, w - cut),
                    (u - cut, w), (x + cut, w), (x, w - cut), (x, z + cut)]
        top = np.array([(a, v, b) for a, b in ring])
        bottom = np.array([(a, y, b) for a, b in ring])
        bridge(top, bottom, tint, True)

    def shaft(pts, axis, tint, caps=False):
        # A four-sided section with the same average projected width as
        # the original cylinder. Leave the buried ends of struts uncapped.
        ends = np.split(pts[pts[:, axis].argsort()], 2)
        a, b = (end.mean(axis=0) for end in ends)
        u = np.cross(b - a, [0., 0., 1.])
        u /= np.linalg.norm(u)
        v = np.cross(b - a, u)
        v /= np.linalg.norm(v)
        rays = np.array([u + v, v - u, -u - v, u - v]) * (np.pi / 4)
        rings = [mid + rays * np.linalg.norm(end - mid, axis=1).mean()
                 for mid, end in zip((a, b), ends)]
        bridge(*rings, tint, caps)

    # The rectangular V braces share their axis with the round reinforcement.
    # Keep the original girders and fit only the separate hydraulic members.
    beams = []
    for part in parts:
        if group[part[0]] != 7 or len(part) != 12:
            continue
        used, remap = np.unique(faces[part].ravel(), return_inverse=True)
        if np.ptp(p[used, 1]) > 1.5:
            beams.append(p[used].mean(axis=0))
            indices.extend(remap.reshape(-1, 3) + len(pos))
            pos.extend(p[used])
            normal.extend(n[used])
            colour.extend(c[used])
    beams = np.array(beams)

    # Combine each telescoping stack and its guide beam into one upright.
    pos, normal, colour, indices = assemblies[11]
    pistons = np.unique(faces[group == 11])
    fore = p[pistons, 2] < p[pistons, 2].mean()
    for rail in (pistons[fore], pistons[~fore]):
        box(p[rail].min(0), p[rail].max(0), c[rail].mean(0).round())

    for part in parts:
        kind = group[part[0]]
        pos, normal, colour, indices = assemblies[kind]
        pts = welded[np.unique(corners[part])]
        lo, hi = pts.min(0), pts.max(0)
        x, y, z = hi - lo
        tint = c[faces[part]].mean(axis=(0, 1)).round()
        if kind == 7:
            # Dimensions in metres distinguish the long struts and upper
            # accumulator from pipework, then the knee pin and ankle block.
            if (y > 1.8 or (y > 1.5 and hi[1] > -7)) and len(part) > 24:
                if np.linalg.norm(beams - pts.mean(0), axis=1).min() > .01:
                    shaft(pts, 1, tint)
            elif x > 1.5 and .55 < y < 1 and hi[1] < -7:
                shaft(pts, 0, tint, True)
            elif x > 1 and z > 1 and .6 < y < 1:
                box(lo, hi, tint)
            elif z > 3:
                # The load spreader covers five separate pressure pads.
                lo[1] = p[:, 1].min()
                hi[1] += .34
                box(lo, hi, tint, .36)
        elif kind == 10:
            # Thicken the deck to include the tread. Extend each end panel
            # to meet the deck and upper handrail across the removed trim.
            if x > 3 and z > 3:
                hi[1] += .05
                box(lo, hi, tint)
            elif x > .6 and y > .7:
                lo[1] -= .18
                hi[1] += .1
                box(lo, hi, tint)
            elif y > 1.2 or (y > 1 and x < .1 and hi[0] < 11.1):
                box(lo, hi, tint)
            elif x > 2.7 and lo[1] > -9.5:
                shaft(pts, 0, tint)

    return [tuple(map(np.asarray, assembly)) for assembly in assemblies.values()]


def reduce(doc, data, buf, *, port_back, keep_lit=()):
    def read(index):
        acc = doc["accessors"][index]
        view = doc["bufferViews"][acc["bufferView"]]
        dtype = {5126: "<f4", 5123: "<u2", 5125: "<u4", 5121: "u1"}[acc["componentType"]]
        return np.frombuffer(data, dtype=dtype, offset=view["byteOffset"],
                             count=view["byteLength"] // np.dtype(dtype).itemsize).reshape(acc["count"], -1)

    def source(i):
        part = doc["meshes"][0]["primitives"][i]
        attr = part["attributes"]
        return (read(attr["POSITION"]), read(attr["NORMAL"]), read(attr["COLOR_0"]),
                read(part["indices"]).astype(np.int32).reshape(-1, 3))

    def combine(parts):
        p, n, c, faces = zip(*(source(i) for i in parts))
        group = np.repeat(parts, [len(f) for f in faces])
        offsets = np.cumsum([0] + [len(points) for points in p[:-1]], dtype=np.int32)
        indices = np.vstack([f + start for f, start in zip(faces, offsets)])
        return np.vstack(p), np.vstack(n), np.vstack(c), indices, group

    def emit(points, normals, colours, indices, *, parked=None, first=0):
        assert 0 < len(points) < 65535
        assert indices.min() >= 0 and indices.max() < len(points)
        assert np.allclose(np.linalg.norm(normals, axis=1), 1., atol=.0001)

        def stream(name):
            return (parked["attributes"][name], first) if parked else None

        attrs = {"POSITION": buf(points, "VEC3", "<f4", 5126, bounds=True, shared=stream("POSITION")),
                 "NORMAL": buf(normals, "VEC3", "<f4", 5126, shared=stream("NORMAL")),
                 "COLOR_0": buf(colours, "VEC4", "u1", 5121, normalized=True, shared=stream("COLOR_0"))}
        # Local indices of the first part (the feet) still start at zero.
        # Only the small platform and rails need their own rebased indices.
        prefix = (parked["indices"], 0) if parked and first == 0 else None
        return {"attributes": attrs, "indices": buf(indices.ravel(), "SCALAR", "<u2", 5123, shared=prefix)}

    p, n, c, faces, group = combine((0, 1, 2, 3, 4, 5, 13, 14))
    tris = p[faces]
    assert np.linalg.norm(p, axis=1).max() < 49.
    size = 160
    hits = np.zeros(len(faces), dtype=np.int32)
    samples = []
    for i, view in enumerate(directions()):
        t, pixel, z, depth = raster(tris, view, size)
        hits += np.bincount(t[z >= depth[pixel] - .00001], minlength=len(tris))
        # Check both sides of each pixel to distinguish through-holes from
        # a small change at the silhouette. All views have an empty border.
        inside = depth > 0
        for step in (2, -2, 2 * size, -2 * size):
            inside &= np.roll(depth, step) > 0
        samples.append((t, pixel + i * size * size, (depth[pixel] - z) * (100 / size), inside[pixel]))

    area = np.linalg.norm(np.cross(tris[:, 1] - tris[:, 0], tris[:, 2] - tris[:, 0]), axis=1) * .5
    hull = np.isin(group, (0, 2, 3, 13, 14))
    solid = hull & ((area > 1.85) | (hits > 2) | ((group == 0) & (hits > 0)))
    lights = (group == 5) & (hits > 0)
    # A 20 mm edge guide can fall between every sample centre. Preserve
    # both halves of each lit viewport on the UV-free fleet silhouettes.
    if keep_lit:
        lamp_faces = source(5)[3]
        lights[group == 5] |= np.isin(lamp_faces, list(keep_lit)).all(axis=1)
    assert solid.sum() + lights.sum() + 6 < 20_000
    far = far_shell(samples, solid, lights, group)
    # Longitudinal plates and tank walls can be almost edge-on in a
    # sampled view, then open a multi-metre slit as the observer moves.
    far |= (group == 0) & (hits > 0) & (area > 1.85) & (np.ptp(tris[:, :, 2], axis=1) > 10.)
    assert far.sum() + lights.sum() + 6 <= 4_000

    def undercarriage():
        pieces = landing(*combine((7, 10, 11)))
        xyz, normals, colours, faces = zip(*pieces)
        starts = np.cumsum([0] + [len(points) for points in xyz[:-1]])
        indices = np.vstack([part + first for part, first in zip(faces, starts)])
        assert len(indices) < 1200
        parked = emit(np.vstack(xyz), np.vstack(normals), np.vstack(colours), indices)
        yield parked
        for piece, first in zip(pieces, starts):
            yield emit(*piece, parked=parked, first=int(first))

    def part(mask, *, backing=False):
        used, remap = np.unique(faces[mask].ravel(), return_inverse=True)
        if not backing:
            return emit(p[used], n[used], c[used], remap)
        # The reduced ships have no cabin. Their subpixel pressure ribs
        # can vanish independently, leaving slits between the three panes.
        # Close only the proxy, inboard of even the swept-back side panes.
        cap = np.array([(0,i,i+1) for i in range(1,7)]) + len(used)
        return emit(np.vstack((p[used],port_back)),
                    np.vstack((n[used],np.tile((-1.,0.,0.),(8,1)))),
                    np.vstack((c[used],np.tile((4,6,8,255),(8,1)))),
                    np.vstack((remap.reshape(-1,3),cap)))

    # Keep the lamp footprints identical through the second fade. Both
    # primitives can reference the same accessors. Markings, opaque glazing
    # and the independently animated plume retain every original vertex.
    mid = part(solid, backing=True)
    lamps = part(lights)
    return [mid, lamps, part(far, backing=True), lamps, emit(*source(1)), emit(*source(4)),
            emit(*source(8)), *undercarriage()]
