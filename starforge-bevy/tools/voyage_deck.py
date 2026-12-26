"""Pressure shell, service runs and wayfinding on Sol's shared crew deck.

X increases to starboard. The ship faces -Z. Geometry is in hull space, so
nothing here travels with the lift. All the fittings reuse existing batches.
"""
from math import ceil
from voyage_cabin_detail import label, chevron
import voyage_port

X, Y, Z = (1, 0, 0), (0, 1, 0), (0, 0, 1)
PORT, DOWN, FORE = (-1, 0, 0), (0, -1, 0), (0, 0, -1)
CREAM, OCEAN, OCHRE, SLATE = "eeb97d", "74c0d9", "e59536", "586572"


def strip(g, mat, col, p, right, up, w, h, rise=0.):
    """One quad for painted trim. Raised inlays only need four edge facets
    since the back of each piece sits flush against the pressure shell."""
    corners = [g.along(g.along(p, right, w*x), up, h*y)
               for x,y in ((-.5,-.5),(.5,-.5),(.5,.5),(-.5,.5))]
    normal = g.cross(right, up)
    if rise:
        g.plate(mat, col, corners, normal, rise)
    else:
        g.face(mat, col, corners, normal)


def liner(g, x, z, n, length, color, stripe):
    """Replaceable liner tiles over the pressure shell. At most 13 cm proud."""
    right = g.cross(Y, n)
    axes = (right,n,Y)
    def p(u,y,d):
        return g.along(g.along((x,y,z),right,u),n,d)
    box = g.box
    count = ceil(length / 1.93)
    span = length / count
    # Tall lower plinth and a kick strip carry light along the floor.
    box(g.METAL, SLATE, p(0,-2.485,.039), (length,.078,.35), axes)
    box(g.CARBON, g.DARK, p(0,-.01,.037), (length,.074,.64), axes)
    strip(g,g.CARBON,stripe,p(0,-2.367,.082),right,Y,length,.044)
    for i in range(count):
        u = (i-(count-1)*.5)*span
        box(g.HULL,color,p(u,-1.315,.026),(span-.016,.052,1.948),axes,.126,.011)
        strip(g,g.CARBON,g.DARK,p(u,-.207,.073),right,Y,span-.22,.17,.02)
        for j in range(3):
            strip(g,g.METAL,SLATE,p(u,-.251+.045*j,.097),right,Y,span-.32,.018)
        # Recessed toe lamp and the vertical joint cover. Hinge shoes at
        # either end of the cover are shared by the two adjoining panels.
        strip(g,g.CABIN_LIGHTS,stripe,p(u,-2.553,.083),right,Y,span*.48,.021)
        if i:
            seam = u-span*.5
            box(g.METAL,SLATE,p(seam,-1.313,.074),(.064,.065,2.039),axes)
            for y in (-2.16,-.477):
                strip(g,g.METAL,g.STEEL,p(seam,y,.079),right,Y,.142,.15,.041)
        strip(g,g.CARBON,stripe,p(u,-1.797,.056),right,Y,span-.09,.076)
        strip(g,g.CARBON,g.DARK,p(u,-1.882,.056),right,Y,span-.09,.013)
        for s in (-1,1):
            a = u+s*(span*.5-.165)
            strip(g,g.CARBON,g.DARK,p(a,-.6,.056),right,Y,.069,.138)
            strip(g,g.METAL,g.STEEL,p(a,-.6,.06),right,Y,.026,.107)
    # Captive grab rail, segmented by panel joints.
    g.tube(g.METAL,g.STEEL,p(-length*.5+.1,-1.615,.104),
           p(length*.5-.1,-1.615,.104),.022)
    for i in range(count+1):
        u = (i/count-.5)*(length-.238)
        box(g.CARBON,g.DARK,p(u,-1.615,.082),(.062,.106,.093),axes)


def portal(g,x,z,n,w,depth,zone,color,inner):
    """Permanent open pressure frame. Crown and both jambs show the route."""
    right = g.cross(Y,n)
    box = g.box
    box(g.CARBON,g.BLACK,(x,-.034,z),(w,depth,.728),(right,n,Y))
    for side,title in ((1,zone),(-1,inner)):
        norm = g.mul(n,side)
        r = g.mul(right,side)
        axes = (r,norm,Y)
        def p(u,y,d):
            return g.along(g.along((x,y,z),r,u),norm,d+depth*.5)
        box(g.METAL,SLATE,p(0,-.08,.04),(w+.31,.08,.617),axes,.21,.016)
        box(g.CARBON,g.BLACK,p(0,-.114,.095),(w-.46,.067,.396),axes,.38,.01)
        label(g,title,p(0,-.111,.132),r,Y,.198,True)
        for s in (-1,1):
            u = s*(w*.5+.053)
            box(g.METAL,g.STEEL,p(u,-1.481,.05),(.205,.1,2.359),axes,.39,.014)
            box(g.CARBON,g.DARK,p(u,-1.361,.101),(.156,.047,1.743),axes,.52)
            strip(g,g.LAMP,color,p(u,-1.119,.127),r,Y,.041,1.139)
            for j in range(3):
                strip(g,g.CARBON,color,p(u,-1.827-j*.123,.127),r,Y,.119,.065)
            # Sloping gussets fit inside a shoulder-height rectangular opening.
            a = p(s*(w*.5-.009),-.702,.005)
            b = p(s*(w*.5-.348),-.375,.005)
            g.girder(g.METAL,SLATE,a,b,.107,.109)
            strip(g,g.LAMP,color,p(s*(w*.5-.093),-.114,.085),r,Y,.119,.29)
    # Downlight inside the lintel. No sill high enough to snag the suit.
    box(g.CABIN_LIGHTS,color,(x,-.404,z),(w-.925,.012,depth*.59),(right,Y,n))
    box(g.METAL,g.STEEL,(x,-2.65,z),(w,.017,depth+.11),(right,Y,n))


