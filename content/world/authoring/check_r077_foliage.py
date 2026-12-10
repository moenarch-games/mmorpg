"""Measure regional ground cover from the finished glTF instance transforms."""

from collections import Counter

import numpy as np
import shapely


def foliage_clearances(scene, district, terrain, tracks, hamlet):
    outer, *holes = [np.asarray(ring) / 100 for ring in terrain["ringsCm"]]
    region = shapely.Polygon(outer, holes)
    paths = [*tracks, *district["town"]["streets"], district["cave"]["path"],
             district["cave"]["summitPath"], *hamlet.get("paths", [])]
    blockers = [shapely.LineString([(x, z) for x, _, z in path]).buffer(1.0) for path in paths if len(path) >= 2]
    for name in [*["Town " + lot["id"] for lot in district["town"]["buildings"]],
                 *[item["node"] for item in hamlet.get("structures", [])],
                 *[fence["node"] for fence in hamlet.get("fences", [])]]:
        blockers.append(shapely.MultiPoint(scene.triangles(name)[:, :, [0, 2]].reshape(-1, 2)).convex_hull)
    obstacles = shapely.STRtree([*blockers, *shapely.polygons(scene.triangles("Atlas water")[:, :, [0, 2]])])
    return region, obstacles


def groundcover_instances(scene, name):
    leaves = [(node, world) for node, world in scene._named_branch(name) if "mesh" in node]
    if len(leaves) != 1:
        raise ValueError(f"Unexpected released ground cover hierarchy in {name}")
    node, world = leaves[0]
    vertices = np.concatenate([scene._values(p["attributes"]["POSITION"], 3)
                               for p in scene.doc["meshes"][node["mesh"]]["primitives"]])
    for placement in scene._instances(node):
        matrix = world @ placement
        xyz = vertices @ matrix[:3, :3].T + matrix[:3, 3]
        yield matrix, shapely.MultiPoint(xyz[:, [0, 2]]).convex_hull


def check_meadow(scene, report, region, obstacles):
    settings = report.get("parameters", {})
    grass = settings.get("groundcover", {})
    mix = grass.get("grassMix", "habitat")
    scale = grass.get("grassPatchScale", 1.0)
    counts = Counter()
    for name in scene.nodes:
        if not name.startswith("Meadow verge / "):
            continue
        key = name.split(" / ")[1]
        source = scene.doc["nodes"][scene.nodes[name]].get("extras", {}).get("publishedScene", "")
        if source.split("/")[-2:] != [key, "lod1.gltf"]:
            raise ValueError(f"{name} has a different published asset")
        family = key.removeprefix("greyhaven-meadow.kit.")
        flower = family.startswith("flowers-")
        if flower and not grass.get("flowersEnabled", True):
            raise ValueError("Flower geometry remains in a grass-only workflow")
        if not flower and mix != "habitat" and family != "grass-" + ("clump" if mix == "clumps" else mix):
            raise ValueError(f"Meadow species {key} disagrees with {mix} mix")
        low, high = (0.8, 1.2) if flower else (0.65, 1.1)
        for matrix, hull in groundcover_instances(scene, name):
            lengths = np.linalg.norm(matrix[:3, :3], axis=0)
            if np.any(lengths < low * scale - 0.0001) or np.any(lengths > high * scale + 0.0001):
                raise ValueError(f"{name} scale disagrees with the grass workflow")
            if not region.covers(hull) or len(obstacles.query(hull, predicate="intersects")):
                raise ValueError(f"{name} intersects a protected surface")
            counts[key] += 1
    if (dict(counts) != report["scene"]["vergePatchesByAsset"] or counts.total() > settings.get("meadowBudget", 3200)
            or (grass.get("grassDensity") == 0 and counts)):
        raise ValueError("Rendered meadow geometry disagrees with its budget or placement counts")
    return f"Checked {counts.total()} meadow footprints, instance scales and source families."
