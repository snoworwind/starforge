"""Mission hardware carried on the aft shoulder spars of the Sol fleet.

X is positive outboard before mirroring. Main load paths and flight surfaces
belong to the distant hull. Liners, bearings and actuators use the existing
close-range metal and carbon batches.
"""
from itertools import pairwise

TITANIUM = "88959d"
BRONZE = "bb895b"
SLATE = "505b63"


def _scarf(g, points, n, tint, lift=.092):
    """Fold the cover and its backing along the same short diagonal."""
    # The lip is not planar where the ribs change rake. A quad's single
    # normal makes one half reflect light from the other side of the fold.
    # Use two independent facets and a common texture projection instead.
    a, b, c, d = points
    ac, bd = g.sub(c, a), g.sub(d, b)
    if g.dot(ac, ac) > g.dot(bd, bd):
        points = [b, c, d, a]
    axis = g.unit(g.cross(ac, bd))
    if g.dot(axis, n) < 0:
        axis = g.flip(axis)
    drop = max(range(3), key=lambda j: abs(axis[j]))
    u, v = (j for j in range(3) if j != drop)
    span = g.FINISH_SPAN.get(g.HULL, 18.5)

    def sheet(ring, colour):
        for tri in (ring[:3], [ring[0], ring[2], ring[3]]):
            uv = [(p[u]/span, p[v]/span) for p in tri]
            g.face(g.HULL, colour, tri, axis, uv)

    sheet(points, g.GRAPHITE)
    centre = g.mean(points)
    bevel = .47*lift
    inset = [g.mix(p, centre, .029) for p in points]
    foot = [g.along(p, axis, -.067) for p in inset]
    rim = [g.along(p, axis, lift-bevel) for p in inset]
    # Uniform shrink leaves opposite edges of every chamfer parallel.
    top = [g.along(g.mix(p, centre, .048), axis, lift) for p in inset]
    hull = g.batches[g.HULL]
    for i in range(4):
        j = (i+1) % 4
        out = g.unit(g.sub(g.mix(inset[i], inset[j], .5), centre))
        g.face(g.HULL, tint, [foot[i], foot[j], rim[j], rim[i]], out)
        start = len(hull.faces)
        g.face(g.HULL, tint, [rim[i], rim[j], top[j], top[i]], g.add(out, axis))
        hull.cut_edges.update(hull.faces[start:])
    sheet(top, tint)


