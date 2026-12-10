# /// script
# requires-python = ">=3.11"
# dependencies = ["numpy>=2", "shapely>=2.1,<3"]
# ///
"""Measure the quarry-only terrain changes between two baked r077 exports."""

import argparse
import hashlib
import json
from math import cos, isfinite, sin
from pathlib import Path
import struct

import numpy as np
import shapely

from check_r077_district import ReviewMesh, require


BASE_PRODUCTS = {"region.glb", "region.png", "track-fit.png", "terrain.json", "tracks.json",
                 "district.json", "grass-field.json"}
CENTIMETRE = 0.01
# Each exported height rounds separately, so a depth may differ by one centimetre.
DEPTH_TOLERANCE = CENTIMETRE + 1e-8
TRACK_HALF_WIDTH = 2.45


def load(directory, name):
    return json.loads((directory / name).read_text())


def verified_manifest(directory):
    report = load(directory, "candidate.json")
    products = BASE_PRODUCTS | {name for house in report.get("houseOutputs", []) for name in house["sha256"]}
    require(report["sha256"].keys() == products, f"{directory}: incomplete product manifest")
    root = directory.resolve()
    for name, digest in report["sha256"].items():
        file = (root / name).resolve()
        require(file.is_relative_to(root) and file.is_file(), f"{directory}: invalid product path {name}")
        with file.open("rb") as stream:
            actual = hashlib.file_digest(stream, "sha256").hexdigest()
        require(actual == digest, f"{directory}: manifest checksum differs for {name}")
    require(report["scene"]["greyhavenKit"]["sha256"] == report["sha256"]["region.glb"],
            f"{directory}: composition receipt describes another scene")
    return report


def cut_depth(report):
    depth = report.get("parameters", {}).get("quarryCutDepth", 0)
    require(type(depth) in (int, float) and isfinite(depth) and 0 <= depth <= 6,
            "The quarry cut setting must be in [0, 6] m")
    return depth


def fan_samples(terrain, field, *, corners):
    heights = np.asarray(terrain[field])
    rows, columns = terrain["rows"], terrain["columns"]
    shape = (rows + corners, columns + corners)
    require(heights.shape == shape and heights.dtype.kind == "i", f"Invalid centimetre heights in {field}")
    step = terrain["step"] * CENTIMETRE
    offset = step / 2 if corners else 0
    x, z = np.asarray(terrain["origin"]) * CENTIMETRE - offset
    xx, zz = np.meshgrid(x + np.arange(shape[1]) * step, z + np.arange(shape[0]) * step)
    # Each triangle covers one quarter of a cell. Its integral is area times the
    # mean of its three vertices. A centre belongs to four triangles, and a
    # corner belongs to two per adjacent cell.
    weights = np.full(shape, step**2 / 3)
    if corners:
        neighbours = np.zeros(shape)
        for r, c in ((0, 0), (0, 1), (1, 0), (1, 1)):
            neighbours[r:r + rows, c:c + columns] += 1
        weights = neighbours * step**2 / 6
    return heights, xx, zz, weights


def protected_routes(tracks, district, scene):
    town, cave = district["town"], district["cave"]
    paths = [*tracks, *town["streets"], cave["path"], cave["summitPath"]]
    if hamlet := scene.get("hamlet"):
        paths.extend(hamlet["paths"])
    for key in ("kitchenGarden", "hayMeadow"):
        if feature := scene.get(key):
            paths.append(feature["path"])
    lines = [np.asarray(path)[:, ::2] for path in paths if len(path) > 1]
    require(bool(lines), "Missing surveyed routes")
    return shapely.MultiLineString(lines).buffer(TRACK_HALF_WIDTH)


def changed_fans(x, z, changed, radius):
    return shapely.box(x[changed] - radius, z[changed] - radius, x[changed] + radius, z[changed] + radius)


