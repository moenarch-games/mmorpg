"""Check the hamlet against exported world-space geometry and the haul network."""

from collections import Counter, defaultdict
from math import cos, dist, sin

import numpy as np
import shapely

from check_r077_floors import FloorTerrain, check_house_floor
from check_r077_foundations import check_house_foundations, same_footing_family
from check_r077_furnish import COTTAGE_SCENES, check_house_furniture, check_room_access, check_workroom_furniture
from r077_house import (ATTACHMENT_PREFIX, DEFAULT_HOUSE_SEED, FLOOR_TILE, HOUSE_ATTACHMENTS, HOUSE_FOUNDATIONS,
                        PORCH_PREFIX, WORKROOM_PREFIX, door_open_angle, house_entrance_hinge, house_parts, house_requests,
                        plan_houses, primary_door, resolved_house_entry, select_house_forms)
from r077_parameters import DEFAULT_LONGHOUSE_LENGTH, longhouse_metres
from r077_settlement_props import WORKROOM_FURNITURE, WORKROOM_USES, settlement_prop_model

WORKROOM_SCENES = {settlement_prop_model(kind, "rebuilt") for kind in WORKROOM_FURNITURE}
HEARTH_SCENE = settlement_prop_model("hearth", "rebuilt")


def check_access(hamlet, tracks):
    def key(point):
        return tuple(round(v, 4) for v in point)

    entry = key(hamlet["connection"])
    if not any(dist(entry, point) < 0.25 for line in tracks for point in line):
        raise ValueError("Hamlet access misses the haul network")
    graph = defaultdict(set)
    max_grade = 0.0
    for line in hamlet["paths"]:
        if len(line) < 2:
            raise ValueError("Empty hamlet path")
        for a, b in zip(map(key, line), map(key, line[1:])):
            run = np.hypot(b[0] - a[0], b[2] - a[2])
            if run <= 0:
                raise ValueError("Hamlet path has a zero-length segment")
            max_grade = max(max_grade, 100 * abs(b[1] - a[1]) / run)
            graph[a].add(b)
            graph[b].add(a)
    reached = {entry}
    queue = [entry]
    while queue:
        for neighbour in graph[queue.pop()] - reached:
            reached.add(neighbour)
            queue.append(neighbour)
    if set(graph) != reached or any(key(s["approach"]) not in reached for s in hamlet["structures"]):
        raise ValueError("A hamlet approach is disconnected")
    for structure in hamlet["structures"]:
        walk = list(map(key, structure["walkFromRoad"]))
        if (len(walk) < 2 or walk[0] != entry or walk[-1] != key(structure["approach"])
                or any(b not in graph[a] for a, b in zip(walk, walk[1:]))):
            raise ValueError("A hamlet walking tour leaves the access network")
    if max_grade > 22.05 or abs(max_grade - hamlet["maxGradePercent"]) > 0.1:
        raise ValueError("Hamlet access grade is inconsistent with the exported route")
    return max_grade


def _local(points, position, yaw):
    x, y, z = np.moveaxis(np.asarray(points) - position, -1, 0)
    return np.stack((cos(yaw) * x - sin(yaw) * z, y, sin(yaw) * x + cos(yaw) * z), axis=-1)


def check_house_geometry(item, triangles, hinge, local_walls, vertical_hits):
    name, position, yaw = item["node"], item["position"], item["yaw"]
    local = _local(triangles, position, yaw)
    door = _local(item["approach"], position, yaw)
    anchor = _local(hinge, position, yaw)
    lateral, height, front = door - anchor
    front_band = (0.07, 0.18) if item.get("houseEntry") == "recessed" else (0.27, 0.42)
    if not (0.50 < lateral < 0.66 and front_band[0] < front < front_band[1] and abs(height) < 0.20):
        raise ValueError(f"{name} path misses the generated doorway")

    # Cast horizontal rays across the frame and the inward swing, where a closed
    # leaf or a misplaced timber would intersect the walking body band.
    passage = vertical_hits(local[..., [0, 2, 1]])
    for offset in (-0.35, 0, 0.35):
        for clearance in (0.38, 0.75, 1.15, 1.55, 1.8):
            crossings = passage.at([door[0] + offset, 0, door[1] + clearance])
            if np.any((crossings > anchor[2] - 0.8) & (crossings < door[2] + 1.0)):
                raise ValueError(f"{name} blocks the generated doorway")

    # Every wall bay and the room behind it must lie under an actual roof.
    lo, hi = local_walls.min(axis=0), local_walls.max(axis=0)
    rooms = np.meshgrid(*(np.linspace(a + 0.12, b - 0.12, int(np.ceil((b - a) * 2)) + 1)
                           for a, b in zip(lo, hi)))
    roof = vertical_hits(local)
    for x, z in np.asarray(rooms).reshape(2, -1).T:
        if not np.any(roof.at([x, 0, z]) > 3.55):
            raise ValueError(f"{name} roof leaves a gap over its walls or room")


