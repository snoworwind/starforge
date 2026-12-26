#!/usr/bin/env python3
"""Build the original Starforge rigs. Python 3.10+, standard library only.

Coordinates are in metres. +Z points along travel, +Y is up. Bone pivots
and geometry are specified in rest-space. Rigid skinning keeps every facet
sharp and batches all the armour plates on a limb into the same draw call.
Run from anywhere with --check to validate the tracked assets.
"""

import argparse
from collections import defaultdict
from math import acos, atan2, cos, hypot, pi, sin, sqrt, tau
from pathlib import Path
import json
import struct

OUT = Path(__file__).resolve().parents[1] / 'assets' / 'models' / 'creatures'
ORIGIN = (0, 0, 0)
SIDES = (-1, 1)


def add(a, b):
    return tuple(x+y for x, y in zip(a, b))


def sub(a, b):
    return tuple(x-y for x, y in zip(a, b))


def mul(a, s):
    return tuple(x*s for x in a)


def cross(a, b):
    x, y, z = a
    u, v, w = b
    return (y*w-z*v, z*u-x*w, x*v-y*u)


def unit(v):
    return mul(v, 1 / sqrt(sum(x*x for x in v)))


def linear(rgb):
    def srgb(c):
        v = c / 255
        return v/12.92 if v <= 0.04045 else ((v+0.055)/1.055)**2.4
    return [srgb(c) for c in bytes.fromhex(rgb)]


def pulse(t, start, peak, release, end):
    """Smooth anticipation, hold and release without a mechanical oscillator."""
    k = min((t-start)/(peak-start), (end-t)/(end-release))
    k = max(0, min(1, k))
    return k*k*(3-2*k)


def tilt(x, y=0, z=0):
    """Local XYZ Euler angles into glTF xyzw."""
    a, b, c = sin(x/2), sin(y/2), sin(z/2)
    u, v, w = cos(x/2), cos(y/2), cos(z/2)
    return (a*v*w-u*b*c, u*b*w+a*v*c, u*v*c-a*b*w, u*v*w+a*b*c)


def gesture(name, path, value, t, clip, kind):
    """Author secondary motion on the rig. Feet keep their contact curves."""
    idle = clip == 'Idle'
    walk = clip == 'Walk'
    # The gaze pauses before the body follows, with a shorter second look.
    look = pulse(t, .08, .18, .29, .4) - .72*pulse(t, .5, .59, .65, .81)
    sniff = pulse(t, .26, .4, .57, .75)
    twitch = pulse(t, .17, .22, .23, .28) + .65*pulse(t, .63, .67, .7, .76)
    # A brief recoil or a two-stage windup and lunge. Settle before looping.
    recoil = pulse(t, 0, .19, .23, .77) - .15*pulse(t, .59, .76, .78, 1) if clip == 'React' else 0
    hit = pulse(t, .21, .4, .46, .92) - .42*pulse(t, 0, .17, .21, .36) if clip == 'Strike' else 0
    side = -1 if '-' in name else 1
    if name == 'Eyes':
        close = pulse(t, .285, .305, .31, .328) + pulse(t, .836, .849, .86, .88) if idle else max(0, recoil)
        if kind == 'sentinel':
            return (1-.45*close, 1+.31*hit-.18*close, 1)
        return (1, 1-.87*close, 1)
    if walk:
        if name == 'Reactor' and path == 'rotation':
            return tilt(.19, .188*sin(tau*t), -.067*cos(tau*t))
        return value
    if not idle:
        look = sniff = twitch = 0
    if path == 'rotation':
        if name == 'Jaw':
            return tilt(.58*hit+.17*sniff+.09*recoil)
        if name == 'Crown':
            return tilt(.51*sniff-.29*recoil+.26*hit, .73*look+.09*sin(tau*t), .18*twitch-.1*recoil)
        if name == 'Spine':
            return tilt(.14*sniff-.14*recoil+.17*hit, .087*look, .048*sin(tau*t))
        if name.startswith('Frond'):
            flick = pulse(t, .07, .13, .14, .22) if side > 0 else twitch
            return tilt(-.36*flick-.56*recoil+.4*hit, .16*look, side*(.24*sniff+.14*flick))
        if name == 'Rudder':
            return tilt(.29*sniff+.27*recoil, .31*sin(tau*t)+.37*twitch, 0)
        if name == 'Carapace':
            return tilt(.13*sniff-.19*recoil+.25*hit, .13*look, .05*sin(tau*t))
        if name.startswith('Pincer'):
            return tilt(-.45*max(0, side*look)-.56*recoil+.26*hit, side*(.34*recoil-.39*hit), -.17*side*twitch)
        if name.startswith('Mandible'):
            return tilt(-.22*recoil, side*(.42*twitch+.69*recoil-.26*hit), 0)
        if name == 'Mantle':
            return tilt(.07*cos(tau*t)-.19*recoil+.19*hit, .2*look, .24*look+.15*hit)
        if name.startswith('Ray'):
            lag = int(name[-1])
            return tilt(0, 0, side*(.17*cos(tau*t-.81*lag)+.18*recoil-.1*hit))
        if name.startswith('Bud'):
            return tilt(.19*sniff, .35*look, side*(.22*sin(2*tau*t+side)+.61*recoil-.32*hit))
        if name == 'Reactor':
            return tilt(-.23*recoil+.21*hit, .22*look-.33*hit, -.14*recoil)
        if name == 'Scanner':
            return tilt(.24*sniff+.14*recoil, .91*look+.09*sin(tau*t), 0)
        if name.startswith('Ram'):
            return tilt(-.11*sniff+.28*recoil+(-1.38 if side > 0 else .27)*hit, 0, side*.14*recoil)
    if path == 'translation':
        if name in ('Reactor', 'Carapace', 'Spine'):
            return add(value, (0, -.078*sniff-.073*recoil, .105*hit-.079*recoil))
        if name == 'Mantle':
            return add(value, (0, .146*recoil+.1*look, .11*hit))
        if name == 'Nucleus':
            return add(value, (.09*look, .142*twitch-.09*recoil, 0))
    if name == 'Bell' and path == 'scale':
        spring = .1*sniff+.36*recoil-.2*hit
        return add(value, (.54*spring, -spring, .54*spring))
    return value