def _blade(g, s):
    """Folding outboard radiators. The wide courier has a long raked blade.
    The booster mounts its shorter, deep panels on a steep central spar.
    """
    # Front-to-back ribs give the root and the outer return independently,
    # allowing a real open slot between the chine and the trailing tip.
    # z, root x/y, tip x/y, half thickness of the root
    fast = g.variant == 0
    stations = (
        ((13.74, 20.38, 4.02, 21.01, 5.28, .501),
         (16.73, 20.81, 3.94, 21.74, 5.93, .628),
         (20.18, 20.94, 3.68, 22.23, 6.92, .726),
         (23.34, 20.07, 3.42, 22.72, 7.63, .718),
         (25.59, 19.12, 3.02, 23.09, 8.09, .626),
         (28.39, 18.17, 3.47, 23.46, 8.35, .588),
         (30.72, 19.84, 5.12, 23.69, 8.42, .454),
         (33.09, 22.63, 7.44, 23.73, 8.37, .285),
         (33.45, 23.06, 7.89, 23.65, 8.31, .192)) if fast else
        ((12.74, 20.16, 4.43, 20.53, 5.72, .544),
         (15.93, 20.23, 3.65, 20.91, 6.78, .617),
         (18.78, 20.31, 3.17, 21.33, 7.89, .756),
         (21.61, 19.89, 2.84, 21.99, 9.66, .802),
         (23.76, 19.03, 2.52, 22.45, 10.91, .767),
         (26.48, 18.02, 2.03, 22.76, 11.49, .694),
         (28.93, 16.69, 1.89, 22.85, 11.43, .598),
         (29.81, 16.45, 2.53, 22.12, 10.04, .483),
         (30.47, 16.14, 3.14, 18.01, 5.36, .366))
    )

    def section(z, x, y, u, v, w):
        edge = g.unit((s*(v-y), x-u, 0.))
        def point(t, offset):
            return g.along((s*(x+(u-x)*t), y+(v-y)*t, z), edge, offset*w)
        return [[point(t, d*offset) for t, offset in (
            (0., .87), (.102, 1.), (.25, .95), (.814, .58),
            (.938, .493), (1., .273))] for d in (-1, 1)]

    ribs = [section(*row) for row in stations]
    for j, (a, b) in enumerate(pairwise(ribs)):
        for k, d in enumerate((-1, 1)):
            for i in range(5):
                quad = [a[k][i], a[k][i+1], b[k][i+1], b[k][i]]
                # Face out of the blade on each side of the centre plane.
                normal = g.unit(g.mul(g.cross(g.sub(quad[1], quad[0]),
                                              g.sub(quad[3], quad[0])), d*s))
                if i != 2:
                    tint = (g.GRAPHITE, g.shade, None, g.light, g.skin)[i]
                    if j == 3 and i in (3, 4):
                        tint = g.accent
                    g.face(g.HULL, tint, quad, normal)
                elif j in (3, 4, 5):
                    # Both end caps and the overhanging spar shelter the
                    # deep radiator core from impacts at a shallow angle.
                    def at(f, t, gap):
                        base = g.mix(g.mix(quad[0], quad[1], f),
                                     g.mix(quad[3], quad[2], f), t)
                        return g.along(base, normal, gap)
                    # Folded Z-section fins, tied together at the edges by
                    # two headers and an intermediate structural rib.
                    for turn in range(5):
                        # Subdivide the backing at every fold so a twisted
                        # quadrilateral cannot show through a raised fin.
                        backing = [at(u, (turn+v)/5, 0.) for u,v in
                                   ((0.,0.), (1.,0.), (1.,1.), (0.,1.))]
                        g.face(g.HULL, g.DARK, backing, normal)
                        t = .064+turn*.183
                        folds = [[at(f,t+.051*f+dt,h) for f in (0., 1.)]
                                 for dt,h in ((0., .008), (.062, .149), (.114, .139))]
                        for (lo,hi), tone in zip(pairwise(folds), (SLATE, TITANIUM)):
                            g.face(g.METAL, tone, [*lo, *reversed(hi)], normal)
                    for f in (.015, .985):
                        g.girder(g.METAL, BRONZE if f<.5 else g.STEEL,
                                 at(f, 0., .059), at(f, 1., .059), .143, .129)
                    g.girder(g.HULL, g.accent if j == 4 else g.skin,
                             at(0.,0.,.062), at(1.,0.,.062), .178, .167)
                else:
                    _scarf(g, quad, normal, g.light if j in (1, 6) else g.skin)
        for idx in (0, -1):
            mid = 0 if idx else -1
            rim = [a[0][idx], a[1][idx], b[1][idx], b[0][idx]]
            normal = g.sub(g.mean(rim), g.mix(a[0][mid], b[1][mid], .5))
            g.face(g.HULL, g.GRAPHITE if idx==0 else g.light, rim, normal)
        # A narrow sight light along the trailing break helps to identify
        # bank in eclipse. It has an opaque carrier at all viewing ranges.
        if j in (5, 6):
            p,q = [g.mix(r[0][-1], r[1][-1], .5) for r in (a,b)]
            g.girder(g.HULL, g.shade, p, q, .218, .203)
            g.girder(g.LAMP, g.ICE if j==5 else g.AMBER,
                     g.mix(p,q,.183), g.mix(p,q,.588), .247, .228)
    for rib, n in ((ribs[0],g.NEG_Z), (ribs[-1],g.Z)):
        for a,b in pairwise(zip(*rib)):
            g.face(g.HULL, g.shade, [*a,*reversed(b)], n)


