"""Measure the emitted mesh on a sloping plane with a non-grid-aligned border and hole."""

import unittest

import numpy as np
from shapely.geometry import Polygon

from r077_surface import Surface


class MeshReader:
    def __init__(self):
        self.parts = {}
        self.materials = {}

    def mesh(self, name, vertices, faces, colours, material=0, *, normals=None, alpha=None):
        self.parts[name] = np.asarray(vertices)[np.asarray(faces, dtype=int)]
        return name

    def node(self, name, mesh, **fields):
        pass

    def terrain_material(self, name, layer):
        self.materials[name] = layer


class ClippedReliefTests(unittest.TestCase):
    def test_water_footprint_splits_ground_and_shares_bed_and_shore_edges(self):
        import shapely

        coords = np.arange(6) * 10.
        x, z = np.meshgrid(coords, coords)
        outer = [(-5, -5), (55, -5), (55, 55), (-5, 55)]
        footprint = Polygon([(15, -5), (34, -5), (35, 15), (30, 25),
                             (35, 35), (35, 55), (15, 55)])
        mask = np.ones_like(x, dtype=bool)
        grid = {"x": coords, "z": coords, "cell": 10, "height": 20 + .1*x + .04*z,
                "rings": [outer], "water": x >= 15, "water_footprint": footprint,
                "mask": mask, "slope": np.full(x.shape, 6.)}
        reader = MeshReader()
        surface = Surface(grid, mask.astype(int))
        surface.add_terrain(reader, grid, water_bed_depth=2)
        dry, water, bed = (reader.parts[name] for name in ("Atlas relief", "Atlas water", "Atlas water bed"))
        dry_polys, wet_polys = (shapely.polygons(part[:, :, [0, 2]]) for part in (dry, water))
        self.assertLess(shapely.union_all(wet_polys).symmetric_difference(footprint).area, 1e-6)
        self.assertLess(shapely.union_all(dry_polys).intersection(footprint).area, 1e-6)
        self.assertAlmostEqual(sum(shapely.area(dry_polys)) + sum(shapely.area(wet_polys)), 3600, places=6)
        np.testing.assert_allclose(water[:, :, [0, 2]], bed[:, :, [0, 2]])
        # New seam vertices lie on the same terrain triangles as the original grid.
        np.testing.assert_allclose(water[:, :, 1], surface.height_at(water[:, :, 0], water[:, :, 2]), atol=1e-4)

        def edges(triangles):
            return {tuple(sorted((tuple(a), tuple(b)))) for face in triangles[:, :, [0, 2]]
                    for a, b in zip(face, np.roll(face, -1, axis=0))}

        common = edges(dry) & edges(water)
        self.assertTrue(common)
        self.assertAlmostEqual(sum(np.linalg.norm(np.subtract(*edge)) for edge in common),
                               footprint.boundary.difference(Polygon(outer).boundary).length, places=6)
        sides = reader.parts["Region cut edge"][::2]
        boundary_length = np.linalg.norm(sides[:, 0, [0, 2]] - sides[:, 1, [0, 2]], axis=1).sum()
        self.assertAlmostEqual(boundary_length, Polygon(outer).length, places=6)

    def test_exact_footprint_with_hole_and_unchanged_interior_height(self):
        coords = np.arange(10) * 10.
        x, z = np.meshgrid(coords, coords)
        outer = [(7, 9), (72, 12), (81, 77), (26, 83), (11, 48)]
        hole = [(30, 34), (41, 52), (49, 35)]
        footprint = Polygon(outer, [hole])
        import shapely

        mask = shapely.contains_xy(footprint, x, z)
        grid = {"x": coords, "z": coords, "cell": 10, "height": 20 + .1*x + .04*z,
                "rings": [outer, hole], "water": np.zeros_like(mask), "mask": mask,
                "slope": np.full(x.shape, 6.)}
        reader = MeshReader()
        Surface(grid, mask.astype(int)).add_terrain(reader, grid)
        terrain = reader.parts["Atlas relief"]
        np.testing.assert_allclose(terrain[:, :, 1], 20 + .1*terrain[:, :, 0] + .04*terrain[:, :, 2], atol=1e-8)
        triangles = shapely.polygons(terrain[:, :, [0, 2]])
        self.assertAlmostEqual(sum(shapely.area(triangles)), footprint.area, places=6)
        self.assertLess(shapely.union_all(triangles).symmetric_difference(footprint).area, 1e-6)
        # With complete edge sharing the curtain follows only the outer and inner rings.
        sides = reader.parts["Region cut edge"][::2]
        boundary_length = np.linalg.norm(sides[:, 0, [0, 2]] - sides[:, 1, [0, 2]], axis=1).sum()
        self.assertAlmostEqual(boundary_length, footprint.length, places=6)
