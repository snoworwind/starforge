"""Offline model inspection. blender -b -t 2 -P tools/voyage_suit_review.py -- /tmp/sol.png"""

import math
import os
import sys
from pathlib import Path

import bpy
from mathutils import Matrix, Vector

ROOT = Path(__file__).resolve().parents[1]
path = sys.argv[sys.argv.index("--") + 1] if "--" in sys.argv else "/tmp/sol.png"
bpy.ops.wm.read_factory_settings(use_empty=True)
scene = bpy.context.scene
scene.render.engine = "CYCLES"
scene.cycles.samples = int(os.environ.get("SAMPLES", "28"))
scene.cycles.max_bounces = 2
scene.cycles.diffuse_bounces = 1
scene.cycles.sample_clamp_indirect = 2.0
scene.cycles.use_denoising = False
scene.render.resolution_x = 1920
scene.render.resolution_y = 1200
scene.render.resolution_percentage = int(os.environ.get("RES", "90"))
scene.render.filepath = path
scene.view_settings.view_transform = "AgX"
scene.view_settings.look = "AgX - Medium High Contrast"
scene.world = bpy.data.worlds.new("Night")
scene.world.use_nodes = True
bg = scene.world.node_tree.nodes["Background"]
bg.inputs["Color"].default_value = (0.13, 0.18, 0.29, 1)
bg.inputs["Strength"].default_value = 0.75


def aim(o, p):
    o.rotation_euler = (Vector(p) - o.location).to_track_quat("-Z", "Y").to_euler()


def lamp(p, energy, size, color):
    bpy.ops.object.light_add(type="AREA", location=p)
    o = bpy.context.object
    aim(o, (0, 0, 1.0))
    o.data.energy = energy
    o.data.size = size
    o.data.color = color
    return o


def mat(c, emit=0):
    m = bpy.data.materials.new("Studio")
    m.use_nodes = True
    bs = m.node_tree.nodes.get("Principled BSDF")
    bs.inputs["Base Color"].default_value = (*c, 1.0)
    bs.inputs["Roughness"].default_value = 0.9
    bs.inputs["Emission Color"].default_value = (*c, 1.0)
    bs.inputs["Emission Strength"].default_value = emit
    return m


def model(x, y, angle):
    bpy.ops.import_scene.gltf(filepath=str(ROOT / "assets/voyage/suit/sol.glb"))
    root = next(o for o in bpy.context.selected_objects if o.type == "ARMATURE")
    root.location = (x, y, 0.0)
    root.rotation_mode = "XYZ"
    root.rotation_euler.z = angle
    return root


def bend(root, names, angles):
    world = Matrix.Identity(4)
    for name, angle in zip(names, angles):
        bone = root.pose.bones[name]
        pivot = Matrix.Translation(bone.bone.head_local)
        world = world @ pivot @ Matrix.Rotation(angle, 4, "X") @ pivot.inverted()
        bone.matrix = world @ bone.bone.matrix_local


def panel(center, dims, material):
    bpy.ops.mesh.primitive_cube_add(location=center)
    ob = bpy.context.object
    ob.scale = dims
    ob.data.materials.append(material)
    return ob


def stage():
    deck = mat((0.018, 0.022, 0.028))
    deck.node_tree.nodes["Principled BSDF"].inputs["Roughness"].default_value = 0.47
    steel = mat((0.041, 0.057, 0.062))
    wall = mat((0.007, 0.014, 0.023))
    track = mat((0.24, 0.337, 0.41), 2.0)
    for x in range(-5, 6):
        for y in range(-4, 4):
            panel((x, y, -0.067), (0.498, 0.498, 0.065), deck)
        panel((x, -4.1, 1.15), (0.49, 0.03, 3.0), wall)
        panel((x - 0.49, -4.06, 1.15), (0.015, 0.014, 3.0), steel)
        panel((x, -4.06, 0.28), (0.485, 0.014, 0.03), steel)
        panel((x, -4.06, 0.211), (0.456, 0.014, 0.007), track)
    for x in (-2.35, 2.35):
        panel((x, -4.05, 1.55), (0.18, 0.02, 1.8), steel)
        panel((x, -4.02, 1.55), (0.088, 0.024, 1.8), wall)
        panel((x, -3.98, 2.3), (0.034, 0.021, 0.55), track)


def stance(root, moving=False):
    root.pose.bones["Helmet"].rotation_mode = "XYZ"
    root.pose.bones["Helmet"].rotation_euler.y = 0.23 if moving else -0.27
    bend(root, ["Humerus L", "Elbow L", "Palm L"], [-0.21, 0.18, 0.0])
    bend(root, ["Humerus R", "Elbow R", "Palm R"], [0.056, 0.22, -0.07])
    if moving:
        bend(root, ["Femur L", "Knee L", "Boot L"], [0.38, -0.29, -0.08])


def studio():
    bg.inputs["Color"].default_value = (0.102, 0.142, 0.195, 1.0)
    bg.inputs["Strength"].default_value = 0.56
    stage()
    close = model(0.447, 2.191, -0.52)
    close.location.z = -0.40
    stance(close)
    close.pose.bones["Helmet"].rotation_euler.y = 0.058
    front = model(-0.163, -0.04, 0.36)
    stance(front)
    rear = model(-1.045, -0.18, math.pi - 0.43)
    stance(rear, True)
    key = lamp((2.42, 3.13, 3.4), 293, 1.38, (1.0, 0.88, 0.74))
    key.data.shape = "RECTANGLE"
    key.data.size_y = 0.28
    fill = lamp((-3.3, 2.4, 1.53), 132, 3.0, (0.61, 0.74, 0.93))
    fill.data.shape = "RECTANGLE"
    fill.data.size_y = 1.21
    edge = lamp((-1.47, -1.42, 2.02), 452, 1.53, (0.39, 0.67, 0.96))
    edge.data.shape = "RECTANGLE"
    edge.data.size_y = 0.152
    lamp((1.57, -0.91, 1.84), 211, 0.84, (1.0, 0.76, 0.56))
    catch = lamp((-0.63, 3.91, 2.36), 27, 1.15, (0.72, 0.88, 0.98))
    catch.data.shape = "RECTANGLE"
    catch.data.size_y = 0.068
    bpy.ops.object.camera_add(location=(0, 4.86, 1.115))
    cam = bpy.context.object
    aim(cam, (0, 0, 0.942))
    cam.data.lens = 55
    cam.data.sensor_fit = "VERTICAL"
    scene.camera = cam


studio()
bpy.ops.render.render(write_still=True)
