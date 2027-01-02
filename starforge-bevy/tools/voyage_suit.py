"""Generate the articulated Sol survey suit in metres, Y up, -Z forward.

Run with Python 3, NumPy and Pillow. Equipment stencils use DejaVu Sans
Bold. Set VOYAGE_FONT to its location if not on the font path.
Functional reference for the hard upper torso, pressure
envelope and life support pack (no NASA imagery or geometry is included):
https://www.nasa.gov/centers-and-facilities/johnson/spacewalk-spacesuit-basics/
The game loads the baked GLB and has no generator dependencies.
"""

import io
import json
import math
import os
import struct
import sys
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw, ImageFont

ROOT = Path(__file__).resolve().parents[1]
OUTPUT = ROOT / "assets/voyage/suit/sol.glb"
V = np.array
X, Y, Z = np.eye(3)
PI = math.pi
sin, cos = np.sin, np.cos

# One skin, with one batch per surface response. Only the livery material is
# replaced with the player's chosen colour. Names and indices match suit.rs.
CLOTH, TRIM, SHELL, METAL, GLASS, LABEL, LED = range(7)
# Neutral values are display sRGB. The vertex stream is linear.
CERAMIC = 0x989E9F
TITANIUM = 0x787F82
ICE = 0xC8C8BC
CANVAS = 0x495058
KHAKI = 0x666158
GREY = 0x4F5456
CARBON = 0x262930
RUBBER = 0x16191D
STEEL = 0x707578
ALLOY = 0xC1C1B7
COPPER = 0x956E50
AMBER = 0xB78B49
WHITE = 0xFFFFFF
HIPS, BODY, HEAD = 0, 1, 2
BONES = [("Pelvis", (0, 0.954, 0)), ("Thorax", (0, 1.081, 0)), ("Helmet", (0, 1.566, 0))]
for s in [-1, 1]:
    for name, x, y, z in [
        ("Humerus", 0.206, 1.455, 0),
        ("Elbow", 0.265, 1.142, 0.009),
        ("Palm", 0.292, 0.882, -0.076),
        ("Femur", 0.094, 0.954, 0),
        ("Knee", 0.106, 0.527, -0.039),
        ("Boot", 0.116, 0.095, 0),
    ]:
        BONES.append((name + (" L" if s < 0 else " R"), (s * x, y, z)))


def unit(a):
    return a / np.maximum(np.linalg.norm(a, axis=-1, keepdims=True), 1e-13)


def spin(axis, angle):
    x, y, z = unit(V(axis, float))
    skew = V([[0, -z, y], [z, 0, -x], [-y, x, 0]])
    return np.eye(3) + np.sin(angle) * skew + (1 - np.cos(angle)) * skew @ skew


def linear(rgb):
    c = V([(rgb >> (8 * n)) & 255 for n in (2, 1, 0)]) / 255.0
    return np.where(c < 0.04045, c / 12.92, ((c + 0.055) / 1.055) ** 2.4)


def signpow(a, k):
    return np.sign(a) * np.abs(a) ** k


def blend_weights(height, blend):
    """Use the same transition on the garment and its sewn accessories."""
    if blend is None:
        return None
    other, lo, hi = blend
    t = np.clip((height - lo) / (hi - lo), 0.0, 1.0)
    # Strong easing concentrates the bend in the middle of a short
    # sleeve, folding the inner seam over itself. Keep most of the weight
    # ramp linear, with 12% smoothstep to ease into the cuffs.
    return other, t + 0.12 * t * (1 - t) * (2 * t - 1)


def plain_weave(uv):
    """Keep ordinary cloth clear of the stitched selvedge at integer U."""
    u = uv[..., 0]
    u -= (u.min() + u.max()) * 0.5
    u *= min(1.0, 0.87 / max(np.ptp(u), 1e-9))
    u += 0.5


class Part:
    def __init__(self, fabric=False):
        self.fabric = fabric
        self.blocks = []
        self.indices = []
        self.n = 0

    def grid(self, xyz, rgb, joint, uv=None, loop=True, caps=False, shade=1.0, secondary=None):
        rows, cols, _ = xyz.shape
        along, around = np.gradient(xyz, axis=(0, 1))
        if loop:
            around[:, 0] = around[:, -1] = xyz[:, 1] - xyz[:, -2]
        normals = unit(np.cross(along, around))
        if uv is None:
            # Map by edge length in metres, so scratches keep the same
            # size around elbows and on a large chest plate.
            width = np.linalg.norm(np.diff(xyz, axis=1), axis=-1).mean(axis=0)
            height = np.linalg.norm(np.diff(xyz, axis=0), axis=-1).mean(axis=1)
            uv = np.stack(np.meshgrid(np.r_[0.0, width.cumsum()], np.r_[0.0, height.cumsum()]), axis=-1) * 3.8
            uv += np.array([0.327, 0.119]) * len(self.blocks)
            if self.fabric:
                plain_weave(uv)
        color = np.broadcast_to(linear(rgb), xyz.shape) * np.asarray(shade)[..., None]
        joints = np.zeros((rows, cols, 4), dtype=np.uint8)
        weights = np.zeros_like(joints, dtype=float)
        joints[:, :, 0] = joint
        weights[:, :, 0] = 1
        if secondary is not None:
            j, w = secondary
            weights[:, :, 1] = w
            weights[:, :, 0] = 1.0 - w
            joints[:, :, 1] = j
        block = [a.reshape(-1, a.shape[-1]) for a in (xyz, normals, color, uv, joints, weights)]
        idx = np.arange(rows * cols).reshape((rows, cols))
        base = idx[:-1, :-1].flatten()
        triangles = np.concatenate([base[:, None] + [0, cols, cols + 1], base[:, None] + [0, cols + 1, 1]])
        if caps:
            for end in [0, -1]:
                rings = idx[end, :-1]
                cap = [a[rings].copy() for a in block]
                norm = unit((xyz[end] - xyz[1 if end == 0 else -2]).mean(axis=0))
                cap[1][:] = norm
                ax = np.argmax(np.abs(norm))
                cap[3] = np.delete(cap[0], ax, axis=1) * 3.8 + 0.27 * len(self.blocks)
                if self.fabric:
                    plain_weave(cap[3])
                # Close each ring around a centre sample. A boundary fan
                # would produce zero-area triangles on coplanar support loops.
                for k, a in enumerate(cap):
                    middle = a[0] if k == 4 else a.mean(axis=0)
                    if k == 2:
                        middle *= 0.90
                    cap[k] = np.vstack([a, middle])
                fan = V([[len(rings), n, (n + 1) % len(rings)] for n in range(len(rings))])
                if end == -1:
                    fan = fan[:, ::-1]
                triangles = np.concatenate([triangles, fan + len(block[0])])
                block = [np.concatenate([a, b]) for a, b in zip(block, cap)]
        self.indices.append(triangles + self.n)
        self.n += len(block[0])
        self.blocks.append(block)


parts = [Part(i == CLOTH) for i in range(7)]


def pipe(j, material, rgb, points, radius, n=16, closed=True, reference=None, secondary=None):
    """Parallel transport around the conduit centreline, including its bends."""
    points = V(points, float)
    axis = unit(np.gradient(points, axis=0))
    if reference is None:
        reference = X if abs(axis[0, 0]) < 0.9 else Y
    side = []
    v = reference
    for direction in axis:
        v = unit(v - v.dot(direction) * direction)
        side.append(v)
    side = V(side)
    across = np.cross(side, axis)
    a = np.linspace(-PI, PI, n + 1)[None, :, None]
    radial = side[:, None] * sin(a) - across[:, None] * cos(a)
    xyz = points[:, None] + radial * V(radius)[..., None, None]
    parts[material].grid(xyz, rgb, j, caps=closed, secondary=secondary)


def barrel(j, mat, rgb, p, axis, r, length, bevel=None, n=20):
    h = length / 2
    b = min(h * 0.46, r * 0.14) if bevel is None else bevel
    steps = V([-h, -h + b, h - b, h]) if b else V([-h, h])
    radii = [r - b, r, r, r - b] if b else r
    pipe(j, mat, rgb, V(p) + steps[:, None] * unit(V(axis)), radii, n)


def bezier(control, segments):
    t = np.linspace(0, 1, segments + 1)[:, None]
    a, b, c, d = V(control)
    return (1 - t) ** 3 * a + 3 * t * (1 - t) ** 2 * b + 3 * t * t * (1 - t) * c + t**3 * d


def lead(j, mat, rgb, control, radius, segments=18, ribs=False, n=9):
    path = bezier(control, segments)
    r = radius * (0.955 + 0.085 * cos(PI * np.arange(segments + 1))) if ribs else radius
    pipe(j, mat, rgb, path, r, n, closed=False)


def dome(j, mat, rgb, p, size, n=18, m=10, rot=None, power=1.0):
    u, v = np.meshgrid(np.linspace(-PI, PI, n + 1), np.linspace(-1.558, 1.558, m + 1))
    shape = np.stack([cos(v) * sin(u), sin(v), -cos(v) * cos(u)], axis=-1)
    xyz = signpow(shape, power) * size
    if rot is not None:
        xyz = xyz @ rot.T
    parts[mat].grid(xyz + p, rgb, j, caps=True)


def case(j, mat, rgb, p, size, b=0.006, rot=None, corners=2):
    """Bevel a rounded rectangle around all twelve edges."""
    hx, hy, hz = V(size) * 0.5
    # Small lamp lenses, paint inserts and stamped slots only need the
    # six flat faces. Split vertices retain the hard edges under lighting.
    if mat in (LED, TRIM) or min(size) <= 0.003:
        axes = np.diag([hx, hy, hz])
        if rot is not None:
            axes = axes @ rot.T
        for i, a in enumerate(axes):
            u, v = axes[(i + 1) % 3], axes[(i + 2) % 3]
            face = V([[-u - v, -u + v], [u - v, u + v]])
            parts[mat].grid(p + a + face, rgb, j, loop=False)
            parts[mat].grid(p - a + face[::-1], rgb, j, loop=False)
        return
    b = min(b, hx * 0.86, hy * 0.86, hz * 0.86)
    # One chamfer is enough for the smallest switches and fasteners.
    if b <= 0.002:
        corners = 1
    # Extrude along local +Z. Progress from +X to -Y around the face.
    shape = []
    for i, (x, y) in enumerate([(1, -1), (-1, -1), (-1, 1), (1, 1)]):
        for angle in np.linspace(-i * PI * 0.5, -(i + 1) * PI * 0.5, corners + 1):
            shape.append((x * (hx - b), y * (hy - b), cos(angle), sin(angle)))
    x, y, c, s = V(shape + shape[:1]).T
    sections = []
    for z, r in [(-hz, 0.16 * b), (-hz + 0.82 * b, b), (hz - 0.82 * b, b), (hz, 0.16 * b)]:
        sections.append(np.stack([x + r * c, y + r * s, np.full_like(x, z)], axis=-1))
    xyz = V(sections)
    if rot is not None:
        xyz = xyz @ rot.T
    parts[mat].grid(xyz + p, rgb, j, caps=True)


def cloth(j, profile, seed, folds, n=36, length=42, mat=CLOTH, color=CANVAS, exponent=0.91, blend=None):
    """A shaped pressure bladder with bias pleats and compression creases.
    Sections specify height, transverse radius, depth, X centre, Z centre.
    Each fold gives height, half-width, amplitude, phase tilt and azimuth.
    """
    h, width, deep, xc, zc = V(profile).T
    u, v = np.meshgrid(np.linspace(-PI, PI, n + 1), np.linspace(0.0, 1.0, length + 1))
    t = v * (h[-1] - h[0]) + h[0]
    rx, rz, cx, cz = [np.interp(t, h, col) for col in (width, deep, xc, zc)]
    delta = np.zeros_like(u)
    for y, w, a, slope, phase in folds:
        d = (t - y + slope * sin(u + phase) + 0.004 * cos(3 * u + y * 61 + seed)) / w
        bias = 0.49 + 0.51 * cos(u - phase)
        delta += a * bias * (np.exp(-d * d) - 0.73 * np.exp(-2.1 * (d - 0.98) ** 2))
        delta -= 0.42 * a * bias * np.exp(-3.8 * (d + 1.33) ** 2)
    # Tensile ridges run along the bias. Local compression pleats collect
    # near each suit bearing, with a shallow cord seam down the sides.
    delta += 0.0019 * sin(9 * u + 2.3 * cos(9 * t + seed)) * cos(12 * t + seed) + 0.0013 * sin(
        17 * u - 16 * t + seed
    )
    bias_angle = u + 0.12 * sin(t * 14)
    seam = np.exp(-145 * cos(bias_angle) ** 2)
    delta += 0.002 * seam
    # Fold pairs splay out at the fasteners. Keep each pucker local to
    # its patch so it cannot print through onto the back of the limb.
    if length >= 32:
        for i in range(5):
            origin = h[0] + (0.16 + 0.161 * i) * (h[-1] - h[0])
            angle = seed * 3.7 + i * 2.83
            q = np.arctan2(sin(u - angle), cos(u - angle))
            for rake in (-0.019, 0.042):
                d = (t - origin - rake * q) / 0.009
                delta += 0.008 * np.exp(-2.2 * q * q) * (np.exp(-d * d) - 0.62 * np.exp(-((d - 1.42) ** 2)))
    delta *= np.minimum(1.0, np.minimum(v, 1.0 - v) * 10)
    xyz = np.stack(
        [cx + (rx + delta) * signpow(sin(u), exponent), t, cz - (rz + delta) * signpow(cos(u), exponent)], axis=-1
    )
    # Two half-patterns meet on the sides. Integer U follows the raised
    # bias seam, and 200 mm of V gives the same stitch pitch on every limb.
    uv = np.stack([bias_angle / PI + 0.5, t * 5.0], axis=-1)
    # Darken recessed portions of folds rather than baking directional light.
    # Bias-cut dyed reinforcement on the outer seams and rear panels.
    patch = 0.18 * (cos(u - 0.27 * cos(t * 12.0 + seed)) < 0.09)
    shade = np.clip(0.91 + delta * 19 - 0.29 * seam - patch, 0.35, 1.12)
    parts[mat].grid(xyz, color, j, uv, caps=True, shade=shade, secondary=blend_weights(t, blend))


