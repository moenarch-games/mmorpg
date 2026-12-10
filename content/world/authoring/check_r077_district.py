# /// script
# requires-python = ">=3.11"
# dependencies = ["numpy>=2", "shapely>=2.1,<3"]
# ///
"""Check a baked r077 district without importing its generator or reading source terrain."""

import argparse
from collections import defaultdict, deque
import hashlib
import json
from math import dist, inf
from pathlib import Path
import struct

import numpy as np
import shapely


def require(condition, message):
    if not condition:
        raise ValueError(message)


def station(point):
    return tuple(round(value, 6) for value in point)


def path_length(path):
    return sum(dist(a, b) for a, b in zip(path, path[1:]))


def check_routes(district, tracks):
    town, cave = district["town"], district["cave"]
    track_vertices = {(x, z): (x, y, z) for track in tracks for x, y, z in map(station, track)}
    links = []
    for entrance in (town["connection"], cave["roadAnchor"]):
        x, y, z = station(entrance)
        track = track_vertices.get((x, z))
        require(track is not None and abs(track[1] - y) <= 0.25, f"Endpoint misses haul track at {entrance}")
        links.append([track, (x, y, z)])

    graph = defaultdict(set)
    for path in [*tracks, *town["streets"], cave["path"], *links]:
        for a, b in zip(map(station, path), map(station, path[1:])):
            if a != b:
                graph[a].add(b)
                graph[b].add(a)
    square = station([town["x"], town["height"], town["z"]])
    chamber = station(cave["chamber"])
    path = list(map(station, district["townToChamber"]))
    require(path and (path[0], path[-1]) == (square, chamber), "Walk has incorrect endpoints")
    require(set(map(station, cave["path"])) <= set(path) and station(town["connection"]) in path,
            "Walk bypasses a required haul connection or cave approach")
    require(all(b in graph[a] for a, b in zip(path, path[1:])), "Walk leaves the exported network")

    # Independent FIFO label correction checks the generator's priority-queue search.
    distances = {square: 0.0}
    pending, queued = deque([square]), {square}
    while pending:
        a = pending.popleft()
        queued.remove(a)
        for b in graph[a]:
            alternative = distances[a] + dist(a, b)
            if alternative < distances.get(b, inf) - 1e-10:
                distances[b] = alternative
                if b not in queued:
                    pending.append(b)
                    queued.add(b)
    metres = path_length(path)
    require(abs(metres - distances.get(chamber, inf)) < 1e-5, "Walk is not the shortest connected route")
    require(round(metres, 1) == district["townToChamberMetres"], "Reported walk length disagrees with route")

    residents = district["residents"]
    doors = {station(building["door"]) for building in town["buildings"]}
    require(len(residents) == len(doors), "Resident count differs from the number of building doors")
    resident_doors = set()
    for person in residents:
        routine = list(map(station, person["route"]))
        require(routine and routine[-1] == square and all(b in graph[a] for a, b in zip(routine, routine[1:])),
                f"Resident {person['id']} leaves the walk network")
        resident_doors.add(routine[0])
    require(resident_doors == doors, "Resident routines do not cover every door")
    return metres


