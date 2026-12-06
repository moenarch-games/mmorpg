"""The channel stage of a terrain candidate (#1598): water that lies in its ground.

terrain_candidate.py runs it after erosion when the candidate's spec has a `channel` section.
Erosion keeps every water sample exact (generation-protection.json); this stage is the one
authored exception. It reshapes the ground under and beside the zone's own water volumes (the
fixture's `hydrology.waters`, the volumes the rules swim in) and nowhere else:

- a channel gets a carved bed, shallow at the water's edge and deepest on its centre line, with
  pools and riffles along it, and banks that stand above the surface past the edge;
- a lake gets a shelf at the shore, a slope and a deep basin, never shallower than it was;
- samples under a kept rule (structures, collision geometry, crossings, fords, roads, pads, the
  window's edge, adopted refinements) keep their height, and the change ramps out round them.

It only lowers ground inside the water and only raises ground beside it, so it never fills one
water's bed with another's bank. It also bakes Water v2's per-vertex inputs from the channel:
red, the current's share of the fastest current; green, the foam allowance (riffles, rapids, the
shallow edge). Deterministic: numpy on the fixture's grid, no randomness but name hashes.
"""

from __future__ import annotations

import hashlib
import math

import numpy as np


def _phase(name: str) -> float:
    return int.from_bytes(hashlib.sha256(name.encode()).digest()[:4], "little") / 2**32 * math.tau


def polyline_field(points: list, xs: np.ndarray, zs: np.ndarray) -> tuple[np.ndarray, np.ndarray, float]:
    """Distance from each `(xs, zs)` to the polyline and the distance along it of the nearest
    point, both in the points' units, and the polyline's length."""
    best = np.full(xs.shape, np.inf)
    along = np.zeros(xs.shape)
    total = 0.0
    for (ax, az), (bx, bz) in zip(points, points[1:]):
        dx, dz = bx - ax, bz - az
        length2 = float(dx * dx + dz * dz)
        if length2 == 0:
            continue
        u = np.clip(((xs - ax) * dx + (zs - az) * dz) / length2, 0.0, 1.0)
        d = np.hypot(xs - (ax + u * dx), zs - (az + u * dz))
        closer = d < best
        best = np.where(closer, d, best)
        along = np.where(closer, total + u * math.sqrt(length2), along)
        total += math.sqrt(length2)
    return best, along, total


def chebyshev_distance(mask: np.ndarray, limit: int) -> np.ndarray:
    """Samples from each sample to the nearest set one in `mask` (Chebyshev), capped at `limit`."""
    distance = np.full(mask.shape, limit, dtype=np.int32)
    grown = mask.copy()
    distance[grown] = 0
    for step in range(1, limit):
        g = grown.copy()
        g[1:, :] |= grown[:-1, :]
        g[:-1, :] |= grown[1:, :]
        g[:, 1:] |= grown[:, :-1]
        g[:, :-1] |= grown[:, 1:]
        g[1:, 1:] |= grown[:-1, :-1]
        g[:-1, :-1] |= grown[1:, 1:]
        g[1:, :-1] |= grown[:-1, 1:]
        g[:-1, 1:] |= grown[1:, :-1]
        distance[g & ~grown] = step
        grown = g
    return distance


def edge_points(water: dict, offsets_cm: list[float], spacing: float = 100.0) -> tuple[np.ndarray, np.ndarray]:
    """Points just past a water's edge: along both sides of a channel, or round a lake."""
    xs, zs = [], []
    if "channel" in water:
        ch = water["channel"]
        half = ch["halfWidth"] if "halfWidth" in ch else ch["half_width"]
        for (ax, az), (bx, bz) in zip(ch["points"], ch["points"][1:]):
            dx, dz = bx - ax, bz - az
            length = math.hypot(dx, dz)
            if length == 0:
                continue
            nx, nz = -dz / length, dx / length
            t = np.arange(0, length, spacing) / length
            for side in (-1, 1):
                for past in offsets_cm:
                    xs.append(ax + dx * t + side * nx * (half + past))
                    zs.append(az + dz * t + side * nz * (half + past))
    else:
        (cx, cz), (rx, rz) = water["centre"], water["radii"]
        angles = np.linspace(0, math.tau, int(math.tau * max(rx, rz) / spacing), endpoint=False)
        for past in offsets_cm:
            xs.append(cx + np.cos(angles) * (rx + past))
            zs.append(cz + np.sin(angles) * (rz + past))
    return np.concatenate(xs), np.concatenate(zs)


