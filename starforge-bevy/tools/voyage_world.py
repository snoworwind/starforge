"""Pack the NOAA ETOPO 2022 30 arc-second surface into random-access strips.

Run /usr/bin/python3 tools/voyage_world.py /path/to/ETOPO_2022_v1_30s_N90W180_surface.tif
in starforge-bevy with GDAL and NumPy. The eight strips have independent tile
indices, so a 4x4 footprint needs no file system, decompressor or global lock.
"""
import argparse
import hashlib
from pathlib import Path

import numpy as np
from osgeo import gdal

URL = ("https://www.ngdc.noaa.gov/mgg/global/relief/ETOPO2022/data/30s/"
       "30s_surface_elev_gtif/ETOPO_2022_v1_30s_N90W180_surface.tif")
SOURCE_SHA = "8630abc401cc6bdd30b507a68d3eb9eda5b65f5636f7199e4b1eefd476b5a9e2"

# Row boundaries are multiples of 16. Merge east-west neighbours at high
# latitudes as meridians converge. Keep the original north-south sampling.
EDGES = [0, 1808, 3600, 7200, 10800, 14400, 18000, 19792, 21600]
STRIDE = [4, 2, 1, 1, 1, 1, 2, 4]
ROOT = Path("src/voyage/dem")


def encode(ds, start, end, stride):
    cols = 43200 // stride // 16
    index = np.zeros(((end-start)//16, cols), dtype='<u4')
    blocks = bytearray(index.nbytes)
    error = np.zeros(3)
    totals = np.zeros(9, dtype=np.int64)
    for row in range(start, end, 128):
        count = min(end-row, 128)
        data = ds.ReadAsArray(0, row, 43200, count)
        assert np.isfinite(data).all() and data.min() > -12000 and data.max() < 9000
        if stride > 1:
            data = data.reshape(count, -1, stride).mean(axis=2)
        # Only the upper shelf contributes to coastline geometry and colour.
        data = np.maximum(data, -96)
        data = data.reshape(-1, 16, cols, 16).transpose(0, 2, 1, 3).reshape(-1, 256)
        z = np.rint(data).astype(np.int16)
        low, high = z.min(axis=1), z.max(axis=1)
        span = high-low
        bits = np.searchsorted([0, 1, 3, 7, 38, 110, 330, 1100], span)
        bits[(low < 1) & (high > 0) & (span > 38)] = 8
        totals += np.bincount(bits, minlength=9)
        codes = np.empty(len(bits), '<u4')
        for width in range(9):
            pick = bits == width
            size = pick.sum()
            if not size:
                continue
            if width == 0:
                codes[pick] = low[pick].astype(np.uint16)
                continue
            lo, delta = low[pick, None], span[pick, None]
            levels = (1 << width)-1
            quanta = np.rint((data[pick]-lo)*(levels/delta)).clip(0, levels).astype(np.uint8)
            diff = abs((lo + quanta*(delta/levels))-data[pick])
            error += [diff.size, diff.sum(), (diff**2).sum()]
            # Each tile starts at its own min and extent in metres. Within
            # a row the west post occupies the least significant bits.
            record = np.empty((size, 4+32*width), dtype=np.uint8)
            record[:, :4] = np.hstack((lo, delta)).astype('<i2').view(np.uint8)
            values = quanta.reshape(-1, 32, 8).astype('<u8')
            packed = np.bitwise_or.reduce(values << np.arange(8, dtype=np.uint64)*width, axis=2)
            record[:, 4:] = packed.view(np.uint8).reshape(-1, 32, 8)[:, :, :width].reshape(size, -1)
            codes[pick] = (width << 28) + len(blocks) + np.arange(size)*record.shape[1]
            blocks.extend(record.tobytes())
        index[(row-start)//16:(row+count-start)//16] = codes.reshape(-1, cols)
    assert len(blocks) < (1 << 28)
    blocks[:index.nbytes] = index.tobytes()
    blocks.extend(bytes(8))  # padded reads at the last row
    return blocks, error, totals


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path, help=URL)
    args = parser.parse_args()
    with args.source.open("rb") as source:
        assert hashlib.file_digest(source, "sha256").hexdigest() == SOURCE_SHA
    gdal.UseExceptions()
    src = gdal.Open(str(args.source))
    assert (src.RasterXSize, src.RasterYSize) == (43200, 21600)
    assert np.allclose(src.GetGeoTransform(), [-180, 1/120, 0, 90, 0, -1/120])
    errors = np.zeros(3)
    for i, stride in enumerate(STRIDE):
        block, err, hist = encode(src, EDGES[i], EDGES[i+1], stride)
        (ROOT / f"world{i}.bin").write_bytes(block)
        errors += err
        print(i, len(block), hist, flush=True)
    n, absolute, square = errors
    print("Nonconstant posts, MAE, RMSE in metres", int(n), absolute/n, np.sqrt(square/n))
