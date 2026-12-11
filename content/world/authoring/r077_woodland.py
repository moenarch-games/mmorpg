"""Place published tree and understory models on the r077 terrain."""

from collections import defaultdict
import hashlib
import json
from pathlib import Path

import numpy as np
import shapely

from r077_broadleaves import GROWN_VARIANTS, ROUTE_CLEARANCE, plan_broadleaves, plan_grown_woodland
from r077_canopy_cover import tree_extent
from r077_conifers import CONIFER_KIT, plan_conifers
from r077_forest_floor import scatter_forest_floor
from r077_parameters import MAX_BROADLEAF_DETAIL, MAX_CONIFER_DETAIL, MAX_FOREST_FLOOR, MAX_OLD_GROWTH_DETAIL_REACH
from r077_kit import SCATTER
from r077_riparian import ALDER_LOD, KIT as RIPARIAN_KIT, alder_path, plan_alders, surveyed_water
from r077_shrubs import (
    KIT as SHRUB_KIT, SHRUB_ALDER_REACH, SHRUB_PATCH_REACH, SHRUB_WATER_REACH, shrub_habitat, streamside_candidates,
)
from r077_stands import shape_stands


BUSHES = tuple(item for item in SCATTER if item[1].startswith("greyhaven.nature.bush."))
OLD_GROWTH_KIT = "greyhaven-old-growth.kit"
OLD_GROWTH_SPECIES = ("ancient-oak", "ancient-beech")


def grown_tree_descriptor(public):
    """Bound every selected crown from the hash-verified published descriptor."""
    bundle = Path(public) / "scenery" / "greyhaven-trees.kit"
    manifest = json.loads((bundle / "manifest.json").read_bytes())
    descriptors = [attachment for asset in manifest["assets"] for attachment in asset["attachments"]
                   if attachment["name"] == "greyhaven-trees-descriptor"]
    if len(descriptors) != 1:
        raise ValueError("Expected one published grown tree descriptor")
    descriptor = descriptors[0]
    data = (bundle / descriptor["path"]).read_bytes()
    if hashlib.sha256(data).hexdigest() != descriptor["sha256"]:
        raise ValueError("Grown tree descriptor hash differs from manifest")
    assets = {asset["key"]: asset for asset in json.loads(data)["assets"]}
    radii = []
    specimens = {}
    for variant in GROWN_VARIANTS:
        bounds = assets[f"greyhaven-trees.kit.{variant}"]["bounds"]
        x = max(abs(bounds["min"][0]), abs(bounds["max"][0]))
        z = max(abs(bounds["min"][2]), abs(bounds["max"][2]))
        radius = float(np.hypot(x, z)) + 0.01
        if not np.isfinite(radius) or radius <= 0.01:
            raise ValueError(f"Invalid grown tree bounds for {variant}")
        radii.append(radius)
        growth = assets[f"greyhaven-trees.kit.{variant}"]["growth"]
        specimens[variant] = {"unscaledHeight": bounds["max"][1] - bounds["min"][1],
                              "seasons": growth["seasons"], "leafyShoots": growth["leafyShoots"],
                              "crownRadius": radius,
                              "crownBounds": ([bounds["min"][0], bounds["min"][2]],
                                              [bounds["max"][0], bounds["max"][2]])}
    return max(radii), specimens


def old_growth_radii(public):
    """Measure the full horizontal radius of each published leafy model."""
    root = Path(public) / "scenery" / OLD_GROWTH_KIT / "scenes"
    return {species: tree_extent(root / f"{OLD_GROWTH_KIT}.{species}" / "lod1.gltf").radius + 0.01
            for species in OLD_GROWTH_SPECIES}


