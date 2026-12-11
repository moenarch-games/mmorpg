"""Atlas terrain sampling and clipping for the region review mesh."""

import numpy as np

from r077_glb import mesh_normals
from r077_water_bed import WET_BANK_WIDTH_METRES, add_water_bed, shore_distances


# Join the boards to the existing terrain in a narrow strip under the wall.
FLOOR_TAPER_WIDTH = 0.18

GROUND = np.array([
    (0.38, 0.34, 0.26), (0.35, 0.41, 0.26), (0.61, 0.54, 0.43),
    (0.46, 0.47, 0.27), (0.48, 0.58, 0.38), (0.31, 0.45, 0.42),
])


def add_ground_overlay(scene, name, layer, vertices, faces, normals, tint, weight, *,
                       support=None, exclusions=None, lift=0.018):
    weight = np.clip((weight - 0.13) / 0.75, 0, 1)
    alpha = weight ** 2 * (3 - 2 * weight)
    candidates = np.max(alpha[faces], axis=1) > 0.49
    if support is not None and np.any(candidates):
        import shapely

        footprints = shapely.polygons(vertices[faces[candidates]][:, :, [0, 2]])
        shapely.prepare(support)
        candidates[candidates] = shapely.covers(support, footprints)
    if exclusions is not None and not exclusions.is_empty and np.any(candidates):
        import shapely

        footprints = shapely.polygons(vertices[faces[candidates]][:, :, [0, 2]])
        shapely.prepare(exclusions)
        candidates[candidates] = shapely.disjoint(exclusions, footprints)
    if not np.any(candidates):
        return
    # Keep continuous solid ground beneath the alpha-tested scan, whose compressed
    # heights can drop below the cutoff even in the middle of a painted area.
    p = vertices.copy()
    p[np.unique(faces[candidates]), 1] += lift
    mesh = scene.mesh(name, p, faces[candidates], tint, normals=normals, alpha=alpha)
    scene.node(name, mesh, extras={"terrainOverlay": True})
    scene.terrain_material(name, layer)


