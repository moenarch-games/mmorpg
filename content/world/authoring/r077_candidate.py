"""Build the r077 landscape review from the continent atlas, in its east/south metre frame."""
from __future__ import annotations

from dataclasses import dataclass
import hashlib
import json
from pathlib import Path

import numpy as np

import atlas
import atlas_gis
from r077_groundcover import GrassProfile
from r077_parameters import (
    DEFAULT_CROP_SEED, DEFAULT_HAYSTACKS, DEFAULT_MEADOW_BUDGET, DEFAULT_MEADOW_SIZE, DEFAULT_MOWN_PERCENT, DEFAULT_RELIEF_AMPLITUDE,
    DEFAULT_LONGHOUSE_LENGTH,
)


def region_grid(world):
    """Sample the original landscape before any local works. Boundaries use shared vector arcs."""
    region = "r077"
    grid = world["grid"]
    layers = world["layers"]
    arcs = atlas_gis.topology(grid, world["label"], world["ids"], layers["borders"])
    rings, coordinates = atlas_gis.region_rings(arcs, world["ids"].index(region), lambda x, z: (x, z))
    outline, *holes = [coordinates(ring) for ring in rings]
    cell = grid.cell / 4
    low = np.floor(np.min(outline, axis=0) / cell) * cell
    high = np.ceil(np.max(outline, axis=0) / cell) * cell
    x, z = [np.arange(a - cell * 1.5, b + cell * 2, cell) for a, b in zip(low, high)]
    X, Z = np.meshgrid(x, z)
    mask = atlas.inside_polygon(X, Z, outline)
    for hole in holes:
        mask &= ~atlas.inside_polygon(X, Z, hole)

    # All samples have the continent as their halo, including those on shared borders.
    u = (x - grid.X[0, 0]) / grid.cell
    v = (z - grid.Z[0, 0]) / grid.cell
    i, j = np.floor(u).astype(int), np.floor(v).astype(int)
    du, dv = u - i, (v - j)[:, None]

    def continuous(field):
        north = field[np.ix_(j, i)] * (1 - du) + field[np.ix_(j, i + 1)] * du
        south = field[np.ix_(j + 1, i)] * (1 - du) + field[np.ix_(j + 1, i + 1)] * du
        return north * (1 - dv) + south * dv

    def categorical(field):
        return field[np.ix_(np.rint(v).astype(int), np.rint(u).astype(int))]

    height = continuous(world["elev"])
    road = np.zeros_like(mask)
    route_ids = []
    for route in world["roads"]:
        route_mask = np.zeros_like(mask)
        for leg in route["legs"]:
            for start, end in zip(leg, leg[1:]):
                a, b = grid.centre(*start), grid.centre(*end)
                if (max(a[0], b[0]) < x[0] - cell or min(a[0], b[0]) > x[-1] + cell
                        or max(a[1], b[1]) < z[0] - cell or min(a[1], b[1]) > z[-1] + cell):
                    continue
                route_mask |= atlas.dist_to_polyline(X, Z, [a, b]) <= cell * 0.72
        if (route_mask & mask).any():
            route_ids.append(route["id"])
        road |= route_mask

    names = {r["id"]: r.get("name", r["id"]) for r in layers["regions"]["regions"]}
    borders = []
    gateways = {}
    water = categorical(world["river"] | world["hyd"]["lake"])
    for edge in layers["borders"]["borders"]:
        if region not in edge["regions"]:
            continue
        other = next(r for r in edge["regions"] if r != region)
        borders.append({"id": edge["id"], "neighbour": names[other], "points": edge["points"]})
        if other in {"greyhaven-southwood", "greyhaven-westmere-woods"}:
            gateways[names[other]] = mask & ~water & (atlas.dist_to_polyline(X, Z, edge["points"]) <= cell)
    # Approach each shared edge in its own right, clear of multi-region junctions.
    for name in gateways:
        for border in borders:
            if border["neighbour"] != name:
                gateways[name] &= atlas.dist_to_polyline(X, Z, border["points"]) > 3 * cell
    return {"x": x, "z": z, "cell": cell, "mask": mask, "height": height,
            "slope": atlas.slope_degrees(height, cell), "water": water,
            "flow": categorical(world["hyd"]["acc"]), "rain": continuous(world["precip"]),
            "road": road, "route_ids": route_ids, "connection": np.logical_or.reduce(list(gateways.values())), "gateways": gateways,
            "borders": borders, "rings": [outline, *holes]}


