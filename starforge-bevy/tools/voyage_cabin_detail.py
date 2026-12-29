"""Crew equipment for all four Sol pressure cabins, in ship-local metres.

Use only the generator's welded batches. Anything attached to a lift or door
must share its primitive, including the edge paint, rollers and guard rails.
"""
from math import cos, sin, tau

X, Y, Z = (1, 0, 0), (0, 1, 0), (0, 0, 1)
LEFT, DOWN, FORE = (-1, 0, 0), (0, -1, 0), (0, 0, -1)
RUBBER, LEATHER, SLATE = "171d22", "343b40", "53606a"
RED, OCHRE, WEB, IVORY = "ad4836", "da9f4f", "8c887b", "d6d9d2"
ALPHABET = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ-/"


def label(g, text, center, right, up, height, lit=False):
    """The narrow type strip below the 2048² instruments atlas placards."""
    normal = g.cross(right, up)
    advance = height * .68
    for i, letter in enumerate(text):
        if letter == " ":
            continue
        u = ALPHABET.index(letter) * 24
        p = g.along(center, right, advance * (i - (len(text)-1)*.5))
        corners = [g.along(g.along(p, right, advance*x), up, height*y)
                   for x, y in ((-.495,.5),(.495,.5),(.495,-.5),(-.495,-.5))]
        uv = [(a/2048, b/2048) for a,b in ((u+1,2017),(u+23,2017),(u+23,2047),(u+1,2047))]
        g.face(g.DISPLAY if lit else g.DECAL, g.WHITE, corners, normal, uv)


def bend(g, mat, color, radius, points):
    """Continuous small service lines with a common mitred ring at bends."""
    axes = [g.unit(g.sub(b,a)) for a,b in zip(points,points[1:])]
    tangents = [axes[0], *(g.unit(g.add(a,b)) for a,b in zip(axes,axes[1:])), axes[-1]]
    u = X if abs(axes[0][0]) < .9 else Y
    prev = None
    for p, axis in zip(points, tangents):
        v = g.unit(g.cross(axis,u))
        u = g.cross(v,axis)
        normals = [g.add(g.mul(u,cos(tau*i/6)), g.mul(v,sin(tau*i/6))) for i in range(6)]
        rim = [g.along(p,n,radius) for n in normals]
        if prev:
            old, ns = prev
            for i in range(6):
                j = (i+1)%6
                g.face(mat, color, [old[i],old[j],rim[j],rim[i]], normals[i],
                       smooth=[ns[i],ns[j],normals[j],normals[i]])
        prev = rim, normals


