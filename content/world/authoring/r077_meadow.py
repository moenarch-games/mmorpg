"""Fit a roadside hay meadow and seat the released Greyhaven haystacks."""

from math import atan2, cos, pi, sin

import numpy as np
import shapely

from r077_glb import Geometry
from r077_hamlet import FENCE, MAX_GRADE, PLOT_FENCE_MAX_GRADE, _position, fit_fence_lines
from r077_settlement_props import settlement_prop_model
from r077_parameters import hay_meadow_size, haystack_count
from r077_town import _height, _spaced, _street, _world
from r077_tracks import TRACK_HALF_WIDTH, _dry_region


HAYSTACK = settlement_prop_model("haystack")
PATH_NODE = "Hay meadow approach"
GATE_HALF_WIDTH = 1.60
PATH_HALF_WIDTH = 1.20
FIELD_SIZE = (22, 18)
# Bounds of the released hay skirt in projected local metres.
STACK_OUTLINE = [[-1.355, -1.315], [1.296, -1.315], [1.296, 1.3], [-1.355, 1.3]]


def _walk(surface, waypoints):
    plan = _spaced(waypoints, .60)
    heights = _height(surface, plan)
    run = np.linalg.norm(np.diff(plan, axis=0), axis=1)
    grade = float(np.max(abs(np.diff(heights)) / run))
    return np.c_[plan[:, 0], heights, plan[:, 1]].tolist(), grade


def _stacks(surface, world, yaw, half_width, half_depth, count, route, field):
    placements = []
    corridor = route.buffer(PATH_HALF_WIDTH + .4, cap_style="flat")
    stations = [(-.58, -.35), (.58, -.35), (-.58, .38), (.58, .38), (0, -.62),
                (-.34, -.62), (.34, -.62), (-.63, 0), (.63, 0), (0, -.29)]
    for u, v in stations:
        if len(placements) == count:
            break
        x, z = world([[u * half_width, v * half_depth]])[0]
        index = len(placements)
        orientation = yaw + (-.7, .45, 1.7, -.25, 2.45)[index]
        scale = (1, .95, 1.05, .91, 1.08)[index]
        outline = _world(x, z, orientation, np.asarray(STACK_OUTLINE) * scale)
        footprint = shapely.Polygon(outline)
        if not field.covers(footprint.buffer(.4)) or footprint.intersects(corridor) or any(
                footprint.distance(shapely.Polygon(item["footprint"])) < .5 for item in placements):
            continue
        ground = _height(surface, np.vstack((outline, .5 * (outline + np.roll(outline, 1, axis=0)), [x, z])))
        if np.ptp(ground) > .32:
            continue
        # The skirt is flat. Slight burial avoids a floating downhill edge on rough ground.
        placements.append({
            "node": f"Hay meadow haystack-{index + 1:02}",
            "position": [float(x), float(min(ground) - .025), float(z)],
            "footprint": outline.tolist(),
            "rotation": [0, sin(orientation / 2), 0, cos(orientation / 2)],
            "scale": [scale] * 3,
        })
    return placements


def _fit(surface, anchor, yaw, gap, size, count, available, road):
    width, depth = size
    half_width, half_depth = width / 2, depth / 2
    x, z = anchor - (gap + half_depth) * np.array([sin(yaw), cos(yaw)])

    def world(points):
        return _world(x, z, yaw, points)

    outline = world([[-half_width, -half_depth], [half_width, -half_depth],
                     [half_width, half_depth], [-half_width, half_depth]])
    footprint = shapely.Polygon(outline)
    margin = footprint.buffer(.8)
    if not available.covers(margin) or not road.disjoint(margin):
        return None

    gate, inside = world([[0, half_depth], [0, half_depth - 2.8]])
    waypoints = np.vstack((anchor, gate, inside))
    line = shapely.LineString(waypoints)
    corridor = line.buffer(PATH_HALF_WIDTH + .15, cap_style="flat")
    if not available.covers(corridor):
        return None
    # The approach may occupy the road shoulder at its start but cannot cross another lane.
    departure = shapely.LineString([line.interpolate(gap - 1), inside])
    if not road.disjoint(departure.buffer(PATH_HALF_WIDTH, cap_style="flat")):
        return None
    path, grade = _walk(surface, waypoints)
    if grade > MAX_GRADE:
        return None

    gx, gz = np.meshgrid(np.linspace(-half_width, half_width, 13), np.linspace(-half_depth, half_depth, 11))
    w = _height(surface, world(np.column_stack([gx.ravel(), gz.ravel()]))).reshape(gx.shape)
    maximum = max(np.max(abs(np.diff(w, axis=1))) / (width / 12),
                  np.max(abs(np.diff(w, axis=0))) / (depth / 10))
    if maximum > .25:
        return None
    stacks = _stacks(surface, world, yaw, half_width, half_depth, count, line, footprint)
    if len(stacks) != count:
        return None

    a, b, g = half_width, half_depth, GATE_HALF_WIDTH
    edges = [world(points) for points in [
        [(-a, b), (-a, -b), (a, -b), (a, b)],
        [(-a, b), (-g, b)],
        [(g, b), (a, b)],
    ]]
    fences = fit_fence_lines(surface, edges, "Hay meadow fence-", max_grade=PLOT_FENCE_MAX_GRADE)
    if fences is None:
        return None
    return float(np.ptp(w)), {
        "center": _position(surface, (x, z)), "yaw": yaw, "size": list(size), "footprint": outline.tolist(),
        "gate": _position(surface, gate), "gateWidth": 2 * GATE_HALF_WIDTH, "connection": path[0],
        "approach": path[-1], "path": path, "walkFromRoad": path, "maxGradePercent": round(100 * grade, 2),
        "trackNode": PATH_NODE, "pathWidth": 2 * PATH_HALF_WIDTH, "haystacks": stacks, "fences": fences,
    }


