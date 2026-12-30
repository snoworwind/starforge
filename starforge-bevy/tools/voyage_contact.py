"""Bake a conservative collision envelope from the four full-size SOL ships.

Run after voyage_ships.py. Clip triangles to each half-metre column
before rounding the vertical interval outwards in centimetres. The runtime
builds nested bounds from the occupied cells. Moving legs, lifts and
exhaust use separate transforms and are excluded.
"""
from pathlib import Path
import argparse
import json
import struct

import numpy as np

ROOT = Path(__file__).resolve().parents[1]
MODELS = ("striker", "dispatcher", "insurgent", "prospector")
SHELL = (0, 1, 2, 3, 4, 5, 9, 13, 14)
OUT = ROOT / "src/voyage/terrain/approach/hulls.bin"


SCALE = 2
SHAPE = (80 * SCALE, 56 * SCALE, 2)


def clipped(tri, cells, scale=SCALE):
    """Batched Sutherland-Hodgman clipping, retaining vertical faces too."""
    # Each plane adds at most one vertex to a convex polygon. Handle
    # points exactly on a plane once, without inserting duplicate cuts.
    poly = np.zeros((len(tri), 7, 3), dtype=np.float64)
    poly[:, :3] = tri
    count = np.full(len(tri), 3)
    slot = np.arange(7)
    for dim, axis in enumerate((0, 2)):
        for upper in (False, True):
            edge = (cells[:, dim] + int(upper)) / scale
            dist = (edge[:, None] - poly[:, :, axis]) * (1 if upper else -1)
            live = slot < count[:, None]
            if not (live & (dist < 0)).any():
                continue
            nxt = np.where(slot + 1 < count[:, None], slot + 1, 0)
            end = np.take_along_axis(dist, nxt, axis=1)
            keep = live & (dist >= 0)
            cut = live & (dist * end < 0)
            plus = keep.astype(np.int32) + cut
            indices = np.cumsum(plus, axis=1)
            count = indices[:, -1]
            output = np.zeros_like(poly)
            i, j = np.nonzero(keep)
            output[i, indices[i, j] - plus[i, j]] = poly[i, j]
            i, j = np.nonzero(cut)
            t = dist[i, j] / (dist[i, j] - end[i, j])
            a = poly[i, j]
            output[i, indices[i, j] - 1] = a + (poly[i, nxt[i, j]] - a) * t[:, None]
            poly = output
    valid = slot < count[:, None]
    y = poly[:, :, 1]
    return (np.where(valid, y, np.inf).min(axis=1),
            np.where(valid, y, -np.inf).max(axis=1))


