"""Verify regional grass fields and finished glTF flower footprints from exported data."""

from base64 import b64decode
from collections import Counter

import numpy as np
import shapely

from r077_parameters import MAX_HILLSIDE_GRASS_SOURCES, MAX_WOODLAND_GRASS_GRADE, MAX_WOODLAND_GRASS_SOURCES, WOODLAND_GRASS_REACH


def foliage_clearances(scene, district, terrain, tracks, hamlet, *, garden=None, meadow=None):
    outer, *holes = [np.asarray(ring) / 100 for ring in terrain["ringsCm"]]
    region = shapely.Polygon(outer, holes)
    paths = [*tracks, *district["town"]["streets"], district["cave"]["path"],
             district["cave"]["summitPath"], *hamlet.get("paths", [])]
    blockers = [shapely.LineString([(x, z) for x, _, z in path]).buffer(1.0) for path in paths if len(path) >= 2]
    for name in [*["Town " + lot["id"] for lot in district["town"]["buildings"]],
                 *[item["node"] for item in hamlet.get("structures", [])],
                 *[fence["node"] for fence in hamlet.get("fences", [])]]:
        blockers.append(shapely.MultiPoint(scene.triangles(name)[:, :, [0, 2]].reshape(-1, 2)).convex_hull)
    if garden:
        blockers.extend([shapely.Polygon(garden["footprint"]),
                         shapely.LineString(np.asarray(garden["path"])[:, [0, 2]]).buffer(0.7)])
    if meadow:
        blockers.extend(shapely.Polygon(stack["footprint"]) for stack in meadow.get("haystacks", []))
        if meadow.get("path"):
            blockers.append(shapely.LineString(np.asarray(meadow["path"])[:, [0, 2]]).buffer(meadow.get("pathWidth", 1.24) / 2))
    obstacles = shapely.STRtree([*blockers, *shapely.polygons(scene.triangles("Atlas water")[:, :, [0, 2]])])
    return region, obstacles


def groundcover_geometry(scene, name):
    leaves = [(node, world) for node, world in scene._named_branch(name) if "mesh" in node]
    if len(leaves) != 1:
        raise ValueError(f"Unexpected released ground cover hierarchy in {name}")
    node, world = leaves[0]
    vertices = np.concatenate([scene._values(p["attributes"]["POSITION"], 3)
                               for p in scene.doc["meshes"][node["mesh"]]["primitives"]])
    for placement in scene._instances(node):
        matrix = world @ placement
        xyz = vertices @ matrix[:3, :3].T + matrix[:3, 3]
        yield matrix, xyz


def groundcover_instances(scene, name):
    for matrix, xyz in groundcover_geometry(scene, name):
        yield matrix, shapely.MultiPoint(xyz[:, [0, 2]]).convex_hull


def check_meadow(scene, report, region, obstacles):
    settings = report.get("parameters", {})
    grass = settings.get("groundcover", {})
    scale = grass.get("grassPatchScale", 1.0)
    counts = Counter()
    for node in scene.doc["nodes"]:
        source = node.get("extras", {}).get("publishedScene", "")
        if "greyhaven-meadow.kit.grass-" in source:
            raise ValueError("Legacy grass mesh in the regional GLB")
    for name in scene.nodes:
        if not name.startswith("Meadow verge / "):
            continue
        key = name.split(" / ")[1]
        source = scene.doc["nodes"][scene.nodes[name]].get("extras", {}).get("publishedScene", "")
        if not key.startswith("greyhaven-meadow.kit.flowers-") or source.split("/")[-2:] != [key, "lod1.gltf"]:
            raise ValueError(f"{name} has a different published flower asset")
        if not grass.get("flowersEnabled", True):
            raise ValueError("Flower geometry remains in a grass-only workflow")
        for matrix, hull in groundcover_instances(scene, name):
            lengths = np.linalg.norm(matrix[:3, :3], axis=0)
            if np.any(lengths < 0.8 * scale - 0.0001) or np.any(lengths > 1.2 * scale + 0.0001):
                raise ValueError(f"{name} scale disagrees with the grass workflow")
            if not region.covers(hull) or len(obstacles.query(hull, predicate="intersects")):
                raise ValueError(f"{name} intersects a protected surface")
            counts[key] += 1
    if (dict(counts) != report["scene"]["vergePatchesByAsset"] or counts.total() > settings.get("meadowBudget", 3200)
            or (grass.get("grassDensity") == 0 and counts)):
        raise ValueError("Rendered meadow geometry disagrees with its budget or placement counts")
    return f"Checked {counts.total()} flower footprints, instance scales and source families."


