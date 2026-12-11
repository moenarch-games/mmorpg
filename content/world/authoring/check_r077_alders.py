"""Check riparian alder receipts against the exported tree geometry."""

from collections import defaultdict
from pathlib import Path

import numpy as np
import shapely

from check_r077_grown_trees import source_mesh_transforms
from check_r077_foliage import terrain_heights


KIT = "greyhaven-trees.kit"
VARIANTS = ("alder", "alder-2", "alder-3")
PREFIX = "Riparian alder "


def check_alders(scene, report, region, obstacles, public, *, water=None, clearings=(), terrain=None):
    """Verify receipt, actual instance transforms, and complete exported crowns.

    ``water`` is the union of exported water triangles. The broader obstacle
    tree protects each complete crown from water and routes.
    """
    summary = report["scene"]
    entries = summary.get("riparianAlders", [])
    names = {name for name in scene.nodes if name.startswith(PREFIX)}
    cover = report.get("parameters", {}).get("alderCover", 0)
    if type(cover) is not int or not 0 <= cover <= 100:
        raise ValueError("Invalid alder cover")
    if not isinstance(entries, list):
        raise ValueError("Invalid alder receipt")
    if not entries and not names:
        return None
    if not cover and entries:
        raise ValueError("Alders remain with zero alder cover")

    if entries and (water is None or water.is_empty):
        raise ValueError("Exported water is required to verify alder habitat")

    batches = defaultdict(list)
    stems = set()
    for item in entries:
        position = np.asarray(item["position"], dtype=float)
        scale = np.asarray(item["scale"], dtype=float)
        yaw = item["yaw"]
        if (position.shape != (3,) or not np.isfinite(position).all() or scale.shape != (3,)
                or not np.isfinite(scale).all() or np.any(scale <= 0)
                or type(yaw) not in (int, float) or not np.isfinite(yaw)):
            raise ValueError("Invalid alder transform")
        stem = tuple(position[[0, 2]])
        if stem in stems:
            raise ValueError("Multiple alders occupy the same stem")
        stems.add(stem)
        model = item["model"]
        variant = model.removeprefix(f"{KIT}.")
        path = item["path"]
        lod = path.rsplit("/", 1)[-1].removesuffix(".gltf")
        if (variant not in VARIANTS or model != f"{KIT}.{variant}" or lod != "lod1"
                or path != f"scenery/{KIT}/scenes/{model}/{lod}.gltf"):
            raise ValueError("Invalid alder receipt")
        point = shapely.Point(stem)
        if not region.covers(point) or water.distance(point) <= 0 or water.distance(point) > 32:
            raise ValueError("Alder stem lies outside the dry bank habitat")
        tile = f"{int(position[0] // 128)},{int(position[2] // 128)}"
        batches[f"{PREFIX}{variant} / {lod} / {tile}"].append(item)
    if names != set(batches):
        raise ValueError("Alder receipt disagrees with rendered model batches")
    if terrain is not None:
        x, y, z = np.asarray([item["position"] for item in entries]).T
        step = terrain["step"] / 100
        origin = np.asarray(terrain["origin"]) / 100 - step / 2
        height = terrain_heights(x, z, origin, step, np.asarray(terrain["heights"]), np.asarray(terrain["cornerHeights"]))
        if not np.allclose(y, height, atol=0.01, rtol=0):
            raise ValueError("An alder stem does not meet the exported terrain")

    field = shapely.Polygon(summary["hayMeadow"]["footprint"]) if summary.get("hayMeadow") else None
    clearing_shapes = [shapely.Point(x, z).buffer(radius) for x, z, radius in clearings]
    for name, items in batches.items():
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
            wrapper_matrix = scene._transform(wrapper)
            for i, child in enumerate(children):
                if not np.allclose(wrapper_matrix @ scene._transform(child), expected[i], rtol=0, atol=1e-4):
                    raise ValueError(f"{name} placement transform differs")
                for node, world in scene._branch(wrapper["children"][i], wrapper_matrix):
                    if "mesh" in node:
                        for prim in scene.doc["meshes"][node["mesh"]]["primitives"]:
                            xyz = scene._values(prim["attributes"]["POSITION"], 3)
                            points[i].append(xyz @ world[:3, :3].T + world[:3, 3])
        else:
            baked = [(node, world) for node, world in scene._named_branch(name) if "mesh" in node]
            if not baked or (leaves is not None and len(baked) != len(leaves)):
                raise ValueError(f"{name} has an unexpected model hierarchy")
            for index, (node, world) in enumerate(baked):
                matrices = [world @ m for m in scene._instances(node)]
                if len(matrices) != len(items):
                    raise ValueError(f"{name} instance count differs")
                vertices = np.concatenate([scene._values(p["attributes"]["POSITION"], 3)
                                           for p in scene.doc["meshes"][node["mesh"]]["primitives"]])
                for i, matrix in enumerate(matrices):
                    if leaves is not None and not np.allclose(matrix, expected[i] @ leaves[index], rtol=0, atol=1e-4):
                        raise ValueError(f"{name} instance transform differs")
                    points[i].append(vertices @ matrix[:3, :3].T + matrix[:3, 3])
        for item, parts in zip(items, points):
            if not parts:
                raise ValueError(f"{name} has no crown geometry")
            vertices = np.concatenate(parts)
            height = float(np.ptp(vertices[:, 1]))
            if not np.isclose(height, item["unscaledHeight"] * item["scale"][1], rtol=0, atol=0.01):
                raise ValueError(f"{name} wind height differs from the exported tree")
            hull = shapely.MultiPoint(vertices[:, [0, 2]]).convex_hull
            if not region.covers(hull) or len(obstacles.query(hull, predicate="intersects")):
                raise ValueError(f"{name} crown intersects a protected surface")
            if any(clearing.intersects(hull) for clearing in clearing_shapes):
                raise ValueError(f"{name} crown intersects a clearing")
            if field is not None and field.intersects(hull):
                raise ValueError(f"{name} crown extends over the hay meadow")
    return f"Checked {len(entries)} riparian alders, instance counts and baked crown clearances."
