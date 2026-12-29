"""Fit two cut-only extraction levels to R077's surveyed quarry slopes."""

import numpy as np
import shapely

from atlas import slope_degrees, smoothstep
from r077_landscape import ROCK
from r077_parameters import MAX_QUARRY_CUT_DEPTH


def _cuts(x, z, height, eligible, forbidden, site, depth):
    """Evaluate the same continuous section at both centres and mesh corners."""
    dx, dz = x - site["x"], z - site["z"]
    sine, cosine = np.sin(site["yaw"]), np.cos(site["yaw"])
    radius = site["radius"]
    across = (dx * cosine - dz * sine) / radius
    uphill = -(dx * sine + dz * cosine) / radius
    # Bend the working face towards the mouth at the sides. Restore the natural
    # rim and keep the mouth flush with the existing haul approach.
    station = uphill + 0.19 * across ** 2
    taper = ((1 - smoothstep(0.44, 0.85, np.abs(across)))
             * smoothstep(0.31, 0.59, uphill)
             * (1 - smoothstep(1.34, 1.66, uphill)))
    lower = site["grade"] - 0.35 * depth
    ledge = (0.62 * depth + 0.28) * smoothstep(0.77, 0.99, station)
    desired = lower + ledge
    valid = eligible & (taper > 0) & (height > desired)
    valid[valid] = ~shapely.intersects_xy(forbidden, x[valid], z[valid])
    return np.where(valid, np.clip(height - desired, 0, depth) * taper, 0)


def carve_quarries(grid, cover, sites, region, banks, contacts, depth):
    """Cut the nested terrain and report the removed volume under its planar fans."""
    if type(depth) not in (int, float) or not 0 <= depth <= MAX_QUARRY_CUT_DEPTH:
        raise ValueError(f"Quarry cut depth must be between 0 and {MAX_QUARRY_CUT_DEPTH:g} m")
    if not depth:
        return grid, []
    cell = grid["cell"]
    # A vertex can affect a whole incident fan. Lock a full cell diagonal away
    # from protected surfaces, including the atlas water and boundary halos.
    fan_reach = cell * np.sqrt(2)
    forbidden = shapely.union_all([
        region.boundary.buffer(5 + fan_reach), banks.buffer(10 + fan_reach),
        contacts.buffer(fan_reach),
    ])
    shapely.prepare(forbidden)
    height, corners = grid["height"], grid["height_corners"]
    x, z = np.meshgrid(grid["x"], grid["z"])
    cx, cz = np.meshgrid(grid["x"][0] - cell / 2 + np.arange(corners.shape[1]) * cell,
                         grid["z"][0] - cell / 2 + np.arange(corners.shape[0]) * cell)
    eligible = grid["mask"] & ~grid["water"] & ~grid["road"] & (cover == ROCK)
    pad = np.pad(eligible, 1, constant_values=False)
    corner_mask = pad[:-1, :-1] & pad[:-1, 1:] & pad[1:, :-1] & pad[1:, 1:]
    centre_cut, corner_cut = np.zeros_like(height), np.zeros_like(corners)
    evidence = []
    for site in sites:
        if site["kind"] != "quarry":
            continue
        floor = _cuts(x, z, height, eligible, forbidden, site, depth)
        edge = _cuts(cx, cz, corners, corner_mask, forbidden, site, depth)
        maximum = float(max(floor.max(initial=0), edge.max(initial=0)))
        if not maximum:
            continue
        if np.any((centre_cut > 0) & (floor > 0)) or np.any((corner_cut > 0) & (edge > 0)):
            raise ValueError("Quarry cut envelopes overlap")
        centre_cut += floor
        corner_cut += edge
        perimeter = edge[:-1, :-1] + edge[1:, :-1] + edge[:-1, 1:] + edge[1:, 1:]
        # Each of the four triangles integrates its own three vertex offsets.
        volume = np.sum(floor / 3 + perimeter / 6) * cell ** 2
        evidence.append({"id": site["id"], "maximumCutMetres": round(maximum, 3),
                         "excavationM3": round(float(volume), 1)})
    if not evidence:
        return grid, []
    surface = height - centre_cut
    rim = np.maximum.reduce((corner_cut[:-1, :-1], corner_cut[1:, :-1], corner_cut[:-1, 1:], corner_cut[1:, 1:]))
    exposure = smoothstep(0.08, 0.9, np.maximum(centre_cut, rim))
    return {**grid, "height": surface, "height_corners": corners - corner_cut,
            "slope": slope_degrees(surface, cell), "quarry_exposure": exposure,
            "cut_quarries": frozenset(entry["id"] for entry in evidence),
            "before_quarry": (height, corners)}, evidence
