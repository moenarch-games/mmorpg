"""Greyhaven Outpost inn, an original scripted building for the existing pinned Blender script backend.

One run builds one part of the inn (#272, kits/greyhaven-inn.md). This file owns the layout every part shares and the
colliders. The drawn parts are simple meshes with baked maps (#970), built and baked by ``inn_rooms.py`` from the same
layout.

Frame, shared by every part: metres, glTF right-handed +Y up, origin at the footprint's base
centre, front (the door wall) facing +Z. The footprint is 14 x 10 m and the ridge is at most
6 m high, the Outpost inn collider of mmorpg (id 101).

Parts:
- ``shell``: walls with the doorway and windows, timber framing, the floor and the threshold, plus
  an empty node ``door.hinge`` where the door's hinge sits when it is closed;
- ``ceiling``: the interior ceiling and its beams, hideable for interior views;
- ``roof``: the roof slopes, gables and ridge, hideable for interior views;
- ``door``: the door leaf with its hinge axis on the origin (+Y), closed along +X, and an empty
  node ``hinge`` at the origin;
- ``furniture``: the bar counter, back shelf, tables, chairs, stools, barrels and hearth, one named
  node per item; items of one model share its mesh;
- ``collision``: one axis-aligned box per collider, named ``collider.<tag>.<name>`` with the tags
  ``wall``, ``floor``, ``door`` (in the door's own frame) and ``furniture``.

Every run but the collision's declares ``ROOM_INPUTS``: ``rooms`` (inn_rooms.py), ``garden`` (village_garden.py, the oak
and its helpers), ``common`` (kit_common.py), ``lodBake`` (lod_bake.py) and ``wood`` (the CC0 planks photograph).

Geometry is authored in glTF axes and converted to Blender's Z-up once (``to_blender``). No
randomness is used.
"""
import math

import bpy

PARTS = ("shell", "ceiling", "roof", "door", "furniture", "collision")
ROOM_INPUTS = {"rooms", "garden", "common", "lodBake", "wood"}
COLLIDER = "collider"  # the collision boxes' material

# Layout (metres). Outer wall faces at x = +/-HX and z = +/-HZ.
HX, HZ, T = 6.8, 4.8, .3
IX, IZ = HX - T, HZ - T
WALL_H = 3.2
CEILING_Y, CEILING_T = 3.0, .08
FLOOR_T = .02
RIDGE_Y, EAVE_OUT = 6.0, .2
DOOR = {"x0": -.6, "x1": .6, "height": 2.2}
WINDOW = {"width": 1.0, "sill": 1.0, "head": 2.1}
WINDOWS = {"front": [-3.8, 3.8], "back": [-3.8, .6], "left": [1.6], "right": [1.0]}
# The leaf stands off the hinge by ``gap``; its last plank ends 2 mm short of ``width``.
LEAF = {"width": 1.18, "height": 2.17, "thickness": .06, "gap": .01}
# The hinge sits just inside the room's face of the doorway, so the open leaf lies along the inner wall.
HINGE = (DOOR["x0"], 0.0, IZ + .03)


def to_blender(point):
    x, y, z = point
    return (x, -z, y)


# ----------------------------------------------------------- furniture layout

TABLES = [(-4.3, -2.2), (-4.3, 1.4), (-1.6, -1.2)]
TABLE = (1.4, .8, .76)
CHAIR = (.44, .44, .46, .96)
BAR = [((2.2, -3.4), (6.0, -2.8)), ((2.2, -2.8), (2.8, -1.6))]
BAR_H = 1.08
SHELF = ((2.4, -IZ), (6.3, -IZ + .32), 2.3)
STOOLS = [(3.2, -2.35), (4.2, -2.35), (5.2, -2.35)]
BARRELS = [(6.0, -1.9), (6.0, -1.1), (-6.0, 4.0), (-5.25, 4.05)]
BARREL = (.34, .9)
HEARTH = ((-IX, -1.0), (-IX + .6, 1.0), 1.25)


def chair_positions():
    out = []
    for t, (x, z) in enumerate(TABLES, start=1):
        for k, (dx, dz, facing) in enumerate([(-.38, -.62, 1), (.38, -.62, 1), (-.38, .62, -1), (.38, .62, -1)], start=1):
            out.append((f"chair.{t}.{k}", x + dx, z + dz, facing))
    return out


