"""Compose roadside homes from measured Outpost wall, foundation and roof modules."""

import json
from hashlib import sha256
import subprocess
from math import degrees, pi
from pathlib import Path

import numpy as np
import shapely
from shapely import affinity

from r077_glb import Scene
from r077_parameters import DEFAULT_LONGHOUSE_LENGTH, longhouse_metres
from r077_settlement_props import COTTAGE_FURNITURE, WORKROOM_FURNITURE, settlement_prop_model
from r077_town import _rotation, _world

KIT = "buildings/outpost.kit"
HOUSE_FORMS = ("cottage", "longhouse", "gabled")
HOUSE_ATTACHMENTS = ("none", "side-porch", "side-workroom")
HOUSE_ENTRIES = ("family", "flush", "recessed")
HOUSE_FLOORS = ("earth", "planks")
HOUSE_FOUNDATIONS = ("stock", "stepped")
FLOOR_TILE = "buildings/outpost-floor.kit/scenes/outpost-floor.kit.tile/default.gltf"
PORCH_PREFIX = "porch-"
WORKROOM_PREFIX = "workroom-"
ATTACHMENT_PREFIX = {"side-porch": PORCH_PREFIX, "side-workroom": WORKROOM_PREFIX}
DEFAULT_HOUSE_SEED = 1402
HOUSE_RECIPE_SCHEMA = "r077.house-recipe/v1"
HOUSE_FRAME = {"units": "metres", "up": "+Y", "entranceFaces": "+Z", "yawUnits": "radians",
               "origin": "centre of wall footprint at wall base"}


def add_outpost_structure(scene, item, position, yaw):
    parent = scene.group(item["node"], translation=position, rotation=_rotation(yaw), scale=item["scale"])
    for part in item["parts"]:
        scene.model(part["path"], part["name"], parent=parent, translation=part["position"],
                    rotation=_rotation(part["yaw"]), **({"scale": part["scale"]} if "scale" in part else {}))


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


def resolved_house_entry(family, selection):
    if selection not in HOUSE_ENTRIES:
        raise ValueError(f"Unknown house entry {selection}")
    if selection == "family":
        return "recessed" if family == "gabled" else "flush"
    return selection


def house_requests(form, seed, size, roof="family", attachment="none", entry="flush", floor="earth", *,
                   longhouse_length=DEFAULT_LONGHOUSE_LENGTH):
    if roof not in {"family", "shingle", "slate"}:
        raise ValueError(f"Unknown house roof {roof}")
    if attachment not in HOUSE_ATTACHMENTS:
        raise ValueError(f"Unknown house attachment {attachment}")
    if floor not in HOUSE_FLOORS:
        raise ValueError(f"Unknown house floor {floor}")
    if attachment == "side-workroom" and floor != "planks":
        raise ValueError("Choose timber planks for the enclosed side workroom")
    length = longhouse_metres(longhouse_length)
    requests = []
    for i, family in enumerate(select_house_forms(form, seed, size), 1):
        settings = {
            "cottage": {"length": 6, "span": 6, "roofline": "eaves-front", "elevations.left": {"windows": 0}, "chimney": "left"},
            "longhouse": {"length": length, "span": 7, "roofline": "eaves-front"},
            "gabled": {"length": 8, "span": 6, "roofline": "gable-front", "chimney": "back"},
        }[family].copy()
        settings["roof"] = ("slate" if family == "gabled" else "shingle") if roof == "family" else roof
        settings["doorway"] = "leaf"
        if attachment != "none":
            settings["attachment"] = attachment
        if resolved_house_entry(family, entry) == "recessed":
            settings["entryProfile"] = "recessed"
        if floor == "planks":
            settings["flooring"] = floor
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


def outpost_descriptor(public):
    root = Path(public) / KIT
    manifest = json.loads((root / "manifest.json").read_text())
    descriptor, = [attachment for asset in manifest["assets"] for attachment in asset["attachments"]
                   if attachment["name"] == "outpost-descriptor"]
    payload = (root / "attachments" / (descriptor["sha256"] + ".json")).read_bytes()
    if sha256(payload).hexdigest() != descriptor["sha256"]:
        raise ValueError("Outpost descriptor hash mismatch")
    return json.loads(payload)