def repair_edges(doc: dict, out: np.ndarray, heights: np.ndarray, spec: dict, wet: np.ndarray,
                 weight: np.ndarray, skip: set, ceiling: np.ndarray) -> int:
    """Raises the lattice samples outside the water until the ground just past each water's edge
    stands above its surface: on the 4 m lattice the ground between a deepened bed sample and a
    bank sample is a straight line, which can still dip below the surface past the edge. Works
    in place on `out`; returns how many edge points stay below the surface."""
    w = doc["window"]
    step, origin = w["step"], w["origin"]
    bank_cfg = spec["bank"]
    limit = np.minimum(heights + bank_cfg["maxRaiseM"] * 100, ceiling)
    margin = bank_cfg["edgeFreeboardM"] * 100
    low = 0
    for water in doc["hydrology"]["waters"]:
        if water["name"] in skip or water["name"] in spec.get("noBankRaise", []) \
                or ("channel" not in water and water["name"] not in spec.get("lakes", {})):
            continue
        px, pz = edge_points(water, [25.0, 100.0])
        fx, fz = (px - origin[0]) / step, (pz - origin[1]) / step
        ok = (fx >= 0) & (fz >= 0) & (fx < w["columns"] - 1) & (fz < w["rows"] - 1)
        fx, fz = fx[ok], fz[ok]
        c0, r0 = fx.astype(int), fz.astype(int)
        u, v = fx - c0, fz - r0
        corners = [(r0, c0, (1 - u) * (1 - v)), (r0, c0 + 1, u * (1 - v)),
                   (r0 + 1, c0, (1 - u) * v), (r0 + 1, c0 + 1, u * v)]
        target = water["surface"] + margin
        for _ in range(6):
            g = sum(out[r, c] * k for r, c, k in corners)
            deficit = target - g
            need = deficit > 0
            free = [(r, c, ~wet[r, c] & (weight[r, c] > 0), k) for r, c, k in corners]
            share = sum(k * movable for _, _, movable, k in free)
            usable = need & (share > 0.05)
            if not usable.any():
                break
            rise = np.zeros(out.shape)
            for r, c, movable, _ in free:
                pick = usable & movable
                np.maximum.at(rise, (r[pick], c[pick]), deficit[pick] / share[pick])
            np.minimum(out + rise, np.maximum(limit, out), out=out)
        g = sum(out[r, c] * k for r, c, k in corners)
        low += int(np.count_nonzero(g < water["surface"]))
    return low


def with_water_overrides(doc: dict, spec: dict) -> dict:
    """`doc` with the spec's `waters` overrides (#1598, candidate 3): a water's `surfaceCm` (the
    brook's level, which a candidate build takes from the candidate's `world.json` too) and
    `bedReachAboveM` (how far above its surface ground may still be carved as its bed: the
    accepted ground beside a lowered brook stands above its new level)."""
    overrides = spec.get("waters", {})
    if not overrides:
        return doc
    unknown = set(overrides) - {water["name"] for water in doc["hydrology"]["waters"]}
    if unknown:
        raise ValueError(f"channel.waters names unknown waters: {sorted(unknown)}")
    waters = []
    for water in doc["hydrology"]["waters"]:
        change = overrides.get(water["name"], {})
        if "surfaceCm" in change:
            water = water | {"surface": change["surfaceCm"]}
        if "bedReachAboveM" in change:
            water = water | {"bedReachAboveM": change["bedReachAboveM"]}
        waters.append(water)
    return doc | {"hydrology": doc["hydrology"] | {"waters": waters}}