def label(j, row, p, w, h, rot=None):
    x, y = np.meshgrid([-0.5, 0.5], [-0.5, 0.5])
    xyz = np.stack([x * w, y * h, x * 0], axis=-1)
    if rot is not None:
        xyz = xyz @ rot.T
    # The two slim service stencils share rows with the badges.
    y0, height = {4: (512, 64), 6: (768, 72), 8: (576, 64), 9: (840, 56)}.get(row, (row * 128, 128))
    uv = np.stack([0.50 - x * 0.988, (y0 + height * (0.5 - y * 0.94)) / 1024], axis=-1)
    parts[LABEL].grid(xyz + p, WHITE, j, uv, loop=False)


def plate(j, mat, color, p, outline, depth=0.014, rot=None, bevel=0.003, side=1):
    """Bevel the perimeter of an arbitrary convex armour panel, face to -Z."""
    xy = V(outline, float) / 1000.0
    xy[:, 0] *= side
    a = np.roll(xy, -1, axis=0)
    if np.sum(xy[:, 0] * a[:, 1] - xy[:, 1] * a[:, 0]) > 0:
        xy = xy[::-1]
    edge = unit(np.roll(xy, -1, axis=0) - xy)
    inward = np.stack([edge[:, 1], -edge[:, 0]], axis=-1)
    before = np.roll(inward, 1, axis=0)
    inside = (inward + before) / (1.0 + (inward * before).sum(axis=1))[:, None].clip(0.44)
    # Support loops keep each long machined edge flat up to the chamfer.
    v = np.stack(
        [xy, xy * 0.93 + np.roll(xy, -1, axis=0) * 0.07, xy * 0.07 + np.roll(xy, -1, axis=0) * 0.93], axis=1
    )
    i = np.stack(
        [
            inside,
            0.93 * inside + 0.07 * np.roll(inside, -1, axis=0),
            0.07 * inside + 0.93 * np.roll(inside, -1, axis=0),
        ],
        axis=1,
    )
    b = min(bevel, depth * 0.38)
    rows = []
    for inset, z in [(b, 0.0), (0.0, b), (0.0, depth - b), (b, depth)]:
        verts = (v + inset * i).reshape(-1, 2)
        verts = np.vstack([verts, verts[:1]])
        rows.append(np.column_stack([verts, np.full(len(verts), z)]))
    xyz = V(rows)
    if rot is not None:
        xyz = xyz @ rot.T
    parts[mat].grid(xyz + p, color, j, caps=True, shade=V([1.08, 1.3, 0.8, 0.64])[:, None])


def strap(j, path, w, color=GREY, axis=X, blend=None):
    """Flat nylon webbing with a rib along both bound edges."""
    path = V(path, float)
    line = unit(np.gradient(path, axis=0))
    across = unit(axis - line * (line @ axis)[:, None])
    normal = np.cross(line, across)
    section = np.linspace(-w / 2, w / 2, 7)
    xyz = path[:, None] + across[:, None] * section[None, :, None]
    xyz += normal[:, None] * V([0.001, 0.002, -0.0006, 0.0004, -0.0003, 0.002, 0.001])[None, :, None]
    length = np.linalg.norm(np.diff(path, axis=0), axis=1).cumsum()
    uv = np.stack(np.meshgrid(section * (0.066 / w), np.r_[0, length] * 5.0), axis=-1)
    weights = blend_weights(path[:, 1, None], blend)
    parts[CLOTH].grid(xyz, color, j, uv, loop=False, secondary=weights)
    parts[CLOTH].grid(xyz[:, ::-1] - normal[:, None] * 0.003, color, j, uv, loop=False, secondary=weights)
    for edge in [0, -1]:
        pipe(j, CLOTH, KHAKI, xyz[:, edge], 0.0016, 5, secondary=weights)


def bolt(j, pos, axis=Z, size=0.004):
    barrel(j, METAL, STEEL, pos, axis, size, 0.003, 0, 8)
    barrel(j, SHELL, RUBBER, pos, axis, size * 0.54, 0.0038, 0, 6)


def hinge(s, j, x, radius):
    """Two leaves meet at the joint axis, each rigid on its own limb."""
    _, y, z = BONES[j + 1][1]
    pivot = V([s * x, y, z])
    for side, bone in [(1, j), (-1, j + 1)]:
        rot = spin(Y, -s * PI / 2) @ spin(Z, side * s * 0.15)
        anchor = pivot + side * radius * 1.39 * Y - 0.005 * s * X
        case(bone, SHELL, GREY, anchor, (0.031, 0.058, 0.016), 0.006, rot)
        outside = anchor + rot @ V([0, side * 0.004, -0.008])
        case(bone, METAL, TITANIUM, outside, (0.017, 0.039, 0.004), 0.002, rot)
        case(bone, SHELL, CARBON, outside + rot @ V([0, side * 0.006, -0.002]), (0.005, 0.013, 0.002), 0.001, rot)
    barrel(j + 1, SHELL, CARBON, pivot, X, radius, 0.019, n=16)
    barrel(j + 1, METAL, STEEL, pivot + 0.01 * s * X, X, radius * 0.82, 0.007, n=16)
    bolt(j + 1, pivot + 0.014 * s * X, X, 0.011)


def band(j, mat, color, p, radii, h, tilt=0.0, shape=0.89, n=24):
    t = np.linspace(-PI, PI, n + 1)
    outline = np.stack(
        [signpow(sin(t), shape) * radii[0], np.zeros_like(t), -signpow(cos(t), shape) * radii[1]], axis=-1
    )
    xyz = V([outline * r + y * Y for r, y in [(0.965, -h / 2), (1.0, -h * 0.39), (1.0, h * 0.39), (0.965, h / 2)]])
    uv = None
    if mat == CLOTH:
        extent = np.linalg.norm(np.diff(outline, axis=0), axis=1).sum()
        # Match the ends of the two stitch rows across the wrap.
        v = np.linspace(0, round(extent * 5 * 64) / 64, n + 1)
        uv = np.stack(np.meshgrid([-0.035, -0.027, 0.027, 0.035], v, indexing="ij"), axis=-1)
    parts[mat].grid(xyz @ spin(Z, tilt).T + p, color, j, uv, caps=True)


def arc_panel(j, mat, rgb, s, profile, start, end, n=22, wrap=0.0):
    """Curved greaves and pauldrons. Rows follow compound cross sections."""
    rows = []
    for y, x, z, rx, rz, scale, lip in profile:
        a = np.linspace(-1.0, 1.0, n + 1)
        t = (end + start) * 0.5 + (end - start) * 0.5 * a * scale
        xyz = np.stack([s * (x + rx * sin(t)), y + lip * a * a + wrap * a, z - rz * cos(t)], axis=-1)
        rows.append(xyz[::s])
    xyz = V(rows)
    parts[mat].grid(xyz, rgb, j, loop=False)
    # A narrow return closes the outer edge when viewed along the tangent.
    a, b = np.gradient(xyz, axis=(0, 1))
    back = xyz - 0.009 * unit(np.cross(a, b))
    for edge, inner in [
        (xyz[0], back[0]),
        (xyz[-1, ::-1], back[-1, ::-1]),
        (xyz[::-1, 0], back[::-1, 0]),
        (xyz[:, -1], back[:, -1]),
    ]:
        parts[mat].grid(V([inner, edge]), rgb, j, loop=False, shade=0.52)


def lens(mat, color, angle, top, bottom, grow, n=44, m=12):
    u, v = np.meshgrid(np.linspace(-1.0, 1.0, n + 1), np.linspace(0.0, 1.0, m + 1))
    lon = u * angle * (1.0 - 0.041 * (2 * v - 1) ** 4)
    lat = v * (top - 0.06 * u**4) - (1.0 - v) * (bottom - 0.29 * u**4) + 0.07 * u * u
    xyz = np.stack(
        [(0.128 + grow) * sin(lon) * cos(lat), (0.143 + grow) * sin(lat), -(0.148 + grow) * cos(lon) * cos(lat)],
        axis=-1,
    )
    uv = np.stack([0.5 - 0.5 * u, 1.0 - v], axis=-1)
    xyz += V([0.0, 1.704, -0.018])
    if mat == GLASS:
        parts[mat].grid(xyz, color, HEAD, uv, loop=False)
    else:
        # Gaskets only follow the perimeter. Leave a two-cell return
        # behind the next layer rather than stacking opaque lens centres.
        for rows, cols in [
            (slice(0, 3), slice(None)),
            (slice(-3, None), slice(None)),
            (slice(2, -2), slice(0, 5)),
            (slice(2, -2), slice(-5, None)),
        ]:
            parts[mat].grid(xyz[rows, cols], color, HEAD, uv[rows, cols], loop=False)