def _spar(g, s):
    """Sleeved axle, actuator and aft-facing shutter below the wing fold."""
    fast = g.variant == 0
    # Locate the end joint on the actual swept bevel. The pneumatic ram
    # returns to the main shoulder under the folded, load-bearing knuckle.
    if fast:
        p = (s*18.39, 2.86, 29.37)
        outward = g.unit((s*.79, .067, .84))
        tip = (s*21.36, 5.839, 30.63)
        anchor = (s*15.37, 2.91, 31.24)
    else:
        p = (s*16.799, 2.58, 30.423)
        outward = g.unit((s*.89, .087, .675))
        tip = (s*18.62, 5.511, 30.18)
        anchor = (s*14.82, 2.68, 31.42)
    tangent = g.unit(g.cross(g.Y, outward))
    up = g.cross(outward, tangent)
    axes = tangent, outward, up
    # Large, inset bearing retained by a two-sided cast fork.
    g.box(g.HULL, g.shade, g.along(p,g.Y,-.421), (2.76, 1.267, 2.745),
          axes, .653, .173)
    for start, end, r, r1, material, tone in (
            (.474, .772, .991, .914, g.HULL, g.skin),
            (.756, .868, .754, .716, g.METAL, TITANIUM),
            (.863, .907, .618, .584, g.CARBON, g.BLACK),
            (.893, .973, .493, .416, g.METAL, BRONZE),
            (.959, 1.02, .338, .302, g.METAL, SLATE)):
        g.tube(material, tone, g.along(p, outward, start), g.along(p, outward, end),
               r, r1, count=16, seated=True)
    a = g.along(p, outward, .25)
    b = g.along(tip, outward, .077)
    g.girder(g.HULL, g.skin, a, b, .601, .581)
    for offset in (-.198, .198):
        r,t = [g.add(g.along(q, outward, .31), g.mul(tangent, offset)) for q in (a,b)]
        g.girder(g.METAL, TITANIUM, g.mix(r,t,.21), t, .149, .104)
    g.box(g.HULL, g.shade, b, (.746, .862, .891), axes, .43, .095)
    g.tube(g.METAL, TITANIUM, b, g.along(b,outward,.501), .23, count=10, seated=True)
    g.girder(g.HULL, g.GRAPHITE, anchor, a, .94, .842)
    start, end = [g.along(q,g.Z,.38) for q in (anchor,a)]
    g.tube(g.METAL, TITANIUM, start, end, .169, count=10, cap=False)
    g.tube(g.METAL, g.shade, start, g.mix(start,end,.571), .287, count=10)
    for f in (.146, .487):
        g.tube(g.METAL, BRONZE, g.mix(start,end,f), g.mix(start,end,f+.064), .32, count=10)
    # A continuous sloping duct fills the previously blank rear bevel.
    # Heat shutters are recessed within separate upper and lower rails.
    root = (s*14.38, .146, 33.27)
    end = (s*22.865, -.121, 26.15) if fast else (s*19.133, -.114, 26.79)
    axis = g.unit(g.sub(end, root))
    n = g.unit(g.mul(g.cross(axis,g.Y),s))
    up = g.mul(g.cross(n,axis),s)
    def at(t,h,d=0.):
        return g.along(g.along(g.mix(root,end,t),up,h),n,d)
    panel = [at(t,h,-.828) for t,h in (
        (0.,-.862), (.124,-1.472), (.738,-1.629), (1.,-.684),
        (1.,.61), (.871,.919), (.068,.96), (0.,.543))]
    g.plate(g.HULL, g.shade, panel, n, .919, .188)
    recess = [at(t,h,.082) for t,h in (
        (.042,-.741), (.143,-1.213), (.72,-1.354), (.933,-.583),
        (.933,.431), (.849,.668), (.103,.703), (.042,.384))]
    g.plate(g.CARBON, g.BLACK, recess, n, .138, .074)
    # Split the bank at the wing bearing and tilt blades towards it.
    for i in range(11):
        t = .119+i*.069
        h = -1.107+max(0,i-8)*.131
        tilt = .019 if i>=5 else -.021
        a,b = at(t, h, .216), at(t+tilt, .552, .216)
        u,v = at(t+.043,h+.081,.371), at(t+tilt+.043,.548,.371)
        g.face(g.METAL, SLATE, [a,b,v,u], n)
        d = g.mul(axis, .099)
        g.face(g.METAL, TITANIUM, [u,v,g.add(v,d),g.add(u,d)], n)
    for h in (.728, -1.23):
        g.girder(g.HULL, g.skin if h>0 else g.shade, at(.084,h,.146),
                 at(.762 if h<0 else .868,h,.146), .395,.232)
    g.girder(g.HULL, g.skin, at(.81,-1.176,.239), at(.955,.363,.239), .534,.377)
    g.girder(g.LAMP, g.AMBER, at(.832,-.675,.44), at(.89,-.076,.44), .061,.141)


