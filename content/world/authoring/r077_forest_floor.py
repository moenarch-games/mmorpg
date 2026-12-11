"""Fit the published forest-floor kit to r077's wooded trail margins."""

from collections import defaultdict
import hashlib
import json
from itertools import zip_longest
from pathlib import Path

import numpy as np
import shapely

from r077_broadleaves import SECTOR_SIZE


KIT = "greyhaven-forest-floor.kit"
PIECES = ("fern", "fern-large", "bracken", "bluebells", "wood-anemone", "mushrooms", "leaf-litter")
FLOWERS = ("bluebells", "wood-anemone")
ORIGIN = "patch-centre-on-ground"


def forest_floor_bounds(public):
    """Measure the union of the two published geometries in the kit's ground frame."""
    bundle = Path(public) / "scenery" / KIT
    manifest = json.loads((bundle / "manifest.json").read_bytes())
    published = {(item["key"], item["variant"]): item for item in manifest["assets"]}
    attachments = [item for asset in manifest["assets"] for item in asset["attachments"]
                   if item["name"] == "greyhaven-forest-floor-descriptor"]
    if len(attachments) != 1:
        raise ValueError("Expected one published forest-floor descriptor")

    def read(entry, path):
        data = (bundle / path).read_bytes()
        if path != entry["path"] or hashlib.sha256(data).hexdigest() != entry["sha256"]:
            raise ValueError(f"{path} differs from the forest-floor manifest")
        return json.loads(data)

    descriptor = read(attachments[0], f"attachments/{attachments[0]['sha256']}.json")
    if (descriptor["schema"], descriptor["units"], descriptor["up"], descriptor["handedness"],
            descriptor["origin"]) != ("greyhaven-forest-floor-descriptor-v1", "metre", "+Y", "right", ORIGIN):
        raise ValueError("Unsupported forest-floor descriptor")
    assets = {asset["key"]: asset for asset in descriptor["assets"]}
    expected = {f"{KIT}.{piece}" for piece in PIECES}
    if assets.keys() != expected or len(assets) != len(descriptor["assets"]):
        raise ValueError("Unexpected forest-floor pieces")
    bounds = {}
    for piece in PIECES:
        key = f"{KIT}.{piece}"
        asset = assets[key]
        levels = asset["lods"]["levels"]
        if (asset["origin"], asset["collision"], asset["maxDistance"]) != (ORIGIN, "none", 60) or [
                (level["variant"], level["referenceMaxDistance"]) for level in levels] != [("default", 40), ("lod1", 60)]:
            raise ValueError(f"Unexpected forest-floor semantics for {key}")
        boxes = []
        for lod in ("default", "lod1"):
            doc = read(published[key, lod], f"scenes/{key}/{lod}.gltf")
            if (len(doc["meshes"]) != 1 or sum("mesh" in node for node in doc["nodes"]) != 1
                    or any({"matrix", "scale", "rotation", "translation"} & node.keys() for node in doc["nodes"])):
                raise ValueError(f"Expected a single ground-centred mesh in {key}/{lod}")
            boxes.extend(doc["accessors"][part["attributes"]["POSITION"]] for part in doc["meshes"][0]["primitives"])
        lo = np.min([box["min"] for box in boxes], axis=0)
        hi = np.max([box["max"] for box in boxes], axis=0)
        if not np.all(np.isfinite([lo, hi])) or not np.all(hi > lo):
            raise ValueError(f"Invalid forest-floor bounds for {key}")
        bounds[piece] = {"min": lo.tolist(), "max": hi.tolist()}
    return bounds


def _support_samples(bounds, x, z, yaw, size):
    lo, hi = np.asarray([bounds["min"], bounds["max"]]) * size
    u, v = np.meshgrid(np.linspace(lo[0], hi[0], 5), np.linspace(lo[2], hi[2], 5))
    c, s = np.cos(yaw), np.sin(yaw)
    return x + c * u.ravel() + s * v.ravel(), z - s * u.ravel() + c * v.ravel()


def _support(surface, bounds, piece, x, z, yaw, size):
    height = float(surface.height_at(x, z))
    xs, zs = _support_samples(bounds, x, z, yaw, size)
    heights = surface.height_at(xs, zs)
    rise = float(np.ptp(np.append(heights, height)))
    c, s = np.cos(yaw / 2), np.sin(yaw / 2)
    if piece == "leaf-litter":
        # Fit through the centre. The litter mesh sits 1 cm above its own
        # plane, so reject broken ground that would have floating corners.
        offsets = np.column_stack((xs - x, zs - z))
        dx, dz = np.linalg.lstsq(offsets, heights - height, rcond=None)[0]
        error = float(np.max(np.abs(heights - height - offsets @ [dx, dz])))
        if error > 0.012 or np.hypot(dx, dz) > 0.28:
            return None
        normal = np.array([-dx, 1, -dz])
        normal /= np.linalg.norm(normal)
        qx, qw, qz = normal[2], 1 + normal[1], -normal[0]
        rotation = np.array([qx * c - qz * s, qw * s, qz * c + qx * s, qw * c])
        rotation /= np.linalg.norm(rotation)
        return height - 0.004, rotation.tolist(), rise, error

    relief_limit = min(0.30, bounds["max"][1] * size * 0.36)
    error = float(np.max(np.abs(heights - height)))
    if error > relief_limit:
        return None
    return height - 0.02 * size, [0, float(s), 0, float(c)], rise, error


