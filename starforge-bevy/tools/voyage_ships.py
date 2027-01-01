#!/usr/bin/env python3
"""Original 78 m Sol expedition fleet. Generate with Python, NumPy and Pillow.

Metres, +Y up, -Z forward. Mesh 0 is batched by mechanical assembly/finish.
The four GLBs share their PBR texture sets, a signage atlas and a deck standard.
"""
from __future__ import annotations

import argparse
import json
import sys
from functools import lru_cache
from math import ceil, cos, pi, sin, sqrt, tau
from pathlib import Path
from random import Random
from struct import pack

import numpy as np
from PIL import Image, ImageDraw, ImageFont

import voyage_bastion
import voyage_armour
import voyage_boarding
import voyage_bow
import voyage_drive
import voyage_finish
import voyage_formation
import voyage_hull_detail
import voyage_cabin_detail
import voyage_deck
import voyage_port
import voyage_rooms
import voyage_surface
import voyage_stern
import voyage_undercarriage as gear

OUT = Path(__file__).resolve().parents[1] / "assets/voyage/ships"
NAMES = ("striker", "dispatcher", "insurgent", "prospector")
REGISTRY = ("ES   027", "LC   104", "RX   039", "MP   218")
LIVERY = ("853e33", "687d89", "752f29", "927343")
HULL, PAINT, METAL, CARBON, GLASS, LAMP, DISPLAY, GEAR, PLUME, DECAL, LIFT, SHAFT = range(12)
CAB, DOOR_FORE, DOOR_AFT, CABIN_LIGHTS = range(12,16)
FABRIC, LINER, FLOORING = range(16,19)
cabin_start = None
WHITE, CHALK, NICKEL, STEEL = "ffffff", "dbdad1", "ecf0ec", "a8b1bb"
DARK, BLACK, GRAPHITE, COPPER = "1c242d", "0d1117", "39424c", "df9260"
ICE, AMBER, WARM, TEAL = "acd9fa", "f7a56b", "f2d3aa", "78bdc1"
X, Y, Z = (1, 0, 0), (0, 1, 0), (0, 0, 1)
NEG_X, NEG_Y, NEG_Z = (-1,0,0),(0,-1,0),(0,0,-1)
# On board these trims are reserved for operational markings. The pilot's
# paint only appears on narrow ID stripes, never across a full armour panel.
SKINS = [
    ("98a4b1","e4e7e5","354050","a33f2b"),
    ("73848c","d9d5c5","474c52","406675"),
    ("404956","969fa9","36393b","bf4d34"),
    ("a28a60","f2e9d4","3b3735","bb6b2e"),
]
TILE = 2048
# Tile span in metres on each local projection. Smaller fittings use a
# dedicated scale to avoid sampling entire armour seams on a pilot control.
FINISH_SPAN = {METAL: 1.32, SHAFT: 1.32, CARBON: .768, FABRIC: .32, LINER: 1.15, FLOORING: .40}
TEXTURES = ("panels", "thermal", "instruments", "coating",
            "alloy_base", "alloy_orm", "alloy_normal",
            "fibre_base", "fibre_orm", "fibre_normal",
            "upholstery_base", "upholstery_orm", "upholstery_normal",
            "enamel_base", "enamel_orm", "enamel_normal",
            "tread_base", "tread_orm", "tread_normal",
            "jack_base", "jack_orm", "jack_normal", "laminate")