class Rig:
    def __init__(self, name, light, pace, metal=0.04, roughness=0.68):
        self.name, self.pace = name, pace
        self.materials = [
            {'name': 'Cut facets', 'pbrMetallicRoughness': {
                'metallicFactor': metal, 'roughnessFactor': roughness}},
            {'name': 'Signal', 'pbrMetallicRoughness': {
                'metallicFactor': 0, 'roughnessFactor': 0.22},
             'emissiveFactor': linear(light)},
        ]
        self.vertices = defaultdict(list)
        self.indices = defaultdict(list)
        self.nodes = []
        self.pivots = []
        self.motion = []
        self.bone('Root', ORIGIN)

    def bone(self, name, pivot, parent=0):
        i = len(self.nodes)
        node = {'name': name}
        if i:
            self.nodes[parent].setdefault('children', []).append(i)
            node['translation'] = sub(pivot, self.pivots[parent])
        self.pivots.append(pivot)
        self.nodes.append(node)
        return i

    def eyes(self, pivot, parent):
        joint = self.bone('Eyes', pivot, parent)
        self.track(joint, 'scale', lambda a, w: (1, 1, 1))
        return joint

    def track(self, bone, path, fn):
        """fn(angle in radians, walking) gives a relative translation or absolute TRS."""
        if path == 'translation':
            rest = self.nodes[bone]['translation']
            self.motion.append((bone, path, lambda a, w: add(rest, fn(a, w))))
        else:
            self.motion.append((bone, path, fn))

    def swing(self, bone, axis, idle, walk, phase=0, rate=1):
        def rotate(a, w):
            half = (walk if w else idle)*sin(rate*a+phase)/2
            return (*mul(unit(axis), sin(half)), cos(half))
        self.track(bone, 'rotation', rotate)

    def face(self, joint, material, color, polygon):
        normal = unit(cross(sub(polygon[1], polygon[0]), sub(polygon[2], polygon[0])))
        verts = self.vertices[material]
        start = len(verts)
        # Gentle occlusion on downward facets, independent of day/night.
        shade = 0.84 + 0.16*normal[1]
        rgb = tuple(round(c*65535*shade) for c in linear(color))
        for p in polygon:
            verts.append((p, normal, (*rgb, 65535), (joint, 0, 0, 0)))
        for i in range(1, len(polygon)-1):
            self.indices[material].extend([start, start+i, start+i+1])

    def facet(self, joint, color, start, end, width, depth=None, taper=1,
              cut=0.46, bevel=0.14, material=0):
        """Octagonal extrusion with two bevelled rims. width/depth are diameters."""
        axis = sub(end, start)
        w = unit(axis)
        u = unit(cross((0, 0, 1) if abs(w[1]) > 0.8 else (0, 1, 0), w))
        v = cross(w, u)
        k = 1-cut
        profile = [(1, k), (k, 1), (-k, 1), (-1, k),
                   (-1, -k), (-k, -1), (k, -1), (1, -k)]
        section = [add(mul(u, x*width/2), mul(v, y*(depth or width)/2))
                   for x, y in profile]
        ends = [(0, 0.77), (bevel, 1), (1-bevel, taper), (1, taper*0.77)]
        if not bevel:
            ends = [(0, 1), (1, taper)]
        rings = [[add(add(start, mul(axis, t)), mul(d, r)) for d in section]
                 for t, r in ends]
        self.face(joint, material, color, rings[0][::-1])
        self.face(joint, material, color, rings[-1])
        for a, b in zip(rings, rings[1:]):
            for i in range(8):
                self.face(joint, material, color, [a[i-1], a[i], b[i], b[i-1]])

    def plate(self, joint, color, xyz, size, material=0, cut=0.32):
        x, y, z = xyz
        dx, dy, dz = size
        self.facet(joint, color, (x, y, z-dz/2), (x, y, z+dz/2),
                   dx, dy, cut=cut, bevel=0, material=material)

    def loft(self, joint, sections, n=10, axis='z', underside=None, material=0):
        """Sculpt a continuous profile in +Z, +Y or +X with varying radii.

        Each station is (x, y, z, radius_u, radius_v, colour to next ring).
        An optional ventral stripe is part of the same surface, eliminating
        z-fighting where the two coat colours meet.
        """
        rings = []
        for x, y, z, a, b, _ in sections:
            ring = []
            for i in range(n):
                u, v = a*cos(tau*i/n), b*sin(tau*i/n)
                offset = {'z': (u, v, 0), 'y': (u, 0, -v), 'x': (0, v, -u)}[axis]
                ring.append(add((x, y, z), offset))
            rings.append(ring)
        self.face(joint, material, sections[0][-1], rings[0][::-1])
        for j, (a, b) in enumerate(zip(rings, rings[1:])):
            for i in range(n):
                shade = sections[j][-1]
                if underside and sin(tau*(i-.5)/n) < -.64:
                    shade = underside
                self.face(joint, material, shade, [a[i-1], a[i], b[i], b[i-1]])
        self.face(joint, material, sections[-1][-1], rings[-1])

    def inlay(self, joint, color, center, width, height, facing=(0, 0, 1), n=8, material=0):
        """Shallow domed inlay. The rim embeds directly into the host skin."""
        w = unit(facing)
        u = unit(cross((0, 0, 1) if abs(w[1]) > .88 else (0, 1, 0), w))
        v = cross(w, u)
        edge = [add(center, add(mul(u, width*cos(tau*i/n)/2), mul(v, height*sin(tau*i/n)/2)))
                for i in range(n)]
        peak = add(center, mul(w, min(width, height)*.098))
        for i in range(n):
            self.face(joint, material, color, [edge[i-1], edge[i], peak])

    def eye(self, joint, center, side, diameter, iris, glint='fff9ce'):
        """Inset sclera, limbal ring, shaded iris, pupil and two catchlights."""
        w = unit((side*.31, .04, 1))
        u = unit(cross((0, 1, 0), w))
        v = cross(w, u)

        def layer(x, y, depth):
            return add(center, mul(add(add(mul(u, x), mul(v, y)), mul(w, depth)), diameter))

        # A bevelled dark orbital rim prevents the sclera showing through
        # the face as the eye closes. Rear end deliberately extends inwards.
        self.facet(joint, '192233', layer(0, 0, -.56), layer(0, 0, .035),
                   diameter, diameter*1.09, .92, cut=.55)
        for x, y, z, dx, dy, color in [
            (0, -.01, .04, .813, .888, 'fff3dc'),
            (-side*.045, .016, .115, .703, .827, '112535'),
            (-side*.047, -.026, .169, .607, .731, iris),
            (-side*.047, .056, .216, .414, .592, '111828'),
            (-.134, .195, .275, .215, .222, glint),
            (.132, -.175, .249, .088, .096, 'c1fffd'),
        ]:
            self.inlay(joint, color, layer(x, y, z), diameter*dx, diameter*dy,
                       w, n=10, material=int(color == glint))

    def encode(self):
        """Write little-endian glTF 2.0 with one skinned mesh and four clips."""
        binary, views, accessors, primitives = bytearray(), [], [], []

        def accessor(rows, shape, fmt='f', normalized=False, bounds=False):
            while len(binary) % 4:
                binary.append(0)
            start = len(binary)
            for row in rows:
                binary.extend(struct.pack('<'+fmt*len(row), *row))
            item = {'type': shape, 'count': len(rows), 'bufferView': len(views),
                    'componentType': {'B': 5121, 'H': 5123, 'f': 5126}[fmt]}
            if bounds:
                # Round bounds to the same float32 representation as positions.
                exact = list(struct.iter_unpack('<'+fmt*len(rows[0]), binary[start:]))
                item.update(min=list(map(min, zip(*exact))), max=list(map(max, zip(*exact))))
            if normalized:
                item['normalized'] = True
            accessors.append(item)
            views.append({'buffer': 0, 'byteOffset': start, 'byteLength': len(binary)-start})
            return len(accessors)-1

        for mat, verts in self.vertices.items():
            pos, normal, color, joints = zip(*verts)
            assert max(self.indices[mat]) < len(verts) <= 65535
            attributes = {
                'POSITION': accessor(pos, 'VEC3', bounds=True),
                'NORMAL': accessor(normal, 'VEC3'),
                'COLOR_0': accessor(color, 'VEC4', 'H', normalized=True),
                'JOINTS_0': accessor(joints, 'VEC4', 'B'),
                'WEIGHTS_0': accessor([(255, 0, 0, 0)]*len(verts), 'VEC4', 'B', True),
            }
            for index in attributes.values():
                views[accessors[index]['bufferView']]['target'] = 34962  # ARRAY_BUFFER
            primitives.append({'attributes': attributes, 'material': mat,
                               'indices': accessor([(i,) for i in self.indices[mat]], 'SCALAR', 'H')})
            views[-1]['target'] = 34963  # ELEMENT_ARRAY_BUFFER
        inverse = [(1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, -x, -y, -z, 1)
                   for x, y, z in self.pivots]
        skin = {'name': self.name, 'skeleton': 0, 'joints': list(range(len(self.nodes))),
                'inverseBindMatrices': accessor(inverse, 'MAT4')}
        animations = []
        for clip, duration in [('Idle', 6.4), ('Walk', self.pace), ('React', .39), ('Strike', .56)]:
            step_count = 88 if clip == 'Idle' else 28
            times = [(duration*i/step_count,) for i in range(step_count+1)]
            clock = accessor(times, 'SCALAR', bounds=True)
            # A planted leg may be still for an entire clip. Preserve its
            # channels for blending, but store two keys instead of 89 copies.
            hold_clock = accessor([times[0], times[-1]], 'SCALAR', bounds=True)
            held = {}
            samplers, channels = [], []
            for joint, path, fn in self.motion:
                keys = []
                for i in range(step_count):
                    t = i / step_count
                    value = fn(tau*t, int(clip == 'Walk'))
                    keys.append(gesture(self.nodes[joint]['name'], path, value, t, clip, self.name))
                keys.append(keys[0])
                channels.append({'sampler': len(samplers), 'target': {'node': joint, 'path': path}})
                shape = 'VEC4' if path == 'rotation' else 'VEC3'
                if keys.count(keys[0]) == len(keys):
                    if keys[0] not in held:
                        held[keys[0]] = accessor(keys[:2], shape)
                    samplers.append({'input': hold_clock, 'output': held[keys[0]]})
                else:
                    samplers.append({'input': clock, 'output': accessor(keys, shape)})
            animations.append({'name': clip, 'samplers': samplers, 'channels': channels})
        model = {
            'asset': {'version': '2.0', 'generator': 'Starforge forge_fauna.py'},
            'scene': 0, 'scenes': [{'nodes': [0, len(self.nodes)]}],
            'nodes': self.nodes + [{'name': self.name, 'mesh': 0, 'skin': 0}],
            'meshes': [{'name': self.name, 'primitives': primitives}],
            'materials': self.materials, 'skins': [skin], 'animations': animations,
            'buffers': [{'byteLength': len(binary)}], 'bufferViews': views, 'accessors': accessors,
        }
        data = bytearray(json.dumps(model, separators=(',', ':')).encode())
        data.extend(b' '*(-len(data) % 4))
        header = struct.pack('<4sII', b'glTF', 2, 28+len(data)+len(binary))
        return header + struct.pack('<I4s', len(data), b'JSON') + data + struct.pack('<I4s', len(binary), b'BIN\0') + binary


def plant_foot(angle, hip, heel, toe):
    """Vertical offset to keep the lower edge of a rotating sole on the floor."""
    return hip*(cos(angle)-1) + max(toe*sin(angle), -heel*sin(angle))


