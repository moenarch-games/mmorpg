"""Fit a small optional working hamlet beside an existing quarry haul track."""

from hashlib import sha256
import json
from math import atan2, cos, pi, sin
from pathlib import Path

import numpy as np
import shapely

from r077_foundations import FOUNDATION_BURIAL, FootingFitError, fit_foundation_parts
from r077_glb import Geometry
from r077_house import (
    DEFAULT_HOUSE_SEED,
    FLOOR_TILE,
    HOUSE_FRAME,
    HOUSE_FOUNDATIONS,
    HOUSE_RECIPE_SCHEMA,
    add_outpost_structure,
    compose_house,
    door_open_angle,
    furnish_cottage,
    furnish_workroom,
    house_entrance_hinge,
    house_parts,
    house_requests,
    plan_houses,
    measure_parts,
    outpost_descriptor,
    select_house_forms,
)
from r077_parameters import DEFAULT_LONGHOUSE_LENGTH, MAX_HAMLET_FOOTING
from r077_settlement_props import WORKROOM_USES
from r077_town import OUTPOST_RECIPES, _building_parts, _height, _perimeter, _rotation, _spaced, _street, _world
from r077_tracks import TRACK_HALF_WIDTH, _dry_region

TRACK_NODE = "Hamlet access paths"
MAX_GRADE = 0.22
TOWER = "scenery/fortress.kit/scenes/fortress.kit.corner-tower/default.gltf"
FENCE = "scenery/settlement.props/scenes/settlement.props.fence/default.gltf"
# The 1.14 m posts lean with the rail. Limit their reach past the plan
# to less than the 12 cm used by the tighter fitted-plot clearance.
PLOT_FENCE_MAX_GRADE = 0.10
HOUSES = ((-7.5, 12, pi / 2, 2), (8.5, 13, -pi / 2, 2), (-7.5, 24, pi / 2, 3))
TRUNK = [[0, 0], [0, 6], [0.4, 12], [0, 23], [0, 28.5]]


def _position(surface, point):
    x, z = point
    return [float(x), float(surface.height_at(x, z)), float(z)]


