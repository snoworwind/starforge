"""Build a seamless slope, relief and runoff tile for SOL Earth.

Run from starforge-bevy with NumPy, SciPy and Pillow. The texture holds
linear data. RGB are signed around 0.5, alpha is flow concentration.
"""
from pathlib import Path

import numpy as np
from PIL import Image
from scipy.ndimage import gaussian_filter, map_coordinates

N = 1024
rng = np.random.default_rng(658913)
v, u = np.mgrid[:N, :N].astype(np.float32)


def noise(n, x=u, y=v):
    posts = rng.standard_normal((n, n), dtype=np.float32)
    return map_coordinates(posts, [y * (n / N), x * (n / N)], order=3, mode="grid-wrap")


def blur(x, size):
    return gaussian_filter(x, size, mode="wrap")


def shift(x, delta):
    return np.roll(x, delta, axis=(0, 1))


def channels(h):
    # Split flow among the downslope neighbours. Diagonal routes cost
    # sqrt(2) times as much, an occasional sink retains the rest locally.
    offsets = [(i, j) for i in (-1, 0, 1) for j in (-1, 0, 1) if i or j]
    weights = np.array([np.maximum(h - shift(h, (-i, -j)), 0) ** 2 / (i*i+j*j)
                        for i, j in offsets])
    weights /= weights.sum(axis=0) + 1e-7
    rain = np.ones_like(h)
    for _ in range(26):
        rain = 1 + 0.97 * sum(shift(rain * w, d) for d, w in zip(offsets, weights))
    return blur(np.log1p(rain) - np.log(2), 0.86)


def encode():
    x = u + 24*noise(7) + 5.2*noise(25) + 1.3*noise(97)
    y = v + 24*noise(7) + 5.2*noise(25) + 1.3*noise(97)
    h = np.zeros_like(x)
    for n in (7, 13, 23, 41, 73, 137, 269, 509):
        # Rock spurs interrupt the smooth drainage catchments.
        z = noise(n, x, y)
        h += (0.45*z - 0.55*abs(z)) * (7/n)**0.92
    water = channels(h)
    h -= 0.037*water + 0.049*blur(water, 3.8)
    h += 0.34*(h-blur(h, 4))
    # Relief relative to a broad slope. Keep the finer local contrast in
    # the valleys so ridgelines do not disappear under a single colour.
    prominence = (h-blur(h, 21)) + 1.55*(h-blur(h, 4.3))
    dx, dy = [shift(h, d) - shift(h, (-d[0], -d[1])) for d in ((0, 1), (1, 0))]
    scale = 1/np.sqrt(0.024 + dx*dx + dy*dy)
    packed = np.stack([0.5+0.5*dx*scale, 0.5+0.5*dy*scale,
                       0.5+0.36*prominence, 0.45*water], axis=-1)
    return np.rint(255 * packed.clip(0, 1)).astype(np.uint8)


if __name__ == "__main__":
    Image.fromarray(encode()).save(Path("assets/voyage/surface/catchment.png"))
