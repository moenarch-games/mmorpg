"""Fit published Greyhaven conifers to existing roadside woodland stems."""

from collections import defaultdict, deque
import hashlib
import json
from pathlib import Path

import numpy as np


CONIFER_KIT = "greyhaven-pines.kit"
SPECIES = ("scots-pine", "scots-pine-windswept", "spruce")


def conifer_descriptor(public):
    """Read the released individuals and bound the rendered meshes at both levels."""
    bundle = Path(public) / "scenery" / CONIFER_KIT
    try:
        manifest = json.loads((bundle / "manifest.json").read_bytes())
    except FileNotFoundError as error:
        raise ValueError(f"Stage the Asset Tooling greyhaven-pines release under {bundle}") from error
    published = {(asset["key"], asset["variant"]): asset for asset in manifest["assets"]}
    attachments = [item for asset in manifest["assets"] for item in asset["attachments"]
                   if item["name"] == "greyhaven-pines-descriptor"]
    if len(attachments) != 1:
        raise ValueError("Expected one published Greyhaven pine descriptor")

    def read(entry, path):
        if entry["path"] != path:
            raise ValueError(f"Unexpected path in Greyhaven pine manifest: {path}")
        data = (bundle / path).read_bytes()
        if hashlib.sha256(data).hexdigest() != entry["sha256"]:
            raise ValueError(f"{path} differs from the Greyhaven pine manifest")
        return json.loads(data)

    attachment = attachments[0]
    descriptor = read(attachment, f"attachments/{attachment['sha256']}.json")
    frame = tuple(descriptor[field] for field in ("schema", "units", "up", "handedness", "origin"))
    if frame != ("greyhaven-pines-descriptor-v1", "metre", "+Y", "right", "trunk-foot"):
        raise ValueError("Unsupported Greyhaven pine descriptor")

    assets = {asset["key"]: asset for asset in descriptor["assets"]}
    specimens = {}
    for species in SPECIES:
        individuals = []
        for number in (1, 2, 3):
            key = f"{CONIFER_KIT}.{species}" + (f"-{number}" if number != 1 else "")
            asset = assets[key]
            if (asset["kind"], asset["individual"]) != (species, number):
                raise ValueError(f"Unexpected Greyhaven pine individual: {key}")
            bounds = [asset["bounds"]]
            for lod in ("default", "lod1"):
                doc = read(published[key, lod], f"scenes/{key}/{lod}.gltf")
                if (len(doc["meshes"]) != 1 or sum("mesh" in node for node in doc["nodes"]) != 1
                        or any({"matrix", "scale", "rotation", "translation"} & node.keys() for node in doc["nodes"])):
                    raise ValueError(f"Expected a single trunk-foot mesh in {key}/{lod}")
                bounds.extend(doc["accessors"][part["attributes"]["POSITION"]]
                              for part in doc["meshes"][0]["primitives"])
            extent = np.asarray([[box[end] for end in ("min", "max")] for box in bounds])
            radius = np.linalg.norm(np.max(np.abs(extent[:, :, [0, 2]]), axis=(0, 1)))
            if not np.isfinite(extent).all() or radius <= 0 or np.any(extent[:, 0] > extent[:, 1]):
                raise ValueError(f"Invalid Greyhaven pine bounds: {key}")
            individuals.append({"model": key, "crownRadius": float(radius + 0.01)})
        specimens[species] = individuals
    return specimens


def plan_conifers(surface, grid, rows, route_distance2, protected, dry_crowns, specimens, budget):
    """Rank upgrades on the existing canopy before applying local dressing exclusions."""
    if not len(rows):
        return {}
    values = np.asarray(rows)
    x, _, z, _, scales, *_ = values.T
    r, c, _, _ = surface.cell_position(x, z)
    mixed = grid["mask"] & (surface.cover == 1) & ~grid["water"] & ~grid["road"]
    rain = np.asarray(grid.get("rain", np.ones_like(surface.height)))
    moist = np.percentile(rain[mixed], 55)
    high = np.percentile(surface.height[mixed], 75)
    slope = grid["slope"][r, c]
    exposed = (slope >= 16) | ((surface.height[r, c] > high) & (rain[r, c] < moist))
    sheltered = rain[r, c] > moist
    species_ids = np.select([exposed, sheltered], [1, 2], default=0)
    habitats = ("Mixed slope", "Exposed slope", "Moist woodland")
    signatures = [hashlib.sha256(f"{px:.6f},{pz:.6f}".encode()).digest() for px, pz in zip(x, z)]
    distances = np.sqrt([route_distance2(px, pz) for px, pz in zip(x, z)])
    order = np.argsort(np.abs(distances - 14), kind="stable")
    eligible = defaultdict(deque)
    for i in order:
        species_id = species_ids[i]
        species = SPECIES[species_id]
        variants = specimens[species]
        for offset in range(len(variants)):
            variant = variants[(signatures[i][0] + offset) % len(variants)]
            radius = variant["crownRadius"] * scales[i]
            if distances[i] < radius + 3.2 or distances[i] > 22:
                continue
            if np.any(np.hypot(x[i] - protected[:, 0], z[i] - protected[:, 1]) < radius + protected[:, 2]):
                continue
            eligible[species_id].append((i, variant, radius))
            break
    if not eligible:
        return {}

    potential = {i: radius for entries in eligible.values() for i, _, radius in entries}
    indices = np.asarray(list(potential))
    valid = dry_crowns(x[indices], z[indices], np.asarray(list(potential.values())))
    safe = set(indices[valid])
    queues = [deque((i, variant, radius) for i, variant, radius in entries if i in safe)
              for _, entries in sorted(eligible.items())]
    choices = {}
    while len(choices) < budget and any(queues):
        for queue in queues:
            if not queue:
                continue
            i, variant, radius = queue.popleft()
            species_id = species_ids[i]
            lod = "default" if distances[i] <= 16 else "lod1"
            choices[x[i], z[i]] = {**variant, "species": SPECIES[species_id], "lod": lod,
                                   "habitat": habitats[species_id], "crownRadius": float(radius),
                                   "routeDistance": float(distances[i])}
            if len(choices) == budget:
                break
    return choices