def _plans(size, public, asset_tooling, house_form, house_seed, house_roof, house_attachment, longhouse_length,
           house_entry, house_floor, furnish_houses, house_hearth, workroom_use, furniture_seed, include_tower, include_hut, measured):
    plans = []
    forms = select_house_forms(house_form, house_seed, size)
    planned = plan_houses(asset_tooling, house_requests(house_form, house_seed, size, house_roof, house_attachment,
                                                       house_entry, house_floor, longhouse_length=longhouse_length))
    open_angle = door_open_angle(public) if planned else 0
    if planned and house_floor == "planks" and not (Path(public) / FLOOR_TILE).is_file():
        raise ValueError("Stage Asset Tooling's outpost-floor.kit under buildings in the public directory for planked houses")
    for i, (lot, form, plan) in enumerate(zip(HOUSES, forms, planned), 1):
        parts, door, walls = house_parts(plan, open_angle)
        if house_attachment != "none" and i == 3:
            # This lot shares the first house's side of the lane. Leave room
            # between the projecting roofs and fenced yards on that side.
            u, v, turn, join = lot
            lot = (u, v + 4, turn, join)
        layout = plan["plan"]
        floor = layout.get("floor")
        workroom = layout.get("workroom")
        if (workroom is not None) != (house_attachment == "side-workroom"):
            raise ValueError("Outpost plan disagrees with the requested workroom")
        if (floor is not None) != (house_floor == "planks"):
            raise ValueError("Outpost plan disagrees with the requested floor")
        if floor:
            board_outline = shapely.Polygon(floor["outline"])
            tx, ty, tz = layout["steps"][0]["translation"]
            interior = [tx, tz - 1.1]
            if (floor["material"] != "planks" or not floor["tiles"] or not board_outline.is_valid
                    or not board_outline.contains(shapely.Point(interior))):
                raise ValueError("Outpost plan contains an invalid plank floor or doorway access")
            floor = {**floor, "threshold": [tx, ty, tz]}
            keep_clear = None
            if workroom:
                room = shapely.box(*workroom["bounds"])
                passage = np.asarray(workroom["passage"])[[0, 2]]
                if not board_outline.buffer(-0.35).covers(shapely.Point(passage)):
                    raise ValueError("Outpost plank floor leaves no continuous workroom passage")
                centre = np.asarray(shapely.MultiPoint(walls).bounds).reshape(2, 2).mean(axis=0)
                if house_hearth:
                    # Leave room to turn before the partition, then cross the opening square on.
                    approach = passage.copy()
                    approach[0] -= np.sign(passage[0] - centre[0]) * (floor["wallInset"] + 0.5)
                    keep_clear = shapely.LineString([centre, approach, passage, room.centroid])
                else:
                    keep_clear = shapely.LineString([centre, passage, room.centroid])
            if furnish_houses:
                parts = furnish_cottage(public, parts, floor, (furniture_seed or house_seed) + i, measured,
                                         keep_clear=keep_clear, workroom=room if workroom_use == "weaving" else None,
                                         house_hearth=house_hearth)
            if workroom_use == "weaving":
                parts = furnish_workroom(public, parts, floor, room, passage, (furniture_seed or house_seed) + i, measured)
                workroom = {**workroom, "use": workroom_use}
        entry = layout.get("entry")
        enclosure = None
        if entry or workroom:
            ring = shapely.Polygon(layout["footprint"]["enclosedOutline"])
            if not ring.is_valid:
                raise ValueError("Invalid enclosed wall outline in Outpost plan")
            enclosure = np.asarray(ring.exterior.coords)[:-1]
        if entry:
            opening = shapely.box(entry["left"], entry["threshold"][2], entry["right"], entry["facadeZ"])
            entry = {**entry, "footprint": np.asarray(opening.exterior.coords)[:-1]}
        plans.append((f"house-{i:02}", "house", lot, [1, 1, 1], parts, door, form, walls, entry, floor,
                      workroom, enclosure))
    if include_hut:
        templates = json.loads(OUTPOST_RECIPES.read_text())["templates"]
        parts = [{"path": path, "name": name, "position": position, "yaw": angle}
                 for path, name, position, angle in _building_parts("smithy", templates)]
        plans.append(("hut-01", "hut", (8.5, 24, -pi / 2, 3), [0.72, 0.8, 0.61], parts,
                      (0, 2.31), None, None, None, None, None, None))
    if include_tower:
        plans.append(("tower-01", "tower", (0, 35, pi, 4), [0.53, 0.43, 0.53],
                      [{"path": TOWER, "position": [0, 0, 0], "yaw": 0}], (0, 3.7), None, None, None, None, None, None))
    for key, kind, site, scale, parts, door, form, walls, entry, floor, workroom, enclosure in plans:
        attachment = house_attachment if kind == "house" else "none"
        body, outline, supports, cover, eaves = measure_parts(public, parts, scale, measured, attachment)
        footprint = np.asarray(outline.exterior.coords)[:-1]
        if kind == "tower":
            # The tower walk ends just beyond the battered base.
            door = (0, float(footprint[:, 1].max()) + 0.35)
        if walls is not None:
            # Probe the entire supporting wall perimeter, as well as the eaves and interior.
            wall_ring = np.asarray(shapely.MultiPoint(walls).convex_hull.exterior.coords)
            bed = np.r_[_spaced(wall_ring, 0.7), np.asarray(body.exterior.coords)[:-1], [[0, 0]]]
        else:
            bed = footprint
        if workroom:
            room = shapely.box(*workroom["bounds"])
            bed = np.r_[bed, _spaced(np.asarray(room.exterior.coords), 0.7), [room.centroid.coords[0]]]
        yield (key, kind, site, scale, parts, door, form, footprint, bed, supports, cover, eaves, entry, floor,
               attachment, workroom, enclosure)


