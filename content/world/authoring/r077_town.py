"""Place and stage a compact r077 working town on the fitted haul network."""

from math import atan2, cos, pi, sin

import numpy as np
import shapely

from r077_glb import Geometry
from r077_tracks import TRACK_HALF_WIDTH, _dry_region

# Width and depth describe the wall footprint. Yaw faces the front door.
LOTS = (
    ("forge", -12, 16, pi / 2, 10.4, 7.7, 2),
    ("house", 12, 15, -pi / 2, 7.6, 6.4, 2),
    ("storehouse", -12.8, 29, pi / 2, 9.0, 7.5, 3),
    ("house", 12.5, 30, -pi / 2, 8.6, 6.7, 3),
    ("house", -15.0, 44, pi / 2, 8.0, 6.6, 5),
    ("house", 15.0, 43, -pi / 2, 7.2, 6.7, 5),
    ("hall", 0, 57, pi, 13.0, 9.4, 5),
)
MAIN_STREET = np.array([[0, 0], [0, 8], [0.8, 16], [1.4, 29], [0.7, 37], [0, 44]])
SQUARE_RADIUS = 8.0


def _world(x, z, yaw, points):
    u, v = np.moveaxis(np.asarray(points), -1, 0)
    return np.stack((x + cos(yaw) * u + sin(yaw) * v, z - sin(yaw) * u + cos(yaw) * v), axis=-1)


def _perimeter(x, z, yaw, width, depth):
    u, v = width / 2, depth / 2
    return _world(x, z, yaw, [(-u, -v), (u, -v), (u, v), (-u, v)])


def _spaced(points, step):
    ends = []
    for a, b in zip(points, points[1:]):
        n = max(1, int(np.ceil(np.linalg.norm(b - a) / step)))
        ends.extend(np.linspace(a, b, n + 1)[:-1])
    return np.array([*ends, points[-1]])


def _height(surface, points):
    return surface.height_at(points[:, 0], points[:, 1])


def _town_layout(origin, yaw, surface, region, water, network, workings):
    main = _world(*origin, yaw, MAIN_STREET)
    square = main[-1]
    square_area = shapely.Point(square).buffer(SQUARE_RADIUS, quad_segs=12)
    if not region.covers(square_area) or square_area.intersects(water) or square_area.intersects(network):
        return None
    shapes = []
    for kind, lx, lz, facing, w, d, junction in LOTS:
        x, z = _world(*origin, yaw, (lx, lz))
        heading = yaw + facing
        apron = _perimeter(x, z, heading, w + 2.4, d + 2.4)
        plot = shapely.Polygon(apron)
        if (not region.covers(plot) or plot.intersects(water) or plot.intersects(network)
                or any(plot.intersects(other[0]) for other in shapes)):
            return None
        if len(workings) and np.min(np.linalg.norm(workings[:, :2] - [x, z], axis=1) - workings[:, 2]) < 30:
            return None
        corners = _height(surface, apron)
        if np.ptp(corners) > 2.5:
            return None
        door = _world(x, z, heading, (0, d / 2 + 0.21))
        shapes.append((plot, corners, kind, x, z, heading, w, d, door, junction))
    # The square is part of the street graph and every lane terminates at a door.
    paths = [main] + [np.array([main[junction], door]) for _, _, _, _, _, _, _, _, door, junction in shapes]
    heights, longest_grade = [], 0.0
    for i, path in enumerate(paths):
        width = 1.86 if i == 0 else 0.95
        line = shapely.LineString(path)
        street = line.buffer(width, cap_style="flat")
        if not region.covers(street) or street.intersects(water):
            return None
        if i == 0:
            # The first six metres make the junction apron; afterward separate road and haul track.
            if shapely.LineString(path[1:]).buffer(width, cap_style="flat").intersects(network):
                return None
        elif street.intersects(network):
            return None
        for index, shape in enumerate(shapes, 1):
            # The final paved metre reaches the assigned doorway through its own apron.
            if i != index and street.intersects(shape[0]):
                return None
        path = _spaced(path, 1.25)
        y = _height(surface, path)
        grade = np.max(abs(np.diff(y)) / np.linalg.norm(np.diff(path, axis=0), axis=1))
        longest_grade = max(longest_grade, grade)
        if grade > 0.19:
            return None
        heights.append(np.c_[path[:, 0], y, path[:, 1]].tolist())
    square_profile = _height(surface, np.asarray(square_area.exterior.coords))
    if np.ptp(square_profile) > 2.0:
        return None
    sy = float(_height(surface, square[None, :])[0])
    score = sum(float(np.ptp(s[1])) for s in shapes) + 1.8 * np.ptp(square_profile) + longest_grade * 8
    if len(workings):
        score += np.mean(np.linalg.norm(workings[:, :2] - square, axis=1)) / 250
    buildings = []
    clearings = [[float(square[0]), float(square[1]), SQUARE_RADIUS + 2]]
    for i, (_, corners, kind, x, z, heading, width, depth, _, _) in enumerate(shapes, 1):
        door = heights[i][-1]
        buildings.append({"id": f"{kind}-{i:02}", "kind": kind, "x": float(x), "z": float(z),
                          "yaw": heading, "width": width, "depth": depth, "door": door,
                          "height": door[1] + 0.17, "foundation": float(min(corners) - 0.3)})
        clearings.append([float(x), float(z), float(np.hypot(width, depth) / 2 + 3)])
    for path in heights:
        clearings.extend([x, z, 4.1] for x, _, z in path[::4])
    return score, {"x": float(square[0]), "z": float(square[1]), "height": sy,
                   "connection": heights[0][0], "streets": heights, "buildings": buildings,
                   "square": {"x": float(square[0]), "y": sy, "z": float(square[1]),
                              "radius": SQUARE_RADIUS}, "clearings": clearings}