def instruments():
    # Four 1024x512 display pages; four 1024x256 ID plates; eight placards.
    atlas=Image.new("RGB",(2048,2048),"#071318")
    d=ImageDraw.Draw(atlas)
    amber,cyan,ice="#eab36f","#81bdc2","#d3e0df"
    @lru_cache(None)
    def font(size):
        try: return ImageFont.truetype("DejaVuSansMono-Bold.ttf",size)
        except OSError: return ImageFont.load_default(size)
    def label(x,y,text,size,c=ice):
        d.text((x,y),text,font=font(size),fill=c)
    for i,title in enumerate(("ATT   /   FLIGHT PATH","NAV   /   ENCOUNTER","PWR   /   DISTRIBUTION","ECS   /   PRESSURE")):
        x,y=1024*(i%2),512*(i//2)
        d.rectangle((x+8,y+8,x+1016,y+505),outline="#36474f",width=3)
        d.line((x+25,y+69,x+995,y+69),cyan,2)
        label(x+31,y+16,title,31)
        label(x+777,y+18,"SYS   NOM",28,cyan)
        for j,l in enumerate(["CMD","RCS","FCU","MOD","RAD","TGT"]):
            label(x+32+j*167,y+457,l,23,cyan)
        if i<2:
            for r in [87,124,178]:
                d.ellipse((x+512-r,y+256-r,x+512+r,y+256+r),outline="#375261",width=2)
            for j in range(72):
                a=j*tau/72
                r=154 if j%6==0 else 169
                d.line((x+512+r*cos(a),y+256+r*sin(a),
                        x+512+178*cos(a),y+256+178*sin(a)),ice,3)
            if i==0:
                d.line((x+205,y+256,x+819,y+256),cyan,2)
                for k in [-3,-2,-1,1,2,3]:
                    h=y+256+k*34
                    d.line((x+456,h,x+568,h),ice,2)
                    label(x+580,h-11,str(abs(k)*5),17)
                d.line([(x+374,y+256),(x+467,y+256),(x+512,y+286),(x+557,y+256),(x+650,y+256)],amber,6)
            else:
                d.ellipse((x+271,y+169,x+753,y+343),outline=amber,width=4)
                d.polygon([(x+494,y+275),(x+512,y+217),(x+530,y+275)],fill=cyan)
                d.ellipse((x+325,y+183,x+341,y+199),fill=ice)
            for k,code in enumerate(("REL","ACQ")):
                u=x+39+k*813
                label(u,y+101,code,22,cyan)
                for j in range(7):
                    d.rectangle((u,y+163+j*36,u+(75 if j!=3 else 103),y+169+j*36),fill=cyan if j!=3 else amber)
        else:
            for j,code in enumerate(("RCS","BUS","GEN","P1","P2","OXY","AUX","FUEL")):
                u=x+38+j*120
                label(u,y+107,code,23)
                for k in range(19):
                    d.rectangle((u,y+383-k*12,u+87,y+390-k*12),
                                fill="#243943" if k>12+(j*3)%7 else cyan if k<16 else amber)
    for i,reg in enumerate(REGISTRY):
        x,y=1024*(i%2),1024+(i//2)*256
        d.rectangle((x,y,x+1023,y+255),fill="#30373e")
        for k in range(3):
            d.polygon([(x+34,y+89+k*42),(x+157,y+30+k*42),(x+157,y+60+k*42),(x+34,y+119+k*42)],fill="#babfb9")
        label(x+213,y-20,reg,157,"#c6cbc4")
        label(x+224,y+178,f"SOL   /   {NAMES[i].upper()}     —    DECK 02",34,"#939e9e")
    for i,code in enumerate(("AIRLOCK  02","HANGAR   1","RESCUE","NO STEP","03","CAUTION","KEEP CLEAR","PULL")):
        x,y=512*(i%4),1536+(i//4)*256
        d.rectangle((x,y,x+511,y+255),fill="#313c44" if i!=2 else "#833f36")
        if i in [3,5,6]:
            for j in range(8):
                u=x+7+61*j
                d.polygon([(u,y+80),(u+28,y+80),(u+58,y+17),(u+30,y+17)],fill="#bf965c")
        else:
            d.rectangle((x+20,y+25,x+486,y+31),fill="#c8c9bc")
            label(x+22,y+46,"S / F      HULL   OPS",24)
        label(x+21,y+85,code,65,"#d5d8cd")
        label(x+24,y+190,"02   +   MANUAL RELEASE",23,"#a4b2b3")
    voyage_finish.instruments(atlas,d,font)
    voyage_finish.service_marks(d,font,REGISTRY)
    atlas.save(OUT/"instruments.png")


def add(a,b): return a[0]+b[0],a[1]+b[1],a[2]+b[2]
def sub(a,b): return a[0]-b[0],a[1]-b[1],a[2]-b[2]
def mul(a,k): return a[0]*k,a[1]*k,a[2]*k
def dot(a,b): return a[0]*b[0]+a[1]*b[1]+a[2]*b[2]
def unit(a): return mul(a,1/max(1e-10,sqrt(dot(a,a))))
def cross(a,b): return a[1]*b[2]-a[2]*b[1],a[2]*b[0]-a[0]*b[2],a[0]*b[1]-a[1]*b[0]
def mix(a,b,t): return add(a,mul(sub(b,a),t))
def along(p,axis,k): return add(p,mul(axis,k))
def flip(a): return mul(a,-1)
def mean(points): return tuple(sum(coords)/len(points) for coords in zip(*points))

@lru_cache(None)
def rgba(c):
    if isinstance(c,tuple): return c
    def linear(v):
        v/=255.
        return round(255*(v/12.92 if v<=.04045 else ((v+.055)/1.055)**2.4))
    return (*map(linear,bytes.fromhex(c)),255)


class Batch:
    def __init__(self):
        self.lookup={}
        self.verts=[]
        self.faces=[]
        self.cut_edges=set()
        self.keep_lit=set()
    def vertex(self,p,n,uv,c):
        key=(p,n,uv,c)
        j=self.lookup.get(key)
        if j is None:
            j=len(self.verts)
            self.lookup[key]=j
            self.verts.append(key)
        return j


def face(mat,c,points,norm,uv=None,smooth=None):
    if cabin_start is not None:
        if mat == HULL:
            mat = LINER
        elif mat == CARBON and norm[1] > .8 and (abs(points[0][1]+2.651)<.001 or abs(points[0][1]-4.7)<.009):
            mat = FLOORING
    b=batches[mat]
    normal=unit(cross(sub(points[1],points[0]),sub(points[2],points[0])))
    if dot(normal,normal)<.99: return
    reverse=dot(normal,norm)<0
    if reverse: normal=mul(normal,-1)
    if uv is None:
        # Large hull sheets read as single stamped panels at chase distance.
        # Retain the finer projection for pressure fittings and cabin details.
        span = FINISH_SPAN.get(mat, 18.5 if mat in (HULL, PAINT) else 11.)
        drop=max(range(3),key=lambda j:abs(normal[j]))
        ax,ay=[j for j in range(3) if j!=drop]
        if ((mat in (DOOR_FORE, DOOR_AFT) and c != skin) or
                (mat == LIFT and max(p[0] for p in points)-min(p[0] for p in points) < 3)):
            uv = voyage_boarding.trim_uv(sys.modules[__name__], mat, c, points, ax, ay)
        elif mat == GEAR:
            uv = gear.panel_uv(sys.modules[__name__], c, points, ax, ay)
        else:
            uv=[(p[ax]/span,p[ay]/span) for p in points]
    cols=c if isinstance(c,list) else [c]*len(points)
    idx=[b.vertex(p,normal if smooth is None else smooth[i],uv[i],rgba(cols[i])) for i,p in enumerate(points)]
    if reverse: idx.reverse()
    for j in range(1,len(points)-1):
        b.faces.extend((idx[0],idx[j],idx[j+1]))


def plate(mat,c,points,normal,depth,bevel=0.,*,covered=False,uv=None):
    # A raised plate with a real chamfer. Wide facets catch a thin grazing
    # highlight in sunlight without a painted outline or geometry overlay.
    centre=mean(points)
    mid=[along(p,normal,depth-bevel) for p in points]
    top=[along(along(p,unit(sub(centre,p)),bevel),normal,depth) for p in points]
    for i,p in enumerate(points):
        j=(i+1)%len(points)
        n=sub(mix(p,points[j],.5),centre)
        face(mat,c,[p,points[j],mid[j],mid[i]],n)
        if bevel:
            batch=batches[mat]
            start=len(batch.faces)
            face(mat,c,[mid[i],mid[j],top[j],top[i]],add(unit(n),normal))
            if mat in (HULL,GEAR,LIFT) and not (mat == GEAR and c == DARK):
                batch.cut_edges.update(batch.faces[start:])
    if not covered:
        face(mat,c,top,normal,uv)


def box(mat,c,p,size,axes=(X,Y,Z),cut=.0,bevel=0.,*,seated=False,covered=False):
    """Omit a blind end only where another solid encloses the entire cap.

    The seat is the negative end of local Y, the cover the positive end.
    Keep both for free-standing parts or attachments that can move apart.
    """
    w,h,d=[i/2 for i in size]
    a,b,f=axes
    if cut:
        u=min(w,d)*cut
        corners=[(-w+u,-d),(w-u,-d),(w,-d+u),(w,d-u),(w-u,d),(-w+u,d),(-w,d-u),(-w,-d+u)]
    else: corners=[(-w,-d),(w,-d),(w,d),(-w,d)]
    low=[add(add(along(p,b,-h),mul(a,x)),mul(f,z)) for x,z in corners]
    plate(mat,c,low,b,2*h,bevel,covered=covered)
    if not seated:
        face(mat,c,low,flip(b))


def tube(mat,c,a,b,r,r2=None,count=8,cap=True,inside=False,*,seated=False):
    """A seated fitting has one blind end hidden inside its mounting plate."""
    if r2 is None: r2=r
    n=unit(sub(b,a))
    u=unit(cross(n,Y if abs(n[1])<.95 else Z))
    v=unit(cross(n,u))
    rays=[add(mul(u,cos(tau*i/count)),mul(v,sin(tau*i/count))) for i in range(count)]
    base=[along(a,ray,r) for ray in rays]
    top=[along(b,ray,r2) for ray in rays]
    length=sqrt(dot(sub(a,b),sub(a,b)))
    slope=(r-r2)/length
    normals=[unit(add(ray,mul(n,slope))) for ray in rays]
    if inside: normals=[flip(x) for x in normals]
    # On a turned fitting, keep the brush direction along the shaft and
    # unwrap only once around the circumference. Use arc length for the
    # mean radius and slant length for V, even on a shallow cone.
    span = FINISH_SPAN.get(mat)
    disk = None
    if mat == GEAR:
        u0, v0, width = gear.leg_stock(sys.modules[__name__], c)
        du, dv = width / count, width
        disk = [(u0 + width*(.5 + .5*cos(i*tau/count)),
                 v0 + width*(.5 + .5*sin(i*tau/count))) for i in range(count)]
    elif span:
        du = pi * (r + r2) / (span * count)
        dv = sqrt(length * length + (r - r2)**2) / span
        u0, v0 = (a[0] + a[2]) / span, a[1] / span
    for i in range(count):
        j=(i+1)%count
        uv = None
        if span or mat == GEAR:
            left, right = u0 + du * i, u0 + du * (i + 1)
            uv = [(left, v0), (right, v0), (right, v0+dv), (left, v0+dv)]
        face(mat,c,[base[i],base[j],top[j],top[i]],normals[i],uv,
             smooth=[normals[i],normals[j],normals[j],normals[i]])
    if cap:
        if not seated:
            face(mat,c,base,flip(n),disk)
        face(mat,c,top,n,disk)


def girder(mat,c,a,b,w,h=None):
    n=unit(sub(b,a))
    side=unit(cross(n,Y if abs(n[1])<.98 else X))
    up=unit(cross(n,side))
    box(mat,c,mix(a,b,.5),(w,h or w,sqrt(dot(sub(a,b),sub(a,b)))),(side,up,n))


def sticker(p,right,down,w,h,tile,normal,mat=DECAL):
    if tile<4: u,v,n,m=1024*(tile%2),512*(tile//2),1024,512
    elif tile<8: u,v,n,m=1024*(tile%2),1024+256*((tile-4)//2),1024,256
    else: u,v,n,m=512*(tile%4),1536+256*((tile-8)//4),512,256
    if tile>=12: m=224  # The bottom strip holds individual control labels.
    corners=[along(along(p,right,a*w/2),down,b*h/2) for a,b in [(-1,-1),(1,-1),(1,1),(-1,1)]]
    uv=[(x/2048,y/2048) for x,y in [(u+3,v+3),(u+n-3,v+3),(u+n-3,v+m-3),(u+3,v+m-3)]]
    face(mat,WHITE,corners,normal,uv)


def hull(mat,c,stations,chamfer=.4,open_ends=False,clad=False):
    """Section loft through (z, x, width / 2, keel y, roof y)."""
    rings=[]
    for z,x,w,lo,hi in stations:
        h=(hi-lo)/2
        dx,dy=w*chamfer,h*chamfer
        rings.append([(x+a,b,z) for a,b in [
            (-w+dx,lo),(w-dx,lo),(w,lo+dy),(w,hi-dy),(w-dx,hi),(-w+dx,hi),(-w,hi-dy),(-w,lo+dy)]])
    for j,(a,b) in enumerate(zip(rings,rings[1:])):
        ca,cb=mean(a),mean(b)
        for i in range(8):
            k=(i+1)%8
            pts=[a[i],a[k],b[k],b[i]]
            v=sub(mean(pts),mix(ca,cb,.5))
            normal=unit(cross(sub(a[k],a[i]),sub(b[i],a[i])))
            if dot(normal,v)<0: normal=flip(normal)
            color=c[j] if isinstance(c,list) else c
            face(mat,DARK if clad else color,pts,normal)
            if clad:
                inset=[mix(p,mean(pts),.021) for p in pts]
                plate(HULL,color if i!=0 else GRAPHITE,inset,normal,.105,.037)
    if not open_ends:
        face(mat,c[0] if isinstance(c,list) else c,rings[0],NEG_Z)
        face(mat,c[-1] if isinstance(c,list) else c,rings[-1],Z)
    return rings


def rail(mat,p,q,height=1.04,spacing=1.36):
    length=sqrt(dot(sub(p,q),sub(p,q)))
    n=ceil(length/spacing)
    for i in range(n+1):
        a=mix(p,q,i/n)
        tube(mat,STEEL,a,along(a,Y,height),.032,count=6,cap=False)
    for h,r in [(.51*height,.021),(height,.036)]:
        tube(mat,NICKEL,along(p,Y,h),along(q,Y,h),r,count=6)
    girder(mat,GRAPHITE,along(p,Y,.041),along(q,Y,.041),.064,.093)


def lamp(p,normal,size=.10,color=WARM):
    # Individual sockets instead of broad luminous strips.
    tube(CARBON,BLACK,p,along(p,normal,size*.41),size*1.49,count=8,cap=False)
    tube(LAMP,color,along(p,normal,size*.42),along(p,normal,size*.6),size,count=8)


def grill(p,n,right,w,h,count):
    up=unit(cross(n,right))
    axes=(right,n,up)
    box(CARBON,DARK,p,(w,.134,h),axes,.163,.018)
    top=along(p,n,.076)
    box(CARBON,BLACK,top,(w-.116,.023,h-.109),axes)
    for j in range(count):
        q=along(along(top,up,(j-(count-1)/2)*(h-.19)/count),n,.054)
        box(METAL,GRAPHITE if j%3 else STEEL,q,(w-.245,.137,.28*(h-.19)/count),axes)
    for s in [-1,1]:
        box(METAL,STEEL,along(top,right,s*(w*.5-.047)),(.059,.056,h-.151),axes)


def hatch(p,r,normal=Y):
    tube(CARBON,BLACK,p,along(p,normal,.108),r,count=24)
    tube(METAL,STEEL,along(p,normal,.106),along(p,normal,.181),r*.912,count=24,seated=True)
    tube(HULL,skin,along(p,normal,.179),along(p,normal,.206),r*.795,count=24,seated=True)
    side=unit(cross(normal,Z if normal!=Z else Y))
    up=unit(cross(side,normal))
    box(CARBON,DARK,along(p,normal,.234),(r*.519,.079,r*.19),(side,normal,up))
    for i in range(8):
        delta=add(mul(side,sin(i*pi/4)*r*.839),mul(up,cos(i*pi/4)*r*.839))
        a=add(p,delta)
        tube(METAL,NICKEL,along(a,normal,.176),along(a,normal,.205),.049,count=6,seated=True)


def window_tone():
    return rng.choice(("a39980","a6b3b1","879eab","aaa28e","7b8f99")) if rng.random()<.79 else None


def window_row(s,x,y,z,count,spacing):
    """Stepped seats and recessed light wells under a single optical skin."""
    reach=(count-1)*spacing
    # The lower belt used to hang some 0.68 m outboard of the tapered hull.
    # Seat both ends inside the narrowest section; retain the airlock cut.
    out = mul(X,s)
    root = 7.54
    front = x+.09
    box(CARBON,GRAPHITE,(s*(root+front)/2,y,z+reach/2),
        (reach+1.325,front-root,.789),(Z,out,Y),.47,seated=True)
    for i in range(count):
        u=z+i*spacing
        def rim(depth,w,h,r):
            return [(s*(x+depth),y+v,u+t) for t,v in (
                (-w+r,-h),(w-r,-h),(w,-h+r),(w,h-r),
                (w-r,h),(-w+r,h),(-w,h-r),(-w,-h+r))]

        # A rolled stainless flange and a dark elastomer reveal. Keep the
        # face of the light behind the glass even at grazing incidence.
        foot = rim(.09,.521,.334,.130)
        edge = rim(.216,.467,.279,.112)
        pane = rim(.171,.404,.222,.094)
        voyage_port.band(sys.modules[__name__],METAL,STEEL,foot,edge,out)
        voyage_port.band(sys.modules[__name__],CARBON,BLACK,edge,pane,out)
        uv=[(.5+(p[2]-u)/.808,.5-(p[1]-y)/.444) for p in pane]
        face(GLASS,WHITE,pane,out,uv)
        tone=window_tone()
        if tone:
            # A shielded wash across the head of the recess, fading at
            # the sill. No exposed glowing blocks projecting into space.
            well=rim(.103,.396,.214,.089)
            base=rgba(tone)
            face(LAMP,[tuple(round(c*(.13 if p[1]<y else .82)) for c in base[:3])+(255,)
                       for p in well],well,out)
            # A narrow warm/cool light guide on the upper rubber reveal.
            # Its front follows the seal slope with 3 mm stand-off. The
            # crest stays behind the alloy edge, but in front of the pane
            # so a crew ship's opaque backing cannot eclipse the strip.
            def guide(v,t):
                depth=.171+.045*(v-.222)/.057+.003
                return (s*(x+depth),y+v,u+t)
            strip=[guide(.233,-.253),guide(.233,.253),
                   guide(.253,.272),guide(.253,-.272)]
            tint=tuple(round(c*.52) for c in base[:3])+(255,)
            lamps=batches[LAMP]
            start=len(lamps.faces)
            face(LAMP,tint,strip,out)
            lamps.keep_lit.update(lamps.faces[start:])
        if i%4==0:
            box(HULL,skin,(s*(x+.099),y,u-.627),(.15,.735,.083))


def bridge():
    # A full-width, three-seat pressure deck. The chair centre on the datum
    # is the pilot at (0,5.65,-19.02). Both front sills angle away from the eye.
    hull(HULL,[shade,skin,skin,light,skin,shade],[
        (-23.48,0,2.86,2.12,3.126),(-22.414,0,4.88,2.37,4.047),
        (-20.914,0,6.057,2.714,4.583),(-17.31,0,6.28,2.911,4.734),
        (-11.29,0,6.328,3.067,4.724),(-8.2,0,6.119,3.183,4.481),
        (-5.2,0,5.131,3.449,4.282)],.261,clad=True)
    # Leave the bridge hollow. No exterior surface passes through the pilot.
    box(CARBON,DARK,(0,4.606,-17.13),(10.98,.116,6.072),cut=.213)
    hull(HULL,[GRAPHITE,skin,shade,GRAPHITE],[
        (-20.188,0,2.676,6.961,7.118),(-19.514,0,3.831,6.762,7.126),
        (-17.247,0,5.107,6.552,7.082),(-14.633,0,6.127,6.485,7.291),
        (-11.978,0,5.557,6.412,7.087)],.398,clad=True)
    hull(HULL,[GRAPHITE,skin,skin,shade,skin],[
        (-14.99,0,5.964,3.485,6.704),(-14.35,0,6.224,3.401,6.894),
        (-12.736,0,6.056,3.404,7.088),(-8.17,0,5.416,3.375,6.538),
        (-6.132,0,5.327,3.352,6.371),(-2.919,0,4.384,3.591,5.425)],.31,clad=True)
    for s in (-1,1):
        sill,roof=voyage_bow.window_rails(s)
        for j in range(len(sill)-1):
            a,b,c,d=sill[j],sill[j+1],roof[j+1],roof[j]
            voyage_bow.pressure_window(sys.modules[__name__], s, j, a, b, c, d)
            girder(METAL,STEEL,a,b,.172,.162)
            girder(METAL,DARK,d,c,.139,.166)
            girder(METAL,DARK,b,c,.108 if j<2 else .152)
            girder(HULL,light,add(b,(s*.027,.0,-.031)),add(c,(s*.027,.0,-.031)),.077)
        # The solid shoulder fairing behind the bridge buries all three
        # former lights. Retire that bank without re-rolling the downstream
        # armour details and circuit colours on existing ships.
        for _ in range(3):
            window_tone()
        voyage_bow.canopy(sys.modules[__name__], s, sill, roof)
    voyage_bow.visor(sys.modules[__name__])
    hatch((0,7.311,-15.599),.785)


def bridge_consoles():
    for s in (-1,1):
        # Interior consoles and two observer positions.
        for j in [0,1]:
            x=0 if not j else s*2.418
            if j==0 and s==1: continue
            z=-18.68 if j==0 else -17.842
            box(CARBON,DARK,(x,4.812,z),(.674,.33,.655),cut=.4)
            box(CARBON,BLACK,(x,5.145,z+.287),(.591,.913,.311),cut=.685)
            box(METAL,STEEL,(x,5.356,z+.359),(.632,.156,.245),cut=.46)
            box(CARBON,DARK,(x,5.517,z+.224),(.411,.276,.213),cut=.52)
            for a in (-1,1):
                tube(METAL,STEEL,(x+a*.348,4.73,z+.258),(x+a*.348,5.349,z+.285),.038)
                box(CARBON,BLACK,(x+a*.398,4.89,z-.158),(.123,.138,.52),cut=.56)
                tube(METAL,DARK,(x+a*.411,4.922,z-.37),(x+a*.447,5.12,z-.388),.038)
        box(CARBON,BLACK,(s*2.819,4.904,-19.252),(2.728,.738,.79),cut=.19)
        box(CARBON,DARK,(s*2.819,5.232,-19.31),(2.759,.12,.793),cut=.19)
        for j in range(3):
            sticker((s*(2.112+j*.572),5.094,-18.841),X,NEG_Y,.513,.253,(j+1)%4,Z,DISPLAY)
    # Pilot LCDs are 52 cm wide, aimed directly at the camera.
    box(CARBON,BLACK,(0,4.783,-20.207),(2.17,.718,.418),cut=.279)
    box(CARBON,GRAPHITE,(0,5.159,-20.249),(2.239,.075,.415),cut=.238)
    up=(0,-.94,.341)
    toward=(0,.341,.94)
    for x,i in [(-.291,0),(.291,1),(-.801,2),(.801,3)]:
        w=.539 if abs(x)<.6 else .394
        p=(x,4.918,-19.954)
        axes=(X,flip(up),toward)
        box(METAL,STEEL,p,(w+.029,.336,.053),axes)
        box(CARBON,BLACK,along(p,toward,.033),(w,.325,.037),axes)
        sticker(along(p,toward,.056),X,up,w-.028,.255,i,toward,DISPLAY)
        for j in range(8):
            q=add(along(p,toward,.062),add(mul(X,(j-3.5)*w*.10),mul(up,-.145)))
            box(LAMP,ICE if j%3 else AMBER,q,(.022,.009,.008),axes)
    for s in (-1,1):
        box(CARBON,GRAPHITE,(s*.767,4.711,-19.486),(.436,.164,.711),cut=.21)
        sticker((s*.767,4.796,-19.647),X,Z,.329,.188,2 if s<0 else 3,Y,DISPLAY)
        for j in range(6):
            tube(METAL,NICKEL,(s*(.595+j*.065),4.789,-19.423),(s*(.595+j*.065),4.843,-19.452),.014,count=6)


def airlock():
    # The edge of this lift is 65 cm inboard of the foot spawn point.
    side=(Z,X,Y)
    box(HULL,shade,(8.239,-1.037,-12.),(4.966,1.212,5.486),side,.262,.127)
    box(CARBON,DARK,(8.865,-1.372,-12.),(3.832,.276,3.487),side,.335,.05)
    box(METAL,NICKEL,(9.027,-1.411,-12.),(3.312,.162,3.133),side,.372,.04)
    box(CARBON,BLACK,(9.109,-1.464,-12.),(3.029,.131,2.914),side,.403,.027)
    voyage_boarding.lock_frame(sys.modules[__name__])
    for s in (-1,1):
        tube(METAL,STEEL,(9.276,-2.619,-12+1.663*s),(9.289,-.415,-12+1.663*s),.064)
        lamp((9.157,-.073,-12+1.431*s),X,.069,AMBER)
    sticker((9.556,.381,-12.),NEG_Z,NEG_Y,.585,.249,8,X)
    box(HULL,light,(9.087,.379,-12.),(4.58,.923,.324),side,.38,.054)
    box(LAMP,WARM,(9.361,.185,-12.),(2.497,.147,.073),side)
    # Lock deck marker and local controls are readable from EVA distance.
    box(CARBON,BLACK,(8.921,-1.171,-10.139),(.23,.538,.296))
    sticker((9.038,-1.172,-10.139),NEG_Z,NEG_Y,.207,.291,3,X,DISPLAY)
    box(METAL,STEEL,(9.241,-2.769,-12.),(.553,.198,2.922))
    # Telescopic lift. In flight the platform folds flush behind the door.
    box(LIFT,GRAPHITE,(10.905,-10.329,-12.),(3.29,.142,3.015),cut=.148,bevel=.024)
    box(LIFT,STEEL,(10.9,-10.25,-12.),(3.23,.018,2.83),cut=.127)
    voyage_boarding.treads(sys.modules[__name__])
    for s in [-1,1]:
        z=-12+s*1.381
        rail(LIFT,(9.601,-10.25,z),(12.361,-10.25,z),1.017,.899)
        for y0,y1,r,c in [(-2.68,-5.923,.166,STEEL),(-5.933,-8.342,.126,NICKEL),(-8.344,-10.232,.084,STEEL)]:
            tube(SHAFT,c,(9.531,y0,z),(9.531,y1,z),r,count=10)
            tube(SHAFT,GRAPHITE,(9.531,y1+.092,z),(9.531,y1,z),r+.047,count=10)
        tube(SHAFT,DARK,(9.696,-2.68,z),(9.696,-10.232,z),.033)
        box(METAL,GRAPHITE,(9.18,-2.44,z),(.979,.425,.429),cut=.238)
        gear.lift_grips(sys.modules[__name__], z, s)
    box(LIFT,DARK,(9.541,-9.612,-10.683),(.235,1.305,.239),cut=.4)
    box(LIFT,NICKEL,(9.558,-8.929,-10.681),(.251,.254,.294),cut=.299)


def landing_shoe(sole):
    # Five replaceable pressure pads under a single load spreader. Keep the
    # 2.146 x 3.073 m footprint used by boarding/deck.rs and its rounded ends.
    x, _, z = sole
    for i in range(-2, 3):
        width = 1.746 if abs(i) == 2 else 2.146
        box(GEAR, DARK, (x, -10.303, z+i*.617), (width, .194, .577),
            cut=.92 if abs(i) == 2 else .26, bevel=.032)
    box(GEAR, GRAPHITE, (x, -10.196, z), (2.054, .145, 3.073), cut=.49, bevel=.041)
    box(GEAR, STEEL, (x, -10.041, z), (1.862, .243, 2.782), cut=.587, bevel=.071)
    gear.tow_eyes(sys.modules[__name__], sole)
    for side in (-1, 1):
        # Raised tie-downs with captive hex bolts and two amber wear markers.
        for i in (-1, 0, 1):
            lug = (x+side*.853, -9.979, z+i*.615)
            box(GEAR, GRAPHITE, lug, (.285, .312, .341), cut=.35, bevel=.034)
            tube(GEAR, NICKEL, along(lug, Y, .144), along(lug, Y, .193), .078, count=6, seated=True)
            if i:
                box(GEAR, "efab43", along(lug, X, side*.145), (.018, .085, .232))
        # Gussets straddle the rocker fore and aft. The flared ends bolt
        # through the spreader just inboard of its chamfer.
        for end in (-1, 1):
            a = add(sole, (side*.381, .315, end*.443))
            b = (x+side*.381, -9.898, z+end*1.143)
            girder(GEAR, shade, a, b, .159, .156)
            box(GEAR, accent, b, (.286, .157, .262), cut=.4, bevel=.037)
            tube(GEAR, STEEL, b, along(b, Y, .112), .065, count=6)


def accumulator(top, knee, socket, side):
    # A nitrogen reservoir sits aft of each knee, on the outboard brace.
    # The return line loops clear of the hinge before entering the lower
    # damper. All fittings stay in the same retractable mesh as the struts.
    a = add(top, (side*.79, -.607, 1.12))
    b = add(knee, (side*.74, .313, .461))
    tube(GEAR, accent, a, b, .176, count=12)
    for t in (.12, .75):
        saddle = mix(a, b, t+.05)
        girder(GEAR, GRAPHITE, saddle, along(saddle, Z, -.384), .162, .098)
        tube(GEAR, DARK, mix(a, b, t), mix(a, b, t+.102), .204, count=12)
        tube(GEAR, STEEL, mix(a, b, t+.02), mix(a, b, t+.08), .21, count=12)
    outlet = along(b, unit(sub(b, a)), .103)
    tube(GEAR, NICKEL, b, outlet, .163, .081, count=12)
    # Terminate inside the outboard ram instead of in free space beside it.
    gear.bind(batches[GEAR], 0., top, knee, gear.KNEE)
    travel = gear.KNEE * (outlet[1]-top[1]) / (knee[1]-top[1])
    gear.return_line(sys.modules[__name__], (
        outlet,
        add(knee, (side*.76, .063, .596)),
        add(knee, (side*.744, -.301, .609)),
        add(socket, (side*.13, .046, .414)),
        socket,
    ))
    gear.bind(batches[GEAR], travel, outlet, socket, gear.KNEE+(1-gear.KNEE)*gear.SOCKET)


def landing_gear():
    model = sys.modules[__name__]
    legs = batches[GEAR]
    legs.travel = []
    for s in [-1,1]:
        for j,(x,z) in enumerate(((3.723,-22.7),(6.012,-3.113),(9.716,20.263))):
            x*=s
            top=(x,-5.891,z)
            knee=(x+s*.537,-8.223,z+.431)
            sole=(x+s*1.126,-9.806,z+.725)
            box(HULL,shade,(x,-5.619,z),(2.846,1.079,5.31),cut=.612,bevel=.128)
            box(CARBON,BLACK,(x,-6.137,z),(2.13,.132,4.316),cut=.514)
            for k in [-1,1]:
                box(HULL,skin,(x+1.327*k,-6.097,z),(.592,.448,4.561),cut=.44)
                lamp((x+1.417*k,-6.33,z-.712),NEG_Y,.101)
            # Load-bearing trunnions, clamp bands, paired oleo struts.
            for a,w,travel in [(top,.357,0.),(knee,.296,gear.KNEE),(sole,.24,1.)]:
                for r,length,c in [(w,1.624,GRAPHITE),(.793*w,1.749,STEEL),(.424*w,1.824,NICKEL)]:
                    tube(GEAR,c,along(a,X,-length/2),along(a,X,length/2),r,count=12)
                gear.bind(legs, travel)
            for k in [-1,1]:
                gear.kingpin(model, along(top, X, k*.912), k, .138)
                gear.bind(legs, 0.)
                a,b,c=[along(p,X,k*.433) for p in [top,knee,sole]]
                tube(GEAR,STEEL,a,b,.277,.208,count=10)
                gear.bind(legs, 0., a, b, gear.KNEE)
                tube(GEAR,NICKEL,b,c,.146,count=10)
                tube(GEAR,GRAPHITE,mix(b,c,.611),c,.203,count=10)
                gear.bind(legs, gear.KNEE, b, c, 1.)
                tube(GEAR,STEEL,along(a,Z,1.625),b,.122)
                gear.bind(legs, 0., a, b, gear.KNEE)
                guide = mix(b,c,.32)
                tube(GEAR,NICKEL,along(a,Z,-1.498),guide,.087)
                gear.bind(legs, 0., a, guide, gear.KNEE+(1-gear.KNEE)*.32)
                elbow=along(mix(b,c,.444),Z,-.421)
                gear.torque_link(model, elbow, k)
                gear.bind(legs, gear.KNEE+(1-gear.KNEE)*.444)
                for u in (b,c): girder(GEAR,STEEL,u,elbow,.10)
                gear.bind(legs, gear.KNEE, b, c, 1.)
                for i in [.125,.357,.683,.795]:
                    tube(GEAR,GRAPHITE if i<.68 else accent,mix(a,b,i),mix(a,b,i+.057),.281,count=10)
                gear.bind(legs, 0., a, b, gear.KNEE)
            landing_shoe(sole)
            gear.bind(legs, 1.)
            _, pivot, foot = gear.outrigger(x, z, s, s)
            accumulator(top, knee, mix(pivot, foot, gear.SOCKET), s)
            # The front landing trunnions carry an optical altimeter.
            if j==0:
                tube(METAL,BLACK,(x,-5.801,z-2.219),(x,-5.8,z-2.586),.286,count=12)
                lamp((x,-5.798,z-2.589),NEG_Z,.128,ICE)


def attitude_cluster(p,n,right):
    # Three outward-facing attitude jets with scorched ceramic lips.
    side=unit(cross(n,right))
    box(CARBON,BLACK,p,(1.786,.16,.794),(right,n,side),.512,.037)
    for i in [-1,0,1]:
        base=along(p,right,i*.508)
        gear.nozzle(sys.modules[__name__], base, n)


def service_lane(s,x,y,z0,z1):
    # Real 84 cm maintenance gallery with tread plates, toe curb and grab rail.
    mid=(z0+z1)/2
    box(CARBON,BLACK,(s*x,y-.124,mid),(.977,.223,z1-z0),cut=.182)
    n=ceil((z1-z0)/.78)
    for i in range(n):
        z=z0+(z1-z0)*(i+.5)/n
        box(METAL,STEEL,(s*x,y-.026,z),(.871,.081,(z1-z0)/n-.044))
        if i%3==0:
            lamp((s*(x+.311),y+.019,z),Y,.041,WARM)
    rail(METAL,(s*(x+.419),y,z0),(s*(x+.419),y,z1))


def dorsal_ribs(s):
    """Shared shoulder surface, from the cockpit sill to the nozzle collars.

    Each row sets the inner lip (under the spine), a shallow crease above
    the motor, and the outer lip buried in the shoulder. Cross-sections
    share vertices so that a grazing light can travel over the full deck.
    """
    # The freighter has a second bank of drives. Leave its cargo rack and
    # the prospector's pressure cylinders above the outboard sill.
    wide = variant in (0,2)
    reach = (15.68,12.93,15.12,12.93)[variant]
    edge = (5.92,4.71,5.84,4.84)[variant]
    rise = (6.77,5.96,6.39,6.58)[variant]
    # z, inner x/y, high point x/y, outer x/y
    rows = [
        (-15.13, 5.65,4.23,  7.52,4.12, 8.83,3.42),
        (-12.61, 5.24,5.68,  7.67,4.63, 9.32,4.04),
        ( -8.17, 4.93,5.96,  7.82,5.72,10.23,4.82),
        ( -3.64, 4.16,5.43,  8.13,5.97,10.71,5.31),
        (  1.68, 4.12,6.27,  8.27,6.18,11.52,5.69),
        (  8.51, 4.16,6.28,  9.13,6.35,12.54,5.88),
        ( 10.84, 2.03,5.57,  9.46,6.29,12.73,5.69),
        ( 15.87, 3.15,6.54,  9.91,rise-.28,reach-.57,edge-.87),
        ( 19.64, 3.67,6.84, 10.47,rise,reach,edge-.19),
        ( 22.72, 3.67,6.84, 10.47,rise,reach,edge),
        ( 24.12, 3.67,6.84, 10.47,rise,reach,edge-.11),
        ( 27.28, 3.67,6.84, 10.36,rise-.44,reach-.34,edge-.85),
        ( 30.59, 3.21,6.31, 10.13,rise-1.49,14.51 if wide else 12.81,3.51),
        ( 31.81, 2.98,6.04,  9.92,4.35,13.53,3.13),
        ( 33.83, 2.41,5.71,  6.58,3.78, 8.08,2.78),
        ( 35.35, 2.07,4.91,  4.81,3.17, 6.04,2.45),
    ]
    ribs=[]
    for z,x,y,a,h,b,k in rows:
        # A long chamfer on the outboard half blends into the swept wing.
        rib=[(x,y), (x+.66*(a-x), h*.72+y*.28-.045),
             (a,h), (a+.43*(b-a),.70*h+.30*k), (b,k)]
        ribs.append([(s*u,v,z) for u,v in rib])
    return ribs


def dorsal_shell(s):
    ribs=dorsal_ribs(s)
    # Blend highlights along the length, keeping hard changes of slope
    # across each rib. This avoids a diagonal reflection on twisted panels.
    for i in range(len(ribs[0])-1):
        normals=[]
        for j,rib in enumerate(ribs):
            a,b=rib[i:i+2]
            fore=ribs[max(0,j-1)]
            aft=ribs[min(len(ribs)-1,j+1)]
            normals.append([unit(mul(cross(sub(aft[k],fore[k]),sub(b,a)),s))
                            for k in (i,i+1)])
        for j,(front,back) in enumerate(zip(ribs,ribs[1:])):
            a,b=front[i:i+2]
            d,c=back[i:i+2]
            colour=skin if i==0 or j in (0,6,12,13,14) else light
            if j==9 and i==3 and variant==0:
                colour=accent
            face(HULL,colour,[a,b,c,d],Y,smooth=normals[j]+normals[j+1][::-1])
    for front,back in zip(ribs,ribs[1:]):
        # Return lips are recessed below the pressure shell and cowls.
        for i,direction in [(0,-s),(-1,s)]:
            p,q=front[i],back[i]
            face(HULL,skin,[p,q,(q[0],2.33,q[2]),(p[0],2.33,p[2])],mul(X,direction))
    for rib,n in [(ribs[0],NEG_Z),(ribs[-1],Z)]:
        for p,q in zip(rib,rib[1:]):
            face(HULL,shade,[p,q,(q[0],2.33,q[2]),(p[0],2.33,p[2])],n)


def spine():
    # Layered pressure vessel. The bow and chine breaks are different on
    # each family. The common transfer lock occupies the straight 8 m side.
    nose=[5.65,6.17,5.39,5.78][variant]
    width=[6.13,6.84,5.87,6.26][variant]
    hull(HULL,[GRAPHITE,shade,GRAPHITE,DARK,shade,DARK,GRAPHITE,shade,GRAPHITE],[
        (-38.724,0,nose,-2.442,-.268),(-36.412,0,width,-2.895,.086),
        (-32.941,0,width+.37,-3.603,.651),(-29.241,0,width+.614,-4.457,1.237),
        (-25.117,0,7.113,-5.432,2.244),(-22.516,0,7.552,-5.821,2.741),
        (-18.613,0,7.822,-5.92,3.663),(-15.194,0,8.118,-5.956,3.887),
        (-8.931,0,8.247,-5.991,4.093),(-6.629,0,8.797,-5.977,4.383)],.373)
    hull(HULL,[shade,GRAPHITE,shade,DARK,GRAPHITE,shade,GRAPHITE,DARK,GRAPHITE],[
        (-6.512,0,8.682,-5.974,4.37),(-1.47,0,9.324,-6.114,4.814),
        (1.239,0,9.517,-6.126,4.992),(6.374,0,9.561,-6.075,5.056),
        (11.719,0,9.381,-6.092,4.831),(17.614,0,9.115,-5.826,4.692),
        (21.928,0,8.737,-5.61,4.27),(26.39,0,8.227,-5.557,4.01),
        (32.01,0,7.185,-4.986,3.718),(35.743,0,6.446,-4.372,3.074)],.353)
    # Belly armour and a service trench visible on foot.
    hull(HULL,[shade,DARK,shade,skin,GRAPHITE],[
        (-31.25,0,2.37,-4.841,-3.107),(-24.11,0,4.627,-5.924,-3.916),
        (-15.846,0,5.892,-6.16,-4.338),(-9.406,0,5.969,-6.284,-4.413),
        (13.065,0,6.533,-6.462,-4.22),(31.237,0,4.737,-5.614,-3.819)],.467)
    # Broad armoured prow. A recessed pressure strip spans the centre of
    # the cut face. The short corner bevels leave a positive-width leading edge.
    aperture=nose-.89
    box(CARBON,BLACK,(0,-1.354,-38.758),(aperture*2,.166,1.31),(X,Z,Y),.442,.043)
    for y,c in [(-.654,light),(-2.045,shade)]:
        box(HULL,c,(0,y,-38.786),(aperture*2-.325,.402,.437),(X,Z,Y),.536,.083)
    for s in (-1,1):
        # The sensor visor is set back between two thick pressure lips.
        box(HULL,skin,(s*(aperture-.31),-1.348,-38.786),(.911,.372,1.356),(X,Z,Y),.477,.047)
        box(METAL,GRAPHITE,(s*(aperture*.46),-1.365,-38.863),(aperture-.91,.093,.55),(X,Z,Y),.655)
        box(CARBON,BLACK,(s*(aperture*.46),-1.362,-38.911),(aperture-1.16,.037,.34),(X,Z,Y),.8)
        box(LAMP,ICE,(s*(aperture*.62),-1.267,-38.938),(aperture*.345,.028,.053))
        box(METAL,"bc8953",(s*(aperture-.904),-1.357,-38.911),(.137,.081,.612),(X,Z,Y),.417)
        voyage_bow.ranging_head(sys.modules[__name__], s, aperture)
        chine(s)
        box(CARBON,BLACK,(s*8.194,1.677,-14.475),(.723,1.461,8.441),cut=.56)
        window_row(s,8.556,1.945,-17.691,6,1.184)
        window_row(s,8.549,-.795,-19.294,4,1.214)
        box(HULL,skin,(s*8.47,.588,-17.332),(.539,.744,4.993),cut=.423,bevel=.064)
        # A narrow, subdued player ID band just below the windows.
        box(PAINT,WHITE,(s*8.757,.67,-17.301),(.043,.202,4.673))
        for j in range(5):
            z=-18.949+j*.843
            box(METAL,DARK,(s*8.37,-2.441,z),(.436,1.446,.292),cut=.253)
        lamp((s*8.561,2.031,-15.928),mul(X,s),.101,ICE)
        attitude_cluster((s*8.295,-1.319,-15.729),mul(X,s),Z)
        # Ventral purge pipes have insulated collars and chafe guards.
        for j in range(3):
            x=s*(2.911+.415*j)
            tube(METAL,[STEEL,GRAPHITE,COPPER][j],(x,-6.437,-10.224),(x,-6.491,17.601),.146,count=9)
        for i in range(11):
            box(CARBON,DARK,(s*3.324,-6.546,-9.744+i*2.501),(1.53,.29,.322),cut=.311)
        for z in [-8.,4.,12.]:
            grill((s*1.475,-6.484,z),NEG_Y,X,1.888,3.095,12)
            lamp((s*2.712,-6.519,z),NEG_Y,.071)
        box(HULL,skin,(s*7.722,2.558,-11.831),(1.915,1.328,6.676),cut=.351,bevel=.128)
        dorsal_shell(s)
    # Observation bay and inertial navigation array. These sit above the deck.
    hull(HULL,[skin,light,shade,skin],[
        (-5.424,0,4.534,4.213,6.075),(-.795,0,5.057,4.22,6.287),
        (1.665,0,5.034,4.43,6.683),(8.515,0,4.992,4.092,6.687),
        (10.714,0,4.27,4.081,5.421)],.248,clad=True)
    voyage_armour.docking_ring(sys.modules[__name__])
    for s in (-1,1):
        box(CARBON,DARK,(s*3.442,6.677,.817),(1.121,.166,1.441),cut=.528)
        tube(METAL,STEEL,(s*3.442,6.712,.817),(s*3.442,7.279,.817),.177,.102,count=12)
        tube(METAL,NICKEL,(s*3.442,7.272,.817),(s*3.442,7.95,.817),.063,.031, seated=True)
    bridge()
    airlock()
    landing_gear()


def hangar(s,z):
    # Deep side recess. The outer jamb is 4.8 m clear for a shuttle.
    n=mul(X,s)
    side=(Z,n,Y)
    def pos(x,y,d=0): return (s*x,y,z+d)
    def wall(mat,c,x,y,d,w,h,t,cut=0.,bevel=0.):
        box(mat,c,pos(x,y,d),(w,t,h),side,cut,bevel)
    wall(CARBON,DARK,13.876,-.171,0,12.571,7.211,2.309,.215,.117)
    wall(METAL,BLACK,15.145,-.136,0,11.513,5.999,.36,.263,.088)
    # Separate roller leaves. Gaps expose a dimly lit service bay and ducting.
    for i in range(7):
        y=2.363-.491*i
        wall(METAL,GRAPHITE if i%4 else STEEL,15.411,y,0,10.431,.457,.173,.248,.021)
        for d in [-3.883,-1.276,1.276,3.883]:
            wall(METAL,DARK,15.521,y,d,.311,.391,.067)
    sticker(pos(15.575,1.171,0),mul(Z,-s),NEG_Y,3.814,1.654,9,n)
    for k in [-1,1]:
        wall(HULL,skin,15.954,-.093,k*5.434,1.173,5.617,2.431,.283,.129)
        wall(METAL,STEEL,17.201,-.093,k*5.434,.519,4.943,.195,.376,.041)
        for j in range(7):
            wall(CARBON,DARK,17.326,-2.12+j*.673,k*5.434,.626,.236,.112)
            if j%2==0:
                lamp(pos(17.411,-2.12+j*.673,k*5.434),n,.091,AMBER if j!=6 else ICE)
        wall(HULL,light,16.017,k*3.016-.09,0,12.123,1.169,2.738,.381,.134)
        wall(METAL,accent,17.401,k*3.002-.091,0,10.484,.226,.057)
        wall(LAMP,ICE,16.862,2.42,k*2.726,3.221,.072,.139)
        for j in range(4):
            # Control consoles visible inside the bottom of the opening.
            wall(CARBON,GRAPHITE,15.599,-1.884,k*(.588+j*1.097),.965,1.094,.408,.121,.031)
            face(LAMP,WARM if j%2 else TEAL,[pos(15.807,-1.568+h,k*(.588+j*1.097)+u)
                 for u,h in ((-.228,-.04),(.228,-.04),(.228,.04),(-.228,.04))],n)
    box(METAL,STEEL,pos(16.389,-2.58),(2.383,.208,9.966),cut=.418,bevel=.048)
    for j in range(15):
        face(HULL,accent,[pos(x,-2.471,-4.347+j*.621+u)
             for x,u in ((17.236,-.178),(17.472,-.08),(17.472,.178),(17.236,.08))],Y)
    voyage_boarding.apron(sys.modules[__name__], z)
    box(HULL,shade,pos(15.057,3.408),(3.852,1.138,11.347),cut=.449,bevel=.156)
    service_lane(s,15.829,4.034,z-4.251,z+4.251)
    grill(pos(14.209,4.013,1.443),Y,X,1.261,4.582,18)


def engine(s,x,y,r):
    voyage_drive.engine(sys.modules[__name__],s,x,y,r)


def fairing(s,stations,colors,service=None):
    """Asymmetric loft. Each station specifies z, inner and outer edges,
    keel and crown. A deep return along the outside catches reflected sky
    beneath a broad ceramic bevel. The underside stays in shadow."""
    profile=((0,.28),(.02,.74),(.18,.95),(.23,1.),(.59,.961),
             (.933,.662),(1.,.564),(.995,.445),(.901,.332),
             (.634,.055),(.483,0.),(.171,.044))
    rings=[[(s*(x+(b-x)*u),lo+(hi-lo)*v,z) for u,v in profile]
           for z,x,b,lo,hi in stations]
    assert len(colors)==len(rings)-1
    for bay,(a,b,color) in enumerate(zip(rings,rings[1:],colors)):
        center=mean(a+b)
        for i in range(len(a)):
            k=(i+1)%len(a)
            points=[a[i],a[k],b[k],b[i]]
            panel=mean(points)
            n=unit(cross(sub(a[k],a[i]),sub(b[i],a[i])))
            if dot(n,sub(panel,center))<0: n=flip(n)
            if i in (3,4):
                # Flush dark joints between large removable panels.
                face(HULL,DARK,points,n)
                # Leave the broadest faces uninterrupted. A few removable
                # cassettes sit on dark flanges beside the drive housings.
                if i==4 and bay==service:
                    def cover(u,v):
                        return mix(mix(a[i],a[k],u),mix(b[i],b[k],u),v)
                    def panel_section(u,v,w,h,c,depth):
                        corners=[cover(u,v),cover(w,v),cover(w,h),cover(u,h)]
                        plate(HULL,c,corners,n,depth,.036)
                    panel_section(.01,.01,.99,.256,color,.128)
                    panel_section(.01,.269,.55,.99,color,.128)
                    panel_section(.56,.654,.99,.99,skin,.128)
                    # A replacement hatch and the recessed cooling slot
                    # share the same support surface as the surrounding skin.
                    panel_section(.593,.304,.954,.56,
                                  "944b3b" if s<0 else "a9a292",.078)
                    for u in (.608,.712,.816,.92):
                        p,q=[along(cover(u,f),n,.048) for f in (.582,.635)]
                        girder(METAL,STEEL if u!=.712 else COPPER,p,q,.064,.089)
                else:
                    plate(HULL,color,[mix(p,panel,.006) for p in points],n,.052,.022)
            elif i==5:
                face(HULL,skin if color==light else GRAPHITE,points,n)
            elif i==6:
                face(CARBON,BLACK,points,n)
                start,end=[mix(r[i],r[k],.23) for r in (a,b)]
                girder(METAL,"bc8953",start,end,.063,.081)
            else:
                face(HULL,[DARK,skin,skin,None,None,None,None,GRAPHITE,
                           shade,GRAPHITE,DARK,GRAPHITE][i],points,n)
    face(HULL,GRAPHITE,rings[0],NEG_Z)
    face(HULL,GRAPHITE,rings[-1],Z)


def tank(s,x,y,z0,z1,r):
    # Titanium load bands around a shielded cylindrical ore canister.
    p=lambda z:(s*x,y,z)
    for a,b,w,h,c in [(z0,z0+.547,.478,.832,STEEL),(z0+.547,z0+1.421,.832,1.,shade),
                       (z0+1.421,z1-1.183,1.,1.,skin),(z1-1.183,z1,1.,.671,GRAPHITE)]:
        tube(HULL,c,p(a),p(b),w*r,h*r,24,cap=False)
    for z,k in [(z0,.51),(z1,.699)]:
        tube(METAL,STEEL,p(z-.227),p(z+.191),k*r,count=24)
        tube(METAL,DARK,p(z-.321),p(z+.32),k*.689*r,count=16)
    for i in range(6):
        z=z0+1.379+(z1-z0-3.079)*i/5
        tube(METAL,STEEL,p(z),p(z+.218),r*1.066,count=24,cap=False)
    for i in range(12):
        side=(cos(i*tau/12),sin(i*tau/12),0.)
        a,b=[along(p(z),side,r*1.044) for z in [z0+1.366,z1-1.216]]
        tube(METAL,GRAPHITE if i%3 else COPPER,a,b,.081,count=8)


def drive_block(s,x,z,r,y):
    # Structural motor casing below the common armoured roof.
    hull(HULL,[DARK,GRAPHITE,shade,GRAPHITE,DARK,shade,GRAPHITE],[
        (z,s*x,1.12*r,y-.85*r,y+1.12*r),
        (z+.693,s*x,1.301*r,y-1.061*r,y+1.281*r),
        (z+2.746,s*x,1.422*r,y-1.359*r,y+1.46*r),
        (21.119,s*x,1.419*r,y-1.513*r,y+1.482*r),
        (24.763,s*x,1.377*r,y-1.489*r,y+1.457*r),
        (28.974,s*x,1.355*r,y-1.427*r,y+1.353*r),
        (30.243,s*x,1.312*r,y-1.376*r,y+1.329*r),
        (31.644,s*x,1.238*r,y-1.217*r,y+1.217*r)],.557)
    # The inboard motors share their roof with the main deck. Only the
    # freighter's second pair extend past its edge.
    if x > 14:
        def bulkhead(u,dx,w,h):
            return (u,x+(dx-w)*r,x+(dx+w)*r,y+.45*r,y+h*r)
        fairing(s,[
            bulkhead(z-.049,-.14,.44,1.55),bulkhead(z+.693,-.09,.66,1.88),
            bulkhead(z+2.746,.022,.904,2.27),bulkhead(21.119,.116,.946,2.42),
            bulkhead(24.763,.183,1.09,2.35),bulkhead(28.974,.04,1.164,2.01),
            bulkhead(30.243,.012,1.109,1.84),bulkhead(31.713,0.,.921,1.47)],
            [GRAPHITE,skin,light,light,skin,GRAPHITE,DARK],service=3)
        # Recessed throat under the forward lip, with a narrow copper sill.
        q=(s*(x-.166*r),y+1.276*r,z-.073)
        box(CARBON,BLACK,q,(r*.951,.284,r*.643),(X,NEG_Z,Y),.581,.073)
        for k in (-1,0,1):
            box(METAL,GRAPHITE,add(q,(0,k*.133*r,-.157)),(.686*r,.063,.055))
        box(METAL,"bc8953",add(q,(0,-.219*r,-.154)),(.623*r,.071,.052))
    engine(s,x,y,r)


def tender_module(s,x,z,y):
    # Standard 6.1 m pressurised coffins with corner lift points, diagonal
    # bracing, thermal shutters and a stamped unit number.
    box(CARBON,DARK,(s*x,y,z),(5.015,4.783,6.252),cut=.185)
    box(HULL,light,(s*x,y+.191,z),(5.173,4.443,5.813),cut=.157)
    for a in [-1,1]:
        for b in [-1,1]:
            box(METAL,GRAPHITE,(s*x+a*2.365,y+.152,z+b*2.729),(.522,5.17,.561),cut=.383)
            box(METAL,STEEL,(s*x+a*2.365,y+2.752,z+b*2.729),(.366,.068,.416))
    for i in range(6):
        box(METAL,shade,(s*(x+2.609),y+.141,z-2.191+i*.883),(.144,3.846,.239))
    # The roof of the lower row is buried against the upper row and
    # motor bed. Its grilles would intersect the floor of the next hold.
    if y < 0:
        return
    box(HULL,shade,(s*x,y+2.43,z),(3.585,.324,5.574),cut=.312,bevel=.081)
    grill((s*x,y+2.632,z-.582),Y,X,2.874,2.975,9)
    sticker((s*x,y+2.602,z+1.701),X,Z,2.042,.514,4+variant,Y)


def airframe(s):
    # Primary shoulder ties the crew vessel to the propulsion spine.
    hpos=11.42 if variant==2 else 4.47
    hull(HULL,[GRAPHITE,shade,GRAPHITE,DARK,shade,GRAPHITE,DARK,shade,GRAPHITE],[
        (-7.91,s*8.04,1.131,-2.714,1.86),(-5.092,s*9.113,2.832,-3.572,2.663),
        (-2.16,s*10.547,3.017,-4.121,3.248),(1.332,s*10.311,3.412,-4.561,4.219),
        (6.894,s*10.608,3.411,-4.844,4.512),(11.78,s*10.585,3.213,-5.182,4.363),
        (15.183,s*10.634,3.524,-5.456,4.107),(21.261,s*10.691,3.715,-5.671,3.938),
        (27.518,s*10.323,3.535,-4.94,3.951),(32.463,s*10.111,2.874,-3.85,3.02)],.503)
    if s > 0:
        hangar(s,hpos)
    # Outer port approach lights. Their colour reflects the side of the hull.
    if s > 0:
        lamp((s*17.312,3.478,hpos-4.585),X,.119,"7fbba1")
    if variant==0:
        drive_block(s,10.18,13.287,3.026,-.281)
    elif variant==1:
        # The carrier's outer sponsons wrap the underside of the
        # two cargo rows. Leave the container sockets and end clamps free.
        fairing(s,[
            (10.771,13.31,20.93,-3.27,2.762),(13.84,11.82,22.62,-4.278,3.22),
            (19.206,10.69,23.49,-4.741,3.856),(23.618,9.99,22.96,-4.133,3.769),
            (29.39,9.81,20.67,-3.64,3.348)], [shade,light,skin,GRAPHITE])
        for x in (15.126,20.406):
            for z in (13.61,20.241):
                tender_module(s,x,z,2.638)
        for z in (14.982,21.679):
            tender_module(s,20.713,z,-2.349)
        fairing(s,[
            (-31.236,5.89,7.46,-1.79,.94),(-29.614,5.98,8.64,-2.14,1.37),
            (-23.153,6.19,9.44,-2.19,2.44),(-20.621,7.16,8.75,-2.17,2.61)],
            [GRAPHITE,light,shade])
        drive_block(s,10.024,14.716,2.62,-.619)
        drive_block(s,17.01,17.432,2.359,-.346)
    elif variant==2:
        # The rangefinder occupies the starboard cheek opposite the bay.
        if s > 0:
            hull(HULL,[GRAPHITE,shade,light,skin,GRAPHITE],[
                (-6.491,10.427,.529,-.688,1.287),(-4.251,12.522,1.983,-1.62,2.184),
                (-1.773,13.562,2.777,-2.128,2.984),(1.187,13.912,3.631,-2.979,3.383),
                (3.871,13.918,3.215,-3.272,3.119),(6.128,13.619,2.199,-3.034,2.791)],.636,clad=True)
        # Forward shadow slit and auxiliary angular rangefinder.
        hull(HULL,[DARK,skin,shade,skin],[
            (-38.795,s*2.181,.872,-1.119,-.799),(-36.621,s*3.69,1.361,-1.348,.227),
            (-31.193,s*4.427,1.193,-1.241,1.748),(-27.381,s*4.813,1.431,-.679,2.054),
            (-24.53,s*5.216,1.24,-.651,2.398)],.422,clad=True)
        drive_block(s,10.261,15.104,2.688,-.358)
    else:
        # Deep survey vessel, telescoping prospector booms and shielded mills.
        fairing(s,[
            (10.923,12.352,20.49,-3.722,2.43),(13.971,11.288,21.725,-4.478,2.667),
            (20.296,10.822,22.806,-4.262,3.119),(25.179,9.89,21.68,-3.957,1.207),
            (28.589,10.102,18.132,-3.546,.686)],[shade,light,skin,GRAPHITE])
        for x in [14.925,19.959]:
            tank(s,x,3.142,11.772,26.413,2.06)
        for z in [13.816,19.212,24.552]:
            box(METAL,GRAPHITE,(s*17.441,5.31,z),(10.963,.473,.635),cut=.46)
        drive_block(s,10.183,14.226,3.01,-.437)


def ventral_cabinet(s,z,axis,panel_length,door_count=3):
    # Outboard service recess for fine hydraulic lines with headroom for EVA.
    n=mul(X,s)
    p=(s*axis,-4.322,z)
    axes=(Z,n,Y)
    box(CARBON,BLACK,p,(panel_length,.413,1.311),axes,.571,.074)
    for j in range(door_count):
        dz=((j+.5)/door_count-.5)*(panel_length-.243)
        q=add(p,(s*.249,0,dz))
        box(HULL,shade,q,((panel_length-.373)/door_count-.072,.128,1.163),axes,.302,.04)
        box(METAL,STEEL,add(q,(s*.085,-.376,0)),(.554,.048,.144),axes)
        box(CARBON,BLACK,add(q,(s*.119,-.374,0)),(.392,.022,.067),axes)
        if j==1:
            sticker(add(q,(s*.088,.097,0)),mul(Z,-s),NEG_Y,.932,.476,11,n)


def bow_fittings(s):
    box(CARBON,DARK,(s*8.239,-2.491,-16.183),(.769,1.312,1.994),cut=.566,bevel=.113)
    for i in range(4):
        tube(METAL,STEEL,(s*(7.529+i*.216),-3.383,-18.814),(s*(7.529+i*.216),-3.222,-14.568),.079)
    lamp((s*8.694,-1.284,-14.716),mul(X,s),.092,AMBER)
    ventral_cabinet(s,-13.009,7.969,5.442)
    # Mount the shield, locks and maintenance fittings on the same sloping
    # datum as the foredeck. Its outline follows the hull's expanding beam.
    slope=(3.218+.116)/(38.701-23.580)
    n=unit((0,1,-slope))
    f=unit((0,slope,1))
    def deck(x,z,h):
        return along((x,-.116+(z+38.701)*slope,z),n,h)

    if s<0:
        # A single clipped thermal shield sits over a rolled titanium lip.
        # The full-width leading edge is blunt and carries no centre seam.
        outline=[(2.01,-37.976),(3.012,-36.848),(4.12,-29.858),
                 (3.217,-28.053),(2.26,-27.695)]
        contour=outline+[(-x,z) for x,z in reversed(outline)]
        def cover(mat,c,inset,h,depth,bevel):
            points=[deck(x*inset,-32.5+(z+32.5)*inset,h) for x,z in contour]
            plate(mat,c,points,n,depth,bevel)
        cover(HULL,shade,1.,-.016,.242,.074)
        cover(METAL,STEEL,.957,.207,.094,.037)
        voyage_bow.foredeck(sys.modules[__name__], deck, n, f)
        voyage_bow.chin(sys.modules[__name__])

        # Short radiator pack to port with angled vanes. The opposite side
        # has a round, captive service coupler, rather than a mirrored pack.
        c=deck(-2.234,-25.671,.072)
        box(HULL,shade,c,(3.024,.188,2.418),(X,n,f),.52,.074)
        box(CARBON,BLACK,along(c,n,.171),(2.579,.17,1.919),(X,n,f),.39,.047)
        rake=unit(add(n,mul(f,-.41)))
        for k in range(5):
            q=along(along(c,n,.271),f,.334*(k-2))
            box(HULL,"777c81",q,(2.085,.115,.247),(X,rake,unit(cross(X,rake))),.42,.019)
    else:
        for h,r,d,c in [(-.026,1.218,.172,shade),(.145,1.063,.054,STEEL),
                        (.197,.936,.058,DARK),(.253,.767,.093,skin)]:
            tube(HULL,c,deck(2.064,-25.645,h),deck(2.064,-25.645,h+d),r,count=12)
        box(METAL,shade,deck(2.064,-25.645,.347),(1.141,.091,.244),(X,n,f),.61,.018)
    voyage_bow.crash_rail(sys.modules[__name__], s, deck)
    voyage_bow.fittings(sys.modules[__name__], s)
    # Flush lock tabs follow the sheared trailing corners of the cover.
    p=deck(s*3.073,-29.763,.679)
    box(METAL,GRAPHITE,p,(.355,.099,.939),(X,n,f),.385,.027)
    box(METAL,STEEL,along(p,n,.068),(.183,.069,.623),(X,n,f),.429,.023)


def chine(s):
    """One closed forebody with a single sweep into the shoulder casting."""
    # First and last widths fix the blunt cut and shoulder junction. Each
    # intermediate rib lies on the same line in plan, including the lamp rail.
    nose=(6.006,6.31,5.92,6.17)[variant]
    sweep=(12.82-nose)/(38.701-14.163)
    slope=(3.218+.116)/(38.701-23.580)
    # z, crown at the bridge, waist, keel. Ahead of the bridge the crown
    # is planar. Lift the underside clear of the windows and transfer lock.
    stations=[
        (-38.701,None,-1.385,-2.469),
        (-36.270,None,-1.133,-3.084),
        (-33.480,None,-.874,-3.742),
        (-28.290,None,-.354,-4.367),
        (-23.580,None,.336,-4.065),
        (-19.710,4.037,1.573,-1.146),
        (-18.980,4.126,2.091,.318),
        (-17.950,4.208,3.154,2.328),
        (-15.440,4.280,3.257,2.521),
        (-14.163,4.258,3.463,2.761)]
    rings=[]
    for z,roof,belt,keel in stations:
        w=nose+(z+38.701)*sweep
        if roof is None:
            roof=-.116+(z+38.701)*slope
        height=roof-belt
        section=[
            (0,roof),(.535,roof),(.627,roof-.082),
            # Constant transverse slope on the marked facet keeps the
            # guides flush even as the beam grows. Ease it into the sill.
            (.864,roof-min(.32*height,.082+.067*w)),(.966,belt+.414*height),
            (1.,belt+.27*height),(1.,belt-.113),(.962,belt-.302),
            (.721,keel+.097),(.612,keel),(0,keel)]
        rings.append([(s*w*u,y,z) for u,y in section])
    for j,(a,b) in enumerate(zip(rings,rings[1:])):
        # The long break between the top and side faces stays closed.
        deck=skin if j<5 else light
        brow=skin if j in (0,4,8) else light
        for i,c in enumerate((deck,deck,brow,skin,shade,GRAPHITE,shade,skin,shade,GRAPHITE)):
            p,q=a[i:i+2]
            normal=(s*(p[1]-q[1]),s*(q[0]-p[0]),0)
            face(HULL,c,[p,q,b[i+1],b[i]],normal)
        if j==2:
            # A short two-weight guide mark follows the outboard facet.
            n=unit(mul(cross(sub(b[2],a[2]),sub(a[3],a[2])),s))
            def guide(u,t):
                p=mix(mix(a[2],a[3],u),mix(b[2],b[3],u),t+u*.29)
                return along(p,n,.009)
            for t,width,c in [(.19,.143,accent),(.374,.038,shade)]:
                face(HULL,c,[guide(.045,t),guide(.957,t),
                             guide(.957,t+width),guide(.045,t+width)],n)
        if j in (1,4):
            n=unit((s,0,-sweep))
            for u in (.32,.446):
                p=mix(mix(a[5],a[6],.54),mix(b[5],b[6],.54),u)
                lamp(p,n,.103,ICE)
    face(HULL,shade,rings[0],NEG_Z)
    face(HULL,skin,rings[-1],Z)


def shoulder(s):
    # The pressure hangar sits between the two separated blades. A second
    # raised chine sweeps back over the first with an open slot between them.
    station=-2.944 if s < 0 else (5.45 if variant==2 else -1.504)
    hull(HULL,[GRAPHITE,shade,skin,skin],[
        (station-7.911,s*8.932,.608,-1.225,.963),
        (station-5.991,s*9.871,1.91,-2.126,1.924),
        (station-4.028,s*11.111,2.476,-3.203,2.823),
        (station-.793,s*12.762,3.202,-3.493,3.246),
        (station+1.282,s*13.287,2.534,-3.521,3.279)],.684,clad=True)
    # Open channel between the upper and lower forward spars.
    for k in (1,-1):
        a=(s*9.712,k*.917,station-8.72)
        b=(s*17.012,k*2.678,station+1.734)
        p,q=add(a,(0,-k*.236,0)),add(b,(0,-k*.286,0))
        girder(METAL,BLACK,p,q,1.234,.799)
        girder(HULL,skin if k>0 else GRAPHITE,a,b,1.185,.617)
        n=unit((s,0,-.68))
        r,t=along(p,n,.601),along(q,n,.609)
        girder(METAL,STEEL,r,t,.211,.191)
        tube(LAMP,"8db5bf",mix(r,t,.128),mix(r,t,.772),.048,count=6)
        for j in range(4):
            u=.239+.157*j
            girder(CARBON,GRAPHITE,along(mix(r,t,u),Y,-.26),along(mix(r,t,u+.038),Y,.267),.119,.166)
    voyage_armour.shoulder(sys.modules[__name__],s)
    # Ventral service trusses carry transverse coolant lines under the deck.
    for j in range(3 if s > 0 else 1):
        z=station+1.843+j*4.464 if s > 0 else -2.364
        p=(s*7.914,-5.237,z-.693)
        q=(s*15.435,-3.332,z+.801)
        girder(CARBON,GRAPHITE,p,q,.813,.57)
        for k in [-1,1]:
            tube(METAL,STEEL,add(p,(0,-.111,k*.41)),add(q,(0,-.111,k*.41)),.128)
        lamp(add(q,(0,-.419,0)),NEG_Y,.119)
    # Project the ceramic lips beyond the ventral skin. The deeper
    # booster keel and the aft port bay need longer projecting sockets.
    if s < 0:
        jets = ((-2.64, -4.683), (9.81, -5.09))
    elif variant == 2:
        jets = ((7.767, -4.95), (12.933, -5.32))
    else:
        jets = ((.813, -4.683), (5.979, -4.683))
    for z, y in jets:
        # A stepped socket reaches from the base plate into the taper
        # of the pressure shell even at the shallow forward port station.
        top = -3.341 if z < 1. else -4.067
        box(HULL, shade, (s*12.197, (top+y+.029)/2, z),
            (1.973, top-y-.029, .923), (X, NEG_Y, Z), cut=.402, bevel=.093)
        attitude_cluster((s*12.197, y, z), NEG_Y, X)
    # Side cowling inspection panels and recessed lower-deck gangway.
    if variant!=2:
        n=unit((s,0,-.278))
        f=unit((s*.278,0,1.))
        p=(s*10.434,-.196,-6.921)
        box(METAL,DARK,p,(3.915,1.019,3.421),(f,n,Y),.366,.082)
        box(HULL,skin,along(p,n,.509),(3.547,.228,3.104),(f,n,Y),.366,.073)
        for j in [-1,1]:
            q=add(along(p,n,.644),(0,.738*j,0))
            box(CARBON,BLACK,q,(2.839,.091,1.126),(f,n,Y),.327)
            if j==1:
                sticker(along(q,n,.054),mul(f,-s),NEG_Y,2.557,.696,4+variant,n)
            else:
                grill(along(q,n,.079),n,f,2.563,.843,4)
    # Segmented metallic hose sockets around the lock decking.
    for j in range(5):
        a=(s*(8.098+.274*j),-3.18,-9.735)
        b=(s*(8.312+.286*j),-3.424,-5.719)
        tube(METAL,STEEL if j!=2 else COPPER,a,b,.118,count=9)
        for k in (.12,.449,.861):
            tube(CARBON,DARK,mix(a,b,k),mix(a,b,k+.072),.145)


def underframe():
    # Each trunnion transfers load through a V brace and a telescopic shoe.
    model = sys.modules[__name__]
    legs = batches[GEAR]
    for s in (-1,1):
        for x,z in ((3.723,-22.7),(6.012,-3.113),(9.716,20.263)):
            x*=s
            for side in (-1,1):
                top, knee, foot = gear.outrigger(x, z, s, side)
                girder(GEAR,GRAPHITE,top,knee,.269,.346)
                tube(GEAR,STEEL,top,knee,.181,count=10)
                gear.bind(legs, 0., top, knee, gear.KNEE)
                tube(GEAR,NICKEL,knee,foot,.147,count=10)
                tube(GEAR,GRAPHITE,mix(knee,foot,gear.GLAND),foot,.196,count=10)
                gear.bind(legs, gear.KNEE, knee, foot, 1.)
                gear.gland(model, knee, foot)
                gear.bind(legs, gear.KNEE+(1-gear.KNEE)*gear.GLAND)
                p=add(knee,(side*.177,0,0))
                tube(GEAR,DARK,knee,p,.36,count=12)
                tube(GEAR,NICKEL,p,along(p,X,.051*side),.217,count=12)
                gear.kingpin(model, along(p, X, .051*side), side, .157)
                for i in range(8):
                    a=i*tau/8
                    q=add(p,(0,.294*cos(a),.294*sin(a)))
                    # The hex head is wholly inside the 360 mm disc at
                    # the mounting plane; avoid coplanar caps beneath it.
                    tube(GEAR,STEEL,q,along(q,X,.025*side),.045,count=6,seated=True)
                gear.bind(legs, gear.KNEE)
            a=(x,-6.304,z-.877)
            b=(x+.82*s,-9.267,z+.223)
            for side in [-1,1]:
                c=add(a,(side*.418,0,0));d=add(b,(side*.418,0,0))
                girder(GEAR,shade,c,d,.524,.218)
                if side == s:
                    gear.brace(model, c, d, side)
                tube(GEAR,COPPER,add(c,(0,0,-.206)),add(d,(0,0,-.206)),.06,count=7)
            gear.bind(legs, 0., a, b, 1.)
            box(GEAR,GRAPHITE,(x+s*.959,-9.441,z+.591),(1.369,.723,1.294),cut=.497,bevel=.182)
            # The lower shroud telescopes over the ankle. At full bump a
            # rigid translation would push it straight through the knee.
            gear.bind(legs, gear.KNEE, knee, foot, 1.)
    # Twin retracted guide beams secure the elevator frame against lateral load.
    for k in (-1,1):
        p=(9.531,-3.162,-12+k*1.381)
        q=(9.531,-10.046,p[2])
        girder(SHAFT,GRAPHITE,add(p,(-.234,0,0)),add(q,(-.234,0,0)),.253,.224)
        for i in range(6):
            u=mix(p,q,i*.177)
            box(SHAFT,STEEL,add(u,(-.091,0,0)),(.558,.161,.414),cut=.311)
        # Keep the walking route open at the front and aft edges.
        box(LIFT,STEEL,(12.131,-9.696,-12+k*1.384),(.636,.785,.148),cut=.29)
        box(LIFT,accent,(12.131,-9.422,-12+k*1.384),(.638,.123,.181))
    # Deck utility holds and parallel belly spines break up the broad underside.
    for s in [-1,1]:
        ventral_cabinet(s,7.397,8.416,7.134,5)
        for z in [-17.051,-4.118,9.437,21.962]:
            box(CARBON,DARK,(s*5.239,-6.019,z),(1.38,.68,6.816),cut=.539,bevel=.157)
            for i in range(4):
                box(METAL,STEEL,(s*5.239,-6.38,z-2.403+i*1.515),(1.101,.162,.271))
            lamp((s*5.263,-6.446,z-1.867),NEG_Y,.082)
    hatch((0,-6.431,-2.46),1.599,NEG_Y)


def service_trench(p, right, n, width, length, salt):
    """Exposed supply and return, removable avionics trays and bridge clips."""
    f = unit(cross(right, n))
    frame = (right,n,f)
    rnd = Random(salt+variant*31)
    def at(x,y,z): return add(p,add(mul(right,x),add(mul(n,y),mul(f,z))))
    box(CARBON,BLACK,p,(width,.278,length),frame,.48,.027)
    for x in [-.451,.451]:
        girder(METAL,GRAPHITE,at(width*x,.201,-length*.481),at(width*x,.201,length*.481),.128,.237)
    for i in range(3):
        x = width*(-.327+i*.104)
        y = .268+rnd.uniform(-.045,.084)
        bend = rnd.uniform(-.22,.02)*length
        guide = [at(x,.078,-length*.488),at(x,y,-length*.424),
                 at(x,y,bend),at(x+.148,y,bend+.451),at(x+.148,y,length*.462)]
        for a,b in zip(guide,guide[1:]):
            tube(METAL,[STEEL,COPPER,NICKEL][i],a,b,.075,count=6,cap=False)
        for a in (guide[1],guide[-1]):
            tube(METAL,GRAPHITE,along(a,f,-.108),along(a,f,.062),.111,count=8)
    j = -.44*length
    while j < length*.334:
        span = min(length*.447-j,rnd.uniform(.694,1.723))
        z = j+span*.5
        h = rnd.uniform(.18,.426)
        a = width*.231
        box(METAL,rnd.choice([STEEL,DARK,GRAPHITE]),at(a,.138+h*.5,z),
            (width*.332,h,span-.046),frame,.34,.038)
        if rnd.random()<.47:
            for i in range(4):
                box(METAL,NICKEL if i==1 else shade,at(a,.154+h,z+span*(i-1.5)*.181),
                    (width*.251,.081,.072),frame)
        else:
            tube(METAL,GRAPHITE,at(a,.128+h,z),at(a,.239+h,z),.239,count=10)
            tube(METAL,STEEL,at(a,.239+h,z),at(a,.282+h,z),.173,count=10)
        if rnd.random()<.55:
            girder(METAL,STEEL,at(width*-.465,.432,j),at(.118,.432,j+.131),.084,.127)
        j+=span


def sensor_array():
    # Offset duplex phased receiver in an open, canted gimbal on the port side.
    base=(-4.771,6.092,11.162)
    tube(METAL,GRAPHITE,along(base,Y,-.671),along(base,Y,.341),1.123,.829,count=16)
    tube(METAL,STEEL,along(base,Y,.343),along(base,Y,.472),.912,count=16)
    p=add(base,(-.097,1.334,.277))
    n=unit((-.612,.431,-.664))
    u=unit(cross(n,Y))
    t=unit(cross(u,n))
    for k in [-1,1]:
        a=along(add(base,(0,.349,0)),u,k*.561)
        b=along(p,u,k*.637)
        girder(METAL,DARK,a,b,.247,.196)
        tube(METAL,STEEL,b,along(b,u,.162*k),.221,count=10)
    frame=(u,n,t)
    # Paired offset feeds and slats, with real clearance between the leaves.
    for k in [-1,1]:
        x=1.223 if k<0 else .986
        a=along(p,u,x*k)
        box(CARBON,BLACK,a,(x*2-.076,.274,1.798),frame,.357,.097)
        box(HULL,shade,along(a,n,.182),(x*2-.157,.112,1.691),frame,.334,.042)
        for i in range(7):
            q=add(a,add(mul(n,.271),mul(t,(i-3)*.199)))
            girder(METAL,light if i%3 else STEEL,along(q,u,-x+.186),along(q,u,x-.186),.094,.107)
        girder(METAL,STEEL,along(a,n,.342),along(p,n,.943),.064)
    tube(METAL,STEEL,p,along(p,n,1.253),.074,count=8)
    tube(METAL,GRAPHITE,along(p,n,1.069),along(p,n,1.327),.172,count=10)
    lamp(along(p,n,1.328),n,.101,TEAL)
    for i in range(3):
        a=(2.838+.29*i,6.386,-7.173+.469*i)
        b=add(a,(.123,.639+i*.716,.448+i*.372))
        tube(METAL,STEEL,a,b,.069,.031,count=6)
        tube(METAL,GRAPHITE,a,mix(a,b,.355),.131,.076,count=8)
        if i==2: lamp(b,Y,.055,"ea5946")


def equipment():
    # Service access remains on the sides, below the belt.
    sensor_array()
    for s in (-1,1):
        service_trench((s*7.248,-3.233,-19.694),Z,mul(X,s),2.368,1.997,541+s)
        # Diagonal blast lips on the starboard hangar only.
        if s < 0:
            continue
        h=11.42 if variant==2 else 4.47
        for k in [-1,1]:
            a=(s*17.337,-2.834,h+k*4.358)
            b=(s*17.376,-.922,h+k*5.793)
            girder(HULL,shade,a,b,.532,.714)
            c=(s*17.404,2.613,h+k*4.119)
            d=(s*17.226,.781,h+k*5.716)
            girder(HULL,light,c,d,.817,.922)
            girder(METAL,GRAPHITE,add(c,(s*.439,0,0)),add(d,(s*.439,0,0)),.177,.341)
            for i in range(3):
                q=add(mix(c,d,.258+i*.179),(s*.519,0,0))
                lamp(q,mul(X,s),.076,AMBER)


def carve(batch, lo, hi):
    """Subtract an axis-aligned clearance volume before baking tangent frames.

    Keep the outside pieces of each triangle as we clip it against the six
    planes. Preserve UVs, vertex paint and interpolated normals at cut edges.
    The new jambs and deck liners close the exposed section in interior().
    """
    if not batch.faces:
        return
    faces=np.asarray(batch.faces).reshape(-1,3)
    coords=np.asarray([v[0] for v in batch.verts])[faces]
    touch=((coords.min(1)<hi) & (coords.max(1)>lo)).all(1)
    if not touch.any():
        return
    batch.faces=faces[~touch].ravel().tolist()

    def fan(poly):
        for a,b in zip(poly[1:],poly[2:]):
            p,q,r=(batch.verts[i][0] for i in (poly[0],a,b))
            normal=cross(sub(q,p),sub(r,p))
            if dot(normal,normal)>1e-15:
                batch.faces.extend((poly[0],a,b))

    for tri in faces[touch]:
        poly=tri.tolist()
        for axis in range(3):
            for limit,side in ((lo[axis],1),(hi[axis],-1)):
                if not poly:
                    break
                inside,outside=[],[]
                for i,j in zip(poly[-1:]+poly[:-1],poly):
                    a,n,u,c=batch.verts[i]
                    b,m,v,d=batch.verts[j]
                    da=(a[axis]-limit)*side
                    db=(b[axis]-limit)*side
                    if da*db<0:
                        t=da/(da-db)
                        uv=tuple(x+(y-x)*t for x,y in zip(u,v))
                        col=tuple(round(x+(y-x)*t) for x,y in zip(c,d))
                        edge=batch.vertex(mix(a,b,t),unit(mix(n,m,t)),uv,col)
                        inside.append(edge)
                        outside.append(edge)
                    if db>=0:
                        inside.append(j)
                    if db<=0:
                        outside.append(j)
                fan(outside)
                poly=inside


def interior():
    # Dimensions shared with voyage/boarding.rs. The lock is over 7 m below
    # the bridge. Cut through every overlapping loft, shield and bulkhead
    # before fitting their inner faces. Keep the glazing and its frames.
    cuts=[
        ((1.49,-2.69,-13.24),(9.63,-.163,-10.76)),    # lock
        ((-1.54,-2.92,-13.54),(1.54,6.74,-10.46)),   # lift well
        ((-1.29,4.62,-15.18),(1.29,6.74,-13.51)),    # bridge portal
        ((-4.86,4.65,-18.85),(4.86,6.67,-15.06)),    # bridge
        ((-1.45,-2.72,-10.51),(1.45,.38,-7.44)),     # lift to crew deck
        ((-7.45,-2.72,-7.55),(7.45,.38,19.05)),      # hab, cargo and machinery
        voyage_port.CUT,
    ]
    for lo,hi in cuts:
        for part in (HULL, PAINT, METAL, CARBON, LAMP, DECAL):
            carve(batches[part],lo,hi)
    voyage_port.casing(sys.modules[__name__])
    voyage_surface.begin(sys.modules[__name__])
    vestibule()
    transfer_lift()
    wheelhouse()
    voyage_deck.decorate(sys.modules[__name__])


def vestibule():
    # Recessed split pressure door. Both leaves share the exterior PBR maps.
    for s,part in [(-1,DOOR_FORE),(1,DOOR_AFT)]:
        z=-12+s*.632
        side=(Z,X,Y)
        box(part,skin,(9.012,-1.431,z),(1.262,.108,2.541),side)
        box(part,DARK,(9.073,-1.082,z),(.847,.052,.617),side,.353,.014, seated=True)
        voyage_boarding.leaf(sys.modules[__name__], part, z, s)
        box(part,accent,(9.072,-2.29,z),(1.209,.028,.112),side)
        box(part,STEEL,(9.071,-1.426,-12+s*.045),(.066,.042,2.494),side)
        for j in range(4):
            box(part,GRAPHITE,(9.072,-1.614-j*.119,z),(.583,.028,.062),side, seated=True)
    # Alternating sealed lockers, pressure readouts and service ducts. The
    # amber side is outboard. Cold light follows the route to the bridge.
    floor=-2.67
    box(CARBON,DARK,(5.39,floor-.06,-12.),(7.8,.12,2.53))
    box(CARBON,DARK,(5.23,-.132,-12.),(7.5,.138,2.54))
    for s in [-1,1]:
        box(CARBON,GRAPHITE,(5.25,-1.42,-12+s*1.285),(7.46,2.505,.116))
        tube(METAL,STEEL,(1.58,-.361,-12+s*1.096),(8.84,-.361,-12+s*1.096),.08)
        tube(METAL,COPPER,(1.58,-.327,-12+s*.946),(8.84,-.327,-12+s*.946),.039)
    for i in range(6):
        x=2.13+1.229*i
        box(METAL,GRAPHITE,(x,floor+.003,-12.),(1.218,.015,2.363),cut=.143)
        box(CARBON,"555f68",(x,floor+.013,-12.),(1.183,.009,1.442),cut=.182)
        box(HULL,skin,(x,-.226,-12.),(1.193,.083,1.702),cut=.204,bevel=.018)
        box(CARBON,DARK,(x,-.275,-12.),(.824,.057,.354),cut=.237)
        box(CABIN_LIGHTS,WARM if i>=4 else ICE,(x,-.31,-12.),(.733,.022,.181),cut=.265)
        for s in [-1,1]:
            z=-12+s*1.196
            box(HULL,skin if i%3 else shade,(x,-1.482,z),(1.16,.09,1.871),(X,mul(Z,-s),Y),.186,.012)
            box(CARBON,DARK,(x,-1.215,z-s*.051),(.83,.829,.042))
            box(METAL,STEEL,(x,-1.22,z-s*.078),(.752,.764,.034))
            if (i+s)%3==0:
                sticker((x,-1.207,z-s*.099),mul(X,-s),NEG_Y,.697,.35,(i+s)%4,mul(Z,-s),DISPLAY)
                for j in range(7):
                    box(LAMP,TEAL if j<5 else AMBER,(x-.287+j*.094,-1.469,z-s*.103),(.056,.024,.012))
            else:
                sticker((x,-1.075,z-s*.099),mul(X,-s),NEG_Y,.512,.219,8+(i+s)%8,mul(Z,-s))
                box(METAL,BLACK,(x,-1.379,z-s*.104),(.348,.12,.025))
                tube(METAL,NICKEL,(x-.13,-1.38,z-s*.139),(x+.13,-1.38,z-s*.139),.019)
            box(CARBON,DARK,(x,-2.158,z-s*.042),(.83,.217,.047))
            for j in range(4):
                box(METAL,STEEL,(x,-2.24+.053*j,z-s*.076),(.754,.022,.041))
            box(METAL,STEEL,(x-.596,-1.435,z),(.087,2.414,.201))
            box(LAMP,AMBER if i>=4 else TEAL,(x,-2.496,z-s*.084),(.817,.036,.048))
            for j in range(7):
                # A bonded non-slip patch sits on the deck tile. Only
                # the wear face is exposed; keep the threshold flat.
                face(CARBON,BLACK,[(x-.48+.16*j+u,floor+.013,-12+s*(.937+v))
                     for u,v in ((-.042,-.107),(.049,-.107),(.042,.107),(-.049,.107))],Y)
            box(CARBON,COPPER,(x,floor+.012,-12+s*.737),(1.184,.011,.037))
        for j in range(3):
            box(METAL,STEEL,(x-.093+.093*j,floor+.019,-12.),(.036,.004,.46))


def transfer_lift():
    # Three-metre lift. +X to the lock, +Z to the crew deck, -Z to the bridge.
    box(CARBON,DARK,(-1.596,1.89,-12.),(.122,9.752,3.228))
    box(CARBON,DARK,(0,3.54,-10.401),(3.221,6.452,.122))
    for s in (-1,1):
        box(CARBON,DARK,(s*1.501,-1.331,-10.401),(.202,3.29,.122))
    box(CARBON,DARK,(0,.875,-13.599),(3.221,7.647,.122))
    box(CARBON,DARK,(1.596,3.29,-12.),(.122,6.96,3.228))
    box(CARBON,DARK,(0,-2.972,-12.),(3.13,.128,3.13))
    box(CARBON,GRAPHITE,(0,6.773,-12.),(3.13,.106,3.13))
    for s in [-1,1]:
        # Return jambs keep the two landings light-tight from the shaft.
        box(METAL,STEEL,(1.574,-1.434,-12+s*1.392),(.091,2.506,.309))
        box(HULL,shade,(s*1.424,5.721,-13.571),(.316,2.069,.107))
        box(CABIN_LIGHTS,ICE,(s*.765,6.695,-12.),(.166,.068,2.288))
        for x in (-1.4,1.4):
            tube(METAL,NICKEL,(x,-2.839,-12+s*1.41),(x,6.727,-12+s*1.41),.058)
    for i in range(8):
        y=-2.327+i*1.178
        for x,z,normal,right in [(-1.516,-12.,X,NEG_Z),(0.,-10.484,NEG_Z,NEG_X)]:
            if normal == NEG_Z and i < 3:
                continue
            axes=(right,normal,Y)
            p=(x,y,z)
            box(HULL,shade,p,(2.638,.104,1.164),axes,.205,.015)
            box(CARBON,BLACK,along(p,normal,.063),(1.691,.057,.831),axes,.175)
            box(METAL,STEEL,along(p,normal,.095),(1.544,.035,.696),axes,.199)
            if i in (1,7):
                sticker(along(p,normal,.114),right,NEG_Y,1.145,.418,4+variant,normal)
            else:
                for j in range(5):
                    q=along(along(p,normal,.133),Y,(j-2)*.111)
                    box(METAL,GRAPHITE,q,(1.306,.071,.068),axes, seated=True)
            for s in (-1,1):
                box(LAMP,AMBER if i<2 else TEAL,along(along(p,normal,.056),right,s*1.099),
                    (.054,.047,.753),axes)
    for y in [-1.283,.697,2.673]:
        grill((0,y,-13.508),Z,X,2.158,1.536,9)
    for y in [.929,2.841,4.899]:
        grill((1.487,y,-12.),NEG_X,Z,2.158,1.536,9)
    sticker((1.354,5.981,-12.),Z,NEG_Y,.877,.397,8,NEG_X)
    sticker((0,.076,-13.415),X,NEG_Y,.877,.397,14,Z)
    # Moving floor cassette, amber edge guards, grab rails and station panel.
    deck=-2.67
    box(CAB,GRAPHITE,(0,deck-.143,-12.),(3.03,.231,3.03),cut=.177,bevel=.042)
    box(CAB,STEEL,(0,deck-.022,-12.),(3.016,.044,3.016),cut=.183,bevel=.008)
    box(CAB,DARK,(0,deck+.002,-12.),(2.52,.014,2.52),cut=.175)
    box(CAB,"7b838a",(0,deck+.01,-12.),(2.413,.006,2.413),cut=.178)
    for s in (-1,1):
        for i in range(10):
            x=-1.126+.251*i
            box(CAB,COPPER,(x,deck+.002,-12+s*1.382),(.165,.012,.112), seated=True)
            box(CAB,COPPER,(s*1.382,deck+.002,-12+x),(.112,.012,.165), seated=True)
        box(CAB,DARK,(s*1.367,deck+.609,-10.686),(.13,1.214,.133),cut=.231)
    box(CAB,DARK,(-1.332,deck+.606,-13.328),(.118,1.212,.119),cut=.23)
    for y in (deck+.516,deck+1.145):
        tube(CAB,NICKEL,(-1.326,y,-13.361),(-1.326,y,-10.677),.044, seated=True)
        # Short inward returns protect the two corners without blocking +Z.
        for s in (-1,1):
            tube(CAB,NICKEL,(s*1.374,y,-10.677),(s*1.265,y,-10.677),.044, seated=True)


def wheelhouse():
    # The vestibule opens to the original wraparound windscreen. Leave the
    # narrow strip ahead of the lift open, with solid port/starboard wings.
    box(CARBON,DARK,(0,4.632,-14.31),(2.594,.136,1.586))
    box(CARBON,DARK,(0,6.758,-14.282),(2.618,.107,1.579))
    box(CARBON,GRAPHITE,(0,6.685,-16.942),(9.798,.081,3.92))
    box(CARBON,DARK,(0,4.637,-17.095),(9.824,.119,4.154))
    for s in [-1,1]:
        side=(X,NEG_Z,Y)
        box(CARBON,GRAPHITE,(s*1.326,5.707,-14.31),(.119,2.085,1.663))
        box(METAL,NICKEL,(s*1.222,5.664,-15.036),(.078,1.961,.114))
        box(LAMP,TEAL,(s*1.225,5.69,-15.105),(.046,1.739,.018))
        box(CARBON,DARK,(s*3.416,5.669,-14.99),(4.324,.168,1.984),side)
        box(HULL,shade,(s*3.38,5.707,-15.091),(4.096,.105,1.804),side,.143,.025)
        for i in range(3):
            x=s*(2.078+1.227*i)
            box(METAL,STEEL,(x,5.717,-15.146),(1.191,.082,1.629),side,.136,.016)
            box(CARBON,BLACK,(x,5.998,-15.189),(1.115,.05,.726),side,.117)
            sticker((x,5.996,-15.218),NEG_X,NEG_Y,1.031,.512,(i+2*s)%4,NEG_Z,DISPLAY)
            grill((x,5.219,-15.175),NEG_Z,X,1.071,.506,5)
            for j in range(5):
                box(LAMP,ICE if j<3 else AMBER,(x+(j-2)*.134,5.562,-15.193),(.078,.028,.046))
        # Raised deck panels and inset luminous rails delineate the pilot aisle.
        for i in range(4):
            x=s*(.597+1.212*i)
            for j in range(3):
                z=-15.787-1.284*j
                box(METAL,GRAPHITE,(x,4.695,z),(1.174,.021,1.252),cut=.146,bevel=.006)
                # The raised face sits 11.5 mm above the deck datum and
                # misses the coplanar floor selector in face(). Give it
                # its own antislip insert and a bevel over the alloy lip.
                box(FLOORING,"545c65",(x,4.706,z),(1.092,.011,1.171),cut=.169,bevel=.005)
                for a in (-1,1):
                    for b in (-1,1):
                        # Seat the chamfer inside the clipped tread corners.
                        # The inboard aisle light strip needs another 35 mm.
                        u=x+a*(.446 if not i and a==s else .481)
                        v=z+b*.512
                        voyage_cabin_detail.socket(sys.modules[__name__], (u,4.7115,v), Y, .016)
        box(METAL,STEEL,(s*1.116,4.703,-15.833),(.074,.025,4.177))
        for j in range(7):
            box(LAMP,TEAL,(s*1.116,4.717,-13.999-.598*j),(.041,.013,.381))
        for j in range(4):
            z=-15.681-.842*j
            box(CARBON,BLACK,(s*2.873,6.641,z),(3.585,.051,.191),cut=.197, covered=True)
            box(CABIN_LIGHTS,ICE,(s*2.873,6.605,z),(2.867,.026,.088),cut=.181)
        tube(METAL,STEEL,(s*.874,6.612,-15.243),(s*.874,6.612,-18.818),.037)
    box(CABIN_LIGHTS,WARM,(0,6.661,-14.199),(1.513,.069,.203),cut=.243)


def vehicle():
    spine()
    underframe()
    equipment()
    for s in (-1,1):
        airframe(s)
        bow_fittings(s)
        shoulder(s)
        voyage_drive.motor_armour(sys.modules[__name__],s)
        voyage_bastion.mantle(sys.modules[__name__],s)
        voyage_stern.shoulder(sys.modules[__name__],s)
    voyage_stern.transom(sys.modules[__name__])
    # The utility spine houses the insertion stage or a high-impulse engine.
    if variant==2:
        engine(1,0.,-.161,3.166)
    else:
        hull(HULL,[skin,shade,GRAPHITE],[(32.59,0,5.314,-4.236,3.647),
            (34.786,0,5.141,-3.883,3.168),(35.966,0,4.873,-3.811,2.903),
            (36.673,0,4.114,-3.504,2.269)],.281,clad=True)


def material(name,metal,rough,color=(1.,1.,1.,1.),texture=None,**extra):
    # All three finishes store linear AO, perceptual roughness and
    # metalness in R/G/B. Albedo and data maps must never share a URI.
    pbr={"baseColorFactor":color,"metallicFactor":metal,"roughnessFactor":rough}
    if texture is not None: pbr["baseColorTexture"]={"index":texture}
    maps = {0: (3, 1), 4: (5, 6), 7: (8, 9), 10: (11, 12), 13: (14, 15), 16: (17, 18), 19: (20, 21)}
    if texture in maps:
        orm, normal = maps[texture]
        pbr["metallicRoughnessTexture"]={"index":orm}
        extra["normalTexture"]={"index":normal}
        extra["occlusionTexture"]={"index":orm}
    return {"name":name,"pbrMetallicRoughness":pbr,**extra}


def verify_sweep(tri, variant):
    """Reject a stepped waist in the projected armour ahead of the engines.

    Slice the actual edges so a protruding fitting or short foredeck cannot
    hide behind a narrower design station. The freight rack and the ore
    cylinders have their own envelope aft of the maximum beam.
    """
    a,b,c=tri.transpose(1,0,2)
    start,end=(np.concatenate(edges)[:,(0,2)] for edges in ((a,b,c),(b,c,a)))
    bottom=np.minimum(start[:,1],end[:,1])
    top=np.maximum(start[:,1],end[:,1])
    widths=[]
    depths=np.arange(-32.,29.1,.2)
    for z in depths:
        edge=(bottom<=z)&(top>z)
        x0,z0=start[edge].T
        x1,z1=end[edge].T
        x=x0+(z-z0)*(x1-x0)/(z1-z0)
        widths.append((-x.min(),x.max()))
    widths=np.asarray(widths)
    # Allow short steps at the running lights and external machinery.
    beam=widths[depths<11.3]
    forward=np.maximum.accumulate(beam,axis=0)-beam
    assert forward.max() < (.2,.8,.2,1.)[variant], ("Broken shoulder",forward.max(0))
    if variant in (0,2):
        stern=widths[depths>14.][::-1]
        aft=np.maximum.accumulate(stern,axis=0)-stern
        assert aft.max() < .7, ("Broken aft bevel",aft.max(0))


def verify_outer_shell(tri, armour):
    """Trace down onto the foredeck and the saddle between the drives.

    Check the actual upward-facing armour, so a lower pressure hull under
    an open seam (or an upside-down patch) cannot satisfy the test.
    """
    z = tri[:, :, 2]
    front, back = z.min(1), z.max(1)
    u, v = tri[:, 1]-tri[:, 0], tri[:, 2]-tri[:, 0]
    # A ray can still hit the surrounding metal when a concave plate
    # folds back on itself. Check every triangle against its face normal.
    normals = np.asarray([armour.verts[i][1] for i in armour.faces[::3]], dtype=np.float32)
    reversed_faces = np.einsum("ij,ij->i", np.cross(u, v), normals) < -1e-6
    if reversed_faces.any():
        raise ValueError(f"Reversed armour triangle at {tri[reversed_faces][0].mean(0)}")
    up = u[:, 2]*v[:, 0] - u[:, 0]*v[:, 2]
    for label, stations, width, floor in (
        ("foredeck", np.arange(-36., -23.6, .2), 4.1, lambda z: .205*(z+36.27)+.16),
        ("motor saddle", np.arange(-7., 27.41, .2), 9.6, lambda z: 5.23),
    ):
        rays = np.arange(-width, width+.01, .1)
        for depth in stations:
            mask = (front <= depth) & (back >= depth) & (up > 1e-6)
            x, y, z0 = tri[mask, 0].T
            dx, dz = rays[:, None]-x, depth-z0
            du, dv = u[mask], v[mask]
            a = (dz*dv[:, 0]-dx*dv[:, 2])/up[mask]
            b = (dx*du[:, 2]-dz*du[:, 0])/up[mask]
            inside = (a >= -1e-5) & (b >= -1e-5) & (a+b <= 1.00001)
            height = y+a*du[:, 1]+b*dv[:, 1]
            hit = (inside & (height >= floor(depth))).any(1)
            assert hit.all(), ("Gap in "+label, depth, rays[~hit])


def verify_boarding_route():
    """The swept spaces must stay clear for a standing 1.85 m crew member."""
    # These parts slide rigidly. The rail shoes, grips and release handles
    # must stay inside the original motion envelopes throughout travel.
    for part, a, b in (
        (LIFT, (9.26,-10.4,-13.514), (12.55,-8.799,-10.486)),
        (DOOR_FORE, (8.853,-2.7015,-13.263), (9.158,-.1605,-12.001)),
        (DOOR_AFT, (8.853,-2.7015,-11.999), (9.158,-.1605,-10.737)),
    ):
        xyz=np.asarray([v[0] for v in batches[part].verts])
        assert np.allclose([xyz.min(0),xyz.max(0)], [a,b], atol=1e-5, rtol=0), part
    parts=[]
    for i in (HULL, PAINT, METAL, CARBON, FABRIC, LINER, FLOORING, CABIN_LIGHTS, LAMP, DISPLAY, DECAL, GEAR, CAB):
        batch=batches[i]
        parts.append(np.asarray([v[0] for v in batch.verts])[batch.faces].reshape(-1,3,3))
    tri=np.concatenate(parts)
    lo,hi=tri.min(1),tri.max(1)
    for label,a,b in (
        ("outer lift",(9.56,-10.186,-13.03),(12.20,-.82,-10.97)),
        # Keep the 61 mm radius of eva_kit's cable guide free of jamb hardware.
        ("tether guide",(9.56,-1.451,-13.551),(12.20,-1.329,-13.429)),
        ("transfer gallery",(-.98,-2.63,-12.93),(12.04,-.82,-11.07)),
        ("inner lift",(-1.10,-2.63,-13.1),(1.10,6.55,-10.9)),
        # Includes the loaded suit's .38 m shoulder radius in boarding/deck.rs.
        ("crew deck",(-1.21,-2.63,-11.47),(1.21,-.82,6.66)),
        ("cross passage",(-5.71,-2.63,-4.29),(5.71,-.82,-1.71)),
        ("hab",(-5.91,-2.63,-7.28),(-1.71,-.82,2.84)),
        ("cargo",(1.71,-2.63,-7.28),(5.91,-.82,2.84)),
        ("engine controls",(-7.24,-2.63,6.16),(7.24,-.82,8.44)),
        ("aft bulkhead",(-7.24,-2.63,17.56),(7.24,-.82,18.84)),
        ("port machine aisle",(-4.56,-2.63,8.44),(-2.14,-.82,17.56)),
        ("starboard machine aisle",(2.14,-2.63,8.44),(4.56,-.82,17.56)),
        ("core controls",(-2.14,-2.63,8.44),(2.14,-.82,10.76)),
        ("core service",(-2.14,-2.63,15.24),(2.14,-.82,17.56)),
        ("bridge aisle",(-.95,4.74,-17.62),(.95,6.55,-10.92)),
        ("watch floor",(-4.46,4.74,-17.22),(4.46,6.55,-15.46)),
        *voyage_rooms.screen_clearances(),
    ):
        # Deliberately conservative. No fixed equipment, even the bounds
        # of a sloped panel or coaming, should enter these clearances.
        blocked=((lo<b)&(hi>a)).all(1)
        assert not blocked.any(), ("Obstructed "+label,tri[blocked][:2])
    voyage_port.verify(tri, lo, hi)


def verify_pilot_view():
    """Cast rays from ships::COCKPIT against the finished, opaque triangle mesh."""
    eye = np.array([0., 5.65, -19.02])
    def positions(batch):
        return np.asarray([v[0] for v in batch.verts])
    # A missing pane passes every opaque clearance test. The complete
    # outer windscreen must cover the sight cone, with outward winding so
    # the pilot only sees the low-reflection inner coating.
    glass = batches[GLASS]
    alpha = np.asarray([v[3][3] for v in glass.verts])
    faces = np.asarray(glass.faces).reshape(-1,3)
    panes = positions(glass)[faces[alpha[faces].min(axis=1)>128]] - eye
    # Side light wells also use this material. Check the pressure
    # windshield only; all of its vertices are above the 4.5 m sill.
    panes = panes[(panes[:, :, 2].max(axis=1) < -.1)
                  & (panes[:, :, 1].min(axis=1) > 4.5-eye[1])
                  & (np.abs(panes[:, :, 0]).max(axis=1) < 5.82)]
    a, b, c = panes.transpose(1, 0, 2)
    assert (np.sum(np.cross(b-a, c-a)*a, axis=1) > 0).all(), "Inverted windscreen"
    screen = panes[:, :, :2] / -panes[:, :, 2:]
    x, y = np.meshgrid(np.tan(np.radians(np.arange(-44, 45))),
                       np.tan(np.radians(np.arange(-12, 37))))
    covered = np.zeros_like(x, dtype=bool)
    for tri in screen:
        inside = np.ones_like(covered)
        for (u, v), (du, dv) in zip(tri, np.roll(tri, -1, axis=0) - tri):
            inside &= du*(y-v) - dv*(x-u) <= 1.e-7
        covered |= inside
    assert covered.all(), "Gap in pressure glazing"
    blocks = []
    for i in (HULL, PAINT, METAL, CARBON, FABRIC, LINER, FLOORING, CABIN_LIGHTS, LAMP, DECAL):
        batch = batches[i]
        blocks.append(positions(batch)[batch.faces].reshape(-1, 3, 3))
    triangles = np.concatenate(blocks) - eye
    # Cull triangles wholly behind the pilot, below the deck or outside
    # the pilot's field of view before the Möller–Trumbore tests.
    x, y, z = triangles.transpose(2, 0, 1)
    keep = (z.min(1) < -.045) & (np.maximum(y + 1.0, y - .27*z).max(1) > 0)
    keep &= ((x + z).min(1) < 0) & ((x - z).max(1) > 0)
    a, b, c = triangles[keep].transpose(1, 0, 2)
    ab, ac = b - a, c - a
    q = np.cross(-a, ab)
    depth = (q * ac).sum(1)
    def clear(ray, limit):
        h = np.cross(ray, ac)
        det = (ab * h).sum(1)
        with np.errstate(divide="ignore", invalid="ignore"):
            u, v = -(a * h).sum(1) / det, (ray * q).sum(1) / det
            t = depth / det
            hit = (u >= 0) & (v >= 0) & (u + v <= 1) & (t > .045) & (t < limit)
        assert not hit.any(), ("Obstructed pilot view", ray, t[hit].min())

    for x in np.tan(np.radians(np.arange(-44, 45, 4))):
        for y in np.tan(np.radians(np.arange(-12, 37, 4))):
            clear(np.array([x, y, -1.]), np.inf)

    # Ground references must remain visible on both sides of the corers.
    if variant == 3:
        for angle in range(25, 45):
            x = np.tan(np.radians(angle))
            for side in (-1, 1):
                clear(np.array([side*x, -.26, -1.]), np.inf)


def verify_instrument_view():
    """Sample the complete down-look field, including the outboard switches.

    These optical planes are the runtime overlays in voyage/console.rs.
    The backing decals must be *behind* them. Use the full deck envelope
    instead of the horizontal field of view used for the forward windows.
    """
    eye = np.array([0., 5.65, -19.02])
    blocks = []
    for i in (HULL, PAINT, METAL, CARBON, FABRIC, LINER, FLOORING, CABIN_LIGHTS, LAMP, DISPLAY, DECAL):
        batch = batches[i]
        xyz = np.asarray([v[0] for v in batch.verts], dtype=np.float32)
        tri = xyz[batch.faces].reshape(-1, 3, 3)
        keep = ((tri.min(1) < [1., 5.7, -19.02]) &
                (tri.max(1) > [-1., 4.72, -20.])).all(1)
        blocks.append(tri[keep])
    a, b, c = (np.concatenate(blocks) - eye).transpose(1, 0, 2)
    ab, ac = b - a, c - a
    q = np.cross(-a, ab)
    depth = (q * ac).sum(1)

    def clear(point):
        ray = np.asarray(point) - eye
        h = np.cross(ray, ac)
        det = (ab * h).sum(1)
        with np.errstate(divide="ignore", invalid="ignore"):
            u, v = -(a * h).sum(1) / det, (ray * q).sum(1) / det
            t = depth / det
            hits = (u >= 0) & (v >= 0) & (u + v <= 1) & (t > .045) & (t < .9995)
        assert not hits.any(), ("Blocked instrument", point, t[hits].min())

    def screen(center, width, height, down=(0., 0., 1.)):
        for x in np.linspace(-.499, .499, 19):
            for y in np.linspace(-.499, .499, 11):
                clear(np.asarray(center) + [x * width, 0., 0.] + np.asarray(down) * (y * height))

    screen((0., 4.83, -19.58), .76, .44)
    for s in (-1., 1.):
        for x, width in ((.801, .366), (.291, .511)):
            screen((x*s, 4.918 + .341*.0575, -19.954 + .94*.0575),
                   width, .255, (0., -.94, .341))
        screen((.767*s, 4.7975, -19.647), .329, .188)
        for i in range(3):
            clear((s*(.22 + i*.251), 5.142, -19.847))
            clear((s*.285, 4.83, -19.58 + .44*(i-1)/3))
        for i in range(6):
            clear((s*(.595 + i*.065), 4.896, -19.446))


def _export_tangents(positions, normals, texcoords, indices):
    """Angle-weighted tangent frame on the existing split panel vertices."""
    def rows(values):
        # Compute derivatives from the exact vertex values in the GLB.
        return np.asarray(values, dtype="<f4").astype(np.float64)

    def dot_rows(a, b):
        return np.sum(a*b, axis=1, keepdims=True)

    def unit_rows(a):
        return a / np.sqrt(np.maximum(dot_rows(a,a), 1e-30))

    p, n, uv = rows(positions), unit_rows(rows(normals)), rows(texcoords)
    a, b, c = np.asarray(indices).reshape(-1, 3).T
    du, dv = uv[b]-uv[a], uv[c]-uv[a]
    orientation = np.sign(du[:,0]*dv[:,1] - du[:,1]*dv[:,0])
    axis = ((p[b]-p[a])*dv[:,1,None] - (p[c]-p[a])*du[:,1,None])*orientation[:,None]
    # Match Bevy Mesh::generate_tangents, which inverts Mikk's sign
    # and stores the last face corner at an unsplit mirrored seam.
    last = np.zeros(len(p),dtype=np.intp)
    np.maximum.at(last, indices, np.arange(len(indices))//3)
    sign = -np.where(orientation[last] == 0, -1, orientation[last])
    total = np.zeros_like(p)
    for i, j, k in ((a,b,c),(b,c,a),(c,a,b)):
        normal = n[i]
        def projected(edge, normal=normal):
            return unit_rows(edge - normal*dot_rows(edge, normal))
        cosine = dot_rows(projected(p[j]-p[i]), projected(p[k]-p[i]))
        angle = np.arccos(np.clip(cosine, -1., 1.))
        # Do not let a mirrored fan cancel its neighbour.
        same = orientation == -sign[i]
        np.add.at(total, i[same], (projected(axis)*angle)[same])
    # Isolated or UV-degenerate corners still need a finite orthogonal frame.
    bad = dot_rows(total,total)[:,0] < 1e-16
    total[bad] = np.cross(n[bad], np.eye(3)[np.argmin(np.abs(n[bad]),axis=1)])
    tangent = unit_rows(total - n*dot_rows(total,n))
    assert np.allclose(dot_rows(tangent,tangent),1.) and np.allclose(dot_rows(n,tangent),0.)
    return np.column_stack((tangent, sign))


def patina(batch, colors):
    """Tint the original bevels after vertex welding to preserve index splits."""
    if not batch.cut_edges:
        return colors
    value = np.asarray(colors,dtype=np.uint8)
    edge = np.fromiter(batch.cut_edges,dtype=np.intp)
    # Mix exposed metal in linear RGB along the chamfers. The shared
    # normal/ORM atlas handles grime, seams and micro-scratches.
    metal = np.asarray(rgba("d8cfc0")[:3])
    # Limit wear on external armour to the chamfer itself. Avoid a silver
    # outline around every piece of blackened steel on a distant vessel.
    value[edge,:3] = np.rint(value[edge,:3]*.86 + metal*.14)
    return value


def fleet_materials(variant):
    unlit={"KHR_materials_unlit":{}}
    # A smooth dielectric film lies above the textured base. Preserve the
    # weave under satin resin and a sharper reflection on oiled lift shafts.
    # The owner's fleet mark uses the same finish in ships::livery.
    def coat(strength, roughness):
        return {"KHR_materials_clearcoat": {
            "clearcoatFactor": strength, "clearcoatRoughnessFactor": roughness,
        }}

    stripe=[v/255. for v in rgba(LIVERY[variant])]
    return [
        material("Titanium and ceramic armour",1.,1.,texture=0),
        material("Fleet mark",.35,1.,stripe,0,extensions=coat(.38,.23)),
        material("Machined nickel",1.,1.,texture=4),
        material("Woven carbon laminate",0.,1.,texture=7,extensions=coat(.21,.34)),
        material("Pressure laminate",0.,.16,(.082,.128,.161,.94),texture=22,
                 alphaMode="BLEND",extensions=coat(.32,.092)),
        material("Deck lights",0,1,extensions=unlit),
        material("Flight instruments",0,.27,texture=2,extensions=unlit),
        material("Trunnions",1.,1.,texture=19),
        material("Plasma",0,1,alphaMode="BLEND",doubleSided=True,extensions=unlit),
        material("Stencils",.02,.574,texture=2),
        material("Lift",1.,1.,texture=0),
        material("Pistons",1.,.68,texture=4,extensions=coat(.24,.16)),
        material("Pressure deck lift",1.,1.,texture=0),
        material("Airlock fore",1.,1.,texture=0),
        material("Airlock aft",1.,1.,texture=0),
        material("Dimmable overhead strips",0.,1.,extensions=unlit),
        material("Crew upholstery",0.,1.,texture=10),
        material("Satin pressure liner",1.,1.,texture=13),
        material("Non-slip deck",1.,1.,texture=16),
    ]


def render_batches():
    # The closed hull hides the entire bridge and crew deck from aft.
    # Keep the original material slots, but let Bevy skip their fittings
    # independently. Split after the AO bake, without duplicating vertices.
    interior = []
    for material, outer in enumerate(batches):
        if material in (METAL, CARBON, LAMP):
            first, index = cabin_start[material]
            inner = Batch()
            inner.verts = outer.verts[first:]
            inner.faces = [v - first for v in outer.faces[index:]]
            assert min(inner.faces) >= 0 and max(outer.faces[:index]) < first
            inner.cut_edges = {v - first for v in outer.cut_edges if v >= first}
            outer.verts = outer.verts[:first]
            outer.faces = outer.faces[:index]
            outer.cut_edges = {v for v in outer.cut_edges if v < first}
            interior.append((material, inner))
        yield material, outer
    yield from interior


def accessors(doc, data):
    def buf(array,format_,dtype,component,normalized=False,bounds=False,shared=None):
        a=np.asarray(array,dtype=dtype)
        assert np.isfinite(a).all()
        if bounds:
            assert np.max(np.abs(a[:,0]))<=24.2 and a[:,1].min()>=-10.401 and a[:,2].min()>=-39.001, (a.min(0),a.max(0))
        offset = len(data)
        if shared is not None:
            # An articulated proxy can present just a slice of the parked
            # assembly. Each view keeps its own vertex count and bounds.
            parent, first = shared
            original = doc["accessors"][parent]
            assert original["type"] == format_ and original["componentType"] == component
            assert first >= 0 and first + len(a) <= original["count"]
            base = doc["bufferViews"][original["bufferView"]]["byteOffset"]
            offset = base + first * (a.nbytes // len(a))
            assert offset % 4 == 0 and data[offset:offset + a.nbytes] == a.tobytes()
        view={"buffer":0,"byteOffset":offset,"byteLength":a.nbytes,
              "target":34963 if format_=="SCALAR" else 34962}
        acc={"bufferView":len(doc["bufferViews"]),"componentType":component,"count":len(a),"type":format_}
        if bounds: acc.update(min=a.min(axis=0).tolist(),max=a.max(axis=0).tolist())
        if normalized: acc["normalized"]=True
        doc["accessors"].append(acc)
        doc["bufferViews"].append(view)
        if shared is None:
            data.extend(a.tobytes())
            data.extend(bytes(-len(data)%4))
        return len(doc["accessors"])-1
    return buf


def save_glb(file, doc, data):
    doc["buffers"]=[{"byteLength":len(data)}]
    header=json.dumps(doc,separators=(",",":")).encode()
    header+=b" "*(-len(header)%4)
    payload=pack("<I4s",len(header),b"JSON")+header+pack("<I4s",len(data),b"BIN\0")+data
    # The asset loader can open the GLB while rebuilding a fleet.
    # Replace the directory entry only when the new container is complete.
    from tempfile import NamedTemporaryFile
    with NamedTemporaryFile(dir=file.parent, prefix="."+file.name+".",
                            suffix=".tmp", delete=False) as pending:
        temp = Path(pending.name)
    try:
        temp.write_bytes(pack("<4sII",b"glTF",2,len(payload)+12)+payload)
        temp.chmod((file.stat().st_mode & 0o777) if file.exists() else 0o644)
        temp.replace(file)
    finally:
        temp.unlink(missing_ok=True)


def write_glb(variant):
    materials=fleet_materials(variant)
    extensions=sorted({ext for m in materials for ext in m.get("extensions", {})})
    doc={"asset":{"version":"2.0","generator":"Starforge Sol expedition fleet"},
         "extensionsUsed":extensions,"scene":0,"scenes":[{"nodes":[0]}],
         "nodes":[{"name":NAMES[variant].title(),"mesh":0}],"meshes":[{"primitives":[]}],
         "materials":materials,"bufferViews":[],"accessors":[],
         "images":[{"uri":f"{uri}.png"} for uri in TEXTURES],
         "textures":[{"sampler":0,"source":i} for i in range(len(TEXTURES))],
         "samplers":[{"magFilter":9729,"minFilter":9729,"wrapS":10497,"wrapT":10497}]}
    data=bytearray()
    buf=accessors(doc, data)
    triangles=sum(len(b.faces)//3 for b in batches)
    assert triangles<=270_000,triangles
    # Mirror the game's SHELL budget after splitting interior metal and
    # carbon and indicators out of the cruise view. The exhaust counts even at idle.
    cruise=0
    for i,b in render_batches():
        if b is batches[i] and i in (HULL,PAINT,METAL,CARBON,GLASS,LAMP,PLUME,DECAL,DOOR_FORE,DOOR_AFT):
            cruise+=len(b.faces)//3
        p,n,uv,color=zip(*b.verts)
        assert len(b.faces)%3==0
        assert np.allclose(np.linalg.norm(n,axis=1),1.,atol=.0001)
        attrs={"POSITION":buf(p,"VEC3","<f4",5126,bounds=True),
               "NORMAL":buf(n,"VEC3","<f4",5126),
               "TEXCOORD_0":buf(uv,"VEC2","<f4",5126),
               "COLOR_0":buf(patina(b,color),"VEC4","u1",5121,normalized=True)}
        if i == GEAR:
            assert len(b.travel) == len(p)
            attrs["TEXCOORD_1"] = buf(b.travel, "VEC2", "<f4", 5126)
        if "normalTexture" in materials[i]:
            attrs["TANGENT"] = buf(_export_tangents(p, n, uv, b.faces), "VEC4", "<f4", 5126)
        fmt=("<u2",5123) if len(p)<65535 else ("<u4",5125)
        prim={"attributes":attrs,"indices":buf(b.faces,"SCALAR",*fmt),"material":i}
        doc["meshes"][0]["primitives"].append(prim)
    assert cruise<=108_000,cruise
    file=OUT/(NAMES[variant]+".glb")
    save_glb(file, doc, data)
    print(file.name,len(data)//1024,"KiB",triangles,"triangles,",cruise,"cruise",flush=True)

    # Separate file so the solo flight never loads the extra mesh.
    distant = OUT / "distant" / file.name
    distant.parent.mkdir(exist_ok=True)
    shell = {"asset": doc["asset"], "scene": 0, "scenes": doc["scenes"],
             "nodes": doc["nodes"], "meshes": [{"primitives": []}],
             "bufferViews": [], "accessors": []}
    payload = bytearray()
    shell["meshes"][0]["primitives"] = voyage_formation.reduce(
        doc, data, accessors(shell, payload),
        port_back=voyage_port.ring(13.68,4.35,3.56,.55,-1.56),
        keep_lit=batches[LAMP].keep_lit)
    save_glb(distant, shell, payload)


if __name__=="__main__":
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--geometry-only",action="store_true")
    parser.add_argument("--ship",choices=NAMES)
    args=parser.parse_args()
    OUT.mkdir(parents=True,exist_ok=True)
    if not args.geometry_only:
        voyage_finish.textures(sys.modules[__name__])
        voyage_surface.textures(OUT)
        voyage_finish.jack_textures(OUT)
        voyage_finish.laminate(OUT)
        instruments()
    for variant,name in enumerate(NAMES):
        if args.ship and name!=args.ship: continue
        rng=Random(361+variant)
        skin,light,shade,accent=SKINS[variant]
        cabin_start=None
        batches=[Batch() for _ in range(FLOORING+1)]
        vehicle()
        voyage_hull_detail.decorate(variant,sys.modules[__name__])
        interior()
        bridge_consoles()
        voyage_cabin_detail.decorate(variant,sys.modules[__name__])
        voyage_bastion.bridge(sys.modules[__name__])
        voyage_rooms.decorate(sys.modules[__name__])
        armour=batches[HULL]
        points=np.asarray([p[0] for p in armour.verts],dtype=np.float32)
        shell=points[armour.faces].reshape(-1,3,3)
        verify_sweep(shell,variant)
        verify_outer_shell(shell,armour)
        verify_boarding_route()
        verify_pilot_view()
        verify_instrument_view()
        voyage_surface.apply(sys.modules[__name__])
        write_glb(variant)
