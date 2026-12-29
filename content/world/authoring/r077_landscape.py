"""Offline woodland, extraction sites and haul tracks for the r077 review candidate."""

from __future__ import annotations

from heapq import heapify, heappop, heappush
import math

import numpy as np

from atlas_regions import NB8

OUTSIDE, WOODLAND, ROCK, COPPICE, WET_WOODLAND, WATER = range(6)


def _near(mask, metres, cell):
    """Select sample centres within metres of any marked sample."""
    rows, cols = mask.shape
    result = mask.copy()
    reach = min(math.floor(metres / cell), max(rows, cols) - 1)
    padded = np.pad(mask, reach)
    for dr in range(-reach, reach + 1):
        width = math.floor(math.sqrt((metres / cell) ** 2 - dr**2))
        for dc in range(-min(reach, width), min(reach, width) + 1):
            result |= padded[reach + dr:reach + dr + rows, reach + dc:reach + dc + cols]
    return result


def _access_routes(reachable, roots, height, slope, wet, cell):
    """Grow uphill-aware routes from the available connections, with dry diagonal corners."""
    rows, cols = roots.shape
    distances = np.full((rows, cols), np.inf)
    distances[roots] = 0
    previous = np.full((rows, cols, 2), -1, dtype=int)
    pending = [(0.0, int(r), int(c)) for r, c in np.argwhere(roots)]
    heapify(pending)
    while pending:
        distance, r, c = heappop(pending)
        if distance != distances[r, c]:
            continue
        for dr, dc in NB8:
            nr, nc = r + dr, c + dc
            if not (0 <= nr < rows and 0 <= nc < cols and reachable[nr, nc]):
                continue
            if dr and dc and not (reachable[nr, c] and reachable[r, nc]):
                continue
            run = cell * math.hypot(dr, dc)
            rise = abs(height[nr, nc] - height[r, c])
            if rise > 0.18 * run:
                continue
            cost = run * (1 + slope[nr, nc] / 18 + 1.5 * wet[nr, nc]) + 3 * rise
            alternative = distance + cost
            if alternative < distances[nr, nc]:
                distances[nr, nc] = alternative
                previous[nr, nc] = r, c
                heappush(pending, (alternative, nr, nc))
    return distances, previous


def _back_rise(height, previous):
    """Measure the rise behind each approach over two haul steps, in metres."""
    r, c = np.indices(height.shape)
    source_r, source_c = previous[:, :, 0], previous[:, :, 1]
    back_r = 3 * r - 2 * source_r
    back_c = 3 * c - 2 * source_c
    in_bounds = ((source_r >= 0) & (back_r >= 0) & (back_r < height.shape[0])
                 & (back_c >= 0) & (back_c < height.shape[1]))
    result = np.zeros(height.shape)
    result[in_bounds] = height[back_r[in_bounds], back_c[in_bounds]] - height[in_bounds]
    return result


def _quarry_score(height, slope, access, previous, variation):
    rise = _back_rise(height, previous)
    score = 2.4 * np.minimum(rise, 12) + 1.15 * slope - access / 105 + variation
    return np.where((rise >= 2.4) & (slope >= 7) & (slope <= 21), score, -np.inf)


def _best(mask, score):
    eligible = mask & np.isfinite(score)
    if eligible.any():
        return np.unravel_index(np.argmax(np.where(eligible, score, -np.inf)), score.shape)
    return None


def _track(site, roots, previous, lane_cells):
    """Add the unbuilt branch of a site approach and stop at an exact track junction."""
    path = [site]
    r, c = site
    while not roots[r, c] and not lane_cells[r, c]:
        r, c = map(int, previous[r, c])
        path.append((r, c))
    for cell in path:
        lane_cells[cell] = True
    return path


