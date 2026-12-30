"""Generate three scales of fleet surface finish with NumPy and Pillow.

The mesh supplies the large livery shapes. One indexed armour mask drives the sRGB
skin, linear occlusion/roughness/metalness and OpenGL tangent normals. Both
smaller fitting textures share the same channel conventions.
"""

from random import Random

import numpy as np
from PIL import Image, ImageDraw, ImageFilter

# The armour map spans 18.5 metres. A texel covers about 9 mm, so fasteners,
# door clearances and tool marks need quite different widths.
(
    PEARL, WARM, ICE, SATIN, TITANIUM, STEEL, CARBON, GAP,
    EDGE, BRONZE, OXIDE, CERAMIC, SKID, PRIMER, SHIELD, FRIT, REPAIR,
) = range(17)
FINISHES = (
    ("ebe9e0", 119, 25),   # ceramic top coats, by production lot
    ("cfc1aa", 154, 53),
    ("b4bdc1", 97, 128),
    ("ced4d6", 74, 242),   # satin nickel
    ("929ca3", 110, 218),
    ("676d75", 93, 222),
    ("434b52", 154, 12),
    ("222c36", 186, 8),
    ("e3e1db", 60, 255),   # fresh metal
    ("d7a473", 81, 238),
    ("a44631", 138, 9),
    ("eee9d9", 123, 8),
    ("9ca19f", 93, 157),   # protective skid
    ("bc8855", 165, 11),
    ("969fa5", 146, 74),   # matte anti-abrasion tape
    ("c5c6c0", 172, 0),    # silica tiles with a fired glass surface
    ("e1ded0", 154, 0),    # replacement tiles, not yet heat cycled
)
# Reserved windows in the shared 2048² sheets, in texels. The same maps
# also wrap over the pressure hull, so all markings here are nonverbal.
TILE_TRAY = (407, 1829, 198, 198)
LAP_JOINT = (662, 10, 34, 303)
SLOT_FLOOR, PRESS_RIM, PRESS_FACE = 75, 156, 182
COUPLINGS = ((129, 795), (492, 756), (1036, 318), (1285, 1800), (1874, 719))


def laminate(out, size=1024):
    """Single-sheet radiused ceramic mask, frit fade and heater return.

    A front window shares one UV square across both halves. Side wells and
    the observation cupola each occupy a whole tile. All four borders close
    onto the same seal colour so bilinear repeat cannot leak bright texels.
    RGB is sRGB filter colour; opacity is linear and stays clear at eye level.
    """
    x = (np.arange(size, dtype=np.float32) + .5) / size
    u, v = x[None, :], x[:, None]
    # Measure distance from a rounded pressure aperture in image space.
    dx, dy = (np.abs(u-.5)-.346)*1.21, np.abs(v-.5)-.315
    edge = .186 - (np.hypot(np.maximum(dx,0),np.maximum(dy,0))
                   + np.minimum(np.maximum(dx,dy),0))

    def ramp(z):
        z = np.clip(z,0.,1.)
        return z*z*(3.-2.*z)

    # A neutral viewing band, with thicker blue-grey solar coating at the
    # crown. Keep all highlights in the real dielectric reflection lobes.
    top = ramp((.39-v)/.37)
    base = ramp((v-.68)/.27)
    shade = ramp((.15-edge)/.125)
    alpha = 161. + 78.*top + 47.*base + 21.*shade
    ink = np.stack([202.-86.*top-54.*base-46.*shade,
                    225.-61.*top-46.*base-44.*shade,
                    230.-38.*top-57.*base-42.*shade, alpha], axis=2)

    def layer(mask, colour):
        ink[:] += mask[...,None]*(np.array(colour,dtype=np.float32)-ink)

    # Sintered dots shrink towards the clear opening. Stagger alternate
    # rows and prefilter their edges before the runtime mip chain.
    px, py = u*84., v*70.
    radius = .465*ramp((.087-edge)/.056)
    dot = np.hypot((px + .5*(np.floor(py)%2))%1.-.5, py%1.-.5)
    dots = ramp((radius-dot)*10.+.5)*ramp(radius*12.)
    layer(dots,(38,48,54,251))
    layer(ramp((.034-edge)*550.),(45,58,62,255))
    layer(ramp((.0026-np.abs(edge-.024))*900.),(213,166,102,255))
    layer(ramp((.0012-np.abs(edge-.018))*900.),(151,130,106,255))
    layer(ramp((.014-edge)*340.),(22,28,34,255))
    Image.fromarray(np.clip(ink+.5,0,255).astype(np.uint8)).save(out/"laminate.png")


