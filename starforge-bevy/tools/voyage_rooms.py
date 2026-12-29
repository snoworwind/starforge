"""Outfit the common expedition deck in ship space. No extra draw calls."""
from math import cos, sin, tau

from voyage_cabin_detail import bend, label
from voyage_upholstery import coverlet, pad

X, Y, Z = (1,0,0), (0,1,0), (0,0,1)
PORT, DOWN, FORE = (-1,0,0), (0,-1,0), (0,0,-1)
RUBBER, SLATE, OCHRE = "19242c", "586775", "dc9338"
LINEN, BRICK, IVORY = "c8b8a3", "9a503e", "ede4d4"
BLUE, CYAN = "345b73", "86c6da"


# In src/voyage/rooms.rs each station is addressed by this exact glass
# centre and normal. The labels, colours and optical clearance follow it.
STATIONS = (
    (-5.95, -3., X,    "REST / SLEEP",  "WARM"),
    (-5.95, .65, X,    "CABIN / LIGHT", "WARM"),
    ( 5.95, -3., PORT, "ARCHIVE",       "ICE"),
    ( 5.95, .65, PORT, "PROBE / LAUNCH","ICE"),
    ( 0.,  10.8, FORE, "DRIVE / POWER", "AMBER"),
    ( 5.7,  8.5, FORE, "AUX / BOOST",   "AMBER"),
)


def screen_clearances():
    """A straight approach to every pixel from two metres in front.
    Allow a millimetre behind the plane of the runtime LCD."""
    for x,z,n,name,_ in STATIONS:
        dx,dz = n[0],n[2]
        u,v = x+dx*.003,z+dz*.003
        cx,cz = x+2*dx,z+2*dz
        yield name, (min(u,cx)-.25*abs(dz),-1.375,min(v,cz)-.25*abs(dx)), (
            max(u,cx)+.25*abs(dz),-1.165,max(v,cz)+.25*abs(dx))


# Left to right as seen in the room. Keep in the order of rooms::STATIONS.
KEYS = (
    ("1H", "3H", "6H", "12H", "AUT"),
    ("DAY", "NGT", "MIN", "-", "+"),
    ("ORB", "EVA", "ALL", "LOG", "MAP"),
    ("SYS", "DAT", "MAP", "ABT", "GO"),
    ("STD", "TRN", "FIN", "-", "+"),
    ("OFF", "ON", "25", "50", "MAX"),
)


def terminal(g, x, z, n, name, accent, keys):
    """Flush workstation. The live LCD in voyage occupies the central
    500 x 210 mm. Keys, legends and fasteners stay outside its aperture."""
    right = g.cross(Y,n)
    axes = right,n,Y
    def p(u,v,d):
        return g.add((x,-1.27+v,z),g.add(g.mul(right,u),g.mul(n,d)))
    box,metal,c = g.box,g.METAL,g.CARBON
    box(c,RUBBER,p(0,0,-.234),(.772,.382,.611),axes,.31,.015)
    box(metal,g.STEEL,p(0,0,-.042),(.739,.042,.583),axes,.24,.009)
    box(c,"28323b",p(0,0,-.018),(.714,.018,.558),axes,.22)
    box(c,g.BLACK,p(0,0,-.006),(.533,.012,.241),axes,.068, seated=True)
    label(g,name,p(0,.192,-.006),right,Y,.061,True)
    for s in (-1,1):
        box(g.LAMP,accent,p(s*.298,0,-.006),(.011,.009,.202),axes)
        for h in (-.206,.206):
            g.tube(metal,g.NICKEL,p(s*.291,h,-.012),p(s*.291,h,-.002),.014,count=6)
    for i,key in enumerate(keys):
        u=.104*(i-2)
        box(c,g.BLACK,p(u,-.192,-.004),(.095,.019,.073),axes,.18, seated=True)
        tone = {"GO":"306956", "ABT":"7b302a"}.get(key,"85632e" if i==4 else "364c5d")
        box(c,tone,p(u,-.187,.007),(.085,.018,.061),axes,.28,.004)
        if key=="+":
            box(g.LAMP,accent,p(u,-.187,.0166),(.023,.001,.004),axes)
            box(g.LAMP,accent,p(u,-.187,.0167),(.004,.001,.023),axes)
        else:
            label(g,key,p(u,-.187,.017),right,Y,.03 if len(key)<3 else .027,True)


