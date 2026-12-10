"""Fit a small fenced household garden using the released Greyhaven planted bed."""

from math import pi

import numpy as np
import shapely

from r077_glb import Geometry
from r077_hamlet import FENCE, MAX_GRADE, PLOT_FENCE_MAX_GRADE, _position, fit_fence_lines
from r077_parameters import kitchen_garden_beds
from r077_residents import street_route
from r077_settlement_props import settlement_prop_model
from r077_town import _height, _perimeter, _spaced, _street, _world
from r077_tracks import TRACK_HALF_WIDTH, _dry_region


BED = settlement_prop_model("vegetable-bed")
SOIL_NODE = "Kitchen garden cultivated soil"
PATH_NODE = "Kitchen garden approach"
HALF_WIDTH = 3.1
GATE_HALF_WIDTH = 0.94


class GardenFitError(ValueError):
    """The hamlet has no suitable plot with a walkable approach."""


def _shape(count):
    rows = (np.arange(count // 2) - (count // 2 - 1) / 2) * 1.65
    half_depth = float(np.max(abs(rows)) + 1.55)
    return half_depth, [(x, z) for z in rows for x in (-1.75, 1.75)]


def _samples(world, half_depth):
    x, z = np.meshgrid(np.linspace(-HALF_WIDTH, HALF_WIDTH, 9), np.linspace(-half_depth, half_depth, 9))
    return world(np.column_stack((x.ravel(), z.ravel())))


def _plot(surface, x, z, yaw, count, available, occupied, walks):
    half_depth, offsets = _shape(count)

    def world(points):
        return _world(x, z, yaw, points)

    outline = world([[-HALF_WIDTH, -half_depth], [HALF_WIDTH, -half_depth],
                     [HALF_WIDTH, half_depth], [-HALF_WIDTH, half_depth]])
    footprint = shapely.Polygon(outline)
    margin = footprint.buffer(.22)
    if not available.covers(margin) or not occupied.disjoint(margin) or not walks.disjoint(margin):
        return None

    layout = _samples(world, half_depth)
    ground = _height(surface, layout).reshape(9, 9)
    if np.ptp(ground) > 0.95 or max(np.max(abs(np.diff(ground, axis=1))) / (HALF_WIDTH / 4),
                                  np.max(abs(np.diff(ground, axis=0))) / (half_depth / 4)) > .19:
        return None
    beds = []
    for i, (bx, bz) in enumerate(world(offsets), 1):
        bed = _perimeter(bx, bz, yaw, 1.8, 1)
        support = _height(surface, np.vstack((bed, [bx, bz])))
        if np.ptp(support) > .14:
            return None
        beds.append({"node": f"Kitchen garden bed-{i:02}", "position": [float(bx), float(min(support) - .015), float(bz)],
                     "footprint": bed.tolist(), "crops": ["cabbage", "carrot"]})

    side, front, gate = HALF_WIDTH, half_depth, GATE_HALF_WIDTH
    edges = [world(line) for line in [
        [(-side, -front), (side, -front)], [(side, -front), (side, front)],
        [(-side, -front), (-side, front)], [(-side, front), (-gate, front)],
        [(gate, front), (side, front)],
    ]]
    fences = fit_fence_lines(surface, edges, "Kitchen garden fence-", max_grade=PLOT_FENCE_MAX_GRADE)
    if fences is None:
        return None
    access = world([[0, front + 1.0], [0, front], [0, -front + .75]])
    return outline, beds, fences, access, float(np.ptp(ground))


def _approach(surface, access, existing, plot, available, occupied, fences):
    distances = np.linalg.norm(existing[:, [0, 2]] - access[0], axis=1)
    for i in np.argsort(distances, kind="stable")[:12]:
        if not .25 < distances[i] <= 13:
            continue
        start = existing[i]
        points = np.vstack((start[[0, 2]], access))
        line = shapely.LineString(points)
        if not line.is_simple or shapely.LineString(points[:2]).intersects(plot):
            continue
        corridor = line.buffer(.70, cap_style="flat")
        if not available.covers(corridor) or not occupied.disjoint(corridor) or not fences.disjoint(corridor):
            continue
        plan = _spaced(points, 0.65)
        heights = _height(surface, plan)
        run = np.linalg.norm(np.diff(plan, axis=0), axis=1)
        grade = np.max(abs(np.diff(heights)) / run)
        if grade > MAX_GRADE:
            continue
        return float(line.length), float(grade), np.c_[plan[:, 0], heights, plan[:, 1]].tolist()
    return None


def place_garden(grid, land, surface, hamlet, count):
    count = kitchen_garden_beds(count)
    if not hamlet or not any(item["kind"] == "house" for item in hamlet["structures"]):
        raise ValueError("The kitchen garden needs at least one fitted hamlet house")

    region, water = _dry_region(grid)
    works = [shapely.Point(site["x"], site["z"]).buffer(site["radius"] + 5.5) for site in land["sites"]]
    clearings = [shapely.Point(x, z).buffer(radius + 3.0) for district in ("town", "cave")
                 for x, z, radius in land["district"][district]["clearings"]]
    haul = shapely.MultiLineString(land["lanes"]).buffer(TRACK_HALF_WIDTH + .35)
    available = region.buffer(-2).difference(water.buffer(3)).difference(shapely.union_all([haul, *works, *clearings]))
    occupied = shapely.union_all([shapely.Polygon(item["footprint"]).buffer(.38)
                                  for item in [*hamlet["structures"], *hamlet["fences"]]])
    walks = shapely.MultiLineString([np.asarray(path)[:, [0, 2]] for path in hamlet["paths"]]).buffer(1.05)
    for shape in (available, occupied, walks):
        shapely.prepare(shape)
    existing = np.unique(np.concatenate(hamlet["paths"], axis=0), axis=0)
    half_depth, _ = _shape(count)
    best = None
    for house in (item for item in hamlet["structures"] if item["kind"] == "house"):
        hx, _, hz = house["position"]
        origin_yaw = house["yaw"]
        for radius in (5.5, 7.5, 9.5, 11.5, 13.5, 16):
            for turn in range(12):
                heading = origin_yaw + turn * pi / 6
                x, z = hx + radius * np.sin(heading), hz + radius * np.cos(heading)
                for quarter in (0, 1, -1, 2):
                    yaw = origin_yaw + quarter * pi / 2
                    fitted = _plot(surface, x, z, yaw, count, available, occupied, walks)
                    if fitted is None:
                        continue
                    outline, beds, fences, access, relief = fitted
                    plot = shapely.Polygon(outline)
                    fence_polygons = shapely.union_all([shapely.Polygon(fence["footprint"]) for fence in fences])
                    joined = _approach(surface, access, existing, plot, available, occupied, fence_polygons)
                    if joined is None:
                        continue
                    length, grade, path = joined
                    score = radius * .55 + length * .35 + relief * 5 + grade * 6
                    if best is not None and best[0] <= score:
                        continue
                    gate = _position(surface, access[1])
                    garden = {"house": house["id"], "center": _position(surface, (x, z)), "yaw": float(yaw),
                              "size": [2 * HALF_WIDTH, 2 * half_depth], "footprint": outline.tolist(),
                              "gate": gate, "gateWidth": 2 * GATE_HALF_WIDTH, "connection": path[0],
                              "approach": path[-1], "path": path, "maxGradePercent": round(100 * grade, 2),
                              "trackNode": PATH_NODE, "soilNode": SOIL_NODE, "beds": beds, "fences": fences}
                    best = score, garden
    if best is None:
        raise GardenFitError("No dry, walkable kitchen garden fits the hamlet; try fewer beds or change the works seed")
    garden = best[1]
    paths = [*hamlet["paths"], garden["path"]]
    garden["walkFromRoad"] = street_route(paths, hamlet["connection"], garden["approach"])
    return garden


def garden_clearances(garden):
    x, _, z = garden["center"]
    return [(x, z, float(np.linalg.norm(garden["size"]) / 2))]


def add_garden(scene, surface, garden, bed_source="published"):
    bed_model = settlement_prop_model("vegetable-bed", bed_source)
    x, _, z = garden["center"]
    yaw = garden["yaw"]
    width, depth = garden["size"]
    soil = Geometry()
    sx, sz = np.meshgrid(np.linspace(-width / 2, width / 2, 19), np.linspace(-depth / 2, depth / 2, 15))
    plan = _world(x, z, yaw, np.column_stack((sx.ravel(), sz.ravel())))
    height = _height(surface, plan) + .032
    ids = np.arange(sx.size).reshape(sx.shape)
    a, b, c, d = (values.ravel() for values in (ids[:-1, :-1], ids[:-1, 1:], ids[1:, 1:], ids[1:, :-1]))
    faces = np.vstack((np.column_stack((a, c, b)), np.column_stack((a, d, c))))
    tint = np.array([.56, .47, .36]) * (1 + .032 * np.sin(plan[:, 0] * 2.7 + plan[:, 1] * 1.21)[:, None])
    soil.add(np.c_[plan[:, 0], height, plan[:, 1]], faces, tint)
    scene.node(SOIL_NODE, soil.mesh(scene, SOIL_NODE), extras={"terrainOverlay": True})
    scene.terrain_material(SOIL_NODE, "mud")
    walkway = Geometry()
    alpha = _street(walkway, surface, garden["path"], .54, (.91, .86, .77))
    scene.node(PATH_NODE, walkway.mesh(scene, PATH_NODE, alpha=alpha), extras={"terrainOverlay": True})
    scene.terrain_material(PATH_NODE, "path")
    for item in garden["beds"]:
        scene.model(bed_model, item["node"], translation=item["position"], rotation=[0, np.sin(yaw / 2), 0, np.cos(yaw / 2)])
    for item in garden["fences"]:
        scene.model(FENCE, item["node"], translation=item["position"], rotation=item["rotation"], scale=item["scale"])