def helmet():
    j = HEAD
    dome(j, SHELL, CARBON, (0, 1.706, 0.001), (0.116, 0.137, 0.139), 28, 18, power=0.88)
    # Flared pressure seal and narrow rotating neck bearing.
    for y, r, h, mat, c in [
        (1.535, 0.139, 0.029, CLOTH, CARBON),
        (1.552, 0.144, 0.012, SHELL, RUBBER),
        (1.562, 0.141, 0.009, METAL, TITANIUM),
        (1.571, 0.136, 0.009, METAL, COPPER),
        (1.581, 0.129, 0.012, SHELL, CARBON),
        (1.592, 0.122, 0.014, METAL, STEEL),
    ]:
        band(BODY, mat, c, (0, y, 0), (r, r * 0.93), h, shape=1.0, n=42)
    # Narrow smoked optical stack, perimeter double gasket and titanium reveal.
    lens(SHELL, CARBON, 1.29, 0.535, 0.666, -0.004)
    lens(METAL, STEEL, 1.225, 0.487, 0.596, 0.000)
    lens(SHELL, RUBBER, 1.19, 0.463, 0.561, 0.003)
    lens(GLASS, WHITE, 1.137, 0.417, 0.501, 0.005, 48, 20)
    # Three-piece raised crown with a seam isolating the forward brow.
    for s in (-1, 1):
        a, b = np.meshgrid(np.linspace(0.023, 1.36, 15), np.linspace(-1.07, 1.83, 22))
        pts = np.stack(
            [
                0.127 * signpow(sin(a), 0.94) * s,
                0.144 * signpow(cos(a) * cos(b), 0.88),
                0.153 * signpow(cos(a) * sin(b), 0.89),
            ],
            axis=-1,
        )
        parts[SHELL].grid(pts[:, ::s] + [0, 1.706, 0.001], CERAMIC, j, loop=False)
        pipe(j, METAL, STEEL, pts[:, 0] + [0, 1.706, 0.001], 0.0021, 6)
        pipe(j, SHELL, GREY, pts[0] + [0, 1.706, 0.001], 0.0045, 8)
        # Recessed crown channels, interrupted by transverse locking tabs.
        for strip in (5, 9):
            edge = pts[:, strip].copy()
            edge[:, 1] += 1.706
            edge[:, 2] += 0.001
            pipe(j, METAL, STEEL, edge[3:19], 0.0015, 5)
            pipe(j, SHELL, CARBON, edge[8:12], 0.0026, 6)
        pipe(j, METAL, STEEL, pts[5] + [0, 1.706, 0.001], 0.0016, 5)
        # Earpiece centred on a serviceable hinge, not a disc outside the shell.
        rot = spin(Y, -s * 1.52)
        c = V([0.128 * s, 1.688, 0.016])
        plate(
            j,
            SHELL,
            CARBON,
            c,
            [(-54, 54), (-23, 76), (39, 63), (62, 30), (59, -25), (36, -53), (-7, -64), (-52, -22)],
            0.027,
            rot,
            0.005,
            s,
        )
        plate(
            j,
            SHELL,
            TITANIUM,
            c + rot @ (-0.006 * Z),
            [(-49, 19), (-27, 55), (34, 54), (50, 33), (44, -19), (6, -29), (-36, -12)],
            0.008,
            rot,
            0.002,
            s,
        )
        for dx, r, col in [
            (0.0, 0.025, CARBON),
            (0.006, 0.021, ALLOY),
            (0.009, 0.017, STEEL),
            (0.011, 0.012, CARBON),
        ]:
            barrel(j, METAL, col, c + [s * (0.007 + dx), 0.013, -0.014], X, r, 0.006, n=20)
        for h in range(4):
            case(
                j,
                SHELL,
                RUBBER,
                c + [0.007 * s, -0.003 + h * 0.008, 0.043],
                (0.007, 0.004, 0.031),
                0.001,
                spin(X, 0.12),
            )
        # Cheek flange sweeps from the gasket down to the breathing manifold.
        rot = spin(Y, -s * 0.77)
        c = V([0.094 * s, 1.631, -0.108])
        plate(
            j,
            SHELL,
            CARBON,
            c,
            [(-56, -2), (-35, 27), (40, 49), (63, 40), (61, 1), (35, -27), (-15, -45), (-46, -41)],
            0.034,
            rot,
            0.006,
            s,
        )
        plate(
            j,
            SHELL,
            CERAMIC,
            c + rot @ (-0.005 * Z),
            [(-41, -8), (-20, 16), (41, 34), (51, 24), (36, 0), (-8, -34), (-39, -30)],
            0.008,
            rot,
            0.002,
            s,
        )
        for i in range(3):
            case(
                j,
                METAL,
                STEEL,
                c + rot @ V([s * (0.016 - i * 0.01), 0.006 - i * 0.004, -0.006]),
                (0.006, 0.021, 0.005),
                0.001,
                rot @ spin(Z, -s * 0.4),
                1,
            )
        bolt(j, c + rot @ V([-0.028 * s, -0.016, -0.006]), rot @ Z, 0.0036)
        # Brow light on one side, environmental camera on the other.
        c = V([s * 0.111, 1.769, -0.052])
        rot = spin(Y, -s * 0.32) @ spin(Z, -0.37 * s)
        case(j, SHELL, RUBBER, c, (0.032, 0.047, 0.085), 0.006, rot)
        case(j, METAL, STEEL, c + rot @ V([0, 0.002, 0.004]), (0.036, 0.04, 0.069), 0.004, rot)
        if s == 1:
            for offset in [-0.008, 0.008]:
                case(j, LED, ICE, c + rot @ V([0, offset, -0.043]), (0.024, 0.007, 0.004), 0.001, rot)
        else:
            for z, r, color, material in [
                (-0.044, 0.014, STEEL, METAL),
                (-0.047, 0.011, RUBBER, SHELL),
                (-0.049, 0.008, 0x377888, METAL),
            ]:
                barrel(j, material, color, c + rot @ (z * Z), rot @ Z, r, 0.004, n=14)
    # Pressure-seal skirts extend to the neck socket under the jaw.
    band(j, SHELL, CARBON, (0, 1.618, 0), (0.112, 0.116), 0.072, n=32)
    for y, r in [(1.599, 0.119), (1.606, 0.117)]:
        band(j, METAL, GREY, (0, y, 0), (r, r), 0.005, n=32)
    # Low chin grille, angled latch, four retaining screws.
    plate(
        j,
        SHELL,
        GREY,
        (0, 1.616, -0.152),
        [(-55, 7), (-41, 19), (41, 19), (55, 7), (45, -25), (27, -35), (-27, -35), (-45, -25)],
        0.048,
        bevel=0.005,
    )
    plate(j, METAL, CARBON, (0, 1.616, -0.157), [(-40, 10), (40, 10), (31, -21), (-31, -21)], 0.008)
    for i in range(5):
        case(
            j,
            METAL,
            STEEL,
            (0, 1.626 - i * 0.006, -0.158),
            (0.074 - i * 0.004, 0.002, 0.003),
            0.0006,
            spin(X, 0.32),
            1,
        )
    for s in (-1, 1):
        for y in (1.6, 1.618):
            bolt(j, (0.044 * s, y, -0.153), size=0.003)
    rear = spin(Y, PI)
    plate(
        j,
        SHELL,
        GREY,
        (0, 1.685, 0.146),
        [(-66, 10), (-41, 40), (41, 40), (66, 10), (46, -51), (-46, -51)],
        0.036,
        rear,
    )
    case(j, SHELL, RUBBER, (0, 1.688, 0.149), (0.084, 0.044, 0.011))
    label(j, 4, (0, 1.689, 0.155), 0.079, 0.021, rear)
    # Flanking vent slits leave the central service label unobstructed.
    for side in (-1, 1):
        for row in range(4):
            pos = (side * (0.048 + row * 0.001), 1.673 + 0.006 * row, 0.147)
            case(j, SHELL, RUBBER, pos, (0.011, 0.0035, 0.004), 0.001, corners=1)
            case(j, METAL, STEEL, V(pos) + 0.002 * Z, (0.01, 0.0016, 0.002), 0.0004, spin(X, 0.51), 1)
    for x in [-0.029, -0.02]:
        case(j, LED, WHITE, (x, 1.673, 0.155), (0.006, 0.002, 0.002))
    case(j, METAL, STEEL, (0, 1.615, 0.128), (0.077, 0.033, 0.026))
    case(j, SHELL, CARBON, (0, 1.613, 0.142), (0.049, 0.028, 0.009))


def backpack():
    # Compact layered PLSS. Slim oxygen vessels sit in cradles around the
    # central heat exchanger, inside the shoulder silhouette.
    j = BODY
    rear = spin(Y, PI)
    plate(
        j,
        SHELL,
        CARBON,
        (0, 1.313, 0.205),
        [(-157, 132), (-108, 206), (105, 206), (157, 140), (157, -115), (88, -194), (-88, -194), (-157, -115)],
        0.135,
        rear,
        0.012,
    )
    plate(
        j,
        SHELL,
        GREY,
        (0, 1.323, 0.262),
        [(-106, 156), (-80, 184), (80, 184), (106, 156), (106, -144), (65, -193), (-65, -193), (-106, -144)],
        0.095,
        rear,
        0.011,
    )
    plate(
        j,
        SHELL,
        CARBON,
        (0, 1.33, 0.276),
        [(-98, 137), (-62, 168), (62, 168), (98, 137), (92, -134), (49, -163), (-49, -163), (-92, -134)],
        0.035,
        rear,
        0.007,
    )
    plate(
        j,
        SHELL,
        CERAMIC,
        (0, 1.424, 0.289),
        [(-91, 29), (-58, 68), (58, 68), (91, 26), (85, -28), (57, -55), (-57, -55), (-85, -30)],
        0.043,
        rear,
        0.006,
    )
    plate(j, METAL, GREY, (0, 1.413, 0.295), [(-70, 22), (70, 22), (52, -26), (-52, -26)], 0.009, rear)
    label(j, 0, (0, 1.417, 0.2958), 0.116, 0.027, rear)
    # Captive service door, its piano hinge, and a positive lock indicator
    # above the radiator. Keep the outboard nozzle and tether seats free.
    case(j, SHELL, TITANIUM, (0, 1.461, 0.289), (0.111, 0.036, 0.009), 0.004)
    label(j, 8, (0, 1.46, 0.294), 0.096, 0.016, rear)
    barrel(j, METAL, STEEL, (0, 1.478, 0.293), X, 0.004, 0.082, n=8)
    for side in (-1, 1):
        barrel(j, METAL, ALLOY, (0.025 * side, 1.478, 0.293), X, 0.0048, 0.021, n=8)
    case(j, SHELL, RUBBER, (0, 1.316, 0.281), (0.15, 0.093, 0.019))
    for i in range(9):
        case(j, METAL, STEEL, (0, 1.277 + i * 0.0095, 0.289), (0.136, 0.004, 0.016), 0.001, spin(X, 0.48), 1)
    for x in (-0.047, 0.047):
        # Stand-off rails protect the fins when the pack rests on a deck.
        case(j, SHELL, GREY, (x, 1.316, 0.296), (0.007, 0.099, 0.008), 0.002)
        for y in (1.274, 1.358):
            case(j, METAL, ALLOY, (x, y, 0.298), (0.01, 0.006, 0.005), 0.001)
    plate(
        j,
        SHELL,
        TITANIUM,
        (0, 1.209, 0.291),
        [(-84, 52), (84, 52), (70, -15), (42, -52), (-42, -52), (-70, -15)],
        0.021,
        rear,
        0.006,
    )
    plate(
        j,
        SHELL,
        CARBON,
        (0, 1.21, 0.297),
        [(-59, 38), (59, 38), (50, -11), (28, -34), (-28, -34), (-50, -11)],
        0.012,
        rear,
    )
    label(j, 2, (0, 1.223, 0.298), 0.093, 0.024, rear)
    for s in [-1, 1]:
        x = 0.124 * s
        # Swing-down radiator latches: a steel tongue, recessed detent and
        # a red witness mark which is only aligned on a closed latch.
        latch = V([s * 0.064, 1.414, 0.295])
        case(j, SHELL, CARBON, latch, (0.014, 0.039, 0.004), 0.001)
        case(j, METAL, ALLOY, latch + 0.003 * Z, (0.009, 0.027, 0.005), 0.001)
        barrel(j, METAL, STEEL, latch + 0.013 * Y + 0.004 * Z, X, 0.0035, 0.018, n=10)
        case(j, SHELL, 0xC66534, latch - 0.006 * Y + 0.006 * Z, (0.008, 0.004, 0.002), 0.0005)
        # Pressure tanks sit forward of the 22 mm nozzle lips. Leave a
        # tolerance at the rounded shoulders, including across each facet.
        depth = 0.206
        barrel(j, METAL, TITANIUM, (x, 1.325, depth), Y, 0.036, 0.283, n=20)
        for y in [1.194, 1.457]:
            dome(j, METAL, STEEL, (x, y, depth), (0.036, 0.034, 0.036), 14, 6)
        for y in (1.234, 1.329, 1.426):
            barrel(j, CLOTH, CARBON, (x, y, depth), Y, 0.038, 0.028, n=22)
            case(j, METAL, STEEL, (x, y, depth + 0.04), (0.038, 0.021, 0.011), 0.002)
        for y, r, color in [(1.172, 0.024, STEEL), (1.16, 0.021, COPPER), (1.149, 0.015, STEEL)]:
            barrel(j, METAL, color, (x, y, depth), Y, r, 0.014, n=14)
        lead(
            j,
            SHELL,
            RUBBER,
            [(x, 1.145, depth), (x, 1.073, 0.219), (0.068 * s, 1.084, 0.265), (0.059 * s, 1.174, 0.26)],
            0.013,
            28,
            True,
        )
        # Recess the shoulder of the service cover inside the runtime
        # pack's vertical and canted nozzle lips (eva_kit::propulsion_pack).
        rot = spin(Y, PI + s * 0.74)
        c = V([s * 0.152, 1.342, 0.23])
        plate(j, SHELL, TITANIUM, c, [(-23, 104), (6, 124), (23, 92), (22, -76), (3, -113), (-23, -84)], 0.025, rot)
        case(j, SHELL, CARBON, c + rot @ V([0.0, 0.0, -0.002]), (0.013, 0.134, 0.009), 0.003, rot)
        case(j, TRIM, WHITE, c + rot @ V([0.0, 0.046, -0.008]), (0.009, 0.024, 0.003), 0.001, rot)
        for y in (1.291, 1.365, 1.453):
            bolt(j, (0.076 * s, y, 0.29), size=0.0045)
        case(j, METAL, STEEL, (s * 0.091, 1.315, 0.277), (0.009, 0.127, 0.017), 0.003)
        case(j, LED, WHITE, (s * 0.091, 1.344, 0.287), (0.003, 0.039, 0.002), 0.0005)
        for y in (1.184, 1.193):
            case(j, LED, WHITE, (s * 0.016, y, 0.298), (0.021, 0.002, 0.003), 0.0007)
        lead(
            j,
            METAL,
            COPPER,
            [(x, 1.48, 0.208), (x, 1.544, 0.208), (0.066 * s, 1.534, 0.208), (0.066 * s, 1.484, 0.208)],
            0.006,
            15,
        )
    # Tether anchor, short whip aerial and offset comms line.
    pipe(
        j,
        METAL,
        GREY,
        [
            (-0.057, 1.465, 0.238),
            (-0.057, 1.514, 0.238),
            (-0.047, 1.529, 0.238),
            (0.047, 1.529, 0.238),
            (0.057, 1.514, 0.238),
            (0.057, 1.465, 0.238),
        ],
        0.008,
        9,
    )
    for y, r, h, color in [
        (1.48, 0.013, 0.047, CARBON),
        (1.517, 0.007, 0.051, STEEL),
        (1.579, 0.003, 0.117, CARBON),
    ]:
        barrel(j, METAL, color, (-0.129, y, 0.184), Y, r, h, n=10)
    case(j, SHELL, RUBBER, (-0.129, 1.618, 0.184), (0.01, 0.048, 0.008), 0.003)
    lead(
        j,
        SHELL,
        CARBON,
        [(-0.153, 1.416, 0.201), (-0.191, 1.423, 0.189), (-0.184, 1.51, 0.137), (-0.156, 1.49, 0.089)],
        0.01,
        28,
        True,
    )