def generate(grid, seed: int):
    """Place dry, connected quarry and charcoal workings without changing the source terrain.

    ``connection`` optionally marks dry boundary samples toward Greyhaven where the atlas
    roads do not reach the candidate. A site yaw faces down its track, clockwise from +Z.
    """
    mask, water, road = (grid[key] for key in ("mask", "water", "road"))
    height, slope, rain, flow = (grid[key] for key in ("height", "slope", "rain", "flow"))
    x, z, cell = (grid[key] for key in ("x", "z", "cell"))
    rng = np.random.default_rng(seed)
    dry = mask & ~water
    reachable = dry & (slope <= 22)
    road_margin = _near(road, 16, cell)
    rain_level = float(np.median(rain[mask])) if mask.any() else 0
    wet = dry & (slope <= 10) & _near(water | (flow >= 0.65), 25 + 8 * rain_level, cell)
    roots = road & reachable
    kind = "atlas-road"
    named_boundaries = grid.get("gateways", {})
    if not roots.any():
        boundary = grid.get("connection", np.zeros(mask.shape, dtype=bool)).copy()
        for border in named_boundaries.values():
            boundary |= border
        roots = reachable & boundary
        kind = "greyhaven-boundary"
    distance, previous = _access_routes(reachable, roots, height, slope, wet, cell)

    # Keep the whole working around each marker inside the region, away from water and roads.
    quarry_radius, charcoal_radius = 30, 18
    quarry_ground = dry & ~_near(~mask, 80, cell) & ~_near(~dry | road | wet | (slope > 29), quarry_radius + cell, cell)
    charcoal_ground = dry & ~_near(~mask, 60, cell) & ~_near(~dry | road | wet | (slope > 11), charcoal_radius + cell, cell)
    variation = rng.uniform(0, 3, mask.shape)
    quarry_score = _quarry_score(height, slope, distance, previous, variation)
    quarry = _best(quarry_ground, quarry_score)
    charcoal_score = 18 - 2 * slope - distance / 105 + variation
    primary = quarry if quarry is not None else _best(charcoal_ground, charcoal_score)
    cover = np.full(mask.shape, OUTSIDE, dtype=np.uint8)
    cover[dry] = WOODLAND
    cover[wet] = WET_WOODLAND
    cover[mask & water] = WATER
    if primary is None:
        return {"cover": cover, "lanes": [], "sites": [], "connections": []}

    # Use one dry gateway so the working branches form a connected network.
    r, c = primary
    while not roots[r, c]:
        r, c = previous[r, c]
    gateway = np.zeros(mask.shape, dtype=bool)
    gateway[r, c] = True
    distance, previous = _access_routes(reachable, gateway, height, slope, wet, cell)
    yy, xx = np.meshgrid(z, x, indexing="ij")
    gateway_targets = [(r, c)]
    gateway_names = [name for name, border in sorted(named_boundaries.items()) if border[r, c]]
    if kind == "greyhaven-boundary":
        for name, border in sorted(named_boundaries.items()):
            if name in gateway_names:
                continue
            target = _best(border & (np.hypot(xx - x[c], yy - z[r]) >= 120), -distance)
            if target is not None:
                gateway_targets.append(target)
    selected = []
    if quarry is not None:
        qr, qc = quarry
        selected.append(("quarry", quarry, quarry_radius))
        separation = np.hypot(xx - x[qc], yy - z[qr])
        quarry_ground &= separation >= 380
        quarry_score = (_quarry_score(height, slope, distance, previous, variation)
                        + np.minimum(separation, 1050) / 46 + np.minimum(abs(yy - z[qr]), 880) / 55)
        second = _best(quarry_ground, quarry_score)
        if second is not None:
            selected.append(("quarry", second, quarry_radius))

    # Supply is the dry wooded slope around a gently graded kiln clearing.
    supply = dry & ~wet & ~road_margin & (slope >= 4) & (slope <= 24)
    charcoal_score = 20 * _near(supply, 65, cell) - 2 * slope - distance / 120 + variation
    charcoal_ground &= _near(supply, 80, cell) & (distance > 0)
    for _, (qr, qc), _ in selected:
        charcoal_ground &= np.hypot(xx - x[qc], yy - z[qr]) >= 155
    for _ in range(2):
        charcoal = _best(charcoal_ground, charcoal_score)
        if charcoal is None:
            break
        kr, kc = charcoal
        selected.append(("charcoal", charcoal, charcoal_radius))
        separation = np.hypot(xx - x[kc], yy - z[kr])
        charcoal_ground &= separation >= 240
        charcoal_score += np.minimum(separation, 1100) / 53 + np.minimum(abs(yy - z[kr]), 900) / 68

    def point(row, col):
        return [float(x[col]), float(z[row])]

    sites, lanes = [], []
    lane_cells = np.zeros(mask.shape, dtype=bool)
    for target in gateway_targets[1:]:
        lanes.append([point(*vertex) for vertex in _track(target, gateway, previous, lane_cells)])
    site_counts = {"quarry": 0, "charcoal": 0}
    for site_kind, (sr, sc), radius in selected:
        path = _track((sr, sc), gateway, previous, lane_cells)
        if len(path) > 1:
            lanes.append([point(*vertex) for vertex in path])
        next_r, next_c = previous[sr, sc]
        yaw = math.atan2(next_c - sc, next_r - sr)
        sx, sz = point(sr, sc)
        site_counts[site_kind] += 1
        sites.append({"id": f"{site_kind}-{site_counts[site_kind]:02}", "kind": site_kind,
                      "x": sx, "z": sz, "yaw": yaw, "radius": radius,
                      "grade": float(height[sr, sc])})

    for site in sites:
        sx, sz, yaw = site["x"], site["z"], site["yaw"]
        dx, dz = xx - sx, yy - sz
        along = dx * math.sin(yaw) + dz * math.cos(yaw)
        across = dx * math.cos(yaw) - dz * math.sin(yaw)
        if site["kind"] == "quarry":
            # Keep bulk of the exposed rock behind the mouth of the working.
            exposed = ((along + 13) / 55) ** 2 + (across / 41) ** 2 <= 1
            cover[exposed & (cover == WOODLAND) & ~road_margin] = ROCK
        else:
            # A halo of coppice serves the kiln while leaving a clear working floor and haul edge.
            shaped = np.hypot(along / 1.25, across) + 10 * np.sin((along + across) / 26)
            managed = (shaped <= 96) & (np.hypot(dx, dz) > site["radius"] + 4)
            cover[managed & (cover == WOODLAND) & supply & ~_near(lane_cells, 12, cell)] = COPPICE
    connections = []
    for gr, gc in gateway_targets if sites else []:
        gx, gz = point(gr, gc)
        entry = {"kind": kind, "x": gx, "z": gz}
        if kind == "greyhaven-boundary":
            neighbours = [name for name, border in sorted(named_boundaries.items()) if border[gr, gc]]
            if neighbours:
                entry["neighbour"] = neighbours[0]
        connections.append(entry)
    return {"cover": cover, "lanes": lanes, "sites": sites, "connections": connections}