def grass_changes(before, after, quarries):
    old, new = [{(tile["x"], tile["z"]): tile for tile in load(directory, "grass-field.json")["tiles"]}
                for directory in (before, after)]
    shared = old.keys() & new.keys()
    updated = {key for key in shared if old[key]["coverage"] != new[key]["coverage"]}
    changed = updated | (old.keys() ^ new.keys())
    # Use a broad neighbourhood here because slopes and habitat can change
    # coverage beyond the immediate support of an edited terrain vertex.
    vicinity = shapely.union_all([shapely.Point(site["x"], site["z"]).buffer(2 * site["radius"])
                                  for site in quarries])
    tiles = [new[key] if key in new else old[key] for key in changed]
    outside = sum(not vicinity.intersects(shapely.box(tile["x"], tile["z"],
                                                     tile["x"] + tile["size"], tile["z"] + tile["size"]))
                  for tile in tiles)
    return {"updatedCoverageTiles": len(updated),
            "updatedHeightTiles": sum(old[key]["heights"] != new[key]["heights"] for key in shared),
            "addedTiles": len(new.keys() - old.keys()),
            "removedTiles": len(old.keys() - new.keys()),
            "coverageTilesOutsideQuarryVicinity": outside}


def checked_cuts(old, new, quarries, routes, region, water, depth):
    require(old["terrain"]["step"] == 500, "Expected the 5 m r077 terrain fan")
    for key in ("region", "referenceElevationMetres", "ringsCm"):
        require(old[key] == new[key], f"Terrain {key} changed")
    old, new = old["terrain"], new["terrain"]
    for key in ("origin", "rows", "columns", "step"):
        require(old[key] == new[key], f"Terrain {key} changed")
    totals = {site["id"]: {"changedSamples": 0, "depth": 0.0, "volume": 0.0, "volumeTolerance": 0.0}
              for site in quarries}
    for field, corners in (("heights", False), ("cornerHeights", True)):
        previous, x, z, weights = fan_samples(old, field, corners=corners)
        current = np.asarray(new[field])
        require(current.shape == previous.shape and current.dtype.kind == "i", f"Invalid candidate {field}")
        cut = (previous.astype(float) - current) * CENTIMETRE
        require(np.all(cut >= 0), f"The quarry added fill to {field}")
        require(np.max(cut) <= depth + DEPTH_TOLERANCE, f"{field} exceeds the requested maximum cut")
        changed = cut > 0
        remaining = changed.copy()
        for site in quarries:
            dx, dz = x - site["x"], z - site["z"]
            yaw, radius = site["yaw"], site["radius"]
            across = dx * cos(yaw) - dz * sin(yaw)
            uphill = -dx * sin(yaw) - dz * cos(yaw)
            envelope = (abs(across) <= 0.85 * radius + 1e-8) & (uphill >= -1e-8) & (uphill <= 1.66 * radius + 1e-8)
            selected = changed & envelope
            require(np.all(remaining[selected]), f"Quarry envelopes overlap at an excavation sample for {site['id']}")
            remaining[selected] = False
            total = totals[site["id"]]
            total["changedSamples"] += int(np.count_nonzero(selected))
            total["depth"] = max(total["depth"], float(np.max(cut[selected], initial=0)))
            total["volume"] += float(np.sum(cut[selected] * weights[selected]))
            # Samples can round to the same height even when the source cut was
            # positive. Bound the total quantization error over the whole envelope.
            total["volumeTolerance"] += float(np.sum(weights[envelope])) * DEPTH_TOLERANCE
        require(not np.any(remaining), f"Terrain {field} changed outside the quarry envelopes")
        # A corner can influence one full cell outward and a centre can influence
        # half a cell. Test the whole support, including off-lattice route points.
        support_radius = old["step"] * CENTIMETRE * (1 if corners else 0.5)
        fans = changed_fans(x, z, changed, support_radius)
        require(not np.any(shapely.intersects(routes, fans)), f"Changed terrain {field} reaches a surveyed route")
        require(np.all(shapely.contains_properly(region, fans)), f"Changed terrain {field} reaches the atlas boundary")
        require(not water.query(fans, predicate="intersects").size, f"Changed terrain {field} reaches atlas water")
    return totals