class ReviewMesh:
    """Decode the indexed, Y-up mesh and node transforms emitted by the review baker."""

    def __init__(self, path):
        with path.open("rb") as stream:
            magic, version, _ = struct.unpack("<4sII", stream.read(12))
            require(magic == b"glTF" and version == 2, "Expected a binary glTF 2 scene")
            size, chunk = struct.unpack("<I4s", stream.read(8))
            require(chunk == b"JSON", "GLB has no JSON chunk")
            self.doc = json.loads(stream.read(size))
            size, chunk = struct.unpack("<I4s", stream.read(8))
            require(chunk == b"BIN\x00", "GLB has no binary mesh chunk")
            self.binary = stream.read(size)
        self.nodes = {node["name"]: node for node in self.doc["nodes"] if "name" in node}

    def _values(self, index, dimension, dtype):
        accessor = self.doc["accessors"][index]
        view = self.doc["bufferViews"][accessor["bufferView"]]
        offset = view.get("byteOffset", 0) + accessor.get("byteOffset", 0)
        return np.frombuffer(self.binary, dtype, accessor["count"] * dimension, offset)

    def triangles(self, name):
        require(name in self.nodes, f"GLB is missing {name}")
        node = self.nodes[name]
        parts = []
        for mesh in self.doc["meshes"][node["mesh"]]["primitives"]:
            points = self._values(mesh["attributes"]["POSITION"], 3, "<f4").reshape(-1, 3).astype(float)
            indices = self._values(mesh["indices"], 1, "<u4").reshape(-1, 3)
            rx, ry, rz, rw = node.get("rotation", [0, 0, 0, 1])
            require(abs(rx) < 1e-7 and abs(rz) < 1e-7, f"Expected a yaw-only review transform on {name}")
            cosine, sine = 1 - 2 * ry ** 2, 2 * ry * rw
            points *= node.get("scale", [1, 1, 1])
            points[:, [0, 2]] = points[:, [0, 2]] @ [[cosine, -sine], [sine, cosine]]
            points += node.get("translation", [0, 0, 0])
            parts.append(points[indices])
        return np.concatenate(parts)


class VerticalHits:
    """Intersect exported triangles with a vertical line through a walk waypoint."""

    def __init__(self, triangles):
        self.triangles = triangles
        self.plan = triangles[:, :, [0, 2]]
        self.low = self.plan.min(axis=1) - 1e-4
        self.high = self.plan.max(axis=1) + 1e-4

    def at(self, point):
        xz = np.asarray(point)[[0, 2]]
        nearby = np.all((self.low <= xz) & (self.high >= xz), axis=1)
        t = self.plan[nearby]
        u, v, d = t[:, 1] - t[:, 0], t[:, 2] - t[:, 0], xz - t[:, 0]
        determinant = u[:, 0] * v[:, 1] - u[:, 1] * v[:, 0]
        valid = abs(determinant) > 1e-10
        a = (d[:, 0] * v[:, 1] - d[:, 1] * v[:, 0])[valid] / determinant[valid]
        b = (u[:, 0] * d[:, 1] - u[:, 1] * d[:, 0])[valid] / determinant[valid]
        hits = (a >= -1e-4) & (b >= -1e-4) & (a + b <= 1.0001)
        h = self.triangles[nearby][valid][hits][:, :, 1]
        a, b = a[hits], b[hits]
        return h[:, 0] * (1 - a - b) + h[:, 1] * a + h[:, 2] * b

    def support_error(self, paths):
        greatest = 0.0
        for path in paths:
            for point in path:
                hits = self.at(point)
                require(len(hits) > 0, f"No baked walking surface beneath {point}")
                greatest = max(greatest, min(abs(hits - point[1])))
        return greatest


def grade_percent(path):
    changes = np.diff(np.asarray(path), axis=0)
    run = np.linalg.norm(changes[:, [0, 2]], axis=1)
    require(len(run) > 0 and np.all(run > 0), "Cave profile has a zero-length horizontal step")
    return float(100 * max(abs(changes[:, 1]) / run))


