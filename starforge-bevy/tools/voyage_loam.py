"""Bake periodic alluvial soil and folded gneiss relief for Earth.

The tile is a scalar surface measured in texel units. RG encode its two
negative derivatives, B the change in pigment, A filled or open pores.
All four channels are linear and centred on byte 128, including alpha.
No photography or source images. Requires NumPy, SciPy and Pillow.
"""
import argparse
from pathlib import Path

import numpy as np
from PIL import Image
from scipy.ndimage import gaussian_filter, map_coordinates
from scipy.spatial import cKDTree

OUT = Path(__file__).resolve().parents[1] / "assets/voyage/surface"
SIZE = 1024


def blur(layer, scale):
    return gaussian_filter(layer, scale, mode="wrap")


def ramp(x):
    u = np.clip(x, 0, 1)
    return u * u * (3 - 2 * u)


class Field:
    def __init__(self, seed):
        self.rng = np.random.default_rng(seed)
        self.y, self.x = np.indices((SIZE, SIZE), dtype=np.float32)

    def noise(self, scale):
        raw = self.rng.standard_normal(self.x.shape, dtype=np.float32)
        n = blur(raw, scale)
        return (n - n.mean()) / n.std()

    def edges(self, count, x, y):
        sites = self.rng.uniform(0, SIZE, (count, 2))
        tree = cKDTree(sites, boxsize=SIZE)
        d, index = tree.query(np.stack([x, y], axis=-1), k=2)
        return (d[..., 1] - d[..., 0]).astype("f"), index[..., 0]

    def rootlets(self):
        # Grow in the unwrapped chart, depositing each short section
        # on both sides of a tile seam. A daughter is always attached.
        mat = np.zeros_like(self.x)
        rng = self.rng

        def branch(x, y, heading, width, length, level):
            steps = max(2, int(length / 3.1))
            curl = 0.
            for i in range(steps):
                curl = 0.73 * curl + 0.1 * rng.normal()
                heading += curl
                dx = 3.1 * np.cos(heading)
                dy = 3.1 * np.sin(heading)
                radius = width * (1 - 0.68 * i / steps)
                reach = int(np.ceil(radius + 4))
                delta = np.arange(-reach, reach + 1)
                u = int(np.floor(x)) + delta
                v = int(np.floor(y)) + delta
                ix = np.ix_(v % SIZE, u % SIZE)
                a = u - x
                b = v[:, None] - y
                t = np.clip((dx * a + dy * b) / (dx * dx + dy * dy), 0, 1)
                r2 = (a - t * dx) ** 2 + (b - t * dy) ** 2
                # Filter thin roots before sampling. Widen the section
                # but keep its integral proportional to radius squared.
                # Otherwise subpixel tips break up into isolated dots.
                width2 = radius ** 2 + 0.64
                stem = radius ** 2 * np.sqrt(np.maximum(width2 - r2, 0)) / width2
                mat[ix] = np.maximum(mat[ix], stem)
                x, y = x + dx, y + dy
                if level and i > 2 and rng.random() < 0.14:
                    split = heading + rng.choice([-1., 1.]) * rng.uniform(0.49, 1.18)
                    branch(x, y, split, radius * 0.55, length * 0.35, level - 1)

        for _ in range(57):
            branch(*self.rng.uniform(0, SIZE, 2), rng.uniform(0, np.pi * 2),
                   rng.uniform(0.96, 2.5), rng.uniform(45, 164), 2)
        return blur(mat, 0.55)

    def loam(self):
        # Water rounds the larger lumps, silt fills the low gaps between
        # smaller crumbs. Break up the smooth crust with collapsed pores.
        drift = self.noise(29)
        fines = self.noise(1.2)
        grit = self.noise(0.33)
        x = self.x + 7.7 * self.noise(16) + 1.16 * self.noise(2.1)
        y = self.y + 9.5 * self.noise(19) + 1.12 * self.noise(2.3)
        d, idx = self.edges(1060, x, y)
        bed = self.rng.uniform(-1, 1, 1060).astype("f")[idx]
        pan = ramp(0.51 + 0.31 * drift)
        cracks = np.exp(-0.69 * d) * pan
        relief = ramp(d / 18) * (0.88 + 0.59 * bed) * (0.48 + pan)
        crumbs = self.noise(3.7)
        crown = ramp(0.53 + 0.34 * crumbs + 0.10 * fines)
        pore = blur(ramp((-fines - 1.34) * 1.14), 0.42)
        roots = self.rootlets()
        exposed = ramp(0.74 - 0.42 * self.noise(4.8) + 0.09 * fines)
        fibre = roots * exposed
        field = (relief + 0.86 * crown + 0.29 * fines + 0.16 * grit
                 - 0.64 * pore - 1.76 * cracks + 0.94 * fibre)
        tone = (0.26 * bed + 0.17 * drift + 0.24 * fines + 0.27 * grit
                - 0.45 * pore - 0.41 * cracks + 0.83 * fibre)
        return field, tone

    def gneiss(self):
        # Integer winding leaves the same continuous, folded laminae at
        # opposite edges. Small faults offset the bands before weathering.
        x, y = self.x, self.y
        rough = self.noise(1.4)
        coarse = self.noise(22)
        u = x + 31 * self.noise(71) + 3.2 * self.noise(12)
        v = y + 26 * self.noise(56) + 2.7 * self.noise(8)
        d, idx = self.edges(57, u + rough, v + 0.73 * rough)
        shift = self.rng.uniform(-7., 7., 57).astype("f")[idx]
        band = v + 0.92 * rough + blur(shift, 1.15)
        pale = map_coordinates(self.noise((3.5, 55)), (band, u),
                               order=1, mode="grid-wrap")
        seams = map_coordinates(self.noise((0.88, 22)), (band, u),
                                order=1, mode="grid-wrap")
        quartz = ramp((pale + 0.24 * seams - 0.45) * 1.84)
        mica = ramp((-seams - 0.52 - 0.29 * pale) * 1.15)
        cracks = np.exp(-d * 0.52) * ramp(0.62 + 0.4 * self.noise(32))
        grit = self.noise(0.45)
        feldspar = ramp(0.9 * (rough + 0.58 * grit - 1.06))
        field = (1.16 * quartz - 0.68 * mica + 0.55 * feldspar + 0.21 * rough
                 + 0.11 * grit - 2.32 * cracks + 0.27 * coarse + 0.17 * pale)
        tone = (0.93 * quartz - 0.52 * mica + 0.46 * feldspar - 0.84 * cracks
                + 0.16 * grit + 0.12 * rough + 0.12 * coarse)
        return field, tone