def _gantry(g, s):
    """Travelling lift on the freighter's upper container rails."""
    def at(x,y,z):
        return s*x,y,z
    for x in (12.744,22.738):
        # Reinforced longitudinal tracks pinned to the four pairs of ISO
        # corner locks. Keep the centre of every container lid accessible.
        g.hull(g.HULL, [g.shade, g.skin, g.skin, g.shade], [
            (10.54, s*x, .191, 5.23, 5.743), (11.41, s*x, .392, 5.17, 6.331),
            (16.92, s*x, .391, 5.44, 6.331), (22.57, s*x, .391, 5.39, 6.331),
            (23.71, s*x, .348, 5.16, 5.791)], .26)
        g.girder(g.METAL, g.GRAPHITE, at(x,6.338,11.47), at(x,6.338,22.66), .52,.107)
        g.girder(g.METAL, TITANIUM, at(x,6.421,11.53), at(x,6.421,22.56), .223,.123)
        for z in (11.7,16.89,22.48):
            g.box(g.HULL, g.shade, at(x,5.873,z), (1.038, .907, .752), cut=.48, bevel=.078, covered=True)
            g.box(g.HULL, g.accent, at(x,6.361,z), (.986, .177, .684), cut=.48)
        # The aft legs seat on the motor flange, forward of the hot zone.
        fore = at(x,5.84,22.329)
        foot = at(14.186 if x<17 else 20.17,2.319,27.774)
        g.girder(g.HULL, g.skin, fore, foot, .878, .891)
        g.girder(g.METAL, SLATE, g.along(fore,g.Y,.526), g.along(foot,g.Y,.529), .546, .224)
        g.girder(g.HULL, g.accent, g.mix(fore,foot,.41),g.mix(fore,foot,.542),.922,.949)
        if x>17:
            g.hull(g.HULL, [g.shade,g.skin,g.GRAPHITE], [
                (23.41, s*21.962, .84, -3.657, 4.384), (24.74, s*21.449, 1.303, -3.217, 4.678),
                (27.78, s*20.131, 1.181, -2.019, 2.898), (29.18, s*19.831, .677, -1.481, 1.61)], .46)
            start, end = at(22.976,4.393,23.973), at(20.991,-1.79,28.31)
            g.girder(g.HULL, g.shade, start, end, .898, .821)
            g.tube(g.METAL, TITANIUM, g.along(start,g.Z,.409),g.along(end,g.Z,.409),.233,count=10)
            for t in (.13,.79):
                g.girder(g.HULL, g.skin, g.mix(start,end,t),g.mix(start,end,t+.106),1.043,1.331)
    # Offset the cranes by one container pitch. The trolley on the
    # port rail is stowed inboard, the other over an external stack.
    z,carriage = (13.903,15.126) if s<0 else (20.54,20.406)
    for x in (12.744,22.738):
        g.box(g.HULL, g.shade, at(x,6.572,z), (1.176,.82,2.935), cut=.524, bevel=.093)
        g.box(g.HULL, g.light, at(x,6.941,z), (1.025,.864,2.264), cut=.436, bevel=.123)
        if x > 17:
            for dz in (-.693,.693):
                p = at(x+.449,6.578,z+dz)
                n = g.mul(g.X,s)
                g.tube(g.METAL,g.GRAPHITE,p,g.along(p,n,.317),.404,count=12, seated=True)
                g.tube(g.METAL,BRONZE,p,g.along(p,n,.359),.216,count=8, seated=True)
        for k in (-1, 1):
            a,b = at(x,6.931,z+k*.697), at(14.337 if x<17 else 21.125,8.16,z+k*.697)
            g.girder(g.HULL,g.skin,a,b,.577,.662)
    for k in (-1,1):
        a,b = at(14.19,8.13,z+k*.697),at(21.269,8.13,z+k*.697)
        g.girder(g.HULL, g.shade, a, b, .364,.674)
        for h,tint in ((.316,g.light),(-.316,TITANIUM)):
            g.girder(g.HULL, tint, g.along(g.mix(a,b,.016),g.Y,h),
                     g.along(g.mix(a,b,.984),g.Y,h), .501,.164)
        # A folded scissor arm sits in the web of the I-beam.
        for j in range(5):
            a0,b0 = g.mix(a,b,j*.2),g.mix(a,b,(j+1)*.2)
            g.girder(g.METAL, BRONZE, g.add(a0,(0.,-.198,.221*k)),
                     g.add(b0,(0.,.198,.221*k)), .093, .09)
    g.box(g.HULL, g.accent, at(carriage,8.284,z), (1.871, 1.233, 2.447), cut=.354,bevel=.146)
    g.box(g.HULL,g.shade,at(carriage,8.9,z),(1.346,.209,1.956),cut=.476,bevel=.046)
    g.sticker(at(carriage,9.009,z),g.X,g.Z,1.062,.481,13,g.Y)
    p = at(carriage,7.26,z)
    g.tube(g.METAL,TITANIUM,g.along(p,g.X,-.761),g.along(p,g.X,.761),.473,count=12)
    for k in (-1,1):
        a = g.along(p,g.X,k*.62)
        g.tube(g.METAL,g.GRAPHITE,a,g.along(a,g.X,k*.123),.537,count=12)
        g.girder(g.METAL,g.DARK,g.along(a,g.Y,-.376),g.along(a,g.Y,-1.089),.111)
    g.box(g.HULL,g.skin,g.along(p,g.Y,-1.183),(2.175,.393,.827),cut=.317,bevel=.083)
    # Fixed lifting points and paired amber work lights on the outer bogie.
    for dz in (-.896,.896):
        p = at(22.746,7.323,z+dz)
        g.tube(g.METAL,g.GRAPHITE,p,g.along(p,g.Y,.195),.22,count=10, seated=True)
        g.tube(g.LAMP,g.AMBER,g.along(p,g.Y,.189),g.along(p,g.Y,.267),.156,count=10, seated=True)

    # The additional carrier drive uses the outboard track as its coolant
    # feed. Its external conduits terminate inside the aft refractory collar.
    front = at(16.603,5.261,24.51)
    rear = at(16.603,3.617,31.51)
    aft = g.unit(g.sub(rear,front))
    up = g.cross(aft,g.X)
    for p in (front, rear):
        g.box(g.HULL,g.shade,p,(2.082,.93,.849),(g.X,up,aft),.531,.122)
        g.box(g.HULL,g.skin,g.along(p,up,.376),(1.837,.379,.641),(g.X,up,aft),.416,.081)
    for dx in (-.348,.348):
        a,b = [g.add(g.along(q,up,.142),(dx,0.,0.)) for q in (front,rear)]
        g.tube(g.METAL, TITANIUM if dx*s>0 else BRONZE, a,b,.224,count=10,cap=False)
        for f in (.131,.709):
            g.tube(g.METAL,SLATE,g.mix(a,b,f),g.mix(a,b,f+.059),.283,count=10)
    # A removable shroud spans the hottest section of the return run.
    p = g.along(g.mix(front,rear,.473),up,.189)
    g.box(g.HULL,g.accent,p,(1.608,.594,2.09),(g.X,up,aft),.467,.123)
    g.box(g.METAL,SLATE,g.along(p,up,.292),(1.253,.097,1.767),(g.X,up,aft),.548)
    for f in (-.33,0.,.33):
        q = g.along(g.along(p,up,.368),aft,f)
        g.girder(g.METAL,TITANIUM,g.along(q,g.X,-.475),g.along(q,g.X,.475),.14,.074)
    # Lateral clevis at the heel of the outboard leg.
    out = g.mul(g.X,s)
    for p in (at(21.013,-1.554,28.211),at(22.813,4.299,24.021)):
        g.box(g.HULL,g.shade,p,(1.568,1.505,1.399),(g.Z,out,g.Y),cut=.479,bevel=.139)
        for h,w,tint in ((.842,.53,TITANIUM),(.944,.427,SLATE),(.99,.258,BRONZE)):
            g.tube(g.METAL,tint,g.along(p,out,h-.145),g.along(p,out,h),w,count=12,seated=True)


