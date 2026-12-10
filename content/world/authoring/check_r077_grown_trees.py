"""Check grown tree transforms and complete baked crown footprints."""

from collections import Counter, defaultdict
import json
from pathlib import Path

import numpy as np
import shapely


VARIANTS = ("oak", "oak-2", "oak-3", "beech", "beech-2", "beech-3")


def source_mesh_transforms(scene, file):
    doc = json.loads(file.read_text())
    leaves = []
    def visit(index, parent):
        node = doc["nodes"][index]
        world = parent @ scene._transform(node)
        if "mesh" in node:
            leaves.append(world)
        for child in node.get("children", []):
            visit(child, world)
    for root in doc["scenes"][doc.get("scene", 0)]["nodes"]:
        visit(root, np.identity(4))
    return leaves


def check_grown_trees(scene, report, region, obstacles, public):
    summary = report["scene"]
    entries = summary.get("grownTrees", [])
    names = {name for name in scene.nodes if name.startswith("Grown ")}
    if not entries and not names:
        return None
    meadow = summary.get("hayMeadow")
    field = shapely.Polygon(meadow["footprint"]) if meadow else None
    stems = set()
    feature_counts = Counter()
    occupied = {name for name in ("hamlet", "kitchenGarden", "hayMeadow") if summary.get(name)}
    by_variant = defaultdict(list)
    for item in entries:
        position = np.asarray(item["position"], dtype=float)
        scale = np.asarray(item["scale"], dtype=float)
        if (position.shape != (3,) or not np.isfinite(position).all() or scale.shape != (3,)
                or not np.isfinite(scale).all() or np.any(scale <= 0) or not np.isfinite(item["yaw"])):
            raise ValueError("Invalid grown tree transform")
        stem = (position[0], position[2])
        if stem in stems:
            raise ValueError("Multiple grown trees occupy the same stem")
        stems.add(stem)
        model = item["model"]
        variant = model.removeprefix("greyhaven-trees.kit.")
        lod = "default" if item["inspectionStand"] else "lod1"
        path = f"scenery/greyhaven-trees.kit/scenes/{model}/{lod}.gltf"
        if (variant not in VARIANTS or model != f"greyhaven-trees.kit.{variant}"
                or item["species"] != variant.split("-")[0] or item["path"] != path
                or type(item["inspectionStand"]) is not bool):
            raise ValueError("Invalid grown tree receipt")
        features = item.get("settlementFeatures", [])
        if (not isinstance(features, list) or any(not isinstance(name, str) or name not in occupied for name in features)
                or len(features) != len(set(features)) or (features and item["inspectionStand"])):
            raise ValueError("Invalid occupied place in grown tree receipt")
        feature_counts.update(features)
        by_variant[variant, lod].append(item)
    if any(count > report.get("parameters", {}).get("settlementTreeBudget", 0) for count in feature_counts.values()):
        raise ValueError("Grown trees exceed the budget for an occupied place")
    expected_names = {f"Grown {variant} / {lod} / {int(item['position'][0] // 128)},{int(item['position'][2] // 128)}"
                      for (variant, lod), items in by_variant.items() for item in items}
    if names != expected_names:
        raise ValueError("Grown tree receipt disagrees with rendered model batches")
    stand = [item["model"] for item in entries if item["inspectionStand"]]
    if len(stand) != len(set(stand)) or len(stand) > 6:
        raise ValueError("Inspection stand repeats a variant")
    counts = Counter()
    for name in sorted(names):
        variant = name.split(" / ")[0].removeprefix("Grown ")
        lod, tile = name.split(" / ")[1:]
        items = [item for item in by_variant[variant, lod] if
                 f"{int(item['position'][0] // 128)},{int(item['position'][2] // 128)}" == tile]
        wrapper = scene.doc["nodes"][scene.nodes[name]]
        path = items[0]["path"]
        if wrapper.get("extras", {}).get("publishedScene") != path:
            raise ValueError(f"{name} has a different published asset")
        expected = [scene._transform({"translation": item["position"],
                    "rotation": [0, np.sin(item["yaw"] / 2), 0, np.cos(item["yaw"] / 2)],
                    "scale": item["scale"]}) for item in items]
        leaves = source_mesh_transforms(scene, Path(public) / path) if public is not None else None
        children = [scene.doc["nodes"][i] for i in wrapper.get("children", [])]
        points = [[] for _ in items]
        if children and all(child.get("name") == "Placement" for child in children):
            if len(children) != len(items):
                raise ValueError(f"{name} placement count differs")
            for i, child in enumerate(children):
                wrapper_matrix = scene._transform(wrapper)
                if not np.allclose(wrapper_matrix @ scene._transform(child), expected[i], rtol=0, atol=1e-4):
                    raise ValueError(f"{name} placement transform differs")
                for node, world in scene._branch(scene.doc["nodes"].index(child), wrapper_matrix):
                    if "mesh" in node:
                        for prim in scene.doc["meshes"][node["mesh"]]["primitives"]:
                            xyz = scene._values(prim["attributes"]["POSITION"], 3)
                            points[i].append(xyz @ world[:3, :3].T + world[:3, 3])
        else:
            baked = [(node, world) for node, world in scene._named_branch(name) if "mesh" in node]
            if not baked or (leaves is not None and len(baked) != len(leaves)):
                raise ValueError(f"{name} has an unexpected model hierarchy")
            for index, (node, world) in enumerate(baked):
                source = leaves[index] if leaves is not None else None
                matrices = [world @ m for m in scene._instances(node)]
                if len(matrices) != len(items):
                    raise ValueError(f"{name} instance count differs")
                vertices = np.concatenate([scene._values(p["attributes"]["POSITION"], 3)
                                           for p in scene.doc["meshes"][node["mesh"]]["primitives"]])
                for i, matrix in enumerate(matrices):
                    if source is not None and not np.allclose(matrix, expected[i] @ source, rtol=0, atol=1e-4):
                        raise ValueError(f"{name} instance transform differs")
                    points[i].append(vertices @ matrix[:3, :3].T + matrix[:3, 3])
        for parts in points:
            if not parts:
                raise ValueError(f"{name} has no crown geometry")
            hull = shapely.MultiPoint(np.concatenate(parts)[:, [0, 2]]).convex_hull
            if not region.covers(hull) or len(obstacles.query(hull, predicate="intersects")):
                raise ValueError(f"{name} crown intersects a protected surface")
            if field is not None and field.intersects(hull):
                raise ValueError(f"{name} crown extends over the hay meadow")
        counts[f"Grown {variant}"] += len(items)
    reported = {key: value for key, value in report["scene"]["treesByType"].items() if key.startswith("Grown ")}
    if dict(counts) != reported:
        raise ValueError("Grown tree counts disagree with receipt")
    if public is None:
        return f"Checked {len(entries)} grown tree instance counts and baked crown clearances."
    return f"Checked {len(entries)} grown trees, their published transforms and baked crown clearances."
