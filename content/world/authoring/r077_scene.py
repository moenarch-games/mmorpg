"""Standalone r077 candidate scene. Coordinates and elevation are in atlas metres, Y up."""

from __future__ import annotations

from collections import defaultdict
from pathlib import Path

import numpy as np
import shapely

from r077_glb import Geometry, Scene
from r077_surface import GROUND, Surface
from r077_tracks import TRACK_HALF_WIDTH, track_taper


def tube(shape, start, end, lower, upper, colour, sides=6):
    start, end = np.asarray(start), np.asarray(end)
    axis = end - start
    axis = axis / np.linalg.norm(axis)
    tangent = np.cross(axis, (0, 0, 1) if abs(axis[2]) < 0.8 else (0, 1, 0))
    tangent /= np.linalg.norm(tangent)
    normal = np.cross(axis, tangent)
    angles = np.arange(sides) * (2 * np.pi / sides)
    ring = np.cos(angles)[:, None] * tangent + np.sin(angles)[:, None] * normal
    points = np.concatenate((start + lower * ring, end + upper * ring, [start, end]))
    colours = np.array(colour) * (0.91 + 0.11 * np.cos(angles))[:, None]
    for i in range(sides):
        j = (i + 1) % sides
        shape.add(points[[i, j, j + sides, i + sides]], [[0, 1, 2], [0, 2, 3]], colours[[i, j, j, i]])
    ends = [[2 * sides, (i + 1) % sides, i] for i in range(sides)]
    ends.extend([[2 * sides + 1, sides + i, sides + (i + 1) % sides] for i in range(sides)])
    shape.add(points, ends, np.asarray(colour) * 1.16)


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


def lobe(shape, centre, radii, colour, rng, sides=8, conifer=False):
    # Broadleaf crowns overlap several rounded lobes; pine boughs flare lower down.
    angles = np.arange(sides) * 2 * np.pi / sides + rng.uniform(0, 2 * np.pi)
    skew, ripple = rng.uniform(0, 2 * np.pi, 2)
    outline = 1 + 0.1 * np.sin(2 * angles + skew) + 0.07 * np.cos(3 * angles + ripple)
    profile = ((-0.64, 0.83), (-0.20, 1.0), (0.36, 0.67), (0.73, 0.33)) if conifer else (
        (-0.67, 0.69), (-0.23, 0.98), (0.31, 0.92), (0.70, 0.59))
    rings = []
    for i, (level, width) in enumerate(profile):
        phi = angles + 0.09 * (i % 2)
        height = level + 0.055 * np.sin(angles + ripple + 0.42 * i)
        rings.extend(np.c_[np.cos(phi) * width * outline, height, np.sin(phi) * width * outline])
    points = np.array([(0, -0.93, 0), *rings, (0.09, 0.95, -0.07)])
    lighting = (0.93 + 0.10 * points[:, 1])[:, None]
    pigment = np.array(colour) * lighting * rng.uniform(0.94, 1.07, (len(points), 1))
    shape.add(np.asarray(centre) + points * np.asarray(radii), ring_faces(sides, len(profile)), pigment)