def _lots(origin, yaw, surface, plans, *, stepped=False):
    for (key, kind, (u, v, turn, join), scale, parts, door, form, outline, bed, supports, cover, eaves, entry, floor,
         attachment, workroom, enclosure) in plans:
        x, z = _world(*origin, yaw, (u, v))
        facing = yaw + turn
        footprint = _world(x, z, facing, outline)
        apron = _world(x, z, facing, door)
        facade = entry["facadeZ"] if entry else door[1]
        walk_up = _world(x, z, facing, (door[0], facade + 1.0))
        spot = _position(surface, (x, z))
        approach = _position(surface, apron)
        heights = _height(surface, _world(x, z, facing, bed))
        spread = np.ptp(heights)
        drop = 0.0
        if kind in {"house", "hut"}:
            # Keep the doorstep near the actual kit threshold while seating the stone plinth.
            spot[1] = approach[1] - 0.09
            is_stepped = stepped and kind == "house"
            max_drop = (MAX_HAMLET_FOOTING - FOUNDATION_BURIAL if is_stepped
                        else 0.47 if kind == "house" else 0.24)
            drop = float(spot[1] - np.min(heights))
            if (not is_stepped and spread > 0.99) or drop > max_drop or np.max(heights) > spot[1] + 0.7:
                return
        else:
            if spread > 0.85:
                return
            spot[1] = float(np.min(heights) - 0.03)
        if supports:
            support_plan = np.asarray(supports)
            support_height = _height(surface, _world(x, z, facing, support_plan[:, :2]))
            if not stepped and np.any(support_height < spot[1] + support_plan[:, 2] + 0.03):
                return
            if attachment == "side-porch":
                cover_samples = np.r_[_spaced(cover, .65), [shapely.Polygon(cover).centroid.coords[0]]]
                cover_height = _height(surface, _world(x, z, facing, cover_samples))
                if np.max(cover_height) > spot[1] + eaves - 2.0:
                    return
        record = {"id": key, "kind": kind, "node": f"Hamlet {key}", "position": spot, "yaw": facing,
                  "footprint": footprint.tolist(), "approach": approach, "scale": scale}
        if kind != "tower":
            record["parts"] = parts
        if form:
            record["houseForm"] = form
        if attachment != "none":
            record["houseAttachment"] = attachment
        if attachment == "side-porch":
            record["porchFootprint"] = _world(x, z, facing, cover[:-1]).tolist()
        if workroom:
            px, py, pz = workroom["passage"]
            passage_x, passage_z = _world(x, z, facing, (px, pz))
            room = shapely.box(*workroom["bounds"])
            record["workroom"] = {"side": workroom["side"],
                                  "footprint": _world(x, z, facing, np.asarray(room.exterior.coords)[:-1]).tolist(),
                                  "passage": [float(passage_x), spot[1] + py, float(passage_z)],
                                  "eaveElevation": spot[1] + workroom["eaveHeight"],
                                  "ridgeElevation": spot[1] + workroom["ridgeHeight"],
                                  **({"use": workroom["use"]} if "use" in workroom else {})}
        if enclosure is not None:
            record["enclosedFootprint"] = _world(x, z, facing, enclosure).tolist()
        branch = (walk_up, apron) if kind != "tower" else (apron,)
        if entry:
            mouth_x, _, mouth_z = entry["outerThreshold"]
            mouth = _world(x, z, facing, (mouth_x, mouth_z))
            branch = (walk_up, *_spaced(np.array([mouth, apron]), .2))
            record["houseEntry"] = "recessed"
            record["entry"] = {"mouth": _position(surface, mouth),
                               "threshold": [float(apron[0]), spot[1] + entry["threshold"][1], float(apron[1])],
                               "footprint": _world(x, z, facing, entry["footprint"]).tolist(), "depth": entry["depth"]}
        if floor:
            elevation = spot[1] + floor["top"] * scale[1]
            tx, ty, tz = floor["threshold"]
            threshold = _world(x, z, facing, np.asarray([tx, tz]) * np.asarray(scale)[[0, 2]])
            outline = _world(x, z, facing, np.asarray(floor["outline"]) * np.asarray(scale)[[0, 2]])
            record["floor"] = {"material": floor["material"], "elevation": elevation, "wallInset": floor["wallInset"],
                               "tiles": len(floor["tiles"]), "outline": outline.tolist(),
                               "threshold": [float(threshold[0]), spot[1] + ty * scale[1], float(threshold[1])]}
            if "workroomInset" in floor:
                record["floor"]["workroomInset"] = floor["workroomInset"]
        yield record, branch, join, float(spread), drop


def fit_fence_lines(surface, segments, prefix, *, max_grade=0.28):
    """Fit the published two-metre rails to a set of open or closed plan edges."""
    result = []
    for segment in segments:
        points = _spaced(segment, 2)
        for a, b in zip(points, points[1:]):
            ax, ay, az = _position(surface, a)
            bx, by, bz = _position(surface, b)
            dx, dz = bx - ax, bz - az
            run = np.hypot(dx, dz)
            if abs(by - ay) / run > max_grade:
                return None
            angle = atan2(-dz, dx)
            tilt = atan2(by - ay, run) / 2
            sy, cy, sz, cz = sin(angle / 2), cos(angle / 2), sin(tilt), cos(tilt)
            centre = ((ax + bx) / 2, (az + bz) / 2)
            plan = _perimeter(*centre, angle, run, 0.18)
            result.append({"node": f"{prefix}{len(result) + 1:02}", "footprint": plan.tolist(),
                           "position": [centre[0], (ay + by) / 2, centre[1]],
                           "rotation": [sy * sz, sy * cz, cy * sz, cy * cz],
                           "scale": [float(np.hypot(run, by - ay) / 2), 1, 1]})
    return result


