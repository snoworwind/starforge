"""Sol's port observation bay, in metres. The optical path crosses the
pressure shell, the main shoulder stringer and the former hangar position.
The splayed reveal replaces all three structures with a sealed cast collar.
"""
import numpy as np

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
    # The outboard face of the impact shield is broad and slightly convex.
    # As on the bridge, this high-absorption face only renders from outside.
    crown = ring(14.124,3.814,3.029,.416,-1.56)
    band(g,g.GLASS,g.WHITE,lip,crown,PORT)
    g.face(g.GLASS,g.WHITE,crown,PORT)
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
        band(g,g.CARBON,"222e38" if i%2 else "26333e",outer,seam)
        band(g,g.METAL,SLATE,seam,stop)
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
            box(g.CARBON,SEAL,(-14.286,y,z),(.591,.027,.112),(Z,PORT,Y),.31)
            for k in (-1,1):
                box(g.METAL,g.STEEL,(-14.309,y,z+k*.166),(.044,.071,.15))
    for s in (-1,1):
        z = 3.86+s*4.684
        for i in range(5):
            y = -4.097+1.268*i
            box(g.HULL,g.skin,(-14.22,y,z),(1.17,.15,.26),(Y,PORT,Z),.34,.022)
            for j in range(4):
                box(g.METAL,SLATE,(-14.301,y+.117*(j-1.5),z),(.048,.064,.216))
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
    g.face(g.GLASS,(246,251,255,28),ring(7.464,1.718,1.34,.192),X)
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
        for axis, limits in ((1,el),(2,az)):
            low,high = np.tan(np.radians(limits))
            mask &= hi[:,axis] >= eye[axis]+low*far
            mask &= lo[:,axis] <= eye[axis]+high*far
        a,b,c = (tri[mask] - eye).transpose(1,0,2)
        ab,ac = b-a,c-a
        q = np.cross(-a,ab)
        depth = (q*ac).sum(1)
        for h in np.linspace(*az,7):
            for v in np.linspace(*el,6):
                dy,dz = np.tan(np.radians((v,h)))
                ray = np.array([-1.,dy,dz])
                p = np.cross(ray,ac)
                det = (ab*p).sum(1)
                with np.errstate(divide="ignore",invalid="ignore"):
                    u,w = -(a*p).sum(1)/det,(q*ray).sum(1)/det
                    t = depth/det
                    hit = (u>=0)&(w>=0)&(u+w<=1)&(t>.04)
                assert not hit.any(), ("Obstructed port",eye,h,v,t[hit].min(),
                                       a[hit][t[hit].argmin()]+eye)
