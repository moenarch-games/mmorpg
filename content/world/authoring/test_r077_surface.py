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
