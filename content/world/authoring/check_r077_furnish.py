"""Verify grounded cottage furnishings and access using the baked regional meshes."""

from collections import deque
from math import cos, sin

import numpy as np
import shapely

from r077_house import primary_door

from r077_settlement_props import COTTAGE_FURNITURE, WORKROOM_FURNITURE, settlement_prop_model

BODY_RADIUS = 0.35
WALK_GRID = 0.05
COTTAGE_SCENES = {kind: settlement_prop_model(kind, "rebuilt") for kind in COTTAGE_FURNITURE}

# Local XZ bounds and heights in metres of the reviewed, unscaled machines.
WORKROOM_BOUNDS = {
    "loom": ((-0.920, -0.292), (0.920, 0.267), 2.079),
    "spinning-wheel": ((-0.453, -0.166), (0.500, 0.220), 1.100),
}


def _route_clear(route, floor, obstacles):
    return (floor.covers(route) and floor.boundary.distance(route) >= BODY_RADIUS - 0.001
            and all(hull.distance(route) >= BODY_RADIUS - 0.001 for hull in obstacles))


def check_room_access(floor, threshold, inward, obstacles, targets, *, centre=None):
    """Prove body-width lattice paths from the entrance to the centre and each access point."""
    threshold = np.asarray(threshold)
    if centre is None:
        centre = shapely.Point(np.asarray(floor.bounds).reshape(2, 2).mean(axis=0))
    entry = next((point for depth in np.linspace(0, .71, 72)
                  if _route_clear(point := shapely.Point(threshold + np.asarray(inward) * depth), floor, obstacles)), None)
    if entry is None:
        raise ValueError("The entrance has no body-width passage")

    # Refine only when the coarse lattice cannot certify the route. A narrow
    # passage can fall between its samples even when the continuous path is clear.
    for step in (WALK_GRID, WALK_GRID / 2):
        reached_centre, reached_targets = _check_walk_grid(floor, entry, centre, obstacles, targets, step)
        if reached_centre and reached_targets:
            return
    if not reached_centre:
        raise ValueError("No verified body-width path from entrance to room centre")
    raise ValueError("No verified body-width path from entrance to a furniture use point")


def _check_walk_grid(floor, entry, centre, obstacles, targets, step):
    left, back, right, front = floor.bounds
    xs = np.arange(np.ceil(left / step), np.floor(right / step) + 1) * step
    zs = np.arange(np.ceil(back / step), np.floor(front / step) + 1) * step
    x, z = np.meshgrid(xs, zs)
    points = shapely.points(x, z)
    # Distance fields are 1-Lipschitz. This margin certifies the entire edge,
    # including the half-grid distance between two adjacent sampled points.
    margin = BODY_RADIUS + step / 2
    clear = shapely.contains_xy(floor, x, z) & (shapely.distance(points, floor.boundary) >= margin)
    for hull in obstacles:
        clear &= shapely.distance(points, hull) >= margin

    def nearby(point, mask):
        return [tuple(index) for index in np.argwhere(mask & (np.hypot(x - point.x, z - point.y) <= step * 2))
                if _route_clear(shapely.LineString([point, points[tuple(index)]]), floor, obstacles)]

    roots = nearby(entry, clear)
    reached = set(roots)
    pending = deque(roots)
    while pending:
        row, col = pending.popleft()
        for r, c in ((row - 1, col), (row + 1, col), (row, col - 1), (row, col + 1)):
            if 0 <= r < len(zs) and 0 <= c < len(xs) and clear[r, c] and (r, c) not in reached:
                reached.add((r, c))
                pending.append((r, c))
    visited = np.zeros_like(clear)
    for index in reached:
        visited[index] = True
    return bool(nearby(centre, visited)), all(nearby(target, visited) for target in targets)


