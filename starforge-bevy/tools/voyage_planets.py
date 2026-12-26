"""Pack NASA geospatial data for the offline solar-system renderer.

Python 3.11+, Pillow, numpy, scipy. Run from the repository root with a
scratch directory for the downloaded sources and intermediate data.
See assets/voyage/planets/SOURCES.md for the original credits.
"""

import io
import json
import struct
import sys
import urllib.request
import zipfile
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw
from scipy.interpolate import LinearNDInterpolator
from scipy.ndimage import map_coordinates

OUT = Path(__file__).resolve().parents[1] / "assets/voyage/planets"
CACHE = Path(sys.argv[1])
CACHE.mkdir(exist_ok=True, parents=True)
OUT.mkdir(exist_ok=True, parents=True)
NASA = "https://assets.science.nasa.gov/content/dam/science/"
OBS = NASA + "esd/eo/images/"
SVS = NASA + "cds/svs/a000000/a004700/a004720/"
NATURAL = "https://naturalearth.s3.amazonaws.com/"


def source(name, url):
    path = CACHE / name
    if not path.exists():
        print("Downloading", url, flush=True)
        path.write_bytes(urllib.request.urlopen(url, timeout=90).read())
    return path


def albedo(name, image, width):
    image = image.convert("RGB").resize((width, width // 2), Image.Resampling.LANCZOS)
    image.save(OUT / (name + ".jpg"), quality=93, optimize=True, subsampling=0)


def shapes(archive):
    """Read the polygon rings of a WGS84 ESRI polygon layer."""
    with zipfile.ZipFile(archive) as f:
        data = f.read(next(p for p in f.namelist() if p.endswith(".shp")))
    pos = 100
    while pos < len(data):
        count = struct.unpack_from(">i", data, pos + 4)[0] * 2
        pos += 8
        assert struct.unpack_from("<I", data, pos)[0] == 5
        n, m = struct.unpack_from("<II", data, pos + 36)
        starts = np.frombuffer(data, "<u4", n, pos + 44)
        pts = np.frombuffer(data, "<f8", m * 2, pos + 44 + n * 4).reshape(m, 2)
        yield from np.split(pts, starts[1:])
        pos += count


def coverage():
    # Rasterize land first and subtract major inland water bodies. Holes
    # have the opposite winding to outer contours in the source layer.
    mask = Image.new("L", (8192, 4096))
    pen = ImageDraw.Draw(mask)
    for name, path, value in [
        ("naturalearth", "10m_physical/ne_10m_land.zip", 255),
        ("lakes", "50m_physical/ne_50m_lakes.zip", 0),
    ]:
        for ring in shapes(source(name, NATURAL + path)):
            x, y = ring.T
            winding = ((x[1:] - x[:-1]) * (y[1:] + y[:-1])).sum()
            px = (ring + (180.0, -90.0)) * (8192 / 360.0, -4096 / 180.0)
            pen.polygon(px.ravel().tolist(), value if winding > 0 else 255 - value)
    return mask.resize((2048, 1024), Image.Resampling.BOX)


def pack_earth():
    day = source(
        "bm_august",
        OBS
        + "bmng/bmng-topography-bathymetry/august/world.topo.bathy.200408.3x5400x2700.jpg",
    )
    albedo("earth", Image.open(day), 4096)
    land = coverage()
    # Linear coastline mask. The renderer packs the DEM into BA at load.
    blank = Image.new("L", land.size)
    Image.merge("RGB", (land, blank, blank)).save(
        OUT / "earth_fields.png", optimize=True
    )


def reproject(atlas, positions, uv, faces, width, name):
    """Sample VTAD's source UVs at pixel centers in a longitude/latitude grid.

    The atlas layouts differ across source models. Use their embedded UVs
    instead of assuming a particular face order or meridian. The game gets
    a regular 2:1 image and needs no special geometry or texture coordinates.
    """
    points = positions / np.abs(positions).max(0)
    centers = points[faces].mean(1)
    unpack = {}
    for axis in range(3):
        for sign in [-1, 1]:
            ids = np.unique(
                faces[
                    (np.abs(centers).argmax(1) == axis) & (centers[:, axis] * sign > 0)
                ]
            )
            face = points[ids] / np.abs(points[ids, axis, None])
            unpack[axis, sign] = LinearNDInterpolator(
                np.delete(face, axis, axis=1), uv[ids]
            )
    w, h = width, width // 2
    theta = ((np.arange(w, dtype=np.float32) + 0.5) / w - 0.5) * (2 * np.pi)
    phi = (0.5 - (np.arange(h, dtype=np.float32) + 0.5) / h) * np.pi
    if name == "Jupiter":
        # VTAD's cloud belts are schematically displaced. Calibrate the
        # drifting Great Red Spot to the simulator's (-22°, -50°) viewpoint.
        theta -= np.deg2rad(120.5)
        phi = np.arctan2(0.60 * np.sin(phi), np.cos(phi))
    pixels = np.empty((h, w, 3), np.uint8)
    src = np.asarray(atlas.convert("RGB"))
    for start in range(0, h, 128):
        lat = phi[start : start + 128, None]
        q = np.stack(
            np.broadcast_arrays(
                np.cos(lat) * np.cos(theta), np.sin(lat), -np.cos(lat) * np.sin(theta)
            ),
            axis=2,
        )
        q /= np.abs(q).max(2, keepdims=True)
        coords = np.empty((*q.shape[:2], 2), np.float32)
        for (axis, sign), fn in unpack.items():
            selected = q[:, :, axis] == sign
            if selected.any():
                st = np.delete(q[selected], axis, axis=1)
                guess = fn(st)
                # Only roundoff at the boundary or nonuniform polar grids.
                for factor in [0.9999, 0.995, 0.98, 0.94]:
                    missing = np.isnan(guess[:, 0])
                    if not missing.any():
                        break
                    guess[missing] = fn(st[missing] * factor)
                assert np.isfinite(guess).all()
                coords[selected] = guess
        address = ((coords * atlas.size - 0.5)[:, :, ::-1]).transpose(2, 0, 1)
        for i in range(3):
            pixels[start : start + 128, :, i] = map_coordinates(
                src[:, :, i], address, order=1, mode="nearest"
            )
    return Image.fromarray(pixels)


def vtad(name, diameter, width, remap):
    url = NASA + f"psd/solar/2023/09/{name[0].lower()}/{name}_1_{diameter}.glb"
    binary = source(name + ".glb", url).read_bytes()
    n = struct.unpack_from("<I", binary, 12)[0]
    gltf = json.loads(binary[20 : 20 + n])

    def view(i):
        desc = gltf["bufferViews"][i]
        start = 28 + n + desc.get("byteOffset", 0)
        return binary[start : start + desc["byteLength"]]

    def attribute(i, width):
        acc = gltf["accessors"][i]
        fmt = {5126: "<f4", 5123: "<u2", 5125: "<u4"}[acc["componentType"]]
        buf = view(acc["bufferView"])
        return np.frombuffer(buf, fmt, offset=acc.get("byteOffset", 0)).reshape(
            -1, width
        )

    maps = [Image.open(io.BytesIO(view(im["bufferView"]))) for im in gltf["images"]]
    body = maps[0]
    if remap:
        obj = gltf["meshes"][0]["primitives"][0]
        pos = attribute(obj["attributes"]["POSITION"], 3)
        uv = attribute(obj["attributes"]["TEXCOORD_0"], 2)
        triangles = attribute(obj["indices"], 3)
        body = reproject(body, pos, uv, triangles, width, name)
    albedo(name.lower(), body, width)
    if name == "Saturn":
        maps[1].save(OUT / "rings.png", optimize=True)


def pack_planets():
    for info in [
        ("Mercury", 4878, 2048, True),
        ("Venus", 12103, 2048, False),
        ("Jupiter", 142984, 4096, True),
        ("Saturn", 120536, 2048, True),
        ("Uranus", 51118, 1024, False),
        ("Neptune", 49528, 1024, False),
    ]:
        print(info[0], flush=True)
        vtad(*info)

    moon = source("mooncolor", SVS + "lroc_color_poles_4k.tif")
    albedo("moon", Image.open(moon), 4096)
    mars = source(
        "nasa_Mars",
        "https://raw.githubusercontent.com/nasa/NASA-3D-Resources/master/Images%20and%20Textures/Mars/Mars.jpg",
    )
    albedo("mars", Image.open(mars), 2048)


if __name__ == "__main__":
    pack_earth()
    pack_planets()