def check_layout(grid, layout, *, surface=None):
    """Independently walk the exported track graph and sample its geometry against the atlas."""
    from collections import defaultdict, deque
    from math import ceil, dist

    x, z, cell = grid["x"], grid["z"], grid["cell"]

    def sample(point):
        col, row = np.rint((np.asarray(point) - [x[0], z[0]]) / cell).astype(int)
        if not (0 <= col < len(x) and 0 <= row < len(z) and grid["mask"][row, col]):
            raise ValueError(f"Outside the region at {point}")
        if grid["water"][row, col]:
            raise ValueError(f"Working or track enters atlas water at {point}")
        return row, col

    cover, mask = layout["cover"], grid["mask"]
    if (cover.shape != mask.shape or not np.array_equal(cover > 0, mask)
            or not np.array_equal(cover == 5, mask & grid["water"]) or np.max(cover) > 5):
        raise ValueError("Cover disagrees with the atlas land and water mask")
    edges = defaultdict(set)
    length = max_grade = max_local_grade = max_turn = 0.0
    for lane in layout["lanes"]:
        if surface is not None:
            points = np.asarray(lane)
            steps = np.diff(points, axis=0)
            runs = np.linalg.norm(steps, axis=1)
            if not len(runs) or not np.all((runs > 0) & (runs <= 1.001)):
                raise ValueError("Invalid spline sample spacing")
            distances = np.r_[0, np.cumsum(runs)]
            heights = surface.height_at(points[:, 0], points[:, 1])
            reach = min(10.0, distances[-1])
            starts = np.clip(np.r_[distances, distances - reach], 0, distances[-1] - reach)
            slopes = abs(np.interp(starts + reach, distances, heights) - np.interp(starts, distances, heights)) / reach
            max_grade = max(max_grade, float(slopes.max()))
            max_local_grade = max(max_local_grade, float((abs(np.diff(heights)) / runs).max()))
            directions = steps / runs[:, None]
            if len(directions) > 1:
                angles = np.arccos(np.clip(np.sum(directions[1:] * directions[:-1], axis=1), -1, 1))
                max_turn = max(max_turn, float(np.rad2deg(angles.max())))
        for pa, pb in zip(lane, lane[1:]):
            a, b = tuple(pa), tuple(pb)
            run = dist(a, b)
            if run <= 0 or run > cell * 1.415:
                raise ValueError("Track segment misses a lattice step")
            for t in np.linspace(0, 1, 1 + ceil(run / (cell / 4))):
                sample(np.add(a, np.subtract(b, a) * t))
            if surface is None:
                grade = abs(grid["height"][sample(a)] - grid["height"][sample(b)]) / run
                max_grade = max(max_grade, grade)
            if b not in edges[a]:
                length += run
            edges[a].add(b)
            edges[b].add(a)

    if max_grade > 0.20 + 1e-8:
        raise ValueError(f"Track grade exceeds the candidate limit ({max_grade:.2%})")
    connections = layout["connections"]
    if not connections or {s["kind"] for s in layout["sites"]} != {"quarry", "charcoal"}:
        raise ValueError("No accessible quarry and charcoal district on this terrain")
    if not grid["route_ids"] and {c.get("neighbour") for c in connections} != set(grid["gateways"]):
        raise ValueError("Both shared Greyhaven approaches must be reachable")
    start = connections[0]["x"], connections[0]["z"]
    reached, queue = {start}, deque([start])
    while queue:
        for neighbour in edges[queue.popleft()]:
            if neighbour not in reached:
                reached.add(neighbour)
                queue.append(neighbour)
    for connection in connections:
        pt = connection["x"], connection["z"]
        where = sample(pt)
        allowed = (grid["road"] if connection["kind"] == "atlas-road" else
                   grid["gateways"].get(connection.get("neighbour"), grid["connection"]))
        if pt not in reached or not allowed[where]:
            raise ValueError(f"Disconnected or misplaced approach at {pt}")
    if set(edges) != reached:
        raise ValueError("Disconnected haul tracks")
    X, Z = np.meshgrid(x, z)
    for i, site in enumerate(layout["sites"]):
        pt = site["x"], site["z"]
        sample(pt)
        if pt not in reached:
            raise ValueError(f"Disconnected working at {pt}")
        footprint = np.hypot(X - pt[0], Z - pt[1]) <= site["radius"]
        if np.any(footprint & (~mask | grid["water"])):
            raise ValueError(f"Working footprint crosses the shore or region boundary at {pt}")
        for other in layout["sites"][:i]:
            if dist(pt, (other["x"], other["z"])) <= site["radius"] + other["radius"]:
                raise ValueError(f"Overlapping workings at {pt}")
    report = {"uniqueTrackMetres": round(length, 1), "maxGradePercent": round(100 * max_grade, 2),
              "connectedTrackVertices": len(reached)}
    if surface is not None:
        report.update(maxSampleGradePercent=round(100 * max_local_grade, 2), maxSampleTurnDegrees=round(max_turn, 2))
    return report