def tree(rng, family, colour):
    shape = Geometry()
    bark = (0.34, 0.30, 0.23)
    if family == "coppice":
        tube(shape, (0, -0.22, 0), (0, 0.58, 0), 0.49, 0.38, bark)
        for phase in np.linspace(0, 2 * np.pi, 4, endpoint=False):
            stem = np.array([np.sin(phase), 0, np.cos(phase)])
            tip = stem * rng.uniform(0.7, 1.4) + (0, rng.uniform(3.2, 4.9), 0)
            tube(shape, stem * 0.24 + (0, 0.2, 0), tip, 0.15, 0.045, bark, sides=5)
            lobe(shape, tip, (1.3, 1.58, 1.25), colour, rng, sides=7)
        return shape
    if family == "pine":
        tube(shape, (0, -0.35, 0), (0.13, 10.5, 0), 0.31, 0.075, bark)
        for h, width in ((4.7, 2.8), (6.6, 2.43), (8.2, 1.9), (9.5, 1.34), (11.0, 0.84)):
            lobe(shape, (0, h, 0), (width, 2.05, width * 0.94), colour, rng, sides=7, conifer=True)
        return shape
    willow = family == "willow"
    crown = np.array([0.24, 6.7 if willow else 8.7, -0.25])
    knee = crown * 0.54
    tube(shape, (0, -0.6, 0), knee, 0.54, 0.35, bark)
    tube(shape, knee, crown, 0.35, 0.12, bark)
    lobe(shape, crown + (0, 1.1, 0), (2.65, 2.75, 2.45), colour, rng)
    for phase in np.linspace(0, 2 * np.pi, 3, endpoint=False):
        distance = 2.7 if willow else 2.15
        tip = crown + (np.sin(phase) * distance, rng.uniform(-1.6, 0), np.cos(phase) * distance)
        tube(shape, knee, tip, 0.22, 0.08, bark, sides=5)
        lobe(shape, tip + (0, 0.3, 0), (1.67, 2.68 if willow else 1.8, 1.65), colour, rng, sides=7)
    return shape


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
        tracks.add(np.stack((x, y, z), -1).reshape(-1, 3), faces,
                   (palette + grain[:, None, None]).reshape(-1, 3))
    scene.node("Rutted haul tracks", tracks.mesh(scene, "Rutted haul tracks"))
    return density_samples


def box(shape, centre, size, colour):
    x, y, z = np.asarray(size) / 2
    points = np.array([[-x, -y, -z], [x, -y, -z], [x, -y, z], [-x, -y, z],
                       [-x, y, -z], [x, y, -z], [x, y, z], [-x, y, z]]) + centre
    for n, face in enumerate(((0, 1, 2, 3), (0, 4, 5, 1), (1, 5, 6, 2),
                              (2, 6, 7, 3), (3, 7, 4, 0), (4, 7, 6, 5))):
        shape.quad(points[list(face)], np.array(colour) * (0.86 + n * 0.03))


def work_shelter():
    shape = Geometry()
    wood = (0.41, 0.29, 0.19)
    for x in (-2.18, 2.18):
        for z in (-1.53, 1.53):
            box(shape, (x, 1.18, z), (0.22, 2.76, 0.22), wood)
            tube(shape, (x, 1.65, z), (x * 0.63, 2.48, z), 0.084, 0.084, wood, sides=4)
    for z in (-1.53, 1.53):
        box(shape, (0, 2.48, z), (4.72, 0.22, 0.2), wood)
    for x in np.linspace(-2.42, 2.42, 21):
        for sign in (-1, 1):
            eave = 2.51 + 0.028 * np.sin(x * 13 + sign)
            ridge = 3.64 + 0.026 * np.cos(x * 5 + sign)
            width = 0.12
            edge = sign * 2.04
            quad = [(x - width, ridge, 0), (x + width, ridge, 0),
                    (x + width, eave, edge), (x - width, eave, edge)]
            tone = 0.88 + 0.15 * np.cos(x * 4 + sign) ** 2
            shape.quad(quad if sign < 0 else quad[::-1], np.array([0.49, 0.40, 0.29]) * tone)
            tube(shape, (x, ridge, 0), (x, eave, edge), 0.032, 0.038, wood, sides=4)
    return shape


def woodpile(rng):
    shape = Geometry()
    for layer, count in enumerate([8, 7, 6, 4]):
        for i in range(count):
            x = (i - (count - 1) / 2) * 0.38
            z = rng.uniform(-0.15, 0.15)
            radius = rng.uniform(0.17, 0.22)
            base = rng.uniform(0.26, 0.37)
            tube(shape, (x, 0.14 + layer * 0.34, z - 1.25),
                 (x + rng.uniform(-0.08, 0.08), 0.14 + layer * 0.34, z + 1.25),
                 radius, radius * 0.85, (base, base * 0.8, base * 0.54), sides=7)
    return shape


def quarry_outline(points):
    controls = np.asarray(points, dtype=float)
    tangent = np.gradient(controls, axis=0)
    samples = [controls[0]]
    for i, (a, b) in enumerate(zip(controls[:-1], controls[1:])):
        count = max(3, int(np.ceil(np.linalg.norm(b - a) / 1.4)))
        for t in np.linspace(0, 1, count + 1)[1:]:
            ca = (1 + 2 * t) * (1 - t) ** 2
            cb = t ** 2 * (3 - 2 * t)
            samples.append(a * ca + b * cb + t * (1 - t) ** 2 * tangent[i]
                           - t ** 2 * (1 - t) * tangent[i + 1])
    return np.asarray(samples)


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


