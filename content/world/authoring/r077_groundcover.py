"""Native meadow profile and world-space fit for the published grass cards."""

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