def berths(g):
    """Two stacked sleep pods, restrained bedding and reading lamps."""
    b,m,c = g.box,g.METAL,g.CARBON
    front = FORE,X,Y
    b(c,RUBBER,(-7.195,-1.32,-4.07),(.139,2.66,2.85))
    b(c,g.GRAPHITE,(-6.665,-2.483,-4.07),(1.155,.352,2.78))
    fabric = g.FABRIC
    # Individual roll-up blinds ride on recessed runners, gathered at
    # the foot end so both mattresses remain visible.
    for j in range(6):
        z=-3.438-j*.042
        b(fabric,LINEN if j%2 else "ae9e86",(-6.076,-1.168,z),(.044,2.224,.043))
    for y in (-1.724,-.597):
        b(c,BRICK,(-6.041,y,-3.541),(.043,.077,.281))
    # Foot-end console riser. The two niches remain open towards the aisle.
    for z,w in ((-5.344,.151),(-2.757,.314)):
        b(g.LINER,g.skin,(-6.648,-1.325,z),(1.215,2.662,w),cut=.32,bevel=.018)
    b(c,SLATE,(-6.168,-1.247,-3.),(.751,.338,2.577),front,.23)
    for j,y in enumerate((-2.297,-1.17)):
        b(m,g.STEEL,(-6.678,y,-4.075),(1.254,.103,2.682),cut=.147,bevel=.019)
        pad(g,(-6.658,y+.125,-4.09),(1.025,.159,2.293),(X,Y,Z),LINEN,"a9977c")
        pad(g,(-6.62,y+.264,-4.962),(.786,.164,.464),(X,Y,Z),IVORY,LINEN,True,32)
        coverlet(g,y,j)
        # Head clearance extends from the pillow to the indirect reading
        # strip on the outboard side. Leave both approaches to the bunk open.
        pad(g,(-7.107,y+.613,-4.093),(1.877,.079,.585),front,"77695a","ab9c84")
        b(c,RUBBER,(-6.748,y+.961,-4.091),(.776,.091,2.235),cut=.25)
        b(c,SLATE,(-6.647,y+.907,-4.075),(.52,.027,2.066),cut=.26)
        b(g.CABIN_LIGHTS,g.WARM,(-7.022,y+.909,-4.413),(.087,.017,1.361))
        for k in range(8):
            b(c,g.DARK,(-6.658,y+.886,-4.982+k*.036),(.376,.019,.016), covered=True)
        for z in (-4.414,-3.618):
            b(m,g.STEEL,(-6.645,y+.886,z),(.425,.018,.026))
        # The foot bulkhead is at eye level when lying down. Stow the
        # emergency breathing mask in a zip pouch with a contrasting pull.
        pad(g,(-6.722,y+.572,-2.979),(.454,.141,.326),(X,FORE,Y),"854233",LINEN,count=16)
        b(fabric,RUBBER,(-6.726,y+.623,-3.057),(.384,.012,.019))
        b(m,g.NICKEL,(-6.879,y+.596,-3.073),(.028,.063,.022),cut=.4)
        b(c,g.DARK,(-6.707,y+.534,-3.051),(.257,.027,.103),(X,FORE,Y),.27)
        label(g,"O2 MASK",(-6.707,y+.534,-3.069),PORT,Y,.045)
        # Entry-side rail and return air slots under the night light.
        b(m,g.STEEL,(-7.012,y+.847,-4.46),(.045,.083,1.481),cut=.37)
        for k in range(7):
            b(c,SLATE,(-6.988,y+.844,-4.15-k*.103),(.009,.049,.052))
        b(c,BRICK,(-6.061,y-.009,-4.654),(.034,.054,.235))
        label(g,f"BERTH 0{j+1}",(-6.049,y,-4.141),FORE,Y,.067)
    # A short foldaway ladder occupies the foot-end riser. Its rails
    # sit flush with the shell so the curtain remains inside the capsule.
    for z in (-3.767,-3.432):
        b(m,SLATE,(-6.014,-1.445,z),(.056,1.904,.042),cut=.42)
        for y in (-2.221,-1.453,-.631):
            g.tube(m,g.NICKEL,(-6.087,y,z),(-5.978,y,z),.037,count=8)
    for j in range(5):
        y=-2.314+.318*j
        b(m,g.STEEL,(-6.063,y,-3.5995),(.181,.037,.335),cut=.19,bevel=.005)
        for k in range(4):
            b(c,RUBBER,(-6.096+.032*k,y+.021,-3.5995),(.021,.009,.252))
    b(g.LINER,g.light,(-6.658,-.061,-4.07),(1.23,.132,2.65),cut=.205)


def mug(g, x, y, z, color):
    g.tube(g.LINER,color,(x,y,z),(x,y+.128,z),.054,.059,count=12)
    g.tube(g.CARBON,"3e241a",(x,y+.128,z),(x,y+.129,z),.051,count=12)
    bend(g,g.METAL,g.STEEL,.009,[(x+.05,y+.102,z),(x+.098,y+.102,z),
                                  (x+.098,y+.067,z),(x+.098,y+.036,z),(x+.049,y+.036,z)])


