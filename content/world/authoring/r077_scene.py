"""Standalone r077 candidate scene. Coordinates and elevation are in atlas metres, Y up."""

from __future__ import annotations

from collections import defaultdict
from pathlib import Path

import hashlib
import json

import numpy as np
import shapely

from r077_glb import Geometry, Scene
from r077_surface import GROUND, Surface
from r077_tracks import TRACK_HALF_WIDTH, sample_hermite, track_taper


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
    for lane in lanes:
        points = path_samples(lane, 1.25)
        if len(points) < 2:
            continue
        density_samples.extend(points)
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
    scene.node("Rutted haul tracks", tracks.mesh(scene, "Rutted haul tracks"))
    return density_samples


def quarry_outline(points):
    controls = np.asarray(points, dtype=float)
    return sample_hermite(controls, np.arange(len(controls), dtype=float), {}, step=1.4)


def rock_face(shape, site, surface, outline, rise, rng):
    # The shelves follow one continuous outline. The rows retain faceted, worked faces.
    coordinates = quarry_outline(outline)
    along = np.gradient(coordinates, axis=0)
    normal = along[:, [1, 0]] * [1, -1] / np.linalg.norm(along, axis=1)[:, None]
    distance = np.r_[0, np.cumsum(np.linalg.norm(np.diff(coordinates, axis=0), axis=1))]
    extent = np.minimum(distance, distance[-1] - distance)
    taper = 0.15 + 0.85 * np.clip(extent / 6.5, 0, 1)
    breaks = 0.21 * np.sin(distance / 1.7) + rng.uniform(-0.15, 0.15, len(distance))
    rows = []
    for shift, gain in ((-0.18, -0.4), (0, 0.4), (0.46, 0.49), (0.70, 0.81), (1.21, 1.0), (3.4, -0.24)):
        xz = local_to_world(site, coordinates + normal * (shift + breaks)[:, None])
        ground = surface.height_at(xz[:, 0], xz[:, 1])
        y = ground + rise * gain * taper * rng.uniform(0.91, 1.07, len(distance))
        rows.append(np.c_[xz[:, 0], y, xz[:, 1]])
    for band, (low, high) in enumerate(zip(rows[:-1], rows[1:])):
        for i in range(len(distance) - 1):
            shade = rng.uniform(0.84, 1.11) * (0.78 if band in (1, 3) else 1)
            stone = shade * np.array([0.67, 0.61, 0.53])
            shape.quad([high[i], low[i], low[i + 1], high[i + 1]], stone)


def site_placement(site, surface, local_x, local_z, yaw=0, size=(1, 1, 1)):
    x, z = local_to_world(site, (local_x, local_z))
    return x, float(surface.height_at(x, z)), z, site["yaw"] + yaw, *size


def disturbed_ground(shape, surface, x, z, radius, colour, rng):
    sides = 12
    angles = np.arange(sides) * (2 * np.pi / sides)
    phase = rng.uniform(0, 2 * np.pi)
    distance = radius * (1 + 0.23 * np.sin(2 * angles + phase) + 0.12 * np.cos(3 * angles + phase))
    xs = np.r_[x, x + np.cos(angles) * distance]
    zs = np.r_[z, z + np.sin(angles) * distance]
    ys = surface.height_at(xs, zs) + 0.05
    triangles = [(0, (i + 1) % sides + 1, i + 1) for i in range(sides)]
    r, c, _, _ = surface.cell_position(x, z)
    base = GROUND[surface.cover[r, c]]
    tint = np.vstack([np.asarray(colour), np.tile((base * 0.55 + np.asarray(colour) * 0.45), (sides, 1))])
    shape.add(np.c_[xs, ys, zs], triangles, tint)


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


def add_sites(scene, surface, sites, rng, lanes=()):
    ground = Geometry()
    faces = Geometry()
    mounds = Geometry()
    batches = defaultdict(list)
    roads = shapely.MultiLineString(lanes)
    for site in sites:
        radius = site["radius"]
        quarry = site["kind"] == "quarry"
        soil = (0.63, 0.56, 0.45) if quarry else (0.33, 0.28, 0.21)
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

        for _ in range(70 if quarry else 46):
            spread = rng.uniform((-0.57, -0.57), (0.57, 0.43)) * radius
            if abs(spread[0]) < 2.8 and spread[1] > 0:
                continue
            x, z = local_to_world(site, spread)
            disturbed_ground(ground, surface, x, z, rng.uniform(0.13, 1.41), soil, rng)
        if quarry:
            wall = [(-0.55, -0.09), (-0.53, -0.38), (-0.35, -0.58),
                    (-0.12, -0.64), (0.14, -0.66), (0.41, -0.54), (0.55, -0.32)]
            for scale, rise in ((1.0, 2.45), (1.24, 2.1)):
                rock_face(faces, site, surface, np.asarray(wall) * radius * scale, rise, rng)
            place("settlement.props", "wheelbarrow", 6.7, -3.4, 0.2, (1, 1, 1), 1.1)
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
    scene.node("Working-floor gravel and charcoal", ground.mesh(scene, "Working-floor gravel and charcoal"))
    scene.node("Hewn quarry benches", faces.mesh(scene, "Hewn quarry benches"))
    scene.node("Earth-covered charcoal clamps", mounds.mesh(scene, "Earth-covered charcoal clamps"))


