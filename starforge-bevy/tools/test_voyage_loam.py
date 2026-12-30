"""Check the wrapped relief, scan handedness and distant mip response."""
import unittest

import numpy as np
from PIL import Image
from scipy.ndimage import label

if __package__:
    from . import voyage_loam as soil
else:
    import voyage_loam as soil


def tile(name):
    with Image.open(soil.OUT / name) as image:
        return np.asarray(image, dtype=np.float32) - 128


def delta(a, axis):
    return np.roll(a, 1, axis) - np.roll(a, -1, axis)


class Soil(unittest.TestCase):
    def test_common_height_on_both_sides_of_the_seam(self):
        for name in ("loam", "gneiss"):
            with self.subTest(name=name):
                data = tile(name + ".png")
                self.assertEqual(data.shape, (1024, 1024, 4))
                # Equality of mixed partials to within four rounding
                # errors away from pixels where the slope saturates.
                x, y = data[..., 0], data[..., 1]
                clipped = (abs(x) >= 127) | (abs(y) >= 127)
                valid = ~np.logical_or.reduce([
                    np.roll(clipped, sign, axis) for sign in (1, -1) for axis in (0, 1)
                ])
                self.assertGreater(valid.mean(), 0.99)
                self.assertLessEqual(abs(delta(x, 0) - delta(y, 1))[valid].max(), 2)
                for axis in (0, 1):
                    gaps = abs(data - np.roll(data, 1, axis))
                    edge = gaps.take(0, axis).mean(0)
                    self.assertTrue(np.all(edge < 1.5 * gaps.mean((0, 1))))

    def test_veins_are_directional_while_soil_is_isotropic(self):
        for name, low, high in (("loam", 0.95, 1.05), ("gneiss", 1.25, 1.6)):
            x, y, pigment, relief = tile(name + ".png").std((0, 1), dtype=np.float64)
            self.assertTrue(low < y / x < high)
            self.assertGreater(min(pigment, relief), 28)

    def test_distant_tiles_keep_colour_longer_than_relief(self):
        for name in ("loam", "gneiss"):
            data = tile(name + ".png")
            while len(data) > 1:
                n = len(data) // 2
                data = np.rint(data.reshape(n, 2, n, 2, 4).mean((1, 3)))
                if n == 16:
                    self.assertGreater(data[..., 2].std(), 9)
                    self.assertLess(data[..., :2].std(), 2)
            self.assertLessEqual(abs(data).max(), 1)

    def test_fine_roots_do_not_dissolve_into_isolated_pixels(self):
        class RootProbe(soil.Field):
            def rootlets(self):
                self.mat = super().rootlets()
                return self.mat

        # Capture roots at the production point in the random sequence,
        # before the final exposure mask buries parts of each filament.
        field = RootProbe(3918)
        field.loam()
        roots = field.mat > 0.02
        # A daughter is attached to its parent. Allow extra components
        # where a root crosses a wrapped edge or tapers below resolution.
        ids, count = label(roots, np.ones((3, 3)))
        self.assertLess(count, 100)
        self.assertLess(np.count_nonzero(np.bincount(ids.ravel())[1:] < 16), 20)
        self.assertTrue(0.03 < roots.mean() < 0.08)
        self.assertTrue(np.any(roots[0] & roots[-1]))
        self.assertTrue(np.any(roots[:, 0] & roots[:, -1]))

    def test_scans_point_up_the_image(self):
        for name in ("grass_ground", "forest_ground_04", "aerial_grass_rock",
                     "rock_face_03", "rock_boulder_dry", "coast_sand_01", "snow_02", "moon_01"):
            with self.subTest(name=name):
                xyz = tile(name + "_nor_gl.jpg")
                xy = xyz[..., :2] / xyz[..., 2:].clip(50)
                a = delta(xy[..., 0], 0)
                b = delta(xy[..., 1], 1)
                self.assertLess(np.mean(abs(a + b)), np.mean(abs(a - b)))


if __name__ == "__main__":
    unittest.main()
