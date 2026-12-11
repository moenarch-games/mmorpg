"""Standalone r077 candidate scene. Coordinates and elevation are in atlas metres, Y up."""

from __future__ import annotations

from collections import Counter, defaultdict
from pathlib import Path

import hashlib
import json

import numpy as np
import shapely

from r077_glb import Geometry, Scene
from r077_canopy_cover import CanopyCover
from r077_ground_ecology import GroundEcology
from r077_parameters import DEFAULT_HAYSTACKS, DEFAULT_LONGHOUSE_LENGTH, DEFAULT_MEADOW_BUDGET, DEFAULT_MEADOW_SIZE, DEFAULT_MOWN_PERCENT
from r077_surface import Surface
from r077_tracks import TRACK_HALF_WIDTH, sample_hermite, track_taper
from r077_shrubs import woodland_bush_radii
from r077_woodland import grown_tree_descriptor, old_growth_radii, scatter_woodland, woodland_metadata
from r077_riparian import alder_extents
from r077_conifers import conifer_descriptor


def ring_faces(sides, rings):
    faces = []
    last_ring = 1 + (rings - 1) * sides
    for i in range(sides):
        j = (i + 1) % sides
        faces.append((0, 1 + i, 1 + j))
        for start in range(1, last_ring, sides):
            a, b = start + i, start + j
            faces.extend(((a, a + sides, b), (b, a + sides, b + sides)))
        faces.append((last_ring + i, last_ring + sides, last_ring + j))
    return faces


def local_to_world(site, points):
    points = np.asarray(points)
    x, z = points[..., 0], points[..., 1]
    yaw = site["yaw"]
    cosine, sine = np.cos(yaw), np.sin(yaw)
    return np.stack((site["x"] + x * cosine + z * sine,
                     site["z"] - x * sine + z * cosine), axis=-1)


def path_samples(path, step):
    points = np.asarray(path, dtype=float).reshape(-1, 2)
    if len(points) < 2:
        return np.empty((0, 2))
    lengths = np.linalg.norm(np.diff(points, axis=0), axis=1)
    # Preserve the routed curve and every waypoint. Subdivide only long spans to drape the terrain.
    sampled = [points[0]]
    for a, b, length in zip(points[:-1], points[1:], lengths):
        if length == 0:
            continue
        segments = int(np.ceil(length / step))
        sampled.extend(a + ((b - a) * (i / segments)) for i in range(1, segments))
        sampled.append(b)
    return np.asarray(sampled)