def grazers(hopper):
    # The grassland strider carries a pair of branching seed fronds. The
    # spore-country hopper has a counterweight tail, haunches and sensory ears.
    if hopper:
        r = Rig('hopper', 'ffae5b', 0.66)
        fur, belly, mane, mark, hoof = 'b25c7a', 'ffdcad', '6b395d', 'ff9350', '39283f'
        hip, shoulder, chin, face = 0.82, 0.84, 1.12, 0.51
    else:
        r = Rig('strider', '87ffbc', 0.84)
        fur, belly, mane, mark, hoof = '449284', 'ffe1a6', '225869', 'ffb548', '202f46'
        hip, shoulder, chin, face = 1.01, 1.13, 1.53, 0.64
    f, p = r.facet, r.plate
    body = r.bone('Spine', (0, hip, 0))
    if hopper:
        r.track(body, 'translation', lambda a, w: (0, 0.022*sin(a) + w*0.22*max(0, sin(a)), 0))
        r.swing(body, (1, 0, 0), 0.03, 0.19, pi/2)
    else:
        r.track(body, 'translation', lambda a, w: (0, (0.033 if w else 0.017)*sin(2*a), 0))
        r.swing(body, (0, 0, 1), 0.014, 0.05)
    # The shoulder, tucked abdomen and rounded rump share one coat surface.
    # A lighter bib continues from the belly up the front of the neck.
    jade = 'dd8894' if hopper else '64c2a5'
    shadow = '773963' if hopper else '23606b'
    light = 'fff0cf'
    r.loft(body, [
        (0, hip, -.643, .103, .153, shadow),
        (0, hip+.018, -.542, .306, .307, fur),
        (0, hip+.021, -.358, .393, .37, fur),
        (0, hip+.02, -.093, .363, .329, fur),
        (0, shoulder-.018, .161, .324, .328, fur),
        (0, shoulder, .354, .354, .391, jade),
        (0, shoulder+.064, .492, .254, .31, belly),
        (0, shoulder+.063, .541, .135, .179, belly),
    ], n=12, underside=belly)
    r.loft(body, [
        (0, shoulder-.056, .312, .286, .246, fur),
        (0, shoulder+.109, .349, .263, .265, fur),
        (0, chin-.034, face-.13, .18, .197, jade),
        (0, chin+.066, face-.088, .153, .154, jade),
    ], axis='y', underside=belly)
    # A double row of overlapping feather-like neck tufts.
    for s in SIDES:
        for i in range(3):
            x, y = .093+i*.065, shoulder+.123+i*.035
            f(body, [light, belly, jade][i], (s*x, y, .474-i*.037),
              (s*(x+.047), y-.289+i*.039, .562-i*.04), .144, .177,
              taper=.097, bevel=.21)
        # The flank markings follow the taper of the ribcage.
        for j, (x, y, z) in enumerate([(.351, .118, -.224),
                                       (.317, .141, -.066), (.305, .113, .087)]):
            f(body, [jade, mark, jade][j], (s*(x-.059), hip+y+.166, z-.07),
              (s*(x+.023), hip+y-.042, z+.026), .103, .099, .27, bevel=.22)
    for i in range(5):
        z = -.414+i*.177
        y = hip+(shoulder-hip)*(z+.55)+.28
        f(body, shadow if i < 3 else mane, (0, y-.037, z),
          (0, y+.115+.021*i, z-.129), .164, .194, .14, bevel=.22)
    tail = r.bone('Rudder', (0, hip+.07, -.43), body)
    r.swing(tail, (0, 1, 0), .49, .22, pi/2, 2)
    if hopper:
        r.loft(tail, [
            (0, .963, -1.452, .014, .014, light),
            (0, .78, -1.296, .118, .149, mark),
            (0, .696, -1.1, .203, .23, fur),
            (0, .67, -.909, .167, .164, mane),
            (0, .799, -.574, .085, .107, mane),
            (0, .867, -.419, .096, .11, mane),
        ], underside=belly)
    else:
        r.loft(tail, [
            (0, .517, -.859, .017, .019, belly),
            (0, .651, -.764, .111, .116, mark),
            (0, .807, -.702, .076, .077, mane),
            (0, 1.074, -.606, .068, .083, mane),
            (0, 1.159, -.446, .104, .091, fur),
        ], n=8, axis='y')
    head = r.bone('Crown', (0, chin, face), body)
    r.swing(head, (.42, 1, 0), .27, .075, .4)
    r.loft(head, [
        (0, chin+.038, face-.249, .14, .142, shadow),
        (0, chin+.028, face-.167, .268, .236, fur),
        (0, chin+.014, face-.025, .348, .29, fur),
        (0, chin+.009, face+.123, .345, .287, fur),
        (0, chin+.006, face+.225, .277, .233, jade),
        (0, chin-.034, face+.297, .149, .164, belly),
    ], n=12, underside=belly)
    # Upper lip, mandibular line and the two nostrils read in silhouette.
    r.loft(head, [
        (0, chin-.109, face+.112, .219, .141, belly),
        (0, chin-.115, face+.267, .221, .126, belly),
        (0, chin-.113, face+.407, .169, .093, light),
        (0, chin-.103, face+.461, .124, .063, light),
    ], n=12)
    f(head, '773d43', (-.113, chin-.159, face+.443),
      (.113, chin-.159, face+.443), .028, .019, bevel=.21)
    f(head, light, (-.125, chin-.187, face+.413),
      (.125, chin-.187, face+.413), .083, .056, bevel=.29)
    r.loft(head, [
        (0, chin-.063, face+.391, .085, .051, hoof),
        (0, chin-.061, face+.455, .113, .064, '3e3646'),
        (0, chin-.058, face+.499, .077, .044, hoof),
    ], n=8)
    for s in SIDES:
        r.inlay(head, '0e131f', (s*.045, chin-.058, face+.5), .044, .039)
        r.inlay(head, 'fff8dc', (s*.04, chin-.015, face+.475), .032, .012, (0,.6,1))
    # The warm forehead blaze splits into two brows.
    r.loft(head, [
        (0, chin+.102, face+.276, .012, .01, mark),
        (0, chin+.164, face+.256, .066, .027, mark),
        (0, chin+.255, face+.156, .111, .033, light),
        (0, chin+.288, face+.061, .079, .026, light),
    ], n=6, axis='y')
    eyes = r.eyes((0, chin+.043, face+.25), head)
    for s in SIDES:
        r.eye(eyes, (s*.19, chin+.043, face+.267), s, .199,
              'e7933e' if hopper else '33bae0')
        f(head, shadow, (s*.116, chin+.148, face+.238),
          (s*.294, chin+.177, face+.133), .043, .061, .89, bevel=.24)
        # Cream cheek planes and a pair of contrasting freckles.
        f(head, belly, (s*.156, chin-.11, face+.257),
          (s*.335, chin-.074, face+.056), .099, .134, .75)
        for i in range(2):
            r.inlay(head, mark, (s*(.246+.038*i), chin-.063+.008*i, face+.235-.039*i),
                    .046-.01*i, .04-.01*i, (s*.94,.12,1), n=6)
        ear = r.bone(f'Frond{s}', (s*.16, chin+.13, face-.04), head)
        r.swing(ear, (1, 0, s), .13, .22, s*.8, 2)
        if hopper:
            r.loft(ear, [
                (s*.163, 1.274, .453, .074, .065, mane),
                (s*.233, 1.536, .439, .15, .079, fur),
                (s*.293, 1.771, .335, .117, .065, shadow),
                (s*.346, 1.941, .198, .022, .025, shadow),
            ], axis='y')
            r.loft(ear, [
                (s*.217, 1.374, .501, .034, .021, 'fbb57a'),
                (s*.231, 1.548, .509, .089, .023, mark),
                (s*.286, 1.754, .391, .072, .024, 'ec7753'),
                (s*.333, 1.866, .284, .01, .016, mark)
            ], axis='y', n=6)
        else:
            # Swept leaf ears; an inset tinged with the same gold as the tines.
            f(ear, shadow, (s*.174, 1.668, .592),
              (s*.578, 1.833, .405), .17, .276, .16, bevel=.32)
            f(ear, mark, (s*.256, 1.708, .617),
              (s*.529, 1.811, .469), .071, .157, .16, bevel=.3)
            f(ear, light, (s*.247, 1.678, .619),
              (s*.471, 1.742, .504), .051, .059, .19, bevel=.2)
            # A continuous antler beam forks at the brow and again at the
            # crown. The young tips are luminous without lighting the base.
            r.loft(head, [
                (s*.107, 1.708, .659, .091, .082, '995036'),
                (s*.163, 1.828, .648, .07, .066, 'd5803c'),
                (s*.224, 1.918, .605, .052, .051, mark),
                (s*.308, 2.016, .503, .042, .043, 'ffd76e'),
                (s*.328, 2.179, .372, .031, .032, 'ffe6ae'),
                (s*.29, 2.264, .353, .004, .006, light),
            ], n=7, axis='y')
            for base, elbow, tip in [
                ((.173,1.839,.655),(.144,1.981,.738),(.091,2.082,.769)),
                ((.256,1.96,.57),(.422,2.026,.586),(.493,2.164,.59)),
                ((.314,2.082,.452),(.248,2.137,.424),(.181,2.215,.442)),
            ]:
                a, b, c = ((s*x,y,z) for x,y,z in (base,elbow,tip))
                f(head, mark, a, b, .079, .082, .62, bevel=0)
                f(head, 'b2fbc3', add(b, (0,-.021,0)), c, .059, .061, .12,
                  material=1, bevel=0)
        for front in SIDES:
            x = s*(0.27 if hopper and front < 0 else 0.21)
            z = 0.31*front
            y = shoulder if front > 0 else hip
            leg = r.bone(f'Leg{s}.{front}', (x, y, z))
            if hopper:
                lag = front * 0.48
                r.track(leg, 'translation', lambda a, w, t=lag, h=y:
                        (0, w*(0.27*max(0, sin(a+t)) + plant_foot(0.32*cos(a+t), h, 0.115, 0.195)),
                         -w*0.21*cos(a+t)))
                r.swing(leg, (1, 0, 0), 0, 0.32, lag+pi/2)
            else:
                lag = pi if s == front else 0
                r.track(leg, 'translation', lambda a, w, t=lag, h=y:
                        (0, w*(0.1*max(0, sin(a+t)) + plant_foot(0.36*cos(a+t), h, 0.08, 0.16)),
                         -w*0.11*cos(a+t)))
                r.swing(leg, (1, 0, 0), 0, 0.36, lag+pi/2)
            # Hock and cannon bones taper separately. The broad haunch
            # folds forwards on the hind legs, the foreleg is straighter.
            rear = front < 0
            width = .184 if rear and hopper else .151 if rear else .122
            knee = .476 if rear else .503
            heel = -.112 if rear else -.029
            pad = .195 if hopper else .16
            r.loft(leg, [
                (x, .087, z, .057, .067, hoof),
                (x, .164, z-.023, .066, .068, mark),
                (x, .213, z-.029, .069, .076, shadow),
                (x, knee-.08, z+heel*.83, .049, .056, mane),
                (x, knee, z+heel, .082, .083, mane),
                (x, knee+.062, z+heel*.84, .076, .09, fur),
                (x, y-.165, z+.061 if rear else z-.049, width, width*1.32, fur),
                (x, y+.029, z-.011, width*1.08, width*1.42, fur),
                (x, y+.153, z-.035, width*.71, width*.82, jade),
                (x, y+.198, z-.044, width*.25, width*.41, jade),
            ], n=8, axis='y')
            # Paired toes share a heel and part toward their tips.
            r.loft(leg, [
                (x, 0, z-.015, .081, pad-.095, hoof),
                (x, .055, z-.015, .092, pad-.095, hoof),
                (x, .122, z-.017, .076, .066, mane),
                (x, .164, z-.023, .059, .06, mane),
            ], axis='y', n=8)
            for toe in SIDES:
                tx = x+toe*.049
                r.loft(leg, [
                    (tx, 0, z+.071, .047, pad-.071, '152031'),
                    (tx, .046, z+.072, .052, pad-.072, hoof),
                    (tx, .103, z+.054, .044, .085, '3b4054'),
                    (x+toe*.037, .134, z+.028, .038, .065, hoof),
                ], n=7, axis='y')
            r.inlay(leg, jade, (x+s*width*1.016, y+.029, z-.023),
                    .109, .17, (s, 0, .06), n=6)
    return r