def _fences(houses, surface):
    segments = []
    for house in houses:
        x, _, z = house["position"]
        yaw = house["yaw"]
        # Enclose the house's rear and leave the lane and front door fully open.
        local = _world(0, 0, -yaw, np.asarray(house["footprint"]) - [x, z])
        left, rear = local.min(axis=0) - [0.65, 0.75]
        right, front = local.max(axis=0) + [0.65, -0.5]
        for segment in ([(left, rear), (right, rear)], [(left, rear), (left, front)],
                        [(right, rear), (right, front)]):
            segments.append(_world(x, z, yaw, segment))
    return fit_fence_lines(surface, segments, "Hamlet fence-")


def _fit(origin, yaw, surface, open_ground, road, fenced_yards, plans, *, stepped=False):
    lots = list(_lots(origin, yaw, surface, plans, stepped=stepped))
    if len(lots) != len(plans):
        return None
    last = max(lot[2] for lot in lots)
    trunk = _world(*origin, yaw, TRUNK[:last + 1])
    structures = [item[0] for item in lots]
    feet = [shapely.Polygon(item["footprint"]) for item in structures]
    if not all(open_ground.covers(foot) and road.disjoint(foot) and
               all(foot.disjoint(other) for other in feet[:i]) for i, foot in enumerate(feet)):
        return None
    paths, walk, grades = [], [], []
    for i, stations in enumerate([trunk, *[np.asarray([trunk[join], *approach]) for _, approach, join, _, _ in lots]]):
        footprint = shapely.LineString(stations).buffer(1.05 if i == 0 else 0.85, cap_style="flat")
        after_join = shapely.LineString(stations[1:]).buffer(1.05, cap_style="flat") if i == 0 else footprint
        if (not open_ground.covers(footprint) or not road.disjoint(after_join)
                or any(footprint.intersects(foot) for j, foot in enumerate(feet, 1) if i != j)):
            return None
        plan = _spaced(stations, 1.1)
        heights = _height(surface, plan)
        grade = np.max(abs(np.diff(heights)) / np.linalg.norm(np.diff(plan, axis=0), axis=1))
        if grade > MAX_GRADE:
            return None
        grades.append(grade)
        walk.append(footprint)
        paths.append(np.c_[plan[:, 0], heights, plan[:, 1]].tolist())
    for i, item in enumerate(structures, 1):
        item["approach"] = paths[i][-1]
    fence = _fences([item for item in structures if item["kind"] == "house"], surface) if fenced_yards else []
    if fence is None:
        return None
    walk_union = shapely.union_all(walk)
    for line in fence:
        shape = shapely.Polygon(line["footprint"])
        if (not open_ground.covers(shape) or not road.disjoint(shape) or not walk_union.disjoint(shape)
                or any(shape.intersects(foot) for foot in feet)):
            return None
    score = sum(item[3] for item in lots) + max(grades) * 7
    exposed_bank = stepped and any(drop >= 0.55 and item["kind"] == "house" for item, _, _, _, drop in lots)
    return score, exposed_bank, structures, paths, fence, float(max(grades))


