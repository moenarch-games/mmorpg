"""Fit Greyhaven blade coverage to wooded route margins and hillside openings."""

from collections import defaultdict
from pathlib import Path
import sys

import numpy as np
import shapely

from r077_groundcover import GRASS_MIXES
from r077_landscape import COPPICE, WET_WOODLAND, WOODLAND
from r077_parameters import (
    MAX_HILLSIDE_GRASS_SOURCES, MAX_WOODLAND_GRASS_GRADE, MAX_WOODLAND_GRASS_SOURCES, WOODLAND_GRASS_REACH,
)

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "greyhaven" / "authoring"))
from meadow_cover import noise, select_meadow_cover, unit


SOURCE_SPACING = 1.15


def woodland_grades(surface):
    """Return the steepest of the four terrain fan triangles and the mean X/Z gradient."""
    nw, ne = surface.corners[:-1, :-1], surface.corners[:-1, 1:]
    sw, se = surface.corners[1:, :-1], surface.corners[1:, 1:]
    north_x, south_x = ne - nw, se - sw
    west_z, east_z = sw - nw, se - ne
    twice_centre = 2 * surface.height
    grades = [np.hypot(north_x, twice_centre - (nw + ne)),
              np.hypot(ne + se - twice_centre, east_z),
              np.hypot(south_x, sw + se - twice_centre),
              np.hypot(twice_centre - (nw + sw), west_z)]
    return (np.maximum.reduce(grades) / surface.cell,
            (north_x + south_x) / (2 * surface.cell),
            (west_z + east_z) / (2 * surface.cell))


def _ground(surface, corridor, eligible):
    x0, z0, x1, z1 = corridor.bounds
    c0 = max(0, int(np.floor((x0 - surface.x0) / surface.cell)))
    r0 = max(0, int(np.floor((z0 - surface.z0) / surface.cell)))
    c1 = max(0, min(surface.cols, int(np.ceil((x1 - surface.x0) / surface.cell))))
    r1 = max(0, min(surface.rows, int(np.ceil((z1 - surface.z0) / surface.cell))))
    r, c = np.where(eligible[r0:r1, c0:c1])
    x, z = surface.x0 + (c + c0) * surface.cell, surface.z0 + (r + r0) * surface.cell
    boxes = shapely.box(x, z, x + surface.cell, z + surface.cell)
    boxes = boxes[shapely.intersects(corridor, boxes)]
    return corridor.intersection(shapely.coverage_union_all(boxes))


def _woodland_ground(surface, grid, grade):
    eligible = grid["mask"] & np.isin(surface.cover, (WOODLAND, COPPICE, WET_WOODLAND))
    eligible &= ~grid["water"] & ~grid["road"]
    return eligible & (grade <= MAX_WOODLAND_GRASS_GRADE)


def _jittered_roots(habitat, seed, stream):
    x0, z0, x1, z1 = habitat.bounds
    step = SOURCE_SPACING
    ix, iz = np.meshgrid(np.arange(np.floor(x0 / step), np.ceil(x1 / step) + 1, dtype=int),
                         np.arange(np.floor(z0 / step), np.ceil(z1 / step) + 1, dtype=int))
    nearby = shapely.intersects_xy(habitat.buffer(step), ix * step, iz * step)
    ix, iz = ix[nearby], iz[nearby]
    x = (ix + np.fromiter((unit(seed, stream, int(i), int(j)) - 0.5 for i, j in zip(ix, iz)), float) * 0.9) * step
    z = (iz + np.fromiter((unit(seed, stream + 1, int(i), int(j)) - 0.5 for i, j in zip(ix, iz)), float) * 0.9) * step
    centimetres = np.rint(np.column_stack((x, z)) * 100).astype(int)
    x, z = centimetres.T / 100
    inside = shapely.contains_xy(habitat, x, z)
    return ix[inside], iz[inside], x[inside], z[inside], centimetres[inside]


