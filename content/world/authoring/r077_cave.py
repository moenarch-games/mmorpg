"""An offline hill and open cave whose floor follows the graded atlas relief."""

from __future__ import annotations

from math import atan2

import numpy as np
import shapely

from r077_glb import Geometry
from r077_tracks import sample_hermite

EXTERIOR_STATIONS = np.array([0, 3, 7, 11, 16, 20, 25, 32, 41, 49])
EXTERIOR_WIDTH = np.array([8.5, 10.1, 13.0, 15.0, 16.0, 15.5, 14.0, 11.0, 6.5, 0])
EXTERIOR_HEIGHT = np.array([4.75, 5.9, 7.5, 9.0, 9.85, 9.45, 7.9, 5.6, 2.45, 0])
INNER_STATIONS = np.linspace(0, 25, 51)
PROFILE_STATIONS = [0, 2, 5, 9, 13, 17, 20, 23, 25]
ACCESS_WIDTH = 0.94
MAX_WALK_GRADE = 0.23
MAX_SUMMIT_GRADE = 0.55
CROWN_STATION = 16.0
ROOF_ANGLES = np.linspace(0, np.pi, 25)
ROOF_STATIONS = np.arange(0, EXTERIOR_STATIONS[-1], 0.5)


def frame(origin, direction, x, s):
    right = np.array([direction[1], -direction[0]])
    return np.asarray(origin) + np.asarray(x)[..., None] * right + np.asarray(s)[..., None] * direction


def inner_profile(s):
    width = np.interp(s, PROFILE_STATIONS, [2.26, 2.21, 2.19, 2.34, 3.28, 4.65, 5.55, 4.62, 3.45])
    crown = np.interp(s, PROFILE_STATIONS, [3.65, 3.60, 3.42, 3.75, 4.06, 4.90, 5.30, 4.90, 4.10])
    bend = np.interp(s, PROFILE_STATIONS, [0, 0.05, 0.44, 1.23, 1.58, 0.78, -0.65, -1.17, -1.34])
    return width, crown, bend


def footprint(mouth, direction):
    # Superset of the asymmetric brows and rounded shoulders of the generated hill.
    width = EXTERIOR_WIDTH + 0.6
    x = np.r_[width, -width[::-1], 0]
    s = np.r_[EXTERIOR_STATIONS, EXTERIOR_STATIONS[::-1], -1.35]
    return shapely.Polygon(frame(mouth, direction, x, s)).buffer(0.35)


def floor_y(surface, xz, lift):
    return surface.height_at(xz[..., 0], xz[..., 1]) + lift


def walk_profile(anchor, mouth, direction, run, surface):
    s = np.linspace(-run, 0, int(np.ceil(run / 0.5)) + 1)
    xz = frame(mouth, direction, s * 0, s)
    xz[0] = anchor
    y = floor_y(surface, xz, np.interp(s, [-run, 0], [0.11, 0.15]))
    approach = np.c_[xz[:, 0], y, xz[:, 1]]
    s = INNER_STATIONS[INNER_STATIONS <= 20]
    _, _, bend = inner_profile(s)
    xz = frame(mouth, direction, bend, s)
    y = floor_y(surface, xz, 0.15)
    return np.vstack([approach, np.c_[xz[1:, 0], y[1:], xz[1:, 1]]]), len(approach) - 1



