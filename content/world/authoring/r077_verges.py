"""Grow published meadow patches on the dry verges of the inhabited district."""

from collections import defaultdict
from pathlib import Path
import sys

import numpy as np
import shapely

from r077_groundcover import (
    GRASS_MIXES, GrassProfile, fit_scaled_patches, published_patch_radii, terrain_grass_field,
)
from r077_parameters import DEFAULT_MEADOW_BUDGET, WOODLAND_GRASS_REACH
from r077_surface import Surface
from r077_town import _perimeter

# Greyhaven's ordinary ground-dressing authoring scripts are standalone Python files.
sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "greyhaven" / "authoring"))
from meadow_cover import noise, select_meadow_cover, unit


def verge_habitat(grid, land, *, margin=1.6, eaves=0, woodland_routes=None, hillside=False):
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
    if woodland_routes is not None:
        other_zones = plot_zone.union(works.buffer(10))
        if hillside:
            habitat = shapely.Polygon(outline, holes).difference(
                other_zones.union(woodland_routes.buffer(WOODLAND_GRASS_REACH + 0.1)))
        else:
            habitat = woodland_routes.buffer(WOODLAND_GRASS_REACH).difference(other_zones)
    water_r, water_c = np.where(grid["water"])
    half = grid["cell"] / 2
    x, z = grid["x"][water_c], grid["z"][water_r]
    water = shapely.union_all(shapely.box(x - half, z - half, x + half, z + half))
    if (footprint := grid.get("water_footprint")) is not None:
        # A fitted bank can reach into a dry survey cell at an inside bend.
        water = shapely.union(water, footprint)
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
    # Allocate the shared verge budget against the survey before any local
    # quarry cut. The emitted field still masks slopes on the finished surface.
    survey = surface
    if "before_quarry" in grid:
        height, corners = grid["before_quarry"]
        survey = Surface({**grid, "height": height, "height_corners": corners}, surface.cover)
    dx = survey.height_at(x + 0.5, z) - survey.height_at(x - 0.5, z)
    dz = survey.height_at(x, z + 0.5) - survey.height_at(x, z - 0.5)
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


def meadow_swath_coordinates(surface, meadow, x, z):
    """Continuous contour coordinate in metres; the yaw frame handles flat ground."""
    polygon = shapely.Polygon(meadow["footprint"])
    center = polygon.centroid
    cx, cz = center.x, center.y
    h0 = surface.height_at(cx, cz)
    probe = 5.0
    gx = (surface.height_at(cx + probe, cz) - surface.height_at(cx - probe, cz)) / (2 * probe)
    gz = (surface.height_at(cx, cz + probe) - surface.height_at(cx, cz - probe)) / (2 * probe)
    slope = np.hypot(gx, gz)
    yaw = meadow.get("yaw", 0)
    # Site local X is (cos(yaw), -sin(yaw)). Its perpendicular provides
    # the fallback across-field direction on level ground.
    if slope > 1e-6:
        nx, nz = gx / slope, gz / slope
    else:
        nx, nz = np.sin(yaw), np.cos(yaw)
    regularizer = 0.02
    across = (x - cx) * nx + (z - cz) * nz
    return (surface.height_at(x, z) - h0 + regularizer * across) / (slope + regularizer)


def meadow_placements(surface, meadow, seed, profile):
    """Place standing and cut grass in a field using an independent world lattice."""
    if not meadow or profile.density == 0:
        return {}, shapely.GeometryCollection()
    ground = shapely.Polygon(meadow["footprint"])
    obstacles = [shapely.Polygon(stack["footprint"]) for stack in meadow.get("haystacks", [])
                 if stack.get("footprint")]
    if meadow.get("path"):
        obstacles.append(shapely.LineString(np.asarray(meadow["path"])[:, [0, 2]]).buffer(meadow.get("pathWidth", 1.24) / 2))
    if obstacles:
        ground = ground.difference(shapely.union_all(obstacles))
    habitat = ground.buffer(-0.8)
    if habitat.is_empty:
        return {}, ground
    step = 0.9
    x0, z0, x1, z1 = habitat.bounds
    gx, gz = np.meshgrid(np.arange(np.floor(x0 / step), np.ceil(x1 / step) + 1, dtype=int),
                         np.arange(np.floor(z0 / step), np.ceil(z1 / step) + 1, dtype=int))
    gx, gz = gx.ravel(), gz.ravel()
    x = (gx + np.fromiter((unit(seed, 81, int(i), int(j)) - 0.5 for i, j in zip(gx, gz)), float) * 0.8) * step
    z = (gz + np.fromiter((unit(seed, 82, int(i), int(j)) - 0.5 for i, j in zip(gx, gz)), float) * 0.8) * step
    valid = shapely.contains_xy(habitat, x, z)
    dx = surface.height_at(x + 0.5, z) - surface.height_at(x - 0.5, z)
    dz = surface.height_at(x, z + 0.5) - surface.height_at(x, z - 0.5)
    valid &= np.hypot(dx, dz) < 0.24
    gx, gz, x, z = gx[valid], gz[valid], x[valid], z[valid]
    across = meadow_swath_coordinates(surface, meadow, x, z)
    candidates = []
    for i, j, px, pz, coordinate in zip(gx, gz, x, z, across):
        # Smooth width variation softens the boundary without breaking the
        # continuous contour coordinate or forcing identical straight passes.
        share = meadow.get("mownPercent", 40) / 100
        # Width noise vanishes at both endpoints, preserving all-standing and
        # all-mown fields while keeping intermediate edges irregular.
        width = 8.0 * share + 2.2 * min(share, 1 - share) * (noise(px, pz, 12, seed + 83) - 0.5)
        cut = coordinate % 8.0 < width
        pool = ("grass-short", "grass-dry") if cut else ("grass-tall", "grass-clump", "grass-tall")
        density = profile.probability(0.82 if cut else 0.96)
        candidates.append((int(i), int(j), round(px * 100), round(pz * 100), density, pool, False, False))
    patches = select_meadow_cover(candidates, profile.quota(6000), "r077-hay-meadow")
    batches = defaultdict(list)
    if patches:
        x = np.asarray([patch["position"][0] / 100 for patch in patches])
        z = np.asarray([patch["position"][2] / 100 for patch in patches])
        heights = surface.height_at(x, z)
        for patch, px, pz, height in zip(patches, x, z, heights):
            scale = patch["scale"][0] / 1000 * profile.patch_scale
            batches[patch["asset"]].append([px, float(height), pz,
                                            patch["yaw"] * (2 * np.pi / 65536), scale, scale, scale])
    return dict(batches), ground


