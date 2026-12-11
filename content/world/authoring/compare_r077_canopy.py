# /// script
# requires-python = ">=3.11"
# dependencies = ["numpy>=2", "shapely>=2.1,<3"]
# ///
"""Compare two R077 exports of the same district with different grown tree budgets."""

import argparse
from collections import Counter
import hashlib
import json
from pathlib import Path

import numpy as np
import shapely

from check_r077_district import ReviewMesh
from check_r077_grown_trees import source_mesh_transforms


OLD_GROWTH_PREFIX = "scenery/greyhaven-old-growth.kit/scenes/greyhaven-old-growth.kit."
OLD_GROWTH_LOD2 = {f"{OLD_GROWTH_PREFIX}{species}/lod2.gltf": species
                   for species in ("ancient-oak", "ancient-beech")}


def canopy(directory, public, *, include_groups=False):
    scene = ReviewMesh(directory / "region.glb")
    matrices, models = [], []
    groups = []
    source_origins = {}
    triangle_count = 0
    for wrapper in scene.doc["nodes"]:
        source = wrapper.get("extras", {}).get("publishedScene", "")
        if not any(key in source for key in ("greyhaven.nature.tree.", "greyhaven-trees.kit.", "greyhaven-pines.kit.",
                                              "greyhaven-old-growth.kit.ancient-")):
            continue
        children = [scene.doc["nodes"][index] for index in wrapper["children"]]
        parent = scene._transform(wrapper)
        if all(child.get("name") == "Placement" for child in children):
            roots = [parent @ scene._transform(child) for child in children]
        else:
            # The batch stores the product of the placement and the source mesh's
            # transform. Undo that source transform to recover the planted stem.
            if source not in source_origins:
                source_origins[source] = np.linalg.inv(source_mesh_transforms(scene, public / source)[0])
            mesh, world = next((node, world) for node, world in scene._named_branch(wrapper["name"]) if "mesh" in node)
            roots = [world @ instance @ source_origins[source] for instance in scene._instances(mesh)]
        matrices.extend(roots)
        models.extend([source] * len(roots))
        if include_groups:
            groups.extend([wrapper["name"].split(" / ", 1)[0]] * len(roots))
        for node, _ in scene._named_branch(wrapper["name"]):
            if "mesh" not in node:
                continue
            batch = node.get("extensions", {}).get("EXT_mesh_gpu_instancing")
            count = scene.doc["accessors"][next(iter(batch["attributes"].values()))]["count"] if batch else 1
            for primitive in scene.doc["meshes"][node["mesh"]]["primitives"]:
                if primitive.get("mode", 4) != 4:
                    raise ValueError(f"{source} has a non-triangle primitive")
                accessor = primitive.get("indices", primitive["attributes"]["POSITION"])
                triangle_count += count * (scene.doc["accessors"][accessor]["count"] // 3)
    result = np.asarray(matrices), np.asarray(models), triangle_count
    if include_groups:
        return (*result, np.asarray(groups))
    return result


def compare_old_growth(old_models, new_models, receipt):
    replacements = Counter()
    for source, target in zip(old_models, new_models):
        species = OLD_GROWTH_LOD2.get(source)
        if "greyhaven-old-growth.kit.ancient-" in source and species is None:
            raise ValueError(f"Baseline old growth must use lod2: {source}")
        if source == target:
            continue
        if species is None or target != f"{OLD_GROWTH_PREFIX}{species}/lod1.gltf":
            raise ValueError(f"Changed tree is not a same-species old-growth LOD upgrade: {source} -> {target}")
        replacements[species] += 1
    if (not isinstance(receipt, dict)
            or any(type(count) is not int for count in receipt.values())
            or receipt != replacements):
        raise ValueError("Old-growth LOD replacement counts disagree with oldGrowthDetailBySpecies")
    return dict(replacements)


def compare(before, after, public, *, route_details=False, old_growth_detail=False):
    if route_details and old_growth_detail:
        raise ValueError("Route and old-growth comparisons are mutually exclusive")
    original, candidate = [json.loads((d / "candidate.json").read_text()) for d in (before, after)]
    if original["sha256"].keys() != candidate["sha256"].keys():
        raise ValueError("The district exports contain different products")
    if "region.glb" not in original["sha256"]:
        raise ValueError("The district exports are missing region.glb checksums")
    for name, digest in original["sha256"].items():
        if name != "region.glb" and candidate["sha256"].get(name) != digest:
            raise ValueError(f"{name} changed with the tree budget")
    for directory, report in ((before, original), (after, candidate)):
        root = directory.resolve()
        for name, expected in report["sha256"].items():
            product = (root / name).resolve()
            if not product.is_relative_to(root) or not product.is_file():
                raise ValueError(f"{name} must be a file in the district export")
            with product.open("rb") as stream:
                actual = hashlib.file_digest(stream, "sha256").hexdigest()
            if actual != expected:
                raise ValueError(f"{directory}: manifest checksum differs for {name}")
    old, old_models, original_triangles = canopy(before, public)
    new, new_models, candidate_triangles = canopy(after, public)
    if not len(old) or len(old) != len(new):
        raise ValueError(f"Tree count changed from {len(old)} to {len(new)}")
    a = shapely.points(old[:, 0, 3], old[:, 2, 3])
    b = shapely.points(new[:, 0, 3], new[:, 2, 3])
    # Float32 mesh instances and JSON placement nodes round origins differently.
    i, j = shapely.STRtree(b).query(a, predicate="dwithin", distance=0.002)
    if len(i) != len(old) or len(set(i)) != len(old) or len(set(j)) != len(old):
        raise ValueError("Stem locations differ or a stem is duplicated within 2 mm")
    if not np.allclose(old[i, :3, 3], new[j, :3, 3], atol=0.002, rtol=0):
        raise ValueError("A stem moved")
    same = old_models[i] == new_models[j]
    if old_growth_detail:
        if not np.allclose(old[i], new[j], atol=0.002, rtol=0):
            raise ValueError("A tree changed transform during the old-growth comparison")
        replacements = compare_old_growth(old_models[i], new_models[j],
                                          candidate["scene"].get("oldGrowthDetailBySpecies"))
        return {"stems": len(old), "retainedModels": int(sum(same)), "replacedOldGrowth": sum(replacements.values()),
                "instancedTreeTrianglesBeforeCulling": {"baseline": original_triangles, "candidate": candidate_triangles},
                "oldGrowthDetailBySpecies": replacements}
    if not np.allclose(old[i[same]], new[j[same]], atol=0.002, rtol=0):
        raise ValueError("A retained model changed transform")
    promotion_key = "routeDetail" if route_details else "settlementFeatures"
    previous_stems = {tuple(t["position"][::2]) for t in original["scene"].get("grownTrees", [])
                      if t.get(promotion_key)}
    promoted = [t for t in candidate["scene"]["grownTrees"] if t.get(promotion_key)
                and tuple(t["position"][::2]) not in previous_stems]
    if len(promoted) != int(sum(~same)):
        raise ValueError("Tree replacement count disagrees with the selected promotion receipt")
    if promoted:
        if not np.allclose(old[i[~same], :3, ::2], new[j[~same], :3, ::2], atol=0.002, rtol=0):
            raise ValueError("A replacement changed yaw or horizontal scale")
        trees = shapely.STRtree(shapely.points([(t["position"][0], t["position"][2]) for t in promoted]))
        for source, target in zip(i[~same], j[~same]):
            matches = trees.query(b[target], predicate="dwithin", distance=0.002)
            if ("greyhaven.nature.tree.broadleaf/" not in old_models[source]
                    or "greyhaven-trees.kit/" not in new_models[target] or not new_models[target].endswith("/lod1.gltf")
                    or len(matches) != 1 or promoted[matches[0]]["path"] != new_models[target]):
                raise ValueError("Changed tree is not a recorded replacement of a legacy broadleaf")
    distribution = ({"placementsByHabitat": dict(Counter(t["routeDetail"]["habitat"] for t in promoted))}
                    if route_details else
                    {"placementsByPlace": dict(Counter(place for t in promoted for place in t["settlementFeatures"]))})
    return {"stems": len(old), "retainedModels": int(sum(same)), "replacedBroadleaves": int(sum(~same)),
            "instancedTreeTrianglesBeforeCulling": {"baseline": original_triangles, "candidate": candidate_triangles},
            **distribution}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("baseline", type=Path, help="district with the lower tree promotion budget")
    parser.add_argument("candidate", type=Path)
    parser.add_argument("--public", type=Path, required=True, help="staged producer assets used by both districts")
    modes = parser.add_mutually_exclusive_group()
    modes.add_argument("--route-details", action="store_true", help="compare roadside broadleaf upgrades")
    modes.add_argument("--old-growth-detail", action="store_true", help="compare old-growth LOD upgrades")
    args = parser.parse_args()
    print(json.dumps(compare(args.baseline, args.candidate, args.public, route_details=args.route_details,
                             old_growth_detail=args.old_growth_detail), indent=2))