def scatter_woodland(scene, surface, grid, sites, lane_samples, rng, clearings=(), *,
                     understory=True, woodland_density=100, shrub_budget=0, conifer_share=25, fern_density=100,
                     extra_clearings=(), extra_paths=(), grown_trees=None, grown_radius=11.5, grown_specimens=None,
                     shrub_radii=None, shrub_specimens=None, meadow_reservation=None,
                     settlement_features=None, settlement_tree_budget=0,
                     conifer_specimens=None, conifer_budget=0, grown_conifers=None,
                     broadleaf_budget=0, grown_woodland_cover=0,
                     old_growth_detail_reach=0, leafy_crown_radii=None, old_growth_detail=None,
                     forest_floor_budget=0, forest_floor_bounds=None, forest_floor_specimens=None,
                     crown_batches=None, stand_variation=0, stand_summary=None,
                     alder_cover=0, alder_models=None, alder_specimens=None,
                     streamside_shrub_share=0, streamside_shrub_patches=None):
    """Place published woodland and optionally thin its canopy or dress dry margins."""
    if type(woodland_density) is not int or not 0 <= woodland_density <= 150:
        raise ValueError("woodland_density must be an integer from 0 to 150")
    if type(stand_variation) is not int or not 0 <= stand_variation <= 100:
        raise ValueError("Stand variation must be a whole percentage from 0 to 100")
    if type(alder_cover) is not int or not 0 <= alder_cover <= 100:
        raise ValueError("Alder cover must be a whole percentage from 0 to 100")
    if alder_cover and not alder_models:
        raise ValueError("Alder cover requires the alder crown meshes from Asset Tooling")
    if type(shrub_budget) is not int or not 0 <= shrub_budget <= 400:
        raise ValueError("shrub_budget must be an integer from 0 to 400")
    for setting, value in (("conifer_share", conifer_share), ("fern_density", fern_density),
                           ("streamside_shrub_share", streamside_shrub_share)):
        if type(value) is not int or not 0 <= value <= 100:
            raise ValueError(f"{setting} must be an integer from 0 to 100")
    if type(settlement_tree_budget) is not int or not 0 <= settlement_tree_budget <= 16:
        raise ValueError("settlement_tree_budget must be an integer from 0 to 16")
    if type(conifer_budget) is not int or not 0 <= conifer_budget <= MAX_CONIFER_DETAIL:
        raise ValueError(f"conifer_budget must be an integer from 0 to {MAX_CONIFER_DETAIL}")
    if conifer_budget and not conifer_specimens:
        raise ValueError("conifer_budget requires published Greyhaven pine specimens")
    if type(broadleaf_budget) is not int or not 0 <= broadleaf_budget <= MAX_BROADLEAF_DETAIL:
        raise ValueError(f"broadleaf_budget must be an integer from 0 to {MAX_BROADLEAF_DETAIL}")
    if broadleaf_budget and (grown_trees is None or not grown_specimens):
        raise ValueError("Connect Grow broadleaf trees to Prepare assets for detailed broadleaves")
    if type(grown_woodland_cover) is not int or not 0 <= grown_woodland_cover <= 100:
        raise ValueError("grown_woodland_cover must be an integer from 0 to 100")
    if grown_woodland_cover and (grown_trees is None or not grown_specimens):
        raise ValueError("Connect Grow broadleaf trees to Prepare assets for grown woodland cover")
    if type(old_growth_detail_reach) is not int or not 0 <= old_growth_detail_reach <= MAX_OLD_GROWTH_DETAIL_REACH:
        raise ValueError(f"Leafy old-growth reach must be an integer from 0 to {MAX_OLD_GROWTH_DETAIL_REACH}")
    if old_growth_detail_reach and not leafy_crown_radii:
        raise ValueError("Leafy old-growth crowns require the published Greyhaven old-growth kit")
    if type(forest_floor_budget) is not int or not 0 <= forest_floor_budget <= MAX_FOREST_FLOOR:
        raise ValueError(f"forest_floor_budget must be an integer from 0 to {MAX_FOREST_FLOOR}")
    if forest_floor_budget and not forest_floor_bounds:
        raise ValueError("forest_floor_budget requires published Greyhaven forest-floor bounds")
    occupied_features = settlement_features or {}
    settlement_features = settlement_features if settlement_tree_budget and grown_trees is not None else None
    # The input samples are at metre intervals. A tile and its neighbours cover the
    # entire close-range LOD corridor without scanning every route for every tree.
    route_tiles = defaultdict(list)
    tile = 24
    for x, z in lane_samples:
        route_tiles[int(np.floor(x / tile)), int(np.floor(z / tile))].append((x, z))
    route_tiles = {key: np.asarray(points) for key, points in route_tiles.items()}

    def route_distance2(x, z):
        ix, iz = int(np.floor(x / tile)), int(np.floor(z / tile))
        nearest = np.inf
        for dx in (-1, 0, 1):
            for dz in (-1, 0, 1):
                points = route_tiles.get((ix + dx, iz + dz))
                if points is not None:
                    nearest = min(nearest, np.min(np.sum((points - [x, z]) ** 2, axis=1)))
        return nearest

    # Independent stream: enabling ground cover never changes the canopy sequence.
    state = json.dumps(rng.bit_generator.state, sort_keys=True).encode()
    detail_rng = np.random.default_rng(int.from_bytes(hashlib.sha256(state).digest()[:8], 'little'))
    batches = defaultdict(list)
    old_batches = defaultdict(list)
    mixed_rolls = {}
    cover = np.asarray(surface.cover)
    mask = grid["mask"] & np.isin(cover, [1, 3, 4]) & ~grid["water"] & ~grid["road"]
    r, c = np.where(mask)
    step = max(1, round(surface.cell / 7.5))
    count = len(r) * step ** 2
    r, c = np.repeat(r, step ** 2), np.repeat(c, step ** 2)
    micro = np.tile(np.indices((step, step)).reshape(2, -1), len(r) // step ** 2)
    jitter = rng.uniform(0.13, 0.87, (2, count))
    x = surface.x0 + (c + (micro[0] + jitter[0]) / step) * surface.cell
    z = surface.z0 + (r + (micro[1] + jitter[1]) / step) * surface.cell
    clearing = 0.15 * np.cos(x / 34.0 + np.sin(z / 53.0)) * np.sin(z / 47.0 + np.cos(x / 63.0))
    effective_slope = np.clip((grid["slope"][r, c] - 25) / 55, 0, 0.52)
    cover = cover[r, c]
    density = np.take([0, 0.83, 0, 0.96, 0.72, 0], cover) + clearing - effective_slope
    allowed = rng.random(count) < density * min(1, 18_000 / max(count, 1))
    outline = shapely.Polygon(grid["rings"][0], grid["rings"][1:])
    allowed &= shapely.contains_xy(outline, x, z)
    protected = np.asarray([*((s["x"], s["z"], s["radius"]) for s in sites), *clearings]).reshape(-1, 3)
    rain = np.asarray(grid.get("rain", np.ones_like(surface.height)))
    moist_threshold = np.percentile(rain[mask], 55) if mask.any() else 0
    for i in np.flatnonzero(allowed):
        species_roll = rng.random() if cover[i] == 1 else None
        family = "conifer" if species_roll is not None and species_roll < 0.25 else "broadleaf"
        grow = rng.uniform(0.85, 1.25)
        size = (0.86 if family == "conifer" else 0.8) * grow
        height = size * rng.uniform(1.15, 1.60)
        name = family.capitalize()
        if cover[i] == 3:
            name = "Coppice broadleaf"
            size *= 0.75
            height *= 0.56
        elif cover[i] == 4:
            name = "Wet woodland broadleaf"
            size *= 0.88
        # 4.7 m encloses the radial extent of both published LOD1 tree bounds,
        # including their root translations. It also covers the distant foliage cards.
        footprint = 4.7 * size
        distance2 = route_distance2(x[i], z[i])
        if distance2 < (footprint + 3.2) ** 2:
            continue
        if np.any(np.hypot(x[i] - protected[:, 0], z[i] - protected[:, 1]) < protected[:, 2] + footprint):
            continue
        lod = "lod1" if distance2 <= 22 ** 2 else "cards"
        yaw = rng.uniform(-np.pi, np.pi)
        placement = (x[i], 0, z[i], yaw, size, height, size)
        # Mature trees replace a small fraction of moist broadleaf candidates; a
        # separate stream keeps the existing canopy's placement choices stable.
        mature = (family == "broadleaf" and cover[i] in (1, 4) and
                  rain[r[i], c[i]] >= moist_threshold and detail_rng.random() < 0.045)
        old_size = size * 0.92
        old_radius = 12.5 * old_size
        if (mature and distance2 >= (old_radius + 3.2) ** 2 and
                not np.any(np.hypot(x[i] - protected[:, 0], z[i] - protected[:, 1]) < protected[:, 2] + old_radius)):
            species = "ancient-oak" if detail_rng.random() < 0.55 else "ancient-beech"
            old_batches[species].append((x[i], 0, z[i], yaw, old_size, old_size, old_size))
        else:
            batches[name, family, lod].append(placement)
            if conifer_share != 25 and species_roll is not None:
                mixed_rolls[x[i], z[i]] = species_roll
    # Select a nested subset after every baseline tree and its LOD are settled.
    # This leaves neighbouring transforms and the independent fern stream intact.
    hamlet_circles = np.asarray(extra_clearings, dtype=float).reshape(-1, 3)
    hamlet_paths = shapely.MultiLineString([line for line in extra_paths if len(line) > 1])

    def outside_hamlet(x, z, footprints):
        x, z = np.asarray(x), np.asarray(z)
        keep = np.ones(x.shape, dtype=bool)
        for cx, cz, radius in hamlet_circles:
            keep &= np.hypot(x - cx, z - cz) >= radius + footprints
        if not hamlet_paths.is_empty:
            keep &= shapely.distance(shapely.points(x, z), hamlet_paths) >= 1.5 + footprints
        return keep

    baseline = None
    retain = None
    if woodland_density != 100 or shrub_budget:
        canopy_batches = [*sorted(batches.items()), *sorted(old_batches.items())]
        baseline = np.asarray([placement for _, rows in canopy_batches for placement in rows]).reshape(-1, 7)
        retain = np.ones(len(baseline), dtype=bool)
        if woodland_density < 100:
            retain = _density_selection(len(baseline), woodland_density, state, b"canopy-density")

    count_offset = 0
    canopy_centers = []

    def clear_of_meadow(x, z, radius):
        return shapely.distance(shapely.points(x, z), meadow_reservation) > radius

    def retained(placements, radius, grown=False):
        nonlocal count_offset
        values = np.asarray(placements)
        if retain is not None:
            end = count_offset + len(values)
            values = values[retain[count_offset:end]]
            count_offset = end
        if len(hamlet_circles) or not hamlet_paths.is_empty:
            values = values[outside_hamlet(values[:, 0], values[:, 2], radius * values[:, 4])]
        if shrub_budget and len(values):
            # Habitat anchors describe the pre-clearing forest. Removing a local tree must
            # never reseed the shrub pockets ranked across the rest of the region.
            canopy_centers.append(values[:, [0, 2]])
        if meadow_reservation is not None and len(values):
            extent = np.where([(x, z) in eligible for x, _, z, *_ in values],
                              grown_radius, radius) if grown else radius
            values = values[clear_of_meadow(values[:, 0], values[:, 2], extent * values[:, 4])]
        return values

    # Choose the inspection stand from the settled baseline, before thinning. Its
    # members retain their species when density or other decoration changes.
    candidates = [row for (name, family, lod), rows in sorted(batches.items())
                  if family == "broadleaf" and name == "Broadleaf" and lod == "lod1"
                  for row in rows]
    # The producer's crowns are wider than the legacy broadleaf. Keep only
    # existing placements with room for their full descriptor-derived unscaled radial bound.
    eligible = set()
    if grown_trees is not None and candidates:
        rows = np.asarray(candidates)
        radius = grown_radius * rows[:, 4]
        safe = _dry_crowns(surface, grid, outline, rows[:, 0], rows[:, 2], radius)
        safe &= outside_hamlet(rows[:, 0], rows[:, 2], radius)
        for i in np.flatnonzero(safe):
            x0, z0 = rows[i, 0], rows[i, 2]
            if (route_distance2(x0, z0) >= (radius[i] + 3.2) ** 2 and
                    not np.any(np.hypot(x0 - protected[:, 0], z0 - protected[:, 1]) <
                               protected[:, 2] + radius[i])):
                eligible.add((x0, z0))
        candidates = [row for row in candidates if (row[0], row[2]) in eligible]
    stand = {}
    if candidates:
        # Select a compact walkable stand rather than the first isolated tree
        # at a region edge. Break population ties by coordinates for replay.
        points = shapely.points([(row[0], row[2]) for row in candidates])
        neighbours = shapely.STRtree(points).query(points, predicate="dwithin", distance=45)[0]
        density = np.bincount(neighbours, minlength=len(candidates))
        anchor = candidates[min(range(len(candidates)),
                                key=lambda i: (-density[i], candidates[i][0], candidates[i][2]))]
        nearest = sorted(candidates, key=lambda row: ((row[0] - anchor[0]) ** 2 +
                                                       (row[2] - anchor[2]) ** 2, row[0], row[2]))[:6]
        stand = {(row[0], row[2]): variant for row, variant in zip(nearest, GROWN_VARIANTS)}
    forest = dict(stand)
    for cx, cz in eligible - stand.keys():
        digest = hashlib.sha256(f"{cx:.6f},{cz:.6f}".encode()).digest()
        if digest[0] < 24:
            forest[cx, cz] = GROWN_VARIANTS[digest[1] % len(GROWN_VARIANTS)]
    settlement = {}
    if settlement_features:
        rows = [row for (name, family, _), batch in batches.items() if name in ("Broadleaf", "Conifer")
                for row in batch
                if mixed_rolls.get((row[0], row[2]), float(family == "broadleaf")) >= conifer_share / 100]
        settlement = _settlement_trees(
            surface, grid, outline, rows, settlement_features, settlement_tree_budget,
            grown_radius, grown_specimens, forest, route_distance2, protected,
        )
    counts = defaultdict(int)
    placed = {}
    conifer_rows = []
    for key, rows in sorted(batches.items()):
        name, family, lod = key
        if conifer_budget and name in ("Broadleaf", "Conifer") and lod == "lod1":
            selected = rows if retain is None else np.asarray(rows)[retain[count_offset:count_offset + len(rows)]]
            conifer_rows.extend(row for row in selected
                                if mixed_rolls.get((row[0], row[2]), float(family == "broadleaf")) < conifer_share / 100)
        placed[key] = retained(rows, 4.7, grown_trees is not None and key[1:] == ("broadleaf", "lod1"))
    conifers = {}
    if conifer_rows:
        choices = plan_conifers(surface, grid, conifer_rows, route_distance2, protected,
                                lambda x, z, radii: _dry_crowns(surface, grid, outline, x, z, radii),
                                conifer_specimens, conifer_budget)
        for (cx, cz), choice in choices.items():
            radius = choice["crownRadius"]
            if outside_hamlet(cx, cz, radius) and (meadow_reservation is None or clear_of_meadow(cx, cz, radius)):
                conifers[cx, cz] = choice
    def crown_fit(rows, radii, covers=(1, 3)):
        x, z = rows[:, 0], rows[:, 2]
        safe = _dry_crowns(surface, grid, outline, x, z, radii, woodland_cover=covers) & outside_hamlet(x, z, radii)
        for cx, cz, resource_radius in protected:
            safe &= np.hypot(x - cx, z - cz) >= resource_radius + radii
        points = shapely.points(x, z)
        for shape, _ in occupied_features.values():
            safe &= shapely.distance(points, shape) > radii
        if meadow_reservation is not None:
            safe &= clear_of_meadow(x, z, radii)
        return safe

    route_broadleaves, grown_woodland = {}, {}
    if broadleaf_budget or grown_woodland_cover:
        ordinary = defaultdict(list)
        occupied = forest.keys() | settlement.keys()
        for (name, family, lod), values in placed.items():
            if name in ("Broadleaf", "Conifer"):
                ordinary[lod].extend(row for row in values if (row[0], row[2]) not in occupied
                                     and not _is_conifer(family, mixed_rolls.get((row[0], row[2])), conifer_share))
        route_broadleaves = plan_broadleaves(
            surface, grid, ordinary["lod1"], lane_samples, grown_specimens, broadleaf_budget, crown_fit,
        )
        if grown_woodland_cover:
            remaining = [row for rows in ordinary.values() for row in rows
                         if (row[0], row[2]) not in route_broadleaves]
            grown_woodland = plan_grown_woodland(
                surface, grid, remaining, lane_samples, grown_specimens, grown_woodland_cover, crown_fit,
            )
    if stand_variation:
        reserved = forest.keys() | settlement.keys() | route_broadleaves.keys() | conifers.keys()
        seed = int.from_bytes(hashlib.sha256(b"woodland-stands" + state).digest()[:8], "little")
        removed, summary = shape_stands(placed, surface, grid["slope"], reserved, seed, stand_variation / 100)
        if stand_summary is not None:
            stand_summary.update(summary)
        canopy_centers = [centers[[(x, z) not in removed for x, z in centers]] for centers in canopy_centers]

    alders = {}
    streamside = streamside_shrub_share if shrub_radii is not None else 0
    water = None
    if alder_cover:
        wet = np.asarray([row for (name, _, _), rows in placed.items()
                          if name == "Wet woodland broadleaf" for row in rows]).reshape(-1, 7)
        if streamside and shrub_budget and len(wet):
            water = surveyed_water(surface, grid, outline)
        alders = plan_alders(surface, grid, outline, wet, alder_models, alder_cover,
                            lambda rows, radii: crown_fit(rows, radii, (1, 3, 4)), route_distance2, water=water)

    def emit_tree(path, name, placements):
        scene.model_instances(path, name, placements)
        if crown_batches is not None:
            crown_batches.append((path, placements))

    counts.update(_emit_nature_trees(emit_tree, surface, placed, mixed_rolls, conifer_share,
                                     stand=stand, forest=forest, grown_trees=grown_trees,
                                     grown_specimens=grown_specimens, settlement=settlement,
                                     conifers=conifers, grown_conifers=grown_conifers, route_broadleaves=route_broadleaves,
                                     grown_woodland=grown_woodland, alders=alders, alder_models=alder_models,
                                     alder_specimens=alder_specimens))
    floor_canopy = [] if forest_floor_budget else None
    if floor_canopy is not None:
        for (_, family, _), values in sorted(placed.items()):
            floor_canopy.extend((x, z, _is_conifer(family, mixed_rolls.get((x, z)), conifer_share))
                                for x, _, z, *_ in values)
    old_growth_routes = shapely.MultiPoint(lane_samples) if old_growth_detail_reach and len(lane_samples) else None
    for species, placements in sorted(old_batches.items()):
        values = retained(placements, 12.5)
        if floor_canopy is not None:
            floor_canopy.extend((x, z, False) for x, _, z, *_ in values)
        if not len(values):
            continue
        values[:, 1] = surface.height_at(values[:, 0], values[:, 2])
        counts[f"Old-growth {species}"] += len(values)
        directory = f"scenery/{OLD_GROWTH_KIT}/scenes/{OLD_GROWTH_KIT}.{species}"
        if old_growth_routes is not None:
            stem_x, _, stem_z, _, size, *_ = values.T
            radius = size * leafy_crown_radii[species]
            distance = shapely.distance(shapely.points(stem_x, stem_z), old_growth_routes)
            leafy = (distance <= old_growth_detail_reach) & (distance >= radius + ROUTE_CLEARANCE)
            leafy &= outside_hamlet(stem_x, stem_z, radius)
            leafy &= _dry_crowns(surface, grid, outline, stem_x, stem_z, radius,
                                woodland_cover=(1, 3, 4), max_slope=np.inf)
            for cx, cz, resource_radius in protected:
                leafy &= np.hypot(stem_x - cx, stem_z - cz) >= resource_radius + radius
            if meadow_reservation is not None:
                leafy &= clear_of_meadow(stem_x, stem_z, radius)
            if leafy.any():
                emit_tree(f"{directory}/lod1.gltf", f"Old-growth {species} / lod1", values[leafy])
                if old_growth_detail is not None:
                    old_growth_detail[species] = int(leafy.sum())
                values = values[~leafy]
        if len(values):
            emit_tree(f"{directory}/lod2.gltf", f"Old-growth {species} / lod2", values)

    if understory and not forest_floor_budget:
        # A few near-path fern patches make the ground legible without scattering
        # invisible high-detail cards across the whole region.
        detail = defaultdict(list)
        candidates = np.flatnonzero(allowed & np.isin(cover, [1, 4]) & (rain[r, c] >= moist_threshold))
        detail_rng.shuffle(candidates)
        for i in candidates:
            if sum(map(len, detail.values())) >= 1200:
                break
            if detail_rng.random() > 0.75:
                continue
            distance2 = route_distance2(x[i], z[i])
            if not 6 ** 2 <= distance2 <= 55 ** 2:
                continue
            if np.any(np.hypot(x[i] - protected[:, 0], z[i] - protected[:, 1]) < protected[:, 2] + 1):
                continue
            species = "fern-polypody" if detail_rng.random() < 0.5 else "fern-hartstongue"
            size = detail_rng.uniform(0.85, 1.2)
            detail[species].append((x[i], float(surface.height_at(x[i], z[i])), z[i],
                                    detail_rng.uniform(-np.pi, np.pi), size, size, size))
        keep_ferns = _density_selection(sum(map(len, detail.values())), fern_density,
                                         state, b"fern-density") if fern_density != 100 else None
        offset = 0
        for species, placements in sorted(detail.items()):
            values = np.asarray(placements)
            if keep_ferns is not None:
                end = offset + len(values)
                values = values[keep_ferns[offset:end]]
                offset = end
            if len(hamlet_circles) or not hamlet_paths.is_empty:
                values = values[outside_hamlet(values[:, 0], values[:, 2], 1)]
            if meadow_reservation is not None and len(values):
                values = values[clear_of_meadow(values[:, 0], values[:, 2], 1)]
            if len(values):
                scene.model_instances(f"scenery/greyhaven-old-growth.kit/scenes/greyhaven-old-growth.kit.{species}/lod1.gltf",
                                      f"Understory {species} / lod1", values)
                counts[f"Understory {species}"] += len(values)
    if woodland_density > 100:
        regular_count = sum(map(len, batches.values()))
        radii = baseline[:, 4] * np.where(np.arange(len(baseline)) < regular_count, 4.7, 12.5)
        added, supplemental_stems = _add_supplemental_trees(emit_tree, surface, grid, outline, baseline[:, [0, 2]], radii,
                                        route_distance2, protected, outside_hamlet,
                                        _variant_rng(state, b"canopy-infill"),
                                        len(baseline) * (woodland_density - 100) // 100, conifer_share)
        counts.update(added)
        if len(supplemental_stems):
            canopy_centers.append(supplemental_stems[:, :2])
            if floor_canopy is not None:
                floor_canopy.extend(supplemental_stems)
    if shrub_budget:
        # Keep the latent habitat only when the author explicitly hides the canopy.
        if woodland_density == 0 and len(baseline):
            canopy_centers.append(baseline[:, [0, 2]])
        if any(len(centers) for centers in canopy_centers):
            shrubs = _add_shrubs(scene, surface, grid, outline, np.concatenate(canopy_centers), route_distance2,
                                 protected, outside_hamlet, _variant_rng(state, b"shrub-margins"), shrub_budget,
                                 radii=shrub_radii, specimens=shrub_specimens,
                                 local_clearance=clear_of_meadow if meadow_reservation is not None else None,
                                 streamside_share=streamside, alders=alders, water=water,
                                 bank_rng=_variant_rng(state, b"streamside-shrubs") if streamside and alders else None,
                                 streamside_patches=streamside_shrub_patches,
                                 occupied_features=occupied_features)
            counts.update(shrubs)
    if understory and forest_floor_budget:
        counts.update(scatter_forest_floor(
            scene, surface, grid, outline, np.asarray(floor_canopy).reshape(-1, 3), lane_samples,
            protected, outside_hamlet, meadow_reservation, _variant_rng(state, b"forest-floor"),
            forest_floor_budget, forest_floor_bounds, forest_floor_specimens,
        ))
    return dict(counts)


def _variant_rng(state, purpose):
    digest = hashlib.sha256(purpose + state).digest()
    return np.random.default_rng(int.from_bytes(digest[:8], "little"))


def _density_selection(count, percent, state, purpose):
    ranks = _variant_rng(state, purpose).permutation(count)
    selected = np.zeros(count, dtype=bool)
    selected[ranks[:count * percent // 100]] = True
    return selected


def _is_conifer(family, mixed_roll, share):
    return family == "conifer" if mixed_roll is None else mixed_roll < share / 100


def _emit_nature_trees(emit_tree, surface, batches, mixed_rolls, conifer_share, prefix="", *,
                       stand=None, forest=None, grown_trees=None, grown_specimens=None,
                       settlement=None, conifers=None, grown_conifers=None, route_broadleaves=None,
                       grown_woodland=None, alders=None, alder_models=None, alder_specimens=None):
    if mixed_rolls:
        # Keep the existing batch ranks for thinning and shrub anchors. Only change
        # the source model, after the transforms and exclusions are already settled.
        regrouped = defaultdict(list)
        for (name, family, lod), values in sorted(batches.items()):
            for row in values:
                roll = mixed_rolls.get((row[0], row[2]))
                if roll is None:
                    regrouped[name, family, lod].append(row)
                else:
                    target = "conifer" if _is_conifer(family, roll, conifer_share) else "broadleaf"
                    regrouped[target.capitalize(), target, lod].append(row)
        batches = {key: np.asarray(rows) for key, rows in regrouped.items()}
    counts = defaultdict(int)
    stand = stand or {}
    forest = forest or {}
    settlement = settlement or {}
    route_broadleaves = route_broadleaves or {}
    grown_woodland = grown_woodland or {}
    grown_specimens = grown_specimens or {}
    grown = defaultdict(list)
    planted_conifers = defaultdict(list)
    planted_alders = defaultdict(list)
    for (name, family, lod), values in sorted(batches.items()):
        if not len(values):
            continue
        values[:, 1] = surface.height_at(values[:, 0], values[:, 2])
        # Keep each original broadleaf stem, including any distant stems promoted
        # near occupied ground. Grown scale is uniform as in the original stand.
        keep = np.ones(len(values), dtype=bool)
        if alders and name == "Wet woodland broadleaf":
            for i, row in enumerate(values):
                if choice := alders.get((row[0], row[2])):
                    keep[i] = False
                    specimen = row.copy()
                    specimen[5] = specimen[4]
                    planted_alders[choice].append(specimen)
        if grown_trees is not None and name == "Broadleaf":
            for i, row in enumerate(values):
                point = (row[0], row[2])
                variant, features = settlement.get(point, (None, ()))
                route = route_broadleaves.get(point)
                in_stand = lod == "lod1" and point in stand
                if lod == "lod1":
                    variant = forest.get(point, variant)
                if route is not None:
                    variant = route["variant"]
                forest_lod = None
                if point in grown_woodland:
                    variant, forest_lod = grown_woodland[point]
                if variant is None:
                    continue
                keep[i] = False
                specimen = row.copy()
                specimen[5] = specimen[4]
                grown[variant, "default" if in_stand else forest_lod or "lod1"].append(
                    (specimen, in_stand, features, route, forest_lod),
                )
        if conifers and family == "conifer":
            for i, row in enumerate(values):
                choice = conifers.get((row[0], row[2]))
                if choice is None:
                    continue
                keep[i] = False
                specimen = row.copy()
                specimen[5] = specimen[4]
                planted_conifers[choice["model"], choice["lod"]].append(specimen)
                if grown_conifers is not None:
                    model, level = choice["model"], choice["lod"]
                    path = f"scenery/{CONIFER_KIT}/scenes/{model}/{level}.gltf"
                    grown_conifers.append({**choice, "path": path, "position": specimen[:3].tolist(),
                                           "yaw": float(specimen[3]), "scale": specimen[4:7].tolist()})
        values = values[keep]
        if not len(values):
            continue
        key = f"greyhaven.nature.tree.{family}"
        name = f"{prefix}{name}"
        emit_tree(f"scenery/greyhaven.nature/scenes/{key}/{lod}.gltf", f"{name} / {lod}", values)
        counts[name] += len(values)
    for (model, lod), rows in sorted(planted_conifers.items()):
        path = f"scenery/{CONIFER_KIT}/scenes/{model}/{lod}.gltf"
        name = f"Grown conifer {model.removeprefix(CONIFER_KIT + '.')}"
        emit_tree(path, f"{name} / {lod}", np.asarray(rows))
        counts[name] += len(rows)
    for (variant, lod), entries in sorted(grown.items()):
        values = np.asarray([row for row, *_ in entries])
        key = f"greyhaven-trees.kit.{variant}"
        path = f"scenery/greyhaven-trees.kit/scenes/{key}/{lod}.gltf"
        emit_tree(path, f"Grown {variant} / {lod}", values)
        counts[f"Grown {variant}"] += len(values)
        if grown_trees is not None:
            grown_trees.extend({"species": variant.split("-")[0], "model": key,
                                "path": path, "position": row[:3].tolist(), "yaw": float(row[3]),
                                "scale": row[4:7].tolist(), "inspectionStand": in_stand,
                                **{key: value for key, value in grown_specimens.get(variant, {}).items()
                                   if key not in ("crownRadius", "crownBounds")},
                                **({"settlementFeatures": list(features)} if features else {}),
                                **({"routeDetail": {"distance": route["routeDistance"], "habitat": route["habitat"]}}
                                   if route else {}),
                                **({"woodlandLod": forest_lod} if forest_lod else {})}
                               for row, in_stand, features, route, forest_lod in entries)
    for variant, rows in sorted(planted_alders.items()):
        path = alder_path(variant, ALDER_LOD)
        emit_tree(path, f"Riparian alder {variant} / {ALDER_LOD}", np.asarray(rows))
        counts[f"Riparian alder {variant}"] += len(rows)
        if alder_specimens is not None:
            alder_specimens.extend({"path": path, "model": f"{RIPARIAN_KIT}.{variant}",
                                    "position": row[:3].tolist(), "yaw": float(row[3]), "scale": row[4:].tolist(),
                                    "unscaledHeight": alder_models[variant].height}
                                   for row in rows)
    return counts


def _settlement_trees(surface, grid, outline, rows, features, budget, grown_radius, grown_specimens,
                      forest, route_distance2, protected):
    """Promote nearby ordinary stems using each grown individual's crown clearance."""
    if not rows:
        return {}
    rows = np.asarray(rows)
    points = shapely.points(rows[:, 0], rows[:, 2])
    # Compute each feature's choices against its own footprint first. Adding another
    # plot can block a chosen crown but cannot reshuffle an existing plot's choices.
    distances = {name: shapely.distance(points, shape) for name, (shape, _) in features.items()}
    local = np.flatnonzero(np.any([distance <= 30 for distance in distances.values()], axis=0))
    if not len(local):
        return {}
    variant_radii = np.array([(grown_specimens or {}).get(variant, {}).get("crownRadius", grown_radius)
                              for variant in GROWN_VARIANTS])
    radii = rows[local, 4, None] * variant_radii
    safe = _dry_crowns(surface, grid, outline, np.repeat(rows[local, 0], len(GROWN_VARIANTS)),
                       np.repeat(rows[local, 2], len(GROWN_VARIANTS)), radii.ravel()).reshape(radii.shape)
    for i, row in enumerate(rows[local]):
        x, _, z, *_ = row
        safe[i] &= route_distance2(x, z) >= (radii[i] + 3.2) ** 2
        if len(protected):
            available = np.min(np.hypot(x - protected[:, 0], z - protected[:, 1]) - protected[:, 2])
            safe[i] &= available >= radii[i]
    occupied_clearance = {}
    for name, (shape, _) in features.items():
        clear = distances[name][local, None] > radii
        for j, variant in enumerate(GROWN_VARIANTS):
            bounds = (grown_specimens or {}).get(variant, {}).get("crownBounds")
            near = np.flatnonzero(safe[:, j] & ~clear[:, j])
            if bounds is not None and len(near):
                crowns = _crown_footprints(rows[local[near]], bounds)
                clear[near, j] = shapely.disjoint(shape, crowns)
        occupied_clearance[name] = clear
    clear_of_occupied = np.logical_and.reduce(list(occupied_clearance.values()))
    choices = {}
    local_stems = rows[local][:, [0, 2]]
    for name, (_, entrance) in features.items():
        distance = distances[name][local]
        entrance_distance = shapely.distance(points[local], entrance)
        # Favor crowns on the edge of occupied space while keeping them within
        # view from the entrance. Coordinates break ties independently of batching.
        order = np.lexsort((local_stems[:, 1], local_stems[:, 0], entrance_distance + 2 * distance))
        candidates = [i for i in order if distance[i] <= 30 and tuple(local_stems[i]) not in forest]
        accepted = {}
        # First preserve choices that stand clear whether neighboring plots exist
        # or not. Then refill any slots blocked by those plots without displacing
        # the surviving choices.
        for clearance in (occupied_clearance[name], clear_of_occupied):
            selected = list(accepted)
            for i in candidates:
                if len(selected) == budget:
                    break
                x, z = local_stems[i]
                if any(np.linalg.norm(local_stems[i] - local_stems[j]) < 8 for j in selected):
                    continue
                fits = np.flatnonzero(safe[i] & clearance[i])
                if not len(fits):
                    continue
                digest = hashlib.sha256(f"{x:.6f},{z:.6f}".encode()).digest()
                variant_index = fits[digest[1] % len(fits)]
                selected.append(i)
                if clear_of_occupied[i, variant_index]:
                    accepted[i] = variant_index
        for i, variant_index in accepted.items():
            point = tuple(local_stems[i])
            _, names = choices.setdefault(point, (GROWN_VARIANTS[variant_index], []))
            names.append(name)
    return choices


def _crown_footprints(rows, bounds):
    """Project the producer's conservative bounds through the emitted yaw and scale."""
    (left, south), (right, north) = bounds
    corners = np.array([[left, south], [right, south], [right, north], [left, north]])
    x, _, z, yaw, scale, *_ = rows.T
    cos, sin = np.cos(yaw), np.sin(yaw)
    world_x = x[:, None] + scale[:, None] * (cos[:, None] * corners[:, 0] + sin[:, None] * corners[:, 1])
    world_z = z[:, None] + scale[:, None] * (-sin[:, None] * corners[:, 0] + cos[:, None] * corners[:, 1])
    return shapely.buffer(shapely.polygons(np.stack([world_x, world_z], axis=-1)), 0.01)



def _dry_crowns(surface, grid, outline, x, z, footprints, *, woodland_cover=(1, 3), max_slope=30):
    dry = grid["mask"] & np.isin(surface.cover, woodland_cover) & ~grid["water"] & ~grid["road"]
    dry &= grid["slope"] <= max_slope
    bad_rows, bad_cols = np.where(~dry)
    x0 = surface.x0 + bad_cols * surface.cell
    z0 = surface.z0 + bad_rows * surface.cell
    blocked = shapely.STRtree(shapely.box(x0, z0, x0 + surface.cell, z0 + surface.cell))
    points = shapely.points(x, z)
    valid = shapely.contains_xy(outline, x, z) & (shapely.distance(points, outline.boundary) >= footprints)
    indices = np.flatnonzero(valid)
    bad = blocked.query(points[indices], predicate="dwithin", distance=footprints[indices])[0]
    valid[indices[bad]] = False
    if (footprint := grid.get("water_footprint")) is not None:
        valid &= shapely.distance(points, footprint) >= footprints
    return valid


def _add_supplemental_trees(emit_tree, surface, grid, outline, canopy, canopy_radii,
                            route_distance2, protected, outside_hamlet, rng, budget, conifer_share):
    if not budget:
        return {}, np.empty((0, 3))
    # Young trees can fill small openings between mature crowns. Sample each dry cell
    # twice because its baseline tree may occupy only one side of the opening.
    r, c = np.where(grid["mask"] & np.isin(surface.cover, [1, 3]) & ~grid["water"] & ~grid["road"])
    r, c = np.repeat(r, 2), np.repeat(c, 2)
    order = rng.permutation(len(r))
    r, c = r[order], c[order]
    x = surface.x0 + (c + rng.uniform(0.1, 0.9, len(r))) * surface.cell
    z = surface.z0 + (r + rng.uniform(0.1, 0.9, len(r))) * surface.cell
    coppice = surface.cover[r, c] == 3
    species_rolls = rng.random(len(r))
    conifer = ~coppice & (species_rolls < 0.25)
    sizes = rng.uniform(0.43, 0.66, len(r))
    heights = sizes * rng.uniform(1.05, 1.4, len(r)) * np.where(coppice, 0.67, 1)
    yaws = rng.uniform(-np.pi, np.pi, len(r))
    footprints = sizes * 4.7
    valid = _dry_crowns(surface, grid, outline, x, z, footprints)

    # Leave separation from existing crowns, especially around ancient trees.
    # Young crowns can share their outer fringes without packing the stems together.
    stems = shapely.STRtree(shapely.points(canopy))
    indices = np.flatnonzero(valid)
    search = canopy_radii.max() * 0.65 + footprints[indices] * 0.35
    query_points = shapely.points(x[indices], z[indices])
    point, neighbours = stems.query(query_points, predicate="dwithin", distance=np.maximum(search, 2.8))
    current = indices[point]
    opening = np.maximum(2.8, canopy_radii[neighbours] * 0.65 + footprints[current] * 0.35)
    distance = np.hypot(x[current] - canopy[neighbours, 0], z[current] - canopy[neighbours, 1])
    valid[current[distance < opening]] = False

    count = 0
    batches = defaultdict(list)
    planted = defaultdict(list)
    mixed_rolls = {}
    for i in np.flatnonzero(valid):
        radius = footprints[i]
        route2 = route_distance2(x[i], z[i])
        if route2 < (3.2 + radius) ** 2:
            continue
        if np.any(np.hypot(x[i] - protected[:, 0], z[i] - protected[:, 1]) < protected[:, 2] + radius):
            continue
        tile = 3.2
        ix, iz = int(np.floor(x[i] / tile)), int(np.floor(z[i] / tile))
        if any(np.hypot(x[i] - px, z[i] - pz) < tile
               for dx in (-1, 0, 1) for dz in (-1, 0, 1)
               for px, pz in planted.get((ix + dx, iz + dz), ())):
            continue
        planted[ix, iz].append((x[i], z[i]))
        family = "conifer" if conifer[i] else "broadleaf"
        name = "Coppice broadleaf" if coppice[i] else family.capitalize()
        lod = "lod1" if route2 <= 22 ** 2 else "cards"
        batches[name, family, lod].append((x[i], 0, z[i], yaws[i], sizes[i], heights[i], sizes[i]))
        if conifer_share != 25 and not coppice[i]:
            mixed_rolls[x[i], z[i]] = species_rolls[i]
        count += 1
        if count == budget:
            break

    placed = {}
    centers = []
    for key, placements in sorted(batches.items()):
        values = np.asarray(placements)
        values = values[outside_hamlet(values[:, 0], values[:, 2], 4.7 * values[:, 4])]
        if len(values):
            placed[key] = values
            centers.append(np.column_stack((values[:, [0, 2]], [
                _is_conifer(key[1], mixed_rolls.get((x, z)), conifer_share) for x, _, z, *_ in values
            ])))
    counts = _emit_nature_trees(emit_tree, surface, placed, mixed_rolls, conifer_share, prefix="Supplemental ")
    return counts, np.concatenate(centers) if centers else np.empty((0, 3))


def _add_shrubs(scene, surface, grid, outline, canopy, route_distance2, protected, outside_hamlet, rng, budget,
                *, radii, specimens, local_clearance=None, streamside_share=0, alders=(), water=None,
                bank_rng=None, streamside_patches=None, occupied_features=None):
    # Use one draw order independent of the requested cap. Keep the historical
    # scatter for older workflows and try multiple neighbours per new kit anchor.
    if radii is None:
        anchors = np.repeat(canopy, 3, axis=0)
        rng.shuffle(anchors)
    else:
        anchors = canopy[rng.permutation(len(canopy))[:1600]]
    angles = rng.uniform(-np.pi, np.pi, len(anchors))
    distances = rng.uniform(2.8, 7.5, len(anchors))
    centers = anchors + distances[:, None] * np.column_stack((np.cos(angles), np.sin(angles)))
    if radii is None:
        x, z = centers.T
        group_sizes = None
    else:
        attempts = 32
        angles = rng.uniform(-np.pi, np.pi, (len(centers), attempts))
        distances = SHRUB_PATCH_REACH * np.sqrt(rng.random(angles.shape))
        offsets = distances[..., None] * np.stack((np.cos(angles), np.sin(angles)), axis=-1)
        x, z = (centers[:, None, :] + offsets).reshape(-1, 2).T
        group_sizes = rng.integers(3, 7, len(centers))
    inland_count = len(x)
    inland_groups = len(centers)
    bank_roots = np.empty((0, 2))
    bank_members = None
    points = shapely.points(x, z)
    stems = shapely.STRtree(shapely.points(canopy))
    if radii is None:
        variants = rng.integers(len(BUSHES), size=len(anchors))
        assets = [BUSHES[variant] for variant in variants]
        habitats = None
    else:
        keys, habitats = shrub_habitat(surface, grid, stems, points, x, z, rng)
        assets = [(SHRUB_KIT, key, radii[key]) for key in keys]
    sizes = rng.uniform(0.7, 1.15, len(points))
    yaws = rng.uniform(-np.pi, np.pi, len(points))
    if bank_rng is not None:
        bank_roots, bank_centers, bank_members, bank_draws = streamside_candidates(alders, water, attempts, bank_rng)
        if len(bank_roots):
            centers = np.concatenate((centers, bank_centers))
            group_sizes = np.concatenate((group_sizes, bank_draws["groupSizes"]))
            bank_x, bank_z = bank_members.reshape(-1, 2).T
            bank_points = shapely.points(bank_x, bank_z)
            keys, bank_habitats = shrub_habitat(
                surface, grid, stems, bank_points, bank_x, bank_z, bank_rng, streamside=True,
                rolls=(bank_draws["speciesRolls"].ravel(), bank_draws["variants"].ravel()))
            habitats = np.concatenate((habitats, bank_habitats))
            assets.extend((SHRUB_KIT, key, radii[key]) for key in keys)
            sizes = np.concatenate((sizes, bank_draws["sizes"].ravel()))
            yaws = np.concatenate((yaws, bank_draws["yaws"].ravel()))
            x = np.concatenate((x, bank_x))
            z = np.concatenate((z, bank_z))
            points = np.concatenate((points, bank_points))
    footprints = sizes * np.asarray([radius for _, _, radius in assets])
    woodland_cover = (1, 3) if radii is None else (1, 3, 4)
    valid = _dry_crowns(surface, grid, outline, x, z, footprints, woodland_cover=woodland_cover)
    valid &= outside_hamlet(x, z, footprints)
    if streamside_share:
        if local_clearance is not None:
            valid &= local_clearance(x, z, footprints)
        for shape, _ in (occupied_features or {}).values():
            valid &= shapely.distance(points, shape) > footprints
        if len(bank_roots):
            bank = slice(inland_count, None)
            water_distance = shapely.distance(points[bank], water)
            alder_distance = np.linalg.norm(bank_members - bank_roots[:, None, :], axis=2).ravel()
            valid[bank] &= (water_distance >= footprints[bank]) & (water_distance <= SHRUB_WATER_REACH)
            valid[bank] &= alder_distance <= SHRUB_ALDER_REACH

    # A shrub should read as a mantle between tree stems, not overlap a trunk.
    indices = np.flatnonzero(valid)
    near_stem = stems.query(points[indices], predicate="dwithin", distance=footprints[indices] + 0.9)[0]
    valid[indices[near_stem]] = False

    reservations = np.column_stack((x, z, footprints))

    def eligible(i):
        px, pz, radius = reservations[i]
        return (route_distance2(px, pz) >= (3.2 + radius) ** 2 and
                not np.any(np.hypot(px - protected[:, 0], pz - protected[:, 1]) < protected[:, 2] + radius))

    def no_overlap(i, placed):
        px, pz, radius = reservations[i]
        others = reservations[placed]
        return not np.any(np.hypot(px - others[:, 0], pz - others[:, 1]) < radius + others[:, 2] + 0.8)

    placed = []

    def choose(groups, *, singles):
        if group_sizes is not None:
            # Start each pocket with room for at least three bushes. The next
            # member may compete with a pocket from the other habitat.
            accepted_centers = []
            for group in groups:
                if accepted_centers and np.any(np.linalg.norm(centers[accepted_centers] - centers[group], axis=1) < 12):
                    continue
                start = group * attempts
                kept = []
                for i in np.flatnonzero(valid[start:start + attempts]) + start:
                    if eligible(i) and no_overlap(i, placed) and no_overlap(i, kept):
                        kept.append(i)
                        if len(kept) == group_sizes[group]:
                            break
                if len(kept) >= 3:
                    accepted_centers.append(group)
                    for i in kept:
                        if no_overlap(i, placed):
                            placed.append(i)
                            yield group, i
        # A small or fragmented tract may only have room for individual bushes.
        if singles:
            for i in np.flatnonzero(valid[:inland_count]):
                if eligible(i) and no_overlap(i, placed):
                    placed.append(i)
                    yield -1 - i, i

    inland = choose(range(inland_groups), singles=True)
    bank = choose(range(inland_groups, len(centers)), singles=False)
    pockets = defaultdict(list)
    order = []
    bank_count = 0
    # The requested bank count advances with each prefix, regardless of the
    # final budget. If one habitat runs out, keep filling from the other.
    for total in range(1, budget + 1):
        first, fallback = (bank, inland) if bank_count < total * streamside_share // 100 else (inland, bank)
        member = next(first, None)
        if member is None:
            member = next(fallback, None)
        if member is None:
            break
        group, i = member
        pockets[group].append(i)
        order.append(i)
        bank_count += group >= inland_groups

    batches = defaultdict(list)
    inspected = set()
    counts = defaultdict(int)
    accepted = set()
    patch_metadata = {}
    for group, pocket in pockets.items():
        if not streamside_share and local_clearance is not None:
            pocket = np.asarray(pocket)
            pocket = pocket[local_clearance(x[pocket], z[pocket], footprints[pocket])]
        accepted.update(pocket)
        streamside_patch = group >= inland_groups and streamside_patches is not None
        if specimens is not None or streamside_patch:
            patch_positions = np.column_stack((x[pocket],
                surface.height_at(x[pocket], z[pocket]) - 0.06 * sizes[pocket], z[pocket])).tolist()
            if specimens is not None:
                patch_metadata.update((i, (position, patch_positions)) for i, position in zip(pocket, patch_positions))
            if streamside_patch:
                streamside_patches.append({"alder": bank_roots[group - inland_groups].tolist(),
                                           "positions": patch_positions})
    for i in order:
        if i not in accepted:
            continue
        radius = footprints[i]
        size = sizes[i]
        kit, key, _ = assets[i]
        name = f"Shrub margin {key}"
        if specimens is not None and (species := key.removeprefix(SHRUB_KIT + ".").rsplit("-", 1)[0]) not in inspected:
            inspected.add(species)
            path = f"scenery/{kit}/scenes/{key}/default.gltf"
            node = f"{name} / default"
            position, patch_positions = patch_metadata[i]
            yaw = float(yaws[i])
            scale = [float(size)] * 3
            scene.model(path, node, translation=position, rotation=[0, np.sin(yaw / 2), 0, np.cos(yaw / 2)], scale=scale)
            specimens.append({"species": species, "model": key, "path": path, "node": node,
                              "position": position, "yaw": yaw, "scale": scale,
                              "habitat": str(habitats[i]), "crownRadius": float(radius),
                              "patchPositions": patch_positions})
        else:
            batches[kit, key].append((x[i], 0, z[i], yaws[i], size, size, size))
        counts[name] += 1
    for (kit, key), placements in sorted(batches.items()):
        name = f"Shrub margin {key}"
        values = np.asarray(placements)
        values[:, 1] = surface.height_at(values[:, 0], values[:, 2]) - 0.06 * values[:, 4]
        scene.model_instances(f"scenery/{kit}/scenes/{key}/lod1.gltf", f"{name} / lod1", values)
    return dict(sorted(counts.items()))


def woodland_metadata(counts):
    """Report canopy and walk-through understory as separate populations."""
    trees = {name: count for name, count in counts.items() if not name.startswith(("Understory ", "Shrub margin ", "Forest floor "))}
    understory = {name: count for name, count in counts.items() if name.startswith("Understory ")}
    shrubs = {name.removeprefix("Shrub margin "): count for name, count in counts.items()
              if name.startswith("Shrub margin ")}
    result = {"treeInstances": sum(trees.values()), "treesByType": trees,
              "understoryInstances": sum(understory.values()), "understoryByType": understory}
    floor = {name.removeprefix("Forest floor "): count for name, count in counts.items()
             if name.startswith("Forest floor ")}
    if shrubs:
        result.update(shrubInstances=sum(shrubs.values()), shrubsByType=shrubs)
    if floor:
        result.update(forestFloorInstances=sum(floor.values()), forestFloorByType=floor)
    return result
