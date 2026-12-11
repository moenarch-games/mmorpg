"""Fit the authored Greyhaven alder crowns to existing stems on dry banks."""

import hashlib
from pathlib import Path

import numpy as np
import shapely

from r077_broadleaves import ROUTE_CLEARANCE
from r077_canopy_cover import tree_extent


KIT = "greyhaven-trees.kit"
ALDERS = ("alder", "alder-2", "alder-3")
ALDER_LOD = "lod1"
SHORE_REACH = 32


def alder_path(variant, lod):
    return f"scenery/{KIT}/scenes/{KIT}.{variant}/{lod}.gltf"


def alder_extents(public):
    """Measure the leaf and wood extents of the detailed bank trees."""
    extents = {}
    for variant in ALDERS:
        path = Path(public) / alder_path(variant, ALDER_LOD)
        if not path.is_file():
            raise ValueError("Riparian alder cover requires Include alders on the connected tree producer")
        extents[variant] = tree_extent(path)
    return extents


def surveyed_water(surface, grid, outline):
    """Trace the exported wet footprint inside the region outline in world metres."""
    if (footprint := grid.get("water_footprint")) is not None:
        return shapely.intersection(outline, footprint)
    r, c = np.where(grid["mask"] & grid["water"])
    x0 = surface.x0 + c * surface.cell
    z0 = surface.z0 + r * surface.cell
    return shapely.intersection(outline, shapely.union_all(
        shapely.box(x0, z0, x0 + surface.cell, z0 + surface.cell),
    ))


def plan_alders(surface, grid, outline, wet_stems, models, cover, crown_fit, route_distance2, *, water=None):
    """Return a bank-first prefix of fitting crowns in open, dry riparian woodland."""
    if not len(wet_stems):
        return {}
    if water is None:
        water = surveyed_water(surface, grid, outline)
    if water.is_empty:
        return {}
    x, _, z, _, size, _, _ = wet_stems.T
    distance = shapely.distance(shapely.points(x, z), water)
    nearby = np.flatnonzero(distance <= SHORE_REACH)
    if not len(nearby):
        return {}

    rows = wet_stems[nearby]
    routes = np.asarray([route_distance2(px, pz) for px, _, pz, *_ in rows])
    extents = size[nearby, None] * [models[variant].radius + 0.02 for variant in ALDERS]
    fits = (distance[nearby, None] >= extents) & (routes[:, None] >= (ROUTE_CLEARANCE + extents) ** 2)
    stems, variants = np.nonzero(fits)
    fits[stems, variants] = crown_fit(rows[stems], extents[stems, variants])

    ranked = []
    for i in np.flatnonzero(fits.any(axis=1)):
        px, _, pz, *_ = rows[i]
        digest = hashlib.sha256(f"riparian:{px:.6f},{pz:.6f}".encode()).digest()
        variant = next(j for j in (np.arange(len(ALDERS)) + digest[0]) % len(ALDERS) if fits[i, j])
        rank = distance[nearby[i]] + 5.0 * digest[1] / 256
        ranked.append((rank, px, pz, ALDERS[variant]))
    return {(px, pz): variant for _, px, pz, variant in sorted(ranked)[:len(ranked) * cover // 100]}