def pack(field, tone):
    # Keep slopes linear except at rare very steep edges. The sum of
    # the differences over a whole tile is zero before clipping.
    field = blur(field, 0.66)
    def slope(axis):
        return 0.5 * (np.roll(field, 1, axis) - np.roll(field, -1, axis))

    local = field - 0.72 * blur(field, 1.86) - 0.28 * blur(field, 6.1)
    data = np.stack([slope(1), slope(0), tone, local], axis=-1)
    data -= data.mean(axis=(0, 1), dtype=np.float64)
    data *= [135., 135., 83., 119.]
    return np.clip(np.rint(data + 128), 0, 255).astype("u1")


def build(name):
    if name == "loam":
        return pack(*Field(3918).loam())
    if name == "gneiss":
        return pack(*Field(19075).gneiss())
    raise ValueError(name)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true", help="compare decoded pixels only")
    args = parser.parse_args()
    for name in ("loam", "gneiss"):
        path = OUT / f"{name}.png"
        data = build(name)
        if args.check:
            if not np.array_equal(data, np.asarray(Image.open(path))):
                raise SystemExit(f"different pixels in {path}")
        else:
            Image.fromarray(data).save(path)
        print(name, data.mean(axis=(0, 1)).round(3), data.std(axis=(0, 1)).round(2))