def galley(g):
    """Cupboard bank with under-cabinet work lights and recessed dispenser."""
    b,m,c = g.box,g.METAL,g.CARBON
    front = FORE,X,Y
    b(c,RUBBER,(-6.907,-1.361,-.275),(.746,2.573,4.333))
    b(m,g.STEEL,(-6.634,-1.715,-.275),(1.206,.089,4.394),cut=.18,bevel=.016)
    b(c,"895a42",(-6.633,-1.651,-.275),(1.185,.049,4.369),cut=.18)
    for j in range(5):
        z=-1.985+j*.856
        for y,col in ((-2.18,g.skin),(-.505,IVORY)):
            b(g.LINER,col,(-6.229,y,z),(.843,.246,.796),front,.142,.022)
            b(c,RUBBER,(-6.103,y+.239,z),(.442,.052,.09),front,.37)
            b(m,g.NICKEL,(-6.064,y+.233,z),(.317,.045,.035),front)
        b(g.CABIN_LIGHTS,g.WARM,(-6.159,-.911,z),(.086,.023,.627))
    for y in (-2.16,-.505):
        b(c,g.GRAPHITE,(-6.44,y,-.275),(.298,.793,4.274))
    # A gooseneck spout over the basin, with a hose disappearing behind
    # the worktop. The counter extends under the light switch panel.
    b(m,g.NICKEL,(-6.312,-1.616,1.504),(.412,.024,.59),cut=.34)
    b(c,SLATE,(-6.312,-1.598,1.504),(.356,.017,.522),cut=.32)
    bend(g,m,g.STEEL,.023,[(-6.477,-1.641,1.19),(-6.477,-1.263,1.19),
                             (-6.413,-1.209,1.26),(-6.342,-1.209,1.419),
                             (-6.317,-1.251,1.488),(-6.317,-1.309,1.488)])
    # Magnetic induction hob and a hot-water dispenser.
    b(c,g.BLACK,(-6.116,-1.622,-1.861),(.165,.017,.691),cut=.14)
    for z in (-2.04,-1.751):
        g.tube(m,g.STEEL,(-6.13,-1.616,z),(-6.13,-1.608,z),.077,count=16)
        g.tube(c,g.DARK,(-6.13,-1.608,z),(-6.13,-1.605,z),.066,count=16)
    b(c,SLATE,(-6.238,-1.063,-.885),(.382,.275,.589),cut=.19,bevel=.027)
    b(m,g.STEEL,(-6.102,-1.294,-.885),(.099,.195,.176),cut=.35)
    b(g.LAMP,g.TEAL,(-6.044,-1.073,-.885),(.012,.038,.245))
    mug(g,-6.135,-1.626,-.885,IVORY)


def recliner(g, z, seat):
    """Forward and aft restraint seats face the port viewing blister.
    The seat pan is 56 cm above the floor. Eye point at (-2.95,-1.31,z)."""
    b,t,m,c = g.box,g.tube,g.METAL,g.CARBON
    x = -2.951
    # Locking pedestal, rails, foot bar, and telescopic seat suspension.
    for y,r,a,h,k in ((-2.583,.314,.276,.041,g.STEEL),(-2.542,.253,.162,.073,SLATE),
                      (-2.469,.087,.087,.17,g.NICKEL),(-2.358,.115,.116,.046,g.GRAPHITE),
                      (-2.307,.149,.213,.062,SLATE)):
        t(m,k,(x,y,z),(x,y+h,z),r,a,count=16)
    for s in (-1,1):
        b(m,SLATE,(x,-2.291,z+s*.231),(.632,.055,.071),cut=.48)
        b(c,RUBBER,(x,-2.251,z+s*.231),(.529,.042,.056),cut=.38)
        b(m,g.NICKEL,(x+s*.132,-2.534,z),(.151,.019,.069),cut=.21, seated=True, covered=True)
    b(c,RUBBER,(x,-2.222,z),(.718,.084,.71),cut=.46,bevel=.021)
    # Split lumbar bolster. Align each welt on the curved bucket shell.
    back = Z,(-.991,.134,0),(.134,.991,0)
    b(m,SLATE,(-2.594,-1.744,z),(.692,.119,1.008),back,.46,.039)
    b(c,RUBBER,(-2.625,-1.753,z),(.706,.148,.959),back,.46,.021)
    pad(g,(x-.031,-2.133,z),(.731,.128,.657),(X,Y,Z),"9c533d","c7926d")
    pad(g,(-2.747,-1.961,z),(.549,.165,.272),back,"804833",LINEN)
    pad(g,(-2.685,-1.656,z),(.523,.134,.403),back,BRICK,"ba815c")
    pad(g,(-2.667,-1.313,z),(.469,.194,.232),back,"6b4231",LINEN)
    for s in (-1,1):
        # Folding armrests hinge at the sides of the metal pan. Keep
        # the forward ends clear of the approach to the second seat.
        yoke = z+s*.363
        pad(g,(-2.692,-1.758,z+s*.264),(.101,.207,.582),back,
            "74412e","925539",count=16)
        t(m,g.NICKEL,(-2.754,-2.126,yoke),(-2.754,-2.126,yoke+s*.061),.102,count=12)
        t(c,RUBBER,(-2.754,-2.126,yoke+s*.054),(-2.754,-2.126,yoke+s*.076),.073,count=12)
        t(m,g.STEEL,(-2.754,-2.126,yoke+s*.074),(-2.754,-2.126,yoke+s*.082),.028,count=6)
        g.girder(m,SLATE,(-2.754,-2.128,yoke),(-2.932,-1.924,yoke),.066,.083)
        b(c,SLATE,(-3.034,-1.926,yoke),(.414,.065,.136),cut=.63,bevel=.018)
        pad(g,(-3.035,-1.881,yoke),(.418,.075,.131),(X,Y,Z),"594134",count=16)
        # Tether buckles sit on little arcs of textile webbing.
        bend(g,c,"443e34",.027,[(-2.858,-2.212,yoke),(-2.951,-2.083,yoke),
                                 (-3.017,-2.048,yoke-s*.07)])
        b(m,g.NICKEL,(-3.018,-2.043,yoke-s*.07),(.077,.054,.105),cut=.11)
        b(c,"ad3422",(-3.021,-2.009,yoke-s*.07),(.067,.017,.071),cut=.16)
    b(c,SLATE,(-2.891,-2.273,z-.392),(.418,.046,.156),(X,FORE,Y),.33,.008)
    label(g,f"SEAT 0{seat}",(-2.891,-2.271,z-.419),PORT,Y,.071,True)