def check_house_furniture(scene, item, hinge, *, hearth=False):
    name = item["node"]
    parts = {part["name"]: part for part in item["parts"]}
    selected = {kind: parts.get("furniture-" + kind) for kind in COTTAGE_FURNITURE}
    if not all(part and part["path"] == COTTAGE_SCENES[kind] for kind, part in selected.items()):
        raise ValueError(f"{name} has a missing or unexpected cottage furnishing")
    if hearth:
        matches = [part for part in item["parts"] if part["name"] == "furniture-hearth"]
        if len(matches) != 1 or matches[0]["path"] != settlement_prop_model("hearth", "rebuilt"):
            raise ValueError(f"{name} has a missing or unexpected hearth")
        selected["hearth"] = matches[0]
    floor = shapely.Polygon(item["floor"]["outline"])
    elevation = item["floor"]["elevation"]
    origin = np.asarray(item["position"])[[0, 2]]
    yaw = item["yaw"]
    c, s = cos(yaw), sin(yaw)
    rotation = np.array([[c, s], [-s, c]])

    def geometry(part):
        return np.concatenate(list(scene.triangle_parts(name, child=f"{name} / {part['name']}"))).reshape(-1, 3)

    leaf = primary_door(parts.values())
    actual_door = geometry(leaf)[:, [0, 2]]
    hinge = np.asarray(hinge)[[0, 2]]
    radius = np.linalg.norm(actual_door - hinge, axis=1).max()
    hulls, targets = [], []
    for kind, part in selected.items():
        if part.get("scale", [1, 1, 1]) != [1, 1, 1]:
            raise ValueError(f"{name} scales a cottage furnishing")
        vertices = geometry(part)
        hull = shapely.MultiPoint(vertices[:, [0, 2]]).convex_hull
        if abs(vertices[:, 1].min() - elevation) > 0.002 or not floor.covers(hull):
            raise ValueError(f"{name} has an ungrounded furnishing or one outside its floor")
        if hull.distance(shapely.Point(hinge)) < radius + 0.01:
            raise ValueError(f"{name} obstructs the door sweep")
        clearance = 0.295 if kind == "hearth" else 0.115
        if any(hull.distance(occupied) < clearance for occupied in hulls):
            raise ValueError(f"{name} has overlapping or cramped furniture")
        target = shapely.Point(origin + rotation @ np.asarray(part["access"]))
        if not BODY_RADIUS <= hull.distance(target) <= 0.65:
            raise ValueError(f"{name} has a detached furniture use point")
        if kind == "hearth":
            _check_hearth(scene, item, part, hull, target, floor)
        hulls.append(hull)
        targets.append(target)
    chair, table = selected["chair"], selected["table"]
    relative = np.asarray(table["position"])[[0, 2]] - np.asarray(chair["position"])[[0, 2]]
    facing = np.array([sin(chair["yaw"]), cos(chair["yaw"])])
    if np.dot(relative, facing) < 0.99 * np.linalg.norm(relative):
        raise ValueError(f"{name} dining chair faces away from the table")
    door_hull = shapely.MultiPoint(actual_door).convex_hull
    check_room_access(floor, np.asarray(item["floor"]["threshold"])[[0, 2]], (-s, -c),
                      [*hulls, door_hull], targets)
    return len(hulls)


def _check_hearth(scene, item, part, hull, target, floor):
    """Check exported fire, flue and smoke anchors against the actual placement."""
    name = item["node"]
    chimneys = [child for child in item["parts"] if "/outpost.kit.chimney/" in child["path"]]
    if len(chimneys) != 1:
        raise ValueError(f"{name} has no unique chimney for its hearth")

    def anchor(child, label):
        found = scene.anchors(name, label, child=f"{name} / {child['name']}")
        if len(found) != 1:
            raise ValueError(f"{name} has no unique {label} anchor")
        return np.asarray(found[0])

    fire = anchor(part, "fire")
    flue = anchor(part, "flue")
    smoke = anchor(chimneys[0], "smoke")
    yaw = item["yaw"] + part["yaw"]
    facing = np.array([sin(yaw), cos(yaw)])
    lateral = np.array([cos(yaw), -sin(yaw)])
    fire_plan, flue_plan, smoke_plan = (point[[0, 2]] for point in (fire, flue, smoke))
    centre = np.asarray(hull.centroid.coords[0])
    if (np.dot(np.asarray(floor.centroid.coords[0]) - centre, facing) <= 0
            or np.dot(np.asarray(target.coords[0]) - centre, facing) <= 0
            or hull.distance(floor.boundary) > 0.04):
        raise ValueError(f"{name} hearth does not face inward from the chimney wall")
    chimney_setback = np.dot(flue_plan - smoke_plan, facing)
    if (abs(np.dot(flue_plan - smoke_plan, lateral)) > 0.08
            or not 0.45 <= chimney_setback <= 1.1
            or abs(np.dot(fire_plan - flue_plan, lateral)) > 0.02
            or np.dot(fire_plan - flue_plan, facing) < 0.05
            or not fire[1] < flue[1] < smoke[1]):
        raise ValueError(f"{name} hearth fire and flue do not align with the chimney smoke")

