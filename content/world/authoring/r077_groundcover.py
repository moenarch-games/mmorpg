"""Native meadow profile and world-space fit for the published grass cards."""

from base64 import b64encode
from collections import defaultdict
from dataclasses import dataclass
import hashlib
import json
from math import hypot
from pathlib import Path

import numpy as np
import shapely

GRASS_MIXES = {
    "short": "grass-short", "tall": "grass-tall", "dry": "grass-dry", "clumps": "grass-clump",
}


@dataclass(frozen=True)
class GrassProfile:
    density: float = 1.0
    mix: str = "habitat"
    flowers_enabled: bool = True
    patch_scale: float = 1.0

    def __post_init__(self):
        if type(self.density) not in (int, float) or not 0 <= self.density <= 2:
            raise ValueError("Grass density must be finite and between 0 and 2")
        if self.mix not in ("habitat", *GRASS_MIXES):
            raise ValueError("Unknown meadow grass mix")
        if type(self.flowers_enabled) is not bool:
            raise ValueError("Flowers enabled must be boolean")
        if type(self.patch_scale) not in (int, float) or not 0.5 <= self.patch_scale <= 1.5:
            raise ValueError("Grass patch scale must be finite and between 0.5 and 1.5")

    def probability(self, weight):
        if self.density <= 1:
            return weight * self.density
        # Open more sparse pockets as density increases. A uniform multiplier would
        # cancel out when the existing selector thins the whole field to its cap.
        return 1 - (1 - min(weight, 1)) ** self.density

    def quota(self, limit):
        # The default field already reaches the cap. A lower density must thin
        # the visible population even when the candidate field is still full.
        return min(limit, round(limit * self.density))


def published_patch_radii(public):
    """Read a conservative rotation-independent horizontal bound from the selected producer bundle."""
    if public is None:
        raise ValueError("Scaling meadow patches requires the published meadow descriptor")
    kit = (Path(public) / "scenery" / "greyhaven-meadow.kit").resolve()
    manifest = json.loads((kit / "manifest.json").read_text())
    metadata = next((attachment for asset in manifest["assets"] for attachment in asset["attachments"]
                     if attachment["name"] == "greyhaven-meadow-descriptor"), None)
    if metadata is None:
        raise ValueError("Published meadow bundle lacks its footprint descriptor")
    source = (kit / metadata["path"]).resolve()
    if not source.is_relative_to(kit):
        raise ValueError("Meadow footprint descriptor leaves its published bundle")
    payload = source.read_bytes()
    if hashlib.sha256(payload).hexdigest() != metadata["sha256"]:
        raise ValueError("Meadow footprint descriptor differs from the published manifest")
    radii = {}
    for asset in json.loads(payload)["assets"]:
        bounds = asset["bounds"]
        x, z = (max(abs(bounds["min"][axis]), abs(bounds["max"][axis])) for axis in (0, 2))
        radii[asset["key"]] = hypot(x, z)
    return radii


def fit_scaled_patches(surface, habitat, patches, radii, scale):
    """Test the complete published patch envelope against the habitat and localized slopes."""
    if not patches:
        return patches
    centres = np.asarray([row["position"][::2] for row in patches]) / 100
    extent = np.asarray([radii[row["asset"]] * row["scale"][0] / 1000 * scale for row in patches])
    points = shapely.points(centres)
    inside = shapely.covers(habitat, points) & (shapely.distance(habitat.boundary, points) >= extent)
    angles = np.arange(8) * (np.pi / 4)
    directions = np.c_[np.sin(angles), np.cos(angles)]
    origin = surface.height_at(*centres.T)
    for fraction in (0.5, 1.0):
        distance = extent * fraction
        probe = centres[:, None, :] + directions[None, :, :] * distance[:, None, None]
        height = surface.height_at(probe[:, :, 0], probe[:, :, 1])
        inside &= np.all(abs(height - origin[:, None]) <= distance[:, None] * 0.24, axis=1)
    return [patch for patch, clear in zip(patches, inside) if clear]


# Same channel order, reach, and gain as mmorpg_presentation::grass. The
# authoring surface is regional, so its fine lattice is sampled from Surface.
FIELD_SPECIES = ("short", "tall", "clump", "dry")
CARD_REACH = (1.35, 1.25, 0.85, 1.3)
CARD_GAIN = 0.9
FIELD_SUBDIVISIONS = 20


def terrain_grass_field(surface, ground, grass, profile):
    """Project authored meadow densities with Greyhaven's card-to-field kernel."""
    # Group refined cells into ordinary 10 m tiles without losing their aligned edges.
    size = 2 * surface.cell
    step = size / FIELD_SUBDIVISIONS
    local = np.arange(FIELD_SUBDIVISIONS + 1) * step
    by_tile = defaultdict(list)
    counts = {}
    for channel, species in enumerate(FIELD_SPECIES):
        rows = grass.get("greyhaven-meadow.kit.grass-" + species, ())
        if rows:
            counts[species] = len(rows)
        for x, _, z, _, scale, *_ in rows:
            reach = CARD_REACH[channel] * scale
            min_x, max_x = np.floor((np.array([x - reach, x + reach]) - surface.x0) / size).astype(int)
            min_z, max_z = np.floor((np.array([z - reach, z + reach]) - surface.z0) / size).astype(int)
            for tz in range(min_z, max_z + 1):
                for tx in range(min_x, max_x + 1):
                    by_tile[tz, tx].append((channel, x, z, reach))

    # Blades may be emitted anywhere in an incident lattice triangle, even
    # when only one vertex has coverage. Reserve its maximum horizontal span.
    safe = ground.buffer(-step * np.sqrt(2))
    shapely.prepare(safe)
    tiles = []
    for (tz, tx), patches in sorted(by_tile.items()):
        x0, z0 = surface.x0 + tx * size, surface.z0 + tz * size
        x, z = np.meshgrid(x0 + local, z0 + local)
        coverage = np.zeros((*x.shape, len(FIELD_SPECIES)))
        for channel, px, pz, reach in patches:
            d2 = ((x - px) ** 2 + (z - pz) ** 2) / reach ** 2
            coverage[..., channel] += CARD_GAIN * np.maximum(0, 1 - d2) ** 2
        valid = shapely.contains_xy(safe, x, z)
        dx = surface.height_at(x + step, z) - surface.height_at(x - step, z)
        dz = surface.height_at(x, z + step) - surface.height_at(x, z - step)
        valid &= np.hypot(dx, dz) < 0.24 * (2 * step)
        coverage *= valid[..., None] * max(1, profile.density)
        packed = np.floor(np.minimum(coverage, 1) * 255 + 0.5).astype(np.uint8)
        if np.any(packed):
            height = np.asarray(surface.height_at(x, z), dtype="<f4")
            tiles.append({"x": x0, "z": z0, "size": size, "samples": len(local),
                          "heights": b64encode(height.tobytes()).decode("ascii"),
                          "coverage": b64encode(packed.tobytes()).decode("ascii")})
    return {"version": 1, "species": list(FIELD_SPECIES), "patchScale": profile.patch_scale, "tiles": tiles}, counts