def check_recessed_entry(item, triangles, hinge, local_walls, walking_surface, vertical_hits):
    """Measure the last metre of covered approach against the actual exported meshes."""
    name, position, yaw = item["node"], item["position"], item["yaw"]
    entry = item["entry"]
    mouth, threshold = _local([entry["mouth"], entry["threshold"]], position, yaw)
    anchor = _local(hinge, position, yaw)
    if (abs(mouth[2] - threshold[2] - 1.0) > 0.025 or abs(entry["depth"] - 1.0) > 0.025
            or abs(mouth[0] - threshold[0]) > 0.015
            or not np.allclose(threshold - anchor, [.58, -.01, .12], atol=0.035, rtol=0)):
        raise ValueError(f"{name} recess receipt misses the actual one-metre inset threshold")

    walk = np.asarray(item["walkFromRoad"])
    starts = np.flatnonzero(np.linalg.norm(walk - entry["mouth"], axis=1) < 0.015)
    if len(starts) != 1:
        raise ValueError(f"{name} approach does not enter the recess at its mouth")
    final_walk = walk[starts[0]:]
    local_walk = _local(final_walk, position, yaw)
    if (len(final_walk) < 5 or not np.allclose(local_walk[:, 0], threshold[0], atol=0.015, rtol=0)
            or np.any((np.diff(local_walk[:, 2]) >= 0) | (np.diff(local_walk[:, 2]) < -0.22))
            or abs(local_walk[-1, 2] - threshold[2]) > 0.015 or abs(local_walk[-1, 1] - threshold[1]) > 0.16):
        raise ValueError(f"{name} walking route stops before the inset threshold")

    pad = shapely.Polygon(entry["footprint"])
    enclosed = shapely.Polygon(item["enclosedFootprint"])
    if (not pad.is_valid or not enclosed.is_valid or abs(pad.area - 2.0) > 0.06
            or enclosed.intersection(pad).area > 0.02 or enclosed.distance(pad) > 0.025
            or not pad.buffer(0.01).covers(shapely.LineString(final_walk[:, [0, 2]]))):
        raise ValueError(f"{name} enclosed outline does not leave the entry recess open")

    bounds = shapely.MultiPoint(local_walls).bounds
    opening = shapely.box(threshold[0] - 1, threshold[2], threshold[0] + 1, mouth[2])
    expected_enclosure = shapely.box(*bounds).difference(opening)
    if workroom := item.get("workroom"):
        expected_enclosure = expected_enclosure.union(_local_outline(item, workroom["footprint"]))
    if _local_outline(item, item["enclosedFootprint"]).hausdorff_distance(expected_enclosure) > 0.025:
        raise ValueError(f"{name} enclosure disagrees with the verified wall modules")

    model = _local(triangles, position, yaw)
    vertical = vertical_hits(model)
    sideways = vertical_hits(model[..., [2, 0, 1]])
    forward = vertical_hits(model[..., [0, 2, 1]])
    lateral_world = np.array([cos(yaw), 0, -sin(yaw)])
    outward_world = np.array([sin(yaw), 0, cos(yaw)])
    for i, (world, local) in enumerate(zip(final_walk, local_walk)):
        # Probe one centimetre inside the terminal path cap so float32
        # clipping at a triangle edge cannot masquerade as an unsupported sill.
        station = world + outward_world * 0.01 if i == len(final_walk) - 1 else world
        for lateral in (-0.34, 0, 0.34):
            floor = walking_surface.at(station + lateral_world * lateral)
            if not np.any(abs(floor - world[1]) <= 0.14):
                raise ValueError(f"{name} recess approach lacks a supported walking surface")
            clearance = vertical.at(local + [lateral, 0, 0]) - local[1]
            if not np.any(clearance >= 1.95):
                raise ValueError(f"{name} recess approach lacks a roof")
            if np.any((0.16 < clearance) & (clearance < 1.95)):
                raise ValueError(f"{name} recess approach lacks body clearance")

    for depth in (0.2, 0.5, 0.8):
        z = mouth[2] - depth
        y = np.interp(z, local_walk[::-1, 2], local_walk[::-1, 1]) + 0.8
        edges = sideways.at([z, 0, y]) - threshold[0]
        if not (np.any((-1.15 < edges) & (edges < -0.60)) and np.any((0.60 < edges) & (edges < 1.15))):
            raise ValueError(f"{name} recess lacks two enclosing side walls")
        # A vertical obstruction may have no useful upward-facing triangle.
        for lateral in (-0.34, 0, 0.34):
            for height in (0.3, 0.8, 1.3, 1.8):
                crossings = forward.at([threshold[0] + lateral, 0, y - 0.8 + height])
                if np.any((crossings > threshold[2] + 0.035) & (crossings < mouth[2] + 0.02)):
                    raise ValueError(f"{name} recess is blocked along the walking route")