def furniture_items():
    """``(name, collider box min, collider box max)`` of every furniture item."""
    items = []
    for i, ((x0, z0), (x1, z1)) in enumerate(BAR, start=1):
        items.append((f"bar-counter.{i}", (x0, 0, z0), (x1, BAR_H + .04, z1)))
    (sx0, sz0), (sx1, sz1), sh = SHELF
    items.append(("back-shelf", (sx0, 0, sz0), (sx1, sh, sz1)))
    for t, (x, z) in enumerate(TABLES, start=1):
        w, d, h = TABLE
        items.append((f"table.{t}", (x - w / 2, 0, z - d / 2), (x + w / 2, h, z + d / 2)))
    for name, x, z, _ in chair_positions():
        w, d, _, back = CHAIR
        items.append((name, (x - w / 2, 0, z - d / 2), (x + w / 2, back, z + d / 2)))
    for i, (x, z) in enumerate(STOOLS, start=1):
        items.append((f"stool.{i}", (x - .19, 0, z - .19), (x + .19, .72, z + .19)))
    r, h = BARREL
    for i, (x, z) in enumerate(BARRELS, start=1):
        items.append((f"barrel.{i}", (x - r * 1.08, 0, z - r * 1.08), (x + r * 1.08, h, z + r * 1.08)))
    (hx0, hz0), (hx1, hz1), hh = HEARTH
    items.append(("hearth", (hx0, 0, hz0), (hx1, hh, hz1)))
    return items


def layout():
    """What inn_rooms.py builds the drawn parts from."""
    names = ("HX", "HZ", "T", "IX", "IZ", "WALL_H", "CEILING_Y", "CEILING_T", "FLOOR_T", "RIDGE_Y", "EAVE_OUT", "DOOR", "WINDOW", "WINDOWS", "LEAF")
    return {**{name: globals()[name] for name in names}, "SEAT": CHAIR[2], "ITEMS": furniture_items(),
            "FACING": {name: facing for name, _, _, facing in chair_positions()}}


# ------------------------------------------------------------------- colliders

def colliders():
    """``(node name, box min, box max)`` of every collider."""
    boxes = []

    def collider(tag, name, lo, hi):
        boxes.append((f"collider.{tag}.{name}", lo, hi))

    collider("wall", "front.left", (-HX, 0, IZ), (DOOR["x0"], WALL_H, HZ))
    collider("wall", "front.right", (DOOR["x1"], 0, IZ), (HX, WALL_H, HZ))
    collider("wall", "front.lintel", (DOOR["x0"], DOOR["height"], IZ), (DOOR["x1"], WALL_H, HZ))
    collider("wall", "back", (-HX, 0, -HZ), (HX, WALL_H, -IZ))
    collider("wall", "left", (-HX, 0, -IZ), (-IX, WALL_H, IZ))
    collider("wall", "right", (IX, 0, -IZ), (HX, WALL_H, IZ))
    collider("floor", "interior", (-IX, 0, -IZ), (IX, FLOOR_T, IZ))
    w, h, t, gap = LEAF["width"], LEAF["height"], LEAF["thickness"], LEAF["gap"]
    collider("door", "leaf", (gap, FLOOR_T, -t / 2), (gap + w, FLOOR_T + h, t / 2))
    for name, lo, hi in furniture_items():
        collider("furniture", name, lo, hi)
    return boxes


def collider_mesh(name, lo, hi):
    (x0, y0, z0), (x1, y1, z1) = lo, hi
    corners = [(x0, y0, z0), (x1, y0, z0), (x1, y1, z0), (x0, y1, z0), (x0, y0, z1), (x1, y0, z1), (x1, y1, z1), (x0, y1, z1)]
    mesh = bpy.data.meshes.new(f"{name}-geometry")
    mesh.from_pydata([to_blender(p) for p in corners], [], [(0, 3, 2, 1), (4, 5, 6, 7), (0, 1, 5, 4), (2, 3, 7, 6), (1, 2, 6, 5), (0, 4, 7, 3)])
    return mesh


