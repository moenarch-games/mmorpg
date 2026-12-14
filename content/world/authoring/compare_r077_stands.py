# /// script
# requires-python = ">=3.11"
# dependencies = ["numpy>=2", "shapely>=2.1,<3"]
# ///
"""Measure woodland stand variation between two independently baked R077 exports."""

import argparse
from collections import Counter
import json
from pathlib import Path
import struct

import numpy as np
import shapely

from check_r077_district import require
from compare_r077_canopy import canopy
from compare_r077_quarry_cuts import verified_manifest


# JSON placement roots and the batched float32 instance transforms have different precision.
POSITION_TOLERANCE = 0.002
SCALE_TOLERANCE = 0.0003
# Near neighbours should show much more similar changes than trees across a stand.
DISTANCE_BANDS = (0, 25, 75, 150)


def stand_settings(report):
    parameters = report["parameters"].copy()
    strength = parameters.pop("standVariation", 0)
    require(type(strength) is int and 0 <= strength <= 100, "Invalid stand variation strength")
    return parameters, strength


def plant_points(transforms):
    return shapely.points(transforms[:, 0, 3], transforms[:, 2, 3])


def unique_matches(reference, queries):
    rows, matches = reference.query(queries, predicate="dwithin", distance=POSITION_TOLERANCE)
    require(len(rows) == len(queries) and len(np.unique(rows)) == len(rows)
            and len(np.unique(matches)) == len(matches), "A stem is missing or duplicated within 2 mm")
    aligned = np.empty(len(queries), dtype=np.intp)
    aligned[rows] = matches
    return aligned


def protected_receipts(report):
    scene = report["scene"]
    broadleaves = [entry for entry in scene["grownTrees"] if "woodlandLod" not in entry]
    return sorted([*broadleaves, *scene.get("grownConifers", ())], key=lambda entry: entry["position"])


def protected_stems(groups, receipts, reference):
    reasons = np.full(len(groups), "", dtype="<U32")
    reasons[np.char.startswith(groups, "Old-growth ")] = "old growth"
    reasons[np.char.startswith(groups, "Supplemental ")] = "supplemental"
    reasons[groups == "Coppice broadleaf"] = "coppice"
    reasons[groups == "Wet woodland broadleaf"] = "wet woodland"
    if receipts:
        points = shapely.points(np.asarray([entry["position"] for entry in receipts])[:, ::2])
        reasons[unique_matches(reference, points)] = "designated grown"
    return reasons


def spatial_changes(points, height_ratio):
    # A missing stem has no height ratio. Measure thinning and retained size separately.
    i, j = shapely.STRtree(points).query(points, predicate="dwithin", distance=DISTANCE_BANDS[-1])
    unique = i < j
    i, j = i[unique], j[unique]
    distance = shapely.distance(points[i], points[j])
    both_kept = np.isfinite(height_ratio[i]) & np.isfinite(height_ratio[j])
    one_removed = np.isfinite(height_ratio[i]) != np.isfinite(height_ratio[j])
    bands = {}
    for low, high in zip(DISTANCE_BANDS, DISTANCE_BANDS[1:]):
        in_band = (distance >= low) & (distance < high)
        retained = in_band & both_kept
        require(in_band.any() and retained.any(), f"No comparable stem pairs in the {low}–{high} m band")
        bands[f"{low}–{high}"] = {
            "stemPairs": int(in_band.sum()),
            "retainedStemPairs": int(retained.sum()),
            "meanHeightRatioDifference": float(np.mean(abs(height_ratio[i[retained]] - height_ratio[j[retained]]))),
            "oneStemRemovedFraction": float(one_removed[in_band].mean()),
        }
    return bands


