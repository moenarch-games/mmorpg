"""Verify the placed forest-floor patches against the exported terrain and models."""

from collections import Counter, defaultdict

import numpy as np
import shapely

from check_r077_foliage import groundcover_instances, terrain_heights
from r077_parameters import MAX_FOREST_FLOOR


KIT = "greyhaven-forest-floor.kit"
PIECES = frozenset(("fern", "fern-large", "bracken", "bluebells", "wood-anemone", "mushrooms", "leaf-litter"))


def check_forest_floor(scene, report, terrain, region, obstacles):
    summary = report["scene"]
    budget = report.get("parameters", {}).get("forestFloorBudget", 0)
    declared = summary.get("forestFloorPlacements", [])
    groups = defaultdict(list)
    for name in scene.nodes:
        extras = scene.doc["nodes"][scene.nodes[name]].get("extras", {})
        path = extras.get("publishedScene", "")
        if path.startswith(f"scenery/{KIT}/"):
            groups[path].append(name)
    if not budget and not declared and not groups:
        return None
    if type(budget) is not int or not 1 <= budget <= MAX_FOREST_FLOOR or len(declared) > budget:
        raise ValueError("Forest-floor placement exceeds its saved budget")

    field = summary.get("hayMeadow")
    meadow = shapely.Polygon(field["footprint"]) if field else None
    expected = defaultdict(list)
    counts = Counter()
    for item in declared:
        piece = item["piece"]
        path = item["path"]
        if piece not in PIECES or path not in {
            f"scenery/{KIT}/scenes/{KIT}.{piece}/{lod}.gltf" for lod in ("default", "lod1")
        }:
            raise ValueError("Forest-floor receipt claims an unsupported source")
        expected[path].append(item)
        counts[piece] += 1
    if groups.keys() != expected.keys() or dict(counts) != summary.get("forestFloorByType", {}) or len(declared) != summary.get("forestFloorInstances", 0):
        raise ValueError("Forest-floor counts or rendered sources disagree with the receipt")

    step = terrain["step"] / 100
    origin = np.asarray(terrain["origin"]) / 100 - step / 2
    centres = np.asarray(terrain["heights"])
    corners = np.asarray(terrain["cornerHeights"])
    for path, names in sorted(groups.items()):
        entries = expected[path]
        measured = []
        for name in names:
            for matrix, hull in groundcover_instances(scene, name):
                if (not region.covers(hull) or len(obstacles.query(hull, predicate="intersects"))
                        or (meadow is not None and meadow.intersects(hull))):
                    raise ValueError(f"{name} intersects a walk, building, meadow or water")
                measured.append(matrix)
        if len(measured) != len(entries):
            raise ValueError(f"{path} has a different instance count than its receipt")
        matrices = np.asarray(measured)
        positions = matrices[:, :3, 3]
        target = np.asarray([item["position"] for item in entries])
        a, b = shapely.STRtree(shapely.points(positions[:, [0, 2]])).query(
            shapely.points(target[:, [0, 2]]), predicate="dwithin", distance=.002)
        if len(a) != len(entries) or len(set(a)) != len(a) or len(set(b)) != len(b):
            raise ValueError(f"{path} has a missing, moved or duplicate patch")
        reordered = matrices[b]
        for i, index in enumerate(a):
            item = entries[index]
            angle = item["yaw"]
            rotation = item.get("rotation") or [0, np.sin(angle / 2), 0, np.cos(angle / 2)]
            expected_matrix = scene._transform({"translation": item["position"], "rotation": rotation, "scale": item["scale"]})
            if not np.allclose(reordered[i], expected_matrix, atol=.002, rtol=0):
                raise ValueError(f"{path} has a different model transform than its receipt")
        height = terrain_heights(positions[:, 0], positions[:, 2], origin, step, centres, corners)
        if np.max(abs(positions[:, 1] - height), initial=0) > .12:
            raise ValueError(f"{path} plants float or sink at their terrain origins")
    return f"Checked {len(declared)} forest-floor patches, their published transforms and baked clearances."
