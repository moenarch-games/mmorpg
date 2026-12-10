"""Atlas terrain sampling and clipping for the region review mesh."""

import numpy as np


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

    def add_terrain(self, scene, grid, cutouts=()):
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
        cuts = shapely.union_all([shapely.Polygon(ring) for ring in cutouts])
        border = border.difference(cuts)
        shapely.prepare(border)
        squares = shapely.box(x - self.cell / 2, z - self.cell / 2, x + self.cell / 2, z + self.cell / 2)
        inside = shapely.covers(border, squares)
        partial = ~inside & shapely.intersects(border, squares)
        classes = grid["water"]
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
                for piece in shapely.constrained_delaunay_triangles(cut).geoms:
                    ring = list(piece.exterior.coords)[:3]
                    if shapely.is_ccw(piece.exterior):
                        ring.reverse()  # world Y up for X/Z coordinates
                    ids = []
                    for px, pz in ring:
                        key = (round(px, 8), round(pz, 8))
                        if key not in indices:
                            indices[key] = len(vertices) + len(extra_points)
                            extra_points.append((px, float(self.height_at(px, pz)), pz))
                            extra_colours.append(coloured[row, col])
                        ids.append(indices[key])
                    if len(set(ids)) == 3:
                        clipped[int(classes[row, col])].append(ids)
        if extra_points:
            vertices = np.vstack((vertices, extra_points))
            colours = np.vstack((colours, extra_colours))
        faces = [np.vstack((triangles[inside & (classes == wet)].reshape(-1, 3),
                            np.asarray(clipped[wet], dtype=int).reshape(-1, 3))) for wet in (0, 1)]
        self.add_dry_ground(scene, vertices, faces[0], colours)
        if len(faces[1]):
            water_colour = np.where((np.sin(vertices[:, 0] / 17 + vertices[:, 2] / 113) > 0)[:, None],
                                    (0.31, 0.47, 0.43), (0.31, 0.45, 0.41))
            scene.node("Atlas water", scene.mesh("Atlas water", vertices, faces[1], water_colour, material=1))
        self.add_edge(scene, vertices, np.vstack(faces), cuts.boundary)
        return len(faces[0]) + len(faces[1])

    def add_dry_ground(self, scene, vertices, faces, colours):
        # The published forest-floor scan supplies the dominant colour and surface detail.
        # Keep a light atlas tint so the original soft cover transitions remain visible.
        tint = 1 - (1 - colours) * 0.30
        scene.node("Atlas relief", scene.mesh("Atlas relief", vertices, faces, tint))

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
