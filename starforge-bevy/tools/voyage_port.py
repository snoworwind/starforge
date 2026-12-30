"""Sol's port observation bay, in metres. The optical path crosses the
pressure shell, the main shoulder stringer and the former hangar position.
The splayed reveal replaces all three structures with a sealed cast collar.
"""
import numpy as np

if __package__:
    from .voyage_cabin_detail import label
else:
    from voyage_cabin_detail import label

# Clip the hull *before* attaching the interior. Both ends of the cut lie
# inside the overlapping lips of the new casting, never against open space.
CUT = ((-18.30, -5.29, -.58), (-7.44, 2.11, 8.41))
X, Y, Z = (1,0,0), (0,1,0), (0,0,1)
PORT, FORE = (-1,0,0), (0,0,-1)
SLATE, SEAL, COPPER = "596676", "121a20", "bb7450"


def ring(depth, width, height, bevel, y=-1.228):
    """Octagonal station, looking to port. Width and height are half spans."""
    a,b,r = width,height,bevel
    return [(-depth,y+v,3.86+u) for u,v in (
        (-a+r,-b),(a-r,-b),(a,-b+r),(a,b-r),
        (a-r,b),(-a+r,b),(-a,b-r),(-a,-b+r))]


def band(g, material, color, a, b, normal=None, inward=True):
    """Connect two rings. Inside and outside surfaces have separate normals."""
    centre = g.mean(a+b)
    for i in range(8):
        j = (i+1)%8
        points = [a[i],a[j],b[j],b[i]]
        n = g.sub(centre,g.mean(points))
        g.face(material,color,points,normal or g.mul(n,1 if inward else -1))


