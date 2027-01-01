"""Renders the wireframe tile of a GLB with Cycles (a runner has no GPU) and prints what the test checks as one JSON line:
<blender> -b --factory-startup -P wireframe.py -- <scripts directory> <glb> <tile.png>"""
import json
import sys

import bpy
import numpy as np

scripts, glb, tile = sys.argv[sys.argv.index("--") + 1:]
sys.path.insert(0, scripts)
from review_wireframe import wireframe_tile  # noqa: E402

bpy.ops.wm.read_factory_settings(use_empty=True)
bpy.ops.import_scene.gltf(filepath=glb)
scene = bpy.context.scene
scene.render.engine = "CYCLES"
scene.cycles.samples = 1
scene.render.resolution_x, scene.render.resolution_y = 240, 240
scene.view_settings.view_transform = "Standard"
camera = bpy.data.objects.new("camera", bpy.data.cameras.new("camera"))
camera.location, camera.rotation_euler = (4, 0, 0.8), (1.5708, 0, 1.5708)
scene.collection.objects.link(camera)
scene.camera = camera
meshes = [o for o in bpy.data.objects if o.type == "MESH" and o.find_armature()]
names = lambda: [slot.material.name for o in meshes for slot in o.material_slots]
objects, materials = len(bpy.data.objects), names()
triangles = wireframe_tile(meshes, tile)
image = bpy.data.images.load(tile)
pixels = np.empty(240 * 240 * 4, np.float32)
image.pixels.foreach_get(pixels)
luma = pixels.reshape(240, 240, 4)[..., :3].mean(-1)
print("WIREFRAME " + json.dumps({"triangles": triangles, "restored": names() == materials and len(bpy.data.objects) == objects,
                                 "lines": int(((luma > 0.02) & (luma < 0.25)).sum()), "surface": int(((luma > 0.4) & (luma < 0.95)).sum()),
                                 "label": int((luma[:30, :120] > 0.5).sum())}))