def _local_outline(item, outline):
    x, z = np.asarray(outline).T
    pos = item["position"]
    local = _local(np.c_[x, np.full(len(x), pos[1]), z], pos, item["yaw"])
    return shapely.set_precision(shapely.Polygon(local[:, [0, 2]]), 1e-8)


def _check_house_parts(scene, root, item, expected):
    label = item["node"]
    model_names = {f"{label} / {part['name']}": part for part in expected}
    children = [scene.doc["nodes"][i] for i in root.get("children", [])]
    if len(children) != len(model_names) or {node.get("name") for node in children} != set(model_names):
        raise ValueError(f"{label} has missing or extra building modules")
    for child in children:
        part = model_names[child["name"]]
        yaw = part["yaw"]
        if (child.get("extras", {}).get("publishedScene") != part["path"]
                or not np.allclose(child.get("translation", [0, 0, 0]), part["position"], atol=1e-5)
                or not np.allclose(child.get("rotation", [0, 0, 0, 1]), [0, sin(yaw / 2), 0, cos(yaw / 2)], atol=1e-5)
                or not np.allclose(child.get("scale", [1, 1, 1]), part.get("scale", [1, 1, 1]), atol=1e-5, rtol=0)
                or "matrix" in child):
            raise ValueError(f"{label} has a misplaced building module: {part['name']}")


def _projection(triangles):
    return shapely.MultiPoint(triangles[:, :, [0, 2]].reshape(-1, 2)).convex_hull


def _check_porch_contacts(name, roof, supports, footings, vertical_hits):
    roof_hits = vertical_hits(roof)
    available = [(_projection(footing), footing[:, :, 1].max()) for footing in footings]
    for support in supports:
        points = np.unique(support.reshape(-1, 3), axis=0)
        base_y, peak_y = points[:, 1].min(), points[:, 1].max()
        base = shapely.MultiPoint(points[points[:, 1] < base_y + 0.02][:, [0, 2]]).convex_hull
        matches = [i for i, (footing, height) in enumerate(available)
                   if abs(base_y - height) < 0.025 and base.area > 0
                   and footing.intersection(base).area >= base.area * 0.8]
        if len(matches) != 1:
            raise ValueError(f"{name} porch support is not seated on its footing")
        available.pop(matches[0])
        peak = points[points[:, 1] > peak_y - 0.025]
        # Check the sloped soffit directly at the post. A global eave height
        # would miss a post shifted inward under a higher part of the roof.
        if not any(np.any(np.abs(roof_hits.at(point) - point[1]) <= 0.04)
                   for point in np.vstack((peak, peak.mean(axis=0)))):
            raise ValueError(f"{name} porch support does not meet the roof")