def scatter_woodland(scene, surface, grid, sites, lane_samples, rng, clearings=(), *, understory=True):
    """Place the production nature trees, with foliage cards near the walkable paths."""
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
        family = "conifer" if cover[i] == 1 and rng.random() < 0.25 else "broadleaf"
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
        # including their root translations. It also covers their tighter LOD2s.
        footprint = 4.7 * size
        distance2 = route_distance2(x[i], z[i])
        if distance2 < (footprint + 3.2) ** 2:
            continue
        if np.any(np.hypot(x[i] - protected[:, 0], z[i] - protected[:, 1]) < protected[:, 2] + footprint):
            continue
        lod = "lod1" if distance2 <= 22 ** 2 else "lod2"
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
    counts = defaultdict(int)
    for (name, family, lod), placements in sorted(batches.items()):
        values = np.asarray(placements)
        values[:, 1] = surface.height_at(values[:, 0], values[:, 2])
        key = f"greyhaven.nature.tree.{family}"
        scene.model_instances(f"scenery/greyhaven.nature/scenes/{key}/{lod}.gltf", f"{name} / {lod}", values)
        counts[name] += len(values)
    for species, placements in sorted(old_batches.items()):
        values = np.asarray(placements)
        values[:, 1] = surface.height_at(values[:, 0], values[:, 2])
        scene.model_instances(f"scenery/greyhaven-old-growth.kit/scenes/greyhaven-old-growth.kit.{species}/lod2.gltf",
                              f"Old-growth {species} / lod2", values)
        counts[f"Old-growth {species}"] += len(values)

    if understory:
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
        for species, placements in sorted(detail.items()):
            scene.model_instances(f"scenery/greyhaven-old-growth.kit/scenes/greyhaven-old-growth.kit.{species}/lod1.gltf",
                                  f"Understory {species} / lod1", np.asarray(placements))
            counts[f"Understory {species}"] += len(placements)
    return dict(counts)


def woodland_metadata(counts):
    """Report canopy and walk-through understory as separate populations."""
    trees = {name: count for name, count in counts.items() if not name.startswith("Understory ")}
    understory = {name: count for name, count in counts.items() if name.startswith("Understory ")}
    return {"treeInstances": sum(trees.values()), "treesByType": trees,
            "understoryInstances": sum(understory.values()), "understoryByType": understory}


def build_scene(grid, land, seed, out, public, asset_tooling):
    """Export independently viewable GLB and counts from a candidate raster and site plan."""
    out = Path(out)
    out.mkdir(parents=True, exist_ok=True)
    scene = Scene()
    sites = land["sites"]
    surface = Surface(grid, land["cover"])
    terrain_triangles = surface.add_terrain(scene, grid, [land["district"]["cave"]["terrainCutout"]])
    lane_samples = add_tracks(scene, surface, land["lanes"], land["connections"])
    scene.terrain_material("Atlas relief", "forest")
    if len(lane_samples):
        scene.terrain_material("Rutted haul tracks", "path")
    site_seed, wood_seed, kit_seed = np.random.SeedSequence(seed).spawn(3)
    add_sites(scene, surface, sites, np.random.default_rng(site_seed), land["lanes"])
    from r077_town import add_town
    from r077_cave import add_cave
    from r077_residents import add_residents

    district = land["district"]
    town, cave = district["town"], district["cave"]
    add_town(scene, surface, town)
    add_cave(scene, surface, cave)
    add_residents(scene, district["residents"])
    for line in [*town["streets"], cave["path"], cave.get("summitPath", [])]:
        if line:
            lane_samples.extend(path_samples(np.asarray(line)[:, [0, 2]], 1.0))
    trees = scatter_woodland(scene, surface, grid, sites, lane_samples, np.random.default_rng(wood_seed),
                             [*town["clearings"], *cave["clearings"]])
    from r077_kit import add_kit
    scatter = add_kit(scene, surface, grid, land, kit_seed)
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
        "greyhavenKit": kit,
        "quarryScatter": scatter,
        "residentClips": clips,
        **woodland_metadata(trees),
        "quarries": sum(site["kind"] == "quarry" for site in sites),
        "charcoalWorkings": sum(site["kind"] == "charcoal" for site in sites),
        "meshPrototypes": kit["meshes"],
        "nodes": kit["nodes"],
    }
