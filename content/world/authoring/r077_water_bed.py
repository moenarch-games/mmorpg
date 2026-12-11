"""Fit an opaque review bed below the surveyed water and flush with dry banks."""

import numpy as np
import shapely


SHELF_WIDTH_METRES = 6.0
WET_BANK_WIDTH_METRES = 6.0
BED = "Atlas water bed"


def _edges(triangles):
    pairs = triangles[:, [[0, 1], [1, 2], [2, 0]]].reshape(-1, 2)
    return np.sort(pairs, axis=1)


def shore_distances(vertices, dry, wet):
    """Measure distance to the dry-water seam on the fitted triangulation."""
    plan = vertices[:, [0, 2]]
    shared = np.intersect1d(dry, wet)
    distance = np.full(len(vertices), np.inf)
    if not len(shared):
        return distance
    # Water along an open atlas border continues into the neighbour. Only
    # segments shared with dry ground form a bank.
    touching = np.isin(dry, shared).sum(axis=1) >= 2
    dry_edges = _edges(dry[touching])
    wet_edges = _edges(wet)
    count = len(vertices)
    common = np.intersect1d(dry_edges[:, 0] * count + dry_edges[:, 1],
                            wet_edges[:, 0] * count + wet_edges[:, 1])
    edges = np.column_stack(np.divmod(common, count))
    isolated = np.setdiff1d(shared, edges)
    boundary = [*shapely.linestrings(plan[edges]), *shapely.points(plan[isolated])]
    index = shapely.STRtree(boundary)
    (samples, _), measured = index.query_nearest(shapely.points(plan), all_matches=False,
        max_distance=max(SHELF_WIDTH_METRES, WET_BANK_WIDTH_METRES), return_distance=True)
    distance[samples] = measured
    return distance


def add_water_bed(scene, vertices, faces, distances, max_depth):
    """Lower wet vertices only, with zero drop at the dry seam."""
    depth = np.clip(distances / SHELF_WIDTH_METRES, 0, 1)
    depth = max_depth * depth * depth * (3 - 2 * depth)
    wet = np.unique(faces)
    bottom = vertices.copy()
    bottom[wet, 1] -= depth[wet]
    deep = depth[:, None] / max_depth
    tint = np.array([0.89, 0.88, 0.80]) * (1 - deep) + np.array([0.70, 0.72, 0.65]) * deep
    scene.node(BED, scene.mesh(BED, bottom, faces, tint))
    scene.terrain_material(BED, "gravel")
    return {"triangles": len(faces), "maxDepthMetres": float(depth[wet].max())}