def _porch_hull(scene, item, ground, walking_band, vertical_hits):
    name = item["node"]
    body, porch, roofs, supports, footings = [], [], [], [], []
    for part in item["parts"]:
        label = part["name"]
        geometry = np.concatenate(list(scene.triangle_parts(name, child=f"{name} / {label}")))
        if not label.startswith(PORCH_PREFIX):
            body.append(geometry)
            continue
        porch.append(geometry)
        if label.startswith(f"{PORCH_PREFIX}roof"):
            roofs.append(geometry)
        if label.startswith(f"{PORCH_PREFIX}footing-"):
            footings.append(geometry)
        if label.startswith(f"{PORCH_PREFIX}corner"):
            supports.append(geometry)
    if len(footings) != 2 or len(supports) != 2 or not roofs:
        raise ValueError(f"{name} porch has no verified roof and pair of supports")
    projection = _projection(np.concatenate(porch))
    hull = _projection(np.concatenate(body)).union(projection)
    if hull.geom_type != "Polygon" or hull.convex_hull.area - hull.area < 0.1:
        raise ValueError(f"{name} porch is missing a joined, offset footprint")
    roof = np.concatenate(roofs)
    cover = _projection(roof)
    if "porchFootprint" not in item or cover.hausdorff_distance(shapely.Polygon(item["porchFootprint"])) > 0.025:
        raise ValueError(f"{name} baked porch disagrees with its fitted footprint")
    if walking_band.intersects(projection):
        raise ValueError(f"{name} porch blocks a hamlet approach")
    underside = roof[:, :, 1].min()
    for x, z in [*cover.exterior.coords, cover.centroid.coords[0]]:
        hits = ground.at([x, 0, z])
        if not len(hits) or max(hits) > underside - 1.98:
            raise ValueError(f"{name} porch roof has insufficient ground clearance")
    for footing in footings:
        foot = _projection(footing)
        bottom = footing[:, :, 1].min()
        for x, z in [*foot.exterior.coords, foot.centroid.coords[0]]:
            hits = ground.at([x, 0, z])
            if not len(hits) or max(hits) < bottom - 0.03:
                raise ValueError(f"{name} porch footing is suspended above ground")
    _check_porch_contacts(name, roof, supports, footings, vertical_hits)
    return hull


def _body_projection(triangles, floor_height):
    """Project mesh slices through the standing body band, including vertical faces."""
    low, high = floor_height + 0.025, floor_height + 1.95
    height = triangles[:, :, 1]
    near = (height.max(axis=1) > low) & (height.min(axis=1) < high)
    vertices, height = triangles[near], height[near]
    xz = vertices[:, :, [0, 2]]
    inside = np.where(((height >= low) & (height <= high))[..., None], xz, np.nan)
    next_height = np.roll(height, -1, axis=1)
    next_xz = np.roll(xz, -1, axis=1)
    crossings = [inside]
    for plane in (low, high):
        crosses = (height < plane) != (next_height < plane)
        fraction = (plane - height) / np.where(crosses, next_height - height, 1)
        crossings.append(np.where(crosses[..., None], xz + fraction[..., None] * (next_xz - xz), np.nan))
    points = shapely.multipoints(shapely.points(np.concatenate(crossings, axis=1), handle_nan="skip"))
    return shapely.union_all(shapely.convex_hull(points))