def collider_material():
    result = bpy.data.materials.new(COLLIDER)
    result.use_nodes = True
    shader = next(n for n in result.node_tree.nodes if n.type == "BSDF_PRINCIPLED")
    shader.inputs["Base Color"].default_value = (.8, .1, .6, 1)
    shader.inputs["Roughness"].default_value = 1.0
    return result


def validate(p, inputs):
    if type(p) is not dict or set(p) != {"schemaVersion", "part"}:
        raise ValueError("inn requires exactly schemaVersion and part")
    if type(p["schemaVersion"]) is not int or p["schemaVersion"] != 1:
        raise ValueError("inn schemaVersion must be 1")
    if p["part"] not in PARTS:
        raise ValueError("inn part must be one of " + ", ".join(PARTS))
    expected = ROOM_INPUTS if p["part"] != "collision" else set()
    if set(inputs) != expected:
        raise ValueError(f"the inn's {p['part']} takes exactly the inputs {sorted(expected)}")


def add_empties(empties):
    for name, point in empties:
        empty = bpy.data.objects.new(name, None)
        empty.location = to_blender(point)
        bpy.context.scene.collection.objects.link(empty)
        empty.select_set(True)


def export(output_path, baked):
    bpy.ops.export_scene.gltf(
        filepath=output_path, export_format="GLB", use_selection=True,
        export_yup=True, export_texcoords=baked, export_normals=True, export_tangents=False,
        export_animations=False, export_skins=False, export_morph=False,
        export_cameras=False, export_lights=False, export_extras=baked)


def generate_baked(output_path, part, inputs):
    """A drawn part: a simple mesh with one material of baked maps (inn_rooms.py)."""
    rooms, common = inputs.load_source("rooms"), inputs.load_source("common")
    rooms["use"](layout(), inputs.load_source("garden"), common)
    objects, baked = rooms["build"](part, bpy.context.scene.collection, inputs["wood"], inputs.load_source("lodBake"))
    bpy.ops.object.select_all(action="DESELECT")
    empties = {"shell": [("door.hinge", HINGE)], "door": [("hinge", (0.0, 0.0, 0.0))]}.get(part, [])
    add_empties(empties)
    for obj in objects:
        obj.select_set(True)
    bpy.context.view_layer.update()
    export(output_path, True)
    corners = [obj.matrix_world @ v.co for obj in objects for v in obj.data.vertices]
    points = [(p.x, p.z, -p.y) for p in corners]
    return {"triangleCount": sum(len(face.vertices) - 2 for obj in objects for face in obj.data.polygons),
            "uniqueTriangleCount": sum(len(face.vertices) - 2 for data in {obj.data for obj in objects} for face in data.polygons),
            "nodes": sorted([obj.name for obj in objects] + [name for name, _ in empties]),
            "bounds": {"min": [round(min(p[i] for p in points), 6) for i in range(3)], "max": [round(max(p[i] for p in points), 6) for i in range(3)]},
            "materials": sorted({slot.name for obj in objects for slot in obj.data.materials}), **baked}


def generate_collision(output_path):
    material = collider_material()
    bpy.ops.object.select_all(action="DESELECT")
    objects, points = [], []
    for name, lo, hi in colliders():
        mesh = collider_mesh(name, lo, hi)
        mesh.materials.append(material)
        obj = bpy.data.objects.new(name, mesh)
        bpy.context.scene.collection.objects.link(obj)
        obj.select_set(True)
        objects.append(obj)
        points += [lo, hi]
    export(output_path, False)
    return {"triangleCount": 12 * len(objects), "nodes": sorted(obj.name for obj in objects),
            "bounds": {"min": [round(min(p[i] for p in points), 6) for i in range(3)], "max": [round(max(p[i] for p in points), 6) for i in range(3)]},
            "materials": [COLLIDER]}


def generate(output_path, arguments, inputs):
    validate(arguments, inputs)
    part = arguments["part"]
    bpy.ops.object.select_all(action="SELECT")
    bpy.ops.object.delete(use_global=False)
    built = generate_collision(output_path) if part == "collision" else generate_baked(output_path, part, inputs)
    return {"recipe": "greyhaven-inn-v1", "parameters": arguments, "part": part, "unit": "meter",
            "axes": "right-handed-y-up", "origin": "footprint-base-center", "facing": "+Z", **built}
