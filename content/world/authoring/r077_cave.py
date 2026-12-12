"""An offline hill and open cave whose floor follows the graded atlas relief."""

from __future__ import annotations

import json
from hashlib import sha256
from math import atan2, cos, sin
from pathlib import Path

import numpy as np
import shapely

from r077_glb import Geometry, mesh_normals
from r077_surface import add_ground_overlay
from r077_tracks import sample_hermite

EXTERIOR_STATIONS = np.array([0, 3, 7, 11, 16, 20, 25, 32, 41, 49])
EXTERIOR_WIDTH = np.array([8.5, 10.1, 13.0, 15.0, 16.0, 15.5, 14.0, 11.0, 6.5, 0])
EXTERIOR_HEIGHT = np.array([4.75, 5.9, 7.5, 9.0, 9.85, 9.45, 7.9, 5.6, 2.45, 0])
CAVE_BUNDLE = "limestone-caves.kit"
ACCESS_WIDTH = 0.94
MAX_WALK_GRADE = 0.23
MAX_SUMMIT_GRADE = 0.55
CROWN_STATION = 16.0
ROOF_ANGLES = np.linspace(0, np.pi, 25)
ROOF_STATIONS = np.arange(1.0, EXTERIOR_STATIONS[-1], 0.5)
CREST_INDEX = int(np.searchsorted(ROOF_STATIONS, CROWN_STATION))


def frame(origin, direction, x, s):
    right = np.array([direction[1], -direction[0]])
    return np.asarray(origin) + np.asarray(x)[..., None] * right + np.asarray(s)[..., None] * direction


def vertical_profile(triangles, points):
    """Return the heights where each vertical column crosses the source triangles."""
    xz = triangles[..., [0, 2]]
    ab, ac = xz[:, 1] - xz[:, 0], xz[:, 2] - xz[:, 0]
    det = ab[:, 0] * ac[:, 1] - ab[:, 1] * ac[:, 0]
    denominator = np.where(np.abs(det) > 1e-10, det, 1)
    offsets = points[:, None, :] - xz[None, :, 0]
    u = (offsets[..., 0] * ac[:, 1] - offsets[..., 1] * ac[:, 0]) / denominator
    v = (ab[:, 0] * offsets[..., 1] - ab[:, 1] * offsets[..., 0]) / denominator
    inside = (np.abs(det) > 1e-10) & (u >= -1e-7) & (v >= -1e-7) & (u + v <= 1 + 1e-7)
    height = triangles[:, 0, 1] + u * (triangles[:, 1, 1] - triangles[:, 0, 1]) + v * (triangles[:, 2, 1] - triangles[:, 0, 1])
    return np.where(inside, height, np.nan)