def summit_route(path, mouth_index, mouth, direction, surface, clear, hill):
    start = path[max(0, mouth_index - 14)]
    along = np.dot(start[[0, 2]] - mouth, direction)
    front = np.array([along, -6.5, 4, 16, 34, 46, 51.5, 52.5, EXTERIOR_STATIONS[-1]])
    outside = roof(surface, mouth, direction, ROOF_ANGLES)
    support = hill_triangles(surface, outside, mouth, direction)
    center = len(ROOF_ANGLES) // 2
    crest = 2 * int(CROWN_STATION)
    ridge = outside[crest:, center][:, [0, 2]][::-1]
    taper = np.sin(np.linspace(0, np.pi, len(ridge))) ** 1.2
    sideways = 2.4 * taper * np.sin(np.linspace(0, 3.5 * np.pi, len(ridge)))
    ridge += sideways[:, None] * np.array([direction[1], -direction[0]])
    ridge[-1] = outside[crest, center, [0, 2]]
    ridge = ridge[np.r_[np.arange(0, len(ridge) - 1, 6), len(ridge) - 1]]
    right = np.array([direction[1], -direction[0]])
    core = hill.buffer(-1)
    for side in (-1, 1):
        course = frame(mouth, direction, side * np.array([0, 12, 19, 21, 21, 16, 10, 4, 0]), front)
        course[0] = start[[0, 2]]
        controls = np.vstack([course, ridge[1:]])
        stations = np.r_[0, np.cumsum(np.linalg.norm(np.diff(controls, axis=0), axis=1))]
        points = sample_hermite(controls, stations, {0: side * right, len(course) - 1: -direction}, step=0.5)
        route = shapely.LineString(points)
        reference = shapely.LineString(controls)
        # Allow the heel of the curve onto the low toe, while keeping the foot approach
        # outside the body of the hill and the entire tread inside the dry corridor.
        toe = np.flatnonzero(np.all(points == course[-1], axis=1))[0]
        if core.intersects(shapely.LineString(points[:toe])) or not clear.covers(route.buffer(0.8)):
            continue
        if not reference.buffer(1.6).covers(route):
            continue
        elevations = hill_height(surface, support, points)
        run = np.r_[0, np.cumsum(np.linalg.norm(np.diff(points, axis=0), axis=1))]
        elevations += (start[1] - elevations[0]) * np.clip(1 - run / 2.0, 0, 1)
        result = np.c_[points[:, 0], elevations, points[:, 1]]
        result[0] = start
        result[-1] = outside[crest, center]
        grade = np.max(np.abs(np.diff(result[:, 1])) / np.diff(run))
        if grade <= MAX_SUMMIT_GRADE:
            return result, float(grade)
    return None, None