def swatch(size):
    """Lay out the five skin runs and their removable fittings in plan view."""
    rng = Random(174)
    index = Image.new("L", (size, size), GAP)
    height = Image.new("L", (size, size), 82)
    cuts = Image.new("L", (size, size))
    ink, relief, score = (ImageDraw.Draw(p) for p in (index, height, cuts))

    def plate(x, y, w, h, cut, paint, depth):
        c = min(cut, (w - 1) // 2, (h - 1) // 2)
        r, b = x + w - 1, y + h - 1
        path = [
            (x + c, y), (r - c, y), (r, y + c), (r, b - c),
            (r - c, b), (x + c, b), (x, b - c), (x, y + c),
        ]
        ink.polygon(path, fill=paint)
        relief.polygon(path, fill=depth)

    def disc(x, y, radius, paint, depth):
        box = (x - radius, y - radius, x + radius, y + radius)
        ink.ellipse(box, fill=paint)
        relief.ellipse(box, fill=depth)

    def pin(x, y, large=False):
        # A plated countersink, a captive head and the drive socket.
        r = 6 if large else 4
        disc(x, y, r, STEEL, 155)
        disc(x, y, r - 1, GAP, 122)
        disc(x, y, r - 2, SATIN, 171)
        if large:
            disc(x, y, 2, CARBON, 142)
        else:
            ink.point((x, y), fill=CARBON)

    def stroke(path, width, paint, z):
        ink.line(path, fill=paint, width=width, joint="curve")
        relief.line(path, fill=z, width=width, joint="curve")

    def joint(path, widths):
        # One continuous seat for both sheets. Duplicating the centreline
        # across the wrap keeps both halves of its bevel in the normal map.
        for w, paint, z in zip(widths, (SKID, STEEL, GAP), (175, 137, 88)):
            stroke(path, w, paint, z)

    # The staggered jogs clear the fastener pairs on the adjoining skin.
    # Their positions are independent of the colour and relief of each lot.
    runs = (
        (0, 372, ((0, ICE), (505, PEARL), (964, WARM), (1506, PEARL))),
        (372, 866, ((286, PEARL), (832, ICE), (1380, PEARL), (1805, WARM))),
        (866, 1208, ((0, WARM), (494, PEARL), (1004, PEARL), (1650, ICE))),
        (1208, 1708, ((232, PEARL), (656, WARM), (1232, ICE), (1616, PEARL))),
        (1708, 2048, ((0, PEARL), (459, ICE), (866, PEARL), (1275, ICE), (1813, ICE))),
    )
    # At the wrap, the two outer runs meet at pixel 505, the axis of the
    # docking ring (z = 4.561 m). Leave its locking dogs clear of fittings.
    assert runs[-1][1] == size
    for lane, (x, right, rows) in enumerate(runs):
        w = right - x
        for j, (y, paint) in enumerate(rows):
            end = rows[j + 1][0] if j + 1 < len(rows) else rows[0][0] + size
            z = rng.randrange(185, 202)
            for t in (0, -size):
                plate(x, y + t, w, end - y, 0, paint, z)
        for j, (y, _) in enumerate(rows):
            # A short diagonal scarf steps into the higher of the two plates.
            step = (24, 46, 32, 20)[(j + lane) % 4]
            a = x + (w // 3 if (lane + j) % 2 else w * 3 // 5)
            if y == 0:
                step = 0
            for b in ((0, size) if y == 0 else (y,)):
                if step:
                    p = [(a, b), (right, b), (right, b + step), (a + step, b + step)]
                    ink.polygon(p, fill=rows[j - 1][1])
                    relief.polygon(p, fill=height.getpixel((a, b - 1)))
                joint([(x, b), (a, b), (a + step, b + step), (right, b + step)], (11, 6, 3))
                for k, v in ((x + 20, b), (right - 20, b + step)):
                    for sign in (-1, 1):
                        pin(k, v + 17 * sign)
                pin(a - 21, b + 14)
                pin(a + step + 21, b + step - 14)
                if j % 2:
                    plate(x + 39, b + 8, 37, 9, 2, TITANIUM, 171)
                    plate(x + 44, b + 10, 22, 4, 1, SATIN, 179)
                if j == 0 or lane == 1:
                    # Short spot-weld runs on the folded edge between pins.
                    for u in range(a + step + 45, right - 33, 21):
                        disc(u, b + step + 13, 2, SKID, 185)
                        disc(u, b + step + 13, 1, TITANIUM, 178)
    for x in [left for left, _, _ in runs] + [size]:
        joint([(x, 0), (x, size)], (13, 7, 3))

    def flange(x, y, w, h, paint, depth, cut):
        plate(x, y, w, h, cut, STEEL, 163)
        plate(x + 2, y + 2, w - 4, h - 4, cut - 1, GAP, 96)
        plate(x + 5, y + 5, w - 10, h - 10, cut - 2, TITANIUM, 145)
        plate(x + 8, y + 8, w - 16, h - 16, cut - 4, paint, depth)

    def hatch(x, y, w, h, paint):
        # Recessed quick-release cover. The hinge feet straddle the gasket
        # and two captive latches leave short witness arcs on the paint.
        flange(x, y, w, h, paint, 181, 15)
        for a in (x + 23, x + w - 24):
            plate(a - 10, y - 4, 21, 14, 3, STEEL, 191)
            plate(a - 8, y, 17, 5, 1, SATIN, 219)
            plate(a - 3, y, 6, 5, 0, TITANIUM, 204)
            b = y + h - 20
            pin(a, b, True)
            ink.line((a + 3, b, a + 10, b), fill=OXIDE, width=2)
            score.arc((a - 9, b - 9, a + 9, b + 9), 196, 320, 188)
        mid = x + w // 2
        plate(mid - 19, y + h - 27, 38, 15, 4, GAP, 109)
        plate(mid - 16, y + h - 24, 32, 6, 2, SATIN, 184)
        plate(mid - 9, y + h - 23, 18, 4, 0, BRONZE, 184)
        plate(x + 17, y + 20, w - 34, h - 54, 7, paint, 154)
        plate(x + 21, y + 24, w - 42, h - 62, 6, paint, 169)
        plate(mid - 8, y + 10, 16, 4, 0, BRONZE, 183)
        if h > 108:
            for a in (x + 13, x + w - 14):
                pin(a, y + h // 2)
            for i in range(3):
                plate(x + w - 49, y + h - 61 + i * 6, 21, 4, 1, TITANIUM, 143)
        for k, length in enumerate((23, 29, 14)):
            ink.line((x + 26, y + 29 + k * 4, x + 26 + length, y + 29 + k * 4), fill=STEEL, width=2)

    def vent(x, y, w, count):
        # Recessed cooling slots. Only the deep slot floors are sources
        # for the baked exhaust stain, never the flanges or their screws.
        h = count * 11 + 26
        flange(x, y, w, h, CARBON, 143, 11)
        for k in range(count):
            j = y + 13 + 11 * k
            plate(x + 13, j, w - 26, 10, 2, GAP, SLOT_FLOOR)
            plate(x + 13, j, w - 26, 5, 1, STEEL, 154)
            plate(x + 15, j, w - 30, 2, 0, TITANIUM, 171)
        if w > 106:
            plate(x + w // 2 - 3, y + 9, 7, h - 18, 2, STEEL, 185)
            plate(x + w // 2 - 1, y + 11, 2, h - 22, 0, SATIN, 189)
        for k in (x + 9, x + w - 10):
            pin(k, y + 11)
            pin(k, y + h - 12)
        plate(x - 7, y + 26, 4, 28, 0, BRONZE, 187)

    def coupling(x, y):
        # Keyed filler cap with a bayonet ring, a lock bar and paint marks.
        for r, paint, z in ((50, SKID, 180), (43, STEEL, 151), (39, GAP, 94),
                            (34, SATIN, 174), (28, CARBON, 128), (24, TITANIUM, 165)):
            disc(x, y, r, paint, z)
        for a, b in ((0, -31), (0, 31), (31, 0), (-31, 0)):
            pin(x + a, y + b)
        for a in (x - 42, x + 42):
            plate(a - 6, y - 13, 13, 26, 3, STEEL, 186)
            plate(a - 4, y - 11, 9, 22, 2, SATIN, 194)
            pin(a, y)
        plate(x - 18, y - 7, 36, 14, 3, GAP, 91)
        plate(x - 15, y - 3, 30, 6, 2, BRONZE, 167)
        plate(x + 3, y - 5, 7, 10, 1, SATIN, 173)
        ink.line((x - 3, y - 36, x - 3, y - 52), fill=OXIDE, width=3)
        for start, end, paint in ((211, 299, OXIDE), (304, 315, OXIDE), (58, 131, CERAMIC)):
            ink.arc((x - 55, y - 55, x + 55, y + 55), start, end, paint, width=5)
        for a in (x - 17, x + 17):
            disc(a, y - 17, 3, GAP, 102)
        ink.polygon([(x, y + 11), (x - 4, y + 18), (x + 4, y + 18)], fill=CERAMIC)
        score.arc((x - 47, y - 47, x + 47, y + 47), 330, 429, 214, width=2)

    def rail(x, y, length):
        # A narrow, replaceable anti-chafe strip over the joint return.
        plate(x, y, 33, length, 13, SKID, 179)
        plate(x + 4, y + 4, 25, length - 8, 11, STEEL, 146)
        plate(x + 7, y + 7, 19, length - 14, 8, SATIN, 201)
        for v in range(y + 29, y + length - 35, 71):
            plate(x + 4, v, 25, 11, 2, TITANIUM, 208)
            pin(x + 16, v + 5)
        plate(x + 10, y + length - 32, 13, 8, 1, PRIMER, 202)

    def patch(x, y, w):
        plate(x, y, w, 49, 13, TITANIUM, 198)
        plate(x + 4, y + 4, w - 8, 41, 10, SATIN, 207)
        for k in range(x + 17, x + w - 13, 24):
            for b in (y + 14, y + 34):
                pin(k, b)
        plate(x + 20, y + 22, w - 40, 5, 2, TITANIUM, 198)
        for v in (y + 3, y + 43):
            ink.line((x + 13, v, x + w - 14, v), fill=STEEL, width=2)

    def connector(x, y, count):
        # Socket bank recessed behind a grounded flange. A bronze bus
        # and a pair of ceramic isolators occupy the last socket pitch.
        w = 30 * count + 62
        flange(x, y, w, 71, STEEL, 157, 11)
        for j in range(count):
            a = x + 14 + j * 30
            plate(a, y + 11, 22, 49, 6, CARBON, 129)
            plate(a + 2, y + 14, 18, 43, 5, GAP, 88)
            plate(a + 5, y + 18, 12, 32, 3, TITANIUM, 149)
            plate(a + 5, y + 19, 4, 27, 1, SATIN, 178)
            plate(a + 6, y + 44, 10, 6, 1, BRONZE, 167)
        plate(x + w - 46, y + 15, 26, 41, 3, CARBON, 126)
        for j, paint in enumerate((CERAMIC, BRONZE, CERAMIC)):
            plate(x + w - 43, y + 20 + j * 12, 20, 6, 1, paint, 176)
        for b in (y + 17, y + 54):
            pin(x + w - 14, b)

    def latch(x, y):
        # Flush-mounted draw latch and its small witness stripe.
        plate(x, y, 92, 31, 8, SKID, 173)
        plate(x + 3, y + 3, 86, 25, 6, STEEL, 139)
        plate(x + 7, y + 7, 78, 17, 4, GAP, 101)
        plate(x + 21, y + 9, 52, 13, 3, SATIN, 191)
        plate(x + 26, y + 12, 26, 7, 1, TITANIUM, 179)
        plate(x + 58, y + 10, 7, 11, 0, OXIDE, 191)
        for a in (x + 14, x + 78):
            pin(a, y + 15)

    # Formed stiffeners are pressed from the skin itself. Their broad, quiet
    # central faces let the individual ship's livery and geometry read through.
    for x, y, w, h in (
        (67, 209, 264, 247), (36, 1034, 126, 387), (43, 1588, 266, 296),
        (467, 367, 175, 319), (461, 919, 358, 386), (476, 1482, 287, 214),
        (909, 102, 243, 342), (943, 1068, 212, 496), (1445, 318, 216, 311),
        (1290, 756, 248, 401), (1346, 1331, 278, 214), (1220, 1695, 284, 274),
        (1754, 652, 254, 144), (1821, 945, 181, 243), (1759, 1378, 222, 367),
    ):
        paint = index.getpixel((x, y))
        plate(x, y, w, h, 32, paint, PRESS_RIM)
        plate(x + 6, y + 6, w - 12, h - 12, 29, paint, PRESS_FACE)
        for b in (y + 1, y + h - 5):
            plate(x + w // 2 - 29, b, 58, 4, 1, SKID, 162)
        for k in (x + 23, x + w - 24):
            for b in (y + 23, y + h - 24):
                pin(k, b)

    # Bonded wear strips support the mounting rails and stiffening ribs.
    # Taper their ends and leave the fleet stripes clear.
    for x, y, w, h in (
        (53, 1067, 90, 309), (242, 1627, 58, 202), (386, 322, 40, 347),
        (390, 905, 61, 349), (877, 1086, 62, 461), (1227, 761, 53, 387),
        (1569, 1680, 71, 144), (1746, 940, 63, 286),
    ):
        r, b = x + w - 1, y + h - 1
        taper = min(37, w // 2)
        p = [(x + 14, y), (r, y), (r, b - taper), (r - taper, b), (x, b), (x, y + 14)]
        ink.polygon(p, fill=SHIELD)
        relief.polygon(p, fill=185)

    for x, y, length in (
        (17, 62, 217), (302, 694, 189), (390, 343, 129), (802, 1471, 256),
        (1132, 608, 276), (1602, 749, 389), (1254, 1343, 183), (1982, 43, 229),
    ):
        rail(x, y, length)
    hatch(63, 72, 163, 109, SATIN)
    hatch(69, 1636, 121, 115, ICE)
    hatch(481, 979, 114, 120, SKID)
    hatch(635, 1850, 163, 121, PEARL)
    hatch(1354, 837, 121, 182, WARM)
    hatch(1858, 1425, 111, 98, SATIN)
    for x, y in COUPLINGS:
        coupling(x, y)
    vent(198, 1138, 99, 8)
    vent(707, 354, 110, 5)
    vent(944, 1807, 87, 8)
    vent(1786, 84, 138, 6)
    vent(1863, 1044, 96, 8)
    for x, y, width in ((174, 1327, 108), (559, 1572, 130), (928, 846, 144),
                        (1451, 1396, 145), (1817, 1904, 176)):
        patch(x, y, width)

    for x, y, count in ((485, 163, 3), (620, 1713, 3), (930, 674, 3),
                        (1388, 86, 2), (1530, 1834, 3)):
        connector(x, y, count)
    for x, y in ((199, 769), (496, 412), (705, 719), (705, 644),
                 (1037, 1325), (1242, 399), (1487, 369), (1427, 1036),
                 (1383, 1884), (1806, 330), (1840, 1202)):
        latch(x, y)

    # Backing strips on the high-load skin joints. Keep the interrupted
    # witness stripe beside the real fixings so that it follows the seam.
    for x, y, count in ((249, 55, 2), (76, 1072, 4), (320, 1573, 6),
                        (790, 20, 3), (405, 931, 5), (892, 547, 5),
                        (1126, 1719, 5), (1622, 42, 3), (1245, 811, 5),
                        (1737, 259, 3), (1992, 1349, 7)):
        plate(x, y, 27, 49 * count, 9, SKID, 178)
        plate(x + 4, y + 4, 19, 49 * count - 8, 7, SATIN, 194)
        for k in range(count):
            pin(x + 13, y + 24 + k * 49, True)
        for k in (6, 39):
            plate(x + 33, y + k, 5, 28, 0, CERAMIC, 188)

    # Pairs of shallow ribs stiffen the longer, unsupported skins.
    # One side of each channel is a gently sloping die face, the other
    # turns back to the plane of the skin below a bonded abrasion strip.
    for x, y, length in (
        (268, 270, 118), (255, 1645, 154), (704, 70, 183), (770, 960, 264),
        (895, 1133, 288), (1082, 1396, 118), (1267, 36, 145), (1615, 376, 103),
        (1640, 1307, 215), (1577, 1686, 122), (1758, 1007, 169),
    ):
        paint = index.getpixel((x, y))
        for i in range(2):
            a = x + i * 23
            b = y + i * 12
            d = length - i * 23
            plate(a, b, 16, d, 8, paint, 151)
            plate(a + 3, b + 5, 10, d - 10, 5, paint, 169)
            plate(a + 10, b + 7, 3, d - 14, 1, SKID, 181)

    # Replaceable ceramic shields have a chamfered lead-in, a staggered
    # inspection line and exposed metal where their retaining shoes sit.
    for x, y, w in ((45, 912, 203), (450, 1430, 243), (950, 560, 151),
                    (1381, 1470, 196), (1783, 237, 153)):
        a, b = x + w, y + 22
        for v, t, paint, z in ((0, 26, SKID, 183), (0, 19, CERAMIC, 196),
                               (13, 4, TITANIUM, 172)):
            stroke([(x, y + v), (x + 32, y + v), (x + 54, b + v), (a, b + v)],
                   t, paint, z)
        for u, v in ((x + 11, y), (a - 11, b)):
            plate(u - 10, v - 10, 21, 21, 4, TITANIUM, 199)
            pin(u, v, True)
        plate(a - 44, b - 8, 8, 16, 0, PRIMER, 196)

    # Projected markings can appear on either side of the fuselage.
    # Use short stripes and symbols that survive a mirrored UV basis.
    for x, y in ((97, 289), (542, 89), (969, 1174), (1814, 1389), (1420, 277)):
        for start, length in ((0, 61), (67, 15)):
            plate(x + start, y, length, 11, 1, OXIDE, 183)
        for k in range(3):
            a = x + 97 + k * 10
            ink.line((a, y, a - 7, y + 11), fill=STEEL, width=4)
        ink.line((x, y + 19, x + 37, y + 19), fill=STEEL, width=2)
    for x, y in ((190, 1993), (514, 1177), (1334, 1091), (1788, 193), (929, 1595)):
        for j in range(2):
            a = x + j * 12
            ink.line(((a, y), (a + 9, y + 9), (a, y + 18)), fill=OXIDE, width=5)
        for j, length in enumerate((44, 25, 37)):
            ink.line((x + 32, y + 3 + j * 6, x + 32 + length, y + 3 + j * 6),
                     fill=STEEL, width=3)
    # Cluster short, paired tool scores at the service points. The chip
    # mask also excludes the open seals between their parts.
    for x, y in ((113, 121), (75, 774), (218, 1162), (122, 1665), (518, 751),
                 (551, 1058), (764, 394), (1036, 311), (1498, 418), (1456, 987),
                 (1287, 1800), (1797, 174), (1884, 702), (1904, 1507)):
        for _ in range(21):
            u, v = x + rng.randrange(-85, 85), y + rng.randrange(-104, 104)
            slope = rng.uniform(-0.8, 0.8)
            for _ in range(rng.randint(1, 4)):
                a, b = u + rng.randrange(-6, 6), v + rng.randrange(-8, 8)
                length = int(4 + 45 * rng.random() ** 3)
                score.line((a, b, a + int(slope * length), b + length),
                           rng.randint(65, 231), rng.choice((1, 1, 2)))
    # Short doublers on the wide skins, standing clear of the welded
    # runs. Each 18 cm strap has two rows of flush 36 mm rivet heads at
    # half-pitch offset, returning to the unbroken skin between straps.
    for x, y, count in (
        (15, 591, 14), (337, 639, 10), (387, 24, 9), (831, 970, 16),
        (881, 1744, 11), (1173, 133, 12), (1223, 1329, 10),
        (1673, 824, 15), (1723, 933, 11), (2013, 584, 12),
    ):
        height_px = count*20+9
        paint = index.getpixel((x, y))
        plate(x, y, 20, height_px, 6, SKID, 174)
        plate(x+1, y+1, 18, height_px-2, 5, paint, 198)
        stroke([(x+17,y+7), (x+17,y+height_px-8)], 1, TITANIUM, 184)
        for i in range(count):
            for dx, dy in ((5, 0), (13, 10)):
                u, v = x+dx, y+i*20+9+dy
                disc(u, v, 2, STEEL, 176)
                disc(u, v, 1, SATIN, 194)
                if i in (0, count-1):
                    ink.line((u+2,v,u+3,v+1), fill=OXIDE, width=1)
    # A removable five-by-five carrier. The darker fired edges turn
    # into a compliant gap filler. Each block can expand independently.
    # Keep edges dielectric, even when chips expose the pale substrate.
    x, y, w, h = TILE_TRAY
    plate(x-4, y-4, w+8, h+8, 6, TITANIUM, 181)
    plate(x, y, w, h, 3, GAP, 143)
    for i in range(5):
        for j in range(5):
            a, b = x+5+38*i, y+5+38*j
            depth = 189 + (13*i+7*j) % 9
            tone = REPAIR if (i,j) in ((1,2), (3,4)) else FRIT
            plate(a, b, 36, 36, 3, FRIT, 173)
            plate(a+1, b+1, 34, 34, 2, tone, depth)
            # Fill/inspection plug and the mould's lot witness marks.
            u = a + (10 if j % 2 else 25)
            v = b + (10 if i % 2 else 25)
            disc(u, v, 3, FRIT, depth-10)
            disc(u, v, 2, tone, depth-4)
            for k in range(2 + (i+j) % 3):
                mark = 2*a+35-u+2*k-2
                tag = 2*b+35-v
                ink.line((mark, tag, mark, tag+2), fill=SHIELD)
    # Folded lap strap. Recess the centre gutter between two staggered
    # rows of plated fasteners, with a protected lifting slot at each end.
    x, y, w, h = LAP_JOINT
    plate(x-3, y-3, w+6, h+6, 4, GAP, 121)
    plate(x, y, w, h, 2, SKID, 183)
    plate(x+2, y+2, w-4, h-4, 2, TITANIUM, 193)
    plate(x+12, y+6, 10, h-12, 4, STEEL, 153)
    plate(x+14, y+8, 6, h-16, 2, GAP, 115)
    for i in range(10):
        for dx, stagger in ((7, 0), (26, 12)):
            pin(x+dx, y+10+30*i+stagger)
    for d in (23, h-41):
        plate(x+10, y+d, 14, 18, 3, SATIN, 198)
        plate(x+13, y+d+3, 8, 12, 2, CARBON, 139)
        plate(x+13, y+d+9, 8, 3, 0, BRONZE, 185)
    return index, height, cuts


def field(rng, size, w, h):
    """Periodic grain with independent correlation lengths on both axes."""
    data = rng.normal(size=(h, w)).astype("float32")
    border = np.pad(data, 2, mode="wrap")
    tile = Image.fromarray(border).resize(
        (size, size), Image.Resampling.BICUBIC, box=(2, 2, w + 2, h + 2)
    )
    return np.asarray(tile)


def sat(x):
    return np.clip(x, 0, 1)


def normals(surface, z):
    """OpenGL tangent-space normal with wrap derivatives on the unit hemisphere."""
    dx = np.roll(surface, 1, axis=1) - np.roll(surface, -1, axis=1)
    dy = np.roll(surface, -1, axis=0) - np.roll(surface, 1, axis=0)
    gain = 127.5 / np.sqrt(dx * dx + dy * dy + z * z)
    normal = np.empty((*surface.shape, 3), dtype="uint8")
    for i, axis in enumerate((dx, dy, z)):
        normal[..., i] = np.rint(127.5 + gain * axis)
    return normal


def scuffs(stock, seed):
    """Tapered handling marks in UV space, sampled at pixel centres.

    Zero denotes an ineligible surface. Each group of three parallel marks
    stops at the first change of stock on either side of the contact point.
    Distances to the tool axis determine both groove depth and raised lips.
    """
    h, w = stock.shape
    groups = max(1, w*h//4300)
    rng = np.random.default_rng(seed)
    # Bias some impacts toward the raised edges of removable hardware.
    x, y = rng.random((2, groups)) * np.array([[w], [h]])
    fittings = np.flatnonzero(stock == 2)
    if fittings.size:
        y[::3], x[::3] = np.divmod(rng.choice(fittings, size=len(y[::3])), w)
    angle = rng.uniform(-np.pi, np.pi, groups)
    dx, dy = np.repeat([np.cos(angle), np.sin(angle)], 3, axis=1)
    spread = np.tile([-1, 0, 1], groups) * rng.uniform(1.7, 3.8, 3*groups)
    slip = rng.uniform(-4., 4., 3*groups)
    x = np.repeat(x, 3) - spread*dy + slip*dx
    y = np.repeat(y, 3) + spread*dx + slip*dy

    # Step once per dominant-axis pixel and integrate perpendicular to
    # travel. This avoids extra-deep marks where rounding hits twice.
    step = np.arange(-24, 25)[:, None]
    t = step / np.maximum(abs(dx), abs(dy))
    u, v = x + t*dx, y + t*dy
    ix, iy = np.rint(u).astype(int), np.rint(v).astype(int)
    material = stock[iy % h, ix % w]
    centre = material[24]
    contact = (material == centre) & (centre != 0)
    contact[:24] = np.logical_and.accumulate(contact[23::-1])[::-1]
    contact[25:] = np.logical_and.accumulate(contact[25:])
    half = 5. + 19.*rng.random(len(x))**2
    load = rng.uniform(.42, 1., len(x)) * (.9 - .08*abs(spread))
    pressure = contact * sat(1. - (t/half)**2) * load
    pressure *= rng.uniform(.62, 1., pressure.shape)
    along_x = abs(dx) >= abs(dy)
    groove = np.zeros_like(stock, dtype="float32")
    burr = np.zeros_like(groove)
    for offset in range(-2, 3):
        a, b = ix + offset*~along_x, iy + offset*along_x
        distance = abs((b-v)*dx - (a-u)*dy)
        pixel = (b % h, a % w)
        strength = pressure * (stock[pixel] == centre)
        np.maximum.at(groove, pixel, strength * sat(1. - distance/.96))
        np.maximum.at(burr, pixel, strength * sat(1. - abs(distance-1.08)/.78))
    return groove, burr


def hull_stock(ids, depth):
    """Keep pressure seals, deep channels and ceramic shields intact."""
    painted = (ids <= ICE) & (depth > PRESS_FACE)
    fittings = np.isin(ids, [TITANIUM, STEEL, SATIN, SKID]) & (depth >= 150)
    return painted.astype("uint8") + 2*fittings.astype("uint8")


def jack_textures(out):
    """Shared undercarriage atlas, matching voyage_undercarriage.leg_stock.

    Keep the full 224 px circumference periodic around a cylinder. A
    16 px wrap protects the adjacent finish at the first four mip levels.
    Derive the tangent normal inside each lot, then bake the actual packed
    image's slope variance, including the reduction to a single texel.
    """
    size = 224
    rng = np.random.default_rng(6462)
    y, x = np.indices((size, size), dtype="float32") / size
    rgb = np.empty((512, 512, 3), dtype=np.uint8)
    normal = np.empty_like(rgb)
    orm = np.empty_like(rgb)

    def noise(w, h):
        return field(rng, size, w, h)

    def finish(col, row, albedo, height, ao, rough, metal, oxide=0.):
        area = np.s_[256*row:256*(row+1), 256*col:256*(col+1)]

        def tile(channels):
            data = np.stack(np.broadcast_arrays(*channels), -1)
            data = np.rint(np.clip(data, 0, 255)).astype("uint8")
            return np.pad(data, ((16, 16), (16, 16), (0, 0)), mode="wrap")

        rgb[area] = tile([albedo - oxide*k for k in (2, 11, 22)])
        orm[area] = tile([ao, rough, metal])
        normal[area] = np.pad(normals(height, 2.), ((16, 16), (16, 16), (0, 0)), mode="wrap")

    # Forged steel. Abrasion exposes reflective lips around darker cuts;
    # oxide breaks up both the metal response and the specular lobe.
    grain = noise(162, 87)
    brush = noise(191, 4)
    stain = sat(.36*noise(6, 9)+.15*noise(26, 23)-.11)
    worn, lip = scuffs(np.ones((size, size), dtype="uint8"), 614)
    finish(0, 0, 211+7*grain+8*brush-38*worn+31*lip-28*stain,
           .067*grain+.058*brush-.49*worn+.24*lip+.088*stain,
           252-39*worn-15*stain, 96+9*grain+7*brush+69*stain-33*lip+16*worn,
           229-141*stain+22*lip, stain)

    # Epoxy paint on seals and clamp bands. Most scratches stop in the
    # primer, with the deepest few exposing bright metal at the burr.
    peel = noise(83, 104)
    dust = sat(.34*noise(7, 8)+.19*noise(51, 74)+.24)
    cuts, edges = scuffs(np.ones((size, size), dtype="uint8"), 615)
    bare = sat((cuts-.48)*3.8)
    finish(1, 0, 225+5*peel-37*dust-28*cuts+26*bare+19*edges,
           .052*peel-.33*cuts+.17*edges+.04*dust,
           255-39*cuts, 128+9*peel+46*dust-54*bare,
           213*bare, dust)

    # Nickel rods. A narrow longitudinal oil film crosses the transverse
    # turning marks. Keep the highlights wider than a polished mirror.
    bands = np.sin(2*np.pi*42*y+.27*noise(3, 11))
    draw = noise(201, 7)
    oil = sat(.46*noise(20, 3)+.21*noise(7, 8)+.23)
    finish(0, 1, 242+4*draw+3*bands-16*oil, .027*draw+.022*bands,
           255-4*oil, 75+8*draw+6*bands-19*oil, 249-27*oil, oil)

    # Moulded pressure pads. Split the wide strip into staggered blocks.
    # Recessed sipes hold soil, but the broad compressed faces burnish.
    mould = noise(204, 203)
    ripple = np.sin(2*np.pi*2*y)
    slot = np.abs(np.sin(np.pi*(14*x+.38*ripple)))
    sipe = 1.-sat((slot-.09)*4.2)
    contact = (1.-sipe)*sat(.53+.26*noise(12, 9))
    soil = sat(.14+.48*sipe+.19*noise(6, 7))
    finish(1, 1, 203+11*mould-45*sipe+24*soil+12*contact,
           .087*mould-.62*sipe+.07*soil, 253-54*sipe,
           196+10*mould+22*soil-33*contact, 0., soil)

    bias = mip_gloss_loss(normal, orm[..., 1])
    Image.fromarray(rgb).save(out / "jack_base.png")
    Image.fromarray(normal).save(out / "jack_normal.png")
    Image.fromarray(np.dstack([orm, bias])).save(out / "jack_orm.png")


def fitting_textures(out):
    """Two smaller sampling scales for the cockpit and close-range hardware.

    Vertex paint sets the absolute colour of each fitting. Preserve it with
    a nearly white albedo, putting the grain mainly in the specular response.
    The roughness and metal channels are linear, including in the chrome ram.
    """
    size = 512
    rng = np.random.default_rng(3352)

    def noise(w, h):
        return field(rng, size, w, h)

    def save(name, color, ao, rough, metal, relief):
        normal = normals(relief, 2.)
        orm = np.rint(np.clip(np.stack([ao, rough, metal], -1), 0, 255)).astype("uint8")
        bias = mip_gloss_loss(normal, orm[..., 1])
        Image.fromarray(np.rint(np.clip(color, 0, 255)).astype("uint8")).save(out / f"{name}_base.png")
        Image.fromarray(np.dstack([orm, bias])).save(out / f"{name}_orm.png")
        Image.fromarray(normal).save(out / f"{name}_normal.png")

    # Longitudinal draw lines are broken by much finer transverse tooling
    # marks on the shaft. Burnishing and oxide change the width of the
    # reflected strip much more strongly than the vertex-tinted albedo.
    grain = noise(421, 6)
    feed = noise(61, 3)
    stain = noise(6, 9) + .49 * noise(38, 27)
    stroke = noise(28, 5)
    turn = noise(8, 287)
    scuff = sat(1.42 * turn + .72 * noise(13, 17) - 2.66)
    # Keep this additional pass independent of the original weave sequence.
    pass_marks = field(np.random.default_rng(463), size, 3, 53)
    polish = sat(.39 * stroke + .28 * pass_marks + .29)
    oxide = sat(.51 * stain + .19 * feed - .39) * (1 - polish)
    # A shallow tool-feed pattern across the brushed direction. The wet
    # crests reflect a narrower strip of sky than the unpolished valleys.
    # Keep complete windings across V so repeating a long shaft is seamless.
    phase = np.arange(size, dtype="float32")[:, None] * (2*np.pi*58/size)
    cut = np.sin(phase + .21*pass_marks + .17*stroke)
    lathe = cut * (.45 + .55 * polish) * (1-oxide)
    luma = 241 + 3 * grain + 4 * feed + 2 * turn + 10 * polish + 9 * scuff + 3 * lathe
    color = np.stack([luma - v * oxide for v in (18, 28, 42)], -1)
    rough = 94 + 8 * grain + 7 * feed + 5 * turn + 5 * pass_marks
    rough += 54 * oxide - 34 * polish - 24 * scuff - 12 * lathe
    relief = .056 * grain + .066 * feed + .031 * turn + .066 * pass_marks
    relief += .094 * stain - .125 * scuff + .092 * lathe
    # Handling polishes the lips of a groove and cuts through the oxide.
    # At a 1.32 m repeat, each fitting texel covers just under 2.6 mm.
    groove, burr = scuffs(np.ones((size, size), dtype="uint8"), 347)
    color += (12*burr - 34*groove)[..., None]
    rough += 28*groove - 37*burr
    relief += .29*burr - .53*groove
    save("alloy", color, 255 - 17*scuff - 36*groove, np.clip(rough, 51, 180),
         249 - 103*oxide*(1.-groove), relief)

    # Two-over-two twill under a satin resin coat. Each 8 mm tow bends into
    # the neighbouring crossover. A smoothly varying thread displacement
    # breaks the perfect lattice while preserving the periodic weave.
    y, x = np.indices((size, size), dtype="float32") * (96 / size)
    x += .074 * noise(8, 6)
    y += .074 * noise(6, 8)
    over = (np.floor(x) - np.floor(y)) % 4 < 2
    across = np.where(over, x, y)
    crown = np.sin(np.pi * (across % 1))
    fibre = np.where(over, noise(375, 22), noise(22, 375))
    wear = sat(.5 * noise(8, 9) + .16 * noise(44, 33) - .13)
    satin = noise(153, 140)
    luma = 224 + 15 * crown + 9 * over + 3 * fibre + 8 * wear + 3 * satin
    color = np.stack([luma, luma, luma], -1)
    rough = 161 - 12 * crown + 10 * over + 8 * satin + 5 * fibre - 28 * wear
    relief = .077 * crown + .015 * fibre + .022 * satin
    # A broken resin coat scatters more light but never becomes metal.
    groove, burr = scuffs(np.ones((size, size), dtype="uint8"), 349)
    color += (26*groove + 9*burr)[..., None]
    rough += 56*groove - 15*burr
    relief += .13*burr - .32*groove
    save("fibre", color, 243 + 12*crown - 25*groove, rough, np.zeros_like(crown), relief)


def tool_tracks(ids, depth):
    """Pressure tracks beside the fixed seams and rotary wear at filler caps."""
    track, temper, wipe = (np.zeros_like(depth) for _ in range(3))
    # The overlapping nuggets of a resistance seam weld form a shallow
    # scalloped impression. Leave clearance for each removable fitting and
    # stagger the start and stop tabs on the two sides of each joint.
    for x, start, stop, pitch in (
        (12, 35, 456, 6), (12, 1038, 1428, 7), (360, 74, 407, 6),
        (384, 525, 773, 5), (360, 1035, 1468, 7), (384, 1482, 1766, 6),
        (854, 356, 733, 7), (878, 54, 422, 6), (854, 1493, 1762, 5),
        (1196, 573, 963, 6), (1220, 291, 625, 7), (1196, 1081, 1611, 5),
        (1696, 296, 612, 7), (1720, 521, 814, 6), (1696, 1280, 1574, 5),
        (2036, 935, 1221, 6), (2036, 1450, 1767, 7),
    ):
        area = np.s_[start:stop, x-6:x+7]
        y, dx = np.indices(track[area].shape, dtype="float32")
        dy = (y + pitch / 2) % pitch - pitch / 2
        radius = np.hypot(dx - 6, dy)
        contact = sat(np.minimum(y, stop - start - 1 - y) / 9)
        contact *= (ids[area] <= ICE) & (depth[area] > PRESS_FACE)
        track[area] = sat((4.6 - radius) / 2.8) * contact
        temper[area] = sat(1 - abs(radius - 4.5) / 2.4) * contact

    # Quarter-turn tools polish the exposed shoulders, leaving the rubber
    # seal, markings and deep sockets untouched. Vary the insertion angle.
    y, x = np.indices((145, 145), dtype="float32") - 72
    radius, angle = np.hypot(x, y), np.arctan2(y, x)
    for i, (a, b) in enumerate(COUPLINGS):
        area = np.s_[b-72:b+73, a-72:a+73]
        arc = sat(1.6 * np.cos(2 * angle + i * 2.4) + .35)
        lap = sat(1 - abs(radius - 51) / 19)
        rings = .71 + .29 * np.cos(radius * 1.28 + i + .6 * np.sin(3 * angle))
        shoulder = (ids[area] <= ICE) | (ids[area] == SKID) | (ids[area] == SATIN)
        wipe[area] = arc * lap * rings * shoulder
    return track, temper, wipe


def mip_gloss_loss(normal, rough):
    """Per-mip perceptual roughness increments, in Bevy's upload order.

    The squared length of the average unit normal is one minus the total
    directional variance. Never normalize the averages between levels or
    the fine scratches disappear from the variance at longer distances.
    """
    size = len(rough)
    assert rough.shape == (size, size) and size > 0 and size & (size - 1) == 0
    assert normal.shape == (size, size, 3)
    mean = normal.astype("float32") - 127.5
    mean /= np.linalg.norm(mean, axis=2, keepdims=True)
    # glTF ignores ORM alpha. Pack the deltas there so both textures may
    # arrive in any order, with no extra image, shader or live dependency.
    alpha = np.full(size * size, 255, dtype="uint8")
    offset = 0
    while size > 1:
        size //= 2
        mean = mean.reshape(size, 2, size, 2, 3).mean(axis=(1, 3))
        variance = sat(1 - np.sum(mean * mean, axis=2))
        # Match planets::orm_mips. Add a conservative share of the slope
        # variance to GGX width squared (perceptual roughness to the fourth).
        energy = (rough.astype("int32") ** 2).reshape(size, 2, size, 2).sum(axis=(1, 3))
        rough = np.rint(.5 * np.sqrt(np.maximum(0, energy - 1).astype("float32")))
        widened = ((rough / 255) ** 4 + .18 * variance) ** .25
        delta = np.clip(np.rint(255 * widened - rough), 0, 44).astype("uint8")
        alpha[offset:offset+size*size] -= delta.ravel()
        offset += size * size
    return alpha.reshape(normal.shape[:2])


def armour_textures(g):
    """Bake only the three shared hull maps, without rebuilding geometry."""
    size = g.TILE
    index, height, cuts = swatch(size)
    rng = np.random.default_rng(83)

    def noise(w, h):
        return field(rng, size, w, h)

    def blur(source, radius):
        pad = int(radius * 3) + 1
        tile = Image.fromarray(np.pad(np.asarray(source), pad, mode="wrap"))
        blurred = tile.filter(ImageFilter.GaussianBlur(radius))
        return np.asarray(blurred, dtype="float32")[pad:-pad, pad:-pad]

    def mask(condition):
        return condition.astype("uint8") * 255

    palette = np.array(
        [(*bytes.fromhex(c), r, m) for c, r, m in FINISHES], dtype="uint8"
    )
    ids = np.asarray(index)
    depth = np.asarray(height, dtype="float32")
    skin = ids <= ICE
    drawn = skin & (depth <= PRESS_FACE)
    metal = palette[ids, 4].astype("float32") / 255

    # Broad recesses shade the whole pocket. The narrow component is
    # strongest in the gasket undercut and the bottom of a screw socket.
    normal_z = 62.0  # Height units per two texels, shared by AO and tangent slopes.
    near, mid, far = (blur(height, r) for r in (2, 6, 23))
    cavity = .42 * sat((near - depth) / 41) + .31 * sat((mid - depth) / 59)
    cavity += .29 * sat((far - depth) / 75) + .24 * sat((173 - far) / 64)

    # The adjacent rim masks a finite angle of sky. Sample both sides of
    # each texel so that an isolated slot and an open step shade differently.
    blocked = np.zeros_like(depth)
    for a in (0, 1):
        for d in (-1, 1):
            rise = np.maximum(np.roll(depth, 2 * d, axis=a) - depth, 0)
            blocked += rise**2 / (normal_z**2 + rise**2)
    cavity = .79 * cavity + .16 * blocked
    lip = sat((depth - near) / 24 + (depth - mid) / 47 + (depth - far) / 94)

    # Rolling direction follows the billet. Stamped inserts pick up the die's
    # transverse grain. The painted areas carry much less mill texture.
    brush = np.where((ids == SATIN) | drawn, noise(16, 652), noise(526, 16))
    lines = noise(146, 8)
    mill = noise(5, 127)
    cloud = .76 * noise(14, 8) + .45 * noise(38, 27)
    mottling = noise(156, 132)
    score = np.asarray(cuts, dtype="float32") / 255
    track, temper, wipe = tool_tracks(ids, depth)
    # Coarse overlapping spray passes on ceramic, and narrower dressing
    # passes on metal. Use separate tooling noise to preserve the paint lots.
    tooling = np.random.default_rng(792)
    spray = field(tooling, size, 57, 6)
    dressing = field(tooling, size, 8, 119)
    coat = sat(.49 + .41 * spray + .15 * mottling) * (skin & ~drawn)
    polish = sat(.33 + .42 * dressing + .2 * brush) * (metal > .8)

    # A scuff first uncovers a narrow band of primer. Only the deep core
    # reaches conductive metal. Don't put scratches across an open seal.
    damage = lip * (.94 + .26 * mottling + .31 * brush + .16 * cloud)
    damage *= sat(.24 + .57 * lip + .48 * noise(353, 209))
    # Bake the tracks while material IDs are available. An RGB-only
    # runtime pass cannot distinguish a paint chip from a glass edge.
    groove, burr = scuffs(hull_stock(ids, depth), 341)
    damage = np.maximum(damage, 1.29 * score)
    damage = np.maximum(damage, 1.62*groove)
    glass = (ids == FRIT) | (ids == REPAIR)
    dielectric = glass | np.isin(ids, [CARBON, GAP, CERAMIC, OXIDE])
    exposed = sat((damage - .78) * 3) * ~dielectric
    primer = (sat((damage - .62) * 4.5) - exposed) * skin

    # Oxide blooms and deposits at the joint stay outside the exposed lip.
    fittings = mask(np.isin(ids, [STEEL, SATIN, BRONZE]))
    oxide = sat((blur(fittings, 13) - blur(fittings, 2)) / 91)
    oxide *= (1 - exposed) * sat(.82 + .24 * mottling)
    traffic = sat(blur(mask((depth < 137) & (ids == GAP)), 31) / 11)
    buff = traffic * sat(.48 * cloud + .33 * lines + .18 * brush + .18)
    gasket = mask(depth < 149)
    bead = sat(blur(gasket, 5) / 67)
    halo = sat(blur(gasket, 27) / 42)
    seam = sat(.73 * bead + .47 * halo) * (1 - exposed)
    seam *= sat(.73 + .25 * cloud + .15 * lines + .13 * mottling)

    # Ash diffuses out of the cooling slots, widening downstream. Long
    # runnels start only at interrupted seals and recessed heads.
    slot = mask(depth == SLOT_FLOOR)
    ash = sum(
        np.roll(blur(slot, radius), shift, axis=0) * weight
        for radius, shift, weight in ((8, 14, .73), (17, 53, .57), (33, 117, .34))
    )
    heat = sat(ash / 153 * (1.01 + .33 * lines + .13 * brush))
    drain = mask((depth < 130) & (np.roll(depth, -1, axis=0) >= 155))
    wick = blur(drain, 2)
    streak = sum(np.roll(wick, d, axis=0) * (1 - d / 132) for d in range(3, 132, 4))
    runnel = sat(streak / 98) * sat(.39 + .24 * cloud + .34 * noise(273, 7) + .15 * brush)
    residue = sat(.44 * cloud + .19 * lines + .14 * mottling - .39)
    chalk = sat(1 - np.abs(residue - .22) * 11)

    # The impressed skin has been polished by the draw die. Its turned rim
    # carries a brighter stripe. Keep these shifts even on a single lot.
    lot = np.where(skin & ~drawn, (depth - 193) / 8, 0)
    grain = 5.2 * cloud + 2.8 * lines + (.69 + 3.1 * metal) * brush + 1.6 * mill
    offset = grain + 12 * lip - 25 * cavity - 18 * residue + 4 * chalk
    # Slight lot variation in fired tiles persists beyond the last mip
    # where the expansion gaps themselves can be resolved.
    firing = glass * np.clip((depth-193)/4., -1., 1.)
    offset += 11*firing + 17*burr - 28*groove
    offset += 8 * lot - 16 * drawn - 32 * seam - 34 * runnel
    offset -= 11 * (drawn & (depth == PRESS_RIM))
    offset += 9 * buff
    offset += 7 * coat + 6 * polish + 15 * wipe - 33 * track
    rgb = np.empty((size, size, 3), dtype="uint8")
    for c, burn in enumerate((54, 72, 86)):
        base = palette[ids, c] + offset - heat * burn - oxide * (7, 15, 26)[c]
        base -= temper * (12, 23, 36)[c]
        # The gasket already receives geometric occlusion from the red ORM
        # channel. Baking the entire cavity a second time clips even the
        # lit edges to the same black as the floor of the vent.
        seal = palette[GAP, c] + .58 * grain - 6 * cavity - 7 * heat
        base = np.where(ids == GAP, seal, base)
        base += (palette[PRIMER, c] + grain - base) * primer
        alloy = palette[EDGE, c] - 25 * (1 - metal) + grain
        value = base + (alloy - base) * exposed
        rgb[..., c] = np.clip(np.rint(value / 3) * 3, 24, 255)
    Image.fromarray(rgb).save(g.OUT / "panels.png", compress_level=7)

    rough = palette[ids, 3] + 9 * cloud + 4 * lines + (1 + metal * 4) * brush
    rough += 30 * residue + 44 * heat + 29 * cavity - 22 * lip
    rough += 22 * oxide + (6 + 3 * metal) * noise(32, 73) + 2 * mottling
    rough += 24 * runnel + 29 * seam - 15 * lot + 4 * mill - 24 * drawn
    rough += 9 * (drawn & (ids == WARM)) - 19 * buff
    rough += 23 * coat - 14 * polish - 37 * wipe + 32 * temper - 15 * track
    rough += (palette[PRIMER, 3] - rough) * primer
    rough += (palette[EDGE, 3] - rough) * exposed
    metal += .13 * drawn + .12 * buff * skin
    metal += (1 - metal) * (.61 * track + .24 * wipe)
    metal += (palette[PRIMER, 4] / 255 - metal) * primer
    metal += (1 - metal) * exposed
    # Hot edges lose reflectance and pick up a rough, crazed finish.
    # Never reveal conductive metal beneath the glass coating.
    metal[dielectric] = 0
    rough += 24*groove - 49*burr
    rough += glass * (15*lip + 8*mottling) - 9*firing
    metal *= 1 - sat(.58 * residue + .78 * heat + .27 * oxide + .37 * seam)
    rgb[..., 0] = 255 - 3 * np.rint(70 * sat(cavity + .052*track + .17*groove))
    rgb[..., 1] = np.clip(np.rint(rough / 4) * 4, 49, 240)
    rgb[..., 2] = np.clip(np.rint(127.5 * metal) * 2, 0, 255)

    # The die forms a soft shoulder before the steeper folded edge. The two
    # widths let a changing grazing light find the seam through lower mips.
    surface = .76 * blur(height, .87) + .24 * near + .59 * (mid - far) - 19 * halo
    surface -= 6*primer + 12*exposed + 27*groove - 14*burr
    surface += 15 * noise(20, 17) + 2.5 * lines + 1.5 * mill
    surface += .86 * metal * brush + .38 * mottling
    surface += 2.7 * coat + 2 * temper - 11 * track - 2.4 * wipe
    normal = normals(surface, normal_z)
    Image.fromarray(normal).save(g.OUT / "thermal.png", compress_level=7)
    bias = mip_gloss_loss(normal, rgb[..., 1])
    Image.fromarray(np.dstack([rgb, bias])).save(g.OUT / "coating.png", compress_level=7)


def textures(g):
    """Bake the armour and shipboard hardware. Signage is built separately."""
    armour_textures(g)
    fitting_textures(g.OUT)


def instruments(atlas, draw, font):
    """Four independently readable instrument pages and a strip of hull type.

    Use reference marks and schematics for the wall displays and fallback
    LCD faces. The game renders live instrumentation over the pilot displays.
    Preserve the atlas rectangles used by voyage_ships.sticker.
    """
    from math import cos, pi, sin, tau

    ice, mint, amber = "#d3e9e5", "#7bced2", "#ffc281"
    dim, grid, dark = "#547888", "#224455", "#081723"
    pages = [
        ("ATT", "ATTITUDE", ("ROLL", "PITCH", "YAW")),
        ("NAV", "ORBITAL PLANE", ("AXIS", "NODE", "TRACK")),
        ("PWR", "POWER ROUTING", ("LINK", "LOAD", "CELL")),
        ("ECS", "CABIN PRESSURE", ("AIR", "LOCK", "FLOW")),
    ]
    for i, (code, title, keys) in enumerate(pages):
        ox, oy = i % 2 * 1024, i // 2 * 512

        def text(x, y, value, size=22, colour=ice, align="mm"):
            draw.text((ox + x, oy + y), value, font=font(size), fill=colour, anchor=align)

        def line(points, colour=dim, weight=2):
            draw.line([(ox + x, oy + y) for x, y in points], fill=colour, width=weight)

        def box(x, y, w, h, colour, edge=None):
            draw.rectangle((x + ox, y + oy, x + ox + w, y + oy + h),
                           fill=colour, outline=edge, width=2)

        def ring(x, y, rx, ry, colour, weight=2):
            draw.ellipse((ox + x - rx, oy + y - ry, ox + x + rx, oy + y + ry),
                         outline=colour, width=weight)

        box(0, 0, 1023, 511, dark)
        box(9, 9, 1005, 493, None, grid)
        box(23, 20, 104, 44, mint)
        text(75, 42, code, 35, dark)
        text(147, 42, title, 30, ice, "lm")
        text(980, 43, "SOL   /   0" + str(i + 1), 24, mint, "rm")
        line([(23, 76), (1000, 76)], dim, 2)
        line([(23, 438), (1000, 438)], dim, 2)
        for j, key in enumerate(("SYS", *keys, "REF", "MODE")):
            x = 30 + 162 * j
            box(x, 452, 152, 36, grid if j != 1 else "#275060")
            text(x + 76, 470, key, 23, mint if j != 1 else ice)

        if i == 0:
            # Reference horizon, bank arc, graduated tapes and boresight.
            box(266, 90, 491, 167, "#1c4a62")
            box(266, 258, 491, 165, "#493b35")
            line([(266, 257), (757, 257)], ice, 4)
            for sign in (-1, 1):
                for j in range(1, 6):
                    y = 257 + sign * j * 26
                    half = 75 if j % 2 == 0 else 39
                    line([(512 - half, y), (512 + half, y)], ice, 2)
                    if j % 2 == 0:
                        text(604 if j == 4 else 618, y, str(j * 5), 18)
                for j in range(21):
                    y = 107 + 15 * j
                    x = 512 + sign * 263
                    line([(x, y), (x + (36 if j % 5 == 0 else 17) * sign, y)], mint, 3)
                box(512 + 365 * sign - 48, 228, 96, 53, "#112e3c", mint)
                text(512 + 365 * sign, 255, "VEC" if sign > 0 else "REF", 26)
            for j in range(-9, 10):
                a = j * pi / 28
                v = (sin(a), -cos(a))
                points = [(512 + v[0] * r, 257 + v[1] * r)
                          for r in (153, 132 if j % 3 == 0 else 144)]
                line(points, ice, 3)
            line([(323, 248), (446, 248), (468, 271), (488, 250),
                  (536, 250), (556, 271), (578, 248), (701, 248)], amber, 7)
            ring(512, 256, 13, 13, amber, 4)
        elif i == 1:
            # Orbital projection and nodes. No fake destination or distance.
            for r in (51, 97, 146, 169):
                ring(512, 257, r, r, dim if r == 169 else grid)
            for j in range(72):
                a = tau * j / 72
                line([(512 + r * cos(a), 257 + r * sin(a))
                      for r in (168, 146 if j % 6 == 0 else 160)], mint, 3)
            for j, label in enumerate(("A", "B", "C")):
                y = 125 + 98 * j
                text(80, y, label, 30, ice)
                for k in range(3):
                    box(114, y + k * 12 - 16, 119 - k * 34, 5, dim if k else mint)
            ring(512, 257, 41, 41, mint, 4)
            ring(512, 257, 16, 41, dim)
            ring(512, 257, 41, 11, dim)
            arc = [(512 + 247 * cos(a), 257 - 97 * cos(a) + 81 * sin(a))
                   for a in np.linspace(0, tau, 150)]
            line(arc, amber, 5)
            for j in (12, 83):
                x, y = arc[j]
                box(x - 9, y - 9, 18, 18, ice)
            for j, label in enumerate(("AN", "DN", "REF")):
                text(886, 126 + 102 * j, label, 25, mint)
                line([(803, 150 + j * 102), (962, 150 + j * 102)], dim, 3)
        elif i == 2:
            # Split DC buses. Feeds, couplers and breaker banks are readable
            # at a distance as one continuous power-distribution diagram.
            for s in (-1, 1):
                x = 512 + 226 * s
                line([(x, 151), (x, 197), (512, 197)], mint, 5)
                box(x - 88, 95, 176, 58, grid, mint)
                text(x, 125, "BUS " + ("A" if s < 0 else "B"), 30)
            box(464, 181, 96, 33, dark, amber)
            text(512, 198, "TIE", 22, amber)
            for j, label in enumerate(("RCS", "NAV", "ECS", "AUX", "COM", "BAT", "PMP", "H2O")):
                x = 99 + 118 * j
                line([(286 if j < 4 else 738, 197), (x, 197), (x, 231)], mint, 4)
                for k in range(10):
                    colour = grid if k > (6, 7, 4, 5, 8, 6, 3, 7)[j] else mint
                    box(x - 32, 364 - 13 * k, 64, 8, colour)
                box(x - 22, 219, 44, 15, amber if j in (3, 6) else ice)
                text(x, 406, label, 24)
        else:
            # Pressure bulkheads and a paired supply/return loop.
            for s in (-1, 1):
                x = 512 + 322 * s
                ring(x, 257, 120, 120, grid, 14)
                for j in range(41):
                    a = pi * (0.78 + j * 1.44 / 40)
                    colour = amber if j in (0, 1, 39, 40) else mint
                    line([(x + r*cos(a), 257 + r*sin(a))
                          for r in (121, 99 if j % 5 == 0 else 111)], colour, 5)
                text(x, 259, "O2" if s < 0 else "CO2", 43)
                text(x, 344, "FEED" if s < 0 else "RETURN", 21, mint)
            for j, label in enumerate(("HAB", "LIFT", "EVA")):
                y = 157 + 99 * j
                line([(349, y), (675, y)], mint, 4)
                box(424, y - 30, 176, 60, grid, ice)
                text(512, y, label, 30)
            for x in (349, 675):
                line([(x, 157), (x, 355)], dim, 5)
                line([(x, 257), (x - 39 if x < 512 else x + 39, 257)], amber, 5)

    # Compact the last four placards before reserving 32 rows for equipment
    # lettering. These cells use sRGB ink on a dark powder-coated backing.
    bottom = atlas.crop((0, 1792, 2048, 2048))
    atlas.paste(bottom.resize((2048, 224), Image.Resampling.LANCZOS), (0, 1792))
    draw.rectangle((0, 2016, 2047, 2047), fill="#26323c")
    for i, character in enumerate("0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ-/"):
        draw.text((24*i+12, 2032), character, font=font(26), anchor="mm", fill="#d6dad5")


def service_strip(variant):
    """Sample inside the ink bleed, clear of the adjacent type cells."""
    return (932+278*variant, 2018, 268, 28)


def service_marks(draw, font, registry):
    """Owner-specific safety markings on the outboard inspection lids."""
    for i, warning in enumerate(("HOT SKIN", "NO LIFT", "PURGE GAS", "DUST SEAL")):
        x, y, w, h = service_strip(i)
        draw.rectangle((x-3,y-2,x+w+3,y+h+1), fill="#232e35")
        for k in range(3):
            u = x+2+12*k
            draw.polygon([(u,y+24), (u+7,y+24), (u+15,y+4), (u+8,y+4)], fill="#e9a55e")
        draw.text((x+49,y+14), warning, font=font(21), anchor="lm", fill="#ebe8da")
        draw.line((x+193,y+4,x+193,y+24), fill="#6f8285", width=2)
        draw.text((x+w-9,y+14), registry[i].split()[-1], font=font(22), anchor="rm",
                  fill="#aebdc0")
