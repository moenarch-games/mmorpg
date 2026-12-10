"""Check the hamlet against exported world-space geometry and the haul network."""

from collections import Counter, defaultdict
from math import cos, dist, sin

import numpy as np
import shapely

from r077_house import DEFAULT_HOUSE_SEED, door_open_angle, house_parts, house_requests, plan_houses, select_house_forms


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
    if not (0.50 < lateral < 0.66 and 0.27 < front < 0.42 and abs(height) < 0.20):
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
                or not np.allclose(child.get("scale", [1, 1, 1]), [1, 1, 1])
                or "matrix" in child):
            raise ValueError(f"{label} has a misplaced building module: {part['name']}")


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
    seed = parameters.get("houseSeed", DEFAULT_HOUSE_SEED)
    forms = select_house_forms(parameters.get("houseForm", "mixed"), seed, requested)
    if [house.get("houseForm") for house in houses] != forms:
        raise ValueError("Hamlet house forms disagree with the saved settlement plan")
    # The saved module list and actual triangles are sufficient for offline review.
    expected = {house["node"]: (house["parts"], None, np.asarray([
        [part["position"][0], part["position"][2]] for part in house["parts"]
        if "foundation" in part["path"] and "chimney" not in part["path"]
    ])) for house in houses}
    if asset_tooling and "houseRoof" in parameters:
        plans = plan_houses(asset_tooling, house_requests(parameters.get("houseForm", "mixed"), seed, requested,
                                                           parameters["houseRoof"]))
        for house, plan in zip(houses, plans):
            # Without the source kit, the geometry checks below independently prove the leaf is open.
            angle = door_open_angle(public) if public else 0
            planned, _, _ = house_parts(plan, angle)
            if not public:
                saved_leaf, = [part for part in house["parts"] if "/outpost.kit.door/" in part["path"]]
                leaf, = [part for part in planned if "/outpost.kit.door/" in part["path"]]
                leaf["yaw"] = saved_leaf["yaw"]
            saved = house["parts"]
            if (len(planned) != len(saved) or any(
                actual["name"] != wanted["name"] or actual["path"] != wanted["path"]
                or not np.allclose(actual["position"], wanted["position"], atol=1e-5, rtol=0)
                or abs(actual["yaw"] - wanted["yaw"]) > 1e-5
                for actual, wanted in zip(saved, planned)
            )):
                raise ValueError(f"{house['node']} disagrees with the canonical Outpost plan")
    grade = check_access(hamlet, tracks)
    support = vertical_hits(scene.triangles(hamlet["trackNode"])).support_error(hamlet["paths"])
    if support > 0.15:
        raise ValueError("Hamlet paths lack baked walking surfaces")
    outer, *holes = [np.asarray(ring) / 100 for ring in terrain["ringsCm"]]
    region = shapely.Polygon(outer, holes)
    water = shapely.STRtree(shapely.polygons(scene.triangles("Atlas water")[:, :, [0, 2]]))
    haul = shapely.MultiLineString([[(x, z) for x, _, z in path] for path in tracks]).buffer(2.45)

    paths = shapely.MultiLineString([[(x, z) for x, _, z in line] for line in hamlet["paths"]])
    walking_band = paths.buffer(0.35)

    def mesh_hull(name):
        return shapely.MultiPoint(scene.triangles(name)[:, :, [0, 2]].reshape(-1, 2)).convex_hull

    buildings = [mesh_hull("Town " + lot["id"]) for lot in district["town"]["buildings"]]
    objects = [*structures, *hamlet["fences"]]
    names = {item["node"] for item in objects}
    roots = {name for name in scene.nodes if name.startswith("Hamlet ")} - {hamlet["trackNode"]}
    if len(names) != len(objects) or roots != names:
        raise ValueError("Hamlet manifest disagrees with the exported object set")
    for item in objects:
        name = item["node"]
        triangles = scene.triangles(name)
        hull = shapely.MultiPoint(triangles[:, :, [0, 2]].reshape(-1, 2)).convex_hull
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
            if item["kind"] in {"house", "hut"}:
                hinges = scene.anchors(name, "door.hinge")
                if len(hinges) != 1 or dist(hinges[0], item["approach"]) > 2.0:
                    raise ValueError(f"{name} path misses the authored doorway")
                if item["kind"] == "house":
                    parts, _, walls = expected[name]
                    _check_house_parts(scene, root, item, parts)
                    check_house_geometry(item, triangles, hinges[0], walls, vertical_hits)
            for route in hamlet["paths"]:
                if route[-1] != item["approach"]:
                    walk = shapely.LineString([(x, z) for x, _, z in route]).buffer(0.35)
                    if walk.intersects(hull):
                        raise ValueError(f"{name} blocks another access path")
    return (f"Checked {len(structures)} roadside structures and {len(hamlet['fences'])} fence sections. "
            f"Connected approaches reach a {grade:.2f}% maximum grade.")
