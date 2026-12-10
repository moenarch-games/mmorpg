"""Verify the contact of baked Outpost stone with the exported atlas relief."""

import re

import numpy as np
import shapely

from r077_parameters import MAX_HAMLET_FOOTING
from r077_surface import FLOOR_TAPER_WIDTH


_OUTPOST_FOOTING = re.compile(
    r"buildings/outpost\.kit/scenes/outpost\.kit\.(foundation(?:-half|-corner|-chimney)?)-(\d{3})/default\.gltf"
)


def footing_source(path):
    match = _OUTPOST_FOOTING.fullmatch(path)
    if match is None:
        return None
    return match[1], int(match[2]) / 100


def same_footing_family(actual, expected):
    a, b = footing_source(actual), footing_source(expected)
    return a is not None and b is not None and a[0] == b[0]


def _baked_ground_min(footprint, terrain):
    xz = terrain[:, :, [0, 2]]
    area = shapely.area(shapely.polygons(xz))
    terrain = terrain[area > 1e-10]
    cuts = shapely.intersection(shapely.polygons(terrain[:, :, [0, 2]]), footprint)
    if footprint.difference(shapely.union_all(cuts)).area > max(0.00002, footprint.area * 0.02):
        raise ValueError("A footing bottom extends outside its baked terrain")
    points, triangle_ids = shapely.get_coordinates(cuts, return_index=True)
    base = terrain[:, 0]
    normals = np.cross(terrain[:, 1] - base, terrain[:, 2] - base)
    offsets = points - base[triangle_ids][:, [0, 2]]
    height = base[triangle_ids, 1] - np.sum(offsets * normals[triangle_ids][:, [0, 2]], axis=1) / normals[triangle_ids, 1]
    return float(np.min(height))


def check_foundation_contact(label, geometry, terrain, *, top, nominal_depth, ground_min, floor_taper=None):
    vertices = geometry.reshape(-1, 3)
    bottom = vertices[:, 1].min()
    # Wall socles have a chamfer and an open underside. Use the complete
    # projected stock envelope so the visible lower edge is fully seated.
    footprint = shapely.MultiPoint(vertices[:, [0, 2]]).convex_hull
    if abs(vertices[:, 1].max() - top) > 0.002 or abs(top - bottom - nominal_depth) > 0.002 or not footprint.area:
        raise ValueError(f"{label} has an incorrect authored footing height or bottom")
    baked_min = _baked_ground_min(footprint, terrain.near(footprint))
    if baked_min - bottom < 0.02:
        raise ValueError(f"{label} footing bottom is exposed above its baked terrain")
    if abs(baked_min - ground_min) > 0.02 and (floor_taper is None or footprint.disjoint(floor_taper)):
        raise ValueError(f"{label} surveyed footing height disagrees with its baked terrain")
    return float(baked_min - bottom)


def check_house_foundations(scene, item, terrain):
    evidence = item["foundations"]
    sources = [(part, stock) for part in item["parts"] if (stock := footing_source(part["path"]))]
    if not sources or [part["name"] for part, _ in sources] != [entry["name"] for entry in evidence]:
        raise ValueError(f"{item['node']} foundation receipt differs from its baked stock")
    name = item["node"]
    floor = item.get("floor")
    taper = shapely.Polygon(floor["outline"]).buffer(FLOOR_TAPER_WIDTH) if floor else None
    for (part, (_, depth)), entry in zip(sources, evidence):
        if depth != entry["depthMetres"] or depth % 0.5 or not 0.5 <= depth <= MAX_HAMLET_FOOTING:
            raise ValueError(f"{name} has an invalid recorded stone depth")
        authored_scale = item["scale"][1] * part.get("scale", [1, 1, 1])[1]
        top = item["position"][1] + part["position"][1] * item["scale"][1]
        ground_min = entry["groundMin"]
        buried = ground_min - top + depth * authored_scale
        shallower = depth > 0.5 and buried - 0.5 * authored_scale >= 0.03000001
        if (not np.isfinite([ground_min, entry["buriedMetres"]]).all()
                or abs(buried - entry["buriedMetres"]) > 0.001 or buried < 0.02999 or shallower):
            raise ValueError(f"{name} has an invalid burial or a deeper footing than it needs")
        label = f"{name} / {part['name']}"
        geometry = np.concatenate(list(scene.triangle_parts(name, child=label)))
        check_foundation_contact(label, geometry, terrain, top=top, nominal_depth=depth * authored_scale,
                                 ground_min=ground_min, floor_taper=taper)
    return len(sources)