class Surface:
    def __init__(self, grid, cover, ground_sites=()):
        self.cell = grid["cell"]
        self.x0 = grid["x"][0] - self.cell / 2
        self.z0 = grid["z"][0] - self.cell / 2
        self.height = np.asarray(grid["height"], dtype=float)
        self.rows, self.cols = self.height.shape
        self.corners = grid["height_corners"] if "height_corners" in grid else self.corner_mean(self.height)
        self.cover = cover
        self.ground_sites = ground_sites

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

    def add_terrain(self, scene, grid, cutouts=(), *, floors=(), hillside_ground=None, ecology=None,
                    water_bed_depth=0.0, water_bed_report=None):
        import shapely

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
        corner_colour = np.where(samples[..., None] > 0, totals / np.maximum(samples, 1)[..., None], GROUND[1])
        colours = np.concatenate((corner_colour.reshape(-1, 3), colours.reshape(-1, 3)))
        corners = np.arange(len(corner_positions)).reshape(self.corners.shape)
        nw, ne, sw, se = corners[:-1, :-1], corners[:-1, 1:], corners[1:, :-1], corners[1:, 1:]
        middle = len(corner_positions) + np.arange(len(centres)).reshape(r.shape)
        triangles = np.stack((np.stack((nw, middle, ne), -1), np.stack((ne, middle, se), -1),
                              np.stack((se, middle, sw), -1), np.stack((sw, middle, nw), -1)), -2)
        # Interior cells retain their original mesh. At a shared border, intersect each
        # planar terrain triangle with the exact atlas ring, including any holes.
        outline, *holes = grid["rings"]
        border = shapely.Polygon(outline, holes)
        floor_cuts = [(shapely.Polygon(floor["outline"]), floor["elevation"]) for floor in floors]
        taper_zones = [(cut, cut.buffer(FLOOR_TAPER_WIDTH), elevation) for cut, elevation in floor_cuts]
        cuts = shapely.union_all([*[shapely.Polygon(ring) for ring in cutouts], *[cut for cut, _ in floor_cuts]])
        border = border.difference(cuts)
        shapely.prepare(border)
        squares = shapely.box(x - self.cell / 2, z - self.cell / 2, x + self.cell / 2, z + self.cell / 2)
        inside = shapely.covers(border, squares)
        if taper_zones:
            inside &= ~shapely.intersects(shapely.union_all([zone for _, zone, _ in taper_zones]), squares)
        partial = ~inside & shapely.intersects(border, squares)
        classes = grid["water"]
        water = grid.get("water_footprint")
        if water is not None:
            # Include cells that merely touch the seam: an intersection on a
            # shared edge must also become a vertex in the neighbouring cell.
            seam = water.boundary
            crossing = shapely.intersects(seam, squares)
            partial |= inside & crossing
            inside &= ~crossing
            classes = shapely.covers(water, squares)
        clipped = [[], []]
        extra_points, extra_colours = [], []
        # Round well below GLB precision so adjacent clipped triangles share vertex indices.
        indices = {tuple(p): i for i, p in enumerate(vertices[:, [0, 2]])}
        for row, col in np.argwhere(partial):
            for face in triangles[row, col]:
                coords = vertices[face][:, [0, 2]]
                cut = border.intersection(shapely.Polygon(coords))
                if cut.area == 0:
                    continue
                surfaces = []
                for floor, zone, elevation in taper_zones:
                    taper = cut.intersection(zone)
                    if taper.area > 0:
                        surfaces.append((taper, (floor, zone, elevation)))
                        cut = cut.difference(zone)
                if cut.area > 0:
                    surfaces.append((cut, None))
                for area, profile in surfaces:
                    if water is None:
                        partitions = [(area, int(classes[row, col]))]
                    else:
                        # Node the seam with the area boundary even where it
                        # only touches an edge. This prevents T junctions in
                        # the adjacent, otherwise entirely dry/wet triangle.
                        from shapely.ops import polygonize

                        lines = shapely.union_all([area.boundary, seam.intersection(area.envelope)])
                        partitions = [(part, int(water.covers(part.representative_point())))
                                      for part in polygonize(lines)
                                      if area.covers(part.representative_point())]
                    for part, wet in partitions:
                        for piece in shapely.constrained_delaunay_triangles(part).geoms:
                            ring = list(piece.exterior.coords)[:3]
                            if shapely.is_ccw(piece.exterior):
                                ring.reverse()  # world Y up for X/Z coordinates
                            ids = []
                            for px, pz in ring:
                                key = (round(px, 8), round(pz, 8))
                                y = None
                                if profile is not None:
                                    floor, zone, elevation = profile
                                    point = shapely.Point(px, pz)
                                    if not shapely.dwithin(zone.boundary, point, 1e-8):
                                        # The triangulation preserves the outer edge of
                                        # the taper at original grade and the cut rim
                                        # exactly level with the top of the boards.
                                        influence = 1 - np.clip(floor.distance(point) / FLOOR_TAPER_WIDTH, 0, 1)
                                        y = (1 - influence) * float(self.height_at(px, pz)) + influence * elevation
                                if key not in indices:
                                    indices[key] = len(vertices) + len(extra_points)
                                    extra_points.append((px, float(self.height_at(px, pz)) if y is None else y, pz))
                                    extra_colours.append(coloured[row, col])
                                elif y is not None:
                                    i = indices[key]
                                    if i < len(vertices):
                                        vertices[i, 1] = y
                                    else:
                                        extra_points[i - len(vertices)] = (px, y, pz)
                                ids.append(indices[key])
                            if len(set(ids)) == 3:
                                clipped[wet].append(ids)
        if extra_points:
            vertices = np.vstack((vertices, extra_points))
            colours = np.vstack((colours, extra_colours))
        faces = [np.vstack((triangles[inside & (classes == wet)].reshape(-1, 3),
                            np.asarray(clipped[wet], dtype=int).reshape(-1, 3))) for wet in (0, 1)]
        bank_weight = None
        if water_bed_depth and len(faces[1]):
            distances = shore_distances(vertices, *faces)
            metrics = add_water_bed(scene, vertices, faces[1], distances, water_bed_depth)
            if water_bed_report is not None:
                water_bed_report.update(metrics)
            bank_weight = np.clip(1 - distances / WET_BANK_WIDTH_METRES, 0, 1)
        self.add_dry_ground(scene, vertices, faces[0], colours, hillside_ground=hillside_ground,
                            quarry_exposure=grid.get("quarry_exposure"), ecology=ecology, bank_weight=bank_weight)
        if len(faces[1]):
            water_colour = np.where((np.sin(vertices[:, 0] / 17 + vertices[:, 2] / 113) > 0)[:, None],
                                    (0.31, 0.47, 0.43), (0.31, 0.45, 0.41))
            scene.node("Atlas water", scene.mesh("Atlas water", vertices, faces[1], water_colour, material=1))
        self.add_edge(scene, vertices, np.vstack(faces), cuts.boundary)
        return len(faces[0]) + len(faces[1])

    def sample_field(self, samples, x, z):
        """Feather a cell-centred field before evaluating it at mesh vertices."""
        weights = samples.astype(float)
        for axis in (0, 1):
            padding = [(0, 0), (0, 0)]
            padding[axis] = (2, 2)
            pad = np.moveaxis(np.pad(weights, padding, mode="edge"), axis, 0)
            # A binomial filter rounds the source cell steps without changing large habitat interiors.
            weights = np.moveaxis((pad[:-4] + 4 * pad[1:-3] + 6 * pad[2:-2] + 4 * pad[3:-1] + pad[4:]) / 16, 0, axis)
        u = np.clip((x - self.x0) / self.cell - 0.5, 0, self.cols - 1)
        v = np.clip((z - self.z0) / self.cell - 0.5, 0, self.rows - 1)
        i, j = u.astype(int), v.astype(int)
        ni, nj = np.minimum(i + 1, self.cols - 1), np.minimum(j + 1, self.rows - 1)
        fx, fz = u - i, v - j
        row0 = weights[j, i] * (1 - fx) + weights[j, ni] * fx
        row1 = weights[nj, i] * (1 - fx) + weights[nj, ni] * fx
        return row0 * (1 - fz) + row1 * fz

    def add_dry_ground(self, scene, vertices, faces, colours, *, hillside_ground=None,
                       quarry_exposure=None, ecology=None, bank_weight=None):
        # The published scans store height in base-colour alpha. Like the game
        # terrain, draw each context's feathered mask over a common forest floor:
        # higher texels show first under the source material's alpha cutoff.
        x, z = vertices[:, 0], vertices[:, 2]
        charcoal = np.zeros(len(vertices))
        for site in self.ground_sites:
            if site["kind"] == "charcoal":
                radius = site["radius"]
                distance = np.hypot(x - site["x"], z - site["z"])
                charcoal = np.maximum(charcoal, np.clip((0.89 * radius - distance) / (0.32 * radius), 0, 1))
        tint = 1 - (1 - colours) * 0.30
        normals = mesh_normals(vertices, faces)
        layers = [("Quarry gravel floors", "gravel", 2), ("Coppice grass", "grass", 3), ("Wet woodland soil", "mud", 4)]
        overlays = [(name, layer, self.sample_field(self.cover == cover, x, z) * (1 - charcoal), (1, 1, 1))
                    for name, layer, cover in layers if np.any(self.cover == cover)]
        overlays.append(("Charcoal working soil", "mud", charcoal, (0.73, 0.69, 0.66)))
        for name, layer, weight, modulation in overlays:
            add_ground_overlay(scene, name, layer, vertices, faces, normals, tint * modulation, weight)
        if quarry_exposure is not None:
            triangles = vertices[faces]
            cross = np.cross(triangles[:, 1] - triangles[:, 0], triangles[:, 2] - triangles[:, 0])
            cx, _, cz = triangles.mean(axis=1).T
            r, c, _, _ = self.cell_position(cx, cz)
            steep = np.linalg.norm(cross[:, [0, 2]], axis=1) >= 0.28 * cross[:, 1]
            exposed = steep & (quarry_exposure[r, c] > 0) & (self.cover[r, c] == 2)
            weight = np.sqrt(self.sample_field(quarry_exposure, x, z))
            add_ground_overlay(scene, "Worked limestone faces", "rock", vertices, faces[exposed], normals,
                               tint * (0.54, 0.72, 1.0), weight, lift=0.034)
        if hillside_ground is not None:
            support, strength = hillside_ground
            weight = self.sample_field(strength, x, z)
            add_ground_overlay(scene, "Hillside grass openings", "grass", vertices, faces, normals,
                               tint * (0.79, 0.84, 0.68), weight, support=support)
        if ecology is not None:
            litter_tint, grass = ecology.at_vertices(self, vertices)
            # Keep the existing mown, quarry and charcoal surfaces over the woodland.
            add_ground_overlay(scene, "Sunlit woodland floor", "grass", vertices, faces, normals,
                               tint * (0.95, 0.96, 0.77), grass * (1 - charcoal),
                               exclusions=ecology.exclusions, lift=0.010)
            tint *= 1 - (1 - litter_tint) * (1 - charcoal[:, None])
        if bank_weight is not None:
            add_ground_overlay(scene, "Damp atlas banks", "mud", vertices, faces, normals,
                               tint * (0.75, 0.82, 0.79), bank_weight, lift=0.026)
        scene.node("Atlas relief", scene.mesh("Atlas relief", vertices, faces, tint, normals=normals))
        scene.terrain_material("Atlas relief", "forest")

    def add_edge(self, scene, vertices, faces, cut_edges):
        import shapely

        edges = np.vstack((faces[:, [0, 1]], faces[:, [1, 2]], faces[:, [2, 0]]))
        _, first, counts = np.unique(np.sort(edges, axis=1), axis=0, return_index=True, return_counts=True)
        a, b = edges[first[counts == 1]].T
        if cut_edges is not None and not cut_edges.is_empty:
            middle = (vertices[a][:, [0, 2]] + vertices[b][:, [0, 2]]) / 2
            keep = ~shapely.dwithin(cut_edges, shapely.points(middle), 1e-5)
            a, b = a[keep], b[keep]
        drop = np.array([0, self.cell * 0.7, 0])
        quads = np.stack((vertices[b], vertices[a], vertices[a] - drop, vertices[b] - drop), axis=1)
        sides = np.arange(quads.size // 3).reshape(-1, 4)[:, [[0, 1, 2], [0, 2, 3]]]
        colours = np.tile([(0.40, 0.35, 0.26)] * 2 + [(0.29, 0.25, 0.19)] * 2, (len(quads), 1))
        scene.node("Region cut edge", scene.mesh("Region cut edge", quads.reshape(-1, 3), sides.reshape(-1, 3), colours))
