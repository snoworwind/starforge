"""Bake seamless bark relief, exposed wood and roughness in linear RGBA.

Run with Python 3, NumPy, SciPy and Pillow. All fields are periodic, including
the ends of the branch. No photographic source or external assets required.
"""
import argparse
from pathlib import Path

import numpy as np
from PIL import Image
from scipy.ndimage import gaussian_filter, map_coordinates

OUT = Path(__file__).resolve().parents[1] / "assets/voyage/surface"
KINDS = ("ridges", "plates", "lenticels")
WIDTH, HEIGHT = 256, 1024
Y, X = np.indices((HEIGHT, WIDTH), dtype=float)


def ramp(lo, hi, value):
    t = np.clip((value - lo) / (hi - lo), 0, 1)
    return t*t*(3 - 2*t)


def blur(v, sigma):
    return gaussian_filter(v, sigma, mode="wrap")


def relief(kind):
    rng = np.random.default_rng(31903 + KINDS.index(kind))

    def noise(nx, ny):
        p = rng.standard_normal((ny, nx))
        return map_coordinates(p, [Y*ny/HEIGHT, X*nx/WIDTH], mode="grid-wrap")

    # Longitudinal fibres diverge around old branch scars. Warp both
    # the cell coordinates and the tears underneath the flaking scales.
    x = X + 6.5*noise(6, 9) + 2*noise(15, 37) + .43*noise(61, 136)
    y = Y + 6*noise(6, 15) + 2*noise(20, 73) + .55*noise(86, 120)
    fibre = noise(82, 67)
    grit = noise(155, 490)
    field = noise(15, 24)
    scar = np.zeros_like(X)
    if kind == "lenticels":
        # Discontinuous cork lips. Long scars split toward the ends
        # and the brighter lower edge follows the recessed centre.
        for _ in range(530):
            cx = rng.integers(WIDTH)
            cy = rng.integers(HEIGHT)
            length = rng.uniform(2., 11.)*rng.choice([1., 1., 1., 2.3])
            width = rng.uniform(.5, 1.45) + length*.018
            rows = np.arange(cy-10, cy+11) % HEIGHT
            cols = np.arange(cx-32, cx+33) % WIDTH
            local = np.ix_(rows, cols)
            dx = np.arange(-32, 33)[None, :] / length
            dy = (np.arange(-10, 11)[:, None] + dx*rng.uniform(-2.0, 2.0)
                  + .8*dx*dx + .39*grit[local])/width
            radius = np.hypot(dx, dy)
            scar[local] += (1 - ramp(.36, 1.18, radius))*(1 + .2*grit[local])
        scar = np.minimum(1., scar)
        lip = blur(scar, (1.7, .8)) - .5*scar
        fissure = ramp(.38, .85, scar)
        film = ramp(-.1, .5, noise(6, 100) + .18*grit)
        height = .36*field + .15*fibre + .08*grit + .24*film - 1.27*scar + 1.6*lip
        pigment = .08*field + .07*film - .92*scar + .24*lip + .04*grit
        roughness = .71 + .17*scar + .06*film + .034*grit
    else:
        plates = kind == "plates"
        nx, ny = (12, 20) if plates else (18, 9)
        # Vary the age and depth of neighbouring scales. The occasional
        # bridge interrupts a split before it can form a closed polygon.
        crosscut = noise(11, 44)
        bridge = ramp(.28, 1.34, crosscut + .26*grit)
        if plates:
            y += 4*noise(9, 34) + 1.14*grit
        else:
            x += .38*grit
        # Weighted Voronoi distance in elongated wood cells. Index the
        # random offsets on the torus but measure the unwrapped distances.
        centres = rng.uniform(.13, .87, (ny, nx, 2))
        ages = rng.random((ny, nx))
        u, v = x*nx/WIDTH, y*ny/HEIGHT
        ix, iy = np.floor(u).astype(int), np.floor(v).astype(int)
        first = np.full_like(X, 100.)
        second = first.copy()
        age = np.zeros_like(X)
        for j in range(-2, 3):
            for i in range(-2, 3):
                cell = ((iy+j) % ny, (ix+i) % nx)
                a, b = np.moveaxis(centres[cell], -1, 0)
                d = (u-ix-i-a)**2 + (v-iy-j-b)**2
                age = np.where(d < first, ages[cell], age)
                second = np.minimum(second, np.maximum(d, first))
                first = np.minimum(first, d)
        gap = np.sqrt(second) - np.sqrt(first)
        crack = 1 - ramp(.005, .16 if plates else .24, gap)
        crack *= 1 - .83*bridge
        fissure = blur(crack, .55)
        core = (1 - ramp(.0, .51, gap))*(1-.61*bridge)
        rim = ramp(.06, .22, gap)*(1-ramp(.22, .28, gap))*(1 - bridge)
        # Secondary rifts die out at the edge of each plate.
        thread = np.sin((x+1.2*fibre)*(2*np.pi*39/WIDTH) + field)
        rift = ramp(.45, 1., thread)*ramp(-.68, .46, fibre)*(1-crack)
        weather = ramp(.13, .9, fibre + .28*grit)*ramp(-.3, .9, field)
        lift = blur(age, .68)*(1-core)*(1.6 if plates else .52)
        lift += rim*(.74 if plates else .29)
        height = (lift + .39*field + .27*fibre + .14*grit - 1.8*core
                  - (2.65 if plates else 1.85)*fissure - 1.18*rift + .45*weather)
        pigment = (.19*lift + .15*weather + .10*fibre + .06*grit
                   - .53*fissure - .17*core - .3*rift + .17*rim)
        roughness = .83 + .13*core - .115*weather + .04*grit - .045*lift
    # Relief is measured in millimetres. Encode derivatives in metres
    # per full UV period. The shader reconstructs a world-space gradient.
    h = blur(height, .62)

    def slope(axis, size, limit):
        delta = (np.roll(h, -1, axis) - np.roll(h, 1, axis))*.0005*size
        return 128 + 127*np.clip(delta/limit, -1., 1.)

    albedo = pigment - pigment.mean()
    channels = [slope(1, WIDTH, .65), slope(0, HEIGHT, 2.4),
                128 + 125*albedo, 255*np.clip(roughness, .54, .99)]
    return np.clip(np.rint(np.stack(channels, axis=-1)), 0, 255).astype('uint8')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    for kind in KINDS:
        path = OUT / f"bark_{kind}.png"
        pixels = relief(kind)
        if args.check:
            with Image.open(path) as saved:
                np.testing.assert_array_equal(pixels, np.asarray(saved))
        else:
            Image.fromarray(pixels).save(path)
        print(kind, pixels.mean(axis=(0, 1)).round(2), path.stat().st_size)


if __name__ == "__main__":
    main()