def _separator(g, s):
    """Ore sorter with an open catch ring and independent ejection gates."""
    for row, x in enumerate((14.925, 19.959)):
        def at(r, angle, z):
            return s*(x+r*g.cos(angle)), 3.142+r*g.sin(angle), z
        # Axial relief on the guard funnels fine debris into a labyrinth
        # seal. Retain the original cap, spider and tool access through it.
        contours = (
            (24.72, 2.107), (25.48, 2.27), (25.66, 2.31),
            (26.54, 2.188), (26.79, 2.014), (26.85, 1.877),
            (26.85, 1.389), (26.71, 1.283), (26.18, 1.184))
        for (a,b), material, color in zip(pairwise(contours),
                (g.HULL, g.METAL, g.HULL, g.HULL, g.METAL, g.HULL, g.METAL, g.CARBON),
                (g.shade, TITANIUM, g.skin, g.light, BRONZE, g.GRAPHITE, SLATE, g.BLACK)):
            for i in range(24):
                t = g.tau/24
                left,right = t*i,t*(i+1)
                quad = [at(r,angle,z) for (z,r),angle in (
                    (a, left), (a, right), (b, right), (b, left))]
                mid = .5*(left+right)
                normal = (s*g.cos(mid)*(b[0]-a[0]), g.sin(mid)*(b[0]-a[0]), a[1]-b[1])
                g.face(material, color, quad, normal)
        # Individually releasable curved leaves. End stops engage a common
        # feed ring. The aperture stays wide enough to service the axle.
        for j in range(8):
            angle = (j+.5)*g.tau/8
            inner,outer = angle-.347, angle+.347
            cap = [at(r,t,26.83) for t,r in (
                (inner,1.53), (inner,1.794), (angle,1.849), (outer,1.794),
                (outer,1.53), (angle,1.49))]
            # Split at the radial crease to preserve the concave return.
            for indices in ((0,1,2,5),(5,2,3,4)):
                cover = [cap[index] for index in indices]
                g.plate(g.METAL, BRONZE if j in (2,6) else TITANIUM, cover, g.Z, .11, .038)
            for k in (-1,1):
                p = at(1.672,angle+k*.195,26.942)
                q = at(1.672,angle+k*.076,26.942)
                g.girder(g.CARBON, g.DARK, p, q, .078, .079)
        # Semi-circular upper guard runs clear of the clamped vent hoses.
        # A broad painted lifting band breaks at the carrier between units.
        for i in range(7):
            a,b = (i+.5)*g.pi/8, (i+1.5)*g.pi/8
            lower = [at(2.316,t,18.83) for t in (a,b)]
            upper = [at(2.326,t,24.97) for t in (a,b)]
            n = (s*g.cos((a+b)*.5),g.sin((a+b)*.5),0.)
            if i not in (2,3,4):
                sheet = [*lower,*reversed(upper)]
                centre = g.mean(sheet)
                g.face(g.HULL, g.GRAPHITE, sheet, n)
                g.plate(g.HULL, g.accent if i==0 else g.skin,
                        [g.mix(p,centre,.039) for p in sheet], n, .119,.058)
            for z,radius in ((18.83,2.316),(24.97,2.326)):
                if z>20 and i not in (2,3,4):
                    continue
                lips = [[at(radius+dr,t,z+dz) for t in (a,b)] for dr,dz in
                        ((-.144,-.112),(.123,-.112),(.123,.112),(-.144,.112))]
                for (lo,hi),normal in zip(pairwise(lips),(g.NEG_Z,n,g.Z)):
                    g.face(g.HULL,g.shade,[*lo,*reversed(hi)],normal)
        # A slung chute between the guard and mill. The outer returns
        # retain coarser ore. Each belt drops into one of two discharge ports.
        base = s*(15.236 if row==0 else 18.749)
        z = 31.698 if row==0 else 30.924
        g.hull(g.HULL, [g.shade,g.skin,g.shade,g.GRAPHITE], [
            (24.47,s*x,2.033,-2.554,1.435),(26.733,s*x,1.938,-2.728,1.074),
            (28.91,base,1.772,-2.773,.857),(z-.349,base,1.502,-2.414,.347),
            (z,base,1.31,-2.173,.174)],.454)
        axes = g.X,g.Z,g.Y
        p = (base,-1.,z)
        g.box(g.HULL,g.shade,p,(2.628,.317,2.157),axes,.517,.141)
        g.box(g.CARBON,g.BLACK,g.along(p,g.Z,.157),(2.186,.112,1.822),axes,.482)
        for k in (-1,1):
            q = (base,-1.+k*.397,z+.218)
            g.box(g.METAL,SLATE,q,(1.928,.162,.702),axes,.46,.042)
            g.girder(g.METAL,BRONZE, g.add(q,(-.744,-k*.216,.099)),
                     g.add(q,(.744,-k*.216,.099)),.074,.121)
        g.sticker((base,-.526,z+.309),g.X,g.NEG_Y,1.183,.416,13,g.Z)
        # Cant the feed ramps up towards the bottom of the pressure cap.
        for k in (-1,1):
            a,b = (s*x+k*.98,1.453,26.833),(base+k*.763,.216,z-.324)
            g.girder(g.HULL,g.shade,a,b,.416,.557)
            g.girder(g.METAL,TITANIUM,g.along(a,g.Y,.286),g.along(b,g.Y,.286),.139,.133)
        for j in range(6):
            t = .179+j*.136
            h = 1.42*(1-t)+.331*t
            a = g.mix((s*x-.747,h,26.841),(base-.695,h,z-.324),t)
            g.girder(g.METAL,BRONZE if j==1 else TITANIUM,a,g.along(a,g.X,1.383),.296,.163)

    # The upper manifold joins both canisters at a three-way separator
    # between the long return hoses and the pressure gate.
    g.hull(g.HULL,[g.shade,g.skin,g.accent,g.skin,g.shade],[
        (13.298,s*17.441,.454,4.698,5.71),
        (15.561,s*17.441,.978,4.683,6.711),
        (18.624,s*17.441,1.114,4.772,7.173),
        (19.567,s*17.441,1.139,4.861,7.194),
        (24.796,s*17.441,1.097,4.428,6.962),
        (26.814,s*17.441,.677,3.562,5.23)],.468)
    for k in (-1,1):
        a,b = (s*17.441+k*.439,7.21,19.781),(s*17.441+k*.439,6.97,24.447)
        g.tube(g.METAL,TITANIUM,a,b,.14,count=8)
        for t in (.088,.643,.873):
            g.tube(g.METAL,g.shade,g.mix(a,b,t),g.mix(a,b,t+.067),.197,count=8)
        p = (s*17.441+k*.417,4.719,26.761)
        g.tube(g.METAL,g.GRAPHITE,p,g.along(p,g.Z,.204),.268,count=12, seated=True)
        g.tube(g.LAMP,g.AMBER,g.along(p,g.Z,.199),g.along(p,g.Z,.243),.137,count=8, seated=True)

    # A tapered backplate seats the cooling intake into the side of the
    # pressure vessel even where the lower bevel rolls away beneath it.
    side = g.mul(g.X,s)
    def wall(y,z,d=0.):
        return s*(22.813+d), y, z
    pad = [wall(y,z,-2.302) for z,y in (
        (13.612,-1.554),(14.511,-2.883),(21.824,-2.883),(23.196,-1.828),
        (23.196,-.217),(21.619,.721),(14.227,.721),(13.612,-.14))]
    g.plate(g.HULL,g.shade,pad,side,2.302,.236)
    for start,end in ((14.29,18.298),(18.579,22.589)):
        rim = [wall(y,z,-.092) for z,y in (
            (start,-1.883),(start+.483,-2.414),(end-.483,-2.414),(end,-1.883),
            (end,-.772),(end-.529,-.283),(start+.529,-.283),(start,-.772))]
        g.plate(g.CARBON,g.BLACK,rim,side,.188,.079)
        for k in range(7):
            a,b = start+.357+.459*k, start+.357+.459*k+.231
            panel = [wall(y,z,d) for z,y,d in (
                (a,-2.117,.092),(a,-.583,.092),(b,-.583,.317),(b,-2.117,.317))]
            g.face(g.METAL, SLATE, panel, side)
            # Return to the seal so the fins cast shadows when seen
            # from aft as well as from the forward cargo approach.
            edge0 = wall(-.583,b+.091,.092)
            edge1 = wall(-2.117,b+.091,.092)
            g.face(g.METAL, g.GRAPHITE, [panel[2],edge0,edge1,panel[3]],side)
            g.girder(g.METAL,TITANIUM,panel[2], panel[3], .084, .107)
        g.girder(g.HULL,g.skin,wall(-2.426,start+.449,.079), wall(-2.426,end-.449,.079),.233,.241)
    g.box(g.HULL,g.accent,wall(-1.201,18.448,.126),(.422,.424,2.637),
          (g.Z,side,g.Y),cut=.613,bevel=.097)
    # Raised inspection hatch on the common feed trunk. The slot beneath
    # it exposes the two flared collector pipes that drive the separator.
    p = (s*17.441,6.052,25.918)
    n = g.unit((0.,1.,.857))
    along = g.cross(g.X,n)
    axes = g.X, n, along
    g.box(g.HULL,g.shade,p,(1.51,.30,2.208),axes,.346,.089)
    g.box(g.CARBON,g.BLACK,g.along(p,n,.139),(1.264,.131,1.94),axes,.468)
    for k in (-1,1):
        q = g.add(g.along(p,n,.204),(k*.227,0.,0.))
        a,b = g.along(q,along,-.845),g.along(q,along,.845)
        g.tube(g.METAL,BRONZE,a,b,.141,count=10)
        for f in (.077,.778):
            g.tube(g.METAL,TITANIUM,g.mix(a,b,f),g.mix(a,b,f+.143),.194,count=10)
    g.box(g.HULL,g.skin,g.along(p,n,.342),(1.43,.196,.482),axes,.42,.067)
    g.sticker(g.along(p,n,.448),g.X,along,.921,.335,13,n)


