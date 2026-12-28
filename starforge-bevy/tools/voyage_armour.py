"""Swept shoulder armour and docking hardware of the Sol fleet.

The pressure shell stays below the removable covers. The outer edge is a
single chine from the windscreen to the motor bank. Nothing overhangs the
port observation cone below the height of its upper lintel.
"""
from math import cos, sin, tau


def sections(model, *, aft_bay=False):
    # z, inner edge, outside edge, y of root, ridge, side bevel and keel
    # One break in sweep at the cabin, one at maximum beam. The carrier and
    # survey ship terminate in a reinforced socket for the rack or mill.
    width = (0., .48, .87, .34)[model]
    stations = [
        (-15.295, 7.18,12.64, 3.81,4.29,3.54,2.72),
        (-11.620, 7.46,13.88, 4.47,5.44,3.97,2.69),
        ( -6.380, 7.83,16.18+width*.35, 5.39,6.34,4.42,2.86),
        (  1.720, 8.71,19.88+width, 5.82,7.09,4.97,3.36),
        (  5.620, 9.21,21.58+width*.9, 5.94,7.33,5.18,3.99),
        (  9.180, 9.71,23.17+width*.69, 5.61,7.36,5.11,4.03),
    ]
    if model in (1,3):
        return stations + [
            (10.360,10.18,23.64,5.35,6.64,4.97,3.76),
            (11.720,11.18,22.21,4.74,5.05,3.88,2.85),
            (14.360,11.94,20.19,3.62,4.08,2.31,1.46),
        ]
    # Keep the return clear of the hangar sign up to the rear jamb.
    lintel, heel = (2.87, 1.42) if aft_bay else (1.87, .83)
    aft = model == 0
    return stations + [
        (10.530,10.46,23.76, 5.53,7.27,5.07,3.76),
        (14.160,11.64,23.84 if aft else 23.33, 5.32,6.88,4.22,lintel),
        (17.730,12.38,23.82 if aft else 23.13, 5.47,6.62,3.78,heel),
        (22.610,12.94,23.78 if aft else 21.34, 5.61,6.49,3.26,-.16),
        (26.580,12.75,20.65 if aft else 18.58, 5.04,5.84,2.68,-.56),
        (29.490,12.18,18.26 if aft else 16.89, 4.06,4.93,2.16,-.46),
        (33.460,11.19,14.22, 2.57,3.17,1.82,-.43),
    ]


def _section(side, station):
    z, inner, outer, root, crest, edge, keel = station
    beam = outer-inner
    # The tip is a continuous armoured belt with a sloping steel return.
    return [(side*(inner+beam*u), y, z) for u,y in (
        (0., root), (.245, crest), (.533, crest-.104),
        (.834, crest*.49+edge*.51), (.973, edge), (1., edge-.21),
        (1., edge-.48), (.949, edge-.62), (.788, keel+.063),
        (.564, keel), (.023, min(root-.26,keel+.41)),
    )]


