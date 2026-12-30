"""Bake dry stone ORM from the bundled CC0 Poly Haven colour and GL normals.

Run with Python 3, NumPy, SciPy and Pillow. This is a visual estimate of
weathering and mineral polish, not measured roughness or ground elevation.
All distances refer to texels of the same repeating source tile.
"""
import argparse
from pathlib import Path

import numpy as np
from PIL import Image
from scipy import fft
from scipy.ndimage import gaussian_filter

ROOT = Path(__file__).resolve().parents[1] / "assets/voyage/surface"
OUT = ROOT / "rock_boulder_dry_orm.png"


def source(suffix):
    with Image.open(ROOT / f"rock_boulder_dry_{suffix}.jpg") as image:
        return np.array(image.convert("RGB"), dtype=float) / 255


def relief(normal):
    # Positive green points UP the image in the GL source. Array rows
    # increase downwards. Solve for the nearest integrable gradient in a
    # periodic domain, damping drift over distances beyond the AO kernel.
    h, w = normal.shape[:2]
    nx, ny, nz = np.moveaxis(normal, -1, 0)
    scale = 1 / np.maximum(nz, .4)
    x = 2*np.pi*fft.rfftfreq(w)[None, :]
    y = 2*np.pi*fft.fftfreq(h)[:, None]
    slope = x*fft.rfft2(-nx*scale) + y*fft.rfft2(ny*scale)
    return fft.irfft2(-1j*slope / (x*x + y*y + .01**2), s=(h, w))


def derivative(z, axis):
    return (np.roll(z, -1, axis) - np.roll(z, 1, axis)) * .5


def visibility(z, dx, dy):
    # Eight azimuths, near grains through deep seams. Measure each
    # elevation above the local tangent so a tilted facet stays lit.
    blocked = np.zeros_like(z)
    for u, v in ((1, 0), (0, 1), (1, 1), (1, -1)):
        length = np.hypot(u, v)
        tangent = (u*dx + v*dy)/length
        for sign in (-1, 1):
            horizon = np.zeros_like(z)
            for d in (1, 2, 4, 8, 16, 32, 64):
                sample = np.roll(z, (-sign*v*d, -sign*u*d), (0, 1))
                np.maximum(horizon, (sample-z)/(d*length) - sign*tangent, out=horizon)
            # Cosine-weighted fraction below this apparent horizon.
            blocked += horizon**2 / (1 + horizon**2)
    return 1 - blocked/8


def blur(a, radius):
    return gaussian_filter(a, radius, mode="wrap")


def bake(rgb, normal):
    z = relief(normal)
    dx, dy = derivative(z, 1), derivative(z, 0)
    ao = visibility(z, dx, dy)
    # Grain variance at two scales distinguishes broken faces from
    # polished ones of equal inclination. Keep bright inclusions subtle
    # on rough fractures and in dust-filled fissures.
    variance = blur(dx*dx + dy*dy, 2) - blur(dx, 2)**2 - blur(dy, 2)**2
    grit = np.clip(np.sqrt(np.maximum(variance, 0))/.14, 0, 1)
    recess = np.tanh((blur(z, 8) - z)/.46)
    luma = rgb @ np.array([.2126, .7152, .0722])
    crystal = np.clip((blur(luma, .7) - blur(luma, 8))/.14, 0, 1)
    roughness = .68 + .21*grit + .095*recess - .16*crystal*(1-grit)
    # StandardMaterial samples linear R for indirect occlusion, G for
    # perceptual roughness, B for metallic. Exposed minerals are dielectric.
    orm = np.stack([ao, np.clip(roughness, .46, .97), np.zeros_like(z)], axis=-1)
    return np.rint(orm*255).astype(np.uint8)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    pixels = bake(source("diff"), 2*source("nor_gl") - 1)
    if args.check:
        with Image.open(OUT) as image:
            np.testing.assert_array_equal(np.asarray(image), pixels)
    else:
        Image.fromarray(pixels).save(OUT)
    print(OUT.name, pixels.mean(axis=(0, 1)).round(2), OUT.stat().st_size)


if __name__ == "__main__":
    main()