def place_cave(grid, land, surface, town):
    """Find a dry hill footprint with a walkable approach from an exact haul-track point."""
    outline, *holes = grid["rings"]
    district = shapely.Polygon(outline, holes).buffer(-4)
    road_lines = [shapely.LineString(lane) for lane in land["lanes"]]
    roads = shapely.union_all(road_lines)
    separated_roads = roads.buffer(6)
    reserved = [
        shapely.Point(site["x"], site["z"]).buffer(site["radius"] + 12)
        for site in land["sites"]
    ]
    if town:
        reserved.extend(shapely.Point(x, z).buffer(radius + 8) for x, z, radius in town["clearings"])
    x, z = np.meshgrid(grid["x"], grid["z"])
    wet = grid["water"] | (land["cover"] == 4)
    half = grid["cell"] / 2 + 1
    reserved.extend(shapely.box(x[wet] - half, z[wet] - half, x[wet] + half, z[wet] + half))
    avoid = shapely.union_all(reserved)
    clear = district.difference(avoid)
    shapely.prepare(clear)
    shapely.prepare(separated_roads)
    best = None
    for lane in land["lanes"]:
        positions = np.asarray(lane)
        stations = np.r_[0, np.cumsum(np.linalg.norm(np.diff(positions, axis=0), axis=1))]
        for i in np.unique(np.searchsorted(stations, np.arange(12, stations[-1] - 12, 12))):
            anchor = positions[i]
            tangent = positions[i + 1] - positions[i - 1]
            tangent /= np.linalg.norm(tangent)
            if not shapely.covers(clear, shapely.Point(anchor)):
                continue
            for angle in np.deg2rad([62, 79, 96, 113, -62, -79, -96, -113]):
                direction = tangent * np.cos(angle) + np.array([tangent[1], -tangent[0]]) * np.sin(angle)
                for run in (19.0, 24.0, 29.0):
                    mouth = anchor + direction * run
                    path, mouth_index = walk_profile(anchor, mouth, direction, run, surface)
                    span = np.linalg.norm(np.diff(path[:, [0, 2]], axis=0), axis=1)
                    grades = np.abs(np.diff(path[:, 1])) / span
                    if np.max(grades) > MAX_WALK_GRADE:
                        continue
                    hill = footprint(mouth, direction)
                    spur = shapely.LineString([anchor, mouth]).buffer(ACCESS_WIDTH + 0.2)
                    if (not shapely.covers(clear, hill.union(spur)) or shapely.intersects(separated_roads, hill)
                            or roads.distance(shapely.LineString([anchor + 8 * direction, mouth])) < 2):
                        continue
                    average = np.mean(grades[:mouth_index])
                    # Favor a readable side spur with a little rise toward the cave, near but distinct from the road.
                    rise = path[mouth_index, 1] - path[0, 1]
                    score = 0.78 * max(grades) + average + 0.004 * run + 0.025 * abs(rise - 1.8)
                    if best is not None and score >= best[0]:
                        continue
                    summit, summit_grade = summit_route(path, mouth_index, mouth, direction, surface, clear, hill)
                    if summit is not None:
                        best = score, mouth, direction, path, mouth_index, grades, run, summit, summit_grade
    if best is None:
        raise ValueError("No dry, walkable cave footprint with a connected summit path fits beside an r077 haul track")
    _, mouth, direction, path, mouth_index, grades, run, summit_path, summit_grade = best
    hills = frame(mouth, direction, np.zeros(len(EXTERIOR_STATIONS)), EXTERIOR_STATIONS)
    apron = path[:mouth_index:5, [0, 2]]
    clearings = [*np.c_[hills, EXTERIOR_WIDTH + 2.0].tolist(), *np.c_[apron, np.full(len(apron), 2.5)].tolist()]
    summit = roof(surface, mouth, direction, np.array([np.pi / 2]))[2 * int(CROWN_STATION), 0]
    clearings.extend([x, z, 2.4] for x, _, z in summit_path[::7])
    widths, ceilings, _ = inner_profile(INNER_STATIONS)
    return {
        "id": "cave-01", "kind": "cave", "x": float(mouth[0]), "z": float(mouth[1]),
        "yaw": atan2(direction[0], direction[1]), "direction": direction.tolist(), "run": run,
        "lantern": lantern_position(surface, mouth, direction).tolist(),
        "roadAnchor": path[0].tolist(), "mouth": path[mouth_index].tolist(), "mouthIndex": mouth_index,
        "chamber": path[-1].tolist(), "summit": summit.tolist(), "path": path.tolist(), "clearings": clearings,
        "summitPath": summit_path.tolist(), "maxSummitGradePercent": round(summit_grade * 100, 2),
        "minHeadroomMetres": float(ceilings.min()), "mouthWidthMetres": float(widths[0] * 2),
        "chamberWidthMetres": float(widths.max() * 2),
        "maxApproachGradePercent": round(float(np.max(grades[:mouth_index])) * 100, 2),
        "maxInteriorGradePercent": round(float(np.max(grades[mouth_index:])) * 100, 2),
    }


def run_faces(rows, columns):
    indices = np.arange(rows * columns).reshape(rows, columns)
    a, b = indices[:-1, :-1], indices[:-1, 1:]
    c, d = indices[1:, 1:], indices[1:, :-1]
    return np.stack((np.stack((a, b, c), -1), np.stack((a, c, d), -1)), -2).reshape(-1, 3)


def roof(surface, mouth, direction, angles):
    s = ROOF_STATIONS[:, None]
    width = np.interp(s, EXTERIOR_STATIONS, EXTERIOR_WIDTH)
    crown = np.interp(s, EXTERIOR_STATIONS, EXTERIOR_HEIGHT)
    angle = angles[None, :]
    bow = 1 + 0.035 * np.sin(s / 4.5 + 2 * angle) * np.sin(angle) ** 2
    x = width * np.cos(angle) * bow
    # The outer brow leans forward at the mouth, then settles into the hillside.
    reach = s - 1.10 * np.exp(-s / 3.4) * np.sin(angle) ** 2
    xz = frame(mouth, direction, x, reach)
    rock = np.cos(angle) ** 2 * np.sin(angle) * crown * 0.11 * np.sin(0.52 * s + 5.3 * angle)
    lift = crown * np.sin(angle) ** 0.81 + rock - 0.18 * np.cos(angle) ** 12
    y = floor_y(surface, xz, lift)
    return np.dstack((xz[..., 0], y, xz[..., 1]))