def chair(g, x, z, role, variant):
    box, tube = g.box, g.tube
    carbon, metal = g.CARBON, g.METAL
    front = (X,FORE,Y)
    rear = (X,Z,Y)
    yoke = (x,5.552,z+.446)
    # Floating head restraint, contoured bolsters, bolted seat pan and the
    # shoulder-level retractors. All equipment stays within the seat envelope.
    box(carbon, RUBBER, yoke, (.54,.073,.269), rear, .43, .018)
    box(carbon, SLATE, (x,5.61,z+.202), (.473,.148,.233), front, .41, .034)
    box(g.FABRIC, LEATHER, (x,5.601,z+.092), (.384,.098,.201), front, .31, .027)
    box(g.FABRIC, LEATHER, (x,5.022,z-.103), (.551,.128,.451), cut=.28, bevel=.035)
    for j in range(4):
        box(g.FABRIC,LEATHER,(x,5.10+j*.092,z+.092+j*.006),
            (.406,.091,.089),front,.26,.017)
    # Back of the chair is the first surface seen when entering the bridge.
    box(g.FABRIC, LEATHER, (x,5.113,z+.463), (.465,.061,.445), rear,.26,.013)
    box(metal, g.STEEL, (x,5.154,z+.498), (.405,.023,.349), rear,.28,.008)
    box(carbon,RUBBER,(x,5.169,z+.513),(.351,.017,.252),rear,.24)
    for j in range(4):
        box(carbon,SLATE,(x,5.087+j*.054,z+.522),(.291,.017,.023))
    box(carbon,"26323c",(x,5.367,z+.488),(.53,.032,.115),rear,.24)
    label(g,role,(x,5.37,z+.507),X,Y,.071,True)
    box(g.LAMP, g.TEAL,(x,5.588,z+.489),(.191,.013,.009))
    for s in (-1,1):
        # Upholstery piping over the headrest and rear shell, plus
        # recessed keepers on either side of the vent grille.
        bend(g,g.FABRIC,WEB,.004,[(x+s*.182,5.533,z+.063),
            (x+s*.182,5.658,z+.063),(x+s*.158,5.688,z+.063),
            (x+s*.051,5.688,z+.063)])
        bend(g,g.FABRIC,LEATHER,.008,[(x+s*.214,4.978,z+.491),
            (x+s*.214,5.265,z+.491),(x+s*.173,5.309,z+.491)])
        for y in (5.029,5.262):
            tube(metal,g.NICKEL,(x+s*.186,y,z+.50),(x+s*.186,y,z+.514),.011,count=8,seated=True)
        sx = x+s*.243
        box(carbon, SLATE, (sx,5.26,z+.078), (.113,.183,.472),front,.48,.035)
        box(g.FABRIC, LEATHER,(x+s*.268,5.087,z-.132),(.083,.119,.343),cut=.53,bevel=.018)
        box(carbon, g.accent,(x+s*.266,5.481,z+.067),(.079,.164,.036),front,.15)
        box(carbon,SLATE,(x+s*.235,5.574,z+.107),(.091,.255,.183),front,.56,.022)
        # S-web harness routed over each shoulder, flat woven tape with a
        # lighter selvage. The lower end feeds into the quick-release buckle.
        path = [(.172,5.415,.465),(.176,5.53,.35),(.182,5.534,.092),
                (.182,5.489,.002),(.135,5.129,.004),(.112,5.077,-.093)]
        for a,b in zip(path,path[1:]):
            p,q = [(x+s*dx,y,z+dz) for dx,y,dz in (a,b)]
            corners = lambda u,v: [g.along(r,X,d) for r,d in ((p,u),(p,v),(q,v),(q,u))]
            g.face(g.FABRIC,WEB,corners(-.027,.022),g.cross(X,g.sub(q,p)))
            g.face(carbon,OCHRE,corners(.022,.027),g.cross(X,g.sub(q,p)))
        box(metal,g.STEEL,(x+s*.158,5.307,z+.003),(.081,.058,.041),cut=.2)
        box(carbon,RUBBER,(x+s*.158,5.309,z-.019),(.061,.031,.013))
        box(metal,g.NICKEL,(x+s*.11,5.077,z-.105),(.085,.038,.072),cut=.31)
        box(carbon,RED,(x+s*.11,5.096,z-.105),(.059,.018,.043))
        # Alloy bracing, pivot axle and an air hose leading to the helmet jack.
        g.girder(metal,g.STEEL,(x+s*.369,4.773,z+.299),(x+s*.292,5.404,z+.421),.055,.076)
        tube(metal,g.STEEL,(sx,5.22,z+.429),(sx,5.22,z+.505),.049,count=10)
        tube(carbon,RUBBER,(sx,5.22,z+.501),(sx,5.22,z+.516),.032,count=6)
        bend(g,carbon,WEB if s<0 else RUBBER,.019,[
            (x+s*.206,4.753,z+.284),(x+s*.209,4.802,z+.446),
            (x+s*.251,4.883,z+.469),(x+s*.254,5.052,z+.47),(sx,5.207,z+.473)])
        box(carbon, g.accent, (x+s*.329,4.843,z+.373), (.078,.079,.142),rear,.21)
        # Padded side grips with top-mounted trim hats and covered triggers.
        cx = x+s*.399
        box(g.FABRIC,LEATHER,(cx,5.002,z-.084),(.121,.109,.329),cut=.57,bevel=.026)
        if s==1 or variant==2:
            tube(carbon,RUBBER,(cx,4.997,z-.357),(cx,5.154,z-.422),.055,.037)
            box(carbon,SLATE,(cx,5.151,z-.415),(.115,.099,.137),cut=.57,bevel=.022)
            tube(metal,g.NICKEL,(cx,5.18,z-.411),(cx,5.215,z-.411),.026,count=8)
            box(carbon,RED,(cx,5.11,z-.482),(.063,.041,.034))
        else:
            for dx in (-.032,.032):
                g.girder(metal,g.STEEL,(cx+dx,4.996,z-.312),(cx+dx,5.122,z-.374),.018)
                box(carbon,SLATE,(cx+dx,5.127,z-.376),(.058,.078,.113),cut=.32,bevel=.016)
            if role!="FLIGHT":
                box(g.LAMP,g.AMBER,(cx,5.165,z-.376),(.077,.008,.023))
        # Seat-pan actuators carry the back shell directly into each rail.
        # Both rear keepers stay inside the existing +.531 m seat envelope.
        pin=x+s*.179
        box(metal,"68757f",(pin,4.751,z+.408),(.103,.064,.219),cut=.37,bevel=.008)
        tube(metal,g.NICKEL,(pin,4.765,z+.454),(pin,4.969,z+.371),.022,count=8)
        tube(carbon,SLATE,(pin,4.771,z+.451),(pin,4.872,z+.41),.039,count=8)
        # Knurled head-rest trunnion with exposed lock collar.
        tube(metal,g.NICKEL,(sx,5.552,z+.459),(sx,5.552,z+.487),.052,.043)
        tube(carbon,LEATHER,(sx,5.552,z+.484),(sx,5.552,z+.492),.032,count=6)
        # Armrest saddle and release tab return into the seat chassis.
        box(metal,"717e89",(cx,4.934,z-.165),(.128,.043,.389),cut=.41,bevel=.008)
        box(carbon,g.accent,(cx,4.958,z-.157),(.122,.012,.182),cut=.21)
        if role=="FLIGHT":
            if s>0 or variant==2:
                # Bellows at the stick pivot and a thumb trim hat. The red
                # trigger sits ahead of the grip and under a metal shroud.
                for j in range(4):
                    y=4.987+j*.018
                    at=z-.353-j*.007
                    r=.067-j*.006
                    tube(carbon,RUBBER,(cx,y,at),(cx,y+.014,at-.006),r,r-.011,count=10)
                box(metal,"8795a1",(cx,5.162,z-.42),(.122,.029,.141),cut=.41,bevel=.005)
                box(carbon,"202a33",(cx,5.18,z-.42),(.114,.018,.132),cut=.47,bevel=.004)
                tube(carbon,RUBBER,(cx,5.21,z-.411),(cx,5.222,z-.411),.031,count=12)
                for d in (-1,1):
                    box(carbon,SLATE,(cx+d*.018,5.223,z-.411),(.013,.009,.018))
                tube(metal,g.STEEL,(cx,5.104,z-.501),(cx,5.154,z-.501),.009)
                box(carbon,OCHRE,(cx,5.19,z-.461),(.044,.006,.009))
            else:
                # A paired friction quadrant with steel runners and a small
                # detent marker on each independently hinged throttle.
                box(carbon,RUBBER,(cx,4.997,z-.333),(.136,.064,.174),cut=.27,bevel=.01)
                for d in (-1,1):
                    u=cx+d*.053
                    box(metal,g.STEEL,(u,5.027,z-.342),(.011,.019,.127))
                    box(carbon,RUBBER,(cx+d*.031,5.15,z-.376),(.056,.037,.12),cut=.36)
                    for j in range(4):
                        box(carbon,SLATE,(cx+d*.031,5.169,z-.413+.025*j),(.047,.007,.011), seated=True)
                    box(g.LAMP,g.AMBER,(cx+d*.031,5.17,z-.327),(.038,.006,.007))
    seat={"FLIGHT":1,"NAV":2,"ENG":3}[role]
    label(g,f"S/R {seat:02}",(x,4.825,z+.402),X,Y,.041)


