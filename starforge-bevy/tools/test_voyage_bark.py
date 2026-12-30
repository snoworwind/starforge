"""Physical invariants of the shipped linear bark relief fields."""
import unittest

import numpy as np
from PIL import Image

if __package__:
    from . import voyage_bark as bark
else:
    import voyage_bark as bark


def tile(kind):
    with Image.open(bark.OUT / f"bark_{kind}.png") as src:
        assert src.mode == "RGBA"
        assert src.size == (bark.WIDTH, bark.HEIGHT)
        return np.array(src, dtype=float)


def difference(field, axis):
    return np.roll(field, -1, axis) - np.roll(field, 1, axis)


class Bark(unittest.TestCase):
    def test_gradients_have_a_common_height_field_across_both_wraps(self):
        for kind in bark.KINDS:
            with self.subTest(kind=kind):
                field = tile(kind)
                # Mixed partials commute, including on the wrapped edges.
                # Two central differences cost at most one quantization
                # step per axis. Exclude clipping as a source of bias.
                du = .65 / (127*bark.WIDTH)
                dv = 2.4 / (127*bark.HEIGHT)
                curl = (difference(field[..., 0], 0)*du -
                        difference(field[..., 1], 1)*dv)
                self.assertLessEqual(abs(curl).max(), du + dv + 1.e-12)
                self.assertLess(abs(field[..., :2] - 128).max(), 127)
                # No bright border or neutral gutter is needed here.
                for axis in (0, 1):
                    steps = abs(field - np.roll(field, 1, axis))
                    edge = steps.take(0, axis=axis).mean(axis=0)
                    mean = steps.mean(axis=(0, 1))
                    self.assertTrue(np.all(edge < 1.65*mean))
                    self.assertTrue(np.all(edge > .45*mean))

    def test_plate_scales_split_more_often_than_longitudinal_ridges(self):
        ratios = []
        for kind in bark.KINDS:
            field = tile(kind)
            self.assertLess(abs(field[..., 2].mean() - 128.), .05)
            self.assertGreater(field[..., 2].std(), 15)
            self.assertGreater(field[..., 3].std(), 8)
            self.assertGreaterEqual(field[..., 3].min(), 137)
            pigment = field[..., 2]
            ratios.append(abs(difference(pigment, 1)).mean() /
                          abs(difference(pigment, 0)).mean())
        ridges, plates, pores = ratios
        self.assertGreater(ridges, plates*1.1)
        self.assertGreater(plates, 1.25)
        self.assertLess(pores, .9)


if __name__ == "__main__":
    unittest.main()