def rear_cap(surface, outside, mouth, direction):
    x, z = frame(mouth, direction, 0, EXTERIOR_STATIONS[-1])
    tip = [x, float(surface.height_at(x, z)) - 0.11, z]
    vertices = np.vstack([tip, outside[-1]])
    faces = [(0, i, i + 1) for i in range(1, len(ROOF_ANGLES))]
    return vertices, faces


def hill_triangles(surface, outside, mouth, direction):
    roof_faces = run_faces(*outside.shape[:2])
    rear, rear_faces = rear_cap(surface, outside, mouth, direction)
    return np.vstack([outside.reshape(-1, 3)[roof_faces], rear[rear_faces]])


def hill_height(surface, tris, points):
    """Sample the actual upper roof triangles, with atlas height outside the hill."""
    xz = tris[..., [0, 2]]
    edge_ab, edge_ac = xz[:, 1] - xz[:, 0], xz[:, 2] - xz[:, 0]
    det = edge_ab[:, 0] * edge_ac[:, 1] - edge_ab[:, 1] * edge_ac[:, 0]
    weights = np.where(np.abs(det) > 1e-10, det, 1)
    offsets = points[:, None, :] - xz[None, :, 0]
    u = (offsets[..., 0] * edge_ac[:, 1] - offsets[..., 1] * edge_ac[:, 0]) / weights
    v = (edge_ab[:, 0] * offsets[..., 1] - edge_ab[:, 1] * offsets[..., 0]) / weights
    hit = (np.abs(det) > 1e-10) & (u >= -1e-7) & (v >= -1e-7) & (u + v <= 1 + 1e-7)
    elevation = tris[:, 0, 1] + u * (tris[:, 1, 1] - tris[:, 0, 1]) + v * (tris[:, 2, 1] - tris[:, 0, 1])
    return np.maximum(floor_y(surface, points, 0), np.max(np.where(hit, elevation, -np.inf), axis=1))


def inner_arch(surface, mouth, direction, angles):
    s = INNER_STATIONS[:, None]
    width, crown, bend = inner_profile(s)
    fluting = 1 + 0.13 * np.sin(s * 0.83 + 4 * angles) * np.sin(angles) ** 2
    x = bend + width * np.cos(angles) * fluting
    xz = frame(mouth, direction, x, s)
    # Irregular limestone ribs taper before the crown and floor, preserving walk clearance.
    relief = (0.25 * np.sin(s / 2.7 + 5.5 * angles) + 0.12 * np.cos(s * 0.79 - 7 * angles))
    relief *= np.sin(2 * angles) ** 2
    lift = crown * np.sin(angles) ** 0.59 + relief
    y = floor_y(surface, xz, 0.15 + lift)
    return np.dstack((xz[..., 0], y, xz[..., 1]))