def observation_shield(g):
    """Three replaceable impact shields in a common octagonal rebate.

    The two raked webs lie outside both dinette sight cones. Their roots
    share the same edge coordinates as the narrow side panes. Keep the
    structural reveal in the hull batch so it survives cruise culling.
    """
    for side in (0,-1,1):
        # Local u runs from fore to aft on the centre light and outwards
        # on the returns. The outside corners follow the existing casting.
        def station(u,v):
            rib = 3.085 + .235*v
            z = side*(rib+(4.29-rib)*u) if side else rib*u
            return z,3.50*v

        def contour(margin):
            if not side:
                w,h = 1-margin/3.085,1-margin/3.50
                cut = .19
                coords = [(-w+cut,-h),(w-cut,-h),(w,-h+cut),(w,h-cut),
                          (w-cut,h),(-w+cut,h),(-w,h-cut),(-w,-h+cut)]
                if not margin:
                    coords = [(-.86,-1),(.86,-1),(1,-1),(1,1),
                              (.86,1),(-.86,1),(-1,1),(-1,-1)]
                return [station(u,v) for u,v in coords]
            if not margin:
                return [station(u,v) for u,v in (
                    (0,-1),(.897/1.44,-1),(1,-1+.543/3.50),
                    (1,1-.543/3.50),(.427/.97,1),(0,1),(0,.96),(0,-.96))]
            # Offset the clipped corners in metres, not in narrow-pane UV.
            h = 3.5-margin
            end = 4.29-margin
            cut = .543-.57*margin
            def root(y):
                return 3.085+.235*y/3.5+margin
            return [(side*z,y) for z,y in (
                (root(-h)+.13,-h),(end-cut,-h),(end,-h+cut),
                (end,h-cut),(end-cut,h),(root(h)+.09,h),
                (root(h-.21),h-.21),(root(-h+.21),-h+.21))]

        def depth(z,y):
            return 14.12 - (.265*(abs(z)-3.085-.235*y/3.5) if side else 0.)

        def point(z,y,d):
            return (-d,y-1.56,z+3.86)

        rim = [point(z,y,14.002) for z,y in contour(0)]
        for margin,offset,material,tint in (
                (.065,.147,g.HULL,g.shade),(.095,.147,g.HULL,g.skin),
                (.124,.107,g.HULL,SLATE),(.145,.105,g.HULL,SEAL),
                (.158,.078,g.HULL,g.STEEL),(.176,.030,g.HULL,SEAL)):
            edge = [point(z,y,depth(z,y)+offset) for z,y in contour(margin)]
            band(g,material,tint,rim,edge,PORT)
            rim = edge

        # An inward-facing pressure shoe, independent of the exterior
        # paint. The split webs share a root at the casting and terminate
        # on the very same glass edge as the weather seal. Without this
        # return only the end bolts are visible from the mess, since all
        # six exterior bands face away from the crew.
        back = [point(z,y,14.002) for z,y in contour(0)]
        for margin,offset,material,tint in (
                (.048,-.173,g.CARBON,SEAL),(.103,-.171,g.METAL,SLATE)):
            edge = [point(z,y,depth(z,y)+offset) for z,y in contour(margin)]
            band(g,material,tint,back,edge,X)
            back = edge
        band(g,g.CARBON,g.BLACK,back,rim,X)

        # A shallow bi-axial crown with continuous tangent normals. Each
        # shield gets its own ceramic mask, heater return and tint gradient.
        def sample(z,y,bulge):
            v = y/3.324
            rib = 3.085+.235*y/3.5
            if side:
                u = 2*(abs(z)-rib-.176)/(4.29-rib-.352)-1
            else:
                u = z/(rib*(1-.176/3.085))
            d = depth(z,y)+.030+bulge
            n = g.unit((-1.,.076*v-(.018 if side else 0.),
                        side*.265+.072*u*(side or 1)))
            tint = .55-.26*v-.15*abs(u) if not side else .29-.13*v
            c = (round(162*tint),round(217*tint),round(240*tint),255)
            return point(z,y,d),n,(.5+.5*u,.5-.5*v),c

        def pane(vertices):
            p,n,uv,col = map(list,zip(*vertices))
            g.face(g.GLASS,col,p,PORT,uv,smooth=n)

        outline = contour(.176)
        edges = [sample(z,y,0.) for z,y in outline]
        core = 3.687*side
        sag = .024 if side else .125
        middle = [sample(core+.67*(z-core),.67*y,sag*.55) for z,y in outline]
        centre = sample(core,0.,sag)
        for i in range(8):
            j = (i+1)%8
            pane([edges[i],edges[j],middle[j]])
            pane([edges[i],middle[j],middle[i]])
            pane([middle[i],middle[j],centre])

    # Load shoes lock the inclined webs into the sill and lintel. The
    # dark cap, nickel shear pins and amber tell-tale sit above the seam.
    for s in (-1,1):
        for end in (-1,1):
            z = 3.86+s*(3.085+.235*end)
            y = -1.56+3.384*end
            g.box(g.HULL,g.skin,(-14.216,y,z),(.505,.208,.636),(Z,PORT,Y),.57,.043,seated=True)
            g.box(g.CARBON,SEAL,(-14.323,y,z),(.259,.024,.341),(Z,PORT,Y),.55,seated=True)
            for k in (-1,1):
                pin = (-14.333,y+k*.102,z)
                g.tube(g.METAL,g.NICKEL,pin,g.along(pin,PORT,.019),.046,count=6,seated=True)
            g.box(g.LAMP,g.AMBER,(-14.337,y,z),(.161,.009,.027),(Z,PORT,Y),seated=True)