def _canopy_counts(points, canopy, reach):
    if not len(canopy):
        return np.zeros(len(points), dtype=int), np.zeros(len(points), dtype=int)
    stems = np.asarray(canopy)
    point_index, stem_index = shapely.STRtree(shapely.points(stems[:, :2])).query(
        points, predicate="dwithin", distance=reach,
    )
    return (np.bincount(point_index, minlength=len(points)),
            np.bincount(point_index[stems[stem_index, 2] != 0], minlength=len(points)))


def _grass_pool(fixed, dry, moist, sunny):
    if fixed:
        return (fixed,)
    if dry:
        return ("grass-short", "grass-dry", "grass-dry", "grass-clump")
    if moist:
        return ("grass-short", "grass-clump", "grass-tall", "grass-tall")
    if sunny:
        return ("grass-short", "grass-short", "grass-clump", "grass-tall")
    return ("grass-short", "grass-clump", "grass-dry")


def _placement_batches(surface, patches, patch_scale):
    batches = defaultdict(list)
    for patch in patches:
        x, _, z = np.asarray(patch["position"]) / 100
        scale = patch["scale"][0] / 1000 * patch_scale
        yaw = patch["yaw"] * (2 * np.pi / 65536)
        batches[patch["asset"]].append([x, float(surface.height_at(x, z)), z, yaw, scale, scale, scale])
    return dict(sorted(batches.items()))


def woodland_grass_placements(surface, grid, corridor, routes, canopy, seed, profile):
    """Fit a sparse, patchy grass source field to route shoulders and open woodland."""
    if not profile.woodland_cover or not profile.density or corridor.is_empty or routes.is_empty:
        return {}, shapely.GeometryCollection()

    grade, dx, dz = woodland_grades(surface)
    eligible = _woodland_ground(surface, grid, grade)
    ground = _ground(surface, corridor, eligible)
    # Keep roots far enough inside the mask for the projector to leave visible blades.
    habitat = ground.buffer(-0.75)
    if habitat.is_empty:
        return {}, ground

    seed = int(seed)
    ix, iz, x, z, centimetres = _jittered_roots(habitat, seed, 91)
    if not len(x):
        return {}, ground

    points = shapely.points(x, z)
    # Query track segments rather than the enclosing box of a winding route.
    lines = shapely.get_parts(routes)
    coordinates, segment = shapely.get_coordinates(lines, return_index=True)
    adjacent = segment[1:] == segment[:-1]
    segments = np.stack((coordinates[:-1][adjacent], coordinates[1:][adjacent]), axis=1)
    track_distance = np.full(len(points), WOODLAND_GRASS_REACH)
    (point_index, _), distance = shapely.STRtree(shapely.linestrings(segments)).query_nearest(
        points, max_distance=WOODLAND_GRASS_REACH, all_matches=False, return_distance=True,
    )
    track_distance[point_index] = distance
    along_route = np.clip(1 - track_distance / WOODLAND_GRASS_REACH, 0, 1)
    nearby_stems, nearby_pines = _canopy_counts(points, canopy, 8)

    rows, cols, _, _ = surface.cell_position(x, z)
    rain = np.asarray(grid.get("rain", np.ones_like(surface.height)))
    moist = (surface.cover[rows, cols] == WET_WOODLAND) | (rain[rows, cols] > np.percentile(rain[eligible], 57))
    sunny = (nearby_stems <= 2) & (nearby_pines <= 1)
    exposure = dx[rows, cols] - dz[rows, cols]
    dry = sunny & ~moist & (exposure > 0.12)
    canopy_weight = 1 / (1 + 0.24 * nearby_stems + 0.12 * nearby_pines)
    slope_weight = np.clip(1 - (grade[rows, cols] - 0.28) / 0.48, 0.17, 1)
    context = (0.32 + 0.68 * along_route) * canopy_weight * slope_weight
    fixed_mix = GRASS_MIXES.get(profile.mix)
    cover = profile.woodland_cover / 100
    candidates = []
    for index, (i, j, px, pz, (cx, cz)) in enumerate(zip(ix, iz, x, z, centimetres)):
        patch = noise(px, pz, 6.0, seed + 93) * 0.7 + noise(px, pz, 16.0, seed + 94) * 0.3
        if patch <= 0.25:
            continue
        weight = context[index] * min((patch - 0.25) * 1.7, 1)
        density = profile.probability(weight) * cover
        pool = _grass_pool(fixed_mix, dry[index], moist[index], sunny[index])
        candidates.append((int(i), int(j), int(cx), int(cz), density, pool, False, False))

    quota = profile.quota(round(MAX_WOODLAND_GRASS_SOURCES * cover))
    patches = select_meadow_cover(candidates, quota, "r077-woodland-grass")
    return _placement_batches(surface, patches, profile.patch_scale), ground