def door_open_angle(public):
    data = outpost_descriptor(public)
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
        prefix = ATTACHMENT_PREFIX.get(item.get("attachment"), "")
        parts.append({"name": f"{prefix}{key}-{index + 1}", "path": f"{KIT}/scenes/{item['key']}/{variant}.gltf",
                      "position": item["translation"], "yaw": yaw,
                      **({"scale": item["scale"]} if "scale" in item else {})})
    for index, footing in enumerate(plan["foundations"]):
        x, y, z = footing["translation"]
        key = footing["module"] + "-050"
        prefix = ATTACHMENT_PREFIX.get(footing.get("attachment"), "")
        parts.append({"name": f"{prefix}footing-{index + 1}", "path": f"{KIT}/scenes/outpost.kit.{key}/default.gltf",
                      "position": [x, y, z], "yaw": footing["yawDegrees"] * pi / 180,
                      **({"scale": footing["scale"]} if "scale" in footing else {})})
        if not prefix and footing["module"] != "foundation-chimney":
            walls.append([x, z])
    if floor := plan.get("floor"):
        for index, tile in enumerate(floor["tiles"], 1):
            parts.append({"name": f"floor-{index}", "path": FLOOR_TILE, "position": tile["translation"],
                          "yaw": 0.0, "scale": tile["scale"]})
    step, = plan["steps"]
    door = step["translation"]
    # Front doors face +Z in the canonical house frame.
    return parts, (door[0], door[2] if "entry" in plan else door[2] + 0.22), np.asarray(walls)


def measure_part(public, source, cache):
    if source not in cache:
        import trimesh
        from trimesh.resolvers import ZipResolver

        path = Path(public) / source
        doc = json.loads(path.read_text())
        resources = {entry["uri"]: (path.parent / entry["uri"]).read_bytes() for entry in doc["buffers"]}
        mesh = trimesh.load_scene(path, resolver=ZipResolver(resources), skip_materials=True,
                                  process=False).to_mesh()
        cache[source] = (shapely.MultiPoint(mesh.vertices[:, [0, 2]]).convex_hull, mesh.bounds[0, 1])
    return cache[source]


def primary_door(parts):
    leaf, = [part for part in parts if "/outpost.kit.door/" in part["path"]
             and not part["name"].startswith(tuple(ATTACHMENT_PREFIX.values()))]
    return leaf


def house_entrance_hinge(scene, name, parts):
    frame, = [part for part in parts if "/outpost.kit.wall-door/" in part["path"]
              and not part["name"].startswith(tuple(ATTACHMENT_PREFIX.values()))]
    hinge, = scene.anchors(name, "door.hinge", child=f"{name} / {frame['name']}")
    return hinge