def add_tracks(scene, surface, lanes, connections):
    tracks = Geometry()
    density_samples = []
    portals = {(connection["x"], connection["z"]) for connection in connections
               if connection["kind"] == "greyhaven-boundary"}
    section = np.array([-2.2, -1.45, -1.23, -0.71, 0, 0.71, 1.23, 1.45, 2.2])
    cross_section = section * (TRACK_HALF_WIDTH / (1.10 * section[-1]))
    palette = np.array([[0.39, 0.42, 0.28], [0.46, 0.43, 0.32], [0.59, 0.51, 0.38],
                        [0.55, 0.47, 0.34], [0.46, 0.47, 0.32], [0.55, 0.47, 0.34],
                        [0.59, 0.51, 0.38], [0.46, 0.43, 0.32], [0.39, 0.42, 0.28]])
    opacity = []
    lines = [shapely.LineString(lane) if len(lane) >= 2 else None for lane in lanes]
    for index, lane in enumerate(lanes):
        points = path_samples(lane, 1.25)
        if len(points) < 2:
            continue
        density_samples.extend(points)
        station = np.r_[0, np.cumsum(np.linalg.norm(np.diff(points, axis=0), axis=1))]
        fade = np.ones(len(points))
        for endpoint, distance in ((points[0], station), (points[-1], station[-1] - station)):
            if tuple(endpoint) in portals:
                continue
            if any(line is not None and line.distance(shapely.Point(endpoint)) < 0.05
                   for other, line in enumerate(lines) if other != index):
                continue
            fade *= np.clip(distance / 3, 0, 1)
        opacity.extend((fade[:, None] * [0, 0.61, 0.93, 1, 1, 1, 0.93, 0.61, 0]).ravel())
        direction = np.gradient(points, axis=0)
        norm = np.linalg.norm(direction, axis=1)
        right = direction[:, [1, 0]] * [1, -1] / np.maximum(norm, 1e-8)[:, None]
        spread = 1 + 0.10 * np.cos(points[:, 0] / 12 + points[:, 1] / 15)
        spread *= track_taper(points, portals)
        rows = points[:, None, :] + (right * spread[:, None])[:, None, :] * cross_section[None, :, None]
        x, z = rows.transpose(2, 0, 1)
        y = surface.height_at(x, z) + 0.11
        indices = np.arange(x.size).reshape(x.shape)
        a, b, c, d = indices[:-1, :-1], indices[1:, :-1], indices[1:, 1:], indices[:-1, 1:]
        faces = np.stack((np.stack((a, c, d), -1), np.stack((a, b, c), -1)), -2).reshape(-1, 3)
        rows = rows.reshape(-1, 2)
        edge_a = rows[faces[:, 1]] - rows[faces[:, 0]]
        edge_b = rows[faces[:, 2]] - rows[faces[:, 0]]
        winding = edge_a[:, 1] * edge_b[:, 0] - edge_a[:, 0] * edge_b[:, 1]
        turned = winding < 0
        faces[turned] = faces[turned, ::-1]
        faces = faces[np.abs(winding) > 1e-8]
        grain = 0.020 * np.sin(points[:, 0] / 4.6 + points[:, 1] / 5.3)
        tint = 1 - (1 - palette - grain[:, None, None]) * 0.50
        tracks.add(np.stack((x, y, z), -1).reshape(-1, 3), faces, tint.reshape(-1, 3))
    scene.node("Rutted haul tracks", tracks.mesh(scene, "Rutted haul tracks", alpha=np.asarray(opacity)),
               extras={"terrainOverlay": True})
    return density_samples


def quarry_beds(site, surface, roads, batches, rng, *, excavated=False):
    """Expose the kit's level limestone beds across the uphill edge of the excavation."""
    radius = site["radius"]
    trace = np.array([[-0.66, -0.02], [-0.62, -0.34], [-0.31, -0.58], [0.03, -0.63],
                      [0.32, -0.54], [0.55, -0.40], [0.67, -0.18]]) * radius
    trace = sample_hermite(trace, np.arange(len(trace), dtype=float), {}, step=0.6)
    station = np.r_[0, np.cumsum(np.linalg.norm(np.diff(trace, axis=0), axis=1))]
    occupied = []
    fitted = {
        1: (-0.38, -0.81, "ledge"), 3: (-0.02, -0.83, "outcrop-2"), 4: (0.37, -0.82, "ledge"),
        7: (-0.36, -1.42, "outcrop-2"), 9: (0.02, -1.44, "ledge"), 11: (0.37, -1.42, "outcrop-2"),
    }
    # The scanned outcrops include detached scree in their bounding boxes.
    # Overlap the solid portions so the cut reads as a continuous rock bed.
    for i, along in enumerate(np.arange(2.5, station[-1] - 1, 4.35)):
        k = min(np.searchsorted(station, along), len(trace) - 2)
        lx, lz = trace[k]
        dx, dz = trace[k + 1] - trace[k - 1]
        prop = ("ledge", "outcrop-2", "outcrop-1", "ledge")[i % 4]
        scale = rng.uniform(0.90, 1.08)
        if excavated:
            # Keep the random stream shared with the existing cart and works
            # dressing. A few buried fragments mark the feet of the real cuts.
            if i not in fitted:
                continue
            lx, lz, prop = fitted[i]
            lx, lz = lx * radius, lz * radius
            dx, dz = 1, np.clip(lx / radius, -0.4, 0.4) * 0.45
            scale *= 0.82
        # Actual LOD0 bounds, including the offset of the mesh origin.
        extent = {"ledge": 6.9, "outcrop-2": 5.7, "outcrop-1": 7.6}[prop] * scale
        x, y, z, yaw, *_ = site_placement(site, surface, lx, lz, np.arctan2(-dz, dx))
        if ((not excavated and np.hypot(lx, lz) + extent > radius) or
                roads.distance(shapely.Point(x, z)) < TRACK_HALF_WIDTH + extent + 0.15):
            continue
        if excavated:
            probe = scale * np.array([[0, 0], [1.5, 0], [-1.5, 0], [0, 1], [0, -1]])
            probe = local_to_world(site, probe + [lx, lz])
            y = float(np.min(surface.height_at(*probe.T)))
        batches["limestone-rocks.kit", prop].append((x, y - 0.15, z, yaw, scale, scale, scale))
        occupied.append((x, z, extent))
    return occupied