def casing(g):
    # The outer jacket laps both the keel plate and the crown. Its flat
    # inner end backs the wall liner around the smaller pressure aperture.
    def jacket(x):
        return ring(x,4.89,4.12,.685,-1.56)
    rear = jacket(7.42)
    inner = ring(7.42,1.711,1.335,.191)
    band(g,g.CARBON,SEAL,rear,inner,X)
    lip = jacket(14.046)
    band(g,g.HULL,g.shade,rear,lip,inward=False)
    for mat,col,r in (
        (g.HULL,g.skin,ring(14.19,4.79,4.018,.744,-1.56)),
        (g.HULL,g.skin,ring(14.19,4.526,3.76,.668,-1.56)),
        (g.METAL,g.STEEL,ring(14.13,4.472,3.706,.622,-1.56)),
        (g.CARBON,g.BLACK,ring(14.13,4.367,3.611,.569,-1.56)),
        (g.METAL,SLATE,ring(14.002,4.29,3.50,.543,-1.56)),
    ):
        band(g,mat,col,lip,r,PORT)
        lip=r
    observation_shield(g)
    # A segmented heater bus on the perimeter and corner impact shoes.
    for side in (-1,1):
        for i in range(6):
            z = .784+i*1.229
            y = -1.56+side*3.625
            g.box(g.METAL,COPPER,(-14.151,y,z),(1.196,.062,.045),(Z,PORT,Y))
            g.box(g.METAL,g.STEEL,(-14.162,y,z+.509),(.074,.088,.107))
        for end in (-1,1):
            p = (-14.18,-1.56+side*3.143,3.86+end*4.303)
            q = (-14.18,-1.56+side*3.50,3.86+end*3.774)
            g.girder(g.HULL,g.skin,p,q,.162,.207)
            for t in (.17,.83):
                u=g.mix(p,q,t)
                g.tube(g.METAL,g.NICKEL,u,g.along(u,PORT,.117),.057,count=8)
    # Shallow, dark anti-reflection baffles flare quickly at the pressure
    # glass. No second lens, strut or catch projects across the horizon.
    flared = ring(8.436,2.52,1.994,.345,-1.375)
    for i in range(6):
        outer = [g.mix(p,q,i/6) for p,q in zip(lip,flared)]
        seam = [g.mix(p,q,(i+.953)/6) for p,q in zip(lip,flared)]
        stop = [g.mix(p,q,(i+1)/6) for p,q in zip(lip,flared)]
        # Recessed knife edges shade the tunnel when the sun is grazing.
        # The small return faces catch light without spanning the view.
        centre = g.mean(seam)
        edge = [g.mix(p,centre,.013) for p in seam]
        band(g,g.CARBON,"151e28" if i%2 else "1e2b34",outer,seam)
        band(g,g.METAL,SLATE,seam,edge,PORT)
        band(g,g.CARBON,SEAL,edge,stop)
    neck = ring(7.59,1.717,1.347,.203)
    band(g,g.CARBON,SEAL,flared,neck)
    band(g,g.METAL,SLATE,neck,inner)
    # Replace the old hangar mounts with a load path to the surviving
    # upper fin. Short hinge blocks alternate with long thermal covers.
    box = g.box
    box(g.HULL,g.shade,(-13.93,2.711,3.82),(3.423,.571,9.766),cut=.315,bevel=.137)
    for i in range(7):
        z = -.038+i*1.302
        for y in (-5.382,2.238):
            box(g.HULL,g.light if i in (1,5) else g.skin,
                (-14.206,y,z),(1.221,.139,.236),(Z,PORT,Y),.43,.024)
            box(g.CARBON,SEAL,(-14.286,y,z),(.591,.027,.112),(Z,PORT,Y),.31,seated=True)
            for k in (-1,1):
                box(g.METAL,g.STEEL,(-14.309,y,z+k*.166),(.15,.071,.044),(Z,PORT,Y),seated=True)
    for s in (-1,1):
        z = 3.86+s*4.684
        for i in range(5):
            y = -4.097+1.268*i
            box(g.HULL,g.skin,(-14.22,y,z),(1.17,.15,.26),(Y,PORT,Z),.34,.022)
            box(g.CARBON,SEAL,(-14.297,y,z),(.66,.041,.144),(Y,PORT,Z),seated=True)
            box(g.METAL,g.STEEL,(-14.32,y,z),(.388,.038,.077),(Y,PORT,Z),seated=True)
        g.lamp((-14.31,1.728,z),PORT,.111,"e2755a")
        g.lamp((-14.31,-4.66,z),PORT,.086,g.AMBER)


