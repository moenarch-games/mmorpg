# /// script
# requires-python = ">=3.11"
# dependencies = ["numpy>=2", "shapely>=2.1,<3", "trimesh>=4.12,<5"]
# ///
"""Check a baked r077 district without importing its generator or reading source terrain."""

import argparse
from collections import Counter, defaultdict, deque
import hashlib
import json
from math import cos, dist, inf, sin
from pathlib import Path
import struct

import numpy as np
import shapely

from check_r077_foliage import check_grass_field, check_hillside_overlay, check_meadow, foliage_clearances, groundcover_instances
from check_r077_alders import check_alders
from check_r077_shrubs import check_shrubs
from check_r077_forest_floor import check_forest_floor
from check_r077_garden import check_garden
from check_r077_hay_meadow import check_hay_meadow
from check_r077_grown_trees import check_grown_trees
from check_r077_hamlet import check_hamlet
from check_r077_models import accessor_values, check_published_models
from check_r077_quarry import check_quarry_cuts
from check_r077_water_bed import check_water_bed


def require(condition, message):
    if not condition:
        raise ValueError(message)


def check_old_growth_detail(scene, report, routes, region, obstacles):
    """Measure the finished leafy crowns against actual paths and obstacles."""
    reach = report.get("parameters", {}).get("oldGrowthDetailReach", 0)
    summary = report["scene"]
    meadow = summary.get("hayMeadow")
    field = shapely.Polygon(meadow["footprint"]) if meadow else None
    counts = Counter()
    for name, index in scene.nodes.items():
        source = scene.doc["nodes"][index].get("extras", {}).get("publishedScene", "")
        if not source.startswith("scenery/greyhaven-old-growth.kit/scenes/greyhaven-old-growth.kit.ancient-"):
            continue
        path = Path(source)
        if path.name != "lod1.gltf":
            continue
        species = path.parent.name.removeprefix("greyhaven-old-growth.kit.")
        require(species in ("ancient-oak", "ancient-beech") and reach and routes is not None,
                f"Unexpected leafy old-growth source in {name}")
        for matrix, hull in groundcover_instances(scene, name):
            stem = shapely.Point(matrix[[0, 2], 3])
            require(routes.distance(stem) <= reach + 0.002, f"{name} exceeds the old-growth reach")
            require(region.covers(hull) and not len(obstacles.query(hull, predicate="intersects"))
                    and (field is None or field.disjoint(hull)), f"{name} crown intersects a protected surface")
            counts[species] += 1
    require(dict(counts) == summary.get("oldGrowthDetailBySpecies", {}),
            "Leafy old-growth instance counts differ from the receipt")
    return sum(counts.values())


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
        roots = self.doc["scenes"][self.doc.get("scene", 0)]["nodes"]
        self.nodes = {self.doc["nodes"][i]["name"]: i for i in roots if "name" in self.doc["nodes"][i]}

    def _values(self, index, dimension):
        return accessor_values(self.doc, [self.binary], index, dimension)

    @staticmethod
    def _transform(node):
        if "matrix" in node:
            return np.asarray(node["matrix"]).reshape(4, 4).T
        x, y, z, w = node.get("rotation", [0, 0, 0, 1])
        matrix = np.identity(4)
        matrix[:3, :3] = [
            [1 - 2 * (y * y + z * z), 2 * (x * y - z * w), 2 * (x * z + y * w)],
            [2 * (x * y + z * w), 1 - 2 * (x * x + z * z), 2 * (y * z - x * w)],
            [2 * (x * z - y * w), 2 * (y * z + x * w), 1 - 2 * (x * x + y * y)],
        ]
        matrix[:3, :3] *= node.get("scale", [1, 1, 1])
        matrix[:3, 3] = node.get("translation", [0, 0, 0])
        return matrix

    def _branch(self, index, parent):
        node = self.doc["nodes"][index]
        transform = parent @ self._transform(node)
        yield node, transform
        for child in node.get("children", []):
            yield from self._branch(child, transform)

    def _named_branch(self, name):
        require(name in self.nodes, f"GLB is missing {name}")
        return self._branch(self.nodes[name], np.identity(4))

    def _instances(self, node):
        data = node.get("extensions", {}).get("EXT_mesh_gpu_instancing")
        if data is None:
            yield np.identity(4)
            return
        attributes = data["attributes"]
        fields = {semantic.lower(): self._values(index, 4 if semantic == "ROTATION" else 3)
                  for semantic, index in attributes.items() if semantic in {"TRANSLATION", "ROTATION", "SCALE"}}
        for i in range(len(next(iter(fields.values())))):
            yield self._transform({kind: values[i] for kind, values in fields.items()})

    def _model_branch(self, name, child):
        branch = self._named_branch(name)
        if child is None:
            return branch
        root, transform = next(branch)
        matches = [i for i in root.get("children", []) if self.doc["nodes"][i].get("name") == child]
        require(len(matches) == 1, f"GLB {name} has no unique child {child}")
        return self._branch(matches[0], transform)

    def triangle_parts(self, name, *, child=None):
        branch = self._model_branch(name, child)
        for node, transform in branch:
            if "mesh" not in node:
                continue
            for instance in self._instances(node):
                world = transform @ instance
                for mesh in self.doc["meshes"][node["mesh"]]["primitives"]:
                    require(mesh.get("mode", 4) == 4, f"Expected triangles on {name}")
                    points = self._values(mesh["attributes"]["POSITION"], 3)
                    points = points @ world[:3, :3].T + world[:3, 3]
                    indices = self._values(mesh["indices"], 1) if "indices" in mesh else np.arange(len(points))
                    yield points[indices.reshape(-1, 3)]

    def triangles(self, name):
        parts = list(self.triangle_parts(name))
        require(parts, f"GLB node {name} has no geometry")
        return np.concatenate(parts)

    def anchors(self, building, name, *, child=None):
        return [transform[:3, 3] for node, transform in self._model_branch(building, child) if node.get("name") == name]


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


