"""Fit the review candidate's haul tracks to the dry terrain corridor."""

from collections import Counter
from math import ceil

import numpy as np
import shapely

from r077_surface import Surface

TRACK_HALF_WIDTH = 2.45
PORTAL_TAPER = 10.0
MAX_GRADE = 0.20
GRADE_RUN = 10.0


def _stations(points):
    return np.r_[0, np.cumsum(np.linalg.norm(np.diff(points, axis=0), axis=1))]


def track_taper(points, portals):
    """Narrow the track only where its exact terminal meets a declared border approach."""
    stations = _stations(points)
    width = np.ones(len(points))
    if tuple(points[0]) in portals:
        width = np.minimum(width, stations / PORTAL_TAPER)
    if tuple(points[-1]) in portals:
        width = np.minimum(width, (stations[-1] - stations) / PORTAL_TAPER)
    return width


def sample_hermite(controls, stations, terminal_tangents, step=1.0):
    """Sample a C1 cubic Hermite spline with at most step metres between points."""
    tangents = np.gradient(controls, stations, axis=0)
    for i, tangent in terminal_tangents.items():
        tangents[i] = tangent
    pieces = []
    for i, duration in enumerate(np.diff(stations)):
        p0, p3 = controls[i:i + 2]
        p1, p2 = p0 + tangents[i] * duration / 3, p3 - tangents[i + 1] * duration / 3
        bezier = np.array([p0, p1, p2, p3])
        max_speed = 3 * np.max(np.linalg.norm(np.diff(bezier, axis=0), axis=1))
        t = np.linspace(0, 1, max(1, ceil(max_speed / step)) + 1)[:-1, None]
        a = 1 - t
        pieces.append(a**3 * p0 + 3 * a**2 * t * p1 + 3 * a * t**2 * p2 + t**3 * p3)
    return np.concatenate([*pieces, controls[-1:]])


def _positions(points, stations, at):
    return np.column_stack([np.interp(at, stations, points[:, axis]) for axis in (0, 1)])


def _fit(raw, index, fixed, spacing, blur, local):
    required = np.union1d(index[fixed], local)
    regular = np.arange(0, index[-1], spacing)
    gap = np.min(abs(regular[:, None] - required), axis=1)
    knots = np.union1d(required, regular[gap >= 0.42 * spacing])
    controls = _positions(raw, index, knots)
    if blur:
        source_stations = np.linspace(0, index[-1], ceil(index[-1] / 3) + 1)
        source = _positions(raw, index, source_stations)
        # A symmetric Gaussian fit averages the grid steps over the length of a real track bend.
        offsets = (knots[:, None] - source_stations) / blur
        weights = np.exp(-0.5 * offsets**2)
        softened = weights @ source / weights.sum(axis=1, keepdims=True)
        if len(local):
            nearby = np.min(abs(knots[:, None] - local), axis=1)
            influence = np.clip(nearby / (2 * blur), 0, 1)
            softened = controls + influence[:, None] * (softened - controls)
        controls = softened
    locked = np.searchsorted(knots, index[fixed])
    controls[locked] = raw[fixed]
    directions = {}
    # At a constrained junction, retain the original branch direction near the join.
    if len(local) and fixed[0] and 0 in local:
        directions[0] = (raw[1] - raw[0]) / index[1]
    if len(local) and fixed[-1] and index[-1] in local:
        directions[-1] = (raw[-1] - raw[-2]) / (index[-1] - index[-2])
    return sample_hermite(controls, knots, directions)


def _dry_region(grid):
    cell = grid["cell"]
    rings = grid.get("rings", ())
    if len(rings):
        region = shapely.Polygon(rings[0], rings[1:])
    else:
        row, col = np.where(grid["mask"])
        x, z = grid["x"][col], grid["z"][row]
        region = shapely.coverage_union_all(shapely.box(x - cell / 2, z - cell / 2,
                                                         x + cell / 2, z + cell / 2))
    row, col = np.where(grid["water"])
    x, z = grid["x"][col], grid["z"][row]
    water = shapely.coverage_union_all(shapely.box(x - cell / 2, z - cell / 2,
                                                     x + cell / 2, z + cell / 2))
    if (footprint := grid.get("water_footprint")) is not None:
        # A fitted bank can reach into a dry survey cell at an inside bend.
        water = shapely.union(water, footprint)
    shapely.prepare(region)
    shapely.prepare(water)
    return region, water


