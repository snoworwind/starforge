"""Offline hull survey for FLEET. Requires only Python 3 and the four flight GLBs.
Projected silhouettes via a 10 cm scanline raster, thin-shell moments by triangle
integration. No interior, plume or deployed landing-gear meshes (ships::SHELL).
"""
from pathlib import Path
from struct import unpack, iter_unpack
import json
import math

ROOT = Path(__file__).resolve().parents[3] / "assets/voyage/ships"
PX = 10
SHELL = (0, 1, 2, 3, 4, 5, 9, 13, 14)


def triangles(path):
    with path.open("rb") as f:
        f.seek(12)
        glb = json.loads(f.read(unpack("<II", f.read(8))[0]))
        binary = f.read(unpack("<II", f.read(8))[0])

    def read(i):
        a = glb["accessors"][i]
        view = glb["bufferViews"][a["bufferView"]]
        start = view.get("byteOffset", 0)
        assert a.get("byteOffset", 0) == 0 and "byteStride" not in view
        fmt = {5126: "<fff", 5125: "<I", 5123: "<H"}[a["componentType"]]
        return iter_unpack(fmt, binary[start:start+view["byteLength"]])

    for j in SHELL:
        primitive = glb["meshes"][0]["primitives"][j]
        xyz = list(read(primitive["attributes"]["POSITION"]))
        ids = read(primitive["indices"])
        for (a,), (b,), (c,) in zip(ids, ids, ids):
            yield xyz[a], xyz[b], xyz[c]


def paint(raster, axis, tri):
    (y0, x0), (y1, x1), (y2, x2) = sorted(
        (p[axis-2] * PX, p[axis-1] * PX) for p in tri)
    if y2 == y0:
        return
    for y in range(math.ceil(y0), math.ceil(y2)):
        x = x0 + (y-y0) * (x2-x0) / (y2-y0)
        z = (x0 + (y-y0) * (x1-x0) / (y1-y0) if y < y1
             else x1 + (y-y1) * (x2-x1) / (y2-y1))
        a, b = sorted((math.ceil(x), math.ceil(z)))
        raster[y] = raster.get(y, 0) | (((1 << (b-a)) - 1) << (a+500))


def measure(path):
    shadows = [{}, {}, {}]
    area = 0.
    centre = [0.] * 3
    square = [0.] * 3
    for tri in triangles(path):
        lengths = [math.dist(tri[i], tri[i-1]) for i in range(3)]
        s = sum(lengths)/2
        weight = math.sqrt(max(0., s * math.prod(s-x for x in lengths)))
        area += weight
        for i in range(3):
            vals = [p[i] for p in tri]
            centre[i] += weight * sum(vals) / 3
            square[i] += weight * (sum(vals)**2 + sum(x*x for x in vals)) / 12
            paint(shadows[i], i, tri)
    var = [q/area - (c/area)**2 for q, c in zip(square, centre)]
    print(path.stem, "I/m (m²)", [round(sum(var)-v) for v in var],
          "A (m²)", [round(sum(n.bit_count() for n in r.values()) / PX**2) for r in shadows])


if __name__ == "__main__":
    for name in ("striker", "dispatcher", "insurgent", "prospector"):
        measure(ROOT / f"{name}.glb")