def mess(g):
    """Deck-bolted dinette with an open left side facing the viewport."""
    b,t,m,c = g.box,g.tube,g.METAL,g.CARBON
    b(c,SLATE,(-3.733,-2.619,4.27),(2.662,.096,2.475),cut=.165)
    b(c,"352e28",(-3.733,-2.569,4.27),(2.597,.017,2.41),cut=.16)
    for j,z in enumerate((3.63,4.8)):
        recliner(g,z,j+1)
    # Rounded table edge, satin timber inlay, recessed cups and nav slate.
    for z in (3.571,4.549):
        t(m,g.STEEL,(-4.272,-2.587,z),(-4.272,-1.907,z),.127,.081,count=12)
        t(m,SLATE,(-4.272,-2.586,z),(-4.272,-2.502,z),.26,.17,count=12)
        t(m,g.NICKEL,(-4.272,-2.012,z),(-4.272,-1.953,z),.081,.177,count=12, seated=True)
    b(m,g.NICKEL,(-4.28,-1.916,4.06),(1.28,.108,1.8),cut=.46,bevel=.023)
    b(c,"99674a",(-4.28,-1.859,4.06),(1.217,.022,1.736),cut=.453)
    for s in (-1,1):
        b(m,"b79d78",(-4.28+s*.469,-1.846,4.06),(.011,.004,1.357))
        z=4.06+s*.502
        t(m,g.STEEL,(-3.969,-1.85,z),(-3.969,-1.838,z),.083,count=16)
        t(c,RUBBER,(-3.969,-1.838,z),(-3.969,-1.835,z),.075,count=16)
        mug(g,-3.969,-1.835,z,BRICK if s<0 else IVORY)
    # Printed tide marks are inlaid under the polycarbonate surface.
    for j in range(21):
        w=.061 if j%5==0 else .027
        b(m,"b79d78",(-4.736+w*.5,-1.846,3.513+j*.055),(w,.003,.006))
    b(c,g.DARK,(-4.135,-1.829,4.042),(.26,.033,.409),cut=.184,bevel=.011)
    g.sticker((-4.135,-1.81,4.042),Z,X,.366,.221,1,Y,g.DISPLAY)
    b(m,g.NICKEL,(-4.17,-1.837,4.334),(.228,.018,.016),cut=.45)
    b(c,BRICK,(-4.07,-1.834,4.334),(.055,.024,.018),cut=.45)


def nursery(g):
    """A shallow hydroponic rack sits over the table,
    with overlapping folded leaves and a warm, dimmable grow light."""
    b,m,c = g.box,g.METAL,g.CARBON
    b(c,RUBBER,(-4.22,-.847,5.526),(1.936,.238,1.177),(X,FORE,Y),.16,.026)
    for s in (-1,1):
        b(m,g.STEEL,(-4.22+s*.876,-.847,5.493),(.095,1.079,.297),cut=.38)
    b(g.LINER,IVORY,(-4.22,-.351,5.465),(1.794,.144,.387),cut=.38,bevel=.029)
    b(g.CABIN_LIGHTS,g.WARM,(-4.22,-.435,5.391),(1.592,.023,.163))
    b(g.LINER,g.skin,(-4.22,-1.302,5.457),(1.784,.267,.39),cut=.17,bevel=.016)
    b(c,SLATE,(-4.22,-1.293,5.25),(1.563,.056,.166),(X,FORE,Y),.26)
    label(g,"01 / HYDROPONICS",(-4.22,-1.29,5.217),PORT,Y,.094,True)
    for i in range(6):
        x=-4.94+i*.29
        base=(x,-1.131,5.419)
        g.tube(c,RUBBER,(x,-1.183,5.419),base,.101,.11,count=10)
        for j in range(9):
            a=(i*3+j)*2.39996
            h=.241+.032*j+.043*cos(i*7+j)
            r=.208-.015*j
            axis=(cos(a),0,sin(a))
            side=g.cross(axis,Y)
            mid=g.along(g.along(base,axis,.52*r),Y,h*.74)
            tip=g.along(g.along(base,axis,r),Y,h)
            for d in (-1,1):
                edge=g.along(g.along(mid,side,d*.054),Y,-.019)
                color=("6d985a","9caf57","628f49")[(i+j)%3]
                for pts in ([base,mid,edge],[mid,tip,edge]):
                    g.face(c,color,pts,Y)
                    g.face(c,"456839",pts,DOWN)


def lockers(g, side):
    """Personal stowage in the habitat and sealed suits in the sample lab."""
    b,m,c = g.box,g.METAL,g.CARBON
    normal,right = g.mul(X,-side),g.mul(Z,side)
    front = right,normal,Y
    b(c,g.DARK,(6.745*side,-1.337,-6.333),(1.062,2.653,1.703))
    for j in range(3):
        z=-6.879+j*.547
        b(g.LINER,g.skin if j!=1 else g.light,(6.152*side,-1.374,z),(.539,.203,2.36),front,.34,.022)
        b(c,SLATE,(6.045*side,-.674,z),(.397,.036,.26),front,.21)
        label(g,f"{'EVA' if side>0 else 'CAB'} 0{j+1}",(6.022*side,-.658,z),right,Y,.075)
        b(c,RUBBER,(6.046*side,-1.502,z),(.112,.031,.558),front,.37)
        bend(g,m,g.STEEL,.018,[(6.048*side,-1.327,z),(5.985*side,-1.353,z),
                             (5.985*side,-1.651,z),(6.048*side,-1.677,z)])
        for k in range(4):
            b(c,g.GRAPHITE,(6.047*side,-2.332+.055*k,z),(.346,.022,.021),front)


