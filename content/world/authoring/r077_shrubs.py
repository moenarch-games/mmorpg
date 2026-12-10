"""Consume finished Asset Tooling woodland bush models and select regional habitat."""

import hashlib
import json
from pathlib import Path

import numpy as np


KIT = "woodland-bushes.kit"
SPECIES = ("bramble", "elder", "hawthorn", "hazel", "holly", "juniper")


def woodland_bush_radii(public):
    """Bound both rendered LODs, including the enlarged leaf cards in lod1."""
    bundle = Path(public) / "scenery" / KIT
    manifest = json.loads((bundle / "manifest.json").read_bytes())
    published = {(item["key"], item["variant"]): item for item in manifest["assets"]}
    attachments = [item for asset in manifest["assets"] for item in asset["attachments"]
                   if item["name"] == "woodland-bushes-descriptor"]
    if len(attachments) != 1:
        raise ValueError("Expected one published woodland bush descriptor")

    def read(entry, path):
        data = (bundle / path).read_bytes()
        if entry["path"] != path or hashlib.sha256(data).hexdigest() != entry["sha256"]:
            raise ValueError(f"{path} differs from the woodland bush manifest")
        return json.loads(data)

    path = f"attachments/{attachments[0]['sha256']}.json"
    descriptor = read(attachments[0], path)
    if (descriptor["schema"], descriptor["units"], descriptor["up"], descriptor["handedness"],
            descriptor["origin"]) != ("woodland-bushes-descriptor-v1", "metre", "+Y", "right", "footprint-base-center"):
        raise ValueError("Unsupported woodland bush descriptor")
    assets = {asset["key"]: asset for asset in descriptor["assets"]}
    expected = {f"{KIT}.{species}-{shape}": species for species in SPECIES for shape in (1, 2)}
    if assets.keys() != expected.keys() or len(assets) != len(descriptor["assets"]):
        raise ValueError("Unexpected woodland bush species or shapes")

    radii = {}
    for key, species in sorted(expected.items()):
        asset = assets[key]
        if asset["kind"] != species or asset["collision"] != "none":
            raise ValueError(f"Unexpected woodland bush semantics for {key}")
        bounds = [asset["bounds"]]
        for lod in ("default", "lod1"):
            doc = read(published[key, lod], f"scenes/{key}/{lod}.gltf")
            if (len(doc["meshes"]) != 1 or sum("mesh" in node for node in doc["nodes"]) != 1
                    or any({"matrix", "scale", "rotation", "translation"} & node.keys() for node in doc["nodes"])):
                raise ValueError(f"Expected a single footprint-centred mesh in {key}/{lod}")
            bounds.extend(doc["accessors"][part["attributes"]["POSITION"]] for part in doc["meshes"][0]["primitives"])
        x, z = (max(abs(box[end][axis]) for box in bounds for end in ("min", "max")) for axis in (0, 2))
        radius = np.hypot(x, z)
        if not np.isfinite(radius) or radius <= 0:
            raise ValueError(f"Invalid woodland bush bounds for {key}")
        radii[key] = float(radius + 0.01)
    return radii


def shrub_habitat(surface, grid, stems, points, x, z, rng):
    """Choose one of two shapes with weights appropriate to the local habitat."""
    r, c, _, _ = surface.cell_position(x, z)
    rain = np.asarray(grid.get("rain", np.ones_like(surface.height)))
    woodland = grid["mask"] & np.isin(surface.cover, [1, 3, 4])
    dry, moist = np.percentile(rain[woodland], [30, 65]) if woodland.any() else (0, 0)
    slope = grid["slope"][r, c]
    neighbours = stems.query(points, predicate="dwithin", distance=9)[0]
    shade = np.bincount(neighbours, minlength=len(points))
    # Rows are ordered by precedence. Within each habitat, uncommon species still
    # occur in the mix so adjacent patches blend rather than meeting at hard edges.
    habitat = np.select([(slope >= 18) | (rain[r, c] < dry),
                         (surface.cover[r, c] == 4) | (rain[r, c] > moist),
                         shade >= 3], [0, 1, 2], default=3)
    weights = np.array([
        [12, 4, 25, 16, 8, 35],   # Rocky margin
        [23, 42, 3, 19, 11, 2],  # Damp understory
        [16, 11, 4, 32, 34, 3],  # Shaded understory
        [29, 10, 31, 19, 7, 4],  # Woodland edge
    ]).cumsum(axis=1)
    species = np.sum(rng.uniform(0, 100, (len(points), 1)) >= weights[habitat], axis=1)
    variants = rng.integers(1, 3, len(points))
    keys = [f"{KIT}.{SPECIES[kind]}-{variant}" for kind, variant in zip(species, variants)]
    labels = np.take(["Rocky margin", "Damp understory", "Shaded understory", "Woodland edge"], habitat)
    return keys, labels