def pressure_frame(g):
    # The lower edge passes below the dinette's sight line. The interior
    # gasket backs a stepped nickel retainer and a continuous thermal break.
    rim = ring(7.405,1.964,1.51,.057,-1.17)
    for mat,col,r in (
        (g.HULL,"c2b7a4",ring(7.369,1.873,1.46,.143)),
        (g.METAL,g.STEEL,ring(7.327,1.837,1.426,.157)),
        (g.METAL,SLATE,ring(7.327,1.731,1.333,.205)),
        (g.CARBON,SEAL,ring(7.352,1.699,1.310,.202)),
        (g.METAL,COPPER,ring(7.361,1.689,1.301,.201)),
        (g.CARBON,SEAL,ring(7.381,1.668,1.288,.192)),
        (g.CARBON,g.BLACK,ring(7.42,1.711,1.335,.191)),
    ):
        band(g,mat,col,rim,r,X)
        rim=r
    # Hull glass is single-sided. Low-alpha internal coating transmits the
    # actual world rendered by the player's camera, unlit by auxiliary views.
    pane=ring(7.464,1.718,1.34,.192)
    uv=[(.5+(z-3.86)/3.436,.5-(y+1.228)/2.68) for _,y,z in pane]
    g.face(g.GLASS,(246,251,255,17),pane,X,uv)
    # Laminated border: frit, contrasting washer, captive hex-drive screw.
    for y,z in ([(y,3.86+i*.481) for y in (-2.606,.15) for i in range(-3,4)]
                + [(-1.228+i*.343,z) for z in (2.08,5.64) for i in range(-3,4)]):
        g.tube(g.METAL,g.STEEL,(-7.33,y,z),(-7.313,y,z),.036,.028,count=8,cap=False)
        g.tube(g.CARBON,SEAL,(-7.318,y,z),(-7.311,y,z),.025,count=6)
    for s in (-1,1):
        z = 3.86+s*1.793
        for y in (-1.933,-.524):
            g.box(g.METAL,g.STEEL,(-7.296,y,z),(.144,.077,.251),(Z,X,Y),.46,.011)
            g.box(g.CARBON,SEAL,(-7.248,y,z),(.099,.021,.186),(Z,X,Y),.32)
            g.box(g.LAMP,g.WARM,(-7.235,y,z),(.007,.082,.017))
        g.tube(g.METAL,g.STEEL,(-7.266,-1.756,z),(-7.266,-.693,z),.029,count=10)
        for y in (-1.747,-.702):
            g.tube(g.METAL,SLATE,(-7.344,y,z),(-7.247,y,z),.043)
    g.box(g.CARBON,g.DARK,(-7.288,.143,3.86),(1.628,.089,.168),(Z,X,Y),.33,.013)
    label(g,"PORT  /  OBSERVATION",(-7.238,.143,3.86),FORE,Y,.094,True)


def verify(tri, lo, hi):
    """Trace the view from the aisle and the dinette past *all* opaque
    assemblies, including the port cheek and outboard drive on each variant."""
    # Aft of 24 degrees the carrier's external freight racks should be
    # visible past the aperture. Test the shared unobstructed field.
    for eye,az,el in (
        ((-5.42,-1.12,2.55),(-8,22),(-20,15)),
        ((-2.95,-1.31,3.63),(-12,12),(-15,12)),
        ((-2.95,-1.31,4.80),(-16,5),(-15,12)),
    ):
        # Reject triangles that cannot intersect the frustum at any depth.
        far = eye[0] - lo[:,0]
        mask = far > .04
        # Each plane has an inward normal and an offset from the eye.
        # x points into the ship, so depth to port is -x.
        planes = [(np.array(PORT), -.04)]
        for axis, limits in ((1,el),(2,az)):
            low,high = np.tan(np.radians(limits))
            mask &= hi[:,axis] >= eye[axis]+low*far
            mask &= lo[:,axis] <= eye[axis]+high*far
            for slope, sign in ((low, 1.), (high, -1.)):
                normal = np.array([slope, 0., 0.])
                normal[axis] = 1.
                planes.append((sign*normal, 0.))

        # Clip against the complete field instead of firing a sparse ray
        # grid. A few millimetres of rib or a narrow return can easily fit
        # between adjacent rays. Reject whole faces before clipping edges.
        candidates = tri[mask] - eye
        for normal, offset in planes:
            candidates = candidates[(candidates @ normal + offset >= 0.).any(1)]
        for face in candidates:
            polygon = face
            for normal, offset in planes:
                distances = polygon @ normal + offset
                if (distances >= 0.).all():
                    continue
                clipped = []
                for i, point in enumerate(polygon):
                    a, b = distances[i-1], distances[i]
                    if (a < 0.) != (b < 0.):
                        clipped.append(point + (polygon[i-1]-point)*(b/(b-a)))
                    if b >= 0.:
                        clipped.append(point)
                if not clipped:
                    break
                polygon = np.asarray(clipped)
            else:
                raise AssertionError(("Obstructed port", eye, polygon + eye))
