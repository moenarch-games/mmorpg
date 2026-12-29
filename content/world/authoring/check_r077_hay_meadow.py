"""Measure the agricultural plot, cart corridor and released meshes in the baked candidate."""

import numpy as np
import shapely
from shapely.ops import substring

from r077_hamlet import FENCE
from r077_settlement_props import settlement_prop_model


def check_cart_route(meadow, tracks, field, rails, stacks, track_surface):
    path = np.asarray(meadow["walkFromRoad"])
    if path.ndim != 2 or path.shape[1] != 3 or len(path) < 3 or not np.isfinite(path).all():
        raise ValueError("Invalid meadow cart route")
    if (path.tolist() != meadow["path"] or path[0].tolist() != meadow["connection"]
            or path[-1].tolist() != meadow["approach"]):
        raise ValueError("Cart route and declared connections disagree")
    line = shapely.LineString(path[:, [0, 2]])
    gate = shapely.Point(np.asarray(meadow["gate"])[[0, 2]])
    if (min(np.linalg.norm(np.asarray(track)[:, [0, 2]] - path[0, [0, 2]], axis=1).min() for track in tracks) > .05
            or not field.contains(shapely.Point(line.coords[-1])) or field.covers(shapely.Point(line.coords[0]))
            or gate.distance(field.boundary) > .03 or gate.distance(line) > .03):
        raise ValueError("Cart route does not connect the road and meadow through the gate")
    run = np.linalg.norm(np.diff(path[:, [0, 2]], axis=0), axis=1)
    if np.any(run < 1e-5):
        raise ValueError("Degenerate cart route station")
    grade = 100 * np.max(abs(np.diff(path[:, 1])) / run)
    if grade > 22.01 or abs(grade - meadow["maxGradePercent"]) > .01:
        raise ValueError("Invalid reported cart grade")
    # Demand a continuous 2.36-metre tread through the actual baked triangles.
    # Trim the end caps by a few centimetres for GLB float quantization.
    core = substring(line, .04, line.length - .04).buffer(1.18, cap_style="flat")
    obstacles = shapely.union_all([*rails, *stacks])
    if not track_surface.buffer(.002).covers(core) or obstacles.intersects(core):
        raise ValueError("Baked cart tread is too narrow or obstructed")
    clear_width = 2 * gate.distance(shapely.union_all(rails))
    if clear_width < 2.8 or abs(clear_width - meadow["gateWidth"]) > .35:
        raise ValueError("Hay meadow fence blocks its cart gate")
    return clear_width


def check_hay_meadow(scene, report, tracks, vertical_hits):
    meadow = report["scene"].get("hayMeadow")
    params = report.get("parameters", {})
    names = {name for name in scene.nodes if name.startswith("Hay meadow ")}
    if not params.get("hayMeadow", False):
        if meadow or names:
            raise ValueError("Disabled hay meadow left geometry behind")
        return None
    if not meadow or not meadow["fences"] or len(meadow["haystacks"]) != params["haystacks"]:
        raise ValueError("Meadow and requested stack count disagree")
    haystack_model = settlement_prop_model("haystack", params.get("haystackSource", "published"))
    items = [*meadow["haystacks"], *meadow["fences"]]
    if names != {meadow["trackNode"], *[item["node"] for item in items]} or len(names) != len(items) + 1:
        raise ValueError("Unexpected or missing meadow geometry")
    field = shapely.Polygon(meadow["footprint"])
    width, depth = meadow["size"]
    if (not field.is_valid or width <= 0 or depth <= 0 or abs(field.area - width * depth) > .05
            or not np.allclose([width, depth], np.array([22., 18.]) * params["meadowSize"])):
        raise ValueError("Exported meadow dimensions disagree with its workflow")
    water = shapely.STRtree(shapely.polygons(scene.triangles("Atlas water")[:, :, [0, 2]]))
    hamlet = report["scene"].get("hamlet") or {}
    buildings = list(hamlet.get("structures", []))
    garden = report["scene"].get("kitchenGarden")
    if garden:
        buildings.append(garden)
    if len(water.query(field, predicate="intersects")) or any(
            field.intersects(shapely.Polygon(b["footprint"])) for b in buildings):
        raise ValueError("Hay meadow intersects water or occupied land")
    ground = vertical_hits(scene.triangles("Atlas relief"))
    stacks, rails = [], []
    for item in items:
        name = item["node"]
        wrapper = scene.doc["nodes"][scene.nodes[name]]
        is_stack = item in meadow["haystacks"]
        expected = haystack_model if is_stack else FENCE
        if wrapper.get("extras", {}).get("publishedScene") != expected:
            raise ValueError(f"{name} has the wrong released source")
        triangles = scene.triangles(name)
        hull = shapely.MultiPoint(triangles[:, :, [0, 2]].reshape(-1, 2)).convex_hull
        if not shapely.Polygon(item["footprint"]).buffer(.13).covers(hull) or not field.buffer(.20).covers(hull):
            raise ValueError(f"{name} lies outside its footprint")
        if is_stack:
            base = triangles[:, :, 1].min()
            hits = ground.at(item["position"])
            if not len(hits) or not -.09 <= max(hits) - base <= .38 or any(hull.intersects(other) for other in stacks):
                raise ValueError(f"{name} floats, is buried or overlaps another stack")
            stacks.append(hull)
        else:
            rails.append(hull)
    track = scene.triangles(meadow["trackNode"])
    tread = shapely.union_all(shapely.polygons(track[:, :, [0, 2]]), grid_size=.0001)
    gap = check_cart_route(meadow, tracks, field, rails, stacks, tread)
    if vertical_hits(track).support_error([meadow["path"]]) > .12:
        raise ValueError("Cart track does not support its reported route")
    return f"Measured {field.area:.1f} m² of meadow, {len(stacks)} fitted haystacks and a {gap:.2f} m cart gate."
