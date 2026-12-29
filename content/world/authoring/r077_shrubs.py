"""Consume finished Asset Tooling woodland bush models and select regional habitat."""

import hashlib
import json
from pathlib import Path

import numpy as np
import shapely


KIT = "woodland-bushes.kit"
SPECIES = ("bramble", "elder", "hawthorn", "hazel", "holly", "juniper")
SHRUB_WATER_REACH = 16
SHRUB_ALDER_REACH = 12
SHRUB_PATCH_REACH = 5.2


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


def streamside_candidates(alders, water, attempts, rng):
    """Sample round and elongated shrub pockets along the surveyed bank.

    Each pocket draws from a stream keyed by its alder's position, so gaining or
    losing one alder leaves every other pocket, and the pocket order, unchanged.
    Returns the alder roots, pocket centres, candidate positions and per-pocket
    draws: group size, and per candidate its scale, yaw, species roll and variant.
    """
    base = int(rng.integers(2**63))
    roots = np.asarray(list(alders), dtype=float).reshape(-1, 2)
    lines = shapely.shortest_line(shapely.points(roots), water)
    distance = shapely.length(lines)
    nearby = (distance > 0) & (distance <= SHRUB_WATER_REACH + SHRUB_ALDER_REACH)
    roots, lines, distance = roots[nearby], lines[nearby], distance[nearby]
    keys = [hashlib.sha256(f"streamside:{base}:{x},{z}".encode()).digest()
            for x, z in np.rint(roots * 100).astype(np.int64)]
    order = np.asarray(sorted(range(len(roots)), key=keys.__getitem__), dtype=int)
    roots, lines, distance = roots[order], lines[order], distance[order]
    shore = shapely.get_coordinates(shapely.get_point(lines, 1)).reshape(-1, 2)
    normal = (roots - shore) / distance[:, None]
    along = normal[:, ::-1] * [-1, 1]
    count = len(roots)
    offsets = np.empty((count, 2))
    angles, radial = np.empty((count, attempts)), np.empty((count, attempts))
    width, length = np.empty((count, 1)), np.empty((count, 1))
    draws = {"groupSizes": np.empty(count, dtype=int), "sizes": np.empty((count, attempts)),
             "yaws": np.empty((count, attempts)), "speciesRolls": np.empty((count, attempts)),
             "variants": np.empty((count, attempts), dtype=int)}
    for row, i in enumerate(order):
        pocket = np.random.default_rng(int.from_bytes(keys[i][:8], "little"))
        offsets[row] = pocket.uniform(-5, 2), pocket.uniform(-3, 3)
        angles[row] = pocket.uniform(-np.pi, np.pi, attempts)
        radial[row] = np.sqrt(pocket.random(attempts))
        width[row], length[row] = pocket.uniform(2.5, SHRUB_PATCH_REACH), pocket.uniform(3.5, SHRUB_PATCH_REACH)
        draws["groupSizes"][row] = pocket.integers(3, 7)
        draws["sizes"][row] = pocket.uniform(0.7, 1.15, attempts)
        draws["yaws"][row] = pocket.uniform(-np.pi, np.pi, attempts)
        draws["speciesRolls"][row] = pocket.uniform(0, 100, attempts)
        draws["variants"][row] = pocket.integers(1, 3, attempts)
    centers = roots + offsets[:, :1] * normal + offsets[:, 1:] * along
    candidates = centers[:, None, :] + (width * radial * np.cos(angles))[..., None] * normal[:, None, :]
    candidates += (length * radial * np.sin(angles))[..., None] * along[:, None, :]
    return roots, centers, candidates, draws


def shrub_habitat(surface, grid, stems, points, x, z, rng, *, streamside=False, rolls=None):
    """Choose one of two shapes with weights appropriate to the local habitat."""
    # Rows are ordered by precedence. Within each habitat, uncommon species still
    # occur in the mix so adjacent patches blend rather than meeting at hard edges.
    if streamside:
        habitat = np.full(len(points), 4)
    else:
        r, c, _, _ = surface.cell_position(x, z)
        rain = np.asarray(grid.get("rain", np.ones_like(surface.height)))
        woodland = grid["mask"] & np.isin(surface.cover, [1, 3, 4])
        dry, moist = np.percentile(rain[woodland], [30, 65]) if woodland.any() else (0, 0)
        slope = grid["slope"][r, c]
        neighbours = stems.query(points, predicate="dwithin", distance=9)[0]
        shade = np.bincount(neighbours, minlength=len(points))
        habitat = np.select([(slope >= 18) | (rain[r, c] < dry),
                             (surface.cover[r, c] == 4) | (rain[r, c] > moist),
                             shade >= 3], [0, 1, 2], default=3)
    weights = np.array([
        [12, 4, 25, 16, 8, 35],   # Rocky margin
        [23, 42, 3, 19, 11, 2],  # Damp understory
        [16, 11, 4, 32, 34, 3],  # Shaded understory
        [29, 10, 31, 19, 7, 4],  # Woodland edge
        [32, 34, 13, 17, 3, 1],  # Streamside bank
    ]).cumsum(axis=1)
    if rolls is None:
        species_rolls, variants = rng.uniform(0, 100, len(points)), rng.integers(1, 3, len(points))
    else:
        species_rolls, variants = rolls
    species = np.sum(np.asarray(species_rolls)[:, None] >= weights[habitat], axis=1)
    keys = [f"{KIT}.{SPECIES[kind]}-{variant}" for kind, variant in zip(species, variants)]
    labels = np.take(["Rocky margin", "Damp understory", "Shaded understory", "Woodland edge", "Streamside bank"], habitat)
    return keys, labels