def console(g, variant):
    """Flight guidance eyebrow, trim wheels and two auxiliary stations."""
    box, tube = g.box, g.tube
    metal, carbon = g.METAL, g.CARBON
    dark = "26323c"
    # The glareshield is entirely below the old sill line. The four primary
    # LCDs keep their original dimensions, handedness and pilot sight lines.
    box(carbon, RUBBER,(0,5.146,-19.99),(2.137,.096,.169),cut=.37,bevel=.017)
    box(carbon,dark,(0,5.144,-19.903),(2.042,.075,.018))
    label(g,"-".join(g.REGISTRY[variant].split()),(0,5.145,-19.889),X,Y,.047)
    for s in (-1,1):
        for j in range(3):
            x=s*(.22+j*.251)
            tube(metal,g.STEEL,(x,5.142,-19.917),(x,5.142,-19.875),.033,.029,count=10)
            tube(carbon,SLATE,(x,5.142,-19.879),(x,5.142,-19.853),.025,count=10)
            box(g.LAMP,g.ICE,(x+s*.006,5.154,-19.852),(.006,.015,.003))
            u=x+s*.108
            box(carbon,RUBBER,(u,5.144,-19.889),(.126,.053,.019))
            for k in range(4):
                cx=u+s*(k-1.5)*.026
                box(carbon,SLATE,(cx,5.14,-19.873),(.021,.036,.016))
                box(g.LAMP,g.TEAL if (k+j)%3 else g.AMBER,
                    (cx,5.149,-19.862),(.013,.006,.003))
        for j in range(5):
            box(carbon,g.accent if j==0 else SLATE,
                (s*(.923+j*.021),5.137,-19.883),(.016,.054,.026))
        box(metal,g.STEEL,(s*1.064,4.928,-19.984),(.067,.351,.16),cut=.27)
        for j in range(4):
            box(carbon,SLATE,(s*1.065,4.806+j*.072,-19.891),(.047,.052,.036))
        # Twin low quadrants. Keep the eye's projection to each central
        # instrument clear, even while sliding past the right armrest.
        for j in range(6):
            x=s*(.595+j*.065)
            box(carbon,RUBBER,(x,4.842,-19.452),(.048,.038,.084),cut=.43,bevel=.007, covered=True)
            box(g.LAMP,g.AMBER if j==0 else g.TEAL,(x,4.864,-19.45),(.009,.004,.051))
        box(carbon,SLATE,(s*.767,4.811,-19.251),(.38,.04,.112),cut=.24)
        for j in range(5):
            box(carbon,RUBBER,(s*(.625+j*.071),4.84,-19.251),(.059,.041,.076),cut=.16, seated=True)
        label(g,"AUX" if s>0 else "RCS",(s*.765,4.775,-19.123),X,Y,.049)
        # Recessed navigator workstations. Seam seals and bezel buttons
        # stand proud of each display, not over it.
        box(carbon,RUBBER,(s*2.808,5.271,-18.888),(2.701,.069,.172),cut=.3,bevel=.021)
        box(carbon,g.accent,(s*2.813,5.253,-18.798),(2.464,.021,.012))
        for j in range(3):
            x=s*(2.112+j*.572)
            box(carbon,RUBBER,(x,5.092,-18.853),(.557,.309,.019))
            for k in range(6):
                u=x+(k-2.5)*.081
                box(carbon,SLATE,(u,4.919,-18.824),(.057,.037,.042))
                box(g.LAMP, g.TEAL if k!=4 else g.AMBER,(u,4.925,-18.801),(.037,.008,.005))
        # Low profile trackball tray reachable from the observer seats.
        x=s*2.422
        box(metal,g.STEEL,(x,4.818,-18.647),(.841,.076,.496),cut=.24,bevel=.019)
        box(carbon,RUBBER,(x,4.867,-18.64),(.819,.06,.457),cut=.25,bevel=.012)
        for row in range(3):
            for col in range(7):
                box(carbon,SLATE if col<6 else g.accent,
                    (x+s*(col*.068-.339),4.909,-18.706+.054*row),(.059,.024,.043))
        u=x+s*.248
        tube(metal,g.STEEL,(u,4.887,-18.624),(u,4.925,-18.624),.092,count=12)
        tube(carbon,SLATE,(u,4.923,-18.624),(u,4.983,-18.624),.076,.043,count=12)
        for j in range(3):
            box(g.LAMP, g.ICE if j!=1 else g.AMBER,(u+(j-1)*.052,4.901,-18.769),(.041,.008,.013))
        # Equipment drawers for the watch officer.
        for j in range(3):
            x=s*3.901
            box(carbon,SLATE,(x,4.829+.13*j,-18.831),(.364,.121,.052),cut=.16)
            box(metal,g.STEEL,(x,4.843+.13*j,-18.786),(.216,.036,.067))
        label(g,"ECS" if s>0 else "AUX",(s*3.90,5.18,-18.823),X,Y,.061,True)
    # Recessed anti-reflection demister grids and quick turn fasteners. The
    # small recess on the centreline is a magnetic compass repeater.
    for s in (-1,1):
        x=s*.621
        box(carbon,RUBBER,(x,5.199,-20.263),(.797,.007,.224),cut=.26)
        for j in range(7):
            box(carbon,SLATE,(x,5.204,-20.353+.03*j),(.749,.006,.012), seated=True)
        for j in (1,2):
            x=s*(.141+.298*j)
            tube(metal,g.STEEL,(x,5.192,-20.086),(x,5.206,-20.086),.014,count=8)
        box(carbon,g.accent,(s*.77,5.197,-19.977),(.512,.005,.009))
        box(carbon,g.accent,(s*1.067,5.2,-20.238),(.011,.007,.284))
    box(carbon,RUBBER,(0,5.199,-20.245),(.367,.007,.261),cut=.27)
    tube(metal,g.STEEL,(0,5.2,-20.244),(0,5.207,-20.244),.114,count=24)
    tube(carbon,RUBBER,(0,5.207,-20.244),(0,5.21,-20.244),.102,count=24)
    for j in range(20):
        d = (cos(j*tau/20),0,sin(j*tau/20))
        p = g.along((0,5.212,-20.244),d,.083)
        box(g.LAMP if j%5==0 else carbon,g.AMBER if j==15 else g.STEEL,p,
            (.008,.002,.027 if j%5==0 else .012),(g.cross(Y,d),Y,d))
    g.face(g.LAMP,g.AMBER,[(-.019,5.212,-20.221),(.019,5.212,-20.221),(0,5.212,-20.31)],Y)


def chevron(g, mat, color, p, direction, w):
    """Two coplanar strips sharing a single mitre, no overlapping diagonals."""
    for s in (-1,1):
        edge = g.mul(g.cross(Y,direction),w*s)
        points = [g.along(g.along(p,direction,w*d),edge,x)
                  for d,x in ((.35,0),(.11,0),(-.48,1),(-.24,1))]
        g.face(mat,color,points,Y)