def cave_kit(public):
    """Use published sockets and measure a continuous walk on the actual default-level GLTF meshes."""
    import trimesh
    from trimesh.resolvers import ZipResolver

    kit = (Path(public) / "scenery" / CAVE_BUNDLE).resolve()
    manifest = json.loads((kit / "manifest.json").read_text())
    attachment = next(attachment for item in manifest["assets"] for attachment in item["attachments"]
                      if attachment["name"] == "limestone-caves-descriptor")
    payload = (kit / attachment["path"]).read_bytes()
    if sha256(payload).hexdigest() != attachment["sha256"]:
        raise ValueError("The published cave opening descriptor differs from the bundle manifest")
    descriptor = json.loads(payload)
    assets = {asset["key"]: asset for asset in descriptor["assets"]}
    files = {item["key"]: item["path"] for item in manifest["assets"] if item["variant"] == "default"}
    modules, geometry, cutouts = [], [], []

    def rotate(vector, angle):
        x, y, z = np.moveaxis(np.asarray(vector), -1, 0)
        return np.stack((cos(angle) * x + sin(angle) * z, y, -sin(angle) * x + cos(angle) * z), axis=-1)

    def place(key, label, offset, yaw):
        file = files[f"{CAVE_BUNDLE}.{key}"]
        path = kit / file
        buffers = {}
        for entry in json.loads(path.read_text())["buffers"]:
            uri = entry["uri"]
            resource = (path.parent / uri).resolve()
            if not resource.is_relative_to(kit):
                raise ValueError(f"Cave buffer escapes its published bundle: {uri}")
            buffers[uri] = resource.read_bytes()
        model = trimesh.load_scene(path, resolver=ZipResolver(buffers), skip_materials=True, process=False).to_mesh()
        triangles = rotate(model.triangles, yaw) + offset
        geometry.append(triangles)
        modules.append({"part": label, "offset": offset.tolist(), "yaw": yaw,
                        "asset": f"scenery/{CAVE_BUNDLE}/{file}"})
        # Cut only under the published walk floor. The rest of the terrain still
        # meets the rock shoulders and retained surface hill.
        on_floor = (model.face_normals[:, 1] > 0.6) & (model.triangles[:, :, 1].max(axis=1) < 0.24)
        plan = shapely.union_all(shapely.polygons(triangles[on_floor][:, :, [0, 2]]))
        if label == "entrance":
            plan = plan.intersection(shapely.box(-2.4, 0, 2.4, 8.3))
        cutouts.append(plan)
        return offset, yaw

    def sockets(key):
        return {entry["name"]: entry for entry in assets[f"{CAVE_BUNDLE}.{key}"]["openings"]}

    def join(parent, outgoing, child, label):
        offset, yaw = parent
        incoming = sockets(child)["south"]
        if incoming["width"] != outgoing["width"] or incoming["height"] != outgoing["height"]:
            raise ValueError(f"Published cave sockets disagree at {label}")
        centre = offset + rotate(outgoing["position"], yaw)
        facing = rotate(outgoing["facing"], yaw)
        direction = atan2(-facing[0], -facing[2])
        if not np.allclose(rotate(incoming["facing"], direction), -facing, atol=1e-8):
            raise ValueError(f"Published cave socket faces the wrong direction at {label}")
        return place(child, label, centre - rotate(incoming["position"], direction), direction)

    # The published mound extends behind its socket into the chamber. Use the kit's
    # open tunnel instead, with a rock-framed threshold under the regional hill.
    tunnel_sockets = sockets("tunnel")
    entrance = place("tunnel", "entrance", -rotate(tunnel_sockets["south"]["position"], np.pi), np.pi)
    room_sockets = sockets("room-small")
    room, room_yaw = join(entrance, tunnel_sockets["north"], "room-small", "chamber")
    for side in ("east", "north", "west"):
        join((room, room_yaw), room_sockets[side], "cap", f"cap-{side}")

    geometry = np.concatenate(geometry)
    end = room[2]
    steps = np.linspace(0, end, int(np.ceil(end / 0.25)) + 1)
    profile = vertical_profile(geometry, np.c_[np.zeros(len(steps)), steps])
    floor = np.max(np.where(np.isfinite(profile) & (np.abs(profile) < 0.55), profile, -np.inf), axis=1)
    head = np.min(np.where(np.isfinite(profile) & (profile > floor[:, None] + 0.12), profile, np.inf), axis=1)
    headroom = float(np.min(head - floor))
    if np.any(~np.isfinite(floor)) or np.any(~np.isfinite(head[steps >= 0.65])) or headroom < 2.4:
        raise ValueError("Published cave kit has a floor or roof gap along the chamber walk")
    opening = shapely.union_all(cutouts).buffer(0.06).buffer(-0.06).simplify(0.025)
    floor_cut = max(shapely.get_parts(opening), key=lambda polygon: polygon.area)
    return {"modules": modules, "stations": steps, "floor": floor, "headroom": headroom,
            "cutout": np.asarray(floor_cut.exterior.coords),
            "mouthWidth": tunnel_sockets["south"]["width"],
            "chamberWidth": assets[f"{CAVE_BUNDLE}.room-small"]["bounds"]["max"][0]
                            - assets[f"{CAVE_BUNDLE}.room-small"]["bounds"]["min"][0]}