def ceiling(g, x, z, width, length, tint, lamps):
    """Inset headlining between longitudinal cable bundles and crossbeams."""
    box = g.box
    count = ceil(length/2.4)
    span = length/count
    for i in range(count):
        v = z+(i-(count-1)*.5)*span
        box(g.HULL,g.skin,(x,.307,v),(width-.58,.05,span-.09),(X,DOWN,Z),.19,.018)
        if i:
            box(g.METAL,SLATE,(x,.232,v-span*.5),(width,.148,.081))
        for s in (-1,1):
            u = x+s*(width*.5-.213)
            box(g.METAL,g.STEEL,(u,.189,v),(.342,.11,.078))
    for s in (-1,1):
        for off,r,c in ((.145,.074,SLATE),(.283,.041,g.COPPER)):
            u = x+s*(width*.5-off)
            g.tube(g.METAL,c,(u,.232,z-length*.5),(u,.232,z+length*.5),r,cap=False)
    for v in lamps:
        # Two separated banks leave an exposed ballast strip down the middle.
        box(g.METAL,SLATE,(x,.188,v),(1.547,.144,1.034),(X,DOWN,Z),.24,.02)
        box(g.CARBON,g.DARK,(x,.128,v),(1.405,.061,.876),(X,DOWN,Z),.24)
        for s in (-1,1):
            box(g.CABIN_LIGHTS,tint,(x,.096,v+s*.205),(1.21,.012,.243),cut=.314)


def floor(g, x, z, width, length, base, guide):
    """Sealed deck panels, with recessed tie-downs along the machinery lanes."""
    rows = ceil(length/1.65)
    cols = ceil(width/1.74)
    w,h = width/cols,length/rows
    for i in range(rows):
        v = z+(i-(rows-1)*.5)*h
        for j in range(cols):
            u = x+(j-(cols-1)*.5)*w
            strip(g,g.METAL,base,(u,-2.667,v),X,FORE,w-.012,h-.012,.0145)
            strip(g,g.CARBON,base,(u,-2.651,v),X,FORE,w-.207,h-.224)
            for s in (-1,1):
                a = u+s*(w*.5-.163)
                b = v+s*(h*.5-.058)
                strip(g,g.CARBON,g.BLACK,(a,-2.651,b),X,FORE,.11,.046)
                strip(g,g.METAL,g.STEEL,(a,-2.649,b),X,FORE,.078,.015)
    for s in (-1,1):
        a = x+s*(width*.5-.43)
        strip(g,g.CARBON,guide,(a,-2.648,z),X,FORE,.052,length-.32)
        strip(g,g.CARBON,guide,(a+s*.064,-2.648,z),X,FORE,.014,length-.32)


def directory(g, side):
    """Bow-up schematic and compartment key beside the two crew entrances."""
    n = g.mul(X,-side)
    right = g.cross(Y,n)
    axes = (right,n,Y)
    def p(u,v,d):
        return g.along(g.along((side*1.4,-1.117+v,-6.704),right,u),n,d)
    g.box(g.METAL,g.STEEL,p(0,0,.078),(1.253,.053,.851),axes,.172,.009)
    g.box(g.CARBON,g.DARK,p(0,0,.107),(1.197,.022,.797),axes,.126)
    label(g,"DECK  02",p(.183,.25,.124),right,Y,.101,True)
    strip(g,g.METAL,g.STEEL,p(.185,.152,.122),right,Y,.698,.014)
    for y,color,name in ((.05,CREAM,"01    HAB"),(-.092,OCEAN,"02  CARGO"),(-.234,OCHRE,"03  DRIVE")):
        strip(g,g.LAMP,color,p(-.124,y,.122),right,Y,.083,.081)
        label(g,name,p(.24,y,.124),right,Y,.08,True)
    # Stern plant, lateral rooms, fore lift and longitudinal passage.
    for dx,dy,w,h,tint in (
        (0,-.17,.298,.242,OCHRE),
        (-.095,.105,.113,.263,CREAM),(.095,.105,.113,.263,OCEAN),
        (0,.133,.046,.323,g.STEEL),(0,.314,.075,.075,g.ICE),
    ):
        strip(g,g.LAMP,tint,p(dx-.365,dy,.122),right,Y,w,h)
    for s in (-1,1):
        strip(g,g.CARBON,g.DARK,p(s*.029-.365,.143,.127),right,Y,.082,.03)
    strip(g,g.LAMP,g.WHITE,p(-.365,.207,.128),right,Y,.056,.042)