def socket(g, p, normal, radius):
    """Turned countersink with a dark hex drive, seated in the panel."""
    head = g.along(p, normal, .15*radius)
    g.tube(g.METAL, g.STEEL, g.along(p, normal, -.06*radius), head,
           radius, .79*radius, count=6, seated=True)
    tangent = g.unit(g.cross(normal, Z if abs(normal[1]) > .95 else Y))
    bitangent = g.cross(normal, tangent)
    centre = g.along(head, normal, .03*radius)
    drive = [g.along(g.along(centre, tangent, radius*.36*cos(tau*i/6)),
                     bitangent, radius*.36*sin(tau*i/6)) for i in range(6)]
    g.face(g.CARBON, RUBBER, drive, normal)


def captive(g, p, size=.009):
    """Flush hex drive in a stepped washer on an upward-facing panel."""
    # The washer is countersunk. Leave its buried faces out of the batch.
    for h, radius, count, mat, finish in (
        (.0006, 1.32, 8, g.CARBON, "101820"),
        (.0015, 1., 8, g.METAL, g.STEEL),
        (.0023, .48, 6, g.CARBON, RUBBER),
    ):
        ring = [(p[0]+radius*size*cos(tau*i/count), p[1]+h,
                 p[2]+radius*size*sin(tau*i/count)) for i in range(count)]
        g.face(mat,finish,ring,Y)


def pedestal(g):
    """Centre multifunction display, side switch housings and pedal well.

    As in voyage/console.rs, the centre LCD sits at (0,4.83,-19.58),
    760 x 440 mm. All trim is outside the active rectangle. The forward
    lip is low so the bottom line of each upright display stays visible.
    """
    box,tube=g.box,g.tube
    metal,carbon=g.METAL,g.CARBON
    graphite,black = g.GRAPHITE,g.BLACK
    # Cast base, machined retaining frame and rubber seal. The top of the
    # non-emissive backing is 2 mm below the glass, even at the corners.
    box(carbon,black,(0,4.757,-19.58),(.914,.09,.586),cut=.21,bevel=.008)
    box(metal,"778792",(0,4.801,-19.58),(.866,.031,.532),cut=.112,bevel=.005)
    box(carbon,"29343e",(0,4.816,-19.58),(.848,.015,.516),cut=.102,bevel=.004)
    box(carbon,"0c1219",(0,4.824,-19.58),(.791,.008,.466),cut=.036,bevel=.002)
    # Floating heel rests attached to a common rudder axle. The toe plates
    # angle forward to clear the display and expose the brake return rods.
    box(carbon,black,(0,4.754,-19.213),(.706,.044,.227),cut=.35)
    tube(metal,g.STEEL,(-.338,4.795,-19.168),(.338,4.795,-19.168),.016,count=10)
    for s in (-1,1):
        for z in (-19.786,-19.58,-19.374):
            captive(g,(s*.409,4.8235,z),.008)
        # Removable side covers flank the sealed LCD.
        x=s*.484
        box(carbon,RUBBER,(x,4.781,-19.562),(.112,.068,.543),cut=.31,bevel=.006)
        box(metal,"67737e",(x,4.806,-19.583),(.083,.025,.426),cut=.43,bevel=.005)
        box(carbon,black,(x,4.819,-19.583),(.065,.005,.351),cut=.5)
        for j in range(9):
            box(carbon,SLATE,(x,4.822,-19.713+j*.032),(.057,.012,.012))
        for z in (-19.775,-19.391):
            captive(g,(x,4.8185,z),.008)
        # Trim the switch mounting pad to follow the lowest point of the
        # moving caps. The guard bars sit in their 14 mm lateral gaps.
        x=s*.758
        box(carbon,"33404c",(x,4.815,-19.427),(.453,.062,.171),cut=.21,bevel=.007)
        box(metal,"929ba2",(x,4.846,-19.44),(.435,.021,.136),cut=.21,bevel=.004)
        box(carbon,black,(x,4.854,-19.442),(.407,.018,.11),cut=.13)
        for j in range(7):
            u=s*(.5625+.065*j)
            # A raised pair of guards protects the route and lift switches.
            guard=s>0 and j in (1,3)
            h=.048 if guard else .023
            box(carbon,OCHRE if guard else graphite,(u,4.855+h*.5,-19.438),
                (.009,h,.092),cut=.55,bevel=.002, seated=True)
        for u in (.559,.964):
            for z in (-19.495,-19.384):
                captive(g,(s*u,4.8565,z),.0055)
        # The original display and live overlay on each horizontal console
        # have only 1.5 mm separation. The gasket wraps the glass on four sides.
        for d in (-1,1):
            box(carbon,black,(s*.767+d*.176,4.796,-19.647),(.017,.011,.212))
            box(carbon,black,(s*.767,4.796,-19.647+d*.106),(.338,.011,.013))
            for z in (-19.742,-19.552):
                captive(g,(s*.767+d*.197,4.793,z),.0075)
        box(carbon,"26323c",(s*.767,4.796,-19.783),(.33,.009,.038),cut=.32, seated=True)
        label(g,"02 / SYS" if s>0 else "01 / LOG",(s*.767,4.802,-19.783),X,FORE,.029)
        for d in (-1,1):
            box(metal,g.STEEL,(s*.767+d*.128,4.801,-19.783),(.05,.005,.004))
        # A recessed cable trough below the window ledge encloses the loom
        # at the junction of the centre and observer stations.
        x=s*1.219
        box(carbon,"26313a",(x,4.763,-19.41),(.484,.093,.921),cut=.25,bevel=.014)
        box(carbon,RUBBER,(x,4.809,-19.405),(.274,.023,.804),cut=.18)
        for j in range(3):
            u=x+(j-1)*.069
            tube(carbon,SLATE if j==1 else LEATHER,(u,4.818,-19.805),
                 (u,4.818,-19.004),.027,count=8)
            for z in (-19.724,-19.194):
                tube(metal,"75808c",(u,4.818,z-.02),(u,4.818,z+.02),.031,count=8)
        for z in (-19.772,-19.24,-19.054):
            box(carbon,graphite,(x,4.825,z),(.356,.064,.044),cut=.39,bevel=.005)
            for d in (-1,1):
                captive(g,(x+.149*d,4.857,z),.008)
        # Heel, toe pad, folded flanges and replaceable transverse treads.
        x=s*.179
        up=(0,.8,-.6)
        n=(0,.6,.8)
        axes=(X,n,up)
        ref=(x,4.85,-19.213)
        def pedal(u,v,h):
            return g.along(g.along(g.along(ref,X,u),up,v),n,h)
        box(metal,"69747c",ref,(.173,.035,.18),axes,.38,.006)
        box(carbon,RUBBER,pedal(0,0,.018),(.152,.014,.151),axes,.35,.004)
        for j in range(5):
            box(carbon,LEATHER,pedal(0,(j-2)*.027,.028),(.117,.012,.014),axes, seated=True)
        for d in (-1,1):
            u=x+d*.092
            tube(metal,g.STEEL,(u-.012,4.795,-19.168),(u+.012,4.795,-19.168),
                 .027,count=10)
            tube(carbon,RUBBER,(u,4.782,-19.294),pedal(d*.069,.051,-.022),.014)
        box(carbon,SLATE,(s*.295,4.779,-19.168),(.034,.074,.069),cut=.26, seated=True)
        box(carbon,g.accent,(s*.295,4.816,-19.168),(.024,.005,.035))
    box(carbon,"26323c",(0,4.792,-19.262),(.15,.051,.082),cut=.3,bevel=.006)
    label(g,"YAW",(0,4.819,-19.262),X,FORE,.032)
    for s in (-1,1):
        chevron(g,carbon,IVORY,(s*.052,4.819,-19.262),g.mul(X,s),.011)