def compare(before, after, public):
    original, candidate = [verified_manifest(directory) for directory in (before, after)]
    previous_settings, old_strength = stand_settings(original)
    current_settings, new_strength = stand_settings(candidate)
    require(previous_settings == current_settings and old_strength == 0 and new_strength == 100,
            "Expected identical settings except for stand variation 0 → 100")
    for key in ("atlasSource", "seeds", "sites", "connections", "district", "houseOutputs"):
        require(original[key] == candidate[key], f"Candidate {key} changed")
    require(original["sha256"].keys() == candidate["sha256"].keys(), "The district exports contain different products")
    for name, digest in original["sha256"].items():
        if name not in {"region.glb", "grass-field.json"}:
            require(candidate["sha256"][name] == digest, f"Protected product {name} changed")

    old, old_models, old_triangles, old_groups = canopy(before, public, include_groups=True)
    new, new_models, new_triangles, new_groups = canopy(after, public, include_groups=True)
    require(len(old) > 0 and len(new) > 0, "Both exports must contain trees")
    require(len(old) == original["scene"]["treeInstances"] and len(new) == candidate["scene"]["treeInstances"],
            "The public tree batches disagree with the reported tree counts")
    points = plant_points(old)
    reference = shapely.STRtree(points)
    matched = unique_matches(reference, plant_points(new))
    require(np.allclose(old[matched, :3, 3], new[:, :3, 3], atol=POSITION_TOLERANCE, rtol=0), "A kept stem moved")
    require(np.array_equal(old_models[matched], new_models) and np.array_equal(old_groups[matched], new_groups),
            "A kept stem changed its model, LOD or tree group")

    receipts = protected_receipts(original)
    require(receipts == protected_receipts(candidate), "A designated grown tree receipt changed")
    protected = protected_stems(old_groups, receipts, reference)
    kept = np.zeros(len(old), dtype=bool)
    kept[matched] = True
    require(np.all(kept[protected != ""]), "A protected stem was removed")

    old_basis, new_basis = old[matched, :3, :3], new[:, :3, :3]
    old_scale, new_scale = [np.linalg.norm(basis, axis=1) for basis in (old_basis, new_basis)]
    require(np.all(old_scale > 0) and np.all(new_scale > 0), "A tree has a degenerate scale")
    ratios = new_scale / old_scale
    height_ratio = ratios[:, 1]
    require(np.allclose(old_basis / old_scale[:, None, :], new_basis / new_scale[:, None, :],
                        atol=SCALE_TOLERANCE, rtol=0), "A kept stem rotated")
    require(np.allclose(ratios, height_ratio[:, None], atol=SCALE_TOLERANCE, rtol=0),
            "A kept stem was scaled unevenly")
    require(np.all(height_ratio <= 1 + SCALE_TOLERANCE), "A kept stem grew beyond its baseline scale")
    shrunk = height_ratio < 1 - SCALE_TOLERANCE
    require(not np.any(shrunk & (protected[matched] != "")), "A protected stem shrank")
    removed = int((~kept).sum())
    smaller = int(np.count_nonzero(height_ratio <= 0.90))
    receipt = candidate["scene"]["woodlandStands"]
    require(type(receipt["removedStems"]) is int and receipt["removedStems"] == removed,
            "The woodland stand receipt disagrees with the number of removed stems")
    declared_smaller = receipt["treesAtLeastTenPercentSmaller"]
    require(type(declared_smaller) is int
            and np.count_nonzero(height_ratio <= 0.90 - SCALE_TOLERANCE) <= declared_smaller
            <= np.count_nonzero(height_ratio <= 0.90 + SCALE_TOLERANCE),
            "The woodland stand receipt disagrees with the number of trees at least ten percent smaller")

    ordinary = protected == ""
    ordinary_ratios = np.full(len(old), np.nan)
    ordinary_ratios[matched] = np.where(shrunk, height_ratio, 1)
    kept_at_baseline = ~shrunk & ordinary[matched]
    require(removed and smaller and kept_at_baseline.any(),
            "Expected thinning, smaller young trees and ordinary trees at baseline scale")
    bands = spatial_changes(points[ordinary], ordinary_ratios[ordinary])
    near, far = next(iter(bands.values())), next(reversed(bands.values()))
    require(near["meanHeightRatioDifference"] < far["meanHeightRatioDifference"],
            "Close retained stems have no greater size coherence than distant stems")

    return {
        "baselineStems": len(old),
        "candidateStems": len(new),
        "removedStems": removed,
        "shrunkStems": int(shrunk.sum()),
        "treesAtLeastTenPercentSmaller": smaller,
        "ordinaryStemsAtBaselineScale": int(kept_at_baseline.sum()),
        "protectedStemsByGroup": dict(Counter(protected[~ordinary])),
        "minimumRetainedHeightRatio": float(height_ratio.min()),
        "ordinaryStemPairsByDistanceMetres": bands,
        "instancedTreeTrianglesBeforeCulling": {"baseline": old_triangles, "candidate": new_triangles},
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("baseline", type=Path, help="Candidate directory with stand variation set to 0")
    parser.add_argument("candidate", type=Path, help="Candidate directory with stand variation set to 100")
    parser.add_argument("--public", type=Path, required=True, help="Staged producer assets used by both districts")
    args = parser.parse_args()
    try:
        print(json.dumps(compare(args.baseline, args.candidate, args.public), indent=2, ensure_ascii=False))
    except (OSError, KeyError, TypeError, ValueError, struct.error, shapely.GEOSException) as error:
        parser.exit(1, f"r077 stand comparison failed: {error}\n")


if __name__ == "__main__":
    main()