def check_mesh(scene, district, terrain, tracks):
    town, cave = district["town"], district["cave"]
    for person in district["residents"]:
        index = scene.nodes.get(person["id"])
        require(index is not None and scene.doc["nodes"][index].get("translation") == person["route"][0],
                f"Missing or misplaced resident {person['id']}")
    cave_id = cave["id"]
    approach = scene.triangles(f"{cave_id} approach")
    modules = np.concatenate([scene.triangles(f"{cave_id} module {part['part']}") for part in cave["modules"]])
    routes = VerticalHits(np.concatenate((approach, modules, scene.triangles("Rutted haul tracks"),
                                          scene.triangles("Town streets"), scene.triangles("Town stone square"))))
    route_error = routes.support_error([district["townToChamber"], *[p["route"] for p in district["residents"]]])
    require(route_error <= 0.15, f"Walking surface and route differ by {route_error:.3f} m")
    interior = cave["path"][cave["mouthIndex"]:]
    require(interior[0] == cave["mouth"] and interior[-1] == cave["chamber"], "Incorrect cave profile endpoints")
    for path, key in ((cave["path"][:cave["mouthIndex"] + 1], "maxApproachGradePercent"),
                      (interior, "maxInteriorGradePercent")):
        require(abs(grade_percent(path) - cave[key]) <= 0.01, f"Cave grade disagrees with {key}")
    kit = VerticalHits(modules)
    require(kit.support_error([interior]) < 0.035, "Cave walk does not follow the published module floor")
    relief = scene.triangles("Atlas relief")
    overburden = scene.triangles(f"{cave_id} hillside")
    terrain_mesh = VerticalHits(relief)
    entrance_rocks = [scene.triangles(name) for name in scene.nodes if name.startswith(f"{cave_id} entrance rock ")]
    require(entrance_rocks, "The cave threshold has no authored limestone surround")
    outside = VerticalHits(np.concatenate((overburden, *entrance_rocks)))
    clearances = []
    east, south = cave["direction"]
    right = np.array([south, 0, -east])
    for point in interior[1:]:
        require(not len(terrain_mesh.at(point)), f"Atlas floor remains beneath published cave at {point}")
        for lateral in (-0.55, 0, 0.55):
            column = np.asarray(point) + right * lateral
            hits = kit.at(column) - column[1]
            require(np.any(abs(hits) <= 0.11), f"Cave has no walk support at {column}")
            overhead = hits[hits > 0.12]
            require(len(overhead) and min(overhead) >= 2.32, f"Cave ceiling or seam obstructs the walk at {column}")
            hill = outside.at(column) - column[1]
            require(not np.any((hill > 0.12) & (hill < 2.32)), f"Surface hill intrudes into the cave at {column}")
            if lateral == 0:
                clearances.append(min(overhead))
    clearance = min(clearances)
    require(clearance + 0.05 >= cave["minHeadroomMetres"], "Cave has less baked headroom than its profile")

    summit = cave["summitPath"]
    require(summit and summit[0] in cave["path"] and summit[-1] == cave["summit"],
            "No connected walking route reaches the summit")
    summit_grade = grade_percent(summit)
    require(abs(summit_grade - cave["maxSummitGradePercent"]) <= 0.01, "Summit grade disagrees with its profile")
    hill = VerticalHits(np.concatenate((approach, relief, overburden)))
    summit_error = hill.support_error([summit])
    require(summit_error <= 0.15, f"Summit route and surface differ by {summit_error:.3f} m")

    outer, *holes = [np.asarray(ring) / 100 for ring in terrain["ringsCm"]]
    region = shapely.Polygon(outer, holes)
    water_triangles = scene.triangles("Atlas water")[:, :, [0, 2]]
    water = shapely.STRtree(shapely.polygons(water_triangles))
    haul_walk = shapely.MultiLineString([[(x, z) for x, _, z in path] for path in tracks]).buffer(2.45)
    worksite_models = [name for name in scene.nodes if name.startswith("Workings / ")]
    require(worksite_models, "GLB has no published worksite props")
    for label in worksite_models:
        for part in scene.triangle_parts(label):
            position = shapely.MultiPoint(part[:, :, [0, 2]].reshape(-1, 2)).convex_hull
            require(region.covers(position) and not len(water.query(position, predicate="intersects")),
                    f"{label} leaves dry ground within the atlas")
            require(haul_walk.disjoint(position), f"{label} blocks a fitted haul track")
    interior_walk = shapely.LineString([(x, z) for x, _, z in interior]).buffer(0.65)
    summit_walk = shapely.LineString([(x, z) for x, _, z in summit]).buffer(0.65)
    fixtures = [name for name in scene.nodes if name.startswith(f"{cave_id} survey post ")]
    fixtures.append(f"{cave_id} lantern post")
    for label in fixtures:
        plan = scene.triangles(label)[:, :, [0, 2]].reshape(-1, 2)
        require(interior_walk.disjoint(shapely.MultiPoint(plan).convex_hull),
                f"{label} blocks the cave walk corridor")
    cairn = scene.triangles(f"{cave_id} summit cairn")[:, :, [0, 2]].reshape(-1, 2)
    require(summit_walk.disjoint(shapely.MultiPoint(cairn).convex_hull), "Cairn blocks the summit walk corridor")

    home_routes = {station(resident["route"][0]): resident["route"] for resident in district["residents"]}
    footprints = []
    for building in town["buildings"]:
        label = f"Town {building['id']}"
        root = scene.doc["nodes"][scene.nodes[label]]
        require(root.get("translation") == [building["x"], building["height"], building["z"]],
                f"Built scene position disagrees with {label}")
        hinges = scene.anchors(label, "door.hinge")
        require(len(hinges) == 1, f"{label} is missing the authored doorway hinge")
        offset = np.asarray(building["door"]) - hinges[0]
        yaw = building["yaw"]
        front = sin(yaw) * offset[0] + cos(yaw) * offset[2]
        lateral = cos(yaw) * offset[0] - sin(yaw) * offset[2]
        require(0 < front < 0.9 and abs(lateral) < 0.9 and abs(offset[1]) < 0.22,
                f"The walk-up point no longer reaches {label}'s authored doorway")
        triangles = scene.triangles(label)
        approach = home_routes[station(building["door"])]
        bodies = VerticalHits(triangles)
        for a, b in zip(approach[:4], approach[1:4]):
            for point in np.linspace(a, b, 5):
                # Probe the walk-up band's centre and sides up to the exact doorstep.
                for side in (-0.35, 0.0, 0.35):
                    body = point + [side * cos(yaw), 0, -side * sin(yaw)]
                    hits = bodies.at(body) - body[1]
                    require(not np.any((hits > 0.20) & (hits < 1.8)), f"{label} obstructs its door approach")
        plan = triangles[:, :, [0, 2]].reshape(-1, 2)
        footprint = shapely.MultiPoint(plan).convex_hull
        require(region.covers(footprint), f"{label} extends beyond the atlas region")
        require(not len(water.query(footprint, predicate="intersects")), f"{label} touches exported water")
        require(not any(footprint.intersects(other) for other in footprints), f"{label} meets a neighbouring building")
        footprints.append(footprint)
    return route_error, clearance, summit_grade, summit_error


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("candidate", type=Path, help="directory produced by atlas.py r077-candidate")
    parser.add_argument("--public", type=Path, help="compare model hierarchies and embedded textures with fetched bundles")
    parser.add_argument("--asset-tooling", type=Path, help="compare house modules with the canonical Outpost planner")
    args = parser.parse_args()
    directory = args.candidate

    def load(name):
        return json.loads((directory / name).read_text())

    try:
        report = load("candidate.json")
        expected = {"region.glb", "region.png", "track-fit.png", "terrain.json", "tracks.json", "district.json", "grass-field.json"}
        if "houseOutputs" in report:
            houses = {row["id"]: row for row in report["scene"].get("hamlet", {}).get("structures", []) if row["kind"] == "house"}
            products = report["houseOutputs"]
            require(len(products) == len(houses) and {p["id"] for p in products} == set(houses), "Missing house export")
            for house in products:
                key = house["id"]
                require(key in {"house-01", "house-02", "house-03"} and house["form"] == houses[key]["houseForm"],
                        "Unexpected house export identity")
                names = {key + ".glb", key + ".recipe.json"}
                require(house["glb"] == key + ".glb" and house["recipe"] == key + ".recipe.json"
                        and set(house["sha256"]) == names, "Unexpected house export files")
                require(all(house["sha256"][n] == report["sha256"].get(n) for n in names), "Stale house export")
                expected.update(names)
        require(set(report["sha256"]) == expected, "Manifest does not describe the complete district")
        for name, hexdigest in report["sha256"].items():
            actual = hashlib.sha256((directory / name).read_bytes()).hexdigest()
            require(actual == hexdigest, f"Manifest checksum differs for {name}")
        require(report["sha256"]["region.glb"] == report["scene"]["greyhavenKit"]["sha256"],
                "Composition receipt describes a different region GLB")
        district = load("district.json")
        tracks = load("tracks.json")
        metres = check_routes(district, tracks)
        scene = ReviewMesh(directory / "region.glb")
        water_bed = check_water_bed(scene, report)
        if water_bed["triangles"]:
            print(f"Checked {water_bed['triangles']} bed triangles, {water_bed['shoreEdges']} bank seams "
                  f"and {water_bed['maxDepth']:.2f} m maximum bed depth.")
        terrain = load("terrain.json")
        support, clearance, grade, summit_support = check_mesh(scene, district, terrain, tracks)
        quarry_cuts = check_quarry_cuts(scene, report, terrain, tracks, VerticalHits)
        if quarry_cuts:
            print(quarry_cuts)
        hamlet = check_hamlet(scene, report, district, terrain, tracks, VerticalHits, args.asset_tooling, args.public)
        if hamlet:
            print(hamlet)
        garden = check_garden(scene, report, district, terrain, tracks, VerticalHits, args.public)
        if garden:
            print(garden)
        meadow = check_hay_meadow(scene, report, tracks, VerticalHits)
        if meadow:
            print(meadow)
        region, obstacles = foliage_clearances(scene, district, terrain, tracks, report["scene"].get("hamlet", {}),
                                               garden=report["scene"].get("kitchenGarden"), meadow=report["scene"].get("hayMeadow"))
        print(check_meadow(scene, report, region, obstacles))
        print(check_grass_field(load("grass-field.json"), report, terrain["terrain"], region, obstacles))
        hillside = check_hillside_overlay(scene, report, district, tracks, region, obstacles)
        if hillside:
            print(hillside)
        forest_floor = check_forest_floor(scene, report, terrain["terrain"], region, obstacles)
        if forest_floor:
            print(forest_floor)
        clearings = [*district["town"]["clearings"], *district["cave"]["clearings"],
                     *report["scene"].get("hamlet", {}).get("clearings", [])]
        water = (shapely.union_all(shapely.polygons(scene.triangles("Atlas water")[:, :, [0, 2]]))
                 if report["scene"].get("riparianAlders") else None)
        alders = check_alders(scene, report, region, obstacles, args.public, water=water, terrain=terrain["terrain"],
                              clearings=[*clearings, *((site["x"], site["z"], site["radius"]) for site in report["sites"])])
        if alders:
            print(alders)
        shrubs = check_shrubs(scene, report, region, obstacles, args.public, clearings=clearings, water=water)
        if shrubs:
            print(shrubs)
        tree_routes = None
        settings = report.get("parameters", {})
        if settings.get("broadleafDetailBudget") or settings.get("oldGrowthDetailReach") or settings.get("grownWoodlandCover"):
            cave = district["cave"]
            lines = [*tracks, *district["town"]["streets"], cave["path"], cave["summitPath"]]
            tree_routes = shapely.MultiLineString([np.asarray(line)[:, [0, 2]] for line in lines if len(line) > 1])
        grown = check_grown_trees(scene, report, region, obstacles, args.public, routes=tree_routes)
        if grown:
            print(grown)
        conifers = check_grown_trees(scene, report, region, obstacles, args.public, conifers=True)
        if conifers:
            print(conifers)
        leafy = check_old_growth_detail(scene, report, tree_routes, region, obstacles)
        if settings.get("oldGrowthDetailReach"):
            print(f"Checked {leafy} leafy old-growth crown footprints and route distances.")
        if args.public:
            assets, images = check_published_models(scene, report["scene"]["greyhavenKit"], args.public)
            print(f"Matched {assets} published model and material entries against the baked scene, including {images} embedded images.")
    except (OSError, KeyError, ValueError, struct.error) as error:
        parser.exit(1, f"r077 district check failed: {error}\n")

    print(f"Shortest town-to-chamber walk: {metres:.1f} m, supported within {support:.3f} m by the GLB.")
    print(f"Cave headroom: {clearance:.2f} m minimum. Summit grade: {grade:.2f}%, supported within {summit_support:.3f} m.")
    print(f"Checked {len(district['residents'])} resident routes and {len(district['town']['buildings'])} dry, disjoint "
          "building footprints. Exported checksums match.")


if __name__ == "__main__":
    main()