def terrain_heights(x, z, origin, step, centres, corners):
    """Sample each terrain fan along rays from its centre to its four boundary edges."""
    u, v = [np.clip((coordinate - start) / step, 0, count)
            for coordinate, start, count in zip((x, z), origin, centres.shape[::-1])]
    c = np.minimum(u.astype(int), centres.shape[1] - 1)
    r = np.minimum(v.astype(int), centres.shape[0] - 1)
    dx, dz = 2 * (u - c) - 1, 2 * (v - r) - 1
    radius = np.maximum(abs(dx), abs(dz))
    divisor = np.where(radius == 0, 1, radius)
    east, south = (1 + dx / divisor) / 2, (1 + dz / divisor) / 2
    north_edge = corners[r, c] * (1 - east) + corners[r, c + 1] * east
    south_edge = corners[r + 1, c] * (1 - east) + corners[r + 1, c + 1] * east
    perimeter = north_edge * (1 - south) + south_edge * south
    return (centres[r, c] * (1 - radius) + perimeter * radius) / 100


def check_grass_field(field, report, terrain, region, obstacles):
    species = ["short", "tall", "clump", "dry"]
    settings = report["parameters"]
    grass = settings.get("groundcover", {})
    if (field["version"] != 1 or field["species"] != species
            or field["patchScale"] != grass.get("grassPatchScale", 1.0)):
        raise ValueError("Grass field has the wrong format, species order or patch scale")
    sources = report["scene"]["grassSamplesBySpecies"]
    flowers = sum(report["scene"]["vergePatchesByAsset"].values())
    meadow_sources = field.get("meadowSamplesBySpecies", {})
    if meadow_sources != report["scene"].get("meadowSamplesBySpecies", {}):
        raise ValueError("Meadow source counts disagree with the receipt")
    woodland_sources = field.get("woodlandSamplesBySpecies", {})
    if woodland_sources != report["scene"].get("woodlandSamplesBySpecies", {}):
        raise ValueError("Woodland source counts disagree with the receipt")
    hillside_sources = field.get("hillsideSamplesBySpecies", {})
    if hillside_sources != report["scene"].get("hillsideSamplesBySpecies", {}):
        raise ValueError("Hillside source counts disagree with the receipt")
    cover = grass.get("woodlandGrassCover", 0)
    if type(cover) is not int or not 0 <= cover <= 100 or (not cover and woodland_sources):
        raise ValueError("Woodland sources disagree with the grass cover setting")
    woodland_limit = round(MAX_WOODLAND_GRASS_SOURCES * (cover / 100))
    hillsides = grass.get("hillsideGrassCover", 0)
    if type(hillsides) is not int or not 0 <= hillsides <= 100 or (not hillsides and hillside_sources):
        raise ValueError("Hillside sources disagree with the grass cover setting")
    hillside_limit = round(MAX_HILLSIDE_GRASS_SOURCES * (hillsides / 100))
    hillside_limit = min(hillside_limit, round(hillside_limit * grass.get("grassDensity", 1)))
    populations = (meadow_sources, woodland_sources, hillside_sources)
    if (set(sources) - set(species) or any(set(population) - set(species) for population in populations)
            or any(type(n) is not int or n <= 0 for n in sources.values())
            or any(type(n) is not int or n <= 0 for population in populations for n in population.values())
            or any(sum(population.get(key, 0) for population in populations) > sources.get(key, 0) for key in species)
            or sum(meadow_sources.values()) > 6000
            or sum(woodland_sources.values()) > woodland_limit
            or sum(hillside_sources.values()) > hillside_limit
            or sum(sources.values()) - sum(sum(population.values()) for population in populations) + flowers
            > settings.get("meadowBudget", 3200)
            or (grass.get("grassDensity") == 0 and (sources or flowers))):
        raise ValueError("Grass field source counts disagree with its workflow budget")
    mix = grass.get("grassMix", "habitat")
    verge_species = {key for key, n in sources.items() if n > meadow_sources.get(key, 0)}
    if mix != "habitat" and verge_species - {"clump" if mix == "clumps" else mix}:
        raise ValueError("Grass field sources disagree with its species mix")
    step = terrain["step"] / 100
    origin = np.asarray(terrain["origin"]) / 100 - step / 2
    centres = np.asarray(terrain["heights"])
    corners = np.asarray(terrain["cornerHeights"])
    size = 10
    local = np.linspace(0, size, 21)
    tiles = {}
    painted = set()
    for tile in field["tiles"]:
        location = (np.array([tile["x"], tile["z"]]) - origin) / size
        c, r = np.rint(location).astype(int)
        if (not np.allclose(location, (c, r), atol=1e-6, rtol=0) or (c, r) in tiles
                or not (0 <= r * size < centres.shape[0] * step and 0 <= c * size < centres.shape[1] * step)
                or tile["size"] != size or tile["samples"] != 21):
            raise ValueError("Unexpected grass tile position, size or sample count")
        height = np.frombuffer(b64decode(tile["heights"], validate=True), dtype="<f4").reshape(21, 21)
        cover = np.frombuffer(b64decode(tile["coverage"], validate=True), dtype=np.uint8).reshape(21, 21, 4)
        x, z = np.meshgrid(tile["x"] + local, tile["z"] + local)
        expected = terrain_heights(x, z, origin, step, centres, corners)
        if not np.allclose(height, expected, rtol=0, atol=0.006):
            raise ValueError("Grass field height departs from exported terrain")
        active = np.any(cover, axis=-1)
        if not active.any():
            raise ValueError("Empty grass tile")
        painted.update(species[i] for i in np.flatnonzero(np.any(cover, axis=(0, 1))))
        x, z = x[active], z[active]
        if not shapely.contains_xy(region, x, z).all() or obstacles.query(shapely.points(x, z), predicate="intersects").size:
            raise ValueError("Grass field intersects a protected surface")
        tiles[c, r] = cover
    for (c, r), cover in tiles.items():
        for key, edge, opposite in [((c - 1, r), cover[:, 0], np.s_[:, -1]),
                                    ((c + 1, r), cover[:, -1], np.s_[:, 0]),
                                    ((c, r - 1), cover[0], np.s_[-1]),
                                    ((c, r + 1), cover[-1], np.s_[0])]:
            neighbour = tiles.get(key)
            if np.any(edge != (neighbour[opposite] if neighbour is not None else 0)):
                raise ValueError("Grass coverage differs across a tile edge")
    if painted - set(sources) or len(tiles) != report["scene"]["grassFieldTiles"]:
        raise ValueError("Grass field channels or tile count disagree with the receipt")
    return f"Checked {len(tiles)} grass tiles against exported terrain and clearances for {sum(sources.values())} source samples."