def check_junctions(routed, fitted):
    """Check all continuous segment intersections against the original route graph."""
    from itertools import combinations
    from shapely import LineString, MultiPoint

    lines = [LineString(line) for line in fitted]
    if not all(line.is_simple for line in lines):
        raise ValueError("A fitted haul track crosses itself")
    for i, j in combinations(range(len(lines)), 2):
        anchors = set(map(tuple, routed[i])).intersection(map(tuple, routed[j]))
        shared = lines[i].intersection(lines[j])
        if not shared.equals(MultiPoint(sorted(anchors))):
            raise ValueError(f"Haul tracks {i + 1} and {j + 1} changed their junctions")


@dataclass
class TerrainCandidate:
    grid: dict
    land: dict
    coarse_tracks: list
    tracks: list
    terrain_text: str
    report: dict
    relief_amplitude: float
    quarry_cut_depth: float = 0.0
    water_bed_depth: float = 0.0
    shoreline_trim: float = 0.0

    def metrics(self):
        return {"terrainSha256": hashlib.sha256(self.terrain_text.encode()).hexdigest(),
                "reviewSpacingMetres": self.report["reviewSpacingMetres"], "areaM2": self.report["areaM2"],
                "relief": self.report["verification"]["relief"],
                **({"quarryCuts": self.report["verification"]["quarryCuts"]} if self.quarry_cut_depth else {}),
                **({"waterBedDepth": self.water_bed_depth} if self.water_bed_depth else {}),
                **({"shoreline": self.report["verification"]["shoreline"]} if self.shoreline_trim else {}),
                "trackMetres": self.report["verification"]["uniqueTrackMetres"]}


def artifact_destination(out):
    out = Path(out).resolve()
    if out.is_relative_to(atlas.REPO / "content"):
        raise ValueError("Choose an artifact directory outside game content")
    return out