def add_cave(scene, surface, cave):
    """Emit the hill, open stone arch, tunnel, chamber floor and access track in atlas space."""
    mouth = np.array([cave["x"], cave["z"]])
    direction = np.asarray(cave["direction"])
    angles = ROOF_ANGLES
    outside = roof(surface, mouth, direction, angles)
    inside = inner_arch(surface, mouth, direction, angles)
    hill = Geometry()
    stone = Geometry()
    walking = Geometry()
    temper = np.sin(outside[..., 0] / 3.3) * np.cos(outside[..., 2] / 2.7)
    greenery = np.clip((np.sin(angles)[None, :] ** 2 + temper * 0.16 - 0.23) / 0.48, 0, 1)[..., None]
    outer_colour = (1 - greenery) * np.array([0.49, 0.46, 0.37]) + greenery * np.array([0.43, 0.47, 0.29])
    outer_colour += temper[..., None] * 0.035
    hill.add(outside.reshape(-1, 3), run_faces(*outside.shape[:2]), outer_colour.reshape(-1, 3))
    rear, faces = rear_cap(surface, outside, mouth, direction)
    hill.add(rear, faces, (0.38, 0.38, 0.27))
    # Several uneven rock shelves bridge the roof brow to the open tunnel ring.
    face_rings = []
    for t, ledge in ((0, 0), (0.21, 0.68), (0.43, 0.24), (0.66, 0.53), (0.84, 0.24), (1, 0)):
        ring = outside[0] * (1 - t) + inside[0] * t
        crag = (0.71 + 0.30 * np.sin(7 * angles + 5 * t)) * np.sin(angles) ** 0.45
        ring[:, [0, 2]] -= (crag * ledge)[:, None] * direction
        ring[:, 1] += ledge * 0.21 * np.sin(11 * angles + 6 * t) * np.sin(angles)
        face_rings.append(ring)
    front = np.asarray(face_rings).reshape(-1, 3)
    beds = 0.052 * np.sin(front[:, 1] * 8 + front[:, 0] * 0.31 + front[:, 2] * 0.19)
    clefts = beds + np.tile(0.056 * np.sin(angles * 19), len(face_rings))
    tint = np.array([0.62, 0.58, 0.50]) + clefts[:, None]
    stone.add(front, run_faces(len(face_rings), len(angles))[:, ::-1], tint)
    depth = np.clip(INNER_STATIONS / 11, 0, 1)[:, None, None]
    stripes = (0.039 * np.sin(inside[..., 1] * 9 + inside[..., 0] * 0.43 + inside[..., 2] * 0.24)
               + 0.023 * np.sin(angles[None, :] * 31 - INNER_STATIONS[:, None] / 1.8))[..., None]
    inner_colour = np.array([0.56, 0.51, 0.43]) - depth * np.array([0.14, 0.13, 0.10]) + stripes
    stone.add(inside.reshape(-1, 3), run_faces(*inside.shape[:2])[:, ::-1], inner_colour.reshape(-1, 3))
    end_bend = inner_profile(INNER_STATIONS[-1])[2]
    tip = frame(mouth, direction, end_bend, INNER_STATIONS[-1] + 1.7)
    back = [tip[0], float(floor_y(surface, tip, 0.15)), tip[1]]
    stone.add([back, *inside[-1]], [(0, i + 1, i) for i in range(1, len(angles))], (0.30, 0.27, 0.23))
    path = np.asarray(cave["path"])
    mouth_index = cave["mouthIndex"]
    widths, _, bend = inner_profile(INNER_STATIONS)
    lateral = bend[:, None] + widths[:, None] * np.linspace(1, -1, 13)
    xz = frame(mouth, direction, lateral, INNER_STATIONS[:, None])
    floor = np.dstack((xz[..., 0], floor_y(surface, xz, 0.15), xz[..., 1]))
    walking.add(floor.reshape(-1, 3), run_faces(*floor.shape[:2]), (0.39, 0.35, 0.28))
    cap = len(floor[-1])
    walking.add([*floor[-1], back], [(i, i + 1, cap) for i in range(cap - 1)], (0.37, 0.34, 0.27))
    approach = path[:mouth_index + 1]
    right = np.array([direction[1], -direction[0]])
    sides = np.array([ACCESS_WIDTH, 0, -ACCESS_WIDTH])
    approach_xz = approach[:, [0, 2]]
    strip = approach_xz[:, None, :] + sides[None, :, None] * right
    y = np.c_[floor_y(surface, strip[:, 0], 0.10), approach[:, 1], floor_y(surface, strip[:, 2], 0.10)]
    walking.add(np.dstack((strip[..., 0], y, strip[..., 1])).reshape(-1, 3), run_faces(len(approach), 3),
                np.tile([[0.39, 0.38, 0.30], [0.51, 0.46, 0.36], [0.39, 0.38, 0.30]], (len(approach), 1)))
    limestone = Geometry()
    add_limestone(limestone, inside, direction)
    for name, geometry in [("cave-01 hillside", hill), ("cave-01 arch and chamber", stone),
                           ("cave-01 limestone ledges and mineral seams", limestone),
                           ("cave-01 approach and floor", walking)]:
        scene.node(name, geometry.mesh(scene, name))
    add_survey_fixtures(scene, surface, cave, mouth, direction)
    add_summit_details(scene, surface, cave, hill_triangles(surface, outside, mouth, direction), direction)


