# /// script
# requires-python = ">=3.11"
# dependencies = ["numpy>=2", "shapely>=2.1,<3"]
# ///
"""Compare independently saved R077 bakes with hillside grass off and on."""

import argparse
from base64 import b64decode
import hashlib
import json
from pathlib import Path

import numpy as np
import shapely

from r077_parameters import MAX_WOODLAND_GRASS_GRADE, WOODLAND_GRASS_REACH


SPECIES = ("short", "tall", "clump", "dry")
STEP = 0.5
SAMPLES = 21
TILE_SPAN = SAMPLES - 1
XY_TOLERANCE = 1e-6


def load(directory, name):
    return json.loads((directory / name).read_text())


def verify_manifest(directory, report):
    manifest = report["sha256"]
    required = {"terrain.json", "tracks.json", "district.json", "grass-field.json", "region.glb"}
    if not required <= manifest.keys():
        raise ValueError(f"{directory} is missing required candidate digests")
    for house in report.get("houseOutputs", []):
        for name in (house["glb"], house["recipe"]):
            if name not in manifest or house["sha256"].get(name) != manifest[name]:
                raise ValueError(f"{directory} has an inconsistent house manifest entry: {name}")
    for name, digest in manifest.items():
        if Path(name).name != name or name in {"", ".", ".."}:
            raise ValueError(f"{directory} has an invalid manifest entry: {name}")
        with (directory / name).open("rb") as file:
            if hashlib.file_digest(file, "sha256").hexdigest() != digest:
                raise ValueError(f"{directory / name} differs from its manifest digest")


def settings(report):
    parameters = report["parameters"].copy()
    groundcover = parameters.pop("groundcover", {}).copy()
    hillside = groundcover.pop("hillsideGrassCover", 0)
    return (report["atlasSource"], report["seeds"], parameters, groundcover), hillside


def source_counts(report, field):
    scene = report["scene"]
    populations = {}
    for key in ("meadowSamplesBySpecies", "woodlandSamplesBySpecies", "hillsideSamplesBySpecies",
                "grassSamplesBySpecies"):
        counts = scene.get(key, {})
        if set(counts) - set(SPECIES) or any(type(n) is not int or n <= 0 for n in counts.values()):
            raise ValueError(f"Invalid source counts in {key}")
        if key != "grassSamplesBySpecies" and counts != field.get(key, {}):
            raise ValueError(f"Grass field disagrees with the receipt in {key}")
        populations[key] = counts
    total = populations.pop("grassSamplesBySpecies")
    hillside = populations.pop("hillsideSamplesBySpecies")
    remaining = {species: total.get(species, 0) - hillside.get(species, 0) for species in SPECIES}
    if any(n < sum(counts.get(species, 0) for counts in populations.values())
           for species, n in remaining.items()):
        raise ValueError("Source populations exceed their total")
    return (remaining, populations, scene["vergePatchesByAsset"]), hillside


def coverage_tiles(field, origin, shape):
    if field["version"] != 1 or field["species"] != list(SPECIES):
        raise ValueError("Unexpected grass field format")
    tiles = {}
    for tile in field["tiles"]:
        location = (np.array([tile["x"], tile["z"]]) - origin) / STEP
        x, z = np.rint(location).astype(int)
        if (tile["size"] != TILE_SPAN * STEP or tile["samples"] != SAMPLES or (x, z) in tiles
                or not np.allclose(location, (x, z), atol=XY_TOLERANCE, rtol=0)
                or x % TILE_SPAN or z % TILE_SPAN or not (0 <= x < shape[0] and 0 <= z < shape[1])):
            raise ValueError("Unexpected position or dimensions for grass tile")
        cover = np.frombuffer(b64decode(tile["coverage"], validate=True), dtype=np.uint8)
        cover = cover.reshape(SAMPLES, SAMPLES, len(SPECIES))
        if not cover.any():
            raise ValueError("Empty grass tile")
        tiles[x, z] = cover

    for (x, z), cover in tiles.items():
        for key, edge, opposite in [((x - TILE_SPAN, z), cover[:, 0], np.s_[:, -1]),
                                    ((x + TILE_SPAN, z), cover[:, -1], np.s_[:, 0]),
                                    ((x, z - TILE_SPAN), cover[0], np.s_[-1]),
                                    ((x, z + TILE_SPAN), cover[-1], np.s_[0])]:
            neighbour = tiles.get(key)
            if np.any(edge != (neighbour[opposite] if neighbour is not None else 0)):
                raise ValueError("Grass coverage differs across a tile edge")
    return tiles


def changed_samples(before, after):
    changed, newly_active = set(), set()
    for x, z in sorted(before.keys() | after.keys()):
        old = before.get((x, z), 0)
        new = after.get((x, z), 0)
        if np.any(new < old):
            raise ValueError(f"Grass coverage decreased at tile {(x, z)}")
        increased = np.any(new > old, axis=-1)
        rows, cols = np.where(increased)
        changed.update(zip(x + cols, z + rows))
        rows, cols = np.where(increased & ~np.any(old, axis=-1))
        newly_active.update(zip(x + cols, z + rows))
    return np.array(sorted(changed), dtype=int).reshape(-1, 2), newly_active