def carve(doc: dict, heights: np.ndarray, spec: dict,
          kept_extra: np.ndarray | None = None) -> tuple[np.ndarray, dict, np.ndarray, np.ndarray]:
    """The channel stage over `heights` (cm, the window's grid after erosion): the new heights,
    a report, Water v2's per-sample (current, foam) inputs as uint8 `[rows, columns, 2]` and the
    mask of the samples it moved."""
    w = doc["window"]
    rows, columns, step = w["rows"], w["columns"], w["step"]
    doc = with_water_overrides(doc, spec)
    xs = w["origin"][0] + np.arange(columns)[None, :] * step + np.zeros((rows, 1))
    zs = w["origin"][1] + np.arange(rows)[:, None] * step + np.zeros((1, columns))
    rules = np.asarray(doc["layers"]["rules"], dtype=np.int64).reshape(rows, columns)
    bit = {rule["name"]: rule["bit"] for rule in doc["rules"]}
    kept = np.zeros((rows, columns), dtype=bool)
    for name in spec["keep"]:
        kept |= (rules >> bit[name]) & 1 == 1
    kept[0, :] = kept[-1, :] = kept[:, 0] = kept[:, -1] = True
    if kept_extra is not None:
        kept |= kept_extra
    # Structures and collision geometry by their own footprints and a margin, not by the
    # coarser `structure`/`mesh` locks (their boxes grown by 4 m cover the whole brook): what
    # stands on the ground keeps it. Under the water itself nothing stands on the ground, so the
    # bed may deepen there, under a bridge's deck too.
    def corners(x0, z0, x1, z1):
        """The samples whose cells reach into the box: all the ground under it depends on."""
        return (xs > x0 - step) & (xs < x1 + step) & (zs > z0 - step) & (zs < z1 + step)

    for box_ in spec.get("keepBoxes", []):
        if box_.get("exact"):
            # Only the samples inside the box: a floor kept flat, not a footprint's cells.
            (x0, z0), (x1, z1) = box_["min"], box_["max"]
            kept |= (xs >= x0) & (xs <= x1) & (zs >= z0) & (zs <= z1)
        else:
            kept |= corners(*box_["min"], *box_["max"])
    # What stands on the ground: never raised under. A structure standing in the water (a post,
    # a weir) is never lowered under either; one beside it shares a 4 m cell with the water, and
    # the bed may deepen on that cell's waterside samples (`structuresGroundChanged` reports by
    # how much the ground under each footprint moves). A rock mass's box is not its base: the
    # water through it may deepen too. Spans (bridge decks) stand over the water.
    no_raise = np.zeros((rows, columns), dtype=bool)
    no_lower = np.zeros((rows, columns), dtype=bool)
    footprints = []
    margin = spec["footprintMarginM"] * 100
    spans = set(spec.get("spans", []))
    # `regrade` (#1598, owner 2026-12-05: the whole heart may be reshaped): structures stay as
    # objects and the ground under them is re-graded within what they stand on instead of being
    # kept. Every sample of a footprint's cells stays at or above the structure's lowest point
    # (so it never floats) and at most `regradeRaiseCm` above the ground it had (so it is not
    # buried); the ground under the footprint, a blend of those samples, keeps both.
    regrade = spec.get("structures") == "regrade"
    standing_floor = np.full((rows, columns), -np.inf)
    ceiling = np.full((rows, columns), np.inf)
    for site in doc["sites"]:
        if site["kind"] not in spec["keepFootprints"] or "footprint" not in site or site["id"] in spans:
            continue
        (x0, z0), (x1, z1) = site["footprint"]
        # A structure set on a kept floor's edge (the shrine's walls on its plaza) takes no margin:
        # the ground beyond the floor may fill without burying it.
        grow = 0 if site["id"] in spec.get("noMargin", []) else margin
        cells = corners(x0 - grow, z0 - grow, x1 + grow, z1 + grow)
        large = (x1 - x0) * (z1 - z0) > spec["largeFootprintM2"] * 10_000
        if regrade and "heights" in site:
            if not large:
                # A structure standing out over the water (the lakeshore dock, on piles) already
                # spans deeper ground: the floor beneath it may deepen with the lake's bowl.
                if site["id"] not in spec.get("overWater", []):
                    standing_floor[cells] = np.maximum(standing_floor[cells], site["heights"][0])
                # A low prop (a boulder, a stone) has no door to keep clear: it may sink deeper.
                low = site["heights"][1] - site["at"][2] <= spec["lowPropM"] * 100 \
                    and site["id"] not in spec.get("walkedOn", [])
                rise = spec["regradeRaiseLowCm"] if low else spec["regradeRaiseCm"]
                ceiling[cells] = np.minimum(ceiling[cells], heights[cells] + rise)
            footprints.append((site, cells))
            continue
        no_raise |= cells
        if not large:
            footprints.append((site, cells))

    depth_cfg, bank_cfg, riffle_cfg = spec["depth"], spec["bank"], spec["riffle"]
    skip = set(spec.get("skip", []))
    lower = np.full((rows, columns), np.inf)  # the deepest target bed per sample (cm)
    raise_to = np.full((rows, columns), -np.inf)  # the lowest bank a sample must reach (cm)
    fill_to = np.full((rows, columns), -np.inf)  # a filled lake's bowl, where it is shallower (cm)
    unramped = np.zeros((rows, columns), dtype=bool)  # a lake bowl that does not ramp from kept ground
    wet = np.zeros((rows, columns), dtype=bool)  # inside some water's footprint
    under = np.zeros((rows, columns), dtype=bool)  # under some water (its own footprint)
    courses, ellipses = [], []  # the shaped waters' footprints
    current = np.zeros((rows, columns))
    foam = np.zeros((rows, columns))
    fastest = max((wa["channel"]["current"] for wa in doc["hydrology"]["waters"] if "channel" in wa), default=1)
    report = {"waters": [], "skipped": []}

    for water in doc["hydrology"]["waters"]:
        name, surface = water["name"], water["surface"]
        if name in skip:
            report["skipped"].append(name)
            continue
        if "channel" in water:
            ch = water["channel"]
            half = ch["half_width"] if "half_width" in ch else ch["halfWidth"]
            pts = ch["points"]
            reach_cm = half + bank_cfg["reachM"] * 100
            px = [p[0] for p in pts]
            pz = [p[1] for p in pts]
            box = (xs >= min(px) - reach_cm) & (xs <= max(px) + reach_cm) & \
                  (zs >= min(pz) - reach_cm) & (zs <= max(pz) + reach_cm)
            if not box.any():
                continue
            d, along, length = polyline_field(pts, xs[box], zs[box])
            # The bed's width on the 4 m lattice: never narrower than most of a sample either
            # side, so a narrow brook still has a sample in its channel.
            bed_half = max(half, depth_cfg["coreSteps"] * step)
            deep = float(np.clip(depth_cfg["perHalfWidthM"] * half / 100, depth_cfg["minM"], depth_cfg["maxM"])) * 100
            # The lattice's limit: the ground between a bed sample and a bank sample one step out
            # is a straight line, which must cross the surface near the water's edge, or the
            # drawn water's edge hangs over the ground beside it. A channel narrower than a step
            # can only be this deep without that.
            ratio = half / step
            lattice_cap = (bank_cfg["freeboardM"] * 100 + 10) * ratio / (1 - ratio) if ratio < 1 else np.inf
            deep = min(deep, lattice_cap)
            edge = min(depth_cfg["edgeM"] * 100, 0.5 * deep)
            wavelength = riffle_cfg["spacingWidths"] * 2 * half
            phase = _phase(name)
            riffle = 0.5 + 0.5 * np.cos(math.tau * along / wavelength + phase)  # 1 on a riffle
            shoal = 1 - riffle_cfg["amplitude"] * riffle
            t = d / bed_half
            inside = t <= 1
            bed = surface - (edge + (deep * shoal - edge) * (1 - t ** 2))
            # Only ground near the water's level is bed: a sample high above it is the wall of a
            # ravine the channel runs in, and cutting it down would widen the ravine.
            reach_above = water.get("bedReachAboveM", spec["bedReachAboveM"])
            bed_ground = inside & (heights[box] <= surface + reach_above * 100)
            target = np.full(d.shape, np.inf)
            target[bed_ground] = bed[bed_ground]
            # Past the bed the bank stands above the surface at once and rises to the freeboard.
            past = d - half
            bank = surface + np.clip(past * bank_cfg["rise"], 5, bank_cfg["freeboardM"] * 100)
            outside = (d > bed_half) & (d <= reach_cm)
            need = np.full(d.shape, -np.inf)
            if name not in spec.get("noBankRaise", []):
                need[outside] = bank[outside]
            sub_lower = lower[box]
            lower[box] = np.minimum(sub_lower, target)
            sub_raise = raise_to[box]
            raise_to[box] = np.maximum(sub_raise, need)
            in_water = d <= half
            sub_wet = wet[box]
            wet[box] = sub_wet | inside | in_water
            under[box] = under[box] | in_water
            # Water v2: the current is fastest on the centre line and over riffles; foam where
            # the water is shallow and fast, and at the channel's ends, where it falls into the
            # next reach or a lake.
            speed = ch["current"] / fastest * (0.55 + 0.45 * np.clip(1 - (d / half) ** 2, 0, 1)) * (1 + 0.3 * riffle)
            ends = np.minimum(along, length - along)
            rapids = np.clip(1 - ends / (bank_cfg["reachM"] * 100 * 2), 0, 1) * (ch["current"] / fastest)
            froth = np.clip(0.55 * riffle * riffle_cfg["amplitude"] * 2 + 0.6 * rapids
                            + 0.35 * np.clip((d / half - 0.75) / 0.25, 0, 1), 0, 1)
            sub_c, sub_f = current[box], foam[box]
            current[box] = np.where(in_water, np.maximum(sub_c, np.clip(speed, 0, 1)), sub_c)
            foam[box] = np.where(in_water, np.maximum(sub_f, froth), sub_f)
            courses.append((pts, half))
            report["waters"].append({"name": name, "kind": "channel", "surfaceCm": surface,
                                     "halfWidthCm": half, "bedHalfWidthCm": bed_half,
                                     "deepCm": round(deep), "edgeCm": round(edge),
                                     "latticeCapCm": None if np.isinf(lattice_cap) else round(lattice_cap),
                                     "riffleWavelengthM": round(wavelength / 100, 1),
                                     "lengthM": round(length / 100)})
        else:
            lake_cfg = spec.get("lakes", {}).get(name, spec.get("lakeDefault"))
            if lake_cfg is None:
                report["skipped"].append(name)
                continue
            (cx, cz), (rx, rz) = water["centre"], water["radii"]
            reach_cm = bank_cfg["reachM"] * 100
            box = (np.abs(xs - cx) <= rx + reach_cm) & (np.abs(zs - cz) <= rz + reach_cm)
            if not box.any():
                continue
            dx, dz = xs[box] - cx, zs[box] - cz
            n = np.hypot(dx / rx, dz / rz)
            # The ray's radius through each sample, and the metres in from the edge along it.
            ray = np.where(n > 0, np.hypot(dx, dz) / np.maximum(n, 1e-9), min(rx, rz))
            inward = (1 - n) * ray
            shelf = lake_cfg["shelfM"] * 100
            deep = lake_cfg["depthM"] * 100
            depth = np.where(inward <= shelf,
                             lake_cfg["edgeM"] * 100 + (lake_cfg["shelfDepthM"] - lake_cfg["edgeM"]) * 100
                             * np.clip(inward / shelf, 0, 1),
                             lake_cfg["shelfDepthM"] * 100 + (inward - shelf) * lake_cfg["slope"])
            depth = np.minimum(depth, deep)
            inside = n < 1
            bed_ground = inside & (heights[box] <= surface + spec["bedReachAboveM"] * 100)
            target = np.full(n.shape, np.inf)
            target[bed_ground] = (surface - depth)[bed_ground]
            past = -inward  # metres*100 past the edge
            bank = surface + np.clip(past * bank_cfg["rise"], 5, bank_cfg["freeboardM"] * 100)
            outside = (n >= 1) & (past <= reach_cm)
            need = np.full(n.shape, -np.inf)
            need[outside] = bank[outside]
            lower[box] = np.minimum(lower[box], target)
            if lake_cfg.get("fill"):
                # A lake whose old floor lies deeper than its bowl (Stillwater round the Sunken
                # Shrine's former plaza, #1598) is filled up to it as well as deepened.
                fill_to[box] = np.where(np.isfinite(target), target, fill_to[box])
            raise_to[box] = np.maximum(raise_to[box], need)
            wet[box] = wet[box] | inside
            under[box] = under[box] | inside
            sub_f = foam[box]
            foam[box] = np.where(inside, np.maximum(sub_f, 0.25 * np.clip(1 - inward / shelf, 0, 1)), sub_f)
            ellipses.append(((cx, cz), (rx, rz)))
            if lake_cfg.get("rampFromKept", True) is False:
                # A bowl falls straight to what it keeps (the plaza) instead of ramping out round it.
                unramped[box] = unramped[box] | inside
            report["waters"].append({"name": name, "kind": "lake", "surfaceCm": surface,
                                     "shelfM": lake_cfg["shelfM"], "shelfDepthM": lake_cfg["shelfDepthM"],
                                     "slope": lake_cfg["slope"], "depthM": lake_cfg["depthM"]})

    # Fords on a water's own course (the brook's walked crossings): the bed there stays no deeper
    # than `depthM`, full within half the radius and fading out to it.
    surfaces = {water["name"]: water["surface"] for water in doc["hydrology"]["waters"]}
    for shallow in spec.get("shallows", []):
        floor = surfaces[shallow["water"]] - shallow["depthM"] * 100
        radius = shallow["radiusM"] * 100
        d = np.hypot(xs - shallow["at"][0], zs - shallow["at"][1])
        near = np.isfinite(lower) & (d < radius)
        share = np.clip(2 - 2 * d / radius, 0, 1)
        lower[near] = lower[near] + (np.maximum(lower[near], floor) - lower[near]) * share[near]
        current[near] = np.minimum(current[near] * 1.2, 1)
        foam[near] = np.maximum(foam[near], 0.6 * share[near])

    def stands_in_water(site) -> bool:
        (x0, z0), (x1, z1) = site["footprint"]
        px, pz = np.meshgrid(np.linspace(x0, x1, max(2, int((x1 - x0) / 50) + 1)),
                             np.linspace(z0, z1, max(2, int((z1 - z0) / 50) + 1)))
        px, pz = px.ravel(), pz.ravel()
        for points, half in courses:
            d, _, _ = polyline_field(points, px, pz)
            if (d <= half).any():
                return True
        return any(((((px - cx) / rx) ** 2 + ((pz - cz) / rz) ** 2) < 1).any() for (cx, cz), (rx, rz) in ellipses)

    in_water = []
    for site, cells in footprints:
        if not regrade and (cells & under).any() and stands_in_water(site):
            no_lower |= cells
            in_water.append(site["id"])
    report["structuresInWater"] = sorted(set(in_water))
    ramp = int(spec["rampSamples"])

    def ramp_from(mask):
        return np.clip(chebyshev_distance(mask, ramp + 1).astype(float) / (ramp + 1), 0, 1)

    lower_weight = ramp_from(kept | no_lower)
    lower_weight[unramped] = (~(kept | no_lower))[unramped]
    raise_weight = ramp_from(kept | no_raise)

    out = heights.astype(float).copy()
    deepen = np.isfinite(lower) & (lower < out)
    out[deepen] = out[deepen] + (lower[deepen] - out[deepen]) * lower_weight[deepen]
    # A filled lake's floor rises to its bowl, ramping out round what it keeps (the plaza), so
    # the floor falls to it instead of standing in a wall.
    filling = fill_to > out
    out[filling] = out[filling] + (fill_to[filling] - out[filling]) * lower_weight[filling]
    max_raise = bank_cfg["maxRaiseM"] * 100
    lift = np.isfinite(raise_to) & ~wet & (raise_to > out)
    shortfall = np.where(lift, raise_to - out, 0)
    too_low = lift & (shortfall > max_raise)
    out[lift] = out[lift] + np.minimum(shortfall[lift], max_raise) * raise_weight[lift]
    # Floors a box keeps the ground above (the Sunken Shrine's cave under its rock cover, #1598).
    for floor in spec.get("floorBoxes", []):
        (x0, z0), (x1, z1) = floor["min"], floor["max"]
        inside_box = (xs >= x0) & (xs <= x1) & (zs >= z0) & (zs <= z1)
        standing_floor[inside_box] = np.maximum(standing_floor[inside_box], floor["cm"])
    bounds = (np.minimum(standing_floor, heights), ceiling)
    np.clip(out, *bounds, out=out)
    edges_low = repair_edges(doc, out, heights, spec, wet, raise_weight, skip, ceiling)
    # A bowl's floor never falls faster than `maxSlope` from a neighbour that stays higher (a
    # shore boulder's footing, the rock over the shrine's cave): it rises until it is walkable.
    limits = [cfg.get("maxSlope") for cfg in spec.get("lakes", {}).values() if cfg.get("maxSlope")]
    if limits and unramped.any():
        slope_limit = min(limits)
        movable = unramped & ~kept
        for _ in range(8):
            higher = np.full(out.shape, -np.inf)
            for dr, dc in ((-1, 0), (1, 0), (0, -1), (0, 1), (-1, -1), (-1, 1), (1, -1), (1, 1)):
                drop = slope_limit * step * math.hypot(dr, dc)
                shifted = np.full(out.shape, -np.inf)
                shifted[max(dr, 0):rows + min(dr, 0), max(dc, 0):columns + min(dc, 0)] = \
                    out[max(-dr, 0):rows + min(-dr, 0), max(-dc, 0):columns + min(-dc, 0)] - drop
                higher = np.maximum(higher, shifted)
            raise_here = movable & (higher > out)
            if not raise_here.any():
                break
            out[raise_here] = higher[raise_here]
    np.clip(out, *bounds, out=out)

    # How far the ground under each structure's footprint moved, sampled every 0.5 m.
    moved_under = []
    for site, cells in footprints:
        if not (cells & (np.abs(out - heights) >= 1)).any():
            continue
        (x0, z0), (x1, z1) = site["footprint"]
        fx = (np.linspace(x0, x1, max(2, int((x1 - x0) / 50) + 1)) - w["origin"][0]) / step
        fz = (np.linspace(z0, z1, max(2, int((z1 - z0) / 50) + 1)) - w["origin"][1]) / step
        fx, fz = np.meshgrid(np.clip(fx, 0, columns - 1.001), np.clip(fz, 0, rows - 1.001))
        c0, r0 = fx.astype(int), fz.astype(int)
        u, v = fx - c0, fz - r0
        delta = out - heights
        under_it = (delta[r0, c0] * (1 - u) * (1 - v) + delta[r0, c0 + 1] * u * (1 - v)
                    + delta[r0 + 1, c0] * (1 - u) * v + delta[r0 + 1, c0 + 1] * u * v)
        worst = float(under_it.ravel()[np.argmax(np.abs(under_it))])
        if abs(worst) >= 5:
            moved_under.append({"id": site["id"], "kind": site["kind"], "name": site.get("name", ""),
                                "footprint": site["footprint"], "worstCm": round(worst)})
    report["structuresGroundChanged"] = sorted(moved_under, key=lambda s: -abs(s["worstCm"]))
    out = np.rint(out).astype(np.int64)
    change = out - heights
    report["changedSamples"] = int(np.count_nonzero(change))
    report["loweredSamples"] = int(np.count_nonzero(change < 0))
    report["raisedSamples"] = int(np.count_nonzero(change > 0))
    report["deepestCutCm"] = int(-change.min()) if change.size else 0
    report["highestRaiseCm"] = int(change.max()) if change.size else 0
    report["keptSamplesInWater"] = int(np.count_nonzero(kept & wet))
    report["banksShortOfFreeboard"] = int(np.count_nonzero(too_low))
    report["edgePointsBelowSurface"] = edges_low
    report["movedUnderRule"] = {name: int(np.count_nonzero((change != 0) & ((rules >> b) & 1 == 1)))
                                for name, b in sorted(bit.items())
                                if np.count_nonzero((change != 0) & ((rules >> b) & 1 == 1))}
    water_v2 = np.zeros((rows, columns, 2), dtype=np.uint8)
    water_v2[..., 0] = np.rint(np.clip(current, 0, 1) * 255).astype(np.uint8)
    water_v2[..., 1] = np.rint(np.clip(foam, 0, 1) * 255).astype(np.uint8)
    return out, report, water_v2, (change != 0)