def arthropods(crystal):
    if crystal:
        r = Rig('beetle', '79fff8', 1.04, 0.37, 0.29)
        shell, ridge, edge, joint, signal = '3d469b', '9e87ef', '5ae4de', '202a50', '87fffa'
    else:
        r = Rig('crab', 'ffbd4d', 0.95, 0.16, 0.48)
        shell, ridge, edge, joint, signal = 'bf4933', 'fd913d', 'ffdc93', '522c39', 'ffe986'
    f, p = r.facet, r.plate
    body = r.bone('Carapace', (0, 0.61, 0))
    r.track(body, 'translation', lambda a, w: (0, 0.029*sin(a*(1+2*w)), 0))
    r.swing(body, (0, 0, 1), 0.025, 0.067)
    # The plastron and narrow central seam hold two independently faceted
    # wing cases. Beetles carry a long keel; crabs have a broad flared lip.
    r.loft(body, [
        (0, .719, -.743, .172, .159, joint),
        (0, .71, -.524, .518, .304, joint),
        (0, .693, -.118, .61, .333, joint),
        (0, .649, .319, .536, .251, joint),
        (0, .634, .553, .221, .133, joint),
    ], underside=edge)
    r.loft(body, [
        (0, .74, .212, .385, .267, shell),
        (0, .764, .448, .438, .256, joint),
        (0, .754, .602, .363, .193, joint),
        (0, .694, .709, .154, .118, joint),
    ], n=10)
    eyes = r.eyes((0, .8 if crystal else 1.29, .66), body)
    if crystal:
        r.loft(body, [
            (0, .76, .523, .108, .126, shell),
            (0, 1.058, .69, .099, .104, edge),
            (0, 1.124, .808, .074, .082, ridge),
            (0, 1.334, .956, .017, .032, edge),
        ], axis='y', n=7)
    for s in SIDES:
        r.loft(body, [
            (s*.149, .796, -.774, .085, .123, shell),
            (s*.259, .861, -.583, .258, .299, ridge),
            (s*.351, .886, -.296, .339, .386, ridge),
            (s*.354, .863, .025, .348, .376, shell),
            (s*.257, .804, .296, .248, .297, ridge),
            (s*.183, .766, .428, .181, .206, shell),
        ], n=10, underside=edge)
        f(body, edge, (s*.524, .631, -.535), (s*.636, .652, .206),
          .101, .093, .92, bevel=.19)
        for i in range(3):
            z = -.426+i*.282
            if crystal:
                h = [1.51, 1.774, 1.427][i]
                r.loft(body, [
                    (s*.31, 1.046, z, .111, .129, joint),
                    (s*.333, 1.244, z-.021, .154, .147, shell),
                    (s*.463, h-.046, z-.135, .107, .112, '529dcf'),
                    (s*.475, h, z-.142, .09, .101, edge),
                    (s*.516, h+.134, z-.194, .006, .011, edge),
                ], n=6, axis='y')
                f(body, signal, (s*.399, 1.247, z+.068),
                  (s*.472, h-.022, z-.049), .033, .046, .43, material=1, bevel=0)
            else:
                f(body, shell, (s*.463, .943, z), (s*.781, 1.14, z-.122), .178, .209, .093)
                f(body, edge, (s*.275, 1.037, z), (s*.349, 1.283-i*.023, z-.11),
                  .079, .205, .23, bevel=.28)
            # Six legs, alternate the tripod in contact with the ground.
            leg = r.bone(f'Tarsus{s}.{i}', (s*0.43, 0.57, z))
            lag = pi*(i+(s > 0))
            r.swing(leg, (0, 1, 0), 0, -s*0.35, lag)
            r.track(leg, 'translation', lambda a, w, t=lag:
                    (0, w*0.112*max(0, cos(a+t)), 0))
            knee = (s*(0.91 if i == 1 else 0.81), 0.67, z*1.29)
            # Flexible knee joint, painted tibia and dark hook-shaped toe.
            f(leg, joint, (s*.3, .53, z), knee, .151, taper=1.13, bevel=0)
            r.loft(leg, [
                (s*.989, .003, z*1.66, .033, .042, joint),
                (s*1.038, .173, z*1.693, .058, .069, edge),
                (s*1.032, .215, z*1.661, .061, .073, shell),
                (s*.969, .475, z*1.474, .089, .106, ridge),
                (*knee, .108, .121, shell),
                (knee[0], .748, knee[2], .067, .083, ridge),
            ], n=7, axis='y')
            r.inlay(leg, edge, add(knee, (s*.102,0,0)), .087, .092, (s,0,0))
        if crystal:
            r.eye(eyes, (s*.219, .8, .649), s, .157, '67daf9')
            f(body, edge, (s*.104, .937, .603), (s*.36, .887, .582),
              .084, .087, .31, bevel=0)
            jaw = r.bone(f'Mandible{s}', (s*.21, .65, .57), body)
            r.swing(jaw, (0, 1, 0), s*.17, s*.25, 0, 2)
            r.loft(jaw, [
                (s*.208, .672, .548, .082, .104, ridge),
                (s*.259, .543, .697, .106, .079, shell),
                (s*.194, .539, .879, .075, .052, edge),
                (s*.071, .667, .952, .018, .021, edge),
            ], n=7)
            f(jaw, edge, (s*.204,.554,.726), (s*.088,.619,.803),
              .062, taper=.11, bevel=0)
        else:
            f(body, joint, (s*.18, .87, .49), (s*.28, 1.28, .54), .107)
            f(body, ridge, (s*.206, .943, .51), (s*.242, 1.082, .531), .174, taper=.73)
            f(body, shell, (s*.28, 1.273, .383), (s*.28, 1.275, .61), .281, .29, 1.04, cut=.558)
            r.eye(eyes, (s*.28, 1.29, .641), s, .216, 'ffc45a')
            claw = r.bone(f'Pincer{s}', (s*.44, .65, .28), body)
            r.swing(claw, (1, s, 0), .17, .26, s*1.23)
            r.loft(claw, [
                (s*.386, .662, .293, .123, .131, joint),
                (s*.766, .705, .531, .122, .131, shell),
                (s*.846, .836, .724, .13, .149, ridge),
                (s*.858, .894, .887, .24, .28, ridge),
                (s*.751, .923, 1.059, .181, .262, shell),
                (s*.695, .932, 1.14, .11, .186, shell),
            ])
            for fork in SIDES:
                r.loft(claw, [
                    (s*.747, .92+fork*.162, 1.032, .123, .122, ridge),
                    (s*.704, .929+fork*.188, 1.179, .115, .094, edge),
                    (s*.602, .931+fork*.145, 1.344, .062, .051, edge),
                    (s*.545, .952+fork*.054, 1.432, .014, .021, edge),
                ], n=7)
                f(claw, edge, (s*.684, .94+fork*.129, 1.238),
                  (s*.666, .936+fork*.049, 1.26), .083, taper=.19, bevel=0)
    return r


