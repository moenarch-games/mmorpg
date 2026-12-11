"""Measure fitted plank floors and their terrain openings from the exported scene."""

from math import cos, sin

import numpy as np
import shapely

from r077_house import FLOOR_TILE


class FloorTerrain:
    """Query nearby atlas triangles without scanning the full terrain for every house."""

    def __init__(self, triangles):
        self.triangles = triangles
        self.plan = triangles[:, :, [0, 2]]
        low, high = self.plan.min(axis=1), self.plan.max(axis=1)
        self.index = shapely.STRtree(shapely.box(low[:, 0], low[:, 1], high[:, 0], high[:, 1]))

    def around(self, outline):
        ring = outline.buffer(0.10)
        polygons = shapely.polygons(self.plan[self.index.query(ring)])
        return shapely.union_all(shapely.intersection(polygons, ring))

    def near(self, outline):
        return self.triangles[self.index.query(outline.buffer(0.25))]


def _projection(triangles):
    polygons = shapely.polygons(triangles[:, :, [0, 2]])
    return shapely.union_all(polygons[shapely.area(polygons) > 1e-10])


def check_floor_geometry(name, outline, elevation, tiles, ground):
    """Prove that the board meshes close the cut and have solid exterior earth around them."""
    if not outline.is_valid or outline.area <= 0 or not tiles:
        raise ValueError(f"{name} has no valid floor outline or tiles")
    projections = []
    for vertices in tiles:
        low, high = vertices[:, :, 1].min(), vertices[:, :, 1].max()
        if abs(high - elevation) > 0.002 or low < elevation - 0.045:
            raise ValueError(f"{name} floor boards miss the nominal height")
        # A board can be bevelled, but the join must be backed by wood close
        # to its walking surface, rather than a hidden projection far below it.
        surface = vertices[np.all(vertices[:, :, 1] >= elevation - 0.012, axis=1)]
        projections.append(_projection(surface))
    actual = shapely.union_all(projections)
    if actual.symmetric_difference(outline).area > 0.008:
        raise ValueError(f"{name} floor leaves a gap or extends beyond the enclosed outline")
    if sum(shape.area for shape in projections) - actual.area > 0.008:
        raise ValueError(f"{name} has overlapping floor tiles")
    if ground.intersection(outline).area > 0.003:
        raise ValueError(f"{name} retains terrain through the plank floor")
    boundary = outline.buffer(0.08).difference(outline)
    if boundary.difference(ground).area > 0.003:
        raise ValueError(f"{name} terrain cut extends outside the plank floor")
    return actual


def check_floor_seam(name, outline, elevation, terrain_triangles):
    """Measure actual boundary segments at the join, regardless of the nearby slope."""
    edges = np.concatenate([terrain_triangles[:, [a, b]] for a, b in ((0, 1), (1, 2), (2, 0))])
    plan = edges[:, :, [0, 2]]
    boundary = outline.boundary
    tolerance = 0.0003  # GLB float32 coordinates around the kilometre scale.
    aligned = np.all(shapely.dwithin(boundary, shapely.points(plan.reshape(-1, 2)), tolerance).reshape(-1, 2), axis=1)
    aligned &= shapely.dwithin(boundary, shapely.points(plan.mean(axis=1)), tolerance)
    aligned &= np.linalg.norm(plan[:, 1] - plan[:, 0], axis=1) > 1e-6
    bands = shapely.buffer(shapely.linestrings(plan[aligned]), tolerance)
    if boundary.difference(shapely.union_all(bands)).length > 0.002:
        raise ValueError(f"{name} terrain leaves an open gap at its floor edge")
    height_error = np.max(abs(edges[aligned, :, 1] - elevation))
    if height_error > 0.002:
        raise ValueError(f"{name} terrain leaves a vertical gap at its floor edge")
    return float(height_error)


