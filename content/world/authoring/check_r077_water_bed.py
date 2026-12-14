"""Check the exported water bed against the exported water and shoreline meshes."""

from math import isfinite

import numpy as np


# Coordinates are exported as float32; comparisons allow submillimetre rounding.
_TOLERANCE = 0.0003
_GRAVEL = "scenery/greyhaven.terrain/scenes/greyhaven.terrain.gravel/default.gltf"


def _key(point):
    return (float(point[0]), float(point[2]))


def _triangles_by_plan(triangles, label):
    result = {}
    for triangle in triangles:
        if not np.isfinite(triangle).all():
            raise ValueError(f"{label} contains non-finite coordinates")
        vertices = {_key(vertex): float(vertex[1]) for vertex in triangle}
        key = tuple(sorted(vertices))
        if len(key) != 3 or key in result:
            raise ValueError(f"{label} has degenerate or duplicate triangles")
        result[key] = vertices
    return result


def _edges(triangles):
    result = {}
    for triangle in triangles.values():
        vertices = list(triangle)
        for a, b in ((0, 1), (1, 2), (2, 0)):
            edge = tuple(sorted((vertices[a], vertices[b])))
            result.setdefault(edge, []).append((triangle[edge[0]], triangle[edge[1]]))
    return result


def check_water_bed(scene, report):
    """Verify actual exported triangle correspondence, depth and wet/dry seam.

    Return counts and maximum depth. A missing depth parameter means zero depth.
    Published material identity is checked when the scene has been composed.
    """
    depth = report.get("parameters", {}).get("waterBedDepth", 0)
    if isinstance(depth, bool) or not isinstance(depth, (int, float)) or not isfinite(depth) or not 0 <= depth <= 3:
        raise ValueError("waterBedDepth must be finite and between 0 and 3 metres")
    has_bed = "Atlas water bed" in scene.nodes
    if depth == 0:
        if has_bed:
            raise ValueError("Unexpected water bed at zero depth")
        return {"triangles": 0, "shoreEdges": 0, "maxDepth": 0.0}
    if "Atlas water" not in scene.nodes and not has_bed:
        return {"triangles": 0, "shoreEdges": 0, "maxDepth": 0.0}
    water = _triangles_by_plan(scene.triangles("Atlas water"), "Atlas water")
    if not water or not has_bed:
        raise ValueError("Positive waterBedDepth requires water and a water bed")
    bed = _triangles_by_plan(scene.triangles("Atlas water bed"), "Atlas water bed")
    if water.keys() != bed.keys():
        raise ValueError("Water bed triangulation differs from the water footprint")
    node = scene.doc["nodes"][scene.nodes["Atlas water bed"]]
    extras = node.get("extras", {})
    if "publishedScene" in extras and (extras["publishedScene"] != _GRAVEL or "publishedMaterial" not in extras):
        raise ValueError("Water bed has the wrong published gravel material")
    drops = {}
    for triangle, surface in water.items():
        for point, y in surface.items():
            drop = y - bed[triangle][point]
            if drop < -_TOLERANCE or drop > depth + _TOLERANCE:
                raise ValueError("Water bed depth is outside its configured bounds")
            if point in drops and abs(drops[point] - drop) > _TOLERANCE:
                raise ValueError("Water bed has inconsistent depth at a shared vertex")
            drops[point] = drop
    dry_triangles = scene.triangles("Atlas relief")
    lower, upper = [np.asarray(func(list(drops), axis=0)) for func in (np.min, np.max)]
    dry_plan = dry_triangles[:, :, [0, 2]]
    near_water = ((dry_plan >= lower) & (dry_plan <= upper)).all(axis=2).sum(axis=1) >= 2
    dry = _triangles_by_plan(dry_triangles[near_water], "Atlas relief at shoreline")
    wet_edges, dry_edges = _edges(water), _edges(dry)
    shoreline = set(wet_edges) & set(dry_edges)
    shore_vertices = set()
    for edge in shoreline:
        shore_vertices.update(edge)
        for wet_y in wet_edges[edge]:
            for dry_y in dry_edges[edge]:
                if max(abs(a - b) for a, b in zip(wet_y, dry_y)) > _TOLERANCE:
                    raise ValueError("Water and relief have a vertical shoreline gap")
        if any(abs(drops[point]) > _TOLERANCE for point in edge):
            raise ValueError("Water bed leaves a gap at the shoreline")
    interior = [value for point, value in drops.items() if point not in shore_vertices]
    if interior and max(interior) <= _TOLERANCE:
        raise ValueError("Water bed has no positive interior depth")
    highest_drop = max(drops.values())
    if "scene" in report:
        receipt = report["scene"].get("waterBed", {})
        measured = receipt.get("maxDepthMetres")
        if (receipt.get("triangles") != len(bed) or type(measured) not in (int, float)
                or not isfinite(measured) or abs(measured - highest_drop) > _TOLERANCE):
            raise ValueError("Water bed measurements disagree with the receipt")
    return {"triangles": len(bed), "shoreEdges": len(shoreline), "maxDepth": highest_drop}
