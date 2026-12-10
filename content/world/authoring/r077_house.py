"""Compose roadside homes from measured Outpost wall, foundation and roof modules."""

import json
from math import pi
from pathlib import Path

import numpy as np
import shapely

from r077_glb import Scene
from r077_town import _rotation, _world

KIT = "buildings/outpost.kit"
HOUSE_FORMS = ("cottage", "longhouse", "gabled")
DEFAULT_HOUSE_SEED = 1402
HOUSE_RECIPE_SCHEMA = "r077.house-recipe/v1"
HOUSE_FRAME = {"units": "metres", "up": "+Y", "entranceFaces": "+Z", "yawUnits": "radians",
               "origin": "centre of wall footprint at wall base"}


def add_outpost_structure(scene, item, position, yaw):
    parent = scene.group(item["node"], translation=position, rotation=_rotation(yaw), scale=item["scale"])
    for part in item["parts"]:
        scene.model(part["path"], part["name"], parent=parent, translation=part["position"],
                    rotation=_rotation(part["yaw"]))


def compose_house(path, item, public, asset_tooling):
    scene = Scene()
    scene.doc["scenes"][0]["name"] = item["id"]
    scene.doc["asset"]["generator"] = "MMORPG r077 modular house"
    add_outpost_structure(scene, item, [0, 0, 0], 0)
    return scene.compose(path, public, asset_tooling)



def kit_part(key, name, x, z, quarters=0, *, y=0, variant="default"):
    return {"name": name, "path": f"{KIT}/scenes/outpost.kit.{key}/{variant}.gltf",
            "position": [x, y, z], "yaw": quarters * pi / 2}


def select_house_forms(form, seed, size):
    if form == "mixed":
        start = seed % len(HOUSE_FORMS)
        return [HOUSE_FORMS[(start + i) % len(HOUSE_FORMS)] for i in range(size)]
    if form not in HOUSE_FORMS:
        raise ValueError(f"Unknown hamlet house form {form}")
    return [form] * size


def house_parts(form, seed, lot):
    """Lay out each facing wall in full/half bays and match the pitch, end caps and eaves."""
    width, depth = {"cottage": (6, 6), "longhouse": (10, 7), "gabled": (6, 8)}[form]
    rng = np.random.default_rng([seed, lot])
    # Shift the opening by at most one metre while keeping a full bay on each side.
    door = int(rng.integers(-1, 2))
    variant = "slate" if form == "gabled" else "default"
    parts, walls = [], []
    for side, length in enumerate((width, depth, width, depth)):
        normal = (depth if side % 2 == 0 else width) / 2
        intervals = [(-length / 2, length / 2)]
        if side == 0:
            intervals = [(-length / 2, door - 1), (door - 1, door + 1), (door + 1, length / 2)]
        for i, (start, end) in enumerate(intervals):
            bays = [2] * (int(end - start) // 2) + [1] * (int(end - start) % 2)
            window = int(rng.integers(max(1, bays.count(2))))
            for j, bay in enumerate(bays):
                local_x = start + bay / 2
                x, z = _world(0, 0, side * pi / 2, (local_x, normal))
                label = f"{side + 1}-{i + 1}-{j + 1}"
                is_door = side == 0 and i == 1
                if is_door:
                    key = "wall-door"
                elif bay == 1:
                    key = "wall-half"
                else:
                    key = "wall-window" if j == window else "wall"
                parts.append(kit_part(key, f"{key}-{label}", float(x), float(z), side))
                if not is_door:
                    skirt = "foundation-half-050" if bay == 1 else "foundation-050"
                    parts.append(kit_part(skirt, f"foundation-{label}", float(x), float(z), side))
                    walls.append([float(x), float(z)])
                start += bay

    for i, (x, z) in enumerate(((width / 2, depth / 2), (width / 2, -depth / 2),
                                (-width / 2, -depth / 2), (-width / 2, depth / 2))):
        parts.append(kit_part("corner", f"corner-{i + 1}", x, z, i))
        parts.append(kit_part("foundation-corner-050", f"foundation-corner-{i + 1}", x, z, i))
        walls.append([x, z])

    # The leaf opens inward on the same socket specified in the published house recipe.
    parts.append(kit_part("door", "door-open", door - 0.58, depth / 2 - 0.12, 1, y=0.01))
    ridge_turn = 3 if form == "gabled" else 0
    ridge_length = depth if form == "gabled" else width
    is_wide = form == "longhouse"
    roof = "roof-wide" if is_wide else "roof"
    gable = "gable-wide" if is_wide else "gable"
    for i, along in enumerate(np.arange(1 - ridge_length / 2, ridge_length / 2, 2)):
        x, z = _world(0, 0, ridge_turn * pi / 2, (along, 0))
        parts.append(kit_part(roof, f"roof-bay-{i + 1}", float(x), float(z), ridge_turn, variant=variant))
    for end, sign in enumerate((1, -1)):
        x, z = _world(0, 0, ridge_turn * pi / 2, (sign * ridge_length / 2, 0))
        parts.append(kit_part(gable, f"gable-{end + 1}", float(x), float(z), ridge_turn + 1 + 2 * end))
        parts.append(kit_part(f"{roof}-verge", f"roof-verge-{end + 1}", float(x), float(z),
                              ridge_turn + 2 * end, variant=variant))
        # Put the chimney on the end wall away from the narrow gabled entrance.
        if sign == -1:
            parts.append(kit_part("chimney", "chimney", float(x), float(z), ridge_turn + 1 + 2 * end))
    return parts, (door, depth / 2 + 0.22), np.asarray(walls)


def measure_parts(public, parts, scale, cache):
    """Measure projected hulls from the actual source meshes after each part's transform."""
    import trimesh
    from trimesh.resolvers import ZipResolver

    hulls = []
    for part in parts:
        source = part["path"]
        if source not in cache:
            path = Path(public) / source
            doc = json.loads(path.read_text())
            resources = {entry["uri"]: (path.parent / entry["uri"]).read_bytes() for entry in doc["buffers"]}
            mesh = trimesh.load_scene(path, resolver=ZipResolver(resources), skip_materials=True,
                                      process=False).to_mesh()
            cache[source] = shapely.MultiPoint(mesh.vertices[:, [0, 2]]).convex_hull
        hull = np.asarray(cache[source].exterior.coords)
        x, _, z = part["position"]
        hulls.extend(_world(x, z, part["yaw"], hull) * np.asarray(scale)[[0, 2]])
    return np.asarray(shapely.MultiPoint(hulls).convex_hull.exterior.coords)[:-1]