def _cheek(g, side, rows):
    rings = [_section(side,r) for r in rows]
    for j,(a,b) in enumerate(zip(rings,rings[1:])):
        centre = g.mean(a+b)
        for k in range(len(a)):
            h = (k+1)%len(a)
            panel = [a[k],a[h],b[h],b[k]]
            mid = g.mean(panel)
            n = g.unit(g.cross(g.sub(a[h],a[k]),g.sub(b[k],a[k])))
            if g.dot(n,g.sub(mid,centre)) < 0:
                n = g.flip(n)
            base = (g.skin,g.shade,g.GRAPHITE,g.skin,g.STEEL,g.DARK,
                    g.GRAPHITE,g.shade,g.skin,g.GRAPHITE,g.DARK)[k]
            g.face(g.HULL,base,panel,n)
            if k in (1,2):
                # Each thick tile has a visible stepped edge. An underlying
                # shell carries loads through the angled scarf joints.
                color = g.light if k==1 else g.skin
                if j in (7,8,9) and k==2:
                    color = '616467'
                elif j == 0 or j>=10:
                    color = g.skin if k==1 else g.shade
                elif j==4 and k==2:
                    color = g.shade
                elif j==5 and k==2:
                    color = g.accent
                inset = [g.mix(p,mid,.018) for p in panel]
                g.plate(g.HULL,color,inset,n,.213 if k==1 else .136,.063)
            if k==5:
                # Two small edge markers rather than lighting the contour.
                start,end = [g.along(g.mix(r[k],r[h],.5),n,.016) for r in (a,b)]
                if j in (2,4,9):
                    for u,v in ((.12,.24),(.31,.76)):
                        g.girder(g.LAMP,g.ICE if j!=9 else g.AMBER,
                                 g.mix(start,end,u),g.mix(start,end,v),.039,.078)
                else:
                    g.girder(g.METAL,'ab8655',start,end,.053,.058)
    for rib,normal in ((rings[0],g.NEG_Z),(rings[-1],g.Z)):
        centre = g.mean(rib)
        for p,q in zip(rib,rib[1:]+rib[:1]):
            g.face(g.HULL,g.shade,[centre,p,q],normal)


def shoulder(g,side):
    # Insurgent's starboard door is one bay aft of the other three ships.
    aft_bay = g.variant == 2 and side > 0
    rows = sections(g.variant, aft_bay=aft_bay)
    _cheek(g,side,rows)
    _deflector(g,side)
    if g.variant not in (0,2):
        return
    _thermal_cassette(g,side)
    if aft_bay:
        # The old engine fairing cut through the lower console bank.
        # Seat it on a folded plinth, sunk into the sill and both jambs.
        rear, lip, foot = [[(x, y, z) for z in (6.481, 16.359)] for x, y in (
            (15.287, -1.49), (15.583, -1.49), (15.583, -2.541))]
        g.face(g.METAL, g.DARK, [*rear, *reversed(lip)], g.Y)
        g.face(g.METAL, g.GRAPHITE, [*lip, *reversed(foot)], g.X)
    # Rake the lower rail aft of the door before dropping to the keel.
    # Keep the port observation cone and navigation light datum intact.
    front, heel, low = (13.40, 16.47, -.86) if aft_bay else (10.683, 13.72, -2.13)
    g.fairing(side,[
        (front,12.78,17.51, 2.88,4.89),
        (heel,12.95,21.68,low,4.91),
        (17.730,12.78,23.29 if g.variant==0 else 23.61,-4.07,4.32),
        (21.620,12.19,23.52 if g.variant==0 else 23.59,-4.62,4.48),
        (25.477 if g.variant==0 else 23.204,12.11,23.59,-3.83,3.47),
        (26.580,12.03,21.94 if g.variant==0 else 18.79,-3.76,3.29),
        (29.490,11.63,17.75 if g.variant==0 else 16.44,-3.32,2.31),
        (33.451,10.92,14.16,-2.52,1.33)],
        [g.shade,g.skin,g.shade,g.shade,g.GRAPHITE,g.shade,g.GRAPHITE])


