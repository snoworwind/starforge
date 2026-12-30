"""Offline regression checks for the packed, articulated survey suit.

Run python3 tools/test_voyage_suit.py and python3 tools/voyage_suit.py --check.
"""
import io
import json
import unittest

import numpy as np
from PIL import Image

if __package__:
    from . import voyage_suit as suit
else:
    import voyage_suit as suit


class SuitTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        source = suit.OUTPUT.read_bytes()
        cls.size = len(source)
        length = int.from_bytes(source[12:16], "little")
        cls.doc = doc = json.loads(source[20:20 + length])

        def blob(index):
            view = doc["bufferViews"][index]
            start = 28 + length + view.get("byteOffset", 0)
            return memoryview(source)[start:start + view["byteLength"]]

        def read(index):
            a = doc["accessors"][index]
            dtype = {5121: "u1", 5123: "<u2", 5126: "<f4"}[a["componentType"]]
            return np.frombuffer(blob(a["bufferView"]), dtype).reshape(a["count"], -1)

        cls.images = [blob(im["bufferView"]) for im in doc["images"]]
        cls.parts = []
        for primitive in doc["meshes"][0]["primitives"]:
            part = {name: read(i) for name, i in primitive["attributes"].items()}
            part["triangles"] = read(primitive["indices"]).reshape(-1, 3)
            cls.parts.append(part)

    def test_single_skin_and_render_budget(self):
        self.assertEqual(len(self.doc["skins"]), 1)
        skin = self.doc["skins"][0]
        self.assertEqual([self.doc["nodes"][i]["name"] for i in skin["joints"]], [n for n, _ in suit.BONES])
        self.assertEqual(len(skin["joints"]), 15)
        self.assertEqual([p["material"] for p in self.doc["meshes"][0]["primitives"]], list(range(7)))
        self.assertEqual(len(self.images), 8)
        # Baseline limits keep the changes within the existing draw and
        # storage budgets, including the embedded textures and 16-bit indices.
        self.assertLessEqual(self.size, 8_046_424)
        self.assertLessEqual(sum(len(part["triangles"]) for part in self.parts), 120_302)
        self.assertLessEqual(sum(len(part["POSITION"]) for part in self.parts), 82_728)
        for part in self.parts:
            self.assertTrue(np.all(part["WEIGHTS_0"].sum(axis=1) == 255))
            self.assertTrue(np.all(part["JOINTS_0"] < 15))
            self.assertEqual(part["triangles"].dtype, np.dtype("<u2"))
            self.assertLess(part["triangles"].max(), len(part["POSITION"]))
            if "TANGENT" in part:
                n, t = part["NORMAL"], part["TANGENT"]
                np.testing.assert_allclose((n * t[:, :3]).sum(axis=1), 0.0, atol=1e-5)
                self.assertTrue(np.all(np.abs(t[:, 3]) == 1))

    def test_stitched_weave_has_thread_relief_and_roughness(self):
        cloth = self.doc["materials"][suit.CLOTH]
        pbr = cloth["pbrMetallicRoughness"]

        def pixels(ref):
            index = self.doc["textures"][ref["index"]]["source"]
            with Image.open(io.BytesIO(self.images[index])) as image:
                return np.asarray(image, float)

        albedo = pixels(pbr["baseColorTexture"])
        normal = pixels(cloth["normalTexture"])
        rough = pixels(pbr["metallicRoughnessTexture"])[:, :, 1]
        # Two seam rows, half a pattern on each edge of the repeating U tile.
        for x in (10, -11):
            self.assertGreater(albedo[:, x].mean(), albedo[:, 0].mean() + 40)
            self.assertLess(rough[:, x].mean(), rough[:, 256].mean() - 25)
            self.assertLess(normal[:, x - 1, 0].mean(), normal[:, x + 2, 0].mean() - 25)
            phase = albedo[:, x].reshape(64, 8, 3).mean(axis=(0, 2))
            self.assertGreater(np.ptp(phase), 75)
        normals = normal / 127.5 - 1
        np.testing.assert_allclose(np.linalg.norm(normals, axis=2), 1.0, atol=0.014)

    def test_tape_root_is_supported_by_soft_waist_through_full_yaw(self):
        cloth = self.parts[suit.CLOTH]
        triangles = cloth["triangles"].astype(int)
        pelvis = (cloth["JOINTS_0"][:, 0] == suit.HIPS) & (cloth["WEIGHTS_0"][:, 0] == 255)
        xyz = cloth["POSITION"][triangles[pelvis[triangles].all(axis=1)]]
        # Slice at the same height as eva_kit::harness, between texture rows.
        h = 0.92 + 0.093
        above = xyz[:, :, 1] > h
        crossing = above.any(axis=1) & ~above.all(axis=1)
        a = xyz[crossing]
        b = np.roll(a, -1, axis=1)
        cuts = (a[:, :, 1] > h) != (b[:, :, 1] > h)
        a, b = a[cuts], b[cuts]
        ring = a + (b - a) * ((h - a[:, 1]) / (b[:, 1] - a[:, 1]))[:, None]
        seg = ring[:, [0, 2]].reshape(-1, 2, 2)
        start, direction = seg[:, 0], seg[:, 1] - seg[:, 0]
        # Test actual segment intersections, including between seam vertices.
        for angle in np.arange(360) * np.pi / 180:
            ray = np.array([np.cos(angle), np.sin(angle)])
            side = np.array([-ray[1], ray[0]])
            with np.errstate(divide="ignore", invalid="ignore"):
                fraction = -(start @ side) / (direction @ side)
            use = (fraction >= 0) & (fraction <= 1)
            radii = (start[use] + direction[use] * fraction[use, None]) @ ray
            radius = 1 / np.linalg.norm(ray / [0.169, 0.121])
            self.assertTrue(np.any((radii > radius) & (radii < radius + 0.03)), angle)
        metal = self.parts[suit.METAL]
        rigid = metal["POSITION"][metal["JOINTS_0"][:, 0] == suit.HIPS]
        # The only metal on this section is local to the buckles.
        self.assertFalse(np.any((np.abs(rigid[:, 1] - h) < 0.05) & (np.abs(rigid[:, 2]) < 0.045)))

    def test_sewn_thigh_tapes_follow_the_same_blend_as_the_garment(self):
        cloth = self.parts[suit.CLOTH]
        p = cloth["POSITION"]
        for femur in (6, 12):
            for face in (-1, 1):
                # Centre columns of the suspension tapes are at U=0.
                # Exclude the rigid cinches on the outboard tool pouch.
                chosen = ((cloth["JOINTS_0"][:, 0] == femur) & (cloth["TEXCOORD_0"][:, 0] == 0)
                          & (np.abs(p[:, 0]) < 0.15)
                          & (p[:, 2] * face > 0.09) & (p[:, 1] > 0.815) & (p[:, 1] < 0.959))
                self.assertEqual(chosen.sum(), 4 if face < 0 else 10)
                y = p[chosen, 1]
                _, expected = suit.blend_weights(y, (suit.HIPS, 0.814, 0.96))
                self.assertTrue(np.all(cloth["JOINTS_0"][chosen, 1] == suit.HIPS))
                # The return face is offset by 3 mm from the seam centreline.
                np.testing.assert_allclose(cloth["WEIGHTS_0"][chosen, 1] / 255, expected, atol=0.025)

    def test_short_bellows_spread_bend_over_the_whole_sleeve(self):
        for limits in [(1.077, 1.178), (0.469, 0.58), (1.16, 1.012)]:
            _, w = suit.blend_weights(np.linspace(*limits, 101), (0, *limits))
            np.testing.assert_allclose(w[[0, 50, 100]], [0, 0.5, 1])
            # A full smoothstep concentrates 1.5 times the average bend at
            # mid-span and folds the inner gusset during a sprint.
            self.assertTrue(np.all((np.diff(w) > 0.008) & (np.diff(w) < 0.011)))

    def test_hinge_axes_and_glove_contact_envelope(self):
        metal = self.parts[suit.METAL]
        positions = np.concatenate([part["POSITION"] for part in self.parts])
        joints = np.concatenate([part["JOINTS_0"][:, 0] for part in self.parts])
        for s, arm in [(-1, 3), (1, 9)]:
            for joint, radius in [(arm + 1, 0.024), (arm + 4, 0.026)]:
                pivot = np.array(suit.BONES[joint][1])
                pins = metal["POSITION"][metal["JOINTS_0"][:, 0] == joint]
                radii = np.linalg.norm(pins[:, 1:] - pivot[1:], axis=1)
                self.assertGreaterEqual(np.isclose(radii, radius * 0.82).sum(), 32)
            hand = positions[joints == arm + 2] * [s, 1, 1]
            self.assertTrue(np.all(hand >= [0.222, 0.688, -0.162]))
            self.assertTrue(np.all(hand <= [0.342, 0.896, -0.035]))
            # The resting hand keeps four individual pads and an opposed thumb.
            for i, stretch in enumerate([1.0, 1.09, 1.0, 0.81]):
                tip = np.array([0.302, 0.797 + 0.002 * i, -0.124 + 0.0242 * i])
                tip += stretch * np.array([-0.047, -0.09, 0.003])
                self.assertLess(np.linalg.norm(hand - tip, axis=1).min(), 0.011)
            self.assertLess(np.linalg.norm(hand - [0.236, 0.78, -0.129], axis=1).min(), 0.014)

    def test_pack_clears_the_twelve_runtime_nozzle_lips(self):
        # Fixed to the thorax like eva_kit::propulsion_pack. Other limbs
        # are covered by the runtime tests for articulated suit poses.
        panels = []
        for p in self.parts:
            faces = p["triangles"]
            rigid = p["JOINTS_0"][:, 0] == suit.BODY
            panels.append(p["POSITION"][faces[rigid[faces].all(axis=1)]])
        panels = np.concatenate(panels)
        angles = np.arange(64) * np.pi / 32
        directions = np.array([np.cos(angles), np.sin(angles)])
        for s in (-1, 1):
            for end in (-1, 1):
                port = np.array([s * 0.149, 1.301 + end * 0.12, 0.261])
                for origin, axis in [(port, end * suit.Y), (port, suit.Z),
                                     (port + s * 0.006 * suit.X, s * 0.8 * suit.X - 0.6 * suit.Z)]:
                    u = suit.unit(np.cross(suit.X, axis))
                    local = (panels - origin) @ np.array([u, np.cross(axis, u), axis]).T
                    # Clip to the flared region. A separating line between
                    # each projected triangle and the 22 mm opening proves
                    # clearance over the whole triangle, including its edges.
                    local[:, :, 2] -= 0.037
                    keep = (local[:, :, 2].max(axis=1) >= 0)
                    keep &= (local[:, :, :2].max(axis=1) >= -0.022).all(axis=1)
                    keep &= (local[:, :, :2].min(axis=1) <= 0.022).all(axis=1)
                    for tri in local[keep]:
                        polygon = list(tri[tri[:, 2] >= 0])
                        for a, b in zip(tri, np.roll(tri, 1, axis=0)):
                            if (a[2] < 0) != (b[2] < 0):
                                polygon.append(a + (b - a) * a[2] / (a[2] - b[2]))
                        support = np.array(polygon)[:, :2] @ directions
                        self.assertGreater(support.min(axis=0).max(), 0.022, (origin, axis))


if __name__ == "__main__":
    unittest.main()