def _failures(points, region, water, surface, portals):
    stations = _stations(points)
    tangent = np.gradient(points, axis=0)
    speed = np.linalg.norm(tangent, axis=1)
    normal = tangent[:, [1, 0]] * [1, -1] / np.maximum(speed, 1e-8)[:, None]
    width = track_taper(points, portals) * TRACK_HALF_WIDTH
    left, right = points - normal * width[:, None], points + normal * width[:, None]
    faces = np.stack((left[:-1], right[:-1], right[1:], left[1:]), axis=1)
    strip = shapely.polygons(faces)
    covered = (shapely.is_valid(strip) & shapely.covers(region, strip)
               & ~shapely.intersects(water, strip))
    clear = np.r_[True, covered] & np.r_[covered, True]

    # Measure sustained grade over the 10 m terrain lattice rather than sub-metre facets.
    height = surface.height_at(points[:, 0], points[:, 1])
    run = min(GRADE_RUN, stations[-1])
    here = np.minimum(stations, stations[-1] - run)
    grade = np.abs(np.interp(here + run, stations, height) - np.interp(here, stations, height)) / run
    return ~(clear & (grade <= MAX_GRADE + 1e-8))


def _unexpected_contacts(geometry, junctions):
    if geometry.is_empty:
        return []
    if geometry.geom_type == "Point":
        point = tuple(geometry.coords[0])
        return [] if point in junctions else [point]
    if geometry.geom_type in {"LineString", "LinearRing"}:
        return list(geometry.coords)
    return [point for part in geometry.geoms for point in _unexpected_contacts(part, junctions)]


def _topology_conflicts(curve, line, earlier, vertices):
    conflicts = []
    if not line.is_simple:
        # Noding splits the curve at its self-crossings, including touches at existing vertices.
        original_ends = {tuple(curve[0]), tuple(curve[-1])}
        conflicts.extend(point for part in shapely.node(line).geoms
                         for point in (part.coords[0], part.coords[-1]) if point not in original_ends)
        if not conflicts:
            conflicts.extend(map(tuple, curve))
    for previous, previous_vertices in earlier:
        common = vertices & previous_vertices
        contacts = shapely.intersection(line, previous)
        conflicts.extend(_unexpected_contacts(contacts, common))
    return conflicts


def fit_tracks(grid, land):
    """Return dense, tangent-continuous XZ tracks with exact route junctions, sites and ends.

    Tight corridors and extra crossings get more local control points. Report
    a conflict if the fit cannot preserve ground, grade and route topology.
    """
    # Use the same triangle mesh height interpolation as the generated 3D terrain.
    surface = Surface(grid, None)
    region, water = _dry_region(grid)
    portals = {(entry["x"], entry["z"]) for entry in land.get("connections", ())
               if entry["kind"] == "greyhaven-boundary"}
    uses = Counter(point for lane in land["lanes"] for point in set(map(tuple, lane)))
    anchored = {point for point, count in uses.items() if count > 1}
    anchored.update((site["x"], site["z"]) for site in land.get("sites", ()))
    fitted = []
    earlier = []
    for lane in land["lanes"]:
        vertices = set(map(tuple, lane))
        raw = np.asarray(lane, dtype=float)
        if len(raw) < 2:
            raise ValueError("A haul track needs two distinct vertices")
        index = _stations(raw)
        if np.any(np.diff(index) <= 0):
            raise ValueError("A haul track repeats adjacent vertices")
        pinned = np.array([tuple(point) in anchored for point in raw])
        pinned[[0, -1]] = True
        local = np.array([])
        for spacing, blur in ((34, 20), (34, 20), (27, 15), (22, 12), (16, 8), (12, 5), (10, 2)):
            curve = _fit(raw, index, pinned, spacing, blur, local)
            unsafe = _failures(curve, region, water, surface, portals)
            line = shapely.LineString(curve)
            contacts = _topology_conflicts(curve, line, earlier, vertices)
            if not unsafe.any() and not contacts:
                break
            # Reinsert nearby raw controls in the short portions with limited clearance.
            bad = np.concatenate((curve[unsafe], np.asarray(contacts).reshape(-1, 2)))
            distance = np.linalg.norm(raw[:, None, :] - bad[None, :, :], axis=2)
            local = np.union1d(local, index[np.min(distance, axis=1) <= 1.6 * grid["cell"]])
        else:
            if contacts:
                raise ValueError(f"No haul spline preserves track junctions near {contacts[0]}")
            raise ValueError(f"No dry, grade-constrained haul spline near {bad[0].tolist()}")
        earlier.append((line, vertices))
        fitted.append(curve.tolist())
    return fitted
