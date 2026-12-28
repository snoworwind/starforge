"""Bake periodic, linear crown slopes, canopy cover and ice fractures.

One 384 metre chart, stored as an RGBA data texture. Rebuild with NumPy
and Pillow. The channels are independent of sun position and view angle.
"""
from pathlib import Path

import numpy as np
from PIL import Image


def bake(size=1024):
    rng = np.random.default_rng(287195)
    y, x = (np.indices((size, size)) + 0.5) / size

    def field(nx, ny, u=x, v=y):
        cells = rng.standard_normal((ny, nx))
        a, b = u * nx, v * ny
        i, j = np.floor(a).astype(int), np.floor(b).astype(int)
        a, b = a - i, b - j
        a, b = a*a*(3-2*a), b*b*(3-2*b)

        def row(k):
            return (1-a)*cells[k % ny, i % nx] + a*cells[k % ny, (i+1) % nx]

        return (1-b)*row(j) + b*row(j+1)

    # Scatter overlapping crowns of different ages, each with a dominant
    # leader and a few uneven lateral boughs. Wrap the entire footprint.
    height = np.zeros_like(x)
    for _ in range(3450):
        cx, cy = rng.random(2)
        radius = rng.uniform(2.3, 6.4) / 384
        leader = rng.uniform(0.54, 1.12)
        for i in range(5):
            r = radius if i == 0 else radius*rng.uniform(0.36, 0.70)
            a, b = (cx, cy) if i == 0 else (cx, cy) + rng.uniform(-0.74, 0.74, 2)*radius
            level = leader if i == 0 else leader*rng.uniform(0.62, 0.94)
            xs = np.arange(int((a-r)*size)-1, int((a+r)*size)+2)
            ys = np.arange(int((b-r)*size)-1, int((b+r)*size)+2)
            d2 = ((xs+0.5)/size-a)**2 + (((ys+0.5)/size-b)**2)[:, None]
            crown = level*np.sqrt(np.maximum(0, 1-d2/r**2))
            patch = np.ix_(ys % size, xs % size)
            height[patch] = np.maximum(height[patch], crown)

    leaves = 0.075*field(156, 156) + 0.043*field(410, 410)
    surface = height + leaves
    high = sum(np.roll(surface, d, axis) for d in (-8, -4, 4, 8) for axis in (0, 1))/8
    cover = 0.08 + 0.64*surface + 0.35*(surface-high) + 0.09*field(19, 23)

    def slope(axis):
        return 0.5 + 0.49*np.tanh(3.3*(np.roll(surface, 1, axis)-np.roll(surface, -1, axis)))

    # Stagger the tips of tensile cracks and make small branches fork
    # off the deeper fissures. The alpha channel represents exposed ice.
    axis = y + 0.019*field(5, 4) + 0.0047*field(12, 10) + 0.0009*field(57, 53)
    stress = np.clip(0.6 + 0.68*field(12, 26), 0., 1.)
    primary = field(6, 23, x, axis)
    secondary = field(15, 41, x, axis + 0.009*field(12, 18))
    gap = np.exp(-np.abs(primary)*11)
    branches = np.exp(-np.abs(secondary)*13) * np.exp(-np.abs(primary)*1.65)
    ice = np.maximum(gap, 0.77*branches)*stress
    result = np.stack([slope(1), slope(0), cover, ice], axis=-1)
    return np.rint(np.clip(result, 0, 1)*255).astype('uint8')


if __name__ == '__main__':
    dst = Path(__file__).resolve().parents[1] / 'assets/voyage/surface/biomes.png'
    Image.fromarray(bake()).save(dst)
