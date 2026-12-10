"""Verify the fitted kitchen garden against the emitted district and mesh."""

from math import cos, sin

import numpy as np
import shapely

from check_r077_hamlet import check_access
from r077_garden import PATH_NODE, SOIL_NODE
from r077_parameters import GARDEN_BED_COUNTS
from r077_hamlet import FENCE, MAX_GRADE
from r077_settlement_props import settlement_prop_model


def _hull(triangles):
    return shapely.MultiPoint(triangles[:, :, [0, 2]].reshape(-1, 2)).convex_hull


def _plan(path):
    return np.asarray(path)[:, [0, 2]]


def check_gate(footprint, gate, width, fences, path):
    opening = shapely.Point(gate)
    if not 1.7 <= width <= 2.0 or footprint.boundary.distance(opening) > .015:
        raise ValueError("Kitchen garden gate misses the fence boundary")
    rail = shapely.union_all(fences)
    if rail.distance(opening) < width / 2 - .09 or rail.intersects(path.buffer(.55, cap_style="flat")):
        raise ValueError("Kitchen garden fence blocks its walking gate")
    closed = footprint.boundary.difference(opening.buffer(width / 2 + .08))
    if closed.difference(rail.buffer(.10)).length > .12:
        raise ValueError("Kitchen garden perimeter is open away from its gate")


def _grade(path):
    points = np.asarray(path)
    run = np.linalg.norm(np.diff(points[:, [0, 2]], axis=0), axis=1)
    if not len(run) or np.any(run <= 0):
        raise ValueError("Kitchen garden path lacks usable stations")
    return float(np.max(abs(np.diff(points[:, 1])) / run))