def hamlet_plans(grid, land, surface, size, *, public, asset_tooling, fenced_yards=True, include_tower=True, include_hut=True,
                 house_form="mixed", house_seed=DEFAULT_HOUSE_SEED, house_roof="family", house_attachment="none",
                 house_entry="flush", house_floor="earth", house_foundation="stock", furnish_houses=False, house_hearth=False,
                 workroom_use="empty", furniture_seed=0, longhouse_length=DEFAULT_LONGHOUSE_LENGTH):
    """Yield fitted roadside house lots in score order for dependent plots to evaluate."""
    if house_foundation not in HOUSE_FOUNDATIONS:
        raise ValueError(f"Unknown house foundation {house_foundation}")
    if type(furnish_houses) is not bool or (furnish_houses and house_floor != "planks"):
        raise ValueError("Choose timber planks to furnish the houses")
    if type(house_hearth) is not bool or (house_hearth and not furnish_houses):
        raise ValueError("Cooking hearths require furnished houses")
    if workroom_use not in WORKROOM_USES:
        raise ValueError(f"Unknown workroom use {workroom_use}")
    if workroom_use != "empty" and (house_attachment != "side-workroom" or house_floor != "planks"):
        raise ValueError("A weaving room needs an enclosed side workroom with timber planks")
    if type(furniture_seed) is not int or not 0 <= furniture_seed <= 0xffffffff:
        raise ValueError("Furniture seed must be an unsigned 32-bit integer")
    stepped = house_foundation == "stepped"
    measured = {}
    plans = list(_plans(size, public, asset_tooling, house_form, house_seed, house_roof,
                        house_attachment, longhouse_length, house_entry, house_floor, furnish_houses, house_hearth,
                        workroom_use, furniture_seed,
                        include_tower, include_hut, measured))
    district = land["district"]
    town, cave = district["town"], district["cave"]
    region, water = _dry_region(grid)
    roads = shapely.MultiLineString(land["lanes"])
    road = roads.buffer(TRACK_HALF_WIDTH + 0.25)
    workings = [shapely.Point(site["x"], site["z"]).buffer(site["radius"] + 5.5) for site in land["sites"]]
    quarries = [np.array([site["x"], site["z"]]) for site in land["sites"] if site["kind"] == "quarry"]
    protected = [*workings, *[shapely.Point(x, z).buffer(radius + 6.0)
                              for x, z, radius in [*town["clearings"], *cave["clearings"]]]]
    open_ground = region.buffer(-2).difference(water.buffer(3)).difference(shapely.union_all(protected))
    shapely.prepare(open_ground)
    fitted = []
    for line in land["lanes"]:
        lane = np.asarray(line)
        station = np.r_[0, np.cumsum(np.linalg.norm(np.diff(lane, axis=0), axis=1))]
        for i in np.unique(np.searchsorted(station, np.arange(15, station[-1] - 15, 5))):
            point = lane[i]
            distance = min(np.linalg.norm(point - quarry) for quarry in quarries)
            if not 35 < distance < 420 or not open_ground.covers(shapely.Point(point)):
                continue
            heading = lane[i + 3] - lane[i - 3]
            angle = atan2(heading[0], heading[1])
            for turn in (pi / 2, -pi / 2, pi * 0.40, -pi * 0.40, pi * 0.60, -pi * 0.60):
                fit = _fit(point, angle + turn, surface, open_ground, road, fenced_yards, plans, stepped=stepped)
                if fit is None:
                    continue
                score, exposed_bank, *layout = fit
                fitted.append(((not exposed_bank, score + distance / 49), layout))
    if not fitted:
        raise ValueError(f"No dry roadside footprint fits {size} hamlet house(s) and the selected supporting features")
    depths = {}
    if stepped:
        for asset in outpost_descriptor(public)["assets"]:
            footing = asset.get("footing")
            if footing and footing["height"] <= MAX_HAMLET_FOOTING:
                depths.setdefault(footing["kind"], []).append(footing["height"])
    footprints = {path: hull for path, (hull, _) in measured.items()}
    yielded = False
    for _, (structures, paths, fence, grade) in sorted(fitted, key=lambda candidate: candidate[0]):
        if stepped:
            try:
                for item in structures:
                    if item["kind"] != "house":
                        continue
                    item["parts"], item["foundations"] = fit_foundation_parts(
                        surface, item["position"], item["yaw"], item["scale"], item["parts"], footprints, depths,
                    )
            except FootingFitError:
                continue
        yielded = True
        yield _hamlet_layout(size, structures, paths, fence, grade)
    if not yielded:
        raise ValueError("No roadside hamlet fits the published stepped foundation depths")


def place_hamlet(grid, land, surface, size, **settings):
    """Find the cheapest fit when no dependent plots are requested."""
    return next(hamlet_plans(grid, land, surface, size, **settings))


def _hamlet_layout(size, structures, paths, fences, grade):
    clearings = []
    for structure in structures:
        x, _, z = structure["position"]
        radius = np.max(np.linalg.norm(np.asarray(structure["footprint"]) - [x, z], axis=1))
        clearings.append([x, z, float(radius + 0.8)])
    for f in fences:
        x, _, z = f["position"]
        clearings.append([x, z, 1.2])
    clearings.extend([x, z, 2.1] for path in paths for x, _, z in path[::3])
    return {"size": size, "trackNode": TRACK_NODE, "connection": paths[0][0], "paths": paths,
            "structures": structures, "fences": fences, "clearings": clearings, "maxGradePercent": round(100 * grade, 2)}