def gallery(g):
    floor(g,0,-2.235,2.8,16.47,"737f88",g.CHALK)
    ceiling(g,0,-2.235,2.8,16.47,g.ICE,(-8.,-3.,2.5))
    for s,zone,col in ((-1,"01  /  HAB",CREAM),(1,"02  /  CARGO",OCEAN)):
        n = g.mul(X,-s)
        for a,b in ((-10.46,-4.45),(-1.55,5.8)):
            g.box(g.CARBON,g.DARK,(s*1.475,-1.17,(a+b)/2),(.15,3.,b-a))
            liner(g,s*1.4,(a+b)/2,n,b-a,g.skin,col)
        directory(g,s)
        portal(g,s*1.475,-3,n,2.9,.15,zone,col,"CREW DECK")
        for a in (.52,.82,1.12,1.79,2.09):
            chevron(g,g.CARBON,col,(s*a,-2.637,-3),g.flip(n),.273)
    portal(g,0,-10.224,Z,2.8,.16,"BRIDGE",g.ICE,"DECK  02")
    portal(g,0,5.9,FORE,2.8,.20,"03 / ENGINEERING",OCHRE,"HAB  /  CARGO")
    for a in (-9.71,-9.44,-9.17,3.83,4.1,4.37):
        chevron(g,g.CARBON,OCHRE if a>0 else g.CHALK,
                (0,-2.642,a),Z if a>0 else FORE,.22)
    # The signs face the arriving walker. X is reversed when facing aft.
    for z,n in ((-5.02,FORE),(-.98,Z)):
        r = g.cross(Y,n)
        g.box(g.METAL,SLATE,(0,.019,z),(2.72,.12,.528),(r,n,Y),.24,.015)
        g.box(g.CARBON,g.BLACK,(0,-.069,z),(2.46,.147,.258),(r,n,Y),.24)
        for s,title,col in ((-1,"HAB",CREAM),(1,"CARGO",OCEAN)):
            p = g.along((s*.59,-.069,z),n,.079)
            label(g,title,p,r,Y,.193,True)
            arrow = [(s*x,y,p[2]) for x,y in ((1.142,-.069),(.996,.026),(.996,-.164))]
            g.face(g.LAMP,col,arrow,n)


def decorate(g):
    # Continue the floor and roof skins up to the edge of the lift throat.
    for y in (-2.727,.39):
        g.box(g.CARBON,g.BLACK,(0,y,5.75),(14.8,.12,26.5))
        g.box(g.CARBON,g.BLACK,(0,y,-8.985),(2.8,.12,2.97))
    gallery(g)
    for s,color,col,base,tint in (
        (-1,"d7cfc0",CREAM,"958675",g.WARM),
        (1,"8b9daa",OCEAN,"687984",g.ICE),
    ):
        x = s*4.475
        n = g.mul(X,-s)
        if s < 0:
            voyage_port.pressure_frame(g)
            g.box(g.CARBON,g.DARK,(-7.46,-1.17,-2.79),(.12,3.,9.42))
            g.box(g.CARBON,g.DARK,(-7.46,-1.17,12.40),(.12,3.,13.2))
            liner(g,-7.4,-2.79,n,9.42,color,col)
        else:
            g.box(g.CARBON,g.DARK,(7.46,-1.17,5.75),(.12,3.,26.5))
            liner(g,7.4,-.85,n,13.3,color,col)
        g.box(g.CARBON,g.DARK,(x,-1.17,-7.56),(5.85,3.,.12))
        g.box(g.CARBON,g.DARK,(s*4.4,-1.17,5.9),(6.,3.,.2))
        liner(g,x,-7.5,Z,5.85,color,col)
        liner(g,x,5.8,FORE,5.85,color,col)
        for a,b in ((-7.5,-4.45),(-1.55,5.8)):
            liner(g,s*1.55,(a+b)/2,g.flip(n),b-a,color,col)
        floor(g,x,-.85,5.85,13.3,base,col)
        ceiling(g,x,-.85,5.85,13.3,tint,(-4.3,1.8))
        # Power plant service aisles flank a central reactor. Keep the
        # centreline clear of ceiling lights above the machinery.
        liner(g,s*4.4,6,Z,6.,SLATE,OCHRE)
        liner(g,s*7.4,12.5,n,13.,SLATE,OCHRE)
        ceiling(g,s*3.7,12.5,7.4,13.,g.WARM,(9.25,15.75))
        for d in (-1,1):
            u = s*3.36+d*.94
            strip(g,g.CARBON,OCHRE,(u,-2.645,12.5),X,FORE,.069,10.)
            for j in range(16):
                strip(g,g.CARBON,OCHRE,(u+d*.106,-2.645,8+j*.60),X,FORE,.141,.056)
    g.box(g.CARBON,g.DARK,(0,-1.17,19.06),(14.8,3.,.12))
    liner(g,0,19,FORE,14.8,SLATE,OCHRE)
    floor(g,0,12.5,14.8,13.,"535e66",OCHRE)