def check_house_floor(scene, item, hinge, local_walls, terrain, vertical_hits):
    name = item["node"]
    floor = item["floor"]
    outline = shapely.Polygon(floor["outline"])
    if floor["material"] != "planks" or abs(floor["wallInset"] - 0.32) > 0.002:
        raise ValueError(f"{name} has an unexpected floor type or wall offset")
    elevation = item["position"][1] + 0.02
    if abs(floor["elevation"] - elevation) > 0.002:
        raise ValueError(f"{name} floor receipt gives a different elevation")
    parts = [part for part in item["parts"] if part["path"] == FLOOR_TILE]
    if len(parts) != floor["tiles"]:
        raise ValueError(f"{name} floor receipt differs from the placed tile count")
    tiles = [np.concatenate(list(scene.triangle_parts(name, child=f"{name} / {part['name']}"))) for part in parts]
    actual = check_floor_geometry(name, outline, elevation, tiles, terrain.around(outline))
    check_floor_seam(name, outline, elevation, terrain.near(outline))

    def local(points):
        x, z = (np.asarray(points) - np.asarray(item["position"])[[0, 2]]).T
        c, s = cos(item["yaw"]), sin(item["yaw"])
        return np.column_stack((c * x - s * z, s * x + c * z))

    lo, hi = local_walls.min(axis=0) + 0.32, local_walls.max(axis=0) - 0.32
    expected = shapely.box(*lo, *hi)
    if entry := item.get("entry"):
        recess = shapely.Polygon(local(entry["footprint"]))
        left, rear, right, front = recess.bounds
        # The return walls stop at the room-side jamb face. Boards keep
        # wrapping past their ends while the centre of the sill stays earth.
        returns = shapely.box(left - 0.28, rear - 0.04, right + 0.28, front)
        sill = shapely.box(left, rear - 0.32, right, front)
        expected = expected.difference(returns.union(sill))
    if workroom := item.get("workroom"):
        left, rear, right, front = shapely.Polygon(local(workroom["footprint"])).bounds
        px, pz = local([np.asarray(workroom["passage"])[[0, 2]]])[0]
        inset = floor["wallInset"]
        # Keep earth below the partition and cut through it only at the door.
        neck = shapely.box(px - inset, pz - 0.6, px + inset, pz + 0.6)
        enclosed = shapely.box(left + inset, rear + inset, right - inset, front - inset)
        expected = shapely.union_all([expected, neck, enclosed])
    if shapely.Polygon(local(floor["outline"])).symmetric_difference(expected).area > 0.008:
        raise ValueError(f"{name} floor cut does not match the measured enclosed room")
    if "porchFootprint" in item and outline.intersection(shapely.Polygon(item["porchFootprint"])).area > 0.002:
        raise ValueError(f"{name} floor continues under its exterior porch")
    threshold = np.asarray(floor["threshold"])
    sweep = local([threshold[[0, 2]], np.asarray(hinge)[[0, 2]]])
    if (not np.allclose(sweep[0] - sweep[1], [.58, .12], atol=0.035, rtol=0)
            or abs(threshold[1] - hinge[1] + .01) > 0.035):
        raise ValueError(f"{name} floor entrance misses the baked threshold")
    approach = np.asarray(item["approach"])
    inward = np.array([-sin(item["yaw"]), 0, -cos(item["yaw"])])
    seam = shapely.LineString([approach[[0, 2]], threshold[[0, 2]]]).buffer(0.03)
    if seam.difference(terrain.around(seam)).area > 0.001:
        raise ValueError(f"{name} terrain cut crosses its walking threshold")
    boards = vertical_hits(np.concatenate(tiles))
    close = [boards.at(approach + inward * distance) for distance in np.linspace(0.35, 0.85, 6)]
    if not any(np.any(abs(hits - approach[1]) <= 0.14) for hits in close):
        raise ValueError(f"{name} plank floor is not reachable immediately inside its threshold")
    # Weld submillimetre float32 seams before using the actual tiles for traversal.
    return actual.buffer(0.0003).buffer(-0.0003)
