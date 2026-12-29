"""Verify the fitted bank and an open region border with an analytic profile."""

import unittest

import numpy as np

from r077_water_bed import add_water_bed, shore_distances


class Scene:
    def mesh(self, name, vertices, faces, colours):
        return vertices, faces

    def node(self, name, mesh):
        self.bed, self.faces = mesh

    def terrain_material(self, name, layer):
        self.layer = layer


class WaterBedTests(unittest.TestCase):
    def test_strip_depth_uses_the_dry_seam_and_not_the_open_end(self):
        x, z = np.meshgrid([-1.0, 0.0, 1.5, 3.0, 6.0], [0.0, 2.0])
        points = np.column_stack((x.ravel(), 12 - x.ravel() / 4, z.ravel()))
        cells = np.array([[[i, i + 5, i + 1], [i + 1, i + 5, i + 6]] for i in range(4)])
        dry, water = cells[0], cells[1:].reshape(-1, 3)
        distances = shore_distances(points, dry, water)
        np.testing.assert_allclose(distances.reshape(2, 5), np.tile([1.0, 0.0, 1.5, 3.0, 6.0], (2, 1)))
        scene = Scene()
        report = add_water_bed(scene, points, water, distances, 2.4)
        depth = points[:, 1] - scene.bed[:, 1]
        # A smoothstep at 0, 1/4, 1/2 and 1 is 0, 5/32, 1/2 and 1.
        np.testing.assert_allclose(depth.reshape(2, 5)[:, 1:], np.tile([0, .375, 1.2, 2.4], (2, 1)))
        np.testing.assert_array_equal(depth.reshape(2, 5)[:, 0], np.zeros(2))
        np.testing.assert_array_equal(scene.bed[:, [0, 2]], points[:, [0, 2]])
        np.testing.assert_array_equal(scene.faces, water)
        self.assertEqual(scene.layer, "gravel")
        self.assertEqual(report, {"triangles": 6, "maxDepthMetres": 2.4})

    def test_a_wet_component_without_a_dry_seam_keeps_its_depth(self):
        points = np.asarray([[0, 1, 0], [1, 1, 0], [0, 1, 1]], dtype=float)
        water = np.asarray([[0, 2, 1]])
        distances = shore_distances(points, np.empty((0, 3), dtype=int), water)
        self.assertTrue(np.isinf(distances).all())
        scene = Scene()
        add_water_bed(scene, points, water, distances, 1.2)
        np.testing.assert_allclose(scene.bed[:, 1], -.2)