def site_placement(site, surface, local_x, local_z, yaw=0, size=(1, 1, 1)):
    x, z = local_to_world(site, (local_x, local_z))
    return x, float(surface.height_at(x, z)), z, site["yaw"] + yaw, *size


def charcoal_clamp(shape, surface, x, z, size, colour, rng):
    # One low dome with a flared base, shaped like the earthen covering of a charcoal pile.
    sides = 24
    angles = np.arange(sides) * (2 * np.pi / sides)
    phase = rng.uniform(0, 2 * np.pi)
    outline = 1 + 0.08 * np.sin(3 * angles + phase) + 0.05 * np.cos(2 * angles - phase)
    profile = ((3.48, -0.17), (3.30, 0.08), (2.99, 0.36), (2.65, 0.70),
               (2.19, 1.13), (1.61, 1.53), (0.88, 1.79), (0.36, 1.88))
    height = float(surface.height_at(x, z))
    points = [(x, height - 0.23, z)]
    for radius, rise in profile:
        xs = x + radius * size * np.cos(angles) * outline
        zs = z + radius * size * np.sin(angles) * outline * 0.93
        ground = surface.height_at(xs, zs)
        ys = ground + size * (rise + 0.04 * np.sin(angles * 3 + phase) * radius)
        points.extend(np.c_[xs, ys, zs])
    points.append((x, height + 1.9 * size, z))
    points = np.asarray(points)
    pigment = np.asarray(colour) * rng.uniform(0.93, 1.08, (len(points), 1))
    shape.add(points, ring_faces(sides, len(profile)), pigment)


def add_sites(scene, surface, sites, rng, lanes=(), *, cut_quarries=()):
    mounds = Geometry()
    batches = defaultdict(list)
    roads = shapely.MultiLineString(lanes)
    for site in sites:
        radius = site["radius"]
        quarry = site["kind"] == "quarry"
        occupied = []

        def place(kit, prop, lx, lz, yaw, scale, radial_extent):
            x, y, z, azimuth, *_ = site_placement(site, surface, lx, lz, yaw)
            extent = radial_extent * max(scale[0], scale[2])
            if (np.hypot(lx, lz) + extent > radius or
                    (not roads.is_empty and roads.distance(shapely.Point(x, z)) < TRACK_HALF_WIDTH + extent + 0.15) or
                    any(np.hypot(x - ox, z - oz) < extent + spacing for ox, oz, spacing in occupied)):
                return
            occupied.append((x, z, extent))
            batches[kit, prop].append((x, y, z, azimuth, *scale))

        if quarry:
            occupied.extend(quarry_beds(site, surface, roads, batches, rng, excavated=site["id"] in cut_quarries))
            place("settlement.props", "wheelbarrow", 6.7, -3.4, 0.2, (1, 1, 1), 1.1)
            place("settlement.props", "cart", -8.0, 7.8, -0.22, (1, 1, 1), 2.4)
            for i in range(18):
                side = -1 if i < 9 else 1
                lx = side * radius * rng.uniform(0.34, 0.64)
                lz = radius * rng.uniform(-0.24, 0.32)
                size = rng.uniform(0.26, 0.76)
                entry = "scree-2" if i % 3 == 0 else "block-3"
                place("limestone-rocks.kit", entry, lx, lz, rng.uniform(-np.pi, np.pi),
                      (size, size, size), 2.65 if entry == "scree-2" else 1.87)
            continue
        for i, (lx, lz, size) in enumerate(((-4.3, -1.7, 1), (2.9, -4.7, 0.84))):
            x, z = local_to_world(site, (lx, lz))
            colour = (0.26, 0.24, 0.19) if i == 0 else (0.37, 0.32, 0.24)
            charcoal_clamp(mounds, surface, x, z, size, colour, rng)
            occupied.append((x, z, 3.9 * size))
        place("settlement.props", "stall-awning", 5.9, 3.8, -0.16, (1.12, 1.12, 1.20), 1.75)
        place("settlement.props", "firewood", 7.5, 0.0, 0.25, (1.04, 1, 1.15), 1.08)
        place("settlement.props", "log-stack", 9.0, 1.8, 1.27, (1.45, 1.25, 1.45), 0.69)
        place("settlement.props", "crate-stack", 11.0, 3.6, 0.2, (0.83, 0.83, 0.83), 1.32)
    for (kit, prop), placements in sorted(batches.items()):
        scene.model_instances(f"scenery/{kit}/scenes/{kit}.{prop}/default.gltf", f"Workings / {prop}", placements)
    scene.node("Earth-covered charcoal clamps", mounds.mesh(scene, "Earth-covered charcoal clamps"))


