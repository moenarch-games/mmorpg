"""Standalone r077 candidate scene. Coordinates and elevation are in atlas metres, Y up."""

from __future__ import annotations

from collections import defaultdict
from pathlib import Path

import numpy as np


from r077_glb import Geometry, Scene


GROUND = np.array([
    (0.38, 0.34, 0.26), (0.35, 0.41, 0.26), (0.61, 0.54, 0.43),
    (0.46, 0.47, 0.27), (0.48, 0.58, 0.38), (0.31, 0.45, 0.42),
])


class Surface:
    def __init__(self, grid, cover):
        self.cell = grid["cell"]
        self.x0 = grid["x"][0] - self.cell / 2
        self.z0 = grid["z"][0] - self.cell / 2
        self.height = np.asarray(grid["height"], dtype=float)
        self.rows, self.cols = self.height.shape
        self.corners = self.corner_mean(self.height)
        self.cover = cover

    @staticmethod
    def corner_mean(raster):
        pad = [(1, 1), (1, 1)] + [(0, 0)] * (raster.ndim - 2)
        p = np.pad(raster, pad, mode="edge")
        return (p[:-1, :-1] + p[1:, :-1] + p[:-1, 1:] + p[1:, 1:]) / 4

    def cell_position(self, x, z):
        u = np.clip((np.asarray(x) - self.x0) / self.cell, 0, self.cols)
        v = np.clip((np.asarray(z) - self.z0) / self.cell, 0, self.rows)
        c = np.minimum(u.astype(int), self.cols - 1)
        r = np.minimum(v.astype(int), self.rows - 1)
        return r, c, u - c, v - r

    def height_at(self, x, z):
        """Interpolate the same four triangles per cell used by the exported terrain."""
        r, c, u, v = self.cell_position(x, z)
        centre = self.height[r, c]
        nw, ne = self.corners[r, c], self.corners[r, c + 1]
        sw, se = self.corners[r + 1, c], self.corners[r + 1, c + 1]
        east, south = u > v, u + v > 1
        return np.select(
            [east & ~south, east & south, ~east & south],
            [(1 - u - v) * nw + (u - v) * ne + 2 * v * centre,
             (u - v) * ne + (u + v - 1) * se + 2 * (1 - u) * centre,
             (v - u) * sw + (u + v - 1) * se + 2 * (1 - v) * centre],
            (1 - u - v) * nw + (v - u) * sw + 2 * u * centre,
        )

    def add_terrain(self, scene, grid):
        r, c = np.indices(self.height.shape)
        x = self.x0 + (c + 0.5) * self.cell
        z = self.z0 + (r + 0.5) * self.cell
        r_edge, c_edge = np.indices(self.corners.shape)
        corner_positions = np.stack((self.x0 + c_edge * self.cell, self.corners,
                                     self.z0 + r_edge * self.cell), axis=-1).reshape(-1, 3)
        centres = np.stack((x, self.height, z), axis=-1).reshape(-1, 3)
        vertices = np.concatenate((corner_positions, centres))
        # Gently broken soil colours follow coherent variation and steep exposed parts.
        grain = 0.026 * np.sin(x / 67 + np.sin(z / 179) * 2) * np.cos(z / 83 + np.sin(x / 161))
        slope = np.clip((grid["slope"] - 19) / 44, 0, 0.62)[..., None]
        coloured = GROUND[self.cover] * (1 - slope) + np.array([0.54, 0.47, 0.35]) * slope
        colours = coloured + grain[..., None]
        # Neighbours outside the mask lend their nearby inside cell's colour to the edge.
        pad = np.pad(colours * grid["mask"][..., None], ((1, 1), (1, 1), (0, 0)))
        totals = pad[:-1, :-1] + pad[1:, :-1] + pad[:-1, 1:] + pad[1:, 1:]
        # corner_mean extends a crop edge; pad the count as in the numerator instead.
        mask = np.pad(grid["mask"].astype(int), 1)
        samples = mask[:-1, :-1] + mask[1:, :-1] + mask[:-1, 1:] + mask[1:, 1:]
        corner_colour = totals / np.maximum(samples, 1)[..., None]
        colours = np.concatenate((corner_colour.reshape(-1, 3), colours.reshape(-1, 3)))
        corners = np.arange(len(corner_positions)).reshape(self.corners.shape)
        nw, ne, sw, se = corners[:-1, :-1], corners[:-1, 1:], corners[1:, :-1], corners[1:, 1:]
        middle = len(corner_positions) + np.arange(len(centres)).reshape(r.shape)
        triangles = np.stack((np.stack((nw, middle, ne), -1), np.stack((ne, middle, se), -1),
                              np.stack((se, middle, sw), -1), np.stack((sw, middle, nw), -1)), -2)
        water = grid["mask"] & grid["water"]
        land = grid["mask"] & ~water
        scene.node("Atlas relief", scene.mesh("Atlas relief", vertices, triangles[land].reshape(-1, 3), colours))
        if water.any():
            water_vertices = vertices.copy()
            water_vertices[:, 1] += 0.08
            water_colour = np.where((np.sin(vertices[:, 0] / 17 + vertices[:, 2] / 113) > 0)[:, None],
                                    (0.31, 0.47, 0.43), (0.31, 0.45, 0.41))
            scene.node("Atlas water", scene.mesh("Atlas water", water_vertices, triangles[water].reshape(-1, 3),
                                                  water_colour, material=1))
        self.add_edge(scene, grid["mask"], corner_positions, (nw, ne, se, sw))
        return int(grid["mask"].sum()) * 4

    def add_edge(self, scene, mask, corners, indices):
        padded = np.pad(mask, 1)
        neighbours = (padded[:-2, 1:-1], padded[1:-1, 2:], padded[2:, 1:-1], padded[1:-1, :-2])
        edge_vertices = []
        for i, neighbour in enumerate(neighbours):
            outside = mask & ~neighbour
            top_a, top_b = (corners[indices[j][outside]] for j in (i, (i + 1) % 4))
            bottom_a, bottom_b = top_a.copy(), top_b.copy()
            bottom_a[:, 1] -= self.cell * 0.7
            bottom_b[:, 1] -= self.cell * 0.7
            edge_vertices.append(np.stack((top_a, top_b, bottom_b, bottom_a), axis=1))
        quads = np.concatenate(edge_vertices)
        faces = np.arange(quads.size // 3).reshape(-1, 4)[:, [[0, 1, 2], [0, 2, 3]]]
        colours = np.tile([(0.40, 0.35, 0.26)] * 2 + [(0.29, 0.25, 0.19)] * 2, (len(quads), 1))
        scene.node("Region cut edge", scene.mesh("Region cut edge", quads.reshape(-1, 3), faces.reshape(-1, 3), colours))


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


def lobe(shape, centre, radii, colour, rng, sides=7):
    # The two offset rings give crowns, spoil and boulders a broken silhouette.
    angles = np.arange(sides) * 2 * np.pi / sides + rng.uniform(0, 2 * np.pi)
    rings = []
    for phase, level, width in ((0, -0.31, 0.8), (0.19, 0.16, 1.0), (0.38, 0.63, 0.66)):
        ring = np.c_[np.cos(angles + phase) * width, np.full(sides, level),
                     np.sin(angles + phase) * width]
        rings.extend(ring * rng.uniform(0.82, 1.2, (sides, 3)))
    points = np.array([(0, -0.79, 0), *rings, (0.11, 0.94, -0.09)])
    faces = []
    for i in range(sides):
        j = (i + 1) % sides
        a, b = 1 + i, 1 + j
        faces.append((0, a, b))
        for k in (0, sides):
            c, d = a + k, b + k
            faces.extend(((c, c + sides, d), (d, c + sides, d + sides)))
        faces.append((a + 2 * sides, len(points) - 1, b + 2 * sides))
    lighting = (0.91 + 0.13 * points[:, 1])[:, None]
    pigment = np.array(colour) * lighting * rng.uniform(0.87, 1.12, (len(points), 1))
    shape.add(np.asarray(centre) + points * np.asarray(radii), faces, pigment)


def tree(rng, family, colour):
    shape = Geometry()
    bark = (0.34, 0.30, 0.23)
    if family == "coppice":
        tube(shape, (0, -0.22, 0), (0, 0.58, 0), 0.49, 0.38, bark)
        for phase in np.linspace(0, 2 * np.pi, 4, endpoint=False):
            stem = np.array([np.sin(phase), 0, np.cos(phase)])
            tip = stem * rng.uniform(0.7, 1.4) + (0, rng.uniform(3.2, 4.9), 0)
            tube(shape, stem * 0.24 + (0, 0.2, 0), tip, 0.15, 0.045, bark, sides=5)
            lobe(shape, tip, (1.3, 1.58, 1.25), colour, rng, sides=6)
        return shape
    if family == "pine":
        tube(shape, (0, -0.35, 0), (0.13, 10.5, 0), 0.31, 0.075, bark)
        for h, width in ((4.7, 2.8), (6.6, 2.43), (8.2, 1.9), (9.5, 1.34), (11.0, 0.84)):
            lobe(shape, (0, h, 0), (width, 2.05, width * 0.94), colour, rng, sides=6)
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
        lobe(shape, tip + (0, 0.3, 0), (1.67, 2.68 if willow else 1.8, 1.65), colour, rng, sides=6)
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
    d = np.linalg.norm(np.diff(points, axis=0), axis=1)
    valid = np.r_[True, d > 0.001]
    points = points[valid]
    if len(points) < 2:
        return np.empty((0, 2))
    d = np.r_[0, np.cumsum(np.linalg.norm(np.diff(points, axis=0), axis=1))]
    # Keep every corner and subdivide long slopes to hug the relief.
    samples = np.union1d(d, np.arange(0, d[-1], step))
    return np.column_stack([np.interp(samples, d, points[:, i]) for i in (0, 1)])


def add_tracks(scene, surface, lanes):
    tracks = Geometry()
    density_samples = []
    cross_section = np.array([-2.2, -1.45, -1.23, -0.71, 0, 0.71, 1.23, 1.45, 2.2])
    palette = np.array([[0.39, 0.42, 0.28], [0.46, 0.43, 0.32], [0.59, 0.51, 0.38],
                        [0.55, 0.47, 0.34], [0.46, 0.47, 0.32], [0.55, 0.47, 0.34],
                        [0.59, 0.51, 0.38], [0.46, 0.43, 0.32], [0.39, 0.42, 0.28]])
    for lane in lanes:
        points = path_samples(lane, 0.9)
        if len(points) < 2:
            continue
        # Round the small kinks introduced by the routing grid without moving connections.
        for _ in range(3):
            points[1:-1] = (points[:-2] + 2 * points[1:-1] + points[2:]) / 4
        density_samples.extend(points)
        direction = np.gradient(points, axis=0)
        norm = np.linalg.norm(direction, axis=1)
        right = direction[:, [1, 0]] * [1, -1] / np.maximum(norm, 1e-8)[:, None]
        spread = 1 + 0.10 * np.cos(points[:, 0] / 12 + points[:, 1] / 15)
        rows = points[:, None, :] + (right * spread[:, None])[:, None, :] * cross_section[None, :, None]
        x, z = rows.transpose(2, 0, 1)
        y = surface.height_at(x, z) + 0.11
        indices = np.arange(x.size).reshape(x.shape)
        a, b, c, d = indices[:-1, :-1], indices[1:, :-1], indices[1:, 1:], indices[:-1, 1:]
        faces = np.stack((np.stack((a, c, d), -1), np.stack((a, b, c), -1)), -2).reshape(-1, 3)
        rows = rows.reshape(-1, 2)
        edge_a = rows[faces[:, 1]] - rows[faces[:, 0]]
        edge_b = rows[faces[:, 2]] - rows[faces[:, 0]]
        turned = edge_a[:, 1] * edge_b[:, 0] < edge_a[:, 0] * edge_b[:, 1]
        faces[turned] = faces[turned, ::-1]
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


def rock_face(shape, site, surface, start, end, rise, rng):
    # Individual hewn shelves overlap the terrain at their rear and bury their toes at the floor.
    a, b = np.asarray(start), np.asarray(end)
    along = b - a
    width = np.linalg.norm(along)
    normal = np.array([along[1], -along[0]]) / width
    n = max(3, int(width // 1.6))
    coordinates = np.linspace(a, b, n)
    breaks = rng.uniform(-0.45, 0.45, n)
    rows = []
    for shift, gain in ((-0.18, -0.4), (0, 0.4), (0.40, 0.47), (0.72, 0.81), (1.21, 1.0), (4.2, 0.38)):
        xz = local_to_world(site, coordinates + normal * (shift + breaks)[:, None])
        ground = surface.height_at(xz[:, 0], xz[:, 1])
        y = ground + rise * gain * rng.uniform(0.81, 1.12, n)
        rows.append(np.c_[xz[:, 0], y, xz[:, 1]])
    for band, (low, high) in enumerate(zip(rows[:-1], rows[1:])):
        for i in range(n - 1):
            shade = rng.uniform(0.82, 1.11) * (0.76 if band in (1, 3) else 1)
            stone = shade * np.array([0.67, 0.61, 0.53])
            shape.quad([high[i], low[i], low[i + 1], high[i + 1]], stone)


def site_placement(site, surface, local_x, local_z, yaw=0, size=(1, 1, 1)):
    x, z = local_to_world(site, (local_x, local_z))
    return x, float(surface.height_at(x, z)), z, site["yaw"] + yaw, *size


def disturbed_ground(shape, surface, x, z, radius, colour, rng):
    angles = np.arange(8) * (np.pi / 4)
    distance = radius * rng.uniform(0.5, 1.3, len(angles))
    xs = np.r_[x, x + np.cos(angles) * distance]
    zs = np.r_[z, z + np.sin(angles) * distance]
    ys = surface.height_at(xs, zs) + 0.04
    triangles = [(0, (i + 1) % len(angles) + 1, i + 1) for i in range(len(angles))]
    tint = np.asarray(colour) * rng.uniform(0.87, 1.08, (len(xs), 1))
    shape.add(np.c_[xs, ys, zs], triangles, tint)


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
                for a, b in zip(points[:-1], points[1:]):
                    rock_face(rocks, site, surface, a, b, rise, rng)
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
            x, y, z, *_ = site_placement(site, surface, lx, lz)
            lobe(mounds, (x, y + 0.02, z), (3.4 * size, 1.7 * size, 3.2 * size),
                 (0.24, 0.22, 0.18) if i == 0 else (0.34, 0.31, 0.23), rng, sides=16)
            lobe(mounds, (x, y + 0.63 * size, z), (2.05 * size, 1.7 * size, 2.04 * size),
                 (0.26, 0.24, 0.19) if i == 0 else (0.38, 0.33, 0.24), rng, sides=14)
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


def scatter_woodland(scene, surface, grid, sites, lane_samples, rng):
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
    for site in sites:
        distance = np.hypot(x - site["x"], z - site["z"])
        allowed &= distance >= site["radius"] + 2.8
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
    for name, placements in sorted(batches.items()):
        values = np.asarray(placements)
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
    lane_samples = add_tracks(scene, surface, land["lanes"])
    site_seed, wood_seed, kit_seed = np.random.SeedSequence(seed).spawn(3)
    add_sites(scene, surface, sites, np.random.default_rng(site_seed))
    trees = scatter_woodland(scene, surface, grid, sites, lane_samples, np.random.default_rng(wood_seed))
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