def add_verges(scene, surface, grid, land, seed, *, budget=DEFAULT_MEADOW_BUDGET,
               extra_clearings=(), extra_paths=(), profile=None, public=None, meadow=None, canopy=None):
    """Drape blades procedurally from the meadow field and place only the published flowers."""
    profile = GrassProfile() if profile is None else profile
    batches, ground = verge_placements(surface, grid, land, seed, budget=budget,
                                       extra_clearings=extra_clearings, extra_paths=extra_paths,
                                       profile=profile, public=public)
    meadow_batches, meadow_ground = meadow_placements(surface, meadow, seed, profile)
    ground = shapely.union_all((ground, meadow_ground))
    if meadow:
        exclusions = [shapely.Polygon(stack["footprint"]) for stack in meadow.get("haystacks", [])
                      if stack.get("footprint")]
        if meadow.get("path"):
            exclusions.append(shapely.LineString(np.asarray(meadow["path"])[:, [0, 2]]).buffer(meadow.get("pathWidth", 1.24) / 2))
        if exclusions:
            ground = ground.difference(shapely.union_all(exclusions))
    for key, rows in meadow_batches.items():
        batches.setdefault(key, []).extend(rows)
    flowers = {}
    for key, placements in batches.items():
        if not key.startswith("greyhaven-meadow.kit.flowers-"):
            continue
        flowers[key] = len(placements)
        scene.model_instances(f"scenery/greyhaven-meadow.kit/scenes/{key}/lod1.gltf",
                              f"Meadow verge / {key}", np.asarray(placements))
    woodland = hillside = hillside_ground = None
    if (profile.woodland_cover or profile.hillside_cover) and profile.density:
        from r077_canopy_cover import CanopyCover
        from r077_woodland_grass import hillside_grass_placements, woodland_grass_placements

        if canopy is None:
            canopy = CanopyCover()
        cave = land["district"]["cave"]
        walks = [np.asarray(cave[name])[:, [0, 2]] for name in ("path", "summitPath")]
        routes = shapely.MultiLineString([*land["lanes"], *walks])
        exclusions = [shapely.Point(x, z).buffer(radius) for x, z, radius in extra_clearings]
        exclusions.extend(shapely.LineString(path).buffer(1.5) for path in extra_paths)
        if cutout := cave.get("terrainCutout"):
            exclusions.append(shapely.Polygon(cutout))
        if meadow:
            exclusions.append(shapely.Polygon(meadow["footprint"]).buffer(0.6))
            if meadow.get("path"):
                exclusions.append(shapely.LineString(np.asarray(meadow["path"])[:, [0, 2]]).buffer(1.35))
        exclusions = shapely.union_all(exclusions)
        if profile.woodland_cover:
            corridor, _ = verge_habitat(grid, land, margin=0, eaves=1, woodland_routes=routes)
            woodland = woodland_grass_placements(surface, grid, corridor.difference(exclusions), routes, canopy, seed, profile)
        if profile.hillside_cover:
            reserve, _ = verge_habitat(grid, land, margin=0, eaves=1, woodland_routes=routes, hillside=True)
            plants, support, strength = hillside_grass_placements(surface, grid, reserve.difference(exclusions), canopy, seed, profile)
            hillside = plants, support
            hillside_ground = support, strength
    field, counts = terrain_grass_field(surface, ground, batches, profile, woodland=woodland, hillside=hillside)
    if meadow:
        field["meadowSamplesBySpecies"] = {key.rsplit("-", 1)[-1]: len(rows)
                                            for key, rows in meadow_batches.items()}
    return flowers, field, counts, hillside_ground