def docking_ring(g):
    """Nested pressure plates, retractable dogs and six pairs of guide pins."""
    def axis(y):
        return 0., y, 4.561

    # The stepped seating faces separate the pressure lid from the structure
    # that reacts the clamp loads. All visible cylinders have a rolled lip.
    for material,tint,y,r1,r2,h in (
        (g.HULL, g.shade,     6.45, 3.81, 3.64, .469),
        (g.HULL, g.skin,      6.91, 3.64, 3.45, .233),
        (g.METAL,'787778',    7.14, 3.43, 3.38, .086),
        (g.CARBON,g.BLACK,    7.22, 3.31, 3.29, .091),
        (g.METAL,'91724b',    7.30, 2.55, 2.52, .117),
        (g.METAL,g.GRAPHITE,  7.41, 2.47, 2.36, .168),
        (g.METAL,g.STEEL,     7.57, 2.32, 2.27, .105),
        (g.CARBON,g.DARK,     7.67, 2.14, 2.12, .034),
        (g.HULL, g.skin,      7.70, 1.88, 1.82, .11),
    ):
        g.tube(material,tint,axis(y),axis(y+h),r1,r2,48)
    g.hatch(axis(7.804),1.082)
    for i in range(12):
        angle = tau*i/12
        along = (sin(angle), 0., cos(angle))
        across = g.cross(g.Y,along)
        frame = (across,g.Y,along)
        def pin(x,y,r):
            return g.along(g.along(axis(y),along,r),across,x)

        if i%2 == 0:
            g.box(g.METAL,g.STEEL,pin(0,7.376,2.955),(1.14,.224,.77),frame,.48,.058)
            g.box(g.HULL,g.skin,pin(0,7.535,2.89),(.78,.204,.814),frame,.38,.079)
            for d in (-1,1):
                a,b = [pin(d*.526,7.455,r) for r in (2.68,3.14)]
                g.tube(g.METAL,g.GRAPHITE,a,b,.111,count=8)
                g.tube(g.METAL,g.NICKEL,g.mix(a,b,.54),g.mix(a,b,.82),.118,count=8)
            g.box(g.HULL,g.accent,pin(0,7.644,3.03),(.557,.022,.119),frame)
        else:
            for d in (-1,1):
                g.tube(g.METAL,'9e7349',pin(d*.441,7.318,2.607),pin(d*.54,7.351,3.23),.076)
            g.box(g.METAL,g.shade,pin(0,7.364,2.91),(.621,.19,.62),frame,.6,.041)
            g.box(g.LAMP,g.ICE,pin(0,7.47,2.91),(.41,.018,.097),frame)
        g.tube(g.METAL,g.STEEL,pin(0,7.796,1.51),pin(0,7.855,1.51),.079,count=6)


def _deflector(g,s):
    """Armoured inlet above the hangar, with integral swept leading edges."""
    # The inner rim follows the longitudinal fold and flares out above
    # the cross beam. Terminate clear of the removable cargo hardware.
    sections = [
        # z, inside, outside, height at apex
        (-12.84, 6.88, 8.48,5.41),
        ( -9.51, 6.93,10.79,6.55),
        ( -4.25, 7.71,13.72,7.37),
        (  1.32, 8.89,16.01,7.97),
        (  3.72, 9.74,16.92,8.21),
        (  7.27,11.91,18.32,8.33),
        (  9.36,13.66,19.09,8.16),
        ( 12.17,15.31,19.52,7.71),
    ]
    if g.variant in (1,3):
        sections[-1] = (10.41,15.31,19.14,7.09)
    rings=[]
    for z,x,b,h in sections:
        crest = x+.35*(b-x)
        rings.append([(s*u,v,z) for u,v in (
            (x,h-1.82),(x,h-.76),(x+.18*(b-x),h-.13),
            (crest,h),(x+.63*(b-x),h-.077),
            (x+.93*(b-x),h-.631),(b,h-.849),(b,h-1.84),
        )])
    for j,(a,b) in enumerate(zip(rings,rings[1:])):
        for i,color in enumerate((g.GRAPHITE,'565e62',g.skin,g.light,
                                  '606869',g.skin,g.GRAPHITE,g.shade)):
            k = (i+1)%len(a)
            quad = [a[i],a[k],b[k],b[i]]
            mid = g.mean(quad)
            normal = g.unit(g.cross(g.sub(a[k],a[i]),g.sub(b[i],a[i])))
            if g.dot(normal,g.sub(mid,g.mean(a+b))) < 0:
                normal = g.flip(normal)
            if i in (3,4):
                g.face(g.HULL,g.GRAPHITE,quad,normal)
                tint = g.shade if i==4 and j==2 else color
                if i==3 and j in (5,6):
                    tint = g.shade if j==6 else '97938b'
                if j==4 and i==3:
                    tint = g.accent
                g.plate(g.HULL,tint,[g.mix(p,mid,.019) for p in quad],normal,.116,.054)
            else:
                g.face(g.HULL,color,quad,normal)
        # Thin bronzed wear strip on the outer bevel.
        p,q = [g.mix(r[5],r[6],.36) for r in (a,b)]
        g.girder(g.METAL,'be9759',p,q,.067,.079)
    g.face(g.HULL,g.shade,rings[0],g.NEG_Z)
    g.face(g.METAL,g.DARK,rings[-1],g.Z)
    # Angled relief louvers on the planar rear of the return.
    z,x0,x1,y = sections[-1]
    for k in range(4):
        p,q = [(s*(x0+f*(x1-x0)),y-.475-k*.211,z+.017)
               for f in (.17,.791)]
        g.girder(g.METAL,'a19d91',p,q,.167,.091)
    g.girder(g.LAMP,g.ICE,(s*(x0+.87),y-.25,z+.014),
             (s*(x0+2.34),y-.25,z+.014),.057,.055)
    # A short set of canted vanes covers the intake instead of cutting
    # a continuous opening along the fold.
    a,b = rings[2],rings[3]
    def loc(u,v):
        return g.mix(g.mix(a[4],a[5],u),g.mix(b[4],b[5],u),v)
    for j in range(8):
        f = .096+j*.099
        p = g.along(loc(.143,f),g.Y,.173)
        q = g.along(loc(.869,f+.072),g.Y,.173)
        g.girder(g.METAL,'868982' if j!=6 else 'ac7142',p,q,.164,.182)