def place_town(grid, land, surface):
    """Find a small dry town on one exact fitted track vertex and return its review layout."""
    region, water = _dry_region(grid)
    lanes = [np.asarray(lane) for lane in land["lanes"]]
    if not lanes:
        raise ValueError("Town requires a connected haul track")
    network = shapely.MultiLineString(lanes).buffer(TRACK_HALF_WIDTH)
    workings = np.array([[s["x"], s["z"], s["radius"]] for s in land["sites"]])
    best = None
    for lane in lanes:
        station = np.r_[0, np.cumsum(np.linalg.norm(np.diff(lane, axis=0), axis=1))]
        for i in np.unique(np.searchsorted(station, np.arange(14, station[-1] - 14, 8))):
            origin = lane[i]
            tangent = lane[i + 3] - lane[i - 3]
            angle = atan2(tangent[0], tangent[1])
            for yaw in (angle + pi / 2, angle - pi / 2):
                candidate = _town_layout(origin, yaw, surface, region, water, network, workings)
                if candidate is not None and (best is None or candidate[0] < best[0]):
                    best = candidate
    if best is None:
        raise ValueError("No dry, gently graded town block connects to the haul tracks")
    return best[1]

PLASTER = ((0.79, 0.74, 0.62), (0.78, 0.67, 0.46), (0.74, 0.72, 0.63), (0.69, 0.69, 0.62))
CLAY = ((0.50, 0.34, 0.27), (0.63, 0.37, 0.28), (0.43, 0.39, 0.34), (0.56, 0.40, 0.30))
STONE = (0.57, 0.55, 0.49)
TIMBER = (0.29, 0.23, 0.17)