def _habitat_weights(conifer, damp, edge, close_stem):
    # A patch has a predominant piece. Mixing comes from adjacent pockets
    # rather than independent species rolls at every plant centre.
    if close_stem:
        return [14, 18 if damp else 3, 0, 0, 0, 34, 20 if not conifer else 0]
    if conifer:
        return [27 if damp else 9, 23 if damp else 0, 35, 0, 0, 0, 0]
    if damp:
        return [29, 22, 7 if edge else 0, 18, 12, 0, 19]
    if edge:
        return [8, 0, 44, 16, 11, 0, 20]
    return [13, 0, 0, 28, 23, 0, 28]


def scatter_forest_floor(scene, surface, grid, outline, canopy, lane_samples, protected, outside_hamlet,
                         meadow_reservation, rng, budget, bounds, specimens):
    """Place compact woodland pockets around the retained tree stems."""
    if not len(canopy) or not len(lane_samples):
        return {}

    dry = grid["mask"] & np.isin(surface.cover, (1, 3, 4)) & ~grid["water"] & ~grid["road"]
    dry &= grid["slope"] <= 24
    if not dry.any():
        return {}
    rows, cols = np.where(~dry)
    x0 = surface.x0 + cols * surface.cell
    z0 = surface.z0 + rows * surface.cell
    blocked = shapely.box(x0, z0, x0 + surface.cell, z0 + surface.cell)
    if (footprint := grid.get("water_footprint")) is not None:
        # A fitted bank can reach into a dry survey cell at an inside bend.
        blocked = np.append(blocked, footprint)
    blocked = shapely.STRtree(blocked)
    centers = canopy[:, :2]
    stems = shapely.STRtree(shapely.points(centers))
    radii = {piece: float(np.hypot(*np.max(np.abs([value["min"], value["max"]]), axis=0)[[0, 2]]))
             for piece, value in bounds.items()}
    rain = np.asarray(grid.get("rain", np.ones_like(surface.height)))
    moist = np.percentile(rain[dry], 57)
    # Match broadleaf upgrades' route sectors, resolving equidistant samples
    # by coordinate so the same stem always belongs to the same sector.
    lane_points = np.unique(np.asarray(lane_samples), axis=0)
    lanes = shapely.STRtree(shapely.points(lane_points))
    (anchors, samples), distances = lanes.query_nearest(stems.geometries, return_distance=True)
    nearest = np.lexsort((samples, anchors))
    anchors, first = np.unique(anchors[nearest], return_index=True)
    nearest = nearest[first]
    samples, distances = samples[nearest], distances[nearest]
    eligible = np.flatnonzero(distances <= 45)
    eligible = rng.permutation(eligible)
    eligible = eligible[np.argsort(distances[eligible] // 12, kind="stable")]
    sectors = np.floor(lane_points[samples] / SECTOR_SIZE).astype(int)
    queues = defaultdict(list)
    for i in eligible:
        queues[tuple(sectors[i])].append(anchors[i])
    # Round-robin sectors before taking another anchor from the same stretch.
    order = (anchor for turn in zip_longest(*(queues[key] for key in sorted(queues)))
             for anchor in turn if anchor is not None)
    accepted = []
    pockets = []
    occupied = defaultdict(list)

    def spaced(x, z, radius):
        ix, iz = int(x // 6), int(z // 6)
        cell = (ix, iz)
        neighbours = (item for i in (-1, 0, 1) for j in (-1, 0, 1)
                      for item in occupied.get((ix + i, iz + j), ()))
        if any(np.hypot(x - u, z - v) < 0.69 * (radius + other) + 0.30 for u, v, other in neighbours):
            return False
        occupied[cell].append((x, z, radius))
        return True

    for anchor in order:
        sx, sz = centers[anchor]
        angle = rng.uniform(-np.pi, np.pi)
        offset = rng.uniform(1.0, 4.2)
        cx, cz = sx + offset * np.cos(angle), sz + offset * np.sin(angle)
        centre = shapely.Point(cx, cz)
        if pockets and np.any(np.linalg.norm(np.asarray(pockets) - [cx, cz], axis=1) < 6.5):
            continue
        r, c, _, _ = surface.cell_position(cx, cz)
        if not dry[r, c]:
            continue
        local = stems.query(centre, predicate="dwithin", distance=9)
        damp = surface.cover[r, c] == 4 or rain[r, c] >= moist
        weights = _habitat_weights(bool(canopy[anchor, 2]), damp, len(local) < 3, offset < 1.65)
        piece = PIECES[rng.choice(len(PIECES), p=np.asarray(weights) / sum(weights))]
        attempts = 20
        target = 2 if piece == "mushrooms" else rng.integers(3, 7)
        angles = rng.uniform(-np.pi, np.pi, attempts)
        spread = 1.1 if piece == "mushrooms" else (5.0 if piece == "bracken" else 3.2)
        offsets = spread * np.sqrt(rng.random(attempts))
        xs, zs = cx + offsets * np.cos(angles), cz + offsets * np.sin(angles)
        sizes = rng.uniform(0.77, 1.14, attempts)
        footprint = radii[piece] * sizes
        yaws = rng.uniform(-np.pi, np.pi, attempts)
        points = shapely.points(xs, zs)
        nearest, stem_distances = stems.query_nearest(points, all_matches=False, return_distance=True)
        _, routes = lanes.query_nearest(points, all_matches=False, return_distance=True)
        valid = (routes >= 3.2 + footprint) & (routes <= 60)
        valid &= (stem_distances >= footprint + 0.24) & (stem_distances <= 7.0)
        valid &= shapely.contains_xy(outline, xs, zs) & (shapely.distance(points, outline.boundary) >= footprint)
        valid &= outside_hamlet(xs, zs, footprint)
        if len(protected):
            dx = xs[:, None] - protected[:, 0]
            dz = zs[:, None] - protected[:, 1]
            valid &= np.all(np.hypot(dx, dz) >= protected[:, 2] + footprint[:, None], axis=1)
        if meadow_reservation is not None:
            valid &= shapely.distance(points, meadow_reservation) > footprint
        rows, cols, _, _ = surface.cell_position(xs, zs)
        in_damp_ground = (surface.cover[rows, cols] == 4) | (rain[rows, cols] >= moist)
        if piece in (*FLOWERS, "leaf-litter"):
            valid &= canopy[nearest[1], 2] == 0
            valid &= stem_distances <= 5.2
        if piece == "fern-large":
            valid &= in_damp_ground
        if piece == "mushrooms":
            valid &= stem_distances <= 1.75
        if piece == "bracken":
            valid &= (canopy[nearest[1], 2] == 1) | (len(local) < 3)
        idx = np.flatnonzero(valid)
        blocked_indices = blocked.query(points[idx], predicate="dwithin", distance=footprint[idx])[0]
        valid[idx[blocked_indices]] = False

        patch = len(pockets)
        count = 0
        for i in np.flatnonzero(valid):
            x, z, yaw, size = map(float, (xs[i], zs[i], yaws[i], sizes[i]))
            support = _support(surface, bounds[piece], piece, x, z, yaw, size)
            if support is None or not spaced(x, z, footprint[i]):
                continue
            y, rotation, rise, error = support
            habitat = "conifer" if canopy[nearest[1, i], 2] else "broadleaf"
            lod = "default" if routes[i] <= 40 else "lod1"
            accepted.append((piece, lod, (x, y, z, yaw, size, size, size), rotation, patch, habitat,
                             float(routes[i]), float(stem_distances[i]), float(footprint[i]), rise, error))
            count += 1
            if count == target or len(accepted) == budget:
                break
        if count:
            pockets.append((cx, cz))
        if len(accepted) == budget:
            break

    counts = defaultdict(int)
    batches = defaultdict(list)
    for piece, lod, placement, rotation, patch, habitat, route, stem, radius, rise, error in accepted:
        x, y, z, yaw, size, _, _ = placement
        path = f"scenery/{KIT}/scenes/{KIT}.{piece}/{lod}.gltf"
        name = f"Forest floor {piece} / {lod}"
        if piece == "leaf-litter":
            node = f"{name} / {counts[piece]}"
            scene.model(path, node, translation=[x, y, z], rotation=rotation, scale=[size] * 3)
        else:
            node = f"{name} / {int(x // 128)},{int(z // 128)}"
            batches[path, name].append(placement)
        if specimens is not None:
            specimens.append({"piece": piece, "habitat": habitat, "patch": patch, "path": path, "node": node,
                              "position": [x, y, z], "yaw": yaw, "rotation": rotation, "scale": [size] * 3,
                              "footprintRadius": radius, "routeDistance": route, "stemDistance": stem,
                              "supportRise": rise, "supportError": error})
        counts[piece] += 1
    for (path, name), placements in sorted(batches.items()):
        scene.model_instances(path, name, np.asarray(placements))
    return {f"Forest floor {piece}": count for piece, count in sorted(counts.items())}
