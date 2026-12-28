r"""Prepare optional SOL Earth surveys for offline use.

From starforge-bevy, with NumPy, Pillow and SciPy installed, run
python3 tools/voyage_local.py --cache /path/to/tiles --out local.bin \
    --at 27.203 100.12 --at -3.067 37.35
Use --offline to forbid new downloads. Supply up to 64 points per pack.
Each chart spans 57.344 km, with a finer 16.384 km centre. Overlaps are
allowed. A shared cache lets nearby charts use the same source imagery.
Set STARFORGE_EARTH_SURVEYS to the absolute path of the resulting .bin
file before launching the game. The game only needs that file.

Grids produced using Copernicus WorldDEM-30 © DLR e.V. 2010-2014 and
© Airbus Defence and Space GmbH 2014-2018 provided under COPERNICUS by
the European Union and ESA; all rights reserved. See src/voyage/dem/SOURCES.md.
"""
import argparse
from http.client import HTTPException
from math import ceil, cos, floor, isfinite, pi, radians
from pathlib import Path
import shutil
import struct
import sys
from tempfile import TemporaryDirectory
import time
from urllib.error import HTTPError
from urllib.request import urlopen
import xml.etree.ElementTree as ET

import numpy as np
from PIL import Image
from scipy.ndimage import gaussian_filter, map_coordinates

MAGIC = b"SFSOL06\0"
METRES = 6371000 * pi / 180
ROWS = 3600
# Halo exceeds four Gaussian sigmas at the widest filter plus a sample.
RADIUS = 29184
# Both output pitches are multiples of this intermediate east-west pitch.
PITCH = 16
AXIS = np.arange(-256, 257)


def download(key, target):
    """Only an explicit S3 NoSuchKey for this tile may stand for open water."""
    url = f"https://copernicus-dem-30m.s3.amazonaws.com/{key}"
    for attempt in range(3):
        try:
            with urlopen(url, timeout=60) as response, target.open("wb") as output:
                if response.status != 200:
                    raise OSError(f"unexpected HTTP {response.status} from {url}")
                shutil.copyfileobj(response, output)
                size = response.headers.get("Content-Length")
                if size and output.tell() != int(size):
                    raise OSError(f"truncated response from {url}")
                return True
        except HTTPError as exc:
            with exc:
                if exc.code == 404:
                    try:
                        error = ET.fromstring(exc.read(8192))
                    except ET.ParseError:
                        raise OSError(f"unconfirmed missing tile at {url}") from exc
                    if error.findtext("Code") == "NoSuchKey" and error.findtext("Key") == key:
                        return False
                if (exc.code < 500 and exc.code != 429) or attempt == 2:
                    raise OSError(f"HTTP {exc.code} from {url}") from exc
        except (OSError, HTTPException) as exc:
            if attempt == 2:
                raise OSError(f"download failed for {url} ({exc})") from exc
        time.sleep(2 ** attempt)


def decode(path, lat, lon, start, stop):
    with Image.open(path, formats=["TIFF"]) as im:
        w, h = im.size
        if h != ROWS or w not in (360, 720, 1200, 1800, 2400, 3600) or im.mode != "F":
            raise ValueError(f"unexpected GLO-30 grid in {path} ({w} × {h}, {im.mode})")
        # The next tile supplies the east and south edges. The NW pixel
        # is exactly on the one-degree post.
        tie = im.tag_v2.get(33922, ())
        scale = im.tag_v2.get(33550, ())
        if (len(tie) != 6 or len(scale) != 3
                or not np.allclose(tie[:5], [0, 0, 0, lon, lat+1], rtol=0, atol=1e-9)
                or not np.allclose(scale[:2], [1/w, 1/h], rtol=0, atol=1e-12)):
            raise ValueError(f"wrong post registration in {path}")
        values = np.asarray(im)
        if not (-500 <= values.min() and values.max() < 9000):
            raise ValueError(f"missing or invalid height in {path}")
        return values[start:stop].copy()


def tile(cache, lat, lon, start, stop, offline):
    # Wrap the filename only. The interpolation axis stays continuous.
    lon = (lon + 180) % 360 - 180
    label = f"{'N' if lat >= 0 else 'S'}{abs(lat):02d}_00_{'E' if lon >= 0 else 'W'}{abs(lon):03d}"
    name = f"Copernicus_DSM_COG_10_{label}_00_DEM"
    key = f"{name}/{name}.tif"
    path = cache / f"{label}.tif"
    water = path.with_suffix(".ocean")
    if path.is_file():
        return decode(path, lat, lon, start, stop)
    if water.is_file() and water.read_text(encoding="ascii") == key:
        return None
    if offline:
        raise FileNotFoundError(f"tile not cached for offline use: {path}")
    print(f"Requesting {label}", file=sys.stderr, flush=True)
    with TemporaryDirectory(dir=cache) as stage:
        tmp = Path(stage) / path.name
        if not download(key, tmp):
            tmp.write_text(key, encoding="ascii")
            tmp.replace(water)
            return None
        values = decode(tmp, lat, lon, start, stop)
        tmp.replace(path)
        return values