def manta():
    # Glides on a cushion of condensed vapour. A travelling wave passes
    # through three articulated panels along each wing and into the tail.
    r = Rig('manta', '70f4ff', 1.61, 0.09, 0.48)
    f, p = r.facet, r.plate
    back, white, ice, indigo = '6397d9', 'e6f7ff', '8ae6ff', '344179'
    body = r.bone('Mantle', (0, 0.94, 0))
    r.track(body, 'translation', lambda a, w: (0, 0.103*sin(a), 0))
    r.swing(body, (1, 0, 0), 0.066, 0.13, pi/2)
    r.loft(body, [
        (0, .998, -.851, .101, .106, indigo),
        (0, .991, -.586, .229, .161, back),
        (0, .973, -.169, .343, .229, back),
        (0, .949, .194, .458, .282, back),
        (0, .937, .51, .492, .279, back),
        (0, .929, .702, .377, .213, ice),
        (0, .892, .826, .189, .108, white),
    ], n=12, underside=white)
    # Leading crest and a spine that forks into two narrow streamers.
    r.loft(body, [
        (0, 1.107, -.545, .053, .061, indigo),
        (0, 1.226, -.239, .066, .145, back),
        (0, 1.242, .197, .143, .067, ice),
        (0, 1.185, .523, .07, .051, back),
    ], n=7)
    for i in range(4):
        f(body, ice, (0,1.19,.415-i*.175),(0,1.309+i*.039,.313-i*.175),
          .091, .128, .081, bevel=.27)
    tail = body
    for i in range(3):
        z = -0.62-i*0.31
        tail = r.bone(f'Tail{i}', (0, 0.98, z), tail)
        r.swing(tail, (1, 0.42, 0), 0.20, 0.32, -0.66*i)
        f(tail, ice if i == 2 else indigo, (0, 0.98, z+0.035), (0, 0.98, z-0.34),
          0.17 if i == 2 else 0.109, 0.089, 0.62, material=int(i == 2))
    f(body, indigo, (-.114,.873,.819), (.114,.873,.819), .026, .029)
    for s in SIDES:
        f(tail, white, (0,.98,-1.36), (s*.166,1.056,-1.761), .14, .059, .12)
    eyes = r.eyes((0, 1.02, .82), body)
    for s in SIDES:
        r.eye(eyes, (s*.267, 1.02, .712), s, .179, '53e0fb')
        f(body, indigo, (s*.124, 1.153, .498), (s*.333, 1.114, .639),
          .079, .061, .58, bevel=.14)
        # Curling cephalic fins and three gill grooves under each root.
        r.loft(body, [
            (s*.344, .903, .507, .1, .124, white),
            (s*.473, .819, .711, .104, .091, ice),
            (s*.48, .841, .915, .073, .077, white),
            (s*.367, .972, 1.058, .021, .028, white),
        ], n=8)
        for i in range(3):
            f(body, indigo, (s*.162,.713,.41-i*.111),
              (s*.343,.79,.366-i*.11), .021, .036, .57, bevel=0)
        wing = body
        for i in range(3):
            x = .27+i*.35
            z = .06-i*.133
            wing = r.bone(f'Ray{s}.{i}', (s*x, .97, z), wing)
            r.swing(wing, (0, 0, s), .132, .245, -.81*i+pi/2)
            chord = .551-.126*i
            # Curved leading edge with scalloped, translucent-looking vanes.
            sections = [
                (s*(x-.059), .973, z, chord, .126-i*.029, [back, ice, white][i]),
                (s*(x+.172), 1.009, z-.061, chord*.91, .112-i*.031, [back, ice, white][i]),
                (s*(x+.409), 1.013, z-.154, chord*(.21 if i == 2 else .731), .068-i*.029, [back, ice, white][i]),
            ]
            r.loft(wing, sections[::s], n=8, axis='x', underside=white)
            for j in range(3):
                px = x+.031+j*.114
                f(wing, [white, ice, white][j], (s*px, .978, z-.113),
                  (s*(px+.156), .956, z-.751+.142*i+.057*j),
                  .176, .102, .096, bevel=.214)
            for j in range(2):
                px = x+.103+j*.158
                h = 1.117-.027*i-.009*j
                f(wing, indigo, (s*px, h-.074, z+.108), (s*(px+.041),h+.002,z-.13),
                  .102, .078, .283, bevel=.25)
                r.inlay(wing, ice, (s*(px+.024),h+.013,z-.028),
                        .051,.087,(0,1,0), material=1)
    return r


def blob():
    r = Rig('blob', 'd4ff66', 1.11)
    f, p = r.facet, r.plate
    # Single convex translucent shell; eyes and enzyme core remain opaque.
    r.materials.append({
        'name': 'Marsh jelly', 'alphaMode': 'BLEND',
        'pbrMetallicRoughness': {'baseColorFactor': [1, 1, 1, 0.53],
                                 'roughnessFactor': 0.27, 'metallicFactor': 0},
    })
    gel, leaf, night, seed = '75e6a3', '28aa88', '193550', 'edff87'
    body = r.bone('Bell', ORIGIN)
    r.track(body, 'scale', lambda a, w:
            (1-0.072*sin(a), 1+(0.14 if w else 0.056)*sin(a), 1-0.072*sin(a)))
    r.track(body, 'translation', lambda a, w: (0, w*0.118*max(0, sin(a)), 0))
    # An opalescent bell over the luminous organ. The overlapping lobes
    # fold around the lower rim and stay rooted during the squash cycle.
    r.loft(body, [
        (0,.099,0,.377,.36,leaf),
        (0,.29,0,.52,.473,gel),
        (0,.528,0,.479,.464,gel),
        (0,.769,-.018,.437,.42,'92f0bb'),
        (0,.989,-.031,.314,.304,'a5f3bf'),
        (0,1.08,-.03,.155,.181,'bcfacc'),
    ], axis='y', n=12, material=2)
    r.loft(body, [
        (0,.12,0,.441,.416,leaf),
        (0,.238,0,.465,.462,leaf),
        (0,.343,0,.382,.371,gel),
        (0,.391,0,.261,.25,leaf),
    ], axis='y', n=10)
    core = r.bone('Nucleus', (0, 0.6, 0), body)
    r.track(core, 'translation', lambda a, w: (0.036*sin(a), 0.062*cos(a*2), 0))
    f(core, seed, (0, 0.23, 0), (0, 0.83, 0), 0.49, 0.45, 0.69, material=1, bevel=0.27)
    for i in range(8):
        x, z = 0.394*sin(i*pi/4), 0.394*cos(i*pi/4)
        foot = r.bone(f'Lobe{i}', (x, 0.19, z), body)
        r.track(foot, 'translation', lambda a, w, t=i*pi/4:
                (0, (0.023+0.04*w)*(1+sin(2*a+t)), 0))
        f(foot, leaf if i%2 else gel, (x, 0.027, z), (x*0.85, 0.32, z*0.85), 0.351,
          0.34, 0.85, cut=0.54, bevel=0.29)
    eyes = r.eyes((0, .65, .41), body)
    for s in SIDES:
        r.eye(eyes, (s*.177,.647,.416), s, .157, 'b5db54')
        for i in range(3):
            r.inlay(body, 'e2ffab', (s*(.245+.044*i),.51+.029*i,.418-.034*i),
                    .046-i*.007, .053-i*.008, (s*.87,.15,1), n=7)
        tendril = r.bone(f'Bud{s}', (s*.14, .97, 0), body)
        r.swing(tendril, (0, 0, 1), .21, .49, s, 2)
        tip = (s*.33, 1.33 if s > 0 else 1.21, -.12)
        r.loft(tendril, [
            (s*.14,.916,0,.083,.068,leaf),
            (s*.201,1.084,-.028,.036,.036,leaf),
            (s*.279,tip[1]-.049,-.082,.031,.036,gel),
            (*tip,.052,.052,gel),
        ], axis='y', n=6)
        # Five petals radiate from each luminous pollen sac.
        f(tendril, seed, add(tip,(0,-.062,0)),add(tip,(0,.094,0)),
          .13, .122, .91, material=1, bevel=.271)
        for i in range(5):
            ang = tau*i/5
            f(tendril, 'f89d69' if s > 0 else 'ffc983', add(tip,(0,-.047,0)),
              add(tip,(.141*sin(ang),.113+.023*cos(ang*2),.141*cos(ang))), .107, .076,
              .172, bevel=.28)
        # The enzyme pods adhere to the shell along its curved sides.
        for i in range(4):
            a = .91+.48*i
            x, z = .446*sin(a), .411*cos(a)
            y = .671-.116*sin(2*a)
            f(body, 'a5f6ce', (s*x*.87,y,z*.87), (s*x*1.031,y+.059,z*1.031),
              .079, .077, .51, bevel=.26)
        f(body, night, (0,.472,.469), (s*.082,.513,.453), .028, .03, .74, bevel=0)
    # Glancing reflections across the top of the bell.
    for x,y,z,d in [(-.126,.934,.294,.115),(-.213,.881,.27,.059),(.086,.993,.267,.039)]:
        r.inlay(body,'ccffe8',(x,y,z),d,d*.557,(x,.64,1),n=8)
    return r