def cut_site_pads(grid, sites):
    # Each candidate working floor blends back to measured relief before the edge of its site.
    x, z = np.meshgrid(grid["x"], grid["z"])
    original = np.asarray(grid["height"], dtype=float)
    height = original.copy()
    for site in sites:
        radius = site["radius"]
        dx, dz = x - site["x"], z - site["z"]
        distance = np.hypot(dx, dz) / radius
        yaw = site["yaw"]
        u = (dx * np.cos(yaw) - dz * np.sin(yaw)) / radius
        v = (dx * np.sin(yaw) + dz * np.cos(yaw)) / radius
        quarry = site["kind"] == "quarry"
        feather = np.clip((1.05 - distance) / 0.5, 0, 1)
        if quarry:
            # Keep the downhill approach tangent to the existing track as it leaves the pad.
            feather *= 1 - np.clip((v - 0.15) / 0.6, 0, 1)
            # Outbound side opens at grade. Two retained benches rise into the back wall.
            offset = np.clip((-v - 0.48) * 6.0, 0, 1) * 3.2
            offset += np.clip((-v - 0.69) * 9.0, 0, 1) * 3.6
            offset += np.clip((np.abs(u) - 0.56) * 5, 0, 1) * 2
        else:
            offset = 0
        target = site["grade"] + offset
        affected = grid["mask"] & ~grid["water"] & (feather > 0)
        weight = feather[affected] ** 2 * (3 - 2 * feather[affected])
        floor = target if np.isscalar(target) else target[affected]
        height[affected] = height[affected] * (1 - weight) + floor * weight
    return {**grid, "height": height}