def footprint(mouth, direction):
    # Superset of the asymmetric brows and rounded shoulders of the generated hill.
    width = EXTERIOR_WIDTH + 0.6
    x = np.r_[width, -width[::-1], 0]
    s = np.r_[EXTERIOR_STATIONS, EXTERIOR_STATIONS[::-1], -1.35]
    return shapely.Polygon(frame(mouth, direction, x, s)).buffer(0.35)


def floor_y(surface, xz, lift):
    return surface.height_at(xz[..., 0], xz[..., 1]) + lift


def walk_profile(anchor, mouth, direction, run, surface, kit):
    s = np.linspace(-run, 0, int(np.ceil(run / 0.5)) + 1)
    xz = frame(mouth, direction, s * 0, s)
    xz[0] = anchor
    y = floor_y(surface, xz, 0.11)
    level = y[-1] - kit["floor"][0]
    chamber = kit["stations"]
    xz_inner = frame(mouth, direction, chamber * 0, chamber)
    y_inner = level + kit["floor"]
    return np.vstack([np.c_[xz[:, 0], y, xz[:, 1]],
                      np.c_[xz_inner[1:, 0], y_inner[1:], xz_inner[1:, 1]]]), len(s) - 1, float(level)



def summit_route(path, mouth_index, mouth, direction, surface, clear, hill):
    start = path[max(0, mouth_index - 14)]
    along = np.dot(start[[0, 2]] - mouth, direction)
    front = np.array([along, -6.5, 4, 16, 34, 46, 51.5, 52.5, EXTERIOR_STATIONS[-1]])
    outside = roof(surface, mouth, direction, ROOF_ANGLES)
    support = hill_triangles(surface, outside, mouth, direction)
    center = len(ROOF_ANGLES) // 2
    crest = CREST_INDEX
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


