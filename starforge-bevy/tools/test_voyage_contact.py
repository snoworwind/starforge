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
        grid = np.full((40, 40, 5), np.nan)
        raw = contact.OUT.with_name("strut.bin").read_bytes()
        for x, z, right, end, *heights in struct.iter_unpack("<4b5h", raw):
            region = grid[z+20:end+20, x+20:right+20]
            self.assertTrue(region.size and np.isnan(region).all())
            self.assertTrue(np.all(np.diff(heights) >= 0))
            region[:] = np.array(heights) * .01
        for model in contact.MODELS:
            parts, values = contact.mesh(model)
            attrs = parts[7]["attributes"]
            points = values(attrs["POSITION"]).reshape(-1, 3).astype(float)
            weight = values(attrs["TEXCOORD_1"]).reshape(-1, 2)[:, 0].astype(float)
            pair = (points[:, 2] > -12).astype(int) + (points[:, 2] > 8)
            x = abs(points[:, 0]) - np.array([4.849, 7.138, 10.842])[pair]
            z = points[:, 2] - np.array([-21.975, -2.388, 20.988])[pair]
            def profile_at(u, v):
                return grid[np.floor(v*8).astype(int)+20, np.floor(u*8).astype(int)+20]

            profile = profile_at(x, z)
            faces = values(parts[7]["indices"]).reshape(-1, 3)
            rng = np.random.default_rng(987654)
            self.assertTrue(np.isfinite(profile).all())
            stops = np.array([-2.85, -1.8, 0., 1.8, 2.85])
            strokes = np.unique(np.r_[np.linspace(-2.85, 2.85, 17), stops, -1.7815, 1.7815])
            count = 0
            # Apply the rig's actual morph followed by its GPU transform.
            for stroke in strokes:
                fitted = points[:, 1] + weight * stroke
                floor = -10.4 + stroke
                i = min(np.searchsorted(stops, stroke, side='right'), len(stops)-1)
                f = (stroke - stops[i-1]) / (stops[i] - stops[i-1])
                def lower_limit(table):
                    bound = np.maximum(table[:, i-1]*(1-f) + table[:, i]*f, floor)
                    return np.minimum(bound, -5.96*.92 + .08*bound)

                bottom = lower_limit(profile)
                amp = min(.082*np.sqrt(2), .1*(1/.34 - abs(stroke)))
                delta = 4*amp*weight*(1-weight)
                # Long slanted members cross cells that contain no vertex.
                # Probe one interior point per face and pose. Interpolate
                # deformed positions, not the nonlinear weight function.
                bary = rng.dirichlet([.6, .6, .6], len(faces))

                def interior(channel):
                    return (channel[faces]*bary).sum(axis=1)

                limit = lower_limit(profile_at(interior(x), interior(z)))
                for spring in (-1., 1.):
                    contact_y = interior(fitted + delta*spring)
                    self.assertTrue((contact_y >= limit-1e-5).all(), (model, stroke, spring))
                for travel in (0., .02, .1, .32, .7, 1.):
                    scale = .08 + .92*travel
                    for spring in (-1., -.15, 0., .52, 1.):
                        local = fitted + delta*spring*travel
                        y = local*scale - 5.96*(1-scale)
                        self.assertTrue((y >= bottom-1e-5).all(), (model, stroke, travel, spring))
                        self.assertLess(y.max(), -5.50)
                        count += len(y)
            print(model, count, "posed gear vertices")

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