def furnish_cottage(public, parts, floor, seed, cache, *, keep_clear=None, workroom=None, house_hearth=False):
    """Fit the reviewed cottage assets to the actual floor and structural openings."""
    from r077_furnish import fit_cottage_furniture, gable_hearth

    sources = {kind: settlement_prop_model(kind, "rebuilt") for kind in COTTAGE_FURNITURE}
    measured = {kind: measure_part(public, path, cache) for kind, path in sources.items()}
    leaf = primary_door(parts)
    leaf_outline, _ = measure_part(public, leaf["path"], cache)
    leaf_radius = np.linalg.norm(np.asarray(leaf_outline.exterior.coords), axis=1).max()
    hinge = np.asarray(leaf["position"])[[0, 2]]
    sweep = shapely.Point(hinge).buffer(leaf_radius + 0.02, quad_segs=16)
    open_leaf = affinity.translate(affinity.rotate(leaf_outline, -degrees(leaf["yaw"]), origin=(0, 0)), *hinge)
    windows = [np.asarray(part["position"])[[0, 2]] for part in parts if "/outpost.kit.wall-window/" in part["path"]]
    threshold = np.asarray(floor["threshold"])[[0, 2]]
    room = shapely.Polygon(floor["outline"])
    if workroom is not None:
        room = room.difference(workroom)
        windows = [window for window in windows if not workroom.covers(shapely.Point(window))]
    hearth = None
    footprints = {kind: hull for kind, (hull, _) in measured.items()}
    if house_hearth:
        chimney, = [part for part in parts if "/outpost.kit.chimney/" in part["path"]]
        sources["hearth"] = settlement_prop_model("hearth", "rebuilt")
        measured["hearth"] = measure_part(public, sources["hearth"], cache)
        hearth = gable_hearth(chimney, floor["wallInset"], measured["hearth"][0])
    furniture = fit_cottage_furniture(room, threshold, sweep, windows, footprints, seed,
                                      open_leaf=open_leaf, keep_clear=keep_clear, hearth=hearth)
    return [*parts, *_furniture_parts(furniture, floor, sources, measured)]


def furnish_workroom(public, parts, floor, room, passage, seed, cache):
    """Fit the Greyhaven loom and wheel to their own planks and window."""
    from r077_furnish import fit_workroom_furniture

    sources = {kind: settlement_prop_model(kind, "rebuilt") for kind in WORKROOM_FURNITURE}
    measured = {kind: measure_part(public, path, cache) for kind, path in sources.items()}
    windows = [np.asarray(part["position"])[[0, 2]] for part in parts
               if part["name"].startswith(f"{WORKROOM_PREFIX}wall-window-")]
    boards = shapely.Polygon(floor["outline"]).intersection(room)
    furniture = fit_workroom_furniture(boards, passage, windows,
                                       {kind: hull for kind, (hull, _) in measured.items()}, seed)
    return [*parts, *_furniture_parts(furniture, floor, sources, measured)]


def _furniture_parts(placements, floor, sources, measured):
    for row in placements:
        kind = row["asset"]
        x, z = row["position"]
        yield {"name": f"furniture-{kind}", "path": sources[kind],
               "position": [x, float(floor["top"] - measured[kind][1]), z],
               "yaw": row["yaw"], "access": row["access"]}


def measure_parts(public, parts, scale, cache, attachment):
    """Measure the main house and its attachment separately in the fitted frame."""
    prefix = ATTACHMENT_PREFIX.get(attachment)
    body, extension, roofs, footings, eaves = [], [], [], [], []
    for part in parts:
        hull, bottom = measure_part(public, part["path"], cache)
        x, y, z = part["position"]
        part_scale = np.asarray(part.get("scale", [1, 1, 1]))
        local = np.asarray(hull.exterior.coords) * part_scale[[0, 2]]
        points = _world(x, z, part["yaw"], local) * np.asarray(scale)[[0, 2]]
        if attachment == "side-workroom" and (part["path"] == FLOOR_TILE or part["name"].startswith("furniture-")):
            continue
        if prefix and part["name"].startswith(prefix):
            extension.extend(points)
            low = float((bottom * part_scale[1] + y) * scale[1])
            if part["name"].startswith(f"{prefix}footing-"):
                footings.extend((px, pz, low) for px, pz in points[:-1])
            if part["name"].startswith(f"{prefix}roof"):
                roofs.extend(points)
                eaves.append(low)
        else:
            body.extend(points)
    base = shapely.MultiPoint(body).convex_hull
    if not prefix:
        return base, base, (), (), None
    outline = base.union(shapely.MultiPoint(extension).convex_hull)
    if outline.geom_type != "Polygon" or outline.convex_hull.area - outline.area < 0.1 or not footings or not eaves:
        raise ValueError(f"Outpost {attachment} lacks a joined, offset footprint or supported roof")
    cover = shapely.MultiPoint(roofs).convex_hull
    return base, outline, footings, np.asarray(cover.exterior.coords), min(eaves)
