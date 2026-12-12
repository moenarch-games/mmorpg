"""Fit the surveyed wet footprint inside the exact region border."""

from collections import Counter
from math import ceil

import numpy as np
import shapely
from shapely.geometry import MultiPolygon, Polygon

from r077_parameters import MAX_SHORELINE_TRIM_METRES


SHORELINE_BORDER_COLLAR_METRES = 5.0


def _region(grid):
    outline, *holes = grid["rings"]
    return Polygon(outline, holes)


def _surveyed_cells(grid):
    row, col = np.where(grid["water"])
    cell = grid["cell"]
    x = grid["x"][0] + (np.arange(len(grid["x"]) + 1) - 0.5) * cell
    z = grid["z"][0] + (np.arange(len(grid["z"]) + 1) - 0.5) * cell
    return shapely.coverage_union_all(shapely.box(x[col], z[row], x[col + 1], z[row + 1]))


def _polygonal(geometry):
    if geometry.geom_type in {"Polygon", "MultiPolygon"}:
        return geometry
    # A survey box can touch an atlas ring at a point or edge with no open water inside.
    return MultiPolygon([part for part in shapely.get_parts(geometry) if part.geom_type == "Polygon"])


def raw_wet_footprint(grid):
    """Return the surveyed wet cells clipped to the outer ring and any atlas holes."""
    return _polygonal(_region(grid).intersection(_surveyed_cells(grid)))


def _rounded_ring(points, trim, region, border, junctions, keep_dry):
    result = []
    for i, corner in enumerate(points):
        if junctions[tuple(corner)] > 1:
            result.append(corner)
            continue
        incoming, outgoing = points[i - 1] - corner, points[(i + 1) % len(points)] - corner
        before, after = np.linalg.norm([incoming, outgoing], axis=1)
        # Leave space between consecutive cuts even on a one-cell finger of water.
        radius = min(trim, 0.45 * before, 0.45 * after)
        start = corner + radius / before * incoming
        end = corner + radius / after * outgoing
        wedge = Polygon([start, corner, end])
        if (wedge.area == 0 or not region.covers(wedge)
                or shapely.dwithin(wedge, border, SHORELINE_BORDER_COLLAR_METRES)
                or (keep_dry is not None and keep_dry.intersects(wedge))):
            result.append(corner)
            continue
        # The corner is the quadratic control, so the curve joins both straight
        # banks tangentially. At a grid corner its maximum shift is radius / (2√2).
        # The control polygon bounds the speed by 2 * radius, giving chords ≤ 1 m.
        t = np.linspace(0, 1, ceil(2 * radius) + 1)[:, None]
        result.extend((1 - t)**2 * start + 2 * t * (1 - t) * corner + t**2 * end)
    return result


def _round(survey, trim, region, keep_dry):
    # Trim zero removes only collinear cell edges. Keep each original turning
    # point, including raster saddles where two rings touch at a single point.
    parts = shapely.get_parts(survey.simplify(0))
    rings = [[np.asarray(ring.coords)[:-1] for ring in [part.exterior, *part.interiors]] for part in parts]
    junctions = Counter(tuple(point) for group in rings for ring in group for point in ring)
    border = region.boundary
    rounded = []
    for group in rings:
        shell, *holes = [_rounded_ring(ring, trim, region, border, junctions, keep_dry) for ring in group]
        rounded.append(Polygon(shell, holes))
    return MultiPolygon(rounded)


def _correspondence(original, fitted):
    if len(original) != len(fitted):
        return None
    # Two interiors must overlap in area to represent the same original part.
    overlap = shapely.relate_pattern(
        np.asarray(original)[:, None], np.asarray(fitted)[None, :], "2********",
    )
    if not (np.all(overlap.sum(axis=0) == 1) and np.all(overlap.sum(axis=1) == 1)):
        return None
    return np.where(overlap)[1]


def _same_topology(original, fitted):
    before, after = shapely.get_parts(original), shapely.get_parts(fitted)
    matches = _correspondence(before, after)
    return matches is not None and all(
        _correspondence([Polygon(ring) for ring in old.interiors],
                        [Polygon(ring) for ring in after[index].interiors]) is not None
        for old, index in zip(before, matches)
    )


def fit_shoreline(grid, trim: float, keep_dry=None):
    """Round survey steps with a bounded trim in metres, keeping exact wet border crossings.

    A corner stays square where its cut would touch ``keep_dry``, such as fitted tracks.
    """
    if type(trim) not in (int, float) or not 0 <= trim <= MAX_SHORELINE_TRIM_METRES:
        raise ValueError(f"Shoreline trim must be between 0 and {MAX_SHORELINE_TRIM_METRES:g} m")
    region, survey = _region(grid), _surveyed_cells(grid)
    original = _polygonal(region.intersection(survey))
    if trim == 0 or original.is_empty:
        return original
    if keep_dry is not None:
        # Only new water must avoid it; existing survey water is already excluded.
        keep_dry = keep_dry.difference(original)
        shapely.prepare(keep_dry)
    dry = _polygonal(region.difference(original))
    portals = original.intersection(region.boundary)
    for radius in (trim, trim / 2):
        candidate = _round(survey, radius, region, keep_dry)
        if not candidate.is_valid:
            continue
        fitted = _polygonal(region.intersection(candidate))
        if (portals.equals(fitted.intersection(region.boundary)) and _same_topology(original, fitted)
                and _same_topology(dry, _polygonal(region.difference(fitted)))):
            return fitted
    return original