def pouch(j, p, rot, w, h, depth):
    """Gusset, overlapping flap with edge piping, vertical tape and cinch."""
    c = V(p)

    def loc(x, y, z):
        return c + rot @ V([x * w, y * h, z * depth])

    case(j, CLOTH, CARBON, c, (w, h, depth), 0.011, rot)
    case(j, CLOTH, KHAKI, loc(0, 0, -0.17), (w * 0.94, h * 0.96, depth * 0.93), 0.01, rot)
    case(j, CLOTH, GREY, loc(0, 0.283, -0.634), (w * 0.95, h * 0.36, depth * 0.27), 0.006, rot)
    pipe(
        j,
        CLOTH,
        CANVAS,
        [loc(-0.42, 0.113, -0.77), loc(-0.26, 0.089, -0.77), loc(0.26, 0.089, -0.77), loc(0.42, 0.113, -0.77)],
        0.0018,
        6,
    )
    for x in [-0.275, 0.275] if w > 0.094 else [0.0]:
        strap(
            j,
            [
                loc(x, -0.39, -0.59),
                loc(x, -0.17, -0.66),
                loc(x, 0.025, -0.78),
                loc(x, 0.29, -0.78),
                loc(x, 0.45, -0.72),
                loc(x, 0.49, -0.3),
            ],
            0.017,
            CARBON,
            rot @ X,
        )
        case(j, METAL, STEEL, loc(x, -0.025, -0.792), (0.026, 0.023, 0.006), 0.002, rot)
        case(j, SHELL, CARBON, loc(x, -0.025, -0.865), (0.017, 0.009, 0.003), 0.001, rot)


def torso():
    cloth(
        HIPS,
        [
            (0.838, 0.078, 0.07, 0, 0),
            (0.891, 0.15, 0.102, 0, 0.006),
            (0.947, 0.176, 0.117, 0, 0.009),
            (0.984, 0.173, 0.122, 0, 0.002),
            (1.013, 0.176, 0.128, 0, 0),
            (1.039, 0.169, 0.118, 0, 0),
            (1.073, 0.145, 0.098, 0, 0),
        ],
        2,
        [
            (0.883, 0.014, 0.009, -0.022, 0.63),
            (0.941, 0.013, 0.007, 0.033, 0.27),
            (1.056, 0.009, 0.004, -0.013, 2.41),
        ],
        length=31,
        color=CARBON,
        exponent=0.82,
    )
    j = BODY
    cloth(
        j,
        [
            (1.00, 0.146, 0.107, 0, 0),
            (1.106, 0.145, 0.103, 0, 0),
            (1.186, 0.148, 0.112, 0, -0.001),
            (1.282, 0.17, 0.129, 0, -0.001),
            (1.385, 0.193, 0.135, 0, 0),
            (1.448, 0.21, 0.122, 0, 0),
            (1.485, 0.186, 0.102, 0, 0.002),
            (1.534, 0.106, 0.091, 0, 0),
        ],
        6,
        [
            (1.065, 0.021, 0.011, 0.038, 1.9),
            (1.11, 0.012, 0.009, -0.022, 0.58),
            (1.143, 0.014, 0.013, 0.046, 0.8),
            (1.179, 0.014, 0.011, -0.021, 0.41),
            (1.248, 0.024, 0.012, -0.043, -0.5),
            (1.323, 0.022, 0.012, 0.082, 1.1),
            (1.409, 0.017, 0.008, 0.044, 0.8),
        ],
        n=42,
        length=52,
        color=CANVAS,
        exponent=0.77,
        blend=(HIPS, 1.16, 1.012),
    )
    # The soft waist encloses the swivelling tape root (169 x 121 mm
    # radii at 1.013 m). Four independent load paths allow torso twist.
    for s in (-1, 1):
        strap(
            HIPS,
            [
                (s * 0.029, 1.014, -0.127),
                (s * 0.068, 1.024, -0.124),
                (s * 0.103, 1.036, -0.106),
                (s * 0.134, 1.032, -0.088),
                (s * 0.165, 1.013, -0.062),
                (s * 0.173, 0.992, -0.034),
                (s * 0.181, 0.973, 0.004),
            ],
            0.031,
            GREY,
            Y,
        )
        strap(
            HIPS,
            [
                (s * 0.042, 1.008, 0.125),
                (s * 0.086, 1.024, 0.118),
                (s * 0.117, 1.034, 0.101),
                (s * 0.145, 1.024, 0.087),
                (s * 0.171, 1.003, 0.053),
                (s * 0.179, 0.99, 0.026),
                (s * 0.179, 0.972, 0.001),
            ],
            0.035,
            CANVAS,
            Y,
        )
        rot = spin(Y, PI + s * 0.59) @ spin(Z, -s * 0.18)
        clasp = V([s * 0.104, 1.029, 0.111])
        case(HIPS, METAL, STEEL, clasp, (0.019, 0.042, 0.008), 0.002, rot)
        case(HIPS, CLOTH, CARBON, clasp + rot @ (-0.005 * Z), (0.012, 0.031, 0.004), 0.001, rot)
    plate(
        HIPS,
        METAL,
        TITANIUM,
        (0, 1.014, -0.139),
        [(-45, 23), (29, 23), (43, 9), (43, -22), (-27, -22), (-45, -7)],
        0.021,
    )
    case(HIPS, SHELL, CARBON, (0, 1.014, -0.14), (0.056, 0.032, 0.009))
    case(HIPS, METAL, STEEL, (-0.004, 1.014, -0.147), (0.032, 0.021, 0.007))
    case(HIPS, TRIM, WHITE, (0.022, 1.014, -0.145), (0.006, 0.018, 0.004))
    # A curved clavicle yoke closes the pressure garment into the bearing.
    cloth(
        j,
        [
            (1.408, 0.18, 0.126, 0, 0),
            (1.466, 0.182, 0.132, 0, 0),
            (1.493, 0.161, 0.135, 0, 0),
            (1.524, 0.136, 0.13, 0, 0),
            (1.543, 0.117, 0.116, 0, 0),
        ],
        6,
        [],
        length=12,
        n=36,
        color=CARBON,
    )
    plate(
        j,
        SHELL,
        TITANIUM,
        (0, 1.47, -0.134),
        [(-112, 18), (-68, 53), (68, 53), (112, 18), (19, -56), (-19, -56)],
        0.044,
        bevel=0.005,
    )
    plate(
        j,
        METAL,
        GREY,
        (0, 1.47, -0.14),
        [(-68, 29), (68, 29), (52, 1), (22, -22), (-22, -22), (-52, 1)],
        0.011,
        bevel=0.002,
    )
    case(j, SHELL, RUBBER, (0, 1.478, -0.142), (0.056, 0.024, 0.008))
    case(j, METAL, STEEL, (0, 1.478, -0.147), (0.035, 0.013, 0.005))
    for s in (-1, 1):
        for i in range(3):
            pos = [s * (0.104 + i * 0.011), 1.485 - i * 0.008, -0.124]
            case(j, METAL, STEEL, pos, (0.01, 0.038, 0.034), 0.003, spin(Z, -s * 0.33))
    pouch(HIPS, (0, 1.009, 0.121), spin(Y, PI), 0.112, 0.084, 0.033)
    # Three overlapping articulated abdominal lames. The central raised
    # spine slides under the upper chest when the waist flexes.
    for i in range(3):
        y = 1.11 + i * 0.051
        w = 77 + 9 * i
        p = V([0.0, y, -0.129 - i * 0.008])
        plate(
            j,
            SHELL,
            CARBON,
            p,
            [(-w, 14), (-w + 16, 37), (w - 16, 37), (w, 14), (w - 16, -18), (0, -34), (-w + 16, -18)],
            0.034,
            bevel=0.004,
        )
        plate(
            j,
            SHELL,
            GREY,
            p - 0.005 * Z,
            [(-w + 6, 27), (w - 6, 27), (w - 18, -14), (0, -26), (-w + 18, -14)],
            0.008,
            bevel=0.002,
        )
        for s in (-1, 1):
            case(j, METAL, STEEL, p + [s * 0.039, -0.011, -0.006], (0.045, 0.004, 0.003), 0.001, spin(Z, s * 0.18))
    for s in (-1, 1):
        # Hard upper torso. A break at the deltoid lets the arm rotate
        # underneath the clavicle plate without widening the rib cage.
        rot = spin(Y, -s * 0.315) @ spin(X, -0.12)
        c = V([0.098 * s, 1.365, -0.147])
        outline = [(-85, 91), (-11, 125), (79, 87), (91, 31), (73, -56), (1, -102), (-83, -64)]
        plate(j, SHELL, CARBON, c, outline, 0.063, rot, 0.008, s)
        plate(
            j,
            SHELL,
            CERAMIC,
            c + rot @ (-0.007 * Z),
            [(-75, 82), (0, 114), (65, 83), (80, 30), (65, -31), (-3, -72), (-68, -50)],
            0.017,
            rot,
            0.006,
            s,
        )
        plate(
            j,
            SHELL,
            TITANIUM,
            c + rot @ (-0.013 * Z),
            [(-61, 65), (1, 102), (53, 76), (42, 59), (-41, 32)],
            0.011,
            rot,
            0.003,
            s,
        )
        for h in [-0.023, -0.012]:
            case(
                j,
                METAL,
                GREY,
                c + rot @ V([s * 0.036, h, -0.008]),
                (0.042, 0.004, 0.003),
                0.001,
                rot @ spin(Z, 0.45 * s),
                1,
            )
        for x, y in ((0.062, 0.047), (0.05, -0.032), (-0.045, 0.065)):
            bolt(j, c + rot @ V([x * s, y, -0.009]), rot @ Z)
        # Scapular bridges turn over the shoulder into the pack.
        strap(
            j,
            [
                [s * 0.139, 1.22, -0.086],
                [s * 0.154, 1.295, -0.117],
                [s * 0.165, 1.397, -0.124],
                [s * 0.154, 1.485, -0.096],
                [s * 0.139, 1.517, -0.046],
                [s * 0.136, 1.525, 0.056],
                [s * 0.142, 1.467, 0.127],
                [s * 0.144, 1.335, 0.131],
            ],
            0.037,
            CARBON,
        )
        c = c + rot @ V([s * 0.052, 0.066, -0.018])
        case(j, METAL, STEEL, c, (0.054, 0.055, 0.015), 0.004, rot)
        case(j, CLOTH, CARBON, c + rot @ (-0.01 * Z), (0.034, 0.032, 0.011), 0.002, rot)
        case(j, TRIM, WHITE, c + rot @ (-0.016 * Z), (0.031, 0.005, 0.003), 0.001, rot)
        strap(
            j,
            [
                [s * 0.089, 1.536, -0.088],
                [s * 0.108, 1.505, -0.13],
                [s * 0.086, 1.477, -0.147],
                [s * 0.057, 1.437, -0.17],
                [s * 0.041, 1.402, -0.177],
            ],
            0.029,
            GREY,
        )
        # Tool roll on one hip, two sealed battery pockets opposite.
        if s < 0:
            pouch(HIPS, (-0.14, 0.991, -0.092), spin(Y, 0.77), 0.094, 0.122, 0.048)
        else:
            for k in range(2):
                pouch(
                    HIPS,
                    (0.093 + 0.047 * k, 1.001, -0.11 + 0.025 * k),
                    spin(Y, -0.358 - 0.32 * k),
                    0.045,
                    0.104,
                    0.038,
                )
        # Lockable quick disconnects near the lower edge of the breastplate.
        socket = V([0.113 * s, 1.251, -0.12])
        for z, r, h, mat, color in [
            (0.0, 0.041, 0.04, SHELL, CARBON),
            (-0.022, 0.036, 0.016, METAL, TITANIUM),
            (-0.031, 0.031, 0.01, SHELL, RUBBER),
            (-0.038, 0.025, 0.011, METAL, COPPER if s > 0 else STEEL),
            (-0.048, 0.02, 0.014, METAL, STEEL),
        ]:
            barrel(j, mat, color, socket + z * Z, Z, r, h, n=22)
        # Colour-keyed service ports. Two raised lugs let the operator
        # release the collar with a glove. The hose leaves axially, then
        # turns through a short moulded elbow, without an open pipe end.
        key = 0xB66832 if s > 0 else 0x508694
        for k in (-1, 1):
            finger = socket + V([k * 0.03, 0, -0.037])
            case(j, SHELL, key, finger, (0.009, 0.024, 0.017), 0.002)
            case(j, METAL, ALLOY, finger - 0.009 * Z, (0.005, 0.01, 0.003), 0.001)
        radius = 0.014 if s < 0 else 0.011
        root = socket - 0.048 * Z
        drop = V([s * 0.116, 1.21, -0.196])
        hip = V([s * 0.187, 1.112, 0.019])
        tangent = V([-0.004 * s, -0.006, 0.079])
        elbow = bezier([root, root - 0.025 * Z, drop + 0.023 * Y, drop], 8)
        front = bezier([drop, drop - 0.076 * Y, hip - tangent, hip], 34)
        back = bezier([hip, hip + tangent, [0.162 * s, 1.158, 0.124], [0.144 * s, 1.184, 0.2]], 22)
        tube = np.vstack([elbow[:-1], front[:-1], back])
        ribs = 0.962 + 0.076 * cos(PI * np.arange(len(tube)))
        ribs[:8] = 1.08
        pipe(j, SHELL, CARBON, tube, radius * ribs, 9, closed=False)
        barrel(j, SHELL, key, drop, Y, radius + 0.002, 0.01, n=12)
        if s == 1:
            lead(
                j,
                METAL,
                COPPER,
                [[0.123, 1.245, -0.169], [0.143, 1.103, -0.267], [0.234, 1.131, 0.031], [0.142, 1.209, 0.203]],
                0.004,
                30,
            )
        for y in (1.099, 1.156, 1.204):
            rot = spin(Y, -s * 0.88)
            case(j, CLOTH, CARBON, (s * 0.125, y, -0.068), (0.115, 0.029, 0.02), 0.004, rot)
    # Sternum instrument in a two-step asymmetric recess.
    plate(
        j,
        SHELL,
        CARBON,
        (0, 1.353, -0.175),
        [(-79, 29), (-53, 69), (42, 69), (76, 43), (76, -37), (39, -70), (-51, -70), (-79, -32)],
        0.054,
        bevel=0.006,
    )
    plate(
        j,
        METAL,
        TITANIUM,
        (0, 1.353, -0.184),
        [(-66, 35), (-41, 56), (41, 56), (64, 31), (64, -34), (35, -55), (-42, -55), (-66, -24)],
        0.015,
        bevel=0.004,
    )
    case(j, SHELL, RUBBER, (0, 1.365, -0.185), (0.115, 0.057, 0.012))
    label(j, 1, (0.005, 1.366, -0.1915), 0.091, 0.04)
    label(j, 9, (0, 1.326, -0.185), 0.065, 0.01)
    # Physical controls remain operable if the readout is dark.
    for x in (-0.021, 0.0, 0.021):
        case(j, SHELL, CARBON, (x, 1.312, -0.185), (0.018, 0.014, 0.009), 0.002)
        cap = AMBER if x < 0 else TITANIUM
        case(j, SHELL, cap, (x, 1.312, -0.191), (0.012, 0.009, 0.005), 0.002, spin(X, 0.21))
    for y in [1.348, 1.36, 1.372, 1.384]:
        case(j, LED, WHITE, (-0.049, y, -0.192), (0.006, 0.003, 0.002), 0.0006)
    for x in [-0.049, 0.049]:
        bolt(j, (x, 1.325, -0.184), size=0.004)
    backpack()


