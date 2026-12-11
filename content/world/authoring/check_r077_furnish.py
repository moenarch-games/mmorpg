"""Verify grounded cottage furnishings and access using the baked regional meshes."""

from collections import deque
from math import cos, sin

import numpy as np
import shapely

from r077_house import primary_door

from r077_settlement_props import COTTAGE_FURNITURE, settlement_prop_model

BODY_RADIUS = 0.35
WALK_GRID = 0.05
COTTAGE_SCENES = {kind: settlement_prop_model(kind, "rebuilt") for kind in COTTAGE_FURNITURE}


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


def check_house_furniture(scene, item, hinge):
    name = item["node"]
    parts = {part["name"]: part for part in item["parts"]}
    selected = {kind: parts.get("furniture-" + kind) for kind in COTTAGE_FURNITURE}
    if not all(part and part["path"] == COTTAGE_SCENES[kind] for kind, part in selected.items()):
        raise ValueError(f"{name} has a missing or unexpected cottage furnishing")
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
    for part in selected.values():
        if part.get("scale", [1, 1, 1]) != [1, 1, 1]:
            raise ValueError(f"{name} scales a cottage furnishing")
        vertices = geometry(part)
        hull = shapely.MultiPoint(vertices[:, [0, 2]]).convex_hull
        if abs(vertices[:, 1].min() - elevation) > 0.002 or not floor.covers(hull):
            raise ValueError(f"{name} has an ungrounded furnishing or one outside its floor")
        if hull.distance(shapely.Point(hinge)) < radius + 0.01:
            raise ValueError(f"{name} obstructs the door sweep")
        if any(hull.distance(occupied) < 0.115 for occupied in hulls):
            raise ValueError(f"{name} has overlapping or cramped furniture")
        target = shapely.Point(origin + rotation @ np.asarray(part["access"]))
        if not BODY_RADIUS <= hull.distance(target) <= 0.65:
            raise ValueError(f"{name} has a detached furniture use point")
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
