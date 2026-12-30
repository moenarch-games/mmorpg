"""Shared by the scripts that write a `content/greyhaven/dressing` file: the exported site's ground,
the placement file and the Blender review's collections, materials and meshes. Standard library only;
the review helpers need `bpy`, so only a run in Blender calls them.
"""
import json
import math

UNITS = 100


def context(path):
    """The site context a script exported beforehand."""
    if not path.exists():
        raise SystemExit(f'{path} is missing; export the site context first (see the docstring)')
    return json.loads(path.read_text())


def sample(site, x, z):
    """The physical ground and the drawn surface at a point, units."""
    column = round((x - site['origin'][0]) / site['step'])
    row = round((z - site['origin'][1]) / site['step'])
    if not (0 <= column < site['columns'] and 0 <= row < site['rows']):
        raise SystemExit(f'the site context does not cover ({x}, {z}); widen --half')
    index = row * site['columns'] + column
    return site['ground'][index], site['surface'][index]


def lowest(site, centre, half_extents, yaw, steps=6):
    """The lowest ground or drawn surface under a footprint (metres, degrees), units."""
    c, s = math.cos(math.radians(yaw)), math.sin(math.radians(yaw))
    hx, hz = half_extents
    offsets = [(-hx + 2 * hx * i / steps, -hz + 2 * hz * j / steps)
               for i in range(steps + 1) for j in range(steps + 1)]
    return min(min(sample(site, centre[0] + (c * x + s * z) * UNITS, centre[1] + (-s * x + c * z) * UNITS))
               for x, z in offsets)


def footprint_distance(boxes, x, z):
    """Metres to the nearest of the footprints `(x, z, half x, half z)` (negative inside one)."""
    best = math.inf
    for bx, bz, hx, hz in boxes:
        ox, oz = abs(x - bx) - hx, abs(z - bz) - hz
        if ox <= 0 and oz <= 0:
            return -1
        best = min(best, math.hypot(max(ox, 0), max(oz, 0)) / UNITS)
    return best


def write_placements(path, area, placed):
    """The dressing file, one placement per line."""
    lines = ['{', '  "version": 1,', f'  "area": "{area}",', '  "placements": [']
    lines += ['    ' + json.dumps(p, separators=(',', ':')) + (',' if i + 1 < len(placed) else '')
              for i, p in enumerate(placed)]
    lines += ['  ]', '}']
    path.write_text('\n'.join(lines) + '\n')


# Blender review: game (x, y, z) metres are Blender (x, -z, y).

def review_root(name):
    """The review's own collection, emptied of an earlier run."""
    import bpy
    root = bpy.data.collections.get(name) or bpy.data.collections.new(name)
    if root.name not in bpy.context.scene.collection.children:
        bpy.context.scene.collection.children.link(root)
    for collection in [*root.children, root]:
        for obj in list(collection.objects):
            bpy.data.objects.remove(obj, do_unlink=True)
    for child in list(root.children):
        bpy.data.collections.remove(child)
    return root


def review_child(root, label):
    import bpy
    collection = bpy.data.collections.new(f'{root.name} {label}')
    root.children.link(collection)
    return collection


def material(name, colour, roughness=0.9):
    import bpy
    mat = bpy.data.materials.get(name) or bpy.data.materials.new(name)
    mat.use_nodes = True
    shader = next(n for n in mat.node_tree.nodes if n.type == 'BSDF_PRINCIPLED')
    shader.inputs['Base Color'].default_value = (*colour, 1)
    shader.inputs['Roughness'].default_value = roughness
    mat.diffuse_color = (*colour, 1)
    return mat


def add_mesh(collection, name, vertices, faces, mat, colour=None):
    """A flat-shaded object of game-space `vertices`; `colour` shows in object-colour shading."""
    import bpy
    data = bpy.data.meshes.new(name)
    data.from_pydata([(x, -z, y) for x, y, z in vertices], [], faces)
    data.update()
    for polygon in data.polygons:
        polygon.use_smooth = False
    data.materials.append(mat)
    obj = bpy.data.objects.new(name, data)
    if colour:
        obj.color = colour
    collection.objects.link(obj)
    return obj


def add_vines(collection, placed, height_of, mat, colour=None):
    """One upright quad, a metre wide, per ivy placement."""
    for p in placed:
        x, y, z = (v / UNITS for v in p['position'])
        turn = p['yaw'] / 65536 * math.tau
        top = y + height_of(p)
        sx, sz = math.cos(turn) * 0.5, -math.sin(turn) * 0.5
        quad = [(x - sx, y, z - sz), (x + sx, y, z + sz), (x + sx, top, z + sz), (x - sx, top, z - sz)]
        add_mesh(collection, p['id'], quad, [(0, 1, 2, 3)], mat, colour)


def add_collider(collection, item, mat):
    """A generated collision mesh as a wireframe."""
    position = item['position']
    obj = add_mesh(collection, f'collider {item["id"]}',
                   [[(p + v) / UNITS for p, v in zip(position, vertex)] for vertex in item['vertices']],
                   [tuple(t) for t in item['triangles']], mat)
    obj.display_type = 'WIRE'