def legs(s, j):
    knee, foot = j + 1, j + 2
    hip_blend = (HIPS, 0.814, 0.96)
    # Outer quadriceps and hamstring sizes vary independently along the cut.
    cloth(
        j,
        [
            (0.498, 0.061, 0.064, 0.106 * s, -0.037),
            (0.554, 0.065, 0.073, 0.107 * s, -0.032),
            (0.605, 0.069, 0.077, 0.108 * s, -0.026),
            (0.683, 0.082, 0.089, 0.107 * s, -0.022),
            (0.767, 0.091, 0.103, 0.098 * s, -0.009),
            (0.852, 0.094, 0.11, 0.094 * s, 0),
            (0.913, 0.091, 0.112, 0.089 * s, 0.008),
            (0.967, 0.079, 0.099, 0.084 * s, 0.012),
        ],
        22 + s,
        [
            (0.57, 0.011, 0.007, 0.013, 0.48),
            (0.604, 0.012, 0.011, 0.025, 0.52),
            (0.617, 0.01, -0.009, 0.034, 0.77),
            (0.671, 0.014, 0.006, -0.034, 0.21),
            (0.71, 0.018, 0.009, 0.027, 1.44),
            (0.778, 0.02, 0.01, -0.046, 1.16),
            (0.832, 0.014, 0.012, -0.057, 0.55),
            (0.869, 0.015, 0.01, -0.039, 0.25),
            (0.888, 0.013, 0.009, 0.033, 2.5),
        ],
        length=52,
        n=36,
        blend=hip_blend,
        color=0x52585E,
    )
    for y, x, z, w, d in [(0.682, 0.107, -0.02, 0.088, 0.098), (0.802, 0.098, -0.006, 0.097, 0.116)]:
        band(j, CLOTH, CARBON, (x * s, y, z), (w, d), 0.031, 0.049 * s, n=28)
        for face in (-1, 1):
            rot = spin(Y, -s * 0.31 if face < 0 else PI + s * 0.31)
            p = V([s * (x + 0.025), y, z + face * (d - 0.001)])
            case(j, METAL, STEEL, p, (0.04, 0.026, 0.01), 0.002, rot)
            case(j, CLOTH, CARBON, p + rot @ (-0.005 * Z), (0.028, 0.016, 0.005), 0.001, rot)
    # Match the thigh's hip transition on both suspension tapes. A rigid
    # pelvis attachment leaves the rear tape hanging in midair in a stride.
    strap(
        j,
        [
            (s * 0.055, 0.994, 0.12),
            (s * 0.067, 0.95, 0.128),
            (s * 0.074, 0.914, 0.131),
            (s * 0.082, 0.893, 0.127),
            (s * 0.089, 0.878, 0.121),
            (s * 0.107, 0.839, 0.114),
            (s * 0.123, 0.803, 0.109),
            (s * 0.129, 0.75, 0.094),
            (s * 0.132, 0.721, 0.088),
            (s * 0.134, 0.684, 0.077),
        ],
        0.026,
        CARBON,
        blend=hip_blend,
    )
    strap(
        j,
        [
            (s * 0.132, 0.68, -0.116),
            (s * 0.134, 0.735, -0.121),
            (s * 0.123, 0.802, -0.122),
            (s * 0.107, 0.858, -0.116),
            (s * 0.087, 0.928, -0.11),
            (s * 0.07, 0.964, -0.111),
            (s * 0.064, 0.994, -0.122),
        ],
        0.032,
        GREY,
        spin(Y, -s * 0.23) @ X,
        blend=hip_blend,
    )
    if s < 0:
        pouch(j, (-0.194, 0.75, -0.048), spin(Y, 1.18), 0.122, 0.172, 0.051)
    else:
        rot = spin(Y, -1.23)
        pos = V([0.211, 0.742, -0.043])
        plate(
            j, SHELL, CARBON, pos, [(-49, 88), (46, 88), (53, -56), (22, -94), (-31, -89), (-53, -47)], 0.038, rot
        )
        plate(
            j,
            SHELL,
            GREY,
            pos + rot @ (-0.006 * Z),
            [(-42, 79), (37, 79), (41, -51), (21, -78), (-28, -74), (-41, -42)],
            0.013,
            rot,
        )
        for k in range(3):
            case(j, METAL, STEEL, pos + rot @ V([0, 0.001 - 0.015 * k, -0.009]), (0.063, 0.005, 0.008), 0.001, rot)
        label(j, 3, pos + rot @ V([0, 0.048, -0.008]), 0.067, 0.021, rot)
        for i in range(2):
            barrel(j, METAL, TITANIUM, pos + rot @ V([-0.034 + i * 0.068, 0.091, 0.014]), Y, 0.011, 0.049, n=14)
    # Behind the knee a flexible sleeve gathers into a shallow accordion.
    cloth(
        knee,
        [
            (0.445, 0.056, 0.064, 0.107 * s, -0.021),
            (0.484, 0.069, 0.072, 0.106 * s, -0.031),
            (0.528, 0.072, 0.079, 0.106 * s, -0.035),
            (0.558, 0.071, 0.078, 0.107 * s, -0.032),
            (0.594, 0.057, 0.068, 0.107 * s, -0.031),
        ],
        s + 19,
        [(0.461 + i * 0.019, 0.008, 0.009, 0.006, PI) for i in range(7)],
        n=26,
        length=28,
        color=CARBON,
        blend=(j, 0.469, 0.58),
    )
    for y in [0.478, 0.571]:
        band(knee, CLOTH, CARBON, (s * 0.106, y, -0.032), (0.075, 0.079), 0.024, n=22)
    hinge(s, j, 0.179, 0.026)
    c = V([0.106 * s, 0.525, -0.122])
    plate(
        knee,
        SHELL,
        CARBON,
        c,
        [(-63, 52), (-34, 85), (34, 85), (64, 52), (69, -10), (36, -73), (-37, -73), (-69, -12)],
        0.059,
        bevel=0.009,
    )
    plate(
        knee,
        SHELL,
        CERAMIC,
        c - 0.009 * Z,
        [(-57, 44), (-32, 76), (32, 76), (57, 44), (54, -14), (29, -61), (-29, -61), (-54, -14)],
        0.021,
        bevel=0.007,
    )
    plate(knee, METAL, TITANIUM, c - 0.013 * Z, [(-42, 43), (42, 43), (39, -8), (0, -34), (-39, -8)], 0.01)
    for side in (-1, 1):
        bolt(knee, c + [0.044 * side, 0.029, -0.01], size=0.0038)
        case(
            knee,
            SHELL,
            GREY,
            c + [0.025 * side, -0.036, -0.009],
            (0.027, 0.005, 0.004),
            0.001,
            spin(Z, 0.68 * side),
        )
    # Shin guard over the gathered lower calf. Profile tapers into a narrow boot.
    cloth(
        knee,
        [
            (0.104, 0.051, 0.054, 0.116 * s, 0.002),
            (0.184, 0.053, 0.055, 0.114 * s, 0.002),
            (0.247, 0.057, 0.063, 0.113 * s, 0.009),
            (0.332, 0.067, 0.075, 0.112 * s, 0.01),
            (0.379, 0.072, 0.081, 0.111 * s, 0.005),
            (0.419, 0.069, 0.08, 0.108 * s, -0.008),
            (0.471, 0.063, 0.071, 0.106 * s, -0.028),
            (0.508, 0.056, 0.061, 0.106 * s, -0.031),
        ],
        41 + s,
        [
            (0.201, 0.011, 0.007, -0.013, 0.2),
            (0.223, 0.012, 0.007, 0.024, 0.42),
            (0.259, 0.013, 0.009, -0.021, -0.47),
            (0.297, 0.017, 0.007, 0.036, 1.1),
            (0.371, 0.015, 0.009, -0.036, 1.02),
            (0.41, 0.012, 0.007, 0.02, 0.18),
            (0.444, 0.01, 0.006, -0.01, 2.56),
        ],
        blend=(j, 0.435, 0.53),
    )
    for y, r, d, z in [(0.219, 0.063, 0.064, 0.002), (0.394, 0.078, 0.084, -0.005)]:
        band(knee, CLOTH, CARBON, (s * 0.112, y, z), (r, d), 0.032, -s * 0.08, n=28)
        case(knee, METAL, STEEL, (s * (0.109 + r), y, z), (0.011, 0.033, 0.049), 0.003)
    for mat, color, extra, b in [(SHELL, CARBON, 0.0, 0.0), (SHELL, TITANIUM, 0.005, 0.012)]:
        arc_panel(
            knee,
            mat,
            color,
            s,
            [
                (0.181 + b, 0.114, 0.002, 0.067 + extra, 0.073 + extra, 0.63, 0.02),
                (0.238, 0.114, 0.002, 0.068 + extra, 0.074 + extra, 0.85, 0.008),
                (0.351, 0.111, -0.003, 0.078 + extra, 0.089 + extra, 0.92, 0.003),
                (0.409, 0.109, -0.012, 0.078 + extra, 0.096 + extra, 1.0, -0.017),
                (0.454 - b, 0.106, -0.022, 0.073 + extra, 0.091 + extra, 0.75, -0.014),
            ],
            -1.06 + b * 12,
            1.24 - b * 12,
            18,
        )
    # Reinforcement strip and lock hardware follow the Achilles tendon.
    strap(
        knee,
        [
            (s * 0.116, 0.174, 0.064),
            (s * 0.113, 0.273, 0.081),
            (s * 0.11, 0.33, 0.092),
            (s * 0.109, 0.396, 0.083),
            (s * 0.109, 0.43, 0.067),
        ],
        0.031,
        CARBON,
    )
    for h in (0.237, 0.389):
        case(knee, METAL, STEEL, (s * 0.113, h, 0.083), (0.046, 0.018, 0.011), 0.002)
    c = V([s * 0.114, 0.31, -0.091])
    rot = spin(X, -0.151)
    plate(knee, SHELL, GREY, c, [(-18, 102), (18, 102), (16, -74), (0, -102), (-16, -74)], 0.01, rot)
    for y in [0.054, 0.066, 0.078]:
        case(knee, METAL, STEEL, c + rot @ V([0, y, -0.0006]), (0.023, 0.004, 0.003), 0.001, rot)
    case(knee, TRIM, WHITE, c + rot @ V([0, -0.011, -0.001]), (0.007, 0.069, 0.003), 0.001, rot)
    boot(s, foot)


