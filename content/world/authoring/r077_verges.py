"""Grow published meadow patches on the dry verges of the inhabited district."""

from collections import defaultdict
from pathlib import Path
import sys

import numpy as np
import shapely

from r077_groundcover import (
    GRASS_MIXES, GrassProfile, fit_scaled_patches, published_patch_radii, terrain_grass_field,
)
from r077_parameters import DEFAULT_MEADOW_BUDGET
from r077_town import _perimeter

# Greyhaven's ordinary ground-dressing authoring scripts are standalone Python files.
sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "greyhaven" / "authoring"))
from meadow_cover import noise, select_meadow_cover, unit


def verge_habitat(grid, land, *, margin=1.6, eaves=0):
    town, cave = land["district"]["town"], land["district"]["cave"]
    yards = [shapely.Polygon(_perimeter(b["x"], b["z"], b["yaw"], b["width"], b["depth"]))
             for b in town["buildings"]]
    plots = shapely.union_all(yards)
    square = shapely.Point(town["x"], town["z"]).buffer(town["square"]["radius"])
    works = shapely.union_all([shapely.Point(s["x"], s["z"]).buffer(s["radius"]) for s in land["sites"]])
    lanes = shapely.MultiLineString(land["lanes"])
    streets = [shapely.LineString(np.asarray(s)[:, [0, 2]]) for s in town["streets"]]
    footpaths = [shapely.LineString(np.asarray(cave[k])[:, [0, 2]]) for k in ("path", "summitPath")]
    bare = shapely.union_all([plots.buffer(eaves) if eaves else plots, square, works, lanes.buffer(2.6), streets[0].buffer(1.95),
                              *[s.buffer(1.0) for s in streets[1:]], *[s.buffer(1.15) for s in footpaths],
                              *[shapely.Point(x, z).buffer(r) for x, z, r in cave["clearings"]]])
    outline, *holes = grid["rings"]
    # Allow for the entire widest rotated patch, including around water and at a doorway.
    plot_zone = plots.convex_hull.buffer(20)
    habitat = shapely.union_all((plot_zone, works.buffer(10), lanes.buffer(7.5)))
    water_r, water_c = np.where(grid["water"])
    half = grid["cell"] / 2
    x, z = grid["x"][water_c], grid["z"][water_r]
    water = shapely.union_all(shapely.box(x - half, z - half, x + half, z + half))
    ground = habitat.intersection(shapely.Polygon(outline, holes)).difference(bare.union(water))
    return (ground.buffer(-margin) if margin else ground), plot_zone


def verge_placements(surface, grid, land, seed, *, budget=DEFAULT_MEADOW_BUDGET,
                     extra_clearings=(), extra_paths=(), profile=None, public=None):
    profile = GrassProfile() if profile is None else profile
    quota = profile.quota(budget)
    # Town lot dimensions measure walls; the published eaves project up to one metre.
    ground, yards = verge_habitat(grid, land, margin=0, eaves=1)
    cutout = land["district"]["cave"].get("terrainCutout")
    if cutout:
        ground = ground.difference(shapely.Polygon(cutout))
    if quota == 0:
        return {}, ground
    if profile.patch_scale == 1:
        habitat, yards = verge_habitat(grid, land)
    else:
        habitat = ground.buffer(-1.6)
    if habitat.is_empty:
        return {}, ground
    # Start on a world-anchored lattice. Adjacent runs share the same patch field.
    step = 1.15
    x0, z0, x1, z1 = habitat.bounds
    gx, gz = np.meshgrid(np.arange(np.floor(x0 / step), np.ceil(x1 / step) + 1, dtype=int),
                         np.arange(np.floor(z0 / step), np.ceil(z1 / step) + 1, dtype=int))
    near = shapely.contains_xy(habitat.buffer(step), gx * step, gz * step)
    gx, gz = gx[near], gz[near]
    x = (gx + np.fromiter((unit(int(seed), 1, int(i), int(j)) - 0.5 for i, j in zip(gx, gz)), float) * 0.9) * step
    z = (gz + np.fromiter((unit(int(seed), 2, int(i), int(j)) - 0.5 for i, j in zip(gx, gz)), float) * 0.9) * step
    valid = shapely.contains_xy(habitat, x, z)
    # A horizontal grass patch bridges a steep face. Leave those surfaces exposed.
    dx = surface.height_at(x + 0.5, z) - surface.height_at(x - 0.5, z)
    dz = surface.height_at(x, z + 0.5) - surface.height_at(x, z - 0.5)
    valid &= np.hypot(dx, dz) < 0.24
    in_yard = shapely.contains_xy(yards, x, z)
    candidates = []
    for k in np.flatnonzero(valid):
        i, j = int(gx[k]), int(gz[k])
        patch = noise(x[k], z[k], 7.5, int(seed))
        dry = dx[k] - dz[k] > 0.09
        density = profile.probability(max(0.0, patch - 0.22) * (1.45 if in_yard[k] else 0.9))
        pool = ("grass-short", "grass-dry") if dry else ("grass-short", "grass-clump", "grass-tall")
        if profile.mix != "habitat":
            pool = (GRASS_MIXES[profile.mix],)
        flower = profile.flowers_enabled and in_yard[k] and not dry and patch > 0.74
        candidates.append((i, j, round(x[k] * 100), round(z[k] * 100), density, pool, flower, False))
    # Filter after the shared thinning step to keep all distant placements stable.
    reserve = None
    if extra_clearings or extra_paths:
        areas = [shapely.Point(x, z).buffer(radius + 1.6) for x, z, radius in extra_clearings]
        areas.extend(shapely.LineString(path).buffer(3.1) for path in extra_paths)
        reserve = shapely.union_all(areas)
        shapely.prepare(reserve)
        yard_reserves = [shapely.Point(x, z).buffer(radius) for x, z, radius in extra_clearings]
        yard_reserves.extend(shapely.LineString(path).buffer(1.5) for path in extra_paths)
        ground = ground.difference(shapely.union_all(yard_reserves))
    patches = select_meadow_cover(candidates, quota, "r077-verge")
    if profile.patch_scale != 1:
        patches = fit_scaled_patches(surface, ground, patches, published_patch_radii(public), profile.patch_scale)
    batches = defaultdict(list)
    for patch in patches:
        px, _, pz = np.asarray(patch["position"]) / 100
        if reserve is not None and shapely.intersects_xy(reserve, px, pz):
            continue
        scale = patch["scale"][0] / 1000 * profile.patch_scale
        batches[patch["asset"]].append([px, float(surface.height_at(px, pz)), pz,
                                        patch["yaw"] * (2 * np.pi / 65536), scale, scale, scale])
    return dict(sorted(batches.items())), ground


def add_verges(scene, surface, grid, land, seed, *, budget=DEFAULT_MEADOW_BUDGET,
               extra_clearings=(), extra_paths=(), profile=None, public=None):
    """Drape blades procedurally from the meadow field and place only the published flowers."""
    profile = GrassProfile() if profile is None else profile
    batches, ground = verge_placements(surface, grid, land, seed, budget=budget,
                                       extra_clearings=extra_clearings, extra_paths=extra_paths,
                                       profile=profile, public=public)
    flowers = {}
    for key, placements in batches.items():
        if not key.startswith("greyhaven-meadow.kit.flowers-"):
            continue
        flowers[key] = len(placements)
        scene.model_instances(f"scenery/greyhaven-meadow.kit/scenes/{key}/lod1.gltf",
                              f"Meadow verge / {key}", np.asarray(placements))
    field, counts = terrain_grass_field(surface, ground, batches, profile)
    return flowers, field, counts