def add_sites(scene, surface, sites, rng):
    ground = Geometry()
    rocks = Geometry()
    mounds = Geometry()
    shelter, stack = work_shelter(), woodpile(rng)
    shelter_mesh = shelter.mesh(scene, "Open timber working shelter") if any(s["kind"] == "charcoal" for s in sites) else None
    stack_mesh = stack.mesh(scene, "Split wood stack") if shelter_mesh is not None else None
    for site in sites:
        radius = site["radius"]
        quarry = site["kind"] == "quarry"
        soil = (0.63, 0.56, 0.45) if quarry else (0.33, 0.28, 0.21)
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
                points = np.asarray(wall) * radius * scale
                rock_face(rocks, site, surface, points, rise, rng)
            for i in range(24):
                side = -1 if i < 12 else 1
                lx = side * radius * rng.uniform(0.35, 0.61)
                lz = radius * rng.uniform(-0.24, 0.32)
                x, y, z, *_ = site_placement(site, surface, lx, lz)
                size = rng.uniform(0.18, 1.0) ** 2
                tone = rng.uniform(0.85, 1.10)
                lobe(rocks, (x, y + size * 0.33, z), np.array([1.62, 1.35, 1.28]) * size,
                     np.array([0.64, 0.58, 0.50]) * tone, rng, sides=6)
            for i in range(6):
                x, y, z, yaw, *_ = site_placement(site, surface, 6.7 + 1.22 * (i % 3), -3 + 0.94 * (i // 3))
                # Straight dressed blocks distinguish the worked stone from the loose spoil.
                block = Geometry()
                box(block, (0, 0.34, 0), (1.09, 0.7, 0.82), (0.68, 0.61, 0.51))
                positions = np.asarray(block.vertices)
                xz = local_to_world({"x": x, "z": z, "yaw": yaw}, positions[:, [0, 2]])
                rocks.add(np.c_[xz[:, 0], positions[:, 1] + y, xz[:, 1]], block.faces, block.colours)
            continue
        for i, (lx, lz, size) in enumerate(((-4.3, -1.7, 1), (2.9, -4.7, 0.84))):
            x, z = local_to_world(site, (lx, lz))
            colour = (0.26, 0.24, 0.19) if i == 0 else (0.37, 0.32, 0.24)
            charcoal_clamp(mounds, surface, x, z, size, colour, rng)
            for j in range(8):
                angle = 2 * np.pi * j / 8 + rng.uniform(0, 0.18)
                px, pz = x + np.cos(angle) * size * 2.9, z + np.sin(angle) * size * 2.9
                base = surface.height_at(px, pz)
                lobe(mounds, (px, base + 0.09, pz), (0.46, 0.25, 0.31), (0.48, 0.41, 0.33), rng, sides=5)
        for name, mesh, (lx, lz, rotation) in [
            ("Working shelter", shelter_mesh, (5.0, 3.8, -0.16)),
            ("Wood stack", stack_mesh, (6.6, -1.0, 0.25)),
            ("Wood stack", stack_mesh, (8.5, 1.4, 1.27)),
        ]:
            x, y, z, yaw, *_ = site_placement(site, surface, lx, lz, rotation)
            scene.node(f"{site['id']} / {name}", mesh, translation=[x, y, z],
                       rotation=[0, np.sin(yaw / 2), 0, np.cos(yaw / 2)])
    scene.node("Working-floor gravel and charcoal", ground.mesh(scene, "Working-floor gravel and charcoal"))
    scene.node("Hewn quarry benches and spoil", rocks.mesh(scene, "Hewn quarry benches and spoil"))
    scene.node("Earth-covered charcoal clamps", mounds.mesh(scene, "Earth-covered charcoal clamps"))


def scatter_woodland(scene, surface, grid, sites, lane_samples, rng, clearings=()):
    # Route samples at sub-metre intervals make the clearing mask independent of DEM resolution.
    route_tiles = defaultdict(list)
    tile = 10
    for x, z in lane_samples:
        route_tiles[int(np.floor(x / tile)), int(np.floor(z / tile))].append((x, z))
    route_tiles = {key: np.asarray(points) for key, points in route_tiles.items()}

    def clear_of_routes(x, z, clearance):
        ix, iz = int(np.floor(x / tile)), int(np.floor(z / tile))
        for dx in (-1, 0, 1):
            for dz in (-1, 0, 1):
                points = route_tiles.get((ix + dx, iz + dz))
                if points is not None and np.any(np.sum((points - [x, z]) ** 2, axis=1) < clearance ** 2):
                    return False
        return True

    families = {
        "Oak": ("oak", (0.32, 0.41, 0.23)),
        "Beech": ("oak", (0.45, 0.49, 0.26)),
        "Scots pine": ("pine", (0.27, 0.37, 0.27)),
        "Coppice stool": ("coppice", (0.41, 0.48, 0.27)),
        "Wet woodland willow": ("willow", (0.42, 0.49, 0.31)),
    }
    batches = defaultdict(list)
    mask = grid["mask"] & np.isin(surface.cover, [1, 3, 4]) & ~grid["water"]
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
    cover = surface.cover[r, c]
    density = np.take([0, 0.83, 0, 0.96, 0.72, 0], cover) + clearing - effective_slope
    allowed = rng.random(count) < density * min(1, 18_000 / max(count, 1))
    for cx, cz, radius in [*((s["x"], s["z"], s["radius"]) for s in sites), *clearings]:
        allowed &= np.hypot(x - cx, z - cz) >= radius + 2.8
    for i in np.flatnonzero(allowed):
        if cover[i] == 3:
            name = "Coppice stool"
        elif cover[i] == 4:
            name = "Wet woodland willow"
        else:
            sample = rng.random()
            name = "Scots pine" if sample < 0.21 else "Beech" if sample < 0.49 else "Oak"
        if not clear_of_routes(x[i], z[i], 4.8 if name == "Coppice stool" else 6.6):
            continue
        size = rng.uniform(0.65, 1.21)
        height = rng.uniform(0.83, 1.27) * size
        yaw = rng.uniform(-np.pi, np.pi)
        batches[name].append((x[i], 0, z[i], yaw, size, height, size * rng.uniform(0.84, 1.12)))
    outline = shapely.Polygon(grid["rings"][0], grid["rings"][1:])
    for name, placements in sorted(batches.items()):
        values = np.asarray(placements)
        inside = shapely.contains_xy(outline, values[:, 0], values[:, 2])
        values = values[inside]
        batches[name] = values
        values[:, 1] = surface.height_at(values[:, 0], values[:, 2])
        family, colour = families[name]
        variants = 3 if family == "oak" else 2
        for i in range(variants):
            part = values[i::variants]
            if not len(part):
                continue
            mesh = tree(rng, family, np.array(colour) * (0.93 + i * 0.035)).mesh(scene, f"{name} {i + 1}")
            scene.instances(name, mesh, part)
    return {name: len(batches[name]) for name in sorted(batches)}


def build_scene(grid, land, seed, out, public=None):
    """Export independently viewable GLB and counts from a candidate raster and site plan."""
    out = Path(out)
    out.mkdir(parents=True, exist_ok=True)
    scene = Scene()
    sites = land["sites"]
    surface = Surface(grid, land["cover"])
    terrain_triangles = surface.add_terrain(scene, grid)
    lane_samples = add_tracks(scene, surface, land["lanes"], land["connections"])
    site_seed, wood_seed, kit_seed = np.random.SeedSequence(seed).spawn(3)
    add_sites(scene, surface, sites, np.random.default_rng(site_seed))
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
    kit = None
    if public is not None:
        from r077_kit import add_kit
        kit = add_kit(scene, surface, grid, land, public, kit_seed)
    scene.write(out / "region.glb")
    return {
        "terrainTriangles": terrain_triangles,
        "greyhavenKit": kit,
        "treeInstances": sum(trees.values()),
        "treesByType": trees,
        "quarries": sum(site["kind"] == "quarry" for site in sites),
        "charcoalWorkings": sum(site["kind"] == "charcoal" for site in sites),
        "meshPrototypes": len(scene.doc["meshes"]),
        "nodes": len(scene.doc["nodes"]),
    }
