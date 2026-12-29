"""Run python3 tools/test_voyage_finish.py to check the shared armour maps."""
import json
from pathlib import Path
import unittest

import numpy as np
from PIL import Image

if __package__:
    from . import voyage_finish as finish
    from .voyage_contact import MODELS
    from .voyage_surface import service_wear
else:
    import voyage_finish as finish
    from voyage_contact import MODELS
    from voyage_surface import service_wear

ROOT = Path(__file__).resolve().parents[1] / "assets/voyage/ships"


def ship_mesh(name):
    data = (ROOT / f"{name}.glb").read_bytes()
    length = int.from_bytes(data[12:16], "little")
    doc = json.loads(data[20:20+length])

    def read(key):
        a = doc["accessors"][key]
        view = doc["bufferViews"][a["bufferView"]]
        start = 28+length+view.get("byteOffset", 0)+a.get("byteOffset", 0)
        dtype = np.dtype({5123: "<u2", 5125: "<u4", 5126: "<f4"}[a["componentType"]])
        return np.frombuffer(data, dtype, view["byteLength"]//dtype.itemsize, start)

    return doc["meshes"][0]["primitives"], read


class FinishTests(unittest.TestCase):
    def test_expansion_joints_and_fired_glass_share_the_hull_atlas(self):
        index, height, _ = finish.swatch(2048)
        x, y, w, h = finish.TILE_TRAY
        area = np.s_[y:y+h, x:x+w]
        ids, level = (np.asarray(sheet)[area] for sheet in (index, height))
        glass = (ids == finish.FRIT) | (ids == finish.REPAIR)
        self.assertGreater(glass.mean(), .75)
        # Five independent tiles in either direction. The filler must be
        # below the coating in both the relief and the actual occlusion map.
        for line in (glass[22, :], glass[:, 22]):
            self.assertEqual(np.count_nonzero(line[1:] & ~line[:-1]), 5)
        seam = ids == finish.GAP
        self.assertLess(level[seam].max(), level[glass].min())
        with Image.open(ROOT / "coating.png") as coating:
            orm = np.asarray(coating)[area]
            self.assertEqual(orm[glass, 2].max(), 0)
            self.assertGreater(np.median(orm[glass, 1]), 140)
            self.assertGreater(np.median(orm[glass, 0]), np.median(orm[seam, 0]))

    def test_outboard_placards_leave_the_equipment_type_strip_clear(self):
        with Image.open(ROOT / "instruments.png") as atlas:
            x_end = 24*len("0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ-/")
            labels = set()
            for variant in range(4):
                x, y, w, h = finish.service_strip(variant)
                self.assertGreater(x, x_end)
                self.assertLess(x+w, atlas.width)
                self.assertLess(y+h, atlas.height)
                plate = np.asarray(atlas)[y:y+h, x:x+w]
                # Hazard stripes, service code and registry are all legible
                # through distinct high-contrast texels in their own cell.
                self.assertGreater(plate[:, :45, 0].max(), 200)
                self.assertGreater(plate[:, 49:190, 1].max(), 210)
                self.assertGreater(plate[:, 196:, 2].max(), 170)
                labels.add(plate[:, 196:].tobytes())
                x_end = x+w
            self.assertEqual(len(labels), 4)

    def test_exported_inspection_codes_read_outboard_on_both_wings(self):
        for variant, name in enumerate(MODELS):
            parts, read = ship_mesh(name)
            decals = parts[9]
            faces = read(decals["indices"]).reshape(-1, 3)
            uv = read(decals["attributes"]["TEXCOORD_0"]).reshape(-1, 2)*2048
            xyz = read(decals["attributes"]["POSITION"]).reshape(-1, 3)
            x, y, w, h = finish.service_strip(variant)
            corners = uv[faces] - (x, y)
            found = faces[((corners == 0) | (corners == (w, h))).all(axis=(1, 2))]
            self.assertEqual(len(found), 4, name)
            sides = set()
            for indices in found:
                # A mirrored frame can match the correct UV rectangle but
                # still print the service code backwards on the port wing.
                u, v = np.linalg.solve(np.diff(uv[indices], axis=0),
                                       np.diff(xyz[indices], axis=0))
                side = np.sign(xyz[indices[0], 0])
                self.assertLess(v[1], 0., name)
                self.assertLess(u[2]*side, 0., name)
                sides.add(side)
            self.assertEqual(sides, {-1, 1}, name)

    def test_both_window_seals_terminate_at_the_pressure_pane(self):
        # Exterior and interior rubber retainers live in different LOD
        # batches. At every corner both must meet the same optical surface.
        for name in MODELS:
            parts, read = ship_mesh(name)

            def corners(slot):
                attrs = parts[slot]["attributes"]
                positions = read(attrs["POSITION"]).reshape(-1, 3)
                normals = read(attrs["NORMAL"]).reshape(-1, 3)
                selected = (positions[:, 1] > 4.4) & (positions[:, 2] < -14.6)
                return {tuple(p): n for p, n in zip(positions[selected], normals[selected])}

            glass, outer, inner = (corners(i) for i in (4, 3, 20))
            perimeter = outer.keys() & glass.keys()
            # Ten panes, sharing only the two points on the forward centreline.
            self.assertEqual(len(perimeter), 38, name)
            self.assertEqual(perimeter, inner.keys() & glass.keys(), name)
            for p in perimeter:
                self.assertGreater(np.dot(outer[p], glass[p]), 0., (name, p))
                self.assertLess(np.dot(inner[p], glass[p]), 0., (name, p))

    def test_cabin_fabric_and_rubber_recesses_retain_the_mould_finish(self):
        for stock in ("upholstery", "tread"):
            with Image.open(ROOT / f"{stock}_orm.png") as image:
                ao, rough = np.asarray(image).transpose(2, 0, 1)[:2]
            # The threads and tread blocks shine where they touch a seat
            # occupant or boot. Shaded valleys keep a much rougher finish.
            valley = rough[ao <= np.percentile(ao, 10)]
            crown = rough[ao >= np.percentile(ao, 90)]
            self.assertGreater(np.median(valley), np.median(crown)+20., stock)

    def test_operating_wear_stays_local_to_each_airframe(self):
        # Windward bow, cargo hard stop, centre booster, drill shoulder
        # and a reference spot on the midship pressure deck.
        points = np.array([(0., -1., -35.), (17.72, 2., 16.91), (2.87, -.16, 37.5),
                           (8., -1.3, -35.), (0., 5., 0.)])
        normals = np.array([(0., 0., -1.), (1., 0., 0.), (0., 0., 1.),
                            (0., 1., 0.), (0., 1., 0.)])
        for variant in range(4):
            colours = np.full((5, 4), 220., dtype="float32")
            service_wear(variant, points, normals, colours)
            self.assertTrue(np.all(colours[variant, :3] < 210.))
            self.assertTrue(np.all(colours[np.arange(5) != variant] == 220.))
            self.assertTrue(np.all(colours[:, 3] == 220.))

    def test_handling_scuffs_respect_stock_and_keep_burnished_lips(self):
        index, height, _ = finish.swatch(2048)
        ids = np.asarray(index)
        stock = finish.hull_stock(ids, np.asarray(height))
        groove, burr = finish.scuffs(stock, 341)
        affected = (groove > 0) | (burr > 0)
        self.assertFalse(affected[stock == 0].any())
        self.assertGreater(affected.mean(), .01)
        self.assertLess(affected.mean(), .06)
        # Abrasion at a projected UV edge must not stop at the texture wrap.
        self.assertTrue(np.any(affected[0] & affected[-1]))
        with Image.open(ROOT / "coating.png") as coating:
            orm = np.asarray(coating)
            dielectric = np.isin(ids, [finish.FRIT, finish.REPAIR, finish.CERAMIC,
                                       finish.CARBON, finish.GAP, finish.OXIDE])
            self.assertFalse(orm[dielectric, 2].any())
            self.assertGreater(np.median(orm[ids == finish.SATIN, 2]), 180)
            core = orm[groove > .2].mean(axis=0)
            edge = orm[burr > .2].mean(axis=0)
            self.assertLess(core[0], edge[0])
            self.assertGreater(core[1], edge[1]+6)

    def test_fittings_pack_the_variance_of_their_own_relief(self):
        for stock in ("alloy", "fibre", "upholstery", "enamel", "tread", "jack"):
            with Image.open(ROOT / f"{stock}_orm.png") as coating, \
                    Image.open(ROOT / f"{stock}_normal.png") as normal:
                self.assertEqual(coating.mode, "RGBA")
                orm = np.asarray(coating)
                expected = finish.mip_gloss_loss(np.asarray(normal), orm[..., 1])
                self.assertTrue(np.any(expected < 255))
                np.testing.assert_allclose(orm[..., 3], expected, atol=1)
                if stock not in ("alloy", "jack"):
                    self.assertFalse(orm[..., 2].any())

    def test_gear_maps_cannot_cross_stock_or_paint_the_pressure_pads(self):
        with Image.open(ROOT / "jack_orm.png") as image:
            atlas = np.asarray(image)
        self.assertEqual(atlas.shape, (512, 512, 4))
        for name in MODELS:
            pieces, read = ship_mesh(name)
            attrs = pieces[7]["attributes"]
            positions = read(attrs["POSITION"]).reshape(-1, 3)
            uv = read(attrs["TEXCOORD_0"]).reshape(-1, 2)
            triangles = read(pieces[7]["indices"]).reshape(-1, 3)
            # Each triangle stays inside one padded lot. Checking the
            # corners suffices because these UV rectangles are convex.
            self.assertTrue(np.all((uv >= 0.) & (uv <= 1.)))
            local = (uv * 512) % 256
            self.assertTrue(np.all((local >= 16) & (local <= 240)))
            lot = (uv[:, 0] > .5) + 2 * (uv[:, 1] > .5)
            self.assertFalse(np.ptp(lot[triangles], axis=1).any())
            x, y = (uv * 512).astype(int).T
            roughness, metal = atlas[y, x, 1:3].T
            contact = np.abs(positions[:, 1] + 10.4) < 1.e-4
            self.assertGreaterEqual(contact.sum(), 6 * 5 * 8)
            self.assertTrue(np.all(lot[contact] == 3))
            self.assertFalse(metal[lot == 3].any())
            self.assertGreater(roughness[contact].min(), 135)
            self.assertGreater(np.median(metal[lot == 0]), 200)
            self.assertLess(np.median(metal[lot == 1]), 20)
            self.assertGreater(np.median(metal[lot == 2]), 220)
            self.assertLess(np.median(roughness[lot == 2]), np.median(roughness[lot == 0]))

    def test_tow_eyes_have_open_bores_and_move_rigidly_with_each_shoe(self):
        for name in MODELS:
            pieces, read = ship_mesh(name)
            attrs = pieces[7]["attributes"]
            points = read(attrs["POSITION"]).reshape(-1, 3)
            motion = read(attrs["TEXCOORD_1"]).reshape(-1, 2)
            for x, z in ((4.849, -21.975), (7.138, -2.388), (10.842, 20.988)):
                for side in (-1, 1):
                    for end in (-1, 1):
                        delta = points - [side*x, -9.814, z+end*1.165]
                        arch = ((abs(delta[:, 0]) < .21) & (abs(delta[:, 2]) < .045)
                                & (delta[:, 1] > -.01) & (delta[:, 1] < .21))
                        curve = delta[arch, :2]
                        self.assertGreaterEqual(len(curve), 42)
                        self.assertGreater(np.linalg.norm(curve, axis=1).min(), .115)
                        self.assertGreater(curve[:, 1].max(), .19)
                        self.assertLess(curve[:, 0].min(), -.19)
                        self.assertGreater(curve[:, 0].max(), .19)
                        self.assertTrue(np.all(motion[arch] == (1., 0.)))

    def test_uniform_tilt_needs_no_extra_roughness(self):
        normal = np.tile(np.uint8([216, 130, 220]), (8, 8, 1))
        rough = np.arange(64, dtype="uint8").reshape(8, 8) + 49
        self.assertTrue(np.all(finish.mip_gloss_loss(normal, rough) == 255))

    def test_unresolved_slopes_survive_downsampling(self):
        # The left half has alternating slopes, while the right half is
        # perfectly smooth. Averaging and renormalizing would erase both
        # halves' difference before the last mip.
        normal = np.tile(np.uint8([128, 128, 255]), (4, 4, 1))
        normal[:, 0] = (80, 128, 246)
        normal[:, 1] = (175, 128, 246)
        rough = np.full((4, 4), 100, dtype="uint8")
        bias = 255 - finish.mip_gloss_loss(normal, rough).ravel()
        self.assertEqual(bias[0], bias[2])
        self.assertGreater(bias[0], bias[4])
        self.assertGreater(bias[4], 0)
        self.assertTrue(np.all(bias[[1, 3]] == 0))
        self.assertTrue(np.all(bias[5:] == 0))

    def test_tracks_clear_seals_and_turned_stock(self):
        index, height, _ = finish.swatch(2048)
        ids = np.asarray(index)
        tracks = finish.tool_tracks(ids, np.asarray(height, dtype="float32"))
        for track in tracks:
            self.assertTrue(np.any(track > .5))
            self.assertTrue(np.all(track[ids == finish.GAP] == 0))
            # voyage_undercarriage.stock projects the three plain swatches
            # onto narrow rams and nozzle rings at a much smaller scale.
            for x, y, size in ((122, 90, 40), (1342, 408, 176), (1723, 1531, 176)):
                self.assertFalse(track[y:y+size, x:x+size].any())

        # Check registration in the actual textures: the weld centre is
        # recessed and more metallic, its oxidized edge rougher. The seal
        # should still carry colour when lit despite strong contact shading.
        with Image.open(ROOT / "coating.png") as coating, Image.open(ROOT / "panels.png") as panels:
            orm = np.asarray(coating)
            core, ring, wiped = (np.median(orm[t > .6, :3], axis=0) for t in tracks)
            self.assertLess(core[0], ring[0])
            self.assertLess(core[1], ring[1])
            self.assertGreater(core[2], ring[2])
            self.assertLess(wiped[1], np.median(orm[ids <= finish.ICE, 1]))
            seal = np.asarray(panels)[ids == finish.GAP]
            self.assertGreater(np.median(seal[:, 2]), np.median(seal[:, 0]))

    def test_shipped_coating_matches_the_shipped_normals(self):
        with Image.open(ROOT / "coating.png") as coating, Image.open(ROOT / "thermal.png") as normal:
            self.assertEqual(coating.mode, "RGBA")
            self.assertEqual(normal.mode, "RGB")
            orm = np.asarray(coating)
            expected = finish.mip_gloss_loss(np.asarray(normal), orm[..., 1])
            np.testing.assert_allclose(orm[..., 3], expected, atol=1)
            # There must be visible slopes in every mip, including the
            # final texel, but a single packed byte can never polish a seam.
            size, offset = coating.width, 0
            while size > 1:
                size //= 2
                alpha = orm[..., 3].flat[offset:offset+size*size]
                self.assertGreaterEqual(int(alpha.min()), 255 - 44)
                self.assertLess(int(alpha.min()), 255)
                offset += size * size
            self.assertTrue(np.all(orm[..., 3].flat[offset:] == 255))


if __name__ == "__main__":
    unittest.main()
