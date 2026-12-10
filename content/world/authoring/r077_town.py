"""Place and stage a compact r077 working town on the fitted haul network."""

import json
from math import atan2, cos, pi, sin
from pathlib import Path

import numpy as np
import shapely

from r077_glb import Geometry
from r077_tracks import TRACK_HALF_WIDTH, _dry_region

# Width and depth describe the wall footprint. Yaw faces the front door.
LOTS = (
    ("forge", -12, 16, pi / 2, 10.4, 7.7, 2, "smithy"),
    ("house", 12, 15, -pi / 2, 7.6, 6.4, 2, "house"),
    ("storehouse", -12.8, 29, pi / 2, 9.0, 7.5, 3, "farmhouse"),
    ("house", 12.5, 30, -pi / 2, 8.6, 6.7, 3, "farmhouse"),
    ("house", -15.0, 44, pi / 2, 8.0, 6.6, 5, "house"),
    ("house", 15.0, 43, -pi / 2, 7.2, 6.7, 5, "farmhouse"),
    ("hall", 0, 57, pi, 13.0, 9.4, 5, "inn"),
)
MAIN_STREET = np.array([[0, 0], [0, 8], [0.8, 16], [1.4, 29], [0.7, 37], [0, 44]])
SQUARE_RADIUS = 8.0
OUTPOST_RECIPES = Path(__file__).resolve().parents[2] / "greyhaven" / "authoring" / "outpost-buildings.json"
OUTPOST_SIZES = {"house": (8, 6), "farmhouse": (8, 7), "smithy": (6, 7)}
INN_SIZE = (14, 10)
# The production hall asset is the Greyhaven inn shell and its companion meshes.
# Publish no door action for this scene. The closed leaf uses its authored hinge.
INN_HINGE = [-0.6, 0, 4.53]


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
    for kind, lx, lz, facing, w, d, junction, assembly in LOTS:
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
        shapes.append((plot, corners, kind, x, z, heading, w, d, door, junction, assembly))
    # The square is part of the street graph and every lane terminates at a door.
    paths = [main] + [np.array([main[junction], door]) for _, _, _, _, _, _, _, _, door, junction, _ in shapes]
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
    for i, (_, _, kind, x, z, heading, width, depth, _, _, assembly) in enumerate(shapes, 1):
        door = heights[i][-1]
        buildings.append({"id": f"{kind}-{i:02}", "kind": kind, "x": float(x), "z": float(z),
                          "yaw": heading, "width": width, "depth": depth, "door": door,
                          "height": door[1] - 0.09,
                          "assetAssembly": assembly})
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

def _rotation(yaw):
    return [0, sin(yaw / 2), 0, cos(yaw / 2)]


def _building_parts(assembly, templates):
    if assembly == "inn":
        for entry in ("shell", "roof", "ceiling", "furniture", "door"):
            path = f"buildings/greyhaven.inn/scenes/greyhaven.inn.{entry}/default.gltf"
            translation = INN_HINGE if entry == "door" else [0, 0, 0]
            yield path, entry, translation, 0
        return
    for part in templates[assembly]:
        key, _, variant = part["asset"].partition("/")
        path = f"buildings/outpost.kit/scenes/{key}/{variant or 'default'}.gltf"
        yield path, part["id"], [coordinate / 100 for coordinate in part["position"]], part["quarters"] * pi / 2


def _street(shape, surface, street, width, colour, *, edge_waver=.07):
    p = np.asarray(street)[:, [0, 2]]
    delta = np.gradient(p, axis=0)
    side = delta[:, [1, 0]] * [1, -1] / np.linalg.norm(delta, axis=1)[:, None]
    palette = np.asarray(colour) * np.array([0.87, 1, 1.06, 1, 0.86])[:, None]
    waver = 1 + edge_waver * np.sin(p[:, 0] / 2.7 + p[:, 1] / 6.1)
    x, z = (p[:, None, :] + (side * waver[:, None])[:, None, :]
            * np.linspace(-width, width, 5)[None, :, None]).transpose(2, 0, 1)
    vertices = np.stack((x, surface.height_at(x, z) + 0.065, z), axis=-1).reshape(-1, 3)
    row = np.arange(x.size).reshape(x.shape)
    a, b, c, d = row[:-1, :-1], row[:-1, 1:], row[1:, 1:], row[1:, :-1]
    faces = np.stack((np.stack((a, c, b), -1), np.stack((a, d, c), -1)), -2).reshape(-1, 3)
    grain = 0.015 * np.sin(p[:, 0] * 2.3 + p[:, 1] * 1.7)
    shape.add(vertices, faces, (palette + grain[:, None, None]).reshape(-1, 3))
    return np.broadcast_to([0, 0.93, 1, 0.93, 0], x.shape).ravel()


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
    coverage = [_street(ground, surface, street, 1.72 if i == 0 else 0.87, (0.95, 0.92, 0.88))
                for i, street in enumerate(town["streets"])]
    scene.node("Town streets", ground.mesh(scene, "Town streets", alpha=np.concatenate(coverage)),
               extras={"terrainOverlay": True})
    scene.terrain_material("Town streets", "path")
    square = Geometry()
    _square(square, surface, town["square"])
    scene.node("Town stone square", square.mesh(scene, "Town stone square"))
    templates = json.loads(OUTPOST_RECIPES.read_text())["templates"]
    for building in town["buildings"]:
        assembly = building["assetAssembly"]
        width, depth = INN_SIZE if assembly == "inn" else OUTPOST_SIZES[assembly]
        parent = scene.group(f"Town {building['id']}",
                             translation=[building["x"], building["height"], building["z"]],
                             rotation=_rotation(building["yaw"]),
                             scale=[min(building["width"] / width, 1.2), 1, building["depth"] / depth])
        for path, name, translation, yaw in _building_parts(assembly, templates):
            scene.model(path, name, parent=parent, translation=translation, rotation=_rotation(yaw))
