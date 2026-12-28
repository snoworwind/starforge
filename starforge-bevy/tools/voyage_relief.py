"""Build the nested Earth height grids. Run from starforge-bevy.

Needs Python 3, Pillow, NumPy and SciPy. Attribution and licence in
src/voyage/dem/SOURCES.md. Originals are cached outside the game.
"""
from math import cos, floor, pi, radians
from pathlib import Path
import struct
import sys
from urllib.request import urlretrieve

import numpy as np
from PIL import Image
from scipy.ndimage import gaussian_filter, map_coordinates

REGIONS = [
    (-49.30, -73.11), (-43.63, 170.13), (-3.10, -62.10),
    (27.99, 86.93), (35.36, 138.73), (35.87, 76.52),
    (36.11, -112.32), (37.75, -119.58), (42.36, 128.19),
    (45.84, 6.86), (46.53, 10.04), (48.32, 118.32),
    (63.06, -151.01), (69.40, -49.60),
]
METRES = 6371000 * pi / 180


def read(cache, lat, lon):
    key = f"{'N' if lat >= 0 else 'S'}{abs(lat):02d}_00_{'E' if lon >= 0 else 'W'}{abs(lon):03d}"
    file = cache / f"{key}.tif"
    if not file.exists():
        name = f"Copernicus_DSM_COG_10_{key}_00_DEM"
        tmp = file.with_suffix(".part")
        urlretrieve(f"https://copernicus-dem-30m.s3.amazonaws.com/{name}/{name}.tif", tmp)
        tmp.replace(file)
    with Image.open(file) as image:
        assert np.allclose(image.tag_v2[33922][3:5], (lon, lat + 1), rtol=0, atol=1e-10)
        return np.array(image)


def relief(cache, lat, lon):
    east = METRES * cos(radians(lat))
    # Mosaic first. Pixel (0,0) is the NW post, not a cell centre.
    west, right = floor(lon - 29000 / east), floor(lon + 29000 / east)
    south, north = floor(lat - 29000 / METRES), floor(lat + 29000 / METRES)
    dem = np.block([[read(cache, j, i) for i in range(west, right + 1)]
                    for j in range(north, south - 1, -1)])
    sx = dem.shape[1] / (right + 1 - west)
    sy = dem.shape[0] / (north + 1 - south)
    assert -500 < dem.min() and dem.max() < 9000
    # Vegetation contributes to the measured surface. Suppress individual
    # crowns and isolated radar returns, retaining larger drainage features.
    forest = lat in (-3.10, 42.36)
    yield struct.pack("<ddd", lat, lon, east)
    for step in (112, 32):
        y, x = np.mgrid[-256:257, -256:257] * step
        row = (north + 1 - lat + y / METRES) * sy
        col = (lon - west + x / east) * sx
        blur = max(0.46 * step, 48 if forest else 9)
        grid = gaussian_filter(dem, (blur * sy / METRES, blur * sx / east))
        h = map_coordinates(grid, (row, col), order=1)
        print(lat, lon, step, np.round([h.min(), h[256, 256], h.max()]))
        yield np.rint(h).astype("<i2").tobytes()


if __name__ == "__main__":
    directory = Path(sys.argv[1])
    directory.mkdir(parents=True, exist_ok=True)
    data = b"".join(layer for point in sorted(REGIONS) for layer in relief(directory, *point))
    Path("src/voyage/dem/relief.bin").write_bytes(data)
