"""Measure the optional woodland shrubs from the composed GLB."""

from collections import Counter

import numpy as np
import shapely


def check_shrubs(scene, report, district, terrain, tracks):
    summary = report["scene"]
    names = [name for name in scene.nodes if name.startswith("Shrub margin ")]
    if not names and not summary.get("shrubInstances"):
        return
    counts = Counter()
    outer, *holes = [np.asarray(ring) / 100 for ring in terrain["ringsCm"]]
    region = shapely.Polygon(outer, holes)
    hamlet = summary.get("hamlet", {})
    paths = [*tracks, *district["town"]["streets"], district["cave"]["path"],
             district["cave"]["summitPath"], *hamlet.get("paths", [])]
    blockers = [shapely.LineString([(x, z) for x, _, z in path]).buffer(1.0) for path in paths if len(path) >= 2]
    for name in [*["Town " + lot["id"] for lot in district["town"]["buildings"]],
                 *[item["node"] for item in hamlet.get("structures", [])],
                 *[fence["node"] for fence in hamlet.get("fences", [])]]:
        blockers.append(shapely.MultiPoint(scene.triangles(name)[:, :, [0, 2]].reshape(-1, 2)).convex_hull)
    obstacles = shapely.STRtree([*blockers, *shapely.polygons(scene.triangles("Atlas water")[:, :, [0, 2]])])
    for name in names:
        key = name.split(" / ")[0].removeprefix("Shrub margin ")
        source = scene.doc["nodes"][scene.nodes[name]].get("extras", {}).get("publishedScene", "")
        if source.split("/")[-2:] != [key, "lod1.gltf"]:
            raise ValueError(f"{name} has a different published asset")
        # Each of these three bush models has one mesh leaf and two materials.
        leaves = [(node, world) for node, world in scene._named_branch(name) if "mesh" in node]
        if len(leaves) != 1:
            raise ValueError(f"Unexpected released shrub hierarchy in {name}")
        node, world = leaves[0]
        vertices = np.concatenate([scene._values(p["attributes"]["POSITION"], 3)
                                   for p in scene.doc["meshes"][node["mesh"]]["primitives"]])
        for placement in scene._instances(node):
            matrix = world @ placement
            xyz = vertices @ matrix[:3, :3].T + matrix[:3, 3]
            bounds = shapely.MultiPoint(xyz[:, [0, 2]]).convex_hull
            if not region.covers(bounds) or len(obstacles.query(bounds, predicate="intersects")):
                raise ValueError(f"{name} intersects a protected surface")
            counts[key] += 1
    if (dict(counts) != summary.get("shrubsByType", {}) or counts.total() != summary.get("shrubInstances", 0)
            or counts.total() > report.get("parameters", {}).get("shrubBudget", 0)):
        raise ValueError("Rendered woodland shrubs disagree with the budget or placement counts")
    return f"Checked the actual model footprints of {counts.total()} woodland shrubs."