def sentinel():
    # A ruined observatory's ceramic sentry, with a scanning monocular,
    # recessed reactor and articulated twin pile drivers.
    r = Rig('sentinel', 'ff4f26', 0.53, 0.59, 0.37)
    f, p = r.facet, r.plate
    iron, bronze, slate, glaze, heat = '23273a', 'db7e44', '485775', 'f6d8a2', 'ff613b'
    torso = r.bone('Reactor', (0, 0.86, 0))
    r.track(torso, 'translation', lambda a, w: (0, (0.051 if w else 0.013)*sin(2*a), 0))
    r.swing(torso, (0, 1, 0), 0.086, 0.189)
    # The excavator's chest shields a recessed concentric gyroscope. The
    # flared shoulder yoke leaves the waist free to rotate about Reactor.
    r.loft(torso, [
        (0,.664,0,.287,.206,iron),
        (0,.766,0,.322,.221,slate),
        (0,.858,0,.307,.204,bronze),
        (0,.903,0,.266,.187,iron),
        (0,1.083,0,.231,.198,iron),
        (0,1.183,0,.277,.196,iron),
    ], axis='y', n=8)
    r.loft(torso, [
        (0,.971,.002,.249,.199,iron),
        (0,1.067,.011,.334,.246,slate),
        (0,1.353,.011,.493,.34,slate),
        (0,1.471,.005,.499,.333,bronze),
        (0,1.515,0,.453,.285,iron),
        (0,1.536,0,.312,.211,iron),
    ], axis='y', n=10)
    r.loft(torso, [
        (0,1.263,.224,.269,.269,iron),
        (0,1.263,.312,.274,.274,bronze),
        (0,1.263,.358,.241,.241,glaze),
        (0,1.263,.366,.202,.202,iron),
        (0,1.263,.374,.176,.176,iron),
    ], n=12)
    for i in range(8):
        a = tau*i/8
        x, y = .139*cos(a), 1.263+.139*sin(a)
        f(torso, heat if i%2 else bronze, (x,y,.361), (x,y,.394), .058,.058,
          material=int(i%2), bevel=0)
    f(torso, heat, (0,1.263,.368), (0,1.263,.429), .178, .178, .91, material=1)
    r.inlay(torso, 'ffe0af',(0,1.263,.43), .086, .086)
    head = r.bone('Scanner', (0,1.53,0), torso)
    r.swing(head, (.16,1,0), .61,-.17)
    r.loft(head, [
        (0,1.664,-.209,.156,.116,slate),
        (0,1.671,-.091,.249,.186,iron),
        (0,1.692,.123,.269,.186,iron),
        (0,1.667,.263,.189,.121,iron),
    ], n=8)
    r.loft(head, [
        (0,1.799,-.213,.149,.049,bronze),
        (0,1.818,-.079,.256,.093,glaze),
        (0,1.826,.176,.301,.106,glaze),
        (0,1.774,.319,.221,.036,bronze),
    ], n=8)
    eyes = r.eyes((0,1.659,.29), head)
    p(eyes, heat, (0,1.659,.275), (.356,.047,.062),1)
    f(eyes, bronze, (0,1.659,.26),(0,1.659,.328),.165,.165,.91)
    f(eyes, iron, (0,1.659,.317),(0,1.659,.345),.121,.124,.95,bevel=0)
    f(eyes, heat, (0,1.659,.338),(0,1.659,.367),.091,.093,.71,material=1)
    r.inlay(eyes, 'ffd791', (-.009,1.675,.368),.035,.03)
    for s in SIDES:
        f(head, bronze, (s*.19,1.691,-.031),(s*.311,1.691,-.031),.229,.226,.796)
        f(head, iron, (s*.293,1.691,-.031),(s*.323,1.691,-.031),.119,.114,bevel=0)
        f(head, bronze, (s*.242,1.705,-.098),(s*.319,1.989,-.209),.077,.069,.61)
        f(head, heat, (s*.317,1.976,-.2),(s*.331,2.022,-.224),.046,.051,.65,material=1)
        f(torso, glaze, (s*.125,1.127,.218),(s*.415,1.421,.178),.12,.119,1.38)
        f(torso, bronze, (s*.163,.978,-.19),(s*.257,1.58,-.318),.18,.21)
        for i in range(3):
            p(torso,heat,(s*.225,1.259+i*.077,-.382-i*.019),(.11,.035,.047),1)
        arm = r.bone(f'Ram{s}', (s*.474,1.393,0),torso)
        lag = pi if s < 0 else 0
        r.swing(arm,(1,0,0),.052,.608,lag)
        r.loft(arm, [
            (s*.509,1.218,0,.13,.198,iron),
            (s*.546,1.283,0,.217,.249,bronze),
            (s*.552,1.346,0,.214,.239,glaze),
            (s*.533,1.516,0,.199,.24,glaze),
            (s*.489,1.637,0,.116,.177,slate),
        ], n=8, axis='y')
        f(arm, slate,(s*.61,1.402,0),(s*.752,1.402,0),.238,.232,.896)
        f(arm, bronze,(s*.716,1.402,0),(s*.769,1.402,0),.143,.148,.81,bevel=0)
        p(arm, iron,(s*.544,1.481,.22),(.119,.082,.057))
        p(arm, heat,(s*.544,1.481,.25),(.069,.044,.012),1)
        f(arm, iron,(s*.518,1.29,0),(s*.571,.974,.046),.194)
        f(arm, bronze,(s*.622,1.29,.059),(s*.676,.973,.129),.053,taper=1.08)
        r.loft(arm, [
            (s*.607,.668,.157,.137,.141,bronze),
            (s*.603,.731,.151,.176,.189,slate),
            (s*.589,.971,.114,.199,.198,slate),
            (s*.561,1.071,.087,.166,.16,iron),
        ], axis='y',n=8)
        f(arm,heat,(s*.597,.764,.327),(s*.587,.973,.297),.068,.065,.514,material=1,bevel=0)
        for finger in [-1,0,1]:
            x = s*(.602+.084*finger)
            f(arm, iron, (x,.708,.16), (x,.536,.201), .094,.136,.933)
            f(arm, bronze,(x,.558,.191),(x,.527,.088),.086,.082,.831,bevel=0)
        leg = r.bone(f'Strut{s}', (s*.223,.822,0))
        r.swing(leg, (1,0,0),0,-.64,lag)
        r.track(leg, 'translation', lambda a,w,t=lag:
                (0,w*(.169*max(0,cos(a+t)) + plant_foot(-.64*sin(a+t),.822,.175,.295)),0))
        x = s*.223
        f(leg,iron,(x,.88,0),(x,.43,-.05),.251,.29)
        f(leg,bronze,(x-s*.143,.475,0),(x+s*.143,.475,0),.231,.231)
        f(leg,iron,(x+s*.124,.475,0),(x+s*.157,.475,0),.147,.147,bevel=0)
        f(leg,slate,(x,.134,0),(x,.461,0),.226,.251,1.31)
        f(leg,glaze,(x,.191,.125),(x,.494,.152),.144,.079,1.447)
        r.loft(leg, [
            (x,0,.06,.179,.235,iron),
            (x,.059,.06,.185,.235,bronze),
            (x,.092,.055,.18,.233,slate),
            (x,.186,.014,.135,.151,iron),
        ], axis='y',n=8)
    return r