def check_mesh(scene, district, terrain):
    town, cave = district["town"], district["cave"]
    for person in district["residents"]:
        node = scene.nodes.get(person["id"])
        require(node and node.get("translation") == person["route"][0], f"Missing or misplaced resident {person['id']}")
    cave_id = cave["id"]
    floor = scene.triangles(f"{cave_id} approach and floor")
    routes = VerticalHits(np.concatenate((floor, scene.triangles("Rutted haul tracks"),
                                          scene.triangles("Town streets and stone square"))))
    route_error = routes.support_error([district["townToChamber"], *[p["route"] for p in district["residents"]]])
    require(route_error <= 0.15, f"Walking surface and route differ by {route_error:.3f} m")
    interior = cave["path"][cave["mouthIndex"]:]
    require(interior[0] == cave["mouth"] and interior[-1] == cave["chamber"], "Incorrect cave profile endpoints")
    for path, key in ((cave["path"][:cave["mouthIndex"] + 1], "maxApproachGradePercent"),
                      (interior, "maxInteriorGradePercent")):
        require(abs(grade_percent(path) - cave[key]) <= 0.01, f"Cave grade disagrees with {key}")
    arch = VerticalHits(scene.triangles(f"{cave_id} arch and chamber"))
    clearances = []
    for point in interior[1:]:
        ceiling = arch.at(point)
        overhead = ceiling[ceiling > point[1]]
        require(len(overhead) > 0, f"Cave is missing its roof at {point}")
        clearances.append(min(overhead) - point[1])
    clearance = min(clearances)
    require(clearance + 0.05 >= cave["minHeadroomMetres"], "Cave has less baked headroom than its profile")

    summit = cave["summitPath"]
    require(summit and summit[0] in cave["path"] and summit[-1] == cave["summit"],
            "No connected walking route reaches the summit")
    summit_grade = grade_percent(summit)
    require(abs(summit_grade - cave["maxSummitGradePercent"]) <= 0.01, "Summit grade disagrees with its profile")
    hill = VerticalHits(np.concatenate((floor, scene.triangles("Atlas relief"),
                                        scene.triangles(f"{cave_id} hillside"))))
    summit_error = hill.support_error([summit])
    require(summit_error <= 0.15, f"Summit route and surface differ by {summit_error:.3f} m")

    outer, *holes = [np.asarray(ring) / 100 for ring in terrain["ringsCm"]]
    region = shapely.Polygon(outer, holes)
    water_triangles = scene.triangles("Atlas water")[:, :, [0, 2]]
    water = shapely.STRtree(shapely.polygons(water_triangles))
    footprints = []
    for building in town["buildings"]:
        label = f"Town {building['id']}"
        require(scene.nodes.get(label, {}).get("translation") == [building["x"], building["height"], building["z"]],
                f"Built scene position disagrees with {label}")
        plan = scene.triangles(label)[:, :, [0, 2]].reshape(-1, 2)
        footprint = shapely.MultiPoint(plan).convex_hull
        require(region.covers(footprint), f"{label} extends beyond the atlas region")
        require(not len(water.query(footprint, predicate="intersects")), f"{label} touches exported water")
        require(not any(footprint.intersects(other) for other in footprints), f"{label} meets a neighbouring building")
        footprints.append(footprint)
    return route_error, clearance, summit_grade, summit_error


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("candidate", type=Path, help="directory produced by atlas.py r077-candidate")
    directory = parser.parse_args().candidate

    def load(name):
        return json.loads((directory / name).read_text())

    try:
        report = load("candidate.json")
        expected = {"region.glb", "region.png", "track-fit.png", "terrain.json", "tracks.json", "district.json"}
        require(set(report["sha256"]) == expected, "Manifest does not describe the complete district")
        for name, hexdigest in report["sha256"].items():
            actual = hashlib.sha256((directory / name).read_bytes()).hexdigest()
            require(actual == hexdigest, f"Manifest checksum differs for {name}")
        district = load("district.json")
        metres = check_routes(district, load("tracks.json"))
        support, clearance, grade, summit_support = check_mesh(ReviewMesh(directory / "region.glb"), district,
                                                               load("terrain.json"))
    except (OSError, KeyError, ValueError, struct.error) as error:
        parser.exit(1, f"r077 district check failed: {error}\n")

    print(f"Shortest town-to-chamber walk: {metres:.1f} m, supported within {support:.3f} m by the GLB.")
    print(f"Cave headroom: {clearance:.2f} m minimum. Summit grade: {grade:.2f}%, supported within {summit_support:.3f} m.")
    print(f"Checked {len(district['residents'])} resident routes and {len(district['town']['buildings'])} dry, disjoint "
          "building footprints. Exported checksums match.")


if __name__ == "__main__":
    main()