def shroud(g):
    """Anti-glare brow and demister ducts under the windscreen."""
    box=g.box
    # Hand-stitched front return, with the seam rolling away from the
    # driver. Keep every new part below the existing compass retainer.
    box(g.CARBON,"222930",(0,5.187,-19.931),(2.013,.027,.071),cut=.43,bevel=.011)
    for s in (-1,1):
        for j in range(40):
            x=s*(.018+j*.024)
            g.face(g.CARBON,"887b6b",[(x+u,5.2014,-19.921+v)
                   for u,v in ((-.007,-.0017),(.007,-.0017),(.007,.0017),(-.007,.0017))],Y)
        # Satin caps clamp the upholstery to the airframe.
        x=s*1.009
        box(g.METAL,"8c959d",(x,5.185,-19.947),(.043,.036,.099),cut=.45,bevel=.004)
        captive(g,(x,5.203,-19.946),.008)
        # Fine rails hold the curved vanes in the demister recess.
        for dx in (-.336,-.118,.118,.336):
            box(g.CARBON,"444f57",(s*.621+dx,5.207,-20.263),(.009,.008,.213))
        for j in range(2):
            x=s*(.134+j*.904)
            box(g.CARBON,RUBBER,(x,5.2,-20.089),(.081,.009,.059),cut=.44, seated=True)
            captive(g,(x,5.2045,-20.089),.013)
        for j in range(2):
            x=s*(.583+j*.439)
            # Recessed vertical LCD retainers, in the clear strips between
            # instruments. Nothing projects onto their active area.
            centre=(x,4.94,-19.896)
            n,up=g.unit((0,.341,.94)),g.unit((0,.94,-.341))
            box(g.CARBON,"29333b",centre,(.026,.044,.277),(X,n,up),.44,.004)
            for h in (-.106,.106):
                socket(g,g.along(g.along(centre,up,h),n,.022),n,.009)


def bridge(g,variant):
    box,tube = g.box,g.tube
    carbon,metal = g.CARBON,g.METAL
    # Roof services are behind the pilot and above the free standing volume.
    # The long oval hand grips are deliberately offset from the ceiling ducts.
    for s in (-1,1):
        sill,roof=g.voyage_bow.window_rails(s)
        for j in range(len(sill)-1):
            g.voyage_bow.pressure_window(g,s,j,sill[j],sill[j+1],roof[j+1],roof[j],inside=True)
        for j in range(3):
            z=-15.742-1.21*j
            x=s*.554
            box(metal,g.STEEL,(x,6.635,z),(.476,.054,1.13),(X,DOWN,Z),.32,.012)
            box(carbon,RUBBER,(x,6.598,z),(.368,.029,.792),(X,DOWN,Z),.35)
            for k in range(8):
                box(carbon,SLATE,(x,6.576,z+(k-3.5)*.082),(.325,.027,.029), covered=True)
            for d in (-1,1):
                box(carbon,SLATE,(s*.876,6.612,z+d*.531),(.123,.094,.048), covered=True)
        for j in range(4):
            z=-15.681-.842*j
            for u in (1.29,4.456):
                box(metal,g.NICKEL,(s*u,6.591,z),(.097,.058,.214),cut=.21)
        for j in range(2):
            z=-16.111-1.732*j
            bend(g,metal,WEB,.033,[(s*4.981,6.631,z+.634),(s*4.941,6.412,z+.57),
                 (s*4.91,6.376,z+.452),(s*4.91,6.376,z-.452),
                 (s*4.941,6.412,z-.57),(s*4.981,6.631,z-.634)])
        # Window sill stowage. Leave the wraparound canopy completely bare
        # above the padded rail, even on the countermeasure-equipped variant.
        axes=(Z,g.mul(X,-s),Y)
        box(carbon,RUBBER,(s*5.231,4.929,-16.973),(3.551,.65,.463),axes,.16,.029)
        box(carbon,SLATE,(s*5.2,5.187,-16.973),(3.59,.709,.112),axes,.19,.014)
        for j in range(3):
            z=-15.827-1.138*j
            box(g.HULL,g.light,(s*4.895,4.908,z),(1.087,.06,.329),axes,.29,.017)
            box(carbon,RUBBER,(s*4.849,4.937,z),(.376,.048,.081),axes,.22)
            tube(metal,g.NICKEL,(s*4.818,4.953,z-.143),(s*4.818,4.953,z+.143),.017)
        box(g.LAMP,g.TEAL,(s*4.841,5.174,-16.977),(.011,.013,2.823))
        tube(metal,g.STEEL,(s*5.493,5.241,-18.691),(s*5.493,5.241,-15.276),.037)
        # Pressure jamb, hatch dogs, illuminated emergency track and lockers.
        box(carbon,RUBBER,(s*1.271,5.657,-14.346),(.085,1.834,1.138))
        box(g.HULL,g.light,(s*1.249,5.657,-14.346),(1.06,.115,1.694),axes,.32,.026)
        box(carbon,SLATE,(s*1.188,5.733,-14.342),(.796,.031,.347),axes,.25,.008)
        label(g,"EXIT" if s>0 else "LIFT",(s*1.166,5.746,-14.342),
              g.mul(Z,s),Y,.146,True)
        for z in (-14.951,-13.669):
            for j in range(3):
                box(metal,g.NICKEL,(s*1.23,4.948+.623*j,z),(.089,.229,.163),cut=.3)
        for j in range(3):
            x=s*(2.078+1.227*j)
            for side in (-1,1):
                box(carbon,SLATE,(x+side*.467,5.555,-15.214),(.093,.087,.042))
            box(carbon,g.accent,(x,4.887,-15.205),(.897,.043,.028))
        for x in (1.397,2.69,3.91):
            tube(metal,g.NICKEL,(s*x,4.811,-15.181),(s*x,6.447,-15.181),.021)
        # Wear rails and anchor plates for each seat. Raised strips are
        # under 24 mm to keep the aisle flat.
        for x,z in ((2.418,-17.842),(0,-18.68)):
            for a in ((s,) if not x else (-1,1)):
                u=s*x+a*.373
                box(carbon,RUBBER,(u,4.715,z),(.164,.013,1.36),cut=.24)
                box(metal,g.STEEL,(u,4.721,z),(.083,.011,1.227),cut=.27)
                for d in (-1,1):
                    tube(carbon,SLATE,(u,4.722,z+d*.55),(u,4.732,z+d*.55),.028,count=6)
        for j in range(4):
            z=-15.76-.533*j
            box(carbon,g.accent,(s*.968,4.713,z),(.027,.003,.479))
        for j in range(8):
            x=s*(1.395+j*.447)
            box(carbon,SLATE,(x,4.715,-15.46),(.311,.006,.041))
    # High-contrast labels face the direction of travel on both approaches.
    for z in (-13.853,-14.133):
        chevron(g,carbon,IVORY,(0,4.704,z),FORE,.213)
    label(g,"BRIDGE",(0,4.706,-14.631),X,FORE,.193)
    label(g,"CREW / AIRLOCK",(0,4.715,-15.743),LEFT,Z,.151)
    for z in (-16.197,-16.48):
        chevron(g,carbon,OCHRE,(0,4.715,z),Z,.184)
    # One continuous cooling manifold with isolation collars over the aisle.
    for u,c,r in ((0,SLATE,.041),(-.143,g.COPPER,.027),(.143,g.NICKEL,.029)):
        tube(metal,c,(u,6.611,-18.789),(u,6.611,-15.036),r)
    for j in range(6):
        box(carbon,SLATE,(0,6.614,-15.151-j*.696),(.455,.102,.055),cut=.24, covered=True)