def rasterize(grid, triangles, scale=SCALE):
    # Work in bounded batches even when a long diagonal crosses the hull.
    for start in range(0, len(triangles), 4096):
        tri = triangles[start:start+4096].astype(np.float64)
        lo, hi = tri.min(axis=1), tri.max(axis=1)
        first, last = (np.floor(v[:, [0, 2]] * scale).astype(int) for v in (lo, hi))
        half = np.array([grid.shape[1], grid.shape[0]]) // 2
        assert (first >= -half).all() and (last < half).all()
        assert (lo[:, 1] >= -32.).all() and (hi[:, 1] <= 32.).all()
        size = last - first + 1
        repeats = size.prod(axis=1)
        owners = np.repeat(np.arange(len(tri)), repeats)
        local = np.arange(len(owners)) - np.repeat(repeats.cumsum() - repeats, repeats)
        nx = size[owners, 0]
        cells = first[owners] + np.column_stack((local % nx, local // nx))
        bottom = lo[owners, 1]
        top = hi[owners, 1]
        # The majority of mechanical details fit inside a single column.
        outside = np.flatnonzero(repeats[owners] > 1)
        for base in range(0, len(outside), 16384):
            ids = outside[base:base+16384]
            bottom[ids], top[ids] = clipped(tri[owners[ids]], cells[ids], scale)
        valid = bottom <= top
        x, z = cells[valid].T
        index = (z + half[1], x + half[0])
        np.minimum.at(grid[:, :, 0], index, np.floor(bottom[valid] * 100 - 1e-7).astype(np.int16))
        np.maximum.at(grid[:, :, 1], index, np.ceil(top[valid] * 100 + 1e-7).astype(np.int16))


def mesh(model):
    data = (ROOT / f"assets/voyage/ships/{model}.glb").read_bytes()
    length = struct.unpack_from("<I", data, 12)[0]
    doc = json.loads(data[20:20+length])
    base = 28 + length
    assert doc["nodes"] == [{"name": model.title(), "mesh": 0}]

    def values(index):
        a = doc["accessors"][index]
        v = doc["bufferViews"][a["bufferView"]]
        assert "byteStride" not in v and "sparse" not in a
        start = base + v.get("byteOffset", 0) + a.get("byteOffset", 0)
        dtype = {5123: "<u2", 5125: "<u4", 5126: "<f4"}[a["componentType"]]
        return np.frombuffer(data, dtype, v["byteLength"] // np.dtype(dtype).itemsize, start)

    return doc["meshes"][0]["primitives"], values


def bake(model):
    parts, values = mesh(model)
    grid = np.empty(SHAPE, dtype="<i2")
    grid[:] = (32767, -32768)
    for part in SHELL:
        p = parts[part]
        xyz = values(p["attributes"]["POSITION"]).reshape(-1, 3)
        rasterize(grid, xyz[values(p["indices"]).reshape(-1, 3)])
    print(model, (grid[:, :, 0] <= grid[:, :, 1]).sum(), "occupied columns")
    return grid.tobytes()


def undercarriage():
    """Superimpose the six mirrored struts of each craft on a 125 mm grid.

    Rig weights are vertex displacements per metre of suspension stroke.
    At fixed XZ, the minimum of affine heights is concave. Chords between
    measured poses bound the lowest face from below. Include the maximum
    signed recoil, bounded by min(.116, .296 - .1 * abs(stroke)). Each
    interval ends where this conservative amplitude changes slope.
    """
    stops = (-2.85, -1.8, 0., 1.8, 2.85)
    grids = np.empty((len(stops), 40, 40, 2), dtype="<i2")
    grids[:] = (32767, -32768)
    seen = set()
    for model in MODELS:
        parts, values = mesh(model)
        part = parts[7]
        attrs = part["attributes"]
        xyz = values(attrs["POSITION"]).reshape(-1, 3).astype(np.float64)
        weight = values(attrs["TEXCOORD_1"]).reshape(-1, 2)[:, 0].astype(np.float64)
        face = values(part["indices"]).reshape(-1, 3)
        # All variants currently share an undercarriage. Skip duplicate
        # rasterization only after comparing all geometry-driving data.
        signature = (xyz.tobytes(), weight.tobytes(), face.tobytes())
        if signature in seen:
            continue
        seen.add(signature)
        pair = np.searchsorted([-12., 8.], xyz[:, 2], side="right")
        leg = pair * 2 + (xyz[:, 0] > 0)
        assert not np.ptp(leg[face], axis=1).any()
        xyz[:, 0] = np.abs(xyz[:, 0]) - np.array([4.849, 7.138, 10.842])[pair]
        xyz[:, 2] -= np.array([-21.975, -2.388, 20.988])[pair]
        assert np.max(abs(1 - 2 * weight)) <= 1.05
        for grid, stroke in zip(grids, stops):
            pose = xyz.copy()
            pose[:, 1] += stroke * weight
            # Slanted end caps extend slightly beyond the two pivot centres.
            recoil = 4 * abs(weight * (1 - weight)) * min(.116, .296 - .1 * abs(stroke))
            assert (pose[:, 1] + recoil).max() < -5.50
            pose[:, 1] -= recoil
            assert pose[:, 1].min() >= -10.4 + stroke - 1.e-5
            rasterize(grid, pose[face], scale=8)

    # Merge adjacent equal profiles along each row, then vertically.
    # Retain the five centimetre heights as signed little-endian words.
    bounds = grids[:, :, :, 0].transpose(1, 2, 0)
    assert np.all((bounds == 32767).all(axis=2) | (bounds != 32767).all(axis=2))
    used = bounds[:, :, 0] == 32767
    packed = bytearray()
    for z in range(40):
        for x in range(40):
            if used[z, x]:
                continue
            match = ~used & (bounds == bounds[z, x]).all(axis=2)
            right, end = x+1, z+1
            while right < 40 and match[z, right]:
                right += 1
            while end < 40 and match[end, x:right].all():
                end += 1
            used[z:end, x:right] = True
            packed.extend(struct.pack("<4b5h", x-20, z-20, right-20, end-20, *bounds[z, x]))
    print(len(packed)//14, "articulated undercarriage columns per leg")
    return bytes(packed)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    result = b"".join(bake(model) for model in MODELS)
    for path, data in [(OUT, result), (OUT.with_name("strut.bin"), undercarriage())]:
        if args.check:
            if data != path.read_bytes():
                raise SystemExit(f"Regenerate {path.name} with tools/voyage_contact.py")
        else:
            path.write_bytes(data)