def archive(g):
    """Instrument bench with cored sample carriers and a vertical assay head."""
    b,t,m,c = g.box,g.tube,g.METAL,g.CARBON
    front = Z,PORT,Y
    b(c,RUBBER,(6.778,-1.328,-3.49),(.931,2.63,3.869))
    b(m,g.STEEL,(6.615,-1.661,-3.49),(1.227,.099,3.919),cut=.081,bevel=.022)
    b(g.LINER,g.skin,(6.611,-.374,-3.49),(1.163,.558,3.897),cut=.131,bevel=.03)
    for j in range(4):
        z=-4.934+j*.962
        b(c,BLUE,(6.23,-2.148,z),(.94,.31,.891),front,.18,.024, seated=True)
        b(m,g.STEEL,(6.064,-2.013,z),(.764,.055,.436),front,.13,.021)
        b(c,g.DARK,(6.028,-1.936,z),(.519,.033,.088),front,.23)
        label(g,f"CRYO  /  0{j+1}",(6.031,-2.084,z),Z,Y,.062)
        for s in (-1,1):
            t(m,g.STEEL,(6.046,-1.938,z+s*.299),(6.003,-1.938,z+s*.299),.033,count=6)
            b(c,g.DARK,(6.081,-2.351,z+s*.297),(.226,.063,.131),front,.16)
            b(m,g.NICKEL,(6.021,-2.345,z+s*.297),(.134,.103,.068),front,.31)
        b(c,SLATE,(6.084,-2.357,z),(.267,.076,.087),front,.38)
        for k in range(4):
            b(g.LAMP,g.TEAL,(6.041,-2.354,z+(k-1.5)*.056),(.043,.015,.011),front)
        b(g.CABIN_LIGHTS,g.ICE,(6.123,-.66,z),(.122,.028,.847))
    b(c,RUBBER,(6.029,-.405,-3.49),(2.727,.027,.227),front,.28)
    label(g,"02   /   SAMPLE  VAULT",(6.012,-.39,-3.49),Z,Y,.143,True)
    # Separate the radiating pressure caps from the drawer latches.
    for j in range(6):
        z=-4.653+j*.473
        b(m,g.STEEL,(6.262,-.904,z),(.124,.417,.352),cut=.23)
        for k in range(4):
            b(c,RUBBER,(6.193,-.828-k*.058,z),(.021,.035,.259))
    # Specimens sealed between bright machined collars with witness stripes.
    for j in range(6):
        z=-5.176+j*.231
        for y0,y1,r,mat,col in (
            (-1.612,-1.55,.096,m,g.STEEL),(-1.55,-1.267,.081,c,IVORY),
            (-1.268,-1.229,.095,c,(OCHRE,BLUE,BRICK)[j%3]),
            (-1.23,-1.176,.089,m,g.STEEL)):
            t(mat,col,(6.17,y0,z),(6.17,y1,z),r,count=10,cap=True)
        # The cap lugs and split seals key each sample to its vial.
        for s in (-1,1):
            b(m,SLATE,(6.103,-1.208,z+.066*s),(.041,.096,.038),cut=.31)
        t(m,g.NICKEL,(6.17,-1.333,z),(6.17,-1.315,z),.083,count=10,cap=False)
        b(c,RUBBER,(6.089,-1.37,z),(.014,.083,.097))
        label(g,f"{j+1:02}",(6.078,-1.363,z),Z,Y,.055)
    b(c,g.GRAPHITE,(6.13,-1.482,-4.598),(.09,.053,1.559))
    for z in (-5.368,-3.843):
        b(m,g.STEEL,(6.153,-1.542,z),(.131,.166,.041))
    z=-1.982
    for y0,y1,r,mat,col in (
        (-1.61,-1.525,.157,m,g.STEEL),(-1.526,-1.481,.113,c,BLUE),
        (-1.343,-1.228,.078,m,g.STEEL),(-1.231,-1.203,.136,g.LAMP,CYAN),
        (-1.204,-.932,.142,c,IVORY),(-.935,-.614,.077,m,g.STEEL)):
        t(mat,col,(6.217,y0,z),(6.217,y1,z),r,count=12)