def _building(building, style):
    from r077_scene import box

    shape = Geometry()
    kind = building["kind"]
    hall, forge, store = kind == "hall", kind == "forge", kind == "storehouse"
    w, d = building["width"], building["depth"]
    wall = 4.65 if hall else 3.65 if store else 3.2 if forge else 3.55
    ridge = wall + d * (0.5 if hall or store else 0.43)
    footing = building["foundation"] - building["height"]
    box(shape, (0, (footing + 0.58) / 2, 0), (w + 0.18, 0.58 - footing, d + 0.18), STONE)
    box(shape, (0, (wall + 0.55) / 2, 0), (w, wall - 0.55, d), PLASTER[style])
    z = d / 2
    for side in (-1, 1):
        x = side * w / 2
        triangle = [(x, wall, -z), (x, wall, z), (x, ridge, 0)]
        shape.add(triangle if side < 0 else triangle[::-1], [[0, 1, 2]], PLASTER[style])
        # Sill, corner posts, intermediate posts and upper wall ties.
        for p in (-w / 2 + 0.17, -w * 0.28, w * 0.28, w / 2 - 0.17):
            box(shape, (p, (wall + 0.58) / 2, side * (z + 0.032)), (0.17, wall - 0.58, 0.12), TIMBER)
        for level in (0.62, wall - 0.14):
            box(shape, (0, level, side * (z + 0.045)), (w, 0.19, 0.18), TIMBER)
        if hall or store:
            box(shape, (0, 2.92, side * (z + 0.04)), (w, 0.17, 0.14), TIMBER)
    # Door surround, planks, iron latch and a low stone threshold.
    panel = 1.53 if hall or store else 1.14
    door_height = 2.53 if hall else 2.19
    box(shape, (0, door_height / 2, z + 0.055), (panel + 0.32, door_height, 0.14), TIMBER)
    for i in range(6):
        tone = 0.89 + 0.16 * ((i * 3 + style) % 7) / 6
        box(shape, ((i - 2.5) * panel / 6, door_height * 0.49, z + 0.141),
            (panel / 6 - 0.018, door_height - 0.25, 0.08), np.array((0.45, 0.34, 0.23)) * tone)
    box(shape, (panel * 0.34, 1.06, z + 0.20), (0.18, 0.071, 0.06), (0.21, 0.22, 0.21))
    box(shape, (0, 0.05, z + 0.31), (panel + 0.48, 0.25, 0.68), STONE)
    for side in (-1, 1):
        for x in (-w * 0.31, w * 0.31):
            sx = 1.14 if hall else 0.92
            level = 1.88 if forge else 2.01
            pigment = (0.26, 0.30, 0.29) if forge else (0.29, 0.33, 0.30)
            box(shape, (x, level, side * (z + 0.08)), (sx + 0.25, 1.37, 0.13), TIMBER)
            box(shape, (x, level, side * (z + 0.16)), (sx, 1.13, 0.05), pigment)
            for crossing in (-0.29, 0.29):
                box(shape, (x + crossing, level, side * (z + 0.2)),
                    (0.10, 1.17, 0.045), (0.52, 0.43, 0.31))
            box(shape, (x, level, side * (z + 0.22)), (sx, 0.10, 0.045), (0.52, 0.43, 0.31))
            box(shape, (x, level - 0.67, side * (z + 0.16)), (sx + 0.32, 0.10, 0.24), STONE)
    # Roof batten subdivisions provide colour variation at walk-up range.
    ew, ez = w / 2 + 0.45, z + 0.45
    for side in (-1, 1):
        for row in range(12):
            near, far = row / 12, (row + 1) / 12
            window = np.linspace(-ew, ew, max(5, int(w / 0.75) + 1))
            for col, (a, b) in enumerate(zip(window, window[1:])):
                roof = [(a, ridge - near * (ridge - wall + 0.16), side * near * ez),
                        (a, ridge - far * (ridge - wall + 0.16), side * far * ez),
                        (b, ridge - far * (ridge - wall + 0.16), side * far * ez),
                        (b, ridge - near * (ridge - wall + 0.16), side * near * ez)]
                tone = 0.90 + 0.14 * ((col * 5 + row * 7 + style * 3) % 11) / 10 + 0.04 * (row % 2)
                shape.quad(roof if side == 1 else roof[::-1], np.asarray(CLAY[style]) * tone)
        box(shape, (0, wall - 0.17, side * ez), (w + 0.9, 0.19, 0.18), TIMBER)
    box(shape, (0, ridge + 0.03, 0), (w + 0.95, 0.14, 0.21), np.asarray(CLAY[style]) * 0.84)
    if not store:
        cx, cz = (-0.24 * w, -0.17 * d)
        chimney = 1.46 if forge else 0.82 if hall else 0.64
        box(shape, (cx, (wall + ridge + 0.92) / 2, cz),
            (chimney, ridge + 0.92 - wall, chimney * 0.85), STONE)
        box(shape, (cx, ridge + 0.93, cz), (chimney + 0.24, 0.22, chimney * 0.85 + 0.24), (0.42, 0.40, 0.36))
    if forge:
        # Open work canopy and small forge-yard bench.
        for x in (-2.45, 2.45):
            box(shape, (x, 1.23, z + 2.34), (0.21, 2.46, 0.21), TIMBER)
        shape.quad([(-2.7, 2.90, z + 0.03), (-2.7, 2.39, z + 2.65),
                    (2.7, 2.39, z + 2.65), (2.7, 2.90, z + 0.03)], (0.35, 0.31, 0.27))
        box(shape, (0, 2.37, z + 2.61), (5.4, 0.16, 0.18), TIMBER)
        box(shape, (-1.79, 0.75, z + 1.4), (0.87, 0.89, 0.52), STONE)
        box(shape, (-1.79, 1.25, z + 1.4), (0.95, 0.16, 0.43), (0.34, 0.35, 0.33))
    if hall:
        for side in (-1, 1):
            x = side * 0.99
            box(shape, (x, 1.47, z + 0.51), (0.085, 1.18, 0.082), TIMBER)
            box(shape, (x, 1.42, z + 0.57), (0.53, 0.88, 0.059), (0.41, 0.40, 0.29))
    return shape