def lantern_position(surface, mouth, direction):
    s = 17.5
    width, _, bend = inner_profile(s)
    xz = frame(mouth, direction, bend + width * 0.43, s)
    return np.array([xz[0], float(floor_y(surface, xz, 1.94)), xz[1]])


def add_limestone(geometry, inside, direction):
    right = np.array([direction[1], 0, -direction[0]])
    # Limestone beds run for unequal stretches on either wall, with a bright calcite lip.
    for first, last, edge, side in ((1, 21, 2, 1), (12, 39, 5, 1), (26, 50, 3, 1),
                                    (3, 30, 20, -1), (18, 49, 17, -1), (23, 50, 21, -1)):
        stations = np.arange(first, last + 1)
        top = inside[stations, edge].copy()
        base = inside[stations, edge - side].copy()
        growth = np.sin(np.linspace(0, np.pi, len(stations))) ** 0.7
        rough = 0.75 + 0.18 * np.sin(stations * 0.84 + edge) + 0.14 * np.cos(stations * 1.58)
        reach = growth * rough
        lip = top - side * right * (0.36 * reach[:, None])
        lip[:, 1] -= 0.06 + reach * 0.19
        rim = lip * 0.94 + base * 0.06
        folded = np.stack((base, rim, lip, top), axis=1)
        if side < 0:
            folded = folded[:, ::-1]
        shade = 0.86 + 0.11 * np.sin(stations * 1.16 + edge)[:, None, None]
        beds = np.array([[0.44, 0.42, 0.36], [0.55, 0.52, 0.45],
                         [0.78, 0.73, 0.62], [0.51, 0.48, 0.41]])
        colours = (beds if side > 0 else beds[::-1]) * shade
        geometry.add(folded.reshape(-1, 3), run_faces(*folded.shape[:2])[:, ::-1], colours.reshape(-1, 3))