def hillside_grass_placements(surface, grid, reserve, canopy, seed, profile):
    """Grow irregular grass openings at the scale of a stand, then fit the blades."""
    strength = np.zeros_like(surface.height)
    if not profile.hillside_cover or not profile.density or reserve.is_empty:
        return {}, shapely.GeometryCollection(), strength

    grade, dx, dz = woodland_grades(surface)
    eligible = _woodland_ground(surface, grid, grade)
    rows, cols = np.where(eligible)
    x, z = np.asarray(grid["x"])[cols], np.asarray(grid["z"])[rows]
    outside_roads = shapely.contains_xy(reserve, x, z)
    x, z, rows, cols = x[outside_roads], z[outside_roads], rows[outside_roads], cols[outside_roads]
    point = shapely.points(x, z)
    trees, pines = _canopy_counts(point, canopy, 12)
    exposed = np.clip(1 - (trees + 0.65 * pines) / 10, 0, 1)
    seed = int(seed)
    patch = np.fromiter(
        (0.72 * noise(px, pz, 48, seed + 113) + 0.28 * noise(px, pz, 19, seed + 114) for px, pz in zip(x, z)),
        dtype=float, count=len(x),
    )
    opportunity = 0.74 * patch + 0.26 * exposed
    openings = np.zeros_like(eligible)
    openings[rows, cols] = opportunity >= 0.59
    ground = _ground(surface, reserve, openings)
    habitat = ground.buffer(-0.75)
    if habitat.is_empty:
        return {}, ground, strength

    site_score = np.zeros_like(surface.height)
    site_score[rows, cols] = opportunity
    openness = np.zeros_like(surface.height)
    openness[rows, cols] = exposed
    ix, iz, x, z, centimetres = _jittered_roots(habitat, seed, 115)
    rows, cols, _, _ = surface.cell_position(x, z)
    rain = np.asarray(grid.get("rain", np.ones_like(surface.height)))
    moist = (surface.cover[rows, cols] == WET_WOODLAND) | (rain[rows, cols] > np.percentile(rain[eligible], 57))
    sunny = openness[rows, cols] > 0.55
    dry = sunny & ~moist & ((dx[rows, cols] - dz[rows, cols]) > 0.12)
    # Taper sparse edges and let the gentler opening interiors carry denser blades.
    quality = np.clip((site_score[rows, cols] - 0.57) * 4, 0, 1)
    slope = np.clip(1 - (grade[rows, cols] - 0.22) / 0.55, 0.30, 1)
    fixed_mix = GRASS_MIXES.get(profile.mix)
    cover = profile.hillside_cover / 100
    candidates = [
        (int(i), int(j), int(cx), int(cz), profile.probability(weight) * cover,
         _grass_pool(fixed_mix, dry[k], moist[k], sunny[k]), False, False)
        for k, (i, j, (cx, cz), weight) in enumerate(zip(ix, iz, centimetres, quality * slope))
    ]
    quota = profile.quota(round(MAX_HILLSIDE_GRASS_SOURCES * cover))
    patches = select_meadow_cover(candidates, quota, "r077-hillside-grass")
    if patches:
        positions = np.asarray([patch["position"][::2] for patch in patches]) / 100
        rows, cols, _, _ = surface.cell_position(*positions.T)
        np.add.at(strength, (rows, cols), 1 / 4)
        np.minimum(strength, 1, out=strength)
    return _placement_batches(surface, patches, profile.patch_scale), ground, strength