def prepare_candidate(works_seed, relief_amplitude, public, *, quarry_cut_depth=0.0, water_bed_depth=0.0,
                      shoreline_trim=0.0):
    """Lay out the region, verify the nested surface and retain it for scene dressing."""
    from r077_district import build_district
    from r077_landscape import generate, cut_site_pads
    from r077_quarry import carve_quarries
    from r077_relief import refine_relief, terrain_protection, verify_relief
    from r077_tracks import fit_tracks
    from r077_surface import Surface

    layers = atlas.load_layers()
    grid = region_grid(atlas.build(layers))
    land = generate(grid, works_seed)
    reviewed = cut_site_pads(grid, land["sites"])
    reviewed["slope"] = atlas.slope_degrees(reviewed["height"], grid["cell"])
    routed = check_layout(grid, land)
    coarse_tracks = land["lanes"]
    land["lanes"] = fit_tracks(reviewed, land)
    check_junctions(coarse_tracks, land["lanes"])
    surface = Surface(reviewed, land["cover"])
    evidence = check_layout(reviewed, land, surface=surface)
    evidence["coarseRouteMetres"] = routed["uniqueTrackMetres"]
    evidence["maxCoarseGradePercent"] = routed["maxGradePercent"]
    delta = reviewed["height"] - grid["height"]
    evidence["gradedSamples"] = int(np.count_nonzero(delta))
    protected = grid["water"] | ~grid["mask"] | grid["connection"]
    if np.any(delta[protected]):
        raise ValueError("Grading changed a protected border approach or water sample")
    tracks = []
    for lane in land["lanes"]:
        x, z = np.asarray(lane).T
        tracks.append(np.column_stack((x, surface.height_at(x, z), z)).tolist())
    land["district"] = build_district(reviewed, land, surface, tracks, public)
    shaped, cover = refine_relief(reviewed, land, works_seed, amplitude=relief_amplitude)
    if quarry_cut_depth:
        protection = terrain_protection(reviewed, land, protect_quarries=False)
        shaped, evidence["quarryCuts"] = carve_quarries(
            shaped, cover, land["sites"], *protection, quarry_cut_depth,
        )
    evidence["relief"] = verify_relief(reviewed, shaped, land)
    land["cover"] = cover
    if shoreline_trim:
        evidence["shoreline"] = fit_candidate_shoreline(shaped, land["lanes"], shoreline_trim)
    surface = Surface(shaped, cover)
    # The nested surface is the physical ground for every exported object and path.
    evidence.update(check_layout(shaped, land, surface=surface))
    cover_names = ("outside", "woodland", "quarryRock", "coppice", "wetWoodland", "water")
    report = {"region": "r077", "status": "offline landscape candidate", "atlasSource": atlas.source_digest(),
              "seeds": {"continent": layers["atlas"]["seed"], "works": works_seed},
              "atlasSpacingMetres": layers["atlas"]["cell"], "reviewSpacingMetres": shaped["cell"],
              "areaM2": int(shaped["mask"].sum() * shaped["cell"]**2),
              "atlasElevationMetres": [round(float(f(grid["height"][grid["mask"]])), 2) for f in (np.min, np.max)],
              "reviewBend": None, "atlasRoutes": grid["route_ids"],
              "borders": [{k: b[k] for k in ("id", "neighbour")} for b in grid["borders"]],
              "coverM2": {name: int((cover == code).sum() * shaped["cell"]**2)
                          for code, name in enumerate(cover_names) if code},
              "sites": land["sites"], "connections": land["connections"], "verification": evidence}
    # Use the zone-export centimetres and X/Z frame, with explicit corner heights
    # for the nested triangles. The worker's digest covers the exact published bytes.
    terrain = {"region": "r077", "referenceElevationMetres": 0,
               "ringsCm": [[[round(x * 100), round(z * 100)] for x, z in ring] for ring in grid["rings"]],
               "terrain": {"origin": [round(shaped["x"][0] * 100), round(shaped["z"][0] * 100)],
                           "rows": len(shaped["z"]), "columns": len(shaped["x"]), "step": round(shaped["cell"] * 100),
                           "heights": np.rint(shaped["height"] * 100).astype(int).tolist(),
                           "cornerHeights": np.rint(surface.corners * 100).astype(int).tolist()}}
    terrain_text = json.dumps(terrain, separators=(",", ":"), allow_nan=False) + "\n"
    return TerrainCandidate(shaped, land, coarse_tracks, tracks, terrain_text, report, relief_amplitude,
                            quarry_cut_depth, water_bed_depth, shoreline_trim)


def fit_candidate_shoreline(grid, lanes, trim):
    """Attach the fitted wet footprint to the grid and measure it against the survey cells."""
    import shapely
    from r077_shoreline import fit_shoreline, raw_wet_footprint
    from r077_tracks import TRACK_HALF_WIDTH

    tracks = shapely.union_all([shapely.LineString(lane).buffer(TRACK_HALF_WIDTH + 0.5) for lane in lanes])
    raw = raw_wet_footprint(grid)
    fitted = fit_shoreline(grid, trim, keep_dry=tracks)
    if shapely.intersects(fitted.difference(raw), tracks):
        raise ValueError("The fitted shoreline enters a track")
    grid["water_footprint"] = fitted
    region = shapely.Polygon(grid["rings"][0], grid["rings"][1:])
    return {"trimMetres": trim, "wetAreaM2": round(fitted.area, 2), "surveyWetAreaM2": round(raw.area, 2),
            "addedWaterM2": round(fitted.difference(raw).area, 2), "removedWaterM2": round(raw.difference(fitted).area, 2),
            "maxShiftMetres": round(shapely.hausdorff_distance(fitted, raw), 3),
            "shorelineVertices": int(shapely.get_num_coordinates(fitted)),
            "borderCrossingsPreserved": bool(raw.intersection(region.boundary).equals(fitted.intersection(region.boundary)))}