def add_survey_fixtures(scene, surface, cave, mouth, direction):
    from r077_scene import box, tube

    timber = Geometry()
    iron = Geometry()
    flame = Geometry()
    right = np.array([direction[1], 0, -direction[0]])
    along = np.array([direction[0], 0, direction[1]])

    def local_box(geometry, origin, size, colour):
        part = Geometry()
        box(part, (0, 0, 0), size, colour)
        axes = np.stack((right, [0, 1, 0], along))
        geometry.add(np.asarray(part.vertices) @ axes + origin, part.faces, part.colours)

    for s, side in ((2.5, 1), (7.5, -1), (12.5, 1)):
        width, _, bend = inner_profile(s)
        xz = frame(mouth, direction, bend + side * max(1.37, width * 0.63), s)
        base = np.array([xz[0], floor_y(surface, xz, 0.13), xz[1]])
        tube(timber, base, base + [0, 1.46, 0], 0.088, 0.041, (0.51, 0.34, 0.21), sides=5)
        local_box(timber, base + [0, 1.24, 0], (0.51, 0.14, 0.09), (0.74, 0.57, 0.34))
        local_box(timber, base + [0, 1.25, 0] - along * 0.053, (0.11, 0.085, 0.012), (0.87, 0.78, 0.51))
        local_box(timber, base + [0, 1.12, 0], (0.30, 0.065, 0.07), (0.67, 0.46, 0.28))

    lantern = np.asarray(cave["lantern"])
    post = lantern + right * 0.41
    base = post.copy()
    base[1] = floor_y(surface, base[[0, 2]], 0.10)
    head = post + [0, 0.42, 0]
    tube(timber, base, head, 0.14, 0.115, (0.52, 0.35, 0.21), sides=6)
    tube(timber, head + right * 0.08, lantern - right * 0.05 + [0, 0.42, 0], 0.055, 0.042, (0.58, 0.37, 0.22))
    tube(iron, lantern + [0, 0.22, 0], lantern + [0, 0.43, 0], 0.018, 0.018, (0.22, 0.17, 0.11))
    for y, lower, upper in ((-0.18, 0.16, 0.17), (0.13, 0.19, 0.11)):
        tube(iron, lantern + [0, y, 0], lantern + [0, y + 0.09, 0], lower, upper, (0.26, 0.18, 0.11))
    for angle in np.linspace(0, 2 * np.pi, 6, endpoint=False):
        radial = (np.cos(angle) * right + np.sin(angle) * along) * 0.15
        tube(iron, lantern + radial - [0, 0.17, 0], lantern + radial + [0, 0.16, 0], 0.017, 0.017, (0.20, 0.16, 0.1))
    tube(flame, lantern - [0, 0.09, 0], lantern + [0, 0.10, 0], 0.118, 0.097, (1.0, 0.82, 0.32))
    for name, shape in (("cave-01 timber survey stakes", timber), ("cave-01 lantern ironwork", iron)):
        scene.node(name, shape.mesh(scene, name))
    material = 0
    if hasattr(scene, "doc"):
        materials = scene.doc["materials"]
        material = len(materials)
        materials.append({"name": "Warm lantern", "emissiveFactor": [1, 0.46, 0.10],
                          "pbrMetallicRoughness": {"metallicFactor": 0, "roughnessFactor": 0.8}})
    name = "cave-01 lantern glass"
    scene.node(name, scene.mesh(name, flame.vertices, flame.faces, flame.colours, material))


def add_summit_details(scene, surface, cave, support, direction):
    from r077_scene import lobe

    points = np.asarray(cave["summitPath"])[:, [0, 2]]
    tangent = np.gradient(points, axis=0)
    right = tangent[:, [1, 0]] * [1, -1] / np.linalg.norm(tangent, axis=1)[:, None]
    section = np.array([0.38, 0.27, 0, -0.27, -0.38])
    width = 0.92 + 0.14 * np.sin(np.arange(len(points)) * 0.41)
    xz = points[:, None] + (right * width[:, None])[:, None] * section[None, :, None]
    xy = xz.reshape(-1, 2)
    elevation = np.concatenate([hill_height(surface, support, xy[i:i + 48]) for i in range(0, len(xy), 48)])
    elevation = elevation.reshape(xz.shape[:2]) + [0.018, 0.036, 0.046, 0.036, 0.018]
    trail = Geometry()
    colours = np.array([[0.46, 0.47, 0.30], [0.57, 0.52, 0.37], [0.63, 0.56, 0.43],
                        [0.57, 0.52, 0.37], [0.46, 0.47, 0.30]])
    trail.add(np.dstack((xz[..., 0], elevation, xz[..., 1])).reshape(-1, 3), run_faces(*xz.shape[:2]),
              np.tile(colours, (len(points), 1)))
    name = "cave-01 summit footpath"
    scene.node(name, trail.mesh(scene, name))
    cairn = Geometry()
    rng = np.random.default_rng(128)
    right = np.array([direction[1], -direction[0]])
    cairn_xz = np.asarray(cave["summit"])[[0, 2]] + right * 1.76 - direction * 0.50
    y = hill_height(surface, support, cairn_xz[None])[0]
    for i, (height, radius) in enumerate(((0.13, 0.56), (0.39, 0.43), (0.62, 0.34), (0.81, 0.27), (0.98, 0.16))):
        x, z = cairn_xz + rng.uniform(-0.09, 0.09, 2)
        colour = np.array([0.65, 0.62, 0.53]) * (0.92 + 0.035 * i)
        lobe(cairn, (x, y + height, z), (radius, 0.19, radius * 0.84), colour, rng, sides=7)
    name = "cave-01 summit cairn"
    scene.node(name, cairn.mesh(scene, name))
