"""Fit published oaks and beeches to existing stems beside walking routes."""

from collections import defaultdict, deque
import hashlib

import numpy as np
import shapely


GROWN_VARIANTS = ("oak", "oak-2", "oak-3", "beech", "beech-2", "beech-3")
ROUTE_REACH = 22
ROUTE_CLEARANCE = 3.85  # 3.2 m track margin plus half the maximum sample interval.
SECTOR_SIZE = 32
STEM_SPACING = 7
HABITATS = ("Dry or exposed woodland", "Moist sheltered woodland")


def plan_broadleaves(surface, grid, rows, lane_samples, specimens, budget, crown_fit):
    """Pick a budgeted prefix of safe replacements on the retained canopy."""
    if not budget or not len(rows) or not len(lane_samples):
        return {}
    rows = np.asarray(rows)
    lanes = np.unique(lane_samples, axis=0)
    points = shapely.points(rows[:, [0, 2]])
    (nearby, samples), distances = shapely.STRtree(shapely.points(lanes)).query_nearest(
        points, max_distance=ROUTE_REACH, return_distance=True,
    )
    if not len(nearby):
        return {}
    # Equal-distance samples must select the same sector regardless of tree traversal order.
    order = np.lexsort((samples, nearby))
    nearby, first = np.unique(nearby[order], return_index=True)
    nearest = order[first]
    lanes = lanes[samples[nearest]]
    distances = distances[nearest]
    rows = rows[nearby]
    x, z = rows[:, 0], rows[:, 2]

    variant_radii = np.array([specimens[variant]["crownRadius"] for variant in GROWN_VARIANTS])
    radii = rows[:, 4, None] * variant_radii
    fits = distances[:, None] >= radii + ROUTE_CLEARANCE
    stem, variant = np.nonzero(fits)
    if not len(stem):
        return {}
    fits[stem, variant] = crown_fit(rows[stem], radii[stem, variant])

    r, c, _, _ = surface.cell_position(x, z)
    rain = np.asarray(grid.get("rain", np.ones_like(surface.height)))
    woodland = grid["mask"] & (surface.cover == 1) & ~grid["water"] & ~grid["road"]
    damp = np.percentile(rain[woodland], 55) if woodland.any() else np.median(rain[r, c])
    sheltered = (rain[r, c] >= damp) & (grid["slope"][r, c] < 16)
    sectors = np.floor(lanes / SECTOR_SIZE).astype(int)
    queues = defaultdict(deque)
    for i in np.lexsort((z, x, np.abs(distances - 14))):
        if fits[i].any():
            queues[tuple(sectors[i])].append(i)

    choices = {}
    selected = np.empty((min(budget, len(rows)), 2))
    queues = [queue for _, queue in sorted(queues.items())]
    while queues:
        for queue in queues:
            while queue:
                i = queue.popleft()
                position = (x[i], z[i])
                if np.any(np.sum((selected[:len(choices)] - position) ** 2, axis=1) < STEM_SPACING ** 2):
                    continue
                digest = hashlib.sha256(f"{x[i]:.6f},{z[i]:.6f}".encode()).digest()
                individual = (np.arange(3) + digest[0]) % 3
                habitat = int(sheltered[i])
                preferred = individual + 3 * habitat
                alternate = individual + 3 * (1 - habitat)
                variant = next(j for j in np.concatenate((preferred, alternate)) if fits[i, j])
                selected[len(choices)] = position
                choices[position] = {"variant": GROWN_VARIANTS[variant],
                                     "routeDistance": float(distances[i]), "habitat": HABITATS[habitat]}
                if len(choices) == budget:
                    return choices
                break
        queues = [queue for queue in queues if queue]
    return choices
