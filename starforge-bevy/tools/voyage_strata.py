"""Periodic, band-limited relief field for the five rocky Sol worlds.
R/G are signed slopes, B is mineral cover and A is valley occlusion.
Run with numpy and Pillow to rebuild the packed, linear texture.
"""
from pathlib import Path
import numpy as np
from PIL import Image

def build(size=1024):
    rng = np.random.default_rng(762033)
    y, x = (np.indices((size, size)) + .5) / size

    def layer(width, u=x, v=y):
        field = rng.standard_normal((width, width))
        a, b = u * width, v * width
        i, j = np.floor(a).astype(int), np.floor(b).astype(int)
        a, b = a-i, b-j
        a, b = a**2 * (3.-2.*a), b**2 * (3.-2.*b)
        left = field[j%width, i%width]*(1.-a) + field[j%width, (i+1)%width]*a
        right = field[(j+1)%width, i%width]*(1.-a) + field[(j+1)%width, (i+1)%width]*a
        return left*(1.-b)+right*b

    def warp():
        return .034*layer(5) + .012*layer(13) + .0027*layer(44)
    u, v = x + warp(), y + warp()
    mountain = np.zeros_like(u)
    weight = np.ones_like(u)
    for freq in (5, 10, 20, 40, 80, 160, 320):
        vein = np.exp(-1.65*abs(layer(freq,u,v)))
        mountain += (vein-.4) * weight * (5/freq)**.77
        weight = .32 + .68*vein
    stone = layer(11, u, v) + .52*layer(37, u, v) + .28*layer(122)
    height = mountain + .14*stone + .016*layer(423)
    def slope(axis):
        return .5 + .45*np.tanh(7.5*(np.roll(height,1,axis)-np.roll(height,-1,axis)))
    # Occlusion follows recessed channels, including fine fractures.
    wide = sum(np.roll(height, t, ax) for t in (-10,-4,4,10) for ax in (0,1)) / 8.
    packed = np.stack([slope(1),slope(0),.5+.39*np.tanh(stone*.76+mountain),
                       .5+.40*np.tanh((height-wide)*6.4)],axis=2)
    return Image.fromarray(np.uint8(np.rint(255*packed)))

if __name__ == "__main__":
    build().save(Path(__file__).resolve().parents[1]/"assets/voyage/surface/strata.png")
