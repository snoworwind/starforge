"""Regression checks for the periodic dry-stone ORM bake."""
import unittest

import numpy as np
from PIL import Image

if __package__:
    from . import voyage_rock as rock
else:
    import voyage_rock as rock


class DryRock(unittest.TestCase):
    def test_gl_normals_recover_the_same_relief_on_both_axes(self):
        y, x = np.indices((43, 64), dtype=float)
        sx = 4*np.pi/64
        sy = 6*np.pi/43
        z = .7*np.sin(sx*x) + .4*np.cos(sy*y)
        gl = np.stack([-.7*sx*np.cos(sx*x), -.4*sy*np.sin(sy*y), np.ones_like(x)], -1)
        gl /= np.linalg.norm(gl, axis=-1, keepdims=True)
        np.testing.assert_allclose(rock.relief(gl), z, atol=.0022)
        rgb = np.repeat((.5 + .1*z)[..., None], 3, axis=2)
        roll = lambda v: np.roll(v, (13, -9), (0, 1))
        np.testing.assert_array_equal(rock.bake(roll(rgb), roll(gl)), roll(rock.bake(rgb, gl)))

    def test_horizon_occludes_a_groove_but_leaves_the_ridge_lit(self):
        z = np.zeros((47, 47))
        z[:, 21:26] = -3.
        ao = rock.visibility(z, rock.derivative(z, 1), rock.derivative(z, 0))
        self.assertLess(ao[23, 23], .85)
        self.assertEqual(ao[23, 0], 1.)
        self.assertTrue(np.all((0 <= ao) & (ao <= 1)))

    def test_linear_channels_and_wrap_of_shipped_dielectric(self):
        with Image.open(rock.OUT) as src:
            self.assertEqual(src.mode, "RGB")
            self.assertEqual(src.size, (1024, 1024))
            orm = np.array(src, dtype=float)/255
        ao, roughness, metal = np.moveaxis(orm, -1, 0)
        self.assertFalse(metal.any())
        self.assertGreater(ao.mean(), .95)
        self.assertLess(np.percentile(ao, 1), .98)
        self.assertTrue(np.all((roughness >= .45) & (roughness <= .98)))
        self.assertGreater(roughness.std(), .05)
        self.assertGreater(roughness[ao < .95].mean(), roughness[ao == 1].mean())
        for axis in (0, 1):
            diff = np.abs(orm - np.roll(orm, 1, axis=axis))
            edge = diff.take(0, axis=axis).mean(axis=0)
            self.assertTrue(np.all(edge <= 1.5*diff.mean(axis=(0, 1))))


if __name__ == "__main__":
    unittest.main()
