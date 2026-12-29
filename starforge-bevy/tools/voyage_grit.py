"""Bake one metre-scale, periodic field for loose grains and eroded stone.

The linear RG channels hold slopes along the chart axes. B stores the
mineral variation and A the local convexity of the same height field.
Run with NumPy, SciPy and Pillow. No source images are required.
"""
from pathlib import Path

import numpy as np
from PIL import Image
from scipy.ndimage import gaussian_filter
from scipy.spatial import cKDTree


def blur(field, radius):
    return gaussian_filter(field, radius, mode="wrap")


def build():
    size = 1024
    rng = np.random.default_rng(913721)
    y, x = np.indices((size, size), dtype=np.float32)

    def noise(scale):
        raw = rng.standard_normal(x.shape, dtype=np.float32)
        n = blur(raw, scale)
        return (n - n.mean()) / n.std()

    # Break the compacted matrix along a sparse network of joints. Domain
    # warping erodes both sides of a seam without changing tile periodicity.
    points = rng.uniform(0, size, (91, 2))
    joints = cKDTree(points, boxsize=size)
    u = x + 5.1 * noise(16) + 0.85 * noise(3)
    v = y + 4.7 * noise(12) + 0.99 * noise(2)
    sides = joints.query(np.stack([u, v], -1), k=2)[0]
    seam = np.exp(-0.39 * (sides[..., 1] - sides[..., 0]))
    seam *= np.clip(0.36 + 0.61 * noise(38), 0, 1)
    chips = noise(1.3)
    grain = noise(0.35)
    coarse = noise(18)
    height = 0.25 * chips + 0.58 * coarse + 0.11 * grain - 1.8 * seam
    mineral = 0.082 * coarse + 0.14 * chips + 0.16 * grain - 0.65 * seam

    # Successively smaller chips collect in the gaps between larger ones.
    # Each has six fracture planes, a tilted crest and a narrow eroded lip.
    field = noise(46)
    for count, low, high in [(185, 9, 24), (1090, 4, 10), (6700, 1.5, 4.5)]:
        for cx, cy in rng.integers(0, size, (count, 2)):
            if field[cy, cx] + 0.8 * rng.standard_normal() < -0.53:
                continue
            radius = rng.uniform(low, high)
            span = int(np.ceil(radius * 1.27))
            delta = np.arange(-span, span + 1)
            tile = np.ix_((cy + delta) % size, (cx + delta) % size)
            angle = rng.uniform(0, np.pi)
            c, s = np.cos(angle), np.sin(angle)
            along = (delta * c + delta[:, None] * s) / radius
            across = (delta[:, None] * c - delta * s) / (radius * rng.uniform(0.44, 0.95))
            faces = np.arange(6) * np.pi / 3 + rng.uniform(-0.19, 0.19, 6)
            planes = [a * along + b * across + off for a, b, off in
                      zip(np.cos(faces), np.sin(faces), rng.uniform(-0.16, 0.22, 6))]
            edge = np.maximum.reduce(planes) + 0.064 * chips[tile]
            cap = 0.79 + rng.uniform(-0.27, 0.26) * along - 0.18 * across
            relief = np.minimum(1.94 * (1 - edge), cap)
            lift = radius * rng.uniform(0.19, 0.53)
            surface = 0.58 * coarse[tile] + lift * relief + 0.15 * grain[tile]
            exposed = (surface > height[tile]) & (edge < 1)
            height[tile] = np.where(exposed, surface, height[tile])
            tone = rng.uniform(-0.52, 0.61) + 0.081 * grain[tile] - 0.17 * edge
            mineral[tile] = np.where(exposed, tone, mineral[tile])

    def slope(axis):
        return 0.5 * (np.roll(height, 1, axis) - np.roll(height, -1, axis))

    # Shadow the contact margins instead of baking a preferred light direction.
    height = blur(height, 0.56)
    cavity = height - 0.63 * blur(height, 1.9) - 0.37 * blur(height, 5.2)
    packed = np.stack([slope(1), slope(0), mineral, cavity], axis=-1)
    packed = np.tanh(packed * [1.52, 1.52, 1.48, 1.64])
    packed -= packed.mean(axis=(0, 1))
    return np.uint8(np.clip(np.rint(127.5 + 123 * packed), 0, 255))


if __name__ == "__main__":
    path = Path(__file__).resolve().parents[1] / "assets/voyage/surface/grit.png"
    Image.fromarray(build()).save(path)