def boot(s, j):
    """Welt follows a shaped last: wide ball, arch cutaway, padded heel."""
    x = 0.116 * s

    def last(mat, col, rows):
        u = np.linspace(-PI, PI, 35)
        rr = signpow(cos(u), 0.68)
        toe = np.clip((rr - 0.71) * 3.43, 0.0, 1.0)
        arch = np.exp(-12 * (rr + 0.22) ** 2)
        section = []
        for y, rx, rz, z, lift in rows:
            width = rx * (1.0 + 0.11 * rr - 0.096 * arch)
            section.append(
                np.stack([x + width * signpow(sin(u), 0.69), y + lift * toe + 0.005 * arch, z - rz * rr], axis=-1)
            )
        parts[mat].grid(V(section), col, j, caps=True)

    last(
        SHELL,
        RUBBER,
        [
            (0.012, 0.062, 0.145, -0.049, 0.018),
            (0.022, 0.068, 0.154, -0.05, 0.021),
            (0.039, 0.069, 0.157, -0.051, 0.016),
            (0.046, 0.067, 0.154, -0.051, 0.011),
        ],
    )
    last(
        SHELL,
        GREY,
        [
            (0.04, 0.065, 0.153, -0.051, 0.015),
            (0.048, 0.068, 0.158, -0.051, 0.011),
            (0.057, 0.066, 0.155, -0.051, 0.009),
            (0.062, 0.065, 0.153, -0.051, 0.006),
        ],
    )
    last(
        CLOTH,
        CARBON,
        [
            (0.053, 0.062, 0.151, -0.05, 0.013),
            (0.078, 0.065, 0.15, -0.048, 0.009),
            (0.095, 0.064, 0.143, -0.045, -0.005),
            (0.124, 0.062, 0.111, -0.016, -0.006),
            (0.146, 0.058, 0.083, 0.003, -0.006),
            (0.19, 0.055, 0.06, 0.003, 0.001),
        ],
    )
    for z in [-0.157, -0.123, -0.089, -0.055, 0.021, 0.056, 0.081]:
        for side in [-1, 1]:
            case(
                j,
                SHELL,
                RUBBER,
                (x + side * 0.032, 0.012, z),
                (0.055, 0.024, 0.024),
                0.002,
                spin(Y, 0.23 * side),
                1,
            )
    # Armoured toe bumper, heel counter and the two diagonal tension locks.
    arc_panel(
        j,
        SHELL,
        GREY,
        s,
        [
            (0.039, 0.116, -0.128, 0.076, 0.083, 1.0, 0.0),
            (0.084, 0.116, -0.128, 0.075, 0.083, 1.0, -0.009),
            (0.1, 0.116, -0.128, 0.071, 0.063, 0.95, -0.01),
            (0.108, 0.116, -0.128, 0.065, 0.022, 0.8, -0.02),
        ],
        -1.69,
        1.69,
        20,
    )
    case(j, SHELL, GREY, (x, 0.083, 0.085), (0.104, 0.077, 0.037), 0.01)
    for i in range(3):
        z = -0.132 + i * 0.034
        y = 0.114 + i * 0.018
        rot = spin(X, 0.49)
        case(j, CLOTH, GREY, (x, y, z), (0.127, 0.014, 0.027), 0.004, rot)
        case(j, METAL, STEEL, (x + 0.053 * s, y, z), (0.026, 0.021, 0.03), 0.004, rot)
    for y, h, r, col in [
        (0.146, 0.018, 0.067, CARBON),
        (0.16, 0.012, 0.069, TITANIUM),
        (0.176, 0.018, 0.066, RUBBER),
    ]:
        band(j, SHELL, col, (x, y, 0.002), (r, r * 1.03), h, n=24)
    case(j, METAL, STEEL, (s * 0.178, 0.149, 0.004), (0.019, 0.053, 0.055), 0.004)
    bolt(j, (s * 0.189, 0.149, 0.004), X, 0.006)


def arms(s, j):
    e = j + 1
    hand = j + 2
    dome(j, CLOTH, CARBON, (s * 0.205, 1.448, 0.005), (0.076, 0.086, 0.087), 18, 9)
    cloth(
        j,
        [
            (1.118, 0.052, 0.057, 0.265 * s, 0.008),
            (1.172, 0.057, 0.061, 0.263 * s, 0.011),
            (1.252, 0.064, 0.071, 0.254 * s, 0.002),
            (1.313, 0.065, 0.075, 0.243 * s, 0.004),
            (1.369, 0.06, 0.074, 0.233 * s, 0.005),
            (1.427, 0.07, 0.085, 0.223 * s, 0.005),
            (1.465, 0.061, 0.079, 0.213 * s, 0.006),
            (1.51, 0.05, 0.061, 0.195 * s, 0.007),
        ],
        s + 8,
        [
            (1.161, 0.014, 0.009, 0.021, 0.66),
            (1.196, 0.011, 0.008, -0.023, 1.22),
            (1.229, 0.012, 0.008, -0.03, 1.39),
            (1.246, 0.014, 0.006, 0.018, 0.2),
            (1.279, 0.016, 0.007, 0.029, 0.73),
            (1.337, 0.014, 0.007, -0.024, 0.84),
            (1.352, 0.012, 0.007, 0.032, 0.51),
        ],
        n=34,
        length=48,
        blend=(BODY, 1.408, 1.526),
    )
    # Wraparound cap is seamless across the acromion. Its forward edge
    # exposes the gusset so a raised arm can swing under the chest bridge.
    for mat, col, r in [(SHELL, CARBON, 0.0), (SHELL, CERAMIC, 0.007)]:
        arc_panel(
            j,
            mat,
            col,
            s,
            [
                (1.328 + r, 0.24, 0.003, 0.074 + r, 0.083 + r, 0.57, 0.039),
                (1.37, 0.231, 0.004, 0.08 + r, 0.087 + r, 0.86, 0.011),
                (1.426, 0.222, 0.003, 0.089 + r, 0.093 + r, 1.0, -0.003),
                (1.478, 0.214, 0.005, 0.081 + r, 0.09 + r, 0.98, -0.01),
                (1.508, 0.211, 0.005, 0.057 + r, 0.069 + r, 0.78, -0.018),
                (1.531, 0.205, 0.007, 0.018 + r, 0.039 + r, 0.66, -0.023),
            ],
            -0.34 + r * 14.0,
            3.4 - r * 12.0,
            24,
        )
    rot = spin(Y, -s * 1.24) @ spin(Z, 0.12 * s)
    c = V([s * 0.318, 1.417, -0.028])
    plate(
        j,
        SHELL,
        TITANIUM,
        c,
        [(-43, 35), (-21, 54), (34, 38), (41, -13), (7, -57), (-31, -42)],
        0.036,
        rot,
        0.004,
        s,
    )
    case(j, SHELL, CARBON, c + rot @ (-0.002 * Z), (0.064, 0.04, 0.008), 0.003, rot)
    label(j, 6 if s > 0 else 5, c + rot @ (-0.007 * Z), 0.058, 0.036, rot)
    for angle in (-1.0, 1.0):
        bolt(j, c + rot @ (angle * 0.032 * Y), rot @ Z)
    band(j, CLOTH, CARBON, (s * 0.25, 1.302, 0.007), (0.072, 0.08), 0.037, s * 0.18)
    case(j, METAL, GREY, (s * 0.275, 1.305, -0.069), (0.041, 0.031, 0.013), 0.003, spin(Y, -s * 0.3))
    case(j, TRIM, WHITE, (s * 0.275, 1.305, -0.077), (0.029, 0.008, 0.005), 0.001, spin(Y, -s * 0.3))
    # Flexible elbow, sliding bearing and elbow cup.
    cloth(
        e,
        [
            (1.059, 0.053, 0.058, 0.273 * s, -0.013),
            (1.111, 0.06, 0.063, 0.265 * s, 0.005),
            (1.15, 0.06, 0.065, 0.264 * s, 0.009),
            (1.19, 0.054, 0.055, 0.262 * s, 0.009),
        ],
        s + 15,
        [(1.081 + i * 0.018, 0.008, 0.007, 0.007, 0.0) for i in range(6)],
        length=22,
        n=26,
        color=CARBON,
        blend=(j, 1.077, 1.178),
    )
    rot = spin(Y, PI + 0.45 * s)
    c = V([s * 0.291, 1.136, 0.073])
    plate(e, SHELL, GREY, c, [(-46, 12), (-21, 54), (21, 54), (46, 12), (27, -61), (-29, -61)], 0.039, rot, 0.005)
    hinge(s, j, 0.326, 0.024)
    cloth(
        e,
        [
            (0.867, 0.044, 0.045, 0.292 * s, -0.076),
            (0.924, 0.049, 0.05, 0.289 * s, -0.062),
            (0.991, 0.055, 0.061, 0.279 * s, -0.042),
            (1.054, 0.061, 0.064, 0.269 * s, -0.017),
            (1.105, 0.058, 0.062, 0.265 * s, 0.002),
        ],
        s + 12,
        [
            (0.927, 0.012, 0.008, -0.026, 0.16),
            (0.964, 0.012, 0.006, 0.014, 0.23),
            (0.989, 0.01, 0.008, 0.019, 0.47),
            (1.025, 0.013, 0.008, -0.019, 1.36),
            (1.057, 0.01, 0.006, 0.017, 0.32),
        ],
        n=32,
        length=34,
        blend=(j, 1.062, 1.164),
    )
    for col, d in [(CARBON, 0.0), (TITANIUM, 0.005)]:
        arc_panel(
            e,
            SHELL,
            col,
            s,
            [
                (0.917 + d, 0.292, -0.064, 0.053 + d, 0.054 + d, 0.71, 0.007),
                (0.956, 0.286, -0.049, 0.062 + d, 0.061 + d, 0.95, 0.007),
                (1.033, 0.276, -0.025, 0.066 + d, 0.071 + d, 1.0, -0.006),
                (1.08 - d, 0.268, -0.009, 0.067 + d, 0.072 + d, 0.59, -0.015),
            ],
            -0.32,
            2.49,
            18,
        )
    rot = spin(Y, -s * 0.8) @ spin(X, -0.23)
    c = V([s * 0.329, 0.992, -0.087])
    if s < 0:
        case(e, SHELL, CARBON, c, (0.088, 0.094, 0.024), 0.006, rot)
        case(e, METAL, STEEL, c + rot @ (-0.014 * Z), (0.081, 0.083, 0.009), 0.003, rot)
        label(e, 7, c + rot @ (-0.019 * Z), 0.072, 0.072, rot)
    else:
        for k in range(3):
            case(e, METAL, GREY, c + rot @ V([0, k * 0.014, 0]), (0.042, 0.005, 0.005), 0.001, rot)
    mount = V([0.292 * s, 0.882, -0.076])
    axis = unit(V([-0.056 * s, 0.97, 0.24]))
    for dy, r, h, mat, col in [
        (-0.014, 0.047, 0.02, SHELL, CARBON),
        (0.001, 0.054, 0.013, METAL, TITANIUM),
        (0.012, 0.055, 0.011, SHELL, RUBBER),
        (0.024, 0.054, 0.012, METAL, STEEL),
        (0.036, 0.052, 0.013, CLOTH, CARBON),
    ]:
        barrel(e, mat, col, mount + dy * axis, axis, r, h, n=24)
    glove(s, hand)