def probes(g):
    """Rack of folded survey probes with exposed sensor and launch rails."""
    b,t,m,c = g.box,g.tube,g.METAL,g.CARBON
    b(c,RUBBER,(7.053,-1.326,.21),(.487,2.653,3.407))
    b(c,BLUE,(6.584,-1.33,.65),(1.071,2.616,1.019),cut=.22)
    b(c,SLATE,(6.563,-.133,.21),(1.037,.205,3.372),cut=.095,bevel=.02)
    for z in (-.992,-.281,1.521):
        b(g.CABIN_LIGHTS,CYAN,(6.186,-.243,z),(.087,.023,.516))
        for d in (-1,1):
            b(m,g.STEEL,(6.612,-1.338,z+.274*d),(.117,2.339,.069))
        for y0,y1,r,R,mat,col in (
            (-2.651,-2.433,.318,.29,c,SLATE),(-2.433,-2.302,.222,.139,m,g.NICKEL),
            (-2.302,-2.194,.15,.216,m,g.COPPER),(-2.194,-2.056,.219,.219,c,RUBBER),
            (-2.056,-1.092,.202,.202,g.LINER,IVORY),(-1.092,-1.019,.213,.213,c,OCHRE),
            (-1.019,-.74,.203,.165,c,SLATE),(-.74,-.691,.169,.169,g.LAMP,g.TEAL),
            (-.691,-.476,.176,.081,c,IVORY),(-.476,-.145,.022,.008,m,g.STEEL)):
            t(mat,col,(6.514,y0,z),(6.514,y1,z),r,R,count=12)
        t(m,g.NICKEL,(6.38,-.87,z),(6.288,-.87,z),.096,count=12)
        t(c,g.BLACK,(6.289,-.87,z),(6.261,-.87,z),.077,.061,count=12)
        t(g.LAMP,g.ICE,(6.26,-.852,z),(6.257,-.852,z),.018)
        # Optical baffle, folded sun sensors and keyed launch clamps.
        for k in range(3):
            t(m,g.STEEL,(6.292+k*.017,-.87,z),(6.3+k*.017,-.87,z),.105,count=12,cap=False)
        label(g,"SOL",(6.308,-1.637,z),Z,Y,.058)
        for d in (-1,1):
            t(m,g.STEEL,(6.334,-1.891,z+d*.183),(6.334,-1.187,z+d*.183),.017)
            t(m,g.NICKEL,(6.354,-.862,z+d*.137),(6.288,-.862,z+d*.137),.031,count=8)
            t(c,g.DARK,(6.291,-.862,z+d*.137),(6.281,-.862,z+d*.137),.022,count=8)
            b(c,BLUE,(6.421,-1.677,z+d*.218),(.333,.824,.053))
            for j in range(6):
                b(m,g.STEEL,(6.421,-2.077+j*.16,z+d*.218),(.352,.012,.059))
        for y in (-1.938,-1.334):
            b(m,g.STEEL,(6.198,y,z),(.082,.091,.568))
            b(c,OCHRE,(6.15,y,z),(.018,.068,.211))
            for d in (-1,1):
                b(m,g.STEEL,(6.381,y,z+d*.279),(.448,.088,.061))
    g.grill((6.144,-2.149,.65),PORT,Z,.812,.534,5)
    g.sticker((6.041,-.567,.65),Z,DOWN,.614,.271,13,PORT)


def freight(g):
    """Pallets are individually tied down, with scuffed corner castings."""
    b,m,c = g.box,g.METAL,g.CARBON
    b(m,SLATE,(4.5,-2.585,4.273),(4.359,.144,2.467),cut=.115)
    heights=((2,2),(1,3),(2,3))
    for i in range(3):
        x=3.078+i*1.422
        for j in range(2):
            z=3.669+j*1.184
            for k in range(heights[i][j]):
                y=-2.118+k*.794
                col=(g.skin,BLUE,"af693c",g.shade)[(i+2*j+k)%4]
                b(c,RUBBER,(x,y,z),(1.395,.79,1.151),cut=.142)
                b(g.HULL,col,(x,y,z),(1.409,.649,1.163),cut=.095,bevel=.022)
                for s in (-1,1):
                    b(m,g.STEEL,(x+s*.466,y,z),(.067,.797,1.179))
                if j==0:
                    b(c,g.GRAPHITE,(x,y,z-.591),(.697,.035,.383),(X,FORE,Y),.196, seated=True)
                    label(g,f"SF / 0{i+1}{k+1}",(x,y+.037,z-.612),PORT,Y,.093)
                    b(m,g.NICKEL,(x,y-.094,z-.619),(.294,.046,.033))
                    for s in (-1,1):
                        # Cam locks, textile grips and cargo-to-pallet dogs.
                        b(c,SLATE,(x+s*.462,y+.192,z-.607),(.179,.052,.162),
                          (X,FORE,Y),.24,.011)
                        g.tube(m,g.NICKEL,(x+s*.462,y+.195,z-.629),
                               (x+s*.462,y+.195,z-.645),.053,count=8)
                        b(c,RUBBER,(x+s*.462,y+.195,z-.65),(.057,.014,.014))
                        b(m,g.STEEL,(x+s*.48,y-.261,z-.602),(.186,.091,.093),cut=.19)
                    for d in (-1,1):
                        b(g.FABRIC,RUBBER,(x+d*.19,y-.104,z-.623),(.098,.041,.074))
                    b(c,SLATE,(x,y+.256,z-.589),(.698,.024,.053))
                    for a in range(12):
                        w=.009*(1+(a*3+1)%4)
                        b(c,g.CHALK,(x-.265+a*.048,y+.254,z-.605),(w,.011,.031))
        for s in (-1,1):
            x1=x+s*.617
            h=-2.513+heights[i][0]*.794
            b(g.FABRIC,OCHRE,(x1,(-2.555+h)*.5,3.073),(.073,h+2.555,.018))
            b(g.FABRIC,OCHRE,(x1,h,3.66),(.073,.018,1.186))
            b(m,g.NICKEL,(x1,h,3.079),(.098,.063,.058),cut=.18)
            b(m,SLATE,(x1,-2.044,3.067),(.091,.19,.072))
            b(m,g.NICKEL,(x1,-2.038,3.024),(.067,.1,.017))