def _thermal_cassette(g, s):
    """Pair of exposed radial heat exchangers following the aft bevel."""
    centre = (s*18.56,6.44,17.81) if g.variant==0 else (s*18.08,6.44,17.59)
    n = g.unit((s*.29,1.,.055 if g.variant==0 else .126))
    across = g.unit(g.cross(n,g.Z))
    aft = g.cross(across,n)
    axes = (across,n,aft)
    def at(x,y,z):
        return g.along(g.along(g.along(centre,across,x*s),n,y),aft,z)
    # Compound bevel backed into the shoulder casting. The two housings
    # share a single removable gasket and have independent heat shields.
    g.box(g.HULL,g.shade,at(0,-.438,0),(4.88,1.36,8.14),axes,.673,.232)
    g.box(g.HULL,'a79f92',at(0,.277,0),(4.49,.198,7.83),axes,.64,.088)
    g.box(g.CARBON,g.DARK,at(0,.371,0),(4.04,.127,7.54),axes,.552,.052)
    for j in (-1,1):
        z = 1.81*j
        g.tube(g.METAL,'777a7a',at(0,.401,z),at(0,.659,z),1.72,1.61,count=28)
        g.tube(g.CARBON,g.BLACK,at(0,.656,z),at(0,.684,z),1.442,count=28)
        # The vanes are angled in section. Leave narrow black slots between
        # blades so the fan reads through the three structural spokes.
        def rotor(a,r,h):
            return at(r*cos(a),h,z+r*sin(a))
        for k in range(19):
            angle = k*tau/19
            g.face(g.METAL,'7c8284',[
                rotor(angle,.411,.691),rotor(angle+.157,.411,.773),
                rotor(angle+.512,1.325,.771),rotor(angle+.327,1.325,.691)],n)
        for k in range(3):
            angle = k*tau/3+.34
            g.girder(g.METAL,'a2a39d',rotor(angle,.39,.817),rotor(angle,1.506,.817),.122,.125)
            g.tube(g.METAL,g.STEEL,rotor(angle+.34,1.511,.633),
                   rotor(angle+.34,1.511,.699),.064,count=6)
        g.tube(g.HULL,g.shade,at(0,.666,z),at(0,.924,z),.499,.413,count=12)
        g.tube(g.METAL,'b59767',at(0,.916,z),at(0,.943,z),.289,count=12)
    for i in (-1,1):
        g.box(g.HULL,g.skin,at(i*2.01,.536,0),(.269,.331,4.97),axes,.47,.056)
        for j in (-1,1):
            g.box(g.HULL,g.accent,at(i*2.01,.711,j*1.86),(.19,.031,.45),axes,.42)