def check_hillside_overlay(scene, report, district, tracks, region, obstacles):
    """Validate the actual distant grass surface against the exported scene."""
    name = "Hillside grass openings"
    if name not in scene.nodes:
        return None
    binding = scene.doc["nodes"][scene.nodes[name]].get("extras", {})
    if (not report["scene"].get("hillsideSamplesBySpecies") or
            binding.get("publishedScene") != "scenery/greyhaven.terrain/scenes/greyhaven.terrain.grass/default.gltf"):
        raise ValueError("Hillside surface lacks its grass sources or published material")
    triangles = scene.triangles(name)
    if not len(triangles):
        raise ValueError("Hillside grass surface is empty")
    normals = np.cross(triangles[:, 1] - triangles[:, 0], triangles[:, 2] - triangles[:, 0])
    if np.any(np.linalg.norm(normals[:, [0, 2]], axis=1) > (MAX_WOODLAND_GRASS_GRADE + 0.001) * normals[:, 1]):
        raise ValueError("Hillside grass surface crosses a steep terrain face")
    footprints = shapely.polygons(triangles[:, :, [0, 2]])
    cave, town = district["cave"], district["town"]
    routes = shapely.MultiLineString([np.asarray(path)[:, [0, 2]] for path in [*tracks, cave["path"], cave["summitPath"]]])
    square = shapely.Point(town["x"], town["z"]).buffer(town["square"]["radius"])
    protected = [square, shapely.Polygon(cave["terrainCutout"])]
    protected.extend(shapely.Point(site["x"], site["z"]).buffer(site["radius"]) for site in report["sites"])
    if meadow := report["scene"].get("hayMeadow"):
        protected.append(shapely.Polygon(meadow["footprint"]))
    # Exported float32 mesh boundaries and the terrain ring can round to
    # opposite sides of the same plane. Test them with a millimetre tolerance.
    habitat = region.difference(shapely.union_all(protected)).buffer(0.001)
    shapely.prepare(habitat)
    if not shapely.covers(habitat, footprints).all():
        raise ValueError("Hillside grass surface leaves its dry region or intersects a protected site")
    faces, blocks = obstacles.query(footprints, predicate="intersects")
    # A shared edge with a dry/wet boundary carries no painted area.
    if np.any(shapely.relate_pattern(footprints[faces], obstacles.geometries[blocks], "T********")):
        raise ValueError("Hillside grass surface intersects a protected surface")
    if np.any(shapely.distance(footprints, routes) <= WOODLAND_GRASS_REACH):
        raise ValueError("Hillside grass surface intersects the route corridor")
    return f"Checked {len(triangles)} distant grass faces against the region and routes."