def check_garden(scene, report, district, terrain, tracks, vertical_hits, public=None):
    summary = report["scene"]
    parameters = report.get("parameters", {})
    garden = summary.get("kitchenGarden")
    names = {name for name in scene.nodes if name.startswith("Kitchen garden ")}
    if not parameters.get("kitchenGarden", False):
        if garden or names:
            raise ValueError("Kitchen garden disagrees with the disabled garden operator")
        return None

    hamlet = summary["hamlet"]
    household = {item["id"]: item for item in hamlet["structures"] if item["kind"] == "house"}
    if not garden or garden["house"] not in household:
        raise ValueError("Kitchen garden is missing its fitted household")
    bed_source = parameters.get("gardenBedSource", "published")
    bed_model = settlement_prop_model("vegetable-bed", bed_source)
    source_bounds = None
    if public is not None and bed_source == "rebuilt":
        import trimesh
        source_bounds = trimesh.load_scene(public / bed_model, process=False, skip_materials=True).bounds[:, 1]
    beds, rail = garden["beds"], garden["fences"]
    expected = {SOIL_NODE, PATH_NODE, *[item["node"] for item in beds], *[item["node"] for item in rail]}
    if (len(beds) not in GARDEN_BED_COUNTS or len(beds) != parameters.get("gardenBeds", 4)
            or garden["trackNode"] != PATH_NODE or garden["soilNode"] != SOIL_NODE
            or len(expected) != len(beds) + len(rail) + 2 or names != expected):
        raise ValueError("Kitchen garden geometry and planted bed count disagree with the landscape receipt")

    plot = shapely.Polygon(garden["footprint"])
    width, length = garden["size"]
    if not plot.is_valid or abs(width - 6.2) > .01 or abs(plot.area - width * length) > .025:
        raise ValueError("Kitchen garden plot has the wrong dimensions")
    center = np.asarray(garden["center"])[[0, 2]]
    home = np.asarray(household[garden["house"]]["position"])[[0, 2]]
    if np.linalg.norm(center - home) > 16.02 or plot.centroid.distance(shapely.Point(center)) > .02:
        raise ValueError("Kitchen garden has no fitted plot beside the declared household")
    ground_triangles = scene.triangles("Atlas relief")
    ground = vertical_hits(ground_triangles)
    soil = scene.triangles(SOIL_NODE)
    if _hull(soil).hausdorff_distance(plot) > .025:
        raise ValueError("Kitchen garden soil disagrees with its fitted plot")
    for point in soil.reshape(-1, 3)[::9]:
        hits = ground.at(point)
        if not len(hits) or not .008 <= point[1] - max(hits) <= .075:
            raise ValueError("Kitchen garden soil is not seated on terrain")

    outer, *holes = [np.asarray(ring) / 100 for ring in terrain["ringsCm"]]
    world = shapely.Polygon(outer, holes)
    water = shapely.STRtree(shapely.polygons(scene.triangles("Atlas water")[:, :, [0, 2]]))
    haul = shapely.MultiLineString([_plan(path) for path in tracks]).buffer(2.45)
    clearings = [shapely.Point(site["x"], site["z"]).buffer(site["radius"] + 5.5) for site in report["sites"]]
    clearings.extend(shapely.Point(x, z).buffer(radius + 3.0) for name in ("town", "cave")
                     for x, z, radius in district[name]["clearings"])
    buildings = [_hull(scene.triangles("Town " + lot["id"])) for lot in district["town"]["buildings"]]
    buildings += [shapely.Polygon(item["footprint"]) for item in hamlet["structures"]]
    buildings += [_hull(scene.triangles(item["node"])) for item in hamlet["fences"]]
    route = garden["path"]
    path = shapely.LineString(_plan(route))
    corridor = path.buffer(.60, cap_style="flat")
    for use in (plot, corridor):
        if (not world.covers(use) or len(water.query(use, predicate="intersects"))
                or haul.intersects(use) or any(other.intersects(use) for other in [*buildings, *clearings])):
            raise ValueError("Kitchen garden occupies water, a working site, a structure or the haul corridor")
    if plot.intersects(shapely.MultiLineString([_plan(line) for line in hamlet["paths"]]).buffer(1.0)):
        raise ValueError("Kitchen garden interrupts an existing hamlet approach")
    if route[0] != garden["connection"] or route[-1] != garden["approach"] or garden["gate"] not in route:
        raise ValueError("Kitchen garden path does not reach its declared gate")
    grade = _grade(route)
    if grade > MAX_GRADE + 1e-5 or abs(100 * grade - garden["maxGradePercent"]) > .01:
        raise ValueError("Kitchen garden approach is too steep or misreported")
    access = {**hamlet, "paths": [*hamlet["paths"], route], "structures": [*hamlet["structures"], garden],
              "maxGradePercent": max(hamlet["maxGradePercent"], garden["maxGradePercent"])}
    check_access(access, tracks)
    if vertical_hits(scene.triangles(PATH_NODE)).support_error([route]) > .12:
        raise ValueError("Kitchen garden path has no baked walking surface")

    shapes = []
    for item in [*beds, *rail]:
        name = item["node"]
        wrapper = scene.doc["nodes"][scene.nodes[name]]
        is_bed = item in beds
        if wrapper.get("extras", {}).get("publishedScene") != (bed_model if is_bed else FENCE):
            raise ValueError(f"{name} uses the wrong settlement prop scene")
        triangles = scene.triangles(name)
        hull = _hull(triangles)
        footprint = shapely.Polygon(item["footprint"])
        if (not plot.buffer(.14).covers(hull) or hull.hausdorff_distance(footprint) > .12
                or hull.intersects(path.buffer(.55, cap_style="flat"))
                # Fence ends have half-posts which meet at the corners.
                or any(previous.intersection(hull).area > (.04 if i >= len(beds) else .005)
                       for i, previous in enumerate(shapes))):
            raise ValueError(f"{name} is misplaced or overlaps a walk or another object")
        shapes.append(hull)
        if is_bed:
            if (item["crops"] != ["cabbage", "carrot"] or abs(hull.area - 1.8) > .06
                    or not np.allclose(wrapper.get("translation", [0, 0, 0]), item["position"], atol=1e-5, rtol=0)):
                raise ValueError(f"{name} does not contain the measured full-size planted bed")
            low, high = triangles[:, :, 1].min(), triangles[:, :, 1].max()
            if source_bounds is not None:
                if not np.allclose([low, high], source_bounds + item["position"][1], rtol=0, atol=.015):
                    raise ValueError(f"{name} has a different height from its rebuilt crop source")
            elif bed_source == "published" and not .40 <= high - low <= .46:
                raise ValueError(f"{name} has a different vegetable bed height")
            for x, z in [*hull.exterior.coords, hull.centroid.coords[0]]:
                hits = ground.at([x, low, z])
                if not len(hits) or not -.025 <= max(hits) - low <= .18:
                    raise ValueError(f"{name} floats or sinks into the growing surface")
        else:
            x, z = hull.centroid.coords[0]
            hits = ground.at([x, 0, z])
            if not len(hits) or abs(max(hits) - item["position"][1]) > .10:
                raise ValueError(f"{name} does not follow the ground")
    check_gate(plot, np.asarray(garden["gate"])[[0, 2]], garden["gateWidth"], shapes[len(beds):], path)
    # The central aisle stays between the matched groups of full-size beds.
    centres = np.asarray([item["position"] for item in beds])[:, [0, 2]]
    centres -= np.asarray(garden["center"])[[0, 2]]
    right = np.array([cos(garden["yaw"]), -sin(garden["yaw"])])
    if not np.allclose(centres @ right, np.tile([-1.75, 1.75], len(beds) // 2), rtol=0, atol=.025):
        raise ValueError("Kitchen garden beds no longer flank the working aisle")
    return f"Checked {len(beds)} planted beds and a {garden['gateWidth']:.2f} m open gate beside {garden['house']}."
