"""Compose roadside homes from measured Outpost wall, foundation and roof modules."""

import json
from hashlib import sha256
import subprocess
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


def house_requests(form, seed, size, roof="family"):
    if roof not in {"family", "shingle", "slate"}:
        raise ValueError(f"Unknown house roof {roof}")
    requests = []
    for i, family in enumerate(select_house_forms(form, seed, size), 1):
        settings = {
            "cottage": {"length": 6, "span": 6, "roofline": "eaves-front", "elevations.left": {"windows": 0}, "chimney": "left"},
            "longhouse": {"length": 10, "span": 7, "roofline": "eaves-front"},
            "gabled": {"length": 8, "span": 6, "roofline": "gable-front", "chimney": "back"},
        }[family].copy()
        settings["roof"] = ("slate" if family == "gabled" else "shingle") if roof == "family" else roof
        settings["doorway"] = "leaf"
        requests.append({"set": settings, "seeds": {"layout": (seed + i) % (2 ** 31)}})
    return requests


def plan_houses(asset_tooling, requests):
    if not requests:
        return []
    result = subprocess.run(["bun", str(Path(asset_tooling) / "scripts/build-outpost-house.ts"), "plan"],
                            input=json.dumps({"requests": requests}), text=True, capture_output=True, check=False)
    if result.returncode:
        raise ValueError(f"Outpost house planner failed: {result.stderr.strip()}")
    plans = json.loads(result.stdout)["plans"]
    if len(plans) != len(requests):
        raise ValueError("Outpost house planner returned the wrong number of plans")
    return plans


def door_open_angle(public):
    root = Path(public) / KIT
    manifest = json.loads((root / "manifest.json").read_text())
    descriptor, = [attachment for asset in manifest["assets"] for attachment in asset["attachments"]
                   if attachment["name"] == "outpost-descriptor"]
    payload = (root / "attachments" / (descriptor["sha256"] + ".json")).read_bytes()
    if sha256(payload).hexdigest() != descriptor["sha256"]:
        raise ValueError("Outpost descriptor hash mismatch")
    data = json.loads(payload)
    door, = [asset for asset in data["assets"] if asset["key"] == "outpost.kit.door"]
    return door["hinge"]["openAngle"]


def house_parts(planned, open_angle):
    """Adapt canonical module transforms to the regional scene and fit 0.5 m footings."""
    plan, roof = planned["plan"], planned["roof"]
    parts, walls = [], []
    for index, item in enumerate(plan["items"]):
        key = item["key"].removeprefix("outpost.kit.")
        yaw = item["yawDegrees"] * pi / 180
        if key == "door":
            yaw += open_angle
        variant = "slate" if roof == "slate" and item["key"] in planned["roofParts"] else "default"
        parts.append({"name": f"{key}-{index + 1}", "path": f"{KIT}/scenes/{item['key']}/{variant}.gltf",
                      "position": item["translation"], "yaw": yaw})
    for index, footing in enumerate(plan["foundations"]):
        x, y, z = footing["translation"]
        key = footing["module"] + "-050"
        parts.append({"name": f"footing-{index + 1}", "path": f"{KIT}/scenes/outpost.kit.{key}/default.gltf",
                      "position": [x, y, z], "yaw": footing["yawDegrees"] * pi / 180})
        if footing["module"] != "foundation-chimney":
            walls.append([x, z])
    step, = plan["steps"]
    door = step["translation"]
    # Front doors face +Z in the canonical house frame.
    return parts, (door[0], door[2] + 0.22), np.asarray(walls)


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