def publish_candidate(prepared, out, public, asset_tooling, vegetation_seed, meadow_budget, *,
                      hamlet_size=0, woodland_density=100, shrub_budget=0, streamside_shrub_share=0, settlement_tree_budget=0,
                      house_form="mixed", house_seed=1402, house_roof="family", house_attachment="none", house_entry="flush",
                      longhouse_length=DEFAULT_LONGHOUSE_LENGTH,
                      house_floor="earth", house_foundation="stock", furnish_houses=False, house_hearth=False,
                      workroom_use="empty", furniture_seed=0, enable_grown_trees=False,
                      fenced_yards=True, include_tower=True, include_hut=True,
                      grass_profile=GrassProfile(), conifer_share=25, conifer_budget=0, broadleaf_budget=0,
                      grown_woodland_cover=0, stand_variation=0, alder_cover=0, old_growth_detail_reach=0,
                      fern_density=100, forest_floor_budget=0,
                      enable_grown_shrubs=False, kitchen_garden=False, garden_beds=4, garden_bed_source="published",
                      hay_meadow=False, haystacks=DEFAULT_HAYSTACKS, meadow_size=DEFAULT_MEADOW_SIZE,
                      mown_percent=DEFAULT_MOWN_PERCENT, haystack_source="published", garden_crop_seed=DEFAULT_CROP_SEED):
    """Dress a verified terrain candidate and publish its ordinary review artifact set."""
    from r077_map import render_map, render_track_detail
    from r077_scene import build_scene
    from r077_surface import Surface
    from tempfile import TemporaryDirectory

    out = artifact_destination(out)
    out.mkdir(parents=True, exist_ok=True)
    shaped, land = prepared.grid, prepared.land
    surface = Surface(shaped, land["cover"])
    with TemporaryDirectory(dir=out) as directory:
        stage = Path(directory)
        scene = build_scene(shaped, land, vegetation_seed, stage, public, asset_tooling, meadow_budget=meadow_budget,
                            water_bed_depth=prepared.water_bed_depth,
                            hamlet_size=hamlet_size, woodland_density=woodland_density, shrub_budget=shrub_budget,
                            streamside_shrub_share=streamside_shrub_share,
                            house_form=house_form, house_seed=house_seed, house_roof=house_roof, house_attachment=house_attachment, house_entry=house_entry,
                            longhouse_length=longhouse_length,
                            house_floor=house_floor, house_foundation=house_foundation, furnish_houses=furnish_houses,
                            house_hearth=house_hearth,
                            workroom_use=workroom_use, furniture_seed=furniture_seed,
                            enable_grown_trees=enable_grown_trees, settlement_tree_budget=settlement_tree_budget,
                            fenced_yards=fenced_yards, include_tower=include_tower, include_hut=include_hut,
                            grass_profile=grass_profile, conifer_share=conifer_share, conifer_budget=conifer_budget,
                            broadleaf_budget=broadleaf_budget, grown_woodland_cover=grown_woodland_cover,
                            stand_variation=stand_variation, alder_cover=alder_cover,
                            old_growth_detail_reach=old_growth_detail_reach,
                            fern_density=fern_density, forest_floor_budget=forest_floor_budget,
                            enable_grown_shrubs=enable_grown_shrubs, kitchen_garden=kitchen_garden, garden_beds=garden_beds,
                            garden_bed_source=garden_bed_source,
                            hay_meadow=hay_meadow, haystacks=haystacks, meadow_size=meadow_size, mown_percent=mown_percent,
                            haystack_source=haystack_source)
        if hamlet := scene.get("hamlet"):
            from r077_residents import street_route
            for structure in hamlet["structures"]:
                structure["walkFromRoad"] = street_route(hamlet["paths"], hamlet["connection"], structure["approach"])
        from r077_hamlet import export_houses
        house_outputs = export_houses(stage, hamlet, public, asset_tooling)
        render_map(shaped, land, stage, hamlet=hamlet)
        bend = render_track_detail(prepared.coarse_tracks, land["lanes"], stage)
        bend["height"] = float(surface.height_at(bend["x"], bend["z"]))
        report = {**prepared.report, "scene": scene, "houseOutputs": house_outputs}
        report["seeds"] = {**report["seeds"], "scenery": vegetation_seed}
        report["reviewBend"] = bend
        parameters = {}
        if prepared.relief_amplitude != DEFAULT_RELIEF_AMPLITUDE:
            parameters["reliefAmplitude"] = prepared.relief_amplitude
        if prepared.quarry_cut_depth:
            parameters["quarryCutDepth"] = prepared.quarry_cut_depth
        if prepared.water_bed_depth:
            parameters["waterBedDepth"] = prepared.water_bed_depth
        if prepared.shoreline_trim:
            parameters["shorelineTrim"] = prepared.shoreline_trim
        if meadow_budget != DEFAULT_MEADOW_BUDGET:
            parameters["meadowBudget"] = meadow_budget
        if hamlet_size:
            parameters.update(hamletSize=hamlet_size, houseForm=house_form, houseSeed=house_seed, houseRoof=house_roof)
            if longhouse_length != DEFAULT_LONGHOUSE_LENGTH:
                parameters["longhouseLength"] = longhouse_length
            if house_attachment != "none":
                parameters["houseAttachment"] = house_attachment
            if house_entry != "flush":
                parameters["houseEntry"] = house_entry
            if house_floor != "earth":
                parameters["houseFloor"] = house_floor
            if house_foundation != "stock":
                parameters["houseFoundation"] = house_foundation
            if furnish_houses:
                parameters["furnishHouses"] = True
            if house_hearth:
                parameters["houseHearth"] = True
            if workroom_use != "empty":
                parameters["workroomUse"] = workroom_use
            if furniture_seed and (furnish_houses or workroom_use != "empty"):
                parameters["furnitureSeed"] = furniture_seed
            parameters.update(fencedYards=fenced_yards, includeTower=include_tower, includeHut=include_hut)
        if kitchen_garden:
            parameters.update(kitchenGarden=True, gardenBeds=garden_beds)
            if garden_bed_source != "published":
                parameters.update(gardenBedSource=garden_bed_source, gardenCropSeed=garden_crop_seed)
        if hay_meadow:
            parameters.update(hayMeadow=True, haystacks=haystacks, meadowSize=meadow_size, mownPercent=mown_percent)
            if haystack_source != "published":
                parameters["haystackSource"] = haystack_source
        if enable_grown_trees:
            parameters["grownTrees"] = True
            if settlement_tree_budget:
                parameters["settlementTreeBudget"] = settlement_tree_budget
        if woodland_density != 100:
            parameters["woodlandDensity"] = woodland_density
        if enable_grown_shrubs:
            parameters["grownShrubs"] = True
        if shrub_budget:
            parameters["shrubBudget"] = shrub_budget
        if streamside_shrub_share:
            parameters["streamsideShrubShare"] = streamside_shrub_share
        if grass_profile != GrassProfile():
            parameters["groundcover"] = {"grassDensity": grass_profile.density, "grassMix": grass_profile.mix,
                                         "flowersEnabled": grass_profile.flowers_enabled, "grassPatchScale": grass_profile.patch_scale}
            if grass_profile.woodland_cover:
                parameters["groundcover"]["woodlandGrassCover"] = grass_profile.woodland_cover
            if grass_profile.hillside_cover:
                parameters["groundcover"]["hillsideGrassCover"] = grass_profile.hillside_cover
            if grass_profile.ground_ecology:
                parameters["groundcover"]["groundEcology"] = grass_profile.ground_ecology
        if conifer_share != 25:
            parameters["coniferShare"] = conifer_share
        if conifer_budget:
            parameters["coniferDetailBudget"] = conifer_budget
        if broadleaf_budget:
            parameters["broadleafDetailBudget"] = broadleaf_budget
        if grown_woodland_cover:
            parameters["grownWoodlandCover"] = grown_woodland_cover
        if stand_variation:
            parameters["standVariation"] = stand_variation
        if alder_cover:
            parameters["alderCover"] = alder_cover
        if old_growth_detail_reach:
            parameters["oldGrowthDetailReach"] = old_growth_detail_reach
        if fern_density != 100:
            parameters["fernDensity"] = fern_density
        if forest_floor_budget:
            parameters["forestFloorBudget"] = forest_floor_budget
        if parameters:
            report["parameters"] = parameters
        district = land["district"]
        report["district"] = {"buildings": len(district["town"]["buildings"]), "residents": len(district["residents"]),
                              "townToChamberMetres": district["townToChamberMetres"]}
        (stage / "district.json").write_text(json.dumps(district, allow_nan=False, separators=(",", ":")) + "\n")
        (stage / "terrain.json").write_text(prepared.terrain_text, encoding="utf-8", newline="\n")
        (stage / "tracks.json").write_text(json.dumps(prepared.tracks, allow_nan=False) + "\n")
        report["sha256"] = {name: hashlib.sha256((stage / name).read_bytes()).hexdigest()
                            for name in ("region.glb", "region.png", "track-fit.png", "tracks.json", "terrain.json",
                                         "district.json", "grass-field.json")}
        for product in house_outputs:
            report["sha256"].update(product["sha256"])
        (stage / "candidate.json").write_text(json.dumps(report, indent=2, allow_nan=False) + "\n")
        for name in (*report["sha256"], "candidate.json"):
            (stage / name).replace(out / name)
    return report


