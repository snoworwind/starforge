"""Tensioned textiles. Samples are in metres in the local furniture frame.

A cross-section loft gives cushions a rolled welt. A separate deformed
grid lets a blanket fall over a mattress instead of reading as stacked
planks. The weft runs continuously over the draped sides.
"""
from math import copysign, cos, exp, sin, tau


def weave(g, rows, color, outside, closed=False):
    """Index shared corners and shade through section changes. Each row
    is a sequence of points. The last corner wraps on a closed profile."""
    fabric = g.FABRIC
    scale = 1/g.FINISH_SPAN[fabric]
    width = len(rows[0])
    normals, tex = [], []
    length = 0.
    for j,row in enumerate(rows):
        below = rows[max(j-1,0)]
        above = rows[min(j+1,len(rows)-1)]
        normals.append([])
        tex.append([])
        span = 0.
        length += sum(g.dot(g.sub(a,b),g.sub(a,b))**.5 for a,b in zip(row,below))/width
        for i,p in enumerate(row):
            a = row[i-1] if i or closed else p
            b = row[(i+1)%width] if i+1<width or closed else p
            n = g.unit(g.cross(g.sub(b,a),g.sub(above[i],below[i])))
            if g.dot(n,outside(p)) < 0:
                n = g.flip(n)
            normals[j].append(n)
            if i:
                d = g.sub(p,a)
                span += g.dot(d,d)**.5
            tex[j].append((span*scale,length*scale))
        if closed:
            d = g.sub(row[-1],row[0])
            tex[j].append(((span+g.dot(d,d)**.5)*scale,length*scale))
    for j in range(len(rows)-1):
        shade = color[j] if isinstance(color,list) else color
        for i in range(width-1+closed):
            cell = ((j,i),(j,i+1),(j+1,i+1),(j+1,i))
            pts = [rows[y][x%width] for y,x in cell]
            ns = [normals[y][x%width] for y,x in cell]
            uv = [tex[y][x] for y,x in cell]
            g.face(fabric,shade,pts,g.mean(ns),uv,smooth=ns)


def pad(g, centre, size, axes, color, seam=None, soft=False, count=24):
    """The second axis points out of the cushioned surface. On pillows,
    ease gathered cloth towards the seam and compress the head recess."""
    right,up,depth = axes
    w,h,d = (a*.5 for a in size)
    def power(v):
        return copysign(abs(v)**(.49 if soft else .35),v)
    contour = [(power(cos(i*tau/count)),power(sin(i*tau/count))) for i in range(count)]
    rows = []
    # A narrow pair of rings between both panels forms the piping.
    profile = [(-.89,.69),(-.72,.9),(-.37,.985),(-.11,1.),(-.048,1.018),
               (.048,1.018),(.125,1.),(.45,.975),(.761,.9),(.94,.719),(.987,.406)]
    if soft:
        profile.extend(((.993,.238),(1.,.123)))
    for height,scale in profile:
        row = []
        for i,(a,b) in enumerate(contour):
            u,v = a*scale,b*scale
            t = tau*i/count
            y = h*height
            if soft:
                gather = sin(9*t+.85*height)*cos(4*t-.65*height)
                y += h*(.121*gather*scale*scale-.197*max(0.,height)*(1.-scale))
                v *= 1.+.043*sin(5*t+.4)
            elif height>.46:
                y -= .008*exp(-10*(u*u+v*v))
            p = g.along(g.along(centre,right,w*u),depth,d*v)
            row.append(g.along(p,up,y))
        rows.append(row)
    bands = [color]*(len(profile)-1)
    bands[4] = seam or color
    weave(g,rows,bands,lambda p:g.sub(p,centre),closed=True)
    fabric = g.FABRIC
    for row,normal in ((rows[0],g.flip(up)),(rows[-1],up)):
        hub = g.mean(row)
        for i,p in enumerate(row):
            g.face(fabric,color,[p,row[i-1],hub],normal)


def coverlet(g, y, berth):
    """Two slightly different drapes fitted to the open bunks. The two
    straps compress the batting. A turned cuff at the head exposes linen."""
    base = -6.626
    layer = "5a7983" if berth else "a35f42"
    tape = "c0b7a4"
    # The last three samples on each side fall past the mattress edge.
    profile = [(-.528,-.101),(-.53,-.051),(-.519,-.018),(-.489,-.004)]
    profile.extend((i*.045,0.) for i in range(-10,11))
    profile.extend([(.488,-.007),(.512,-.031),(.526,-.089),(.521,-.173)])
    rows, bands = [], []
    for j in range(37):
        t = j/36
        row = []
        for x,fall in profile:
            crease = .007*sin(26*x+4*t+berth)*sin(43*t+4*x)
            fold = .013*cos(15*x-3*t+.6*berth)+.007*cos(29*x+12*t)
            wave = .009*sin(t*31+berth)+.005*sin(56*t+.9)
            roll = .027*exp(-310*(t-.068)**2)
            cinch = sum(.034*exp(-800*(t-s)**2) for s in (.347,.819))
            bias = (1.-t)*(.019*sin(8*x)+.031*x)
            h = y+.262+fall+roll-cinch+crease+fold+wave
            row.append((base+x+wave*(.17-3*fall),h,-4.622+t*1.573+bias))
        rows.append(row)
        bands.append(tape if j in (12,29) else "d8c7ac" if j<3 else layer)
    def out(p):
        return ((p[0]-base)*1.9,max(.01,p[1]-y-.08)*6,0)
    weave(g,rows,bands,out)
    # Close the turned-down edges into the duvet. Only the front corner
    # of the head fold is ever close to the camera on a rest transition.
    for row,normal,col in ((rows[0],(0,0,-1),bands[0]),(rows[-1],(0,0,1),bands[-1])):
        inner = [(x,y+.178,z-normal[2]*.052) for x,h,z in row]
        weave(g,[row,inner],col,lambda p:normal)
    for j in (12,29):
        x,h,z = rows[j][-1]
        g.box(g.METAL,g.STEEL,(x+.009,h,z+.021),(.019,.056,.071))
        g.box(g.CARBON,g.DARK,(x+.022,h,z+.021),(.014,.027,.048))