def _workroom_geometry(scene, item):
    name = item["node"]
    body, extension, roofs, walls, footings = [], [], [], [], []
    portals = 0
    for part in item["parts"]:
        label = part["name"]
        if part["path"] == FLOOR_TILE or label.startswith("furniture-"):
            continue
        geometry = np.concatenate(list(scene.triangle_parts(name, child=f"{name} / {label}")))
        if not label.startswith(WORKROOM_PREFIX):
            body.append(geometry)
            continue
        extension.append(geometry)
        if label.startswith(f"{WORKROOM_PREFIX}roof"):
            roofs.append(geometry)
        if label.startswith(f"{WORKROOM_PREFIX}footing-"):
            footings.append(geometry)
        if label.startswith((f"{WORKROOM_PREFIX}wall-", f"{WORKROOM_PREFIX}corner-")):
            walls.append(geometry)
        if label.startswith(f"{WORKROOM_PREFIX}wall-door-"):
            portals += 1
    if not roofs or not walls or not footings or portals != 1:
        raise ValueError(f"{name} lacks workroom walls, roof, footings or its internal portal")
    projection = _projection(np.concatenate(extension))
    hull = _projection(np.concatenate(body)).union(projection)
    if hull.geom_type != "Polygon" or hull.convex_hull.area - hull.area < 0.1:
        raise ValueError(f"{name} workroom lacks a joined, offset footprint")
    return hull, np.concatenate(roofs), np.concatenate(walls), footings


def check_workroom_access(item, triangles, board_surface, targets=()):
    """Reach the side room across real planks with standing body clearance."""
    name = item["node"]
    floor = item["floor"]
    centre = shapely.Polygon(item["workroom"]["footprint"]).centroid
    yaw = item["yaw"]
    threshold = np.asarray(floor["threshold"])[[0, 2]]
    try:
        obstacles = _body_projection(triangles, floor["elevation"])
        check_room_access(board_surface, threshold, (-sin(yaw), -cos(yaw)), [obstacles], targets, centre=centre)
    except ValueError as error:
        raise ValueError(f"{name} cannot reach the workroom from the front door: {error}") from error


def _check_workroom_enclosure(item, local_walls, roof, walls, footings, ground, vertical_hits):
    name = item["node"]
    room = item["workroom"]
    position, yaw = item["position"], item["yaw"]
    footprint = _local_outline(item, room["footprint"])
    left, rear, right, front = footprint.bounds
    body = shapely.box(*shapely.MultiPoint(local_walls).bounds)
    passage = _local(room["passage"], position, yaw)
    side = room["side"]
    joint = left if side == "right" else right
    outer = right if side == "right" else left
    if (side not in {"left", "right"} or not footprint.is_valid
            or not np.allclose([right - left, front - rear], [3, 4], atol=0.025)
            or abs(joint - body.bounds[2 if side == "right" else 0]) > 0.025
            or abs(passage[0] - joint) > 0.025 or abs(passage[1]) > 0.025
            or not rear + 0.6 < passage[2] < front - 0.6):
        raise ValueError(f"{name} workroom receipt misses the shared side wall")
    if item.get("houseEntry") != "recessed":
        enclosed = _local_outline(item, item["enclosedFootprint"])
        if enclosed.hausdorff_distance(body.union(footprint)) > 0.025:
            raise ValueError(f"{name} enclosed outline misses its side workroom")
    roof_local = _local(roof, position, yaw)
    roof_hits = vertical_hits(roof_local)
    roof_top = roof_local[:, :, 1].max()
    # The ridge receipt describes the nominal roof before the thickness of the shingles.
    if not -0.02 <= roof_top - (room["ridgeElevation"] - position[1]) <= 0.28:
        raise ValueError(f"{name} workroom roof misses its ridge")
    eave = room["eaveElevation"] - position[1]
    if not 1.95 < eave < room["ridgeElevation"] - position[1] or not all(
        np.any(abs(roof_hits.at([(left + right) / 2, 0, z]) - eave) < 0.045) for z in (rear, front)
    ):
        raise ValueError(f"{name} workroom roof misses its eaves")
    for x in np.linspace(left + 0.18, right - 0.18, 8):
        for z in np.linspace(rear + 0.18, front - 0.18, 10):
            if not np.any(roof_hits.at([x, 0, z]) >= 1.97):
                raise ValueError(f"{name} workroom roof leaves an uncovered interior")
    wall_local = _local(walls, position, yaw)
    sideways = vertical_hits(wall_local[..., [2, 0, 1]])
    forward = vertical_hits(wall_local[..., [0, 2, 1]])
    # Low rays cross the actual sill/wall band below the workroom's window.
    for z in np.linspace(rear + 0.2, front - 0.2, 12):
        if not np.any(abs(sideways.at([z, 0, 0.35]) - outer) < 0.35):
            raise ValueError(f"{name} workroom has an open outer side")
    for x in np.linspace(left + 0.16, right - 0.16, 10):
        edges = forward.at([x, 0, 0.35])
        if not all(np.any(abs(edges - z) < 0.35) for z in (rear, front)):
            raise ValueError(f"{name} workroom has an open end wall")
    for footing in footings:
        foot = _projection(footing)
        bottom = footing[:, :, 1].min()
        for x, z in [*foot.exterior.coords, foot.centroid.coords[0]]:
            hits = ground.at([x, 0, z])
            if not len(hits) or max(hits) < bottom - 0.03:
                raise ValueError(f"{name} workroom footing is suspended above ground")


