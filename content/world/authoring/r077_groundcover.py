"""Native meadow profile and world-space fit for the published grass cards."""

from base64 import b64encode
from dataclasses import dataclass
import hashlib
import json
from math import hypot
from pathlib import Path
from struct import unpack_from
import subprocess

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
    woodland_cover: int = 0
    hillside_cover: int = 0
    ground_ecology: int = 0

    def __post_init__(self):
        if type(self.density) not in (int, float) or not 0 <= self.density <= 2:
            raise ValueError("Grass density must be finite and between 0 and 2")
        if self.mix not in ("habitat", *GRASS_MIXES):
            raise ValueError("Unknown meadow grass mix")
        if type(self.flowers_enabled) is not bool:
            raise ValueError("Flowers enabled must be boolean")
        if type(self.patch_scale) not in (int, float) or not 0.5 <= self.patch_scale <= 1.5:
            raise ValueError("Grass patch scale must be finite and between 0.5 and 1.5")
        if type(self.woodland_cover) is not int or not 0 <= self.woodland_cover <= 100:
            raise ValueError("Woodland grass cover must be an integer from 0 to 100")
        if type(self.hillside_cover) is not int or not 0 <= self.hillside_cover <= 100:
            raise ValueError("Hillside grass cover must be an integer from 0 to 100")
        if type(self.ground_ecology) is not int or not 0 <= self.ground_ecology <= 100:
            raise ValueError("Ground ecology must be an integer from 0 to 100")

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


# Renderer coverage channel order. The production projector owns species
# influence, while the regional Surface resolves its heights and exclusions.
FIELD_SPECIES = ("short", "tall", "clump", "dry")
FIELD_SUBDIVISIONS = 20


def project_grass(surface, size, samples, cards, gain):
    """Run the presentation library's authoring example once for the candidate."""
    if not cards:
        return
    root = Path(__file__).resolve().parents[3]
    payload = json.dumps({"origin": [surface.x0, surface.z0], "size": size,
                          "samples": samples, "gain": gain, "cards": cards}, allow_nan=False)
    result = subprocess.run(
        ["cargo", "run", "--quiet", "--locked", "-p", "mmorpg-presentation", "--example", "project-grass-field"],
        cwd=root, input=payload.encode("utf-8"), stdout=subprocess.PIPE, check=True,
    )
    tile_bytes = 8 + samples * samples * len(FIELD_SPECIES)
    if len(result.stdout) % tile_bytes:
        raise ValueError("Invalid grass tile output from the presentation projector")
    for offset in range(0, len(result.stdout), tile_bytes):
        tx, tz = unpack_from("<ii", result.stdout, offset)
        tile = np.frombuffer(result.stdout, offset=offset + 8, count=tile_bytes - 8, dtype=np.uint8)
        yield tx, tz, tile.reshape(samples, samples, len(FIELD_SPECIES)).copy()


def _coverage_tiles(surface, ground, grass, size, local, density, *, verge_slope_limit=False):
    """Project and mask one population before it can affect other habitats."""
    counts, cards = {}, []
    for species in FIELD_SPECIES:
        asset = "greyhaven-meadow.kit.grass-" + species
        rows = grass.get(asset, ())
        if rows:
            counts[species] = len(rows)
        cards.extend((asset, x, z, scale) for x, _, z, _, scale, *_ in rows)

    # Blades may be emitted anywhere in an incident lattice triangle, even
    # when only one vertex has coverage. Reserve its maximum horizontal span.
    step = local[1] - local[0]
    safe = ground.buffer(-step * np.sqrt(2))
    shapely.prepare(safe)
    tiles = {}
    for tx, tz, packed in project_grass(surface, size, len(local), cards, max(1, density)):
        x0, z0 = surface.x0 + tx * size, surface.z0 + tz * size
        x, z = np.meshgrid(x0 + local, z0 + local)
        valid = shapely.contains_xy(safe, x, z)
        if verge_slope_limit:
            dx = surface.height_at(x + step, z) - surface.height_at(x - step, z)
            dz = surface.height_at(x, z + step) - surface.height_at(x, z - step)
            valid &= np.hypot(dx, dz) < 0.24 * (2 * step)
        packed[~valid] = 0
        if np.any(packed):
            tiles[tz, tx] = packed
    return tiles, counts


def terrain_grass_field(surface, ground, grass, profile, *, woodland=None, hillside=None):
    """Encode each masked population on one shared terrain lattice."""
    # Group refined cells into ordinary 10 m tiles without losing their aligned edges.
    size = 2 * surface.cell
    step = size / FIELD_SUBDIVISIONS
    samples = FIELD_SUBDIVISIONS + 1
    local = np.arange(samples) * step
    coverage, counts = _coverage_tiles(surface, ground, grass, size, local, profile.density, verge_slope_limit=True)
    field = {"version": 1, "species": list(FIELD_SPECIES), "patchScale": float(profile.patch_scale), "tiles": []}
    for kind, population in (("woodland", woodland), ("hillside", hillside)):
        if population is None:
            continue
        plants, habitat = population
        # Both habitats have already been clipped to supported terrain triangles.
        layer, layer_counts = _coverage_tiles(surface, habitat, plants, size, local, profile.density)
        field[f"{kind}SamplesBySpecies"] = layer_counts
        for species, count in layer_counts.items():
            counts[species] = counts.get(species, 0) + count
        for index, tile in layer.items():
            coverage[index] = np.maximum(coverage[index], tile) if index in coverage else tile
    for (tz, tx), packed in sorted(coverage.items()):
        x0, z0 = surface.x0 + tx * size, surface.z0 + tz * size
        x, z = np.meshgrid(x0 + local, z0 + local)
        height = np.asarray(surface.height_at(x, z), dtype="<f4")
        field["tiles"].append({"x": x0, "z": z0, "size": size, "samples": samples,
                               "heights": b64encode(height.tobytes()).decode("ascii"),
                               "coverage": b64encode(packed.tobytes()).decode("ascii")})
    return field, counts
