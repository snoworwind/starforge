"""Flush armoured heat exchangers and faceted flight stations, in metres."""
from math import cos, sin, pi
from voyage_cabin_detail import label

# Command block height, shoulder width, stagger, ceramic stripe, running lights.
FIT = (
    (9.25, 3.05, 0., 'b84829', '65dafa'),
    (10.1, 3.42, -3., 'e2a552', '80f4d4'),
    (8.42, 2.64, 0.35, 'be3425', 'fd8b50'),
    (9.72, 3.2, -1., 'f9bc4c', '91d7ff'),
)


def mantle(g, s):
    height, width, shift, trim, glow = FIT[g.variant]
    x = 4.24*s
    # Load-bearing chamfered volumes, buried into the longitudinal frames.
    # The centre alley between them carries the docking gear.
    z = 32.4 + shift
    g.hull(g.HULL, [g.shade, g.skin, g.light, g.skin, g.shade], [
        (1.5, x, 1.1, 5.1, 6.52), (9.+shift, x, width*.86, 5., height-.83),
        (12.+shift, x, width, 5., height), (z-6., x, width, 5., height),
        (z-2., x, width*.94, 4., height-.17), (z, x, width*.81, 3., height-1.2)
    ], .29)
    # Staggered ceramic armour shingles with a recessed axial radiator.
    for i in range(4):
        a = 12.1+shift+3.53*i
        for d in (-1, 1):
            points = [(x+s*d*u,height-.04,a+v) for u,v in
                      ((.62,.09),(width*.72,.36),(width*.72,3.37),(.62,3.21))]
            g.plate(g.HULL, trim if i == 1 and d == 1 else g.light if i%2 else g.skin,
                    points,g.Y,.26,.084)
        g.box(g.CARBON,g.BLACK,(x,height+.014,a+1.77),(1.17,.072,3.43))
        for k in range(5):
            g.box(g.METAL,'778897',(x,height+.102,a+.47+.61*k),(1.04,.14,.19))
    # Deep aft service cavity, armoured jaws and coolant pipes.
    y = height-3.07
    g.box(g.CARBON,g.BLACK,(x,y,z+.04),(3.66,2.65,.15))
    for d in (-1, 1):
        g.box(g.HULL,g.skin,(x+d*1.77,y,z+.32),(.63,3.03,.94),cut=.34,bevel=.084)
        g.box(g.LAMP,glow,(x+d*1.77,y+.15,z+.8),(.118,1.74,.045))
        g.tube(g.METAL,'a9673b',(x+d*1.27,y-1.27,z+.25),
               (x+d*1.27,y+1.28,z+.25),.105,count=6)
    for k in range(6):
        g.box(g.METAL,'72818c',(x,y-1.+k*.4,z+.26),(2.16,.17,.39))
    g.box(g.LAMP,glow,(x,y+1.23,z+.22),(2.32,.091,.12))
    if g.variant in (0,2):
        # Recess the former outboard heat sink into a thick engine cheek.
        u = 15.4 if g.variant == 0 else 14.9
        g.hull(g.METAL,[g.shade,g.skin,g.light,g.shade],[
            (9.,s*14.,2.,1.,4.), (14.,s*u,3.32,.15,5.32),
            (21.,s*u,3.13,-.54,5.72), (27.,s*14.2,2.65,-1.,4.38),
            (31.,s*12.76,1.81,-.7,3.82)],.38)
        for k in range(3):
            g.box(g.HULL,trim if k == 0 else g.skin,
                  (s*u,5.67,18.72+1.26*k),(3.65,.39,1.18),cut=.22,bevel=.08)


def bridge(g):
    _, _, _, trim, glow = FIT[g.variant]
    # Independent swept binnacles below the pressure glass. Tick marks
    # sit on a recessed black field, clear of the live flight displays.
    for s in (-1, 1):
        x = s*.669
        outline = [(-.306,0.),(-.25,.125),(-.17,.19),(.196,.19),(.304,.07),(.304,0.)]
        p = [(x+s*u,5.179+y,-20.039) for u,y in outline]
        g.plate(g.METAL,'4b5868',p,g.Z,.091,.015)
        g.plate(g.CARBON,'080f18',[g.mix(q,g.mean(p),.11) for q in p],g.Z,.098)
        for k in range(23):
            a = pi*(.09+.82*k/22)
            r = .131
            def point(radius):
                return x+s*(-.069+radius*cos(a)),5.204+radius*sin(a),-19.938
            g.girder(g.LAMP,glow if k>4 else 'ff883c',point(r),point(r-(.031 if k%4==0 else .016)),.007,.005)
        label(g,'NAV' if s<0 else 'PWR',(x-s*.069,5.244,-19.937),g.X,g.Y,.038,True)
        for k in range(4):
            g.box(g.LAMP,glow if k<3 else trim,(x+s*.149,5.223+.032*k,-19.938),
                  (.131-.013*k,.012,.005))
        # Folded overhead conduits and a luminous edge on the aisle side.
        for k in range(3):
            z = -19.17+.61*k
            for a,b in [((.43,6.63),(.86,6.47)),((.86,6.47),(1.42,6.47)),
                        ((1.42,6.47),(1.74,6.625))]:
                g.girder(g.METAL,'526071',(s*a[0],a[1],z),(s*b[0],b[1],z),.118,.14)
            g.box(g.LAMP,glow,(s*1.14,6.392,z),(.48,.026,.061))
        for i in range(2):
            g.tube(g.METAL,trim if i else g.STEEL,(s*(.97+i*.21),6.608,-18.98),
                   (s*(.97+i*.21),6.608,-15.52),.047,count=6)
        g.box(g.CARBON,g.BLACK,(s*.703,4.702,-16.88),(.106,.024,3.42))
        for i in range(7):
            g.box(g.LAMP,glow,(s*.703,4.718,-18.32+.48*i),(.029,.011,.38))

        # Lower-deck pressure ribs with kick rails and independent
        # recessed light channels. Stop either side of the cross passage.
        for k,z in enumerate((-9.9,-7.64,-5.38,-.54,1.61,3.76,5.91)):
            x = s*1.32
            g.box(g.METAL,'465465',(x,-1.72,z),(.19,2.12,.29),cut=.42,bevel=.022)
            g.box(g.CARBON,'111721',(s*1.234,-1.67,z),(.034,1.61,.202))
            for j in range(3):
                g.box(g.LAMP,glow if j != 2 else trim,
                      (s*1.216,-1.18-.48*j,z),(.009,.392,.056))
            g.box(g.METAL,trim,(x,-2.41,z),(.21,.139,.31),cut=.21)
            g.box(g.LAMP,glow,(s*.88,-2.638,z),(.041,.009,.91))
            g.girder(g.METAL,'526270',(s*1.33,-.74,z),(s*.62,-.61,z),.14,.11)