def _yoke(g, s):
    """Bridge the tapered motor saddle to the two inboard thrust blocks.

    The armoured roof continues from the last deck rib onto the angled
    nozzle. The outboard lip sits lower on the carrier, leaving clearance
    for the full travel of both trunnions.
    """
    drop = (0., .713, .368, .158)[g.variant]
    # z, inboard lip x/y, crown y, projection and height of outboard lip
    rows = ((29.32, 7.339, 5.94, 6.277, 12.558, 4.21),
            (30.04, 7.285, 6.08, 6.488, 12.918, 4.862),
            (31.21, 7.321, 5.94, 5.979, 13.463, 4.746),
            (31.75, 7.448, 5.78, 5.634, 13.577, 4.611),
            (32.99, 7.524, 4.94, 4.879, 13.668, 3.973),
            (33.84, 7.599, 4.149, 4.089, 13.566, 3.663),
            (34.38, 7.814, 3.631, 3.792, 13.291, 3.524))
    ribs = []
    for j,(z, x, y, crown, end, edge) in enumerate(rows):
        top = crown-drop
        out = edge-drop*(1.86 if g.variant==1 else 1.)
        left = y-drop*(.57 if j<4 else .84)
        ribs.append([(s*u,h,z) for u,h in (
            (x-.439,left-1.086), (x,left-.121), (x+.236,left+.019),
            (8.765,top-.057), (9.12,top+.081), (10.942,top+.081),
            (11.207,top-.026), (end-.646,out+.344), (end-.139,out+.173),
            (end,out-.121), (end-.117,out-1.319))])

    for j,(a,b) in enumerate(pairwise(ribs)):
        for k, tint in enumerate((g.shade, g.skin, g.skin, TITANIUM, g.skin,
                                  TITANIUM, g.skin, g.light, g.skin, g.shade)):
            quad = [a[k],a[k+1],b[k+1],b[k]]
            n = g.unit(g.mul(g.cross(g.sub(quad[3],quad[0]),g.sub(quad[1],quad[0])),s))
            if k == 4 and j in (2, 3, 4):
                # A titanium thermal break and two large folded covers
                # occupy the crown. Retain the dark joint at the leading edge.
                if j == 2:
                    g.face(g.HULL, SLATE, quad, n)
                    for f in (.19,.807):
                        c,d = [g.along(g.mix(a[i],b[i],f),n,.024) for i in (4,5)]
                        g.girder(g.METAL, BRONZE, c,d,.075,.082)
                else:
                    _scarf(g, quad, n, g.shade if j==4 else g.light, .128)
            elif k in (2, 6):
                if j == 2:
                    tint = g.accent if k==6 else g.shade
                elif j==4:
                    tint = g.light
                _scarf(g,quad,n,tint)
            elif k == 7 and j in (2, 3, 4):
                # Wrap the pilot's stripe onto the outboard shoulder bevel,
                # stopping at the dark apron above the nozzle.
                g.face(g.PAINT, g.WHITE, quad, n)
            else:
                g.face(g.HULL, g.shade if j==5 else tint, quad, n)
    # The forward cover carries a single emergency release, recessed
    # into its own cast tray and oriented toward the servicing gantry.
    a,b = ribs[3:5]
    p = g.mean([a[4],a[5],b[4],b[5]])
    aft = g.unit(g.sub(b[4],a[4]))
    n = g.cross(aft,g.X)
    axes = g.X,n,aft
    g.box(g.METAL,g.GRAPHITE,g.along(p,n,.163),(1.153,.136,.668),axes,.49,.036)
    g.sticker(g.along(p,n,.241),g.X,aft,.957,.408,13,n)
    for side in (-1,1):
        bolt = g.add(g.along(p,n,.119),(side*.714,0.,0.))
        g.tube(g.METAL,SLATE,bolt,g.along(bolt,n,.088),.091,count=6, seated=True)
    # The hanging apron has a dark chamfer all around the opening. Form
    # each bay separately so the underside follows the actual stepped roof.
    for a,b in pairwise(ribs[-1]):
        g.face(g.HULL,g.GRAPHITE,[a,b,g.add(b,(0.,-1.069,-.42)),
                                  g.add(a,(0.,-1.069,-.42))],g.Z)
    # The light blade is enclosed between two retaining clips. Dimmer than
    # the continuous tail light so the centre brake beam remains dominant.
    a,b = ribs[-1][4:6]
    g.girder(g.METAL,SLATE, g.along(a,g.Y,-.143),g.along(b,g.Y,-.143),.186,.237)
    for start,end,tone in ((.077,.286,g.WARM),(.329,.934,"87b2c7")):
        g.girder(g.LAMP,tone,g.add(g.mix(a,b,start),(0.,-.15,.093)),
                 g.add(g.mix(a,b,end),(0.,-.15,.093)),.069,.084)