def _available_ground(grid, land, hamlet, garden):
    region, water = _dry_region(grid)
    district = land["district"]
    works = [shapely.Point(site["x"], site["z"]).buffer(site["radius"] + 5.5) for site in land["sites"]]
    clearings = [shapely.Point(x, z).buffer(radius + 3.0) for name in ("town", "cave")
                 for x, z, radius in district[name]["clearings"]]
    structures = [] if hamlet is None else [*hamlet["structures"], *hamlet["fences"]]
    paths = [] if hamlet is None else list(hamlet["paths"])
    for name in ("town", "cave"):
        place = district[name]
        paths.extend(place.get("streets", []))
        paths.extend(place[key] for key in ("path", "summitPath") if place.get(key))
    if garden:
        structures.append(garden)
        paths.append(garden["path"])
    occupied = [shapely.Polygon(item["footprint"]).buffer(1.25) for item in structures]
    occupied.extend(shapely.LineString(np.asarray(path)[:, [0, 2]]).buffer(1.15) for path in paths)
    return region.buffer(-2).difference(water.buffer(3)).difference(shapely.union_all([*works, *clearings, *occupied]))


class MeadowFitError(ValueError):
    """No plot satisfies the requested field and approach on this site."""


def place_meadow(grid, land, surface, hamlet, garden, *, scale, count):
    scale = hay_meadow_size(scale)
    count = haystack_count(count)
    size = tuple(d * scale for d in FIELD_SIZE)
    available = _available_ground(grid, land, hamlet, garden)
    road = shapely.MultiLineString(land["lanes"]).buffer(TRACK_HALF_WIDTH + .25)
    for shape in (available, road):
        shapely.prepare(shape)
    if hamlet:
        home = np.asarray(hamlet["connection"])[[0, 2]]
    else:
        town = land["district"]["town"]
        home = np.array([town["x"], town["z"]])
    candidates = []
    for line in land["lanes"]:
        lane = np.asarray(line, dtype=float)
        station = np.r_[0, np.cumsum(np.linalg.norm(np.diff(lane, axis=0), axis=1))]
        for i in np.unique(np.searchsorted(station, np.arange(10, station[-1] - 10, 4))):
            tangent = lane[min(i + 2, len(lane) - 1)] - lane[max(i - 2, 0)]
            heading = atan2(tangent[0], tangent[1])
            distance = np.linalg.norm(lane[i] - home)
            candidates.append((float(distance), lane[i], heading))
    best = None
    for distance, anchor, heading in sorted(candidates, key=lambda item: item[0]):
        distance_cost = distance * .10
        if best and distance_cost >= best[0]:
            break
        for turn in (pi / 2, -pi / 2, pi * .43, -pi * .43, pi * .57, -pi * .57):
            for gap in (5., 8., 11.):
                matched = _fit(surface, anchor, heading + turn, gap, size, count, available, road)
                if matched is None:
                    continue
                relief, meadow = matched
                score = distance_cost + 2 * relief + .25 * gap + .03 * meadow["maxGradePercent"]
                if best is None or score < best[0]:
                    best = score, meadow
    if best is None:
        raise MeadowFitError("No dry, walkable hay meadow fits beside the haul road; try a smaller meadow or change the works seed")
    return best[1]


def meadow_clearances(meadow):
    x, _, z = meadow["center"]
    return [(x, z, float(np.linalg.norm(meadow["size"]) / 2))]


def add_meadow(scene, surface, meadow, haystack_source="published"):
    walkway = Geometry()
    alpha = _street(walkway, surface, meadow["path"], PATH_HALF_WIDTH, (.91, .86, .77), edge_waver=0)
    scene.node(PATH_NODE, walkway.mesh(scene, PATH_NODE, alpha=alpha), extras={"terrainOverlay": True})
    scene.terrain_material(PATH_NODE, "path")
    haystack_model = settlement_prop_model("haystack", haystack_source)
    for path, items in [(haystack_model, meadow["haystacks"]), (FENCE, meadow["fences"])]:
        for item in items:
            scene.model(path, item["node"], translation=item["position"], rotation=item["rotation"], scale=item["scale"])