def leg_gait(r, bones, pivots, phase):
    """Solve the sagittal chain from a planted paw, preserving its sole angle.

    Paws alternate on diagonal pairs. Contact slides back by exactly the
    nominal travel of the root. Cubic return cancels any velocity discontinuity
    at touchdown; the hips settle a few cm on long extensions.
    """
    hip, knee, foot = bones
    a, b, c = pivots
    u, v = sub(b, a), sub(c, b)
    l1, l2 = hypot(*u[1:]), hypot(*v[1:])
    thigh, shin = atan2(u[2], -u[1]), atan2(v[2], -v[1])
    direction = -1 if shin < thigh else 1
    # Metres/sec, fraction of the cycle on the ground, peak toe clearance.
    speed, support, lift = {
        'aurora': (3.24, .36, .155), 'embercat': (3.24, .245, .135),
        'ram': (2.25, .45, .134), 'ibis': (1.71, .51, .205),
        'halite': (1.26, .56, .101),
    }[r.name]

    def pose(angle, walking):
        if not walking:
            return 0, 0, 0
        t = ((angle + phase) / tau) % 1
        swing = max(0, (t-support)/(1-support))
        z = (support*.5 - t + swing*swing*(3-2*swing))*speed*r.pace
        height = sin(pi*swing)**2*lift
        y = a[1] - c[1] - height
        # Match the maximum reach without stretching the leg mesh.
        settle = min(0, sqrt(max(0, (l1+l2-.003)**2-z*z)) - y)
        y += settle
        cosine = (y*y + z*z - l1*l1 - l2*l2)/(2*l1*l2)
        bend = direction * acos(max(-1, min(1, cosine)))
        alpha = atan2(z, y) - atan2(l2*sin(bend), l1+l2*cos(bend))
        # Local +X rotation sends a downward vector backwards.
        top = thigh - alpha
        mid = shin - thigh - bend
        assert abs(l1*sin(thigh-top) + l2*sin(shin-top-mid) - z) < 1e-5
        assert abs(l1*cos(thigh-top) + l2*cos(shin-top-mid) - y) < 1e-5
        return top, mid, settle

    r.track(hip, 'rotation', lambda a, w: tilt(pose(a, w)[0]))
    r.track(knee, 'rotation', lambda a, w: tilt(pose(a, w)[1]))
    r.track(foot, 'rotation', lambda a, w: tilt(-sum(pose(a, w)[:2])))
    r.track(hip, 'translation', lambda a, w: (0, pose(a, w)[2], 0))


def markings(r, spine, head, s, y, h, width, palette):
    """Species silhouettes and markings in the existing two draw batches."""
    coat, dark, pale, signal = palette
    f = r.facet
    if r.name == 'aurora':
        # A fan of translucent-looking neck plumes; scattered fawn spots
        # follow the ribs instead of being stamped on a flat plane.
        for j in range(4):
            root = (s*.114, y+.12+.115*j, .4+.079*j)
            tip = add(root, (s*.092, -.12, -.41+.022*j))
            f(spine if j == 0 else head, [dark, coat, '91e4c0', pale][j],
              root, tip, .12, .14, .11, bevel=0)
        for x,dy,z in [(.258,.16,-.29),(.293,.11,-.165),(.242,.21,-.109),(.237,.21,.04)]:
            r.inlay(spine, pale, (s*x,y+dy,z), .052, .069, (s,.65,0), n=6)
    elif r.name == 'embercat':
        # Ember stripes wrap from the dorsal ridge down the flanks.
        for j, (x, z, top) in enumerate([(.28,-.37,.26),(.297,-.18,.29),
                                         (.31,.016,.32),(.286,.224,.338)]):
            start = (s*.038, y+top, z)
            elbow = (s*x*.718, y+top*.777, z+.041)
            f(spine, dark, start, elbow, .101, .065, .86, bevel=0)
            f(spine, dark, elbow, (s*x, y+.063, z+.111), .089, .057, .19, bevel=0)
            if j % 2 == 0:
                f(spine, signal, add(elbow,(s*.019,.008,0)), (s*x,y+.138,z+.088),
                  .026, .029, .21, material=1, bevel=0)
        # Longer tufted cheeks and retractable canine tips.
        f(head,pale,(s*.174,h-.01,.824),(s*.31,h-.17,.65),.133,.167,.11)
        f(head,pale,(s*.062,h-.058,.977),(s*.067,h-.158,.988),.053,taper=.1)
    elif r.name == 'ram':
        # A layered wool ruff with an iron brow and split chin beard.
        for j in range(5):
            z = .094+j*.103
            f(spine, ['383d5e','646984','9695ad','ded2ba','ffefcf'][j],
              (s*.172,y+.196,z),(s*(.447-.024*j),y-.265,z-.061),
              .276,.222,.59)
        f(head, dark, (s*.043,h-.09,.86),(s*.085,h-.409,.79),.134,.17,.22)
        f(head, pale, (s*.01,h+.158,.854),(s*.184,h+.216,.699),.109,.106,.7)
    elif r.name == 'ibis':
        # Heron throat blade and a swept coral crest.
        for j in range(3):
            start = (s*(.03+.042*j), h+.22, .667)
            f(head, ['ef735d','ffa174',pale][j], start,
              add(start,(s*.083,.066-.049*j,-.468+.074*j)),.12,.08,.1)
            base = (s*(.071+.057*j),y+.167,.473-.061*j)
            f(spine, pale,base,add(base,(s*.044,-.429+.037*j,-.16)),.105,.131,.07)
        f(head,dark,(s*.034,h-.065,1.38),(s*.009,h-.151,1.547),.065,.056,.08)
    elif r.name == 'skiff':
        # Flared gill slits, flexible sensory barbels and luminous tips.
        for j in range(4):
            base = (s*(width-.027*j), y+.002, .15-.128*j)
            f(spine,pale,base,add(base,(-s*.171,-.08,-.136)),.036,taper=.6,bevel=0)
        a = (s*.128,h-.072,.842)
        b = (s*.351,h-.063,1.173)
        c = (s*.528,h+.043,1.275)
        f(head, dark, a,b,.077,taper=.68)
        f(head, pale, b,c,.071,taper=.52)
        f(head, signal,c,add(c,(s*.143,.036,.065)),.111,.069,.08,material=1)
    else:
        # Halite grows angular salt rosettes on its shoulders.
        for j in range(4):
            base = (s*(.248+.044*(j%2)),y+.143,.31-.188*j)
            tip = add(base,(s*(.11+.05*j),.274+.093*(j%2),-.119))
            f(spine, ['d39fbc','e5b9cb'][j%2],base,tip,.176,.143,.45,cut=.22)
            f(spine, pale, tip, add(tip,(s*.029,.068,-.022)), .085,.081,.05,bevel=0)