def transom(g):
    """Split shield between the dorsal fairing and the registration plate.

    On the three-engine hull the same half-frames carry a taller, open
    duct over the centre booster. No part of the armature crosses the jet.
    """
    booster = g.variant == 2
    for s in (-1,1):
        # Three longitudinal folds meet on a swept chamfer about the keel.
        # The centre channel is bolted to the horizontal deck above.
        rows = (
            (34.27,5.936,2.931,4.79),
            (34.914,5.924,3.641,4.569),
            (35.714,4.962,4.317,3.867),
            (36.21,4.078,4.499,3.244),
            (36.68,3.562 if booster else 3.224,4.529,2.833),
            (37.11,3.157 if booster else 2.493,4.294,2.369),
        )
        ribs = [[(s*x,y,z) for x,y in (
                (.036,h-.524), (.036,h-.076), (.189,h),
                (1.38+.24*j,h), (1.997+.193*j,h-.21), (w-.157,k),
                (w,k-.176),(w-.16,k-1.231))]
                for j, (z,h,w,k) in enumerate(rows)]
        for j,(a,b) in enumerate(pairwise(ribs)):
            for k,tint in enumerate((g.GRAPHITE,g.shade,g.light,g.skin,g.skin,g.shade,g.GRAPHITE)):
                quad = [a[k],a[k+1],b[k+1],b[k]]
                n = g.unit(g.mul(g.cross(g.sub(quad[3],quad[0]),g.sub(quad[1],quad[0])),s))
                if k==4 and j in (1,2,3):
                    _scarf(g,quad,n,g.shade if j==1 else g.skin)
                elif k==2 and (j in (0,1) or booster):
                    # A short inset vent, extended over the hotter booster.
                    g.face(g.HULL,g.DARK,quad,n)
                    for f in (.25,.75):
                        p,q = [g.along(g.mix(a[i],b[i],f),n,.044) for i in (2,3)]
                        g.girder(g.METAL, TITANIUM if j<3 else BRONZE, p,q,.121,.117)
                elif k==2:
                    _scarf(g,quad,n,g.skin if j!=3 else g.shade)
                elif k == 3 and j in (1, 2, 4):
                    # Flank the centre channel with two tapering marks.
                    # Break each stripe at the locking bar station.
                    g.face(g.PAINT, g.WHITE, quad, n)
                else:
                    g.face(g.HULL,tint,quad,n)
        for a,b in pairwise(ribs[-1][1:]):
            g.face(g.HULL, g.GRAPHITE, [a,b,g.add(b,(0.,-.647,-.073)),
                                         g.add(a,(0.,-.647,-.073))], g.Z)
        a,b = ribs[-1][2],ribs[-1][4]
        if not booster:
            # A locking bar spans each half of the lift-up panel.
            a0,b0 = ribs[3][2:4]
            p,q = [g.add(g.mix(a0,b0,f),(0.,-.315,.482)) for f in (.133,.885)]
            g.tube(g.METAL, TITANIUM,p,q,.122,count=10)
            for f in (.127,.741):
                r = g.mix(p,q,f)
                g.box(g.HULL,g.shade,g.along(r,g.Z,-.094),(.258,.359,.548),cut=.46,bevel=.066)
                g.tube(g.METAL,BRONZE,r,g.along(r,g.X,.136*s),.172,count=8)
        else:
            g.girder(g.HULL,g.shade,a,b,.231,.236)
        if booster:
            g.girder(g.LAMP,"7795b5",g.add(g.mix(a,b,.13),(0.,-.014,.112)),
                     g.add(g.mix(a,b,.876),(0.,-.014,.112)),.069,.095)
        # Forward shoulders close onto a hinge above the coupling well.
        p = (s*4.647,2.218,36.017)
        q = (s*3.247,3.726,35.119)
        g.girder(g.HULL,g.skin,p,q,.752,.74)
        g.tube(g.METAL,TITANIUM,g.add(p,(-.317,0.,.342)),g.add(p,(.317,0.,.342)),.286,count=12)
        g.tube(g.METAL,BRONZE,g.add(p,(-.103,0.,.342)),g.add(p,(.103,0.,.342)),.314,count=12)


def shoulder(g, side):
    _yoke(g, side)
    if g.variant in (0, 2):
        _blade(g, side)
        _spar(g, side)
    elif g.variant == 1:
        _gantry(g, side)
    else:
        _separator(g, side)
