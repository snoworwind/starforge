"""Bake the orbital Earth heights from the eight voyage_world.py strips.

Run python3 tools/voyage_orbital.py with NumPy. Output is north first,
little-endian signed metres, from longitude -180 eastwards. Each output
cell integrates the footprint of the original pixel-centred posts.
planets::earth_fields adds the one-texel border in the B and A channels.
"""
from pathlib import Path

import numpy as np

ROOT = Path(__file__).resolve().parents[1] / "src/voyage/dem"
EDGES = [0, 1808, 3600, 7200, 10800, 14400, 18000, 19792, 21600]
STRIDE = [4, 2, 1, 1, 1, 1, 2, 4]
# The 2048 x 1024 fields atlas needs a guard on all four sides.
WIDTH, HEIGHT = 2044, 1022


def scanlines(raw, codes):
    """Decode one 16-row band. Eight neighbouring posts occupy b bytes."""
    bits = codes >> 28
    assert bits.max() <= 8
    heights = np.empty((codes.size, 32, 8), dtype=np.float64)
    flat = bits == 0
    heights[flat] = codes[flat].astype('<u2').view('<i2')[:, None, None]
    if not flat.all():
        offsets = codes[~flat] & 0x0FFF_FFFF
        widths = bits[~flat]
        header = raw.view('<u4')[offsets // 4]
        low = header.astype('<u2').view('<i2')
        levels = (1 << widths) - 1
        step = (header >> 16) / levels
        # Tile groups can be unaligned. Strips end with eight guard bytes.
        words = np.ndarray((raw.size - 7,), '<u8', buffer=raw, strides=(1,))
        pos = offsets[:, None] + 4 + widths[:, None] * np.arange(32)
        shift = widths[:, None, None] * np.arange(8, dtype=np.uint64)
        samples = (words[pos, None] >> shift) & levels[:, None, None]
        heights[~flat] = low[:, None, None] + samples * step[:, None, None]
    return heights.reshape(-1, 16, 16).transpose(1, 0, 2).reshape(16, -1)


def reduce_longitude(values):
    """Integrate each row between exact cell edges using prefix sums."""
    n = values.shape[1]
    cols, frac = divmod(np.arange(WIDTH + 1) * n, WIDTH)
    partial = values[:, cols[:-1]] * (frac[:-1] / WIDTH)
    np.cumsum(values, axis=1, out=values)
    integral = values[:, cols - 1]
    integral[:, 0] = 0.
    integral[:, :-1] += partial
    return np.diff(integral, axis=1) * (WIDTH / n)


def atlas():
    # Spherical area per unit longitude is the difference in sin(latitude).
    rows = EDGES[-1]
    source = np.cos(np.linspace(0, np.pi, rows + 1))
    target = np.cos(np.linspace(0, np.pi, HEIGHT + 1))
    totals = np.zeros((3, HEIGHT, WIDTH))
    for strip, stride in enumerate(STRIDE):
        start, stop = EDGES[strip:strip + 2]
        raw = np.memmap(ROOT / f"world{strip}.bin", dtype=np.uint8, mode='r')
        shape = (stop - start) // 16, 43200 // stride // 16
        table = np.ndarray(shape, '<u4', buffer=raw)
        for i, codes in enumerate(table):
            z = scanlines(raw, codes)
            bands = np.stack([
                reduce_longitude((z > 0).astype(np.float64)),
                reduce_longitude(np.maximum(z, 0.)),
                reduce_longitude(np.minimum(z, 0.)),
            ])
            for line in range(16):
                y = start + i * 16 + line
                j = y * HEIGHT // rows
                last = ((y + 1) * HEIGHT - 1) // rows
                for k in range(j, last + 1):
                    north = min(source[y], target[k])
                    south = max(source[y + 1], target[k + 1])
                    weight = (north - south) / (target[k] - target[k + 1])
                    totals[:, k] += bands[:, line] * weight
        print(f"Decoded world{strip}.bin", flush=True)

    # A high cliff occupying a small fraction of a cell must not turn an
    # offshore cell into land. Fade the majority mean to zero at a tie.
    fraction, land, sea = totals
    majority = np.maximum(fraction, 1 - fraction)
    mean = np.where(fraction > 0.5, land, sea) / majority
    return np.rint(mean * (2 * majority - 1)).astype('<i2')


if __name__ == "__main__":
    grid = atlas()
    assert grid.min() == -96 and 5000 < grid.max() < 9000
    grid.tofile(ROOT / "orbital.bin")