def add_hamlet(scene, surface, hamlet):
    """Place the fetched Outpost, fortress and settlement assets on the fitted footprints."""
    ground = Geometry()
    widths = [0.95, *(0.62 if item.get("houseEntry") == "recessed" else 0.73 for item in hamlet["structures"])]
    coverage = [_street(ground, surface, line, width, (0.95, 0.92, 0.88))
                for line, width in zip(hamlet["paths"], widths)]
    scene.node(TRACK_NODE, ground.mesh(scene, TRACK_NODE, alpha=np.concatenate(coverage)), extras={"terrainOverlay": True})
    scene.terrain_material(TRACK_NODE, "path")
    for item in hamlet["structures"]:
        name, position, yaw = item["node"], item["position"], item["yaw"]
        if item["kind"] != "tower":
            add_outpost_structure(scene, item, position, yaw)
        else:
            scene.model(TOWER, name, translation=position, rotation=_rotation(yaw),
                        scale=item["scale"])
    for fence in hamlet["fences"]:
        scene.model(FENCE, fence["node"], translation=fence["position"], rotation=fence["rotation"], scale=fence["scale"])


def export_houses(stage, hamlet, public, asset_tooling):
    """Stage local, textured GLBs and replay recipes for the houses in the regional bake."""
    if not hamlet:
        return []
    from check_r077_district import ReviewMesh
    from check_r077_hamlet import _local
    from check_r077_models import check_published_models

    region = ReviewMesh(stage / "region.glb")
    outputs = []
    for item in hamlet["structures"]:
        if item["kind"] != "house":
            continue
        model, recipe = f"{item['id']}.glb", f"{item['id']}.recipe.json"
        receipt = compose_house(stage / model, item, public, asset_tooling)

        local_scene = ReviewMesh(stage / model)
        name = item["node"]
        if set(local_scene.nodes) != {name}:
            raise ValueError(f"{model} has unexpected root nodes")
        check_published_models(local_scene, receipt, public)
        regional_triangles = _local(region.triangles(name), item["position"], item["yaw"])
        local_triangles = local_scene.triangles(name)
        if (local_triangles.shape != regional_triangles.shape
                or not np.allclose(local_triangles, regional_triangles, atol=0.00025, rtol=0)):
            raise ValueError(f"{model} geometry disagrees with the fitted regional house")
        hinge = house_entrance_hinge(local_scene, name, item["parts"])
        approach = _local(item["approach"], item["position"], item["yaw"])
        data = {"schema": HOUSE_RECIPE_SCHEMA, "id": item["id"], "form": item["houseForm"],
                **({"attachment": item["houseAttachment"]} if "houseAttachment" in item else {}),
                **({"entryProfile": item["houseEntry"]} if "houseEntry" in item else {}),
                **({"flooring": item["floor"]["material"]} if "floor" in item else {}),
                "frame": HOUSE_FRAME,
                "root": {"name": name, "scale": item["scale"]},
                "entrance": {"hinge": hinge.round(8).tolist(), "approach": approach.round(8).tolist(),
                             "leaf": "open-inward"},
                "parts": item["parts"], "sources": receipt["assets"],
                "model": {"file": model, "sha256": receipt["sha256"]}}
        if workroom := item.get("workroom"):
            x, y, z = item["position"]
            plan = np.asarray(workroom["footprint"])
            bounds = shapely.Polygon(_local(np.c_[plan[:, 0], np.full(len(plan), y), plan[:, 1]],
                                            [x, y, z], item["yaw"])[:, [0, 2]]).bounds
            data["workroom"] = {"side": workroom["side"], "bounds": np.round(bounds, 8).tolist(),
                                "passage": _local(workroom["passage"], item["position"], item["yaw"]).round(8).tolist(),
                                "eaveHeight": round(workroom["eaveElevation"] - y, 8),
                                "ridgeHeight": round(workroom["ridgeElevation"] - y, 8),
                                **({"use": workroom["use"]} if "use" in workroom else {})}
        recipe_text = json.dumps(data, ensure_ascii=False, indent=2, allow_nan=False) + "\n"
        (stage / recipe).write_text(recipe_text, encoding="utf-8", newline="\n")
        outputs.append({"id": item["id"], "form": item["houseForm"], "glb": model, "recipe": recipe,
                        "sha256": {model: receipt["sha256"],
                                   recipe: sha256(recipe_text.encode("utf-8")).hexdigest()}})
    return outputs
