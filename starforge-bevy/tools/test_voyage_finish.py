"""Run python3 tools/test_voyage_finish.py to check the shared armour maps."""
import json
from pathlib import Path
import unittest

import numpy as np
from PIL import Image

if __package__:
    from . import voyage_finish as finish, voyage_port
    from .voyage_contact import MODELS
    from .voyage_surface import service_wear
else:
    import voyage_finish as finish
    import voyage_port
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
        dtype = np.dtype({5123: "<u2", 5125: "<u4", 5126: "<f4", 5121: "u1"}[a["componentType"]])
        return np.frombuffer(data, dtype, view["byteLength"]//dtype.itemsize, start)

    return doc["meshes"][0]["primitives"], read


class FinishTests(unittest.TestCase):
    def test_laminate_closes_on_one_seal_and_transmits_the_horizon(self):
        with Image.open(ROOT / "laminate.png") as image:
            coat = np.asarray(image)
        self.assertEqual(coat.shape, (1024, 1024, 4))
        # Both coordinates repeat. Prevent bright fringes in the retaining
        # seals and keep the UV-free fleet proxy matched to the coating.
        rgb = coat[:, :, :3].astype(np.float32)/255.
        linear = np.where(rgb > .04045, ((rgb+.055)/1.055)**2.4, rgb/12.92)
        np.testing.assert_allclose(linear.mean(axis=(0, 1), dtype=float),
                                   [.372, .505, .542], atol=.001)
        np.testing.assert_array_equal(coat[0], coat[-1])
        np.testing.assert_array_equal(coat[:, 0], coat[:, -1])
        self.assertEqual(coat[:, 0, 3].min(), 255)
        alpha = coat[:, :, 3]
        self.assertLess(alpha[432:600, 128:-128].max(), 170)
        self.assertGreater(alpha[100, 512], alpha[512, 512]+60.)
        self.assertGreater(alpha[925, 512], alpha[512, 512]+30.)

    def test_forward_pair_shares_one_view_and_opposite_windings(self):
        for name in MODELS:
            parts, read = ship_mesh(name)
            window = parts[4]
            a = window["attributes"]
            xyz = read(a["POSITION"]).reshape(-1, 3)
            uv = read(a["TEXCOORD_0"]).reshape(-1, 2)
            colours = read(a["COLOR_0"]).reshape(-1, 4)
            triangles = read(window["indices"]).reshape(-1, 3)
            self.assertTrue(((uv >= -1e-6) & (uv <= 1+1e-6)).all())
            # Head-on rays see an uninterrupted optical coating. The low
            # opacity inner sheet must never tint the cabin a second time.
            seam = (xyz[:, 0] == 0) & (xyz[:, 2] < -20)
            np.testing.assert_allclose(uv[seam, 0], .5)
            self.assertGreaterEqual(seam.sum(), 6)
            mid = seam & (xyz[:, 1] > 5.2) & (xyz[:, 1] < 6.1)
            self.assertEqual(sorted(colours[mid, 3]), [12, 224])
            bridge = triangles[(xyz[triangles, 1].min(1) > 4.5)
                               & (xyz[triangles, 2].max(1) < -14.)]
            outer = bridge[colours[bridge, 3].min(1) > 128]
            inner = bridge[colours[bridge, 3].max(1) < 64]
            self.assertEqual((len(outer), len(inner)), (80, 80))

            def faces(face):
                return {tuple(sorted((*xyz[i], *uv[i]) for i in tri)) for tri in face}

            self.assertEqual(faces(outer), faces(inner))
            for face, side in ((outer, 1), (inner, -1)):
                a, b, c = (xyz[face] - (0., 5.65, -19.02)).transpose(1, 0, 2)
                winding = np.sum(np.cross(b-a, c-a)*a, axis=1)
                self.assertTrue((winding*side > 0).all(), name)

    def test_port_observation_shields_close_onto_separate_seals(self):
        # Check the exported mesh, including winding for single-sided
        # transparency and registration of the three independent UV masks.
        for name in MODELS:
            parts, read = ship_mesh(name)
            glass = parts[4]
            attrs = glass["attributes"]
            xyz = read(attrs["POSITION"]).reshape(-1,3)
            uv = read(attrs["TEXCOORD_0"]).reshape(-1,2)
            normals = read(attrs["NORMAL"]).reshape(-1,3)
            faces = read(glass["indices"]).reshape(-1,3)
            outside = faces[xyz[faces,0].max(1) < -13.5]
            self.assertEqual(len(outside),72,name)
            a,b,c = xyz[outside].transpose(1,0,2)
            self.assertTrue((np.cross(b-a,c-a)[:,0] < 0).all(),name)
            # With independent masks, each optical centre maps to (0.5,0.5).
            for side in (-1,0,1):
                z = xyz[outside,2].mean(1)-3.86
                panel = outside[np.sign(z)*(np.abs(z)>2.9) == side]
                self.assertEqual(len(panel),24,name)
                vertices = np.unique(panel)
                tex = uv[vertices]
                self.assertLess(np.linalg.norm(tex-.5,axis=1).min(),.003)
                self.assertTrue((np.ptp(tex,axis=0)>.999).all())
                self.assertTrue((normals[vertices,0]<-.92).all())
                # Each rim must close once. All other edges have two
                # incident faces, including those along the crown.
                pairs = np.sort(np.stack((panel,np.roll(panel,1,axis=1)),2),2)
                _,count = np.unique(pairs.reshape(-1,2),axis=0,return_counts=True)
                self.assertEqual((count==1).sum(),8)
                self.assertEqual(count.max(),2)

    def test_port_sight_cones_cover_the_space_between_rays(self):
        # A 6 mm clip near the upper part of the first cone, between
        # both azimuth and elevation samples of the original sparse grid.
        eye = np.array([-5.42, -1.12, 2.55])
        dy, dz = np.tan(np.radians([11.5, 19.5]))
        centre = eye + 8.5*np.array([-1., dy, dz])
        clip = centre + np.array([[[0., 0., 0.], [0., .006, 0.], [0., 0., .006]]])
        with self.assertRaisesRegex(AssertionError, "Obstructed port"):
            voyage_port.verify(clip, clip.min(1), clip.max(1))

        for name in MODELS:
            parts, read = ship_mesh(name)
            opaque = []
            for part, p in enumerate(parts):
                if part in (4, 8):  # Optical laminate and engine plume
                    continue
                xyz = read(p["attributes"]["POSITION"]).reshape(-1, 3)
                opaque.append(xyz[read(p["indices"]).reshape(-1, 3)])
            tri = np.concatenate(opaque)
            voyage_port.verify(tri, tri.min(1), tri.max(1))

    def test_pressure_shoes_back_the_shield_seams_from_inside(self):
        # Project the entire opening at 2 cm spacing. Count the three
        # transparent panes as apertures, then require solid, cabin-facing
        # material everywhere else. Exclude the long baffles and the deck.
        y, z = np.mgrid[-3.49:3.50:.02, -4.28:4.29:.02]
        opening = np.abs(y) + np.abs(z) < 7.23

        def bounds(grid, vertices):
            limits = [vertices.min() - 1.e-6, vertices.max() + 1.e-6]
            return slice(*np.searchsorted(grid, limits))

        for name in MODELS:
            parts, read = ship_mesh(name)
            missing = opening.copy()
            for part in (0, 2, 3, 4):
                p = parts[part]
                xyz = read(p["attributes"]["POSITION"]).reshape(-1, 3)
                tri = xyz[read(p["indices"]).reshape(-1, 3)]
                x = tri[:, :, 0]
                local = (x.min(1) > -14.36) & (x.max(1) < -13.51)
                for t in tri[local]:
                    q = t[:, 1:] - [-1.56, 3.86]
                    det = np.linalg.det([q[1] - q[0], q[2] - q[0]])
                    if part == 4:
                        self.assertLess(det, 0., name)
                        q = q[::-1]
                    elif det <= 0.:
                        continue
                    box = bounds(y[:, 0], q[:, 0]), bounds(z[0], q[:, 1])
                    inside = np.ones_like(missing[box])
                    for (a, b), (dy, dz) in zip(q, np.roll(q, -1, axis=0) - q):
                        inside &= (z[box] - b)*dy - (y[box] - a)*dz >= -1.e-7
                    missing[box] &= ~inside
            self.assertFalse(missing.any(), (name, missing.sum()))

    def test_reduced_port_never_shows_sky_between_the_shields(self):
        # Project the actual hull and glazing onto a 5 cm grid. Ignore
        # surfaces beyond the bay so an opposite wall cannot hide a hole.
        y,z = np.mgrid[-3.46:3.46:.05,-4.25:4.25:.05]
        opening = np.abs(y)+np.abs(z) < 7.19
        for name in MODELS:
            parts, read = ship_mesh("distant/"+name)
            for level in (0,2):
                missing = opening.copy()
                for part in (level,5):
                    a = parts[part]
                    f = read(a["indices"]).reshape(-1,3)
                    tri = read(a["attributes"]["POSITION"]).reshape(-1,3)[f]
                    local = ((tri[:,:,0].max(1)<-13.41) & (tri[:,:,2].min(1)<8.2)
                             & (tri[:,:,2].max(1)>-.5))
                    for t in tri[local]:
                        q = t[:,1:]-[-1.56,3.86]
                        if np.linalg.det([q[1]-q[0],q[2]-q[0]]) >= -1e-8:
                            continue
                        inside = np.ones_like(opening)
                        for (a,b),(dy,dz) in zip(q,np.roll(q,-1,axis=0)-q):
                            inside &= (z-b)*dy-(y-a)*dz <= 1e-7
                        missing &= ~inside
                self.assertFalse(missing.any(),(name,level,missing.sum()))

    def test_lower_viewports_have_a_seated_skirt_and_recessed_lights(self):
        for name in MODELS:
            parts, read = ship_mesh(name)

            def mesh(part):
                p = parts[part]
                xyz = read(p["attributes"]["POSITION"]).reshape(-1, 3)
                return xyz[read(p["indices"]).reshape(-1, 3)]

            carbon, glass, lamps = map(mesh, (3, 4, 5))
            for side in (-1, 1):
                def belt(tri):
                    x, y, z = tri.transpose(2, 0, 1)
                    return ((y.min(1) > -1.196) & (y.max(1) < -.386)
                            & (z.min(1) > -20.) & (z.max(1) < -14.96)
                            & ((x*side).min(1) > 7.53))

                ribs = carbon[belt(carbon), :, 0]*side
                self.assertGreaterEqual(((ribs.min(1) < 7.55) & (ribs.max(1) > 8.63)).sum(), 16)
                panes = glass[belt(glass)]
                self.assertEqual(len(panes), 4*6)
                np.testing.assert_allclose(panes[:, :, 0]*side, 8.720, atol=.00001)
                for row in lamps[belt(lamps)]:
                    # The wash sits behind the pane; only the thin guide
                    # lies ahead of it, still inside the steel retaining lip.
                    limit = 8.72 if row[:, 1].max() < -.573 else 8.765
                    self.assertLess((row[:, 0]*side).max(), limit)

    def test_lit_reveals_survive_both_opaque_fleet_levels(self):
        def lamps(name, slots):
            parts, read = ship_mesh(name)
            result = []
            for slot in slots:
                part = parts[slot]
                attr = part["attributes"]
                p = read(attr["POSITION"]).reshape(-1, 3)
                c = read(attr["COLOR_0"]).reshape(-1, 4)
                idx = read(part["indices"]).reshape(-1, 3)
                result.append((p[idx], c[idx]))
            return result

        for name in MODELS:
            full, = lamps(name, (5,))
            levels = [full, *lamps("distant/"+name, (1, 3))]
            lit = 0
            for x, y, z, count, pitch in ((8.556, 1.945, -17.691, 6, 1.184),
                                          (8.549, -.795, -19.294, 4, 1.214)):
                for side in (-1, 1):
                    for i in range(count):
                        origin = (side*x, y, z+i*pitch)
                        delta = (full[0]-origin)*(side, 1, 1)
                        well = ((abs(delta[:, :, 0]-.103) < 1e-5)
                                & (abs(delta[:, :, 1]) < .215)
                                & (abs(delta[:, :, 2]) < .397)).all(axis=1)
                        self.assertIn(well.sum(), (0, 6))
                        lit += int(well.any())
                        for points, tint in levels:
                            rel = (points-origin)*(side, 1, 1)
                            mask = ((rel[:, :, 0] > .171) & (rel[:, :, 0] < .216)
                                    & (rel[:, :, 1] > .222) & (rel[:, :, 1] < .279)
                                    & (abs(rel[:, :, 2]) < .29)).all(axis=1)
                            self.assertEqual(mask.sum(), 2 if well.any() else 0, (name, origin))
                            if not well.any():
                                continue
                            # Both triangles face the observer. All corners
                            # clear the actual sloping reveal by 3 mm.
                            a, b, c = points[mask].transpose(1, 0, 2)
                            n = np.cross(b-a, c-a)
                            self.assertTrue((n[:, 0]*side > 0).all() and (n[:, 1] < 0).all())
                            depth, height, _ = rel[mask].transpose(2, 0, 1)
                            np.testing.assert_allclose(depth-.171-(height-.222)*.045/.057,
                                                       .003, atol=2e-6)
                            self.assertAlmostEqual(np.ptp(height), .020, places=5)
                            reference = full[1][well, :, :3].max(axis=(0, 1))
                            colour = tint[mask, :, :3]
                            self.assertLessEqual(abs(colour-reference*(.52/.82)).max(), 1.)
            self.assertGreater(lit, 0)

    def test_outboard_ports_clear_the_real_hull_in_side_projection(self):
        # The old upper bank disappeared behind the shoulder fairing, and
        # the lock rim cut into the bottom of three starboard windows. Cast
        # to each clear corner, the centre and the light-guide positions.
        for name in MODELS:
            parts, read = ship_mesh(name)

            def mesh(slot):
                part = parts[slot]
                xyz = read(part["attributes"]["POSITION"]).reshape(-1, 3)
                return xyz[read(part["indices"]).reshape(-1, 3)]

            solid = np.concatenate([mesh(i) for i in (0, 1, 2, 3, 9, 13, 14)]).astype(float)
            glass = mesh(4)
            self.assertFalse(((glass[:, :, 1] > 5.) & (glass[:, :, 2] > -14.)).any())
            for x, y, z, count, pitch in ((8.556, 1.945, -17.691, 6, 1.184),
                                          (8.549, -.795, -19.294, 4, 1.214)):
                for side in (-1, 1):
                    keep = (solid[:, :, 0]*side).max(1) > x+.171
                    keep &= (solid[:, :, 1].min(1) < y+.26) & (solid[:, :, 1].max(1) > y-.22)
                    a, b, c = solid[keep].transpose(1, 0, 2)
                    normal = np.cross(b-a, c-a)
                    plane = np.sum(normal*a, axis=1)
                    d = normal[:, 0]
                    for i in range(count):
                        for dy, width in ((-.21, .30), (-.12, .39), (0., .39),
                                          (.12, .39), (.21, .30), (.243, .24)):
                            for dz in np.linspace(-width, width, 5):
                                v, u = y+dy, z+i*pitch+dz

                                def edge(p, q):
                                    return (p[:, 1]-v)*(q[:, 2]-u) - (q[:, 1]-v)*(p[:, 2]-u)

                                hit = ((abs(d) > 1e-10) & (edge(a, b)*d >= 0)
                                       & (edge(b, c)*d >= 0) & (edge(c, a)*d >= 0))
                                depth = side*(plane-normal[:, 1]*v-normal[:, 2]*u)
                                # 0.243 is on the sloping seal. Compare with
                                # the guide, 3 mm ahead, instead of the pane.
                                limit = x + (.19058 if dy > .22 else .171)
                                self.assertFalse((depth[hit]/d[hit] > limit+.00001).any(),
                                                 (name, side, i, v, u))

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

            def corners(slot, cabin=False):
                attrs = parts[slot]["attributes"]
                positions = read(attrs["POSITION"]).reshape(-1, 3)
                normals = read(attrs["NORMAL"]).reshape(-1, 3)
                selected = (positions[:, 1] > 4.4) & (positions[:, 2] < -14.6)
                if slot == 4:
                    # Both optical coatings now occupy the same corners.
                    # Separate them before keying by position, or the
                    # second normal silently overwrites the first.
                    alpha = read(attrs["COLOR_0"]).reshape(-1, 4)[:, 3]
                    selected &= (alpha < 64) if cabin else (alpha > 128)
                return {tuple(p): n for p, n in zip(positions[selected], normals[selected])}

            glass, outer, inner = (corners(i) for i in (4, 3, 20))
            lining = corners(4, cabin=True)
            self.assertEqual(glass.keys(), lining.keys(), name)
            perimeter = outer.keys() & glass.keys()
            # Ten panes, sharing only the two points on the forward centreline.
            self.assertEqual(len(perimeter), 38, name)
            self.assertEqual(perimeter, inner.keys() & glass.keys(), name)
            for p in perimeter:
                self.assertGreater(np.dot(outer[p], glass[p]), 0., (name, p))
                self.assertLess(np.dot(inner[p], glass[p]), 0., (name, p))
                self.assertGreater(np.dot(inner[p], lining[p]), 0., (name, p))
                np.testing.assert_array_equal(lining[p], -glass[p])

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