def bottle(g, x, z, bottom, color, r=.079, height=.736):
    """Banded composite cylinder, tapered shoulder, valve and lock collar."""
    neck=bottom+height
    def band(mat,c,y0,y1,a,b=None):
        g.tube(mat,c,(x,y0,z),(x,y1,z),r*a,r*(b if b is not None else a),count=10)
    band(g.CARBON,color,bottom,neck-.093,1)
    band(g.CARBON,color,neck-.093,neck-.044,1,.51)
    band(g.METAL,g.NICKEL,neck-.044,neck,.44)
    band(g.CARBON,RUBBER,bottom-.018,bottom+.04,1.034)
    for f in (.21,.69):
        y=bottom+f*height
        band(g.METAL,g.STEEL,y,y+.036,1.076)
    band(g.CARBON,IVORY,neck-.153,neck-.122,1.022)
    g.box(g.CARBON,RED,(x,neck+.013,z),(.113,.029,.046),cut=.34)


def service_bay(g,variant,x,s,index):
    """A shallow equipment rack on each side of the lower pressure tube."""
    box,tube=g.box,g.tube
    n=g.mul(Z,-s)
    right=g.mul(X,-s)
    axes=(X,n,Y)
    def p(u,y,d):
        return (x-s*u,y,-12+s*d)
    carbon,metal=g.CARBON,g.METAL
    box(carbon,RUBBER,p(0,-1.259,1.096),(.91,.048,1.269),axes,.21,.012)
    kind=("RCS","CARGO","DECOY","ASSAY")[variant]
    if index==0:
        title="MED / O2"
        # Rescue bottle and a sealed medical case with a red retaining clasp.
        bottle(g,*p(.307,0,1.117)[::2],-1.674,RED)
        box(carbon,"dad8c9",p(-.124,-1.25,1.068),(.512,.067,.64),axes,.29,.016)
        for w,h in ((.264,.081),(.081,.265)):
            box(carbon,"397969",p(-.125,-1.211,1.035-w*.01), (w,h,.012))
        for u in (-.301,.048):
            box(metal,g.STEEL,p(u,-1.526,1.028),(.081,.031,.093),axes,.21)
    elif index==1:
        title="CABIN / O2"
        for u,c in ((-.255,IVORY),(0,"84a4ab"),(.255,IVORY)):
            bottle(g,*p(u,0,1.116)[::2],-1.694,c)
        tube(metal,g.COPPER,p(-.36,-.83,1.073),p(.36,-.83,1.073),.021)
        for u in (-.255,0,.255):
            tube(metal,g.STEEL,p(u,-.831,1.073),p(u,-.949,1.073),.015, seated=True)
    elif index==2:
        title="POWER / A"
        for j in range(3):
            u=(j-1)*.247
            box(carbon,SLATE,p(u,-1.121,1.063),(.219,.041,.447),axes,.22,.008)
            for k in range(4):
                y=-.985-k*.089
                box(carbon,RUBBER,p(u,y,1.042),(.171,.042,.065))
                box(g.LAMP,g.TEAL if (j+k)%3 else g.AMBER,p(u+.049,y,1.018),(.036,.021,.007))
                box(carbon,RED if j==2 and k==3 else IVORY,p(u-.026,y,1.019),(.047,.038,.026))
            for k,c in enumerate((SLATE,g.COPPER,RUBBER)):
                d=u+.042*(k-1)
                bend(g,carbon,c,.014,[p(d,-1.318,1.067),p(d,-1.436,1.045),
                     p(d+.046,-1.53,1.045),p(d+.046,-1.676,1.091)])
    else:
        title=kind
        if variant in (0,2):
            # Separate quick-release countermeasure cassettes. Tactical
            # variants carry a second slim magazine instead of the recorder.
            for j in range(3+variant):
                u=-.328+j*.164
                box(metal,g.STEEL,p(u,-1.249,1.065),(.146,.064,.699),axes,.32,.017)
                box(carbon,g.accent,p(u,-1.06,1.032),(.114,.071,.017))
                box(carbon,SLATE,p(u,-1.521,1.031),(.076,.019,.05))
            if variant==0:
                box(carbon,RED,p(.247,-1.25,1.059),(.267,.059,.694),axes,.27,.011)
                label(g,"FDR",p(.251,-1.249,1.026),right,Y,.078)
        elif variant==1:
            box(carbon,WEB,p(0,-1.253,1.068),(.746,.067,.637),axes,.27,.018)
            for u in (-.252,.252):
                box(carbon,RUBBER,p(u,-1.253,1.028),(.072,.632,.023))
                box(metal,g.NICKEL,p(u,-1.237,1.019),(.092,.097,.024))
            g.sticker(p(0,-1.13,1.032),right,DOWN,.326,.154,15,n)
        else:
            for u in (-.256,0,.256):
                for j in range(3):
                    y=-1.014-j*.245
                    tube(metal,g.STEEL,p(u,y,1.124),p(u,y,1.038),.102,count=12)
                    tube(carbon,g.accent,p(u,y,1.036),p(u,y,1.018),.073,count=10)
    box(carbon,"26323c",p(0,-.741,1.057),(.789,.041,.147),axes,.21)
    label(g,title,p(0,-.741,1.032),right,Y,.084,True)
    for u in (-.282,.282):
        box(metal,g.NICKEL,p(u,-1.773,1.052),(.219,.053,.051))
    box(carbon,g.accent,p(0,-1.846,1.064),(.597,.032,.018))