def _street(shape, surface, street, width, colour):
    p = np.asarray(street)[:, [0, 2]]
    delta = np.gradient(p, axis=0)
    side = delta[:, [1, 0]] * [1, -1] / np.linalg.norm(delta, axis=1)[:, None]
    palette = np.asarray(colour) * np.array([0.87, 1, 1.06, 1, 0.86])[:, None]
    waver = 1 + 0.07 * np.sin(p[:, 0] / 2.7 + p[:, 1] / 6.1)
    x, z = (p[:, None, :] + (side * waver[:, None])[:, None, :]
            * np.linspace(-width, width, 5)[None, :, None]).transpose(2, 0, 1)
    vertices = np.stack((x, surface.height_at(x, z) + 0.065, z), axis=-1).reshape(-1, 3)
    row = np.arange(x.size).reshape(x.shape)
    a, b, c, d = row[:-1, :-1], row[:-1, 1:], row[1:, 1:], row[1:, :-1]
    faces = np.stack((np.stack((a, c, b), -1), np.stack((a, d, c), -1)), -2).reshape(-1, 3)
    grain = 0.015 * np.sin(p[:, 0] * 2.3 + p[:, 1] * 1.7)
    shape.add(vertices, faces, (palette + grain[:, None, None]).reshape(-1, 3))


def _square(shape, surface, square):
    x, z, radius = square["x"], square["z"], square["radius"]
    rng = np.random.default_rng(1402)
    angles = np.arange(36) * 2 * pi / 36
    ring = np.stack((x + radius * np.sin(angles), z + radius * np.cos(angles)), axis=-1)
    layers = np.concatenate([np.array([[x, z]]), (ring - [x, z]) * 0.55 + [x, z], ring])
    y = _height(surface, layers) + 0.071
    faces = []
    for i in range(36):
        j = (i + 1) % 36
        faces += [(0, 1 + i, 1 + j), (1 + i, 37 + i, 37 + j), (1 + i, 37 + j, 1 + j)]
    shape.add(np.c_[layers[:, 0], y, layers[:, 1]], faces, (0.52, 0.48, 0.39))
    # Irregular laid setts in the square, with joints left between them.
    for iz, dz in enumerate(np.arange(-7.3, 7.5, 0.51)):
        for dx in np.arange(-7.3, 7.6, 0.68):
            dx += 0.33 * (iz % 2)
            if np.hypot(dx, dz) >= radius - 0.6:
                continue
            half = rng.uniform([0.23, 0.17], [0.31, 0.22])
            corner = np.array([(-1, -1), (-1, 1), (1, 1), (1, -1)]) * half + [x + dx, z + dz]
            zheight = _height(surface, corner) + rng.uniform(0.083, 0.101)
            shape.quad(np.c_[corner[:, 0], zheight, corner[:, 1]],
                       np.array((0.62, 0.59, 0.50)) * rng.uniform(0.87, 1.08))


def add_town(scene, surface, town):
    """Export the town streets, stone square and individual dressed buildings to the scene."""
    ground = Geometry()
    for i, street in enumerate(town["streets"]):
        _street(ground, surface, street, 1.72 if i == 0 else 0.87, (0.63, 0.55, 0.43))
    _square(ground, surface, town["square"])
    scene.node("Town streets and stone square", ground.mesh(scene, "Town streets and stone square"))
    for i, building in enumerate(town["buildings"]):
        shape = _building(building, i % len(CLAY))
        name = f"Town {building['id']}"
        yaw = building["yaw"]
        scene.node(name, shape.mesh(scene, name), translation=[building["x"], building["height"], building["z"]],
                   rotation=[0, sin(yaw / 2), 0, cos(yaw / 2)])