def compare(before, after):
    original, candidate = [verified_manifest(directory) for directory in (before, after)]
    require(cut_depth(original) == 0, "The baseline must use zero quarry cut depth")
    depth = cut_depth(candidate)
    require(depth > 0, "The candidate must use positive quarry cut depth")
    baseline_parameters, candidate_parameters = [report.get("parameters", {}).copy() for report in (original, candidate)]
    for parameters in (baseline_parameters, candidate_parameters):
        parameters.pop("quarryCutDepth", None)
    require(baseline_parameters == candidate_parameters, "Parameters other than quarry cut depth changed")
    for key in ("atlasSource", "seeds", "sites", "connections", "district", "houseOutputs"):
        require(original.get(key) == candidate.get(key), f"Candidate {key} changed")
    require(original["sha256"].keys() == candidate["sha256"].keys(), "The district exports contain different products")
    for name, digest in original["sha256"].items():
        if name in {"district.json", "tracks.json", "track-fit.png"} or name.startswith("house-"):
            require(candidate["sha256"][name] == digest, f"Protected product {name} changed")
    for key in ("hamlet", "kitchenGarden", "hayMeadow", "charcoalWorkings"):
        require(original["scene"].get(key) == candidate["scene"].get(key), f"Protected scene product {key} changed")

    quarries = [site for site in original["sites"] if site["kind"] == "quarry"]
    require(quarries and len({site["id"] for site in quarries}) == len(quarries), "Missing or duplicate quarry sites")
    old, new = [load(directory, "terrain.json") for directory in (before, after)]
    outer, *holes = [np.asarray(ring) * CENTIMETRE for ring in old["ringsCm"]]
    region = shapely.Polygon(outer, holes)
    scene = ReviewMesh(before / "region.glb")
    water = shapely.STRtree(shapely.polygons(scene.triangles("Atlas water")[:, :, ::2]))
    routes = protected_routes(load(before, "tracks.json"), load(before, "district.json"), original["scene"])
    totals = checked_cuts(old, new, quarries, routes, region, water, depth)
    receipt = candidate["verification"]["quarryCuts"]
    by_id = {entry["id"]: entry for entry in receipt}
    require(by_id.keys() == totals.keys() and len(by_id) == len(receipt), "Quarry cut receipt has missing or duplicate sites")
    result = []
    for site_id, total in totals.items():
        require(total["changedSamples"] > 0, f"{site_id}: no visible cut in the exported terrain")
        for key, measured, tolerance in (
                ("maximumCutMetres", total["depth"], DEPTH_TOLERANCE + 0.0005),
                ("excavationM3", total["volume"], total["volumeTolerance"] + 0.05)):
            declared = by_id[site_id][key]
            # Allow the receipt's reported precision in addition to the terrain error.
            require(type(declared) in (int, float) and isfinite(declared) and declared > 0
                    and abs(declared - measured) <= tolerance,
                    f"{site_id}: measured {key} {measured:.3f} disagrees with receipt {declared}")
        result.append({"id": site_id, "changedSamples": total["changedSamples"],
                       "maximumCutMetres": round(total["depth"], 2), "excavationM3": round(total["volume"], 2)})
    grass = grass_changes(before, after, quarries)
    require(not grass["coverageTilesOutsideQuarryVicinity"], "Grass coverage changed outside the quarry vicinity")
    return {"quarries": result, "grassFieldChanges": grass}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("baseline", type=Path)
    parser.add_argument("candidate", type=Path)
    args = parser.parse_args()
    try:
        print(json.dumps(compare(args.baseline, args.candidate), indent=2))
    except (OSError, KeyError, TypeError, ValueError, struct.error, shapely.GEOSException) as error:
        parser.exit(1, f"r077 quarry comparison failed: {error}\n")


if __name__ == "__main__":
    main()
