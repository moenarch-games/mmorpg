"""Check grown tree transforms and complete baked crown footprints."""

from collections import Counter, defaultdict
import json
from pathlib import Path

import numpy as np
import shapely

from r077_broadleaves import WOODLAND_LEAF_REACH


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


def check_grown_trees(scene, report, region, obstacles, public, *, conifers=False, routes=None):
    summary = report["scene"]
    prefix = "Grown conifer " if conifers else "Grown "
    kit = "greyhaven-pines.kit" if conifers else "greyhaven-trees.kit"
    entries = summary.get("grownConifers" if conifers else "grownTrees", [])

    def matches(name):
        return name.startswith(prefix) and (conifers or not name.startswith("Grown conifer "))

    names = {name for name in scene.nodes if matches(name)}
    settings = report.get("parameters", {})
    woodland_cover = settings.get("grownWoodlandCover", 0) if not conifers else 0
    woodland_levels = defaultdict(list)
    if not entries and not names:
        if not conifers and summary.get("grownWoodlandByLod", {}):
            raise ValueError("Grown woodland counts require baked trees")
        return None
    if conifers and len(entries) > report.get("parameters", {}).get("coniferDetailBudget", 0):
        raise ValueError("Grown conifers exceed the detailed placement budget")
    meadow = summary.get("hayMeadow")
    field = shapely.Polygon(meadow["footprint"]) if meadow else None
    stems = set()
    detailed_stems = []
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
        variant = model.removeprefix(f"{kit}.")
        species = item["species"]
        if conifers:
            lod = item["lod"]
            valid = (species in ("scots-pine", "scots-pine-windswept", "spruce")
                     and variant in (species, f"{species}-2", f"{species}-3")
                     and item["crownRadius"] > 0 and item["crownRadius"] + 3.2 <= item["routeDistance"] <= 22
                     and lod == ("default" if item["routeDistance"] <= 16 else "lod1")
                     and np.allclose(scale, scale[0], rtol=0, atol=1e-8))
        else:
            forest_level = item.get("woodlandLod")
            lod = "default" if item["inspectionStand"] else forest_level or "lod1"
            valid = variant in VARIANTS and species == variant.split("-")[0] and type(item["inspectionStand"]) is bool
            if "woodlandLod" in item:
                if (forest_level not in ("lod1", "lod2") or not woodland_cover or item["inspectionStand"]
                        or routes is None or item.get("settlementFeatures") or "routeDetail" in item):
                    raise ValueError("Invalid grown woodland replacement")
                woodland_levels[forest_level].append(stem)
        path = f"scenery/{kit}/scenes/{model}/{lod}.gltf"
        if not valid or model != f"{kit}.{variant}" or item["path"] != path:
            raise ValueError("Invalid grown tree receipt")
        features = item.get("settlementFeatures", [])
        if (not isinstance(features, list) or any(not isinstance(name, str) or name not in occupied for name in features)
                or len(features) != len(set(features)) or (features and item["inspectionStand"])):
            raise ValueError("Invalid occupied place in grown tree receipt")
        feature_counts.update(features)
        if "routeDetail" in item:
            detail = item["routeDetail"]
            if (conifers or features or item["inspectionStand"] or routes is None or not isinstance(detail, dict)
                    or detail.get("habitat") not in ("Dry or exposed woodland", "Moist sheltered woodland")
                    or type(detail.get("distance")) not in (int, float)
                    or not 0 <= detail["distance"] <= 22):
                raise ValueError("Invalid route detail in grown broadleaf receipt")
            measured = routes.distance(shapely.Point(stem))
            if not measured - 0.01 <= detail["distance"] <= measured + 0.65:
                raise ValueError("Grown broadleaf route distance disagrees with exported paths")
            detailed_stems.append(stem)
        by_variant[variant, lod].append(item)
    if any(count > report.get("parameters", {}).get("settlementTreeBudget", 0) for count in feature_counts.values()):
        raise ValueError("Grown trees exceed the budget for an occupied place")
    if len(detailed_stems) > report.get("parameters", {}).get("broadleafDetailBudget", 0):
        raise ValueError("Grown broadleaves exceed the route detail budget")
    if detailed_stems:
        points = shapely.points(detailed_stems)
        near = shapely.STRtree(points).query(points, predicate="dwithin", distance=6.998)
        if np.any(near[0] != near[1]):
            raise ValueError("Detailed broadleaves are too close to each other")
    if not conifers:
        counts_by_lod = {level: len(positions) for level, positions in woodland_levels.items()}
        if counts_by_lod != summary.get("grownWoodlandByLod", {}):
            raise ValueError("Grown woodland counts disagree with the receipt")
        for level, positions in woodland_levels.items():
            distances = shapely.distance(shapely.points(positions), routes)
            # The planner measures samples at no more than 1 m spacing.
            if level == "lod1" and np.any(distances > WOODLAND_LEAF_REACH + .01):
                raise ValueError("Grown woodland leaf mesh exceeds the detailed reach")
            if level == "lod2" and np.any(distances < WOODLAND_LEAF_REACH - .51):
                raise ValueError("Grown woodland hull is inside the detailed reach")
    expected_names = {f"{prefix}{variant} / {lod} / {int(item['position'][0] // 128)},{int(item['position'][2] // 128)}"
                      for (variant, lod), items in by_variant.items() for item in items}
    if names != expected_names:
        raise ValueError("Grown tree receipt disagrees with rendered model batches")
    stand = [item["model"] for item in entries if item.get("inspectionStand")]
    if len(stand) != len(set(stand)) or len(stand) > 6:
        raise ValueError("Inspection stand repeats a variant")
    counts = Counter()
    for name in sorted(names):
        variant = name.split(" / ")[0].removeprefix(prefix)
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
        counts[f"{prefix}{variant}"] += len(items)
    reported = {key: value for key, value in report["scene"]["treesByType"].items() if matches(key)}
    if dict(counts) != reported:
        raise ValueError("Grown tree counts disagree with receipt")
    label = "grown conifers" if conifers else "grown trees"
    routes_message = f" Verified route distance and spacing for {len(detailed_stems)} broadleaf upgrades." if detailed_stems else ""
    if woodland_levels:
        routes_message += f" Verified mesh levels against routes for {sum(map(len, woodland_levels.values()))} woodland replacements."
    if public is None:
        return f"Checked {len(entries)} {label}, instance counts and baked crown clearances." + routes_message
    return f"Checked {len(entries)} {label}, their published transforms and baked crown clearances." + routes_message