def _fit_settlement(grid, land, surface, hamlet_size, house_settings, garden_beds, meadow_settings):
    """Evaluate the requested facilities before committing to a roadside layout."""
    from r077_garden import GardenFitError, place_garden
    from r077_hamlet import hamlet_plans
    from r077_meadow import MeadowFitError, place_meadow

    plans = hamlet_plans(grid, land, surface, hamlet_size, **house_settings) if hamlet_size else (None,)
    first_rejection = None
    for hamlet in plans:
        try:
            garden = place_garden(grid, land, surface, hamlet, garden_beds) if garden_beds is not None else None
            meadow = place_meadow(grid, land, surface, hamlet, garden, **meadow_settings) if meadow_settings else None
        except (GardenFitError, MeadowFitError) as error:
            if first_rejection is None:
                first_rejection = error
            continue
        return hamlet, garden, meadow
    raise ValueError(f"No roadside layout fits all selected facilities. {first_rejection}") from first_rejection


def build_scene(grid, land, seed, out, public, asset_tooling, *, meadow_budget=DEFAULT_MEADOW_BUDGET, water_bed_depth=0.0,
                hamlet_size=0, shrub_budget=0, streamside_shrub_share=0, woodland_density=100,
                house_form="mixed", house_seed=1402, house_roof="family", house_attachment="none", house_entry="flush",
                longhouse_length=DEFAULT_LONGHOUSE_LENGTH,
                house_floor="earth", house_foundation="stock", furnish_houses=False, house_hearth=False,
                workroom_use="empty", furniture_seed=0, enable_grown_trees=False,
                fenced_yards=True, include_tower=True, include_hut=True,
                grass_profile=None, conifer_share=25, conifer_budget=0, broadleaf_budget=0, grown_woodland_cover=0,
                stand_variation=0, alder_cover=0,
                old_growth_detail_reach=0, fern_density=100, forest_floor_budget=0, enable_grown_shrubs=False,
                kitchen_garden=False, garden_beds=4, garden_bed_source="published", hay_meadow=False,
                haystacks=DEFAULT_HAYSTACKS, meadow_size=DEFAULT_MEADOW_SIZE, mown_percent=DEFAULT_MOWN_PERCENT,
                haystack_source="published", settlement_tree_budget=0):
    """Export independently viewable GLB and counts from a candidate raster and site plan."""
    out = Path(out)
    out.mkdir(parents=True, exist_ok=True)
    scene = Scene()
    sites = land["sites"]
    surface = Surface(grid, land["cover"], ground_sites=sites)
    district = land["district"]
    town, cave = district["town"], district["cave"]
    floors = []
    if kitchen_garden and not hamlet_size:
        raise ValueError("The kitchen garden needs at least one fitted hamlet house")
    from r077_garden import add_garden, garden_clearances
    from r077_hamlet import add_hamlet
    from r077_meadow import add_meadow, meadow_clearances

    house_settings = {"public": public, "asset_tooling": asset_tooling, "house_form": house_form, "house_roof": house_roof,
                      "longhouse_length": longhouse_length,
                      "house_seed": house_seed, "house_attachment": house_attachment, "house_entry": house_entry,
                      "house_floor": house_floor, "house_foundation": house_foundation,
                      "furnish_houses": furnish_houses, "house_hearth": house_hearth, "furniture_seed": furniture_seed,
                      "workroom_use": workroom_use,
                      "fenced_yards": fenced_yards, "include_tower": include_tower,
                      "include_hut": include_hut}
    hamlet, garden, meadow = _fit_settlement(
        grid, land, surface, hamlet_size, house_settings,
        garden_beds if kitchen_garden else None,
        {"scale": meadow_size, "count": haystacks} if hay_meadow else None,
    )
    hamlet_paths, hamlet_clearings = [], []
    if hamlet:
        hamlet_paths, hamlet_clearings = hamlet["paths"], hamlet["clearings"]
        floors = [item["floor"] for item in hamlet["structures"] if "floor" in item]
    if garden:
        hamlet_paths = [*hamlet_paths, garden["path"]]
        hamlet_clearings = [*hamlet_clearings, *garden_clearances(garden)]
    wooded_paths, wooded_clearings = hamlet_paths, hamlet_clearings
    meadow_reservation = None
    if meadow:
        meadow["mownPercent"] = mown_percent
        meadow_reservation = shapely.union_all([shapely.Polygon(meadow["footprint"]).buffer(.6),
                                                shapely.LineString(np.asarray(meadow["path"])[:, [0, 2]]).buffer(1.35)])
        wooded_paths = [*wooded_paths, meadow["path"]]
        wooded_clearings = [*wooded_clearings, *meadow_clearances(meadow)]
    hillsides_enabled = grass_profile is not None and grass_profile.hillside_cover > 0 and grass_profile.density > 0
    ground_ecology = grass_profile.ground_ecology if grass_profile is not None else 0
    bed = {}
    terrain_options = {"floors": floors, "water_bed_depth": water_bed_depth, "water_bed_report": bed}
    if not (hillsides_enabled or ground_ecology):
        terrain_triangles = surface.add_terrain(scene, grid, [cave["terrainCutout"]], **terrain_options)
    lane_samples = add_tracks(scene, surface, land["lanes"], land["connections"])
    if len(lane_samples):
        scene.terrain_material("Rutted haul tracks", "path")
    site_seed, wood_seed, kit_seed = np.random.SeedSequence(seed).spawn(3)
    add_sites(scene, surface, sites, np.random.default_rng(site_seed), land["lanes"],
              cut_quarries=grid.get("cut_quarries", ()))
    from r077_town import add_town
    from r077_cave import add_cave
    from r077_residents import add_residents

    add_town(scene, surface, town)
    hill = add_cave(scene, surface, cave)
    add_residents(scene, district["residents"])
    if hamlet:
        add_hamlet(scene, surface, hamlet)
    if garden:
        add_garden(scene, surface, garden, garden_bed_source)
    if meadow:
        add_meadow(scene, surface, meadow, haystack_source)
    walks = [line for line in [*town["streets"], cave["path"], cave.get("summitPath", [])] if line]
    for line in walks:
        lane_samples.extend(path_samples(np.asarray(line)[:, [0, 2]], 1.0))
    hamlet_paths_xz = [np.asarray(path)[:, [0, 2]] for path in hamlet_paths]
    shrub_radii = woodland_bush_radii(public) if enable_grown_shrubs else None
    shrub_specimens = [] if enable_grown_shrubs else None
    streamside_shrub_patches = [] if streamside_shrub_share else None
    grown_trees = []
    grown_conifers = []
    old_growth_detail = {}
    leafy_crown_radii = old_growth_radii(public) if old_growth_detail_reach else None
    conifer_specimens = conifer_descriptor(public) if conifer_budget else None
    floor_specimens = []
    floor_bounds = None
    grass_needs_canopy = grass_profile and grass_profile.density and (
        grass_profile.woodland_cover or grass_profile.hillside_cover
    )
    crown_batches = [] if grass_needs_canopy or ground_ecology else None
    if forest_floor_budget:
        from r077_forest_floor import forest_floor_bounds

        floor_bounds = forest_floor_bounds(public)
    settlement_features = {}
    if alder_cover or ((settlement_tree_budget or broadleaf_budget or grown_woodland_cover) and enable_grown_trees):
        def paths_footprints(paths, width):
            return [shapely.LineString(np.asarray(path)[:, [0, 2]]).buffer(width) for path in paths]

        if hamlet:
            plots = [shapely.Polygon(item["footprint"]).buffer(0.8)
                     for item in [*hamlet["structures"], *hamlet["fences"]]]
            settlement_features["hamlet"] = (shapely.union_all([*plots, *paths_footprints(hamlet["paths"], 1.5)]),
                                             shapely.Point(np.asarray(hamlet["connection"])[[0, 2]]))
        if garden:
            plot = shapely.Polygon(garden["footprint"]).buffer(0.6)
            settlement_features["kitchenGarden"] = (shapely.union_all([plot, *paths_footprints([garden["path"]], 1.5)]),
                                                    shapely.Point(np.asarray(garden["gate"])[[0, 2]]))
        if meadow:
            settlement_features["hayMeadow"] = (meadow_reservation, shapely.Point(np.asarray(meadow["gate"])[[0, 2]]))
    grown_radius, grown_specimens = grown_tree_descriptor(public) if enable_grown_trees else (0, {})
    stand_summary = {}
    alders = []
    trees = scatter_woodland(scene, surface, grid, sites, lane_samples, np.random.default_rng(wood_seed),
                             [*town["clearings"], *cave["clearings"]],
                             woodland_density=woodland_density, shrub_budget=shrub_budget,
                             conifer_share=conifer_share, fern_density=fern_density,
                             extra_clearings=hamlet_clearings, meadow_reservation=meadow_reservation,
                             extra_paths=hamlet_paths_xz, grown_trees=grown_trees if enable_grown_trees else None,
                             grown_radius=grown_radius, grown_specimens=grown_specimens,
                             shrub_radii=shrub_radii, shrub_specimens=shrub_specimens,
                             streamside_shrub_share=streamside_shrub_share, streamside_shrub_patches=streamside_shrub_patches,
                             settlement_features=settlement_features, settlement_tree_budget=settlement_tree_budget,
                             conifer_specimens=conifer_specimens, conifer_budget=conifer_budget, grown_conifers=grown_conifers,
                             broadleaf_budget=broadleaf_budget, grown_woodland_cover=grown_woodland_cover,
                             old_growth_detail_reach=old_growth_detail_reach, leafy_crown_radii=leafy_crown_radii,
                             old_growth_detail=old_growth_detail,
                             forest_floor_budget=forest_floor_budget, forest_floor_bounds=floor_bounds,
                             forest_floor_specimens=floor_specimens, crown_batches=crown_batches,
                             stand_variation=stand_variation, stand_summary=stand_summary,
                             alder_cover=alder_cover, alder_models=alder_extents(public) if alder_cover else None,
                             alder_specimens=alders)
    from r077_kit import add_hill_scrub, add_kit
    scatter = add_kit(scene, surface, grid, land, kit_seed, extra_clearings=wooded_clearings, extra_paths=wooded_paths)
    hillside = add_hill_scrub(scene, hill, cave, kit_seed.spawn(1)[0])
    from r077_verges import add_verges
    canopy = CanopyCover.from_woodland(public, crown_batches) if crown_batches is not None else None
    verges, field, grass, hillside_ground = add_verges(
        scene, surface, grid, land, seed, budget=meadow_budget, profile=grass_profile, public=public,
        extra_clearings=hamlet_clearings, extra_paths=hamlet_paths_xz, meadow=meadow, canopy=canopy,
    )
    if hillsides_enabled or ground_ecology:
        # Assemble the distant grass surface from the same fitted sources as the blades.
        ecology = None
        if ground_ecology:
            exclusions = [shapely.LineString(lane).buffer(TRACK_HALF_WIDTH) for lane in land["lanes"]]
            paths = [np.asarray(walk)[:, [0, 2]] for walk in walks] + hamlet_paths_xz
            exclusions.extend(shapely.LineString(path).buffer(1.5) for path in paths)
            exclusions.extend(shapely.Point(x, z).buffer(radius)
                              for x, z, radius in [*town["clearings"], *cave["clearings"], *hamlet_clearings])
            if meadow_reservation is not None:
                # The meadow supplies its own mown and standing surface treatments.
                exclusions.append(meadow_reservation)
            ecology = GroundEcology(surface, grid, canopy, exclusions, seed, ground_ecology / 100)
        terrain_triangles = surface.add_terrain(scene, grid, [cave["terrainCutout"]],
                                               hillside_ground=hillside_ground, ecology=ecology, **terrain_options)
    (out / "grass-field.json").write_text(json.dumps(field, separators=(",", ":"), allow_nan=False) + "\n")
    kit = scene.compose(out / "region.glb", public, asset_tooling)
    clips = {}
    for sex in ("male", "female"):
        family = f"humanoid.ranger.{sex}"
        bundle = public / "characters" / family
        index = json.loads((bundle / f"humanoid-ranger-{sex}.index.json").read_text())
        base = next(clip for clip in index["clips"]["families"] if clip["family"] == "base")
        path = bundle / base["file"]
        data = path.read_bytes()
        if len(data) != base["bytes"]:
            raise ValueError(f"Base animation file disagrees with {family} release index")
        clips[sex] = {"path": path.relative_to(public).as_posix(), "sha256": hashlib.sha256(data).hexdigest()}
    return {
        "terrainTriangles": terrain_triangles,
        **({"waterBed": bed} if bed else {}),
        "greyhavenKit": kit,
        "quarryScatter": scatter,
        "hillScatter": hillside,
        "vergePatchesByAsset": verges,
        "grassSamplesBySpecies": grass,
        "grassFieldTiles": len(field["tiles"]),
        "residentClips": clips,
        **woodland_metadata(trees),
        "grownTrees": grown_trees,
        **({"woodlandStands": stand_summary} if stand_variation else {}),
        **({"riparianAlders": alders} if alder_cover else {}),
        **({"grownWoodlandByLod": dict(Counter(tree["woodlandLod"] for tree in grown_trees if "woodlandLod" in tree))}
           if grown_woodland_cover else {}),
        **({"grownConifers": grown_conifers} if conifer_budget else {}),
        **({"oldGrowthDetailBySpecies": old_growth_detail} if old_growth_detail_reach else {}),
        **({"forestFloorPlacements": floor_specimens} if forest_floor_budget else {}),
        **({"woodlandShrubs": shrub_specimens, "woodlandShrubRadii": shrub_radii} if enable_grown_shrubs else {}),
        **({"streamsideShrubPatches": streamside_shrub_patches} if streamside_shrub_share else {}),
        "quarries": sum(site["kind"] == "quarry" for site in sites),
        "charcoalWorkings": sum(site["kind"] == "charcoal" for site in sites),
        "meshPrototypes": kit["meshes"],
        "nodes": kit["nodes"],
        **({"hamlet": hamlet} if hamlet is not None else {}),
        **({"kitchenGarden": garden} if garden is not None else {}),
        **({"hayMeadow": meadow} if meadow is not None else {}),
        **({"meadowSamplesBySpecies": field["meadowSamplesBySpecies"]} if "meadowSamplesBySpecies" in field else {}),
        **({"woodlandSamplesBySpecies": field["woodlandSamplesBySpecies"]} if "woodlandSamplesBySpecies" in field else {}),
        **({"hillsideSamplesBySpecies": field["hillsideSamplesBySpecies"]} if "hillsideSamplesBySpecies" in field else {}),
    }