def check_hamlet(scene, report, district, terrain, tracks, vertical_hits, asset_tooling, public):
    hamlet = report["scene"].get("hamlet")
    parameters = report.get("parameters", {})
    requested = parameters.get("hamletSize", 0)
    if not requested:
        if hamlet or any(name.startswith("Hamlet ") for name in scene.nodes):
            raise ValueError("Hamlet geometry disagrees with the disabled settlement operator")
        return
    if not hamlet or hamlet["size"] != requested or bool(hamlet["fences"]) != parameters.get("fencedYards", True):
        raise ValueError("Missing hamlet or fenced yards")
    structures = hamlet["structures"]
    if Counter(s["kind"] for s in structures) != Counter(house=requested, tower=int(parameters.get("includeTower", True)),
                                                           hut=int(parameters.get("includeHut", True))):
        raise ValueError("Incorrect hamlet building mix")
    houses = [s for s in structures if s["kind"] == "house"]
    furnished = parameters.get("furnishHouses", False)
    if type(furnished) is not bool or any(
        sum(part["path"] in COTTAGE_SCENES.values() for part in house["parts"]) != (len(COTTAGE_SCENES) if furnished else 0)
        for house in houses
    ):
        raise ValueError("Hamlet furnishings disagree with the saved settlement plan")
    hearth = parameters.get("houseHearth", False)
    if type(hearth) is not bool or (hearth and not furnished) or any(
        sum(part["path"] == HEARTH_SCENE for part in house["parts"]) != int(hearth) for house in houses
    ):
        raise ValueError("Hamlet hearths disagree with the saved settlement plan")
    foundation = parameters.get("houseFoundation", "stock")
    stepped = foundation == "stepped"
    if foundation not in HOUSE_FOUNDATIONS or any(("foundations" in house) != stepped for house in houses):
        raise ValueError("Hamlet foundations disagree with the saved settlement plan")
    seed = parameters.get("houseSeed", DEFAULT_HOUSE_SEED)
    forms = select_house_forms(parameters.get("houseForm", "mixed"), seed, requested)
    if [house.get("houseForm") for house in houses] != forms:
        raise ValueError("Hamlet house forms disagree with the saved settlement plan")
    floor = parameters.get("houseFloor", "earth")
    for house in houses:
        selected = house.get("floor", {}).get("material", "earth")
        if selected != floor or bool([part for part in house["parts"] if part["path"] == FLOOR_TILE]) != (floor == "planks"):
            raise ValueError("Hamlet house floors disagree with the saved settlement plan")
    profile = parameters.get("houseEntry", "flush")
    if any(house.get("houseEntry", "flush") != resolved_house_entry(house["houseForm"], profile) for house in houses):
        raise ValueError("Hamlet house entries disagree with the saved settlement plan")
    # The saved module list and actual triangles are sufficient for offline review.
    attachment = parameters.get("houseAttachment", "none")
    if (attachment not in HOUSE_ATTACHMENTS or any(
        house.get("houseAttachment", "none") != attachment or ("workroom" in house) != (attachment == "side-workroom")
        for house in houses
    )):
        raise ValueError("Hamlet house attachments disagree with the saved settlement plan")
    workroom_use = parameters.get("workroomUse", "empty")
    if workroom_use not in WORKROOM_USES or (workroom_use == "weaving" and attachment != "side-workroom"):
        raise ValueError("Hamlet workroom use disagrees with the saved settlement plan")
    weave = workroom_use == "weaving"
    if any(house.get("workroom", {}).get("use", "empty") != workroom_use
           or sum(part["path"] in WORKROOM_SCENES for part in house["parts"]) != (len(WORKROOM_SCENES) if weave else 0)
           for house in houses):
        raise ValueError("Hamlet workroom stations disagree with the saved settlement plan")
    expected = {house["node"]: (house["parts"], None, np.asarray([
        [part["position"][0], part["position"][2]] for part in house["parts"]
        if "foundation" in part["path"] and "chimney" not in part["path"] and not part["name"].startswith(tuple(ATTACHMENT_PREFIX.values()))
    ])) for house in houses}
    length = parameters.get("longhouseLength", DEFAULT_LONGHOUSE_LENGTH)
    metres = longhouse_metres(length)
    for house in houses:
        if house["houseForm"] == "longhouse":
            wall_centres = expected[house["node"]][2]
            if len(wall_centres) == 0 or abs(np.ptp(wall_centres[:, 0]) - metres) > 1e-6:
                raise ValueError(f"{house['node']} foundation width disagrees with the {metres} m longhouse")
    if asset_tooling and "houseRoof" in parameters:
        plans = plan_houses(asset_tooling, house_requests(parameters.get("houseForm", "mixed"), seed, requested,
                                                           parameters["houseRoof"], attachment, profile, floor,
                                                           longhouse_length=length))
        for house, plan in zip(houses, plans):
            # Without the source kit, the geometry checks below independently prove the leaf is open.
            angle = door_open_angle(public) if public else 0
            planned, _, _ = house_parts(plan, angle)
            if not public:
                primary_door(planned)["yaw"] = primary_door(house["parts"])["yaw"]
            saved = [part for part in house["parts"]
                     if part["path"] not in COTTAGE_SCENES.values() and part["path"] not in WORKROOM_SCENES
                     and part["path"] != HEARTH_SCENE]
            if (len(planned) != len(saved) or any(
                actual["name"] != wanted["name"]
                or (actual["path"] != wanted["path"]
                    and not (stepped and same_footing_family(actual["path"], wanted["path"])))
                or not np.allclose(actual["position"], wanted["position"], atol=1e-5, rtol=0)
                or abs(actual["yaw"] - wanted["yaw"]) > 1e-5
                or not np.allclose(actual.get("scale", [1, 1, 1]), wanted.get("scale", [1, 1, 1]), atol=1e-5, rtol=0)
                for actual, wanted in zip(saved, planned)
            )):
                raise ValueError(f"{house['node']} disagrees with the canonical Outpost plan")
    if attachment == "side-workroom" and floor != "planks":
        raise ValueError("Enclosed side workrooms require plank floors")
    grade = check_access(hamlet, tracks)
    walking_surface = vertical_hits(scene.triangles(hamlet["trackNode"]))
    support = walking_surface.support_error(hamlet["paths"])
    if support > 0.15:
        raise ValueError("Hamlet paths lack baked walking surfaces")
    outer, *holes = [np.asarray(ring) / 100 for ring in terrain["ringsCm"]]
    region = shapely.Polygon(outer, holes)
    water = shapely.STRtree(shapely.polygons(scene.triangles("Atlas water")[:, :, [0, 2]]))
    haul = shapely.MultiLineString([[(x, z) for x, _, z in path] for path in tracks]).buffer(2.45)

    paths = shapely.MultiLineString([[(x, z) for x, _, z in line] for line in hamlet["paths"]])
    walking_band = paths.buffer(0.35)

    def mesh_hull(name):
        return _projection(scene.triangles(name))

    buildings = [mesh_hull("Town " + lot["id"]) for lot in district["town"]["buildings"]]
    objects = [*structures, *hamlet["fences"]]
    names = {item["node"] for item in objects}
    roots = {name for name in scene.nodes if name.startswith("Hamlet ")} - {hamlet["trackNode"]}
    if len(names) != len(objects) or roots != names:
        raise ValueError("Hamlet manifest disagrees with the exported object set")
    atlas_ground = scene.triangles("Atlas relief") if attachment != "none" or floor == "planks" or stepped else None
    ground = vertical_hits(atlas_ground) if attachment != "none" else None
    terrain_index = FloorTerrain(atlas_ground) if floor == "planks" or stepped else None
    foundation_count = 0
    furniture_count = 0
    workroom_stations = 0
    for item in objects:
        name = item["node"]
        triangles = scene.triangles(name)
        item_attachment = item.get("houseAttachment")
        if item_attachment == "side-porch":
            hull = _porch_hull(scene, item, ground, walking_band, vertical_hits)
        elif item_attachment == "side-workroom":
            hull, room_roof, room_walls, room_footings = _workroom_geometry(scene, item)
        else:
            hull = _projection(triangles)
        if not region.covers(hull) or len(water.query(hull, predicate="intersects")):
            raise ValueError(f"{name} leaves dry ground")
        if not haul.disjoint(hull) or any(hull.intersects(other) for other in buildings):
            raise ValueError(f"{name} overlaps a building or the haul corridor")
        if "kind" not in item and walking_band.intersects(hull):
            raise ValueError(f"{name} blocks an access path")
        if "kind" in item:
            if hull.hausdorff_distance(shapely.Polygon(item["footprint"])) > 0.025:
                raise ValueError(f"{name} baked footprint disagrees with the fitted geometry")
            buildings.append(hull)
            root = scene.doc["nodes"][scene.nodes[name]]
            if dist(root.get("translation", [0, 0, 0]), item["position"]) > 0.025:
                raise ValueError(f"{name} disagrees with its saved position")
            if item["kind"] == "hut":
                hinges = scene.anchors(name, "door.hinge")
                if len(hinges) != 1 or dist(hinges[0], item["approach"]) > 2.0:
                    raise ValueError(f"{name} path misses the authored doorway")
            if item["kind"] == "house":
                parts, _, walls = expected[name]
                _check_house_parts(scene, root, item, parts)
                hinge = house_entrance_hinge(scene, name, parts)
                check_house_geometry(item, triangles, hinge, walls, vertical_hits)
                if floor == "planks":
                    board_surface = check_house_floor(scene, item, hinge, walls, terrain_index, vertical_hits)
                if item_attachment == "side-workroom":
                    _check_workroom_enclosure(item, walls, room_roof, room_walls, room_footings, ground, vertical_hits)
                    targets = check_workroom_furniture(scene, item, board_surface) if weave else ()
                    check_workroom_access(item, triangles, board_surface, targets)
                    workroom_stations += len(targets)
                if stepped:
                    foundation_count += check_house_foundations(scene, item, terrain_index)
                if furnished:
                    furniture_count += check_house_furniture(scene, item, hinge, hearth=hearth)
                if item.get("houseEntry") == "recessed":
                    check_recessed_entry(item, triangles, hinge, walls, walking_surface, vertical_hits)
            for route in hamlet["paths"]:
                if route[-1] != item["approach"]:
                    walk = shapely.LineString([(x, z) for x, _, z in route]).buffer(0.35)
                    if walk.intersects(hull):
                        raise ValueError(f"{name} blocks another access path")
    recesses = sum(house.get("houseEntry") == "recessed" for house in houses)
    entries = f" Verified the covered metre to each of {recesses} inset thresholds." if recesses > 1 else (
        " Verified the covered metre to the inset threshold." if recesses else "")
    floors = f" Verified {len(houses)} plank floor meshes and their terrain openings." if floor == "planks" else ""
    workrooms = ""
    if attachment == "side-workroom":
        rooms = "one enclosed side workroom" if len(houses) == 1 else f"{len(houses)} enclosed side workrooms"
        workrooms = f" Verified access to {rooms}."
        if weave:
            workrooms += f" Verified floor contact and access for {workroom_stations} weaving stations."
    foundations = f" Verified terrain contact for {foundation_count} stepped stone footings." if stepped else ""
    furniture = f" Verified floor contact and reachable use points for {furniture_count} cottage furnishings." if furnished else ""
    return (f"Checked {len(structures)} roadside structures and {len(hamlet['fences'])} fence sections. "
            f"Connected approaches reach a {grade:.2f}% maximum grade." + entries + floors + workrooms + foundations + furniture)
