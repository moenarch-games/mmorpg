"""Select Greyhaven blade coverage sources along the wooded r077 routes."""

from collections import defaultdict
from pathlib import Path
import sys

import numpy as np
import shapely

from r077_groundcover import GRASS_MIXES
from r077_landscape import COPPICE, WET_WOODLAND, WOODLAND
from r077_parameters import (
    MAX_WOODLAND_GRASS_GRADE, MAX_WOODLAND_GRASS_SOURCES, WOODLAND_GRASS_REACH,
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


def woodland_grass_placements(surface, grid, corridor, routes, canopy, seed, profile):
    """Fit a sparse, patchy grass source field to route shoulders and open woodland."""
    if not profile.woodland_cover or not profile.density or corridor.is_empty or routes.is_empty:
        return {}, shapely.GeometryCollection()

    grade, dx, dz = woodland_grades(surface)
    eligible = grid["mask"] & np.isin(surface.cover, (WOODLAND, COPPICE, WET_WOODLAND))
    eligible &= ~grid["water"] & ~grid["road"]
    eligible &= grade <= MAX_WOODLAND_GRASS_GRADE
    ground = _ground(surface, corridor, eligible)
    # The projector's final lattice has its own clearance. Keep source roots a
    # little farther from the cut so a lone edge root still produces visible blades.
    habitat = ground.buffer(-0.75)
    if habitat.is_empty:
        return {}, ground

    x0, z0, x1, z1 = habitat.bounds
    step = SOURCE_SPACING
    ix, iz = np.meshgrid(np.arange(np.floor(x0 / step), np.ceil(x1 / step) + 1, dtype=int),
                         np.arange(np.floor(z0 / step), np.ceil(z1 / step) + 1, dtype=int))
    nearby = shapely.intersects_xy(habitat.buffer(step), ix * step, iz * step)
    ix, iz = ix[nearby], iz[nearby]
    seed = int(seed)
    x = (ix + np.fromiter((unit(seed, 91, int(i), int(j)) - 0.5 for i, j in zip(ix, iz)), float) * 0.9) * step
    z = (iz + np.fromiter((unit(seed, 92, int(i), int(j)) - 0.5 for i, j in zip(ix, iz)), float) * 0.9) * step
    centimetres = np.rint(np.column_stack((x, z)) * 100).astype(int)
    x, z = centimetres.T / 100
    inside = shapely.contains_xy(habitat, x, z)
    ix, iz, x, z, centimetres = ix[inside], iz[inside], x[inside], z[inside], centimetres[inside]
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
    nearby_stems = np.zeros(len(x), dtype=int)
    nearby_pines = np.zeros(len(x), dtype=int)
    if len(canopy):
        stems = np.asarray(canopy)
        point_index, stem_index = shapely.STRtree(shapely.points(stems[:, :2])).query(
            points, predicate="dwithin", distance=8.0,
        )
        nearby_stems = np.bincount(point_index, minlength=len(x))
        nearby_pines = np.bincount(point_index[stems[stem_index, 2] != 0], minlength=len(x))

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
        if fixed_mix:
            pool = (fixed_mix,)
        elif dry[index]:
            pool = ("grass-short", "grass-dry", "grass-dry", "grass-clump")
        elif moist[index]:
            pool = ("grass-short", "grass-clump", "grass-tall", "grass-tall")
        elif sunny[index]:
            pool = ("grass-short", "grass-short", "grass-clump", "grass-tall")
        else:
            pool = ("grass-short", "grass-clump", "grass-dry")
        candidates.append((int(i), int(j), int(cx), int(cz), density, pool, False, False))

    quota = profile.quota(round(MAX_WOODLAND_GRASS_SOURCES * cover))
    patches = select_meadow_cover(candidates, quota, "r077-woodland-grass")
    batches = defaultdict(list)
    for patch in patches:
        x, _, z = np.asarray(patch["position"]) / 100
        scale = patch["scale"][0] / 1000 * profile.patch_scale
        yaw = patch["yaw"] * (2 * np.pi / 65536)
        batches[patch["asset"]].append([x, float(surface.height_at(x, z)), z, yaw, scale, scale, scale])
    return dict(sorted(batches.items())), ground
