"""Generate three scales of fleet surface finish with NumPy and Pillow.

The mesh supplies the large livery shapes. One indexed armour mask drives the sRGB
skin, linear occlusion/roughness/metalness and OpenGL tangent normals. Both
smaller fitting textures share the same channel conventions.
"""

from random import Random

import numpy as np
from PIL import Image, ImageDraw, ImageFilter

# Large hull plates use the same ceramic-loaded metallic coating. Metalness
# there represents sub-texel coverage. Reserve bare metal and opaque ceramic
# paint for actual fittings, thermal strips and the worn edges of each sheet.
PEARL, WARM, ICE, SATIN, TITANIUM, STEEL, CARBON, GAP, EDGE, BRONZE, OXIDE, CERAMIC = (
    range(12)
)
FINISHES = (
    ("eeeae1", 136, 41),
    ("d1c6b2", 152, 63),
    ("c3c5c2", 112, 108),
    ("d4d8d8", 64, 247),
    ("999b9b", 103, 214),
    ("747879", 91, 222),
    ("424c57", 149, 14),
    ("262e37", 176, 17),
    ("e9e7df", 54, 255),
    ("dba673", 81, 238),
    ("a4412d", 141, 10),
    ("deded9", 116, 6),
)


def swatch(size):
    """Retaining flanges, service panels and the seals below their lips."""
    rng = Random(174)
    index = Image.new("L", (size, size), GAP)
    height = Image.new("L", (size, size), 82)
    ink, relief = ImageDraw.Draw(index), ImageDraw.Draw(height)

    def plate(x, y, w, h, cut, paint, depth):
        c = min(cut, w // 2, h // 2)
        r, b = x + w - 1, y + h - 1
        path = [
            (x + c, y),
            (r - c, y),
            (r, y + c),
            (r, b - c),
            (r - c, b),
            (x + c, b),
            (x, b - c),
            (x, y + c),
        ]
        ink.polygon(path, fill=paint)
        relief.polygon(path, fill=depth)

    def pin(x, y):
        # Counterbore, machined head, recessed driver slot.
        ink.ellipse((x - 5, y - 5, x + 5, y + 5), fill=STEEL)
        relief.ellipse((x - 5, y - 5, x + 5, y + 5), fill=121)
        ink.ellipse((x - 3, y - 3, x + 3, y + 3), fill=SATIN)
        relief.ellipse((x - 3, y - 3, x + 3, y + 3), fill=176)
        ink.line((x - 2, y, x + 2, y), fill=CARBON)

    def flange(x, y, w, h, paint, depth, cut):
        plate(x, y, w, h, cut, GAP, 102)
        plate(x + 3, y + 3, w - 6, h - 6, cut - 2, STEEL, 149)
        plate(x + 6, y + 6, w - 12, h - 12, cut - 3, paint, depth)

    def service(x, y, size, paint):
        # Recessed access hatch with two hinges and an insulated pull.
        w, h = size, int(size * 0.59)
        flange(x, y, w, h, paint, 178, 15)
        for k in (24, w - 49):
            plate(x + k, y - 3, 25, 13, 2, STEEL, 191)
            plate(x + k + 2, y, 21, 6, 1, SATIN, 208)
        for k in (15, w - 15):
            pin(x + k, y + h - 15)
        plate(x + w // 2 - 20, y + h - 25, 40, 18, 4, GAP, 136)
        plate(x + w // 2 - 16, y + h - 22, 32, 8, 2, TITANIUM, 184)
        for k in range(4):
            ink.rectangle(
                (x + 18, y + 24 + k * 4, x + 49 - 6 * (k % 3), y + 25 + k * 4),
                fill=STEEL,
            )

    def vent(x, y, w, count):
        flange(x, y, w, count * 14 + 26, CARBON, 134, 12)
        for k in range(count):
            j = y + 12 + 14 * k
            plate(x + 12, j, w - 24, 12, 2, GAP, 75)
            plate(x + 13, j, w - 26, 6, 1, STEEL, 162)
            plate(x + 15, j, w - 30, 2, 0, SATIN, 175)
        plate(x + 4, y + 14, 3, 27, 0, BRONZE, 170)

    # Stagger the transverse joins. The folded strips run along the sheet
    # instead of alternating between bright and dark checkerboard panels.
    rows = (
        (506, ((638, ICE), (274, WARM), (795, PEARL), (341, ICE))),
        (284, ((274, PEARL), (380, ICE), (725, WARM), (669, PEARL))),
        (685, ((413, PEARL), (602, ICE), (267, WARM), (766, ICE))),
        (176, ((785, ICE), (309, WARM), (697, ICE), (257, PEARL))),
        (397, ((453, WARM), (629, PEARL), (551, WARM), (415, ICE))),
    )
    y = 0
    for row, (h, tiles) in enumerate(rows):
        x = 0
        for col, (w, paint) in enumerate(tiles):
            depth = rng.randrange(185, 198)
            c = rng.choice((8, 13, 18, 24))
            plate(x + 1, y + 1, w - 2, h - 2, c, STEEL, 121)
            plate(x + 3, y + 3, w - 6, h - 6, c - 1, paint, depth)
            # Socketed titanium wear pads replace a small portion of the
            # ceramic blanket. The paired border reveals the folded lip.
            if (row, col) in {(0, 0), (1, 2), (2, 1), (2, 3), (4, 0)}:
                u, v = x + 45, y + h - 114
                flange(u, v, 224, 78, TITANIUM, depth - 6, 12)
                plate(u + 13, v + 13, 133, 51, 6, STEEL, depth - 11)
                for j in range(4):
                    plate(u + 22 + j * 31, v + 23, 14, 32, 3, GAP, 114)
                    plate(u + 25 + j * 31, v + 25, 6, 28, 2, SATIN, 171)
                for k in (19, 56):
                    pin(u + 201, v + k)
                plate(u + 158, v + 16, 16, 44, 3, CERAMIC, depth - 2)
            if w > 400:
                # Scarfed expansion joint with a ceramic thermal break. Vary
                # the length and placement along the axis of each stiffener.
                xj = x + (w - 160 if (row + col) % 2 else w // 2)
                yj = y + (41 if h > 200 else 26)
                length = h - (192 if h > 300 else 72)
                plate(xj, yj, 23, length, 8, STEEL, depth - 18)
                plate(xj + 3, yj + 3, 17, length - 6, 6, SATIN, depth + 2)
                plate(xj - 19, yj + 8, 13, length // 2, 4, CERAMIC, depth)
            # Broken oxide-red service marks. Leave the full-width stripes
            # to the individually modelled fleet liveries.
            if (row, col) in ((0, 2), (2, 0), (4, 1)):
                for start, length in ((35, 131), (177, 32)):
                    plate(x + start, y + 44, length, 24, 2, OXIDE, depth + 1)
                plate(x + 35, y + 75, 59, 6, 1, OXIDE, depth + 1)
            # Narrow scarf repairs use a separate patch of titanium and
            # tightly pitched fixings. Avoid the removable panel flanges.
            if (row, col) in {(0, 2), (2, 1), (2, 3), (4, 1)}:
                a, b = x + 55, y + h // 2
                plate(a, b, 178, 43, 9, TITANIUM, depth + 5)
                plate(a + 6, b + 7, 166, 29, 6, SATIN, depth + 8)
                for k in range(6):
                    pin(a + 19 + k * 28, b + 21)
            # Fasteners are paired at load-bearing ends, no all-over dot grid.
            for k in (x + 19, x + w - 20):
                for j in (y + 24, y + h - 25):
                    pin(k, j)
            if w > 490:
                for a in range(x + 115, x + w - 84, 132):
                    pin(a, y + h - 16)
                for a in (x + 28, x + w - 92):
                    plate(a, y + h - 13, 64, 9, 2, TITANIUM, 165)
            if (row, col) in ((0, 0), (0, 3), (1, 2), (2, 1), (2, 3), (4, 0), (4, 2)):
                service(x + 41, y + 48, min(w - 97, rng.choice((145, 187, 222))), SATIN)
            if (row, col) in ((0, 1), (1, 1), (2, 2), (3, 1), (4, 3)):
                vent(x + 36, y + 31, min(w - 72, 172), min(13, (h - 85) // 14))
            if (row + col) % 3 == 1 or h > 550:
                # Raised cable cover. Intermittent clips and a witness stripe.
                u = x + w - 61
                flange(u, y + 28, 43, h - 56, TITANIUM, 195, 7)
                for v in range(y + 46, y + h - 40, 83):
                    plate(u + 5, v, 33, 8, 2, STEEL, 207)
                plate(u + 10, y + h - 74, 23, 8, 0, BRONZE, 196)
            if w > 570 and h > 300:
                a, b = x + w - 270, y + h - 137
                plate(a, b, 188, 88, 11, CARBON, 132)
                plate(a + 4, b + 4, 180, 80, 9, STEEL, 155)
                plate(a + 13, b + 10, 101, 60, 4, GAP, 105)
                for j in range(6):
                    plate(a + 18 + j * 16, b + 11, 8, 58, 2, TITANIUM, 161)
                for j in range(3):
                    plate(
                        a + 126,
                        b + 15 + j * 18,
                        47,
                        12,
                        3,
                        (BRONZE, SATIN, CARBON)[j],
                        169,
                    )
            x += w
        assert x == size
        y += h
    assert y == size
    # Groups of shallow, nearly parallel scoring marks from service tools.
    # Keep fine scars separate from plate depth so they never pierce a seal.
    cuts = Image.new("L", (size, size))
    score = ImageDraw.Draw(cuts)
    for _ in range(330):
        x, y = rng.randrange(size), rng.randrange(size)
        if index.getpixel((x, y)) in (GAP, CARBON):
            continue
        slope = rng.uniform(-0.65, 0.65)
        for _ in range(rng.randint(1, 5)):
            a, b = x + rng.randrange(-8, 8), y + rng.randrange(-13, 13)
            length = int(4 + 61 * rng.random() ** 3)
            end = (a + int(slope * length), b + length)
            score.line(((a, b), end), rng.randint(85, 255), rng.choice((1, 1, 2)))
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
        orm = np.stack([ao, rough, metal], -1)
        for slot, pixels in (("base", color), ("orm", orm)):
            data = np.rint(np.clip(pixels, 0, 255)).astype("uint8")
            Image.fromarray(data).save(out / f"{name}_{slot}.png")
        Image.fromarray(normals(relief, 2.0)).save(out / f"{name}_normal.png")

    # The feed runs along V on drawn tubing. Interrupted long lines, wider
    # polished tracks and short transverse scuffs break up glancing highlights.
    grain = noise(421, 6)
    strips = noise(61, 3)
    stain = noise(6, 9) + .45 * noise(38, 27)
    polish = sat(.5 * noise(28, 5) + .25)
    scuff = sat(1.6 * noise(8, 287) + noise(13, 17) - 3.64)
    oxide = sat(.47 * stain + .22 * strips - .39)
    luma = 244 + 4 * grain + 3 * strips + 6 * polish + 7 * scuff
    color = np.stack([luma - v * oxide for v in (16, 23, 31)], -1)
    rough = 88 + 8 * grain + 6 * strips + 34 * oxide - 24 * polish - 21 * scuff
    relief = .043 * grain + .034 * strips + .086 * stain - .09 * scuff
    save("alloy", color, 255 - 14 * scuff, np.clip(rough, 46, 154),
         249 - 70 * oxide, relief)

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
    save("fibre", color, 243 + 12 * crown, rough, np.zeros_like(crown), relief)


def textures(g):
    """Bake the armour and shipboard hardware. Signage is built separately."""
    size = g.TILE
    index, height, cuts = swatch(size)
    rng = np.random.default_rng(83)

    def noise(w, h):
        return field(rng, size, w, h)

    palette = np.array(
        [(*bytes.fromhex(c), r, m) for c, r, m in FINISHES], dtype="uint8"
    )
    ids = np.asarray(index)
    depth = np.asarray(height, dtype="float32")

    def blur(source, radius):
        pad = int(radius * 3) + 1
        tile = Image.fromarray(np.pad(np.asarray(source), pad, mode="wrap"))
        blurred = tile.filter(ImageFilter.GaussianBlur(radius))
        return np.asarray(blurred, dtype="float32")[pad:-pad, pad:-pad]

    # Separate recessed lips, deep vents and broad pockets for ambient light.
    near = blur(height, 3)
    far = blur(height, 16)
    cavity = sat((near - depth) / 65) * 0.48 + sat((far - depth) / 74) * 0.36
    cavity += sat((176 - far) / 86) * 0.31
    lip = sat((depth - near) / 29 + (depth - far) / 71)
    metal = palette[ids, 4].astype("float32") / 255
    # Rolling direction follows each billet. Use band-limited streaks even at
    # full resolution, reserving single texels for isolated tooling scratches.
    brush = np.where(ids == SATIN, noise(16, 642), noise(562, 18))
    lines = noise(125, 16)
    cloud = noise(12, 7) * 0.77 + noise(37, 22) * 0.42
    mottling = noise(162, 119)
    score = np.asarray(cuts, dtype="float32") / 255
    chips = sat(2.2 * lip + 0.41 * mottling + 0.27 * brush - 1.31)
    exposed = sat(chips + score) * (ids != GAP)
    # Ash fans out behind hot exhaust slots. Use only the lowest slats as
    # emitters so access seams and bolt heads don't also trail black streaks.
    slot = Image.fromarray(np.where(depth == 75, 255, 0).astype("uint8"))
    ash = sum(
        np.roll(blur(slot, radius), shift, axis=0) * weight
        for radius, shift, weight in ((9, 10, 0.83), (21, 58, 0.53), (36, 134, 0.31))
    )
    heat = sat(ash / 115 * (1.05 + 0.32 * lines + 0.12 * brush))
    # Dust traps at exposed seam ends leave long narrow runnels. Roll the
    # periodic field along local V so each trace starts at an actual joint.
    drain = Image.fromarray(np.where((depth < 148) & (np.roll(depth,-1,axis=0) >= 182),
                                     255,0).astype("uint8"))
    wick = blur(drain, 2)
    streak = sum(np.roll(wick,d,axis=0) * max(0.,1.-d/118)
                 for d in range(3,118,4))
    runnel = sat(streak/91) * sat(.58 + .28*noise(321,7) + .11*brush)
    residue = sat(0.50 * cloud + 0.18 * lines + 0.13 * mottling - 0.48)
    # A narrow chalky tide mark along the boundary of evaporated deposits.
    chalk = sat(1 - np.abs(residue - 0.21) * 10)
    # A narrow heat tint surrounds brazed fasteners and exposed steel.
    # It follows changes of material, so the stain stays registered to the
    # fittings at every grain scale, even on the underside of a landing leg.
    fittings = Image.fromarray(np.isin(ids, [STEEL, SATIN, BRONZE]).astype("uint8") * 255)
    aureole = sat((blur(fittings, 12) - blur(fittings, 2)) / 101)
    oxide = aureole * (1 - exposed) * sat(.73 + .18 * mottling)
    # Joint compound and collected fines spread out from panel gaps, with
    # a fainter trail on the adjacent sheet. The same mask softens the
    # reflection only outside the burnished wear line around a fastener.
    gasket = Image.fromarray(np.where(depth < 152, 255, 0).astype("uint8"))
    bead = sat(blur(gasket, 6) / 64)
    halo = sat(blur(gasket, 27) / 43)
    seam = sat(.77 * bead + .53 * halo) * (1 - exposed)
    seam *= sat(.78 + .19 * cloud + .13 * lines + .10 * mottling)
    # Each pressed panel carries a slightly different mill finish. Sheet
    # stock runs crosswise under the joint covers and service hatches.
    mill = noise(4, 119)
    lot = np.where(ids <= ICE, (depth - 191) / 6, 0)
    grain = 6.8 * cloud + 2.9 * lines + (0.9 + 2.35 * metal) * brush + 2 * mill
    offset = grain + 9 * lip - 19 * cavity - 22 * residue + 6 * chalk
    offset += 8 * lot - 25 * seam - 42 * runnel
    rgb = np.empty((size, size, 3), dtype="uint8")
    for c, burn in enumerate((51, 69, 81)):
        base = palette[ids, c] + offset - heat * burn - oxide * (6, 13, 22)[c]
        alloy = palette[EDGE, c] - 43 * (1 - metal) + grain
        value = base + (alloy - base) * exposed
        # Keep a finite diffuse return under direct light in the darkest
        # gaps. The AO map carries the additional loss of indirect light.
        rgb[..., c] = np.clip(np.rint(value / 3) * 3, 24, 255)
    Image.fromarray(rgb).save(g.OUT / "panels.png")

    rough = palette[ids, 3] + 7 * cloud + 3 * lines + (1 + metal * 3) * brush
    # Polishing tracks are strongest across the brushed alloys. A cloudy
    # oxide boundary and isolated bead-blasted areas diffuse reflections.
    rough += 32 * residue + 42 * heat + 26 * cavity - 18 * lip
    rough += 20 * oxide + (4 + 3 * metal) * noise(31, 79) + 2 * mottling
    rough += 16 * runnel + 26 * seam - 10 * lot + 4 * mill
    rough += (palette[EDGE, 3] - rough) * exposed
    metal += (1 - metal) * exposed
    metal *= 1 - sat(0.54 * residue + 0.80 * heat + 0.17 * oxide + 0.32 * seam)
    rgb[..., 0] = np.rint(255 - 205 * sat(cavity))
    rgb[..., 1] = np.clip(np.rint(rough / 3) * 3, 46, 240)
    rgb[..., 2] = np.rint(255 * metal)
    Image.fromarray(rgb).save(g.OUT / "coating.png")

    # OpenGL tangent-space slope, including slight sheet bow, rolling grain
    # and the sharper scores. Keep all three channels on the unit hemisphere.
    surface = blur(height, 1.1) - 10 * score - 4 * chips
    # A broad fillet on the shallow joints softens the otherwise razor
    # sharp transition from one co-planar sheet to the next.
    surface += 0.23 * (near - far) + 0.81 * brush * metal
    # A slight broad crown near the bonded seam rolls the specular line
    # across the skin. Shorter brush marks remain distinct on close approach.
    surface += 5.7 * noise(27, 25) + 1.24 * lines + .76 * mill - 11 * halo
    Image.fromarray(normals(surface, 83.0)).save(g.OUT / "thermal.png")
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