def gallery(g,variant):
    box,tube = g.box,g.tube
    metal,carbon=g.METAL,g.CARBON
    # The blue path leads inboard, the warm path leads back to the pad.
    # Keep the bottom of each header above the EVA helmet envelope.
    for x,side,text,color in ((1.716,1,"01 / BRIDGE",g.TEAL),(8.708,-1,"02 / AIRLOCK",g.AMBER)):
        normal=g.mul(X,side)
        right=g.mul(Z,-side)
        box(metal,g.NICKEL,(x,-.498,-12.),(1.751,.09,.385),(Z,normal,Y),.29,.018)
        box(carbon,"26323c",(x+side*.054,-.49,-12.),(1.688,.032,.299),(Z,normal,Y),.27)
        label(g,text,(x+side*.074,-.48,-12.),right,Y,.155,True)
        box(g.CABIN_LIGHTS,color,(x+side*.077,-.622,-12.),(.017,.016,1.412))
    for j in range(6):
        x=2.13+1.229*j
        for s in (-1,1):
            for k in range(3):
                box(carbon,SLATE,(x+(k-1)*.253,-.321,-12+s*.51),(.219,.076,.121),cut=.26)
            # Ceiling fluid and air pipe clamps with paired split boots.
            for z,y,r in ((1.096,-.361,.096),(.946,-.327,.049)):
                tube(carbon,RUBBER,(x-.039,y,-12+s*z),(x+.039,y,-12+s*z),r)
            box(carbon,SLATE,(x,-.248,-12+s*1.043),(.076,.181,.271), covered=True)
            # Leave the live instrument pages and handles exposed. Dress the
            # remaining locker fronts with the ship's assigned task equipment.
            bay={(1,1):1,(2,-1):2,(3,1):3,(5,-1):0}.get((j,s))
            if bay is not None:
                service_bay(g,variant,x,s,bay)
            else:
                for u in (-.431,.431):
                    box(metal,g.STEEL,(x+u,-1.17,-12+s*1.101),(.042,.902,.102))
                box(carbon,"26323c",(x,-.702,-12+s*1.115),(.807,.142,.085))
                code="SYS" if (j+s)%3==0 else "KIT"
                label(g,f"{code} / {j+1:02}",(x,-.702,-12+s*1.067),g.mul(X,-s),Y,.078)
                if (j+s)%3==0:
                    for k in range(3):
                        u=x+(k-1)*.167
                        tube(metal,g.STEEL,(u,-1.753,-12+s*1.153),(u,-1.753,-12+s*1.078),.052)
                        tube(carbon,SLATE,(u,-1.753,-12+s*1.078),(u,-1.753,-12+s*1.048),.041)
            # Flexible luminous edge and low-inertia deck hold-downs.
            box(g.LAMP,g.AMBER if s<0 else g.TEAL,(x,-2.649,-12+s*.627),(1.068,.006,.012))
            for side in (-1,1):
                tube(metal,g.NICKEL,(x+side*.479,-2.654,-12+s*.491),
                     (x+side*.479,-2.646,-12+s*.491),.032,count=6)
        if j in (0,2,4):
            chevron(g,carbon,IVORY,(x+.357,-2.648,-11.68),LEFT,.142)
            chevron(g,carbon,OCHRE,(x-.357,-2.648,-12.32),X,.142)
    # Rib shoes at each pressure boundary and banded overhead cable looms.
    for x in (1.659,4.588,8.772):
        for s in (-1,1):
            z=-12+s*1.117
            box(metal,g.STEEL,(x,-1.499,z),(.125,2.296,.151),cut=.27)
            box(carbon,SLATE,(x,-1.485,z-s*.069),(.091,2.077,.026),cut=.14)
            for y in (-2.326,-.673):
                box(carbon,g.accent,(x,y,z-s*.033),(.16,.108,.13),cut=.31)
            g.girder(metal,g.NICKEL,(x,-.709,z),(x,-.327,-12+s*.724),.149,.115)
            g.girder(carbon,SLATE,(x,-2.474,z),(x,-2.611,-12+s*1.081),.118,.12)
            box(g.LAMP,g.TEAL if x<7 else g.AMBER,(x,-1.489,z-s*.091),(.038,.684,.024))
    for s in (-1,1):
        tube(carbon,RUBBER,(1.592,-.337,-12+s*.61),(8.922,-.337,-12+s*.61),.032)
        tube(metal,g.NICKEL,(1.592,-.334,-12+s*.732),(8.922,-.334,-12+s*.732),.045)