def frontier(kind):
    """Articulated fauna of the three habitable worlds, dimensions in metres."""
    coat, dark, pale, signal, pace = {
        'aurora': ('558c80','203f50','ffdfae','7fffe0',.81),
        'embercat': ('cb6542','402e44','ffdaa5','ffcf70',.59),
        'ram': ('697591','283043','ede3db','8cd3ff',.71),
        'ibis': ('d4f5f5','234064','ffe1aa','ff836d',.95),
        'skiff': ('276287','142a52','86daef','69ffff',.87),
        'halite': ('aa85b3','443467','fff1d1','ffb063',.68),
    }[kind]
    bird, ray, bug = kind == 'ibis', kind == 'skiff', kind == 'halite'
    cat, buck, ram = kind == 'embercat', kind == 'aurora', kind == 'ram'
    r = Rig(kind, signal, pace, .17 if bug else .035)
    f = r.facet
    y = 1.14 if bird or buck else .63 if bug or cat else .94
    width = .55 if bug or ray else .42 if ram else .31
    spine = r.bone('Mantle' if ray else 'Spine', (0,y,0))
    r.swing(spine,(1,0,.2),.03,.08)
    r.track(spine,'translation',lambda a,w:(0,(.09 if ray else .024)*sin(a*(2 if w else 3)),0))
    r.loft(spine,[(0,y+.06,-.72,.09,.1,dark),(0,y,-.46,width*.89,.25,coat),
                  (0,y,0,width,.19 if ray else .32,coat),(0,y+.05,.4,width*.82,.29,coat),
                  (0,y+.08,.56,.16,.15,pale)],n=12,underside=pale)
    lift = .69 if bird else .45 if buck else .13 if ray or bug else .24
    neck = r.bone('Neck',(0,y+.12,.32),spine)
    r.swing(neck,(1,0,0),.047,-.12)
    h = y+lift
    f(neck,coat,(0,y+.05,.32),(0,h,.65),.3 if bird else .42,taper=.44 if bird else .82)
    head = r.bone('Crown',(0,h,.61),neck)
    r.swing(head,(1,.3,0),.04,.08)
    if ray:
        r.loft(head,[(0,h,.44,.29,.13,dark),(0,h+.01,.67,.427,.164,coat),
                     (0,h,.913,.344,.111,pale),(0,h-.041,1.047,.22,.046,dark)],underside=pale)
    elif bug:
        r.loft(head,[(0,h,.46,.22,.172,dark),(0,h+.04,.68,.33,.26,coat),
                     (0,h,.87,.247,.176,dark),(0,h-.034,.965,.15,.103,dark)],n=8)
    else:
        r.loft(head,[(0,h,.51,.14,.13,dark),(0,h+.05,.67,.26,.225,coat),
                     (0,h+.02,.86,.226,.16,pale),(0,h-.05,.99,.116,.09,dark)],underside=pale)
    eyes = r.eyes((0,h+.078,.943),head)
    jaw = r.bone('Jaw',(0,h-.06,.8),head)
    r.swing(jaw,(1,0,0),.04,.075)
    if ray:
        f(jaw,dark,(-.186,h-.076,.987),(.186,h-.076,.987),.091,.054,bevel=0)
    elif not bug:
        f(head,dark,(0,h,.91),(0,h-.065,1.48 if bird else 1.05),.204,.11,.13 if bird else .74)
        f(jaw,signal if bird else pale,(0,h-.11,.8),(0,h-.12,1.44 if bird else 1.01),.167,.066,.2 if bird else .8)
    for s in SIDES:
        markings(r, spine, head, s, y, h, width, (coat, dark, pale, signal))
        # Keep the orbital rim clear of the tapered cheek even at blink extremes.
        if bug:
            for i, (x,dy,z,d) in enumerate([(.103,.064,.934,.139),(.225,.043,.868,.094),
                                            (.158,.146,.842,.072)]):
                r.inlay(eyes, signal,(s*x,h+dy,z),d,d,(s*.33,.17,1),material=1)
                r.inlay(eyes, dark,(s*x,h+dy,z+.013),d*.42,d*.63)
            f(jaw,pale,(s*.103,h-.034,.942),(s*.084,h-.18,1.042),.1,taper=.18)
        elif ray:
            r.eye(eyes,(s*.274,h+.062,.937),s,.112,signal)
            for i in range(3):
                r.inlay(head,signal,(s*(.045+.059*i),h+.064,.966),.037,.058,
                        (0,.91,.4), n=6,material=1)
        else:
            r.eye(eyes,(s*.147,h+.078,.943),s,.123 if bird else .157,signal)
            f(head,dark,(s*.055,h+.139,.915),(s*.224,h+.167,.823),.053,.056,.61)
            f(head,coat,(s*.18,h-.009,.87),(s*.28,h-.055,.685),.085,.13,.35)
        if cat:
            for j in range(3):
                f(head,pale,(s*.096,h-.032-j*.022,.98),(s*(.32-.014*j),h-.06*j,.915),.015,taper=.16,bevel=0)
        ear = r.bone(f'Frond{s}',(s*.152,h+.179,.64),head)
        r.swing(ear,(1,0,s*.5),.12,.21)
        tip = (s*(.26 if cat else .38),h+(.42 if cat else .27),.4 if bird or ray else .57)
        f(ear,dark,(s*.13,h+.14,.68),tip,.172,.122,.19)
        f(ear,signal,(s*.15,h+.16,.727),add(tip,(0,0,.023)),.081,.037,.2,material=1)
        if buck or ram:
            # Branched antlers or a segmented horn coiling around each cheek.
            a = (s*.13,h+.21,.72)
            for i in range(5):
                t = (i+1)*1.04
                b = (s*(.24+.052*i), h+.34+.098*i,.69-.099*i) if buck else (
                    s*(.26+.044*i), h+.09+.27*cos(t), .61-.27*sin(t))
                f(head,pale if i%2 else dark,a,b,.1 if buck else .204-.023*i,taper=.78)
                if buck and i in (1,3):
                    f(head,signal,b,add(b,(.046*s,.18,.119)),.063,taper=.07,material=1)
                a=b
        for i in range(4):
            r.inlay(spine,signal if i==0 else dark,(s*width*(.93-.035*abs(i-2)),y+.11,.29-i*.19),
                    .093,.13,(s,.4,0),material=int(i==0))
        if bird or ray:
            parent = spine
            for i in range(3):
                x = (.24+i*(.43 if ray else .24))*s
                wing = r.bone(f'Ray{s}.{i}',(x,y+.11,-.08*i),parent)
                r.swing(wing,(0,0,1),s*.11,s*(.45 if ray else .22),-.81*i)
                end = (x+s*(.45 if ray else .26),y+.11-.023*i,-.08*(i+1))
                f(wing,coat,(x,y+.11,-.08*i),end,.65-.09*i,.157,.88)
                for j in range(3):
                    base = add(end,(-s*.067*j,.026,0))
                    f(wing,[dark,pale,coat][j],base,add(base,(s*.137,-.09,-.58-.052*j)),.14,.08,.13,bevel=0)
                # Broad, overlapping primary feathers fill the leading edge.
                vane = .458 if ray else .282
                for j in range(3):
                    start = add(end, (-s*vane*j/3,.084,.056))
                    tip = add(start, (s*.191,-.09,-.793+.054*j+.055*i))
                    f(wing, ['367ca7',pale,coat][j] if ray else [pale,'f38f79',coat][j],
                      start,tip,vane*.54,.075,.19,bevel=0)
                if ray:
                    f(wing,signal,add(end,(-s*.35,.087,.099)),add(end,(0,.083,.083)),
                      .044,.031,.62,material=1,bevel=0)
                parent = wing
        if bug:
            arm = r.bone(f'Pincer{s}',(s*.33,y,.26),spine)
            r.swing(arm,(1,0,0),.05,.24,s)
            claw = r.bone(f'Mandible{s}',(s*.59,y,.86),arm)
            r.swing(claw,(0,1,0),.13,.17)
            f(arm,dark,(s*.33,y,.26),(s*.59,y,.86),.16,.21)
            for j in SIDES:
                f(claw if j<0 else arm,coat,(s*.59,y,.79),(s*(.59+j*.117),y+.1,1.09),.196,taper=.43)
        # Alternating tripods, diagonal quadruped gait, or opposite wading steps.
        for i,z in enumerate([] if ray else [0] if bird else [-.39,0,.39] if bug else [-.38,.34]):
            phase = pi*(i+(s>0))
            x = s*width*.66
            a = (x,y-.065,z)
            b = (x*(2.13 if bug else 1.08),y*(.84 if bug else .53),z+(.128 if z>0 else -.146))
            c = (x*(2.56 if bug else 1.08),.105,z)
            hip = r.bone(f'Hip{s}.{i}',a)
            knee = r.bone(f'Knee{s}.{i}',b,hip)
            foot = r.bone(f'Paw{s}.{i}',c,knee)
            leg_gait(r, (hip, knee, foot), (a,b,c), phase)
            f(hip,coat,a,b,.082 if bird else .233,taper=.6)
            f(knee,dark,b,c,.068 if bird else .145,taper=.64)
            f(knee,signal,c,add(c,(0,.044,0)),.111,bevel=0)
            if bird:
                f(foot,dark,(c[0],.102,z),(c[0],.033,z+.02),.084,taper=.94)
                for j in [-1,0,1]:
                    f(foot,signal,(c[0],.037,z+.005),(c[0]+.091*j,.021,z+.273-.082*abs(j)),
                      .072,.074,.32,bevel=0)
                f(foot,dark,(c[0],.058,z),(c[0],.028,z-.089),.064,taper=.28,bevel=0)
            elif bug:
                f(foot,dark,(c[0],.126,z),(c[0]+s*.057,.029,z+.049),.112,taper=.42)
                f(foot,pale,(c[0]+s*.032,.083,z),(c[0]+s*.121,.015,z+.091),.057,taper=.2)
            elif cat:
                r.plate(foot, dark,(c[0],.074,z+.016),(.165,.144,.176))
                for j in [-1,0,1]:
                    r.plate(foot,coat,(c[0]+j*.066,.051,z+.121-.021*abs(j)),(.083,.102,.149))
            else:
                r.plate(foot,dark,(c[0],.094,z),(.14,.118,.139))
                for j in SIDES:
                    r.plate(foot,dark,(c[0]+j*.041,.061,z+.049),(.076,.122,.185))
                    r.plate(foot,pale,(c[0]+j*.044,.027,z+.118),(.062,.054,.062))
    if ram or bug:
        for i in range(5):
            base=(0,y+.23,.31-i*.18)
            f(spine,dark if i%2 else coat,base,add(base,(0,.18+.059*(i%3),-.135)),.48,.143,.3)
    parent, a = spine,(0,y,-.56)
    for i in range(5 if cat or ray else 3):
        b=add(a,(0,.072 if cat else -.035,-.218 if cat or ray else -.12))
        tail=r.bone('Rudder' if not i else f'Tail{i}',a,parent)
        r.swing(tail,(0,1,.33),.18,.223,-.67*i)
        f(tail,coat if i%2 else dark,a,b,.142 if not bird else .24,.134,.81)
        a,parent=b,tail
    f(parent,signal,a,add(a,(0,.054,-.142)),.185,.14,.08,material=1)
    return r


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--check', action='store_true', help='Test files without overwriting')
    args = parser.parse_args()
    for rig in (grazers(False), grazers(True), arthropods(False), arthropods(True),
                manta(), blob(), sentinel(),
                *(frontier(k) for k in ('aurora','embercat','ram','ibis','skiff','halite'))):
        assert len({n['name'] for n in rig.nodes}) == len(rig.nodes)
        assert len({(j, path) for j, path, _ in rig.motion}) == len(rig.motion)
        triangles = sum(len(indices)//3 for indices in rig.indices.values())
        assert triangles < 5000, (rig.name, triangles)
        data = rig.encode()
        path = OUT / f'{rig.name}.glb'
        if args.check:
            if path.read_bytes() != data:
                raise ValueError(f'{path} does not match the rig source')
        else:
            path.write_bytes(data)
        print(f'{rig.name:10} {len(rig.nodes):2} bones {triangles:4} triangles {len(data):7} bytes')


if __name__ == '__main__':
    main()