def place_cave(grid, land, surface, town, kit):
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
                    path, mouth_index, level = walk_profile(anchor, mouth, direction, run, surface, kit)
                    span = np.linalg.norm(np.diff(path[:, [0, 2]], axis=0), axis=1)
                    grades = np.abs(np.diff(path[:, 1])) / span
                    if np.max(grades[:mouth_index]) > MAX_WALK_GRADE or np.max(grades[mouth_index:]) > 0.55:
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
                        best = score, mouth, direction, path, mouth_index, grades, run, summit, summit_grade, level
    if best is None:
        raise ValueError("No dry, walkable cave footprint with a connected summit path fits beside an r077 haul track")
    _, mouth, direction, path, mouth_index, grades, run, summit_path, summit_grade, level = best
    hills = frame(mouth, direction, np.zeros(len(EXTERIOR_STATIONS)), EXTERIOR_STATIONS)
    apron = path[:mouth_index:5, [0, 2]]
    clearings = [*np.c_[hills, EXTERIOR_WIDTH + 2.0].tolist(), *np.c_[apron, np.full(len(apron), 2.5)].tolist()]
    summit = roof(surface, mouth, direction, np.array([np.pi / 2]))[CREST_INDEX, 0]
    clearings.extend([x, z, 2.4] for x, _, z in summit_path[::7])
    end = kit["stations"][-1]
    cutout = frame(mouth, direction, kit["cutout"][:, 0], kit["cutout"][:, 1])
    lantern = frame(mouth, direction, 0.94, end - 0.4)
    return {
        "id": "cave-01", "kind": "cave", "x": float(mouth[0]), "z": float(mouth[1]),
        "yaw": atan2(direction[0], direction[1]), "direction": direction.tolist(), "run": run,
        "lantern": [float(lantern[0]), level + float(kit["floor"][-1]) + 1.84, float(lantern[1])],
        "moduleHeight": level, "modules": kit["modules"], "terrainCutout": cutout.tolist(),
        "roadAnchor": path[0].tolist(), "mouth": path[mouth_index].tolist(), "mouthIndex": mouth_index,
        "chamber": path[-1].tolist(), "summit": summit.tolist(), "path": path.tolist(), "clearings": clearings,
        "summitPath": summit_path.tolist(), "maxSummitGradePercent": round(summit_grade * 100, 2),
        "minHeadroomMetres": kit["headroom"], "mouthWidthMetres": kit["mouthWidth"],
        "chamberWidthMetres": kit["chamberWidth"],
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
    hits = vertical_profile(tris, points)
    return np.maximum(floor_y(surface, points, 0), np.max(np.where(np.isfinite(hits), hits, -np.inf), axis=1))


def add_cave(scene, surface, cave):
    """Dress a regional hill and open-air approach around the published cave modules."""
    mouth = np.array([cave["x"], cave["z"]])
    direction = np.asarray(cave["direction"])
    angles = ROOF_ANGLES
    outside = roof(surface, mouth, direction, angles)
    hill, walking = Geometry(), Geometry()
    temper = np.sin(outside[..., 0] / 3.3) * np.cos(outside[..., 2] / 2.7)
    greenery = np.clip((np.sin(angles)[None, :] ** 2 + temper * 0.16 - 0.23) / 0.48, 0, 1)[..., None]
    outer_colour = (1 - greenery) * np.array([0.49, 0.46, 0.37]) + greenery * np.array([0.43, 0.47, 0.29])
    outer_colour += temper[..., None] * 0.035
    tint = 1 - (1 - outer_colour) * 0.30
    hill.add(outside.reshape(-1, 3), run_faces(*outside.shape[:2]), tint.reshape(-1, 3))
    rear, faces = rear_cap(surface, outside, mouth, direction)
    hill.add(rear, faces, (0.82, 0.82, 0.78))
    name = f"{cave['id']} hillside"
    scene.node(name, hill.mesh(scene, name))
    scene.terrain_material(name, "forest")
    # Mossy grass occupies the gentler crest, fading into the forest at the foot.
    # Lift only its visual layer; the surveyed overburden supports the climb.
    vertices = np.asarray(hill.vertices)
    faces = np.asarray(hill.faces)
    normals = mesh_normals(vertices, faces)
    rise = vertices[:, 1] - surface.height_at(vertices[:, 0], vertices[:, 2])
    coverage = np.clip((rise - 0.5) / 2.5, 0, 1) * np.clip((normals[:, 1] - 0.5) / 0.38, 0, 1)
    add_ground_overlay(scene, "Summit grass", "grass", vertices, faces, normals, np.asarray(hill.colours), coverage)

    path = np.asarray(cave["path"])
    approach = path[:cave["mouthIndex"] + 1]
    right = np.array([direction[1], -direction[0]])
    sides = np.array([ACCESS_WIDTH, 0, -ACCESS_WIDTH])
    strip = approach[:, None, [0, 2]] + sides[None, :, None] * right
    y = floor_y(surface, strip, 0.11)
    y[:, 1] = approach[:, 1]
    y[-1] = approach[-1, 1]
    walking.add(np.dstack((strip[..., 0], y, strip[..., 1])).reshape(-1, 3), run_faces(len(approach), 3),
                np.tile([[0.84, 0.80, 0.74], [0.96, 0.93, 0.88], [0.84, 0.80, 0.74]], (len(approach), 1)))
    name = f"{cave['id']} approach"
    scene.node(name, walking.mesh(scene, name, alpha=np.tile([0.34, 1, 0.34], len(approach))),
               extras={"terrainOverlay": True})
    scene.terrain_material(name, "path")
    for module in cave["modules"]:
        x, y, z = module["offset"]
        xz = frame(mouth, direction, x, z)
        yaw = cave["yaw"] + module["yaw"]
        scene.model(module["asset"], f"{cave['id']} module {module['part']}",
                    translation=[float(xz[0]), cave["moduleHeight"] + y, float(xz[1])],
                    rotation=[0, sin(yaw / 2), 0, cos(yaw / 2)])
    add_entrance_rocks(scene, surface, cave, mouth, direction)
    add_survey_fixtures(scene, cave, mouth, direction)
    support = hill_triangles(surface, outside, mouth, direction)
    add_summit_details(scene, surface, cave, support, direction)
    return support


def add_entrance_rocks(scene, surface, cave, mouth, direction):
    yaw = cave["yaw"]
    for i, (part, across, forward, scale, lift) in enumerate((
            ("block-1", -3.70, 0.38, [0.83, 1.34, 0.77], 0.32),
            ("block-1", 3.88, 0.64, [0.86, 1.38, 0.80], 0.37),
            ("ledge", 0.15, 0.50, [0.75, 0.89, 0.64], 3.61)), 1):
        xz = frame(mouth, direction, across, forward)
        base = cave["moduleHeight"] if part == "ledge" else float(floor_y(surface, xz, 0.0))
        scene.model(f"scenery/limestone-rocks.kit/scenes/limestone-rocks.kit.{part}/default.gltf",
                    f"{cave['id']} entrance rock {i}",
                    translation=[float(xz[0]), base + lift, float(xz[1])],
                    rotation=[0, sin(yaw / 2), 0, cos(yaw / 2)], scale=scale)


def add_survey_fixtures(scene, cave, mouth, direction):
    yaw = cave["yaw"]
    path = np.asarray(cave["path"][cave["mouthIndex"]:])
    stations = (path[:, [0, 2]] - mouth) @ direction
    for i, (s, side) in enumerate(((2.5, 1), (7.5, -1), (12.5, 1)), 1):
        xz = frame(mouth, direction, side * 1.35, s)
        scene.model("scenery/settlement.props/scenes/settlement.props.fingerpost/default.gltf",
                    f"{cave['id']} survey post {i}",
                    translation=[float(xz[0]), float(np.interp(s, stations, path[:, 1])), float(xz[1])],
                    rotation=[0, sin(yaw / 2), 0, cos(yaw / 2)], scale=[0.38, 0.48, 0.38])
    lantern = np.asarray(cave["lantern"])
    right = np.array([direction[1], 0, -direction[0]])
    # The published horn panes are centred at local (0, 2.525, 0.55) m.
    model_scale = 0.727
    base = lantern + right * 0.55 * model_scale - [0, 2.525 * model_scale, 0]
    yaw = atan2(-right[0], -right[2])
    scene.model("scenery/settlement.props/scenes/settlement.props.lantern-post/default.gltf",
                f"{cave['id']} lantern post", translation=base.tolist(),
                rotation=[0, sin(yaw / 2), 0, cos(yaw / 2)], scale=[model_scale] * 3)


def add_summit_details(scene, surface, cave, support, direction):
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
              np.tile(1 - (1 - colours) * 0.25, (len(points), 1)))
    name = "cave-01 summit footpath"
    scene.node(name, trail.mesh(scene, name, alpha=np.tile([0, 0.87, 1, 0.87, 0], len(points))),
               extras={"terrainOverlay": True})
    scene.terrain_material(name, "path")
    right = np.array([direction[1], -direction[0]])
    cairn_xz = np.asarray(cave["summit"])[[0, 2]] + right * 1.76 - direction * 0.50
    y = hill_height(surface, support, cairn_xz[None])[0]
    parent = scene.group(f"{cave['id']} summit cairn", translation=[float(cairn_xz[0]), float(y), float(cairn_xz[1])])
    rock = "scenery/limestone-rocks.kit/scenes/limestone-rocks.kit.block-3/default.gltf"
    for i, (rise, width, height) in enumerate(((0.10, 0.34, 0.2), (0.34, 0.27, 0.17),
                                              (0.55, 0.21, 0.15), (0.73, 0.16, 0.13),
                                              (0.87, 0.11, 0.10)), 1):
        angle = i * 0.74
        scene.model(rock, f"Cairn stone {i}", parent=parent,
                    translation=[0.03 * sin(angle), rise, 0.04 * cos(angle)],
                    rotation=[0, sin(angle / 2), 0, cos(angle / 2)], scale=[width, height, width])