def elevator(g, variant):
    box,tube=g.box,g.tube
    # Interior and exterior pressure-door hardware must both follow the leaf.
    # Keep the dogs behind the rail path when the outer floor travels up.
    for s,part in ((-1,g.DOOR_FORE),(1,g.DOOR_AFT)):
        z=-12+s*.632
        for side in (-1,1):
            axes=(Z,g.mul(X,side),Y)
            x=9.012+side*.068
            box(part,g.accent,(x,-.464,z),(1.141,.034,.067),axes)
            if side<0:
                box(part,g.STEEL,(x,-1.086,z),(.898,.071,.691),axes,.31,.018, seated=True)
                box(part,SLATE,(x-.046,-1.086,z),(.783,.052,.571),axes,.34)
                box(part,"607a84",(x-.078,-1.086,z),(.713,.026,.491),axes,.32, seated=True)
                box(part,RUBBER,(x,-1.909,z),(.792,.078,.588),axes,.36)
                for j in range(6):
                    box(part,g.STEEL,(x-.051,-2.096+.078*j,z),(.622,.052,.027),axes, seated=True)
            for d in (-1,1):
                tube(part,g.STEEL,(x,-2.406,z+d*.527),(x,-.346,z+d*.527),.023)
                for y in (-2.39,-1.487,-.58):
                    box(part,SLATE,(x+side*.027,y,z+d*.527),(.104,.052,.178),axes,.23)
                    tube(part,g.NICKEL,(x+side*.044,y,z+d*.527),
                         (x+side*.078,y,z+d*.527),.028,count=6, seated=True)
        # Moving access platform. Handrails, a toe-kick and ribbed floor
        # shoes give the open cage a visible load path down to the actuators.
        z=-12+s*1.381
        box(g.LIFT,SLATE,(10.991,-10.142,z),(2.864,.153,.103),cut=.22)
        for j in range(4):
            x=9.639+j*.898
            box(g.LIFT,g.STEEL,(x,-10.19,z),(.211,.124,.193),cut=.24,bevel=.016)
            box(g.LIFT,OCHRE,(x,-9.288,z),(.132,.214,.11),cut=.35)
        bend(g,g.LIFT,OCHRE,.037,[(12.27,-9.87,z),(12.334,-9.726,z),
             (12.334,-9.178,z),(12.234,-9.107,z),(11.968,-9.107,z),(11.898,-9.314,z)])
        for j in range(3):
            x=9.653+j*.898
            g.girder(g.LIFT,g.STEEL,(x,-10.087,z),(x+.854,-9.479,z),.033,.046)
        # Yellow tread marking faces the only accessible side of the lift.
        for j in range(6):
            box(g.LIFT,OCHRE,(12.418,-10.219,-12+s*(.094+j*.186)),(.106,.011,.097))
        # External split-jamb status lamps are mounted to the hull.
        box(g.CARBON,RUBBER,(9.279,-.638,-12+s*1.179),(.113,.688,.118))
        for j in range(4):
            box(g.LAMP,g.AMBER if j==0 else g.TEAL,
                (9.34,-.869+j*.141,-12+s*1.179),(.024,.091,.061))
    for j in range(3):
        chevron(g,g.LIFT,IVORY,(11.211+.361*j,-10.219,-12),LEFT,.313)
    # Outboard call pendant with a short relief cable. All pieces translate
    # with the lift, so the operator can reach it at either end of travel.
    box(g.LIFT,SLATE,(12.054,-9.038,-13.358),(.347,.478,.127),cut=.27,bevel=.017)
    box(g.LIFT,RUBBER,(12.054,-8.991,-13.286),(.284,.307,.036),cut=.17)
    for j,c in enumerate((RED,OCHRE,g.TEAL)):
        tube(g.LIFT,c,(12.055,-9.071+j*.086,-13.29),
             (12.055,-9.071+j*.086,-13.247),.034,count=10, seated=True)
    bend(g,g.LIFT,RUBBER,.023,[(12.043,-9.239,-13.359),(12.011,-9.424,-13.359),
        (11.921,-9.487,-13.354),(11.787,-9.433,-13.355),(11.765,-9.261,-13.369)])
    # Cabin lift controls face into the cab and travel with it. The hanging
    # looms and floor trim stay clear of the sliding shoes in the lift shaft.
    for s in (-1,1):
        for j in range(3):
            z=-12+s*(.516+.16*j)
            box(g.CAB,g.STEEL,(0,-2.652,z),(1.904,.006,.037))
        box(g.CAB,g.accent,(s*1.06,-2.651,-12.),(.029,.007,2.039))
    box(g.CAB,SLATE,(-1.287,-1.548,-11.987),(.126,.48,.534),cut=.33,bevel=.025)
    box(g.CAB,RUBBER,(-1.216,-1.548,-11.987),(.045,.394,.452))
    for j,c in enumerate((g.TEAL,g.STEEL,OCHRE)):
        z=-12+(j-1)*.131
        tube(g.CAB,c,(-1.213,-1.563,z),(-1.171,-1.563,z),.047,count=10, seated=True)
    for j in range(6):
        box(g.CAB,g.light,(-1.188,-1.426,-12+.057*(j-2.5)),(.021,.034,.038))
    # Port-side relief conduit and plain floor legend indicate the two stops
    # without attaching a static sign to a moving deck.
    tube(g.CAB,g.STEEL,(-1.279,-2.662,-11.994),(-1.279,-1.73,-11.994),.041)
    for x in (-.147,.147):
        chevron(g,g.CAB,IVORY,(x,-2.649,-12),FORE,.121)
    box(g.CARBON,"26323c",(1.428,5.632,-12),(.126,.223,.899))
    label(g,"DECK 02",(1.357,5.627,-12),Z,Y,.138,True)


def decorate(i: int, g):
    """Append the fitted cabin after carving, before boarding validation."""
    before = sum(len(b.faces) for b in g.batches)
    console(g,i)
    pedestal(g)
    shroud(g)
    chair(g,0.,-18.68,"FLIGHT",i)
    chair(g,2.418,-17.842,"ENG",i)
    chair(g,-2.418,-17.842,"NAV",i)
    bridge(g,i)
    gallery(g,i)
    elevator(g,i)
    count = (sum(len(b.faces) for b in g.batches) - before) // 3
    assert 0 < count <= 40_000, count
