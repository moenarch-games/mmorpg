"""Check the hamlet against exported world-space geometry and the haul network."""

from collections import Counter, defaultdict
from math import dist

import numpy as np
import shapely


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


def check_hamlet(scene, report, district, terrain, tracks, vertical_hits):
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
        hull = mesh_hull(name)
        if not region.covers(hull) or len(water.query(hull, predicate="intersects")):
            raise ValueError(f"{name} leaves dry ground")
        if not haul.disjoint(hull) or any(hull.intersects(other) for other in buildings):
            raise ValueError(f"{name} overlaps a building or the haul corridor")
        if "kind" not in item and walking_band.intersects(hull):
            raise ValueError(f"{name} blocks an access path")
        if "kind" in item:
            buildings.append(hull)
            root = scene.doc["nodes"][scene.nodes[name]]
            if dist(root.get("translation", [0, 0, 0]), item["position"]) > 0.025:
                raise ValueError(f"{name} disagrees with its saved position")
            if item["kind"] in {"house", "hut"}:
                hinges = scene.anchors(name, "door.hinge")
                if len(hinges) != 1 or dist(hinges[0], item["approach"]) > 2.0:
                    raise ValueError(f"{name} path misses the authored doorway")
    return (f"Checked {len(structures)} roadside structures and {len(hamlet['fences'])} fence sections. "
            f"Connected approaches reach a {grade:.2f}% maximum grade.")
