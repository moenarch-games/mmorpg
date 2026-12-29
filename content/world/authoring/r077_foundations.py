"""Fit authored Outpost foundation depths to the regional terrain mesh."""

from math import floor
import re

import numpy as np
import shapely

from r077_town import _world


FOUNDATION_BURIAL = 0.03
_FOUNDATION_PATH = re.compile(
    r"buildings/outpost\.kit/scenes/outpost\.kit\."
    r"(?P<family>foundation(?:-half|-corner|-chimney)?)-(?P<centimetres>\d{3})/default\.gltf"
)


class FootingFitError(ValueError):
    """The permitted Outpost foundation stock cannot support a fitted lot."""


def _ground_min(surface, footprint):
    """Find the minimum exactly on the raster's piecewise planar terrain."""
    x_min, z_min, x_max, z_max = footprint.bounds
    cell = surface.cell
    first_col = max(0, floor((x_min - surface.x0) / cell))
    first_row = max(0, floor((z_min - surface.z0) / cell))
    last_col = min(surface.cols - 1, floor((x_max - surface.x0) / cell))
    last_row = min(surface.rows - 1, floor((z_max - surface.z0) / cell))

    row, col = np.mgrid[first_row:last_row + 1, first_col:last_col + 1]
    origins = np.column_stack((surface.x0 + col.ravel() * cell, surface.z0 + row.ravel() * cell))
    corners = np.array([[0, 0], [1, 0], [1, 1], [0, 1]], dtype=float)
    fan = np.stack((corners, np.full_like(corners, 0.5), np.roll(corners, -1, axis=0)), axis=1)
    triangles = shapely.polygons(origins[:, None, None] + cell * fan)
    vertices = shapely.get_coordinates(shapely.intersection(triangles, footprint))
    if not len(vertices) or not shapely.box(
        surface.x0, surface.z0, surface.x0 + cell * surface.cols, surface.z0 + cell * surface.rows
    ).covers(footprint):
        raise FootingFitError("Outpost foundation lies outside the surveyed terrain")
    return float(np.min(surface.height_at(vertices[:, 0], vertices[:, 1])))


def fit_foundation_parts(surface, position, yaw, scale, parts, footprints, depths):
    """Select the smallest stock depth that buries each footing across its footprint."""
    fitted_parts, evidence = [], []
    house_x, house_y, house_z = position
    house_scale = np.asarray(scale)
    for part in parts:
        source = part["path"]
        match = _FOUNDATION_PATH.fullmatch(source)
        if not match:
            fitted_parts.append(part)
            continue

        family = match["family"]
        stock_source = source[:match.start("centimetres")] + "050" + source[match.end("centimetres"):]
        local_hull = footprints[stock_source]
        x, y, z = part["position"]
        part_scale = np.asarray(part.get("scale", [1, 1, 1]))
        local_ring = np.asarray(local_hull.exterior.coords) * part_scale[[0, 2]]
        house_ring = _world(x, z, part["yaw"], local_ring) * house_scale[[0, 2]]
        world_ring = _world(house_x, house_z, yaw, house_ring)
        ground = _ground_min(surface, shapely.Polygon(world_ring))

        footing_top = house_y + y * house_scale[1]
        vertical_scale = part_scale[1] * house_scale[1]
        permitted = depths.get(family, ())
        depth = min(
            (value for value in permitted
             if ground - (footing_top - value * vertical_scale) >= FOUNDATION_BURIAL - 1e-9),
            default=None,
        )
        if depth is None:
            raise FootingFitError(f"{part['name']} has no permitted {family} depth at ground elevation {ground:.3f} m")
        path = source[:match.start("centimetres")] + f"{round(depth * 100):03}" + source[match.end("centimetres"):]
        fitted_parts.append({**part, "path": path})
        evidence.append({
            "name": part["name"], "depthMetres": float(depth), "groundMin": ground,
            "buriedMetres": float(ground - (footing_top - depth * vertical_scale)),
        })
    return fitted_parts, evidence