def check_workroom_furniture(scene, item, board_surface) -> list[shapely.Point]:
    """Check the baked stations and return their world-space use targets."""
    name = item["node"]
    selected = {}
    for kind in WORKROOM_FURNITURE:
        matches = [part for part in item["parts"] if part["name"] == f"furniture-{kind}"]
        if len(matches) != 1 or matches[0]["path"] != settlement_prop_model(kind, "rebuilt"):
            raise ValueError(f"{name} has a missing or unexpected workroom {kind}")
        selected[kind] = matches[0]

    room = item["workroom"]
    floor = board_surface.intersection(shapely.Polygon(room["footprint"]))
    origin = np.asarray(item["position"])[[0, 2]]
    yaw = item["yaw"]
    rotation = np.array([[cos(yaw), sin(yaw)], [-sin(yaw), cos(yaw)]])
    # Allow submillimetre error at plank edges from GLB float32 positions.
    contact_surface = floor.buffer(0.0003)
    elevation = item["floor"]["elevation"]
    passage = np.asarray(room["passage"])[[0, 2]]
    side = 1 if room["side"] == "right" else -1
    # Keep one full standing body clear as it emerges beyond the partition.
    approach = passage + rotation[:, 0] * side * (item["floor"]["wallInset"] + BODY_RADIUS)
    door_route = shapely.LineString([passage, approach])

    def vertices(part):
        parts = list(scene.triangle_parts(name, child=f"{name} / {part['name']}"))
        if not parts or not any(len(triangles) for triangles in parts):
            raise ValueError(f"{name} has no baked geometry for {part['name']}")
        return np.concatenate(parts).reshape(-1, 3)

    domestic_names = {f"furniture-{kind}" for kind in COTTAGE_FURNITURE}
    domestic = [shapely.MultiPoint(vertices(part)[:, [0, 2]]).convex_hull
                for part in item["parts"] if part["name"] in domestic_names]
    hulls, targets = [], []
    for kind, part in selected.items():
        label = f"{name} workroom {kind}"
        points = vertices(part)
        plan = points[:, [0, 2]]
        position = origin + rotation @ np.asarray(part["position"])[[0, 2]]
        yaw = item["yaw"] + part["yaw"]
        facing = np.array([[cos(yaw), sin(yaw)], [-sin(yaw), cos(yaw)]])
        local = (plan - position) @ facing
        low, high, height = WORKROOM_BOUNDS[kind]
        if (part.get("scale", [1, 1, 1]) != [1, 1, 1]
                or not np.allclose([local.min(axis=0), local.max(axis=0)], [low, high], atol=0.015, rtol=0)
                or abs(np.ptp(points[:, 1]) - height) > 0.015):
            raise ValueError(f"{label} differs from its true-scale dimensions or orientation")

        hull = shapely.MultiPoint(plan).convex_hull
        if abs(points[:, 1].min() - elevation) > 0.002 or not contact_surface.covers(hull):
            raise ValueError(f"{label} has no board contact or extends outside the workroom floor")
        if hull.distance(door_route) < BODY_RADIUS - 0.001:
            raise ValueError(f"{label} obstructs the workroom door passage")
        if any(hull.distance(other) < 0.115 for other in hulls):
            raise ValueError(f"{label} crowds another workroom station")
        if any(hull.intersects(other) for other in domestic):
            raise ValueError(f"{label} overlaps domestic furniture")

        target_plan = origin + rotation @ np.asarray(part["access"])
        target = shapely.Point(target_plan)
        lateral, forward = (target_plan - position) @ facing
        if (abs(lateral) > 0.10 or forward <= local[:, 1].max()
                or not BODY_RADIUS <= hull.distance(target) <= 0.65
                or not floor.covers(target)):
            raise ValueError(f"{label} has no nearby use point in front of the machine")
        hulls.append(hull)
        targets.append(target)
    return targets