def reactor(g):
    """Vertical magnetic bottle, conductor loops and coolant manifolds."""
    t,b,c,m = g.tube,g.box,g.CARBON,g.METAL
    for y0,y1,r,R,mat,col in (
        (-2.66,-2.51,2.074,2.055,c,RUBBER),(-2.51,-2.451,2.046,2.046,m,g.NICKEL),
        (-2.455,-2.201,1.961,1.635,c,SLATE),(-2.202,-2.091,1.677,1.677,m,g.STEEL),
        (-2.092,-2.025,1.55,1.55,g.LAMP,g.AMBER),(-2.026,-1.942,1.59,1.59,m,SLATE),
        (-1.946,-1.561,1.36,.892,c,g.GRAPHITE),(-1.568,-1.49,.981,.981,m,g.COPPER),
        (-1.49,-1.004,.873,.873,g.LAMP,"65b8d0"),(-1.004,-.916,.981,.981,m,g.COPPER),
        (-.922,-.512,.892,1.38,c,g.GRAPHITE),(-.537,-.382,1.578,1.578,m,SLATE),
        (-.382,-.32,1.552,1.552,g.LAMP,g.AMBER),(-.32,-.142,1.661,1.661,m,g.STEEL),
        (-.142,.335,1.641,1.947,c,RUBBER)):
        t(mat,col,(0,y0,13.),(0,y1,13.),r,R,count=32)
    for i in range(4):
        y=-1.435+.121*i
        t(m,g.NICKEL,(0,y,13.),(0,y+.041,13.),.901,count=32)
    for i in range(16):
        theta=tau*(i+.5)/16
        radial=(cos(theta),0,sin(theta))
        side=g.cross(Y,radial)
        def p(r,y,u=0.):
            return g.along(g.along((0,y,13.),radial,r),side,u)
        # Conductors pass behind structural ribs instead of covering the core.
        bend(g,m,g.COPPER,.084,[p(1.22,-2.048),p(1.158,-1.65),p(1.076,-1.399),
                               p(1.076,-1.088),p(1.158,-.856),p(1.22,-.505)])
        # Nickel clamp bands on the shaped copper winding, with
        # self-aligning insulating blocks below the water jacket.
        t(m,g.NICKEL,p(1.076,-1.347),p(1.076,-1.293),.099,count=8,cap=False)
        if i%2:
            bend(g,m,g.STEEL,.058,[p(1.411,-2.29),p(1.444,-1.846),p(1.625,-1.641),
                                   p(1.625,-.873),p(1.444,-.626),p(1.411,-.212)])
            for y in (-1.598,-.996):
                t(c,SLATE,p(1.625,y),p(1.625,y+.088),.082)
                t(m,g.NICKEL,p(1.625,y+.026),p(1.625,y+.062),.088,cap=False)
            t(m,g.COPPER,p(1.625,-1.329),p(1.625,-1.16),.103,count=6)
            continue
        face=side,radial,Y
        b(m,g.STEEL,p(1.665,-1.225),(.33,.229,2.001),face,.41,.033)
        b(c,RUBBER,p(1.767,-1.239),(.244,.13,1.634),face,.29,.016)
        b(g.LAMP,g.AMBER,p(1.833,-1.235),(.038,.009,.721),face)
        for y in (-1.794,-.68):
            b(m,g.NICKEL,p(1.852,y),(.162,.058,.099),face,.371,.014)
            b(c,SLATE,p(1.882,y),(.108,.021,.055),face)
        for y in (-2.062,-.414):
            b(g.LINER,g.skin,p(1.727,y),(.536,.266,.353),face,.238,.027)
            b(c,OCHRE,p(1.861,y),(.331,.012,.092),face)
            for s in (-1,1):
                t(m,g.NICKEL,p(1.851,y,s*.195),p(1.882,y,s*.195),.034,count=6)
        for s in (-1,1):
            g.girder(m,SLATE,p(1.701,-2.144,s*.164),p(1.972,-2.496,s*.249),.122)
    b(c,RUBBER,(0,-1.842,11.198),(.632,1.628,.489),cut=.3)
    b(m,g.STEEL,(0,-1.939,11.026),(.531,1.179,.286),cut=.24)
    g.sticker((0,-2.046,10.877),PORT,DOWN,.446,.197,13,FORE)
    b(c,SLATE,(0,-.828,11.059),(1.449,.189,.291),(X,FORE,Y),.395,.021)
    label(g,"03 / REACTOR",(0,-.828,10.96),PORT,Y,.138,True)