def stripe(cache, south, west, last, start, stop, x, offline):
    """Resample a latitude strip before joining strips of different widths."""
    pieces = [tile(cache, south, i, start, stop, offline) for i in range(west, last+1)]
    widths = {p.shape[1] for p in pieces if p is not None}
    if not widths:
        return np.zeros((stop-start, len(x)), np.float32)
    if len(widths) != 1:
        raise ValueError(f"inconsistent east-west resolution at latitude {south}")
    width = widths.pop()
    row = np.concatenate([v if v is not None else np.zeros((stop-start, width), np.float32)
                          for v in pieces], axis=1)
    index = (x-west)*width
    left = np.floor(index).astype(int)
    if left[0] < 0 or left[-1]+1 >= row.shape[1]:
        raise ValueError("incomplete longitude halo")
    frac = (index-left).astype(np.float32)
    return row[:, left]*(1-frac) + row[:, left+1]*frac


def chart(cache, lat, lon, offline):
    east = METRES*cos(radians(lat))
    x = lon + np.arange(-RADIUS, RADIUS+1, PITCH)/east
    # Include the neighbouring tile if its first post is needed by the
    # interpolation. At 83° the longitudinal sampling is coarser in degrees.
    west, last = floor(x[0]), floor(x[-1]+1/360)
    north = floor(lat + RADIUS/METRES)
    centre = (north+1-lat)*ROWS
    start = floor(centre - RADIUS*ROWS/METRES)
    stop = ceil(centre + RADIUS*ROWS/METRES)+1
    strips = []
    for first in range(0, stop, ROWS):
        strips.append(stripe(cache, north-first//ROWS, west, last, max(0, start-first),
                             min(ROWS, stop-first), x, offline))
    heights = np.concatenate(strips, axis=0)
    yield struct.pack("<ddd", lat, lon, east)
    for step in (112, 32):
        sigma = 0.46*step
        smooth = gaussian_filter(heights, (sigma*ROWS/METRES, sigma/PITCH))
        y = centre - start + AXIS*step*ROWS/METRES
        x = (RADIUS+AXIS*step)//PITCH
        grid = map_coordinates(smooth, np.meshgrid(y, x, indexing="ij"), order=1)
        yield np.rint(grid).astype("<i2").tobytes()


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--cache", type=Path, required=True, help="GLO-30 GeoTIFF cache directory")
    parser.add_argument("--out", type=Path, required=True, help="destination survey pack (.bin)")
    parser.add_argument("--at", type=float, nargs=2, action="append", required=True,
                        metavar=("LAT", "LON"),
                        help="degrees north [-83, 83] and east [-180, 180], repeatable")
    parser.add_argument("--offline", action="store_true", help="read the cache only")
    args = parser.parse_args(argv)
    if len(args.at) > 64:
        parser.error("at most 64 charts per pack")
    if args.out.suffix.lower() != ".bin":
        parser.error("--out must name a .bin file")
    points = []
    for lat, lon in args.at:
        if not isfinite(lat) or not isfinite(lon) or abs(lat) > 83 or abs(lon) > 180:
            parser.error("latitude must be in [-83, 83] and longitude in [-180, 180]")
        points.append((lat, -180. if lon == 180. else lon))
    try:
        args.cache.mkdir(parents=True, exist_ok=True)
        args.out.parent.mkdir(parents=True, exist_ok=True)
        # Leave the previous pack intact on any network or decode failure.
        with TemporaryDirectory(dir=args.out.parent) as stage:
            tmp = Path(stage) / "charts.bin"
            with tmp.open("wb") as output:
                output.write(MAGIC)
                for lat, lon in sorted(set(points)):
                    output.writelines(chart(args.cache, lat, lon, args.offline))
                    print(f"Packed {lat:g}°, {lon:g}°", file=sys.stderr, flush=True)
            tmp.replace(args.out)
    except (OSError, ValueError, SyntaxError) as exc:
        parser.error(str(exc))
    print(f"{args.out} ({args.out.stat().st_size} bytes)")


if __name__ == "__main__":
    main()
