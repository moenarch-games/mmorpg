"""Verify the assembled quarry floor and worked stone against the exported terrain."""

import numpy as np
import shapely

from check_r077_foliage import terrain_heights
from r077_parameters import MAX_QUARRY_CUT_DEPTH


def check_quarry_cuts(scene, report, terrain, tracks, vertical_hits):
    settings = report.get("parameters", {})
    depth = settings.get("quarryCutDepth", 0)
    if type(depth) not in (int, float) or not 0 <= depth <= MAX_QUARRY_CUT_DEPTH:
        raise ValueError("Invalid quarry cut depth")
    cuts = report["verification"].get("quarryCuts", [])
    name = "Worked limestone faces"
    if not cuts:
        if name in scene.nodes:
            raise ValueError("Baked quarry stone has no excavation receipt")
        return None
    quarries = {site["id"]: site for site in report["sites"] if site["kind"] == "quarry"}
    ids = {cut["id"] for cut in cuts}
    if (not depth or len(ids) != len(cuts) or not ids <= quarries.keys()
            or any(not 0 <= cut["maximumCutMetres"] <= depth + .001
                   or not np.isfinite(cut["excavationM3"]) or cut["excavationM3"] < 0 for cut in cuts)):
        raise ValueError("Quarry cut receipt disagrees with the surveyed works")

    field = terrain["terrain"]
    step = field["step"] / 100
    origin = np.asarray(field["origin"]) / 100 - step / 2
    centres, corners = np.asarray(field["heights"]), np.asarray(field["cornerHeights"])

    def expected(xz):
        return terrain_heights(xz[..., 0], xz[..., 1], origin, step, centres, corners)

    ground = scene.triangles("Atlas relief")
    triangles_xz = ground[:, :, [0, 2]]
    outer, *holes = [np.asarray(ring) / 100 for ring in terrain["ringsCm"]]
    dry_outline = shapely.Polygon(outer, holes)
    if "Atlas water" in scene.nodes:
        water = shapely.polygons(scene.triangles("Atlas water")[:, :, [0, 2]])
        dry_outline = dry_outline.difference(shapely.union_all(water))
    shapely.prepare(dry_outline)
    descriptions = []
    for key in sorted(ids):
        site = quarries[key]
        centre = np.array([site["x"], site["z"]])
        extent = 1.8 * site["radius"]
        nearby = np.max(np.abs(triangles_xz - centre), axis=(1, 2)) <= extent + 2 * step
        vertical = vertical_hits(ground[nearby])
        sine, cosine = np.sin(site["yaw"]), np.cos(site["yaw"])
        along = np.array([sine, cosine])
        across = np.array([cosine, -sine])
        stations = np.array([0.69, 1.15, 1.63]) * site["radius"]
        rows = centre - stations[:, None, None] * along + np.array([-5., 0, 5])[:, None] * across
        samples = expected(rows)
        dry = shapely.contains_xy(dry_outline, rows[..., 0], rows[..., 1])
        for xz, y in zip(rows[dry], samples[dry]):
            hits = vertical.at([xz[0], y, xz[1]])
            if not len(hits) or np.any(abs(hits - y) > 0.008):
                raise ValueError(f"{key} working section differs from the exported terrain")
        levels = [f"{label} {np.median(row[valid]):.2f} m"
                  for label, row, valid in zip(("floor", "upper bench", "rim"), samples, dry) if valid.any()]
        descriptions.append(f"{key} " + ", ".join(levels))

    face_count = 0
    if name in scene.nodes:
        source = scene.doc["nodes"][scene.nodes[name]].get("extras", {}).get("publishedScene")
        if source != "scenery/greyhaven.terrain/scenes/greyhaven.terrain.rock/default.gltf":
            raise ValueError("Quarry faces do not use the published rock surface")
        faces = scene.triangles(name)
        face_count = len(faces)
        xz = faces[:, :, [0, 2]]
        if not np.allclose(faces[:, :, 1] - expected(xz), 0.034, rtol=0, atol=0.009):
            raise ValueError("Worked limestone faces depart from the terrain surface")
        paths = shapely.MultiLineString([np.asarray(path)[:, [0, 2]] for path in tracks])
        if np.any(shapely.distance(shapely.polygons(xz), paths) <= 3):
            raise ValueError("Worked limestone faces intersect the haul approach")
        delta = np.cross(faces[:, 1] - faces[:, 0], faces[:, 2] - faces[:, 0])
        if np.any(np.linalg.norm(delta[:, [0, 2]], axis=1) < 0.279 * delta[:, 1]):
            raise ValueError("Worked limestone was painted on a flat quarry floor")
    return (f"Sampled {len(descriptions)} quarry sections and checked {face_count} worked limestone faces. "
            + ". ".join(descriptions) + ".")