def digit(j, path, radii, reference):
    """Sweep a continuous rubber liner, with sewn pads on the dorsal side."""
    # Smooth each phalanx into the next. Use symmetric tangents at the
    # knuckles, where a polyline sweep can intersect the neighbouring pad.
    path = V(path)
    # Three deform bones per digit. Blend at each knuckle using the same
    # longitudinal parameter on both the liner and its sewn pads.
    thumb = len(path) == 4
    pivots = [0, 1, 2] if thumb else [0, 2, 3]
    base = len(BONES)
    label = ["Index", "Middle", "Ring", "Little", "Thumb"][((base - 15) // 3) % 5]
    for k, i in enumerate(pivots):
        BONES.append((f"{label}{k + 1} {'L' if j == 5 else 'R'}", tuple(path[i])))

    def links(u):
        u = u[:, None]
        segment = (u >= (pivots[1] + pivots[2]) / 2).astype(int) + (u >= pivots[1] / 2)
        previous = np.where(segment == 0, j, base + segment - 1)
        weight = np.clip(0.5 + (u - V(pivots)[segment]) / 0.85, 0, 1)
        return previous, (base + segment, weight)

    r = V(radii)
    slope = np.gradient(path, axis=0)
    distance = np.arange(len(path))
    t = np.linspace(0, distance[-1], 4 * distance[-1] + 1)
    i = np.minimum(t.astype(int), len(path) - 2)
    f = (t - i)[:, None]
    line = (
        (2 * f**3 - 3 * f**2 + 1) * path[i] + (f**3 - 2 * f**2 + f) * slope[i]
        + (3 * f**2 - 2 * f**3) * path[i + 1] + (f**3 - f**2) * slope[i + 1]
    )
    axis = unit(np.gradient(line, axis=0))
    dorsal = unit(np.cross(axis, reference))
    lateral = np.cross(dorsal, axis)
    # A two-ring cap rounds off the grip tip. Keep these rings on the
    # same tangent as the last articulated section.
    line = np.vstack([line, line[-1] + r[-1] * V([[0.67], [0.97]]) * axis[-1]])
    radius = np.r_[np.interp(t, distance, r), 0.74 * r[-1], 0.24 * r[-1]]
    dorsal = np.vstack([dorsal, dorsal[-1], dorsal[-1]])
    lateral = np.vstack([lateral, lateral[-1], lateral[-1]])
    a = np.linspace(-PI, PI, 11)
    cross_section = dorsal[:, None] * signpow(cos(a), 0.81)[None, :, None]
    cross_section += lateral[:, None] * (0.94 * signpow(sin(a), 0.88))[None, :, None]
    # Recessed flex channels continue across the inner grip.
    flex = np.r_[np.sin(PI * t) ** 2, 0.0, 0.0]
    radial = radius * (0.929 + 0.071 * flex)
    skin = line[:, None] + cross_section * radial[:, None, None]
    bone, blend = links(np.r_[t, t[-1], t[-1]])
    parts[SHELL].grid(skin, CARBON, bone, caps=True, shade=(0.52 + 0.38 * flex[:, None]), secondary=blend)
    # Each pad returns into the liner around its perimeter. The gap between
    # pads is black elastomer, keeping the flex channels clear of the weave.
    for start in range(0, len(t) - 4, 4):
        part = slice(start, start + 5)
        shape = cross_section[part, 2:9]
        pad = np.outer([0, 0.91, 1, 0.91, 0], [0, 0.75, 1, 1, 1, 0.75, 0])
        panel = skin[part, 2:9] + shape * (0.0033 * pad - 0.0005)[..., None]
        along = np.linalg.norm(np.diff(line[part], axis=0), axis=1).cumsum()
        uv = np.stack(np.meshgrid(np.linspace(-0.041, 0.041, 7), 5 * np.r_[0.0, along]), axis=-1)
        bone, blend = links(t[part])
        parts[CLOTH].grid(panel, 0x727679, bone, uv, loop=False, shade=0.52 + 0.58 * pad, secondary=blend)


def glove(s, j):
    # The thumb is opposed at the carpal pad. The other four digits follow
    # independent arcs from the knuckles to the grippy tips of the glove.
    dome(j, CLOTH, CARBON, (0.292 * s, 0.831, -0.087), (0.035, 0.064, 0.049), 20, 14, power=0.81)
    rot = spin(Y, -s * 1.52)
    c = V([0.327 * s, 0.821, -0.086])
    plate(
        j, SHELL, GREY, c, [(-41, 21), (-26, 43), (35, 25), (42, -12), (26, -29), (-39, -28)], 0.019, rot, 0.003, s
    )
    # Dorsal protection is split along the metacarpals. The index
    # finger carries a short high-visibility inspection tab.
    for i, stretch in enumerate([1.0, 1.09, 1.0, 0.81]):
        root = V([0.302 * s, 0.797 + i * 0.002, -0.124 + i * 0.0242])
        path = V([
            [0, 0, 0],
            [0.003 * s, -0.02, -0.002],
            [0.0, -0.042, -0.003],
            [-0.012 * s, -0.067, -0.002],
            [-0.029 * s, -0.085, 0.0],
            [-0.047 * s, -0.09, 0.003],
        ]) * stretch
        digit(j, root + path, [0.013, 0.012, 0.0119, 0.0112, 0.0105, 0.0101], -s * Z)
        cap = root + V([0.021 * s, 0.004, 0.002])
        roll = spin(X, (1.5 - i) * 0.08) @ spin(Z, -s * 0.27)
        case(j, SHELL, CARBON, cap, (0.016, 0.039, 0.022), 0.004, roll)
        case(j, SHELL, TITANIUM, cap + roll @ (s * 0.006 * X), (0.008, 0.029, 0.017), 0.003, roll)
        if i == 0:
            case(j, TRIM, WHITE, cap + roll @ (s * 0.01 * X + 0.006 * Y), (0.002, 0.007, 0.013), 0.0006, roll)
    case(j, CLOTH, CARBON, c + rot @ V([0, 0.022, -0.004]), (0.071, 0.022, 0.012), 0.004, rot)
    case(j, SHELL, CANVAS, c + rot @ V([0, 0.022, -0.01]), (0.061, 0.012, 0.005), 0.002, rot)
    # Two grippy sections leave the natural fold across the palm free.
    for y, z, roll in [(0.811, -0.078, -0.28), (0.838, -0.095, 0.18)]:
        dome(j, SHELL, RUBBER, (0.261 * s, y, z), (0.008, 0.016, 0.032), 10, 5, spin(X, roll), 0.72)
    thumb = [
        [0.286 * s, 0.846, -0.112],
        [0.271 * s, 0.821, -0.136],
        [0.255 * s, 0.801, -0.142],
        [0.236 * s, 0.78, -0.129],
    ]
    digit(j, thumb, [0.022, 0.019, 0.015, 0.013], s * Y)


def encoded(rgb):
    return Image.fromarray(np.uint8(np.clip(rgb, 0.0, 255.0))).convert("RGB")


def normal_map(h, strength):
    du, dv = [np.roll(h, 1, axis=ax) - np.roll(h, -1, axis=ax) for ax in (1, 0)]
    # In this glTF both texture V and image rows increase down the image.
    # The baked tangent sign already accounts for reversed charts.
    xyz = unit(np.stack([du * strength, dv * strength, np.ones_like(du)], axis=-1))
    return encoded((xyz + 1.0) * 127.5)


def stitching(u, v, nap):
    """Folded seam, paired lockstitches and needle holes at a 3.125 mm pitch."""
    # U=0 lies between the two rows. Reserve the tile centre for plain
    # panels and use this same narrow strip for the sewn edges of straps.
    x = (u + 256) % 512 - 256 + 0.26 * nap
    edge = np.abs(x)
    tape = np.clip((16.5 - edge) / 1.8, 0, 1)
    binding = np.exp(-((edge - 15.5) / 1.5) ** 2)
    valley = np.exp(-(edge / 2.5) ** 2) + 0.71 * np.exp(-((edge - 18) / 1.9) ** 2)
    y = (v + np.where(x < 0, 1.5, 0.0) + 4) % 8 - 4
    row = np.exp(-((edge - 10.5 - 0.09 * y) / 1.5) ** 2)
    thread = row * np.exp(-(y / 3.0) ** 6)
    hole = row * np.exp(-((4 - np.abs(y)) / 1.1) ** 2)
    height = 0.8 * tape + binding - 2.3 * valley + 2.7 * thread - 1.3 * hole
    dye = -25.0 * tape + 13.0 * binding - 69.0 * valley + 78.0 * thread - 76.0 * hole
    rough = -18.0 * tape - 43.0 * thread + 22.0 * valley
    return height, dye, rough


def materials_maps():
    """Separate tileable weave, abrasion and response maps. No image sources."""
    rng = np.random.default_rng(785)
    size = 512
    v, u = np.indices((size, size))

    def grain(period):
        noise = Image.fromarray(np.uint8(np.clip(rng.normal(128.0, 36.0, (period, period)), 0.0, 255.0)))
        tile = Image.fromarray(np.tile(np.asarray(noise), (3, 3)))
        return (
            np.asarray(tile.resize((size * 3, size * 3), Image.Resampling.BICUBIC), float)[
                size : 2 * size, size : 2 * size
            ]
            - 128.0
        ) / 36.0

    dust = grain(16)
    nap = grain(96)
    # Two-over-two twill, with paired ripstop yarns. Both axes contain
    # integral repeats. The warp crowns catch light while the recessed
    # weft collects ochre dust, with the same pattern in the normal map.
    warp = cos(PI * (u + 0.16 * nap) * 0.5)
    weft = cos(PI * (v + 0.13 * nap) * 0.5)
    over = np.where((((u + 2) // 4 - (v + 2) // 4) % 4) < 2, warp, weft)
    rip = np.maximum(np.where((u % 64) < 7, warp, -1), np.where((v % 64) < 7, weft, -1))
    rip = 0.5 + 0.5 * rip
    h = 0.67 * over + 0.74 * rip + 0.14 * nap + rng.normal(0.0, 0.14, u.shape)
    dye = 220.0 + h * 10.0 + nap * 3.0 + dust * 6.0 + rng.normal(0.0, 3.0, u.shape)
    grit = np.clip((0.25 - h) * (0.58 - 0.42 * dust), 0.0, 1.0)
    seam, stitch_dye, stitch_rough = stitching(u, v, nap)
    cloth = encoded((dye + stitch_dye)[..., None] - grit[..., None] * V([1., 5., 13.]))
    normal = normal_map(h + seam, 0.19)
    marks = Image.new("L", (size, size))
    draw = ImageDraw.Draw(marks)
    for i in range(950):
        x, y = rng.integers(0, size, 2)
        a = rng.uniform(-PI, PI)
        r = rng.uniform(1.0, 17.0) ** 1.29 if i < 175 else 1.8
        strength = int(rng.uniform(44.0, 208.0))
        # Scratches continue across the atlas boundary on repeated UVs.
        for xx in (x, x + size, x - size):
            for yy in (y, y + size, y - size):
                draw.line((xx, yy, xx + cos(a) * r, yy + sin(a) * r), strength, width=1)
    wear = np.asarray(marks, float) / 255.0
    # Low-contrast patina and sharper chips under the enamel. Keep the
    # roughness break coherent with the scratches in the height map.
    chips = np.clip((grain(193) + 0.33 * dust - 1.82) * 1.48, 0.0, 1.0)
    hard = encoded(229.0 + 6.0 * dust + 5.0 * nap + 22.0 * wear - 74.0 * chips + rng.normal(0.0, 2.0, u.shape))
    finish = normal_map(
        0.09 * nap + 0.027 * dust - 0.79 * wear - 0.44 * chips + rng.normal(0.0, 0.044, u.shape), 0.41
    )
    # glTF roughness occupies G; B multiplies the material metallic factor.
    armour_orm = encoded(
        np.stack(
            [u * 0 + 255, 190.0 + 15.0 * dust - 118.0 * wear + 21.0 * nap - 72.0 * chips, 232.0 + 21.0 * wear],
            axis=-1,
        )
    )
    rough = 225.0 + 7.0 * nap + 14.0 * h + 6.0 * dust + stitch_rough
    cloth_orm = encoded(np.stack([u * 0 + 255, rough, u * 0 + 255], axis=-1))
    return [cloth, normal, visor(), insignia(), hard, finish, armour_orm, cloth_orm]


def visor():
    """Dark laminated glazing. A low-frequency return is visible in shadow."""
    u, v = np.meshgrid(np.linspace(-1.0, 1.0, 512), np.linspace(-1.0, 1.0, 256))
    horizon = v - 0.05 - 0.37 * u * u - 0.019 * sin(9.0 * u) - 0.013 * sin(22.0 * u)
    glint = np.exp(-np.abs(horizon) * 4.6)[..., None]
    edge = (u**4 + v**6)[..., None]
    base = V([35.0, 38.0, 42.0]) + edge * V([41.0, 42.0, 43.0])
    sky = glint * V([96.0, 104.0, 108.0])
    ground = glint * V([67.0, 49.0, 31.0]) * (0.97 + 0.09 * sin(v * 19.0))[..., None]
    # The two laminated edges catch alternating cold and bronze returns.
    # Preserve a quiet centre for the runtime reflection probe.
    rim = np.abs(u)**4 + v**4
    edge_light = np.exp(-((rim - 0.89) / 0.09)**2)[..., None]
    coating = np.exp(-((rim - 0.74) / 0.06)**2)[..., None]
    return encoded(base + np.where((horizon < 0.0)[..., None], sky, ground)
                   + edge_light * V([20., 16., 8.]) + coating * V([3., 8., 13.]))


def insignia():
    atlas = Image.new("RGB", (512, 1024), "#10161a")
    draw = ImageDraw.Draw(atlas)
    font = os.environ.get("VOYAGE_FONT", "DejaVuSans-Bold.ttf")

    def text(x, y, msg, size, color="#b9c0bd"):
        draw.text((x, y), msg, font=ImageFont.truetype(font, size), fill=color, anchor="lm")

    def box(x, y, w, h, col):
        draw.rectangle((x, y, x + w, y + h), fill=col)

    cyan = "#a5e3dd"
    orange = "#bf8b52"
    white = "#d9d9cc"
    grey = "#667175"
    box(0, 0, 512, 128, "#33383b")
    text(22, 62, "E V A", 69, white)
    box(253, 17, 3, 96, grey)
    text(271, 42, "LSS   047", 32, white)
    text(271, 88, "SOL   /   OUTER", 24)
    text(22, 168, "O₂", 65, cyan)
    text(137, 157, "REGULATOR", 21)
    text(137, 191, "SET   29.7 kPa", 24, cyan)
    for i in range(27):
        box(24 + i * 17, 218, 12, 19, cyan if i < 19 else grey)
    for i in range(2):
        box(388 + i * 40, 148, 26, 44, grey)
    text(15, 300, "AIR  RETURN", 35)
    text(15, 350, "29.7   /   001", 21, orange)
    for i in range(26):
        box(268 + i * 9, 282, 5 if i % 3 else 2, 76, white)
    box(19, 411, 126, 76, orange)
    text(47, 445, "02", 52, "#1b2020")
    text(165, 424, "FIELD  KIT", 41, white)
    text(168, 477, "NON - PRESSURISED", 22)
    text(15, 543, "V E N T", 47)
    for i in range(6):
        box(317 + i * 29, 527, 13, 34, grey)
    box(13, 586, 105, 43, orange)
    text(24, 607, "01", 36, "#171c1d")
    text(138, 606, "FILTER   /   LOCK", 32, white)
    box(452, 592, 39, 31, grey)
    box(466, 592, 8, 31, white)
    for k in range(3):
        draw.polygon(
            [(315 + 54 * k, 757), (367 + 54 * k, 659), (392 + 54 * k, 659), (340 + 54 * k, 757)], fill=grey
        )
    text(17, 697, "S O L", 69, white)
    text(20, 745, "EXPEDITION", 20)
    box(14, 776, 484, 4, grey)
    text(22, 806, "C R E W    /    07", 43)
    for x, title in [(15, "PURGE"), (211, "AUX"), (359, "MODE")]:
        text(x, 868, title, 31, white)
    text(15, 932, "ALT", 43, cyan)
    text(309, 934, "0412", 48, white)
    for i in range(42):
        box(19 + i * 11, 979 + 12 * sin(i * 0.3), 7, 14, cyan if i < 32 else grey)
    return atlas


def materials():
    result = []
    for name, rough, metal, albedo, texture, normal, orm in [
        ("Aramid twill", 0.92, 0.02, WHITE, 0, 1, 7),
        ("Ceramic inlay", 0.53, 0.21, 0x927356, None, None, None),
        ("Field enamel", 0.56, 0.24, WHITE, 4, 5, 6),
        ("Machined titanium", 0.43, 0.84, WHITE, 4, 5, 6),
        ("Vacuum coated laminate", 0.104, 0.79, WHITE, 2, None, None),
        ("Equipment transfers", 0.58, 0.04, WHITE, 3, None, None),
        ("Status", 0.36, 0.04, 0xBFE3E6, None, None, None),
    ]:
        pbr = {"metallicFactor": metal, "roughnessFactor": rough, "baseColorFactor": [*linear(albedo), 1.0]}
        if texture is not None:
            pbr["baseColorTexture"] = {"index": texture}
        if orm is not None:
            pbr["metallicRoughnessTexture"] = {"index": orm}
        item = {"name": name, "pbrMetallicRoughness": pbr}
        if normal is not None:
            item["normalTexture"] = {"index": normal}
        if name == "Status":
            item["emissiveFactor"] = [0.43, 0.91, 1.0]
        result.append(item)
    return result


def tangents(p, n, uv, faces):
    """Area-weighted rest tangents, baked once rather than on the IO pool."""
    i, j, k = faces.T
    u, v = uv[j] - uv[i], uv[k] - uv[i]
    a, b = p[j] - p[i], p[k] - p[i]
    hand = np.sign(u[:, 0] * v[:, 1] - u[:, 1] * v[:, 0])
    area = np.linalg.norm(np.cross(a, b), axis=1)

    def accumulate(axis):
        out = np.zeros_like(p)
        face = unit(a * v[:, axis, None] - b * u[:, axis, None]) * (hand * area)[:, None]
        for ring in (i, j, k):
            np.add.at(out, ring, face)
        return out

    t = accumulate(1)
    tangent = unit(t - n * (n * t).sum(axis=1)[:, None])
    bad = np.linalg.norm(tangent, axis=1) < 0.99
    tangent[bad] = unit(np.cross(n[bad], np.eye(3)[np.argmin(np.abs(n[bad]), axis=1)]))
    sign = np.where((np.cross(n, tangent) * accumulate(0)).sum(axis=1) < 0.0, 1.0, -1.0)
    assert np.allclose(np.linalg.norm(tangent, axis=1), 1.0)
    assert np.max(np.abs((n * tangent).sum(axis=1))) < 1e-5
    return np.column_stack([tangent, sign])


def encode():
    buf = bytearray()
    views, readers, images, prim = [], [], [], []

    def add(blob):
        buf.extend(b"\x00" * (-len(buf) % 4))
        views.append({"buffer": 0, "byteOffset": len(buf), "byteLength": len(blob)})
        buf.extend(blob)
        return len(views) - 1

    def array(a, dtype="<f4", width=None):
        a = V(a, dtype=dtype, order="C")
        item = {
            "bufferView": add(a.tobytes()),
            "count": len(a),
            "type": width or ("SCALAR" if a.ndim == 1 else "VEC" + str(a.shape[1])),
            "componentType": {"<f4": 5126, "u1": 5121, "<u2": 5123, "<u4": 5125}[dtype],
        }
        if width is None:
            views[item["bufferView"]]["target"] = 34963 if a.ndim == 1 else 34962
        if width is None and a.ndim == 2 and a.shape[1] == 3:
            item.update(min=a.min(axis=0).tolist(), max=a.max(axis=0).tolist())
        readers.append(item)
        return len(readers) - 1

    def normalized(a, dtype):
        ix = array(np.rint(np.clip(a, 0.0, 1.0) * np.iinfo(dtype).max), dtype)
        readers[ix]["normalized"] = True
        return ix

    for image in materials_maps():
        out = io.BytesIO()
        image.save(out, "PNG")
        images.append({"mimeType": "image/png", "bufferView": add(out.getvalue())})
    triangles = 0
    for index, part in enumerate(parts):
        p, n, c, uv, joints, weights = [np.concatenate(group) for group in zip(*part.blocks)]
        assert np.all(np.isfinite(p)) and np.allclose(np.linalg.norm(n, axis=1), 1.0)
        assert np.allclose(weights.sum(axis=1), 1.0) and np.all(weights >= 0)
        faces = np.concatenate(part.indices)
        assert faces.max() < len(p)
        # A bad corner on a tightly curved visor can reverse a single
        # triangle. Compare face winding with the interpolated skin normals.
        a, b, corners = p[faces].transpose(1, 0, 2)
        cross = np.cross(b - a, corners - a)
        assert (np.linalg.norm(cross, axis=1) > 1e-12).all()
        assert ((cross * n[faces].sum(axis=1)).sum(axis=1) > 0.0).all(), index
        triangles += len(faces)
        # Two influences per vertex. Quantize as an exact complementary
        # pair and clear unused slots so detached armour remains rigid.
        weights[:, 1] = np.rint(weights[:, 1] * 255.0) / 255.0
        weights[:, 0] = 1.0 - weights[:, 1]
        joints[weights == 0.0] = 0
        rgba = np.column_stack([c, np.ones(len(c))])
        attributes = {
            "POSITION": array(p),
            "NORMAL": array(n),
            "COLOR_0": normalized(rgba, "<u2"),
            "JOINTS_0": array(joints, "u1"),
            "WEIGHTS_0": normalized(weights, "u1"),
        }
        if index not in (TRIM, LED):
            attributes["TEXCOORD_0"] = array(uv)
        if index in (CLOTH, SHELL, METAL):
            attributes["TANGENT"] = array(tangents(p, n, uv, faces))
        prim.append(
            {
                "material": index,
                "attributes": attributes,
                "indices": array(faces.flatten(), "<u2" if len(p) < 65536 else "<u4"),
            }
        )
    # Joints are siblings in the exported bind pose. The controller solves
    # them in root space, so no transform is applied twice for the limbs.
    inverse = []
    nodes = [{"name": "Sol EVA", "children": list(range(1, len(BONES) + 1))}]
    for name, pos in BONES:
        nodes.append({"name": name, "translation": pos})
        matrix = np.eye(4)
        matrix[3, :3] = -V(pos)
        inverse.append(matrix)
    skin = {
        "skeleton": 0,
        "joints": list(range(1, len(nodes))),
        "inverseBindMatrices": array(inverse, width="MAT4"),
    }
    nodes.append({"name": "Pressure suit", "mesh": 0, "skin": 0})
    buf.extend(b"\x00" * (-len(buf) % 4))
    data = {
        "asset": {"version": "2.0", "generator": "Starforge Sol EVA"},
        "scene": 0,
        "scenes": [{"nodes": [0, len(nodes) - 1]}],
        "nodes": nodes,
        "skins": [skin],
        "meshes": [{"primitives": prim}],
        "materials": materials(),
        "images": images,
        "textures": [{"source": i, "sampler": 0} for i in range(len(images))],
        "samplers": [{"magFilter": 9729, "minFilter": 9987, "wrapS": 10497, "wrapT": 10497}],
        "buffers": [{"byteLength": len(buf)}],
        "bufferViews": views,
        "accessors": readers,
    }
    desc = json.dumps(data, separators=(",", ":")).encode()
    desc += b" " * (-len(desc) % 4)
    result = b"glTF" + struct.pack("<III", 2, 28 + len(desc) + len(buf), len(desc))
    result += b"JSON" + desc + struct.pack("<I", len(buf)) + b"BIN\x00" + buf
    print(f"Sol EVA: {len(BONES)} joints, {len(prim)} batches, {triangles:,} triangles, {len(result):,} bytes")
    return result


if __name__ == "__main__":
    helmet()
    torso()
    for i, sign in enumerate([-1, 1]):
        arms(sign, 3 + i * 6)
        legs(sign, 6 + i * 6)
    result = encode()
    if "--check" in sys.argv:
        if result != OUTPUT.read_bytes():
            sys.exit("Regenerate sol.glb using tools/voyage_suit.py")
    else:
        OUTPUT.parent.mkdir(parents=True, exist_ok=True)
        OUTPUT.write_bytes(result)