def drives(g):
    """Twin axial power trains. The starboard pod carries the AUX bus."""
    t,b,c,m = g.tube,g.box,g.CARBON,g.METAL
    for s in (-1,1):
        x=s*5.95
        y=-1.279
        b(c,RUBBER,(x,-2.536,13.),(2.611,.236,8.846),cut=.128)
        for z0,z1,r,R,mat,col in (
            (8.989,9.291,.684,.83,c,SLATE),(9.291,9.595,.82,.982,m,g.STEEL),
            (9.595,11.13,.956,.956,g.HULL,g.skin),(11.13,11.44,1.112,1.112,c,RUBBER),
            (11.44,11.62,1.048,.856,m,g.STEEL),(11.62,13.885,.757,.757,c,SLATE),
            (13.885,14.154,.878,1.01,m,g.NICKEL),(14.154,15.846,1.008,1.008,c,g.GRAPHITE),
            (15.846,16.18,1.082,1.082,m,g.STEEL),(16.18,16.698,1.017,.826,c,SLATE),
            (16.698,17.263,.826,.826,m,g.STEEL),(17.263,17.438,.766,.69,c,RUBBER)):
            t(mat,col,(x,y,z0),(x,y,z1),r,R,count=20)
        for z in (9.702,11.228,14.371,15.652,16.803):
            b(c,SLATE,(x,-2.222,z),(2.064,.413,.258),cut=.36, seated=True)
            t(m,g.NICKEL,(x,y,z),(x,y,z+.091),1.16,count=20)
            t(c,OCHRE,(x,y,z+.018),(x,y,z+.071),1.169,count=20,cap=False)
        # Tightly spaced inverter stages separated by thin copper buses.
        for j in range(8):
            z=11.641+j*.28
            t(m,g.COPPER,(x,y,z),(x,y,z+.213),.884,count=20)
            t(c,g.BLACK,(x,y,z+.061),(x,y,z+.164),.91,count=20)
            t(g.LAMP,g.AMBER,(x,y,z+.079),(x,y,z+.099),.914,count=20,cap=False)
        for j in range(8):
            a=tau*(j-4)*.069
            def p(z,r):
                return x-s*r*cos(a),y+r*sin(a),z
            bend(g,m,g.STEEL if j%3 else g.COPPER,.055,
                 [p(10.346,.89),p(10.741,1.202),p(13.987,1.202),p(14.326,1.043)])
            for z in (12.051,13.583):
                t(m,SLATE,p(z,1.201),p(z+.093,1.201),.081)
            b(g.HULL,g.shade,p(15.057,1.021),(.387,.133,1.089),
              ((s*sin(a),cos(a),0),(-s*cos(a),sin(a),0),Z),.37,.017)
        # Pair of quick-change coolant filters on the aft manifold.
        # Their release nuts are reachable from the central aisle.
        n,right = g.mul(X,-s),g.mul(Z,s)
        face=right,n,Y
        for j in range(2):
            v=14.794+j*.511
            x1=s*4.817
            b(c,RUBBER,(s*4.939,-1.375,v),(.371,.128,1.002),face,.37,.024)
            for bottom,top,rad,mat,col in (
                (-1.793,-1.717,.094,m,g.NICKEL),(-1.717,-1.648,.117,m,g.COPPER),
                (-1.648,-1.071,.104,g.LINER,IVORY),(-1.071,-1.022,.127,c,OCHRE),
                (-1.022,-.963,.124,m,g.STEEL),(-.963,-.899,.068,c,SLATE)):
                t(mat,col,(x1,bottom,v),(x1,top,v),rad,count=10)
            for h in (-1.569,-1.179):
                b(m,g.STEEL,(s*4.704,h,v),(.222,.043,.059),face)
                for side in (-1,1):
                    b(m,SLATE,(x1,h,v+side*.117),(.027,.249,.056),face)
            b(c,SLATE,(s*4.707,-1.36,v),(.137,.028,.154),face,.22)
            label(g,f"0{j+1}",(s*4.687,-1.358,v),right,Y,.066)
            bend(g,m,g.NICKEL,.037,[(x1,-.922,v),(x1,-.808,v),
                                       (s*4.934,-.695,v),(s*5.268,-.694,v)])
        # Thermal straps guard the forward transfer case. Core cabling
        # lands inside the stator, avoiding the instrument at z=8.5.
        b(c,RUBBER,(s*4.965,-1.289,10.224),(.631,.179,.688),face,.32,.029)
        b(m,g.STEEL,(s*4.862,-1.289,10.224),(.541,.068,.581),face,.24,.018)
        g.sticker((s*4.824,-1.16,10.224),right,DOWN,.412,.197,13,n)
        for j in range(4):
            v=10.069+j*.105
            t(m,g.COPPER,(s*4.834,-1.418,v),(s*4.774,-1.418,v),.042,count=6)
            bend(g,c,RUBBER if j<3 else BRICK,.03,
                 [(s*4.812,-1.418,v),(s*4.732,-1.418,v),
                  (s*4.689,-1.498,v),(s*4.724,-1.818,v),(s*5.281,-2.12,v)])
        for z,d in ((8.99,-1),(17.436,1)):
            t(m,g.COPPER,(x,y,z),(x,y,z+d*.03),.606,count=24)
            t(c,g.DARK,(x,y,z+d*.029),(x,y,z+d*.044),.511,count=24)
            for j in range(11):
                v=(j-5)*.084
                b(m,SLATE,(x,y+v,z+d*.047),(2*(.251-v*v)**.5,.029,.051))
        if s<0:
            b(c,g.GRAPHITE,(x,-2.391,8.651),(.738,.208,.18),cut=.11)
            g.sticker((x,-2.391,8.557),PORT,DOWN,.447,.135,14,FORE)
    b(c,RUBBER,(5.7,-1.807,8.846),(.714,1.334,.445),cut=.27)
    b(m,g.STEEL,(5.7,-2.061,8.641),(.487,.752,.096),cut=.25)
    g.sticker((5.7,-2.06,8.583),PORT,DOWN,.376,.173,13,FORE)


def decorate(g):
    for side in (-1,1):
        lockers(g,side)
    berths(g)
    galley(g)
    mess(g)
    nursery(g)
    archive(g)
    probes(g)
    freight(g)
    reactor(g)
    drives(g)
    for (x,z,n,name,color),keys in zip(STATIONS,KEYS):
        terminal(g,x,z,n,name,getattr(g,color),keys)