def route_distances(district, tracks, points):
    cave = district["cave"]
    paths = [*tracks, cave["path"], cave["summitPath"]]
    segments = []
    for path in paths:
        if len(path) >= 2:
            xz = np.asarray(path)[:, [0, 2]]
            segments.append(np.stack((xz[:-1], xz[1:]), axis=1))
    index = shapely.STRtree(shapely.linestrings(np.concatenate(segments)))
    (rows, _), distance = index.query_nearest(shapely.points(points), all_matches=False, return_distance=True)
    distances = np.empty(len(points))
    distances[rows] = distance
    return distances


def fan_grades(terrain, step, points):
    """Measure all four triangle normals in each affected terrain cell."""
    centres = np.asarray(terrain["heights"]) / 100
    corners = np.asarray(terrain["cornerHeights"]) / 100
    cells = np.floor(points * STEP / step).astype(int)
    cols, rows = cells.T
    if np.any(cols >= centres.shape[1]) or np.any(rows >= centres.shape[0]):
        raise ValueError("Changed sample lies outside the terrain grid")
    heights = np.stack((corners[rows, cols], corners[rows, cols + 1],
                        corners[rows + 1, cols + 1], corners[rows + 1, cols]), axis=1)
    # Centre-to-corner vectors in the X/Y/Z frame, ordered around the cell.
    offsets = step / 2 * np.array([[-1, 0, -1], [1, 0, -1], [1, 0, 1], [-1, 0, 1]])
    spokes = np.broadcast_to(offsets, (len(points), 4, 3)).copy()
    spokes[:, :, 1] = heights - centres[rows, cols, None]
    normals = np.cross(spokes, np.roll(spokes, -1, axis=1))
    return np.max(np.hypot(normals[:, :, 0], normals[:, :, 2]) / abs(normals[:, :, 1]), axis=1)


def compare(baseline, candidate):
    old_report = load(baseline, "candidate.json")
    new_report = load(candidate, "candidate.json")
    verify_manifest(baseline, old_report)
    verify_manifest(candidate, new_report)
    old_settings, old_cover = settings(old_report)
    new_settings, new_cover = settings(new_report)
    if old_settings != new_settings or old_cover != 0 or type(new_cover) is not int or not 1 <= new_cover <= 100:
        raise ValueError("Expected identical bake inputs with hillside grass off in the baseline and on in the candidate")

    fixed = {"terrain.json", "tracks.json", "district.json"}
    old_hashes, new_hashes = old_report["sha256"], new_report["sha256"]
    fixed.update(name for name in old_hashes.keys() | new_hashes.keys() if name.startswith("house-"))
    for name in sorted(fixed):
        if old_hashes.get(name) != new_hashes.get(name):
            raise ValueError(f"{name} changed with hillside grass")

    old_field = load(baseline, "grass-field.json")
    new_field = load(candidate, "grass-field.json")
    old_sources, old_hillside = source_counts(old_report, old_field)
    new_sources, new_hillside = source_counts(new_report, new_field)
    if old_sources != new_sources or old_hillside or not new_hillside:
        raise ValueError("Expected hillside sources to be the only source population change")
    if old_field["patchScale"] != new_field["patchScale"]:
        raise ValueError("Grass field patch scale changed with hillside grass")

    terrain = load(candidate, "terrain.json")["terrain"]
    step = terrain["step"] / 100
    origin = np.asarray(terrain["origin"]) / 100 - step / 2
    shape = np.array([terrain["columns"], terrain["rows"]]) * step / STEP
    old_tiles = coverage_tiles(old_field, origin, shape)
    new_tiles = coverage_tiles(new_field, origin, shape)
    points, newly_active = changed_samples(old_tiles, new_tiles)
    if not newly_active:
        raise ValueError("Hillside grass produced no newly active lattice points")
    distances = route_distances(load(candidate, "district.json"), load(candidate, "tracks.json"), origin + points * STEP)
    if np.any(distances <= WOODLAND_GRASS_REACH + XY_TOLERANCE):
        raise ValueError("Grass coverage changed inside or on the route corridor")
    grades = fan_grades(terrain, step, points)
    # Height rounding contributes up to 1 cm on an edge difference and 2 cm
    # on the perpendicular centre-to-edge derivative.
    if np.any(grades > MAX_WOODLAND_GRASS_GRADE + np.sqrt(5) * 0.01 / step):
        raise ValueError("New coverage lies on terrain steeper than the hillside grade limit")
    added_distances = distances[np.fromiter((tuple(point) in newly_active for point in points), dtype=bool)]
    bands = np.histogram(added_distances, bins=[WOODLAND_GRASS_REACH, 60, 120, np.inf])[0]
    return {
        "addedLatticePoints": len(newly_active),
        "changedLatticePoints": len(points),
        "addedLatticePointsByDistanceMetres": dict(zip(("30–60", "60–120", "120+"), map(int, bands))),
        "minimumChangedDistanceMetres": float(distances.min()),
        "maximumChangedDistanceMetres": float(distances.max()),
        "maximumChangedFanGrade": float(grades.max()),
        "addedTiles": len(new_tiles.keys() - old_tiles.keys()),
        "hillsideSamplesBySpecies": new_hillside,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("baseline", type=Path, help="Candidate directory with zero hillside grass")
    parser.add_argument("candidate", type=Path, help="Candidate directory with hillside grass enabled")
    args = parser.parse_args()
    try:
        print(json.dumps(compare(args.baseline, args.candidate), indent=2, ensure_ascii=False))
    except (OSError, KeyError, ValueError) as error:
        parser.exit(1, f"{error}\n")


if __name__ == "__main__":
    main()
