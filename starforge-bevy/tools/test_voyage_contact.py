"""Independent geometric checks for the committed landing envelopes."""
from pathlib import Path
import json
import struct
import unittest

import numpy as np

if __package__:
    from . import voyage_contact as contact
else:
    import voyage_contact as contact


def shell(path: Path):
    glb = path.read_bytes()
    size = struct.unpack_from("<I", glb, 12)[0]
    doc = json.loads(glb[20:20 + size])

    def view(index):
        acc = doc["accessors"][index]
        stream = doc["bufferViews"][acc["bufferView"]]
        start = 28 + size + stream.get("byteOffset", 0) + acc.get("byteOffset", 0)
        components = {"VEC3": 3, "SCALAR": 1}[acc["type"]]
        dtype = {5126: "<f4", 5125: "<u4", 5123: "<u2"}[acc["componentType"]]
        return np.frombuffer(glb, dtype, acc["count"] * components, start)

    for part in contact.SHELL:
        element = doc["meshes"][0]["primitives"][part]
        points = view(element["attributes"]["POSITION"]).reshape(-1, 3)
        yield points[view(element["indices"]).reshape(-1, 3)].astype(np.float64)


class TestContact(unittest.TestCase):
    def test_all_vertices_edge_midpoints_and_faces_in_committed_envelope(self):
        # These probes do not use the clipping or reduction code.
        grid = np.fromfile(contact.OUT, "<i2").reshape(4, 160, 112, 2)
        for model, cells in zip(contact.MODELS, grid, strict=True):
            path = contact.ROOT / "assets/voyage/ships" / (model + ".glb")
            count = 0

            def check(points):
                nonlocal count
                x = np.floor(points[:, 0] * 2).astype(int) + 56
                z = np.floor(points[:, 2] * 2).astype(int) + 80
                lo, hi = cells[z, x].T
                y = points[:, 1] * 100
                covered = (lo <= y + 1e-6) & (y <= hi + 1e-6)
                if not covered.all():
                    i = np.flatnonzero(~covered)[0]
                    self.fail(f"{model} {points[i]} outside {lo[i]}..{hi[i]} cm")
                count += len(points)

            for tri in shell(path):
                check(tri.reshape(-1, 3))
                check(tri.mean(axis=1))
                check(((tri + np.roll(tri, 1, axis=1)) / 2).reshape(-1, 3))
                # Long panels need interior coverage far from their edges.
                panel = tri[np.ptp(tri, axis=1).max(axis=1) >= 2.]
                for j in range(1, 16):
                    for k in range(1, 16 - j):
                        check((panel[:, 0] * j + panel[:, 1] * k +
                               panel[:, 2] * (16 - j - k)) / 16)
            print(model, count, "surface probes")

    def test_compressed_and_retracting_gear_against_the_packed_contact_map(self):
        grid = np.full((40, 40, 3), np.nan)
        raw = contact.OUT.with_name("strut.bin").read_bytes()
        for x, z, right, end, lo, rest, hi in struct.iter_unpack("<4b3h", raw):
            region = grid[z+20:end+20, x+20:right+20]
            self.assertTrue(region.size and np.isnan(region).all())
            self.assertLessEqual(lo, rest)
            self.assertLessEqual(rest, hi)
            region[:] = np.array((lo, rest, hi)) * .01
        for model in contact.MODELS:
            parts, values = contact.mesh(model)
            attrs = parts[7]["attributes"]
            points = values(attrs["POSITION"]).reshape(-1, 3).astype(float)
            weight = values(attrs["TEXCOORD_1"]).reshape(-1, 2)[:, 0].astype(float)
            pair = (points[:, 2] > -12).astype(int) + (points[:, 2] > 8)
            x = abs(points[:, 0]) - np.array([4.849, 7.138, 10.842])[pair]
            z = points[:, 2] - np.array([-21.975, -2.388, 20.988])[pair]
            lo, rest, hi = grid[np.floor(z*8).astype(int)+20, np.floor(x*8).astype(int)+20].T
            self.assertTrue(np.isfinite(rest).all())
            # Apply the rig's actual morph followed by its GPU transform.
            for stroke in np.linspace(-2.85, 2.85, 13):
                fitted = points[:, 1] + weight * stroke
                floor = -10.4 + stroke
                limit = lo if stroke < 0 else hi
                bound = np.maximum(rest + (limit-rest)*abs(stroke)/2.85, floor)
                bottom = np.minimum(.952 * bound + .048 * floor,
                                    -5.96*.872 + .08*bound + .048*floor)
                for travel in (.08, .10, .128, .32, .7, 1.):
                    for spring in (0., .024, .048):
                        scale = max(.08, travel - spring)
                        local = fitted + (travel-scale)/scale * stroke
                        y = local * scale - 5.96 * (1-travel) - 10.4 * (travel-scale)
                        self.assertTrue((y >= bottom-1e-5).all(), (model, stroke, travel))
                        self.assertLess(y.max(), -5.50)
            print(model, len(points)*13*6*3, "posed gear vertices")

    def test_vertical_and_degenerate_faces_survive_grid_plane_contact(self):
        tri = np.array([[[0., -4., 0.], [0., 5., 0.], [0., 1., 2.]],
                        [[0., 0., 0.], [0., 0., 0.], [0., 0., 0.]],
                        [[0., -1., 0.], [0., 1., 0.], [-1., 4., 0.]]])
        lo, hi = contact.clipped(tri, np.zeros((3, 2), dtype=int))
        np.testing.assert_allclose(lo, [-4., 0., -1.])
        np.testing.assert_allclose(hi, [5., 0., 1.])

    def test_slope_is_clipped_at_cell_corners_without_filling_empty_diagonals(self):
        tri = np.array([[[0., 0., 0.], [8., 8., 0.], [0., -4., 8.]]])
        cells = np.array([[3, 5], [12, 12], [8, 8]])
        lo, hi = contact.clipped(np.repeat(tri, 3, axis=0), cells)
        self.assertAlmostEqual(lo[0], 0.)
        self.assertAlmostEqual(hi[0], 0.75)
        self.assertGreater(lo[1], hi[1])
        self.assertAlmostEqual(lo[2], 2.)
        self.assertAlmostEqual(hi[2], 2.)


if __name__ == "__main__":
    unittest.main()