def build_candidate(args):
    if args.kitchen_garden and not args.hamlet_size:
        raise SystemExit("The kitchen garden needs at least one fitted hamlet house. Use --hamlet-size 1 or more.")
    out = artifact_destination(args.out)
    grass = GrassProfile(density=args.grass_density, mix=args.grass_mix, flowers_enabled=args.flowers_enabled,
                        patch_scale=args.grass_patch_scale, woodland_cover=args.woodland_grass_cover,
                        hillside_cover=args.hillside_grass_cover, ground_ecology=args.ground_ecology)
    prepared = prepare_candidate(args.seed, args.relief_amplitude, args.public,
                                 quarry_cut_depth=args.quarry_cut_depth, water_bed_depth=args.water_bed_depth,
                                 shoreline_trim=args.shoreline_trim)
    report = publish_candidate(prepared, out, args.public, args.asset_tooling, args.vegetation_seed, args.meadow_budget,
                               hamlet_size=args.hamlet_size, woodland_density=args.woodland_density, shrub_budget=args.shrub_budget,
                               streamside_shrub_share=args.streamside_shrub_share,
                               house_form=args.house_form, house_seed=args.house_seed, house_roof=args.house_roof, house_attachment=args.house_attachment, house_entry=args.house_entry,
                               longhouse_length=args.longhouse_length,
                               house_floor=args.house_floor, house_foundation=args.house_foundation,
                               furnish_houses=args.furnish_houses,
                               house_hearth=args.house_hearth,
                               workroom_use=args.workroom_use,
                               furniture_seed=args.furniture_seed,
                               enable_grown_trees=args.grown_trees, settlement_tree_budget=args.settlement_tree_budget,
                               fenced_yards=args.fenced_yards, include_tower=args.include_tower, include_hut=args.include_hut,
                               grass_profile=grass, conifer_share=args.conifer_share, conifer_budget=args.conifer_detail_budget,
                               broadleaf_budget=args.broadleaf_detail_budget, grown_woodland_cover=args.grown_woodland_cover,
                               stand_variation=args.stand_variation, alder_cover=args.alder_cover,
                               old_growth_detail_reach=args.old_growth_detail_reach,
                               fern_density=args.fern_density, forest_floor_budget=args.forest_floor_budget,
                               enable_grown_shrubs=args.grown_shrubs, kitchen_garden=args.kitchen_garden, garden_beds=args.garden_beds,
                               hay_meadow=args.hay_meadow, haystacks=args.haystacks, meadow_size=args.meadow_size, mown_percent=args.mown_percent)
    print(f"Built {out} with {len(report['sites'])} workings and {report['verification']['uniqueTrackMetres']} m of haul track")
    return 0
